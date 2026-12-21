use pp_protocol::types::{DefaultModelSpec, GuardStatus, ModelSummary};
use pp_state::{ActiveModal, AppAction};
use rune::{Env, Runtime};
use serde_json::{Value, json};
use tokio::sync::mpsc;

use crate::app_state::{DesktopState, SettingsSection};
use crate::text_flow::check::{assert_no_horizontal_overflow, rect_of};
use crate::worker::BackendCommand;

const VIEW: (f32, f32) = (1280.0, 800.0);

fn settings_state() -> (DesktopState, mpsc::UnboundedReceiver<BackendCommand>) {
    let (tx, rx) = mpsc::unbounded_channel();
    let mut st = DesktopState::new_with_demo(Some(tx), None, false);
    st.open_settings_section(SettingsSection::Models);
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
    ]
    .into();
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
    st.settings_ws.section = SettingsSection::Runtime;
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
    assert_no_horizontal_overflow(&rt, "settings-workspace-panel", "Settings guard off");

    // {available: false, enabled: false} -> "Lancet Guard off" (SE-04: matches status line `guard off`)
    let (mut st, _rx) = settings_state();
    st.settings_ws.section = SettingsSection::Runtime;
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
    st.settings_ws.section = SettingsSection::Runtime;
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

    // {available: false, enabled: true, ready: false} -> "Lancet Guard failed to load" (X-311)
    let (mut st, _rx) = settings_state();
    st.settings_ws.section = SettingsSection::Runtime;
    st.app.guard = GuardStatus {
        available: false,
        enabled: true,
        ready: false,
        ..GuardStatus::default()
    };
    let rt = run(st);
    assert!(
        shows_text(&rt, "Lancet Guard failed to load"),
        "X-311: enabled && !available && !ready must show 'Lancet Guard failed to load'"
    );
}

#[test]
fn default_model_filter_reveals_the_first_match_and_its_provider() {
    const SCROLL: &str = "settings-default-model-scroll";
    let (mut st, _rx) = settings_state();
    for i in 0..25 {
        let mut model = st.app.models[0].clone();
        model.id = format!("claude-{i}");
        st.app.models.push(model);
    }
    st.settings_ws.section = crate::app_state::SettingsSection::Models;
    st.settings_ws.default_model_open = true;
    let mut rt = run(st);
    rt.update(|_, tx| tx.scroll_to_instant(SCROLL, 0.0, 300.0));
    rt.frame(2.0);
    assert!(rt.scroll_offset_f64(SCROLL).unwrap().1 > 0.0);
    rt.key(rune::KeyEvent { key: rune::Key::Text("claude".into()), mods: rune::Mods::NONE });
    rt.frame(2.2);
    assert_eq!(rt.state.settings_ws.default_model_filter.text, "claude");
    assert_eq!(rt.scroll_offset_f64(SCROLL).unwrap().1, 0.0);
    let k = crate::theme_kit::build_kit_cached_for_state(&rt.state);
    let bg = k.ext::<crate::theme_kit::PocketTokens>().card_raised;
    for label in ["ANTHROPIC", "claude-opus"] {
        let fg = rt.elements().into_iter()
            .find(|e| e.text.as_deref() == Some(label))
            .unwrap().text_color.unwrap();
        assert!(crate::theme_kit::contrast_ratio(fg, bg) >= 4.5, "{label}");
    }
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
    scroll_into_view(&mut rt, "settings-workspace-scroll", "settings-default-model-picker");
    rt.click("settings-default-model-picker");
    settle(&mut rt, 4.0);
    assert!(
        has_key(&rt, "settings-default-model-drawer"),
        "P-161: Choose… must open the inline default-model picker"
    );
    assert_no_horizontal_overflow(
        &rt,
        "settings-workspace-panel",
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
    rt.click("settings-default-model-close-picker");
    settle(&mut rt, 10.0);
    assert!(has_key(&rt, "settings-workspace-panel"));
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
    scroll_into_view(&mut rt, "settings-workspace-scroll", "settings-default-model-picker");
    rt.click("settings-default-model-picker");
    settle(&mut rt, 4.0);
    assert_no_horizontal_overflow(
        &rt,
        "settings-workspace-panel",
        "Default model picker with long model names",
    );
    rt.click("settings-default-model-close-picker");
    settle(&mut rt, 6.0);
}

#[test]
fn t56_se04_guard_off_not_available_shows_pill_matching_status_line() {
    // PI_POCKET_GUARD=off: enabled == false, available == false, ready == false.
    let (mut st, _rx) = settings_state();
    st.settings_ws.section = SettingsSection::Runtime;
    st.app.guard = GuardStatus {
        available: false,
        enabled: false,
        ready: false,
        ..GuardStatus::default()
    };
    let rt = run(st);
    assert!(
        !shows_text(&rt, "guard off"),
        "X-163: status line hides 'guard off' when guard is disabled and unavailable"
    );
    assert!(
        shows_text(&rt, "Lancet Guard off"),
        "SE-04 / X-163: Server Settings keeps 'Lancet Guard off' pill when guard is disabled and unavailable"
    );
    assert!(
        !has_text_ci(&rt, "unknown"),
        "SE-04: must never show 'unknown' guard text"
    );
    assert_no_horizontal_overflow(
        &rt,
        "settings-workspace-panel",
        "SE-04 Settings guard off (not available)",
    );
}

fn t62_find_el(rt: &Runtime<DesktopState>, key: &str) -> rune::ElementInfo {
    rt.elements()
        .into_iter()
        .find(|e| !e.exiting && e.key.as_deref() == Some(key))
        .unwrap_or_else(|| panic!("expected element with key `{key}`"))
}

fn t62_find_a11y_node<'a>(node: &'a Value, key: &str) -> Option<&'a Value> {
    if node.get("key").and_then(Value::as_str) == Some(key) {
        return Some(node);
    }
    node.get("children")
        .and_then(Value::as_array)
        .and_then(|kids| kids.iter().find_map(|c| t62_find_a11y_node(c, key)))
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
                && ((*offset - 2.0).abs() < 0.05 || (*offset + 2.0).abs() < 0.05)
                && (color.r - ring_color.r).abs() < 1e-3
                && (color.g - ring_color.g).abs() < 1e-3
                && (color.b - ring_color.b).abs() < 1e-3
                && (color.a - ring_color.a).abs() < 1e-3
        )
    })
}

#[test]
fn t62_x148_settings_subagent_chips_and_default_model_controls_keyboard_and_a11y() {
    let (mut st, mut rx) = settings_state();
    st.app.server_meta.subagent_models = vec!["anthropic/claude-opus".into()];
    st.app.favorite_models.insert("anthropic/claude-opus".into());

    let k_ref = crate::theme_kit::build_kit_cached_for_state(&st);
    let t_ref = *k_ref.ext::<crate::theme_kit::PocketTokens>();
    let focus_ring_color = k_ref.c.border_focus;

    let mut rt = run(st);
    let _ = drain_cmds(&mut rx);

    let allowed_key = "settings-sub-allowed-0-anthropic/claude-opus";
    let add_key = "settings-sub-add-1-openai/gpt-4o";

    let allowed_el = t62_find_el(&rt, allowed_key);
    let add_el = t62_find_el(&rt, add_key);

    // Rest appearance & roomy desktop geometry of subagent chips stay intact and no focus ring paints at rest.
    assert_eq!(allowed_el.fill, t_ref.brand_soft);
    assert_eq!(allowed_el.radius, t_ref.r_pill);
    assert!(
        allowed_el.rect[2] >= 180.0 && allowed_el.rect[3] >= 34.0,
        "allowed chip must have roomy desktop dimensions, got {:?}",
        allowed_el.rect
    );
    assert_eq!(add_el.fill, t_ref.well);
    assert_eq!(add_el.radius, t_ref.r_pill);
    assert!(
        add_el.rect[3] >= 34.0,
        "quick-add chip must have roomy desktop height, got {:?}",
        add_el.rect
    );
    assert!(
        !t62_has_kit_focus_ring(&mut rt, 2.0, focus_ring_color),
        "X-148: Server Settings controls must not paint a focus ring at rest"
    );

    // Role button, focusable, accessible name on both chips.
    assert_eq!(allowed_el.role, "button", "X-148: allowed chip role button");
    assert!(allowed_el.focusable, "X-148: allowed chip focusable");
    let allowed_name = allowed_el
        .accessible_name
        .clone()
        .or(allowed_el.label.clone())
        .unwrap_or_default();
    assert!(
        allowed_name.starts_with("anthropic/claude-opus"),
        "X-148: allowed chip name must start with model spec, got {allowed_name:?}"
    );

    assert_eq!(add_el.role, "button", "X-148: quick-add chip role button");
    assert!(add_el.focusable, "X-148: quick-add chip focusable");
    let add_name = add_el
        .accessible_name
        .clone()
        .or(add_el.label.clone())
        .unwrap_or_default();
    assert!(
        add_name.starts_with("GPT-4o"),
        "X-148: quick-add chip name must start with display name, got {add_name:?}"
    );

    // Structural a11y audit on Server Settings sheet (count must not grow above baseline 18).
    let settings_issues = rt.a11y_audit();
    assert!(
        settings_issues.len() <= 18,
        "X-148: Server Settings a11y count must not grow above baseline 18 (got {}): {settings_issues:#?}",
        settings_issues.len()
    );
    let settings_bad: Vec<_> = settings_issues
        .iter()
        .filter(|i| {
            matches!(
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
        settings_bad.is_empty(),
        "X-148: Server Settings must have zero structural a11y issues: {settings_bad:#?}"
    );

    // Tab to quick-add chip -> focus ring -> Return adds model.
    let mut clock = 3.0;
    let mut reached_add = false;
    for _ in 0..80 {
        t62_key_press(&mut rt, rune::Key::Tab, &mut clock);
        if rt.presented_focus_key() == Some(add_key) {
            reached_add = true;
            break;
        }
    }
    assert!(
        reached_add,
        "X-148: Tab must reach `{add_key}`; focus = {:?}",
        rt.presented_focus_key()
    );
    assert!(
        t62_has_kit_focus_ring(&mut rt, clock, focus_ring_color),
        "X-148: focused `{add_key}` must paint kit focus ring"
    );
    t62_key_press(&mut rt, rune::Key::Enter, &mut clock);
    let cmds = drain_cmds(&mut rx);
    assert!(
        cmds.iter().any(|c| matches!(
            c,
            BackendCommand::App(AppAction::SetSubagentModel { model, allowed: true })
                if model == "openai/gpt-4o"
        )),
        "X-148: Return on quick-add chip must dispatch SetSubagentModel(allowed=true), got {cmds:?}"
    );

    // Tab to allowed chip -> focus ring -> Space removes model.
    let mut reached_allowed = false;
    for _ in 0..80 {
        t62_key_press(&mut rt, rune::Key::Tab, &mut clock);
        if rt.presented_focus_key() == Some(allowed_key) {
            reached_allowed = true;
            break;
        }
    }
    assert!(
        reached_allowed,
        "X-148: Tab must reach `{allowed_key}`; focus = {:?}",
        rt.presented_focus_key()
    );
    assert!(
        t62_has_kit_focus_ring(&mut rt, clock, focus_ring_color),
        "X-148: focused `{allowed_key}` must paint kit focus ring"
    );
    t62_key_press(&mut rt, rune::Key::Text(" ".into()), &mut clock);
    let cmds = drain_cmds(&mut rx);
    assert!(
        cmds.iter().any(|c| matches!(
            c,
            BackendCommand::App(AppAction::SetSubagentModel { model, allowed: false })
                if model == "anthropic/claude-opus"
        )),
        "X-148: Space on allowed chip must dispatch SetSubagentModel(allowed=false), got {cmds:?}"
    );
}

#[test]
fn t62_x148_default_model_picker_close_and_rows_keyboard_and_a11y() {
    let (mut st, mut rx) = settings_state();
    st.app.favorite_models.insert("anthropic/claude-opus".into());

    let k_ref = crate::theme_kit::build_kit_cached_for_state(&st);
    let t_ref = *k_ref.ext::<crate::theme_kit::PocketTokens>();
    let focus_ring_color = k_ref.c.border_focus;

    let mut rt = run(st);
    let _ = drain_cmds(&mut rx);

    // Open Default Model picker and check `settings-default-model-close` + `settings-dm-row-*`.
    scroll_into_view(&mut rt, "settings-workspace-scroll", "settings-default-model-picker");
    rt.click("settings-default-model-picker");
    let mut clock = 3.0;
    settle(&mut rt, clock);
    clock += 2.0;

    let close_el = t62_find_el(&rt, "settings-default-model-close");
    let dm_row_key = "settings-dm-row-all-anthropic-claude-opus";
    let dm_row = t62_find_el(&rt, dm_row_key);

    assert_eq!(close_el.role, "button", "X-148: picker close role button");
    assert!(close_el.focusable, "X-148: picker close focusable");
    assert!(
        (28.0..=44.0).contains(&close_el.rect[2]) && (28.0..=44.0).contains(&close_el.rect[3]),
        "X-148: picker close hit target must be 28-44 pt (36 pt shell target), got {:?}",
        close_el.rect
    );
    assert_eq!(close_el.radius, t_ref.r_control);
    let close_name = close_el
        .accessible_name
        .clone()
        .or(close_el.label.clone())
        .unwrap_or_default();
    assert_eq!(
        close_name, "Close picker",
        "X-148: `settings-default-model-close` must have accessible name \"Close picker\""
    );

    assert_eq!(dm_row.role, "button", "X-148: default model row role button");
    assert!(dm_row.focusable, "X-148: default model row focusable");
    assert_eq!(dm_row.radius, t_ref.r_row);
    assert!(
        dm_row.rect[2] >= 600.0 && dm_row.rect[3] >= 56.0,
        "X-148: default model row must have roomy desktop proportions, got {:?}",
        dm_row.rect
    );
    let dm_name = dm_row
        .accessible_name
        .clone()
        .or(dm_row.label.clone())
        .unwrap_or_default();
    assert!(
        dm_name.starts_with("Claude Opus"),
        "X-148: default model row name must start with display name, got {dm_name:?}"
    );

    // Zero structural a11y issues in the Default Model picker modal (drops from baseline 3 -> <= 2).
    let picker_issues = rt.a11y_audit();
    assert!(
        picker_issues.len() <= 2,
        "X-148: Default Model picker a11y count must drop below baseline 3 (got {}): {picker_issues:#?}",
        picker_issues.len()
    );
    let picker_bad: Vec<_> = picker_issues
        .iter()
        .filter(|i| {
            matches!(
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
        picker_bad.is_empty(),
        "X-148: Default Model picker must have zero structural a11y issues: {picker_bad:#?}"
    );

    // Tab to model row -> focus ring -> Return applies default model and sets pressed/checked state.
    let mut reached_dm_row = false;
    for _ in 0..40 {
        t62_key_press(&mut rt, rune::Key::Tab, &mut clock);
        if rt.presented_focus_key() == Some(dm_row_key) {
            reached_dm_row = true;
            break;
        }
    }
    assert!(
        reached_dm_row,
        "X-148: Tab must reach `{dm_row_key}`; focus = {:?}",
        rt.presented_focus_key()
    );
    assert!(
        t62_has_kit_focus_ring(&mut rt, clock, focus_ring_color),
        "X-148: focused `{dm_row_key}` must paint kit focus ring"
    );
    t62_key_press(&mut rt, rune::Key::Enter, &mut clock);
    let cmds = drain_cmds(&mut rx);
    assert!(
        cmds.iter().any(|c| matches!(
            c,
            BackendCommand::App(AppAction::UpdateServerSetting { key, .. }) if key == "defaultModel"
        )),
        "X-148: Return on default model row must dispatch UpdateServerSetting defaultModel, got {cmds:?}"
    );
    let a11y_after_pick: Value =
        serde_json::from_str(&rt.accessibility_json().to_string()).expect("valid a11y json");
    let picked_states = t62_find_a11y_node(&a11y_after_pick, dm_row_key)
        .expect("picked dm row in a11y")["states"]
        .as_array()
        .expect("states array");
    assert!(
        picked_states.iter().any(|s| s.as_str() == Some("checked")),
        "X-148: active default model row must expose checked/pressed state, got {picked_states:?}"
    );

    // Tab to `settings-default-model-close` -> focus ring -> Return closes picker.
    let mut reached_close = false;
    for _ in 0..40 {
        t62_key_press(&mut rt, rune::Key::Tab, &mut clock);
        if rt.presented_focus_key() == Some("settings-default-model-close") {
            reached_close = true;
            break;
        }
    }
    assert!(
        reached_close,
        "X-148: Tab must reach `settings-default-model-close`; focus = {:?}",
        rt.presented_focus_key()
    );
    assert!(
        t62_has_kit_focus_ring(&mut rt, clock, focus_ring_color),
        "X-148: focused `settings-default-model-close` must paint kit focus ring"
    );
    t62_key_press(&mut rt, rune::Key::Enter, &mut clock);
    settle(&mut rt, clock);
    assert!(
        !has_key(&rt, "settings-default-model-drawer"),
        "X-148: Return on `settings-default-model-close` must close the Default Model picker"
    );
}

#[test]
fn alpha7_settings_classifier_links_to_pocket_models_sheet() {
    let (mut st, mut rx) = settings_state();
    st.app.user.role = "owner".into();
    let mut rt = run(st);
    let _ = drain_cmds(&mut rx);

    scroll_into_view(
        &mut rt,
        "settings-workspace-scroll",
        "settings-clf-pocket-models",
    );
    let link = rt
        .elements()
        .into_iter()
        .find(|e| !e.exiting && e.key.as_deref() == Some("settings-clf-pocket-models"))
        .expect("settings-clf-pocket-models button");
    assert_eq!(link.role, "button");
    assert!(link.focusable);
    assert!(
        link.target[2] >= 24.0 && link.target[3] >= 24.0,
        "Pocket Models link must meet 24x24 hit target, got {}x{}",
        link.target[2],
        link.target[3]
    );
    let name = link.accessible_name.or(link.label).unwrap_or_default();
    assert_eq!(name, "Pocket Models");

    let bad: Vec<_> = rt
        .a11y_audit()
        .into_iter()
        .filter(|i| {
            i.key.as_deref() == Some("settings-clf-pocket-models")
                && matches!(
                    i.rule,
                    rune::A11yAuditRule::UnnamedControl
                        | rune::A11yAuditRule::LabelInNameMismatch
                        | rune::A11yAuditRule::SmallTarget
                        | rune::A11yAuditRule::FocusRoleMismatch
                )
        })
        .collect();
    assert!(
        bad.is_empty(),
        "Pocket Models link must have zero a11y audit issues: {bad:#?}"
    );

    assert!(has_text_ci(&rt, "Pulse Nano"));

    rt.click("settings-clf-pocket-models");
    settle(&mut rt, 4.0);
    assert_eq!(rt.state.app.active_modal, Some(ActiveModal::Hush));
    let cmds = drain_cmds(&mut rx);
    assert!(
        cmds.iter()
            .any(|c| matches!(c, BackendCommand::LoadHushStatus)),
        "opening Pocket Models from Settings must load Hush status, got {cmds:?}"
    );
    assert!(
        cmds.iter()
            .any(|c| matches!(c, BackendCommand::LoadLocalClassifier)),
        "opening Pocket Models from Settings must load local Pulse Nano status, got {cmds:?}"
    );
}

#[test]
fn desktop_dialog_roomy_layout_overflow_and_footer_across_viewports() {
    for viewport in [(860.0, 560.0), (1440.0, 900.0), (1920.0, 1080.0)] {
        // Server Settings sheet
        let (st, _rx) = settings_state();
        let mut rt = Runtime::new(st, crate::ui::render_root, viewport, Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.25);
        }

        let panel = rect_of(&rt, "settings-workspace-panel");
        let scroll = rect_of(&rt, "settings-workspace-scroll");
        let footer = rect_of(&rt, "settings-workspace-footer");
        let done = t62_find_el(&rt, "settings-workspace-done");

        if viewport.0 >= 1440.0 {
            assert!(
                panel[2] >= 760.0,
                "Settings panel should be roomy (>= 760 pt) at {viewport:?}, got {:.1}",
                panel[2]
            );
            assert!(
                panel[3] >= 660.0,
                "Settings panel should use generous height at {viewport:?}, got {:.1}",
                panel[3]
            );
        }
        assert!(
            panel[2] <= viewport.0 - 24.0 && panel[3] <= viewport.1 - 24.0,
            "Settings panel must stay clamped inside {viewport:?}, got {panel:?}"
        );
        assert!(
            scroll[1] + scroll[3] <= footer[1] + 1.5
                && footer[1] + footer[3] <= panel[1] + panel[3] + 1.5,
            "Settings scroll body must stay fixed above footer inside panel at {viewport:?}"
        );
        assert!(
            done.target[3] >= 36.0 && done.role == "button" && done.focusable,
            "Settings Done footer button must be >= 36 pt tall and focusable, got {:?}",
            done.target
        );
        assert!(
            done.rect[0] > footer[0] + footer[2] * 0.5,
            "Settings Done button must be right-aligned in footer"
        );
        assert_no_horizontal_overflow(
            &rt,
            "settings-workspace-panel",
            &format!("Settings desktop dialog {viewport:?}"),
        );

        // Clicking Done closes the modal cleanly.
        rt.click("settings-workspace-done");
        settle(&mut rt, 2.0);
        assert!(
            rt.state.app.active_modal.is_none(),
            "Settings Done button must close modal at {viewport:?}"
        );

        // Context & Auto-Compact sheet
        let (mut ctx_st, _ctx_rx) = settings_state();
        ctx_st.app.active_modal = Some(ActiveModal::ContextInfo);
        let mut ctx_rt = Runtime::new(
            ctx_st,
            crate::ui::render_root,
            viewport,
            Env::new(true, 1.0),
        );
        for step in 0..4 {
            ctx_rt.frame(step as f64 * 0.25);
        }
        let ctx_panel = rect_of(&ctx_rt, "ctx-enhanced-panel");
        let ctx_footer = rect_of(&ctx_rt, "ctx-enhanced-footer");
        let ctx_done = t62_find_el(&ctx_rt, "ctx-enhanced-done");
        if viewport.0 >= 1440.0 {
            assert!(
                ctx_panel[2] >= 640.0,
                "Context panel should be roomy (>= 640 pt) at {viewport:?}, got {:.1}",
                ctx_panel[2]
            );
        }
        assert!(
            ctx_done.target[3] >= 36.0 && ctx_done.rect[0] > ctx_footer[0] + ctx_footer[2] * 0.5,
            "Context Done button must be >= 36 pt tall and right-aligned"
        );
        assert_no_horizontal_overflow(
            &ctx_rt,
            "ctx-enhanced-panel",
            &format!("Context desktop dialog {viewport:?}"),
        );
    }
}
