use pp_protocol::types::{ConversationId, GoalState, WatchState};
use rune::{Color, Cursor, El, Tx, col, el, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, Kit, headless};

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;
use crate::ui::boards::can_steer;
use crate::ui::sheets_settings::widgets::kit_focus_ring;

use super::super::status_tint;

fn goal_tint(status: &str, t: &PocketTokens) -> (Color, Color) {
    match status.trim().to_ascii_lowercase().as_str() {
        "met" => (t.ok, t.ok_soft),
        "gave-up" => (t.err, t.err_soft),
        "working" | "" => (t.warn, t.warn_soft),
        other => status_tint(other, t),
    }
}

fn watch_tint(status: &str, t: &PocketTokens) -> (Color, Color) {
    match status.trim().to_ascii_lowercase().as_str() {
        "merged" => (t.ok, t.ok_soft),
        "watching" | "" => (t.link, t.link.alpha(0.14)),
        "closed" | "gave-up" | "expired" | "error" | "failed" => (t.err, t.err_soft),
        other => status_tint(other, t),
    }
}

fn goal_bar_text(g: &GoalState) -> String {
    match g.status.as_str() {
        "met" if g.max > 0 => format!(
            "Done: {} passes (check {} of {}).",
            g.command, g.tries, g.max
        ),
        "met" => format!("Done: {} passes.", g.command),
        "gave-up" if g.max > 0 => format!(
            "Stopped: {} still fails after {} checks.",
            g.command, g.max
        ),
        "gave-up" => format!("Stopped: {} still fails.", g.command),
        _ if g.tries > 0 && g.max > 0 => format!(
            "Until {} passes · check {} of {} failed.",
            g.command, g.tries, g.max
        ),
        _ => format!("Until {} passes.", g.command),
    }
}

fn watch_checks_label(checks: Option<&str>) -> Option<&'static str> {
    match checks.map(str::trim) {
        Some("pending") => Some("checks running"),
        Some("passed") => Some("checks pass"),
        Some("failed") => Some("checks failed"),
        _ => None,
    }
}

fn watch_bar_text(w: &WatchState) -> String {
    let note = w.note.as_deref().map(str::trim).filter(|s| !s.is_empty());
    match w.status.as_str() {
        "watching" | "" => {
            let mut out = format!("Watching PR #{}", w.number);
            if let Some(checks) = watch_checks_label(w.checks.as_deref()) {
                out.push_str(" · ");
                out.push_str(checks);
            }
            if w.sent > 0 {
                if w.max > 0 {
                    out.push_str(&format!(" · {} of {} sent", w.sent, w.max));
                } else {
                    out.push_str(&format!(" · {} sent", w.sent));
                }
            }
            if w.unchecked {
                out.push_str(" · owner's comments only");
            }
            if w.errors > 0 {
                out.push_str(" · last look failed");
            } else if note.is_some() {
                out.push_str(" · waiting");
            }
            out
        }
        "merged" => format!("PR #{} was merged.", w.number),
        "closed" => format!("PR #{} was closed.", w.number),
        "gave-up" if w.max > 0 => format!(
            "PR #{} had more to tell than {} messages: watch stopped.",
            w.number, w.max
        ),
        "gave-up" => format!("PR #{} watch stopped.", w.number),
        "expired" => format!(
            "PR #{} had nothing new for two weeks: watch stopped.",
            w.number
        ),
        _ => {
            let reason = note.unwrap_or("something went wrong").trim_end_matches('.');
            format!("PR #{} could not be watched: {reason}.", w.number)
        }
    }
}

fn watch_bar_tooltip(w: &WatchState) -> Option<String> {
    let mut parts = Vec::new();
    let title = w.title.trim();
    if !title.is_empty() {
        parts.push(title);
    }
    if w.unchecked {
        parts.push("Only the repository owner's comments count (write access cannot be verified).");
    }
    if let Some(note) = w.note.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        parts.push(note);
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("\n"))
    }
}

/// The PR link to open: only what `crate::links::safe_web_url` accepts (SEC-FIX-1, finding 5).
fn safe_pr_url(raw: &str) -> Option<String> {
    crate::links::safe_web_url(raw).map(String::from)
}

fn open_pr_button(number: u64, url: String, fg: Color, k: &Kit, t: &PocketTokens) -> El {
    let body = row()
        .key("composer-watch-open")
        .min_w(24.0)
        .min_h(24.0)
        .px(8.0)
        .py(3.0)
        .center()
        .radius(t.r_control)
        .fill(Color::TRANSPARENT)
        .hover_fill(k.c.hover)
        .child(text("Open PR").font(k.ty.small_medium).color(fg));
    let content = kit_focus_ring(body.cursor(Cursor::Pointer).hit(), k);
    headless::Button::new(content)
        .label(format!("Open PR #{number}"))
        .press_on_return(true)
        .on_press(move |st: &mut DesktopState, tx: &mut Tx| {
            if let Err(err) = tx.open_url(&url) {
                st.app
                    .push_notice("error", format!("Could not open pull request: {err}"));
            }
        })
        .build()
}

pub(crate) fn render_goal_watch_bar(
    s: &DesktopState,
    room_id: ConversationId,
    goal: Option<&GoalState>,
    watch: Option<&WatchState>,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let steer = can_steer(s);
    let mut strip = col()
        .key("composer-goal-watch-bar")
        .w_full()
        .gap(6.0);

    if let Some(g) = goal {
        let (fg, bg) = goal_tint(&g.status, t);
        let label = goal_bar_text(g);
        let clear_label = if matches!(g.status.as_str(), "met" | "gave-up") {
            "Dismiss"
        } else {
            "Clear"
        };
        let mut bar = row()
            .key("composer-goal-pill")
            .w_full()
            .items_center()
            .flex_wrap()
            .gaps(6.0, 8.0)
            .px(12.0)
            .py(6.0)
            .radius(t.r_row)
            .fill(bg)
            .border(1.0, fg.alpha(0.3))
            .child(
                row()
                    .key("composer-goal-text-wrap")
                    .grow(1.0)
                    .fluid()
                    .items_center()
                    .gap(8.0)
                    .child(el().size(6.0, 6.0).radius(3.0).fill(fg))
                    .child(
                        text(label)
                            .key("composer-goal-text")
                            .font(k.ty.small_medium.mono())
                            .color(fg)
                            .flow(),
                    ),
            );
        if steer {
            bar = bar.child(
                Button::new(clear_label)
                    .variant(ButtonVariant::Ghost)
                    .control_size(ControlSize::Regular)
                    .press_on_return(true)
                    .on_press(move |st: &mut DesktopState| {
                        st.clear_goal(room_id);
                    })
                    .build(k)
                    .key("composer-goal-clear"),
            );
        }
        strip = strip.child(bar);
    }

    if let Some(w) = watch {
        let (fg, bg) = watch_tint(&w.status, t);
        let label = watch_bar_text(w);
        let stop_label = if w.status.is_empty() || w.status == "watching" {
            "Stop"
        } else {
            "Dismiss"
        };
        let mut actions = row()
            .key("composer-watch-actions")
            .items_center()
            .gap(4.0);
        let mut has_actions = false;
        if let Some(url) = safe_pr_url(&w.url) {
            actions = actions.child(open_pr_button(w.number, url, fg, k, t));
            has_actions = true;
        }
        if steer {
            actions = actions.child(
                Button::new(stop_label)
                    .variant(ButtonVariant::Ghost)
                    .control_size(ControlSize::Regular)
                    .press_on_return(true)
                    .on_press(move |st: &mut DesktopState| {
                        st.unwatch_pr(room_id);
                    })
                    .build(k)
                    .key("composer-watch-stop"),
            );
            has_actions = true;
        }
        let mut text_wrap = row()
            .key("composer-watch-text-wrap")
            .grow(1.0)
            .fluid()
            .items_center()
            .gap(8.0)
            .child(el().size(6.0, 6.0).radius(3.0).fill(fg))
            .child(
                text(label)
                    .key("composer-watch-text")
                    .font(k.ty.small_medium)
                    .color(fg)
                    .flow(),
            );
        if let Some(tip) = watch_bar_tooltip(w) {
            text_wrap = text_wrap.hit().help(tip);
        }
        let mut bar = row()
            .key("composer-watch-pill")
            .w_full()
            .items_center()
            .flex_wrap()
            .gaps(6.0, 8.0)
            .px(12.0)
            .py(6.0)
            .radius(t.r_row)
            .fill(bg)
            .border(1.0, fg.alpha(0.3))
            .child(text_wrap);
        if has_actions {
            bar = bar.child(actions);
        }
        strip = strip.child(bar);
    }

    strip
}

#[cfg(test)]
mod tests {
    /// SEC-FIX-1 (finding 5): user info, a bad escape or a NUL never opens.
    #[test]
    fn sec5_pr_url_uses_the_shared_link_check() {
        for bad in [
            "https://github.com@evil.example/pr/1",
            "https://u:p@github.com/o/r/pull/1",
            "https://github.com/o/r/pull/1%00",
            "https://github.com/o/r/pull/%zz",
            "javascript:alert(1)",
        ] {
            assert_eq!(super::safe_pr_url(bad), None, "{bad:?}");
        }
        assert!(super::safe_pr_url("https://github.com/o/r/pull/1").is_some());
    }

    use pp_protocol::types::{GoalState, WatchState, WorktreeReleased};
    use pp_state::{ActiveModal, ConnectionStatus};
    use rune::runtime::ElementInfo;
    use rune::{Color, Env, Key, KeyEvent, Mods, PaintCommand, Runtime};
    use tokio::sync::mpsc;

    use crate::app_state::DesktopState;
    use crate::text_flow::check::assert_no_horizontal_overflow;
    use crate::theme_kit::build_kit_cached_for_state;
    use crate::worker::BackendCommand;

    fn find_el(rt: &Runtime<DesktopState>, key: &str) -> ElementInfo {
        rt.elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("expected element with key `{key}`"))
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

    fn color_close(a: Color, b: Color) -> bool {
        (a.r - b.r).abs() < 1e-3
            && (a.g - b.g).abs() < 1e-3
            && (a.b - b.b).abs() < 1e-3
            && (a.a - b.a).abs() < 1e-3
    }

    fn has_kit_focus_ring(rt: &mut Runtime<DesktopState>, clock: f64, ring_color: Color) -> bool {
        let snap = rt.frame_snapshot(clock);
        snap.snapshot.commands.iter().any(|cmd| {
            matches!(
                cmd,
                PaintCommand::Outline {
                    width,
                    color,
                    ..
                } if *width > 0.0 && color_close(*color, ring_color)
            )
        })
    }

    fn tab_until_focused(rt: &mut Runtime<DesktopState>, target_key: &str, clock: &mut f64) -> bool {
        for _ in 0..120 {
            rt.key(KeyEvent {
                key: Key::Tab,
                mods: Mods::NONE,
            });
            *clock += 0.05;
            rt.frame(*clock);
            if rt.presented_focus_key() == Some(target_key) {
                return true;
            }
        }
        false
    }

    fn connected_chat_state() -> (DesktopState, mpsc::UnboundedReceiver<BackendCommand>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.app.connection = ConnectionStatus::Connected {
            url: "http://127.0.0.1:8787".into(),
        };
        st.app.user.role = "owner".into();
        st.app.server_meta.extensions = vec!["pocket-goals".into(), "pocket-triggers".into()];
        (st, rx)
    }

    #[test]
    fn b223a_p130_p132_goal_watch_bar_clear_stop_a11y_and_no_overflow() {
        let (mut st, mut rx) = connected_chat_state();
        let long_cmd = "cargo test --workspace --locked -- /home/user/Development/a-very-long-path-without-spaces-that-must-wrap-cleanly/target";
        let long_title = "Fix_pull_request_watcher_overflow_with_a_very_long_unspaced_identifier_and_extra_words";
        {
            let room = st.app.rooms.get_mut(&101).unwrap();
            room.goal = Some(GoalState {
                command: long_cmd.into(),
                by: Some("Owner".into()),
                status: "working".into(),
                tries: 1,
                max: 5,
            });
            room.watch = Some(WatchState {
                number: 12,
                url: "https://github.com/octo/repo/pull/12".into(),
                title: long_title.into(),
                status: "watching".into(),
                ..Default::default()
            });
        }
        drain_cmds(&mut rx);
        let focus_ring_color = build_kit_cached_for_state(&st).c.border_focus;

        let mut rt = Runtime::new(
            st,
            crate::ui::render_root,
            (1280.0, 800.0),
            Env::new(true, 1.0),
        );
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }

        // 1. Both bars render with zero horizontal overflow at desktop width.
        assert!(has_key(&rt, "composer-goal-pill"));
        assert!(has_key(&rt, "composer-watch-pill"));
        assert_no_horizontal_overflow(
            &rt,
            "composer-goal-watch-bar",
            "goal/watch bar at 1280x800",
        );

        // 2. Narrow viewport also has zero horizontal overflow.
        let (mut narrow_st, _narrow_rx) = connected_chat_state();
        {
            let room = narrow_st.app.rooms.get_mut(&101).unwrap();
            room.goal = Some(GoalState {
                command: long_cmd.into(),
                by: Some("Owner".into()),
                status: "working".into(),
                tries: 1,
                max: 5,
            });
            room.watch = Some(WatchState {
                number: 12,
                url: "https://github.com/octo/repo/pull/12".into(),
                title: long_title.into(),
                status: "watching".into(),
                ..Default::default()
            });
        }
        let mut narrow_rt = Runtime::new(
            narrow_st,
            crate::ui::render_root,
            (460.0, 700.0),
            Env::new(true, 1.0),
        );
        for step in 0..4 {
            narrow_rt.frame(step as f64 * 0.5);
        }
        assert_no_horizontal_overflow(
            &narrow_rt,
            "composer-goal-watch-bar",
            "goal/watch bar at 460x700",
        );

        // 3. Accessibility: role=button, accessible name, focusable.
        for (key, expected_name) in [
            ("composer-goal-clear", "Clear"),
            ("composer-watch-open", "Open PR #12"),
            ("composer-watch-stop", "Stop"),
        ] {
            let el = find_el(&rt, key);
            assert_eq!(el.role, "button", "`{key}` must expose role=button");
            let name = el
                .accessible_name
                .clone()
                .or(el.label.clone())
                .unwrap_or_default();
            assert_eq!(
                name, expected_name,
                "`{key}` must expose accessible name `{expected_name}`"
            );
            assert!(el.focusable, "`{key}` must be focusable");
        }

        // 4. Click Clear -> ClearGoal; click Stop -> UnwatchPr.
        rt.try_click("composer-goal-clear").expect("click Clear");
        rt.frame(2.5);
        let cmds = drain_cmds(&mut rx);
        assert!(
            cmds.iter().any(|c| matches!(c, BackendCommand::ClearGoal { id: 101 })),
            "Clear must dispatch ClearGoal, got {cmds:?}"
        );

        rt.try_click("composer-watch-stop").expect("click Stop");
        rt.frame(3.0);
        let cmds = drain_cmds(&mut rx);
        assert!(
            cmds.iter().any(|c| matches!(c, BackendCommand::UnwatchPr { id: 101 })),
            "Stop must dispatch UnwatchPr, got {cmds:?}"
        );

        // 5. Keyboard: Tab focus + kit focus ring + Return and Space on Clear and Stop.
        let mut clock = 3.5;
        assert!(
            tab_until_focused(&mut rt, "composer-goal-clear", &mut clock),
            "Tab must reach composer-goal-clear"
        );
        assert!(
            has_kit_focus_ring(&mut rt, clock, focus_ring_color),
            "focused Clear button must paint kit focus ring"
        );
        rt.key(KeyEvent {
            key: Key::Enter,
            mods: Mods::NONE,
        });
        clock += 0.1;
        rt.frame(clock);
        assert!(
            drain_cmds(&mut rx)
                .iter()
                .any(|c| matches!(c, BackendCommand::ClearGoal { id: 101 })),
            "Return on Clear must dispatch ClearGoal"
        );
        rt.key(KeyEvent {
            key: Key::Text(" ".into()),
            mods: Mods::NONE,
        });
        clock += 0.1;
        rt.frame(clock);
        assert!(
            drain_cmds(&mut rx)
                .iter()
                .any(|c| matches!(c, BackendCommand::ClearGoal { id: 101 })),
            "Space on Clear must dispatch ClearGoal"
        );

        assert!(
            tab_until_focused(&mut rt, "composer-watch-stop", &mut clock),
            "Tab must reach composer-watch-stop"
        );
        assert!(
            has_kit_focus_ring(&mut rt, clock, focus_ring_color),
            "focused Stop button must paint kit focus ring"
        );
        rt.key(KeyEvent {
            key: Key::Enter,
            mods: Mods::NONE,
        });
        clock += 0.1;
        rt.frame(clock);
        assert!(
            drain_cmds(&mut rx)
                .iter()
                .any(|c| matches!(c, BackendCommand::UnwatchPr { id: 101 })),
            "Return on Stop must dispatch UnwatchPr"
        );
        rt.key(KeyEvent {
            key: Key::Text(" ".into()),
            mods: Mods::NONE,
        });
        clock += 0.1;
        rt.frame(clock);
        assert!(
            drain_cmds(&mut rx)
                .iter()
                .any(|c| matches!(c, BackendCommand::UnwatchPr { id: 101 })),
            "Space on Stop must dispatch UnwatchPr"
        );

        // 6. Ended states show "Dismiss" label.
        {
            let room = rt.state.app.rooms.get_mut(&101).unwrap();
            room.goal.as_mut().unwrap().status = "met".into();
            room.watch.as_mut().unwrap().status = "merged".into();
        }
        rt.invalidate();
        clock += 0.5;
        rt.frame(clock);
        let clear_el = find_el(&rt, "composer-goal-clear");
        let clear_name = clear_el
            .accessible_name
            .or(clear_el.label)
            .unwrap_or_default();
        assert_eq!(clear_name, "Dismiss");
        let stop_el = find_el(&rt, "composer-watch-stop");
        let stop_name = stop_el
            .accessible_name
            .or(stop_el.label)
            .unwrap_or_default();
        assert_eq!(stop_name, "Dismiss");

        // 7. Viewers cannot Clear or Stop (buttons hidden).
        rt.state.app.user.role = "viewer".into();
        rt.invalidate();
        clock += 0.5;
        rt.frame(clock);
        assert!(has_key(&rt, "composer-goal-pill"));
        assert!(has_key(&rt, "composer-watch-pill"));
        assert!(!has_key(&rt, "composer-goal-clear"));
        assert!(!has_key(&rt, "composer-watch-stop"));
    }

    #[test]
    fn b223a_p132_session_menu_watch_pr_item_a11y_and_dispatch() {
        let (mut st, mut rx) = connected_chat_state();
        st.app.active_modal = Some(ActiveModal::SessionMenu);
        crate::ui::overlays::filter_menu(&mut st, "Watch pull request");
        drain_cmds(&mut rx);
        let focus_ring_color = build_kit_cached_for_state(&st).c.border_focus;

        let mut rt = Runtime::new(
            st,
            crate::ui::render_root,
            (1280.0, 800.0),
            Env::new(true, 1.0),
        );
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }

        // Row renders with role=button, accessible name, focusable, zero overflow.
        let el = find_el(&rt, "smenu-act-watch-pr");
        assert_eq!(el.role, "button");
        let name = el
            .accessible_name
            .clone()
            .or(el.label.clone())
            .unwrap_or_default();
        assert_eq!(name, "Watch pull request");
        assert!(el.focusable);
        assert_no_horizontal_overflow(&rt, "session-menu-panel", "session menu with watch PR");

        // Scroll the row into the menu viewport, then Tab to it with the kit focus ring.
        let mut clock = 2.5;
        for _ in 0..8 {
            let scroller = find_el(&rt, "session-menu-scroll");
            let target = find_el(&rt, "smenu-act-watch-pr");
            let [sx, sy, sw, sh] = scroller.rect;
            let [_, ty, _, th] = target.rect;
            if ty + th <= sy + sh - 4.0 && ty >= sy + 4.0 {
                break;
            }
            let delta = (ty + th) - (sy + sh - 32.0);
            rt.wheel(sx + sw * 0.5, sy + sh * 0.5, -delta.max(120.0));
            clock += 0.1;
            rt.frame(clock);
            clock += 0.4;
            rt.frame(clock);
        }
        assert!(
            tab_until_focused(&mut rt, "smenu-act-watch-pr", &mut clock),
            "Tab must reach Watch pull request in session menu"
        );
        assert!(
            has_kit_focus_ring(&mut rt, clock, focus_ring_color),
            "focused Watch pull request row must paint kit focus ring"
        );
        rt.key(KeyEvent {
            key: Key::Enter,
            mods: Mods::NONE,
        });
        clock += 0.1;
        rt.frame(clock);
        assert_eq!(rt.state.app.active_modal, None, "menu must close on action");
        let cmds = drain_cmds(&mut rx);
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::WatchPr {
                    id: 101,
                    pr: None,
                    request_id: None
                }
            )),
            "Return on Watch pull request menu item must dispatch WatchPr(None), got {cmds:?}"
        );

        // Space also activates Watch pull request.
        rt.state.app.active_modal = Some(ActiveModal::SessionMenu);
        crate::ui::overlays::filter_menu(&mut rt.state, "Watch pull request");
        rt.invalidate();
        clock += 0.5;
        rt.frame(clock);
        assert!(
            tab_until_focused(&mut rt, "smenu-act-watch-pr", &mut clock),
            "Tab must reach Watch pull request again"
        );
        rt.key(KeyEvent {
            key: Key::Text(" ".into()),
            mods: Mods::NONE,
        });
        clock += 0.1;
        rt.frame(clock);
        assert_eq!(rt.state.app.active_modal, None, "menu must close on Space");
        let cmds_space = drain_cmds(&mut rx);
        assert!(
            cmds_space.iter().any(|c| matches!(
                c,
                BackendCommand::WatchPr {
                    id: 101,
                    pr: None,
                    request_id: None
                }
            )),
            "Space on Watch pull request menu item must dispatch WatchPr(None), got {cmds_space:?}"
        );

        // Hidden when already watching, when viewer, when worktree released, or when triggers off.
        rt.state.app.active_modal = Some(ActiveModal::SessionMenu);
        crate::ui::overlays::filter_menu(&mut rt.state, "Watch pull request");
        rt.state.app.rooms.get_mut(&101).unwrap().watch = Some(WatchState {
            number: 12,
            url: String::new(),
            title: String::new(),
            status: "watching".into(),
            ..Default::default()
        });
        rt.invalidate();
        clock += 0.5;
        rt.frame(clock);
        assert!(!has_key(&rt, "smenu-act-watch-pr"));

        rt.state.app.rooms.get_mut(&101).unwrap().watch = None;
        rt.state.app.user.role = "viewer".into();
        rt.invalidate();
        clock += 0.5;
        rt.frame(clock);
        assert!(!has_key(&rt, "smenu-act-watch-pr"));

        rt.state.app.user.role = "owner".into();
        rt.state.app.rooms.get_mut(&101).unwrap().header.worktree_released =
            Some(WorktreeReleased {
                branch: "feat/x".into(),
                source: None,
                at: 1000,
                state: "released".into(),
            });
        rt.invalidate();
        clock += 0.5;
        rt.frame(clock);
        assert!(!has_key(&rt, "smenu-act-watch-pr"));

        rt.state.app.rooms.get_mut(&101).unwrap().header.worktree_released = None;
        rt.state.app.server_meta.extensions = vec!["pocket-goals".into()];
        rt.invalidate();
        clock += 0.5;
        rt.frame(clock);
        assert!(!has_key(&rt, "smenu-act-watch-pr"));
    }

    fn render_watch_scenario(
        watch_json: &str,
        viewport: (f32, f32),
        label: &str,
    ) -> (String, Option<String>, bool, [f32; 4], [f32; 4], [f32; 4]) {
        let watch: WatchState = serde_json::from_str(watch_json).expect("parse WatchState");
        let (mut st, _rx) = connected_chat_state();
        st.app.rooms.get_mut(&101).unwrap().watch = Some(watch);
        let mut rt = Runtime::new(st, crate::ui::render_root, viewport, Env::new(true, 1.0));
        let mut clock = 0.0;
        for _ in 0..4 {
            rt.frame(clock);
            clock += 0.5;
        }
        assert_no_horizontal_overflow(&rt, "composer-goal-watch-bar", label);
        let text_el = find_el(&rt, "composer-watch-text");
        let pill_el = find_el(&rt, "composer-watch-pill");
        let wrap_el = find_el(&rt, "composer-watch-text-wrap");
        let actions_el = find_el(&rt, "composer-watch-actions");
        let tooltip = pill_el.help.or(wrap_el.help).or(text_el.help);

        // Hover the watch text area and advance clock so Rune shows the help tooltip.
        let cx = wrap_el.rect[0] + wrap_el.rect[2] * 0.5;
        let cy = wrap_el.rect[1] + wrap_el.rect[3] * 0.5;
        rt.pointer_move(cx, cy);
        clock += 0.05;
        rt.frame(clock);
        clock += 1.0;
        rt.frame(clock);
        let hovered_tip_shown = rt.help_tooltip().is_some();

        (
            text_el.text.unwrap_or_default(),
            tooltip,
            hovered_tip_shown,
            text_el.rect,
            wrap_el.rect,
            actions_el.rect,
        )
    }

    #[test]
    fn t67_x158_watch_bar_shows_checks_and_sent() {
        // 1. Watching with checks pass + sent count fits on one line at 900x700.
        let (compact_text, compact_tip, compact_hovered, text_rect, wrap_rect, actions_rect) =
            render_watch_scenario(
                r#"{
                    "number": 41,
                    "url": "https://github.com/octo/repo/pull/41",
                    "title": "Tighten watch bar",
                    "status": "watching",
                    "checks": "passed",
                    "sent": 2,
                    "max": 5,
                    "note": null,
                    "errors": 0,
                    "by": "u-owner"
                }"#,
                (900.0, 700.0),
                "watch bar checks pass + sent at 900x700",
            );
        assert_eq!(compact_text, "Watching PR #41 · checks pass · 2 of 5 sent");
        assert_eq!(compact_tip.as_deref(), Some("Tighten watch bar"));
        assert!(compact_hovered, "hovering watch bar must show its tooltip");
        assert!(
            text_rect[3] <= 24.0,
            "typical watch bar text must stay on one line at 900x700, got rect {text_rect:?}"
        );
        assert!(
            (wrap_rect[1] - actions_rect[1]).abs() < 16.0,
            "watch text {wrap_rect:?} and actions {actions_rect:?} must sit on one line at 900x700"
        );

        // 2. Watching with all details: checks, sent/max, unchecked, and last-look error.
        let (watching_text, watching_tip, watching_hovered, _, _, _) = render_watch_scenario(
            r#"{
                "number": 42,
                "url": "https://github.com/octo/repo/pull/42",
                "title": "Fix PR watch bar",
                "status": "watching",
                "checks": "passed",
                "sent": 2,
                "max": 5,
                "note": "gh api: HTTP 502 Bad Gateway",
                "errors": 1,
                "by": "u-owner",
                "unchecked": true
            }"#,
            (900.0, 700.0),
            "watch bar with checks, sent, unchecked, error at 900x700",
        );
        assert_eq!(
            watching_text,
            "Watching PR #42 · checks pass · 2 of 5 sent · owner's comments only · last look failed"
        );
        let tip = watching_tip.expect("watch bar tooltip");
        assert!(tip.contains("Fix PR watch bar"), "tooltip missing title: {tip}");
        assert!(
            tip.contains("Only the repository owner's comments count"),
            "tooltip missing unchecked reason: {tip}"
        );
        assert!(
            tip.contains("gh api: HTTP 502 Bad Gateway"),
            "tooltip missing last-look note: {tip}"
        );
        assert!(watching_hovered, "hovering watch bar must show full tooltip");

        // 3. Watching with pending checks and a waiting note (errors == 0, sent == 0).
        let (waiting_text, waiting_tip, _, _, _, _) = render_watch_scenario(
            r#"{
                "number": 43,
                "url": "https://github.com/octo/repo/pull/43",
                "title": "Add tests",
                "status": "watching",
                "checks": "pending",
                "sent": 0,
                "max": 5,
                "note": "Someone else is driving",
                "errors": 0,
                "by": "u-owner"
            }"#,
            (900.0, 700.0),
            "watch bar waiting at 900x700",
        );
        assert_eq!(
            waiting_text,
            "Watching PR #43 · checks running · waiting"
        );
        let wtip = waiting_tip.expect("waiting tooltip");
        assert!(
            wtip.contains("Someone else is driving"),
            "tooltip missing waiting note: {wtip}"
        );

        // 4. Watching with failed checks and checks = "none" omitted.
        let (failed_checks_text, _, _, _, _, _) = render_watch_scenario(
            r#"{
                "number": 46,
                "url": "https://github.com/octo/repo/pull/46",
                "title": "Broken CI",
                "status": "watching",
                "checks": "failed",
                "sent": 1,
                "max": 5,
                "note": null,
                "errors": 0,
                "by": "u-owner"
            }"#,
            (900.0, 700.0),
            "watch bar failed checks at 900x700",
        );
        assert_eq!(
            failed_checks_text,
            "Watching PR #46 · checks failed · 1 of 5 sent"
        );

        let (none_checks_text, _, _, _, _, _) = render_watch_scenario(
            r#"{
                "number": 47,
                "url": "https://github.com/octo/repo/pull/47",
                "title": "No checks",
                "status": "watching",
                "checks": "none",
                "sent": 0,
                "max": 5,
                "note": null,
                "errors": 0,
                "by": "u-owner"
            }"#,
            (900.0, 700.0),
            "watch bar checks=none at 900x700",
        );
        assert_eq!(none_checks_text, "Watching PR #47");

        // 5. Ended states: gave-up shows max count; failed shows note and wraps cleanly.
        let (gave_up_text, _, _, _, _, _) = render_watch_scenario(
            r#"{
                "number": 44,
                "url": "https://github.com/octo/repo/pull/44",
                "title": "Noisy PR",
                "status": "gave-up",
                "checks": "failed",
                "sent": 5,
                "max": 5,
                "note": null,
                "errors": 0,
                "by": "u-owner"
            }"#,
            (900.0, 700.0),
            "watch bar gave-up at 900x700",
        );
        assert_eq!(
            gave_up_text,
            "PR #44 had more to tell than 5 messages: watch stopped."
        );

        let (failed_text, _, _, _, _, _) = render_watch_scenario(
            r#"{
                "number": 45,
                "url": "https://github.com/octo/repo/pull/45",
                "title": "Broken watch",
                "status": "failed",
                "checks": null,
                "sent": 0,
                "max": 5,
                "note": "gh_could_not_read_repository_with_a_very_long_unspaced_error_message_that_must_not_overflow_the_bar",
                "errors": 6,
                "by": "u-owner"
            }"#,
            (900.0, 700.0),
            "watch bar failed with long note at 900x700",
        );
        assert_eq!(
            failed_text,
            "PR #45 could not be watched: gh_could_not_read_repository_with_a_very_long_unspaced_error_message_that_must_not_overflow_the_bar."
        );
    }
}
