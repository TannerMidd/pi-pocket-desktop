//! The Priority slots of the session list, ported from the web app: `needOf`, `slotOf`, and
//! `linkedAtWork` (`web/sessions.js`), `atWork` (`web/session-tree.js`), and `finishedUnseen`
//! (`web/seen.js`). The Priority groups and the badge counts both come from `slot_of`, so a group
//! and its count always agree.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::time::{SystemTime, UNIX_EPOCH};

use pp_protocol::types::{ConversationId, SessionListItem};
use serde_json::Value;

use crate::family::at_work;
use crate::state::AppState;

/// A run that ended longer ago than this counts as seen (web `SEEN_KEEP_MS`): its mark may be gone.
pub const SEEN_KEEP_MS: u64 = 30 * 24 * 60 * 60_000;

/// Why a session needs the person (web `needOf`), in the order the Needs you group sorts them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Need {
    /// A tool call waits for an answer, or an open card waits (`waiting`).
    Ask,
    /// The last run failed, and the person did not see it yet.
    Failed,
    /// Subagents failed, and nobody dealt with them.
    Agents,
}

/// The Priority group of a session (web `slotOf`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Slot {
    Needs,
    Ready,
    Working,
    Quiet,
}

/// The server's clock as this app knows it, and when this app started to keep seen marks.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SeenClock {
    /// Runs that ended before this server time are old news (web `since`). Set at the first `hello`.
    pub since: Option<u64>,
    /// Server clock minus local clock, in milliseconds, from the last `hello` that gave `now`.
    pub offset_ms: Option<i64>,
}

impl SeenClock {
    /// Takes the server clock from a `hello` (`server.now`). Only the first `hello` sets `since`.
    pub fn on_hello(&mut self, server_now: Option<u64>, local_now: u64) {
        if let Some(now) = server_now {
            self.offset_ms = Some(now as i64 - local_now as i64);
        }
        if self.since.is_none() {
            self.since = Some(server_now.unwrap_or(local_now));
        }
    }

    /// The server's time now, or `None` before a `hello` gave its clock.
    pub fn server_now(&self, local_now: u64) -> Option<u64> {
        self.offset_ms
            .map(|offset| local_now.saturating_add_signed(offset))
    }
}

/// This machine's clock, in milliseconds since the Unix epoch.
pub fn local_now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// The `now` field of a `hello`'s server facts.
pub fn hello_now(server: &pp_protocol::types::ServerMeta) -> Option<u64> {
    server.extra.get("now").and_then(Value::as_u64)
}

/// A run that ended since this app started to keep marks and since the person last looked
/// (web `finishedUnseen`). With no `since` (no `hello` yet, a demo), every mark counts. With no
/// server clock, the 30-day limit does not apply.
pub fn finished_unseen(
    session: &SessionListItem,
    seen: u64,
    since: Option<u64>,
    server_now: Option<u64>,
) -> bool {
    !session.busy
        && session.ended_at.is_some_and(|ended| {
            server_now.is_none_or(|now| now.saturating_sub(ended) < SEEN_KEEP_MS)
                && ended > since.unwrap_or(0).max(seen)
        })
}

/// Failed subagents that nobody dealt with (web `failing`: `failed` minus `dealt`).
fn failing_agents(session: &SessionListItem) -> bool {
    let failing = session.subagents.as_ref().map_or(0, |counts| {
        let failed = counts.get("failed").copied().unwrap_or(0);
        failed.saturating_sub(counts.get("dealt").copied().unwrap_or(0))
    });
    failing > 0 || session.has_failed_agents()
}

/// Why `session` needs the person, or `None` (web `needOf`). A failed run needs the person only
/// while it is unseen. The server sets `waiting` for each `approval`; a brief with no `waiting`
/// (an optimistic copy, a demo) still asks.
pub fn need_of(
    session: &SessionListItem,
    seen: u64,
    since: Option<u64>,
    server_now: Option<u64>,
) -> Option<Need> {
    if session.waiting || session.approval.is_some() {
        Some(Need::Ask)
    } else if session.is_failed() && finished_unseen(session, seen, since, server_now) {
        Some(Need::Failed)
    } else if failing_agents(session) {
        Some(Need::Agents)
    } else {
        None
    }
}

/// The sessions that started, at any depth, a linked session at work (web `linkedAtWork`): they
/// wait for its report, so they are at work too.
pub fn linked_at_work(sessions: &[SessionListItem]) -> HashSet<ConversationId> {
    let mut team = HashSet::new();
    let mut by_id: Option<HashMap<ConversationId, &SessionListItem>> = None;

    for session in sessions {
        if session.is_archived() || !at_work(session) {
            continue;
        }
        let Some(mut parent) = session.linked_from.as_ref().map(|link| link.id) else {
            continue;
        };
        let by_id = by_id.get_or_insert_with(|| sessions.iter().map(|s| (s.id, s)).collect());
        while team.insert(parent) {
            match by_id
                .get(&parent)
                .and_then(|s| s.linked_from.as_ref())
                .map(|link| link.id)
            {
                Some(next) => parent = next,
                None => break,
            }
        }
    }
    team
}

/// What the slots of one list depend on besides each session: worked out once for the list.
#[derive(Debug)]
pub struct Priority<'a> {
    state: &'a AppState,
    team: HashSet<ConversationId>,
    collab: bool,
    server_now: Option<u64>,
}

impl<'a> Priority<'a> {
    /// The context of `state`'s list, with this machine's clock now.
    pub fn new(state: &'a AppState) -> Self {
        Self::at(state, local_now_ms())
    }

    /// The context of `state`'s list at local time `local_now` (milliseconds).
    pub fn at(state: &'a AppState, local_now: u64) -> Self {
        let collab = state
            .server_meta
            .extra
            .get("collab")
            .and_then(Value::as_u64)
            .unwrap_or(0)
            >= 2;
        Self {
            state,
            team: linked_at_work(&state.sessions),
            collab,
            server_now: state.seen_clock.server_now(local_now),
        }
    }

    fn seen(&self, session: &SessionListItem) -> u64 {
        self.state.seen_at.get(&session.id).copied().unwrap_or(0)
    }

    /// Web `finishedUnseen` for `session`.
    pub fn finished_unseen(&self, session: &SessionListItem) -> bool {
        finished_unseen(
            session,
            self.seen(session),
            self.state.seen_clock.since,
            self.server_now,
        )
    }

    /// Web `needOf` for `session`.
    pub fn need_of(&self, session: &SessionListItem) -> Option<Need> {
        need_of(
            session,
            self.seen(session),
            self.state.seen_clock.since,
            self.server_now,
        )
    }

    /// Someone else chatted in a session that is not open, after the person last looked (web
    /// `sessionUnread`, shown only on servers with collaboration, `collab` 2).
    pub fn chat_unread(&self, session: &SessionListItem) -> bool {
        self.collab
            && self.state.active_session != Some(session.id)
            && session.chat_by.as_deref() != Some(self.state.user.id.as_str())
            && session.chat_at.is_some_and(|at| at > self.seen(session))
    }

    /// Whether `session` shows as unread: a run ended unseen, or an unread chat.
    pub fn unread(&self, session: &SessionListItem) -> bool {
        self.finished_unseen(session) || self.chat_unread(session)
    }

    /// Whether `session` is at work, or waits for a linked session at work.
    pub fn at_work(&self, session: &SessionListItem) -> bool {
        at_work(session) || self.team.contains(&session.id)
    }

    /// The Priority group of `session` (web `slotOf`).
    pub fn slot_of(&self, session: &SessionListItem) -> Slot {
        if self.need_of(session).is_some() {
            Slot::Needs
        } else if self.unread(session) {
            Slot::Ready
        } else if self.at_work(session) {
            Slot::Working
        } else {
            Slot::Quiet
        }
    }

    /// How many sessions that are not archived are in `slot`.
    pub fn count(&self, slot: Slot) -> usize {
        self.state
            .sessions
            .iter()
            .filter(|s| !s.is_archived() && self.slot_of(s) == slot)
            .count()
    }

    /// The order of the Needs you group (web `needOrder`): calls first, oldest call first; then
    /// failed runs, then failed subagents, newest first.
    pub fn need_order(&self, a: &SessionListItem, b: &SessionListItem) -> Ordering {
        let rank = |s: &SessionListItem| self.need_of(s).map_or(3, |need| need as u8);
        let newest = |s: &SessionListItem| s.ended_at.unwrap_or(s.updated_at);
        let ra = rank(a);
        ra.cmp(&rank(b)).then_with(|| {
            if ra == Need::Ask as u8 {
                let at = |s: &SessionListItem| s.approval.as_ref().map_or(0, |ask| ask.at);
                at(a).cmp(&at(b))
            } else {
                newest(b).cmp(&newest(a))
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use pp_protocol::types::{LinkRef, ServerEvent, SessionApprovalBrief, SessionListItem};
    use serde_json::json;

    use super::{Need, Priority, SEEN_KEEP_MS, SeenClock, Slot, finished_unseen, need_of};
    use crate::{AppState, PriorityBuckets, apply_server_event, group_sessions_priority};

    const NOW: u64 = 1_800_000_000_000;

    fn ids(list: &[&SessionListItem]) -> Vec<u64> {
        list.iter().map(|s| s.id).collect()
    }

    fn counts(name: &str, n: u32) -> Option<HashMap<String, u32>> {
        Some([(name.to_string(), n)].into_iter().collect())
    }

    fn approval(id: &str, at: u64) -> SessionApprovalBrief {
        SessionApprovalBrief {
            id: id.into(),
            conversation_id: 0,
            tool: "bash".into(),
            subject: String::new(),
            reason: String::new(),
            requested_by: None,
            form: None,
            at,
            count: 1,
        }
    }

    fn slot_in(buckets: &PriorityBuckets<'_>, id: u64) -> Option<Slot> {
        [
            (Slot::Needs, &buckets.needs_you),
            (Slot::Ready, &buckets.ready_to_read),
            (Slot::Working, &buckets.working),
            (Slot::Quiet, &buckets.quiet),
        ]
        .into_iter()
        .find(|(_, list)| list.iter().any(|s| s.id == id))
        .map(|(slot, _)| slot)
    }

    /// A state whose server clock is `NOW` and whose marks start at `since`.
    fn state_with(sessions: Vec<SessionListItem>, seen: &[(u64, u64)], since: u64) -> AppState {
        let mut state = AppState {
            sessions,
            seen_at: seen.iter().copied().collect(),
            ..AppState::default()
        };
        state.seen_clock = SeenClock {
            since: Some(since),
            offset_ms: Some(NOW as i64 - super::local_now_ms() as i64),
        };
        state
    }

    /// ST-11: each row is one case of REVIEW-ST. The slot must be the web's, and the counts must
    /// match the groups.
    #[test]
    fn t14_st11_priority_table_matches_web_and_counts_match_groups() {
        let s = |id| SessionListItem {
            id,
            updated_at: NOW - 1_000,
            ..SessionListItem::default()
        };
        let rows: Vec<(&str, SessionListItem, Slot)> = vec![
            ("card waiting", SessionListItem { waiting: true, ..s(1) }, Slot::Needs),
            (
                "seen failed",
                SessionListItem {
                    failed: Some(true),
                    ended_at: Some(NOW - 10_000),
                    ..s(2)
                },
                Slot::Quiet,
            ),
            ("limited", SessionListItem { limited: Some(NOW + 60_000), ..s(3) }, Slot::Working),
            (
                "subagent working",
                SessionListItem { subagents: counts("working", 1), ..s(4) },
                Slot::Working,
            ),
            (
                "renamed after read",
                SessionListItem {
                    ended_at: Some(NOW - 10_000),
                    updated_at: NOW - 1_000,
                    ..s(5)
                },
                Slot::Quiet,
            ),
            (
                "linked child busy",
                SessionListItem {
                    busy: true,
                    linked_from: Some(LinkRef { id: 7 }),
                    ..s(6)
                },
                Slot::Working,
            ),
            ("lead of a linked session at work", s(7), Slot::Working),
            (
                "unseen failed",
                SessionListItem {
                    failed: Some(true),
                    ended_at: Some(NOW - 10_000),
                    ..s(8)
                },
                Slot::Needs,
            ),
            (
                "unseen finish",
                SessionListItem { ended_at: Some(NOW - 10_000), ..s(9) },
                Slot::Ready,
            ),
            (
                "subagent waiting",
                SessionListItem { subagents: counts("waiting", 2), ..s(10) },
                Slot::Working,
            ),
            (
                "failed subagents dealt with",
                SessionListItem {
                    subagents: Some(
                        [("failed".to_string(), 1), ("dealt".to_string(), 1)]
                            .into_iter()
                            .collect(),
                    ),
                    ..s(11)
                },
                Slot::Quiet,
            ),
            (
                "failed subagent not dealt with",
                SessionListItem { subagents: counts("failed", 1), ..s(12) },
                Slot::Needs,
            ),
            (
                "run ended before since",
                SessionListItem { ended_at: Some(NOW - 50_000), ..s(13) },
                Slot::Quiet,
            ),
            (
                "run older than 30 days",
                SessionListItem {
                    ended_at: Some(NOW - SEEN_KEEP_MS - 1),
                    ..s(14)
                },
                Slot::Quiet,
            ),
            (
                "background command",
                SessionListItem { background: Some(1), ..s(15) },
                Slot::Working,
            ),
            (
                "approval waits while busy",
                SessionListItem {
                    busy: true,
                    waiting: true,
                    approval: Some(approval("a", NOW - 5_000)),
                    ..s(16)
                },
                Slot::Needs,
            ),
        ];
        let sessions: Vec<SessionListItem> = rows.iter().map(|(_, s, _)| s.clone()).collect();
        let state = state_with(sessions, &[(2, NOW - 5_000), (5, NOW - 5_000)], NOW - 40_000);

        let buckets = group_sessions_priority(&state);
        let priority = Priority::new(&state);
        for (name, session, want) in &rows {
            assert_eq!(priority.slot_of(session), *want, "slot_of: {name}");
            assert_eq!(slot_in(&buckets, session.id), Some(*want), "group: {name}");
        }
        assert_eq!(state.needs_you_count(), buckets.needs_you.len(), "needs count");
        assert_eq!(state.working_count(), buckets.working.len(), "working count");
        assert_eq!(state.ready_to_read_count(), buckets.ready_to_read.len(), "ready count");
        assert_eq!(
            (state.needs_you_count(), state.working_count(), state.ready_to_read_count()),
            (4, 6, 1)
        );
    }

    /// ST-11 case 5: a rename (a new `updated_at`) never makes a read session unread, and a
    /// 30-day-old run is old news even with no mark.
    #[test]
    fn t14_st11_finished_unseen_follows_web_since_and_keep_rules() {
        let ended = SessionListItem {
            ended_at: Some(NOW - 10_000),
            updated_at: NOW,
            ..SessionListItem::default()
        };
        assert!(!finished_unseen(&ended, NOW - 5_000, Some(0), Some(NOW)), "read, then renamed");
        assert!(finished_unseen(&ended, NOW - 20_000, Some(0), Some(NOW)), "ended after the look");
        assert!(!finished_unseen(&ended, 0, Some(NOW - 5_000), Some(NOW)), "ended before since");
        assert!(finished_unseen(&ended, 0, None, None), "no hello yet: every mark counts");
        let old = SessionListItem {
            ended_at: Some(NOW - SEEN_KEEP_MS),
            ..SessionListItem::default()
        };
        assert!(!finished_unseen(&old, 0, Some(0), Some(NOW)), "30 days old");
        assert!(finished_unseen(&old, 0, Some(0), None), "no server clock: no 30-day limit");
        let busy = SessionListItem { busy: true, ..ended.clone() };
        assert!(!finished_unseen(&busy, 0, Some(0), Some(NOW)), "a busy session is not finished");
        let failed = SessionListItem { failed: Some(true), ..ended };
        assert_eq!(need_of(&failed, 0, Some(0), Some(NOW)), Some(Need::Failed));
        assert_eq!(need_of(&failed, NOW, Some(0), Some(NOW)), None);
    }

    /// ST-11: `since` comes from the first `hello` only; each `hello` updates the server clock.
    #[test]
    fn t14_st11_since_is_set_by_the_first_hello_only() {
        let mut clock = SeenClock::default();
        clock.on_hello(Some(1_000), 400);
        assert_eq!(clock, SeenClock { since: Some(1_000), offset_ms: Some(600) });
        clock.on_hello(Some(9_000), 10_000);
        assert_eq!(clock, SeenClock { since: Some(1_000), offset_ms: Some(-1_000) });
        assert_eq!(clock.server_now(20_000), Some(19_000));

        let mut state = AppState::default();
        let hello = |now: u64| {
            serde_json::from_value(json!({
                "connection": "c",
                "user": { "id": "u", "name": "U", "role": "owner" },
                "server": { "now": now, "collab": 2 },
            }))
            .expect("hello parses")
        };
        apply_server_event(&mut state, ServerEvent::Hello(Box::new(hello(NOW))));
        assert_eq!(state.seen_clock.since, Some(NOW));
        apply_server_event(&mut state, ServerEvent::Hello(Box::new(hello(NOW + 99))));
        assert_eq!(state.seen_clock.since, Some(NOW), "a reconnect keeps since");
    }

    /// The Needs you group sorts as web `needOrder`: calls (oldest first), failed runs, then
    /// failed subagents (newest first). A chat from someone else is unread only with `collab` 2.
    #[test]
    fn t14_st11_need_order_and_chat_unread() {
        let ask = |id, at| SessionListItem {
            id,
            waiting: true,
            approval: Some(approval(&format!("a{id}"), at)),
            updated_at: NOW - at,
            ..SessionListItem::default()
        };
        let agents = |id, updated_at| SessionListItem {
            id,
            subagents: counts("failed", 1),
            updated_at,
            ..SessionListItem::default()
        };
        let failed = SessionListItem {
            id: 5,
            failed: Some(true),
            ended_at: Some(NOW - 10),
            updated_at: NOW - 10,
            ..SessionListItem::default()
        };
        let chat = SessionListItem {
            id: 6,
            chat_at: Some(NOW - 5),
            chat_by: Some("other".into()),
            updated_at: NOW - 900_000,
            ..SessionListItem::default()
        };
        let mut state = state_with(
            vec![
                agents(1, NOW - 300),
                ask(2, NOW - 50),
                agents(3, NOW - 100),
                ask(4, NOW - 90),
                failed,
                chat,
            ],
            &[],
            0,
        );
        let buckets = group_sessions_priority(&state);
        assert_eq!(ids(&buckets.needs_you), vec![4, 2, 5, 3, 1]);
        assert_eq!(slot_in(&buckets, 6), Some(Slot::Quiet), "no collab: chat is not unread");

        state.server_meta.extra.insert("collab".into(), json!(2));
        assert_eq!(slot_in(&group_sessions_priority(&state), 6), Some(Slot::Ready));
        state.active_session = Some(6);
        assert_eq!(slot_in(&group_sessions_priority(&state), 6), Some(Slot::Quiet), "open");
        state.active_session = None;
        state.user.id = "other".into();
        assert_eq!(slot_in(&group_sessions_priority(&state), 6), Some(Slot::Quiet), "own chat");
    }
}
