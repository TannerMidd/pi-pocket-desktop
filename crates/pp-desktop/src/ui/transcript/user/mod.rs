mod attachments;
mod body;


use pp_state::RoomState;
use rune::{Cursor, El, row, text};
use rune_kit::Kit;
use serde_json::Value;

use crate::app_state::{DesktopState, Overlay};
use crate::theme_kit::PocketTokens;
use crate::ui::icons;

use super::util::format_clock_hm;
use super::TranscriptMetrics;
use super::agent_cards::{parse_agent_cards_authored, render_agent_cards};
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
    // What a person typed is never a card, whatever it starts with (web `authored`).
    let authored = room.authors.contains_key(&id.to_string());
    if let Some(cards) = parse_agent_cards_authored(body, from, authored) {
        return render_agent_cards(s, room, id, &cards, at, pane_key, k, t);
    }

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
