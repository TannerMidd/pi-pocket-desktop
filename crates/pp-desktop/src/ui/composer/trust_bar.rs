use pp_protocol::types::TrustChoice;
use pp_state::RoomState;
use rune::{Color, El, col, el, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, Kit};

use crate::app_state::{
    DesktopState, Overlay, current_trust, format_skill_names, trust_available,
};
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;
use crate::ui::sheets_settings::widgets::sheet_button;

/// Renders the project-trust prompt bar above the composer card when the owner opens a session
/// whose project has `.agents/skills` or `.pi/settings.json` and no decision yet (`web/trust.js`).
pub(super) fn render_trust_bar(
    s: &DesktopState,
    room: &RoomState,
    k: &Kit,
    t: &PocketTokens,
) -> Option<El> {
    if !trust_available(s, room) {
        return None;
    }
    let info = current_trust(room)?;
    if !info.ask || info.unreadable {
        return None;
    }
    if s.trust_deferred_folders.contains(&info.folder) {
        return None;
    }

    let room_id = room.header.id;
    let saving = s.trust_saving == Some(room_id);
    let folder_for_later = info.folder.clone();

    let detail = if info.settings {
        if !info.skills.is_empty() {
            format!(
                ".pi/settings.json sets model/thinking for new sessions only. Also unlocks .agents/skills ({}).",
                format_skill_names(&info.skills, 3)
            )
        } else {
            ".pi/settings.json sets model/thinking for new sessions only.".to_string()
        }
    } else if !info.skills.is_empty() {
        format!(
            "Trust to load .agents/skills ({}).",
            format_skill_names(&info.skills, 3)
        )
    } else {
        "Review whether Pi should trust this project.".to_string()
    };

    let distrust_btn = Button::new("Don't trust")
        .variant(ButtonVariant::Ghost)
        .control_size(ControlSize::Regular)
        .press_on_return(true)
        .disabled(saving)
        .on_press(move |st: &mut DesktopState| {
            st.set_project_trust(room_id, TrustChoice::Distrust);
        })
        .build(k)
        .key("trust-bar-distrust");

    let review_btn = Button::new("Review")
        .variant(ButtonVariant::Submit)
        .control_size(ControlSize::Regular)
        .press_on_return(true)
        .disabled(saving)
        .on_press(|st: &mut DesktopState| {
            st.open_overlay(Overlay::Trust);
        })
        .build(k)
        .key("trust-bar-review");

    let not_now_btn = sheet_button(
        row()
            .key("trust-bar-not-now")
            .help("Not now: ask again in a new tab")
            .center()
            .size(24.0, 24.0)
            .radius(t.r_control)
            .fill(Color::TRANSPARENT)
            .hover_fill(k.c.hover)
            .child(icons::svg(&icons::CLOSE, 13.0, t.muted).a11y_hidden()),
        "Not now",
        false,
        k,
        move |st: &mut DesktopState| {
            st.defer_project_trust(folder_for_later.clone());
        },
    );

    Some(
        row()
            .key("composer-trust-bar")
            .w_full()
            .items_center()
            .flex_wrap()
            .gaps(6.0, 10.0)
            .px(12.0)
            .py(7.0)
            .radius(t.r_card)
            .fill(t.card)
            .border(1.0, t.hair)
            .child(
                row()
                    .grow(1.0)
                    .fluid()
                    .items_center()
                    .gap(8.0)
                    .child(el().size(7.0, 7.0).radius(t.r_pill).fill(t.warn))
                    .child(
                        col()
                            .grow(1.0)
                            .fluid()
                            .gap(1.0)
                            .child(
                                text("Trust this project?")
                                    .font(k.ty.text_xsmall_medium)
                                    .color(t.text)
                                    .flow(),
                            )
                            .child(text(detail).font(k.ty.small).color(t.muted).flow()),
                    ),
            )
            .child(
                row()
                    .key("trust-bar-actions")
                    .items_center()
                    .gap(6.0)
                    .child(distrust_btn)
                    .child(review_btn)
                    .child(not_now_btn),
            ),
    )
}

#[cfg(test)]
mod tests {
    use pp_protocol::types::{NamedSkill, ProjectTrust, TrustChoice, WorktreeReleased};
    use rune::{Env, Runtime};

    use crate::app_state::{DesktopState, Overlay};
    use crate::text_flow::check::assert_no_horizontal_overflow;
    use crate::worker::BackendCommand;

    fn undecided_trust(cwd: &str) -> ProjectTrust {
        ProjectTrust {
            folder: cwd.to_string(),
            parent: Some("/home/user/Development".into()),
            saved: None,
            default_project_trust: Some(serde_json::Value::String("ask".into())),
            trusted: false,
            folders: vec![format!("{cwd}/.agents/skills")],
            skills: vec![
                NamedSkill {
                    name: "deploy-with-a-very-long-skill-name-without-spaces".into(),
                    description: "Ship releases".into(),
                },
                NamedSkill {
                    name: "review".into(),
                    description: "Review PRs".into(),
                },
            ],
            own_skills: Vec::new(),
            settings: true,
            ask: true,
            unreadable: false,
        }
    }

    fn has_key(rt: &Runtime<DesktopState>, key: &str) -> bool {
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.key.as_deref() == Some(key))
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
    fn b111a_p050_trust_bar_owner_shows_three_buttons_viewer_hides_and_not_now_defers() {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.app.user.role = "owner".into();
        let cwd = st.app.rooms[&101].agent.cwd.clone();
        st.app.rooms.get_mut(&101).unwrap().project_trust =
            Some((cwd.clone(), undecided_trust(&cwd)));
        drain_cmds(&mut rx);

        // 1. Owner with undecided project -> bar renders with 3 buttons and zero overflow.
        let mut rt = Runtime::new(
            st,
            crate::ui::render_root,
            (1280.0, 800.0),
            Env::new(true, 1.0),
        );
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }
        assert!(
            has_key(&rt, "composer-trust-bar"),
            "owner with undecided project must see composer-trust-bar"
        );
        assert!(has_key(&rt, "trust-bar-distrust"), "bar must show Don't trust button");
        assert!(has_key(&rt, "trust-bar-review"), "bar must show Review button");
        assert!(has_key(&rt, "trust-bar-not-now"), "bar must show Not now button");
        assert_no_horizontal_overflow(&rt, "composer-trust-bar", "trust bar at 1280x800");

        // Also check narrow viewport for zero horizontal overflow.
        let mut narrow_st = DesktopState::new_with_demo(None, None, true);
        narrow_st.apply_scene("chat");
        narrow_st.app.user.role = "owner".into();
        narrow_st.app.rooms.get_mut(&101).unwrap().project_trust =
            Some((cwd.clone(), undecided_trust(&cwd)));
        let mut narrow_rt = Runtime::new(
            narrow_st,
            crate::ui::render_root,
            (460.0, 700.0),
            Env::new(true, 1.0),
        );
        for step in 0..4 {
            narrow_rt.frame(step as f64 * 0.5);
        }
        assert!(has_key(&narrow_rt, "composer-trust-bar"));
        assert_no_horizontal_overflow(&narrow_rt, "composer-trust-bar", "trust bar at 460x700");

        // 2. Viewer -> no bar.
        rt.state.app.user.role = "viewer".into();
        rt.invalidate();
        rt.frame(2.5);
        assert!(
            !has_key(&rt, "composer-trust-bar"),
            "viewer must never see composer-trust-bar"
        );

        // 3. Owner with released worktree -> no bar.
        rt.state.app.user.role = "owner".into();
        rt.state.app.rooms.get_mut(&101).unwrap().header.worktree_released =
            Some(WorktreeReleased {
                branch: "feat/done".into(),
                source: Some("/repo".into()),
                at: 1000,
                state: "released".into(),
            });
        rt.invalidate();
        rt.frame(3.0);
        assert!(
            !has_key(&rt, "composer-trust-bar"),
            "released worktree must hide composer-trust-bar"
        );
        rt.state.app.rooms.get_mut(&101).unwrap().header.worktree_released = None;
        rt.invalidate();
        rt.frame(3.5);
        assert!(has_key(&rt, "composer-trust-bar"));

        // 4. Clicking Don't trust dispatches SetTrust { choice: Distrust }.
        rt.try_click("trust-bar-distrust").expect("click Don't trust");
        rt.frame(4.0);
        let cmds = drain_cmds(&mut rx);
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::SetTrust {
                    id: 101,
                    choice: TrustChoice::Distrust
                }
            )),
            "clicking Don't trust must send SetTrust(Distrust), got {cmds:?}"
        );
        rt.state.trust_saving = None;
        rt.invalidate();
        rt.frame(4.5);

        // 5. Clicking Review opens Overlay::Trust.
        rt.try_click("trust-bar-review").expect("click Review");
        rt.frame(5.0);
        assert_eq!(rt.state.overlay, Some(Overlay::Trust));
        rt.state.overlay = None;
        drain_cmds(&mut rx);
        rt.invalidate();
        rt.frame(5.5);

        // 6. Clicking Not now hides the bar for this tab (in memory).
        rt.try_click("trust-bar-not-now").expect("click Not now");
        rt.frame(6.0);
        assert!(
            rt.state.trust_deferred_folders.contains(&cwd),
            "Not now must record folder in trust_deferred_folders"
        );
        assert!(
            !has_key(&rt, "composer-trust-bar"),
            "Not now must hide composer-trust-bar for this tab"
        );
    }
}
