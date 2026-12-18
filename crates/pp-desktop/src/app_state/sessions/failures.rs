//! Dismissing failed runs and failed subagents from session lists, matching web `dismissFailures`
//! (`pi-pocket/web/sessions.js:809-854`).

use pp_protocol::types::{ConversationId, SessionListItem};
use pp_state::Priority;

use crate::worker::BackendCommand;

use super::DesktopState;

fn truncate_title(title: &str, max_chars: usize) -> String {
    let mut chars = title.chars();
    let head: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{head}…")
    } else {
        head
    }
}

/// Whether `sess` currently has an unseen or marked-unread failed run (web `failedRun`).
fn is_unseen_failed_run(sess: &SessionListItem, priority: &Priority<'_>) -> bool {
    sess.is_failed() && (priority.marked(sess) || priority.finished_unseen(sess))
}

impl DesktopState {
    /// Dismisses a single session's failure(s) from the list using [`Self::dismiss_failures`].
    pub fn dismiss_session_failure(&mut self, id: ConversationId) {
        self.dismiss_failures(&[id]);
    }

    /// Dismisses failed runs and/or failed subagents for `ids` (P-007, web `dismissFailures`).
    ///
    /// - Failed top-level runs are dismissed by marking them seen (`POST /api/seen`) and clearing
    ///   any local Mark unread flag — never `POST /api/c/:id/dismiss`, which is subagent-only.
    /// - Failed subagents are dismissed individually via `POST /api/c/:subagent_id/dismiss` with
    ///   each subagent's own `conversation_id` and `at`, only when the current user can steer.
    pub fn dismiss_failures(&mut self, ids: &[ConversationId]) {
        if ids.is_empty() {
            return;
        }

        let can_steer = !self.app.user.role.eq_ignore_ascii_case("viewer");
        let (run_ids, agents, what) = {
            let priority = Priority::new(&self.app);
            let matched: Vec<&SessionListItem> = ids
                .iter()
                .filter_map(|&id| self.app.session_by_id(id))
                .collect();
            if matched.is_empty() {
                return;
            }

            let run_ids: Vec<ConversationId> = matched
                .iter()
                .filter(|sess| is_unseen_failed_run(sess, &priority))
                .map(|sess| sess.id)
                .collect();

            let agents: Vec<(ConversationId, u64)> = if can_steer {
                matched
                    .iter()
                    .filter_map(|sess| sess.failed_agents.as_ref())
                    .flatten()
                    .map(|agent| (agent.conversation_id, agent.at))
                    .collect()
            } else {
                Vec::new()
            };

            let what = if matched.len() == 1 {
                format!("“{}”", truncate_title(matched[0].display_title(), 48))
            } else {
                format!("{} failed", matched.len())
            };

            (run_ids, agents, what)
        };

        if run_ids.is_empty() && agents.is_empty() {
            return;
        }

        for id in &run_ids {
            self.maybe_mark_seen(*id);
            if self.app.seen_clock.set_unread(*id, false) {
                self.app.sessions_rev = self.app.sessions_rev.wrapping_add(1);
            }
        }

        for (conv_id, at) in &agents {
            self.send_command(BackendCommand::DismissSubagent {
                conv_id: *conv_id,
                at: *at,
            });
        }

        self.app.push_notice("info", format!("Dismissed {what}."));
    }
}

#[cfg(test)]
mod tests {
    use pp_protocol::types::{FailedSubagentBrief, SessionListItem};
    use pp_state::Priority;
    use tokio::sync::mpsc;

    use crate::app_state::DesktopState;
    use crate::worker::BackendCommand;

    fn drain(rx: &mut mpsc::UnboundedReceiver<BackendCommand>) -> Vec<BackendCommand> {
        let mut out = Vec::new();
        while let Ok(cmd) = rx.try_recv() {
            out.push(cmd);
        }
        out
    }

    #[test]
    fn b326a_p007_dismiss_failures_marks_top_level_run_seen_and_dismisses_each_subagent_with_at() {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, false);
        st.app.demo_mode = false;
        st.app.user.role = "owner".into();

        let now = 1_700_000_000_000u64;
        st.app.sessions = vec![
            SessionListItem {
                id: 301,
                title: Some("Top-level failure".into()),
                cwd: "/work/app".into(),
                created_at: now - 5_000,
                updated_at: now - 1_000,
                ended_at: Some(now - 1_000),
                failed: Some(true),
                failure: Some("boom".into()),
                ..SessionListItem::default()
            },
            SessionListItem {
                id: 302,
                title: Some("Both run and agents failed".into()),
                cwd: "/work/app".into(),
                created_at: now - 6_000,
                updated_at: now - 2_000,
                ended_at: Some(now - 2_000),
                failed: Some(true),
                failed_agents: Some(vec![
                    FailedSubagentBrief {
                        name: "a".into(),
                        conversation_id: 910,
                        at: 111_000,
                    },
                    FailedSubagentBrief {
                        name: "b".into(),
                        conversation_id: 911,
                        at: 222_000,
                    },
                ]),
                ..SessionListItem::default()
            },
        ];
        st.app.seen_at.clear();
        st.app.seen_clock.set_unread(301, true);

        // Single top-level failed run: MarkSeen only, zero DismissSubagent calls.
        st.dismiss_session_failure(301);
        let cmds = drain(&mut rx);
        assert!(
            !cmds
                .iter()
                .any(|c| matches!(c, BackendCommand::DismissSubagent { .. })),
            "top-level failed run must not emit DismissSubagent: {cmds:?}"
        );
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::MarkSeen { items }
                    if items.iter().any(|&(id, ts)| id == 301 && ts >= now - 1_000)
            )),
            "top-level failed run must emit MarkSeen: {cmds:?}"
        );
        assert!(!st.app.seen_clock.is_unread(301));
        assert!(
            Priority::new(&st.app)
                .need_of(st.app.session_by_id(301).unwrap())
                .is_none()
        );
        assert!(
            st.app
                .notices
                .last()
                .is_some_and(|n| n.message == "Dismissed “Top-level failure”.")
        );

        // Session with both failed run and two failed subagents: marks seen AND dismisses both
        // subagents with their own conversation_ids and `at` timestamps.
        st.dismiss_session_failure(302);
        let cmds = drain(&mut rx);
        assert!(cmds.iter().any(|c| matches!(
            c,
            BackendCommand::MarkSeen { items } if items.iter().any(|&(id, _)| id == 302)
        )));
        assert!(cmds.iter().any(|c| matches!(
            c,
            BackendCommand::DismissSubagent {
                conv_id: 910,
                at: 111_000,
            }
        )));
        assert!(cmds.iter().any(|c| matches!(
            c,
            BackendCommand::DismissSubagent {
                conv_id: 911,
                at: 222_000,
            }
        )));
        assert!(!cmds.iter().any(|c| matches!(
            c,
            BackendCommand::DismissSubagent { conv_id: 302, .. }
        )));
    }

    #[test]
    fn b326a_p007_dismiss_failures_viewer_skips_subagent_dismiss_but_marks_own_run_seen() {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, false);
        st.app.demo_mode = false;
        st.app.user.role = "viewer".into();

        let now = 1_700_000_000_000u64;
        st.app.sessions = vec![SessionListItem {
            id: 401,
            title: Some("Viewer run".into()),
            cwd: "/work/app".into(),
            created_at: now - 5_000,
            updated_at: now - 1_000,
            ended_at: Some(now - 1_000),
            failed: Some(true),
            failed_agents: Some(vec![FailedSubagentBrief {
                name: "sub".into(),
                conversation_id: 950,
                at: 333_000,
            }]),
            ..SessionListItem::default()
        }];
        st.app.seen_at.clear();

        st.dismiss_session_failure(401);
        let cmds = drain(&mut rx);
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::MarkSeen { items } if items.iter().any(|&(id, _)| id == 401)
            )),
            "viewer can still mark failed run seen: {cmds:?}"
        );
        assert!(
            !cmds
                .iter()
                .any(|c| matches!(c, BackendCommand::DismissSubagent { .. })),
            "viewer must not emit DismissSubagent: {cmds:?}"
        );
    }
}
