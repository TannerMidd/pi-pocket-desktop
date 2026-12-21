mod attachments;
mod autocomplete;
mod bars;
mod mode;
#[cfg(test)]
pub(crate) use mode::open_mode_menu_without_focus_for_test;
mod more;
mod toolbar;
mod trust_bar;

use std::path::PathBuf;

use pp_state::{ColumnWidth, RoomState, SendMode};
use rune::{
    AutoComplete, ClipboardContent, Color, Cursor, El, KeyEvent, RichStyle, Tx, auto_grow, col, el,
    row, text, text_input,
};
use rune_kit::{Badge, Kit, TextAreaMetrics, TextRole, headless};

use crate::app_state::{DesktopState, mentions_files};
use crate::theme_kit::PocketTokens;
use crate::ui::icons;
use crate::ui::sheets_settings::widgets::kit_focus_ring;

pub(crate) use self::attachments::render_attachment_chips_for;
use self::attachments::{render_inline_files_strip, render_pending_attachments_row};
use self::autocomplete::{
    AutocompleteKind, handle_composer_key_preview, render_autocomplete_popup,
    resolve_autocomplete_for_state, sync_autocomplete_dismissal,
};
pub(crate) use self::autocomplete::{
    AutocompleteFilesState, capture_files_event, handle_files_event,
};
use self::bars::{
    render_driver_bar, render_goal_watch_bar, render_held_bar_for_state, render_parent_bar,
    render_plan_bar, render_queued_inbox_strip_for_state, render_quote_strips,
};
pub(crate) use self::bars::{note_quote_selection, render_pip_quote_strip, render_reply_pill};
pub(crate) use self::toolbar::render_mic_button;
use self::toolbar::render_composer_toolbar;
use self::trust_bar::render_trust_bar;

/// Renders the floating Pi Pocket message composer, stacked context strips
/// (plan mode, turn-taking driver, goal/watch pills, held messages, queued inbox,
/// quoted excerpt), and anchored `/` command & `@` file autocomplete popup.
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

    if s.is_pip_board_open()
        && !s.is_pip_panel_open()
        && let Some(strip) = render_pip_quote_strip(s, k, &t)
    {
        column = column.child(strip);
    }
    if let Some(strips) = render_quote_strips(s, room_id, sending, k, &t) {
        column = column.child(strips);
    }

    let suggestions = resolve_autocomplete_for_state(s, room);
    column = column.child(render_composer_card(s, room, suggestions.as_ref(), k, &t));
    if let Some(list) = suggestions {
        column = column.child(render_autocomplete_popup(s, list, k, &t));
    }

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

fn render_composer_card(
    s: &DesktopState,
    room: &RoomState,
    suggestions: Option<&AutocompleteKind>,
    k: &Kit,
    t: &PocketTokens,
) -> El {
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

    let design = k.ext::<pp_design::DesignTokens>();
    let ds = pp_design::Ds::new(k, &design);
    let border_color = if sending {
        design.border.hair
    } else if shell_mode.is_some() {
        design.status.warn.alpha(0.75)
    } else if s.composer_edit.focused {
        design.accent.brand
    } else {
        design.border.hair_2
    };

    let banner = shell_mode.map(|shared_with_pi| {
        let (badge_text, tone, desc_text, accent_fg, banner_bg) = if shared_with_pi {
            (
                "$ !",
                pp_design::BadgeTone::Warn,
                "Direct shell · shared with Pi",
                design.status.warn,
                design.status.warn_soft,
            )
        } else {
            (
                "$ !!",
                pp_design::BadgeTone::Spark,
                "Private shell · hidden from Pi",
                design.accent.spark,
                design.accent.spark.alpha(0.12),
            )
        };
        row()
            .key("composer-shell-banner")
            .w_full()
            .items_center()
            .gap(8.0)
            .px(12.0)
            .py(5.0)
            .fill(banner_bg)
            .border_sides([0.0, 0.0, 1.0, 0.0], design.border.hair)
            .child(
                pp_design::IconId::Terminal
                    .render(12.5, accent_fg)
                    .a11y_hidden(),
            )
            .child(pp_design::Badge::new(badge_text).tone(tone).build(ds))
            .child(
                text(desc_text)
                    .font(k.ty.text_xsmall_medium)
                    .color(accent_fg),
            )
    });

    let mut inner = col()
        .key("composer-card-inner")
        .w_full()
        .px(12.0)
        .pt(10.0)
        .pb(8.0);

    // Pending attachment chips row above input
    if !s.pending_attachments.is_empty() {
        inner = inner.child(render_pending_attachments_row(s, room_id, sending, k, t));
    }

    // Native Rune multi-line TextArea
    let dictating = s.is_dictating_session(room_id);
    let placeholder = if dictating {
        "Listening…"
    } else if busy {
        "Steer or queue a follow-up…"
    } else {
        "Ask Pi anything…"
    };

    if let Some(controls) = bars::inline_quote_controls(s, sending, k, t) {
        inner = inner.child(controls);
    }
    let editor = render_composer_editor(s, room_id, sending, placeholder, suggestions, k);

    inner = inner.child(el().w_full().child(editor));

    if dictating {
        inner = inner.child(crate::ui::waveform::render(s, k).key("composer-dictation-hint"));
    }

    // Inline `@file` "Send along" toggle chip when text contains @file path or file pill
    if shell_mode.is_none() && mentions_files(&s.composer_edit) {
        inner = inner.child(render_inline_files_strip(s.composer_inline_files, k, t));
    }

    // Bottom toolbar row inside the composer card
    let toolbar = render_composer_toolbar(s, room, room_id, shell_mode.is_some(), ds, t);
    inner = inner.child(toolbar);

    // Keep the editor under the same keyed parent. The banner is full bleed; only
    // composer-card-inner supplies padding, not the shared card's default insets.
    let card = pp_design::Card::new()
        .key("composer-card")
        .tone(pp_design::CardTone::Raised);
    let card = match banner {
        Some(banner) => card.build(ds, banner).child(inner),
        None => card.build(ds, inner),
    };
    card.px(0.0)
        .py(0.0)
        .gap(0.0)
        .radius(design.radius.sheet)
        .motion(crate::ui::motion::control())
        .frame_motion(rune::Anim::INSTANT)
        .busy(sending)
        .border(1.0, border_color)
        .on_drop_files(
            move |s: &mut DesktopState, paths: &[PathBuf], _tx: &mut Tx| {
                for path in paths {
                    s.enqueue_attachment_upload(room_id, path.clone());
                }
            },
        )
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

/// Minimum hit height of the composer editor (`A11Y-18`): at least 24 pt when empty so the
/// field passes `SmallTarget` and does not jump when the first line is typed.
const COMPOSER_INPUT_MIN_H: f32 = 24.0;

fn render_composer_editor(
    s: &DesktopState,
    room_id: pp_protocol::types::ConversationId,
    sending: bool,
    placeholder: &str,
    suggestions: Option<&AutocompleteKind>,
    k: &Kit,
) -> El {
    let TextAreaMetrics { style, padding } = k
        .metrics
        .text_area
        .unwrap_or_else(|| TextAreaMetrics::kit(k));
    let padding = if padding.is_finite() && padding > 0.0 {
        padding
    } else {
        0.0
    };
    let ink = k.c.text_base;
    let hint = k.field_placeholder_color();
    let rich = RichStyle {
        link: k.role_color(TextRole::Link),
        code_fg: k.roles.code,
        code_bg: k.c.layer_03,
        code_block_bg: k.c.layer_02,
        quote_bar: k.c.border_strong,
        marker: Some(k.c.text_muted),
    };

    let raw = text_input(&s.composer_edit, style)
        .key("input")
        .color(ink)
        .rich_style(rich)
        .placeholder(placeholder, hint)
        .caret(ink, k.selection())
        .w_full()
        .min_h(COMPOSER_INPUT_MIN_H)
        .wrap_anywhere();

    let raw = bars::decorate_inline_quotes(raw, s, &k.ext::<PocketTokens>());
    let mut edits = headless::EditActs::new();
    edits.edit(|s: &mut DesktopState| &mut s.composer_edit);
    edits.selection(|s: &mut DesktopState, _| s.composer_input.marked_quote = None);
    edits.blur(|s: &mut DesktopState, _| s.composer_input.marked_quote = None);
    edits.paste(
        move |s: &mut DesktopState, content: &ClipboardContent, _tx: &mut Tx| {
            let handled = s.handle_composer_paste(room_id, content);
            if handled {
                sync_autocomplete_dismissal(s);
            }
            handled
        },
    );
    if suggestions.is_some() {
        edits.focus_change(move |s: &mut DesktopState, focused, _| {
            if !focused && s.app.active_session == Some(room_id)
                && let Some(room) = s.app.active_room()
                && let Some(list) = resolve_autocomplete_for_state(s, room)
            {
                list.dismiss(s);
            }
        });
    }
    let scroll_key = suggestions.map(AutocompleteKind::scroll_key);
    edits.change(move |s: &mut DesktopState, tx: &mut Tx| {
        if let Some(key) = scroll_key {
            tx.scroll_to_instant(key, 0.0, 0.0);
        }
        s.protect_inline_quotes(tx.input_cause());
        s.save_current_draft();
        s.autocomplete_idx = 0;
        sync_autocomplete_dismissal(s);
        s.note_composer_typing(room_id);
    });
    edits.submit(move |s: &mut DesktopState, tx: &mut Tx| {
        if !s.is_sending(room_id) && !has_blocking_attachments(s) {
            s.submit_composer();
            s.flush_pending_clipboard(tx);
        }
    });

    let active = suggestions.map(|list| list.option_key(s.autocomplete_idx));
    let field = headless::TextField::wrap(raw)
        .placeholder_text(placeholder)
        .read_only(sending)
        .auto_complete(AutoComplete::List)
        .active_descendant(active.as_deref())
        .with_edits(edits)
        .build();

    let extra_h = (COMPOSER_INPUT_MIN_H - style.line_px()).max(0.0);
    let viewport = auto_grow(field, 1, 8).min_h(COMPOSER_INPUT_MIN_H);
    let mut container = headless::TextField::textbox_container(col())
        .px(padding)
        .pt(padding)
        .pb((padding - extra_h).max(0.0))
        .w_full()
        .child(viewport);
    if let Some(highlight) = k.forced
        && s.composer_edit.focused
    {
        container = container.outline(2.0, 2.0, highlight);
    }
    container.on_key_preview(move |s: &mut DesktopState, ev: &KeyEvent, tx: &mut Tx| {
        if s.is_sending(room_id) {
            return false;
        }
        if tx.key_repeat()
            && ev.key == rune::Key::Backspace
            && s.composer_input.marked_quote.is_some()
        {
            return true;
        }
        if s.inline_quote_key(ev) {
            s.autocomplete_idx = 0;
            sync_autocomplete_dismissal(s);
            s.note_composer_typing(room_id);
            return true;
        }
        let handled = handle_composer_key_preview(s, ev, tx);
        s.flush_pending_clipboard(tx);
        handled
    })
}

pub(super) fn dismiss_icon_button(
    key: String,
    a11y_label: &'static str,
    disabled: bool,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let base = row()
        .key(key)
        .help(a11y_label)
        .center()
        .size(24.0, 24.0)
        .radius(t.r_row)
        .fill(Color::TRANSPARENT);
    if disabled {
        let body = base
            .cursor(Cursor::NotAllowed)
            .hit()
            .child(icons::svg(&icons::CLOSE, 12.0, t.faint).a11y_hidden());
        headless::Button::new(body)
            .label(a11y_label)
            .disabled(true)
            .build()
    } else {
        let body = kit_focus_ring(
            base.cursor(Cursor::Pointer)
                .hit()
                .hover_fill(k.c.hover)
                .child(icons::svg(&icons::CLOSE, 12.0, t.muted).a11y_hidden()),
            k,
        );
        headless::Button::new(body)
            .label(a11y_label)
            .press_on_return(true)
            .on_press(on_press)
            .build()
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

#[cfg(test)]
mod a11y18_tests {
    use pp_protocol::types::{GoalState, HeldItem, NamedSkill, ProjectTrust, TrustChoice, WatchState};
    use pp_state::{AppAction, ConnectionStatus};
    use rune::runtime::ElementInfo;
    use rune::{A11yAuditRule, Color, Cx, El, Env, Key, KeyEvent, Mods, PaintCommand, Runtime, col};
    use tokio::sync::mpsc;

    use crate::app_state::{DesktopState, Overlay, PendingAttachment, PipQuote};
    use crate::text_flow::check::assert_no_horizontal_overflow;
    use crate::theme_kit::{PocketTokens, build_kit_cached_for_state};
    use crate::worker::BackendCommand;

    use super::{render_composer, render_pip_quote_strip};

    fn composer_only_view(s: &DesktopState, _: &mut Cx<DesktopState>) -> El {
        let k = build_kit_cached_for_state(s);
        let room = s.app.active_room().expect("active demo room");
        col()
            .key("a11y18-composer-root")
            .w_full()
            .child(render_composer(s, room, &k))
    }

    fn pip_quote_only_view(s: &DesktopState, _: &mut Cx<DesktopState>) -> El {
        let k = build_kit_cached_for_state(s);
        let t = *k.ext::<PocketTokens>();
        let mut root = col().key("a11y18-pip-root").w_full();
        if let Some(strip) = render_pip_quote_strip(s, &k, &t) {
            root = root.child(strip);
        }
        root
    }

    fn connected_owner_state() -> (DesktopState, mpsc::UnboundedReceiver<BackendCommand>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.app.connection = ConnectionStatus::Connected {
            url: "http://127.0.0.1:8787".into(),
        };
        st.app.user.id = "u-jordan".into();
        st.app.user.role = "owner".into();
        (st, rx)
    }

    fn drain_cmds(rx: &mut mpsc::UnboundedReceiver<BackendCommand>) -> Vec<BackendCommand> {
        let mut out = Vec::new();
        while let Ok(cmd) = rx.try_recv() {
            out.push(cmd);
        }
        out
    }

    fn find_by_key(rt: &Runtime<DesktopState>, key: &str) -> Option<ElementInfo> {
        rt.elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
    }

    fn find_button_by_name(rt: &Runtime<DesktopState>, name: &str) -> Option<ElementInfo> {
        rt.elements().into_iter().find(|e| {
            !e.exiting
                && e.role == "button"
                && e.accessible_name
                    .as_deref()
                    .or(e.label.as_deref())
                    == Some(name)
        })
    }

    fn a11y_name(e: &ElementInfo) -> String {
        e.accessible_name
            .clone()
            .or_else(|| e.label.clone())
            .unwrap_or_default()
    }

    fn color_close(a: Color, b: Color) -> bool {
        (a.r - b.r).abs() < 1e-3
            && (a.g - b.g).abs() < 1e-3
            && (a.b - b.b).abs() < 1e-3
            && (a.a - b.a).abs() < 1e-3
    }

    fn has_kit_focus_ring(rt: &mut Runtime<DesktopState>, clock: f64, ring_color: Color) -> bool {
        let snap = rt.frame_snapshot(clock);
        snap.snapshot.commands.iter().any(|cmd| {
            matches!(
                cmd,
                PaintCommand::Outline {
                    width,
                    color,
                    ..
                } if *width > 0.0 && color_close(*color, ring_color)
            )
        })
    }

    fn tab_until_key(rt: &mut Runtime<DesktopState>, target_key: &str, clock: &mut f64) -> bool {
        for _ in 0..80 {
            rt.key(KeyEvent {
                key: Key::Tab,
                mods: Mods::NONE,
            });
            *clock += 0.05;
            rt.frame(*clock);
            if rt.presented_focus_key() == Some(target_key) {
                return true;
            }
        }
        false
    }

    fn tab_until_button_name(
        rt: &mut Runtime<DesktopState>,
        target_name: &str,
        clock: &mut f64,
    ) -> bool {
        for _ in 0..80 {
            rt.key(KeyEvent {
                key: Key::Tab,
                mods: Mods::NONE,
            });
            *clock += 0.05;
            rt.frame(*clock);
            let matched = rt.elements().iter().any(|e| {
                !e.exiting && e.focused && e.role == "button" && a11y_name(e) == target_name
            });
            if matched {
                return true;
            }
        }
        false
    }

    #[inline(never)]
    fn check_composer_dismiss_buttons() -> Vec<String> {
        let mut failures = Vec::new();
        let (mut st, mut rx) = connected_owner_state();
        st.app
            .push_quoted_entry(101, (7, "Quoted excerpt for A11Y-18".into()));
        st.pending_attachments.of_mut(101).push(PendingAttachment {
            local_id: 1,
            filename: "notes.txt".into(),
            mime: "text/plain".into(),
            size: 120,
            uploading: false,
            error: None,
            uploaded: None,
            preview_key: None,
        });
        st.pending_attachments.show(Some(101));
        st.app.rooms.get_mut(&101).unwrap().held = vec![HeldItem {
            key: "held-1".into(),
            mode: "steer".into(),
            by: Some("u-jordan".into()),
            text: "Hold this message".into(),
        }];
        drain_cmds(&mut rx);
        let ring_color = build_kit_cached_for_state(&st).c.border_focus;

        let mut rt = Runtime::new(st, composer_only_view, (720.0, 520.0), Env::new(true, 1.0));
        let mut clock = 0.0;
        for _ in 0..4 {
            rt.frame(clock);
            clock += 0.25;
        }

        for key in ["held-drop-held-1", "composer-quote-dismiss", "pending-att-remove-1"] {
            let Some(el) = find_by_key(&rt, key) else {
                failures.push(format!("missing dismiss button `{key}`"));
                continue;
            };
            if el.role != "button" {
                failures.push(format!("`{key}` role was {:?}, expected \"button\"", el.role));
            }
            let name = a11y_name(&el);
            if !name.starts_with("Remove ") {
                failures.push(format!(
                    "`{key}` accessible name {name:?} must start with \"Remove \""
                ));
            }
            if !el.focusable {
                failures.push(format!("`{key}` must be a Tab stop (focusable=true)"));
            }
            if el.rect[2] < 24.0 || el.rect[3] < 24.0 {
                failures.push(format!(
                    "`{key}` rect {:.1}x{:.1} is smaller than 24x24 pt",
                    el.rect[2], el.rect[3]
                ));
            }
            if el.target[2] < 24.0 || el.target[3] < 24.0 {
                failures.push(format!(
                    "`{key}` target {:.1}x{:.1} is smaller than 24x24 pt",
                    el.target[2], el.target[3]
                ));
            }
        }

        for issue in rt.a11y_audit() {
            if matches!(
                issue.key.as_deref(),
                Some("held-drop-held-1" | "composer-quote-dismiss" | "pending-att-remove-1")
            ) {
                failures.push(format!(
                    "a11y_audit issue on {:?}: {:?} ({})",
                    issue.key, issue.rule, issue.detail
                ));
            }
        }

        // Tab to each dismiss button, check focus ring, and activate with Return.
        if !tab_until_key(&mut rt, "held-drop-held-1", &mut clock) {
            failures.push("Tab did not reach `held-drop-held-1`".into());
        } else {
            if !has_kit_focus_ring(&mut rt, clock, ring_color) {
                failures.push("focused `held-drop-held-1` must paint kit focus ring".into());
            }
            rt.key(KeyEvent {
                key: Key::Enter,
                mods: Mods::NONE,
            });
            clock += 0.1;
            rt.frame(clock);
            let cmds = drain_cmds(&mut rx);
            if !cmds.iter().any(|c| {
                matches!(
                    c,
                    BackendCommand::App(AppAction::HeldDrop { id: 101, key }) if key == "held-1"
                )
            }) {
                failures.push(format!(
                    "Return on `held-drop-held-1` must dispatch HeldDrop, got {cmds:?}"
                ));
            }
        }

        if !tab_until_key(&mut rt, "composer-quote-dismiss", &mut clock) {
            failures.push("Tab did not reach `composer-quote-dismiss`".into());
        } else {
            if !has_kit_focus_ring(&mut rt, clock, ring_color) {
                failures.push("focused `composer-quote-dismiss` must paint kit focus ring".into());
            }
            rt.key(KeyEvent {
                key: Key::Enter,
                mods: Mods::NONE,
            });
            clock += 0.1;
            rt.frame(clock);
            if rt.state.app.quoted_entry_of(101).is_some() {
                failures.push("Return on `composer-quote-dismiss` must remove the quote".into());
            }
        }

        if !tab_until_key(&mut rt, "pending-att-remove-1", &mut clock) {
            failures.push("Tab did not reach `pending-att-remove-1`".into());
        } else {
            if !has_kit_focus_ring(&mut rt, clock, ring_color) {
                failures.push("focused `pending-att-remove-1` must paint kit focus ring".into());
            }
            rt.key(KeyEvent {
                key: Key::Enter,
                mods: Mods::NONE,
            });
            clock += 0.1;
            rt.frame(clock);
            if !rt.state.pending_attachments.of(101).is_empty() {
                failures.push(
                    "Return on `pending-att-remove-1` must remove the pending attachment".into(),
                );
            }
        }

        failures
    }

    #[inline(never)]
    fn check_pip_quote_dismiss_and_space() -> Vec<String> {
        let mut failures = Vec::new();
        let (mut st, _rx) = connected_owner_state();
        st.pip_quote = Some(Box::new(PipQuote {
            text: "PiP quoted passage".into(),
            session: Some(101),
        }));
        let ring_color = build_kit_cached_for_state(&st).c.border_focus;

        let mut rt = Runtime::new(st, pip_quote_only_view, (480.0, 200.0), Env::new(true, 1.0));
        let mut clock = 0.0;
        for _ in 0..4 {
            rt.frame(clock);
            clock += 0.25;
        }

        match find_by_key(&rt, "pip-quote-dismiss") {
            None => failures.push("missing `pip-quote-dismiss`".into()),
            Some(el) => {
                if el.role != "button" || !el.focusable {
                    failures.push(format!(
                        "`pip-quote-dismiss` must be a focusable button (role={:?}, focusable={})",
                        el.role, el.focusable
                    ));
                }
                let name = a11y_name(&el);
                if !name.starts_with("Remove ") {
                    failures.push(format!(
                        "`pip-quote-dismiss` name {name:?} must start with \"Remove \""
                    ));
                }
                if el.rect[2] < 24.0 || el.rect[3] < 24.0 {
                    failures.push(format!(
                        "`pip-quote-dismiss` rect {:.1}x{:.1} < 24x24 pt",
                        el.rect[2], el.rect[3]
                    ));
                }
            }
        }

        if !tab_until_key(&mut rt, "pip-quote-dismiss", &mut clock) {
            failures.push("Tab did not reach `pip-quote-dismiss`".into());
        } else {
            if !has_kit_focus_ring(&mut rt, clock, ring_color) {
                failures.push("focused `pip-quote-dismiss` must paint kit focus ring".into());
            }
            rt.key(KeyEvent {
                key: Key::Text(" ".into()),
                mods: Mods::NONE,
            });
            clock += 0.1;
            rt.frame(clock);
            if rt.state.pip_quote.is_some() {
                failures.push("Space on `pip-quote-dismiss` must clear pip_quote".into());
            }
        }

        failures
    }

    #[test]
    fn sending_disables_attachment_retry_but_not_held_message_dismissal() {
        let (mut st, _rx) = connected_owner_state();
        st.composer_edit.replace_text("in flight");
        st.submit_composer();
        st.app.rooms.get_mut(&101).unwrap().held = vec![HeldItem {
            key: "prior".into(),
            mode: "steer".into(),
            by: Some("u-jordan".into()),
            text: "Hold this message".into(),
        }];
        st.pending_attachments.of_mut(101).push(PendingAttachment {
            local_id: 3,
            filename: "retry.md".into(),
            mime: "text/markdown".into(),
            size: 64,
            uploading: false,
            error: Some("Failed".into()),
            uploaded: None,
            preview_key: None,
        });
        st.pending_attachments.show(Some(101));
        let mut rt = Runtime::new(st, composer_only_view, (720.0, 520.0), Env::new(true, 1.0));
        rt.frame(0.0);
        assert!(find_by_key(&rt, "pending-att-retry-3").unwrap().disabled);
        assert!(!find_by_key(&rt, "held-drop-prior").unwrap().disabled);
        rt.update(|s, _| s.sending_messages.clear());
        rt.frame(0.25);
        assert!(!find_by_key(&rt, "pending-att-retry-3").unwrap().disabled);
    }

    #[inline(never)]
    fn check_disabled_dismiss_while_sending() -> Vec<String> {
        let mut failures = Vec::new();
        let (mut st, _rx) = connected_owner_state();
        st.composer_edit.replace_text("in flight");
        st.submit_composer();
        st.app.push_quoted_entry(101, (7, "Keep quote".into()));
        st.pending_attachments.of_mut(101).push(PendingAttachment {
            local_id: 2,
            filename: "spec.md".into(),
            mime: "text/markdown".into(),
            size: 64,
            uploading: false,
            error: None,
            uploaded: None,
            preview_key: None,
        });
        st.pending_attachments.show(Some(101));

        let mut rt = Runtime::new(st, composer_only_view, (720.0, 520.0), Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.25);
        }

        for key in ["composer-quote-dismiss", "pending-att-remove-2"] {
            let Some(el) = find_by_key(&rt, key) else {
                failures.push(format!("missing disabled dismiss button `{key}`"));
                continue;
            };
            if el.role != "button" || !el.disabled || el.focusable {
                failures.push(format!(
                    "disabled `{key}` must expose role=button, disabled=true, focusable=false; \
                     got role={:?}, disabled={}, focusable={}",
                    el.role, el.disabled, el.focusable
                ));
            }
            if el.rect[2] < 24.0 || el.rect[3] < 24.0 {
                failures.push(format!(
                    "disabled `{key}` rect {:.1}x{:.1} < 24x24 pt",
                    el.rect[2], el.rect[3]
                ));
            }
        }

        failures
    }

    #[test]
    fn a11y18_dismiss_buttons_are_tab_stops_24pt() {
        let mut failures = Vec::new();
        failures.extend(check_composer_dismiss_buttons());
        failures.extend(check_pip_quote_dismiss_and_space());
        failures.extend(check_disabled_dismiss_while_sending());
        let counts = crate::ui::a11y_budget_tests::measure_prefixes(
            crate::ui::a11y_budget_tests::View::ComposerBars,
            (1280.0, 800.0),
            &[
                "composer-quote-dismiss",
                "composer-held-bar",
                "held-",
                "pending-att-remove-",
            ],
        );
        if counts != crate::ui::a11y_budget_tests::Counts::default() {
            failures.push(format!(
                "View::ComposerBars A11Y-18 prefixes must have 0 audit issues, got {counts:?}"
            ));
        }
        assert!(
            failures.is_empty(),
            "A11Y-18 dismiss button failures ({}):\n- {}",
            failures.len(),
            failures.join("\n- ")
        );
    }

    #[inline(never)]
    fn check_driver_and_held_context_bars() -> Vec<String> {
        let mut failures = Vec::new();
        let (mut st, mut rx) = connected_owner_state();
        {
            let room = st.app.rooms.get_mut(&101).unwrap();
            room.turns.on = true;
            room.turns.driver = Some("u-jordan".into());
            room.held = vec![HeldItem {
                key: "h1".into(),
                mode: "steer".into(),
                by: Some("u-jordan".into()),
                text: "Held prompt".into(),
            }];
        }
        drain_cmds(&mut rx);
        let ring_color = build_kit_cached_for_state(&st).c.border_focus;

        let mut rt = Runtime::new(st, composer_only_view, (720.0, 520.0), Env::new(true, 1.0));
        let mut clock = 0.0;
        for _ in 0..4 {
            rt.frame(clock);
            clock += 0.25;
        }

        assert_no_horizontal_overflow(&rt, "composer-driver-bar", "driver bar at 720");
        assert_no_horizontal_overflow(&rt, "composer-held-bar", "held bar at 720");

        for expected_name in ["Release", "Send all", "Edit held message"] {
            let Some(el) = find_button_by_name(&rt, expected_name) else {
                failures.push(format!("missing context bar button `{expected_name}`"));
                continue;
            };
            if !el.focusable {
                failures.push(format!("`{expected_name}` must be focusable"));
            }
            if el.rect[2] < 24.0 || el.rect[3] < 24.0 {
                failures.push(format!(
                    "`{expected_name}` rect {:.1}x{:.1} is smaller than 24x24 pt",
                    el.rect[2], el.rect[3]
                ));
            }
        }

        // Driver bar: Tab + Return and Space -> TurnsAction { action: "yield" }.
        if !tab_until_button_name(&mut rt, "Release", &mut clock) {
            failures.push("Tab did not reach driver bar `Release`".into());
        } else {
            if !has_kit_focus_ring(&mut rt, clock, ring_color) {
                failures.push("focused `Release` must paint kit focus ring".into());
            }
            for (label, key) in [("Return", Key::Enter), ("Space", Key::Text(" ".into()))] {
                rt.key(KeyEvent {
                    key,
                    mods: Mods::NONE,
                });
                clock += 0.1;
                rt.frame(clock);
                let cmds = drain_cmds(&mut rx);
                if !cmds.iter().any(|c| {
                    matches!(
                        c,
                        BackendCommand::App(AppAction::TurnsAction { id: 101, action })
                            if action == "yield"
                    )
                }) {
                    failures.push(format!(
                        "{label} on `Release` must dispatch TurnsAction(yield), got {cmds:?}"
                    ));
                }
            }
        }

        // Held bar Send all: Tab + Return and Space -> HeldSend(101).
        if !tab_until_button_name(&mut rt, "Send all", &mut clock) {
            failures.push("Tab did not reach held bar `Send all`".into());
        } else {
            if !has_kit_focus_ring(&mut rt, clock, ring_color) {
                failures.push("focused `Send all` must paint kit focus ring".into());
            }
            for (label, key) in [("Return", Key::Enter), ("Space", Key::Text(" ".into()))] {
                rt.key(KeyEvent {
                    key,
                    mods: Mods::NONE,
                });
                clock += 0.1;
                rt.frame(clock);
                let cmds = drain_cmds(&mut rx);
                if !cmds
                    .iter()
                    .any(|c| matches!(c, BackendCommand::App(AppAction::HeldSend(101))))
                {
                    failures.push(format!(
                        "{label} on `Send all` must dispatch HeldSend(101), got {cmds:?}"
                    ));
                }
            }
        }

        // Held bar Edit: Tab + Return -> EditHeld { conv_id: 101, key: "h1" }.
        if !tab_until_key(&mut rt, "held-edit-h1", &mut clock) {
            failures.push("Tab did not reach `held-edit-h1`".into());
        } else {
            if !has_kit_focus_ring(&mut rt, clock, ring_color) {
                failures.push("focused `held-edit-h1` must paint kit focus ring".into());
            }
            rt.key(KeyEvent {
                key: Key::Enter,
                mods: Mods::NONE,
            });
            clock += 0.1;
            rt.frame(clock);
            let cmds = drain_cmds(&mut rx);
            if !cmds.iter().any(|c| {
                matches!(
                    c,
                    BackendCommand::EditHeld { conv_id: 101, key } if key == "h1"
                )
            }) {
                failures.push(format!(
                    "Return on `held-edit-h1` must dispatch EditHeld(h1), got {cmds:?}"
                ));
            }
        }

        failures
    }

    #[inline(never)]
    fn check_goal_and_watch_context_bars() -> Vec<String> {
        let mut failures = Vec::new();
        let (mut st, mut rx) = connected_owner_state();
        {
            let room = st.app.rooms.get_mut(&101).unwrap();
            room.goal = Some(GoalState {
                command: "cargo test".into(),
                by: Some("Owner".into()),
                status: "working".into(),
                tries: 1,
                max: 5,
            });
            room.watch = Some(WatchState {
                number: 12,
                url: "https://github.com/octo/repo/pull/12".into(),
                title: "A11Y-18 PR".into(),
                status: "watching".into(),
                ..Default::default()
            });
        }
        drain_cmds(&mut rx);
        let ring_color = build_kit_cached_for_state(&st).c.border_focus;

        let mut rt = Runtime::new(st, composer_only_view, (720.0, 520.0), Env::new(true, 1.0));
        let mut clock = 0.0;
        for _ in 0..4 {
            rt.frame(clock);
            clock += 0.25;
        }

        for key in ["composer-goal-clear", "composer-watch-open", "composer-watch-stop"] {
            let Some(el) = find_by_key(&rt, key) else {
                failures.push(format!("missing goal/watch button `{key}`"));
                continue;
            };
            if el.role != "button" || !el.focusable {
                failures.push(format!(
                    "`{key}` must be a focusable button (role={:?}, focusable={})",
                    el.role, el.focusable
                ));
            }
            if el.rect[2] < 24.0 || el.rect[3] < 24.0 {
                failures.push(format!(
                    "`{key}` rect {:.1}x{:.1} is smaller than 24x24 pt",
                    el.rect[2], el.rect[3]
                ));
            }
        }

        if !tab_until_key(&mut rt, "composer-goal-clear", &mut clock) {
            failures.push("Tab did not reach `composer-goal-clear`".into());
        } else {
            if !has_kit_focus_ring(&mut rt, clock, ring_color) {
                failures.push("focused `composer-goal-clear` must paint kit focus ring".into());
            }
            rt.key(KeyEvent {
                key: Key::Enter,
                mods: Mods::NONE,
            });
            clock += 0.1;
            rt.frame(clock);
            let cmds = drain_cmds(&mut rx);
            if !cmds
                .iter()
                .any(|c| matches!(c, BackendCommand::ClearGoal { id: 101 }))
            {
                failures.push(format!(
                    "Return on `composer-goal-clear` must dispatch ClearGoal, got {cmds:?}"
                ));
            }
        }

        if !tab_until_key(&mut rt, "composer-watch-stop", &mut clock) {
            failures.push("Tab did not reach `composer-watch-stop`".into());
        } else {
            if !has_kit_focus_ring(&mut rt, clock, ring_color) {
                failures.push("focused `composer-watch-stop` must paint kit focus ring".into());
            }
            rt.key(KeyEvent {
                key: Key::Enter,
                mods: Mods::NONE,
            });
            clock += 0.1;
            rt.frame(clock);
            let cmds = drain_cmds(&mut rx);
            if !cmds
                .iter()
                .any(|c| matches!(c, BackendCommand::UnwatchPr { id: 101 }))
            {
                failures.push(format!(
                    "Return on `composer-watch-stop` must dispatch UnwatchPr, got {cmds:?}"
                ));
            }
        }

        failures
    }

    #[inline(never)]
    fn check_trust_bar_context_buttons() -> Vec<String> {
        let mut failures = Vec::new();
        let (mut st, mut rx) = connected_owner_state();
        let cwd = st.app.rooms[&101].agent.cwd.clone();
        st.app.rooms.get_mut(&101).unwrap().project_trust = Some((
            cwd.clone(),
            ProjectTrust {
                folder: cwd.clone(),
                parent: Some("/home/user/Development".into()),
                saved: None,
                default_project_trust: Some(serde_json::Value::String("ask".into())),
                trusted: false,
                folders: vec![format!("{cwd}/.agents/skills")],
                skills: vec![NamedSkill {
                    name: "review".into(),
                    description: "Review PRs".into(),
                }],
                own_skills: Vec::new(),
                settings: true,
                ask: true,
                unreadable: false,
            },
        ));
        drain_cmds(&mut rx);
        let ring_color = build_kit_cached_for_state(&st).c.border_focus;

        let mut rt = Runtime::new(st, composer_only_view, (720.0, 520.0), Env::new(true, 1.0));
        let mut clock = 0.0;
        for _ in 0..4 {
            rt.frame(clock);
            clock += 0.25;
        }

        for key in ["trust-bar-distrust", "trust-bar-review", "trust-bar-not-now"] {
            let Some(el) = find_by_key(&rt, key) else {
                failures.push(format!("missing trust bar button `{key}`"));
                continue;
            };
            if el.role != "button" || !el.focusable {
                failures.push(format!(
                    "`{key}` must be a focusable button (role={:?}, focusable={})",
                    el.role, el.focusable
                ));
            }
            if el.rect[2] < 24.0 || el.rect[3] < 24.0 {
                failures.push(format!(
                    "`{key}` rect {:.1}x{:.1} is smaller than 24x24 pt",
                    el.rect[2], el.rect[3]
                ));
            }
        }

        if !tab_until_key(&mut rt, "trust-bar-distrust", &mut clock) {
            failures.push("Tab did not reach `trust-bar-distrust`".into());
        } else {
            if !has_kit_focus_ring(&mut rt, clock, ring_color) {
                failures.push("focused `trust-bar-distrust` must paint kit focus ring".into());
            }
            rt.key(KeyEvent {
                key: Key::Enter,
                mods: Mods::NONE,
            });
            clock += 0.1;
            rt.frame(clock);
            let cmds = drain_cmds(&mut rx);
            if !cmds.iter().any(|c| {
                matches!(
                    c,
                    BackendCommand::SetTrust {
                        id: 101,
                        choice: TrustChoice::Distrust
                    }
                )
            }) {
                failures.push(format!(
                    "Return on `trust-bar-distrust` must dispatch SetTrust(Distrust), got {cmds:?}"
                ));
            }
        }

        rt.state.trust_saving = None;
        rt.invalidate();
        clock += 0.25;
        rt.frame(clock);

        if !tab_until_key(&mut rt, "trust-bar-review", &mut clock) {
            failures.push("Tab did not reach `trust-bar-review`".into());
        } else {
            if !has_kit_focus_ring(&mut rt, clock, ring_color) {
                failures.push("focused `trust-bar-review` must paint kit focus ring".into());
            }
            rt.key(KeyEvent {
                key: Key::Enter,
                mods: Mods::NONE,
            });
            clock += 0.1;
            rt.frame(clock);
            if rt.state.overlay != Some(Overlay::Trust) {
                failures.push("Return on `trust-bar-review` must open Overlay::Trust".into());
            }
        }

        rt.state.overlay = None;
        rt.invalidate();
        clock += 0.25;
        rt.frame(clock);

        if !tab_until_key(&mut rt, "trust-bar-not-now", &mut clock) {
            failures.push("Tab did not reach `trust-bar-not-now`".into());
        } else {
            if !has_kit_focus_ring(&mut rt, clock, ring_color) {
                failures.push("focused `trust-bar-not-now` must paint kit focus ring".into());
            }
            rt.key(KeyEvent {
                key: Key::Enter,
                mods: Mods::NONE,
            });
            clock += 0.1;
            rt.frame(clock);
            if !rt.state.trust_deferred_folders.contains(&cwd) {
                failures.push("Return on `trust-bar-not-now` must defer project trust".into());
            }
        }

        failures
    }

    #[test]
    fn a11y18_context_bar_buttons_press_on_return() {
        let mut failures = Vec::new();
        failures.extend(check_driver_and_held_context_bars());
        failures.extend(check_goal_and_watch_context_bars());
        failures.extend(check_trust_bar_context_buttons());
        assert!(
            failures.is_empty(),
            "A11Y-18 context bar button failures ({}):\n- {}",
            failures.len(),
            failures.join("\n- ")
        );
    }

    #[inline(never)]
    fn check_empty_input_height_and_first_line() -> Vec<String> {
        let mut failures = Vec::new();
        let (st, _rx) = connected_owner_state();
        let mut rt = Runtime::new(st, composer_only_view, (720.0, 480.0), Env::new(true, 1.0));
        let mut clock = 0.0;
        for _ in 0..4 {
            rt.frame(clock);
            clock += 0.25;
        }

        let Some(empty_input) = find_by_key(&rt, "input") else {
            return vec!["missing composer `input` element".into()];
        };
        let Some(empty_card) = find_by_key(&rt, "composer-card") else {
            return vec!["missing `composer-card` element".into()];
        };

        if empty_input.rect[3] < 24.0 {
            failures.push(format!(
                "empty composer `input` height {:.1} pt < 24.0 pt",
                empty_input.rect[3]
            ));
        }
        if empty_input.target[3] < 24.0 {
            failures.push(format!(
                "empty composer `input` target height {:.1} pt < 24.0 pt",
                empty_input.target[3]
            ));
        }
        for issue in rt.a11y_audit() {
            if issue.rule == A11yAuditRule::SmallTarget && issue.key.as_deref() == Some("input") {
                failures.push(format!(
                    "empty composer `input` failed SmallTarget audit: {}",
                    issue.detail
                ));
            }
        }

        // Focus the empty composer and type a first line: height must not jump.
        rt.click("input");
        clock += 0.1;
        rt.frame(clock);
        rt.key(KeyEvent {
            key: Key::Text("Hello Pi".into()),
            mods: Mods::NONE,
        });
        for _ in 0..4 {
            clock += 0.1;
            rt.frame(clock);
        }

        let typed_input = find_by_key(&rt, "input").expect("composer input after typing");
        let typed_card = find_by_key(&rt, "composer-card").expect("composer card after typing");
        if (typed_input.rect[3] - empty_input.rect[3]).abs() >= 0.5 {
            failures.push(format!(
                "typing first line jumped composer `input` height from {:.1} to {:.1} pt",
                empty_input.rect[3], typed_input.rect[3]
            ));
        }
        if (typed_card.rect[3] - empty_card.rect[3]).abs() >= 0.5 {
            failures.push(format!(
                "typing first line jumped `composer-card` height from {:.1} to {:.1} pt",
                empty_card.rect[3], typed_card.rect[3]
            ));
        }

        // Adding a second line must still grow the composer smoothly.
        rt.key(KeyEvent {
            key: Key::Enter,
            mods: Mods::SHIFT,
        });
        clock += 0.1;
        rt.frame(clock);
        rt.key(KeyEvent {
            key: Key::Text("Second line".into()),
            mods: Mods::NONE,
        });
        for _ in 0..6 {
            clock += 0.2;
            rt.frame(clock);
        }
        let two_line_input = find_by_key(&rt, "input").expect("composer input on 2 lines");
        if two_line_input.rect[3] <= typed_input.rect[3] + 4.0 {
            failures.push(format!(
                "second line did not grow composer `input` (1-line={:.1}, 2-line={:.1})",
                typed_input.rect[3], two_line_input.rect[3]
            ));
        }

        failures
    }

    #[test]
    fn a11y18_empty_input_24pt() {
        let failures = check_empty_input_height_and_first_line();
        assert!(
            failures.is_empty(),
            "A11Y-18 empty input failures ({}):\n- {}",
            failures.len(),
            failures.join("\n- ")
        );
    }
}
