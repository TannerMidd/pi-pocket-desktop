//! The "Pi Pocket Desktop" section of the Updates screen: this app's own version, a newer
//! release, and its 1-click update (UPD).

use rune::{Cursor, El, Icon, Tx, col, el, row, text};
use rune_kit::{FocusRingMetrics, Kit, headless};

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;
use crate::ui::overlays::checkbox_box;
use crate::ui::sheets_settings::widgets::sheet_toggle;
use crate::ui::working_mark::{WorkingKind, working_mark};
use crate::updater::{AppUpdateState, CURRENT_VERSION, RELEASES_PAGE_URL};

fn focus_ring(el: El, k: &Kit) -> El {
    let fr = k
        .metrics
        .focus_ring
        .unwrap_or_else(|| FocusRingMetrics::kit(k));
    k.focus_ring(el, fr.width, fr.offset)
}

/// A keyboard button with a name. `primary` draws the brand look.
fn button(
    key: &str,
    icon: Option<&'static Icon>,
    label: &str,
    primary: bool,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState, &mut Tx) + 'static,
) -> El {
    let (fill, hover, ink) = if primary {
        (t.brand_fill, t.brand_fill_hover, t.brand_fill_ink)
    } else {
        (t.card, t.card_raised, t.text)
    };
    let mut content = row()
        .key(key)
        .min_h(38.0)
        .px(14.0)
        .py(6.0)
        .gap(7.0)
        .items_center()
        .radius(t.r_control)
        .fill(fill)
        .hover_fill(hover)
        .fluid();
    if !primary {
        content = content.border(1.0, t.hair_strong);
    }
    if let Some(icon) = icon {
        content = content
            .child(icons::svg(icon, 13.0, if primary { ink } else { t.muted }).a11y_hidden());
    }
    let content = content.child(text(label).font(k.ty.ui_medium).color(ink).truncate());
    headless::Button::new(focus_ring(content.cursor(Cursor::Pointer).hit(), k))
        .label(label)
        .press_on_return(true)
        .on_press(on_press)
        .build()
}

fn open_url(st: &mut DesktopState, tx: &mut Tx, url: &str) {
    let Some(url) = crate::links::safe_web_url(url) else {
        st.app.push_notice("error", "The release page address is not valid.");
        return;
    };
    if let Err(err) = tx.open_url(url.as_str()) {
        st.app
            .push_notice("error", format!("Could not open the browser: {err}"));
    }
}

fn line(words: impl Into<String>, color: rune::Color, k: &Kit) -> El {
    col()
        .w_full()
        .min_w(0.0)
        .child(text(words.into()).font(k.ty.small).color(color).flow())
}

/// What the section says on its first line.
pub(crate) fn status_words(u: &AppUpdateState) -> String {
    if u.restarting {
        "Restarting into the new version…".to_string()
    } else if u.installing {
        "Installing…".to_string()
    } else if let Some((done, total)) = u.progress {
        match total {
            Some(total) if total > 0 => format!(
                "Downloading… {} of {} MB",
                done / (1024 * 1024),
                total.div_ceil(1024 * 1024)
            ),
            _ => format!("Downloading… {} MB", done / (1024 * 1024)),
        }
    } else if let Some(latest) = &u.latest {
        format!("{} is available", latest.version)
    } else if u.checking {
        "Checking…".to_string()
    } else if u.check_error.is_some() {
        "Could not check for updates".to_string()
    } else if u.checked {
        "Up to date".to_string()
    } else if !u.check_enabled {
        "Automatic checks are off".to_string()
    } else {
        "Not checked yet".to_string()
    }
}

/// The section, above the server's.
pub(crate) fn app_update_section(s: &DesktopState, k: &Kit, t: &PocketTokens) -> El {
    let u = &*s.app_update;
    let mut card = col()
        .key("app-update")
        .w_full()
        .min_w(0.0)
        .padding(16.0)
        .gap(12.0)
        .radius(t.r_card)
        .fill(t.card)
        .border(1.0, t.hair);

    let status_color = if u.latest.is_some() && !u.busy() {
        t.brand
    } else {
        t.muted
    };
    card = card.child(
        row()
            .key("app-update-head")
            .w_full()
            .min_w(0.0)
            .gap(8.0)
            .items_center()
            .child(
                col().grow(1.0).fluid().child(
                    text(format!("Pi Pocket Desktop v{CURRENT_VERSION}"))
                        .font(k.ty.ui_medium)
                        .color(t.text)
                        .truncate(),
                ),
            )
            .children(u.installing.then(|| {
                working_mark(WorkingKind::Spinner, 12.0, t.brand, "app-update-working", t)
            }))
            .child(
                el().key("app-update-status").fluid().child(
                    text(status_words(u))
                        .font(k.ty.small_medium)
                        .color(status_color)
                        .truncate(),
                ),
            ),
    );

    if let Some(result) = u.last_result.as_ref().filter(|r| !r.ok) {
        let mut words = result.message.clone();
        if let Some(log) = &result.log {
            words.push_str(&format!(" The log is in {}.", log.display()));
        }
        card = card.child(line(words, t.err, k).key("app-update-last-result"));
    }

    if u.installing && cfg!(target_os = "macos") {
        let words = "macOS checks the new app. This can take a few minutes.";
        card = card.child(line(words, t.muted, k).key("app-update-installing"));
    }

    if let Some((done, total)) = u.progress {
        let frac = total
            .filter(|t| *t > 0)
            .map_or(0.0, |t| (done as f32 / t as f32).clamp(0.0, 1.0));
        card = card.child(
            row()
                .key("app-update-progress")
                .w_full()
                .h(6.0)
                .radius(3.0)
                .fill(t.well)
                .child(el().w_frac(frac).h_full().radius(3.0).fill(t.brand)),
        );
    }

    if let Some(err) = &u.apply_error {
        card = card.child(line(err.clone(), t.err, k).key("app-update-error"));
    } else if let Some(err) = &u.check_error {
        card = card.child(line(err.clone(), t.muted, k).key("app-update-check-error"));
    }

    if let Some(steps) = &u.manual {
        card = card.child(line(steps.reason.clone(), t.text, k).key("app-update-manual-reason"));
        if let Some(command) = &steps.command {
            let copy = command.clone();
            card = card.child(
                row()
                    .key("app-update-manual-command")
                    .w_full()
                    .min_w(0.0)
                    .gap(8.0)
                    .items_center()
                    .padding(12.0)
                    .radius(t.r_control)
                    .fill(t.well)
                    .child(
                        col().grow(1.0).fluid().child(
                            text(command.clone())
                                .font(k.ty.mono)
                                .color(t.text)
                                .flow(),
                        ),
                    )
                    .child(button(
                        "app-update-copy",
                        Some(&icons::COPY),
                        "Copy",
                        false,
                        k,
                        t,
                        move |st, tx| {
                            tx.copy(copy.clone());
                            st.app.push_notice("info", "Command copied");
                        },
                    )),
            );
        }
    }

    let mut actions = row()
        .key("app-update-actions")
        .w_full()
        .min_w(0.0)
        .gap(10.0)
        .items_center()
        .wrap();
    if u.confirm_busy {
        card = card.child(
            line(
                "Sessions are working: update anyway? The app restarts, and its server stops the work.",
                t.warn,
                k,
            )
            .key("app-update-confirm"),
        );
        actions = actions
            .child(button(
                "app-update-confirm-yes",
                Some(&icons::RELOAD),
                "Update anyway",
                true,
                k,
                t,
                |st, _| st.start_app_update(true),
            ))
            .child(button(
                "app-update-confirm-no",
                None,
                "Cancel",
                false,
                k,
                t,
                |st, _| st.app_update.confirm_busy = false,
            ));
    } else if let Some(latest) = u.latest.as_ref().filter(|_| !u.busy()) {
        if let Some(steps) = &u.manual {
            let url = steps.url.clone();
            actions = actions.child(button(
                "app-update-open-page",
                Some(&icons::EXTERNAL),
                "Open download page",
                true,
                k,
                t,
                move |st, tx| open_url(st, tx, &url),
            ));
        } else {
            let label = if u.apply_error.is_some() {
                "Try again"
            } else {
                "Update and restart"
            };
            actions = actions.child(button(
                "app-update-apply",
                Some(&icons::RELOAD),
                label,
                true,
                k,
                t,
                |st, _| st.start_app_update(false),
            ));
        }
        let notes = latest.notes_url.clone();
        actions = actions.child(button(
            "app-update-notes",
            Some(&icons::EXTERNAL),
            "Release notes",
            false,
            k,
            t,
            move |st, tx| open_url(st, tx, &notes),
        ));
    } else if !u.busy() {
        actions = actions.child(button(
                "app-update-releases",
                Some(&icons::EXTERNAL),
                "All releases",
                false,
                k,
                t,
                |st, tx| open_url(st, tx, RELEASES_PAGE_URL),
            ));
    }
    card = card.child(actions);

    let enabled = u.check_enabled;
    card = card.child(sheet_toggle(
        row()
            .key("app-update-auto")
            .w_full()
            .min_w(0.0)
            .min_h(40.0)
            .py(6.0)
            .gap(10.0)
            .items_center()
            .child(checkbox_box(enabled, k, t))
            .child(
                col().grow(1.0).fluid().child(
                    text("Check GitHub for a new version at start and every 6 hours")
                        .font(k.ty.ui)
                        .color(t.text)
                        .flow(),
                ),
            ),
        "Check GitHub for a new version at start and every 6 hours",
        None,
        enabled,
        k,
        move |st| st.set_check_app_updates(!enabled),
    ));
    card
}

#[cfg(test)]
mod tests {
    use rune::{Env, Runtime};

    use crate::app_state::DesktopState;
    use crate::text_flow::check::assert_no_horizontal_overflow;
    use crate::updater::{AppUpdateState, ManualSteps, Release, UpdateResult};
    use crate::worker::{BackendCommand, BackendEvent, LaunchConfig};

    type Rx = tokio::sync::mpsc::UnboundedReceiver<BackendCommand>;

    fn release() -> Release {
        Release {
            tag: "v0.2.0".into(),
            version: "0.2.0".into(),
            notes_url: "https://github.com/TannerMidd/pi-pocket-desktop/releases/tag/v0.2.0".into(),
            prerelease: false,
            assets: Vec::new(),
        }
    }

    /// The Updates screen with the app update state `u`.
    #[inline(never)]
    fn screen(u: AppUpdateState, busy_session: bool) -> (Runtime<DesktopState>, Rx) {
        screen_as(u, busy_session, "owner")
    }

    /// The Updates screen for a person with `role`, opened as the menu opens it.
    #[inline(never)]
    fn screen_as(u: AppUpdateState, busy_session: bool, role: &str) -> (Runtime<DesktopState>, Rx) {
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        let cfg = LaunchConfig {
            url: None,
            token: None,
            data_dir: None,
            repo_dir: None,
            auto_spawn: false,
            access_mode: None,
            demo_scene: Some("chat".into()),
        };
        let mut rt = crate::build_app(cfg).headless_runtime((1280.0, 800.0), Env::new(true, 1.0));
        rt.frame(0.0);
        let role = role.to_string();
        rt.update(move |st, _| {
            st.cmd_tx = Some(tx);
            st.app.demo_mode = false;
            *st.app_update = u;
            st.app.user.role = role;
            for sess in &mut st.app.sessions {
                sess.busy = busy_session;
            }
            st.run_named_action("updates");
        });
        for _ in 0..3 {
            rt.frame(0.1);
        }
        (rt, rx)
    }

    fn has_key(rt: &Runtime<DesktopState>, key: &str) -> bool {
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.key.as_deref() == Some(key))
    }

    fn texts(rt: &Runtime<DesktopState>) -> String {
        rt.elements()
            .iter()
            .filter(|e| !e.exiting)
            .filter_map(|e| e.text.clone())
            .collect::<Vec<_>>()
            .join(" | ")
    }

    fn drain(rx: &mut Rx) -> Vec<BackendCommand> {
        let mut out = Vec::new();
        while let Ok(c) = rx.try_recv() {
            out.push(c);
        }
        out
    }

    fn click(rt: &mut Runtime<DesktopState>, key: &str) {
        rt.click(key);
        rt.frame(0.2);
        rt.frame(0.25);
    }

    #[test]
    fn upd_screen_up_to_date_and_check_now() {
        let (mut rt, mut rx) = screen(
            AppUpdateState {
                checked: true,
                ..AppUpdateState::default()
            },
            false,
        );
        let all = texts(&rt);
        assert!(all.contains("Pi Pocket Desktop v"), "{all}");
        assert!(all.contains("Up to date"), "{all}");
        assert!(!has_key(&rt, "app-update-apply"));
        assert_no_horizontal_overflow(&rt, "app-update", "up to date");
        drain(&mut rx);
        click(&mut rt, "updates-check-now");
        let cmds = drain(&mut rx);
        assert!(
            cmds.iter().any(|c| matches!(c, BackendCommand::CheckAppUpdate)),
            "CU-01: the header's Check now checks the app: {cmds:?}"
        );
        assert!(
            cmds.iter().any(|c| matches!(c, BackendCommand::CheckUpdates)),
            "CU-01: and the server, for its owner: {cmds:?}"
        );
        assert!(rt.state.app_update.checking);
    }

    #[test]
    fn upd_screen_available_update_and_restart() {
        let (mut rt, mut rx) = screen(
            AppUpdateState {
                checked: true,
                latest: Some(release()),
                ..AppUpdateState::default()
            },
            false,
        );
        let all = texts(&rt);
        assert!(all.contains("0.2.0 is available"), "{all}");
        assert!(has_key(&rt, "app-update-notes"), "release notes link");
        drain(&mut rx);
        click(&mut rt, "app-update-apply");
        let cmds = drain(&mut rx);
        assert!(
            cmds.iter().any(
                |c| matches!(c, BackendCommand::ApplyAppUpdate { release } if release.version == "0.2.0")
            ),
            "{cmds:?}"
        );
        assert_eq!(rt.state.app_update.progress, Some((0, None)));
    }

    #[test]
    fn upd_screen_busy_sessions_ask_first() {
        let (mut rt, mut rx) = screen(
            AppUpdateState {
                checked: true,
                latest: Some(release()),
                ..AppUpdateState::default()
            },
            true,
        );
        drain(&mut rx);
        click(&mut rt, "app-update-apply");
        assert!(
            !drain(&mut rx)
                .iter()
                .any(|c| matches!(c, BackendCommand::ApplyAppUpdate { .. })),
            "no update while sessions work, without a confirm"
        );
        assert!(texts(&rt).contains("Sessions are working: update anyway?"));
        click(&mut rt, "app-update-confirm-yes");
        assert!(
            drain(&mut rx)
                .iter()
                .any(|c| matches!(c, BackendCommand::ApplyAppUpdate { .. })),
            "Update anyway starts it"
        );
    }

    #[test]
    fn upd_screen_progress_error_and_manual() {
        let (rt, _rx) = screen(
            AppUpdateState {
                latest: Some(release()),
                progress: Some((50 * 1024 * 1024, Some(100 * 1024 * 1024))),
                ..AppUpdateState::default()
            },
            false,
        );
        assert!(has_key(&rt, "app-update-progress"));
        assert!(texts(&rt).contains("Downloading… 50 of 100 MB"), "{}", texts(&rt));
        assert!(!has_key(&rt, "app-update-apply"), "no second start while it downloads");
        drop(rt);

        let (rt, _rx) = screen(
            AppUpdateState {
                latest: Some(release()),
                apply_error: Some(
                    "The download does not match the release's checksum (the SHA-256 differs); it was deleted.".into(),
                ),
                ..AppUpdateState::default()
            },
            false,
        );
        let all = texts(&rt);
        assert!(all.contains("checksum"), "{all}");
        assert!(all.contains("Try again"), "{all}");
    }

    #[test]
    fn upd_screen_manual_steps_and_last_result() {
        let long = "sudo apt install /home/someone-with-a-long-name/Downloads/pi-pocket-desktop_0.2.0_amd64.deb";
        let (rt, _rx) = screen(
            AppUpdateState {
                latest: Some(release()),
                manual: Some(ManualSteps {
                    reason: "Pi Pocket Desktop was installed from a .deb package.".into(),
                    command: Some(long.into()),
                    url: release().notes_url,
                }),
                last_result: Some(UpdateResult {
                    ok: false,
                    message: "The update did not install (Setup exit code 5).".into(),
                    log: Some("/tmp/update-setup.log".into()),
                }),
                ..AppUpdateState::default()
            },
            false,
        );
        let all = texts(&rt);
        assert!(all.contains(long), "{all}");
        assert!(has_key(&rt, "app-update-copy"));
        assert!(has_key(&rt, "app-update-open-page"));
        assert!(!has_key(&rt, "app-update-apply"));
        assert!(all.contains("Setup exit code 5") && all.contains("update-setup.log"), "{all}");
        assert_no_horizontal_overflow(&rt, "app-update", "manual steps");
    }

    #[test]
    fn upd_screen_auto_check_toggle_and_events() {
        let (mut rt, mut rx) = screen(AppUpdateState::default(), false);
        drain(&mut rx);
        click(&mut rt, "app-update-auto");
        assert!(!rt.state.app_update.check_enabled);
        assert!(
            drain(&mut rx)
                .iter()
                .any(|c| matches!(c, BackendCommand::SetAppUpdateChecks { enabled: false })),
            "the worker learns the preference"
        );
        assert!(!rt.state.to_local_prefs().check_app_updates, "it is kept");

        rt.update(|st, _| {
            st.apply_backend_event(BackendEvent::AppUpdateChecked {
                result: Err(crate::updater::UpdateError::RateLimited),
            });
        });
        rt.frame(0.5);
        let all = texts(&rt);
        assert!(all.contains("Could not check for updates"), "{all}");
        rt.update(|st, _| {
            st.apply_backend_event(BackendEvent::AppUpdateChecked {
                result: Ok(Some(Box::new(release()))),
            });
            st.apply_backend_event(BackendEvent::AppUpdateFailed {
                error: "Could not reach GitHub: no connection".into(),
            });
        });
        rt.frame(0.6);
        assert!(texts(&rt).contains("no connection"));
        assert_eq!(rt.state.app_update.progress, None);
    }

    /// The elements named "Check now" (or "Checking…", the same button while it works).
    fn check_buttons(rt: &Runtime<DesktopState>) -> usize {
        rt.elements()
            .iter()
            .filter(|e| {
                !e.exiting
                    && matches!(e.label.as_deref(), Some("Check now" | "Checking…"))
            })
            .count()
    }

    #[inline(never)]
    fn owner_check_buttons(u: AppUpdateState) -> usize {
        let (rt, _rx) = screen(u, false);
        check_buttons(&rt)
    }

    /// CU-01: the owner's screen has exactly 1 "Check now" in every state.
    #[test]
    fn upd_cu01_one_check_now_in_every_owner_state() {
        let states = [
            AppUpdateState::default(),
            AppUpdateState {
                checked: true,
                ..AppUpdateState::default()
            },
            AppUpdateState {
                checking: true,
                ..AppUpdateState::default()
            },
            AppUpdateState {
                checked: true,
                latest: Some(release()),
                ..AppUpdateState::default()
            },
            AppUpdateState {
                latest: Some(release()),
                progress: Some((1, Some(10))),
                ..AppUpdateState::default()
            },
            AppUpdateState {
                latest: Some(release()),
                apply_error: Some("failed".into()),
                ..AppUpdateState::default()
            },
            AppUpdateState {
                latest: Some(release()),
                manual: Some(ManualSteps {
                    reason: "r".into(),
                    command: Some("c".into()),
                    url: release().notes_url,
                }),
                ..AppUpdateState::default()
            },
            AppUpdateState {
                check_error: Some("Could not check".into()),
                ..AppUpdateState::default()
            },
        ];
        for (i, u) in states.into_iter().enumerate() {
            assert_eq!(owner_check_buttons(u), 1, "state {i}");
        }
    }

    /// CU-01: while "<version> is available" shows, the header still re-checks the app.
    #[test]
    fn upd_cu01_check_now_rechecks_the_app_when_an_update_shows() {
        let (mut rt, mut rx) = screen(
            AppUpdateState {
                checked: true,
                latest: Some(release()),
                ..AppUpdateState::default()
            },
            false,
        );
        drain(&mut rx);
        click(&mut rt, "updates-check-now");
        let cmds = drain(&mut rx);
        assert!(
            cmds.iter().any(|c| matches!(c, BackendCommand::CheckAppUpdate)),
            "{cmds:?}"
        );
    }

    /// CU-02: a person who is not the owner sees only this app's update; no server request.
    #[test]
    fn upd_cu02_non_owner_sees_only_the_app_section() {
        let (mut rt, mut rx) = screen_as(
            AppUpdateState {
                checked: true,
                ..AppUpdateState::default()
            },
            false,
            "member",
        );
        let opened = drain(&mut rx);
        assert!(
            !opened
                .iter()
                .any(|c| matches!(c, BackendCommand::LoadUpdatesStatus | BackendCommand::CheckUpdates)),
            "no server request for a non-owner: {opened:?}"
        );
        let all = texts(&rt);
        assert!(all.contains("Update Pi Pocket Desktop"), "{all}");
        assert!(has_key(&rt, "app-update"), "the app section");
        assert!(all.contains("Up to date"), "{all}");
        for server in ["Checking server update status", "Unknown extension route", "Update & restart server", "Loading update status"] {
            assert!(!all.contains(server), "no server part ({server}): {all}");
        }
        assert!(!has_key(&rt, "updates-try-again"), "no server error card");
        assert_eq!(check_buttons(&rt), 1);
        assert_no_horizontal_overflow(&rt, "updates-modal", "non-owner screen");

        click(&mut rt, "updates-check-now");
        let cmds = drain(&mut rx);
        assert!(cmds.iter().any(|c| matches!(c, BackendCommand::CheckAppUpdate)), "{cmds:?}");
        assert!(
            !cmds.iter().any(|c| matches!(c, BackendCommand::CheckUpdates)),
            "the app check only: {cmds:?}"
        );
    }

    /// CU-02: the remote case: a person on someone else's server updates their own app.
    #[test]
    fn upd_cu02_non_owner_can_start_the_app_update() {
        let (mut rt, mut rx) = screen_as(
            AppUpdateState {
                checked: true,
                latest: Some(release()),
                ..AppUpdateState::default()
            },
            false,
            "viewer",
        );
        drain(&mut rx);
        click(&mut rt, "app-update-apply");
        let cmds = drain(&mut rx);
        assert!(
            cmds.iter().any(|c| matches!(c, BackendCommand::ApplyAppUpdate { .. })),
            "{cmds:?}"
        );
    }
}
