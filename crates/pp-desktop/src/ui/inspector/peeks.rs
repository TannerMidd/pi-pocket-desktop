use pp_protocol::types::{
    ConversationId, SessionListItem,
};
use pp_state::AppAction;
use rune::{
    Cursor, El, ScrollSpec, col, el, row, text,
};
use rune_kit::{Kit, ScrollBar};

use crate::app_state::DesktopState;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;

use super::widgets::{session_status_visual, empty_state, badge_pill, icon_small_button, strip_markdown_preview, truncate_chars, extract_json_line_preview};

// ---------------------------------------------------------------------------
// Peeks Tab
// ---------------------------------------------------------------------------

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
        });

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
                .child(icons::svg(&icons::GRID, 13.0, t.muted))
                .child(
                    text(format!("Live Peeks ({})", candidates.len()))
                        .font(k.ty.small_medium)
                        .color(t.muted),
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
            .child(empty_state(
                "No other active sessions",
                "Open or create another session to glance at its live progress here.",
                k,
                t,
            ));
    }

    let mut list = col().w_full().padding(10.0).gap(8.0);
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
                .scroll_bar(k),
        )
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

    let mut card = col()
        .key(format!("peek-card-{sid}"))
        .w_full()
        .padding(10.0)
        .gap(7.0)
        .radius(t.r_card)
        .fill(t.card)
        .border(
            1.0,
            if sess.approval.is_some() {
                t.warn.alpha(0.50)
            } else {
                t.hair
            },
        )
        .child(
            row()
                .w_full()
                .gap(6.0)
                .items_center()
                .child(el().size(8.0, 8.0).radius(t.r_pill).fill(dot_color))
                .child(
                    text(sess.display_title())
                        .font(k.ty.ui_medium)
                        .color(t.text)
                        .grow(1.0)
                        .min_w(0.0)
                        .truncate(),
                )
                .child(badge_pill(status_label, dot_color, t.card_raised, k, t)),
        );

    let mut meta = row().w_full().gap(6.0).items_center().child(
        text(sess.folder_basename())
            .font(k.ty.small)
            .color(t.muted)
            .truncate(),
    );
    if let Some(model) = sess.model.as_deref().filter(|m| !m.is_empty()) {
        meta = meta
            .child(text("·").font(k.ty.small).color(t.faint))
            .child(text(model).font(k.ty.small).color(t.faint).truncate());
    }
    card = card.child(meta);

    if let Some(step) = sess.step.as_ref().filter(|st| !st.text.trim().is_empty()) {
        let preview = strip_markdown_preview(&step.text);
        if !preview.is_empty() {
            card = card.child(
                col()
                    .w_full()
                    .min_w(0.0)
                    .child(
                        text(truncate_chars(&preview, 120))
                            .font(k.ty.small)
                            .color(t.body)
                            .wrap(),
                    ),
            );
        }
    } else if let Some(pk) = peek
        && let Some(line_preview) = pk.lines.last().and_then(extract_json_line_preview)
    {
        let preview = strip_markdown_preview(&line_preview);
        if !preview.is_empty() {
            card = card.child(
                col()
                    .w_full()
                    .min_w(0.0)
                    .child(
                        text(truncate_chars(&preview, 120))
                            .font(k.ty.small)
                            .color(t.muted)
                            .wrap(),
                    ),
            );
        }
    }

    // Inline approval prompt (from SessionListItem or PeekSummary)
    let approval = sess
        .approval
        .as_ref()
        .or_else(|| peek.and_then(|pk| pk.approvals.first()));
    if let Some(appr) = approval {
        let allow_id = appr.id.clone();
        let deny_id = appr.id.clone();
        let summary = if appr.subject.is_empty() {
            appr.tool.clone()
        } else {
            format!("{}: {}", appr.tool, appr.subject)
        };
        card = card.child(
            col()
                .w_full()
                .min_w(0.0)
                .padding(8.0)
                .gap(6.0)
                .radius(t.r_row)
                .fill(t.warn_soft)
                .border(1.0, t.warn.alpha(0.35))
                .child(
                    row()
                        .w_full()
                        .gap(5.0)
                        .items_start()
                        .child(icons::svg(&icons::ALERT, 13.0, t.warn))
                        .child(
                            col()
                                .grow(1.0)
                                .min_w(0.0)
                                .child(
                                    text(truncate_chars(&summary, 110))
                                        .font(k.ty.mono)
                                        .color(t.text)
                                        .wrap(),
                                ),
                        ),
                )
                .child(
                    row()
                        .gap(6.0)
                        .items_center()
                        .child(
                            row()
                                .key(format!("peek-allow-{sid}"))
                                .px(9.0)
                                .py(4.0)
                                .gap(4.0)
                                .items_center()
                                .radius(t.r_control)
                                .fill(t.ok)
                                .cursor(Cursor::Pointer)
                                .hit()
                                .on_press(move |st: &mut DesktopState| {
                                    st.dispatch(AppAction::RespondApproval {
                                        approval_id: allow_id.clone(),
                                        allow: true,
                                    });
                                })
                                .child(icons::svg(&icons::CHECK, 12.0, t.ink_on(t.ok)))
                                .child(
                                    text("Allow")
                                        .font(k.ty.small_medium)
                                        .color(t.ink_on(t.ok)),
                                ),
                        )
                        .child(
                            row()
                                .key(format!("peek-deny-{sid}"))
                                .px(9.0)
                                .py(4.0)
                                .gap(4.0)
                                .items_center()
                                .radius(t.r_control)
                                .fill(t.err_soft)
                                .border(1.0, t.err.alpha(0.45))
                                .cursor(Cursor::Pointer)
                                .hit()
                                .on_press(move |st: &mut DesktopState| {
                                    st.dispatch(AppAction::RespondApproval {
                                        approval_id: deny_id.clone(),
                                        allow: false,
                                    });
                                })
                                .child(icons::svg(&icons::CLOSE, 11.5, t.err))
                                .child(text("Deny").font(k.ty.small_medium).color(t.err)),
                        ),
                ),
        );
    }

    let is_split = s.app.split_session == Some(sid);
    let actions = row()
        .w_full()
        .gap(6.0)
        .items_center()
        .child(icon_small_button(
            &icons::ARROW_UP_RIGHT,
            "Open",
            k,
            t,
            move |st: &mut DesktopState| {
                st.select_session(sid);
            },
        ))
        .child(icon_small_button(
            &icons::SPLIT,
            if is_split { "Close Split" } else { "Split" },
            k,
            t,
            move |st: &mut DesktopState| {
                if st.app.split_session == Some(sid) {
                    st.app.split_session = None;
                } else {
                    st.app.split_session = Some(sid);
                }
            },
        ));

    card.child(actions)
}

