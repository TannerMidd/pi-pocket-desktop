
use pp_protocol::types::ConversationId;
use pp_state::AppAction;
use rune::{
    El, el, row, text,
};
use rune_kit::{
    Button, ButtonSkin, ButtonVariant, ControlSize, Kit,
};

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;


pub(crate) fn render_plan_bar(room_id: ConversationId, by: Option<&str>, k: &Kit, t: &PocketTokens) -> El {
    let mut subtitle = String::from("Plan mode · read-only exploration");
    if let Some(name) = by
        && !name.trim().is_empty()
    {
        subtitle.push_str(" · by ");
        subtitle.push_str(name);
    }

    let warn_ink = t.ink_on(t.warn);
    let approve_skin = ButtonSkin::for_variant(k, ButtonVariant::Submit)
        .fill(t.warn)
        .ink(warn_ink)
        .icon(warn_ink)
        .hover(k.on(k.c.submit_hover, t.warn))
        .pressed(k.on(k.c.contrast_pressed, t.warn));

    row()
        .key("composer-plan-bar")
        .w_full()
        .items_center()
        .gap(8.0)
        .px(12.0)
        .py(3.0)
        .radius(t.r_row)
        .fill(t.warn_soft)
        .border(1.0, t.warn.alpha(0.35))
        .child(el().size(7.0, 7.0).radius(t.r_pill).fill(t.warn))
        .child(
            text(subtitle)
                .font(k.ty.text_xsmall_medium)
                .color(t.warn)
                .truncate()
                .grow(1.0)
                .fluid(),
        )
        .child(
            Button::new("Turn off")
                .variant(ButtonVariant::Ghost)
                .control_size(ControlSize::Regular)
                .press_on_return(true)
                .on_press(move |s: &mut DesktopState| {
                    s.dispatch(AppAction::SetPlan {
                        id: room_id,
                        on: false,
                    });
                })
                .build(k)
                .key("composer-plan-turn-off"),
        )
        .child(
            Button::new("Approve plan")
                .control_size(ControlSize::Regular)
                .press_on_return(true)
                .skin(approve_skin)
                .on_press(move |s: &mut DesktopState| {
                    s.dispatch(AppAction::ApprovePlan(room_id));
                })
                .build(k)
                .key("composer-plan-approve"),
        )
}

