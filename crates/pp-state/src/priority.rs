//! The Priority slots and session marks of the session list, ported from the web app: `needOf`,
//! `slotOf`, `sessionMark` (`stateMark`), `linkedAtWork`, `workState`, and `workCounts`
//! (`web/sessions.js`), `atWork` (`web/session-tree.js`), `finishedUnseen` (`web/seen.js`), and
//! the marks of Mark unread (`isUnread` / `setUnread`, `web/store-state.js`). The Priority groups
//! and the badge counts both come from `slot_of`, so a group and its count always agree.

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

/// The state mark of a session (web `sessionMark` / `stateMark`, `web/sessions.js:937-998`).
///
/// The first rule that holds wins: waiting for approval or a card, waiting for a provider's limit
/// to clear, Pi or its subagents or linked sessions at work, a failed run (solid while unread,
/// drawn hollow once seen), finished unseen or marked unread, and read or never run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SessionMark {
    /// Waiting for approval or an open card (`shape: "waiting"`).
    Waiting,
    /// Waiting for a provider's limit to clear (`shape: "limited"`).
    Limited,
    /// Pi, a subagent, or a linked session is at work (`shape: "working"`).
    Working,
    /// The last run failed and has not been seen yet, or was marked unread (`shape: "failed"`).
    Failed,
    /// The last run failed and has already been seen (`shape: "failed seen"`).
    FailedSeen,
    /// Finished unseen or marked unread (`shape: "fresh"`).
    Fresh,
    /// Read or never run (`shape: "seen"`).
    Seen,
}

impl SessionMark {
    /// Web `stateMark` shape class name.
    pub fn shape(self) -> &'static str {
        match self {
            Self::Waiting => "waiting",
            Self::Limited => "limited",
            Self::Working => "working",
            Self::Failed => "failed",
            Self::FailedSeen => "failed seen",
            Self::Fresh => "fresh",
            Self::Seen => "seen",
        }
    }

    /// Accessible label for the mark (web `stateMark` `label`).
    pub fn label(self) -> &'static str {
        match self {
            Self::Waiting => "Waiting for approval",
            Self::Limited => "Waiting to retry",
            Self::Working => "Working",
            Self::Failed => "Failed, not read",
            Self::FailedSeen => "Failed",
            Self::Fresh => "Not read",
            Self::Seen => "",
        }
    }
}

/// A session's state in words, as its row shows it (web `sessionStatus`,
/// `web/sessions.js:1198-1261`). A run end does not say the task succeeded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RowStatus {
    /// The word the row shows.
    pub text: &'static str,
    /// What it says to assistive technology, when it says more than `text`.
    pub label: Option<&'static str>,
    /// A failure: drawn in the error colour.
    pub alert: bool,
    /// Work goes on there (web `indicated`).
    pub indicated: bool,
    /// The word says the session is unread, so the row shows no unread dot as well.
    pub shows_unread: bool,
}

impl RowStatus {
    const fn word(text: &'static str) -> Self {
        Self {
            text,
            label: None,
            alert: false,
            indicated: false,
            shows_unread: false,
        }
    }

    const fn labelled(text: &'static str, label: &'static str) -> Self {
        Self {
            label: Some(label),
            ..Self::word(text)
        }
    }

    /// The words for assistive technology (web `status?.label ?? status?.text`).
    pub fn label(&self) -> &'static str {
        self.label.unwrap_or(self.text)
    }
}

/// Failed subagents that nobody dealt with, from the counts only (web `failing`).
pub fn failing_count(session: &SessionListItem) -> u32 {
    session.subagents.as_ref().map_or(0, |counts| {
        let failed = counts.get("failed").copied().unwrap_or(0);
        failed.saturating_sub(counts.get("dealt").copied().unwrap_or(0))
    })
}

/// Subagents working or waiting (web `live`, `web/sessions.js:1346`).
pub fn live_subagents(session: &SessionListItem) -> u32 {
    session.subagents.as_ref().map_or(0, |counts| {
        counts.get("working").copied().unwrap_or(0) + counts.get("waiting").copied().unwrap_or(0)
    })
}

/// Whether `session` has any subagents currently working or waiting.
fn has_live_subagents(session: &SessionListItem) -> bool {
    session.subagents.as_ref().is_some_and(|counts| {
        counts.get("working").copied().unwrap_or(0) + counts.get("waiting").copied().unwrap_or(0)
            > 0
    })
}

/// Computes a session's mark (web `stateMark` / `sessionMark`, `web/sessions.js:937-998`).
pub fn session_mark(
    session: &SessionListItem,
    marked: bool,
    seen: u64,
    since: Option<u64>,
    server_now: Option<u64>,
    team: bool,
) -> SessionMark {
    let fresh = marked || finished_unseen(session, seen, since, server_now);

    if session.waiting || session.approval.is_some() {
        SessionMark::Waiting
    } else if session.limited.is_some() {
        SessionMark::Limited
    } else if session.busy || has_live_subagents(session) || team {
        SessionMark::Working
    } else if session.is_failed() {
        if fresh {
            SessionMark::Failed
        } else {
            SessionMark::FailedSeen
        }
    } else if fresh {
        SessionMark::Fresh
    } else {
        SessionMark::Seen
    }
}

/// The server's clock as this app knows it, when this app started to keep seen marks, and the
/// sessions that the person marked unread here.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SeenClock {
    /// Runs that ended before this server time are old news (web `since`). Set at the first `hello`.
    pub since: Option<u64>,
    /// Server clock minus local clock, in milliseconds, from the last `hello` that gave `now`.
    pub offset_ms: Option<i64>,
    /// Sessions marked unread in this app (web `pocket.unread`), until they open again. The prefs
    /// keep them per server and person ([`SeenClock::kept`], X-142); another server forgets them
    /// with the clock.
    pub unread: HashSet<ConversationId>,
}

impl SeenClock {
    /// Whether the person marked session `id` unread here (web `isUnread`).
    pub fn is_unread(&self, id: ConversationId) -> bool {
        self.unread.contains(&id)
    }

    /// Marks session `id` unread, or clears the mark (web `setUnread`). Returns `true` when the
    /// mark changed.
    pub fn set_unread(&mut self, id: ConversationId, unread: bool) -> bool {
        if unread {
            self.unread.insert(id)
        } else {
            self.unread.remove(&id)
        }
    }

    /// Opening a session is reading it, however it opens: its mark goes (web `opened`). Returns
    /// `true` when a mark went.
    pub fn opened(&mut self, id: ConversationId) -> bool {
        self.set_unread(id, false)
    }

    /// Takes the server clock from a `hello` (`server.now`). Only the first `hello` sets `since`.
    pub fn on_hello(&mut self, server_now: Option<u64>, local_now: u64) {
        if let Some(now) = server_now {
            self.offset_ms = Some(now as i64 - local_now as i64);
        }
        if self.since.is_none() {
            self.since = Some(server_now.unwrap_or(local_now));
        }
    }

    /// What the prefs keep of this clock: `since` and the Mark unread list, sorted (X-82, X-142).
    pub fn kept(&self) -> (Option<u64>, Vec<ConversationId>) {
        let mut unread: Vec<ConversationId> = self.unread.iter().copied().collect();
        unread.sort_unstable();
        (self.since, unread)
    }

    /// Puts back what the prefs kept for this server and person. A kept `since` wins over the one
    /// the `hello` set, so a run that ended while the app was closed still counts as unseen (X-82).
    pub fn restore(
        &mut self,
        since: Option<u64>,
        unread: impl IntoIterator<Item = ConversationId>,
    ) {
        if since.is_some() {
            self.since = since;
        }
        self.unread.extend(unread);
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
    need_marked(session, false, seen, since, server_now)
}

/// Web `needOf` with the Mark unread mark of `session` (`marked`): a marked failed run is unseen
/// too (web `failedRun`).
fn need_marked(
    session: &SessionListItem,
    marked: bool,
    seen: u64,
    since: Option<u64>,
    server_now: Option<u64>,
) -> Option<Need> {
    if session.waiting || session.approval.is_some() {
        Some(Need::Ask)
    } else if session.is_failed() && (marked || finished_unseen(session, seen, since, server_now))
    {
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

/// Where a session is at work (web `workState`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Work {
    /// Pi, a subagent, a linked session, or a background command runs.
    Working,
    /// A call waits for an answer, a request waits for its provider's limit, or only queued
    /// background commands are left.
    Waiting,
}

/// How many sessions work and wait (web `workCounts`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WorkCounts {
    pub working: usize,
    pub waiting: usize,
}

impl WorkCounts {
    /// Both counts.
    pub fn total(&self) -> usize {
        self.working + self.waiting
    }

    /// `"2 working · 1 waiting"`, without a zero part (web `workWords`).
    pub fn words(&self) -> String {
        let mut parts = Vec::new();
        if self.working > 0 {
            parts.push(format!("{} working", self.working));
        }
        if self.waiting > 0 {
            parts.push(format!("{} waiting", self.waiting));
        }
        parts.join(" · ")
    }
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

    /// Whether the person marked `session` unread here (web `isUnread`).
    pub fn marked(&self, session: &SessionListItem) -> bool {
        self.state.seen_clock.is_unread(session.id)
    }

    /// Web `needOf` for `session`.
    pub fn need_of(&self, session: &SessionListItem) -> Option<Need> {
        need_marked(
            session,
            self.marked(session),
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

    /// Whether `session` shows as unread: marked unread here, a run ended unseen, or an unread
    /// chat (web `slotOf`, the Ready to read test). The one unread rule of every row, tile, and menu.
    pub fn unread(&self, session: &SessionListItem) -> bool {
        self.marked(session) || self.finished_unseen(session) || self.chat_unread(session)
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

    /// The state mark of `session` (web `sessionMark`, `web/sessions.js:988`).
    pub fn session_mark(&self, session: &SessionListItem) -> SessionMark {
        session_mark(
            session,
            self.marked(session),
            self.seen(session),
            self.state.seen_clock.since,
            self.server_now,
            self.team.contains(&session.id),
        )
    }

    /// Where `session` is at work (web `workState`): `None` when it is not.
    pub fn work_state(&self, session: &SessionListItem) -> Option<Work> {
        let background = session.background.unwrap_or(0);
        match self.session_mark(session) {
            SessionMark::Waiting | SessionMark::Limited => Some(Work::Waiting),
            SessionMark::Working => Some(Work::Working),
            _ if background > session.background_queued.unwrap_or(0) => Some(Work::Working),
            _ if background > 0 => Some(Work::Waiting),
            _ => None,
        }
    }

    /// The words of `session`'s mark for assistive technology (web `stateMark` `label`): a
    /// session that works only because its linked sessions do says so.
    pub fn mark_label(&self, session: &SessionListItem) -> &'static str {
        let mark = self.session_mark(session);
        if mark == SessionMark::Working && !session.busy && !has_live_subagents(session) {
            "Its linked sessions are working"
        } else {
            mark.label()
        }
    }

    /// The state `session`'s row says in words (web `sessionStatus`, `web/sessions.js:1198-1261`),
    /// drawn in the Priority group `slot` (`None` outside Priority), `released` when its worktree
    /// is released. A session in Working says nothing more there; one with background commands
    /// says "Working" until they end, and "Run ended" only then.
    pub fn row_status(
        &self,
        session: &SessionListItem,
        slot: Option<Slot>,
        released: bool,
    ) -> Option<RowStatus> {
        let marked = self.marked(session);
        let unseen = self.finished_unseen(session);
        let unread = self.chat_unread(session);
        let mark = self.session_mark(session);

        if session.waiting {
            return Some(match (&session.approval, &session.card) {
                (Some(ask), _) if ask.form == Some(true) => {
                    RowStatus::labelled("Question", "Waiting for an answer")
                }
                (Some(_), _) => RowStatus::labelled("Approval", "Waiting for approval"),
                (None, Some(_)) => RowStatus::labelled("Input", "Waiting for input"),
                (None, None) => RowStatus::word("Waiting"),
            });
        }
        if session.is_failed() && (unseen || marked) {
            return Some(RowStatus {
                alert: true,
                ..RowStatus::labelled("Failed", "Failed, not read")
            });
        }
        let failed = failing_count(session);
        if failed > 0 {
            return Some(RowStatus {
                alert: true,
                ..RowStatus::word(if failed == 1 { "Agent failed" } else { "Agents failed" })
            });
        }
        if session.limited.is_some() {
            return Some(RowStatus::labelled("At limit", mark.label()));
        }
        let background = session.background.unwrap_or(0);
        if mark == SessionMark::Working || background > 0 {
            if mark != SessionMark::Working && session.background_queued == Some(background) {
                return Some(RowStatus::word("Queued"));
            }
            if slot == Some(Slot::Working) {
                return None;
            }
            let label = if mark == SessionMark::Working {
                self.mark_label(session)
            } else {
                "Running commands in the background"
            };
            return Some(RowStatus {
                indicated: true,
                ..RowStatus::labelled("Working", label)
            });
        }
        if session.is_failed() {
            return Some(RowStatus::word("Failed"));
        }
        if released {
            return Some(RowStatus::labelled("Released", "Worktree released, read-only"));
        }
        if unseen {
            return Some(RowStatus {
                shows_unread: true,
                ..RowStatus::word(if session.stopped.is_some() { "Stopped" } else { "Run ended" })
            });
        }
        (unread || marked).then(|| RowStatus {
            shows_unread: true,
            ..RowStatus::word(if unread { "New chat" } else { "Unread" })
        })
    }

    /// How many sessions that are not archived work and wait (web `workCounts`): the rail and
    /// Home count these.
    pub fn work_counts(&self) -> WorkCounts {
        let mut counts = WorkCounts::default();
        for session in self.state.sessions.iter().filter(|s| !s.is_archived()) {
            match self.work_state(session) {
                Some(Work::Working) => counts.working += 1,
                Some(Work::Waiting) => counts.waiting += 1,
                None => {}
            }
        }
        counts
    }

    /// The sessions that are not archived, in the order of the `Alt+1..9` shortcuts, Home, and
    /// the folded rail: pins first, then the Priority groups (Needs you in `need_order`, the
    /// others newest first). A sidebar search does not change it (web `workspaceOrder`).
    pub fn workspace_order(&self) -> Vec<&'a SessionListItem> {
        let state = self.state;
        // Those of the workspace that shows, as in the sidebar.
        let here = state.workspace_scope();
        let mut current: Vec<&'a SessionListItem> = state
            .sessions
            .iter()
            .filter(|s| !s.is_archived() && here.as_ref().is_none_or(|ids| ids.contains(&s.id)))
            .collect();
        current.sort_by(|a, b| b.updated_at.cmp(&a.updated_at).then_with(|| b.id.cmp(&a.id)));

        let by_id: HashMap<ConversationId, &'a SessionListItem> =
            current.iter().copied().map(|s| (s.id, s)).collect();
        let mut ordered: Vec<&'a SessionListItem> = state
            .pinned_sessions
            .iter()
            .filter_map(|id| by_id.get(id).copied())
            .collect();
        let mut slots: [Vec<&'a SessionListItem>; 4] = Default::default();
        for session in current {
            if state.pinned_sessions.contains(&session.id) {
                continue;
            }
            let at = match self.slot_of(session) {
                Slot::Needs => 0,
                Slot::Ready => 1,
                Slot::Working => 2,
                Slot::Quiet => 3,
            };
            slots[at].push(session);
        }
        slots[0].sort_by(|a, b| self.need_order(a, b));
        ordered.extend(slots.into_iter().flatten());
        ordered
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
            ..SeenClock::default()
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
        assert_eq!(
            clock,
            SeenClock { since: Some(1_000), offset_ms: Some(600), ..SeenClock::default() }
        );
        clock.on_hello(Some(9_000), 10_000);
        assert_eq!(
            clock,
            SeenClock { since: Some(1_000), offset_ms: Some(-1_000), ..SeenClock::default() }
        );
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

    /// X-83: a rename (a new `updated_at`, the same run) never makes a read session unread, in
    /// the one rule every row, tile, and menu uses (`Priority::unread`).
    #[test]
    fn t41_x83_rename_keeps_a_read_session_read() {
        let read = SessionListItem {
            id: 1,
            ended_at: Some(NOW - 10_000),
            updated_at: NOW - 9_000,
            ..SessionListItem::default()
        };
        let mut state = state_with(vec![read], &[(1, NOW - 9_000)], 0);
        let priority = Priority::new(&state);
        assert!(!priority.unread(&state.sessions[0]), "read");

        state.sessions[0].title = Some("Renamed".into());
        state.sessions[0].updated_at = NOW - 1_000;
        let priority = Priority::new(&state);
        assert!(!priority.unread(&state.sessions[0]), "read, then renamed");
        assert_eq!(priority.slot_of(&state.sessions[0]), Slot::Quiet);
    }

    /// X-84: Mark unread on a run that ended before `since` (old news by the seen rule) makes
    /// it unread, in Ready to read; a marked failed run needs the person; opening clears it.
    #[test]
    fn t41_x84_mark_unread_on_an_old_run() {
        let old = SessionListItem {
            id: 1,
            ended_at: Some(NOW - 50_000),
            updated_at: NOW - 50_000,
            ..SessionListItem::default()
        };
        let failed = SessionListItem {
            id: 2,
            failed: Some(true),
            ..old.clone()
        };
        let mut state = state_with(vec![old, failed], &[], NOW - 40_000);
        {
            let priority = Priority::new(&state);
            assert!(!priority.unread(&state.sessions[0]), "ended before since");
            assert_eq!(priority.slot_of(&state.sessions[1]), Slot::Quiet);
        }

        assert!(state.seen_clock.set_unread(1, true));
        assert!(state.seen_clock.set_unread(2, true));
        assert!(!state.seen_clock.set_unread(2, true), "a mark is set once");
        {
            let priority = Priority::new(&state);
            assert!(priority.unread(&state.sessions[0]), "marked unread");
            assert_eq!(priority.slot_of(&state.sessions[0]), Slot::Ready);
            assert_eq!(priority.need_of(&state.sessions[1]), Some(Need::Failed));
            assert_eq!(priority.slot_of(&state.sessions[1]), Slot::Needs);
        }
        let buckets = group_sessions_priority(&state);
        assert_eq!(ids(&buckets.ready_to_read), vec![1]);
        assert_eq!(ids(&buckets.needs_you), vec![2]);

        assert!(state.seen_clock.opened(1), "opening clears the mark");
        assert!(!Priority::new(&state).unread(&state.sessions[0]));
        crate::reducer::reset_server_scope(&mut state);
        assert!(!state.seen_clock.is_unread(2), "another server forgets the marks");
    }

    /// X-86: the work counts follow web `workCounts`: a call, a provider limit, and queued
    /// background commands wait; Pi, subagents, a linked session, and a running background
    /// command work; an archived or idle session counts in neither.
    #[test]
    fn t41_x86_work_counts_follow_web_work_state() {
        let s = |id| SessionListItem {
            id,
            updated_at: NOW - 1_000,
            ..SessionListItem::default()
        };
        let sessions = vec![
            SessionListItem { busy: true, ..s(1) },
            SessionListItem { waiting: true, approval: Some(approval("a", NOW)), ..s(2) },
            SessionListItem { limited: Some(NOW + 60_000), ..s(3) },
            SessionListItem { background: Some(2), background_queued: Some(2), ..s(4) },
            SessionListItem { background: Some(2), background_queued: Some(1), ..s(5) },
            SessionListItem { subagents: counts("waiting", 1), ..s(6) },
            s(7),
            SessionListItem { busy: true, linked_from: Some(LinkRef { id: 7 }), ..s(8) },
            SessionListItem { busy: true, archived: Some(true), ..s(9) },
            SessionListItem { ended_at: Some(NOW - 5_000), ..s(10) },
        ];
        let state = state_with(sessions, &[], 0);
        let work = Priority::new(&state).work_counts();
        assert_eq!(work, super::WorkCounts { working: 5, waiting: 3 });
        assert_eq!(work.total(), 8);
        assert_eq!(work.words(), "5 working · 3 waiting");
        assert_eq!(super::WorkCounts { working: 0, waiting: 1 }.words(), "1 waiting");
    }

    /// X-83: the shortcut order (Home, the folded rail, `Alt+1..9`) is pins, then the Priority
    /// groups, and a sidebar search does not change it (web `workspaceOrder`).
    #[test]
    fn t41_x83_workspace_order_ignores_the_sidebar_search() {
        let s = |id, updated_at| SessionListItem {
            id,
            title: Some(format!("s{id}")),
            updated_at,
            ..SessionListItem::default()
        };
        let mut state = state_with(
            vec![
                s(1, NOW - 9_000),
                SessionListItem { busy: true, ..s(2, NOW - 8_000) },
                SessionListItem { ended_at: Some(NOW - 7_000), ..s(3, NOW - 7_000) },
                SessionListItem { waiting: true, ..s(4, NOW - 6_000) },
                s(5, NOW - 5_000),
                SessionListItem { archived: Some(true), ..s(6, NOW) },
            ],
            &[],
            0,
        );
        state.pin_session(1);
        let order = |state: &AppState| ids(&state.ordered_sessions_for_shortcuts());
        assert_eq!(order(&state), vec![1, 4, 3, 2, 5]);
        state.sidebar_search = "s5".into();
        assert_eq!(order(&state), vec![1, 4, 3, 2, 5], "a search keeps the order");
    }

    /// X-150: `session_mark` matches web `stateMark` / `sessionMark` precedence and shapes across
    /// every state: waiting > limited > working (busy / live subagents / linked team) > failed
    /// (unread vs seen) > fresh > seen.
    #[test]
    fn t65_x150_session_mark_matches_web_precedence() {
        use super::{SessionMark, session_mark};

        let s = |id| SessionListItem {
            id,
            updated_at: NOW - 1_000,
            ..SessionListItem::default()
        };
        let sessions = vec![
            // Waiting beats limited, busy, and failed.
            SessionListItem {
                waiting: true,
                limited: Some(NOW + 60_000),
                busy: true,
                failed: Some(true),
                ..s(1)
            },
            // Approval brief without waiting flag still yields Waiting.
            SessionListItem {
                approval: Some(approval("a", NOW - 5_000)),
                ..s(2)
            },
            // Limited beats busy and failed, and is NOT an error.
            SessionListItem {
                limited: Some(NOW + 60_000),
                busy: true,
                failed: Some(true),
                ..s(3)
            },
            // Busy beats failed.
            SessionListItem {
                busy: true,
                failed: Some(true),
                ..s(4)
            },
            // Live subagent (waiting or working) yields Working.
            SessionListItem {
                subagents: counts("waiting", 1),
                ..s(5)
            },
            // Lead of a busy linked child yields Working.
            s(6),
            SessionListItem {
                busy: true,
                linked_from: Some(LinkRef { id: 6 }),
                ..s(7)
            },
            // Unseen failed run yields Failed.
            SessionListItem {
                failed: Some(true),
                ended_at: Some(NOW - 10_000),
                ..s(8)
            },
            // Seen failed run yields FailedSeen (hollow, not active Failed).
            SessionListItem {
                failed: Some(true),
                ended_at: Some(NOW - 10_000),
                ..s(9)
            },
            // Unseen finished run yields Fresh.
            SessionListItem {
                ended_at: Some(NOW - 10_000),
                ..s(10)
            },
            // Seen idle run (even with background commands) yields Seen.
            SessionListItem {
                ended_at: Some(NOW - 10_000),
                background: Some(1),
                ..s(11)
            },
            // Failed subagents alone do not mark the session run itself as Failed.
            SessionListItem {
                subagents: counts("failed", 1),
                ended_at: Some(NOW - 10_000),
                ..s(12)
            },
        ];

        let mut state = state_with(
            sessions,
            &[(9, NOW - 5_000), (11, NOW - 5_000), (12, NOW - 5_000)],
            NOW - 40_000,
        );
        let expected = [
            (1, SessionMark::Waiting, "waiting"),
            (2, SessionMark::Waiting, "waiting"),
            (3, SessionMark::Limited, "limited"),
            (4, SessionMark::Working, "working"),
            (5, SessionMark::Working, "working"),
            (6, SessionMark::Working, "working"),
            (7, SessionMark::Working, "working"),
            (8, SessionMark::Failed, "failed"),
            (9, SessionMark::FailedSeen, "failed seen"),
            (10, SessionMark::Fresh, "fresh"),
            (11, SessionMark::Seen, "seen"),
            (12, SessionMark::Seen, "seen"),
        ];

        {
            let priority = Priority::new(&state);
            for (id, want, shape) in expected {
                let sess = state.session_by_id(id).expect("session");
                let got = priority.session_mark(sess);
                assert_eq!(got, want, "session {id}");
                assert_eq!(got.shape(), shape, "session {id} shape");
            }
        }

        // Marking a seen failed run unread restores solid Failed; marking a seen idle run unread
        // makes it Fresh.
        state.seen_clock.set_unread(9, true);
        state.seen_clock.set_unread(11, true);
        let priority = Priority::new(&state);
        assert_eq!(
            priority.session_mark(state.session_by_id(9).unwrap()),
            SessionMark::Failed
        );
        assert_eq!(
            priority.session_mark(state.session_by_id(11).unwrap()),
            SessionMark::Fresh
        );

        // Free function matches Priority::session_mark.
        assert_eq!(
            session_mark(
                state.session_by_id(9).unwrap(),
                false,
                NOW - 5_000,
                Some(NOW - 40_000),
                Some(NOW),
                false,
            ),
            SessionMark::FailedSeen
        );
    }

    /// OWN-1b: web `sessionStatus` (`web/sessions.js:1198-1261`), case by case: the word, its
    /// label, and when "Run ended" shows.
    #[test]
    fn own1b_row_status_matches_web_session_status() {
        let s = |id| SessionListItem {
            id,
            updated_at: NOW - 1_000,
            ended_at: Some(NOW - 5_000),
            ..SessionListItem::default()
        };
        let mut counts_working = HashMap::new();
        counts_working.insert("working".to_string(), 1);
        let mut counts_failed = HashMap::new();
        counts_failed.insert("failed".to_string(), 2);
        let sessions = vec![
            SessionListItem { background: Some(3), ..s(1) },
            SessionListItem { background: Some(2), background_queued: Some(2), ..s(2) },
            SessionListItem { busy: true, ..s(3) },
            SessionListItem { subagents: Some(counts_working), ..s(4) },
            SessionListItem { busy: true, ..s(5) },
            SessionListItem { linked_from: Some(LinkRef { id: 6 }), ..s(51) },
            s(6),
            s(7),
            SessionListItem { subagents: Some(counts_failed), ..s(8) },
            SessionListItem { limited: Some(NOW + 60_000), ..s(9) },
            SessionListItem { waiting: true, approval: Some(approval("a", 1)), ..s(10) },
        ];
        // 51 works for its lead 6; 7 ended after the person last looked.
        let mut sessions = sessions;
        sessions.iter_mut().find(|x| x.id == 51).unwrap().busy = true;
        let seen: Vec<(u64, u64)> = [1, 2, 3, 4, 5, 51, 6, 8, 9, 10]
            .into_iter()
            .map(|id| (id, NOW))
            .collect();
        let state = state_with(sessions, &seen, 0);
        let p = Priority::at(&state, super::local_now_ms());
        let st = |id: u64, slot: Option<Slot>| {
            let sess = state.sessions.iter().find(|x| x.id == id).unwrap();
            p.row_status(sess, slot, false).map(|r| (r.text, r.label()))
        };

        assert_eq!(st(1, None), Some(("Working", "Running commands in the background")));
        assert_eq!(st(1, Some(Slot::Working)), None, "Working says it already");
        assert_eq!(st(2, None), Some(("Queued", "Queued")));
        assert_eq!(st(3, None), Some(("Working", "Working")));
        assert_eq!(st(4, Some(Slot::Ready)), Some(("Working", "Working")));
        assert_eq!(st(6, None), Some(("Working", "Its linked sessions are working")));
        assert_eq!(st(7, None), Some(("Run ended", "Run ended")));
        assert_eq!(st(8, None), Some(("Agents failed", "Agents failed")));
        assert_eq!(st(9, None), Some(("At limit", "Waiting to retry")));
        assert_eq!(st(10, None), Some(("Approval", "Waiting for approval")));
        let lead = state.sessions.iter().find(|x| x.id == 6).unwrap();
        assert_eq!(p.mark_label(lead), "Its linked sessions are working");
        let busy = state.sessions.iter().find(|x| x.id == 5).unwrap();
        assert_eq!(p.mark_label(busy), "Working");
    }
}
