use pp_state::RoomState;
use rune::{Cursor, El, row, text};
use rune_kit::Kit;

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;

/// Renders the full-width `Back to main session` bar above the composer when the active
/// room has a parent session (subagent view), matching Pi Pocket Web's `ParentSessionButton`.
pub(crate) fn render_parent_bar(
    s: &DesktopState,
    room: &RoomState,
    k: &Kit,
    t: &PocketTokens,
) -> Option<El> {
    let parent = room.header.parent.as_ref()?;
    let parent_id = parent.id;
    let parent_title = if parent.title.trim().is_empty() {
        s.app
            .session_by_id(parent_id)
            .map(|sess| sess.display_title().to_string())
            .unwrap_or_else(|| format!("Session #{parent_id}"))
    } else {
        parent.title.clone()
    };

    let accessible_name = format!("Back to main session: {parent_title}");
    let tooltip = format!("Return to {parent_title}");

    Some(
        row()
            .key("parent-bar")
            .w_full()
            .min_h(44.0)
            .items_center()
            .gap(8.0)
            .px(12.0)
            .py(8.0)
            .radius(t.r_card)
            .fill(t.card)
            .border(1.0, t.hair)
            .hover_fill(t.card_raised)
            .press_fill(k.c.pressed)
            .cursor(Cursor::Pointer)
            .hit()
            .role("button")
            .label(accessible_name)
            .help(tooltip)
            .on_press(move |st: &mut DesktopState| {
                st.select_session(parent_id);
            })
            .child(icons::svg(&icons::BACK, 16.0, t.brand))
            .child(
                text("Back to main session")
                    .font(k.ty.small_medium)
                    .color(t.brand),
            )
            .child(
                text(parent_title)
                    .key("parent-bar-title")
                    .font(k.ty.small)
                    .color(t.muted)
                    .truncate()
                    .grow(1.0)
                    .fluid()
                    .a11y_hidden(),
            ),
    )
}
