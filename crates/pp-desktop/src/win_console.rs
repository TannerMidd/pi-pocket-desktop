//! The parent's console for the Windows release build (PKG-WINDOWS). The release `.exe` is a GUI
//! program (`windows_subsystem = "windows"`), so Windows gives it no console: `--version` and the
//! log lines show nowhere when a person starts it from cmd or PowerShell. At start the app attaches
//! to the console of its parent when it has one and no standard handle goes to a file or a pipe.
//! A start from the Start menu or a shortcut has no parent console: nothing changes.

/// Attaches to the parent's console (Windows only; it does nothing on other platforms).
#[cfg(windows)]
pub(crate) fn attach_parent_console() {
    type Handle = *mut core::ffi::c_void;
    const ATTACH_PARENT_PROCESS: u32 = u32::MAX;
    const STD_OUTPUT_HANDLE: u32 = -11_i32 as u32;
    const STD_ERROR_HANDLE: u32 = -12_i32 as u32;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn AttachConsole(dw_process_id: u32) -> i32;
        fn GetStdHandle(n_std_handle: u32) -> Handle;
    }

    let unset = |handle: Handle| handle.is_null() || handle as isize == -1;
    // SAFETY: both functions take plain values, keep no pointer, and have no preconditions.
    // `AttachConsole` fails without effect when the parent has no console.
    unsafe {
        if unset(GetStdHandle(STD_OUTPUT_HANDLE)) && unset(GetStdHandle(STD_ERROR_HANDLE)) {
            AttachConsole(ATTACH_PARENT_PROCESS);
        }
    }
}

/// Attaches to the parent's console (Windows only; it does nothing on other platforms).
#[cfg(not(windows))]
pub(crate) fn attach_parent_console() {}

#[cfg(test)]
mod tests {
    #[test]
    fn pkgwin_attach_parent_console_returns() {
        super::attach_parent_console();
        println!("pkgwin: the standard output still works");
    }
}
