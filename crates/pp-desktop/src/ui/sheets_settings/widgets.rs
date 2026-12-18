use rune::{Color, Cursor, El, Icon, col, el, row, text};
use rune_kit::Kit;

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;


// ---------------------------------------------------------------------------
// Shared Modal Shell & UI Primitives
// ---------------------------------------------------------------------------

pub(crate) fn close_modal(st: &mut DesktopState) {
    st.app.active_modal = None;
    st.app.preview_palette_index = None;
}

pub(crate) fn modal_shell(key: &str, width: f32, max_h: f32, t: &PocketTokens, card: El) -> El {
    let panel = card
        .key(format!("{key}-panel"))
        .role("dialog")
        .w_full()
        .max_h(max_h)
        .min_h(0.0)
        .shrink()
        .fill(t.card_raised)
        .radius(14.0)
        .border(1.0, t.hair_strong)
        .shadow(
            18.0,
            48.0,
            Color::BLACK.alpha(if t.is_light { 0.16 } else { 0.52 }),
        )
        .clip_rounded(14.0)
        .modal(true, close_modal);

    let frame = col()
        .key(format!("{key}-frame"))
        .w(width)
        .max_w_frac(0.92)
        .max_h_frac(0.90)
        .min_h(0.0)
        .shrink()
        .child(panel);

    col()
        .key(format!("{key}-backdrop"))
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .padding(24.0)
        .center()
        .fill(t.desk.alpha(0.62))
        .child(frame)
}

pub(crate) fn modal_header(
    key_prefix: &str,
    icon: &'static Icon,
    title: &str,
    subtitle: Option<&str>,
    extra: Option<El>,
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

    let close_btn = row()
        .key(format!("{key_prefix}-close"))
        .size(28.0, 28.0)
        .center()
        .radius(7.0)
        .hover_fill(k.c.hover)
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(close_modal)
        .child(icons::svg(&icons::CLOSE, 14.5, t.muted));

    let mut header_row = row()
        .w_full()
        .px(16.0)
        .py(12.0)
        .gap(10.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(icon_badge)
        .child(title_col);

    if let Some(extra_el) = extra {
        header_row = header_row.child(extra_el);
    }

    header_row.child(close_btn)
}

pub(crate) fn section_card(
    icon: &'static Icon,
    title: &str,
    subtitle: &str,
    body: El,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    col()
        .w_full()
        .min_w(0.0)
        .padding(13.0)
        .gap(10.0)
        .radius(10.0)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .child(
            col()
                .w_full()
                .min_w(0.0)
                .gap(3.0)
                .child(
                    row()
                        .w_full()
                        .gap(7.0)
                        .items_center()
                        .child(
                            el().size(22.0, 22.0)
                                .center()
                                .radius(6.0)
                                .fill(t.brand_soft)
                                .child(icons::svg(icon, 13.5, t.brand)),
                        )
                        .child(text(title).font(k.ty.ui_medium).color(t.text)),
                )
                .child(text(subtitle).font(k.ty.small).color(t.muted).wrap()),
        )
        .child(body)
}

pub(crate) fn metric_tile(label: &str, value: &str, value_color: Color, k: &Kit, t: &PocketTokens) -> El {
    col()
        .grow(1.0)
        .min_w(0.0)
        .padding(10.0)
        .gap(3.0)
        .radius(10.0)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .child(text(label).font(k.ty.small).color(t.muted).truncate())
        .child(text(value).font(k.ty.ui_medium).color(value_color).truncate())
}

pub(crate) fn progress_bar(frac: f32, height: f32, color: Color, t: &PocketTokens) -> El {
    let f = frac.clamp(0.0, 1.0);
    if f <= 0.0 {
        el().w_full().h(height).radius(t.r_pill).fill(t.well)
    } else if f >= 1.0 {
        el().w_full()
            .h(height)
            .radius(t.r_pill)
            .fill(t.well)
            .child(el().w_full().h_full().radius(t.r_pill).fill(color))
    } else {
        row()
            .w_full()
            .h(height)
            .radius(t.r_pill)
            .fill(t.well)
            .clip_rounded(t.r_pill)
            .child(el().h_full().grow(f).fill(color))
            .child(el().h_full().grow(1.0 - f))
    }
}

pub(crate) fn segmented_container(t: &PocketTokens) -> El {
    row()
        .padding(2.0)
        .gap(2.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.well)
        .border(1.0, t.hair)
}

pub(crate) fn segment_item(
    key: impl Into<String>,
    label: &str,
    active: bool,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    row()
        .key(key.into())
        .px(9.0)
        .py(4.0)
        .radius(t.r_row)
        .fill(if active {
            t.brand_soft
        } else {
            Color::TRANSPARENT
        })
        .border(
            1.0,
            if active {
                t.brand.alpha(0.5)
            } else {
                Color::TRANSPARENT
            },
        )
        .hover_fill(if active { t.brand_soft } else { k.c.hover })
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(on_press)
        .child(
            text(label)
                .font(k.ty.small_medium)
                .color(if active { t.brand } else { t.muted }),
        )
}

pub(crate) fn choice_pill(
    key: impl Into<String>,
    label: &str,
    active: bool,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    row()
        .key(key.into())
        .px(9.0)
        .py(4.0)
        .radius(t.r_pill)
        .fill(if active { t.brand_soft } else { t.well })
        .border(
            1.0,
            if active {
                t.brand.alpha(0.45)
            } else {
                t.hair
            },
        )
        .hover_fill(if active { t.brand_soft } else { k.c.hover })
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(on_press)
        .child(
            text(label)
                .font(k.ty.small_medium)
                .color(if active { t.brand } else { t.body }),
        )
}

pub(crate) fn toggle_row(
    key: impl Into<String>,
    title: &str,
    desc: &str,
    on: bool,
    k: &Kit,
    t: &PocketTokens,
    on_toggle: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let track = row()
        .w(38.0)
        .h(22.0)
        .px(3.0)
        .items_center()
        .justify_start()
        .radius(t.r_pill)
        .fill(if on { t.brand_fill } else { t.card })
        .border(1.0, if on { t.brand_fill } else { t.hair_strong })
        .child(if on { el().grow(1.0) } else { el() })
        .child(
            el().size(14.0, 14.0)
                .radius(t.r_pill)
                .fill(if on { t.brand_fill_ink } else { t.muted }),
        );

    row()
        .key(key.into())
        .w_full()
        .px(11.0)
        .py(9.0)
        .gap(12.0)
        .items_center()
        .radius(8.0)
        .fill(if on { t.brand_soft } else { t.well })
        .border(1.0, if on { t.brand.alpha(0.35) } else { t.hair })
        .hover_fill(k.c.hover)
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(on_toggle)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(1.0)
                .child(text(title).font(k.ty.ui_medium).color(t.text))
                .child(text(desc).font(k.ty.small).color(t.muted).wrap()),
        )
        .child(track)
}

pub(crate) fn badge_pill(label: &str, fg: Color, bg: Color, k: &Kit, t: &PocketTokens) -> El {
    el().px(7.0)
        .py(2.0)
        .radius(t.r_pill)
        .fill(bg)
        .fluid()
        .child(text(label).font(k.ty.small_medium).color(fg).truncate())
}

pub(crate) fn badge_pill_icon(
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

pub(crate) fn primary_btn(
    key: impl Into<String>,
    label: &str,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    row()
        .key(key.into())
        .px(12.0)
        .py(6.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.brand_fill)
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(on_press)
        .child(text(label).font(k.ty.small_medium).color(t.brand_fill_ink))
}

pub(crate) fn primary_icon_btn(
    key: impl Into<String>,
    icon: &'static Icon,
    icon_size: f32,
    label: &str,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    row()
        .key(key.into())
        .px(12.0)
        .py(6.0)
        .gap(6.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.brand_fill)
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(on_press)
        .child(icons::svg(icon, icon_size, t.brand_fill_ink))
        .child(text(label).font(k.ty.small_medium).color(t.brand_fill_ink))
}

pub(crate) fn secondary_btn(
    key: impl Into<String>,
    label: &str,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    row()
        .key(key.into())
        .px(11.0)
        .py(6.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .hover_fill(k.c.hover)
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(on_press)
        .child(text(label).font(k.ty.small_medium).color(t.text))
}

pub(crate) fn secondary_icon_btn(
    key: impl Into<String>,
    icon: &'static Icon,
    icon_size: f32,
    label: &str,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    row()
        .key(key.into())
        .px(11.0)
        .py(6.0)
        .gap(6.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .hover_fill(k.c.hover)
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(on_press)
        .child(icons::svg(icon, icon_size, t.muted))
        .child(text(label).font(k.ty.small_medium).color(t.text))
}

pub(crate) fn danger_icon_btn(
    key: impl Into<String>,
    icon: &'static Icon,
    icon_size: f32,
    label: &str,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    row()
        .key(key.into())
        .px(11.0)
        .py(6.0)
        .gap(6.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.err_soft)
        .border(1.0, t.err.alpha(0.45))
        .hover_fill(t.err.alpha(0.22))
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(on_press)
        .child(icons::svg(icon, icon_size, t.err))
        .child(text(label).font(k.ty.small_medium).color(t.err))
}

pub(crate) fn compact_btn(
    key: impl Into<String>,
    label: &str,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    row()
        .key(key.into())
        .px(9.0)
        .py(4.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .hover_fill(k.c.hover)
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(on_press)
        .child(text(label).font(k.ty.small_medium).color(t.text))
}

pub(crate) fn compact_icon_btn(
    key: impl Into<String>,
    icon: &'static Icon,
    icon_size: f32,
    label: &str,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    row()
        .key(key.into())
        .px(9.0)
        .py(4.0)
        .gap(5.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .hover_fill(k.c.hover)
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(on_press)
        .child(icons::svg(icon, icon_size, t.muted))
        .child(text(label).font(k.ty.small_medium).color(t.text))
}

pub(crate) fn danger_compact_icon_btn(
    key: impl Into<String>,
    icon: &'static Icon,
    icon_size: f32,
    label: &str,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    row()
        .key(key.into())
        .px(9.0)
        .py(4.0)
        .gap(5.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.err_soft)
        .border(1.0, t.err.alpha(0.42))
        .hover_fill(t.err.alpha(0.22))
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(on_press)
        .child(icons::svg(icon, icon_size, t.err))
        .child(text(label).font(k.ty.small_medium).color(t.err))
}

pub(crate) fn format_tokens(tokens: u64) -> String {
    if tokens >= 1_000_000 {
        format!("{:.2}M", tokens as f64 / 1_000_000.0)
    } else if tokens >= 1_000 {
        format!("{:.1}k", tokens as f64 / 1_000.0)
    } else {
        tokens.to_string()
    }
}
