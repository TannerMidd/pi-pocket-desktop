//! WP-40 (L-028): accessibility budget per view, split per fix package (A11Y-0).
//!
//! Each view renders the demo fixtures and runs `Runtime::a11y_audit`. Each audit issue and each
//! `Raw` control (an interactive role with no Tab stop) is filed under its element key. An issue
//! of an element with no key is filed under its nearest keyed ancestor. A package const owns the
//! keys that start with one of its prefixes; `BUDGET_OTHER` holds the issues that no package
//! prefix matches. To see the current issues of a view, print the audit of that view in a test.
//!
//! Rule: "A fix package lowers only its own const." A change that adds an issue fails here.
//!
//! Each view is measured at 1280x800; the 4 WP-40 views also at 800x600. Kit keys count as keys:
//! the inner editor is `input` (`BUDGET_OTHER`, no small targets), and the diff chrome of the
//! Changes panel is `all`, `All` and `toggle` (A11Y-7).

mod goldens;

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use pp_state::{ActiveModal, ConnectionStatus, InspectorTab};
use rune::{A11yAuditRule, Env, Runtime};

use crate::app_state::{DesktopState, Overlay, WorkspaceBoard};

/// Roles that must take keyboard focus on their own. Composite items (`tab`, `menuitem`,
/// `option`, `radio`) use a roving focus, so only 1 of them is a Tab stop: they are left out.
const INTERACTIVE_ROLES: &[&str] = &["button", "link", "checkbox", "switch", "combobox"];

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Counts {
    pub(crate) unnamed_control: usize,
    pub(crate) label_in_name: usize,
    pub(crate) small_target: usize,
    pub(crate) focus_role: usize,
    pub(crate) unnamed_image: usize,
    pub(crate) duplicate_name: usize,
    /// Visible, enabled elements with an interactive role that do not take focus.
    pub(crate) raw_hit_no_focus: usize,
}

impl Counts {
    const fn add(self, o: Counts) -> Counts {
        Counts {
            unnamed_control: self.unnamed_control + o.unnamed_control,
            label_in_name: self.label_in_name + o.label_in_name,
            small_target: self.small_target + o.small_target,
            focus_role: self.focus_role + o.focus_role,
            unnamed_image: self.unnamed_image + o.unnamed_image,
            duplicate_name: self.duplicate_name + o.duplicate_name,
            raw_hit_no_focus: self.raw_hit_no_focus + o.raw_hit_no_focus,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum View {
    Home,
    Session,
    NewSession,
    RunningBoard,
    SidebarSelect,
    InspectorFiles,
    InspectorChanges,
    InspectorPeople,
    InspectorPeeks,
    InspectorSubagents,
    InspectorRunning,
    InspectorBrowser,
    InspectorPip,
    InspectorDesign,
    SubagentsBoard,
    SessionIndex,
    TeamBar,
    Launcher,
    Find,
    MessageMenu,
    BranchPicker,
    Connect,
    Appearance,
    Memory,
    Extensions,
    Artifacts,
    PiSessions,
    SessionInstructions,
    ComposerBars,
    Notifications,
}

/// Every view, for the `BUDGET_OTHER` guard.
const ALL_VIEWS: &[View] = &[
    View::Home,
    View::Session,
    View::NewSession,
    View::RunningBoard,
    View::SidebarSelect,
    View::InspectorFiles,
    View::InspectorChanges,
    View::InspectorPeople,
    View::InspectorPeeks,
    View::InspectorSubagents,
    View::InspectorRunning,
    View::InspectorBrowser,
    View::InspectorPip,
    View::InspectorDesign,
    View::SubagentsBoard,
    View::SessionIndex,
    View::TeamBar,
    View::Launcher,
    View::Find,
    View::MessageMenu,
    View::BranchPicker,
    View::Connect,
    View::Appearance,
    View::Memory,
    View::Extensions,
    View::Artifacts,
    View::PiSessions,
    View::SessionInstructions,
    View::ComposerBars,
    View::Notifications,
];

/// The views that the WP-40 totals cover, at both sizes.
const WP40_VIEWS: &[View] = &[View::Home, View::Session, View::NewSession, View::RunningBoard];

fn base_state(scene: &str) -> DesktopState {
    let mut st = DesktopState::new_with_demo(None, None, true);
    st.apply_scene(scene);
    st.app.demo_mode = false;
    st.app.server_url = "https://pocket.example.test".into();
    st.app.connection = ConnectionStatus::Connected {
        url: st.app.server_url.clone(),
    };
    st.app.user.id = "u-me".into();
    st.app.user.role = "owner".into();
    st
}

fn view_state(view: View) -> DesktopState {
    let scene = if view == View::TeamBar { "ask" } else { "chat" };
    let mut st = base_state(scene);
    let first_session = st.app.sessions.first().map_or(101, |s| s.id);
    let modal = |st: &mut DesktopState, m: ActiveModal| st.app.active_modal = Some(m);
    match view {
        View::Home => st.app.active_session = None,
        View::Session | View::TeamBar => {}
        View::NewSession => modal(&mut st, ActiveModal::NewSession),
        View::RunningBoard => st.workspace_board = Some(WorkspaceBoard::Running),
        View::SidebarSelect => {
            let ids: Vec<_> = st.app.sessions.iter().take(2).map(|s| s.id).collect();
            st.app.multi_selected.extend(ids);
        }
        View::InspectorFiles => st.open_inspector(InspectorTab::Files),
        View::InspectorChanges => st.open_inspector(InspectorTab::Changes),
        View::InspectorPeople => st.open_inspector(InspectorTab::People),
        View::InspectorPeeks => st.open_inspector(InspectorTab::Peeks),
        View::InspectorSubagents => st.open_inspector(InspectorTab::Subagents),
        View::InspectorRunning => st.open_inspector(InspectorTab::Running),
        View::InspectorBrowser => st.open_inspector(InspectorTab::Browser),
        View::InspectorPip => st.open_inspector(InspectorTab::Pip),
        View::InspectorDesign => st.open_inspector(InspectorTab::Design),
        View::SubagentsBoard => st.workspace_board = Some(WorkspaceBoard::Subagents),
        View::SessionIndex => {
            st.workspace_board = Some(WorkspaceBoard::Family {
                root_id: first_session,
                filter: String::new(),
                page: 0,
            });
        }
        View::Launcher => st.app.launcher_open = true,
        View::Find => st.open_overlay(Overlay::Find),
        View::MessageMenu => st.open_overlay(Overlay::MessageActions { entry_id: 7 }),
        View::BranchPicker => modal(&mut st, ActiveModal::BranchPicker),
        View::Connect => modal(&mut st, ActiveModal::Connect),
        View::Appearance => modal(&mut st, ActiveModal::Appearance),
        View::Memory => modal(&mut st, ActiveModal::Memory),
        View::Extensions => modal(&mut st, ActiveModal::Extensions),
        View::Artifacts => modal(&mut st, ActiveModal::Artifacts),
        View::PiSessions => modal(&mut st, ActiveModal::PiSessions),
        View::SessionInstructions => modal(&mut st, ActiveModal::SessionInstructions),
        View::ComposerBars => composer_bars(&mut st),
        View::Notifications => modal(&mut st, ActiveModal::Notifications),
    }
    st
}

/// A composer with a quote strip, a pending attachment and a held bar.
fn composer_bars(st: &mut DesktopState) {
    let room_id = st.app.active_session.unwrap_or(101);
    st.app
        .push_quoted_entry(room_id, (7, "The renderer keeps one glyph atlas.".into()));
    st.pending_attachments
        .of_mut(room_id)
        .push(crate::app_state::PendingAttachment {
            local_id: 1,
            filename: "notes.txt".into(),
            mime: "text/plain".into(),
            size: 120,
            uploading: true,
            error: None,
            uploaded: None,
            preview_key: None,
        });
    st.pending_attachments.show(Some(room_id));
    if let Some(room) = st.app.rooms.get_mut(&room_id) {
        room.held = vec![pp_protocol::types::HeldItem {
            key: "held-a11y0".into(),
            mode: "steer".into(),
            by: Some("u-me".into()),
            text: "Wait until the tests pass".into(),
        }];
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Unnamed,
    LabelIn,
    Small,
    FocusRole,
    Img,
    Dup,
    Raw,
}

/// One audit issue or one `Raw` control, filed under its element key (or the key of its
/// nearest keyed ancestor; empty when it has none).
#[derive(Debug, Clone)]
struct Item {
    kind: Kind,
    key: String,
}

/// The key of the last keyed segment of an element path (Rune encodes unkeyed children as
/// `#<n>`, portals as `#p<n>`, and escapes other keys as `#!` with `%2F` and `%25`).
fn nearest_key(path: &str) -> String {
    for seg in path.rsplit('/') {
        let Some(rest) = seg.strip_prefix('#') else {
            return seg.to_string();
        };
        if let Some(esc) = rest.strip_prefix('!') {
            return esc.replace("%2F", "/").replace("%25", "%");
        }
    }
    String::new()
}

#[inline(never)]
fn render(view: View, size: (f32, f32)) -> Vec<Item> {
    let st = view_state(view);
    let mut rt = Runtime::new(st, crate::ui::render_root, size, Env::new(true, 1.0));
    for step in 1..=6 {
        rt.frame(f64::from(step) * 0.25);
    }
    collect(&rt)
}

#[test]
fn density_reflow_tracks_one_stable_column_for_tables_and_diagrams() {
    use pp_state::{Density, MotionPref};
    for viewport in [(1440.0, 900.0), (800.0, 600.0)] {
        for palette in ["pocket-dark", "pocket-light", "lantern"] {
            let mut state = view_state(View::Session);
            state.app.motion = MotionPref::Reduced;
            let lantern = palette == "lantern";
            state.app.look = if lantern {
                pp_state::ThemeLook::Lantern
            } else {
                pp_state::ThemeLook::Pocket
            };
            state.select_theme_id(palette);
            let mut rt = Runtime::new(state, crate::ui::render_root, viewport, Env::new(true, 1.0));
            for _ in 0..4 {
                rt.frame(0.25);
            }
            for (density, pad) in [
                (Density::Compact, 20.0),
                (Density::Tight, 16.0),
                (Density::Comfortable, 24.0),
            ] {
                let builds = rt.state.window_ui.builds.root.get();
                rt.update(|s, _| s.app.density = density);
                rt.frame(1.0 / 60.0);
                let kit = crate::theme_kit::build_kit_cached_for_state(&rt.state);
                let body = crate::theme_kit::conversation_font(&rt.state, &kit);
                let leading = match (lantern, density) {
                    (false, Density::Comfortable) => 1.56,
                    (false, Density::Compact) => 1.50,
                    (false, Density::Tight) => 1.40,
                    (true, Density::Comfortable) => 1.70,
                    (true, Density::Compact) => 1.55,
                    (true, Density::Tight) => 1.45,
                };
                assert!((body.line_height - body.size * leading).abs() < 0.001);
                let elements = rt.elements();
                let rect = |key: &str| {
                    elements
                        .iter()
                        .find(|e| !e.exiting && e.key.as_deref() == Some(key))
                        .unwrap_or_else(|| panic!("missing {key}"))
                        .rect
                };
                let [x, _, width, _] = rect("primary-col");
                let [left, _, body, _] = rect("primary-md-7-0");
                assert!(
                    (left - x - pad - 30.0).abs() < 1.0
                        && (body - (width - 2.0 * pad - 30.0)).abs() < 1.0,
                    "{palette} {density:?} {viewport:?} column {width} body {body}"
                );
                assert!(x >= 0.0 && x + width <= viewport.0 + 0.5);
                // Independent web formulas from Pocket theme.css and Lantern frame.css.
                let pane = rect("primary-scroll")[2];
                let expected = if lantern {
                    (0.64 * pane).clamp(36.0 * rt.state.app.font_size + 56.0, 1080.0)
                } else {
                    (0.72 * pane).clamp(720.0, 1000.0)
                }
                .min(pane)
                .round();
                let composer = (expected - if lantern { 8.0 } else { 0.0 })
                    .min(rect("composer-wrap")[2] - 32.0);
                assert!(
                    (width - expected).abs() < 1.0,
                    "{palette} {density:?} {viewport:?}: expected {expected}, got {width}"
                );
                assert!(
                    (rect("composer-column")[2] - composer).abs() < 1.0,
                    "{palette} {density:?} {viewport:?}: expected {composer}, got {:?}",
                    rect("composer-column")
                );
                for key in [
                    "composer-wrap",
                    "primary-col",
                    "sidebar-panel",
                    "status-line",
                ] {
                    crate::text_flow::check::assert_no_horizontal_overflow(&rt, key, palette);
                }
                assert_eq!(
                    rt.state.window_ui.builds.root.get() - builds,
                    1,
                    "{palette} {density:?} {viewport:?}"
                );
            }
        }
    }
}

#[test]
fn web_chrome_metrics_and_overflow_across_looks_and_densities() {
    use crate::text_flow::check::{assert_no_horizontal_overflow, rect_of};
    use pp_state::{Density, MotionPref, ThemeLook};
    for (view, panel, control, hit) in [
        (View::InspectorFiles, "inspector-header", "insp-close", 24.0),
        (
            View::InspectorDesign,
            "design-studio-header",
            "design-hdr-browser",
            24.0,
        ),
        (View::InspectorPip, "pip-composer", "pip-attach-btn", 28.0),
        (
            View::Artifacts,
            "artifacts-panel",
            "modal-close-All Artifacts",
            36.0,
        ),
        (View::Launcher, "launcher-panel", "launcher-edit", 24.0),
        (
            View::Extensions,
            "ext-modal-header",
            "ext-modal-close",
            36.0,
        ),
        (
            View::Appearance,
            "settings-workspace-panel",
            "appearance-density",
            38.0,
        ),
    ] {
        for viewport in [(1440.0, 900.0), (800.0, 600.0)] {
            for (palette, look) in [
                ("pocket-dark", ThemeLook::Pocket),
                ("pocket-light", ThemeLook::Pocket),
                ("lantern", ThemeLook::Lantern),
            ] {
                let mut state = view_state(view);
                state.app.motion = MotionPref::Reduced;
                state.app.look = look;
                state.select_theme_id(palette);
                let mut rt =
                    Runtime::new(state, crate::ui::render_root, viewport, Env::new(true, 1.0));
                for (density, scale) in [
                    (Density::Comfortable, 1.0),
                    (Density::Compact, 0.85),
                    (Density::Tight, 0.70),
                ] {
                    rt.update(|s, _| s.app.density = density);
                    for _ in 0..3 {
                        rt.frame(0.25);
                    }
                    let label = format!("{view:?} {palette} {density:?} {viewport:?}");
                    let [x, y, w, h] = rect_of(&rt, panel);
                    let [left, top, width, height] = rect_of(&rt, control);
                    assert!(
                        x >= -0.5
                            && x + w <= viewport.0 + 0.5
                            && y >= -0.5
                            && y + h <= viewport.1 + 0.5,
                        "{label} panel {:?}",
                        rect_of(&rt, panel)
                    );
                    assert!(
                        width >= hit
                            && height >= hit
                            && left >= x - 0.5
                            && left + width <= x + w + 0.5,
                        "{label} control {:?}",
                        rect_of(&rt, control)
                    );
                    if view == View::Appearance {
                        assert_eq!(w, (viewport.0 - 48.0).min(1040.0), "{label}");
                        let up = rect_of(&rt, "appearance-status-up-core-spend");
                        let down = rect_of(&rt, "appearance-status-down-core-spend");
                        let toggle = rect_of(&rt, "appearance-status-toggle-core-spend");
                        assert_eq!([up[2], down[2], toggle[2]], [36.0, 36.0, 44.0], "{label}");
                        for (a, b) in [(up, down), (down, toggle)] {
                            assert!((b[0] - a[0] - a[2] - 4.0).abs() <= 1.0, "{label}");
                        }
                        let segment = rect_of(&rt, "appearance-density-tight");
                        let inset = left + width - segment[0] - segment[2];
                        assert!(
                            (inset - (16.0_f32 * scale).round() - 4.0).abs() <= 1.0,
                            "{label}: inset {inset}"
                        );
                    } else {
                        assert!(top >= y - 0.5 && top + height <= y + h + 0.5, "{label}");
                    }
                    assert_no_horizontal_overflow(&rt, panel, &label);
                    let issues = collect(&rt);
                    assert!(issues.is_empty(), "{label}: {issues:?}");
                }
            }
        }
    }
}

#[test]
#[ignore = "headless CPU measurement; run serially with --nocapture"]
fn density_reflow_baseline() {
    use pp_state::Density;
    use std::time::Instant;
    let mut worst = (View::Session, 0);
    for view in [
        View::Session,
        View::InspectorFiles,
        View::Appearance,
        View::Extensions,
        View::RunningBoard,
    ] {
        let mut rt = Runtime::new(
            view_state(view),
            |s, cx| {
                let start = Instant::now();
                let tree = crate::ui::render_root(s, cx);
                let timer = &s.window_ui.builds.view_us;
                timer.set(timer.get() + start.elapsed().as_micros());
                tree
            },
            WIDE,
            Env::new(true, 1.0),
        );
        let mut view_samples = Vec::new();
        let mut samples = Vec::new();
        #[cfg(feature = "perf")]
        let mut phases = Vec::new();
        for i in 0..132 {
            let density = [Density::Comfortable, Density::Compact, Density::Tight][i % 3];
            rt.state.window_ui.builds.view_us.set(0);
            #[cfg(feature = "perf")]
            let _ = rune::take_frame_phases();
            let start = Instant::now();
            rt.update(|st, _| st.app.density = density);
            rt.frame(1.0 / 60.0);
            if i >= 12 {
                samples.push(start.elapsed().as_micros());
                view_samples.push(rt.state.window_ui.builds.view_us.get());
                #[cfg(feature = "perf")]
                phases.push(rune::take_frame_phases());
            }
        }
        #[cfg(feature = "perf")]
        for (i, name) in ["view", "commit", "layout", "text", "paint", "apply"]
            .iter()
            .enumerate()
        {
            let mut cpu: Vec<_> = phases.iter().map(|frame| frame[rune::PHASES + i]).collect();
            cpu.sort_unstable_by(f64::total_cmp);
            eprintln!(
                "{view:?}: {name} CPU ms: p50={:.3} p95={:.3}",
                cpu[59], cpu[113]
            );
        }
        view_samples.sort_unstable();
        eprintln!(
            "{view:?}: root p50={} p95={} us; live nodes={} solver visits={} placed={} chrome builds={} columns={} rows={}",
            view_samples[59],
            view_samples[113],
            rt.stats.layout_total_nodes,
            rt.stats.layout_solver_visits,
            rt.stats.layout_placed_nodes,
            rt.state.window_ui.builds.chrome.get(),
            rt.state.transcript_inputs.columns.get(),
            rt.state.transcript_inputs.rows.get()
        );
        samples.sort_unstable();
        eprintln!(
            "{view:?}: density reflow us: p50={} p95={} p99={} max={}",
            samples[59], samples[113], samples[118], samples[119]
        );
        if samples[118] > worst.1 {
            worst = (view, samples[118]);
        }
    }
    if std::env::var("PP_DESKTOP_PERF_GATE").as_deref() == Ok("1") {
        let (view, p99) = worst;
        assert!(
            p99 < 12_000,
            "{view:?} density p99: {p99} us, expected < 12000"
        );
    }
}

fn collect(rt: &Runtime<DesktopState>) -> Vec<Item> {
    let els: Vec<_> = rt.elements().into_iter().filter(|e| !e.exiting).collect();
    let mut used = vec![false; els.len()];
    let mut items = Vec::new();
    for issue in rt.a11y_audit() {
        let kind = match issue.rule {
            A11yAuditRule::UnnamedControl => Kind::Unnamed,
            A11yAuditRule::LabelInNameMismatch => Kind::LabelIn,
            A11yAuditRule::SmallTarget => Kind::Small,
            A11yAuditRule::FocusRoleMismatch => Kind::FocusRole,
            A11yAuditRule::UnnamedImage => Kind::Img,
            A11yAuditRule::DuplicateSiblingName => Kind::Dup,
            _ => continue,
        };
        let key = match issue.key {
            Some(k) => k,
            None => {
                // The audit gives no path: take the first unkeyed element of the same role (and
                // the same hit size for `SmallTarget`) that no other issue took.
                let size = issue
                    .detail
                    .strip_prefix("hit target ")
                    .and_then(|d| d.split(' ').next())
                    .and_then(|d| d.split_once('x'))
                    .and_then(|(w, h)| Some((w.parse::<f32>().ok()?, h.parse::<f32>().ok()?)));
                let found = els
                    .iter()
                    .enumerate()
                    .filter(|(i, e)| !used[*i] && e.key.is_none() && e.role == issue.role)
                    .map(|(i, e)| {
                        let off = size.map_or(0.0, |(w, h)| {
                            (e.target[2] - w).abs() + (e.target[3] - h).abs()
                        });
                        (i, off)
                    })
                    .filter(|(_, d)| *d < 0.25)
                    .min_by(|a, b| a.1.total_cmp(&b.1))
                    .map(|(i, _)| i);
                found.map_or_else(String::new, |i| {
                    used[i] = true;
                    nearest_key(&els[i].path)
                })
            }
        };
        items.push(Item { kind, key });
    }
    for e in &els {
        if !e.disabled
            && !e.inert
            && !e.focusable
            && e.visible[2] > 0.0
            && e.visible[3] > 0.0
            && INTERACTIVE_ROLES.contains(&e.role)
        {
            let key = e.key.clone().unwrap_or_else(|| nearest_key(&e.path));
            items.push(Item {
                kind: Kind::Raw,
                key,
            });
        }
    }
    items
}

type Cell = Arc<OnceLock<Arc<Vec<Item>>>>;
type Cache = Mutex<HashMap<(View, u32, u32), Cell>>;

/// The items of `view` at `size`. Each (view, size) renders once per test binary, so the
/// package tests share the renders.
fn items(view: View, size: (f32, f32)) -> Arc<Vec<Item>> {
    static CACHE: OnceLock<Cache> = OnceLock::new();
    let cell: Cell = {
        let mut map = CACHE
            .get_or_init(Default::default)
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        map.entry((view, size.0 as u32, size.1 as u32))
            .or_default()
            .clone()
    };
    cell.get_or_init(|| Arc::new(render(view, size))).clone()
}

/// Renders `cells` 4 at a time, so a test with many views stays short.
fn prefetch(cells: &[(View, (f32, f32))]) {
    for chunk in cells.chunks(4) {
        std::thread::scope(|scope| {
            for &(view, size) in chunk {
                scope.spawn(move || items(view, size));
            }
        });
    }
}

fn tally<'a>(it: impl Iterator<Item = &'a Item>) -> Counts {
    let mut c = Counts::default();
    for i in it {
        match i.kind {
            Kind::Unnamed => c.unnamed_control += 1,
            Kind::LabelIn => c.label_in_name += 1,
            Kind::Small => c.small_target += 1,
            Kind::FocusRole => c.focus_role += 1,
            Kind::Img => c.unnamed_image += 1,
            Kind::Dup => c.duplicate_name += 1,
            Kind::Raw => c.raw_hit_no_focus += 1,
        }
    }
    c
}

/// All counts of `view` at `size`.
pub(crate) fn measure(view: View, size: (f32, f32)) -> Counts {
    tally(items(view, size).iter())
}

/// The counts of `view` at `size` whose element key starts with one of `prefixes`.
pub(crate) fn measure_prefixes(view: View, size: (f32, f32), prefixes: &[&str]) -> Counts {
    tally(
        items(view, size)
            .iter()
            .filter(|i| prefixes.iter().any(|p| i.key.starts_with(p))),
    )
}

/// The counts of `view` at `size` that no package prefix matches.
fn measure_other(view: View, size: (f32, f32)) -> Counts {
    tally(
        items(view, size)
            .iter()
            .filter(|i| package_of(&i.key).is_none()),
    )
}

fn package_of(key: &str) -> Option<&'static str> {
    PACKAGES
        .iter()
        .find(|(_, p)| p.prefixes.iter().any(|pre| key.starts_with(pre)))
        .map(|(name, _)| *name)
}

fn assert_within(label: &str, got: Counts, budget: Counts) {
    let over: Vec<String> = [
        ("UnnamedControl", got.unnamed_control, budget.unnamed_control),
        ("LabelInNameMismatch", got.label_in_name, budget.label_in_name),
        ("SmallTarget", got.small_target, budget.small_target),
        ("FocusRoleMismatch", got.focus_role, budget.focus_role),
        ("UnnamedImage", got.unnamed_image, budget.unnamed_image),
        ("DuplicateSiblingName", got.duplicate_name, budget.duplicate_name),
        ("raw hit with no focus", got.raw_hit_no_focus, budget.raw_hit_no_focus),
    ]
    .into_iter()
    .filter(|(_, g, b)| g > b)
    .map(|(name, g, b)| format!("{name}: {g} > budget {b}"))
    .collect();
    assert!(
        over.is_empty(),
        "WP-40 a11y budget [{label}] exceeded: {over:?}; all counts {got:?}. \
         Fix the new issue (T-74 helpers), do not raise the budget."
    );
}

const fn budget(
    unnamed_control: usize,
    label_in_name: usize,
    small_target: usize,
    focus_role: usize,
    unnamed_image: usize,
    duplicate_name: usize,
    raw_hit_no_focus: usize,
) -> Counts {
    Counts {
        unnamed_control,
        label_in_name,
        small_target,
        focus_role,
        unnamed_image,
        duplicate_name,
        raw_hit_no_focus,
    }
}

const WIDE: (f32, f32) = (1280.0, 800.0);
const SMALL: (f32, f32) = (800.0, 600.0);

type Row = (View, (f32, f32), Counts);

/// The budget of 1 fix package: the element keys it owns, and its counts per view.
pub(crate) struct PkgBudget {
    prefixes: &'static [&'static str],
    rows: &'static [Row],
}

// BUDGETS-BEGIN
// A11Y-1
const BUDGET_A11Y_1: PkgBudget = PkgBudget {
    prefixes: &["home-"],
    rows: &[
        (View::Home, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::Home, SMALL, budget(0, 0, 0, 0, 0, 0, 0)),
    ],
};

// A11Y-2
const BUDGET_A11Y_2: PkgBudget = PkgBudget {
    prefixes: &["sidebar-tab-", "sidebar-tag-filter-btn", "sidebar-launcher-btn"],
    rows: &[
        (View::Home, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::Home, SMALL, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::Session, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::Session, SMALL, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::RunningBoard, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::RunningBoard, SMALL, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::SidebarSelect, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::InspectorFiles, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::InspectorChanges, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::InspectorPeople, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::InspectorPeeks, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::InspectorSubagents, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::InspectorRunning, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::InspectorBrowser, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::InspectorPip, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::InspectorDesign, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::SubagentsBoard, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::SessionIndex, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::TeamBar, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::ComposerBars, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
    ],
};

// A11Y-3
const BUDGET_A11Y_3: PkgBudget = PkgBudget {
    prefixes: &["sess-chk-", "sess-more-", "sess-fam-", "sess-tag-", "sec-"],
    rows: &[
        (View::Home, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::Home, SMALL, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::Session, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::Session, SMALL, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::RunningBoard, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::RunningBoard, SMALL, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::SidebarSelect, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::InspectorFiles, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::InspectorChanges, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::InspectorPeople, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::InspectorPeeks, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::InspectorSubagents, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::InspectorRunning, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::InspectorBrowser, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::InspectorPip, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::InspectorDesign, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::SubagentsBoard, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::SessionIndex, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::TeamBar, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::ComposerBars, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
    ],
};

// A11Y-4
const BUDGET_A11Y_4: PkgBudget = PkgBudget {
    prefixes: &["primary-appr-", "primary-ask-", "primary-liveline-"],
    rows: &[
        (View::Session, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::Session, SMALL, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::SidebarSelect, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::InspectorFiles, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::InspectorChanges, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::InspectorPeople, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::InspectorPeeks, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::InspectorSubagents, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::InspectorRunning, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::InspectorBrowser, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::InspectorPip, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::InspectorDesign, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::TeamBar, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::ComposerBars, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
    ],
};

// A11Y-5
const BUDGET_A11Y_5: PkgBudget = PkgBudget {
    prefixes: &["primary-user-", "primary-ag-", "primary-act-", "primary-eimg-", "primary-agent-"],
    rows: &[
        (View::Session, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::Session, SMALL, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::SidebarSelect, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::InspectorFiles, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::InspectorChanges, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::InspectorPeople, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::InspectorPeeks, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::InspectorSubagents, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::InspectorRunning, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::InspectorBrowser, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::InspectorPip, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::InspectorDesign, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::TeamBar, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::ComposerBars, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
    ],
};

// A11Y-6
const BUDGET_A11Y_6: PkgBudget = PkgBudget {
    prefixes: &["insp-tab-", "insp-close"],
    rows: &[
        (View::InspectorFiles, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::InspectorChanges, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::InspectorPeople, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::InspectorPeeks, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::InspectorSubagents, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::InspectorRunning, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::InspectorBrowser, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::InspectorPip, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::InspectorDesign, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
    ],
};

// A11Y-7
const BUDGET_A11Y_7: PkgBudget = PkgBudget {
    prefixes: &["chg-", "changes-", "diff-", "open-", "revert-", "all", "All", "toggle"],
    rows: &[
        (View::InspectorChanges, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
    ],
};

// A11Y-8
const BUDGET_A11Y_8: PkgBudget = PkgBudget {
    prefixes: &[
        "people-",
        "chat-quote-",
        "running-sess-",
        "subagent-card-",
        "subagent-open-",
        "file-viewer-",
    ],
    rows: &[
        (View::InspectorFiles, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::InspectorPeople, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::InspectorSubagents, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::InspectorRunning, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
    ],
};

// A11Y-9
const BUDGET_A11Y_9: PkgBudget = PkgBudget {
    prefixes: &["browser-", "design-"],
    rows: &[
        (View::InspectorBrowser, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::InspectorDesign, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
    ],
};

// A11Y-10
const BUDGET_A11Y_10: PkgBudget = PkgBudget {
    prefixes: &[
        "sub-filter-",
        "sub-tile-",
        "sub-cell-",
        "sub-detail-",
        "sub-group-title-",
        "team-bar-",
        "team-row-",
    ],
    rows: &[
        (View::Session, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::Session, SMALL, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::SidebarSelect, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::InspectorFiles, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::InspectorChanges, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::InspectorPeople, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::InspectorPeeks, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::InspectorSubagents, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::InspectorRunning, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::InspectorBrowser, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::InspectorPip, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::InspectorDesign, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::SubagentsBoard, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::TeamBar, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::ComposerBars, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
    ],
};

// A11Y-11
const BUDGET_A11Y_11: PkgBudget = PkgBudget {
    prefixes: &[
        "running-tl-",
        "running-matrix-",
        "running-appr-review-",
        "running-win-",
        "running-working-",
        "family-scope-",
    ],
    rows: &[
        (View::RunningBoard, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::RunningBoard, SMALL, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::SessionIndex, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
    ],
};

// A11Y-12
const BUDGET_A11Y_12: PkgBudget = PkgBudget {
    prefixes: &["ext-", "modal-close-", "sess-txt-"],
    rows: &[
        (View::Extensions, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::Artifacts, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::PiSessions, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::SessionInstructions, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
    ],
};

// A11Y-13
const BUDGET_A11Y_13: PkgBudget = PkgBudget {
    prefixes: &["look-card-", "pal-card-", "mem-", "appearance-"],
    rows: &[
        (View::Appearance, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::Memory, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
    ],
};

// A11Y-14
const BUDGET_A11Y_14: PkgBudget = PkgBudget {
    prefixes: &["launcher-"],
    rows: &[
        (View::Launcher, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
    ],
};

// A11Y-15
const BUDGET_A11Y_15: PkgBudget = PkgBudget {
    prefixes: &[
        "find-row-",
        "msg-act-",
        "msg-sheet-wt-toggle",
        "branch-local-",
        "connect-",
        "activity-board-",
        "new-session-worktree-toggle",
    ],
    rows: &[
        (View::NewSession, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::NewSession, SMALL, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::Find, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::MessageMenu, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::BranchPicker, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::Connect, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
    ],
};

// A11Y-16
const BUDGET_A11Y_16: PkgBudget = PkgBudget {
    prefixes: &["topbar-branch-", "topbar-worktree-", "status-"],
    rows: &[
        (View::Home, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::Home, SMALL, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::Session, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::Session, SMALL, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::RunningBoard, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::RunningBoard, SMALL, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::SidebarSelect, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::InspectorFiles, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::InspectorChanges, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::InspectorPeople, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::InspectorPeeks, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::InspectorSubagents, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::InspectorRunning, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::InspectorBrowser, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::InspectorPip, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::InspectorDesign, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::SubagentsBoard, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::SessionIndex, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::TeamBar, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
        (View::ComposerBars, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
    ],
};

// A11Y-18
const BUDGET_A11Y_18: PkgBudget = PkgBudget {
    prefixes: &["composer-quote-dismiss", "composer-held-bar", "held-", "pending-att-remove-"],
    rows: &[
        (View::ComposerBars, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
    ],
};

const PACKAGES: &[(&str, &PkgBudget)] = &[
    ("A11Y-1", &BUDGET_A11Y_1),
    ("A11Y-2", &BUDGET_A11Y_2),
    ("A11Y-3", &BUDGET_A11Y_3),
    ("A11Y-4", &BUDGET_A11Y_4),
    ("A11Y-5", &BUDGET_A11Y_5),
    ("A11Y-6", &BUDGET_A11Y_6),
    ("A11Y-7", &BUDGET_A11Y_7),
    ("A11Y-8", &BUDGET_A11Y_8),
    ("A11Y-9", &BUDGET_A11Y_9),
    ("A11Y-10", &BUDGET_A11Y_10),
    ("A11Y-11", &BUDGET_A11Y_11),
    ("A11Y-12", &BUDGET_A11Y_12),
    ("A11Y-13", &BUDGET_A11Y_13),
    ("A11Y-14", &BUDGET_A11Y_14),
    ("A11Y-15", &BUDGET_A11Y_15),
    ("A11Y-16", &BUDGET_A11Y_16),
    ("A11Y-18", &BUDGET_A11Y_18),
];

/// The issues that no package prefix matches. No fix package edits it.
const BUDGET_OTHER: &[Row] = &[
    (View::Home, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
    (View::Home, SMALL, budget(0, 0, 0, 0, 0, 0, 0)),
    (View::Session, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
    (View::Session, SMALL, budget(0, 0, 0, 0, 0, 0, 0)),
    (View::NewSession, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
    (View::NewSession, SMALL, budget(0, 0, 0, 0, 0, 0, 0)),
    (View::RunningBoard, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
    (View::RunningBoard, SMALL, budget(0, 0, 0, 0, 0, 0, 0)),
    (View::SidebarSelect, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
    (View::InspectorFiles, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
    (View::InspectorChanges, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
    (View::InspectorPeople, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
    (View::InspectorPeeks, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
    (View::InspectorSubagents, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
    (View::InspectorRunning, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
    (View::InspectorBrowser, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
    (View::InspectorPip, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
    (View::InspectorDesign, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
    (View::SubagentsBoard, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
    (View::SessionIndex, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
    (View::TeamBar, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
    (View::Launcher, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
    (View::Find, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
    (View::MessageMenu, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
    (View::BranchPicker, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
    (View::Connect, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
    (View::Appearance, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
    (View::Memory, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
    (View::Extensions, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
    (View::Artifacts, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
    (View::PiSessions, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
    (View::SessionInstructions, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
    (View::ComposerBars, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
    (View::Notifications, WIDE, budget(0, 0, 0, 0, 0, 0, 0)),
];
// BUDGETS-END

/// The WP-40 totals per view: the 4 budgets of `9fecd28`, before A11Y-0 split them.
const WP40_TOTALS: &[Row] = &[
    (View::Home, WIDE, budget(0, 0, 9, 0, 0, 0, 34)),
    (View::Home, SMALL, budget(0, 0, 9, 0, 0, 0, 26)),
    (View::Session, WIDE, budget(0, 0, 19, 0, 2, 0, 18)),
    (View::Session, SMALL, budget(0, 0, 19, 0, 2, 0, 17)),
    (View::NewSession, WIDE, budget(0, 0, 9, 0, 0, 0, 1)),
    (View::NewSession, SMALL, budget(0, 0, 9, 0, 0, 0, 1)),
    (View::RunningBoard, WIDE, budget(0, 5, 22, 0, 0, 0, 16)),
    (View::RunningBoard, SMALL, budget(0, 5, 22, 0, 0, 0, 16)),
];

fn size_label(size: (f32, f32)) -> String {
    format!("{}x{}", size.0, size.1)
}

fn check_pkg(name: &str, pkg: &PkgBudget) {
    prefetch(&pkg.rows.iter().map(|r| (r.0, r.1)).collect::<Vec<_>>());
    for &(view, size, b) in pkg.rows {
        let got = measure_prefixes(view, size, pkg.prefixes);
        assert_within(&format!("{name} {view:?} {}", size_label(size)), got, b);
    }
}

#[test]
fn wp40_a11y_budget_pkg_1() {
    check_pkg("A11Y-1", &BUDGET_A11Y_1);
}

#[test]
fn wp40_a11y_budget_pkg_2() {
    check_pkg("A11Y-2", &BUDGET_A11Y_2);
}

#[test]
fn wp40_a11y_budget_pkg_3() {
    check_pkg("A11Y-3", &BUDGET_A11Y_3);
}

#[test]
fn wp40_a11y_budget_pkg_4() {
    check_pkg("A11Y-4", &BUDGET_A11Y_4);
}

#[test]
fn wp40_a11y_budget_pkg_5() {
    check_pkg("A11Y-5", &BUDGET_A11Y_5);
}

#[test]
fn wp40_a11y_budget_pkg_6() {
    check_pkg("A11Y-6", &BUDGET_A11Y_6);
}

#[test]
fn wp40_a11y_budget_pkg_7() {
    check_pkg("A11Y-7", &BUDGET_A11Y_7);
}

#[test]
fn wp40_a11y_budget_pkg_8() {
    check_pkg("A11Y-8", &BUDGET_A11Y_8);
}

#[test]
fn wp40_a11y_budget_pkg_9() {
    check_pkg("A11Y-9", &BUDGET_A11Y_9);
}

#[test]
fn wp40_a11y_budget_pkg_10() {
    check_pkg("A11Y-10", &BUDGET_A11Y_10);
}

#[test]
fn wp40_a11y_budget_pkg_11() {
    check_pkg("A11Y-11", &BUDGET_A11Y_11);
}

#[test]
fn wp40_a11y_budget_pkg_12() {
    check_pkg("A11Y-12", &BUDGET_A11Y_12);
}

#[test]
fn wp40_a11y_budget_pkg_13() {
    check_pkg("A11Y-13", &BUDGET_A11Y_13);
}

#[test]
fn wp40_a11y_budget_pkg_14() {
    check_pkg("A11Y-14", &BUDGET_A11Y_14);
}

#[test]
fn wp40_a11y_budget_pkg_15() {
    check_pkg("A11Y-15", &BUDGET_A11Y_15);
}

#[test]
fn wp40_a11y_budget_pkg_16() {
    check_pkg("A11Y-16", &BUDGET_A11Y_16);
}

#[test]
fn wp40_a11y_budget_pkg_18() {
    check_pkg("A11Y-18", &BUDGET_A11Y_18);
}

/// Catch controls with a known prefix on a view outside their package's test matrix.
#[test]
fn wp40_a11y_whole_view_has_no_debt() {
    prefetch(&BUDGET_OTHER.iter().map(|r| (r.0, r.1)).collect::<Vec<_>>());
    let mut failures = Vec::new();
    for &(view, size, _) in BUDGET_OTHER {
        let issues = items(view, size);
        if !issues.is_empty() {
            failures.push(format!("{view:?} {}: {issues:?}", size_label(size)));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn wp40_a11y_budget_other() {
    let cells = ALL_VIEWS.iter().map(|&v| (v, WIDE));
    for (view, size) in cells.chain(WP40_VIEWS.iter().map(|&v| (v, SMALL))) {
        assert!(
            BUDGET_OTHER.iter().any(|r| r.0 == view && r.1 == size),
            "BUDGET_OTHER has no row for {view:?} {}",
            size_label(size)
        );
    }
    prefetch(&BUDGET_OTHER.iter().map(|r| (r.0, r.1)).collect::<Vec<_>>());
    for &(view, size, b) in BUDGET_OTHER {
        let got = measure_other(view, size);
        if got.small_target != 0 {
            let items = items(view, size);
            eprintln!(
                "{view:?} {}: {:?}",
                size_label(size),
                items
                    .iter()
                    .filter(|i| package_of(&i.key).is_none())
                    .collect::<Vec<_>>()
            );
        }
        assert_within(&format!("other {view:?} {}", size_label(size)), got, b);
    }
}

/// No key can match 2 packages: no prefix of one package starts with a prefix of another.
#[test]
fn a11y0_prefixes_are_disjoint() {
    for (i, (name_a, a)) in PACKAGES.iter().enumerate() {
        assert!(!a.rows.is_empty(), "{name_a} has no row");
        for pre_a in a.prefixes {
            assert!(!pre_a.is_empty(), "{name_a} has an empty prefix");
            for (name_b, b) in &PACKAGES[i + 1..] {
                for pre_b in b.prefixes {
                    assert!(
                        !pre_a.starts_with(pre_b) && !pre_b.starts_with(pre_a),
                        "prefix {pre_a:?} of {name_a} overlaps prefix {pre_b:?} of {name_b}"
                    );
                }
            }
        }
    }
}

/// The package rows and `BUDGET_OTHER` add up to the WP-40 totals: on `9fecd28` (A11Y-0) the
/// sum equals each total (Home 800x600 `Raw` is 25 against a budget of 26). A fix package lowers
/// the sum; no row may lift it above the WP-40 total.
#[test]
fn a11y0_sum_equals_wp40_totals() {
    for &(view, size, total) in WP40_TOTALS {
        let label = format!("{view:?} {}", size_label(size));
        let mut sum = Counts::default();
        for (_, pkg) in PACKAGES {
            for &(v, s, b) in pkg.rows {
                if v == view && s == size {
                    sum = sum.add(b);
                }
            }
        }
        let other = BUDGET_OTHER
            .iter()
            .find(|r| r.0 == view && r.1 == size)
            .unwrap_or_else(|| panic!("BUDGET_OTHER has no row for {label}"));
        sum = sum.add(other.2);
        assert_within(&format!("sum of the budgets of {label}"), sum, total);
        assert_within(&format!("audit of {label}"), measure(view, size), sum);
    }
}
