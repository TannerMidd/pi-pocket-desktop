//! Assistant mode turn runner (`POST /api/pip/ask` + long-poll `GET /api/pip/turns/:turn`).
//!
//! Mirrors `web/assistant-turn.js`:
//! - Sends `POST /api/pip/ask` with `{ text, requestId }` once.
//! - Emits the initial `AssistantTurn` snapshot, then long-polls `/api/pip/turns/:turn` with
//!   `have`, `v`, and `visible` until the turn reaches a terminal state (`done`, `stopped`,
//!   `failed`) or is cancelled.
//! - Accumulates rows across incremental polls (`rows[..have] + snapshot.rows`), applies backoff
//!   (`500ms, 1s, 2s, 5s`) on transient errors, and stops immediately on `401`/`403`/`404`.

use std::sync::Arc;
use std::time::Duration;

use pp_protocol::{PocketClient, ProtocolError};
use tokio::sync::watch;

use super::{BackendEvent, user_facing_error};

/// Longer than the server's 25 s long-poll hold so dead sockets recover cleanly (`web/assistant-turn.js`).
const POLL_TIMEOUT: Duration = Duration::from_secs(35);
const BACKOFF_MS: &[u64] = &[500, 1000, 2000, 5000];

async fn wait_cancelled(rx: &mut watch::Receiver<bool>) {
    if *rx.borrow() {
        return;
    }
    while rx.changed().await.is_ok() {
        if *rx.borrow() {
            return;
        }
    }
}

/// Runs one Assistant mode ask + long-poll follow loop until terminal or cancelled.
pub(super) async fn run_assistant_turn(
    turn_seq: u64,
    text: String,
    request_id: String,
    visible: bool,
    client: PocketClient,
    mut cancel_rx: watch::Receiver<bool>,
    emit: Arc<dyn Fn(BackendEvent) + Send + Sync>,
) {
    let first_res = tokio::select! {
        biased;
        _ = wait_cancelled(&mut cancel_rx) => return,
        res = client.pip_ask(&text, &request_id) => res,
    };

    let first = match first_res {
        Ok(turn) => turn,
        Err(err) => {
            let status = match &err {
                ProtocolError::Api { status, .. } => Some(*status),
                _ => None,
            };
            emit(BackendEvent::AssistantAskFailed {
                turn_seq,
                status,
                error: user_facing_error(&err),
            });
            return;
        }
    };

    if *cancel_rx.borrow() {
        return;
    }

    let turn_id = first.turn;
    let mut rows = first.rows.clone();
    let mut v = first.v.clone();
    let mut terminal = first.is_final();

    emit(BackendEvent::AssistantTurnSnapshot {
        turn_seq,
        turn: Box::new(first),
    });

    let mut failures: usize = 0;

    while !terminal && !*cancel_rx.borrow() {
        let have = rows.len() as u64;
        let poll_fut = tokio::time::timeout(
            POLL_TIMEOUT,
            client.pip_turn(turn_id, have, &v, visible),
        );
        let outcome = tokio::select! {
            biased;
            _ = wait_cancelled(&mut cancel_rx) => return,
            res = poll_fut => res,
        };

        match outcome {
            Ok(Ok(mut snapshot)) => {
                if *cancel_rx.borrow() {
                    return;
                }
                failures = 0;
                terminal = snapshot.is_final();
                if snapshot.count >= have {
                    rows.truncate(have as usize);
                    rows.extend(snapshot.rows);
                }
                v = snapshot.v.clone();
                snapshot.rows = rows.clone();
                emit(BackendEvent::AssistantTurnSnapshot {
                    turn_seq,
                    turn: Box::new(snapshot),
                });
            }
            Ok(Err(err)) => {
                if *cancel_rx.borrow() {
                    return;
                }
                let final_status = matches!(
                    err,
                    ProtocolError::Api {
                        status: 401 | 403 | 404,
                        ..
                    }
                );
                if final_status {
                    emit(BackendEvent::AssistantTurnStopped {
                        turn_seq,
                        error: user_facing_error(&err),
                    });
                    return;
                }
                let delay_ms = BACKOFF_MS[failures.min(BACKOFF_MS.len() - 1)];
                failures = failures.saturating_add(1);
                tokio::select! {
                    biased;
                    _ = wait_cancelled(&mut cancel_rx) => return,
                    _ = tokio::time::sleep(Duration::from_millis(delay_ms)) => {}
                }
            }
            Err(_elapsed) => {
                // Poll timed out on a stale socket; retry immediately.
            }
        }
    }
}

/// Applies the `have` row-accumulation rule in isolation (exposed for unit tests).
#[cfg(test)]
fn merge_rows(
    existing: &mut Vec<pp_protocol::types::ClientEntry>,
    next: &pp_protocol::types::AssistantTurn,
) {
    let have = existing.len() as u64;
    if next.count >= have {
        existing.truncate(have as usize);
        existing.extend(next.rows.iter().cloned());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pp_protocol::types::{AssistantTurn, ClientEntry};

    #[test]
    fn merge_rows_appends_incremental_rows_and_preserves_on_stale_count() {
        let mut rows = vec![ClientEntry::Other {
            id: 1,
            entry_kind: Some("user".into()),
        }];
        let next = AssistantTurn {
            count: 2,
            rows: vec![ClientEntry::Assistant {
                id: 2,
                blocks: vec![],
                stop_reason: None,
                error: None,
                model: None,
                provider: None,
                at: None,
                partial: None,
            }],
            ..Default::default()
        };
        merge_rows(&mut rows, &next);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1].id(), 2);

        let stale = AssistantTurn {
            count: 1,
            rows: vec![],
            ..Default::default()
        };
        merge_rows(&mut rows, &stale);
        assert_eq!(rows.len(), 2);
    }
}
