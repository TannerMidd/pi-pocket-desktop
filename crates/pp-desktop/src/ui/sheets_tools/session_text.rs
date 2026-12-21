use pp_state::{ActiveModal, AppAction};
use rune::{El, ScrollSpec, Tx, col, row, text};
use rune_kit::{Kit, TextArea};

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketScrollBar, PocketTokens};
use crate::ui::icons;
use crate::ui::sheets_settings::widgets::{primary_icon_btn, secondary_btn};

use super::widgets::{empty_modal_body, modal_header};

// ---------------------------------------------------------------------------
// 7. Multiline Session Text Modal (Instructions / CompactCustom / ResetHandoff)
// ---------------------------------------------------------------------------

pub fn render_session_text_modal(s: &DesktopState, kind: ActiveModal, k: &Kit) -> El {
    let t = k.ext::<PocketTokens>();
    let Some(cid) = s.app.active_session else {
        return col()
            .key("session-text-modal-empty")
            .w_full()
            .child(modal_header(&icons::SLIDERS, "Session Action", None, k, &t))
            .child(empty_modal_body(
                "No active session",
                "Open a session first to run this action.",
                k,
                &t,
            ));
    };

    let room_title = s
        .app
        .active_room()
        .map(|r| r.display_title().to_string())
        .unwrap_or_else(|| format!("Session #{cid}"));

    // TextArea takes its editable line metrics from the kit, not from the field.
    let mut editor = k.clone();
    let mut metrics = k
        .metrics
        .text_area
        .unwrap_or_else(|| rune_kit::TextAreaMetrics::kit(k));
    metrics.style = crate::ui::controls::editor_style(metrics.style);
    editor.metrics.text_area = Some(metrics);
    let (header_icon, title, subtitle, placeholder, cta_label, area) = match kind {
        ActiveModal::SessionInstructions => {
            let area = TextArea::new(&s.instructions_edit)
                .placeholder(
                    "Persistent instructions appended to Pi's system prompt for this session…",
                )
                .width(None)
                .rows(10)
                .return_inserts_newline(true)
                .autofocus()
                .on_edit(|st: &mut DesktopState| &mut st.instructions_edit)
                .on_submit(move |st: &mut DesktopState, _tx: &mut Tx| {
                    let text = st.instructions_edit.text.clone();
                    st.app.active_modal = None;
                    st.dispatch(AppAction::SetInstructions { id: cid, text });
                })
                .build(&editor);
            (
                &icons::EDIT,
                "Session Instructions",
                format!("{room_title} · Saved to session config"),
                "Instructions",
                "Save Instructions",
                area,
            )
        }
        ActiveModal::CompactCustom => {
            let area = TextArea::new(&s.compact_instructions_edit)
                .placeholder("Optional focus instructions (e.g. preserve API contracts, error traces, and TODOs)…")
                .width(None)
                .rows(8)
                .return_inserts_newline(true)
                .autofocus()
                .on_edit(|st: &mut DesktopState| &mut st.compact_instructions_edit)
                .on_submit(move |st: &mut DesktopState, _tx: &mut Tx| {
                    let raw = st.compact_instructions_edit.text.trim().to_string();
                    st.app.active_modal = None;
                    st.dispatch(AppAction::CompactWithInstructions {
                        id: cid,
                        instructions: (!raw.is_empty()).then_some(raw),
                    });
                })
                .build(&editor);
            (
                &icons::COMPACT,
                "Compact with Instructions",
                format!("{room_title} · Guide what stays in context"),
                "Compaction focus",
                "Compact Context",
                area,
            )
        }
        ActiveModal::ResetHandoff => {
            let area = TextArea::new(&s.reset_handoff_edit)
                .placeholder("Optional handoff note carried into the fresh context window…")
                .width(None)
                .rows(8)
                .return_inserts_newline(true)
                .autofocus()
                .on_edit(|st: &mut DesktopState| &mut st.reset_handoff_edit)
                .on_submit(move |st: &mut DesktopState, _tx: &mut Tx| {
                    let raw = st.reset_handoff_edit.text.trim().to_string();
                    st.app.active_modal = None;
                    st.dispatch(AppAction::ResetWithNote {
                        id: cid,
                        note: (!raw.is_empty()).then_some(raw),
                    });
                })
                .build(&editor);
            (
                &icons::FORK,
                "New Context with Handoff",
                format!("{room_title} · Start a fresh context window"),
                "Handoff note",
                "Start Fresh Context",
                area,
            )
        }
        _ => {
            return col()
                .key("session-text-modal-fallback")
                .w_full()
                .child(modal_header(&icons::SLIDERS, "Session", None, k, &t));
        }
    };

    let cancel_btn = secondary_btn("sess-txt-cancel", "Cancel", k, &t, |st| {
        st.app.active_modal = None;
    });

    let submit_btn = primary_icon_btn(
        "sess-txt-submit",
        &icons::CHECK,
        13.0,
        cta_label,
        k,
        &t,
        move |st| match kind {
            ActiveModal::SessionInstructions => {
                let text = st.instructions_edit.text.clone();
                st.app.active_modal = None;
                st.dispatch(AppAction::SetInstructions { id: cid, text });
            }
            ActiveModal::CompactCustom => {
                let raw = st.compact_instructions_edit.text.trim().to_string();
                st.app.active_modal = None;
                st.dispatch(AppAction::CompactWithInstructions {
                    id: cid,
                    instructions: (!raw.is_empty()).then_some(raw),
                });
            }
            ActiveModal::ResetHandoff => {
                let raw = st.reset_handoff_edit.text.trim().to_string();
                st.app.active_modal = None;
                st.dispatch(AppAction::ResetWithNote {
                    id: cid,
                    note: (!raw.is_empty()).then_some(raw),
                });
            }
            _ => {
                st.app.active_modal = None;
            }
        },
    );

    col()
        .key("session-text-modal-card")
        .w_full()
        .min_h(0.0)
        .child(modal_header(header_icon, title, Some(&subtitle), k, &t))
        .child(
            col()
                .key("sess-txt-scroll")
                .w_full()
                .shrink()
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(
                    col()
                        .w_full()
                        .padding(28.0)
                        .gap(12.0)
                        .child(text(placeholder).font(k.ty.ui_medium).color(t.text).flow())
                        .child(area),
                )
                .pocket_scroll_bar(k),
        )
        .child(
            row()
                .w_full()
                .px(28.0)
                .py(16.0)
                .gap(12.0)
                .items_center()
                .justify_between()
                .fill(t.card)
                .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
                .child(
                    text(format!(
                        "{} to submit · Esc to cancel",
                        icons::mod_chord("Enter")
                    ))
                    .font(k.ty.small)
                    .color(t.muted)
                    .grow(1.0)
                    .min_w(0.0)
                    .flow(),
                )
                .child(
                    row()
                        .gap(12.0)
                        .items_center()
                        .child(cancel_btn)
                        .child(submit_btn),
                ),
        )
}

#[cfg(test)]
mod tool_sheet_layout_tests {
    use pp_protocol::types::{ArtifactOverviewEntry, BackgroundTaskItem, PiCliSessionItem};
    use pp_state::{ActiveModal, InspectorTab};
    use rune::{A11yAuditRule, Env, Key, KeyEvent, Mods, Runtime};

    use crate::app_state::DesktopState;
    use crate::text_flow::check::assert_no_horizontal_overflow;

    const VIEWPORTS: [(f32, f32); 3] = [(860.0, 560.0), (1440.0, 900.0), (1920.0, 1080.0)];

    fn base_state() -> DesktopState {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.user.id = "u-owner".into();
        st.app.user.role = "owner".into();
        st.app.artifacts = vec![ArtifactOverviewEntry {
            session: 101,
            session_title: "Desktop Polish".into(),
            id: "spec.md".into(),
            title: "Dialog Specification".into(),
            kind_type: "text/markdown".into(),
            current: 2,
            versions: 2,
            size: 1024,
            updated_at: 1_765_970_000_000,
        }];
        st.app.pi_sessions = vec![PiCliSessionItem {
            path: "/tmp/pi-sessions/polish.jsonl".into(),
            title: "Dialog Polish Session".into(),
            cwd: "/work/pi-pocket-desktop".into(),
            modified: 1_765_970_000_000,
            messages: 18,
        }];
        if let Some(room) = st.app.rooms.get_mut(&101) {
            room.background = vec![BackgroundTaskItem {
                id: "bg-1".into(),
                task_id: 1,
                command: "cargo test --workspace".into(),
                cwd: "/work/pi-pocket-desktop".into(),
                status: "running".into(),
                ..Default::default()
            }];
            room.selected_bg_task = Some(1);
            room.selected_bg_output = Some("running 42 tests...\ntest ok\n".into());
        }
        st
    }

    fn settle(rt: &mut Runtime<DesktopState>) {
        for step in 0..4 {
            rt.frame(step as f64 * 0.25);
        }
    }

    #[test]
    fn tool_modals_roomy_layout_and_zero_overflow_across_viewports() {
        let cases: &[(&str, &str, ActiveModal)] = &[
            ("artifacts", "artifacts-panel", ActiveModal::Artifacts),
            ("background", "background-panel", ActiveModal::Background),
            ("hooks", "hooks-panel", ActiveModal::Hooks),
            ("memory", "memory-panel", ActiveModal::Memory),
            ("pi-sessions", "pi-sessions-panel", ActiveModal::PiSessions),
            (
                "session-instructions",
                "session-text-panel",
                ActiveModal::SessionInstructions,
            ),
        ];

        for &(name, panel_key, modal) in cases {
            for size in VIEWPORTS {
                let mut st = base_state();
                st.app.active_modal = Some(modal);
                let mut rt = Runtime::new(st, crate::ui::render_root, size, Env::new(true, 1.0));
                settle(&mut rt);

                let (rect, _) = rt
                    .presented(panel_key)
                    .unwrap_or_else(|| panic!("{name}: missing `{panel_key}` at {size:?}"));
                assert!(
                    rect[0] >= 0.0
                        && rect[1] >= 0.0
                        && rect[0] + rect[2] <= size.0 + 0.5
                        && rect[1] + rect[3] <= size.1 + 0.5,
                    "{name}: panel {rect:?} must stay inside viewport {size:?}"
                );
                assert_no_horizontal_overflow(&rt, panel_key, &format!("{name} at {size:?}"));
            }

            // Escape dismisses and a11y audit has zero critical label/role issues.
            let mut st = base_state();
            st.app.active_modal = Some(modal);
            let mut rt = Runtime::new(
                st,
                crate::ui::render_root,
                (1440.0, 900.0),
                Env::new(true, 1.0),
            );
            settle(&mut rt);
            let bad: Vec<_> = rt
                .a11y_audit()
                .into_iter()
                .filter(|i| {
                    matches!(
                        i.rule,
                        A11yAuditRule::UnnamedControl
                            | A11yAuditRule::FocusRoleMismatch
                            | A11yAuditRule::LabelInNameMismatch
                    )
                })
                .collect();
            assert!(bad.is_empty(), "{name}: critical a11y issues: {bad:?}");

            rt.key(KeyEvent {
                key: Key::Escape,
                mods: Mods::NONE,
            });
            rt.frame(1.25);
            assert!(
                rt.state.app.active_modal.is_none(),
                "{name}: Escape must dismiss modal"
            );
        }
    }

    #[test]
    fn browser_and_floating_pip_stay_roomy_and_overflow_free() {
        for size in VIEWPORTS {
            // Browser inspector tab.
            let mut st = base_state();
            st.app.inspector = InspectorTab::Browser;
            let mut rt = Runtime::new(st, crate::ui::render_root, size, Env::new(true, 1.0));
            settle(&mut rt);
            let url_slot = rt.presented("browser-url-slot").unwrap().0;
            let preset = rt.presented("browser-preset-desktop").unwrap().0;
            assert!(url_slot[3] >= 38.0, "browser URL input >= 38pt");
            assert!(preset[3] >= 34.0, "browser viewport pill >= 34pt");
            assert_no_horizontal_overflow(
                &rt,
                "browser-inspector",
                &format!("Browser at {size:?}"),
            );

            // Floating PiP overlay.
            let mut st = base_state();
            st.pip_float.open = true;
            let mut rt = Runtime::new(st, crate::ui::render_root, size, Env::new(true, 1.0));
            settle(&mut rt);
            let panel = rt.presented("pip-floating-panel").unwrap().0;
            let input = rt.presented("pip-input-slot").unwrap().0;
            assert!(
                panel[0] >= 0.0
                    && panel[1] >= 0.0
                    && panel[0] + panel[2] <= size.0 + 0.5
                    && panel[1] + panel[3] <= size.1 + 0.5,
                "PiP panel {panel:?} must stay inside {size:?}"
            );
            assert!(input[3] >= 38.0, "PiP input height {} >= 38pt", input[3]);
            assert_no_horizontal_overflow(
                &rt,
                "pip-floating-panel",
                &format!("Floating PiP at {size:?}"),
            );
        }
    }
}
