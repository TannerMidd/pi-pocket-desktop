mod attachments;
mod body;


use pp_state::RoomState;
use rune::{Cursor, El, el, row, text};
use rune_kit::Kit;
use serde_json::Value;

use crate::app_state::{DesktopState, Overlay};
use crate::theme_kit::PocketTokens;
use crate::ui::icons;

use super::util::format_clock_hm;
use super::TranscriptMetrics;
use super::agent_cards::{parse_agent_cards, render_agent_cards};
pub(crate) use self::attachments::{parse_attached_image_lines, render_entry_images};
use self::attachments::{build_attachment_strip, split_attachments};
use self::body::render_user_look_body;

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
    let raw_key = format!("raw:{conv_id}:{id}");
    let showing_raw = s.app.expanded_tools.contains(&raw_key);
    let parsed_cards = parse_agent_cards(body, from);

    if let Some(ref cards) = parsed_cards
        && !showing_raw
    {
        return render_agent_cards(s, room, id, cards, at, pane_key, k, t);
    }

    let is_multiplayer = room.clients > 1 || room.authors.len() > 1 || room.presence.len() > 1;
    let is_subagent_room = room.header.kind == "subagent";
    let author_from_room = room.authors.get(&id.to_string()).map(String::as_str);
    let effective_from = author_from_room
        .or(from)
        .filter(|f| !f.trim().is_empty());
    let resolved_author = effective_from
        .map(|f| {
            s.app
                .users
                .iter()
                .find(|u| u.id == f)
                .map(|u| u.name.as_str())
                .or_else(|| {
                    if !s.app.user.id.is_empty() && s.app.user.id == f {
                        Some(s.app.user.name.as_str())
                    } else {
                        None
                    }
                })
                .unwrap_or(f)
        })
        .or_else(|| is_subagent_room.then_some("Main agent"));
    let show_author = resolved_author.is_some_and(|author| {
        let is_self = (!s.app.user.id.is_empty() && effective_from == Some(s.app.user.id.as_str()))
            || (!s.app.user.name.is_empty() && author == s.app.user.name);
        is_multiplayer || !is_self
    });

    let attachments = build_attachment_strip(images, files, pane_key, id, k, t);
    let entry_images_el = render_entry_images(s, conv_id, id, images, body, pane_key, k, t);
    let time_str = at.map(format_clock_hm);

    let mut actions_row = row()
        .key(format!("{pane_key}-user-{id}-acts"))
        .items_center()
        .gap(6.0)
        .pt(2.0);

    if let Some(ref ts) = time_str {
        actions_row = actions_row.child(text(ts.as_str()).font(k.ty.small).color(t.faint));
    }

    if parsed_cards.is_some() && showing_raw {
        let rk = raw_key.clone();
        actions_row = actions_row.child(
            el().key(format!("{pane_key}-user-{id}-showcard"))
                .px(6.0)
                .py(2.0)
                .radius(t.r_control)
                .hover_fill(k.c.hover)
                .cursor(Cursor::Pointer)
                .on_press(move |st: &mut DesktopState| {
                    st.app.expanded_tools.remove(&rk);
                })
                .child(text("Show card").font(k.ty.small_medium).color(t.link)),
        );
    }

    actions_row = actions_row
        .child(
            row()
                .key(format!("{pane_key}-user-{id}-editfork"))
                .role("button")
                .label("Edit or fork message")
                .h(24.0)
                .px(6.0)
                .items_center()
                .gap(4.5)
                .radius(6.0)
                .hover_fill(t.card_raised)
                .cursor(Cursor::Pointer)
                .hit()
                .on_press(move |st: &mut DesktopState| {
                    st.open_overlay(Overlay::MessageActions { entry_id: id });
                })
                .child(icons::svg(&icons::EDIT, 12.5, t.faint))
                .child(text("Edit / Fork").font(k.ty.small).color(t.faint)),
        )
        .child(
            row()
                .key(format!("{pane_key}-user-{id}-more"))
                .role("button")
                .label("Message actions")
                .h(24.0)
                .px(6.0)
                .center()
                .radius(6.0)
                .hover_fill(t.card_raised)
                .cursor(Cursor::Pointer)
                .hit()
                .on_press(move |st: &mut DesktopState| {
                    st.open_overlay(Overlay::MessageActions { entry_id: id });
                })
                .child(icons::svg(&icons::MORE, 13.0, t.muted)),
        );

    render_user_look_body(
        s, id, split_attachments(body).0, pane_key, metrics, show_author, resolved_author,
        entry_images_el, attachments, actions_row, k, t,
    )
}
