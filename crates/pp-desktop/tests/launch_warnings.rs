//! Launch-warning guard (WP-14, L-033).
//!
//! A debug build of Rune prints a `rune: ` line on stderr when the app misuses it (a `memo` that
//! replaces its root's key, an unkeyed sibling shift, a reused memo id), and the headless
//! `--tree` output lists elements that run past their parent. Each check here starts the real
//! `pi-pocket-desktop` binary headless (`--scene NAME --tree OUT.json`, no window, no server)
//! once for every demo scene, at the launch window size, and reads both sources.
//!
//! `launch_prints_no_rune_warning` fails on any warning, except the overflows in
//! `KNOWN_OVERFLOW` that open issues own. Remove a row there when its fix merges.
//!
//! The live counterpart (real server, real window) is `ppd-polish-hq/harness/check-warnings`.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

const BIN: &str = env!("CARGO_BIN_EXE_pi-pocket-desktop");

/// How many scene launches run at the same time.
const PARALLEL: usize = 2;

/// Overflows at the launch size that open issues own: (issue id, last path segment with its
/// digits read as `N`, as `overflow_leaf` gives it). Empty at `polish` b9fa451. Add a row only
/// for an overflow that an open issue owns, and remove it when the fix merges.
const KNOWN_OVERFLOW: &[(&str, &str)] = &[];

/// `rune: ` lines that are reports, not warnings.
const INFO_PREFIXES: &[&str] = &[
    // Headless frame statistics.
    "frame cpu ",
    "animating frames ",
    // Environment, not app code: a host without a GPU.
    "no GPU",
    "the window stays on the CPU renderer",
];

#[derive(Debug, Clone, PartialEq, Eq)]
enum Warning {
    /// `memo(id, ..)` replaced its root's key.
    MemoKey { id: String },
    /// An element runs past its parent (from the `--tree` warnings).
    Overflow { path: String },
    /// Any other `rune: ` warning line or tree warning.
    Other { text: String },
}

impl Warning {
    fn known_open_issue(&self) -> bool {
        match self {
            Warning::Overflow { path } => {
                let leaf = overflow_leaf(path);
                KNOWN_OVERFLOW.iter().any(|(_, known)| *known == leaf)
            }
            _ => false,
        }
    }
}

impl std::fmt::Display for Warning {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Warning::MemoKey { id } => write!(f, "memo(\"{id}\") replaced its root's key"),
            Warning::Overflow { path } => write!(f, "overflow: {path}"),
            Warning::Other { text } => write!(f, "{text}"),
        }
    }
}

/// The last segment of an overflow path, digits read as `N` (`topbar-right-101` reads as
/// `topbar-right-N`), so a row of `KNOWN_OVERFLOW` survives a change of room or entry id.
fn overflow_leaf(path: &str) -> String {
    digits_as_n(path.rsplit('/').next().unwrap_or(path))
}

/// `primary-seg-grp-group-20` and `topbar-right-101` read as `…-N`.
fn digits_as_n(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_digits = false;
    for c in s.chars() {
        if c.is_ascii_digit() {
            if !in_digits {
                out.push('N');
            }
            in_digits = true;
        } else {
            out.push(c);
            in_digits = false;
        }
    }
    out
}

/// A `rune: ` stderr line as a warning, or `None` for other lines and reports.
fn classify_stderr_line(line: &str) -> Option<Warning> {
    let body = line.trim_end().strip_prefix("rune: ")?;
    if INFO_PREFIXES.iter().any(|p| body.starts_with(p)) || is_frame_summary(body) {
        return None;
    }
    if body.contains("replaced its root's key") {
        if let Some(id) = body
            .strip_prefix("`memo(\"")
            .and_then(|rest| rest.split_once('"'))
            .map(|(id, _)| id.to_owned())
        {
            return Some(Warning::MemoKey { id });
        }
    }
    if let Some(rest) = body.strip_prefix("overflow: ") {
        return Some(overflow(rest));
    }
    Some(Warning::Other {
        text: body.to_owned(),
    })
}

/// `12 frames at 60 fps, …`.
fn is_frame_summary(body: &str) -> bool {
    body.split_once(" frames at ")
        .is_some_and(|(n, _)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// A `--tree` warning as a warning.
fn classify_tree_warning(text: &str) -> Warning {
    match text.strip_prefix("overflow: ") {
        Some(rest) => overflow(rest),
        None => Warning::Other {
            text: text.to_owned(),
        },
    }
}

/// `PATH 9.8pt past its parent` (or `… unbreakable word past its box`).
fn overflow(rest: &str) -> Warning {
    let path = rest.split_once(' ').map_or(rest, |(p, _)| p);
    Warning::Overflow {
        path: path.to_owned(),
    }
}

struct SceneRun {
    scene: String,
    warnings: Vec<Warning>,
}

fn scratch_dir() -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "launch-warnings-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&dir).expect("create the scratch folder");
    dir
}

/// The binary, isolated from the person's data, display, server, and `RUNE_PERF_WARN`.
fn app(dir: &Path) -> Command {
    let mut cmd = Command::new(BIN);
    cmd.env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("HOME", dir.join("home"))
        .env("XDG_CONFIG_HOME", dir.join("xdg-config"))
        .env("XDG_DATA_HOME", dir.join("xdg-data"))
        .env("XDG_CACHE_HOME", dir.join("xdg-cache"))
        .env("XDG_STATE_HOME", dir.join("xdg-state"))
        .env("PI_POCKET_DIR", dir.join("data"))
        .env("PI_CODING_AGENT_DIR", dir.join("agent"))
        .env("RUST_LOG", "warn");
    cmd
}

fn scenes(dir: &Path) -> Vec<String> {
    let out = app(dir)
        .arg("--list-scenes")
        .output()
        .expect("run pi-pocket-desktop --list-scenes");
    assert!(out.status.success(), "--list-scenes failed: {out:?}");
    let scenes: Vec<String> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(str::to_owned)
        .collect();
    assert!(
        scenes.iter().any(|s| s == "chat"),
        "--list-scenes printed no `chat` scene: {scenes:?}"
    );
    scenes
}

/// Launches one scene headless at the app's launch size and reads its warnings.
fn run_scene(dir: &Path, scene: &str) -> SceneRun {
    let tree = dir.join(format!("{scene}.json"));
    let out = app(dir)
        .args(["--scene", scene, "--at", "1", "--tree"])
        .arg(&tree)
        .output()
        .unwrap_or_else(|e| panic!("launch scene `{scene}`: {e}"));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "scene `{scene}` exited with {}:\n{stderr}",
        out.status
    );
    let mut warnings: Vec<Warning> = stderr.lines().filter_map(classify_stderr_line).collect();
    let json = std::fs::read_to_string(&tree)
        .unwrap_or_else(|e| panic!("scene `{scene}` wrote no tree at {}: {e}", tree.display()));
    let tree: serde_json::Value = serde_json::from_str(&json).expect("tree JSON");
    let listed = tree["warnings"]
        .as_array()
        .unwrap_or_else(|| panic!("scene `{scene}`: the tree has no `warnings` array"));
    warnings.extend(
        listed
            .iter()
            .filter_map(serde_json::Value::as_str)
            .map(classify_tree_warning),
    );
    SceneRun {
        scene: scene.to_owned(),
        warnings,
    }
}

fn run_all_scenes() -> Vec<SceneRun> {
    let dir = scratch_dir();
    let scenes = scenes(&dir);
    let mut runs = Vec::with_capacity(scenes.len());
    for chunk in scenes.chunks(PARALLEL) {
        std::thread::scope(|s| {
            let handles: Vec<_> = chunk
                .iter()
                .map(|scene| {
                    let dir = dir.join(scene);
                    s.spawn(move || run_scene(&dir, scene))
                })
                .collect();
            runs.extend(handles.into_iter().map(|h| h.join().expect("scene thread")));
        });
    }
    let _ = std::fs::remove_dir_all(&dir);
    runs
}

/// One line per distinct warning, with the scenes that print it.
fn report(runs: &[SceneRun], keep: impl Fn(&Warning) -> bool) -> Vec<String> {
    let mut seen: Vec<(Warning, Vec<&str>)> = Vec::new();
    for run in runs {
        for w in run.warnings.iter().filter(|w| keep(w)) {
            match seen.iter_mut().find(|(known, _)| known == w) {
                Some((_, scenes)) if !scenes.contains(&run.scene.as_str()) => {
                    scenes.push(&run.scene)
                }
                Some(_) => {}
                None => seen.push((w.clone(), vec![&run.scene])),
            }
        }
    }
    seen.into_iter()
        .map(|(w, scenes)| format!("{w} (scenes: {})", scenes.join(", ")))
        .collect()
}

fn fail_on(lines: &[String], what: &str) {
    assert!(
        lines.is_empty(),
        "{} {what}:\n  {}\nFix the warning (Rune: key a memo with the id you want; give dynamic \
         siblings .key(..); keep children inside their parent). Reproduce one scene with \
         `pi-pocket-desktop --scene NAME --at 1 --tree /tmp/t.json`.",
        lines.len(),
        lines.join("\n  ")
    );
}

#[test]
fn launch_prints_no_rune_warning() {
    if !cfg!(debug_assertions) {
        return; // Rune prints these warnings only in debug builds.
    }
    let runs = run_all_scenes();
    let left = report(&runs, |w| !w.known_open_issue());
    fail_on(&left, "Rune warning(s) at launch");
}

mod classify {
    use super::*;

    const MEMO: &str = "rune: `memo(\"primary-seg-grp-group-20\", ..)` at crates/pp-desktop/src/ui/\
        transcript.rs:538:45 replaced its root's key \"primary-ag-1-group-20\" with \
        \"primary-seg-grp-group-20\": look it up by \"primary-seg-grp-group-20\", or key the memo \
        with the id you want. (debug builds only; RUNE_PERF_WARN=0 silences)";

    #[test]
    fn a_memo_key_replacement_is_a_warning() {
        let w = classify_stderr_line(MEMO).expect("a warning");
        assert_eq!(
            w,
            Warning::MemoKey {
                id: "primary-seg-grp-group-20".into()
            }
        );
        assert!(!w.known_open_issue());
    }

    #[test]
    fn reports_and_environment_lines_are_not_warnings() {
        for line in [
            "rune: 1 frames at 60 fps, gpu init 0.0 ms, first frame 428.59 ms, 1415 instances",
            "rune: frame cpu p99 428.593 ms, over budget 0 of 0 frames after the first",
            "rune: animating frames 0 (cpu p50 0.000 p95 0.000 ms), layout nodes 573",
            "rune: no GPU: no GPU adapter: No suitable graphics adapter found",
            "rune: the window stays on the CPU renderer for now (try 1 of 3): no GPU adapter",
            "2026-12-17T10:00:00Z  INFO pp_desktop: connected",
        ] {
            assert_eq!(classify_stderr_line(line), None, "{line}");
        }
    }

    #[test]
    fn other_rune_lines_are_warnings() {
        let line = "rune: unkeyed sibling shift under \"kit-root/x/peek-card-181\" (3 -> 4 \
                    unkeyed children): give dynamic siblings .key(...) (debug builds only)";
        assert!(matches!(
            classify_stderr_line(line),
            Some(Warning::Other { .. })
        ));
        assert!(matches!(
            classify_stderr_line("rune: overflow: kit-root/a/b 3.0pt past its parent"),
            Some(Warning::Overflow { .. })
        ));
    }

    #[test]
    fn overflow_paths_read_as_their_last_segment_with_any_digits() {
        let w = classify_tree_warning(
            "overflow: kit-root/root-workspace/main-pane/topbar-101/topbar-right-101 9.8pt past \
             its parent",
        );
        let Warning::Overflow { path } = &w else {
            panic!("an overflow: {w:?}")
        };
        assert_eq!(overflow_leaf(path), "topbar-right-N");
        let word = classify_tree_warning(
            "overflow: kit-root/main-pane/primary-md-7-0/b2/i1/#1/b0 3.5pt unbreakable word past \
             its box",
        );
        assert_eq!(
            word,
            Warning::Overflow {
                path: "kit-root/main-pane/primary-md-7-0/b2/i1/#1/b0".into()
            }
        );
        assert!(!word.known_open_issue());
    }
}
