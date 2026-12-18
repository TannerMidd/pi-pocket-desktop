//! CONN-FIX-9 (X-251): a second Start press never connects to the server of the person's own
//! start, also when that start ended and its result still waits in the worker's queue. The
//! stand-in server is a real process tree (`connfix7_tests`).

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use tokio::sync::mpsc as tokio_mpsc;

use super::connfix7_tests::{Launcher, spawn_tree};
use super::launcher::SpawnedServer;
use super::start_guard::ServerStops;
use super::{LocalStartResult, StartPress, plan_start_press, start_runs};

const STARTED_URL: &str = "http://127.0.0.1:39878";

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

/// Waits until `task` ended, with a bound for a loaded machine.
async fn finished(task: &tokio::task::JoinHandle<()>) {
    for _ in 0..500 {
        if task.is_finished() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the start task did not end");
}

/// The race of X-251: the server of the person's start answered, the start task sent its
/// result and ended, and the worker did not read that result yet. A second Start press must
/// join that start, without a probe. Before the fix it probed, found that server, and
/// connected to it; the result then came as stale, and the worker stopped the server that it
/// had just connected to (`stops.stop_child`).
#[tokio::test]
async fn connfix9_x251_second_start_waits_for_running_start() {
    let stops = ServerStops::default();
    let (child, tree) = spawn_tree(Launcher::QuitsOnEof);
    let (tx, mut results) = tokio_mpsc::unbounded_channel::<LocalStartResult>();
    let task = tokio::spawn(async move {
        let server = SpawnedServer {
            child,
            url: STARTED_URL.into(),
            token: "tok-local".into(),
            app_owned: false,
        };
        let _ = tx.send((4, Ok(server)));
    });
    finished(&task).await;
    let calls = Arc::new(AtomicUsize::new(0));

    let running = start_runs(Some(&task), Some(4), !results.is_empty());
    let press = plan_start_press(running, Some(4), false, finding_probe(&calls)).await;

    assert_eq!(press, StartPress::Join(4), "X-251: the press waits for the start");
    assert_eq!(calls.load(Ordering::SeqCst), 0, "X-251: no probe while a start result waits");
    assert_eq!(tree.runs(), tree.pids(), "the server of the start keeps running");

    // The worker reads the result as fresh and keeps its server. The end of the test stops it.
    let (number, result) = results.try_recv().expect("the result of the start waits");
    assert_eq!(number, 4);
    let server = result.expect("the start gave its server");
    stops.stop_child(server.child);
    tree.assert_gone("the end of the test stops the server").await;
    stops.idle().await;
}

/// A start of the person that ended with no result (its task stopped) does not block a Start
/// press: the press probes. A start task that runs counts as running, with or without a
/// result; the first start of the app has no number.
#[tokio::test]
async fn connfix9_x251_start_runs_for_each_case() {
    let ended = tokio::spawn(async {});
    finished(&ended).await;
    let running = tokio::spawn(std::future::pending::<()>());

    assert!(!start_runs(None, None, false));
    assert!(!start_runs(Some(&ended), Some(4), false), "a start that ended with no result");
    assert!(start_runs(Some(&ended), Some(4), true), "X-251: a start whose result waits");
    assert!(start_runs(None, Some(4), true), "X-251: the task is gone, the result waits");
    assert!(!start_runs(Some(&ended), None, true), "no start of the person");
    assert!(start_runs(Some(&running), None, false), "the first start of the app runs");
    assert!(start_runs(Some(&running), Some(4), false));

    running.abort();
    let _ = running.await;
}
