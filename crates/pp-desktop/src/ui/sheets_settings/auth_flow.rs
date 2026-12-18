//! The sign-in card of the Providers sheet (`AuthDialog` in `web/sheets/providers.js`).
//!
//! It shows every event of the flow (the sign-in page, a device code, messages) and keeps
//! them while the flow asks a question, so the person can open the page that gives the code.

use pp_state::{AppAction, AuthFlowState};
use rune::{Color, Cursor, El, Icon, Tx, col, el, row, text};
use rune_kit::{Kit, TextInput};
use serde_json::Value;

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;

use super::widgets::{badge_pill, badge_pill_icon, primary_btn, secondary_btn};

/// The longest link this card gives the system browser.
const URL_LIMIT: usize = 8192;

/// `raw` when the system browser may open it: `http` or `https`, a host, and no user name or
/// password. Anything else stays text. `Tx::open_url_redacted` checks it again.
pub(crate) fn auth_web_url(raw: &str) -> Option<String> {
    let url = raw.trim();
    if url.is_empty()
        || url.len() > URL_LIMIT
        || url
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || c == '\\')
    {
        return None;
    }
    let (scheme, rest) = url.split_once(':')?;
    if !(scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http")) {
        return None;
    }
    let after = rest.strip_prefix("//")?;
    let end = after.find(['/', '?', '#']).unwrap_or(after.len());
    let authority = &after[..end];
    if authority.is_empty() || authority.starts_with(':') || authority.contains('@') {
        return None;
    }
    Some(url.to_string())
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
    let (fill, hover, fg, border) = if primary {
        (t.brand_fill, t.brand_fill_hover, t.brand_fill_ink, t.brand_fill)
    } else {
        (t.card, k.c.hover, t.text, t.hair_strong)
    };
    row()
        .key(key)
        .role("button")
        .label(label)
        .px(11.0)
        .py(6.0)
        .gap(6.0)
        .items_center()
        .radius(t.r_control)
        .fill(fill)
        .border(1.0, border)
        .hover_fill(hover)
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(on_press)
        .child(icons::svg(icon, 12.5, if primary { fg } else { t.muted }))
        .child(text(label).font(k.ty.small_medium).color(fg))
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
    col()
        .w_full()
        .min_w(0.0)
        .gap(8.0)
        .child(buttons)
        .child(
            col()
                .key(format!("prov-auth-url-{i}"))
                .w_full()
                .min_w(0.0)
                .padding(8.0)
                .radius(t.r_row)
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
                                .px(12.0)
                                .py(6.0)
                                .radius(t.r_row)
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
                item = item.child(text(about).font(k.ty.small).color(t.muted).flow());
            }
            block = block.child(
                row()
                    .key(format!("prov-auth-option-{j}"))
                    .role("button")
                    .label(label)
                    .w_full()
                    .min_w(0.0)
                    .px(10.0)
                    .py(8.0)
                    .radius(t.r_row)
                    .fill(t.card_raised)
                    .border(1.0, t.hair)
                    .hover_fill(k.c.hover)
                    .cursor(Cursor::Pointer)
                    .hit()
                    .on_press(move |st: &mut DesktopState| {
                        answer_prompt(st, &flow_id, &pid, value.clone());
                    })
                    .child(item),
            );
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
        .padding(12.0)
        .gap(10.0)
        .radius(10.0)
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
            .padding(8.0)
            .gap(4.0)
            .radius(t.r_row)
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
}
