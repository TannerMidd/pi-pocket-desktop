
use pp_protocol::types::{ConversationId, InboxItem};
use pp_state::AppAction;
use rune::{
    Color, Cursor, El, col, row, text,
};
use rune_kit::Kit;

use crate::app_state::DesktopState;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;

use super::super::{dismiss_icon_button, mode_badge, parse_send_mode, single_line_preview};

pub(crate) fn render_queued_inbox_strip(
    room_id: ConversationId,
    inbox: &[InboxItem],
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let mut strip = col()
        .key("composer-inbox-strip")
        .w_full()
        .gap(4.0)
        .px(10.0)
        .py(6.0)
        .radius(t.r_row)
        .fill(t.card)
        .border(1.0, t.hair);

    for item in inbox {
        let submission_id = item.id;
        let current_mode = parse_send_mode(&item.mode);
        let next_mode = current_mode.next();
        let raw_preview = item
            .text
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| item.summary.as_deref().filter(|s| !s.trim().is_empty()))
            .or_else(|| item.label.as_deref().filter(|s| !s.trim().is_empty()))
            .unwrap_or("Queued message");
        let preview = single_line_preview(raw_preview, "Queued message");

        strip = strip.child(
            row()
                .key(format!("inbox-row-{submission_id}"))
                .w_full()
                .items_center()
                .gap(6.0)
                .px(6.0)
                .py(3.0)
                .radius(t.r_row)
                .fill(t.well)
                .child(mode_badge(current_mode, k, t))
                .child(
                    text(preview)
                        .font(k.ty.text_xsmall)
                        .color(t.body)
                        .truncate()
                        .grow(1.0),
                )
                .child(
                    row()
                        .key(format!("inbox-cycle-{submission_id}"))
                        .role("button")
                        .label(format!("Switch queued mode to {}", next_mode.label()))
                        .help(format!("Change mode to {}", next_mode.label()))
                        .cursor(Cursor::Pointer)
                        .hit()
                        .items_center()
                        .gap(4.0)
                        .px(6.0)
                        .py(2.0)
                        .radius(t.r_row)
                        .fill(Color::TRANSPARENT)
                        .hover_fill(k.c.hover)
                        .on_press(move |s: &mut DesktopState| {
                            s.dispatch(AppAction::MoveQueued {
                                id: room_id,
                                submission_id,
                                mode: next_mode,
                            });
                        })
                        .child(icons::svg(&icons::ARROW_RIGHT, 11.0, t.muted))
                        .child(text(next_mode.label()).font(k.ty.small).color(t.muted)),
                )
                .child(dismiss_icon_button(
                    format!("inbox-withdraw-{submission_id}"),
                    "Withdraw queued message",
                    k,
                    t,
                    move |s: &mut DesktopState| {
                        s.dispatch(AppAction::Withdraw {
                            id: room_id,
                            submission_id,
                        });
                    },
                )),
        );
    }

    strip
}

