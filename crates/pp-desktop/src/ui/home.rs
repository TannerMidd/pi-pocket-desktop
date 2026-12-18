use std::collections::HashSet;

use pp_protocol::types::{ConversationId, SessionListItem};
use pp_state::{
    ConnectionStatus, PaletteDef, RailDestination, SidebarTab, ThemeLook, folder_color_hex,
};
use rune::{Color, Cursor, El, ScrollSpec, TextStyle, col, el, row, text};
use rune_kit::{Kit, ScrollBar};

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketTokens, color_u32};
use crate::ui::icons;

fn cwd_basename(path: &str) -> &str {
    path.trim_end_matches('/')
        .rsplit('/')
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or(path)
}

fn clean_server_host(s: &DesktopState) -> String {
    let raw = s
        .app
        .connection
        .url()
        .unwrap_or(s.app.server_url.as_str())
        .trim();
    if raw.is_empty() {
        return s.app.connection.label().to_ascii_lowercase();
    }
    raw.trim_start_matches("https://")
        .trim_start_matches("http://")
        .trim_end_matches('/')
        .replace("127.0.0.1", "localhost")
}

fn connection_dot(status: &ConnectionStatus, t: &PocketTokens) -> Color {
    match status {
        ConnectionStatus::Connected { .. } => t.ok,
        ConnectionStatus::Discovering
        | ConnectionStatus::Connecting { .. }
        | ConnectionStatus::Reconnecting { .. } => t.warn,
        ConnectionStatus::Disconnected | ConnectionStatus::Error { .. } => t.err,
    }
}

/// Pure deterministic relative age derived from the newest session timestamp
/// (avoids reading wall clock or `s.now_secs` inside `view()`).
fn format_relative_age(ts_ms: u64, ref_ms: u64) -> String {
    if ts_ms == 0 || ref_ms == 0 {
        return String::new();
    }
    let delta_secs = ref_ms.saturating_sub(ts_ms) / 1000;
    if delta_secs < 60 {
        "now".to_string()
    } else if delta_secs < 3_600 {
        format!("{}m", delta_secs / 60)
    } else if delta_secs < 86_400 {
        format!("{}h", delta_secs / 3_600)
    } else if delta_secs < 86_400 * 30 {
        format!("{}d", delta_secs / 86_400)
    } else {
        format!("{}mo", (delta_secs / (86_400 * 30)).max(1))
    }
}

fn session_activity_ts(sess: &SessionListItem) -> u64 {
    sess.updated_at
        .max(sess.ended_at.unwrap_or(0))
        .max(sess.chat_at.unwrap_or(0))
}

fn is_session_working(sess: &SessionListItem) -> bool {
    let subagents_working = sess
        .subagents
        .as_ref()
        .and_then(|m| m.get("working"))
        .copied()
        .unwrap_or(0)
        > 0;
    sess.busy || sess.waiting || sess.background.unwrap_or(0) > 0 || subagents_working
}

/// Summary counts of non-archived sessions matching `web/home.js:98-126`.
struct HomeSessionCounts {
    total: usize,
    working: usize,
    waiting: usize,
    pinned_or_working: usize,
    needs_attention: usize,
}

fn home_session_counts(s: &DesktopState) -> HomeSessionCounts {
    let mut counts = HomeSessionCounts {
        total: 0,
        working: 0,
        waiting: 0,
        pinned_or_working: 0,
        needs_attention: 0,
    };

    for sess in &s.app.sessions {
        if sess.is_archived() {
            continue;
        }
        counts.total += 1;

        let subagents_working = sess
            .subagents
            .as_ref()
            .and_then(|m| m.get("working"))
            .copied()
            .unwrap_or(0)
            > 0;
        let has_bg = sess.background.unwrap_or(0) > 0;
        let is_waiting = sess.approval.is_some() || sess.waiting || sess.limited.is_some();
        let is_working = sess.busy || has_bg || subagents_working;

        if s.app.pinned_sessions.contains(&sess.id) || is_working || is_waiting {
            counts.pinned_or_working += 1;
        }
        if sess.approval.is_some()
            || sess.is_failed()
            || sess.has_failed_agents()
            || sess.limited.is_some()
        {
            counts.needs_attention += 1;
        }
        if is_waiting {
            counts.waiting += 1;
        } else if is_working {
            counts.working += 1;
        }
    }

    counts
}

fn format_user_handle(s: &DesktopState) -> String {
    let name = s.app.user.name.trim();
    if name.is_empty() {
        return "you".to_string();
    }
    name.split_whitespace()
        .map(str::to_ascii_lowercase)
        .collect::<Vec<_>>()
        .join("-")
}

/// Matches `web/home.js:180`: `"<name> (<role>)"`.
fn format_you_fact(s: &DesktopState) -> String {
    let name = s.app.user.name.trim();
    let role = s.app.user.role.trim();
    let name_part = if name.is_empty() { "?" } else { name };
    let role_part = if role.is_empty() { "?" } else { role };
    format!("{name_part} ({role_part})")
}

/// Matches `web/home.js:182-188`: distinguishes `off`, `failed to load`, and `Lancet Guard on`.
fn format_guard_fact(s: &DesktopState, t: &PocketTokens) -> (String, Color) {
    if !s.app.guard.enabled {
        return ("off".to_string(), t.muted);
    }
    if !s.app.guard.available {
        return ("failed to load".to_string(), t.err);
    }
    if let Some(mode) = s
        .app
        .guard
        .mode
        .as_deref()
        .map(str::trim)
        .filter(|m| !m.is_empty())
    {
        (format!("Lancet Guard on ({mode})"), t.ok)
    } else {
        ("Lancet Guard on".to_string(), t.ok)
    }
}

/// Matches `web/home.js:128-134, 189`: `"<total> · <N> working · <M> waiting"` or `"Loading…"`.
fn format_sessions_fact(s: &DesktopState, counts: &HomeSessionCounts) -> String {
    if counts.total == 0
        && matches!(
            s.app.connection,
            ConnectionStatus::Discovering | ConnectionStatus::Connecting { .. }
        )
    {
        return "Loading…".to_string();
    }
    let mut parts = vec![counts.total.to_string()];
    if counts.working > 0 {
        parts.push(format!("{} working", counts.working));
    }
    if counts.waiting > 0 {
        parts.push(format!("{} waiting", counts.waiting));
    }
    parts.join(" · ")
}

/// Matches `web/theme.js:578-588` (`lookLabel()`) for the Home `theme` fact.
fn format_theme_fact(s: &DesktopState, pal: &PaletteDef) -> String {
    let look = s.app.look.label();
    if s.theme_id == "desktop" {
        if let Some(dt) = s.app.desktop_theme.as_ref() {
            let name = dt.name.trim();
            if !name.is_empty() {
                return format!("{look} · {name} (desktop)");
            }
        }
        return format!("{look} · Desktop");
    }
    if s.app.look == ThemeLook::Pocket && pal.id == "pocket-dark" {
        look.to_string()
    } else if pal.name.eq_ignore_ascii_case(look) {
        look.to_string()
    } else {
        format!("{look} · {}", pal.name)
    }
}

/// Matches `web/home.js:193-195`: `"tiled windows, sidebar <open|folded>"`.
fn format_layout_fact(s: &DesktopState) -> String {
    let sidebar = if s.app.sidebar_folded {
        "folded"
    } else {
        "open"
    };
    format!("tiled windows, sidebar {sidebar}")
}

/// Matches `web/home.js:207`: promote provider sign-in when the owner has no models yet.
fn needs_provider_sign_in(s: &DesktopState) -> bool {
    s.app.models.is_empty() && s.app.user.role.eq_ignore_ascii_case("owner")
}

/// Matches `web/home.js:139` (`canSteer() && !scoped()`): viewers and session-scoped guests
/// cannot start new sessions.
fn can_start_session(s: &DesktopState) -> bool {
    !s.app.user.role.eq_ignore_ascii_case("viewer") && s.app.user.sessions.is_none()
}

/// Returns up to 9 non-archived sessions for the Home RECENT list, independent of
/// `s.app.sidebar_search` (matching `workspaceOrder().slice(0, 9)` in `web/home.js`).
fn home_recent_sessions(s: &DesktopState) -> Vec<&SessionListItem> {
    let mut pinned: Vec<&SessionListItem> = Vec::new();
    let mut needs_you: Vec<&SessionListItem> = Vec::new();
    let mut ready_to_read: Vec<&SessionListItem> = Vec::new();
    let mut working: Vec<&SessionListItem> = Vec::new();
    let mut quiet: Vec<&SessionListItem> = Vec::new();

    for sess in &s.app.sessions {
        if sess.is_archived() {
            continue;
        }
        if s.app.pinned_sessions.contains(&sess.id) {
            pinned.push(sess);
        }
        let needs_attention = sess.approval.is_some()
            || sess.is_failed()
            || sess.has_failed_agents()
            || sess.limited.is_some();
        if needs_attention {
            needs_you.push(sess);
            continue;
        }
        if is_session_working(sess) {
            working.push(sess);
            continue;
        }
        let seen = s.app.seen_at.get(&sess.id).copied().unwrap_or(0);
        let has_unread_finish = sess
            .ended_at
            .is_some_and(|ended| ended.max(sess.updated_at) > seen);
        let has_unread_chat = sess.chat_at.is_some_and(|chat_ts| chat_ts > seen);
        if has_unread_finish || has_unread_chat {
            ready_to_read.push(sess);
        } else {
            quiet.push(sess);
        }
    }

    let sort_desc = |v: &mut Vec<&SessionListItem>| {
        v.sort_by(|a, b| {
            b.updated_at
                .cmp(&a.updated_at)
                .then_with(|| b.id.cmp(&a.id))
        });
    };

    sort_desc(&mut pinned);
    sort_desc(&mut needs_you);
    sort_desc(&mut ready_to_read);
    sort_desc(&mut working);
    sort_desc(&mut quiet);

    let mut ordered: Vec<&SessionListItem> = Vec::with_capacity(9);
    let mut seen_ids: HashSet<ConversationId> = HashSet::new();
    for bucket in [pinned, needs_you, ready_to_read, working, quiet] {
        for sess in bucket {
            if seen_ids.insert(sess.id) {
                ordered.push(sess);
                if ordered.len() == 9 {
                    return ordered;
                }
            }
        }
    }
    ordered
}

fn render_keycap(label: &str, t: &PocketTokens) -> El {
    el().min_w(24.0)
        .px(6.0)
        .py(2.0)
        .center()
        .radius(5.0)
        .fill(t.well)
        .border(1.0, t.hair)
        .child(
            text(label)
                .font(TextStyle::new(11.0, 520.0).mono().lh(14.0))
                .color(t.muted),
        )
}

fn render_status_dot(
    sess: &SessionListItem,
    folder_color: Color,
    is_unread: bool,
    t: &PocketTokens,
) -> El {
    if sess.approval.is_some() {
        el().size(14.0, 14.0)
            .radius(t.r_pill)
            .fill(t.warn_soft)
            .center()
            .child(el().size(7.0, 7.0).radius(t.r_pill).fill(t.warn))
    } else if sess.is_failed() || sess.has_failed_agents() || sess.limited.is_some() {
        el().size(14.0, 14.0)
            .radius(t.r_pill)
            .fill(t.err_soft)
            .center()
            .child(el().size(7.0, 7.0).radius(t.r_pill).fill(t.err))
    } else if is_session_working(sess) {
        el().size(14.0, 14.0)
            .radius(t.r_pill)
            .fill(t.brand_soft)
            .center()
            .child(el().size(7.0, 7.0).radius(t.r_pill).fill(t.brand))
    } else if is_unread {
        el().size(14.0, 14.0)
            .center()
            .child(el().size(7.0, 7.0).radius(t.r_pill).fill(folder_color))
    } else {
        el().size(14.0, 14.0).center().child(
            el().size(7.0, 7.0)
                .radius(t.r_pill)
                .fill(Color::TRANSPARENT)
                .border(1.4, t.faint.alpha(0.75)),
        )
    }
}

fn render_session_row(
    slot: usize,
    sess: &SessionListItem,
    is_unread: bool,
    ref_ts: u64,
    t: &PocketTokens,
    k: &Kit,
) -> El {
    let sess_id = sess.id;
    let folder_color = color_u32(folder_color_hex(&sess.cwd));
    let folder_name = sess.folder_basename();
    let age = format_relative_age(session_activity_ts(sess), ref_ts);

    let shortcut_label = if slot <= 5 {
        slot.to_string()
    } else {
        format!("Alt {slot}")
    };

    let status_note: Option<(&str, Color)> = if sess.approval.is_some() {
        Some(("Approval", t.warn))
    } else if sess.is_failed() || sess.has_failed_agents() {
        Some(("Failed", t.err))
    } else if is_session_working(sess) {
        Some(("Working", t.brand))
    } else {
        None
    };

    let mut row_el = row()
        .key(format!("home-jump-{sess_id}"))
        .w_full()
        .h(46.0)
        .px(10.0)
        .gap(10.0)
        .items_center()
        .radius(t.r_row)
        .fill(Color::TRANSPARENT)
        .hover_fill(k.c.surface_hover)
        .cursor(Cursor::Pointer)
        .on_press(move |s: &mut DesktopState| {
            s.select_session(sess_id);
        })
        .child(render_status_dot(sess, folder_color, is_unread, t))
        .child(
            el().w(96.0).fluid().child(
                text(folder_name)
                    .font(TextStyle::new(12.0, 440.0).mono().lh(16.0))
                    .color(t.muted)
                    .truncate(),
            ),
        )
        .child(
            text(sess.display_title())
                .font(TextStyle::new(14.0, 560.0).lh(19.0).tracking(-0.08))
                .color(t.text)
                .grow(1.0)
                .fluid()
                .truncate(),
        );

    if let Some((label, color)) = status_note {
        row_el = row_el.child(
            text(label)
                .font(TextStyle::new(12.0, 540.0).lh(16.0))
                .color(color),
        );
    } else if let Some(model) = sess.model.as_deref().filter(|m| !m.trim().is_empty()) {
        let short_model = model.rsplit('/').next().unwrap_or(model);
        row_el = row_el.child(
            el().max_w(120.0).fluid().child(
                text(short_model)
                    .font(TextStyle::new(11.5, 440.0).mono().lh(15.0))
                    .color(t.faint)
                    .truncate(),
            ),
        );
    }

    if is_unread && status_note.is_none() {
        row_el = row_el.child(el().size(6.0, 6.0).radius(t.r_pill).fill(t.ok));
    }

    if !age.is_empty() {
        row_el = row_el.child(
            row().min_w(28.0).justify_end().items_center().child(
                text(age)
                    .font(TextStyle::new(11.5, 440.0).mono().lh(15.0))
                    .color(t.faint),
            ),
        );
    }

    row_el.child(render_keycap(&shortcut_label, t))
}

fn render_meta_kv(
    label: &str,
    value: String,
    value_color: Color,
    dot: Option<Color>,
    t: &PocketTokens,
) -> El {
    let tooltip = format!("{label}: {value}");
    let mut val_row = row().grow(1.0).fluid().gap(6.0).items_center();
    if let Some(c) = dot {
        val_row = val_row.child(el().size(6.5, 6.5).radius(t.r_pill).fill(c));
    }
    val_row = val_row.child(
        text(value)
            .font(TextStyle::new(12.0, 460.0).lh(17.0))
            .color(value_color)
            .grow(1.0)
            .fluid()
            .truncate(),
    );

    row()
        .key(format!("home-fact-{label}"))
        .w_full()
        .min_w(0.0)
        .gap(10.0)
        .items_center()
        .help(tooltip)
        .child(
            el().w(62.0).child(
                text(label)
                    .font(TextStyle::new(12.0, 440.0).lh(17.0))
                    .color(t.faint),
            ),
        )
        .child(val_row)
}

fn render_inline_link(
    key: &'static str,
    label: &str,
    t: &PocketTokens,
    on_click: impl Fn(&mut DesktopState) + 'static,
) -> El {
    el().key(key)
        .px(6.0)
        .py(3.0)
        .radius(t.r_row)
        .hover_fill(t.card)
        .cursor(Cursor::Pointer)
        .on_press(on_click)
        .child(
            text(label)
                .font(TextStyle::new(12.0, 500.0).lh(16.0))
                .color(t.muted),
        )
}

/// Renders the centered Desktop Home splash screen inside the main pane.
pub fn render_home(s: &DesktopState, k: &Kit) -> El {
    let t = k.ext::<PocketTokens>();
    let pal = s.app.active_palette();
    let conn_color = connection_dot(&s.app.connection, &t);

    // 1. Borderless top row with subtle top-right Menu button
    let mut top_left = row().gap(8.0).items_center();
    if s.app.demo_mode {
        top_left = top_left.child(
            el().px(7.5)
                .py(2.0)
                .radius(t.r_pill)
                .fill(t.warn_soft)
                .border(1.0, t.warn.alpha(0.35))
                .child(text("Demo").font(k.ty.small_medium).color(t.warn)),
        );
    }

    let menu_btn = row()
        .key("home-top-menu")
        .h(32.0)
        .px(11.0)
        .gap(6.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.card)
        .border(1.0, t.hair)
        .hover_fill(t.card_raised)
        .hover_border(t.hair_strong)
        .cursor(Cursor::Pointer)
        .help("Workspace menu")
        .on_press(|s: &mut DesktopState| {
            s.run_named_action("session-menu");
        })
        .child(icons::svg(&icons::MENU, 14.0, t.muted))
        .child(text("Menu").font(k.ty.small_medium).color(t.text));

    let top_row = row()
        .key("home-top-row")
        .w_full()
        .px(20.0)
        .pt(14.0)
        .pb(4.0)
        .items_center()
        .justify_between()
        .child(top_left)
        .child(menu_btn);

    // 2. Top horizontal action strip:
    //    [Sign in to a provider (first-run)] [+ New session] [Launcher] [Appearance]
    let needs_provider = needs_provider_sign_in(s);
    let can_start = can_start_session(s);

    let default_folder = s
        .app
        .server_meta
        .default_cwd
        .as_deref()
        .filter(|p| !p.trim().is_empty())
        .or_else(|| {
            s.app
                .sessions
                .iter()
                .find(|sess| !sess.is_archived() && !sess.cwd.trim().is_empty())
                .map(|sess| sess.cwd.as_str())
        })
        .or(s.app.server_meta.home.as_deref())
        .map(cwd_basename)
        .unwrap_or("workspace");

    let sign_in_provider_btn = needs_provider.then(|| {
        row()
            .key("home-act-sign-in-provider")
            .h(42.0)
            .max_w_full()
            .px(14.0)
            .gap(8.0)
            .items_center()
            .radius(t.r_control)
            .fill(t.brand)
            .border(1.0, t.brand)
            .hover_fill(t.brand.alpha(0.90))
            .cursor(Cursor::Pointer)
            .help("Sign in to an AI provider to unlock models")
            .on_press(|s: &mut DesktopState| {
                s.run_named_action("providers");
            })
            .child(icons::svg(&icons::KEY, 15.0, t.brand_ink))
            .child(
                text("Sign in to a provider")
                    .font(TextStyle::new(13.5, 620.0).lh(18.0).tracking(-0.08))
                    .color(t.brand_ink),
            )
    });

    let new_session_pill = can_start.then(|| {
        let is_primary = !needs_provider;
        let (bg, border, hover_bg, hover_bdr, ink, folder_ink, key_ink, icon_ink) = if is_primary {
            (
                t.brand,
                t.brand,
                t.brand.alpha(0.90),
                t.brand,
                t.brand_ink,
                t.brand_ink.alpha(0.75),
                t.brand_ink.alpha(0.68),
                t.brand_ink,
            )
        } else {
            (
                t.card,
                t.hair,
                t.card_raised,
                t.hair_strong,
                t.text,
                t.muted,
                t.faint,
                t.muted,
            )
        };
        row()
            .key("home-act-new")
            .h(42.0)
            .max_w_full()
            .px(14.0)
            .gap(8.0)
            .items_center()
            .radius(t.r_control)
            .fill(bg)
            .border(1.0, border)
            .hover_fill(hover_bg)
            .hover_border(hover_bdr)
            .cursor(Cursor::Pointer)
            .help("Start a new session (Alt+N)")
            .on_press(|s: &mut DesktopState| {
                s.run_named_action("new-session");
            })
            .child(icons::svg(&icons::PLUS, 15.0, icon_ink))
            .child(
                text("New session")
                    .font(TextStyle::new(13.5, if is_primary { 620.0 } else { 540.0 }).lh(18.0).tracking(-0.08))
                    .color(ink),
            )
            .child(
                el().max_w(110.0).fluid().child(
                    text(default_folder)
                        .font(TextStyle::new(12.0, 480.0).mono().lh(16.0))
                        .color(folder_ink)
                        .truncate(),
                ),
            )
            .child(
                text("Alt N")
                    .font(TextStyle::new(11.0, 520.0).mono().lh(14.0))
                    .color(key_ink),
            )
    });

    let cmd_chord = icons::mod_chord("K");
    let launcher_label = if needs_provider {
        "Launcher"
    } else {
        "Find a session or command"
    };
    let search_bar = row()
        .key("home-act-launcher")
        .grow(1.0)
        .shrink()
        .flex_basis(if needs_provider { 170.0 } else { 220.0 })
        .min_w(if needs_provider { 140.0 } else { 180.0 })
        .max_w_full()
        .h(42.0)
        .px(14.0)
        .gap(9.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.card)
        .border(1.0, t.hair)
        .hover_fill(t.card_raised)
        .hover_border(t.hair_strong)
        .cursor(Cursor::Pointer)
        .help(format!("Open command palette ({cmd_chord})"))
        .on_press(|s: &mut DesktopState| {
            s.open_launcher("");
        })
        .child(icons::svg(&icons::SEARCH, 15.0, t.muted))
        .child(
            text(launcher_label)
                .font(TextStyle::new(13.5, 460.0).lh(18.0))
                .color(t.body)
                .grow(1.0)
                .fluid()
                .truncate(),
        )
        .child(render_keycap(&cmd_chord, &t));

    let appearance_btn = row()
        .key("home-act-appearance")
        .h(42.0)
        .max_w_full()
        .px(13.0)
        .gap(7.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.card)
        .border(1.0, t.hair)
        .hover_fill(t.card_raised)
        .hover_border(t.hair_strong)
        .cursor(Cursor::Pointer)
        .help(format!(
            "Appearance · {} ({})",
            s.app.look.label(),
            pal.name
        ))
        .on_press(|s: &mut DesktopState| {
            s.run_named_action("appearance");
        })
        .child(icons::svg(&icons::PALETTE, 15.0, t.brand))
        .child(
            text("Appearance")
                .font(TextStyle::new(13.0, 520.0).lh(18.0))
                .color(t.text),
        );

    let mut action_strip = row()
        .key("home-action-strip")
        .w_full()
        .flex_wrap()
        .gaps(8.0, 10.0)
        .items_center();
    if let Some(btn) = sign_in_provider_btn {
        action_strip = action_strip.child(btn);
    }
    if let Some(btn) = new_session_pill {
        action_strip = action_strip.child(btn);
    }
    action_strip = action_strip.child(search_bar).child(appearance_btn);

    // 3. Clean borderless editorial Session Table (up to 9 sessions)
    let counts = home_session_counts(s);
    let total_sessions = counts.total;
    let pinned_or_working = counts.pinned_or_working;
    let needs_attention = counts.needs_attention;

    let ref_ts = s
        .app
        .sessions
        .iter()
        .map(session_activity_ts)
        .max()
        .unwrap_or(0);

    let top_sessions = home_recent_sessions(s);

    let mut header_right = row().flex_wrap().gaps(4.0, 12.0).items_center();
    if needs_attention > 0 {
        header_right = header_right.child(
            row()
                .key("home-needs-attention-link")
                .gap(5.0)
                .px(6.0)
                .py(2.0)
                .radius(t.r_row)
                .items_center()
                .hover_fill(t.card)
                .cursor(Cursor::Pointer)
                .on_press(|s: &mut DesktopState| {
                    s.app.rail_dest = RailDestination::Sessions;
                    s.app.sidebar_tab = SidebarTab::Priority;
                    s.app.sidebar_folded = false;
                })
                .child(
                    text("Needs attention")
                        .font(TextStyle::new(12.0, 520.0).lh(16.0))
                        .color(t.warn),
                )
                .child(
                    text(needs_attention.to_string())
                        .font(TextStyle::new(11.5, 560.0).mono().lh(15.0))
                        .color(t.warn),
                )
                .child(icons::svg(&icons::CHEVRON_RIGHT, 13.0, t.warn)),
        );
    }
    if pinned_or_working > 0 {
        header_right = header_right.child(
            row()
                .key("home-pinned-working-link")
                .gap(5.0)
                .px(6.0)
                .py(2.0)
                .radius(t.r_row)
                .items_center()
                .hover_fill(t.card)
                .cursor(Cursor::Pointer)
                .on_press(|s: &mut DesktopState| {
                    s.app.rail_dest = RailDestination::Sessions;
                    s.app.sidebar_tab = SidebarTab::Priority;
                    s.app.sidebar_folded = false;
                })
                .child(
                    text("Pinned & working")
                        .font(TextStyle::new(12.0, 480.0).lh(16.0))
                        .color(t.muted),
                )
                .child(
                    text(pinned_or_working.to_string())
                        .font(TextStyle::new(11.5, 520.0).mono().lh(15.0))
                        .color(t.faint),
                )
                .child(icons::svg(&icons::CHEVRON_RIGHT, 13.0, t.faint)),
        );
    } else if needs_attention == 0 {
        header_right = header_right.child(
            text("Jump back in")
                .font(TextStyle::new(12.0, 460.0).lh(16.0))
                .color(t.faint),
        );
    }

    if total_sessions > 0 {
        header_right = header_right.child(
            row()
                .key("home-all-sessions-link")
                .gap(5.0)
                .px(6.0)
                .py(2.0)
                .radius(t.r_row)
                .items_center()
                .hover_fill(t.card)
                .cursor(Cursor::Pointer)
                .on_press(|s: &mut DesktopState| {
                    s.app.rail_dest = RailDestination::Sessions;
                    s.app.sidebar_tab = SidebarTab::Recent;
                    s.app.sidebar_folded = false;
                })
                .child(
                    text("All sessions")
                        .font(TextStyle::new(12.0, 480.0).lh(16.0))
                        .color(t.muted),
                )
                .child(
                    text(total_sessions.to_string())
                        .font(TextStyle::new(11.5, 520.0).mono().lh(15.0))
                        .color(t.faint),
                )
                .child(icons::svg(&icons::CHEVRON_RIGHT, 13.0, t.faint)),
        );
    }

    let section_header = row()
        .key("home-recent-header")
        .w_full()
        .pb(8.0)
        .flex_wrap()
        .gaps(4.0, 12.0)
        .items_center()
        .justify_between()
        .child(
            text("RECENT")
                .font(TextStyle::new(11.0, 620.0).lh(14.0).tracking(1.1))
                .color(t.muted),
        )
        .child(header_right);

    let session_table = if top_sessions.is_empty() {
        col()
            .key("home-jump-empty")
            .w_full()
            .py(34.0)
            .gap(8.0)
            .items_center()
            .child(
                text("No active sessions yet")
                    .font(TextStyle::new(14.5, 560.0).lh(20.0))
                    .color(t.text),
            )
            .child(
                text("Start a new session or connect to a Pi Pocket server to jump right in.")
                    .font(k.ty.small)
                    .color(t.muted)
                    .flow(),
            )
            .child(
                row()
                    .pt(6.0)
                    .flex_wrap()
                    .gaps(6.0, 10.0)
                    .items_center()
                    .child(render_inline_link(
                        "home-empty-connect",
                        "Connect server",
                        &t,
                        |s: &mut DesktopState| s.run_named_action("connect"),
                    ))
                    .child(text("·").font(k.ty.small).color(t.faint))
                    .child(render_inline_link(
                        "home-empty-import",
                        "Import Pi CLI sessions",
                        &t,
                        |s: &mut DesktopState| s.run_named_action("pi-sessions"),
                    )),
            )
    } else {
        let count = top_sessions.len();
        let mut rows_col = col().key("home-jump-rows").w_full();
        for (idx, sess) in top_sessions.into_iter().enumerate() {
            let seen = s.app.seen_at.get(&sess.id).copied().unwrap_or(0);
            let is_unread = sess
                .ended_at
                .is_some_and(|e| e.max(sess.updated_at) > seen)
                || sess.chat_at.is_some_and(|c| c > seen);

            rows_col = rows_col.child(render_session_row(
                idx + 1,
                sess,
                is_unread,
                ref_ts,
                &t,
                k,
            ));
            if idx + 1 < count {
                rows_col = rows_col.child(
                    el().key(format!("home-row-div-{idx}"))
                        .w_full()
                        .h(1.0)
                        .fill(t.hair.alpha(0.65)),
                );
            }
        }
        rows_col
    };

    let sub_links = row()
        .key("home-sub-links")
        .w_full()
        .pt(8.0)
        .flex_wrap()
        .gaps(4.0, 6.0)
        .items_center()
        .child(render_inline_link(
            "home-open-session",
            "Open a session",
            &t,
            |s: &mut DesktopState| s.open_launcher(""),
        ))
        .child(text("·").font(k.ty.small).color(t.faint))
        .child(render_inline_link(
            "home-all-sessions-inline",
            "All sessions",
            &t,
            |s: &mut DesktopState| {
                s.app.rail_dest = RailDestination::Sessions;
                s.app.sidebar_tab = SidebarTab::Recent;
                s.app.sidebar_folded = false;
            },
        ))
        .child(text("·").font(k.ty.small).color(t.faint))
        .child(render_inline_link(
            "home-pi-cli-inline",
            "Pi CLI sessions",
            &t,
            |s: &mut DesktopState| s.run_named_action("pi-sessions"),
        ));

    let recent_section = col()
        .key("home-recent-section")
        .w_full()
        .child(section_header)
        .child(el().w_full().h(1.0).fill(t.hair))
        .child(session_table)
        .child(sub_links);

    // 4. Clean borderless π Neofetch Footer (no card box, directly on pane surface)
    let user_handle = format_user_handle(s);
    let you_str = format_you_fact(s);

    let version_str = s
        .app
        .server_meta
        .pocket_version
        .as_deref()
        .filter(|v| !v.trim().is_empty())
        .map(|v| format!("v{}", v.trim_start_matches('v')))
        .unwrap_or_else(|| "desktop".to_string());

    let host_str = clean_server_host(s);
    let (guard_str, guard_color) = format_guard_fact(s, &t);
    let sessions_summary = format_sessions_fact(s, &counts);
    let theme_str = format_theme_fact(s, pal);
    let layout_str = format_layout_fact(s);

    let default_model_str = s
        .app
        .server_meta
        .default_model
        .as_ref()
        .map(|m| m.model_id.clone())
        .filter(|m| !m.trim().is_empty())
        .unwrap_or_else(|| "auto".to_string());

    let pi_glyph = el()
        .key("home-neofetch-pi")
        .w(64.0)
        .pt(2.0)
        .center()
        .child(
            text("π")
                .font(TextStyle::new(62.0, 760.0).lh(62.0))
                .color(t.brand),
        );

    let identity_header = row()
        .key("home-neofetch-identity")
        .w_full()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gaps(4.0, 10.0)
        .child(
            row()
                .gap(0.0)
                .items_center()
                .fluid()
                .child(
                    text(user_handle)
                        .font(TextStyle::new(13.5, 640.0).mono().lh(18.0))
                        .color(t.brand)
                        .truncate(),
                )
                .child(
                    text("@")
                        .font(TextStyle::new(13.5, 500.0).mono().lh(18.0))
                        .color(t.faint),
                )
                .child(
                    text("pi-pocket")
                        .font(TextStyle::new(13.5, 640.0).mono().lh(18.0))
                        .color(t.brand),
                ),
        )
        .child(
            row()
                .key("home-neofetch-conn")
                .gap(6.0)
                .px(7.0)
                .py(2.0)
                .radius(t.r_row)
                .items_center()
                .hover_fill(t.card)
                .cursor(Cursor::Pointer)
                .help("Configure server connection")
                .on_press(|s: &mut DesktopState| {
                    s.run_named_action("connect");
                })
                .child(el().size(6.5, 6.5).radius(t.r_pill).fill(conn_color))
                .child(
                    text(format!("Pi Pocket {version_str}"))
                        .font(TextStyle::new(11.5, 460.0).mono().lh(15.0))
                        .color(t.muted),
                ),
        );

    let meta_grid = el()
        .key("home-neofetch-grid")
        .w_full()
        .auto_fill_columns(216.0)
        .gaps(5.0, 16.0)
        .child(render_meta_kv("you", you_str, t.body, None, &t))
        .child(render_meta_kv("guard", guard_str, guard_color, None, &t))
        .child(render_meta_kv(
            "sessions",
            sessions_summary,
            t.body,
            None,
            &t,
        ))
        .child(render_meta_kv(
            "models",
            s.app.models.len().to_string(),
            t.body,
            None,
            &t,
        ))
        .child(render_meta_kv("theme", theme_str, t.body, None, &t))
        .child(render_meta_kv("layout", layout_str, t.body, None, &t))
        .child(render_meta_kv(
            "server",
            host_str,
            t.body,
            Some(conn_color),
            &t,
        ))
        .child(render_meta_kv(
            "folder",
            default_folder.to_string(),
            t.body,
            None,
            &t,
        ))
        .child(render_meta_kv(
            "model",
            default_model_str,
            t.body,
            None,
            &t,
        ));

    let swatches = [
        ("red", pal.red),
        ("yellow", pal.yellow),
        ("green", pal.green),
        ("cyan", pal.cyan),
        ("blue", pal.blue),
        ("magenta", pal.magenta),
        ("brand", pal.brand),
        ("fg", pal.fg),
    ];

    let mut swatch_strip = row()
        .key("home-neofetch-swatches")
        .gap(4.0)
        .items_center();

    for (name, hex) in swatches {
        swatch_strip = swatch_strip.child(
            el().key(format!("home-swatch-{name}"))
                .size(11.0, 11.0)
                .radius(2.5)
                .fill(color_u32(hex))
                .help(format!("{name}: #{hex:06x}")),
        );
    }

    let footer_links = row()
        .key("home-neofetch-links")
        .gap(4.0)
        .items_center()
        .flex_wrap()
        .child(render_inline_link(
            "home-link-providers",
            "Providers",
            &t,
            |s: &mut DesktopState| s.run_named_action("providers"),
        ))
        .child(text("·").font(k.ty.small).color(t.faint))
        .child(render_inline_link(
            "home-link-extensions",
            "Extensions",
            &t,
            |s: &mut DesktopState| s.run_named_action("extensions"),
        ))
        .child(text("·").font(k.ty.small).color(t.faint))
        .child(render_inline_link(
            "home-link-settings",
            "Settings",
            &t,
            |s: &mut DesktopState| s.run_named_action("settings"),
        ))
        .child(text("·").font(k.ty.small).color(t.faint))
        .child(render_inline_link(
            "home-link-shortcuts",
            "Shortcuts",
            &t,
            |s: &mut DesktopState| s.run_named_action("shortcuts"),
        ));

    let footer_bottom = row()
        .key("home-neofetch-bottom")
        .w_full()
        .pt(4.0)
        .gap(12.0)
        .items_center()
        .justify_between()
        .flex_wrap()
        .child(swatch_strip)
        .child(footer_links);

    let neofetch_footer = col()
        .key("home-neofetch-footer")
        .w_full()
        .pt(8.0)
        .gap(20.0)
        .child(el().w_full().h(1.0).fill(t.hair))
        .child(
            row()
                .key("home-neofetch-body")
                .w_full()
                .flex_wrap()
                .gaps(16.0, 22.0)
                .items_start()
                .child(pi_glyph)
                .child(
                    col()
                        .key("home-neofetch-meta")
                        .grow(1.0)
                        .shrink()
                        .flex_basis(250.0)
                        .min_w(0.0)
                        .gap(10.0)
                        .child(identity_header)
                        .child(meta_grid)
                        .child(footer_bottom),
                ),
        );

    let content = col()
        .key("home-content")
        .w_full()
        .max_w(760.0)
        .gap(26.0)
        .child(action_strip)
        .child(recent_section)
        .child(neofetch_footer);

    col()
        .key("home-root")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .fill(t.pane)
        .child(top_row)
        .child(
            col()
                .key("home-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .items_center()
                .px(24.0)
                .pt(14.0)
                .pb(36.0)
                .child(content)
                .scroll_bar(k),
        )
}
