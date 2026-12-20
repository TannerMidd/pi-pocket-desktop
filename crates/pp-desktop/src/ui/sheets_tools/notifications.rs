use rune::{El, ScrollSpec, col, el, row, text};
use rune_kit::Kit;

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketScrollBar, PocketTokens};
use crate::ui::icons;
use crate::ui::sheets_settings::widgets::{modal_header, sheet_button, sheet_toggle};

// ---------------------------------------------------------------------------
// Notifications settings sheet (`web/notify.js:185-359`, P-165, owner decision A6)
// ---------------------------------------------------------------------------

struct ToggleRowSpec {
    key: &'static str,
    title: &'static str,
    desc: &'static str,
    on: bool,
    dimmed: bool,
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
    } = spec;
    let track = row()
        .w(36.0)
        .h(20.0)
        .px(2.0)
        .items_center()
        .justify_start()
        .radius(t.r_pill)
        .fill(if on && !dimmed { t.brand_fill } else { t.well })
        .border(
            1.0,
            if on && !dimmed {
                t.brand_fill
            } else {
                t.hair_strong
            },
        )
        .child(if on { el().grow(1.0) } else { el() })
        .child(
            el().size(14.0, 14.0)
                .radius(t.r_pill)
                .fill(if on && !dimmed {
                    t.brand_fill_ink
                } else {
                    t.muted
                }),
        );

    let title_color = if dimmed { t.muted } else { t.text };

    let content = row()
        .key(key)
        .w_full()
        .min_w(24.0)
        .min_h(44.0)
        .px(16.0)
        .py(14.0)
        .gap(12.0)
        .items_center()
        .radius(t.r_card)
        .fill(t.card)
        .border(1.0, t.hair)
        .hover_fill(k.c.hover)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(4.0)
                .child(text(title).font(k.ty.ui_medium).color(title_color).flow())
                .child(
                    text(desc)
                        .font(k.ty.small)
                        .color(t.muted)
                        .flow()
                        .a11y_hidden(),
                ),
        )
        .child(track.a11y_hidden());

    sheet_toggle(content, title, Some(desc), on, k, on_toggle)
}

/// Renders the per-device Notifications settings sheet (`ActiveModal::Notifications`).
pub fn render_notifications_modal(s: &DesktopState, k: &Kit) -> El {
    let t = k.ext::<PocketTokens>();
    let prefs = s.app.notify_prefs;

    let header = modal_header(
        "notifications",
        &icons::PULSE,
        "Notifications",
        Some("In-app pop-ups and OS alerts on this device"),
        None,
        k,
        &t,
    );

    let completions_row = toggle_setting_row(
        ToggleRowSpec {
            key: "notifications-in-app-completions",
            title: "In-app completion pop-ups",
            desc: "Show “Pi finished”, “Completed” and “Outcome unclear” in the app",
            on: prefs.in_app_completions,
            dimmed: false,
        },
        k,
        &t,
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
        },
        k,
        &t,
        |st: &mut DesktopState| {
            st.app.notify_prefs.enabled = !st.app.notify_prefs.enabled;
            st.save_prefs();
        },
    );

    let dimmed = !prefs.enabled;
    let kinds_list = col()
        .key("notifications-kinds-list")
        .w_full()
        .min_w(0.0)
        .gap(12.0)
        .child(toggle_setting_row(
            ToggleRowSpec {
                key: "notifications-kind-done",
                title: "Pi finished",
                desc: "Runs you took part in",
                on: prefs.done,
                dimmed,
            },
            k,
            &t,
            |st: &mut DesktopState| {
                st.app.notify_prefs.done = !st.app.notify_prefs.done;
                st.save_prefs();
            },
        ))
        .child(toggle_setting_row(
            ToggleRowSpec {
                key: "notifications-kind-approval",
                title: "Approvals",
                desc: "Lancet Guard prompts (allow or deny from the notification)",
                on: prefs.approval,
                dimmed,
            },
            k,
            &t,
            |st: &mut DesktopState| {
                st.app.notify_prefs.approval = !st.app.notify_prefs.approval;
                st.save_prefs();
            },
        ))
        .child(toggle_setting_row(
            ToggleRowSpec {
                key: "notifications-kind-limit",
                title: "Waiting to retry",
                desc: "Waits 10+ minutes to retry",
                on: prefs.limit,
                dimmed,
            },
            k,
            &t,
            |st: &mut DesktopState| {
                st.app.notify_prefs.limit = !st.app.notify_prefs.limit;
                st.save_prefs();
            },
        ))
        .child(toggle_setting_row(
            ToggleRowSpec {
                key: "notifications-kind-stalled",
                title: "Stalled work",
                desc: "Subagent or linked session hits its stall limit",
                on: prefs.stalled,
                dimmed,
            },
            k,
            &t,
            |st: &mut DesktopState| {
                st.app.notify_prefs.stalled = !st.app.notify_prefs.stalled;
                st.save_prefs();
            },
        ))
        .child(toggle_setting_row(
            ToggleRowSpec {
                key: "notifications-kind-mention",
                title: "Mentions",
                desc: "When someone @mentions you in a chat",
                on: prefs.mention,
                dimmed,
            },
            k,
            &t,
            |st: &mut DesktopState| {
                st.app.notify_prefs.mention = !st.app.notify_prefs.mention;
                st.save_prefs();
            },
        ))
        .child(toggle_setting_row(
            ToggleRowSpec {
                key: "notifications-kind-chat",
                title: "Chat messages",
                desc: "In sessions you take part in",
                on: prefs.chat,
                dimmed,
            },
            k,
            &t,
            |st: &mut DesktopState| {
                st.app.notify_prefs.chat = !st.app.notify_prefs.chat;
                st.save_prefs();
            },
        ));

    let test_btn_body = row()
        .key("notifications-send-test")
        .min_h(38.0)
        .px(16.0)
        .py(8.0)
        .center()
        .radius(t.r_control)
        .fill(t.brand_fill)
        .hover_fill(t.brand_fill_hover)
        .child(
            text("Send a test notification")
                .font(k.ty.ui_medium)
                .color(t.brand_fill_ink),
        );
    let test_btn = sheet_button(
        test_btn_body,
        "Send a test notification",
        !prefs.enabled,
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
    );

    let mut body_inner = col()
        .key("notifications-body")
        .w_full()
        .min_w(0.0)
        .padding(28.0)
        .gap(18.0)
        .child(completions_row)
        .child(master_row)
        .child(
            text("Notify me about")
                .key("notifications-group-title")
                .font(k.ty.small_medium)
                .color(t.muted),
        );

    if dimmed {
        body_inner = body_inner.child(
            text("OS alerts are off. In-app pop-ups work independently.")
                .key("notifications-idle-note")
                .font(k.ty.small)
                .color(t.muted)
                .flow(),
        );
    }

    body_inner = body_inner.child(kinds_list);

    let scroll_body = col()
        .key("notifications-scroll")
        .label("Notifications")
        .w_full()
        .min_w(0.0)
        .h(520.0)
        .shrink()
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(body_inner)
        .pocket_scroll_bar(k);

    col()
        .key("notifications-modal-card")
        .w_full()
        .min_w(0.0)
        .min_h(0.0)
        .child(header)
        .child(scroll_body)
        .child(
            row()
                .key("notifications-footer")
                .w_full()
                .px(28.0)
                .py(16.0)
                .justify_end()
                .fill(t.card)
                .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
                .child(test_btn),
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
                    && (*offset - 2.0).abs() < 0.05
                    && color_close(*color, ring_color)
            )
        })
    }

    #[inline(never)]
    fn check_opens_from_session_menu(collab: bool) {
        let mut st = live_state(collab);
        st.app.active_modal = Some(ActiveModal::SessionMenu);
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
            "notifications-panel",
            &format!("B2-21c Notifications sheet {}x{}", size.0, size.1),
        );

        let expected_controls = [
            ("notifications-close", "Close"),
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
    fn notifications_scroll_between_fixed_header_and_footer() {
        for size in [(860.0, 560.0), (1440.0, 900.0), (1920.0, 1080.0)] {
            let mut st = live_state(false);
            st.app.active_modal = Some(ActiveModal::Notifications);
            let mut rt = Runtime::new(st, crate::ui::render_root, size, Env::new(true, 1.0));
            for step in 0..4 {
                rt.frame(step as f64 * 0.25);
            }
            let rect = |rt: &Runtime<DesktopState>, key: &str| rt.presented(key).unwrap().0;
            let close = rect(&rt, "notifications-close");
            let scroll = rect(&rt, "notifications-scroll");
            let master = rect(&rt, "notifications-enabled");
            let send = rect(&rt, "notifications-send-test");
            assert!(close[1] + close[3] <= scroll[1]);
            assert!(master[0] - scroll[0] >= 24.0 && master[3] >= 44.0);
            assert!(scroll[3] > 0.0 && scroll[1] + scroll[3] <= send[1]);
            assert!(send[3] >= 38.0 && send[1] + send[3] < size.1);
            assert_no_horizontal_overflow(&rt, "notifications-panel", "Notifications");

            if size.1 == 560.0 {
                rt.update(|_, tx| tx.scroll_to_bottom_instant("notifications-scroll"));
                rt.frame(1.0);
                rt.frame(1.25);
                assert!(rt.scroll_offset_f64("notifications-scroll").unwrap().1 > 0.0);
                assert_eq!(rect(&rt, "notifications-close"), close);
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
