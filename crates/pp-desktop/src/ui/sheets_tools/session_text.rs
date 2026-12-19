use pp_state::{ActiveModal, AppAction};
use rune::{
    El, Tx, col, row, text,
};
use rune_kit::{Kit, TextArea};

use crate::app_state::DesktopState;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;
use crate::ui::sheets_settings::widgets::{primary_icon_btn, secondary_btn};

use super::widgets::{empty_modal_body, modal_header};

// ---------------------------------------------------------------------------
// 7. Multiline Session Text Modal (Instructions / CompactCustom / ResetHandoff)
// ---------------------------------------------------------------------------

pub fn render_session_text_modal(s: &DesktopState, kind: ActiveModal, k: &Kit) -> El {
    let t = k.ext::<PocketTokens>();
    let Some(cid) = s.app.active_session else {
        return col()
            .key("session-text-modal-empty")
            .w_full()
            .child(modal_header(&icons::SLIDERS, "Session Action", None, k, &t))
            .child(empty_modal_body(
                "No active session",
                "Open a session first to run this action.",
                k,
                &t,
            ));
    };

    let room_title = s
        .app
        .active_room()
        .map(|r| r.display_title().to_string())
        .unwrap_or_else(|| format!("Session #{cid}"));

    let (header_icon, title, subtitle, placeholder, cta_label, area) = match kind {
        ActiveModal::SessionInstructions => {
            let area = TextArea::new(&s.instructions_edit)
                .placeholder(
                    "Persistent instructions appended to Pi's system prompt for this session…",
                )
                .width(None)
                .rows(10)
                .return_inserts_newline(true)
                .autofocus()
                .on_edit(|st: &mut DesktopState| &mut st.instructions_edit)
                .on_submit(move |st: &mut DesktopState, _tx: &mut Tx| {
                    let text = st.instructions_edit.text.clone();
                    st.app.active_modal = None;
                    st.dispatch(AppAction::SetInstructions { id: cid, text });
                })
                .build(k);
            (
                &icons::EDIT,
                "Session Instructions",
                format!("{room_title} · Saved to session config"),
                "Instructions",
                "Save Instructions",
                area,
            )
        }
        ActiveModal::CompactCustom => {
            let area = TextArea::new(&s.compact_instructions_edit)
                .placeholder("Optional focus instructions (e.g. preserve API contracts, error traces, and TODOs)…")
                .width(None)
                .rows(8)
                .return_inserts_newline(true)
                .autofocus()
                .on_edit(|st: &mut DesktopState| &mut st.compact_instructions_edit)
                .on_submit(move |st: &mut DesktopState, _tx: &mut Tx| {
                    let raw = st.compact_instructions_edit.text.trim().to_string();
                    st.app.active_modal = None;
                    st.dispatch(AppAction::CompactWithInstructions {
                        id: cid,
                        instructions: (!raw.is_empty()).then_some(raw),
                    });
                })
                .build(k);
            (
                &icons::COMPACT,
                "Compact with Instructions",
                format!("{room_title} · Guide what stays in context"),
                "Compaction focus",
                "Compact Context",
                area,
            )
        }
        ActiveModal::ResetHandoff => {
            let area = TextArea::new(&s.reset_handoff_edit)
                .placeholder("Optional handoff note carried into the fresh context window…")
                .width(None)
                .rows(8)
                .return_inserts_newline(true)
                .autofocus()
                .on_edit(|st: &mut DesktopState| &mut st.reset_handoff_edit)
                .on_submit(move |st: &mut DesktopState, _tx: &mut Tx| {
                    let raw = st.reset_handoff_edit.text.trim().to_string();
                    st.app.active_modal = None;
                    st.dispatch(AppAction::ResetWithNote {
                        id: cid,
                        note: (!raw.is_empty()).then_some(raw),
                    });
                })
                .build(k);
            (
                &icons::FORK,
                "New Context with Handoff",
                format!("{room_title} · Start a fresh context window"),
                "Handoff note",
                "Start Fresh Context",
                area,
            )
        }
        _ => {
            return col()
                .key("session-text-modal-fallback")
                .w_full()
                .child(modal_header(&icons::SLIDERS, "Session", None, k, &t));
        }
    };

    let cancel_btn = secondary_btn("sess-txt-cancel", "Cancel", k, &t, |st| {
        st.app.active_modal = None;
    });

    let submit_btn = primary_icon_btn(
        "sess-txt-submit",
        &icons::CHECK,
        13.0,
        cta_label,
        k,
        &t,
        move |st| match kind {
            ActiveModal::SessionInstructions => {
                let text = st.instructions_edit.text.clone();
                st.app.active_modal = None;
                st.dispatch(AppAction::SetInstructions { id: cid, text });
            }
            ActiveModal::CompactCustom => {
                let raw = st.compact_instructions_edit.text.trim().to_string();
                st.app.active_modal = None;
                st.dispatch(AppAction::CompactWithInstructions {
                    id: cid,
                    instructions: (!raw.is_empty()).then_some(raw),
                });
            }
            ActiveModal::ResetHandoff => {
                let raw = st.reset_handoff_edit.text.trim().to_string();
                st.app.active_modal = None;
                st.dispatch(AppAction::ResetWithNote {
                    id: cid,
                    note: (!raw.is_empty()).then_some(raw),
                });
            }
            _ => {
                st.app.active_modal = None;
            }
        },
    );

    col()
        .key("session-text-modal-card")
        .w_full()
        .min_h(0.0)
        .child(modal_header(header_icon, title, Some(&subtitle), k, &t))
        .child(
            col()
                .w_full()
                .shrink()
                .min_h(0.0)
                .padding(16.0)
                .gap(8.0)
                .child(text(placeholder).font(k.ty.small_medium).color(t.muted))
                .child(area),
        )
        .child(
            row()
                .w_full()
                .px(16.0)
                .py(11.0)
                .gap(8.0)
                .items_center()
                .justify_between()
                .fill(t.card)
                .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
                .child(
                    text(format!(
                        "{} to submit · Esc to cancel",
                        icons::mod_chord("Enter")
                    ))
                    .font(k.ty.small)
                    .color(t.faint),
                )
                .child(
                    row()
                        .gap(8.0)
                        .items_center()
                        .child(cancel_btn)
                        .child(submit_btn),
                ),
        )
}

