use std::collections::HashMap;

use pp_protocol::types::{ConversationId, SessionListItem};
use pp_state::family::FamilyIndex;
use pp_state::group_sessions_priority;
use rune::{Color, Cursor, El, ScrollSpec, TextStyle, col, el, row, text};
use rune_kit::{Kit, ScrollBar};

use crate::app_state::{DesktopState, WorkspaceBoard};
use crate::theme_kit::PocketTokens;
use crate::ui::icons;

use super::row::render_session_row_with_family;
use super::{render_empty_list, render_section_header, render_sidebar_section_label};


fn render_stat_tile(label: &str, value: usize, accent: Color, t: &PocketTokens, k: &Kit) -> El {
    col()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .padding(8.0)
        .gap(2.0)
        .radius(t.r_card)
        .fill(t.card)
        .border(1.0, t.hair)
        .child(
            text(value.to_string())
                .font(TextStyle::new(16.0, 620.0).mono().lh(20.0))
                .color(accent),
        )
        .child(text(label).font(k.ty.small).color(t.muted).truncate())
}

pub(super) fn render_activity_page(s: &DesktopState, t: &PocketTokens, k: &Kit) -> El {
    let buckets = group_sessions_priority(&s.app);
    let family = FamilyIndex::build(&s.app.sessions);
    let by_id: HashMap<ConversationId, &SessionListItem> =
        s.app.sessions.iter().map(|sess| (sess.id, sess)).collect();
    let ref_now_ms = s
        .app
        .sessions
        .iter()
        .map(|x| x.updated_at)
        .max()
        .unwrap_or(0);

    let failed_count = buckets
        .needs_you
        .iter()
        .filter(|x| x.is_failed() || x.has_failed_agents())
        .count();
    let active_total = buckets.needs_you.len() + buckets.working.len();
    let subagents_active = s
        .app
        .subagents_board
        .iter()
        .filter(|sub| matches!(sub.derived_state(), "working" | "waiting"))
        .count();
    let subagents_board_open = matches!(s.workspace_board, Some(WorkspaceBoard::Subagents));
    let running_board_open = matches!(s.workspace_board, Some(WorkspaceBoard::Running));

    let header = row()
        .key("sidebar-activity-header")
        .w_full()
        .px(12.0)
        .pt(12.0)
        .pb(10.0)
        .gap(8.0)
        .items_center()
        .child(
            text("Activity")
                .font(TextStyle::new(15.5, 650.0).lh(20.0).tracking(-0.15))
                .color(t.text),
        )
        .child(
            el().px(6.0)
                .py(1.5)
                .radius(t.r_pill)
                .fill(if active_total > 0 {
                    t.brand_soft
                } else {
                    t.well
                })
                .child(
                    text(active_total.to_string())
                        .font(TextStyle::new(10.5, 560.0).mono().lh(13.0))
                        .color(if active_total > 0 { t.brand } else { t.muted }),
                ),
        );

    let stats_row = row()
        .w_full()
        .px(12.0)
        .pb(8.0)
        .gap(6.0)
        .child(render_stat_tile(
            "Waiting",
            buckets.needs_you.len(),
            t.warn,
            t,
            k,
        ))
        .child(render_stat_tile(
            "Working",
            buckets.working.len(),
            t.brand,
            t,
            k,
        ))
        .child(render_stat_tile("Failed", failed_count, t.err, t, k));

    // Sleek borderless quick-launch Workspace Board rows
    let board_rows = col()
        .key("activity-board-cards")
        .w_full()
        .px(8.0)
        .pb(8.0)
        .gap(2.0)
        .child(render_sidebar_section_label("BOARDS", false, t))
        .child(
            row()
                .key("activity-board-subagents")
                .w_full()
                .px(10.0)
                .py(7.0)
                .gap(10.0)
                .items_center()
                .radius(8.0)
                .fill(if subagents_board_open {
                    t.card_raised
                } else {
                    Color::TRANSPARENT
                })
                .hover_fill(t.card_raised)
                .cursor(Cursor::Pointer)
                .hit()
                .on_press(|st: &mut DesktopState| {
                    st.open_workspace_board(WorkspaceBoard::Subagents);
                })
                .child(el().w(18.0).center().child(icons::svg(
                    &icons::LAYERS,
                    15.0,
                    if subagents_board_open {
                        t.brand
                    } else {
                        t.muted
                    },
                )))
                .child(
                    col()
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .gap(1.5)
                        .child(
                            text("Subagents Board")
                                .font(TextStyle::new(12.5, 540.0).lh(16.0))
                                .color(if subagents_board_open { t.brand } else { t.text })
                                .truncate(),
                        )
                        .child(
                            text(if subagents_active > 0 {
                                format!("{subagents_active} active across workspace")
                            } else {
                                "Monitor, steer & dismiss subagents".to_string()
                            })
                            .font(TextStyle::new(11.0, 420.0).lh(14.5))
                            .color(t.muted)
                            .truncate(),
                        ),
                )
                .child(icons::svg(
                    &icons::ARROW_UP_RIGHT,
                    13.0,
                    if subagents_board_open {
                        t.brand
                    } else {
                        t.faint
                    },
                )),
        )
        .child(
            row()
                .key("activity-board-running")
                .w_full()
                .px(10.0)
                .py(7.0)
                .gap(10.0)
                .items_center()
                .radius(8.0)
                .fill(if running_board_open {
                    t.card_raised
                } else {
                    Color::TRANSPARENT
                })
                .hover_fill(t.card_raised)
                .cursor(Cursor::Pointer)
                .hit()
                .on_press(|st: &mut DesktopState| {
                    st.open_workspace_board(WorkspaceBoard::Running);
                })
                .child(el().w(18.0).center().child(icons::svg(
                    &icons::PULSE,
                    15.0,
                    if running_board_open { t.brand } else { t.muted },
                )))
                .child(
                    col()
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .gap(1.5)
                        .child(
                            text("Running Board")
                                .font(TextStyle::new(12.5, 540.0).lh(16.0))
                                .color(if running_board_open { t.brand } else { t.text })
                                .truncate(),
                        )
                        .child(
                            text(format!(
                                "{} active runs & scheduled jobs",
                                buckets.working.len()
                            ))
                            .font(TextStyle::new(11.0, 420.0).lh(14.5))
                            .color(t.muted)
                            .truncate(),
                        ),
                )
                .child(icons::svg(
                    &icons::ARROW_UP_RIGHT,
                    13.0,
                    if running_board_open { t.brand } else { t.faint },
                )),
        );

    let mut body_inner = col().w_full().px(8.0).py(8.0).gap(4.0);

    if buckets.needs_you.is_empty() && buckets.working.is_empty() {
        body_inner = body_inner.child(render_empty_list(
            "All quiet — no approvals or active runs",
            t,
            k,
        ));
    } else {
        if !buckets.needs_you.is_empty() {
            body_inner = body_inner.child(render_section_header(
                "act-needs".to_string(),
                "Needs attention",
                buckets.needs_you.len(),
                t.warn,
                Some(t.warn),
                t,
                k,
            ));
            for sess in buckets.needs_you {
                body_inner = body_inner.child(render_session_row_with_family(
                    s,
                    sess,
                    &family,
                    &by_id,
                    ref_now_ms,
                    "act-needs",
                    true,
                    false,
                    false,
                    false,
                    t,
                    k,
                ));
            }
        }
        if !buckets.working.is_empty() {
            body_inner = body_inner.child(render_section_header(
                "act-working".to_string(),
                "In progress",
                buckets.working.len(),
                t.brand,
                Some(t.brand),
                t,
                k,
            ));
            for sess in buckets.working {
                body_inner = body_inner.child(render_session_row_with_family(
                    s,
                    sess,
                    &family,
                    &by_id,
                    ref_now_ms,
                    "act-working",
                    false,
                    false,
                    false,
                    false,
                    t,
                    k,
                ));
            }
        }
    }

    let body = col()
        .key("sidebar-activity-scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(body_inner)
        .scroll_bar(k);

    col()
        .key("sidebar-activity-page")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(header)
        .child(stats_row)
        .child(board_rows)
        .child(el().w_full().h(1.0).fill(t.hair))
        .child(body)
}

