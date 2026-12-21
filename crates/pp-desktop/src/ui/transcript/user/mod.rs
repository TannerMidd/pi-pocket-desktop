mod attachments;
mod body;


use pp_protocol::types::{ClientEntry, EntryPresentation};
use pp_state::RoomState;
use rune::{Cursor, El, Span, col, el, rich, row, text};
use rune_kit::{FocusRingMetrics, Kit, headless};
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

/// Attaches an inset keyboard focus ring inside a 1 pt bordered, `clip_rounded` card so all 4
/// sides stay fully visible (both folded and open) and follow the card's inner corner curve.
fn inset_card_focus_ring(el: El, card_radius: f32, k: &Kit) -> El {
    const CARD_BORDER: f32 = 1.0;
    let fr = k
        .metrics
        .focus_ring
        .unwrap_or_else(|| FocusRingMetrics::kit(k));
    k.focus_ring(el, fr.width, -(fr.width + CARD_BORDER))
        .focus_ring_radius((card_radius - CARD_BORDER).max(0.0))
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
        head_content = head_content.child(
            text(ts.as_str())
                .font(k.ty.small)
                .color(t.faint)
                .a11y_hidden(),
        );
    }

    let expand_key_press = presented_expand_key(conv_id, id);
    let mut head_builder = headless::Button::new(inset_card_focus_ring(
        head_content.cursor(Cursor::Pointer).hit(),
        t.r_card,
        k,
    ))
    .label(line_text)
    .expanded(opened_text)
    .press_on_return(true)
    .on_press(move |st: &mut DesktopState| {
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
    });
    if let Some(ts) = time_str {
        head_builder = head_builder.description(ts);
    }
    let head_btn = head_builder.build();

    let more_label = if pres.label.is_empty() {
        "Show, fold, or hide, copy, and more".to_string()
    } else {
        format!("{}: show, fold, or hide, copy, and more", pres.label)
    };
    let more_visual = row()
        .key(format!("{pane_key}-presented-{id}-more"))
        .size(34.0, 34.0)
        .center()
        .hover_fill(k.c.hover)
        .help("Show, fold, or hide inputs like this; copy, and more")
        .child(icons::svg(&icons::MORE, 14.0, t.muted).a11y_hidden());
    let more_btn = headless::Button::new(inset_card_focus_ring(
        more_visual.cursor(Cursor::Pointer).hit(),
        t.r_card,
        k,
    ))
    .label(more_label)
    .press_on_return(true)
    .on_press(move |st: &mut DesktopState| {
        if is_clipped {
            st.send_command(BackendCommand::LoadFullEntry {
                id: conv_id,
                entry_id: id,
            });
        }
        st.open_overlay(Overlay::MessageActions { entry_id: id });
    })
    .build();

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
                    .font(crate::theme_kit::conversation_font(s, k))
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
    actions_row = actions_row.child(sheet_button(
        row()
            .key(format!("{pane_key}-user-{id}-more"))
            .help("Edit, send again, or copy")
            .h(24.0)
            .min_w(24.0)
            .px(6.0)
            .center()
            .radius(t.r_control)
            .hover_fill(t.card_raised)
            .child(icons::svg(&icons::MORE, 13.0, t.muted).a11y_hidden()),
        "Edit, send again, or copy",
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
    ));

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

    fn a11y5_color_close(a: rune::Color, b: rune::Color) -> bool {
        (a.r - b.r).abs() < 0.02
            && (a.g - b.g).abs() < 0.02
            && (a.b - b.b).abs() < 0.02
            && (a.a - b.a).abs() < 0.02
    }

    fn a11y5_has_focus_ring(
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
                } if (*width - 2.0).abs() < 0.05 && a11y5_color_close(*color, ring_color)
            )
        })
    }

    fn a11y5_tab_to(rt: &mut Runtime<DesktopState>, key: &str, clock: &mut f64) -> bool {
        for _ in 0..160 {
            rt.key(rune::KeyEvent {
                key: rune::Key::Tab,
                mods: rune::Mods::NONE,
            });
            *clock += 0.05;
            rt.frame(*clock);
            if rt.presented_focus_key() == Some(key) {
                return true;
            }
        }
        false
    }

    #[inline(never)]
    fn a11y5_check_user_more_and_image(activate_key: rune::Key, label: &str) {
        let (mut st, _rx) = make_state(vec![ClientEntry::User {
            id: 10,
            text: "Look at this screenshot".into(),
            images: 1,
            from: None,
            files: Some(vec![serde_json::json!({
                "path": "src/main.rs",
                "name": "main.rs",
            })]),
            at: Some(START_MS + 10_000),
            presentation: None,
        }]);
        let cache = rune::ImageCache::new(std::sync::Arc::new(|| {}));
        let img = cache.rgba(16, 16, vec![180; 16 * 16 * 4]);
        st.decoded_images.insert("entry:101:10:0".into(), img);
        let ring_color = crate::theme_kit::build_kit_cached_for_state(&st).c.border_focus;

        let mut rt = run(st, (1280.0, 800.0));
        let audit = rt.a11y_audit();

        for key in [
            "primary-user-10-more",
            "primary-eimg-10-0",
            "primary-user-10-file-0",
        ] {
            let el = rt
                .elements()
                .into_iter()
                .find(|e| !e.exiting && e.key.as_deref() == Some(key))
                .unwrap_or_else(|| panic!("AY-05 ({label}): expected element `{key}`"));
            assert_eq!(el.role, "button", "AY-05 ({label}): `{key}` must be a button");
            assert!(el.focusable, "AY-05 ({label}): `{key}` must be a Tab stop");
            let name = el.accessible_name.or(el.label).unwrap_or_default();
            assert!(
                !name.trim().is_empty(),
                "AY-05 ({label}): `{key}` must have a non-empty accessible name"
            );
            assert!(
                el.rect[2] >= 24.0 && el.rect[3] >= 24.0,
                "AY-05 ({label}): `{key}` must be >= 24x24 pt, got {:.1}x{:.1}",
                el.rect[2],
                el.rect[3]
            );
            let issues: Vec<_> = audit
                .iter()
                .filter(|i| i.key.as_deref() == Some(key))
                .collect();
            assert!(
                issues.is_empty(),
                "AY-05 ({label}): `{key}` must have zero a11y_audit issues, got {issues:#?}"
            );
        }

        let mut clock = 1.5;
        assert!(
            a11y5_tab_to(&mut rt, "primary-eimg-10-0", &mut clock),
            "AY-05 ({label}): Tab must reach primary-eimg-10-0"
        );
        clock += 0.05;
        assert!(
            a11y5_has_focus_ring(&mut rt, clock, ring_color),
            "AY-05 ({label}): focused primary-eimg-10-0 must paint the kit focus ring"
        );
        rt.key(rune::KeyEvent {
            key: activate_key.clone(),
            mods: rune::Mods::NONE,
        });
        clock += 0.05;
        rt.frame(clock);
        assert_eq!(
            rt.state.overlay,
            Some(crate::app_state::Overlay::ImageLightbox),
            "AY-05 ({label}): activating primary-eimg-10-0 must open ImageLightbox"
        );
        rt.update(|s, _| s.overlay = None);
        clock += 0.05;
        rt.frame(clock);

        assert!(
            a11y5_tab_to(&mut rt, "primary-user-10-more", &mut clock),
            "AY-05 ({label}): Tab must reach primary-user-10-more"
        );
        clock += 0.05;
        assert!(
            a11y5_has_focus_ring(&mut rt, clock, ring_color),
            "AY-05 ({label}): focused primary-user-10-more must paint the kit focus ring"
        );
        rt.key(rune::KeyEvent {
            key: activate_key,
            mods: rune::Mods::NONE,
        });
        clock += 0.05;
        rt.frame(clock);
        assert_eq!(
            rt.state.overlay,
            Some(crate::app_state::Overlay::MessageActions { entry_id: 10 }),
            "AY-05 ({label}): activating primary-user-10-more must open MessageActions"
        );
    }

    #[test]
    fn a11y5_user_more_and_image_buttons_are_tab_stops() {
        a11y5_check_user_more_and_image(rune::Key::Enter, "Return");
        a11y5_check_user_more_and_image(rune::Key::Text(" ".into()), "Space");
    }

    fn make_long_transcript_state() -> DesktopState {
        let mut entries = Vec::new();
        for i in 1..=24u64 {
            entries.push(ClientEntry::User {
                id: i * 2 - 1,
                text: format!(
                    "Question {i}: explain how the transcript scroller handles keyboard input \
                     and keeps reading position steady across multiple paragraphs."
                ),
                images: 0,
                from: None,
                files: None,
                at: Some(START_MS + i * 2000),
                presentation: None,
            });
            entries.push(ClientEntry::Assistant {
                id: i * 2,
                blocks: vec![pp_protocol::types::ClientBlock::Text {
                    text: format!(
                        "Answer {i}: paragraph one with enough content to ensure the transcript \
                         overflows vertically by several viewport heights.\n\n\
                         Paragraph two adds extra height so Up, Down, Page Up, Page Down, Home \
                         and End all move the scroll offset measurably."
                    ),
                }],
                stop_reason: Some("stop".into()),
                error: None,
                model: Some("claude-sonnet-4-6".into()),
                provider: None,
                at: Some(START_MS + i * 2000 + 500),
                partial: None,
            });
        }
        let (st, _rx) = make_state(entries);
        st
    }

    #[inline(never)]
    fn a11y5_check_scroller_keys() {
        let st = make_long_transcript_state();
        let ring_color = crate::theme_kit::build_kit_cached_for_state(&st).c.border_focus;
        let mut rt = Runtime::new(
            st,
            crate::ui::render_root,
            (1280.0, 800.0),
            Env::new(true, 1.0),
        );
        rt.on_key = Some(crate::keys::on_key);
        for step in 0..5 {
            rt.frame(step as f64 * 0.25);
        }

        let scroller = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some("primary-scroll"))
            .expect("AY-05: primary-scroll must render");
        assert!(
            scroller.focusable,
            "AY-05: primary-scroll must be focusable (Tab stop)"
        );

        let audit = rt.a11y_audit();
        let scroll_issues: Vec<_> = audit
            .iter()
            .filter(|i| i.key.as_deref() == Some("primary-scroll"))
            .collect();
        assert!(
            scroll_issues.is_empty(),
            "AY-05: primary-scroll must have zero a11y_audit issues, got {scroll_issues:#?}"
        );

        let (_, max_y) = rt
            .scroll_max_f64("primary-scroll")
            .expect("AY-05: primary-scroll must have scroll_max");
        assert!(
            max_y > 400.0,
            "AY-05: test transcript must overflow vertically, got max_y={max_y}"
        );

        let mut clock = 1.5;
        assert!(
            a11y5_tab_to(&mut rt, "primary-scroll", &mut clock),
            "AY-05: Tab must reach primary-scroll"
        );
        clock += 0.05;
        assert!(
            a11y5_has_focus_ring(&mut rt, clock, ring_color),
            "AY-05: focused primary-scroll must paint a visible focus ring"
        );

        let scroll_y = |rt: &Runtime<DesktopState>| {
            rt.scroll_offset_f64("primary-scroll")
                .expect("primary-scroll offset")
                .1
        };

        // Start near the bottom (stick_bottom) and verify Up, Down, PageUp, PageDown, Home, End.
        let y0 = scroll_y(&rt);
        assert!(y0 > 200.0, "AY-05: expected scroller near bottom, got y={y0}");

        rt.key(rune::KeyEvent {
            key: rune::Key::Up,
            mods: rune::Mods::NONE,
        });
        clock += 0.05;
        rt.frame(clock);
        let y_up = scroll_y(&rt);
        assert!(
            y_up < y0 - 1.0,
            "AY-05: ArrowUp must scroll primary-scroll up ({y0} -> {y_up})"
        );

        rt.key(rune::KeyEvent {
            key: rune::Key::Down,
            mods: rune::Mods::NONE,
        });
        clock += 0.05;
        rt.frame(clock);
        let y_down = scroll_y(&rt);
        assert!(
            y_down > y_up + 1.0,
            "AY-05: ArrowDown must scroll primary-scroll down ({y_up} -> {y_down})"
        );

        rt.key(rune::KeyEvent {
            key: rune::Key::PageUp,
            mods: rune::Mods::NONE,
        });
        clock += 0.05;
        rt.frame(clock);
        let y_pgup = scroll_y(&rt);
        assert!(
            y_pgup < y_down - 100.0,
            "AY-05: PageUp must scroll primary-scroll up by a page ({y_down} -> {y_pgup})"
        );

        rt.key(rune::KeyEvent {
            key: rune::Key::PageDown,
            mods: rune::Mods::NONE,
        });
        clock += 0.05;
        rt.frame(clock);
        let y_pgdn = scroll_y(&rt);
        assert!(
            y_pgdn > y_pgup + 100.0,
            "AY-05: PageDown must scroll primary-scroll down by a page ({y_pgup} -> {y_pgdn})"
        );

        rt.key(rune::KeyEvent {
            key: rune::Key::Home,
            mods: rune::Mods::NONE,
        });
        clock += 0.05;
        rt.frame(clock);
        let y_home = scroll_y(&rt);
        assert!(
            y_home <= 1.0,
            "AY-05: Home must scroll primary-scroll to top, got y={y_home}"
        );

        rt.key(rune::KeyEvent {
            key: rune::Key::End,
            mods: rune::Mods::NONE,
        });
        clock += 0.05;
        rt.frame(clock);
        let y_end = scroll_y(&rt);
        assert!(
            (y_end - max_y).abs() <= 2.0,
            "AY-05: End must scroll primary-scroll to bottom (max={max_y}, got y={y_end})"
        );
    }

    #[inline(never)]
    fn a11y5_check_composer_keeps_its_keys() {
        let mut st = make_long_transcript_state();
        st.composer_edit.replace_text("line one\nline two\nline three");
        let mut rt = Runtime::new(
            st,
            crate::ui::render_root,
            (1280.0, 800.0),
            Env::new(true, 1.0),
        );
        rt.on_key = Some(crate::keys::on_key);
        for step in 0..5 {
            rt.frame(step as f64 * 0.25);
        }

        // Scroll transcript to mid-position and focus the composer input.
        rt.update(|_, tx| {
            tx.scroll_to_instant("primary-scroll", 0.0, 200.0);
            tx.focus_in("composer-card", "input", false);
        });
        for step in 6..10 {
            rt.frame(step as f64 * 0.25);
        }
        assert!(
            rt.state.composer_edit.focused,
            "AY-05: composer input must have focus before testing its keys"
        );

        let before_y = rt
            .scroll_offset_f64("primary-scroll")
            .expect("primary-scroll offset")
            .1;
        let before_caret = rt.state.composer_edit.focus;

        let mut clock = 2.0;
        rt.key(rune::KeyEvent {
            key: rune::Key::Up,
            mods: rune::Mods::NONE,
        });
        clock += 0.05;
        rt.frame(clock);
        assert!(
            rt.state.composer_edit.focus < before_caret,
            "AY-05: ArrowUp in multiline composer must move the composer caret up ({before_caret} -> {})",
            rt.state.composer_edit.focus
        );

        for key in [
            rune::Key::Down,
            rune::Key::Home,
            rune::Key::End,
            rune::Key::Text(" ".into()),
        ] {
            rt.key(rune::KeyEvent {
                key,
                mods: rune::Mods::NONE,
            });
            clock += 0.05;
            rt.frame(clock);
        }

        assert!(
            rt.state.composer_edit.text.ends_with(' '),
            "AY-05: Space in composer must type into composer, not page primary-scroll, got {:?}",
            rt.state.composer_edit.text
        );
        let after_y = rt
            .scroll_offset_f64("primary-scroll")
            .expect("primary-scroll offset")
            .1;
        assert!(
            (after_y - before_y).abs() <= 1.0,
            "AY-05: Up/Down/Home/End/Space pressed in the composer must not scroll primary-scroll \
             (before={before_y}, after={after_y}, caret {before_caret} -> {})",
            rt.state.composer_edit.focus
        );
    }

    #[test]
    fn a11y5_scroller_focus_scrolls_with_keys() {
        a11y5_check_scroller_keys();
        a11y5_check_composer_keeps_its_keys();
    }

    #[test]
    fn a11y5_budget_prefixes_zero() {
        use crate::ui::a11y_budget_tests::{Counts, View, measure_prefixes};
        let prefixes = &[
            "primary-user-",
            "primary-ag-",
            "primary-act-",
            "primary-eimg-",
            "primary-agent-",
        ];
        for (view, size) in [
            (View::Session, (1280.0, 800.0)),
            (View::Session, (800.0, 600.0)),
            (View::TeamBar, (1280.0, 800.0)),
            (View::ComposerBars, (1280.0, 800.0)),
        ] {
            let got = measure_prefixes(view, size, prefixes);
            assert_eq!(
                got,
                Counts::default(),
                "AY-05: {view:?} at {size:?} must have zero A11Y-5 issues, got {got:?}"
            );
        }
    }

    fn a11y28_assert_ring_inside_clip(
        rt: &mut Runtime<DesktopState>,
        clock: f64,
        ring_color: rune::Color,
        card_key: &str,
        target_key: &str,
        ctx: &str,
    ) {
        let snap = rt.frame_snapshot(clock);
        let all = rt.elements();
        let target_idx = all
            .iter()
            .position(|e| !e.exiting && e.key.as_deref() == Some(target_key))
            .unwrap_or_else(|| panic!("X-338 ({ctx}): missing target `{target_key}`"));
        let card_el = all
            .iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(card_key))
            .unwrap_or_else(|| panic!("X-338 ({ctx}): missing card `{card_key}`"));
        let cr = card_el.rect;
        let card_edges = [cr[0], cr[1], cr[0] + cr[2], cr[1] + cr[3]];

        let mut scope_stack: Vec<Option<rune::RoundedBox>> = Vec::new();
        let mut found = false;

        for cmd in &snap.snapshot.commands {
            match cmd {
                rune::PaintCommand::PushClip(rb) => scope_stack.push(Some(*rb)),
                rune::PaintCommand::PushTransform(_)
                | rune::PaintCommand::PushOpacityGroup(_) => {
                    scope_stack.push(None);
                }
                rune::PaintCommand::Pop => {
                    scope_stack.pop();
                }
                rune::PaintCommand::Outline {
                    element_index: Some(ei),
                    shape,
                    width,
                    offset,
                    color,
                    ..
                } if *ei == target_idx
                    && *width > 0.0
                    && a11y5_color_close(*color, ring_color) =>
                {
                    found = true;

                    let mut eff = [
                        0.0f32,
                        0.0f32,
                        snap.snapshot.viewport[0],
                        snap.snapshot.viewport[1],
                    ];
                    let mut card_clip: Option<rune::RoundedBox> = None;
                    for rb in scope_stack.iter().flatten() {
                        let r = rb.rect;
                        eff[0] = eff[0].max(r[0]);
                        eff[1] = eff[1].max(r[1]);
                        eff[2] = eff[2].min(r[0] + r[2]);
                        eff[3] = eff[3].min(r[1] + r[3]);
                        if (r[0] - cr[0]).abs() <= 1.5
                            && (r[1] - cr[1]).abs() <= 1.5
                            && (r[2] - cr[2]).abs() <= 2.5
                            && (r[3] - cr[3]).abs() <= 2.5
                        {
                            card_clip = Some(*rb);
                        }
                    }

                    let card_clip = card_clip.unwrap_or_else(|| {
                        panic!(
                            "X-338 ({ctx}): card `{card_key}` must keep its rounded clip \
                             around `{target_key}` (card rect={cr:?})"
                        )
                    });
                    assert!(
                        card_clip.radii.iter().all(|&r| r > 0.0),
                        "X-338 ({ctx}): card `{card_key}` clip must keep rounded corners, got {:?}",
                        card_clip.radii
                    );

                    let g = *offset + *width;
                    let ring_l = shape.rect[0] - g;
                    let ring_t = shape.rect[1] - g;
                    let ring_r = shape.rect[0] + shape.rect[2] + g;
                    let ring_b = shape.rect[1] + shape.rect[3] + g;

                    let vis_left = ((ring_l + *width).min(eff[2]) - ring_l.max(eff[0])).max(0.0);
                    let vis_right = (ring_r.min(eff[2]) - (ring_r - *width).max(eff[0])).max(0.0);
                    let vis_top = ((ring_t + *width).min(eff[3]) - ring_t.max(eff[1])).max(0.0);
                    let vis_bottom = (ring_b.min(eff[3]) - (ring_b - *width).max(eff[1])).max(0.0);

                    eprintln!(
                        "X-338 [{ctx}] {target_key}: width={width:.2} offset={offset:.2} \
                         ring=[{ring_l:.2}, {ring_t:.2}, {ring_r:.2}, {ring_b:.2}] \
                         clip=[{:.2}, {:.2}, {:.2}, {:.2}] \
                         vis=(L={vis_left:.2}, T={vis_top:.2}, R={vis_right:.2}, B={vis_bottom:.2})",
                        eff[0], eff[1], eff[2], eff[3]
                    );

                    let eps = 0.05;
                    assert!(
                        ring_l >= eff[0] - eps
                            && ring_t >= eff[1] - eps
                            && ring_r <= eff[2] + eps
                            && ring_b <= eff[3] + eps,
                        "X-338 ({ctx}): focus ring [{ring_l:.2}, {ring_t:.2}, {ring_r:.2}, {ring_b:.2}] \
                         (width={width:.2}, offset={offset:.2}) extends outside active clip \
                         [{:.2}, {:.2}, {:.2}, {:.2}] (visible stroke L={vis_left:.2} T={vis_top:.2} \
                         R={vis_right:.2} B={vis_bottom:.2})",
                        eff[0], eff[1], eff[2], eff[3]
                    );
                    assert!(
                        vis_left >= *width - eps
                            && vis_right >= *width - eps
                            && vis_top >= *width - eps
                            && vis_bottom >= *width - eps,
                        "X-338 ({ctx}): focus ring must have full {width:.2} pt visible on all 4 sides \
                         (L={vis_left:.2}, T={vis_top:.2}, R={vis_right:.2}, B={vis_bottom:.2})"
                    );
                    assert!(
                        ring_l >= card_edges[0] - eps
                            && ring_t >= card_edges[1] - eps
                            && ring_r <= card_edges[2] + eps
                            && ring_b <= card_edges[3] + eps,
                        "X-338 ({ctx}): focus ring [{ring_l:.2}, {ring_t:.2}, {ring_r:.2}, {ring_b:.2}] \
                         must lie inside card rect {card_edges:?}"
                    );
                }
                _ => {}
            }
        }

        assert!(
            found,
            "X-338 ({ctx}): expected focus ring PaintCommand::Outline on `{target_key}`"
        );
    }

    #[inline(never)]
    fn a11y28_check_presented_rings_not_clipped() {
        let (st, _rx) = make_state(vec![presented_entry(
            10,
            "x.deploy.run",
            "Deploy",
            Some("prod-cluster-2026-release"),
            "Presented payload body text for X-338.",
            None,
        )]);
        let ring_color = crate::theme_kit::build_kit_cached_for_state(&st).c.border_focus;
        let mut rt = run(st, (1280.0, 800.0));
        let mut clock = 1.5;

        let card = "primary-presented-10";
        let head = "primary-presented-10-head";
        let more = "primary-presented-10-more";

        assert_no_horizontal_overflow(&rt, "primary-entry-10", "X-338 folded presented card");
        for key in [head, more] {
            let el = rt
                .elements()
                .into_iter()
                .find(|e| !e.exiting && e.key.as_deref() == Some(key))
                .unwrap_or_else(|| panic!("X-338: missing `{key}`"));
            assert_eq!(el.role, "button", "X-338: `{key}` must have role button");
            assert!(el.focusable, "X-338: `{key}` must be focusable");
            assert!(
                el.rect[2] >= 24.0 && el.rect[3] >= 24.0,
                "X-338: `{key}` must be >= 24x24 pt, got {:?}",
                el.rect
            );
        }

        // Record unfocused folded geometry to ensure focusing does not shift layout.
        let card_rect_before = rect_of(&rt, card);
        let head_rect_before = rect_of(&rt, head);

        // Folded card: head ring inside clip on all 4 sides.
        assert!(
            a11y5_tab_to(&mut rt, head, &mut clock),
            "X-338: Tab must reach `{head}`"
        );
        clock += 0.05;
        a11y28_assert_ring_inside_clip(&mut rt, clock, ring_color, card, head, "folded head");
        assert_eq!(rect_of(&rt, card), card_rect_before, "X-338: focusing head moved card");
        assert_eq!(rect_of(&rt, head), head_rect_before, "X-338: focusing head moved head");

        // Folded card: more ring inside clip on all 4 sides.
        assert!(
            a11y5_tab_to(&mut rt, more, &mut clock),
            "X-338: Tab must reach `{more}`"
        );
        clock += 0.05;
        a11y28_assert_ring_inside_clip(&mut rt, clock, ring_color, card, more, "folded more");

        // Open card via Return on head: head and more rings remain inside clip on all 4 sides.
        assert!(
            a11y5_tab_to(&mut rt, head, &mut clock),
            "X-338: Tab must reach `{head}` again"
        );
        rt.key(rune::KeyEvent {
            key: rune::Key::Enter,
            mods: rune::Mods::NONE,
        });
        clock += 0.05;
        rt.frame(clock);
        assert!(
            has_text(&rt, "Presented payload body text for X-338."),
            "X-338: Return on `{head}` must open the presented card"
        );
        assert_no_horizontal_overflow(&rt, "primary-entry-10", "X-338 open presented card");
        clock += 0.05;
        a11y28_assert_ring_inside_clip(&mut rt, clock, ring_color, card, head, "open head");

        assert!(
            a11y5_tab_to(&mut rt, more, &mut clock),
            "X-338: Tab must reach `{more}` when open"
        );
        clock += 0.05;
        a11y28_assert_ring_inside_clip(&mut rt, clock, ring_color, card, more, "open more");

        // Space on head folds the card back.
        assert!(
            a11y5_tab_to(&mut rt, head, &mut clock),
            "X-338: Tab must reach `{head}` to fold back"
        );
        rt.key(rune::KeyEvent {
            key: rune::Key::Text(" ".into()),
            mods: rune::Mods::NONE,
        });
        clock += 0.05;
        rt.frame(clock);
        assert!(
            !has_text(&rt, "Presented payload body text for X-338."),
            "X-338: Space on `{head}` must fold the presented card back"
        );

        let audit = rt.a11y_audit();
        for key in [head, more] {
            let issues: Vec<_> = audit
                .iter()
                .filter(|i| i.key.as_deref() == Some(key))
                .collect();
            assert!(
                issues.is_empty(),
                "X-338: `{key}` must have zero a11y_audit issues, got {issues:#?}"
            );
        }
    }

    #[test]
    fn a11y28_x338_presented_rings_not_clipped() {
        a11y28_check_presented_rings_not_clipped();
    }
}
