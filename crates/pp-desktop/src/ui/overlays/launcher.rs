use pp_state::{
    AppAction, LauncherItem, LauncherItemKind, palette_at, query_launcher,
};
use rune::{Color, Cursor, El, Key, KeyEvent, ScrollSpec, Tx, col, el, row, text};
use rune_kit::{Kit, TextInput};

use crate::app_state::{DesktopState, WorkspaceBoard};
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketScrollBar, PocketTokens};
use crate::ui::icons;
use crate::ui::server_compat::{ServerFeature, server_feature_available};
use crate::ui::sheets_settings::widgets::{kit_focus_ring, sheet_toggle_tx};

use super::widgets::{badge_pill, push_modal};
use super::{PARITY_LAUNCHER_ACTIONS, localize_shortcut, run_parity_or_named_action};

// ---------------------------------------------------------------------------
// Command Palette / Launcher (Mod+K)
// ---------------------------------------------------------------------------

const LAUNCHER_MAX_VISIBLE: usize = 120;
const LAUNCHER_PAGE_STEP: usize = 8;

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
    match id {
        "design" => server_feature_available(s, ServerFeature::DesignStudio),
        "agy-runs" | "agy-defaults" => server_feature_available(s, ServerFeature::Antigravity),
        "toggle-pip" => server_feature_available(s, ServerFeature::AssistantMode),
        "usage-spend" => server_feature_available(s, ServerFeature::Usage),
        "cleanup" => server_feature_available(s, ServerFeature::SessionCleanup),
        "classifier-hub" => crate::ext_ui::classifier_hub::classifier_hub_available(s),
        _ => true,
    }
}

pub(super) fn query_launcher_augmented(s: &DesktopState, query: &str) -> Vec<LauncherItem> {
    let mut base = query_launcher(&s.app, query);
    base.retain(|it| match it.kind {
        LauncherItemKind::Action(id) => launcher_action_supported(s, id),
        _ => true,
    });
    let subagents_open = s.workspace_board == Some(WorkspaceBoard::Subagents);
    for it in &mut base {
        if subagents_open && matches!(it.kind, LauncherItemKind::Action("subagents-board")) {
            it.title = "Close the subagents board".to_string();
        }
        it.title = localize_shortcut(&it.title);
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

fn execute_launcher_entry(st: &mut DesktopState, item: &LauncherItem, tx: &mut Tx) {
    match &item.kind {
        LauncherItemKind::Session(id) => {
            let id = *id;
            st.close_launcher(false);
            st.select_session(id);
        }
        LauncherItemKind::Theme(palette_idx) => {
            let id = palette_at(*palette_idx).id.to_string();
            st.select_theme_id(id);
            st.app.launcher_open = false;
        }
        LauncherItemKind::Look(look) => {
            let look = *look;
            st.close_launcher(false);
            st.choose_look(look);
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
        LauncherItemKind::Action(
            action_id @ ("edit-tags" | "filter-tags" | "agy-runs" | "ask-someone" | "history-search"),
        ) => {
            let id = *action_id;
            st.close_launcher(false);
            run_parity_or_named_action(st, id);
        }
        LauncherItemKind::Action(action_id) => {
            let id = *action_id;
            st.close_launcher(false);
            st.run_named_action(id);
        }
    }
}

fn move_launcher_selection(
    st: &mut DesktopState,
    list: &[LauncherItem],
    next: usize,
    tx: &mut Tx,
) {
    st.app.launcher_selected = next;
    sync_launcher_theme_preview(st, list);
    if let Some(item) = list.get(next) {
        tx.scroll_center(launcher_row_key(next, item));
    }
}

/// Handles launcher list navigation keys (X-17): Down / Ctrl+N / Ctrl+J, Up / Ctrl+P,
/// PageDown / PageUp (one page of 8 rows), and Escape.
pub(crate) fn handle_launcher_key(st: &mut DesktopState, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let no_mods = !ev.mods.alt && !ev.mods.ctrl && !ev.mods.cmd;
    let is_down = (no_mods && matches!(ev.key, Key::Down))
        || is_ctrl_letter(ev, 'n')
        || is_ctrl_letter(ev, 'j');
    let is_up = (no_mods && matches!(ev.key, Key::Up)) || is_ctrl_letter(ev, 'p');
    let is_page_down = no_mods && matches!(ev.key, Key::PageDown);
    let is_page_up = no_mods && matches!(ev.key, Key::PageUp);
    let is_escape = no_mods && matches!(ev.key, Key::Escape);

    if !(is_down || is_up || is_page_down || is_page_up || is_escape) {
        return false;
    }

    if is_escape {
        st.close_launcher(false);
        return true;
    }

    let list = query_launcher_augmented(st, &st.app.launcher_query);
    let len = list.len().min(LAUNCHER_MAX_VISIBLE);
    if len == 0 {
        return true;
    }

    let cur = st.app.launcher_selected.min(len - 1);
    let next = if is_down {
        (cur + 1) % len
    } else if is_up {
        if cur == 0 { len - 1 } else { cur - 1 }
    } else if is_page_down {
        cur.saturating_add(LAUNCHER_PAGE_STEP).min(len - 1)
    } else {
        cur.saturating_sub(LAUNCHER_PAGE_STEP)
    };
    move_launcher_selection(st, &list, next, tx);
    true
}

pub(super) fn push_launcher(
    overlays: &mut Vec<El>,
    s: &DesktopState,
    k: &Kit,
    t: &PocketTokens,
    _geometry: super::OverlayGeometry,
) {
    let items = query_launcher_augmented(s, &s.app.launcher_query);
    let visible: Vec<LauncherItem> = items.into_iter().take(LAUNCHER_MAX_VISIBLE).collect();
    let total_visible = visible.len();
    let selected = if total_visible == 0 {
        0
    } else {
        s.app.launcher_selected.min(total_visible - 1)
    };

    let prefix_pill = |prefix: &'static str, label: &'static str| -> El {
        let active = !prefix.is_empty() && s.app.launcher_query.trim_start().starts_with(prefix);
        let pill_body = row()
            .key(format!("launcher-prefix-{label}"))
            .min_w(24.0)
            .min_h(38.0)
            .px(14.0)
            .py(4.0)
            .items_center()
            .radius(t.r_pill)
            .fill(if active { t.brand_soft } else { t.card })
            .border(
                1.0,
                if active {
                    t.brand.alpha(0.45)
                } else {
                    t.hair
                },
            )
            .hover_fill(if active { t.brand_soft } else { k.c.hover })
            .child(
                text(label)
                    .font(k.ty.ui_medium)
                    .color(if active { t.brand } else { t.muted }),
            );
        sheet_toggle_tx(pill_body, label, None, active, k, move |st, tx| {
            st.open_launcher(if active { "" } else { prefix });
            tx.scroll_to_instant("launcher-results", 0.0, 0.0);
        })
    };

    let prefix_row = row()
        .key("launcher-prefixes")
        .w_full()
        .flex_wrap()
        .px(28.0)
        .pt(20.0)
        .pb(12.0)
        .gap(10.0)
        .items_center()
        .child(prefix_pill(">", "> Actions"))
        .child(prefix_pill("@", "@ Sessions"))
        .child(prefix_pill("#", "# Themes"))
        .child(el().grow(1.0))
        .child(text(icons::mod_chord("K")).font(k.ty.small.mono()).color(t.muted));

    let search_input = TextInput::new(&s.launcher_edit)
        .placeholder("Search actions (>), sessions (@), or themes (#)…")
        .width(None)
        .large()
        .height(42.0)
        .autofocus()
        .on_edit(|st: &mut DesktopState| &mut st.launcher_edit)
        .on_change(|st: &mut DesktopState, tx: &mut Tx| {
            tx.scroll_to_instant("launcher-results", 0.0, 0.0);
            st.app.launcher_query = st.launcher_edit.text.clone();
            st.app.launcher_selected = 0;
            st.app.preview_palette_id = None;
        })
        .on_submit(|st: &mut DesktopState, tx: &mut Tx| {
            let list = query_launcher_augmented(st, &st.app.launcher_query);
            let visible_len = list.len().min(LAUNCHER_MAX_VISIBLE);
            let idx = st.app.launcher_selected.min(visible_len.saturating_sub(1));
            if let Some(item) = list.get(idx) {
                execute_launcher_entry(st, item, tx);
            }
        })
        .on_key_preview(handle_launcher_key)
        .build(k);

    let search_wrap = row()
        .w_full()
        .px(28.0)
        .pb(16.0)
        .gap(8.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(icons::svg(&icons::SEARCH, 15.0, t.muted).a11y_hidden())
        .child(el().grow(1.0).min_w(0.0).child(search_input));

    let mut list_inner = col()
        .role("listbox")
        .label("Search results")
        .w_full()
        .min_w(0.0)
        .px(24.0)
        .py(16.0)
        .gap(6.0);
    if visible.is_empty() {
        list_inner = list_inner.child(
            col().w_full().min_w(0.0).py(26.0).center().child(
                text("No matching actions, sessions, or themes")
                    .font(k.ty.ui)
                    .color(t.muted)
                    .flow(),
            ),
        );
    } else {
        for (idx, item) in visible.iter().enumerate() {
            let is_selected = idx == selected;
            list_inner = list_inner.child(render_launcher_row(idx, item, is_selected, k, t));
        }
    }

    let results = col()
        .key("launcher-results")
        .instant_changes()
        .w_full()
        .h(540.0)
        .shrink()
        .min_h(0.0)
        .min_w(0.0)
        .scroll(ScrollSpec::default())
        .child(list_inner)
        .pocket_scroll_bar(k);

    let footer = row()
        .key("launcher-footer")
        .w_full()
        .min_w(0.0)
        .px(28.0)
        .py(14.0)
        .gap(8.0)
        .items_center()
        .justify_between()
        .fill(t.card)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
        .child(
            text("↑↓ · Ctrl N/P · PgUp/PgDn navigate · ↵ select · Esc close")
                .font(k.ty.ui)
                .color(t.muted)
                .grow(1.0)
                .min_w(0.0)
                .truncate(),
        )
        .child(
            text(format!("{total_visible} shown"))
                .font(k.ty.ui)
                .color(t.muted),
        );

    let card = col()
        .w_full()
        .min_w(0.0)
        .min_h(0.0)
        .child(prefix_row)
        .child(search_wrap)
        .child(results)
        .child(footer);

    push_modal(overlays, "launcher", 800.0, 740.0, true, t, card, |st| {
        st.close_launcher(false);
    });
}

fn sync_launcher_theme_preview(st: &mut DesktopState, items: &[LauncherItem]) {
    if let Some(item) = items.get(st.app.launcher_selected)
        && let LauncherItemKind::Theme(palette_idx) = item.kind
    {
        st.app.preview_palette_id = Some(palette_at(palette_idx).id.to_string());
        return;
    }
    st.app.preview_palette_id = None;
}

fn render_launcher_row(
    idx: usize,
    item: &LauncherItem,
    selected: bool,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let leading = match item.kind {
        LauncherItemKind::Theme(palette_idx) => {
            super::appearance::launcher_swatch(palette_at(palette_idx), t)
        }
        LauncherItemKind::Look(_) => row()
            .size(22.0, 22.0)
            .center()
            .radius(t.r_row)
            .fill(t.card)
            .border(1.0, t.hair)
            .child(icons::svg(&icons::PALETTE, 13.0, t.brand).a11y_hidden()),
        LauncherItemKind::Session(_) => el()
            .size(18.0, 18.0)
            .center()
            .child(el().size(7.0, 7.0).radius(t.r_pill).fill(t.link)),
        LauncherItemKind::NewSessionInFolder(_) => row()
            .size(18.0, 18.0)
            .center()
            .child(icons::svg(&icons::STAR, 13.0, t.warn).a11y_hidden()),
        LauncherItemKind::Action(_) => row()
            .size(18.0, 18.0)
            .center()
            .child(icons::svg(&icons::CHEVRON_RIGHT, 13.0, t.muted).a11y_hidden()),
    }
    .a11y_hidden();

    // Match the web launcher's `aria-label` order (`web/launcher.js:1336-1344`): title first,
    // followed by subtitle and status/shortcut badge. Secondary text and the badge pill are
    // hidden from the accessibility tree so the row's visible label starts with the title
    // (WCAG 2.5.3 Label in Name) without double-speaking.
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

    let mut text_col = col().grow(1.0).min_w(0.0).gap(3.0).child(
        text(&item.title)
            .font(k.ty.body_medium)
            .color(if selected { t.text } else { t.body })
            .truncate(),
    );
    if !item.subtitle.is_empty() {
        text_col = text_col.child(
            text(&item.subtitle)
                .font(k.ty.ui)
                .color(t.muted)
                .truncate()
                .a11y_hidden(),
        );
    }

    let item_press = item.clone();
    let item_key = item.clone();
    let mut row_el = row()
        .key(launcher_row_key(idx, item))
        .role("option")
        .label(accessible_name)
        .a11y_selected(selected)
        .focusable(true)
        .tab_index(if selected { 0 } else { -1 })
        .w_full()
        .min_w(0.0)
        .min_h(44.0)
        .px(14.0)
        .py(10.0)
        .gap(12.0)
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
        .on_key(move |st: &mut DesktopState, ev: &KeyEvent, tx: &mut Tx| {
            let no_mods = !ev.mods.alt && !ev.mods.ctrl && !ev.mods.cmd;
            if no_mods && (matches!(ev.key, Key::Enter) || matches!(&ev.key, Key::Text(s) if s == " ")) {
                execute_launcher_entry(st, &item_key, tx);
                return true;
            }
            let prev_sel = st.app.launcher_selected;
            st.app.launcher_selected = idx;
            if handle_launcher_key(st, ev, tx) {
                if st.app.launcher_open {
                    let list = query_launcher_augmented(st, &st.app.launcher_query);
                    let len = list.len().min(LAUNCHER_MAX_VISIBLE);
                    if len > 0 {
                        let sel = st.app.launcher_selected.min(len - 1);
                        if let Some(next_item) = list.get(sel) {
                            tx.focus(launcher_row_key(sel, next_item), true);
                        }
                    }
                }
                return true;
            }
            st.app.launcher_selected = prev_sel;
            false
        })
        .child(leading)
        .child(text_col);

    if !item.badge.is_empty() {
        row_el = row_el.child(
            badge_pill(
                &item.badge,
                if selected { t.brand } else { t.muted },
                if selected {
                    t.brand.alpha(0.18)
                } else {
                    t.card
                },
                k,
                t,
            )
            .a11y_hidden(),
        );
    }

    if let LauncherItemKind::Theme(palette_idx) = item.kind {
        let pal_id = palette_at(palette_idx).id;
        row_el = row_el.on_hover_change(move |st: &mut DesktopState, inside: bool, _tx: &mut Tx| {
            if inside {
                st.app.preview_palette_id = Some(pal_id.to_string());
                st.app.launcher_selected = idx;
            } else if st.app.preview_palette_id.as_deref() == Some(pal_id) {
                st.app.preview_palette_id = None;
            }
        });
    }

    kit_focus_ring(row_el, k)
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

            let prefixes: Vec<_> = tree
                .iter()
                .filter(|n| {
                    !n.exiting
                        && n.key
                            .as_deref()
                            .is_some_and(|k| k.starts_with("launcher-prefix-"))
                })
                .collect();
            assert_eq!(prefixes.len(), 3);
            for p in &prefixes {
                assert_eq!(p.role, "button");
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
    const COMPACT: (f32, f32) = (800.0, 560.0);
    const PREFIX_CHIPS: &[(&str, &str)] = &[
        ("launcher-prefix-> Actions", "> Actions"),
        ("launcher-prefix-@ Sessions", "@ Sessions"),
        ("launcher-prefix-# Themes", "# Themes"),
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
    fn launcher_filter_and_prefix_changes_reveal_the_first_result() {
        let mut rt = run_launcher(demo_launcher_state(">"), COMPACT);
        for (step, typing) in [true, false].into_iter().enumerate() {
            let clock = 2.0 + step as f64;
            rt.update(|_, tx| tx.scroll_to_instant("launcher-results", 0.0, 500.0));
            rt.frame(clock);
            assert!(rt.scroll_offset_f64("launcher-results").unwrap().1 > 0.0);
            if typing {
                rt.key(KeyEvent { key: Key::Text("a".into()), mods: Mods::NONE });
            } else {
                rt.click(PREFIX_CHIPS[0].0);
            }
            rt.frame(clock + 0.2);
            assert_eq!(rt.state.app.launcher_query, if typing { ">a" } else { "" });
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
        assert_eq!(rt.state.launcher_edit.text, query);
        assert!(rt.state.launcher_edit.focused);
    }

    #[test]
    fn narrow_launcher_wraps_prefixes_and_empty_hint() {
        let rt = run_launcher(demo_launcher_state(">no-such-97fd-action"), (280.0, 700.0));
        let first = rect_of(&rt, PREFIX_CHIPS[0].0);
        let last = rect_of(&rt, PREFIX_CHIPS[2].0);
        assert!(last[1] >= first[1] + first[3]);
        assert_no_horizontal_overflow(&rt, "launcher-prefixes", "narrow prefixes");
        assert_no_horizontal_overflow(&rt, "launcher-results", "narrow results");
        let elements = rt.elements();
        let find_text = |label: &str| {
            elements
                .iter()
                .find(|e| !e.exiting && e.text.as_deref() == Some(label))
                .unwrap_or_else(|| panic!("missing launcher text: {label}"))
        };
        let hint = find_text("No matching actions, sessions, or themes");
        assert!(hint.wrap);
        let count = find_text("0 shown");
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
        let items: Vec<LauncherItem> = query_launcher_augmented(&st, query)
            .into_iter()
            .take(LAUNCHER_MAX_VISIBLE)
            .collect();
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
                "A11Y-14: row `{key}` accessible name must follow web aria-label order (title, subtitle, badge)"
            );
            assert!(
                name.starts_with(item.title.trim()),
                "A11Y-14: row `{key}` accessible name {name:?} must start with visible title {:?}",
                item.title.trim()
            );
        }
    }

    #[test]
    fn launcher_results_have_one_roving_tab_stop() {
        let st = demo_launcher_state(">");
        let items = query_launcher_augmented(&st, ">");
        let second = launcher_row_key(1, &items[1]);
        let third = launcher_row_key(2, &items[2]);
        let mut rt = run_launcher(st, WIDE);
        let mut clock = 1.5;
        let mut press = |key, shift| {
            rt.key(KeyEvent {
                key,
                mods: Mods {
                    shift,
                    ..Mods::NONE
                },
            });
            clock += 0.25;
            rt.frame(clock);
            rt.elements()
                .into_iter()
                .find(|e| !e.exiting && e.focused)
                .and_then(|e| e.key)
        };

        // Down in search changes the Tab target without moving focus out of search.
        press(Key::Down, false);
        assert_eq!(press(Key::Tab, false).as_deref(), Some(second.as_str()));
        assert_eq!(press(Key::Down, false).as_deref(), Some(third.as_str()));

        // Tab wraps to the first prefix. Shift+Tab returns through just the selected row.
        assert_eq!(press(Key::Tab, false).as_deref(), Some(PREFIX_CHIPS[0].0));
        assert_eq!(press(Key::Tab, true).as_deref(), Some(third.as_str()));
        press(Key::Tab, true);
        assert!(rt.state.launcher_edit.focused);
    }

    #[inline(never)]
    fn assert_focused_row_arrows_and_ring() {
        let st = demo_launcher_state("");
        let ring_color = build_kit_cached_for_state(&st).c.border_focus;
        let items: Vec<LauncherItem> = query_launcher_augmented(&st, "")
            .into_iter()
            .take(LAUNCHER_MAX_VISIBLE)
            .collect();
        assert!(items.len() >= 2, "expected at least 2 demo launcher rows");

        let mut rt = run_launcher(st, WIDE);
        let row0_key = launcher_row_key(0, &items[0]);
        let row1_key = launcher_row_key(1, &items[1]);

        // Tab from autofocused search input lands on row 0.
        rt.key(KeyEvent {
            key: Key::Tab,
            mods: Mods::NONE,
        });
        rt.frame(1.75);
        let focused = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.focused)
            .expect("expected a focused launcher row after Tab from search input");
        assert_eq!(focused.key.as_deref(), Some(row0_key.as_str()));
        assert!(
            focused
                .accessible_name
                .as_deref()
                .is_some_and(|n| n.starts_with(items[0].title.trim())),
            "focused row 0 name {:?} must start with visible title {:?}",
            focused.accessible_name,
            items[0].title.trim()
        );
        assert!(
            has_focus_ring(&mut rt, 1.80, ring_color),
            "focused launcher row 0 must draw the kit focus ring"
        );

        // Down from focused row 0 moves selection and focus to row 1.
        rt.key(KeyEvent {
            key: Key::Down,
            mods: Mods::NONE,
        });
        rt.frame(2.0);
        assert_eq!(rt.state.app.launcher_selected, 1);
        let focused = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.focused)
            .expect("expected a focused launcher row after Down");
        assert_eq!(
            focused.key.as_deref(),
            Some(row1_key.as_str()),
            "Down on focused row 0 must move focus to row 1"
        );
        assert!(
            focused
                .accessible_name
                .as_deref()
                .is_some_and(|n| n.starts_with(items[1].title.trim())),
            "focused row 1 name {:?} must start with visible title {:?}",
            focused.accessible_name,
            items[1].title.trim()
        );

        // Up from focused row 1 moves selection and focus back to row 0.
        rt.key(KeyEvent {
            key: Key::Up,
            mods: Mods::NONE,
        });
        rt.frame(2.25);
        assert_eq!(rt.state.app.launcher_selected, 0);
        let focused = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.focused)
            .expect("expected a focused launcher row after Up");
        assert_eq!(
            focused.key.as_deref(),
            Some(row0_key.as_str()),
            "Up on focused row 1 must move focus back to row 0"
        );
    }

    #[inline(never)]
    fn assert_prefix_chips_at(size: (f32, f32)) {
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
                        .is_some_and(|k| k.starts_with("launcher-prefix-"))
            })
            .collect();
        assert!(
            small_prefix_issues.is_empty(),
            "A11Y-14: prefix chips at {size:?} must have zero SmallTarget audit issues: {small_prefix_issues:#?}"
        );

        let els = rt.elements();
        for &(key, label) in PREFIX_CHIPS {
            let r = rect_of(&rt, key);
            assert!(
                r[2] >= 38.0 && r[3] >= 38.0,
                "A11Y-14: `{key}` at {size:?} rect {r:?} must be at least 38x38 pt"
            );
            let el = els
                .iter()
                .find(|e| !e.exiting && e.key.as_deref() == Some(key))
                .unwrap_or_else(|| panic!("missing `{key}`"));
            assert_eq!(el.role, "button", "`{key}` must have role button");
            assert!(el.focusable, "`{key}` must be focusable");
            assert_eq!(
                el.accessible_name.as_deref(),
                Some(label),
                "`{key}` accessible name must match its visible label"
            );
            assert!(
                el.target[2] >= 38.0 && el.target[3] >= 38.0,
                "A11Y-14: `{key}` at {size:?} hit target {:?} must be at least 38x38 pt",
                el.target
            );
        }
    }

    #[inline(never)]
    fn assert_prefix_chip_keyboard_and_focus_ring() {
        let st = demo_launcher_state("");
        let ring_color = build_kit_cached_for_state(&st).c.border_focus;
        let mut rt = run_launcher(st, WIDE);

        // Shift+Tab from autofocused search input reaches `# Themes`, `@ Sessions`, `> Actions`.
        let mut reverse_keys = Vec::new();
        for step in 0..3 {
            rt.key(KeyEvent {
                key: Key::Tab,
                mods: Mods {
                    shift: true,
                    ..Mods::NONE
                },
            });
            rt.frame(1.75 + f64::from(step) * 0.25);
            let focused = rt
                .elements()
                .into_iter()
                .find(|e| !e.exiting && e.focused)
                .expect("expected focused prefix chip after Shift+Tab");
            assert!(
                has_focus_ring(&mut rt, 1.80 + f64::from(step) * 0.25, ring_color),
                "focused prefix chip {:?} must draw the kit focus ring",
                focused.key
            );
            reverse_keys.push(focused.key.unwrap_or_default());
        }
        assert_eq!(
            reverse_keys,
            vec![
                "launcher-prefix-# Themes",
                "launcher-prefix-@ Sessions",
                "launcher-prefix-> Actions",
            ]
        );

        // Return on `> Actions` activates the `>` prefix.
        rt.key(KeyEvent {
            key: Key::Enter,
            mods: Mods::NONE,
        });
        rt.frame(2.75);
        assert_eq!(
            rt.state.app.launcher_query, ">",
            "Return on `> Actions` must activate the `>` prefix"
        );

        // Focus `> Actions` again and press Space to clear the prefix.
        rt.update(|_, tx| tx.focus("launcher-prefix-> Actions", true));
        rt.frame(3.0);
        rt.key(KeyEvent {
            key: Key::Text(" ".into()),
            mods: Mods::NONE,
        });
        rt.frame(3.25);
        assert_eq!(
            rt.state.app.launcher_query, "",
            "Space on active `> Actions` must toggle the prefix off"
        );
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
    fn a11y14_prefix_chips_24pt() {
        let counts = measure_prefixes(View::Launcher, WIDE, &["launcher-"]);
        assert_eq!(
            counts.small_target, 0,
            "A11Y-14: expected 0 SmallTarget under launcher-*, got {counts:?}"
        );
        assert_prefix_chips_at(WIDE);
        assert_prefix_chips_at(COMPACT);
        assert_prefix_chip_keyboard_and_focus_ring();
    }
}

