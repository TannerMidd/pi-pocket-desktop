use rune::{Color, El, col, el, row, text};
use rune_kit::Kit;

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;
use crate::ui::{icons, motion};
use crate::ui::sheets_settings::widgets::sheet_button;

use super::KEY_NEW_FOLDER;

// ---------------------------------------------------------------------------
// Shared Modal Shell
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
pub(crate) fn push_modal<F>(
    overlays: &mut Vec<El>,
    key: &str,
    width: f32,
    max_h: f32,
    top_aligned: bool,
    t: &PocketTokens,
    card: El,
    on_dismiss: F,
) where
    F: Fn(&mut DesktopState) + 'static,
{
    overlays.push(motion::backdrop(
        el().key(format!("{key}-scrim"))
            .absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .fill(t.desk.alpha(0.62))
            .a11y_hidden(),
    ));

    let panel = card
        .key(format!("{key}-panel"))
        .role("dialog")
        .w_full()
        .max_h(max_h)
        .min_h(0.0)
        .shrink()
        .fill(t.card_raised)
        .radius(t.r_window)
        .border(1.0, t.hair_strong)
        .shadow(
            18.0,
            48.0,
            Color::BLACK.alpha(if t.is_light { 0.16 } else { 0.52 }),
        )
        .clip_rounded(t.r_window)
        .modal(true, on_dismiss);
    let panel = if key == "launcher" {
        motion::launcher(panel)
    } else {
        motion::panel(panel)
    };

    let frame = col()
        .key(format!("{key}-frame"))
        .transition(rune::Transition::none())
        .w(width)
        .max_w_frac(0.92)
        .max_h_frac(0.86)
        .min_h(0.0)
        .shrink()
        .child(panel);

    let layer = if top_aligned {
        col().pt(68.0).px(24.0).pb(24.0).items_center()
    } else {
        col().padding(24.0).center()
    };

    overlays.push(motion::layer(
        layer
            .key(format!("{key}-layer"))
            .absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .child(frame),
    ));
}

pub(crate) fn modal_header_with_icon(
    icon: &'static rune::Icon,
    title: &str,
    subtitle: Option<&str>,
    k: &Kit,
    t: &PocketTokens,
    on_close: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let mut title_col = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(2.0)
        .child(text(title).font(k.ty.body_medium).color(t.text));
    if let Some(sub) = subtitle {
        title_col = title_col.child(text(sub).font(k.ty.small).color(t.muted).truncate());
    }

    let icon_badge = row()
        .size(28.0, 28.0)
        .center()
        .radius(t.r_control)
        .fill(t.card)
        .border(1.0, t.hair)
        .child(icons::svg(icon, 14.5, t.brand));

    // X-189: a named keyboard button (Tab stop, Return and Space), as `modal_header`'s.
    let close_btn = sheet_button(
        row()
            .key(format!("modal-close-{title}"))
            .size(26.0, 26.0)
            .center()
            .radius(t.r_control)
            .hover_fill(k.c.hover)
            .help("Close")
            .child(icons::svg(&icons::CLOSE, 14.0, t.muted).a11y_hidden()),
        "Close",
        false,
        k,
        on_close,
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

pub(crate) fn close_active_modal(st: &mut DesktopState) {
    st.app.active_modal = None;
    st.app.preview_palette_id = None;
    st.surface_text_edits.remove(KEY_NEW_FOLDER);
}


// ---------------------------------------------------------------------------
// Shared Primitives & Formatters
// ---------------------------------------------------------------------------

pub(crate) fn checkbox_box(checked: bool, _k: &Kit, t: &PocketTokens) -> El {
    row()
        .size(18.0, 18.0)
        .center()
        .radius(4.0)
        .fill(if checked { t.brand_fill } else { t.well })
        .border(1.0, if checked { t.brand_fill } else { t.hair_strong })
        .child(if checked {
            icons::svg(&icons::CHECK, 11.5, t.brand_fill_ink)
        } else {
            el()
        })
}

pub(crate) fn badge_pill(label: &str, fg: Color, bg: Color, k: &Kit, t: &PocketTokens) -> El {
    el().px(7.0)
        .py(2.0)
        .radius(t.r_pill)
        .fill(bg)
        .fluid()
        .child(text(label).font(k.ty.small_medium).color(fg).truncate())
}

pub(crate) fn primary_button(
    label: &str,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let content = row()
        .px(12.0)
        .py(6.0)
        .radius(t.r_control)
        .fill(t.brand_fill)
        .hover_fill(t.brand_fill_hover)
        .press_fill(t.brand_fill_pressed())
        .motion(motion::control())
        .child(text(label).font(k.ty.small_medium).color(t.brand_fill_ink));
    sheet_button(content, label, false, k, on_press)
}

pub(crate) fn secondary_icon_button(
    icon: &'static rune::Icon,
    label: &str,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let content = row()
        .items_center()
        .gap(5.5)
        .px(11.0)
        .py(6.0)
        .radius(t.r_control)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .hover_fill(k.c.hover)
        .press_fill(k.c.pressed)
        .motion(motion::control())
        .child(icons::svg(icon, 13.0, t.muted).a11y_hidden())
        .child(text(label).font(k.ty.small_medium).color(t.text));
    sheet_button(content, label, false, k, on_press)
}

pub(crate) fn secondary_button(
    label: &str,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let content = row()
        .px(11.0)
        .py(6.0)
        .radius(t.r_control)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .hover_fill(k.c.hover)
        .press_fill(k.c.pressed)
        .motion(motion::control())
        .child(text(label).font(k.ty.small_medium).color(t.text));
    sheet_button(content, label, false, k, on_press)
}

pub(crate) fn path_basename(path: &str) -> &str {
    path.trim_end_matches('/')
        .rsplit('/')
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or(path)
}

pub(crate) fn format_context_window(tokens: u64) -> String {
    if tokens >= 1_000_000 {
        if tokens.is_multiple_of(1_000_000) {
            format!("{}M", tokens / 1_000_000)
        } else {
            format!("{:.1}M", tokens as f64 / 1_000_000.0)
        }
    } else if tokens >= 1_000 {
        format!("{}k", tokens / 1_000)
    } else {
        tokens.to_string()
    }
}

