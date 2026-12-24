use std::collections::HashMap;

use pp_protocol::types::{ConversationId, SessionListItem};
use pp_state::family::{FamilyIndex, IndexFilter, IndexScope, index_scope_counts};
use pp_state::{Priority, SidebarTab};
use rune::{Color, El, Icon, ScrollSpec, TextEdit, TextStyle, col, el, row, text};
use rune_kit::Kit;

use crate::app_state::{DesktopState, WorkspaceBoard};
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketScrollBar, PocketTokens};
use crate::ui::boards::SessionIndexState;
use crate::ui::icons;
use crate::ui::sheets_settings::widgets::sheet_button;
use crate::ui::tab_list::{TabNav, tab_list};
use crate::ui::workspaces::{WorkspaceView, title};

use super::groups::{prefetch_local_tz, render_grouped_sessions_list, shown_tab};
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
    icon: Option<&'static Icon>,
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
            .h(30.0)
            .px(3.0)
            .gap(4.0)
            .items_center()
            .radius(t.r_row)
            .hover_fill(crate::ui::row_hover(t))
            .fluid()
            .children(icon.map(|icon| icons::svg(icon, 12.5, icon_color).a11y_hidden()))
            .child(
                text(label.clone())
                    .font(TextStyle::new(12.0, 500.0).lh(15.0))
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

pub(super) fn render_sessions_page(s: &DesktopState, t: &PocketTokens, k: &Kit, width: f32) -> El {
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
    let workspaces = WorkspaceView::of(s);
    // A search looks everywhere, whichever workspace shows.
    let here = workspaces
        .as_ref()
        .filter(|_| s.app.sidebar_search.trim().is_empty());
    let needs_you_count = match here.filter(|view| view.current.is_some()) {
        None => s.app.needs_you_count(),
        Some(view) => {
            let priority = Priority::new(&s.app);
            let needs = |x: &&SessionListItem| {
                !x.is_archived() && view.shows(x.id) && priority.need_of(x).is_some()
            };
            s.app.sessions.iter().filter(needs).count()
        }
    };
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
        .pl(12.0)
        .pr(8.0)
        // Its middle is the middle of the chat's top bar.
        .h(super::super::topbar::BAR_H + 4.0)
        .pb(4.0)
        .gap(8.0)
        .items_center();
    let header = match &workspaces {
        // The title says which workspace shows, and is the way to another.
        Some(view) => header.pl(6.0).child(title(s, view, k, t)),
        None => header
            .child(
                text("Sessions")
                    .font(TextStyle::new(19.0, 700.0).lh(23.0).tracking(-0.5))
                    .color(t.text),
            )
            .child(
                el().px(5.0)
                    .py(1.0)
                    .radius(t.r_row)
                    .fill(t.body.alpha(0.07))
                    .child(
                        text(total_visible.to_string())
                            .font(TextStyle::new(12.0, 550.0).lh(17.0))
                            .color(t.body),
                    ),
            ),
    };
    let header = header
        .child(el().grow(1.0))
        .child(sheet_button(
            row()
                .key("sidebar-new-session")
                .h(32.0)
                .pl(8.0)
                .pr(10.0)
                .gap(5.0)
                .items_center()
                .radius(t.r_control)
                .fill(t.brand_fill)
                .hover_fill(t.brand_fill_hover)
                .help("Start a new session")
                .child(icons::svg(&icons::PLUS, 14.0, t.brand_fill_ink).a11y_hidden())
                .child(
                    text("New")
                        .font(TextStyle::new(13.0, 650.0).lh(20.0))
                        .color(t.brand_fill_ink),
                ),
            "New session",
            false,
            k,
            |st: &mut DesktopState| {
                st.run_named_action("new-session");
            },
        ));

    let (list_inner, first_visible) =
        render_grouped_sessions_list(s, workspaces.as_ref(), family, by_id, ref_now_ms, t, k);
    let in_workspace = workspaces.as_ref().is_some_and(|view| view.current.is_some());
    let (search_row, active_tag_pills) = render_search_and_filters(s, in_workspace, first_visible, t, k, width);
    let compact = width < 264.0;

    // 4 grouping tabs in a sleek segmented control: a keyboard tab list (AY-02, web
    // `role="tablist"` "Session views").
    let shown_tab = shown_tab(s, workspaces.as_ref());
    let current = workspaces.as_ref().and_then(|view| view.current.as_ref());
    // In a workspace the third tab has its folders, when there is more than one.
    let tabs: Vec<SidebarTab> = SidebarTab::ALL
        .iter()
        .copied()
        .filter(|tab| *tab != SidebarTab::Folders || current.is_none_or(|x| x.folders.len() > 1))
        .collect();
    let by_workspace = workspaces.is_some() && current.is_none();
    let tab_nav = TabNav::new(
        tabs
            .iter()
            .map(|tab| format!("sidebar-tab-{}", tab.label())),
    );
    let (tabs_fill, active_tab) = crate::ui::tab_surfaces(t);
    let mut tabs_bar = row()
        .key("sidebar-tabs-segmented")
        .w_full()
        .padding(2.0)
        .radius(t.r_control)
        .fill(tabs_fill);

    for (index, &tab) in tabs.iter().enumerate() {
        let active = shown_tab == tab;
        let label = if tab == SidebarTab::Folders && by_workspace {
            "Workspaces"
        } else {
            tab.label()
        };
        let mut btn = row()
            .key(format!("sidebar-tab-{}", tab.label()))
            .min_w(24.0)
            .h(29.0)
            .px(3.0)
            .gap(4.0)
            .center()
            .radius(t.r_row)
            .fill(if active {
                active_tab
            } else {
                Color::TRANSPARENT
            })
            .hover_fill(if active { active_tab } else { crate::ui::row_hover(t) });
        let ink = if active { t.text } else { t.muted };
        btn = if tab == SidebarTab::Archived {
            btn.w(if compact { 26.0 } else { 41.0 })
                .help(tab.label())
                .child(icons::svg(&icons::ARCHIVE, 14.0, ink).a11y_hidden())
        } else {
            let size = if compact { 11.0 } else { 12.5 };
            btn.grow(1.0).shrink().child(
                text(label)
                    .font(TextStyle::new(size, if active { 600.0 } else { 500.0 }).lh(18.0))
                    .color(ink)
                    .truncate()
                    .fluid(),
            )
        };

        let name = if tab == SidebarTab::Priority && needs_you_count > 0 {
            let verb = if needs_you_count == 1 { "needs" } else { "need" };
            format!("{label}, {needs_you_count} {verb} you")
        } else {
            label.to_string()
        };

        // The list below says it on Priority (its first group) and on Recent (a link), and the
        // rail always does. A search hides both.
        let said_below = (shown_tab == SidebarTab::Priority
            || (shown_tab == SidebarTab::Recent && workspaces.is_none()))
            && s.app.sidebar_search.trim().is_empty();
        if tab == SidebarTab::Priority && needs_you_count > 0 && !said_below {
            btn = btn.child(
                text(needs_you_count.to_string())
                    .font(TextStyle::new(11.0, 700.0).lh(14.0))
                    .color(t.warn)
                    .a11y_hidden(),
            );
        }

        let select = move |st: &mut DesktopState| {
            st.app.sidebar_tab = tab;
        };
        tabs_bar = tabs_bar.child(tab_nav.tab(index, btn, name, active, k, select));
    }
    let tabs_bar = tab_list(tabs_bar, "Session views");

    let tabs_wrap = row()
        .key("sidebar-tabs-wrap")
        .w_full()
        .px(8.0)
        .pb(4.0)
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
                .hover_fill(crate::ui::row_hover(t))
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
            // SN-02: match the web `<button class="family-index-link">` (`web/sessions.js:3617-3630`),
            // whose accessible name is both visible text lines joined by a space. Using only the
            // first line causes Rune's `repeats_control` to suppress line 1 and `a11y_audit` to
            // flag `LabelInNameMismatch` against line 2.
            "Filter sessions by these words Titles, folders and more · Not messages",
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
    } else if shown_tab == SidebarTab::Recent
        && workspaces.is_none()
        && !s.app.sessions.is_empty()
    {
        let priority = Priority::new(&s.app);
        let counts = index_scope_counts(&s.app, &priority);

        // The words alone fit on 1 line at the usual width (web `.index-shortcuts`).
        let icon = |icon| (width >= 330.0).then_some(icon);
        let mut bar = row()
            .key("sidebar-index-shortcuts")
            .w_full()
            .px(8.0)
            .flex_wrap()
            .items_center()
            .justify_between()
            .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
            .child(render_index_shortcut(
                "sidebar-index-all",
                IndexScope::All,
                "All sessions".to_string(),
                icon(&icons::SEARCH),
                false,
                t,
                k,
            ));

        if counts.attention > 0 {
            bar = bar.child(render_index_shortcut(
                "sidebar-index-attention",
                IndexScope::Attention,
                format!("Needs you · {}", counts.attention),
                icon(&icons::SHIELD),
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
                icon(&icons::PIN),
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

    page = page.child(list_scroll);

    if !s.app.multi_selected.is_empty() {
        page = page.child(render_bulk_select_bar(s, t, k));
    }

    page
}

#[cfg(test)]
mod a11y2_tests {
    use pp_state::SidebarTab;
    use rune::{ElementInfo, Env, Key, KeyEvent, Mods, Runtime};
    use serde_json::Value;

    use crate::app_state::{DesktopState, Overlay};
    use crate::text_flow::check::rect_of;
    use crate::ui::a11y_budget_tests::{View, measure_prefixes};

    const TAB_KEYS: [&str; 4] = [
        "sidebar-tab-Priority",
        "sidebar-tab-Recent",
        "sidebar-tab-Folders",
        "sidebar-tab-Archived",
    ];

    #[inline(never)]
    fn run_demo(tab: SidebarTab) -> Runtime<DesktopState> {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.app.server_url = "https://pocket.example.test".into();
        st.app.connection = pp_state::ConnectionStatus::Connected {
            url: st.app.server_url.clone(),
        };
        st.app.user.id = "u-me".into();
        st.app.user.role = "owner".into();
        st.app.sidebar_tab = tab;
        let mut rt = Runtime::new(st, crate::ui::render_root, (1280.0, 800.0), Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(f64::from(step) * 0.25);
        }
        rt
    }

    fn live(rt: &Runtime<DesktopState>, key: &str) -> Option<ElementInfo> {
        rt.elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
    }

    fn name_of(info: &ElementInfo) -> String {
        info.accessible_name
            .clone()
            .or_else(|| info.label.clone())
            .unwrap_or_default()
    }

    fn key_press(rt: &mut Runtime<DesktopState>, key: Key, clock: &mut f64) {
        rt.key(KeyEvent {
            key,
            mods: Mods::NONE,
        });
        for _ in 0..4 {
            *clock += 0.25;
            rt.frame(*clock);
        }
    }

    /// Presses Tab from the sidebar search field until `target` has the focus.
    fn tab_from_search(rt: &mut Runtime<DesktopState>, target: &str, clock: &mut f64) -> bool {
        rt.click("sidebar-search-input");
        for _ in 0..4 {
            *clock += 0.25;
            rt.frame(*clock);
        }
        for _ in 0..12 {
            key_press(rt, Key::Tab, clock);
            if rt.presented_focus_key() == Some(target) {
                return true;
            }
        }
        false
    }

    fn find_a11y_node<'a>(node: &'a Value, key: &str) -> Option<&'a Value> {
        if node.get("key").and_then(Value::as_str) == Some(key) {
            return Some(node);
        }
        node.get("children")
            .and_then(Value::as_array)
            .and_then(|kids| kids.iter().find_map(|c| find_a11y_node(c, key)))
    }

    fn a11y_states(rt: &Runtime<DesktopState>, key: &str) -> Vec<String> {
        let tree: Value = serde_json::from_str(&rt.accessibility_json().to_string())
            .expect("valid accessibility json");
        let node = find_a11y_node(&tree, key)
            .unwrap_or_else(|| panic!("AY-02: `{key}` must be in the accessibility tree"));
        node["states"]
            .as_array()
            .map(|v| {
                v.iter()
                    .filter_map(|s| s.as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default()
    }

    fn assert_keyboard_control(rt: &Runtime<DesktopState>, key: &str, role: &str, name: &str) {
        let info = live(rt, key).unwrap_or_else(|| panic!("AY-02: `{key}` must render"));
        assert_eq!(info.role, role, "AY-02: `{key}` role");
        assert!(info.focusable, "AY-02: `{key}` must be a Tab stop");
        let got = name_of(&info);
        assert!(
            got.starts_with(name),
            "AY-02: `{key}` name {got:?} must start with {name:?}"
        );
        let r = rect_of(rt, key);
        assert!(
            r[2] >= 24.0 && r[3] >= 24.0,
            "AY-02: `{key}` hit target must be at least 24x24 pt, got {r:?}"
        );
    }

    #[inline(never)]
    fn check_tabs_by_keyboard() {
        let mut rt = run_demo(SidebarTab::Priority);
        let mut clock = 2.0;

        for (key, label) in TAB_KEYS.iter().zip(["Priority", "Recent", "Folders", "Archived"]) {
            assert_keyboard_control(&rt, key, "tab", label);
        }
        let selected = a11y_states(&rt, "sidebar-tab-Priority");
        assert!(
            selected.iter().any(|s| s == "selected"),
            "AY-02: the current tab must be selected, got {selected:?}"
        );
        let other = a11y_states(&rt, "sidebar-tab-Recent");
        assert!(
            !other.iter().any(|s| s == "selected"),
            "AY-02: another tab must not be selected, got {other:?}"
        );

        assert!(
            tab_from_search(&mut rt, "sidebar-tab-Priority", &mut clock),
            "AY-02: Tab must reach the Priority tab; focus = {:?}",
            rt.presented_focus_key()
        );
        assert!(
            live(&rt, "sidebar-tab-Priority").is_some_and(|e| e.focus_visible),
            "AY-02: the focused tab must show the focus ring"
        );

        // Right moves the focus and does not change the list.
        key_press(&mut rt, Key::Right, &mut clock);
        key_press(&mut rt, Key::Right, &mut clock);
        assert_eq!(rt.presented_focus_key(), Some("sidebar-tab-Folders"));
        assert_eq!(
            rt.state.app.sidebar_tab,
            SidebarTab::Priority,
            "AY-02: an arrow key moves the focus only"
        );
        key_press(&mut rt, Key::Enter, &mut clock);
        assert_eq!(
            rt.state.app.sidebar_tab,
            SidebarTab::Folders,
            "AY-02: Return on the Folders tab must show the Folders list"
        );
        assert!(
            live(&rt, "sec-folder-0").is_some(),
            "AY-02: the Folders list must render after Return"
        );
        assert_eq!(rt.presented_focus_key(), Some("sidebar-tab-Folders"));

        key_press(&mut rt, Key::Right, &mut clock);
        assert_eq!(rt.presented_focus_key(), Some("sidebar-tab-Archived"));
        key_press(&mut rt, Key::Text(" ".into()), &mut clock);
        assert_eq!(
            rt.state.app.sidebar_tab,
            SidebarTab::Archived,
            "AY-02: Space on the Archived tab must show the Archived list"
        );
        let archived = a11y_states(&rt, "sidebar-tab-Archived");
        assert!(
            archived.iter().any(|s| s == "selected"),
            "AY-02: the Archived tab must be selected now, got {archived:?}"
        );

        // Right wraps to the first tab; Left wraps back; Home and End jump.
        key_press(&mut rt, Key::Right, &mut clock);
        assert_eq!(rt.presented_focus_key(), Some("sidebar-tab-Priority"));
        key_press(&mut rt, Key::Left, &mut clock);
        assert_eq!(rt.presented_focus_key(), Some("sidebar-tab-Archived"));
        key_press(&mut rt, Key::Home, &mut clock);
        assert_eq!(rt.presented_focus_key(), Some("sidebar-tab-Priority"));
        key_press(&mut rt, Key::End, &mut clock);
        assert_eq!(rt.presented_focus_key(), Some("sidebar-tab-Archived"));
        key_press(&mut rt, Key::Left, &mut clock);
        key_press(&mut rt, Key::Left, &mut clock);
        key_press(&mut rt, Key::Enter, &mut clock);
        assert_eq!(rt.state.app.sidebar_tab, SidebarTab::Recent);
    }

    #[test]
    fn a11y2_sidebar_tabs_change_list_by_keyboard() {
        check_tabs_by_keyboard();
    }

    #[inline(never)]
    fn check_tag_filter_by_keyboard() {
        let mut rt = run_demo(SidebarTab::Recent);
        let mut clock = 2.0;
        assert_keyboard_control(&rt, "sidebar-tag-filter-btn", "button", "Filter by tag");
        assert!(
            tab_from_search(&mut rt, "sidebar-tag-filter-btn", &mut clock),
            "AY-02: Tab from the search field must reach the tag filter; focus = {:?}",
            rt.presented_focus_key()
        );
        assert!(
            live(&rt, "sidebar-tag-filter-btn").is_some_and(|e| e.focus_visible),
            "AY-02: the focused tag filter must show the focus ring"
        );
        key_press(&mut rt, Key::Enter, &mut clock);
        assert_eq!(
            rt.state.overlay,
            Some(Overlay::FilterTags),
            "AY-02: Return on the tag filter must open the tag filter"
        );
    }

    #[inline(never)]
    fn check_launcher_by_keyboard() {
        let mut rt = run_demo(SidebarTab::Recent);
        let mut clock = 2.0;
        let chord = crate::ui::icons::mod_chord("K");
        assert_keyboard_control(&rt, "sidebar-launcher-btn", "button", &chord);
        assert!(
            tab_from_search(&mut rt, "sidebar-launcher-btn", &mut clock),
            "AY-02: Tab from the search field must reach the launcher button; focus = {:?}",
            rt.presented_focus_key()
        );
        key_press(&mut rt, Key::Text(" ".into()), &mut clock);
        assert!(
            rt.state.app.launcher_open,
            "AY-02: Space on the launcher button must open the launcher"
        );
    }

    #[test]
    fn a11y2_tag_filter_and_launcher_are_tab_stops() {
        check_tag_filter_by_keyboard();
        check_launcher_by_keyboard();
    }

    #[test]
    fn a11y2_budget_prefixes_clean() {
        let prefixes = ["sidebar-tab-", "sidebar-tag-filter-btn", "sidebar-launcher-btn"];
        for view in [View::Home, View::Session] {
            for size in [(1280.0, 800.0), (800.0, 600.0)] {
                let got = measure_prefixes(view, size, &prefixes);
                assert_eq!(
                    got,
                    Default::default(),
                    "AY-02: {view:?} at {size:?} must have no a11y issue in the sidebar tabs, \
                     tag filter and launcher button"
                );
            }
        }
    }

    #[inline(never)]
    fn check_sn02_index_search_name() {
        let mut rt = run_demo(SidebarTab::Priority);
        rt.update(|st, _| {
            st.app.sidebar_search = "shop".into();
        });
        let mut clock = 2.0;
        for _ in 0..4 {
            clock += 0.25;
            rt.frame(clock);
        }

        let info = live(&rt, "sidebar-index-search")
            .expect("SN-02: `sidebar-index-search` must render when sidebar search has text");
        assert_eq!(info.role, "button", "SN-02: `sidebar-index-search` role");
        assert!(info.focusable, "SN-02: `sidebar-index-search` must be focusable");

        let label_in_issues: Vec<_> = rt
            .a11y_audit()
            .into_iter()
            .filter(|i| {
                i.key.as_deref() == Some("sidebar-index-search")
                    && i.rule == rune::A11yAuditRule::LabelInNameMismatch
            })
            .collect();
        assert!(
            label_in_issues.is_empty(),
            "SN-02: `sidebar-index-search` must have zero LabelInNameMismatch issues, got: {label_in_issues:#?}"
        );

        let name = name_of(&info);
        assert!(
            name.starts_with("Filter sessions by these words")
                && name.contains("Titles, folders and more · Not messages"),
            "SN-02: `sidebar-index-search` accessible name must match its visible text in order, got {name:?}"
        );
    }

    #[test]
    fn a11y27_sn02_index_search_name_starts_with_visible_text() {
        check_sn02_index_search_name();
    }
}
