
use pp_protocol::types::WorktreePreview;
use rune::{
    Color, Cursor, El, Icon, TextStyle, col,
    el, row, text,
};
use rune_kit::Kit;

use crate::app_state::DesktopState;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;


use super::close_parity_overlay;

pub(super) fn overlay_edit_text<'a>(s: &'a DesktopState, key: &str, fallback: &'a str) -> &'a str {
    s.surface_text_edits
        .get(key)
        .map(|e| e.text.as_str())
        .unwrap_or(fallback)
}

pub(super) fn truncate_chars(input: &str, max_chars: usize) -> String {
    let trimmed = input.trim();
    let mut chars = trimmed.chars();
    let collected: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{collected}…")
    } else {
        collected
    }
}

pub(super) fn collapse_whitespace(input: &str) -> String {
    let mut out = String::with_capacity(input.len().min(256));
    let mut prev_space = false;
    for ch in input.chars() {
        if ch.is_whitespace() {
            if !prev_space && !out.is_empty() {
                out.push(' ');
                prev_space = true;
            }
        } else {
            out.push(ch);
            prev_space = false;
        }
    }
    out.trim().to_string()
}

pub(super) fn worktree_preview_banner(preview: &WorktreePreview, k: &Kit, t: &PocketTokens) -> El {
    let (accent, bg, label) = if preview.ok {
        (t.ok, t.ok_soft, "Worktree ready")
    } else {
        (t.warn, t.warn_soft, "Worktree unavailable")
    };
    let mut detail_parts: Vec<String> = Vec::new();
    if !preview.status.trim().is_empty() {
        detail_parts.push(preview.status.clone());
    }
    if let Some(branch) = preview.branch.as_deref().filter(|b| !b.is_empty()) {
        detail_parts.push(format!("branch: {branch}"));
    }
    if let Some(path) = preview.path.as_deref().filter(|p| !p.is_empty()) {
        detail_parts.push(path.to_string());
    }
    if let Some(reason) = preview.reason.as_deref().filter(|r| !r.is_empty()) {
        detail_parts.push(reason.to_string());
    }
    let detail = if detail_parts.is_empty() {
        label.to_string()
    } else {
        detail_parts.join(" · ")
    };

    row()
        .w_full()
        .px(10.0)
        .py(7.0)
        .gap(8.0)
        .items_center()
        .radius(t.r_row)
        .fill(bg)
        .border(1.0, accent.alpha(0.38))
        .child(el().size(7.0, 7.0).radius(t.r_pill).fill(accent))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .child(text(detail).font(k.ty.small).color(t.text).wrap()),
        )
}

pub(super) fn empty_state_box(title: &str, subtitle: &str, k: &Kit, t: &PocketTokens) -> El {
    col()
        .w_full()
        .py(34.0)
        .px(20.0)
        .gap(6.0)
        .center()
        .child(text(title).font(k.ty.ui_medium).color(t.text))
        .child(
            col()
                .w_full()
                .min_w(0.0)
                .items_center()
                .child(text(subtitle).font(k.ty.small).color(t.muted).wrap()),
        )
}


// ===========================================================================
// Shared Parity Primitives
// ===========================================================================

pub(super) fn header_icon_badge(icon: &'static Icon, color: Color, t: &PocketTokens) -> El {
    row()
        .size(28.0, 28.0)
        .center()
        .radius(t.r_control)
        .fill(t.well)
        .border(1.0, t.hair)
        .child(icons::svg(icon, 16.0, color))
}

pub(super) fn modal_close_button(key: &str, t: &PocketTokens) -> El {
    row()
        .key(key)
        .size(28.0, 28.0)
        .center()
        .radius(t.r_control)
        .hover_fill(t.card_raised)
        .cursor(Cursor::Pointer)
        .hit()
        .help("Close")
        .on_press(close_parity_overlay)
        .child(icons::svg(&icons::CLOSE, 14.5, t.muted))
}

pub(super) fn parity_modal_header(
    icon: &'static Icon,
    icon_color: Color,
    title: &str,
    subtitle: Option<&str>,
    t: &PocketTokens,
) -> El {
    parity_modal_header_with_actions(icon, icon_color, title, subtitle, Vec::new(), t)
}

pub(super) fn parity_modal_header_with_actions(
    icon: &'static Icon,
    icon_color: Color,
    title: &str,
    subtitle: Option<&str>,
    actions: Vec<El>,
    t: &PocketTokens,
) -> El {
    let mut title_col = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(2.0)
        .child(
            text(title)
                .font(TextStyle::new(15.0, 620.0).lh(19.0))
                .color(t.text)
                .truncate(),
        );
    if let Some(sub) = subtitle {
        title_col = title_col.child(
            text(sub)
                .font(TextStyle::new(12.0, 420.0).lh(16.0))
                .color(t.muted)
                .truncate(),
        );
    }

    let mut hdr = row()
        .w_full()
        .px(18.0)
        .py(14.0)
        .gap(10.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(header_icon_badge(icon, icon_color, t))
        .child(title_col);

    for act in actions {
        hdr = hdr.child(act);
    }

    hdr.child(modal_close_button(&format!("modal-close-{title}"), t))
}

pub(super) fn icon_primary_button(
    icon: &'static Icon,
    label: &str,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    row()
        .px(11.0)
        .py(6.0)
        .gap(5.5)
        .items_center()
        .radius(t.r_control)
        .fill(t.brand_fill)
        .hover_fill(t.brand_fill_hover)
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(on_press)
        .child(icons::svg(icon, 13.0, t.brand_fill_ink))
        .child(text(label).font(k.ty.small_medium).color(t.brand_fill_ink))
}

pub(super) fn trailing_icon_primary_button(
    label: &str,
    icon: &'static Icon,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    row()
        .px(11.0)
        .py(6.0)
        .gap(5.5)
        .items_center()
        .radius(t.r_control)
        .fill(t.brand_fill)
        .hover_fill(t.brand_fill_hover)
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(on_press)
        .child(text(label).font(k.ty.small_medium).color(t.brand_fill_ink))
        .child(icons::svg(icon, 13.0, t.brand_fill_ink))
}

pub(super) fn icon_secondary_button(
    icon: &'static Icon,
    label: &str,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    row()
        .px(10.0)
        .py(5.5)
        .gap(5.5)
        .items_center()
        .radius(t.r_control)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .hover_fill(t.card_raised)
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(on_press)
        .child(icons::svg(icon, 13.0, t.muted))
        .child(text(label).font(k.ty.small_medium).color(t.text))
}

pub(super) fn icon_danger_button(
    icon: &'static Icon,
    label: &str,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    row()
        .px(10.0)
        .py(5.5)
        .gap(5.5)
        .items_center()
        .radius(t.r_control)
        .fill(t.err_soft)
        .border(1.0, t.err.alpha(0.45))
        .hover_fill(t.err.alpha(0.22))
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(on_press)
        .child(icons::svg(icon, 13.0, t.err))
        .child(text(label).font(k.ty.small_medium).color(t.err))
}

pub(super) fn kbd_hint(key_label: &str, desc: &str, k: &Kit, t: &PocketTokens) -> El {
    row()
        .gap(4.0)
        .items_center()
        .child(
            el().px(5.0)
                .py(1.5)
                .radius(4.0)
                .fill(t.well)
                .border(1.0, t.hair)
                .child(
                    text(key_label)
                        .font(TextStyle::new(10.0, 560.0).mono().lh(12.0))
                        .color(t.muted),
                ),
        )
        .child(text(desc).font(k.ty.small).color(t.faint))
}

#[allow(clippy::too_many_arguments)]
pub(super) fn sheet_action_row(
    key: &str,
    icon: &'static Icon,
    label: &str,
    hint: &str,
    danger: bool,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let fg = if danger { t.err } else { t.text };
    let icon_fg = if danger { t.err } else { t.muted };
    let hover = if danger { t.err_soft } else { t.card_raised };
    row()
        .key(key)
        .w_full()
        .px(12.0)
        .py(8.0)
        .gap(10.0)
        .items_center()
        .radius(8.0)
        .hover_fill(hover)
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(on_press)
        .child(icons::svg(icon, 15.0, icon_fg))
        .child(
            text(label)
                .font(k.ty.ui_medium)
                .color(fg)
                .grow(1.0)
                .min_w(0.0)
                .truncate(),
        )
        .child(text(hint).font(k.ty.small).color(t.muted).truncate().max_w(220.0))
        .child(icons::svg(
            &icons::CHEVRON_RIGHT,
            13.0,
            if danger { t.err.alpha(0.75) } else { t.faint },
        ))
}

pub(super) fn pill_choice(
    key: &str,
    label: &str,
    active: bool,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    row()
        .key(key)
        .px(10.0)
        .py(5.0)
        .radius(t.r_pill)
        .fill(if active { t.brand_soft } else { t.well })
        .border(1.0, if active { t.brand.alpha(0.5) } else { t.hair })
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

pub(super) fn summary_stat_tile(
    label: &str,
    value: &str,
    color: Color,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    col()
        .grow(1.0)
        .min_w(0.0)
        .padding(10.0)
        .gap(2.0)
        .radius(t.r_card)
        .fill(t.card)
        .border(1.0, t.hair)
        .child(text(label).font(k.ty.small).color(t.muted).truncate())
        .child(text(value).font(k.ty.ui_medium).color(color).truncate())
}

pub(super) fn kv_line(label: &str, value: &str, k: &Kit, t: &PocketTokens) -> El {
    row()
        .w_full()
        .gap(8.0)
        .items_start()
        .child(text(label).font(k.ty.small_medium).color(t.muted).w(68.0))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .child(text(value).font(k.ty.mono).color(t.body).wrap()),
        )
}
