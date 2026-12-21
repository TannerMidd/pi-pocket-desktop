//! T-40: Providers sheet parity (X-78: search, Signed in / Not configured groups, auth.json note,
//! subagent model chooser) and per-provider model refresh error display (X-117).

use pp_protocol::types::{ModelRefreshError, ModelRefreshResult, ModelSummary, ProviderRow};
use pp_state::{ActiveModal, AppAction};
use rune::{Env, Key, KeyEvent, Mods, Runtime};
use serde_json::json;

use crate::app_state::DesktopState;
use crate::text_flow::check::{assert_no_horizontal_overflow, rect_of};
use crate::worker::{BackendCommand, BackendEvent};

const VIEW: (f32, f32) = (1280.0, 800.0);

fn provider(id: &str, name: &str, configured: bool, needs_sign_in: Option<&str>) -> ProviderRow {
    serde_json::from_value(json!({
        "id": id,
        "name": name,
        "configured": configured,
        "apiKey": true,
        "oauth": Some("Sign in"),
        "models": 3,
        "needsSignIn": needs_sign_in,
    }))
    .expect("provider row")
}

fn three_provider_state() -> DesktopState {
    let mut st = DesktopState::new_with_demo(None, None, true);
    st.app.user.role = "owner".to_string();
    st.app.providers = vec![
        provider("openai", "OpenAI", true, None),
        provider("google", "Google", false, None),
        provider("anthropic", "Anthropic", true, None),
    ];
    st.app.custom_providers.clear();
    st.app.auth_flow = None;
    st.app.models = vec![
        ModelSummary {
            provider: "anthropic".into(),
            id: "claude-sonnet-4-6".into(),
            name: "Claude Sonnet 4.6".into(),
            context_window: 200_000,
            reasoning: true,
            images: true,
            levels: vec!["off".into(), "medium".into()],
            scoped: Some(false),
            sign_in: Some(false),
        },
        ModelSummary {
            provider: "openai".into(),
            id: "gpt-5.4".into(),
            name: "GPT-5.4".into(),
            context_window: 256_000,
            reasoning: true,
            images: true,
            levels: vec!["medium".into()],
            scoped: Some(false),
            sign_in: Some(false),
        },
    ]
    .into();
    st.app.server_meta.subagent_models = vec!["anthropic/claude-sonnet-4-6".into()];
    st.app.active_modal = Some(ActiveModal::Providers);
    st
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

fn count_text_contains(rt: &Runtime<DesktopState>, needle: &str) -> usize {
    rt.elements()
        .iter()
        .filter(|e| !e.exiting && e.text.as_deref().is_some_and(|t| t.contains(needle)))
        .count()
}

fn shows_text(rt: &Runtime<DesktopState>, needle: &str) -> bool {
    rt.elements()
        .iter()
        .any(|e| !e.exiting && e.text.as_deref() == Some(needle))
}

#[test]
fn t40_x78_three_providers_show_two_groups_and_single_auth_json_note() {
    let rt = run(three_provider_state());

    assert!(
        has_key(&rt, "providers-group-signed-in"),
        "X-78: Signed in group must render"
    );
    assert!(
        has_key(&rt, "providers-group-not-configured"),
        "X-78: Not configured group must render"
    );
    assert!(shows_text(&rt, "Signed in"), "X-78: Signed in header");
    assert!(
        shows_text(&rt, "Not configured"),
        "X-78: Not configured header"
    );
    assert!(
        shows_text(&rt, "2") && shows_text(&rt, "1"),
        "X-78: group counts (2 signed in, 1 not configured) must render"
    );

    // Web order: Signed in comes above Not configured, and rows sit inside their group.
    let signed_in = rect_of(&rt, "providers-group-signed-in");
    let not_configured = rect_of(&rt, "providers-group-not-configured");
    assert!(
        signed_in[1] < not_configured[1],
        "X-78: Signed in group ({signed_in:?}) must appear above Not configured ({not_configured:?})"
    );

    let anth = rect_of(&rt, "prov-row-anthropic");
    let openai = rect_of(&rt, "prov-row-openai");
    let google = rect_of(&rt, "prov-row-google");
    assert!(
        anth[1] >= signed_in[1] && anth[1] + anth[3] <= signed_in[1] + signed_in[3] + 1.0,
        "X-78: Anthropic must be inside Signed in group"
    );
    assert!(
        openai[1] >= signed_in[1] && openai[1] + openai[3] <= signed_in[1] + signed_in[3] + 1.0,
        "X-78: OpenAI must be inside Signed in group"
    );
    assert!(
        anth[1] < openai[1],
        "X-78: rows inside Signed in are sorted alphabetically (Anthropic before OpenAI)"
    );
    assert!(
        google[1] >= not_configured[1]
            && google[1] + google[3] <= not_configured[1] + not_configured[3] + 1.0,
        "X-78: Google must be inside Not configured group"
    );

    // The auth.json note renders exactly once.
    assert_eq!(
        count_text_contains(&rt, "~/.pi/agent/auth.json"),
        1,
        "X-78: auth.json note must render exactly once"
    );
    assert_eq!(
        count_text_contains(&rt, "Shared with Pi"),
        1,
        "X-78: Shared with Pi note must render exactly once"
    );
    assert_no_horizontal_overflow(&rt, "providers-panel", "T-40 three providers");
}

#[test]
fn t40_x78_auth_json_note_appears_once_without_signed_in_and_notes_non_owner() {
    let mut st = three_provider_state();
    st.app.user.role = "member".to_string();
    for p in &mut st.app.providers {
        p.configured = false;
    }
    let rt = run(st);

    assert!(
        !has_key(&rt, "providers-group-signed-in"),
        "X-78: empty Signed in group is omitted"
    );
    assert!(
        has_key(&rt, "providers-group-not-configured"),
        "X-78: Not configured group renders"
    );
    assert_eq!(
        count_text_contains(&rt, "~/.pi/agent/auth.json"),
        1,
        "X-78: auth.json note still renders once when nothing is signed in"
    );
    assert_eq!(
        count_text_contains(&rt, "only the owner can change them"),
        1,
        "X-78: non-owner note explains only the owner can change sign-ins"
    );
    assert!(
        !has_key(&rt, "providers-subagent-models"),
        "X-78: non-owner does not see owner-only subagent model settings"
    );
    assert!(!has_key(&rt, "providers-custom"));
    assert!(!has_key(&rt, "prov-apikey-anthropic"));
    assert_no_horizontal_overflow(&rt, "providers-panel", "T-40 non-owner unconfigured");
}

#[test]
fn t40_x78_typing_anth_leaves_only_matching_rows() {
    let mut rt = run(three_provider_state());

    rt.click_by_role_in("providers-panel", "textbox", "Search providers");
    settle(&mut rt, 2.0);
    for ch in "anth".chars() {
        rt.key(KeyEvent {
            key: Key::Text(ch.to_string()),
            mods: Mods::NONE,
        });
    }
    settle(&mut rt, 4.0);

    assert!(
        has_key(&rt, "prov-row-anthropic"),
        "X-78: Anthropic matches 'anth'"
    );
    assert!(
        !has_key(&rt, "prov-row-openai"),
        "X-78: OpenAI must be filtered out by 'anth'"
    );
    assert!(
        !has_key(&rt, "prov-row-google"),
        "X-78: Google must be filtered out by 'anth'"
    );
    assert!(
        !has_key(&rt, "providers-group-not-configured"),
        "X-78: empty Not configured group must be hidden when filtered out"
    );
    assert_no_horizontal_overflow(&rt, "providers-panel", "T-40 filtered search");

    // Clearing the search restores all 3 rows.
    rt.click("providers-search-clear");
    settle(&mut rt, 6.0);
    assert!(has_key(&rt, "prov-row-anthropic"));
    assert!(has_key(&rt, "prov-row-openai"));
    assert!(has_key(&rt, "prov-row-google"));

    // Case-insensitive id match (even when id differs from display name).
    rt.update(|st, _| {
        st.app
            .providers
            .push(provider("aws-bedrock", "Amazon Cloud", false, None));
        *st.providers_search_edit = rune::TextEdit::new("BEDROCK");
    });
    settle(&mut rt, 8.0);
    assert!(
        has_key(&rt, "prov-row-aws-bedrock"),
        "X-78: search must match provider id case-insensitively"
    );
    assert!(!has_key(&rt, "prov-row-anthropic"));
}

#[test]
fn t40_x78_subagent_models_chooser_shows_current_and_toggles() {
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let mut st = three_provider_state();
    st.cmd_tx = Some(tx);
    st.app.demo_mode = false;
    let mut rt = run(st);

    assert!(
        has_key(&rt, "providers-subagent-models"),
        "X-78: Subagent Models section must render for owner"
    );
    assert!(
        shows_text(&rt, "1 for subagents"),
        "X-78: current allowed subagent count must show"
    );
    assert!(
        has_key(&rt, "prov-subagent-model-anthropic/claude-sonnet-4-6"),
        "X-78: currently allowed model row shows"
    );
    assert!(
        has_key(&rt, "prov-subagent-model-openai/gpt-5.4"),
        "X-78: available model row shows in chooser"
    );

    // The chooser is visible on entry, independently of the provider list.
    rt.click("prov-subagent-filter-allowed");
    settle(&mut rt, 2.0);
    assert!(has_key(
        &rt,
        "prov-subagent-model-anthropic/claude-sonnet-4-6"
    ));
    assert!(!has_key(&rt, "prov-subagent-model-openai/gpt-5.4"));
    rt.click("prov-subagent-filter-all");
    settle(&mut rt, 3.0);
    rt.click_by_role_in("providers-panel", "textbox", "Find a model");
    rt.key(KeyEvent {
        key: Key::Text("GPT".into()),
        mods: Mods::NONE,
    });
    settle(&mut rt, 4.0);
    assert!(!has_key(
        &rt,
        "prov-subagent-model-anthropic/claude-sonnet-4-6"
    ));
    assert!(has_key(&rt, "prov-row-anthropic"));

    rt.click("prov-subagent-model-openai/gpt-5.4");
    settle(&mut rt, 5.0);

    assert!(
        rt.state
            .app
            .server_meta
            .subagent_models
            .contains(&"openai/gpt-5.4".to_string()),
        "X-78: clicking a model toggles it into subagent_models"
    );
    assert!(
        shows_text(&rt, "2 for subagents"),
        "X-78: summary count updates to 2 for subagents"
    );

    let mut sent = Vec::new();
    while let Ok(cmd) = rx.try_recv() {
        sent.push(cmd);
    }
    assert!(
        sent.iter().any(|cmd| matches!(
            cmd,
            BackendCommand::App(AppAction::SetSubagentModel { model, allowed: true })
                if model == "openai/gpt-5.4"
        )),
        "X-78: toggling a subagent model must dispatch AppAction::SetSubagentModel, got {sent:?}"
    );
    assert_no_horizontal_overflow(&rt, "providers-panel", "T-40 subagent models");
}

#[test]
fn compact_inline_providers_keeps_the_auth_note_clear_of_the_model_list() {
    let mut st = three_provider_state();
    st.run_named_action("model-picker");
    let mut rt = Runtime::new(
        st,
        crate::ui::render_root,
        (860.0, 560.0),
        Env::new(true, 1.0),
    );
    settle(&mut rt, 0.0);
    rt.click("model-picker-providers");
    settle(&mut rt, 1.0);
    let list = rect_of(&rt, "prov-subagent-scroll");
    let note = rect_of(&rt, "providers-auth-json-note");
    assert!(
        list[1] + list[3] <= note[1],
        "model list {list:?} overlaps note {note:?}"
    );
    assert_no_horizontal_overflow(&rt, "model-picker-panel", "compact inline Providers");
}

#[test]
fn provider_and_model_scroll_areas_are_independent_and_more_models_are_reachable() {
    let mut st = three_provider_state();
    for i in 0..30 {
        let mut model = st.app.models[0].clone();
        model.id = format!("test-{i}");
        st.app.models.push(model);
        st.app.providers.push(provider(
            &format!("p-{i}"),
            &format!("Test {i}"),
            false,
            None,
        ));
    }
    let mut rt = run(st);
    let controls = rect_of(&rt, "prov-subagent-controls");
    rt.update(|_, tx| tx.scroll_into_view_in("prov-subagent-scroll", "prov-subagent-next"));
    settle(&mut rt, 2.0);
    assert!(rt.scroll_offset_f64("prov-subagent-scroll").unwrap().1 > 0.0);
    assert_eq!(
        rt.scroll_offset_f64("providers-modal-scroll").unwrap().1,
        0.0
    );
    assert_eq!(controls, rect_of(&rt, "prov-subagent-controls"));
    rt.click("prov-subagent-next");
    settle(&mut rt, 3.0);
    assert!(has_key(&rt, "prov-subagent-model-anthropic/test-20"));
    assert!(rt.duplicate_keys().is_empty());
}

#[test]
fn provider_navigation_changes_only_the_detail_until_an_action_is_pressed() {
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let mut st = three_provider_state();
    st.cmd_tx = Some(tx);
    st.app.demo_mode = false;
    let mut rt = run(st);
    while rx.try_recv().is_ok() {}
    assert!(has_key(&rt, "prov-logout-anthropic"));
    rt.click("prov-row-openai");
    settle(&mut rt, 2.0);
    assert!(has_key(&rt, "prov-logout-openai"));
    assert!(!has_key(&rt, "prov-logout-anthropic"));
    rt.update(|_, tx| tx.focus("prov-row-openai", true));
    settle(&mut rt, 3.0);
    rt.key(KeyEvent {
        key: Key::Down,
        mods: Mods::NONE,
    });
    settle(&mut rt, 4.0);
    assert_eq!(rt.presented_focus_key(), Some("prov-row-google"));
    assert!(has_key(&rt, "prov-apikey-google"));
    assert!(!has_key(&rt, "prov-logout-google"));
    assert!(rx.try_recv().is_err());
    rt.click("prov-apikey-google");
    settle(&mut rt, 5.0);
    assert!(
        matches!(rx.try_recv(), Ok(BackendCommand::App(AppAction::ProviderLogin { provider_id, login_type }))
        if provider_id == "google" && login_type == "api_key")
    );
}

#[test]
fn t40_x117_refresh_error_shows_under_provider_row() {
    let mut st = three_provider_state();
    let err_text = "401 Unauthorized: token expired while fetching catalog";
    st.apply_backend_event(BackendEvent::ModelsRefreshed(ModelRefreshResult {
        added: 0,
        removed: 0,
        total: 12,
        offline: false,
        errors: vec![ModelRefreshError {
            provider: "anthropic".to_string(),
            message: err_text.to_string(),
        }],
    }));

    let mut rt = run(st);

    assert!(
        has_key(&rt, "prov-refresh-err-anthropic"),
        "X-117: per-provider refresh error must render for anthropic"
    );
    assert!(
        !has_key(&rt, "prov-refresh-err-openai"),
        "X-117: openai has no error"
    );
    assert!(
        !has_key(&rt, "prov-refresh-err-google"),
        "X-117: google has no error"
    );
    assert!(
        shows_text(&rt, err_text),
        "X-117: exact provider refresh error message must show"
    );

    let row_rect = rect_of(&rt, "prov-row-anthropic");
    let err_rect = rect_of(&rt, "prov-refresh-err-anthropic");
    let next_row_rect = rect_of(&rt, "prov-row-openai");
    assert!(
        err_rect[1] >= row_rect[1] + row_rect[3] - 1.0 && err_rect[1] < next_row_rect[1],
        "X-117: refresh error ({err_rect:?}) must appear directly under anthropic ({row_rect:?}) and above openai ({next_row_rect:?})"
    );
    assert_no_horizontal_overflow(&rt, "providers-panel", "T-40 refresh error");

    // A subsequent clean refresh clears the per-provider error.
    rt.update(|st, _| {
        st.apply_backend_event(BackendEvent::ModelsRefreshed(ModelRefreshResult {
            added: 1,
            removed: 0,
            total: 13,
            offline: false,
            errors: Vec::new(),
        }));
    });
    settle(&mut rt, 3.0);
    assert!(
        !has_key(&rt, "prov-refresh-err-anthropic"),
        "X-117: clean refresh must clear previous per-provider errors"
    );
}

#[test]
fn t40_x78_x117_needs_sign_in_comes_first_and_narrow_long_error_fits() {
    let mut st = three_provider_state();
    st.app.providers.push(provider(
        "copilot",
        "GitHub Copilot",
        true,
        Some("OAuth token expired — sign in again"),
    ));
    let long_err = "https://api.anthropic.com/v1/models/catalog/very-long-unbreakable-endpoint-token-failure-0123456789abcdef";
    st.apply_backend_event(BackendEvent::ModelsRefreshed(ModelRefreshResult {
        added: 0,
        removed: 0,
        total: 10,
        offline: false,
        errors: vec![ModelRefreshError {
            provider: "anthropic".to_string(),
            message: long_err.to_string(),
        }],
    }));

    let mut rt = Runtime::new(
        st,
        crate::ui::render_root,
        (800.0, 600.0),
        Env::new(true, 1.0),
    );
    for step in 0..4 {
        rt.frame(step as f64 * 0.5);
    }

    let needs = rect_of(&rt, "providers-group-needs-sign-in");
    let signed_in = rect_of(&rt, "providers-group-signed-in");
    let not_configured = rect_of(&rt, "providers-group-not-configured");
    assert!(
        needs[1] < signed_in[1] && signed_in[1] < not_configured[1],
        "X-78: web group order is Needs sign-in -> Signed in -> Not configured"
    );
    assert_eq!(
        count_text_contains(&rt, "~/.pi/agent/auth.json"),
        1,
        "X-78: auth.json note still renders once with all three groups present"
    );
    assert!(
        shows_text(&rt, long_err),
        "X-117: long unbreakable error text renders under provider row"
    );
    assert_no_horizontal_overflow(
        &rt,
        "providers-panel",
        "T-40 narrow 800x600 with long refresh error",
    );
}

#[test]
fn desktop_dialog_providers_roomy_layout_footer_and_viewports() {
    for viewport in [(860.0, 560.0), (1440.0, 900.0), (1920.0, 1080.0)] {
        let st = three_provider_state();
        let mut rt = Runtime::new(st, crate::ui::render_root, viewport, Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.25);
        }

        let panel = rect_of(&rt, "providers-panel");
        let scroll = rect_of(&rt, "providers-modal-scroll");
        let footer = rect_of(&rt, "providers-footer");
        let pane = rect_of(&rt, "providers-detail-scroll");
        let model = rect_of(&rt, "prov-subagent-model-anthropic/claude-sonnet-4-6");
        assert!(
            scroll[0] + scroll[2] <= pane[0] + 1.0,
            "rail must not overlap the detail pane"
        );
        assert!(
            model[1] >= pane[1] && model[1] + model[3] <= footer[1],
            "first model must be visible at {viewport:?}: {model:?}"
        );
        let done = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some("providers-done"))
            .expect("providers-done button");

        if viewport.0 >= 1440.0 {
            assert!(
                panel[2] >= 780.0,
                "Providers panel should be roomy (>= 780 pt) at {viewport:?}, got {:.1}",
                panel[2]
            );
        }
        assert!(
            panel[2] <= viewport.0 - 24.0 && panel[3] <= viewport.1 - 24.0,
            "Providers panel must stay clamped inside {viewport:?}, got {panel:?}"
        );
        assert!(
            scroll[1] + scroll[3] <= footer[1] + 1.5
                && footer[1] + footer[3] <= panel[1] + panel[3] + 1.5,
            "Providers scroll body must stay above fixed footer at {viewport:?}"
        );
        assert!(
            done.target[3] >= 36.0 && done.rect[0] > footer[0] + footer[2] * 0.5,
            "Providers Done button must be >= 36 pt tall and right-aligned"
        );
        assert_no_horizontal_overflow(
            &rt,
            "providers-panel",
            &format!("Providers desktop layout {viewport:?}"),
        );

        rt.click("providers-done");
        rt.frame(1.5);
        assert!(
            rt.state.app.active_modal.is_none(),
            "Providers Done button must close modal at {viewport:?}"
        );
    }
}
