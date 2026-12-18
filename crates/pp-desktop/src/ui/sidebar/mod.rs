mod activity;
mod groups;
mod row;
mod search;
mod select_bar;
mod sessions_page;
mod tools_page;


use pp_protocol::types::{ConversationId, SessionListItem};
use pp_state::family::DateBucket;
use pp_state::RailDestination;
use rune::{Color, Cursor, El, TextStyle, col, el, row, text};
use rune_kit::Kit;

use crate::app_state::DesktopState;
use crate::theme_kit::PocketTokens;
use crate::ui::account::render_account_page;
use crate::ui::icons;

pub(crate) use self::activity::{
    activity_boards_memo_key, activity_jobs_changed, capture_activity_jobs_before,
    is_activity_page_open,
};
use self::activity::render_activity_page;
#[allow(unused_imports)]
pub(crate) use self::groups::{clear_undo_mark_read, has_undo_mark_read, undo_mark_all_read};
use self::sessions_page::render_sessions_page;
use self::tools_page::render_tools_page;
pub(super) use self::tools_page::{
    ToolTrailing, render_sidebar_section_label, render_tool_row,
};

pub(super) fn matches_tag_filter(s: &DesktopState, sess: &SessionListItem) -> bool {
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

pub(super) fn toggle_multi_select(s: &mut DesktopState, id: ConversationId) {
    if !s.app.multi_selected.remove(&id) {
        s.app.multi_selected.insert(id);
    }
    s.app.sessions_rev = s.app.sessions_rev.wrapping_add(1);
}

pub(super) fn add_tag_to_filter(s: &mut DesktopState, tag: &str) {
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

pub(super) fn render_section_header(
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

pub(super) fn render_date_bucket_header(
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

pub(super) fn render_show_more_btn(key: &'static str, remaining: usize, t: &PocketTokens, k: &Kit) -> El {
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

pub(super) fn render_empty_list(message: &str, t: &PocketTokens, k: &Kit) -> El {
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
