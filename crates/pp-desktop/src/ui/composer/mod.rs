mod attachments;
mod autocomplete;
mod bars;
mod mode;
mod toolbar;

use std::cell::Cell;
use std::path::PathBuf;

use pp_state::{
    ColumnWidth, RoomState, SendMode,
};
use rune::{
    AutoComplete, Color, Cursor, El, KeyEvent, Shadow,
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
use self::bars::{
    render_driver_bar, render_goal_watch_bar, render_held_bar_for_state, render_parent_bar,
    render_plan_bar, render_queued_inbox_strip_for_state, render_quote_strip,
};
use self::toolbar::render_composer_toolbar;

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
            room.goal.as_ref(),
            room.watch.as_ref(),
            k,
            &t,
        ));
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
            render_pending_attachments_row(s, k, t)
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
        .on_key_preview(move |s: &mut DesktopState, ev: &KeyEvent, _tx: &mut Tx| {
            if s.is_sending(room_id) {
                return false;
            }
            handle_composer_key_preview(s, ev)
        })
        .on_edit(|s: &mut DesktopState| &mut s.composer_edit)
        .on_change(|s: &mut DesktopState, _tx: &mut Tx| {
            s.save_current_draft();
            s.autocomplete_idx = 0;
            sync_autocomplete_dismissal(s);
        })
        .on_submit(move |s: &mut DesktopState, _tx: &mut Tx| {
            if !s.is_sending(room_id) && !has_blocking_attachments(s) {
                s.submit_composer();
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
}
