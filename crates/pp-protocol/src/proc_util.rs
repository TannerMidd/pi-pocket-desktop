//! Child processes with no console window on Windows (PKG-WINDOWS). The release app is a Windows
//! GUI program (`windows_subsystem = "windows"`) and has no console: each console program that it
//! starts (`node.exe`, `npm.cmd`, `powershell`, `git`, `cmd`, `taskkill`) opens its own console
//! window unless it starts with `CREATE_NO_WINDOW`. The child then has a console with no window,
//! and the console programs under it share that console. On other platforms the helpers do nothing.

/// The Win32 `CREATE_NO_WINDOW` process creation flag.
pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Starts `cmd` with no console window on Windows. It does nothing on other platforms.
pub fn no_console(cmd: &mut std::process::Command) -> &mut std::process::Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// [`no_console`] for a `tokio` command.
pub fn no_console_async(cmd: &mut tokio::process::Command) -> &mut tokio::process::Command {
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    const SHELL: (&str, [&str; 2]) = ("cmd", ["/C", "exit 0"]);
    #[cfg(not(windows))]
    const SHELL: (&str, [&str; 2]) = ("sh", ["-c", "exit 0"]);

    #[test]
    fn pkgwin_no_console_child_still_runs() {
        let mut cmd = std::process::Command::new(SHELL.0);
        cmd.args(SHELL.1);
        let status = no_console(&mut cmd).status().expect("the child starts");
        assert!(status.success());
    }

    #[tokio::test]
    async fn pkgwin_no_console_async_child_still_runs() {
        let mut cmd = tokio::process::Command::new(SHELL.0);
        cmd.args(SHELL.1);
        let status = no_console_async(&mut cmd)
            .status()
            .await
            .expect("the child starts");
        assert!(status.success());
    }
}
