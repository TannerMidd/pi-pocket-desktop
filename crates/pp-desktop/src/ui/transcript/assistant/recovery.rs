
use pp_protocol::types::ClientEntry;
use pp_state::{
    ActiveModal, AppAction, RoomState,
};
use rune::{Cursor, El, el, row, text};
use rune_kit::Kit;

use crate::app_state::{DesktopState, Overlay};
use crate::theme_kit::PocketTokens;
use crate::worker::BackendCommand;

use super::super::agent_cards::parse_agent_cards;

fn find_latest_user_prompt(room: &RoomState) -> Option<(u64, String)> {
    for &eid in room.order.iter().rev() {
        if let Some(ClientEntry::User {
            id,
            text,
            from,
            ..
        }) = room.entries.get(&eid)
        {
            let trimmed = text.trim();
            if trimmed.is_empty() {
                continue;
            }
            if parse_agent_cards(trimmed, from.as_deref()).is_some() {
                continue;
            }
            return Some((*id, trimmed.to_string()));
        }
    }
    None
}

pub(super) fn render_turn_recovery_error(
    room: &RoomState,
    entry_id: u64,
    error_text: &str,
    pane_key: &str,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let conv_id = room.header.id;
    let lower = error_text.to_ascii_lowercase();
    let wants_compact = lower.contains("context")
        || lower.contains("token")
        || lower.contains("too long")
        || lower.contains("overflow")
        || lower.contains("max_tokens");
    let wants_providers = lower.contains("401")
        || lower.contains("403")
        || lower.contains("auth")
        || lower.contains("key")
        || lower.contains("token expired")
        || lower.contains("unauthorized")
        || lower.contains("forbidden")
        || lower.contains("credential");

    let mut bar = row()
        .key(format!("{pane_key}-rec-{entry_id}"))
        .w_full()
        .min_w(0.0)
        .items_center()
        .gap(7.0)
        .pt(2.0)
        .flex_wrap();

    if let Some((last_uid, last_text)) = find_latest_user_prompt(room) {
        bar = bar.child(recovery_button(
            format!("{pane_key}-rec-{entry_id}-resend"),
            "Resend text only",
            k,
            t,
            move |st: &mut DesktopState| {
                st.send_command(BackendCommand::ResendEntry {
                    id: conv_id,
                    entry_id: last_uid,
                    text: Some(last_text.clone()),
                    model: None,
                    worktree: false,
                });
            },
        ));
    }

    bar = bar.child(recovery_button(
        format!("{pane_key}-rec-{entry_id}-model"),
        "Switch model…",
        k,
        t,
        move |st: &mut DesktopState| {
            st.open_overlay(Overlay::ModelPicker);
        },
    ));

    if wants_compact {
        bar = bar.child(recovery_button(
            format!("{pane_key}-rec-{entry_id}-compact"),
            "Compact context",
            k,
            t,
            move |st: &mut DesktopState| {
                st.dispatch(AppAction::Compact(conv_id));
            },
        ));
    }

    if wants_providers {
        bar = bar.child(recovery_button(
            format!("{pane_key}-rec-{entry_id}-providers"),
            "Providers…",
            k,
            t,
            move |st: &mut DesktopState| {
                st.overlay = None;
                st.app.active_modal = Some(ActiveModal::Providers);
            },
        ));
    }

    bar
}

fn recovery_button(
    key: String,
    label: &str,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    el().key(key)
        .px(10.0)
        .py(4.0)
        .radius(t.r_control)
        .fill(t.card_raised)
        .hover_fill(k.c.hover)
        .press_fill(k.c.pressed)
        .border(1.0, t.hair_strong)
        .cursor(Cursor::Pointer)
        .on_press(on_press)
        .child(text(label).font(k.ty.small_medium).color(t.text))
}

