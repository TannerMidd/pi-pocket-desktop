use pp_protocol::types::{ConversationId, SessionListItem};
use pp_state::AppAction;
use rune::{Color, Cursor, El, Icon, ScrollSpec, col, el, row, text};
use rune_kit::Kit;

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketScrollBar, PocketTokens};
use crate::ui::boards::{can_steer, is_own_call, whole_on_tile};
use crate::ui::icons;

use super::widgets::{
    badge_pill, empty_state, icon_small_button, peek_line_preview, session_status_visual,
    strip_markdown_preview, truncate_chars,
};

// ---------------------------------------------------------------------------
// Peeks Tab
// ---------------------------------------------------------------------------

/// The sessions that the Peeks tab shows: up to 12 non-archived sessions other than the active one.
pub(crate) fn peek_candidate_ids(s: &DesktopState) -> Vec<ConversationId> {
    s.app
        .sessions
        .iter()
        .filter(|sess| !sess.is_archived() && Some(sess.id) != s.app.active_session)
        .take(12)
        .map(|sess| sess.id)
        .collect()
}

pub(super) fn render_peeks_tab(s: &DesktopState, k: &Kit, t: &PocketTokens) -> El {
    let candidates: Vec<&SessionListItem> = s
        .app
        .sessions
        .iter()
        .filter(|sess| !sess.is_archived() && Some(sess.id) != s.app.active_session)
        .take(12)
        .collect();

    let peek_ids: Vec<ConversationId> = candidates.iter().map(|sess| sess.id).collect();
    let refresh_btn =
        icon_small_button(&icons::RELOAD, "Refresh", k, t, move |st: &mut DesktopState| {
            st.dispatch(AppAction::SubscribePeeks(peek_ids.clone()));
        })
        .key("peeks-refresh")
        .role("button")
        .focusable(true)
        .press_on_return()
        .label("Refresh");

    let header = row()
        .key("peeks-toolbar")
        .w_full()
        .px(10.0)
        .py(8.0)
        .items_center()
        .justify_between()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(
            row()
                .gap(5.5)
                .items_center()
                .fluid()
                .child(icons::svg(&icons::GRID, 13.0, t.muted))
                .child(
                    text(format!("Live Peeks ({})", candidates.len()))
                        .font(k.ty.small_medium)
                        .color(t.muted)
                        .fluid()
                        .truncate(),
                ),
        )
        .child(refresh_btn);

    if candidates.is_empty() {
        return col()
            .key("peeks-tab")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .child(header)
            .child(
                empty_state(
                    "No other active sessions",
                    "Open or create another session to glance at its live progress here.",
                    k,
                    t,
                )
                .key("peeks-empty"),
            );
    }

    let mut list = col().key("peeks-list").w_full().padding(10.0).gap(8.0);
    for sess in candidates {
        list = list.child(render_peek_card(s, sess, k, t));
    }

    col()
        .key("peeks-tab")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(header)
        .child(
            col()
                .key("peeks-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(list)
                .pocket_scroll_bar(k),
        )
}

#[allow(clippy::too_many_arguments)]
fn peek_approval_button(
    key: String,
    icon: &'static Icon,
    icon_size: f32,
    label: &'static str,
    fg: Color,
    bg: Color,
    hover_bg: Color,
    border: Option<Color>,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let mut btn = row()
        .key(key)
        .px(9.0)
        .py(4.0)
        .gap(4.0)
        .items_center()
        .radius(t.r_control)
        .fill(bg)
        .hover_fill(hover_bg)
        .cursor(Cursor::Pointer)
        .hit()
        .role("button")
        .focusable(true)
        .press_on_return()
        .label(label)
        .on_press(on_press)
        .child(icons::svg(icon, icon_size, fg))
        .child(text(label).font(k.ty.small_medium).color(fg));
    if let Some(bc) = border {
        btn = btn.border(1.0, bc);
    }
    btn
}

fn render_peek_card(
    s: &DesktopState,
    sess: &SessionListItem,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let sid = sess.id;
    let peek = s.app.peeks.get(&sid);
    let (dot_color, status_label) = session_status_visual(sess, t);
    let approval = sess
        .approval
        .as_ref()
        .or_else(|| peek.and_then(|pk| pk.approvals.first()));

    let mut card = col()
        .key(format!("peek-card-{sid}"))
        .w_full()
        .padding(10.0)
        .gap(7.0)
        .radius(t.r_card)
        .fill(t.card)
        .border(
            1.0,
            if approval.is_some() {
                t.warn.alpha(0.50)
            } else {
                t.hair
            },
        )
        .child(
            row()
                .key(format!("peek-head-{sid}"))
                .w_full()
                .gap(6.0)
                .items_center()
                .child(el().size(8.0, 8.0).radius(t.r_pill).fill(dot_color))
                .child(
                    text(sess.display_title())
                        .font(k.ty.ui_medium)
                        .color(t.text)
                        .grow(1.0)
                        .fluid()
                        .truncate(),
                )
                .child(badge_pill(status_label, dot_color, t.card_raised, k, t)),
        );

    let mut meta = row()
        .key(format!("peek-meta-{sid}"))
        .w_full()
        .gap(6.0)
        .items_center()
        .child(
            text(sess.folder_basename())
                .key(format!("peek-folder-{sid}"))
                .font(k.ty.small)
                .color(t.muted)
                .fluid()
                .truncate(),
        );
    if let Some(model) = sess.model.as_deref().filter(|m| !m.is_empty()) {
        meta = meta
            .child(
                text("·")
                    .key(format!("peek-model-sep-{sid}"))
                    .font(k.ty.small)
                    .color(t.faint),
            )
            .child(
                text(model)
                    .key(format!("peek-model-{sid}"))
                    .font(k.ty.small)
                    .color(t.faint)
                    .fluid()
                    .truncate(),
            );
    }
    card = card.child(meta);

    if let Some(step) = sess.step.as_ref().filter(|st| !st.text.trim().is_empty()) {
        let preview = strip_markdown_preview(&step.text);
        if !preview.is_empty() {
            card = card.child(
                col()
                    .key(format!("peek-preview-{sid}"))
                    .w_full()
                    .min_w(0.0)
                    .child(
                        text(truncate_chars(&preview, 120))
                            .font(k.ty.small)
                            .color(t.body)
                            .flow(),
                    ),
            );
        }
    } else if let Some(pk) = peek
        && let Some((source, line_preview)) = pk.lines.last().and_then(peek_line_preview)
    {
        let preview = strip_markdown_preview(&line_preview);
        if !preview.is_empty() {
            let words = text(truncate_chars(&preview, 120))
                .key(format!("peek-preview-words-{sid}"))
                .font(k.ty.small)
                .color(t.muted);
            let body = match source {
                Some(source) => row()
                    .key(format!("peek-preview-line-{sid}"))
                    .w_full()
                    .min_w(0.0)
                    .gap(4.0)
                    .items_center()
                    .child(
                        text(source)
                            .key(format!("peek-preview-source-{sid}"))
                            .font(k.ty.small_medium)
                            .color(t.body)
                            .truncate()
                            .fluid(),
                    )
                    .child(words.truncate().grow(1.0).fluid()),
                None => words.flow(),
            };
            card = card.child(
                col()
                    .key(format!("peek-preview-{sid}"))
                    .w_full()
                    .min_w(0.0)
                    .child(body),
            );
        }
    }

    let mut showed_approval_open = false;

    // Inline approval prompt (from SessionListItem or PeekSummary; rules match web `peeks.js`).
    if let Some(appr) = approval {
        let target_sid = if appr.conversation_id != 0 {
            appr.conversation_id
        } else {
            sid
        };
        let room_appr = s
            .app
            .rooms
            .get(&target_sid)
            .and_then(|r| r.approvals.iter().find(|a| a.id == appr.id));
        let is_form = appr.form == Some(true)
            || room_appr.is_some_and(|a| {
                a.form
                    .as_ref()
                    .is_some_and(|v| !v.is_null() && v.as_bool() != Some(false))
            });
        let owner_blocked = room_appr.is_some_and(|a| a.owner_only == Some(true))
            && !s.app.user.role.eq_ignore_ascii_case("owner");
        let steer = can_steer(s);
        let whole = whole_on_tile(&appr.subject);
        let own_call = is_own_call(s, appr.requested_by.as_deref());

        let tool_label = if appr.tool.trim().is_empty() {
            "approval"
        } else {
            appr.tool.as_str()
        };

        let mut body = col()
            .key(format!("peek-approval-body-{sid}"))
            .w_full()
            .min_w(0.0)
            .gap(4.0)
            .child(
                row()
                    .key(format!("peek-approval-tool-{sid}"))
                    .w_full()
                    .gap(5.0)
                    .items_center()
                    .child(icons::svg(&icons::ALERT, 13.0, t.warn))
                    .child(
                        text(tool_label)
                            .font(k.ty.mono)
                            .color(t.warn)
                            .fluid()
                            .truncate(),
                    ),
            );

        if !appr.subject.trim().is_empty() {
            let subject_text = if whole {
                appr.subject.clone()
            } else {
                truncate_chars(&appr.subject, 110)
            };
            body = body.child(
                text(subject_text)
                    .key(format!("peek-approval-subject-{sid}"))
                    .font(k.ty.mono)
                    .color(t.text)
                    .flow(),
            );
        }

        if !appr.reason.trim().is_empty() {
            body = body.child(
                text(truncate_chars(&appr.reason, 160))
                    .key(format!("peek-approval-reason-{sid}"))
                    .font(k.ty.small)
                    .color(t.muted)
                    .flow(),
            );
        }

        let mut appr_actions = row()
            .key(format!("peek-approval-actions-{sid}"))
            .w_full()
            .gap(6.0)
            .items_center();

        if !steer || owner_blocked {
            appr_actions = appr_actions.child(peek_approval_button(
                format!("peek-approval-open-{sid}"),
                &icons::ARROW_UP_RIGHT,
                12.0,
                "Open",
                t.ink_on(t.brand),
                t.brand,
                t.brand.alpha(0.88),
                None,
                k,
                t,
                move |st: &mut DesktopState| {
                    st.select_session(target_sid);
                },
            ));
            showed_approval_open = true;
        } else if is_form {
            let decline_id = appr.id.clone();
            appr_actions = appr_actions
                .child(peek_approval_button(
                    format!("peek-decline-{sid}"),
                    &icons::CLOSE,
                    11.5,
                    "Decline",
                    t.err,
                    t.err_soft,
                    t.err.alpha(0.22),
                    Some(t.err.alpha(0.45)),
                    k,
                    t,
                    move |st: &mut DesktopState| {
                        st.dispatch(AppAction::RespondApproval {
                            approval_id: decline_id.clone(),
                            allow: false,
                        });
                    },
                ))
                .child(peek_approval_button(
                    format!("peek-approval-open-{sid}"),
                    &icons::ARROW_UP_RIGHT,
                    12.0,
                    "Open",
                    t.ink_on(t.brand),
                    t.brand,
                    t.brand.alpha(0.88),
                    None,
                    k,
                    t,
                    move |st: &mut DesktopState| {
                        st.select_session(target_sid);
                    },
                ));
            showed_approval_open = true;
        } else if !whole || own_call {
            let deny_id = appr.id.clone();
            appr_actions = appr_actions
                .child(peek_approval_button(
                    format!("peek-deny-{sid}"),
                    &icons::CLOSE,
                    11.5,
                    "Deny",
                    t.err,
                    t.err_soft,
                    t.err.alpha(0.22),
                    Some(t.err.alpha(0.45)),
                    k,
                    t,
                    move |st: &mut DesktopState| {
                        st.dispatch(AppAction::RespondApproval {
                            approval_id: deny_id.clone(),
                            allow: false,
                        });
                    },
                ))
                .child(peek_approval_button(
                    format!("peek-approval-open-{sid}"),
                    &icons::ARROW_UP_RIGHT,
                    12.0,
                    "Open",
                    t.ink_on(t.brand),
                    t.brand,
                    t.brand.alpha(0.88),
                    None,
                    k,
                    t,
                    move |st: &mut DesktopState| {
                        st.select_session(target_sid);
                    },
                ));
            showed_approval_open = true;
        } else {
            let allow_id = appr.id.clone();
            let deny_id = appr.id.clone();
            appr_actions = appr_actions
                .child(peek_approval_button(
                    format!("peek-allow-{sid}"),
                    &icons::CHECK,
                    12.0,
                    "Allow",
                    t.ink_on(t.ok),
                    t.ok,
                    t.ok.alpha(0.88),
                    None,
                    k,
                    t,
                    move |st: &mut DesktopState| {
                        st.dispatch(AppAction::RespondApproval {
                            approval_id: allow_id.clone(),
                            allow: true,
                        });
                    },
                ))
                .child(peek_approval_button(
                    format!("peek-deny-{sid}"),
                    &icons::CLOSE,
                    11.5,
                    "Deny",
                    t.err,
                    t.err_soft,
                    t.err.alpha(0.22),
                    Some(t.err.alpha(0.45)),
                    k,
                    t,
                    move |st: &mut DesktopState| {
                        st.dispatch(AppAction::RespondApproval {
                            approval_id: deny_id.clone(),
                            allow: false,
                        });
                    },
                ));
        }

        card = card.child(
            col()
                .key(format!("peek-approval-{sid}"))
                .w_full()
                .min_w(0.0)
                .padding(8.0)
                .gap(6.0)
                .radius(t.r_row)
                .fill(t.warn_soft)
                .border(1.0, t.warn.alpha(0.35))
                .child(body)
                .child(appr_actions),
        );
    }

    if !showed_approval_open {
        let actions = row()
            .key(format!("peek-actions-{sid}"))
            .w_full()
            .gap(6.0)
            .items_center()
            .child(
                icon_small_button(
                    &icons::ARROW_UP_RIGHT,
                    "Open",
                    k,
                    t,
                    move |st: &mut DesktopState| {
                        st.select_session(sid);
                    },
                )
                .key(format!("peek-open-{sid}"))
                .role("button")
                .focusable(true)
                .press_on_return()
                .label("Open"),
            );
        card = card.child(actions);
    }

    card
}

#[cfg(test)]
mod tests {
    use pp_protocol::types::{ConversationId, PeekSummary, SessionApprovalBrief, SessionListItem};
    use pp_state::{AppAction, InspectorTab, RoomState};
    use rune::{Env, Runtime};
    use serde_json::json;
    use tokio::sync::mpsc;

    use crate::app_state::DesktopState;
    use crate::text_flow::check::assert_no_horizontal_overflow;
    use crate::worker::BackendCommand;

    const ACTIVE_ID: ConversationId = 100;
    const PEEK_ID: ConversationId = 201;

    fn run_app(st: DesktopState, viewport: (f32, f32)) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(st, crate::ui::render_root, viewport, Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.016);
        }
        rt
    }

    fn drain_cmds(rx: &mut mpsc::UnboundedReceiver<BackendCommand>) -> Vec<BackendCommand> {
        let mut out = Vec::new();
        while let Ok(c) = rx.try_recv() {
            out.push(c);
        }
        out
    }

    fn has_key(rt: &Runtime<DesktopState>, key: &str) -> bool {
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.key.as_deref() == Some(key))
    }

    fn has_named_in_card(rt: &Runtime<DesktopState>, card_key: &str, name: &str) -> bool {
        let all = rt.elements();
        let Some(root_idx) = all
            .iter()
            .position(|e| !e.exiting && e.key.as_deref() == Some(card_key))
        else {
            return false;
        };
        for (idx, e) in all.iter().enumerate() {
            if e.exiting {
                continue;
            }
            let mut cur = Some(idx);
            let mut inside = false;
            while let Some(i) = cur {
                if i == root_idx {
                    inside = true;
                    break;
                }
                cur = all[i].parent;
            }
            if inside
                && (e.label.as_deref() == Some(name) || e.text.as_deref() == Some(name))
            {
                return true;
            }
        }
        false
    }

    fn peeks_state(
        approval: Option<SessionApprovalBrief>,
    ) -> (DesktopState, mpsc::UnboundedReceiver<BackendCommand>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, false);
        st.app.active_session = Some(ACTIVE_ID);
        st.app.inspector = InspectorTab::Peeks;
        st.app.user.id = "u-owner".into();
        st.app.user.role = "owner".into();

        let mut active_room = RoomState::default();
        active_room.header.id = ACTIVE_ID;
        active_room.header.title = "Active".into();
        st.app.rooms.insert(ACTIVE_ID, active_room);

        st.app.sessions.push(SessionListItem {
            id: ACTIVE_ID,
            title: Some("Active".into()),
            cwd: "/tmp/work".into(),
            updated_at: 1_765_970_000_000,
            ..Default::default()
        });

        let waiting = approval.is_some();
        st.app.sessions.push(SessionListItem {
            id: PEEK_ID,
            title: Some("Worker session".into()),
            cwd: "/tmp/work".into(),
            model: Some("claude-sonnet-4-6".into()),
            waiting,
            busy: waiting,
            approval,
            updated_at: 1_765_970_000_000,
            ..Default::default()
        });
        st.app.sessions_rev = st.app.sessions_rev.wrapping_add(1);
        (st, rx)
    }

    fn brief(
        id: &str,
        conv_id: ConversationId,
        tool: &str,
        subject: &str,
        form: Option<bool>,
        requested_by: Option<&str>,
    ) -> SessionApprovalBrief {
        SessionApprovalBrief {
            id: id.into(),
            conversation_id: conv_id,
            tool: tool.into(),
            subject: subject.into(),
            reason: "Needs confirmation".into(),
            requested_by: requested_by.map(str::to_string),
            form,
            at: 1_765_970_000_000,
            count: 1,
        }
    }

    #[test]
    fn b108e_p115_form_approval_shows_decline_and_open_never_allow() {
        let appr = brief("appr-form", 305, "ask", "Pick target", Some(true), None);
        let (st, mut rx) = peeks_state(Some(appr));
        let mut rt = run_app(st, (1280.0, 900.0));
        drain_cmds(&mut rx);

        let card_key = format!("peek-card-{PEEK_ID}");
        assert!(
            !has_named_in_card(&rt, &card_key, "Allow"),
            "form approval on a peek tile must never show Allow"
        );
        assert!(
            !has_key(&rt, &format!("peek-allow-{PEEK_ID}")),
            "form approval must not create peek-allow key"
        );
        assert!(
            has_named_in_card(&rt, &card_key, "Decline"),
            "form approval must show Decline"
        );
        assert!(
            has_named_in_card(&rt, &card_key, "Open"),
            "form approval must show Open"
        );
        assert_no_horizontal_overflow(&rt, "peeks-tab", "peek form approval");

        // Clicking Open navigates to approval.conversation_id (subagent or session).
        rt.click(&format!("peek-approval-open-{PEEK_ID}"));
        rt.frame(0.08);
        assert_eq!(
            rt.state.app.active_session,
            Some(305),
            "clicking Open on a form approval must open approval.conversation_id"
        );

        // Fresh render to verify Decline sends allow: false.
        let appr2 = brief("appr-form-2", PEEK_ID, "ask", "Pick target", Some(true), None);
        let (st2, mut rx2) = peeks_state(Some(appr2));
        let mut rt2 = run_app(st2, (1280.0, 900.0));
        drain_cmds(&mut rx2);
        rt2.click(&format!("peek-decline-{PEEK_ID}"));
        rt2.frame(0.1);
        let cmds = drain_cmds(&mut rx2);
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::App(AppAction::RespondApproval {
                    approval_id,
                    allow: false,
                }) if approval_id == "appr-form-2"
            )),
            "clicking Decline must send allow: false; got {cmds:?}"
        );
    }

    #[test]
    fn b108e_p115_call_approval_whole_on_tile_rule() {
        // 300-character command -> no Allow; Deny and Open exist.
        let long_cmd = "x".repeat(300);
        let (st_long, _rx1) = peeks_state(Some(brief(
            "appr-long",
            PEEK_ID,
            "bash",
            &long_cmd,
            None,
            None,
        )));
        let rt_long = run_app(st_long, (1280.0, 900.0));
        let card_key = format!("peek-card-{PEEK_ID}");
        assert!(
            !has_named_in_card(&rt_long, &card_key, "Allow"),
            "300-char command must NOT show Allow on a peek tile"
        );
        assert!(
            has_named_in_card(&rt_long, &card_key, "Deny"),
            "300-char command must show Deny"
        );
        assert!(
            has_named_in_card(&rt_long, &card_key, "Open"),
            "300-char command must show Open"
        );
        assert_no_horizontal_overflow(&rt_long, "peeks-tab", "peek long call approval");

        // Multi-line short command -> no Allow; Deny and Open exist.
        let (st_multi, _rx2) = peeks_state(Some(brief(
            "appr-multi",
            PEEK_ID,
            "bash",
            "echo one\necho two",
            None,
            None,
        )));
        let rt_multi = run_app(st_multi, (1280.0, 900.0));
        assert!(
            !has_named_in_card(&rt_multi, &card_key, "Allow"),
            "multi-line command must NOT show Allow"
        );
        assert!(has_named_in_card(&rt_multi, &card_key, "Deny"));
        assert!(has_named_in_card(&rt_multi, &card_key, "Open"));

        // 20-character one-line command -> Allow and Deny exist.
        let short_cmd = "cargo test -p state!";
        assert_eq!(short_cmd.chars().count(), 20);
        let (st_short, mut rx3) = peeks_state(Some(brief(
            "appr-short",
            PEEK_ID,
            "bash",
            short_cmd,
            None,
            None,
        )));
        let mut rt_short = run_app(st_short, (1280.0, 900.0));
        drain_cmds(&mut rx3);
        assert!(
            has_named_in_card(&rt_short, &card_key, "Allow"),
            "20-char one-line command must show Allow"
        );
        assert!(has_named_in_card(&rt_short, &card_key, "Deny"));
        assert_no_horizontal_overflow(&rt_short, "peeks-tab", "peek short call approval");

        rt_short.click(&format!("peek-allow-{PEEK_ID}"));
        rt_short.frame(0.1);
        let cmds = drain_cmds(&mut rx3);
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::App(AppAction::RespondApproval {
                    approval_id,
                    allow: true,
                }) if approval_id == "appr-short"
            )),
            "clicking Allow must send allow: true; got {cmds:?}"
        );

        // Exact 80-char boundary -> Allow; 81 chars -> no Allow, Deny + Open.
        let exact_80 = "a".repeat(80);
        let (st_80, _rx4) = peeks_state(Some(brief("appr-80", PEEK_ID, "bash", &exact_80, None, None)));
        let rt_80 = run_app(st_80, (1280.0, 900.0));
        assert!(has_named_in_card(&rt_80, &card_key, "Allow"));

        let over_81 = "a".repeat(81);
        let (st_81, _rx5) = peeks_state(Some(brief("appr-81", PEEK_ID, "bash", &over_81, None, None)));
        let rt_81 = run_app(st_81, (1280.0, 900.0));
        assert!(!has_named_in_card(&rt_81, &card_key, "Allow"));
        assert!(has_named_in_card(&rt_81, &card_key, "Deny"));
        assert!(has_named_in_card(&rt_81, &card_key, "Open"));
    }

    #[test]
    fn b108e_p115_own_call_with_rule_on_hides_allow() {
        let card_key = format!("peek-card-{PEEK_ID}");

        // Non-owner with approval_rule = "others" and own requested_by -> no Allow, Deny + Open exist.
        let (mut st, _rx) = peeks_state(Some(brief(
            "appr-own",
            PEEK_ID,
            "bash",
            "ls -la",
            None,
            Some("u-alice"),
        )));
        st.app.server_meta.approval_rule = Some("others".into());
        st.app.user.id = "u-alice".into();
        st.app.user.role = "member".into();
        let rt = run_app(st, (1280.0, 900.0));
        assert!(
            !has_named_in_card(&rt, &card_key, "Allow"),
            "non-owner must NOT get Allow on own call when approval_rule = others"
        );
        assert!(has_named_in_card(&rt, &card_key, "Deny"));
        assert!(has_named_in_card(&rt, &card_key, "Open"));

        // Owner with approval_rule = "others" and own requested_by -> Allow exists.
        let (mut st_owner, _rx2) = peeks_state(Some(brief(
            "appr-own",
            PEEK_ID,
            "bash",
            "ls -la",
            None,
            Some("u-alice"),
        )));
        st_owner.app.server_meta.approval_rule = Some("others".into());
        st_owner.app.user.id = "u-alice".into();
        st_owner.app.user.role = "owner".into();
        let rt_owner = run_app(st_owner, (1280.0, 900.0));
        assert!(
            has_named_in_card(&rt_owner, &card_key, "Allow"),
            "owner may still Allow own call even when approval_rule = others"
        );

        // Viewer -> no Allow, no Deny; Open exists.
        let (mut st_viewer, _rx3) = peeks_state(Some(brief(
            "appr-v",
            PEEK_ID,
            "bash",
            "ls -la",
            None,
            None,
        )));
        st_viewer.app.user.id = "u-bob".into();
        st_viewer.app.user.role = "viewer".into();
        let rt_viewer = run_app(st_viewer, (1280.0, 900.0));
        assert!(!has_named_in_card(&rt_viewer, &card_key, "Allow"));
        assert!(!has_named_in_card(&rt_viewer, &card_key, "Deny"));
        assert!(has_named_in_card(&rt_viewer, &card_key, "Open"));
    }

    #[test]
    fn b108e_x50_peek_card_children_are_keyed_across_data_loads() {
        let (st, _rx) = peeks_state(None);
        let mut rt = run_app(st, (1280.0, 900.0));

        // Load live peek lines into the card (the exact transition that triggered X-50).
        rt.state.app.peeks.insert(
            PEEK_ID,
            PeekSummary {
                conversation_id: PEEK_ID,
                lines: vec![json!({ "text": "Running cargo test" })],
                agents: Vec::new(),
                approvals: vec![brief(
                    "appr-live",
                    PEEK_ID,
                    "bash",
                    "cargo test",
                    None,
                    None,
                )],
            },
        );
        rt.state.app.sessions_rev = rt.state.app.sessions_rev.wrapping_add(1);
        rt.invalidate();
        rt.frame(0.2);
        rt.frame(0.25);

        let card_key = format!("peek-card-{PEEK_ID}");
        let all = rt.elements();
        let card_idx = all
            .iter()
            .position(|e| !e.exiting && e.key.as_deref() == Some(card_key.as_str()))
            .expect("peek card element");
        let direct_children: Vec<_> = all
            .iter()
            .filter(|e| !e.exiting && e.parent == Some(card_idx))
            .collect();
        assert!(
            direct_children.len() >= 4,
            "expected header, meta, preview, approval (+ actions) under peek card"
        );
        for child in &direct_children {
            assert!(
                child.key.is_some(),
                "every direct child of {card_key} must carry a .key(..) to avoid unkeyed sibling shift; found unkeyed child at {}",
                child.path
            );
        }
        for parent_key in [
            format!("peek-meta-{PEEK_ID}"),
            format!("peek-approval-{PEEK_ID}"),
            format!("peek-approval-body-{PEEK_ID}"),
            format!("peek-approval-actions-{PEEK_ID}"),
            format!("peek-actions-{PEEK_ID}"),
        ] {
            let p_idx = all
                .iter()
                .position(|e| !e.exiting && e.key.as_deref() == Some(parent_key.as_str()))
                .unwrap_or_else(|| panic!("missing keyed container {parent_key}"));
            for child in all.iter().filter(|e| !e.exiting && e.parent == Some(p_idx)) {
                assert!(
                    child.key.is_some(),
                    "every direct child of {parent_key} must carry a .key(..); found unkeyed child at {}",
                    child.path
                );
            }
        }
        assert!(
            has_key(&rt, "peeks-list"),
            "peeks list container must be keyed"
        );
        assert_no_horizontal_overflow(&rt, "peeks-tab", "peek card after live peek load");
    }

    fn t57_has_text(rt: &Runtime<DesktopState>, needle: &str) -> bool {
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.text.as_deref().is_some_and(|t| t.contains(needle)))
    }

    fn t57_peek_event(text: &str) -> crate::worker::BackendEvent {
        crate::worker::BackendEvent::Server(pp_protocol::ServerEvent::Peek(PeekSummary {
            conversation_id: PEEK_ID,
            lines: vec![json!({ "text": text })],
            agents: Vec::new(),
            approvals: Vec::new(),
        }))
    }

    /// X-130: a new peek line with the same number of peeks shows at once: the inspector memo
    /// reads a peeks revision, not the count.
    #[test]
    fn t57_x130_new_peek_line_with_the_same_count_redraws_peeks() {
        let (st, _rx) = peeks_state(None);
        let mut rt = run_app(st, (1280.0, 900.0));
        let first = t57_peek_event("Running cargo test");
        rt.update(move |s, _tx| s.take_backend_event(first));
        rt.frame(0.2);
        assert!(t57_has_text(&rt, "Running cargo test"));

        let second = t57_peek_event("Writing the report");
        rt.update(move |s, _tx| s.take_backend_event(second));
        rt.frame(0.3);
        assert_eq!(rt.state.app.peeks.len(), 1, "same count");
        assert!(
            t57_has_text(&rt, "Writing the report"),
            "the new peek line must show"
        );
        assert!(!t57_has_text(&rt, "Running cargo test"));
    }

    /// X-130: the approval rule changes who gets Allow in a peek card.
    #[test]
    fn t57_x130_approval_rule_change_redraws_peeks() {
        let (mut st, _rx) = peeks_state(Some(brief(
            "appr-own",
            PEEK_ID,
            "bash",
            "ls -la",
            None,
            Some("u-alice"),
        )));
        st.app.user.id = "u-alice".into();
        st.app.user.role = "member".into();
        let card_key = format!("peek-card-{PEEK_ID}");
        let mut rt = run_app(st, (1280.0, 900.0));
        assert!(has_named_in_card(&rt, &card_key, "Allow"), "no rule: Allow");

        rt.update(|s, _tx| s.app.server_meta.approval_rule = Some("others".into()));
        rt.frame(0.2);
        assert!(
            !has_named_in_card(&rt, &card_key, "Allow"),
            "rule \"others\": a member must not get Allow on an own call"
        );
    }

    /// The words of the Peeks tile preview of worker `PEEK_ID` whose last peek line is a `user` line.
    #[inline(never)]
    fn own2_tile_preview(message: &str) -> String {
        let (mut st, _rx) = peeks_state(None);
        st.app.peeks.insert(
            PEEK_ID,
            PeekSummary {
                conversation_id: PEEK_ID,
                lines: vec![json!({ "kind": "user", "text": message })],
                agents: Vec::new(),
                approvals: Vec::new(),
            },
        );
        let rt = run_app(st, (1280.0, 900.0));
        assert_no_horizontal_overflow(&rt, "peeks-tab", "peek tile with a user line");
        let key = format!("peek-preview-{PEEK_ID}");
        let all = rt.elements();
        let Some(root) = all
            .iter()
            .position(|e| !e.exiting && e.key.as_deref() == Some(key.as_str()))
        else {
            return String::new();
        };
        let mut parts = Vec::new();
        for (idx, e) in all.iter().enumerate() {
            let mut cur = Some(idx);
            while let Some(i) = cur {
                if i == root {
                    if !e.exiting
                        && let Some(t) = &e.text
                    {
                        parts.push(t.clone());
                    }
                    break;
                }
                cur = all[i].parent;
            }
        }
        let shown = parts.join(" ");
        eprintln!("own2 tile: {shown:?}");
        shown
    }

    /// X-353: a `user` line in the Peeks tile shows its source and its words, never the relay marker.
    #[test]
    fn own2_x353_peek_tile_user_line_gist() {
        let cases: [(&str, &str, &str); 5] = [
            (
                "[via linked session session-1f4ed39c-78ed-40bb-acba-c46e70683231] Message from linked session session-1f4ed39c-78ed-40bb-acba-c46e70683231, written by another session's agent.\n<linked-session-message>\nFix the team bar.\n</linked-session-message>",
                "From a linked session",
                "Fix the team bar.",
            ),
            (
                "[via linked session session-abc] Message from linked session session-abc, written by another session's agent.\n<linked-session-message>\nA long message that the server cut",
                "From a linked session",
                "A long message that the server cut",
            ),
            ("[via PiP] Check the build.", "Via PiP", "Check the build."),
            (
                "[via relay discord-with-a-very-long-channel-name-that-keeps-going-on-and-on] Hello from the chat.",
                "Via relay discord",
                "Hello from the chat.",
            ),
            ("[scheduled] Run the nightly check.", "Scheduled", "Run the nightly check."),
        ];
        for (message, source, words) in cases {
            let got = own2_tile_preview(message);
            assert!(
                !got.contains("[via")
                    && !got.contains("[scheduled]")
                    && !got.contains("Message from linked session")
                    && !got.contains("linked-session-message"),
                "raw relay text in the tile: {got:?}"
            );
            assert!(got.contains(source), "source {source:?} missing: {got:?}");
            assert!(got.contains(words), "words {words:?} missing: {got:?}");
        }
    }

    /// CH-02: a Peeks tile whose last line is an `artifact` call shows its title, not its SVG.
    #[test]
    fn ch02_peek_tile_artifact_call_shows_its_title() {
        let (mut st, _rx) = peeks_state(None);
        st.app.peeks.insert(
            PEEK_ID,
            PeekSummary {
                conversation_id: PEEK_ID,
                lines: vec![json!({ "kind": "tool", "name": "artifact", "args": { "id": "flow", "title": "Server to Desktop Flow", "content": "<svg xmlns=\"http://www.w3.org/2000/svg\"><rect/></svg>" }, "status": "running" })],
                agents: Vec::new(),
                approvals: Vec::new(),
            },
        );
        let rt = run_app(st, (1280.0, 900.0));
        let texts: Vec<String> = rt
            .elements()
            .iter()
            .filter(|e| !e.exiting)
            .filter_map(|e| e.text.clone())
            .collect();
        assert!(
            texts.iter().any(|t| t.contains("Artifact Server to Desktop Flow")),
            "{texts:?}"
        );
        assert!(!texts.iter().any(|t| t.contains("<svg")), "{texts:?}");
    }
}
