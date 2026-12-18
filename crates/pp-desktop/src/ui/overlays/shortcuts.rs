use rune::{El, ScrollSpec, col, el, row, text};
use rune_kit::Kit;

use crate::keys::{SHORTCUT_TABLE, ShortcutGroup, format_shortcut_keys};
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketScrollBar, PocketTokens};
use crate::ui::icons;

use super::widgets::{modal_header_with_icon, push_modal};

// ---------------------------------------------------------------------------
// Keyboard Shortcuts Modal (rendered from `keys::SHORTCUT_TABLE`, P-037)
// ---------------------------------------------------------------------------

fn render_chord_chip(chord: &str, k: &Kit, t: &PocketTokens) -> El {
    el().px(7.0)
        .py(2.0)
        .radius(4.0)
        .fill(t.well)
        .border(1.0, t.hair_strong)
        .child(text(chord).font(k.ty.mono).color(t.text))
}

/// Renders chords as keycap chips with plain muted `"or"` / `"…"` separators (matching `web/sheets/shortcuts.js`).
fn render_chords(spec: &str, k: &Kit, t: &PocketTokens) -> El {
    let formatted = format_shortcut_keys(spec);
    let mut strip = row().gap(5.0).items_center().flex_wrap();
    let mut rest = formatted.as_str();
    loop {
        let next_or = rest.find(" or ").map(|i| (i, " or ", "or"));
        let next_ell = rest.find(" … ").map(|i| (i, " … ", "…"));
        let split = match (next_or, next_ell) {
            (Some(a), Some(b)) => Some(if a.0 <= b.0 { a } else { b }),
            (a, b) => a.or(b),
        };
        if let Some((idx, sep, label)) = split {
            let head = rest[..idx].trim();
            if !head.is_empty() {
                strip = strip.child(render_chord_chip(head, k, t));
            }
            strip = strip.child(text(label).font(k.ty.small).color(t.muted));
            rest = &rest[idx + sep.len()..];
        } else {
            let tail = rest.trim();
            if !tail.is_empty() {
                strip = strip.child(render_chord_chip(tail, k, t));
            }
            break;
        }
    }
    strip
}

pub(crate) fn push_shortcuts(overlays: &mut Vec<El>, k: &Kit, t: &PocketTokens) {
    let header = modal_header_with_icon(
        &icons::KEYBOARD,
        "Keyboard Shortcuts",
        Some("Global hotkeys and workspace navigation"),
        k,
        t,
        |st| {
            st.app.active_modal = None;
            st.overlay = None;
        },
    );

    let mut body = col().w_full().min_w(0.0).padding(16.0).gap(14.0);

    for &group in ShortcutGroup::ALL {
        let mut section = col()
            .key(format!("shortcuts-group-{}", group.label()))
            .w_full()
            .min_w(0.0)
            .gap(6.0)
            .child(
                text(group.label())
                    .font(k.ty.small_medium)
                    .color(t.faint),
            );

        for entry in SHORTCUT_TABLE.iter().filter(|e| e.group == group) {
            section = section.child(
                row()
                    .key(format!("shortcut-row-{}", entry.key_id))
                    .w_full()
                    .min_w(0.0)
                    .px(10.0)
                    .py(7.0)
                    .gap(12.0)
                    .items_center()
                    .justify_between()
                    .radius(t.r_row)
                    .fill(t.card)
                    .border(1.0, t.hair)
                    .child(
                        text(entry.description)
                            .font(k.ty.small)
                            .color(t.body)
                            .grow(1.0)
                            .flow(),
                    )
                    .child(render_chords(entry.keys, k, t)),
            );
        }

        body = body.child(section);
    }

    body = body.child(
        row()
            .key("shortcuts-launcher-prefixes")
            .w_full()
            .min_w(0.0)
            .pt(2.0)
            .gap(6.0)
            .items_center()
            .flex_wrap()
            .child(text("Launcher prefixes:").font(k.ty.small).color(t.muted))
            .child(render_chord_chip(">", k, t))
            .child(text("actions,").font(k.ty.small).color(t.muted))
            .child(render_chord_chip("@", k, t))
            .child(text("sessions,").font(k.ty.small).color(t.muted))
            .child(render_chord_chip("#", k, t))
            .child(text("themes.").font(k.ty.small).color(t.muted)),
    );

    let card = col().w_full().min_h(0.0).child(header).child(
        col()
            .key("shortcuts-scroll")
            .w_full()
            .max_h(460.0)
            .shrink()
            .min_h(0.0)
            .scroll(ScrollSpec::default())
            .child(body)
            .pocket_scroll_bar(k),
    );

    push_modal(
        overlays,
        "shortcuts",
        640.0,
        560.0,
        false,
        t,
        card,
        |st| {
            st.app.active_modal = None;
            st.overlay = None;
        },
    );
}

