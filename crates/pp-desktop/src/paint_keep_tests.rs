//! T-82 (X-184): the paint-keep guard on both renderer kinds.
//!
//! A debug build of Rune prints `rune: paint keep… would have copied what differs: …` on stderr
//! when its paint-keep self-check fails. X-97 (a Rune bug, `issues/RUNE-UPSTREAM.md` row 6)
//! prints such lines only on the CPU renderer, which every rig uses. Each scene here runs twice,
//! with the default renderer kind and with `RendererKind::Cpu`, in a child process of this test
//! binary (libtest captures `eprintln!` in-process), and every `rune: paint keep` line must match
//! `KNOWN_PAINT_KEEP`.
//!
//! The older GPU-only tests stay in `ui/markdown.rs`:
//! `t27_x97_three_markdown_tables_emit_no_paint_keep_mismatch` and
//! `t60_x97_scrolling_tables_print_no_paint_keep`.

use std::process::Command;

use pp_protocol::types::{ClientBlock, ClientEntry};
use pp_state::InspectorTab;
use rune::{Env, Runtime};
use serde_json::{Value, json};

use crate::app_state::DesktopState;

/// Paint-keep lines that an open issue owns: (issue id, pattern). The pattern is the whole line
/// without `rune: ` and without Rune's ` (set RUNE_PAINT_KEEP_STRICT=1 to panic)` tail. `<n>` is
/// one or more digits, `<path>` one or more characters with no space, `[…]` is optional.
/// Remove the X-97 row (and the canary `t82_x97_known_signature_still_happens_on_cpu`) when the
/// Rune rev with the fix merges.
const KNOWN_PAINT_KEEP: &[(&str, &str)] = &[
    (
        "X-97",
        "paint keep (scroll): <path>/primary-md-<n>-<n>/b<n>/scroll/#0/r<n>[/c<n>] would have \
         copied what differs: inherited state",
    ),
    (
        "X-97",
        "paint keep (scroll): <path>/primary-md-<n>-<n>/b<n>/scroll/#0/th[/c<n>] would have \
         copied what differs: inherited state",
    ),
];

const STRICT_TAIL: &str = " (set RUNE_PAINT_KEEP_STRICT=1 to panic)";

/// The characters that `<n>` or `<path>` can match.
type CharClass = fn(char) -> bool;

/// Whether `s` is all of `pat` (the syntax of `KNOWN_PAINT_KEEP`).
fn pattern_matches(pat: &str, s: &str) -> bool {
    if pat.is_empty() {
        return s.is_empty();
    }
    let class: Option<(&str, CharClass)> = if let Some(rest) = pat.strip_prefix("<n>") {
        Some((rest, |c| c.is_ascii_digit()))
    } else if let Some(rest) = pat.strip_prefix("<path>") {
        Some((rest, |c| c != ' '))
    } else {
        None
    };
    if let Some((rest, fits)) = class {
        let run = s.find(|c: char| !fits(c)).unwrap_or(s.len());
        return (1..=run).rev().any(|k| pattern_matches(rest, &s[k..]));
    }
    if let Some(inner_rest) = pat.strip_prefix('[') {
        let (inner, rest) = inner_rest.split_once(']').expect("`[` without `]`");
        return pattern_matches(&format!("{inner}{rest}"), s) || pattern_matches(rest, s);
    }
    let mut chars = pat.chars();
    let c = chars.next().expect("non-empty pattern");
    s.strip_prefix(c)
        .is_some_and(|s_rest| pattern_matches(chars.as_str(), s_rest))
}

/// Whether `line` is a Rune paint-keep line.
fn is_paint_keep_line(line: &str) -> bool {
    line.trim_end().starts_with("rune: paint keep")
}

/// The issue that owns this paint-keep line, or `None` for an unknown line.
fn known_issue(line: &str) -> Option<&'static str> {
    let body = line.trim_end().strip_prefix("rune: ")?;
    let body = body.strip_suffix(STRICT_TAIL).unwrap_or(body);
    KNOWN_PAINT_KEEP
        .iter()
        .find(|(_, pat)| pattern_matches(pat, body))
        .map(|(issue, _)| *issue)
}

/// `Err` with every paint-keep line that no row of `KNOWN_PAINT_KEEP` owns.
fn check_paint_keep(lines: &[String]) -> Result<(), String> {
    let unknown: Vec<&str> = lines
        .iter()
        .map(String::as_str)
        .filter(|l| is_paint_keep_line(l) && known_issue(l).is_none())
        .collect();
    if unknown.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "{} unknown `paint keep` line(s) (not in KNOWN_PAINT_KEEP):\n  {}",
            unknown.len(),
            unknown.join("\n  ")
        ))
    }
}

// ---- Child process: one scene on one renderer kind ----

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Default,
    Cpu,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Kind::Default => "default",
            Kind::Cpu => "cpu",
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum Scene {
    /// T-27: 3 wide tables above the bottom while the viewport, sidebar and inspector change.
    T27Tables,
    /// T-60: the SW-G reply (3 tables) and 5 aligned tables, scrolled with the wheel.
    T60Tables,
    /// T-70: the seeded Main session at the bottom; the Files inspector opens and closes.
    T70InspectorAtBottom,
}

impl Scene {
    const ALL: [Scene; 3] = [
        Scene::T27Tables,
        Scene::T60Tables,
        Scene::T70InspectorAtBottom,
    ];

    fn name(self) -> &'static str {
        match self {
            Scene::T27Tables => "t27-tables",
            Scene::T60Tables => "t60-tables",
            Scene::T70InspectorAtBottom => "t70-inspector-at-bottom",
        }
    }
}

const SCENE_ENV: &str = "PPD_T82_SCENE";
const KIND_ENV: &str = "PPD_T82_RENDERER";
const DONE: &str = "t82-scene-done ";

/// The child entry: it runs the scene that `PPD_T82_SCENE` names and returns at once without it.
#[test]
fn t82_scene_child() {
    let Ok(scene) = std::env::var(SCENE_ENV) else {
        return;
    };
    let scene = Scene::ALL
        .into_iter()
        .find(|s| s.name() == scene)
        .unwrap_or_else(|| panic!("unknown scene {scene:?}"));
    let kind = match std::env::var(KIND_ENV).as_deref() {
        Ok("cpu") => Kind::Cpu,
        Ok("default") => Kind::Default,
        other => panic!("unknown renderer kind {other:?}"),
    };
    let mismatches = match scene {
        Scene::T27Tables => t27_scene(kind),
        Scene::T60Tables => t60_scene(kind),
        Scene::T70InspectorAtBottom => t70_scene(kind),
    };
    eprintln!("{DONE}{} {} mismatches={mismatches}", scene.name(), kind.name());
}

struct SceneRun {
    kind: Kind,
    lines: Vec<String>,
}

/// Runs `scene` on `kind` in a child process and returns its `rune: paint keep` lines.
fn run_scene(scene: Scene, kind: Kind) -> SceneRun {
    let child = concat!(module_path!(), "::t82_scene_child");
    let child = child.split_once("::").map_or(child, |(_, rest)| rest);
    let exe = std::env::current_exe().expect("the test binary");
    let out = Command::new(exe)
        .args(["--exact", child, "--nocapture", "--test-threads=1"])
        .env(SCENE_ENV, scene.name())
        .env(KIND_ENV, kind.name())
        .env_remove("RUNE_PAINT_KEEP")
        .env_remove("RUNE_PAINT_KEEP_LOG")
        .env_remove("RUNE_PAINT_KEEP_STRICT")
        .output()
        .expect("start the child test");
    let stderr = String::from_utf8_lossy(&out.stderr);
    let what = format!("scene `{}` on renderer `{}`", scene.name(), kind.name());
    assert!(
        out.status.success(),
        "{what} failed ({}):\n{stderr}",
        out.status
    );
    let done = stderr
        .lines()
        .find_map(|l| l.strip_prefix(DONE))
        .unwrap_or_else(|| panic!("{what}: the child did not run the scene:\n{stderr}"));
    let mismatches: usize = done
        .rsplit_once("mismatches=")
        .and_then(|(_, n)| n.trim().parse().ok())
        .unwrap_or_else(|| panic!("{what}: bad marker {done:?}"));
    let lines: Vec<String> = stderr
        .lines()
        .filter(|l| is_paint_keep_line(l))
        .map(str::to_owned)
        .collect();
    assert_eq!(
        lines.len(),
        mismatches,
        "{what}: every paint-keep mismatch must print one line"
    );
    eprintln!("t82: {what}: {} paint-keep line(s)", lines.len());
    SceneRun { kind, lines }
}

/// Runs `scene` once with the default renderer kind and once with `RendererKind::Cpu`.
fn run_both_renderers(scene: Scene) -> [SceneRun; 2] {
    [
        run_scene(scene, Kind::Default),
        run_scene(scene, Kind::Cpu),
    ]
}

// ---- Scenes ----

const DT: f64 = 1.0 / 60.0;

fn runtime(st: DesktopState, kind: Kind) -> Runtime<DesktopState> {
    let mut rt = Runtime::new(
        st,
        crate::ui::render_root,
        (1280.0, 800.0),
        Env::new(true, 1.0),
    );
    if kind == Kind::Cpu {
        rt.set_renderer_kind(rune::RendererKind::Cpu);
    }
    for font in rune_theme_opencode::FONTS {
        rt.add_static_font(font);
    }
    let (sans, mono) = rune_theme_opencode::FAMILIES;
    rt.set_font_families(sans, mono);
    rt.frame(0.0);
    rt.frame(0.5);
    rt
}

fn step(rt: &mut Runtime<DesktopState>, n: usize) {
    for _ in 0..n {
        rt.frame(DT);
    }
}

fn assistant(id: u64, text: String) -> ClientEntry {
    ClientEntry::Assistant {
        id,
        blocks: vec![ClientBlock::Text { text }],
        stop_reason: Some("stop".into()),
        error: None,
        model: None,
        provider: None,
        at: None,
        partial: None,
    }
}

/// The demo chat with one reply: `md` is the text of assistant entry 1 in room 101.
fn reply_state(md: &str) -> DesktopState {
    let mut st = DesktopState::new_with_demo(None, None, true);
    st.apply_scene("chat");
    st.app.inspector = InspectorTab::None;
    let room = st.app.rooms.get_mut(&101).expect("demo room 101");
    room.entries.clear();
    room.history_entries.clear();
    room.live_blocks.clear();
    room.live.busy = false;
    room.live.tools.clear();
    room.surfaces.clear();
    room.entries.insert(1, assistant(1, md.into()));
    room.order = vec![1];
    room.entries_rev = room.entries_rev.wrapping_add(1);
    st
}

/// The T-27 scene (`ui/markdown.rs`), without strict mode.
fn t27_scene(kind: Kind) -> usize {
    let table = |n: usize| {
        format!(
            "### Breakpoint Matrix {n}\n\n\
             | Breakpoint | Width | Sidebar | Inspector | Expected Layout |\n\
             | --- | ---: | --- | --- | --- |\n\
             | Desktop Wide {n} | 1920px | Expanded (280px) | Open (460px) | Comfortable 3-column layout with generous transcript margins |\n\
             | Laptop Standard {n} | 1280px | Expanded (260px) | Collapsible | Clean 2-column or compact 3-column with wrapped badges |\n\
             | Narrow Window {n} | 900px | Collapsible rail | Overlay / Compact | Zero clipped buttons in topbar, composer, or status line |\n"
        )
    };
    let mut st = reply_state(&format!(
        "## Visual Parity & Layout Stress Test\n\n\
         > **Design goal:** Every transcript bubble, code block, table cell, and thinking summary must stay inside its column bounds.\n\n\
         {}\n\n\
         ```mermaid\nflowchart LR\n    A[Server] --> B[Stream]\n    B --> C[State]\n```\n",
        table(1),
    ));
    {
        let room = st.app.rooms.get_mut(&101).expect("demo room 101");
        for eid in 2u64..=3 {
            room.entries.insert(eid, assistant(eid, table(eid as usize)));
            room.order.push(eid);
        }
        for eid in 4u64..=30 {
            let text = format!(
                "Follow-up entry {eid}: Enough prose below the tables to push them well above \
                 the viewport in `primary-scroll` while keeping each table entry under the \
                 2048-byte windowing threshold."
            );
            room.entries.insert(eid, assistant(eid, text));
            room.order.push(eid);
        }
        room.entries_rev = room.entries_rev.wrapping_add(1);
    }
    let mut rt = runtime(st, kind);
    let keyed_table_scrollers = rt
        .elements()
        .iter()
        .filter(|e| {
            !e.exiting
                && e.scroll_axes[0]
                && e.key.as_deref() == Some("scroll")
                && e.path.contains("-md-")
        })
        .count();
    assert!(
        keyed_table_scrollers >= 3,
        "all 3 tables must use a keyed `scroll` viewport (found {keyed_table_scrollers})"
    );
    for &(w, h) in &[
        (1400.0, 800.0),
        (1600.0, 800.0),
        (1920.0, 1080.0),
        (1280.0, 800.0),
    ] {
        rt.set_viewport((w, h), 1.0);
        step(&mut rt, 4);
    }
    for i in 1..=6 {
        let w = 260.0 + (i as f32) * 12.0;
        rt.update(move |st, _| st.sidebar_pane.set_width(w));
        step(&mut rt, 3);
    }
    rt.wheel(640.0, 400.0, 40.0);
    step(&mut rt, 8);
    rt.update(|st, _| {
        let room = st.app.rooms.get_mut(&101).expect("demo room 101");
        let text = "Prepended entry to shift offscreen tables vertically.\n\nSecond line.";
        room.entries.insert(0, assistant(0, text.into()));
        room.order.insert(0, 0);
        room.entries_rev = room.entries_rev.wrapping_add(1);
    });
    step(&mut rt, 6);
    rt.update(|st, _| st.app.sidebar_folded = true);
    step(&mut rt, 10);
    rt.update(|st, _| st.app.sidebar_folded = false);
    step(&mut rt, 10);
    rt.update(|st, _| st.app.inspector = InspectorTab::Changes);
    step(&mut rt, 10);
    rt.update(|st, _| st.app.inspector = InspectorTab::None);
    step(&mut rt, 10);
    for &(w, h) in &[(900.0, 700.0), (800.0, 600.0), (1280.0, 800.0)] {
        rt.set_viewport((w, h), 1.0);
        step(&mut rt, 6);
    }
    rt.update(|_, tx| {
        tx.release_stick_bottom("primary-scroll");
        tx.scroll_to_instant("primary-scroll", 0.0, 0.0);
    });
    step(&mut rt, 10);
    for &(w, h) in &[(1400.0, 800.0), (1600.0, 800.0), (1280.0, 800.0)] {
        rt.set_viewport((w, h), 1.0);
        step(&mut rt, 6);
    }
    rt.update(|st, _| st.app.sidebar_folded = true);
    step(&mut rt, 10);
    rt.update(|st, _| st.app.sidebar_folded = false);
    step(&mut rt, 10);
    rt.update(|st, _| st.app.inspector = InspectorTab::Changes);
    step(&mut rt, 10);
    for &(w, h) in &[(900.0, 700.0), (1280.0, 800.0)] {
        rt.set_viewport((w, h), 1.0);
        step(&mut rt, 6);
    }
    rt.paint_keep_mismatches()
}

/// The reply of sweep SW-G (session 222), as in `ui/markdown.rs` (`t60_sw_g_reply`).
fn t60_sw_g_reply() -> String {
    let code: String = (2..=59)
        .map(|i| {
            format!(
                "    let step_{i:02}: f32 = (viewport - column * 0.{}).max(120.0); // line {i} of 60\n",
                (i + 1) % 9 + 1
            )
        })
        .collect();
    format!(
        "## T-27 Markdown Stress: 3 Tables, 60-line Code, SVG Preview\n\n\
         ### Table 1: Four-Column Matrix (X-66 half-width check)\n\n\
         | Component | Min Width | Scroll Behavior | Verification Target |\n\
         |---|---|---|---|\n\
         | Markdown Table | 550 pt | One keyed frame + H-scroll | Zero overflow at 1100pt w/ inspector |\n\
         | Code Fence | 280 pt | Horizontal scroll + Copy | Folds past 30 lines cleanly |\n\
         | SVG Preview | 240 pt | Lightbox modal preview | Renders vector artwork |\n\
         | Tool Body | 320 pt | Syntax colours + fold | Read & write steps highlighted |\n\n\
         ### Table 2: Wide Six-Column Horizontal Scroll Matrix\n\n\
         | Column One | Column Two | Column Three | Column Four | Column Five | Column Six Extended Notes |\n\
         |---|---|---|---|---|---|\n\
         | alpha-value-01 | beta-configuration | gamma-metric-value | delta-threshold-99 | epsilon-layout-check | Long trailing description to guarantee horizontal scroll overflow inside the single keyed scroll frame |\n\
         | alpha-value-02 | beta-configuration | gamma-metric-value | delta-threshold-42 | epsilon-layout-check | Second row verifying consistent column alignment and zero paint keep warnings |\n\n\
         ### Table 3: Compact Summary\n\n\
         | Metric | Status |\n\
         |---|---|\n\
         | Paint keep warnings | Expected 0 |\n\
         | Copy button feedback | Copied (~1.2s) |\n\n\
         ### 60-Line Rust Code Block\n\n\
         ```rust\npub fn verify_layout_metrics(viewport: f32, column: f32) -> f32 {{\n{code}}}\n```\n\n\
         ### SVG Fence Preview\n\n\
         ```svg\n<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 240 120\" width=\"240\" height=\"120\">\n  \
         <rect x=\"4\" y=\"4\" width=\"232\" height=\"112\" rx=\"12\" fill=\"#1e293b\" stroke=\"#ff7455\" stroke-width=\"3\"/>\n  \
         <circle cx=\"60\" cy=\"60\" r=\"28\" fill=\"#38bdf8\"/>\n  \
         <text x=\"108\" y=\"66\" fill=\"#f8fafc\" font-family=\"sans-serif\" font-size=\"18\">SW-G SVG</text>\n</svg>\n```\n"
    )
}

/// The T-60 scene (`ui/markdown.rs`), without strict mode.
fn t60_scene(kind: Kind) -> usize {
    let mut st = reply_state(&t60_sw_g_reply());
    {
        let room = st.app.rooms.get_mut(&101).expect("demo room 101");
        for eid in 2u64..=6 {
            let text = format!(
                "Follow-up entry {eid}: an aligned table.\n\n\
                 | Left | Centre | Right | Notes |\n\
                 |:---|:---:|---:|---|\n\
                 | a-{eid} | centre value | 1{eid}.50 | Long notes that wrap inside the cell of an aligned table |\n\
                 | b-{eid} | c | 2{eid}.75 | Short |\n"
            );
            room.entries.insert(eid, assistant(eid, text));
            room.order.push(eid);
        }
        room.entries_rev = room.entries_rev.wrapping_add(1);
    }
    let mut rt = runtime(st, kind);
    rt.update(|_, tx| {
        tx.release_stick_bottom("primary-scroll");
        tx.scroll_to_instant("primary-scroll", 0.0, 0.0);
    });
    step(&mut rt, 10);
    let (x, y) = (700.0, 420.0);
    rt.pointer_move(x, y);
    step(&mut rt, 2);
    for dy in [40.0, 40.0, 120.0, 40.0, 200.0, 40.0, 40.0, 120.0] {
        rt.wheel(x, y, dy);
        step(&mut rt, 6);
    }
    for dy in [-40.0, -120.0, -40.0, -200.0, -40.0, -120.0, -40.0, -400.0] {
        rt.wheel(x, y, dy);
        step(&mut rt, 6);
    }
    for n in [1.0f32, 1.0, 1.0, -1.0, -1.0, -1.0, 1.0, 1.0] {
        let mut ev = rune::WheelEvent::new(0.0, n * 120.0).at(x, y);
        ev.notch = true;
        ev.ticks = Some(n);
        rt.wheel_event(ev);
        step(&mut rt, 9);
    }
    let tables: Vec<[f32; 4]> = rt
        .elements()
        .iter()
        .filter(|e| !e.exiting && e.key.as_deref() == Some("scroll") && e.path.contains("-md-"))
        .map(|e| e.rect)
        .collect();
    for r in tables {
        let (cx, cy) = (r[0] + r[2] * 0.5, (r[1] + r[3] * 0.5).clamp(80.0, 640.0));
        rt.pointer_move(cx, cy);
        for dx in [-60.0, -200.0, 60.0, 200.0] {
            rt.wheel_xy(cx, cy, dx, 0.0);
            step(&mut rt, 4);
        }
    }
    for dy in [60.0, 60.0, -60.0, -60.0] {
        rt.wheel(x, y, dy);
        step(&mut rt, 6);
    }
    rt.paint_keep_mismatches()
}

/// The `SEED_MARKDOWN_STRESS` reply of `harness/seed-server.ts` (T-70).
const SEED_MARKDOWN_STRESS: &str = "## Visual Parity & Layout Stress Test\n\n\
> **Design goal:** Every transcript bubble, code block, table cell, and thinking summary must stay inside its column bounds at `1920×1080`, `1280×800`, and `900×700` without clipping text or pushing controls off-screen.\n\n\
### Breakpoint Matrix\n\n\
| Breakpoint | Width | Sidebar | Inspector | Expected Layout |\n\
| --- | ---: | --- | --- | --- |\n\
| Desktop Wide | 1920px | Expanded (280px) | Open (460px) | Comfortable 3-column layout with generous transcript margins |\n\
| Laptop Standard | 1280px | Expanded (260px) | Collapsible | Clean 2-column or compact 3-column with wrapped badges |\n\
| Narrow Window | 900px | Collapsible rail | Overlay / Compact | Zero clipped buttons in topbar, composer, or status line |\n\n\
### Sample Rust Code Block\n\n\
```rust\n\
pub fn compute_transcript_max_width(viewport_w: f32, sidebar_w: f32, inspector_w: f32) -> f32 {\n\
    let available = (viewport_w - sidebar_w - inspector_w - 48.0).max(280.0);\n\
    available.min(860.0) // prevent overly wide measure on ultrawide monitors while never overflowing narrow panes\n\
}\n\
```\n\n\
### Architecture Diagram\n\n\
```mermaid\n\
flowchart LR\n\
    A[Throwaway Server] --> B[SSE Stream]\n\
    B --> C[pp-state Reducer]\n\
    C --> D[Rune GPU Renderer]\n\
    D --> E[Headless Sway + Grim]\n\
```\n";

const T0: u64 = 1_760_000_000_000;

fn entry(v: Value) -> ClientEntry {
    serde_json::from_value(v).expect("a client entry")
}

fn user(id: u64, text: &str) -> ClientEntry {
    entry(json!({"kind": "user", "id": id, "text": text, "at": T0 + id * 1000}))
}

fn reply(id: u64, blocks: Value) -> ClientEntry {
    entry(json!({
        "kind": "assistant", "id": id, "blocks": blocks, "stopReason": "stop",
        "model": "faux-1", "provider": "faux", "at": T0 + id * 1000,
    }))
}

/// The seeded Main session of T-70: tool turns above the stress reply (entry 56), many below.
fn main_session_state() -> DesktopState {
    let mut list: Vec<ClientEntry> = Vec::new();
    let mut id = 10u64;
    for turn in 0..6 {
        list.push(user(
            id,
            &format!("Turn {turn}: please inspect the session code and report."),
        ));
        id += 1;
        list.push(reply(
            id,
            json!([
                {"type": "thinking", "text": format!("Reading the files of turn {turn}.")},
                {"type": "toolCall", "id": format!("c{id}"), "name": "read", "args": {"path": "src/session.ts"}},
            ]),
        ));
        id += 1;
        list.push(entry(json!({
            "kind": "toolResult", "id": id, "callId": format!("c{}", id - 1), "name": "read",
            "text": "export function session() {\n  return cookie;\n}\n", "at": T0 + id * 1000,
        })));
        id += 1;
        list.push(reply(
            id,
            json!([{"type": "text", "text": format!(
                "Turn {turn} done. The redirect cookie is set in `src/session.ts`.\n\n\
                 - First point of turn {turn}.\n- Second point with more words so it wraps a little.\n"
            )}]),
        ));
        id += 1;
    }
    assert!(id <= 53);
    list.push(user(
        53,
        "SEED_MARKDOWN_STRESS Summarize the responsive layout breakpoints in a table, include a \
         Rust snippet with a long comment line, and draw a Mermaid diagram.",
    ));
    list.push(reply(
        56,
        json!([
            {"type": "thinking", "text": "Let's produce a rich Markdown stress response containing headings, tables, fenced Rust code blocks with long lines, blockquotes, inline code, links, and a Mermaid diagram to test every renderer path in Rune."},
            {"type": "text", "text": SEED_MARKDOWN_STRESS},
        ]),
    ));
    let mut id = 57u64;
    for turn in 0..14 {
        list.push(user(
            id,
            &format!("Later turn {turn}: one more question about the layout."),
        ));
        id += 1;
        list.push(reply(
            id,
            json!([{"type": "text", "text": format!(
                "Later answer {turn}. The transcript keeps its column width, and the composer \
                 stays at the bottom of the pane.\n\nA second paragraph for answer {turn}."
            )}]),
        ));
        id += 1;
    }
    let mut st = reply_state("");
    let room = st.app.rooms.get_mut(&101).expect("demo room 101");
    room.entries.clear();
    room.order = list.iter().map(ClientEntry::id).collect();
    for e in list {
        room.entries.insert(e.id(), e);
    }
    room.entries_rev = room.entries_rev.wrapping_add(1);
    st
}

/// The T-70 trigger (`evidence/T-70/x97_tests.rs.txt`): at the bottom of the seeded session, with
/// the table offscreen above, the Files inspector opens and closes.
fn t70_scene(kind: Kind) -> usize {
    let mut rt = runtime(main_session_state(), kind);
    step(&mut rt, 20);
    rt.update(|st, _| st.app.inspector = InspectorTab::Files);
    step(&mut rt, 40);
    rt.update(|st, _| st.app.inspector = InspectorTab::None);
    step(&mut rt, 40);
    rt.paint_keep_mismatches()
}

// ---- Tests ----

/// A line of the X-97 signature, as Rune prints it (T-70, `headless-probe.log`).
fn x97_line(path_tail: &str) -> String {
    format!(
        "rune: paint keep (scroll): kit-root/root-workspace/main-pane/single-transcript-col/\
         primary-root/primary-scroll-scroll-area/primary-scroll/primary-col/primary-segments-col/\
         primary-memo-entry-56/primary-entry-56/primary-asst-56/primary-asst-56-row/\
         primary-asst-56-body/primary-md-56-0/{path_tail} would have copied what differs: \
         inherited state{STRICT_TAIL}"
    )
}

#[test]
fn t82_x184_tables_cpu_and_gpu_print_only_known_paint_keep() {
    for scene in [Scene::T27Tables, Scene::T60Tables] {
        for run in run_both_renderers(scene) {
            if let Err(e) = check_paint_keep(&run.lines) {
                panic!(
                    "scene `{}` on renderer `{}`: {e}",
                    scene.name(),
                    run.kind.name()
                );
            }
        }
    }
}

#[test]
fn t82_x184_unknown_paint_keep_line_fails() {
    let known = vec![
        x97_line("b3/scroll/#0/r0"),
        x97_line("b3/scroll/#0/r2/c4"),
        x97_line("b3/scroll/#0/th"),
        x97_line("b3/scroll/#0/th/c2"),
        x97_line("b12/scroll/#0/r10/c1"),
    ];
    for line in &known {
        assert_eq!(known_issue(line), Some("X-97"), "{line}");
    }
    assert_eq!(check_paint_keep(&known), Ok(()));
    for unknown in [
        // The old unkeyed `scroll_wide` fallback of T-27.
        "rune: paint keep (scroll): kit-root/primary-md-56-1/b3/#0/r0 would have copied what \
         differs: inherited state (set RUNE_PAINT_KEEP_STRICT=1 to panic)"
            .to_owned(),
        // A node below a cell.
        x97_line("b3/scroll/#0/r0/c1/t0"),
        x97_line("b3/scroll/#0/th/c1/t0"),
        // The table frame, not a row or a cell.
        x97_line("b3/scroll/#0"),
        // Another reason.
        x97_line("b3/scroll/#0/r0").replace("inherited state", "inherited state, clip"),
        // An unshifted copy.
        x97_line("b3/scroll/#0/r0").replace("paint keep (scroll):", "paint keep:"),
        // Not a Markdown table.
        x97_line("b3/scroll/#0/r0").replace("primary-md-56-0", "primary-tool-56-0"),
    ] {
        let mut lines = known.clone();
        lines.push(unknown.clone());
        let err = check_paint_keep(&lines).expect_err(&unknown);
        assert!(err.contains(&unknown), "{err}");
        assert!(err.starts_with("1 unknown"), "{err}");
    }
    // Other stderr lines are not paint-keep lines.
    assert_eq!(
        check_paint_keep(&["rune: 1 frames at 60 fps".to_owned()]),
        Ok(())
    );
}

#[test]
fn t82_x97_known_signature_still_happens_on_cpu() {
    if !cfg!(debug_assertions) {
        return; // Rune checks paint keep only in debug builds.
    }
    let mut x97_on_cpu = 0;
    for run in run_both_renderers(Scene::T70InspectorAtBottom) {
        if let Err(e) = check_paint_keep(&run.lines) {
            panic!("the T-70 trigger on renderer `{}`: {e}", run.kind.name());
        }
        if run.kind == Kind::Cpu {
            x97_on_cpu = run
                .lines
                .iter()
                .filter(|l| known_issue(l) == Some("X-97"))
                .count();
        }
    }
    assert!(
        x97_on_cpu > 0,
        "X-97 is fixed in Rune: remove the X-97 entry of KNOWN_PAINT_KEEP and this canary"
    );
}
