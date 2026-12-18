
use pp_protocol::types::ConversationId;
use rune::{
    Color, Cursor, El, SurfaceFit, col, el, row, text,
};
use rune_kit::Kit;

use crate::app_state::{DesktopState, PendingAttachment};
use crate::theme_kit::PocketTokens;
use crate::ui::icons;

use super::{dismiss_icon_button, format_byte_size, is_dismiss_disabled, truncate_chars};

pub(super) fn render_pending_attachments_row(
    s: &DesktopState,
    room_id: ConversationId,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let mut chips = row()
        .key("composer-attachments-row")
        .w_full()
        .flex_wrap()
        .items_center()
        .gap(6.0)
        .pb(6.0);

    for att in &s.pending_attachments {
        chips = chips.child(render_attachment_chip(s, room_id, att, k, t));
    }

    chips
}

fn render_attachment_chip(
    s: &DesktopState,
    room_id: ConversationId,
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

    let mut chip = row()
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
        .child(info);

    if has_err && !att.uploading {
        let disabled = is_dismiss_disabled();
        let retry_base = row()
            .key(format!("pending-att-retry-{local_id}"))
            .role("button")
            .label(format!("Retry {}", att.filename))
            .help("Retry uploading this attachment")
            .items_center()
            .px(6.0)
            .py(2.0)
            .radius(t.r_row)
            .fill(Color::TRANSPARENT);
        let retry_btn = if disabled {
            retry_base
                .disabled(true)
                .cursor(Cursor::NotAllowed)
                .hit()
                .child(text("Retry").font(k.ty.small_medium).color(t.faint))
        } else {
            retry_base
                .cursor(Cursor::Pointer)
                .hit()
                .focusable(true)
                .hover_fill(k.c.hover)
                .on_press(move |s: &mut DesktopState| {
                    s.retry_attachment_upload(room_id, local_id);
                })
                .child(text("Retry").font(k.ty.small_medium).color(t.link))
        };
        chip = chip.child(retry_btn);
    }

    chip.child(dismiss_icon_button(
        format!("pending-att-remove-{local_id}"),
        "Remove attachment",
        k,
        t,
        move |s: &mut DesktopState| {
            s.remove_pending_attachment(local_id);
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

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use rune::{Cx, El, Env, Runtime, col};

    use crate::app_state::DesktopState;
    use crate::text_flow::check::assert_no_horizontal_overflow;
    use crate::theme_kit::build_kit_cached_for_state;
    use crate::ui::composer::render_composer;
    use crate::worker::BackendCommand;

    fn composer_view(s: &DesktopState, _: &mut Cx<DesktopState>) -> El {
        let k = build_kit_cached_for_state(s);
        let room = s.app.active_room().expect("active demo room");
        col()
            .key("test-att-root")
            .w_full()
            .child(render_composer(s, room, &k))
    }

    #[test]
    fn b224a_p127_failed_chip_shows_retry_button_and_resends_upload() {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;

        let file_path = PathBuf::from("/tmp/b224a-retry-sample.png");
        st.enqueue_attachment_upload(101, file_path.clone());
        let first_cmd = rx.try_recv().expect("initial UploadAttachment");
        let local_id = match first_cmd {
            BackendCommand::UploadAttachment {
                conv_id: 101,
                local_id,
                path,
            } => {
                assert_eq!(path, file_path);
                local_id
            }
            other => panic!("unexpected initial command: {other:?}"),
        };

        // Simulate upload failure.
        let att = st
            .pending_attachments
            .of_mut(101)
            .iter_mut()
            .find(|a| a.local_id == local_id)
            .expect("pending attachment");
        att.uploading = false;
        att.error = Some("Network timeout".into());

        let retry_key = format!("pending-att-retry-{local_id}");
        let mut rt = Runtime::new(st, composer_view, (640.0, 400.0), Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }

        assert!(
            rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some(retry_key.as_str())),
            "P-127: failed attachment chip must render a Retry button"
        );
        assert_no_horizontal_overflow(
            &rt,
            "composer-attachments-row",
            "failed attachment chip with Retry at 640",
        );

        // Also verify narrow width layout with Retry button.
        let mut st_narrow = DesktopState::new_with_demo(None, None, true);
        st_narrow.apply_scene("chat");
        st_narrow.enqueue_attachment_upload(
            101,
            PathBuf::from("/tmp/very-long-attachment-filename-that-truncates-cleanly.png"),
        );
        if let Some(a) = st_narrow.pending_attachments.of_mut(101).first_mut() {
            a.uploading = false;
            a.error = Some("Upload failed: server rejected payload".into());
        }
        let mut rt_narrow = Runtime::new(st_narrow, composer_view, (360.0, 400.0), Env::new(true, 1.0));
        for step in 0..4 {
            rt_narrow.frame(step as f64 * 0.5);
        }
        assert_no_horizontal_overflow(
            &rt_narrow,
            "composer-attachments-row",
            "failed attachment chip with Retry at 360",
        );

        // Press Retry -> chip returns to uploading state and sends UploadAttachment again.
        rt.click(&retry_key);
        rt.frame(2.5);

        let retry_cmd = rx
            .try_recv()
            .expect("P-127: pressing Retry must send UploadAttachment again");
        assert!(
            matches!(
                retry_cmd,
                BackendCommand::UploadAttachment {
                    conv_id: 101,
                    local_id: lid,
                    ref path,
                } if lid == local_id && *path == file_path
            ),
            "P-127: Retry must resend UploadAttachment with the same file, got {retry_cmd:?}"
        );
        let att_after = rt
            .state
            .pending_attachments
            .of(101)
            .iter()
            .find(|a| a.local_id == local_id)
            .expect("attachment still present after retry");
        assert!(att_after.uploading, "P-127: retried attachment must be uploading");
        assert!(att_after.error.is_none(), "P-127: retried attachment must clear error");
        assert!(
            !rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some(retry_key.as_str())),
            "P-127: Retry button must hide while re-uploading"
        );
    }
}
