//! Floating toast notices: compact overlay inside the main column, 3-line clamp,
//! hover pause, undo, stack clear-all, and notice link actions.

use std::path::{Path, PathBuf};

use pp_protocol::types::NoticeLink;
use pp_state::{AppAction, InspectorTab, UiNoticeAction};
use rune::{Color, Cursor, El, TextStyle, Tx, col, el, row, text};
use rune_kit::{Kit, headless};

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;
use crate::ui::sheets_settings::widgets::kit_focus_ring;

/// Formats `path` for a download notice, shortening `home` to `~` (e.g. `~/Downloads/README.md`, X-208).
pub(crate) fn format_short_path(path: &Path, home: Option<&Path>) -> String {
    if let Some(home) = home
        && !home.as_os_str().is_empty()
        && let Ok(rel) = path.strip_prefix(home)
    {
        if rel.as_os_str().is_empty() {
            return "~".to_string();
        }
        return Path::new("~").join(rel).display().to_string();
    }
    path.display().to_string()
}

/// Formats `path` for display using the current user's home directory (`HOME` / `USERPROFILE`).
pub(crate) fn short_display_path(path: &Path) -> String {
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .filter(|v| !v.is_empty())
        .map(PathBuf::from);
    format_short_path(path, home.as_deref())
}

/// Whether `message` is the "Marked N read." notice of the sidebar's "Mark all read" (P-005),
/// whose Undo puts the read marks back instead of unarchiving sessions.
pub(crate) fn is_mark_read_notice(message: &str) -> bool {
    message.starts_with("Marked ") && message.ends_with(" read.")
}

/// Whether `message` is the notice of a Dismiss of failed runs (`Dismissed “…”.`, `Dismissed N
/// failed.`), whose Undo puts the seen marks back instead of unarchiving sessions (X-160).
pub(crate) fn is_dismiss_notice(message: &str) -> bool {
    message.starts_with("Dismissed ") && message.ends_with('.')
}

/// Minimum compact width of a floating toast card (pt).
const TOAST_MIN_W: f32 = 240.0;
/// Maximum width of a floating toast card (pt).
const TOAST_MAX_W: f32 = 420.0;
/// Maximum visible body text lines before eliding with "…" and exposing full text via tooltip.
const TOAST_MAX_LINES: usize = 3;
/// Horizontal margin kept inside the main column on each side of the toast card.
const TOAST_MARGIN_X: f32 = 12.0;
/// Vertical gap below the session top bar for top-anchored alert notices.
const TOAST_TOP_GAP: f32 = 8.0;
/// Vertical gap above the composer or status bar for bottom-anchored info notices (X-209).
const TOAST_BOTTOM_GAP: f32 = 10.0;

/// Computes the fallback `(left_inset, right_inset)` of `main-pane` in window coordinates on
/// frame 0 before `rune::memo::layout("main-pane")` is populated.
fn fallback_main_insets(s: &DesktopState) -> (f32, f32) {
    // Workspace padding (8) + rail (64) + either sidebar + resize gutter (16) or single gap (6).
    let left = if s.app.sidebar_folded {
        8.0 + 64.0 + 6.0
    } else {
        let sb_w = s.sidebar_pane.width().clamp(220.0, 480.0);
        8.0 + 64.0 + sb_w + 16.0
    };
    let right = if s.app.inspector.is_open() {
        let max_w = if s.app.inspector == InspectorTab::Design {
            960.0
        } else {
            760.0
        };
        let insp_w = s.inspector_pane.width().clamp(280.0, max_w);
        8.0 + insp_w + 16.0
    } else {
        8.0
    };
    (left, right)
}

/// Computes the vertical offset of the toast overlay inside `main-pane` so it sits below the
/// session top bar title row (never covering it), matching the web's `.topbar + .notices`.
fn notice_top_offset(s: &DesktopState, main_rect: Option<[f32; 4]>) -> f32 {
    if s.workspace_board.is_none()
        && let Some(room) = s.app.active_room()
    {
        let row_key = format!("topbar-row-{}", room.header.id);
        if let Some(bottom) = rune::memo::layout_with(&row_key, |r| r[1] + r[3]) {
            return bottom + TOAST_TOP_GAP;
        }
    }

    let main_top = main_rect.map_or(8.0, |r| r[1]);
    let compat_h = if crate::ui::server_compat::server_compat_banner_text(s).is_some() {
        37.0
    } else {
        0.0
    };
    let tabs_h = if s.app.show_session_tabs && !s.app.sessions.is_empty() {
        34.0
    } else {
        0.0
    };
    if s.workspace_board.is_some() || s.app.active_room().is_some() {
        main_top + 1.0 + compat_h + tabs_h + 52.0 + TOAST_TOP_GAP
    } else {
        main_top + 1.0 + compat_h + tabs_h + 12.0
    }
}

/// Computes the distance from the bottom edge of the viewport for bottom-anchored info notices
/// inside `main-pane`, sitting cleanly above the composer (in a chat room) or above the status
/// bar (on Home and workspace boards) so an info notice never covers the top bar or Home's
/// "New session" button (X-209).
fn notice_bottom_offset(s: &DesktopState, main_rect: Option<[f32; 4]>) -> f32 {
    let viewport_h = rune::memo::layout_with("root-workspace", |r| r[1] + r[3]);
    let in_chat = s.workspace_board.is_none() && s.app.active_room().is_some();

    if in_chat
        && let (Some(vh), Some(composer_top)) = (
            viewport_h,
            rune::memo::layout_with("composer-wrap", |r| r[1]),
        )
    {
        return (vh - composer_top).max(0.0) + TOAST_BOTTOM_GAP;
    }

    if let (Some(vh), Some(status_top)) = (
        viewport_h,
        rune::memo::layout_with("status-line", |r| r[1]),
    ) {
        return (vh - status_top).max(0.0) + TOAST_BOTTOM_GAP;
    }

    if let (Some(vh), Some([_, my, _, mh])) = (viewport_h, main_rect) {
        let below_main = (vh - (my + mh)).max(0.0);
        return below_main + 1.0 + 28.0 + TOAST_BOTTOM_GAP;
    }

    if in_chat {
        8.0 + 1.0 + 28.0 + 100.0 + TOAST_BOTTOM_GAP
    } else {
        8.0 + 1.0 + 28.0 + TOAST_BOTTOM_GAP
    }
}

/// Renders the active floating toast notice inside the main column below the top bar,
/// sized to content (240..420 pt), body clamped to 3 lines with full text in its tooltip,
/// pauses auto-dismiss on hover, and matches `web/notices.js`.
pub fn render_notices(s: &DesktopState, k: &Kit) -> El {
    let front = s.app.front_notice(s.notice_hovered_id);
    let has_undo_ids = !s.undo_archive_ids.is_empty();

    if front.is_none() && !has_undo_ids {
        return el().key("notices-empty");
    }

    let t = k.ext::<PocketTokens>();
    let (notice_id, message, level_lower, is_undo, notice_link, notice_action): (
        u64,
        String,
        String,
        bool,
        Option<NoticeLink>,
        Option<UiNoticeAction>,
    ) = if let Some(n) = front {
        (
            n.id,
            n.message.clone(),
            n.level.to_ascii_lowercase(),
            n.label.as_deref() == Some("Undo")
                && has_undo_ids
                && !is_mark_read_notice(&n.message)
                && !is_dismiss_notice(&n.message),
            n.link.clone(),
            n.action.clone(),
        )
    } else {
        let count = s.undo_archive_ids.len();
        let msg = if count == 1 {
            "Archived 1 session".to_string()
        } else {
            format!("Archived {count} sessions")
        };
        (0u64, msg, "info".to_string(), true, None, None)
    };

    let is_mark_read_undo = front.is_some_and(|n| {
        n.label.as_deref() == Some("Undo") && is_mark_read_notice(&n.message)
    }) && crate::ui::sidebar::has_undo_mark_read();
    let is_dismiss_undo = front
        .is_some_and(|n| n.label.as_deref() == Some("Undo") && is_dismiss_notice(&n.message))
        && !s.undo_dismiss_seen.is_empty();
    let is_open_in_web = matches!(notice_action, Some(UiNoticeAction::OpenInWebApp { .. }))
        || front.is_some_and(|n| n.label.as_deref() == Some(crate::ext_ui::OPEN_IN_WEB_LABEL));
    let stacked_count = s.app.notices.len();
    let (accent, border, is_alert) = if level_lower.contains("err") || level_lower == "danger" {
        (t.err, t.err.alpha(0.45), true)
    } else if level_lower.contains("warn") {
        (t.warn, t.warn.alpha(0.45), true)
    } else {
        (t.brand, t.hair_strong, false)
    };

    let lead_icon = if is_alert {
        el().key("notice-lead")
            .pt(2.0)
            .child(icons::svg(&icons::ALERT, 15.0, accent))
    } else {
        el().key("notice-lead").pt(5.0).child(
            el().size(8.0, 8.0)
                .radius(t.r_round)
                .fill(accent)
                .border(2.0, accent.alpha(0.22)),
        )
    };

    let dismiss_body = kit_focus_ring(
        el().key(format!("notice-dismiss-{notice_id}"))
            .size(24.0, 24.0)
            .center()
            .radius(t.r_row)
            .fill(Color::TRANSPARENT)
            .hover_fill(t.card_raised)
            .cursor(Cursor::Pointer)
            .hit()
            .help("Dismiss notice")
            .child(icons::svg(&icons::CLOSE, 13.0, t.muted)),
        k,
    );
    let dismiss_btn = headless::Button::new(dismiss_body)
        .label("Dismiss notice")
        .press_on_return(true)
        .on_press(move |st: &mut DesktopState| {
            if notice_id != 0 {
                st.dismiss_notice_by_id(notice_id);
            } else {
                st.undo_archive_ids.clear();
            }
        })
        .build();

    let main_rect = rune::memo::layout("main-pane");
    let top_offset = notice_top_offset(s, main_rect);
    let (card_min_w, card_max_w) = if let Some([_, _, mw, _]) = main_rect {
        let avail = (mw - 2.0 - TOAST_MARGIN_X * 2.0).max(160.0);
        (TOAST_MIN_W.min(avail), TOAST_MAX_W.min(avail))
    } else {
        (TOAST_MIN_W, TOAST_MAX_W)
    };

    let mut top_row = row()
        .key(format!("notice-row-{notice_id}"))
        .min_w(0.0)
        .gap(10.0)
        .items_start()
        .child(lead_icon)
        .child(
            text(message.clone())
                .key(format!("notice-text-{notice_id}"))
                .font(TextStyle::new(13.0, 500.0).lh(18.0))
                .color(t.text)
                .grow(1.0)
                .flow()
                .max_lines(TOAST_MAX_LINES)
                .help_when_truncated(message),
        );

    if let Some(UiNoticeAction::ShowInFolder { path }) = notice_action {
        let body = kit_focus_ring(
            row()
                .key(format!("notice-show-folder-{notice_id}"))
                .min_h(24.0)
                .items_center()
                .px(8.0)
                .py(2.0)
                .radius(t.r_pill)
                .fill(t.brand_soft)
                .border(1.0, t.brand.alpha(0.48))
                .hover_fill(t.brand.alpha(0.24))
                .cursor(Cursor::Pointer)
                .hit()
                .help("Show downloaded file in folder")
                .child(text("Show in folder").font(k.ty.small_medium).color(t.brand)),
            k,
        );
        top_row = top_row.child(
            headless::Button::new(body)
                .label("Show in folder")
                .press_on_return(true)
                .on_press(move |st: &mut DesktopState, tx: &mut Tx| {
                    let result = tx.reveal_path(&path);
                    st.dismiss_notice_by_id(notice_id);
                    if let Err(err) = result {
                        st.app
                            .push_notice("error", format!("Could not open folder: {err}"));
                    }
                })
                .build(),
        );
    } else if let Some(UiNoticeAction::CopyText { text: copy_text }) = notice_action {
        let body = kit_focus_ring(
            row()
                .key(format!("notice-copy-{notice_id}"))
                .min_w(24.0)
                .min_h(24.0)
                .items_center()
                .px(8.0)
                .py(2.0)
                .radius(t.r_pill)
                .fill(t.brand_soft)
                .border(1.0, t.brand.alpha(0.48))
                .hover_fill(t.brand.alpha(0.24))
                .cursor(Cursor::Pointer)
                .hit()
                .help("Copy link to clipboard")
                .child(text("Copy").font(k.ty.small_medium).color(t.brand)),
            k,
        );
        top_row = top_row.child(
            headless::Button::new(body)
                .label("Copy")
                .press_on_return(true)
                .on_press(move |st: &mut DesktopState, tx: &mut Tx| {
                    tx.copy(copy_text.clone());
                    st.dismiss_notice_by_id(notice_id);
                    st.app.push_notice("info", "Copied link");
                })
                .build(),
        );
    } else if let Some(UiNoticeAction::RestoreWorkspace(deleted)) = notice_action {
        let body = row()
            .key("notice-undo-workspace")
            .min_w(24.0)
            .min_h(24.0)
            .center()
            .px(8.0)
            .py(2.0)
            .radius(t.r_pill)
            .fill(t.brand_soft)
            .border(1.0, t.brand.alpha(0.48))
            .hover_fill(t.brand.alpha(0.24))
            .help("Put the workspace back")
            .child(text("Undo").font(k.ty.small_medium).color(t.brand));
        top_row = top_row.child(crate::ui::sheets_settings::widgets::sheet_button(
            body,
            "Undo",
            false,
            k,
            move |st: &mut DesktopState| {
                st.send_command(crate::worker::BackendCommand::RestoreWorkspace(deleted.clone()));
                st.dismiss_notice_by_id(notice_id);
            },
        ));
    } else if is_undo {
        let body = kit_focus_ring(
            row()
                .key("notice-undo-archive")
                .min_w(24.0)
                .min_h(24.0)
                .items_center()
                .justify_center()
                .px(8.0)
                .py(2.0)
                .radius(t.r_pill)
                .fill(t.brand_soft)
                .border(1.0, t.brand.alpha(0.48))
                .hover_fill(t.brand.alpha(0.24))
                .cursor(Cursor::Pointer)
                .hit()
                .help("Restore archived session(s)")
                .child(text("Undo").font(k.ty.small_medium).color(t.brand)),
            k,
        );
        top_row = top_row.child(
            headless::Button::new(body)
                .label("Undo")
                .press_on_return(true)
                .on_press(move |st: &mut DesktopState| {
                    let ids = std::mem::take(&mut st.undo_archive_ids);
                    let restored = ids.len();
                    for id in ids {
                        st.dispatch(AppAction::UpdateSession {
                            id,
                            title: None,
                            archived: Some(false),
                        });
                    }
                    if notice_id != 0 {
                        st.dismiss_notice_by_id(notice_id);
                    }
                    if restored > 0 {
                        st.app.push_notice(
                            "info",
                            if restored == 1 {
                                "Restored 1 archived session".to_string()
                            } else {
                                format!("Restored {restored} archived sessions")
                            },
                        );
                    }
                })
                .build(),
        );
    } else if is_mark_read_undo {
        let body = kit_focus_ring(
            row()
                .key("notice-undo-mark-read")
                .min_w(24.0)
                .min_h(24.0)
                .items_center()
                .justify_center()
                .px(8.0)
                .py(2.0)
                .radius(t.r_pill)
                .fill(t.brand_soft)
                .border(1.0, t.brand.alpha(0.48))
                .hover_fill(t.brand.alpha(0.24))
                .cursor(Cursor::Pointer)
                .hit()
                .help("Mark these sessions unread again")
                .child(text("Undo").font(k.ty.small_medium).color(t.brand)),
            k,
        );
        top_row = top_row.child(
            headless::Button::new(body)
                .label("Undo")
                .press_on_return(true)
                .on_press(move |st: &mut DesktopState| {
                    crate::ui::sidebar::undo_mark_all_read(st);
                    st.dismiss_notice_by_id(notice_id);
                })
                .build(),
        );
    } else if is_dismiss_undo {
        let body = kit_focus_ring(
            row()
                .key("notice-undo-dismiss")
                .min_w(24.0)
                .min_h(24.0)
                .items_center()
                .justify_center()
                .px(8.0)
                .py(2.0)
                .radius(t.r_pill)
                .fill(t.brand_soft)
                .border(1.0, t.brand.alpha(0.48))
                .hover_fill(t.brand.alpha(0.24))
                .cursor(Cursor::Pointer)
                .hit()
                .help("Show the failed run as not seen again")
                .child(text("Undo").font(k.ty.small_medium).color(t.brand)),
            k,
        );
        top_row = top_row.child(
            headless::Button::new(body)
                .label("Undo")
                .press_on_return(true)
                .on_press(move |st: &mut DesktopState| {
                    st.undo_dismiss_failures();
                    st.dismiss_notice_by_id(notice_id);
                })
                .build(),
        );
    } else if is_open_in_web
        && crate::ui::server_compat::server_feature_available(
            s,
            crate::ui::server_compat::ServerFeature::SignInLink,
        )
    {
        let label = crate::ext_ui::OPEN_IN_WEB_LABEL;
        let body = kit_focus_ring(
            row()
                .key(format!("notice-open-web-{notice_id}"))
                .min_h(24.0)
                .items_center()
                .px(8.0)
                .py(2.0)
                .radius(t.r_pill)
                .fill(t.brand_soft)
                .border(1.0, t.brand.alpha(0.48))
                .hover_fill(t.brand.alpha(0.24))
                .cursor(Cursor::Pointer)
                .hit()
                .help("Open the web app to use these extension screens")
                .child(text(label).font(k.ty.small_medium).color(t.brand)),
            k,
        );
        top_row = top_row.child(
            headless::Button::new(body)
                .label(label)
                .press_on_return(true)
                .on_press(move |st: &mut DesktopState| {
                    crate::ext_ui::open_in_web_app(st);
                    st.dismiss_notice_by_id(notice_id);
                })
                .build(),
        );
    } else if let Some(link) = notice_link {
        let action_label = if link.sheet.as_deref() == Some("chat") {
            "Open chat"
        } else {
            "Open"
        };
        let action_help = if link.sheet.as_deref() == Some("chat") {
            "Switch to session and open Chat"
        } else {
            "Switch to linked session"
        };
        let body = kit_focus_ring(
            row()
                .key(format!("notice-link-{notice_id}"))
                .min_w(24.0)
                .min_h(24.0)
                .items_center()
                .justify_center()
                .px(8.0)
                .py(2.0)
                .radius(t.r_pill)
                .fill(t.brand_soft)
                .border(1.0, t.brand.alpha(0.48))
                .hover_fill(t.brand.alpha(0.24))
                .cursor(Cursor::Pointer)
                .hit()
                .help(action_help)
                .child(text(action_label).font(k.ty.small_medium).color(t.brand)),
            k,
        );
        top_row = top_row.child(
            headless::Button::new(body)
                .label(action_label)
                .press_on_return(true)
                .on_press(move |st: &mut DesktopState| {
                    st.open_notice_link(notice_id, link.clone());
                })
                .build(),
        );
    }

    top_row = top_row.child(dismiss_btn);

    let mut card = col()
        .key(format!("notice-{notice_id}"))
        .min_w(card_min_w)
        .max_w(card_max_w)
        .shrink()
        .min_h(40.0)
        .px(12.0)
        .py(9.0)
        .gap(6.0)
        .radius(t.r_card)
        .fill(t.panel)
        .border(1.0, border)
        .box_shadow(t.overlay_shadow(3.0))
        .hit()
        .on_hover_change(move |st: &mut DesktopState, inside: bool, tx: &mut Tx| {
            if notice_id != 0 {
                st.set_notice_hovered(notice_id, inside, tx);
            }
        })
        .child(top_row);

    if stacked_count > 1 {
        let more = stacked_count - 1;
        let clear_text = format!("+{more} more · Clear all");
        let clear_body = kit_focus_ring(
            row()
                .key("notices-clear-all")
                .min_w(24.0)
                .min_h(24.0)
                .items_center()
                .justify_center()
                .px(8.0)
                .py(2.0)
                .radius(t.r_pill)
                .fill(t.well)
                .border(1.0, t.hair)
                .hover_fill(t.card_raised)
                .cursor(Cursor::Pointer)
                .hit()
                .help("Dismiss all queued notices")
                .child(
                    text(clear_text.clone())
                        .font(TextStyle::new(11.0, 540.0).lh(14.0))
                        .color(t.muted),
                ),
            k,
        );
        let clear_btn = headless::Button::new(clear_body)
            .label(clear_text)
            .press_on_return(true)
            .on_press(|st: &mut DesktopState| {
                st.clear_all_notices();
            })
            .build();
        card = card.child(
            row()
                .key(format!("notice-footer-{notice_id}"))
                .min_w(0.0)
                .pl(18.0)
                .items_center()
                .child(clear_btn),
        );
    }

    // Info notices sit at the bottom of the main column (above the composer or status bar) so
    // they never cover the top bar, top of the transcript, or Home's "New session" button (X-209).
    // Warning and error alerts stay pinned below the top bar.
    let card = crate::ui::motion::notice(card, is_alert);
    let layer = if !is_alert {
        let bottom_offset = notice_bottom_offset(s, main_rect);
        if let Some([mx, _my, mw, _mh]) = main_rect {
            row()
                .key("notices-overlay")
                .pin(Some(mx + 1.0), None, None, Some(bottom_offset))
                .w((mw - 2.0).max(0.0))
                .px(TOAST_MARGIN_X)
                .justify_center()
                .child(card)
        } else {
            let (left_inset, right_inset) = fallback_main_insets(s);
            row()
                .key("notices-overlay")
                .pin(Some(0.0), None, Some(0.0), Some(bottom_offset))
                .pl(left_inset + 1.0 + TOAST_MARGIN_X)
                .pr(right_inset + 1.0 + TOAST_MARGIN_X)
                .justify_center()
                .child(card)
        }
    } else if let Some([mx, _my, mw, _mh]) = main_rect {
        row()
            .key("notices-overlay")
            .absolute(mx + 1.0, top_offset)
            .w((mw - 2.0).max(0.0))
            .px(TOAST_MARGIN_X)
            .justify_center()
            .child(card)
    } else {
        let (left_inset, right_inset) = fallback_main_insets(s);
        row()
            .key("notices-overlay")
            .absolute(0.0, top_offset)
            .w_full()
            .pl(left_inset + 1.0 + TOAST_MARGIN_X)
            .pr(right_inset + 1.0 + TOAST_MARGIN_X)
            .justify_center()
            .child(card)
    };
    crate::ui::motion::notice_layer(layer)
}

#[cfg(test)]
mod tests {
    use pp_protocol::types::NoticeLink;
    use pp_state::{InspectorTab, PeopleTab};
    use rune::{Env, Runtime};

    use crate::app_state::DesktopState;
    use crate::text_flow::check::{assert_no_horizontal_overflow, rect_of};

    fn run(st: DesktopState, viewport: (f32, f32)) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(st, crate::ui::render_root, viewport, Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }
        rt
    }

    fn chat_with_notice(level: &str, message: &str) -> (DesktopState, u64) {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.push_notice(level, message);
        let id = st.app.notices.last().expect("pushed notice").id;
        (st, id)
    }

    #[test]
    fn t04_l035_toast_inside_main_column_below_topbar_and_compact() {
        for viewport in [(1280.0, 800.0), (900.0, 700.0)] {
            let (st, id) = chat_with_notice("info", "Copied reply");
            let room_id = st.app.active_session.expect("active demo room");
            let rt = run(st, viewport);

            let main = rect_of(&rt, "main-pane");
            let title = rect_of(&rt, &format!("topbar-title-line-{room_id}"));
            let toast = rect_of(&rt, &format!("notice-{id}"));

            assert!(
                toast[0] >= main[0] - 0.5 && toast[0] + toast[2] <= main[0] + main[2] + 0.5,
                "{viewport:?}: toast {toast:?} must stay inside main-pane {main:?}"
            );
            assert!(
                toast[1] >= title[1] + title[3] - 0.5,
                "{viewport:?}: toast {toast:?} must not cover topbar title {title:?}"
            );
            assert!(
                toast[2] < 420.0,
                "{viewport:?}: toast width ({}) must be under 420 pt for \"Copied reply\"",
                toast[2]
            );
            assert!(
                toast[2] >= 239.0 && toast[2] <= 280.0,
                "{viewport:?}: toast width ({}) should size compactly near 240 pt for \"Copied reply\"",
                toast[2]
            );
            let main_center_x = main[0] + main[2] * 0.5;
            let toast_center_x = toast[0] + toast[2] * 0.5;
            assert!(
                (toast_center_x - main_center_x).abs() <= 2.0,
                "{viewport:?}: toast must be centered inside main-pane (toast_cx={toast_center_x}, main_cx={main_center_x})"
            );
            assert_no_horizontal_overflow(&rt, "notices-overlay", &format!("toast {viewport:?}"));
        }

        // Also stays inside main-pane when sidebar is folded or inspector is docked open.
        for (folded, inspector) in [(true, InspectorTab::None), (false, InspectorTab::Files)] {
            let (mut st, id) = chat_with_notice("info", "Copied reply");
            st.app.sidebar_folded = folded;
            st.app.inspector = inspector;
            let rt = run(st, (1280.0, 800.0));
            let main = rect_of(&rt, "main-pane");
            let toast = rect_of(&rt, &format!("notice-{id}"));
            assert!(
                toast[0] >= main[0] - 0.5 && toast[0] + toast[2] <= main[0] + main[2] + 0.5,
                "folded={folded} inspector={inspector:?}: toast {toast:?} must stay inside main-pane {main:?}"
            );
            assert_no_horizontal_overflow(
                &rt,
                "notices-overlay",
                &format!("folded={folded} inspector={inspector:?}"),
            );
        }
    }

    #[test]
    fn t04_l035_long_2000_char_notice_clamps_to_at_most_3_lines() {
        let long_msg = "Diagnostics detail for failed session synchronization: ".repeat(38);
        assert!(long_msg.len() >= 2000);

        for viewport in [(1280.0, 800.0), (900.0, 700.0)] {
            let (st, id) = chat_with_notice("error", &long_msg);
            let rt = run(st, viewport);

            let main = rect_of(&rt, "main-pane");
            let toast = rect_of(&rt, &format!("notice-{id}"));
            let body = rect_of(&rt, &format!("notice-text-{id}"));

            assert!(
                toast[0] >= main[0] - 0.5 && toast[0] + toast[2] <= main[0] + main[2] + 0.5,
                "{viewport:?}: long toast {toast:?} must stay inside main-pane {main:?}"
            );
            assert!(
                toast[2] <= 420.5,
                "{viewport:?}: long toast width ({}) must be capped at 420 pt",
                toast[2]
            );
            // Line height is 18.0 pt; 3 lines max => <= 58.0 pt (with rounding tolerance).
            assert!(
                body[3] <= 58.0,
                "{viewport:?}: 2000-char notice text must clamp to <= 3 lines (h={})",
                body[3]
            );
            assert_no_horizontal_overflow(&rt, "notices-overlay", &format!("long {viewport:?}"));
        }
    }

    #[test]
    fn t04_l036_stacked_notices_show_labeled_clear_all_button() {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.push_notice("info", "First queued notice");
        st.app.push_notice("info", "Second queued notice");
        st.app.push_notice("info", "Third queued notice");
        let mut rt = run(st, (1280.0, 800.0));

        let clear_label_present = rt.elements().iter().any(|e| {
            !e.exiting
                && e.text
                    .as_deref()
                    .is_some_and(|txt| txt.contains("+2 more") && txt.contains("Clear all"))
        });
        assert!(
            clear_label_present,
            "stacked notices must show a labeled \"+2 more · Clear all\" button"
        );
        assert_no_horizontal_overflow(&rt, "notices-overlay", "stacked clear-all");

        rt.click("notices-clear-all");
        rt.frame(2.5);
        assert!(
            rt.state.app.notices.is_empty(),
            "clicking Clear all must empty the notice queue"
        );
    }

    #[test]
    fn t04_st22_toast_link_button_switches_session_and_opens_chat() {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        let target_id = st
            .app
            .sessions
            .iter()
            .map(|s| s.id)
            .find(|id| Some(*id) != st.app.active_session)
            .expect("second demo session");
        st.app.inspector = InspectorTab::None;
        st.app.push_server_notice(
            "info",
            "Ada mentioned you in Billing Webhook",
            Some(NoticeLink {
                conversation_id: target_id,
                sheet: Some("chat".into()),
            }),
        );
        let id = st.app.notices.last().expect("linked notice").id;

        let mut rt = run(st, (1280.0, 800.0));
        let btn_key = format!("notice-link-{id}");
        assert_no_horizontal_overflow(&rt, "notices-overlay", "linked notice");

        rt.click(&btn_key);
        rt.frame(2.5);

        assert_eq!(rt.state.app.active_session, Some(target_id));
        assert_eq!(rt.state.app.inspector, InspectorTab::People);
        assert_eq!(rt.state.app.people_tab, PeopleTab::Chat);
        assert!(rt.state.app.notices.is_empty());
    }

    /// X-80: the unsupported-extension notice draws "Open in web app"; a press opens the web
    /// app and dismisses the notice.
    #[test]
    fn t19_x80_open_in_web_button_opens_web_app_and_dismisses() {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.app.push_action_notice(
            "info",
            "Fancy Board, Other Board, and Third Board add screens that the desktop app cannot \
             show. Open the web app to use them.",
            crate::ext_ui::OPEN_IN_WEB_LABEL,
        );
        let id = st.app.notices.last().expect("action notice").id;

        let mut rt = run(st, (900.0, 700.0));
        let btn_key = format!("notice-open-web-{id}");
        let btn = rect_of(&rt, &btn_key);
        let toast = rect_of(&rt, &format!("notice-{id}"));
        assert!(
            btn[0] >= toast[0] && btn[0] + btn[2] <= toast[0] + toast[2] + 0.5,
            "button {btn:?} inside toast {toast:?}"
        );
        assert_no_horizontal_overflow(&rt, "notices-overlay", "open-in-web notice");

        rt.click(&btn_key);
        rt.frame(2.5);
        let mut cmds = Vec::new();
        while let Ok(cmd) = rx.try_recv() {
            cmds.push(cmd);
        }
        assert!(
            cmds.iter()
                .any(|c| matches!(c, crate::worker::BackendCommand::OpenInWebApp { .. })),
            "{cmds:?}"
        );
        assert!(rt.state.app.notices.iter().all(|n| n.id != id));
    }

    fn t91_hello_ev(
        connection: &str,
        ui: Vec<pp_protocol::types::ExtensionUiModuleInfo>,
    ) -> crate::worker::BackendEvent {
        crate::worker::BackendEvent::Server(pp_protocol::ServerEvent::Hello(Box::new(
            pp_protocol::types::HelloPayload {
                connection: connection.into(),
                user: pp_protocol::types::UserInfo::default(),
                users: Vec::new(),
                models: Vec::new(),
                guard: pp_protocol::types::GuardStatus::default(),
                server: pp_protocol::types::ServerMeta {
                    ui,
                    ..Default::default()
                },
                folder_favorites: Vec::new(),
                themes: Vec::new(),
                workspaces: None,
            },
        )))
    }

    fn t91_ext_info(module: &str, title: &str) -> pp_protocol::types::ExtensionUiModuleInfo {
        pp_protocol::types::ExtensionUiModuleInfo {
            module: module.into(),
            title: title.into(),
            url: format!("/x/{module}/1/index.js"),
            tools: Vec::new(),
        }
    }

    #[inline(never)]
    fn t91_launch_and_dismiss(
        origin: &str,
        ui: Vec<pp_protocol::types::ExtensionUiModuleInfo>,
        prefs_path: &std::path::Path,
    ) {
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, false);
        st.app.server_url = origin.into();
        st.apply_backend_event(t91_hello_ev("conn-1", ui));
        let id = st
            .app
            .notices
            .iter()
            .find(|n| n.label.as_deref() == Some(crate::ext_ui::OPEN_IN_WEB_LABEL))
            .expect("first launch must show extension notice")
            .id;
        st.dismiss_notice_by_id(id);
        st.to_local_prefs()
            .save_to(prefs_path)
            .expect("save prefs after dismiss");
    }

    #[inline(never)]
    fn t91_restart_and_hello(
        origin: &str,
        ui: Vec<pp_protocol::types::ExtensionUiModuleInfo>,
        prefs_path: &std::path::Path,
    ) -> Vec<String> {
        let origin = origin.to_string();
        let prefs_path = prefs_path.to_path_buf();
        std::thread::spawn(move || {
            let loaded = pp_state::LocalPrefs::load_from(&prefs_path);
            let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
            let mut st = DesktopState::new_with_demo(Some(tx), None, false);
            st.hydrate_from_prefs(loaded);
            st.app.server_url = origin;
            st.apply_backend_event(t91_hello_ev("conn-2", ui));
            st.app
                .notices
                .iter()
                .filter(|n| n.label.as_deref() == Some(crate::ext_ui::OPEN_IN_WEB_LABEL))
                .map(|n| n.message.clone())
                .collect()
        })
        .join()
        .expect("restart thread")
    }

    #[test]
    fn t91_x209_dismissed_extension_notice_does_not_return_after_restart() {
        let dir = std::env::temp_dir().join(format!("ppd-t91-x209-{}", uuid::Uuid::new_v4()));
        let prefs_path = dir.join("prefs.json");
        let ui = vec![t91_ext_info("t91-classifier", "Classifier Hub")];

        t91_launch_and_dismiss("http://127.0.0.1:8787", ui.clone(), &prefs_path);

        let same_server = t91_restart_and_hello("http://127.0.0.1:8787", ui.clone(), &prefs_path);
        assert!(
            same_server.is_empty(),
            "dismissed extension notice must not return after restart on the same server: {same_server:?}"
        );

        let other_server = t91_restart_and_hello("http://127.0.0.1:9999", ui, &prefs_path);
        assert_eq!(
            other_server.len(),
            1,
            "another server must still show its own start-up notice: {other_server:?}"
        );
        assert!(other_server[0].contains("Classifier Hub"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn t91_x209_new_module_still_notifies() {
        let dir = std::env::temp_dir().join(format!("ppd-t91-x209-new-{}", uuid::Uuid::new_v4()));
        let prefs_path = dir.join("prefs.json");
        let first = vec![t91_ext_info("t91-alpha", "Alpha Screens")];
        let later = vec![
            t91_ext_info("t91-alpha", "Alpha Screens"),
            t91_ext_info("t91-beta", "Beta Screens"),
        ];

        t91_launch_and_dismiss("http://127.0.0.1:8787", first, &prefs_path);

        let notices = t91_restart_and_hello("http://127.0.0.1:8787", later, &prefs_path);
        assert_eq!(
            notices.len(),
            1,
            "new module must notify once after restart: {notices:?}"
        );
        assert!(
            notices[0].contains("Beta Screens"),
            "notice must name the new module: {:?}",
            notices[0]
        );
        assert!(
            !notices[0].contains("Alpha Screens"),
            "notice must not re-name the already dismissed module: {:?}",
            notices[0]
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[inline(never)]
    fn t91_check_home_notice_rects(viewport: (f32, f32)) {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("home");
        st.app.push_action_notice(
            "info",
            "Classifier Hub adds screens that the desktop app cannot show. Open the web app to use them.",
            crate::ext_ui::OPEN_IN_WEB_LABEL,
        );
        let id = st.app.notices.last().expect("pushed notice").id;
        let rt = run(st, viewport);

        let main = rect_of(&rt, "main-pane");
        let new_btn = rect_of(&rt, "home-act-new");
        let status = rect_of(&rt, "status-line");
        let toast = rect_of(&rt, &format!("notice-{id}"));

        let overlaps_x = toast[0] < new_btn[0] + new_btn[2] && toast[0] + toast[2] > new_btn[0];
        let overlaps_y = toast[1] < new_btn[1] + new_btn[3] && toast[1] + toast[3] > new_btn[1];
        assert!(
            !(overlaps_x && overlaps_y),
            "{viewport:?}: info notice {toast:?} must not cover Home New session button {new_btn:?}"
        );
        assert!(
            toast[1] >= new_btn[1] + new_btn[3],
            "{viewport:?}: info notice {toast:?} should sit below Home New session button {new_btn:?}"
        );
        assert!(
            toast[0] >= main[0] - 0.5 && toast[0] + toast[2] <= main[0] + main[2] + 0.5,
            "{viewport:?}: info notice {toast:?} must stay inside main-pane {main:?}"
        );
        assert!(
            toast[1] + toast[3] <= status[1] + 0.5,
            "{viewport:?}: info notice {toast:?} must stay above status-line {status:?}"
        );
        assert_no_horizontal_overflow(&rt, "notices-overlay", &format!("home notice {viewport:?}"));
    }

    #[inline(never)]
    fn t91_check_chat_notice_rects(viewport: (f32, f32)) {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        let room_id = st.app.active_session.expect("active demo room");
        st.app.push_action_notice(
            "info",
            "Classifier Hub adds screens that the desktop app cannot show. Open the web app to use them.",
            crate::ext_ui::OPEN_IN_WEB_LABEL,
        );
        let id = st.app.notices.last().expect("pushed notice").id;
        let rt = run(st, viewport);

        let main = rect_of(&rt, "main-pane");
        let topbar = rect_of(&rt, &format!("topbar-row-{room_id}"));
        let composer = rect_of(&rt, "composer-wrap");
        let toast = rect_of(&rt, &format!("notice-{id}"));

        assert!(
            toast[0] >= main[0] - 0.5 && toast[0] + toast[2] <= main[0] + main[2] + 0.5,
            "{viewport:?}: chat info notice {toast:?} must stay inside main-pane {main:?}"
        );
        assert!(
            toast[1] >= topbar[1] + topbar[3] + 100.0,
            "{viewport:?}: chat info notice {toast:?} must sit near the bottom, not over topbar/top transcript {topbar:?}"
        );
        assert!(
            toast[1] + toast[3] <= composer[1] + 0.5,
            "{viewport:?}: chat info notice {toast:?} must sit above composer {composer:?}"
        );
        assert_no_horizontal_overflow(&rt, "notices-overlay", &format!("chat notice {viewport:?}"));
    }

    #[test]
    fn t91_x209_notice_does_not_cover_new_session_at_800x600() {
        t91_check_home_notice_rects((800.0, 600.0));
        t91_check_home_notice_rects((1280.0, 800.0));
        t91_check_chat_notice_rects((1280.0, 800.0));
    }

    #[test]
    fn t91_x208_download_notice_short_path_and_show_in_folder() {
        use std::collections::HashMap;
        use std::sync::{Arc, Mutex};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let rt_io = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio runtime");

        let dir = std::env::temp_dir().join(format!("ppd-t91-x208-{}", uuid::Uuid::new_v4()));
        let dest = dir.join("README.md");

        let (origin, backend_events, server_events) = rt_io.block_on(async {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
                .await
                .expect("bind mock server");
            let addr = listener.local_addr().expect("local addr");
            let origin = format!("http://{addr}");

            let server = tokio::spawn(async move {
                let (mut sock, _) = listener.accept().await.expect("accept");
                let mut buf = vec![0u8; 4096];
                let _ = sock.read(&mut buf).await.expect("read");
                let body = b"hello download\n";
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                sock.write_all(resp.as_bytes()).await.expect("write hdr");
                sock.write_all(body).await.expect("write body");
            });

            let client =
                pp_protocol::PocketClient::new(origin.clone(), "test-token").expect("client");
            let bg = Arc::new(Mutex::new(HashMap::new()));
            let bev: Arc<Mutex<Vec<crate::worker::BackendEvent>>> =
                Arc::new(Mutex::new(Vec::new()));
            let sev: Arc<Mutex<Vec<pp_protocol::ServerEvent>>> = Arc::new(Mutex::new(Vec::new()));
            let bev_cb = bev.clone();
            let emit: Arc<dyn Fn(crate::worker::BackendEvent) + Send + Sync> =
                Arc::new(move |ev| bev_cb.lock().unwrap().push(ev));
            let sev_cb = sev.clone();
            let emit_srv: Arc<dyn Fn(pp_protocol::ServerEvent) + Send + Sync> =
                Arc::new(move |ev| sev_cb.lock().unwrap().push(ev));

            crate::worker::dispatch::execute_command(
                client,
                None,
                0,
                bg,
                crate::worker::BackendCommand::DownloadSessionFile {
                    conv_id: 7,
                    path: "README.md".into(),
                    dest: dest.clone(),
                },
                &emit,
                &emit_srv,
            )
            .await;
            server.await.expect("mock server done");

            let bev = std::mem::take(&mut *bev.lock().unwrap());
            let sev = std::mem::take(&mut *sev.lock().unwrap());
            (origin, bev, sev)
        });

        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.app.server_url = origin.clone();
        for ev in server_events {
            st.apply_backend_event(crate::worker::BackendEvent::Server(ev));
        }
        for ev in backend_events {
            st.apply_backend_event(ev);
        }

        let notice = st
            .app
            .notices
            .last()
            .expect("download must produce a Saved notice");
        assert!(
            notice.message.starts_with("Saved to "),
            "unexpected download notice message: {:?}",
            notice.message
        );
        assert!(
            notice.label.is_none(),
            "Show in folder must use UiNoticeAction enum, not label: {:?}",
            notice.label
        );
        assert_eq!(
            notice.action,
            Some(pp_state::UiNoticeAction::ShowInFolder { path: dest.clone() })
        );
        let id = notice.id;

        let mut rt = run(st, (1280.0, 800.0));
        let btn_key = format!("notice-show-folder-{id}");
        let has_btn = rt
            .elements()
            .iter()
            .any(|e| !e.exiting && e.key.as_deref() == Some(btn_key.as_str()));
        assert!(
            has_btn,
            "download notice must render a Show in folder button ({btn_key})"
        );
        let a11y_issues: Vec<_> = rt
            .a11y_audit()
            .into_iter()
            .filter(|issue| issue.key.as_deref() == Some(btn_key.as_str()))
            .collect();
        assert!(
            a11y_issues.is_empty(),
            "Show in folder button must pass a11y audit: {a11y_issues:#?}"
        );
        assert_no_horizontal_overflow(&rt, "notices-overlay", "download notice");

        rt.click(&btn_key);
        rt.frame(2.5);
        let reqs = rt.take_path_requests();
        assert_eq!(
            reqs,
            vec![rune::PathRequest {
                path: dest.clone(),
                action: rune::PathAction::Reveal,
            }],
            "Show in folder must request revealing the downloaded file"
        );
        assert!(
            rt.state.app.notices.iter().all(|n| n.id != id),
            "clicking Show in folder must dismiss the notice"
        );

        // Short path helper replaces home directory with ~ and respects component boundaries.
        let home_alice = std::path::Path::new("/home/alice");
        assert_eq!(
            super::format_short_path(
                &home_alice.join("Downloads").join("README.md"),
                Some(home_alice),
            ),
            std::path::Path::new("~")
                .join("Downloads")
                .join("README.md")
                .display()
                .to_string()
        );
        assert_eq!(
            super::format_short_path(
                std::path::Path::new("/home/alice2/Downloads/README.md"),
                Some(home_alice),
            ),
            "/home/alice2/Downloads/README.md"
        );
        assert_eq!(
            super::format_short_path(
                std::path::Path::new("/tmp/other.txt"),
                Some(home_alice),
            ),
            "/tmp/other.txt"
        );

        // With HOME set, a download under ~/Downloads formats as "Saved to ~/Downloads/<name>"
        // and a stale server_origin is dropped.
        if let Some(home) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
            let dl_path = std::path::PathBuf::from(home)
                .join("Downloads")
                .join("report.pdf");
            rt.state
                .apply_backend_event(crate::worker::BackendEvent::FileDownloaded {
                    dest: dl_path.clone(),
                    server_origin: Some("http://127.0.0.1:9999".into()),
                });
            assert!(
                rt.state.app.notices.is_empty(),
                "stale server_origin download notice must be dropped"
            );

            rt.state
                .apply_backend_event(crate::worker::BackendEvent::FileDownloaded {
                    dest: dl_path.clone(),
                    server_origin: Some(origin),
                });
            let short_notice = rt.state.app.notices.last().expect("short path notice");
            let expected_short = std::path::Path::new("~")
                .join("Downloads")
                .join("report.pdf")
                .display()
                .to_string();
            assert_eq!(short_notice.message, format!("Saved to {expected_short}"));
            assert_eq!(
                short_notice.action,
                Some(pp_state::UiNoticeAction::ShowInFolder { path: dl_path })
            );
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn t111_x249_artifact_notice_short_path_and_show_in_folder() {
        use std::collections::HashMap;
        use std::sync::{Arc, Mutex};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let rt_io = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio runtime");

        let dir = std::env::temp_dir().join(format!("ppd-t111-x249-{}", uuid::Uuid::new_v4()));
        let expected_path = dir.join("my-chart-v2.html");

        let (origin, backend_events, server_events) = rt_io.block_on(async {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
                .await
                .expect("bind mock server");
            let addr = listener.local_addr().expect("local addr");
            let origin = format!("http://{addr}");

            let server = tokio::spawn(async move {
                let (mut sock, _) = listener.accept().await.expect("accept");
                let mut buf = vec![0u8; 4096];
                let _ = sock.read(&mut buf).await.expect("read");
                let body = b"<h1>Chart v2</h1>";
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                sock.write_all(resp.as_bytes()).await.expect("write hdr");
                sock.write_all(body).await.expect("write body");
            });

            let client =
                pp_protocol::PocketClient::new(origin.clone(), "test-token").expect("client");
            let bg = Arc::new(Mutex::new(HashMap::new()));
            let bev: Arc<Mutex<Vec<crate::worker::BackendEvent>>> =
                Arc::new(Mutex::new(Vec::new()));
            let sev: Arc<Mutex<Vec<pp_protocol::ServerEvent>>> = Arc::new(Mutex::new(Vec::new()));
            let bev_cb = bev.clone();
            let emit: Arc<dyn Fn(crate::worker::BackendEvent) + Send + Sync> =
                Arc::new(move |ev| bev_cb.lock().unwrap().push(ev));
            let sev_cb = sev.clone();
            let emit_srv: Arc<dyn Fn(pp_protocol::ServerEvent) + Send + Sync> =
                Arc::new(move |ev| sev_cb.lock().unwrap().push(ev));

            crate::worker::dispatch::execute_command(
                client,
                None,
                0,
                bg,
                crate::worker::BackendCommand::DownloadArtifact {
                    conv_id: 7,
                    artifact_id: "my chart".into(),
                    artifact_type: "html".into(),
                    version: Some(2),
                    dest_dir: Some(dir.clone()),
                },
                &emit,
                &emit_srv,
            )
            .await;
            server.await.expect("mock server done");

            let bev = std::mem::take(&mut *bev.lock().unwrap());
            let sev = std::mem::take(&mut *sev.lock().unwrap());
            (origin, bev, sev)
        });

        assert!(
            backend_events.iter().any(|ev| matches!(
                ev,
                crate::worker::BackendEvent::FileDownloaded {
                    dest,
                    server_origin: Some(_),
                } if dest == &expected_path
            )),
            "X-249: DownloadArtifact must emit BackendEvent::FileDownloaded with saved path and origin: backend={backend_events:?}, server={server_events:?}"
        );
        assert!(
            !server_events
                .iter()
                .any(|ev| matches!(ev, pp_protocol::ServerEvent::Notice(_))),
            "X-249: DownloadArtifact must not emit a raw ServerEvent::Notice: {server_events:?}"
        );

        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.app.server_url = origin.clone();
        for ev in server_events {
            st.apply_backend_event(crate::worker::BackendEvent::Server(ev));
        }
        for ev in backend_events {
            st.apply_backend_event(ev);
        }

        let notice = st
            .app
            .notices
            .last()
            .expect("artifact download must produce a Saved notice");
        let expected_short = super::short_display_path(&expected_path);
        assert_eq!(
            notice.message,
            format!("Saved to {expected_short}"),
            "X-249: artifact download notice must use short path format"
        );
        assert!(
            notice.label.is_none(),
            "X-249: Show in folder must use UiNoticeAction enum, not label: {:?}",
            notice.label
        );
        assert_eq!(
            notice.action,
            Some(pp_state::UiNoticeAction::ShowInFolder {
                path: expected_path.clone(),
            })
        );
        let id = notice.id;

        let mut rt = run(st, (1280.0, 800.0));
        let btn_key = format!("notice-show-folder-{id}");
        let has_btn = rt
            .elements()
            .iter()
            .any(|e| !e.exiting && e.key.as_deref() == Some(btn_key.as_str()));
        assert!(
            has_btn,
            "X-249: artifact download notice must render a Show in folder button ({btn_key})"
        );
        let a11y_issues: Vec<_> = rt
            .a11y_audit()
            .into_iter()
            .filter(|issue| issue.key.as_deref() == Some(btn_key.as_str()))
            .collect();
        assert!(
            a11y_issues.is_empty(),
            "X-249: Show in folder button must pass a11y audit: {a11y_issues:#?}"
        );
        assert_no_horizontal_overflow(&rt, "notices-overlay", "artifact download notice");

        rt.click(&btn_key);
        rt.frame(2.5);
        let reqs = rt.take_path_requests();
        assert_eq!(
            reqs,
            vec![rune::PathRequest {
                path: expected_path.clone(),
                action: rune::PathAction::Reveal,
            }],
            "X-249: Show in folder must reveal the saved artifact"
        );
        assert!(
            rt.state.app.notices.iter().all(|n| n.id != id),
            "X-249: clicking Show in folder must dismiss the notice"
        );

        // A download under HOME formats with ~/ and drops a stale server_origin.
        if let Some(home) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
            let dl_path = std::path::PathBuf::from(home)
                .join("Downloads")
                .join("my-chart-v2.html");
            rt.state
                .apply_backend_event(crate::worker::BackendEvent::FileDownloaded {
                    dest: dl_path.clone(),
                    server_origin: Some("http://127.0.0.1:9999".into()),
                });
            assert!(
                rt.state.app.notices.is_empty(),
                "X-249: stale server_origin artifact notice must be dropped"
            );

            rt.state
                .apply_backend_event(crate::worker::BackendEvent::FileDownloaded {
                    dest: dl_path.clone(),
                    server_origin: Some(origin),
                });
            let short_notice = rt.state.app.notices.last().expect("short path notice");
            let expected_short = std::path::Path::new("~")
                .join("Downloads")
                .join("my-chart-v2.html")
                .display()
                .to_string();
            assert_eq!(short_notice.message, format!("Saved to {expected_short}"));
            assert_eq!(
                short_notice.action,
                Some(pp_state::UiNoticeAction::ShowInFolder { path: dl_path })
            );
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    fn t111_color_close(a: rune::Color, b: rune::Color) -> bool {
        (a.r - b.r).abs() < 1e-3
            && (a.g - b.g).abs() < 1e-3
            && (a.b - b.b).abs() < 1e-3
            && (a.a - b.a).abs() < 1e-3
    }

    fn t111_has_kit_focus_ring(
        rt: &mut Runtime<DesktopState>,
        clock: &mut f64,
        ring_color: rune::Color,
    ) -> bool {
        *clock += 0.005;
        let snap = rt.frame_snapshot(*clock);
        snap.snapshot.commands.iter().any(|cmd| {
            matches!(
                cmd,
                rune::PaintCommand::Outline {
                    width,
                    color,
                    ..
                } if *width > 0.0 && t111_color_close(*color, ring_color)
            )
        })
    }

    fn t111_tab_until_focused(
        rt: &mut Runtime<DesktopState>,
        target_key: &str,
        clock: &mut f64,
    ) -> bool {
        for _ in 0..240 {
            rt.key(rune::KeyEvent {
                key: rune::Key::Tab,
                mods: rune::Mods::NONE,
            });
            *clock += 0.005;
            rt.frame(*clock);
            if rt.presented_focus_key() == Some(target_key) {
                return true;
            }
        }
        false
    }

    fn t111_assert_button_tab_stop_24pt(
        rt: &mut Runtime<DesktopState>,
        key: &str,
        expected_name_substr: &str,
        ring_color: rune::Color,
        clock: &mut f64,
    ) {
        let info = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("X-250: expected notice button `{key}`"));
        assert_eq!(info.role, "button", "X-250: `{key}` must have role button");
        assert!(
            info.focusable,
            "X-250: `{key}` must be focusable (a Tab stop)"
        );
        let name = info.accessible_name.or(info.label).unwrap_or_default();
        assert!(
            name.contains(expected_name_substr),
            "X-250: `{key}` accessible name {name:?} must contain {expected_name_substr:?}"
        );
        let rect = rect_of(rt, key);
        assert!(
            rect[2] >= 23.9 && rect[3] >= 23.9,
            "X-250: `{key}` must be at least 24x24 pt, got {rect:?}"
        );
        let a11y_issues: Vec<_> = rt
            .a11y_audit()
            .into_iter()
            .filter(|issue| issue.key.as_deref() == Some(key))
            .collect();
        assert!(
            a11y_issues.is_empty(),
            "X-250: `{key}` must pass a11y audit: {a11y_issues:#?}"
        );
        assert!(
            t111_tab_until_focused(rt, key, clock),
            "X-250: Tab must reach `{key}`"
        );
        assert!(
            t111_has_kit_focus_ring(rt, clock, ring_color),
            "X-250: `{key}` must draw the kit focus ring when focused"
        );
    }

    #[inline(never)]
    fn t111_x250_check_dismiss_and_clear_all() {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.push_notice("info", "First queued notice");
        st.app.push_notice("info", "Second queued notice");
        let id = st.app.front_notice(None).expect("front notice").id;
        let ring_color = crate::theme_kit::build_kit_cached_for_state(&st).c.border_focus;

        let mut rt = run(st, (1280.0, 800.0));
        let mut clock = 2.0;
        let dismiss_key = format!("notice-dismiss-{id}");

        t111_assert_button_tab_stop_24pt(&mut rt, &dismiss_key, "Dismiss notice", ring_color, &mut clock);
        t111_assert_button_tab_stop_24pt(&mut rt, "notices-clear-all", "Clear all", ring_color, &mut clock);
        assert_no_horizontal_overflow(&rt, "notices-overlay", "X-250 dismiss + clear-all");

        // Enter on focused notices-clear-all clears all notices.
        rt.key(rune::KeyEvent {
            key: rune::Key::Enter,
            mods: rune::Mods::NONE,
        });
        clock += 0.01;
        rt.frame(clock);
        assert!(
            rt.state.app.notices.is_empty(),
            "X-250: Enter on notices-clear-all must clear all notices"
        );
    }

    #[inline(never)]
    fn t111_x250_check_dismiss_keyboard_activate() {
        let (st, id) = chat_with_notice("info", "Press Enter to dismiss");
        let ring_color = crate::theme_kit::build_kit_cached_for_state(&st).c.border_focus;

        let mut rt = run(st, (1280.0, 800.0));
        let mut clock = 2.0;
        let dismiss_key = format!("notice-dismiss-{id}");

        t111_assert_button_tab_stop_24pt(&mut rt, &dismiss_key, "Dismiss notice", ring_color, &mut clock);
        rt.key(rune::KeyEvent {
            key: rune::Key::Enter,
            mods: rune::Mods::NONE,
        });
        clock += 0.01;
        rt.frame(clock);
        assert!(
            rt.state.app.notices.is_empty(),
            "X-250: Enter on notice-dismiss must dismiss the notice"
        );
    }

    #[inline(never)]
    fn t111_x250_check_undo_archive() {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.record_undo_archive(vec![101]);
        let ring_color = crate::theme_kit::build_kit_cached_for_state(&st).c.border_focus;

        let mut rt = run(st, (1280.0, 800.0));
        let mut clock = 2.0;

        t111_assert_button_tab_stop_24pt(&mut rt, "notice-undo-archive", "Undo", ring_color, &mut clock);
        assert_no_horizontal_overflow(&rt, "notices-overlay", "X-250 undo-archive");

        // Space activates the focused button.
        rt.key(rune::KeyEvent {
            key: rune::Key::Text(" ".into()),
            mods: rune::Mods::NONE,
        });
        clock += 0.01;
        rt.frame(clock);
        assert!(
            rt.state.undo_archive_ids.is_empty(),
            "X-250: Space on notice-undo-archive must restore archived sessions"
        );
    }

    #[inline(never)]
    fn t111_x250_check_undo_mark_read() {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.sidebar_tab = pp_state::SidebarTab::Priority;
        st.app
            .server_meta
            .extra
            .insert("collab".into(), serde_json::json!(2));
        st.app.user.id = "me".into();
        st.app.notices.clear();
        let s105 = st.app.sessions.iter_mut().find(|s| s.id == 105).expect("105");
        s105.chat_at = Some(s105.updated_at + 10_000);
        s105.chat_by = Some("other".into());
        let ring_color = crate::theme_kit::build_kit_cached_for_state(&st).c.border_focus;

        let mut rt = run(st, (1280.0, 800.0));
        let before = rt.state.app.ready_to_read_count();
        assert!(before > 0);
        rt.click("sec-ready-mark-all-read");
        let mut clock = 2.0;
        for _ in 0..3 {
            clock += 0.01;
            rt.frame(clock);
        }

        t111_assert_button_tab_stop_24pt(&mut rt, "notice-undo-mark-read", "Undo", ring_color, &mut clock);
        assert_no_horizontal_overflow(&rt, "notices-overlay", "X-250 undo-mark-read");

        rt.key(rune::KeyEvent {
            key: rune::Key::Enter,
            mods: rune::Mods::NONE,
        });
        clock += 0.01;
        rt.frame(clock);
        assert_eq!(
            rt.state.app.ready_to_read_count(),
            before,
            "X-250: Enter on notice-undo-mark-read must restore read marks"
        );
        crate::ui::sidebar::clear_undo_mark_read();
    }

    #[inline(never)]
    fn t111_x250_check_undo_dismiss() {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        let failed_id = st
            .app
            .sessions
            .iter()
            .map(|s| s.id)
            .find(|id| Some(*id) != st.app.active_session)
            .expect("second demo session");
        if let Some(s) = st.app.sessions.iter_mut().find(|s| s.id == failed_id) {
            s.failed = Some(true);
            s.failure = Some("boom".into());
            s.failed_agents = None;
            s.busy = false;
            s.waiting = false;
        }
        st.app.seen_at.clear();
        st.app.seen_clock.set_unread(failed_id, true);
        st.dismiss_session_failure(failed_id);
        assert!(
            !st.undo_dismiss_seen.is_empty(),
            "setup: dismiss_session_failure must record undo_dismiss_seen"
        );
        let ring_color = crate::theme_kit::build_kit_cached_for_state(&st).c.border_focus;

        let mut rt = run(st, (1280.0, 800.0));
        let mut clock = 2.0;

        t111_assert_button_tab_stop_24pt(&mut rt, "notice-undo-dismiss", "Undo", ring_color, &mut clock);
        assert_no_horizontal_overflow(&rt, "notices-overlay", "X-250 undo-dismiss");

        rt.key(rune::KeyEvent {
            key: rune::Key::Enter,
            mods: rune::Mods::NONE,
        });
        clock += 0.01;
        rt.frame(clock);
        assert!(
            rt.state.undo_dismiss_seen.is_empty(),
            "X-250: Enter on notice-undo-dismiss must undo the dismiss"
        );
    }

    #[inline(never)]
    fn t111_x250_check_notice_link() {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        let target_id = st
            .app
            .sessions
            .iter()
            .map(|s| s.id)
            .find(|id| Some(*id) != st.app.active_session)
            .expect("second demo session");
        st.app.inspector = InspectorTab::None;
        st.app.push_server_notice(
            "info",
            "Ada mentioned you in Billing Webhook",
            Some(NoticeLink {
                conversation_id: target_id,
                sheet: Some("chat".into()),
            }),
        );
        let id = st.app.notices.last().expect("linked notice").id;
        let ring_color = crate::theme_kit::build_kit_cached_for_state(&st).c.border_focus;

        let mut rt = run(st, (1280.0, 800.0));
        let mut clock = 2.0;
        let link_key = format!("notice-link-{id}");

        t111_assert_button_tab_stop_24pt(&mut rt, &link_key, "Open chat", ring_color, &mut clock);
        assert_no_horizontal_overflow(&rt, "notices-overlay", "X-250 notice-link");

        rt.key(rune::KeyEvent {
            key: rune::Key::Enter,
            mods: rune::Mods::NONE,
        });
        clock += 0.01;
        rt.frame(clock);
        assert_eq!(
            rt.state.app.active_session,
            Some(target_id),
            "X-250: Enter on notice-link must switch to the linked session"
        );
        assert_eq!(rt.state.app.inspector, InspectorTab::People);
        assert_eq!(rt.state.app.people_tab, PeopleTab::Chat);
    }

    #[test]
    fn t111_x250_notice_buttons_are_tab_stops_24pt() {
        t111_x250_check_dismiss_and_clear_all();
        t111_x250_check_dismiss_keyboard_activate();
        t111_x250_check_undo_archive();
        t111_x250_check_undo_mark_read();
        t111_x250_check_undo_dismiss();
        t111_x250_check_notice_link();
    }
}
