use rune::{El, ScrollSpec, col, el, row, text};
use rune_kit::{Kit, ScrollBar};

use crate::theme_kit::PocketTokens;
use crate::ui::icons;

use super::widgets::{push_modal, modal_header_with_icon};

// ---------------------------------------------------------------------------
// Keyboard Shortcuts Modal
// ---------------------------------------------------------------------------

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

    let left_items = [
        (icons::mod_chord("K"), "Command Palette / Launcher"),
        (icons::mod_chord("F"), "Find in active session"),
        (icons::mod_chord("R"), "Search prompt history"),
        ("Alt 1..9".to_string(), "Jump to session 1–9"),
        (icons::mod_chord("N"), "New session"),
        (icons::mod_chord("B"), "Fold / expand sidebar"),
        (icons::mod_chord("\\"), "Toggle split pane"),
    ];
    let right_items = [
        ("Alt E".to_string(), "Toggle Files / Changes"),
        ("Alt T".to_string(), "Cycle thinking mode"),
        (icons::mod_chord("M"), "Switch model & reasoning"),
        ("Esc Esc".to_string(), "Stop active Pi run"),
        (icons::mod_chord("/"), "Show keyboard shortcuts"),
        (icons::mod_chord("Enter"), "Send prompt"),
    ];

    let build_col = |title: &str, items: &[(String, &str)]| -> El {
        let mut c = col()
            .grow(1.0)
            .min_w(0.0)
            .gap(8.0)
            .child(text(title).font(k.ty.small_medium).color(t.faint));
        for (keys, desc) in items {
            c = c.child(
                row()
                    .w_full()
                    .px(10.0)
                    .py(7.0)
                    .gap(10.0)
                    .items_center()
                    .justify_between()
                    .radius(t.r_row)
                    .fill(t.card)
                    .border(1.0, t.hair)
                    .child(
                        text(*desc)
                            .font(k.ty.small)
                            .color(t.body)
                            .grow(1.0)
                            .min_w(0.0)
                            .truncate(),
                    )
                    .child(
                        el().px(7.0)
                            .py(2.0)
                            .radius(4.0)
                            .fill(t.well)
                            .border(1.0, t.hair_strong)
                            .child(text(keys.as_str()).font(k.ty.mono).color(t.text)),
                    ),
            );
        }
        c
    };

    let body = row()
        .w_full()
        .padding(16.0)
        .gap(16.0)
        .items_start()
        .child(build_col("NAVIGATION & LAYOUT", &left_items))
        .child(build_col("INSPECTOR & AGENT", &right_items));

    let card = col().w_full().min_h(0.0).child(header).child(
        col()
            .key("shortcuts-scroll")
            .w_full()
            .h(360.0)
            .shrink()
            .min_h(0.0)
            .scroll(ScrollSpec::default())
            .child(body)
            .scroll_bar(k),
    );

    push_modal(
        overlays,
        "shortcuts",
        660.0,
        480.0,
        false,
        t,
        card,
        |st| {
            st.app.active_modal = None;
            st.overlay = None;
        },
    );
}

