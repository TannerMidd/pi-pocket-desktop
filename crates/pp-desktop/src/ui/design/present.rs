use pp_protocol::types::{ConversationId, DesignArtifactSummary};
use rune::{El, Key, KeyEvent, Mods, Tx, col, el, row, text};
use rune_kit::Kit;

use crate::app_state::DesktopState;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;
use crate::ui::sheets_settings::widgets::{kit_focus_ring_inset, sheet_button_tx};

use super::widgets::small_action_btn_tx;

pub(super) const TRIGGER: &str = "design-deck-present-native";
const STAGE: &str = "design-present";

pub(super) fn open(st: &mut DesktopState, tx: &mut Tx) {
    st.open_design_present();
    st.start_design_live();
    tx.focus(STAGE, tx.focus_visible());
}

fn exit(st: &mut DesktopState, tx: &mut Tx) {
    st.close_design_present();
    tx.focus(TRIGGER, tx.focus_visible());
}

fn select(st: &mut DesktopState, tx: &mut Tx, slide: u32) {
    st.select_design_slide(slide);
    // The navigation button can become disabled at either end of the deck.
    tx.focus(STAGE, tx.focus_visible());
}

pub(super) fn render(
    s: &DesktopState,
    conv_id: ConversationId,
    art: &DesignArtifactSummary,
    version: u32,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let slide = s.design.deck_slide.max(1);
    let total = s
        .design
        .deck_slide_count_by_key
        .get(&(conv_id, art.id.clone(), version))
        .copied()
        .filter(|&n| n > 0);
    let counter = match total {
        Some(n) => format!("Slide {slide} / {n}"),
        None => format!("Slide {slide}"),
    };
    let arrow = |key: &str, icon, label: &str, target, disabled| {
        sheet_button_tx(
            el().key(key.to_owned())
                .size(32.0, 32.0)
                .center()
                .radius(t.r_control)
                .fill(t.card)
                .border(1.0, t.hair_strong)
                .hover_fill(t.card_raised)
                .help(label.to_owned())
                .child(icons::svg(icon, 15.0, t.text).a11y_hidden()),
            label,
            disabled,
            k,
            move |st, tx| select(st, tx, target),
        )
    };
    let controls = row()
        .w_full()
        .min_w(0.0)
        .items_center()
        .justify_center()
        .flex_wrap()
        .gap(8.0)
        .child(arrow(
            "design-present-prev",
            &icons::BACK,
            "Previous slide",
            slide.saturating_sub(1),
            slide <= 1,
        ))
        .child(
            text(counter)
                .key("design-present-counter")
                .font(k.ty.small_medium)
                .color(t.text),
        )
        .child(arrow(
            "design-present-next",
            &icons::CHEVRON_RIGHT,
            "Next slide",
            slide.saturating_add(1),
            total.is_some_and(|n| slide >= n),
        ))
        .child(small_action_btn_tx(
            "design-present-exit",
            &icons::CLOSE,
            "Exit",
            false,
            k,
            t,
            exit,
        ));

    let stage = col()
        .key(STAGE)
        .role("group")
        .label("Slide presentation")
        .w_full()
        .h_full()
        .min_w(0.0)
        .min_h(0.0)
        .padding(8.0)
        .gap(8.0)
        .focusable(true)
        .on_key(move |st: &mut DesktopState, ev: &KeyEvent, tx: &mut Tx| {
            if ev.mods != Mods::NONE {
                return false;
            }
            let current = st.design.deck_slide.max(1);
            match &ev.key {
                Key::Left => select(st, tx, current.saturating_sub(1)),
                Key::Right => select(st, tx, current.saturating_add(1)),
                Key::Text(space) if space == " " => select(st, tx, current.saturating_add(1)),
                Key::Home => select(st, tx, 1),
                Key::End => {
                    if let Some(last) = total {
                        select(st, tx, last);
                    }
                }
                Key::Escape => exit(st, tx),
                _ => return false,
            }
            true
        })
        .child(super::preview::presentation(s, conv_id, art, version, k, t))
        .child(controls);
    kit_focus_ring_inset(stage, k)
}

#[cfg(test)]
#[path = "present_tests.rs"]
mod tests;
