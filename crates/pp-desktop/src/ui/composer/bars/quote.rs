
use rune::{
    El, row, text,
};
use rune_kit::Kit;

use crate::app_state::DesktopState;
use crate::theme_kit::PocketTokens;

use super::super::{dismiss_icon_button, single_line_preview};

pub(crate) fn render_quote_strip(entry_id: u64, excerpt: &str, k: &Kit, t: &PocketTokens) -> El {
    let preview = single_line_preview(excerpt, "(quoted passage)");
    row()
        .key("composer-quote-strip")
        .w_full()
        .items_center()
        .gap(8.0)
        .px(10.0)
        .py(5.0)
        .radius(t.r_row)
        .fill(t.card)
        .border_sides([1.0, 1.0, 1.0, 3.0], t.link.alpha(0.75))
        .child(
            text(format!("Quoting #{entry_id}"))
                .font(k.ty.small_medium)
                .color(t.link),
        )
        .child(
            text(preview)
                .font(k.ty.text_xsmall)
                .color(t.muted)
                .truncate()
                .grow(1.0),
        )
        .child(dismiss_icon_button(
            "composer-quote-dismiss".to_string(),
            "Clear quote",
            k,
            t,
            |s: &mut DesktopState| {
                s.app.quoted_entry = None;
            },
        ))
}
