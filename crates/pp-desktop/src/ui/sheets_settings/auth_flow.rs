use pp_protocol::types::AuthEventPayload;
use pp_state::AppAction;
use rune::{El, Tx, col, el, row, text};
use rune_kit::{Kit, TextInput};
use serde_json::Value;

use crate::app_state::DesktopState;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;

use super::widgets::{badge_pill, badge_pill_icon, primary_btn, secondary_btn};

pub(super) fn render_auth_flow_card(
    flow: &AuthEventPayload,
    s: &DesktopState,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let provider_label = if flow.provider_name.trim().is_empty() {
        flow.provider_id.as_str()
    } else {
        flow.provider_name.as_str()
    };

    let ev = flow.event.as_ref();
    let auth_url = ev.and_then(|v| {
        v.get("url")
            .or_else(|| v.get("authUrl"))
            .or_else(|| v.get("auth_url"))
            .or_else(|| v.get("verificationUri"))
            .or_else(|| v.get("verification_uri"))
            .and_then(Value::as_str)
    });
    let device_code = ev.and_then(|v| {
        v.get("deviceCode")
            .or_else(|| v.get("device_code"))
            .and_then(Value::as_str)
    });
    let user_code = ev.and_then(|v| {
        v.get("userCode")
            .or_else(|| v.get("user_code"))
            .or_else(|| v.get("code"))
            .and_then(Value::as_str)
    });
    let event_instructions = ev.and_then(|v| {
        v.get("instructions")
            .or_else(|| v.get("message"))
            .and_then(Value::as_str)
    });

    let prompt_val = flow.prompt.as_ref();
    let prompt_msg = prompt_val.and_then(|v| {
        v.get("message")
            .or_else(|| v.get("label"))
            .or_else(|| v.get("prompt"))
            .and_then(Value::as_str)
    });
    let prompt_placeholder = prompt_val
        .and_then(|v| v.get("placeholder").and_then(Value::as_str))
        .unwrap_or("Paste code or API key…");
    let prompt_secret = prompt_val
        .and_then(|v| {
            v.get("secret")
                .or_else(|| v.get("password"))
                .and_then(Value::as_bool)
        })
        .unwrap_or(false);

    let is_error = flow.error.as_deref().is_some_and(|e| !e.trim().is_empty())
        || flow.ok == Some(false)
        || flow.step.eq_ignore_ascii_case("error");
    let is_done = flow.ok == Some(true)
        || flow.step.eq_ignore_ascii_case("done")
        || flow.step.eq_ignore_ascii_case("complete");

    let border_col = if is_error {
        t.err.alpha(0.55)
    } else if is_done {
        t.ok.alpha(0.55)
    } else {
        t.brand.alpha(0.55)
    };
    let fill_col = if is_error {
        t.err_soft
    } else if is_done {
        t.ok_soft
    } else {
        t.brand_soft
    };

    let mut card = col()
        .key(format!("prov-auth-flow-{}", flow.flow_id))
        .w_full()
        .min_w(0.0)
        .padding(12.0)
        .gap(8.0)
        .radius(10.0)
        .fill(fill_col)
        .border(1.0, border_col);

    let step_badge = if is_error {
        badge_pill_icon(&icons::ALERT, 12.0, "Sign-in error", t.err, t.card_raised, k, t)
    } else if is_done {
        badge_pill_icon(&icons::CHECK, 12.5, "Signed in", t.ok, t.card_raised, k, t)
    } else {
        badge_pill(&flow.step, t.brand, t.card_raised, k, t)
    };

    card = card.child(
        row()
            .w_full()
            .items_center()
            .justify_between()
            .gap(8.0)
            .child(
                text(format!("Sign in · {provider_label}"))
                    .font(k.ty.body_medium)
                    .color(t.text)
                    .grow(1.0)
                    .min_w(0.0)
                    .truncate(),
            )
            .child(step_badge),
    );

    if let Some(instr) = event_instructions
        && !instr.trim().is_empty()
    {
        card = card.child(
            col()
                .w_full()
                .min_w(0.0)
                .child(text(instr).font(k.ty.small).color(t.body).wrap()),
        );
    }

    if let Some(url) = auth_url
        && !url.trim().is_empty()
    {
        card = card.child(
            col()
                .w_full()
                .min_w(0.0)
                .padding(8.0)
                .gap(3.0)
                .radius(t.r_row)
                .fill(t.card_raised)
                .border(1.0, t.hair)
                .child(text("Authorization URL").font(k.ty.small_medium).color(t.muted))
                .child(text(url).font(k.ty.mono).color(t.link).wrap()),
        );
    }

    if user_code.is_some() || device_code.is_some() {
        let mut codes_row = row().w_full().gap(10.0).flex_wrap().items_center();
        if let Some(uc) = user_code
            && !uc.trim().is_empty()
        {
            codes_row = codes_row.child(
                col()
                    .px(10.0)
                    .py(6.0)
                    .gap(2.0)
                    .radius(t.r_row)
                    .fill(t.card_raised)
                    .border(1.0, t.hair_strong)
                    .child(text("User Code").font(k.ty.small).color(t.muted))
                    .child(text(uc).font(k.ty.mono).color(t.text)),
            );
        }
        if let Some(dc) = device_code
            && !dc.trim().is_empty()
        {
            codes_row = codes_row.child(
                col()
                    .px(10.0)
                    .py(6.0)
                    .gap(2.0)
                    .radius(t.r_row)
                    .fill(t.card_raised)
                    .border(1.0, t.hair)
                    .child(text("Device Code").font(k.ty.small).color(t.muted))
                    .child(text(dc).font(k.ty.mono).color(t.body)),
            );
        }
        card = card.child(codes_row);
    }

    if let Some(err) = flow.error.as_deref()
        && !err.trim().is_empty()
    {
        card = card.child(
            col()
                .w_full()
                .min_w(0.0)
                .padding(8.0)
                .radius(t.r_row)
                .fill(t.card_raised)
                .border(1.0, t.err.alpha(0.4))
                .child(text(err).font(k.ty.small_medium).color(t.err).wrap()),
        );
    }

    if let Some(details) = flow.details.as_deref()
        && !details.trim().is_empty()
    {
        card = card.child(
            col()
                .w_full()
                .min_w(0.0)
                .child(text(details).font(k.ty.small).color(t.muted).wrap()),
        );
    }

    let flow_id_for_cancel = flow.flow_id.clone();
    if let Some(pid) = flow.prompt_id.clone() {
        let prompt_label = prompt_msg.unwrap_or("Enter response:");
        let flow_id_submit = flow.flow_id.clone();
        let pid_submit = pid.clone();
        let flow_id_submit_btn = flow.flow_id.clone();
        let pid_submit_btn = pid.clone();
        let flow_id_cancel_btn = flow.flow_id.clone();
        let pid_cancel_btn = pid;

        let mut ti = TextInput::new(&s.auth_prompt_edit);
        if prompt_secret {
            ti = ti.secure();
        }
        let input_el = ti
            .placeholder(prompt_placeholder)
            .width(None)
            .autofocus()
            .on_edit(|st: &mut DesktopState| &mut st.auth_prompt_edit)
            .on_submit(move |st: &mut DesktopState, _tx: &mut Tx| {
                let value = st.auth_prompt_edit.text.trim().to_string();
                st.auth_prompt_edit.clear();
                st.dispatch(AppAction::AnswerAuthPrompt {
                    flow_id: flow_id_submit.clone(),
                    prompt_id: pid_submit.clone(),
                    value: Some(value),
                    cancel: false,
                });
            })
            .build(k);

        card = card
            .child(
                col().w_full().min_w(0.0).child(
                    text(prompt_label)
                        .font(k.ty.small_medium)
                        .color(t.text)
                        .wrap(),
                ),
            )
            .child(
                row()
                    .w_full()
                    .gap(8.0)
                    .items_center()
                    .child(
                        el().key("prov-auth-prompt-wrap")
                            .grow(1.0)
                            .min_w(0.0)
                            .child(input_el),
                    )
                    .child(primary_btn(
                        "prov-auth-submit",
                        "Submit",
                        k,
                        t,
                        move |st: &mut DesktopState| {
                            let value = st.auth_prompt_edit.text.trim().to_string();
                            st.auth_prompt_edit.clear();
                            st.dispatch(AppAction::AnswerAuthPrompt {
                                flow_id: flow_id_submit_btn.clone(),
                                prompt_id: pid_submit_btn.clone(),
                                value: Some(value),
                                cancel: false,
                            });
                        },
                    ))
                    .child(secondary_btn(
                        "prov-auth-cancel",
                        "Cancel",
                        k,
                        t,
                        move |st: &mut DesktopState| {
                            st.auth_prompt_edit.clear();
                            st.dispatch(AppAction::AnswerAuthPrompt {
                                flow_id: flow_id_cancel_btn.clone(),
                                prompt_id: pid_cancel_btn.clone(),
                                value: None,
                                cancel: true,
                            });
                        },
                    )),
            );
    } else if is_done || is_error {
        card = card.child(
            row().w_full().gap(8.0).items_center().child(secondary_btn(
                "prov-auth-dismiss",
                "Dismiss",
                k,
                t,
                |st: &mut DesktopState| {
                    st.app.auth_flow = None;
                    st.auth_prompt_edit.clear();
                },
            )),
        );
    } else {
        card = card.child(
            row()
                .w_full()
                .gap(8.0)
                .items_center()
                .justify_between()
                .child(
                    text("Waiting for authentication to complete…")
                        .font(k.ty.small)
                        .color(t.muted),
                )
                .child(secondary_btn(
                    "prov-auth-cancel-flow",
                    "Cancel",
                    k,
                    t,
                    move |st: &mut DesktopState| {
                        st.auth_prompt_edit.clear();
                        st.dispatch(AppAction::CancelAuthFlow(flow_id_for_cancel.clone()));
                    },
                )),
        );
    }

    card
}

