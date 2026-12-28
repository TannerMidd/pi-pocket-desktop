use crate::ui::sheets_settings::widgets::{compact_btn, sheet_button};
use pp_protocol::types::ClientEntry;
use pp_state::RoomState;
use rune::{El, col, row, text};
use rune_kit::Kit;

use crate::app_state::DesktopState;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;

use super::TranscriptMetrics;
use super::assistant::render_assistant_entry;
use super::dividers::render_divider_card;
use super::shell::render_shell_or_command_entry;
use super::tools::{is_clipped_value, render_standalone_tool_result};
use super::user::render_user_entry;

pub(super) fn widget_button(
    key: String,
    id: &str,
    name: &str,
    version: Option<u64>,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let id = id.to_owned();
    let suffix = version.map(|v| format!(" · v{v}")).unwrap_or_default();
    let label = format!("Open widget · {name}{suffix}");
    let run_id = id.clone();
    let run_label = if crate::webview::AVAILABLE { "Run" } else { "Run in browser" };
    let run = compact_btn(format!("{key}-run"), run_label, k, t, move |st| {
        st.run_chat_widget(&run_id, version);
    }).label(format!("{run_label} · {name}{suffix}"));
    let details = sheet_button(
        row()
            .key(key)
            .min_w(0.)
            .grow(1.)
            .min_h(38.)
            .items_center()
            .gap(8.)
            .px(12.)
            .radius(t.r_card)
            .fill(t.card)
            .border(1., t.hair_strong)
            .hover_fill(k.c.hover)
            .child(icons::svg(&icons::GRID, 14., t.brand).a11y_hidden())
            .child(
                text(&label)
                    .font(k.ty.ui_medium)
                    .color(t.text)
                    .min_w(0.)
                    .grow(1.)
                    .truncate(),
            ),
        label,
        false,
        k,
        move |st| st.open_widget(id.clone(), version),
    );
    row().w_full().items_center().gap(8.).child(details).child(run)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_entry(
    s: &DesktopState,
    room: &RoomState,
    entry: &ClientEntry,
    is_latest: bool,
    room_busy: bool,
    has_ask_someone: bool,
    pane_key: &str,
    metrics: TranscriptMetrics,
    k: &Kit,
    t: &PocketTokens,
) -> Option<El> {
    match entry {
        ClientEntry::WidgetSend {
            id,
            thing,
            name,
            version,
            json,
            by_name,
            ..
        } => {
            let key = format!("{pane_key}-widget-send-{id}");
            Some(
                col()
                    .key(key.clone())
                    .w_full()
                    .gap(6.)
                    .child(
                        text(format!("{by_name} sent from {name} · v{version}"))
                            .font(k.ty.ui_medium)
                            .color(t.text)
                            .wrap(),
                    )
                    .child(super::wells::render_mono_well(
                        format!("{key}-json"),
                        json,
                        k,
                        t,
                    ))
                    .child(widget_button(
                        format!("{key}-open"),
                        thing,
                        name,
                        Some(*version),
                        k,
                        t,
                    )),
            )
        }
        ClientEntry::User {
            id,
            text: body,
            images,
            from,
            files,
            at,
            ..
        } => Some(render_user_entry(
            s,
            room,
            *id,
            body,
            *images,
            from.as_deref(),
            files.as_deref(),
            *at,
            pane_key,
            metrics,
            k,
            t,
        )),
        ClientEntry::Assistant {
            id,
            blocks,
            stop_reason,
            error,
            model,
            at,
            ..
        } => render_assistant_entry(
            s,
            room,
            entry,
            *id,
            blocks,
            stop_reason.as_deref(),
            error.as_deref(),
            model.as_deref(),
            *at,
            is_latest,
            true,
            room_busy,
            has_ask_someone,
            pane_key,
            metrics,
            k,
            t,
        ),
        ClientEntry::ToolResult {
            id,
            call_id,
            name,
            text: body,
            is_error,
            details,
            clipped,
            images,
            ..
        } => Some(render_standalone_tool_result(
            s,
            room,
            *id,
            call_id,
            name,
            body,
            *is_error,
            details.as_ref(),
            clipped.as_ref().is_some_and(is_clipped_value),
            images.unwrap_or(0),
            pane_key,
            k,
            t,
        )),
        ClientEntry::Shell { .. } | ClientEntry::Command { .. } => {
            render_shell_or_command_entry(s, room, entry, pane_key, k, t)
        }
        ClientEntry::Compaction { id, summary } => Some(render_divider_card(
            s,
            *id,
            &icons::COMPACT,
            "Context compacted",
            summary,
            t.spark,
            pane_key,
            k,
            t,
        )),
        ClientEntry::Reset { id, text: note } => Some(render_divider_card(
            s,
            *id,
            &icons::RELOAD,
            "Session reset",
            note.as_deref().unwrap_or(""),
            t.muted,
            pane_key,
            k,
            t,
        )),
        ClientEntry::Note {
            id,
            text: body,
            name,
        } => {
            let title = if name.trim().is_empty() {
                "Note".to_string()
            } else {
                format!("Note · {name}")
            };
            Some(render_divider_card(
                s,
                *id,
                &icons::EDIT,
                &title,
                body,
                t.link,
                pane_key,
                k,
                t,
            ))
        }
        ClientEntry::TurnNote {
            id,
            text: body,
            source,
        } => {
            let title = if source.trim().is_empty() {
                "Turn note".to_string()
            } else {
                source.clone()
            };
            Some(render_divider_card(
                s,
                *id,
                &icons::SPARKLE,
                &title,
                body,
                t.muted,
                pane_key,
                k,
                t,
            ))
        }
        ClientEntry::FromPi { id, title, file } => {
            let summary = match (title.trim(), file.trim()) {
                ("", f) => f.to_string(),
                (ti, "") => ti.to_string(),
                (ti, f) => format!("{ti} ({f})"),
            };
            Some(render_divider_card(
                s,
                *id,
                &icons::TERMINAL,
                "Imported from Pi",
                &summary,
                t.brand,
                pane_key,
                k,
                t,
            ))
        }
        ClientEntry::Other { id, entry_kind } => {
            let label = entry_kind.as_deref().unwrap_or("event");
            Some(render_divider_card(
                s,
                *id,
                &icons::SPARKLE,
                label,
                "",
                t.faint,
                pane_key,
                k,
                t,
            ))
        }
    }
}
