use std::sync::Arc;
use std::time::Duration;

use pp_protocol::types::{
    DefaultModelSpec, DesktopTheme, GuardStatus, ModelSummary, ServerEvent, ThemeInfo,
};
use pp_state::{
    ActiveModal, AppAction, ConnectionStatus, LocalPrefs, MotionPref, QuoteStyle, ThemeLook,
};
use rune::{Env, Key, KeyEvent, Mods, Runtime};
use serde_json::json;
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};

use super::search::{filter_entries, search_entries};
use super::*;
use crate::app_state::{DesktopState, SettingsSection};
use crate::notify::{APP_NAME, FakeNotifier, NotifyCenter};
use crate::text_flow::check::{assert_no_horizontal_overflow, rect_of};
use crate::worker::{BackendCommand, BackendEvent};

const THEMES: &str = r##"[
  {"id":"pocket","name":"Pocket","builtIn":true,"css":["/themes/pocket/r1/theme.css"],
   "fonts":[],"rev":"r1","usable":true},
  {"id":"lantern","name":"Lantern","builtIn":true,"css":["/themes/lantern/r1/theme.css"],
   "colors":{"mode":"dark","background":"#211e1b","foreground":"#ddd3c4","accent":"#d0a463"},
   "fonts":[],"rev":"r1","usable":true}
]"##;

const NOTIFICATION_SWITCHES: [&str; 8] = [
    "notifications-in-app-completions",
    "notifications-enabled",
    "notifications-kind-done",
    "notifications-kind-approval",
    "notifications-kind-limit",
    "notifications-kind-stalled",
    "notifications-kind-mention",
    "notifications-kind-chat",
];

fn rich_state(
    role: &str,
) -> (
    DesktopState,
    UnboundedReceiver<BackendCommand>,
    Arc<FakeNotifier>,
) {
    let (tx, rx) = unbounded_channel();
    let mut st = DesktopState::new_with_demo(Some(tx), None, false);
    st.apply_scene("chat");
    st.app.demo_mode = false;
    st.app.connection_id = Some("conn-1".into());
    st.app.server_url = "http://127.0.0.1:8787".into();
    st.app.connection = ConnectionStatus::Connected {
        url: st.app.server_url.clone(),
    };
    st.app.user.id = "u-me".into();
    st.app.user.name = "Alice".into();
    st.app.user.role = role.into();
    st.set_prefs_saver_for_test(Duration::from_secs(3600), Arc::new(|_| Ok(())));

    let cid = st.app.active_session.unwrap_or(1);
    let room = st.app.rooms.entry(cid).or_default();
    room.header.id = cid;
    room.header.title = "Compare the two designs".into();
    room.agent.model = Some(pp_protocol::types::ModelRef {
        provider: "anthropic".into(),
        model_id: "claude-opus".into(),
    });
    st.app.active_session = Some(cid);

    st.app.models = vec![
        ModelSummary {
            provider: "anthropic".into(),
            id: "claude-opus".into(),
            name: "Claude Opus".into(),
            context_window: 200_000,
            reasoning: true,
            images: true,
            levels: vec!["off".into(), "low".into(), "high".into()],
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
            levels: vec![],
            scoped: Some(true),
            sign_in: None,
        },
    ];
    st.app.classifier_models = vec![pp_protocol::types::ClassifierModelOption {
        spec: "anthropic/claude-haiku".into(),
        name: "Claude Haiku".into(),
        provider: "anthropic".into(),
    }];
    st.app
        .favorite_models
        .insert("anthropic/claude-opus".into());

    st.app.server_meta.pocket_version = Some("0.36.4".into());
    st.app.server_meta.pip = true;
    st.app.server_meta.extensions = vec!["pocket-memory".into()];
    st.app.server_meta.default_model = Some(DefaultModelSpec {
        provider: "anthropic".into(),
        model_id: "claude-opus".into(),
        thinking_level: Some("high".into()),
    });
    st.app
        .server_meta
        .model_auto_compact_at
        .insert("anthropic/claude-opus".into(), 400_000);
    st.app.server_meta.subagent_models = vec!["anthropic/claude-opus".into()];
    st.app.server_meta.approval_rule = Some("anyone".into());
    st.app.server_meta.limit_wait_hours = 6;
    st.app.server_meta.worktrees_enabled = true;
    st.app.server_meta.worktree_cleanup_on_complete = true;
    st.app.server_meta.worktree_cleanup_delay_hours = 4;
    st.app.guard = GuardStatus {
        available: true,
        enabled: true,
        ready: true,
        ..GuardStatus::default()
    };
    st.app.server_meta.extra.insert(
        "themeDefault".into(),
        json!({"look": "pocket", "colors": "pocket-neutral"}),
    );
    let list: Vec<ThemeInfo> = serde_json::from_str(THEMES).expect("themes parse");
    st.apply_backend_event(BackendEvent::Server(ServerEvent::Themes(list)));
    st.app.desktop_theme = Some(DesktopTheme {
        name: "Omarchy".into(),
        wallpaper: true,
        ..DesktopTheme::default()
    });
    st.theme_id = "desktop".into();
    st.app.look = ThemeLook::Lantern;
    st.app.quote_reply = true;
    st.app.quote_style = QuoteStyle::Fade;
    st.app.tiling = true;

    let fake = Arc::new(FakeNotifier::new());
    st.notify = NotifyCenter::new(fake.clone());
    (st, rx, fake)
}

fn run(st: DesktopState, size: (f32, f32)) -> Runtime<DesktopState> {
    let mut rt = Runtime::new(st, crate::ui::render_root, size, Env::new(true, 1.0));
    rt.on_key = Some(crate::keys::on_key);
    for step in 0..6 {
        rt.frame(step as f64 * 0.25);
    }
    rt
}

fn frames(rt: &mut Runtime<DesktopState>, from: f64, count: u32) {
    for step in 0..count {
        rt.frame(from + f64::from(step) * 0.25);
    }
}

fn live(rt: &Runtime<DesktopState>, key: &str) -> Option<rune::ElementInfo> {
    rt.elements()
        .into_iter()
        .find(|e| !e.exiting && e.key.as_deref() == Some(key))
}

fn has_key(rt: &Runtime<DesktopState>, key: &str) -> bool {
    live(rt, key).is_some()
}

fn focus_within(rt: &Runtime<DesktopState>, wrapper_key: &str) -> bool {
    if rt.presented_focus_key() == Some(wrapper_key) {
        return true;
    }
    rt.elements()
        .into_iter()
        .any(|e| e.focused && !e.exiting && e.path.contains(&format!("/{wrapper_key}/")))
}

fn focused_path(rt: &Runtime<DesktopState>) -> String {
    rt.elements()
        .into_iter()
        .find(|e| e.focused && !e.exiting)
        .map(|e| format!("{} ({:?})", e.path, e.key))
        .unwrap_or_else(|| "nothing".into())
}

fn has_text(rt: &Runtime<DesktopState>, needle: &str) -> bool {
    rt.elements().iter().any(|e| {
        !e.exiting
            && e.text.as_deref().is_some_and(|t| {
                t.to_ascii_lowercase()
                    .contains(&needle.to_ascii_lowercase())
            })
    })
}

fn press_key(rt: &mut Runtime<DesktopState>, key: Key, clock: &mut f64) {
    rt.key(KeyEvent {
        key,
        mods: Mods::NONE,
    });
    *clock += 0.25;
    rt.frame(*clock);
}

fn press_shortcut(rt: &mut Runtime<DesktopState>, key: &str, mods: Mods, clock: &mut f64) {
    let ev = KeyEvent {
        key: Key::Text(key.into()),
        mods,
    };
    rt.update(move |st, tx| {
        assert!(crate::keys::on_key(st, &ev, tx), "the shortcut must run");
    });
    *clock += 0.25;
    rt.frame(*clock);
}

fn default_spec(st: &DesktopState) -> Option<(String, String, Option<String>)> {
    st.app.server_meta.default_model.as_ref().map(|d| {
        (
            d.provider.clone(),
            d.model_id.clone(),
            d.thinking_level.clone(),
        )
    })
}

fn drain_cmds(rx: &mut UnboundedReceiver<BackendCommand>) -> Vec<BackendCommand> {
    let mut out = Vec::new();
    while let Ok(cmd) = rx.try_recv() {
        out.push(cmd);
    }
    out
}

fn all_in_scroll(rt: &Runtime<DesktopState>, keys: &[&str], label: &str) {
    let scroll = rect_of(rt, SCROLL_KEY);
    for key in keys {
        let r = rect_of(rt, key);
        assert!(
            r[1] >= scroll[1] - 1.0 && r[1] + r[3] <= scroll[1] + scroll[3] + 1.0,
            "{label}: `{key}` must be visible above the fold; rect={r:?} scroll={scroll:?}"
        );
    }
}

#[test]
fn workspace_layout_1920_notifications_and_runtime_fit_without_scrolling() {
    let (mut st, _rx, _fake) = rich_state("owner");
    st.open_settings_section(SettingsSection::Notifications);
    let rt = run(st, (1920.0, 1080.0));

    let panel = rt.presented("settings-workspace-panel").unwrap().0;
    assert!((panel[2] - 1040.0).abs() <= 1.0, "panel width {panel:?}");
    assert!((panel[3] - 820.0).abs() <= 1.0, "panel height {panel:?}");
    assert!(
        (panel[0] - (1920.0 - panel[2]) * 0.5).abs() <= 1.5,
        "centered x {panel:?}"
    );
    assert!(
        (panel[1] - (1080.0 - panel[3]) * 0.5).abs() <= 1.5,
        "centered y {panel:?}"
    );
    assert_no_horizontal_overflow(&rt, "settings-workspace-panel", "1920 Notifications");
    assert!(
        rt.duplicate_keys().is_empty(),
        "duplicate keys: {:?}",
        rt.duplicate_keys()
    );

    let sidebar = rect_of(&rt, "settings-workspace-sidebar");
    assert!(
        (sidebar[2] - 240.0).abs() <= 1.0,
        "sidebar width {sidebar:?}"
    );
    for section in SettingsSection::ALL {
        let nav =
            live(&rt, &section.nav_key()).unwrap_or_else(|| panic!("missing nav {}", section.id()));
        assert_eq!(nav.role, "tab", "{} nav role", section.id());
        assert!(nav.focusable, "{} nav focusable", section.id());
        let name = nav.accessible_name.or(nav.label).unwrap_or_default();
        assert_eq!(
            name,
            section.title(),
            "{} nav accessible name",
            section.id()
        );
    }
    let back_el = live(&rt, "settings-workspace-back").expect("back button");
    assert_eq!(back_el.role, "button");
    assert!(back_el.focusable);
    let back = rect_of(&rt, "settings-workspace-back");
    let scroll = rect_of(&rt, SCROLL_KEY);
    let footer = rect_of(&rt, "settings-workspace-footer");
    let test = rect_of(&rt, "notifications-send-test");
    assert!(back[1] + back[3] <= scroll[1] + 1.0);
    assert!(scroll[1] + scroll[3] <= footer[1] + 1.0);
    assert!(test[1] + test[3] <= panel[1] + panel[3] + 1.0);
    assert!(
        footer[1] + footer[3] <= panel[1] + panel[3] + 1.0,
        "footer inside panel"
    );
    let max = rt.scroll_max_f64(SCROLL_KEY).unwrap().1;
    assert!(
        max <= 0.5,
        "Notifications must fit at 1920x1080; scroll max={max}"
    );
    all_in_scroll(&rt, &NOTIFICATION_SWITCHES, "Notifications 1920");
    for key in NOTIFICATION_SWITCHES {
        let el = live(&rt, key).unwrap_or_else(|| panic!("missing {key}"));
        assert_eq!(el.role, "button", "{key} role");
        assert!(el.focusable, "{key} focusable");
    }
    drop(rt);

    // Guard & Runtime also fits without scrolling at 1920x1080.
    let (mut st, _rx, _fake) = rich_state("owner");
    st.open_settings_section(SettingsSection::Runtime);
    let rt = run(st, (1920.0, 1080.0));
    let scroll = rect_of(&rt, SCROLL_KEY);
    let footer = rect_of(&rt, "settings-workspace-footer");
    assert!(scroll[1] + scroll[3] <= footer[1] + 1.0);
    assert_no_horizontal_overflow(&rt, "settings-workspace-panel", "1920 Runtime");
    let max = rt.scroll_max_f64(SCROLL_KEY).unwrap().1;
    assert!(
        max <= 0.5,
        "Runtime must fit at 1920x1080; scroll max={max}"
    );
    let keys = [
        "settings-approval-rule-anyone",
        "settings-limit-wait-6",
        "settings-wt-enabled",
        "settings-wt-cleanup",
        "settings-wt-delay-4",
    ];
    all_in_scroll(&rt, &keys, "Runtime 1920");
    assert!(has_key(&rt, "settings-workspace-done"));
}

#[test]
fn workspace_860x560_large_font_scrolls_internally_with_fixed_chrome() {
    for section in SettingsSection::ALL {
        let (mut st, _rx, _fake) = rich_state("owner");
        st.app.font_size = 20.0;
        st.app.motion = MotionPref::Reduced;
        st.open_settings_section(section);
        let mut rt = run(st, (860.0, 560.0));

        let panel = rt.presented("settings-workspace-panel").unwrap().0;
        assert!(panel[0] >= 23.5, "{section:?}: panel x {panel:?}");
        assert!(panel[1] >= 23.5, "{section:?}: panel y {panel:?}");
        assert!(
            panel[0] + panel[2] <= 860.0 - 23.5,
            "{section:?}: panel right {panel:?}"
        );
        assert!(
            panel[1] + panel[3] <= 560.0 - 23.5,
            "{section:?}: panel bottom {panel:?}"
        );
        assert_no_horizontal_overflow(
            &rt,
            "settings-workspace-panel",
            &format!("860x560 font20 {section:?}"),
        );
        assert_no_horizontal_overflow(
            &rt,
            SCROLL_KEY,
            &format!("860x560 font20 {section:?} scroll"),
        );
        assert!(
            rt.duplicate_keys().is_empty(),
            "{section:?}: duplicate keys {:?}",
            rt.duplicate_keys()
        );

        let header = rect_of(&rt, "settings-workspace-header");
        let back = rect_of(&rt, "settings-workspace-back");
        let scroll = rect_of(&rt, SCROLL_KEY);
        let footer = rect_of(&rt, "settings-workspace-footer");
        let action_key = if section == SettingsSection::Notifications {
            "notifications-send-test"
        } else {
            "settings-workspace-done"
        };
        let action = rect_of(&rt, action_key);
        assert!(back[1] >= header[1] && back[1] + back[3] <= header[1] + header[3] + 1.0);
        assert!(
            header[1] + header[3] <= scroll[1] + 1.0,
            "{section:?}: header above scroll"
        );
        assert!(
            scroll[1] + scroll[3] <= footer[1] + 1.0,
            "{section:?}: scroll above footer"
        );
        assert!(
            footer[1] + footer[3] <= panel[1] + panel[3] + 1.0,
            "{section:?}: footer in panel"
        );
        assert!(
            action[1] >= footer[1] - 1.0 && action[1] + action[3] <= footer[1] + footer[3] + 1.0
        );
        assert!(
            action[3] >= 24.0,
            "{section:?}: footer action target {action:?}"
        );

        let max = rt.scroll_max_f64(SCROLL_KEY).unwrap().1;
        if matches!(
            section,
            SettingsSection::Notifications | SettingsSection::Appearance | SettingsSection::Models
        ) {
            assert!(
                max > 0.5,
                "{section:?}: long pane must scroll at 860x560/font20, max={max}"
            );
        }
        if max > 0.5 {
            rt.update(|_, tx| tx.scroll_to_bottom_instant(SCROLL_KEY));
            frames(&mut rt, 2.0, 3);
            assert!(rt.scroll_offset_f64(SCROLL_KEY).unwrap().1 > 0.0);
            assert_eq!(
                rect_of(&rt, "settings-workspace-header"),
                header,
                "{section:?}: fixed header"
            );
            assert_eq!(
                rect_of(&rt, "settings-workspace-footer"),
                footer,
                "{section:?}: fixed footer"
            );
            assert_eq!(
                rect_of(&rt, "settings-workspace-back"),
                back,
                "{section:?}: fixed back"
            );
        }
        assert_no_horizontal_overflow(
            &rt,
            "settings-workspace-panel",
            &format!("860x560 scrolled {section:?}"),
        );
    }
}

#[test]
fn direct_entries_named_actions_category_switching_and_focus_return() {
    // Direct enum assignments keep their category intent.
    for (modal, panel_key) in [
        (ActiveModal::Settings, "settings-panel-notifications"),
        (ActiveModal::Notifications, "settings-panel-notifications"),
        (ActiveModal::Appearance, "settings-panel-appearance"),
    ] {
        let (mut st, _rx, _fake) = rich_state("owner");
        st.app.active_modal = Some(modal);
        let rt = run(st, (1440.0, 900.0));
        assert!(has_key(&rt, panel_key), "{modal:?} must open {panel_key}");
        assert!(has_key(&rt, "settings-workspace-panel"));
    }

    // Named actions map to the correct section and deep links focus their target.
    let (mut st, _rx, _fake) = rich_state("owner");
    st.run_named_action("appearance");
    assert_eq!(st.app.active_modal, Some(ActiveModal::Appearance));
    st.run_named_action("settings");
    assert_eq!(st.app.active_modal, Some(ActiveModal::Settings));
    assert_eq!(st.settings_ws.section, SettingsSection::Notifications);
    st.run_named_action("notifications");
    assert_eq!(st.app.active_modal, Some(ActiveModal::Notifications));
    st.run_named_action("worktree-settings");
    assert_eq!(st.app.active_modal, Some(ActiveModal::Settings));
    assert_eq!(st.settings_ws.section, SettingsSection::Runtime);
    let rt = run(st, (1440.0, 900.0));
    assert!(has_key(&rt, "settings-panel-runtime"));
    assert_eq!(
        rt.presented_focus_key(),
        Some("settings-wt-enabled"),
        "worktree-settings deep link must focus Git worktrees"
    );
    drop(rt);

    let (mut st, _rx, _fake) = rich_state("owner");
    st.run_named_action("default-model");
    assert_eq!(st.app.active_modal, Some(ActiveModal::Settings));
    assert_eq!(st.settings_ws.section, SettingsSection::Models);
    assert!(st.settings_ws.default_model_open);
    let rt = run(st, (1440.0, 900.0));
    assert!(has_key(&rt, "settings-default-model-drawer"));
    assert!(!has_key(&rt, "settings-default-model-modal-panel"));
    assert!(
        focus_within(&rt, "settings-default-model-filter"),
        "default-model deep link must focus the inline filter; focus={}",
        focused_path(&rt)
    );
    drop(rt);

    // Category rail: pointer, arrow keys, and search reset.
    let (mut st, _rx, _fake) = rich_state("owner");
    st.open_settings_section(SettingsSection::Notifications);
    st.settings_ws.search_edit.replace_text("worktree");
    let mut rt = run(st, (1440.0, 900.0));
    rt.click("settings-nav-models");
    frames(&mut rt, 2.0, 3);
    assert_eq!(rt.state.settings_ws.section, SettingsSection::Models);
    assert!(has_key(&rt, "settings-panel-models"));
    assert_eq!(
        rt.state.settings_ws.search_query(),
        "",
        "switching category clears filter"
    );

    rt.update(|_, tx| tx.focus("settings-nav-models", true));
    frames(&mut rt, 2.5, 2);
    let mut clock = 3.0;
    press_key(&mut rt, Key::Down, &mut clock);
    assert_eq!(rt.state.settings_ws.section, SettingsSection::Runtime);
    assert_eq!(rt.presented_focus_key(), Some("settings-nav-runtime"));
    assert!(has_key(&rt, "settings-panel-runtime"));
    press_key(&mut rt, Key::Home, &mut clock);
    assert_eq!(rt.state.settings_ws.section, SettingsSection::Notifications);
    assert_eq!(rt.presented_focus_key(), Some("settings-nav-notifications"));
    press_key(&mut rt, Key::End, &mut clock);
    assert_eq!(rt.state.settings_ws.section, SettingsSection::Runtime);
    drop(rt);

    // Focus returns to the opener (rail Settings), not the composer.
    let (st, _rx, _fake) = rich_state("owner");
    let mut rt = run(st, (1440.0, 900.0));
    rt.update(|_, tx| tx.focus("rail-settings", true));
    frames(&mut rt, 2.0, 3);
    assert_eq!(rt.presented_focus_key(), Some("rail-settings"));
    let mut clock = 3.0;
    press_key(&mut rt, Key::Enter, &mut clock);
    assert_eq!(rt.state.app.active_modal, Some(ActiveModal::Settings));
    press_key(&mut rt, Key::Escape, &mut clock);
    assert!(rt.state.app.active_modal.is_none());
    assert_eq!(
        rt.presented_focus_key(),
        Some("rail-settings"),
        "closing workspace returns focus to its opener"
    );
    assert!(
        !rt.state.composer_edit.focused,
        "must not force composer over opener"
    );
}

#[test]
fn direct_appearance_and_notifications_entries_switch_categories_and_focus() {
    // Direct Appearance entry: clicking a category normalizes the modal and runs entry hooks.
    let (mut st, mut rx, _fake) = rich_state("owner");
    st.auto_compact_edit.replace_text("stale");
    st.run_named_action("appearance");
    assert_eq!(st.app.active_modal, Some(ActiveModal::Appearance));
    let mut rt = run(st, (1440.0, 900.0));
    assert!(has_key(&rt, "settings-panel-appearance"));
    rt.click("settings-nav-models");
    frames(&mut rt, 2.0, 4);
    assert_eq!(
        rt.state.app.active_modal,
        Some(ActiveModal::Settings),
        "switching category must normalize the modal route"
    );
    assert_eq!(rt.state.settings_ws.section, SettingsSection::Models);
    assert!(has_key(&rt, "settings-panel-models"));
    assert!(!has_key(&rt, "settings-panel-appearance"));
    assert_eq!(
        rt.state.auto_compact_edit.text, "400k",
        "switching into Models from direct Appearance must sync auto-compact input"
    );
    let cmds = drain_cmds(&mut rx);
    assert!(
        cmds.iter()
            .any(|c| matches!(c, BackendCommand::App(AppAction::LoadProviders))),
        "switching into Models must dispatch LoadProviders, got {cmds:?}"
    );
    drop(rt);

    // Direct Appearance entry: arrow/End navigation switches category and focus.
    let (st, _rx, _fake) = rich_state("owner");
    let mut rt = run(st, (1440.0, 900.0));
    rt.update(|s, tx| {
        s.app.active_modal = Some(ActiveModal::Appearance);
        tx.focus("settings-nav-appearance", true);
    });
    frames(&mut rt, 2.0, 3);
    let mut clock = 3.0;
    press_key(&mut rt, Key::End, &mut clock);
    assert_eq!(
        rt.state.app.active_modal,
        Some(ActiveModal::Settings),
        "arrow navigation from direct Appearance normalizes the modal"
    );
    assert_eq!(rt.state.settings_ws.section, SettingsSection::Runtime);
    assert!(has_key(&rt, "settings-panel-runtime"));
    assert_eq!(rt.presented_focus_key(), Some("settings-nav-runtime"));
    drop(rt);

    // Direct Appearance entry: search navigation switches to Runtime and focuses the target.
    let (st, _rx, _fake) = rich_state("owner");
    let mut rt = run(st, (1440.0, 900.0));
    rt.update(|s, tx| {
        s.app.active_modal = Some(ActiveModal::Appearance);
        tx.focus("settings-search-input", true);
    });
    frames(&mut rt, 2.0, 3);
    let mut clock = 3.0;
    press_key(
        &mut rt,
        Key::Text("Enable Git Worktrees".into()),
        &mut clock,
    );
    press_key(&mut rt, Key::Enter, &mut clock);
    frames(&mut rt, 4.0, 4);
    assert_eq!(rt.state.app.active_modal, Some(ActiveModal::Settings));
    assert_eq!(rt.state.settings_ws.section, SettingsSection::Runtime);
    assert!(has_key(&rt, "settings-panel-runtime"));
    assert_eq!(
        rt.presented_focus_key(),
        Some("settings-wt-enabled"),
        "search navigation from direct Appearance must focus the target"
    );
    drop(rt);

    // Direct Notifications entry: clicking Models normalizes, loads models, and stays on Models.
    let (mut st, mut rx, _fake) = rich_state("owner");
    st.auto_compact_edit.replace_text("stale");
    st.run_named_action("notifications");
    assert_eq!(st.app.active_modal, Some(ActiveModal::Notifications));
    let mut rt = run(st, (1440.0, 900.0));
    assert!(has_key(&rt, "settings-panel-notifications"));
    rt.click("settings-nav-models");
    frames(&mut rt, 2.0, 4);
    assert_eq!(rt.state.app.active_modal, Some(ActiveModal::Settings));
    assert_eq!(rt.state.settings_ws.section, SettingsSection::Models);
    assert!(has_key(&rt, "settings-panel-models"));
    assert_eq!(rt.state.auto_compact_edit.text, "400k");
    let cmds = drain_cmds(&mut rx);
    assert!(
        cmds.iter()
            .any(|c| matches!(c, BackendCommand::App(AppAction::LoadProviders))),
        "switching from direct Notifications to Models must dispatch LoadProviders, got {cmds:?}"
    );
    drop(rt);

    // Direct Notifications entry: arrow Down switches to Appearance and normalizes.
    let (st, _rx, _fake) = rich_state("owner");
    let mut rt = run(st, (1440.0, 900.0));
    rt.update(|s, tx| {
        s.app.active_modal = Some(ActiveModal::Notifications);
        tx.focus("settings-nav-notifications", true);
    });
    frames(&mut rt, 2.0, 3);
    let mut clock = 3.0;
    press_key(&mut rt, Key::Down, &mut clock);
    assert_eq!(rt.state.app.active_modal, Some(ActiveModal::Settings));
    assert_eq!(rt.state.settings_ws.section, SettingsSection::Appearance);
    assert!(has_key(&rt, "settings-panel-appearance"));
    assert_eq!(rt.presented_focus_key(), Some("settings-nav-appearance"));
    drop(rt);

    // Direct Notifications entry: search navigation reaches Models and focuses the control.
    let (mut st, mut rx, _fake) = rich_state("owner");
    st.auto_compact_edit.replace_text("stale");
    st.run_named_action("notifications");
    let mut rt = run(st, (1440.0, 900.0));
    rt.update(|_, tx| tx.focus("settings-search-input", true));
    frames(&mut rt, 2.0, 3);
    let mut clock = 3.0;
    press_key(
        &mut rt,
        Key::Text("Use project, last picked".into()),
        &mut clock,
    );
    press_key(&mut rt, Key::Enter, &mut clock);
    frames(&mut rt, 4.0, 4);
    assert_eq!(rt.state.app.active_modal, Some(ActiveModal::Settings));
    assert_eq!(rt.state.settings_ws.section, SettingsSection::Models);
    assert!(has_key(&rt, "settings-panel-models"));
    assert_eq!(rt.state.auto_compact_edit.text, "400k");
    assert_eq!(
        rt.presented_focus_key(),
        Some("settings-default-model-clear")
    );
    let cmds = drain_cmds(&mut rx);
    assert!(
        cmds.iter()
            .any(|c| matches!(c, BackendCommand::App(AppAction::LoadProviders))),
        "search navigation into Models must dispatch LoadProviders, got {cmds:?}"
    );
}

fn seed_workspace_transients(st: &mut DesktopState) {
    st.open_settings_default_model();
    st.settings_ws.search_edit.replace_text("default");
    st.settings_ws.default_model_filter.replace_text("claude");
}

fn assert_workspace_transients_reset(st: &DesktopState, label: &str) {
    assert_eq!(
        st.settings_ws.section,
        SettingsSection::Notifications,
        "{label}: section resets"
    );
    assert_eq!(st.settings_ws.search_query(), "", "{label}: search resets");
    assert!(
        !st.settings_ws.default_model_open,
        "{label}: inline drawer closes"
    );
    assert_eq!(
        st.settings_ws.default_model_filter.text, "",
        "{label}: drawer filter resets"
    );
    assert!(
        st.settings_ws.pending_focus.is_none(),
        "{label}: pending focus clears"
    );
}

#[test]
fn leaving_workspace_via_other_modal_events_actions_and_overlays_resets_transients() {
    // Backend ThemeEditOpened closes the modal (server theme Edit with Pi) and resets.
    let (mut st, _rx, _fake) = rich_state("owner");
    seed_workspace_transients(&mut st);
    st.apply_backend_event(BackendEvent::ThemeEditOpened {
        conv_id: 1,
        draft: "edit this theme".into(),
    });
    assert_eq!(st.app.active_modal, None);
    assert_workspace_transients_reset(&st, "ThemeEditOpened");
    // A later direct Settings entry opens the default Notifications section, not stale Models.
    st.app.active_modal = Some(ActiveModal::Settings);
    let rt = run(st, (1440.0, 900.0));
    assert!(has_key(&rt, "settings-panel-notifications"));
    assert!(!has_key(&rt, "settings-default-model-drawer"));
    drop(rt);

    // Gallery review start and failure with a conversation close the modal and reset.
    let (mut st, _rx, _fake) = rich_state("owner");
    seed_workspace_transients(&mut st);
    st.apply_backend_event(BackendEvent::GalleryReviewStarted { conv_id: 42 });
    assert_eq!(st.app.active_modal, None);
    assert_workspace_transients_reset(&st, "GalleryReviewStarted");
    seed_workspace_transients(&mut st);
    st.apply_backend_event(BackendEvent::GalleryReviewFailed {
        name: "review".into(),
        conv_id: Some(42),
        error: "failed".into(),
    });
    assert_eq!(st.app.active_modal, None);
    assert_workspace_transients_reset(&st, "GalleryReviewFailed");

    // Local CreateSession action clears the modal and resets.
    let (mut st, _rx, _fake) = rich_state("owner");
    seed_workspace_transients(&mut st);
    st.app.demo_mode = true;
    st.dispatch(AppAction::CreateSession {
        cwd: "/tmp/project".into(),
        title: None,
        worktree: false,
    });
    assert_eq!(st.app.active_modal, None);
    assert_workspace_transients_reset(&st, "CreateSession");

    // Opening an overlay replaces the workspace and resets.
    let (mut st, _rx, _fake) = rich_state("owner");
    seed_workspace_transients(&mut st);
    st.open_overlay(crate::app_state::Overlay::HistorySearch);
    assert_eq!(st.app.active_modal, None);
    assert_workspace_transients_reset(&st, "open_overlay");

    // Named action leaving the workspace for another modal resets.
    let (mut st, _rx, _fake) = rich_state("owner");
    seed_workspace_transients(&mut st);
    st.run_named_action("hooks");
    assert_eq!(st.app.active_modal, Some(ActiveModal::Hooks));
    assert_workspace_transients_reset(&st, "named action hooks");

    // Pocket Models from the Models pane leaves Settings for Hush and resets.
    let (mut st, _rx, _fake) = rich_state("owner");
    st.open_settings_section(SettingsSection::Models);
    st.settings_ws.default_model_open = true;
    st.settings_ws.default_model_filter.replace_text("claude");
    let mut rt = run(st, (1440.0, 900.0));
    for _ in 0..20 {
        let body = rect_of(&rt, SCROLL_KEY);
        let target = rect_of(&rt, "settings-clf-pocket-models");
        if target[1] >= body[1] && target[1] + target[3] <= body[1] + body[3] {
            break;
        }
        rt.wheel(body[0] + body[2] * 0.5, body[1] + body[3] * 0.5, -160.0);
        rt.frame(2.0);
    }
    rt.click("settings-clf-pocket-models");
    frames(&mut rt, 3.0, 4);
    assert_eq!(rt.state.app.active_modal, Some(ActiveModal::Hush));
    assert_workspace_transients_reset(&rt.state, "Pocket Models button");
}

#[test]
fn esc_stages_search_drawer_close_and_launcher_overlay_does_not_close_workspace() {
    let (mut st, _rx, _fake) = rich_state("owner");
    st.open_settings_section(SettingsSection::Notifications);
    let mut rt = run(st, (1440.0, 900.0));

    // `/` focuses the filter when no text edit has focus.
    rt.update(|_, tx| tx.focus("settings-nav-notifications", true));
    frames(&mut rt, 2.0, 2);
    let mut clock = 3.0;
    press_key(&mut rt, Key::Text("/".into()), &mut clock);
    assert!(
        focus_within(&rt, "settings-search-input"),
        "`/` must focus the search field; focus={}",
        focused_path(&rt)
    );
    assert_eq!(
        rt.state.settings_ws.search_query(),
        "",
        "`/` is not typed into the filter"
    );
    press_key(
        &mut rt,
        Key::Text("Enable Git Worktrees".into()),
        &mut clock,
    );
    assert_eq!(rt.state.settings_ws.search_query(), "Enable Git Worktrees");
    assert!(has_key(&rt, "settings-search-results"));

    // Esc clears search first and keeps the workspace open.
    press_key(&mut rt, Key::Escape, &mut clock);
    assert_eq!(rt.state.settings_ws.search_query(), "");
    assert_eq!(rt.state.app.active_modal, Some(ActiveModal::Settings));
    assert!(
        focus_within(&rt, "settings-search-input"),
        "Esc after clearing search returns focus to the filter; focus={}",
        focused_path(&rt)
    );

    // Next Esc closes the workspace (empty filter).
    press_key(&mut rt, Key::Escape, &mut clock);
    assert!(rt.state.app.active_modal.is_none());
    drop(rt);

    // Inline disclosure unwinds before search and workspace.
    let (mut st, _rx, _fake) = rich_state("owner");
    st.open_settings_default_model();
    let mut rt = run(st, (1440.0, 900.0));
    assert!(has_key(&rt, "settings-default-model-drawer"));
    let mut clock = 2.0;
    press_key(&mut rt, Key::Escape, &mut clock);
    assert!(!has_key(&rt, "settings-default-model-drawer"));
    assert_eq!(rt.state.app.active_modal, Some(ActiveModal::Settings));
    assert_eq!(
        rt.presented_focus_key(),
        Some("settings-default-model-picker")
    );
    press_key(&mut rt, Key::Escape, &mut clock);
    assert!(rt.state.app.active_modal.is_none());
    drop(rt);

    // Mod+K launcher over the workspace owns Escape; the workspace stays open underneath.
    let (mut st, _rx, _fake) = rich_state("owner");
    st.open_settings_section(SettingsSection::Notifications);
    let mut rt = run(st, (1440.0, 900.0));
    rt.update(|_, tx| tx.focus("settings-search-input", true));
    frames(&mut rt, 2.0, 2);
    let mut clock = 3.0;
    press_shortcut(&mut rt, "k", Mods::CMD, &mut clock);
    frames(&mut rt, 4.0, 4);
    assert!(rt.state.app.launcher_open, "Mod+K opens the launcher");
    assert_eq!(rt.state.app.active_modal, Some(ActiveModal::Settings));
    clock += 1.0;
    press_key(&mut rt, Key::Escape, &mut clock);
    assert!(!rt.state.app.launcher_open, "first Esc closes launcher");
    assert_eq!(
        rt.state.app.active_modal,
        Some(ActiveModal::Settings),
        "Esc on launcher must not close the workspace underneath"
    );
    clock += 1.0;
    press_key(&mut rt, Key::Escape, &mut clock);
    assert!(
        rt.state.app.active_modal.is_none(),
        "second Esc closes workspace"
    );
}

#[test]
fn workspace_reduced_motion_opens_and_closes_instantly() {
    let (mut st, _rx, _fake) = rich_state("owner");
    st.app.motion = MotionPref::Reduced;
    st.open_settings_section(SettingsSection::Notifications);
    let mut rt = Runtime::new(
        st,
        crate::ui::render_root,
        (1440.0, 900.0),
        Env::new(true, 1.0),
    );
    rt.on_key = Some(crate::keys::on_key);
    rt.frame(0.0);
    assert!(
        (rt.presented("settings-workspace-panel").unwrap().1 - 1.0).abs() < 0.001,
        "reduced motion shows the workspace panel on the first frame"
    );
    assert!(
        (rt.presented_pose("settings-workspace-panel")
            .unwrap()
            .scale()
            - 1.0)
            .abs()
            < 0.001,
        "reduced motion uses no entrance scale"
    );
    rt.key(KeyEvent {
        key: Key::Escape,
        mods: Mods::NONE,
    });
    rt.frame(0.0);
    assert!(
        !has_key(&rt, "settings-workspace-layer"),
        "closes without exit animation"
    );
    assert_eq!(
        rt.next_wake(),
        None,
        "reduced motion leaves no idle animation wake"
    );
}

#[test]
fn notifications_defaults_os_off_semantics_local_save_and_test() {
    let (mut st, _rx, fake) = rich_state("owner");
    assert!(
        !st.app.notify_prefs.in_app_completions,
        "in-app pop-ups default off"
    );
    assert!(st.app.notify_prefs.enabled, "OS alerts default on");
    st.open_settings_section(SettingsSection::Notifications);
    let mut rt = run(st, (1440.0, 900.0));

    for key in NOTIFICATION_SWITCHES {
        let el = live(&rt, key).unwrap_or_else(|| panic!("missing {key}"));
        assert_eq!(el.role, "button", "{key} role");
        assert!(el.focusable, "{key} focusable");
    }

    // Turn Pi finished off; saved locally.
    rt.click("notifications-kind-done");
    frames(&mut rt, 2.0, 3);
    assert!(!rt.state.app.notify_prefs.done);
    let saved: LocalPrefs = rt.state.to_local_prefs();
    assert!(!saved.notify.done);
    assert!(saved.notify.enabled, "OS master remains on until toggled");

    // Turn OS master off: children dim, retain values, and still toggle; exact note shows; test disabled.
    rt.click("notifications-enabled");
    frames(&mut rt, 3.0, 3);
    assert!(!rt.state.app.notify_prefs.enabled);
    assert!(
        has_text(&rt, "OS alerts are off. In-app pop-ups work independently."),
        "OS-off explanatory note must show"
    );
    let approval_text = rt
        .elements()
        .into_iter()
        .find(|e| !e.exiting && e.text.as_deref() == Some("Approvals"))
        .expect("Approvals label");
    let k = crate::theme_kit::build_kit_cached_for_state(&rt.state);
    let t = *k.ext::<crate::theme_kit::PocketTokens>();
    assert!(
        approval_text.opacity >= 0.99,
        "child row labels keep full opacity when OS alerts are off, got {}",
        approval_text.opacity
    );
    assert!(
        crate::theme_kit::contrast_ratio(approval_text.text_color.unwrap(), t.card) >= 4.5,
        "OS-off child row labels must keep >= 4.5 contrast on card"
    );
    let note_el = rt
        .elements()
        .into_iter()
        .find(|e| {
            !e.exiting
                && e.text.as_deref()
                    == Some("OS alerts are off. In-app pop-ups work independently.")
        })
        .expect("OS-off note");
    assert!(note_el.opacity >= 0.99, "OS-off note stays fully visible");
    assert!(
        crate::theme_kit::contrast_ratio(note_el.text_color.unwrap(), t.well) >= 4.5,
        "OS-off note contrast must pass on its well surface"
    );
    let test_el = live(&rt, "notifications-send-test").expect("test button");
    assert!(
        test_el.disabled,
        "test notification must be disabled when OS alerts are off"
    );
    let _ = rt.try_click("notifications-send-test");
    frames(&mut rt, 4.0, 2);
    assert!(fake.posted().is_empty(), "disabled test must not post");
    assert!(
        filter_entries(&rt.state, "Send a test notification")
            .iter()
            .all(|e| e.target != "notifications-send-test"),
        "search must not surface the disabled test action"
    );

    // Child toggle remains editable while off; in-app toggle stays independent.
    rt.click("notifications-kind-approval");
    frames(&mut rt, 5.0, 3);
    assert!(!rt.state.app.notify_prefs.approval);
    assert!(!rt.state.app.notify_prefs.enabled);
    assert!(
        !rt.state.app.notify_prefs.done,
        "saved child states preserved"
    );
    rt.click("notifications-in-app-completions");
    frames(&mut rt, 6.0, 3);
    assert!(rt.state.app.notify_prefs.in_app_completions);
    assert!(
        !rt.state.app.notify_prefs.enabled,
        "in-app independent of OS master"
    );
    assert!(has_text(
        &rt,
        "OS alerts are off. In-app pop-ups work independently."
    ));

    // Turn master back on: child values preserved, note gone, test enabled and posts real test.
    rt.click("notifications-enabled");
    frames(&mut rt, 7.0, 3);
    assert!(rt.state.app.notify_prefs.enabled);
    assert!(!rt.state.app.notify_prefs.done);
    assert!(!rt.state.app.notify_prefs.approval);
    assert!(!has_text(
        &rt,
        "OS alerts are off. In-app pop-ups work independently."
    ));
    assert!(
        filter_entries(&rt.state, "Send a test notification")
            .iter()
            .any(|e| e.target == "notifications-send-test"),
        "enabled test action is searchable"
    );
    rt.click("notifications-send-test");
    frames(&mut rt, 8.0, 3);
    let posted = fake.posted();
    assert_eq!(posted.len(), 1, "test notification posts once");
    assert_eq!(posted[0].id, "test");
    assert_eq!(posted[0].title, APP_NAME);
    assert_eq!(posted[0].body, "Notifications work on this device, Alice.");
    assert!(has_text(&rt, "Test notification sent."));

    let saved: LocalPrefs = rt.state.to_local_prefs();
    assert!(saved.notify.enabled);
    assert!(saved.notify.in_app_completions);
    assert!(!saved.notify.done);
    assert!(!saved.notify.approval);
    let json = serde_json::to_vec(&saved).expect("serialize prefs");
    let parsed: LocalPrefs = serde_json::from_slice(&json).expect("deserialize prefs");
    let mut hydrated = DesktopState::default();
    hydrated.hydrate_from_prefs(parsed);
    assert_eq!(hydrated.app.notify_prefs, saved.notify);
}

#[test]
fn search_filters_navigates_focuses_without_mutation_and_respects_gates() {
    // Every indexed target exists in its rendered section for the rich owner state.
    let (mut probe, _rx, _fake) = rich_state("owner");
    probe.open_settings_section(SettingsSection::Notifications);
    let entries = search_entries(&probe);
    for section in SettingsSection::ALL {
        let (mut st, _rx, _fake) = rich_state("owner");
        st.open_settings_section(section);
        let rt = run(st, (1440.0, 900.0));
        for entry in entries.iter().filter(|e| e.section == section) {
            assert!(
                has_key(&rt, &entry.target),
                "{section:?}: search target `{}` ({}) is not rendered",
                entry.target,
                entry.title
            );
        }
    }

    // Type into search, Enter navigates and focuses the control without changing state.
    let (mut st, _rx, _fake) = rich_state("owner");
    st.open_settings_section(SettingsSection::Notifications);
    let before_worktrees = st.app.server_meta.worktrees_enabled;
    let before_default = default_spec(&st);
    let before_prefs = st.app.notify_prefs;
    let mut rt = run(st, (1440.0, 900.0));
    rt.update(|_, tx| tx.focus("settings-nav-notifications", true));
    frames(&mut rt, 2.0, 2);
    let mut clock = 3.0;
    press_key(&mut rt, Key::Text("/".into()), &mut clock);
    assert!(
        focus_within(&rt, "settings-search-input"),
        "`/` must focus the search field; focus={}",
        focused_path(&rt)
    );
    assert_eq!(
        rt.state.settings_ws.search_query(),
        "",
        "`/` is not typed into the filter"
    );
    press_key(
        &mut rt,
        Key::Text("Enable Git Worktrees".into()),
        &mut clock,
    );
    assert!(has_key(&rt, "settings-search-results"));
    assert!(has_key(&rt, "settings-search-result-0"));
    let result_el = live(&rt, "settings-search-result-0").expect("search result");
    assert_eq!(result_el.role, "button");
    assert!(result_el.focusable);
    assert!(result_el.target[2] >= 24.0 && result_el.target[3] >= 24.0);
    let search_bad: Vec<String> = rt
        .a11y_audit()
        .into_iter()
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
        .map(|i| format!("{i:?}"))
        .collect();
    assert!(
        search_bad.is_empty(),
        "search results a11y issues: {search_bad:#?}"
    );
    press_key(&mut rt, Key::Enter, &mut clock);
    frames(&mut rt, 4.0, 3);
    assert_eq!(rt.state.settings_ws.section, SettingsSection::Runtime);
    assert_eq!(rt.state.settings_ws.search_query(), "");
    assert!(has_key(&rt, "settings-panel-runtime"));
    assert_eq!(
        rt.presented_focus_key(),
        Some("settings-wt-enabled"),
        "Enter on the result must focus the matching control"
    );
    let scroll = rect_of(&rt, SCROLL_KEY);
    let target = rect_of(&rt, "settings-wt-enabled");
    assert!(target[1] >= scroll[1] - 1.0 && target[1] + target[3] <= scroll[1] + scroll[3] + 1.0);
    assert_eq!(rt.state.app.server_meta.worktrees_enabled, before_worktrees);
    assert_eq!(default_spec(&rt.state), before_default);
    assert_eq!(rt.state.app.notify_prefs, before_prefs);
    drop(rt);

    // Clicking a result navigates to Models; no model default change until a picker row is pressed.
    let (mut st, _rx, _fake) = rich_state("owner");
    st.open_settings_section(SettingsSection::Notifications);
    let before_default = default_spec(&st);
    let mut rt = run(st, (1440.0, 900.0));
    let mut clock = 2.0;
    rt.update(|_, tx| tx.focus("settings-search-input", true));
    frames(&mut rt, 2.0, 2);
    press_key(
        &mut rt,
        Key::Text("Use project, last picked".into()),
        &mut clock,
    );
    assert!(has_key(&rt, "settings-search-result-0"));
    rt.click("settings-search-result-0");
    frames(&mut rt, 3.0, 4);
    assert_eq!(rt.state.settings_ws.section, SettingsSection::Models);
    assert_eq!(rt.state.settings_ws.search_query(), "");
    assert_eq!(
        rt.presented_focus_key(),
        Some("settings-default-model-clear"),
        "clicking a result focuses its control; focus={}",
        focused_path(&rt)
    );
    assert_eq!(default_spec(&rt.state), before_default);
    drop(rt);

    // Empty result state stays in search with no navigation.
    let (mut st, _rx, _fake) = rich_state("owner");
    st.open_settings_section(SettingsSection::Notifications);
    let mut rt = run(st, (1440.0, 900.0));
    let mut clock = 2.0;
    rt.update(|_, tx| tx.focus("settings-search-input", true));
    frames(&mut rt, 2.0, 2);
    press_key(
        &mut rt,
        Key::Text("zzzz no such setting".into()),
        &mut clock,
    );
    assert!(has_key(&rt, "settings-search-empty"));
    press_key(&mut rt, Key::Enter, &mut clock);
    assert_eq!(rt.state.settings_ws.section, SettingsSection::Notifications);
    assert!(has_key(&rt, "settings-search-empty"));
    assert_eq!(rt.state.settings_ws.search_query(), "zzzz no such setting");
    drop(rt);

    // Feature gates and permissions hide controls from search too.
    let (mut st, _rx, _fake) = rich_state("owner");
    st.app.server_meta.pocket_version = Some("0.30.0".into());
    let entries = search_entries(&st);
    assert!(
        entries
            .iter()
            .all(|e| e.target != "settings-wt-enabled" && e.title != "Git Worktrees")
    );
    assert!(entries.iter().all(
        |e| !e.target.starts_with("settings-ac-") && !e.target.starts_with("settings-pip-ac-")
    ));
    assert!(
        entries
            .iter()
            .all(|e| e.target != "settings-clf-none" && e.target != "settings-clf-pocket-models")
    );

    let (st, _rx, _fake) = rich_state("member");
    let entries = search_entries(&st);
    assert!(
        entries
            .iter()
            .all(|e| e.target != "theme-default-use" && e.target != "theme-default-reset"),
        "owner-only theme defaults must not be indexed for members"
    );

    let (mut st, _rx, _fake) = rich_state("owner");
    st.app.quote_reply = false;
    st.app.server_meta.extensions.clear();
    st.app.desktop_theme = None;
    st.app.server_meta.pip = false;
    let entries = search_entries(&st);
    assert!(
        entries
            .iter()
            .all(|e| e.target != "appearance-quote-style-fade")
    );
    assert!(
        entries
            .iter()
            .all(|e| e.target != "appearance-folded-lessons-card")
    );
    assert!(entries.iter().all(|e| e.target != "appearance-wallpaper"));
    assert!(
        entries
            .iter()
            .all(|e| !e.target.starts_with("appearance-pip")
                && e.target != "appearance-ask-pip-quote")
    );
}

#[test]
fn models_inline_picker_choose_clear_done_no_nested_modal_and_appearance_controls_remain() {
    // Appearance retains all real controls (including conditional/gated ones in rich state).
    let (mut st, _rx, _fake) = rich_state("owner");
    st.app.active_modal = Some(ActiveModal::Appearance);
    let rt = run(st, (1440.0, 900.0));
    let appearance_keys = [
        "look-card-pocket",
        "look-card-lantern",
        "pal-card-desktop-omarchy",
        "appearance-font-inc",
        "appearance-font-dec",
        "appearance-column-width-comfortable",
        "appearance-switch-sidebar",
        "appearance-motion-auto",
        "appearance-density-comfortable",
        "appearance-thinking-folded",
        "appearance-tool-calls-stay-open",
        "appearance-fold-activity",
        "appearance-folded-lessons-card",
        "appearance-wait-for-updates",
        "appearance-tiling",
        "appearance-peeks",
        "appearance-wallpaper",
        "appearance-sidebar-open",
        "appearance-pip-floating",
        "appearance-code-ligatures-theme",
        "server-theme-pocket",
        "theme-default-use",
        "appearance-quote-reply",
        "appearance-quote-style-fade",
        "appearance-ask-pip-quote",
        "appearance-status-toggle-core-context",
        "appearance-composer-toggle-core-plan",
    ];
    for key in appearance_keys {
        assert!(has_key(&rt, key), "Appearance missing real control `{key}`");
    }
    drop(rt);

    // Models: inline picker choose/clear with real dispatch, no nested dialog.
    let (mut st, mut rx, _fake) = rich_state("owner");
    st.open_settings_section(SettingsSection::Models);
    let mut rt = run(st, (1440.0, 900.0));
    let _ = drain_cmds(&mut rx);
    let models_keys = [
        "settings-ac-input-wrap",
        "settings-ac-save",
        "settings-ac-reset",
        "settings-ac-overrides",
        "settings-pip-ac-row",
        "settings-default-model-picker",
        "settings-default-model-clear",
        "settings-clf-none",
        "settings-clf-pocket-models",
        "settings-sub-allowed-0-anthropic/claude-opus",
    ];
    for key in models_keys {
        assert!(has_key(&rt, key), "Models missing real control `{key}`");
    }
    assert!(!has_key(&rt, "settings-default-model-drawer"));
    // Scroll picker into view, open inline disclosure.
    let mut clock = 2.0;
    for _ in 0..16 {
        let body = rect_of(&rt, SCROLL_KEY);
        let target = rect_of(&rt, "settings-default-model-picker");
        if target[1] >= body[1] && target[1] + target[3] <= body[1] + body[3] {
            break;
        }
        rt.wheel(body[0] + body[2] * 0.5, body[1] + body[3] * 0.5, -160.0);
        clock += 0.1;
        rt.frame(clock);
    }
    rt.click("settings-default-model-picker");
    frames(&mut rt, 3.0, 4);
    assert!(has_key(&rt, "settings-default-model-drawer"));
    assert!(
        !has_key(&rt, "settings-default-model-modal-panel"),
        "picker must be inline, not a nested modal"
    );
    let dialogs = rt
        .elements()
        .into_iter()
        .filter(|e| !e.exiting && e.role == "dialog")
        .count();
    assert_eq!(dialogs, 1, "workspace must stay the only dialog");
    // Filter the drawer without changing selection.
    rt.update(|_, tx| tx.focus("settings-default-model-filter", true));
    frames(&mut rt, 6.0, 2);
    assert!(
        focus_within(&rt, "settings-default-model-filter"),
        "drawer filter must take focus; focus={}",
        focused_path(&rt)
    );
    clock = 7.0;
    press_key(&mut rt, Key::Text("gpt".into()), &mut clock);
    assert_eq!(
        rt.state.settings_ws.default_model_filter.text,
        "gpt",
        "typed filter text; focus={}",
        focused_path(&rt)
    );
    let row_key = "settings-dm-row-all-openai-gpt-4o";
    assert!(
        has_key(&rt, row_key),
        "filtered model row must show; keys near drawer: {:?}",
        rt.elements()
            .into_iter()
            .filter(|e| !e.exiting
                && e.key
                    .as_deref()
                    .is_some_and(|k| k.starts_with("settings-dm-row")))
            .map(|e| e.key)
            .collect::<Vec<_>>()
    );
    let before = default_spec(&rt.state);
    rt.click(row_key);
    frames(&mut rt, 4.0, 4);
    assert_eq!(
        rt.state
            .app
            .server_meta
            .default_model
            .as_ref()
            .map(|d| d.model_id.as_str()),
        Some("gpt-4o")
    );
    assert_ne!(default_spec(&rt.state), before);
    let cmds = drain_cmds(&mut rx);
    assert!(
        cmds.iter().any(|c| matches!(
            c,
            BackendCommand::App(AppAction::UpdateServerSetting { key, value })
                if key == "defaultModel" && value["modelId"] == "gpt-4o"
        )),
        "choosing a default model must dispatch UpdateServerSetting(defaultModel), got {cmds:?}"
    );
    // Done collapses and restores focus to Choose without closing Settings.
    rt.click("settings-default-model-done");
    frames(&mut rt, 5.0, 4);
    assert!(!has_key(&rt, "settings-default-model-drawer"));
    assert_eq!(rt.state.app.active_modal, Some(ActiveModal::Settings));
    assert_eq!(
        rt.presented_focus_key(),
        Some("settings-default-model-picker")
    );
    // Clear resets default with null dispatch.
    let _ = drain_cmds(&mut rx);
    rt.click("settings-default-model-clear");
    frames(&mut rt, 6.0, 4);
    assert!(rt.state.app.server_meta.default_model.is_none());
    let cmds = drain_cmds(&mut rx);
    assert!(
        cmds.iter().any(|c| matches!(
            c,
            BackendCommand::App(AppAction::UpdateServerSetting { key, value })
                if key == "defaultModel" && value.is_null()
        )),
        "Clear default must dispatch null defaultModel, got {cmds:?}"
    );
    assert!(
        !has_key(&rt, "settings-default-model-clear"),
        "clear button disappears when no default is set"
    );
}
