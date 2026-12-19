//! CONN-FIX-8: a stopped access switch never switches (X-225); a new start never runs beside
//! the old server of a start or switch that stopped (X-226); no token in a `Debug` text (X-224).
//! The process tests use the stand-in launchers of `connfix7_tests` (real process trees).

use super::connect::ConnectStep;
use super::launcher::{AuthRecovery, AuthRefused};
use crate::worker::{BackendCommand, HiddenToken};

#[cfg(target_os = "linux")]
use std::sync::Arc;
#[cfg(target_os = "linux")]
use std::time::Duration;

#[cfg(target_os = "linux")]
use super::connect::{ServerChoice, StartedServer};
#[cfg(target_os = "linux")]
use super::connfix7_tests::{Launcher, Tree, spawn_tree, start_task};
#[cfg(target_os = "linux")]
use super::launcher::AnyManagedChild;
#[cfg(target_os = "linux")]
use super::start_guard::{OldServer, ServerStops, wait_for_stops};
#[cfg(target_os = "linux")]
use super::{AccessSwitch, AccessSwitchRun, EmitServer, SwitchStop, current_switch_outcome};

/// X-224: the `Debug` text of each token holder names no token. A log line or a panic text of
/// the worker never shows the key.
#[test]
fn connfix8_x224_debug_has_no_token() {
    let cases: [(&str, String); 5] = [
        (
            "BackendCommand::TryConnect",
            format!(
                "{:?}",
                BackendCommand::TryConnect {
                    url: "http://127.0.0.1:4001".into(),
                    token: HiddenToken("tok-secret-try".into()),
                }
            ),
        ),
        (
            "AuthRefused",
            format!(
                "{:?}",
                AuthRefused {
                    choice: 3,
                    url: "http://127.0.0.1:4001".into(),
                    token: "tok-secret-refused".into(),
                    local: true,
                }
            ),
        ),
        (
            "AuthRecovery::Reconnect",
            format!(
                "{:?}",
                AuthRecovery::Reconnect {
                    url: "http://127.0.0.1:4001".into(),
                    token: "tok-secret-recovery".into(),
                }
            ),
        ),
        (
            "ConnectStep::Switch",
            format!(
                "{:?}",
                ConnectStep::Switch {
                    url: "http://127.0.0.1:4001".into(),
                    token: "tok-secret-switch".into(),
                    person: Some("person-a".into()),
                }
            ),
        ),
        (
            "ConnectStep::Failed",
            format!(
                "{:?}",
                ConnectStep::Failed {
                    url: "http://127.0.0.1:4001".into(),
                    token: "tk-20".into(),
                    reason: "The server refused this key".into(),
                }
            ),
        ),
    ];
    for (holder, text) in cases {
        assert!(!text.contains("tok-secret"), "X-224: {holder} shows its token: {text}");
        assert!(text.contains("http://127.0.0.1:4001"), "{holder} still shows its address: {text}");
    }
    let other = format!(
        "{:?}",
        AuthRecovery::OpenConnect {
            url: "http://127.0.0.1:4001".into(),
        }
    );
    assert!(other.contains("OpenConnect") && other.contains("4001"), "{other}");
}

#[cfg(target_os = "linux")]
fn quiet_emit() -> EmitServer {
    Arc::new(|_| {})
}

/// What a new start does first (`try_spawn_and_wait`): it waits for the stops of older servers.
/// The bound of the notice is long, so no notice shows; the wait ends when no stop runs.
#[cfg(target_os = "linux")]
async fn new_start_waits(stops: &ServerStops) {
    wait_for_stops(stops, Duration::from_secs(600), &quiet_emit()).await;
}

/// A switch outcome as the switch task sends it: the server that it started.
#[cfg(target_os = "linux")]
fn switched(child: tokio::process::Child) -> AccessSwitch {
    AccessSwitch::Switched {
        child: Box::new(child),
        url: "http://127.0.0.1:39878".into(),
        token: "tok-switch".into(),
        mode: "lan".into(),
        app_owned: true,
        keep: true,
    }
}

/// One stop path of a kept switch (X-170) whose outcome already waits in the queue when it
/// stops. Returns the tree of the server of that outcome.
#[cfg(target_os = "linux")]
async fn stale_outcome_after(why: SwitchStop, stops: &ServerStops) -> Tree {
    let mut choice = ServerChoice::default();
    choice.next();
    let mut run = AccessSwitchRun::new(stops.clone());
    // A kept switch keeps the current server choice (X-170): its number stays current.
    let number = choice.current();
    let id = run.next_run();
    run.start(tokio::spawn(async {}), "lan".into(), true);
    let (child, tree) = spawn_tree(Launcher::QuitsOnEof);
    let queued = switched(child);

    assert!(run.stop(why).is_some() || why == SwitchStop::Replaced, "{why:?}: the switch stops");
    assert_eq!(
        choice.place(number, false),
        StartedServer::Connect,
        "the choice number alone still takes the outcome: the check before CONN-FIX-8"
    );
    let taken = current_switch_outcome(&mut run, id, queued, stops);
    assert!(
        taken.is_none(),
        "X-225: {why:?}: the outcome of a stopped switch never connects or reports a switch"
    );
    tree
}

/// X-225: a kept access switch stops (a Connect try, a close of the Connect dialog, another
/// server choice, or a new switch) while its outcome already waits in the queue. The outcome is
/// dropped: no connect and no `AccessModeSwitched` after "The switch stopped", and the server
/// that it started stops. The outcome of the run that runs is taken once.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn connfix8_x225_stale_switch_result_is_dropped() {
    let stops = ServerStops::default();
    for why in [SwitchStop::ConnectDialog, SwitchStop::OtherChoice, SwitchStop::Replaced] {
        let tree = stale_outcome_after(why, &stops).await;
        stops.idle().await;
        tree.assert_gone("X-225: the server of a dropped switch outcome").await;
    }

    // A new switch replaces the old one: only the outcome of the new run acts.
    let mut run = AccessSwitchRun::new(stops.clone());
    let old = run.next_run();
    run.start(tokio::spawn(async {}), "lan".into(), true);
    run.stop(SwitchStop::Replaced);
    let new = run.next_run();
    run.start(tokio::spawn(async {}), "cloudflare".into(), true);
    assert!(!run.take_outcome(old), "X-225: the replaced run does not act");
    assert!(run.take_outcome(new), "the outcome of the run that runs is taken");
    assert!(!run.take_outcome(new), "an outcome is taken once");

    // A switch that does not keep a connection goes on at a Connect try: its outcome acts.
    let id = run.next_run();
    run.start(tokio::spawn(async {}), "lan".into(), false);
    assert!(run.stop(SwitchStop::ConnectDialog).is_none());
    assert!(run.take_outcome(id), "the switch that goes on still switches");
    stops.idle().await;
}

/// X-226: a start or a switch stops while its server runs, and the choice that stopped it
/// starts a server at once. The new start waits until the old process tree ended, so 2 servers
/// never run on 1 data folder. The paths: a cancelled start task (`cancel_bootstrap`), a
/// replaced or stopped access switch, and a switch that stops before its task ran (its old
/// server). The stand-in launchers take 1 second to stop after the end of their input.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn connfix8_x226_new_start_waits_for_old_exit() {
    let stops = ServerStops::default();

    let (child, tree) = spawn_tree(Launcher::QuitsLate);
    let task = start_task(child, &stops).await;
    stops.end_task(task);
    new_start_waits(&stops).await;
    assert_eq!(tree.runs(), Vec::<u32>::new(), "X-226: a cancelled start's server ended first");

    let mut run = AccessSwitchRun::new(stops.clone());
    let (child, tree) = spawn_tree(Launcher::QuitsLate);
    run.next_run();
    run.start(start_task(child, &stops).await, "lan".into(), true);
    run.stop(SwitchStop::Replaced);
    new_start_waits(&stops).await;
    assert_eq!(tree.runs(), Vec::<u32>::new(), "X-226: a replaced switch's server ended first");

    // The switch task did not run yet when the switch stops: its old server stops too.
    let (child, tree) = spawn_tree(Launcher::QuitsLate);
    let old_server = OldServer::new(AnyManagedChild::Raw(Box::new(child)), stops.clone());
    run.next_run();
    let task = tokio::spawn(async move {
        let _old = old_server.take();
        std::future::pending::<()>().await;
    });
    run.start(task, "lan".into(), true);
    run.stop(SwitchStop::OtherChoice);
    new_start_waits(&stops).await;
    assert_eq!(tree.runs(), Vec::<u32>::new(), "X-226: the old server of a stopped switch ended first");
}
