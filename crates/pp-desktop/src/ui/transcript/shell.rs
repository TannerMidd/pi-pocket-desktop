
use rune::{El, col, el, row, text};
use rune_kit::Kit;

use crate::theme_kit::{PocketTokens, mix};
use crate::ui::icons;

use super::wells::{render_ansi_well, status_pill};

// ---------------------------------------------------------------------------
// Shell, Command & Divider Entries
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
pub(super) fn render_shell_entry(
    id: u64,
    command: &str,
    output: &str,
    status: &str,
    code: Option<i32>,
    truncated: bool,
    pane_key: &str,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let (badge_text, badge_fg, badge_bg) = match code {
        Some(0) => ("exit 0".to_string(), t.ok, t.ok_soft),
        Some(c) => (format!("exit {c}"), t.err, t.err_soft),
        None => {
            let st = status.trim();
            if st.eq_ignore_ascii_case("ok") || st.eq_ignore_ascii_case("done") {
                (st.to_string(), t.ok, t.ok_soft)
            } else if st.eq_ignore_ascii_case("error") || st.eq_ignore_ascii_case("failed") {
                (st.to_string(), t.err, t.err_soft)
            } else if st.eq_ignore_ascii_case("running") {
                ("running".to_string(), t.brand, t.brand_soft)
            } else if !st.is_empty() {
                (st.to_string(), t.muted, t.well)
            } else {
                ("shell".to_string(), t.muted, t.well)
            }
        }
    };

    let header = row()
        .key(format!("{pane_key}-sh-{id}-hdr"))
        .w_full()
        .min_w(0.0)
        .items_center()
        .gap(8.0)
        .px(12.0)
        .py(8.0)
        .fill(t.card)
        .child(icons::svg(&icons::TERMINAL, 13.5, t.brand))
        .child(
            text(command)
                .font(k.ty.mono)
                .color(t.text)
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .truncate(),
        )
        .child(status_pill(
            format!("{pane_key}-sh-{id}-code"),
            &badge_text,
            badge_fg,
            badge_bg,
            k,
            t,
        ));

    let mut card = col()
        .key(format!("{pane_key}-sh-{id}"))
        .w_full()
        .min_w(0.0)
        .radius(t.r_card)
        .fill(t.card)
        .border(
            1.0,
            if code.is_some_and(|c| c != 0) {
                mix(t.hair, t.err, 0.45)
            } else {
                t.hair
            },
        )
        .clip_rounded(t.r_card)
        .child(header);

    if !output.is_empty() {
        card = card.child(
            col()
                .key(format!("{pane_key}-sh-{id}-body"))
                .w_full()
                .min_w(0.0)
                .px(10.0)
                .pb(10.0)
                .pt(2.0)
                .gap(6.0)
                .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
                .child(render_ansi_well(
                    format!("{pane_key}-sh-{id}-ansi"),
                    output,
                    k,
                    t,
                )),
        );
    }

    if truncated {
        card = card.child(
            el().key(format!("{pane_key}-sh-{id}-trunc"))
                .px(12.0)
                .pb(8.0)
                .child(
                    text("Output truncated by server")
                        .font(k.ty.small)
                        .color(t.faint),
                ),
        );
    }

    card
}

