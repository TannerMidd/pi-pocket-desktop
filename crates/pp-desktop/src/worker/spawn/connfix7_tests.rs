//! CONN-FIX-7 (X-171 live): a Cancel of a local start stops the server that the start spawned,
//! with its whole process tree; a new start waits until the old tree ended; the app quit stops
//! it too. The stand-in launchers are real processes: a shell script that starts a child, as
//! `pi-pocket --desktop` starts its server. Every test checks that no process of it stays.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use pp_protocol::ServerEvent;
use tokio::sync::{mpsc as tokio_mpsc, oneshot};

use super::launcher::{SpawnedServer, process_runs, shutdown_managed_child};
use super::start_guard::{STOPPING_PREVIOUS, ServerStops, StartedChild, wait_for_stops};
use super::quit::stop_for_quit;
use super::{EmitServer, LocalStartResult, end_local_start};

/// How a stand-in launcher acts when its standard input ends.
#[derive(Clone, Copy)]
pub(super) enum Launcher {
    /// As `pi-pocket --desktop`: it stops its child, then quits.
    QuitsOnEof,
    /// It stops its child 1 second after the end of its input, then quits.
    QuitsLate,
    /// It ignores the end of its input and SIGTERM: only a kill ends it.
    Stubborn,
}

/// The processes of one stand-in launcher. A drop kills each one that still runs, so that a
/// failed test leaves nothing behind.
pub(super) struct Tree {
    pub(super) launcher: u32,
    pub(super) child: u32,
    dir: PathBuf,
}

impl Tree {
    pub(super) fn pids(&self) -> [u32; 2] {
        [self.launcher, self.child]
    }

    pub(super) fn runs(&self) -> Vec<u32> {
        self.pids().into_iter().filter(|&pid| process_runs(pid)).collect()
    }

    /// Fails when a process of the tree runs after the grace time and the kill (5 s and a
    /// margin for a loaded machine).
    pub(super) async fn assert_gone(&self, label: &str) {
        for _ in 0..300 {
            if self.runs().is_empty() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("{label}: processes of the start still run: {:?}", self.runs());
    }
}

impl Drop for Tree {
    fn drop(&mut self) {
        let left = self.runs();
        if !left.is_empty() {
            let _ = std::process::Command::new("kill")
                .arg("-KILL")
                .args(left.iter().map(u32::to_string))
                .stderr(std::process::Stdio::null())
                .status();
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn script(kind: Launcher) -> &'static str {
    match kind {
        Launcher::QuitsOnEof => {
            "sleep 600 &\n\
             echo $! > \"$0.tmp\" && mv \"$0.tmp\" \"$0.child\"\n\
             cat >/dev/null\n\
             kill $! 2>/dev/null\n\
             wait\n"
        }
        Launcher::QuitsLate => {
            "sleep 600 &\n\
             echo $! > \"$0.tmp\" && mv \"$0.tmp\" \"$0.child\"\n\
             cat >/dev/null\n\
             sleep 1\n\
             kill $! 2>/dev/null\n\
             wait\n"
        }
        Launcher::Stubborn => {
            "trap '' TERM HUP INT\n\
             sleep 600 &\n\
             echo $! > \"$0.tmp\" && mv \"$0.tmp\" \"$0.child\"\n\
             wait\n"
        }
    }
}

/// Starts a stand-in launcher and waits until its child runs. The script runs through `sh`
/// (X-164: no direct exec of a new file).
pub(super) fn spawn_tree(kind: Launcher) -> (tokio::process::Child, Tree) {
    let dir = std::env::temp_dir().join(format!("ppd-connfix7-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).expect("temp folder");
    let path = dir.join("launcher.sh");
    std::fs::write(&path, script(kind)).expect("write the stand-in launcher");
    let child = tokio::process::Command::new("sh")
        .arg(&path)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .expect("the stand-in launcher starts");
    let launcher = child.id().expect("the stand-in runs");
    let pid_file = dir.join("launcher.sh.child");
    let mut tree = Tree {
        launcher,
        child: 0,
        dir,
    };
    for _ in 0..500 {
        if let Some(pid) = std::fs::read_to_string(&pid_file)
            .ok()
            .and_then(|text| text.trim().parse().ok())
        {
            tree.child = pid;
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(tree.child != 0, "the stand-in launcher starts its child");
    assert_eq!(tree.runs(), tree.pids(), "the launcher and its child run");
    (child, tree)
}

/// A start task as `try_spawn_and_wait` runs it: it holds the spawned server and waits for it
/// to answer, which never comes. `results` gets nothing.
pub(super) async fn start_task(
    child: tokio::process::Child,
    stops: &ServerStops,
) -> tokio::task::JoinHandle<()> {
    let (held_tx, held_rx) = oneshot::channel();
    let stops = stops.clone();
    let task = tokio::spawn(async move {
        let _child = StartedChild::new(child, stops);
        let _ = held_tx.send(());
        std::future::pending::<()>().await;
    });
    held_rx.await.expect("the start task holds the server");
    task
}

fn collect() -> (Arc<Mutex<Vec<String>>>, EmitServer) {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let out = seen.clone();
    let emit: EmitServer = Arc::new(move |ev: ServerEvent| {
        out.lock().unwrap().push(format!("{ev:?}"));
    });
    (seen, emit)
}

/// X-171 (live sweep SW-J): the person starts the local server and cancels at once. The
/// worker's Cancel step ends the start: its task stops, and the launcher and the server under
/// it stop. The step is the same with and without a working connection (`LocalWait::keep`
/// does not change it).
#[tokio::test]
async fn connfix7_x171_cancel_stops_the_start_and_its_server_tree() {
    let stops = ServerStops::default();
    let (child, tree) = spawn_tree(Launcher::QuitsOnEof);
    let (_tx, mut results) = tokio_mpsc::unbounded_channel::<LocalStartResult>();
    let mut task = Some(start_task(child, &stops).await);
    let mut running = Some(1);

    end_local_start(&mut task, &mut running, &mut results, &stops).await;

    assert!(task.is_none() && running.is_none(), "X-171: no local start runs after Cancel");
    tree.assert_gone("X-171: after Cancel of a local start").await;
    stops.idle().await;
}

/// X-171: the server answered, and its result waits in the worker's queue, when the person
/// cancels. That server stops too, with its tree.
#[tokio::test]
async fn connfix7_x171_cancel_stops_a_server_that_already_answered() {
    let stops = ServerStops::default();
    let (child, tree) = spawn_tree(Launcher::QuitsOnEof);
    let (tx, mut results) = tokio_mpsc::unbounded_channel::<LocalStartResult>();
    tx.send((
        1,
        Ok(SpawnedServer {
            child,
            url: "http://127.0.0.1:39877".into(),
            token: "tok-local".into(),
            app_owned: false,
        }),
    ))
    .expect("the result waits");
    let mut task = None;
    let mut running = Some(1);

    end_local_start(&mut task, &mut running, &mut results, &stops).await;

    assert!(results.try_recv().is_err(), "the result is taken");
    tree.assert_gone("X-171: a server that answered before Cancel").await;
    stops.idle().await;
}

/// Why CONN-FIX-4's X-171 test passed while the live case failed (part 2): its stand-in was one
/// process. A launcher that does not quit when its input ends is killed after the grace time,
/// and the server under it must die with it: a launcher killed alone leaves its server, which
/// holds the port and the data folder.
#[tokio::test]
async fn connfix7_x171_stop_after_grace_kills_the_whole_tree() {
    let (child, tree) = spawn_tree(Launcher::Stubborn);
    shutdown_managed_child(child).await;
    assert_eq!(
        tree.runs(),
        Vec::<u32>::new(),
        "X-171: the stop ends the launcher and its server"
    );
}

/// X-171, CONN-FIX-6 INBOX: the Cancel returns at once (the dialog is usable, the stop runs in
/// the background), and the next start in the data folder waits until the whole old tree
/// ended. A wait over the notice time shows the quiet "Stopping the previous…" notice.
#[tokio::test]
async fn connfix7_next_start_waits_for_the_tree_of_a_cancelled_start() {
    let stops = ServerStops::default();
    let (child, tree) = spawn_tree(Launcher::Stubborn);
    let (_tx, mut results) = tokio_mpsc::unbounded_channel::<LocalStartResult>();
    let mut task = Some(start_task(child, &stops).await);
    let mut running = Some(1);

    end_local_start(&mut task, &mut running, &mut results, &stops).await;
    assert_eq!(stops.running(), 1, "the Cancel does not wait for the grace time");
    assert_eq!(tree.runs(), tree.pids(), "the old tree is still in its grace time");

    let (seen, emit) = collect();
    wait_for_stops(&stops, Duration::ZERO, &emit).await;
    assert_eq!(
        tree.runs(),
        Vec::<u32>::new(),
        "the new start spawns only when no process of the old start runs"
    );
    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 1, "{seen:?}");
    assert!(seen[0].contains(STOPPING_PREVIOUS), "{seen:?}");
}

/// A replaced start (a new access switch or start after another one) waits in the same way;
/// with no stop running, the next start does not wait and shows nothing.
#[tokio::test]
async fn connfix7_replaced_start_waits_and_no_stop_shows_nothing() {
    let stops = ServerStops::default();
    let (seen, emit) = collect();
    wait_for_stops(&stops, Duration::ZERO, &emit).await;
    assert!(seen.lock().unwrap().is_empty(), "no stop runs: no notice");

    let (child, tree) = spawn_tree(Launcher::QuitsLate);
    let task = start_task(child, &stops).await;
    task.abort();
    let _ = task.await;
    assert_eq!(stops.running(), 1, "the replaced start stops in the background");

    wait_for_stops(&stops, Duration::from_secs(600), &emit).await;
    assert_eq!(tree.runs(), Vec::<u32>::new(), "the old tree ended before the next spawn");
    assert!(
        seen.lock().unwrap().is_empty(),
        "a wait under the notice time shows nothing"
    );
}

/// The app quits during a start (the worker ends): the start stops, and the worker ends only
/// after the tree of its server ended.
#[tokio::test]
async fn connfix7_worker_end_during_a_start_stops_the_tree() {
    let stops = ServerStops::default();
    let (child, tree) = spawn_tree(Launcher::QuitsOnEof);
    let task = start_task(child, &stops).await;

    stop_for_quit(vec![task], Vec::new, Vec::new(), &stops).await;

    assert_eq!(stops.running(), 0);
    assert_eq!(tree.runs(), Vec::<u32>::new(), "no process of the start stays");
}

/// The app quits during a start and its runtime ends before the stop ran: the launcher's input
/// closes, so `pi-pocket --desktop` stops its server and quits (`src/launcher/main.ts`, the
/// `--desktop` input end). This is also what happens when the app process ends.
#[test]
fn connfix7_runtime_end_during_a_start_stops_the_tree() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    let (child, tree) = rt.block_on(async { spawn_tree(Launcher::QuitsOnEof) });
    let stops = ServerStops::default();
    let task = rt.block_on(start_task(child, &stops));
    drop(task);
    drop(rt);

    for _ in 0..300 {
        if tree.runs().is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(tree.runs(), Vec::<u32>::new(), "no process of the start stays");
}
