
use pp_protocol::types::ConversationId;
use rune::{
    Color, Cursor, El, SurfaceFit, col, el, row, text,
};
use rune_kit::{Kit, headless};

use crate::app_state::{
    DesktopState, PendingAttachment, restored_attachment_preview_key, restored_image_upload_path,
};
use crate::theme_kit::PocketTokens;
use crate::ui::icons;
use crate::ui::sheets_settings::widgets::{kit_focus_ring, sheet_toggle};

use super::{dismiss_icon_button, format_byte_size, truncate_chars};

/// Pending attachment chips of conversation `conv_id`, for a surface that is not the main composer
/// (PiP, P-213).
pub(crate) fn render_attachment_chips_for(
    s: &DesktopState,
    conv_id: ConversationId,
    row_key: &str,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let mut chips = row()
        .key(row_key.to_string())
        .w_full()
        .min_w(0.0)
        .flex_wrap()
        .items_center()
        .gap(6.0)
        .pb(6.0);
    for att in s.pending_attachments.of(conv_id) {
        chips = chips.child(render_attachment_chip(s, conv_id, att, false, k, t));
    }
    chips
}

pub(super) fn render_pending_attachments_row(
    s: &DesktopState,
    room_id: ConversationId,
    sending: bool,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let mut chips = row()
        .key("composer-attachments-row")
        .transition(rune::Transition::none())
        .w_full()
        .flex_wrap()
        .items_center()
        .gap(6.0)
        .pb(6.0);

    for att in &s.pending_attachments {
        chips = chips.child(render_attachment_chip(s, room_id, att, sending, k, t));
    }

    chips
}

fn render_attachment_chip(
    s: &DesktopState,
    room_id: ConversationId,
    att: &PendingAttachment,
    disabled: bool,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let radius = k.ext::<pp_design::DesignTokens>().radius;
    let local_id = att.local_id;
    let has_err = att.error.is_some();

    let border_color = if has_err {
        t.err.alpha(0.5)
    } else if att.uploading {
        t.warn.alpha(0.35)
    } else {
        t.hair_strong
    };

    let fallback_key = restored_image_upload_path(att).map(|path| {
        let key = restored_attachment_preview_key(room_id, path);
        if !s.decoded_images.contains_key(&key) && !s.image_fetch_failed.contains(&key) {
            s.request_file_image(room_id, path);
        }
        key
    });
    let preview_key = att.preview_key.as_deref().or(fallback_key.as_deref());

    let thumb = if let Some(key) = preview_key
        && let Some(img) = s.decoded_images.get(key)
        && img.error().is_none()
    {
        el().key(format!("pending-att-thumb-{local_id}"))
            .size(28.0, 28.0)
            .radius(radius.tag)
            .clip_rounded(radius.tag)
            .pixels_fit(img.pixels(), SurfaceFit::Fill)
    } else {
        let icon = if att.mime.starts_with("image/") {
            &icons::EYE
        } else {
            &icons::CLIP
        };
        row()
            .key(format!("pending-att-icon-{local_id}"))
            .center()
            .size(28.0, 28.0)
            .radius(radius.tag)
            .fill(t.card_raised)
            .child(icons::svg(icon, 14.0, t.muted).a11y_hidden())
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
        meta = meta.child(el().size(6.0, 6.0).radius(radius.pill).fill(t.ok));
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
        .motion(crate::ui::motion::control())
        .items_center()
        .gap(7.0)
        .pl(5.0)
        .pr(6.0)
        .py(4.0)
        .radius(radius.row)
        .fill(if has_err { t.err_soft } else { t.well })
        .border(1.0, border_color)
        .child(thumb)
        .child(info);

    if has_err && !att.uploading {
        let retry_label = format!("Retry {}", att.filename);
        let retry_base = row()
            .key(format!("pending-att-retry-{local_id}"))
            .help("Retry uploading this attachment")
            .center()
            .min_w(24.0)
            .min_h(24.0)
            .px(6.0)
            .py(2.0)
            .radius(t.r_row)
            .fill(Color::TRANSPARENT);
        let retry_btn = if disabled {
            let body = retry_base
                .cursor(Cursor::NotAllowed)
                .hit()
                .child(text("Retry").font(k.ty.small_medium).color(t.faint));
            headless::Button::new(body)
                .label(retry_label)
                .disabled(true)
                .build()
        } else {
            let body = kit_focus_ring(
                retry_base
                    .cursor(Cursor::Pointer)
                    .hit()
                    .hover_fill(k.c.hover)
                    .child(text("Retry").font(k.ty.small_medium).color(t.link)),
                k,
            );
            headless::Button::new(body)
                .label(retry_label)
                .press_on_return(true)
                .on_press(move |s: &mut DesktopState| {
                    s.retry_attachment_upload(room_id, local_id);
                })
                .build()
        };
        chip = chip.child(retry_btn);
    }

    crate::ui::motion::loaded(chip.child(dismiss_icon_button(
        format!("pending-att-remove-{local_id}"),
        "Remove attachment",
        disabled,
        k,
        t,
        move |s: &mut DesktopState| {
            s.remove_pending_attachment(local_id);
        },
    )))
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

    let pill_visual = row()
        .key("composer-inline-files-pill")
        .help("Include contents of @mentioned files inline with your message")
        .preserve_focus_on_press(true)
        .min_w(24.0)
        .min_h(24.0)
        .items_center()
        .gap(5.0)
        .px(9.0)
        .py(3.0)
        .radius(t.r_pill)
        .fill(fill)
        .hover_fill(if inline_on { t.brand.alpha(0.22) } else { t.card_raised })
        .border(1.0, border)
        .child(icons::svg(&icons::CLIP, 12.5, fg).a11y_hidden())
        .child(text(label).font(k.ty.small_medium).color(fg));

    row()
        .key("composer-inline-files-row")
        .w_full()
        .items_center()
        .pt(4.0)
        .child(sheet_toggle(
            pill_visual,
            label,
            None,
            inline_on,
            k,
            |s: &mut DesktopState| {
                s.composer_inline_files = !s.composer_inline_files;
            },
        ))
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
    fn attachment_fades_once_without_replaying_on_upload_change() {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        let mut rt = Runtime::new(st, composer_view, (640.0, 400.0), Env::new(true, 1.0));
        rt.frame(0.0);
        rt.update(|s, tx| {
            s.enqueue_attachment_upload(101, PathBuf::from("example.txt"));
            tx.instant();
        });
        let id = rt.state.pending_attachments.of(101)[0].local_id;
        let key = format!("pending-att-{id}");
        rt.frame(0.0);
        assert!(rt.presented(&key).unwrap().1 < 0.1);
        rt.frame(0.2);
        rt.update(|s, _| {
            let att = &mut s.pending_attachments.of_mut(101)[0];
            att.uploading = false;
            att.error = Some("Upload failed".into());
        });
        rt.frame(0.0);
        assert_eq!(rt.presented(&key).unwrap().1, 1.0);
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

    const T86_PNG_1X1: &[u8] = &[
        0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44,
        0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f,
        0x15, 0xc4, 0x89, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0x60,
        0x60, 0x60, 0xf8, 0x0f, 0x00, 0x01, 0x04, 0x01, 0x00, 0x5f, 0xe5, 0xc3, 0x4b, 0x00, 0x00,
        0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
    ];

    fn t86_drain_file_fetches(
        rx: &mut tokio::sync::mpsc::UnboundedReceiver<BackendCommand>,
    ) -> Vec<BackendCommand> {
        let mut out = Vec::new();
        while let Ok(cmd) = rx.try_recv() {
            if matches!(cmd, BackendCommand::FetchFileImage { .. }) {
                out.push(cmd);
            }
        }
        out
    }

    #[inline(never)]
    fn t86_restored_attachment_runtime(
        attachments: Vec<pp_state::KeptAttachment>,
    ) -> (
        Runtime<DesktopState>,
        tokio::sync::mpsc::UnboundedReceiver<BackendCommand>,
        Vec<u64>,
    ) {
        use std::collections::HashMap;

        use pp_protocol::types::{GuardStatus, HelloPayload, ServerEvent, ServerMeta, UserInfo};
        use pp_state::{LocalPrefs, ScopedPrefs};

        use crate::worker::BackendEvent;

        const ORIGIN: &str = "http://127.0.0.1:4086";

        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, false);
        st.app.server_url = ORIGIN.into();

        let mut kept_map = HashMap::new();
        kept_map.insert(101, attachments);
        let prefs = LocalPrefs {
            scopes: vec![ScopedPrefs {
                origin: ORIGIN.into(),
                person: "alice".into(),
                attachments: kept_map,
                ..ScopedPrefs::default()
            }],
            ..LocalPrefs::default()
        };
        st.hydrate_from_prefs(prefs);

        st.take_backend_event(BackendEvent::Server(ServerEvent::Connected {
            url: ORIGIN.into(),
        }));
        let server: ServerMeta =
            serde_json::from_value(serde_json::json!({ "now": 5_000 })).expect("server meta");
        st.take_backend_event(BackendEvent::Server(ServerEvent::Hello(Box::new(
            HelloPayload {
                connection: "conn-t86".into(),
                user: UserInfo {
                    id: "alice".into(),
                    name: "Alice".into(),
                    role: "owner".into(),
                    sessions: None,
                },
                users: Vec::new(),
                models: Vec::new(),
                guard: GuardStatus::default(),
                server,
                folder_favorites: Vec::new(),
                themes: Vec::new(),
            },
        ))));

        let mut room = pp_state::RoomState::default();
        room.header.id = 101;
        st.app.rooms.insert(101, room);
        st.app.active_session = Some(101);
        st.pending_attachments.show(Some(101));

        // Drop non-file commands produced during Hello (e.g. extensions/trust) without dropping
        // any file image fetches triggered during restore.
        let mut kept_fetches = Vec::new();
        while let Ok(cmd) = rx.try_recv() {
            if matches!(cmd, BackendCommand::FetchFileImage { .. }) {
                kept_fetches.push(cmd);
            }
        }
        assert!(
            kept_fetches.is_empty(),
            "unexpected file fetch before composer renders: {kept_fetches:?}"
        );

        let local_ids: Vec<u64> = st
            .pending_attachments
            .of(101)
            .iter()
            .map(|a| a.local_id)
            .collect();
        assert!(
            !local_ids.is_empty(),
            "X-62: restored attachments must be present after Hello"
        );

        let mut rt = Runtime::new(st, composer_view, (640.0, 400.0), Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }
        (rt, rx, local_ids)
    }

    #[inline(never)]
    async fn t86_run_mock_file_fetch(
        status: &str,
        content_type: &str,
        body: Vec<u8>,
        cmd: BackendCommand,
    ) -> (
        String,
        Vec<crate::worker::BackendEvent>,
        Vec<pp_protocol::ServerEvent>,
    ) {
        use std::collections::HashMap;
        use std::sync::{Arc, Mutex};

        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind local mock server");
        let addr = listener.local_addr().expect("local addr");
        let status = status.to_string();
        let content_type = content_type.to_string();

        let server = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.expect("accept");
            let mut buf = vec![0u8; 4096];
            let n = sock.read(&mut buf).await.expect("read");
            let req = String::from_utf8_lossy(&buf[..n]).to_string();
            let first_line = req.lines().next().unwrap_or("").to_string();
            let resp = format!(
                "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            sock.write_all(resp.as_bytes()).await.expect("write hdr");
            sock.write_all(&body).await.expect("write body");
            first_line
        });

        let client = pp_protocol::PocketClient::new(format!("http://{addr}"), "test-token")
            .expect("client");
        let bg = Arc::new(Mutex::new(HashMap::new()));
        let backend_events = Arc::new(Mutex::new(Vec::new()));
        let server_events = Arc::new(Mutex::new(Vec::new()));
        let b_cb = backend_events.clone();
        let emit: Arc<dyn Fn(crate::worker::BackendEvent) + Send + Sync> = Arc::new(move |ev| {
            b_cb.lock().unwrap().push(ev);
        });
        let s_cb = server_events.clone();
        let emit_srv: Arc<dyn Fn(pp_protocol::ServerEvent) + Send + Sync> = Arc::new(move |ev| {
            s_cb.lock().unwrap().push(ev);
        });

        crate::worker::dispatch::execute_command(
            client,
            None,
            0,
            bg,
            cmd,
            &emit,
            &emit_srv,
        )
        .await;

        let req_line = server.await.expect("mock server done");
        let b_out = std::mem::take(&mut *backend_events.lock().unwrap());
        let s_out = std::mem::take(&mut *server_events.lock().unwrap());
        (req_line, b_out, s_out)
    }

    #[tokio::test]
    async fn t86_x191_restored_image_chip_loads_thumbnail() {
        let (mut rt, mut rx, local_ids) = t86_restored_attachment_runtime(vec![
            pp_state::KeptAttachment {
                path: "/uploads/restored.png".into(),
                name: "restored.png".into(),
                mime: "image/png".into(),
                size: T86_PNG_1X1.len() as u64,
            },
        ]);
        let local_id = local_ids[0];

        let fetches = t86_drain_file_fetches(&mut rx);
        assert_eq!(
            fetches.len(),
            1,
            "X-191: restored image chip must dispatch FetchFileImage once, got {fetches:?}"
        );
        let fetch_cmd = fetches.into_iter().next().unwrap();
        assert!(
            matches!(
                &fetch_cmd,
                BackendCommand::FetchFileImage {
                    conv_id: 101,
                    path,
                } if path == "/uploads/restored.png"
            ),
            "X-191: expected FetchFileImage for /uploads/restored.png, got {fetch_cmd:?}"
        );

        // Additional frames while the fetch is in flight must not re-dispatch.
        for step in 4..8 {
            rt.frame(step as f64 * 0.5);
        }
        assert!(
            t86_drain_file_fetches(&mut rx).is_empty(),
            "X-191: restored image fetch must be deduplicated across frames"
        );

        // Execute the command through the real worker against a mock server returning PNG bytes.
        let (req_line, backend_events, server_events) = t86_run_mock_file_fetch(
            "200 OK",
            "image/png",
            T86_PNG_1X1.to_vec(),
            fetch_cmd,
        )
        .await;
        assert!(
            req_line.starts_with("GET ")
                && req_line.contains("c/101/file?path=")
                && req_line.contains("restored.png"),
            "X-191: FetchFileImage must call session file bytes route, got {req_line:?}"
        );
        assert!(
            server_events.is_empty(),
            "X-191: successful fetch must not emit server error events: {server_events:?}"
        );

        for ev in backend_events {
            rt.update(|s, _| s.take_backend_event(ev));
        }

        let expected_key = "file:101:/uploads/restored.png";
        let decoded = rt
            .state
            .decoded_images
            .get(expected_key)
            .expect("X-191: image bytes must be decoded into decoded_images");
        assert_eq!(
            decoded.wait().expect("X-191: mock PNG decodes"),
            [1, 1],
            "X-191: decoded thumbnail dimensions"
        );
        assert_eq!(
            rt.state.pending_attachments.of(101)[0]
                .preview_key
                .as_deref(),
            Some(expected_key),
            "X-191: restored image chip must set preview_key once loaded"
        );

        for step in 8..12 {
            rt.frame(step as f64 * 0.5);
        }

        let thumb_key = format!("pending-att-thumb-{local_id}");
        let icon_key = format!("pending-att-icon-{local_id}");
        assert!(
            rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some(thumb_key.as_str())),
            "X-191: restored image chip must render its thumbnail once decoded"
        );
        assert!(
            !rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some(icon_key.as_str())),
            "X-191: fallback icon must be replaced by the thumbnail"
        );
        assert!(
            rt.elements()
                .iter()
                .any(|e| !e.exiting && e.text.as_deref() == Some("restored.png")),
            "X-191: restored image chip must still display its filename"
        );
        assert!(
            rt.state.app.notices.is_empty(),
            "X-191: loading a restored thumbnail must not push any notice"
        );
        assert_no_horizontal_overflow(
            &rt,
            "composer-attachments-row",
            "T-86 restored image chip with thumbnail at 640",
        );
        assert!(
            rt.duplicate_keys().is_empty(),
            "T-86 duplicate keys: {:?}",
            rt.duplicate_keys()
        );
    }

    #[tokio::test]
    async fn t86_x191_missing_file_keeps_plain_chip() {
        let (mut rt, mut rx, local_ids) = t86_restored_attachment_runtime(vec![
            pp_state::KeptAttachment {
                path: "/uploads/missing.png".into(),
                name: "missing.png".into(),
                mime: "image/png".into(),
                size: 512,
            },
        ]);
        let local_id = local_ids[0];

        let fetches = t86_drain_file_fetches(&mut rx);
        assert_eq!(
            fetches.len(),
            1,
            "X-191: restored image chip must try fetching its server path once, got {fetches:?}"
        );
        let fetch_cmd = fetches.into_iter().next().unwrap();

        let (_req_line, backend_events, server_events) = t86_run_mock_file_fetch(
            "404 Not Found",
            "text/plain",
            b"Not found".to_vec(),
            fetch_cmd,
        )
        .await;
        assert!(
            server_events.is_empty(),
            "X-191: missing file must not emit ActionError/toast: {server_events:?}"
        );
        assert!(
            backend_events.iter().any(|ev| matches!(
                ev,
                crate::worker::BackendEvent::ImageFetchFailed { key }
                    if key == "file:101:/uploads/missing.png"
            )),
            "X-191: missing file must emit ImageFetchFailed, got {backend_events:?}"
        );

        for ev in backend_events {
            rt.update(|s, _| s.take_backend_event(ev));
        }
        for step in 4..8 {
            rt.frame(step as f64 * 0.5);
        }

        assert!(
            rt.state.app.notices.is_empty(),
            "X-191: missing restored image file must not show an error toast"
        );
        let att = &rt.state.pending_attachments.of(101)[0];
        assert!(
            att.preview_key.is_none(),
            "X-191: missing file must leave preview_key None"
        );
        assert!(
            att.error.is_none(),
            "X-191: missing file must not mark attachment chip as upload-failed"
        );
        assert!(
            t86_drain_file_fetches(&mut rx).is_empty(),
            "X-191: missing file must not retry-fetch in a loop"
        );

        let thumb_key = format!("pending-att-thumb-{local_id}");
        let icon_key = format!("pending-att-icon-{local_id}");
        let retry_key = format!("pending-att-retry-{local_id}");
        assert!(
            !rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some(thumb_key.as_str())),
            "X-191: missing file must not render a thumbnail"
        );
        assert!(
            rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some(icon_key.as_str())),
            "X-191: missing file must keep the plain fallback icon"
        );
        assert!(
            rt.elements()
                .iter()
                .any(|e| !e.exiting && e.text.as_deref() == Some("missing.png")),
            "X-191: missing file chip must show its filename"
        );
        assert!(
            !rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some(retry_key.as_str())),
            "X-191: missing file chip must not show an upload Retry button"
        );
        assert_no_horizontal_overflow(
            &rt,
            "composer-attachments-row",
            "T-86 missing restored image plain chip at 640",
        );
        assert!(
            rt.duplicate_keys().is_empty(),
            "T-86 duplicate keys: {:?}",
            rt.duplicate_keys()
        );
    }

    #[inline(never)]
    fn t86_assert_non_previewable_chips_skip_fetch() {
        let (rt, mut rx, local_ids) = t86_restored_attachment_runtime(vec![
            pp_state::KeptAttachment {
                path: "/uploads/notes.txt".into(),
                name: "notes.txt".into(),
                mime: "text/plain".into(),
                size: 120,
            },
            pp_state::KeptAttachment {
                path: "/uploads/photo.heic".into(),
                name: "photo.heic".into(),
                mime: "image/heic".into(),
                size: 2048,
            },
        ]);
        assert!(
            t86_drain_file_fetches(&mut rx).is_empty(),
            "X-191: non-image and HEIC restored chips must not fetch image bytes"
        );
        for local_id in local_ids {
            let thumb_key = format!("pending-att-thumb-{local_id}");
            let icon_key = format!("pending-att-icon-{local_id}");
            assert!(
                !rt.elements()
                    .iter()
                    .any(|e| !e.exiting && e.key.as_deref() == Some(thumb_key.as_str())),
                "non-previewable restored chip must not show a thumbnail"
            );
            assert!(
                rt.elements()
                    .iter()
                    .any(|e| !e.exiting && e.key.as_deref() == Some(icon_key.as_str())),
                "non-previewable restored chip must render plain icon"
            );
        }
    }

    #[inline(never)]
    fn t86_assert_corrupt_image_bytes_fall_back_to_plain_chip() {
        let (mut rt, mut rx, local_ids) = t86_restored_attachment_runtime(vec![
            pp_state::KeptAttachment {
                path: "/uploads/corrupt.png".into(),
                name: "corrupt.png".into(),
                mime: "image/png".into(),
                size: 16,
            },
        ]);
        let local_id = local_ids[0];
        let fetches = t86_drain_file_fetches(&mut rx);
        assert_eq!(fetches.len(), 1);

        let key = "file:101:/uploads/corrupt.png".to_string();
        rt.update(|s, _| {
            s.take_backend_event(crate::worker::BackendEvent::ImageBytesReady {
                key: key.clone(),
                bytes: b"not a valid png".to_vec(),
            });
        });
        let img = rt
            .state
            .decoded_images
            .get(&key)
            .expect("corrupt image handle");
        assert!(img.wait().is_err(), "corrupt bytes must fail decode");

        for step in 4..8 {
            rt.frame(step as f64 * 0.5);
        }
        let thumb_key = format!("pending-att-thumb-{local_id}");
        let icon_key = format!("pending-att-icon-{local_id}");
        assert!(
            !rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some(thumb_key.as_str())),
            "corrupt image bytes must fall back to plain chip instead of broken thumbnail"
        );
        assert!(
            rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some(icon_key.as_str())),
            "corrupt image bytes must show plain icon"
        );
        assert!(rt.state.app.notices.is_empty());
    }

    #[test]
    fn t86_x191_non_image_heic_and_corrupt_bytes_stay_plain_chip() {
        t86_assert_non_previewable_chips_skip_fetch();
        t86_assert_corrupt_image_bytes_fall_back_to_plain_chip();
    }

    fn a11y20_color_close(a: rune::Color, b: rune::Color) -> bool {
        (a.r - b.r).abs() < 0.02
            && (a.g - b.g).abs() < 0.02
            && (a.b - b.b).abs() < 0.02
            && (a.a - b.a).abs() < 0.02
    }

    fn a11y20_has_focus_ring(
        rt: &mut Runtime<DesktopState>,
        clock: f64,
        ring_color: rune::Color,
    ) -> bool {
        let snap = rt.frame_snapshot(clock);
        snap.snapshot.commands.iter().any(|cmd| {
            matches!(
                cmd,
                rune::PaintCommand::Outline {
                    width,
                    color,
                    ..
                } if *width > 0.0 && a11y20_color_close(*color, ring_color)
            )
        })
    }

    fn a11y20_tab_until_key(
        rt: &mut Runtime<DesktopState>,
        target_key: &str,
        clock: &mut f64,
    ) -> bool {
        for _ in 0..60 {
            rt.key(rune::KeyEvent {
                key: rune::Key::Tab,
                mods: rune::Mods::NONE,
            });
            *clock += 0.05;
            rt.frame(*clock);
            if rt.presented_focus_key() == Some(target_key) {
                return true;
            }
        }
        false
    }

    fn a11y20_a11y_node_has_image_child(tree: &serde_json::Value, key: &str) -> bool {
        fn find_node<'a>(node: &'a serde_json::Value, key: &str) -> Option<&'a serde_json::Value> {
            if node.get("key").and_then(serde_json::Value::as_str) == Some(key) {
                return Some(node);
            }
            node.get("children")
                .and_then(serde_json::Value::as_array)
                .and_then(|kids| kids.iter().find_map(|c| find_node(c, key)))
        }
        fn has_image(node: &serde_json::Value) -> bool {
            if node.get("role").and_then(serde_json::Value::as_str) == Some("image") {
                return true;
            }
            node.get("children")
                .and_then(serde_json::Value::as_array)
                .is_some_and(|kids| kids.iter().any(has_image))
        }
        find_node(tree, key)
            .and_then(|n| n.get("children"))
            .and_then(serde_json::Value::as_array)
            .is_some_and(|kids| kids.iter().any(has_image))
    }

    #[inline(never)]
    fn check_x306_retry_and_files_pill_return() -> Vec<String> {
        let mut failures = Vec::new();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.composer_edit.replace_text("Check @src/main.rs please");
        st.composer_inline_files = false;

        let file_path = PathBuf::from("/tmp/a11y20-retry.png");
        st.enqueue_attachment_upload(101, file_path);
        let first_cmd = rx.try_recv().expect("initial UploadAttachment");
        let local_id = match first_cmd {
            BackendCommand::UploadAttachment { local_id, .. } => local_id,
            other => panic!("unexpected initial command: {other:?}"),
        };
        let att = st
            .pending_attachments
            .of_mut(101)
            .iter_mut()
            .find(|a| a.local_id == local_id)
            .expect("pending attachment");
        att.uploading = false;
        att.error = Some("Network timeout".into());

        let ring_color = build_kit_cached_for_state(&st).c.border_focus;
        let retry_key = format!("pending-att-retry-{local_id}");

        let mut rt = Runtime::new(st, composer_view, (640.0, 400.0), Env::new(true, 1.0));
        let mut clock = 0.0;
        for _ in 0..4 {
            rt.frame(clock);
            clock += 0.25;
        }

        assert_no_horizontal_overflow(&rt, "composer-attachments-row", "X-306 retry chip");
        assert_no_horizontal_overflow(&rt, "composer-inline-files-row", "X-306 files pill");

        for (key, expected_prefix) in [
            (retry_key.as_str(), "Retry"),
            ("composer-inline-files-pill", "Send @files along: Off"),
        ] {
            let Some(el) = rt
                .elements()
                .into_iter()
                .find(|e| !e.exiting && e.key.as_deref() == Some(key))
            else {
                failures.push(format!("X-306: missing `{key}`"));
                continue;
            };
            if el.role != "button" {
                failures.push(format!("X-306: `{key}` role must be `button`, got {:?}", el.role));
            }
            if !el.focusable {
                failures.push(format!("X-306: `{key}` must be focusable (Tab stop)"));
            }
            let name = el.accessible_name.or(el.label).unwrap_or_default();
            if !name.starts_with(expected_prefix) {
                failures.push(format!(
                    "X-306: `{key}` name must start with {expected_prefix:?}, got {name:?}"
                ));
            }
            if el.rect[2] < 24.0 || el.rect[3] < 24.0 {
                failures.push(format!(
                    "X-306: `{key}` rect {:.1}x{:.1} is smaller than 24x24 pt",
                    el.rect[2], el.rect[3]
                ));
            }
        }

        let tree: serde_json::Value =
            serde_json::from_str(&rt.accessibility_json().to_string()).expect("valid a11y json");
        if a11y20_a11y_node_has_image_child(&tree, "composer-inline-files-pill") {
            failures.push(
                "X-306: `composer-inline-files-pill` decorative CLIP icon must be a11y_hidden"
                    .into(),
            );
        }

        for issue in rt.a11y_audit() {
            if issue.key.as_deref().is_some_and(|k| {
                k == retry_key
                    || k == "composer-inline-files-pill"
                    || k == "composer-inline-files-row"
            }) {
                failures.push(format!(
                    "X-306: a11y audit issue on {:?} ({:?}): {}",
                    issue.key, issue.rule, issue.detail
                ));
            }
        }

        if !a11y20_tab_until_key(&mut rt, &retry_key, &mut clock) {
            failures.push(format!("X-306: Tab did not reach `{retry_key}`"));
        } else {
            if !a11y20_has_focus_ring(&mut rt, clock, ring_color) {
                failures.push(format!("X-306: focused `{retry_key}` must paint kit focus ring"));
            }
            rt.key(rune::KeyEvent {
                key: rune::Key::Enter,
                mods: rune::Mods::NONE,
            });
            clock += 0.1;
            rt.frame(clock);
            let resent = matches!(
                rx.try_recv(),
                Ok(BackendCommand::UploadAttachment {
                    conv_id: 101,
                    local_id: lid,
                    ..
                }) if lid == local_id
            );
            if !resent {
                failures.push("X-306: Return on Retry must resend UploadAttachment".into());
            }
        }

        if !a11y20_tab_until_key(&mut rt, "composer-inline-files-pill", &mut clock) {
            failures.push("X-306: Tab did not reach `composer-inline-files-pill`".into());
        } else {
            if !a11y20_has_focus_ring(&mut rt, clock, ring_color) {
                failures.push(
                    "X-306: focused `composer-inline-files-pill` must paint kit focus ring".into(),
                );
            }
            rt.key(rune::KeyEvent {
                key: rune::Key::Enter,
                mods: rune::Mods::NONE,
            });
            clock += 0.1;
            rt.frame(clock);
            if !rt.state.composer_inline_files {
                failures.push(
                    "X-306: Return on `composer-inline-files-pill` must toggle inline files On"
                        .into(),
                );
            }
            rt.key(rune::KeyEvent {
                key: rune::Key::Text(" ".into()),
                mods: rune::Mods::NONE,
            });
            clock += 0.1;
            rt.frame(clock);
            if rt.state.composer_inline_files {
                failures.push(
                    "X-306: Space on `composer-inline-files-pill` must toggle inline files Off"
                        .into(),
                );
            }
        }

        failures
    }

    #[inline(never)]
    fn check_x306_retry_space() -> Vec<String> {
        let mut failures = Vec::new();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.enqueue_attachment_upload(101, PathBuf::from("/tmp/a11y20-retry-space.png"));
        let local_id = match rx.try_recv().expect("initial UploadAttachment") {
            BackendCommand::UploadAttachment { local_id, .. } => local_id,
            other => panic!("unexpected initial command: {other:?}"),
        };
        let att = st
            .pending_attachments
            .of_mut(101)
            .iter_mut()
            .find(|a| a.local_id == local_id)
            .expect("pending attachment");
        att.uploading = false;
        att.error = Some("Timeout".into());

        let retry_key = format!("pending-att-retry-{local_id}");
        let mut rt = Runtime::new(st, composer_view, (640.0, 400.0), Env::new(true, 1.0));
        let mut clock = 0.0;
        for _ in 0..4 {
            rt.frame(clock);
            clock += 0.25;
        }
        if !a11y20_tab_until_key(&mut rt, &retry_key, &mut clock) {
            failures.push(format!("X-306: Tab did not reach `{retry_key}` for Space check"));
        } else {
            rt.key(rune::KeyEvent {
                key: rune::Key::Text(" ".into()),
                mods: rune::Mods::NONE,
            });
            clock += 0.1;
            rt.frame(clock);
            let resent = matches!(
                rx.try_recv(),
                Ok(BackendCommand::UploadAttachment {
                    conv_id: 101,
                    local_id: lid,
                    ..
                }) if lid == local_id
            );
            if !resent {
                failures.push("X-306: Space on Retry must resend UploadAttachment".into());
            }
        }
        failures
    }

    #[test]
    fn a11y20_x306_retry_and_files_pill_are_tab_stops() {
        let mut failures = Vec::new();
        failures.extend(check_x306_retry_and_files_pill_return());
        failures.extend(check_x306_retry_space());
        assert!(
            failures.is_empty(),
            "A11Y-20 X-306 failures ({}):\n- {}",
            failures.len(),
            failures.join("\n- ")
        );
    }
}
