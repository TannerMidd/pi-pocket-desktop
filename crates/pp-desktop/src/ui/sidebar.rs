use std::collections::HashMap;

use pp_protocol::types::{ConversationId, SessionListItem};
use pp_state::family::{DateBucket, FamilyIndex, at_work, date_bucket, relative_age};
use pp_state::{
    AppAction, ConnectionStatus, InspectorTab, RailDestination, SidebarTab, filter_sessions,
    folder_color_hex, group_sessions_priority,
};
use rune::{Color, Cursor, El, Icon, Mods, ScrollSpec, TextStyle, Tx, col, el, row, text};
use rune_kit::{Kit, ScrollBar, TextInput};

use crate::app_state::{DesktopState, Overlay, WorkspaceBoard};
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketTokens, color_u32};
use crate::ui::icons;
use crate::worker::BackendCommand;

#[derive(Clone, Copy, PartialEq, Eq)]
enum RowStatus {
    Approval,
    Failed,
    Working,
    Ready,
    Quiet,
}

fn classify_row_status(sess: &SessionListItem, is_unread: bool) -> RowStatus {
    if sess.approval.is_some() {
        RowStatus::Approval
    } else if sess.is_failed() || sess.has_failed_agents() || sess.limited.is_some() {
        RowStatus::Failed
    } else if sess.busy || sess.waiting || sess.background.unwrap_or(0) > 0 {
        RowStatus::Working
    } else if is_unread {
        RowStatus::Ready
    } else {
        RowStatus::Quiet
    }
}

fn matches_tag_filter(s: &DesktopState, sess: &SessionListItem) -> bool {
    if s.app.tag_filter.is_empty() {
        return true;
    }
    let Some(tags) = s.app.session_tags.get(&sess.id) else {
        return false;
    };
    s.app
        .tag_filter
        .iter()
        .all(|req| tags.iter().any(|t| t.eq_ignore_ascii_case(req)))
}

fn toggle_multi_select(s: &mut DesktopState, id: ConversationId) {
    if !s.app.multi_selected.remove(&id) {
        s.app.multi_selected.insert(id);
    }
    s.app.sessions_rev = s.app.sessions_rev.wrapping_add(1);
}

fn add_tag_to_filter(s: &mut DesktopState, tag: &str) {
    if let Some(pos) = s
        .app
        .tag_filter
        .iter()
        .position(|existing| existing.eq_ignore_ascii_case(tag))
    {
        s.app.tag_filter.remove(pos);
    } else {
        s.app.tag_filter.push(tag.to_string());
    }
    s.app.sessions_rev = s.app.sessions_rev.wrapping_add(1);
    s.save_prefs();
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

fn render_section_header(
    key: String,
    title: &str,
    count: usize,
    accent: Color,
    dot_color: Option<Color>,
    t: &PocketTokens,
    k: &Kit,
) -> El {
    let mut hdr = row()
        .key(key)
        .w_full()
        .px(6.0)
        .pt(6.0)
        .pb(2.0)
        .gap(6.0)
        .items_center();

    if let Some(dot) = dot_color {
        hdr = hdr.child(el().size(7.0, 7.0).radius(t.r_pill).fill(dot));
    }

    hdr.child(
        text(title)
            .font(k.ty.small_medium)
            .color(accent)
            .truncate()
            .shrink()
            .min_w(0.0),
    )
    .child(
        el().px(5.0)
            .py(1.0)
            .radius(t.r_pill)
            .fill(t.well)
            .child(
                text(count.to_string())
                    .font(TextStyle::new(10.0, 520.0).mono().lh(12.0))
                    .color(t.muted),
            ),
    )
}

fn render_date_bucket_header(
    bucket: DateBucket,
    count: usize,
    is_open: bool,
    t: &PocketTokens,
) -> El {
    let (id, label) = match bucket {
        DateBucket::Today => ("today", "TODAY"),
        DateBucket::Yesterday => ("yesterday", "YESTERDAY"),
        DateBucket::ThisWeek => ("this-week", "THIS WEEK"),
        DateBucket::Older => ("older", "OLDER"),
    };
    let collapse_key = format!("sb-bucket:{id}");
    let chevron_icon = if is_open {
        &icons::CHEVRON_DOWN
    } else {
        &icons::CHEVRON_RIGHT
    };

    row()
        .key(format!("sec-date-{id}"))
        .w_full()
        .px(6.0)
        .pt(8.0)
        .pb(3.0)
        .gap(5.0)
        .items_center()
        .radius(t.r_row)
        .hover_fill(t.card)
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(move |s: &mut DesktopState| {
            if !s.app.expanded_groups.remove(&collapse_key) {
                s.app.expanded_groups.insert(collapse_key.clone());
            }
            s.app.sessions_rev = s.app.sessions_rev.wrapping_add(1);
        })
        .child(icons::svg(chevron_icon, 12.0, t.faint))
        .child(
            text(label)
                .font(TextStyle::new(10.5, 620.0).lh(13.0).tracking(0.55))
                .color(t.muted),
        )
        .child(
            text(count.to_string())
                .font(TextStyle::new(10.5, 500.0).mono().lh(13.0))
                .color(t.faint),
        )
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
fn render_session_row_with_family(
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
    let row_el = render_session_row(
        s,
        sess,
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
fn render_session_row(
    s: &DesktopState,
    sess: &SessionListItem,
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

    let seen = s.app.seen_at.get(&sess_id).copied().unwrap_or(0);
    let is_unread = sess
        .ended_at
        .is_some_and(|e| e.max(sess.updated_at) > seen)
        || sess.chat_at.is_some_and(|c| c > seen);

    let status = classify_row_status(sess, is_unread);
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
        title_row = title_row.child(icons::svg(&icons::STAR, 11.0, t.warn));
    }

    if is_unread && !is_active {
        title_row = title_row.child(el().size(6.0, 6.0).radius(t.r_pill).fill(t.brand));
    }

    // Subtitle row: folder basename (+ worktree branch) and session tag chips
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
            .shrink()
            .min_w(0.0),
    );

    if let Some(branch) = worktree_branch {
        sub_row = sub_row
            .child(icons::svg(&icons::BRANCH, 10.5, t.faint))
            .child(
                text(branch)
                    .font(k.ty.small)
                    .color(t.faint)
                    .truncate()
                    .shrink()
                    .min_w(0.0),
            );
    }

    for (t_idx, tag) in tags.iter().take(3).enumerate() {
        let tag_clone = tag.clone();
        let active_tag = s
            .app
            .tag_filter
            .iter()
            .any(|f| f.eq_ignore_ascii_case(tag));
        sub_row = sub_row.child(
            el().key(format!("sess-tag-{section_tag}-{sess_id}-{t_idx}"))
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
                .help("Click to filter by tag")
                .on_press(move |st: &mut DesktopState| {
                    add_tag_to_filter(st, &tag_clone);
                })
                .child(
                    text(tag)
                        .font(TextStyle::new(9.5, 520.0).lh(12.0))
                        .color(if active_tag { t.brand } else { t.faint })
                        .truncate(),
                ),
        );
    }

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
            fam_pill = fam_pill.child(el().size(5.5, 5.5).radius(t.r_pill).fill(att_color));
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
                .fill(if is_selected { t.brand } else { t.well })
                .border(1.0, if is_selected { t.brand } else { t.hair_strong })
                .cursor(Cursor::Pointer)
                .hit()
                .on_press(move |st: &mut DesktopState| {
                    toggle_multi_select(st, sess_id);
                })
                .child(if is_selected {
                    icons::svg(&icons::CHECK, 10.0, t.brand_ink)
                } else {
                    el()
                }),
        );
    }

    if is_active {
        main_row = main_row.child(el().w(2.5).h(22.0).radius(t.r_pill).fill(t.brand));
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

fn render_show_more_btn(key: &'static str, remaining: usize, t: &PocketTokens, k: &Kit) -> El {
    row()
        .key(key)
        .w_full()
        .h(28.0)
        .px(10.0)
        .center()
        .radius(t.r_row)
        .fill(t.card)
        .border(1.0, t.hair)
        .hover_fill(t.card_raised)
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(|s: &mut DesktopState| {
            s.sidebar_limit = s.sidebar_limit.saturating_add(40);
        })
        .child(
            text(format!("Show more ({remaining} remaining)"))
                .font(k.ty.small_medium)
                .color(t.muted),
        )
}

fn render_empty_list(message: &str, t: &PocketTokens, k: &Kit) -> El {
    col()
        .key("sidebar-empty-state")
        .w_full()
        .padding(16.0)
        .gap(6.0)
        .items_center()
        .radius(t.r_card)
        .fill(t.card)
        .border(1.0, t.hair)
        .child(text(message).font(k.ty.ui).color(t.muted))
}

fn render_bulk_select_bar(s: &DesktopState, t: &PocketTokens, k: &Kit) -> El {
    let selected_ids: Vec<ConversationId> = {
        let mut ids: Vec<ConversationId> = s.app.multi_selected.iter().copied().collect();
        ids.sort_unstable();
        ids
    };
    let count = selected_ids.len();
    let in_archived = s.app.sidebar_tab == SidebarTab::Archived;
    let all_pinned = !selected_ids.is_empty()
        && selected_ids
            .iter()
            .all(|id| s.app.pinned_sessions.contains(id));

    let ids_archive = selected_ids.clone();
    let ids_pin = selected_ids.clone();
    let ids_tags = selected_ids.clone();
    let ids_cleanup = selected_ids;

    let action_btn = |key: &'static str,
                      label: &'static str,
                      danger: bool,
                      on_click: Box<dyn Fn(&mut DesktopState)>|
     -> El {
        el().key(key)
            .px(7.0)
            .py(4.0)
            .radius(t.r_row)
            .fill(if danger { t.err_soft } else { t.card_raised })
            .border(
                1.0,
                if danger {
                    t.err.alpha(0.4)
                } else {
                    t.hair_strong
                },
            )
            .hover_fill(if danger {
                t.err.alpha(0.24)
            } else {
                k.c.hover
            })
            .cursor(Cursor::Pointer)
            .hit()
            .on_press(move |st: &mut DesktopState| on_click(st))
            .child(
                text(label)
                    .font(k.ty.small_medium)
                    .color(if danger { t.err } else { t.text }),
            )
    };

    col()
        .key("sidebar-select-bar")
        .w_full()
        .px(10.0)
        .py(8.0)
        .gap(7.0)
        .fill(t.card)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.hair_strong)
        .child(
            row()
                .w_full()
                .items_center()
                .justify_between()
                .child(
                    row()
                        .gap(5.0)
                        .items_center()
                        .child(
                            text(count.to_string())
                                .font(k.ty.small_medium)
                                .color(t.brand),
                        )
                        .child(text("selected").font(k.ty.small).color(t.muted)),
                )
                .child(
                    el().key("select-bar-clear")
                        .size(20.0, 20.0)
                        .center()
                        .radius(t.r_row)
                        .hover_fill(t.card_raised)
                        .cursor(Cursor::Pointer)
                        .hit()
                        .help("Clear selection")
                        .on_press(|st: &mut DesktopState| {
                            st.app.multi_selected.clear();
                            st.app.sessions_rev = st.app.sessions_rev.wrapping_add(1);
                        })
                        .child(icons::svg(&icons::CLOSE, 12.0, t.muted)),
                ),
        )
        .child(
            row()
                .w_full()
                .gap(5.0)
                .flex_wrap()
                .items_center()
                .child(action_btn(
                    "select-bar-archive",
                    if in_archived { "Unarchive" } else { "Archive" },
                    false,
                    Box::new(move |st: &mut DesktopState| {
                        let target_archived = !in_archived;
                        if target_archived {
                            st.record_undo_archive(ids_archive.clone());
                        }
                        for &id in &ids_archive {
                            st.dispatch(AppAction::UpdateSession {
                                id,
                                title: None,
                                archived: Some(target_archived),
                            });
                        }
                        st.app.multi_selected.clear();
                        st.app.sessions_rev = st.app.sessions_rev.wrapping_add(1);
                    }),
                ))
                .child(action_btn(
                    "select-bar-pin",
                    if all_pinned { "Unpin" } else { "Pin" },
                    false,
                    Box::new(move |st: &mut DesktopState| {
                        if all_pinned {
                            for &id in &ids_pin {
                                st.app.pinned_sessions.remove(&id);
                            }
                        } else {
                            for &id in &ids_pin {
                                st.app.pinned_sessions.insert(id);
                            }
                        }
                        st.app.sessions_rev = st.app.sessions_rev.wrapping_add(1);
                        st.save_prefs();
                    }),
                ))
                .child(action_btn(
                    "select-bar-tags",
                    "Tags",
                    false,
                    Box::new(move |st: &mut DesktopState| {
                        st.tag_edit_ids = ids_tags.clone();
                        st.tag_edit_input.clear();
                        st.open_overlay(Overlay::EditTags);
                    }),
                ))
                .child(action_btn(
                    "select-bar-cleanup",
                    "Clean up",
                    true,
                    Box::new(move |st: &mut DesktopState| {
                        st.open_overlay(Overlay::SessionCleanup);
                        st.send_command(BackendCommand::CleanupPlan {
                            ids: Some(ids_cleanup.clone()),
                            older_than_days: None,
                        });
                        st.send_command(BackendCommand::CleanupJob);
                    }),
                )),
        )
}

fn render_sessions_page(s: &DesktopState, t: &PocketTokens, k: &Kit) -> El {
    let needs_you_count = s.app.needs_you_count();
    let total_visible = if s.app.sidebar_tab == SidebarTab::Archived {
        s.app.sessions.iter().filter(|x| x.is_archived()).count()
    } else {
        s.app.sessions.iter().filter(|x| !x.is_archived()).count()
    };

    let family = FamilyIndex::build(&s.app.sessions);
    let by_id: HashMap<ConversationId, &SessionListItem> =
        s.app.sessions.iter().map(|sess| (sess.id, sess)).collect();
    // Deterministic reference timestamp derived strictly from the newest session's updated_at
    let ref_now_ms = s
        .app
        .sessions
        .iter()
        .map(|x| x.updated_at)
        .max()
        .unwrap_or(0);

    // Header row: "Sessions" + count + coral "+ New" button
    let header = row()
        .key("sidebar-sessions-header")
        .w_full()
        .px(12.0)
        .pt(12.0)
        .pb(8.0)
        .gap(7.0)
        .items_center()
        .child(
            text("Sessions")
                .font(TextStyle::new(15.5, 650.0).lh(20.0).tracking(-0.15))
                .color(t.text),
        )
        .child(
            text(total_visible.to_string())
                .font(TextStyle::new(12.0, 500.0).mono().lh(16.0))
                .color(t.muted),
        )
        .child(el().grow(1.0))
        .child(
            row()
                .key("sidebar-new-session")
                .h(26.0)
                .px(10.0)
                .gap(4.0)
                .items_center()
                .radius(t.r_control)
                .fill(t.brand)
                .hover_fill(t.brand.alpha(0.88))
                .cursor(Cursor::Pointer)
                .hit()
                .help("Start a new session")
                .on_press(|st: &mut DesktopState| {
                    st.run_named_action("new-session");
                })
                .child(icons::svg(&icons::PLUS, 12.5, t.brand_ink))
                .child(text("New").font(k.ty.small_medium).color(t.brand_ink)),
        );

    // Search row: TextInput + Tag Filter icon button + platform Command Palette shortcut
    let mut search_input = TextInput::new(&s.sidebar_search_edit)
        .placeholder("Search titles or folders")
        .leading_icon(k.glyph.search)
        .width(None)
        .height(30.0)
        .on_edit(|st: &mut DesktopState| &mut st.sidebar_search_edit)
        .on_change(|st: &mut DesktopState, _tx: &mut Tx| {
            st.app.sidebar_search = st.sidebar_search_edit.text.clone();
        });

    if !s.sidebar_search_edit.text.is_empty() {
        search_input = search_input
            .clear_button()
            .on_action(|st: &mut DesktopState, _tx: &mut Tx| {
                st.sidebar_search_edit.clear();
                st.app.sidebar_search.clear();
            });
    }

    let tag_filter_count = s.app.tag_filter.len();
    let mut tag_filter_btn = row()
        .key("sidebar-tag-filter-btn")
        .h(30.0)
        .px(7.0)
        .gap(4.0)
        .center()
        .radius(t.r_control)
        .fill(if tag_filter_count > 0 {
            t.brand_soft
        } else {
            t.card
        })
        .border(
            1.0,
            if tag_filter_count > 0 {
                t.brand.alpha(0.45)
            } else {
                t.hair
            },
        )
        .hover_fill(if tag_filter_count > 0 {
            t.brand.alpha(0.22)
        } else {
            t.card_raised
        })
        .cursor(Cursor::Pointer)
        .hit()
        .help("Filter sessions by tags")
        .on_press(|st: &mut DesktopState| {
            if st.app.session_tags.is_empty() {
                st.send_command(BackendCommand::LoadSessionTags);
            }
            st.open_overlay(Overlay::FilterTags);
        })
        .child(icons::svg(
            &icons::TAG,
            13.5,
            if tag_filter_count > 0 {
                t.brand
            } else {
                t.muted
            },
        ));

    if tag_filter_count > 0 {
        tag_filter_btn = tag_filter_btn.child(
            el().px(4.0)
                .py(0.5)
                .radius(t.r_pill)
                .fill(t.brand)
                .child(
                    text(tag_filter_count.to_string())
                        .font(TextStyle::new(9.5, 650.0).mono().lh(11.0))
                        .color(t.brand_ink),
                ),
        );
    }

    let cmd_chord = icons::mod_chord("K");
    let search_row = row()
        .key("sidebar-search-row")
        .w_full()
        .px(12.0)
        .pb(if s.app.tag_filter.is_empty() { 8.0 } else { 5.0 })
        .gap(5.0)
        .items_center()
        .child(
            row()
                .key("sidebar-search-wrap")
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .child(search_input.build(k).key("sidebar-search-input")),
        )
        .child(tag_filter_btn)
        .child(
            el().key("sidebar-launcher-btn")
                .h(30.0)
                .px(7.0)
                .center()
                .radius(t.r_control)
                .fill(t.well)
                .border(1.0, t.hair)
                .hover_fill(t.card_raised)
                .cursor(Cursor::Pointer)
                .hit()
                .help(format!("Open Command Palette ({cmd_chord})"))
                .on_press(|st: &mut DesktopState| {
                    st.open_launcher("");
                })
                .child(
                    text(cmd_chord)
                        .font(TextStyle::new(10.5, 540.0).mono().lh(14.0))
                        .color(t.muted),
                ),
        );

    // Removable active tag filter pills (AND filter)
    let active_tag_pills = if !s.app.tag_filter.is_empty() {
        let mut pills = row()
            .key("sidebar-active-tag-filters")
            .w_full()
            .px(12.0)
            .pb(7.0)
            .gap(5.0)
            .flex_wrap()
            .items_center();

        for (idx, tag) in s.app.tag_filter.iter().enumerate() {
            let tag_rm = tag.clone();
            pills = pills.child(
                row()
                    .key(format!("sb-tag-flt-{idx}-{tag}"))
                    .px(7.0)
                    .py(2.0)
                    .gap(4.0)
                    .items_center()
                    .radius(t.r_pill)
                    .fill(t.brand_soft)
                    .border(1.0, t.brand.alpha(0.45))
                    .hover_fill(t.brand.alpha(0.22))
                    .fluid()
                    .cursor(Cursor::Pointer)
                    .hit()
                    .on_press(move |st: &mut DesktopState| {
                        st.app
                            .tag_filter
                            .retain(|x| !x.eq_ignore_ascii_case(&tag_rm));
                        st.app.sessions_rev = st.app.sessions_rev.wrapping_add(1);
                        st.save_prefs();
                    })
                    .child(text(format!("#{tag}")).font(k.ty.small_medium).color(t.brand).truncate())
                    .child(icons::svg(&icons::CLOSE, 10.0, t.brand)),
            );
        }

        if s.app.tag_filter.len() > 1 {
            pills = pills.child(
                el().key("sb-tag-flt-clear")
                    .px(5.0)
                    .py(2.0)
                    .radius(t.r_row)
                    .hover_fill(t.card)
                    .cursor(Cursor::Pointer)
                    .hit()
                    .on_press(|st: &mut DesktopState| {
                        st.app.tag_filter.clear();
                        st.app.sessions_rev = st.app.sessions_rev.wrapping_add(1);
                        st.save_prefs();
                    })
                    .child(text("Clear").font(k.ty.small).color(t.muted)),
            );
        }
        Some(pills)
    } else {
        None
    };

    // 4 grouping tabs in a sleek segmented control
    let mut tabs_bar = row()
        .key("sidebar-tabs-segmented")
        .w_full()
        .padding(2.5)
        .gap(2.0)
        .radius(t.r_control)
        .fill(t.well)
        .border(1.0, t.hair);

    for &tab in SidebarTab::ALL {
        let active = s.app.sidebar_tab == tab;
        let mut btn = row()
            .key(format!("sidebar-tab-{}", tab.label()))
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .h(25.0)
            .px(4.0)
            .gap(4.0)
            .center()
            .radius(t.r_row)
            .fill(if active {
                t.card_raised
            } else {
                Color::TRANSPARENT
            })
            .border(
                1.0,
                if active {
                    t.hair_strong
                } else {
                    Color::TRANSPARENT
                },
            )
            .hover_fill(if active { t.card_raised } else { t.card })
            .cursor(Cursor::Pointer)
            .hit()
            .on_press(move |st: &mut DesktopState| {
                st.app.sidebar_tab = tab;
            })
            .child(
                text(tab.label())
                    .font(if active {
                        k.ty.small_medium
                    } else {
                        k.ty.small
                    })
                    .color(if active { t.text } else { t.muted })
                    .truncate(),
            );

        if tab == SidebarTab::Priority && needs_you_count > 0 {
            btn = btn.child(
                el().px(4.0)
                    .py(0.5)
                    .radius(t.r_pill)
                    .fill(t.brand)
                    .child(
                        text(needs_you_count.to_string())
                            .font(TextStyle::new(9.5, 650.0).mono().lh(11.0))
                            .color(t.brand_ink),
                    ),
            );
        }

        tabs_bar = tabs_bar.child(btn);
    }

    let tabs_wrap = row().w_full().px(12.0).pb(7.0).child(tabs_bar);

    // Recent tab segmented toggle: "All sessions" | "Pinned & working · N"
    let recent_toggle_bar = if s.app.sidebar_tab == SidebarTab::Recent {
        let pinned_working_count = s
            .app
            .sessions
            .iter()
            .filter(|sess| {
                !sess.is_archived()
                    && matches_tag_filter(s, sess)
                    && (s.app.pinned_sessions.contains(&sess.id) || at_work(sess))
            })
            .count();

        let all_active = !s.recent_filter_pinned;
        let pw_active = s.recent_filter_pinned;

        Some(
            row()
                .key("sidebar-recent-filter-bar")
                .w_full()
                .px(12.0)
                .pb(7.0)
                .gap(4.0)
                .items_center()
                .justify_between()
                .child(
                    el().key("recent-filter-all")
                        .px(6.0)
                        .py(3.0)
                        .radius(t.r_row)
                        .fill(if all_active {
                            t.card_raised
                        } else {
                            Color::TRANSPARENT
                        })
                        .hover_fill(t.card)
                        .cursor(Cursor::Pointer)
                        .hit()
                        .on_press(|st: &mut DesktopState| {
                            st.recent_filter_pinned = false;
                            st.app.sessions_rev = st.app.sessions_rev.wrapping_add(1);
                        })
                        .child(
                            text("All sessions")
                                .font(if all_active {
                                    k.ty.small_medium
                                } else {
                                    k.ty.small
                                })
                                .color(if all_active { t.text } else { t.muted }),
                        ),
                )
                .child(
                    el().key("recent-filter-pinned-working")
                        .px(6.0)
                        .py(3.0)
                        .radius(t.r_row)
                        .fill(if pw_active {
                            t.brand_soft
                        } else {
                            Color::TRANSPARENT
                        })
                        .border(
                            1.0,
                            if pw_active {
                                t.brand.alpha(0.35)
                            } else {
                                Color::TRANSPARENT
                            },
                        )
                        .hover_fill(if pw_active { t.brand_soft } else { t.card })
                        .cursor(Cursor::Pointer)
                        .hit()
                        .on_press(|st: &mut DesktopState| {
                            st.recent_filter_pinned = true;
                            st.app.sessions_rev = st.app.sessions_rev.wrapping_add(1);
                        })
                        .child(
                            text(format!("Pinned & working · {pinned_working_count}"))
                                .font(if pw_active {
                                    k.ty.small_medium
                                } else {
                                    k.ty.small
                                })
                                .color(if pw_active { t.brand } else { t.muted }),
                        ),
                ),
        )
    } else {
        None
    };

    // Scrollable session list
    let mut list_inner = col().w_full().px(8.0).py(6.0).gap(2.5);
    let searching = !s.app.sidebar_search.trim().is_empty();
    let filtering_tags = !s.app.tag_filter.is_empty();

    match s.app.sidebar_tab {
        SidebarTab::Priority => {
            let buckets = group_sessions_priority(&s.app);
            let needs_you: Vec<&SessionListItem> = buckets
                .needs_you
                .into_iter()
                .filter(|x| matches_tag_filter(s, x))
                .collect();
            let ready_to_read: Vec<&SessionListItem> = buckets
                .ready_to_read
                .into_iter()
                .filter(|x| matches_tag_filter(s, x))
                .collect();
            let working: Vec<&SessionListItem> = buckets
                .working
                .into_iter()
                .filter(|x| matches_tag_filter(s, x))
                .collect();
            let quiet: Vec<&SessionListItem> = buckets
                .quiet
                .into_iter()
                .filter(|x| matches_tag_filter(s, x))
                .collect();

            let total = needs_you.len() + ready_to_read.len() + working.len() + quiet.len();

            if total == 0 {
                list_inner = list_inner.child(render_empty_list(
                    if !searching && !filtering_tags {
                        "No active sessions"
                    } else {
                        "No matching sessions"
                    },
                    t,
                    k,
                ));
            } else {
                if !needs_you.is_empty() {
                    list_inner = list_inner.child(render_section_header(
                        "sec-needs-you".to_string(),
                        "Needs you",
                        needs_you.len(),
                        t.warn,
                        Some(t.warn),
                        t,
                        k,
                    ));
                    for sess in needs_you.iter().take(s.sidebar_limit) {
                        list_inner = list_inner.child(render_session_row_with_family(
                            s, sess, &family, &by_id, ref_now_ms, "needs", true, false, true,
                            false, t, k,
                        ));
                    }
                }
                if !ready_to_read.is_empty() {
                    list_inner = list_inner.child(render_section_header(
                        "sec-ready".to_string(),
                        "Ready to read",
                        ready_to_read.len(),
                        t.ok,
                        Some(t.ok),
                        t,
                        k,
                    ));
                    let shown = ready_to_read.len().min(s.sidebar_limit);
                    for sess in ready_to_read.iter().take(shown) {
                        list_inner = list_inner.child(render_session_row_with_family(
                            s, sess, &family, &by_id, ref_now_ms, "ready", false, false, true,
                            false, t, k,
                        ));
                    }
                    if ready_to_read.len() > shown {
                        list_inner = list_inner.child(render_show_more_btn(
                            "more-ready",
                            ready_to_read.len() - shown,
                            t,
                            k,
                        ));
                    }
                }
                if !working.is_empty() {
                    list_inner = list_inner.child(render_section_header(
                        "sec-working".to_string(),
                        "Working",
                        working.len(),
                        t.brand,
                        Some(t.brand),
                        t,
                        k,
                    ));
                    for sess in working.iter().take(s.sidebar_limit) {
                        list_inner = list_inner.child(render_session_row_with_family(
                            s, sess, &family, &by_id, ref_now_ms, "working", false, false, true,
                            false, t, k,
                        ));
                    }
                }
                if !quiet.is_empty() {
                    let has_active_above =
                        !needs_you.is_empty() || !ready_to_read.is_empty() || !working.is_empty();
                    let quiet_open =
                        s.quiet_expanded || searching || filtering_tags || !has_active_above;
                    let quiet_chevron = if quiet_open {
                        &icons::CHEVRON_DOWN
                    } else {
                        &icons::CHEVRON_RIGHT
                    };
                    list_inner = list_inner.child(
                        row()
                            .key("sec-quiet-toggle")
                            .w_full()
                            .px(6.0)
                            .pt(6.0)
                            .pb(2.0)
                            .gap(5.0)
                            .items_center()
                            .cursor(Cursor::Pointer)
                            .radius(t.r_row)
                            .hover_fill(t.card)
                            .hit()
                            .on_press(|st: &mut DesktopState| {
                                st.quiet_expanded = !st.quiet_expanded;
                            })
                            .child(icons::svg(quiet_chevron, 12.0, t.faint))
                            .child(
                                text("Quiet")
                                    .font(k.ty.small_medium)
                                    .color(t.muted)
                                    .truncate()
                                    .shrink()
                                    .min_w(0.0),
                            )
                            .child(
                                el().px(5.0)
                                    .py(1.0)
                                    .radius(t.r_pill)
                                    .fill(t.well)
                                    .child(
                                        text(quiet.len().to_string())
                                            .font(TextStyle::new(10.0, 520.0).mono().lh(12.0))
                                            .color(t.muted),
                                    ),
                            ),
                    );
                    if quiet_open {
                        let shown = quiet.len().min(s.sidebar_limit);
                        for sess in quiet.iter().take(shown) {
                            list_inner = list_inner.child(render_session_row_with_family(
                                s, sess, &family, &by_id, ref_now_ms, "quiet", false, false, true,
                                false, t, k,
                            ));
                        }
                        if quiet.len() > shown {
                            list_inner = list_inner.child(render_show_more_btn(
                                "more-quiet",
                                quiet.len() - shown,
                                t,
                                k,
                            ));
                        }
                    }
                }
            }
        }
        SidebarTab::Recent => {
            let filtered: Vec<&SessionListItem> = filter_sessions(&s.app)
                .into_iter()
                .filter(|sess| matches_tag_filter(s, sess))
                .filter(|sess| {
                    if s.recent_filter_pinned {
                        s.app.pinned_sessions.contains(&sess.id) || at_work(sess)
                    } else if !searching && !filtering_tags {
                        // Show root sessions (or children whose parent is archived/missing)
                        match family.parent_of(sess.id) {
                            None => true,
                            Some(pid) => by_id.get(&pid).is_none_or(|p| p.is_archived()),
                        }
                    } else {
                        true
                    }
                })
                .collect();

            if filtered.is_empty() {
                list_inner = list_inner.child(render_empty_list(
                    if s.recent_filter_pinned {
                        "No pinned or working sessions"
                    } else {
                        "No matching sessions"
                    },
                    t,
                    k,
                ));
            } else {
                let mut today: Vec<&SessionListItem> = Vec::new();
                let mut yesterday: Vec<&SessionListItem> = Vec::new();
                let mut this_week: Vec<&SessionListItem> = Vec::new();
                let mut older: Vec<&SessionListItem> = Vec::new();

                for sess in &filtered {
                    match date_bucket(sess.updated_at, ref_now_ms) {
                        DateBucket::Today => today.push(sess),
                        DateBucket::Yesterday => yesterday.push(sess),
                        DateBucket::ThisWeek => this_week.push(sess),
                        DateBucket::Older => older.push(sess),
                    }
                }

                let total_filtered = filtered.len();
                let mut rendered = 0usize;

                let bucket_defs: &[(DateBucket, &str, Vec<&SessionListItem>)] = &[
                    (DateBucket::Today, "today", today),
                    (DateBucket::Yesterday, "yesterday", yesterday),
                    (DateBucket::ThisWeek, "this-week", this_week),
                    (DateBucket::Older, "older", older),
                ];

                for (bucket, bucket_id, items) in bucket_defs {
                    if items.is_empty() {
                        continue;
                    }
                    let collapse_key = format!("sb-bucket:{bucket_id}");
                    let is_open =
                        searching || filtering_tags || !s.app.expanded_groups.contains(&collapse_key);

                    list_inner = list_inner.child(render_date_bucket_header(
                        *bucket,
                        items.len(),
                        is_open,
                        t,
                    ));

                    if is_open {
                        for sess in items {
                            if rendered >= s.sidebar_limit {
                                break;
                            }
                            rendered += 1;
                            list_inner = list_inner.child(render_session_row_with_family(
                                s,
                                sess,
                                &family,
                                &by_id,
                                ref_now_ms,
                                &format!("recent-{bucket_id}"),
                                false,
                                false,
                                true,
                                false,
                                t,
                                k,
                            ));
                        }
                    }
                    if rendered >= s.sidebar_limit {
                        break;
                    }
                }

                if total_filtered > rendered {
                    list_inner = list_inner.child(render_show_more_btn(
                        "more-recent",
                        total_filtered - rendered,
                        t,
                        k,
                    ));
                }
            }
        }
        SidebarTab::Folders => {
            let filtered: Vec<&SessionListItem> = filter_sessions(&s.app)
                .into_iter()
                .filter(|sess| matches_tag_filter(s, sess))
                .collect();
            if filtered.is_empty() {
                list_inner = list_inner.child(render_empty_list("No matching folders", t, k));
            } else {
                let total_filtered = filtered.len();
                let mut rendered = 0usize;
                let mut groups: Vec<(String, String, Vec<&SessionListItem>)> = Vec::new();
                for sess in filtered {
                    let base = sess.folder_basename().to_string();
                    if let Some((_, _, items)) = groups.iter_mut().find(|(cwd, _, _)| cwd == &sess.cwd)
                    {
                        items.push(sess);
                    } else {
                        groups.push((sess.cwd.clone(), base, vec![sess]));
                    }
                }
                for (g_idx, (cwd, base, items)) in groups.into_iter().enumerate() {
                    if rendered >= s.sidebar_limit {
                        break;
                    }
                    let dot = color_u32(folder_color_hex(&cwd));
                    let label = if base.is_empty() {
                        "Workspace".to_string()
                    } else {
                        base
                    };
                    list_inner = list_inner.child(render_section_header(
                        format!("sec-folder-{g_idx}"),
                        &label,
                        items.len(),
                        t.text,
                        Some(dot),
                        t,
                        k,
                    ));
                    for sess in items {
                        if rendered >= s.sidebar_limit {
                            break;
                        }
                        rendered += 1;
                        list_inner = list_inner.child(render_session_row_with_family(
                            s, sess, &family, &by_id, ref_now_ms, "folder", false, false, true,
                            false, t, k,
                        ));
                    }
                }
                if total_filtered > rendered {
                    list_inner = list_inner.child(render_show_more_btn(
                        "more-folders",
                        total_filtered - rendered,
                        t,
                        k,
                    ));
                }
            }
        }
        SidebarTab::Archived => {
            let archived: Vec<&SessionListItem> = filter_sessions(&s.app)
                .into_iter()
                .filter(|sess| matches_tag_filter(s, sess))
                .collect();
            if archived.is_empty() {
                list_inner = list_inner.child(render_empty_list("No archived sessions", t, k));
            } else {
                list_inner = list_inner.child(render_section_header(
                    "sec-archived".to_string(),
                    "Archived",
                    archived.len(),
                    t.muted,
                    None,
                    t,
                    k,
                ));
                let shown = archived.len().min(s.sidebar_limit);
                for sess in archived.iter().take(shown) {
                    list_inner = list_inner.child(render_session_row_with_family(
                        s, sess, &family, &by_id, ref_now_ms, "archived", false, true, false,
                        false, t, k,
                    ));
                }
                if archived.len() > shown {
                    list_inner = list_inner.child(render_show_more_btn(
                        "more-archived",
                        archived.len() - shown,
                        t,
                        k,
                    ));
                }
            }
        }
    }

    let list_scroll = col()
        .key("sidebar-sessions-scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(list_inner)
        .scroll_bar(k);

    let mut page = col()
        .key("sidebar-sessions-page")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(header)
        .child(search_row);

    if let Some(pills) = active_tag_pills {
        page = page.child(pills);
    }

    page = page.child(tabs_wrap);

    if let Some(toggle) = recent_toggle_bar {
        page = page.child(toggle);
    }

    page = page
        .child(el().w_full().h(1.0).fill(t.hair))
        .child(list_scroll);

    if !s.app.multi_selected.is_empty() {
        page = page.child(render_bulk_select_bar(s, t, k));
    }

    page
}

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

fn render_activity_page(s: &DesktopState, t: &PocketTokens, k: &Kit) -> El {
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

enum ToolTrailing {
    None,
    Count(usize),
    Keycap(String),
    Toggle {
        active: bool,
        active_label: &'static str,
    },
    Mode(String),
}

fn render_sidebar_section_label(label: &str, top_pad: bool, t: &PocketTokens) -> El {
    el().w_full()
        .pt(if top_pad { 12.0 } else { 4.0 })
        .pb(4.0)
        .px(10.0)
        .child(
            text(label)
                .font(TextStyle::new(10.5, 620.0).lh(14.0).tracking(0.6))
                .color(t.faint),
        )
}

fn render_tool_row(
    key: &'static str,
    icon: &'static Icon,
    title: &str,
    subtitle: &str,
    trailing: ToolTrailing,
    t: &PocketTokens,
    on_click: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let is_active = matches!(trailing, ToolTrailing::Toggle { active: true, .. });
    let icon_color = if is_active { t.brand } else { t.muted };

    let mut r = row()
        .key(key)
        .w_full()
        .px(10.0)
        .py(7.0)
        .gap(10.0)
        .items_center()
        .radius(8.0)
        .fill(if is_active {
            t.card
        } else {
            Color::TRANSPARENT
        })
        .hover_fill(t.card_raised)
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(on_click)
        .child(el().w(18.0).center().child(icons::svg(icon, 15.0, icon_color)))
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(1.5)
                .child(
                    text(title)
                        .font(TextStyle::new(12.5, 540.0).lh(16.0))
                        .color(t.text)
                        .truncate()
                        .shrink()
                        .min_w(0.0),
                )
                .child(
                    text(subtitle)
                        .font(TextStyle::new(11.0, 420.0).lh(14.5))
                        .color(t.muted)
                        .truncate()
                        .shrink()
                        .min_w(0.0),
                ),
        );

    match trailing {
        ToolTrailing::None => {}
        ToolTrailing::Count(count) => {
            r = r.child(
                el().px(6.5)
                    .py(1.5)
                    .radius(t.r_pill)
                    .fill(t.well)
                    .child(
                        text(count.to_string())
                            .font(TextStyle::new(10.5, 540.0).mono().lh(13.0))
                            .color(t.muted),
                    ),
            );
        }
        ToolTrailing::Keycap(chord) => {
            r = r.child(
                el().px(6.0)
                    .py(2.0)
                    .radius(5.0)
                    .fill(t.well)
                    .border(1.0, t.hair)
                    .child(
                        text(chord)
                            .font(TextStyle::new(10.5, 540.0).mono().lh(13.0))
                            .color(t.muted),
                    ),
            );
        }
        ToolTrailing::Toggle {
            active,
            active_label,
        } => {
            if active {
                r = r.child(
                    row()
                        .px(7.0)
                        .py(2.0)
                        .gap(4.5)
                        .items_center()
                        .radius(t.r_pill)
                        .fill(t.brand_soft)
                        .child(el().size(5.5, 5.5).radius(t.r_pill).fill(t.brand))
                        .child(
                            text(active_label)
                                .font(TextStyle::new(10.5, 560.0).lh(13.0))
                                .color(t.brand),
                        ),
                );
            }
        }
        ToolTrailing::Mode(mode_label) => {
            r = r.child(
                el().px(7.0)
                    .py(2.0)
                    .radius(t.r_pill)
                    .fill(t.well)
                    .child(
                        text(mode_label)
                            .font(TextStyle::new(10.5, 520.0).lh(13.0))
                            .color(t.muted),
                    ),
            );
        }
    }

    r
}

fn render_tools_page(s: &DesktopState, t: &PocketTokens, k: &Kit) -> El {
    let pal = s.app.active_palette();
    let header = row()
        .key("sidebar-tools-header")
        .w_full()
        .px(12.0)
        .pt(12.0)
        .pb(10.0)
        .items_center()
        .child(
            text("Tools")
                .font(TextStyle::new(15.5, 650.0).lh(20.0).tracking(-0.15))
                .color(t.text),
        );

    let ext_count = s
        .app
        .extensions
        .as_ref()
        .map_or(s.app.server_meta.extensions.len(), |e| e.modules.len());

    let body_inner = col()
        .w_full()
        .px(6.0)
        .py(6.0)
        .gap(1.0)
        .child(render_sidebar_section_label("WORKSPACE", false, t))
        .child(render_tool_row(
            "tool-launcher",
            &icons::COMMAND,
            "Command Palette",
            "Jump to sessions, actions & themes",
            ToolTrailing::Keycap(icons::mod_chord("K")),
            t,
            |st: &mut DesktopState| st.open_launcher(""),
        ))
        .child(render_tool_row(
            "tool-settings",
            &icons::SLIDERS,
            "Settings & Auto-Compact",
            "Per-model auto-compact, guard, worktrees & limits",
            ToolTrailing::None,
            t,
            |st: &mut DesktopState| st.run_named_action("settings"),
        ))
        .child(render_tool_row(
            "tool-extensions",
            &icons::SPARKLE,
            "Extensions & Gallery",
            "Enable, configure & install extensions",
            ToolTrailing::Count(ext_count),
            t,
            |st: &mut DesktopState| st.run_named_action("extensions"),
        ))
        .child(render_tool_row(
            "tool-providers",
            &icons::KEY,
            "Providers & Models",
            "API keys, OAuth sign-in & custom endpoints",
            ToolTrailing::Count(s.app.models.len()),
            t,
            |st: &mut DesktopState| st.run_named_action("providers"),
        ))
        .child(render_tool_row(
            "tool-usage-spend",
            &icons::DOLLAR,
            "Usage & Spend",
            "Provider rate limits & session budgets",
            ToolTrailing::None,
            t,
            |st: &mut DesktopState| st.run_named_action("usage-spend"),
        ))
        .child(render_tool_row(
            "tool-memory",
            &icons::BOOK,
            "Memory & Lessons",
            "Project, global & session lessons",
            ToolTrailing::None,
            t,
            |st: &mut DesktopState| st.run_named_action("memory"),
        ))
        .child(render_tool_row(
            "tool-schedules",
            &icons::CLOCK,
            "Schedules & Automations",
            "Recurring prompts & timed checks",
            ToolTrailing::None,
            t,
            |st: &mut DesktopState| st.run_named_action("schedules"),
        ))
        .child(render_tool_row(
            "tool-background",
            &icons::TERMINAL,
            "Background Jobs",
            "Live command logs & supervision",
            ToolTrailing::None,
            t,
            |st: &mut DesktopState| st.run_named_action("background"),
        ))
        .child(render_tool_row(
            "tool-artifacts",
            &icons::ARTIFACT,
            "All Artifacts",
            "Cross-session HTML, SVG & Markdown outputs",
            ToolTrailing::None,
            t,
            |st: &mut DesktopState| st.run_named_action("artifacts"),
        ))
        .child(render_tool_row(
            "tool-hooks",
            &icons::WEBHOOK,
            "Hooks & Repo Watches",
            "Webhooks & GitHub repository triggers",
            ToolTrailing::None,
            t,
            |st: &mut DesktopState| st.run_named_action("hooks"),
        ))
        .child(render_tool_row(
            "tool-pi-sessions",
            &icons::FOLDER,
            "Import Pi CLI Session",
            "Continue terminal Pi sessions in Pocket",
            ToolTrailing::None,
            t,
            |st: &mut DesktopState| st.run_named_action("pi-sessions"),
        ))
        .child(render_tool_row(
            "tool-appearance",
            &icons::PALETTE,
            "Appearance & Themes",
            &format!("{} · {}", s.app.look.label(), pal.name),
            ToolTrailing::None,
            t,
            |st: &mut DesktopState| st.run_named_action("appearance"),
        ))
        .child(render_tool_row(
            "tool-shortcuts",
            &icons::KEYBOARD,
            "Keyboard Shortcuts",
            "Quick-jump & workspace bindings",
            ToolTrailing::Keycap("?".to_string()),
            t,
            |st: &mut DesktopState| st.run_named_action("shortcuts"),
        ))
        .child(render_sidebar_section_label("INSPECTORS", true, t))
        .child(render_tool_row(
            "tool-files",
            &icons::FILE,
            "Files",
            "Browse workspace files",
            ToolTrailing::Toggle {
                active: s.app.inspector == InspectorTab::Files,
                active_label: "On",
            },
            t,
            |st: &mut DesktopState| st.run_named_action("toggle-files"),
        ))
        .child(render_tool_row(
            "tool-changes",
            &icons::DIFF,
            "Changes & Diff",
            "Inspect modified files and patches",
            ToolTrailing::Toggle {
                active: s.app.inspector == InspectorTab::Changes,
                active_label: "On",
            },
            t,
            |st: &mut DesktopState| st.run_named_action("toggle-changes"),
        ))
        .child(render_tool_row(
            "tool-peeks",
            &icons::PIP,
            "Live Peeks",
            "Monitor background rooms live",
            ToolTrailing::Toggle {
                active: s.app.inspector == InspectorTab::Peeks,
                active_label: "On",
            },
            t,
            |st: &mut DesktopState| st.run_named_action("toggle-peeks"),
        ))
        .child(render_sidebar_section_label("LAYOUT", true, t))
        .child(render_tool_row(
            "tool-split",
            &icons::SPLIT,
            "Split View",
            "Side-by-side dual conversation panes",
            ToolTrailing::Toggle {
                active: s.app.split_session.is_some(),
                active_label: "On",
            },
            t,
            |st: &mut DesktopState| st.run_named_action("toggle-split"),
        ))
        .child(render_tool_row(
            "tool-tabs",
            &icons::GRID,
            "Session Tabs",
            "Numbered quick-switch tab bar",
            ToolTrailing::Toggle {
                active: s.app.show_session_tabs,
                active_label: "On",
            },
            t,
            |st: &mut DesktopState| st.run_named_action("toggle-tabs"),
        ))
        .child(render_tool_row(
            "tool-thinking",
            &icons::EYE,
            "Thinking Blocks",
            "Cycle reasoning disclosure mode",
            ToolTrailing::Mode(s.app.thinking_mode.label().to_string()),
            t,
            |st: &mut DesktopState| st.run_named_action("toggle-thinking"),
        ));

    let body = col()
        .key("sidebar-tools-scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(body_inner)
        .scroll_bar(k);

    col()
        .key("sidebar-tools-page")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(header)
        .child(el().w_full().h(1.0).fill(t.hair))
        .child(body)
}

fn render_account_page(s: &DesktopState, t: &PocketTokens, k: &Kit) -> El {
    let header = row()
        .key("sidebar-account-header")
        .w_full()
        .px(12.0)
        .pt(12.0)
        .pb(10.0)
        .items_center()
        .child(
            text("Account")
                .font(TextStyle::new(15.5, 650.0).lh(20.0).tracking(-0.15))
                .color(t.text),
        );

    let user_name = if s.app.user.name.trim().is_empty() {
        "Local Operator"
    } else {
        s.app.user.name.as_str()
    };
    let user_role = if s.app.user.role.trim().is_empty() {
        "member"
    } else {
        s.app.user.role.as_str()
    };

    let (conn_color, conn_bg) = match &s.app.connection {
        ConnectionStatus::Connected { .. } => (t.ok, t.ok_soft),
        ConnectionStatus::Discovering
        | ConnectionStatus::Connecting { .. }
        | ConnectionStatus::Reconnecting { .. } => (t.warn, t.warn_soft),
        ConnectionStatus::Disconnected | ConnectionStatus::Error { .. } => (t.err, t.err_soft),
    };

    let server_url = if s.app.server_url.is_empty() {
        "Not connected"
    } else {
        s.app.server_url.as_str()
    };

    let guard_status = if s.app.guard.enabled {
        let mode = s.app.guard.mode.as_deref().unwrap_or("active");
        if s.app.guard.ready {
            format!("Ready · {mode}")
        } else {
            format!("Enabled · {mode}")
        }
    } else {
        "Disabled".to_string()
    };
    let guard_color = if s.app.guard.enabled && s.app.guard.ready {
        t.ok
    } else if s.app.guard.enabled {
        t.warn
    } else {
        t.muted
    };

    let profile_section = col()
        .w_full()
        .px(10.0)
        .py(8.0)
        .gap(5.0)
        .child(
            row()
                .w_full()
                .gap(8.0)
                .items_center()
                .child(
                    text(user_name)
                        .font(TextStyle::new(13.5, 600.0).lh(18.0))
                        .color(t.text)
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .truncate(),
                )
                .child(
                    el().px(6.5)
                        .py(1.5)
                        .radius(t.r_pill)
                        .fill(t.brand_soft)
                        .fluid()
                        .child(text(user_role).font(k.ty.small_medium).color(t.brand).truncate()),
                ),
        )
        .child(
            text(format!(
                "{} team members · {} models",
                s.app.users.len(),
                s.app.models.len()
            ))
            .font(k.ty.small)
            .color(t.muted),
        );

    let connection_section = col()
        .w_full()
        .px(10.0)
        .py(6.0)
        .gap(6.0)
        .child(
            row()
                .w_full()
                .items_center()
                .justify_between()
                .child(text("Status").font(k.ty.small).color(t.muted))
                .child(
                    row()
                        .px(7.0)
                        .py(2.0)
                        .gap(5.0)
                        .items_center()
                        .radius(t.r_pill)
                        .fill(conn_bg)
                        .child(el().size(6.0, 6.0).radius(t.r_pill).fill(conn_color))
                        .child(
                            text(s.app.connection.label())
                                .font(k.ty.small_medium)
                                .color(conn_color),
                        ),
                ),
        )
        .child(
            row()
                .w_full()
                .items_center()
                .justify_between()
                .gap(8.0)
                .child(text("Endpoint").font(k.ty.small).color(t.muted))
                .child(
                    text(server_url)
                        .font(k.ty.mono)
                        .color(t.text)
                        .truncate()
                        .shrink()
                        .min_w(0.0),
                ),
        )
        .child(
            row()
                .w_full()
                .items_center()
                .justify_between()
                .child(text("Guard").font(k.ty.small).color(t.muted))
                .child(
                    text(guard_status)
                        .font(k.ty.small_medium)
                        .color(guard_color),
                ),
        );

    let mut body_inner = col()
        .w_full()
        .px(6.0)
        .py(6.0)
        .gap(2.0)
        .child(render_sidebar_section_label("OPERATOR", false, t))
        .child(profile_section)
        .child(el().w_full().h(1.0).fill(t.hair))
        .child(render_sidebar_section_label("SERVER", true, t))
        .child(connection_section);

    if let Some(usage) = &s.app.usage_summary {
        body_inner = body_inner.child(
            row()
                .w_full()
                .px(10.0)
                .py(4.0)
                .items_center()
                .justify_between()
                .gap(8.0)
                .child(text("Usage").font(k.ty.small).color(t.muted))
                .child(
                    text(usage)
                        .font(k.ty.mono)
                        .color(t.body)
                        .truncate()
                        .shrink()
                        .min_w(0.0),
                ),
        );
    }

    body_inner = body_inner
        .child(el().w_full().h(1.0).fill(t.hair))
        .child(render_sidebar_section_label("ACTIONS", true, t))
        .child(render_tool_row(
            "account-connect-server",
            &icons::GLOBE,
            "Connect / Switch Server",
            "Choose local or remote Pi Pocket server",
            ToolTrailing::None,
            t,
            |st: &mut DesktopState| st.run_named_action("connect"),
        ))
        .child(
            row()
                .key("account-restart-server")
                .w_full()
                .px(10.0)
                .py(7.0)
                .gap(10.0)
                .items_center()
                .radius(8.0)
                .fill(Color::TRANSPARENT)
                .hover_fill(t.err_soft)
                .cursor(Cursor::Pointer)
                .hit()
                .on_press(|st: &mut DesktopState| st.dispatch(AppAction::RestartServer))
                .child(
                    el().w(18.0)
                        .center()
                        .child(icons::svg(&icons::RELOAD, 15.0, t.err)),
                )
                .child(
                    col()
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .gap(1.5)
                        .child(
                            text("Restart Server")
                                .font(TextStyle::new(12.5, 540.0).lh(16.0))
                                .color(t.err)
                                .truncate(),
                        )
                        .child(
                            text("Gracefully restart the Pi Pocket daemon")
                                .font(TextStyle::new(11.0, 420.0).lh(14.5))
                                .color(t.muted)
                                .truncate(),
                        ),
                ),
        );

    let body = col()
        .key("sidebar-account-scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(body_inner)
        .scroll_bar(k);

    col()
        .key("sidebar-account-page")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(header)
        .child(el().w_full().h(1.0).fill(t.hair))
        .child(body)
}

/// Renders the flush sidebar panel inside the unified Rail+Sidebar window.
pub fn render_sidebar(s: &DesktopState, k: &Kit) -> El {
    let t = k.ext::<PocketTokens>();

    let content = match s.app.rail_dest {
        RailDestination::Sessions => render_sessions_page(s, &t, k),
        RailDestination::Activity => render_activity_page(s, &t, k),
        RailDestination::Tools => render_tools_page(s, &t, k),
        RailDestination::Account => render_account_page(s, &t, k),
    };

    col()
        .key("sidebar-panel")
        .w_full()
        .h_full()
        .min_h(0.0)
        .fill(t.panel)
        .child(content)
}
