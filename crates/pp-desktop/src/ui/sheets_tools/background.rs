use pp_protocol::types::{
    BackgroundOutputResponse, BackgroundTaskItem, ConversationId, JobStatusRow, JobSupervision,
};
use pp_state::{ActiveModal, AppAction};
use rune::{Cursor, El, Icon, ScrollSpec, Tx, WakeKey, col, row, text};
use rune_kit::{AnsiLog, AnsiLogView, Kit, headless};

use crate::app_state::{AgyRunViewerState, DesktopState, Overlay};
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketScrollBar, PocketTokens};
use crate::ui::icons;
use crate::ui::sheets_settings::widgets::{
    badge_pill, compact_btn, compact_icon_btn, danger_compact_icon_btn, kit_focus_ring,
    modal_header, primary_icon_btn, sheet_toggle,
};
use crate::worker::BackendCommand;

use super::widgets::{badge_pill_icon, empty_modal_body};

// ---------------------------------------------------------------------------
// Background Jobs Sheet (B2-28b: P-197 live tail, P-198 job status & paging)
// ---------------------------------------------------------------------------

/// Maximum characters held and requested per output read (matches web `CHARS = 20_000`).
pub(crate) const BACKGROUND_OUTPUT_CHARS: usize = 20_000;
/// Distance in points from the bottom of the output viewport still treated as following the end
/// (matches web `AT_END = 24`).
const AT_END_PX: f32 = 24.0;
/// Output live-tail polling interval on the frame clock (matches web `OUTPUT_EVERY_MS = 1000`).
const OUTPUT_POLL_INTERVAL_SECS: f64 = 1.0;
/// Task list and job status polling interval on the frame clock (matches web `LIST_EVERY_MS = 3000`).
const LIST_POLL_INTERVAL_SECS: f64 = 3.0;
/// Tolerance for floating-point frame clock comparisons.
const POLL_CLOCK_EPS: f64 = 1e-4;
/// Stable wake key for frame-clock polling while the Background modal is open.
const BG_POLL_WAKE_KEY: WakeKey = WakeKey::new(0x4247_504F_4C4C);

/// Per-sheet UI state for live output tailing, auto-follow, and job status paging.
#[derive(Debug, Clone)]
pub(crate) struct BackgroundSheetState {
    pub(crate) conv_id: Option<ConversationId>,
    pub(crate) tail_task_id: Option<u64>,
    pub(crate) tail_attempt_id: Option<String>,
    pub(crate) tail_from: Option<u64>,
    pub(crate) tail_skipped: u64,
    pub(crate) tail_loading: bool,
    pub(crate) tail_inflight: bool,
    pub(crate) tail_ended: bool,
    pub(crate) tail_error: Option<String>,
    pub(crate) follow_output: bool,
    pub(crate) last_output_poll_secs: Option<f64>,
    pub(crate) last_list_poll_secs: Option<f64>,
    pub(crate) jobs_open: bool,
    pub(crate) jobs_conv_id: Option<ConversationId>,
    pub(crate) jobs_after: Option<String>,
    pub(crate) jobs_page: Option<JobSupervision>,
    pub(crate) jobs_loading: bool,
    pub(crate) jobs_inflight: bool,
    pub(crate) jobs_error: Option<String>,
    pub(crate) last_jobs_poll_secs: Option<f64>,
}

impl Default for BackgroundSheetState {
    fn default() -> Self {
        Self {
            conv_id: None,
            tail_task_id: None,
            tail_attempt_id: None,
            tail_from: None,
            tail_skipped: 0,
            tail_loading: false,
            tail_inflight: false,
            tail_ended: false,
            tail_error: None,
            follow_output: true,
            last_output_poll_secs: None,
            last_list_poll_secs: None,
            jobs_open: false,
            jobs_conv_id: None,
            jobs_after: None,
            jobs_page: None,
            jobs_loading: false,
            jobs_inflight: false,
            jobs_error: None,
            last_jobs_poll_secs: None,
        }
    }
}

impl BackgroundSheetState {
    pub(crate) fn on_modal_closed(&mut self) {
        self.tail_inflight = false;
        self.jobs_inflight = false;
        self.last_output_poll_secs = None;
        self.last_list_poll_secs = None;
        self.last_jobs_poll_secs = None;
    }

    fn reset_for_conv(&mut self, cid: ConversationId) {
        let jobs_open = self.jobs_open;
        *self = Self::default();
        self.conv_id = Some(cid);
        self.jobs_open = jobs_open;
        if jobs_open {
            self.jobs_conv_id = Some(cid);
            self.jobs_loading = true;
        }
    }

    fn reset_tail_for_task(
        &mut self,
        cid: ConversationId,
        task_id: u64,
        attempt_id: Option<String>,
        ended: bool,
    ) {
        self.conv_id = Some(cid);
        self.tail_task_id = Some(task_id);
        self.tail_attempt_id = attempt_id;
        self.tail_from = None;
        self.tail_skipped = 0;
        self.tail_loading = false;
        self.tail_inflight = false;
        self.tail_ended = ended;
        self.tail_error = None;
        self.follow_output = true;
        self.last_output_poll_secs = None;
    }
}

/// Whether a background task is still running or starting (matches web `isLive`).
pub(crate) fn is_live_task(task: &BackgroundTaskItem) -> bool {
    task.status.eq_ignore_ascii_case("running")
        || task.status.eq_ignore_ascii_case("starting")
        || task.status.eq_ignore_ascii_case("queued")
        || task.queued
}

/// Keeps at most the last `max_chars` Unicode scalar values of `s`, always slicing on a UTF-8
/// char boundary (matching web `.slice(-CHARS)` without splitting multibyte UTF-8).
fn trim_tail_chars(s: &str, max_chars: usize) -> String {
    let total = s.chars().count();
    if total <= max_chars {
        return s.to_string();
    }
    let drop_chars = total - max_chars;
    match s.char_indices().nth(drop_chars) {
        Some((byte_idx, _)) => s[byte_idx..].to_string(),
        None => String::new(),
    }
}

/// Formats an epoch-millisecond timestamp deterministically in UTC (`YYYY-MM-DD HH:MM:SS UTC`).
fn format_utc_stamp(ms: u64) -> String {
    let secs = ms / 1000;
    let time_of_day = secs % 86_400;
    let hours = time_of_day / 3600;
    let mins = (time_of_day % 3600) / 60;
    let rem_secs = time_of_day % 60;
    let z = (secs / 86_400) as i64 + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + i64::from(m <= 2);
    format!("{year:04}-{m:02}-{d:02} {hours:02}:{mins:02}:{rem_secs:02} UTC")
}

impl DesktopState {
    /// Selects a background task for live output inspection and triggers an immediate initial
    /// output fetch.
    pub(crate) fn select_background_task(
        &mut self,
        cid: ConversationId,
        task_id: u64,
        attempt_id: Option<String>,
        tx: &mut Tx,
    ) {
        if let Some(room) = self.app.rooms.get_mut(&cid) {
            room.selected_bg_task = Some(task_id);
            room.selected_bg_output = None;
        }
        self.background_ui
            .reset_tail_for_task(cid, task_id, attempt_id.clone(), false);
        self.background_ui.tail_loading = true;
        self.background_ui.tail_inflight = true;
        self.background_ui.last_output_poll_secs = Some(self.now_secs);
        tx.scroll_to_bottom_instant("bg-output-scroll");
        self.send_command(BackendCommand::PollBackgroundOutput {
            conv_id: cid,
            task_id,
            attempt_id,
            from: None,
            chars: BACKGROUND_OUTPUT_CHARS,
        });
    }

    /// Toggles the collapsible "Job status and recent outcomes" section.
    pub(crate) fn toggle_background_jobs(&mut self, cid: ConversationId) {
        if self.background_ui.jobs_open {
            self.background_ui.jobs_open = false;
            self.background_ui.jobs_inflight = false;
            self.background_ui.last_jobs_poll_secs = None;
            return;
        }
        self.background_ui.conv_id = Some(cid);
        self.background_ui.jobs_open = true;
        self.background_ui.jobs_conv_id = Some(cid);
        self.background_ui.jobs_after = None;
        self.background_ui.jobs_page = None;
        self.background_ui.jobs_error = None;
        self.background_ui.jobs_loading = true;
        self.background_ui.jobs_inflight = true;
        self.background_ui.last_jobs_poll_secs = Some(self.now_secs);
        self.send_command(BackendCommand::LoadBackgroundJobs {
            conv_id: cid,
            after: None,
        });
    }

    /// Moves the job status view to the requested cursor (`None` = first page).
    pub(crate) fn turn_background_jobs_page(&mut self, cid: ConversationId, after: Option<String>) {
        self.background_ui.conv_id = Some(cid);
        self.background_ui.jobs_open = true;
        self.background_ui.jobs_conv_id = Some(cid);
        self.background_ui.jobs_after = after.clone();
        self.background_ui.jobs_page = None;
        self.background_ui.jobs_error = None;
        self.background_ui.jobs_loading = true;
        self.background_ui.jobs_inflight = true;
        self.background_ui.last_jobs_poll_secs = Some(self.now_secs);
        self.send_command(BackendCommand::LoadBackgroundJobs {
            conv_id: cid,
            after,
        });
    }

    /// Applies a polled output slice (`BackendEvent::BackgroundOutputPolled`, P-197).
    /// Returns whether any value read by a view changed (X-277).
    pub(crate) fn apply_background_output_polled(
        &mut self,
        conv_id: ConversationId,
        task_id: u64,
        attempt_id: String,
        requested_from: Option<u64>,
        output: BackgroundOutputResponse,
    ) -> bool {
        let selected_matches = self
            .app
            .rooms
            .get(&conv_id)
            .and_then(|r| r.selected_bg_task)
            .is_none_or(|sel| sel == task_id);
        let ui_matches = self
            .background_ui
            .tail_task_id
            .is_none_or(|tid| tid == task_id)
            && self
                .background_ui
                .conv_id
                .is_none_or(|cid| cid == conv_id);
        if !selected_matches || !ui_matches {
            return false;
        }

        let mut changed = false;
        let append = self.background_ui.tail_from.is_some() && requested_from.is_some();
        let room = self.app.rooms.entry(conv_id).or_default();
        if room.selected_bg_task != Some(task_id) {
            room.selected_bg_task = Some(task_id);
            changed = true;
        }
        if !append || !output.text.is_empty() || room.selected_bg_output.is_none() {
            let next_text = if append {
                let prev = room.selected_bg_output.as_deref().unwrap_or("");
                let mut combined = String::with_capacity(prev.len() + output.text.len());
                combined.push_str(prev);
                combined.push_str(&output.text);
                trim_tail_chars(&combined, BACKGROUND_OUTPUT_CHARS)
            } else {
                trim_tail_chars(&output.text, BACKGROUND_OUTPUT_CHARS)
            };
            if room.selected_bg_output.as_deref() != Some(next_text.as_str()) {
                room.selected_bg_output = Some(next_text);
                changed = true;
            }
        }

        self.background_ui.conv_id = Some(conv_id);
        self.background_ui.tail_task_id = Some(task_id);
        self.background_ui.tail_attempt_id = Some(attempt_id);
        self.background_ui.tail_from = Some(output.to);
        let next_skipped = if append {
            self.background_ui
                .tail_skipped
                .saturating_add(output.skipped)
        } else {
            output.skipped
        };
        if self.background_ui.tail_skipped != next_skipped {
            self.background_ui.tail_skipped = next_skipped;
            changed = true;
        }
        if self.background_ui.tail_loading {
            self.background_ui.tail_loading = false;
            changed = true;
        }
        self.background_ui.tail_inflight = false;
        if self.background_ui.tail_error.is_some() {
            self.background_ui.tail_error = None;
            changed = true;
        }

        if let Some(item) = output.item {
            self.background_ui.tail_ended = !is_live_task(&item);
            if let Some(existing) = room
                .background
                .iter_mut()
                .find(|t| t.task_id == task_id || (!item.id.is_empty() && t.id == item.id))
            {
                let next_started = if item.started_at != 0 {
                    item.started_at
                } else {
                    existing.started_at
                };
                if existing.status != item.status
                    || existing.outcome != item.outcome
                    || existing.code != item.code
                    || existing.ended_at != item.ended_at
                    || existing.started_at != next_started
                    || existing.queued != item.queued
                {
                    existing.status = item.status;
                    existing.outcome = item.outcome;
                    existing.code = item.code;
                    existing.ended_at = item.ended_at;
                    existing.started_at = next_started;
                    existing.queued = item.queued;
                    changed = true;
                }
            }
        } else {
            self.background_ui.tail_ended = room
                .background
                .iter()
                .find(|t| t.task_id == task_id)
                .is_some_and(|t| !is_live_task(t));
        }

        changed
    }

    /// Applies an inline output load failure (`BackendEvent::BackgroundOutputFailed`, P-197).
    pub(crate) fn apply_background_output_failed(
        &mut self,
        conv_id: ConversationId,
        task_id: u64,
        error: String,
    ) {
        if self
            .background_ui
            .conv_id
            .is_some_and(|cid| cid != conv_id)
            || self
                .background_ui
                .tail_task_id
                .is_some_and(|tid| tid != task_id)
        {
            return;
        }
        self.background_ui.tail_loading = false;
        self.background_ui.tail_inflight = false;
        self.background_ui.tail_error = Some(error);
    }

    /// Applies a loaded job status page (`BackendEvent::BackgroundJobsLoaded`, P-198).
    pub(crate) fn apply_background_jobs_loaded(
        &mut self,
        conv_id: ConversationId,
        after: Option<String>,
        page: JobSupervision,
    ) {
        if self
            .background_ui
            .jobs_conv_id
            .is_some_and(|cid| cid != conv_id)
        {
            return;
        }
        if self.background_ui.jobs_after != after {
            return;
        }
        self.background_ui.jobs_conv_id = Some(conv_id);
        self.background_ui.jobs_page = Some(page);
        self.background_ui.jobs_loading = false;
        self.background_ui.jobs_inflight = false;
        self.background_ui.jobs_error = None;
    }

    /// Applies a job status load error (`BackendEvent::BackgroundJobsFailed`, P-198).
    pub(crate) fn apply_background_jobs_failed(
        &mut self,
        conv_id: ConversationId,
        after: Option<String>,
        error: String,
    ) {
        if self
            .background_ui
            .jobs_conv_id
            .is_some_and(|cid| cid != conv_id)
        {
            return;
        }
        if self.background_ui.jobs_after != after {
            return;
        }
        self.background_ui.jobs_page = None;
        self.background_ui.jobs_loading = false;
        self.background_ui.jobs_inflight = false;
        self.background_ui.jobs_error = Some(error);
    }

    /// Frame-clock poller called from `main::poll` while the Background modal is open (P-197, P-198).
    ///
    /// Uses Rune's logical frame clock (`now`) and `tx.wake_at_key` — never sleeps on the UI thread.
    pub(crate) fn tick_background_poll(&mut self, now: f64, tx: &mut Tx) -> bool {
        self.now_secs = now;
        if self.app.active_modal != Some(ActiveModal::Background)
            || !now.is_finite()
            || (self.app.demo_mode && self.cmd_tx.is_none())
        {
            if self.background_ui.last_output_poll_secs.is_some()
                || self.background_ui.last_list_poll_secs.is_some()
                || self.background_ui.last_jobs_poll_secs.is_some()
            {
                self.background_ui.on_modal_closed();
            }
            tx.cancel_wake(BG_POLL_WAKE_KEY);
            return false;
        }

        let Some(cid) = self.app.active_room().map(|r| r.header.id) else {
            tx.cancel_wake(BG_POLL_WAKE_KEY);
            return false;
        };

        let mut changed = false;
        if self.background_ui.conv_id != Some(cid) {
            self.background_ui.reset_for_conv(cid);
            changed = true;
        }

        // Auto-select the first task if none is selected (or the selected one disappeared).
        let (selected_tid, selected_attempt, selected_live, queued, has_output, any_live) = {
            let room = self.app.rooms.get_mut(&cid).expect("active room exists");
            let valid = room
                .selected_bg_task
                .is_some_and(|tid| room.background.iter().any(|t| t.task_id == tid));
            if !valid && let Some(first) = room.background.first() {
                room.selected_bg_task = Some(first.task_id);
                room.selected_bg_output = None;
                changed = true;
            }
            let selected = room
                .selected_bg_task
                .and_then(|tid| room.background.iter().find(|t| t.task_id == tid));
            let tid = selected.map(|t| t.task_id);
            let attempt = selected
                .map(|t| t.id.clone())
                .filter(|s| !s.is_empty());
            // Queued commands can report "running", but have no output to follow yet.
            let queued =
                selected.is_some_and(|t| t.queued || t.status.eq_ignore_ascii_case("queued"));
            let live = selected.is_some_and(is_live_task);
            let has_out = room.selected_bg_output.is_some();
            (
                tid,
                attempt,
                live,
                queued,
                has_out,
                room.background.iter().any(is_live_task),
            )
        };

        if let Some(tid) = selected_tid {
            if self.background_ui.tail_task_id != Some(tid) {
                self.background_ui.reset_tail_for_task(
                    cid,
                    tid,
                    selected_attempt.clone(),
                    !selected_live && has_output,
                );
                changed = true;
            } else if selected_live {
                self.background_ui.tail_ended = false;
            }
        }

        let mut next_wake: Option<f64> = None;
        let mut schedule = |t: f64| {
            next_wake = Some(match next_wake {
                Some(prev) => prev.min(t),
                None => t,
            });
        };

        // 1. Live output tail (every 1 s while the job runs, or initial load if not yet fetched).
        if let Some(tid) = selected_tid {
            let needs_initial = self.background_ui.tail_from.is_none()
                && !has_output
                && self.background_ui.tail_error.is_none();
            let should_tail =
                !queued && (needs_initial || (!self.background_ui.tail_ended && selected_live));
            if should_tail {
                if self.background_ui.tail_inflight {
                    schedule(now + OUTPUT_POLL_INTERVAL_SECS);
                } else {
                    let due = match self.background_ui.last_output_poll_secs {
                        None => true,
                        Some(last) => now - last + POLL_CLOCK_EPS >= OUTPUT_POLL_INTERVAL_SECS,
                    };
                    if due {
                        self.background_ui.last_output_poll_secs = Some(now);
                        self.background_ui.tail_inflight = true;
                        if needs_initial {
                            self.background_ui.tail_loading = true;
                            changed = true;
                        }
                        self.send_command(BackendCommand::PollBackgroundOutput {
                            conv_id: cid,
                            task_id: tid,
                            attempt_id: self
                                .background_ui
                                .tail_attempt_id
                                .clone()
                                .or(selected_attempt),
                            from: self.background_ui.tail_from,
                            chars: BACKGROUND_OUTPUT_CHARS,
                        });
                        schedule(now + OUTPUT_POLL_INTERVAL_SECS);
                    } else if let Some(last) = self.background_ui.last_output_poll_secs {
                        schedule(last + OUTPUT_POLL_INTERVAL_SECS);
                    }
                }
            }
        }

        // Session updates announce new tasks. An idle list needs no timer of its own.
        let reported_live = self
            .app
            .session_by_id(cid)
            .is_some_and(|s| s.background.unwrap_or(0) > 0 || s.background_queued.unwrap_or(0) > 0);
        if any_live || reported_live {
            let last = self.background_ui.last_list_poll_secs.get_or_insert(now);
            if now - *last + POLL_CLOCK_EPS >= LIST_POLL_INTERVAL_SECS {
                *last = now;
                schedule(now + LIST_POLL_INTERVAL_SECS);
                self.dispatch(AppAction::LoadBackground(cid));
            } else {
                schedule(*last + LIST_POLL_INTERVAL_SECS);
            }
        } else {
            self.background_ui.last_list_poll_secs = None;
        }

        // Supervision also includes linked workers. Once the page is idle, session
        // updates can restart polling without a permanent three-second timer.
        if self.background_ui.jobs_open
            && (any_live
                || reported_live
                || self.background_ui.last_jobs_poll_secs.is_none()
                || self
                    .background_ui
                    .jobs_page
                    .as_ref()
                    .is_some_and(|p| !p.current.is_empty())
                || self.app.sessions.iter().any(|s| {
                    s.linked_from.as_ref().is_some_and(|lead| lead.id == cid)
                        && s.background.unwrap_or(0) > 0
                }))
            && crate::ui::server_compat::server_feature_available(
                self,
                crate::ui::server_compat::ServerFeature::BackgroundJobs,
            )
        {
            if self.background_ui.jobs_inflight {
                schedule(now + LIST_POLL_INTERVAL_SECS);
            } else {
                let due = match self.background_ui.last_jobs_poll_secs {
                    None => true,
                    Some(last) => now - last + POLL_CLOCK_EPS >= LIST_POLL_INTERVAL_SECS,
                };
                if due {
                    self.background_ui.last_jobs_poll_secs = Some(now);
                    self.background_ui.jobs_inflight = true;
                    self.send_command(BackendCommand::LoadBackgroundJobs {
                        conv_id: cid,
                        after: self.background_ui.jobs_after.clone(),
                    });
                    schedule(now + LIST_POLL_INTERVAL_SECS);
                } else if let Some(last) = self.background_ui.last_jobs_poll_secs {
                    schedule(last + LIST_POLL_INTERVAL_SECS);
                }
            }
        }

        match next_wake {
            Some(due) => tx.wake_at_key(BG_POLL_WAKE_KEY, due),
            None => tx.cancel_wake(BG_POLL_WAKE_KEY),
        }

        changed
    }
}

/// Compact accessible button whose press handler needs `&mut Tx` (e.g. scroll-to-bottom).
#[allow(clippy::too_many_arguments)]
fn tx_icon_button(
    key: impl Into<String>,
    icon: &'static Icon,
    icon_size: f32,
    label: &str,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState, &mut Tx) + 'static,
) -> El {
    let body = row()
        .key(key.into())
        .min_h(38.0)
        .px(12.0)
        .py(4.0)
        .gap(5.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .hover_fill(k.c.hover)
        .child(icons::svg(icon, icon_size, t.muted).a11y_hidden())
        .child(text(label).font(k.ty.small_medium).color(t.text));
    let content = kit_focus_ring(body.cursor(Cursor::Pointer).hit(), k);
    headless::Button::new(content)
        .label(label)
        .press_on_return(true)
        .on_press(on_press)
        .build()
}

pub fn render_background_modal(s: &DesktopState, k: &Kit) -> El {
    let t = k.ext::<PocketTokens>();
    let Some(room) = s.app.active_room() else {
        return col()
            .key("bg-modal-empty")
            .w_full()
            .child(modal_header(
                "bg",
                &icons::TERMINAL,
                "Background Jobs",
                None,
                None,
                k,
                &t,
            ))
            .child(empty_modal_body(
                "No active session",
                "Open a session to inspect and control background shell jobs.",
                k,
                &t,
            ));
    };

    let cid = room.header.id;
    let running_count = room.background.iter().filter(|b| is_live_task(b)).count();
    let subtitle = format!(
        "{} · {} jobs ({running_count} active)",
        room.display_title(),
        room.background.len()
    );
    let header = modal_header(
        "bg",
        &icons::TERMINAL,
        "Background Jobs",
        Some(&subtitle),
        None,
        k,
        &t,
    );

    let refresh_btn = compact_icon_btn(
        "bg-refresh-btn",
        &icons::RELOAD,
        13.5,
        "Refresh",
        k,
        &t,
        move |st| {
            st.dispatch(AppAction::LoadBackground(cid));
            if let Some(tid) = st.app.rooms.get(&cid).and_then(|r| r.selected_bg_task)
                && !st.background_ui.tail_inflight
            {
                let attempt_id = st.background_ui.tail_attempt_id.clone().or_else(|| {
                    st.app.rooms.get(&cid).and_then(|r| {
                        r.background
                            .iter()
                            .find(|t| t.task_id == tid)
                            .map(|t| t.id.clone())
                            .filter(|s| !s.is_empty())
                    })
                });
                st.background_ui.tail_inflight = true;
                st.background_ui.last_output_poll_secs = Some(st.now_secs);
                st.send_command(BackendCommand::PollBackgroundOutput {
                    conv_id: cid,
                    task_id: tid,
                    attempt_id,
                    from: st.background_ui.tail_from,
                    chars: BACKGROUND_OUTPUT_CHARS,
                });
            }
            if st.background_ui.jobs_open
                && !st.background_ui.jobs_inflight
                && crate::ui::server_compat::server_feature_available(
                    st,
                    crate::ui::server_compat::ServerFeature::BackgroundJobs,
                )
            {
                st.background_ui.jobs_inflight = true;
                st.background_ui.last_jobs_poll_secs = Some(st.now_secs);
                st.send_command(BackendCommand::LoadBackgroundJobs {
                    conv_id: cid,
                    after: st.background_ui.jobs_after.clone(),
                });
            }
        },
    );

    let toolbar = row()
        .key("bg-toolbar")
        .w_full()
        .px(28.0)
        .py(12.0)
        .gap(8.0)
        .items_center()
        .justify_between()
        .fill(t.card)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(
            text(format!("{} background tasks", room.background.len()))
                .font(k.ty.small_medium)
                .color(t.muted),
        )
        .child(refresh_btn);

    let jobs_section = crate::ui::server_compat::server_feature_available(
        s,
        crate::ui::server_compat::ServerFeature::BackgroundJobs,
    )
    .then(|| render_job_status_section(s, cid, k, &t));

    // Task list (bounded scroll that shrinks cleanly at short viewports)
    let mut tasks_inner = col().w_full().px(28.0).py(16.0).gap(12.0);
    if room.background.is_empty() {
        tasks_inner = tasks_inner.child(
            col().key("bg-tasks-empty").w_full().py(24.0).center().child(
                text("No background tasks in this session.")
                    .font(k.ty.small)
                    .color(t.muted),
            ),
        );
    } else {
        for (idx, task) in room.background.iter().enumerate() {
            let selected = room.selected_bg_task == Some(task.task_id);
            tasks_inner = tasks_inner.child(render_bg_task_row(cid, idx, task, selected, k, &t));
        }
    }

    let task_scroll = col()
        .key("bg-tasks-scroll")
        .w_full()
        .h(220.0)
        .shrink()
        .min_h(0.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .scroll(ScrollSpec::default())
        .child(tasks_inner)
        .pocket_scroll_bar(k);

    // Live ANSI output section (P-197)
    let selected_task = room
        .selected_bg_task
        .and_then(|tid| room.background.iter().find(|t| t.task_id == tid));
    let selected_live = selected_task.is_some_and(is_live_task);
    let output_title = match room.selected_bg_task {
        Some(tid) if selected_live => format!("Output · Task #{tid} · live"),
        Some(tid) => format!("Output · Task #{tid}"),
        None => "Task Output".to_string(),
    };

    let has_output = room
        .selected_bg_output
        .as_deref()
        .is_some_and(|raw| !raw.is_empty());

    let mut output_header = row()
        .key("bg-output-header")
        .w_full()
        .min_w(0.0)
        .gap(8.0)
        .items_center()
        .justify_between()
        .child(
            text(output_title)
                .font(k.ty.ui_medium)
                .color(t.muted)
                .truncate(),
        );

    if !s.background_ui.follow_output && has_output {
        let jump_btn = tx_icon_button(
            "bg-jump-to-end",
            &icons::CHEVRON_DOWN,
            13.0,
            "Jump to the end",
            k,
            &t,
            |st, tx| {
                st.background_ui.follow_output = true;
                tx.scroll_to_bottom("bg-output-scroll");
            },
        );
        output_header = output_header.child(jump_btn);
    }

    let output_area = if let Some(raw) = room.selected_bg_output.as_deref()
        && !raw.is_empty()
    {
        let log = AnsiLog::parse(raw);
        let ansi_view = AnsiLogView::new(&log)
            .plain()
            .wrap_anywhere(true)
            .internal_scroll(false)
            .pad_x(10.0)
            .pad_y(8.0)
            .build(k);

        col()
            .key("bg-output-scroll")
            .w_full()
            .h(280.0)
            .shrink()
            .min_h(0.0)
            .radius(k.ext::<pp_design::DesignTokens>().radius.card)
            .fill(t.well)
            .border(1.0, t.hair_strong)
            .clip_rounded(k.ext::<pp_design::DesignTokens>().radius.card)
            .scroll(ScrollSpec { stick_bottom: true })
            .on_scroll_tail_gap_if(AT_END_PX, |st: &mut DesktopState, away| {
                let next_follow = !away;
                if st.background_ui.follow_output != next_follow {
                    st.background_ui.follow_output = next_follow;
                    true
                } else {
                    false
                }
            })
            .child(ansi_view)
            .pocket_scroll_bar(k)
    } else {
        let empty_msg = if let Some(ref err) = s.background_ui.tail_error {
            err.as_str()
        } else if s.background_ui.tail_loading {
            "Loading output…"
        } else if room.selected_bg_task.is_some() {
            "No output captured yet."
        } else {
            "Click Output on any task above to inspect live logs."
        };
        let empty_color = if s.background_ui.tail_error.is_some() {
            t.err
        } else {
            t.muted
        };
        col()
            .key("bg-output-empty")
            .w_full()
            .h(280.0)
            .shrink()
            .min_h(0.0)
            .center()
            .padding(12.0)
            .radius(k.ext::<pp_design::DesignTokens>().radius.card)
            .fill(t.well)
            .border(1.0, t.hair_strong)
            .child(text(empty_msg).font(k.ty.small).color(empty_color).flow())
    };

    let mut output_section = col()
        .key("bg-output-section")
        .w_full()
        .shrink()
        .min_h(0.0)
        .px(28.0)
        .py(16.0)
        .gap(10.0)
        .child(output_header);

    if s.background_ui.tail_skipped > 0 {
        output_section = output_section.child(
            row()
                .key("bg-output-skipped")
                .w_full()
                .min_w(0.0)
                .px(8.0)
                .py(4.0)
                .radius(t.r_row)
                .fill(t.card)
                .border(1.0, t.hair)
                .child(
                    text(format!(
                        "{} bytes skipped (earlier output omitted).",
                        s.background_ui.tail_skipped
                    ))
                    .font(k.ty.small)
                    .color(t.muted)
                    .flow(),
                ),
        );
    }

    if has_output && let Some(ref err) = s.background_ui.tail_error {
        output_section = output_section.child(
            row()
                .key("bg-output-error")
                .w_full()
                .min_w(0.0)
                .px(8.0)
                .py(4.0)
                .radius(t.r_row)
                .fill(t.err_soft)
                .border(1.0, t.err.alpha(0.35))
                .child(text(err.clone()).font(k.ty.small).color(t.err).flow()),
        );
    }

    output_section = output_section.child(output_area);

    col()
        .key("bg-modal-card")
        .w_full()
        .min_h(0.0)
        .on_unmount(|st: &mut DesktopState, tx: &mut Tx| {
            st.background_ui.on_modal_closed();
            tx.cancel_wake(BG_POLL_WAKE_KEY);
            tx.live_only();
        })
        .child(header)
        .child(toolbar)
        .children(jobs_section)
        .child(task_scroll)
        .child(output_section)
}

fn render_job_status_section(
    s: &DesktopState,
    cid: ConversationId,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let open = s.background_ui.jobs_open;
    let chevron = if open {
        &icons::CHEVRON_DOWN
    } else {
        &icons::CHEVRON_RIGHT
    };

    let mut summary_row = row()
        .key("bg-jobs-toggle")
        .w_full()
        .min_w(0.0)
        .min_h(42.0)
        .px(28.0)
        .py(8.0)
        .gap(8.0)
        .items_center()
        .justify_between()
        .fill(t.card)
        .hover_fill(k.c.hover)
        .child(
            row()
                .grow(1.0)
                .min_w(0.0)
                .gap(6.0)
                .items_center()
                .child(icons::svg(chevron, 13.0, t.muted).a11y_hidden())
                .child(
                    text("Job status and recent outcomes")
                        .font(k.ty.small_medium)
                        .color(t.text)
                        .truncate(),
                ),
        );

    if let Some(ref page) = s.background_ui.jobs_page
        && s.background_ui.jobs_conv_id == Some(cid)
    {
        let summary_label = format!("{} issues · {} active", page.failures.len(), page.current.len());
        let (fg, bg) = if !page.failures.is_empty() {
            (t.warn, t.warn_soft)
        } else {
            (t.muted, t.card_raised)
        };
        summary_row = summary_row.child(badge_pill(&summary_label, fg, bg, k, t));
    }

    let toggle_btn = sheet_toggle(
        summary_row,
        "Job status and recent outcomes",
        None,
        open,
        k,
        move |st| {
            st.toggle_background_jobs(cid);
        },
    );

    let mut section = col()
        .key("bg-jobs-section")
        .w_full()
        .min_w(0.0)
        .shrink()
        .min_h(0.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(toggle_btn);

    if !open {
        return section;
    }

    let mut body = col()
        .key("bg-jobs-body")
        .w_full()
        .min_w(0.0)
        .px(28.0)
        .py(14.0)
        .gap(12.0)
        .fill(t.well);

    let page_matches = s.background_ui.jobs_conv_id.is_none_or(|c| c == cid);
    if let Some(ref err) = s.background_ui.jobs_error
        && page_matches
    {
        body = body.child(
            row()
                .key("bg-jobs-error")
                .w_full()
                .min_w(0.0)
                .px(8.0)
                .py(6.0)
                .radius(t.r_row)
                .fill(t.err_soft)
                .border(1.0, t.err.alpha(0.35))
                .child(text(err.clone()).font(k.ty.small).color(t.err).flow()),
        );
    } else if let Some(ref page) = s.background_ui.jobs_page
        && page_matches
    {
        body = body.child(
            text("Recent timeouts, failures, stops and losses")
                .key("bg-jobs-failures-heading")
                .font(k.ty.small_medium)
                .color(t.text)
                .flow(),
        );
        if page.failures.is_empty() {
            body = body.child(
                text("None recorded on this page.")
                    .key("bg-jobs-failures-empty")
                    .font(k.ty.small)
                    .color(t.muted)
                    .flow(),
            );
        } else {
            for (idx, item) in page.failures.iter().enumerate() {
                body = body.child(render_job_attempt_row("fail", idx, item, k, t));
            }
        }

        body = body.child(
            text("Current attempts")
                .key("bg-jobs-current-heading")
                .font(k.ty.small_medium)
                .color(t.text)
                .flow(),
        );
        if page.current.is_empty() {
            body = body.child(
                text("No current attempts on this page.")
                    .key("bg-jobs-current-empty")
                    .font(k.ty.small)
                    .color(t.muted)
                    .flow(),
            );
        } else {
            for (idx, item) in page.current.iter().enumerate() {
                body = body.child(render_job_attempt_row("cur", idx, item, k, t));
            }
        }

        if page.truncated {
            body = body.child(
                text("Showing a limited set of recent records.")
                    .key("bg-jobs-truncated")
                    .font(k.ty.small)
                    .color(t.muted)
                    .flow(),
            );
        }

        let has_next = page.next.as_ref().is_some_and(|c| !c.is_empty());
        let has_after = s.background_ui.jobs_after.is_some();
        if has_next || has_after {
            let mut pager = row().key("bg-jobs-pager").w_full().gap(8.0).items_center();
            if let Some(next_cursor) = page.next.clone().filter(|c| !c.is_empty()) {
                pager = pager.child(compact_btn("bg-jobs-next", "More workers", k, t, move |st| {
                    st.turn_background_jobs_page(cid, Some(next_cursor.clone()));
                }));
            }
            if has_after {
                pager = pager.child(compact_btn("bg-jobs-first", "First page", k, t, move |st| {
                    st.turn_background_jobs_page(cid, None);
                }));
            }
            body = body.child(pager);
        }
    } else {
        body = body.child(
            text("Looking…")
                .key("bg-jobs-loading")
                .font(k.ty.small)
                .color(t.muted)
                .flow(),
        );
        if s.background_ui.jobs_after.is_some() {
            body = body.child(
                row().key("bg-jobs-loading-pager").w_full().child(compact_btn(
                    "bg-jobs-first",
                    "First page",
                    k,
                    t,
                    move |st| {
                        st.turn_background_jobs_page(cid, None);
                    },
                )),
            );
        }
    }

    let scroll = col()
        .key("bg-jobs-scroll")
        .w_full()
        .max_h(190.0)
        .shrink()
        .min_h(0.0)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
        .scroll(ScrollSpec::default())
        .child(body)
        .pocket_scroll_bar(k);

    section = section.child(scroll);
    section
}

fn job_attempt_state_label(item: &JobStatusRow) -> &'static str {
    match item.outcome.as_deref() {
        Some("timeout") => "Timed out",
        Some("failure") => "Failed",
        Some("lost") => "Lost",
        Some("stopped") => "Stopped",
        Some("exited") => "Command exited",
        _ if item.status.eq_ignore_ascii_case("starting") => "Starting",
        _ => "No recorded end",
    }
}

fn render_job_attempt_row(
    group: &str,
    idx: usize,
    item: &JobStatusRow,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let state = job_attempt_state_label(item);
    let title = match item.code {
        Some(code) => format!("{state} · exit {code}"),
        None => state.to_string(),
    };
    let title_color = match item.outcome.as_deref() {
        Some("timeout" | "failure" | "lost") => t.err,
        Some("stopped") => t.warn,
        Some("exited") if item.code == Some(0) => t.ok,
        Some("exited") if item.code.is_some() => t.err,
        _ => t.text,
    };

    let worker = if item.worker == "self" {
        "This session"
    } else {
        item.worker.as_str()
    };
    let job_line = format!("{worker} · Job {}", item.job_id);
    let attempt_line = match item.resumed_from.as_deref().filter(|s| !s.is_empty()) {
        Some(prev) => format!("Attempt {}: {} (resumed from {prev})", item.attempt, item.attempt_id),
        None => format!("Attempt {}: {}", item.attempt, item.attempt_id),
    };

    let process_str = if item.process_freshness == "unknown" || item.process_alive.is_none() {
        "Process state unknown".to_string()
    } else {
        let alive = if item.process_alive == Some(true) {
            "alive"
        } else {
            "absent"
        };
        let observed = item
            .process_observed_at
            .map(format_utc_stamp)
            .unwrap_or_else(|| "unknown time".to_string());
        let stale = if item.process_freshness == "stale" {
            " (stale observation)"
        } else {
            ""
        };
        format!("Last saw process {alive} at {observed}{stale}")
    };
    let output_str = match item.last_output_at {
        None => "No output observed".to_string(),
        Some(ts) => format!("Output last seen at {}", format_utc_stamp(ts)),
    };

    let mut card = col()
        .key(format!("bg-job-{group}-{idx}-{}-{}", item.worker, item.attempt_id))
        .w_full()
        .min_w(0.0)
        .px(14.0)
        .py(12.0)
        .gap(2.0)
        .radius(t.r_row)
        .fill(t.card)
        .border(1.0, t.hair)
        .child(text(title).font(k.ty.small_medium).color(title_color).flow())
        .child(text(job_line).font(k.ty.small).color(t.text).flow())
        .child(text(attempt_line).font(k.ty.mono).color(t.body).flow())
        .child(
            text(format!("{process_str} · {output_str}"))
                .font(k.ty.small)
                .color(t.muted)
                .flow(),
        );

    if let Some(ended) = item.ended_at {
        card = card.child(
            text(format!("End recorded at {}", format_utc_stamp(ended)))
                .font(k.ty.small)
                .color(t.muted)
                .flow(),
        );
    }

    card
}

fn render_bg_task_row(
    cid: ConversationId,
    idx: usize,
    task: &BackgroundTaskItem,
    selected: bool,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let tid = task.task_id;
    let is_running = is_live_task(task) || (task.ended_at.is_none() && task.code.is_none());

    let (st_label, st_fg, st_bg) = if task.queued {
        ("queued", t.warn, t.warn_soft)
    } else if task.status.eq_ignore_ascii_case("running") {
        ("running", t.link, t.card_raised)
    } else if task.status.eq_ignore_ascii_case("starting") {
        ("starting", t.link, t.card_raised)
    } else if task.code == Some(0) || task.outcome.eq_ignore_ascii_case("ok") {
        ("done", t.ok, t.ok_soft)
    } else if task.code.is_some_and(|c| c != 0)
        || task.status.eq_ignore_ascii_case("failed")
        || task.status.eq_ignore_ascii_case("stopped")
    {
        (task.status.as_str(), t.err, t.err_soft)
    } else if !task.status.is_empty() {
        (task.status.as_str(), t.muted, t.card_raised)
    } else {
        ("idle", t.muted, t.card_raised)
    };

    let attempt_id = (!task.id.is_empty()).then(|| task.id.clone());
    let output_btn = tx_icon_button(
        format!("bg-out-{idx}-{tid}"),
        &icons::TERMINAL,
        13.0,
        "Output",
        k,
        t,
        move |st, tx| {
            st.select_background_task(cid, tid, attempt_id.clone(), tx);
        },
    );

    let mut actions = row().gap(6.0).items_center();
    if task.source.as_deref() == Some("antigravity") && !task.id.is_empty() {
        let agy_run_id = task.id.clone();
        let agy_btn = primary_icon_btn(
            format!("bg-agy-{idx}-{tid}"),
            &icons::SPARKLE,
            12.5,
            "AGY TUI",
            k,
            t,
            move |st| {
                st.app.active_modal = None;
                st.agy_run_viewer = Some(Box::new(AgyRunViewerState {
                    conv_id: cid,
                    run_id: agy_run_id.clone(),
                    steps: None,
                    raw_mode: false,
                    raw_output: None,
                    steer_draft: String::new(),
                }));
                st.open_overlay(Overlay::AgyRunView);
                st.send_command(BackendCommand::LoadAgySteps {
                    conv_id: cid,
                    run_id: agy_run_id.clone(),
                    since: 0,
                    r#gen: String::new(),
                    tail: 200,
                });
            },
        );
        actions = actions.child(agy_btn);
    }
    actions = actions.child(output_btn);
    if is_running {
        let stop_btn = danger_compact_icon_btn(
            format!("bg-stop-{idx}-{tid}"),
            &icons::STOP,
            12.5,
            "Stop",
            k,
            t,
            move |st| {
                st.dispatch(AppAction::StopBackground {
                    id: cid,
                    task_id: tid,
                });
            },
        );
        actions = actions.child(stop_btn);
    }

    let status_pill = if st_label == "done" {
        badge_pill_icon(&icons::CHECK, 12.0, st_label, st_fg, st_bg, k, t)
    } else {
        badge_pill(st_label, st_fg, st_bg, k, t)
    };

    let mut badges = row().gap(6.0).items_center().child(status_pill);

    if let Some(code) = task.code {
        let (fg, bg) = if code == 0 {
            (t.ok, t.ok_soft)
        } else {
            (t.err, t.err_soft)
        };
        badges = badges.child(badge_pill(&format!("exit {code}"), fg, bg, k, t));
    }

    row()
        .key(format!("bg-row-{idx}-{}", task.id))
        .w_full()
        .px(14.0)
        .py(12.0)
        .gap(8.0)
        .items_center()
        .radius(t.r_row)
        .fill(if selected { t.brand_soft } else { t.card })
        .border(
            1.0,
            if selected {
                t.brand.alpha(0.45)
            } else {
                t.hair
            },
        )
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(3.0)
                .child(
                    text(if task.command.is_empty() {
                        format!("Task #{tid}")
                    } else {
                        task.command.clone()
                    })
                    .font(k.ty.mono)
                    .color(t.text)
                    .truncate(),
                )
                .child(badges),
        )
        .child(actions)
}

#[cfg(test)]
mod tests {
    use pp_protocol::types::{
        BackgroundOutputResponse, BackgroundTaskItem, JobStatusRow, JobSupervision,
    };
    use pp_state::ActiveModal;
    use rune::{Color, Env, Key, KeyEvent, Mods, PaintCommand, Runtime, Tx};
    use tokio::sync::mpsc as tokio_mpsc;

    use super::*;
    use crate::text_flow::check::assert_no_horizontal_overflow;
    use crate::theme_kit::build_kit_cached_for_state;
    use crate::worker::{BackendCommand, BackendEvent};

    fn make_bg_state() -> (DesktopState, tokio_mpsc::UnboundedReceiver<BackendCommand>) {
        let (cmd_tx, cmd_rx) = tokio_mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(cmd_tx), None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        let cid = st.app.active_session.expect("demo active session");
        let room = st.app.rooms.get_mut(&cid).expect("demo room");
        room.background = vec![
            BackgroundTaskItem {
                id: "000202".into(),
                task_id: 1,
                command: "cargo test --workspace".into(),
                status: "running".into(),
                started_at: 1_700_000_000_000,
                ..Default::default()
            },
            BackgroundTaskItem {
                id: "000201".into(),
                task_id: 2,
                command: "npm run build".into(),
                status: "exited".into(),
                code: Some(0),
                outcome: "exited 0".into(),
                started_at: 1_699_999_000_000,
                ended_at: Some(1_699_999_050_000),
                ..Default::default()
            },
        ];
        room.selected_bg_task = Some(1);
        room.selected_bg_output = Some(
            (0..60)
                .map(|i| format!("log line {i:02}: building workspace target\n"))
                .collect(),
        );
        st.background_ui.conv_id = Some(cid);
        st.background_ui.tail_task_id = Some(1);
        st.background_ui.tail_attempt_id = Some("000202".into());
        st.background_ui.tail_from = Some(2400);
        st.app.active_modal = Some(ActiveModal::Background);
        (st, cmd_rx)
    }

    fn run(st: DesktopState, viewport: (f32, f32)) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(st, crate::ui::render_root, viewport, Env::new(true, 1.0));
        rt.frame(0.0);
        rt.frame(0.016);
        rt
    }

    fn tree_has_key(rt: &Runtime<DesktopState>, key: &str) -> bool {
        rt.presented(key).is_some()
    }

    fn find_el(rt: &Runtime<DesktopState>, key: &str) -> rune::ElementInfo {
        rt.elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("expected element with key `{key}`"))
    }

    fn tree_contains_text(rt: &Runtime<DesktopState>, needle: &str) -> bool {
        rt.elements()
            .into_iter()
            .filter(|e| !e.exiting)
            .filter_map(|e| e.text)
            .any(|t| t.contains(needle))
    }

    fn click_key(rt: &mut Runtime<DesktopState>, key: &str) {
        rt.click(key);
        rt.frame(0.1);
        rt.frame(0.12);
    }

    /// Clicks a presented element directly via pointer events without calling `settle_all()`
    /// (which re-pins scrolled-up `stick_bottom` viewports to the bottom).
    fn click_presented_key(rt: &mut Runtime<DesktopState>, key: &str, t: f64) {
        let rect = rt
            .presented(key)
            .unwrap_or_else(|| panic!("expected presented key `{key}`"))
            .0;
        let cx = rect[0] + rect[2] * 0.5;
        let cy = rect[1] + rect[3] * 0.5;
        rt.pointer_move(cx, cy);
        rt.pointer_down(cx, cy);
        rt.pointer_up(cx, cy);
        rt.frame(t);
    }

    fn color_close(a: Color, b: Color) -> bool {
        (a.r - b.r).abs() < 1e-3
            && (a.g - b.g).abs() < 1e-3
            && (a.b - b.b).abs() < 1e-3
            && (a.a - b.a).abs() < 1e-3
    }

    fn has_kit_focus_ring(
        rt: &mut Runtime<DesktopState>,
        clock: f64,
        ring_color: Color,
    ) -> bool {
        let snap = rt.frame_snapshot(clock);
        snap.snapshot.commands.iter().any(|cmd| {
            matches!(
                cmd,
                PaintCommand::Outline {
                    width,
                    offset,
                    color,
                    ..
                } if (*width - 2.0).abs() < 0.05
                    && (*offset - 2.0).abs() < 0.05
                    && color_close(*color, ring_color)
            )
        })
    }

    #[test]
    fn b228b_p197_scrolled_up_disables_follow_and_shows_jump_to_end_button() {
        let (st, _rx) = make_bg_state();
        let cid = st.app.active_session.unwrap();
        let mut rt = run(st, (1280.0, 820.0));

        let (_, max_y_before) = rt
            .scroll_max_f64("bg-output-scroll")
            .expect("bg-output-scroll must be scrollable");
        assert!(max_y_before > 100.0, "expected tall output (max_y={max_y_before})");

        // Starts pinned to the end: Jump to the end button must be hidden.
        assert!(
            rt.state.background_ui.follow_output,
            "output must auto-follow initially"
        );
        assert!(
            !tree_has_key(&rt, "bg-jump-to-end"),
            "Jump to the end must be hidden while at the bottom"
        );

        // Scroll up to the top of the output box.
        rt.update(|_, tx| {
            tx.release_stick_bottom("bg-output-scroll");
            tx.scroll_to_instant("bg-output-scroll", 0.0, 0.0);
        });
        for step in 1..=4 {
            rt.frame(0.05 * step as f64);
        }

        assert!(
            !rt.state.background_ui.follow_output,
            "scrolling up must disable follow"
        );
        assert!(
            tree_has_key(&rt, "bg-jump-to-end"),
            "Jump to the end button must appear when scrolled up"
        );
        assert!(
            tree_contains_text(&rt, "Jump to the end"),
            "button label must read 'Jump to the end'"
        );

        let y_scrolled_up = rt.scroll_offset_f64("bg-output-scroll").unwrap().1;
        assert!(y_scrolled_up < 5.0, "expected scrolled near top, got {y_scrolled_up}");

        // Append more output while scrolled up -> must NOT pull viewport down to the end.
        let extra: String = (60..80)
            .map(|i| format!("log line {i:02}: appended live output\n"))
            .collect();
        rt.update(|st, _| {
            st.apply_backend_event(BackendEvent::BackgroundOutputPolled {
                conv_id: cid,
                task_id: 1,
                attempt_id: "000202".into(),
                requested_from: Some(2400),
                output: BackgroundOutputResponse {
                    text: extra.clone(),
                    from: 2400,
                    to: 2400 + extra.len() as u64,
                    skipped: 0,
                    item: None,
                },
            });
        });
        for step in 1..=4 {
            rt.frame(0.3 + 0.05 * step as f64);
        }

        let y_after_append = rt.scroll_offset_f64("bg-output-scroll").unwrap().1;
        let (_, max_y_after) = rt.scroll_max_f64("bg-output-scroll").unwrap();
        assert!(
            max_y_after > max_y_before + 50.0,
            "output must grow after append ({max_y_before} -> {max_y_after})"
        );
        assert!(
            y_after_append < 5.0,
            "appending output while scrolled up must not auto-follow (y={y_after_append}, max_y={max_y_after})"
        );
        assert!(
            tree_has_key(&rt, "bg-jump-to-end"),
            "Jump to the end must stay visible while scrolled up"
        );

        // Press Jump to the end -> scrolls back to bottom and hides the button.
        click_presented_key(&mut rt, "bg-jump-to-end", 0.55);
        for step in 1..=30 {
            rt.frame(0.6 + 0.03 * step as f64);
        }

        let y_jumped = rt.scroll_offset_f64("bg-output-scroll").unwrap().1;
        assert!(
            max_y_after - y_jumped < AT_END_PX as f64,
            "Jump to the end must return to the bottom (y={y_jumped}, max_y={max_y_after})"
        );
        assert!(
            rt.state.background_ui.follow_output,
            "Jump to the end must re-enable follow"
        );
        assert!(
            !tree_has_key(&rt, "bg-jump-to-end"),
            "Jump to the end must hide once back at the bottom"
        );
        assert_no_horizontal_overflow(&rt, "bg-modal-card", "b228b_jump_to_end");
    }

    #[test]
    fn b228b_p197_skipped_bytes_note_shown_when_nonzero_and_hidden_when_zero() {
        let (st, _rx) = make_bg_state();
        let cid = st.app.active_session.unwrap();
        let mut rt = run(st, (1280.0, 820.0));

        assert!(
            !tree_has_key(&rt, "bg-output-skipped"),
            "skipped note must be hidden when skipped == 0"
        );

        rt.update(|st, _| {
            st.apply_backend_event(BackendEvent::BackgroundOutputPolled {
                conv_id: cid,
                task_id: 1,
                attempt_id: "000202".into(),
                requested_from: Some(2400),
                output: BackgroundOutputResponse {
                    text: "more output\n".into(),
                    from: 2400,
                    to: 2412,
                    skipped: 4096,
                    item: None,
                },
            });
        });
        rt.frame(0.2);

        assert!(
            tree_has_key(&rt, "bg-output-skipped"),
            "skipped note must render when skipped > 0"
        );
        assert!(
            tree_contains_text(&rt, "4096 bytes skipped"),
            "skipped note must report '4096 bytes skipped'"
        );
        assert_no_horizontal_overflow(&rt, "bg-modal-card", "b228b_skipped_note");
    }

    #[test]
    fn idle_background_list_sleeps_until_the_session_reports_work() {
        let (mut st, mut rx) = make_bg_state();
        let cid = st.app.active_session.unwrap();
        let room = st.app.rooms.get_mut(&cid).unwrap();
        room.live = Default::default(); // The demo turn has its own one-second timer.
        room.background.remove(0);
        room.selected_bg_task = Some(2);
        st.app.sessions.iter_mut().find(|s| s.id == cid).unwrap().background = None;
        let mut rt = Runtime::new(st, |_, _| rune::el(), (240.0, 160.0), Env::new(true, 1.0));
        rt.frame(0.0);
        rt.update(|st, tx| {
            crate::poll(st, 1.0, tx);
        });
        rt.frame(0.0);
        assert!(rx.try_recv().is_err());
        assert_eq!(rt.next_wake(), None);

        rt.update(|st, tx| {
            st.app.sessions.iter_mut().find(|s| s.id == cid).unwrap().background = Some(1);
            crate::poll(st, 2.0, tx);
        });
        rt.frame(0.0);
        assert!(rt.next_wake().is_some());
        rt.update(|st, tx| {
            crate::poll(st, 5.0, tx);
        });
        assert!(matches!(rx.try_recv(), Ok(BackendCommand::App(AppAction::LoadBackground(id))) if id == cid));
        rt.update(|st, tx| {
            st.app
                .sessions
                .iter_mut()
                .find(|s| s.id == cid)
                .unwrap()
                .background = None;
            crate::poll(st, 5.1, tx);
        });
        rt.frame(0.0);
        assert_eq!(
            rt.next_wake(),
            None,
            "the pending list timer must be cancelled"
        );
        assert!(rx.try_recv().is_err());

        rt.update(|st, tx| {
            st.app
                .sessions
                .iter_mut()
                .find(|s| s.id == cid)
                .unwrap()
                .background = Some(1);
            crate::poll(st, 6.0, tx);
        });
        rt.frame(0.0);
        assert!(rt.next_wake().is_some());
        rt.update(|st, tx| {
            st.app.active_modal = None;
            crate::poll(st, 6.1, tx);
        });
        rt.frame(0.0);
        assert_eq!(
            rt.next_wake(),
            None,
            "closing the sheet cancels live polling"
        );
    }

    #[test]
    fn queued_task_skips_output_and_idle_supervision_stops_waking() {
        let (mut st, mut rx) = make_bg_state();
        let cid = st.app.active_session.unwrap();
        let room = st.app.rooms.get_mut(&cid).unwrap();
        room.live = Default::default();
        room.background[0].queued = true;
        room.selected_bg_output = None;
        st.background_ui.tail_from = None;
        let item = st.app.sessions.iter_mut().find(|s| s.id == cid).unwrap();
        item.background = None;
        item.background_queued = None;
        st.background_ui.jobs_open = true;
        st.background_ui.jobs_conv_id = Some(cid);
        st.background_ui.jobs_page = Some(JobSupervision::default());
        st.background_ui.last_jobs_poll_secs = Some(1.0);
        let mut rt = Runtime::new(st, |_, _| rune::el(), (240.0, 160.0), Env::new(true, 1.0));
        rt.frame(0.0);
        rt.update(|st, tx| {
            crate::poll(st, 1.0, tx);
        });
        rt.frame(0.0);
        assert!(
            rt.next_wake().is_some(),
            "watch for the queued task to start"
        );
        assert!(
            rx.try_recv().is_err(),
            "queued tasks have no output to tail"
        );
        rt.update(|st, tx| {
            st.app.rooms.get_mut(&cid).unwrap().background[0].queued = false;
            crate::poll(st, 2.0, tx);
        });
        assert!(matches!(
            rx.try_recv(),
            Ok(BackendCommand::PollBackgroundOutput { task_id: 1, .. })
        ));
        rt.update(|st, tx| {
            st.app.rooms.get_mut(&cid).unwrap().background.clear();
            crate::poll(st, 2.1, tx);
        });
        rt.frame(0.0);
        assert_eq!(rt.next_wake(), None);
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn b228b_p197_frame_clock_polls_every_second_and_stops_when_ended_or_closed() {
        let (mut st, mut rx) = make_bg_state();
        let cid = st.app.active_session.unwrap();
        st.background_ui.tail_from = Some(100);
        st.background_ui.last_output_poll_secs = Some(1.0);
        st.background_ui.last_list_poll_secs = Some(1.0);

        let mut tx = Tx::default();

        // At t=1.5s (< 1.0s elapsed): no poll yet.
        st.tick_background_poll(1.5, &mut tx);
        assert!(rx.try_recv().is_err(), "must not poll before 1.0 s");

        // At t=2.0s (1.0s elapsed): sends PollBackgroundOutput with from=Some(100).
        st.tick_background_poll(2.0, &mut tx);
        let cmd = rx.try_recv().expect("expected 1s live-tail poll");
        assert!(matches!(
            cmd,
            BackendCommand::PollBackgroundOutput {
                conv_id,
                task_id: 1,
                from: Some(100),
                ..
            } if conv_id == cid
        ));

        // At t=3.0s while still in-flight: must NOT send overlapping output poll.
        st.tick_background_poll(3.0, &mut tx);
        while let Ok(c) = rx.try_recv() {
            assert!(
                !matches!(c, BackendCommand::PollBackgroundOutput { .. }),
                "must not overlap output poll while previous poll is in flight"
            );
        }

        // Response arrives with running item and to=145.
        st.apply_backend_event(BackendEvent::BackgroundOutputPolled {
            conv_id: cid,
            task_id: 1,
            attempt_id: "000202".into(),
            requested_from: Some(100),
            output: BackgroundOutputResponse {
                text: "next\n".into(),
                from: 100,
                to: 145,
                skipped: 0,
                item: Some(BackgroundTaskItem {
                    id: "000202".into(),
                    status: "running".into(),
                    ..Default::default()
                }),
            },
        });

        // At t=3.5s: now >= 1s since last poll at 2.0s, sends next poll with from=Some(145).
        st.tick_background_poll(3.5, &mut tx);
        let mut saw_145 = false;
        while let Ok(c) = rx.try_recv() {
            if matches!(
                c,
                BackendCommand::PollBackgroundOutput {
                    from: Some(145),
                    ..
                }
            ) {
                saw_145 = true;
            }
        }
        assert!(saw_145, "next poll must advance from=145");

        // Response arrives with exited item -> stops live tailing.
        st.apply_backend_event(BackendEvent::BackgroundOutputPolled {
            conv_id: cid,
            task_id: 1,
            attempt_id: "000202".into(),
            requested_from: Some(145),
            output: BackgroundOutputResponse {
                text: "finished\n".into(),
                from: 145,
                to: 154,
                skipped: 0,
                item: Some(BackgroundTaskItem {
                    id: "000202".into(),
                    status: "exited".into(),
                    code: Some(0),
                    ..Default::default()
                }),
            },
        });
        st.tick_background_poll(5.0, &mut tx);
        while let Ok(c) = rx.try_recv() {
            assert!(
                !matches!(c, BackendCommand::PollBackgroundOutput { .. }),
                "ended task must not keep polling output"
            );
        }

        // Closing the modal stops all polling.
        st.app.active_modal = None;
        st.tick_background_poll(10.0, &mut tx);
        assert!(rx.try_recv().is_err(), "closed modal must not poll");
    }

    #[test]
    fn b228b_p198_jobs_list_shows_two_pages_and_handles_paging_buttons() {
        let (st, mut rx) = make_bg_state();
        let cid = st.app.active_session.unwrap();
        let mut rt = run(st, (1280.0, 820.0));

        // Collapsed by default.
        assert!(tree_has_key(&rt, "bg-jobs-toggle"));
        assert!(!tree_has_key(&rt, "bg-jobs-scroll"));

        // Expand Job status and recent outcomes.
        click_key(&mut rt, "bg-jobs-toggle");
        let cmd1 = rx.try_recv().expect("toggling open must load page 1");
        assert!(matches!(
            cmd1,
            BackendCommand::LoadBackgroundJobs {
                conv_id,
                after: None
            } if conv_id == cid
        ));

        // Deliver page 1 (1 failure, 1 current, truncated, next="cursor-p2").
        rt.update(|st, _| {
            st.apply_backend_event(BackendEvent::BackgroundJobsLoaded {
                conv_id: cid,
                after: None,
                page: JobSupervision {
                    failures: vec![JobStatusRow {
                        worker: "self".into(),
                        job_id: "job-build-1".into(),
                        attempt_id: "att-001".into(),
                        attempt: 1,
                        started_at: 1_700_000_000_000,
                        ended_at: Some(1_700_000_060_000),
                        status: "exited".into(),
                        outcome: Some("timeout".into()),
                        code: Some(124),
                        process_freshness: "unknown".into(),
                        ..Default::default()
                    }],
                    current: vec![JobStatusRow {
                        worker: "worker-alpha".into(),
                        job_id: "job-test-1".into(),
                        attempt_id: "att-002".into(),
                        attempt: 2,
                        resumed_from: Some("att-001".into()),
                        started_at: 1_700_000_100_000,
                        status: "running".into(),
                        process_observed_at: Some(1_700_000_120_000),
                        process_freshness: "fresh".into(),
                        process_alive: Some(true),
                        last_output_at: Some(1_700_000_115_000),
                        ..Default::default()
                    }],
                    truncated: true,
                    next: Some("cursor-p2".into()),
                },
            });
        });
        rt.frame(0.25);

        assert!(tree_contains_text(&rt, "Timed out · exit 124"));
        assert!(tree_contains_text(&rt, "This session · Job job-build-1"));
        assert!(tree_contains_text(&rt, "worker-alpha · Job job-test-1"));
        assert!(tree_contains_text(&rt, "resumed from att-001"));
        assert!(tree_contains_text(&rt, "Showing a limited set of recent records."));
        assert!(tree_has_key(&rt, "bg-jobs-next"));
        assert!(!tree_has_key(&rt, "bg-jobs-first"));
        assert_no_horizontal_overflow(&rt, "bg-modal-card", "b228b_jobs_page1");

        // Click "More workers" -> requests page 2 with after="cursor-p2".
        rt.update(|_, tx| tx.scroll_to_bottom_instant("bg-jobs-scroll"));
        rt.frame(0.3);
        click_key(&mut rt, "bg-jobs-next");
        let cmd2 = rx.try_recv().expect("clicking More workers must load page 2");
        assert!(matches!(
            cmd2,
            BackendCommand::LoadBackgroundJobs {
                conv_id,
                after: Some(ref cursor),
            } if conv_id == cid && cursor == "cursor-p2"
        ));

        // Deliver page 2.
        rt.update(|st, _| {
            st.apply_backend_event(BackendEvent::BackgroundJobsLoaded {
                conv_id: cid,
                after: Some("cursor-p2".into()),
                page: JobSupervision {
                    failures: vec![],
                    current: vec![JobStatusRow {
                        worker: "worker-beta".into(),
                        job_id: "job-bench-2".into(),
                        attempt_id: "att-009".into(),
                        attempt: 1,
                        started_at: 1_700_000_200_000,
                        status: "starting".into(),
                        process_freshness: "stale".into(),
                        process_alive: Some(false),
                        process_observed_at: Some(1_700_000_205_000),
                        ..Default::default()
                    }],
                    truncated: false,
                    next: None,
                },
            });
        });
        rt.frame(0.4);

        assert!(tree_contains_text(&rt, "None recorded on this page."));
        assert!(tree_contains_text(&rt, "Starting"));
        assert!(tree_contains_text(&rt, "worker-beta · Job job-bench-2"));
        assert!(tree_contains_text(&rt, "(stale observation)"));
        assert!(!tree_has_key(&rt, "bg-jobs-next"));
        assert!(tree_has_key(&rt, "bg-jobs-first"));
        assert_no_horizontal_overflow(&rt, "bg-modal-card", "b228b_jobs_page2");

        // Click "First page" -> requests page 1 again (after: None).
        rt.update(|_, tx| tx.scroll_to_bottom_instant("bg-jobs-scroll"));
        rt.frame(0.45);
        click_key(&mut rt, "bg-jobs-first");
        let cmd3 = rx.try_recv().expect("clicking First page must load page 1");
        assert!(matches!(
            cmd3,
            BackendCommand::LoadBackgroundJobs {
                conv_id,
                after: None
            } if conv_id == cid
        ));
    }

    #[test]
    fn b228b_controls_expose_button_role_focus_ring_and_keyboard_activation() {
        let (st, mut rx) = make_bg_state();
        let focus_ring_color = build_kit_cached_for_state(&st).c.border_focus;
        let mut rt = run(st, (1280.0, 820.0));

        // Scroll up so Jump to the end is also rendered.
        rt.update(|_, tx| {
            tx.release_stick_bottom("bg-output-scroll");
            tx.scroll_to_instant("bg-output-scroll", 0.0, 0.0);
        });
        for step in 1..=4 {
            rt.frame(0.05 * step as f64);
        }

        for (key, expected_label) in [
            ("bg-close", "Close"),
            ("bg-refresh-btn", "Refresh"),
            ("bg-jobs-toggle", "Job status and recent outcomes"),
            ("bg-jump-to-end", "Jump to the end"),
            ("bg-out-0-1", "Output"),
            ("bg-stop-0-1", "Stop"),
        ] {
            let el = find_el(&rt, key);
            assert_eq!(el.role, "button", "`{key}` must expose role=button");
            let name = el
                .accessible_name
                .clone()
                .or(el.label.clone())
                .unwrap_or_default();
            assert_eq!(
                name, expected_label,
                "`{key}` must expose accessible name `{expected_label}`"
            );
            assert!(el.focusable, "`{key}` must be focusable");
        }

        // Tabbing through controls paints the kit focus ring and reaches bg-jobs-toggle,
        // where Return activates it.
        let mut clock = 0.5;
        let mut saw_ring = false;
        let mut focused_jobs = false;
        for _ in 0..12 {
            rt.key(KeyEvent {
                key: Key::Tab,
                mods: Mods::NONE,
            });
            clock += 0.05;
            rt.frame(clock);
            if has_kit_focus_ring(&mut rt, clock, focus_ring_color) {
                saw_ring = true;
            }
            if rt.presented_focus_key() == Some("bg-jobs-toggle") {
                focused_jobs = true;
                break;
            }
        }
        assert!(
            saw_ring,
            "Tabbing through Background sheet controls must paint the kit focus ring"
        );
        assert!(
            focused_jobs,
            "Tabbing must reach bg-jobs-toggle"
        );

        rt.key(KeyEvent {
            key: Key::Enter,
            mods: Mods::NONE,
        });
        clock += 0.05;
        rt.frame(clock);
        assert!(
            rt.state.background_ui.jobs_open,
            "Return on bg-jobs-toggle must open job status"
        );
        assert!(
            matches!(rx.try_recv(), Ok(BackendCommand::LoadBackgroundJobs { .. })),
            "Return on bg-jobs-toggle must dispatch LoadBackgroundJobs"
        );

        // Space collapses it again.
        rt.key(KeyEvent {
            key: Key::Text(" ".into()),
            mods: Mods::NONE,
        });
        clock += 0.05;
        rt.frame(clock);
        assert!(
            !rt.state.background_ui.jobs_open,
            "Space on bg-jobs-toggle must collapse job status"
        );
    }

    #[test]
    fn b228b_layout_short_viewport_and_long_server_text_no_overflow() {
        for viewport in [(1440.0, 900.0), (1100.0, 520.0)] {
            let (mut st, _rx) = make_bg_state();
            let cid = st.app.active_session.unwrap();
            let room = st.app.rooms.get_mut(&cid).unwrap();
            room.background[0].command =
                "cargo test --workspace --features very_long_unbroken_command_segment_1234567890_abcdefghijklmnopqrstuvwxyz"
                    .into();
            st.background_ui.tail_skipped = 98_765;
            st.background_ui.jobs_open = true;
            st.background_ui.jobs_conv_id = Some(cid);
            st.background_ui.jobs_page = Some(JobSupervision {
                failures: vec![JobStatusRow {
                    worker: "worker-with-an-extremely-long-unbroken-identifier-0123456789".into(),
                    job_id: "job-with-an-extremely-long-unbroken-identifier-9876543210".into(),
                    attempt_id: "attempt-id-very-long-unbroken-string-abcdef0123456789".into(),
                    attempt: 3,
                    resumed_from: Some("previous-attempt-id-very-long-unbroken-string-0001".into()),
                    started_at: 1_700_000_000_000,
                    ended_at: Some(1_700_000_060_000),
                    status: "exited".into(),
                    outcome: Some("failure".into()),
                    code: Some(1),
                    process_observed_at: Some(1_700_000_055_000),
                    process_freshness: "stale".into(),
                    process_alive: Some(false),
                    last_output_at: Some(1_700_000_050_000),
                    ..Default::default()
                }],
                current: vec![],
                truncated: true,
                next: Some("next-cursor".into()),
            });

            let rt = run(st, viewport);
            assert!(
                rt.duplicate_keys().is_empty(),
                "viewport {viewport:?}: duplicate keys {:?}",
                rt.duplicate_keys()
            );
            assert_no_horizontal_overflow(
                &rt,
                "bg-modal-card",
                &format!("b228b_layout_{}x{}", viewport.0 as u32, viewport.1 as u32),
            );
            let panel = rt
                .presented("background-panel")
                .expect("background-panel presented")
                .0;
            let out = rt
                .presented("bg-output-scroll")
                .expect("bg-output-scroll presented")
                .0;
            assert!(
                out[1] + out[3] <= panel[1] + panel[3] + 1.5,
                "viewport {viewport:?}: bg-output-scroll bottom ({}) overflows panel bottom ({})",
                out[1] + out[3],
                panel[1] + panel[3]
            );
        }
    }
}
