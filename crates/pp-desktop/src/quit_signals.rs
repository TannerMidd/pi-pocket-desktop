//! The quit on a stop signal (CONN-FIX-8, a finding of CONN-FIX-7b). On Unix, `SIGTERM` and
//! `SIGINT` quit the app as the Quit command does, so the bounded quit cleanup stops the servers
//! that this app started. The web's desktop apps do the same (`docs/desktop-app.md`: "Quit, a
//! logout, and a `SIGTERM` close the launcher's input"). A second signal ends the app at once.

/// Watches for `SIGTERM` and `SIGINT` on a thread of its own. The first signal calls `on_quit`;
/// the next one calls `on_force` with the exit code of that signal (128 + its number). The
/// signals are caught from the time that this function returns.
#[cfg(unix)]
pub(crate) fn quit_on_stop_signals<Q, F>(on_quit: Q, on_force: F) -> std::io::Result<()>
where
    Q: Fn() + Send + 'static,
    F: Fn(i32) + Send + 'static,
{
    use tokio::signal::unix::{SignalKind, signal};

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_io()
        .build()?;
    let (mut term, mut int) = {
        let _entered = rt.enter();
        (signal(SignalKind::terminate())?, signal(SignalKind::interrupt())?)
    };
    std::thread::Builder::new()
        .name("quit-signals".into())
        .spawn(move || {
            rt.block_on(async move {
                let mut quitting = false;
                loop {
                    let number = tokio::select! {
                        Some(()) = term.recv() => 15,
                        Some(()) = int.recv() => 2,
                        else => return,
                    };
                    if quitting {
                        on_force(128 + number);
                        return;
                    }
                    quitting = true;
                    on_quit();
                }
            });
        })?;
    Ok(())
}

#[cfg(all(test, unix))]
mod tests {
    use std::io::{BufRead, BufReader};
    use std::process::{Command, Stdio};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use super::quit_on_stop_signals;

    const CHILD_ENV: &str = "PPD_CONNFIX8_SIGNAL_CHILD";
    const TEST_NAME: &str = "quit_signals::tests::connfix8_sigterm_quits_through_the_quit_path";

    /// The part that runs in a child process: it catches the signals and reports each step on
    /// its output. The second signal ends it with the code of the signal.
    fn signal_child() -> ! {
        quit_on_stop_signals(
            || println!("connfix8: quit"),
            |code| {
                println!("connfix8: force {code}");
                std::process::exit(code);
            },
        )
        .expect("the signal watch starts");
        println!("connfix8: ready");
        loop {
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// The child process; a failed test does not leave it running. A kill of a child that was
    /// already waited for sends no signal.
    struct ChildGuard(Arc<Mutex<std::process::Child>>);

    impl Drop for ChildGuard {
        fn drop(&mut self) {
            let mut child = self.0.lock().unwrap_or_else(|e| e.into_inner());
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    fn send(pid: u32, signal: &str) {
        let status = Command::new("kill")
            .arg(signal)
            .arg(pid.to_string())
            .status()
            .expect("kill runs");
        assert!(status.success(), "{signal} reaches the child");
    }

    /// SIGTERM quits the app through the Quit path (`AppHandle::quit`, which runs the quit
    /// cleanup of CONN-FIX-7b) and does not end the process at once; a second SIGTERM ends it.
    /// Without the watch, the first SIGTERM ends the process with no cleanup. The test runs the
    /// watch in a child process (this test binary again), so no signal reaches the test run.
    #[test]
    fn connfix8_sigterm_quits_through_the_quit_path() {
        if std::env::var_os(CHILD_ENV).is_some() {
            signal_child();
        }
        let mut child = Command::new(std::env::current_exe().expect("the test binary"))
            .args([TEST_NAME, "--exact", "--nocapture", "--test-threads=1"])
            .env(CHILD_ENV, "1")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("the child starts");
        let pid = child.id();
        let output = child.stdout.take().expect("child output");
        let child = ChildGuard(Arc::new(Mutex::new(child)));
        // A bound for a loaded machine: a child that never reports ends, so the test fails and
        // does not hang.
        let watchdog = ChildGuard(child.0.clone());
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(120));
            drop(watchdog);
        });
        let mut lines = BufReader::new(output).lines();
        let mut next_step = || loop {
            let line = lines
                .next()
                .expect("the child reports the next step")
                .expect("child output");
            // libtest can print its own text before ours on the same line.
            if let Some((_, step)) = line.split_once("connfix8: ") {
                return step.trim().to_string();
            }
        };

        assert_eq!(next_step(), "ready");
        send(pid, "-TERM");
        assert_eq!(next_step(), "quit", "the first SIGTERM asks the quit");
        send(pid, "-TERM");
        assert_eq!(next_step(), "force 143", "the second SIGTERM ends the app");
        let status = child.0.lock().expect("the child").wait().expect("the child ends");
        assert_eq!(status.code(), Some(143));
    }
}
