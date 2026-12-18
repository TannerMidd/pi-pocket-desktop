//! One provider sign-in, as the server's `auth` events build it (`web/auth-flow.js`).
//!
//! The server sends several steps for one flow: `event` (an auth URL, a device code, a
//! message), `prompt` (a question), `prompt-closed` (a question that is no longer asked), and
//! `done`. Each step changes one part of the flow; no step replaces the others.

use pp_protocol::types::AuthEventPayload;
use serde_json::Value;

use crate::state::AppState;

/// How a sign-in that did not finish ended (`done` with `ok: false`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AuthFlowDone {
    pub error: Option<String>,
    pub details: Option<String>,
    /// Login method (`oauth` or `api_key`) reported by the server on `done` (`ok: false`).
    pub login_type: Option<String>,
}

/// The sign-in that the Providers sheet shows.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct AuthFlowState {
    pub flow_id: String,
    pub provider_id: String,
    pub provider_name: String,
    /// The login type this app asked for (`oauth` or `api_key`), when it asked for this provider.
    pub login_type: Option<String>,
    /// Every `event` of the flow, oldest first (`auth_url`, `device_code`, `info`, `progress`).
    pub events: Vec<Value>,
    /// The question the flow asks now: its prompt id and its body (`type`, `message`, ...).
    pub prompt: Option<(String, Value)>,
    /// Set when the flow ended without a sign-in. A flow that signs in is removed.
    pub done: Option<AuthFlowDone>,
}

impl AuthFlowState {
    fn new(auth: &AuthEventPayload, login_type: Option<String>) -> Self {
        let provider_name = if auth.provider_name.trim().is_empty() {
            auth.provider_id.clone()
        } else {
            auth.provider_name.clone()
        };
        Self {
            flow_id: auth.flow_id.clone(),
            provider_id: auth.provider_id.clone(),
            provider_name,
            login_type,
            events: Vec::new(),
            prompt: None,
            done: None,
        }
    }

    /// The provider's name, or its id when the server sends no name.
    pub fn label(&self) -> &str {
        if self.provider_name.trim().is_empty() {
            &self.provider_id
        } else {
            &self.provider_name
        }
    }

    /// The `type` of the current question (`text`, `secret`, `select`, `manual_code`).
    pub fn prompt_type(&self) -> Option<&str> {
        self.prompt
            .as_ref()
            .and_then(|(_, body)| body.get("type"))
            .and_then(Value::as_str)
    }
}

impl AppState {
    /// Merges one `auth` step into the sign-in that it belongs to.
    pub fn apply_auth_event(&mut self, auth: AuthEventPayload) {
        if auth.flow_id.is_empty() || self.auth_flows_ended.contains(&auth.flow_id) {
            return;
        }
        let step = auth.step.to_ascii_lowercase();
        let ends = matches!(step.as_str(), "done" | "complete" | "cancelled");
        if ends {
            self.auth_flows_ended.insert(auth.flow_id.clone());
        }

        let mut flow = match self.auth_flow.take() {
            Some(flow) if flow.flow_id == auth.flow_id => flow,
            _ => {
                let login_type = self
                    .auth_login_requested
                    .take()
                    .filter(|(provider, _)| *provider == auth.provider_id)
                    .map(|(_, login_type)| login_type);
                AuthFlowState::new(&auth, login_type)
            }
        };

        match step.as_str() {
            "event" => {
                if let Some(event) = auth.event {
                    flow.events.push(event);
                }
            }
            "prompt" => {
                if let Some(id) = auth.prompt_id {
                    flow.prompt = Some((id, auth.prompt.unwrap_or(Value::Null)));
                }
            }
            "prompt-closed" => {
                if flow.prompt.as_ref().map(|(id, _)| id) == auth.prompt_id.as_ref() {
                    flow.prompt = None;
                }
            }
            "cancelled" => {
                self.push_notice("info", format!("Sign-in cancelled for {}", flow.label()));
                return;
            }
            "done" | "complete" => {
                if auth.ok == Some(true) {
                    self.push_notice("info", format!("Signed in to {}.", flow.label()));
                    return;
                }
                let error = auth.error.filter(|e| !e.trim().is_empty());
                self.push_notice(
                    "error",
                    error
                        .clone()
                        .unwrap_or_else(|| "Sign-in did not finish. Try again.".to_string()),
                );
                flow.prompt = None;
                let login_type = auth.login_type.filter(|s| !s.trim().is_empty());
                if let Some(ref lt) = login_type {
                    flow.login_type = Some(lt.clone());
                }
                flow.done = Some(AuthFlowDone {
                    error,
                    details: auth.details.filter(|d| !d.trim().is_empty()),
                    login_type,
                });
            }
            _ => {}
        }
        self.auth_flow = Some(flow);
    }

    /// The person closed or cancelled the sign-in here: it stays closed, whatever the server
    /// still says about it (`closeSignIn` in `web/auth-flow.js`).
    pub fn close_auth_flow(&mut self, flow_id: &str) {
        self.auth_flows_ended.insert(flow_id.to_string());
        if self.auth_flow.as_ref().is_some_and(|f| f.flow_id == flow_id) {
            self.auth_flow = None;
        }
    }

    /// The person answered the question `prompt_id`: the card stops asking it.
    pub fn auth_prompt_answered(&mut self, flow_id: &str, prompt_id: &str) {
        if let Some(flow) = self.auth_flow.as_mut()
            && flow.flow_id == flow_id
            && flow.prompt.as_ref().is_some_and(|(id, _)| id == prompt_id)
        {
            flow.prompt = None;
        }
    }

    /// The person started a sign-in of `login_type` for `provider_id`; the flow that the server
    /// starts for it keeps the type, for "Start again".
    pub fn note_auth_login(&mut self, provider_id: &str, login_type: &str) {
        self.auth_login_requested = Some((provider_id.to_string(), login_type.to_string()));
    }
}

#[cfg(test)]
mod tests {
    use pp_protocol::types::{AuthEventPayload, ServerEvent};
    use serde_json::{Value, json};

    use crate::{AppState, apply_server_event};

    fn step(state: &mut AppState, flow: &str, step: &str, extra: Value) {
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
        apply_server_event(state, ServerEvent::AuthEvent(payload));
    }

    fn url_of(state: &AppState) -> Option<&str> {
        state.auth_flow.as_ref()?.events.iter().find_map(|e| e.get("url")?.as_str())
    }

    #[test]
    fn b112a_st06_event_then_prompt_then_prompt_closed_keeps_the_url() {
        let mut state = AppState::default();
        step(&mut state, "f1", "event", json!({ "event": { "type": "auth_url", "url": "https://x.example/a" } }));
        step(
            &mut state,
            "f1",
            "prompt",
            json!({ "promptId": "p1", "prompt": { "type": "manual_code", "message": "Paste the code" } }),
        );
        assert_eq!(url_of(&state), Some("https://x.example/a"), "the URL stays with the prompt");
        let flow = state.auth_flow.as_ref().expect("flow");
        assert_eq!(flow.prompt.as_ref().map(|(id, _)| id.as_str()), Some("p1"));
        assert_eq!(flow.prompt_type(), Some("manual_code"));

        // A `prompt-closed` of another question changes nothing.
        step(&mut state, "f1", "prompt-closed", json!({ "promptId": "other" }));
        assert!(state.auth_flow.as_ref().expect("flow").prompt.is_some());

        step(&mut state, "f1", "prompt-closed", json!({ "promptId": "p1" }));
        let flow = state.auth_flow.as_ref().expect("prompt-closed keeps the flow");
        assert!(flow.prompt.is_none(), "the prompt is cleared");
        assert_eq!(url_of(&state), Some("https://x.example/a"), "the URL is kept");
    }

    #[test]
    fn b112a_st06_done_not_ok_keeps_the_error() {
        let mut state = AppState::default();
        step(&mut state, "f1", "event", json!({ "event": { "type": "auth_url", "url": "https://x.example/a" } }));
        step(&mut state, "f1", "prompt", json!({ "promptId": "p1", "prompt": { "type": "manual_code", "message": "Code" } }));
        step(
            &mut state,
            "f1",
            "done",
            json!({ "ok": false, "error": "That code was not accepted.", "details": "400 invalid_grant" }),
        );
        let flow = state.auth_flow.as_ref().expect("a failed flow stays");
        let done = flow.done.as_ref().expect("done is kept");
        assert_eq!(done.error.as_deref(), Some("That code was not accepted."));
        assert_eq!(done.details.as_deref(), Some("400 invalid_grant"));
        assert!(flow.prompt.is_none(), "done clears the prompt");
        assert!(state.notices.iter().any(|n| n.message == "That code was not accepted."));

        // The flow ended: what the server still says about it is ignored.
        step(&mut state, "f1", "event", json!({ "event": { "type": "progress", "message": "late" } }));
        assert_eq!(state.auth_flow.as_ref().expect("flow").events.len(), 1);
    }

    #[test]
    fn b112a_st06_done_ok_clears_and_an_old_flow_is_ignored() {
        let mut state = AppState::default();
        step(&mut state, "old", "event", json!({ "event": { "type": "auth_url", "url": "https://x.example/old" } }));
        step(&mut state, "old", "done", json!({ "ok": true }));
        assert!(state.auth_flow.is_none(), "a sign-in that finished closes the card");
        assert!(state.notices.iter().any(|n| n.message == "Signed in to Anthropic."));

        step(&mut state, "new", "event", json!({ "event": { "type": "auth_url", "url": "https://x.example/new" } }));
        step(&mut state, "old", "event", json!({ "event": { "type": "auth_url", "url": "https://x.example/old2" } }));
        step(&mut state, "old", "prompt", json!({ "promptId": "p9", "prompt": { "type": "text", "message": "?" } }));
        let flow = state.auth_flow.as_ref().expect("new flow");
        assert_eq!(flow.flow_id, "new", "an event of an ended flow does not replace the open one");
        assert_eq!(url_of(&state), Some("https://x.example/new"));
        assert!(flow.prompt.is_none());
    }

    #[test]
    fn b112a_st06_closed_flow_stays_closed_and_keeps_the_login_type() {
        let mut state = AppState::default();
        state.note_auth_login("anthropic", "oauth");
        step(&mut state, "f1", "prompt", json!({ "promptId": "p1", "prompt": { "type": "manual_code", "message": "Code" } }));
        assert_eq!(state.auth_flow.as_ref().expect("flow").login_type.as_deref(), Some("oauth"));

        state.auth_prompt_answered("f1", "p1");
        assert!(state.auth_flow.as_ref().expect("flow").prompt.is_none(), "an answered prompt goes");

        state.close_auth_flow("f1");
        assert!(state.auth_flow.is_none());
        step(&mut state, "f1", "done", json!({ "ok": false, "error": "Sign-in did not finish. Try again." }));
        assert!(state.auth_flow.is_none(), "the done of a closed flow does not open it again");
    }

    #[test]
    fn t32_x77_done_not_ok_preserves_server_login_type() {
        let mut state = AppState::default();
        state.note_auth_login("anthropic", "oauth");
        step(
            &mut state,
            "f2",
            "done",
            json!({
                "ok": false,
                "loginType": "api_key",
                "error": "Sign-in did not finish. Try again.",
                "details": "401"
            }),
        );
        let flow = state.auth_flow.as_ref().expect("failed flow stays");
        assert_eq!(flow.login_type.as_deref(), Some("api_key"));
        assert_eq!(
            flow.done.as_ref().and_then(|d| d.login_type.as_deref()),
            Some("api_key")
        );
    }
}
