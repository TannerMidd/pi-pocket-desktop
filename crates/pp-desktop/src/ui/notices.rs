//! Floating toast notices: compact overlay inside the main column, hover pause, undo,
//! stack clearing, and notice link actions.

use pp_state::AppAction;
use rune::{Color, Cursor, El, TextStyle, Tx, col, el, row, text};
use rune_kit::Kit;

use crate::app_state::DesktopState;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;

/// Renders the active floating toast notice as a top-center overlay (max 520 pt wide)
/// that does not shift page layout, pauses auto-dismiss on hover, and matches `web/notices.js`.
pub fn render_notices(s: &DesktopState, k: &Kit) -> El {
    let front = s.app.front_notice(s.notice_hovered_id);
    let has_undo_ids = !s.undo_archive_ids.is_empty();

    if front.is_none() && !has_undo_ids {
        return el().key("notices-empty");
    }

    let t = k.ext::<PocketTokens>();
    let (notice_id, message, level_lower, is_undo) = if let Some(n) = front {
        (
            n.id,
            n.message.clone(),
            n.level.to_ascii_lowercase(),
            n.label.as_deref() == Some("Undo") && has_undo_ids,
        )
    } else {
        let count = s.undo_archive_ids.len();
        let msg = if count == 1 {
            "Archived 1 session".to_string()
        } else {
            format!("Archived {count} sessions")
        };
        (0u64, msg, "info".to_string(), true)
    };

    let stacked_count = s.app.notices.len();
    let (accent, border, is_alert) = if level_lower.contains("err") || level_lower == "danger" {
        (t.err, t.err.alpha(0.45), true)
    } else if level_lower.contains("warn") {
        (t.warn, t.warn.alpha(0.45), true)
    } else {
        (t.brand, t.hair_strong, false)
    };

    let lead_icon = if is_alert {
        el().pt(2.0).child(icons::svg(&icons::ALERT, 15.0, accent))
    } else {
        el().pt(5.0).child(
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
        .help("Dismiss notice")
        .on_press(move |st: &mut DesktopState| {
            if notice_id != 0 {
                st.dismiss_notice_by_id(notice_id);
            } else {
                st.undo_archive_ids.clear();
            }
        })
        .child(icons::svg(&icons::CLOSE, 13.0, t.muted));

    let mut card = row()
        .key(format!("notice-{notice_id}"))
        .w_full()
        .max_w(520.0)
        .min_h(44.0)
        .px(14.0)
        .py(11.0)
        .gap(11.0)
        .items_start()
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
        .child(lead_icon)
        .child(
            text(message)
                .key(format!("notice-text-{notice_id}"))
                .font(TextStyle::new(13.0, 500.0).lh(18.0))
                .color(t.text)
                .wrap()
                .wrap_anywhere()
                .grow(1.0)
                .shrink()
                .min_w(0.0),
        );

    if stacked_count > 1 {
        card = card.child(
            el().key("notices-clear-all")
                .px(6.0)
                .py(2.0)
                .radius(t.r_pill)
                .fill(t.well)
                .border(1.0, t.hair)
                .hover_fill(t.card_raised)
                .cursor(Cursor::Pointer)
                .hit()
                .help("Clear all notices")
                .on_press(|st: &mut DesktopState| {
                    st.clear_all_notices();
                })
                .child(
                    text(format!("+{}", stacked_count - 1))
                        .font(TextStyle::new(11.0, 540.0).mono().lh(14.0))
                        .color(t.muted),
                ),
        );
    }

    if is_undo {
        card = card.child(
            el().key("notice-undo-archive")
                .px(8.0)
                .py(2.0)
                .radius(t.r_pill)
                .fill(t.brand_soft)
                .border(1.0, t.brand.alpha(0.48))
                .hover_fill(t.brand.alpha(0.24))
                .cursor(Cursor::Pointer)
                .hit()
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
    }

    card = card.child(dismiss_btn);

    col()
        .key("notices-overlay")
        .absolute(0.0, 0.0)
        .w_full()
        .pt(12.0)
        .px(10.0)
        .items_center()
        .child(card)
}
