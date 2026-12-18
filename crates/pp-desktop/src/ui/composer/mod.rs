mod attachments;
mod autocomplete;
mod bars;
mod mode;
#[cfg(test)]
pub(crate) use mode::open_mode_menu_without_focus_for_test;
mod toolbar;
mod trust_bar;

use std::cell::Cell;
use std::path::PathBuf;

use pp_state::{
    ColumnWidth, RoomState, SendMode,
};
use rune::{
    AutoComplete, ClipboardContent, Color, Cursor, El, KeyEvent, Shadow,
    Tx, col, el, row, text,
};
use rune_kit::{
    Badge, Kit, TextArea,
};

use crate::app_state::{DesktopState, mentions_files};
use crate::theme_kit::PocketTokens;
use crate::ui::icons;

use self::attachments::{render_inline_files_strip, render_pending_attachments_row};
use self::autocomplete::{
    active_autocomplete_option_key, handle_composer_key_preview, render_autocomplete_popup,
    sync_autocomplete_dismissal,
};
pub(crate) use self::autocomplete::{
    AutocompleteFilesState, capture_files_event, handle_files_event,
};
use self::bars::{
    render_driver_bar, render_goal_watch_bar, render_held_bar_for_state, render_parent_bar,
    render_plan_bar, render_queued_inbox_strip_for_state, render_quote_strip,
};
use self::toolbar::render_composer_toolbar;
use self::trust_bar::render_trust_bar;

thread_local! {
    /// Scopes [`dismiss_icon_button`] to a disabled state while rendering quote and attachment
    /// strips during an in-flight send (X-71).
    static DISMISS_DISABLED: Cell<bool> = const { Cell::new(false) };
}

fn with_dismiss_disabled<R>(disabled: bool, f: impl FnOnce() -> R) -> R {
    struct Guard(bool);
    impl Drop for Guard {
        fn drop(&mut self) {
            DISMISS_DISABLED.with(|flag| flag.set(self.0));
        }
    }
    let prev = DISMISS_DISABLED.with(|flag| flag.replace(disabled));
    let _guard = Guard(prev);
    f()
}

/// Renders the floating Pi Pocket message composer, stacked context strips
/// (plan mode, turn-taking driver, goal/watch pills, held messages, queued inbox,
/// quoted excerpt), and inline `/` command & `@` file autocomplete popup.
pub fn render_composer(s: &DesktopState, room: &RoomState, k: &Kit) -> El {
    // X-245: a removed session hides the composer (matching `web/app.js:918-920`).
    if room.missing.is_some() {
        return el();
    }

    let t = *k.ext::<PocketTokens>();
    let room_id = room.header.id;
    let sending = s.is_sending(room_id);

    let mut column = col().key("composer-column").w_full().gap(6.0);
    match s.app.column_width {
        ColumnWidth::Comfortable => column = column.max_w(860.0),
        ColumnWidth::Wide => column = column.max_w(1200.0),
        ColumnWidth::Full => {}
    }

    // 1. Stacked context bars above the composer card
    if let Some(parent_bar) = render_parent_bar(s, room, k, &t) {
        column = column.child(parent_bar);
    }

    if let Some(plan) = &room.plan
        && plan.on
    {
        column = column.child(render_plan_bar(room_id, plan.by.as_deref(), k, &t));
    }

    if room.turns.on {
        column = column.child(render_driver_bar(s, room, k, &t));
    }

    if room.goal.is_some() || room.watch.is_some() {
        column = column.child(render_goal_watch_bar(
            s,
            room_id,
            room.goal.as_ref(),
            room.watch.as_ref(),
            k,
            &t,
        ));
    }

    if let Some(trust_bar) = render_trust_bar(s, room, k, &t) {
        column = column.child(trust_bar);
    }

    if !room.held.is_empty() {
        column = column.child(render_held_bar_for_state(s, room_id, &room.held, k, &t));
    }

    if !room.inbox.is_empty() {
        column = column.child(render_queued_inbox_strip_for_state(
            s,
            room_id,
            &room.inbox,
            k,
            &t,
        ));
    }

    if let Some((entry_id, excerpt)) = s.app.quoted_entry_of(room_id) {
        column = column.child(with_dismiss_disabled(sending, || {
            render_quote_strip(room_id, *entry_id, excerpt, k, &t)
        }));
    }

    // 2. Inline floating autocomplete popup (directly above the composer card)
    if let Some(popup) = render_autocomplete_popup(s, room, k, &t) {
        column = column.child(popup);
    }

    // 3. Main floating composer card
    column = column.child(render_composer_card(s, room, k, &t));
    bars::add_reply_pill(&mut column, s, room_id, k, &t);

    col()
        .key("composer-wrap")
        .w_full()
        .items_center()
        .px(16.0)
        .pt(6.0)
        .pb(8.0)
        .child(column)
}

// ---------------------------------------------------------------------------
// Main Floating Composer Card
// ---------------------------------------------------------------------------

fn render_composer_card(s: &DesktopState, room: &RoomState, k: &Kit, t: &PocketTokens) -> El {
    let room_id = room.header.id;
    let busy = room.is_busy();
    let sending = s.is_sending(room_id);
    let trimmed = s.composer_edit.text.trim_start();
    let shell_mode = if trimmed.starts_with("!!") {
        Some(false) // private shell
    } else if trimmed.starts_with('!') {
        Some(true) // shared shell
    } else {
        None
    };

    let border_color = if sending {
        t.hair
    } else if shell_mode.is_some() {
        t.warn.alpha(0.75)
    } else if s.composer_edit.focused {
        t.brand
    } else {
        t.hair_strong
    };

    let card_shadow = Shadow {
        x: 0.0,
        y: 3.0,
        blur: 14.0,
        spread: 0.0,
        color: Color::BLACK.alpha(if t.is_light { 0.07 } else { 0.28 }),
        inset: false,
    };

    let mut card = col()
        .key("composer-card")
        .busy(sending)
        .w_full()
        .radius(14.0)
        .fill(t.card)
        .border(1.0, border_color)
        .box_shadow(card_shadow)
        .on_drop_files(
            move |s: &mut DesktopState, paths: &[PathBuf], _tx: &mut Tx| {
                for path in paths {
                    s.enqueue_attachment_upload(room_id, path.clone());
                }
            },
        );

    // Shell mode banner inside top of composer card
    if let Some(shared_with_pi) = shell_mode {
        let (badge_text, desc_text, accent_fg, banner_bg) = if shared_with_pi {
            (
                "$ !",
                "Direct shell · shared with Pi",
                t.warn,
                t.warn_soft,
            )
        } else {
            (
                "$ !!",
                "Private shell · hidden from Pi",
                t.spark,
                t.spark.alpha(0.12),
            )
        };
        card = card.child(
            row()
                .key("composer-shell-banner")
                .w_full()
                .items_center()
                .gap(8.0)
                .px(12.0)
                .py(5.0)
                .fill(banner_bg)
                .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
                .child(icons::svg(&icons::TERMINAL, 12.5, accent_fg))
                .child(
                    Badge::new(badge_text)
                        .mono()
                        .non_live()
                        .colors(accent_fg.alpha(0.18), accent_fg, Some(accent_fg.alpha(0.35)))
                        .build(k),
                )
                .child(
                    text(desc_text)
                        .font(k.ty.text_xsmall_medium)
                        .color(accent_fg),
                ),
        );
    }

    let mut inner = col()
        .key("composer-card-inner")
        .w_full()
        .px(12.0)
        .pt(10.0)
        .pb(8.0);

    // Pending attachment chips row above input
    if !s.pending_attachments.is_empty() {
        inner = inner.child(with_dismiss_disabled(sending, || {
            render_pending_attachments_row(s, room_id, k, t)
        }));
    }

    // Native Rune multi-line TextArea
    let placeholder = if busy {
        "Steer or queue a follow-up…"
    } else {
        "Ask Pi anything…"
    };

    let active_ac_option = active_autocomplete_option_key(s, room);
    let editor = TextArea::new(&s.composer_edit)
        .width(None)
        .auto_grow(1, 8)
        .plain()
        .read_only(sending)
        .placeholder(placeholder)
        .auto_complete(AutoComplete::List)
        .active_descendant(active_ac_option.as_deref())
        .on_key_preview(move |s: &mut DesktopState, ev: &KeyEvent, tx: &mut Tx| {
            if s.is_sending(room_id) {
                return false;
            }
            let handled = handle_composer_key_preview(s, ev);
            s.flush_pending_clipboard(tx);
            handled
        })
        .on_edit(|s: &mut DesktopState| &mut s.composer_edit)
        .on_input_paste(move |s: &mut DesktopState, content: &ClipboardContent, _tx: &mut Tx| {
            let handled = s.handle_composer_paste(room_id, content);
            if handled {
                sync_autocomplete_dismissal(s);
            }
            handled
        })
        .on_change(move |s: &mut DesktopState, _tx: &mut Tx| {
            s.save_current_draft();
            s.autocomplete_idx = 0;
            sync_autocomplete_dismissal(s);
            s.note_composer_typing(room_id);
        })
        .on_submit(move |s: &mut DesktopState, tx: &mut Tx| {
            if !s.is_sending(room_id) && !has_blocking_attachments(s) {
                s.submit_composer();
                s.flush_pending_clipboard(tx);
            }
        })
        .build(k);

    inner = inner.child(el().w_full().child(editor));

    // Inline `@file` "Send along" toggle chip when text contains @file path or file pill
    if shell_mode.is_none() && mentions_files(&s.composer_edit) {
        inner = inner.child(render_inline_files_strip(s.composer_inline_files, k, t));
    }

    // Bottom toolbar row inside the composer card
    let toolbar = render_composer_toolbar(s, room, room_id, shell_mode.is_some(), k, t);
    inner = inner.child(toolbar);

    card.child(inner)
}

// ---------------------------------------------------------------------------
// Small Helpers
// ---------------------------------------------------------------------------

pub(super) fn has_blocking_attachments(s: &DesktopState) -> bool {
    s.pending_attachments
        .iter()
        .any(|att| att.uploading || att.error.is_some())
}

pub(super) fn format_byte_size(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.1} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.0} KB", (b / KB).round().max(1.0))
    } else {
        format!("{bytes} B")
    }
}

pub(super) fn short_model_label(room: &RoomState) -> String {
    if let Some(m) = &room.agent.model
        && !m.model_id.trim().is_empty()
    {
        return m
            .model_id
            .rsplit('/')
            .next()
            .unwrap_or(&m.model_id)
            .to_string();
    }
    if let Some(name) = room
        .agent
        .model_name
        .as_deref()
        .filter(|n| !n.trim().is_empty())
    {
        return name.to_string();
    }
    "Select model".to_string()
}

pub(super) fn parse_send_mode(raw: &str) -> SendMode {
    match raw.trim().to_ascii_lowercase().as_str() {
        "followup" | "follow_up" | "follow-up" | "queue" => SendMode::FollowUp,
        "interrupt" => SendMode::Interrupt,
        _ => SendMode::Steer,
    }
}

pub(super) fn mode_badge(mode: SendMode, k: &Kit, t: &PocketTokens) -> El {
    let (fill, fg) = match mode {
        SendMode::Steer => (t.link.alpha(0.14), t.link),
        SendMode::FollowUp => (t.card_raised, t.muted),
        SendMode::Interrupt => (t.warn_soft, t.warn),
    };
    Badge::new(mode.label())
        .non_live()
        .colors(fill, fg, Some(fg.alpha(0.3)))
        .build(k)
}

pub(super) fn status_tint(status: &str, t: &PocketTokens) -> (Color, Color) {
    let s = status.trim().to_ascii_lowercase();
    if matches!(s.as_str(), "pass" | "passed" | "success" | "done" | "clean" | "ok") {
        (t.ok, t.ok_soft)
    } else if matches!(s.as_str(), "fail" | "failed" | "error" | "failing") {
        (t.err, t.err_soft)
    } else {
        (t.warn, t.warn_soft)
    }
}

pub(super) fn is_dismiss_disabled() -> bool {
    DISMISS_DISABLED.with(Cell::get)
}

pub(super) fn dismiss_icon_button(
    key: String,
    a11y_label: &'static str,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let disabled = DISMISS_DISABLED.with(Cell::get);
    let base = row()
        .key(key)
        .role("button")
        .label(a11y_label)
        .center()
        .size(20.0, 20.0)
        .radius(t.r_row)
        .fill(Color::TRANSPARENT);
    if disabled {
        base.disabled(true)
            .cursor(Cursor::NotAllowed)
            .hit()
            .child(icons::svg(&icons::CLOSE, 12.0, t.faint))
    } else {
        base.cursor(Cursor::Pointer)
            .hit()
            .hover_fill(k.c.hover)
            .on_press(on_press)
            .child(icons::svg(&icons::CLOSE, 12.0, t.muted))
    }
}

/// Strips the server's multi-user sender prefix (`FROM = /^\[from: [^\]\n]{1,60}\] /`,
/// `web/composer-bars.js:184`) from the start of `raw`.
pub(super) fn strip_from_prefix(raw: &str) -> &str {
    let Some(rest) = raw.strip_prefix("[from: ") else {
        return raw;
    };
    let Some(close) = rest.find(']') else {
        return raw;
    };
    let name = &rest[..close];
    let char_len = name.chars().count();
    if !(1..=60).contains(&char_len) || name.contains('\n') {
        return raw;
    }
    rest[close + 1..].strip_prefix(' ').unwrap_or(raw)
}

/// Formats the author suffix (`"· you"` or `"· Name"`) for queued and held bars,
/// matching `queuedBy` (`web/composer.js:1994-1999`) and `heldBy` (`web/composer-bars.js:297-302`).
pub(super) fn queue_author_label(
    s: &DesktopState,
    by: Option<&str>,
    fallback_name: Option<&str>,
) -> Option<String> {
    let by = by.map(str::trim).filter(|b| !b.is_empty())?;
    let is_me = (!s.app.user.id.is_empty() && by == s.app.user.id)
        || (!s.app.user.name.is_empty() && by.eq_ignore_ascii_case(&s.app.user.name));
    if is_me {
        return Some("· you".to_string());
    }
    let name = s
        .app
        .users
        .iter()
        .find(|u| u.id == by)
        .map(|u| u.name.as_str())
        .filter(|n| !n.trim().is_empty())
        .or_else(|| fallback_name.map(str::trim).filter(|n| !n.is_empty()))
        .unwrap_or("someone");
    Some(format!("· {name}"))
}

pub(super) fn single_line_preview(raw: &str, fallback: &str) -> String {
    let collapsed: String = raw
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if collapsed.is_empty() {
        fallback.to_string()
    } else {
        collapsed
    }
}

pub(super) fn truncate_chars(s: &str, max_chars: usize) -> String {
    let mut iter = s.chars();
    let head: String = iter.by_ref().take(max_chars).collect();
    if iter.next().is_some() {
        format!("{head}…")
    } else {
        head
    }
}

#[cfg(test)]
mod tests {
    use super::strip_from_prefix;

    #[test]
    fn sb03_strip_from_prefix_matches_web_regex() {
        assert_eq!(strip_from_prefix("[from: Owner] Hello"), "Hello");
        assert_eq!(
            strip_from_prefix("[from: Alex Rivera] check tests"),
            "check tests"
        );
        assert_eq!(strip_from_prefix("[from: Owner] "), "");
        assert_eq!(
            strip_from_prefix("[from: Owner] [from: Other] nested"),
            "[from: Other] nested"
        );
        // Edge cases that must NOT match `^\[from: [^\]\n]{1,60}\] `:
        assert_eq!(strip_from_prefix("[from: ] empty"), "[from: ] empty");
        assert_eq!(
            strip_from_prefix("[from: Owner]nospace"),
            "[from: Owner]nospace"
        );
        assert_eq!(
            strip_from_prefix("[from: a\nb] newline"),
            "[from: a\nb] newline"
        );
        assert_eq!(
            strip_from_prefix("prefix [from: Owner] mid"),
            "prefix [from: Owner] mid"
        );
        let sixty = format!("[from: {}] ok", "a".repeat(60));
        assert_eq!(strip_from_prefix(&sixty), "ok");
        let sixty_one = format!("[from: {}] too long", "a".repeat(61));
        assert_eq!(strip_from_prefix(&sixty_one), sixty_one);
    }

    fn composer_test_view(
        s: &crate::app_state::DesktopState,
        _: &mut rune::Cx<crate::app_state::DesktopState>,
    ) -> rune::El {
        let k = crate::theme_kit::build_kit_cached_for_state(s);
        let room = s.app.active_room().expect("active demo room");
        rune::col()
            .key("test-composer-root")
            .w_full()
            .child(super::render_composer(s, room, &k))
    }

    fn drain_cmds(
        rx: &mut tokio::sync::mpsc::UnboundedReceiver<crate::worker::BackendCommand>,
    ) -> Vec<crate::worker::BackendCommand> {
        let mut out = Vec::new();
        while let Ok(cmd) = rx.try_recv() {
            out.push(cmd);
        }
        out
    }

    #[test]
    fn b224a_p126_long_paste_placeholder_expands_on_send_and_broken_stays_verbatim() {
        use crate::app_state::DesktopState;
        use crate::worker::BackendCommand;
        use pp_state::ConnectionStatus;
        use rune::ClipboardContent;

        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.app.connection = ConnectionStatus::Connected {
            url: "http://127.0.0.1:8787".into(),
        };
        drain_cmds(&mut rx);

        // 1. 25 lines -> placeholder `[Pasted text #1 · 25 lines]`; send -> 25 lines sent.
        let twenty_five_lines = (1..=25)
            .map(|i| format!("line {i}"))
            .collect::<Vec<_>>()
            .join("\n");
        let handled = st.handle_composer_paste(101, &ClipboardContent::new(&twenty_five_lines));
        assert!(handled, "P-126: 25-line paste must be intercepted as placeholder");
        assert_eq!(
            st.composer_edit.text, "[Pasted text #1 · 25 lines]",
            "P-126: composer box must hold web placeholder label"
        );
        assert_eq!(st.app.active_draft(), "[Pasted text #1 · 25 lines]");

        st.submit_composer();
        let cmds = drain_cmds(&mut rx);
        let sent_text = cmds
            .iter()
            .find_map(|c| match c {
                BackendCommand::SubmitWithAttachments { text, .. } => Some(text.clone()),
                _ => None,
            })
            .expect("submit must send SubmitWithAttachments");
        assert_eq!(
            sent_text, twenty_five_lines,
            "P-126: sent message must expand placeholder to all 25 lines"
        );

        // Clear in-flight sending record so we can send a second message.
        st.sending_messages.clear();

        // 2. A broken label (one character deleted) is detected by broken_pastes and sent as typed.
        assert!(st.handle_composer_paste(101, &ClipboardContent::new(&twenty_five_lines)));
        assert_eq!(st.composer_edit.text, "[Pasted text #1 · 25 lines]");
        let mut broken = st.composer_edit.text.clone();
        broken.pop(); // delete trailing ']'
        st.composer_edit.replace_text(&broken);
        assert_eq!(broken, "[Pasted text #1 · 25 lines");
        let pastes_map = st
            .composer_input
            .pastes_of(101)
            .expect("session 101 paste map");
        assert_eq!(
            crate::app_state::broken_pastes(&broken, pastes_map),
            vec![1],
            "P-126: broken_pastes must report paste #1"
        );

        st.submit_composer();
        let cmds = drain_cmds(&mut rx);
        let sent_broken = cmds
            .iter()
            .find_map(|c| match c {
                BackendCommand::SubmitWithAttachments { text, .. } => Some(text.clone()),
                _ => None,
            })
            .expect("submit with broken placeholder must send SubmitWithAttachments");
        assert_eq!(
            sent_broken, "[Pasted text #1 · 25 lines",
            "P-126: broken placeholder must be sent verbatim as typed"
        );

        // 3. Single-line >2000 chars -> `[Pasted text #1 · 2500 characters]` and expands.
        st.sending_messages.clear();
        let long_single = "a".repeat(2500);
        assert!(st.handle_composer_paste(101, &ClipboardContent::new(&long_single)));
        assert_eq!(st.composer_edit.text, "[Pasted text #1 · 2500 characters]");
        st.submit_composer();
        let cmds = drain_cmds(&mut rx);
        let sent_long = cmds
            .iter()
            .find_map(|c| match c {
                BackendCommand::SubmitWithAttachments { text, .. } => Some(text.clone()),
                _ => None,
            })
            .expect("submit must expand single-line long paste");
        assert_eq!(sent_long, long_single);

        // 4. Short paste (<=20 lines and <=2000 chars) returns false for normal text paste.
        st.sending_messages.clear();
        assert!(
            !st.handle_composer_paste(101, &ClipboardContent::new("short text")),
            "P-126: short text paste must fall through to normal insertion"
        );
    }

    #[test]
    fn b224a_p125_image_and_file_paste_dispatch_upload_attachment() {
        use crate::app_state::DesktopState;
        use crate::worker::BackendCommand;
        use rune::{ClipboardContent, ClipboardImage, Env, Runtime};

        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.composer_edit.focused = true;
        drain_cmds(&mut rx);

        let mut rt = Runtime::new(
            st,
            composer_test_view,
            (640.0, 400.0),
            Env::new(true, 1.0),
        );
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }

        // 1. Image paste through headless Rune runtime (`ClipboardContent::with_image`).
        let img = ClipboardImage::from_rgba(2, 1, &[255, 0, 0, 255, 0, 255, 0, 255])
            .expect("valid 2x1 RGBA PNG");
        let expected_png = img.png().to_vec();
        rt.paste_content(ClipboardContent::new("").with_image(img));
        rt.frame(2.5);

        let cmds = drain_cmds(&mut rx);
        let uploaded_paths: Vec<std::path::PathBuf> = cmds
            .iter()
            .filter_map(|c| match c {
                BackendCommand::UploadAttachment { conv_id: 101, path, .. } => Some(path.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(
            uploaded_paths.len(),
            1,
            "P-125: pasting an image must dispatch exactly one UploadAttachment, got {cmds:?}"
        );
        let pasted_name = uploaded_paths[0]
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("");
        assert!(
            pasted_name.starts_with("pasted-") && pasted_name.ends_with(".png"),
            "P-125: pasted image filename must match pasted-<time>.png, got {pasted_name:?}"
        );
        assert_eq!(
            std::fs::read(&uploaded_paths[0]).expect("pasted PNG written to temp file"),
            expected_png
        );
        assert!(
            rt.state.composer_edit.text.is_empty(),
            "P-125: image paste must not insert text into composer"
        );
        // Clean up temp file created by test.
        let _ = std::fs::remove_file(&uploaded_paths[0]);
        if let Some(parent) = uploaded_paths[0].parent() {
            let _ = std::fs::remove_dir(parent);
        }

        // 2. File paste through headless Rune runtime (`ClipboardContent::with_files`).
        let files = vec![
            std::path::PathBuf::from("/tmp/b224a-one.txt"),
            std::path::PathBuf::from("/tmp/b224a-two.rs"),
        ];
        rt.paste_content(ClipboardContent::new("").with_files(files.clone()));
        rt.frame(3.0);

        let cmds = drain_cmds(&mut rx);
        let file_uploads: Vec<std::path::PathBuf> = cmds
            .iter()
            .filter_map(|c| match c {
                BackendCommand::UploadAttachment { conv_id: 101, path, .. } => Some(path.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(
            file_uploads, files,
            "P-125: pasting files must dispatch UploadAttachment for each file"
        );
    }

    #[test]
    fn b224a_p049_typing_throttle_and_clear_on_empty_or_send() {
        use crate::app_state::DesktopState;
        use crate::worker::BackendCommand;
        use pp_protocol::types::TypingPlace;
        use pp_state::ConnectionStatus;
        use rune::{Env, Key, KeyEvent, Mods, Runtime};

        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.app.connection = ConnectionStatus::Connected {
            url: "http://127.0.0.1:8787".into(),
        };
        st.now_secs = 10.0;
        st.composer_edit.focused = true;
        drain_cmds(&mut rx);

        let mut rt = Runtime::new(
            st,
            composer_test_view,
            (640.0, 400.0),
            Env::new(true, 1.0),
        );
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }

        // 3 inputs within 1 s -> exactly 1 SendTyping { place: Some(TypingPlace::Pi) }.
        rt.state.now_secs = 10.0;
        rt.key(KeyEvent {
            key: Key::Text("h".into()),
            mods: Mods::default(),
        });
        rt.frame(2.5);

        rt.state.now_secs = 10.3;
        rt.key(KeyEvent {
            key: Key::Text("i".into()),
            mods: Mods::default(),
        });
        rt.frame(3.0);

        rt.state.now_secs = 10.8;
        rt.key(KeyEvent {
            key: Key::Text("!".into()),
            mods: Mods::default(),
        });
        rt.frame(3.5);

        let typing_cmds = |cmds: Vec<BackendCommand>| -> Vec<(u64, Option<TypingPlace>)> {
            cmds.into_iter()
                .filter_map(|c| match c {
                    BackendCommand::SendTyping { id, place } => Some((id, place)),
                    _ => None,
                })
                .collect()
        };

        assert_eq!(
            typing_cmds(drain_cmds(&mut rx)),
            vec![(101, Some(TypingPlace::Pi))],
            "P-049: 3 inputs within 1 s must send only 1 SendTyping"
        );

        // After >= 3 s, another input renews the typing indicator.
        rt.state.now_secs = 13.5;
        rt.key(KeyEvent {
            key: Key::Text("!".into()),
            mods: Mods::default(),
        });
        rt.frame(4.0);
        assert_eq!(
            typing_cmds(drain_cmds(&mut rx)),
            vec![(101, Some(TypingPlace::Pi))],
            "P-049: input after 3 s must renew SendTyping"
        );

        // Clearing the box -> SendTyping { place: None }.
        for _ in 0..4 {
            rt.key(KeyEvent {
                key: Key::Backspace,
                mods: Mods::default(),
            });
            rt.frame(4.5);
        }
        assert!(rt.state.composer_edit.text.is_empty());
        assert_eq!(
            typing_cmds(drain_cmds(&mut rx)),
            vec![(101, None)],
            "P-049: emptying the composer box must send SendTyping {{ place: None }}"
        );

        // Typing again and sending -> SendTyping { place: Some(Pi) } then SendTyping { place: None }.
        rt.state.now_secs = 20.0;
        rt.key(KeyEvent {
            key: Key::Text("go".into()),
            mods: Mods::default(),
        });
        rt.frame(5.0);
        assert_eq!(
            typing_cmds(drain_cmds(&mut rx)),
            vec![(101, Some(TypingPlace::Pi))]
        );
        rt.state.submit_composer();
        assert_eq!(
            typing_cmds(drain_cmds(&mut rx)),
            vec![(101, None)],
            "P-049: sending a message must send SendTyping {{ place: None }}"
        );
    }
}
