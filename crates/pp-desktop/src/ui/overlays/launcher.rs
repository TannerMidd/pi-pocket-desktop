use pp_state::{AppAction, LauncherItem, LauncherItemKind, query_launcher_with_widgets};
#[cfg(test)]
use pp_state::query_launcher;
use rune::{
    AutoComplete, Color, Cursor, El, Key, KeyEvent, Orientation, ScrollSpec, TextStyle, Tx,
    col, el, row, text,
};
use rune_kit::{Kit, TextInput};

use crate::app_state::{
    DesktopState, LauncherRoute, LauncherScope, WorkspaceBoard,
};
use crate::keys::format_shortcut_keys;
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketScrollBar, PocketTokens};
use crate::ui::icons;
use crate::ui::motion;
use crate::ui::server_compat::{ServerFeature, server_feature_available};
use crate::ui::sheets_settings::widgets::{kit_focus_ring, sheet_button_tx};

use super::branch_picker::{
    BranchPickerMode, BranchRow, KEY_BRANCH_SEARCH, active_row_key, build_rows,
    head_label, move_and_reveal_in, render_branch_row_inline, search_query as branch_search_query,
    selected_index as branch_selected_index, set_selected as set_branch_selected,
    submit_selected_branch_mode, uncommitted_line, why_not,
};
use super::widgets::{badge_pill, path_basename, push_modal};
use super::{PARITY_LAUNCHER_ACTIONS, localize_shortcut, run_parity_or_named_action};

// ---------------------------------------------------------------------------
// Command Palette / Launcher (Mod+K)
// ---------------------------------------------------------------------------

const LAUNCHER_MAX_VISIBLE: usize = 120;
const LAUNCHER_PAGE_STEP: usize = 8;
const LAUNCHER_RESULTS_HEIGHT: f32 = 658.0;
const LAUNCHER_INPUT_KEY: &str = "launcher-edit";
const LAUNCHER_BRANCH_INPUT_KEY: &str = "launcher-branch-edit";

fn launcher_row_key(idx: usize, item: &LauncherItem) -> String {
    format!("launcher-row-{idx}-{}", item.id)
}

fn is_ctrl_letter(ev: &KeyEvent, ch: char) -> bool {
    if !ev.mods.ctrl || ev.mods.alt || ev.mods.cmd {
        return false;
    }
    if let Key::Text(c) = &ev.key
        && c.len() == 1
    {
        let b = c.as_bytes()[0];
        let lower = ch.to_ascii_lowercase();
        if (b as char).to_ascii_lowercase() == lower {
            return true;
        }
        if lower.is_ascii_lowercase() && b == (lower as u8 - b'a' + 1) {
            return true;
        }
    }
    false
}

/// Actions whose visibility and labels are owned by `pp_state::query_launcher`.
fn is_state_managed_action(id: &str) -> bool {
    matches!(
        id,
        "find"
            | "export-markdown"
            | "subagents-board"
            | "running-board"
            | "people-manage"
            | "invite"
            | "worktree-info"
            | "trust"
            | "cleanup"
    )
}

/// Extra desktop parity actions that only apply when a session is open.
fn is_session_only_parity_action(id: &str) -> bool {
    matches!(
        id,
        "design" | "edit-tags" | "agy-runs" | "ask-someone" | "history-search"
    )
}

fn launcher_action_supported(s: &DesktopState, id: &str) -> bool {
    if !s.app.action_available(id) {
        return false;
    }
    match id {
        "design" => server_feature_available(s, ServerFeature::DesignStudio),
        "agy-runs" | "agy-defaults" => server_feature_available(s, ServerFeature::Antigravity),
        "toggle-pip" => server_feature_available(s, ServerFeature::AssistantMode),
        "assistant" => crate::app_state::assistant_enabled(s),
        "usage-spend" => server_feature_available(s, ServerFeature::Usage),
        "cleanup" => server_feature_available(s, ServerFeature::SessionCleanup),
        "classifier-hub" => crate::ext_ui::classifier_hub::classifier_hub_available(s),
        _ => true,
    }
}

pub(super) fn query_launcher_augmented(s: &DesktopState, query: &str) -> Vec<LauncherItem> {
    let mut base = query_launcher_with_widgets(&s.app, query, s.widget_shortcuts());
    base.retain(|it| match it.kind {
        LauncherItemKind::Action(id) => launcher_action_supported(s, id),
        _ => true,
    });
    let subagents_open = s.workspace_board == Some(WorkspaceBoard::Subagents);
    for it in &mut base {
        if subagents_open && matches!(it.kind, LauncherItemKind::Action("subagents-board")) {
            it.title = "Close the subagents board".to_string();
        }
        if !matches!(it.kind, LauncherItemKind::Widget(_)) {
            it.title = localize_shortcut(&it.title);
        }
        it.badge = localize_shortcut(&it.badge);
    }
    let trimmed = query.trim();

    // Only augment action searches (`>`) or unified searches (not `@` sessions or `#` themes)
    if trimmed.starts_with('@') || trimmed.starts_with('#') {
        return base;
    }

    let q = trimmed
        .strip_prefix('>')
        .unwrap_or(trimmed)
        .trim()
        .to_ascii_lowercase();
    let has_session = s.app.active_session.is_some();
    let owner = super::is_owner(s);

    let mut extra: Vec<LauncherItem> = Vec::new();
    for spec in PARITY_LAUNCHER_ACTIONS {
        if is_state_managed_action(spec.id) {
            continue;
        }
        if spec.owner_only && !owner {
            continue;
        }
        if !has_session && is_session_only_parity_action(spec.id) {
            continue;
        }
        if !launcher_action_supported(s, spec.id) {
            continue;
        }
        let already = base.iter().any(|it| it.id == format!("action:{}", spec.id));
        if already {
            continue;
        }
        let title = localize_shortcut(spec.title);
        let badge = localize_shortcut(spec.badge);
        let extra_keywords = match spec.id {
            "notifications" => "approvals chat finished alerts push",
            "assistant" => "voice speak pippen hush hold to talk mic",
            "pocket-models" => "hush pippen voice pulse nano dictation speech tts",
            _ => "",
        };
        let matches = q.is_empty()
            || title.to_ascii_lowercase().contains(&q)
            || spec.title.to_ascii_lowercase().contains(&q)
            || spec.subtitle.to_ascii_lowercase().contains(&q)
            || spec.id.to_ascii_lowercase().contains(&q)
            || extra_keywords.contains(&q);
        if matches {
            extra.push(LauncherItem {
                id: format!("action:{}", spec.id),
                title,
                subtitle: spec.subtitle.to_string(),
                badge,
                kind: LauncherItemKind::Action(spec.id),
            });
        }
    }

    if trimmed.starts_with('>') || !q.is_empty() {
        // Put matching parity actions near the top when explicitly searching
        if q.is_empty() {
            base.extend(extra);
        } else {
            extra.extend(base);
            return extra;
        }
    } else {
        base.extend(extra.into_iter().take(6));
    }

    base
}

/// Executes the selected visible item. This is the only UI execution path: the item is passed
/// by value from the single visible vector, never re-queried by base index.
fn execute_launcher_entry(st: &mut DesktopState, item: &LauncherItem, tx: &mut Tx) {
    match &item.kind {
        LauncherItemKind::Widget(id) => {
            st.close_launcher(false);
            st.open_widget(id.clone(), None);
        }
        LauncherItemKind::Session(id) => {
            let id = *id;
            st.close_launcher(false);
            st.select_session(id);
        }
        LauncherItemKind::Theme(_)
        | LauncherItemKind::DynamicPalette(_)
        | LauncherItemKind::Look(_)
        | LauncherItemKind::ServerLook(_) => {
            st.commit_launcher_theme(&item.kind);
        }
        LauncherItemKind::NewSessionInFolder(cwd) => {
            let cwd = cwd.clone();
            st.close_launcher(false);
            st.dispatch(AppAction::CreateSession {
                cwd,
                title: None,
                worktree: false,
            });
        }
        LauncherItemKind::Action("branch-picker") => {
            st.enter_launcher_branches();
            tx.focus(LAUNCHER_BRANCH_INPUT_KEY, true);
        }
        LauncherItemKind::Action("copy-session-link") => {
            st.close_launcher(false);
            if let Some(url) = st.active_session_link() {
                tx.copy(url);
                st.app.push_notice("info", "Link copied.");
            }
        }
        LauncherItemKind::Action("copy-folder-path") => {
            st.close_launcher(false);
            if let Some(dir) = st.active_session_cwd() {
                tx.copy(dir);
                st.app.push_notice("info", "Copied the folder path.");
            }
        }
        LauncherItemKind::Action(action_id) => {
            let id = *action_id;
            st.close_launcher(false);
            run_parity_or_named_action(st, id);
        }
    }
}

fn is_session_scoped_action_id(id: &str) -> bool {
    matches!(
        id,
        "branch-picker"
            | "switch-model"
            | "model-picker"
            | "find"
            | "new-session-here"
            | "copy-folder-path"
            | "copy-session-link"
    )
}

/// Curated group order for the unordered empty `All` overview only. Typed, unified, and
/// scoped queries keep the `query_launcher_augmented` ranking instead.
const EMPTY_ALL_OVERVIEW_ORDER: &[&str] =
    &["THIS SESSION", "SESSIONS", "WIDGETS", "WORKSPACE", "LOOKS", "PALETTES"];

fn launcher_group_label(scope: LauncherScope, item: &LauncherItem) -> &'static str {
    if scope == LauncherScope::Actions {
        return "ACTIONS";
    }
    if scope == LauncherScope::Sessions {
        return "SESSIONS";
    }
    match &item.kind {
        LauncherItemKind::Session(_) => "SESSIONS",
        LauncherItemKind::Widget(_) => "WIDGETS",
        LauncherItemKind::Look(_) | LauncherItemKind::ServerLook(_) => "LOOKS",
        LauncherItemKind::Theme(_) | LauncherItemKind::DynamicPalette(_) => "PALETTES",
        LauncherItemKind::NewSessionInFolder(_) => "WORKSPACE",
        LauncherItemKind::Action(id) if is_session_scoped_action_id(id) => "THIS SESSION",
        LauncherItemKind::Action(_) => "WORKSPACE",
    }
}

fn session_display_badge(s: &DesktopState, id: u64, existing: &str) -> String {
    if s.app.active_session == Some(id) {
        return "Current".to_string();
    }
    let busy = s
        .app
        .rooms
        .get(&id)
        .is_some_and(|r| r.live.busy || r.turns.on)
        || s.app.session_by_id(id).is_some_and(|sess| sess.busy);
    if busy {
        return "Working".to_string();
    }
    match existing {
        "" | "Session" | "Working" | "Current" => String::new(),
        other => other.to_string(),
    }
}

fn adjust_launcher_item(s: &DesktopState, item: &mut LauncherItem) {
    if let LauncherItemKind::Session(id) = item.kind {
        item.badge = session_display_badge(s, id, &item.badge);
        return;
    }
    let active = if let Some(id) = item.kind.look_id() {
        id == s.active_look_id()
    } else if let Some(id) = item.kind.palette_id() {
        let current = s.app.preview_palette_id.as_deref().unwrap_or(&s.theme_id);
        id == pp_state::palette_by_id(current).map_or(current, |(_, p)| p.id)
    } else {
        return;
    };
    item.badge = if active {
        "Active".into()
    } else {
        String::new()
    };
}

struct LauncherGroup {
    label: &'static str,
    entries: Vec<usize>,
}

struct LauncherView {
    groups: Vec<LauncherGroup>,
    /// The single ordered visible vector used by render, keyboard, hover, footer and execution.
    visible: Vec<LauncherItem>,
    /// Total number of real matches before the `LAUNCHER_MAX_VISIBLE` display cap.
    total: usize,
    scope: LauncherScope,
}

/// Empty `All` overview is an unordered overview, so it gets the curated THIS SESSION-first
/// scan order. No item is dropped here; the display cap is applied afterward.
fn reorder_empty_all_overview(items: Vec<LauncherItem>) -> Vec<LauncherItem> {
    let mut buckets: Vec<(&'static str, Vec<LauncherItem>)> = EMPTY_ALL_OVERVIEW_ORDER
        .iter()
        .map(|&label| (label, Vec::new()))
        .collect();
    for item in items {
        let label = launcher_group_label(LauncherScope::All, &item);
        if let Some((_, bucket)) = buckets.iter_mut().find(|(l, _)| *l == label) {
            bucket.push(item);
        } else {
            buckets.push((label, vec![item]));
        }
    }
    buckets.into_iter().flat_map(|(_, bucket)| bucket).collect()
}

/// Group headings are presentation-only: entries stay in the visible vector's order and each
/// contiguous run gets one heading. Repeated labels later in a unified result still render.
fn group_contiguous(scope: LauncherScope, visible: &[LauncherItem]) -> Vec<LauncherGroup> {
    let mut groups: Vec<LauncherGroup> = Vec::new();
    for (idx, item) in visible.iter().enumerate() {
        let label = launcher_group_label(scope, item);
        if let Some(group) = groups.last_mut()
            && group.label == label
        {
            group.entries.push(idx);
        } else {
            groups.push(LauncherGroup {
                label,
                entries: vec![idx],
            });
        }
    }
    groups
}

fn build_launcher_view(s: &DesktopState) -> LauncherView {
    let scope = s.launcher_scope();
    let query = s.launcher_effective_query();
    let mut items = query_launcher_augmented(s, &query);
    let total = items.len();
    for item in &mut items {
        adjust_launcher_item(s, item);
    }
    // Keep query_launcher_augmented's ranked order everywhere except the empty All overview.
    let ordered = if scope == LauncherScope::All && query.trim().is_empty() {
        reorder_empty_all_overview(items)
    } else {
        items
    };
    let visible: Vec<LauncherItem> = ordered.into_iter().take(LAUNCHER_MAX_VISIBLE).collect();
    let groups = group_contiguous(scope, &visible);
    LauncherView {
        groups,
        visible,
        total,
        scope,
    }
}

/// The single ordered visible launcher vector (bounded by `LAUNCHER_MAX_VISIBLE`).
pub(super) fn launcher_visible_items(s: &DesktopState) -> Vec<LauncherItem> {
    build_launcher_view(s).visible
}

fn sync_launcher_theme_preview(st: &mut DesktopState, items: &[LauncherItem]) {
    st.app.preview_palette_id = items
        .get(st.app.launcher_selected)
        .and_then(|item| item.kind.palette_id())
        .map(str::to_owned);
}

fn move_launcher_selection_to(st: &mut DesktopState, next: usize, tx: &mut Tx) {
    let view = build_launcher_view(st);
    st.app.launcher_selected = next;
    sync_launcher_theme_preview(st, &view.visible);
    if let Some(item) = view.visible.get(next) {
        tx.scroll_center(launcher_row_key(next, item));
    }
}

/// Handles launcher navigation keys and Escape/Backspace (X-17). Tab scope cycling lives
/// only on the focused main search input's key preview.
pub(crate) fn handle_launcher_key(st: &mut DesktopState, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if !st.app.launcher_open {
        return false;
    }
    let no_mods = !ev.mods.alt && !ev.mods.ctrl && !ev.mods.cmd && !ev.mods.shift;

    if st.launcher_route() == LauncherRoute::Branches {
        let is_down = (no_mods && matches!(ev.key, Key::Down))
            || is_ctrl_letter(ev, 'n')
            || is_ctrl_letter(ev, 'j');
        let is_up = (no_mods && matches!(ev.key, Key::Up)) || is_ctrl_letter(ev, 'p');
        let is_escape = no_mods && matches!(ev.key, Key::Escape);
        let is_backspace = no_mods && matches!(ev.key, Key::Backspace);
        if is_escape || (is_backspace && branch_search_query(st).is_empty()) {
            st.leave_launcher_branches();
            tx.focus(LAUNCHER_INPUT_KEY, true);
            return true;
        }
        if is_down {
            move_and_reveal_in(st, 1, "launcher-results", tx);
            return true;
        }
        if is_up {
            move_and_reveal_in(st, -1, "launcher-results", tx);
            return true;
        }
        return false;
    }

    let is_down = (no_mods && matches!(ev.key, Key::Down))
        || is_ctrl_letter(ev, 'n')
        || is_ctrl_letter(ev, 'j');
    let is_up = (no_mods && matches!(ev.key, Key::Up)) || is_ctrl_letter(ev, 'p');
    let is_home = no_mods && matches!(ev.key, Key::Home);
    let is_end = no_mods && matches!(ev.key, Key::End);
    let is_page_down = no_mods && matches!(ev.key, Key::PageDown);
    let is_page_up = no_mods && matches!(ev.key, Key::PageUp);
    let is_escape = no_mods && matches!(ev.key, Key::Escape);
    let is_backspace = no_mods && matches!(ev.key, Key::Backspace);

    if !(is_down
        || is_up
        || is_home
        || is_end
        || is_page_down
        || is_page_up
        || is_escape
        || is_backspace)
    {
        return false;
    }

    if is_escape {
        if st.launcher_scope() != LauncherScope::All && st.launcher_text().trim().is_empty() {
            st.set_launcher_scope(LauncherScope::All);
            tx.scroll_to_instant("launcher-results", 0.0, 0.0);
            tx.focus(LAUNCHER_INPUT_KEY, true);
            return true;
        }
        st.close_launcher(false);
        return true;
    }

    if is_backspace {
        if st.launcher_text().is_empty() && st.launcher_scope() != LauncherScope::All {
            st.set_launcher_scope(LauncherScope::All);
            tx.scroll_to_instant("launcher-results", 0.0, 0.0);
            tx.focus(LAUNCHER_INPUT_KEY, true);
            return true;
        }
        return false;
    }

    let view = build_launcher_view(st);
    let len = view.visible.len();
    if len == 0 {
        return true;
    }
    let cur = st.app.launcher_selected.min(len - 1);
    let next = if is_down {
        (cur + 1) % len
    } else if is_up {
        if cur == 0 { len - 1 } else { cur - 1 }
    } else if is_home {
        0
    } else if is_end {
        len - 1
    } else if is_page_down {
        cur.saturating_add(LAUNCHER_PAGE_STEP).min(len - 1)
    } else {
        cur.saturating_sub(LAUNCHER_PAGE_STEP)
    };
    move_launcher_selection_to(st, next, tx);
    true
}

fn handle_launcher_input_key(st: &mut DesktopState, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if st.launcher_route() != LauncherRoute::Main {
        return false;
    }
    let no_primary = !ev.mods.alt && !ev.mods.ctrl && !ev.mods.cmd;
    if no_primary && matches!(ev.key, Key::Tab) {
        st.cycle_launcher_scope(if ev.mods.shift { -1 } else { 1 });
        tx.scroll_to_instant("launcher-results", 0.0, 0.0);
        return true;
    }
    // A leading scope prefix typed into an empty input switches scope without inserting the
    // prefix character into the visible free-text query.
    if no_primary
        && st.launcher_text().is_empty()
        && let Key::Text(typed) = &ev.key
        && let Some(first) = typed.chars().next()
        && matches!(first, '>' | '@' | '#')
    {
        let scope = LauncherScope::from_prefix(&first.to_string());
        let rest = typed[first.len_utf8()..].trim_start().to_string();
        st.set_launcher_scope(scope);
        if !rest.is_empty() {
            st.launcher_edit.replace_text(&rest);
            st.app.launcher_query = format!("{}{}", scope.prefix(), rest);
            st.app.launcher_selected = 0;
            st.app.preview_palette_id = None;
        }
        tx.scroll_to_instant("launcher-results", 0.0, 0.0);
        return true;
    }
    handle_launcher_key(st, ev, tx)
}

fn handle_branch_input_key(st: &mut DesktopState, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if st.launcher_route() != LauncherRoute::Branches {
        return false;
    }
    let no_primary = !ev.mods.alt && !ev.mods.ctrl && !ev.mods.cmd;
    match &ev.key {
        Key::Down if !ev.mods.alt => {
            move_and_reveal_in(st, 1, "launcher-results", tx);
            true
        }
        Key::Up if !ev.mods.alt => {
            move_and_reveal_in(st, -1, "launcher-results", tx);
            true
        }
        Key::Escape if no_primary && !ev.mods.shift => {
            st.leave_launcher_branches();
            tx.focus(LAUNCHER_INPUT_KEY, true);
            true
        }
        Key::Backspace if no_primary && !ev.mods.shift && branch_search_query(st).is_empty() => {
            st.leave_launcher_branches();
            tx.focus(LAUNCHER_INPUT_KEY, true);
            true
        }
        _ => false,
    }
}

fn scope_match_count(s: &DesktopState, scope: LauncherScope, text: &str) -> usize {
    let query = format!("{}{}", scope.prefix(), text);
    query_launcher_augmented(s, &query).len()
}

fn launcher_slug(label: &str) -> String {
    label
        .to_ascii_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect()
}

fn keycap(label: &str, k: &Kit, t: &PocketTokens) -> El {
    row()
        .px(5.0)
        .py(1.0)
        .items_center()
        .radius(t.r_row)
        .border(1.0, t.hair_strong)
        .fill(t.card_raised)
        .a11y_hidden()
        .child(text(label).font(k.ty.small.mono()).color(t.muted))
}

fn footer_hint(keys: &str, label: &str, k: &Kit, t: &PocketTokens) -> El {
    row()
        .gap(4.0)
        .items_center()
        .child(keycap(keys, k, t))
        .child(text(label).font(k.ty.ui).color(t.muted))
}

fn icon_button(
    key: &'static str,
    icon: &'static rune::Icon,
    label: &'static str,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState, &mut Tx) + 'static,
) -> El {
    let body = row()
        .key(key)
        .size(44.0, 44.0)
        .center()
        .radius(t.r_row)
        .hover_fill(k.c.hover)
        .press_fill(k.c.pressed)
        .motion(motion::control())
        .child(icons::svg(icon, 16.0, t.muted).a11y_hidden());
    sheet_button_tx(body, label, false, k, on_press)
}

fn scope_chip(
    key: &'static str,
    visible: &str,
    mono: bool,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState, &mut Tx) + 'static,
) -> El {
    let style = if mono {
        k.ty.small.mono()
    } else {
        k.ty.ui_medium
    };
    let body = row()
        .key(key)
        .min_h(44.0)
        .min_w(44.0)
        .px(8.0)
        .items_center()
        .radius(t.r_row)
        .fill(t.brand_soft)
        .border(1.0, t.brand.alpha(0.44))
        .hover_fill(t.brand_soft)
        .press_fill(k.c.pressed)
        .motion(motion::control())
        .child(text(visible).font(style).color(t.brand).truncate());
    sheet_button_tx(body, visible, false, k, on_press)
}

pub(super) fn action_icon(id: &str) -> &'static rune::Icon {
    match id {
        "branch-picker" => &icons::BRANCH,
        "switch-model" | "model-picker" | "default-model" => &icons::SPARKLE,
        "find" | "history-search" => &icons::SEARCH,
        "new-session" => &icons::PLUS,
        "new-session-here" | "change-cwd" => &icons::FOLDER,
        "copy-folder-path" | "copy-session-link" => &icons::COPY,
        "appearance" => &icons::PALETTE,
        "toggle-plan" | "session-instructions" => &icons::PLAN,
        "fork-session" | "fork" => &icons::FORK,
        "worktree-info" => &icons::BRANCH,
        "agy-defaults" | "agy-runs" => &icons::CPU,
        "sandbox" => &icons::TILES,
        "notifications" => &icons::ALERT,
        "open-files" | "toggle-files" | "export-markdown" => &icons::FILE,
        "open-changes" | "toggle-changes" => &icons::DIFF,
        "chat-people" | "people-manage" | "invite" | "ask-someone" => &icons::USERS,
        "toggle-pip" => &icons::PIP,
        "assistant" => &icons::MIC,
        "toggle-sidebar" => &icons::SIDEBAR,
        "toggle-peeks" => &icons::TILES,
        "toggle-thinking" => &icons::CPU,
        "settings" | "worktree-settings" => &icons::SETTINGS,
        "providers" | "pocket-models" => &icons::KEY,
        "usage-spend" => &icons::DOLLAR,
        "shortcuts" => &icons::KEYBOARD,
        "widgets" => &icons::WIDGET,
        "design" | "session-artifacts" | "artifacts" => &icons::ARTIFACT,
        "extensions" | "find-extensions" | "memory" => &icons::BOOK,
        "trust" => &icons::SHIELD,
        "cleanup" => &icons::TRASH,
        "updates" => &icons::RELOAD,
        "watch-pr" => &icons::EYE,
        "hooks" | "relay" => &icons::WEBHOOK,
        "context-info" => &icons::GAUGE,
        "connect" | "toggle-browser" => &icons::GLOBE,
        "schedules" => &icons::CLOCK,
        "background" | "pi-sessions" => &icons::TERMINAL,
        "go-home" | "home" => &icons::HOME,
        "toggle-turns" => &icons::USERS,
        "edit-tags" | "filter-tags" => &icons::TAG,
        "rename-session" => &icons::EDIT,
        "mark-read" | "mark-unread" => &icons::CHECK,
        "toggle-pin" => &icons::PIN,
        "toggle-archive" => &icons::ARCHIVE,
        "compact-custom" | "compact" | "compact-session" | "reset-handoff" => &icons::COMPACT,
        "session-menu" => &icons::MENU,
        "subagents-board" => &icons::LAYERS,
        "running-board" => &icons::PULSE,
        "restart-server" | "refresh-models" => &icons::RELOAD,
        _ => &icons::COMMAND,
    }
}

fn render_launcher_badge(
    badge: &str,
    selected: bool,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    if badge.is_empty() {
        return el();
    }
    let is_shortcut = badge.starts_with("Ctrl")
        || badge.starts_with('⌘')
        || badge.starts_with("Alt ")
        || badge == "?"
        || badge == "Esc";
    if is_shortcut {
        let mut caps = row().gap(3.0).items_center().a11y_hidden();
        for token in badge.split_whitespace() {
            caps = caps.child(
                row()
                    .px(5.0)
                    .py(1.0)
                    .items_center()
                    .radius(t.r_row)
                    .border(1.0, t.hair_strong)
                    .fill(if selected { t.card_raised } else { t.card })
                    .child(text(token).font(k.ty.small.mono()).color(t.muted)),
            );
        }
        caps
    } else if badge == "Current" || badge == "Active" {
        text(badge)
            .font(k.ty.small_medium)
            .color(t.brand)
            .a11y_hidden()
    } else if badge == "Working" {
        text(badge)
            .font(k.ty.small_medium)
            .color(t.ok)
            .a11y_hidden()
    } else if badge == "Approval" || badge == "Failed" || badge == "gone" {
        badge_pill(badge, t.warn, t.warn.alpha(0.16), k, t).a11y_hidden()
    } else {
        badge_pill(badge, if selected { t.body } else { t.muted }, t.card, k, t).a11y_hidden()
    }
}

fn render_launcher_row(
    idx: usize,
    item: &LauncherItem,
    selected: bool,
    s: &DesktopState,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let active_session = s.app.active_session;
    let leading = match &item.kind {
        LauncherItemKind::Theme(_) | LauncherItemKind::DynamicPalette(_) => item
            .kind
            .palette_id()
            .and_then(|id| crate::theme_kit::PocketTheme::resolve_preview_id(s, id))
            .map(|palette| {
                super::appearance::launcher_swatch(&palette.spec, t)
                    .key(format!("launcher-swatch-{idx}"))
            })
            .unwrap_or_else(el),
        LauncherItemKind::Look(_) | LauncherItemKind::ServerLook(_) => {
            row().size(18.0, 18.0).center().child(
                icons::svg(
                    &icons::PALETTE,
                    15.0,
                    if selected { t.text } else { t.muted },
                )
                .a11y_hidden(),
            )
        }
        LauncherItemKind::Session(id) => {
            let color = if active_session == Some(*id) {
                t.brand
            } else if item.badge == "Working" {
                t.ok
            } else if selected {
                t.text
            } else {
                t.muted
            };
            row()
                .size(18.0, 18.0)
                .center()
                .child(icons::svg(&icons::CHAT, 15.0, color).a11y_hidden())
        }
        LauncherItemKind::Widget(id) => row()
            .size(18.0, 18.0)
            .center()
            .child(if s.widget_index.favorite(id) {
                icons::svg(&icons::STAR, 15.0, t.brand)
            } else {
                icons::svg(&icons::WIDGET, 15.0, t.muted)
            }),
        LauncherItemKind::NewSessionInFolder(_) => row()
            .size(18.0, 18.0)
            .center()
            .child(
                icons::svg(&icons::FOLDER, 15.0, if selected { t.text } else { t.muted })
                    .a11y_hidden(),
            ),
        LauncherItemKind::Action(id) => row()
            .size(18.0, 18.0)
            .center()
            .child(
                icons::svg(
                    action_icon(id),
                    15.0,
                    if selected { t.text } else { t.muted },
                )
                .a11y_hidden(),
            ),
    }
    .a11y_hidden();

    let mut name_parts: Vec<&str> = Vec::with_capacity(3);
    let title_trimmed = item.title.trim();
    if !title_trimmed.is_empty() {
        name_parts.push(title_trimmed);
    }
    let subtitle_trimmed = item.subtitle.trim();
    if !subtitle_trimmed.is_empty() {
        name_parts.push(subtitle_trimmed);
    }
    let badge_trimmed = item.badge.trim();
    if !badge_trimmed.is_empty() {
        name_parts.push(badge_trimmed);
    }
    let accessible_name = name_parts.join(", ");

    let mut text_row = row()
        .grow(1.0)
        .min_w(0.0)
        .gap(8.0)
        .items_center()
        .child(
            text(&item.title)
                .font(k.ty.body_medium)
                .color(if selected { t.text } else { t.body })
                .shrink()
                .min_w(0.0)
                .truncate(),
        );
    if !item.subtitle.is_empty() {
        text_row = text_row.child(
            text(&item.subtitle)
                .font(k.ty.ui)
                .color(t.muted)
                .grow(1.0)
                .min_w(0.0)
                .truncate()
                .a11y_hidden(),
        );
    }

    let item_press = item.clone();
    let item_key = item.clone();
    let hover_palette = item.kind.palette_id().map(str::to_owned);
    let hover_palette_leave = hover_palette.clone();

    let mut row_el = row()
        .key(launcher_row_key(idx, item))
        .role("option")
        .label(accessible_name)
        .a11y_selected(selected)
        .focusable(true)
        .tab_index(if selected { 0 } else { -1 })
        .w_full()
        .min_w(0.0)
        .min_h(46.0)
        .px(12.0)
        .py(8.0)
        .gap(10.0)
        .items_center()
        .radius(t.r_row)
        .fill(if selected {
            t.brand_soft
        } else {
            Color::TRANSPARENT
        })
        .border(
            1.0,
            if selected {
                t.brand.alpha(0.42)
            } else {
                Color::TRANSPARENT
            },
        )
        .hover_fill(if selected { t.brand_soft } else { k.c.hover })
        .press_fill(k.c.pressed)
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(move |st: &mut DesktopState, tx: &mut Tx| {
            execute_launcher_entry(st, &item_press, tx);
        })
        .on_hover_change(move |st: &mut DesktopState, inside: bool, _tx: &mut Tx| {
            if inside {
                st.app.launcher_selected = idx;
                if let Some(pal_id) = hover_palette.as_ref() {
                    st.app.preview_palette_id = Some(pal_id.clone());
                } else {
                    st.app.preview_palette_id = None;
                }
            } else if let Some(pal_id) = hover_palette_leave.as_ref()
                && st.app.preview_palette_id.as_deref() == Some(pal_id.as_str())
            {
                st.app.preview_palette_id = None;
            }
        })
        .on_key(move |st: &mut DesktopState, ev: &KeyEvent, tx: &mut Tx| {
            let no_mods = !ev.mods.alt && !ev.mods.ctrl && !ev.mods.cmd && !ev.mods.shift;
            if no_mods
                && (matches!(ev.key, Key::Enter)
                    || matches!(&ev.key, Key::Text(s) if s == " "))
            {
                execute_launcher_entry(st, &item_key, tx);
                return true;
            }
            let is_list_nav = (no_mods
                && matches!(
                    ev.key,
                    Key::Down | Key::Up | Key::Home | Key::End | Key::PageDown | Key::PageUp
                ))
                || is_ctrl_letter(ev, 'n')
                || is_ctrl_letter(ev, 'p')
                || is_ctrl_letter(ev, 'j');
            let prev_sel = st.app.launcher_selected;
            st.app.launcher_selected = idx;
            if handle_launcher_key(st, ev, tx) {
                if is_list_nav
                    && st.app.launcher_open
                    && st.launcher_route() == LauncherRoute::Main
                {
                    let list = launcher_visible_items(st);
                    if let Some(new_item) = list.get(st.app.launcher_selected) {
                        tx.focus(
                            launcher_row_key(st.app.launcher_selected, new_item),
                            true,
                        );
                    }
                }
                return true;
            }
            st.app.launcher_selected = prev_sel;
            false
        })
        .child(
            el()
                .w(3.0)
                .h(18.0)
                .radius(t.r_pill)
                .fill(if selected { t.brand } else { Color::TRANSPARENT })
                .a11y_hidden(),
        )
        .child(leading)
        .child(text_row);

    if !item.badge.is_empty() {
        row_el = row_el.child(render_launcher_badge(&item.badge, selected, k, t));
    }
    if matches!(item.kind, LauncherItemKind::Action("branch-picker")) {
        row_el = row_el.child(
            row()
                .size(18.0, 18.0)
                .center()
                .child(icons::svg(&icons::CHEVRON_RIGHT, 14.0, t.muted).a11y_hidden())
                .a11y_hidden(),
        );
    }

    kit_focus_ring(row_el, k)
}

fn render_scope_tab(
    scope: LauncherScope,
    idx: usize,
    active: bool,
    count: usize,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let prefix = scope.prefix();
    let visible_label = if prefix.is_empty() {
        format!("{} {}", scope.label(), count)
    } else {
        format!("{} {} {}", prefix, scope.label(), count)
    };
    let mut content = row()
        .key(format!("launcher-scope-{}", scope.label().to_ascii_lowercase()))
        .min_h(44.0)
        .min_w(44.0)
        .px(8.0)
        .gap(4.0)
        .items_center()
        .justify_center()
        .border_sides(
            [0.0, 0.0, 2.0, 0.0],
            if active { t.brand } else { Color::TRANSPARENT },
        );
    if !prefix.is_empty() {
        content = content.child(
            text(prefix)
                .font(k.ty.small.mono())
                .color(if active { t.brand } else { t.muted }),
        );
    }
    content = content
        .child(
            text(scope.label())
                .font(k.ty.ui_medium)
                .color(if active { t.text } else { t.muted }),
        )
        .child(
            text(count.to_string())
                .font(k.ty.small.mono())
                .color(if active { t.brand } else { t.faint }),
        );
    let scope_ref = scope;
    let tab = sheet_button_tx(content, visible_label, false, k, move |st, tx| {
        st.set_launcher_scope(scope_ref);
        tx.scroll_to_instant("launcher-results", 0.0, 0.0);
        tx.focus(LAUNCHER_INPUT_KEY, true);
    });
    tab.role("tab")
        .checked(active)
        .position_in_set(idx + 1, LauncherScope::ALL.len())
}

fn render_scope_rail(
    s: &DesktopState,
    query_text: &str,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let scope = s.launcher_scope();
    let mut tabs = row()
        .key("launcher-scope-tabs")
        .role("tablist")
        .label("Launcher scope")
        .orientation(Orientation::Horizontal)
        .min_w(0.0)
        .gap(4.0)
        .items_center();
    for (idx, &sc) in LauncherScope::ALL.iter().enumerate() {
        let count = scope_match_count(s, sc, query_text);
        tabs = tabs.child(render_scope_tab(sc, idx, sc == scope, count, k, t));
    }

    let mut rail = row()
        .key("launcher-scope-rail")
        .w_full()
        .min_w(0.0)
        .min_h(44.0)
        .px(12.0)
        .gap(12.0)
        .items_center()
        .justify_between()
        .fill(t.card)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(el().grow(1.0).min_w(0.0).child(tabs));

    let room = s.app.active_room();
    let branches = room.and_then(|r| r.branches.as_ref());
    if s.app.active_session.is_some()
        && let Some((label, detached)) = head_label(branches, room)
    {
        let folder = s
            .active_session_cwd()
            .map(|cwd| path_basename(&cwd).to_string())
            .filter(|folder| !folder.is_empty());
        let visible = match (folder, detached) {
            (Some(folder), true) => format!("{folder} · detached at {label}"),
            (Some(folder), false) => format!("{folder} · {label}"),
            (None, true) => format!("detached at {label}"),
            (None, false) => label,
        };
        let anchor_body = row()
            .key("launcher-branch-anchor")
            .min_h(44.0)
            .min_w(44.0)
            .max_w(240.0)
            .px(8.0)
            .gap(5.0)
            .items_center()
            .radius(t.r_row)
            .hover_fill(k.c.hover)
            .press_fill(k.c.pressed)
            .motion(motion::control())
            .child(icons::svg(&icons::BRANCH, 13.0, t.muted).a11y_hidden())
            .child(
                text(&visible)
                    .font(k.ty.ui)
                    .color(t.body)
                    .min_w(0.0)
                    .truncate(),
            );
        let anchor = sheet_button_tx(anchor_body, visible, false, k, move |st, tx| {
            st.enter_launcher_branches();
            tx.focus(LAUNCHER_BRANCH_INPUT_KEY, true);
        })
        .help("Switch branch");
        rail = rail.child(anchor);
    }
    rail
}

fn launcher_footer(
    hints: Vec<El>,
    status: String,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    row()
        .key("launcher-footer")
        .w_full()
        .min_w(0.0)
        .min_h(40.0)
        .px(16.0)
        .py(8.0)
        .gap(8.0)
        .items_center()
        .justify_between()
        .fill(t.card)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
        .child(
            row()
                .key("launcher-footer-keys")
                .grow(1.0)
                .min_w(0.0)
                .gap(10.0)
                .items_center()
                .flex_wrap()
                .children(hints),
        )
        .child(
            text(status)
                .key("launcher-footer-count")
                .font(k.ty.small.mono())
                .color(t.body)
                .shrink(),
        )
}

fn empty_results_state(
    title: &str,
    copy: &str,
    reset_label: &str,
    on_reset: impl Fn(&mut DesktopState, &mut Tx) + 'static,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let button = sheet_button_tx(
        row()
            .key("launcher-empty-reset")
            .min_h(44.0)
            .px(12.0)
            .items_center()
            .radius(t.r_control)
            .fill(t.card)
            .border(1.0, t.hair_strong)
            .hover_fill(k.c.hover)
            .press_fill(k.c.pressed)
            .motion(motion::control())
            .child(text(reset_label).font(k.ty.ui_medium).color(t.text)),
        reset_label,
        false,
        k,
        on_reset,
    );
    col()
        .key("launcher-empty")
        .w_full()
        .min_w(0.0)
        .px(20.0)
        .py(26.0)
        .gap(8.0)
        .items_center()
        .child(
            text(title)
                .key("launcher-empty-title")
                .font(k.ty.body_medium)
                .color(t.text)
                .flow(),
        )
        .child(
            text(copy)
                .key("launcher-empty-copy")
                .font(k.ty.ui)
                .color(t.muted)
                .flow(),
        )
        .child(button)
}

fn render_main_results(
    s: &DesktopState,
    view: &LauncherView,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let visible_len = view.visible.len();
    let selected = if visible_len == 0 {
        0
    } else {
        s.app.launcher_selected.min(visible_len - 1)
    };
    let mut list = col()
        .key("launcher-list")
        .w_full()
        .min_w(0.0)
        .px(12.0)
        .py(8.0)
        .gap(10.0);

    if view.visible.is_empty() {
        let (title, copy) = match view.scope {
            LauncherScope::All => (
                "No matching actions, sessions, or themes",
                "Try clearing the query or switching scope with Tab.",
            ),
            LauncherScope::Actions => (
                "No matching actions",
                "Try clearing the query or switching scope with Tab.",
            ),
            LauncherScope::Sessions => (
                "No matching sessions",
                "Try clearing the query or switching scope with Tab.",
            ),
            LauncherScope::Themes => (
                "No matching looks or palettes",
                "Try clearing the query or switching scope with Tab.",
            ),
        };
        list = list.child(empty_results_state(
            title,
            copy,
            "Reset filter",
            |st, tx| {
                st.set_launcher_scope(LauncherScope::All);
                st.clear_launcher_text();
                tx.scroll_to_instant("launcher-results", 0.0, 0.0);
                tx.focus(LAUNCHER_INPUT_KEY, true);
            },
            k,
            t,
        ));
    } else {
        let mut seen_labels: Vec<&'static str> = Vec::new();
        for (group_idx, group) in view.groups.iter().enumerate() {
            if group.entries.is_empty() {
                continue;
            }
            let slug = launcher_slug(group.label);
            let repeated = seen_labels.contains(&group.label);
            seen_labels.push(group.label);
            let group_key = if repeated {
                format!("launcher-group-{slug}-{group_idx}")
            } else {
                format!("launcher-group-{slug}")
            };
            let heading_key = if repeated {
                format!("launcher-group-heading-{slug}-{group_idx}")
            } else {
                format!("launcher-group-heading-{slug}")
            };
            let mut block = col().key(group_key).w_full().min_w(0.0).gap(2.0).child(
                text(group.label)
                    .key(heading_key)
                    .font(k.ty.small_medium)
                    .color(t.muted)
                    .px(8.0)
                    .py(4.0),
            );
            for &idx in &group.entries {
                let Some(item) = view.visible.get(idx) else {
                    continue;
                };
                block = block.child(render_launcher_row(idx, item, idx == selected, s, k, t));
            }
            list = list.child(block);
        }
        if view.total > visible_len {
            list = list.child(
                text(format!(
                    "Showing the first {visible_len} of {} results. Type to narrow the list.",
                    view.total
                ))
                .key("launcher-truncated-cue")
                .font(k.ty.small)
                .color(t.muted)
                .px(8.0)
                .py(6.0)
                .flow(),
            );
        }
    }

    col()
        .key("launcher-results")
        .w_full()
        .min_w(0.0)
        .h(LAUNCHER_RESULTS_HEIGHT)
        .shrink()
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .role("listbox")
        .label("Launcher results")
        .instant_changes()
        .child(list)
        .pocket_scroll_bar(k)
}

fn main_command_bar(
    s: &DesktopState,
    input_text: &str,
    selected_row_key: Option<String>,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let scope = s.launcher_scope();
    let placeholder = scope.placeholder();
    let mut bar = row()
        .key("launcher-command-bar")
        .w_full()
        .min_w(0.0)
        .min_h(58.0)
        .px(12.0)
        .py(7.0)
        .gap(8.0)
        .items_center()
        .fill(t.card_raised)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(
            row()
                .size(20.0, 20.0)
                .center()
                .child(icons::svg(&icons::SEARCH, 17.0, t.muted).a11y_hidden())
                .a11y_hidden(),
        );

    if scope != LauncherScope::All {
        bar = bar.child(scope_chip(
            "launcher-scope-chip",
            scope.token_label(),
            true,
            k,
            t,
            |st, tx| {
                st.set_launcher_scope(LauncherScope::All);
                tx.focus(LAUNCHER_INPUT_KEY, true);
            },
        ));
    }

    let search_input = TextInput::new(&s.launcher_edit)
        .placeholder(placeholder)
        .label("Search actions, sessions, or themes")
        .width(None)
        .height(44.0)
        .plain()
        .text_style(k.text(TextStyle::new(15.0, 440.0).lh(22.0)))
        .autofocus()
        .active_descendant(selected_row_key.clone())
        .on_edit(|st: &mut DesktopState| &mut st.launcher_edit)
        .on_change(|st: &mut DesktopState, tx: &mut Tx| {
            st.on_launcher_edit_changed();
            tx.scroll_to_instant("launcher-results", 0.0, 0.0);
        })
        .on_submit(|st: &mut DesktopState, tx: &mut Tx| {
            let view = build_launcher_view(st);
            if view.visible.is_empty() {
                return;
            }
            let idx = st.app.launcher_selected.min(view.visible.len() - 1);
            if let Some(item) = view.visible.get(idx) {
                execute_launcher_entry(st, item, tx);
            }
        })
        .on_key_preview(handle_launcher_input_key)
        .build(k);

    bar = bar.child(
        el()
            .key(LAUNCHER_INPUT_KEY)
            .grow(1.0)
            .min_w(0.0)
            .child(search_input),
    );

    let mut end = row().gap(4.0).items_center();
    if !input_text.is_empty() {
        end = end.child(icon_button(
            "launcher-clear",
            &icons::CLOSE,
            "Clear query",
            k,
            t,
            |st, tx| {
                st.clear_launcher_text();
                tx.scroll_to_instant("launcher-results", 0.0, 0.0);
                tx.focus(LAUNCHER_INPUT_KEY, true);
            },
        ));
    }
    end = end
        .child(
            row()
                .px(6.0)
                .py(2.0)
                .items_center()
                .radius(t.r_row)
                .border(1.0, t.hair_strong)
                .fill(t.card)
                .a11y_hidden()
                .child(
                    text(format_shortcut_keys("Mod K"))
                        .font(k.ty.small.mono())
                        .color(t.muted),
                ),
        )
        .child(icon_button(
            "launcher-close",
            &icons::CLOSE,
            "Close launcher",
            k,
            t,
            |st, _tx| st.close_launcher(false),
        ));
    bar.child(end)
}

fn branch_command_bar(
    s: &DesktopState,
    query: &str,
    active_row: Option<String>,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let fallback = rune::TextEdit::default();
    let edit_ref = s
        .surface_text_edits
        .get(KEY_BRANCH_SEARCH)
        .unwrap_or(&fallback);
    let search_input = TextInput::new(edit_ref)
        .placeholder("Filter or create branch…")
        .label("Filter or create git branch")
        .width(None)
        .height(44.0)
        .plain()
        .text_style(k.text(TextStyle::new(15.0, 440.0).lh(22.0)))
        .autofocus()
        .auto_complete(AutoComplete::List)
        .active_descendant(active_row)
        .on_edit(|st: &mut DesktopState| {
            st.surface_text_edits
                .entry(KEY_BRANCH_SEARCH.to_string())
                .or_default()
        })
        .on_change(|st: &mut DesktopState, tx: &mut Tx| {
            set_branch_selected(st, 0);
            tx.scroll_to_instant("launcher-results", 0.0, 0.0);
        })
        .on_submit(|st: &mut DesktopState, _tx: &mut Tx| {
            submit_selected_branch_mode(st, BranchPickerMode::InPlace);
        })
        .on_key_preview(handle_branch_input_key)
        .build(k);

    let mut end = row().gap(4.0).items_center();
    if !query.is_empty() {
        end = end.child(icon_button(
            "launcher-branch-clear",
            &icons::CLOSE,
            "Clear branch filter",
            k,
            t,
            |st, tx| {
                if let Some(ed) = st.surface_text_edits.get_mut(KEY_BRANCH_SEARCH) {
                    ed.clear();
                }
                set_branch_selected(st, 0);
                tx.scroll_to_instant("launcher-results", 0.0, 0.0);
                tx.focus(LAUNCHER_BRANCH_INPUT_KEY, true);
            },
        ));
    }
    end = end.child(icon_button(
        "launcher-close",
        &icons::CLOSE,
        "Close launcher",
        k,
        t,
        |st, _tx| st.close_launcher(false),
    ));

    row()
        .key("launcher-command-bar")
        .w_full()
        .min_w(0.0)
        .min_h(58.0)
        .px(12.0)
        .py(7.0)
        .gap(8.0)
        .items_center()
        .fill(t.card_raised)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(icon_button(
            "launcher-branch-back",
            &icons::ARROW_LEFT,
            "Back to command launcher",
            k,
            t,
            |st, tx| {
                st.leave_launcher_branches();
                tx.focus(LAUNCHER_INPUT_KEY, true);
            },
        ))
        .child(scope_chip(
            "launcher-branch-token",
            "Switch branch",
            false,
            k,
            t,
            |st, tx| {
                st.leave_launcher_branches();
                tx.focus(LAUNCHER_INPUT_KEY, true);
            },
        ))
        .child(
            el()
                .key(LAUNCHER_BRANCH_INPUT_KEY)
                .grow(1.0)
                .min_w(0.0)
                .child(search_input),
        )
        .child(end)
}

fn render_branches_route(
    s: &DesktopState,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let room = s.app.active_room();
    let cid = room.map(|r| r.header.id);
    let branches = room.and_then(|r| r.branches.as_ref());
    let blocked = room.and_then(|r| why_not(s, r));
    let query = branch_search_query(s).to_string();
    let head = head_label(branches, room);
    let rows: Vec<BranchRow> = branches
        .map(|br| build_rows(br, &query))
        .unwrap_or_default();
    let row_count = rows.len();
    let selected = if row_count == 0 {
        0
    } else {
        branch_selected_index(s).min(row_count - 1)
    };
    let from_label = head
        .as_ref()
        .map_or("HEAD", |(label, _)| label.as_str())
        .to_string();

    let mut card = col()
        .key("launcher-card")
        .w_full()
        .min_w(0.0)
        .min_h(0.0)
        .child(branch_command_bar(s, &query, active_row_key(s), k, t));

    if let Some(reason) = blocked {
        card = card.child(
            col()
                .key("branch-picker-blocked")
                .w_full()
                .px(16.0)
                .py(8.0)
                .fill(t.warn_soft)
                .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
                .child(text(reason).font(k.ty.small).color(t.warn).flow()),
        );
    }

    if let Some(br) = branches
        && let Some(line) = uncommitted_line(br.changed)
    {
        let head_readout = head.as_ref().map(|(label, detached)| {
            if *detached {
                format!("detached at {label}")
            } else {
                format!("on {label}")
            }
        });
            let mut strip = row()
                .key("launcher-branch-strip")
                .w_full()
                .min_w(0.0)
                .px(16.0)
                .py(8.0)
                .gap(8.0)
                .items_center()
                .justify_between()
                .fill(t.card)
                .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
                .child(
                    row()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(6.0)
                        .items_center()
                        .child(icons::svg(&icons::FILE, 14.0, t.muted).a11y_hidden())
                        .child(
                            text(line)
                                .font(k.ty.ui)
                                .color(t.body)
                                .truncate(),
                        ),
                );
        if let Some(readout) = head_readout {
            strip = strip.child(
                text(readout)
                    .font(k.ty.small.mono())
                    .color(t.body)
                    .shrink(),
            );
        }
        card = card.child(strip);
    }

    let mut list = col()
        .key("branch-picker-list")
        .w_full()
        .min_w(0.0)
        .px(12.0)
        .py(8.0)
        .gap(2.0);

    match (cid, branches) {
        (Some(id), Some(br)) => {
            if rows.is_empty() {
                let empty_msg = if query.trim().is_empty() {
                    "No branches found.".to_string()
                } else {
                    format!("No branch matches “{}”.", query.trim())
                };
                list = list.child(
                    empty_results_state(
                        &empty_msg,
                        "Type a valid branch name to create one from the current HEAD.",
                        "Reset filter",
                        |st, tx| {
                            if let Some(ed) = st.surface_text_edits.get_mut(KEY_BRANCH_SEARCH) {
                                ed.clear();
                            }
                            set_branch_selected(st, 0);
                            tx.scroll_to_instant("launcher-results", 0.0, 0.0);
                            tx.focus(LAUNCHER_BRANCH_INPUT_KEY, true);
                        },
                        k,
                        t,
                    )
                    .key("branch-empty-no-match"),
                );
            } else {
                let mut last_kind: u8 = 0;
                for (idx, row_item) in rows.iter().enumerate() {
                    let kind = match row_item {
                        BranchRow::Local { .. } => 1,
                        BranchRow::Remote { .. } => 2,
                        BranchRow::Create { .. } => 3,
                    };
                    if kind != last_kind {
                        last_kind = kind;
                        let heading = match kind {
                            1 => "LOCAL BRANCHES",
                            2 => "REMOTE",
                            _ => "CREATE",
                        };
                        list = list.child(
                            text(heading)
                                .key(format!("launcher-branch-heading-{kind}"))
                                .font(k.ty.small_medium)
                                .color(t.muted)
                                .px(8.0)
                                .py(4.0),
                        );
                    }
                    list = list.child(render_branch_row_inline(
                        id,
                        row_item,
                        idx == selected,
                        blocked,
                        &from_label,
                        br.changed,
                        k,
                        t,
                    ));
                }
                if br.more > 0 {
                    list = list.child(
                        text(format!("{} older branches are not listed.", br.more))
                            .key("branch-more")
                            .font(k.ty.small)
                            .color(t.faint)
                            .px(8.0)
                            .py(6.0)
                            .flow(),
                    );
                }
            }
        }
        (Some(_), None) => {
            list = list.child(
                col()
                    .key("branch-empty-loading")
                    .w_full()
                    .py(24.0)
                    .items_center()
                    .child(text("Asking git…").font(k.ty.small).color(t.muted)),
            );
        }
        (None, _) => {
            list = list.child(
                col()
                    .key("branch-empty-no-session")
                    .w_full()
                    .py(24.0)
                    .items_center()
                    .child(
                        text("Open a session to switch git branches.")
                            .font(k.ty.small)
                            .color(t.muted),
                    ),
            );
        }
    }

    let results = col()
        .key("launcher-results")
        .w_full()
        .min_w(0.0)
        .h(LAUNCHER_RESULTS_HEIGHT)
        .shrink()
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .role("listbox")
        .label("Branches")
        .instant_changes()
        .child(list)
        .pocket_scroll_bar(k);

    let status = if branches.is_none() && cid.is_some() {
        "Loading branches…".to_string()
    } else {
        format!("{row_count} {}", if row_count == 1 { "item" } else { "items" })
    };
    let footer = launcher_footer(
        vec![
            footer_hint("↑↓", "select", k, t),
            footer_hint("↵", "checkout", k, t),
            footer_hint("Esc", "back", k, t),
        ],
        status,
        k,
        t,
    );

    card.child(results).child(footer)
}

pub(super) fn push_launcher(
    overlays: &mut Vec<El>,
    s: &DesktopState,
    k: &Kit,
    t: &PocketTokens,
    _geometry: super::OverlayGeometry,
) {
    let card = if s.launcher_route() == LauncherRoute::Branches {
        render_branches_route(s, k, t)
    } else {
        let view = build_launcher_view(s);
        let text = s.launcher_text();
        let selected_row_key = view
            .visible
            .get(
                if view.visible.is_empty() {
                    0
                } else {
                    s.app.launcher_selected.min(view.visible.len() - 1)
                },
            )
            .map(|item| {
                launcher_row_key(
                    s.app.launcher_selected.min(view.visible.len() - 1),
                    item,
                )
            });
        let results = render_main_results(s, &view, k, t);
        let status = if view.total > view.visible.len() {
            format!("{} of {} items", view.visible.len(), view.total)
        } else {
            format!(
                "{} {}",
                view.visible.len(),
                if view.visible.len() == 1 { "item" } else { "items" }
            )
        };
        let tab_label = if s.launcher_edit.focused {
            "scope"
        } else {
            "next"
        };
        let esc_label = if s.launcher_scope() != LauncherScope::All && text.trim().is_empty() {
            "back"
        } else {
            "close"
        };
        let footer = launcher_footer(
            vec![
                footer_hint("↑↓", "navigate", k, t),
                footer_hint("↵", "run", k, t),
                footer_hint("Tab", tab_label, k, t),
                footer_hint("Esc", esc_label, k, t),
            ],
            status,
            k,
            t,
        );
        col()
            .key("launcher-card")
            .w_full()
            .min_w(0.0)
            .min_h(0.0)
            .child(main_command_bar(s, &text, selected_row_key, k, t))
            .child(render_scope_rail(s, &text, k, t))
            .child(results)
            .child(footer)
    };

    push_modal(overlays, "launcher", 680.0, 800.0, true, t, card, |st| {
        st.close_launcher(false);
    });
}

#[cfg(test)]
mod b225b_tests {
    use tokio::sync::mpsc;

    use pp_protocol::types::{BranchStatus, ConversationHeader, SessionListItem, TurnsState};
    use pp_state::{ActiveModal, AppAction, InspectorTab, LauncherItemKind, PeopleTab, RoomState};
    use rune::{Env, Key, KeyEvent, Mods, Runtime};
    use serde_json::json;

    use super::*;
    use crate::app_state::{Overlay, WorkspaceBoard};
    use crate::text_flow::check::assert_no_horizontal_overflow;
    use crate::worker::BackendCommand;

    fn make_launcher_state() -> (DesktopState, mpsc::UnboundedReceiver<BackendCommand>) {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.app.server_url = "http://127.0.0.1:4242".into();
        st.app.connection_id = Some("conn-b225b".into());
        st.app.user.id = "u-jordan".into();
        st.app.user.role = "owner".into();
        st.app.server_meta.home = Some("/home/user".into());
        st.app.server_meta.supervised = true;
        st.app.server_meta.pip = true;
        st.app.server_meta.worktrees_enabled = true;
        st.app.server_meta.extensions = vec![
            "pocket-plan".into(),
            "pocket-schedules".into(),
            "pocket-triggers".into(),
            "pocket-browser".into(),
            "pocket-memory".into(),
            "pocket-gallery".into(),
            "session-tags".into(),
            "session-cleanup".into(),
            "ask-someone".into(),
            "pocket-artifacts".into(),
            "pocket-background".into(),
            "pocket-subagents".into(),
            "pocket-antigravity".into(),
        ];
        st.app.server_meta.extra.insert("collab".into(), json!(2));
        st.app
            .server_meta
            .extra
            .insert("refreshModels".into(), json!(true));
        st.app.folder_favorites = vec![
            "/home/user/src/alpha".into(),
            "/home/user/work/alpha".into(),
        ];
        let (tx, rx) = mpsc::unbounded_channel();
        st.cmd_tx = Some(tx);
        (st, rx)
    }

    fn drain(rx: &mut mpsc::UnboundedReceiver<BackendCommand>) -> Vec<BackendCommand> {
        let mut out = Vec::new();
        while let Ok(cmd) = rx.try_recv() {
            out.push(cmd);
        }
        out
    }

    fn run_rt(st: DesktopState, size: (f32, f32)) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(st, crate::ui::render_root, size, Env::new(true, 1.0));
        rt.on_key = Some(crate::keys::on_key);
        rt.frame(0.0);
        rt.frame(0.016);
        rt
    }

    #[test]
    fn b225b_x17_pagedown_and_ctrl_n_move_selection() {
        let (mut st, _rx) = make_launcher_state();
        st.open_launcher(">");
        let total = query_launcher_augmented(&st, ">").len().min(LAUNCHER_MAX_VISIBLE);
        assert!(
            total >= 20,
            "expected at least 20 launcher actions, got {total}"
        );

        let mut rt = run_rt(st, (1280.0, 820.0));
        assert_eq!(rt.state.app.launcher_selected, 0);

        // Ctrl+N moves down by 1 and must NOT open NewSession modal via global shortcut capture
        let ctrl_n = KeyEvent {
            key: Key::Text("n".into()),
            mods: Mods {
                ctrl: true,
                ..Mods::NONE
            },
        };
        let mut captured = false;
        rt.update(|s, tx| {
            captured = crate::keys::on_key_capture(s, &ctrl_n, tx);
        });
        assert!(
            !captured,
            "on_key_capture must yield Ctrl+N while the launcher is open"
        );
        rt.key(ctrl_n);
        rt.frame(0.032);
        assert!(rt.state.app.launcher_open, "Ctrl+N must keep launcher open");
        assert_eq!(
            rt.state.app.active_modal, None,
            "Ctrl+N must not hijack into NewSession while launcher is open"
        );
        assert_eq!(rt.state.app.launcher_selected, 1);

        // Ctrl+J moves down by 1
        rt.key(KeyEvent {
            key: Key::Text("j".into()),
            mods: Mods {
                ctrl: true,
                ..Mods::NONE
            },
        });
        rt.frame(0.048);
        assert_eq!(rt.state.app.launcher_selected, 2);

        // Ctrl+P moves up by 1
        rt.key(KeyEvent {
            key: Key::Text("p".into()),
            mods: Mods {
                ctrl: true,
                ..Mods::NONE
            },
        });
        rt.frame(0.064);
        assert_eq!(rt.state.app.launcher_selected, 1);

        // PageDown moves by one page (8)
        rt.key(KeyEvent {
            key: Key::PageDown,
            mods: Mods::NONE,
        });
        rt.frame(0.080);
        assert_eq!(rt.state.app.launcher_selected, 1 + LAUNCHER_PAGE_STEP);

        // Second PageDown moves by another page
        rt.key(KeyEvent {
            key: Key::PageDown,
            mods: Mods::NONE,
        });
        rt.frame(0.096);
        assert_eq!(
            rt.state.app.launcher_selected,
            (1 + 2 * LAUNCHER_PAGE_STEP).min(total - 1)
        );

        // PageUp moves back by one page
        let before_up = rt.state.app.launcher_selected;
        rt.key(KeyEvent {
            key: Key::PageUp,
            mods: Mods::NONE,
        });
        rt.frame(0.112);
        assert_eq!(
            rt.state.app.launcher_selected,
            before_up.saturating_sub(LAUNCHER_PAGE_STEP)
        );

        // PageUp from near top clamps to 0
        rt.state.app.launcher_selected = 3;
        rt.key(KeyEvent {
            key: Key::PageUp,
            mods: Mods::NONE,
        });
        rt.frame(0.128);
        assert_eq!(rt.state.app.launcher_selected, 0);

        // Ctrl+P from 0 wraps to last item
        rt.key(KeyEvent {
            key: Key::Text("p".into()),
            mods: Mods {
                ctrl: true,
                ..Mods::NONE
            },
        });
        rt.frame(0.144);
        assert_eq!(rt.state.app.launcher_selected, total - 1);
    }

    #[test]
    fn b225b_p031_session_creation_and_navigation_actions_dispatch_expected_app_actions() {
        let (mut st, mut rx) = make_launcher_state();

        // New session here
        st.run_named_action("new-session-here");
        let cmds = drain(&mut rx);
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::App(AppAction::CreateSession { cwd, title: None, worktree: false })
                    if cwd == "/home/user/Development/pi-pocket-rune"
            )),
            "new-session-here must dispatch CreateSession in active cwd; got {cmds:?}"
        );

        // New session in <favorite>
        st.open_launcher(">work/alpha");
        let items = query_launcher_augmented(&st, ">work/alpha");
        let fav_idx = items
            .iter()
            .position(|i| matches!(&i.kind, LauncherItemKind::NewSessionInFolder(p) if p == "/home/user/work/alpha"))
            .expect("expected favorite folder item for /home/user/work/alpha");
        st.execute_launcher_item(fav_idx);
        let cmds = drain(&mut rx);
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::App(AppAction::CreateSession { cwd, title: None, worktree: false })
                    if cwd == "/home/user/work/alpha"
            )),
            "New session in <favorite> must dispatch CreateSession for favorite path; got {cmds:?}"
        );

        // All sessions (go-home)
        st.run_named_action("go-home");
        assert_eq!(st.app.active_session, None);
        let cmds = drain(&mut rx);
        assert!(
            cmds.iter()
                .any(|c| matches!(c, BackendCommand::App(AppAction::SwitchSession(None)))),
            "go-home must dispatch SwitchSession(None); got {cmds:?}"
        );
    }

    #[test]
    fn b225b_p031_session_state_actions_dispatch_expected_app_actions() {
        let (mut st, mut rx) = make_launcher_state();
        let cid = st.app.active_session.unwrap();

        // Take turns
        st.run_named_action("toggle-turns");
        let cmds = drain(&mut rx);
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::App(AppAction::TurnsAction { id, action })
                    if *id == cid && action == "on"
            )),
            "toggle-turns must dispatch TurnsAction(on); got {cmds:?}"
        );

        // Rename session opens SessionActions overlay (with inline rename field)
        st.run_named_action("rename-session");
        assert_eq!(st.overlay, Some(Overlay::SessionActions { session_id: cid }));
        st.overlay = None;

        // Pin / unpin
        let was_pinned = st.app.pinned_sessions.contains(&cid);
        st.run_named_action("toggle-pin");
        assert_eq!(st.app.pinned_sessions.contains(&cid), !was_pinned);
        st.run_named_action("toggle-pin");
        assert_eq!(st.app.pinned_sessions.contains(&cid), was_pinned);

        // Watch pull request
        st.run_named_action("watch-pr");
        let cmds = drain(&mut rx);
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::WatchPr { id, pr: None, .. } if *id == cid
            )),
            "watch-pr must send BackendCommand::WatchPr; got {cmds:?}"
        );

        // Export as Markdown
        st.run_named_action("export-markdown");
        let cmds = drain(&mut rx);
        assert!(
            cmds.iter()
                .any(|c| matches!(c, BackendCommand::ExportMarkdown { id } if *id == cid)),
            "export-markdown must send BackendCommand::ExportMarkdown; got {cmds:?}"
        );

        // Archive session
        st.run_named_action("toggle-archive");
        let cmds = drain(&mut rx);
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::App(AppAction::UpdateSession {
                    id,
                    title: None,
                    archived: Some(true),
                }) if *id == cid
            )),
            "toggle-archive must dispatch UpdateSession(archived=true); got {cmds:?}"
        );

        // Mark unread sets unread mark and switches to Home
        st.run_named_action("mark-unread");
        assert!(st.app.seen_clock.is_unread(cid));
        assert_eq!(st.app.active_session, None);
        let cmds = drain(&mut rx);
        assert!(
            cmds.iter()
                .any(|c| matches!(c, BackendCommand::App(AppAction::SwitchSession(None)))),
            "mark-unread must dispatch SwitchSession(None); got {cmds:?}"
        );

        // Mark read clears unread mark
        st.app.active_session = Some(cid);
        st.run_named_action("mark-read");
        assert!(!st.app.seen_clock.is_unread(cid));
    }

    #[test]
    fn b225b_p031_workspace_and_inspector_actions_open_expected_surfaces() {
        let (mut st, mut rx) = make_launcher_state();
        let cid = st.app.active_session.unwrap();

        // Working directory (change-cwd) opens change-folder mode on Overlay::Worktree
        st.run_named_action("change-cwd");
        assert_eq!(st.change_folder_session, Some(cid));
        assert_eq!(st.overlay, Some(Overlay::Worktree));
        let cmds = drain(&mut rx);
        assert!(
            cmds.iter()
                .any(|c| matches!(c, BackendCommand::App(AppAction::BrowseFs { .. }))),
            "change-cwd must dispatch BrowseFs; got {cmds:?}"
        );

        // Worktree clears change-folder mode and loads worktree preview
        st.run_named_action("worktree-info");
        assert_eq!(st.change_folder_session, None);
        assert_eq!(st.overlay, Some(Overlay::Worktree));
        let cmds = drain(&mut rx);
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::LoadWorktreePreview { conv_id: Some(id), .. } if *id == cid
            )),
            "worktree-info must send LoadWorktreePreview; got {cmds:?}"
        );

        // Project trust opens Overlay::Trust and loads trust
        st.run_named_action("trust");
        assert_eq!(st.overlay, Some(Overlay::Trust));
        let cmds = drain(&mut rx);
        assert!(
            cmds.iter()
                .any(|c| matches!(c, BackendCommand::LoadTrust { id } if *id == cid)),
            "trust must send LoadTrust; got {cmds:?}"
        );

        // Chat with people here selects PeopleTab::Chat and opens People inspector
        st.app.people_tab = PeopleTab::Notes;
        st.run_named_action("chat-people");
        assert_eq!(st.app.people_tab, PeopleTab::Chat);
        assert_eq!(st.app.inspector, InspectorTab::People);

        // Running now and Subagents boards toggle on and off
        st.run_named_action("running-board");
        assert_eq!(st.workspace_board, Some(WorkspaceBoard::Running));
        st.run_named_action("running-board");
        assert_eq!(st.workspace_board, None);

        st.run_named_action("subagents-board");
        assert_eq!(st.workspace_board, Some(WorkspaceBoard::Subagents));
        st.run_named_action("subagents-board");
        assert_eq!(st.workspace_board, None);
    }

    #[test]
    fn b225b_p031_owner_and_server_actions_dispatch_expected_app_actions() {
        let (mut st, mut rx) = make_launcher_state();

        // Default model opens Settings + Default model picker + LoadProviders
        st.run_named_action("default-model");
        assert_eq!(st.app.active_modal, Some(ActiveModal::Settings));
        let cmds = drain(&mut rx);
        assert!(
            cmds.iter()
                .any(|c| matches!(c, BackendCommand::App(AppAction::LoadProviders))),
            "default-model must dispatch LoadProviders; got {cmds:?}"
        );
        st.reset_settings_workspace_after_close();

        // Refresh models dispatches AppAction::RefreshModels
        st.run_named_action("refresh-models");
        let cmds = drain(&mut rx);
        assert!(
            cmds.iter()
                .any(|c| matches!(c, BackendCommand::App(AppAction::RefreshModels))),
            "refresh-models must dispatch RefreshModels; got {cmds:?}"
        );

        // Find extensions opens Extensions on Discover tab (1) and loads gallery
        st.run_named_action("find-extensions");
        assert_eq!(st.app.active_modal, Some(ActiveModal::Extensions));
        assert_eq!(st.ext_tab, 1);
        let cmds = drain(&mut rx);
        assert!(
            cmds.iter()
                .any(|c| matches!(c, BackendCommand::App(AppAction::LoadGallery { .. }))),
            "find-extensions must dispatch LoadGallery; got {cmds:?}"
        );

        // Restart server dispatches AppAction::RestartServer
        st.run_named_action("restart-server");
        let cmds = drain(&mut rx);
        assert!(
            cmds.iter()
                .any(|c| matches!(c, BackendCommand::App(AppAction::RestartServer))),
            "restart-server must dispatch RestartServer; got {cmds:?}"
        );
    }

    #[test]
    fn b225b_p031_launcher_rows_have_option_role_accessible_name_keyboard_and_no_overflow() {
        let (mut st, mut rx) = make_launcher_state();
        // Add a very long session title and long favorite folder path to stress truncation
        let long_path = "/home/user/very/deeply/nested/workspace/directory/with-a-very-long-repository-name-for-overflow-testing";
        st.app.folder_favorites.push(long_path.into());
        st.app.sessions.push(SessionListItem {
            id: 999,
            title: Some(
                "Super long session title that would overflow a 600px launcher card if not truncated cleanly"
                    .into(),
            ),
            cwd: long_path.into(),
            ..Default::default()
        });
        if let Some(cid) = st.app.active_session {
            st.app.rooms.entry(cid).or_insert_with(|| RoomState {
                header: ConversationHeader {
                    id: cid,
                    kind: "session".into(),
                    cwd: long_path.into(),
                    ..Default::default()
                },
                branch: Some(BranchStatus::Branch {
                    branch: "feat/extremely-long-git-branch-name-to-verify-truncation".into(),
                }),
                turns: TurnsState::default(),
                ..Default::default()
            });
        }

        // 1. Verify Home hides session-only parity actions in query_launcher_augmented too
        let mut home_st = DesktopState::new_with_demo(None, None, true);
        home_st.apply_scene("home");
        let home_items = query_launcher_augmented(&home_st, ">");
        for hidden in [
            "action:design",
            "action:find",
            "action:export-markdown",
            "action:trust",
            "action:worktree-info",
            "action:edit-tags",
            "action:history-search",
        ] {
            assert!(
                !home_items.iter().any(|i| i.id == hidden),
                "Home augmented launcher must hide `{hidden}`"
            );
        }

        // 2. Render launcher at standard & compact viewports and verify a11y + no horizontal overflow
        st.open_launcher(">");
        for viewport in [(1440.0, 900.0), (800.0, 560.0)] {
            let rt = run_rt(make_launcher_state_with_long_items(), viewport);
            assert!(
                rt.duplicate_keys().is_empty(),
                "launcher must have no duplicate keys"
            );
            assert_no_horizontal_overflow(&rt, "launcher-panel", "B2-25b launcher");

            let tree = rt.elements();
            let rows: Vec<_> = tree
                .iter()
                .filter(|n| {
                    !n.exiting
                        && n.key
                            .as_deref()
                            .is_some_and(|k| k.starts_with("launcher-row-"))
                })
                .collect();
            assert!(
                rows.len() >= 25,
                "expected >= 25 rendered launcher rows, got {}",
                rows.len()
            );
            for r in &rows {
                assert_eq!(
                    r.role, "option",
                    "every launcher row must have role=option: {:?}",
                    r.key
                );
                let name = r
                    .accessible_name
                    .as_deref()
                    .or(r.label.as_deref())
                    .unwrap_or("");
                assert!(
                    !name.trim().is_empty(),
                    "every launcher row must have a non-empty accessible name: {:?}",
                    r.key
                );
                assert!(
                    r.focusable,
                    "every launcher row must be keyboard focusable: {:?}",
                    r.key
                );
            }

            let scope_tabs: Vec<_> = tree
                .iter()
                .filter(|n| {
                    !n.exiting
                        && n.key
                            .as_deref()
                            .is_some_and(|k| k.starts_with("launcher-scope-"))
                            && n.role == "tab"
                })
                .collect();
            assert_eq!(scope_tabs.len(), 4);
            for p in &scope_tabs {
                assert_eq!(p.role, "tab");
                assert!(p.focusable);
            }
        }

        // 3. Keyboard activation executes action (copy-folder-path via Enter on search input)
        st.open_launcher(">copy folder path");
        let mut rt = run_rt(st, (1280.0, 820.0));
        rt.key(KeyEvent {
            key: Key::Enter,
            mods: Mods::NONE,
        });
        rt.frame(0.032);
        assert!(
            !rt.state.app.launcher_open,
            "Enter must execute and close launcher"
        );
        assert!(
            rt.state
                .app
                .notices
                .iter()
                .any(|n| n.message.contains("Copied the folder path")),
            "copy-folder-path must push confirmation notice; got {:?}",
            rt.state.app.notices
        );

        // 4. Keyboard activation on a focused launcher row (copy-session-link via Space)
        rt.state.open_launcher(">copy link to this session");
        rt.frame(0.048);
        rt.focus_by_role("option", "Copy link to this session");
        rt.frame(0.064);
        rt.key(KeyEvent {
            key: Key::Text(" ".into()),
            mods: Mods::NONE,
        });
        rt.frame(0.080);
        assert!(
            !rt.state.app.launcher_open,
            "Space on a focused launcher row must execute and close launcher"
        );
        assert!(
            rt.state
                .app
                .notices
                .iter()
                .any(|n| n.message == "Link copied."),
            "copy-session-link must push Link copied. notice; got {:?}",
            rt.state.app.notices
        );
        let _ = drain(&mut rx);
    }

    fn make_launcher_state_with_long_items() -> DesktopState {
        let (mut st, _rx) = make_launcher_state();
        let long_path = "/home/user/very/deeply/nested/workspace/directory/with-a-very-long-repository-name-for-overflow-testing";
        st.app.folder_favorites.push(long_path.into());
        st.open_launcher(">");
        st
    }

    #[inline(never)]
    fn assert_cleanup_visibility_for_role(role: &str, expect_visible: bool) {
        let (mut st, _rx) = make_launcher_state();
        st.app.user.role = role.into();

        for query in [">", ">cleanup", "Clean up archived", "cleanup"] {
            let state_items = query_launcher(&st.app, query);
            let aug_items = query_launcher_augmented(&st, query);
            let in_state = state_items
                .iter()
                .any(|it| matches!(it.kind, LauncherItemKind::Action("cleanup")));
            let in_aug = aug_items
                .iter()
                .any(|it| matches!(it.kind, LauncherItemKind::Action("cleanup")));
            assert_eq!(
                in_state, expect_visible,
                "X-221: query_launcher({query:?}) for role={role:?} expected cleanup={expect_visible}"
            );
            assert_eq!(
                in_aug, expect_visible,
                "X-221: query_launcher_augmented({query:?}) for role={role:?} expected cleanup={expect_visible}"
            );
        }

        // Slash autocomplete for /cleanup
        st.composer_edit.replace_text("/cleanup");
        let mut rt = run_rt(st, (1280.0, 820.0));
        let slash_shown = rt
            .elements()
            .iter()
            .any(|e| !e.exiting && e.key.as_deref() == Some("ac-slash-cleanup"));
        assert_eq!(
            slash_shown, expect_visible,
            "X-221: /cleanup slash autocomplete for role={role:?} expected visible={expect_visible}"
        );

        // Executing /cleanup directly
        let handled = rt.state.execute_slash_command("/cleanup");
        assert_eq!(
            handled, expect_visible,
            "X-221: execute_slash_command('/cleanup') for role={role:?} expected handled={expect_visible}"
        );
        assert_eq!(
            rt.state.overlay == Some(Overlay::SessionCleanup),
            expect_visible,
            "X-221: /cleanup overlay open for role={role:?} expected {expect_visible}"
        );
    }

    #[test]
    fn t99_x221_guest_has_no_cleanup_action() {
        assert_cleanup_visibility_for_role("guest", false);
        assert_cleanup_visibility_for_role("viewer", false);
        assert_cleanup_visibility_for_role("editor", false);
        assert_cleanup_visibility_for_role("owner", true);
    }

    #[inline(never)]
    fn t117_assert_updates_visibility_for_role(role: &str, expect_visible: bool) {
        let (mut st, _rx) = make_launcher_state();
        st.app.user.role = role.into();

        for query in [">", ">updates", "Update Pi Pocket", "updates"] {
            let aug_items = query_launcher_augmented(&st, query);
            let in_aug = aug_items
                .iter()
                .any(|it| matches!(it.kind, LauncherItemKind::Action("updates")));
            assert_eq!(
                in_aug, expect_visible,
                "X-255: query_launcher_augmented({query:?}) for role={role:?} expected updates={expect_visible}"
            );
        }

        // Slash autocomplete for /updates
        st.composer_edit.replace_text("/updates");
        let mut rt = run_rt(st, (1280.0, 820.0));
        let slash_shown = rt
            .elements()
            .iter()
            .any(|e| !e.exiting && e.key.as_deref() == Some("ac-slash-updates"));
        assert_eq!(
            slash_shown, expect_visible,
            "X-255: /updates slash autocomplete for role={role:?} expected visible={expect_visible}"
        );

        // Executing /updates directly
        let handled = rt.state.execute_slash_command("/updates");
        assert_eq!(
            handled, expect_visible,
            "X-255: execute_slash_command('/updates') for role={role:?} expected handled={expect_visible}"
        );
        assert_eq!(
            rt.state.overlay == Some(Overlay::Updates),
            expect_visible,
            "X-255: /updates overlay open for role={role:?} expected {expect_visible}"
        );
    }

    /// X-255: "Update Pi Pocket" in the launcher and `/updates` (autocomplete and execution)
    /// are owner-only, matching T-99's owner rule.
    #[test]
    fn t117_x255_non_owner_has_no_update_action_or_command() {
        t117_assert_updates_visibility_for_role("guest", false);
        t117_assert_updates_visibility_for_role("viewer", false);
        t117_assert_updates_visibility_for_role("editor", false);
        t117_assert_updates_visibility_for_role("", false);
        t117_assert_updates_visibility_for_role("owner", true);
        t117_assert_updates_visibility_for_role("Owner", true);
    }
}

#[cfg(test)]
mod a11y14_tests {
    use pp_state::ConnectionStatus;
    use rune::{A11yAuditRule, Color, Env, Key, KeyEvent, Mods, PaintCommand, Runtime};

    use super::*;
    use crate::text_flow::check::{assert_no_horizontal_overflow, rect_of};
    use crate::theme_kit::build_kit_cached_for_state;
    use crate::ui::a11y_budget_tests::{View, measure_prefixes};

    const WIDE: (f32, f32) = (1280.0, 800.0);
    const COMPACT: (f32, f32) = (860.0, 560.0);
    const SCOPE_TABS: &[(&str, &str)] = &[
        ("launcher-scope-all", "All"),
        ("launcher-scope-actions", "> Actions"),
        ("launcher-scope-sessions", "@ Sessions"),
        ("launcher-scope-themes", "# Themes"),
    ];

    fn demo_launcher_state(query: &str) -> DesktopState {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.app.server_url = "https://pocket.example.test".into();
        st.app.connection = ConnectionStatus::Connected {
            url: st.app.server_url.clone(),
        };
        st.app.user.id = "u-me".into();
        st.app.user.role = "owner".into();
        st.open_launcher(query);
        st
    }

    fn run_launcher(st: DesktopState, size: (f32, f32)) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(st, crate::ui::render_root, size, Env::new(true, 1.0));
        rt.on_key = Some(crate::keys::on_key);
        for step in 1..=6 {
            rt.frame(f64::from(step) * 0.25);
        }
        rt
    }

    #[test]
    fn long_result_badge_truncates_inside_the_row() {
        let mut rt = Runtime::new(
            DesktopState::default(),
            |s, _| {
                let k = build_kit_cached_for_state(s);
                let t = k.ext::<PocketTokens>();
                row().key("compact-result").w(120.0).child(badge_pill(
                    "very-long-unbroken-result-badge",
                    t.text,
                    t.card,
                    &k,
                    &t,
                ))
            },
            (120.0, 40.0),
            Env::new(true, 1.0),
        );
        rt.frame(0.0);
        assert_no_horizontal_overflow(&rt, "compact-result", "launcher badge");
        assert!(rt.elements().iter().any(|e| e.truncate && e.text_cut));
    }

    #[test]
    fn launcher_filter_and_scope_changes_reveal_the_first_result() {
        let mut rt = run_launcher(demo_launcher_state(">"), COMPACT);
        for (step, typing) in [true, false].into_iter().enumerate() {
            let clock = 2.0 + step as f64;
            rt.update(|_, tx| tx.scroll_to_instant("launcher-results", 0.0, 500.0));
            rt.frame(clock);
            assert!(rt.scroll_offset_f64("launcher-results").unwrap().1 > 0.0);
            if typing {
                rt.key(KeyEvent { key: Key::Text("a".into()), mods: Mods::NONE });
            } else {
                rt.click("launcher-scope-all");
            }
            rt.frame(clock + 0.2);
            if typing {
                assert_eq!(rt.state.app.launcher_query, ">a");
            } else {
                assert_eq!(rt.state.launcher_scope(), LauncherScope::All);
                assert_eq!(rt.state.app.launcher_query, "a");
            }
            assert_eq!(rt.scroll_offset_f64("launcher-results").unwrap().1, 0.0);
        }
    }

    #[test]
    fn unmatched_enter_keeps_search_text_and_focus() {
        let query = ">no-such-97fd-action";
        let mut rt = run_launcher(demo_launcher_state(query), WIDE);
        rt.key(KeyEvent {
            key: Key::Enter,
            mods: Mods::NONE,
        });
        rt.frame(1.6);
        assert!(rt.state.app.launcher_open);
        assert_eq!(rt.state.app.launcher_query, query);
        assert_eq!(rt.state.launcher_edit.text, "no-such-97fd-action");
        assert!(rt.state.launcher_edit.focused);
    }

    #[test]
    fn narrow_launcher_keeps_scope_tabs_and_empty_hint() {
        let rt = run_launcher(demo_launcher_state(">no-such-97fd-action"), COMPACT);
        assert_no_horizontal_overflow(&rt, "launcher-panel", "compact launcher");
        assert_no_horizontal_overflow(&rt, "launcher-results", "compact results");
        for (key, _) in SCOPE_TABS {
            rect_of(&rt, key);
        }
        let elements = rt.elements();
        let find_text = |label: &str| {
            elements
                .iter()
                .find(|e| !e.exiting && e.text.as_deref() == Some(label))
                .unwrap_or_else(|| panic!("missing launcher text: {label}"))
        };
        let hint = find_text("No matching actions");
        assert!(hint.wrap);
        let count = find_text("0 items");
        let t = *build_kit_cached_for_state(&rt.state).ext::<PocketTokens>();
        assert!(crate::theme_kit::contrast_ratio(hint.text_color.unwrap(), t.card_raised) >= 4.5);
        assert!(crate::theme_kit::contrast_ratio(count.text_color.unwrap(), t.card) >= 4.5);
    }

    fn expected_row_name(item: &LauncherItem) -> String {
        let mut parts = Vec::with_capacity(3);
        let title = item.title.trim();
        if !title.is_empty() {
            parts.push(title);
        }
        let subtitle = item.subtitle.trim();
        if !subtitle.is_empty() {
            parts.push(subtitle);
        }
        let badge = item.badge.trim();
        if !badge.is_empty() {
            parts.push(badge);
        }
        parts.join(", ")
    }

    fn color_close(a: Color, b: Color) -> bool {
        (a.r - b.r).abs() < 1e-3
            && (a.g - b.g).abs() < 1e-3
            && (a.b - b.b).abs() < 1e-3
            && (a.a - b.a).abs() < 1e-3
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

    #[inline(never)]
    fn assert_query_rows_label_in_name(query: &str) {
        let st = demo_launcher_state(query);
        let items = launcher_visible_items(&st);
        assert!(!items.is_empty(), "expected launcher items for query {query:?}");

        let rt = run_launcher(st, WIDE);
        let mismatches: Vec<_> = rt
            .a11y_audit()
            .into_iter()
            .filter(|issue| {
                issue.rule == A11yAuditRule::LabelInNameMismatch
                    && issue
                        .key
                        .as_deref()
                        .is_some_and(|k| k.starts_with("launcher-"))
            })
            .collect();
        assert!(
            mismatches.is_empty(),
            "A11Y-14: query {query:?} has {} LabelInNameMismatch issue(s): {mismatches:#?}",
            mismatches.len()
        );

        let els = rt.elements();
        for (idx, item) in items.iter().enumerate() {
            let key = launcher_row_key(idx, item);
            let el = els
                .iter()
                .find(|e| !e.exiting && e.key.as_deref() == Some(key.as_str()))
                .unwrap_or_else(|| panic!("missing launcher row `{key}` for query {query:?}"));
            assert_eq!(el.role, "option", "row `{key}` must have role option");
            assert!(el.focusable, "row `{key}` must be focusable");
            assert!(el.rect[3] >= 44.0, "row `{key}` is too short");
            let name = el
                .accessible_name
                .as_deref()
                .or(el.label.as_deref())
                .unwrap_or("");
            let expected = expected_row_name(item);
            assert_eq!(
                name, expected,
                "A11Y-14: row `{key}` accessible name must follow title, subtitle, badge order"
            );
            assert!(
                name.starts_with(item.title.trim()),
                "A11Y-14: row `{key}` accessible name {name:?} must start with visible title {:?}",
                item.title.trim()
            );
        }
    }

    #[test]
    fn launcher_tab_cycles_scope_only_in_input_and_rows_rove() {
        let st = demo_launcher_state("");
        let items = launcher_visible_items(&st);
        assert!(items.len() >= 2, "expected at least 2 demo launcher rows");
        let row0_key = launcher_row_key(0, &items[0]);
        let row1_key = launcher_row_key(1, &items[1]);
        let mut rt = run_launcher(st, WIDE);

        // Tab in the focused search input cycles the four scopes in order, keeping focus.
        for (expected_scope, expected_query) in [
            (LauncherScope::Actions, ">"),
            (LauncherScope::Sessions, "@"),
            (LauncherScope::Themes, "#"),
            (LauncherScope::All, ""),
        ] {
            rt.key(KeyEvent {
                key: Key::Tab,
                mods: Mods::NONE,
            });
            rt.frame(1.75);
            assert_eq!(rt.state.launcher_scope(), expected_scope);
            assert_eq!(rt.state.app.launcher_query, expected_query);
            assert!(rt.state.launcher_edit.focused, "Tab must keep input focus");
        }
        // Shift+Tab reverses from All to Themes.
        rt.key(KeyEvent {
            key: Key::Tab,
            mods: Mods::SHIFT,
        });
        rt.frame(2.0);
        assert_eq!(rt.state.launcher_scope(), LauncherScope::Themes);
        rt.key(KeyEvent {
            key: Key::Tab,
            mods: Mods::NONE,
        });
        rt.frame(2.25);
        assert_eq!(rt.state.launcher_scope(), LauncherScope::All);

        // Roving row focus: rows carry one tab stop; arrows on a focused row move focus.
        rt.update(|_, tx| tx.focus(row0_key.clone(), true));
        rt.frame(2.5);
        assert_eq!(rt.presented_focus_key(), Some(row0_key.as_str()));
        rt.key(KeyEvent {
            key: Key::Down,
            mods: Mods::NONE,
        });
        rt.frame(2.75);
        assert_eq!(rt.state.app.launcher_selected, 1);
        assert_eq!(rt.presented_focus_key(), Some(row1_key.as_str()));

        // Tab on a focused row is native traversal, not scope cycling.
        let scope_before = rt.state.launcher_scope();
        rt.key(KeyEvent {
            key: Key::Tab,
            mods: Mods::NONE,
        });
        rt.frame(3.0);
        assert_eq!(rt.state.launcher_scope(), scope_before);
        assert_ne!(rt.presented_focus_key(), Some(row1_key.as_str()));
    }

    #[inline(never)]
    fn assert_focused_row_arrows_and_ring() {
        let st = demo_launcher_state("");
        let ring_color = build_kit_cached_for_state(&st).c.border_focus;
        let items = launcher_visible_items(&st);
        assert!(items.len() >= 2, "expected at least 2 demo launcher rows");
        let mut rt = run_launcher(st, WIDE);
        let row0_key = launcher_row_key(0, &items[0]);
        let row1_key = launcher_row_key(1, &items[1]);

        rt.update(|_, tx| tx.focus(row0_key.clone(), true));
        rt.frame(1.75);
        assert!(
            has_focus_ring(&mut rt, 1.80, ring_color),
            "focused launcher row must draw the kit focus ring"
        );
        let focused = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.focused)
            .expect("expected a focused launcher row");
        assert_eq!(focused.key.as_deref(), Some(row0_key.as_str()));
        assert!(
            focused
                .accessible_name
                .as_deref()
                .is_some_and(|n| n.starts_with(items[0].title.trim())),
            "focused row name {:?} must start with visible title {:?}",
            focused.accessible_name,
            items[0].title.trim()
        );

        rt.key(KeyEvent {
            key: Key::Down,
            mods: Mods::NONE,
        });
        rt.frame(2.0);
        assert_eq!(rt.state.app.launcher_selected, 1);
        assert_eq!(rt.presented_focus_key(), Some(row1_key.as_str()));
        rt.key(KeyEvent {
            key: Key::Up,
            mods: Mods::NONE,
        });
        rt.frame(2.25);
        assert_eq!(rt.state.app.launcher_selected, 0);
        assert_eq!(rt.presented_focus_key(), Some(row0_key.as_str()));
    }

    #[inline(never)]
    fn assert_scope_tabs_at(size: (f32, f32)) {
        let st = demo_launcher_state("");
        let rt = run_launcher(st, size);
        assert_no_horizontal_overflow(&rt, "launcher-panel", "A11Y-14 launcher");

        let small_prefix_issues: Vec<_> = rt
            .a11y_audit()
            .into_iter()
            .filter(|issue| {
                issue.rule == A11yAuditRule::SmallTarget
                    && issue
                        .key
                        .as_deref()
                        .is_some_and(|k| k.starts_with("launcher-"))
            })
            .collect();
        assert!(
            small_prefix_issues.is_empty(),
            "A11Y-14: launcher controls at {size:?} must have zero SmallTarget issues: {small_prefix_issues:#?}"
        );

        let els = rt.elements();
        let tablist = els
            .iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some("launcher-scope-tabs"))
            .expect("missing launcher-scope-tabs");
        assert_eq!(tablist.role, "tablist");
        for &(key, label) in SCOPE_TABS {
            let r = rect_of(&rt, key);
            assert!(
                r[2] >= 44.0 && r[3] >= 44.0,
                "A11Y-14: `{key}` at {size:?} rect {r:?} must be at least 44x44 pt"
            );
            let el = els
                .iter()
                .find(|e| !e.exiting && e.key.as_deref() == Some(key))
                .unwrap_or_else(|| panic!("missing `{key}`"));
            assert_eq!(el.role, "tab", "`{key}` must have role tab");
            assert!(el.focusable, "`{key}` must be focusable");
            let name = el.accessible_name.as_deref().unwrap_or("");
            assert!(
                name.starts_with(label),
                "`{key}` accessible name {name:?} must start with visible label {label:?}"
            );
            assert!(
                el.target[2] >= 44.0 && el.target[3] >= 44.0,
                "`{key}` at {size:?} hit target {:?} must be at least 44x44 pt",
                el.target
            );
        }
    }

    #[inline(never)]
    fn assert_scope_tab_keyboard_and_focus_ring() {
        let st = demo_launcher_state("");
        let ring_color = build_kit_cached_for_state(&st).c.border_focus;
        let mut rt = run_launcher(st, WIDE);

        rt.update(|_, tx| tx.focus("launcher-scope-themes", true));
        rt.frame(1.75);
        assert_eq!(rt.presented_focus_key(), Some("launcher-scope-themes"));
        assert!(
            has_focus_ring(&mut rt, 1.80, ring_color),
            "focused scope tab must draw the kit focus ring"
        );
        rt.key(KeyEvent {
            key: Key::Enter,
            mods: Mods::NONE,
        });
        rt.frame(2.0);
        assert_eq!(rt.state.launcher_scope(), LauncherScope::Themes);
        assert_eq!(rt.state.app.launcher_query, "#");
        assert!(
            rt.state.launcher_edit.focused,
            "selecting a scope tab returns focus to the search input"
        );

        rt.update(|_, tx| tx.focus("launcher-scope-actions", true));
        rt.frame(2.25);
        rt.key(KeyEvent {
            key: Key::Text(" ".into()),
            mods: Mods::NONE,
        });
        rt.frame(2.5);
        assert_eq!(rt.state.launcher_scope(), LauncherScope::Actions);
        assert_eq!(rt.state.app.launcher_query, ">");

        rt.update(|_, tx| tx.focus("launcher-scope-all", true));
        rt.frame(2.75);
        rt.key(KeyEvent {
            key: Key::Enter,
            mods: Mods::NONE,
        });
        rt.frame(3.0);
        assert_eq!(rt.state.launcher_scope(), LauncherScope::All);
        assert_eq!(rt.state.app.launcher_query, "");
    }

    #[test]
    fn a11y14_launcher_names_start_with_visible_text() {
        let counts = measure_prefixes(View::Launcher, WIDE, &["launcher-"]);
        assert_eq!(
            counts.label_in_name, 0,
            "A11Y-14: expected 0 LabelInNameMismatch under launcher-*, got {counts:?}"
        );
        assert_eq!(counts.unnamed_control, 0, "unexpected UnnamedControl: {counts:?}");
        assert_eq!(counts.focus_role, 0, "unexpected FocusRoleMismatch: {counts:?}");
        assert_eq!(counts.unnamed_image, 0, "unexpected UnnamedImage: {counts:?}");
        assert_eq!(counts.duplicate_name, 0, "unexpected DuplicateSiblingName: {counts:?}");
        assert_eq!(counts.raw_hit_no_focus, 0, "unexpected raw hit with no focus: {counts:?}");

        for query in ["", ">", "@", "#"] {
            assert_query_rows_label_in_name(query);
        }
        assert_focused_row_arrows_and_ring();
    }

    #[test]
    fn a11y14_scope_tabs_meet_target_budget() {
        let counts = measure_prefixes(View::Launcher, WIDE, &["launcher-"]);
        assert_eq!(
            counts.small_target, 0,
            "A11Y-14: expected 0 SmallTarget under launcher-*, got {counts:?}"
        );
        assert_scope_tabs_at(WIDE);
        assert_scope_tabs_at(COMPACT);
        assert_scope_tab_keyboard_and_focus_ring();
    }
}

#[cfg(test)]
mod redesign_tests {
    use tokio::sync::mpsc;

    use pp_protocol::types::{
        BranchHead, BranchStatus, BranchesResponse, LocalBranch, RemoteBranch, SessionListItem,
    };
    use pp_state::{ActiveModal, AppAction, MotionPref, palette_at};
    use rune::{Env, Key, KeyEvent, Mods, Runtime};
    use serde_json::json;

    use super::*;
    use crate::text_flow::check::{assert_no_horizontal_overflow, rect_of};
    use crate::worker::BackendCommand;

    fn launcher_state() -> (DesktopState, mpsc::UnboundedReceiver<BackendCommand>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.app.server_url = "http://127.0.0.1:4242".into();
        st.app.user.id = "u-owner".into();
        st.app.user.role = "owner".into();
        st.confirm_widget_connection("conn-redesign");
        st.app.server_meta.home = Some("/home/user".into());
        st.app.server_meta.supervised = true;
        st.app.server_meta.pip = true;
        st.app.server_meta.worktrees_enabled = true;
        st.app.server_meta.extensions = vec![
            "pocket-plan".into(),
            "pocket-schedules".into(),
            "pocket-triggers".into(),
            "pocket-browser".into(),
            "pocket-memory".into(),
            "pocket-gallery".into(),
            "session-tags".into(),
            "session-cleanup".into(),
            "ask-someone".into(),
            "pocket-artifacts".into(),
            "pocket-background".into(),
            "pocket-subagents".into(),
            "pocket-antigravity".into(),
        ];
        st.app.server_meta.extra.insert("collab".into(), json!(2));
        st.app.server_meta.extra.insert("refreshModels".into(), json!(true));
        st.app.folder_favorites = vec![
            "/home/user/src/alpha".into(),
            "/home/user/work/alpha".into(),
        ];
        if let Some(cid) = st.app.active_session {
            let room = st.app.rooms.entry(cid).or_default();
            room.live.busy = false;
            room.turns.on = false;
            room.branch = Some(BranchStatus::Branch {
                branch: "main".into(),
            });
        }
        (st, rx)
    }

    fn sample_branches(changed: u32) -> BranchesResponse {
        BranchesResponse {
            local: vec![
                LocalBranch {
                    name: "main".into(),
                    current: true,
                    subject: Some("Base commit".into()),
                    at: Some(1_700_000_000_000),
                    upstream: Some(pp_protocol::types::BranchUpstream {
                        name: "origin/main".into(),
                        ahead: 0,
                        behind: 0,
                        gone: false,
                    }),
                    worktree: None,
                },
                LocalBranch {
                    name: "feat/polish".into(),
                    current: false,
                    subject: Some("Branch picker work".into()),
                    at: Some(1_700_000_100_000),
                    upstream: Some(pp_protocol::types::BranchUpstream {
                        name: "origin/feat/polish".into(),
                        ahead: 2,
                        behind: 1,
                        gone: false,
                    }),
                    worktree: None,
                },
                LocalBranch {
                    name: "exp/worktree".into(),
                    current: false,
                    subject: Some("Occupied elsewhere".into()),
                    at: Some(1_700_000_200_000),
                    upstream: None,
                    worktree: Some("/tmp/other-wt".into()),
                },
            ],
            changed,
            head: Some(BranchHead {
                branch: Some("main".into()),
                detached: None,
            }),
            remote: vec![RemoteBranch {
                name: "origin/feat/remote".into(),
                at: 1_700_000_300_000,
                subject: "Remote experiment".into(),
            }],
            more: 2,
        }
    }

    fn attach_branches(st: &mut DesktopState, branches: Option<BranchesResponse>) {
        let cid = st.app.active_session.expect("active session");
        let room = st.app.rooms.get_mut(&cid).expect("active room");
        room.branches = branches;
        room.branch = Some(BranchStatus::Branch {
            branch: "main".into(),
        });
        room.live.busy = false;
        room.turns.on = false;
    }

    fn run_rt(st: DesktopState, size: (f32, f32)) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(st, crate::ui::render_root, size, Env::new(true, 1.0));
        rt.on_key = Some(crate::keys::on_key);
        for step in 0..4 {
            rt.frame(step as f64 * 0.25);
        }
        rt
    }

    fn drain(rx: &mut mpsc::UnboundedReceiver<BackendCommand>) -> Vec<BackendCommand> {
        let mut out = Vec::new();
        while let Ok(cmd) = rx.try_recv() {
            out.push(cmd);
        }
        out
    }

    // Opening can fetch the widget index unless it is fresh or already in flight.
    // Check that traffic separately so hover and preview must still send nothing.
    fn check_launcher_open_commands(rx: &mut mpsc::UnboundedReceiver<BackendCommand>) {
        let cmds = drain(rx);
        assert!(
            cmds.is_empty()
                || matches!(cmds.as_slice(), [BackendCommand::Widget { request, .. }]
                    if matches!(**request, pp_protocol::client::widgets::Request::List)),
            "unexpected launcher open commands: {cmds:?}"
        );
    }

    fn switch_actions(rx: &mut mpsc::UnboundedReceiver<BackendCommand>) -> Vec<AppAction> {
        drain(rx)
            .into_iter()
            .filter_map(|cmd| match cmd {
                BackendCommand::App(action @ AppAction::SwitchBranch { .. }) => Some(action),
                _ => None,
            })
            .collect()
    }

    fn press(rt: &mut Runtime<DesktopState>, key: Key, clock: &mut f64) {
        rt.key(KeyEvent {
            key,
            mods: Mods::NONE,
        });
        *clock += 0.05;
        rt.frame(*clock);
    }

    fn press_text(rt: &mut Runtime<DesktopState>, text: &str, clock: &mut f64) {
        rt.key(KeyEvent {
            key: Key::Text(text.into()),
            mods: Mods::NONE,
        });
        *clock += 0.05;
        rt.frame(*clock);
    }

    fn has_key(rt: &Runtime<DesktopState>, key: &str) -> bool {
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.key.as_deref() == Some(key))
    }

    fn has_exact_text(rt: &Runtime<DesktopState>, text: &str) -> bool {
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.text.as_deref() == Some(text))
    }

    fn execute_launcher_action(
        rt: &mut Runtime<DesktopState>,
        query: &str,
        action_id: &'static str,
        clock: &mut f64,
    ) {
        rt.update(|s, _| s.open_launcher(query));
        *clock += 0.05;
        rt.frame(*clock);
        let items = launcher_visible_items(&rt.state);
        let idx = items
            .iter()
            .position(|it| it.kind == LauncherItemKind::Action(action_id))
            .unwrap_or_else(|| panic!("missing action:{action_id} for {query}: {items:?}"));
        rt.update(|s, tx| {
            s.app.launcher_selected = idx;
            tx.focus(LAUNCHER_INPUT_KEY, true);
        });
        *clock += 0.05;
        rt.frame(*clock);
        press(rt, Key::Enter, clock);
    }

    #[test]
    fn visible_vector_executes_augmented_parity_item_not_base_index() {
        let (mut st, _rx) = launcher_state();
        // Base query_launcher does not know this parity-only action.
        let base = query_launcher(&st.app, ">notifications");
        assert!(
            !base.iter().any(|it| it.kind == LauncherItemKind::Action("notifications")),
            "fixture expects `>notifications` to be parity-only: {base:?}"
        );
        st.open_launcher(">notifications");
        let items = launcher_visible_items(&st);
        let idx = items
            .iter()
            .position(|it| it.kind == LauncherItemKind::Action("notifications"))
            .expect("notifications in visible vector");
        assert_eq!(st.app.launcher_selected, 0);
        assert_eq!(idx, 0, "parity match sorts first when searching actions");
        let mut rt = run_rt(st, (1280.0, 800.0));
        press(&mut rt, Key::Enter, &mut 0.5);
        assert_eq!(
            rt.state.app.active_modal,
            Some(ActiveModal::Notifications),
            "Enter must execute the visible parity item, not base index 0"
        );
        assert!(!rt.state.app.launcher_open);
    }

    #[test]
    fn parity_actions_route_through_shared_dispatcher() {
        let mut clock = 1.0;

        let (mut st, mut rx) = launcher_state();
        st.app.server_meta.extensions.push("classifier-hub".into());
        let mut rt = run_rt(st, (1280.0, 800.0));
        execute_launcher_action(&mut rt, ">classifier hub", "classifier-hub", &mut clock);
        assert!(!rt.state.app.launcher_open);
        assert_eq!(rt.state.app.active_modal, None);
        assert_eq!(
            rt.state.overlay,
            Some(crate::app_state::Overlay::ClassifierHub),
            "classifier-hub must open its real overlay"
        );
        let cmds = drain(&mut rx);
        assert!(
            cmds.iter().any(|c| matches!(c, BackendCommand::LoadClassifierActivity)),
            "classifier-hub must load activity: {cmds:?}"
        );

        let (st, mut rx) = launcher_state();
        let mut rt = run_rt(st, (1280.0, 800.0));
        execute_launcher_action(&mut rt, ">pocket models", "pocket-models", &mut clock);
        assert!(!rt.state.app.launcher_open);
        assert_eq!(
            rt.state.app.active_modal,
            Some(ActiveModal::Hush),
            "pocket-models must open the real Pocket Models sheet"
        );
        let cmds = drain(&mut rx);
        assert!(
            cmds.iter().any(|c| matches!(c, BackendCommand::LoadHushStatus))
                || cmds.iter().any(|c| matches!(c, BackendCommand::LoadLocalClassifier)),
            "pocket-models must load sheet data: {cmds:?}"
        );

        let (st, _rx) = launcher_state();
        let mut rt = run_rt(st, (1280.0, 800.0));
        execute_launcher_action(&mut rt, ">history-search", "history-search", &mut clock);
        assert!(!rt.state.app.launcher_open);
        assert_eq!(rt.state.overlay, Some(crate::app_state::Overlay::HistorySearch));

        let (st, mut rx) = launcher_state();
        let mut rt = run_rt(st, (1280.0, 800.0));
        execute_launcher_action(&mut rt, ">filter-tags", "filter-tags", &mut clock);
        assert!(!rt.state.app.launcher_open);
        assert_eq!(rt.state.overlay, Some(crate::app_state::Overlay::FilterTags));
        let cmds = drain(&mut rx);
        assert!(
            cmds.iter().any(|c| matches!(c, BackendCommand::LoadSessionTags)),
            "filter-tags must load tags: {cmds:?}"
        );

        let (st, mut rx) = launcher_state();
        let cid = st.app.active_session.expect("active session");
        let mut rt = run_rt(st, (1280.0, 800.0));
        execute_launcher_action(&mut rt, ">ask-someone", "ask-someone", &mut clock);
        assert!(!rt.state.app.launcher_open);
        assert_eq!(rt.state.overlay, Some(crate::app_state::Overlay::AskSomeone));
        let cmds = drain(&mut rx);
        assert!(
            cmds.iter().any(|c| matches!(c, BackendCommand::LoadAskSomeone { conv_id } if *conv_id == cid)),
            "ask-someone must load the active session: {cmds:?}"
        );

        let (st, mut rx) = launcher_state();
        let cid = st.app.active_session.expect("active session");
        let mut rt = run_rt(st, (1280.0, 800.0));
        execute_launcher_action(&mut rt, ">export markdown", "export-markdown", &mut clock);
        assert!(!rt.state.app.launcher_open);
        assert_eq!(rt.state.app.active_modal, Some(ActiveModal::SessionMenu));
        let cmds = drain(&mut rx);
        assert!(
            cmds.iter().any(|c| matches!(c, BackendCommand::ExportMarkdown { id } if *id == cid)),
            "export-markdown must use the parity state-managed path: {cmds:?}"
        );
    }

    #[test]
    fn hover_selects_visible_item_without_dispatch_and_enter_executes_it() {
        let (mut st, mut rx) = launcher_state();
        st.open_launcher(">new session");
        check_launcher_open_commands(&mut rx);
        let items = launcher_visible_items(&st);
        let target_idx = items
            .iter()
            .position(|it| it.kind == LauncherItemKind::Action("new-session-here"))
            .unwrap_or_else(|| panic!("expected new-session-here in {items:?}"));
        assert_eq!(st.app.launcher_selected, 0);
        let mut rt = run_rt(st, (1280.0, 800.0));
        let rect = rect_of(&rt, &launcher_row_key(target_idx, &items[target_idx]));
        rt.pointer_move(rect[0] + rect[2] * 0.5, rect[1] + rect[3] * 0.5);
        rt.frame(0.6);
        assert_eq!(rt.state.app.launcher_selected, target_idx);
        assert!(rt.state.app.launcher_open, "hover must never execute");
        assert!(drain(&mut rx).is_empty(), "hover must not dispatch");

        press(&mut rt, Key::Enter, &mut 0.8);
        let cmds = drain(&mut rx);
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::App(AppAction::CreateSession { cwd, .. })
                    if cwd == "/home/user/Development/pi-pocket-rune"
                        || !cwd.is_empty()
            )),
            "Enter must execute the hovered row's action: {cmds:?}"
        );
        assert!(!rt.state.app.launcher_open);
    }

    #[test]
    fn grouped_results_have_real_headings_badges_and_truthful_counts() {
        let (mut st, _rx) = launcher_state();
        let cid = st.app.active_session.expect("active session");
        // Make a second session busy and add a long title session.
        if let Some(other) = st.app.sessions.iter().find(|s| s.id != cid) {
            let other_id = other.id;
            st.app
                .sessions
                .iter_mut()
                .find(|s| s.id == other_id)
                .unwrap()
                .busy = true;
        }
        st.app.sessions.push(SessionListItem {
            id: 9001,
            title: Some(
                "A very long session title that must truncate without horizontal overflow"
                    .into(),
            ),
            cwd: "/home/user/with/a/very/deeply/nested/folder/path/that/keeps/going".into(),
            updated_at: 1,
            model: Some("claude-sonnet-4-6".into()),
            ..Default::default()
        });
        st.open_launcher("");
        let view = build_launcher_view(&st);
        let labels: Vec<&str> = view.groups.iter().map(|g| g.label).collect();
        assert!(labels.contains(&"THIS SESSION"), "groups: {labels:?}");
        assert!(labels.contains(&"SESSIONS"), "groups: {labels:?}");
        assert!(labels.contains(&"WORKSPACE") || labels.contains(&"PALETTES"), "groups: {labels:?}");
        // No duplicate visible items and all entries index the same vector.
        let mut flat = Vec::new();
        for group in &view.groups {
            for &idx in &group.entries {
                flat.push(idx);
            }
        }
        assert_eq!(flat, (0..view.visible.len()).collect::<Vec<_>>());

        let current_badge = view
            .visible
            .iter()
            .find(|it| it.kind == LauncherItemKind::Session(cid))
            .map(|it| it.badge.as_str());
        assert_eq!(current_badge, Some("Current"));
        let working = view
            .visible
            .iter()
            .find(|it| matches!(it.kind, LauncherItemKind::Session(id) if id != cid) && it.badge == "Working");
        assert!(working.is_some(), "busy room session must show Working: {:?}", view.visible.iter().map(|i| (&i.title, &i.badge)).collect::<Vec<_>>());

        let rt = run_rt(st, (1280.0, 800.0));
        assert!(has_key(&rt, "launcher-group-this-session") || has_key(&rt, "launcher-groupworkspace"));
        let count = format!(
            "{} {}",
            view.visible.len(),
            if view.visible.len() == 1 { "item" } else { "items" }
        );
        assert!(
            rt.elements()
                .iter()
                .any(|e| !e.exiting && e.text.as_deref() == Some(count.as_str())),
            "footer count must match the visible vector ({count})"
        );
    }

    #[test]
    fn sessions_scope_lists_all_relevant_sessions_with_truthful_cap_cue() {
        let (mut st, _rx) = launcher_state();
        for i in 0..240u64 {
            st.app.sessions.push(SessionListItem {
                id: 5000 + i,
                title: Some(format!("Session number {i}")),
                cwd: "/home/user/src/project".into(),
                updated_at: 1_700_000_000_000 + i,
                model: Some("claude-sonnet-4-6".into()),
                ..Default::default()
            });
        }
        let total = st.app.sessions.len();
        st.open_launcher("@");
        let view = build_launcher_view(&st);
        assert_eq!(view.total, total);
        assert_eq!(view.visible.len(), LAUNCHER_MAX_VISIBLE);
        assert!(view.visible.iter().all(|it| matches!(it.kind, LauncherItemKind::Session(_))));
        let items = launcher_visible_items(&st);
        let rt = run_rt(st, (860.0, 560.0));
        let count = format!("{} of {} items", items.len(), total);
        assert!(
            rt.elements()
                .iter()
                .any(|e| !e.exiting && e.text.as_deref() == Some(count.as_str())),
            "expected truthful capped count `{count}`"
        );
        assert!(
            rt.elements().iter().any(|e| !e.exiting
                && e.key.as_deref() == Some("launcher-truncated-cue")),
            "expected truncation cue"
        );
        let session_tab = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some("launcher-scope-sessions"))
            .expect("session tab");
        assert!(
            session_tab.accessible_name.as_deref().is_some_and(|n| n.contains(&total.to_string())),
            "scope tab must show real total count: {:?}",
            session_tab.accessible_name
        );
        assert_no_horizontal_overflow(&rt, "launcher-panel", "many sessions");
        assert!(rt.duplicate_keys().is_empty());
    }

    #[test]
    fn scope_prefix_typing_backspace_and_escape_follow_state_rules() {
        let (mut st, _rx) = launcher_state();
        st.open_launcher("");
        let mut rt = run_rt(st, (1280.0, 800.0));
        let mut clock = 1.0;
        // Leading # switches scope and strips the prefix from the edit text.
        press_text(&mut rt, "#", &mut clock);
        assert_eq!(rt.state.launcher_scope(), LauncherScope::Themes);
        assert_eq!(rt.state.app.launcher_query, "#");
        assert_eq!(rt.state.launcher_edit.text, "");
        // Backspace on empty scope clears back to All.
        press(&mut rt, Key::Backspace, &mut clock);
        assert_eq!(rt.state.launcher_scope(), LauncherScope::All);
        assert_eq!(rt.state.app.launcher_query, "");
        assert!(rt.state.app.launcher_open);
        // Leading @ switches scope; typing text builds @query.
        press_text(&mut rt, "@", &mut clock);
        assert_eq!(rt.state.launcher_scope(), LauncherScope::Sessions);
        press_text(&mut rt, "alpha", &mut clock);
        assert_eq!(rt.state.app.launcher_query, "@alpha");
        // Esc with non-empty text closes; Esc on empty non-All scope returns to All first.
        press(&mut rt, Key::Escape, &mut clock);
        assert!(!rt.state.app.launcher_open, "Esc with text closes");
        rt.update(|s, _| s.open_launcher("#"));
        rt.frame(clock + 0.05);
        rt.frame(clock + 0.1);
        press(&mut rt, Key::Escape, &mut clock);
        assert!(rt.state.app.launcher_open);
        assert_eq!(rt.state.launcher_scope(), LauncherScope::All);
        assert_eq!(rt.state.app.launcher_query, "");
        press(&mut rt, Key::Escape, &mut clock);
        assert!(!rt.state.app.launcher_open);

        // Prefix chip is removable and keeps the free text.
        rt.update(|s, _| s.open_launcher("#looks"));
        rt.frame(clock + 0.1);
        assert!(has_key(&rt, "launcher-scope-chip"));
        rt.click("launcher-scope-chip");
        rt.frame(clock + 0.2);
        assert_eq!(rt.state.launcher_scope(), LauncherScope::All);
        assert_eq!(rt.state.launcher_edit.text, "looks");
        assert_eq!(rt.state.app.launcher_query, "looks");
    }

    #[test]
    fn branch_anchor_opens_inline_branches_and_escape_or_empty_backspace_returns() {
        let (mut st, mut rx) = launcher_state();
        attach_branches(&mut st, Some(sample_branches(0)));
        let cid = st.app.active_session.unwrap();
        st.open_launcher("");
        let mut rt = run_rt(st, (1280.0, 800.0));
        drain(&mut rx);
        assert!(has_key(&rt, "launcher-branch-anchor"));
        rt.click("launcher-branch-anchor");
        rt.frame(1.0);
        assert_eq!(rt.state.launcher_route(), LauncherRoute::Branches);
        assert!(rt.state.app.launcher_open);
        let cmds = drain(&mut rx);
        assert!(cmds.iter().any(|c| matches!(c, BackendCommand::App(AppAction::LoadBranches(id)) if *id == cid)));
        let mut clock = 1.2;
        press(&mut rt, Key::Escape, &mut clock);
        assert_eq!(rt.state.launcher_route(), LauncherRoute::Main);
        assert_eq!(rt.state.launcher_scope(), LauncherScope::All);
        assert!(rt.state.app.launcher_open);
        assert!(rt.state.launcher_edit.focused || rt.presented_focus_key() == Some(LAUNCHER_INPUT_KEY));

        rt.click("launcher-branch-anchor");
        rt.frame(clock + 0.05);
        assert_eq!(rt.state.launcher_route(), LauncherRoute::Branches);
        press(&mut rt, Key::Backspace, &mut clock);
        assert_eq!(rt.state.launcher_route(), LauncherRoute::Main);
        assert!(rt.state.app.launcher_open);
    }

    #[test]
    fn native_tab_traversal_reaches_roving_listbox_from_rail() {
        let (mut st, _rx) = launcher_state();
        st.open_launcher(">");
        let items = launcher_visible_items(&st);
        let selected_key = launcher_row_key(0, &items[0]);
        let mut rt = run_rt(st, (1280.0, 800.0));
        rt.update(|_, tx| tx.focus("launcher-scope-themes", true));
        rt.frame(1.0);
        let mut reached = false;
        for step in 0..6 {
            rt.key(KeyEvent {
                key: Key::Tab,
                mods: Mods::NONE,
            });
            rt.frame(1.05 + f64::from(step) * 0.05);
            if rt.presented_focus_key() == Some(selected_key.as_str()) {
                reached = true;
                break;
            }
        }
        assert!(reached, "native Tab must reach the roving listbox stop");
        // From the selected row, Tab leaves the list instead of visiting every row.
        rt.key(KeyEvent {
            key: Key::Tab,
            mods: Mods::NONE,
        });
        rt.frame(1.5);
        assert_ne!(rt.presented_focus_key(), Some(selected_key.as_str()));
        assert_ne!(rt.presented_focus_key(), Some(launcher_row_key(1, &items[1]).as_str()));
    }

    #[test]
    fn arrows_home_end_page_and_ctrl_navigation_use_visible_vector() {
        let (mut st, _rx) = launcher_state();
        st.open_launcher(">");
        let items = launcher_visible_items(&st);
        assert!(items.len() > LAUNCHER_PAGE_STEP + 2);
        let mut rt = run_rt(st, (1280.0, 800.0));
        let mut clock = 1.0;
        press(&mut rt, Key::End, &mut clock);
        assert_eq!(rt.state.app.launcher_selected, items.len() - 1);
        press(&mut rt, Key::Home, &mut clock);
        assert_eq!(rt.state.app.launcher_selected, 0);
        press(&mut rt, Key::Down, &mut clock);
        assert_eq!(rt.state.app.launcher_selected, 1);
        press(&mut rt, Key::Up, &mut clock);
        assert_eq!(rt.state.app.launcher_selected, 0);
        press(&mut rt, Key::Up, &mut clock);
        assert_eq!(rt.state.app.launcher_selected, items.len() - 1);
        press(&mut rt, Key::PageDown, &mut clock);
        assert_eq!(rt.state.app.launcher_selected, items.len() - 1);
        press(&mut rt, Key::PageUp, &mut clock);
        assert_eq!(rt.state.app.launcher_selected, items.len() - 1 - LAUNCHER_PAGE_STEP);
        press(&mut rt, Key::End, &mut clock);
        let ctrl_j = KeyEvent {
            key: Key::Text("j".into()),
            mods: Mods { ctrl: true, ..Mods::NONE },
        };
        rt.key(ctrl_j);
        rt.frame(clock + 0.05);
        assert_eq!(rt.state.app.launcher_selected, 0, "Ctrl+J wraps from last");
    }

    #[test]
    fn shell_launcher_dynamic_palette_cancel_and_stable_commit() {
        let (mut st, mut rx) = launcher_state();
        st.app.server_themes = Some(vec![pp_state::ServerTheme {
            id: "fjord".into(),
            name: "Glacier".into(),
            usable: true,
            css: vec!["theme.css".into()],
            colors: Some(Default::default()),
            colors_light: Some(Default::default()),
            ..Default::default()
        }]);
        st.app.desktop_theme = Some(Default::default());
        let original = st.theme_id.clone();
        for id in ["desktop", "fjord", "fjord@dark", "fjord@light"] {
            st.open_launcher(&format!("#{id}"));
            check_launcher_open_commands(&mut rx);
            let items = launcher_visible_items(&st);
            st.app.launcher_selected = items
                .iter()
                .position(|i| i.kind.palette_id() == Some(id))
                .unwrap();
            sync_launcher_theme_preview(&mut st, &items);
            assert_eq!(st.app.preview_palette_id.as_deref(), Some(id));
            st.close_launcher(false);
            assert_eq!(st.app.preview_palette_id, None);
            assert_eq!(st.theme_id, original);
            assert!(drain(&mut rx).is_empty());
        }
        st.open_launcher("#Glacier");
        let items = launcher_visible_items(&st);
        let look = items
            .iter()
            .find(|i| i.kind.look_id() == Some("fjord"))
            .unwrap();
        let light = items
            .iter()
            .find(|i| i.kind.palette_id() == Some("fjord@light"))
            .unwrap();
        st.app.launcher_selected = items.iter().position(|i| i == look).unwrap();
        sync_launcher_theme_preview(&mut st, &items);
        assert_eq!(st.app.preview_palette_id, None);
        st.commit_launcher_theme(&look.kind);
        assert_eq!(st.active_look_id(), "fjord");
        st.open_launcher("#fjord@light");
        st.commit_launcher_theme(&light.kind);
        assert_eq!(st.theme_id, "fjord@light");
        assert_eq!(st.active_look_id(), "fjord");
        assert!(!st.app.launcher_open);
        st.open_launcher("#Glacier");
        let items = launcher_visible_items(&st);
        let rt = run_rt(st, (760.0, 720.0));
        for (index, item) in items.iter().enumerate() {
            assert_eq!(
                has_key(&rt, &format!("launcher-swatch-{index}")),
                item.kind.palette_id().is_some()
            );
        }
    }

    #[test]
    fn themes_scope_previews_palettes_by_hover_and_arrows_clears_on_cancel_and_commits_once() {
        let (mut st, mut rx) = launcher_state();
        st.open_launcher("#");
        check_launcher_open_commands(&mut rx);
        let mut rt = run_rt(st, (1280.0, 800.0));
        let mut clock = 1.0;
        let palette_items: Vec<(usize, &'static str)> = launcher_visible_items(&rt.state)
            .iter()
            .enumerate()
            .filter_map(|(idx, it)| match it.kind {
                LauncherItemKind::Theme(p) => Some((idx, palette_at(p).id)),
                _ => None,
            })
            .collect();
        assert!(!palette_items.is_empty());
        let looks_count = launcher_visible_items(&rt.state)
            .iter()
            .filter(|it| matches!(it.kind, LauncherItemKind::Look(_)))
            .count();
        assert_eq!(looks_count, 2);
        // Only palette rows carry swatches.
        for idx in 0..palette_items[0].0 {
            assert!(!has_key(&rt, &format!("launcher-swatch-{idx}")), "look row {idx} must not render palette swatch");
        }
        assert!(has_key(&rt, &format!("launcher-swatch-{}", palette_items[0].0)));

        // Hover previews palette without dispatching.
        let (pidx, pname) = palette_items[1];
        let rect = rect_of(&rt, &launcher_row_key(pidx, &launcher_visible_items(&rt.state)[pidx]));
        rt.pointer_move(rect[0] + rect[2] * 0.5, rect[1] + rect[3] * 0.5);
        rt.frame(clock + 0.05);
        clock += 0.1;
        assert_eq!(rt.state.app.preview_palette_id.as_deref(), Some(pname));
        assert_eq!(rt.state.app.launcher_selected, pidx);
        assert!(rt.state.app.launcher_open);
        assert!(drain(&mut rx).is_empty());
        // Move pointer away clears the palette preview.
        rt.pointer_move(4.0, 4.0);
        rt.frame(clock + 0.05);
        assert_eq!(rt.state.app.preview_palette_id, None);

        // Arrow keys preview the selected palette; Esc with empty text cancels scope/preview.
        rt.update(|_, tx| tx.focus(LAUNCHER_INPUT_KEY, true));
        rt.frame(clock + 0.1);
        press(&mut rt, Key::Home, &mut clock);
        assert_eq!(rt.state.app.preview_palette_id, None);
        for _ in 0..pidx {
            press(&mut rt, Key::Down, &mut clock);
        }
        assert_eq!(rt.state.app.preview_palette_id.as_deref(), Some(pname));
        press(&mut rt, Key::Escape, &mut clock);
        assert_eq!(rt.state.launcher_scope(), LauncherScope::All);
        assert_eq!(rt.state.app.preview_palette_id, None);
        assert!(rt.state.app.launcher_open);

        // Re-enter Themes and commit palette with Enter: commits once, clears preview, closes.
        rt.state.open_launcher("#");
        rt.frame(clock + 0.1);
        rt.update(|_, tx| tx.focus(LAUNCHER_INPUT_KEY, true));
        rt.frame(clock + 0.15);
        let visible = launcher_visible_items(&rt.state);
        let (commit_idx, commit_id) = visible
            .iter()
            .enumerate()
            .find_map(|(idx, it)| match it.kind {
                LauncherItemKind::Theme(p) if palette_at(p).id != "pocket-dark" => Some((idx, palette_at(p).id)),
                _ => None,
            })
            .expect("second palette");
        rt.update(|s, tx| {
            s.app.launcher_selected = commit_idx;
            tx.focus(LAUNCHER_INPUT_KEY, true);
        });
        rt.frame(clock + 0.2);
        rt.state.app.preview_palette_id = Some(commit_id.to_string());
        rt.frame(clock + 0.25);
        press(&mut rt, Key::Enter, &mut clock);
        assert!(!rt.state.app.launcher_open);
        assert_eq!(rt.state.app.preview_palette_id, None);
        assert_eq!(rt.state.theme_id, commit_id);
        assert!(rt.state.launcher_shell.is_none());
    }

    #[test]
    fn looks_commit_real_choose_look_and_close_launcher() {
        let (mut st, _rx) = launcher_state();
        let target_idx;
        {
            st.open_launcher("#");
            let items = launcher_visible_items(&st);
            target_idx = items
                .iter()
                .position(|it| it.kind == LauncherItemKind::Look(pp_state::ThemeLook::Lantern))
                .expect("lantern look");
        }
        let mut rt = run_rt(st, (1280.0, 800.0));
        rt.click(&launcher_row_key(target_idx, &launcher_visible_items(&rt.state)[target_idx]));
        rt.frame(1.0);
        assert_eq!(rt.state.app.look, pp_state::ThemeLook::Lantern);
        assert_eq!(rt.state.theme_id, "lantern");
        assert!(!rt.state.app.launcher_open);
        assert_eq!(rt.state.app.preview_palette_id, None);
    }

    fn open_inline_branches(st: &mut DesktopState, query: &str) {
        st.open_launcher(query);
        st.enter_launcher_branches();
    }

    #[test]
    fn inline_branch_route_enters_once_reuses_body_and_back_restores_state_and_focus() {
        let (mut st, mut rx) = launcher_state();
        attach_branches(&mut st, Some(sample_branches(4)));
        let cid = st.app.active_session.unwrap();
        st.open_launcher(">switch branch");
        let items = launcher_visible_items(&st);
        let idx = items
            .iter()
            .position(|it| it.kind == LauncherItemKind::Action("branch-picker"))
            .expect("branch-picker action in launcher");
        assert!(
            items
                .iter()
                .any(|it| it.kind == LauncherItemKind::Action("branch-picker"))
        );
        let mut rt = run_rt(st, (1280.0, 800.0));
        // Select the branch-picker item via keyboard and Enter.
        rt.state.app.launcher_selected = idx;
        rt.update(|_, tx| tx.focus(LAUNCHER_INPUT_KEY, true));
        rt.frame(1.0);
        drain(&mut rx);
        press(&mut rt, Key::Enter, &mut 1.1);
        assert!(rt.state.app.launcher_open, "inline route keeps launcher open");
        assert_eq!(rt.state.launcher_route(), LauncherRoute::Branches);
        assert_eq!(rt.state.app.active_modal, None, "inline branch route is not standalone modal");
        let cmds = drain(&mut rx);
        assert!(
            cmds.iter().filter(|c| matches!(c, BackendCommand::App(AppAction::LoadBranches(id)) if *id == cid)).count() == 1,
            "expected one LoadBranches dispatch: {cmds:?}"
        );
        // Reused real branch body/rules/status.
        assert!(has_key(&rt, "branch-local-main"));
        assert!(has_key(&rt, "branch-local-feat/polish"));
        assert!(has_key(&rt, "branch-local-exp/worktree"));
        assert!(has_key(&rt, "branch-remote-origin/feat/remote"));
        assert!(!has_key(&rt, "branch-picker-blocked"));
        assert!(
            rt.elements().iter().any(|e| !e.exiting
                && e.text.as_deref() == Some("4 uncommitted files (carried over unless conflicting).")),
            "uncommitted strip must reuse real branch count"
        );
        assert!(
            rt.elements().iter().any(|e| !e.exiting && e.key.as_deref() == Some("launcher-branch-back"))
        );
        assert!(has_key(&rt, "launcher-branch-token"));
        assert_no_horizontal_overflow(&rt, "launcher-panel", "inline branches");
        assert!(rt.duplicate_keys().is_empty());

        // Back returns to Main preserving scope, text, selection and focuses input.
        let before_sel = rt.state.app.launcher_selected;
        rt.click("launcher-branch-back");
        rt.frame(1.3);
        assert_eq!(rt.state.launcher_route(), LauncherRoute::Main);
        assert_eq!(rt.state.launcher_scope(), LauncherScope::Actions);
        assert_eq!(rt.state.app.launcher_query, ">switch branch");
        assert_eq!(rt.state.launcher_edit.text, "switch branch");
        assert_eq!(rt.state.app.launcher_selected, before_sel);
        assert!(rt.state.launcher_edit.focused || rt.presented_focus_key() == Some(LAUNCHER_INPUT_KEY));
        assert!(rt.state.app.launcher_open);
    }

    #[test]
    fn inline_branch_activation_rules_current_occupied_blocked_dirty_remote_create() {
        // Current stays, no dispatch.
        let (mut st, mut rx) = launcher_state();
        attach_branches(&mut st, Some(sample_branches(2)));
        open_inline_branches(&mut st, "");
        let mut rt = run_rt(st, (1280.0, 800.0));
        drain(&mut rx);
        rt.click("branch-local-main");
        rt.frame(0.5);
        assert!(rt.state.app.launcher_open);
        assert_eq!(rt.state.launcher_route(), LauncherRoute::Branches);
        assert!(switch_actions(&mut rx).is_empty());

        // Occupied worktree stays with info notice, no dispatch.
        rt.click("branch-local-exp/worktree");
        rt.frame(0.8);
        assert!(rt.state.app.launcher_open);
        assert!(switch_actions(&mut rx).is_empty());
        assert!(
            rt.state.app.notices.iter().any(|n| n.message.contains("is checked out in /tmp/other-wt")),
            "expected occupied worktree notice: {:?}",
            rt.state.app.notices
        );

        // Local branch dispatches exact SwitchBranch and closes.
        rt.click("branch-local-feat/polish");
        rt.frame(1.0);
        let actions = switch_actions(&mut rx);
        assert!(matches!(
            actions.as_slice(),
            [AppAction::SwitchBranch { id, name, create: false, track: None }]
                if *id == rt.state.app.sessions.first().map(|s| s.id).unwrap() || *name == "feat/polish"
        ));
        assert!(!rt.state.app.launcher_open);
        assert!(rt.state.launcher_shell.is_none());

        // Viewer is blocked: warning banner, error notice, stays.
        let (mut st, mut rx) = launcher_state();
        st.app.user.role = "viewer".into();
        attach_branches(&mut st, Some(sample_branches(0)));
        open_inline_branches(&mut st, "");
        let mut rt = run_rt(st, (1280.0, 800.0));
        drain(&mut rx);
        assert!(has_key(&rt, "branch-picker-blocked"));
        rt.click("branch-local-feat/polish");
        rt.frame(0.5);
        assert!(rt.state.app.launcher_open);
        assert!(switch_actions(&mut rx).is_empty());
        assert!(
            rt.state.app.notices.iter().any(|n| n.message.contains("Viewers can see the branch")),
            "expected viewer blocker notice: {:?}",
            rt.state.app.notices
        );

        // Remote dispatch tracks remote and closes.
        let (mut st, mut rx) = launcher_state();
        attach_branches(&mut st, Some(sample_branches(0)));
        let cid = st.app.active_session.unwrap();
        open_inline_branches(&mut st, "");
        let mut rt = run_rt(st, (1280.0, 800.0));
        drain(&mut rx);
        rt.click("branch-remote-origin/feat/remote");
        rt.frame(0.5);
        let actions = switch_actions(&mut rx);
        assert!(
            matches!(
                actions.as_slice(),
                [AppAction::SwitchBranch { id, name, create: false, track: Some(t) }]
                    if *id == cid && name.is_empty() && t == "origin/feat/remote"
            ),
            "expected remote track SwitchBranch, got {actions:?}"
        );
        assert!(!rt.state.app.launcher_open);

        // Typing a new branch shows Create and Enter creates, closes.
        let (mut st, mut rx) = launcher_state();
        attach_branches(&mut st, Some(sample_branches(1)));
        let cid = st.app.active_session.unwrap();
        open_inline_branches(&mut st, "");
        let mut rt = run_rt(st, (1280.0, 800.0));
        drain(&mut rx);
        let mut clock = 1.0;
        press_text(&mut rt, "new-branch", &mut clock);
        assert!(has_key(&rt, "branch-create"));
        assert!(
            rt.elements().iter().any(|e| !e.exiting
                && e.text.as_deref().is_some_and(|t| t.contains("Create branch") && t.contains("new-branch")))
        );
        press(&mut rt, Key::Enter, &mut clock);
        let actions = switch_actions(&mut rx);
        assert!(
            matches!(
                actions.as_slice(),
                [AppAction::SwitchBranch { id, name, create: true, track: None }]
                    if *id == cid && name == "new-branch"
            ),
            "expected create SwitchBranch, got {actions:?}"
        );
        assert!(!rt.state.app.launcher_open);
    }

    #[test]
    fn inline_branch_loading_and_missing_session_are_real() {
        let (mut st, mut rx) = launcher_state();
        let cid = st.app.active_session.unwrap();
        attach_branches(&mut st, None);
        open_inline_branches(&mut st, "");
        let rt = run_rt(st, (1280.0, 800.0));
        assert!(has_key(&rt, "branch-empty-loading"));
        assert!(rt.elements().iter().any(|e| !e.exiting && e.text.as_deref() == Some("Asking git…")));
        assert!(
            rt.elements().iter().any(|e| !e.exiting && e.text.as_deref() == Some("Loading branches…"))
        );
        let cmds = drain(&mut rx);
        assert!(cmds.iter().any(|c| matches!(c, BackendCommand::App(AppAction::LoadBranches(id)) if *id == cid)));

        let (mut st, _rx) = launcher_state();
        st.app.active_session = None;
        st.open_launcher("");
        // Enter branches with no active session: route shows real missing-session message.
        st.enter_launcher_branches();
        let rt = run_rt(st, (860.0, 560.0));
        assert!(has_key(&rt, "branch-empty-no-session"));
    }

    #[test]
    fn standalone_branch_picker_callers_still_work() {
        let (mut st, mut rx) = launcher_state();
        attach_branches(&mut st, Some(sample_branches(0)));
        let cid = st.app.active_session.unwrap();
        st.run_named_action("branch-picker");
        assert_eq!(st.app.active_modal, Some(ActiveModal::BranchPicker));
        let mut rt = run_rt(st, (1100.0, 760.0));
        drain(&mut rx);
        assert!(has_key(&rt, "branch-picker-header"));
        assert!(has_key(&rt, "branch-local-main"));
        rt.click("branch-local-feat/polish");
        rt.frame(0.5);
        let actions = switch_actions(&mut rx);
        assert!(
            matches!(
                actions.as_slice(),
                [AppAction::SwitchBranch { id, name, create: false, track: None }]
                    if *id == cid && name == "feat/polish"
            ),
            "standalone branch picker must still dispatch: {actions:?}"
        );
        assert_eq!(rt.state.app.active_modal, None);
    }

    #[test]
    fn launcher_layout_is_top_anchored_680_wide_and_scrolls_at_1080p_and_560p() {
        for (viewport, expect_panel_h) in [((1920.0, 1080.0), 800.0_f32), ((860.0, 560.0), 504.0_f32)] {
            let (mut st, _rx) = launcher_state();
            // Add many sessions so the list overflows and scrolls.
            for i in 0..40u64 {
                st.app.sessions.push(SessionListItem {
                    id: 8000 + i,
                    title: Some(format!("Long session row number {i}")),
                    cwd: "/home/user/src/a-very-long-project-folder-name".into(),
                    updated_at: 1_700_000_000_000 + i,
                    model: Some("claude-sonnet-4-6".into()),
                    ..Default::default()
                });
            }
            st.open_launcher("@");
            let mut rt = run_rt(st, viewport);
            let panel = rect_of(&rt, "launcher-panel");
            assert!(
                (panel[2] - 680.0).abs() < 2.0,
                "panel width must be 680 at {viewport:?}, got {panel:?}"
            );
            assert!(panel[0] >= 20.0 && panel[0] + panel[2] <= viewport.0 - 20.0 + 1.0);
            assert!(
                (panel[1] - 52.0).abs() < 2.0,
                "panel top must match top anchor at {viewport:?}, got {panel:?}"
            );
            assert!(
                panel[3] <= expect_panel_h + 2.0,
                "panel height at {viewport:?} must stay within {expect_panel_h}, got {panel:?}"
            );
            let footer = rect_of(&rt, "launcher-footer");
            let results = rect_of(&rt, "launcher-results");
            assert!(results[3] >= 100.0, "results shrink to a usable height: {results:?}");
            assert!(
                results[1] + results[3] <= footer[1] + 1.0,
                "results must sit above footer: results={results:?} footer={footer:?}"
            );
            assert!(
                footer[1] + footer[3] <= panel[1] + panel[3] + 1.0,
                "footer must stay inside the panel: panel={panel:?} footer={footer:?}"
            );
            assert!(has_key(&rt, "launcher-footer"));
            assert!(has_key(&rt, "launcher-command-bar"));
            assert_no_horizontal_overflow(&rt, "launcher-panel", "launcher layout");
            assert_no_horizontal_overflow(&rt, "launcher-results", "launcher results");
            assert!(rt.duplicate_keys().is_empty());
            let bad: Vec<_> = rt
                .a11y_audit()
                .into_iter()
                .filter(|i| i.key.as_deref().is_some_and(|k| k.starts_with("launcher-")))
                .collect();
            assert!(bad.is_empty(), "launcher a11y issues at {viewport:?}: {bad:#?}");

            let (_, max_y) = rt.scroll_max_f64("launcher-results").expect("scroll viewport");
            assert!(max_y > 10.0, "expected overflow at {viewport:?}: max_y={max_y}");
            rt.wheel(
                results[0] + results[2] * 0.5,
                results[1] + results[3] * 0.5,
                -160.0,
            );
            rt.frame(2.0);
            assert!(
                rt.scroll_offset_f64("launcher-results").unwrap().1 > 0.0,
                "wheel must scroll results at {viewport:?}"
            );
        }
    }

    #[test]
    fn query_results_keep_ranked_order_and_cap_after_visible_order() {
        let (mut st, _rx) = launcher_state();
        st.app.sessions.push(SessionListItem {
            id: 9100,
            title: Some("Pocket review session".into()),
            cwd: "/home/user/src/project".into(),
            updated_at: 1_700_100_000_000,
            model: Some("claude-sonnet-4-6".into()),
            ..Default::default()
        });
        // Empty All is the one explicit curated overview exception.
        st.open_launcher("");
        let raw_empty = query_launcher_augmented(&st, "");
        let view_empty = build_launcher_view(&st);
        assert_eq!(view_empty.total, raw_empty.len());
        assert_eq!(view_empty.visible.len(), raw_empty.len().min(LAUNCHER_MAX_VISIBLE));
        assert_eq!(
            launcher_group_label(LauncherScope::All, &view_empty.visible[0]),
            "THIS SESSION",
            "empty All overview keeps the documented THIS SESSION-first look"
        );

        // Typed unified query preserves query_launcher_augmented order exactly.
        st.open_launcher("pocket");
        let raw = query_launcher_augmented(&st, "pocket");
        assert!(raw.iter().any(|it| matches!(it.kind, LauncherItemKind::Action(_))));
        assert!(raw.iter().any(|it| matches!(it.kind, LauncherItemKind::Session(_))));
        let view = build_launcher_view(&st);
        let raw_ids: Vec<&str> = raw.iter().map(|it| it.id.as_str()).collect();
        let visible_ids: Vec<&str> = view.visible.iter().map(|it| it.id.as_str()).collect();
        assert_eq!(
            visible_ids,
            raw_ids[..visible_ids.len()],
            "typed unified query must keep raw rank order"
        );
        assert_eq!(view.total, raw.len());
        let mut flat = Vec::new();
        for group in &view.groups {
            for &idx in &group.entries {
                assert_eq!(
                    launcher_group_label(LauncherScope::All, &view.visible[idx]),
                    group.label
                );
                flat.push(idx);
            }
        }
        assert_eq!(flat, (0..view.visible.len()).collect::<Vec<_>>());

        // Scoped order also stays untouched by presentation headings.
        st.open_launcher("#");
        let raw_themes = query_launcher_augmented(&st, "#");
        let view_themes = build_launcher_view(&st);
        let raw_theme_ids: Vec<&str> = raw_themes.iter().map(|it| it.id.as_str()).collect();
        let theme_ids: Vec<&str> = view_themes.visible.iter().map(|it| it.id.as_str()).collect();
        assert_eq!(theme_ids, raw_theme_ids[..theme_ids.len()]);
        assert_eq!(view_themes.total, raw_themes.len());

        // Cap applies after preserving raw order for a large unified query.
        let (mut st, _rx) = launcher_state();
        for i in 0..240u64 {
            st.app.sessions.push(SessionListItem {
                id: 9200 + i,
                title: Some(format!("Pocket session {i}")),
                cwd: "/home/user/src/project".into(),
                updated_at: 1_700_200_000_000 + i,
                model: Some("claude-sonnet-4-6".into()),
                ..Default::default()
            });
        }
        st.open_launcher("pocket");
        let raw = query_launcher_augmented(&st, "pocket");
        assert!(raw.len() > LAUNCHER_MAX_VISIBLE);
        let view = build_launcher_view(&st);
        assert_eq!(view.total, raw.len());
        assert_eq!(view.visible.len(), LAUNCHER_MAX_VISIBLE);
        let raw_ids: Vec<&str> = raw
            .iter()
            .take(LAUNCHER_MAX_VISIBLE)
            .map(|it| it.id.as_str())
            .collect();
        let visible_ids: Vec<&str> = view.visible.iter().map(|it| it.id.as_str()).collect();
        assert_eq!(visible_ids, raw_ids, "cap must retain the highest-ranked items");
        let total = view.total;
        let rt = run_rt(st, (860.0, 560.0));
        let count = format!("{LAUNCHER_MAX_VISIBLE} of {total} items");
        assert!(
            rt.elements()
                .iter()
                .any(|e| !e.exiting && e.text.as_deref() == Some(count.as_str())),
            "footer count must report the truthful capped total ({count})"
        );
        assert!(has_key(&rt, "launcher-truncated-cue"));
        assert!(rt.duplicate_keys().is_empty());
    }

    #[test]
    fn opening_launcher_dismisses_standalone_branch_picker_and_transients() {
        let (mut st, mut rx) = launcher_state();
        attach_branches(&mut st, Some(sample_branches(0)));
        st.run_named_action("branch-picker");
        assert_eq!(st.app.active_modal, Some(ActiveModal::BranchPicker));
        let mut rt = run_rt(st, (1100.0, 760.0));
        drain(&mut rx);
        let mut clock = 1.0;
        press_text(&mut rt, "feat", &mut clock);
        assert_eq!(branch_search_query(&rt.state), "feat");
        set_branch_selected(&mut rt.state, 1);
        assert_eq!(branch_selected_index(&rt.state), 1);

        rt.update(|s, _| s.open_launcher(""));
        clock += 0.05;
        rt.frame(clock);
        assert!(rt.state.app.launcher_open);
        assert_eq!(
            rt.state.app.active_modal, None,
            "opening launcher dismisses the standalone picker"
        );
        assert_eq!(branch_search_query(&rt.state), "");
        assert_eq!(branch_selected_index(&rt.state), 0);
        assert!(!has_key(&rt, "branch-picker-header"));

        press(&mut rt, Key::Escape, &mut clock);
        assert!(!rt.state.app.launcher_open);
        assert_eq!(
            rt.state.app.active_modal, None,
            "Esc after opening launcher must not reveal a stale standalone picker"
        );
        assert_eq!(branch_search_query(&rt.state), "");
    }

    #[test]
    fn inline_branch_activation_leaves_no_standalone_picker_underneath() {
        let (mut st, mut rx) = launcher_state();
        attach_branches(&mut st, Some(sample_branches(0)));
        let cid = st.app.active_session.expect("active session");
        st.run_named_action("branch-picker");
        assert_eq!(st.app.active_modal, Some(ActiveModal::BranchPicker));
        let mut rt = run_rt(st, (1280.0, 800.0));
        drain(&mut rx);
        assert!(has_key(&rt, "branch-picker-header"));

        rt.update(|s, _| s.open_launcher(""));
        rt.frame(1.0);
        assert_eq!(rt.state.app.active_modal, None);
        rt.click("launcher-branch-anchor");
        rt.frame(1.1);
        assert_eq!(rt.state.launcher_route(), LauncherRoute::Branches);
        drain(&mut rx);
        assert!(!has_key(&rt, "branch-picker-header"));
        rt.click("branch-local-feat/polish");
        rt.frame(1.2);
        let actions = switch_actions(&mut rx);
        assert!(
            matches!(
                actions.as_slice(),
                [AppAction::SwitchBranch { id, name, create: false, track: None }]
                    if *id == cid && name == "feat/polish"
            ),
            "inline branch selection must dispatch SwitchBranch: {actions:?}"
        );
        assert!(!rt.state.app.launcher_open);
        assert_eq!(
            rt.state.app.active_modal, None,
            "no standalone BranchPicker may remain under the closed inline route"
        );
        assert_eq!(branch_search_query(&rt.state), "");
    }

    #[test]
    fn launcher_close_without_inline_ownership_preserves_standalone_picker_state() {
        let (mut st, _rx) = launcher_state();
        st.open_launcher("");
        st.app.active_modal = Some(ActiveModal::BranchPicker);
        let mut edit = rune::TextEdit::default();
        edit.replace_text("feat");
        st.surface_text_edits
            .insert(KEY_BRANCH_SEARCH.to_string(), edit);
        set_branch_selected(&mut st, 1);
        st.close_launcher(false);
        assert_eq!(st.app.active_modal, Some(ActiveModal::BranchPicker));
        assert_eq!(branch_search_query(&st), "feat");
        assert_eq!(branch_selected_index(&st), 1);
    }

    #[test]
    fn escape_and_backspace_scope_reset_focus_search_not_row() {
        let (mut st, _rx) = launcher_state();
        st.open_launcher(">");
        let row_key = {
            let items = launcher_visible_items(&st);
            launcher_row_key(0, &items[0])
        };
        let mut rt = run_rt(st, (1280.0, 800.0));
        let mut clock = 1.0;
        rt.update(|_, tx| tx.focus(&row_key, true));
        rt.frame(clock + 0.05);
        assert_eq!(rt.presented_focus_key(), Some(row_key.as_str()));
        press(&mut rt, Key::Escape, &mut clock);
        assert!(rt.state.app.launcher_open);
        assert_eq!(rt.state.launcher_scope(), LauncherScope::All);
        assert!(
            rt.state.launcher_edit.focused
                || matches!(rt.presented_focus_key(), Some("input") | Some(LAUNCHER_INPUT_KEY)),
            "Esc scope reset from a row must focus the search input"
        );

        rt.update(|s, _| s.open_launcher(">"));
        rt.frame(clock + 0.05);
        let row_key = {
            let items = launcher_visible_items(&rt.state);
            launcher_row_key(0, &items[0])
        };
        rt.update(|_, tx| tx.focus(&row_key, true));
        rt.frame(clock + 0.1);
        press(&mut rt, Key::Backspace, &mut clock);
        assert!(rt.state.app.launcher_open);
        assert_eq!(rt.state.launcher_scope(), LauncherScope::All);
        assert!(
            rt.state.launcher_edit.focused
                || matches!(rt.presented_focus_key(), Some("input") | Some(LAUNCHER_INPUT_KEY)),
            "Backspace scope reset from a row must focus the search input"
        );
    }

    #[test]
    fn inline_branch_backspace_from_controls_leaves_when_filter_empty() {
        for control in [
            "launcher-branch-back",
            "launcher-branch-token",
            "launcher-close",
        ] {
            let (mut st, mut rx) = launcher_state();
            attach_branches(&mut st, Some(sample_branches(0)));
            open_inline_branches(&mut st, "");
            let mut rt = run_rt(st, (1280.0, 800.0));
            drain(&mut rx);
            let mut clock = 1.0;
            rt.update(|_, tx| tx.focus(control, true));
            rt.frame(clock + 0.05);
            assert_eq!(rt.presented_focus_key(), Some(control));
            press(&mut rt, Key::Backspace, &mut clock);
            assert_eq!(
                rt.state.launcher_route(),
                LauncherRoute::Main,
                "Backspace from {control} must leave Branches"
            );
            assert!(rt.state.app.launcher_open, "Backspace leaves route, not launcher");
            assert!(
                rt.state.launcher_edit.focused
                    || matches!(rt.presented_focus_key(), Some("input") | Some(LAUNCHER_INPUT_KEY)),
                "Backspace from {control} must restore input focus"
            );
        }
    }

    #[test]
    fn footer_escape_hint_matches_first_escape_across_scopes_and_branches() {
        let (mut st, _rx) = launcher_state();
        attach_branches(&mut st, Some(sample_branches(0)));
        st.open_launcher("");
        let mut rt = run_rt(st, (1280.0, 800.0));
        let mut clock = 1.0;

        // All/Main empty: first Esc closes.
        assert!(has_exact_text(&rt, "close"));
        assert!(!has_exact_text(&rt, "back"));

        // Scoped Main empty: first Esc returns to All, so the hint says back.
        rt.click("launcher-scope-themes");
        rt.frame(clock + 0.05);
        assert_eq!(rt.state.launcher_scope(), LauncherScope::Themes);
        assert!(has_exact_text(&rt, "back"), "scoped empty footer must say Esc back");
        assert!(!has_exact_text(&rt, "close"));

        // Backspace resets the empty scope too, focuses search, and the hint updates.
        rt.update(|_, tx| tx.focus("launcher-scope-themes", true));
        rt.frame(clock + 0.05);
        press(&mut rt, Key::Backspace, &mut clock);
        assert_eq!(rt.state.launcher_scope(), LauncherScope::All);
        assert!(rt.state.app.launcher_open);
        assert!(
            rt.state.launcher_edit.focused
                || matches!(rt.presented_focus_key(), Some("input") | Some(LAUNCHER_INPUT_KEY))
        );
        assert!(has_exact_text(&rt, "close"));
        assert!(!has_exact_text(&rt, "back"));

        // Escape resets an empty scoped view once, focuses search, then updates to close.
        rt.click("launcher-scope-themes");
        rt.frame(clock + 0.05);
        assert!(has_exact_text(&rt, "back"));
        press(&mut rt, Key::Escape, &mut clock);
        assert_eq!(rt.state.launcher_scope(), LauncherScope::All);
        assert!(rt.state.app.launcher_open);
        assert!(
            rt.state.launcher_edit.focused
                || matches!(rt.presented_focus_key(), Some("input") | Some(LAUNCHER_INPUT_KEY))
        );
        assert!(has_exact_text(&rt, "close"));
        assert!(!has_exact_text(&rt, "back"));

        // Scoped with pending query text: Esc closes, so the hint says close.
        rt.update(|s, _| s.open_launcher("#lo"));
        rt.frame(clock + 0.05);
        assert_eq!(rt.state.launcher_scope(), LauncherScope::Themes);
        assert!(has_exact_text(&rt, "close"));
        assert!(!has_exact_text(&rt, "back"));
        press(&mut rt, Key::Escape, &mut clock);
        assert!(!rt.state.app.launcher_open);

        // Branches says back; Esc returns to Main and updates according to saved state.
        rt.update(|s, _| s.open_launcher(""));
        rt.frame(clock + 0.05);
        rt.click("launcher-branch-anchor");
        rt.frame(clock + 0.1);
        assert_eq!(rt.state.launcher_route(), LauncherRoute::Branches);
        assert!(has_exact_text(&rt, "back"));
        assert!(!has_exact_text(&rt, "close"));
        press(&mut rt, Key::Escape, &mut clock);
        assert_eq!(rt.state.launcher_route(), LauncherRoute::Main);
        assert_eq!(rt.state.launcher_scope(), LauncherScope::All);
        assert!(rt.state.app.launcher_open);
        assert!(has_exact_text(&rt, "close"));
        assert!(!has_exact_text(&rt, "back"));
    }

    #[test]
    fn reduced_motion_opens_and_closes_instantly() {
        let (mut st, _rx) = launcher_state();
        st.app.motion = MotionPref::Reduced;
        st.open_launcher("");
        let mut rt = run_rt(st, (1280.0, 800.0));
        assert_eq!(rt.presented("launcher-panel").unwrap().1, 1.0);
        assert!(!rt.animating(), "reduced motion must not animate launcher entrance");
        let mut clock = 2.0;
        press(&mut rt, Key::Escape, &mut clock);
        assert!(!rt.state.app.launcher_open);
        assert_eq!(rt.next_wake(), None);
    }

    #[test]
    fn launcher_focus_trapping_and_return_to_opener() {
        let (mut st, _rx) = launcher_state();
        // Insert a focusable workspace opener via the sidebar launcher button.
        st.app.sidebar_folded = false;
        let mut rt = Runtime::new(st, crate::ui::render_root, (1280.0, 800.0), Env::new(true, 1.0));
        rt.on_key = Some(crate::keys::on_key);
        for step in 0..4 {
            rt.frame(step as f64 * 0.25);
        }
        if has_key(&rt, "sidebar-launcher-btn") {
            rt.click("sidebar-launcher-btn");
            rt.frame(1.2);
            assert!(rt.state.app.launcher_open);
            // Focus is trapped inside launcher; Tab does not reach workspace.
            for i in 0..12 {
                rt.key(KeyEvent {
                    key: Key::Tab,
                    mods: Mods::NONE,
                });
                rt.frame(1.3 + f64::from(i) * 0.03);
                if let Some(key) = rt.presented_focus_key() {
                    assert!(
                        key == "input" || key.starts_with("launcher-"),
                        "focus escaped launcher to {key}"
                    );
                }
            }
            rt.update(|_, tx| tx.focus(LAUNCHER_INPUT_KEY, true));
            rt.frame(1.8);
            rt.key(KeyEvent {
                key: Key::Escape,
                mods: Mods::NONE,
            });
            rt.frame(2.0);
            assert!(!rt.state.app.launcher_open);
            assert_eq!(
                rt.presented_focus_key(),
                Some("sidebar-launcher-btn"),
                "closing launcher must return focus to opener"
            );
        } else {
            // Fallback: direct state open still traps focus inside the modal.
            rt.update(|s, _| s.open_launcher(""));
            rt.frame(1.2);
            for i in 0..8 {
                rt.key(KeyEvent {
                    key: Key::Tab,
                    mods: Mods::NONE,
                });
                rt.frame(1.3 + f64::from(i) * 0.03);
                if let Some(key) = rt.presented_focus_key() {
                    assert!(
                        key == "input" || key.starts_with("launcher-"),
                        "focus escaped launcher to {key}"
                    );
                }
            }
            assert!(rt.state.app.launcher_open);
        }
    }
}
