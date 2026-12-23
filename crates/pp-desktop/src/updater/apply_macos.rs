//! macOS: the verified disk image replaces the app bundle (MACOS worker).
//!
//! `mod.rs` checked the SHA-256 of the `.dmg` before this runs. Steps (design:
//! `evidence/UPD/macos-design.md`): make a hidden staging folder beside the bundle (the proof
//! that the folder is writable), attach the image read-only, verify the new app (signature,
//! bundle id, version in `Info.plist`), copy it with `ditto` into the staging folder, detach,
//! verify the copy, start only the copy 1 time (`--version`: macOS checks each new place of an
//! app, which can take minutes), then swap by 2 renames in the same folder. The old bundle
//! stays as `.<name>.old` until the new app has started once ([`finish_pending`]). Every failure
//! before the second rename leaves the installed app as it was.
//!
//! The steps use the system tools through [`Tools`], so the tests run the same code with stand-in
//! tools on any Unix; the macOS CI job runs it with the real ones.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use super::{ApplyOutcome, Release, RestartCommand, UpdateError, cache_dir, releases_page};

/// The bundle id that `scripts/package-macos.sh` writes; the new app must have it.
pub(super) const BUNDLE_ID: &str = "io.github.tannermidd.pi-pocket-desktop";
/// The app's name in the release disk image.
const APP_IN_IMAGE: &str = "Pi Pocket Desktop.app";
const EXE: &str = "pi-pocket-desktop";

const ATTACH_LIMIT: Duration = Duration::from_secs(300);
const VERIFY_LIMIT: Duration = Duration::from_secs(180);
const COPY_LIMIT: Duration = Duration::from_secs(300);
const SHORT_LIMIT: Duration = Duration::from_secs(30);
/// The first start of a new app waits for the malware scan of macOS, which can take minutes.
const FIRST_START_LIMIT: Duration = Duration::from_secs(180);

pub(super) const TRANSLOCATED: &str = "macOS runs this copy of the app from a temporary place. \
Move Pi Pocket Desktop to the Applications folder, start it from there, then update.";
pub(super) const FROM_DISK_IMAGE: &str = "The app runs from the disk image. Drag it to the Applications folder, start it from there, then update.";
pub(super) const NOT_WRITABLE: &str = "This user cannot change the folder of the app. Download the \
new disk image and drag Pi Pocket Desktop to Applications (macOS asks for an administrator password).";
pub(super) const NOT_ALLOWED: &str = "macOS did not let the app replace itself. Allow Pi Pocket \
Desktop in System Settings > Privacy & Security > App Management, or download the new disk image \
and drag the app to Applications.";

/// The detached line that waits for the app (`$1`) to end, then starts the new bundle (`$2`).
/// When `open` fails, it puts the old bundle (`$3`) back and starts that. Each outcome other than
/// a clean start is a line in the log (`$4`), with the place of the old bundle.
const RESTART_SCRIPT: &str = r#"pid=$1; app=$2; old=$3; log=$4; n=0
while kill -0 "$pid" 2>/dev/null && [ "$n" -lt 300 ]; do sleep 0.2; n=$((n+1)); done
if /usr/bin/open -n "$app"; then exit 0; fi
if rm -rf "$app" && mv "$old" "$app"; then
  echo "$(date): the new app did not start; the old app is back at $app" >> "$log"
  /usr/bin/open -n "$app"
else
  echo "$(date): the new app did not start, and putting the old app back failed; the old app is at $old" >> "$log"
fi
"#;

/// The tools the steps run; [`Tools::system`] in the app.
pub(super) struct Tools {
    pub hdiutil: PathBuf,
    pub codesign: PathBuf,
    pub plutil: PathBuf,
    pub ditto: PathBuf,
}

impl Tools {
    fn system() -> Self {
        Self {
            hdiutil: "/usr/bin/hdiutil".into(),
            codesign: "/usr/bin/codesign".into(),
            plutil: "/usr/bin/plutil".into(),
            ditto: "/usr/bin/ditto".into(),
        }
    }
}

/// Installs `file` (the verified `.dmg`) in place of the app bundle `bundle`.
pub(super) fn apply(
    bundle: &Path,
    file: &Path,
    release: &Release,
) -> Result<ApplyOutcome, UpdateError> {
    let work = cache_dir()?;
    let log = work.join("macos-restart.log");
    install(
        &Tools::system(),
        bundle,
        file,
        &release.version,
        &work,
        std::process::id(),
        &log,
    )
    .map(|step| match step {
        Step::Restart(cmd) => ApplyOutcome::RestartInto(cmd),
        Step::Manual(reason) => ApplyOutcome::Manual {
            reason: reason.to_string(),
            command: None,
            url: releases_page(release),
        },
    })
}

/// The `.app` bundle that holds the running executable `exe`, if it is ours:
/// `<X>.app/Contents/MacOS/<exe>` with our bundle id in `Contents/Info.plist`.
pub(super) fn bundle_of(exe: &Path) -> Option<PathBuf> {
    let exe = std::fs::canonicalize(exe).unwrap_or_else(|_| exe.to_path_buf());
    let macos = exe.parent()?;
    let contents = macos.parent()?;
    let bundle = contents.parent()?;
    let is_app = bundle.extension().is_some_and(|e| e == "app");
    if macos.file_name()? != "MacOS" || contents.file_name()? != "Contents" || !is_app {
        return None;
    }
    let plist = std::fs::read_to_string(contents.join("Info.plist")).ok()?;
    plist
        .contains(&format!("<string>{BUNDLE_ID}</string>"))
        .then(|| bundle.to_path_buf())
}

/// At start: removes what an earlier update left beside `bundle` once the new app runs.
pub(super) fn finish_pending(bundle: &Path) {
    if let Some((staging, old)) = side_paths(bundle) {
        let _ = std::fs::remove_dir_all(staging);
        let _ = std::fs::remove_dir_all(old);
    }
}

/// What [`install`] did.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Step {
    /// The new app is at the bundle path; the command starts it after this process ends.
    Restart(RestartCommand),
    /// Nothing changed; the reason is for the user.
    Manual(&'static str),
}

/// The numbers of a version (`0.1.0-alpha.2` gives `0.1.0`), as `CFBundleShortVersionString`.
pub(super) fn numeric_core(version: &str) -> &str {
    version.split(['-', '+']).next().unwrap_or(version)
}

/// True when `--version` printed exactly `pi-pocket-desktop <version>`.
pub(super) fn version_line_matches(output: &str, version: &str) -> bool {
    output.trim() == format!("{EXE} {version}")
}

/// A translocated app (macOS runs a quarantined app from a random read-only path).
pub(super) fn is_translocated(bundle: &Path) -> bool {
    bundle
        .components()
        .any(|c| c.as_os_str() == "AppTranslocation")
}

/// The hidden staging folder and the kept old bundle, beside `bundle`.
pub(super) fn side_paths(bundle: &Path) -> Option<(PathBuf, PathBuf)> {
    let parent = bundle.parent()?;
    let name = bundle.file_name()?.to_str()?;
    Some((
        parent.join(format!(".{name}.update")),
        parent.join(format!(".{name}.old")),
    ))
}

/// `sh -c` with the paths as arguments, never in the script text.
pub(super) fn restart_command(pid: u32, bundle: &str, old: &str, log: &str) -> RestartCommand {
    RestartCommand {
        program: PathBuf::from("/bin/sh"),
        args: [
            "-c",
            RESTART_SCRIPT,
            "pi-pocket-desktop-restart",
            &pid.to_string(),
            bundle,
            old,
            log,
        ]
        .map(str::to_string)
        .to_vec(),
    }
}

fn io(why: impl std::fmt::Display) -> UpdateError {
    UpdateError::Io(why.to_string())
}

/// `cmd.spawn()`, tried again for a short time while the file is busy (`ETXTBSY`: another thread
/// forked while it held the file open for writing, as parallel tests do).
fn spawn(cmd: &mut Command) -> std::io::Result<std::process::Child> {
    let mut tries = 0;
    loop {
        match cmd.spawn() {
            Err(e) if e.kind() == std::io::ErrorKind::ExecutableFileBusy && tries < 50 => {
                tries += 1;
                std::thread::sleep(Duration::from_millis(10));
            }
            other => return other,
        }
    }
}

/// Runs `program args` with a time limit; its standard output when it exits with 0.
fn run(program: &Path, args: &[&Path], what: &str, limit: Duration) -> Result<String, UpdateError> {
    let mut cmd = Command::new(program);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut child = spawn(&mut cmd).map_err(|e| io(format!("{what} could not run ({e})")))?;
    let deadline = Instant::now() + limit;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let mut out = String::new();
                if let Some(mut stdout) = child.stdout.take() {
                    let _ = stdout.read_to_string(&mut out);
                }
                return if status.success() {
                    Ok(out)
                } else {
                    Err(io(format!("{what} failed")))
                };
            }
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(50)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(io(format!(
                    "{what} did not finish in {} s",
                    limit.as_secs()
                )));
            }
        }
    }
}

/// The attached image: detached, and its mount folder removed, on every path out.
struct Mounted<'a> {
    tools: &'a Tools,
    point: PathBuf,
}

impl Drop for Mounted<'_> {
    fn drop(&mut self) {
        let detach = |force: bool| {
            let mut args: Vec<&Path> = vec![Path::new("detach")];
            if force {
                args.push(Path::new("-force"));
            }
            args.push(&self.point);
            run(&self.tools.hdiutil, &args, "hdiutil detach", SHORT_LIMIT)
        };
        if detach(false).is_err() {
            let _ = detach(true);
        }
        let _ = std::fs::remove_dir(&self.point);
    }
}

/// The staging folder: removed on every path out (empty after a good swap).
struct Staging(PathBuf);

impl Drop for Staging {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Checks the files of the app at `app`: signature, bundle id, version in `Info.plist`.
fn verify_app(tools: &Tools, app: &Path, version: &str) -> Result<(), UpdateError> {
    let flags = [
        Path::new("--verify"),
        Path::new("--deep"),
        Path::new("--strict"),
        app,
    ];
    run(
        &tools.codesign,
        &flags,
        "the signature check of the new app",
        VERIFY_LIMIT,
    )?;
    let plist = app.join("Contents").join("Info.plist");
    let read = |key: &str| {
        let args = [
            Path::new("-extract"),
            Path::new(key),
            Path::new("raw"),
            &plist,
        ];
        run(
            &tools.plutil,
            &args,
            "reading the new app's Info.plist",
            SHORT_LIMIT,
        )
        .map(|s| s.trim().to_string())
    };
    if read("CFBundleIdentifier")? != BUNDLE_ID {
        return Err(io(
            "the new app is not Pi Pocket Desktop (another bundle id)",
        ));
    }
    if read("CFBundleShortVersionString")? != numeric_core(version) {
        return Err(io(format!(
            "the new app's Info.plist is not version {version}"
        )));
    }
    Ok(())
}

/// Starts the app at `app` 1 time: macOS lets it run, and `--version` is right.
fn verify_start(app: &Path, version: &str) -> Result<(), UpdateError> {
    let exe = app.join("Contents").join("MacOS").join(EXE);
    let out = run(&exe, &[Path::new("--version")], "the new app", FIRST_START_LIMIT)?;
    if !version_line_matches(&out, version) {
        return Err(io(format!("the new app is not version {version}")));
    }
    Ok(())
}

/// Installs the app in the verified image `dmg` over `bundle`; `work` is the app's private cache
/// folder (the mount point), `pid` the process the restart line waits for. Nothing at `bundle`
/// changes unless every check passed; an `Err` or a `Manual` leaves it as it was.
pub(super) fn install(
    tools: &Tools,
    bundle: &Path,
    dmg: &Path,
    version: &str,
    work: &Path,
    pid: u32,
    log: &Path,
) -> Result<Step, UpdateError> {
    if is_translocated(bundle) {
        return Ok(Step::Manual(TRANSLOCATED));
    }
    let (staging_dir, old) = side_paths(bundle).ok_or_else(|| io("the app's folder is unknown"))?;
    let (Some(bundle_s), Some(old_s), Some(log_s)) = (bundle.to_str(), old.to_str(), log.to_str())
    else {
        return Err(io("the app's path is not UTF-8"));
    };
    let _ = std::fs::remove_dir_all(&staging_dir);
    if let Err(e) = std::fs::create_dir(&staging_dir) {
        use std::io::ErrorKind::{PermissionDenied, ReadOnlyFilesystem};
        return match e.kind() {
            PermissionDenied | ReadOnlyFilesystem if bundle.starts_with("/Volumes") => {
                Ok(Step::Manual(FROM_DISK_IMAGE))
            }
            PermissionDenied | ReadOnlyFilesystem => Ok(Step::Manual(NOT_WRITABLE)),
            _ => Err(io(format!("could not prepare the update ({e})"))),
        };
    }
    let staging = Staging(staging_dir);
    let staged = staging.0.join(bundle.file_name().unwrap_or_default());

    let point = work.join(format!("mnt-{pid}"));
    let _ = std::fs::remove_dir(&point);
    std::fs::create_dir_all(&point).map_err(io)?;
    let attach = [
        Path::new("attach"),
        Path::new("-nobrowse"),
        Path::new("-readonly"),
        Path::new("-noautoopen"),
        Path::new("-mountpoint"),
        &point,
        dmg,
    ];
    if let Err(e) = run(
        &tools.hdiutil,
        &attach,
        "opening the disk image",
        ATTACH_LIMIT,
    ) {
        let _ = std::fs::remove_dir(&point);
        return Err(e);
    }
    let mounted = Mounted { tools, point };
    let new_app = mounted.point.join(APP_IN_IMAGE);
    if !new_app.join("Contents").join("Info.plist").is_file() {
        return Err(io("the disk image has no Pi Pocket Desktop app"));
    }
    verify_app(tools, &new_app, version)?;
    run(
        &tools.ditto,
        &[&new_app, &staged],
        "copying the new app",
        COPY_LIMIT,
    )?;
    drop(mounted);
    verify_app(tools, &staged, version)?;
    // Only the copy: the first start can take minutes, and each new place is a first start.
    verify_start(&staged, version)?;

    if old.exists() {
        std::fs::remove_dir_all(&old).map_err(|e| {
            io(format!(
                "could not remove the copy of an earlier update ({e})"
            ))
        })?;
    }
    if let Err(e) = std::fs::rename(bundle, &old) {
        return match e.kind() {
            std::io::ErrorKind::PermissionDenied => Ok(Step::Manual(NOT_ALLOWED)),
            _ => Err(io(format!("could not replace the app ({e})"))),
        };
    }
    if let Err(e) = std::fs::rename(&staged, bundle) {
        return Err(match std::fs::rename(&old, bundle) {
            Ok(()) => io(format!(
                "could not replace the app ({e}); the installed app is unchanged"
            )),
            Err(back) => io(format!(
                "could not replace the app ({e}), and putting it back failed ({back}); the old app is at {old_s}"
            )),
        });
    }
    drop(staging);
    // The image is spent; after a refusal it stays in the cache for another try.
    let _ = std::fs::remove_file(dmg);
    Ok(Step::Restart(restart_command(pid, bundle_s, old_s, log_s)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numeric_core_and_version_line() {
        assert_eq!(numeric_core("0.1.0-alpha.2"), "0.1.0");
        assert_eq!(numeric_core("1.2.3"), "1.2.3");
        assert_eq!(numeric_core("1.2.3+build.5"), "1.2.3");
        assert!(version_line_matches(
            "pi-pocket-desktop 0.1.0-alpha.2\n",
            "0.1.0-alpha.2"
        ));
        assert!(!version_line_matches(
            "pi-pocket-desktop 0.1.0-alpha.1\n",
            "0.1.0-alpha.2"
        ));
        assert!(!version_line_matches(
            "pi-pocket-desktop 0.1.0-alpha.2 extra",
            "0.1.0-alpha.2"
        ));
        assert!(!version_line_matches("", "0.1.0"));
    }

    #[test]
    fn translocated_paths_and_side_names() {
        let moved = "/private/var/folders/x/T/AppTranslocation/1A2B/d/Pi Pocket Desktop.app";
        assert!(is_translocated(Path::new(moved)));
        assert!(!is_translocated(Path::new(
            "/Applications/Pi Pocket Desktop.app"
        )));
        assert!(!is_translocated(Path::new(
            "/Applications/AppTranslocationX/Pi.app"
        )));
        let (staging, old) = side_paths(Path::new("/Applications/Pi Pocket.app")).unwrap();
        assert_eq!(staging, Path::new("/Applications/.Pi Pocket.app.update"));
        assert_eq!(old, Path::new("/Applications/.Pi Pocket.app.old"));
        assert!(side_paths(Path::new("/")).is_none());
    }

    #[test]
    fn the_restart_line_takes_every_path_as_an_argument() {
        let app = "/Applications/Pi \"Pocket\" $(x).app";
        let cmd = restart_command(42, app, "/Applications/.old", "/c/log");
        assert_eq!(cmd.program, Path::new("/bin/sh"));
        assert_eq!(cmd.args[0], "-c");
        assert_eq!(cmd.args[1], RESTART_SCRIPT);
        assert!(!cmd.args[1].contains("Applications"));
        assert_eq!(&cmd.args[3..], ["42", app, "/Applications/.old", "/c/log"]);
        assert!(RESTART_SCRIPT.contains("open -n \"$app\""));
        assert!(RESTART_SCRIPT.contains("the old app is at $old"));
    }

    #[test]
    fn bundle_of_needs_the_app_layout_and_our_id() {
        let root = scratch("bundle-of");
        let exe = make_app(&root.join("Pi Pocket Desktop.app"), "0.1.0", BUNDLE_ID);
        assert_eq!(
            bundle_of(&exe),
            Some(std::fs::canonicalize(root.join("Pi Pocket Desktop.app")).unwrap())
        );
        let other = make_app(&root.join("Other.app"), "0.1.0", "com.example.other");
        assert_eq!(bundle_of(&other), None);
        let loose = root.join("loose").join(EXE);
        std::fs::create_dir_all(loose.parent().unwrap()).unwrap();
        std::fs::write(&loose, "x").unwrap();
        assert_eq!(bundle_of(&loose), None);
        let _ = std::fs::remove_dir_all(root);
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "ppd-upd-macos-{name}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A stand-in app: an XML `Info.plist` and an executable that prints its `--version`.
    fn make_app(app: &Path, version: &str, id: &str) -> PathBuf {
        let macos = app.join("Contents").join("MacOS");
        std::fs::create_dir_all(&macos).unwrap();
        let plist = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<plist version=\"1.0\">\n<dict>\n\
             \t<key>CFBundleExecutable</key>\n\t<string>{EXE}</string>\n\
             \t<key>CFBundleIdentifier</key>\n\t<string>{id}</string>\n\
             \t<key>CFBundleShortVersionString</key>\n\t<string>{}</string>\n</dict>\n</plist>\n",
            numeric_core(version)
        );
        std::fs::write(app.join("Contents").join("Info.plist"), plist).unwrap();
        let exe = macos.join(EXE);
        std::fs::write(&exe, format!("#!/bin/sh\necho '{EXE} {version}'\n")).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        exe
    }

    #[cfg(unix)]
    mod swap {
        //! The whole install with stand-in tools (any Unix): `hdiutil attach` copies a folder
        //! "image" to the mount point, `codesign` fails when `Contents/BROKEN` exists, `plutil`
        //! reads the XML, `ditto` is `cp -R`. The macOS-only tests below use the real tools.

        use super::*;
        use std::os::unix::fs::PermissionsExt;

        struct Rig {
            root: PathBuf,
            tools: Tools,
            apps: PathBuf,
            bundle: PathBuf,
            image: PathBuf,
            work: PathBuf,
        }

        fn script(path: &Path, body: &str) -> PathBuf {
            std::fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
            path.to_path_buf()
        }

        fn rig(name: &str) -> Rig {
            let root = scratch(name);
            let bin = root.join("bin");
            std::fs::create_dir_all(&bin).unwrap();
            let log = root.join("tools.log");
            let l = log.display();
            let tools = Tools {
                hdiutil: script(
                    &bin.join("hdiutil"),
                    &format!(
                        "echo \"$1\" >> '{l}'\ncase \"$1\" in\n\
                         attach) for a; do last=$a; done; mp=''; prev=''\n\
                           for a; do [ \"$prev\" = -mountpoint ] && mp=$a; prev=$a; done\n\
                           cp -R \"$last/.\" \"$mp/\" ;;\n\
                         detach) for a; do last=$a; done; rm -rf \"$last\"/* ;;\nesac"
                    ),
                ),
                codesign: script(
                    &bin.join("codesign"),
                    "for a; do last=$a; done; [ ! -e \"$last/Contents/BROKEN\" ]",
                ),
                plutil: script(
                    &bin.join("plutil"),
                    "awk -v k=\"<key>$2</key>\" 'f { gsub(/.*<string>|<\\/string>.*/, \"\"); print; exit } index($0, k) { f = 1 }' \"$4\"",
                ),
                ditto: script(&bin.join("ditto"), "cp -R \"$1\" \"$2\""),
            };
            let apps = root.join("Applications");
            let bundle = apps.join("Pi Pocket Desktop.app");
            make_app(&bundle, "0.1.0-alpha.1", BUNDLE_ID);
            let image = root.join("image");
            make_app(&image.join(APP_IN_IMAGE), "0.1.0-alpha.2", BUNDLE_ID);
            let work = root.join("cache");
            std::fs::create_dir_all(&work).unwrap();
            Rig {
                root,
                tools,
                apps,
                bundle,
                image,
                work,
            }
        }

        impl Rig {
            fn install(&self) -> Result<Step, UpdateError> {
                install(
                    &self.tools,
                    &self.bundle,
                    &self.image,
                    "0.1.0-alpha.2",
                    &self.work,
                    4242,
                    &self.work.join("macos-restart.log"),
                )
            }

            fn installed_version(&self) -> String {
                let exe = self.bundle.join("Contents").join("MacOS").join(EXE);
                let child = spawn(Command::new(exe).arg("--version").stdout(Stdio::piped()));
                let out = child.unwrap().wait_with_output().unwrap();
                String::from_utf8_lossy(&out.stdout).trim().to_string()
            }

            /// The installed app is the old one, nothing is left beside it, the image is detached.
            fn assert_untouched(&self) {
                assert_eq!(self.installed_version(), "pi-pocket-desktop 0.1.0-alpha.1");
                let mut names: Vec<_> = std::fs::read_dir(&self.apps)
                    .unwrap()
                    .map(|e| e.unwrap().file_name().into_string().unwrap())
                    .collect();
                names.sort();
                assert_eq!(names, ["Pi Pocket Desktop.app"]);
                assert!(
                    !self.work.join("mnt-4242").exists(),
                    "the image must be detached"
                );
            }
        }

        impl Drop for Rig {
            fn drop(&mut self) {
                let _ =
                    std::fs::set_permissions(&self.apps, std::fs::Permissions::from_mode(0o755));
                let _ = std::fs::remove_dir_all(&self.root);
            }
        }

        #[test]
        fn a_good_image_swaps_the_app_and_keeps_the_old_one() {
            let r = rig("good");
            let Ok(Step::Restart(cmd)) = r.install() else {
                panic!("expected a restart")
            };
            assert_eq!(r.installed_version(), "pi-pocket-desktop 0.1.0-alpha.2");
            let old = r.apps.join(".Pi Pocket Desktop.app.old");
            assert!(old.join("Contents").join("Info.plist").is_file());
            assert!(!r.apps.join(".Pi Pocket Desktop.app.update").exists());
            assert!(
                !r.work.join("mnt-4242").exists(),
                "the image must be detached"
            );
            assert_eq!(cmd.args[3], "4242");
            assert_eq!(cmd.args[4], r.bundle.to_str().unwrap());
            assert_eq!(cmd.args[5], old.to_str().unwrap());

            finish_pending(&r.bundle);
            assert!(!old.exists());
            assert_eq!(r.installed_version(), "pi-pocket-desktop 0.1.0-alpha.2");
        }

        #[test]
        fn a_second_update_replaces_the_kept_old_bundle() {
            let r = rig("again");
            let stale = r.apps.join(".Pi Pocket Desktop.app.old");
            std::fs::create_dir_all(stale.join("stale")).unwrap();
            assert!(matches!(r.install(), Ok(Step::Restart(_))));
            assert!(!stale.join("stale").exists());
            assert!(stale.join("Contents").is_dir());
        }

        #[test]
        fn a_wrong_bundle_id_is_refused() {
            let r = rig("wrong-id");
            make_app(
                &r.image.join(APP_IN_IMAGE),
                "0.1.0-alpha.2",
                "com.example.evil",
            );
            assert!(matches!(r.install(), Err(UpdateError::Io(m)) if m.contains("bundle id")));
            r.assert_untouched();
        }

        #[test]
        fn a_wrong_version_is_refused() {
            let r = rig("wrong-version");
            make_app(&r.image.join(APP_IN_IMAGE), "0.1.0-alpha.3", BUNDLE_ID);
            assert!(matches!(r.install(), Err(UpdateError::Io(m)) if m.contains("not version")));
            r.assert_untouched();
        }

        #[test]
        fn a_broken_signature_is_refused() {
            let r = rig("broken-sig");
            std::fs::write(
                r.image.join(APP_IN_IMAGE).join("Contents").join("BROKEN"),
                "",
            )
            .unwrap();
            assert!(matches!(r.install(), Err(UpdateError::Io(m)) if m.contains("signature")));
            r.assert_untouched();
        }

        #[test]
        fn an_image_without_the_app_is_refused() {
            let r = rig("no-app");
            std::fs::remove_dir_all(r.image.join(APP_IN_IMAGE)).unwrap();
            assert!(matches!(r.install(), Err(UpdateError::Io(m)) if m.contains("no Pi Pocket")));
            r.assert_untouched();
        }

        #[test]
        fn a_copy_that_breaks_is_refused() {
            let r = rig("bad-copy");
            script(
                &r.tools.ditto,
                "cp -R \"$1\" \"$2\" && touch \"$2/Contents/BROKEN\"",
            );
            let refused = r.install();
            assert!(
                matches!(&refused, Err(UpdateError::Io(m)) if m.contains("signature")),
                "{refused:?}"
            );
            r.assert_untouched();
        }

        #[test]
        fn a_failed_second_rename_puts_the_old_app_back() {
            // The staged copy removes itself at its last check, so the second rename fails.
            let r = rig("second-rename");
            let exe = r
                .image
                .join(APP_IN_IMAGE)
                .join("Contents")
                .join("MacOS")
                .join(EXE);
            script(
                &exe,
                "echo 'pi-pocket-desktop 0.1.0-alpha.2'\ncase \"$0\" in *.update/*) rm -rf \"${0%/Contents/MacOS/*}\" ;; esac",
            );
            assert!(matches!(r.install(), Err(UpdateError::Io(m)) if m.contains("unchanged")));
            r.assert_untouched();
        }

        #[test]
        fn a_failed_attach_leaves_everything() {
            let r = rig("attach-fails");
            script(&r.tools.hdiutil, "exit 1");
            assert!(r.install().is_err());
            r.assert_untouched();
        }

        #[test]
        fn a_folder_that_is_not_writable_gives_manual() {
            let r = rig("read-only");
            std::fs::set_permissions(&r.apps, std::fs::Permissions::from_mode(0o555)).unwrap();
            if std::fs::create_dir(r.apps.join("probe")).is_ok() {
                return; // root ignores the mode: nothing to prove here.
            }
            assert_eq!(r.install().unwrap(), Step::Manual(NOT_WRITABLE));
            std::fs::set_permissions(&r.apps, std::fs::Permissions::from_mode(0o755)).unwrap();
            r.assert_untouched();
        }

        #[test]
        fn a_translocated_app_gives_manual_and_changes_nothing() {
            let r = rig("translocated");
            let moved = r
                .root
                .join("AppTranslocation")
                .join("d")
                .join("Pi Pocket Desktop.app");
            let result = install(
                &r.tools,
                &moved,
                &r.image,
                "0.1.0-alpha.2",
                &r.work,
                1,
                Path::new("/l"),
            );
            assert_eq!(result.unwrap(), Step::Manual(TRANSLOCATED));
            r.assert_untouched();
        }

        /// Runs the restart line at once (a PID that does not exist). Off macOS there is no
        /// `/usr/bin/open`, so it takes the path of a failed start.
        #[cfg(not(target_os = "macos"))]
        fn run_restart(r: &Rig, cmd: &RestartCommand) -> String {
            let mut args = cmd.args.clone();
            args[3] = "999999999".into();
            let status = Command::new(&cmd.program).args(&args).status().unwrap();
            let _ = status;
            std::fs::read_to_string(r.work.join("macos-restart.log")).unwrap_or_default()
        }

        #[cfg(not(target_os = "macos"))]
        #[test]
        fn a_failed_start_puts_the_old_app_back() {
            let r = rig("restore");
            let Ok(Step::Restart(cmd)) = r.install() else {
                panic!("expected a restart")
            };
            let log = run_restart(&r, &cmd);
            assert!(log.contains("the old app is back at"), "{log}");
            assert_eq!(r.installed_version(), "pi-pocket-desktop 0.1.0-alpha.1");
            assert!(!r.apps.join(".Pi Pocket Desktop.app.old").exists());
        }

        #[cfg(not(target_os = "macos"))]
        #[test]
        fn a_failed_restore_says_where_the_old_app_is() {
            let r = rig("restore-fails");
            let Ok(Step::Restart(cmd)) = r.install() else {
                panic!("expected a restart")
            };
            let old = r.apps.join(".Pi Pocket Desktop.app.old");
            std::fs::rename(&old, r.root.join("elsewhere")).unwrap();
            let log = run_restart(&r, &cmd);
            assert!(
                log.contains(&format!("the old app is at {}", old.display())),
                "{log}"
            );
        }
    }

    #[cfg(target_os = "macos")]
    mod real_tools {
        //! The same install with the real `hdiutil`, `codesign`, `plutil` and `ditto` (macOS CI).

        use super::*;

        fn sh(cmd: &str, args: &[&Path]) {
            let ok = Command::new(cmd)
                .args(args)
                .status()
                .map(|s| s.success())
                .unwrap_or(false);
            assert!(ok, "{cmd} {args:?} failed");
        }

        #[test]
        fn a_signed_image_swaps_the_app_and_a_changed_one_is_refused() {
            let root = scratch("real");
            let apps = root.join("Applications");
            let bundle = apps.join("Pi Pocket Desktop.app");
            make_app(&bundle, "0.1.0-alpha.1", BUNDLE_ID);
            let src = root.join("src");
            let new_app = src.join(APP_IN_IMAGE);
            make_app(&new_app, "0.1.0-alpha.2", BUNDLE_ID);
            let sign = [
                Path::new("--force"),
                Path::new("--sign"),
                Path::new("-"),
                &new_app,
            ];
            sh("/usr/bin/codesign", &sign);
            let dmg = root.join("new.dmg");
            let create = [
                Path::new("create"),
                Path::new("-srcfolder"),
                &src,
                Path::new("-format"),
                Path::new("UDZO"),
                &dmg,
            ];
            sh("/usr/bin/hdiutil", &create);
            let work = root.join("cache");
            std::fs::create_dir_all(&work).unwrap();
            let log = work.join("log");
            let tools = Tools::system();

            // A file changed after signing: refused, nothing changes, the image is detached.
            let bad_src = root.join("bad");
            sh("/usr/bin/ditto", &[&src, &bad_src]);
            std::fs::write(
                bad_src
                    .join(APP_IN_IMAGE)
                    .join("Contents")
                    .join("MacOS")
                    .join(EXE),
                "#!/bin/sh\necho 'pi-pocket-desktop 0.1.0-alpha.2'\n# changed\n",
            )
            .unwrap();
            let bad = root.join("bad.dmg");
            sh(
                "/usr/bin/hdiutil",
                &[
                    Path::new("create"),
                    Path::new("-srcfolder"),
                    &bad_src,
                    Path::new("-format"),
                    Path::new("UDZO"),
                    &bad,
                ],
            );
            assert!(install(&tools, &bundle, &bad, "0.1.0-alpha.2", &work, 7, &log).is_err());
            assert!(!apps.join(".Pi Pocket Desktop.app.old").exists());
            assert!(!work.join("mnt-7").exists());

            let step = install(&tools, &bundle, &dmg, "0.1.0-alpha.2", &work, 7, &log).unwrap();
            assert!(matches!(step, Step::Restart(_)));
            let out = Command::new(bundle.join("Contents/MacOS").join(EXE))
                .arg("--version")
                .output()
                .unwrap();
            assert_eq!(
                String::from_utf8_lossy(&out.stdout).trim(),
                "pi-pocket-desktop 0.1.0-alpha.2"
            );
            sh(
                "/usr/bin/codesign",
                &[
                    Path::new("--verify"),
                    Path::new("--deep"),
                    Path::new("--strict"),
                    &bundle,
                ],
            );
            assert!(apps.join(".Pi Pocket Desktop.app.old").is_dir());
            assert!(!work.join("mnt-7").exists());
            let _ = std::fs::remove_dir_all(root);
        }
    }
}
