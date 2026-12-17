
use rune::{
    Cursor, El, SurfaceFit, col, el, row, text,
};
use rune_kit::Kit;

use crate::app_state::{DesktopState, PendingAttachment};
use crate::theme_kit::PocketTokens;
use crate::ui::icons;

use super::{dismiss_icon_button, format_byte_size, truncate_chars};

pub(super) fn render_pending_attachments_row(s: &DesktopState, k: &Kit, t: &PocketTokens) -> El {
    let mut chips = row()
        .key("composer-attachments-row")
        .w_full()
        .flex_wrap()
        .items_center()
        .gap(6.0)
        .pb(6.0);

    for att in &s.pending_attachments {
        chips = chips.child(render_attachment_chip(s, att, k, t));
    }

    chips
}

fn render_attachment_chip(
    s: &DesktopState,
    att: &PendingAttachment,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let local_id = att.local_id;
    let has_err = att.error.is_some();

    let border_color = if has_err {
        t.err.alpha(0.5)
    } else if att.uploading {
        t.warn.alpha(0.35)
    } else {
        t.hair_strong
    };

    let thumb = if let Some(key) = att.preview_key.as_deref()
        && let Some(img) = s.decoded_images.get(key)
    {
        el().size(28.0, 28.0)
            .radius(6.0)
            .clip_rounded(6.0)
            .pixels_fit(img.pixels(), SurfaceFit::Fill)
    } else {
        let icon = if att.mime.starts_with("image/") {
            &icons::EYE
        } else {
            &icons::CLIP
        };
        row()
            .center()
            .size(28.0, 28.0)
            .radius(6.0)
            .fill(t.card_raised)
            .child(icons::svg(icon, 14.0, t.muted))
    };

    let mut meta = row().items_center().gap(5.0).min_w(0.0);
    if att.size > 0 {
        meta = meta.child(
            text(format_byte_size(att.size))
                .font(k.ty.small.mono())
                .color(t.faint),
        );
    }

    if att.uploading {
        meta = meta.child(
            text("uploading…")
                .font(k.ty.small_medium)
                .color(t.warn),
        );
    } else if let Some(err) = &att.error {
        meta = meta.child(
            text(truncate_chars(err, 28))
                .font(k.ty.small_medium)
                .color(t.err)
                .truncate(),
        );
    } else {
        meta = meta.child(el().size(6.0, 6.0).radius(3.0).fill(t.ok));
    }

    let info = col()
        .min_w(0.0)
        .max_w(168.0)
        .gap(1.0)
        .child(
            text(&att.filename)
                .font(k.ty.small_medium)
                .color(if has_err { t.err } else { t.body })
                .truncate(),
        )
        .child(meta);

    row()
        .key(format!("pending-att-{local_id}"))
        .items_center()
        .gap(7.0)
        .pl(5.0)
        .pr(6.0)
        .py(4.0)
        .radius(9.0)
        .fill(if has_err { t.err_soft } else { t.well })
        .border(1.0, border_color)
        .child(thumb)
        .child(info)
        .child(dismiss_icon_button(
            format!("pending-att-remove-{local_id}"),
            "Remove attachment",
            k,
            t,
            move |s: &mut DesktopState| {
                s.pending_attachments.retain(|a| a.local_id != local_id);
            },
        ))
}

pub(super) fn render_inline_files_strip(inline_on: bool, k: &Kit, t: &PocketTokens) -> El {
    let label = if inline_on {
        "Send @files along: On"
    } else {
        "Send @files along: Off"
    };
    let (fill, border, fg) = if inline_on {
        (t.brand_soft, t.brand.alpha(0.45), t.brand)
    } else {
        (t.well, t.hair, t.muted)
    };

    row()
        .key("composer-inline-files-row")
        .w_full()
        .items_center()
        .pt(4.0)
        .child(
            row()
                .key("composer-inline-files-pill")
                .role("button")
                .label(label)
                .help("Include contents of @mentioned files inline with your message")
                .cursor(Cursor::Pointer)
                .hit()
                .preserve_focus_on_press(true)
                .items_center()
                .gap(5.0)
                .px(9.0)
                .py(3.0)
                .radius(t.r_pill)
                .fill(fill)
                .hover_fill(if inline_on { t.brand.alpha(0.22) } else { t.card_raised })
                .border(1.0, border)
                .on_press(|s: &mut DesktopState| {
                    s.composer_inline_files = !s.composer_inline_files;
                })
                .child(icons::svg(&icons::CLIP, 12.5, fg))
                .child(text(label).font(k.ty.small_medium).color(fg)),
        )
}
