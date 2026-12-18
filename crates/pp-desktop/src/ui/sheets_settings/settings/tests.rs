use pp_protocol::types::{DefaultModelSpec, GuardStatus, ModelSummary};
use pp_state::{ActiveModal, AppAction};
use rune::{Env, Runtime};
use serde_json::{Value, json};
use tokio::sync::mpsc;

use crate::app_state::DesktopState;
use crate::text_flow::check::{assert_no_horizontal_overflow, rect_of};
use crate::worker::BackendCommand;

const VIEW: (f32, f32) = (1280.0, 800.0);

fn settings_state() -> (DesktopState, mpsc::UnboundedReceiver<BackendCommand>) {
    super::set_default_model_picker_open(false);
    let (tx, rx) = mpsc::unbounded_channel();
    let mut st = DesktopState::new_with_demo(Some(tx), None, false);
    st.app.active_modal = Some(ActiveModal::Settings);
    st.app.server_meta.default_model = None;
    st.app.models = vec![
        ModelSummary {
            provider: "anthropic".into(),
            id: "claude-opus".into(),
            name: "Claude Opus".into(),
            context_window: 200_000,
            reasoning: true,
            images: true,
            levels: vec![
                "off".into(),
                "low".into(),
                "medium".into(),
                "high".into(),
            ],
            scoped: Some(true),
            sign_in: None,
        },
        ModelSummary {
            provider: "openai".into(),
            id: "gpt-4o".into(),
            name: "GPT-4o".into(),
            context_window: 128_000,
            reasoning: false,
            images: true,
            levels: Vec::new(),
            scoped: Some(true),
            sign_in: None,
        },
    ];
    (st, rx)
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

fn shows_text(rt: &Runtime<DesktopState>, needle: &str) -> bool {
    rt.elements()
        .iter()
        .any(|e| !e.exiting && e.text.as_deref() == Some(needle))
}

fn has_text_ci(rt: &Runtime<DesktopState>, needle: &str) -> bool {
    let lower = needle.to_ascii_lowercase();
    rt.elements().iter().any(|e| {
        !e.exiting
            && e.text
                .as_deref()
                .is_some_and(|t| t.to_ascii_lowercase().contains(&lower))
    })
}

fn has_key(rt: &Runtime<DesktopState>, key: &str) -> bool {
    rt.elements()
        .iter()
        .any(|e| !e.exiting && e.key.as_deref() == Some(key))
}

fn drain_cmds(rx: &mut mpsc::UnboundedReceiver<BackendCommand>) -> Vec<BackendCommand> {
    let mut out = Vec::new();
    while let Ok(cmd) = rx.try_recv() {
        out.push(cmd);
    }
    out
}

fn scroll_into_view(rt: &mut Runtime<DesktopState>, scroll_key: &str, target_key: &str) {
    let mut t = 2.0;
    for _ in 0..16 {
        let body = rect_of(rt, scroll_key);
        let target = rect_of(rt, target_key);
        if target[1] >= body[1] && target[1] + target[3] <= body[1] + body[3] {
            return;
        }
        let (cx, cy) = (body[0] + body[2] * 0.5, body[1] + body[3] * 0.5);
        rt.wheel(cx, cy, -160.0);
        t += 0.1;
        rt.frame(t);
    }
    settle(rt, t);
}

#[test]
fn b112d_l023_guard_badge_states_match_web_and_status_line() {
    // {available: true, enabled: false} -> "Lancet Guard off"
    let (mut st, _rx) = settings_state();
    st.app.guard = GuardStatus {
        available: true,
        enabled: false,
        ready: false,
        ..GuardStatus::default()
    };
    let rt = run(st);
    assert!(
        shows_text(&rt, "Lancet Guard off"),
        "L-023: available && !enabled must show 'Lancet Guard off'"
    );
    assert!(
        !has_text_ci(&rt, "unknown"),
        "L-023: must never show 'unknown' guard text"
    );
    assert_no_horizontal_overflow(&rt, "settings-studio-panel", "Settings guard off");

    // {available: false, enabled: false} -> "Lancet Guard off" (SE-04: matches status line `guard off`)
    let (mut st, _rx) = settings_state();
    st.app.guard = GuardStatus {
        available: false,
        enabled: false,
        ready: false,
        ..GuardStatus::default()
    };
    let rt = run(st);
    assert!(
        !has_text_ci(&rt, "unknown"),
        "L-023: !available && !enabled must show no 'unknown' text"
    );
    assert!(
        shows_text(&rt, "Lancet Guard off"),
        "SE-04: !available && !enabled must show 'Lancet Guard off' to match status line"
    );

    // {available: true, enabled: true, ready: false} -> "Lancet Guard on"
    let (mut st, _rx) = settings_state();
    st.app.guard = GuardStatus {
        available: true,
        enabled: true,
        ready: false,
        ..GuardStatus::default()
    };
    let rt = run(st);
    assert!(
        shows_text(&rt, "Lancet Guard on"),
        "L-023: enabled && available must show 'Lancet Guard on'"
    );

    // {available: false, enabled: true, ready: false} -> "Lancet Guard warming up"
    let (mut st, _rx) = settings_state();
    st.app.guard = GuardStatus {
        available: false,
        enabled: true,
        ready: false,
        ..GuardStatus::default()
    };
    let rt = run(st);
    assert!(
        shows_text(&rt, "Lancet Guard warming up"),
        "L-023: enabled && !available && !ready must show 'Lancet Guard warming up'"
    );
}

#[test]
fn b112d_p161_default_model_choose_sets_thinking_and_clears() {
    let (st, mut rx) = settings_state();
    let mut rt = run(st);

    assert!(
        shows_text(&rt, "project, last picked, then Pi global"),
        "P-161: fallback label must match web when no default model is set"
    );
    assert!(
        shows_text(&rt, "Choose…"),
        "P-161: Default model row must have a 'Choose…' button"
    );
    assert!(
        !has_key(&rt, "settings-default-model-clear"),
        "Clear button should be hidden when no default model is set"
    );

    // Scroll Default Model section into view and open the picker in "for default" mode
    scroll_into_view(&mut rt, "settings-modal-scroll", "settings-default-model-picker");
    rt.click("settings-default-model-picker");
    settle(&mut rt, 4.0);
    assert!(
        has_key(&rt, "settings-default-model-modal-panel"),
        "P-161: Choose… must open the default-model picker"
    );
    assert_no_horizontal_overflow(
        &rt,
        "settings-default-model-modal-panel",
        "Default model picker open",
    );

    // Pick Claude Opus -> dispatches UpdateServerSetting { key: "defaultModel", ... }
    rt.click("settings-dm-row-all-anthropic-claude-opus");
    settle(&mut rt, 6.0);
    let cmds = drain_cmds(&mut rx);
    assert!(
        cmds.iter().any(|c| matches!(
            c,
            BackendCommand::App(AppAction::UpdateServerSetting { key, value })
                if key == "defaultModel"
                    && value == &json!({
                        "provider": "anthropic",
                        "modelId": "claude-opus",
                        "thinkingLevel": "off"
                    })
        )),
        "P-161: picking a model must send UpdateServerSetting defaultModel, got {cmds:?}"
    );
    assert_eq!(
        rt.state
            .app
            .server_meta
            .default_model
            .as_ref()
            .map(|m| (m.provider.as_str(), m.model_id.as_str())),
        Some(("anthropic", "claude-opus"))
    );

    // Picker stays open for thinking level; pick "high"
    assert!(
        has_key(&rt, "settings-dm-think-high"),
        "P-161: picker stays open and shows model thinking levels"
    );
    rt.click("settings-dm-think-high");
    settle(&mut rt, 8.0);
    let cmds = drain_cmds(&mut rx);
    assert!(
        cmds.iter().any(|c| matches!(
            c,
            BackendCommand::App(AppAction::UpdateServerSetting { key, value })
                if key == "defaultModel"
                    && value == &json!({
                        "provider": "anthropic",
                        "modelId": "claude-opus",
                        "thinkingLevel": "high"
                    })
        )),
        "P-161: picking a thinking level must update defaultModel, got {cmds:?}"
    );

    // Close picker back to Server Settings (scroll position stays at Default Model)
    rt.click("settings-default-model-done");
    settle(&mut rt, 10.0);
    assert!(has_key(&rt, "settings-studio-panel"));
    assert!(!has_key(&rt, "settings-default-model-modal-panel"));
    assert!(
        shows_text(&rt, "Claude Opus · high"),
        "P-161: Server Settings row must display the chosen default model and thinking level"
    );
    assert!(has_key(&rt, "settings-default-model-clear"));

    // Clear default still sends Value::Null
    rt.click("settings-default-model-clear");
    settle(&mut rt, 12.0);
    let cmds = drain_cmds(&mut rx);
    assert!(
        cmds.iter().any(|c| matches!(
            c,
            BackendCommand::App(AppAction::UpdateServerSetting { key, value })
                if key == "defaultModel" && value == &Value::Null
        )),
        "P-161: Clear must send UpdateServerSetting defaultModel=null, got {cmds:?}"
    );
    assert!(rt.state.app.server_meta.default_model.is_none());
    assert_eq!(
        rt.state.app.server_meta.default_model.as_ref().map(|d: &DefaultModelSpec| &d.model_id),
        None
    );
}

#[test]
fn b112d_p161_default_model_picker_handles_long_names_without_overflow() {
    let (mut st, _rx) = settings_state();
    st.app.models.push(ModelSummary {
        provider: "custom-very-long-enterprise-provider-name-without-spaces".into(),
        id: "extremely-long-model-identifier-with-many-segments-for-overflow-check-v99".into(),
        name: "Extremely Long Enterprise Model Name That Must Truncate Cleanly Inside Its Box"
            .into(),
        context_window: 1_000_000,
        reasoning: true,
        images: true,
        levels: vec!["off".into(), "high".into()],
        scoped: Some(true),
        sign_in: Some(true),
    });
    let mut rt = run(st);
    scroll_into_view(&mut rt, "settings-modal-scroll", "settings-default-model-picker");
    rt.click("settings-default-model-picker");
    settle(&mut rt, 4.0);
    assert_no_horizontal_overflow(
        &rt,
        "settings-default-model-modal-panel",
        "Default model picker with long model names",
    );
    rt.click("settings-default-model-done");
    settle(&mut rt, 6.0);
}

#[test]
fn t56_se04_guard_off_not_available_shows_pill_matching_status_line() {
    // PI_POCKET_GUARD=off: enabled == false, available == false, ready == false.
    let (mut st, _rx) = settings_state();
    st.app.guard = GuardStatus {
        available: false,
        enabled: false,
        ready: false,
        ..GuardStatus::default()
    };
    let rt = run(st);
    assert!(
        shows_text(&rt, "guard off"),
        "SE-04: status line must show 'guard off' when guard is disabled and unavailable"
    );
    assert!(
        shows_text(&rt, "Lancet Guard off"),
        "SE-04: Server Settings must show 'Lancet Guard off' pill whenever status line says 'guard off'"
    );
    assert!(
        !has_text_ci(&rt, "unknown"),
        "SE-04: must never show 'unknown' guard text"
    );
    assert_no_horizontal_overflow(
        &rt,
        "settings-studio-panel",
        "SE-04 Settings guard off (not available)",
    );
}
