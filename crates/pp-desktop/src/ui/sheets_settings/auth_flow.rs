//! The sign-in card of the Providers sheet (`AuthDialog` in `web/sheets/providers.js`).
//!
//! It shows every event of the flow (the sign-in page, a device code, messages) and keeps
//! them while the flow asks a question, so the person can open the page that gives the code.

use pp_state::{AppAction, AuthFlowState};
use rune::{Color, Cursor, El, Icon, Tx, col, el, row, text};
use rune_kit::{Kit, TextInput, headless};
use serde_json::Value;

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;
use crate::ui::{icons, motion};

use super::widgets::{
    badge_pill, badge_pill_icon, kit_focus_ring, primary_btn, secondary_btn, sheet_button,
};

/// `raw` when the system browser may open it: `http` or `https`, a valid host, no user name or
/// password, and no backslash, validated with `url::Url` via [`crate::links`]. Anything else stays
/// text. `Tx::open_url_redacted` checks it again.
pub(crate) fn auth_web_url(raw: &str) -> Option<String> {
    if raw.contains('\\') {
        return None;
    }
    crate::links::safe_web_url(raw).map(String::from)
}

fn str_field<'a>(v: &'a Value, names: &[&str]) -> Option<&'a str> {
    names
        .iter()
        .find_map(|n| v.get(*n).and_then(Value::as_str))
        .filter(|s| !s.trim().is_empty())
}

fn link_btn(
    key: String,
    icon: &'static Icon,
    label: &'static str,
    primary: bool,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState, &mut Tx) + 'static,
) -> El {
    let (fill, hover, press, fg, border) = if primary {
        (
            t.brand_fill,
            t.brand_fill_hover,
            t.brand_fill_pressed,
            t.brand_fill_ink,
            t.brand_fill,
        )
    } else {
        (t.card, k.c.hover, k.c.pressed, t.text, t.hair_strong)
    };
    let body = row()
        .key(key)
        .min_h(36.0)
        .px(14.0)
        .py(7.0)
        .gap(7.0)
        .items_center()
        .radius(t.r_control)
        .fill(fill)
        .border(1.0, border)
        .motion(motion::control())
        .hover_fill(hover)
        .press_fill(press)
        .cursor(Cursor::Pointer)
        .hit()
        .child(icons::svg(icon, 13.5, if primary { fg } else { t.muted }).a11y_hidden())
        .child(text(label).font(k.ty.ui_medium).color(fg));
    headless::Button::new(kit_focus_ring(body, k))
        .label(label)
        .press_on_return(true)
        .on_press(on_press)
        .build()
}

/// The Open button of a sign-in link: it opens only a safe `http(s)` link, and never logs it.
fn open_btn(key: String, url: &str, label: &'static str, k: &Kit, t: &PocketTokens) -> El {
    let url = url.to_string();
    link_btn(key, &icons::EXTERNAL, label, true, k, t, move |st, tx| {
        let Some(safe) = auth_web_url(&url) else {
            st.app
                .push_notice("error", "This sign-in link is not an http or https address.");
            return;
        };
        if let Err(err) = tx.open_url_redacted(&safe) {
            st.app
                .push_notice("error", format!("Could not open the browser: {err}"));
        }
    })
}

fn copy_btn(
    key: String,
    value: &str,
    label: &'static str,
    done: &'static str,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let value = value.to_string();
    link_btn(key, &icons::COPY, label, false, k, t, move |st, tx| {
        tx.copy(value.clone());
        st.app.push_notice("info", done);
    })
}

/// A link with Open and Copy, and the link itself as text that wraps and can be selected.
fn link_block(i: usize, url: &str, open_label: &'static str, k: &Kit, t: &PocketTokens) -> El {
    let mut buttons = row().w_full().gap(8.0).flex_wrap().items_center();
    if auth_web_url(url).is_some() {
        buttons = buttons.child(open_btn(format!("prov-auth-open-{i}"), url, open_label, k, t));
    }
    buttons = buttons.child(copy_btn(
        format!("prov-auth-copy-{i}"),
        url,
        "Copy link",
        "Copied the sign-in link",
        k,
        t,
    ));
    col().w_full().min_w(0.0).gap(8.0).child(buttons).child(
        col()
            .key(format!("prov-auth-url-{i}"))
            .w_full()
            .min_w(0.0)
            .px(14.0)
            .py(10.0)
            .radius(t.r_control)
            .fill(t.card_raised)
            .border(1.0, t.hair)
            .child(
                text(url)
                    .font(k.ty.mono)
                    .color(t.link)
                    .flow()
                    .selectable(true),
            ),
    )
}

fn small_text(s: &str, color: Color, k: &Kit) -> El {
    col()
        .w_full()
        .min_w(0.0)
        .child(text(s).font(k.ty.small).color(color).flow().selectable(true))
}

fn render_event(i: usize, ev: &Value, k: &Kit, t: &PocketTokens) -> El {
    let kind = ev.get("type").and_then(Value::as_str).unwrap_or("");
    let mut block = col()
        .key(format!("prov-auth-event-{i}"))
        .w_full()
        .min_w(0.0)
        .gap(8.0);
    match kind {
        "device_code" => {
            let uri = str_field(ev, &["verificationUri", "verification_uri", "url"]);
            let code = str_field(ev, &["userCode", "user_code", "code"]);
            if let Some(uri) = uri {
                block = block
                    .child(small_text("Enter this code on the sign-in page:", t.body, k))
                    .child(link_block(i, uri, "Open the sign-in page", k, t));
            }
            if let Some(code) = code {
                block = block.child(
                    row()
                        .w_full()
                        .gap(10.0)
                        .flex_wrap()
                        .items_center()
                        .child(
                            col()
                                .key(format!("prov-auth-code-{i}"))
                                .px(14.0)
                                .py(8.0)
                                .radius(t.r_control)
                                .fill(t.card_raised)
                                .border(1.0, t.hair_strong)
                                .fluid()
                                .child(
                                    text(code)
                                        .font(k.ty.mono)
                                        .color(t.text)
                                        .flow()
                                        .selectable(true),
                                ),
                        )
                        .child(copy_btn(
                            format!("prov-auth-copy-code-{i}"),
                            code,
                            "Copy code",
                            "Copied the code",
                            k,
                            t,
                        )),
                );
            }
        }
        "info" | "progress" => {
            if let Some(msg) = str_field(ev, &["message"]) {
                block = block.child(small_text(msg, t.body, k));
            }
            if let Some(links) = ev.get("links").and_then(Value::as_array) {
                for (j, link) in links.iter().enumerate() {
                    let Some(url) = str_field(link, &["url"]) else { continue };
                    let label = str_field(link, &["label"]).unwrap_or(url);
                    let mut line = row().w_full().gap(8.0).items_center().child(
                        text(label)
                            .font(k.ty.small)
                            .color(t.link)
                            .flow()
                            .grow(1.0),
                    );
                    if auth_web_url(url).is_some() {
                        line = line.child(open_btn(
                            format!("prov-auth-open-{i}-{j}"),
                            url,
                            "Open",
                            k,
                            t,
                        ));
                    }
                    block = block.child(line);
                }
            }
        }
        _ => {
            // `auth_url`, and older servers that send the link without a type.
            if let Some(url) = str_field(ev, &["url", "authUrl", "auth_url"]) {
                block = block.child(link_block(i, url, "Open the sign-in page", k, t));
            }
            if let Some(instr) = str_field(ev, &["instructions", "message"]) {
                block = block.child(small_text(instr, t.muted, k));
            }
        }
    }
    block
}

fn cancel_flow(st: &mut DesktopState, flow_id: &str) {
    st.auth_prompt_edit.clear();
    st.dispatch(AppAction::CancelAuthFlow(flow_id.to_string()));
    st.app.close_auth_flow(flow_id);
}

fn answer_prompt(st: &mut DesktopState, flow_id: &str, prompt_id: &str, value: String) {
    st.auth_prompt_edit.clear();
    st.dispatch(AppAction::AnswerAuthPrompt {
        flow_id: flow_id.to_string(),
        prompt_id: prompt_id.to_string(),
        value: Some(value),
        cancel: false,
    });
    st.app.auth_prompt_answered(flow_id, prompt_id);
}

/// Sends the typed answer. A secret (an API key) must not be empty, as on the web.
fn submit_typed(st: &mut DesktopState, flow_id: &str, prompt_id: &str, secret: bool) {
    let value = st.auth_prompt_edit.text.trim().to_string();
    if secret && value.is_empty() {
        st.app.push_notice("warning", "Enter an API key.");
        return;
    }
    answer_prompt(st, flow_id, prompt_id, value);
}

fn render_prompt(
    flow: &AuthFlowState,
    prompt_id: &str,
    body: &Value,
    s: &DesktopState,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let kind = flow.prompt_type().unwrap_or("text");
    let message = str_field(body, &["message", "label", "prompt"]).unwrap_or(match kind {
        "secret" => "API key",
        "manual_code" => "Paste the code from the sign-in page",
        _ => "Enter a response",
    });
    let mut block = col()
        .key("prov-auth-prompt")
        .w_full()
        .min_w(0.0)
        .gap(8.0)
        .child(
            col().w_full().min_w(0.0).child(
                text(message)
                    .font(k.ty.small_medium)
                    .color(t.text)
                    .flow(),
            ),
        );

    if kind == "select" {
        let options = body.get("options").and_then(Value::as_array);
        for (j, option) in options.into_iter().flatten().enumerate() {
            let Some(id) = str_field(option, &["id"]) else { continue };
            let label = str_field(option, &["label"]).unwrap_or(id);
            let about = str_field(option, &["description"]);
            let (flow_id, pid, value) = (flow.flow_id.clone(), prompt_id.to_string(), id.to_string());
            let mut item = col()
                .w_full()
                .min_w(0.0)
                .gap(2.0)
                .child(text(label).font(k.ty.small_medium).color(t.text).flow());
            if let Some(about) = about {
                item = item.child(
                    text(about)
                        .font(k.ty.small)
                        .color(t.muted)
                        .flow()
                        .a11y_hidden(),
                );
            }
            let body = row()
                .key(format!("prov-auth-option-{j}"))
                .w_full()
                .min_w(0.0)
                .min_h(44.0)
                .px(14.0)
                .py(10.0)
                .radius(t.r_control)
                .fill(t.card_raised)
                .border(1.0, t.hair)
                .hover_fill(k.c.hover)
                .child(item);
            let mut opt_btn =
                sheet_button(body, label, false, k, move |st: &mut DesktopState| {
                    answer_prompt(st, &flow_id, &pid, value.clone());
                });
            if let Some(about) = about {
                opt_btn = opt_btn.description(about);
            }
            block = block.child(opt_btn);
        }
        return block;
    }

    let secret = kind == "secret"
        || body
            .get("secret")
            .or_else(|| body.get("password"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
    let placeholder = str_field(body, &["placeholder"]).unwrap_or(match kind {
        "secret" => "Paste the API key",
        "manual_code" => "Paste the code or the address it gave",
        _ => "",
    });
    let (flow_submit, pid_submit) = (flow.flow_id.clone(), prompt_id.to_string());
    let (flow_btn, pid_btn) = (flow.flow_id.clone(), prompt_id.to_string());

    let mut input = TextInput::new(&s.auth_prompt_edit);
    if secret {
        input = input.secure();
    }
    let input = input
        .placeholder(placeholder)
        .width(None)
        .autofocus()
        .on_edit(|st: &mut DesktopState| &mut st.auth_prompt_edit)
        .on_submit(move |st: &mut DesktopState, _tx: &mut Tx| {
            submit_typed(st, &flow_submit, &pid_submit, secret);
        })
        .build(k);

    block.child(
        row()
            .w_full()
            .gap(8.0)
            .items_center()
            .child(
                el().key("prov-auth-prompt-wrap")
                    .grow(1.0)
                    .min_w(0.0)
                    .child(input),
            )
            .child(primary_btn(
                "prov-auth-submit",
                "Continue",
                k,
                t,
                move |st: &mut DesktopState| submit_typed(st, &flow_btn, &pid_btn, secret),
            )),
    )
}

pub(super) fn render_auth_flow_card(
    flow: &AuthFlowState,
    s: &DesktopState,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let failed = flow.done.is_some();
    let asking = flow.prompt.is_some();

    let (border_col, fill_col) = if failed {
        (t.err.alpha(0.55), t.err_soft)
    } else {
        (t.brand.alpha(0.55), t.brand_soft)
    };
    let badge = if failed {
        badge_pill_icon(&icons::ALERT, 12.0, "Sign-in error", t.err, t.card_raised, k, t)
    } else if asking {
        badge_pill("Your turn", t.brand, t.card_raised, k, t)
    } else {
        badge_pill("Waiting", t.muted, t.card_raised, k, t)
    };

    let mut card = col()
        .key(format!("prov-auth-flow-{}", flow.flow_id))
        .w_full()
        .min_w(0.0)
        .padding(18.0)
        .gap(12.0)
        .radius(t.r_card)
        .fill(fill_col)
        .border(1.0, border_col)
        .child(
            row()
                .w_full()
                .items_center()
                .gap(8.0)
                .child(
                    text(format!("Sign in · {}", flow.label()))
                        .font(k.ty.body_medium)
                        .color(t.text)
                        .grow(1.0)
                        .min_w(0.0)
                        .truncate(),
                )
                .child(badge.fluid()),
        );

    if let Some(done) = &flow.done {
        let headline = done
            .error
            .as_deref()
            .unwrap_or("Sign-in did not finish. Try again.");
        let mut err_box = col()
            .key("prov-auth-error")
            .w_full()
            .min_w(0.0)
            .px(14.0)
            .py(10.0)
            .gap(6.0)
            .radius(t.r_control)
            .fill(t.card_raised)
            .border(1.0, t.err.alpha(0.4))
            .child(
                text(headline)
                    .font(k.ty.small_medium)
                    .color(t.err)
                    .flow()
                    .selectable(true),
            );
        if let Some(details) = done.details.as_deref() {
            err_box = err_box.child(
                text(details)
                    .font(k.ty.small)
                    .color(t.muted)
                    .flow()
                    .selectable(true),
            );
        }
        let (flow_again, provider, login_type) = (
            flow.flow_id.clone(),
            flow.provider_id.clone(),
            done.login_type
                .as_deref()
                .or(flow.login_type.as_deref())
                .unwrap_or("oauth")
                .to_string(),
        );
        let flow_dismiss = flow.flow_id.clone();
        return card.child(err_box).child(
            row()
                .w_full()
                .gap(8.0)
                .items_center()
                .child(primary_btn(
                    "prov-auth-again",
                    "Start again",
                    k,
                    t,
                    move |st: &mut DesktopState| {
                        st.app.close_auth_flow(&flow_again);
                        st.auth_prompt_edit.clear();
                        st.app.note_auth_login(&provider, &login_type);
                        st.dispatch(AppAction::ProviderLogin {
                            provider_id: provider.clone(),
                            login_type: login_type.clone(),
                        });
                    },
                ))
                .child(secondary_btn(
                    "prov-auth-dismiss",
                    "Dismiss",
                    k,
                    t,
                    move |st: &mut DesktopState| {
                        st.app.close_auth_flow(&flow_dismiss);
                        st.auth_prompt_edit.clear();
                    },
                )),
        );
    }

    for (i, ev) in flow.events.iter().enumerate() {
        card = card.child(render_event(i, ev, k, t));
    }

    if let Some((prompt_id, body)) = &flow.prompt {
        card = card.child(render_prompt(flow, prompt_id, body, s, k, t));
    }

    let flow_cancel = flow.flow_id.clone();
    let mut footer = row().w_full().gap(8.0).items_center();
    if !asking {
        footer = footer.child(
            text("Waiting for the provider…")
                .font(k.ty.small)
                .color(t.muted)
                .flow()
                .grow(1.0),
        );
    } else {
        footer = footer.child(el().grow(1.0));
    }
    card.child(footer.child(secondary_btn(
        "prov-auth-cancel",
        "Cancel",
        k,
        t,
        move |st: &mut DesktopState| cancel_flow(st, &flow_cancel),
    )))
}

#[cfg(test)]
mod tests {
    use pp_protocol::types::{AuthEventPayload, ProviderRow, ServerEvent};
    use pp_state::{ActiveModal, AppAction, apply_server_event};
    use rune::{Env, Runtime};
    use serde_json::json;
    use tokio::sync::mpsc as tokio_mpsc;

    use crate::app_state::DesktopState;
    use crate::worker::BackendCommand;

    #[test]
    fn t32_x77_start_again_prefers_login_type_from_done_event() {
        let (tx, mut rx) = tokio_mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, false);
        st.app.active_modal = Some(ActiveModal::Providers);
        st.app.auth_flow = None;
        st.app.providers = vec![ProviderRow {
            id: "anthropic".into(),
            name: "Anthropic".into(),
            configured: false,
            source: None,
            label: None,
            api_key: true,
            oauth: Some("Sign in with Claude".into()),
            pi_only: None,
            about: None,
            models: 4,
            classifiers: 0,
            needs_sign_in: None,
        }];
        // Even if the client previously noted "oauth" (or nothing), the server's `done` event
        // carries the authoritative `loginType: "api_key"`.
        st.app.note_auth_login("anthropic", "oauth");
        let payload: AuthEventPayload = serde_json::from_value(json!({
            "flowId": "f-x77",
            "providerId": "anthropic",
            "providerName": "Anthropic",
            "step": "done",
            "ok": false,
            "loginType": "api_key",
            "error": "Sign-in did not finish. Try again.",
            "details": "401 unauthorized"
        }))
        .expect("auth payload");
        apply_server_event(&mut st.app, ServerEvent::AuthEvent(payload));

        let mut rt = Runtime::new(
            st,
            crate::ui::render_root,
            (1280.0, 900.0),
            Env::new(true, 1.0),
        );
        for i in 0..4 {
            rt.frame(i as f64 * 0.016);
        }
        while rx.try_recv().is_ok() {}

        rt.click("prov-auth-again");
        rt.frame(0.016);

        let mut cmds = Vec::new();
        while let Ok(c) = rx.try_recv() {
            cmds.push(c);
        }
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::App(AppAction::ProviderLogin {
                    provider_id,
                    login_type,
                }) if provider_id == "anthropic" && login_type == "api_key"
            )),
            "Start again must prefer loginType from done ok:false event, got: {cmds:?}"
        );
    }

    fn t62_find_el(rt: &Runtime<DesktopState>, key: &str) -> rune::ElementInfo {
        rt.elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("expected element with key `{key}`"))
    }

    fn t62_key_press(rt: &mut Runtime<DesktopState>, key: rune::Key, clock: &mut f64) {
        rt.key(rune::KeyEvent {
            key,
            mods: rune::Mods::NONE,
        });
        *clock += 0.05;
        rt.frame(*clock);
    }

    fn t62_has_kit_focus_ring(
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
                    && (color.r - ring_color.r).abs() < 1e-3
                    && (color.g - ring_color.g).abs() < 1e-3
                    && (color.b - ring_color.b).abs() < 1e-3
                    && (color.a - ring_color.a).abs() < 1e-3
            )
        })
    }

    #[test]
    fn t62_x146_signin_open_copy_and_oauth_options_tab_focus_ring_and_return() {
        let (tx, mut rx) = tokio_mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, false);
        st.app.user.role = "owner".to_string();
        st.app.active_modal = Some(ActiveModal::Providers);
        st.app.auth_flow = None;
        st.app.providers = vec![ProviderRow {
            id: "anthropic".into(),
            name: "Anthropic".into(),
            configured: false,
            source: None,
            label: None,
            api_key: true,
            oauth: Some("Sign in with Claude".into()),
            pi_only: None,
            about: None,
            models: 4,
            classifiers: 0,
            needs_sign_in: None,
        }];

        let auth_url = "https://auth.example/oauth/authorize?client=t62";
        let device_url = "https://device.example/verify";
        let info_url = "https://docs.example/help";
        for step_body in [
            json!({
                "flowId": "f-t62",
                "providerId": "anthropic",
                "providerName": "Anthropic",
                "step": "event",
                "event": { "type": "auth_url", "url": auth_url }
            }),
            json!({
                "flowId": "f-t62",
                "providerId": "anthropic",
                "providerName": "Anthropic",
                "step": "event",
                "event": {
                    "type": "device_code",
                    "verificationUri": device_url,
                    "userCode": "T62X-9999"
                }
            }),
            json!({
                "flowId": "f-t62",
                "providerId": "anthropic",
                "providerName": "Anthropic",
                "step": "event",
                "event": {
                    "type": "info",
                    "message": "Read the sign-in guide",
                    "links": [{ "label": "Guide", "url": info_url }]
                }
            }),
            json!({
                "flowId": "f-t62",
                "providerId": "anthropic",
                "providerName": "Anthropic",
                "step": "prompt",
                "promptId": "p-sel",
                "prompt": {
                    "type": "select",
                    "message": "Choose account",
                    "options": [
                        {
                            "id": "personal",
                            "label": "Personal account",
                            "description": "Use your personal subscription"
                        },
                        {
                            "id": "work",
                            "label": "Work account",
                            "description": "Use organization SSO"
                        }
                    ]
                }
            }),
        ] {
            let payload: AuthEventPayload =
                serde_json::from_value(step_body).expect("valid auth payload");
            apply_server_event(&mut st.app, ServerEvent::AuthEvent(payload));
        }

        let k_ref = crate::theme_kit::build_kit_cached_for_state(&st);
        let t_ref = *k_ref.ext::<crate::theme_kit::PocketTokens>();
        let focus_ring_color = k_ref.c.border_focus;

        let mut rt = Runtime::new(
            st,
            crate::ui::render_root,
            (1280.0, 900.0),
            Env::new(true, 1.0),
        );
        let board = rune::clipboard::memory();
        rt.use_clipboard(&board);
        for i in 0..4 {
            rt.frame(i as f64 * 0.25);
        }
        while rx.try_recv().is_ok() {}

        // Rest-state visual tokens & geometry match unmodified baseline (no focus ring at rest).
        let open0 = t62_find_el(&rt, "prov-auth-open-0");
        let copy0 = t62_find_el(&rt, "prov-auth-copy-0");
        let opt0 = t62_find_el(&rt, "prov-auth-option-0");
        assert_eq!(open0.fill, t_ref.brand_fill);
        assert_eq!(open0.radius, t_ref.r_control);
        assert!(
            open0.rect[3] >= 36.0,
            "X-146: sign-in open button must be >= 36 pt tall, got {:.1}",
            open0.rect[3]
        );
        assert_eq!(copy0.fill, t_ref.card);
        assert_eq!(copy0.radius, t_ref.r_control);
        assert!(
            copy0.rect[3] >= 36.0,
            "X-146: sign-in copy button must be >= 36 pt tall, got {:.1}",
            copy0.rect[3]
        );
        assert_eq!(opt0.fill, t_ref.card_raised);
        assert_eq!(opt0.radius, t_ref.r_control);
        assert!(
            opt0.rect[2] >= 500.0 && opt0.rect[3] >= 44.0,
            "X-146: sign-in option row must have roomy desktop proportions, got {:?}",
            opt0.rect
        );
        assert!(
            !t62_has_kit_focus_ring(&mut rt, 1.0, focus_ring_color),
            "X-146: sign-in controls must not paint a focus ring at rest"
        );

        // All sign-in buttons and OAuth select options expose role button, name, and focusability.
        for (key, expected_name) in [
            ("prov-auth-open-0", "Open the sign-in page"),
            ("prov-auth-copy-0", "Copy link"),
            ("prov-auth-copy-code-1", "Copy code"),
            ("prov-auth-open-2-0", "Open"),
            ("prov-auth-option-0", "Personal account"),
            ("prov-auth-option-1", "Work account"),
        ] {
            let el = t62_find_el(&rt, key);
            assert_eq!(el.role, "button", "X-146: `{key}` must have role button");
            assert!(el.focusable, "X-146: `{key}` must be keyboard focusable");
            let name = el
                .accessible_name
                .clone()
                .or(el.label.clone())
                .unwrap_or_default();
            assert_eq!(name, expected_name, "X-146: `{key}` accessible name");
        }

        // a11y audit count must strictly drop from baseline (13 -> <= 11) with zero structural
        // issues on sign-in controls.
        let issues = rt.a11y_audit();
        assert!(
            issues.len() <= 11,
            "X-146: sign-in flow a11y issue count must drop below baseline 13 (got {}): {issues:#?}",
            issues.len()
        );
        let bad_auth: Vec<_> = issues
            .iter()
            .filter(|i| {
                i.key
                    .as_deref()
                    .is_some_and(|k| k.starts_with("prov-auth-"))
                    && matches!(
                        i.rule,
                        rune::A11yAuditRule::UnnamedControl
                            | rune::A11yAuditRule::FocusRoleMismatch
                            | rune::A11yAuditRule::LabelInNameMismatch
                            | rune::A11yAuditRule::DuplicateSiblingName
                            | rune::A11yAuditRule::UnnamedImage
                    )
            })
            .collect();
        assert!(
            bad_auth.is_empty(),
            "X-146: sign-in controls must have zero structural a11y issues: {bad_auth:#?}"
        );

        // Tab reaches Open; focus ring paints; Return opens the URL.
        let mut clock = 2.0;
        let mut reached_open = false;
        for _ in 0..40 {
            t62_key_press(&mut rt, rune::Key::Tab, &mut clock);
            if rt.presented_focus_key() == Some("prov-auth-open-0") {
                reached_open = true;
                break;
            }
        }
        assert!(
            reached_open,
            "X-146: Tab must reach `prov-auth-open-0`; focus = {:?}",
            rt.presented_focus_key()
        );
        assert!(
            t62_has_kit_focus_ring(&mut rt, clock, focus_ring_color),
            "X-146: focused `prov-auth-open-0` must paint kit focus ring"
        );
        t62_key_press(&mut rt, rune::Key::Enter, &mut clock);
        assert_eq!(
            rt.take_url_requests(),
            [auth_url],
            "X-146: Return on focused Open must open the sign-in URL"
        );

        // Tab reaches Copy; focus ring paints; Space copies the URL.
        let mut reached_copy = false;
        for _ in 0..20 {
            t62_key_press(&mut rt, rune::Key::Tab, &mut clock);
            if rt.presented_focus_key() == Some("prov-auth-copy-0") {
                reached_copy = true;
                break;
            }
        }
        assert!(
            reached_copy,
            "X-146: Tab must reach `prov-auth-copy-0`; focus = {:?}",
            rt.presented_focus_key()
        );
        assert!(
            t62_has_kit_focus_ring(&mut rt, clock, focus_ring_color),
            "X-146: focused `prov-auth-copy-0` must paint kit focus ring"
        );
        t62_key_press(&mut rt, rune::Key::Text(" ".into()), &mut clock);
        assert_eq!(
            board.text().as_deref().map(String::as_str),
            Some(auth_url),
            "X-146: Space on focused Copy must copy the sign-in URL"
        );

        // Tab reaches OAuth select option; focus ring paints; Return submits the choice.
        let mut reached_option = false;
        for _ in 0..30 {
            t62_key_press(&mut rt, rune::Key::Tab, &mut clock);
            if rt.presented_focus_key() == Some("prov-auth-option-0") {
                reached_option = true;
                break;
            }
        }
        assert!(
            reached_option,
            "X-146: Tab must reach `prov-auth-option-0`; focus = {:?}",
            rt.presented_focus_key()
        );
        assert!(
            t62_has_kit_focus_ring(&mut rt, clock, focus_ring_color),
            "X-146: focused `prov-auth-option-0` must paint kit focus ring"
        );
        t62_key_press(&mut rt, rune::Key::Enter, &mut clock);
        let mut cmds = Vec::new();
        while let Ok(c) = rx.try_recv() {
            cmds.push(c);
        }
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::App(AppAction::AnswerAuthPrompt {
                    flow_id,
                    prompt_id,
                    value,
                    cancel: false,
                }) if flow_id == "f-t62" && prompt_id == "p-sel" && value.as_deref() == Some("personal")
            )),
            "X-146: Return on focused OAuth option must dispatch AnswerAuthPrompt, got {cmds:?}"
        );
    }

    #[test]
    fn t29_x63_markdown_and_auth_links_use_the_shared_helper() {
        use super::auth_web_url;
        use crate::ui::markdown::{LinkTarget, resolve_link};

        // Good Markdown links keep the exact same results as before.
        for (raw, want) in [
            ("https://example.com/a", "https://example.com/a"),
            ("HTTP://x.org", "HTTP://x.org"),
            (
                "http://localhost:8080/a?b=1#c",
                "http://localhost:8080/a?b=1#c",
            ),
            ("https://[::1]:3000/", "https://[::1]:3000/"),
            ("https://b\u{00fc}cher.example/", "https://b\u{00fc}cher.example/"),
            ("mailto:a@b.c?subject=hi", "mailto:a@b.c?subject=hi"),
            ("www.example.com", "https://www.example.com"),
        ] {
            assert_eq!(
                resolve_link(raw, None),
                LinkTarget::Web(want.to_string()),
                "markdown good link {raw:?}"
            );
        }

        // Good OAuth links keep working as before.
        for good in [
            "https://auth.example/oauth/authorize?client=t62",
            "http://127.0.0.1:8787/callback",
            "https://github.com/login/device",
        ] {
            assert_eq!(
                auth_web_url(good).as_deref(),
                Some(good),
                "auth good link {good:?}"
            );
        }
        assert!(
            auth_web_url("HTTPS://Auth.Example:8443/authorize?x=1").is_some(),
            "uppercase HTTPS auth link must be accepted"
        );

        // Invalid links that the old hand parsers accepted are now refused by url::Url.
        for bad_md in ["https://example.com:99999/a", "https://[::1::2]/"] {
            assert_eq!(
                resolve_link(bad_md, None),
                LinkTarget::None,
                "markdown must refuse {bad_md:?}"
            );
        }
        for bad_auth in [
            "https://example.com:99999/auth",
            "https://[not-ipv6]/auth",
            "https://.example.com/auth",
            "https://example.com/%zz",
            "https://user:pass@auth.example/oauth",
            "https://good.example\\.evil.example/",
            "https://auth.example/a\x00b",
        ] {
            assert_eq!(
                auth_web_url(bad_auth),
                None,
                "auth_web_url must refuse {bad_auth:?}"
            );
        }
    }
}
