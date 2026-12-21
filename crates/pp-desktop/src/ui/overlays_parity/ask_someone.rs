
use pp_protocol::types::AskSomeoneQuestion;
use rune::{Cursor, El, Tx, col, el, row, text};
use rune_kit::{Kit, headless};
use serde_json::{Value, json};

use crate::app_state::DesktopState;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;
use crate::ui::sheets_settings::widgets::kit_focus_ring;
use crate::worker::BackendCommand;

use crate::ui::overlays::{
    badge_pill, push_modal,
};

use super::widgets::{empty_state_box, parity_modal_header_with_actions, icon_primary_button, icon_secondary_button, icon_danger_button, pill_choice};
use super::close_parity_overlay;

// ===========================================================================
// 9. Overlay::AskSomeone (Questions for Others)
// ===========================================================================

fn extract_ask_answer(answer: Option<&Value>) -> Option<String> {
    let v = answer?;
    if let Some(s) = v.as_str() {
        return (!s.trim().is_empty()).then(|| s.to_string());
    }
    v.get("text")
        .or_else(|| v.get("answer"))
        .or_else(|| v.get("value"))
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .map(String::from)
        .or_else(|| Some(v.to_string()))
}

fn extract_ask_url(link: Option<&Value>, server_url: &str) -> Option<String> {
    let v = link?;
    let raw = if let Some(s) = v.as_str() {
        s
    } else {
        v.get("url")
            .or_else(|| v.get("path"))
            .and_then(Value::as_str)?
    };
    if raw.trim().is_empty() {
        return None;
    }
    if raw.starts_with("http://") || raw.starts_with("https://") {
        Some(raw.to_string())
    } else {
        Some(format!("{}{raw}", server_url.trim_end_matches('/')))
    }
}

fn draft_hours_for(s: &DesktopState, qid: &str) -> u32 {
    s.surface_pending
        .get("__ask_someone_hours__")
        .and_then(|m| m.get(qid))
        .and_then(Value::as_u64)
        .map(|h| h as u32)
        .unwrap_or(168)
}

pub(super) fn push_ask_someone(overlays: &mut Vec<El>, s: &DesktopState, k: &Kit, t: &PocketTokens) {
    let room = s.app.active_room();
    let cid = room.map(|r| r.header.id);
    let questions: &[AskSomeoneQuestion] = room
        .map(|r| r.ask_someone_questions.as_slice())
        .unwrap_or(&[]);

    let header = parity_modal_header_with_actions(
        &icons::HELP,
        t.brand,
        "Questions for Others",
        Some(&format!("{} question(s) in session", questions.len())),
        cid.map(|id| {
            icon_secondary_button(&icons::RELOAD, "Refresh", k, t, move |st| {
                st.send_command(BackendCommand::LoadAskSomeone { conv_id: id });
            })
        })
        .into_iter()
        .collect(),
        k,
    );

    let mut answered = Vec::new();
    let mut sent = Vec::new();
    let mut draft = Vec::new();
    for q in questions {
        let st_lower = q.status.to_ascii_lowercase();
        if st_lower == "answered" || q.answer.is_some() {
            answered.push(q);
        } else if st_lower == "sent" || q.link.is_some() {
            sent.push(q);
        } else {
            draft.push(q);
        }
    }

    let mut body = super::sections();
    if cid.is_none() {
        body = body.child(empty_state_box(
            "No active session",
            "Open a session to view external questions.",
            k,
            t,
        ));
    } else if let Some(err) = room.and_then(|r| r.ask_someone_error.as_deref())
        && questions.is_empty()
    {
        body = body.child(empty_state_box(
            "Could not load questions",
            err,
            k,
            t,
        ));
    } else if questions.is_empty() {
        body = body.child(empty_state_box(
            "No questions yet",
            "Questions drafted by Pi for teammates or stakeholders appear here.",
            k,
            t,
        ));
    } else if let Some(conv_id) = cid {
        if !answered.is_empty() {
            let mut grp = col().w_full().gap(12.0).child(
                text(format!("ANSWERED ({})", answered.len()))
                    .font(k.ty.ui_medium)
                    .color(t.ok),
            );
            for q in answered {
                let ans = extract_ask_answer(q.answer.as_ref()).unwrap_or_default();
                let qid_use = q.id.clone();
                let title_use = q.title.clone();
                let ans_use = ans.clone();
                grp = grp.child(
                    col()
                        .key(format!("ask-ans-{}", q.id))
                        .w_full()
                        .min_w(0.0)
                        .padding(16.0)
                        .gap(12.0)
                        .radius(t.r_card)
                        .fill(t.card)
                        .border(1.0, t.ok.alpha(0.4))
                        .child(
                            row()
                                .w_full()
                                .gap(6.0)
                                .items_center()
                                .justify_between()
                                .child(
                                    text(if q.title.is_empty() { "Question" } else { &q.title })
                                        .font(k.ty.ui_medium)
                                        .color(t.text)
                                        .grow(1.0)
                                        .min_w(0.0)
                                        .truncate(),
                                )
                                .child(if q.used {
                                    badge_pill("Given to Pi", t.muted, t.well, k, t)
                                } else {
                                    badge_pill("Answered", t.ok, t.ok_soft, k, t)
                                }),
                        )
                        .child(
                            col()
                                .w_full()
                                .min_w(0.0)
                                .child(text(&q.text).font(k.ty.ui).color(t.muted).wrap()),
                        )
                        .child(
                            col()
                                .w_full()
                                .min_w(0.0)
                                .padding(12.0)
                                .radius(t.r_row)
                                .fill(t.ok_soft)
                                .child(text(&ans).font(k.ty.ui).color(t.text).wrap()),
                        )
                        .child(row().w_full().justify_end().child(icon_primary_button(
                            &icons::SEND,
                            "Give to Pi",
                            k,
                            t,
                            move |st| {
                                let formatted = if title_use.trim().is_empty() {
                                    format!("Answer received:\n{ans_use}")
                                } else {
                                    format!("Answer to \"{title_use}\":\n{ans_use}")
                                };
                                st.insert_into_composer(formatted);
                                st.send_command(BackendCommand::MarkAskSomeoneUsed {
                                    conv_id,
                                    qid: qid_use.clone(),
                                });
                                close_parity_overlay(st);
                            },
                        ))),
                );
            }
            body = body.child(grp);
        }

        if !sent.is_empty() {
            let mut grp = col().w_full().gap(12.0).child(
                text(format!("SENT ({})", sent.len()))
                    .font(k.ty.ui_medium)
                    .color(t.link),
            );
            for q in sent {
                let url = extract_ask_url(q.link.as_ref(), &s.app.server_url).unwrap_or_default();
                let url_copy = url.clone();
                let qid_end = q.id.clone();
                grp = grp.child(
                    col()
                        .key(format!("ask-sent-{}", q.id))
                        .w_full()
                        .min_w(0.0)
                        .padding(16.0)
                        .gap(12.0)
                        .radius(t.r_card)
                        .fill(t.card)
                        .border(1.0, t.link.alpha(0.38))
                        .child(
                            row()
                                .w_full()
                                .gap(6.0)
                                .items_center()
                                .justify_between()
                                .child(
                                    text(if q.title.is_empty() { "Question" } else { &q.title })
                                        .font(k.ty.ui_medium)
                                        .color(t.text)
                                        .grow(1.0)
                                        .min_w(0.0)
                                        .truncate(),
                                )
                                .child(badge_pill("Link active", t.link, t.well, k, t)),
                        )
                        .child(
                            col()
                                .w_full()
                                .min_w(0.0)
                                .child(text(&q.text).font(k.ty.ui).color(t.body).wrap()),
                        )
                        .child(
                            row()
                                .w_full()
                                .flex_wrap()
                                .gap(12.0)
                                .items_center()
                                .child(
                                    col().grow(1.0).min_w(160.0).child(
                                        text(&url).font(k.ty.mono).color(t.muted).truncate(),
                                    ),
                                )
                                .child(
                                    headless::Button::new(kit_focus_ring(
                                        row()
                                            .key(format!("ask-copy-{}", q.id))
                                            .min_h(38.0)
                                            .px(14.0)
                                            .py(6.0)
                                            .gap(6.0)
                                            .items_center()
                                            .radius(t.r_control)
                                            .fill(t.well)
                                            .border(1.0, t.hair_strong)
                                            .hover_fill(k.c.hover)
                                            .cursor(Cursor::Pointer)
                                            .hit()
                                            .child(
                                                icons::svg(&icons::COPY, 12.5, t.muted)
                                                    .a11y_hidden(),
                                            )
                                            .child(
                                                text("Copy URL").font(k.ty.ui_medium).color(t.text),
                                            ),
                                        k,
                                    ))
                                    .label("Copy URL")
                                    .press_on_return(true)
                                    .on_press(move |st: &mut DesktopState, tx: &mut Tx| {
                                        tx.copy(url_copy.clone());
                                        st.app.push_notice("info", "Copied question URL");
                                    })
                                    .build(),
                                )
                                .child(icon_danger_button(
                                    format!("ask-end-{qid_end}"),
                                    &icons::CLOSE,
                                    "End link",
                                    k,
                                    t,
                                    move |st| {
                                        st.send_command(BackendCommand::DeleteAskSomeoneLink {
                                            conv_id,
                                            qid: qid_end.clone(),
                                        });
                                    },
                                )),
                        ),
                );
            }
            body = body.child(grp);
        }

        if !draft.is_empty() {
            let mut grp = col().w_full().gap(12.0).child(
                text(format!("DRAFT ({})", draft.len()))
                    .font(k.ty.ui_medium)
                    .color(t.faint),
            );
            for q in draft {
                let hrs = draft_hours_for(s, &q.id);
                let qid_create = q.id.clone();
                let qid_del = q.id.clone();

                let mut life_row = row().gap(8.0).flex_wrap().items_center();
                for &(lbl, hval) in &[("24h", 24u32), ("7d", 168), ("30d", 720)] {
                    let qid_h = q.id.clone();
                    life_row = life_row.child(
                        pill_choice(
                            &format!("ask-h-{}-{hval}", q.id),
                            lbl,
                            hrs == hval,
                            k,
                            t,
                            move |st| {
                                st.surface_pending
                                    .entry("__ask_someone_hours__".to_string())
                                    .or_default()
                                    .insert(qid_h.clone(), json!(hval));
                            },
                        )
                        .min_h(38.0)
                        .items_center(),
                    );
                }

                grp = grp.child(
                    col()
                        .key(format!("ask-draft-{}", q.id))
                        .w_full()
                        .min_w(0.0)
                        .padding(16.0)
                        .gap(12.0)
                        .radius(t.r_card)
                        .fill(t.card)
                        .border(1.0, t.hair)
                        .child(
                            text(if q.title.is_empty() { "Draft question" } else { &q.title })
                                .font(k.ty.ui_medium)
                                .color(t.text),
                        )
                        .child(
                            col()
                                .w_full()
                                .min_w(0.0)
                                .child(text(&q.text).font(k.ty.ui).color(t.body).wrap()),
                        )
                        .child(
                            row()
                                .w_full()
                                .flex_wrap()
                                .gap(12.0)
                                .items_center()
                                .child(life_row)
                                .child(el().grow(1.0))
                                .child(icon_danger_button(
                                    format!("ask-delete-{qid_del}"),
                                    &icons::TRASH,
                                    "Delete",
                                    k,
                                    t,
                                    move |st| {
                                        st.send_command(BackendCommand::DeleteAskSomeone {
                                            conv_id,
                                            qid: qid_del.clone(),
                                        });
                                    },
                                ))
                                .child(icon_primary_button(
                                    &icons::EXTERNAL,
                                    "Create link",
                                    k,
                                    t,
                                    move |st| {
                                        let chosen = draft_hours_for(st, &qid_create);
                                        st.send_command(BackendCommand::CreateAskSomeoneLink {
                                            conv_id,
                                            qid: qid_create.clone(),
                                            hours: chosen,
                                        });
                                    },
                                )),
                        ),
                );
            }
            body = body.child(grp);
        }
    }

    let card = col().w_full().child(header).child(super::scroll_body(
        "ask-someone-scroll",
        620.0,
        body,
        k,
    ));

    push_modal(
        overlays,
        "ask-someone",
        800.0,
        740.0,
        false,
        t,
        card,
        close_parity_overlay,
    );
}

