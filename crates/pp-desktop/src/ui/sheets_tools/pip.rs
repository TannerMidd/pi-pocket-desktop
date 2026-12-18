use pp_protocol::types::{
    ClientBlock, ClientEntry,
};
use pp_state::{AppAction, RoomState, SendMode};
use rune::{
    El, ScrollSpec, Tx, col,
    el, row, text,
};
use rune_kit::{Kit, ScrollBar, TextInput};

use crate::app_state::DesktopState;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;
use crate::ui::markdown::{plain_md, reply_md};

use super::widgets::{badge_pill, primary_icon_button, secondary_icon_button, danger_icon_button};

// ---------------------------------------------------------------------------
// 10. Docked PiP Meta-Assistant Inspector Panel
// ---------------------------------------------------------------------------

pub fn render_pip_inspector(s: &DesktopState, k: &Kit) -> El {
    let t = k.ext::<PocketTokens>();
    let status = s.app.pip_status.as_ref();
    let pip_id = status.map(|p| p.id);
    let pip_busy =
        status.is_some_and(|p| p.busy) || s.app.pip_room.as_ref().is_some_and(RoomState::is_busy);

    let (dot_color, state_label, state_fg, state_bg) = if pip_busy {
        (t.brand, "Working", t.brand, t.brand_soft)
    } else if pip_id.is_some() {
        (t.ok, "Ready", t.ok, t.ok_soft)
    } else {
        (t.faint, "Offline", t.muted, t.card_raised)
    };

    let mut status_bar = row()
        .key("pip-status-bar")
        .w_full()
        .px(10.0)
        .py(8.0)
        .gap(8.0)
        .items_center()
        .fill(t.card)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(icons::svg(&icons::PIP, 14.5, dot_color))
        .child(
            text("PiP Meta-Assistant")
                .font(k.ty.ui_medium)
                .color(t.text)
                .grow(1.0)
                .min_w(0.0)
                .truncate(),
        )
        .child(badge_pill(state_label, state_fg, state_bg, k, &t));

    if let Some(id) = pip_id {
        if pip_busy {
            status_bar = status_bar.child(danger_icon_button(
                "pip-stop-btn",
                &icons::STOP,
                12.5,
                "Stop",
                k,
                &t,
                move |st| {
                    st.dispatch(AppAction::Abort(id));
                },
            ));
        }
    } else {
        status_bar = status_bar.child(secondary_icon_button(
            "pip-start-btn",
            &icons::SPARKLE,
            13.0,
            "Start",
            k,
            &t,
            |st| {
                st.dispatch(AppAction::TogglePip(true));
            },
        ));
    }

    // Conversation feed from `s.app.pip_room` (bounded scroll)
    let mut feed_inner = col().w_full().padding(10.0).gap(10.0);
    if let Some(pip_room) = s.app.pip_room.as_ref() {
        let entries = pip_room.ordered_entries();
        if entries.is_empty() && pip_room.live_blocks.is_empty() {
            feed_inner = feed_inner.child(
                col().w_full().min_w(0.0).py(32.0).center().child(
                    col().w_full().min_w(0.0).child(
                        text("Ask PiP to coordinate sessions, inspect extensions, or answer meta-questions.")
                            .font(k.ty.small)
                            .color(t.muted)
                            .wrap(),
                    ),
                ),
            );
        } else {
            for entry in entries {
                if let Some(item_el) = render_pip_entry(entry, k, &t) {
                    feed_inner = feed_inner.child(item_el);
                }
            }
            for (b_idx, blk) in pip_room.live_blocks.iter().enumerate() {
                if let ClientBlock::Text { text: txt } = blk
                    && !txt.trim().is_empty()
                {
                    let md = reply_md(txt, s, None, k)
                        .streaming(true)
                        .key(format!("pip-live-{b_idx}"))
                        .selectable(true)
                        .wrap_anywhere(true)
                        .build(k);
                    feed_inner = feed_inner.child(
                        col()
                            .key(format!("pip-live-box-{b_idx}"))
                            .w_full()
                            .min_w(0.0)
                            .padding(8.0)
                            .radius(t.r_row)
                            .fill(t.card)
                            .border(1.0, t.brand.alpha(0.35))
                            .child(md),
                    );
                }
            }
        }
    } else {
        feed_inner = feed_inner.child(
            col().w_full().py(36.0).center().gap(8.0).child(
                col().w_full().min_w(0.0).child(
                    text(
                        "PiP is your cross-session meta-assistant. Send a question below to begin.",
                    )
                    .font(k.ty.small)
                    .color(t.muted)
                    .wrap(),
                ),
            ),
        );
    }

    let feed_scroll = col()
        .key("pip-feed-scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(feed_inner)
        .scroll_bar(k);

    // Bottom composer
    let pip_input = TextInput::new(&s.pip_edit)
        .placeholder("Ask PiP anything…")
        .width(None)
        .on_edit(|st: &mut DesktopState| &mut st.pip_edit)
        .on_submit(|st: &mut DesktopState, _tx: &mut Tx| {
            submit_pip_prompt(st);
        })
        .build(k);

    let ask_btn = primary_icon_button("pip-ask-btn", &icons::SEND, 13.0, "Ask PiP", k, &t, |st| {
        submit_pip_prompt(st);
    });

    let composer = row()
        .key("pip-composer")
        .w_full()
        .padding(10.0)
        .gap(8.0)
        .items_center()
        .fill(t.card)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
        .child(
            el().key("pip-input-slot")
                .grow(1.0)
                .min_w(0.0)
                .child(pip_input),
        )
        .child(ask_btn);

    col()
        .key("pip-inspector")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(status_bar)
        .child(feed_scroll)
        .child(composer)
}

fn submit_pip_prompt(st: &mut DesktopState) {
    let prompt = st.pip_edit.text.trim().to_string();
    if prompt.is_empty() {
        return;
    }
    if let Some(pip_id) = st.app.pip_status.as_ref().map(|p| p.id) {
        st.pip_edit.clear();
        st.dispatch(AppAction::Submit {
            id: pip_id,
            text: prompt,
            mode: SendMode::Steer,
        });
    } else {
        st.dispatch(AppAction::TogglePip(true));
        st.app.push_notice(
            "info",
            "Starting PiP assistant… try sending again in a moment.",
        );
    }
}

fn render_pip_entry(entry: &ClientEntry, k: &Kit, t: &PocketTokens) -> Option<El> {
    match entry {
        ClientEntry::User { id, text: msg, .. } => Some(
            col()
                .key(format!("pip-u-{id}"))
                .w_full()
                .min_w(0.0)
                .px(10.0)
                .py(8.0)
                .gap(3.0)
                .radius(t.r_row)
                .fill(t.card_raised)
                .border(1.0, t.hair)
                .child(text("You").font(k.ty.small_medium).color(t.brand))
                .child(
                    col()
                        .w_full()
                        .min_w(0.0)
                        .child(text(msg).font(k.ty.ui).color(t.text).wrap()),
                ),
        ),
        ClientEntry::Assistant {
            id, blocks, error, ..
        } => {
            let mut card = col()
                .key(format!("pip-a-{id}"))
                .w_full()
                .min_w(0.0)
                .px(10.0)
                .py(8.0)
                .gap(6.0)
                .radius(t.r_row)
                .fill(t.card)
                .border(1.0, t.hair)
                .child(text("PiP").font(k.ty.small_medium).color(t.spark));

            let mut had_content = false;
            for (idx, blk) in blocks.iter().enumerate() {
                match blk {
                    ClientBlock::Text { text: txt } if !txt.trim().is_empty() => {
                        had_content = true;
                        let md = plain_md(txt.trim(), k)
                            .key(format!("pip-md-{id}-{idx}"))
                            .selectable(true)
                            .wrap_anywhere(true)
                            .build(k);
                        card = card.child(md);
                    }
                    ClientBlock::ToolCall { name, .. } => {
                        had_content = true;
                        card = card.child(badge_pill(
                            &format!("tool: {name}"),
                            t.muted,
                            t.card_raised,
                            k,
                            t,
                        ));
                    }
                    _ => {}
                }
            }

            if let Some(err_txt) = error
                && !err_txt.trim().is_empty()
            {
                had_content = true;
                card = card.child(
                    col()
                        .w_full()
                        .min_w(0.0)
                        .child(text(err_txt).font(k.ty.small).color(t.err).wrap()),
                );
            }

            had_content.then_some(card)
        }
        ClientEntry::Note { id, text: msg, .. } | ClientEntry::TurnNote { id, text: msg, .. }
            if !msg.trim().is_empty() =>
        {
            Some(
                col()
                    .key(format!("pip-note-{id}"))
                    .w_full()
                    .min_w(0.0)
                    .px(8.0)
                    .py(4.0)
                    .child(text(msg).font(k.ty.small).color(t.muted).wrap()),
            )
        }
        _ => None,
    }
}

