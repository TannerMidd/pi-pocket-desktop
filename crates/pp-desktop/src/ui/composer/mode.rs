
use pp_state::SendMode;
use rune::{
    Color, Cursor, El, row, text,
};
use rune_kit::Kit;

use crate::app_state::DesktopState;
use crate::theme_kit::PocketTokens;


pub(super) fn render_send_mode_segment(active: SendMode, k: &Kit, t: &PocketTokens) -> El {
    let mut seg = row()
        .key("composer-send-mode-segment")
        .items_center()
        .gap(2.0)
        .padding(2.0)
        .radius(t.r_pill)
        .fill(t.well)
        .border(1.0, t.hair);

    let options: &[(SendMode, &str)] = if active == SendMode::Interrupt {
        &[
            (SendMode::Steer, "Steer"),
            (SendMode::FollowUp, "Queue"),
            (SendMode::Interrupt, "Interrupt"),
        ]
    } else {
        &[(SendMode::Steer, "Steer"), (SendMode::FollowUp, "Queue")]
    };

    for &(mode, short_label) in options {
        let is_active = mode == active;
        let active_fg = match mode {
            SendMode::Steer => t.brand,
            SendMode::FollowUp => t.text,
            SendMode::Interrupt => t.warn,
        };
        seg = seg.child(
            row()
                .key(format!("send-mode-{}", mode.as_api_str()))
                .role("button")
                .label(format!("Send mode: {short_label}"))
                .help(match mode {
                    SendMode::Steer => "Deliver immediately to steer the active turn",
                    SendMode::FollowUp => "Queue message as a follow-up after this turn",
                    SendMode::Interrupt => "Interrupt active generation and send now",
                })
                .cursor(Cursor::Pointer)
                .hit()
                .items_center()
                .px(8.0)
                .py(3.0)
                .radius(t.r_pill)
                .fill(if is_active {
                    t.card_raised
                } else {
                    Color::TRANSPARENT
                })
                .hover_fill(if is_active { t.card_raised } else { k.c.hover })
                .on_press(move |s: &mut DesktopState| {
                    s.app.send_mode = mode;
                })
                .child(
                    text(short_label)
                        .font(if is_active {
                            k.ty.small_medium
                        } else {
                            k.ty.small
                        })
                        .color(if is_active { active_fg } else { t.muted }),
                ),
        );
    }

    seg
}
