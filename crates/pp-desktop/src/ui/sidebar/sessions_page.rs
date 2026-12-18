use std::collections::HashMap;

use pp_protocol::types::{ConversationId, SessionListItem};
use pp_state::family::{FamilyIndex, at_work};
use pp_state::SidebarTab;
use rune::{Color, Cursor, El, ScrollSpec, TextStyle, col, el, row, text};
use rune_kit::{Kit, ScrollBar};

use crate::app_state::DesktopState;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;

use super::groups::render_grouped_sessions_list;
use super::search::render_search_and_filters;
use super::select_bar::render_bulk_select_bar;
use super::matches_tag_filter;

pub(super) fn render_sessions_page(s: &DesktopState, t: &PocketTokens, k: &Kit) -> El {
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

    // Header row: "Sessions" + count + "+ New" button in the theme accent fill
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
                .fill(t.brand_fill)
                .hover_fill(t.brand_fill_hover)
                .cursor(Cursor::Pointer)
                .hit()
                .help("Start a new session")
                .on_press(|st: &mut DesktopState| {
                    st.run_named_action("new-session");
                })
                .child(icons::svg(&icons::PLUS, 12.5, t.brand_fill_ink))
                .child(text("New").font(k.ty.small_medium).color(t.brand_fill_ink)),
        );

    let (list_inner, first_visible) =
        render_grouped_sessions_list(s, family, by_id, ref_now_ms, t, k);
    let (search_row, active_tag_pills) = render_search_and_filters(s, first_visible, t, k);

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
                    .fill(t.brand_fill)
                    .child(
                        text(needs_you_count.to_string())
                            .font(TextStyle::new(9.5, 650.0).mono().lh(11.0))
                            .color(t.brand_fill_ink),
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

