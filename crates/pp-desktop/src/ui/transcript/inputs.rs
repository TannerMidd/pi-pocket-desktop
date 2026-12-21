//! Dependencies of the mounted conversation, apart from its structural and reading revisions.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};

use pp_protocol::types::{
    ClientBlock, ClientEntry, ConversationId, SubagentSummary, SurfaceView, ToolDecision,
};
use pp_state::{ActivityItem, RoomState};
use rune::LiveText;

use super::live::{format_live_duration, live_now_ms};
use super::live_memo_second;
use crate::app_state::DesktopState;
use crate::ui::markdown::may_have_diff;
use crate::ui::memo_versions::{code_version, unordered};

#[derive(Default)]
pub(crate) struct TranscriptInputs {
    has_thinking: Cell<bool>,
    has_diff: Cell<bool>,
    settings: Cell<(u8, u8)>,
    settings_revision: Cell<u64>,
    clock_scope: Cell<Option<(ConversationId, u64, u64)>>,
    timers: RefCell<HashMap<u64, LiveText>>,
    second: Cell<Option<i64>>,
    #[cfg(any(test, feature = "perf"))]
    pub(crate) columns: Cell<u64>,
    #[cfg(any(test, feature = "perf"))]
    pub(crate) rows: Cell<u64>,
}

impl TranscriptInputs {
    // Only settings with readers in the last column can invalidate it. New readers build
    // with the current values on the next structural change, even after a session switch.
    pub(super) fn settings_key(&self, s: &DesktopState) -> u64 {
        let current = (s.app.thinking_mode as u8, s.app.diff_layout as u8);
        let previous = self.settings.replace(current);
        if (self.has_thinking.get() && current.0 != previous.0)
            || (self.has_diff.get() && current.1 != previous.1)
        {
            self.settings_revision
                .set(self.settings_revision.get().wrapping_add(1));
        }
        self.settings_revision.get()
    }

    pub(super) fn begin_column(&self) {
        self.has_thinking.set(false);
        self.has_diff.set(false);
        #[cfg(any(test, feature = "perf"))]
        self.columns.set(self.columns.get().wrapping_add(1));
    }

    pub(super) fn built_row(&self) {
        #[cfg(any(test, feature = "perf"))]
        self.rows.set(self.rows.get().wrapping_add(1));
    }

    pub(super) fn tick(&self, s: &DesktopState, room: &RoomState) {
        // Reused activity memos refer to these same LiveText handles. Drop the bindings
        // only when the corresponding structural version of every group also changes.
        let scope = Some((room.header.id, room.full_view_rev, room.entries_rev));
        if self.clock_scope.replace(scope) != scope {
            self.timers.borrow_mut().clear();
            self.second.set(None);
        }
        let second = live_memo_second(s, room);
        if self.second.replace(second) == second || second.is_none() {
            return;
        }
        let timers = self.timers.borrow();
        if !timers.is_empty() {
            let now = live_now_ms(s, room);
            let now = s.app.seen_clock.server_now(now).unwrap_or(now);
            for (&start, text) in timers.iter() {
                text.set_instant(
                    now.checked_sub(start)
                        .map(format_live_duration)
                        .unwrap_or_default(),
                );
            }
        }
    }

    pub(super) fn timer(&self, start: u64, label: &str) -> LiveText {
        self.timers
            .borrow_mut()
            .entry(start)
            .or_insert_with(|| LiveText::new(label))
            .clone()
    }

    pub(super) fn thinking_key(&self, s: &DesktopState, present: bool) -> Option<u8> {
        if present {
            self.has_thinking.set(true);
            Some(s.app.thinking_mode as u8)
        } else {
            None
        }
    }

    pub(super) fn entry_key(
        &self,
        s: &DesktopState,
        pane: &str,
        entry: &ClientEntry,
        run: Option<&[ClientBlock]>,
    ) -> (u64, Option<u8>, Option<u8>) {
        let (thinking, diff) = match entry {
            ClientEntry::Assistant { blocks, .. } => {
                let blocks = run.unwrap_or(blocks);
                (
                    blocks
                        .iter()
                        .any(|b| matches!(b, ClientBlock::Thinking { .. })),
                    blocks
                        .iter()
                        .any(|b| matches!(b, ClientBlock::Text { text } if may_have_diff(text))),
                )
            }
            ClientEntry::User { text, .. }
            | ClientEntry::Note { text, .. }
            | ClientEntry::TurnNote { text, .. }
            | ClientEntry::Compaction { summary: text, .. } => (false, may_have_diff(text)),
            ClientEntry::Reset { text, .. } => (false, text.as_deref().is_some_and(may_have_diff)),
            _ => (false, false),
        };
        if diff {
            self.has_diff.set(true);
        }
        let code = code_version(s, |key| {
            let Some(key) = key.strip_prefix(pane) else {
                return false;
            };
            ["-md-", "-div-", "-agent-"].into_iter().any(|prefix| {
                key.strip_prefix(prefix)
                    .and_then(|tail| tail.split_once('-'))
                    .and_then(|(id, _)| id.parse::<u64>().ok())
                    == Some(entry.id())
            })
        });
        (
            code,
            self.thinking_key(s, thinking),
            diff.then_some(s.app.diff_layout as u8),
        )
    }
}

pub(super) fn tool_copy_key(
    s: &DesktopState,
    conv: ConversationId,
    items: &[ActivityItem<'_>],
) -> u64 {
    code_version(s, |key| {
        let Some(step) = key.strip_prefix("step:").and_then(|v| v.split_once(':')) else {
            return false;
        };
        step.0.parse().ok() == Some(conv)
            && step
                .1
                .split_once('-')
                .and_then(|(id, _)| id.parse::<u64>().ok())
                .is_some_and(|id| items.iter().any(|item| super::item_entry_id(item) == id))
    })
}

// The server versions own the component tree and data. Optimistic inputs live on the window,
// including the full Rune edit (selection, focus and IME), not merely its text length.
fn surface_key(s: &DesktopState, surface: &SurfaceView) -> u64 {
    let mut h = DefaultHasher::new();
    let id = &surface.id;
    (
        id,
        &surface.call_id,
        surface.rev,
        surface.pv,
        &surface.title,
        &surface.status,
        surface.waiting,
        &surface.who,
        &surface.by,
        unordered(surface.can.iter()),
    )
        .hash(&mut h);
    s.surface_error.get(id).hash(&mut h);
    s.surface_confirm
        .as_ref()
        .filter(|(sid, ..)| sid == id)
        .hash(&mut h);
    s.surface_busy
        .get(id)
        .map(|m| unordered(m.iter()))
        .hash(&mut h);
    s.surface_pending
        .get(id)
        .map(|m| unordered(m.iter()))
        .hash(&mut h);
    unordered(s.surface_text_edits.iter().filter(|(key, _)| {
        key.strip_prefix(id.as_str())
            .is_some_and(|r| r.starts_with(':'))
    }))
    .hash(&mut h);
    h.finish()
}

pub(super) fn surfaces_key(
    s: &DesktopState,
    room: &RoomState,
    include: impl Fn(&str) -> bool,
) -> u64 {
    unordered(
        room.surfaces
            .values()
            .filter(|sv| !sv.call_id.is_empty() && include(&sv.call_id))
            .map(|sv| surface_key(s, sv)),
    )
}

fn decision_key(d: &ToolDecision) -> impl Hash + '_ {
    (d.allow, d.ask, &d.by)
}

fn agent_key(a: &SubagentSummary) -> impl Hash + '_ {
    (
        &a.name,
        a.conversation_id,
        a.waiting,
        a.busy,
        a.stopped,
        a.failed,
        a.asked_at,
        a.answered_at,
    )
}

// These inputs change independently of entries_rev. Scan the room once for the column,
// then only look up the calls in each group when the column actually rebuilds.
#[derive(Clone, Copy, Hash)]
pub(super) struct ToolKeys {
    slots: u64,
    decisions: u64,
    outcomes: u64,
}

impl ToolKeys {
    pub(super) fn new(room: &RoomState) -> Self {
        let mut h = DefaultHasher::new();
        for approval in &room.approvals {
            if let Some(id) = approval.call_id.as_deref().filter(|id| !id.is_empty()) {
                (id, approval.form.is_some()).hash(&mut h);
            }
        }
        room.subagents.len().hash(&mut h);
        for agent in &room.subagents {
            agent_key(agent).hash(&mut h);
        }
        Self {
            slots: tool_slots_key(room),
            decisions: unordered(room.decisions.iter().map(|(id, d)| (id, decision_key(d)))),
            outcomes: h.finish(),
        }
    }

    pub(super) fn group(self, room: &RoomState, items: &[ActivityItem<'_>]) -> u64 {
        let mut h = DefaultHasher::new();
        let mut has_slot = false;
        for item in items {
            let (id, name) = match item {
                ActivityItem::Tool {
                    call_id,
                    name,
                    args,
                    live_slot,
                    ..
                } => {
                    has_slot |= live_slot.is_some();
                    if !call_id.is_empty() {
                        room.approvals
                            .iter()
                            .find(|a| a.call_id.as_deref() == Some(*call_id))
                            .map(|a| a.form.is_some())
                            .hash(&mut h);
                    }
                    if name.eq_ignore_ascii_case("subagent") {
                        args.get("name")
                            .and_then(|v| v.as_str())
                            .and_then(|name| room.subagents.iter().find(|a| a.name == name))
                            .map(agent_key)
                            .hash(&mut h);
                    }
                    (*call_id, *name)
                }
                ActivityItem::OrphanToolResult {
                    entry: ClientEntry::ToolResult { call_id, name, .. },
                } => (call_id.as_str(), name.as_str()),
                _ => continue,
            };
            let decision = room.decision(id);
            decision.map(decision_key).hash(&mut h);
            // Codemode can inherit a nested call's decision. Avoid rescanning the map per script.
            if decision.is_none() && name.eq_ignore_ascii_case("codemode") {
                self.decisions.hash(&mut h);
            }
        }
        has_slot.then_some(self.slots).hash(&mut h);
        h.finish()
    }
}

fn tool_slots_key(room: &RoomState) -> u64 {
    let mut h = DefaultHasher::new();
    for slot in &room.live.tools {
        if room.entries.has_paired_call(&slot.call_id) {
            (
                &slot.call_id,
                &slot.status,
                &slot.name,
                slot.task_id,
                &slot.output,
                &slot.details,
            )
                .hash(&mut h);
        }
    }
    h.finish()
}
