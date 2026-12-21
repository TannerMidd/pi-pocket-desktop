//! Voice Assistant mode state machine and Pippen voice status (`web/assistant-state.js` parity).
//!
//! Coordinates:
//! - Pippen voice readiness (`GET /api/x/pippen-voice/status` + SSE `pippen-voice` events).
//! - Hold-to-talk / tap-to-talk Hush dictation routed exclusively to Assistant mode.
//! - Server-owned turns (`POST /api/pip/ask` + long-poll `GET /api/pip/turns/:turn`).
//! - Spoken replies via Pippen voice (`prepare`, instant acknowledgement, `speech.ack`,
//!   `speech.rest`, prefetching, live output RMS levels, and immediate stop/cancel).

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use pp_protocol::types::{
    AssistantTurn, ClientBlock, ClientEntry, ConversationId, LocalModelStatus, TurnApproval,
};
use serde_json::Value;
use uuid::Uuid;

use crate::assistant_shortcut::{self, ResolvedShortcut};
use crate::dictation::Waveform;
use crate::speech::{SPEECH_MAX_CHARS, speech_text};
use crate::ui::server_compat::{ServerFeature, server_feature_available};
use crate::worker::BackendCommand;

use super::{DesktopState, has_extension_named};

/// Maximum hold-to-talk duration before auto-sending (`web/assistant-state.js` `MAX_HOLD_MS`).
pub const MAX_HOLD_DURATION: Duration = Duration::from_secs(60);

/// Instant spoken acknowledgements (`web/assistant-state.js` `INSTANT_ACKNOWLEDGEMENTS`).
const INSTANT_ACKNOWLEDGEMENTS: &[&str] = &[
    "One moment.",
    "Right away.",
    "Let me see.",
    "On it.",
    "Just a moment.",
];

/// Current lifecycle phase of the Assistant mode overlay (`web/assistant-state.js`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AssistantPhase {
    #[default]
    Closed,
    NoHush,
    Ready,
    Listening,
    Transcribing,
    Thinking,
    Speaking,
    Done,
    Error,
}

impl AssistantPhase {
    pub fn is_open(self) -> bool {
        self != Self::Closed
    }
}

/// How the current listening hold was initiated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HoldSource {
    /// Global hold-to-talk keyboard shortcut.
    Key,
    /// Pointer press-and-hold on the overlay's mic button.
    Pointer,
    /// Quick tap latched hands-free listening (second tap sends).
    Tap,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SpeechKind {
    Instant,
    Pip,
}

#[derive(Debug, Clone)]
struct QueuedUtterance {
    text: String,
    kind: SpeechKind,
}

#[derive(Debug, Clone)]
struct PlayingUtterance {
    utterance_id: u64,
    kind: SpeechKind,
    text: String,
}

#[derive(Debug, Clone)]
struct PendingRequest {
    text: String,
    request_id: String,
}

/// All live state of Assistant mode and Pippen voice readiness owned by [`DesktopState`].
#[derive(Debug, Default)]
pub struct AssistantState {
    /// Latest Pippen voice model status from the server (`GET /api/x/pippen-voice/status` or SSE).
    pub pippen_status: Option<LocalModelStatus>,
    /// Current phase of the full-window Assistant overlay.
    pub phase: AssistantPhase,
    /// Incremented each time the overlay opens from `Closed`.
    pub open_seq: u64,
    /// Incremented on each new turn.
    pub turn_id: u64,
    /// Monotonic sequence cancelling stale turn / speech worker events.
    pub turn_seq: u64,
    /// Active Hush dictation session id owned by Assistant mode, if any.
    pub dictation_session_id: Option<u64>,
    /// Whether the current dictation encountered a transport/capture error.
    dictation_had_error: bool,
    /// How listening is currently controlled.
    pub hold_source: Option<HoldSource>,
    /// Timestamp when the active listening hold began (for the 60-second limit).
    pub hold_started_at: Option<Instant>,
    /// True when the current hold opened Assistant mode directly from `Closed`.
    opened_by_hold: bool,
    /// Main key code currently held down from a keyboard hold-to-talk press (suppresses repeats).
    pub pressed_code: Option<String>,
    /// Live settled dictated words while listening/transcribing.
    pub settled: String,
    /// Live interim (changing) dictated words while listening.
    pub interim: String,
    /// Finalized prompt sent to PiP for the current turn.
    pub prompt: String,
    /// PiP's streaming / completed Markdown answer.
    pub answer: String,
    /// True while PiP is actively streaming text blocks.
    pub streaming: bool,
    /// Live activity line while PiP works (`"Thinking"`, tool summary, `"Waiting for PiP"`, etc.).
    pub activity: String,
    /// Quiet summary once the answer starts or completes (`"Thought for 1.5 s"`, `"Read 2 files · 2.4 s"`).
    pub activity_done: String,
    /// Error sentence for the current turn (send failure or server failure).
    pub error: Option<String>,
    /// True when the turn ended in `stopped`.
    pub aborted: bool,
    /// True between dictation end and the first turn snapshot.
    pub sending: bool,
    /// Approvals PiP is waiting on during this turn.
    pub approvals: Vec<TurnApproval>,
    /// PiP's conversation id for Markdown links and "Review in PiP".
    pub pip_id: Option<ConversationId>,
    /// Latest server turn snapshot.
    turn_snapshot: Option<AssistantTurn>,
    /// Timestamp when `send_turn` started (for `activity_done` duration).
    turn_started_at: Option<Instant>,
    /// Up to 3 distinct tool activity summaries observed during this turn.
    activities: Vec<String>,
    done_captured: bool,
    prepared_for_turn: bool,
    ack_handled: bool,
    end_handled: bool,
    /// Kept prompt + request id for idempotent Retry after send/dictation error.
    pending: Option<PendingRequest>,
    /// Live microphone waveform while listening.
    pub input_waveform: Waveform,
    /// Normalized microphone input level (`0.0..=1.0`) while listening.
    pub voice_level: f32,
    /// Normalized spoken output level (`0.0..=1.0`) while speaking.
    pub output_level: f32,
    /// Spoken reply queue for the active turn.
    speech_queue: VecDeque<QueuedUtterance>,
    speech_playing: Option<PlayingUtterance>,
    speech_stopped: bool,
    /// True after audio playback fails; later PiP text waits for Play reply.
    speech_blocked: bool,
    /// Ordered PiP speech segments kept for Play reply in the active turn.
    speech_replay: Vec<String>,
    next_utterance_id: u64,
    last_instant_ack: Option<usize>,
    /// Pointer press state on the overlay's mic button (tap vs hold detection).
    pub mic_press_started_at: Option<Instant>,
    pub mic_press_was_listening: bool,
}

impl AssistantState {
    pub fn is_open(&self) -> bool {
        self.phase.is_open()
    }

    pub fn pippen_ready(&self) -> bool {
        self.pippen_status
            .as_ref()
            .is_some_and(|st| st.state == "ready")
    }

    /// Visual state for the overlay header and voice line (`"answering"` while streaming text).
    pub fn visual_label(&self) -> &'static str {
        match self.phase {
            AssistantPhase::NoHush => "Local dictation needed",
            AssistantPhase::Ready => "Ready",
            AssistantPhase::Listening => "Listening",
            AssistantPhase::Transcribing => "Transcribing",
            AssistantPhase::Thinking => {
                if self.streaming && !self.answer.trim().is_empty() {
                    "Answering"
                } else {
                    "Thinking"
                }
            }
            AssistantPhase::Speaking => "Speaking",
            AssistantPhase::Done => "Done",
            AssistantPhase::Error => "Could not send",
            AssistantPhase::Closed => "Assistant",
        }
    }

    pub fn is_answering(&self) -> bool {
        self.phase == AssistantPhase::Thinking && self.streaming && !self.answer.trim().is_empty()
    }

    pub fn show_answer_area(&self) -> bool {
        matches!(
            self.phase,
            AssistantPhase::Thinking | AssistantPhase::Speaking | AssistantPhase::Done
        )
    }

    pub fn can_retry(&self) -> bool {
        !self.sending && self.phase == AssistantPhase::Error && self.pending.is_some()
    }
}

/// Whether PiP and Assistant mode routes are available on this server for this person.
pub fn pip_available(s: &DesktopState) -> bool {
    s.app.server_meta.pip && server_feature_available(s, ServerFeature::AssistantMode)
}

/// Whether Assistant mode is available and enabled in device settings (`web/assistant-state.js` `assistantEnabled`).
pub fn assistant_enabled(s: &DesktopState) -> bool {
    pip_available(s) && s.app.assistant_mode
}

/// Whether the server exposes Pippen voice and this user can use it (`access: "steer"`).
pub fn pippen_extension_present(s: &DesktopState) -> bool {
    if s.app.user.role.eq_ignore_ascii_case("viewer")
        || !server_feature_available(s, ServerFeature::VoiceReadAloud)
    {
        return false;
    }
    s.app
        .server_meta
        .ui
        .iter()
        .any(|m| m.module == "pippen-voice")
        || has_extension_named(&s.app.server_meta.extensions, "pippen-voice")
        || s.assistant.pippen_status.is_some()
}

/// Whether spoken replies are currently active (`assistantSpeak && pippenReady`).
pub fn speaks_enabled(s: &DesktopState) -> bool {
    s.app.assistant_speak && s.assistant.pippen_ready()
}

fn speech_failure_waits_for_replay(error: &str) -> bool {
    let lower = error.to_ascii_lowercase();

    lower.contains("audio playback failed")
        || lower.contains("audio output failed")
        || lower.contains("notallowederror")
        || lower.contains("allow sound")
}

/// Formats the quiet summary line above a streaming/completed answer (`web/assistant-state.js` `formatActivityDone`).
pub fn format_activity_done(activities: &[String], elapsed_seconds: f64) -> String {
    let clean: Vec<&str> = activities
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty() && *s != "Thinking" && *s != "Thought")
        .collect();
    if clean.is_empty() {
        return if elapsed_seconds >= 0.2 {
            format!("Thought for {elapsed_seconds:.1} s")
        } else {
            String::new()
        };
    }
    let mut parts: Vec<String> = clean.into_iter().map(str::to_string).collect();
    if elapsed_seconds >= 0.2 {
        parts.push(format!("{elapsed_seconds:.1} s"));
    }
    parts.join(" · ")
}

fn summarize_turn_snapshot(snapshot: &AssistantTurn) -> (String, bool, String) {
    let mut reply_parts: Vec<String> = Vec::new();
    let mut last_tool_names: Vec<String> = Vec::new();
    let mut last_was_activity = false;
    let mut last_thinking_streaming = false;

    for row in &snapshot.rows {
        if let ClientEntry::Assistant { blocks, .. } = row {
            let mut text_chunks = Vec::new();
            let mut saw_activity = false;
            for block in blocks {
                match block {
                    ClientBlock::Text { text } if !text.trim().is_empty() => {
                        text_chunks.push(text.as_str());
                    }
                    ClientBlock::ToolCall { name, .. } => {
                        saw_activity = true;
                        if !name.is_empty() && !last_tool_names.contains(name) {
                            last_tool_names.push(name.clone());
                        }
                    }
                    ClientBlock::Thinking { .. } => {
                        saw_activity = true;
                    }
                    _ => {}
                }
            }
            if !text_chunks.is_empty() {
                reply_parts.push(text_chunks.join("\n\n"));
                last_was_activity = false;
            } else if saw_activity {
                last_was_activity = true;
            }
        }
    }

    let mut speaking_now = false;
    if let Some(partial) = snapshot.partial.as_deref() {
        let mut partial_text = Vec::new();
        for block in partial {
            match block {
                ClientBlock::Text { text } if !text.trim().is_empty() => {
                    partial_text.push(text.as_str());
                    speaking_now = true;
                    last_was_activity = false;
                }
                ClientBlock::ToolCall { name, .. } => {
                    last_was_activity = true;
                    if !name.is_empty() && !last_tool_names.contains(name) {
                        last_tool_names.push(name.clone());
                    }
                }
                ClientBlock::Thinking { partial, .. } => {
                    last_was_activity = true;
                    if partial.unwrap_or(false) {
                        last_thinking_streaming = true;
                    }
                }
                _ => {}
            }
        }
        if !partial_text.is_empty() {
            reply_parts.push(partial_text.join("\n\n"));
        }
    }

    let answer = reply_parts
        .into_iter()
        .filter(|p| !p.trim().is_empty())
        .collect::<Vec<_>>()
        .join("\n\n");

    let working = snapshot.state == "working";
    let activity = if let Some(first) = snapshot.approvals.first() {
        format!("Waiting for approval: {}", first.tool)
    } else if snapshot.state == "queued" {
        "Waiting for PiP".to_string()
    } else if working && last_was_activity {
        if !last_tool_names.is_empty() {
            format_tool_activity(&last_tool_names)
        } else if last_thinking_streaming {
            "Thinking".to_string()
        } else {
            "Thought".to_string()
        }
    } else if working && !speaking_now {
        "Thinking".to_string()
    } else {
        String::new()
    };

    (answer, working && speaking_now, activity)
}

fn format_tool_activity(names: &[String]) -> String {
    let readable: Vec<String> = names
        .iter()
        .take(3)
        .map(|n| match n.as_str() {
            "sessions" => "Checked sessions".to_string(),
            "session_read" => "Read session".to_string(),
            "session_send" => "Messaged session".to_string(),
            "session_start" => "Started session".to_string(),
            "session_stop" => "Stopped session".to_string(),
            "session_archive" => "Archived session".to_string(),
            "session_schedule" => "Scheduled message".to_string(),
            "session_watch_pr" => "Watched pull request".to_string(),
            "read" => "Read file".to_string(),
            "bash" => "Ran command".to_string(),
            "memory" => "Checked memory".to_string(),
            other => other.replace('_', " "),
        })
        .collect();
    readable.join(" · ")
}

impl DesktopState {
    /// Requests `GET /api/x/pippen-voice/status` when Pippen voice is present on this server.
    pub fn maybe_load_pippen_status(&mut self) {
        if !self.app.demo_mode && pippen_extension_present(self) {
            self.send_command(BackendCommand::LoadPippenStatus);
        }
    }

    /// Applies a fetched `LocalModelStatus` for Pippen voice.
    pub fn on_pippen_status_loaded(&mut self, status: LocalModelStatus) {
        let ready = status.state == "ready";
        self.assistant.pippen_status = Some(status);
        if !ready {
            self.assistant.speech_replay.clear();
            self.assistant.speech_blocked = false;
            if self.assistant.speech_playing.is_some() {
                self.stop_assistant_speaking();
            }
        }
    }

    /// Handles SSE `ext` events emitted by `pippen-voice.ts`.
    pub fn handle_pippen_ext_event(&mut self, event_name: &str, data: &Value) {
        match event_name {
            "status" => {
                if let Ok(status) = serde_json::from_value::<LocalModelStatus>(data.clone()) {
                    self.hush_ui.pippen_status_updated(status.clone());
                    self.on_pippen_status_loaded(status);
                    self.advance_assistant_setup_run();
                }
            }
            "unloaded" | "disabled" => {
                self.assistant.pippen_status = None;
                self.hush_ui.pippen_marked_off();
                self.assistant.speech_replay.clear();
                self.assistant.speech_blocked = false;
                if self.assistant.speech_playing.is_some() {
                    self.stop_assistant_speaking();
                }
            }
            "loaded" | "reloaded" | "enabled" => {
                self.maybe_load_pippen_status();
            }
            _ => {}
        }
    }

    /// Synchronizes Assistant mode when server metadata / Hush availability changes.
    pub fn sync_assistant_with_server(&mut self) {
        if !self.assistant.is_open() {
            return;
        }
        if !pip_available(self) {
            self.close_assistant();
            return;
        }
        if self.assistant.phase == AssistantPhase::NoHush && self.dictation.hush_ready() {
            self.assistant.phase = AssistantPhase::Ready;
        } else if self.assistant.phase == AssistantPhase::Ready && !self.dictation.hush_ready() {
            self.assistant.phase = AssistantPhase::NoHush;
        }
    }

    fn abort_assistant_dictation(&mut self) {
        if let Some(session_id) = self.assistant.dictation_session_id.take() {
            self.send_command(BackendCommand::AbortDictation { session_id });
        }
        self.assistant.hold_source = None;
        self.assistant.hold_started_at = None;
        self.assistant.voice_level = 0.0;
        self.assistant.input_waveform = Waveform::default();
    }

    fn end_assistant_turn(&mut self) {
        let prev_seq = self.assistant.turn_seq;
        self.assistant.turn_seq = prev_seq.saturating_add(1);
        if prev_seq > 0 {
            self.send_command(BackendCommand::StopAssistantTurn { turn_seq: prev_seq });
        }
        self.stop_assistant_speech_internal();
        self.assistant.turn_snapshot = None;
        self.assistant.turn_started_at = None;
        self.assistant.activities.clear();
        self.assistant.done_captured = false;
        self.assistant.prepared_for_turn = false;
        self.assistant.ack_handled = false;
        self.assistant.end_handled = false;
    }

    fn stop_assistant_speech_internal(&mut self) {
        self.assistant.speech_stopped = true;
        self.assistant.speech_queue.clear();
        self.assistant.speech_playing = None;
        self.assistant.speech_blocked = false;
        self.assistant.speech_replay.clear();
        self.assistant.output_level = 0.0;
        self.send_command(BackendCommand::AssistantStopSpeech);
    }

    fn reset_assistant_turn_display(&mut self) {
        self.end_assistant_turn();
        self.assistant.pending = None;
        self.assistant.prompt.clear();
        self.assistant.answer.clear();
        self.assistant.streaming = false;
        self.assistant.activity.clear();
        self.assistant.activity_done.clear();
        self.assistant.error = None;
        self.assistant.aborted = false;
        self.assistant.sending = false;
        self.assistant.approvals.clear();
    }

    /// Opens Assistant mode from Menu, Launcher, PiP, or Pocket Models ("Try it").
    pub fn open_assistant(&mut self) {
        if !pip_available(self) {
            self.app.push_notice("info", "Assistant mode needs PiP.");
            return;
        }
        if self.app.launcher_open {
            self.close_launcher(false);
        }
        self.app.active_modal = None;
        self.overlay = None;
        if !self.assistant.is_open() {
            self.assistant.open_seq = self.assistant.open_seq.saturating_add(1);
        }
        self.assistant.opened_by_hold = false;
        self.abort_assistant_dictation();
        self.reset_assistant_turn_display();
        self.assistant.settled.clear();
        self.assistant.interim.clear();
        if !self.dictation.hush_ready() {
            self.assistant.phase = AssistantPhase::NoHush;
            return;
        }
        self.assistant.phase = AssistantPhase::Ready;
    }

    /// Closes Assistant mode: aborts active listening without sending, stops spoken playback,
    /// stops following the turn (PiP continues working on the server).
    pub fn close_assistant(&mut self) {
        if !self.assistant.is_open() {
            return;
        }
        self.assistant.opened_by_hold = false;
        self.assistant.pressed_code = None;
        self.assistant.mic_press_started_at = None;
        self.abort_assistant_dictation();
        self.reset_assistant_turn_display();
        self.assistant.phase = AssistantPhase::Closed;
        self.assistant.settled.clear();
        self.assistant.interim.clear();
    }

    /// Stops spoken playback while keeping Assistant mode and the answer visible.
    pub fn stop_assistant_speaking(&mut self) {
        self.stop_assistant_speech_internal();
        self.reconcile_assistant_phase();
    }

    /// Whether the completed answer has blocked speech that can replay now.
    pub fn can_replay_assistant(&self) -> bool {
        self.assistant.is_open()
            && self.assistant.phase == AssistantPhase::Done
            && self.assistant.turn_seq > 0
            && self
                .assistant
                .turn_snapshot
                .as_ref()
                .is_some_and(AssistantTurn::is_final)
            && !self.assistant.speech_replay.is_empty()
            && speaks_enabled(self)
            && pippen_extension_present(self)
    }

    /// Replays the saved PiP speech once from its Play reply action.
    pub fn replay_assistant_reply(&mut self) {
        if !self.can_replay_assistant() {
            return;
        }
        let text = self.assistant.speech_replay.join("\n\n");
        self.assistant.speech_replay.clear();
        self.assistant.speech_blocked = false;
        if text.trim().is_empty() {
            self.reconcile_assistant_phase();
            return;
        }
        self.assistant.speech_stopped = false;
        self.enqueue_assistant_speech(text, SpeechKind::Pip);
        self.reconcile_assistant_phase();
    }

    /// Begins a hold-to-talk dictation in Assistant mode (`web/assistant-state.js` `startHold`).
    pub fn start_assistant_hold(&mut self, source: HoldSource) -> bool {
        if !pip_available(self) {
            return false;
        }
        if speaks_enabled(self) {
            self.send_command(BackendCommand::AssistantPrepareSpeech);
        }
        if matches!(
            self.assistant.phase,
            AssistantPhase::Listening | AssistantPhase::Transcribing
        ) || self.assistant.sending
        {
            return true;
        }

        let was_closed = !self.assistant.is_open();
        if was_closed {
            self.assistant.open_seq = self.assistant.open_seq.saturating_add(1);
        }
        if self.app.launcher_open {
            self.close_launcher(false);
        }

        if !self.dictation.hush_ready() {
            self.assistant.opened_by_hold = false;
            self.abort_assistant_dictation();
            self.reset_assistant_turn_display();
            self.assistant.phase = AssistantPhase::NoHush;
            return true;
        }

        // Only one microphone capture at a time: abort composer dictation if active.
        if self.dictation.active_session_id().is_some() {
            self.stop_dictation(true);
        }

        self.assistant.opened_by_hold = was_closed;
        self.abort_assistant_dictation();
        self.reset_assistant_turn_display();
        self.assistant.turn_id = self.assistant.turn_id.saturating_add(1);
        self.assistant.dictation_had_error = false;
        self.assistant.settled.clear();
        self.assistant.interim.clear();
        self.assistant.phase = AssistantPhase::Listening;
        self.assistant.hold_source = Some(source);
        self.assistant.hold_started_at = Some(Instant::now());
        self.assistant.voice_level = 0.0;
        self.assistant.input_waveform = Waveform::default();

        let session_id = self.dictation.allocate_session_id();
        self.assistant.dictation_session_id = Some(session_id);
        self.send_command(BackendCommand::StartDictation { session_id });
        true
    }

    /// Latches a quick tap on the mic button so listening stays open until a second tap sends.
    pub fn latch_assistant_hold(&mut self, source: Option<HoldSource>) -> bool {
        if self.assistant.phase != AssistantPhase::Listening {
            return false;
        }
        if let Some(expected) = source
            && self.assistant.hold_source != Some(expected)
        {
            return false;
        }
        self.assistant.hold_source = Some(HoldSource::Tap);
        true
    }

    /// Releases an active listening hold, letting Hush settle before sending to PiP.
    pub fn release_assistant_hold(&mut self, source: Option<HoldSource>) {
        if self.assistant.phase != AssistantPhase::Listening {
            return;
        }
        if let Some(expected) = source
            && self.assistant.hold_source != Some(expected)
        {
            return;
        }
        self.assistant.hold_source = None;
        self.assistant.hold_started_at = None;
        self.assistant.phase = AssistantPhase::Transcribing;
        self.assistant.voice_level = 0.0;
        if let Some(session_id) = self.assistant.dictation_session_id {
            self.send_command(BackendCommand::StopDictation { session_id });
        }
    }

    /// Cancels an active listening hold without sending. Closes the overlay if opened by this hold.
    pub fn cancel_assistant_hold(&mut self, source: Option<HoldSource>) {
        if self.assistant.phase != AssistantPhase::Listening {
            return;
        }
        if let Some(expected) = source
            && self.assistant.hold_source != Some(expected)
        {
            return;
        }
        if self.assistant.opened_by_hold {
            self.close_assistant();
            return;
        }
        self.abort_assistant_dictation();
        self.assistant.settled.clear();
        self.assistant.interim.clear();
        self.assistant.phase = AssistantPhase::Ready;
    }

    /// Enforces the 60-second max hold timer from `poll()` (`web/assistant-state.js` `MAX_HOLD_MS`).
    pub fn tick_assistant_timers(&mut self) -> bool {
        if self.assistant.phase == AssistantPhase::Listening
            && let Some(started) = self.assistant.hold_started_at
            && started.elapsed() >= MAX_HOLD_DURATION
        {
            self.app
                .push_notice("info", "Reached the 60-second limit; sending.");
            self.release_assistant_hold(None);
            return true;
        }
        false
    }

    /// Releases a non-latched hold when the window loses focus (`web/assistant-state.js` `handleAssistantBlur`).
    pub fn handle_assistant_blur(&mut self) {
        self.assistant.pressed_code = None;
        if self.assistant.phase == AssistantPhase::Listening
            && self.assistant.hold_source != Some(HoldSource::Tap)
        {
            self.release_assistant_hold(None);
        }
    }

    /// Retries sending the kept words under the same idempotent `request_id`.
    pub fn retry_assistant_send(&mut self) {
        if !self.assistant.can_retry() {
            return;
        }
        if let Some(req) = self.assistant.pending.clone() {
            self.send_assistant_turn(req, true);
        }
    }

    /// Opens PiP (panel or board) from Assistant mode, closing the overlay first.
    pub fn open_assistant_in_pip(&mut self) {
        self.close_assistant();
        if !self.is_pip_panel_open() {
            self.run_named_action("toggle-pip");
        }
    }

    /// Opens PiP's full conversation view to review an approval waiting in Assistant mode.
    pub fn review_assistant_in_pip(&mut self) {
        let pip_id = self.assistant.pip_id.or_else(|| self.pip_conversation_id());
        self.close_assistant();
        if let Some(id) = pip_id {
            self.open_pip_conversation_in_main(id);
        } else if !self.is_pip_panel_open() {
            self.run_named_action("toggle-pip");
        }
    }

    /// Opens a linked session from a `/s/ID` link in an Assistant mode answer.
    pub fn open_assistant_session_link(&mut self, conv_id: ConversationId) {
        self.close_assistant();
        self.select_session(conv_id);
    }

    /// Routes Hush dictation results owned by Assistant mode. Returns `true` if handled.
    pub fn handle_assistant_dictation_result(
        &mut self,
        session_id: u64,
        final_text: &[String],
        partial: &str,
    ) -> bool {
        if self.assistant.dictation_session_id != Some(session_id) {
            return false;
        }
        if !self.assistant.is_open() {
            return true;
        }
        self.assistant.settled = final_text
            .iter()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        self.assistant.interim = partial.trim().to_string();
        true
    }

    /// Routes Hush dictation waveform owned by Assistant mode. Returns `true` if handled.
    pub fn handle_assistant_dictation_waveform(
        &mut self,
        session_id: u64,
        waveform: Waveform,
    ) -> bool {
        if self.assistant.dictation_session_id != Some(session_id) {
            return false;
        }
        if self.assistant.phase == AssistantPhase::Listening {
            self.assistant.input_waveform = waveform;
            let peak = waveform.0.last().copied().unwrap_or(0);
            self.assistant.voice_level = f32::from(peak) / 255.0;
        }
        true
    }

    /// Routes Hush dictation errors owned by Assistant mode. Returns `true` if handled.
    pub fn handle_assistant_dictation_error(&mut self, session_id: u64, message: &str) -> bool {
        if self.assistant.dictation_session_id != Some(session_id) {
            return false;
        }
        self.assistant.dictation_had_error = true;
        if !message.trim().is_empty() {
            self.app.push_notice("error", message.to_string());
        }
        true
    }

    /// Routes Hush dictation completion owned by Assistant mode. Returns `true` if handled.
    pub fn handle_assistant_dictation_ended(&mut self, session_id: u64) -> bool {
        if self.assistant.dictation_session_id != Some(session_id) {
            return false;
        }
        self.assistant.dictation_session_id = None;
        self.assistant.hold_source = None;
        self.assistant.hold_started_at = None;
        self.assistant.voice_level = 0.0;
        self.assistant.input_waveform = Waveform::default();

        if !self.assistant.is_open() {
            return true;
        }

        let final_text = [self.assistant.settled.trim(), self.assistant.interim.trim()]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" ");

        if final_text.is_empty() {
            let had_error = self.assistant.dictation_had_error;
            self.close_assistant();
            if !had_error {
                self.app.push_notice("info", "Heard nothing.");
            }
            return true;
        }

        let req = PendingRequest {
            text: final_text.clone(),
            request_id: Uuid::new_v4().to_string(),
        };
        self.assistant.pending = Some(req.clone());

        if self.assistant.dictation_had_error {
            self.save_pip_draft_text(&final_text);
            self.assistant.prompt = final_text;
            self.assistant.settled.clear();
            self.assistant.interim.clear();
            self.assistant.phase = AssistantPhase::Error;
            self.assistant.activity.clear();
            self.assistant.error =
                Some("Dictation failed. Your words are saved in PiP's box.".to_string());
            return true;
        }

        self.send_assistant_turn(req, false);
        true
    }

    fn save_pip_draft_text(&mut self, text: &str) {
        if self.pip_edit.text.trim().is_empty() {
            self.pip_edit.replace_text(text);
        }
    }

    fn clear_saved_pip_draft(&mut self, text: &str) {
        if self.pip_edit.text.trim() == text.trim() {
            self.pip_edit.clear();
        }
    }

    fn send_assistant_turn(&mut self, req: PendingRequest, retrying: bool) {
        self.end_assistant_turn();
        let turn_seq = self.assistant.turn_seq;
        self.assistant.opened_by_hold = false;
        self.assistant.pending = Some(req.clone());
        self.assistant.sending = true;
        self.assistant.phase = AssistantPhase::Thinking;
        self.assistant.prompt = req.text.clone();
        self.assistant.settled.clear();
        self.assistant.interim.clear();
        self.assistant.answer.clear();
        self.assistant.streaming = false;
        self.assistant.activity = "Thinking".to_string();
        self.assistant.activity_done.clear();
        self.assistant.error = None;
        self.assistant.aborted = false;
        self.assistant.approvals.clear();
        self.assistant.turn_started_at = Some(Instant::now());
        self.assistant.speech_stopped = false;
        if retrying {
            self.clear_saved_pip_draft(&req.text);
        }
        self.send_command(BackendCommand::AssistantAsk {
            turn_seq,
            text: req.text,
            request_id: req.request_id,
            visible: self.window_focused,
        });
    }

    /// Handles `BackendEvent::AssistantAskFailed`.
    pub fn on_assistant_ask_failed(&mut self, turn_seq: u64, status: Option<u16>, error: String) {
        if self.assistant.turn_seq != turn_seq || !self.assistant.is_open() {
            return;
        }
        if let Some(req) = self.assistant.pending.clone() {
            self.save_pip_draft_text(&req.text);
        }
        self.assistant.sending = false;
        self.assistant.phase = AssistantPhase::Error;
        self.assistant.activity.clear();
        if status.is_some_and(|s| s > 0) && !error.trim().is_empty() {
            self.app.push_notice("error", error);
        }
        self.assistant.error =
            Some("Could not send to PiP. Your words are saved in PiP's box.".to_string());
    }

    /// Handles `BackendEvent::AssistantTurnStopped` (`401`/`403`/`404` during polling).
    pub fn on_assistant_turn_stopped(&mut self, turn_seq: u64, error: String) {
        if self.assistant.turn_seq != turn_seq || !self.assistant.is_open() {
            return;
        }
        let mut fallback = self.assistant.turn_snapshot.clone().unwrap_or_default();
        fallback.state = "failed".to_string();
        fallback.partial = None;
        fallback.approvals.clear();
        fallback.error = Some(if error.trim().is_empty() {
            "PiP no longer has this request.".to_string()
        } else {
            error
        });
        self.on_assistant_turn_snapshot(turn_seq, fallback);
    }

    /// Handles `BackendEvent::AssistantTurnSnapshot` (`web/assistant-state.js` `applySnapshot`).
    pub fn on_assistant_turn_snapshot(&mut self, turn_seq: u64, snapshot: AssistantTurn) {
        if self.assistant.turn_seq != turn_seq || !self.assistant.is_open() {
            return;
        }
        let is_first = self.assistant.turn_snapshot.is_none();
        if is_first {
            self.assistant.pending = None;
            self.assistant.sending = false;
            if self.assistant.turn_started_at.is_none() {
                self.assistant.turn_started_at = Some(Instant::now());
            }
            if speaks_enabled(self) && !snapshot.is_final() && snapshot.speech.ack.is_none() {
                let next_idx = match self.assistant.last_instant_ack {
                    Some(prev) => (prev + 1) % INSTANT_ACKNOWLEDGEMENTS.len(),
                    None => (self.assistant.turn_id as usize) % INSTANT_ACKNOWLEDGEMENTS.len(),
                };
                self.assistant.last_instant_ack = Some(next_idx);
                self.enqueue_assistant_speech(
                    INSTANT_ACKNOWLEDGEMENTS[next_idx].to_string(),
                    SpeechKind::Instant,
                );
            }
        }

        let (answer, streaming, activity) = summarize_turn_snapshot(&snapshot);
        let terminal = snapshot.is_final();
        if terminal && snapshot.state != "done" {
            self.assistant.speech_replay.clear();
            self.assistant.speech_blocked = false;
        }

        if !activity.is_empty()
            && activity != "Thinking"
            && activity != "Thought"
            && activity != "Waiting for PiP"
            && !activity.starts_with("Waiting for approval")
            && !self.assistant.activities.contains(&activity)
            && self.assistant.activities.len() < 3
        {
            self.assistant.activities.push(activity.clone());
        }

        if !self.assistant.done_captured && (!answer.trim().is_empty() || terminal) {
            self.assistant.done_captured = true;
            let elapsed = self
                .assistant
                .turn_started_at
                .map_or(0.0, |t| t.elapsed().as_secs_f64());
            self.assistant.activity_done =
                format_activity_done(&self.assistant.activities, elapsed);
        }

        if snapshot.pip != 0 {
            self.assistant.pip_id = Some(snapshot.pip);
        }
        self.assistant.answer = answer.clone();
        self.assistant.streaming = streaming;
        self.assistant.activity = activity;
        self.assistant.approvals = snapshot.approvals.clone();
        self.assistant.error = snapshot.error.clone();
        self.assistant.aborted = snapshot.state == "stopped";

        if speaks_enabled(self) {
            if !self.assistant.prepared_for_turn && !terminal && !answer.trim().is_empty() {
                self.assistant.prepared_for_turn = true;
                self.send_command(BackendCommand::AssistantPrepareSpeech);
            }
            if !self.assistant.ack_handled
                && !terminal
                && let Some(ack) = snapshot.speech.ack.as_deref()
            {
                self.assistant.ack_handled = true;
                let spoken = speech_text(ack, SPEECH_MAX_CHARS);
                self.enqueue_assistant_speech(spoken, SpeechKind::Pip);
            }
            if !self.assistant.end_handled && snapshot.state == "done" {
                self.assistant.end_handled = true;
                let combined = if self.assistant.ack_handled {
                    snapshot.speech.rest.clone().unwrap_or_default()
                } else {
                    [
                        snapshot.speech.ack.as_deref(),
                        snapshot.speech.rest.as_deref(),
                    ]
                    .into_iter()
                    .flatten()
                    .filter(|s| !s.trim().is_empty())
                    .collect::<Vec<_>>()
                    .join("\n\n")
                };
                let spoken = speech_text(&combined, SPEECH_MAX_CHARS);
                self.enqueue_assistant_speech(spoken, SpeechKind::Pip);
            }
        }

        if terminal
            && let Some(seen_at) = snapshot.seen_at
            && let Some(pip_id) = self.assistant.pip_id.or_else(|| self.pip_conversation_id())
        {
            let prev = self.app.seen_at.get(&pip_id).copied().unwrap_or(0);
            if seen_at > prev {
                self.app.seen_at.insert(pip_id, seen_at);
                self.app.sessions_rev = self.app.sessions_rev.wrapping_add(1);
            }
        }

        self.assistant.turn_snapshot = Some(snapshot);
        self.reconcile_assistant_phase();
    }

    fn enqueue_assistant_speech(&mut self, text: String, kind: SpeechKind) {
        if self.assistant.speech_stopped || text.trim().is_empty() || !speaks_enabled(self) {
            return;
        }
        if self.assistant.speech_blocked {
            if kind == SpeechKind::Pip {
                self.assistant.speech_replay.push(text);
            }
            return;
        }
        self.assistant.speech_queue.push_back(QueuedUtterance {
            text: text.clone(),
            kind,
        });

        match self.assistant.speech_playing.as_ref() {
            None => self.pump_assistant_speech_queue(),
            Some(playing) if kind == SpeechKind::Pip && playing.kind == SpeechKind::Instant => {
                // Cut the instant acknowledgement short and immediately start PiP's real words.
                self.assistant.speech_playing = None;
                self.pump_assistant_speech_queue();
            }
            Some(_) if kind == SpeechKind::Pip => {
                // Pre-fetch the next PiP segment behind the currently playing one.
                self.send_command(BackendCommand::AssistantPrefetchSpeech { text });
            }
            Some(_) => {}
        }
    }

    fn pump_assistant_speech_queue(&mut self) {
        if self.assistant.speech_stopped || !speaks_enabled(self) {
            self.assistant.speech_queue.clear();
            self.assistant.speech_playing = None;
            self.assistant.output_level = 0.0;
            self.reconcile_assistant_phase();
            return;
        }
        let Some(next) = self.assistant.speech_queue.pop_front() else {
            self.assistant.speech_playing = None;
            self.assistant.output_level = 0.0;
            self.reconcile_assistant_phase();
            return;
        };
        self.assistant.next_utterance_id = self.assistant.next_utterance_id.saturating_add(1);
        let utterance_id = self.assistant.next_utterance_id;
        self.assistant.speech_playing = Some(PlayingUtterance {
            utterance_id,
            kind: next.kind,
            text: next.text.clone(),
        });
        self.assistant.output_level = 0.0;
        let turn_seq = self.assistant.turn_seq;
        self.send_command(BackendCommand::AssistantSpeak {
            turn_seq,
            utterance_id,
            text: next.text,
            queue: false,
        });
        self.reconcile_assistant_phase();
    }

    /// Handles `BackendEvent::AssistantSpeechLevel`.
    pub fn on_assistant_speech_level(&mut self, turn_seq: u64, level: f32) {
        if self.assistant.turn_seq == turn_seq && self.assistant.speech_playing.is_some() {
            self.assistant.output_level = level.clamp(0.0, 1.0);
        }
    }

    /// Handles `BackendEvent::AssistantSpeechEnded`.
    pub fn on_assistant_speech_ended(&mut self, turn_seq: u64, utterance_id: u64) {
        if self.assistant.turn_seq != turn_seq {
            return;
        }
        if self
            .assistant
            .speech_playing
            .as_ref()
            .is_some_and(|p| p.utterance_id == utterance_id)
        {
            self.assistant.speech_playing = None;
            self.pump_assistant_speech_queue();
        }
    }

    /// Handles `BackendEvent::AssistantSpeechFailed`.
    pub fn on_assistant_speech_failed(&mut self, turn_seq: u64, utterance_id: u64, error: String) {
        if self.assistant.turn_seq != turn_seq {
            return;
        }
        let Some((kind, text)) = self
            .assistant
            .speech_playing
            .as_ref()
            .filter(|playing| playing.utterance_id == utterance_id)
            .map(|playing| (playing.kind, playing.text.clone()))
        else {
            return;
        };
        self.assistant.speech_playing = None;
        self.assistant.output_level = 0.0;
        if speech_failure_waits_for_replay(&error) && speaks_enabled(self) {
            self.assistant.speech_blocked = true;
            if kind == SpeechKind::Pip && !text.trim().is_empty() {
                self.assistant.speech_replay.push(text);
            }
            let queued: Vec<String> = self
                .assistant
                .speech_queue
                .drain(..)
                .filter_map(|item| (item.kind == SpeechKind::Pip).then_some(item.text))
                .collect();
            self.assistant.speech_replay.extend(queued);
            self.reconcile_assistant_phase();
            return;
        }
        if kind == SpeechKind::Pip && !error.trim().is_empty() {
            self.app
                .push_notice("error", format!("Spoken reply failed: {error}"));
        }
        self.pump_assistant_speech_queue();
    }

    fn reconcile_assistant_phase(&mut self) {
        if !matches!(
            self.assistant.phase,
            AssistantPhase::Thinking | AssistantPhase::Speaking | AssistantPhase::Done
        ) {
            return;
        }
        let terminal = self
            .assistant
            .turn_snapshot
            .as_ref()
            .is_some_and(AssistantTurn::is_final);
        self.assistant.phase = if self.assistant.speech_playing.is_some() {
            AssistantPhase::Speaking
        } else if terminal {
            AssistantPhase::Done
        } else {
            AssistantPhase::Thinking
        };
    }

    /// Returns the resolved Assistant mode hold-to-talk shortcut for `platform`.
    pub fn resolved_assistant_shortcut(&self, platform: rune::KeyPlatform) -> ResolvedShortcut {
        assistant_shortcut::active_shortcut(self.app.assistant_shortcut.as_ref(), platform)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pp_protocol::types::{HushStatus, TurnSpeech};
    use tokio::sync::mpsc::unbounded_channel;

    fn ready_state() -> (
        DesktopState,
        tokio::sync::mpsc::UnboundedReceiver<BackendCommand>,
    ) {
        let (tx, rx) = unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, false);
        st.app.server_meta.pip = true;
        st.app.server_meta.pocket_version = Some("0.36.7".into());
        st.app.user.role = "owner".into();
        let mut hush = HushStatus::default();
        hush.model.state = "ready".into();
        st.on_hush_status_loaded(hush);
        st.on_pippen_status_loaded(LocalModelStatus {
            state: "ready".into(),
            detail: "Set up (v0.1.0).".into(),
            size_mb: 38,
            ..Default::default()
        });
        st.app.assistant_speak = true;
        (st, rx)
    }

    fn drain(rx: &mut tokio::sync::mpsc::UnboundedReceiver<BackendCommand>) -> Vec<BackendCommand> {
        let mut out = Vec::new();
        while let Ok(cmd) = rx.try_recv() {
            out.push(cmd);
        }
        out
    }

    fn send_question(
        st: &mut DesktopState,
        rx: &mut tokio::sync::mpsc::UnboundedReceiver<BackendCommand>,
        text: &str,
    ) -> u64 {
        assert!(st.start_assistant_hold(HoldSource::Key));
        let sid = st.assistant.dictation_session_id.expect("session id");
        st.release_assistant_hold(Some(HoldSource::Key));
        assert!(st.handle_assistant_dictation_result(sid, &[text.to_string()], ""));
        assert!(st.handle_assistant_dictation_ended(sid));
        drain(rx);
        st.assistant.turn_seq
    }

    fn done_turn(text: &str) -> AssistantTurn {
        AssistantTurn {
            turn: 7,
            pip: 55,
            state: "done".into(),
            rows: vec![ClientEntry::Assistant {
                id: 1,
                blocks: vec![ClientBlock::Text { text: text.into() }],
                stop_reason: None,
                error: None,
                model: None,
                provider: None,
                at: None,
                partial: None,
            }],
            speech: TurnSpeech {
                ack: None,
                rest: Some(text.into()),
            },
            ..Default::default()
        }
    }

    fn spoken_reply(cmd: &BackendCommand) -> Option<(u64, String)> {
        match cmd {
            BackendCommand::AssistantSpeak {
                utterance_id, text, ..
            } => Some((*utterance_id, text.clone())),
            _ => None,
        }
    }

    #[test]
    fn hold_to_talk_dictation_sends_pip_ask_and_speaks_reply() {
        let (mut st, mut rx) = ready_state();
        assert!(st.start_assistant_hold(HoldSource::Key));
        assert_eq!(st.assistant.phase, AssistantPhase::Listening);
        let sid = st.assistant.dictation_session_id.expect("session id");
        let cmds = drain(&mut rx);
        assert!(
            cmds.iter()
                .any(|c| matches!(c, BackendCommand::AssistantPrepareSpeech))
        );
        assert!(cmds.iter().any(
            |c| matches!(c, BackendCommand::StartDictation { session_id } if *session_id == sid)
        ));

        assert!(st.handle_assistant_dictation_result(sid, &["Check".into()], "the build"));
        assert_eq!(st.assistant.settled, "Check");
        assert_eq!(st.assistant.interim, "the build");

        st.release_assistant_hold(Some(HoldSource::Key));
        assert_eq!(st.assistant.phase, AssistantPhase::Transcribing);
        assert!(st.handle_assistant_dictation_result(sid, &["Check the build".into()], ""));
        assert!(st.handle_assistant_dictation_ended(sid));

        assert_eq!(st.assistant.phase, AssistantPhase::Thinking);
        assert_eq!(st.assistant.prompt, "Check the build");
        let cmds = drain(&mut rx);
        assert!(cmds.iter().any(|c| matches!(
            c,
            BackendCommand::AssistantAsk { text, .. } if text == "Check the build"
        )));

        let turn_seq = st.assistant.turn_seq;
        // First working snapshot triggers instant acknowledgement.
        st.on_assistant_turn_snapshot(
            turn_seq,
            AssistantTurn {
                turn: 7,
                pip: 55,
                state: "working".into(),
                ..Default::default()
            },
        );
        assert_eq!(st.assistant.phase, AssistantPhase::Speaking);
        let cmds = drain(&mut rx);
        assert!(
            cmds.iter()
                .any(|c| matches!(c, BackendCommand::AssistantSpeak { .. }))
        );

        // Final done snapshot cuts instant ack short and speaks PiP's answer.
        st.on_assistant_turn_snapshot(
            turn_seq,
            AssistantTurn {
                turn: 7,
                pip: 55,
                state: "done".into(),
                rows: vec![ClientEntry::Assistant {
                    id: 1,
                    blocks: vec![ClientBlock::Text {
                        text: "All tests pass in `app.ts`.".into(),
                    }],
                    stop_reason: None,
                    error: None,
                    model: None,
                    provider: None,
                    at: None,
                    partial: None,
                }],
                speech: TurnSpeech {
                    ack: None,
                    rest: Some("All tests pass in `app.ts`.".into()),
                },
                ..Default::default()
            },
        );
        let cmds = drain(&mut rx);
        assert!(cmds.iter().any(|c| matches!(
            c,
            BackendCommand::AssistantSpeak { text, .. } if text == "All tests pass in app dot T S."
        )));

        // Stop speaking immediately cancels audio and transitions to Done while keeping answer.
        st.stop_assistant_speaking();
        assert_eq!(st.assistant.phase, AssistantPhase::Done);
        assert_eq!(st.assistant.answer, "All tests pass in `app.ts`.");
        let cmds = drain(&mut rx);
        assert!(
            cmds.iter()
                .any(|c| matches!(c, BackendCommand::AssistantStopSpeech))
        );
    }

    #[test]
    fn non_pip_user_cannot_open_or_hold_assistant_mode() {
        let (mut st, _rx) = ready_state();
        st.app.server_meta.pip = false;
        assert!(!assistant_enabled(&st));
        assert!(!st.start_assistant_hold(HoldSource::Key));
        assert_eq!(st.assistant.phase, AssistantPhase::Closed);
        st.open_assistant();
        assert_eq!(st.assistant.phase, AssistantPhase::Closed);
    }

    #[test]
    fn empty_dictation_closes_overlay_with_heard_nothing_notice() {
        let (mut st, _rx) = ready_state();
        assert!(st.start_assistant_hold(HoldSource::Key));
        let sid = st.assistant.dictation_session_id.unwrap();
        st.release_assistant_hold(Some(HoldSource::Key));
        assert!(st.handle_assistant_dictation_ended(sid));
        assert_eq!(st.assistant.phase, AssistantPhase::Closed);
        assert!(st.app.notices.iter().any(|n| n.message == "Heard nothing."));
    }

    #[test]
    fn replay_requires_speech_ready_voice_and_permissions() {
        let (mut st, mut rx) = ready_state();
        st.app.assistant_speak = false;
        let seq = send_question(&mut st, &mut rx, "Answer?");
        st.on_assistant_turn_snapshot(seq, done_turn("Answer."));
        assert!(!drain(&mut rx).iter().any(|c| spoken_reply(c).is_some()));
        assert!(!st.can_replay_assistant());

        st.app.assistant_speak = true;
        let seq = send_question(&mut st, &mut rx, "Answer again?");
        st.on_assistant_turn_snapshot(seq, done_turn("Answer."));
        let id = drain(&mut rx)
            .iter()
            .find_map(spoken_reply)
            .expect("PiP speech")
            .0;
        st.on_assistant_speech_failed(seq, id, "Audio playback failed: device lost".into());
        assert!(st.can_replay_assistant());

        st.app.assistant_speak = false;
        assert!(!st.can_replay_assistant());
        st.replay_assistant_reply();
        assert!(!drain(&mut rx).iter().any(|c| spoken_reply(c).is_some()));
        assert_eq!(st.assistant.phase, AssistantPhase::Done);
        st.app.assistant_speak = true;
        assert!(st.can_replay_assistant());

        st.app.user.role = "viewer".into();
        assert!(!st.can_replay_assistant());
        st.replay_assistant_reply();
        assert!(!drain(&mut rx).iter().any(|c| spoken_reply(c).is_some()));
        st.app.user.role = "owner".into();
        assert!(st.can_replay_assistant());

        st.app.connection = pp_state::ConnectionStatus::Connected {
            url: "http://localhost".into(),
        };
        st.app.connection_id = Some("connected".into());
        st.app.server_meta.pocket_version = Some("0.31.9".into());
        assert!(!st.can_replay_assistant());
        st.app.server_meta.pocket_version = Some("0.36.7".into());
        assert!(st.can_replay_assistant());

        st.on_pippen_status_loaded(LocalModelStatus {
            state: "installing".into(),
            ..Default::default()
        });
        assert!(!st.can_replay_assistant());
        st.replay_assistant_reply();
        assert!(!drain(&mut rx).iter().any(|c| spoken_reply(c).is_some()));
        assert_eq!(st.assistant.phase, AssistantPhase::Done);
    }

    #[test]
    fn blocked_audio_failure_preserves_order_and_replays_once() {
        let (mut st, mut rx) = ready_state();
        let seq = send_question(&mut st, &mut rx, "Question?");
        st.on_assistant_turn_snapshot(seq, done_turn("First."));
        let first_id = drain(&mut rx)
            .iter()
            .find_map(spoken_reply)
            .expect("first PiP speech")
            .0;

        st.enqueue_assistant_speech("Second.".into(), SpeechKind::Pip);
        st.enqueue_assistant_speech("Third.".into(), SpeechKind::Pip);
        st.enqueue_assistant_speech("Not spoken.".into(), SpeechKind::Instant);
        drain(&mut rx);
        st.on_assistant_speech_failed(
            seq,
            first_id,
            "Audio output failed: device unavailable".into(),
        );
        assert!(st.can_replay_assistant());
        assert_eq!(
            st.assistant.speech_replay,
            vec![
                "First.".to_string(),
                "Second.".to_string(),
                "Third.".to_string()
            ]
        );
        assert!(
            !st.app
                .notices
                .iter()
                .any(|n| n.message.starts_with("Spoken reply failed"))
        );

        st.replay_assistant_reply();
        let cmds = drain(&mut rx);
        let speaks: Vec<(u64, String)> = cmds.iter().filter_map(spoken_reply).collect();
        assert_eq!(speaks.len(), 1);
        assert_eq!(speaks[0].1, "First.\n\nSecond.\n\nThird.");
        assert_ne!(speaks[0].0, first_id);
        let replay_id = speaks[0].0;
        assert_eq!(st.assistant.phase, AssistantPhase::Speaking);

        st.replay_assistant_reply();
        assert!(!drain(&mut rx).iter().any(|c| spoken_reply(c).is_some()));
        assert_eq!(st.assistant.phase, AssistantPhase::Speaking);

        st.on_assistant_speech_ended(seq, first_id);
        st.on_assistant_speech_failed(seq, first_id, "Audio playback failed: stale".into());
        assert_eq!(st.assistant.phase, AssistantPhase::Speaking);
        assert!(!drain(&mut rx).iter().any(|c| spoken_reply(c).is_some()));

        st.on_assistant_speech_ended(seq, replay_id);
        assert_eq!(st.assistant.phase, AssistantPhase::Done);
        assert!(!st.can_replay_assistant());
    }

    #[test]
    fn stale_speech_events_and_turn_change_clear_replay() {
        let (mut st, mut rx) = ready_state();
        let seq = send_question(&mut st, &mut rx, "Question?");
        st.on_assistant_turn_snapshot(seq, done_turn("Answer."));
        let id = drain(&mut rx)
            .iter()
            .find_map(spoken_reply)
            .expect("PiP speech")
            .0;
        st.on_assistant_speech_failed(seq, id, "Audio playback failed: lost".into());
        assert!(st.can_replay_assistant());

        st.on_assistant_speech_failed(seq + 1, id + 99, "Audio playback failed: stale".into());
        st.on_assistant_speech_ended(seq + 1, id);
        assert!(st.can_replay_assistant());
        assert_eq!(st.assistant.speech_replay, vec!["Answer.".to_string()]);

        let _next_seq = send_question(&mut st, &mut rx, "Next?");
        assert!(st.assistant.speech_replay.is_empty());
        assert!(!st.can_replay_assistant());
        st.close_assistant();
        assert!(st.assistant.speech_replay.is_empty());
    }
}
