use rune::{El, ScrollSpec, col, el, row, text};
use rune_kit::Kit;

use crate::app_state::{DesktopState, assistant_enabled};
use crate::assistant_shortcut::{host_key_platform, shortcut_chords};
use crate::keys::{SHORTCUT_TABLE, ShortcutGroup, ShortcutId, format_shortcut_keys};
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
        .radius(t.r_pill)
        .fill(t.well)
        .border(1.0, t.hair_strong)
        .child(text(chord).font(k.ty.mono).color(t.text))
}

/// Renders chords as keycap chips with plain muted `"or"` / `"…"` separators (matching `web/sheets/shortcuts.js`).
fn render_chords(spec: &str, k: &Kit, t: &PocketTokens) -> El {
    let formatted = format_shortcut_keys(spec);
    let mut strip = row()
        .gap(8.0)
        .max_w_frac(0.56)
        .justify_end()
        .items_center()
        .flex_wrap();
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
            strip = strip.child(text(label).font(k.ty.ui).color(t.muted));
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

pub(crate) fn push_shortcuts(overlays: &mut Vec<El>, s: &DesktopState, k: &Kit, t: &PocketTokens) {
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

    let mut body = col().w_full().min_w(0.0).padding(28.0).gap(20.0);

    for &group in ShortcutGroup::ALL {
        let mut section = col()
            .key(format!("shortcuts-group-{}", group.label()))
            .w_full()
            .min_w(0.0)
            .gap(8.0)
            .child(text(group.label()).font(k.ty.body_medium).color(t.text));

        for entry in SHORTCUT_TABLE.iter().filter(|e| {
            e.group == group
                && s.app.action_available(match e.id {
                    ShortcutId::AltBrowser => "toggle-browser",
                    ShortcutId::AltPip => "toggle-pip",
                    _ => "",
                })
        }) {
            section = section.child(
                row()
                    .key(format!("shortcut-row-{}", entry.key_id))
                    .w_full()
                    .min_w(0.0)
                    .px(16.0)
                    .py(10.0)
                    .gap(12.0)
                    .items_center()
                    .justify_between()
                    .radius(t.r_row)
                    .fill(t.card)
                    .border(1.0, t.hair)
                    .child(
                        text(entry.description)
                            .font(k.ty.ui)
                            .color(t.body)
                            .grow(1.0)
                            .flow(),
                    )
                    .child(render_chords(entry.keys, k, t)),
            );
        }

        if group == ShortcutGroup::Panels && assistant_enabled(s) {
            let platform = host_key_platform();
            let chords = shortcut_chords(&s.resolved_assistant_shortcut(platform), platform);
            section = section.child(
                row()
                    .key("shortcut-row-assistant-hold")
                    .w_full()
                    .min_w(0.0)
                    .px(16.0)
                    .py(10.0)
                    .gap(12.0)
                    .items_center()
                    .justify_between()
                    .radius(t.r_row)
                    .fill(t.card)
                    .border(1.0, t.hair)
                    .child(
                        text("Hold to talk to PiP (Assistant mode)")
                            .font(k.ty.ui)
                            .color(t.body)
                            .grow(1.0)
                            .flow(),
                    )
                    .child(render_chords(&chords, k, t)),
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
            .child(text("Launcher prefixes:").font(k.ty.ui).color(t.muted))
            .child(render_chord_chip(">", k, t))
            .child(text("actions,").font(k.ty.ui).color(t.muted))
            .child(render_chord_chip("@", k, t))
            .child(text("sessions,").font(k.ty.ui).color(t.muted))
            .child(render_chord_chip("#", k, t))
            .child(text("themes.").font(k.ty.ui).color(t.muted)),
    );

    let card = col().w_full().min_h(0.0).child(header).child(
        col()
            .key("shortcuts-scroll")
            .w_full()
            .max_h(720.0)
            .shrink()
            .min_h(0.0)
            .scroll(ScrollSpec::default())
            .child(body)
            .pocket_scroll_bar(k),
    );

    push_modal(overlays, "shortcuts", 800.0, 820.0, false, t, card, |st| {
        st.app.active_modal = None;
        st.overlay = None;
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_state::DesktopState;
    use crate::text_flow::check::{assert_no_horizontal_overflow, rect_of};
    use pp_state::ActiveModal;
    use rune::{Env, Runtime};

    #[test]
    fn shortcut_rows_fit_the_inset_list_at_desktop_sizes() {
        for viewport in [(860.0, 560.0), (1920.0, 1080.0)] {
            let mut st = DesktopState::new_with_demo(None, None, true);
            st.apply_scene("chat");
            st.app.active_modal = Some(ActiveModal::Shortcuts);
            let mut rt = Runtime::new(st, crate::ui::render_root, viewport, Env::new(true, 1.0));
            rt.frame(0.0);
            rt.frame(0.6);
            assert_no_horizontal_overflow(&rt, "shortcuts-panel", "Keyboard shortcuts");
            let panel = rect_of(&rt, "shortcuts-panel");
            let scroll = rect_of(&rt, "shortcuts-scroll");
            assert!(panel[2] >= 720.0 && scroll[1] + scroll[3] <= panel[1] + panel[3] + 1.0);
            for entry in SHORTCUT_TABLE {
                let row = rect_of(&rt, &format!("shortcut-row-{}", entry.key_id));
                assert!(row[0] - panel[0] >= 24.0 && row[3] >= 40.0);
            }
        }
    }
}
