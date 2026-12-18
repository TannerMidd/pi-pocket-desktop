//! Floating toast notices: compact overlay inside the main column, 3-line clamp,
//! hover pause, undo, stack clear-all, and notice link actions.

use pp_protocol::types::NoticeLink;
use pp_state::{AppAction, InspectorTab};
use rune::{Color, Cursor, El, TextStyle, Tx, col, el, row, text};
use rune_kit::Kit;

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;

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
/// Vertical gap below the session top bar (matches `.notices { margin: 8px 0; }` on the web).
const TOAST_TOP_GAP: f32 = 8.0;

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
    let (notice_id, message, level_lower, is_undo, notice_link): (
        u64,
        String,
        String,
        bool,
        Option<NoticeLink>,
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
        )
    } else {
        let count = s.undo_archive_ids.len();
        let msg = if count == 1 {
            "Archived 1 session".to_string()
        } else {
            format!("Archived {count} sessions")
        };
        (0u64, msg, "info".to_string(), true, None)
    };

    let is_mark_read_undo = front.is_some_and(|n| {
        n.label.as_deref() == Some("Undo") && is_mark_read_notice(&n.message)
    }) && crate::ui::sidebar::has_undo_mark_read();
    let is_dismiss_undo = front
        .is_some_and(|n| n.label.as_deref() == Some("Undo") && is_dismiss_notice(&n.message))
        && !s.undo_dismiss_seen.is_empty();
    let is_open_in_web =
        front.is_some_and(|n| n.label.as_deref() == Some(crate::ext_ui::OPEN_IN_WEB_LABEL));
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
                .radius(t.r_pill)
                .fill(accent)
                .border(2.0, accent.alpha(0.22)),
        )
    };

    let dismiss_btn = el()
        .key(format!("notice-dismiss-{notice_id}"))
        .size(22.0, 22.0)
        .center()
        .radius(t.r_row)
        .fill(Color::TRANSPARENT)
        .hover_fill(t.card_raised)
        .cursor(Cursor::Pointer)
        .hit()
        .role("button")
        .label("Dismiss notice")
        .help("Dismiss notice")
        .on_press(move |st: &mut DesktopState| {
            if notice_id != 0 {
                st.dismiss_notice_by_id(notice_id);
            } else {
                st.undo_archive_ids.clear();
            }
        })
        .child(icons::svg(&icons::CLOSE, 13.0, t.muted));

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

    if is_undo {
        top_row = top_row.child(
            el().key("notice-undo-archive")
                .px(8.0)
                .py(2.0)
                .radius(t.r_pill)
                .fill(t.brand_soft)
                .border(1.0, t.brand.alpha(0.48))
                .hover_fill(t.brand.alpha(0.24))
                .cursor(Cursor::Pointer)
                .hit()
                .role("button")
                .label("Undo")
                .help("Restore archived session(s)")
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
                .child(text("Undo").font(k.ty.small_medium).color(t.brand)),
        );
    } else if is_mark_read_undo {
        top_row = top_row.child(
            el().key("notice-undo-mark-read")
                .px(8.0)
                .py(2.0)
                .radius(t.r_pill)
                .fill(t.brand_soft)
                .border(1.0, t.brand.alpha(0.48))
                .hover_fill(t.brand.alpha(0.24))
                .cursor(Cursor::Pointer)
                .hit()
                .role("button")
                .label("Undo")
                .help("Mark these sessions unread again")
                .on_press(move |st: &mut DesktopState| {
                    crate::ui::sidebar::undo_mark_all_read(st);
                    st.dismiss_notice_by_id(notice_id);
                })
                .child(text("Undo").font(k.ty.small_medium).color(t.brand)),
        );
    } else if is_dismiss_undo {
        top_row = top_row.child(
            el().key("notice-undo-dismiss")
                .px(8.0)
                .py(2.0)
                .radius(t.r_pill)
                .fill(t.brand_soft)
                .border(1.0, t.brand.alpha(0.48))
                .hover_fill(t.brand.alpha(0.24))
                .cursor(Cursor::Pointer)
                .hit()
                .role("button")
                .label("Undo")
                .help("Show the failed run as not seen again")
                .on_press(move |st: &mut DesktopState| {
                    st.undo_dismiss_failures();
                    st.dismiss_notice_by_id(notice_id);
                })
                .child(text("Undo").font(k.ty.small_medium).color(t.brand)),
        );
    } else if is_open_in_web {
        let label = crate::ext_ui::OPEN_IN_WEB_LABEL;
        top_row = top_row.child(
            el().key(format!("notice-open-web-{notice_id}"))
                .px(8.0)
                .py(2.0)
                .radius(t.r_pill)
                .fill(t.brand_soft)
                .border(1.0, t.brand.alpha(0.48))
                .hover_fill(t.brand.alpha(0.24))
                .cursor(Cursor::Pointer)
                .hit()
                .role("button")
                .label(label)
                .help("Open the web app to use these extension screens")
                .on_press(move |st: &mut DesktopState| {
                    crate::ext_ui::open_in_web_app(st);
                    st.dismiss_notice_by_id(notice_id);
                })
                .child(text(label).font(k.ty.small_medium).color(t.brand)),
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
        top_row = top_row.child(
            el().key(format!("notice-link-{notice_id}"))
                .px(8.0)
                .py(2.0)
                .radius(t.r_pill)
                .fill(t.brand_soft)
                .border(1.0, t.brand.alpha(0.48))
                .hover_fill(t.brand.alpha(0.24))
                .cursor(Cursor::Pointer)
                .hit()
                .role("button")
                .label(action_label)
                .help(action_help)
                .on_press(move |st: &mut DesktopState| {
                    st.open_notice_link(notice_id, link.clone());
                })
                .child(text(action_label).font(k.ty.small_medium).color(t.brand)),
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
        .shadow(
            8.0,
            24.0,
            Color::BLACK.alpha(if t.is_light { 0.14 } else { 0.44 }),
        )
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
        card = card.child(
            row()
                .key(format!("notice-footer-{notice_id}"))
                .min_w(0.0)
                .pl(18.0)
                .items_center()
                .child(
                    el().key("notices-clear-all")
                        .px(8.0)
                        .py(2.0)
                        .radius(t.r_pill)
                        .fill(t.well)
                        .border(1.0, t.hair)
                        .hover_fill(t.card_raised)
                        .cursor(Cursor::Pointer)
                        .hit()
                        .role("button")
                        .label(clear_text.clone())
                        .help("Dismiss all queued notices")
                        .on_press(|st: &mut DesktopState| {
                            st.clear_all_notices();
                        })
                        .child(
                            text(clear_text)
                                .font(TextStyle::new(11.0, 540.0).lh(14.0))
                                .color(t.muted),
                        ),
                ),
        );
    }

    if let Some([mx, _my, mw, _mh]) = main_rect {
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
    }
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
}
