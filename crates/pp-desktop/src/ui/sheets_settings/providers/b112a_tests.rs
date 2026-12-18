//! B1-12a: the sign-in card keeps the auth URL with the code prompt and gives it Open and Copy
//! (ST-06, P-168); the Providers sheet opens at the top, and its custom provider form fits
//! (L-021). Headless Rune runs at 1280x800.

use pp_protocol::types::{AuthEventPayload, ProviderRow, ServerEvent};
use pp_state::{ActiveModal, apply_server_event};
use rune::{Env, Runtime};
use serde_json::{Value, json};

use crate::app_state::DesktopState;
use crate::text_flow::check::{assert_no_horizontal_overflow, rect_of};

const VIEW: (f32, f32) = (1280.0, 800.0);
const AUTH_URL: &str = "https://claude.ai/oauth/authorize?code=true&client_id=9d1c250a-e61b-44d9-88ed-5944d1962f5e&response_type=code&redirect_uri=https%3A%2F%2Fconsole.anthropic.com%2Foauth%2Fcode%2Fcallback&scope=org%3Acreate_api_key+user%3Aprofile+user%3Ainference&code_challenge=mWvPb1Dk3Y7cJz0&code_challenge_method=S256&state=f00dfeedcafe";

fn provider(id: &str, name: &str, oauth: bool) -> ProviderRow {
    serde_json::from_value(json!({
        "id": id,
        "name": name,
        "configured": false,
        "apiKey": true,
        "oauth": if oauth { Some("Sign in") } else { None },
        "models": 3,
    }))
    .expect("provider row")
}

/// The Providers sheet with 45 providers, as the live server has, so the list scrolls.
fn sheet_state() -> DesktopState {
    let mut st = DesktopState::new_with_demo(None, None, true);
    st.app.providers = std::iter::once(provider("anthropic", "Anthropic", true))
        .chain((1..45).map(|i| provider(&format!("p{i}"), &format!("Provider {i}"), false)))
        .collect();
    st.app.custom_providers.clear();
    st.app.auth_flow = None;
    st.app.active_modal = Some(ActiveModal::Providers);
    st
}

fn auth(st: &mut DesktopState, flow: &str, step: &str, extra: Value) {
    let mut body = json!({
        "flowId": flow,
        "providerId": "anthropic",
        "providerName": "Anthropic",
        "step": step,
    });
    if let (Some(obj), Some(more)) = (body.as_object_mut(), extra.as_object()) {
        obj.extend(more.clone());
    }
    let payload: AuthEventPayload = serde_json::from_value(body).expect("auth payload");
    apply_server_event(&mut st.app, ServerEvent::AuthEvent(payload));
}

fn url_event(st: &mut DesktopState, flow: &str, url: &str) {
    auth(
        st,
        flow,
        "event",
        json!({ "event": { "type": "auth_url", "url": url, "instructions": "Sign in, then paste the code." } }),
    );
}

fn run(st: DesktopState) -> Runtime<DesktopState> {
    let mut rt = Runtime::new(st, crate::ui::render_root, VIEW, Env::new(true, 1.0));
    for step in 0..4 {
        rt.frame(step as f64 * 0.5);
    }
    rt
}

fn settle(rt: &mut Runtime<DesktopState>, from: f64) {
    for step in 1..=4 {
        rt.frame(from + step as f64 * 0.25);
    }
}

fn has_key(rt: &Runtime<DesktopState>, key: &str) -> bool {
    rt.elements()
        .iter()
        .any(|e| !e.exiting && e.key.as_deref() == Some(key))
}

fn shows_text(rt: &Runtime<DesktopState>, needle: &str) -> bool {
    rt.elements()
        .iter()
        .any(|e| !e.exiting && e.text.as_deref() == Some(needle))
}

#[test]
fn b112a_st06_url_stays_while_the_code_prompt_is_open() {
    let mut st = sheet_state();
    url_event(&mut st, "f1", AUTH_URL);
    auth(
        &mut st,
        "f1",
        "prompt",
        json!({ "promptId": "p1", "prompt": { "type": "manual_code", "message": "Paste the authorization code" } }),
    );
    let mut rt = run(st);
    assert!(
        shows_text(&rt, AUTH_URL),
        "ST-06: the auth URL must stay on the card while the code prompt is open"
    );
    assert!(shows_text(&rt, "Paste the authorization code"), "the prompt shows");
    assert!(has_key(&rt, "prov-auth-prompt-wrap"), "the code field shows");
    assert_no_horizontal_overflow(&rt, "prov-auth-flow", "sign-in card with a long URL");

    rt.update(|st, _| auth(st, "f1", "prompt-closed", json!({ "promptId": "p1" })));
    settle(&mut rt, 2.0);
    assert!(
        shows_text(&rt, AUTH_URL),
        "ST-06: `prompt-closed` closes only the prompt, not the card"
    );
    assert!(!has_key(&rt, "prov-auth-prompt-wrap"), "the code field is gone");
}

#[test]
fn b112a_p168_copy_and_open_the_auth_url() {
    let mut st = sheet_state();
    url_event(&mut st, "f1", AUTH_URL);
    auth(
        &mut st,
        "f1",
        "prompt",
        json!({ "promptId": "p1", "prompt": { "type": "manual_code", "message": "Paste the code" } }),
    );
    let mut rt = run(st);
    let board = rune::clipboard::memory();
    rt.use_clipboard(&board);

    rt.click("prov-auth-copy-0");
    settle(&mut rt, 2.0);
    assert_eq!(
        board.text().as_deref().map(String::as_str),
        Some(AUTH_URL),
        "P-168: Copy puts the auth URL on the clipboard"
    );

    rt.click("prov-auth-open-0");
    settle(&mut rt, 3.0);
    assert_eq!(
        rt.take_url_requests(),
        [AUTH_URL],
        "P-168: Open gives the auth URL to the browser"
    );
}

#[test]
fn b112a_p168_open_only_for_http_links() {
    for bad in [
        "javascript:alert(1)",
        "file:///etc/passwd",
        "https://user:secret@evil.example/authorize",
        "https://good.example\\.evil.example/",
    ] {
        let mut st = sheet_state();
        url_event(&mut st, "f1", bad);
        let mut rt = run(st);
        assert!(
            !has_key(&rt, "prov-auth-open-0"),
            "no Open button for {bad}"
        );
        assert!(has_key(&rt, "prov-auth-copy-0"), "Copy stays for {bad}");
        assert!(rt.take_url_requests().is_empty(), "{bad} never opens");
    }
    let mut st = sheet_state();
    url_event(&mut st, "f1", "HTTPS://Auth.Example:8443/authorize?x=1");
    let mut rt = run(st);
    rt.click("prov-auth-open-0");
    settle(&mut rt, 2.0);
    assert_eq!(rt.take_url_requests().len(), 1, "an upper-case https link opens");
}

#[test]
fn b112a_p168_device_code_shows_link_and_code() {
    let mut st = sheet_state();
    auth(
        &mut st,
        "f2",
        "event",
        json!({ "event": { "type": "device_code", "userCode": "WDJB-MJHT", "verificationUri": "https://github.com/login/device" } }),
    );
    let mut rt = run(st);
    let board = rune::clipboard::memory();
    rt.use_clipboard(&board);
    assert!(shows_text(&rt, "WDJB-MJHT"), "the user code shows");
    assert!(shows_text(&rt, "https://github.com/login/device"), "the link shows");
    rt.click("prov-auth-copy-code-0");
    settle(&mut rt, 2.0);
    assert_eq!(board.text().as_deref().map(String::as_str), Some("WDJB-MJHT"));
    rt.click("prov-auth-open-0");
    settle(&mut rt, 3.0);
    assert_eq!(rt.take_url_requests(), ["https://github.com/login/device"]);
}

#[test]
fn b112a_st06_failed_sign_in_keeps_the_error_and_dismiss_closes_it() {
    let mut st = sheet_state();
    url_event(&mut st, "f1", AUTH_URL);
    auth(
        &mut st,
        "f1",
        "done",
        json!({ "ok": false, "error": "That code was not accepted.", "details": "invalid_grant" }),
    );
    let mut rt = run(st);
    assert!(shows_text(&rt, "That code was not accepted."), "the error stays");
    assert!(shows_text(&rt, "invalid_grant"), "the details show");
    assert!(has_key(&rt, "prov-auth-again"), "Start again shows");
    rt.click("prov-auth-dismiss");
    settle(&mut rt, 2.0);
    assert!(rt.state.app.auth_flow.is_none(), "Dismiss closes the card");
    // A late step of the closed flow does not open the card again.
    rt.update(|st, _| {
        auth(st, "f1", "event", json!({ "event": { "type": "progress", "message": "late" } }));
    });
    assert!(rt.state.app.auth_flow.is_none());
}

#[test]
fn b112a_l021_providers_sheet_opens_at_the_top() {
    // As live: the sheet opens, then `ProvidersLoaded` fills the list.
    let mut st = sheet_state();
    let rows = std::mem::take(&mut st.app.providers);
    let mut rt = run(st);
    rt.update(|st, _| apply_server_event(&mut st.app, ServerEvent::ProvidersLoaded(rows)));
    settle(&mut rt, 2.0);

    // The cause: with no autofocus target, the modal focuses its first text field, the
    // custom provider form at the end of the list, and the live app scrolls down to it.
    let focused = rt.presented_focus_key().map(str::to_string);
    assert_eq!(
        focused.as_deref(),
        Some("providers-modal-scroll"),
        "L-021: the sheet must focus its own body (at the top), not a field at the end"
    );
    let (_, max_y) = rt
        .scroll_max_f64("providers-modal-scroll")
        .expect("the providers body scrolls");
    assert!(max_y > 200.0, "the list must overflow for this test (max_y={max_y})");
    let (_, y) = rt
        .scroll_offset_f64("providers-modal-scroll")
        .unwrap_or((0.0, 0.0));
    assert!(
        y.abs() < 0.5,
        "L-021: the Providers sheet must open at the top (offset {y}, max {max_y})"
    );
}

#[test]
fn b112a_l021_custom_provider_form_fits_at_1280() {
    let mut rt = run(sheet_state());
    settle(&mut rt, 2.0);
    assert_no_horizontal_overflow(&rt, "providers-panel", "Providers sheet 1280x800");

    let body = rect_of(&rt, "providers-modal-scroll");
    let (cx, cy) = (body[0] + body[2] * 0.5, body[1] + body[3] * 0.5);
    for i in 0..12 {
        rt.wheel(cx, cy, -2000.0);
        rt.frame(3.0 + i as f64 * 0.1);
    }
    settle(&mut rt, 5.0);
    let body = rect_of(&rt, "providers-modal-scroll");
    let bottom = body[1] + body[3];
    for key in [
        "custom-prov-name-wrap",
        "custom-prov-url-wrap",
        "custom-prov-key-wrap",
        "custom-prov-add-btn",
    ] {
        let r = rect_of(&rt, key);
        assert!(
            r[1] >= body[1] - 0.5 && r[1] + r[3] <= bottom + 0.5,
            "L-021: `{key}` {r:?} must show whole inside the sheet body {body:?} at the end of the list"
        );
        assert!(
            r[0] >= body[0] - 0.5 && r[0] + r[2] <= body[0] + body[2] + 0.5,
            "L-021: `{key}` {r:?} must fit the width of the sheet body {body:?}"
        );
    }
}

