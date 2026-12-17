
use pp_protocol::types::{ConversationId, HeldItem};
use pp_state::AppAction;
use rune::{
    El, col, row, spacer, text,
};
use rune_kit::{
    Button, ButtonVariant, ControlSize, Kit,
};

use crate::app_state::DesktopState;
use crate::theme_kit::PocketTokens;

use super::super::{dismiss_icon_button, mode_badge, parse_send_mode, single_line_preview};

pub(crate) fn render_held_bar(
    room_id: ConversationId,
    held: &[HeldItem],
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let header_text = if held.len() == 1 {
        "1 held message".to_string()
    } else {
        format!("{} held messages", held.len())
    };

    let mut container = col()
        .key("composer-held-bar")
        .w_full()
        .gap(4.0)
        .px(10.0)
        .py(6.0)
        .radius(t.r_row)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .child(
            row()
                .w_full()
                .items_center()
                .gap(8.0)
                .child(
                    text(header_text)
                        .font(k.ty.text_xsmall_medium)
                        .color(t.muted),
                )
                .child(spacer())
                .child(
                    Button::new("Send all")
                        .variant(ButtonVariant::Neutral)
                        .control_size(ControlSize::Mini)
                        .on_press(move |s: &mut DesktopState| {
                            s.dispatch(AppAction::HeldSend(room_id));
                        })
                        .build(k),
                ),
        );

    for item in held {
        let key_clone = item.key.clone();
        let mode = parse_send_mode(&item.mode);
        let preview = single_line_preview(&item.text, "(empty)");
        container = container.child(
            row()
                .key(format!("held-item-{}", item.key))
                .w_full()
                .items_center()
                .gap(6.0)
                .px(6.0)
                .py(3.0)
                .radius(t.r_row)
                .fill(t.well)
                .child(mode_badge(mode, k, t))
                .child(
                    text(preview)
                        .font(k.ty.text_xsmall)
                        .color(t.body)
                        .truncate()
                        .grow(1.0),
                )
                .child(dismiss_icon_button(
                    format!("held-drop-{}", item.key),
                    "Drop held message",
                    k,
                    t,
                    move |s: &mut DesktopState| {
                        s.dispatch(AppAction::HeldDrop {
                            id: room_id,
                            key: key_clone.clone(),
                        });
                    },
                )),
        );
    }

    container
}

