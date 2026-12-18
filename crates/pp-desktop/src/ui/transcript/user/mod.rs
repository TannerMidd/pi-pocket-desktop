mod attachments;
mod body;


use pp_protocol::types::{ClientEntry, EntryPresentation};
use pp_state::RoomState;
use rune::{Cursor, El, Span, col, el, rich, row, text};
use rune_kit::Kit;
use serde_json::Value;

use crate::app_state::{DesktopState, Overlay};
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;
use crate::ui::sheets_settings::widgets::sheet_button;
use crate::worker::BackendCommand;

use super::util::format_clock_hm;
use super::TranscriptMetrics;
use super::agent_cards::{parse_agent_cards_authored, render_agent_cards};
pub(crate) use self::attachments::{parse_attached_image_lines, render_entry_images};
use self::attachments::{build_attachment_strip, split_attachments};
use self::body::render_user_look_body;

// ---------------------------------------------------------------------------
// Presented Inputs (web/entry-presentation.js)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PresentationMode {
    Open,
    Folded,
    Hidden,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PresentationDraw {
    Message,
    Text,
    Chip,
    Anchor,
}

fn entry_presentation(room: &RoomState, id: u64) -> Option<&EntryPresentation> {
    let entry = room
        .entries
        .get(&id)
        .or_else(|| room.history_entries.iter().find(|e| e.id() == id))?;
    match entry {
        ClientEntry::User { presentation, .. } => presentation.as_ref(),
        _ => None,
    }
}

fn presentation_mode_for(s: &DesktopState, entry_kind: &str) -> PresentationMode {
    match s.presentation_mode.get(entry_kind).map(String::as_str) {
        Some("open") => PresentationMode::Open,
        Some("hidden") => PresentationMode::Hidden,
        _ => PresentationMode::Folded,
    }
}

fn presentation_draw(mode: PresentationMode, opened: bool) -> PresentationDraw {
    if mode == PresentationMode::Open {
        return PresentationDraw::Message;
    }
    if opened {
        return PresentationDraw::Text;
    }
    if mode == PresentationMode::Hidden {
        PresentationDraw::Anchor
    } else {
        PresentationDraw::Chip
    }
}

fn presentation_line(label: &str, summary: Option<&str>) -> String {
    match summary.filter(|s| !s.is_empty()) {
        Some(summary) => format!("{label} · {summary}"),
        None => label.to_string(),
    }
}

fn presented_expand_key(conv_id: u64, entry_id: u64) -> String {
    format!("presented:{conv_id}:{entry_id}")
}

#[allow(clippy::too_many_arguments)]
fn render_presented_card(
    s: &DesktopState,
    room: &RoomState,
    id: u64,
    body: &str,
    images: u32,
    files: Option<&[Value]>,
    at: Option<u64>,
    pres: &EntryPresentation,
    opened_text: bool,
    pane_key: &str,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let conv_id = room.header.id;
    let is_clipped = pres.clipped.is_some();
    let time_str = at.map(format_clock_hm);
    let line_text = presentation_line(&pres.label, pres.summary.as_deref());
    let label_end = pres.label.len();
    let mut spans = Vec::new();
    if label_end > 0 {
        spans.push(Span::new(0, label_end).weight(600.0).color(t.text));
    }
    if line_text.len() > label_end {
        spans.push(Span::new(label_end, line_text.len()).color(t.muted));
    }

    let chevron = if opened_text {
        &icons::CHEVRON_DOWN
    } else {
        &icons::CHEVRON_RIGHT
    };

    let mut head_content = row()
        .key(format!("{pane_key}-presented-{id}-head"))
        .grow(1.0)
        .fluid()
        .min_h(34.0)
        .px(12.0)
        .py(6.0)
        .gap(8.0)
        .items_center()
        .expanded(opened_text)
        .hover_fill(k.c.hover)
        .help(line_text.clone())
        .child(icons::svg(chevron, 13.0, t.muted).a11y_hidden())
        .child(
            rich(line_text.clone(), spans)
                .key(format!("{pane_key}-presented-{id}-line"))
                .font(k.ty.small)
                .color(t.muted)
                .grow(1.0)
                .fluid()
                .truncate(),
        );
    if let Some(ref ts) = time_str {
        head_content = head_content.child(text(ts.as_str()).font(k.ty.small).color(t.faint));
    }

    let expand_key_press = presented_expand_key(conv_id, id);
    let head_btn = sheet_button(
        head_content,
        line_text,
        false,
        k,
        move |st: &mut DesktopState| {
            let was_open = st.app.expanded_tools.contains(&expand_key_press)
                || st.highlighted_entry_id == Some(id);
            if was_open {
                st.app.expanded_tools.remove(&expand_key_press);
                if st.highlighted_entry_id == Some(id) {
                    st.highlighted_entry_id = None;
                }
            } else {
                st.app.expanded_tools.insert(expand_key_press.clone());
                if is_clipped {
                    st.send_command(BackendCommand::LoadFullEntry {
                        id: conv_id,
                        entry_id: id,
                    });
                }
            }
        },
    );

    let more_label = if pres.label.is_empty() {
        "Show, fold, or hide, copy, and more".to_string()
    } else {
        format!("{}: show, fold, or hide, copy, and more", pres.label)
    };
    let more_btn = sheet_button(
        row()
            .key(format!("{pane_key}-presented-{id}-more"))
            .size(34.0, 34.0)
            .center()
            .hover_fill(k.c.hover)
            .help("Show, fold, or hide inputs like this; copy, and more")
            .child(icons::svg(&icons::MORE, 14.0, t.muted).a11y_hidden()),
        more_label,
        false,
        k,
        move |st: &mut DesktopState| {
            if is_clipped {
                st.send_command(BackendCommand::LoadFullEntry {
                    id: conv_id,
                    entry_id: id,
                });
            }
            st.open_overlay(Overlay::MessageActions { entry_id: id });
        },
    );

    let mut bar = row()
        .key(format!("{pane_key}-presented-{id}-bar"))
        .w_full()
        .min_w(0.0)
        .items_center()
        .child(head_btn)
        .child(more_btn);
    if opened_text {
        bar = bar.border_sides([0.0, 0.0, 1.0, 0.0], t.hair);
    }

    let mut card = col()
        .key(format!("{pane_key}-presented-{id}"))
        .w_full()
        .min_w(0.0)
        .radius(t.r_card)
        .fill(t.card)
        .border(1.0, t.hair)
        .clip_rounded(t.r_card)
        .child(bar);

    if opened_text {
        let (written, _) = split_attachments(body);
        let attachments = build_attachment_strip(images, files, pane_key, id, k, t);
        let entry_images_el = render_entry_images(s, conv_id, id, images, body, pane_key, k, t);

        let mut body_col = col()
            .key(format!("{pane_key}-presented-{id}-body"))
            .w_full()
            .min_w(0.0)
            .px(14.0)
            .py(10.0)
            .gap(6.0);
        if !written.is_empty() {
            body_col = body_col.child(
                text(written)
                    .key(format!("{pane_key}-presented-{id}-text"))
                    .font(k.ty.body)
                    .color(t.text)
                    .flow(),
            );
        }
        if is_clipped {
            body_col = body_col.child(
                text("Loading full text…")
                    .key(format!("{pane_key}-presented-{id}-clipped"))
                    .font(k.ty.small)
                    .color(t.faint)
                    .flow(),
            );
        }
        if let Some(imgs) = entry_images_el {
            body_col = body_col.child(imgs);
        }
        if let Some(strip) = attachments {
            body_col = body_col.child(strip);
        }
        card = card.child(body_col);
    }

    card
}

// ---------------------------------------------------------------------------
// User Entries & Inline Entry Images
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
pub(crate) fn render_user_entry(
    s: &DesktopState,
    room: &RoomState,
    id: u64,
    body: &str,
    images: u32,
    from: Option<&str>,
    files: Option<&[Value]>,
    at: Option<u64>,
    pane_key: &str,
    metrics: TranscriptMetrics,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let conv_id = room.header.id;
    let pres = entry_presentation(room, id);
    if let Some(pres) = pres {
        let mode = presentation_mode_for(s, &pres.entry_kind);
        let expand_key = presented_expand_key(conv_id, id);
        let opened =
            s.app.expanded_tools.contains(&expand_key) || s.highlighted_entry_id == Some(id);
        match presentation_draw(mode, opened) {
            PresentationDraw::Anchor => {
                return el()
                    .key(format!("{pane_key}-presented-{id}-anchor"))
                    .w_full()
                    .h(0.0)
                    .min_h(0.0)
                    .a11y_hidden();
            }
            PresentationDraw::Chip => {
                return render_presented_card(
                    s, room, id, body, images, files, at, pres, false, pane_key, k, t,
                );
            }
            PresentationDraw::Text => {
                return render_presented_card(
                    s, room, id, body, images, files, at, pres, true, pane_key, k, t,
                );
            }
            PresentationDraw::Message => {}
        }
    }

    // What a person typed is never a card, whatever it starts with (web `authored`).
    let authored = room.authors.contains_key(&id.to_string());
    if let Some(cards) = parse_agent_cards_authored(body, from, authored) {
        return render_agent_cards(s, room, id, &cards, at, pane_key, k, t);
    }

    let attachments = build_attachment_strip(images, files, pane_key, id, k, t);
    let entry_images_el = render_entry_images(s, conv_id, id, images, body, pane_key, k, t);
    let time_str = at.map(format_clock_hm);
    let is_clipped = pres.is_some_and(|p| p.clipped.is_some());

    let mut actions_row = row()
        .key(format!("{pane_key}-user-{id}-acts"))
        .max_w_full()
        .min_w(0.0)
        .items_center()
        .gap(6.0)
        .pt(2.0);

    if let Some(pres) = pres
        && !pres.label.is_empty()
    {
        actions_row = actions_row.child(
            row()
                .key(format!("{pane_key}-presented-{id}-tag"))
                .fluid()
                .px(7.0)
                .py(2.0)
                .radius(t.r_pill)
                .fill(t.well)
                .border(1.0, t.hair)
                .child(
                    text(&pres.label)
                        .font(k.ty.small_medium)
                        .color(t.muted)
                        .truncate()
                        .fluid(),
                ),
        );
    }

    if let Some(ref ts) = time_str {
        actions_row = actions_row.child(text(ts.as_str()).font(k.ty.small).color(t.faint));
    }

    // A person's message has no Edit / Fork chip (X-53): it cannot be forked, and the sheet shows
    // only what this person may do with it (web title "Edit, send again, or copy").
    actions_row = actions_row.child(
        row()
            .key(format!("{pane_key}-user-{id}-more"))
            .role("button")
            .label("Edit, send again, or copy")
            .h(24.0)
            .px(6.0)
            .center()
            .radius(6.0)
            .hover_fill(t.card_raised)
            .cursor(Cursor::Pointer)
            .hit()
            .on_press(move |st: &mut DesktopState| {
                if is_clipped {
                    st.send_command(BackendCommand::LoadFullEntry {
                        id: conv_id,
                        entry_id: id,
                    });
                }
                st.open_overlay(Overlay::MessageActions { entry_id: id });
            })
            .child(icons::svg(&icons::MORE, 13.0, t.muted)),
    );

    render_user_look_body(
        s,
        room,
        id,
        split_attachments(body).0,
        from,
        pane_key,
        metrics,
        entry_images_el,
        attachments,
        actions_row,
        k,
        t,
    )
}

#[cfg(test)]
mod tests {
    use pp_protocol::types::{ClientEntry, ConversationHeader, EntryPresentation, SessionListItem};
    use pp_state::{InspectorTab, RoomState, ThemeLook};
    use rune::{Env, Runtime};
    use tokio::sync::mpsc as tokio_mpsc;

    use crate::app_state::DesktopState;
    use crate::text_flow::check::{assert_no_horizontal_overflow, rect_of};
    use crate::worker::{BackendCommand, BackendEvent};

    const START_MS: u64 = 1_700_000_000_000;

    fn make_state(
        entries: Vec<ClientEntry>,
    ) -> (DesktopState, tokio_mpsc::UnboundedReceiver<BackendCommand>) {
        let (tx, rx) = tokio_mpsc::unbounded_channel();
        let mut st = DesktopState::new(Some(tx), None);
        st.app.inspector = InspectorTab::None;
        st.app.user.id = "u-owner".into();
        st.app.user.name = "Owner".into();
        st.app.user.role = "owner".into();
        let mut room = RoomState {
            header: ConversationHeader {
                id: 101,
                kind: "session".into(),
                title: "Presented test".into(),
                cwd: "/tmp/repo".into(),
                in_repository: Some(true),
                ..ConversationHeader::default()
            },
            ..RoomState::default()
        };
        for entry in entries {
            let id = entry.id();
            room.order.push(id);
            room.entries.insert(id, entry);
        }
        st.app.sessions.push(SessionListItem {
            id: 101,
            title: Some("Presented test".into()),
            cwd: "/tmp/repo".into(),
            ..SessionListItem::default()
        });
        st.app.rooms.insert(101, room);
        st.app.active_session = Some(101);
        (st, rx)
    }

    fn run(st: DesktopState, viewport: (f32, f32)) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(st, crate::ui::render_root, viewport, Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.25);
        }
        rt
    }

    fn has_key(rt: &Runtime<DesktopState>, key: &str) -> bool {
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.key.as_deref() == Some(key))
    }

    fn has_text(rt: &Runtime<DesktopState>, needle: &str) -> bool {
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.text.as_deref().is_some_and(|t| t.contains(needle)))
    }

    fn drain_cmds(rx: &mut tokio_mpsc::UnboundedReceiver<BackendCommand>) -> Vec<BackendCommand> {
        let mut out = Vec::new();
        while let Ok(cmd) = rx.try_recv() {
            out.push(cmd);
        }
        out
    }

    fn presented_entry(
        id: u64,
        kind: &str,
        label: &str,
        summary: Option<&str>,
        body: &str,
        clipped: Option<u64>,
    ) -> ClientEntry {
        ClientEntry::User {
            id,
            text: body.into(),
            images: 0,
            from: None,
            files: None,
            at: Some(START_MS + id * 1000),
            presentation: Some(EntryPresentation {
                entry_kind: kind.into(),
                label: label.into(),
                summary: summary.map(str::to_string),
                clipped,
                prefixed: false,
            }),
        }
    }

    #[test]
    fn b318d_p070_presented_input_draws_folded_line_and_opens() {
        for look in [ThemeLook::Pocket, ThemeLook::Lantern] {
            let (mut st, mut rx) = make_state(vec![
                presented_entry(
                    10,
                    "x.deploy.run",
                    "Deploy",
                    Some("prod-cluster-2026-release-without-spaces-for-overflow-check"),
                    "Clipped deploy payload body text.",
                    Some(9000),
                ),
            ]);
            st.app.look = look;
            let mut rt = run(st, (960.0, 800.0));

            // Default mode is folded: draws label · summary line, hides body text.
            assert_no_horizontal_overflow(&rt, "primary-entry-10", "folded presented input");
            assert!(
                has_key(&rt, "primary-presented-10-head"),
                "P-070 ({look:?}): folded presented input must draw its toggle head"
            );
            assert!(
                has_text(&rt, "Deploy · prod-cluster-2026-release"),
                "P-070 ({look:?}): folded line must display label and summary"
            );
            assert!(
                !has_text(&rt, "Clipped deploy payload body text."),
                "P-070 ({look:?}): folded presented input must not draw body text before opening"
            );
            assert!(
                drain_cmds(&mut rx).is_empty(),
                "P-070 ({look:?}): folded clipped input must not fetch full entry before open"
            );

            // Pressing the folded line opens the body and requests the unclipped entry.
            rt.click("primary-presented-10-head");
            rt.frame(1.25);
            rt.frame(1.50);

            assert_no_horizontal_overflow(&rt, "primary-entry-10", "opened presented input");
            assert!(
                has_text(&rt, "Clipped deploy payload body text."),
                "P-070 ({look:?}): pressing folded line must reveal the entry body"
            );
            let cmds = drain_cmds(&mut rx);
            assert!(
                cmds.iter().any(|c| matches!(
                    c,
                    BackendCommand::LoadFullEntry {
                        id: 101,
                        entry_id: 10,
                    }
                )),
                "P-070 ({look:?}): opening a clipped presented input must dispatch LoadFullEntry, got {cmds:?}"
            );

            // Applying FullEntryLoaded replaces the clipped text with the full unclipped text.
            let full_entry = presented_entry(
                10,
                "x.deploy.run",
                "Deploy",
                Some("prod-cluster-2026-release-without-spaces-for-overflow-check"),
                "Full unclipped deploy payload body text from server.",
                None,
            );
            rt.update(move |s, _tx| {
                s.apply_backend_event(BackendEvent::FullEntryLoaded {
                    conv_id: 101,
                    entry: full_entry,
                });
            });
            rt.frame(1.75);
            rt.frame(2.0);
            assert!(
                has_text(&rt, "Full unclipped deploy payload body text from server."),
                "P-070 ({look:?}): opened presented input must display loaded full text"
            );

            // Pressing the head again folds it back.
            rt.click("primary-presented-10-head");
            rt.frame(2.25);
            rt.frame(2.5);
            assert!(
                !has_text(&rt, "Full unclipped deploy payload body text from server."),
                "P-070 ({look:?}): pressing opened head again must fold body back"
            );

            // Pressing the more button on the folded line opens the message sheet for this entry.
            rt.click("primary-presented-10-more");
            rt.frame(2.75);
            assert_eq!(
                rt.state.overlay,
                Some(crate::app_state::Overlay::MessageActions { entry_id: 10 }),
                "P-070 ({look:?}): more button on presented line must open MessageActions"
            );
        }

        // Open mode draws the full user message with a non-overflowing label pill.
        let (mut st, _rx) = make_state(vec![presented_entry(
            15,
            "x.deploy.long",
            "VeryLongUnspacedModulePresentationLabelThatMustTruncateInsideTheOpenActionsRow",
            Some("prod"),
            "Open mode full message body.",
            None,
        )]);
        st.presentation_mode
            .insert("x.deploy.long".into(), "open".into());
        let rt = run(st, (960.0, 800.0));
        assert_no_horizontal_overflow(&rt, "primary-entry-15", "open mode presented input");
        assert!(
            has_text(&rt, "Open mode full message body."),
            "P-070: open mode must draw the full message body"
        );
        assert!(
            has_key(&rt, "primary-presented-15-tag"),
            "P-070: open mode must show the presentation label tag"
        );
    }

    #[test]
    fn b318d_p070_hidden_mode_draws_nothing() {
        let (mut st, _rx) = make_state(vec![presented_entry(
            20,
            "x.deploy.run",
            "Deploy",
            Some("nightly"),
            "Secret hidden payload body.",
            None,
        )]);
        st.presentation_mode
            .insert("x.deploy.run".into(), "hidden".into());
        let mut rt = run(st, (960.0, 800.0));

        assert_no_horizontal_overflow(&rt, "primary-entry-20", "hidden presented input");
        assert!(
            has_key(&rt, "primary-entry-20"),
            "P-070: hidden mode must keep the entry anchor"
        );
        assert!(
            has_key(&rt, "primary-presented-20-anchor"),
            "P-070: hidden mode must render the hidden anchor element"
        );
        let anchor_rect = rect_of(&rt, "primary-presented-20-anchor");
        assert!(
            anchor_rect[3] <= 0.5,
            "P-070: hidden anchor must have zero height, got {anchor_rect:?}"
        );
        assert!(
            !has_text(&rt, "Deploy"),
            "P-070: hidden mode must not draw the presentation label"
        );
        assert!(
            !has_text(&rt, "nightly"),
            "P-070: hidden mode must not draw the presentation summary"
        );
        assert!(
            !has_text(&rt, "Secret hidden payload body."),
            "P-070: hidden mode must not draw the entry body"
        );

        // Find revealing/highlighting the hidden entry opens its text.
        rt.update(|s, _tx| {
            s.highlighted_entry_id = Some(20);
        });
        rt.frame(1.5);
        rt.frame(1.75);
        assert!(
            has_text(&rt, "Secret hidden payload body."),
            "P-070: highlighting a hidden presented entry must reveal its text"
        );
    }
}
