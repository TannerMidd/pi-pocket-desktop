//! Dictation state machine and draft reconciliation (`web/voice.js` parity).

use pp_protocol::types::{ConversationId, HushStatus};
use rune::TextEdit;
use serde_json::Value;

use crate::dictation::Waveform;
use crate::ui::server_compat::{ServerFeature, server_feature_available};
use crate::worker::BackendCommand;

use super::{DesktopState, has_extension_named};

/// Exact web strings (`web/voice.js:679-689`, `PAR-10.md`).
pub const MIC_ARIA_LABEL: &str = "Dictate";
pub const MIC_TITLE_READY: &str = "Dictate with Hush (Alt+V)";
pub const MIC_TITLE_LISTENING: &str = "Listening: tap to stop (Alt+V)";
pub const MIC_TITLE_INSTALLING: &str = "Hush is setting up…";
pub const DICTATION_HINT_TEXT: &str =
    "Listening. The last words can still change. The mic stops it.";

/// Which message box a dictation session is writing into.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DictationTarget {
    Session(ConversationId),
    Pip,
}

/// How the mic button should render for a given message box.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MicButtonState {
    /// Hush is not set up (or unavailable / viewer role / hidden): do not render the button.
    Hidden,
    /// Hush setup is under way (or the box is currently sending): render disabled.
    Disabled { title: String },
    /// Ready to start or currently listening.
    Ready {
        listening: bool,
        title: &'static str,
    },
}

#[derive(Debug, Clone)]
struct DictationBase {
    before: String,
    after: String,
}

/// Active or stopping dictation session writing into one box.
#[derive(Debug, Clone)]
struct ActiveDictation {
    session_id: u64,
    target: DictationTarget,
    waveform: Waveform,
    base: DictationBase,
    from: usize,
    seen: usize,
    pending: usize,
    written: String,
    selection: (usize, usize),
    span: (usize, usize),
    moving: bool,
}

#[derive(Debug, Default)]
enum DictationPhase {
    #[default]
    Idle,
    Listening(ActiveDictation),
    /// User asked to stop (without dropping): mic is closed, waiting for Hush's `end: true` reply.
    Stopping(ActiveDictation),
}

/// All dictation state owned by [`DesktopState`].
#[derive(Debug, Default)]
pub struct DictationState {
    pub hush_status: Option<HushStatus>,
    next_session_id: u64,
    phase: DictationPhase,
}

impl DictationState {
    /// Allocates a unique dictation session id shared between composer dictation and Assistant mode.
    pub fn allocate_session_id(&mut self) -> u64 {
        self.next_session_id = self.next_session_id.saturating_add(1);
        self.next_session_id
    }

    pub fn is_listening(&self) -> bool {
        matches!(self.phase, DictationPhase::Listening(_))
    }

    pub fn is_listening_for(&self, target: DictationTarget) -> bool {
        matches!(&self.phase, DictationPhase::Listening(a) if a.target == target)
    }

    pub fn waveform(&self) -> Option<Waveform> {
        match &self.phase {
            DictationPhase::Listening(active) => Some(active.waveform),
            _ => None,
        }
    }

    pub(super) fn update_waveform(&mut self, session_id: u64, waveform: Waveform) -> bool {
        if let DictationPhase::Listening(active) = &mut self.phase
            && active.session_id == session_id
            && active.waveform != waveform
        {
            active.waveform = waveform;
            return true;
        }
        false
    }

    pub fn active_target(&self) -> Option<DictationTarget> {
        match &self.phase {
            DictationPhase::Listening(a) | DictationPhase::Stopping(a) => Some(a.target),
            DictationPhase::Idle => None,
        }
    }

    pub fn active_session_id(&self) -> Option<u64> {
        match &self.phase {
            DictationPhase::Listening(a) | DictationPhase::Stopping(a) => Some(a.session_id),
            DictationPhase::Idle => None,
        }
    }

    pub fn hush_ready(&self) -> bool {
        self.hush_status
            .as_ref()
            .is_some_and(|st| st.model.state == "ready")
    }

    pub fn hush_installing(&self) -> bool {
        self.hush_status
            .as_ref()
            .is_some_and(|st| st.model.state == "installing")
    }
}

/// Whether the server exposes the Hush extension and this user can steer/dictate.
pub(crate) fn hush_extension_present(s: &DesktopState) -> bool {
    if s.app.user.role.eq_ignore_ascii_case("viewer")
        || !server_feature_available(s, ServerFeature::VoiceDictation)
    {
        return false;
    }
    s.app.server_meta.ui.iter().any(|m| m.module == "hush")
        || has_extension_named(&s.app.server_meta.extensions, "hush")
        || s.dictation.hush_status.is_some()
}

fn can_write_session(s: &DesktopState, conv_id: ConversationId) -> bool {
    if s.app.user.role.eq_ignore_ascii_case("viewer") {
        return false;
    }
    let Some(room) = s.app.rooms.get(&conv_id) else {
        return false;
    };
    if room.missing.is_some() || room.header.worktree_released.is_some() {
        return false;
    }
    if room.turns.on {
        let driver = room.turns.driver.as_deref().unwrap_or("");
        if !driver.is_empty() && driver != s.app.user.id {
            return false;
        }
    }
    true
}

/// Common head and tail byte lengths shared by `a` and `b` at valid UTF-8 char boundaries
/// (`web/voice.js:158-176`).
fn common_prefix_suffix_bytes(a: &str, b: &str) -> (usize, usize) {
    let mut head = 0;
    for (ca, cb) in a.chars().zip(b.chars()) {
        if ca != cb {
            break;
        }
        head += ca.len_utf8();
    }

    let mut tail = 0;
    for (ca, cb) in a.chars().rev().zip(b.chars().rev()) {
        if ca != cb {
            break;
        }
        tail += ca.len_utf8();
    }
    (head, tail)
}

fn ends_with_sentence_punct(text: &str) -> bool {
    text.trim_end().ends_with(['.', '!', '?'])
}

fn capitalize_first(words: &str) -> String {
    let mut chars = words.chars();
    let Some(first) = chars.next() else {
        return String::new();
    };
    let mut out = String::with_capacity(words.len());
    for upper in first.to_uppercase() {
        out.push(upper);
    }
    out.push_str(chars.as_str());
    out
}

/// Inserts `words` between `before` and `after`, adding spacing where words would touch and
/// capitalizing sentence starts (`web/voice.js:179-192`).
pub(crate) fn join_dictated(before: &str, words: &str, after: &str) -> (String, usize) {
    if words.is_empty() {
        return (format!("{before}{after}"), before.len());
    }

    let start = if before.chars().last().is_some_and(|c| !c.is_whitespace()) {
        " "
    } else {
        ""
    };
    let end = if after.chars().next().is_some_and(|c| {
        !c.is_whitespace() && !matches!(c, '.' | ',' | ';' | ':' | '!' | '?' | ')')
    }) {
        " "
    } else {
        ""
    };
    let capital = before.trim().is_empty() || ends_with_sentence_punct(before);
    let said = if capital {
        capitalize_first(words)
    } else {
        words.to_string()
    };

    let head = format!("{before}{start}{said}");
    let at = head.len();
    let value = format!("{head}{end}{after}");
    (value, at)
}

fn clamp_char_boundary(s: &str, idx: usize) -> usize {
    let mut at = idx.min(s.len());
    while at > 0 && !s.is_char_boundary(at) {
        at -= 1;
    }
    at
}

fn selection_range(edit: &TextEdit) -> (usize, usize) {
    let a = clamp_char_boundary(&edit.text, edit.anchor);
    let b = clamp_char_boundary(&edit.text, edit.focus);
    (a.min(b), a.max(b))
}

fn rebase_from_edit(edit: &TextEdit, seen: usize) -> (DictationBase, usize, bool) {
    let (mut start, mut end) = if edit.focused {
        selection_range(edit)
    } else {
        (edit.text.len(), edit.text.len())
    };
    for r in super::inline_quotes(edit) {
        if start <= r.end && end >= r.start {
            start = (r.end + 1).min(edit.text.len());
            end = start;
        }
    }
    (
        DictationBase {
            before: edit.text[..start].to_string(),
            after: edit.text[end..].to_string(),
        },
        seen,
        false,
    )
}

impl DesktopState {
    fn edit_for_target(&self, target: DictationTarget) -> Option<&TextEdit> {
        match target {
            DictationTarget::Session(cid) if self.app.active_session == Some(cid) => {
                Some(&self.composer_edit)
            }
            DictationTarget::Session(_) => None,
            DictationTarget::Pip => Some(&self.pip_edit),
        }
    }

    fn edit_for_target_mut(&mut self, target: DictationTarget) -> Option<&mut TextEdit> {
        match target {
            DictationTarget::Session(cid) if self.app.active_session == Some(cid) => {
                Some(&mut self.composer_edit)
            }
            DictationTarget::Session(_) => None,
            DictationTarget::Pip => Some(&mut self.pip_edit),
        }
    }

    /// Computes how the mic button renders for the session composer.
    pub fn session_mic_button_state(&self, room_id: ConversationId) -> MicButtonState {
        let listening = self
            .dictation
            .is_listening_for(DictationTarget::Session(room_id));
        if listening {
            return MicButtonState::Ready {
                listening: true,
                title: MIC_TITLE_LISTENING,
            };
        }
        if !can_write_session(self, room_id) {
            return MicButtonState::Hidden;
        }
        if self.dictation.hush_ready() {
            if self.is_sending(room_id) {
                MicButtonState::Disabled {
                    title: MIC_TITLE_READY.to_string(),
                }
            } else {
                MicButtonState::Ready {
                    listening: false,
                    title: MIC_TITLE_READY,
                }
            }
        } else if self.dictation.hush_installing() {
            let detail = self
                .dictation
                .hush_status
                .as_ref()
                .map(|st| st.model.detail.trim())
                .filter(|d| !d.is_empty())
                .unwrap_or(MIC_TITLE_INSTALLING);
            MicButtonState::Disabled {
                title: detail.to_string(),
            }
        } else {
            MicButtonState::Hidden
        }
    }

    /// Computes how the mic button renders for the PiP inspector composer.
    pub fn pip_mic_button_state(&self) -> MicButtonState {
        let listening = self.dictation.is_listening_for(DictationTarget::Pip);
        if listening {
            return MicButtonState::Ready {
                listening: true,
                title: MIC_TITLE_LISTENING,
            };
        }
        if self.app.user.role.eq_ignore_ascii_case("viewer") {
            return MicButtonState::Hidden;
        }
        if self.dictation.hush_ready() {
            MicButtonState::Ready {
                listening: false,
                title: MIC_TITLE_READY,
            }
        } else if self.dictation.hush_installing() {
            let detail = self
                .dictation
                .hush_status
                .as_ref()
                .map(|st| st.model.detail.trim())
                .filter(|d| !d.is_empty())
                .unwrap_or(MIC_TITLE_INSTALLING);
            MicButtonState::Disabled {
                title: detail.to_string(),
            }
        } else {
            MicButtonState::Hidden
        }
    }

    /// `true` when the active session's message box is currently dictating.
    pub fn is_dictating_session(&self, room_id: ConversationId) -> bool {
        self.dictation
            .is_listening_for(DictationTarget::Session(room_id))
    }

    /// `true` when PiP's message box is currently dictating.
    pub fn is_dictating_pip(&self) -> bool {
        self.dictation.is_listening_for(DictationTarget::Pip)
    }

    /// Requests `GET /api/x/hush/status` when Hush is present on this server.
    pub fn maybe_load_hush_status(&mut self) {
        if !self.app.demo_mode && hush_extension_present(self) {
            self.send_command(BackendCommand::LoadHushStatus);
        }
    }

    /// Applies a fetched `HushStatus`.
    pub fn on_hush_status_loaded(&mut self, status: HushStatus) {
        self.dictation.hush_status = Some(status);
    }

    /// Handles SSE `ext` events emitted by `hush.ts` (`status`, `loaded`, `unloaded`, etc.).
    pub fn handle_hush_ext_event(&mut self, event_name: &str, data: &Value) {
        match event_name {
            "status" => {
                if let Ok(status) = serde_json::from_value::<HushStatus>(data.clone()) {
                    self.dictation.hush_status = Some(status);
                }
            }
            "unloaded" | "disabled" => {
                self.dictation.hush_status = None;
                self.stop_dictation(true);
            }
            "loaded" | "reloaded" | "enabled" => {
                self.maybe_load_hush_status();
            }
            _ => {}
        }
    }

    /// Toggles dictation for `target`: starts if idle (or switches from another box), stops
    /// cleanly (keeping what was heard) if already listening on `target`.
    pub fn toggle_dictation(&mut self, target: DictationTarget) -> bool {
        if self.dictation.is_listening_for(target) {
            self.stop_dictation(false);
            return true;
        }
        self.start_dictation(target)
    }

    /// `Alt+V`: toggles dictation in PiP's box while PiP shows, otherwise in the active session's
    /// message box (`web/voice.js:141-152`). Returns `false` when no box can dictate.
    pub fn toggle_dictation_newest_box(&mut self) -> bool {
        if self.app.launcher_open || self.overlay.is_some() || self.app.active_modal.is_some() {
            return false;
        }
        let target = if self.is_pip_panel_open() {
            DictationTarget::Pip
        } else if self.workspace_board.is_none()
            && let Some(cid) = self.app.active_session
            && can_write_session(self, cid)
        {
            DictationTarget::Session(cid)
        } else {
            return false;
        };

        if self.dictation.is_listening_for(target) {
            self.stop_dictation(false);
            return true;
        }
        self.start_dictation(target)
    }

    /// Starts dictation into `target` if Hush is ready and the box can accept input.
    /// Stops any other active or stopping dictation first so only one listens in the whole app.
    pub fn start_dictation(&mut self, target: DictationTarget) -> bool {
        if !self.dictation.hush_ready() {
            return false;
        }
        match target {
            DictationTarget::Session(cid) => {
                if self.app.active_session != Some(cid)
                    || self.is_sending(cid)
                    || !can_write_session(self, cid)
                {
                    return false;
                }
            }
            DictationTarget::Pip => {
                if self.app.user.role.eq_ignore_ascii_case("viewer") {
                    return false;
                }
            }
        }

        // One dictation at a time: end any prior session first (`web/voice.js:312-315`).
        if self.dictation.active_session_id().is_some() {
            self.stop_dictation(true);
        }
        if self.assistant.dictation_session_id.is_some() {
            self.cancel_assistant_hold(None);
        }

        let Some(edit) = self.edit_for_target(target) else {
            return false;
        };
        let (base, from, moving) = rebase_from_edit(edit, 0);
        let written = edit.text.clone();
        let selection = selection_range(edit);

        self.dictation.next_session_id = self.dictation.next_session_id.saturating_add(1);
        let session_id = self.dictation.next_session_id;
        self.dictation.phase = DictationPhase::Listening(ActiveDictation {
            session_id,
            target,
            waveform: Waveform::default(),
            base,
            from,
            seen: 0,
            pending: 0,
            written,
            selection,
            span: (0, 0),
            moving,
        });
        if matches!(target, DictationTarget::Session(_)) {
            self.reset_history_browsing();
        }
        self.send_command(BackendCommand::StartDictation { session_id });
        true
    }

    /// Stops dictation.
    /// - `drop == false`: releases the microphone and waits for Hush's final `end: true` words.
    /// - `drop == true`: aborts immediately and discards any words not yet delivered.
    pub fn stop_dictation(&mut self, drop_pending: bool) {
        let prev = std::mem::replace(&mut self.dictation.phase, DictationPhase::Idle);
        match prev {
            DictationPhase::Idle => {}
            DictationPhase::Listening(active) => {
                let session_id = active.session_id;
                if drop_pending {
                    self.send_command(BackendCommand::AbortDictation { session_id });
                } else {
                    self.dictation.phase = DictationPhase::Stopping(active);
                    self.send_command(BackendCommand::StopDictation { session_id });
                }
            }
            DictationPhase::Stopping(active) => {
                let session_id = active.session_id;
                if drop_pending {
                    self.send_command(BackendCommand::AbortDictation { session_id });
                } else {
                    self.dictation.phase = DictationPhase::Stopping(active);
                }
            }
        }
    }

    /// Stops dictation if it belongs to `target`.
    pub fn stop_dictation_for_target(&mut self, target: DictationTarget, drop_pending: bool) {
        if self.dictation.active_target() == Some(target) {
            self.stop_dictation(drop_pending);
        }
    }

    /// Stops dictation when leaving a session composer (switching session, board opening, or
    /// losing write access).
    pub fn stop_session_dictation_if_leaving(&mut self) {
        if let Some(DictationTarget::Session(cid)) = self.dictation.active_target() {
            let still_shown = self.workspace_board.is_none()
                && self.app.active_session == Some(cid)
                && can_write_session(self, cid);
            if !still_shown {
                self.stop_dictation(true);
            }
        }
    }

    /// Stops PiP dictation if both the floating PiP overlay and docked PiP inspector are closed.
    pub fn stop_pip_dictation_if_closed(&mut self) {
        if self.dictation.active_target() == Some(DictationTarget::Pip)
            && !self.is_pip_panel_open()
        {
            self.stop_dictation(true);
        }
    }

    /// Called when the window loses focus (`App::on_focus(false)`): stops cleanly and keeps
    /// what was heard, matching web `visibilitychange` (`web/voice.js:491`).
    pub fn on_window_blur_dictation(&mut self) {
        if self.dictation.is_listening() {
            self.stop_dictation(false);
        }
    }

    /// Applies an incremental Hush transcript update (`final_text` cumulative list + current `partial`)
    /// into the target box's draft (`web/voice.js:386-434`).
    pub fn on_dictation_result(&mut self, session_id: u64, final_text: &[String], partial: &str) {
        let mut active = match std::mem::replace(&mut self.dictation.phase, DictationPhase::Idle) {
            DictationPhase::Listening(a) if a.session_id == session_id => (a, false),
            DictationPhase::Stopping(a) if a.session_id == session_id => (a, true),
            other => {
                self.dictation.phase = other;
                return;
            }
        };

        let target = active.0.target;
        let is_stopping = active.1;

        let Some(edit) = self.edit_for_target(target) else {
            // The box is no longer on screen: drop this session.
            self.send_command(BackendCommand::AbortDictation { session_id });
            return;
        };

        let cur_text = edit.text.clone();
        let cur_focused = edit.focused;
        let cur_sel = selection_range(edit);

        // Detect whether the user edited the box or moved the caret since our last write.
        if cur_text != active.0.written || (cur_focused && cur_sel != active.0.selection) {
            let (s, e) = active.0.span;
            let (head, tail) = common_prefix_suffix_bytes(&active.0.written, &cur_text);
            let after = cur_text == active.0.written || head >= e;
            let before = !after && active.0.written.len().saturating_sub(tail) <= s;

            if active.0.pending >= active.0.seen || !(after || before) {
                let (base, from, moving) = rebase_from_edit(edit, active.0.seen);
                active.0.base = base;
                active.0.from = from;
                active.0.moving = moving;
            } else {
                let shift: isize = if before {
                    cur_text.len() as isize - active.0.written.len() as isize
                } else {
                    0
                };
                let new_s = clamp_char_boundary(&cur_text, (s as isize + shift).max(0) as usize);
                let new_e = clamp_char_boundary(&cur_text, (e as isize + shift).max(0) as usize);
                active.0.base = DictationBase {
                    before: cur_text[..new_s].to_string(),
                    after: cur_text[new_e..].to_string(),
                };
                active.0.from = active.0.pending;
                active.0.moving = true;
            }
        }

        let first = final_text.len();
        let from = active.0.from.min(first);
        let settled_parts: Vec<&str> = final_text[from..]
            .iter()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .collect();
        let settled = settled_parts.join(" ");
        let coming = partial.trim();

        let all = match (settled.is_empty(), coming.is_empty()) {
            (true, true) => String::new(),
            (false, true) => settled.clone(),
            (true, false) => coming.to_string(),
            (false, false) => format!("{settled} {coming}"),
        };

        let (value, at) = join_dictated(&active.0.base.before, &all, &active.0.base.after);
        let start = if settled.is_empty() {
            let space = usize::from(
                !all.is_empty()
                    && active
                        .0
                        .base
                        .before
                        .chars()
                        .last()
                        .is_some_and(|c| !c.is_whitespace()),
            );
            active.0.base.before.len() + space
        } else {
            let (_, settled_at) =
                join_dictated(&active.0.base.before, &settled, &active.0.base.after);
            settled_at + usize::from(!coming.is_empty())
        };

        let was = cur_text.len().saturating_sub(active.0.base.after.len());
        let now = value.len().saturating_sub(active.0.base.after.len());

        let results_len = first + usize::from(!coming.is_empty());
        active.0.seen = results_len;
        active.0.pending = first;
        active.0.span = (start.min(at), at);
        active.0.written = value.clone();

        let new_sel = if cur_focused {
            if active.0.moving {
                let place = |pt: usize| {
                    let next = if pt >= was {
                        pt.saturating_add(now).saturating_sub(was)
                    } else {
                        pt.min(now)
                    };
                    clamp_char_boundary(&value, next)
                };
                (place(cur_sel.0), place(cur_sel.1))
            } else {
                (at, at)
            }
        } else {
            (at, at)
        };

        if let Some(edit) = self.edit_for_target_mut(target) {
            if super::inline_quotes(edit).next().is_some() {
                // Replace only the transcript span so Rune retains Reply's marks and undo.
                let from = active.0.base.before.len();
                edit.set_selection(from, was);
                edit.insert(&value[from..now]);
            } else {
                edit.replace_text(&value);
            }
            edit.set_selection(new_sel.0, new_sel.1);
            active.0.selection = selection_range(edit);
        }

        if let DictationTarget::Session(cid) = target {
            self.set_draft_for(cid, value);
            self.save_prefs();
            self.note_composer_typing(cid);
        }

        if active.0.moving
            && coming.is_empty()
            && let Some(edit) = self.edit_for_target(target)
        {
            let (base, from, moving) = rebase_from_edit(edit, active.0.seen);
            active.0.base = base;
            active.0.from = from;
            active.0.moving = moving;
        }

        self.dictation.phase = if is_stopping {
            DictationPhase::Stopping(active.0)
        } else {
            DictationPhase::Listening(active.0)
        };
    }

    /// Shows the dictation error notice and stops listening (`web/voice.js:436-448`).
    pub fn on_dictation_error(&mut self, session_id: u64, message: String) {
        if self.dictation.active_session_id() != Some(session_id) {
            return;
        }
        self.dictation.phase = DictationPhase::Idle;
        if !message.trim().is_empty() {
            self.app.push_notice("error", message);
        }
    }

    /// Marks the dictation session ended once the worker finishes releasing the mic and closing.
    pub fn on_dictation_ended(&mut self, session_id: u64) {
        if self.dictation.active_session_id() == Some(session_id) {
            self.dictation.phase = DictationPhase::Idle;
        }
    }
}

#[cfg(test)]
mod tests {
    use pp_protocol::types::{HushStatus, LocalModelStatus};
    use pp_state::{ConnectionStatus, InspectorTab};
    use tokio::sync::mpsc as tokio_mpsc;

    use crate::app_state::DesktopState;
    use crate::worker::BackendCommand;

    use super::*;

    fn hush_status(state: &str, detail: &str) -> HushStatus {
        HushStatus {
            model: LocalModelStatus {
                state: state.to_string(),
                detail: detail.to_string(),
                model: "moonshine-base-int8".to_string(),
                size_mb: 74,
                version: Some("0.3.1".to_string()),
                latest_version: "0.3.1".to_string(),
                update_available: false,
                update_error: None,
            },
            tier: "lite".to_string(),
            tiers: Vec::new(),
        }
    }

    fn drain_cmds(rx: &mut tokio_mpsc::UnboundedReceiver<BackendCommand>) -> Vec<BackendCommand> {
        let mut out = Vec::new();
        while let Ok(cmd) = rx.try_recv() {
            out.push(cmd);
        }
        out
    }

    fn ready_state() -> (DesktopState, tokio_mpsc::UnboundedReceiver<BackendCommand>) {
        let (tx, mut rx) = tokio_mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.app.connection = ConnectionStatus::Connected {
            url: "http://127.0.0.1:8787".into(),
        };
        st.on_hush_status_loaded(hush_status("ready", "Set up (v0.3.1)."));
        drain_cmds(&mut rx);
        (st, rx)
    }

    #[test]
    fn join_dictated_handles_spacing_and_capitalization() {
        assert_eq!(
            join_dictated("", "hello world", ""),
            ("Hello world".into(), 11)
        );
        assert_eq!(join_dictated("Hi", "there", ""), ("Hi there".into(), 8));
        assert_eq!(
            join_dictated("Done.", "next step", ""),
            ("Done. Next step".into(), 15)
        );
        assert_eq!(
            join_dictated("Check", "this", "now"),
            ("Check this now".into(), 10)
        );
        assert_eq!(
            join_dictated("Check", "this", ", please"),
            ("Check this, please".into(), 10)
        );
    }

    #[test]
    fn mic_button_visibility_follows_hush_status() {
        let (mut st, _rx) = ready_state();
        assert_eq!(
            st.session_mic_button_state(101),
            MicButtonState::Ready {
                listening: false,
                title: MIC_TITLE_READY
            }
        );

        st.on_hush_status_loaded(hush_status(
            "installing",
            "Downloading the model: 10 of 74 MB…",
        ));
        assert_eq!(
            st.session_mic_button_state(101),
            MicButtonState::Disabled {
                title: "Downloading the model: 10 of 74 MB…".into()
            }
        );

        st.on_hush_status_loaded(hush_status("missing", "Not set up."));
        assert_eq!(st.session_mic_button_state(101), MicButtonState::Hidden);

        st.on_hush_status_loaded(hush_status("unavailable", "Unsupported."));
        assert_eq!(st.session_mic_button_state(101), MicButtonState::Hidden);
    }

    #[test]
    fn waveform_updates_only_the_current_listening_session() {
        let (mut st, _rx) = ready_state();
        let level = |session_id| crate::worker::BackendEvent::DictationWaveform {
            session_id,
            waveform: Waveform([90; 28]),
        };
        assert!(!st.apply_backend_event_changed(level(1)));
        assert!(st.start_dictation(DictationTarget::Session(101)));
        let first = st.dictation.active_session_id().unwrap();
        assert!(st.apply_backend_event_changed(level(first)));
        assert_eq!(st.dictation.waveform(), Some(Waveform([90; 28])));
        assert!(!st.apply_backend_event_changed(level(first)));
        st.stop_dictation(false);
        assert_eq!(st.dictation.waveform(), None);
        assert!(!st.apply_backend_event_changed(level(first)));

        assert!(st.start_dictation(DictationTarget::Pip));
        let second = st.dictation.active_session_id().unwrap();
        assert!(!st.apply_backend_event_changed(level(first)));
        assert_eq!(st.dictation.waveform(), Some(Waveform::default()));
        assert!(st.apply_backend_event_changed(level(second)));
        st.on_dictation_error(second, "Device lost".into());
        assert_eq!(st.dictation.waveform(), None);
        assert!(!st.apply_backend_event_changed(level(second)));
    }

    #[test]
    fn inline_quote_dictation_stays_below_the_passage() {
        let (mut st, _rx) = ready_state();
        st.append_inline_quote("question");
        st.composer_edit.focused = true;
        st.composer_edit.set_caret(4);
        assert!(st.start_dictation(DictationTarget::Session(101)));
        let sid = st.dictation.active_session_id().unwrap();
        st.on_dictation_result(sid, &[], "partial");
        st.on_dictation_result(sid, &["answer".into()], "");
        assert_eq!(st.composer_edit.text, "> question\nanswer");
        assert_eq!(
            crate::app_state::inline_quotes(&st.composer_edit).next(),
            Some(0..10)
        );
    }

    #[test]
    fn dictation_state_machine_partial_final_stop_and_caret_insert() {
        let (mut st, mut rx) = ready_state();
        st.composer_edit.replace_text("Check now.");
        st.composer_edit.focused = true;
        st.composer_edit.set_selection(5, 5); // between "Check" and " now."

        assert!(st.start_dictation(DictationTarget::Session(101)));
        assert!(st.is_dictating_session(101));
        let sid = st.dictation.active_session_id().unwrap();
        let cmds = drain_cmds(&mut rx);
        assert!(matches!(
            cmds.as_slice(),
            [BackendCommand::StartDictation { session_id }] if *session_id == sid
        ));

        // Partial text appears in place.
        st.on_dictation_result(sid, &[], "the build");
        assert_eq!(st.composer_edit.text, "Check the build now.");
        assert_eq!(st.active_draft(), "Check the build now.");

        // Partial replaced as recognition updates.
        st.on_dictation_result(sid, &[], "the tests");
        assert_eq!(st.composer_edit.text, "Check the tests now.");

        // Final settles, new partial appends.
        st.on_dictation_result(sid, &["the tests".into()], "right");
        assert_eq!(st.composer_edit.text, "Check the tests right now.");
        // Typing ping was sent while dictating into the session box.
        let typing_cmds = drain_cmds(&mut rx);
        assert!(
            typing_cmds
                .iter()
                .any(|c| matches!(c, BackendCommand::SendTyping { id: 101, .. }))
        );

        // Stopping keeps listening words and allows final `end: true` response to land.
        st.stop_dictation(false);
        assert!(!st.is_dictating_session(101));
        let cmds = drain_cmds(&mut rx);
        assert!(matches!(
            cmds.as_slice(),
            [BackendCommand::StopDictation { session_id }] if *session_id == sid
        ));

        st.on_dictation_result(sid, &["the tests".into(), "right away".into()], "");
        assert_eq!(st.composer_edit.text, "Check the tests right away now.");

        st.on_dictation_ended(sid);
        assert_eq!(st.dictation.active_session_id(), None);
    }

    #[test]
    fn dictation_abort_and_session_switch_drop_late_results() {
        let (mut st, mut rx) = ready_state();
        assert!(st.start_dictation(DictationTarget::Session(101)));
        let sid = st.dictation.active_session_id().unwrap();
        drain_cmds(&mut rx);

        st.on_dictation_result(sid, &[], "partial words");
        assert_eq!(st.composer_edit.text, "Partial words");

        // Switching sessions aborts dictation so late results never land in session 102.
        st.select_session(102);
        assert_eq!(st.dictation.active_session_id(), None);
        let cmds = drain_cmds(&mut rx);
        assert!(cmds.iter().any(
            |c| matches!(c, BackendCommand::AbortDictation { session_id } if *session_id == sid)
        ));

        let before_102 = st.composer_edit.text.clone();
        st.on_dictation_result(sid, &["late".into()], "");
        assert_eq!(st.composer_edit.text, before_102);
    }

    #[test]
    fn dictation_stops_on_window_blur_and_error_shows_notice() {
        let (mut st, mut rx) = ready_state();
        assert!(st.start_dictation(DictationTarget::Session(101)));
        let sid = st.dictation.active_session_id().unwrap();
        drain_cmds(&mut rx);

        st.set_window_focused(false);
        assert!(!st.is_dictating_session(101));
        let cmds = drain_cmds(&mut rx);
        assert!(cmds.iter().any(
            |c| matches!(c, BackendCommand::StopDictation { session_id } if *session_id == sid)
        ));

        // Error during active/stopping session clears state and pushes an error notice.
        let msg = "Hush is not set up. The owner sets it up in Menu → Pocket Models.";
        st.on_dictation_error(sid, msg.to_string());
        assert_eq!(st.dictation.active_session_id(), None);
        assert!(
            st.app
                .notices
                .iter()
                .any(|n| n.level == "error" && n.message == msg)
        );
    }

    #[test]
    fn sending_while_dictating_keeps_partial_in_sent_message_and_aborts_stream() {
        let (mut st, mut rx) = ready_state();
        assert!(st.start_dictation(DictationTarget::Session(101)));
        let sid = st.dictation.active_session_id().unwrap();
        drain_cmds(&mut rx);

        st.on_dictation_result(sid, &["hello".into()], "world");
        assert_eq!(st.composer_edit.text, "Hello world");

        st.submit_composer();
        assert_eq!(st.dictation.active_session_id(), None);
        assert_eq!(st.composer_edit.text, "");

        let cmds = drain_cmds(&mut rx);
        assert!(cmds.iter().any(
            |c| matches!(c, BackendCommand::AbortDictation { session_id } if *session_id == sid)
        ));
        assert!(cmds.iter().any(|c| matches!(
            c,
            BackendCommand::SubmitWithAttachments { text, .. } if text == "Hello world"
        )));
    }

    #[test]
    fn one_dictation_at_a_time_and_alt_v_prefers_pip_when_open() {
        let (mut st, mut rx) = ready_state();
        assert!(st.toggle_dictation_newest_box());
        assert!(st.is_dictating_session(101));
        let first_sid = st.dictation.active_session_id().unwrap();
        drain_cmds(&mut rx);

        // Open PiP: Alt+V targets PiP, aborting the session dictation first.
        st.app.inspector = InspectorTab::Pip;
        assert!(st.toggle_dictation_newest_box());
        assert!(!st.is_dictating_session(101));
        assert!(st.is_dictating_pip());
        let second_sid = st.dictation.active_session_id().unwrap();
        assert_ne!(first_sid, second_sid);

        let cmds = drain_cmds(&mut rx);
        assert!(
            cmds.iter()
                .any(|c| matches!(c, BackendCommand::AbortDictation { session_id } if *session_id == first_sid))
        );
        assert!(
            cmds.iter()
                .any(|c| matches!(c, BackendCommand::StartDictation { session_id } if *session_id == second_sid))
        );

        // Dictation result lands in pip_edit.
        st.on_dictation_result(second_sid, &["ask pip".into()], "");
        assert_eq!(st.pip_edit.text, "Ask pip");
    }
}
