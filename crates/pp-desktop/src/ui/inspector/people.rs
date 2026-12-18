use pp_protocol::types::{
    ConversationId,
    PinItem, PresencePerson,
};
use pp_state::{AppAction, PeopleTab, RoomState};
use rune::{
    Color, Cursor, El, ScrollSpec, TextStyle, Tx, col, el, row, text,
};
use rune_kit::{Kit, TextArea, TextInput};

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketScrollBar, PocketTokens};
use crate::ui::icons;

use super::widgets::{
    compact_icon_action, empty_state, entry_excerpt, icon_primary_button, icon_small_button,
    truncate_chars,
};

// ---------------------------------------------------------------------------
// People Tab (Presence + Chat / Notes / Pins)
// ---------------------------------------------------------------------------

pub(super) fn render_people_tab(
    s: &DesktopState,
    room: Option<&RoomState>,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let Some(room) = room else {
        return empty_state(
            "No active session",
            "Join a session to collaborate via side chat, notes, and pins.",
            k,
            t,
        );
    };
    let cid = room.header.id;

    let action_bar = row()
        .key("people-action-bar")
        .w_full()
        .px(10.0)
        .py(7.0)
        .gap(6.0)
        .items_center()
        .justify_between()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(
            row()
                .gap(5.0)
                .items_center()
                .child(icons::svg(&icons::USERS, 13.0, t.muted))
                .child(
                    text(format!("{} team members", s.app.users.len()))
                        .font(k.ty.small)
                        .color(t.muted),
                ),
        )
        .child(
            row()
                .gap(6.0)
                .items_center()
                .child(icon_primary_button(
                    &icons::PLUS,
                    "Invite",
                    k,
                    t,
                    |st: &mut DesktopState| {
                        st.run_named_action("invite");
                    },
                ))
                .child(icon_small_button(
                    &icons::USERS,
                    "Manage",
                    k,
                    t,
                    |st: &mut DesktopState| {
                        st.run_named_action("people-manage");
                    },
                )),
        );

    let presence_row = render_presence_strip(room, k, t);
    let subtabs = render_people_subtabs(s, room, k, t);

    let sub_body = match s.app.people_tab {
        PeopleTab::Chat => render_people_chat(s, room, cid, k, t),
        PeopleTab::Notes => render_people_notes(s, room, cid, k, t),
        PeopleTab::Pins => render_people_pins(room, cid, k, t),
    };

    col()
        .key("people-tab")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(action_bar)
        .child(presence_row)
        .child(subtabs)
        .child(sub_body)
}

fn render_presence_strip(room: &RoomState, k: &Kit, t: &PocketTokens) -> El {
    let mut pills = row().w_full().gap(6.0).flex_wrap().items_center();

    if !room.presence.is_empty() {
        for person in &room.presence {
            pills = pills.child(presence_pill(person, k, t));
        }
    } else if !room.viewers.is_empty() {
        for viewer in &room.viewers {
            pills = pills.child(
                row()
                    .px(8.0)
                    .py(3.0)
                    .gap(5.0)
                    .items_center()
                    .radius(t.r_pill)
                    .fill(t.card)
                    .border(1.0, t.hair)
                    .fluid()
                    .child(el().size(7.0, 7.0).radius(t.r_pill).fill(t.ok))
                    .child(text(viewer).font(k.ty.small_medium).color(t.text).truncate()),
            );
        }
    } else {
        pills = pills.child(
            text("Only you in this room")
                .font(k.ty.small)
                .color(t.muted),
        );
    }

    let typing_names: Vec<&str> = room
        .presence
        .iter()
        .filter(|p| p.typing.as_deref().is_some_and(|s| !s.is_empty()))
        .map(|p| p.name.as_str())
        .collect();

    let mut strip = col()
        .key("people-presence")
        .w_full()
        .px(10.0)
        .py(8.0)
        .gap(5.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(pills);

    if !typing_names.is_empty() {
        let label = if typing_names.len() == 1 {
            format!("{} is typing…", typing_names[0])
        } else {
            format!("{} are typing…", typing_names.join(", "))
        };
        strip = strip.child(text(label).font(k.ty.small).color(t.link).flow());
    }

    strip
}

fn presence_pill(p: &PresencePerson, k: &Kit, t: &PocketTokens) -> El {
    let away = p.away.unwrap_or(false);
    let dot_color = if away { t.faint } else { t.ok };
    let mut pill = row()
        .key(format!("pres-{}", p.id))
        .px(8.0)
        .py(3.0)
        .gap(5.0)
        .items_center()
        .radius(t.r_pill)
        .fill(t.card)
        .border(1.0, t.hair)
        .fluid()
        .child(el().size(7.0, 7.0).radius(t.r_pill).fill(dot_color))
        .child(
            text(&p.name)
                .font(k.ty.small_medium)
                .color(if away { t.muted } else { t.text })
                .truncate(),
        );

    if away {
        pill = pill.child(text("away").font(k.ty.small).color(t.faint));
    }
    pill
}

fn render_people_subtabs(
    s: &DesktopState,
    room: &RoomState,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let mut bar = row()
        .key("people-subtabs")
        .w_full()
        .px(10.0)
        .py(6.0)
        .gap(6.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair);

    for &tab in PeopleTab::ALL {
        let active = s.app.people_tab == tab;
        let (tab_icon, count) = match tab {
            PeopleTab::Chat => (&icons::CHAT, room.chat.len()),
            PeopleTab::Notes => (&icons::EDIT, 0),
            PeopleTab::Pins => (&icons::PIN, room.pins.len()),
        };
        let mut sub_btn = row()
            .key(format!("people-sub-{}", tab.label()))
            .px(9.0)
            .py(4.5)
            .gap(5.0)
            .items_center()
            .radius(t.r_control)
            .fill(if active {
                t.card_raised
            } else {
                Color::TRANSPARENT
            })
            .border(
                1.0,
                if active {
                    t.hair_strong
                } else {
                    Color::TRANSPARENT
                },
            )
            .hover_fill(if active { t.card_raised } else { k.c.hover })
            .cursor(Cursor::Pointer)
            .hit()
            .on_press(move |st: &mut DesktopState| {
                st.app.people_tab = tab;
                if tab == PeopleTab::Notes {
                    st.sync_notes_editor();
                }
            })
            .child(icons::svg(
                tab_icon,
                12.5,
                if active { t.brand } else { t.muted },
            ))
            .child(
                text(tab.label())
                    .font(k.ty.small_medium)
                    .color(if active { t.text } else { t.muted }),
            );
        if count > 0 {
            sub_btn = sub_btn.child(
                el().px(4.5)
                    .py(0.5)
                    .radius(t.r_pill)
                    .fill(if active { t.brand_soft } else { t.well })
                    .child(
                        text(count.to_string())
                            .font(TextStyle::new(9.5, 620.0).mono().lh(11.0))
                            .color(if active { t.brand } else { t.muted }),
                    ),
            );
        }
        bar = bar.child(sub_btn);
    }

    bar
}

fn render_people_chat(
    s: &DesktopState,
    room: &RoomState,
    cid: ConversationId,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let subtitle = row()
        .key("people-chat-subtitle")
        .w_full()
        .px(12.0)
        .py(6.0)
        .items_center()
        .justify_between()
        .child(
            text("Side chat · Hidden from Pi")
                .font(k.ty.small)
                .color(t.faint),
        );

    let mut messages = col().w_full().px(10.0).py(6.0).gap(8.0);
    if room.chat.is_empty() {
        messages = messages.child(
            col().w_full().py(24.0).center().child(
                text("No side-chat messages yet.")
                    .font(k.ty.small)
                    .color(t.muted),
            ),
        );
    } else {
        for msg in &room.chat {
            let is_me = !s.app.user.id.is_empty() && msg.user_id == s.app.user.id;
            let author_color = if is_me { t.brand } else { t.link };

            let mut bubble = col()
                .key(format!("chat-msg-{}", msg.id))
                .w_full()
                .padding(9.0)
                .gap(4.0)
                .radius(t.r_card)
                .fill(t.card)
                .border(1.0, t.hair)
                .child(
                    row()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .child(
                            text(if msg.name.is_empty() {
                                "Collaborator"
                            } else {
                                &msg.name
                            })
                            .font(k.ty.small_medium)
                            .color(author_color)
                            .truncate(),
                        ),
                );

            if let Some(q) = msg.quote.as_ref() {
                let quote_eid = q.entry_id;
                bubble = bubble.child(
                    col()
                        .key(format!("chat-quote-{}-{quote_eid}", msg.id))
                        .w_full()
                        .min_w(0.0)
                        .px(9.0)
                        .py(6.0)
                        .gap(3.0)
                        .radius(t.r_row)
                        .fill(t.well)
                        .hover_fill(t.card_raised)
                        .border(1.0, t.brand.alpha(0.28))
                        .hover_border(t.brand.alpha(0.55))
                        .cursor(Cursor::Pointer)
                        .hit()
                        .help("Jump to quoted transcript entry")
                        .on_press(move |st: &mut DesktopState| {
                            st.highlighted_entry_id = Some(quote_eid);
                            st.scroll_to_entry_id = Some(quote_eid);
                        })
                        .child(
                            row()
                                .w_full()
                                .gap(5.0)
                                .items_center()
                                .justify_between()
                                .child(
                                    text(format!("Entry #{quote_eid}"))
                                        .font(k.ty.small_medium)
                                        .color(t.brand),
                                )
                                .child(
                                    row()
                                        .gap(3.0)
                                        .items_center()
                                        .child(text("Jump").font(k.ty.small_medium).color(t.brand))
                                        .child(icons::svg(&icons::ARROW_RIGHT, 11.5, t.brand)),
                                ),
                        )
                        .child(
                            col()
                                .w_full()
                                .min_w(0.0)
                                .child(
                                    text(truncate_chars(&q.text, 120))
                                        .font(k.ty.small)
                                        .color(t.muted)
                                        .flow(),
                                ),
                        ),
                );
            }

            bubble = bubble.child(
                col()
                    .w_full()
                    .min_w(0.0)
                    .child(
                        text(&msg.text)
                            .font(k.ty.ui)
                            .color(t.body)
                            .wrap()
                            .selectable(true),
                    ),
            );
            messages = messages.child(bubble);
        }
    }

    let chat_input = TextInput::new(&s.chat_edit)
        .placeholder("Message team (hidden from Pi)…")
        .width(None)
        .on_edit(|st: &mut DesktopState| &mut st.chat_edit)
        .on_submit(move |st: &mut DesktopState, _tx: &mut Tx| {
            send_chat_message(st, cid);
        })
        .build(k);

    let send_btn = row()
        .key("people-chat-send")
        .size(32.0, 32.0)
        .center()
        .radius(t.r_pill)
        .fill(t.brand_fill)
        .hover_fill(t.brand_fill_hover)
        .cursor(Cursor::Pointer)
        .hit()
        .help("Send side-chat message")
        .on_press(move |st: &mut DesktopState| {
            send_chat_message(st, cid);
        })
        .child(icons::svg(&icons::SEND, 14.5, t.brand_fill_ink));

    let input_bar = row()
        .key("people-chat-input")
        .w_full()
        .px(12.0)
        .py(10.0)
        .gap(8.0)
        .items_center()
        .fill(t.panel)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
        .child(el().grow(1.0).min_w(0.0).child(chat_input))
        .child(send_btn);

    let mut body = col()
        .key("people-chat-body")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(subtitle)
        .child(
            col()
                .key("people-chat-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec { stick_bottom: true })
                .child(messages)
                .pocket_scroll_bar(k),
        );

    if let Some((entry_id, ref excerpt)) = s.app.people_quote {
        body = body.child(render_people_quote_strip(entry_id, excerpt, k, t));
    }

    body.child(input_bar)
}

fn render_people_quote_strip(entry_id: u64, excerpt: &str, k: &Kit, t: &PocketTokens) -> El {
    let single_line: String = excerpt.split_whitespace().collect::<Vec<_>>().join(" ");
    let preview = if single_line.is_empty() {
        format!("Entry #{entry_id}")
    } else {
        single_line
    };
    row()
        .key("people-chat-quote-draft")
        .w_full()
        .min_w(0.0)
        .px(12.0)
        .py(6.0)
        .gap(6.0)
        .items_center()
        .fill(t.well)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
        .child(
            text("Discussing")
                .font(k.ty.small_medium)
                .color(t.brand),
        )
        .child(
            text(preview)
                .font(k.ty.small)
                .color(t.muted)
                .truncate()
                .grow(1.0)
                .min_w(0.0),
        )
        .child(compact_icon_action(
            "people-chat-quote-dismiss".to_string(),
            &icons::CLOSE,
            t.muted,
            k.c.hover,
            "Stop quoting",
            k,
            |st: &mut DesktopState| {
                st.app.people_quote = None;
            },
        ))
}

fn send_chat_message(st: &mut DesktopState, cid: ConversationId) {
    let trimmed = st.chat_edit.text.trim().to_string();
    if trimmed.is_empty() {
        return;
    }
    st.chat_edit.clear();
    let quote_entry_id = st.app.people_quote.take().map(|(entry_id, _)| entry_id);
    st.dispatch(AppAction::SendChat {
        id: cid,
        text: trimmed,
        quote_entry_id,
    });
}

fn render_people_notes(
    s: &DesktopState,
    room: &RoomState,
    cid: ConversationId,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let rev = room.notes.as_ref().map_or(0, |n| n.rev);
    let editor_by = room
        .notes
        .as_ref()
        .and_then(|n| n.by.as_deref())
        .filter(|b| !b.is_empty());

    let rev_text = match editor_by {
        Some(who) => format!("rev {rev} · last edited by {who}"),
        None => format!("rev {rev}"),
    };

    let save_btn = icon_primary_button(
        &icons::CHECK,
        "Save notes",
        k,
        t,
        move |st: &mut DesktopState| {
            let text = st.notes_edit.text.clone();
            st.dispatch(AppAction::SaveNotes { id: cid, text, rev });
        },
    );

    let top = row()
        .key("people-notes-bar")
        .w_full()
        .px(10.0)
        .py(8.0)
        .gap(8.0)
        .items_center()
        .justify_between()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(text(rev_text).font(k.ty.small).color(t.muted).truncate())
        .child(save_btn);

    let area = TextArea::new(&s.notes_edit)
        .placeholder("Shared room scratchpad (Markdown)…")
        .width(None)
        .rows(14)
        .return_inserts_newline(true)
        .on_edit(|st: &mut DesktopState| &mut st.notes_edit)
        .on_submit(move |st: &mut DesktopState, _tx: &mut Tx| {
            let text = st.notes_edit.text.clone();
            st.dispatch(AppAction::SaveNotes { id: cid, text, rev });
        })
        .build(k);

    col()
        .key("people-notes-body")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(top)
        .child(
            col()
                .key("people-notes-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .padding(10.0)
                .scroll(ScrollSpec::default())
                .child(area)
                .pocket_scroll_bar(k),
        )
}

fn render_people_pins(room: &RoomState, cid: ConversationId, k: &Kit, t: &PocketTokens) -> El {
    if room.pins.is_empty() {
        return empty_state(
            "No pinned messages",
            "Pin important transcript responses to keep them handy here.",
            k,
            t,
        );
    }

    let mut list = col().w_full().padding(10.0).gap(8.0);
    for (idx, pin) in room.pins.iter().enumerate() {
        list = list.child(render_pin_card(cid, idx, pin, room, k, t));
    }

    col()
        .key("people-pins-scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(list)
        .pocket_scroll_bar(k)
}

fn render_pin_card(
    cid: ConversationId,
    idx: usize,
    pin: &PinItem,
    room: &RoomState,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let (label, excerpt) = if let Some(entry_id) = pin.entry_id {
        let preview = room
            .entries
            .get(&entry_id)
            .map(entry_excerpt)
            .unwrap_or_else(|| format!("Entry #{entry_id}"));
        (format!("Entry #{entry_id}"), preview)
    } else if let Some(chat_id) = pin.chat_id.as_deref() {
        let preview = room
            .chat
            .iter()
            .find(|m| m.id == chat_id)
            .map(|m| truncate_chars(&m.text, 160))
            .unwrap_or_else(|| format!("Chat {chat_id}"));
        ("Side chat".to_string(), preview)
    } else {
        ("Pinned item".to_string(), String::new())
    };

    let by_label = pin
        .by
        .as_deref()
        .filter(|b| !b.is_empty())
        .map(|b| format!("Pinned by {b}"))
        .unwrap_or_else(|| "Pinned".to_string());

    let pin_badge = row()
        .px(7.0)
        .py(2.0)
        .gap(4.0)
        .items_center()
        .radius(t.r_pill)
        .fill(t.brand_soft)
        .fluid()
        .child(icons::svg(&icons::PIN, 11.0, t.brand))
        .child(text(&label).font(k.ty.small_medium).color(t.brand).truncate());

    let mut header = row()
        .w_full()
        .items_center()
        .gap(6.0)
        .child(pin_badge)
        .child(
            text(by_label)
                .font(k.ty.small)
                .color(t.muted)
                .grow(1.0)
                .min_w(0.0)
                .truncate(),
        );

    if let Some(entry_id) = pin.entry_id {
        header = header.child(icon_small_button(
            &icons::CLOSE,
            "Unpin",
            k,
            t,
            move |st: &mut DesktopState| {
                st.dispatch(AppAction::TogglePin { id: cid, entry_id });
            },
        ));
    }

    let mut body_box = col()
        .w_full()
        .min_w(0.0)
        .gap(5.0)
        .child(
            col()
                .w_full()
                .min_w(0.0)
                .child(text(excerpt).font(k.ty.ui).color(t.body).wrap()),
        );

    if let Some(entry_id) = pin.entry_id {
        body_box = body_box
            .child(
                row()
                    .gap(4.0)
                    .items_center()
                    .child(
                        text("Jump to message")
                            .font(k.ty.small_medium)
                            .color(t.link),
                    )
                    .child(icons::svg(&icons::ARROW_RIGHT, 12.0, t.link)),
            )
            .cursor(Cursor::Pointer)
            .hit()
            .on_press(move |st: &mut DesktopState| {
                st.highlighted_entry_id = Some(entry_id);
                st.scroll_to_entry_id = Some(entry_id);
            });
    }

    col()
        .key(format!("pin-card-{idx}"))
        .w_full()
        .padding(10.0)
        .gap(7.0)
        .radius(t.r_card)
        .fill(t.card)
        .border(1.0, t.hair)
        .hover_fill(t.card_raised)
        .hover_border(t.hair_strong)
        .child(header)
        .child(body_box)
}

#[cfg(test)]
mod tests {
    use pp_protocol::types::{
        ClientBlock, ClientEntry, ConversationHeader, SessionListItem,
    };
    use pp_state::{AppAction, InspectorTab, PeopleTab, RoomState};
    use rune::{Env, Runtime};
    use tokio::sync::mpsc as tokio_mpsc;

    use crate::app_state::DesktopState;
    use crate::text_flow::check::assert_no_horizontal_overflow;
    use crate::worker::BackendCommand;

    fn make_state_with_reply(
        entry_id: u64,
        reply_text: &str,
    ) -> (DesktopState, tokio_mpsc::UnboundedReceiver<BackendCommand>) {
        let mut room = RoomState {
            header: ConversationHeader {
                id: 101,
                kind: "session".into(),
                title: "Discuss test".into(),
                cwd: "/tmp/repo".into(),
                ..ConversationHeader::default()
            },
            ..RoomState::default()
        };
        let entry = ClientEntry::Assistant {
            id: entry_id,
            blocks: vec![ClientBlock::Text {
                text: reply_text.into(),
            }],
            stop_reason: Some("stop".into()),
            error: None,
            model: Some("claude-sonnet-4-6".into()),
            provider: None,
            at: Some(1_765_970_000_000),
            partial: None,
        };
        room.order.push(entry_id);
        room.entries.insert(entry_id, entry);

        let (tx, rx) = tokio_mpsc::unbounded_channel();
        let mut st = DesktopState::new(Some(tx), None);
        st.app.user.id = "u-me".into();
        st.app.user.name = "Tester".into();
        st.app.user.role = "owner".into();
        st.app
            .server_meta
            .extra
            .insert("collab".into(), serde_json::json!(2));
        st.app.sessions.push(SessionListItem {
            id: 101,
            title: Some("Discuss test".into()),
            cwd: "/tmp/repo".into(),
            ..SessionListItem::default()
        });
        st.app.rooms.insert(101, room);
        st.app.active_session = Some(101);
        (st, rx)
    }

    fn run_ui(st: DesktopState, viewport: (f32, f32)) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(st, crate::ui::render_root, viewport, Env::new(true, 1.0));
        for step in 0..3 {
            rt.frame(step as f64 * 0.1);
        }
        rt
    }

    fn has_key(rt: &Runtime<DesktopState>, key: &str) -> bool {
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.key.as_deref() == Some(key))
    }

    fn drain_cmds(rx: &mut tokio_mpsc::UnboundedReceiver<BackendCommand>) -> Vec<BackendCommand> {
        let mut out = Vec::new();
        while let Ok(cmd) = rx.try_recv() {
            out.push(cmd);
        }
        out
    }

    #[test]
    fn b107c_p075_discuss_quotes_into_people_chat_not_pi_composer() {
        let (st, mut rx) = make_state_with_reply(7, "Architecture note for discussion");
        let mut rt = run_ui(st, (1280.0, 900.0));

        rt.click("primary-act-7-discuss");
        rt.frame(0.4);
        rt.frame(0.5);

        assert_eq!(rt.state.app.inspector, InspectorTab::People);
        assert_eq!(rt.state.app.people_tab, PeopleTab::Chat);
        assert_eq!(
            rt.state.app.people_quote.as_ref().map(|(id, _)| *id),
            Some(7),
            "P-075: Discuss must store entry 7 in app.people_quote"
        );
        assert!(
            rt.state.app.active_quoted_entry().is_none(),
            "P-075: Discuss must not quote into the Pi composer"
        );
        assert!(
            !has_key(&rt, "composer-quote-strip"),
            "P-075: Pi composer must not show a quote strip after Discuss"
        );
        assert!(
            has_key(&rt, "people-chat-quote-draft"),
            "P-075: People chat composer must show the pending quote strip"
        );
        assert_no_horizontal_overflow(&rt, "people-tab", "P-075 people quote draft");

        rt.state.chat_edit.replace_text("ok");
        rt.frame(0.6);
        rt.click("people-chat-send");
        rt.frame(0.7);
        rt.frame(0.8);

        let cmds = drain_cmds(&mut rx);
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::App(AppAction::SendChat {
                    id: 101,
                    text,
                    quote_entry_id: Some(7),
                }) if text == "ok"
            )),
            "P-075: expected SendChat with quote_entry_id == Some(7), got: {cmds:?}"
        );
        assert!(
            rt.state.app.people_quote.is_none(),
            "P-075: app.people_quote must clear after sending"
        );
        assert!(
            !has_key(&rt, "people-chat-quote-draft"),
            "P-075: People quote strip must clear after sending"
        );
    }

    #[test]
    fn b107c_p075_people_quote_dismiss_clears_and_long_quote_does_not_overflow() {
        let long_reply = "Discuss /home/user/Development/pi-pocket-desktop-polish/crates/pp-desktop/src/ui/a-very-long-unbreakable-segment-for-people-quote-overflow-check-0123456789abcdef";
        let (st, mut rx) = make_state_with_reply(7, long_reply);
        let mut rt = run_ui(st, (900.0, 700.0));

        rt.click("primary-act-7-discuss");
        rt.frame(0.4);
        rt.frame(0.5);

        assert!(has_key(&rt, "people-chat-quote-draft"));
        assert_no_horizontal_overflow(&rt, "people-tab", "P-075 long quote at 900x700");

        rt.click("people-chat-quote-dismiss");
        rt.frame(0.6);
        rt.frame(0.7);

        assert!(
            !has_key(&rt, "people-chat-quote-draft"),
            "P-075: dismiss button must clear the pending People quote"
        );

        rt.state.chat_edit.replace_text("plain follow-up");
        rt.frame(0.8);
        rt.click("people-chat-send");
        rt.frame(0.9);

        let cmds = drain_cmds(&mut rx);
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::App(AppAction::SendChat {
                    id: 101,
                    text,
                    quote_entry_id: None,
                }) if text == "plain follow-up"
            )),
            "P-075: dismissed quote must not be sent, got: {cmds:?}"
        );

        // Switching to another session clears any pending People quote from the previous room.
        rt.click("primary-act-7-discuss");
        rt.frame(1.0);
        assert_eq!(rt.state.app.people_quote.as_ref().map(|(id, _)| *id), Some(7));
        rt.state.dispatch(AppAction::SwitchSession(Some(202)));
        assert!(
            rt.state.app.people_quote.is_none(),
            "P-075: switching sessions must clear people_quote"
        );
    }
}

