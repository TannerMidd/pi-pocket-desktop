use rune::{El, Icon, col, el, text};
use rune_kit::Kit;

use crate::theme_kit::PocketTokens;
use crate::ui::sheets_settings::widgets::close_modal;
pub(super) use crate::ui::sheets_settings::widgets::{
    badge_pill, badge_pill_icon, danger_icon_btn as danger_icon_button,
    primary_icon_btn as primary_icon_button, secondary_btn as secondary_button,
    secondary_icon_btn as secondary_icon_button,
};
use crate::ui::{icons, modal};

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
        .padding(28.0)
        .gap(6.0)
        .center()
        .child(text(title).font(k.ty.ui_medium).color(t.text))
        .child(
            col()
                .w_full()
                .min_w(0.0)
                .child(text(body).font(k.ty.small).color(t.muted).wrap()),
        )
}

pub(super) fn checkbox_box(checked: bool, t: &PocketTokens) -> El {
    el().size(16.0, 16.0)
        .center()
        .radius(4.0)
        .fill(if checked { t.brand_fill } else { t.well })
        .border(1.0, if checked { t.brand_fill } else { t.hair_strong })
        .child(if checked {
            icons::svg(&icons::CHECK, 12.0, t.brand_fill_ink)
        } else {
            el()
        })
}
