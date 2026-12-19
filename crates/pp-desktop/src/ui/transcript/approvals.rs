use std::collections::HashMap;

use pp_protocol::types::ApprovalRequest;
use rune::{Cursor, El, col, el, row, text};
use rune_kit::{Kit, headless};

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketTokens, mix};
use crate::ui::icons;
use crate::ui::sheets_settings::widgets::sheet_button;
use crate::worker::BackendCommand;

use super::ask::render_ask_card;

// ---------------------------------------------------------------------------
// AskCard Interactive Multi-Question Forms & Lancet Guard Approval Cards
// ---------------------------------------------------------------------------

pub(super) fn render_approval_card(
    s: &DesktopState,
    approval: &ApprovalRequest,
    pane_key: &str,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    if let Some(form) = approval.parsed_form() {
        return render_ask_card(s, approval, &form, pane_key, k, t);
    }

    let aid = approval.id.as_str();
    let tool_label = if approval.tool.trim().is_empty() {
        "tool"
    } else {
        approval.tool.as_str()
    };

    let code_subject = approval
        .command
        .as_deref()
        .filter(|c| !c.trim().is_empty())
        .unwrap_or(approval.subject.as_str());

    let own_call = s.app.server_meta.approval_rule.as_deref() == Some("others")
        && s.app.user.role != "owner"
        && !s.app.user.id.is_empty()
        && approval.requested_by.as_deref() == Some(s.app.user.id.as_str());

    let mut header = row()
        .key(format!("{pane_key}-appr-{aid}-hdr"))
        .w_full()
        .min_w(0.0)
        .items_center()
        .gap(8.0)
        .child(icons::svg(&icons::SHIELD, 15.0, t.warn))
        .child(
            text(format!("Approval required · {tool_label}"))
                .font(k.ty.ui_medium)
                .color(t.warn)
                .truncate(),
        )
        .child(el().grow(1.0));

    if let Some(by) = approval
        .requested_by
        .as_deref()
        .filter(|b| !b.trim().is_empty())
    {
        header = header.child(
            el().key(format!("{pane_key}-appr-{aid}-by"))
                .px(7.0)
                .py(2.0)
                .radius(t.r_pill)
                .fill(t.well)
                .border(1.0, t.hair)
                .fluid()
                .child(text(by).font(k.ty.small).color(t.muted).truncate()),
        );
    }

    let mut card = col()
        .key(format!("{pane_key}-appr-{aid}"))
        .w_full()
        .min_w(0.0)
        .padding(14.0)
        .gap(10.0)
        .radius(t.r_window)
        .fill(t.warn_soft)
        .border(1.5, t.warn)
        .child(header);

    if !approval.reason.trim().is_empty() {
        card = card.child(
            text(approval.reason.as_str())
                .font(k.ty.ui)
                .color(t.text)
                .wrap()
                .wrap_anywhere()
                .selectable(true)
                .selection_color(k.selection()),
        );
    }

    if !code_subject.trim().is_empty() {
        let prefix = if tool_label.eq_ignore_ascii_case("bash")
            || tool_label.eq_ignore_ascii_case("shell")
            || approval.command.is_some()
        {
            "$ "
        } else {
            ""
        };
        card = card.child(
            col().key(format!("{pane_key}-appr-{aid}-code"))
                .w_full()
                .px(10.0)
                .py(8.0)
                .radius(t.r_row)
                .fill(t.well)
                .border(1.0, t.hair_strong)
                .child(
                    text(format!("{prefix}{code_subject}"))
                        .font(k.ty.mono)
                        .color(t.text)
                        .wrap_anywhere()
                        .selectable(true)
                        .selection_color(k.selection()),
                ),
        );
    }

    if own_call {
        card = card.child(
            text("Approval rule requires another member to approve your own tool call.")
                .font(k.ty.small)
                .color(t.muted)
                .wrap(),
        );
    }

    if !crate::ui::boards::can_steer(s) {
        return card.child(
            text("Waiting for someone who can steer to answer.")
                .key(format!("{pane_key}-appr-{aid}-waiting"))
                .font(k.ty.small)
                .color(t.muted)
                .wrap(),
        );
    }

    let deny_id = approval.id.clone();
    let allow_id = approval.id.clone();

    let deny_visual = row()
        .key(format!("{pane_key}-appr-{aid}-deny"))
        .min_w(24.0)
        .min_h(24.0)
        .center()
        .px(13.0)
        .py(6.0)
        .radius(t.r_control)
        .fill(t.card_raised)
        .hover_fill(t.err_soft)
        .press_fill(k.c.pressed)
        .border(1.0, t.hair_strong)
        .child(text("Deny").font(k.ty.ui_medium).color(t.err));
    let deny_btn = sheet_button(
        deny_visual,
        "Deny",
        false,
        k,
        move |state: &mut DesktopState| {
            respond_approval_with_values(state, deny_id.clone(), false, None);
        },
    );

    let allow_visual = row()
        .key(format!("{pane_key}-appr-{aid}-allow"))
        .min_w(24.0)
        .min_h(24.0)
        .center()
        .px(15.0)
        .py(6.0)
        .radius(t.r_control)
        .fill(if own_call {
            t.card_raised.alpha(0.55)
        } else {
            t.brand_fill
        })
        .child(text("Allow").font(k.ty.ui_medium).color(if own_call {
            t.faint
        } else {
            t.brand_fill_ink
        }));

    let allow_btn = if own_call {
        headless::Button::new(allow_visual.cursor(Cursor::Default).hit())
            .label("Allow")
            .disabled(true)
            .build()
    } else {
        let brand_hover = if t.is_light {
            mix(t.brand_fill, t.text, 0.12)
        } else {
            mix(t.brand_fill, t.text, 0.10)
        };
        let brand_press = if t.is_light {
            mix(t.brand_fill, t.text, 0.22)
        } else {
            mix(t.brand_fill, t.desk, 0.14)
        };
        sheet_button(
            allow_visual.hover_fill(brand_hover).press_fill(brand_press),
            "Allow",
            false,
            k,
            move |state: &mut DesktopState| {
                respond_approval_with_values(state, allow_id.clone(), true, None);
            },
        )
    };

    card.child(
        row()
            .key(format!("{pane_key}-appr-{aid}-actions"))
            .w_full()
            .justify_end()
            .items_center()
            .gap(8.0)
            .child(deny_btn)
            .child(allow_btn),
    )
}

pub(super) fn respond_approval_with_values(
    state: &mut DesktopState,
    id: String,
    allow: bool,
    values: Option<HashMap<String, String>>,
) {
    state.ask_drafts.remove(&id);
    state.ask_other_drafts.remove(&id);
    let prefix_other = format!("ask-other:{id}:");
    let prefix_plain = format!("ask-plain:{id}:");
    state
        .surface_text_edits
        .retain(|k, _| !k.starts_with(&prefix_other) && !k.starts_with(&prefix_plain));

    for room in state.app.rooms.values_mut() {
        room.approvals.retain(|a| a.id != id);
    }
    state.save_prefs();
    for sess in &mut state.app.sessions {
        if sess.approval.as_ref().is_some_and(|a| a.id == id) {
            sess.approval = None;
            sess.waiting = false;
        }
    }

    let notice = if values.is_some() {
        if allow { "Answer submitted" } else { "Question declined" }
    } else if allow {
        "Approval allowed"
    } else {
        "Approval denied"
    };
    state.app.push_notice("info", notice);
    state.send_command(BackendCommand::RespondApprovalWithValues { id, allow, values });
}

#[cfg(test)]
mod a11y4_tests {
    use pp_protocol::types::ApprovalRequest;
    use pp_state::{ConnectionStatus, InspectorTab};
    use rune::{Color, Env, Key, KeyEvent, Mods, PaintCommand, Runtime};
    use tokio::sync::mpsc;

    use crate::app_state::DesktopState;
    use crate::text_flow::check::assert_no_horizontal_overflow;
    use crate::theme_kit::build_kit_cached_for_state;
    use crate::worker::BackendCommand;

    const VIEW: (f32, f32) = (1280.0, 800.0);

    fn run(st: DesktopState, size: (f32, f32)) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(st, crate::ui::render_root, size, Env::new(true, 1.0));
        for step in 1..=6 {
            rt.frame(f64::from(step) * 0.25);
        }
        rt
    }

    fn key_press(rt: &mut Runtime<DesktopState>, key: Key, clock: &mut f64) {
        rt.key(KeyEvent {
            key,
            mods: Mods::NONE,
        });
        *clock += 0.05;
        rt.frame(*clock);
    }

    fn find_el(rt: &Runtime<DesktopState>, key: &str) -> rune::ElementInfo {
        rt.elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("expected element with key `{key}`"))
    }

    fn color_close(a: Color, b: Color) -> bool {
        (a.r - b.r).abs() < 1e-3
            && (a.g - b.g).abs() < 1e-3
            && (a.b - b.b).abs() < 1e-3
            && (a.a - b.a).abs() < 1e-3
    }

    fn has_kit_focus_ring(
        rt: &mut Runtime<DesktopState>,
        clock: f64,
        ring_color: Color,
    ) -> bool {
        let snap = rt.frame_snapshot(clock);
        snap.snapshot.commands.iter().any(|cmd| {
            matches!(
                cmd,
                PaintCommand::Outline {
                    width,
                    offset,
                    color,
                    ..
                } if (*width - 2.0).abs() < 0.05
                    && (*offset - 2.0).abs() < 0.05
                    && color_close(*color, ring_color)
            )
        })
    }

    fn drain_commands(rx: &mut mpsc::UnboundedReceiver<BackendCommand>) -> Vec<BackendCommand> {
        let mut out = Vec::new();
        while let Ok(cmd) = rx.try_recv() {
            out.push(cmd);
        }
        out
    }

    fn chat_approval_state() -> (DesktopState, mpsc::UnboundedReceiver<BackendCommand>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.app.inspector = InspectorTab::None;
        st.app.server_url = "https://pocket.example.test".into();
        st.app.connection = ConnectionStatus::Connected {
            url: st.app.server_url.clone(),
        };
        st.app.user.id = "u-me".into();
        st.app.user.role = "owner".into();
        (st, rx)
    }

    fn tab_to(rt: &mut Runtime<DesktopState>, key: &str, clock: &mut f64) -> bool {
        for _ in 0..160 {
            key_press(rt, Key::Tab, clock);
            if rt.presented_focus_key() == Some(key) {
                return true;
            }
        }
        false
    }

    #[inline(never)]
    fn check_tab_order_focus_ring_and_return_deny() {
        let (st, mut rx) = chat_approval_state();
        let focus_ring_color = build_kit_cached_for_state(&st).c.border_focus;
        let mut rt = run(st, VIEW);
        let _ = drain_commands(&mut rx);

        let deny_key = "primary-appr-appr-901-deny";
        let allow_key = "primary-appr-appr-901-allow";

        for (key, expected_text) in [(deny_key, "Deny"), (allow_key, "Allow")] {
            let info = find_el(&rt, key);
            assert_eq!(info.role, "button", "AY-04: `{key}` must have role button");
            assert!(info.focusable, "AY-04: `{key}` must be a Tab stop");
            assert!(!info.disabled, "AY-04: `{key}` must be enabled");
            let name = info
                .accessible_name
                .as_deref()
                .or(info.label.as_deref())
                .unwrap_or("");
            assert!(
                name.starts_with(expected_text),
                "AY-04: `{key}` accessible name `{name}` must start with `{expected_text}`"
            );
            assert!(
                info.target[2] >= 24.0 && info.target[3] >= 24.0,
                "AY-04: `{key}` hit target {:?} must be at least 24x24 pt",
                info.target
            );
        }

        let issues: Vec<String> = rt
            .a11y_audit()
            .into_iter()
            .filter(|i| i.key.as_deref() == Some(deny_key) || i.key.as_deref() == Some(allow_key))
            .map(|i| format!("{:?}: {}", i.rule, i.detail))
            .collect();
        assert!(
            issues.is_empty(),
            "AY-04: Deny/Allow must have zero a11y_audit issues: {issues:?}"
        );
        assert_no_horizontal_overflow(
            &rt,
            "primary-appr-appr-901",
            "AY-04 approval card at 1280x800",
        );

        // Walk Tab: Deny must come first, followed immediately by Allow (web order).
        let mut clock = 2.0;
        let mut seen = Vec::new();
        let mut deny_ring = false;
        let mut allow_ring = false;
        for _ in 0..160 {
            key_press(&mut rt, Key::Tab, &mut clock);
            if let Some(k) = rt.presented_focus_key().map(str::to_owned) {
                if k == deny_key {
                    deny_ring = has_kit_focus_ring(&mut rt, clock, focus_ring_color);
                    seen.push(k);
                } else if k == allow_key {
                    allow_ring = has_kit_focus_ring(&mut rt, clock, focus_ring_color);
                    seen.push(k);
                    break;
                }
            }
        }
        assert_eq!(
            seen,
            vec![deny_key.to_string(), allow_key.to_string()],
            "AY-04: Tab order inside approval card must be Deny then Allow (web order)"
        );
        assert!(deny_ring, "AY-04: focused Deny must paint kit focus ring");
        assert!(allow_ring, "AY-04: focused Allow must paint kit focus ring");

        // Tab back to Deny and press Return -> RespondApprovalWithValues { allow: false }.
        assert!(
            tab_to(&mut rt, deny_key, &mut clock),
            "AY-04: Tab must reach Deny again"
        );
        let _ = drain_commands(&mut rx);
        key_press(&mut rt, Key::Enter, &mut clock);
        let cmds = drain_commands(&mut rx);
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::RespondApprovalWithValues {
                    id,
                    allow: false,
                    values: None,
                } if id == "appr-901"
            )),
            "AY-04: Return on Deny must dispatch allow=false: {cmds:?}"
        );
    }

    #[inline(never)]
    fn check_space_activates_allow() {
        let (st, mut rx) = chat_approval_state();
        let mut rt = run(st, VIEW);
        let _ = drain_commands(&mut rx);

        let mut clock = 2.0;
        assert!(
            tab_to(&mut rt, "primary-appr-appr-901-allow", &mut clock),
            "AY-04: Tab must reach Allow button"
        );
        let _ = drain_commands(&mut rx);
        key_press(&mut rt, Key::Text(" ".into()), &mut clock);
        let cmds = drain_commands(&mut rx);
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::RespondApprovalWithValues {
                    id,
                    allow: true,
                    values: None,
                } if id == "appr-901"
            )),
            "AY-04: Space on Allow must dispatch allow=true: {cmds:?}"
        );
    }

    #[inline(never)]
    fn check_own_call_disabled_allow_uses_t121_pattern() {
        let (mut st, _rx) = chat_approval_state();
        st.app.server_meta.approval_rule = Some("others".into());
        st.app.user.id = "u-guest".into();
        st.app.user.role = "collaborator".into();
        if let Some(room) = st.app.rooms.get_mut(&101)
            && let Some(appr) = room.approvals.first_mut()
        {
            appr.requested_by = Some("u-guest".into());
        }

        let rt = run(st, VIEW);
        let allow = find_el(&rt, "primary-appr-appr-901-allow");
        assert_eq!(allow.role, "button", "T-121: disabled Allow must have role button");
        assert!(allow.disabled, "T-121: own_call Allow must have disabled=true");
        assert!(!allow.focusable, "T-121: disabled Allow must not be a Tab stop");
        assert_eq!(
            allow.accessible_name.as_deref().or(allow.label.as_deref()),
            Some("Allow"),
            "T-121: disabled Allow must keep accessible name"
        );

        let deny = find_el(&rt, "primary-appr-appr-901-deny");
        assert_eq!(deny.role, "button");
        assert!(deny.focusable, "own_call Deny must remain a Tab stop");
        assert!(!deny.disabled, "own_call Deny must remain enabled");
    }

    #[test]
    fn a11y4_approval_buttons_are_tab_stops() {
        check_tab_order_focus_ring_and_return_deny();
        check_space_activates_allow();
        check_own_call_disabled_allow_uses_t121_pattern();
    }

    #[test]
    fn p110_viewer_cannot_see_approval_buttons() {
        let (mut st, _rx) = chat_approval_state();
        st.app.user.role = "viewer".into();
        let rt = run(st, VIEW);
        let keys: Vec<String> = rt
            .elements()
            .into_iter()
            .filter(|e| !e.exiting)
            .filter_map(|e| e.key.clone())
            .collect();
        for key in ["primary-appr-appr-901-deny", "primary-appr-appr-901-allow"] {
            assert!(
                !keys.iter().any(|k| k == key),
                "a viewer must not see the approval button `{key}`"
            );
        }
        let texts: Vec<String> = rt
            .elements()
            .into_iter()
            .filter(|e| !e.exiting)
            .filter_map(|e| e.text.clone())
            .collect();
        assert!(
            texts
                .iter()
                .any(|t| t == "Waiting for someone who can steer to answer."),
            "a viewer sees who answers: {texts:?}"
        );
    }

    #[inline(never)]
    fn check_initial_mount_no_autofocus_on_allow() {
        let (st, mut rx) = chat_approval_state();
        let mut rt = run(st, VIEW);
        let _ = drain_commands(&mut rx);

        let allow_key = "primary-appr-appr-901-allow";
        assert_ne!(
            rt.presented_focus_key(),
            Some(allow_key),
            "AY-04 safety: Allow must never receive autofocus on mount"
        );

        // Pressing Return or Space immediately must not approve the tool call.
        let mut clock = 2.0;
        key_press(&mut rt, Key::Enter, &mut clock);
        key_press(&mut rt, Key::Text(" ".into()), &mut clock);
        let cmds = drain_commands(&mut rx);
        assert!(
            !cmds.iter().any(|c| matches!(
                c,
                BackendCommand::RespondApprovalWithValues { allow: true, .. }
            )),
            "AY-04 safety: Enter/Space on initial mount must never Allow: {cmds:?}"
        );
    }

    #[inline(never)]
    fn check_dynamic_approval_no_autofocus_and_deny_first_stop() {
        let (mut st, mut rx) = chat_approval_state();
        if let Some(room) = st.app.rooms.get_mut(&101) {
            room.approvals.clear();
        }
        let mut rt = run(st, VIEW);
        let _ = drain_commands(&mut rx);

        // A new approval arrives dynamically while viewing the session.
        if let Some(room) = rt.state.app.rooms.get_mut(&101) {
            room.approvals.push(ApprovalRequest {
                id: "appr-new".into(),
                conversation_id: Some(101),
                tool: "bash".into(),
                subject: "rm -rf /tmp/test-sandbox".into(),
                reason: "Confirm destructive command".into(),
                command: Some("rm -rf /tmp/test-sandbox".into()),
                requested_by: Some("u-me".into()),
                ..Default::default()
            });
        }
        rt.invalidate();
        let mut clock = 2.0;
        for _ in 0..4 {
            clock += 0.25;
            rt.frame(clock);
        }

        let deny_key = "primary-appr-appr-new-deny";
        let allow_key = "primary-appr-appr-new-allow";
        assert_ne!(
            rt.presented_focus_key(),
            Some(allow_key),
            "AY-04 safety: dynamically arriving Allow must never receive autofocus"
        );

        // First Tab stop belonging to the approval card must be Deny, never Allow.
        let mut first_card_stop = None;
        for _ in 0..160 {
            key_press(&mut rt, Key::Tab, &mut clock);
            if let Some(k) = rt.presented_focus_key()
                && k.starts_with("primary-appr-appr-new-")
            {
                first_card_stop = Some(k.to_string());
                break;
            }
        }
        assert_eq!(
            first_card_stop.as_deref(),
            Some(deny_key),
            "AY-04 safety: first Tab stop of approval card must be Deny, got {first_card_stop:?}"
        );

        // Next Tab stop is Allow.
        key_press(&mut rt, Key::Tab, &mut clock);
        assert_eq!(
            rt.presented_focus_key(),
            Some(allow_key),
            "AY-04: Allow must follow Deny in Tab order"
        );
    }

    #[test]
    fn a11y4_allow_has_no_autofocus() {
        check_initial_mount_no_autofocus_on_allow();
        check_dynamic_approval_no_autofocus_and_deny_first_stop();
    }
}

