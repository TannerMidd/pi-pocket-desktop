use rune::{El, Icon, col, el, text};
use rune_kit::Kit;

use crate::theme_kit::PocketTokens;
use crate::ui::sheets_settings::widgets::close_modal;
pub(super) use crate::ui::sheets_settings::widgets::{
    badge_pill, badge_pill_icon, danger_icon_btn as danger_icon_button,
    primary_icon_btn as primary_icon_button, secondary_icon_btn as secondary_icon_button,
};
use crate::ui::{icons, modal};

// The Browser inspector fits two text keys beside Type and Backspace at 280 pt.
pub(super) fn secondary_button(
    key: &str,
    label: &str,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut crate::app_state::DesktopState) + 'static,
) -> El {
    crate::ui::sheets_settings::widgets::compact_btn(key, label, k, t, on_press)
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

pub(super) fn checkbox_box(checked: bool, t: &PocketTokens) -> El {
    el().size(18.0, 18.0)
        .center()
        .radius(t.r_row)
        .fill(if checked { t.brand_fill } else { t.well })
        .border(1.0, if checked { t.brand_fill } else { t.hair_strong })
        .child(if checked {
            icons::svg(&icons::CHECK, 12.0, t.brand_fill_ink)
        } else {
            el()
        })
}
