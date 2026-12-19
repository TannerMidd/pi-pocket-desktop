use rune::{
    Color, El, Icon, col,
    el, row, text,
};
use rune_kit::Kit;

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;
use crate::ui::sheets_settings::widgets::sheet_button;


// ---------------------------------------------------------------------------
// Shared Primitives
// ---------------------------------------------------------------------------

pub(super) fn modal_header(
    icon: &'static Icon,
    title: &str,
    subtitle: Option<&str>,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let icon_badge = el()
        .size(28.0, 28.0)
        .center()
        .radius(8.0)
        .fill(t.brand_soft)
        .border(1.0, t.brand.alpha(0.28))
        .child(icons::svg(icon, 14.0, t.brand));

    let mut title_col = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(2.0)
        .child(text(title).font(k.ty.body_medium).color(t.text));
    if let Some(sub) = subtitle {
        title_col = title_col.child(text(sub).font(k.ty.small).color(t.muted).truncate());
    }

    let close_btn = sheet_button(
        row()
            .key(format!("modal-close-{title}"))
            .size(28.0, 28.0)
            .center()
            .radius(7.0)
            .hover_fill(k.c.hover)
            .help("Close")
            .child(icons::svg(&icons::CLOSE, 14.5, t.muted).a11y_hidden()),
        format!("Close {title}"),
        false,
        k,
        |st: &mut DesktopState| {
            st.app.active_modal = None;
            st.app.preview_palette_id = None;
        },
    );

    row()
        .w_full()
        .px(16.0)
        .py(12.0)
        .gap(10.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(icon_badge)
        .child(title_col)
        .child(close_btn)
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

pub(super) fn badge_pill(label: &str, fg: Color, bg: Color, k: &Kit, t: &PocketTokens) -> El {
    el().px(7.0)
        .py(2.0)
        .radius(t.r_pill)
        .fill(bg)
        .fluid()
        .child(text(label).font(k.ty.small_medium).color(fg).truncate())
}

pub(super) fn badge_pill_icon(
    icon: &'static Icon,
    icon_size: f32,
    label: &str,
    fg: Color,
    bg: Color,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    row()
        .px(7.0)
        .py(2.0)
        .gap(4.0)
        .items_center()
        .radius(t.r_pill)
        .fill(bg)
        .fluid()
        .child(icons::svg(icon, icon_size, fg))
        .child(text(label).font(k.ty.small_medium).color(fg).truncate())
}

pub(super) fn primary_icon_button(
    key: &str,
    icon: &'static Icon,
    icon_size: f32,
    label: &str,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let body = row()
        .key(key)
        .min_w(24.0)
        .min_h(24.0)
        .px(11.0)
        .py(6.0)
        .gap(5.0)
        .items_center()
        .justify_center()
        .radius(t.r_control)
        .fill(t.brand_fill)
        .hover_fill(t.brand_fill_hover)
        .child(icons::svg(icon, icon_size, t.brand_fill_ink).a11y_hidden())
        .child(text(label).font(k.ty.small_medium).color(t.brand_fill_ink));
    sheet_button(body, label, false, k, on_press)
}

pub(super) fn secondary_button(
    key: &str,
    label: &str,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let body = row()
        .key(key)
        .min_w(24.0)
        .min_h(24.0)
        .px(10.0)
        .py(5.0)
        .items_center()
        .justify_center()
        .radius(t.r_control)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .hover_fill(k.c.hover)
        .child(text(label).font(k.ty.small_medium).color(t.text));
    sheet_button(body, label, false, k, on_press)
}

pub(super) fn secondary_icon_button(
    key: &str,
    icon: &'static Icon,
    icon_size: f32,
    label: &str,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let body = row()
        .key(key)
        .min_w(24.0)
        .min_h(24.0)
        .px(10.0)
        .py(5.0)
        .gap(5.0)
        .items_center()
        .justify_center()
        .radius(t.r_control)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .hover_fill(k.c.hover)
        .child(icons::svg(icon, icon_size, t.muted).a11y_hidden())
        .child(text(label).font(k.ty.small_medium).color(t.text));
    sheet_button(body, label, false, k, on_press)
}

pub(super) fn danger_icon_button(
    key: &str,
    icon: &'static Icon,
    icon_size: f32,
    label: &str,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let body = row()
        .key(key)
        .min_w(24.0)
        .min_h(24.0)
        .px(10.0)
        .py(5.0)
        .gap(5.0)
        .items_center()
        .justify_center()
        .radius(t.r_control)
        .fill(t.err_soft)
        .border(1.0, t.err.alpha(0.45))
        .hover_fill(t.err.alpha(0.22))
        .child(icons::svg(icon, icon_size, t.err).a11y_hidden())
        .child(text(label).font(k.ty.small_medium).color(t.err));
    sheet_button(body, label, false, k, on_press)
}

#[allow(dead_code)]
pub(super) fn disabled_button(key: &str, label: &str, k: &Kit, t: &PocketTokens) -> El {
    row()
        .key(key)
        .px(12.0)
        .py(6.0)
        .radius(t.r_control)
        .fill(t.card_raised.alpha(0.5))
        .border(1.0, t.hair)
        .child(text(label).font(k.ty.small_medium).color(t.faint))
}
