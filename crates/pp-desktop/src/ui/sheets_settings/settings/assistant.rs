//! Assistant & Voice settings pane (`web/sheets/settings.js` Assistant section parity).
//!
//! Device-local controls for Assistant mode, hold-to-talk shortcut recording/reset,
//! spoken replies via Pippen voice, and Pocket Models setup access.

use rune::{Color, El, col, el, row, text};
use rune_kit::Kit;

use crate::app_state::{DesktopState, assistant_enabled, pip_available};
use crate::assistant_shortcut::{self, host_key_platform};
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;
use crate::ui::boards::can_steer;
use crate::ui::icons;
use crate::ui::sheets_extensions::open_pocket_models_sheet;
use crate::ui::sheets_settings::widgets::{
    badge_pill, secondary_btn, settings_group_heading, settings_hairline_card,
    settings_segment_row, settings_toggle_row, sheet_button,
};

fn disabled_toggle_row(
    key: &str,
    title: &str,
    desc: &str,
    on: bool,
    last: bool,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let track = row()
        .w(36.0)
        .h(20.0)
        .px(2.0)
        .items_center()
        .justify_start()
        .radius(t.r_pill)
        .fill(t.well)
        .border(1.0, t.hair_strong)
        .child(
            el().size(14.0, 14.0)
                .radius(t.r_pill)
                .fill(t.muted),
        );
    let mut body = row()
        .key(key)
        .w_full()
        .min_w(0.0)
        .min_h(56.0)
        .px(16.0)
        .py(8.0)
        .gap(12.0)
        .items_center()
        .fill(Color::TRANSPARENT)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(3.0)
                .child(text(title).font(k.ty.ui_medium).color(t.muted).flow())
                .child(text(desc).font(k.ty.small).color(t.muted).flow()),
        )
        .child(
            row()
                .gap(8.0)
                .items_center()
                .a11y_hidden()
                .child(text(if on { "On" } else { "Off" }).font(k.ty.small_medium).color(t.muted))
                .child(track),
        );
    if !last {
        body = body.border_sides([0.0, 0.0, 1.0, 0.0], t.hair);
    }
    k.disabled_dim(body, true)
}

/// Real Assistant & Voice pane body for the unified Settings workspace.
pub(crate) fn render_assistant_pane(s: &DesktopState, k: &Kit, t: &PocketTokens) -> El {
    let pip_ok = pip_available(s);
    let steer = can_steer(s);
    let mode_on = s.app.assistant_mode;
    let hush_ready = s.dictation.hush_ready();
    let pippen_ready = s.assistant.pippen_ready();
    let platform = host_key_platform();
    let active_sc = s.resolved_assistant_shortcut(platform);
    let sc_label = assistant_shortcut::shortcut_text(&active_sc, platform);
    let has_custom_sc = s.app.assistant_shortcut.is_some();
    let recording = s.settings_ws.recording_assistant_shortcut;

    let mut pane = col()
        .key("settings-assistant-pane")
        .w_full()
        .min_w(0.0)
        .padding(24.0)
        .gap(20.0);

    if !pip_ok {
        pane = pane.child(
            row()
                .key("settings-assistant-no-pip")
                .w_full()
                .min_w(0.0)
                .px(14.0)
                .py(12.0)
                .gap(10.0)
                .items_center()
                .radius(t.r_card)
                .fill(t.warn_soft)
                .border(1.0, t.warn.alpha(0.35))
                .child(icons::svg(&icons::ALERT, 15.0, t.warn).a11y_hidden())
                .child(
                    text("Assistant mode requires PiP, which is available to the server owner when the PiP extension is enabled.")
                        .font(k.ty.small)
                        .color(t.body)
                        .grow(1.0)
                        .flow(),
                ),
        );
    }

    // 1. Assistant Mode & Shortcut card
    let mode_row = if pip_ok {
        settings_toggle_row(
            "settings-assistant-mode",
            "Assistant mode",
            "Talk to PiP with the hold-to-talk shortcut or the Assistant overlay.",
            mode_on,
            false,
            k,
            t,
            |st: &mut DesktopState| {
                st.app.assistant_mode = !st.app.assistant_mode;
                if !st.app.assistant_mode {
                    st.close_assistant();
                }
                st.save_prefs();
            },
        )
    } else {
        disabled_toggle_row(
            "settings-assistant-mode",
            "Assistant mode",
            "Unavailable without PiP on this server.",
            false,
            false,
            k,
            t,
        )
    };

    // Hold-to-talk shortcut row
    let record_btn_label = if recording {
        "Press keys…".to_string()
    } else {
        sc_label.clone()
    };
    let record_body = row()
        .key("settings-assistant-shortcut")
        .min_h(34.0)
        .px(12.0)
        .py(5.0)
        .gap(8.0)
        .items_center()
        .radius(t.r_control)
        .fill(if recording { t.brand_soft } else { t.well })
        .border(
            1.0,
            if recording {
                t.brand
            } else {
                t.hair_strong
            },
        )
        .hover_fill(if recording { t.brand_soft } else { k.c.hover })
        .press_fill(k.c.pressed)
        .child(
            text(&record_btn_label)
                .font(k.ty.small_medium.mono())
                .color(if recording { t.brand } else { t.text }),
        );
    let record_btn = sheet_button(
        record_body,
        if recording {
            "Recording hold-to-talk shortcut. Press keys, or Esc to cancel."
        } else {
            "Change hold-to-talk shortcut"
        },
        !pip_ok || !mode_on,
        k,
        |st: &mut DesktopState| {
            let next = !st.settings_ws.recording_assistant_shortcut;
            st.settings_ws.recording_assistant_shortcut = next;
            if next {
                st.settings_ws.shortcut_status = Some((
                    "Press a modifier and a key. Press Esc to cancel.".to_string(),
                    false,
                ));
            } else {
                st.settings_ws.shortcut_status = None;
            }
        },
    );

    let mut sc_controls = row()
        .gap(8.0)
        .items_center()
        .flex_wrap()
        .child(record_btn);
    if has_custom_sc {
        sc_controls = sc_controls.child(secondary_btn(
            "settings-assistant-shortcut-reset",
            "Reset",
            k,
            t,
            |st: &mut DesktopState| {
                st.settings_ws.recording_assistant_shortcut = false;
                st.app.assistant_shortcut = None;
                let def = assistant_shortcut::shortcut_text(
                    &assistant_shortcut::default_shortcut(host_key_platform()),
                    host_key_platform(),
                );
                st.settings_ws.shortcut_status = Some((format!("Reset to {def}"), false));
                st.save_prefs();
            },
        ));
    }
    if assistant_enabled(s) {
        sc_controls = sc_controls.child(secondary_btn(
            "settings-assistant-try",
            "Try it",
            k,
            t,
            |st: &mut DesktopState| {
                st.reset_settings_workspace_after_close();
                st.app.active_modal = None;
                st.open_assistant();
            },
        ));
    }

    let mut sc_row_col = col()
        .key("settings-assistant-shortcut-wrap")
        .w_full()
        .min_w(0.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(settings_segment_row(
            "settings-assistant-shortcut-row",
            "Hold-to-talk shortcut",
            Some("Hold anywhere in the app to talk to PiP, then release to send."),
            true,
            sc_controls,
            k,
            t,
        ));
    if let Some((msg, is_err)) = s.settings_ws.shortcut_status.as_ref() {
        sc_row_col = sc_row_col.child(
            row()
                .key("settings-assistant-shortcut-status")
                .w_full()
                .min_w(0.0)
                .px(16.0)
                .pb(10.0)
                .child(
                    text(msg)
                        .font(k.ty.small)
                        .color(if *is_err { t.err } else { t.ok })
                        .flow(),
                ),
        );
    }

    // Spoken replies toggle
    let speak_enabled = pip_ok && mode_on && pippen_ready;
    let speak_desc = if pippen_ready {
        "Read PiP's replies aloud using Pippen voice on this server."
    } else {
        "Set up Pippen voice in Pocket Models to enable spoken replies."
    };
    let speak_row = if speak_enabled {
        settings_toggle_row(
            "settings-assistant-speak",
            "Spoken replies",
            speak_desc,
            s.app.assistant_speak,
            true,
            k,
            t,
            |st: &mut DesktopState| {
                st.app.assistant_speak = !st.app.assistant_speak;
                if !st.app.assistant_speak {
                    st.stop_assistant_speaking();
                }
                st.save_prefs();
            },
        )
    } else {
        disabled_toggle_row(
            "settings-assistant-speak",
            "Spoken replies",
            speak_desc,
            s.app.assistant_speak && pippen_ready,
            true,
            k,
            t,
        )
    };

    let voice_card = settings_hairline_card(
        "settings-assistant-card",
        vec![mode_row, sc_row_col, speak_row],
        t,
    );

    pane = pane.child(
        col()
            .key("settings-assistant-section")
            .w_full()
            .min_w(0.0)
            .gap(10.0)
            .child(settings_group_heading(
                "settings-assistant-heading",
                "VOICE ASSISTANT",
                Some("Device-local shortcut and speech preferences"),
                None,
                k,
                t,
            ))
            .child(voice_card),
    );

    // 2. Pocket Models status & link card
    let hush_badge = if hush_ready {
        badge_pill("Hush ready", t.ok, t.ok_soft, k, t)
    } else {
        badge_pill("Hush not set up", t.muted, t.well, k, t)
    };
    let pippen_badge = if pippen_ready {
        badge_pill("Pippen ready", t.ok, t.ok_soft, k, t)
    } else {
        badge_pill("Pippen not set up", t.muted, t.well, k, t)
    };
    let mut models_actions = row()
        .gap(8.0)
        .items_center()
        .flex_wrap()
        .child(hush_badge)
        .child(pippen_badge);
    if steer {
        let label = if hush_ready && pippen_ready {
            "Manage…"
        } else {
            "Set up…"
        };
        models_actions = models_actions.child(secondary_btn(
            "settings-assistant-setup",
            label,
            k,
            t,
            |st: &mut DesktopState| {
                st.reset_settings_workspace_after_close();
                open_pocket_models_sheet(st);
            },
        ));
    }

    let models_row = settings_segment_row(
        "settings-assistant-models-row",
        "Pocket Models on this server",
        Some("Hush handles local dictation; Pippen voice speaks replies aloud."),
        true,
        models_actions,
        k,
        t,
    );

    pane = pane.child(
        col()
            .key("settings-assistant-models-section")
            .w_full()
            .min_w(0.0)
            .gap(10.0)
            .child(settings_group_heading(
                "settings-assistant-models-heading",
                "LOCAL VOICE MODELS",
                Some("Managed on this server"),
                None,
                k,
                t,
            ))
            .child(settings_hairline_card(
                "settings-assistant-models-card",
                vec![models_row],
                t,
            )),
    );

    pane
}

#[cfg(test)]
mod tests {
    use pp_protocol::types::LocalModelStatus;
    use pp_state::ActiveModal;
    use rune::{Env, Key, KeyEvent, Mods, PhysicalKeyCode, Runtime};

    use crate::app_state::{DesktopState, SettingsSection};
    use crate::build_app;
    use crate::text_flow::check::assert_no_horizontal_overflow;
    use crate::worker::LaunchConfig;

    fn demo_cfg() -> LaunchConfig {
        LaunchConfig {
            url: None,
            token: None,
            data_dir: None,
            repo_dir: None,
            auto_spawn: false,
            access_mode: None,
            demo_scene: Some("chat".into()),
        }
    }

    fn step(rt: &mut Runtime<DesktopState>, clock: &mut f64) {
        for _ in 0..3 {
            *clock += 0.2;
            rt.frame(*clock);
        }
    }

    #[test]
    fn assistant_settings_pane_controls_shortcut_recording_and_gating() {
        let mut rt =
            build_app(demo_cfg()).headless_runtime((1280.0, 800.0), Env::new(true, 1.0));
        let mut clock = 0.0;
        rt.update(|s, _| {
            s.app.user.role = "owner".into();
            s.app.server_meta.pip = true;
            s.open_settings_section(SettingsSection::Assistant);
        });
        step(&mut rt, &mut clock);
        assert!(rt.duplicate_keys().is_empty());
        assert_no_horizontal_overflow(
            &rt,
            "settings-workspace-card",
            "Settings Assistant pane",
        );

        // Spoken replies is disabled before Pippen is ready; enabling Pippen unlocks it.
        assert!(!rt.state.app.assistant_speak);
        rt.update(|s, _| {
            s.on_pippen_status_loaded(LocalModelStatus {
                state: "ready".into(),
                size_mb: 38,
                ..Default::default()
            });
        });
        step(&mut rt, &mut clock);
        rt.click("settings-assistant-speak");
        step(&mut rt, &mut clock);
        assert!(rt.state.app.assistant_speak);

        // Start recording a custom hold-to-talk shortcut.
        rt.click("settings-assistant-shortcut");
        step(&mut rt, &mut clock);
        assert!(rt.state.settings_ws.recording_assistant_shortcut);

        // Alt+V is reserved for dictation -> refused while staying in recording mode.
        rt.key_with(
            KeyEvent {
                key: Key::Text("v".into()),
                mods: Mods::ALT,
            },
            PhysicalKeyCode::KeyV,
            Some('v'),
        );
        step(&mut rt, &mut clock);
        assert!(rt.state.settings_ws.recording_assistant_shortcut);
        assert!(
            rt.state
                .settings_ws
                .shortcut_status
                .as_ref()
                .is_some_and(|(m, err)| *err && m.contains("dictation"))
        );

        // Ctrl+Alt+Space is accepted, saved, and exits recording mode.
        rt.key_with(
            KeyEvent {
                key: Key::Text(" ".into()),
                mods: Mods::CTRL | Mods::ALT,
            },
            PhysicalKeyCode::Space,
            Some(' '),
        );
        step(&mut rt, &mut clock);
        assert!(!rt.state.settings_ws.recording_assistant_shortcut);
        assert_eq!(
            rt.state
                .app
                .assistant_shortcut
                .as_ref()
                .map(|sc| sc.code.as_str()),
            Some("Space")
        );

        // Reset clears custom shortcut back to platform default.
        rt.click("settings-assistant-shortcut-reset");
        step(&mut rt, &mut clock);
        assert!(rt.state.app.assistant_shortcut.is_none());

        // Set up button opens Pocket Models sheet cleanly.
        rt.click("settings-assistant-setup");
        step(&mut rt, &mut clock);
        assert_eq!(rt.state.app.active_modal, Some(ActiveModal::Hush));
    }
}

