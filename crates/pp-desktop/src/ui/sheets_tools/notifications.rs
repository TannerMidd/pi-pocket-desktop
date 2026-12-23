use rune::{El, col, el, row, text};
use rune_kit::Kit;

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;
use crate::ui::sheets_settings::widgets::{sheet_button, sheet_toggle_inset};

// ---------------------------------------------------------------------------
// Notifications settings pane (`web/notify.js:185-359`, P-165, owner decision A6)
// ---------------------------------------------------------------------------

struct ToggleRowSpec {
    key: &'static str,
    title: &'static str,
    desc: &'static str,
    on: bool,
    dimmed: bool,
    last: bool,
}

fn toggle_setting_row(
    spec: ToggleRowSpec,
    k: &Kit,
    t: &PocketTokens,
    on_toggle: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let ToggleRowSpec {
        key,
        title,
        desc,
        on,
        dimmed,
        last,
    } = spec;
    // Only the toggle track dims. Visible text (including the On/Off state label) keeps the
    // passing muted ink so it stays at WCAG AA contrast (>= 4.5:1) while the row remains editable.
    let track_opacity = if dimmed { 0.55 } else { 1.0 };
    let track = row()
        .w(36.0)
        .h(20.0)
        .px(2.0)
        .items_center()
        .justify_start()
        .radius(t.r_round)
        .fill(if on { t.brand_fill } else { t.well })
        .border(1.0, if on { t.brand_fill } else { t.hair_strong })
        .opacity(track_opacity)
        .child(if on { el().grow(1.0) } else { el() })
        .child(
            el().size(14.0, 14.0)
                .radius(t.r_round)
                .fill(if on { t.brand_fill_ink } else { t.muted }),
        );
    let state_label = text(if on { "On" } else { "Off" })
        .font(k.ty.small_medium)
        .color(t.muted);
    let switch = row()
        .gap(8.0)
        .items_center()
        .a11y_hidden()
        .child(state_label)
        .child(track);

    let title_color = if dimmed { t.muted } else { t.text };

    let mut content = row()
        .key(key)
        .w_full()
        .min_w(0.0)
        .min_h(58.0)
        .px(16.0)
        .py(8.0)
        .gap(12.0)
        .items_center()
        .fill(rune::Color::TRANSPARENT)
        .hover_fill(k.c.hover)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(3.0)
                .child(
                    text(title)
                        .font(k.ty.ui_medium)
                        .color(title_color)
                        .flow(),
                )
                .child(
                    text(desc)
                        .font(k.ty.small)
                        .color(t.muted)
                        .flow()
                        .a11y_hidden(),
                ),
        )
        .child(switch);
    if !last {
        content = content.border_sides([0.0, 0.0, 1.0, 0.0], t.hair);
    }

    sheet_toggle_inset(content, title, Some(desc), on, k, on_toggle)
}

fn hairline_list(children: Vec<El>, t: &PocketTokens) -> El {
    col()
        .w_full()
        .min_w(0.0)
        .gap(0.0)
        .radius(t.r_card)
        .fill(t.card)
        .border(1.0, t.hair)
        .clip_rounded(t.r_card)
        .children(children)
}

fn group_heading(title: &'static str, note: &'static str, key: &'static str, k: &Kit, t: &PocketTokens) -> El {
    row()
        .key(key)
        .w_full()
        .min_w(0.0)
        .items_center()
        .justify_between()
        .gap(12.0)
        .child(
            text(title)
                .font(k.ty.ui_medium)
                .color(t.muted),
        )
        .child(
            text(note)
                .font(k.ty.small)
                .color(t.muted)
                .truncate(),
        )
}

/// Real per-device Notifications pane body for the unified Settings workspace.
pub(crate) fn render_notifications_pane(s: &DesktopState, k: &Kit, t: &PocketTokens) -> El {
    let prefs = s.app.notify_prefs;

    let completions_row = toggle_setting_row(
        ToggleRowSpec {
            key: "notifications-in-app-completions",
            title: "In-app completion pop-ups",
            desc: "Show “Pi finished”, “Completed” and “Outcome unclear” in the app. Off by default on each device.",
            on: prefs.in_app_completions,
            dimmed: false,
            last: true,
        },
        k,
        t,
        |st: &mut DesktopState| {
            st.app.notify_prefs.in_app_completions = !st.app.notify_prefs.in_app_completions;
            st.save_prefs();
        },
    );

    let master_row = toggle_setting_row(
        ToggleRowSpec {
            key: "notifications-enabled",
            title: "OS notifications on this device",
            desc: "Show OS alerts when this window is not in focus",
            on: prefs.enabled,
            dimmed: false,
            last: false,
        },
        k,
        t,
        |st: &mut DesktopState| {
            st.app.notify_prefs.enabled = !st.app.notify_prefs.enabled;
            st.save_prefs();
        },
    );

    let dimmed = !prefs.enabled;
    let mut kinds_children = vec![master_row];

    let mut subhead = row()
        .key("notifications-subhead")
        .w_full()
        .min_w(0.0)
        .min_h(34.0)
        .px(16.0)
        .py(6.0)
        .gap(12.0)
        .items_center()
        .justify_between()
        .fill(t.well)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(
            text("NOTIFY ME ABOUT")
                .key("notifications-group-title")
                .font(k.ty.small_medium)
                .color(t.muted),
        );
    if dimmed {
        let note_color =
            crate::theme_kit::ensure_contrast(t.warn, t.well, 4.5, t.is_light);
        subhead = subhead.child(
            text("OS alerts are off. In-app pop-ups work independently.")
                .key("notifications-idle-note")
                .font(k.ty.small)
                .color(note_color)
                .flow(),
        );
    }
    kinds_children.push(subhead);

    type KindSpec = (
        &'static str,
        &'static str,
        &'static str,
        bool,
        fn(&mut pp_state::NotifyPrefs),
    );
    let kinds: [KindSpec; 6] = [
        ("notifications-kind-done", "Pi finished", "Runs you took part in", prefs.done, |p| p.done = !p.done),
        ("notifications-kind-approval", "Approvals", "Lancet Guard prompts (allow or deny from the notification)", prefs.approval, |p| p.approval = !p.approval),
        ("notifications-kind-limit", "Waiting to retry", "Waits 10+ minutes to retry", prefs.limit, |p| p.limit = !p.limit),
        ("notifications-kind-stalled", "Stalled work", "Subagent or linked session hits its stall limit", prefs.stalled, |p| p.stalled = !p.stalled),
        ("notifications-kind-mention", "Mentions", "When someone @mentions you in a chat", prefs.mention, |p| p.mention = !p.mention),
        ("notifications-kind-chat", "Chat messages", "In sessions you take part in", prefs.chat, |p| p.chat = !p.chat),
    ];
    for (idx, (row_key, title, desc, on, toggle)) in kinds.into_iter().enumerate() {
        kinds_children.push(toggle_setting_row(
            ToggleRowSpec {
                key: row_key,
                title,
                desc,
                on,
                dimmed,
                last: idx == 5,
            },
            k,
            t,
            move |st: &mut DesktopState| {
                toggle(&mut st.app.notify_prefs);
                st.save_prefs();
            },
        ));
    }

    col()
        .key("notifications-pane")
        .w_full()
        .min_w(0.0)
        .padding(24.0)
        .gap(14.0)
        .child(
            col()
                .key("notifications-in-app-group")
                .w_full()
                .min_w(0.0)
                .gap(8.0)
                .child(group_heading(
                    "IN-APP",
                    "Independent of OS alerts",
                    "notifications-in-app-heading",
                    k,
                    t,
                ))
                .child(hairline_list(vec![completions_row], t)),
        )
        .child(
            col()
                .key("notifications-os-group")
                .w_full()
                .min_w(0.0)
                .gap(8.0)
                .child(group_heading(
                    "OS ALERTS",
                    "When this window is not in focus",
                    "notifications-os-heading",
                    k,
                    t,
                ))
                .child(hairline_list(kinds_children, t)),
        )
}

/// Real "Send a test notification" action used in the Notifications pane footer.
pub(crate) fn render_notifications_test_button(
    s: &DesktopState,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let enabled = s.app.notify_prefs.enabled;
    let test_btn_body = row()
        .key("notifications-send-test")
        .min_h(38.0)
        .px(16.0)
        .py(8.0)
        .center()
        .radius(t.r_control)
        .fill(t.brand_fill)
        .motion(crate::ui::motion::control())
        .hover_fill(t.brand_fill_hover)
        .press_fill(t.brand_fill_pressed)
        .child(
            text("Send a test notification")
                .font(k.ty.ui_medium)
                .color(t.brand_fill_ink),
        );
    sheet_button(
        test_btn_body,
        "Send a test notification",
        !enabled,
        k,
        |st: &mut DesktopState| {
            if st.notify.post_test(&st.app.user.name, &st.app.notify_prefs) {
                st.app.push_notice("info", "Test notification sent.");
            } else {
                st.app.push_notice(
                    "error",
                    "Could not send a test notification on this device.",
                );
            }
        },
    )
}

#[cfg(test)]
mod b221c_tests {
    use std::sync::Arc;

    use pp_state::{ActiveModal, ConnectionStatus, LocalPrefs, RailDestination};
    use rune::{A11yAuditRule, Color, Env, Key, KeyEvent, Mods, PaintCommand, Runtime};

    use crate::app_state::DesktopState;
    use crate::notify::{APP_NAME, FakeNotifier, NotifyCenter};
    use crate::text_flow::check::assert_no_horizontal_overflow;
    use crate::theme_kit::build_kit_cached_for_state;

    const WIDE: (f32, f32) = (1280.0, 800.0);

    fn live_state(collab: bool) -> DesktopState {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.app.server_url = "https://pocket.example.test".into();
        st.app.connection = ConnectionStatus::Connected {
            url: st.app.server_url.clone(),
        };
        st.app.user.id = "u-me".into();
        st.app.user.name = "Alice".into();
        st.app.user.role = "owner".into();
        if collab {
            st.app.server_meta.extra.insert(
                "collab".into(),
                serde_json::Value::Number(2u64.into()),
            );
        } else {
            st.app.server_meta.extra.remove("collab");
        }
        st
    }

    fn press_key(rt: &mut Runtime<DesktopState>, key: Key, clock: &mut f64) {
        rt.key(KeyEvent {
            key,
            mods: Mods::NONE,
        });
        *clock += 0.25;
        rt.frame(*clock);
    }

    fn focus_and_press(rt: &mut Runtime<DesktopState>, key: &str, clock: &mut f64) {
        let key_owned = key.to_string();
        rt.update(move |_, tx| tx.focus(key_owned.clone(), true));
        *clock += 0.05;
        rt.frame(*clock);
        press_key(rt, Key::Enter, clock);
    }

    fn color_close(a: Color, b: Color) -> bool {
        (a.r - b.r).abs() < 0.02
            && (a.g - b.g).abs() < 0.02
            && (a.b - b.b).abs() < 0.02
            && (a.a - b.a).abs() < 0.02
    }

    fn has_kit_focus_ring(rt: &mut Runtime<DesktopState>, clock: f64, ring_color: Color) -> bool {
        let snap = rt.frame_snapshot(clock);
        snap.snapshot.commands.iter().any(|cmd| {
            matches!(
                cmd,
                PaintCommand::Outline {
                    width,
                    offset,
                    color,
                    ..
                } if (*width - 2.0).abs() < 0.05
                    && ((*offset - 2.0).abs() < 0.05 || (*offset + 2.0).abs() < 0.05)
                    && color_close(*color, ring_color)
            )
        })
    }

    #[inline(never)]
    fn check_opens_from_session_menu(collab: bool) {
        let mut st = live_state(collab);
        st.app.active_modal = Some(ActiveModal::SessionMenu);
        crate::ui::overlays::filter_menu(&mut st, "Notifications");
        let mut rt = Runtime::new(st, crate::ui::render_root, WIDE, Env::new(true, 1.0));
        let mut clock = 0.0;
        for _ in 0..4 {
            clock += 0.25;
            rt.frame(clock);
        }
        assert!(
            rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("smenu-act-notifications")),
            "B2-21c: SessionMenu must show `smenu-act-notifications` (collab={collab})"
        );
        focus_and_press(&mut rt, "smenu-act-notifications", &mut clock);
        assert_eq!(
            rt.state.app.active_modal,
            Some(ActiveModal::Notifications),
            "B2-21c: activating Notifications in SessionMenu must open Notifications modal"
        );
    }

    #[inline(never)]
    fn check_opens_from_launcher() {
        let mut st = live_state(false);
        st.open_launcher("notifications");
        let mut rt = Runtime::new(st, crate::ui::render_root, WIDE, Env::new(true, 1.0));
        let mut clock = 0.0;
        for _ in 0..4 {
            clock += 0.25;
            rt.frame(clock);
        }
        let row_key = rt
            .elements()
            .into_iter()
            .find_map(|e| {
                if !e.exiting
                    && e.key
                        .as_deref()
                        .is_some_and(|k| k.ends_with("-action:notifications"))
                {
                    e.key
                } else {
                    None
                }
            })
            .expect("B2-21c: Launcher query `notifications` must show `action:notifications`");
        focus_and_press(&mut rt, &row_key, &mut clock);
        assert_eq!(
            rt.state.app.active_modal,
            Some(ActiveModal::Notifications),
            "B2-21c: activating Notifications in Launcher must open Notifications modal"
        );
    }

    #[inline(never)]
    fn check_opens_from_tools_page_and_slash() {
        let mut st = live_state(false);
        st.app.sidebar_folded = false;
        st.app.rail_dest = RailDestination::Tools;
        let mut rt = Runtime::new(st, crate::ui::render_root, WIDE, Env::new(true, 1.0));
        let mut clock = 0.0;
        for _ in 0..4 {
            clock += 0.25;
            rt.frame(clock);
        }
        assert!(
            rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("tool-notifications")),
            "B2-21c: Tools page must expose `tool-notifications`"
        );
        focus_and_press(&mut rt, "tool-notifications", &mut clock);
        assert_eq!(
            rt.state.app.active_modal,
            Some(ActiveModal::Notifications),
            "B2-21c: activating Notifications on Tools page must open Notifications modal"
        );

        // Close and reopen via `/notifications` slash route.
        rt.update(|s, _| {
            s.app.active_modal = None;
            assert!(s.execute_slash_command("/notifications"));
        });
        assert_eq!(
            rt.state.app.active_modal,
            Some(ActiveModal::Notifications),
            "B2-21c: `/notifications` slash route must open Notifications modal"
        );
    }

    #[inline(never)]
    fn check_send_test_notification_button() {
        let mut st = live_state(false);
        let fake = Arc::new(FakeNotifier::new());
        st.notify = NotifyCenter::new(fake.clone());
        st.app.active_modal = Some(ActiveModal::Notifications);
        let mut rt = Runtime::new(st, crate::ui::render_root, WIDE, Env::new(true, 1.0));
        let mut clock = 0.0;
        for _ in 0..4 {
            clock += 0.25;
            rt.frame(clock);
        }
        focus_and_press(&mut rt, "notifications-send-test", &mut clock);
        let posted = fake.posted();
        assert_eq!(
            posted.len(),
            1,
            "B2-21c: Send a test notification must post 1 local OS notification"
        );
        assert_eq!(posted[0].id, "test");
        assert_eq!(posted[0].title, APP_NAME);
        assert_eq!(posted[0].body, "Notifications work on this device, Alice.");
        assert!(
            rt.state
                .app
                .notices
                .iter()
                .any(|n| n.message.contains("Test notification sent")),
            "B2-21c: Send a test notification must show confirmation notice"
        );
    }

    #[test]
    fn b2_21c_sheet_opens_from_menu_launcher_tools() {
        check_opens_from_session_menu(false);
        check_opens_from_session_menu(true);
        check_opens_from_launcher();
        check_opens_from_tools_page_and_slash();
        check_send_test_notification_button();
    }

    #[inline(never)]
    fn check_sheet_audit_at_size(size: (f32, f32)) {
        let mut st = live_state(false);
        st.app.active_modal = Some(ActiveModal::Notifications);
        let ring_color = build_kit_cached_for_state(&st).c.border_focus;

        let mut rt = Runtime::new(st, crate::ui::render_root, size, Env::new(true, 1.0));
        let mut clock = 0.0;
        for _ in 0..4 {
            clock += 0.25;
            rt.frame(clock);
        }

        assert_no_horizontal_overflow(
            &rt,
            "settings-workspace-panel",
            &format!("B2-21c Notifications sheet {}x{}", size.0, size.1),
        );

        let expected_controls = [
            ("settings-workspace-back", "Back to chat"),
            (
                "notifications-in-app-completions",
                "In-app completion pop-ups",
            ),
            ("notifications-enabled", "OS notifications on this device"),
            ("notifications-kind-done", "Pi finished"),
            ("notifications-kind-approval", "Approvals"),
            ("notifications-kind-limit", "Waiting to retry"),
            ("notifications-kind-stalled", "Stalled work"),
            ("notifications-kind-mention", "Mentions"),
            ("notifications-kind-chat", "Chat messages"),
            ("notifications-send-test", "Send a test notification"),
        ];

        for (key, prefix) in expected_controls {
            let el = rt
                .elements()
                .into_iter()
                .find(|e| !e.exiting && e.key.as_deref() == Some(key))
                .unwrap_or_else(|| panic!("B2-21c: missing control `{key}`"));
            assert_eq!(el.role, "button", "B2-21c: `{key}` must expose role=button");
            assert!(el.focusable, "B2-21c: `{key}` must be a Tab stop");
            assert!(
                el.target[2] >= 24.0 && el.target[3] >= 24.0,
                "B2-21c: `{key}` hit target must be >= 24x24 pt, got {}x{}",
                el.target[2],
                el.target[3]
            );
            let name = el.accessible_name.or(el.label).unwrap_or_default();
            assert!(
                name.starts_with(prefix),
                "B2-21c: `{key}` name {name:?} must start with {prefix:?}"
            );
        }

        let bad: Vec<String> = rt
            .a11y_audit()
            .into_iter()
            .filter(|i| {
                matches!(
                    i.rule,
                    A11yAuditRule::UnnamedControl
                        | A11yAuditRule::LabelInNameMismatch
                        | A11yAuditRule::SmallTarget
                        | A11yAuditRule::FocusRoleMismatch
                        | A11yAuditRule::UnnamedImage
                        | A11yAuditRule::DuplicateSiblingName
                )
            })
            .map(|i| format!("{i:?}"))
            .collect();
        assert!(
            bad.is_empty(),
            "B2-21c: Notifications sheet must have zero a11y audit issues at {}x{}, got {bad:#?}",
            size.0,
            size.1
        );

        // Tab loop (bound 400, prints count) reaches all controls with kit focus ring.
        let mut remaining: Vec<&str> = expected_controls.iter().map(|(k, _)| *k).collect();
        let mut tab_steps = 0usize;
        for step in 1..=400 {
            press_key(&mut rt, Key::Tab, &mut clock);
            tab_steps = step;
            if let Some(focused) = rt.presented_focus_key().map(str::to_string)
                && let Some(pos) = remaining.iter().position(|k| *k == focused)
            {
                assert!(
                    has_kit_focus_ring(&mut rt, clock, ring_color),
                    "B2-21c: focused `{focused}` must paint the kit focus ring"
                );
                remaining.remove(pos);
                if remaining.is_empty() {
                    break;
                }
            }
        }
        eprintln!(
            "b2_21c_sheet_passes_a11y_audit ({}x{}): Tab visited all {} controls in {tab_steps} steps",
            size.0,
            size.1,
            expected_controls.len()
        );
        assert!(
            remaining.is_empty(),
            "B2-21c: Tab loop (bound 400) missed controls: {remaining:?}"
        );

        // Keyboard toggle (Space on Pi finished, Return on master switch) persists via LocalPrefs.
        rt.update(|_, tx| tx.focus("notifications-kind-done", true));
        clock += 0.05;
        rt.frame(clock);
        press_key(&mut rt, Key::Text(" ".into()), &mut clock);
        assert!(!rt.state.app.notify_prefs.done);

        rt.update(|_, tx| tx.focus("notifications-enabled", true));
        clock += 0.05;
        rt.frame(clock);
        press_key(&mut rt, Key::Enter, &mut clock);
        assert!(!rt.state.app.notify_prefs.enabled);

        assert!(!rt.state.app.notify_prefs.in_app_completions);
        focus_and_press(&mut rt, "notifications-in-app-completions", &mut clock);
        let saved: LocalPrefs = rt.state.to_local_prefs();
        assert!(saved.notify.in_app_completions);
        assert!(!saved.notify.done);
        assert!(!saved.notify.enabled);
        check_hydrated_prefs(saved);
    }

    #[inline(never)]
    fn check_hydrated_prefs(saved: LocalPrefs) {
        let json = serde_json::to_vec(&saved).expect("serialize prefs");
        let parsed: LocalPrefs = serde_json::from_slice(&json).expect("deserialize prefs");
        let mut hydrated = DesktopState::default();
        hydrated.hydrate_from_prefs(parsed);
        assert_eq!(hydrated.app.notify_prefs, saved.notify);
    }

    #[test]
    fn os_off_labels_keep_aa_contrast_in_dark_and_light_and_states_stay_distinct() {
        for palette_id in ["pocket-dark", "pocket-light"] {
            let mut st = live_state(false);
            let (pal_idx, _) = pp_state::palette_by_id(palette_id).expect("built-in palette");
            st.app.palette_index = pal_idx;
            st.theme_id = palette_id.into();
            st.app.notify_prefs.enabled = false;
            // Keep one child off so dimmed rows show both On and Off state labels.
            st.app.notify_prefs.done = false;
            st.app.active_modal = Some(ActiveModal::Notifications);
            let mut rt = Runtime::new(st, crate::ui::render_root, WIDE, Env::new(true, 1.0));
            for step in 0..4 {
                rt.frame(f64::from(step) * 0.25);
            }
            let k = build_kit_cached_for_state(&rt.state);
            let t = *k.ext::<crate::theme_kit::PocketTokens>();
            let find_text = |text: &str| {
                rt.elements()
                    .into_iter()
                    .find(|e| !e.exiting && e.text.as_deref() == Some(text))
                    .unwrap_or_else(|| panic!("{palette_id}: missing text {text:?}"))
            };
            for label in [
                "Pi finished",
                "Approvals",
                "Waiting to retry",
                "Stalled work",
                "Mentions",
                "Chat messages",
            ] {
                let el = find_text(label);
                assert!(
                    el.opacity >= 0.99,
                    "{palette_id}: OS-off label {label:?} must keep full opacity, got {}",
                    el.opacity
                );
                let ratio =
                    crate::theme_kit::contrast_ratio(el.text_color.unwrap(), t.card);
                assert!(
                    ratio >= 4.5,
                    "{palette_id}: OS-off label {label:?} contrast {ratio:.2} must be >= 4.5"
                );
            }
            for state_label in ["On", "Off"] {
                let labels: Vec<_> = rt
                    .elements()
                    .into_iter()
                    .filter(|e| {
                        !e.exiting
                            && e.text.as_deref() == Some(state_label)
                            && e.path.contains("notifications-kind-")
                    })
                    .collect();
                assert!(
                    !labels.is_empty(),
                    "{palette_id}: OS-off children must show {state_label:?} state labels"
                );
                for el in labels {
                    assert!(
                        el.opacity >= 0.99,
                        "{palette_id}: state label {state_label:?} must keep full opacity, got {}",
                        el.opacity
                    );
                    let ratio =
                        crate::theme_kit::contrast_ratio(el.text_color.unwrap(), t.card);
                    assert!(
                        ratio >= 4.5,
                        "{palette_id}: state label {state_label:?} contrast {ratio:.2} must be >= 4.5"
                    );
                }
            }
            let note = find_text("OS alerts are off. In-app pop-ups work independently.");
            assert!(note.opacity >= 0.99, "{palette_id}: OS-off note stays visible");
            assert_ne!(
                note.text_color.unwrap(),
                t.muted,
                "{palette_id}: OS-off note keeps its distinct warning ink"
            );
            let note_ratio =
                crate::theme_kit::contrast_ratio(note.text_color.unwrap(), t.well);
            assert!(
                note_ratio >= 4.5,
                "{palette_id}: OS-off note contrast {note_ratio:.2} must be >= 4.5"
            );
            let test_btn = rt
                .elements()
                .into_iter()
                .find(|e| !e.exiting && e.key.as_deref() == Some("notifications-send-test"))
                .expect("test button");
            assert!(
                test_btn.disabled,
                "{palette_id}: OS-off test notification stays disabled"
            );
        }
    }

    #[test]
    fn notifications_scroll_between_fixed_header_and_footer() {
        for size in [(860.0, 560.0), (1440.0, 900.0), (1920.0, 1080.0)] {
            let mut st = live_state(false);
            st.app.active_modal = Some(ActiveModal::Notifications);
            let mut rt = Runtime::new(st, crate::ui::render_root, size, Env::new(true, 1.0));
            for step in 0..4 {
                rt.frame(step as f64 * 0.25);
            }
            let rect = |rt: &Runtime<DesktopState>, key: &str| rt.presented(key).unwrap().0;
            let close = rect(&rt, "settings-workspace-back");
            let scroll = rect(&rt, "settings-workspace-scroll");
            let master = rect(&rt, "notifications-enabled");
            let send = rect(&rt, "notifications-send-test");
            assert!(close[1] + close[3] <= scroll[1]);
            assert!(master[0] - scroll[0] >= 24.0 && master[3] >= 44.0);
            assert!(scroll[3] > 0.0 && scroll[1] + scroll[3] <= send[1]);
            assert!(send[3] >= 38.0 && send[1] + send[3] < size.1);
            assert_no_horizontal_overflow(&rt, "settings-workspace-panel", "Notifications");

            if size.1 == 560.0 {
                rt.update(|_, tx| tx.scroll_to_bottom_instant("settings-workspace-scroll"));
                rt.frame(1.0);
                rt.frame(1.25);
                assert!(rt.scroll_offset_f64("settings-workspace-scroll").unwrap().1 > 0.0);
                assert_eq!(rect(&rt, "settings-workspace-back"), close);
                assert_eq!(rect(&rt, "notifications-send-test"), send);
            }
        }
    }

    #[test]
    fn b2_21c_sheet_passes_a11y_audit() {
        check_sheet_audit_at_size(WIDE);
        check_sheet_audit_at_size((800.0, 600.0));
    }
}
