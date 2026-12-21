use std::sync::OnceLock;

use pp_protocol::types::{ConversationId, SessionListItem};
use pp_state::family::{
    FamilyIndex, IndexFilter, IndexScope, IndexSort, LocalDateBucket, at_work, date_bucket_local,
    index_scope_counts, query_session_index, relative_age,
};
use pp_state::paths::short_path;
use pp_state::{Priority, folder_color_hex};
use rune::{Align, Color, El, ScrollSpec, Side, TextEdit, TextStyle, Tx, col, el, row, text};
use rune_kit::{Kit, TextInput};

use crate::app_state::{DesktopState, WorkspaceBoard};
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketScrollBar, PocketTokens, color_u32};
use crate::ui::icons;
use crate::ui::sheets_settings::widgets::{sheet_button, sheet_toggle};
use crate::worker::cmd_schedules::{TzData, local_datetime, local_tz, zoned_to_unix_ms};

use super::{FAMILY_PAGE_SIZE, model_badge, reference_now_ms};

// ---------------------------------------------------------------------------
// ST-20: Local-midnight date buckets via B2-27b's timezone helper
// ---------------------------------------------------------------------------

const MS_PER_DAY: u64 = 86_400_000;

/// Returns Unix epoch milliseconds for local midnight (00:00) on the local calendar day of
/// `now_ms` in `tz` (matching `todayStart()` in `web/sessions.js:279-285`).
pub(crate) fn local_today_start_ms(now_ms: u64, tz: &TzData) -> u64 {
    let dt = local_datetime(now_ms, tz);
    zoned_to_unix_ms(dt.year, dt.month, dt.day, 0, 0, tz)
        .unwrap_or_else(|| (now_ms / MS_PER_DAY) * MS_PER_DAY)
}

/// Classifies `updated_at_ms` relative to local midnight of `now_ms` in `tz` into the five web
/// recency buckets: Today, Yesterday, This week, This month, Earlier (`web/sessions.js:278-306`).
pub(crate) fn local_date_bucket(updated_at_ms: u64, now_ms: u64, tz: &TzData) -> LocalDateBucket {
    let today_start = local_today_start_ms(now_ms, tz);
    date_bucket_local(updated_at_ms, today_start)
}

// ---------------------------------------------------------------------------
// Session Index / Family Explorer state (P-004)
// ---------------------------------------------------------------------------

/// Which select dropdown menu is currently open on the Session Index board.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum IndexMenu {
    Filter,
    Sort,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MenuOpenState {
    Closed,
    Open { fallback_to_composer: bool },
}

/// Per-visit UI state for the Session Index / Linked Sessions board, boxed on `DesktopState`.
#[derive(Debug, Clone, Default)]
pub(crate) struct SessionIndexState {
    /// Explicit scope chosen on the index board (`All`, `Work`, `Attention`, `Family(id)`).
    /// When `None`, follows `WorkspaceBoard::Family { root_id }` (`All` when `root_id == 0`).
    pub scope: Option<IndexScope>,
    /// Family root id associated with the current visit so the user can return to that family.
    pub origin_root_id: Option<ConversationId>,
    /// Active sort order; `None` uses `scope.default_sort()`.
    pub sort: Option<IndexSort>,
    /// Currently open select dropdown menu, if any.
    pub open_menu: Option<IndexMenu>,
    /// Open menu that opened while nothing in the workspace had focus (X-204).
    /// Kept here because these menus sit inside `root-workspace`, whose `on_focus_within_change`
    /// sets `DesktopState::workspace_had_focus = true` as soon as focus enters the menu.
    pub menu_fallback_for: Option<IndexMenu>,
    /// Search input text inside the index page (titles, folders, models, tags, id, ancestors).
    pub search: TextEdit,
    #[cfg(test)]
    pub test_tz: Option<TzData>,
}

impl SessionIndexState {
    #[inline(never)]
    pub(crate) fn new_boxed() -> Box<Self> {
        Box::default()
    }

    /// Resolves the active scope for a `WorkspaceBoard::Family { root_id, .. }` board.
    pub(crate) fn effective_scope(&self, board_root_id: ConversationId) -> IndexScope {
        if let Some(scope) = self.scope {
            if board_root_id != 0
                && self
                    .origin_root_id
                    .is_some_and(|prev| prev != board_root_id)
            {
                return IndexScope::Family(board_root_id);
            }
            return scope;
        }
        if board_root_id == 0 {
            IndexScope::All
        } else {
            IndexScope::Family(board_root_id)
        }
    }

    /// Resolves the active sort order, ensuring `Priority` is only used on `IndexScope::Attention`.
    pub(crate) fn effective_sort(&self, scope: IndexScope) -> IndexSort {
        let chosen = self.sort.unwrap_or_else(|| scope.default_sort());
        if chosen == IndexSort::Priority && scope != IndexScope::Attention {
            IndexSort::Newest
        } else {
            chosen
        }
    }

    /// Resolves the family root id available as the `"This family"` scope pill, if any.
    pub(crate) fn family_root_for(&self, board_root_id: ConversationId) -> Option<ConversationId> {
        if board_root_id != 0 {
            Some(board_root_id)
        } else {
            self.origin_root_id.filter(|&id| id != 0)
        }
    }

    /// Switches to `scope`, resetting sort to the scope's default and closing any open menu.
    pub(crate) fn set_scope(&mut self, scope: IndexScope, board_root_id: ConversationId) {
        if board_root_id != 0 {
            self.origin_root_id = Some(board_root_id);
        } else if let IndexScope::Family(fid) = scope
            && fid != 0
        {
            self.origin_root_id = Some(fid);
        }
        self.scope = Some(scope);
        self.sort = Some(scope.default_sort());
        self.open_menu = None;
        self.menu_fallback_for = None;
    }

    /// Clears transient per-visit state when leaving the Session Index board.
    pub(crate) fn reset(&mut self) {
        self.scope = None;
        self.origin_root_id = None;
        self.sort = None;
        self.open_menu = None;
        self.menu_fallback_for = None;
        self.search.clear();
    }
}

fn default_session_index() -> &'static SessionIndexState {
    static DEFAULT: OnceLock<SessionIndexState> = OnceLock::new();
    DEFAULT.get_or_init(SessionIndexState::default)
}

fn session_index_mut(st: &mut DesktopState) -> &mut SessionIndexState {
    st.session_index
        .get_or_insert_with(SessionIndexState::new_boxed)
}

fn reset_session_index(st: &mut DesktopState) {
    if let Some(idx) = st.session_index.as_deref_mut() {
        idx.reset();
    }
}

fn set_board_state(
    s: &mut DesktopState,
    root_id: ConversationId,
    filter: IndexFilter,
    page: usize,
) {
    s.workspace_board = Some(WorkspaceBoard::Family {
        root_id,
        filter: filter.as_str().to_string(),
        page,
    });
}

// ---------------------------------------------------------------------------
// 2C. Session Index & Linked Sessions Family Explorer (P-004)
// ---------------------------------------------------------------------------

pub(super) fn render_family_board(
    s: &DesktopState,
    root_id: ConversationId,
    filter: &str,
    page: usize,
    k: &Kit,
) -> El {
    // Supersedes legacy `FAMILY_PAGE_SIZE = 30` in `boards/mod.rs` with the web's `INDEX_PAGE_SIZE = 12`.
    let _ = FAMILY_PAGE_SIZE;

    let t = k.ext::<PocketTokens>();
    let family = FamilyIndex::build(&s.app.sessions);
    let now_ms = reference_now_ms(s, None);
    let priority = if now_ms > 0 {
        Priority::at(&s.app, now_ms)
    } else {
        Priority::new(&s.app)
    };
    let idx: &SessionIndexState = match s.session_index.as_deref() {
        Some(v) => v,
        None => default_session_index(),
    };
    #[cfg(test)]
    let tz: &TzData = idx.test_tz.as_ref().unwrap_or_else(|| local_tz());
    #[cfg(not(test))]
    let tz: &TzData = local_tz();

    let scope = idx.effective_scope(root_id);
    let active_filter = IndexFilter::from_str_value(filter);
    let active_sort = idx.effective_sort(scope);
    let family_root = idx.family_root_for(root_id);
    let query_text = idx.search.text.as_str();
    let searching = !query_text.trim().is_empty();

    let root_title_opt = family_root.map(|fid| {
        s.app
            .session_by_id(fid)
            .map(|x| x.display_title().to_string())
            .or_else(|| family.nodes.get(&fid).map(|n| n.title.clone()))
            .unwrap_or_else(|| format!("Session #{fid}"))
    });

    let scope_counts = index_scope_counts(&s.app, &priority);
    let page_data = query_session_index(
        &s.app,
        &family,
        &priority,
        scope,
        active_filter,
        active_sort,
        query_text,
        page,
    );

    let heading_title = scope.title(root_title_opt.as_deref());
    let eyebrow = scope.eyebrow();

    // Header: Back, eyebrow + scope heading, Close (all T-46 sheet_button)
    let back_label = match (scope, root_title_opt.as_deref()) {
        (IndexScope::Family(_), Some(title)) => format!("Back to {title}"),
        _ => "Back".to_string(),
    };
    let back_target = match scope {
        IndexScope::Family(fid) if fid != 0 => Some(fid),
        _ => None,
    };
    let back_btn = sheet_button(
        row()
            .key("family-back")
            .h(28.0)
            .px(10.0)
            .gap(5.5)
            .items_center()
            .radius(t.r_pill)
            .fill(t.brand_soft)
            .border(1.0, t.brand.alpha(0.42))
            .hover_fill(t.brand.alpha(0.24))
            .child(icons::svg(&icons::ARROW_LEFT, 13.0, t.brand).a11y_hidden())
            .child(
                text(back_label.clone())
                    .font(k.ty.small_medium)
                    .color(t.brand)
                    .truncate()
                    .max_w(220.0),
            ),
        back_label,
        false,
        k,
        move |st: &mut DesktopState| {
            reset_session_index(st);
            if let Some(fid) = back_target {
                st.switch_to_session(fid);
            } else {
                st.close_workspace_board();
            }
        },
    );

    let title_col = col()
        .key("family-header-title")
        .fluid()
        .grow(1.0)
        .gap(1.0)
        .child(
            text(eyebrow)
                .font(TextStyle::new(10.5, 600.0).lh(13.0).tracking(0.35))
                .color(t.muted)
                .truncate(),
        )
        .child(
            text(heading_title)
                .font(k.ty.body_medium)
                .color(t.text)
                .truncate(),
        );

    let close_btn = sheet_button(
        row()
            .key("family-close")
            .h(28.0)
            .px(10.0)
            .gap(5.0)
            .items_center()
            .radius(t.r_pill)
            .fill(t.card)
            .border(1.0, t.hair)
            .hover_fill(t.card_raised)
            .help("Close Session Index (Esc)")
            .child(icons::svg(&icons::CLOSE, 12.5, t.muted).a11y_hidden())
            .child(text("Close").font(k.ty.small_medium).color(t.muted)),
        "Close",
        false,
        k,
        |st: &mut DesktopState| {
            reset_session_index(st);
            st.close_workspace_board();
        },
    );

    let header = row()
        .key("family-header")
        .w_full()
        .min_w(0.0)
        .px(20.0)
        .py(12.0)
        .gap(12.0)
        .items_center()
        .fill(t.pane)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(back_btn)
        .child(title_col)
        .child(close_btn);

    // Scope switcher row: All / Needs attention / Pinned & working / (+ This family when applicable)
    let mut scope_row = row()
        .key("family-scope-bar")
        .w_full()
        .min_w(0.0)
        .flex_wrap()
        .px(20.0)
        .py(9.0)
        .gap(6.0)
        .items_center()
        .fill(t.well)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair);

    let mut scope_items: Vec<(IndexScope, &str, &str, &'static rune::Icon, usize, Color)> = vec![
        (
            IndexScope::All,
            "all",
            "All sessions",
            &icons::SEARCH,
            scope_counts.all,
            t.text,
        ),
        (
            IndexScope::Attention,
            "attention",
            "Needs attention",
            &icons::SHIELD,
            scope_counts.attention,
            t.warn,
        ),
        (
            IndexScope::Work,
            "work",
            "Pinned & working",
            &icons::PIN,
            scope_counts.work,
            t.brand,
        ),
    ];
    if let Some(fid) = family_root {
        scope_items.push((
            IndexScope::Family(fid),
            "family",
            "Linked family",
            &icons::FORK,
            family.active_kids(fid),
            t.brand,
        ));
    }

    for (item_scope, key_suffix, label, icon_glyph, count, accent) in scope_items {
        let active = scope == item_scope;
        let pill_body = row()
            .key(format!("family-scope-{key_suffix}"))
            .min_w(24.0)
            .h(26.0)
            .px(10.0)
            .gap(5.5)
            .items_center()
            .radius(t.r_pill)
            .fill(if active { t.card_raised } else { t.card })
            .border(1.0, if active { accent.alpha(0.55) } else { t.hair })
            .hover_fill(t.card_raised)
            .child(
                icons::svg(icon_glyph, 12.0, if active { accent } else { t.muted }).a11y_hidden(),
            )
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
            );

        scope_row = scope_row.child(sheet_toggle(
            pill_body,
            format!("{label} {count}"),
            None,
            active,
            k,
            move |st: &mut DesktopState| {
                session_index_mut(st).set_scope(item_scope, root_id);
                set_board_state(st, root_id, active_filter, 0);
            },
        ));
    }

    // Search + Filter select + Sort select + Range status
    let search_placeholder = match scope {
        IndexScope::Family(_) => "Search this family",
        IndexScope::All | IndexScope::Work | IndexScope::Attention => "Search titles or folders",
    };
    let mut search_input = TextInput::new(&idx.search)
        .text_style(crate::ui::controls::editor_style(k.ty.ui_compact))
        .placeholder(search_placeholder)
        .leading_icon(k.glyph.search)
        .width(None)
        .height(30.0)
        .on_edit(|st: &mut DesktopState| &mut session_index_mut(st).search)
        .on_change(move |st: &mut DesktopState, _tx: &mut Tx| {
            set_board_state(st, root_id, active_filter, 0);
        });
    if !query_text.is_empty() {
        let clear_btn = sheet_button(
            el().key("family-search-clear")
                .size(24.0, 24.0)
                .center()
                .radius(t.r_row)
                .hover_fill(t.card_raised)
                .help("Clear search")
                .child(icons::svg(&icons::CLOSE, 11.5, t.muted).a11y_hidden()),
            "Clear search",
            false,
            k,
            move |st: &mut DesktopState| {
                session_index_mut(st).search.clear();
                set_board_state(st, root_id, active_filter, 0);
            },
        );
        search_input = search_input.trailing(clear_btn);
    }

    let filter_menu_state = if idx.open_menu == Some(IndexMenu::Filter) {
        MenuOpenState::Open {
            fallback_to_composer: (!s.workspace_had_focus
                || idx.menu_fallback_for == Some(IndexMenu::Filter))
                && s.app.active_session.is_some(),
        }
    } else {
        MenuOpenState::Closed
    };
    let sort_menu_state = if idx.open_menu == Some(IndexMenu::Sort) {
        MenuOpenState::Open {
            fallback_to_composer: (!s.workspace_had_focus
                || idx.menu_fallback_for == Some(IndexMenu::Sort))
                && s.app.active_session.is_some(),
        }
    } else {
        MenuOpenState::Closed
    };

    let filter_select = render_filter_select(
        root_id,
        active_filter,
        page_data.filter_counts,
        filter_menu_state,
        &t,
        k,
    );
    let sort_select = render_sort_select(
        root_id,
        scope,
        active_filter,
        active_sort,
        sort_menu_state,
        &t,
        k,
    );

    let range_text = if page_data.total > 0 {
        format!(
            "{}–{} of {}",
            page_data.start_idx + 1,
            page_data.end_idx,
            page_data.total
        )
    } else {
        "0 results".to_string()
    };

    let controls_bar = col()
        .key("family-controls-bar")
        .w_full()
        .min_w(0.0)
        .px(20.0)
        .py(10.0)
        .gap(8.0)
        .fill(t.pane)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(
            row()
                .key("family-search-wrap")
                .w_full()
                .min_w(0.0)
                .child(search_input.build(k).key("family-search-input")),
        )
        .child(
            row()
                .key("family-selects-row")
                .w_full()
                .min_w(0.0)
                .flex_wrap()
                .gap(8.0)
                .items_center()
                .child(filter_select)
                .child(sort_select)
                .child(
                    el().key("family-range-status")
                        .role("status")
                        .px(4.0)
                        .child(text(range_text).font(k.ty.small).color(t.muted)),
                ),
        );

    // Scrollable paginated list
    let list_key = format!(
        "family-list-scroll-{}-{}-{}-{}",
        scope.slug(),
        active_filter.as_str(),
        active_sort.as_str(),
        page_data.page
    );
    let mut list_col = col()
        .key(list_key)
        .grow(1.0)
        .w_full()
        .min_w(0.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .padding(20.0)
        .gap(8.0);

    if page_data.rows.is_empty() {
        let empty_msg = if searching {
            "No sessions match this view. Message text isn’t searched."
        } else {
            "No sessions match this view."
        };
        list_col = list_col.child(
            col()
                .key("family-empty-card")
                .w_full()
                .min_w(0.0)
                .padding(24.0)
                .center()
                .radius(t.r_card)
                .fill(t.card)
                .border(1.0, t.hair)
                .child(text(empty_msg).font(k.ty.ui).color(t.muted).flow()),
        );
    } else {
        let home = s.app.server_meta.home.as_deref();
        for sess in &page_data.rows {
            list_col = list_col.child(render_index_row(
                s, sess, &family, &priority, now_ms, tz, home, &t, k,
            ));
        }
    }

    // Pagination footer
    let can_prev = page_data.page > 0;
    let can_next = page_data.page + 1 < page_data.total_pages;
    let cur_page = page_data.page;

    let prev_btn = sheet_button(
        row()
            .key("family-page-prev")
            .h(28.0)
            .px(10.0)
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
            .child(
                icons::svg(&icons::ARROW_LEFT, 12.0, if can_prev { t.text } else { t.faint })
                    .a11y_hidden(),
            )
            .child(
                text("Prev")
                    .font(k.ty.small_medium)
                    .color(if can_prev { t.text } else { t.faint }),
            ),
        "Prev",
        !can_prev,
        k,
        move |st: &mut DesktopState| {
            if can_prev {
                let idx = session_index_mut(st);
                idx.open_menu = None;
                idx.menu_fallback_for = None;
                set_board_state(st, root_id, active_filter, cur_page - 1);
            }
        },
    );

    let next_btn = sheet_button(
        row()
            .key("family-page-next")
            .h(28.0)
            .px(10.0)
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
            .child(
                text("Next")
                    .font(k.ty.small_medium)
                    .color(if can_next { t.text } else { t.faint }),
            )
            .child(
                icons::svg(&icons::ARROW_RIGHT, 12.0, if can_next { t.text } else { t.faint })
                    .a11y_hidden(),
            ),
        "Next",
        !can_next,
        k,
        move |st: &mut DesktopState| {
            if can_next {
                let idx = session_index_mut(st);
                idx.open_menu = None;
                idx.menu_fallback_for = None;
                set_board_state(st, root_id, active_filter, cur_page + 1);
            }
        },
    );

    let pager = row()
        .key("family-pager")
        .w_full()
        .min_w(0.0)
        .h(46.0)
        .px(20.0)
        .gap(10.0)
        .items_center()
        .fill(t.well)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
        .child(
            text(if page_data.total == 0 {
                "0 results".to_string()
            } else {
                format!(
                    "Showing {}–{} of {}",
                    page_data.start_idx + 1,
                    page_data.end_idx,
                    page_data.total
                )
            })
            .font(k.ty.small)
            .color(t.muted)
            .truncate(),
        )
        .child(el().key("family-pager-spacer").grow(1.0))
        .child(prev_btn)
        .child(
            text(format!(
                "Page {} of {}",
                page_data.page + 1,
                page_data.total_pages
            ))
            .key("family-page-label")
            .font(TextStyle::new(11.0, 540.0).mono().lh(14.0))
            .color(t.muted),
        )
        .child(next_btn);

    col()
        .key(format!("workspace-board-family-{root_id}"))
        .grow(1.0)
        .w_full()
        .min_w(0.0)
        .min_h(0.0)
        .child(header)
        .child(scope_row)
        .child(controls_bar)
        .child(list_col.pocket_scroll_bar(k))
        .child(pager)
}

fn render_filter_select(
    root_id: ConversationId,
    active_filter: IndexFilter,
    counts: pp_state::family::IndexFilterCounts,
    menu_state: MenuOpenState,
    t: &PocketTokens,
    k: &Kit,
) -> El {
    let open = matches!(menu_state, MenuOpenState::Open { .. });
    let trigger_text = format!("Filter: {}", active_filter.label());
    let trigger = sheet_button(
        row()
            .key("family-filter-select")
            .h(28.0)
            .px(10.0)
            .gap(6.0)
            .items_center()
            .radius(t.r_control)
            .fill(if open { t.card_raised } else { t.well })
            .border(1.0, if open { t.hair_strong } else { t.hair })
            .hover_fill(t.card_raised)
            .help("Filter sessions")
            .child(
                text(trigger_text.clone())
                    .font(k.ty.small_medium)
                    .color(t.text),
            )
            .child(icons::svg(&icons::CHEVRON_DOWN, 11.5, t.muted).a11y_hidden()),
        trigger_text,
        false,
        k,
        |st: &mut DesktopState| {
            let had_focus = st.workspace_had_focus;
            let idx = session_index_mut(st);
            if idx.open_menu == Some(IndexMenu::Filter) {
                idx.open_menu = None;
                idx.menu_fallback_for = None;
            } else {
                idx.open_menu = Some(IndexMenu::Filter);
                idx.menu_fallback_for = (!had_focus).then_some(IndexMenu::Filter);
            }
        },
    );

    let mut wrap = row()
        .key("family-filter-select-wrap")
        .items_center()
        .child(trigger);

    if let MenuOpenState::Open {
        fallback_to_composer,
    } = menu_state
    {
        let mut menu = col()
            .key("family-filter-menu")
            .anchored("family-filter-select", Side::Bottom, Align::Start, 6.0)
            .raise()
            .modal(true, |st: &mut DesktopState| {
                let idx = session_index_mut(st);
                idx.open_menu = None;
                idx.menu_fallback_for = None;
            })
            .on_focus_within_change(|st: &mut DesktopState, within: bool, _tx: &mut Tx| {
                if within {
                    if !st.workspace_had_focus {
                        session_index_mut(st).menu_fallback_for = Some(IndexMenu::Filter);
                    }
                } else if let Some(idx) = st.session_index.as_deref_mut()
                    && idx.menu_fallback_for == Some(IndexMenu::Filter)
                {
                    idx.menu_fallback_for = None;
                }
            })
            .role("menu")
            .label("Filter sessions")
            .w(210.0)
            .padding(5.0)
            .gap(2.0)
            .radius(t.r_card)
            .fill(t.panel)
            .border(1.0, t.hair_strong)
            .shadow(
                8.0,
                24.0,
                Color::BLACK.alpha(if t.is_light { 0.14 } else { 0.44 }),
            );
        // X-204: match the T-74 overlay rule on the Session Index filter menu's own modal root.
        if fallback_to_composer {
            menu = menu.focus_return(super::super::COMPOSER_FOCUS);
        }

        for &opt in IndexFilter::ALL {
            let is_active = opt == active_filter;
            let count = counts.for_filter(opt);
            let mut item_body = row()
                .key(format!("family-filter-opt-{}", opt.as_str()))
                .w_full()
                .min_w(0.0)
                .min_h(24.0)
                .items_center()
                .gap(8.0)
                .px(9.0)
                .py(6.0)
                .radius(t.r_row)
                .fill(if is_active {
                    t.brand_soft
                } else {
                    Color::TRANSPARENT
                })
                .hover_fill(if is_active {
                    t.brand_soft
                } else {
                    t.card_raised
                })
                .child(
                    text(opt.label())
                        .font(if is_active {
                            k.ty.small_medium
                        } else {
                            k.ty.small
                        })
                        .color(if is_active { t.brand } else { t.text })
                        .grow(1.0)
                        .truncate(),
                )
                .child(
                    text(count.to_string())
                        .font(TextStyle::new(10.0, 540.0).mono().lh(12.0))
                        .color(if is_active { t.brand } else { t.faint }),
                );
            if is_active {
                item_body = item_body.child(
                    icons::svg(&icons::CHECK, 12.5, t.brand)
                        .key(format!("family-filter-check-{}", opt.as_str()))
                        .a11y_hidden(),
                );
            }

            menu = menu.child(sheet_toggle(
                item_body,
                format!("{} {count}", opt.label()),
                None,
                is_active,
                k,
                move |st: &mut DesktopState| {
                    let idx = session_index_mut(st);
                    idx.open_menu = None;
                    idx.menu_fallback_for = None;
                    set_board_state(st, root_id, opt, 0);
                },
            ));
        }

        wrap = wrap.child(crate::ui::motion::menu(menu, -5.0));
    }

    wrap
}

fn render_sort_select(
    root_id: ConversationId,
    scope: IndexScope,
    active_filter: IndexFilter,
    active_sort: IndexSort,
    menu_state: MenuOpenState,
    t: &PocketTokens,
    k: &Kit,
) -> El {
    let open = matches!(menu_state, MenuOpenState::Open { .. });
    let trigger_text = format!("Sort: {}", active_sort.label());
    let trigger = sheet_button(
        row()
            .key("family-sort-select")
            .h(28.0)
            .px(10.0)
            .gap(6.0)
            .items_center()
            .radius(t.r_control)
            .fill(if open { t.card_raised } else { t.well })
            .border(1.0, if open { t.hair_strong } else { t.hair })
            .hover_fill(t.card_raised)
            .help("Order sessions")
            .child(
                text(trigger_text.clone())
                    .font(k.ty.small_medium)
                    .color(t.text),
            )
            .child(icons::svg(&icons::CHEVRON_DOWN, 11.5, t.muted).a11y_hidden()),
        trigger_text,
        false,
        k,
        |st: &mut DesktopState| {
            let had_focus = st.workspace_had_focus;
            let idx = session_index_mut(st);
            if idx.open_menu == Some(IndexMenu::Sort) {
                idx.open_menu = None;
                idx.menu_fallback_for = None;
            } else {
                idx.open_menu = Some(IndexMenu::Sort);
                idx.menu_fallback_for = (!had_focus).then_some(IndexMenu::Sort);
            }
        },
    );

    let mut wrap = row()
        .key("family-sort-select-wrap")
        .items_center()
        .child(trigger);

    if let MenuOpenState::Open {
        fallback_to_composer,
    } = menu_state
    {
        let mut menu = col()
            .key("family-sort-menu")
            .anchored("family-sort-select", Side::Bottom, Align::Start, 6.0)
            .raise()
            .modal(true, |st: &mut DesktopState| {
                let idx = session_index_mut(st);
                idx.open_menu = None;
                idx.menu_fallback_for = None;
            })
            .on_focus_within_change(|st: &mut DesktopState, within: bool, _tx: &mut Tx| {
                if within {
                    if !st.workspace_had_focus {
                        session_index_mut(st).menu_fallback_for = Some(IndexMenu::Sort);
                    }
                } else if let Some(idx) = st.session_index.as_deref_mut()
                    && idx.menu_fallback_for == Some(IndexMenu::Sort)
                {
                    idx.menu_fallback_for = None;
                }
            })
            .role("menu")
            .label("Order sessions")
            .w(188.0)
            .padding(5.0)
            .gap(2.0)
            .radius(t.r_card)
            .fill(t.panel)
            .border(1.0, t.hair_strong)
            .shadow(
                8.0,
                24.0,
                Color::BLACK.alpha(if t.is_light { 0.14 } else { 0.44 }),
            );
        // X-204: match the T-74 overlay rule on the Session Index sort menu's own modal root.
        if fallback_to_composer {
            menu = menu.focus_return(super::super::COMPOSER_FOCUS);
        }

        for &opt in IndexSort::available_for(scope) {
            let is_active = opt == active_sort;
            let mut item_body = row()
                .key(format!("family-sort-opt-{}", opt.as_str()))
                .w_full()
                .min_w(0.0)
                .min_h(24.0)
                .items_center()
                .gap(8.0)
                .px(9.0)
                .py(6.0)
                .radius(t.r_row)
                .fill(if is_active {
                    t.brand_soft
                } else {
                    Color::TRANSPARENT
                })
                .hover_fill(if is_active {
                    t.brand_soft
                } else {
                    t.card_raised
                })
                .child(
                    text(opt.label())
                        .font(if is_active {
                            k.ty.small_medium
                        } else {
                            k.ty.small
                        })
                        .color(if is_active { t.brand } else { t.text })
                        .grow(1.0)
                        .truncate(),
                );
            if is_active {
                item_body = item_body.child(
                    icons::svg(&icons::CHECK, 12.5, t.brand)
                        .key(format!("family-sort-check-{}", opt.as_str()))
                        .a11y_hidden(),
                );
            }

            menu = menu.child(sheet_toggle(
                item_body,
                opt.label(),
                None,
                is_active,
                k,
                move |st: &mut DesktopState| {
                    let idx = session_index_mut(st);
                    idx.sort = Some(opt);
                    idx.open_menu = None;
                    idx.menu_fallback_for = None;
                    set_board_state(st, root_id, active_filter, 0);
                },
            ));
        }

        wrap = wrap.child(crate::ui::motion::menu(menu, -5.0));
    }

    wrap
}

#[allow(clippy::too_many_arguments)]
fn render_index_row(
    s: &DesktopState,
    sess: &SessionListItem,
    family: &FamilyIndex,
    priority: &Priority<'_>,
    now_ms: u64,
    tz: &TzData,
    home: Option<&str>,
    t: &PocketTokens,
    k: &Kit,
) -> El {
    let cid = sess.id;
    let is_pinned = s.app.pinned_sessions.contains(&cid);
    let folder_color = color_u32(folder_color_hex(&sess.cwd));
    let dot_el = if sess.approval.is_some() || sess.waiting {
        el().size(8.0, 8.0).radius(t.r_pill).fill(t.warn)
    } else if priority.need_of(sess).is_some() {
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
    }
    .key(format!("family-item-dot-{cid}"));

    let crumb = family.breadcrumb(cid);
    let subtitle = if !crumb.is_empty() {
        crumb
    } else if !sess.cwd.is_empty() {
        short_path(&sess.cwd, home)
    } else {
        String::new()
    };

    let age = if now_ms > 0 && sess.updated_at > 0 {
        relative_age(sess.updated_at, now_ms)
    } else {
        String::new()
    };
    let bucket_label = if now_ms > 0 && sess.updated_at > 0 {
        Some(local_date_bucket(sess.updated_at, now_ms, tz).label())
    } else {
        None
    };

    let mut title_line = row()
        .key(format!("family-item-title-row-{cid}"))
        .w_full()
        .min_w(0.0)
        .gap(6.0)
        .items_center()
        .child(
            text(sess.display_title())
                .key(format!("family-item-title-{cid}"))
                .font(k.ty.ui_medium)
                .color(if sess.is_archived() { t.muted } else { t.text })
                .grow(1.0)
                .min_w(0.0)
                .truncate(),
        );
    if is_pinned {
        title_line = title_line.child(
            row()
                .key(format!("family-item-pin-{cid}"))
                .px(6.0)
                .py(1.5)
                .gap(3.0)
                .items_center()
                .radius(t.r_pill)
                .fill(t.brand_soft)
                .child(icons::svg(&icons::PIN, 10.0, t.brand).a11y_hidden())
                .child(
                    text("Pinned")
                        .font(TextStyle::new(10.0, 560.0).lh(12.0))
                        .color(t.brand),
                ),
        );
    }

    let mut row_name_parts: Vec<String> = vec![sess.display_title().to_string()];
    if is_pinned {
        row_name_parts.push("Pinned".to_string());
    }
    if !subtitle.is_empty() {
        row_name_parts.push(subtitle.clone());
    }
    if let Some(model) = sess.model.as_deref().filter(|m| !m.is_empty()) {
        row_name_parts.push(model.to_string());
    }
    if !age.is_empty() {
        row_name_parts.push(age.clone());
    }
    let row_label = row_name_parts.join(" ");

    let mut text_col = col()
        .key(format!("family-item-text-{cid}"))
        .fluid()
        .grow(1.0)
        .gap(2.0)
        .child(title_line);
    if !subtitle.is_empty() {
        text_col = text_col.child(
            text(subtitle)
                .key(format!("family-item-sub-{cid}"))
                .font(k.ty.small)
                .color(t.faint)
                .truncate(),
        );
    }

    let mut item_row = row()
        .key(format!("family-item-{cid}"))
        .w_full()
        .min_w(0.0)
        .min_h(24.0)
        .px(13.0)
        .py(9.0)
        .gap(10.0)
        .items_center()
        .radius(t.r_card)
        .fill(t.card)
        .border(1.0, t.hair)
        .hover_fill(t.card_raised)
        .child(dot_el)
        .child(text_col);

    if let Some(model) = sess.model.as_deref().filter(|m| !m.is_empty()) {
        item_row = item_row.child(
            el().key(format!("family-item-model-{cid}"))
                .max_w(160.0)
                .child(model_badge(model.to_string(), false, t)),
        );
    }
    if !age.is_empty() {
        let mut age_el = text(age.clone())
            .key(format!("family-item-age-{cid}"))
            .font(TextStyle::new(10.5, 500.0).mono().lh(13.0))
            .color(t.faint);
        if let Some(blabel) = bucket_label {
            age_el = age_el.help(format!("{blabel} · {age}"));
        }
        item_row = item_row.child(age_el);
    }
    item_row = item_row.child(
        icons::svg(&icons::CHEVRON_RIGHT, 13.0, t.muted)
            .key(format!("family-item-chev-{cid}"))
            .a11y_hidden(),
    );

    sheet_button(item_row, row_label, false, k, move |st: &mut DesktopState| {
        reset_session_index(st);
        st.switch_to_session(cid);
    })
}

#[cfg(test)]
mod tests {
    use pp_protocol::types::{LinkRef, SessionApprovalBrief, SessionListItem};
    use pp_state::family::{IndexFilter, IndexScope, IndexSort, LocalDateBucket};
    use rune::{Env, Runtime};

    use super::{MS_PER_DAY, local_date_bucket, local_today_start_ms, session_index_mut};
    use crate::app_state::{DesktopState, WorkspaceBoard};
    use crate::text_flow::check::{assert_no_horizontal_overflow, rect_of};
    use crate::worker::cmd_schedules::{TzData, zoned_to_unix_ms};

    fn run(st: DesktopState, viewport: (f32, f32)) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(st, crate::ui::render_root, viewport, Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }
        rt
    }

    fn settle(rt: &mut Runtime<DesktopState>, from: f64) {
        for step in 1..=4 {
            rt.frame(from + step as f64 * 0.25);
        }
    }

    fn click_key(rt: &mut Runtime<DesktopState>, key: &str, clock: f64) {
        let r = rect_of(rt, key);
        assert!(
            r[2] > 0.0 && r[3] > 0.0,
            "`{key}` must have non-zero rect: {r:?}"
        );
        rt.click(key);
        settle(rt, clock);
    }

    fn item_keys(rt: &Runtime<DesktopState>) -> Vec<String> {
        rt.elements()
            .iter()
            .filter(|e| !e.exiting)
            .filter_map(|e| e.key.as_ref())
            .filter(|k| k.starts_with("family-item-") && k["family-item-".len()..].chars().all(|c| c.is_ascii_digit()))
            .cloned()
            .collect()
    }

    fn has_text(rt: &Runtime<DesktopState>, needle: &str) -> bool {
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.text.as_deref().is_some_and(|t| t.contains(needle)))
    }

    fn make_session(id: u64, title: &str, updated_at: u64, parent: Option<u64>) -> SessionListItem {
        SessionListItem {
            id,
            title: Some(title.into()),
            cwd: "/home/user/Development/pi-pocket".into(),
            updated_at,
            linked_from: parent.map(|pid| LinkRef { id: pid }),
            ..SessionListItem::default()
        }
    }

    #[test]
    fn b326g_st20_buckets_use_local_midnight() {
        // Fixed zone UTC-6 (e.g. America/Chicago standard time).
        let tz_west = TzData::from_fixed_offset(-6 * 3600);
        // 2026-12-18 02:00:00 UTC == 2026-12-17 20:00:00 local (still Dec 17 locally!).
        let now_ms = zoned_to_unix_ms(2026, 12, 17, 20, 0, &tz_west).expect("valid local time");
        let expected_midnight =
            zoned_to_unix_ms(2026, 12, 17, 0, 0, &tz_west).expect("valid local midnight");
        assert_eq!(local_today_start_ms(now_ms, &tz_west), expected_midnight);

        // 2026-12-17 23:00:00 UTC == 2026-12-17 17:00:00 local:
        // UTC day_bucket would wrongly call this Yesterday (Dec 17 vs Dec 18 UTC),
        // while local midnight puts it in Today.
        let five_pm_local =
            zoned_to_unix_ms(2026, 12, 17, 17, 0, &tz_west).expect("5 PM local Dec 17");
        assert_eq!(
            local_date_bucket(five_pm_local, now_ms, &tz_west),
            LocalDateBucket::Today
        );

        // 2026-12-17 05:30:00 UTC == 2026-12-16 23:30:00 local -> Yesterday.
        let late_yesterday =
            zoned_to_unix_ms(2026, 12, 16, 23, 30, &tz_west).expect("11:30 PM local Dec 16");
        assert_eq!(
            local_date_bucket(late_yesterday, now_ms, &tz_west),
            LocalDateBucket::Yesterday
        );

        // All 5 web buckets from local midnight:
        assert_eq!(
            local_date_bucket(expected_midnight - 3 * MS_PER_DAY, now_ms, &tz_west),
            LocalDateBucket::ThisWeek
        );
        assert_eq!(
            local_date_bucket(expected_midnight - 6 * MS_PER_DAY, now_ms, &tz_west),
            LocalDateBucket::ThisWeek
        );
        assert_eq!(
            local_date_bucket(expected_midnight - 7 * MS_PER_DAY, now_ms, &tz_west),
            LocalDateBucket::ThisMonth
        );
        assert_eq!(
            local_date_bucket(expected_midnight - 29 * MS_PER_DAY, now_ms, &tz_west),
            LocalDateBucket::ThisMonth
        );
        assert_eq!(
            local_date_bucket(expected_midnight - 30 * MS_PER_DAY, now_ms, &tz_west),
            LocalDateBucket::Earlier
        );

        // Also check a positive offset UTC+9 (e.g. Asia/Tokyo):
        // 2026-12-17 16:00:00 UTC == 2026-12-18 01:00:00 JST (already Dec 18 locally).
        let tz_east = TzData::from_fixed_offset(9 * 3600);
        let jst_1am = zoned_to_unix_ms(2026, 12, 18, 1, 0, &tz_east).expect("1 AM JST");
        let jst_11pm_prev =
            zoned_to_unix_ms(2026, 12, 17, 23, 0, &tz_east).expect("11 PM JST prev day");
        // Both are on Dec 17 in UTC (16:00 and 14:00 UTC), so UTC would call both Today,
        // while JST midnight separates them into Today vs Yesterday.
        assert_eq!(
            local_date_bucket(jst_11pm_prev, jst_1am, &tz_east),
            LocalDateBucket::Yesterday
        );
    }

    fn make_scopes_state() -> DesktopState {
        let mut st = DesktopState::new_with_demo(None, None, true);
        session_index_mut(&mut st).test_tz = Some(TzData::from_fixed_offset(-6 * 3600));
        st.app.sessions = vec![
            make_session(
                1,
                "Alpha long session title that keeps going without breaking layout anywhere in the index header or list",
                1_700_000_001_000,
                None,
            ),
            {
                let mut s = make_session(2, "Beta pinned session", 1_700_000_002_000, Some(1));
                s.model = Some("claude-sonnet-4-6".into());
                s
            },
            {
                let mut s = make_session(3, "Gamma working session", 1_700_000_003_000, Some(1));
                s.busy = true;
                s
            },
            {
                let mut s = make_session(4, "Delta needs approval", 1_700_000_004_000, None);
                s.waiting = true;
                s.approval = Some(SessionApprovalBrief {
                    id: "ap-1".into(),
                    conversation_id: 4,
                    tool: "bash".into(),
                    subject: "cargo test".into(),
                    reason: "check".into(),
                    requested_by: None,
                    form: None,
                    at: 100,
                    count: 1,
                });
                s
            },
            {
                let mut s = make_session(5, "Epsilon pinned oldest", 1_700_000_000_500, None);
                s.cwd = "/home/user/Development/pi-pocket-desktop-polish/crates/pp-desktop/src/ui/boards/very-long-directory-segment-without-spaces".into();
                s
            },
        ];
        st.app.pinned_sessions.clear();
        st.app.pin_session(2);
        st.app.pin_session(5);
        st
    }

    #[test]
    fn b326g_p004_ui_filter_pinned_sort_oldest_and_scopes() {
        // Start in All scope, Not archived filter, Newest first.
        let mut st = make_scopes_state();
        session_index_mut(&mut st).set_scope(IndexScope::All, 0);
        st.workspace_board = Some(WorkspaceBoard::Family {
            root_id: 0,
            filter: IndexFilter::All.as_str().into(),
            page: 0,
        });
        let mut rt = run(st, (1440.0, 900.0));
        assert!(has_text(&rt, "Find any session"));
        assert!(has_text(&rt, "Filter: Not archived"));
        assert!(has_text(&rt, "Sort: Newest first"));
        assert_eq!(
            item_keys(&rt),
            vec![
                "family-item-4",
                "family-item-3",
                "family-item-2",
                "family-item-1",
                "family-item-5",
            ]
        );
        assert_no_horizontal_overflow(&rt, "workspace-board-family-0", "session-index-all-1440");

        // 1. Open Filter select and click Pinned -> only pinned sessions (2, 5), newest first.
        click_key(&mut rt, "family-filter-select", 5.0);
        click_key(&mut rt, "family-filter-opt-pinned", 7.0);
        assert_eq!(item_keys(&rt), vec!["family-item-2", "family-item-5"]);
        assert!(has_text(&rt, "Filter: Pinned"));
        assert!(has_text(&rt, "1–2 of 2"));

        // 2. Open Sort select and click Oldest first -> reverses to (5, 2).
        click_key(&mut rt, "family-sort-select", 10.0);
        click_key(&mut rt, "family-sort-opt-old", 12.0);
        assert_eq!(item_keys(&rt), vec!["family-item-5", "family-item-2"]);
        assert!(has_text(&rt, "Sort: Oldest first"));

        // 3. Reset filter back to Not archived and click Work scope ("Pinned & working").
        click_key(&mut rt, "family-filter-select", 15.0);
        click_key(&mut rt, "family-filter-opt-all", 17.0);
        click_key(&mut rt, "family-scope-work", 20.0);
        assert_eq!(
            item_keys(&rt),
            vec!["family-item-3", "family-item-2", "family-item-5"]
        );
        assert!(has_text(&rt, "Pinned & working"));

        // 4. Click Attention scope -> defaults to Priority order and shows waiting session (4).
        click_key(&mut rt, "family-scope-attention", 25.0);
        assert_eq!(item_keys(&rt), vec!["family-item-4"]);
        assert!(has_text(&rt, "Needs attention"));
        assert!(has_text(&rt, "Sort: Priority order"));

        // Narrow viewport layout check with long titles & paths.
        let mut st_narrow = make_scopes_state();
        session_index_mut(&mut st_narrow).set_scope(IndexScope::All, 0);
        session_index_mut(&mut st_narrow).sort = Some(IndexSort::Oldest);
        st_narrow.workspace_board = Some(WorkspaceBoard::Family {
            root_id: 0,
            filter: IndexFilter::All.as_str().into(),
            page: 0,
        });
        let rt_narrow = run(st_narrow, (960.0, 720.0));
        assert_no_horizontal_overflow(
            &rt_narrow,
            "workspace-board-family-0",
            "session-index-oldest-960",
        );
    }

    #[test]
    fn b326g_p004_ui_pagination_12_per_page_and_select_menus() {
        let mut st = DesktopState::new_with_demo(None, None, true);
        session_index_mut(&mut st).test_tz = Some(TzData::from_fixed_offset(0));
        st.app.sessions = (1..=15u64)
            .map(|i| make_session(i, &format!("Session #{i}"), 1_700_000_000_000 + i * 1_000, None))
            .collect();
        session_index_mut(&mut st).set_scope(IndexScope::All, 0);
        st.workspace_board = Some(WorkspaceBoard::Family {
            root_id: 0,
            filter: IndexFilter::All.as_str().into(),
            page: 0,
        });

        let mut rt = run(st, (1280.0, 800.0));
        assert_eq!(item_keys(&rt).len(), 12, "page 1 shows web PAGE_SIZE = 12 rows");
        assert!(has_text(&rt, "1–12 of 15"));
        assert!(has_text(&rt, "Page 1 of 2"));
        assert_no_horizontal_overflow(&rt, "workspace-board-family-0", "session-index-page1-1280");

        // Click Next -> Page 2 shows the remaining 3 rows.
        click_key(&mut rt, "family-page-next", 5.0);
        assert_eq!(
            item_keys(&rt),
            vec!["family-item-3", "family-item-2", "family-item-1"]
        );
        assert!(has_text(&rt, "13–15 of 15"));
        assert!(has_text(&rt, "Page 2 of 2"));

        // Click Prev -> back to Page 1.
        click_key(&mut rt, "family-page-prev", 10.0);
        assert_eq!(item_keys(&rt).len(), 12);
        assert!(has_text(&rt, "Page 1 of 2"));

        // Click Filter select -> all 5 web options render.
        click_key(&mut rt, "family-filter-select", 15.0);
        for opt in ["all", "attention", "working", "pinned", "archived"] {
            let key = format!("family-filter-opt-{opt}");
            assert!(
                rt.elements()
                    .iter()
                    .any(|e| !e.exiting && e.key.as_deref() == Some(&key)),
                "missing filter option {key}"
            );
        }

        // Verify T-46 button controls exist with stable keys.
        for ctrl in [
            "family-back",
            "family-close",
            "family-filter-select",
            "family-sort-select",
            "family-page-prev",
            "family-page-next",
        ] {
            assert!(
                rt.elements()
                    .iter()
                    .any(|e| !e.exiting && e.key.as_deref() == Some(ctrl)),
                "missing control {ctrl}"
            );
        }

        // Select an option to close the modal Filter menu, then open Sort select.
        click_key(&mut rt, "family-filter-opt-all", 18.0);
        click_key(&mut rt, "family-sort-select", 22.0);
        for opt in ["new", "old"] {
            let key = format!("family-sort-opt-{opt}");
            assert!(
                rt.elements()
                    .iter()
                    .any(|e| !e.exiting && e.key.as_deref() == Some(&key)),
                "missing sort option {key}"
            );
        }
    }

    // -----------------------------------------------------------------------
    // T-92: X-213 (no `.wrap()` debug warnings) & X-204 (T-74 modal fallback)
    // -----------------------------------------------------------------------

    const T92_CHILD_ENV: &str = "PPD_T92_X213_CHILD";
    const T92_CHILD_DONE: &str = "t92-x213-done";

    fn live_el(rt: &Runtime<DesktopState>, key: &str) -> bool {
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.key.as_deref() == Some(key))
    }

    fn type_letters_in(rt: &mut Runtime<DesktopState>, clock: &mut f64) -> &'static str {
        const TYPED: &str = "abc";
        let before_search = rt.state.sidebar_search_edit.text.clone();
        rt.key(rune::KeyEvent {
            key: rune::Key::Text(TYPED.into()),
            mods: rune::Mods::NONE,
        });
        *clock += 0.25;
        rt.frame(*clock);
        *clock += 0.25;
        rt.frame(*clock);
        if rt.state.composer_edit.text.contains(TYPED) {
            "composer"
        } else if rt.state.sidebar_search_edit.text != before_search {
            "sidebar search"
        } else {
            "nowhere"
        }
    }

    #[inline(never)]
    fn chat_index_runtime() -> (Runtime<DesktopState>, f64) {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        assert!(
            st.app.active_session.is_some(),
            "chat scene must have an active session"
        );
        session_index_mut(&mut st).test_tz = Some(TzData::from_fixed_offset(-6 * 3600));
        session_index_mut(&mut st).set_scope(IndexScope::All, 0);
        st.workspace_board = Some(WorkspaceBoard::Family {
            root_id: 0,
            filter: IndexFilter::All.as_str().into(),
            page: 0,
        });
        let rt = run(st, (1280.0, 800.0));
        (rt, 2.0)
    }

    #[inline(never)]
    fn run_x213_child_scene() {
        let mut st = make_scopes_state();
        session_index_mut(&mut st).set_scope(IndexScope::All, 0);
        st.workspace_board = Some(WorkspaceBoard::Family {
            root_id: 0,
            filter: IndexFilter::All.as_str().into(),
            page: 0,
        });
        let mut rt = run(st, (800.0, 600.0));
        assert_no_horizontal_overflow(&rt, "workspace-board-family-0", "session-index-x213-800");
        click_key(&mut rt, "family-filter-select", 4.0);
        click_key(&mut rt, "family-filter-opt-all", 6.0);
        click_key(&mut rt, "family-sort-select", 8.0);
        click_key(&mut rt, "family-sort-opt-new", 10.0);
    }

    #[test]
    fn t92_x213_session_index_child() {
        if std::env::var(T92_CHILD_ENV).as_deref() != Ok("1") {
            return;
        }
        run_x213_child_scene();
        eprintln!("{T92_CHILD_DONE}");
    }

    #[test]
    fn t92_x213_session_index_prints_no_wrap_warning() {
        let child = concat!(module_path!(), "::t92_x213_session_index_child");
        let child = child.split_once("::").map_or(child, |(_, rest)| rest);
        let exe = std::env::current_exe().expect("test binary path");
        let out = std::process::Command::new(exe)
            .args(["--exact", child, "--nocapture", "--test-threads=1"])
            .env(T92_CHILD_ENV, "1")
            .env_remove("RUNE_PERF_WARN")
            .output()
            .expect("spawn child test");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            out.status.success(),
            "X-213 child failed ({}):\n{stderr}",
            out.status
        );
        assert!(
            stderr.lines().any(|l| l.trim() == T92_CHILD_DONE),
            "X-213 child did not finish:\n{stderr}"
        );

        let wrap_warnings: Vec<&str> = stderr
            .lines()
            .filter(|l| {
                l.starts_with("rune: ")
                    && (l.contains("was ignored because this element has no text")
                        || l.contains(".wrap()"))
            })
            .collect();
        assert!(
            wrap_warnings.is_empty(),
            "X-213: Session Index printed {} Rune `.wrap()` warning(s):\n{}",
            wrap_warnings.len(),
            wrap_warnings.join("\n")
        );
    }

    #[inline(never)]
    fn assert_index_menu_without_focus_returns_to_composer(
        menu: super::IndexMenu,
        menu_key: &str,
    ) {
        let (mut rt, mut clock) = chat_index_runtime();
        rt.update(|_, tx| tx.blur());
        settle(&mut rt, clock);
        clock += 2.0;
        assert_eq!(
            rt.presented_focus_key(),
            None,
            "X-204: nothing has focus before opening `{menu_key}`"
        );
        assert!(
            !rt.state.workspace_had_focus,
            "X-204: workspace_had_focus must be false after blur"
        );

        // Open the index menu programmatically while nothing has focus, then settle several
        // frames so `render_family_board` rebuilds after focus enters the menu.
        rt.update(move |s, _| {
            session_index_mut(s).open_menu = Some(menu);
        });
        settle(&mut rt, clock);
        clock += 2.0;
        settle(&mut rt, clock);
        clock += 2.0;
        assert!(
            live_el(&rt, menu_key),
            "X-204: `{menu_key}` must be open"
        );

        // Close the Session Index board while the menu is open so the active session's composer
        // mounts as the menu unmounts: T-74 fallback must place focus in the composer.
        rt.update(|s, _| {
            super::reset_session_index(s);
            s.close_workspace_board();
        });
        settle(&mut rt, clock);
        clock += 2.0;
        assert!(
            rt.state.workspace_board.is_none() && !live_el(&rt, menu_key),
            "X-204: `{menu_key}` and the index board must be closed"
        );
        assert!(
            rt.state.composer_edit.focused,
            "X-204: closing `{menu_key}` opened without focus must return focus to the composer; focus = {:?}",
            rt.presented_focus_key()
        );
        assert_eq!(
            type_letters_in(&mut rt, &mut clock),
            "composer",
            "X-204: typing after closing `{menu_key}` must go into the composer"
        );
    }

    #[inline(never)]
    fn assert_index_menu_from_opener_returns_to_opener(trigger_key: &str, menu_key: &str) {
        let (mut rt, mut clock) = chat_index_runtime();

        // Pointer open -> Escape returns focus to the trigger button.
        click_key(&mut rt, trigger_key, clock);
        clock += 2.0;
        assert!(
            live_el(&rt, menu_key),
            "X-204: clicking `{trigger_key}` must open `{menu_key}`"
        );
        rt.key(rune::KeyEvent {
            key: rune::Key::Escape,
            mods: rune::Mods::NONE,
        });
        settle(&mut rt, clock);
        clock += 2.0;
        assert!(
            !live_el(&rt, menu_key),
            "X-204: Escape must close `{menu_key}`"
        );
        assert_eq!(
            rt.presented_focus_key(),
            Some(trigger_key),
            "X-204: Escape must return focus to `{trigger_key}`"
        );

        // Keyboard Return on the trigger -> Escape also returns focus to the trigger button.
        rt.key(rune::KeyEvent {
            key: rune::Key::Enter,
            mods: rune::Mods::NONE,
        });
        settle(&mut rt, clock);
        clock += 2.0;
        assert!(
            live_el(&rt, menu_key),
            "X-204: Return on `{trigger_key}` must open `{menu_key}`"
        );
        rt.key(rune::KeyEvent {
            key: rune::Key::Escape,
            mods: rune::Mods::NONE,
        });
        settle(&mut rt, clock);
        clock += 2.0;
        assert!(!live_el(&rt, menu_key));
        assert_eq!(
            rt.presented_focus_key(),
            Some(trigger_key),
            "X-204: Escape after Return must return focus to `{trigger_key}`"
        );
        assert_ne!(
            type_letters_in(&mut rt, &mut clock),
            "sidebar search",
            "X-204: typed text must not fall into sidebar search"
        );
    }

    #[inline(never)]
    fn assert_index_menu_without_focus_escape_stays_off_sidebar_search(
        menu: super::IndexMenu,
        menu_key: &str,
    ) {
        let (mut rt, mut clock) = chat_index_runtime();
        rt.update(|_, tx| tx.blur());
        settle(&mut rt, clock);
        clock += 2.0;
        rt.update(move |s, _| {
            session_index_mut(s).open_menu = Some(menu);
        });
        settle(&mut rt, clock);
        clock += 2.0;
        assert!(live_el(&rt, menu_key));

        rt.key(rune::KeyEvent {
            key: rune::Key::Escape,
            mods: rune::Mods::NONE,
        });
        settle(&mut rt, clock);
        clock += 2.0;
        assert!(!live_el(&rt, menu_key));
        assert_ne!(
            type_letters_in(&mut rt, &mut clock),
            "sidebar search",
            "X-204: Escape on `{menu_key}` must not send typed text into sidebar search"
        );
    }

    #[test]
    fn t92_x204_index_dialog_without_focus_returns_to_composer() {
        assert_index_menu_without_focus_returns_to_composer(
            super::IndexMenu::Filter,
            "family-filter-menu",
        );
        assert_index_menu_without_focus_returns_to_composer(
            super::IndexMenu::Sort,
            "family-sort-menu",
        );
        assert_index_menu_from_opener_returns_to_opener(
            "family-filter-select",
            "family-filter-menu",
        );
        assert_index_menu_from_opener_returns_to_opener(
            "family-sort-select",
            "family-sort-menu",
        );
        assert_index_menu_without_focus_escape_stays_off_sidebar_search(
            super::IndexMenu::Filter,
            "family-filter-menu",
        );
        assert_index_menu_without_focus_escape_stays_off_sidebar_search(
            super::IndexMenu::Sort,
            "family-sort-menu",
        );
    }

    // -----------------------------------------------------------------------
    // T-116: X-253 (`close_workspace_board` resets `session_index`)
    // -----------------------------------------------------------------------

    #[inline(never)]
    fn t116_escape_resets_session_index() {
        let (mut rt, mut clock) = chat_index_runtime();
        rt.update(|s, _| {
            let idx = session_index_mut(s);
            idx.set_scope(IndexScope::Attention, 101);
            idx.sort = Some(IndexSort::Priority);
            idx.search.replace_text("stale-query");
            idx.open_menu = Some(super::IndexMenu::Filter);
        });
        settle(&mut rt, clock);
        clock += 2.0;

        // Global Escape closes the Session Index workspace board (`keys.rs` -> `close_workspace_board`).
        let esc = rune::KeyEvent {
            key: rune::Key::Escape,
            mods: rune::Mods::NONE,
        };
        rt.update(move |s, tx| {
            assert!(
                crate::keys::on_key(s, &esc, tx),
                "X-253: global Escape must close the open Session Index board"
            );
        });
        settle(&mut rt, clock);
        clock += 2.0;

        assert!(
            rt.state.workspace_board.is_none(),
            "X-253: Escape must close the Session Index board"
        );
        let idx = rt
            .state
            .session_index
            .as_deref()
            .expect("session_index exists");
        assert_eq!(idx.scope, None, "X-253: Escape must reset scope");
        assert_eq!(
            idx.origin_root_id, None,
            "X-253: Escape must reset origin_root_id"
        );
        assert_eq!(idx.sort, None, "X-253: Escape must reset sort");
        assert_eq!(idx.open_menu, None, "X-253: Escape must reset open_menu");
        assert!(
            idx.search.text.is_empty(),
            "X-253: Escape must clear search text, got {:?}",
            idx.search.text
        );

        // Re-opening the Session Index starts cleanly with default All scope and empty search.
        rt.update(|s, _| {
            s.open_workspace_board(WorkspaceBoard::Family {
                root_id: 0,
                filter: IndexFilter::All.as_str().into(),
                page: 0,
            });
        });
        settle(&mut rt, clock);
        let idx_reopened = rt
            .state
            .session_index
            .as_deref()
            .expect("session_index exists");
        assert_eq!(
            idx_reopened.effective_scope(0),
            IndexScope::All,
            "X-253: next visit must start on All scope"
        );
        assert!(!live_el(&rt, "family-filter-menu"), "X-253: filter menu must stay closed");
    }

    #[inline(never)]
    fn t116_sidebar_switch_resets_session_index() {
        let (mut rt, mut clock) = chat_index_runtime();
        let target_id = rt
            .state
            .app
            .sessions
            .first()
            .expect("demo has a session")
            .id;
        rt.update(|s, _| {
            let idx = session_index_mut(s);
            idx.set_scope(IndexScope::Work, 101);
            idx.search.replace_text("leftover");
            idx.open_menu = Some(super::IndexMenu::Sort);
        });
        settle(&mut rt, clock);
        clock += 2.0;

        rt.update(move |s, _| {
            s.select_session(target_id);
        });
        settle(&mut rt, clock);

        assert!(
            rt.state.workspace_board.is_none(),
            "X-253: switching sessions must close the Session Index board"
        );
        let idx = rt
            .state
            .session_index
            .as_deref()
            .expect("session_index exists");
        assert_eq!(idx.scope, None, "X-253: sidebar switch must reset scope");
        assert_eq!(
            idx.origin_root_id, None,
            "X-253: sidebar switch must reset origin_root_id"
        );
        assert_eq!(idx.sort, None, "X-253: sidebar switch must reset sort");
        assert_eq!(
            idx.open_menu, None,
            "X-253: sidebar switch must reset open_menu"
        );
        assert!(
            idx.search.text.is_empty(),
            "X-253: sidebar switch must clear search text"
        );
    }

    #[test]
    fn t116_x253_index_resets_after_escape() {
        t116_escape_resets_session_index();
        t116_sidebar_switch_resets_session_index();
    }
}

#[cfg(test)]
mod a11y11_tests {
    use pp_state::ConnectionStatus;
    use pp_state::family::IndexScope;
    use rune::{A11yAuditRule, Color, Env, Key, KeyEvent, Mods, PaintCommand, Runtime};

    use super::{IndexMenu, session_index_mut};
    use crate::app_state::{DesktopState, WorkspaceBoard};
    use crate::text_flow::check::{assert_no_horizontal_overflow, rect_of};
    use crate::theme_kit::build_kit_cached_for_state;
    use crate::ui::a11y_budget_tests::{View, measure_prefixes};

    const WIDE: (f32, f32) = (1280.0, 800.0);
    const SMALL: (f32, f32) = (800.0, 600.0);
    const A11Y11_FAMILY_PREFIXES: &[&str] = &["family-scope-"];

    fn demo_family_state(scope: Option<IndexScope>) -> DesktopState {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.app.server_url = "https://pocket.example.test".into();
        st.app.connection = ConnectionStatus::Connected {
            url: st.app.server_url.clone(),
        };
        st.app.user.id = "u-me".into();
        st.app.user.role = "owner".into();
        let first_session = st.app.sessions.first().map_or(101, |s| s.id);
        st.workspace_board = Some(WorkspaceBoard::Family {
            root_id: first_session,
            filter: String::new(),
            page: 0,
        });
        if let Some(sc) = scope {
            session_index_mut(&mut st).set_scope(sc, first_session);
        }
        st
    }

    fn run_rt(st: DesktopState, viewport: (f32, f32)) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(st, crate::ui::render_root, viewport, Env::new(true, 1.0));
        for step in 1..=6 {
            rt.frame(f64::from(step) * 0.25);
        }
        rt
    }

    fn color_close(a: Color, b: Color) -> bool {
        (a.r - b.r).abs() < 0.02
            && (a.g - b.g).abs() < 0.02
            && (a.b - b.b).abs() < 0.02
            && (a.a - b.a).abs() < 0.02
    }

    fn has_focus_ring(rt: &mut Runtime<DesktopState>, clock: f64, ring_color: Color) -> bool {
        let snap = rt.frame_snapshot(clock);
        snap.snapshot.commands.iter().any(|cmd| {
            matches!(
                cmd,
                PaintCommand::Outline {
                    width,
                    offset,
                    color,
                    ..
                } if (*width - 2.0).abs() < 0.05
                    && (*offset - 2.0).abs() < 0.05
                    && color_close(*color, ring_color)
            )
        })
    }

    fn tab_walk_keys(rt: &mut Runtime<DesktopState>, clock: &mut f64, label: &str) -> Vec<String> {
        let mut stops = Vec::new();
        let mut first: Option<String> = None;
        for step in 0..400usize {
            rt.key(KeyEvent {
                key: Key::Tab,
                mods: Mods::NONE,
            });
            *clock += 0.05;
            rt.frame(*clock);
            let Some(focused) = rt.elements().into_iter().find(|e| !e.exiting && e.focused) else {
                continue;
            };
            let id = focused.key.unwrap_or(focused.path);
            if step > 0 && first.as_deref() == Some(id.as_str()) {
                break;
            }
            if first.is_none() {
                first = Some(id.clone());
            }
            stops.push(id);
        }
        assert!(
            stops.len() < 400,
            "A11Y-11 [{label}]: Tab walk did not cycle within 400 presses"
        );
        let board_stops: Vec<&str> = stops
            .iter()
            .map(String::as_str)
            .filter(|k| k.starts_with("family-"))
            .collect();
        println!(
            "A11Y-11 [{label}] Tab stop count: {} (board stops: {} -> {:?})",
            stops.len(),
            board_stops.len(),
            board_stops
        );
        stops
    }

    #[inline(never)]
    fn assert_session_index_budget_and_scopes() {
        let counts = measure_prefixes(View::SessionIndex, WIDE, A11Y11_FAMILY_PREFIXES);
        assert_eq!(
            counts.label_in_name, 0,
            "A11Y-11 SessionIndex LabelInNameMismatch must be 0, got {counts:?}"
        );
        assert_eq!(
            counts.small_target, 0,
            "A11Y-11 SessionIndex SmallTarget must be 0, got {counts:?}"
        );
        assert_eq!(
            counts.raw_hit_no_focus, 0,
            "A11Y-11 SessionIndex raw_hit_no_focus must be 0, got {counts:?}"
        );

        let rt = run_rt(demo_family_state(Some(IndexScope::All)), WIDE);
        assert_no_horizontal_overflow(&rt, "workspace-board-family-101", "a11y11-family-wide");

        let issues: Vec<_> = rt
            .a11y_audit()
            .into_iter()
            .filter(|i| {
                matches!(
                    i.rule,
                    A11yAuditRule::LabelInNameMismatch
                        | A11yAuditRule::SmallTarget
                        | A11yAuditRule::UnnamedControl
                        | A11yAuditRule::FocusRoleMismatch
                ) && i.key.as_deref().is_some_and(|k| k.starts_with("family-"))
            })
            .collect();
        assert!(
            issues.is_empty(),
            "A11Y-11 SessionIndex All scope must have 0 a11y issues on family-*, got:\n{issues:#?}"
        );

        let els = rt.elements();
        for (key, prefix) in [
            ("family-scope-all", "All sessions "),
            ("family-scope-attention", "Needs attention "),
            ("family-scope-work", "Pinned & working "),
            ("family-scope-family", "Linked family "),
        ] {
            let el = els
                .iter()
                .find(|e| !e.exiting && e.key.as_deref() == Some(key))
                .unwrap_or_else(|| panic!("A11Y-11: missing `{key}`"));
            assert!(el.focusable, "A11Y-11: `{key}` must be focusable");
            let name = el
                .accessible_name
                .as_deref()
                .or(el.label.as_deref())
                .unwrap_or("");
            assert!(
                name.starts_with(prefix) && !name.contains('('),
                "A11Y-11: `{key}` name {name:?} must start with {prefix:?} without parens"
            );
            let r = rect_of(&rt, key);
            assert!(
                r[2] >= 24.0 && r[3] >= 24.0,
                "A11Y-11: `{key}` target {r:?} must be at least 24x24 pt"
            );
        }
    }

    #[inline(never)]
    fn assert_family_filter_menu_names_and_sizes() {
        let mut st = demo_family_state(Some(IndexScope::All));
        session_index_mut(&mut st).open_menu = Some(IndexMenu::Filter);
        let rt = run_rt(st, WIDE);
        let issues: Vec<_> = rt
            .a11y_audit()
            .into_iter()
            .filter(|i| {
                matches!(
                    i.rule,
                    A11yAuditRule::LabelInNameMismatch | A11yAuditRule::SmallTarget
                ) && i
                    .key
                    .as_deref()
                    .is_some_and(|k| k.starts_with("family-filter-opt-"))
            })
            .collect();
        assert!(
            issues.is_empty(),
            "A11Y-11 Filter menu options must have 0 LabelInName/SmallTarget issues, got:\n{issues:#?}"
        );
    }

    #[inline(never)]
    fn assert_family_scopes_tab_and_keyboard() {
        let st = demo_family_state(None);
        let ring_color = build_kit_cached_for_state(&st).c.border_focus;
        let mut rt = run_rt(st, SMALL);
        let mut clock = 2.0;

        let stops = tab_walk_keys(&mut rt, &mut clock, "family-800x600");
        for key in [
            "family-scope-all",
            "family-scope-attention",
            "family-scope-work",
            "family-scope-family",
        ] {
            assert!(
                stops.iter().any(|k| k == key),
                "A11Y-11 Session Index Tab walk must reach `{key}`, got: {stops:?}"
            );
        }

        // Focus family-scope-all, verify focus ring, activate with Return.
        rt.update(|_, tx| tx.focus("family-scope-all", true));
        clock += 0.05;
        rt.frame(clock);
        assert!(
            has_focus_ring(&mut rt, clock + 0.05, ring_color),
            "A11Y-11: focused family-scope-all must draw the kit focus ring"
        );
        rt.key(KeyEvent {
            key: Key::Enter,
            mods: Mods::NONE,
        });
        clock += 0.1;
        rt.frame(clock);
        assert_eq!(
            rt.state
                .session_index
                .as_deref()
                .and_then(|idx| idx.scope),
            Some(IndexScope::All),
            "A11Y-11: Return on family-scope-all must select All scope"
        );

        // Focus family-scope-work, verify focus ring, activate with Space.
        rt.update(|_, tx| tx.focus("family-scope-work", true));
        clock += 0.05;
        rt.frame(clock);
        assert!(
            has_focus_ring(&mut rt, clock + 0.05, ring_color),
            "A11Y-11: focused family-scope-work must draw the kit focus ring"
        );
        rt.key(KeyEvent {
            key: Key::Text(" ".into()),
            mods: Mods::NONE,
        });
        clock += 0.1;
        rt.frame(clock);
        assert_eq!(
            rt.state
                .session_index
                .as_deref()
                .and_then(|idx| idx.scope),
            Some(IndexScope::Work),
            "A11Y-11: Space on family-scope-work must select Work scope"
        );
    }

    #[test]
    fn a11y11_family_scope_and_row_names_start_with_visible_text() {
        assert_session_index_budget_and_scopes();
        assert_family_filter_menu_names_and_sizes();
        assert_family_scopes_tab_and_keyboard();
    }
}
