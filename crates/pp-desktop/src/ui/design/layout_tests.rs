//! Headless layout tests for Design Studio (L-007): at an inspector width of 420 pt (and
//! narrower), every toolbar button, version row action, and empty-state paragraph must stay
//! inside the pane.

use std::collections::HashMap;

use pp_protocol::types::{
    DesignArtifactSummary, DesignCheckFinding, DesignCheckReport, DesignCheckResponse,
    DesignCheckSummary, DesignComment, DesignCommentResolved, DesignCommentTarget,
    DesignComponentSpec, DesignDetailResponse, DesignExportResponse, DesignResolvedToken,
    DesignSystemData, DesignSystemProblem, DesignSystemResponse, DesignTokenModeValue,
    DesignVersionMeta,
};
use pp_state::InspectorTab;
use rune::{Cx, El, Env, Runtime, col};

use crate::app_state::{DesignTab, DesktopState};
use crate::text_flow::check::{assert_no_horizontal_overflow, rect_of};
use crate::theme_kit::build_kit_cached_for_state;

use super::render_design_studio;

mod preview_tests;
mod real_server;

const INSPECTOR_W: f32 = 420.0;
const PANE_KEY: &str = "design-test-pane";
const TOL: f32 = 1.0;

const LONG_TOKEN: &str = "very-long-unbroken-server-token-segment-0123456789abcdef-\
    0123456789abcdef-that-must-wrap-or-truncate-inside-a-narrow-pane";

fn render_in_pane(s: &DesktopState, _cx: &mut Cx<DesktopState>) -> El {
    let k = build_kit_cached_for_state(s);
    let width = s.inspector_pane.width();
    col()
        .key(PANE_KEY)
        .w(width)
        .h_full()
        .min_h(0.0)
        .child(render_design_studio(s, &k))
}

fn run_studio_at(mut st: DesktopState, width: f32, height: f32) -> Runtime<DesktopState> {
    st.inspector_pane.set_width(width);
    let mut rt = Runtime::new(
        st,
        render_in_pane,
        (width.max(600.0), height),
        Env::new(true, 1.0),
    );
    for step in 0..4 {
        rt.frame(step as f64 * 0.5);
    }
    rt
}

fn run_full_window(st: DesktopState, viewport: (f32, f32)) -> Runtime<DesktopState> {
    let mut rt = Runtime::new(st, crate::ui::render_root, viewport, Env::new(true, 1.0));
    for step in 0..4 {
        rt.frame(step as f64 * 0.5);
    }
    rt
}

/// Asserts that no visible descendant of `pane_key` extends past the left or right edges of the
/// pane, and that no descendant overflows its own parent (`assert_no_horizontal_overflow`).
fn assert_fits_pane(rt: &Runtime<DesktopState>, pane_key: &str, label: &str) {
    assert_no_horizontal_overflow(rt, pane_key, label);

    let pane = rect_of(rt, pane_key);
    let pane_left = pane[0];
    let pane_right = pane[0] + pane[2];
    let all = rt.elements();

    let pane_idx = all
        .iter()
        .position(|e| !e.exiting && e.key.as_deref() == Some(pane_key))
        .expect("pane element exists");

    let mut violations = Vec::new();
    for (idx, e) in all.iter().enumerate() {
        if idx == pane_idx || e.exiting || e.rect[2] <= 0.0 || e.rect[3] <= 0.0 || e.virtual_extent
        {
            continue;
        }
        // Only inspect descendants of `pane_idx` that are not inside horizontal scrollers.
        let mut cur = e.parent;
        let mut inside_pane = false;
        let mut in_scroll_x = false;
        while let Some(pi) = cur {
            if all[pi].scroll_axes[0] {
                in_scroll_x = true;
            }
            if pi == pane_idx {
                inside_pane = true;
                break;
            }
            cur = all[pi].parent;
        }
        if !inside_pane || in_scroll_x {
            continue;
        }
        let left = e.rect[0];
        let right = e.rect[0] + e.rect[2];
        if left < pane_left - TOL || right > pane_right + TOL {
            violations.push(format!(
                "key={:?} text={:?} rect={:?} outside pane [{pane_left:.1}, {pane_right:.1}] ({})",
                e.key,
                e.text.as_deref().map(|t| &t[..t.len().min(48)]),
                e.rect,
                e.path
            ));
        }
    }

    assert!(
        violations.is_empty(),
        "{label}: {} child rect(s) left the {pane_key} ({:.1} pt):\n{}",
        violations.len(),
        pane[2],
        violations.join("\n")
    );
}

fn seeded_design_state(long_strings: bool) -> DesktopState {
    let mut s = DesktopState::new_with_demo(None, None, true);
    s.apply_scene("chat");
    let conv_id = s.app.active_session.unwrap_or(101);
    s.app.rooms.entry(conv_id).or_default();
    s.app.inspector = InspectorTab::Design;
    s.inspector_pane.set_width(INSPECTOR_W);

    let title_suffix = if long_strings {
        format!(" {LONG_TOKEN}")
    } else {
        String::new()
    };
    let group_name = if long_strings {
        format!("hero-{LONG_TOKEN}")
    } else {
        "hero".to_string()
    };

    s.design.artifacts_by_room.insert(
        conv_id,
        vec![
            DesignArtifactSummary {
                id: "landing".into(),
                title: format!("Coffee landing page{title_suffix}"),
                group: None,
                kind: "page".into(),
                versions: vec![
                    DesignVersionMeta {
                        version: 1,
                        size: 2_400,
                        created_at: 1_765_000_000_000,
                        restored_from: None,
                    },
                    DesignVersionMeta {
                        version: 2,
                        size: 3_120,
                        created_at: 1_765_000_060_000,
                        restored_from: Some(1),
                    },
                    DesignVersionMeta {
                        version: 3,
                        size: 3_840,
                        created_at: 1_765_000_120_000,
                        restored_from: None,
                    },
                ],
            },
            DesignArtifactSummary {
                id: "pitch".into(),
                title: format!("Pitch deck{title_suffix}"),
                group: None,
                kind: "deck".into(),
                versions: vec![DesignVersionMeta {
                    version: 1,
                    size: 4_096,
                    created_at: 1_765_000_000_000,
                    restored_from: None,
                }],
            },
            DesignArtifactSummary {
                id: "hero-a".into(),
                title: format!("Hero A{title_suffix}"),
                group: Some(group_name.clone()),
                kind: "page".into(),
                versions: vec![DesignVersionMeta {
                    version: 1,
                    size: 1_800,
                    created_at: 1_765_000_000_000,
                    restored_from: None,
                }],
            },
            DesignArtifactSummary {
                id: "hero-b".into(),
                title: format!("Hero B{title_suffix}"),
                group: Some(group_name.clone()),
                kind: "page".into(),
                versions: vec![DesignVersionMeta {
                    version: 1,
                    size: 1_900,
                    created_at: 1_765_000_000_000,
                    restored_from: None,
                }],
            },
            DesignArtifactSummary {
                id: "hero-c".into(),
                title: format!("Hero C{title_suffix}"),
                group: Some(group_name),
                kind: "page".into(),
                versions: vec![DesignVersionMeta {
                    version: 1,
                    size: 2_100,
                    created_at: 1_765_000_000_000,
                    restored_from: None,
                }],
            },
        ],
    );
    s.design.selected_artifact = Some("landing".into());
    s.design.selected_version = Some(3);
    s
}

#[test]
fn design_picker_uses_only_one_row_for_one_artifact() {
    let mut s = seeded_design_state(false);
    let conv_id = s.app.active_session.unwrap();
    s.app.rooms.get_mut(&conv_id).unwrap().artifacts.clear();
    s.design
        .artifacts_by_room
        .get_mut(&conv_id)
        .unwrap()
        .truncate(1);
    let rt = run_studio_at(s, INSPECTOR_W, 600.0);
    let picker = rect_of(&rt, "design-artifact-picker");
    let pill = rect_of(&rt, "design-pick-landing");
    assert!(picker[3] >= pill[3] && picker[3] < 2.0 * pill[3]);
}

#[test]
fn design_picker_shows_two_rows_and_scrolls_to_keyboard_focus_at_both_scales() {
    const PICKER: &str = "design-artifact-picker";
    for font_size in [14.0, 28.0] {
        let mut s = seeded_design_state(true);
        s.app.font_size = font_size;
        let k = build_kit_cached_for_state(&s);
        let ring = k
            .metrics
            .focus_ring
            .unwrap_or_else(|| rune_kit::FocusRingMetrics::kit(&k));
        let margin = ring.width + ring.offset;
        let mut rt = run_studio_at(s, 320.0, 600.0);
        assert_no_horizontal_overflow(&rt, PICKER, "long artifact labels");
        let picker = rect_of(&rt, PICKER);
        let mut rows = Vec::new();
        for id in ["landing", "pitch", "hero-a", "hero-b", "hero-c"] {
            let rect = rect_of(&rt, &format!("design-pick-{id}"));
            assert!(rect[3] >= k.caption().line_height, "{font_size}pt: {id} {rect:?}");
            if rows.last() != Some(&rect[1]) {
                rows.push(rect[1]);
            }
        }
        let bottom = picker[1] + picker[3];
        let pill_h = rect_of(&rt, "design-pick-landing")[3];
        assert!(
            rows.len() >= 3 && rows[1] + pill_h <= bottom + TOL && rows[2] >= bottom - TOL,
            "{font_size}pt: expected 2 full rows in {picker:?}, got {rows:?} with height {pill_h}"
        );
        assert!(rt.scroll_max_f64(PICKER).unwrap().1 > 0.0);

        let mut clock = 2.0;
        assert!(t138_tab_until_focused(
            &mut rt,
            "design-pick-landing",
            &mut clock
        ));
        for id in ["pitch", "hero-a", "hero-b", "hero-c"] {
            a11y9_press_key(&mut rt, rune::Key::Tab, &mut clock);
            let key = format!("design-pick-{id}");
            assert_eq!(rt.presented_focus_key(), Some(key.as_str()));
        }
        for _ in 0..16 {
            clock += 0.05;
            rt.frame(clock);
        }
        let last = rect_of(&rt, "design-pick-hero-c");
        assert!(rt.scroll_offset_f64(PICKER).unwrap().1 > 0.0);
        assert!(
            last[1] - margin >= picker[1] - TOL && last[1] + last[3] + margin <= bottom + TOL,
            "{font_size}pt: picker {picker:?} clips the focused pill {last:?} or its ring"
        );
        assert!(t138_has_kit_focus_ring(&mut rt, clock, k.c.border_focus));
        a11y9_press_key(&mut rt, rune::Key::Enter, &mut clock);
        assert_eq!(rt.state.design.selected_artifact.as_deref(), Some("hero-c"));
        assert_eq!(rt.presented_focus_key(), Some("design-pick-hero-c"));
    }
}

#[test]
fn design_studio_all_tabs_fit_420pt_pane_for_empty_and_seeded_states() {
    // 1. No active session
    {
        let mut s = DesktopState::new_with_demo(None, None, true);
        s.app.active_session = None;
        let rt = run_studio_at(s, INSPECTOR_W, 900.0);
        assert_fits_pane(&rt, PANE_KEY, "no-session at 420pt");
    }

    // 2. Active session with zero artifacts (all 5 empty states)
    for tab in [
        DesignTab::Canvas,
        DesignTab::Versions,
        DesignTab::Comments,
        DesignTab::System,
        DesignTab::Check,
    ] {
        let mut s = DesktopState::new_with_demo(None, None, true);
        s.apply_scene("chat");
        let conv_id = s.app.active_session.unwrap_or(101);
        s.design.artifacts_by_room.insert(conv_id, Vec::new());
        if let Some(room) = s.app.rooms.get_mut(&conv_id) {
            room.artifacts.clear();
        }
        s.design.tab = tab;
        if tab == DesignTab::System {
            s.design.system_by_room.insert(
                conv_id,
                DesignSystemResponse {
                    system: None,
                    legacy: Some(12_800),
                    ..Default::default()
                },
            );
        }
        let rt = run_studio_at(s, INSPECTOR_W, 900.0);
        assert_fits_pane(&rt, PANE_KEY, &format!("empty {tab:?} at 420pt"));
    }

    // 3. Seeded artifacts with empty System & unrun Check (exact L-007 setup)
    for tab in [
        DesignTab::Canvas,
        DesignTab::Versions,
        DesignTab::Comments,
        DesignTab::System,
        DesignTab::Check,
    ] {
        let mut s = seeded_design_state(false);
        s.design.tab = tab;
        let rt = run_studio_at(s, INSPECTOR_W, 1200.0);
        assert_fits_pane(&rt, PANE_KEY, &format!("seeded {tab:?} at 420pt"));

        // Verify header actions stay inside the 420 pt pane with non-zero width.
        // Inside the inspector, `design-hdr-close` is omitted (SC-06) because the inspector
        // header already provides `insp-close`.
        let pane = rect_of(&rt, PANE_KEY);
        for key in ["design-hdr-refresh", "design-hdr-browser"] {
            let r = rect_of(&rt, key);
            assert!(r[2] > 0.0, "{tab:?}: {key} must have positive width");
            assert!(
                r[0] + r[2] <= pane[0] + pane[2] + TOL,
                "{tab:?}: {key} {r:?} leaves pane {pane:?}"
            );
        }
        assert!(
            !rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("design-hdr-close")),
            "{tab:?}: SC-06 `design-hdr-close` must be hidden inside the inspector"
        );

        if tab == DesignTab::Canvas {
            let export_btn = rect_of(&rt, "design-exp-png");
            assert!(
                export_btn[0] + export_btn[2] <= pane[0] + pane[2] + TOL,
                "Export button {export_btn:?} leaves pane {pane:?}"
            );
        }
        if tab == DesignTab::Versions {
            for key in [
                "design-ver-preview-3",
                "design-ver-preview-2",
                "design-ver-restore-2",
                "design-ver-preview-1",
                "design-ver-restore-1",
            ] {
                let r = rect_of(&rt, key);
                assert!(
                    r[0] + r[2] <= pane[0] + pane[2] + TOL,
                    "Versions button {key} {r:?} leaves pane {pane:?}"
                );
            }
        }
    }
}

#[test]
fn design_studio_populated_and_long_server_text_fit_420pt_and_320pt() {
    for (width, long_strings) in [(INSPECTOR_W, true), (320.0, false)] {
        let mut base = seeded_design_state(long_strings);
        let conv_id = base.app.active_session.unwrap_or(101);
        base.design.selected_artifact = Some("hero-a".into());
        base.design.selected_version = Some(1);
        base.design.last_export = Some((
            conv_id,
            "hero-a".into(),
            Some(1),
            DesignExportResponse {
                name: format!("hero-a-desktop-{LONG_TOKEN}.png"),
                path: format!("exports/designs/{LONG_TOKEN}/hero-a.png"),
                relative: format!("designs/{LONG_TOKEN}/hero-a.png"),
                size: 48_120,
            },
        ));
        base.design.detail_by_key.insert(
            (conv_id, "hero-a".into()),
            DesignDetailResponse {
                comments: vec![
                    DesignComment {
                        id: "c1".into(),
                        version: 1,
                        text: format!(
                            "Tighten hero heading contrast and spacing around {LONG_TOKEN}"
                        ),
                        by: "u1".into(),
                        by_name: "Jordan Hallworth Reviewer Name".into(),
                        at: 1000,
                        resolved: None,
                        target: DesignCommentTarget {
                            selector: format!("main > section.hero > button.cta.{LONG_TOKEN}"),
                            ..Default::default()
                        },
                    },
                    DesignComment {
                        id: "c2".into(),
                        version: 1,
                        text: "Looks crisp after spacing tweak.".into(),
                        by: "u2".into(),
                        by_name: "Alex".into(),
                        at: 2000,
                        resolved: Some(DesignCommentResolved {
                            by: "u2".into(),
                            at: 2000,
                        }),
                        target: DesignCommentTarget::default(),
                    },
                ],
                tweaks: None,
                accepted: HashMap::new(),
            },
        );

        let mut modes = HashMap::new();
        modes.insert(
            "light".into(),
            DesignTokenModeValue {
                css: "#e85d3c".into(),
                hex: Some("#e85d3c".into()),
                ..Default::default()
            },
        );
        let mut scale_modes = HashMap::new();
        scale_modes.insert(
            "light".into(),
            DesignTokenModeValue {
                css: format!("clamp(1.25rem, 2vw, 2.5rem) /* {LONG_TOKEN} */"),
                ..Default::default()
            },
        );
        base.design.system_by_room.insert(
            conv_id,
            DesignSystemResponse {
                system: Some(DesignSystemData {
                    name: format!("Pocket Design System {LONG_TOKEN}"),
                    description: Some(format!(
                        "Shared semantic color, typography, and spacing rules for {LONG_TOKEN}"
                    )),
                    modes: vec!["light".into(), "dark".into()],
                    tokens: vec![
                        DesignResolvedToken {
                            name: format!("color.brand.primary.{LONG_TOKEN}"),
                            css_var: "--color-brand".into(),
                            token_type: "color".into(),
                            tier: "semantic".into(),
                            modes,
                            ..Default::default()
                        },
                        DesignResolvedToken {
                            name: format!("typography.heading.display.{LONG_TOKEN}"),
                            css_var: "--font-display".into(),
                            token_type: "dimension".into(),
                            tier: "semantic".into(),
                            modes: scale_modes,
                            ..Default::default()
                        },
                    ],
                    components: vec![DesignComponentSpec {
                        slug: format!("primary-action-button-{LONG_TOKEN}"),
                        name: format!("Primary Action Button {LONG_TOKEN}"),
                        description: format!(
                            "High-emphasis trigger used for primary actions across {LONG_TOKEN}"
                        ),
                        states: vec![
                            "default".into(),
                            "hover".into(),
                            "focus-visible".into(),
                            "disabled".into(),
                        ],
                        tokens: vec!["color.brand".into()],
                    }],
                    guidelines: format!(
                        "Keep interactive hit targets >= 24pt and ensure text wraps cleanly: {LONG_TOKEN}"
                    ),
                    problems: vec![DesignSystemProblem {
                        level: "warning".into(),
                        file: Some("tokens.json".into()),
                        token: Some("color.brand".into()),
                        message: format!(
                            "Token alias cycle detected while resolving {LONG_TOKEN}"
                        ),
                        fix: None,
                    }],
                    ..Default::default()
                }),
                ..Default::default()
            },
        );

        base.design.check = Some(crate::app_state::DesignCheck {
            target: base.design_check_target(conv_id, "hero-a", 1),
            result: Some(Ok(DesignCheckResponse {
                id: "hero-a".into(),
                version: 1,
                report: DesignCheckReport {
                    color_scheme: "dark".into(),
                    without_system: true,
                    findings: vec![
                        DesignCheckFinding {
                            id: Some("contrast-1".into()),
                            rule: "contrast".into(),
                            level: "error".into(),
                            selector: format!("section.hero > button.cta.{LONG_TOKEN}"),
                            pid: Some("signup".into()),
                            value: Some(format!("var(--color-{LONG_TOKEN})")),
                            suggestion: Some(format!("--color-brand-{LONG_TOKEN}")),
                            message: format!(
                                "Foreground contrast ratio 2.8:1 is below 4.5:1 on {LONG_TOKEN}"
                            ),
                            fixable: true,
                            ..Default::default()
                        },
                        DesignCheckFinding {
                            id: Some("tap-2".into()),
                            rule: "tap-target".into(),
                            level: "warning".into(),
                            selector: "nav a.small".into(),
                            suggestion: Some("--space-hit-min".into()),
                            message: "Control height 18px is below the 24px minimum.".into(),
                            fixable: false,
                            ..Default::default()
                        },
                    ],
                    accepted: vec![DesignCheckFinding {
                        id: Some("acc-1".into()),
                        rule: "heading-order".into(),
                        level: "warning".into(),
                        selector: "footer h4".into(),
                        suggestion: None,
                        message: "Footer heading skips h3 intentionally.".into(),
                        fixable: false,
                        ..Default::default()
                    }],
                    summary: DesignCheckSummary {
                        errors: 1,
                        warnings: 1,
                        elements: 42,
                        ..Default::default()
                    },
                    ..Default::default()
                },
            })),
        });

        for tab in [
            DesignTab::Canvas,
            DesignTab::Versions,
            DesignTab::Comments,
            DesignTab::System,
            DesignTab::Check,
        ] {
            let mut st = seeded_design_state(long_strings);
            st.design.tab = tab;
            st.design.selected_artifact = base.design.selected_artifact.clone();
            st.design.selected_version = base.design.selected_version;
            st.design.last_export = base.design.last_export.clone();
            st.design.detail_by_key = base.design.detail_by_key.clone();
            st.design.system_by_room = base.design.system_by_room.clone();
            st.design.check = base.design.check.clone();

            let rt = run_studio_at(st, width, 1600.0);
            assert_fits_pane(
                &rt,
                PANE_KEY,
                &format!("populated {tab:?} at {width:.0}pt (long={long_strings})"),
            );
            if tab == DesignTab::Check {
                let elements = rt.elements();
                for expected in [
                    format!("Selector: section.hero > button.cta.{LONG_TOKEN}"),
                    "data-pid: signup".into(),
                    format!("Value: var(--color-{LONG_TOKEN})"),
                    format!("Suggestion: --color-brand-{LONG_TOKEN}"),
                    "Selector: footer h4".into(),
                ] {
                    assert!(
                        elements
                            .iter()
                            .any(|el| !el.exiting && el.text.as_deref() == Some(expected.as_str())),
                        "missing: {expected}"
                    );
                }
            }
        }
    }
}

#[test]
fn design_studio_in_full_1280x800_window_with_420pt_inspector_has_no_overflow() {
    for tab in [
        DesignTab::Canvas,
        DesignTab::Versions,
        DesignTab::Comments,
        DesignTab::System,
        DesignTab::Check,
    ] {
        let mut s = seeded_design_state(false);
        s.design.tab = tab;
        let conv_id = s.app.active_session.unwrap_or(101);
        let rt = run_full_window(s, (1280.0, 800.0));
        let studio_key = format!("design-studio-{conv_id}");
        assert_fits_pane(&rt, &studio_key, &format!("1280x800 full {tab:?}"));
        assert_no_horizontal_overflow(&rt, "inspector-slot", &format!("1280x800 insp {tab:?}"));

        // Inspector close button stays on-screen (<= 1280); Design Studio's own close button is
        // omitted while embedded in the inspector (SC-06).
        let insp_close = rect_of(&rt, "insp-close");
        assert!(
            insp_close[0] + insp_close[2] <= 1280.0 + TOL,
            "{tab:?}: inspector close button {insp_close:?} clipped off 1280 viewport"
        );
        assert!(
            !rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("design-hdr-close")),
            "{tab:?}: SC-06 `design-hdr-close` must not duplicate `insp-close`"
        );
    }
}

#[test]
fn t56_sc06_design_studio_in_inspector_has_one_close_button_and_keeps_close_fullscreen() {
    fn find_by_key<'a>(node: &'a serde_json::Value, wanted: &str) -> Option<&'a serde_json::Value> {
        if node.get("key").and_then(|v| v.as_str()) == Some(wanted) {
            return Some(node);
        }
        node.get("children")
            .and_then(|v| v.as_array())
            .and_then(|kids| kids.iter().find_map(|c| find_by_key(c, wanted)))
    }

    fn collect_named_close(node: &serde_json::Value, out: &mut Vec<(String, String)>) {
        let key = node
            .get("key")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let name = node
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        if name.to_ascii_lowercase().contains("close") {
            out.push((key, name));
        }
        if let Some(kids) = node.get("children").and_then(|v| v.as_array()) {
            for kid in kids {
                collect_named_close(kid, out);
            }
        }
    }

    // 1. Inside the inspector: only one element named "Close" (`insp-close`); no `design-hdr-close`.
    let s = seeded_design_state(false);
    let rt = run_full_window(s, (1280.0, 800.0));
    let a11y: serde_json::Value =
        serde_json::from_str(&rt.accessibility_json().to_string()).expect("a11y json");
    let insp = find_by_key(&a11y, "inspector-window").expect("inspector-window in a11y tree");
    let mut close_nodes = Vec::new();
    collect_named_close(insp, &mut close_nodes);
    assert_eq!(
        close_nodes.len(),
        1,
        "SC-06: Design Studio in inspector must expose exactly one Close button, got {close_nodes:?}"
    );
    assert_eq!(
        close_nodes[0].0, "insp-close",
        "SC-06: the sole Close button must be the inspector header's `insp-close`"
    );
    assert!(
        !rt.elements()
            .iter()
            .any(|e| !e.exiting && e.key.as_deref() == Some("design-hdr-close")),
        "SC-06: `design-hdr-close` must not render when Design Studio is inside the inspector"
    );

    // 2. Full screen / standalone (not inside the inspector): `design-hdr-close` stays visible.
    let mut standalone = seeded_design_state(false);
    standalone.app.inspector = InspectorTab::None;
    let rt_full = run_studio_at(standalone, 720.0, 800.0);
    let full_close = rect_of(&rt_full, "design-hdr-close");
    assert!(
        full_close[2] > 0.0 && full_close[3] > 0.0,
        "SC-06: standalone/full-screen Design Studio must keep `design-hdr-close`"
    );
}

#[inline(never)]
fn t138_seeded_preview_state() -> (DesktopState, u64, String) {
    let mut s = seeded_design_state(false);
    let conv_id = s.app.active_session.unwrap_or(101);
    s.design.tab = DesignTab::Canvas;
    let expected_key = format!("design:{conv_id}:landing:3:desktop");
    let cache = rune::ImageCache::new(std::sync::Arc::new(|| {}));
    let img = cache.rgba(16, 16, vec![180; 16 * 16 * 4]);
    s.decoded_images.insert(expected_key.clone(), img);
    (s, conv_id, expected_key)
}

#[inline(never)]
fn t138_check_preview_caption_at(viewport: (f32, f32), label: &str) {
    let (s, conv_id, expected_key) = t138_seeded_preview_state();
    let rt = run_full_window(s, viewport);
    let studio_key = format!("design-studio-{conv_id}");
    assert_fits_pane(&rt, &studio_key, label);
    assert_no_horizontal_overflow(&rt, "inspector-slot", label);

    let img_key = format!("design-preview-img-{expected_key}");
    let img_rect = rect_of(&rt, &img_key);
    assert!(
        img_rect[2] > 0.0 && img_rect[3] > 0.0,
        "{label}: preview image `{img_key}` must render with positive size"
    );

    const CAPTION: &str = "Static picture. Open in Browser to scroll, click and run it.";
    let bezel_rect = rect_of(&rt, "design-device-bezel");
    let caption_el = rt
        .elements()
        .into_iter()
        .find(|e| !e.exiting && e.text.as_deref() == Some(CAPTION))
        .unwrap_or_else(|| panic!("{label}: static preview must show caption `{CAPTION}`"));
    assert!(
        caption_el.rect[2] > 0.0 && caption_el.rect[3] > 0.0,
        "{label}: caption must have positive size, got {:?}",
        caption_el.rect
    );
    assert!(
        caption_el.rect[0] >= bezel_rect[0] - TOL
            && caption_el.rect[0] + caption_el.rect[2] <= bezel_rect[0] + bezel_rect[2] + TOL,
        "{label}: caption {:?} must stay inside bezel {:?}",
        caption_el.rect,
        bezel_rect
    );
}

#[inline(never)]
fn t138_check_preview_caption_narrow_pane(width: f32) {
    let (s, _conv_id, _expected_key) = t138_seeded_preview_state();
    let rt = run_studio_at(s, width, 900.0);
    let label = format!("P-219 static preview caption at {width:.0}pt pane");
    assert_fits_pane(&rt, PANE_KEY, &label);
    const CAPTION: &str = "Static picture. Open in Browser to scroll, click and run it.";
    let found = rt
        .elements()
        .into_iter()
        .any(|e| !e.exiting && e.text.as_deref() == Some(CAPTION));
    assert!(found, "{label}: caption must render in narrow pane too");
}

#[test]
fn long_decks_support_direct_slide_selection_without_exporting() {
    let mut s = seeded_design_state(false);
    let id = s.app.active_session.unwrap();
    s.app.user.role = "viewer".into();
    s.design.selected_artifact = Some("pitch".into());
    s.design.selected_version = Some(1);
    s.design
        .deck_slide_count_by_key
        .insert((id, "pitch".into(), 1), 50);
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    s.cmd_tx = Some(tx);
    s.app.demo_mode = false;
    let mut rt = run_studio_at(s, 320.0, 1600.0);
    assert_fits_pane(&rt, PANE_KEY, "50-slide deck");
    a11y9_assert_button(&rt, "design-deck-go", "Go to slide");
    rt.click("design-deck-number");
    let mut clock = 1.0;
    a11y9_press_key(&mut rt, rune::Key::Text("42".into()), &mut clock);
    a11y9_press_key(&mut rt, rune::Key::Enter, &mut clock);
    assert_eq!(rt.state.design.deck_slide, 42);
    rt.click("design-deck-number");
    a11y9_press_key(&mut rt, rune::Key::Text("51".into()), &mut clock);
    rt.click("design-deck-go");
    rt.frame(2.0);
    assert_eq!(rt.state.design.deck_slide, 42, "reject out-of-range input");
    while let Ok(cmd) = rx.try_recv() {
        assert!(
            matches!(
                cmd,
                crate::worker::BackendCommand::RenderDesign { point: None, .. }
            ),
            "navigation must only read previews"
        );
    }
}

#[test]
fn compare_zoom_scales_both_saved_previews_without_growing_the_inspector() {
    use crate::app_state::DesignZoom;
    for width in [320.0, 720.0] {
        let mut st = seeded_design_state(false);
        let id = st.app.active_session.unwrap();
        let cache = rune::ImageCache::new(std::sync::Arc::new(|| {}));
        for (version, w) in [(1, 480), (3, 640)] {
            st.decoded_images.insert(
                format!("design:{id}:landing:{version}:desktop"),
                cache.rgba(w, 400, vec![180; w as usize * 400 * 4]),
            );
        }
        st.open_design_compare(1, 3);
        let mut rt = run_studio_at(st, width, 1800.0);
        let before = rect_of(&rt, "design-compare-pane-before");
        rt.click("design-zoom-in");
        rt.frame(0.5);
        assert_eq!(rt.state.design.zoom, DesignZoom::Scale(1.25));
        for (side, w) in [("before", 600.0), ("after", 800.0)] {
            let key = format!("design-compare-zoom-{side}");
            let scroll = rt
                .elements()
                .into_iter()
                .find(|e| !e.exiting && e.key.as_deref() == Some(&key))
                .unwrap();
            assert_eq!(scroll.scroll_axes, [true, true]);
            assert!(scroll.rect[2] < w && scroll.rect[3] < 500.0);
            let rect = rect_of(&rt, &format!("{key}-image"));
            assert_eq!([rect[2], rect[3]], [w, 500.0]);
        }
        assert_eq!(before, rect_of(&rt, "design-compare-pane-before"));
        assert_fits_pane(&rt, PANE_KEY, "Zoomed Design Compare");
        rt.click("design-compare-swap");
        rt.frame(0.5);
        assert_eq!(rect_of(&rt, "design-compare-zoom-before-image")[2], 800.0);
        rt.click("design-zoom-fit");
        rt.frame(0.5);
        assert_eq!(rt.state.design.zoom, DesignZoom::Fit);
        assert!(!rt.elements().iter().any(|e| {
            !e.exiting
                && e.key
                    .as_deref()
                    .is_some_and(|key| key.starts_with("design-compare-zoom-"))
        }));
        assert_fits_pane(&rt, PANE_KEY, "Fit Design Compare");
    }
}

#[test]
fn design_starters_wait_for_a_successful_empty_response() {
    use crate::worker::BackendEvent;

    let mut st = seeded_design_state(false);
    let conv_id = st.app.active_session.unwrap();
    st.app.rooms.get_mut(&conv_id).unwrap().artifacts.clear();
    st.design.artifacts_by_room.clear();
    st.design.artifacts_loading = true;
    let mut rt = run_studio_at(st, 320.0, 900.0);
    let has = |rt: &Runtime<DesktopState>, key: &str| {
        rt.elements().iter().any(|e| !e.exiting && e.key.as_deref() == Some(key))
    };
    assert!(has(&rt, "design-artifacts-spinner"));
    assert!(!has(&rt, "design-starter-page"));
    rt.update(|s, _| {
        s.apply_backend_event(BackendEvent::DesignArtifactsFailed {
            conv_id,
            error: LONG_TOKEN.into(),
        });
    });
    rt.frame(2.0);
    assert!(has(&rt, "design-artifacts-error"));
    assert!(!has(&rt, "design-starter-page"));
    assert_fits_pane(&rt, PANE_KEY, "design list error");
    a11y9_assert_button(&rt, "design-hdr-refresh", "Retry");
    let mut clock = 2.0;
    assert!(t138_tab_until_focused(&mut rt, "design-hdr-refresh", &mut clock));
    a11y9_press_key(&mut rt, rune::Key::Enter, &mut clock);
    assert!(rt.state.design.artifacts_loading && rt.state.design.artifacts_error.is_none());
    rt.update(|s, _| {
        s.apply_backend_event(BackendEvent::DesignArtifactsLoaded { conv_id, artifacts: vec![] });
    });
    rt.frame(clock + 0.5);
    assert!(has(&rt, "design-starter-page"));
}

#[test]
fn review_drafts_are_scoped_and_only_the_current_comment_can_seed_a_text_edit() {
    use crate::worker::BackendCommand;
    let mut s = seeded_design_state(false);
    let id = s.app.active_session.unwrap();
    let key = (id, "landing".to_string(), 3);
    s.design.tab = DesignTab::Comments;
    s.design.detail_by_key.insert(
        (id, "landing".into()),
        DesignDetailResponse {
            comments: [1, 3]
                .into_iter()
                .map(|version| DesignComment {
                    version,
                    id: format!("title-{version}"),
                    text: "Make this clearer".into(),
                    target: DesignCommentTarget {
                        selector: "h1".into(),
                        pid: Some("hero-title".into()),
                        text: "Old title".into(),
                        ..Default::default()
                    },
                    ..Default::default()
                })
                .collect(),
            tweaks: None,
            accepted: HashMap::new(),
        },
    );
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    s.cmd_tx = Some(tx);
    s.app.demo_mode = false;
    let mut rt = run_studio_at(s, 320.0, 1800.0);
    let has = |rt: &Runtime<DesktopState>, key: &str| {
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.key.as_deref() == Some(key))
    };
    let type_text = |rt: &mut Runtime<DesktopState>, value: &str| {
        rt.key(rune::KeyEvent {
            key: rune::Key::Text(value.into()),
            mods: rune::Mods::NONE,
        });
        rt.frame(0.5);
    };
    assert!(!has(&rt, "design-comment-edit-title-1"));
    a11y9_assert_button(&rt, "design-comment-edit-title-3", "Edit target text");
    assert_fits_pane(&rt, PANE_KEY, "Edit target action");
    rt.click("design-comment-body");
    type_text(&mut rt, "Keep this draft");
    assert_eq!(
        rt.state.design.review_drafts[&key].comment.text,
        "Keep this draft"
    );
    rt.click("design-comment-edit-title-3");
    rt.frame(0.5);
    assert_eq!(rt.state.design.tab, DesignTab::Canvas);
    assert!(matches!(
        rx.try_recv(),
        Ok(BackendCommand::RenderDesign { point: None, .. })
    ));
    type_text(&mut rt, "New title");
    assert_eq!(rt.state.design.review_drafts[&key].after.text, "New title");
    rt.update(|st, _| st.design.selected_version = Some(2));
    rt.frame(0.5);
    assert!(!super::can_submit_review(&rt.state, &key));
    rt.click("design-edits-add");
    rt.frame(0.5);
    assert!(rt.state.design.text_edits_by_key.is_empty());
    rt.update(|st, _| st.design.selected_version = Some(3));
    rt.frame(0.5);
    rt.click("design-edits-add");
    rt.frame(0.5);
    let edit = &rt.state.design.text_edits_by_key[&key][0];
    assert_eq!(edit.selector, "h1");
    assert_eq!(edit.pid.as_deref(), Some("hero-title"));
    assert_eq!(edit.before, "Old title");
    assert_eq!(edit.after, "New title");
    rt.update(|st, _| st.app.user.role = "viewer".into());
    rt.frame(0.5);
    assert!(!has(&rt, "design-edit-rm-0"));
    assert!(!super::can_submit_review(&rt.state, &key));
    rt.update(|st, _| st.design.tab = DesignTab::Comments);
    rt.frame(0.5);
    assert!(!has(&rt, "design-comment-edit-title-3"));
    a11y9_assert_button(&rt, "design-comment-version-title-1", "Show version 1");
    rt.click("design-comment-version-title-1");
    rt.frame(0.5);
    assert_eq!(rt.state.design.selected_version, Some(1));
    assert_eq!(rt.state.design.tab, DesignTab::Comments);
    assert!(matches!(
        rx.try_recv(),
        Ok(BackendCommand::LoadDesignDetail { .. })
    ));
    assert!(matches!(
        rx.try_recv(),
        Ok(BackendCommand::LoadDesignSource { version: 1, .. })
    ));
    rt.update(|st, _| st.app.user.role = "owner".into());
    rt.frame(0.5);
    rt.click("design-add-comment-submit");
    rt.frame(0.5);
    assert!(rx.try_recv().is_err());
    rt.update(|st, _| st.design.selected_version = Some(3));
    rt.frame(0.5);
    rt.click("design-add-comment-submit");
    rt.frame(0.5);
    assert!(
        matches!(rx.try_recv(), Ok(BackendCommand::AddDesignComment {conv_id, artifact_id, version:3, text, ..}) if conv_id == id && artifact_id == "landing" && text == "Keep this draft")
    );
    assert!(rt.state.design.review_drafts[&key].comment.text.is_empty());
}

#[test]
fn design_share_opens_review_for_the_selected_version_without_creating_a_link() {
    use crate::worker::BackendCommand;
    let mut st = seeded_design_state(false);
    let id = st.app.active_session.unwrap();
    st.design.selected_version = Some(2);
    st.app.user.role = "owner".into();
    st.app.user.sessions = None;
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    st.cmd_tx = Some(tx);
    st.app.demo_mode = false;
    let mut rt = run_studio_at(st, 320.0, 1300.0);
    assert!(matches!(
        rx.try_recv(),
        Ok(BackendCommand::RenderDesign { point: None, .. })
    ));
    a11y9_assert_button(&rt, "design-share", "Share a link");
    assert_fits_pane(&rt, PANE_KEY, "Design share action");
    rt.click("design-share");
    let viewer = rt.state.artifact_viewer.as_ref().unwrap();
    assert!(viewer.share_open && !viewer.share_follow_newest);
    assert_eq!(viewer.version, 2);
    assert_eq!(viewer.artifact_id, "landing");
    assert!(
        matches!(rx.try_recv(), Ok(BackendCommand::LoadArtifactContent { conv_id, .. }) if conv_id == id)
    );
    assert!(matches!(rx.try_recv(), Ok(BackendCommand::LoadShares { conv_id }) if conv_id == id));
    assert!(rx.try_recv().is_err());
    for (role, grant) in [("owner", Some(vec![id])), ("viewer", None), ("", None)] {
        let mut st = seeded_design_state(false);
        st.app.user.role = role.into();
        st.app.user.sessions = grant;
        let rt = run_studio_at(st, 320.0, 1300.0);
        assert!(rt.presented("design-share").is_none());
    }
}

#[test]
fn design_export_save_locally_uses_the_origin_and_relative_path() {
    use crate::worker::{BackendCommand, BackendEvent};
    let mut st = seeded_design_state(false);
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    st.cmd_tx = Some(tx);
    st.app.demo_mode = false;
    let cid = st.app.active_session.unwrap();
    let exported = |conv_id, version| BackendEvent::DesignExported {
        conv_id,
        artifact_id: "landing".into(),
        version: Some(version),
        export: DesignExportResponse {
            path: "/on/server/exports/landing.pdf".into(),
            relative: "exports/landing.pdf".into(),
            name: "landing.pdf".into(),
            size: 112,
        },
    };
    st.apply_backend_event(exported(cid + 1, 3));
    st.apply_backend_event(exported(cid, 1));
    assert!(st.design.last_export.is_none());
    st.apply_backend_event(exported(cid, 3));
    let mut rt = run_studio_at(st, 640.0, 1400.0);
    assert!(matches!(
        rx.try_recv(),
        Ok(BackendCommand::RenderDesign { point: None, .. })
    ));
    rt.click("design-save-locally");
    rt.frame(2.0);
    let (kind, options) = rt.file_dialog().unwrap();
    assert_eq!(kind, rune::FileDialogKind::Save);
    assert_eq!(options.file_name.as_deref(), Some("landing.pdf"));
    let dest = std::path::PathBuf::from("/tmp/local-copy.pdf");
    rt.resolve_file_dialog(Some(dest.clone())).unwrap();
    rt.frame(3.0);
    assert!(
        matches!(rx.try_recv(), Ok(BackendCommand::DownloadSessionFile {conv_id, path, dest: local}) if conv_id == cid && path == "exports/landing.pdf" && local == dest)
    );
}

#[test]
fn design_comparison_includes_old_versions_and_never_offers_render_or_viewer_export() {
    let mut st = seeded_design_state(false);
    let cid = st.app.active_session.unwrap();
    st.app.user.role = "viewer".into();
    st.design.artifacts_by_room.get_mut(&cid).unwrap()[0].versions = (1..=32)
        .map(|version| DesignVersionMeta {
            version,
            ..Default::default()
        })
        .collect();
    st.open_design_compare(1, 32);
    let rt = run_studio_at(st, 420.0, 1600.0);
    for side in ["before", "after"] {
        let key = format!("design-compare-scroll-{side}");
        assert!(rect_of(&rt, &key)[3] <= 84.0 + TOL);
        for v in [1, 32] {
            let key = format!("design-compare-{side}-v{v}");
            assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some(&key)));
        }
    }
    assert!(!rt.elements().iter().any(|e| matches!(
        e.key.as_deref(),
        Some("design-render-btn" | "design-export-bar" | "design-preview-capture")
    )));
}

#[test]
fn design_preview_reserves_the_bezel_and_contrasts_with_the_backdrop() {
    let (mut st, _, key) = t138_seeded_preview_state();
    let image = st.decoded_images.remove(&key).unwrap();
    st.design.backdrop = crate::app_state::DesignBackdrop::Light;
    let mut rt = run_studio_at(st, 320.0, 1000.0);
    let height = rect_of(&rt, "design-device-bezel")[3];
    let surface = a11y9_find_el(&rt, "design-preview-idle").fill;
    let heading = rt.elements().into_iter()
        .find(|e| e.text.as_deref() == Some("Live preview unavailable"))
        .unwrap();
    assert!(crate::theme_kit::contrast_ratio(heading.text_color.unwrap(), surface) >= 4.5);
    rt.update(|s, _| {
        s.decoded_images.insert(key, image);
    });
    rt.frame(2.0);
    assert!((rect_of(&rt, "design-device-bezel")[3] - height).abs() < TOL);
}

#[test]
fn t138_p219_preview_has_static_caption() {
    t138_check_preview_caption_at((800.0, 600.0), "P-219 static preview at 800x600");
    t138_check_preview_caption_narrow_pane(320.0);
}

fn t138_color_close(a: rune::Color, b: rune::Color) -> bool {
    (a.r - b.r).abs() < 1e-3
        && (a.g - b.g).abs() < 1e-3
        && (a.b - b.b).abs() < 1e-3
        && (a.a - b.a).abs() < 1e-3
}

fn t138_has_kit_focus_ring(
    rt: &mut Runtime<DesktopState>,
    clock: f64,
    ring_color: rune::Color,
) -> bool {
    let snap = rt.frame_snapshot(clock);
    snap.snapshot.commands.iter().any(|cmd| {
        matches!(
            cmd,
            rune::PaintCommand::Outline {
                width,
                offset,
                color,
                ..
            } if (*width - 2.0).abs() < 0.05
                && (*offset - 2.0).abs() < 0.05
                && t138_color_close(*color, ring_color)
        )
    })
}

fn t138_tab_until_focused(
    rt: &mut Runtime<DesktopState>,
    target_key: &str,
    clock: &mut f64,
) -> bool {
    for _ in 0..40 {
        if rt.presented_focus_key() == Some(target_key) {
            return true;
        }
        rt.key(rune::KeyEvent {
            key: rune::Key::Tab,
            mods: rune::Mods::NONE,
        });
        *clock += 0.1;
        rt.frame(*clock);
        if rt.presented_focus_key() == Some(target_key) {
            return true;
        }
    }
    false
}

#[test]
fn t138_p219_open_in_browser_is_keyboard_button() {
    let mut s = seeded_design_state(false);
    let conv_id = s.app.active_session.unwrap_or(101);
    s.app.server_url = "http://127.0.0.1:8787".into();
    let focus_ring_color = build_kit_cached_for_state(&s).c.border_focus;

    let mut rt = run_studio_at(s, INSPECTOR_W, 900.0);
    let btn = rt
        .elements()
        .into_iter()
        .find(|e| !e.exiting && e.key.as_deref() == Some("design-hdr-browser"))
        .expect("design-hdr-browser element must exist");

    assert_eq!(
        btn.role, "button",
        "P-219: design-hdr-browser must expose role=\"button\""
    );
    let name = btn
        .accessible_name
        .clone()
        .or(btn.label.clone())
        .unwrap_or_default();
    assert_eq!(
        name, "Open in Browser",
        "P-219: design-hdr-browser must be named \"Open in Browser\""
    );
    assert!(
        btn.focusable,
        "P-219: design-hdr-browser must be keyboard-focusable"
    );
    assert_eq!(
        btn.help.as_deref(),
        Some("Open this design in your browser"),
        "P-219: design-hdr-browser tooltip must say \"Open this design in your browser\""
    );

    let mut clock = 2.0;
    assert!(
        t138_tab_until_focused(&mut rt, "design-hdr-browser", &mut clock),
        "P-219: Tab must reach design-hdr-browser"
    );
    assert!(
        t138_has_kit_focus_ring(&mut rt, clock, focus_ring_color),
        "P-219: focused design-hdr-browser must paint the kit focus ring"
    );

    let expected_url = format!("http://127.0.0.1:8787/a/{conv_id}/landing/3");

    // Return activates Open in Browser
    rt.key(rune::KeyEvent {
        key: rune::Key::Enter,
        mods: rune::Mods::NONE,
    });
    clock += 0.1;
    rt.frame(clock);
    assert_eq!(
        rt.take_url_requests(),
        vec![expected_url.clone()],
        "P-219: pressing Return on design-hdr-browser must open the design URL"
    );

    // Space activates Open in Browser
    rt.key(rune::KeyEvent {
        key: rune::Key::Text(" ".into()),
        mods: rune::Mods::NONE,
    });
    clock += 0.1;
    rt.frame(clock);
    assert_eq!(
        rt.take_url_requests(),
        vec![expected_url],
        "P-219: pressing Space on design-hdr-browser must open the design URL"
    );
}

#[inline(never)]
fn t138_click_browser_and_take_urls(
    server_url: &str,
    token: &str,
    artifact_id: &str,
    version: u32,
) -> (u64, Vec<String>, Vec<String>) {
    let mut s = seeded_design_state(false);
    let conv_id = s.app.active_session.unwrap_or(101);
    s.app.server_url = server_url.into();
    s.app.server_token = token.into();
    s.app
        .server_tokens
        .insert(server_url.trim_end_matches('/').into(), token.into());
    s.design.artifacts_by_room.insert(
        conv_id,
        vec![DesignArtifactSummary {
            id: artifact_id.into(),
            title: "Test design".into(),
            group: None,
            kind: "page".into(),
            versions: vec![DesignVersionMeta {
                version,
                size: 1_024,
                created_at: 1_765_000_000_000,
                restored_from: None,
            }],
        }],
    );
    s.design.selected_artifact = Some(artifact_id.into());
    s.design.selected_version = Some(version);

    let mut rt = run_studio_at(s, INSPECTOR_W, 900.0);
    rt.click("design-hdr-browser");
    rt.frame(2.5);
    let urls = rt.take_url_requests();
    let notices = rt
        .state
        .app
        .notices
        .iter()
        .map(|n| n.message.clone())
        .collect();
    (conv_id, urls, notices)
}

#[test]
fn t138_p219_browser_url_has_no_token() {
    // 1. Local server with a token configured in state: address must carry no token or query.
    let local_secret = "local-secret-tok-999";
    let (conv_id, urls, _notices) =
        t138_click_browser_and_take_urls("http://127.0.0.1:8787/", local_secret, "landing", 3);
    assert_eq!(
        urls,
        vec![format!("http://127.0.0.1:8787/a/{conv_id}/landing/3")],
        "P-219: local server browser URL must be /a/<conv>/<id>/<ver>"
    );
    let url = &urls[0];
    assert!(
        !url.contains(local_secret) && !url.contains("token") && !url.contains("once"),
        "P-219: browser URL must never contain a token: {url}"
    );
    assert!(
        !url.contains('?') && !url.contains('#') && !url.contains('@'),
        "P-219: browser URL must have no query, fragment, or userinfo: {url}"
    );

    // 2. LAN server with a key and an artifact id needing percent-encoding.
    let lan_secret = "lan-secret-tok-42";
    let (conv_id, urls, _notices) =
        t138_click_browser_and_take_urls("http://192.168.1.50:8787", lan_secret, "my card/v1", 2);
    assert_eq!(
        urls,
        vec![format!(
            "http://192.168.1.50:8787/a/{conv_id}/my%20card%2Fv1/2"
        )],
        "P-219: LAN server browser URL must percent-encode the artifact id and omit any token"
    );
    assert!(
        !urls[0].contains(lan_secret) && !urls[0].contains('?') && !urls[0].contains('@'),
        "P-219: LAN server browser URL must never carry credentials: {}",
        urls[0]
    );

    // 3. A server_url carrying a query token must be stripped; userinfo must be refused (T-29).
    let (conv_id, urls, _notices) = t138_click_browser_and_take_urls(
        "http://127.0.0.1:8787/?token=leaked-q#frag",
        local_secret,
        "landing",
        1,
    );
    assert_eq!(
        urls,
        vec![format!("http://127.0.0.1:8787/a/{conv_id}/landing/1")],
        "P-219: stray query/fragment on server_url must not leak into the browser address"
    );

    let (_conv_id, refused_urls, notices) = t138_click_browser_and_take_urls(
        "http://user:leaked@127.0.0.1:8787",
        local_secret,
        "landing",
        1,
    );
    assert!(
        refused_urls.is_empty(),
        "P-219/T-29: server URL with userinfo must never be handed to open_url, got {refused_urls:?}"
    );
    assert!(
        !notices.is_empty(),
        "P-219/T-29: refusing an invalid server URL must notify the user"
    );
}

const A11Y9_MAX_TABS: usize = 400;

fn a11y9_find_el(rt: &Runtime<DesktopState>, key: &str) -> rune::ElementInfo {
    rt.elements()
        .into_iter()
        .find(|e| !e.exiting && e.key.as_deref() == Some(key))
        .unwrap_or_else(|| panic!("AY-09: expected element `{key}`"))
}

fn a11y9_find_a11y_node(rt: &Runtime<DesktopState>, key: &str) -> serde_json::Value {
    fn walk(node: &serde_json::Value, key: &str) -> Option<serde_json::Value> {
        if node.get("key").and_then(serde_json::Value::as_str) == Some(key) {
            return Some(node.clone());
        }
        node.get("children")
            .and_then(serde_json::Value::as_array)
            .and_then(|kids| kids.iter().find_map(|c| walk(c, key)))
    }
    let tree: serde_json::Value = serde_json::from_str(&rt.accessibility_json().to_string())
        .expect("valid accessibility json");
    walk(&tree, key).unwrap_or_else(|| panic!("AY-09: `{key}` missing from accessibility tree"))
}

fn a11y9_has_state(rt: &Runtime<DesktopState>, key: &str, state: &str) -> bool {
    a11y9_find_a11y_node(rt, key)
        .get("states")
        .and_then(serde_json::Value::as_array)
        .is_some_and(|s| s.iter().any(|v| v.as_str() == Some(state)))
}

fn a11y9_press_key(rt: &mut Runtime<DesktopState>, key: rune::Key, clock: &mut f64) {
    rt.key(rune::KeyEvent {
        key,
        mods: rune::Mods::NONE,
    });
    *clock += 0.05;
    rt.frame(*clock);
}

fn a11y9_tab_until_focused(
    rt: &mut Runtime<DesktopState>,
    target_key: &str,
    clock: &mut f64,
) -> Option<usize> {
    for count in 0..=A11Y9_MAX_TABS {
        if rt.presented_focus_key() == Some(target_key) {
            eprintln!("A11Y-9 design tab_until_focused({target_key}): {count} tabs");
            return Some(count);
        }
        if count == A11Y9_MAX_TABS {
            break;
        }
        a11y9_press_key(rt, rune::Key::Tab, clock);
    }
    eprintln!(
        "A11Y-9 design tab_until_focused({target_key}): NOT reached after {A11Y9_MAX_TABS} tabs (last={:?})",
        rt.presented_focus_key()
    );
    None
}

fn a11y9_assert_button(rt: &Runtime<DesktopState>, key: &str, expected_name_prefix: &str) {
    let el = a11y9_find_el(rt, key);
    assert_eq!(
        el.role, "button",
        "AY-09: `{key}` must expose role=\"button\""
    );
    assert!(el.focusable, "AY-09: `{key}` must be a Tab stop");
    let acc = el
        .accessible_name
        .clone()
        .or(el.label.clone())
        .unwrap_or_default();
    assert!(
        acc.starts_with(expected_name_prefix),
        "AY-09: `{key}` name {acc:?} must start with {expected_name_prefix:?}"
    );
    assert!(
        el.target[2] >= 24.0 && el.target[3] >= 24.0,
        "AY-09: `{key}` hit target {:?} must be at least 24x24 pt",
        el.target
    );
}

#[inline(never)]
fn a11y9_check_design_tab_list() {
    let s = seeded_design_state(false);
    let ring = build_kit_cached_for_state(&s).c.border_focus;
    let mut rt = run_studio_at(s, INSPECTOR_W, 900.0);
    assert_fits_pane(&rt, PANE_KEY, "A11Y-9 design tab list");

    let strip = a11y9_find_a11y_node(&rt, "design-mode-tabs");
    assert_eq!(
        strip["role"], "tab-list",
        "AY-09: `design-mode-tabs` must use tab_list (role=\"tab-list\"), got {strip:?}"
    );

    let tabs = [
        ("design-tab-Canvas", DesignTab::Canvas, "Canvas"),
        ("design-tab-Versions", DesignTab::Versions, "Versions"),
        ("design-tab-Comments", DesignTab::Comments, "Comments"),
        ("design-tab-System", DesignTab::System, "System"),
        ("design-tab-Check", DesignTab::Check, "Check"),
    ];

    let mut clock = 2.0;
    assert!(
        a11y9_tab_until_focused(&mut rt, tabs[0].0, &mut clock).is_some(),
        "AY-09: Tab must reach `design-tab-Canvas`"
    );
    assert!(
        t138_has_kit_focus_ring(&mut rt, clock, ring),
        "AY-09: focused `design-tab-Canvas` must paint the kit focus ring"
    );

    for (i, &(key, tab, name)) in tabs.iter().enumerate() {
        if i > 0 {
            a11y9_press_key(&mut rt, rune::Key::Tab, &mut clock);
        }
        assert_eq!(
            rt.presented_focus_key(),
            Some(key),
            "AY-09: Tab stop {} in design tabs must be `{key}`",
            i + 1
        );
        let el = a11y9_find_el(&rt, key);
        assert_eq!(el.role, "tab", "AY-09: `{key}` must expose role=\"tab\"");
        assert!(el.focusable, "AY-09: `{key}` must be focusable");
        let acc = el
            .accessible_name
            .clone()
            .or(el.label.clone())
            .unwrap_or_default();
        assert!(
            acc.starts_with(name),
            "AY-09: `{key}` name {acc:?} must start with {name:?}"
        );
        assert!(
            el.target[2] >= 24.0 && el.target[3] >= 24.0,
            "AY-09: `{key}` hit target {:?} must be at least 24x24 pt",
            el.target
        );

        let activate = if i % 2 == 0 {
            rune::Key::Enter
        } else {
            rune::Key::Text(" ".into())
        };
        a11y9_press_key(&mut rt, activate, &mut clock);
        assert_eq!(
            rt.state.design.tab, tab,
            "AY-09: activating `{key}` by keyboard must select {tab:?}"
        );
        assert!(
            a11y9_has_state(&rt, key, "selected"),
            "AY-09: active tab `{key}` must expose selected state"
        );
        let other = tabs[(i + 1) % tabs.len()].0;
        assert!(
            a11y9_has_state(&rt, other, "unselected"),
            "AY-09: inactive tab `{other}` must expose unselected state"
        );
    }

    // Arrow, Home, and End navigation from Check (last tab).
    for (k, want) in [
        (rune::Key::Right, tabs[0].0),
        (rune::Key::End, tabs[4].0),
        (rune::Key::Home, tabs[0].0),
        (rune::Key::Left, tabs[4].0),
        (rune::Key::Left, tabs[3].0),
    ] {
        a11y9_press_key(&mut rt, k.clone(), &mut clock);
        assert_eq!(
            rt.presented_focus_key(),
            Some(want),
            "AY-09: {k:?} in design tab list must move focus to `{want}`"
        );
    }
}

#[test]
fn a11y9_design_tabs_use_tab_list() {
    a11y9_check_design_tab_list();
}

#[inline(never)]
fn a11y9_check_design_header_close_and_canvas_controls() {
    let mut s = seeded_design_state(false);
    // Non-inspector context renders `design-hdr-close`.
    s.app.inspector = InspectorTab::None;
    s.design.last_export = Some((
        s.app.active_session.unwrap(),
        "landing".into(),
        Some(3),
        DesignExportResponse {
            path: "/tmp/design-export/landing.png".into(),
            relative: "landing.png".into(),
            name: "landing.png".into(),
            size: 4096,
        },
    ));
    let ring = build_kit_cached_for_state(&s).c.border_focus;
    let mut rt = run_studio_at(s, INSPECTOR_W, 900.0);
    assert_fits_pane(&rt, PANE_KEY, "A11Y-9 design header + canvas controls");

    let expected: &[(&str, &str)] = &[
        ("design-hdr-refresh", "Refresh"),
        ("design-hdr-browser", "Open in Browser"),
        ("design-hdr-close", "Close Design Studio"),
        ("design-pick-landing", "Coffee landing page"),
        ("design-vp-Desktop", "Desktop"),
        ("design-vp-Tablet", "Tablet"),
        ("design-vp-Mobile", "Mobile"),
        ("design-bd-Auto", "Auto"),
        ("design-bd-Light", "Light"),
        ("design-bd-Dark", "Dark"),
        ("design-save-locally", "Save locally"),
        ("design-exp-png", "PNG"),
        ("design-exp-pdf", "PDF"),
        ("design-exp-html", "HTML Zip"),
        ("design-copy-export-path", "Copy path"),
    ];
    for &(key, name) in expected {
        a11y9_assert_button(&rt, key, name);
    }

    let audit_bad: Vec<String> = rt
        .a11y_audit()
        .into_iter()
        .filter(|i| i.key.as_deref().is_some_and(|k| k.starts_with("design-")))
        .map(|i| format!("{i:?}"))
        .collect();
    assert!(
        audit_bad.is_empty(),
        "AY-09: populated Design canvas must have zero a11y_audit issues for `design-*`, got {audit_bad:#?}"
    );

    let mut clock = 2.0;
    assert!(
        a11y9_tab_until_focused(&mut rt, "design-hdr-close", &mut clock).is_some(),
        "AY-09: Tab must reach `design-hdr-close`"
    );
    assert!(
        t138_has_kit_focus_ring(&mut rt, clock, ring),
        "AY-09: focused `design-hdr-close` must paint the kit focus ring"
    );

    assert!(
        a11y9_tab_until_focused(&mut rt, "design-vp-Tablet", &mut clock).is_some(),
        "AY-09: Tab must reach `design-vp-Tablet`"
    );
    a11y9_press_key(&mut rt, rune::Key::Enter, &mut clock);
    assert_eq!(
        rt.state.design.viewport,
        crate::app_state::DesignViewport::Tablet,
        "AY-09: Return on `design-vp-Tablet` must switch viewport to Tablet"
    );

    assert!(
        a11y9_tab_until_focused(&mut rt, "design-bd-Dark", &mut clock).is_some(),
        "AY-09: Tab must reach `design-bd-Dark`"
    );
    a11y9_press_key(&mut rt, rune::Key::Text(" ".into()), &mut clock);
    assert_eq!(
        rt.state.design.backdrop,
        crate::app_state::DesignBackdrop::Dark,
        "AY-09: Space on `design-bd-Dark` must switch backdrop to Dark"
    );

    assert!(
        a11y9_tab_until_focused(&mut rt, "design-copy-export-path", &mut clock).is_some(),
        "AY-09: Tab must reach `design-copy-export-path`"
    );
    a11y9_press_key(&mut rt, rune::Key::Enter, &mut clock);
    assert!(
        rt.state
            .app
            .notices
            .iter()
            .any(|n| n.message.contains("Copied export path")),
        "AY-09: Return on `design-copy-export-path` must copy path and push notice"
    );

    // Activate `design-hdr-close` via Return.
    assert!(
        a11y9_tab_until_focused(&mut rt, "design-hdr-close", &mut clock).is_some(),
        "AY-09: Tab must reach `design-hdr-close` again"
    );
    a11y9_press_key(&mut rt, rune::Key::Enter, &mut clock);
    assert_eq!(
        rt.state.app.inspector,
        InspectorTab::Design,
        "AY-09: Return on `design-hdr-close` must invoke its close handler"
    );
}

#[inline(never)]
fn a11y9_check_design_starters() {
    let mut s = DesktopState::new_with_demo(None, None, true);
    s.apply_scene("chat");
    let conv_id = s.app.active_session.unwrap_or(101);
    s.design.artifacts_by_room.insert(conv_id, Vec::new());
    if let Some(room) = s.app.rooms.get_mut(&conv_id) {
        room.artifacts.clear();
    }
    s.app.inspector = InspectorTab::Design;
    s.design.tab = DesignTab::Canvas;
    let mut rt = run_studio_at(s, INSPECTOR_W, 900.0);

    for (key, name) in [
        ("design-starter-page", "Design a landing page"),
        ("design-starter-deck", "Design a slide deck"),
        ("design-starter-system", "Build Design System"),
    ] {
        a11y9_assert_button(&rt, key, name);
    }

    let mut clock = 2.0;
    assert!(
        a11y9_tab_until_focused(&mut rt, "design-starter-system", &mut clock).is_some(),
        "AY-09: Tab must reach `design-starter-system`"
    );
    a11y9_press_key(&mut rt, rune::Key::Enter, &mut clock);
    assert_eq!(
        rt.state.design.tab,
        DesignTab::System,
        "AY-09: Return on `design-starter-system` must open System tab"
    );
}

#[inline(never)]
fn a11y9_check_design_comments_delete() {
    let mut s = seeded_design_state(false);
    let conv_id = s.app.active_session.unwrap_or(101);
    s.design.tab = DesignTab::Comments;
    s.design.detail_by_key.insert(
        (conv_id, "landing".into()),
        DesignDetailResponse {
            comments: vec![DesignComment {
                id: "c-a11y9".into(),
                version: 3,
                text: "Make the headline clearer".into(),
                by: "u-me".into(),
                by_name: "Tanner".into(),
                at: 1000,
                resolved: None,
                target: DesignCommentTarget {
                    selector: "h1".into(),
                    ..Default::default()
                },
            }],
            tweaks: None,
            accepted: HashMap::new(),
        },
    );
    let mut rt = run_studio_at(s, INSPECTOR_W, 900.0);
    a11y9_assert_button(&rt, "design-comment-toggle-c-a11y9", "Resolve");
    a11y9_assert_button(&rt, "design-comment-del-c-a11y9", "Delete comment");

    let audit_bad: Vec<String> = rt
        .a11y_audit()
        .into_iter()
        .filter(|i| i.key.as_deref().is_some_and(|k| k.starts_with("design-")))
        .map(|i| format!("{i:?}"))
        .collect();
    assert!(
        audit_bad.is_empty(),
        "AY-09: populated Design comments tab must have zero a11y_audit issues for `design-*`, got {audit_bad:#?}"
    );

    let mut clock = 2.0;
    assert!(
        a11y9_tab_until_focused(&mut rt, "design-comment-del-c-a11y9", &mut clock).is_some(),
        "AY-09: Tab must reach `design-comment-del-c-a11y9`"
    );
}

#[test]
fn a11y9_design_close_and_controls_are_tab_stops() {
    a11y9_check_design_header_close_and_canvas_controls();
    a11y9_check_design_starters();
    a11y9_check_design_comments_delete();
    let got = crate::ui::a11y_budget_tests::measure_prefixes(
        crate::ui::a11y_budget_tests::View::InspectorDesign,
        (1280.0, 800.0),
        &["design-"],
    );
    assert_eq!(
        got,
        crate::ui::a11y_budget_tests::Counts::default(),
        "AY-09: Design panel `design-*` prefix must have zero a11y audit/raw issues"
    );
}

#[test]
fn par1_new_design_controls_fit_420pt_and_pass_a11y_audit() {
    use crate::app_state::{
        DesignCanvasDock, DesignTextEdit, DesignTweakKind, DesignTweakKnob, DesignTweakOption,
        DesignViewport, DesignZoom,
    };
    use pp_protocol::types::DesignSystemExportResponse;
    use serde_json::json;

    let assert_zero_a11y = |rt: &Runtime<DesktopState>, label: &str| {
        let bad: Vec<String> = rt
            .a11y_audit()
            .into_iter()
            .filter(|i| i.key.as_deref().is_some_and(|k| k.starts_with("design-")))
            .map(|i| format!("{i:?}"))
            .collect();
        assert!(
            bad.is_empty(),
            "PAR-1 {label}: expected zero design-* a11y issues, got {bad:#?}"
        );
    };

    // 1. P-227: System tab with Publish documentation, Export for code, and last export banner
    {
        let mut s = seeded_design_state(false);
        let conv_id = s.app.active_session.unwrap_or(101);
        s.app.user.role = "owner".into();
        s.design.tab = DesignTab::System;
        s.design.system_by_room.insert(
            conv_id,
            DesignSystemResponse {
                system: Some(DesignSystemData {
                    name: "Pocket UI".into(),
                    modes: vec!["light".into(), "dark".into()],
                    revision: "rev1".into(),
                    ..Default::default()
                }),
                ..Default::default()
            },
        );
        s.design.last_system_export = Some(DesignSystemExportResponse {
            path: "/tmp/exports/pocket-ui-tokens.zip".into(),
            relative: "exports/pocket-ui-tokens.zip".into(),
            name: "pocket-ui-tokens.zip".into(),
            size: 2048,
        });
        let rt = run_studio_at(s, INSPECTOR_W, 900.0);
        assert_fits_pane(&rt, PANE_KEY, "PAR-1 P-227 System tab 420pt");
        assert_zero_a11y(&rt, "P-227 System tab");
        a11y9_assert_button(&rt, "design-sys-publish-docs", "Publish documentation");
        a11y9_assert_button(&rt, "design-sys-export-code", "Export for code");
        a11y9_assert_button(&rt, "design-sys-copy-export-path", "Copy path");
    }

    // 2. P-223: Comments tab with All done + post-send Mark them done banner
    {
        let mut s = seeded_design_state(false);
        let conv_id = s.app.active_session.unwrap_or(101);
        s.app.user.role = "owner".into();
        s.design.tab = DesignTab::Comments;
        s.design.detail_by_key.insert(
            (conv_id, "landing".into()),
            DesignDetailResponse {
                comments: vec![DesignComment {
                    id: "c1".into(),
                    version: 3,
                    text: "Increase spacing".into(),
                    by: "u-me".into(),
                    by_name: "Tanner".into(),
                    at: 1000,
                    resolved: None,
                    target: DesignCommentTarget {
                        selector: "h1".into(),
                        ..Default::default()
                    },
                }],
                tweaks: None,
                accepted: HashMap::new(),
            },
        );
        s.design
            .sent_comment_ids
            .insert((conv_id, "landing".into()), vec!["c1".into()]);
        let rt = run_studio_at(s, INSPECTOR_W, 900.0);
        assert_fits_pane(&rt, PANE_KEY, "PAR-1 P-223 Comments tab 420pt");
        assert_zero_a11y(&rt, "P-223 Comments tab");
        a11y9_assert_button(&rt, "design-comments-resolve-all", "All done");
        a11y9_assert_button(&rt, "design-comments-mark-sent-done", "Mark them done");
    }

    // 3. P-220 + P-222 + P-225: Canvas with Custom viewport, Zoom, Deck slides bar, and Tweaks dock
    {
        let mut s = seeded_design_state(false);
        let conv_id = s.app.active_session.unwrap_or(101);
        if let Some(list) = s.design.artifacts_by_room.get_mut(&conv_id)
            && let Some(first) = list.first_mut()
        {
            first.kind = "deck".into();
        }
        s.design.tab = DesignTab::Canvas;
        s.design.viewport = DesignViewport::Custom;
        s.design.zoom = DesignZoom::Scale(1.25);
        s.design.deck_slide = 2;
        s.design
            .deck_slide_count_by_key
            .insert((conv_id, "landing".into(), 3), 4);
        s.design.canvas_dock = DesignCanvasDock::Tweaks;
        s.design.tweaks_knobs_by_key.insert(
            (conv_id, "landing".into(), 3),
            vec![
                DesignTweakKnob {
                    name: "--accent".into(),
                    label: "Accent".into(),
                    kind: DesignTweakKind::Color,
                    default_value: json!("#3557a5"),
                },
                DesignTweakKnob {
                    name: "--radius".into(),
                    label: "Corners".into(),
                    kind: DesignTweakKind::Range {
                        min: 0.0,
                        max: 24.0,
                        step: 2.0,
                        unit: "px".into(),
                    },
                    default_value: json!(8),
                },
                DesignTweakKnob {
                    name: "density".into(),
                    label: "Density".into(),
                    kind: DesignTweakKind::Select {
                        options: vec![
                            DesignTweakOption {
                                value: "compact".into(),
                                label: "Compact".into(),
                            },
                            DesignTweakOption {
                                value: "cozy".into(),
                                label: "Cozy".into(),
                            },
                        ],
                    },
                    default_value: json!("cozy"),
                },
                DesignTweakKnob {
                    name: "grid".into(),
                    label: "Show grid".into(),
                    kind: DesignTweakKind::Toggle,
                    default_value: json!(false),
                },
            ],
        );
        let mut draft = serde_json::Map::new();
        draft.insert("--accent".into(), json!("#e85d3c"));
        s.design
            .tweaks_draft_by_key
            .insert((conv_id, "landing".into()), draft);

        let rt = run_studio_at(s, INSPECTOR_W, 1100.0);
        assert_fits_pane(&rt, PANE_KEY, "PAR-1 P-220/222/225 Canvas + Tweaks 420pt");
        assert_zero_a11y(&rt, "P-220/222/225 Canvas + Tweaks");
        a11y9_assert_button(&rt, "design-vp-swap", "Swap width and height");
        a11y9_assert_button(&rt, "design-zoom-out", "Zoom out");
        a11y9_assert_button(&rt, "design-zoom-in", "Zoom in");
        a11y9_assert_button(&rt, "design-deck-prev", "Previous slide");
        a11y9_assert_button(&rt, "design-deck-next", "Next slide");
        a11y9_assert_button(&rt, "design-deck-present", "Present in Browser");
        a11y9_assert_button(&rt, "design-tweaks-save", "Save tweaks");
        a11y9_assert_button(&rt, "design-tweaks-keep", "Keep these 1");
    }

    // 4. P-221 + P-224: Compare versions view + Text edits dock
    {
        let mut s = seeded_design_state(false);
        let conv_id = s.app.active_session.unwrap_or(101);
        s.design.tab = DesignTab::Canvas;
        s.design.compare.active = true;
        s.design.compare.left = 1;
        s.design.compare.right = 3;
        s.design.canvas_dock = DesignCanvasDock::Edits;
        s.design.text_edits_by_key.insert(
            (conv_id, "landing".into(), 3),
            vec![DesignTextEdit {
                selector: "h1.hero".into(),
                pid: Some("hero-title".into()),
                before: "Old title".into(),
                after: "New title".into(),
            }],
        );
        let rt = run_studio_at(s, INSPECTOR_W, 1100.0);
        assert_fits_pane(&rt, PANE_KEY, "PAR-1 P-221/224 Compare + Text edits 420pt");
        assert_zero_a11y(&rt, "P-221/224 Compare + Text edits");
        a11y9_assert_button(&rt, "design-compare-swap", "Swap");
        a11y9_assert_button(&rt, "design-compare-close", "Close compare");
        a11y9_assert_button(&rt, "design-edits-apply", "Apply 1 with Pi");
        a11y9_assert_button(&rt, "design-edits-discard", "Discard");
    }
}
