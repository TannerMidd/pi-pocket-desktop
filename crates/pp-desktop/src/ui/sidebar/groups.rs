use std::collections::HashMap;

use pp_protocol::types::{ConversationId, SessionListItem};
use pp_state::family::{DateBucket, FamilyIndex, at_work, date_bucket};
use pp_state::{
    SidebarTab, filter_sessions,
    folder_color_hex, group_sessions_priority,
};
use rune::{Cursor, El, TextStyle, col, el, row, text};
use rune_kit::Kit;

use crate::app_state::DesktopState;
use crate::theme_kit::{PocketTokens, color_u32};
use crate::ui::icons;

use super::row::render_session_row_with_family;
use super::{matches_tag_filter, render_date_bucket_header, render_empty_list, render_section_header, render_show_more_btn};

pub(super) fn render_grouped_sessions_list(
    s: &DesktopState,
    family: FamilyIndex,
    by_id: HashMap<ConversationId, &SessionListItem>,
    ref_now_ms: u64,
    t: &PocketTokens,
    k: &Kit,
) -> El {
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

    list_inner
}
