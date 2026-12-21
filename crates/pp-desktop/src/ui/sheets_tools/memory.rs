use pp_protocol::types::{ConversationId, MemoryLesson, MemoryLimits, MemoryView};
use pp_state::AppAction;
use rune::{Color, El, Key, KeyEvent, ScrollSpec, TextEdit, Tx, col, el, row, text};
use rune_kit::{Kit, TextArea, TextInput};

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketScrollBar, PocketTokens};
use crate::ui::icons;
use crate::ui::sheets_settings::widgets::{
    badge_pill, compact_icon_btn, compact_icon_btn_disabled, danger_compact_icon_btn, modal_header,
    primary_icon_btn, secondary_icon_btn, sheet_button, sheet_toggle,
};
use crate::worker::BackendCommand;

use super::widgets::empty_modal_body;

// ---------------------------------------------------------------------------
// State for the Memory & Lessons Sheet (B2-27a: P-173, P-174, P-175, X-11)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum MemoryScopeFilter {
    #[default]
    All,
    Project,
    Everywhere,
    Session,
}

impl MemoryScopeFilter {
    fn as_scope_str(self) -> Option<&'static str> {
        match self {
            Self::All => None,
            Self::Project => Some("project"),
            Self::Everywhere => Some("everywhere"),
            Self::Session => Some("session"),
        }
    }

    fn matches(self, lesson: &MemoryLesson) -> bool {
        match self.as_scope_str() {
            None => true,
            Some(scope) => lesson.scope == scope,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub(crate) struct MemorySheetState {
    /// Active scope filter in the Memory sheet (X-11).
    pub filter: MemoryScopeFilter,
    /// Owner-only toggle for the "Pending (all sessions)" view (`?pending=all`, P-175).
    pub pending_all: bool,
    /// Lesson currently open in the inline editor: `(conv_id, lesson_id)` (P-173).
    pub editing: Option<(ConversationId, String)>,
    /// Inline editor text buffer (P-173).
    pub edit_buf: TextEdit,
    /// True while `BackendCommand::EditMemory` is in flight (P-173).
    pub edit_saving: bool,
    /// User-facing inline error if saving an edit failed (P-173).
    pub edit_error: Option<String>,
    /// Lesson currently armed for two-tap Remove confirmation: `(conv_id, lesson_id)` (P-174).
    pub confirm_remove: Option<(ConversationId, String)>,
    /// Last `app.memory_rev` for which an automatic reload was handled (X-165).
    pub reloaded_rev: u64,
}

impl MemorySheetState {
    pub(crate) fn is_editing(&self, conv_id: ConversationId, lesson_id: &str) -> bool {
        self.editing
            .as_ref()
            .is_some_and(|(cid, lid)| *cid == conv_id && lid == lesson_id)
    }

    pub(crate) fn start_edit(&mut self, conv_id: ConversationId, lesson_id: &str, text: &str) {
        self.confirm_remove = None;
        self.editing = Some((conv_id, lesson_id.to_string()));
        self.edit_buf.clear();
        self.edit_buf.insert(text);
        self.edit_saving = false;
        self.edit_error = None;
    }

    pub(crate) fn cancel_edit(&mut self) {
        self.editing = None;
        self.edit_saving = false;
        self.edit_error = None;
    }

    pub(crate) fn is_remove_armed(&self, conv_id: ConversationId, lesson_id: &str) -> bool {
        self.confirm_remove
            .as_ref()
            .is_some_and(|(cid, lid)| *cid == conv_id && lid == lesson_id)
    }

    pub(crate) fn arm_remove(&mut self, conv_id: ConversationId, lesson_id: &str) {
        if self.is_editing(conv_id, lesson_id) {
            self.cancel_edit();
        }
        self.confirm_remove = Some((conv_id, lesson_id.to_string()));
    }

    pub(crate) fn clear_remove_confirm(&mut self) {
        self.confirm_remove = None;
    }
}

fn room_has_memory_lesson_card(room: &pp_state::RoomState) -> bool {
    room.entries.values().any(|entry| {
        matches!(
            entry,
            pp_protocol::types::ClientEntry::ToolResult {
                name,
                details: Some(d),
                ..
            } if name.eq_ignore_ascii_case("memory")
                && d.get("lesson")
                    .and_then(serde_json::Value::as_str)
                    .is_some_and(|id| !id.trim().is_empty())
        )
    })
}

/// Reloads memory data once per `app.memory_rev` bump when the Memory sheet is open
/// or when the active room displays a memory lesson card (X-165).
pub(crate) fn on_memory_changed(st: &mut DesktopState) {
    let rev = st.app.memory_rev;
    if rev == st.memory_ui.reloaded_rev {
        return;
    }
    st.memory_ui.reloaded_rev = rev;
    if st.app.demo_mode {
        return;
    }
    let Some(room) = st.app.active_room() else {
        return;
    };
    let cid = room.header.id;
    let has_card = room_has_memory_lesson_card(room);
    let sheet_open = st.app.active_modal == Some(pp_state::ActiveModal::Memory);
    if sheet_open {
        let pending_cid = pending_all_target(st, cid);
        let active_mem = room.memory.as_ref();
        let pending_mem = st
            .app
            .rooms
            .get(&pending_cid)
            .and_then(|r| r.memory.as_ref());
        let owner = is_owner(st, active_mem, pending_mem);
        let show_pending_all = owner && st.memory_ui.pending_all;
        let load_cid = if show_pending_all { pending_cid } else { cid };
        st.dispatch(AppAction::LoadMemory {
            id: load_cid,
            pending_all: show_pending_all,
        });
        if has_card && (show_pending_all || load_cid != cid) {
            st.dispatch(AppAction::LoadMemory {
                id: cid,
                pending_all: false,
            });
        }
    } else if has_card {
        st.dispatch(AppAction::LoadMemory {
            id: cid,
            pending_all: false,
        });
    }
}

fn now_epoch_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Civil date `(year, month, day)` from UTC epoch days (Howard Hinnant's algorithm).
fn civil_from_days(days_since_epoch: i64) -> (i64, u32, u32) {
    let z = days_since_epoch + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    (year, m as u32, d as u32)
}

fn format_lesson_time(ts_ms: u64, now_ms: u64) -> String {
    let secs = now_ms.saturating_sub(ts_ms) / 1000;
    if now_ms >= ts_ms && secs < 45 {
        "now".to_string()
    } else if now_ms >= ts_ms && secs < 3_600 {
        format!("{}m ago", (secs + 30) / 60)
    } else if now_ms >= ts_ms && secs < 86_400 {
        format!("{}h ago", (secs + 1_800) / 3_600)
    } else if now_ms >= ts_ms && secs < 86_400 * 30 {
        format!("{}d ago", (secs + 43_200) / 86_400)
    } else {
        let days = (ts_ms / 86_400_000) as i64;
        let (year, month, day) = civil_from_days(days);
        format!("{year:04}-{month:02}-{day:02}")
    }
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn is_owner(
    s: &DesktopState,
    active_mem: Option<&MemoryView>,
    shown_mem: Option<&MemoryView>,
) -> bool {
    if !s.app.user.role.trim().is_empty() {
        s.app.user.role.eq_ignore_ascii_case("owner")
    } else {
        shown_mem.or(active_mem).is_some_and(|m| m.owner)
    }
}

/// Resolves the conversation id to query for `GET /api/c/:id/memory?pending=all`.
///
/// The server requires the owner's private PiP conversation id for `pending=all`; when no PiP
/// session is known (for example in unit tests or before PiP is reported), falls back to the
/// active session id.
pub(crate) fn pending_all_target(
    s: &DesktopState,
    active_cid: ConversationId,
) -> ConversationId {
    if let Some(pip_id) = s.app.pip_status.as_ref().map(|p| p.id) {
        return pip_id;
    }
    if s.app
        .rooms
        .get(&active_cid)
        .and_then(|r| r.header.pip)
        == Some(true)
    {
        return active_cid;
    }
    if let Some(pip_id) = s
        .app
        .rooms
        .values()
        .find(|r| r.header.pip == Some(true))
        .map(|r| r.header.id)
    {
        return pip_id;
    }
    active_cid
}

fn kept_in_scope(lessons: &[MemoryLesson], scope: &str) -> usize {
    lessons
        .iter()
        .filter(|l| l.scope == scope && !l.pending)
        .count()
}

fn pending_in_scope(lessons: &[MemoryLesson], scope: &str) -> usize {
    lessons
        .iter()
        .filter(|l| l.scope == scope && (l.pending || l.proposal.is_some()))
        .count()
}

fn limit_for_scope(limits: Option<&MemoryLimits>, scope: &str) -> Option<u32> {
    let limits = limits?;
    match scope {
        "project" => limits.project,
        "everywhere" => limits.everywhere,
        "session" => limits.session,
        _ => None,
    }
}

fn scope_display_name(scope: &str, has_project: bool) -> &'static str {
    match scope {
        "project" => "This project",
        "everywhere" => "Everywhere",
        "session" => {
            if has_project {
                "This session"
            } else {
                "PiP only"
            }
        }
        _ => "This project",
    }
}

#[allow(clippy::too_many_arguments)]
fn filter_chip(
    key: impl Into<String>,
    label: &str,
    count_badge: &str,
    pending_badge: Option<String>,
    a11y_label: String,
    active: bool,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let mut body = row()
        .key(key.into())
        .min_w(24.0)
        .min_h(36.0)
        .px(9.0)
        .py(4.0)
        .gap(5.0)
        .items_center()
        .justify_center()
        .radius(t.r_pill)
        .fill(if active { t.brand_soft } else { t.well })
        .border(
            1.0,
            if active {
                t.brand.alpha(0.5)
            } else {
                t.hair
            },
        )
        .hover_fill(if active { t.brand_soft } else { k.c.hover })
        .child(
            text(label)
                .font(k.ty.small_medium)
                .color(if active { t.brand } else { t.body }),
        )
        .child(
            text(count_badge)
                .font(k.ty.small)
                .color(if active { t.brand } else { t.muted })
                .a11y_hidden(),
        );

    if let Some(pend) = pending_badge {
        body = body.child(
            text(pend)
                .font(k.ty.small_medium)
                .color(t.warn)
                .a11y_hidden(),
        );
    }

    sheet_toggle(body, a11y_label, None, active, k, on_press)
}

#[allow(clippy::too_many_arguments)]
fn primary_sheet_btn(
    key: impl Into<String>,
    icon: &'static rune::Icon,
    icon_size: f32,
    label: &str,
    disabled: bool,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let body = row()
        .key(key.into())
        .min_w(24.0)
        .min_h(40.0)
        .px(11.0)
        .py(5.0)
        .gap(5.0)
        .items_center()
        .justify_center()
        .radius(t.r_control)
        .fill(t.brand_fill)
        .child(icons::svg(icon, icon_size, t.brand_fill_ink).a11y_hidden())
        .child(text(label).font(k.ty.small_medium).color(t.brand_fill_ink));
    sheet_button(body, label, disabled, k, on_press)
}

fn confirm_danger_btn(
    key: impl Into<String>,
    label: &str,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let body = row()
        .key(key.into())
        .min_w(24.0)
        .min_h(38.0)
        .px(9.0)
        .py(4.0)
        .gap(5.0)
        .items_center()
        .justify_center()
        .radius(t.r_control)
        .fill(t.err)
        .border(1.0, t.err)
        .hover_fill(t.err.alpha(0.88))
        .child(icons::svg(&icons::TRASH, 12.0, Color::WHITE).a11y_hidden())
        .child(text(label).font(k.ty.small_medium).color(Color::WHITE));
    sheet_button(body, label, false, k, on_press)
}

// ---------------------------------------------------------------------------
// 1. Memory & Lessons Modal
// ---------------------------------------------------------------------------

pub fn render_memory_modal(s: &DesktopState, k: &Kit) -> El {
    let t = k.ext::<PocketTokens>();
    let Some(room) = s.app.active_room() else {
        return col()
            .key("memory-modal-empty")
            .w_full()
            .child(modal_header(
                "memory",
                &icons::BOOK,
                "Memory & Lessons",
                None,
                None,
                k,
                &t,
            ))
            .child(empty_modal_body(
                "No active session",
                "Open a session to view, add, or approve memory lessons.",
                k,
                &t,
            ));
    };

    let cid = room.header.id;
    let is_pip_room = room.header.pip == Some(true);
    let pending_cid = pending_all_target(s, cid);
    let active_mem = room.memory.as_ref();
    let pending_mem = s.app.rooms.get(&pending_cid).and_then(|r| r.memory.as_ref());

    let owner = is_owner(s, active_mem, pending_mem);
    let viewer = s.app.user.role.eq_ignore_ascii_case("viewer");
    let show_pending_all = owner && s.memory_ui.pending_all;

    let load_cid = if show_pending_all { pending_cid } else { cid };
    let mem = if show_pending_all {
        pending_mem
    } else {
        active_mem
    };

    let title = if show_pending_all {
        "Pending memories"
    } else {
        "Memory & Lessons"
    };

    let subtitle = if show_pending_all {
        match mem.filter(|m| m.pending_all == Some(true)) {
            Some(view) => format!("All sessions · {} waiting", view.lessons.len()),
            None => "All sessions".to_string(),
        }
    } else {
        let count = mem
            .filter(|m| m.pending_all != Some(true))
            .map_or(0, |m| m.lessons.len());
        let proj = mem
            .and_then(|m| m.project.as_ref())
            .map(|p| p.name.as_str())
            .filter(|n| !n.trim().is_empty());
        if let Some(proj_name) = proj {
            format!("{} · {} lessons", proj_name, count)
        } else {
            format!("{} · {} lessons", room.display_title(), count)
        }
    };

    let refresh_btn = compact_icon_btn(
        "mem-refresh-btn",
        &icons::RELOAD,
        12.5,
        "Refresh",
        k,
        &t,
        move |st| {
            st.dispatch(AppAction::LoadMemory {
                id: load_cid,
                pending_all: show_pending_all,
            });
        },
    )
    .min_w(24.0)
    .min_h(24.0)
    .justify_center();

    let header = modal_header(
        "memory",
        &icons::BOOK,
        title,
        Some(&subtitle),
        Some(refresh_btn),
        k,
        &t,
    );

    // Derive scopes & limits for the normal (non-pending-all) view
    let normal_mem = if show_pending_all {
        None
    } else {
        mem.filter(|m| m.pending_all != Some(true))
    };
    let limits = normal_mem.and_then(|m| m.limits.as_ref());
    let lessons_slice: &[MemoryLesson] = normal_mem.map_or(&[], |m| m.lessons.as_slice());

    let has_project = !is_pip_room
        || normal_mem.is_some_and(|m| {
            m.project.is_some() || m.lessons.iter().any(|l| l.scope == "project")
        });
    let has_session_scope = normal_mem.is_none_or(|m| {
        m.limits.as_ref().is_none_or(|l| l.session.is_some())
            || m.lessons.iter().any(|l| l.scope == "session")
    });

    // Effective scope filter (clamp if project/session scope does not apply)
    let active_filter = match s.memory_ui.filter {
        MemoryScopeFilter::Project if !has_project => MemoryScopeFilter::All,
        MemoryScopeFilter::Session if !has_session_scope => MemoryScopeFilter::All,
        other => other,
    };

    // Effective target scope for the Add form
    let effective_add_scope: &'static str = match s.memory_scope.as_str() {
        "project" if has_project => "project",
        "session" if has_session_scope => "session",
        "everywhere" => "everywhere",
        _ if has_project => "project",
        _ => "everywhere",
    };

    // View & scope filter bar
    let mut toolbar = row()
        .key("mem-toolbar")
        .w_full()
        .min_w(0.0)
        .px(28.0)
        .py(12.0)
        .gap(8.0)
        .flex_wrap()
        .items_center()
        .fill(t.card)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair);

    if !show_pending_all {
        let total_all = lessons_slice.len();
        let all_word = if total_all == 1 { "lesson" } else { "lessons" };
        toolbar = toolbar.child(filter_chip(
            "mem-filter-all",
            "All",
            &total_all.to_string(),
            None,
            format!("All, {total_all} {all_word}"),
            active_filter == MemoryScopeFilter::All,
            k,
            &t,
            |st| {
                st.memory_ui.filter = MemoryScopeFilter::All;
                st.memory_ui.clear_remove_confirm();
            },
        ));

        let scope_filter_a11y = |label: &str, kept: usize, lim: Option<u32>, pend: usize| -> String {
            let mut s = match lim {
                Some(max) => format!("{label}, {kept} of {max} lessons"),
                None => {
                    let word = if kept == 1 { "lesson" } else { "lessons" };
                    format!("{label}, {kept} {word}")
                }
            };
            if pend > 0 {
                s.push_str(&format!(", {pend} to approve"));
            }
            s
        };

        if has_project {
            let kept = kept_in_scope(lessons_slice, "project");
            let pend = if owner {
                pending_in_scope(lessons_slice, "project")
            } else {
                0
            };
            let lim = limit_for_scope(limits, "project");
            let count_str = match lim {
                Some(max) => format!("{kept}/{max}"),
                None => kept.to_string(),
            };
            let a11y = scope_filter_a11y("This project", kept, lim, pend);
            toolbar = toolbar.child(filter_chip(
                "mem-filter-project",
                "This project",
                &count_str,
                (pend > 0).then(|| format!("+{pend}")),
                a11y,
                active_filter == MemoryScopeFilter::Project,
                k,
                &t,
                |st| {
                    st.memory_ui.filter = MemoryScopeFilter::Project;
                    st.memory_scope = "project".to_string();
                    st.memory_ui.clear_remove_confirm();
                },
            ));
        }

        {
            let kept = kept_in_scope(lessons_slice, "everywhere");
            let pend = if owner {
                pending_in_scope(lessons_slice, "everywhere")
            } else {
                0
            };
            let lim = limit_for_scope(limits, "everywhere");
            let count_str = match lim {
                Some(max) => format!("{kept}/{max}"),
                None => kept.to_string(),
            };
            let a11y = scope_filter_a11y("Everywhere", kept, lim, pend);
            toolbar = toolbar.child(filter_chip(
                "mem-filter-everywhere",
                "Everywhere",
                &count_str,
                (pend > 0).then(|| format!("+{pend}")),
                a11y,
                active_filter == MemoryScopeFilter::Everywhere,
                k,
                &t,
                |st| {
                    st.memory_ui.filter = MemoryScopeFilter::Everywhere;
                    st.memory_scope = "everywhere".to_string();
                    st.memory_ui.clear_remove_confirm();
                },
            ));
        }

        if has_session_scope {
            let kept = kept_in_scope(lessons_slice, "session");
            let pend = if owner {
                pending_in_scope(lessons_slice, "session")
            } else {
                0
            };
            let lim = limit_for_scope(limits, "session");
            let session_lbl = scope_display_name("session", has_project);
            let count_str = match lim {
                Some(max) => format!("{kept}/{max}"),
                None => kept.to_string(),
            };
            let a11y = scope_filter_a11y(session_lbl, kept, lim, pend);
            toolbar = toolbar.child(filter_chip(
                "mem-filter-session",
                session_lbl,
                &count_str,
                (pend > 0).then(|| format!("+{pend}")),
                a11y,
                active_filter == MemoryScopeFilter::Session,
                k,
                &t,
                |st| {
                    st.memory_ui.filter = MemoryScopeFilter::Session;
                    st.memory_scope = "session".to_string();
                    st.memory_ui.clear_remove_confirm();
                },
            ));
        }
    }

    if owner {
        let next_pending = !show_pending_all;
        let next_target = if next_pending { pending_cid } else { cid };
        let toggle_body = row()
            .key("mem-pending-all-toggle")
            .min_w(24.0)
            .min_h(36.0)
            .px(9.0)
            .py(4.0)
            .gap(5.0)
            .items_center()
            .justify_center()
            .radius(t.r_pill)
            .fill(if show_pending_all {
                t.warn_soft
            } else {
                t.well
            })
            .border(
                1.0,
                if show_pending_all {
                    t.warn.alpha(0.55)
                } else {
                    t.hair
                },
            )
            .hover_fill(if show_pending_all {
                t.warn_soft
            } else {
                k.c.hover
            })
            .child(
                icons::svg(
                    &icons::EYE,
                    12.0,
                    if show_pending_all { t.warn } else { t.muted },
                )
                .a11y_hidden(),
            )
            .child(
                text("Pending (all sessions)")
                    .font(k.ty.small_medium)
                    .color(if show_pending_all { t.warn } else { t.body }),
            );

        toolbar = toolbar.child(sheet_toggle(
            toggle_body,
            "Pending (all sessions)",
            Some("Review pending lessons across every project and session"),
            show_pending_all,
            k,
            move |st| {
                st.memory_ui.pending_all = next_pending;
                st.memory_ui.cancel_edit();
                st.memory_ui.clear_remove_confirm();
                st.dispatch(AppAction::LoadMemory {
                    id: next_target,
                    pending_all: next_pending,
                });
            },
        ));
    }

    // Add lesson form (only when not in pending-all view and user can write)
    let can_write = !show_pending_all
        && !viewer
        && normal_mem.is_none_or(|m| m.can_write);

    let add_form = if can_write {
        let kept_for_add = kept_in_scope(lessons_slice, effective_add_scope);
        let limit_for_add = limit_for_scope(limits, effective_add_scope);
        let add_full = limit_for_add.is_some_and(|max| kept_for_add >= max as usize);
        let add_empty = s.memory_new_edit.text.trim().is_empty();
        let max_text = limits.and_then(|l| l.text);
        let char_count = s.memory_new_edit.text.chars().count();

        let scope_pill = |scope: &'static str, label: &'static str| -> El {
            let active = effective_add_scope == scope;
            let body = row()
                .key(format!("mem-scope-{scope}"))
                .min_w(24.0)
                .min_h(36.0)
                .px(9.0)
                .py(4.0)
                .items_center()
                .justify_center()
                .radius(t.r_pill)
                .fill(if active { t.brand_soft } else { t.card })
                .border(
                    1.0,
                    if active {
                        t.brand.alpha(0.5)
                    } else {
                        t.hair
                    },
                )
                .hover_fill(if active { t.brand_soft } else { k.c.hover })
                .child(
                    text(label)
                        .font(k.ty.small_medium)
                        .color(if active { t.brand } else { t.muted }),
                );
            let desc = format!("Save new lesson to {label}");
            sheet_toggle(
                body,
                label,
                Some(desc.as_str()),
                active,
                k,
                move |st: &mut DesktopState| {
                    st.memory_scope = scope.to_string();
                },
            )
        };

        let mut input_builder = TextInput::new(&s.memory_new_edit)
            .text_style(crate::ui::controls::editor_style(k.ty.ui_compact))
            .placeholder("Add a lesson or preference for Pi to remember…")
            .width(None)
            .height(40.0)
            .on_edit(|st: &mut DesktopState| &mut st.memory_new_edit)
            .on_submit(move |st: &mut DesktopState, _tx: &mut Tx| {
                if !add_full {
                    submit_new_memory(st, cid, effective_add_scope);
                }
            });
        if s.memory_ui.editing.is_none() {
            input_builder = input_builder.autofocus();
        }
        let input = input_builder.build(k);

        let add_btn = primary_sheet_btn(
            "mem-add-btn",
            &icons::PLUS,
            13.5,
            "Add",
            add_full || add_empty,
            k,
            &t,
            move |st| {
                submit_new_memory(st, cid, effective_add_scope);
            },
        );

        let mut scope_row = row()
            .key("mem-add-scope-row")
            .w_full()
            .min_w(0.0)
            .gap(6.0)
            .flex_wrap()
            .items_center()
            .child(text("Scope").font(k.ty.small).color(t.muted));
        if has_project {
            scope_row = scope_row.child(scope_pill("project", "Project"));
        }
        scope_row = scope_row.child(scope_pill("everywhere", "Everywhere"));
        if has_session_scope {
            scope_row = scope_row.child(scope_pill(
                "session",
                if has_project { "Session" } else { "PiP only" },
            ));
        }

        let capacity_note = if add_full {
            let max = limit_for_add.unwrap_or(0);
            Some((
                format!("Full: {kept_for_add} of {max}. Remove one to add another."),
                t.warn,
            ))
        } else if let Some(max) = limit_for_add {
            let name = scope_display_name(effective_add_scope, has_project);
            Some((format!("{name} · {kept_for_add} of {max}"), t.muted))
        } else {
            None
        };

        let mut form_col = col()
            .key("mem-add-form")
            .w_full()
            .min_w(0.0)
            .px(28.0)
            .py(16.0)
            .gap(12.0)
            .fill(t.card)
            .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
            .child(
                row()
                    .key("mem-add-input-row")
                    .w_full()
                    .min_w(0.0)
                    .gap(12.0)
                    .items_center()
                    .child(el().key("mem-input-slot").grow(1.0).min_w(0.0).child(input))
                    .child(add_btn),
            )
            .child(scope_row);

        if capacity_note.is_some() || (max_text.is_some() && char_count > 0) {
            let mut meta_row = row()
                .key("mem-add-meta")
                .w_full()
                .min_w(0.0)
                .gap(8.0)
                .flex_wrap()
                .items_center();
            if let Some((note, col_fg)) = capacity_note {
                meta_row = meta_row.child(
                    text(note)
                        .key("mem-capacity-note")
                        .font(k.ty.small)
                        .color(col_fg)
                        .flow(),
                );
            }
            if let Some(max_chars) = max_text
                && char_count > 0
            {
                let over = char_count > max_chars as usize;
                meta_row = meta_row.child(
                    text(format!("{char_count} / {max_chars}"))
                        .font(k.ty.small)
                        .color(if over { t.err } else { t.muted }),
                );
            }
            form_col = form_col.child(meta_row);
        }

        Some(form_col)
    } else {
        None
    };

    // Scrollable list of lessons
    let mut list_inner = col()
        .key("mem-lessons-list")
        .w_full()
        .min_w(0.0)
        .padding(28.0)
        .gap(14.0);
    if show_pending_all {
        list_inner = list_inner.child(
            text("Pending memories across all projects and sessions. Unapproved memories are not used.")
                .key("mem-pending-all-note")
                .font(k.ty.small)
                .color(t.muted)
                .flow(),
        );
        match mem.filter(|m| m.pending_all == Some(true)) {
            None => {
                list_inner = list_inner.child(
                    col()
                        .key("mem-pending-loading")
                        .w_full()
                        .py(32.0)
                        .center()
                        .child(
                            text("Loading pending memories…")
                                .font(k.ty.small)
                                .color(t.muted),
                        ),
                );
            }
            Some(view) if view.lessons.is_empty() => {
                list_inner = list_inner.child(
                    col()
                        .key("mem-pending-empty")
                        .w_full()
                        .py(32.0)
                        .center()
                        .child(
                            text("No memories wait for approval.")
                                .font(k.ty.small)
                                .color(t.muted),
                        ),
                );
            }
            Some(view) => {
                list_inner = list_inner.child(
                    text(format!("To approve · {}", view.lessons.len()))
                        .key("mem-pending-all-heading")
                        .font(k.ty.small_medium)
                        .color(t.warn),
                );
                for lesson in &view.lessons {
                    list_inner = list_inner.child(render_memory_lesson_card(
                        s,
                        pending_cid,
                        lesson,
                        owner,
                        false,
                        true,
                        view.limits.as_ref(),
                        k,
                        &t,
                    ));
                }
            }
        }
    } else {
        match normal_mem {
            None => {
                list_inner = list_inner.child(
                    col()
                        .key("mem-loading")
                        .w_full()
                        .py(32.0)
                        .center()
                        .child(
                            text("Loading memory lessons…")
                                .font(k.ty.small)
                                .color(t.muted),
                        ),
                );
            }
            Some(view) => {
                // Scope heading with per-scope count & limit from the server
                let scope_heading = build_scope_heading(
                    active_filter,
                    view,
                    has_project,
                    has_session_scope,
                );
                list_inner = list_inner.child(
                    text(scope_heading)
                        .key("mem-scope-heading")
                        .font(k.ty.small_medium)
                        .color(t.muted)
                        .flow(),
                );

                let filtered: Vec<&MemoryLesson> = view
                    .lessons
                    .iter()
                    .filter(|l| active_filter.matches(l))
                    .collect();

                if filtered.is_empty() {
                    let empty_msg = if view.lessons.is_empty() {
                        if can_write {
                            "No saved lessons yet. Add one above to guide Pi across turns."
                        } else {
                            "No saved lessons yet."
                        }
                    } else {
                        "No lessons in this scope."
                    };
                    list_inner = list_inner.child(
                        col()
                            .key("mem-empty")
                            .w_full()
                            .min_w(0.0)
                            .py(28.0)
                            .center()
                            .child(
                                text(empty_msg)
                                    .font(k.ty.small)
                                    .color(t.muted)
                                    .flow(),
                            ),
                    );
                } else {
                    for lesson in filtered {
                        list_inner = list_inner.child(render_memory_lesson_card(
                            s,
                            cid,
                            lesson,
                            owner,
                            can_write,
                            false,
                            view.limits.as_ref(),
                            k,
                            &t,
                        ));
                    }
                }
            }
        }
    }

    let scroll_list = col()
        .key("mem-lessons-scroll")
        .w_full()
        .min_w(0.0)
        .max_h(480.0)
        .shrink()
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(list_inner)
        .pocket_scroll_bar(k);

    let mut card = col()
        .key("memory-modal-card")
        .w_full()
        .min_w(0.0)
        .min_h(0.0)
        .child(header)
        .child(toolbar);

    if let Some(form) = add_form {
        card = card.child(form);
    }

    card.child(scroll_list)
}

fn build_scope_heading(
    filter: MemoryScopeFilter,
    view: &MemoryView,
    has_project: bool,
    has_session_scope: bool,
) -> String {
    let limits = view.limits.as_ref();
    let lessons = &view.lessons;
    match filter {
        MemoryScopeFilter::All => {
            let mut parts = Vec::new();
            if has_project {
                let kept = kept_in_scope(lessons, "project");
                if let Some(max) = limit_for_scope(limits, "project") {
                    parts.push(format!("This project {kept} of {max}"));
                } else {
                    parts.push(format!("This project {kept}"));
                }
            }
            {
                let kept = kept_in_scope(lessons, "everywhere");
                if let Some(max) = limit_for_scope(limits, "everywhere") {
                    parts.push(format!("Everywhere {kept} of {max}"));
                } else {
                    parts.push(format!("Everywhere {kept}"));
                }
            }
            if has_session_scope {
                let kept = kept_in_scope(lessons, "session");
                let lbl = scope_display_name("session", has_project);
                if let Some(max) = limit_for_scope(limits, "session") {
                    parts.push(format!("{lbl} {kept} of {max}"));
                } else {
                    parts.push(format!("{lbl} {kept}"));
                }
            }
            parts.join(" · ")
        }
        MemoryScopeFilter::Project => {
            let kept = kept_in_scope(lessons, "project");
            let proj = view
                .project
                .as_ref()
                .map(|p| p.name.as_str())
                .filter(|n| !n.trim().is_empty());
            let head = match proj {
                Some(name) => format!("This project: {name}"),
                None => "This project".to_string(),
            };
            match limit_for_scope(limits, "project") {
                Some(max) => format!("{head} · {kept} of {max}"),
                None => format!("{head} · {kept} lessons"),
            }
        }
        MemoryScopeFilter::Everywhere => {
            let kept = kept_in_scope(lessons, "everywhere");
            match limit_for_scope(limits, "everywhere") {
                Some(max) => format!("Everywhere · {kept} of {max}"),
                None => format!("Everywhere · {kept} lessons"),
            }
        }
        MemoryScopeFilter::Session => {
            let kept = kept_in_scope(lessons, "session");
            let lbl = scope_display_name("session", has_project);
            match limit_for_scope(limits, "session") {
                Some(max) => format!("{lbl} · {kept} of {max}"),
                None => format!("{lbl} · {kept} lessons"),
            }
        }
    }
}

fn submit_new_memory(st: &mut DesktopState, cid: ConversationId, scope: &str) {
    let text = st.memory_new_edit.text.trim().to_string();
    if text.is_empty() {
        return;
    }
    st.memory_new_edit.clear();
    st.dispatch(AppAction::AddMemory {
        id: cid,
        text,
        scope: scope.to_string(),
    });
}

fn submit_edit_memory(
    st: &mut DesktopState,
    cid: ConversationId,
    lesson_id: String,
    pending_all: bool,
) {
    if st.memory_ui.edit_saving {
        return;
    }
    let text = st.memory_ui.edit_buf.text.trim().to_string();
    if text.is_empty() {
        return;
    }
    st.memory_ui.edit_saving = true;
    st.memory_ui.edit_error = None;
    st.send_command(BackendCommand::EditMemory {
        conv_id: cid,
        lesson_id,
        text,
        pending_all,
    });
}

#[allow(clippy::too_many_arguments)]
fn render_memory_lesson_card(
    s: &DesktopState,
    cid: ConversationId,
    lesson: &MemoryLesson,
    owner: bool,
    can_write: bool,
    pending_all: bool,
    limits: Option<&MemoryLimits>,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let scope_label = match (lesson.scope.as_str(), lesson.project_name.as_deref()) {
        ("project", Some(proj)) if !proj.is_empty() => format!("project · {proj}"),
        ("session", Some(proj)) if !proj.is_empty() => format!("session · {proj}"),
        (other, _) if !other.is_empty() => other.to_string(),
        _ => "project".to_string(),
    };
    let (scope_fg, scope_bg) = match lesson.scope.as_str() {
        "everywhere" => (t.spark, t.card_raised),
        "session" => (t.link, t.card_raised),
        _ => (t.brand, t.brand_soft),
    };

    let me_id = s.app.user.id.trim();
    let is_me = !me_id.is_empty() && lesson.by.as_deref() == Some(me_id);
    let by_name = lesson
        .by_name
        .as_deref()
        .map(str::trim)
        .filter(|n| !n.is_empty());
    let author_label = if lesson.by_pi {
        if !is_me
            && let Some(name) = by_name
        {
            Some((format!("by Pi for {name}"), t.spark))
        } else {
            Some(("by Pi".to_string(), t.spark))
        }
    } else if is_me {
        Some(("by you".to_string(), t.muted))
    } else {
        by_name.map(|n| (format!("by {n}"), t.muted))
    };

    let is_editing = s.memory_ui.is_editing(cid, &lesson.id);
    let is_armed = s.memory_ui.is_remove_armed(cid, &lesson.id);
    let can_edit = can_write && !pending_all && (owner || lesson.mine);
    let can_remove = can_edit && !(owner && lesson.pending);

    let mut meta = row()
        .key(format!("mem-card-meta-{}", lesson.id))
        .grow(1.0)
        .min_w(0.0)
        .gap(6.0)
        .flex_wrap()
        .items_center()
        .child(badge_pill(&scope_label, scope_fg, scope_bg, k, t));

    if let Some((auth_txt, auth_col)) = author_label {
        meta = meta.child(
            text(auth_txt)
                .font(k.ty.small)
                .color(auth_col)
                .truncate()
                .fluid(),
        );
    }

    if lesson.pending {
        meta = meta.child(badge_pill("Pending", t.warn, t.warn_soft, k, t));
    }

    let mut top = row()
        .key(format!("mem-card-top-{}", lesson.id))
        .w_full()
        .min_w(0.0)
        .gap(6.0)
        .flex_wrap()
        .items_center()
        .child(meta);

    if can_edit && !is_editing {
        let mut actions = row()
            .key(format!("mem-card-actions-{}", lesson.id))
            .gap(6.0)
            .items_center();

        let lid_edit = lesson.id.clone();
        let initial_text = lesson.text.clone();
        actions = actions.child(
            compact_icon_btn(
                format!("mem-edit-{}", lesson.id),
                &icons::EDIT,
                12.0,
                "Edit",
                k,
                t,
                move |st| {
                    st.memory_ui.start_edit(cid, &lid_edit, &initial_text);
                },
            )
            .min_w(24.0)
            .min_h(24.0)
            .justify_center(),
        );

        if can_remove {
            if is_armed {
                actions = actions.child(
                    compact_icon_btn(
                        format!("mem-rm-cancel-{}", lesson.id),
                        &icons::CLOSE,
                        12.0,
                        "Cancel",
                        k,
                        t,
                        |st| {
                            st.memory_ui.clear_remove_confirm();
                        },
                    )
                    .min_w(24.0)
                    .min_h(24.0)
                    .justify_center(),
                );

                let lid_rm = lesson.id.clone();
                actions = actions.child(confirm_danger_btn(
                    format!("mem-rm-{}", lesson.id),
                    "Remove?",
                    k,
                    t,
                    move |st| {
                        st.memory_ui.clear_remove_confirm();
                        st.dispatch(AppAction::RemoveMemory {
                            id: cid,
                            lesson_id: lid_rm.clone(),
                        });
                    },
                ));
            } else {
                let lid_arm = lesson.id.clone();
                actions = actions.child(
                    danger_compact_icon_btn(
                        format!("mem-rm-{}", lesson.id),
                        &icons::TRASH,
                        12.5,
                        "Remove",
                        k,
                        t,
                        move |st| {
                            st.memory_ui.arm_remove(cid, &lid_arm);
                        },
                    )
                    .min_w(24.0)
                    .min_h(24.0)
                    .justify_center(),
                );
            }
        }

        top = top.child(actions);
    }

    let mut card = col()
        .key(format!("mem-card-{}", lesson.id))
        .w_full()
        .min_w(0.0)
        .padding(16.0)
        .gap(12.0)
        .radius(k.ext::<pp_design::DesignTokens>().radius.card)
        .fill(t.card)
        .border(
            1.0,
            if lesson.pending || lesson.proposal.is_some() {
                t.warn.alpha(0.5)
            } else if is_editing {
                t.brand.alpha(0.55)
            } else {
                t.hair_strong
            },
        )
        .child(top);

    if is_editing {
        let is_saving = s.memory_ui.edit_saving;
        let trimmed_empty = s.memory_ui.edit_buf.text.trim().is_empty();
        let max_text = limits.and_then(|l| l.text);
        let char_count = s.memory_ui.edit_buf.text.chars().count();

        let lid_submit = lesson.id.clone();
        let lid_save = lesson.id.clone();
        let area = TextArea::new(&s.memory_ui.edit_buf)
            .placeholder("Edit lesson text…")
            .width(None)
            .rows(3)
            .autofocus()
            .on_edit(|st: &mut DesktopState| &mut st.memory_ui.edit_buf)
            .on_key_preview(|st: &mut DesktopState, ev: &KeyEvent, _tx: &mut Tx| {
                if ev.key == Key::Escape && !st.memory_ui.edit_saving {
                    st.memory_ui.cancel_edit();
                    return true;
                }
                false
            })
            .on_submit(move |st: &mut DesktopState, _tx: &mut Tx| {
                submit_edit_memory(st, cid, lid_submit.clone(), pending_all);
            })
            .build(k);

        let cancel_btn = compact_icon_btn_disabled(
            format!("mem-edit-cancel-{}", lesson.id),
            &icons::CLOSE,
            12.0,
            "Cancel",
            is_saving,
            k,
            t,
            |st| {
                st.memory_ui.cancel_edit();
            },
        )
        .min_w(24.0)
        .min_h(24.0)
        .justify_center();
        let save_btn = primary_sheet_btn(
            format!("mem-edit-save-{}", lesson.id),
            &icons::CHECK,
            12.5,
            if is_saving { "Saving…" } else { "Save" },
            is_saving || trimmed_empty,
            k,
            t,
            move |st| {
                submit_edit_memory(st, cid, lid_save.clone(), pending_all);
            },
        );

        let mut edit_foot = row()
            .key(format!("mem-edit-foot-{}", lesson.id))
            .w_full()
            .min_w(0.0)
            .gap(6.0)
            .flex_wrap()
            .items_center();

        if let Some(max_chars) = max_text {
            let over = char_count > max_chars as usize;
            edit_foot = edit_foot.child(
                text(format!("{char_count} / {max_chars}"))
                    .font(k.ty.small)
                    .color(if over { t.err } else { t.muted }),
            );
        }

        edit_foot = edit_foot
            .child(el().grow(1.0))
            .child(cancel_btn)
            .child(save_btn);

        let mut edit_box = col()
            .key(format!("mem-edit-box-{}", lesson.id))
            .w_full()
            .min_w(0.0)
            .padding(10.0)
            .gap(8.0)
            .radius(t.r_card)
            .fill(t.well)
            .border(1.0, t.hair)
            .child(
                el().key(format!("mem-edit-slot-{}", lesson.id))
                    .w_full()
                    .min_w(0.0)
                    .child(area),
            );

        if let Some(err) = s.memory_ui.edit_error.as_deref() {
            edit_box = edit_box.child(
                text(err)
                    .key(format!("mem-edit-err-{}", lesson.id))
                    .font(k.ty.small)
                    .color(t.err)
                    .flow(),
            );
        }

        edit_box = edit_box.child(edit_foot);
        card = card.child(edit_box);
    } else {
        card = card.child(
            col()
                .key(format!("mem-card-body-{}", lesson.id))
                .w_full()
                .min_w(0.0)
                .child(text(&lesson.text).font(k.ty.ui).color(t.body).flow()),
        );
    }

    let updated_ts = lesson.updated_at.filter(|&v| v > 0);
    let created_ts = lesson.created_at.filter(|&v| v > 0);
    let time_label = if let Some(ts) = updated_ts.filter(|&v| Some(v) != created_ts) {
        Some(format!("Updated {}", format_lesson_time(ts, now_epoch_ms())))
    } else {
        updated_ts
            .or(created_ts)
            .map(|ts| format_lesson_time(ts, now_epoch_ms()))
    };

    if lesson.from.is_some() || time_label.is_some() {
        let mut source_row = row()
            .key(format!("mem-card-source-{}", lesson.id))
            .w_full()
            .min_w(0.0)
            .gap(6.0)
            .flex_wrap()
            .items_center();

        if let Some(from) = lesson.from.as_ref() {
            let target_id = from.id;
            let from_title = if from.title.trim().is_empty() {
                format!("Session #{target_id}")
            } else {
                from.title.trim().to_string()
            };
            let btn_body = row()
                .key(format!("mem-from-{}", lesson.id))
                .max_w_full()
                .min_w(24.0)
                .min_h(24.0)
                .fluid()
                .px(6.0)
                .py(2.0)
                .gap(4.0)
                .items_center()
                .radius(t.r_control)
                .hover_fill(k.c.hover)
                .help(format!("Open session {from_title}"))
                .child(text("from").font(k.ty.small).color(t.muted))
                .child(
                    text(&from_title)
                        .font(k.ty.small_medium)
                        .color(t.link)
                        .truncate()
                        .fluid(),
                );
            source_row = source_row.child(sheet_button(
                btn_body,
                format!("from {from_title}"),
                false,
                k,
                move |st| {
                    st.app.active_modal = None;
                    st.memory_ui.cancel_edit();
                    st.memory_ui.clear_remove_confirm();
                    st.select_session(target_id);
                },
            ));
        }

        if let Some(ts_txt) = time_label {
            if lesson.from.is_some() {
                source_row = source_row.child(text("·").font(k.ty.small).color(t.muted));
            }
            source_row = source_row.child(
                text(ts_txt)
                    .key(format!("mem-time-{}", lesson.id))
                    .font(k.ty.small)
                    .color(t.muted),
            );
        }

        card = card.child(source_row);
    }

    if lesson.pending || lesson.proposal.is_some() {
        let proposal = lesson.proposal.as_ref();
        let prop_text = proposal.and_then(|p| p.text.clone());
        let prop_forget = proposal.and_then(|p| p.forget);
        let banner_msg = if let Some(p) = proposal {
            let who = if p.by_pi {
                Some("Pi")
            } else if p.mine {
                Some("You")
            } else {
                p.by_name
                    .as_deref()
                    .map(str::trim)
                    .filter(|n| !n.is_empty())
            };
            let verb = if p.by_pi || !p.mine {
                "proposes"
            } else {
                "propose"
            };
            if prop_forget == Some(true) {
                match who {
                    Some(w) => format!("{w} {verb} forgetting this lesson."),
                    None => "Proposed removal of this lesson".to_string(),
                }
            } else if let Some(ref updated) = prop_text {
                match who {
                    Some(w) => format!("{w} {verb}: {updated}"),
                    None => format!("Proposed update: {updated}"),
                }
            } else {
                "Pending approval before Pi applies this lesson".to_string()
            }
        } else {
            "Pending approval before Pi applies this lesson".to_string()
        };

        let mut proposal_banner = col()
            .key(format!("mem-prop-{}", lesson.id))
            .w_full()
            .min_w(0.0)
            .padding(9.0)
            .gap(8.0)
            .radius(t.r_row)
            .fill(t.warn_soft)
            .border(1.0, t.warn.alpha(0.4))
            .child(
                col()
                    .w_full()
                    .min_w(0.0)
                    .child(text(banner_msg).font(k.ty.small).color(t.text).flow()),
            );

        if owner {
            let approve_text = if lesson.pending {
                Some(lesson.text.clone())
            } else if prop_forget == Some(true) {
                None
            } else {
                prop_text.clone()
            };
            let approve_forget = if lesson.pending { None } else { prop_forget };

            let lid_approve = lesson.id.clone();
            let lid_discard = lesson.id.clone();
            let approve_btn = primary_icon_btn(
                format!("mem-approve-{}", lesson.id),
                &icons::CHECK,
                12.5,
                "Approve",
                k,
                t,
                move |st| {
                    st.dispatch(AppAction::ApproveMemory {
                        id: cid,
                        lesson_id: lid_approve.clone(),
                        text: approve_text.clone(),
                        forget: approve_forget,
                        pending_all,
                    });
                },
            );
            let discard_btn = secondary_icon_btn(
                format!("mem-discard-{}", lesson.id),
                &icons::CLOSE,
                12.5,
                "Discard",
                k,
                t,
                move |st| {
                    st.dispatch(AppAction::DiscardMemory {
                        id: cid,
                        lesson_id: lid_discard.clone(),
                        pending_all,
                    });
                },
            );

            proposal_banner = proposal_banner.child(
                row()
                    .w_full()
                    .min_w(0.0)
                    .gap(8.0)
                    .flex_wrap()
                    .items_center()
                    .child(approve_btn)
                    .child(discard_btn),
            );
        } else {
            let viewer = s.app.user.role.eq_ignore_ascii_case("viewer");
            let withdrawing = !viewer && proposal.is_some_and(|p| p.mine);
            proposal_banner = proposal_banner.child(
                text("Waiting for owner approval.")
                    .font(k.ty.small)
                    .color(t.muted)
                    .flow(),
            );
            if withdrawing {
                let lid_withdraw = lesson.id.clone();
                let withdraw_btn = secondary_icon_btn(
                    format!("mem-withdraw-{}", lesson.id),
                    &icons::CLOSE,
                    12.5,
                    "Withdraw",
                    k,
                    t,
                    move |st| {
                        st.dispatch(AppAction::DiscardMemory {
                            id: cid,
                            lesson_id: lid_withdraw.clone(),
                            pending_all: false,
                        });
                    },
                );
                proposal_banner = proposal_banner.child(
                    row()
                        .w_full()
                        .min_w(0.0)
                        .gap(8.0)
                        .flex_wrap()
                        .items_center()
                        .child(withdraw_btn),
                );
            }
        }

        card = card.child(proposal_banner);
    }

    card
}

#[cfg(test)]
mod b227a_tests {
    use pp_protocol::types::{
        MemoryLesson, MemoryLimits, MemoryProject, MemoryProposal, MemoryView, PipStatus,
    };
    use pp_state::{ActiveModal, AppAction};
    use rune::{Env, Key, KeyEvent, Mods, Runtime};
    use tokio::sync::mpsc;

    use crate::app_state::DesktopState;
    use crate::text_flow::check::{assert_no_horizontal_overflow, rect_of};
    use crate::worker::{BackendCommand, BackendEvent};

    const VIEW: (f32, f32) = (1280.0, 800.0);
    const NARROW_VIEW: (f32, f32) = (720.0, 600.0);

    fn run(st: DesktopState, view: (f32, f32)) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(st, crate::ui::render_root, view, Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }
        rt
    }

    fn settle(rt: &mut Runtime<DesktopState>, from: f64) {
        for step in 1..=4 {
            rt.frame(from + step as f64 * 0.25);
        }
    }

    fn click_key(rt: &mut Runtime<DesktopState>, key: &str, clock: f64) {
        let r = rect_of(rt, key);
        assert!(
            r[2] > 0.0 && r[3] > 0.0,
            "`{key}` must have non-zero rect: {r:?}"
        );
        rt.click(key);
        settle(rt, clock);
    }

    fn has_key(rt: &Runtime<DesktopState>, key: &str) -> bool {
        rt.elements()
            .into_iter()
            .any(|e| !e.exiting && e.key.as_deref() == Some(key))
    }

    fn all_texts(rt: &Runtime<DesktopState>) -> Vec<String> {
        rt.elements()
            .into_iter()
            .filter(|e| !e.exiting)
            .filter_map(|e| e.text)
            .collect()
    }

    fn find_el(rt: &Runtime<DesktopState>, key: &str) -> rune::ElementInfo {
        rt.elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("expected element with key `{key}`"))
    }

    fn drain_cmds(rx: &mut mpsc::UnboundedReceiver<BackendCommand>) -> Vec<BackendCommand> {
        let mut out = Vec::new();
        while let Ok(cmd) = rx.try_recv() {
            out.push(cmd);
        }
        out
    }

    fn sample_lesson(id: &str, scope: &str, text: &str, pending: bool) -> MemoryLesson {
        MemoryLesson {
            id: id.to_string(),
            text: text.to_string(),
            scope: scope.to_string(),
            project_name: (scope == "project").then(|| "pi-pocket".to_string()),
            by_pi: false,
            by_name: Some("Jordan".to_string()),
            pending,
            proposal: None,
            ..MemoryLesson::default()
        }
    }

    fn memory_state(
        role: &str,
        view: MemoryView,
    ) -> (DesktopState, mpsc::UnboundedReceiver<BackendCommand>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.app.user.role = role.to_string();
        let room = st.app.rooms.get_mut(&101).expect("demo room 101");
        room.memory = Some(view);
        st.app.active_modal = Some(ActiveModal::Memory);
        (st, rx)
    }

    #[test]
    fn b227a_p173_inline_edit_save_cancel_and_escape() {
        let view = MemoryView {
            pending_all: None,
            project: Some(MemoryProject {
                name: "pi-pocket".into(),
            }),
            owner: true,
            can_write: true,
            lessons: vec![sample_lesson("l1", "project", "Run cargo test", false)],
            limits: Some(MemoryLimits {
                project: Some(40),
                everywhere: Some(30),
                session: Some(20),
                text: Some(300),
            }),
        };
        let (st, mut rx) = memory_state("owner", view);
        let mut rt = run(st, VIEW);
        let _ = drain_cmds(&mut rx);

        // Open inline editor via Edit button
        click_key(&mut rt, "mem-edit-l1", 2.0);
        assert!(has_key(&rt, "mem-edit-box-l1"), "inline edit box must open");
        assert!(has_key(&rt, "mem-edit-save-l1"), "Save button must show");
        assert!(has_key(&rt, "mem-edit-cancel-l1"), "Cancel button must show");
        assert_eq!(rt.state.memory_ui.edit_buf.text, "Run cargo test");

        // Cancel closes without sending EditMemory
        click_key(&mut rt, "mem-edit-cancel-l1", 3.5);
        assert!(!has_key(&rt, "mem-edit-box-l1"));
        assert!(drain_cmds(&mut rx).is_empty());

        // Re-open, press Escape -> closes inline editor without closing the modal
        click_key(&mut rt, "mem-edit-l1", 5.0);
        assert!(has_key(&rt, "mem-edit-box-l1"));
        rt.key(KeyEvent {
            key: Key::Escape,
            mods: Mods::NONE,
        });
        settle(&mut rt, 6.0);
        assert!(
            !has_key(&rt, "mem-edit-box-l1"),
            "Escape must close inline edit box"
        );
        assert_eq!(
            rt.state.app.active_modal,
            Some(ActiveModal::Memory),
            "Escape in inline editor must keep Memory modal open"
        );

        // Re-open, edit text, click Save -> dispatches BackendCommand::EditMemory
        click_key(&mut rt, "mem-edit-l1", 7.5);
        rt.update(|s, _| {
            s.memory_ui.edit_buf.clear();
            s.memory_ui.edit_buf.insert("Run cargo nextest");
        });
        settle(&mut rt, 8.5);
        click_key(&mut rt, "mem-edit-save-l1", 10.0);

        let cmds = drain_cmds(&mut rx);
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::EditMemory {
                    conv_id: 101,
                    lesson_id,
                    text,
                    pending_all: false,
                } if lesson_id == "l1" && text == "Run cargo nextest"
            )),
            "Save must dispatch BackendCommand::EditMemory, got: {cmds:?}"
        );

        // Failure event surfaces inline error and keeps editor open
        rt.update(|s, _| {
            s.apply_backend_event(BackendEvent::MemoryEditFailed {
                conv_id: 101,
                lesson_id: "l1".into(),
                error: "Lesson changed since you looked.".into(),
            });
        });
        settle(&mut rt, 11.5);
        assert!(has_key(&rt, "mem-edit-box-l1"));
        assert!(has_key(&rt, "mem-edit-err-l1"));
        assert!(!rt.state.memory_ui.edit_saving);

        // Success event closes editor and updates lesson text in place
        rt.update(|s, _| {
            s.apply_backend_event(BackendEvent::MemoryEdited {
                conv_id: 101,
                lesson: sample_lesson("l1", "project", "Run cargo nextest", false),
            });
        });
        settle(&mut rt, 13.0);
        assert!(!has_key(&rt, "mem-edit-box-l1"));
        assert!(
            all_texts(&rt).iter().any(|t| t == "Run cargo nextest"),
            "updated lesson text must render"
        );
    }

    #[test]
    fn b227a_p174_remove_requires_two_taps_and_cancel_disarms() {
        let view = MemoryView {
            owner: true,
            can_write: true,
            lessons: vec![sample_lesson("l1", "project", "Keep tests fast", false)],
            ..MemoryView::default()
        };
        let (st, mut rx) = memory_state("owner", view);
        let mut rt = run(st, VIEW);
        let _ = drain_cmds(&mut rx);

        // First tap on Remove must NOT remove: it shows "Remove?" and Cancel.
        click_key(&mut rt, "mem-rm-l1", 2.0);
        let cmds_after_first = drain_cmds(&mut rx);
        assert!(
            cmds_after_first.is_empty(),
            "first tap on Remove must not dispatch RemoveMemory, got: {cmds_after_first:?}"
        );
        assert!(
            all_texts(&rt).iter().any(|t| t == "Remove?"),
            "first tap must show 'Remove?'"
        );
        assert!(
            has_key(&rt, "mem-rm-cancel-l1"),
            "first tap must show Cancel button"
        );

        // Cancel disarms without removing
        click_key(&mut rt, "mem-rm-cancel-l1", 3.5);
        assert!(drain_cmds(&mut rx).is_empty());
        assert!(!has_key(&rt, "mem-rm-cancel-l1"));
        assert!(!all_texts(&rt).iter().any(|t| t == "Remove?"));

        // Tap once to arm, tap second time to remove
        click_key(&mut rt, "mem-rm-l1", 5.0);
        assert!(drain_cmds(&mut rx).is_empty());
        assert!(all_texts(&rt).iter().any(|t| t == "Remove?"));

        click_key(&mut rt, "mem-rm-l1", 6.5);
        let cmds_after_second = drain_cmds(&mut rx);
        assert!(
            cmds_after_second.iter().any(|c| matches!(
                c,
                BackendCommand::App(AppAction::RemoveMemory {
                    id: 101,
                    lesson_id,
                }) if lesson_id == "l1"
            )),
            "second tap on Remove? must dispatch RemoveMemory, got: {cmds_after_second:?}"
        );
        assert!(rt.state.memory_ui.confirm_remove.is_none());
    }

    #[test]
    fn b227a_p175_owner_sees_pending_all_switch_and_viewer_does_not() {
        // Viewer does NOT see Pending (all sessions) switch, Add form, Edit, or Remove
        let viewer_view = MemoryView {
            owner: false,
            can_write: false,
            lessons: vec![sample_lesson("l1", "project", "Visible lesson", false)],
            ..MemoryView::default()
        };
        let (st_viewer, _rx_v) = memory_state("viewer", viewer_view);
        let rt_viewer = run(st_viewer, VIEW);
        assert!(
            !has_key(&rt_viewer, "mem-pending-all-toggle"),
            "viewer must not see Pending (all sessions) switch"
        );
        assert!(!has_key(&rt_viewer, "mem-add-form"));
        assert!(!has_key(&rt_viewer, "mem-edit-l1"));
        assert!(!has_key(&rt_viewer, "mem-rm-l1"));

        // Member also does NOT see Pending (all sessions) switch
        let member_view = MemoryView {
            owner: false,
            can_write: true,
            lessons: vec![sample_lesson("l1", "project", "Visible lesson", false)],
            ..MemoryView::default()
        };
        let (st_member, _rx_m) = memory_state("member", member_view);
        let rt_member = run(st_member, VIEW);
        assert!(
            !has_key(&rt_member, "mem-pending-all-toggle"),
            "non-owner member must not see Pending (all sessions) switch"
        );

        // Owner sees Pending (all sessions) switch; toggling loads with pending_all: true on PiP
        let owner_view = MemoryView {
            owner: true,
            can_write: true,
            lessons: vec![sample_lesson("l1", "project", "Normal lesson", false)],
            ..MemoryView::default()
        };
        let (mut st_owner, mut rx_o) = memory_state("owner", owner_view);
        st_owner.app.pip_status = Some(PipStatus {
            id: 999,
            busy: false,
            ended_at: None,
        });
        let mut rt_owner = run(st_owner, VIEW);
        let _ = drain_cmds(&mut rx_o);

        assert!(
            has_key(&rt_owner, "mem-pending-all-toggle"),
            "owner must see Pending (all sessions) switch"
        );

        click_key(&mut rt_owner, "mem-pending-all-toggle", 2.0);
        let cmds = drain_cmds(&mut rx_o);
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::App(AppAction::LoadMemory {
                    id: 999,
                    pending_all: true,
                })
            )),
            "toggling Pending (all sessions) must dispatch LoadMemory with pending_all: true on PiP id, got: {cmds:?}"
        );

        // Feed pending-all view into PiP room 999
        rt_owner.update(|s, _| {
            s.app.rooms.entry(999).or_default().memory = Some(MemoryView {
                pending_all: Some(true),
                project: None,
                owner: true,
                can_write: false,
                lessons: vec![sample_lesson("p1", "project", "Cross-project pending", true)],
                limits: None,
            });
        });
        settle(&mut rt_owner, 3.5);

        assert!(has_key(&rt_owner, "mem-pending-all-heading"));
        assert!(has_key(&rt_owner, "mem-approve-p1"));
        assert!(has_key(&rt_owner, "mem-discard-p1"));
        assert!(!has_key(&rt_owner, "mem-add-form"));
        assert!(!has_key(&rt_owner, "mem-edit-p1"));

        click_key(&mut rt_owner, "mem-approve-p1", 5.0);
        let approve_cmds = drain_cmds(&mut rx_o);
        assert!(
            approve_cmds.iter().any(|c| matches!(
                c,
                BackendCommand::App(AppAction::ApproveMemory {
                    id: 999,
                    lesson_id,
                    text: Some(txt),
                    forget: None,
                    pending_all: true,
                }) if lesson_id == "p1" && txt == "Cross-project pending"
            )),
            "Approve in Pending (all) must target PiP with pending_all: true and lesson text, got: {approve_cmds:?}"
        );
    }

    #[test]
    fn b227a_x11_scope_filter_per_scope_counts_limits_and_full_guard() {
        let view = MemoryView {
            pending_all: None,
            project: Some(MemoryProject {
                name: "pi-pocket".into(),
            }),
            owner: true,
            can_write: true,
            lessons: vec![
                sample_lesson("p1", "project", "Project lesson 1", false),
                sample_lesson("p2", "project", "Project lesson 2", false),
                sample_lesson("p3", "project", "Pending project lesson", true),
                sample_lesson("e1", "everywhere", "Everywhere lesson", false),
                sample_lesson("s1", "session", "Session lesson", false),
            ],
            limits: Some(MemoryLimits {
                project: Some(2),
                everywhere: Some(30),
                session: Some(20),
                text: Some(300),
            }),
        };
        let (st, _rx) = memory_state("owner", view);
        let mut rt = run(st, VIEW);

        // Initial "All" filter shows all 5 cards and per-scope counts/limits
        for key in [
            "mem-card-p1",
            "mem-card-p2",
            "mem-card-p3",
            "mem-card-e1",
            "mem-card-s1",
        ] {
            assert!(has_key(&rt, key), "All view must render {key}");
        }
        let texts = all_texts(&rt);
        assert!(texts.iter().any(|t| t == "2/2"), "project count/limit 2/2");
        assert!(texts.iter().any(|t| t == "1/30"), "everywhere count/limit 1/30");
        assert!(texts.iter().any(|t| t == "1/20"), "session count/limit 1/20");

        // Filter to This project -> only project cards show, and Full guard warns (2 of 2)
        click_key(&mut rt, "mem-filter-project", 2.0);
        assert!(has_key(&rt, "mem-card-p1"));
        assert!(has_key(&rt, "mem-card-p2"));
        assert!(has_key(&rt, "mem-card-p3"));
        assert!(!has_key(&rt, "mem-card-e1"));
        assert!(!has_key(&rt, "mem-card-s1"));
        let proj_texts = all_texts(&rt);
        assert!(
            proj_texts
                .iter()
                .any(|t| t.contains("This project: pi-pocket") && t.contains("2 of 2")),
            "project heading must show project name and limit, got: {proj_texts:?}"
        );
        assert!(
            proj_texts.iter().any(|t| t.contains("Full: 2 of 2")),
            "full project scope must show Full warning, got: {proj_texts:?}"
        );

        // Filter to Everywhere -> only e1 shows
        click_key(&mut rt, "mem-filter-everywhere", 3.5);
        assert!(has_key(&rt, "mem-card-e1"));
        assert!(!has_key(&rt, "mem-card-p1"));
        assert!(!has_key(&rt, "mem-card-s1"));
        assert!(
            all_texts(&rt).iter().any(|t| t == "Everywhere · 1 of 30"),
            "everywhere heading must show 1 of 30"
        );

        // Filter to This session -> only s1 shows
        click_key(&mut rt, "mem-filter-session", 5.0);
        assert!(has_key(&rt, "mem-card-s1"));
        assert!(!has_key(&rt, "mem-card-p1"));
        assert!(!has_key(&rt, "mem-card-e1"));
        assert!(
            all_texts(&rt).iter().any(|t| t == "This session · 1 of 20"),
            "session heading must show 1 of 20"
        );

        // Back to All -> all 5 cards show
        click_key(&mut rt, "mem-filter-all", 6.5);
        assert!(has_key(&rt, "mem-card-p1"));
        assert!(has_key(&rt, "mem-card-e1"));
        assert!(has_key(&rt, "mem-card-s1"));
    }

    #[test]
    fn b227a_a11y_and_no_horizontal_overflow_narrow_and_long_text() {
        let long_word = "supercalifragilisticexpialidocious_unbroken_token_for_wrapping_check_0123456789";
        let view = MemoryView {
            pending_all: None,
            project: Some(MemoryProject {
                name: format!("very-long-project-{long_word}"),
            }),
            owner: true,
            can_write: true,
            lessons: vec![
                MemoryLesson {
                    id: "l1".into(),
                    text: format!("Lesson text with {long_word} and another {long_word}"),
                    scope: "project".into(),
                    project_name: Some(format!("proj-{long_word}")),
                    by_pi: false,
                    by_name: Some(format!("Author {long_word}")),
                    pending: false,
                    proposal: Some(MemoryProposal {
                        text: Some(format!("Proposed replacement {long_word}")),
                        forget: None,
                        by_pi: true,
                        by_name: None,
                        ..MemoryProposal::default()
                    }),
                    ..MemoryLesson::default()
                },
                sample_lesson("l2", "everywhere", "Second lesson for edit state", false),
            ],
            limits: Some(MemoryLimits {
                project: Some(40),
                everywhere: Some(30),
                session: Some(20),
                text: Some(300),
            }),
        };

        let (mut st, _rx) = memory_state("owner", view);
        st.memory_ui.start_edit(101, "l2", "Second lesson for edit state");
        st.memory_ui.arm_remove(101, "l1");
        let mut rt = run(st, NARROW_VIEW);
        assert_no_horizontal_overflow(&rt, "memory-modal-card", "memory sheet narrow");

        // Verify a11y roles, accessible names, and focusability on every control
        for key in [
            "mem-refresh-btn",
            "mem-filter-all",
            "mem-filter-project",
            "mem-filter-everywhere",
            "mem-filter-session",
            "mem-pending-all-toggle",
            "mem-scope-project",
            "mem-scope-everywhere",
            "mem-scope-session",
            "mem-edit-l1",
            "mem-rm-l1",
            "mem-rm-cancel-l1",
            "mem-approve-l1",
            "mem-discard-l1",
            "mem-edit-cancel-l2",
            "mem-edit-save-l2",
        ] {
            let el = find_el(&rt, key);
            assert_eq!(el.role, "button", "`{key}` must have button role");
            let name = el
                .accessible_name
                .clone()
                .or(el.label.clone())
                .unwrap_or_default();
            assert!(
                !name.trim().is_empty(),
                "`{key}` must have non-empty accessible name"
            );
            assert!(el.focusable, "`{key}` must be keyboard focusable");
        }

        // Also check with inline error displayed
        rt.update(|s, _| {
            s.memory_ui.edit_error = Some(format!("Error: {long_word}"));
        });
        settle(&mut rt, 3.0);
        assert_no_horizontal_overflow(&rt, "memory-modal-card", "memory sheet with edit error");
    }

    #[test]
    fn b227a_keyboard_tab_focus_ring_return_and_space() {
        use crate::theme_kit::build_kit_cached_for_state;
        use rune::{Color, PaintCommand};

        fn color_close(a: Color, b: Color) -> bool {
            (a.r - b.r).abs() < 1e-3
                && (a.g - b.g).abs() < 1e-3
                && (a.b - b.b).abs() < 1e-3
                && (a.a - b.a).abs() < 1e-3
        }

        fn key_press(rt: &mut Runtime<DesktopState>, key: Key, clock: &mut f64) {
            rt.key(KeyEvent {
                key,
                mods: Mods::NONE,
            });
            *clock += 0.05;
            rt.frame(*clock);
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

        let view = MemoryView {
            owner: true,
            can_write: true,
            lessons: vec![
                sample_lesson("l1", "project", "Project rule", false),
                sample_lesson("l2", "everywhere", "Everywhere rule", false),
            ],
            limits: Some(MemoryLimits {
                project: Some(40),
                everywhere: Some(30),
                session: Some(20),
                text: Some(300),
            }),
            ..MemoryView::default()
        };
        let (st, mut rx) = memory_state("owner", view);
        let ring_color = build_kit_cached_for_state(&st).c.border_focus;
        let mut rt = run(st, VIEW);
        let _ = drain_cmds(&mut rx);

        let mut clock = 2.0;

        // 1) Tab to `mem-filter-everywhere`, verify kit focus ring, press Space -> filters to Everywhere
        let mut reached = false;
        for _ in 0..40 {
            key_press(&mut rt, Key::Tab, &mut clock);
            if rt.presented_focus_key() == Some("mem-filter-everywhere") {
                reached = true;
                break;
            }
        }
        assert!(reached, "Tab must reach mem-filter-everywhere");
        assert!(
            has_kit_focus_ring(&mut rt, clock, ring_color),
            "Tab-focused mem-filter-everywhere must paint kit focus ring"
        );
        key_press(&mut rt, Key::Text(" ".into()), &mut clock);
        settle(&mut rt, clock);
        clock += 1.2;
        assert_eq!(rt.state.memory_ui.filter, super::MemoryScopeFilter::Everywhere);
        assert!(has_key(&rt, "mem-card-l2"));
        assert!(!has_key(&rt, "mem-card-l1"));

        // 2) Tab to `mem-rm-l2`, verify kit focus ring, press Return -> arms Remove? (does not remove yet)
        reached = false;
        for _ in 0..40 {
            key_press(&mut rt, Key::Tab, &mut clock);
            if rt.presented_focus_key() == Some("mem-rm-l2") {
                reached = true;
                break;
            }
        }
        assert!(reached, "Tab must reach mem-rm-l2");
        assert!(
            has_kit_focus_ring(&mut rt, clock, ring_color),
            "Tab-focused mem-rm-l2 must paint kit focus ring"
        );
        key_press(&mut rt, Key::Enter, &mut clock);
        settle(&mut rt, clock);
        clock += 1.2;
        assert!(
            drain_cmds(&mut rx).is_empty(),
            "first Return on Remove must only arm Remove?"
        );
        assert!(rt.state.memory_ui.is_remove_armed(101, "l2"));

        // 3) Second Return on `mem-rm-l2` (now "Remove?") dispatches RemoveMemory
        key_press(&mut rt, Key::Enter, &mut clock);
        settle(&mut rt, clock);
        let cmds = drain_cmds(&mut rx);
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::App(AppAction::RemoveMemory {
                    id: 101,
                    lesson_id,
                }) if lesson_id == "l2"
            )),
            "second Return on Remove? must dispatch RemoveMemory, got: {cmds:?}"
        );
    }
}

#[cfg(test)]
mod t71_tests {
    use pp_protocol::types::{
        ClientEntry, MemoryLesson, MemoryLessonSource, MemoryProposal, MemoryView, PipStatus,
        ServerEvent,
    };
    use pp_state::{ActiveModal, AppAction};
    use rune::{Env, Runtime};
    use serde_json::json;
    use tokio::sync::mpsc;

    use crate::app_state::DesktopState;
    use crate::text_flow::check::{assert_no_horizontal_overflow, rect_of};
    use crate::worker::{BackendCommand, BackendEvent};

    const VIEW: (f32, f32) = (1280.0, 800.0);
    const NARROW_VIEW: (f32, f32) = (720.0, 600.0);

    fn run(st: DesktopState, view: (f32, f32)) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(st, crate::ui::render_root, view, Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }
        rt
    }

    fn settle(rt: &mut Runtime<DesktopState>, from: f64) {
        for step in 1..=4 {
            rt.frame(from + step as f64 * 0.25);
        }
    }

    fn click_key(rt: &mut Runtime<DesktopState>, key: &str, clock: f64) {
        let r = rect_of(rt, key);
        assert!(
            r[2] > 0.0 && r[3] > 0.0,
            "`{key}` must have non-zero rect: {r:?}"
        );
        rt.click(key);
        settle(rt, clock);
    }

    fn has_key(rt: &Runtime<DesktopState>, key: &str) -> bool {
        rt.elements()
            .into_iter()
            .any(|e| !e.exiting && e.key.as_deref() == Some(key))
    }

    fn find_el(rt: &Runtime<DesktopState>, key: &str) -> rune::ElementInfo {
        rt.elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("expected element with key `{key}`"))
    }

    fn all_texts(rt: &Runtime<DesktopState>) -> Vec<String> {
        rt.elements()
            .into_iter()
            .filter(|e| !e.exiting)
            .filter_map(|e| e.text)
            .collect()
    }

    fn drain_cmds(rx: &mut mpsc::UnboundedReceiver<BackendCommand>) -> Vec<BackendCommand> {
        let mut out = Vec::new();
        while let Ok(cmd) = rx.try_recv() {
            out.push(cmd);
        }
        out
    }

    fn make_memory_state(
        role: &str,
        user_id: &str,
        view: MemoryView,
    ) -> (DesktopState, mpsc::UnboundedReceiver<BackendCommand>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.app.user.id = user_id.to_string();
        st.app.user.role = role.to_string();
        let room = st.app.rooms.get_mut(&101).expect("demo room 101");
        room.memory = Some(view);
        st.app.active_modal = Some(ActiveModal::Memory);
        (st, rx)
    }

    #[test]
    fn t71_x165_memory_event_reloads_open_sheet_once() {
        let view = MemoryView {
            owner: true,
            can_write: true,
            lessons: vec![MemoryLesson {
                id: "l1".into(),
                text: "Initial lesson".into(),
                scope: "project".into(),
                mine: true,
                ..MemoryLesson::default()
            }],
            ..MemoryView::default()
        };
        let (mut st, mut rx) = make_memory_state("owner", "u-owner", view);
        st.app.pip_status = Some(PipStatus {
            id: 999,
            busy: false,
            ended_at: None,
        });
        let mut rt = run(st, VIEW);
        let _ = drain_cmds(&mut rx);

        // 1. MemoryChanged while sheet is open bumps memory_rev and dispatches LoadMemory once.
        rt.update(|s, _| {
            s.apply_backend_event(BackendEvent::Server(ServerEvent::MemoryChanged));
        });
        assert_eq!(rt.state.app.memory_rev, 1);

        let mut loads: Vec<(u64, bool)> = drain_cmds(&mut rx)
            .into_iter()
            .filter_map(|c| match c {
                BackendCommand::App(AppAction::LoadMemory { id, pending_all }) => {
                    Some((id, pending_all))
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            loads,
            vec![(101, false)],
            "open Memory sheet must reload once on MemoryChanged"
        );

        // 2. Rendering more frames must NOT reload again (not per frame).
        for step in 1..=6 {
            rt.frame(2.0 + step as f64 * 0.25);
        }
        let extra_loads: Vec<_> = drain_cmds(&mut rx)
            .into_iter()
            .filter(|c| matches!(c, BackendCommand::App(AppAction::LoadMemory { .. })))
            .collect();
        assert!(
            extra_loads.is_empty(),
            "subsequent frames must not dispatch LoadMemory, got: {extra_loads:?}"
        );

        // 3. In Pending (all sessions) mode, MemoryChanged reloads pending_all on PiP once.
        rt.update(|s, _| {
            s.memory_ui.pending_all = true;
            s.apply_backend_event(BackendEvent::Server(ServerEvent::MemoryChanged));
        });
        assert_eq!(rt.state.app.memory_rev, 2);
        loads = drain_cmds(&mut rx)
            .into_iter()
            .filter_map(|c| match c {
                BackendCommand::App(AppAction::LoadMemory { id, pending_all }) => {
                    Some((id, pending_all))
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            loads,
            vec![(999, true)],
            "open Pending (all) sheet must reload pending_all on PiP once"
        );

        // 4. When Memory sheet is closed (and room has no memory lesson card), no reload fires.
        rt.update(|s, _| {
            s.app.active_modal = None;
            s.apply_backend_event(BackendEvent::Server(ServerEvent::MemoryChanged));
        });
        assert_eq!(rt.state.app.memory_rev, 3);
        let closed_loads: Vec<_> = drain_cmds(&mut rx)
            .into_iter()
            .filter(|c| matches!(c, BackendCommand::App(AppAction::LoadMemory { .. })))
            .collect();
        assert!(
            closed_loads.is_empty(),
            "closed Memory sheet without lesson cards must not reload, got: {closed_loads:?}"
        );

        // 5. When active room has a memory lesson card, MemoryChanged reloads it once.
        rt.update(|s, _| {
            let room = s.app.rooms.get_mut(&101).expect("room 101");
            room.entries.insert(
                501,
                ClientEntry::ToolResult {
                    id: 501,
                    call_id: "call-mem".into(),
                    name: "memory".into(),
                    text: "Saved lesson".into(),
                    is_error: false,
                    at: None,
                    details: Some(json!({ "lesson": "l1" })),
                    clipped: None,
                    images: None,
                    partial: None,
                },
            );
            s.apply_backend_event(BackendEvent::Server(ServerEvent::MemoryChanged));
        });
        assert_eq!(rt.state.app.memory_rev, 4);
        loads = drain_cmds(&mut rx)
            .into_iter()
            .filter_map(|c| match c {
                BackendCommand::App(AppAction::LoadMemory { id, pending_all }) => {
                    Some((id, pending_all))
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            loads,
            vec![(101, false)],
            "active room with a memory lesson card must reload once on MemoryChanged"
        );
    }

    fn assert_member_permissions_scenario() {
        let view = MemoryView {
            owner: false,
            can_write: true,
            lessons: vec![
                MemoryLesson {
                    id: "l-other".into(),
                    text: "Owner's lesson".into(),
                    scope: "project".into(),
                    by: Some("u-owner".into()),
                    by_name: Some("Jordan".into()),
                    mine: false,
                    ..MemoryLesson::default()
                },
                MemoryLesson {
                    id: "l-mine".into(),
                    text: "Member's own lesson".into(),
                    scope: "project".into(),
                    by: Some("u-member".into()),
                    by_name: Some("Alex".into()),
                    mine: true,
                    ..MemoryLesson::default()
                },
            ],
            ..MemoryView::default()
        };
        let (st, _rx) = make_memory_state("member", "u-member", view);
        let rt = run(st, VIEW);

        assert!(
            !has_key(&rt, "mem-edit-l-other"),
            "member must NOT see Edit on another person's lesson"
        );
        assert!(
            !has_key(&rt, "mem-rm-l-other"),
            "member must NOT see Remove on another person's lesson"
        );
        assert!(
            has_key(&rt, "mem-edit-l-mine"),
            "member must see Edit on their own lesson"
        );
        assert!(
            has_key(&rt, "mem-rm-l-mine"),
            "member must see Remove on their own lesson"
        );

        let texts = all_texts(&rt);
        assert!(
            texts.iter().any(|t| t == "by you"),
            "lesson authored by current user must show 'by you', got: {texts:?}"
        );
        assert!(
            texts.iter().any(|t| t == "by Jordan"),
            "lesson authored by another user must show their name, got: {texts:?}"
        );
    }

    fn assert_owner_can_edit_others_scenario() {
        let view = MemoryView {
            owner: true,
            can_write: true,
            lessons: vec![MemoryLesson {
                id: "l-other".into(),
                text: "Member lesson".into(),
                scope: "project".into(),
                by: Some("u-member".into()),
                by_name: Some("Alex".into()),
                mine: false,
                ..MemoryLesson::default()
            }],
            ..MemoryView::default()
        };
        let (st, _rx) = make_memory_state("owner", "u-owner", view);
        let rt = run(st, VIEW);
        assert!(has_key(&rt, "mem-edit-l-other"));
        assert!(has_key(&rt, "mem-rm-l-other"));
    }

    #[test]
    fn t71_x166_member_sees_no_edit_on_others_lesson() {
        assert_member_permissions_scenario();
        assert_owner_can_edit_others_scenario();
    }

    fn assert_member_withdraw_scenario() {
        let view = MemoryView {
            owner: false,
            can_write: true,
            lessons: vec![
                MemoryLesson {
                    id: "l-own-prop".into(),
                    text: "Existing lesson".into(),
                    scope: "project".into(),
                    by: Some("u-member".into()),
                    by_name: Some("Alex".into()),
                    mine: true,
                    proposal: Some(MemoryProposal {
                        text: Some("Proposed cleaner wording".into()),
                        forget: None,
                        by_pi: false,
                        by_name: Some("Alex".into()),
                        mine: true,
                    }),
                    ..MemoryLesson::default()
                },
                MemoryLesson {
                    id: "l-other-prop".into(),
                    text: "Another lesson".into(),
                    scope: "project".into(),
                    by: Some("u-owner".into()),
                    by_name: Some("Jordan".into()),
                    mine: false,
                    proposal: Some(MemoryProposal {
                        text: Some("Pi suggestion".into()),
                        forget: None,
                        by_pi: true,
                        by_name: Some("Jordan".into()),
                        mine: false,
                    }),
                    ..MemoryLesson::default()
                },
            ],
            ..MemoryView::default()
        };
        let (st, mut rx) = make_memory_state("member", "u-member", view);
        let mut rt = run(st, VIEW);
        let _ = drain_cmds(&mut rx);

        assert!(
            has_key(&rt, "mem-withdraw-l-own-prop"),
            "member must see Withdraw on their own pending proposal"
        );
        let withdraw_el = find_el(&rt, "mem-withdraw-l-own-prop");
        assert_eq!(withdraw_el.role, "button");
        assert!(withdraw_el.focusable);
        assert!(
            !has_key(&rt, "mem-approve-l-own-prop"),
            "member must not see Approve"
        );
        assert!(
            !has_key(&rt, "mem-discard-l-own-prop"),
            "member must not see owner Discard"
        );
        assert!(
            !has_key(&rt, "mem-withdraw-l-other-prop"),
            "member must not see Withdraw on someone else's proposal"
        );

        click_key(&mut rt, "mem-withdraw-l-own-prop", 2.0);
        let cmds = drain_cmds(&mut rx);
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::App(AppAction::DiscardMemory {
                    id: 101,
                    lesson_id,
                    pending_all: false,
                }) if lesson_id == "l-own-prop"
            )),
            "clicking Withdraw must dispatch DiscardMemory, got: {cmds:?}"
        );
    }

    fn assert_viewer_no_withdraw_scenario() {
        let view = MemoryView {
            owner: false,
            can_write: false,
            lessons: vec![MemoryLesson {
                id: "l-v".into(),
                text: "Lesson".into(),
                scope: "project".into(),
                proposal: Some(MemoryProposal {
                    text: Some("Edit".into()),
                    mine: true,
                    ..MemoryProposal::default()
                }),
                ..MemoryLesson::default()
            }],
            ..MemoryView::default()
        };
        let (st, _rx) = make_memory_state("viewer", "u-viewer", view);
        let rt = run(st, VIEW);
        assert!(
            !has_key(&rt, "mem-withdraw-l-v"),
            "viewer must not see Withdraw"
        );
    }

    #[test]
    fn t71_x166_own_proposal_has_withdraw() {
        assert_member_withdraw_scenario();
        assert_viewer_no_withdraw_scenario();
    }

    #[test]
    fn t71_x166_from_session_link_opens_session_and_decodes_full_fields() {
        // 1. Full server payload decodes all X-166 fields; minimal payload still decodes via defaults.
        let full_json = json!({
            "project": { "name": "pi-pocket" },
            "owner": false,
            "canWrite": true,
            "limits": { "project": 40, "everywhere": 30, "session": 20, "text": 300 },
            "lessons": [{
                "id": "abc12",
                "text": "Run cargo test --workspace --locked",
                "scope": "project",
                "byPi": true,
                "by": "u-alice",
                "byName": "Alice",
                "createdAt": 1_700_000_000_000_u64,
                "updatedAt": 1_700_100_000_000_u64,
                "pending": false,
                "from": { "id": 202, "title": "Refactor auth flow" },
                "mine": true,
                "proposal": {
                    "text": "Run cargo test --workspace --locked before commit",
                    "byPi": false,
                    "byName": "Alice",
                    "mine": true
                }
            }]
        });
        let parsed: MemoryView = serde_json::from_value(full_json).expect("decode full MemoryView");
        let lesson = &parsed.lessons[0];
        assert_eq!(lesson.by.as_deref(), Some("u-alice"));
        assert_eq!(lesson.created_at, Some(1_700_000_000_000));
        assert_eq!(lesson.updated_at, Some(1_700_100_000_000));
        assert!(lesson.mine);
        assert_eq!(
            lesson.from,
            Some(MemoryLessonSource {
                id: 202,
                title: "Refactor auth flow".into(),
            })
        );
        assert!(lesson.proposal.as_ref().is_some_and(|p| p.mine));

        let minimal: MemoryLesson =
            serde_json::from_value(json!({ "id": "m1", "text": "Minimal" }))
                .expect("decode minimal lesson");
        assert!(!minimal.mine);
        assert!(minimal.by.is_none());
        assert!(minimal.from.is_none());
        assert!(minimal.created_at.is_none());
        assert!(minimal.updated_at.is_none());

        // 2. Render with `from`, `byPi` for another user, and dates; verify narrow layout and click navigation.
        let long_title =
            "Refactor_auth_flow_with_a_very_long_unbroken_session_title_0123456789_abcdefghij";
        let view = MemoryView {
            owner: true,
            can_write: true,
            lessons: vec![MemoryLesson {
                id: "l-src".into(),
                text: "Always check contract tests".into(),
                scope: "project".into(),
                by_pi: true,
                by: Some("u-alice".into()),
                by_name: Some("Alice".into()),
                created_at: Some(1_700_000_000_000),
                updated_at: Some(1_700_100_000_000),
                from: Some(MemoryLessonSource {
                    id: 202,
                    title: long_title.into(),
                }),
                mine: true,
                ..MemoryLesson::default()
            }],
            ..MemoryView::default()
        };
        let (st, mut rx) = make_memory_state("owner", "u-owner", view);
        let mut rt = run(st, NARROW_VIEW);
        let _ = drain_cmds(&mut rx);

        assert_no_horizontal_overflow(&rt, "memory-modal-card", "memory card with long from link");
        let texts = all_texts(&rt);
        assert!(
            texts.iter().any(|t| t == "by Pi for Alice"),
            "byPi for another user must show 'by Pi for Alice', got: {texts:?}"
        );
        assert!(
            texts.iter().any(|t| t.contains("2023-11-16")),
            "lesson card must render formatted updatedAt date, got: {texts:?}"
        );

        let from_btn = find_el(&rt, "mem-from-l-src");
        assert_eq!(from_btn.role, "button");
        assert!(from_btn.focusable);
        let from_name = from_btn
            .accessible_name
            .clone()
            .or(from_btn.label.clone())
            .unwrap_or_default();
        assert!(
            !from_name.trim().is_empty(),
            "from link button must have non-empty accessible name"
        );

        click_key(&mut rt, "mem-from-l-src", 2.0);
        assert_eq!(
            rt.state.app.active_modal, None,
            "clicking from link must close Memory sheet"
        );
        assert_eq!(
            rt.state.app.active_session,
            Some(202),
            "clicking from link must switch to session 202"
        );
        let cmds = drain_cmds(&mut rx);
        assert!(
            cmds.iter()
                .any(|c| matches!(c, BackendCommand::App(AppAction::SwitchSession(Some(202))))),
            "clicking from link must dispatch SwitchSession(Some(202)), got: {cmds:?}"
        );
    }
}

#[cfg(test)]
mod a11y13_tests {
    use pp_protocol::types::{
        MemoryLesson, MemoryLessonSource, MemoryLimits, MemoryProject, MemoryView,
    };
    use pp_state::{ActiveModal, ConnectionStatus};
    use rune::{A11yAuditRule, Color, Env, Key, KeyEvent, Mods, PaintCommand, Runtime};

    use super::MemoryScopeFilter;
    use crate::app_state::DesktopState;
    use crate::text_flow::check::assert_no_horizontal_overflow;
    use crate::theme_kit::build_kit_cached_for_state;
    use crate::ui::a11y_budget_tests::{Counts, View, measure_prefixes};

    fn color_close(a: Color, b: Color) -> bool {
        (a.r - b.r).abs() < 0.02
            && (a.g - b.g).abs() < 0.02
            && (a.b - b.b).abs() < 0.02
            && (a.a - b.a).abs() < 0.02
    }

    fn has_kit_focus_ring(rt: &mut Runtime<DesktopState>, clock: f64, ring_color: Color) -> bool {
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

    fn press_key(rt: &mut Runtime<DesktopState>, key: Key, clock: &mut f64) {
        rt.key(KeyEvent {
            key,
            mods: Mods::NONE,
        });
        *clock += 0.25;
        rt.frame(*clock);
    }

    fn make_populated_memory_state() -> DesktopState {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.app.server_url = "https://pocket.example.test".into();
        st.app.connection = ConnectionStatus::Connected {
            url: st.app.server_url.clone(),
        };
        st.app.user.id = "u-me".into();
        st.app.user.role = "owner".into();
        st.app.active_modal = Some(ActiveModal::Memory);
        let cid = st.app.active_session.unwrap_or(101);
        if let Some(room) = st.app.rooms.get_mut(&cid) {
            room.memory = Some(MemoryView {
                project: Some(MemoryProject {
                    name: "pi-pocket".into(),
                }),
                lessons: vec![
                    MemoryLesson {
                        id: "l-proj".into(),
                        scope: "project".into(),
                        text: "Always run cargo check before tests.".into(),
                        by: Some("u-me".into()),
                        by_name: Some("Owner".into()),
                        by_pi: false,
                        mine: true,
                        pending: false,
                        created_at: Some(1_700_000_000_000),
                        updated_at: None,
                        from: Some(MemoryLessonSource {
                            id: 202,
                            title: "Build setup".into(),
                        }),
                        project_name: Some("pi-pocket".into()),
                        proposal: None,
                    },
                    MemoryLesson {
                        id: "l-pend".into(),
                        scope: "everywhere".into(),
                        text: "Keep commit messages concise.".into(),
                        by: Some("u-other".into()),
                        by_name: Some("Alice".into()),
                        by_pi: true,
                        mine: false,
                        pending: true,
                        created_at: Some(1_700_000_000_000),
                        updated_at: None,
                        from: None,
                        project_name: None,
                        proposal: None,
                    },
                ],
                can_write: true,
                owner: true,
                pending_all: Some(false),
                limits: Some(MemoryLimits {
                    project: Some(20),
                    everywhere: Some(20),
                    session: Some(10),
                    text: Some(500),
                }),
            });
        }
        st
    }

    #[inline(never)]
    fn scenario_memory_budget_and_populated_controls() {
        let budget_counts = measure_prefixes(View::Memory, (1280.0, 800.0), &["mem-"]);

        let st = make_populated_memory_state();
        let mut rt = Runtime::new(
            st,
            crate::ui::render_root,
            (1280.0, 800.0),
            Env::new(true, 1.0),
        );
        for step in 1..=6 {
            rt.frame(f64::from(step) * 0.25);
        }

        assert_no_horizontal_overflow(&rt, "memory-modal-card", "A11Y-13 memory modal");

        let els = rt.elements();
        let audit = rt.a11y_audit();
        let expected = [
            ("mem-refresh-btn", "Refresh"),
            ("mem-filter-all", "All"),
            ("mem-filter-project", "This project"),
            ("mem-filter-everywhere", "Everywhere"),
            ("mem-filter-session", "This session"),
            ("mem-pending-all-toggle", "Pending (all sessions)"),
            ("mem-scope-project", "Project"),
            ("mem-scope-everywhere", "Everywhere"),
            ("mem-scope-session", "Session"),
            ("mem-from-l-proj", "from "),
        ];

        let mut failures: Vec<String> = Vec::new();
        for (key, visible_prefix) in expected {
            let Some(el) = els
                .iter()
                .find(|e| !e.exiting && e.key.as_deref() == Some(key))
            else {
                failures.push(format!("missing `{key}`"));
                continue;
            };
            if el.role != "button" {
                failures.push(format!("`{key}` role={:?}, expected \"button\"", el.role));
            }
            if !el.focusable {
                failures.push(format!("`{key}` is not Tab-focusable"));
            }
            if el.target[2] < 24.0 || el.target[3] < 24.0 {
                failures.push(format!(
                    "`{key}` hit target {}x{} < 24x24",
                    el.target[2], el.target[3]
                ));
            }
            let name = el
                .accessible_name
                .as_deref()
                .or(el.label.as_deref())
                .unwrap_or_default();
            if !name.starts_with(visible_prefix) {
                failures.push(format!(
                    "`{key}` name {name:?} does not start with {visible_prefix:?}"
                ));
            }
            for issue in &audit {
                if issue.key.as_deref() == Some(key)
                    && matches!(
                        issue.rule,
                        A11yAuditRule::UnnamedControl
                            | A11yAuditRule::LabelInNameMismatch
                            | A11yAuditRule::SmallTarget
                            | A11yAuditRule::FocusRoleMismatch
                    )
                {
                    failures.push(format!("`{key}` audit {issue:?}"));
                }
            }
        }

        if budget_counts != Counts::default() {
            let mem_audit: Vec<String> = audit
                .iter()
                .filter(|i| i.key.as_deref().is_some_and(|k| k.starts_with("mem-")))
                .map(|i| format!("{i:?}"))
                .collect();
            failures.push(format!(
                "View::Memory budget counts = {budget_counts:?} (expected all 0); populated mem-* audit = {mem_audit:?}"
            ));
        }

        assert!(
            failures.is_empty(),
            "AY-13 memory filter/scope a11y failures ({}):\n{}",
            failures.len(),
            failures.join("\n")
        );
    }

    #[inline(never)]
    fn scenario_memory_keyboard_navigation() {
        let st = make_populated_memory_state();
        let ring_color = build_kit_cached_for_state(&st).c.border_focus;
        let mut rt = Runtime::new(
            st,
            crate::ui::render_root,
            (1280.0, 800.0),
            Env::new(true, 1.0),
        );
        let mut clock = 0.0;
        for _ in 0..4 {
            clock += 0.25;
            rt.frame(clock);
        }

        let mut reached_filter = false;
        let mut filter_steps = 0usize;
        for step in 1..=400 {
            filter_steps = step;
            press_key(&mut rt, Key::Tab, &mut clock);
            if rt.presented_focus_key() == Some("mem-filter-project") {
                reached_filter = true;
                break;
            }
        }
        eprintln!("a11y13 memory tab to mem-filter-project: {filter_steps} steps");
        assert!(reached_filter, "AY-13: Tab must reach mem-filter-project");
        clock += 0.25;
        assert!(
            has_kit_focus_ring(&mut rt, clock, ring_color),
            "AY-13: mem-filter-project must paint kit focus ring"
        );
        press_key(&mut rt, Key::Text(" ".into()), &mut clock);
        assert_eq!(
            rt.state.memory_ui.filter,
            MemoryScopeFilter::Project,
            "AY-13: Space on mem-filter-project must activate Project filter"
        );

        let mut reached_scope = false;
        let mut scope_steps = 0usize;
        for step in 1..=400 {
            scope_steps = step;
            press_key(&mut rt, Key::Tab, &mut clock);
            if rt.presented_focus_key() == Some("mem-scope-everywhere") {
                reached_scope = true;
                break;
            }
        }
        eprintln!("a11y13 memory tab to mem-scope-everywhere: {scope_steps} steps");
        assert!(reached_scope, "AY-13: Tab must reach mem-scope-everywhere");
        clock += 0.25;
        assert!(
            has_kit_focus_ring(&mut rt, clock, ring_color),
            "AY-13: mem-scope-everywhere must paint kit focus ring"
        );
        press_key(&mut rt, Key::Enter, &mut clock);
        assert_eq!(
            rt.state.memory_scope, "everywhere",
            "AY-13: Return on mem-scope-everywhere must select everywhere scope"
        );
    }

    #[test]
    fn a11y13_memory_filter_names() {
        scenario_memory_budget_and_populated_controls();
        scenario_memory_keyboard_navigation();
    }
}
