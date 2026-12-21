use rune::{El, Icon, col, text};
use rune_kit::Kit;

use crate::theme_kit::PocketTokens;
use crate::ui::modal;
use crate::ui::sheets_settings::widgets::close_modal;
pub(super) use crate::ui::sheets_settings::widgets::{
    badge_pill, badge_pill_icon, danger_icon_btn as danger_icon_button,
    primary_icon_btn as primary_icon_button, secondary_icon_btn as secondary_icon_button,
};

// The Browser inspector fits two text keys beside Type and Backspace at 280 pt.
pub(super) fn secondary_button(
    key: &str,
    label: &str,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut crate::app_state::DesktopState) + 'static,
) -> El {
    crate::ui::controls::Action::secondary(label)
        .key(key)
        .small()
        .build(k, t, on_press)
        .min_h(modal::ACTION_HEIGHT)
        .px(4.0)
}

pub(super) fn modal_header(
    icon: &'static Icon,
    title: &str,
    subtitle: Option<&str>,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let close = modal::close_button(
        format!("modal-close-{title}"),
        format!("Close {title}"),
        k,
        close_modal,
    );
    modal::header(icon, t.brand, title, subtitle, [], close, k)
}

pub(super) fn empty_modal_body(title: &str, body: &str, k: &Kit, t: &PocketTokens) -> El {
    col()
        .w_full()
        .px(modal::INSET)
        .py(44.0)
        .gap(10.0)
        .center()
        .child(text(title).font(k.ty.body_medium).color(t.text))
        .child(
            col()
                .w_full()
                .min_w(0.0)
                .child(text(body).font(k.ty.ui).color(t.muted).wrap()),
        )
}

pub(super) fn checkbox_box(checked: bool, k: &Kit, _t: &PocketTokens) -> El {
    pp_design::Checkbox::indicator_visual(&k.ext::<pp_design::DesignTokens>(), checked, false)
}
