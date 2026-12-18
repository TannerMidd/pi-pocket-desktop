use std::collections::HashMap;

use pp_protocol::types::{ConversationId, SessionListItem};
use pp_state::family::{FamilyIndex, relative_age};
use pp_state::{AppAction, Need, Priority, Slot, folder_color_hex};
use rune::{Color, Cursor, El, Mods, TextStyle, col, el, row, text};
use rune_kit::Kit;

use crate::app_state::{DesktopState, Overlay, WorkspaceBoard};
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketTokens, color_u32};
use crate::ui::icons;
use crate::worker::BackendCommand;

use super::{add_tag_to_filter, toggle_multi_select};

#[derive(Clone, Copy, PartialEq, Eq)]
enum RowStatus {
    Approval,
    Failed,
    Working,
    Ready,
    Quiet,
}

fn classify_row_status(sess: &SessionListItem, priority: &Priority<'_>) -> RowStatus {
    match priority.need_of(sess) {
        Some(Need::Ask) => RowStatus::Approval,
        Some(Need::Failed | Need::Agents) => RowStatus::Failed,
        None => match priority.slot_of(sess) {
            Slot::Needs => RowStatus::Approval,
            Slot::Working => RowStatus::Working,
            Slot::Ready => RowStatus::Ready,
            Slot::Quiet => RowStatus::Quiet,
        },
    }
}

fn render_status_mark(status: RowStatus, folder_color: Color, t: &PocketTokens) -> El {
    match status {
        RowStatus::Approval => el()
            .size(16.0, 16.0)
            .radius(t.r_pill)
            .fill(t.warn_soft)
            .border(1.0, t.warn.alpha(0.65))
            .center()
            .child(icons::svg(&icons::ALERT, 11.5, t.warn)),
        RowStatus::Failed => el()
            .size(16.0, 16.0)
            .radius(t.r_pill)
            .fill(t.err_soft)
            .border(1.0, t.err.alpha(0.65))
            .center()
            .child(icons::svg(&icons::CLOSE, 9.5, t.err)),
        RowStatus::Working => el()
            .size(16.0, 16.0)
            .radius(t.r_pill)
            .fill(t.brand_soft)
            .center()
            .child(el().size(7.0, 7.0).radius(t.r_pill).fill(t.brand)),
        RowStatus::Ready => el()
            .size(16.0, 16.0)
            .center()
            .child(el().size(7.5, 7.5).radius(t.r_pill).fill(folder_color)),
        RowStatus::Quiet => el().size(16.0, 16.0).center().child(
            el().size(7.5, 7.5)
                .radius(t.r_pill)
                .fill(Color::TRANSPARENT)
                .border(1.5, folder_color.alpha(0.70)),
        ),
    }
}

fn folder_and_branch(sess: &SessionListItem) -> (String, Option<&str>) {
    let folder = sess.folder_basename();
    if folder.is_empty() {
        return (format!("#{}", sess.id), None);
    }
    let branch = sess
        .worktree
        .as_ref()
        .map(|wt| wt.branch.as_str())
        .filter(|b| !b.is_empty());
    (folder.to_string(), branch)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_session_row_with_family(
    s: &DesktopState,
    sess: &SessionListItem,
    family: &FamilyIndex,
    by_id: &HashMap<ConversationId, &SessionListItem>,
    ref_now_ms: u64,
    section_tag: &str,
    needs_wash: bool,
    show_unarchive: bool,
    allow_inline_expand: bool,
    is_child_row: bool,
    t: &PocketTokens,
    k: &Kit,
) -> El {
    let priority = Priority::new(&s.app);
    render_session_row_with_priority(
        s,
        sess,
        &priority,
        family,
        by_id,
        ref_now_ms,
        section_tag,
        needs_wash,
        show_unarchive,
        allow_inline_expand,
        is_child_row,
        t,
        k,
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_session_row_with_priority(
    s: &DesktopState,
    sess: &SessionListItem,
    priority: &Priority<'_>,
    family: &FamilyIndex,
    by_id: &HashMap<ConversationId, &SessionListItem>,
    ref_now_ms: u64,
    section_tag: &str,
    needs_wash: bool,
    show_unarchive: bool,
    allow_inline_expand: bool,
    is_child_row: bool,
    t: &PocketTokens,
    k: &Kit,
) -> El {
    let row_el = render_session_row(
        s,
        sess,
        priority,
        family,
        ref_now_ms,
        section_tag,
        needs_wash,
        show_unarchive,
        is_child_row,
        t,
        k,
    );

    if !allow_inline_expand {
        return row_el;
    }

    let sess_id = sess.id;
    let is_expanded = s.app.expanded_families.contains(&sess_id);
    if !is_expanded {
        return row_el;
    }

    let direct_children: Vec<&SessionListItem> = family
        .children_of(sess_id)
        .iter()
        .filter_map(|cid| by_id.get(cid).copied())
        .filter(|child| !child.is_archived())
        .collect();

    if direct_children.is_empty() {
        return row_el;
    }

    let total_linked = family.active_kids(sess_id).max(direct_children.len());
    const MAX_INLINE_KIDS: usize = 10;
    let shown_kids = direct_children.len().min(MAX_INLINE_KIDS);

    let mut wrapper = col()
        .key(format!("sess-fam-wrap-{section_tag}-{sess_id}"))
        .w_full()
        .gap(2.0)
        .child(row_el);

    let mut kids_col = col()
        .key(format!("sess-fam-kids-{section_tag}-{sess_id}"))
        .grow(1.0)
        .min_w(0.0)
        .pl(10.0)
        .gap(2.0)
        .border_sides([0.0, 0.0, 0.0, 1.5], t.hair_strong);

    for child in direct_children.iter().take(shown_kids) {
        kids_col = kids_col.child(render_session_row(
            s,
            child,
            priority,
            family,
            ref_now_ms,
            &format!("{section_tag}-kid-{sess_id}"),
            false,
            false,
            true,
            t,
            k,
        ));
    }

    let footer_label = format!("All {total_linked} linked");
    kids_col = kids_col.child(
        row()
            .key(format!("sess-fam-all-{section_tag}-{sess_id}"))
            .w_full()
            .px(8.0)
            .py(5.0)
            .gap(5.0)
            .items_center()
            .radius(t.r_row)
            .hover_fill(t.card)
            .cursor(Cursor::Pointer)
            .hit()
            .on_press(move |st: &mut DesktopState| {
                st.open_workspace_board(WorkspaceBoard::Family {
                    root_id: sess_id,
                    filter: String::new(),
                    page: 0,
                });
            })
            .child(text(footer_label).font(k.ty.small_medium).color(t.link))
            .child(icons::svg(&icons::ARROW_RIGHT, 11.5, t.link)),
    );

    wrapper = wrapper.child(row().w_full().pl(14.0).child(kids_col));
    wrapper
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_session_row(
    s: &DesktopState,
    sess: &SessionListItem,
    priority: &Priority<'_>,
    family: &FamilyIndex,
    ref_now_ms: u64,
    section_tag: &str,
    needs_wash: bool,
    show_unarchive: bool,
    is_child_row: bool,
    t: &PocketTokens,
    k: &Kit,
) -> El {
    let sess_id = sess.id;
    let is_active = s.app.active_session == Some(sess_id);
    let is_pinned = s.app.pinned_sessions.contains(&sess_id);
    let is_multi_mode = !s.app.multi_selected.is_empty();
    let is_selected = s.app.multi_selected.contains(&sess_id);
    let folder_color = color_u32(folder_color_hex(&sess.cwd));

    let is_unread = priority.unread(sess);
    let has_new_chat = priority.chat_unread(sess);

    let status = classify_row_status(sess, priority);
    let active_kids = family.active_kids(sess_id);
    let direct_kids = family.children_of(sess_id).len();
    let linked_count = active_kids.max(direct_kids);
    let fam_att = family.family_attention(sess_id);
    let is_expanded = s.app.expanded_families.contains(&sess_id);

    let (base_fill, hover_fill, border_col) = if is_selected {
        (t.brand_soft, t.brand.alpha(0.20), t.brand.alpha(0.45))
    } else if is_active {
        (t.card_raised, t.card_raised, t.hair_strong)
    } else if needs_wash && status == RowStatus::Failed {
        (t.err_soft, t.card_raised, t.err.alpha(0.35))
    } else if needs_wash && status == RowStatus::Approval {
        (t.warn_soft, t.card_raised, t.warn.alpha(0.38))
    } else {
        (Color::TRANSPARENT, t.card, Color::TRANSPARENT)
    };

    // Title row
    let mut title_row = row()
        .w_full()
        .gap(5.0)
        .items_center()
        .child(
            text(sess.display_title())
                .font(if is_active || is_unread || status == RowStatus::Approval {
                    k.ty.ui_medium
                } else {
                    k.ty.ui
                })
                .color(if is_active { t.text } else { t.body })
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .truncate(),
        );

    if is_pinned {
        title_row = title_row.child(
            icons::svg(&icons::STAR, 11.0, t.warn)
                .key(format!("sess-pin-{section_tag}-{sess_id}")),
        );
    }

    if is_unread && !is_active {
        title_row = title_row.child(
            el().key(format!("sess-unread-dot-{section_tag}-{sess_id}"))
                .size(6.0, 6.0)
                .radius(t.r_pill)
                .fill(t.brand),
        );
    }

    // Subtitle row: folder basename (+ optional worktree branch); tags live on their own wrapped row
    let (folder_sub, worktree_branch) = folder_and_branch(sess);
    let tags = s
        .app
        .session_tags
        .get(&sess_id)
        .map(Vec::as_slice)
        .unwrap_or(&[]);

    let mut sub_row = row().w_full().gap(5.0).items_center().child(
        text(folder_sub)
            .font(k.ty.small)
            .color(t.muted)
            .truncate()
            .fluid(),
    );

    if let Some(branch) = worktree_branch {
        sub_row = sub_row
            .child(
                icons::svg(&icons::BRANCH, 10.5, t.faint)
                    .key(format!("sess-branch-ico-{section_tag}-{sess_id}")),
            )
            .child(
                text(branch)
                    .key(format!("sess-branch-{section_tag}-{sess_id}"))
                    .font(k.ty.small)
                    .color(t.faint)
                    .truncate()
                    .w(0.0)
                    .grow(1.0)
                    .fluid(),
            );
    }

    if has_new_chat {
        sub_row = sub_row.child(
            el().key(format!("sess-new-chat-{section_tag}-{sess_id}"))
                .px(5.0)
                .py(0.5)
                .radius(t.r_pill)
                .fill(t.brand_soft)
                .border(1.0, t.brand.alpha(0.42))
                .help("New chat messages")
                .child(
                    text("New chat")
                        .font(TextStyle::new(9.5, 580.0).lh(12.0))
                        .color(t.brand),
                ),
        );
    }

    let tags_row = if tags.is_empty() {
        None
    } else {
        let tag_indent =
            23.0 + if is_active { 9.5 } else { 0.0 } + if is_multi_mode { 22.0 } else { 0.0 };
        let mut chip_row = row()
            .key(format!("sess-tags-{section_tag}-{sess_id}"))
            .w_full()
            .pl(tag_indent)
            .gap(4.0)
            .flex_wrap()
            .items_center();

        for (t_idx, tag) in tags.iter().take(3).enumerate() {
            let tag_clone = tag.clone();
            let active_tag = s
                .app
                .tag_filter
                .iter()
                .any(|f| f.eq_ignore_ascii_case(tag));
            chip_row = chip_row.child(
                el().key(format!("sess-tag-{section_tag}-{sess_id}-{t_idx}"))
                    .max_w(140.0)
                    .fluid()
                    .px(5.0)
                    .py(0.5)
                    .radius(t.r_pill)
                    .fill(if active_tag { t.brand_soft } else { t.well })
                    .border(
                        1.0,
                        if active_tag {
                            t.brand.alpha(0.45)
                        } else {
                            t.hair
                        },
                    )
                    .hover_fill(t.card_raised)
                    .cursor(Cursor::Pointer)
                    .hit()
                    .role("button")
                    .label(tag)
                    .help("Click to filter by tag")
                    .on_press(move |st: &mut DesktopState| {
                        add_tag_to_filter(st, &tag_clone);
                    })
                    .child(
                        text(tag)
                            .font(TextStyle::new(9.5, 520.0).lh(12.0))
                            .color(if active_tag { t.brand } else { t.faint })
                            .truncate()
                            .fluid(),
                    ),
            );
        }

        Some(chip_row)
    };

    let mut text_col = col()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(1.5)
        .child(title_row)
        .child(sub_row);

    if let Some(step) = &sess.step
        && !step.text.trim().is_empty()
        && status == RowStatus::Working
    {
        text_col = text_col.child(
            text(&step.text)
                .key(format!("sess-step-{section_tag}-{sess_id}"))
                .font(TextStyle::new(10.5, 440.0).mono().lh(13.0))
                .color(t.faint)
                .truncate()
                .shrink()
                .min_w(0.0),
        );
    }

    // Right cluster: linked-session family pill + relative age + hover ⋯ (or Unarchive)
    let mut right_cluster = row().gap(4.0).items_center();

    if linked_count > 0 && !is_child_row {
        let chevron_icon = if is_expanded {
            &icons::CHEVRON_DOWN
        } else {
            &icons::CHEVRON_RIGHT
        };
        let pill_fg = if is_expanded { t.text } else { t.muted };
        let has_att = fam_att.waiting > 0 || fam_att.failed > 0;
        let att_color = if fam_att.failed > 0 { t.err } else { t.warn };

        let mut fam_pill = row()
            .key(format!("sess-fam-pill-{section_tag}-{sess_id}"))
            .px(5.5)
            .py(2.0)
            .gap(3.0)
            .items_center()
            .radius(t.r_pill)
            .fill(if is_expanded {
                t.card_raised
            } else {
                Color::TRANSPARENT
            })
            .border(
                1.0,
                if is_expanded {
                    t.hair_strong
                } else {
                    Color::TRANSPARENT
                },
            )
            .hover_fill(t.card_raised)
            .cursor(Cursor::Pointer)
            .hit()
            .help("Toggle linked sessions (Shift+Click for Family Board)")
            .on_press(move |st: &mut DesktopState| {
                if !st.app.expanded_families.remove(&sess_id) {
                    st.app.expanded_families.insert(sess_id);
                }
                st.app.sessions_rev = st.app.sessions_rev.wrapping_add(1);
            })
            .on_press_with(Mods::SHIFT, move |st: &mut DesktopState| {
                st.open_workspace_board(WorkspaceBoard::Family {
                    root_id: sess_id,
                    filter: String::new(),
                    page: 0,
                });
            })
            .on_press_with(Mods::ALT, move |st: &mut DesktopState| {
                st.open_workspace_board(WorkspaceBoard::Family {
                    root_id: sess_id,
                    filter: String::new(),
                    page: 0,
                });
            });

        if has_att {
            fam_pill = fam_pill.child(
                el().key(format!("sess-fam-att-{section_tag}-{sess_id}"))
                    .size(5.5, 5.5)
                    .radius(t.r_pill)
                    .fill(att_color),
            );
        }

        fam_pill = fam_pill
            .child(icons::svg(&icons::FORK, 10.5, pill_fg))
            .child(
                text(linked_count.to_string())
                    .font(TextStyle::new(10.5, 520.0).mono().lh(13.0))
                    .color(pill_fg),
            )
            .child(icons::svg(chevron_icon, 10.5, pill_fg));

        right_cluster = right_cluster.child(fam_pill);
    }

    if sess.updated_at > 0 && ref_now_ms > 0 {
        let age = relative_age(sess.updated_at, ref_now_ms);
        right_cluster = right_cluster.child(
            text(age)
                .key(format!("sess-age-{section_tag}-{sess_id}"))
                .font(TextStyle::new(10.5, 450.0).mono().lh(13.0))
                .color(t.faint),
        );
    }

    if show_unarchive {
        right_cluster = right_cluster.child(
            el().key(format!("sess-unarchive-{section_tag}-{sess_id}"))
                .px(7.0)
                .py(2.5)
                .radius(t.r_row)
                .fill(t.card)
                .border(1.0, t.hair)
                .hover_fill(t.card_raised)
                .cursor(Cursor::Pointer)
                .hit()
                .help("Restore session from archive")
                .on_press(move |st: &mut DesktopState| {
                    st.dispatch(AppAction::UpdateSession {
                        id: sess_id,
                        title: None,
                        archived: Some(false),
                    });
                })
                .child(text("Unarchive").font(k.ty.small_medium).color(t.text)),
        );
    } else {
        right_cluster = right_cluster.child(
            el().key(format!("sess-more-{section_tag}-{sess_id}"))
                .size(20.0, 20.0)
                .center()
                .radius(t.r_row)
                .hover_fill(t.card_raised)
                .cursor(Cursor::Pointer)
                .hit()
                .help("Session actions")
                .group_opacity(0.0, 1.0)
                .on_press(move |st: &mut DesktopState| {
                    st.open_overlay(Overlay::SessionActions {
                        session_id: sess_id,
                    });
                })
                .child(icons::svg(&icons::MORE, 13.0, t.muted)),
        );
    }

    // Main clickable session row header
    let mut main_row = row()
        .key(format!("sess-main-{section_tag}-{sess_id}"))
        .w_full()
        .gap(7.0)
        .items_center()
        .cursor(Cursor::Pointer)
        .on_press(move |st: &mut DesktopState| {
            st.select_session(sess_id);
        })
        .on_press_with(Mods::CMD, move |st: &mut DesktopState| {
            toggle_multi_select(st, sess_id);
        })
        .on_secondary_press(move |st: &mut DesktopState, _pt, _tx| {
            st.open_overlay(Overlay::SessionActions {
                session_id: sess_id,
            });
        });

    if is_multi_mode {
        main_row = main_row.child(
            el().key(format!("sess-chk-{section_tag}-{sess_id}"))
                .size(15.0, 15.0)
                .center()
                .radius(4.0)
                .fill(if is_selected { t.brand_fill } else { t.well })
                .border(1.0, if is_selected { t.brand_fill } else { t.hair_strong })
                .cursor(Cursor::Pointer)
                .hit()
                .on_press(move |st: &mut DesktopState| {
                    toggle_multi_select(st, sess_id);
                })
                .child(if is_selected {
                    icons::svg(&icons::CHECK, 10.0, t.brand_fill_ink)
                } else {
                    el()
                }),
        );
    }

    if is_active {
        main_row = main_row.child(
            el().key(format!("sess-active-bar-{section_tag}-{sess_id}"))
                .w(2.5)
                .h(22.0)
                .radius(t.r_pill)
                .fill(t.brand),
        );
    }

    main_row = main_row
        .child(render_status_mark(status, folder_color, t))
        .child(text_col)
        .child(right_cluster);

    let mut card = col()
        .key(format!("sess-row-{section_tag}-{sess_id}"))
        .w_full()
        .px(8.0)
        .py(6.5)
        .gap(5.0)
        .radius(8.0)
        .fill(base_fill)
        .border(1.0, border_col)
        .hover_fill(hover_fill)
        .hover_group()
        .child(main_row);

    if let Some(tags_row) = tags_row {
        card = card.child(tags_row);
    }

    // Inline approval prompt + Allow / Deny actions directly in sidebar
    if let Some(approval) = &sess.approval {
        let approval_id_allow = approval.id.clone();
        let approval_id_deny = approval.id.clone();

        let summary = if !approval.subject.trim().is_empty() {
            format!("{} · {}", approval.tool, approval.subject)
        } else if !approval.reason.trim().is_empty() {
            format!("{} · {}", approval.tool, approval.reason)
        } else {
            format!("Approval required: {}", approval.tool)
        };

        let allow_btn = el()
            .key(format!("sess-allow-{section_tag}-{sess_id}-{}", approval.id))
            .grow(1.0)
            .h(24.0)
            .center()
            .radius(t.r_row)
            .fill(t.ok_soft)
            .border(1.0, t.ok.alpha(0.45))
            .hover_fill(t.ok.alpha(0.24))
            .cursor(Cursor::Pointer)
            .hit()
            .on_press(move |st: &mut DesktopState| {
                st.dispatch(AppAction::RespondApproval {
                    approval_id: approval_id_allow.clone(),
                    allow: true,
                });
            })
            .child(text("Allow").font(k.ty.small_medium).color(t.ok));

        let deny_btn = el()
            .key(format!("sess-deny-{section_tag}-{sess_id}-{}", approval.id))
            .grow(1.0)
            .h(24.0)
            .center()
            .radius(t.r_row)
            .fill(t.err_soft)
            .border(1.0, t.err.alpha(0.45))
            .hover_fill(t.err.alpha(0.24))
            .cursor(Cursor::Pointer)
            .hit()
            .on_press(move |st: &mut DesktopState| {
                st.dispatch(AppAction::RespondApproval {
                    approval_id: approval_id_deny.clone(),
                    allow: false,
                });
            })
            .child(text("Deny").font(k.ty.small_medium).color(t.err));

        let approval_box = col()
            .key(format!("sess-approval-{section_tag}-{sess_id}-{}", approval.id))
            .w_full()
            .px(8.0)
            .py(6.0)
            .gap(6.0)
            .radius(t.r_row)
            .fill(t.panel.alpha(0.75))
            .border(1.0, t.warn.alpha(0.32))
            .child(
                text(summary)
                    .font(TextStyle::new(11.0, 500.0).mono().lh(14.0))
                    .color(t.warn)
                    .truncate()
                    .shrink()
                    .min_w(0.0),
            )
            .child(row().w_full().gap(6.0).child(allow_btn).child(deny_btn));

        card = card.child(approval_box);
    } else if needs_wash && (sess.is_failed() || sess.has_failed_agents()) {
        let failure_msg = sess
            .failure
            .as_deref()
            .filter(|f| !f.trim().is_empty())
            .unwrap_or("Run failed");

        let dismiss_btn = el()
            .key(format!("sess-dismiss-{section_tag}-{sess_id}"))
            .px(6.0)
            .py(2.0)
            .radius(t.r_row)
            .fill(t.card)
            .border(1.0, t.err.alpha(0.35))
            .hover_fill(t.err_soft)
            .cursor(Cursor::Pointer)
            .hit()
            .help("Dismiss failed status")
            .on_press(move |st: &mut DesktopState| {
                st.send_command(BackendCommand::DismissSubagent {
                    conv_id: sess_id,
                    at: 0,
                });
            })
            .child(text("Dismiss").font(k.ty.small_medium).color(t.err));

        card = card.child(
            row()
                .key(format!("sess-failed-{section_tag}-{sess_id}"))
                .w_full()
                .gap(6.0)
                .items_center()
                .child(
                    text(failure_msg)
                        .font(k.ty.small)
                        .color(t.err)
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .truncate(),
                )
                .child(dismiss_btn),
        );
    }

    card
}

