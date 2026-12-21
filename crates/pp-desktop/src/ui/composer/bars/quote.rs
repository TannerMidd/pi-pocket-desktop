
use pp_protocol::types::ConversationId;
use pp_state::QuoteStyle;
use rune::{
    Align, Color, Cursor, El, LineFill, SelectionChange, Side, TextHighlight, TextSelection, Tx,
    col, el, row, text,
};
use rune_kit::{Kit, headless};

use crate::app_state::{DesktopState, PipQuote, ReplySelection, inline_quotes};
use crate::theme_kit::PocketTokens;
use crate::ui::icons;
use crate::ui::server_compat::{ServerFeature, server_feature_available};
use crate::ui::sheets_settings::widgets::{kit_focus_ring, sheet_button};

use super::super::{dismiss_icon_button, single_line_preview};

/// The pill's height, for the choice of side (`web/quote-reply.js` `HEIGHT`).
const PILL_HEIGHT: f32 = 32.0;
/// The space between the selected line and the pill (`web/quote-reply.js`).
const PILL_GAP: f32 = 8.0;

/// The entry id of a quote that has no entry yet (X-290): a live thought or a pending shell card.
/// The web quotes the text only; the strip shows no entry number for it.
pub(crate) const NO_ENTRY: u64 = 0;

/// The entry id of a quote root (`web/quote-reply.js` `QUOTE_ROOT`), from the root's key: a
/// reply body (`{pane}-asst-{id}-body`), a step body (a thought, `{pane}-…thought-{id}-{n}-body`,
/// or a tool call, `{pane}-tc-{id}-{n}…-body`), a shell card (`{pane}-sh-{id}`), or a person's
/// message (`{pane}-user-{id}-body`). A live thought (`{pane}-live-thought-{n}-body`) and a
/// pending shell card (`{pane}-sh-pend-{task}`) have no entry yet: [`NO_ENTRY`] (X-290).
pub(crate) fn quote_root_entry(key: &str) -> Option<u64> {
    let number = |s: &str| s.parse::<u64>().ok();
    let Some(rest) = key.strip_suffix("-body") else {
        let (_, id) = key.rsplit_once("-sh-")?;
        return match id.strip_prefix("pend-") {
            Some(task) => number(task).map(|_| NO_ENTRY),
            None => number(id),
        };
    };
    if let Some((_, n)) = rest.rsplit_once("-live-thought-") {
        return number(n).map(|_| NO_ENTRY);
    }
    if let Some(id) = rest.rsplit_once("-asst-").and_then(|(_, id)| number(id)) {
        return Some(id);
    }
    if let Some(id) = rest.rsplit_once("-user-").and_then(|(_, id)| number(id)) {
        return Some(id);
    }
    if let Some((_, tail)) = rest.rsplit_once("-thought-") {
        let (id, n) = tail.split_once('-')?;
        return number(n).and(number(id));
    }
    let (_, tail) = rest.split_once("-tc-")?;
    let (id, _) = tail.split_once('-')?;
    number(id)
}

/// The quote root of `path` (the innermost one) as `(its path, its key, its entry id)`, and the
/// key of the scroll view around it.
fn quote_root_of(path: &str) -> Option<(String, String, u64, Option<String>)> {
    let segs: Vec<&str> = path.split('/').collect();
    let (at, entry) = segs
        .iter()
        .enumerate()
        .rev()
        .find_map(|(i, seg)| quote_root_entry(seg).map(|id| (i, id)))?;
    let bounds = segs[..at]
        .iter()
        .rev()
        .find(|seg| seg.ends_with("-scroll"))
        .map(|seg| (*seg).to_string());
    Some((segs[..=at].join("/"), segs[at].to_string(), entry, bounds))
}

/// What selection `sel` gives the Reply pill (`web/quote-reply.js` `selected`): the root's key,
/// the scroll view's key, the entry id, and the passage, when every selected text lies inside
/// one quote root.
pub(crate) fn quote_passage(sel: &TextSelection) -> Option<(String, String, u64, String)> {
    let mut selected = sel.texts().iter().filter(|t| t.is_selected());
    let (root, key, entry, bounds) = quote_root_of(selected.next()?.path())?;
    if !selected.all(|t| quote_root_of(t.path()).is_some_and(|(other, ..)| other == root)) {
        return None;
    }
    let passage = sel.text().trim();
    if passage.is_empty() {
        return None;
    }
    Some((key, bounds.unwrap_or_default(), entry, passage.to_string()))
}

/// Hears every text selection of the window (X-186): a selection inside one quote root of the
/// active session's transcript, once the press that made it lets go, keeps its passage for the
/// Reply pill; anything else drops it.
pub(crate) fn note_quote_selection(st: &mut DesktopState, change: &SelectionChange, _tx: &mut Tx) {
    // A drag changes the selection all the time: the pill shows once the press lets go.
    let picked = change
        .selection()
        .filter(|_| !change.dragging())
        .and_then(quote_passage);
    let next = match (picked, st.app.active_session) {
        (Some((anchor, bounds, entry_id, text)), Some(conv_id)) => {
            Some(Box::new(ReplySelection {
                conv_id,
                entry_id,
                anchor,
                bounds,
                text,
            }))
        }
        _ => None,
    };
    if st.reply_selection != next {
        st.reply_selection = next;
    }
}

/// Whether the pill offers Reply (`web/quote-reply.js` `buttons`): the Reply switch is on and
/// the session shows its message box.
fn reply_shown(s: &DesktopState, room_id: ConversationId) -> bool {
    s.app.quote_reply
        && s.app
            .rooms
            .get(&room_id)
            .is_some_and(|room| room.missing.is_none())
}

/// Whether the pill offers Ask PiP (`web/quote-reply.js` `buttons`): the Ask PiP switch is on,
/// PiP is on, and the session is not PiP's own.
fn ask_pip_shown(s: &DesktopState, room_id: ConversationId) -> bool {
    s.app.ask_pip_quote
        && s.app.server_meta.pip
        && server_feature_available(s, ServerFeature::AssistantMode)
        && s.app
            .rooms
            .get(&room_id)
            .is_none_or(|room| room.header.pip != Some(true))
}

/// Where the pill goes (X-185, X-310, `web/quote-reply.js` `selected`): under the last selected
/// line, at its end; above the first line when there is no room under the last one inside `view`;
/// pinned inside `view`'s bottom edge next to the visible part of a tall selection when there is
/// neither room under nor room over. `None` when no line shows, the selection is out of `view`,
/// or `view` is too short to hold the pill.
pub(crate) fn pill_anchor(
    rects: &[[f32; 4]],
    view: Option<[f32; 4]>,
) -> Option<([f32; 4], Side, Align)> {
    let lines: Vec<[f32; 4]> = rects.iter().copied().filter(|r| r[2] > 0.0).collect();
    let first = *lines.first()?;
    let last = *lines.last()?;
    let top = lines.iter().map(|r| r[1]).fold(f32::INFINITY, f32::min);
    let bottom = lines.iter().map(|r| r[1] + r[3]).fold(f32::NEG_INFINITY, f32::max);
    if let Some(v) = view
        && (bottom <= v[1] || top >= v[1] + v[3])
    {
        return None;
    }
    let room_under = view.is_none_or(|v| {
        let under = last[1] + last[3] + PILL_GAP;
        under >= v[1] && under + PILL_HEIGHT <= v[1] + v[3]
    });
    let room_over = view.is_none_or(|v| {
        let over_bottom = first[1] - PILL_GAP;
        over_bottom - PILL_HEIGHT >= v[1] && over_bottom <= v[1] + v[3]
    });
    if room_under {
        Some((last, Side::Bottom, Align::End))
    } else if room_over {
        Some((first, Side::Top, Align::Start))
    } else if let Some(v) = view {
        if v[3] < PILL_HEIGHT + PILL_GAP {
            return None;
        }
        let anchor_line = lines
            .iter()
            .rev()
            .copied()
            .find(|r| r[1] + r[3] > v[1] && r[1] < v[1] + v[3])
            .unwrap_or(last);
        Some(([anchor_line[0], v[1] + v[3], anchor_line[2], 0.0], Side::Top, Align::End))
    } else {
        Some((last, Side::Bottom, Align::End))
    }
}

/// One button of the pill: a keyboard button with a name (T-74).
fn pill_button(
    key: &'static str,
    label: &'static str,
    help: &'static str,
    icon: El,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState, &mut Tx) + 'static,
) -> El {
    let content = row()
        .key(key)
        .help(help)
        .keeps_text_selection()
        .items_center()
        .gap(5.0)
        .px(10.0)
        .py(5.0)
        .radius(t.r_control)
        .cursor(Cursor::Pointer)
        .hit()
        .hover_fill(k.c.hover)
        .press_fill(k.c.pressed)
        .child(icon)
        .child(text(label).font(k.ty.small_medium).color(t.text));
    headless::Button::new(kit_focus_ring(content, k))
        .label(label)
        .press_on_return(true)
        .on_press(on_press)
        .build()
}

/// The pill over a passage selected in the active session's transcript (P-117, X-185, X-186,
/// `web/quote-reply.js` `QuoteReplyButton`): Reply and Ask PiP, next to the selected lines
/// `rects` (from `Cx::selection_rects`), inside the transcript's box `view`.
pub(crate) fn render_reply_pill(
    s: &DesktopState,
    rects: &[[f32; 4]],
    view: Option<[f32; 4]>,
    k: &Kit,
) -> Option<El> {
    let t = *k.ext::<PocketTokens>();
    let pick = s.reply_selection.as_deref()?;
    let room_id = pick.conv_id;
    if s.app.active_session != Some(room_id) || pick.text.trim().is_empty() {
        return None;
    }
    let reply = reply_shown(s, room_id);
    let pip = ask_pip_shown(s, room_id);
    if !reply && !pip {
        return None;
    }
    let (rect, side, align) = pill_anchor(rects, view)?;
    let entry_id = pick.entry_id;
    let passage = pick.text.clone();
    let mut bar = row()
        .key("reply-quote-bar")
        .keeps_text_selection()
        .anchored_rect(rect, side, align, PILL_GAP)
        .anchored_in(pick.bounds.clone())
        .anchored_scope(pick.anchor.clone())
        .items_center()
        .gap(2.0)
        .padding(2.0)
        .radius(t.r_control)
        .fill(t.card_raised)
        .border(1.0, t.hair_strong)
        .shadow(4.0, 12.0, rune::Color::BLACK.alpha(if t.is_light { 0.10 } else { 0.35 }));
    if reply {
        let passage = passage.clone();
        bar = bar.child(pill_button(
            "reply-quote-pill",
            "Reply",
            "Quote this passage in the message box",
            icons::svg(&icons::CHAT, 13.0, t.text),
            k,
            &t,
            move |st: &mut DesktopState, tx: &mut Tx| {
                quote_reply(st, room_id, entry_id, selected_now(tx).unwrap_or_else(|| passage.clone()));
                tx.clear_text_selection();
                tx.focus_in("composer-card", "input", false);
            },
        ));
    }
    if pip {
        bar = bar.child(pill_button(
            "reply-ask-pip",
            "Ask PiP",
            "Ask PiP about this passage",
            icons::svg(&icons::PIP, 14.0, t.text),
            k,
            &t,
            move |st: &mut DesktopState, tx: &mut Tx| {
                let passage = selected_now(tx).unwrap_or_else(|| passage.clone());
                st.ask_pip_about(&passage, Some(room_id));
                tx.clear_text_selection();
            },
        ));
    }
    Some(bar)
}

/// The text selected at the press, when there is one.
fn selected_now(tx: &mut Tx) -> Option<String> {
    tx.text_selection()
        .map(|sel| sel.text().trim().to_string())
        .filter(|t| !t.is_empty())
}

/// Adds `passage` of entry `entry_id` after session `room_id`'s quotes (X-187,
/// `web/composer-state.js` `quoteReply`), and drops the selection's pill.
pub(crate) fn quote_reply(
    s: &mut DesktopState,
    room_id: ConversationId,
    entry_id: u64,
    passage: String,
) {
    s.reply_selection = None;
    let passage = passage.trim();
    if passage.is_empty() || s.app.active_session != Some(room_id) || s.is_sending(room_id) {
        return;
    }
    if s.is_pip_board_open() && !s.is_pip_panel_open() {
        s.pip_quote = Some(Box::new(PipQuote {
            text: passage.to_string(),
            session: None,
        }));
    } else if s.app.quote_style == QuoteStyle::Separate {
        s.app
            .push_quoted_entry(room_id, (entry_id, passage.to_string()));
    } else {
        s.append_inline_quote(passage);
    }
}

/// How many lines quote `excerpt` holds, for the strip's fold label.
fn quote_line_count(excerpt: &str) -> usize {
    excerpt.trim().lines().count().max(1)
}

/// The key `base` of strip `index`: the first strip keeps the key it had with one quote.
fn strip_key(base: &str, index: usize) -> String {
    if index == 0 {
        base.to_string()
    } else {
        format!("{base}-{index}")
    }
}

/// Quotes added in Separate stay in strips, even after switching styles.
pub(crate) fn render_quote_strips(
    s: &DesktopState,
    room_id: ConversationId,
    sending: bool,
    k: &Kit,
    t: &PocketTokens,
) -> Option<El> {
    let quotes = s.app.quoted_entries_of(room_id);
    if quotes.is_empty() {
        return None;
    }
    let mut strips = col()
        .key("composer-quote-strips")
        .w_full()
        .min_w(0.0)
        .gap(4.0);
    for (index, (entry_id, excerpt)) in quotes.iter().enumerate() {
        strips = strips.child(render_quote_strip(
            room_id, index, *entry_id, excerpt, sending, k, t,
        ));
    }
    if quotes.len() > 1 {
        let content = row()
            .key("composer-quote-clear")
            .px(6.0)
            .py(2.0)
            .radius(t.r_row)
            .child(text("Clear quotes").font(k.ty.text_xsmall).color(t.link));
        strips = strips.child(sheet_button(content, "Clear quotes", sending, k, move |s| {
            s.app.set_quoted_entry(room_id, None);
        }));
    }
    Some(strips)
}

fn render_quote_strip(
    room_id: ConversationId,
    index: usize,
    entry_id: u64,
    excerpt: &str,
    sending: bool,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let key = strip_key("composer-quote-strip", index);
    let label_key = strip_key("composer-quote-label", index);
    let preview_key = strip_key("composer-quote-preview", index);
    let dismiss_key = strip_key("composer-quote-dismiss", index);
    let on_dismiss = move |s: &mut DesktopState| {
        s.app.remove_quoted_entry(room_id, index);
    };
    quote_strip_row(
        key,
        label_key,
        preview_key,
        dismiss_key,
        entry_id,
        excerpt,
        sending,
        k,
        t,
        on_dismiss,
    )
}

/// The quote strip over PiP's box (X-289, `web/pip.js` `pip-quote-strip`), with the look and the
/// × of the session's strips. `None` without a quote.
pub(crate) fn render_pip_quote_strip(s: &DesktopState, k: &Kit, t: &PocketTokens) -> Option<El> {
    let quote = s.pip_quote.as_deref()?;
    let strip = quote_strip_row(
        "pip-quote-strip".to_string(),
        "pip-quote-label".to_string(),
        "pip-quote-preview".to_string(),
        "pip-quote-dismiss".to_string(),
        NO_ENTRY,
        &quote.text,
        false,
        k,
        t,
        |s: &mut DesktopState| {
            s.pip_quote = None;
        },
    );
    Some(el().key("pip-quote-slot").w_full().px(10.0).pt(8.0).child(strip))
}

fn quote_label(entry_id: u64, excerpt: &str) -> String {
    let lines = quote_line_count(excerpt);
    let quoting = if entry_id == NO_ENTRY {
        "Quoting".to_string()
    } else {
        format!("Quoting #{entry_id}")
    };
    if lines > 1 {
        format!("{quoting} · {lines} lines")
    } else {
        quoting
    }
}

pub(crate) fn decorate_inline_quotes(input: El, s: &DesktopState, t: &PocketTokens) -> El {
    let mut highlights = Vec::new();
    let mut fills = Vec::new();
    for r in inline_quotes(&s.composer_edit) {
        let (bg, ink) = if s.composer_input.marked_quote == Some(r.start) {
            (t.err_soft, t.err)
        } else {
            match s.app.quote_style {
                QuoteStyle::Ghost => (Color::TRANSPARENT, t.muted.alpha(0.72)),
                QuoteStyle::Tint => {
                    fills.push(LineFill::new(r.start, r.end).bg(t.link.alpha(0.12)));
                    (Color::TRANSPARENT, t.muted)
                }
                QuoteStyle::Fade | QuoteStyle::Separate => (t.link.alpha(0.08), t.muted),
            }
        };
        highlights.push(TextHighlight::new(r, bg).color(ink));
    }
    input.line_fills(fills).text_highlights(highlights)
}

pub(crate) fn inline_quote_controls(
    s: &DesktopState,
    sending: bool,
    k: &Kit,
    t: &PocketTokens,
) -> Option<El> {
    let n = inline_quotes(&s.composer_edit).count();
    if n == 0 {
        return None;
    }
    let marked = s.composer_input.marked_quote;
    let (label, action, color) = if marked.is_some() {
        (
            "Backspace again to remove".to_owned(),
            "Remove quote",
            t.err,
        )
    } else if n == 1 {
        ("1 quote".to_owned(), "Remove quote", t.muted)
    } else {
        (format!("{n} quotes"), "Clear quotes", t.muted)
    };
    let button = row()
        .key("inline-quote-remove")
        .px(6.0)
        .min_h(24.0)
        .items_center()
        .radius(t.r_row)
        .child(text(action).font(k.ty.text_xsmall).color(t.link));
    let mut controls = row()
        .key("inline-quote-count")
        .w_full()
        .items_center()
        .child(
            text(label)
                .font(k.ty.text_xsmall)
                .color(color)
                .min_w(0.0)
                .grow(1.0)
                .truncate(),
        );
    if n > 1
        && marked.is_none()
        && let Some(at) = inline_quotes(&s.composer_edit)
            .find(|r| (r.start..=r.end + 1).contains(&s.composer_edit.focus))
            .map(|r| r.start)
    {
        controls = controls.child(dismiss_icon_button(
            "inline-quote-dismiss".into(),
            "Remove this quote",
            sending,
            k,
            t,
            move |s| s.remove_inline_quotes(Some(at)),
        ));
    }
    Some(
        controls.child(sheet_button(button, action, sending, k, move |s| {
            s.remove_inline_quotes(marked);
        })),
    )
}

/// One Separate quote strip: what it quotes, a one-line preview, and its × keyed `dismiss_key`.
#[allow(clippy::too_many_arguments)]
fn quote_strip_row(
    key: String,
    label_key: String,
    preview_key: String,
    dismiss_key: String,
    entry_id: u64,
    excerpt: &str,
    disabled: bool,
    k: &Kit,
    t: &PocketTokens,
    on_dismiss: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let preview = single_line_preview(excerpt, "(quoted passage)");
    let label = quote_label(entry_id, excerpt);
    row()
        .key(key)
        .w_full()
        .min_w(0.0)
        .items_center()
        .gap(8.0)
        .px(10.0)
        .py(5.0)
        .radius(t.r_row)
        .fill(t.card)
        .border_sides([1.0, 1.0, 1.0, 3.0], t.link.alpha(0.75))
        .child(
            text(label)
                .key(label_key)
                .font(k.ty.small_medium)
                .color(t.link),
        )
        .child(
            text(preview)
                .key(preview_key)
                .font(k.ty.text_xsmall)
                .color(t.muted)
                .truncate()
                .grow(1.0)
                .min_w(0.0),
        )
        .child(dismiss_icon_button(
            dismiss_key,
            "Remove the quote",
            disabled,
            k,
            t,
            on_dismiss,
        ))
}

#[cfg(test)]
mod tests {
    use pp_protocol::types::ConversationId;
    use pp_state::{AppAction, ConnectionStatus};
    use rune::{Cx, El, Env, Runtime, col};

    use crate::app_state::DesktopState;
    use crate::theme_kit::build_kit_cached_for_state;
    use crate::ui::composer::render_composer;
    use crate::worker::{BackendCommand, BackendEvent};

    fn composer_view(s: &DesktopState, _: &mut Cx<DesktopState>) -> El {
        let k = build_kit_cached_for_state(s);
        let room = s.app.active_room().expect("active room");
        col()
            .key("test-quote-root")
            .w_full()
            .child(render_composer(s, room, &k))
    }

    fn connected_two_rooms() -> (
        DesktopState,
        tokio::sync::mpsc::UnboundedReceiver<BackendCommand>,
    ) {
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.app.connection = ConnectionStatus::Connected {
            url: "http://127.0.0.1:1".into(),
        };
        st.app.connection_id = Some("conn-sb02".into());
        (st, rx)
    }

    fn drain_sends(
        rx: &mut tokio::sync::mpsc::UnboundedReceiver<BackendCommand>,
    ) -> Vec<(ConversationId, String, Option<String>)> {
        let mut out = Vec::new();
        while let Ok(cmd) = rx.try_recv() {
            match cmd {
                BackendCommand::SubmitWithAttachments {
                    id,
                    text,
                    request_id,
                    ..
                } => out.push((id, text, Some(request_id))),
                BackendCommand::App(AppAction::Submit { id, text, .. }) => {
                    out.push((id, text, None));
                }
                _ => {}
            }
        }
        out
    }

    #[test]
    fn inline_quote_send_preserves_interleaving_excludes_pastes_and_restores_after_failure() {
        let (mut st, mut rx) = connected_two_rooms();
        let room = st.app.active_session.unwrap();
        let other = *st.app.rooms.keys().find(|&&id| id != room).unwrap();
        let (_, label) = st.composer_input.store_paste(room, "expanded".into());
        st.composer_edit.replace_text("Intro 🦀  ");
        super::quote_reply(&mut st, room, 2, format!("Q1 {label}\r\n\r\n@private.rs"));
        st.insert_composer_text(&format!("A1 {label}"));
        super::quote_reply(&mut st, room, 4, "Q2".into());
        st.insert_composer_text("A2");
        let draft = st.composer_edit.text.clone();
        let expected =
            format!("Intro 🦀\n\n> Q1 {label}\n>\n> @private.rs\n\nA1 expanded\n\n> Q2\n\nA2");
        st.composer_inline_files = true;
        st.submit_composer();
        let request_id = std::iter::from_fn(|| rx.try_recv().ok())
            .find_map(|cmd| {
                if let BackendCommand::SubmitWithAttachments {
                    text,
                    request_id,
                    inline_files,
                    ..
                } = cmd
                {
                    assert_eq!(text, expected);
                    assert!(!inline_files);
                    Some(request_id)
                } else {
                    None
                }
            })
            .expect("sent message");
        st.select_session(other);
        st.submit_failed(room, &request_id, "offline");
        assert_eq!(super::inline_quotes(&st.composer_edit).count(), 0);
        st.select_session(room);
        assert_eq!(st.composer_edit.text, draft);
        assert_eq!(super::inline_quotes(&st.composer_edit).count(), 2);
        st.submit_composer();
        assert_eq!(
            drain_sends(&mut rx),
            vec![(room, expected, Some(request_id))]
        );
    }

    #[test]
    fn inline_quote_stays_in_place_when_separate_is_selected_and_blocks_commands() {
        let (mut st, mut rx) = connected_two_rooms();
        let room = st.app.active_session.unwrap();
        st.composer_edit.replace_text("!echo no");
        super::quote_reply(&mut st, room, 1, "question".into());
        st.submit_composer();
        assert!(drain_sends(&mut rx).is_empty());
        assert_eq!(st.composer_edit.text, "!echo no\n> question\n");
        st.composer_edit.set_selection(0, 8);
        st.insert_composer_text("intro");
        st.app.quote_style = pp_state::QuoteStyle::Separate;
        super::quote_reply(&mut st, room, 2, "strip".into());
        st.submit_composer();
        assert_eq!(drain_sends(&mut rx)[0].1, "> strip\n\nintro\n\n> question");
    }

    #[test]
    fn inline_quote_ime_commit_redirects_and_undo_preserves_the_mark() {
        let (mut st, _rx) = connected_two_rooms();
        st.append_inline_quote("question");
        st.composer_edit.set_caret(4);
        st.composer_edit.insert("答");
        st.protect_inline_quotes(Some(rune::InputCause::ImeCommit));
        assert_eq!(st.composer_edit.text, "> question\n答");
        st.composer_edit.undo();
        assert_eq!(st.composer_edit.text, "> question\n");
        assert_eq!(super::inline_quotes(&st.composer_edit).next(), Some(0..10));
        st.composer_edit.undo();
        assert!(st.composer_edit.text.is_empty());
        st.composer_edit.redo();
        assert_eq!(super::inline_quotes(&st.composer_edit).next(), Some(0..10));
    }

    #[test]
    fn inline_quote_backspace_preview_and_undo_keep_the_right_identical_block() {
        use rune::{Key, KeyEvent, Mods};
        let (mut st, _rx) = connected_two_rooms();
        let room = st.app.active_session.unwrap();
        st.composer_edit.focused = true;
        super::quote_reply(&mut st, room, 1, "same".into());
        super::quote_reply(&mut st, room, 2, "same".into());
        let mut rt = Runtime::new(st, composer_view, (800.0, 400.0), Env::new(true, 1.0));
        rt.frame(0.0);
        let press = |rt: &mut Runtime<DesktopState>, key: Key| {
            rt.key(KeyEvent {
                key,
                mods: Mods::NONE,
            });
            rt.frame(1.0);
        };
        press(&mut rt, Key::Backspace);
        assert_eq!(rt.state.composer_input.marked_quote, Some(8));
        assert_eq!(rt.state.composer_edit.text, "> same\n\n> same\n");
        press(&mut rt, Key::Left);
        assert_eq!(rt.state.composer_input.marked_quote, None);
        press(&mut rt, Key::Right);
        press(&mut rt, Key::Backspace);
        press(&mut rt, Key::Backspace);
        assert_eq!(rt.state.composer_edit.text, "> same\n");
        rt.state.composer_edit.undo();
        assert_eq!(
            super::inline_quotes(&rt.state.composer_edit).collect::<Vec<_>>(),
            [0..6, 8..14]
        );
        rt.state.composer_edit.redo();
        assert_eq!(super::inline_quotes(&rt.state.composer_edit).count(), 1);
    }

    #[test]
    fn inline_quote_redirects_paste_blocks_partial_delete_and_allows_whole_replacement() {
        use rune::{ClipboardContent, Key, KeyEvent, Mods};
        let (mut st, _rx) = connected_two_rooms();
        let room = st.app.active_session.unwrap();
        st.composer_edit.replace_text("hi");
        super::quote_reply(&mut st, room, 1, "@x.rs".into());
        st.composer_edit.set_caret(2);
        assert!(st.inline_quote_key(&KeyEvent {
            key: Key::Delete,
            mods: Mods::NONE
        }));
        st.composer_edit.set_selection(4, 7);
        assert!(st.inline_quote_key(&KeyEvent {
            key: Key::Backspace,
            mods: Mods::NONE
        }));
        assert!(st.handle_composer_paste(room, &ClipboardContent::new("answer")));
        assert_eq!(st.composer_edit.text, "hi\n> @x.rs\nanswer");
        st.composer_edit.set_caret(6);
        assert!(st.handle_composer_paste(room, &ClipboardContent::new("a".repeat(2200))));
        assert_eq!(
            st.composer_edit.text,
            "hi\n> @x.rs\n[Pasted text #1 · 2200 characters]answer"
        );
        st.composer_edit.set_selection(3, 10);
        st.insert_composer_text("> now ordinary");
        assert_eq!(super::inline_quotes(&st.composer_edit).count(), 0);
        st.composer_edit.undo();
        assert_eq!(super::inline_quotes(&st.composer_edit).next(), Some(3..10));
    }

    fn has_quote_strip(rt: &Runtime<DesktopState>) -> bool {
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.key.as_deref() == Some("composer-quote-strip"))
    }

    #[test]
    fn sb02_quote_belongs_to_its_session_across_switch_and_send() {
        let (mut st, mut rx) = connected_two_rooms();
        let session_a = st.app.active_session.expect("demo active session");
        let session_b = st
            .app
            .rooms
            .keys()
            .copied()
            .find(|&id| id != session_a)
            .expect("second demo room");

        st.app
            .set_quoted_entry(session_a, Some((179, "quoted from session A".into())));
        let mut rt = Runtime::new(st, composer_view, (800.0, 400.0), Env::new(true, 1.0));
        rt.frame(0.0);
        assert!(has_quote_strip(&rt), "session A must show its quote chip");

        // Switch to session B: A's quote must not appear in B.
        rt.update(|s, _| s.select_session(session_b));
        rt.frame(0.5);
        assert!(
            !has_quote_strip(&rt),
            "switching to session B must not leak session A's quote chip"
        );

        // Sending in session B must not carry session A's quote.
        drain_sends(&mut rx);
        rt.update(|s, _| {
            s.composer_edit.replace_text("hello from B");
            s.submit_composer();
        });
        let sends = drain_sends(&mut rx);
        assert_eq!(sends.len(), 1);
        assert_eq!(sends[0].0, session_b);
        assert_eq!(
            sends[0].1, "hello from B",
            "send in session B must not include session A's quote"
        );

        // Switch back to session A: A's quote is still intact, and dismissing A does not affect B.
        rt.update(|s, _| {
            s.app
                .set_quoted_entry(session_b, Some((200, "quoted from session B".into())));
            s.select_session(session_a);
        });
        rt.frame(1.0);
        assert!(
            has_quote_strip(&rt),
            "switching back to session A must restore session A's quote chip"
        );
        rt.click("composer-quote-dismiss");
        rt.frame(1.5);
        assert!(
            !has_quote_strip(&rt),
            "dismissing quote in session A must clear session A's quote"
        );
        assert_eq!(
            rt.state.app.quoted_entry_of(session_b),
            Some(&(200, "quoted from session B".to_string())),
            "dismissing quote in session A must leave session B's quote intact"
        );
    }

    #[test]
    fn sb02_failed_send_restores_quote_to_its_own_session() {
        let (mut st, mut rx) = connected_two_rooms();
        let session_a = st.app.active_session.expect("demo active session");
        let session_b = st
            .app
            .rooms
            .keys()
            .copied()
            .find(|&id| id != session_a)
            .expect("second demo room");

        st.app
            .set_quoted_entry(session_a, Some((179, "quoted from session A".into())));
        st.composer_edit.replace_text("reply in A");
        st.submit_composer();
        let sends = drain_sends(&mut rx);
        assert_eq!(sends.len(), 1);
        assert_eq!(sends[0].1, "> quoted from session A\n\nreply in A");
        let request_id = sends[0].2.clone().expect("request_id");

        // Switch to session B before session A's send fails.
        st.select_session(session_b);
        st.apply_backend_event(BackendEvent::SubmitFailed {
            conv_id: session_a,
            request_id,
            error: "HTTP 502".into(),
        });

        let mut rt = Runtime::new(st, composer_view, (800.0, 400.0), Env::new(true, 1.0));
        rt.frame(0.0);
        assert!(
            !has_quote_strip(&rt),
            "failed send in session A must not show quote chip in session B"
        );
        assert_eq!(
            rt.state.composer_edit.text, "",
            "failed send in session A must not alter session B's composer text"
        );

        // Switching back to session A shows both the restored quote chip and draft text.
        rt.update(|s, _| s.select_session(session_a));
        rt.frame(0.5);
        assert!(
            has_quote_strip(&rt),
            "failed send in session A must restore session A's quote chip"
        );
        assert_eq!(
            rt.state.composer_edit.text, "reply in A",
            "failed send in session A must restore session A's message text"
        );
    }

    fn full_view(st: DesktopState) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(st, crate::ui::render_root, (1200.0, 900.0), Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }
        rt
    }

    /// The key of a reply block (`{pane}-md-{id}-{idx}` in `{pane}-asst-{id}-body`) on
    /// screen: one whose top shows when there is one.
    fn reply_block_key(rt: &Runtime<DesktopState>) -> String {
        let shown: Vec<(String, [f32; 4])> = rt
            .elements()
            .iter()
            .filter(|e| !e.exiting && e.rect[3] > 0.0)
            .filter_map(|e| Some((e.key.clone()?, e.rect)))
            .collect();
        let blocks: Vec<&(String, [f32; 4])> = shown
            .iter()
            .filter_map(|(k, _)| k.strip_suffix("-body")?.rsplit_once("-asst-"))
            .flat_map(|(pane, id)| {
                let prefix = format!("{pane}-md-{id}-");
                shown.iter().filter(move |(k, _)| k.starts_with(&prefix))
            })
            .collect();
        blocks
            .iter()
            .find(|(_, r)| r[1] > 60.0)
            .or(blocks.first())
            .map(|(k, _)| k.clone())
            .expect("a reply block on screen")
    }

    fn pill(rt: &Runtime<DesktopState>) -> Option<[f32; 4]> {
        rt.elements()
            .iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some("reply-quote-pill"))
            .map(|e| e.rect)
    }

    #[test]
    fn b324e_p117_selection_shows_reply_pill_and_press_quotes_it() {
        let (st, _rx) = connected_two_rooms();
        let room = st.app.active_session.expect("demo active session");
        let mut rt = full_view(st);
        assert!(pill(&rt).is_none(), "no pill without a selection");

        let block = reply_block_key(&rt);
        let card_before = crate::text_flow::check::rect_of(&rt, "composer-card");
        select_in(&mut rt, &block, 2.5);
        let block_rect = crate::text_flow::check::rect_of(&rt, &block);
        let crate::app_state::ReplySelection {
            conv_id: conv,
            entry_id: entry,
            anchor,
            bounds,
            text: passage,
        } = rt
            .state
            .reply_selection
            .as_deref()
            .cloned()
            .expect("the selection inside a reply is noted");
        assert_eq!(conv, room);
        assert!(
            anchor.ends_with(&format!("-asst-{entry}-body")),
            "the pill joins the reply body that holds the selection: {anchor}"
        );
        let view = crate::text_flow::check::rect_of(&rt, &bounds);
        assert!(!passage.is_empty());
        let at = pill(&rt).expect("a selection inside a reply shows the Reply pill");
        assert_eq!(
            crate::text_flow::check::rect_of(&rt, "composer-card"),
            card_before,
            "the floating pill does not move the message box"
        );
        assert!(at[2] > 0.0 && at[3] > 0.0, "the pill has a size: {at:?}");
        assert!(
            at[1] >= view[1] && at[1] + at[3] <= view[1] + view[3],
            "the pill sits inside the transcript: pill {at:?}, block {block_rect:?}, view {view:?}"
        );

        press(&mut rt, "reply-quote-pill", 12.0);
        assert_eq!(rt.state.app.quote_style, pp_state::QuoteStyle::Fade);
        assert!(rt.state.composer_edit.text.starts_with("> "));
        assert_eq!(super::inline_quotes(&rt.state.composer_edit).count(), 1);
        assert!(!has_quote_strip(&rt));
        assert!(rt.state.composer_edit.focused, "a press on Reply focuses the message box");
        assert!(pill(&rt).is_none(), "the pill goes once the passage is quoted");
        assert!(rt.state.reply_selection.is_none());
    }

    #[test]
    fn b324e_p117_pill_goes_when_the_selection_clears() {
        let (st, _rx) = connected_two_rooms();
        let mut rt = full_view(st);
        let block = reply_block_key(&rt);
        select_in(&mut rt, &block, 2.5);
        assert!(pill(&rt).is_some(), "a selection shows the pill");
        rt.update(|_, tx| tx.clear_text_selection());
        settle(&mut rt, 12.0);
        assert!(pill(&rt).is_none(), "the pill goes when the selection clears");
        assert!(rt.state.reply_selection.is_none());
        assert!(rt.state.app.active_quoted_entry().is_none(), "nothing is quoted");
    }

    /// `web/quote-text.js` `QUOTE_MAX`.
    const QUOTE_MAX: usize = 1500;

    #[test]
    fn b324e_p138_long_quote_is_kept_whole() {
        let (mut st, mut rx) = connected_two_rooms();
        let room = st.app.active_session.expect("demo active session");
        let passage = (1..=12)
            .map(|n| if n == 6 { String::new() } else { format!("line {n} of the passage") })
            .collect::<Vec<_>>()
            .join("\n");
        st.app.set_quoted_entry(room, Some((7, passage.clone())));
        st.composer_edit.replace_text("my answer");
        st.submit_composer();
        let sends = drain_sends(&mut rx);
        assert_eq!(sends.len(), 1);
        let expected = passage
            .split('\n')
            .map(|l| if l.is_empty() { ">".to_string() } else { format!("> {l}") })
            .collect::<Vec<_>>()
            .join("\n");
        assert_eq!(sends[0].1, format!("{expected}\n\nmy answer"), "every line of the quote goes");

        let (mut st, mut rx) = connected_two_rooms();
        let long = "x".repeat(QUOTE_MAX + 40);
        st.app.set_quoted_entry(room, Some((8, long)));
        st.composer_edit.replace_text("next");
        st.submit_composer();
        let sends = drain_sends(&mut rx);
        assert_eq!(sends.len(), 1);
        let quoted = sends[0].1.split("\n\n").next().unwrap_or_default();
        assert_eq!(
            quoted.chars().count(),
            2 + QUOTE_MAX + 1,
            "a passage over the web's limit is cut there, with an ellipsis"
        );
        assert!(quoted.ends_with('\u{2026}'));
    }

    #[test]
    fn b324e_p138_long_quote_strip_folds_and_counts_lines() {
        let (mut st, _rx) = connected_two_rooms();
        let room = st.app.active_session.expect("demo active session");
        let passage = (1..=9).map(|n| format!("row {n}")).collect::<Vec<_>>().join("\n");
        st.app.set_quoted_entry(room, Some((5, passage)));
        let mut rt = Runtime::new(st, composer_view, (800.0, 400.0), Env::new(true, 1.0));
        rt.frame(0.0);
        assert!(
            rt.elements()
                .iter()
                .any(|e| e.text.as_deref() == Some("Quoting #5 \u{b7} 9 lines")),
            "the strip says how long the folded quote is"
        );
    }

    #[test]
    fn b324e_p138_quote_that_starts_with_slash_is_refused() {
        for command in ["/compact", "!ls -la"] {
            let (mut st, mut rx) = connected_two_rooms();
            let room = st.app.active_session.expect("demo active session");
            st.app.set_quoted_entry(room, Some((3, "a passage".into())));
            st.composer_edit.replace_text(command);
            st.submit_composer();
            if let Ok(cmd) = rx.try_recv() {
                panic!("a command with a quote must not go: {command} sent {cmd:?}");
            }
            assert_eq!(st.composer_edit.text, command, "the command stays in the box");
            assert_eq!(
                st.app.quoted_entry_of(room),
                Some(&(3, "a passage".to_string())),
                "the quote stays"
            );
            assert!(
                st.app
                    .notices
                    .iter()
                    .any(|n| n.message == "A quote cannot go with a command. Remove the quotes to run it."),
                "a notice says why: {command}"
            );
        }
    }

    // T-83: the pill next to the selected line (X-185), Reply on steps, shell cards and the
    // person's messages, and Ask PiP (X-186), several quotes (X-187).

    thread_local! {
        /// The selection's line boxes, as the last run of the view read them.
        static LINES: std::cell::RefCell<Vec<[f32; 4]>> =
            const { std::cell::RefCell::new(Vec::new()) };
    }

    fn root_reading_lines(s: &DesktopState, cx: &mut Cx<DesktopState>) -> El {
        let lines = cx.selection_rects();
        LINES.with_borrow_mut(|l| *l = lines);
        crate::ui::render_root(s, cx)
    }

    fn settle(rt: &mut Runtime<DesktopState>, from: f64) {
        for step in 0..4 {
            rt.frame(from + step as f64 * 0.5);
        }
    }

    fn shown_key_ending(rt: &Runtime<DesktopState>, suffix: &str) -> String {
        rt.elements()
            .iter()
            .filter(|e| !e.exiting)
            .filter_map(|e| e.key.clone())
            .find(|k| k.ends_with(suffix))
            .unwrap_or_else(|| panic!("an element keyed `…{suffix}`"))
    }

    /// Scrolls the transcript with the wheel, as a person does (which lets go of the bottom),
    /// until the top of the element keyed `key` shows in its upper half.
    fn reveal(rt: &mut Runtime<DesktopState>, key: &str, from: f64) {
        let view = crate::text_flow::check::rect_of(rt, "primary-scroll");
        let (x, y) = (view[0] + view[2] / 2.0, view[1] + view[3] / 2.0);
        let mut at = from;
        for _ in 0..200 {
            let top = crate::text_flow::check::rect_of(rt, key)[1];
            if top >= view[1] + 8.0 && top <= view[1] + view[3] / 2.0 {
                return;
            }
            let dy = if top < view[1] + 8.0 { 40.0 } else { -40.0 };
            rt.wheel(x, y, dy);
            at += 1.0 / 60.0;
            rt.frame(at);
        }
        panic!("`{key}` does not come into view");
    }

    /// Presses the element keyed `key` with the pointer at frame time `at` (`Runtime::click`
    /// renders a frame at time zero first, which puts the transcript back at its bottom).
    fn press(rt: &mut Runtime<DesktopState>, key: &str, at: f64) {
        let r = crate::text_flow::check::rect_of(rt, key);
        let (x, y) = (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0);
        rt.pointer_move(x, y);
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        settle(rt, at);
    }

    /// Selects every text of the element keyed `key` after it scrolls into view.
    fn select_in(rt: &mut Runtime<DesktopState>, key: &str, from: f64) {
        reveal(rt, key, from);
        settle(rt, from + 4.0);
        let target = key.to_string();
        rt.update(move |_, tx| tx.select_all_text(target));
        settle(rt, from + 6.0);
    }

    /// The path of a reply paragraph with room under it in the transcript, well under the top
    /// of its Markdown block.
    fn reply_paragraph(rt: &mut Runtime<DesktopState>) -> String {
        let block = reply_block_key(rt);
        reveal(rt, &block, 1.0);
        settle(rt, 5.0);
        let rt = &*rt;
        let view = crate::text_flow::check::rect_of(rt, "primary-scroll");
        let infos = rt.elements();
        infos
            .iter()
            .filter(|e| !e.exiting && e.text.as_deref().is_some_and(|t| t.len() > 20))
            .filter(|e| e.path.split('/').any(|seg| seg.contains("-asst-") && seg.ends_with("-body")))
            .find(|e| {
                let Some(block) = e.path.split('/').find(|seg| seg.contains("-md-")) else {
                    return false;
                };
                let Some(top) = infos
                    .iter()
                    .find(|b| !b.exiting && b.key.as_deref() == Some(block))
                    .map(|b| b.rect[1])
                else {
                    return false;
                };
                e.rect[1] > top + 40.0
                    && e.rect[1] > view[1]
                    && e.rect[1] + e.rect[3] + 60.0 < view[1] + view[3]
            })
            .map(|e| e.path.clone())
            .expect("a reply paragraph under the top of its block, with room under it")
    }

    #[test]
    fn t83_x185_pill_is_next_to_selected_line() {
        let (st, _rx) = connected_two_rooms();
        let mut rt = Runtime::new(st, root_reading_lines, (1200.0, 900.0), Env::new(true, 1.0));
        settle(&mut rt, 0.0);
        let para = reply_paragraph(&mut rt);
        rt.update(move |_, tx| tx.select_text(para, 0..usize::MAX));
        settle(&mut rt, 8.0);
        let lines = LINES.with_borrow(Clone::clone);
        let last = *lines.last().expect("the selection has line boxes");
        assert!(pill(&rt).is_some(), "a selection inside a reply shows the pill");
        // The box around the pill's buttons.
        let at = rt
            .elements()
            .iter()
            .filter(|e| !e.exiting && e.key.as_deref().is_some_and(|k| k.starts_with("reply-")))
            .map(|e| e.rect)
            .reduce(|a, b| {
                let (x, y) = (a[0].min(b[0]), a[1].min(b[1]));
                let r = (a[0] + a[2]).max(b[0] + b[2]);
                let bottom = (a[1] + a[3]).max(b[1] + b[3]);
                [x, y, r - x, bottom - y]
            })
            .expect("the pill");
        let gap = at[1] - (last[1] + last[3]);
        assert!(
            (0.0..=12.0).contains(&gap),
            "the pill sits under the last selected line: pill {at:?}, line {last:?}"
        );
        assert!(
            (at[0] + at[2] - (last[0] + last[2])).abs() <= 1.0,
            "the pill ends where the last selected line ends: pill {at:?}, line {last:?}"
        );
    }

    #[inline(never)]
    fn tool_step_scene() -> (
        Runtime<DesktopState>,
        ConversationId,
        tokio::sync::mpsc::UnboundedReceiver<BackendCommand>,
    ) {
        let (mut st, rx) = connected_two_rooms();
        let room = st.app.active_session.expect("demo active session");
        st.app.quote_style = pp_state::QuoteStyle::Separate;
        st.app.fold_activity = false;
        st.app.expanded_tools.insert(format!("{room}:call_read_1"));
        (full_view(st), room, rx)
    }

    #[test]
    fn t83_x186_reply_on_step_body() {
        let (mut rt, room, _rx) = tool_step_scene();
        let body = shown_key_ending(&rt, "-call_read_1-body");
        select_in(&mut rt, &body, 2.5);
        let pick = rt
            .state
            .reply_selection
            .as_deref()
            .cloned()
            .expect("a selection inside a tool step is noted");
        assert_eq!((pick.conv_id, pick.entry_id), (room, 2), "the step's entry");
        assert!(pill(&rt).is_some(), "a selection inside a step body shows the pill");
        press(&mut rt, "reply-quote-pill", 12.0);
        assert_eq!(
            rt.state.app.quoted_entry_of(room),
            Some(&(2, pick.text.clone())),
            "Reply quotes the step's passage"
        );
    }

    #[inline(never)]
    fn own_message_scene() -> (
        Runtime<DesktopState>,
        ConversationId,
        tokio::sync::mpsc::UnboundedReceiver<BackendCommand>,
    ) {
        let (st, rx) = connected_two_rooms();
        let room = st.app.active_session.expect("demo active session");
        (full_view(st), room, rx)
    }

    #[test]
    fn t83_x186_reply_on_own_message() {
        let (mut rt, room, _rx) = own_message_scene();
        let body = shown_key_ending(&rt, "-user-1-body");
        select_in(&mut rt, &body, 2.5);
        let pick = rt
            .state
            .reply_selection
            .as_deref()
            .cloned()
            .expect("a selection inside the person's message is noted");
        assert_eq!((pick.conv_id, pick.entry_id), (room, 1));
        assert!(pick.text.contains("SSE delta applier"), "{}", pick.text);
        assert!(pill(&rt).is_some(), "a selection inside a message shows the pill");
    }

    #[inline(never)]
    fn pip_scene() -> (
        Runtime<DesktopState>,
        tokio::sync::mpsc::UnboundedReceiver<BackendCommand>,
    ) {
        let (mut st, rx) = connected_two_rooms();
        st.app.server_meta.pip = true;
        (full_view(st), rx)
    }

    #[test]
    fn t83_x186_ask_pip_puts_the_passage_in_pips_box() {
        let (mut rt, _rx) = pip_scene();
        let block = reply_block_key(&rt);
        select_in(&mut rt, &block, 2.5);
        let passage = rt
            .state
            .reply_selection
            .as_deref()
            .map(|p| p.text.clone())
            .expect("the selection is noted");
        assert!(pill(&rt).is_some());
        press(&mut rt, "reply-ask-pip", 12.0);
        assert_eq!(
            rt.state.pip_quote.as_deref().map(|q| q.text.as_str()),
            Some(passage.trim()),
            "PiP's quote strip holds the passage (X-289)"
        );
        assert!(
            rt.state.is_pip_shown() && rt.state.pip_float.open,
            "PiP opens"
        );
        assert!(rt.state.pip_edit.focused, "PiP's box takes the focus");
        assert!(rt.state.app.active_quoted_entry().is_none(), "nothing goes to the session's box");
        assert!(pill(&rt).is_none());
    }

    fn strip_count(rt: &Runtime<DesktopState>) -> usize {
        rt.elements()
            .iter()
            .filter(|e| !e.exiting)
            .filter_map(|e| e.key.as_deref())
            .filter(|k| *k == "composer-quote-strip" || k.starts_with("composer-quote-strip-"))
            .count()
    }

    #[test]
    fn t83_x187_two_quotes_kept() {
        let (mut st, mut rx) = connected_two_rooms();
        let room = st.app.active_session.expect("demo active session");
        st.app.quote_style = pp_state::QuoteStyle::Separate;
        super::quote_reply(&mut st, room, 2, "first passage".into());
        super::quote_reply(&mut st, room, 5, "second passage".into());
        let mut rt = Runtime::new(st, composer_view, (800.0, 400.0), Env::new(true, 1.0));
        rt.frame(0.0);
        assert_eq!(strip_count(&rt), 2, "a second Reply adds a strip, the first stays");

        rt.click("composer-quote-dismiss");
        rt.frame(0.5);
        assert_eq!(strip_count(&rt), 1, "each strip has its own \u{d7}");
        assert_eq!(
            rt.state.app.quoted_entry_of(room),
            Some(&(5, "second passage".to_string())),
            "the other quote stays"
        );

        drain_sends(&mut rx);
        rt.update(|s, _| {
            super::quote_reply(s, room, 7, "third passage".into());
            s.composer_edit.replace_text("my answer");
            s.submit_composer();
        });
        let sends = drain_sends(&mut rx);
        assert_eq!(sends.len(), 1);
        assert_eq!(
            sends[0].1, "> second passage\n\n> third passage\n\nmy answer",
            "every quote goes, in order, each a quote of its own"
        );
    }

    // T-83 unit tests of the new helpers (they do not build on the old code).

    #[test]
    fn t83_x186_quote_roots_are_reply_step_shell_and_message() {
        use super::quote_root_entry as root;
        assert_eq!(root("primary-r0-asst-5-body"), Some(5), "a reply");
        assert_eq!(root("primary-r0-asst-thought-5-0-body"), Some(5), "a thought in a reply");
        assert_eq!(root("primary-thought-2-0-body"), Some(2), "a thought step");
        assert_eq!(root("primary-tc-2-1-call_read_1-body"), Some(2), "a tool step");
        assert_eq!(root("primary-tc-2-1-body"), Some(2), "a tool step without a call id");
        assert_eq!(root("primary-sh-9"), Some(9), "a shell card");
        assert_eq!(root("primary-user-1-body"), Some(1), "the person's message");
        assert_eq!(root("primary-live-thought-0-body"), Some(super::NO_ENTRY), "a live thought");
        assert_eq!(root("primary-sh-pend-42"), Some(super::NO_ENTRY), "a pending shell card");
        for other in [
            "primary-md-5-0",
            "primary-sh-9-body",
            "primary-sh-9-output",
            "primary-sh-pend-abc",
            "primary-sh-pend-42-cmd",
            "primary-sh-pending",
            "primary-scroll",
            "primary-tc-2-1-call_read_1-cmd",
        ] {
            assert_eq!(root(other), None, "{other} is not a quote root");
        }
    }

    #[test]
    fn t83_x185_pill_goes_under_the_last_line_or_over_the_first() {
        use rune::{Align, Side};
        let view = Some([0.0, 100.0, 800.0, 400.0]);
        let lines = [[10.0, 200.0, 300.0, 20.0], [10.0, 220.0, 120.0, 20.0]];
        assert_eq!(
            super::pill_anchor(&lines, view),
            Some((lines[1], Side::Bottom, Align::End)),
            "under the last line, at its end"
        );
        let low = [[10.0, 440.0, 300.0, 20.0], [10.0, 460.0, 120.0, 20.0]];
        assert_eq!(
            super::pill_anchor(&low, view),
            Some((low[0], Side::Top, Align::Start)),
            "over the first line when there is no room under the last one"
        );
        let gone = [[10.0, 40.0, 300.0, 20.0]];
        assert_eq!(super::pill_anchor(&gone, view), None, "no pill for a selection out of view");
        assert_eq!(super::pill_anchor(&[], view), None);
    }

    // T-131: Ask PiP keeps the passage in a strip over PiP's box and sends its session (X-289);
    // Reply on a live thought and on a pending shell card (X-290).

    const T131_PIP: ConversationId = 77;

    #[inline(never)]
    fn t131_pip_scene() -> (
        Runtime<DesktopState>,
        ConversationId,
        tokio::sync::mpsc::UnboundedReceiver<BackendCommand>,
    ) {
        let (mut st, rx) = connected_two_rooms();
        let room = st.app.active_session.expect("demo active session");
        st.app.server_meta.pip = true;
        st.app.pip_status = Some(pp_protocol::types::PipStatus {
            id: T131_PIP,
            busy: false,
            ended_at: None,
        });
        (full_view(st), room, rx)
    }

    #[test]
    fn t131_x289_ask_pip_shows_quote_strip_and_sends_about() {
        let (mut rt, room, mut rx) = t131_pip_scene();
        let block = reply_block_key(&rt);
        select_in(&mut rt, &block, 2.5);
        let passage = rt
            .state
            .reply_selection
            .as_deref()
            .map(|p| p.text.clone())
            .expect("the selection is noted");
        press(&mut rt, "reply-ask-pip", 12.0);
        assert!(
            !rt.state.pip_edit.text.contains('>'),
            "the passage stays out of PiP's box: {:?}",
            rt.state.pip_edit.text
        );
        let strip = rt
            .elements()
            .iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some("pip-quote-strip"))
            .map(|e| e.rect)
            .expect("a quote strip shows over PiP's box");
        let input = crate::text_flow::check::rect_of(&rt, "pip-composer");
        assert!(strip[1] + strip[3] <= input[1] + 0.5, "the strip is over the box: {strip:?} {input:?}");
        assert!(
            rt.elements().iter().any(|e| !e.exiting
                && e.key.as_deref() == Some("pip-quote-dismiss")
                && e.role == "button"),
            "the strip has its \u{d7}"
        );
        crate::text_flow::check::assert_no_horizontal_overflow(
            &rt,
            "pip-quote-slot",
            "PiP's quote strip with a long passage",
        );

        drain_sends(&mut rx);
        rt.update(|s, _| s.pip_edit.replace_text("why is this so?"));
        press(&mut rt, "pip-ask-btn", 16.0);
        let quoted = passage
            .trim()
            .split('\n')
            .map(|l| if l.is_empty() { ">".to_string() } else { format!("> {l}") })
            .collect::<Vec<_>>()
            .join("\n");
        let sent: Vec<String> = std::iter::from_fn(|| rx.try_recv().ok())
            .map(|cmd| format!("{cmd:?}"))
            .filter(|cmd| cmd.contains(&format!("id: {T131_PIP},")))
            .collect();
        assert_eq!(sent.len(), 1, "one message goes to PiP: {sent:?}");
        let want_text = format!("{quoted}\n\nwhy is this so?");
        assert!(
            sent[0].contains(&format!("text: {want_text:?}")),
            "the quote goes first: {}",
            sent[0]
        );
        assert!(
            sent[0].contains(&format!("about: Some({room})")),
            "the source session goes with it: {}",
            sent[0]
        );
        assert!(
            !rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("pip-quote-strip")),
            "the strip goes with the message"
        );
    }

    #[test]
    fn t131_x289_pip_quote_strip_dismiss_drops_it() {
        let (mut rt, _room, _rx) = t131_pip_scene();
        let block = reply_block_key(&rt);
        select_in(&mut rt, &block, 2.5);
        press(&mut rt, "reply-ask-pip", 12.0);
        press(&mut rt, "pip-quote-dismiss", 16.0);
        assert!(rt.state.pip_quote.is_none(), "the \u{d7} drops PiP's quote");
    }

    #[inline(never)]
    fn t131_live_thought_scene() -> (
        Runtime<DesktopState>,
        ConversationId,
        tokio::sync::mpsc::UnboundedReceiver<BackendCommand>,
    ) {
        let (mut st, rx) = connected_two_rooms();
        let room = st.app.active_session.expect("demo active session");
        st.app.quote_style = pp_state::QuoteStyle::Separate;
        st.app.thinking_mode = pp_state::ThinkingMode::Open;
        let r = st.app.rooms.get_mut(&room).expect("active room");
        r.live.busy = true;
        r.live_blocks = vec![pp_protocol::types::ClientBlock::Thinking {
            text: "Weighing the LIVE_THOUGHT_WORDS before the answer".into(),
            redacted: None,
            partial: Some(true),
        }];
        (full_view(st), room, rx)
    }

    #[test]
    fn t131_x290_reply_on_live_thought() {
        let (mut rt, room, _rx) = t131_live_thought_scene();
        let body = shown_key_ending(&rt, "-live-thought-0-body");
        select_in(&mut rt, &body, 2.5);
        let pick = rt
            .state
            .reply_selection
            .as_deref()
            .cloned()
            .expect("a selection inside a live thought is noted");
        assert_eq!((pick.conv_id, pick.entry_id), (room, 0), "no entry yet");
        assert!(pick.text.contains("LIVE_THOUGHT_WORDS"), "{}", pick.text);
        assert!(pill(&rt).is_some(), "a selection inside a live thought shows the pill");
        press(&mut rt, "reply-quote-pill", 12.0);
        assert_eq!(
            rt.state.app.quoted_entry_of(room),
            Some(&(0, pick.text.clone())),
            "Reply quotes the live thought's passage"
        );
        assert!(
            rt.elements().iter().any(|e| !e.exiting && e.text.as_deref() == Some("Quoting")),
            "the strip shows no entry number for a passage with no entry"
        );
    }

    #[inline(never)]
    fn t131_pending_shell_scene() -> (
        Runtime<DesktopState>,
        ConversationId,
        tokio::sync::mpsc::UnboundedReceiver<BackendCommand>,
    ) {
        let (mut st, rx) = connected_two_rooms();
        let room = st.app.active_session.expect("demo active session");
        let r = st.app.rooms.get_mut(&room).expect("active room");
        r.live.busy = true;
        r.live.tools.push(pp_protocol::types::ClientToolSlot {
            call_id: "sh-88".into(),
            task_id: Some(88),
            name: "pocket.shell".into(),
            status: "running".into(),
            output: None,
            details: Some(serde_json::json!({ "command": "cargo build --release" })),
        });
        (full_view(st), room, rx)
    }

    #[test]
    fn t131_x290_reply_on_pending_shell_card() {
        let (mut rt, room, _rx) = t131_pending_shell_scene();
        rt.state.app.quote_style = pp_state::QuoteStyle::Separate;
        let card = shown_key_ending(&rt, "-sh-pend-88");
        select_in(&mut rt, &card, 2.5);
        let pick = rt
            .state
            .reply_selection
            .as_deref()
            .cloned()
            .expect("a selection inside a pending shell card is noted");
        assert_eq!((pick.conv_id, pick.entry_id), (room, 0), "no entry yet");
        assert!(pick.text.contains("cargo build --release"), "{}", pick.text);
        assert!(pill(&rt).is_some(), "a selection inside a pending shell card shows the pill");
        press(&mut rt, "reply-quote-pill", 12.0);
        assert_eq!(
            rt.state.app.quoted_entry_of(room),
            Some(&(0, pick.text.clone())),
            "Reply quotes the pending card's passage"
        );
    }

    // T-132 (X-291): quoteReply / askPipQuote switches and Fade / Tint / Ghost / Separate styles.

    fn has_key(rt: &Runtime<DesktopState>, key: &str) -> bool {
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.key.as_deref() == Some(key))
    }

    #[inline(never)]
    fn scenario_reply_off_no_pip() {
        let (mut st, _rx) = connected_two_rooms();
        st.app.quote_reply = false;
        st.app.server_meta.pip = false;
        let mut rt = full_view(st);
        let block = reply_block_key(&rt);
        select_in(&mut rt, &block, 2.5);
        assert!(
            !has_key(&rt, "reply-quote-pill"),
            "X-291: quote_reply=false must hide the Reply pill"
        );
        assert!(
            !has_key(&rt, "reply-quote-bar"),
            "X-291: quote_reply=false without PiP must hide the whole pill bar"
        );
    }

    #[inline(never)]
    fn scenario_reply_off_pip_on() {
        let (mut st, _rx) = connected_two_rooms();
        st.app.quote_reply = false;
        st.app.ask_pip_quote = true;
        st.app.server_meta.pip = true;
        let mut rt = full_view(st);
        let block = reply_block_key(&rt);
        select_in(&mut rt, &block, 2.5);
        assert!(
            !has_key(&rt, "reply-quote-pill"),
            "X-291: quote_reply=false must hide Reply even when PiP is on"
        );
        assert!(
            has_key(&rt, "reply-ask-pip"),
            "X-291: ask_pip_quote=true must still show Ask PiP when quote_reply=false"
        );
    }

    #[inline(never)]
    fn scenario_reply_on_pip_off() {
        let (mut st, _rx) = connected_two_rooms();
        st.app.quote_reply = true;
        st.app.ask_pip_quote = false;
        st.app.server_meta.pip = true;
        let mut rt = full_view(st);
        let block = reply_block_key(&rt);
        select_in(&mut rt, &block, 2.5);
        assert!(
            has_key(&rt, "reply-quote-pill"),
            "X-291: quote_reply=true must show Reply when ask_pip_quote=false"
        );
        assert!(
            !has_key(&rt, "reply-ask-pip"),
            "X-291: ask_pip_quote=false must hide Ask PiP"
        );
    }

    #[inline(never)]
    fn scenario_both_off_with_pip() {
        let (mut st, _rx) = connected_two_rooms();
        st.app.quote_reply = false;
        st.app.ask_pip_quote = false;
        st.app.server_meta.pip = true;
        let mut rt = full_view(st);
        let block = reply_block_key(&rt);
        select_in(&mut rt, &block, 2.5);
        assert!(
            !has_key(&rt, "reply-quote-bar"),
            "X-291: quote_reply=false and ask_pip_quote=false must hide the pill completely"
        );
    }

    #[test]
    fn t132_x291_reply_off_hides_pill() {
        scenario_reply_off_no_pip();
        scenario_reply_off_pip_on();
        scenario_reply_on_pip_off();
        scenario_both_off_with_pip();
    }

    #[inline(never)]
    fn scenario_quote_style(style: pp_state::QuoteStyle) {
        let (mut st, _rx) = connected_two_rooms();
        let room = st.app.active_session.expect("demo active session");
        st.app.quote_style = style;
        super::quote_reply(&mut st, room, 7, "quoted passage for style check".into());
        let mut rt = Runtime::new(st, composer_view, (800.0, 400.0), Env::new(true, 1.0));
        rt.frame(0.0);
        let separate = style == pp_state::QuoteStyle::Separate;
        assert_eq!(has_quote_strip(&rt), separate);
        assert_eq!(has_key(&rt, "inline-quote-count"), !separate);
        crate::text_flow::check::assert_no_horizontal_overflow(
            &rt,
            if separate {
                "composer-quote-strips"
            } else {
                "composer-card"
            },
            &format!("X-291: quote style {style:?} must not overflow"),
        );
        if separate {
            assert!(rt.state.composer_edit.text.is_empty());
            assert!(has_key(&rt, "composer-quote-preview"));
            let k = build_kit_cached_for_state(&rt.state);
            let t = k.ext::<crate::theme_kit::PocketTokens>();
            let elements = rt.elements();
            let strip = elements
                .iter()
                .find(|e| !e.exiting && e.key.as_deref() == Some("composer-quote-strip"))
                .unwrap();
            assert_eq!(strip.fill, t.card);
            assert_eq!(strip.border_color, Some(t.link.alpha(0.75)));
            assert_eq!(strip.radius, t.r_row);
            rt.click("composer-quote-dismiss");
        } else {
            assert_eq!(
                rt.state.composer_edit.text,
                "> quoted passage for style check\n"
            );
            assert_eq!(super::inline_quotes(&rt.state.composer_edit).count(), 1);
            rt.click("inline-quote-remove");
        }
        rt.frame(0.5);
        assert!(!has_quote_strip(&rt));
        assert!(!has_key(&rt, "inline-quote-count"));
        assert!(rt.state.composer_edit.text.is_empty());
    }

    #[test]
    fn t132_x291_each_style_draws() {
        for style in pp_state::QuoteStyle::ALL.iter().copied() {
            scenario_quote_style(style);
        }
    }

    #[inline(never)]
    fn check_x310_tall_selection_runtime() {
        let (mut st, _rx) = connected_two_rooms();
        let room_id = st.app.active_session.expect("demo active session");
        let tall_text = (1..=60)
            .map(|n| format!("Line {n}: long passage for X-310 tall selection pill visibility check."))
            .collect::<Vec<_>>()
            .join("\n\n");
        let entry_id = 999;
        let room = st.app.rooms.get_mut(&room_id).expect("active room");
        room.entries.insert(
            entry_id,
            pp_protocol::types::ClientEntry::Assistant {
                id: entry_id,
                blocks: vec![pp_protocol::types::ClientBlock::Text { text: tall_text }],
                stop_reason: Some("stop".into()),
                error: None,
                at: None,
                model: None,
                provider: None,
                partial: None,
            },
        );
        room.order.push(entry_id);

        let mut rt = full_view(st);
        let block = format!("primary-md-{entry_id}-0");
        let view = crate::text_flow::check::rect_of(&rt, "primary-scroll");
        let (wx, wy) = (view[0] + view[2] / 2.0, view[1] + view[3] / 2.0);
        let mut at_clock = 2.5;
        // Scroll so the tall block's top sits just below `view[1]` (no room above for pill)
        // while its bottom extends far below `view[1] + view[3]` (no room below for pill).
        for _ in 0..250 {
            let r = crate::text_flow::check::rect_of(&rt, &block);
            if r[1] >= view[1] + 4.0 && r[1] <= view[1] + 28.0 {
                break;
            }
            let dy = if r[1] < view[1] + 4.0 { 16.0 } else { -16.0 };
            rt.wheel(wx, wy, dy);
            at_clock += 1.0 / 60.0;
            rt.frame(at_clock);
        }
        settle(&mut rt, at_clock + 1.0);
        let block_rect = crate::text_flow::check::rect_of(&rt, &block);
        assert!(
            block_rect[1] - super::PILL_GAP - super::PILL_HEIGHT < view[1]
                && block_rect[1] + block_rect[3] + super::PILL_GAP + super::PILL_HEIGHT
                    > view[1] + view[3],
            "X-310 precondition: tall block must leave neither room over nor room under: block={block_rect:?}, view={view:?}"
        );

        let target = block.clone();
        rt.update(move |_, tx| tx.select_all_text(target));
        settle(&mut rt, at_clock + 4.0);

        let pill_rect = pill(&rt).expect("X-310: tall selection must still show the Reply pill");
        assert!(
            pill_rect[1] >= view[1] && pill_rect[1] + pill_rect[3] <= view[1] + view[3],
            "X-310: Reply pill must stay inside transcript view for tall selection: pill={pill_rect:?}, block={block_rect:?}, view={view:?}"
        );
    }

    #[test]
    fn a11y20_x310_pill_stays_in_view_for_tall_selection() {
        use rune::Side;

        // Case 1: exact A11Y-4 path (starts just below view top, ends below view bottom).
        let view = [0.0, 66.0, 800.0, 600.0];
        let lines = [
            [20.0, 104.65, 420.0, 20.0],
            [20.0, 620.0, 340.0, 20.0],
            [20.0, 740.0, 220.0, 20.0],
        ];
        let (rect, side, _align) = super::pill_anchor(&lines, Some(view))
            .expect("X-310: tall selection inside view must produce a pill anchor");
        let (pill_top, pill_bottom) = match side {
            Side::Bottom => (
                rect[1] + rect[3] + super::PILL_GAP,
                rect[1] + rect[3] + super::PILL_GAP + super::PILL_HEIGHT,
            ),
            Side::Top => (
                rect[1] - super::PILL_GAP - super::PILL_HEIGHT,
                rect[1] - super::PILL_GAP,
            ),
            other => panic!("unexpected pill side: {other:?}"),
        };
        assert!(
            pill_top >= view[1] && pill_bottom <= view[1] + view[3],
            "X-310: pill [{pill_top:.1}..{pill_bottom:.1}] must stay inside view [{}..{}] (rect={rect:?}, side={side:?})",
            view[1],
            view[1] + view[3]
        );

        // Case 2: spans past both top and bottom of view.
        let view2 = [0.0, 100.0, 800.0, 400.0];
        let spanning = [
            [20.0, 20.0, 420.0, 20.0],
            [20.0, 300.0, 280.0, 20.0],
            [20.0, 820.0, 180.0, 20.0],
        ];
        let (rect2, side2, _) = super::pill_anchor(&spanning, Some(view2))
            .expect("X-310: spanning selection must produce an in-view pill anchor");
        let (top2, bottom2) = match side2 {
            Side::Bottom => (
                rect2[1] + rect2[3] + super::PILL_GAP,
                rect2[1] + rect2[3] + super::PILL_GAP + super::PILL_HEIGHT,
            ),
            Side::Top => (
                rect2[1] - super::PILL_GAP - super::PILL_HEIGHT,
                rect2[1] - super::PILL_GAP,
            ),
            other => panic!("unexpected pill side: {other:?}"),
        };
        assert!(
            top2 >= view2[1] && bottom2 <= view2[1] + view2[3],
            "X-310: spanning pill [{top2:.1}..{bottom2:.1}] must stay inside view [{}..{}]",
            view2[1],
            view2[1] + view2[3]
        );

        // Case 3: full headless runtime check with a real tall assistant reply.
        check_x310_tall_selection_runtime();
    }
}
