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
        let pane = rect_of(&rt, PANE_KEY);
        for key in ["design-hdr-refresh", "design-hdr-browser", "design-hdr-close"] {
            let r = rect_of(&rt, key);
            assert!(r[2] > 0.0, "{tab:?}: {key} must have positive width");
            assert!(
                r[0] + r[2] <= pane[0] + pane[2] + TOL,
                "{tab:?}: {key} {r:?} leaves pane {pane:?}"
            );
        }

        if tab == DesignTab::Canvas {
            let render_btn = rect_of(&rt, "design-render-btn");
            assert!(
                render_btn[0] + render_btn[2] <= pane[0] + pane[2] + TOL,
                "Render button {render_btn:?} leaves pane {pane:?}"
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
        base.design.last_export = Some(DesignExportResponse {
            name: format!("hero-a-desktop-{LONG_TOKEN}.png"),
            path: format!("exports/designs/{LONG_TOKEN}/hero-a.png"),
            relative: format!("designs/{LONG_TOKEN}/hero-a.png"),
            size: 48_120,
        });
        base.design.preview_error = Some(format!(
            "Headless renderer timed out while capturing {LONG_TOKEN}"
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
                        by_name: "Tanner Middleton Reviewer Name".into(),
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

        base.design.check_error = Some(format!("Check runner notice: {LONG_TOKEN}"));
        base.design.check_by_key.insert(
            (conv_id, "hero-a".into()),
            DesignCheckResponse {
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
            },
        );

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
            st.design.preview_error = base.design.preview_error.clone();
            st.design.detail_by_key = base.design.detail_by_key.clone();
            st.design.system_by_room = base.design.system_by_room.clone();
            st.design.check_error = base.design.check_error.clone();
            st.design.check_by_key = base.design.check_by_key.clone();

            let rt = run_studio_at(st, width, 1600.0);
            assert_fits_pane(
                &rt,
                PANE_KEY,
                &format!("populated {tab:?} at {width:.0}pt (long={long_strings})"),
            );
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

        // Inspector close button and Design Studio close button both stay on-screen (<= 1280).
        let insp_close = rect_of(&rt, "insp-close");
        assert!(
            insp_close[0] + insp_close[2] <= 1280.0 + TOL,
            "{tab:?}: inspector close button {insp_close:?} clipped off 1280 viewport"
        );
        let design_close = rect_of(&rt, "design-hdr-close");
        assert!(
            design_close[0] + design_close[2] <= 1280.0 + TOL,
            "{tab:?}: design close button {design_close:?} clipped off 1280 viewport"
        );
    }
}
