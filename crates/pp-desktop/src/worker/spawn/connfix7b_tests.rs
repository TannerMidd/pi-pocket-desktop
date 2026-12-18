//! CONN-FIX-7b: the quit stops every server process tree that this app started (and only
//! those), with a bound; a second Start press joins the start that runs and never stops the
//! server that it finds. The stand-in launchers are real process trees (`connfix7_tests`).

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use tokio::sync::mpsc as tokio_mpsc;

use super::connfix7_tests::{Launcher, spawn_tree, start_task};
use super::launcher::{AnyManagedChild, watch_managed_child};
use super::quit::{QuitSignal, stop_for_quit};
use super::start_guard::ServerStops;
use super::{StartPress, plan_start_press};

const STARTED_URL: &str = "http://127.0.0.1:39877";

/// A probe that finds the server at `STARTED_URL` and counts its calls.
fn finding_probe(
    calls: &Arc<AtomicUsize>,
) -> impl FnOnce() -> std::future::Ready<Option<(String, String, Option<String>)>> {
    let calls = calls.clone();
    move || {
        calls.fetch_add(1, Ordering::SeqCst);
        std::future::ready(Some((STARTED_URL.into(), "tok-local".into(), None)))
    }
}

/// The race since CONN-FIX-4: the start of the person runs, and its server already answers
/// (the start task did not see it yet). A second Start press joins that start: it does not
/// probe, so it does not connect to the server and then abort the task that holds it. The
/// worker aborts the start task only for `Found` (`cancel_bootstrap`); the server of the start
/// keeps running.
#[tokio::test]
async fn connfix7b_second_start_press_joins_the_running_start() {
    let stops = ServerStops::default();
    let (child, tree) = spawn_tree(Launcher::QuitsOnEof);
    let mut task = Some(start_task(child, &stops).await);
    let calls = Arc::new(AtomicUsize::new(0));

    let press = plan_start_press(true, Some(4), false, finding_probe(&calls)).await;
    if matches!(press, StartPress::Found { .. })
        && let Some(task) = task.take()
    {
        // What the worker does for `Found`: it connects, then ends the start task.
        task.abort();
        let _ = task.await;
        stops.idle().await;
    }

    assert_eq!(press, StartPress::Join(4), "the second press waits for the start that runs");
    assert_eq!(calls.load(Ordering::SeqCst), 0, "no probe while a start runs");
    assert_eq!(tree.runs(), tree.pids(), "the server of the start keeps running");

    let task = task.take().expect("the start task still runs");
    task.abort();
    let _ = task.await;
    tree.assert_gone("the end of the test stops the start").await;
    stops.idle().await;
}

/// The first start of the app (no start of the person) runs: a Start press waits for it with
/// the "already starting" notice, also without a probe. With no start, the probe decides; a
/// server that this app stops now is not one to connect to.
#[tokio::test]
async fn connfix7b_start_press_plan_for_each_case() {
    let calls = Arc::new(AtomicUsize::new(0));
    assert_eq!(
        plan_start_press(true, None, false, finding_probe(&calls)).await,
        StartPress::AlreadyStarting
    );
    assert_eq!(calls.load(Ordering::SeqCst), 0, "no probe while the first start runs");

    assert_eq!(
        plan_start_press(false, None, false, finding_probe(&calls)).await,
        StartPress::Found {
            url: STARTED_URL.into(),
            token: "tok-local".into(),
            access: None,
        }
    );
    assert_eq!(
        plan_start_press(false, Some(4), true, finding_probe(&calls)).await,
        StartPress::Spawn,
        "a server that this app stops now is not found"
    );
    assert_eq!(
        plan_start_press(false, None, false, || std::future::ready(None)).await,
        StartPress::Spawn
    );
    assert_eq!(calls.load(Ordering::SeqCst), 1, "only the case with no start and no stop probes");
}

/// The person quits: every server process tree that this app started stops before the quit
/// ends: the watched managed server, a kept stale server that ignores the end of its input
/// (killed after the grace time), a start that runs, and a server whose result waits in a
/// queue. A server that the app did not start (found by the probe) stays.
#[tokio::test]
async fn connfix7b_quit_stops_every_server_tree_of_this_app() {
    let stops = ServerStops::default();
    let (watched_child, watched) = spawn_tree(Launcher::QuitsOnEof);
    let (exit_tx, mut exit_rx) = tokio_mpsc::unbounded_channel();
    let managed_watch = watch_managed_child(watched_child, 1, exit_tx);
    let (stale_child, stale) = spawn_tree(Launcher::Stubborn);
    let (start_child, start) = spawn_tree(Launcher::QuitsOnEof);
    let start_task = start_task(start_child, &stops).await;
    let (queued_child, queued) = spawn_tree(Launcher::QuitsOnEof);
    let (found_child, found) = spawn_tree(Launcher::QuitsOnEof);

    stop_for_quit(
        vec![start_task],
        move || vec![queued_child],
        vec![
            AnyManagedChild::Watched(managed_watch),
            AnyManagedChild::Raw(Box::new(stale_child)),
        ],
        &stops,
    )
    .await;

    for (tree, label) in [
        (&watched, "the managed server"),
        (&stale, "a kept server that ignores its input"),
        (&start, "a start that runs"),
        (&queued, "a server whose result waits"),
    ] {
        assert_eq!(tree.runs(), Vec::<u32>::new(), "CONN-FIX-7b: {label} stops at quit");
    }
    assert!(exit_rx.try_recv().is_err(), "the stop at quit is no unexpected exit");
    assert_eq!(stops.running(), 0);
    assert_eq!(found.runs(), found.pids(), "a server that the app found stays");

    drop(found_child);
    found.assert_gone("the end of the test stops the found server").await;
}

/// The quit waits for the worker's signal, at most the bound: a signal that never comes does
/// not hold the quit, and a signal that comes ends the wait.
#[test]
fn connfix7b_quit_wait_is_bounded() {
    let done = QuitSignal::default();
    assert!(!done.wait(Duration::ZERO), "no signal: the wait ends at the bound");
    assert!(!done.is_set());

    let worker = done.clone();
    let setter = std::thread::spawn(move || worker.set());
    assert!(done.wait(Duration::from_secs(60)), "the signal of the worker ends the wait");
    setter.join().expect("the setter ends");
    assert!(done.is_set());
}
