//! Windows: the verified setup program runs silently over the installed app (UPD, WINDOWS worker).
//!
//! The app cannot replace its own `.exe` while it runs. So `apply` writes the update helper
//! (`scripts/windows/update-helper.ps1`, embedded here) into the update cache folder and starts it
//! with Windows PowerShell and no window; the app then quits. The helper waits for the app to end,
//! checks the setup file's SHA-256 again (it keeps the file open, so nobody can swap it), runs
//! `setup.exe /VERYSILENT /SUPPRESSMSGBOXES /NORESTART /SP- /DIR=<install folder> /LOG=<log>`,
//! writes the result file, and starts the app again, on success and on failure. The installer's
//! own `stop-app.ps1` stops a server that is still left. At the next start, `take_last_result`
//! reads the result. The release job's installer self-check (`scripts/package-windows.ps1`) runs
//! the same helper over an installed, running copy.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use super::{ApplyOutcome, Release, UpdateError, UpdateResult, releases_page};

/// The update helper, the same file that the release job's self-check runs.
const HELPER: &str = include_str!("../../../../scripts/windows/update-helper.ps1");
const HELPER_NAME: &str = "update-helper.ps1";
const RESULT_NAME: &str = "update-result.txt";
const LOG_NAME: &str = "update-setup.log";
const APP_EXE: &str = "pi-pocket-desktop.exe";

/// Installs `file` (the verified `pi-pocket-desktop-windows-x64-setup.exe`) over the app in `dir`.
/// `Ok(QuitForHelper)`: the helper runs and waits for this process to end. An `Err` changes
/// nothing: the app keeps running.
pub(super) fn apply(dir: &Path, file: &Path, release: &Release) -> Result<ApplyOutcome, UpdateError> {
    if !is_installer_dir(dir) {
        return Ok(ApplyOutcome::Manual {
            reason: "This copy of Pi Pocket Desktop was not installed by the setup program; download the new version."
                .to_string(),
            command: None,
            url: releases_page(release),
        });
    }
    let cache = super::cache_dir()?;
    let sha256 = super::sha256_file(file)?;
    let launch = prepare(dir, file, &cache, &sha256, &release.version, std::process::id())?;
    start_helper(&launch)?;
    Ok(ApplyOutcome::QuitForHelper)
}

/// Whether `dir` is a folder that the setup program installed: Inno Setup writes `unins000.exe`
/// and `unins000.dat` beside the app; a zip copy has neither.
pub(super) fn is_installer_dir(dir: &Path) -> bool {
    dir.join(APP_EXE).is_file()
        && dir.join("unins000.exe").is_file()
        && dir.join("unins000.dat").is_file()
}

/// The result that the update helper left in `cache` (read once, then removed). After a success
/// the setup file and the helper are removed too; after a failure the setup file stays, because
/// the repair is to run it by hand.
pub(super) fn take_last_result(cache: &Path) -> Option<UpdateResult> {
    let path = cache.join(RESULT_NAME);
    let text = std::fs::read_to_string(&path).ok()?;
    let _ = std::fs::remove_file(&path);
    let result = parse_result(&text);
    if result.ok {
        let _ = std::fs::remove_file(cache.join(HELPER_NAME));
        if let Some(setup) = setup_in(&text, cache) {
            let _ = std::fs::remove_file(setup);
        }
    }
    Some(result)
}

/// The helper's start: the program, its arguments and its environment.
#[derive(Debug, Clone, PartialEq, Eq)]
struct HelperLaunch {
    program: PathBuf,
    args: Vec<OsString>,
    env: Vec<(&'static str, OsString)>,
    cwd: PathBuf,
}

/// Writes the helper into `cache`, removes an old result, and returns how to start it.
fn prepare(
    dir: &Path,
    file: &Path,
    cache: &Path,
    sha256: &str,
    version: &str,
    pid: u32,
) -> Result<HelperLaunch, UpdateError> {
    let name = file
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if !name.ends_with("-setup.exe") || !file.is_file() {
        return Err(UpdateError::Io(format!(
            "{} is not the Windows setup program",
            file.display()
        )));
    }
    if sha256.len() != 64 || !sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(UpdateError::Checksum("the setup program has no valid SHA-256".to_string()));
    }
    let helper = cache.join(HELPER_NAME);
    std::fs::write(&helper, HELPER).map_err(|e| UpdateError::Io(e.to_string()))?;
    match std::fs::remove_file(cache.join(RESULT_NAME)) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(UpdateError::Io(e.to_string())),
    }
    let mut args: Vec<OsString> = [
        "-NoProfile",
        "-NonInteractive",
        "-ExecutionPolicy",
        "Bypass",
        "-WindowStyle",
        "Hidden",
        "-File",
    ]
    .iter()
    .map(OsString::from)
    .collect();
    args.push(helper.into_os_string());
    Ok(HelperLaunch {
        program: powershell_exe(),
        args,
        env: vec![
            ("PPD_UPDATE_SETUP", file.as_os_str().to_os_string()),
            ("PPD_UPDATE_SHA256", OsString::from(sha256.to_ascii_lowercase())),
            ("PPD_UPDATE_VERSION", OsString::from(version)),
            ("PPD_UPDATE_DIR", dir.as_os_str().to_os_string()),
            ("PPD_UPDATE_WAIT_PID", OsString::from(pid.to_string())),
            ("PPD_UPDATE_LOG", cache.join(LOG_NAME).into_os_string()),
            ("PPD_UPDATE_RESULT", cache.join(RESULT_NAME).into_os_string()),
        ],
        cwd: cache.to_path_buf(),
    })
}

/// Windows PowerShell by its full path (never a `powershell.exe` from `PATH`).
fn powershell_exe() -> PathBuf {
    let root = std::env::var_os("SystemRoot")
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| OsString::from(r"C:\Windows"));
    PathBuf::from(root)
        .join("System32")
        .join("WindowsPowerShell")
        .join("v1.0")
        .join("powershell.exe")
}

/// Starts the helper detached, with no window, outside the app's job object when Windows allows it
/// (a job that ends with the app would end the helper too).
#[cfg(windows)]
fn start_helper(launch: &HelperLaunch) -> Result<(), UpdateError> {
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};

    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
    const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
    let base = pp_protocol::proc_util::CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP;
    let command = |flags: u32| {
        let mut cmd = Command::new(&launch.program);
        cmd.args(&launch.args)
            .envs(launch.env.iter().map(|(k, v)| (*k, v)))
            .current_dir(&launch.cwd)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(flags);
        cmd
    };
    command(base | CREATE_BREAKAWAY_FROM_JOB)
        .spawn()
        .or_else(|_| command(base).spawn())
        .map(|_| ())
        .map_err(|e| UpdateError::Io(format!("the update helper did not start: {e}")))
}

#[cfg(not(windows))]
fn start_helper(launch: &HelperLaunch) -> Result<(), UpdateError> {
    let _ = (&launch.program, &launch.args, &launch.env, &launch.cwd);
    Err(UpdateError::Io("the Windows update helper runs only on Windows".to_string()))
}

/// The value of `key` in the helper's result text (`key=value` lines; a UTF-8 BOM is ignored).
fn result_value<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    text.trim_start_matches('\u{feff}').lines().find_map(|line| {
        let (k, v) = line.trim_start_matches('\u{feff}').split_once('=')?;
        (k.trim() == key).then(|| v.trim())
    })
}

/// The setup file of the result, only when it is inside `cache` (the app never removes another file).
fn setup_in(text: &str, cache: &Path) -> Option<PathBuf> {
    let setup = PathBuf::from(result_value(text, "setup")?);
    (setup.parent() == Some(cache)).then_some(setup)
}

/// The result for a person, from the helper's result text.
fn parse_result(text: &str) -> UpdateResult {
    let code = result_value(text, "exit").and_then(|v| v.parse::<i32>().ok());
    let version = result_value(text, "version").filter(|v| !v.is_empty());
    let setup = result_value(text, "setup").filter(|v| !v.is_empty());
    let log = result_value(text, "log").filter(|v| !v.is_empty()).map(PathBuf::from);
    let log_words = log
        .as_ref()
        .map(|l| format!(" The log is {}.", l.display()))
        .unwrap_or_default();
    let message = match code {
        Some(0) => match version {
            Some(v) => format!("Pi Pocket Desktop {v} is installed."),
            None => "The update is installed.".to_string(),
        },
        Some(-2) => "The update file changed after its check, so it did not run. Nothing changed. Try again."
            .to_string(),
        Some(-1) => format!(
            "Windows did not run the setup program (Smart App Control or an antivirus program can block it). Nothing changed.{}",
            setup
                .map(|s| format!(" To install the update by hand, run {s}."))
                .unwrap_or_default()
        ),
        Some(c @ (4 | 6)) => format!(
            "The update stopped while it copied files (Setup exit code {c}), so the install can be incomplete. To repair it, run {} by hand.{log_words}",
            setup.unwrap_or("the setup program from the release page")
        ),
        Some(c) => format!(
            "The update did not install (Setup exit code {c}). Nothing changed: the old version runs.{log_words}"
        ),
        None => format!("The update did not report a result.{log_words}"),
    };
    UpdateResult {
        ok: code == Some(0),
        message,
        log,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ppd-updwin-{tag}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("temp folder");
        dir
    }

    fn touch(path: &Path) {
        std::fs::write(path, b"x").expect("write");
    }

    fn sha() -> String {
        "a".repeat(64)
    }

    #[test]
    fn updwin_installer_dir_needs_the_app_and_both_uninstaller_files() {
        let dir = temp_dir("kind");
        touch(&dir.join(APP_EXE));
        assert!(!is_installer_dir(&dir), "a zip copy is not an installer copy");
        touch(&dir.join("unins000.exe"));
        assert!(!is_installer_dir(&dir), "unins000.dat is missing");
        touch(&dir.join("unins000.dat"));
        assert!(is_installer_dir(&dir));
        std::fs::remove_file(dir.join(APP_EXE)).expect("remove");
        assert!(!is_installer_dir(&dir), "no app in the folder");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn updwin_prepare_writes_the_helper_and_passes_every_value_in_the_environment() {
        let cache = temp_dir("cache");
        let dir = PathBuf::from(r"C:\Users\Jo O'Brien\AppData\Local\Programs\Pi Pocket Desktop");
        let setup = cache.join("pi-pocket-desktop-windows-x64-setup.exe");
        touch(&setup);
        touch(&cache.join(RESULT_NAME));
        let sha = &sha();
        let launch = prepare(&dir, &setup, &cache, sha, "0.1.0-alpha.2", 4242).expect("prepare");

        assert_eq!(std::fs::read_to_string(cache.join(HELPER_NAME)).expect("helper"), HELPER);
        assert!(!cache.join(RESULT_NAME).exists(), "an old result must not survive a new run");
        assert!(launch.program.ends_with("powershell.exe"));
        assert!(launch.program.is_absolute() || cfg!(not(windows)));
        let args: Vec<String> = launch.args.iter().map(|a| a.to_string_lossy().into_owned()).collect();
        assert_eq!(&args[..7], ["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-WindowStyle", "Hidden", "-File"]);
        assert_eq!(PathBuf::from(&args[7]), cache.join(HELPER_NAME));
        assert_eq!(args.len(), 8, "paths go in the environment, never in arguments: {args:?}");
        let env = |k: &str| {
            launch
                .env
                .iter()
                .find(|(key, _)| *key == k)
                .map(|(_, v)| v.to_string_lossy().into_owned())
                .unwrap_or_else(|| panic!("{k} not set"))
        };
        assert_eq!(env("PPD_UPDATE_SETUP"), setup.to_string_lossy());
        assert_eq!(env("PPD_UPDATE_SHA256"), *sha);
        assert_eq!(env("PPD_UPDATE_VERSION"), "0.1.0-alpha.2");
        assert_eq!(env("PPD_UPDATE_DIR"), dir.to_string_lossy());
        assert_eq!(env("PPD_UPDATE_WAIT_PID"), "4242");
        assert_eq!(PathBuf::from(env("PPD_UPDATE_LOG")), cache.join(LOG_NAME));
        assert_eq!(PathBuf::from(env("PPD_UPDATE_RESULT")), cache.join(RESULT_NAME));
        assert_eq!(launch.cwd, cache, "the helper never runs with its folder in the install folder");
        let _ = std::fs::remove_dir_all(&cache);
    }

    #[test]
    fn updwin_prepare_refuses_a_wrong_file_or_hash_and_writes_nothing() {
        let cache = temp_dir("refuse");
        let dir = PathBuf::from(r"C:\x");
        let zip = cache.join("pi-pocket-desktop-windows-x64.zip");
        touch(&zip);
        assert!(prepare(&dir, &zip, &cache, &sha(), "1.0.0", 1).is_err());
        let setup = cache.join("pi-pocket-desktop-windows-x64-setup.exe");
        assert!(prepare(&dir, &setup, &cache, &sha(), "1.0.0", 1).is_err(), "a missing file");
        touch(&setup);
        assert!(prepare(&dir, &setup, &cache, "abc", "1.0.0", 1).is_err(), "a short hash");
        assert!(prepare(&dir, &setup, &cache, &format!("{}zz", &sha()[..62]), "1.0.0", 1).is_err());
        assert!(!cache.join(HELPER_NAME).exists(), "a refusal writes no helper");
        let _ = std::fs::remove_dir_all(&cache);
    }

    #[test]
    fn updwin_helper_checks_the_hash_and_runs_setup_silently_over_the_folder() {
        for part in [
            "PPD_UPDATE_SHA256",
            "[System.IO.FileShare]::Read",
            "SHA256]::Create()",
            "if ($actual -ne $expected)",
            "\"/VERYSILENT\", \"/SUPPRESSMSGBOXES\", \"/NORESTART\", \"/SP-\", \"/DIR=`\"$dir`\"\", \"/LOG=`\"$log`\"\"",
            "Wait-Process -Timeout 60",
            "\"exit=$code\"",
            "Start-Process -FilePath $exe -WorkingDirectory $env:USERPROFILE",
        ] {
            assert!(HELPER.contains(part), "update-helper.ps1 lost: {part}");
        }
        let check = HELPER.find("if ($actual -ne $expected)").expect("check");
        let run = HELPER.find("Start-Process -FilePath $setup").expect("run");
        assert!(check < run, "the hash check must come before Setup runs");
    }

    #[test]
    fn updwin_results_say_what_happened_and_how_to_repair() {
        let ok = parse_result("\u{feff}exit=0\r\nversion=0.1.0-alpha.2\r\nsetup=C:\\c\\s-setup.exe\r\nlog=C:\\c\\update-setup.log\r\n");
        assert!(ok.ok);
        assert_eq!(ok.message, "Pi Pocket Desktop 0.1.0-alpha.2 is installed.");
        assert_eq!(ok.log, Some(PathBuf::from(r"C:\c\update-setup.log")));

        for code in [4, 6] {
            let half = parse_result(&format!("exit={code}\nversion=1\nsetup=C:\\c\\x-setup.exe\nlog=C:\\c\\l.log\n"));
            assert!(!half.ok);
            assert!(half.message.contains(r"run C:\c\x-setup.exe by hand"), "{}", half.message);
            assert!(half.message.contains("incomplete"), "{}", half.message);
        }
        let before = parse_result("exit=7\nsetup=C:\\c\\x-setup.exe\nlog=C:\\c\\l.log\n");
        assert!(!before.ok);
        assert!(before.message.contains("Nothing changed"), "{}", before.message);
        assert!(before.message.contains(r"C:\c\l.log"), "{}", before.message);
        let swapped = parse_result("exit=-2\n");
        assert!(!swapped.ok && swapped.message.contains("changed after its check"));
        let blocked = parse_result("exit=-1\nsetup=C:\\c\\x-setup.exe\n");
        assert!(!blocked.ok && blocked.message.contains(r"run C:\c\x-setup.exe"));
        assert!(!parse_result("garbage").ok);
    }

    #[test]
    fn updwin_take_last_result_reads_once_and_cleans_up_only_after_a_success() {
        let cache = temp_dir("take");
        assert_eq!(take_last_result(&cache), None);

        let setup = cache.join("pi-pocket-desktop-windows-x64-setup.exe");
        touch(&setup);
        touch(&cache.join(HELPER_NAME));
        std::fs::write(
            cache.join(RESULT_NAME),
            format!("exit=4\nsetup={}\nlog=x\n", setup.display()),
        )
        .expect("write");
        let failed = take_last_result(&cache).expect("a result");
        assert!(!failed.ok);
        assert!(setup.exists(), "the repair needs the setup file");
        assert_eq!(take_last_result(&cache), None, "a result shows once");

        let outside = temp_dir("outside").join("other-setup.exe");
        touch(&outside);
        std::fs::write(
            cache.join(RESULT_NAME),
            format!("exit=0\nsetup={}\n", outside.display()),
        )
        .expect("write");
        assert!(take_last_result(&cache).expect("a result").ok);
        assert!(outside.exists(), "a file outside the cache folder is never removed");

        std::fs::write(cache.join(RESULT_NAME), format!("exit=0\nsetup={}\n", setup.display()))
            .expect("write");
        assert!(take_last_result(&cache).expect("a result").ok);
        assert!(!setup.exists() && !cache.join(HELPER_NAME).exists(), "a success cleans up");
        let _ = std::fs::remove_dir_all(&cache);
        let _ = std::fs::remove_dir_all(outside.parent().expect("parent"));
    }
}
