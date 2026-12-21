use pp_protocol::types::{
    ConversationId,
    PinItem, PresencePerson,
};
use pp_state::{AppAction, PeopleTab, RoomState};
use rune::{
    Color, El, ScrollSpec, TextStyle, Tx, col, el, row, text,
};
use rune_kit::{Kit, TextArea, TextInput};

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketScrollBar, PocketTokens};
use crate::ui::icons;
use crate::ui::sheets_settings::widgets::sheet_button;
use crate::ui::tab_list::{TabNav, tab_list};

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
                .child(icons::svg(&icons::USERS, 13.0, t.muted).a11y_hidden())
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

    let pills_scroll = col()
        .key("people-presence-scroll")
        .w_full()
        .min_w(0.0)
        .max_h(120.0)
        .scroll(ScrollSpec::default())
        .child(pills)
        .pocket_scroll_bar(k);

    let mut strip = col()
        .key("people-presence")
        .w_full()
        .px(10.0)
        .py(8.0)
        .gap(5.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(pills_scroll);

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
    let nav = TabNav::new(
        PeopleTab::ALL
            .iter()
            .map(|tab| format!("people-sub-{}", tab.label())),
    );
    let mut bar = tab_list(
        row()
            .key("people-subtabs")
            .w_full()
            .px(10.0)
            .py(6.0)
            .gap(6.0)
            .items_center()
            .border_sides([0.0, 0.0, 1.0, 0.0], t.hair),
        "People sections",
    );

    for (index, &tab) in PeopleTab::ALL.iter().enumerate() {
        let active = s.app.people_tab == tab;
        let (tab_icon, count) = match tab {
            PeopleTab::Chat => (&icons::CHAT, room.chat.len()),
            PeopleTab::Notes => (&icons::EDIT, 0),
            PeopleTab::Pins => (&icons::PIN, room.pins.len()),
        };
        let name = if count > 0 {
            format!("{} {count}", tab.label())
        } else {
            tab.label().to_string()
        };
        let mut sub_btn = row()
            .key(format!("people-sub-{}", tab.label()))
            .min_w(24.0)
            .min_h(24.0)
            .px(9.0)
            .py(4.5)
            .gap(5.0)
            .items_center()
            .justify_center()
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
            .child(
                icons::svg(
                    tab_icon,
                    12.5,
                    if active { t.brand } else { t.muted },
                )
                .a11y_hidden(),
            )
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
        let sub_btn = nav.tab(index, sub_btn, name, active, k, move |st: &mut DesktopState| {
            st.app.people_tab = tab;
            if tab == PeopleTab::Notes {
                st.sync_notes_editor();
            }
        });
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
                let quote_excerpt = truncate_chars(&q.text, 120);
                let quote_body = col()
                    .key(format!("chat-quote-{}-{quote_eid}", msg.id))
                    .w_full()
                    .min_w(0.0)
                    .min_h(24.0)
                    .px(9.0)
                    .py(6.0)
                    .gap(3.0)
                    .radius(t.r_row)
                    .fill(t.well)
                    .hover_fill(t.card_raised)
                    .border(1.0, t.brand.alpha(0.28))
                    .hover_border(t.brand.alpha(0.55))
                    .help("Jump to quoted transcript entry")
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
                                    .a11y_hidden()
                                    .child(text("Jump").font(k.ty.small_medium).color(t.brand))
                                    .child(
                                        icons::svg(&icons::ARROW_RIGHT, 11.5, t.brand)
                                            .a11y_hidden(),
                                    ),
                            ),
                    )
                    .child(
                        col()
                            .w_full()
                            .min_w(0.0)
                            .a11y_hidden()
                            .child(
                                text(quote_excerpt.clone())
                                    .font(k.ty.small)
                                    .color(t.muted)
                                    .flow(),
                            ),
                    );
                let mut quote_btn = sheet_button(
                    quote_body,
                    format!("Entry #{quote_eid}, jump to quoted entry"),
                    false,
                    k,
                    move |st: &mut DesktopState| {
                        st.highlighted_entry_id = Some(quote_eid);
                        st.scroll_to_entry_id = Some(quote_eid);
                    },
                );
                if !quote_excerpt.is_empty() {
                    quote_btn = quote_btn.description(quote_excerpt);
                }
                bubble = bubble.child(quote_btn);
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
        .text_style(crate::ui::controls::editor_style(k.ty.ui_compact))
        .height(28.0)
        .placeholder("Message team (hidden from Pi)…")
        .width(None)
        .on_edit(|st: &mut DesktopState| &mut st.chat_edit)
        .on_submit(move |st: &mut DesktopState, _tx: &mut Tx| {
            send_chat_message(st, cid);
        })
        .build(k);

    let send_btn = sheet_button(
        row()
            .key("people-chat-send")
            .size(32.0, 32.0)
            .center()
            .radius(t.r_pill)
            .fill(t.brand_fill)
            .hover_fill(t.brand_fill_hover)
            .help("Send side-chat message")
            .child(icons::svg(&icons::SEND, 14.5, t.brand_fill_ink).a11y_hidden()),
        "Send side-chat message",
        false,
        k,
        move |st: &mut DesktopState| {
            send_chat_message(st, cid);
        },
    );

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
                .min_h(80.0)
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
    let draft = s.notes_drafts.get(&cid);
    let editing = draft.is_some();
    let changed_meanwhile = draft.is_some_and(|d| d.base != rev);
    let saving = s.notes_saving.as_ref().is_some_and(|(id, _)| *id == cid);
    let editor_by = room
        .notes
        .as_ref()
        .and_then(|n| n.by.as_deref())
        .filter(|b| !b.is_empty());
    let saved_by = editor_by
        .map(|b| {
            s.app
                .users
                .iter()
                .find(|u| u.id == b)
                .map(|u| u.name.clone())
                .unwrap_or_else(|| b.to_string())
        })
        .unwrap_or_else(|| "Someone".to_string());

    let rev_text = match editor_by {
        Some(who) => format!("rev {rev} · last edited by {who}"),
        None => format!("rev {rev}"),
    };
    let status_text = if editing {
        format!("{rev_text} · unsaved changes")
    } else {
        rev_text
    };

    let save_disabled = !editing || saving || changed_meanwhile;
    let save_label = if saving { "Saving…" } else { "Save notes" };
    let save_btn = notes_chip_button(
        "people-notes-save",
        save_label,
        true,
        save_disabled,
        k,
        t,
        move |st: &mut DesktopState| st.save_notes_draft(cid),
    );

    let mut actions = row()
        .gap(6.0)
        .items_center();
    if editing {
        actions = actions.child(notes_chip_button(
            "people-notes-cancel",
            "Cancel",
            false,
            saving,
            k,
            t,
            move |st: &mut DesktopState| st.discard_notes_draft(cid),
        ));
    }
    actions = actions.child(save_btn);

    let top = row()
        .key("people-notes-bar")
        .w_full()
        .px(10.0)
        .py(8.0)
        .gap(8.0)
        .items_center()
        .justify_between()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(text(status_text).font(k.ty.small).color(t.muted).truncate())
        .child(actions);

    let area = TextArea::new(&s.notes_edit)
        .placeholder("Shared room scratchpad (Markdown)…")
        .width(None)
        .rows(14)
        .return_inserts_newline(true)
        .on_edit(|st: &mut DesktopState| &mut st.notes_edit)
        .on_change(move |st: &mut DesktopState, _tx: &mut Tx| {
            st.record_notes_edit(cid);
        })
        .on_submit(move |st: &mut DesktopState, _tx: &mut Tx| {
            st.save_notes_draft(cid);
        })
        .build(k);

    let mut body = col()
        .key("people-notes-body")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(top);

    if changed_meanwhile {
        let conflict = row()
            .key("people-notes-conflict")
            .w_full()
            .px(10.0)
            .py(7.0)
            .gap(8.0)
            .items_center()
            .justify_between()
            .fill(t.warn_soft)
            .border_sides([0.0, 0.0, 1.0, 0.0], t.warn.alpha(0.35))
            .child(
                text(format!(
                    "{saved_by} saved the notes while you were editing."
                ))
                .font(k.ty.small)
                .color(t.text)
                .grow(1.0)
                .min_w(0.0)
                .flow(),
            )
            .child(
                row()
                    .gap(6.0)
                    .items_center()
                    .child(notes_chip_button(
                        "people-notes-use-theirs",
                        "Use theirs",
                        false,
                        saving,
                        k,
                        t,
                        move |st: &mut DesktopState| st.discard_notes_draft(cid),
                    ))
                    .child(notes_chip_button(
                        "people-notes-keep-mine",
                        "Keep mine",
                        true,
                        saving,
                        k,
                        t,
                        move |st: &mut DesktopState| st.keep_my_notes(cid),
                    )),
            );
        body = body.child(conflict);
    }

    body.child(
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

fn notes_chip_button(
    key: &str,
    label: &str,
    primary: bool,
    disabled: bool,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let body = row()
        .key(key.to_string())
        .px(9.0)
        .py(4.0)
        .min_w(24.0)
        .min_h(24.0)
        .items_center()
        .radius(t.r_control)
        .fill(if primary { t.brand_fill } else { t.card })
        .border(1.0, if primary { t.brand_fill } else { t.hair_strong })
        .child(
            text(label)
                .font(k.ty.small_medium)
                .color(if primary { t.brand_fill_ink } else { t.text }),
        );
    sheet_button(body, label, disabled, k, on_press)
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
        .child(icons::svg(&icons::PIN, 11.0, t.brand).a11y_hidden())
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

    let body_box = if let Some(entry_id) = pin.entry_id {
        let jump_body = col()
            .key(format!("people-pin-jump-{idx}-{entry_id}"))
            .w_full()
            .min_w(0.0)
            .min_h(24.0)
            .gap(5.0)
            .radius(t.r_row)
            .child(
                col()
                    .w_full()
                    .min_w(0.0)
                    .a11y_hidden()
                    .child(text(excerpt.clone()).font(k.ty.ui).color(t.body).wrap()),
            )
            .child(
                row()
                    .gap(4.0)
                    .items_center()
                    .child(
                        text("Jump to message")
                            .font(k.ty.small_medium)
                            .color(t.link),
                    )
                    .child(icons::svg(&icons::ARROW_RIGHT, 12.0, t.link).a11y_hidden()),
            );
        let mut jump_btn = sheet_button(
            jump_body,
            format!("Jump to message, Entry #{entry_id}"),
            false,
            k,
            move |st: &mut DesktopState| {
                st.highlighted_entry_id = Some(entry_id);
                st.scroll_to_entry_id = Some(entry_id);
            },
        );
        if !excerpt.is_empty() {
            jump_btn = jump_btn.description(excerpt);
        }
        jump_btn
    } else {
        col()
            .w_full()
            .min_w(0.0)
            .gap(5.0)
            .child(
                col()
                    .w_full()
                    .min_w(0.0)
                    .child(text(excerpt).font(k.ty.ui).color(t.body).wrap()),
            )
    };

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

    fn a11y8_color_close(a: rune::Color, b: rune::Color) -> bool {
        (a.r - b.r).abs() < 0.02
            && (a.g - b.g).abs() < 0.02
            && (a.b - b.b).abs() < 0.02
            && (a.a - b.a).abs() < 0.02
    }

    fn a11y8_has_kit_focus_ring(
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
                    offset,
                    color,
                    ..
                } if (*width - 2.0).abs() < 0.05
                    && (*offset - 2.0).abs() < 0.05
                    && a11y8_color_close(*color, ring_color)
            )
        })
    }

    fn a11y8_tab_to(
        rt: &mut Runtime<DesktopState>,
        target_key: &str,
        clock: &mut f64,
        ring_color: rune::Color,
        forbidden: &[&str],
    ) -> usize {
        let mut seen = Vec::new();
        for step in 1..=400 {
            rt.key(rune::KeyEvent {
                key: rune::Key::Tab,
                mods: rune::Mods::NONE,
            });
            *clock += 0.05;
            rt.frame(*clock);
            if let Some(k) = rt.presented_focus_key().map(str::to_string) {
                assert!(
                    !forbidden.contains(&k.as_str()),
                    "A11Y-8: Tab stopped on forbidden key `{k}` at step {step}"
                );
                if k == target_key {
                    *clock += 0.05;
                    assert!(
                        a11y8_has_kit_focus_ring(rt, *clock, ring_color),
                        "A11Y-8: focused `{target_key}` must paint the kit focus ring"
                    );
                    eprintln!("A11Y-8 tab_to `{target_key}` reached in {step} presses");
                    return step;
                }
                seen.push(k);
            }
        }
        panic!(
            "A11Y-8: Tab did not reach `{target_key}` within 400 presses; visited {} keys: {:?}",
            seen.len(),
            seen
        );
    }

    fn a11y8_press_key(rt: &mut Runtime<DesktopState>, key: rune::Key, clock: &mut f64) {
        rt.key(rune::KeyEvent {
            key,
            mods: rune::Mods::NONE,
        });
        *clock += 0.05;
        rt.frame(*clock);
    }

    #[inline(never)]
    fn a11y8_check_people_controls() {
        let (tx, mut rx) = tokio_mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.app.server_url = "https://pocket.example.test".into();
        st.app.connection = pp_state::ConnectionStatus::Connected {
            url: st.app.server_url.clone(),
        };
        st.app.user.id = "u-me".into();
        st.app.user.role = "owner".into();
        st.open_inspector(InspectorTab::People);
        let cid = st.app.active_session.expect("active session");
        if let Some(room) = st.app.rooms.get_mut(&cid) {
            if !room.chat.iter().any(|m| m.quote.is_some()) {
                room.chat.push(pp_protocol::types::ChatMessage {
                    id: "c-a11y8".into(),
                    user_id: "u-alex".into(),
                    name: "Alex".into(),
                    text: "Check the quoted entry".into(),
                    at: 1_765_970_010_000,
                    kind: None,
                    mentions: None,
                    quote: Some(pp_protocol::types::ChatQuote {
                        entry_id: 7,
                        text: "Quoted transcript excerpt".into(),
                    }),
                });
            }
            if room.pins.is_empty() {
                room.pins.push(pp_protocol::types::PinItem {
                    entry_id: Some(7),
                    chat_id: None,
                    by: Some("Alex".into()),
                    at: Some(1_765_970_010_000),
                });
            }
        }
        let ring_color = crate::theme_kit::build_kit_cached_for_state(&st).c.border_focus;
        let mut rt = run_ui(st, (1280.0, 800.0));
        let mut clock = 1.0;

        assert_no_horizontal_overflow(&rt, "people-tab", "A11Y-8 people tab");

        let all = rt.elements();
        let find = |key: &str| {
            all.iter()
                .find(|e| !e.exiting && e.key.as_deref() == Some(key))
                .unwrap_or_else(|| panic!("A11Y-8: missing element `{key}`"))
                .clone()
        };

        // People sub-tabs form a keyboard tablist with 24pt tabs.
        let subtabs = find("people-subtabs");
        assert_eq!(
            subtabs.role, "tablist",
            "A11Y-8: people-subtabs must have role tablist, got {:?}",
            subtabs.role
        );
        for (key, visible_prefix) in [
            ("people-sub-Chat", "Chat"),
            ("people-sub-Notes", "Notes"),
            ("people-sub-Pins", "Pins"),
        ] {
            let el = find(key);
            assert_eq!(el.role, "tab", "A11Y-8: `{key}` must have role tab");
            assert!(el.focusable, "A11Y-8: `{key}` must be a Tab stop");
            assert!(
                el.target[2] >= 24.0 && el.target[3] >= 24.0,
                "A11Y-8: `{key}` must be >= 24x24 pt, got {:.1}x{:.1}",
                el.target[2],
                el.target[3]
            );
            let name = el.accessible_name.or(el.label).unwrap_or_default();
            assert!(
                name.starts_with(visible_prefix),
                "A11Y-8: `{key}` accessible name {name:?} must start with {visible_prefix:?}"
            );
        }

        // Quote jump card and Send button are focusable 24pt keyboard buttons.
        let quote_key = all
            .iter()
            .find(|e| !e.exiting && e.key.as_deref().is_some_and(|k| k.starts_with("chat-quote-")))
            .expect("A11Y-8: expected a chat-quote-* element")
            .key
            .clone()
            .unwrap();
        let quote_el = find(&quote_key);
        assert_eq!(quote_el.role, "button", "A11Y-8: `{quote_key}` must be a button");
        assert!(quote_el.focusable, "A11Y-8: `{quote_key}` must be a Tab stop");
        assert!(
            quote_el.target[2] >= 24.0 && quote_el.target[3] >= 24.0,
            "A11Y-8: `{quote_key}` must be >= 24x24 pt"
        );
        let quote_name = quote_el.accessible_name.or(quote_el.label).unwrap_or_default();
        assert!(
            quote_name.starts_with("Entry #"),
            "A11Y-8: `{quote_key}` name {quote_name:?} must start with visible `Entry #`"
        );

        let send_el = find("people-chat-send");
        assert_eq!(send_el.role, "button", "A11Y-8: people-chat-send must be a button");
        assert!(send_el.focusable, "A11Y-8: people-chat-send must be a Tab stop");
        assert!(
            send_el.target[2] >= 24.0 && send_el.target[3] >= 24.0,
            "A11Y-8: people-chat-send must be >= 24x24 pt"
        );
        let send_name = send_el.accessible_name.or(send_el.label).unwrap_or_default();
        assert!(
            !send_name.is_empty(),
            "A11Y-8: people-chat-send must have an accessible name"
        );

        // Tab to people-sub-Chat, navigate with Right/Home, activate with Return/Space.
        a11y8_tab_to(&mut rt, "people-sub-Chat", &mut clock, ring_color, &[]);
        a11y8_press_key(&mut rt, rune::Key::Right, &mut clock);
        assert_eq!(
            rt.presented_focus_key(),
            Some("people-sub-Notes"),
            "A11Y-8: Right arrow must move focus from Chat to Notes tab"
        );
        a11y8_press_key(&mut rt, rune::Key::Enter, &mut clock);
        assert_eq!(
            rt.state.app.people_tab,
            PeopleTab::Notes,
            "A11Y-8: Return on Notes tab must switch to Notes"
        );
        a11y8_press_key(&mut rt, rune::Key::Right, &mut clock);
        assert_eq!(
            rt.presented_focus_key(),
            Some("people-sub-Pins"),
            "A11Y-8: Right arrow must move focus from Notes to Pins tab"
        );
        a11y8_press_key(&mut rt, rune::Key::Text(" ".into()), &mut clock);
        assert_eq!(
            rt.state.app.people_tab,
            PeopleTab::Pins,
            "A11Y-8: Space on Pins tab must switch to Pins"
        );

        // Verify pin jump button is focusable and activates with Return.
        let pin_jump_key = rt
            .elements()
            .into_iter()
            .find(|e| {
                !e.exiting
                    && e.key
                        .as_deref()
                        .is_some_and(|k| k.starts_with("people-pin-jump-"))
            })
            .expect("A11Y-8: expected people-pin-jump-* button on Pins tab")
            .key
            .unwrap();
        a11y8_tab_to(&mut rt, &pin_jump_key, &mut clock, ring_color, &[]);
        a11y8_press_key(&mut rt, rune::Key::Enter, &mut clock);
        assert!(
            rt.state.highlighted_entry_id.is_some(),
            "A11Y-8: Return on `{pin_jump_key}` must jump to pinned entry"
        );

        // Return to Chat tab, activate quote jump with Return and send button with Space.
        a11y8_tab_to(&mut rt, "people-sub-Pins", &mut clock, ring_color, &[]);
        a11y8_press_key(&mut rt, rune::Key::Home, &mut clock);
        assert_eq!(
            rt.presented_focus_key(),
            Some("people-sub-Chat"),
            "A11Y-8: Home must jump back to people-sub-Chat"
        );
        a11y8_press_key(&mut rt, rune::Key::Enter, &mut clock);
        assert_eq!(rt.state.app.people_tab, PeopleTab::Chat);

        rt.state.highlighted_entry_id = None;
        rt.state.scroll_to_entry_id = None;
        a11y8_tab_to(&mut rt, &quote_key, &mut clock, ring_color, &[]);
        a11y8_press_key(&mut rt, rune::Key::Enter, &mut clock);
        assert!(
            rt.state.highlighted_entry_id.is_some() && rt.state.scroll_to_entry_id.is_some(),
            "A11Y-8: Return on `{quote_key}` must highlight and scroll to quoted entry"
        );

        rt.state.chat_edit.replace_text("keyboard side chat");
        clock += 0.05;
        rt.frame(clock);
        a11y8_tab_to(&mut rt, "people-chat-send", &mut clock, ring_color, &[]);
        a11y8_press_key(&mut rt, rune::Key::Text(" ".into()), &mut clock);
        let cmds = drain_cmds(&mut rx);
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::App(AppAction::SendChat { text, .. })
                    if text == "keyboard side chat"
            )),
            "A11Y-8: Space on people-chat-send must dispatch SendChat, got {cmds:?}"
        );

        let counts = crate::ui::a11y_budget_tests::measure_prefixes(
            crate::ui::a11y_budget_tests::View::InspectorPeople,
            (1280.0, 800.0),
            &["people-", "chat-quote-"],
        );
        assert_eq!(
            counts,
            crate::ui::a11y_budget_tests::Counts::default(),
            "A11Y-8: InspectorPeople must have zero a11y issues on people-/chat-quote- keys"
        );
    }

    #[inline(never)]
    fn a11y8_check_agents_controls() {
        for view in [
            crate::ui::a11y_budget_tests::View::InspectorSubagents,
            crate::ui::a11y_budget_tests::View::InspectorRunning,
        ] {
            let counts = crate::ui::a11y_budget_tests::measure_prefixes(
                view,
                (1280.0, 800.0),
                &["running-sess-", "subagent-card-", "subagent-open-"],
            );
            assert_eq!(
                counts,
                crate::ui::a11y_budget_tests::Counts::default(),
                "A11Y-8: {view:?} must have zero a11y/raw issues on Agents keys"
            );
        }

        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.open_inspector(InspectorTab::Subagents);
        let ring_color = crate::theme_kit::build_kit_cached_for_state(&st).c.border_focus;
        let mut rt = run_ui(st, (1280.0, 800.0));
        let mut clock = 1.0;

        let all = rt.elements();
        let sub_title = all
            .iter()
            .find(|e| {
                !e.exiting
                    && e.key
                        .as_deref()
                        .is_some_and(|k| k.starts_with("subagent-open-title-"))
            })
            .expect("A11Y-8: demo Agents view must have a subagent-open-title-* button")
            .key
            .clone()
            .unwrap();
        let running_title = all
            .iter()
            .find(|e| {
                !e.exiting
                    && e.key
                        .as_deref()
                        .is_some_and(|k| k.starts_with("running-sess-title-"))
            })
            .expect("A11Y-8: demo Agents view must have a running-sess-title-* button")
            .key
            .clone()
            .unwrap();

        // Outer row cards are semantic groups (not raw unfocusable buttons), and redundant open
        // icon shortcuts are presentational mouse shortcuts so each row keeps 1 open Tab stop.
        let mut forbidden_keys = Vec::new();
        for e in &all {
            if e.exiting {
                continue;
            }
            let Some(k) = e.key.as_deref() else {
                continue;
            };
            if k.starts_with("subagent-card-")
                || k.starts_with("board-sub-card-")
                || (k.starts_with("running-sess-")
                    && !k.starts_with("running-sess-title-")
                    && !k.starts_with("running-sess-stop-")
                    && !k.starts_with("running-sess-open-")
                    && !k.starts_with("running-sess-div-"))
            {
                assert_ne!(
                    e.role, "button",
                    "A11Y-8: row container `{k}` must not expose unfocusable role button"
                );
                assert!(!e.focusable, "A11Y-8: row container `{k}` must not be a second Tab stop");
                forbidden_keys.push(k.to_string());
            } else if k.starts_with("subagent-open-") && !k.starts_with("subagent-open-title-")
                || k.starts_with("running-sess-open-")
                || k.starts_with("board-sub-open-")
            {
                assert_ne!(
                    e.role, "button",
                    "A11Y-8: redundant open icon `{k}` must not expose unfocusable role button"
                );
                assert!(!e.focusable, "A11Y-8: redundant open icon `{k}` must stay off Tab order");
                forbidden_keys.push(k.to_string());
            }
        }
        assert!(
            !forbidden_keys.is_empty(),
            "A11Y-8: expected demo Agents rows to be inspected"
        );
        let forbidden_refs: Vec<&str> = forbidden_keys.iter().map(String::as_str).collect();
        a11y8_tab_to(&mut rt, &sub_title, &mut clock, ring_color, &forbidden_refs);
        a11y8_tab_to(&mut rt, &running_title, &mut clock, ring_color, &forbidden_refs);
    }

    #[test]
    fn a11y8_people_and_agents_controls_are_tab_stops() {
        a11y8_check_people_controls();
        a11y8_check_agents_controls();
    }

    const T143_X348_CHILD_ENV: &str = "PPD_T143_X348_CHILD";
    const T143_X348_CHILD_DONE: &str = "t143-x348-done";

    #[inline(never)]
    fn run_x348_people_scene(inspector_w: f32, viewport: (f32, f32), label: &str) {
        use pp_protocol::types::{ChatMessage, PresencePerson};

        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.inspector_pane.set_width(inspector_w);
        st.open_inspector(InspectorTab::People);
        st.app.people_tab = PeopleTab::Chat;
        let cid = st.app.active_session.expect("active session");
        if let Some(room) = st.app.rooms.get_mut(&cid) {
            room.presence = (0..123)
                .map(|i| PresencePerson {
                    id: format!("u-{i}"),
                    name: format!("Person {i}"),
                    role: "member".into(),
                    tabs: 1,
                    away: Some(i % 7 == 0),
                    typing: None,
                })
                .collect();
            room.chat = (0..8)
                .map(|i| ChatMessage {
                    id: format!("c-{i}"),
                    user_id: format!("u-{}", i % 3),
                    name: format!("Person {}", i % 3),
                    text: format!("Side chat message #{i} discussing the deployment steps."),
                    at: 1_765_970_000_000 + i as u64 * 1000,
                    kind: None,
                    mentions: None,
                    quote: None,
                })
                .collect();
        }
        let rt = run_ui(st, viewport);
        let chat_scroll = crate::text_flow::check::rect_of(&rt, "people-chat-scroll");
        let presence_rect = crate::text_flow::check::rect_of(&rt, "people-presence");
        eprintln!(
            "T-143 X-348 [{label}]: people-presence={presence_rect:?} people-chat-scroll={chat_scroll:?}"
        );
        assert!(
            chat_scroll[3] >= 80.0,
            "X-348 ({label}): people-chat-scroll must have visible height >= 80 pt with 123 presence rows, got {:.1} pt ({chat_scroll:?})",
            chat_scroll[3]
        );
        assert_no_horizontal_overflow(&rt, "people-tab", label);
    }

    #[test]
    fn t143_x348_people_chat_scroll_child() {
        if std::env::var(T143_X348_CHILD_ENV).as_deref() != Ok("1") {
            return;
        }
        run_x348_people_scene(280.0, (1280.0, 800.0), "280pt-1280x800");
        run_x348_people_scene(460.0, (1280.0, 800.0), "460pt-1280x800");
        run_x348_people_scene(280.0, (860.0, 560.0), "280pt-860x560");
        eprintln!("{T143_X348_CHILD_DONE}");
    }

    #[test]
    fn t143_x348_people_chat_scroll_has_height_no_warning() {
        let child = concat!(module_path!(), "::t143_x348_people_chat_scroll_child");
        let child = child.split_once("::").map_or(child, |(_, rest)| rest);
        let exe = std::env::current_exe().expect("test binary path");
        let out = std::process::Command::new(exe)
            .args(["--exact", child, "--nocapture", "--test-threads=1"])
            .env(T143_X348_CHILD_ENV, "1")
            .env_remove("RUNE_PERF_WARN")
            .output()
            .expect("spawn X-348 child test");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            out.status.success(),
            "X-348 child failed ({}):\n{stderr}",
            out.status
        );
        assert!(
            stderr.lines().any(|l| l.trim() == T143_X348_CHILD_DONE),
            "X-348 child did not finish:\n{stderr}"
        );
        let rune_warnings: Vec<&str> = stderr
            .lines()
            .filter(|l| l.starts_with("rune: "))
            .collect();
        assert!(
            rune_warnings.is_empty(),
            "X-348: People panel with 123 presence rows printed {} Rune warning(s):\n{}",
            rune_warnings.len(),
            rune_warnings.join("\n")
        );
    }

    #[test]
    fn p142_conflict_banner_and_draft_text_in_people_notes() {
        use crate::app_state::NotesDraft;
        use pp_protocol::types::NotesEvent;

        let (mut st, _rx) = make_state_with_reply(7, "reply");
        st.app.people_tab = PeopleTab::Notes;
        st.app.inspector = InspectorTab::People;
        st.app.rooms.get_mut(&101).unwrap().notes = Some(NotesEvent {
            conversation_id: 101,
            text: "theirs".into(),
            rev: 2,
            by: Some("u-other".into()),
            at: None,
        });
        st.notes_drafts.insert(
            101,
            NotesDraft {
                text: "mine".into(),
                base: 1,
            },
        );
        st.notes_edit.replace_text("mine");
        st.sync_notes_editor();
        assert_eq!(st.notes_edit.text, "mine");

        let rt = run_ui(st, (1280.0, 900.0));
        assert!(has_key(&rt, "people-notes-conflict"));
        assert!(has_key(&rt, "people-notes-use-theirs"));
        assert!(has_key(&rt, "people-notes-keep-mine"));
        assert!(has_key(&rt, "people-notes-cancel"));

        let no_conflict = {
            let mut st2 = DesktopState::default();
            let mut room = RoomState::default();
            room.header.id = 101;
            room.notes = Some(NotesEvent {
                conversation_id: 101,
                text: "same".into(),
                rev: 2,
                by: None,
                at: None,
            });
            st2.app.rooms.insert(101, room);
            st2.app.active_session = Some(101);
            st2.app.inspector = InspectorTab::People;
            st2.app.people_tab = PeopleTab::Notes;
            st2.notes_drafts.insert(
                101,
                NotesDraft {
                    text: "mine".into(),
                    base: 2,
                },
            );
            st2.notes_edit.replace_text("mine");
            st2
        };
        let rt2 = run_ui(no_conflict, (1280.0, 900.0));
        assert!(
            !has_key(&rt2, "people-notes-conflict"),
            "P-142: no conflict banner while the draft's base is the current revision"
        );
    }
}
