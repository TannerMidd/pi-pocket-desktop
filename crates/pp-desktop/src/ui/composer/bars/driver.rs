
use pp_state::{
    AppAction, RoomState,
};
use rune::{
    El, el, row, text,
};
use rune_kit::{
    Badge, BadgeVariant, Button, ButtonVariant, ControlSize, Kit,
};

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;


pub(crate) fn render_driver_bar(s: &DesktopState, room: &RoomState, k: &Kit, t: &PocketTokens) -> El {
    let room_id = room.header.id;
    let is_me = room.turns.driver.as_deref().is_some_and(|d| {
        (!s.app.user.id.is_empty() && d == s.app.user.id)
            || (!s.app.user.name.is_empty() && d.eq_ignore_ascii_case(&s.app.user.name))
    });

    let label = if is_me {
        "You have the wheel".to_string()
    } else if let Some(driver) = room.turns.driver.as_deref().filter(|d| !d.is_empty()) {
        format!("{driver} is driving")
    } else {
        "Turn-taking active · open wheel".to_string()
    };

    let (action_label, action_name) = if is_me {
        ("Release", "yield")
    } else {
        ("Take wheel", "take")
    };

    let mut bar = row()
        .key("composer-driver-bar")
        .w_full()
        .items_center()
        .gap(8.0)
        .px(12.0)
        .py(4.0)
        .radius(t.r_row)
        .fill(t.card)
        .border(1.0, if is_me { t.ok.alpha(0.35) } else { t.hair })
        .child(
            el().size(7.0, 7.0)
                .radius(t.r_pill)
                .fill(if is_me { t.ok } else { t.link }),
        )
        .child(
            text(label)
                .font(k.ty.text_xsmall_medium)
                .color(if is_me { t.ok } else { t.body })
                .truncate()
                .grow(1.0)
                .fluid(),
        );

    if !room.turns.asks.is_empty() {
        let asks_label = format!("{} waiting", room.turns.asks.len());
        bar = bar.child(
            Badge::new(asks_label)
                .variant(BadgeVariant::Subtle)
                .non_live()
                .build(k),
        );
    }

    bar.child(
        Button::new(action_label)
            .variant(if is_me {
                ButtonVariant::Outline
            } else {
                ButtonVariant::Neutral
            })
            .control_size(ControlSize::Regular)
            .press_on_return(true)
            .on_press(move |s: &mut DesktopState| {
                s.dispatch(AppAction::TurnsAction {
                    id: room_id,
                    action: action_name.to_string(),
                });
            })
            .build(k)
            .key("composer-driver-action"),
    )
}

