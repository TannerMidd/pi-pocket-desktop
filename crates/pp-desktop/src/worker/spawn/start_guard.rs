use std::ops::{Deref, DerefMut};

use tokio::process::Child;

use super::launcher::shutdown_managed_child;

/// A server process that a start task spawned and has not handed to the worker yet (X-171).
/// When the task is cancelled (`JoinHandle::abort`) or ends without the server, the drop stops
/// the process: its standard input closes (a `--desktop` launcher quits), then a kill after the
/// grace time of [`shutdown_managed_child`].
pub(super) struct StartedChild(Option<Child>);

impl StartedChild {
    pub(super) fn new(child: Child) -> Self {
        Self(Some(child))
    }

    /// Hands the process on: the drop no longer stops it.
    pub(super) fn into_inner(mut self) -> Child {
        self.0.take().expect("a started child is handed on once")
    }
}

impl Deref for StartedChild {
    type Target = Child;

    fn deref(&self) -> &Child {
        self.0.as_ref().expect("a started child is handed on once")
    }
}

impl DerefMut for StartedChild {
    fn deref_mut(&mut self) -> &mut Child {
        self.0.as_mut().expect("a started child is handed on once")
    }
}

impl Drop for StartedChild {
    fn drop(&mut self) {
        let Some(mut child) = self.0.take() else {
            return;
        };
        match tokio::runtime::Handle::try_current() {
            Ok(handle) => {
                handle.spawn(shutdown_managed_child(child));
            }
            Err(_) => {
                let _ = child.start_kill();
            }
        }
    }
}
