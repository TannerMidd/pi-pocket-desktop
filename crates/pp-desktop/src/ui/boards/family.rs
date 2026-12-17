
use pp_protocol::types::{ConversationId, SessionListItem};
use pp_state::family::{FamilyIndex, at_work, relative_age};
use pp_state::folder_color_hex;
use rune::{Color, Cursor, El, ScrollSpec, TextStyle, col, el, row, text};
use rune_kit::{Kit, ScrollBar};

use crate::app_state::{DesktopState, WorkspaceBoard};
use crate::theme_kit::{PocketTokens, color_u32};
use crate::ui::icons;

use super::{
    FAMILY_PAGE_SIZE,
    icon_action_chip, model_badge,
    reference_now_ms,
};

// ---------------------------------------------------------------------------
// 2C. Linked Sessions Family Explorer
// ---------------------------------------------------------------------------

pub(super) fn render_family_board(
    s: &DesktopState,
    root_id: ConversationId,
    filter: &str,
    page: usize,
    k: &Kit,
) -> El {
    let t = k.ext::<PocketTokens>();
    let family = FamilyIndex::build(&s.app.sessions);
    let now_ms = reference_now_ms(s, None);

    let root_title = s
        .app
        .session_by_id(root_id)
        .map(|x| x.display_title().to_string())
        .or_else(|| family.nodes.get(&root_id).map(|n| n.title.clone()))
        .unwrap_or_else(|| format!("Session #{root_id}"));

    // Collect every strict descendant in DFS preorder
    let descendants: Vec<&SessionListItem> = family
        .nodes
        .get(&root_id)
        .map(|node| {
            let start = (node.start + 1).min(family.order.len());
            let end = node.end.min(family.order.len());
            family.order[start..end]
                .iter()
                .filter_map(|&cid| s.app.session_by_id(cid))
                .collect()
        })
        .unwrap_or_default();

    let c_all = descendants.iter().filter(|x| !x.is_archived()).count();
    let c_working = descendants
        .iter()
        .filter(|x| !x.is_archived() && at_work(x))
        .count();
    let c_attention = descendants
        .iter()
        .filter(|x| {
            !x.is_archived()
                && (x.approval.is_some() || x.waiting || x.is_failed() || x.has_failed_agents())
        })
        .count();
    let c_archived = descendants.iter().filter(|x| x.is_archived()).count();

    let filtered: Vec<&SessionListItem> = descendants
        .iter()
        .copied()
        .filter(|x| match filter {
            "working" => !x.is_archived() && at_work(x),
            "attention" => {
                !x.is_archived()
                    && (x.approval.is_some() || x.waiting || x.is_failed() || x.has_failed_agents())
            }
            "archived" => x.is_archived(),
            _ => !x.is_archived(),
        })
        .collect();

    let total_pages = filtered.len().div_ceil(FAMILY_PAGE_SIZE).max(1);
    let cur_page = page.min(total_pages - 1);
    let start_idx = cur_page * FAMILY_PAGE_SIZE;
    let end_idx = (start_idx + FAMILY_PAGE_SIZE).min(filtered.len());
    let page_slice = if start_idx < filtered.len() {
        &filtered[start_idx..end_idx]
    } else {
        &[]
    };

    // Header: Back to <root title>, total linked count, Close
    let back_btn = row()
        .key(format!("family-back-{root_id}"))
        .h(28.0)
        .px(10.0)
        .gap(5.5)
        .items_center()
        .radius(t.r_pill)
        .fill(t.brand_soft)
        .border(1.0, t.brand.alpha(0.42))
        .hover_fill(t.brand.alpha(0.24))
        .cursor(Cursor::Pointer)
        .on_press(move |s: &mut DesktopState| {
            s.switch_to_session(root_id);
        })
        .child(icons::svg(&icons::ARROW_LEFT, 13.0, t.brand))
        .child(
            text(format!("Back to {root_title}"))
                .font(k.ty.small_medium)
                .color(t.brand)
                .truncate()
                .max_w(260.0),
        );

    let header = row()
        .key(format!("family-header-{root_id}"))
        .w_full()
        .h(56.0)
        .px(20.0)
        .gap(12.0)
        .items_center()
        .fill(t.pane)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(back_btn)
        .child(
            row()
                .gap(6.0)
                .items_center()
                .child(icons::svg(&icons::FORK, 14.0, t.muted))
                .child(
                    text(format!("{} linked sessions", descendants.len()))
                        .font(k.ty.ui_medium)
                        .color(t.text),
                ),
        )
        .child(el().grow(1.0))
        .child(
            icon_action_chip(
                "family-close".to_string(),
                Some(&icons::CLOSE),
                "Close",
                None,
                t.muted,
                t.card,
                t.hair,
                t.card_raised,
                &t,
                k,
                |s: &mut DesktopState| {
                    s.close_workspace_board();
                },
            )
            .help("Close Family Explorer (Esc)"),
        );

    // Filter pills row
    let mut filter_row = row()
        .key("family-filter-bar")
        .w_full()
        .px(20.0)
        .py(11.0)
        .gap(6.0)
        .items_center()
        .fill(t.well)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair);

    for &(fid, label, count, accent) in &[
        ("all", "All active", c_all, t.text),
        ("working", "Working", c_working, t.brand),
        ("attention", "Attention", c_attention, t.warn),
        ("archived", "Archived", c_archived, t.muted),
    ] {
        let active = filter == fid;
        let fid_owned = fid.to_string();
        filter_row = filter_row.child(
            row()
                .key(format!("family-filter-{fid}"))
                .h(26.0)
                .px(10.0)
                .gap(5.5)
                .items_center()
                .radius(t.r_pill)
                .fill(if active { t.card_raised } else { t.card })
                .border(1.0, if active { accent.alpha(0.55) } else { t.hair })
                .hover_fill(t.card_raised)
                .cursor(Cursor::Pointer)
                .on_press(move |s: &mut DesktopState| {
                    s.workspace_board = Some(WorkspaceBoard::Family {
                        root_id,
                        filter: fid_owned.clone(),
                        page: 0,
                    });
                })
                .child(
                    text(label)
                        .font(if active {
                            k.ty.small_medium
                        } else {
                            k.ty.small
                        })
                        .color(if active { accent } else { t.muted }),
                )
                .child(
                    text(count.to_string())
                        .font(TextStyle::new(10.0, 560.0).mono().lh(12.0))
                        .color(if active { t.text } else { t.faint }),
                ),
        );
    }

    // Scrollable paginated list
    let mut list_col = col()
        .key(format!("family-list-scroll-{root_id}-{filter}-{cur_page}"))
        .grow(1.0)
        .w_full()
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .padding(20.0)
        .gap(8.0);

    if page_slice.is_empty() {
        list_col = list_col.child(
            el().w_full()
                .padding(24.0)
                .center()
                .radius(t.r_card)
                .fill(t.card)
                .border(1.0, t.hair)
                .child(
                    text("No linked sessions in this filter.")
                        .font(k.ty.ui)
                        .color(t.muted),
                ),
        );
    } else {
        for sess in page_slice {
            let cid = sess.id;
            let folder_color = color_u32(folder_color_hex(&sess.cwd));
            let dot = if sess.approval.is_some() || sess.waiting {
                el().size(8.0, 8.0).radius(t.r_pill).fill(t.warn)
            } else if sess.is_failed() || sess.has_failed_agents() {
                el().size(8.0, 8.0).radius(t.r_pill).fill(t.err)
            } else if at_work(sess) {
                el().size(8.0, 8.0).radius(t.r_pill).fill(t.brand)
            } else if sess.is_archived() {
                el().size(8.0, 8.0)
                    .radius(t.r_pill)
                    .fill(Color::TRANSPARENT)
                    .border(1.5, t.faint)
            } else {
                el().size(8.0, 8.0)
                    .radius(t.r_pill)
                    .fill(Color::TRANSPARENT)
                    .border(1.5, folder_color.alpha(0.75))
            };

            let crumb = family.breadcrumb(cid);
            let age = if now_ms > 0 && sess.updated_at > 0 {
                relative_age(sess.updated_at, now_ms)
            } else {
                String::new()
            };

            let mut text_col = col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(2.0)
                .child(
                    text(sess.display_title())
                        .font(k.ty.ui_medium)
                        .color(if sess.is_archived() { t.muted } else { t.text })
                        .truncate(),
                );
            if !crumb.is_empty() {
                text_col = text_col.child(
                    text(crumb)
                        .font(k.ty.small)
                        .color(t.faint)
                        .truncate(),
                );
            }

            let mut item_row = row()
                .key(format!("family-item-{cid}"))
                .w_full()
                .min_w(0.0)
                .px(13.0)
                .py(9.0)
                .gap(10.0)
                .items_center()
                .radius(t.r_card)
                .fill(t.card)
                .border(1.0, t.hair)
                .hover_fill(t.card_raised)
                .cursor(Cursor::Pointer)
                .on_press(move |s: &mut DesktopState| {
                    s.switch_to_session(cid);
                })
                .child(dot)
                .child(text_col);

            if let Some(model) = sess.model.as_deref().filter(|m| !m.is_empty()) {
                item_row = item_row.child(model_badge(model.to_string(), false, &t));
            }
            if !age.is_empty() {
                item_row = item_row.child(
                    text(age)
                        .font(TextStyle::new(10.5, 500.0).mono().lh(13.0))
                        .color(t.faint),
                );
            }
            item_row = item_row.child(icons::svg(&icons::CHEVRON_RIGHT, 13.0, t.muted));

            list_col = list_col.child(item_row);
        }
    }

    // Pagination footer
    let filter_prev = filter.to_string();
    let filter_next = filter.to_string();
    let can_prev = cur_page > 0;
    let can_next = cur_page + 1 < total_pages;

    let mut pager = row()
        .key("family-pager")
        .w_full()
        .h(44.0)
        .px(20.0)
        .gap(10.0)
        .items_center()
        .fill(t.well)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
        .child(
            text(if filtered.is_empty() {
                "0 sessions".to_string()
            } else {
                format!(
                    "Showing {}–{} of {}",
                    start_idx + 1,
                    end_idx,
                    filtered.len()
                )
            })
            .font(k.ty.small)
            .color(t.muted),
        )
        .child(el().grow(1.0));

    let prev_btn = row()
        .key("family-page-prev")
        .h(26.0)
        .px(9.0)
        .gap(4.5)
        .center()
        .radius(t.r_row)
        .fill(if can_prev { t.card } else { Color::TRANSPARENT })
        .border(1.0, if can_prev { t.hair } else { Color::TRANSPARENT })
        .hover_fill(if can_prev {
            t.card_raised
        } else {
            Color::TRANSPARENT
        })
        .cursor(if can_prev {
            Cursor::Pointer
        } else {
            Cursor::Default
        })
        .on_press(move |s: &mut DesktopState| {
            if can_prev {
                s.workspace_board = Some(WorkspaceBoard::Family {
                    root_id,
                    filter: filter_prev.clone(),
                    page: cur_page - 1,
                });
            }
        })
        .child(icons::svg(
            &icons::ARROW_LEFT,
            12.0,
            if can_prev { t.text } else { t.faint },
        ))
        .child(
            text("Prev")
                .font(k.ty.small_medium)
                .color(if can_prev { t.text } else { t.faint }),
        );

    let next_btn = row()
        .key("family-page-next")
        .h(26.0)
        .px(9.0)
        .gap(4.5)
        .center()
        .radius(t.r_row)
        .fill(if can_next { t.card } else { Color::TRANSPARENT })
        .border(1.0, if can_next { t.hair } else { Color::TRANSPARENT })
        .hover_fill(if can_next {
            t.card_raised
        } else {
            Color::TRANSPARENT
        })
        .cursor(if can_next {
            Cursor::Pointer
        } else {
            Cursor::Default
        })
        .on_press(move |s: &mut DesktopState| {
            if can_next {
                s.workspace_board = Some(WorkspaceBoard::Family {
                    root_id,
                    filter: filter_next.clone(),
                    page: cur_page + 1,
                });
            }
        })
        .child(
            text("Next")
                .font(k.ty.small_medium)
                .color(if can_next { t.text } else { t.faint }),
        )
        .child(icons::svg(
            &icons::ARROW_RIGHT,
            12.0,
            if can_next { t.text } else { t.faint },
        ));

    pager = pager
        .child(prev_btn)
        .child(
            text(format!("Page {} of {}", cur_page + 1, total_pages))
                .font(TextStyle::new(11.0, 540.0).mono().lh(14.0))
                .color(t.muted),
        )
        .child(next_btn);

    col()
        .key(format!("workspace-board-family-{root_id}"))
        .grow(1.0)
        .w_full()
        .min_h(0.0)
        .child(header)
        .child(filter_row)
        .child(list_col.scroll_bar(k))
        .child(pager)
}

