use pp_protocol::types::{ProjectTrust, TrustChoice};
use pp_state::paths::short_path;
use rune::{Color, Cursor, El, ScrollSpec, col, el, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, Kit};

use crate::app_state::{
    DesktopState, current_trust, effective_room_cwd, format_skill_names, trust_available,
};
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketScrollBar, PocketTokens};
use crate::ui::icons;
use crate::ui::overlays::{badge_pill, push_modal};

use super::close_parity_overlay;
use super::widgets::{empty_state_box, parity_modal_header};

fn default_project_trust_str(info: &ProjectTrust) -> Option<&str> {
    info.default_project_trust.as_ref().and_then(|v| v.as_str())
}

/// Whether Pi was told not to trust the project (`web/trust.js:196`).
fn is_distrusted(info: &ProjectTrust) -> bool {
    !info.trusted
        && !info.unreadable
        && (info.saved.as_ref().is_some_and(|s| !s.trusted)
            || (info.saved.is_none() && default_project_trust_str(info) == Some("never")))
}

/// Where the trust decision comes from, in one sentence (`web/trust.js:229`).
fn status_sentence(info: &ProjectTrust, home: Option<&str>) -> String {
    if info.unreadable {
        return "Pi's trust store (~/.pi/agent/trust.json) cannot be read, so no project is trusted, and no answer can be saved until it is mended or deleted.".to_string();
    }
    let Some(saved) = info.saved.as_ref() else {
        return match default_project_trust_str(info) {
            Some("always") => {
                "Trusted: no decision is saved for it, and Pi's defaultProjectTrust setting trusts every project.".to_string()
            }
            Some("never") => {
                "Not trusted: no decision is saved for it, and Pi's defaultProjectTrust setting trusts no project.".to_string()
            }
            _ if !info.skills.is_empty() => {
                "No decision yet. Until there is one, Pi Pocket leaves its skills in .agents/skills off.".to_string()
            }
            _ => "No decision yet.".to_string(),
        };
    };
    let what = if saved.trusted {
        "Trusted"
    } else {
        "Not trusted"
    };
    if saved.path == info.folder {
        format!("{what}.")
    } else {
        format!(
            "{what}, as the folder it is in: {}.",
            short_path(&saved.path, home)
        )
    }
}

/// What the project's own skills do here, one sentence per place (`web/trust.js:203`).
fn own_skills_texts(info: &ProjectTrust) -> Vec<String> {
    let mut texts = Vec::new();
    if !info.skills.is_empty() {
        let state = if info.trusted {
            "Pi has them."
        } else {
            "They load once you trust it."
        };
        texts.push(format!(
            "In .agents/skills: {}. {state}",
            format_skill_names(&info.skills, 8)
        ));
    }
    if !info.own_skills.is_empty() {
        let state = if is_distrusted(info) {
            "They stay off while it is not trusted."
        } else {
            "They load unless you choose Don't trust."
        };
        texts.push(format!(
            "In .pi/skills: {}. {state}",
            format_skill_names(&info.own_skills, 8)
        ));
    }
    if texts.is_empty() {
        if info.settings {
            texts.push("It has no skills of its own.".to_string());
        } else {
            texts.push(
                "It has no skills of its own, so this changes nothing in Pi Pocket here."
                    .to_string(),
            );
        }
    }
    texts
}

fn bare_path(path: &str) -> &str {
    path.trim_end_matches(['/', '\\'])
}

fn is_windows_drive_root(bare: &str) -> bool {
    let bytes = bare.as_bytes();
    bytes.len() == 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

fn is_saved(info: &ProjectTrust, path: &str, trusted: bool) -> bool {
    info.saved
        .as_ref()
        .is_some_and(|s| s.path == path && s.trusted == trusted)
}

#[allow(clippy::too_many_arguments)]
fn choice_card(
    key: &'static str,
    label: &str,
    detail: Option<&str>,
    warning: Option<&str>,
    current: bool,
    disabled: bool,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let radio = if current {
        el().size(18.0, 18.0)
            .radius(9.0)
            .fill(Color::TRANSPARENT)
            .border(5.0, t.brand)
    } else {
        el().size(18.0, 18.0)
            .radius(9.0)
            .fill(Color::TRANSPARENT)
            .border(1.5, t.hair_strong)
    };

    let mut text_col = col().grow(1.0).fluid().gap(2.0).child(
        text(label)
            .font(k.ty.ui_medium)
            .color(if disabled { t.muted } else { t.text })
            .flow(),
    );
    if let Some(detail) = detail {
        text_col = text_col.child(text(detail).font(k.ty.mono).color(t.muted).flow());
    }
    if let Some(warning) = warning {
        text_col = text_col.child(text(warning).font(k.ty.small).color(t.warn).flow());
    }

    let mut card = row()
        .key(key)
        .role("button")
        .label(label)
        .w_full()
        .items_center()
        .gap(12.0)
        .padding(12.0)
        .radius(t.r_card)
        .fill(if current { t.brand_soft } else { t.card })
        .border(
            1.0,
            if current {
                t.brand.alpha(0.55)
            } else {
                t.hair
            },
        )
        .child(radio)
        .child(text_col);

    if current {
        card = card.child(text("✓ current").font(k.ty.small_medium).color(t.brand));
    }

    if disabled {
        card.disabled(true).cursor(Cursor::Default).hit()
    } else {
        card.focusable(true)
            .press_on_return()
            .hover_fill(if current {
                t.brand_soft
            } else {
                t.card_raised
            })
            .cursor(Cursor::Pointer)
            .hit()
            .on_press(on_press)
    }
}

pub(super) fn push_trust(overlays: &mut Vec<El>, s: &DesktopState, k: &Kit, t: &PocketTokens) {
    let room = s.app.active_room();
    let home = s.app.server_meta.home.as_deref();
    let subtitle = room
        .map(effective_room_cwd)
        .filter(|cwd| !cwd.is_empty())
        .map(|cwd| short_path(cwd, home));

    let header = parity_modal_header(
        &icons::SHIELD,
        t.brand,
        "Project trust",
        subtitle.as_deref(),
        k,
    );

    let mut body = col().w_full().padding(16.0).gap(12.0);
    if let Some(room) = room {
        let room_id = room.header.id;
        let cwd = effective_room_cwd(room);
        let is_owner = s.app.user.role.eq_ignore_ascii_case("owner");
        let available = trust_available(s, room);
        let saving = s.trust_saving == Some(room_id);

        if let Some(info) = current_trust(room) {
            let (badge_lbl, fg, bg) = if info.unreadable {
                ("Unreadable", t.err, t.err_soft)
            } else if info.trusted {
                ("Trusted", t.ok, t.ok_soft)
            } else if is_distrusted(info) {
                ("Not trusted", t.warn, t.warn_soft)
            } else {
                ("Undecided", t.link, t.card_raised)
            };

            let status_card = col()
                .key("trust-status-card")
                .w_full()
                .min_w(0.0)
                .padding(12.0)
                .gap(8.0)
                .radius(t.r_card)
                .fill(t.card)
                .border(1.0, fg.alpha(0.4))
                .child(
                    row()
                        .w_full()
                        .items_center()
                        .gap(8.0)
                        .child(
                            col()
                                .grow(1.0)
                                .fluid()
                                .child(
                                    text(short_path(&info.folder, home))
                                        .font(k.ty.mono)
                                        .color(t.text)
                                        .flow(),
                                ),
                        )
                        .child(badge_pill(badge_lbl, fg, bg, k, t)),
                )
                .child(
                    text(status_sentence(info, home))
                        .font(k.ty.ui_compact)
                        .color(t.body)
                        .flow(),
                );

            body = body.child(status_card);

            let mut details_col = col().w_full().min_w(0.0).gap(8.0);
            for line in own_skills_texts(info) {
                details_col =
                    details_col.child(text(line).font(k.ty.ui_compact).color(t.body).flow());
            }
            if info.settings {
                details_col = details_col.child(
                    text("In .pi/settings.json: model and thinking defaults apply to new sessions after trust (overridden if Menu → Default model is set).")
                        .font(k.ty.ui_compact)
                        .color(t.body)
                        .flow(),
                );
            }
            details_col = details_col.child(
                text("Pi's CLI goes by the same decision, saved in ~/.pi/agent/trust.json. There, trusting a project also loads its .pi settings, extensions, and packages, which run code on this machine. Trust only folders whose contents you trust.")
                    .font(k.ty.small)
                    .color(t.muted)
                    .flow(),
            );
            body = body.child(details_col);

            if !available {
                let note = if !is_owner {
                    "Only the owner can change this."
                } else {
                    "Project trust is not available after a worktree has been released."
                };
                body = body.child(
                    text(note)
                        .font(k.ty.small)
                        .color(t.muted)
                        .flow(),
                );
            } else if !info.unreadable {
                let mut choices = col().key("trust-choices").w_full().min_w(0.0).gap(8.0);

                choices = choices.child(choice_card(
                    "trust-choice-trust",
                    "Trust this folder",
                    None,
                    None,
                    is_saved(info, &info.folder, true),
                    saving,
                    k,
                    t,
                    move |st| st.set_project_trust(room_id, TrustChoice::Trust),
                ));

                choices = choices.child(choice_card(
                    "trust-choice-distrust",
                    "Don't trust",
                    None,
                    None,
                    is_saved(info, &info.folder, false),
                    saving,
                    k,
                    t,
                    move |st| st.set_project_trust(room_id, TrustChoice::Distrust),
                ));

                if let Some(parent) = info.parent.as_deref().filter(|p| !p.is_empty()) {
                    let parent_bare = bare_path(parent);
                    let at_home = home
                        .filter(|h| !h.is_empty())
                        .is_some_and(|h| parent_bare == bare_path(h));
                    let wide =
                        at_home || parent_bare.is_empty() || is_windows_drive_root(parent_bare);
                    let label = if at_home {
                        "Trust your whole home folder"
                    } else {
                        "Trust the folder above it"
                    };
                    let detail = format!("{} · every project in it", short_path(parent, home));
                    let warning = wide.then_some(
                        "Every project in it is trusted, now and later, and can run code on this machine.",
                    );

                    choices = choices.child(choice_card(
                        "trust-choice-parent",
                        label,
                        Some(&detail),
                        warning,
                        is_saved(info, parent, true),
                        saving,
                        k,
                        t,
                        move |st| st.set_project_trust(room_id, TrustChoice::TrustParent),
                    ));
                }

                body = body.child(choices);
            }
        } else if !is_owner {
            if let Some(sub) = subtitle.as_deref() {
                body = body.child(text(sub).font(k.ty.mono).color(t.text).flow());
            }
            body = body.child(
                text("Only the owner can change this.")
                    .font(k.ty.small)
                    .color(t.muted)
                    .flow(),
            );
        } else if !available {
            body = body.child(empty_state_box(
                "Worktree released",
                "Project trust is not available after a worktree has been released.",
                k,
                t,
            ));
        } else if let Some((err_cwd, err_msg)) = s.trust_load_error.get(&room_id)
            && err_cwd == cwd
        {
            body = body.child(
                col()
                    .key("trust-load-error")
                    .w_full()
                    .min_w(0.0)
                    .padding(12.0)
                    .gap(8.0)
                    .radius(t.r_card)
                    .fill(t.err_soft)
                    .border(1.0, t.err.alpha(0.4))
                    .child(text(err_msg).font(k.ty.small).color(t.err).flow())
                    .child(
                        row().justify_end().child(
                            Button::new("Retry")
                                .variant(ButtonVariant::Outline)
                                .control_size(ControlSize::Mini)
                                .on_press(move |st: &mut DesktopState| {
                                    st.maybe_load_trust(room_id, true);
                                })
                                .build(k)
                                .key("trust-retry-load"),
                        ),
                    ),
            );
        } else if s.app.demo_mode || cwd.is_empty() {
            body = body.child(empty_state_box(
                "No project trust metadata",
                "Connect to a Pi Pocket server to view and update project trust.",
                k,
                t,
            ));
        } else {
            body = body.child(empty_state_box(
                "Loading project trust…",
                "Checking whether Pi trusts this project.",
                k,
                t,
            ));
        }
    } else {
        body = body.child(empty_state_box(
            "No active session",
            "Open a session to inspect workspace project trust.",
            k,
            t,
        ));
    }

    let card = col().w_full().min_h(0.0).child(header).child(
        col()
            .key("trust-scroll")
            .w_full()
            .h(430.0)
            .shrink()
            .min_h(0.0)
            .scroll(ScrollSpec::default())
            .child(body)
            .pocket_scroll_bar(k),
    );

    push_modal(
        overlays,
        "project-trust",
        560.0,
        560.0,
        false,
        t,
        card,
        close_parity_overlay,
    );
}

#[cfg(test)]
mod tests {
    use pp_protocol::types::{NamedSkill, ProjectTrust, SavedTrust, TrustChoice};
    use rune::{Env, Runtime};

    use crate::app_state::{DesktopState, Overlay};
    use crate::text_flow::check::assert_no_horizontal_overflow;
    use crate::worker::BackendCommand;

    fn has_key(rt: &Runtime<DesktopState>, key: &str) -> bool {
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.key.as_deref() == Some(key))
    }

    fn has_text_containing(rt: &Runtime<DesktopState>, needle: &str) -> bool {
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.text.as_deref().is_some_and(|t| t.contains(needle)))
    }

    fn drain_cmds(
        rx: &mut tokio::sync::mpsc::UnboundedReceiver<BackendCommand>,
    ) -> Vec<BackendCommand> {
        let mut out = Vec::new();
        while let Ok(cmd) = rx.try_recv() {
            out.push(cmd);
        }
        out
    }

    #[test]
    fn b111a_p050_trust_sheet_choices_dispatch_set_trust_and_offer_parent_warning() {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.app.user.role = "owner".into();
        st.app.server_meta.home = Some("/home/owner".into());
        let long_cwd = "/home/owner/a-very-long-workspace-folder-name-without-any-spaces-for-wrapping-proof";
        {
            let room = st.app.rooms.get_mut(&101).unwrap();
            room.header.cwd = long_cwd.into();
            room.agent.cwd = long_cwd.into();
            room.project_trust = Some((
                long_cwd.into(),
                ProjectTrust {
                    folder: long_cwd.into(),
                    parent: Some("/home/owner".into()),
                    saved: None,
                    default_project_trust: Some(serde_json::Value::String("ask".into())),
                    trusted: false,
                    folders: vec![format!("{long_cwd}/.agents/skills")],
                    skills: vec![NamedSkill {
                        name: "deploy".into(),
                        description: "Deploy project".into(),
                    }],
                    own_skills: vec![NamedSkill {
                        name: "lint".into(),
                        description: "Run linter".into(),
                    }],
                    settings: true,
                    ask: true,
                    unreadable: false,
                },
            ));
        }
        st.open_overlay(Overlay::Trust);
        drain_cmds(&mut rx);

        let mut rt = Runtime::new(
            st,
            crate::ui::render_root,
            (1280.0, 800.0),
            Env::new(true, 1.0),
        );
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }

        // 1. All 3 choice cards appear, home parent shows wide warning, and zero overflow.
        assert!(has_key(&rt, "trust-choice-trust"));
        assert!(has_key(&rt, "trust-choice-distrust"));
        assert!(has_key(&rt, "trust-choice-parent"));
        assert!(
            has_text_containing(&rt, "Trust your whole home folder"),
            "parent == home must offer 'Trust your whole home folder'"
        );
        assert!(
            has_text_containing(&rt, "Every project in it is trusted"),
            "home parent must show wide-trust warning"
        );
        assert!(
            has_text_containing(&rt, "In .agents/skills: deploy"),
            "sheet must list .agents/skills"
        );
        assert!(
            has_text_containing(&rt, "In .pi/skills: lint"),
            "sheet must list .pi/skills"
        );
        assert_no_horizontal_overflow(&rt, "project-trust", "trust sheet at 1280x800");

        // 2. Clicking each choice dispatches SetTrust (never RunExtensionCommand).
        rt.try_click("trust-choice-trust")
            .expect("click Trust this folder");
        rt.frame(2.5);
        let cmds = drain_cmds(&mut rx);
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::SetTrust {
                    id: 101,
                    choice: TrustChoice::Trust
                }
            )),
            "expected SetTrust(Trust), got {cmds:?}"
        );
        assert!(
            !cmds.iter().any(|c| matches!(
                c,
                BackendCommand::App(pp_state::AppAction::RunExtensionCommand { .. })
            )),
            "must never dispatch RunExtensionCommand for trust: {cmds:?}"
        );

        rt.state.trust_saving = None;
        rt.invalidate();
        rt.frame(3.0);
        rt.try_click("trust-choice-distrust")
            .expect("click Don't trust");
        rt.frame(3.5);
        let cmds = drain_cmds(&mut rx);
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::SetTrust {
                    id: 101,
                    choice: TrustChoice::Distrust
                }
            )),
            "expected SetTrust(Distrust), got {cmds:?}"
        );

        rt.state.trust_saving = None;
        rt.invalidate();
        rt.frame(4.0);
        rt.try_click("trust-choice-parent")
            .expect("click Trust parent");
        rt.frame(4.5);
        let cmds = drain_cmds(&mut rx);
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::SetTrust {
                    id: 101,
                    choice: TrustChoice::TrustParent
                }
            )),
            "expected SetTrust(TrustParent), got {cmds:?}"
        );

        // 3. When parent is None (root), no parent choice is offered; saved folder shows current mark.
        rt.state.trust_saving = None;
        {
            let trust = &mut rt
                .state
                .app
                .rooms
                .get_mut(&101)
                .unwrap()
                .project_trust
                .as_mut()
                .unwrap()
                .1;
            trust.parent = None;
            trust.trusted = true;
            trust.saved = Some(SavedTrust {
                path: long_cwd.into(),
                trusted: true,
            });
        }
        rt.invalidate();
        rt.frame(5.0);
        assert!(!has_key(&rt, "trust-choice-parent"));
        assert!(has_text_containing(&rt, "✓ current"));

        // 4. Unreadable trust store hides all choices and explains why.
        rt.state
            .app
            .rooms
            .get_mut(&101)
            .unwrap()
            .project_trust
            .as_mut()
            .unwrap()
            .1
            .unreadable = true;
        rt.invalidate();
        rt.frame(5.5);
        assert!(!has_key(&rt, "trust-choice-trust"));
        assert!(!has_key(&rt, "trust-choice-distrust"));
        assert!(has_text_containing(&rt, "cannot be read"));

        // 5. Viewer sees "Only the owner can change this." and no choice buttons.
        rt.state.app.user.role = "viewer".into();
        rt.state
            .app
            .rooms
            .get_mut(&101)
            .unwrap()
            .project_trust
            .as_mut()
            .unwrap()
            .1
            .unreadable = false;
        rt.invalidate();
        rt.frame(6.0);
        assert!(!has_key(&rt, "trust-choice-trust"));
        assert!(has_text_containing(&rt, "Only the owner can change this."));
    }
}
