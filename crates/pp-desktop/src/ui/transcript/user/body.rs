
use pp_state::ThemeLook;
use rune::{El, col, el, row, text};
use rune_kit::Kit;

use crate::app_state::DesktopState;
use crate::theme_kit::{PocketTokens, mix};

use super::super::TranscriptMetrics;

#[allow(clippy::too_many_arguments)]
pub(super) fn render_user_look_body(
    s: &DesktopState,
    id: u64,
    body: &str,
    pane_key: &str,
    metrics: TranscriptMetrics,
    show_author: bool,
    resolved_author: Option<&str>,
    entry_images_el: Option<El>,
    attachments: Option<El>,
    actions_row: El,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    match s.app.look {
        ThemeLook::Pocket => {
            let mut bubble = col()
                .key(format!("{pane_key}-user-{id}-card"))
                .max_w_frac(0.78)
                .min_w(0.0)
                .px(metrics.card_pad + 2.0)
                .py(metrics.card_pad - 2.0)
                .gap(6.0)
                .radius(t.r_card)
                .fill(t.card_raised)
                .border(1.0, t.hair);

            if show_author && let Some(author) = resolved_author {
                bubble = bubble.child(
                    row()
                        .key(format!("{pane_key}-user-{id}-meta"))
                        .items_center()
                        .gap(6.0)
                        .child(
                            el().key(format!("{pane_key}-user-{id}-badge"))
                                .px(6.0)
                                .py(1.0)
                                .radius(t.r_pill)
                                .fill(t.well)
                                .child(text(author).font(k.ty.small_medium).color(t.muted)),
                        ),
                );
            }

            if !body.is_empty() {
                bubble = bubble.child(
                    text(body)
                        .font(k.ty.body)
                        .color(t.text)
                        .wrap()
                        .wrap_anywhere()
                        .selectable(true)
                        .selection_color(k.selection()),
                );
            }

            if let Some(imgs) = entry_images_el {
                bubble = bubble.child(imgs);
            }

            if let Some(strip) = attachments {
                bubble = bubble.child(strip);
            }

            col()
                .key(format!("{pane_key}-user-{id}"))
                .w_full()
                .min_w(0.0)
                .items_end()
                .gap(3.0)
                .child(bubble)
                .child(actions_row)
        }
        ThemeLook::Lantern => {
            let warm_tint = mix(t.pane, t.brand, if t.is_light { 0.065 } else { 0.06 });
            let editorial_font = k.ty.body.lh(k.ty.body.line_px() * 1.15);

            let mut block = col()
                .key(format!("{pane_key}-user-{id}"))
                .w_full()
                .min_w(0.0)
                .pl(16.0)
                .pr(14.0)
                .py(metrics.card_pad)
                .gap(6.0)
                .radius(t.r_row)
                .fill(warm_tint)
                .border_sides([0.0, 0.0, 0.0, 3.0], t.brand);

            if let Some(author) = resolved_author.filter(|_| show_author) {
                block = block.child(text(author).font(k.ty.small_medium).color(t.brand));
            }

            if !body.is_empty() {
                block = block.child(
                    text(body)
                        .font(editorial_font)
                        .color(t.text)
                        .wrap()
                        .wrap_anywhere()
                        .selectable(true)
                        .selection_color(k.selection()),
                );
            }

            if let Some(imgs) = entry_images_el {
                block = block.child(imgs);
            }

            if let Some(strip) = attachments {
                block = block.child(strip);
            }

            block.child(actions_row)
        }
    }
}

