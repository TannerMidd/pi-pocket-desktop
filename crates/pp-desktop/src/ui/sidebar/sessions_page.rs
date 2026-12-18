use std::collections::HashMap;

use pp_protocol::types::{ConversationId, SessionListItem};
use pp_state::family::{FamilyIndex, IndexFilter, IndexScope, index_scope_counts};
use pp_state::{Priority, SidebarTab};
use rune::{Color, Cursor, El, Icon, ScrollSpec, TextEdit, TextStyle, col, el, row, text};
use rune_kit::Kit;

use crate::app_state::{DesktopState, WorkspaceBoard};
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketScrollBar, PocketTokens};
use crate::ui::boards::SessionIndexState;
use crate::ui::icons;
use crate::ui::sheets_settings::widgets::sheet_button;

use super::groups::{prefetch_local_tz, render_grouped_sessions_list};
use super::search::render_search_and_filters;
use super::select_bar::render_bulk_select_bar;

fn open_session_index(st: &mut DesktopState, scope: IndexScope, query: &str) {
    let idx = st
        .session_index
        .get_or_insert_with(SessionIndexState::new_boxed);
    idx.reset();
    idx.set_scope(scope, 0);
    let trimmed = query.trim();
    if !trimmed.is_empty() {
        idx.search = TextEdit::new(trimmed);
    }
    st.open_workspace_board(WorkspaceBoard::Family {
        root_id: 0,
        filter: IndexFilter::All.as_str().to_string(),
        page: 0,
    });
}

fn render_index_shortcut(
    key: &'static str,
    scope: IndexScope,
    label: String,
    icon: &'static Icon,
    warn: bool,
    t: &PocketTokens,
    k: &Kit,
) -> El {
    let (accent, icon_color) = if warn {
        (t.warn, t.warn)
    } else {
        (t.text, t.muted)
    };
    sheet_button(
        row()
            .key(key)
            .h(24.0)
            .px(7.0)
            .gap(4.0)
            .items_center()
            .radius(t.r_row)
            .hover_fill(t.card)
            .fluid()
            .child(icons::svg(icon, 12.5, icon_color).a11y_hidden())
            .child(
                text(label.clone())
                    .font(k.ty.small_medium)
                    .color(accent)
                    .truncate(),
            ),
        label,
        false,
        k,
        move |st: &mut DesktopState| {
            open_session_index(st, scope, "");
        },
    )
}

pub(super) fn render_sessions_page(s: &DesktopState, t: &PocketTokens, k: &Kit) -> El {
    #[cfg(test)]
    let has_test_tz = s
        .session_index
        .as_deref()
        .is_some_and(|idx| idx.test_tz.is_some());
    #[cfg(not(test))]
    let has_test_tz = false;
    if !has_test_tz {
        prefetch_local_tz();
    }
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
        .child(sheet_button(
            row()
                .key("sidebar-new-session")
                .h(26.0)
                .px(10.0)
                .gap(4.0)
                .items_center()
                .radius(t.r_control)
                .fill(t.brand_fill)
                .hover_fill(t.brand_fill_hover)
                .help("Start a new session")
                .child(icons::svg(&icons::PLUS, 12.5, t.brand_fill_ink).a11y_hidden())
                .child(text("New").font(k.ty.small_medium).color(t.brand_fill_ink)),
            "New session",
            false,
            k,
            |st: &mut DesktopState| {
                st.run_named_action("new-session");
            },
        ));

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

    let tabs_wrap = row()
        .key("sidebar-tabs-wrap")
        .w_full()
        .px(12.0)
        .pb(7.0)
        .child(tabs_bar);

    // Session Index shortcut links (`web/sessions.js:3902-3912`, X-173):
    // - While searching: one full-width link forwarding the query to the Session Index (`all`).
    // - On the Recent tab: `All sessions`, `Needs you · N`, `Pinned & working · N`.
    let search_query = s.app.sidebar_search.trim();
    let searching = !search_query.is_empty();
    let index_shortcuts_bar = if searching {
        let query_owned = search_query.to_string();
        let search_btn = sheet_button(
            row()
                .key("sidebar-index-search")
                .w_full()
                .min_h(30.0)
                .px(8.0)
                .py(4.0)
                .gap(7.0)
                .items_center()
                .radius(t.r_row)
                .hover_fill(t.card)
                .fluid()
                .child(icons::svg(&icons::SEARCH, 13.0, t.muted).a11y_hidden())
                .child(
                    col()
                        .fluid()
                        .grow(1.0)
                        .gap(1.0)
                        .child(
                            text("Filter sessions by these words")
                                .font(k.ty.small_medium)
                                .color(t.text)
                                .truncate(),
                        )
                        .child(
                            text("Titles, folders and more · Not messages")
                                .font(TextStyle::new(10.5, 450.0).lh(13.0))
                                .color(t.muted)
                                .truncate(),
                        ),
                )
                .child(icons::svg(&icons::CHEVRON_RIGHT, 12.0, t.faint).a11y_hidden()),
            "Filter sessions by these words",
            false,
            k,
            move |st: &mut DesktopState| {
                open_session_index(st, IndexScope::All, &query_owned);
            },
        );
        Some(
            row()
                .key("sidebar-index-search-bar")
                .w_full()
                .px(12.0)
                .pb(7.0)
                .child(search_btn),
        )
    } else if s.app.sidebar_tab == SidebarTab::Recent && !s.app.sessions.is_empty() {
        let priority = Priority::new(&s.app);
        let counts = index_scope_counts(&s.app, &priority);

        let mut bar = row()
            .key("sidebar-index-shortcuts")
            .w_full()
            .px(12.0)
            .pb(7.0)
            .gap(4.0)
            .flex_wrap()
            .items_center()
            .child(render_index_shortcut(
                "sidebar-index-all",
                IndexScope::All,
                "All sessions".to_string(),
                &icons::SEARCH,
                false,
                t,
                k,
            ));

        if counts.attention > 0 {
            bar = bar.child(render_index_shortcut(
                "sidebar-index-attention",
                IndexScope::Attention,
                format!("Needs you · {}", counts.attention),
                &icons::SHIELD,
                true,
                t,
                k,
            ));
        }

        if counts.work > 0 {
            bar = bar.child(render_index_shortcut(
                "sidebar-index-work",
                IndexScope::Work,
                format!("Pinned & working · {}", counts.work),
                &icons::PIN,
                false,
                t,
                k,
            ));
        }

        Some(bar)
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
        .pocket_scroll_bar(k);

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

    if let Some(shortcuts) = index_shortcuts_bar {
        page = page.child(shortcuts);
    }

    page = page
        .child(el().key("sidebar-sessions-divider").w_full().h(1.0).fill(t.hair))
        .child(list_scroll);

    if !s.app.multi_selected.is_empty() {
        page = page.child(render_bulk_select_bar(s, t, k));
    }

    page
}

