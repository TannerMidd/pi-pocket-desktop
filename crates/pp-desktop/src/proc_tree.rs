//! The kill of a process and every process under it (CONN-FIX-9, X-252, X-257). The stop of a
//! server launcher after its grace time (`worker::spawn::launcher`) and the managed npm install
//! (`worker::cmd_updates`) use it. A process that is killed alone leaves its children running:
//! a server that holds the port and the data folder, or an npm that writes in the managed folder.
//!
//! - Linux: the `/proc` scan with the process-tree walk of T-03 ([`is_pid_or_descendant`]).
//! - macOS and the other Unix systems: a walk with `pgrep -P`.
//! - Windows: `taskkill /T /F /PID`, while the root still runs (it finds the tree from the root).
//!
//! The list of the tree is read before the root is killed: a child whose parent ended has a new
//! parent, and no walk finds it after that.

use std::process::Stdio;
#[cfg(target_os = "linux")]
use std::time::Duration;

#[cfg(target_os = "linux")]
use pp_protocol::discovery::is_pid_or_descendant;

/// The processes under `pid`, without `pid`. An empty list on Windows, where `taskkill /T` walks
/// the tree itself.
pub(crate) fn processes_under(pid: u32) -> Vec<u32> {
    #[cfg(target_os = "linux")]
    {
        let Ok(entries) = std::fs::read_dir("/proc") else {
            return Vec::new();
        };
        entries
            .filter_map(|entry| entry.ok()?.file_name().to_str()?.parse::<u32>().ok())
            .filter(|&other| other != pid && is_pid_or_descendant(other, pid))
            .collect()
    }
    #[cfg(all(unix, not(target_os = "linux")))]
    {
        processes_under_by_pgrep(pid)
    }
    #[cfg(not(unix))]
    {
        let _ = pid;
        Vec::new()
    }
}

/// The processes under `pid` from a walk with `pgrep -P` (macOS and the Unix systems with no
/// `/proc`). Each pid shows once; the walk stops at 4096 processes. Linux tests it too.
#[cfg(all(unix, any(test, not(target_os = "linux"))))]
pub(crate) fn processes_under_by_pgrep(pid: u32) -> Vec<u32> {
    let mut found: Vec<u32> = Vec::new();
    let mut next = vec![pid];
    while let Some(parent) = next.pop() {
        let Ok(out) = std::process::Command::new("pgrep")
            .arg("-P")
            .arg(parent.to_string())
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
        else {
            break;
        };
        let children = String::from_utf8_lossy(&out.stdout)
            .split_whitespace()
            .filter_map(|word| word.parse::<u32>().ok())
            .filter(|&child| child != pid && !found.contains(&child))
            .collect::<Vec<_>>();
        for child in children {
            if found.len() >= 4096 {
                return found;
            }
            found.push(child);
            next.push(child);
        }
    }
    found
}

/// Kills `pid` and every process under it at once (SIGKILL; on Windows `taskkill /T /F`). It
/// blocks for the time of the kill command: for a `Drop`.
pub(crate) fn kill_tree_now(pid: u32) {
    #[cfg(unix)]
    {
        let mut pids = processes_under(pid);
        pids.insert(0, pid);
        let _ = std::process::Command::new("kill")
            .arg("-KILL")
            .args(pids.iter().map(u32::to_string))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    #[cfg(windows)]
    {
        let _ = taskkill_command(pid).status();
    }
}

/// Kills `child` and every process under it, and waits for `child` to end. On Linux it also
/// waits a short time until the processes under it ended.
pub(crate) async fn kill_child_tree(child: &mut tokio::process::Child) {
    #[cfg(unix)]
    {
        let tree = child.id().map(processes_under).unwrap_or_default();
        let _ = child.kill().await;
        kill_processes(&tree).await;
    }
    #[cfg(windows)]
    {
        if let Some(pid) = child.id() {
            let _ = tokio::process::Command::from(taskkill_command(pid))
                .status()
                .await;
        }
        let _ = child.kill().await;
    }
}

/// `taskkill /T /F /PID <pid>`, with no console window.
#[cfg(windows)]
fn taskkill_command(pid: u32) -> std::process::Command {
    use std::os::windows::process::CommandExt;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let mut cmd = std::process::Command::new("taskkill");
    cmd.args(["/T", "/F", "/PID"])
        .arg(pid.to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW);
    cmd
}

/// Kills the processes `pids` (SIGKILL). On Linux it waits a short time until they ended.
#[cfg(unix)]
async fn kill_processes(pids: &[u32]) {
    if pids.is_empty() {
        return;
    }
    let _ = tokio::process::Command::new("kill")
        .arg("-KILL")
        .args(pids.iter().map(u32::to_string))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .await;
    #[cfg(target_os = "linux")]
    for _ in 0..40 {
        if !pids.iter().any(|&pid| process_runs(pid)) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}

/// `true` while `pid` runs (Linux); a zombie does not run.
#[cfg(target_os = "linux")]
pub(crate) fn process_runs(pid: u32) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|stat| {
        stat.rsplit_once(')')
            .is_some_and(|(_, rest)| !rest.trim_start().starts_with(['Z', 'X']))
    })
}

/// Kills a process and every process under it when it drops, unless it was disarmed
/// (CONN-FIX-8): for a command whose task can stop or time out, such as the managed npm install.
/// It must drop before the `Child` of the process: then the root still runs, and the walk finds
/// its whole tree.
pub(crate) struct ProcessTreeGuard(Option<u32>);

impl ProcessTreeGuard {
    pub(crate) fn new(pid: Option<u32>) -> Self {
        Self(pid)
    }

    /// The process ended by itself: the drop kills nothing.
    pub(crate) fn disarm(&mut self) {
        self.0 = None;
    }
}

impl Drop for ProcessTreeGuard {
    fn drop(&mut self) {
        if let Some(pid) = self.0.take() {
            kill_tree_now(pid);
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use std::path::PathBuf;
    use std::time::Duration;

    use super::{
        ProcessTreeGuard, kill_child_tree, process_runs, processes_under,
        processes_under_by_pgrep,
    };

    /// A stand-in launcher with 3 processes under it: 2 children, and a grandchild under a
    /// subshell. It ignores SIGTERM and the end of its input. It writes the pids of the 3
    /// processes beside it.
    const TREE: &str = "trap '' TERM HUP INT\n\
         sleep 600 &\n\
         echo $! > \"$0.a\"\n\
         ( sleep 600 & echo $! > \"$0.c\"; wait ) &\n\
         echo $! > \"$0.b\"\n\
         touch \"$0.ready\"\n\
         wait\n";

    /// The processes of the stand-in. A drop kills each one that still runs, so that a failed
    /// test leaves nothing behind.
    struct FakeTree {
        root: u32,
        under: [u32; 3],
        dir: PathBuf,
    }

    impl FakeTree {
        fn spawn() -> (tokio::process::Child, Self) {
            let dir = std::env::temp_dir().join(format!("ppd-connfix9-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&dir).expect("temp folder");
            let path = dir.join("tree.sh");
            std::fs::write(&path, TREE).expect("write the stand-in");
            // X-164: the script runs through `sh`, not by a direct exec of a new file.
            let child = tokio::process::Command::new("sh")
                .arg(&path)
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
                .expect("the stand-in starts");
            let root = child.id().expect("the stand-in runs");
            let read = |ext: &str| {
                std::fs::read_to_string(dir.join(format!("tree.sh.{ext}")))
                    .ok()
                    .and_then(|text| text.trim().parse::<u32>().ok())
            };
            let mut tree = Self {
                root,
                under: [0; 3],
                dir: dir.clone(),
            };
            for _ in 0..500 {
                if dir.join("tree.sh.ready").exists()
                    && let (Some(a), Some(b), Some(c)) = (read("a"), read("b"), read("c"))
                {
                    tree.under = [a, b, c];
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            assert!(tree.under.iter().all(|&pid| pid != 0), "the stand-in starts 3 processes");
            (child, tree)
        }

        fn all(&self) -> [u32; 4] {
            [self.root, self.under[0], self.under[1], self.under[2]]
        }

        fn runs(&self) -> Vec<u32> {
            self.all().into_iter().filter(|&pid| process_runs(pid)).collect()
        }

        /// Fails when a process of the tree runs after a bound for a loaded machine.
        async fn assert_gone(&self, label: &str) {
            for _ in 0..300 {
                if self.runs().is_empty() {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            panic!("{label}: processes of the tree still run: {:?}", self.runs());
        }
    }

    impl Drop for FakeTree {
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

    fn sorted(mut pids: Vec<u32>) -> Vec<u32> {
        pids.sort_unstable();
        pids
    }

    /// X-252: both walks find the 3 processes under the launcher: the `/proc` walk of Linux,
    /// and the `pgrep -P` walk that macOS uses (it runs here on Linux, so it is tested). The
    /// kill of the launcher then kills the whole tree, and nothing of it runs on.
    #[tokio::test]
    async fn connfix9_x252_tree_kill_unix() {
        let (mut child, tree) = FakeTree::spawn();
        let want = sorted(tree.under.to_vec());
        assert_eq!(sorted(processes_under(tree.root)), want, "the /proc walk (Linux)");
        assert_eq!(
            sorted(processes_under_by_pgrep(tree.root)),
            want,
            "the pgrep walk (macOS)"
        );

        kill_child_tree(&mut child).await;
        tree.assert_gone("X-252: the tree kill").await;
    }

    /// The guard kills the whole tree when it drops, and nothing when it was disarmed.
    #[tokio::test]
    async fn connfix9_x252_tree_guard_kills_the_tree_on_drop() {
        let (child, tree) = FakeTree::spawn();
        let mut kept = ProcessTreeGuard::new(child.id());
        kept.disarm();
        drop(kept);
        assert_eq!(tree.runs().len(), 4, "a disarmed guard kills nothing");

        drop(ProcessTreeGuard::new(child.id()));
        tree.assert_gone("X-252: the guard").await;
        drop(child);
    }
}
