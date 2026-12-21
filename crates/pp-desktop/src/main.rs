// The Windows release build is a GUI program: no console window opens behind the app
// (PKG-WINDOWS). Debug builds and tests keep the console for their output.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app_state;
mod assistant_shortcut;
mod dictation;
mod ext_ui;
mod file_dialogs;
mod keys;
mod links;
mod notify;
mod prefs_writer;
mod proc_tree;
mod qr;
mod quit_signals;
mod speech;
mod text_flow;
mod theme_kit;
mod ui;
mod updater;
mod win_console;
mod worker;
#[cfg(test)]
mod b221b_tests;
#[cfg(test)]
mod connfix_tests;
#[cfg(test)]
mod connfix10_tests;
#[cfg(test)]
mod mono_probe;
#[cfg(test)]
mod paint_keep_tests;
#[cfg(test)]
mod platform_keys_tests;
#[cfg(test)]
mod remember_server_tests;
#[cfg(test)]
mod size_tests;
#[cfg(test)]
mod t74_tests;
#[cfg(test)]
mod t89_tests;
#[cfg(test)]
mod t43_wire_tests;
#[cfg(test)]
mod wrap_tests;
#[cfg(test)]
mod t90_tests;
#[cfg(test)]
mod t95_tests;
#[cfg(test)]
mod t110_tests;
#[cfg(test)]
mod t130_tests;
#[cfg(test)]
mod test_fonts;

use std::sync::{Arc, mpsc};
use std::time::Duration;

use pp_state::{ActivityItem, TranscriptPart, TranscriptSegment};
use rune::{App, AppHandle, AppSpec, Tx, Waker};
use tokio::sync::mpsc as tokio_mpsc;

use crate::app_state::{DesktopState, HoldSource};
use crate::keys::{on_key, on_key_capture, on_key_up_capture};
use crate::notify::Notifier as _;
use crate::worker::{BackendCommand, BackendEvent, LaunchConfig, QUIT_SERVER_WAIT};

/// Which `poll` sources said that they changed something in one frame (X-246). A debug build logs
/// them with `RUST_LOG=pp_desktop::poll=debug`, to find a source that says so with no change.
#[derive(Default)]
struct PollTrace {
    #[cfg(debug_assertions)]
    hits: Vec<&'static str>,
}

impl PollTrace {
    fn note(&mut self, _source: &'static str, hit: bool) -> bool {
        #[cfg(debug_assertions)]
        {
            if hit {
                self.hits.push(_source);
            }
        }
        hit
    }

    fn log(&self, _now: f64) {
        #[cfg(debug_assertions)]
        {
            if !self.hits.is_empty() {
                tracing::debug!(
                    target: "pp_desktop::poll",
                    now = _now,
                    sources = ?self.hits,
                    "poll changed"
                );
            }
        }
    }
}

fn poll(s: &mut DesktopState, now: f64, tx: &mut Tx) -> bool {
    s.now_secs = now;
    let mut trace = PollTrace::default();
    let fold_check_before = (s.app.tool_calls == pp_state::ToolCallsPref::FoldWhenFinished
        && !crate::ui::transcript::motion::is_reduced(s))
    .then(|| {
        s.app.active_room().map(|room| {
            (
                room.header.id,
                crate::ui::transcript::motion::TranscriptMotionState::active_running_tool_count(
                    room,
                ),
            )
        })
    })
    .flatten();
    #[cfg(feature = "perf")]
    let drain_start = std::time::Instant::now();
    let drained = s.poll_events(tx);
    #[cfg(feature = "perf")]
    if s.event_drain.has_pending() || drain_start.elapsed().as_millis() >= 1 {
        tracing::debug!(target: "pp_desktop::perf",
            drain_us = drain_start.elapsed().as_micros() as u64,
            events = s.event_drain.processed,
            coalesced = s.event_drain.coalesced,
            backlog = s.event_drain.has_pending(),
            views = s.window_ui.builds.root.get(),
            chrome_builds = s.window_ui.builds.chrome.get(),
            transcript_builds = s.transcript_inputs.columns.get(),
            row_builds = s.transcript_inputs.rows.get(),
            "worker drain exceeded one millisecond or yielded"
        );
    }
    let mut changed = trace.note("drain_events", drained);
    if drained
        && let Some((prev_cid, prev_running)) = fold_check_before
        && prev_running > 0
        && s.app.active_room().is_some_and(|room| {
            room.header.id == prev_cid
                && crate::ui::transcript::motion::TranscriptMotionState::active_running_tool_count(
                    room,
                ) < prev_running
        })
    {
        // Let Rune's `fold_glide` smoothly collapse the just-finished tool card / activity group
        // even though the completion arrived on an unprompted server commit.
        tx.animated();
    }
    let expired = s.tick_notices(now, tx);
    if expired && !drained && s.active_resize.is_none() && !crate::ui::motion::is_reduced(s) {
        tx.animated();
    }
    changed |= trace.note("tick_notices", expired);
    changed |= trace.note("tick_revert_pending", s.tick_revert_pending(now, tx));
    changed |= trace.note("tick_queue_interrupt", s.tick_queue_interrupt(now, tx));
    changed |= trace.note(
        "tick_running_schedule_confirm",
        s.tick_running_schedule_confirm(now, tx),
    );
    changed |= trace.note("tick_updates_poll", s.tick_updates_poll(now, tx));
    changed |= trace.note("tick_background_poll", s.tick_background_poll(now, tx));
    crate::ui::transcript::observe_turn_exit(s);
    changed |= trace.note("tick_live_line", s.tick_live_line(now, tx));
    changed |= trace.note("tick_assistant_timers", s.tick_assistant_timers());
    changed |= trace.note("tick_usage_cooldown", s.tick_usage_cooldown(now, tx));
    changed |= trace.note("tick_cleanup_clock", s.tick_cleanup_clock(now, tx));
    changed |= trace.note(
        "follow_theme_fonts",
        crate::theme_kit::follow_theme_fonts(s, tx),
    );
    if s.pip_float.focus_wanted {
        s.pip_float.focus_wanted = false;
        if s.pip_float.open
            && s.app.active_modal.is_none()
            && s.overlay.is_none()
            && !s.app.launcher_open
        {
            tx.focus("pip-input-slot", false);
        }
    }
    if s.pip_float.return_focus_wanted {
        s.pip_float.return_focus_wanted = false;
        if !s.pip_float.open
            && s.app.active_session.is_some()
            && s.app.active_modal.is_none()
            && s.overlay.is_none()
            && !s.app.launcher_open
        {
            tx.focus("composer-card-inner", false);
        }
    }
    changed |= trace.note("flush_pending_clipboard", s.flush_pending_clipboard(tx));
    s.tick_notify();
    s.tick_peeks(now, tx);

    if crate::ui::transcript::primary_session_switched(s, tx) {
        changed |= trace.note("primary_session_switched", true);
    }
    trace.note("scroll_to_entry", s.scroll_to_entry_id.is_some());
    trace.log(now);

    if let Some(eid) = s.scroll_to_entry_id.take() {
        let mut target_key = format!("primary-entry-{eid}");
        if let Some(room) = s.app.active_room() {
            // The renderer's own list: runs of words and activity groups in block order (T-11).
            let parts = crate::ui::transcript::loaded_parts(room);
            let total_parts = parts.len();
            let in_group = |item: &ActivityItem<'_>| match item {
                ActivityItem::Thinking { entry_id, .. } => *entry_id == eid,
                ActivityItem::Tool {
                    entry_id, result, ..
                } => *entry_id == eid || result.is_some_and(|r| r.id() == eid),
                ActivityItem::OrphanToolResult { entry } => entry.id() == eid,
            };
            let found = parts
                .iter()
                .position(|part| match part {
                    TranscriptPart::Reply { entry, .. }
                    | TranscriptPart::Segment(TranscriptSegment::Entry(entry)) => entry.id() == eid,
                    TranscriptPart::Segment(TranscriptSegment::ActivityGroup { .. }) => false,
                })
                .map(|idx| (idx, None))
                .or_else(|| {
                    parts.iter().enumerate().find_map(|(idx, part)| match part {
                        TranscriptPart::Segment(TranscriptSegment::ActivityGroup {
                            id, items, ..
                        }) if items.iter().any(in_group) => Some((idx, Some(id.clone()))),
                        _ => None,
                    })
                });
            if let Some((part_idx, group_id)) = found {
                let from_end = total_parts - part_idx;
                if from_end > s.transcript_limit {
                    s.transcript_limit = from_end.saturating_add(10);
                }
                if let Some(group_id) = group_id {
                    target_key = format!("primary-seg-grp-{group_id}");
                }
            } else if let Some(order_idx) = room.order.iter().position(|&id| id == eid) {
                let from_end = room.order.len() - order_idx;
                if from_end > s.transcript_limit {
                    s.transcript_limit = from_end.saturating_add(10);
                }
            }
        }
        tx.release_stick_bottom("primary-scroll");
        tx.scroll_center(target_key);
        changed = true;
    }

    changed
}

/// The window gained or lost focus: OS notifications post only while it has none, and the
/// server hears it as this tab's visibility (P-046, P-047).
fn on_focus(s: &mut DesktopState, focused: bool, _tx: &mut Tx) {
    s.set_window_focused(focused);
    if !focused {
        s.handle_assistant_blur();
        if s.alt_held {
            s.alt_held = false;
            s.app.sessions_rev = s.app.sessions_rev.wrapping_add(1);
        }
    }
}

/// Holding plain Alt reveals 1–9 session shortcut badges in the sidebar and top-bar tabs (P-034),
/// and releasing a required modifier finishes an active Assistant keyboard hold-to-talk.
fn on_modifiers(s: &mut DesktopState, mods: rune::Mods, tx: &mut Tx) {
    let alt_graph = tx.key_modifier_state().alt_graph();
    if s.assistant.hold_source == Some(HoldSource::Key) {
        let platform = tx.key_platform();
        let sc = s.resolved_assistant_shortcut(platform);
        if !crate::assistant_shortcut::modifiers_held(mods, alt_graph, &sc, platform) {
            s.release_assistant_hold(Some(HoldSource::Key));
        }
    }
    let next = mods.alt && !mods.ctrl && !mods.cmd && !alt_graph;
    if s.alt_held != next {
        s.alt_held = next;
        s.app.sessions_rev = s.app.sessions_rev.wrapping_add(1);
    }
}

/// The system's notifier (P-047). A click on a notification brings this window forward and
/// opens what it is about; an approval's Allow or Deny answers where it is (X-31).
fn system_notifier(handle: AppHandle<DesktopState>) -> Arc<dyn notify::Notifier> {
    let notifier = notify::RuneNotifier::install();
    notifier.set_click_handler(Arc::new(move |click: notify::NotifyClick| {
        let opens = click.action.is_none();
        if opens {
            // Wayland lets a window take focus only with the click's XDG activation token.
            match click.activation_token.as_deref() {
                Some(token) => handle.activate(token),
                None => handle.open(),
            }
        }
        handle.update(move |s: &mut DesktopState, _tx: &mut Tx| {
            if opens {
                // macOS and Windows: the app comes forward (main thread only).
                rune_notify::bring_to_front();
            }
            s.on_notify_click(click);
        });
    }));
    Arc::new(notifier)
}

fn scene_home(s: &mut DesktopState) {
    s.apply_scene("home");
}
fn scene_chat(s: &mut DesktopState) {
    s.apply_scene("chat");
}
fn scene_diff(s: &mut DesktopState) {
    s.apply_scene("diff");
}
fn scene_people(s: &mut DesktopState) {
    s.apply_scene("people");
}
fn scene_launcher(s: &mut DesktopState) {
    s.apply_scene("launcher");
}
fn scene_lantern(s: &mut DesktopState) {
    s.apply_scene("lantern");
}
fn scene_light(s: &mut DesktopState) {
    s.apply_scene("light");
}
fn scene_tools(s: &mut DesktopState) {
    s.apply_scene("tools");
}
fn scene_connect(s: &mut DesktopState) {
    s.apply_scene("connect");
}
fn scene_appearance(s: &mut DesktopState) {
    s.apply_scene("appearance");
}
fn scene_stress(s: &mut DesktopState) {
    s.apply_scene("stress");
}
fn scene_boards(s: &mut DesktopState) {
    s.apply_scene("boards");
}
fn scene_ask(s: &mut DesktopState) {
    s.apply_scene("ask");
}

/// Bundled theme fonts (X-217): Geist, JetBrains Mono (upright + italic), Fira Code, and
/// Iosevka (6 weights/styles), matching the web app's `web/fonts/`. Decoded via `rune/woff2`.
const THEME_FONTS: &[&[u8]] = &[
    include_bytes!("../../../assets/fonts/Geist.woff2"),
    include_bytes!("../../../assets/fonts/JetBrainsMono.woff2"),
    include_bytes!("../../../assets/fonts/JetBrainsMono-Italic.woff2"),
    include_bytes!("../../../assets/fonts/FiraCode-VF.woff2"),
    include_bytes!("../../../assets/fonts/Iosevka-Regular.woff2"),
    include_bytes!("../../../assets/fonts/Iosevka-Italic.woff2"),
    include_bytes!("../../../assets/fonts/Iosevka-SemiBold.woff2"),
    include_bytes!("../../../assets/fonts/Iosevka-SemiBoldItalic.woff2"),
    include_bytes!("../../../assets/fonts/Iosevka-Bold.woff2"),
    include_bytes!("../../../assets/fonts/Iosevka-BoldItalic.woff2"),
];

/// All bundled fonts registered at startup (`AppSpec::fonts`): Inter and IBM Plex Mono from
/// `rune_theme_opencode::FONTS` plus the 4 Pi Pocket theme families in `assets/fonts/`.
pub(crate) fn app_fonts() -> &'static [&'static [u8]] {
    static FONTS: std::sync::OnceLock<&'static [&'static [u8]]> = std::sync::OnceLock::new();
    FONTS.get_or_init(|| {
        let mut all = Vec::with_capacity(rune_theme_opencode::FONTS.len() + THEME_FONTS.len());
        all.extend_from_slice(rune_theme_opencode::FONTS);
        all.extend_from_slice(THEME_FONTS);
        Box::leak(all.into_boxed_slice())
    })
}

pub fn build_app(cfg: LaunchConfig) -> App<DesktopState> {
    let (ev_tx, ev_rx) = mpsc::channel::<BackendEvent>();
    let (cmd_tx, cmd_rx) = tokio_mpsc::unbounded_channel::<BackendCommand>();

    let spec = AppSpec {
        min_size: Some((860.0, 560.0)),
        fonts: app_fonts(),
        families: rune_theme_opencode::FAMILIES,
        poll: Some(poll),
        on_key: Some(on_key),
        scenes: &[
            ("home", scene_home),
            ("chat", scene_chat),
            ("diff", scene_diff),
            ("people", scene_people),
            ("launcher", scene_launcher),
            ("lantern", scene_lantern),
            ("light", scene_light),
            ("tools", scene_tools),
            ("connect", scene_connect),
            ("appearance", scene_appearance),
            ("stress", scene_stress),
            ("boards", scene_boards),
            ("ask", scene_ask),
        ],
        ..AppSpec::without_init("Pi Pocket", (1440.0, 900.0), ui::render_root)
    };

    let app = App::new(spec);
    #[cfg(target_os = "macos")]
    let app = app.titlebar(rune::Titlebar::new(ui::MAC_TITLEBAR_HEIGHT));
    let handle: AppHandle<DesktopState> = app.handle();
    let wake_handle = handle.clone();
    let notify_handle = handle.clone();
    let demo_scene = cfg.demo_scene.clone();
    let tab_id = uuid::Uuid::new_v4().to_string();
    let tab_id_for_state = tab_id.clone();

    let mut cmd_rx_opt = Some(cmd_rx);

    app.on_key_capture(on_key_capture)
        .on_key_up_capture(on_key_up_capture)
        .on_focus(on_focus)
        .on_modifiers(on_modifiers)
        .on_quit_cleanup(
            QUIT_SERVER_WAIT + Duration::from_secs(1),
            |st, cleanup, _| {
                st.close_assistant();
                st.stop_dictation(true);
                // X-116: the newest snapshot goes to the one writer, which writes it once.
                st.save_prefs();
                // CONN-FIX-7b: the servers that this app started stop with it (bounded).
                let servers = st.stop_servers_for_quit();
                let deadline = std::time::Instant::now() + QUIT_SERVER_WAIT;
                std::thread::spawn(move || {
                    prefs_writer::flush(Duration::from_secs(2));
                    if let Some(done) = servers {
                        done.wait(deadline.saturating_duration_since(std::time::Instant::now()));
                    }
                    cleanup.finish();
                });
            },
        )
        .init(move || {
            let is_demo = demo_scene.is_some();
            let mut st = DesktopState::new_with_demo(Some(cmd_tx.clone()), Some(ev_rx), is_demo);
            let waker: Waker = Arc::new(move || wake_handle.wake());
            st.init_image_cache(waker);
            st.app.tab_id = tab_id_for_state.clone();
            // Tests and demo runs keep the recording notifier: they never post.
            if !is_demo && !cfg!(test) {
                st.notify = notify::NotifyCenter::new(system_notifier(notify_handle.clone()));
            }
            if let Some(ref sc) = demo_scene {
                st.apply_scene(sc);
            } else if st.theme_id == "desktop" {
                st.send_command(BackendCommand::SetDesktopThemePolling { enabled: true });
            }
            st
        })
        .on_ready(move |_win| {
            if cfg.demo_scene.is_some() {
                return;
            }
            if let Some(rx) = cmd_rx_opt.take() {
                worker::spawn_backend_worker(
                    cfg.clone(),
                    tab_id.clone(),
                    handle.clone(),
                    ev_tx.clone(),
                    rx,
                );
                // CONN-FIX-8: SIGTERM and SIGINT quit as the Quit command, with its cleanup.
                #[cfg(unix)]
                {
                    let quit = handle.clone();
                    if let Err(err) = quit_signals::quit_on_stop_signals(
                        move || quit.quit(),
                        |code| std::process::exit(code),
                    ) {
                        tracing::warn!("Could not watch for stop signals: {err}");
                    }
                }
            }
        })
}

/// What the app is: the name and the package version, which is the release tag without its `v`
/// (`pi-pocket-desktop 0.1.0-alpha.1` for the tag `v0.1.0-alpha.1`).
fn version_line() -> String {
    format!("pi-pocket-desktop {}", env!("CARGO_PKG_VERSION"))
}

fn main() {
    win_console::attach_parent_console();
    if std::env::args().skip(1).any(|arg| arg == "--version" || arg == "-V") {
        println!("{}", version_line());

        return;
    }

    let _ = tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .try_init();

    tracing::info!("{}", version_line());
    // Wayland `app_id` and X11 `WM_CLASS`: docks match the window to `pi-pocket-desktop.desktop`.
    // Rune ignores it on macOS and Windows.
    rune::set_app_id(notify::APP_ID);
    // Windows: the window and the taskbar show icon 1 of the .exe (build.rs links it), not
    // Windows' generic window icon (WIN-ICON).
    #[cfg(windows)]
    rune::set_app_icon_resource(1);
    let cfg = LaunchConfig::from_env_and_args();
    file_dialogs::start_probe();
    build_app(cfg).run();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_state::Overlay;
    use pp_state::build_transcript_segments;
    use pp_state::InspectorTab;
    use rune::Env;
    use rune::{Key, KeyEvent};

    #[test]
    fn rel1_version_line_names_the_app_and_the_workspace_version() {
        let line = version_line();
        assert_eq!(line, format!("pi-pocket-desktop {}", env!("CARGO_PKG_VERSION")));
        // A release tag is `v` + this version; a pre-release tag has a hyphen (`v0.1.0-alpha.1`).
        let version = line.strip_prefix("pi-pocket-desktop ").unwrap();
        let core = version.split('-').next().unwrap();
        assert_eq!(core.split('.').count(), 3, "version must be SemVer: {version}");
        assert!(core.split('.').all(|n| n.parse::<u64>().is_ok()), "version must be SemVer: {version}");
    }

    fn test_cfg() -> LaunchConfig {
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

    /// The window's app id (`rune::set_app_id` in `main`) must name the desktop entry, icon and
    /// `StartupWMClass` that every Linux package installs, or docks show a second, generic app.
    #[test]
    fn own3_window_app_id_matches_the_linux_desktop_entries() {
        assert_eq!(notify::APP_ID, "pi-pocket-desktop");
        assert!(include_str!("main.rs").contains("rune::set_app_id(notify::APP_ID);"));
        let install = include_str!("../../../scripts/install.sh");
        for line in [
            "DESKTOP_FILE=\"$APP_DIR/pi-pocket-desktop.desktop\"",
            "Icon=pi-pocket-desktop",
            "StartupWMClass=pi-pocket-desktop",
        ] {
            assert!(install.contains(line), "install.sh lacks {line}");
        }
        for script in [
            include_str!("../../../scripts/package-appimage.sh"),
            include_str!("../../../scripts/package-deb.sh"),
        ] {
            assert!(script.contains("APP_ID=\"pi-pocket-desktop\""));
            assert!(script.contains("Icon=$APP_ID") && script.contains("StartupWMClass=$APP_ID"));
        }
    }

    #[test]
    fn all_scenes_render_without_duplicate_keys() {
        for scene in [
            "home",
            "chat",
            "diff",
            "people",
            "launcher",
            "lantern",
            "light",
            "tools",
            "connect",
            "appearance",
            "boards",
            "ask",
        ] {
            let mut cfg = test_cfg();
            cfg.demo_scene = Some(scene.into());
            let mut rt = build_app(cfg).headless_runtime((1440.0, 900.0), Env::new(true, 1.0));
            rt.frame(0.0);
            let dupes = rt.duplicate_keys();
            assert!(
                dupes.is_empty(),
                "scene `{scene}` produced duplicate keys: {dupes:?}"
            );
        }
    }

    #[test]
    fn keyboard_shortcuts_drive_overlays_escape_and_home_digits() {
        let mut cfg = test_cfg();
        cfg.demo_scene = Some("chat".into());
        let mut rt = build_app(cfg).headless_runtime((1440.0, 900.0), Env::new(true, 1.0));
        rt.frame(0.0);

        // Real Linux/Wayland Ctrl+K sends Key::Command('k') — verify toggle open & close!
        rt.key(KeyEvent {
            key: Key::Command('k'),
            mods: rune::Mods::CTRL,
        });
        rt.frame(0.008);
        assert!(rt.state.app.launcher_open, "Ctrl+K must open launcher");
        rt.key(KeyEvent {
            key: Key::Command('k'),
            mods: rune::Mods::CTRL,
        });
        rt.frame(0.012);
        assert!(!rt.state.app.launcher_open, "Ctrl+K again must close launcher");

        // Mod+F opens Overlay::Find in active session (both Key::Command and Key::Text)
        rt.key(KeyEvent {
            key: Key::Command('f'),
            mods: rune::Mods::CTRL,
        });
        rt.frame(0.016);
        assert_eq!(rt.state.overlay, Some(Overlay::Find));

        // Escape closes Overlay::Find
        rt.key(KeyEvent {
            key: Key::Escape,
            mods: rune::Mods::NONE,
        });
        rt.frame(0.032);
        assert_eq!(rt.state.overlay, None);

        // Mod+R opens Overlay::HistorySearch
        rt.key(KeyEvent {
            key: Key::Text("r".into()),
            mods: rune::Mods::CMD,
        });
        rt.frame(0.048);
        assert_eq!(rt.state.overlay, Some(Overlay::HistorySearch));

        // Escape closes Overlay::HistorySearch, then Alt+B toggles Browser inspector
        rt.key(KeyEvent {
            key: Key::Escape,
            mods: rune::Mods::NONE,
        });
        rt.frame(0.064);
        // Alt+letter outside a text field: on macOS, Option types inside one (web `altTypes`).
        rt.update(|_, tx| tx.blur());
        rt.frame(0.072);
        rt.key(KeyEvent {
            key: Key::Text("b".into()),
            mods: rune::Mods::ALT,
        });
        rt.frame(0.080);
        assert_eq!(rt.state.app.inspector, InspectorTab::Browser);

        // Alt+A toggles PiP (opens floating PiP by default)
        rt.key(KeyEvent {
            key: Key::Text("a".into()),
            mods: rune::Mods::ALT,
        });
        rt.frame(0.096);
        assert!(rt.state.is_pip_shown() && rt.state.pip_float.open);

        // Home screen `1` jumps to first recent session
        let mut home_cfg = test_cfg();
        home_cfg.demo_scene = Some("home".into());
        let mut home_rt = build_app(home_cfg).headless_runtime((1440.0, 900.0), Env::new(true, 1.0));
        home_rt.frame(0.0);
        assert!(home_rt.state.app.active_session.is_none());
        let expected_first = home_rt
            .state
            .app
            .ordered_sessions_for_shortcuts()
            .first()
            .map(|s| s.id);
        home_rt.key(KeyEvent {
            key: Key::Text("1".into()),
            mods: rune::Mods::NONE,
        });
        home_rt.frame(0.016);
        assert_eq!(home_rt.state.app.active_session, expected_first);
    }

    #[test]
    fn ctrl_k_works_even_when_composer_is_focused() {
        let mut cfg = test_cfg();
        cfg.demo_scene = Some("chat".into());
        let mut rt = build_app(cfg).headless_runtime((1440.0, 900.0), Env::new(true, 1.0));
        rt.frame(0.0);

        // Focus the composer text area and type into it so text focus is unambiguously active.
        let placeholder = if rt.state.app.active_room().is_some_and(|r| r.is_busy()) {
            "Steer or queue a follow-up…"
        } else {
            "Ask Pi anything…"
        };
        rt.click_by_role_in("composer-card", "textbox", placeholder);
        rt.frame(0.008);
        rt.key(KeyEvent {
            key: Key::Text("hello".into()),
            mods: rune::Mods::NONE,
        });
        rt.frame(0.016);
        assert!(
            rt.state.composer_edit.text.contains("hello"),
            "composer textarea must be focused and receive typed input"
        );

        // Ctrl+K must still open the launcher even while the composer is focused!
        rt.key(KeyEvent {
            key: Key::Command('k'),
            mods: rune::Mods::CTRL,
        });
        rt.frame(0.024);
        assert!(
            rt.state.app.launcher_open,
            "Ctrl+K must open launcher even when composer is focused"
        );
        assert_eq!(rt.state.app.launcher_selected, 0);

        // Key::Down advances launcher selection to index 1
        rt.key(KeyEvent {
            key: Key::Down,
            mods: rune::Mods::NONE,
        });
        rt.frame(0.032);
        assert_eq!(
            rt.state.app.launcher_selected, 1,
            "Key::Down must advance launcher selection"
        );

        // Key::Escape closes launcher
        rt.key(KeyEvent {
            key: Key::Escape,
            mods: rune::Mods::NONE,
        });
        rt.frame(0.040);
        assert!(
            !rt.state.app.launcher_open,
            "Escape must close launcher"
        );
    }

    #[test]
    fn diff_review_keyboard_shortcuts_navigate_view_and_wrap() {
        let mut cfg = test_cfg();
        cfg.demo_scene = Some("diff".into());
        let mut rt = build_app(cfg).headless_runtime((1440.0, 900.0), Env::new(true, 1.0));
        rt.frame(0.0);

        let cid = rt.state.app.active_session.expect("diff scene has active session");
        let files: Vec<String> = rt
            .state
            .app
            .active_room()
            .and_then(|r| r.changes.as_ref())
            .map(|c| c.files.iter().map(|f| f.path.clone()).collect())
            .expect("diff scene has changed files");
        assert!(files.len() >= 2, "diff scene must have at least 2 changed files");

        let initial_path = rt
            .state
            .app
            .active_room()
            .and_then(|r| r.selected_diff_path.clone());
        let initial_idx = initial_path
            .as_deref()
            .and_then(|p| files.iter().position(|f| f == p))
            .unwrap_or(0);

        // `j` selects next changed file
        rt.key(KeyEvent {
            key: Key::Text("j".into()),
            mods: rune::Mods::NONE,
        });
        rt.frame(0.016);
        let next_idx = (initial_idx + 1).min(files.len() - 1);
        assert_eq!(
            rt.state
                .app
                .active_room()
                .and_then(|r| r.selected_diff_path.as_deref()),
            Some(files[next_idx].as_str()),
            "`j` must advance selected diff file"
        );

        // `v` toggles viewed_diffs for the selected changed file
        let viewed_key = format!("{cid}:{}", files[next_idx]);
        let was_viewed = rt.state.app.viewed_diffs.contains(&viewed_key);
        rt.key(KeyEvent {
            key: Key::Text("v".into()),
            mods: rune::Mods::NONE,
        });
        rt.frame(0.032);
        assert_eq!(
            rt.state.app.viewed_diffs.contains(&viewed_key),
            !was_viewed,
            "`v` must toggle viewed state for selected file"
        );

        // `w` toggles diff_wrap
        let was_wrap = rt.state.diff_wrap;
        rt.key(KeyEvent {
            key: Key::Text("w".into()),
            mods: rune::Mods::NONE,
        });
        rt.frame(0.048);
        assert_eq!(
            rt.state.diff_wrap, !was_wrap,
            "`w` must toggle diff_wrap"
        );

        // `k` navigates back to the previous changed file
        rt.key(KeyEvent {
            key: Key::Text("k".into()),
            mods: rune::Mods::NONE,
        });
        rt.frame(0.064);
        assert_eq!(
            rt.state
                .app
                .active_room()
                .and_then(|r| r.selected_diff_path.as_deref()),
            Some(files[initial_idx].as_str()),
            "`k` must select previous diff file"
        );
    }

    #[test]
    fn scroll_to_entry_expands_window_and_consumes_request() {
        let mut cfg = test_cfg();
        cfg.demo_scene = Some("chat".into());
        let mut rt = build_app(cfg).headless_runtime((1440.0, 900.0), Env::new(true, 1.0));
        rt.frame(0.0);

        let room = rt.state.app.active_room().expect("chat scene has active room");
        let segments = build_transcript_segments(room);
        let first_entry_id = segments
            .iter()
            .find_map(|seg| match seg {
                TranscriptSegment::Entry(entry) => Some(entry.id()),
                TranscriptSegment::ActivityGroup { .. } => None,
            })
            .expect("chat scene must have at least one committed entry");
        let total_segments = segments.len();
        assert!(
            total_segments > 1,
            "chat scene must have multiple segments to test window expansion"
        );

        // Shrink transcript_limit so the earliest entry is outside the currently mounted window.
        rt.state.transcript_limit = 1;
        rt.state.scroll_to_entry_id = Some(first_entry_id);

        // Run a frame so poll() consumes scroll_to_entry_id, expands transcript_limit, and scrolls.
        rt.frame(0.016);
        assert_eq!(
            rt.state.scroll_to_entry_id, None,
            "poll() must consume scroll_to_entry_id"
        );
        assert!(
            rt.state.transcript_limit >= total_segments,
            "transcript_limit ({}) must expand to cover target entry (total segments: {total_segments})",
            rt.state.transcript_limit
        );
        assert!(
            rt.duplicate_keys().is_empty(),
            "scrolling to entry must not produce duplicate keys: {:?}",
            rt.duplicate_keys()
        );
    }

    #[test]
    fn invite_modal_renders_qr_code_and_access_mode_controls_headlessly() {
        use pp_protocol::types::{InviteGrant, InviteResponse, ServerAccessInfo, ServerEvent};

        let mut cfg = test_cfg();
        cfg.demo_scene = Some("chat".into());
        let mut rt = build_app(cfg).headless_runtime((1440.0, 900.0), Env::new(true, 1.0));
        rt.frame(0.0);

        // Open Invite overlay and feed a local-only invite with a real 31x31 qrcode SVG.
        rt.state.open_overlay(Overlay::Invite);
        rt.state.apply_backend_event(BackendEvent::Server(
            ServerEvent::InviteCreated(InviteResponse {
                code: "ABCD1234".into(),
                minutes: 15,
                grant: InviteGrant {
                    role: "owner".into(),
                    sessions: None,
                },
                url: "http://127.0.0.1:8787/join/ABCD1234".into(),
                svg: Some(crate::qr::tests::REAL_QRCODE_31X31_SVG.to_string()),
                alternatives: Vec::new(),
                local: true,
                access: Some(ServerAccessInfo {
                    mode: "local".into(),
                    url: None,
                }),
            }),
        ));
        rt.frame(0.016);
        assert!(
            rt.state
                .invite_qr_pixels
                .as_ref()
                .is_some_and(|(code, _)| code == "ABCD1234"),
            "InviteCreated must rasterize and cache QR pixels keyed by invite code"
        );
        assert_eq!(rt.state.effective_access_mode(), "local");
        assert!(
            rt.duplicate_keys().is_empty(),
            "invite modal (local + QR) must have no duplicate keys: {:?}",
            rt.duplicate_keys()
        );

        // Switch to Cloudflare mode and receive a remote invite with LAN alternative.
        rt.state.request_access_mode_switch("cloudflare", true);
        assert!(rt.state.access_switching);
        assert!(rt.state.regenerate_invite_on_hello);
        rt.frame(0.032);
        assert!(rt.duplicate_keys().is_empty());

        rt.state
            .apply_backend_event(BackendEvent::AccessModeSwitched {
                mode: "cloudflare".into(),
                url: Some("https://demo.trycloudflare.com".into()),
                message: "Server access switched to Cloudflare".into(),
            });
        assert!(!rt.state.access_switching);
        assert_eq!(rt.state.access_mode, "cloudflare");

        rt.state.apply_backend_event(BackendEvent::Server(
            ServerEvent::InviteCreated(InviteResponse {
                code: "WXYZ5678".into(),
                minutes: 15,
                grant: InviteGrant {
                    role: "owner".into(),
                    sessions: None,
                },
                url: "https://demo.trycloudflare.com/join/WXYZ5678".into(),
                svg: Some(crate::qr::tests::REAL_QRCODE_31X31_SVG.to_string()),
                alternatives: vec!["http://192.168.1.5:8787/join/WXYZ5678".into()],
                local: false,
                access: Some(ServerAccessInfo {
                    mode: "cloudflare".into(),
                    url: Some("https://demo.trycloudflare.com".into()),
                }),
            }),
        ));
        rt.frame(0.048);
        assert_eq!(rt.state.effective_access_mode(), "cloudflare");
        assert_eq!(
            rt.state.effective_access_url(),
            Some("https://demo.trycloudflare.com")
        );
        assert!(
            rt.state
                .invite_qr_pixels
                .as_ref()
                .is_some_and(|(code, _)| code == "WXYZ5678")
        );
        assert!(
            rt.duplicate_keys().is_empty(),
            "invite modal (cloudflare + QR + alternatives) must have no duplicate keys: {:?}",
            rt.duplicate_keys()
        );

        // Also verify Connect modal with access mode panel and external-server error banner.
        rt.state.overlay = None;
        rt.state.app.active_modal = Some(pp_state::ActiveModal::Connect);
        rt.state
            .apply_backend_event(BackendEvent::AccessModeError {
                mode: "tailscale".into(),
                message: "Server was started externally.".into(),
                external_command: Some("pi-pocket --access tailscale".into()),
            });
        rt.frame(0.064);
        assert!(
            rt.duplicate_keys().is_empty(),
            "connect modal with access mode panel must have no duplicate keys: {:?}",
            rt.duplicate_keys()
        );
    }

    #[test]
    fn floating_notice_overlay_preserves_transcript_rect_wraps_and_auto_expires() {
        let mut cfg = test_cfg();
        cfg.demo_scene = Some("chat".into());
        let mut rt = build_app(cfg).headless_runtime((1440.0, 900.0), Env::new(true, 1.0));
        rt.frame(0.0);

        let transcript_rect_before = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("single-transcript-col"))
            .expect("single-transcript-col must exist")
            .rect;

        // Push a long error notice (9.0s TTL) and verify layout does NOT shift and text wraps within 520pt.
        let long_err = "Failed to save session configuration because the remote endpoint rejected the request payload with a very long diagnostic explanation that must wrap cleanly inside the floating toast card.";
        let mut err_id = 0u64;
        rt.update(|s, _tx| {
            s.app.push_notice("error", long_err);
            err_id = s.app.notices[0].id;
        });
        rt.frame(0.016);

        let els = rt.elements();
        let transcript_rect_after = els
            .iter()
            .find(|e| e.key.as_deref() == Some("single-transcript-col"))
            .expect("single-transcript-col must still exist")
            .rect;
        assert_eq!(
            transcript_rect_before, transcript_rect_after,
            "floating notice overlay must not shift or shrink the transcript viewport"
        );

        let toast_key = format!("notice-{err_id}");
        let toast_rect = els
            .iter()
            .find(|e| e.key.as_deref() == Some(toast_key.as_str()))
            .expect("floating toast card must render")
            .rect;
        let main_rect = els
            .iter()
            .find(|e| e.key.as_deref() == Some("main-pane"))
            .expect("main-pane must exist")
            .rect;
        assert!(
            toast_rect[2] <= 420.5,
            "floating toast width ({}) must be capped at 420 pt",
            toast_rect[2]
        );
        let main_center_x = main_rect[0] + main_rect[2] * 0.5;
        let toast_center_x = toast_rect[0] + toast_rect[2] * 0.5;
        assert!(
            (toast_center_x - main_center_x).abs() <= 2.0,
            "floating toast must be centered inside main-pane (center_x={toast_center_x}, main_center_x={main_center_x})"
        );

        let text_key = format!("notice-text-{err_id}");
        let text_rect = els
            .iter()
            .find(|e| e.key.as_deref() == Some(text_key.as_str()))
            .expect("notice text must render")
            .rect;
        assert!(
            text_rect[0] + text_rect[2] <= toast_rect[0] + toast_rect[2] + 1.0,
            "wrapped notice text ({text_rect:?}) must fit inside toast ({toast_rect:?})"
        );
        assert!(
            text_rect[3] > 24.0,
            "long notice text must wrap across multiple lines (h={})",
            text_rect[3]
        );

        // Error notice must remain visible after 5.0s and expire after 9.1s total.
        rt.frame_after_gap(5.0);
        assert_eq!(rt.state.app.notices.len(), 1);
        rt.frame_after_gap(4.1);
        assert!(
            rt.state.app.notices.is_empty(),
            "error notice must auto-expire after 9s"
        );
        assert!(rt.elements().iter().any(|e| {
            e.key.as_deref() == Some("notices-overlay") && e.exiting
        }));
        rt.frame(0.13);
        assert!(
            !rt.elements()
                .iter()
                .any(|e| e.key.as_deref() == Some("notices-overlay")),
            "notices overlay must disappear after expiration"
        );

        // Info notice (4.5s TTL) pauses while hovered and resumes with >= 1.0s floor.
        let mut info_id = 0u64;
        rt.update(|s, _tx| {
            s.app.push_notice("info", "Copied reply");
            info_id = s.app.notices[0].id;
        });
        rt.frame(0.016);
        assert_eq!(rt.state.app.notices.len(), 1);

        // Advance 4.0s (0.5s left), hover, and hold for 16.0s.
        rt.frame_after_gap(4.0);
        rt.update(|s, tx| {
            s.set_notice_hovered(info_id, true, tx);
        });
        rt.frame_after_gap(16.0);
        assert_eq!(
            rt.state.app.notices.len(),
            1,
            "hovered notice must stay paused indefinitely"
        );

        // Unhover -> clamped to at least 1.0s remaining.
        rt.update(|s, tx| {
            s.set_notice_hovered(info_id, false, tx);
        });
        rt.frame_after_gap(0.5);
        assert_eq!(
            rt.state.app.notices.len(),
            1,
            "unhovered notice must remain visible for at least 1.0s"
        );
        rt.frame_after_gap(0.6);
        assert!(
            rt.state.app.notices.is_empty(),
            "unhovered notice must expire after its resumed remaining time"
        );

        // Close button dismisses a notice immediately.
        let mut dismiss_id = 0u64;
        rt.update(|s, _tx| {
            s.app.push_notice("warning", "Click close to dismiss");
            dismiss_id = s.app.notices[0].id;
        });
        rt.frame(0.016);
        let dismiss_key = format!("notice-dismiss-{dismiss_id}");
        assert!(
            rt.elements()
                .iter()
                .any(|e| e.key.as_deref() == Some(dismiss_key.as_str())),
            "close button must render"
        );
        rt.click(&dismiss_key);
        rt.frame(0.016);
        assert!(
            rt.state.app.notices.is_empty(),
            "clicking close button must dismiss notice immediately"
        );
    }

    #[test]
    fn subagent_topbar_shows_subagent_of_and_no_lead_row_while_linked_keeps_lead() {
        use pp_protocol::types::{LinkRef, ParentRef, SessionListItem};
        use pp_state::RoomState;

        let mut cfg = test_cfg();
        cfg.demo_scene = Some("chat".into());
        let mut rt = build_app(cfg).headless_runtime((1440.0, 900.0), Env::new(true, 1.0));
        rt.frame(0.0);

        // Parent session 100 and linked child session 200 are in the session catalogue;
        // subagent 500 is NOT in the catalogue.
        rt.update(|s, _tx| {
            s.app.sessions.push(SessionListItem {
                id: 100,
                title: Some("Storefront (cart rework)".into()),
                ..Default::default()
            });
            s.app.sessions.push(SessionListItem {
                id: 200,
                title: Some("Linked branch session".into()),
                linked_from: Some(LinkRef { id: 100 }),
                ..Default::default()
            });
            s.app.sessions_rev = s.app.sessions_rev.wrapping_add(1);

            let mut sub_room = RoomState::default();
            sub_room.header.id = 500;
            sub_room.header.kind = "subagent".into();
            sub_room.header.title = "desktop-app-review".into();
            sub_room.header.parent = Some(ParentRef {
                id: 100,
                title: "Storefront (cart rework)".into(),
            });
            s.app.rooms.insert(500, sub_room);
            s.app.active_session = Some(500);
        });
        rt.frame(0.016);

        let els = rt.elements();
        assert!(
            els.iter()
                .any(|e| e.key.as_deref() == Some("topbar-subagent-parent-100")),
            "subagent topbar must render parent link"
        );
        assert!(
            els.iter().any(|e| {
                e.text
                    .as_deref()
                    .is_some_and(|t| t == "subagent of Storefront (cart rework)")
            }),
            "subagent topbar must display `subagent of <parent>`"
        );
        let topbar_idx = els
            .iter()
            .position(|e| e.key.as_deref() == Some("topbar-row-500"))
            .expect("subagent topbar row must render");
        let in_topbar = |mut parent: Option<usize>| {
            while let Some(idx) = parent {
                if idx == topbar_idx {
                    return true;
                }
                parent = els[idx].parent;
            }
            false
        };
        assert!(
            !els.iter().any(|e| {
                in_topbar(e.parent)
                    && e.text.as_deref().is_some_and(|t| t.starts_with("Back to "))
            }),
            "subagent topbar must not display `Back to ...` pill text"
        );
        assert!(
            !els.iter()
                .any(|e| e.key.as_deref() == Some("linked-lead-btn-100")),
            "subagent session must not render the Lead button"
        );
        assert!(
            !els.iter().any(|e| e.text.as_deref() == Some("Lead")),
            "subagent session must not render a Lead row"
        );

        // Linked/forked session 200 MUST still show its Lead row.
        rt.update(|s, _tx| {
            let mut linked_room = RoomState::default();
            linked_room.header.id = 200;
            linked_room.header.kind = "session".into();
            linked_room.header.title = "Linked branch session".into();
            s.app.rooms.insert(200, linked_room);
            s.app.active_session = Some(200);
        });
        rt.frame(0.016);

        let linked_els = rt.elements();
        assert!(
            linked_els
                .iter()
                .any(|e| e.key.as_deref() == Some("linked-lead-btn-100")),
            "linked session must still render the Lead button"
        );
        assert!(
            linked_els.iter().any(|e| e.text.as_deref() == Some("Lead")),
            "linked session must still render the Lead label"
        );
    }

    #[test]
    fn subagent_user_messages_render_main_agent_author_label() {
        use pp_protocol::types::{ClientEntry, ParentRef};
        use pp_state::{RoomState, ThemeLook};

        let mut cfg = test_cfg();
        cfg.demo_scene = Some("chat".into());
        let mut rt = build_app(cfg).headless_runtime((1440.0, 900.0), Env::new(true, 1.0));
        rt.frame(0.0);

        rt.update(|s, _tx| {
            // Clear local user name to also verify author label shows even when user.name is empty.
            s.app.user.name.clear();
            s.app.user.id.clear();

            let mut sub_room = RoomState::default();
            sub_room.header.id = 501;
            sub_room.header.kind = "subagent".into();
            sub_room.header.title = "worker-brief".into();
            sub_room.header.parent = Some(ParentRef {
                id: 100,
                title: "Parent".into(),
            });
            sub_room.entries.insert(
                1,
                ClientEntry::User {
                    id: 1,
                    text: "Please review the repository and report findings.".into(),
                    images: 0,
                    from: None,
                    files: None,
                    at: Some(1_765_970_000_000),
                    presentation: None,
                },
            );
            sub_room.order.push(1);
            s.app.rooms.insert(501, sub_room);
            s.app.active_session = Some(501);
        });

        for look in [ThemeLook::Pocket, ThemeLook::Lantern] {
            rt.update(|s, _tx| {
                s.app.look = look;
            });
            rt.frame(0.016);
            let els = rt.elements();
            assert!(
                els.iter()
                    .any(|e| e.text.as_deref() == Some("Main agent")),
                "subagent user message with no `from` must render `Main agent` label in {look:?} look"
            );
        }

        // Ordinary session user message with no `from` must NOT show `Main agent`.
        rt.update(|s, _tx| {
            let mut normal_room = RoomState::default();
            normal_room.header.id = 502;
            normal_room.header.kind = "session".into();
            normal_room.header.title = "Ordinary".into();
            normal_room.entries.insert(
                1,
                ClientEntry::User {
                    id: 1,
                    text: "Hello Pi".into(),
                    images: 0,
                    from: None,
                    files: None,
                    at: Some(1_765_970_000_000),
                    presentation: None,
                },
            );
            normal_room.order.push(1);
            s.app.rooms.insert(502, normal_room);
            s.app.active_session = Some(502);
            s.app.look = ThemeLook::Pocket;
        });
        rt.frame(0.016);
        assert!(
            !rt.elements()
                .iter()
                .any(|e| e.text.as_deref() == Some("Main agent")),
            "ordinary session user message must not show `Main agent`"
        );
    }

    #[test]
    fn browser_off_error_renders_inline_in_browser_inspector_with_no_notice() {
        let mut cfg = test_cfg();
        cfg.demo_scene = Some("chat".into());
        let mut rt = build_app(cfg).headless_runtime((1440.0, 900.0), Env::new(true, 1.0));
        rt.frame(0.0);

        rt.update(|s, _tx| {
            let cid = s.app.active_session.expect("active session");
            s.app.inspector = InspectorTab::Browser;
            s.apply_backend_event(BackendEvent::BrowserLoadFailed {
                conv_id: cid,
                error: "The browser is off.".into(),
            });
        });
        rt.frame(0.016);

        assert!(
            rt.state.app.notices.is_empty(),
            "browser off failure must not create a global notice"
        );
        let els = rt.elements();
        assert!(
            els.iter()
                .any(|e| e.text.as_deref() == Some("The browser is off.")),
            "browser inspector must render the inline error message"
        );
    }

    #[test]
    fn no_split_view_element_at_1280_and_900() {
        let is_diff_mode_control = |e: &rune::ElementInfo| {
            let key_is_diff = e.key.as_deref().is_some_and(|k| {
                let low = k.to_ascii_lowercase();
                low.starts_with("changes-mode")
                    || low.starts_with("changes-layout")
                    || low.starts_with("diff-layout")
                    || low.starts_with("diff-mode")
            });
            let name_is_diff = e.accessible_name.as_deref().is_some_and(|n| {
                let low = n.to_ascii_lowercase();
                low == "split" || low.contains("diff")
            });
            key_is_diff || name_is_diff
        };

        for (w, h) in [(1280.0, 800.0), (900.0, 700.0)] {
            for (scene, allow_diff_mode) in [("chat", false), ("tools", false), ("diff", true)] {
                let mut cfg = test_cfg();
                cfg.demo_scene = Some(scene.into());
                let mut rt = build_app(cfg).headless_runtime((w, h), Env::new(true, 1.0));
                for step in 0..4 {
                    rt.frame(step as f64 * 0.5);
                }

                // Also inspect the top bar's More overflow menu when it is present.
                let mut passes: Vec<(&str, Vec<rune::ElementInfo>)> =
                    vec![("closed", rt.elements())];
                if rt
                    .elements()
                    .iter()
                    .any(|e| !e.exiting && e.key.as_deref() == Some("topbar-more-101"))
                {
                    rt.click("topbar-more-101");
                    for step in 4..8 {
                        rt.frame(step as f64 * 0.5);
                    }
                    passes.push(("more-open", rt.elements()));
                    rt.key(KeyEvent {
                        key: Key::Escape,
                        mods: rune::Mods::NONE,
                    });
                    rt.frame(4.5);
                }

                for (phase, els) in passes {
                    let offenders: Vec<String> = els
                        .iter()
                        .filter(|e| !e.exiting)
                        .filter(|e| {
                            let key_hit = e
                                .key
                                .as_deref()
                                .is_some_and(|k| k.to_ascii_lowercase().contains("split"));
                            let name_hit = e
                                .accessible_name
                                .as_deref()
                                .is_some_and(|n| n.to_ascii_lowercase().contains("split"));
                            (key_hit || name_hit) && !(allow_diff_mode && is_diff_mode_control(e))
                        })
                        .map(|e| format!("key={:?} name={:?}", e.key, e.accessible_name))
                        .collect();
                    assert!(
                        offenders.is_empty(),
                        "scene `{scene}` ({phase}) at {w}x{h} must have no split view element: {offenders:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn ctrl_backslash_changes_nothing_and_prints_no_warning() {
        use std::sync::{Arc, Mutex};

        struct WarnCapture(Arc<Mutex<Vec<String>>>);
        impl tracing::Subscriber for WarnCapture {
            fn enabled(&self, meta: &tracing::Metadata<'_>) -> bool {
                *meta.level() <= tracing::Level::WARN
            }
            fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
                tracing::span::Id::from_u64(1)
            }
            fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
            fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
            fn event(&self, event: &tracing::Event<'_>) {
                if *event.metadata().level() <= tracing::Level::WARN {
                    self.0
                        .lock()
                        .unwrap()
                        .push(format!("{}: {}", event.metadata().level(), event.metadata().target()));
                }
            }
            fn enter(&self, _: &tracing::span::Id) {}
            fn exit(&self, _: &tracing::span::Id) {}
        }

        let mut cfg = test_cfg();
        cfg.demo_scene = Some("chat".into());
        let mut rt = build_app(cfg).headless_runtime((1280.0, 800.0), Env::new(true, 1.0));
        rt.frame(0.0);
        rt.frame(0.016);

        let before_session = rt.state.app.active_session;
        let before_inspector = rt.state.app.inspector;
        let before_overlay = rt.state.overlay.clone();
        let before_modal = rt.state.app.active_modal;
        let before_launcher = rt.state.app.launcher_open;
        let before_folded = rt.state.app.sidebar_folded;
        let before_tabs = rt.state.app.show_session_tabs;
        let before_board = rt.state.workspace_board.clone();
        let before_composer = rt.state.composer_edit.text.clone();
        let before_notices: Vec<(String, String)> = rt
            .state
            .app
            .notices
            .iter()
            .map(|n| (n.level.clone(), n.message.clone()))
            .collect();

        let warnings = Arc::new(Mutex::new(Vec::new()));
        let subscriber = WarnCapture(warnings.clone());
        tracing::subscriber::with_default(subscriber, || {
            for (i, ev) in [
                KeyEvent {
                    key: Key::Command('\\'),
                    mods: rune::Mods::CTRL,
                },
                KeyEvent {
                    key: Key::Text("\\".into()),
                    mods: rune::Mods::CTRL,
                },
                KeyEvent {
                    key: Key::Text("\\".into()),
                    mods: rune::Mods::CMD,
                },
            ]
            .into_iter()
            .enumerate()
            {
                rt.key(ev);
                rt.frame(0.032 + i as f64 * 0.016);
            }
        });

        assert_eq!(rt.state.app.active_session, before_session);
        assert_eq!(rt.state.app.inspector, before_inspector);
        assert_eq!(rt.state.overlay, before_overlay);
        assert_eq!(rt.state.app.active_modal, before_modal);
        assert_eq!(rt.state.app.launcher_open, before_launcher);
        assert_eq!(rt.state.app.sidebar_folded, before_folded);
        assert_eq!(rt.state.app.show_session_tabs, before_tabs);
        assert_eq!(rt.state.workspace_board, before_board);
        assert_eq!(rt.state.composer_edit.text, before_composer);
        let after_notices: Vec<(String, String)> = rt
            .state
            .app
            .notices
            .iter()
            .map(|n| (n.level.clone(), n.message.clone()))
            .collect();
        assert_eq!(after_notices, before_notices);
        assert!(
            warnings.lock().unwrap().is_empty(),
            "Ctrl+\\ must print no warnings: {:?}",
            warnings.lock().unwrap()
        );
        assert!(rt.duplicate_keys().is_empty());
    }

    #[test]
    fn t39_b107d_poll_expires_armed_queue_interrupt_and_resets_idle_interrupt_mode() {
        use pp_protocol::types::InboxItem;
        use pp_state::SendMode;

        let mut cfg = test_cfg();
        cfg.demo_scene = Some("chat".into());
        let mut rt = build_app(cfg).headless_runtime((1280.0, 800.0), Env::new(true, 1.0));
        rt.frame(0.0);
        rt.frame(0.016);

        rt.update(|s, _| {
            let room = s.app.rooms.get_mut(&101).expect("demo room 101");
            room.live.busy = true;
            room.inbox = vec![InboxItem {
                id: 401,
                mode: "followUp".into(),
                by: Some("u-jordan".into()),
                name: Some("Jordan".into()),
                text: Some("Queued follow-up".into()),
                label: None,
                summary: None,
            }];
            s.app.send_mode = SendMode::Interrupt;
        });
        rt.frame(0.1);

        // Arm the queued Interrupt confirmation; stays armed after 0.1 s.
        rt.click("inbox-interrupt-401");
        rt.frame(0.1);
        assert!(
            rt.state.queue_interrupt_pending.is_some(),
            "first click must arm queued Interrupt"
        );

        // Advance past the 4 s confirmation window while idle: poll must expire it.
        rt.frame(4.5);
        assert!(
            rt.state.queue_interrupt_pending.is_none(),
            "poll must expire armed queued Interrupt after 4 s while idle"
        );

        // While the room is still busy, SendMode::Interrupt remains until used or room goes idle.
        assert_eq!(rt.state.app.send_mode, SendMode::Interrupt);

        // When the room becomes idle, poll resets unused SendMode::Interrupt back to Steer.
        rt.update(|s, _| {
            let room = s.app.rooms.get_mut(&101).expect("demo room 101");
            room.live.busy = false;
            room.live.generation = None;
            room.live.tools.clear();
        });
        rt.frame(0.1);
        assert_eq!(
            rt.state.app.send_mode,
            SendMode::Steer,
            "unused SendMode::Interrupt must reset to Steer when the room becomes idle"
        );

        // FollowUp stays as chosen when the room is idle (web composer.js:598-602).
        rt.update(|s, _| {
            s.app.send_mode = SendMode::FollowUp;
        });
        rt.frame(0.1);
        assert_eq!(rt.state.app.send_mode, SendMode::FollowUp);
    }

    #[test]
    fn t20_sec03_manifest_gates_rune_tooling_behind_opt_in_feature() {
        let manifest_path = concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml");
        let manifest = std::fs::read_to_string(manifest_path).expect("read pp-desktop Cargo.toml");

        let mut section = "";
        let mut saw_rune_dep = false;
        let mut saw_dev_tooling = false;

        for raw_line in manifest.lines() {
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if line.starts_with('[') && line.ends_with(']') {
                section = line;
                continue;
            }
            if section == "[dependencies]"
                && (line.starts_with("rune ") || line.starts_with("rune="))
            {
                saw_rune_dep = true;
                assert!(
                    !line.contains("\"tooling\""),
                    "pp-desktop [dependencies] must not enable rune/tooling by default: {line}"
                );
                assert!(
                    line.contains("\"native-file-dialog\""),
                    "pp-desktop [dependencies] must keep rune/native-file-dialog enabled: {line}"
                );
            }
            if section == "[features]" {
                if line.starts_with("default") {
                    assert!(
                        !line.contains("\"dev-tooling\"") && !line.contains("\"rune/tooling\""),
                        "pp-desktop default features must not enable dev-tooling: {line}"
                    );
                }
                if line.starts_with("dev-tooling") {
                    saw_dev_tooling = true;
                    assert!(
                        line.contains("\"rune/tooling\""),
                        "pp-desktop dev-tooling feature must enable rune/tooling: {line}"
                    );
                }
            }
        }

        assert!(saw_rune_dep, "expected `rune` entry under [dependencies]");
        assert!(
            saw_dev_tooling,
            "expected `dev-tooling` feature under [features]"
        );
    }

    #[test]
    fn t20_sec03_rune_inspect_socket_flag_matches_profile_and_dev_tooling_feature() {
        let has_inspect = rune::tooling::flags()
            .iter()
            .any(|f| f.name == "--inspect-socket");
        let expected = cfg!(debug_assertions) || cfg!(feature = "dev-tooling");
        assert_eq!(
            has_inspect, expected,
            "Rune --inspect-socket must be active only in debug builds or with feature `dev-tooling`"
        );
        if !expected {
            assert!(
                rune::tooling::flags().is_empty(),
                "release builds without `dev-tooling` must expose no Rune tooling CLI flags"
            );
        }
    }
}
