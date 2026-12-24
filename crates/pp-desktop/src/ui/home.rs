use pp_protocol::types::{ConversationId, SessionListItem};
use pp_state::family::at_work;
use pp_state::{
    ConnectionStatus, Priority, RailDestination, SessionMark, SidebarTab, ThemeLook,
    folder_color_hex,
};
use rune::{Color, Cursor, El, ScrollSpec, TextStyle, col, el, row, text};
use rune_kit::{Kit, headless};

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::{KEYCAP, METADATA, PocketScrollBar, PocketTokens, color_u32};
use crate::ui::icons;
use crate::ui::motion::loaded;
use crate::ui::sheets_settings::widgets::{kit_focus_ring, sheet_button};
use crate::ui::working_mark::{WorkingKind, working_mark};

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

/// Summary counts of non-archived sessions matching `web/home.js:98-126`.
struct HomeSessionCounts {
    total: usize,
    working: usize,
    waiting: usize,
    pinned_or_working: usize,
    needs_attention: usize,
}

fn home_session_counts(s: &DesktopState) -> HomeSessionCounts {
    // X-83: the list's own rules (`Priority`): `needOf`, `atWork`, and `workCounts`.
    let priority = Priority::new(&s.app);
    let work = priority.work_counts();
    let mut counts = HomeSessionCounts {
        total: 0,
        working: work.working,
        waiting: work.waiting,
        pinned_or_working: 0,
        needs_attention: 0,
    };

    for sess in s.app.sessions.iter().filter(|sess| !sess.is_archived()) {
        counts.total += 1;
        if s.app.pinned_sessions.contains(&sess.id) || at_work(sess) {
            counts.pinned_or_working += 1;
        }
        if priority.need_of(sess).is_some() {
            counts.needs_attention += 1;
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

fn sessions_loading(s: &DesktopState, counts: &HomeSessionCounts) -> bool {
    counts.total == 0
        && matches!(
            s.app.connection,
            ConnectionStatus::Discovering
                | ConnectionStatus::Connecting { .. }
                | ConnectionStatus::Reconnecting { .. }
        )
}

/// Matches `web/home.js:128-134, 189`: `"<total> · <N> working · <M> waiting"` or `"Loading…"`.
fn format_sessions_fact(s: &DesktopState, counts: &HomeSessionCounts) -> String {
    if sessions_loading(s, counts) {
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
fn format_theme_fact(s: &DesktopState) -> String {
    let look = s.active_look_label();
    let resolved = crate::theme_kit::PocketTheme::from_state(s);
    if resolved.is_desktop {
        if let Some(dt) = s.app.desktop_theme.as_ref() {
            let name = dt.name.trim();
            if !name.is_empty() {
                return format!("{look} · {name} (desktop)");
            }
        }
        return format!("{look} · Desktop");
    }
    let server_look = s.active_server_look();
    let active_palette_id = s
        .app
        .preview_palette_id
        .as_deref()
        .unwrap_or(s.theme_id.as_str());
    if let Some(look_theme) = server_look
        && pp_state::split_palette_id(active_palette_id)
            .is_some_and(|(base, _)| base == look_theme.id)
    {
        return look.to_string();
    }
    let is_default_pocket_palette = resolved.stamp == "pocket-dark";
    if (server_look.is_none() && s.app.look == ThemeLook::Pocket && is_default_pocket_palette)
        || resolved.name.eq_ignore_ascii_case(look)
    {
        look.to_string()
    } else {
        format!("{look} · {}", resolved.name)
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

/// Returns up to 9 non-archived sessions for the Home RECENT list, in the order of the `Alt+1..9`
/// shortcuts and independent of `s.app.sidebar_search` (web `workspaceOrder().slice(0, 9)`).
fn home_recent_sessions(s: &DesktopState) -> Vec<&SessionListItem> {
    let mut ordered = Priority::new(&s.app).workspace_order();
    ordered.truncate(9);
    ordered
}

fn render_keycap(label: &str, t: &PocketTokens, k: &Kit) -> El {
    el().min_w(24.0)
        .px(6.0)
        .py(2.0)
        .center()
        .radius(t.r_pill)
        .fill(t.well)
        .border(1.0, t.hair)
        .a11y_hidden()
        .child(
            text(label)
                .font(k.text(KEYCAP))
                .color(t.muted),
        )
}

fn render_status_dot(
    mark: SessionMark,
    folder_color: Color,
    sess_id: ConversationId,
    t: &PocketTokens,
) -> El {
    match mark {
        SessionMark::Waiting => el()
            .size(14.0, 14.0)
            .radius(t.r_round)
            .fill(t.warn_soft)
            .center()
            .child(el().size(7.0, 7.0).radius(t.r_round).fill(t.warn)),
        SessionMark::Limited => el().size(14.0, 14.0).center().child(
            el().size(8.0, 8.0)
                .radius(t.r_round)
                .fill(Color::TRANSPARENT)
                .border(1.4, t.warn)
                .center()
                .child(el().size(2.5, 2.5).radius(t.r_round).fill(t.warn)),
        ),
        // OWN-1c: Home's "Jump back in" draws the web's working square (`web/home.js:69`,
        // `web/style.css:8823-8859`).
        SessionMark::Working => el().size(14.0, 14.0).center().child(
            crate::ui::working_mark::working_mark(
                crate::ui::working_mark::WorkingKind::Quadrant,
                8.0,
                folder_color,
                &format!("home-working-{sess_id}"),
                t,
            ),
        ),
        SessionMark::Failed => el()
            .size(14.0, 14.0)
            .radius(t.r_round)
            .fill(t.err_soft)
            .center()
            .child(el().size(7.0, 7.0).radius(t.r_round).fill(t.err)),
        SessionMark::FailedSeen => el().size(14.0, 14.0).center().child(
            el().size(7.5, 7.5)
                .radius(t.r_round)
                .fill(Color::TRANSPARENT)
                .border(1.4, t.err.alpha(0.65)),
        ),
        SessionMark::Fresh => el()
            .size(14.0, 14.0)
            .center()
            .child(el().size(7.0, 7.0).radius(t.r_round).fill(folder_color)),
        // As in the sidebar: nothing to tell, and the titles stay in line.
        SessionMark::Seen => el().size(14.0, 14.0),
    }
}

fn status_note(
    sess: &SessionListItem,
    mark: SessionMark,
    t: &PocketTokens,
) -> Option<(&'static str, Color)> {
    match mark {
        SessionMark::Waiting => {
            let label = if let Some(approval) = &sess.approval {
                if approval.form == Some(true) {
                    "Question"
                } else {
                    "Approval"
                }
            } else {
                "Waiting"
            };
            Some((label, t.warn))
        }
        SessionMark::Limited => Some(("At limit", t.warn)),
        SessionMark::Working => Some(("Working", t.body)),
        SessionMark::Failed => Some(("Failed", t.err)),
        SessionMark::FailedSeen => Some(("Failed", t.muted)),
        SessionMark::Fresh | SessionMark::Seen => {
            if sess.background.unwrap_or(0) > 0 {
                if sess.background_queued == sess.background {
                    Some(("Queued", t.warn))
                } else {
                    Some(("Working", t.body))
                }
            } else {
                None
            }
        }
    }
}

/// Matches web `@container splash (max-width: 639px)` (`web/style.css:10507`):
/// when the Home pane is narrow, RECENT rows stack folder, status, and age under the title
/// so session titles stay readable instead of collapsing to 8-10 characters.
const HOME_COMPACT_PANE_W: f32 = 639.0;

fn home_rows_compact(s: &DesktopState, k: &Kit) -> bool {
    let threshold = HOME_COMPACT_PANE_W * k.text_scale().max(1.0);
    if let Some(compact) = rune::memo::layout_with("home-root", move |r: [f32; 4]| {
        r[2] > 0.0 && r[2] <= threshold
    }) {
        return compact;
    }
    if let Some(win_w) = rune::memo::window_width() {
        let mut used = 64.0 + 22.0; // rail + workspace padding/gap
        if !s.app.sidebar_folded {
            used += s.sidebar_pane.width().clamp(220.0, 480.0) + 10.0;
        }
        if s.app.inspector.is_open() && win_w > 1100.0 {
            used += s.inspector_pane.width().clamp(280.0, 960.0) + 10.0;
        }
        return (win_w - used).max(320.0) <= threshold;
    }
    false
}

#[allow(clippy::too_many_arguments)]
fn render_session_row(
    slot: usize,
    sess: &SessionListItem,
    mark: SessionMark,
    is_unread: bool,
    ref_ts: u64,
    compact: bool,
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
    let shortcut_a11y = if slot <= 5 {
        format!("{slot}, Alt+{slot}")
    } else {
        format!("Alt+{slot}")
    };

    let status_note = status_note(sess, mark, t);
    let short_model = sess
        .model
        .as_deref()
        .filter(|m| !m.trim().is_empty())
        .map(|model| model.rsplit('/').next().unwrap_or(model));

    let mut label_parts: Vec<&str> = if compact {
        vec![sess.display_title(), folder_name]
    } else {
        vec![folder_name, sess.display_title()]
    };
    if let Some((label, _)) = status_note {
        label_parts.push(label);
    } else if let Some(short) = short_model {
        label_parts.push(short);
    }
    if !age.is_empty() {
        label_parts.push(age.as_str());
    }
    let row_label = label_parts.join(" ");

    if compact {
        let mut meta_row = row().w_full().fluid().gap(8.0).items_center().child(
            text(folder_name)
                .font(k.text(METADATA))
                .color(t.muted)
                .grow(1.0)
                .fluid()
                .truncate(),
        );

        if let Some((label, color)) = status_note {
            meta_row = meta_row.child(
                text(label)
                    .font(k.text(TextStyle::new(11.5, 540.0).lh(15.0)))
                    .color(color),
            );
        } else if let Some(short_model) = short_model {
            meta_row = meta_row.child(
                el().max_w(96.0).fluid().child(
                    text(short_model)
                        .font(k.text(METADATA))
                        .color(t.muted)
                        .truncate(),
                ),
            );
        }

        if is_unread && status_note.is_none() {
            meta_row = meta_row.child(el().size(6.0, 6.0).radius(t.r_round).fill(t.ok));
        }

        if !age.is_empty() {
            meta_row = meta_row.child(
                text(age)
                    .font(k.text(METADATA))
                    .color(t.muted),
            );
        }

        let compact_row = row()
            .key(format!("home-jump-{sess_id}"))
            .w_full()
            .min_h(52.0)
            .px(10.0)
            .py(7.0)
            .gap(10.0)
            .items_center()
            .radius(t.r_row)
            .fill(Color::TRANSPARENT)
            .hover_fill(k.c.surface_hover)
            .child(render_status_dot(mark, folder_color, sess_id, t))
            .child(
                col()
                    .grow(1.0)
                    .fluid()
                    .gap(2.0)
                    .child(
                        text(sess.display_title())
                            .font(k.text(TextStyle::new(14.0, 560.0).lh(19.0).tracking(-0.08)))
                            .color(t.text)
                            .w_full()
                            .fluid()
                            .truncate(),
                    )
                    .child(meta_row),
            )
            .child(render_keycap(&shortcut_label, t, k));

        return headless::Button::new(kit_focus_ring(
            compact_row.cursor(Cursor::Pointer).hit(),
            k,
        ))
        .label(row_label)
        .shortcut(shortcut_a11y)
        .press_on_return(true)
        .on_press(move |s: &mut DesktopState| {
            s.select_session(sess_id);
        })
        .build();
    }

    let mut row_el = row()
        .key(format!("home-jump-{sess_id}"))
        .w_full()
        .min_h(46.0)
        .py(4.0)
        .px(10.0)
        .gap(10.0)
        .items_center()
        .radius(t.r_row)
        .fill(Color::TRANSPARENT)
        .hover_fill(k.c.surface_hover)
        .child(render_status_dot(mark, folder_color, sess_id, t))
        .child(
            el().w(96.0).fluid().child(
                text(folder_name)
                    .font(k.text(TextStyle::new(12.0, 440.0).mono().lh(16.0)))
                    .color(t.muted)
                    .truncate(),
            ),
        )
        .child(
            text(sess.display_title())
                .font(k.text(TextStyle::new(14.0, 560.0).lh(19.0).tracking(-0.08)))
                .color(t.text)
                .grow(1.0)
                .fluid()
                .truncate(),
        );

    if let Some((label, color)) = status_note {
        row_el = row_el.child(
            text(label)
                .font(k.text(TextStyle::new(12.0, 540.0).lh(16.0)))
                .color(color),
        );
    } else if let Some(short_model) = short_model {
        row_el = row_el.child(
            el().max_w(120.0).fluid().child(
                text(short_model)
                    .font(k.text(METADATA))
                    .color(t.muted)
                    .truncate(),
            ),
        );
    }

    if is_unread && status_note.is_none() {
        row_el = row_el.child(el().size(6.0, 6.0).radius(t.r_round).fill(t.ok));
    }

    if !age.is_empty() {
        row_el = row_el.child(
            row().min_w(28.0).justify_end().items_center().child(
                text(age)
                    .font(k.text(METADATA))
                    .color(t.muted),
            ),
        );
    }

    let wide_row = row_el.child(render_keycap(&shortcut_label, t, k));
    headless::Button::new(kit_focus_ring(
        wide_row.cursor(Cursor::Pointer).hit(),
        k,
    ))
    .label(row_label)
    .shortcut(shortcut_a11y)
    .press_on_return(true)
    .on_press(move |s: &mut DesktopState| {
        s.select_session(sess_id);
    })
    .build()
}

fn render_meta_kv(
    k: &Kit,
    label: &str,
    value: String,
    value_color: Color,
    dot: Option<Color>,
    t: &PocketTokens,
) -> El {
    let tooltip = format!("{label}: {value}");
    let mut val_row = row().grow(1.0).fluid().gap(6.0).items_center();
    if let Some(c) = dot {
        val_row = val_row.child(el().size(6.5, 6.5).radius(t.r_round).fill(c));
    }
    val_row = val_row.child(
        text(value)
            .font(k.text(TextStyle::new(12.0, 460.0).lh(17.0)))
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
            el().w(k.text_size(62.0)).max_w_frac(0.48).child(
                text(label)
                    .font(k.text(TextStyle::new(12.0, 440.0).lh(17.0)))
                    .color(t.muted)
                    .truncate(),
            ),
        )
        .child(val_row)
}

fn render_inline_link(
    key: &'static str,
    label: &str,
    t: &PocketTokens,
    k: &Kit,
    on_click: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let body = el()
        .key(key)
        .min_w(24.0)
        .min_h(24.0)
        .px(6.0)
        .py(4.0)
        .items_center()
        .radius(t.r_row)
        .hover_fill(t.card)
        .child(
            text(label)
                .font(k.text(TextStyle::new(12.0, 500.0).lh(16.0)))
                .color(t.muted),
        );
    sheet_button(body, label, false, k, on_click)
}

/// Renders the centered Desktop Home splash screen inside the main pane.
pub fn render_home(s: &DesktopState, k: &Kit) -> El {
    let t = k.ext::<PocketTokens>();
    let resolved = crate::theme_kit::PocketTheme::from_state(s);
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

    let menu_btn =
        super::topbar::render_menu_button("home-top-menu".into(), "Workspace menu", s, k);

    let top_row = row()
        .key("home-top-row")
        .w_full()
        // The Menu button is where the one of a chat is.
        .h(super::topbar::BAR_H)
        .px(super::topbar::BAR_PAD_X)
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
        let body = row()
            .key("home-act-sign-in-provider")
            .min_h(42.0)
            .py(4.0)
            .max_w_full()
            .px(14.0)
            .gap(8.0)
            .items_center()
            .radius(t.r_control)
            .fill(t.brand_fill)
            .border(1.0, t.brand_fill)
            .hover_fill(t.brand_fill_hover)
            .press_fill(t.brand_fill_pressed)
            .motion(crate::ui::motion::control())
            .help("Sign in to an AI provider to unlock models")
            .child(icons::svg(&icons::KEY, 15.0, t.brand_fill_ink).a11y_hidden())
            .child(
                text("Sign in to a provider")
                    .font(k.text(TextStyle::new(13.5, 620.0).lh(18.0).tracking(-0.08)))
                    .color(t.brand_fill_ink),
            );
        sheet_button(body, "Sign in to a provider", false, k, |s: &mut DesktopState| {
            s.run_named_action("providers");
        })
    });

    let workspaces = crate::ui::workspaces::WorkspaceView::of(s);
    let workspace = workspaces.as_ref().and_then(|view| view.current.as_ref());
    // Where New starts: the workspace that shows, or the usual folder.
    let start_in = match (&workspaces, workspace) {
        (Some(_), None) => None,
        (_, Some(item)) => Some(item.name.as_str()),
        (None, None) => Some(default_folder),
    };

    let new_session_pill = can_start.then(|| {
        let is_primary = !needs_provider;
        let (bg, border, hover_bg, hover_bdr, ink, detail_ink) = if is_primary {
            (
                t.brand_fill,
                t.brand_fill,
                t.brand_fill_hover,
                t.brand_fill,
                t.brand_fill_ink,
                t.brand_fill_ink,
            )
        } else {
            (t.card, t.hair, t.card_raised, t.hair_strong, t.text, t.muted)
        };
        let body = row()
            .key("home-act-new")
            .min_h(42.0)
            .py(4.0)
            .max_w_full()
            .px(14.0)
            .gap(8.0)
            .items_center()
            .radius(t.r_control)
            .fill(bg)
            .border(1.0, border)
            .hover_fill(hover_bg)
            .press_fill(if is_primary { t.brand_fill_pressed } else { k.c.pressed })
            .motion(crate::ui::motion::control())
            .hover_border(hover_bdr)
            .help("Start a new session (Alt+N)")
            .child(icons::svg(&icons::PLUS, 15.0, detail_ink).a11y_hidden())
            .child(
                text("New session")
                    .font(k.text(TextStyle::new(13.5, if is_primary { 620.0 } else { 540.0 }).lh(18.0).tracking(-0.08)))
                    .color(ink),
            )
            .children(start_in.map(|place| {
                el().max_w(110.0).fluid().child(
                    text(place)
                        .font(k.text(TextStyle::new(12.0, 480.0).mono().lh(16.0)))
                        .color(detail_ink)
                        .truncate(),
                )
            }))
            .child(
                text("Alt N")
                    .font(k.text(KEYCAP))
                    .color(detail_ink)
                    .a11y_hidden(),
            );
        headless::Button::new(kit_focus_ring(body.cursor(Cursor::Pointer).hit(), k))
            .label(format!("New session {}", start_in.unwrap_or_default()).trim_end())
            .shortcut("Alt+N")
            .press_on_return(true)
            .on_press(|s: &mut DesktopState| s.start_new_session(true))
            .build()
    });

    let cmd_chord = icons::mod_chord("K");
    let launcher_label = if needs_provider {
        "Launcher"
    } else {
        "Find a session or command"
    };
    let search_bar_body = row()
        .key("home-act-launcher")
        .grow(1.0)
        .shrink()
        .flex_basis(if needs_provider { 170.0 } else { 220.0 })
        .min_w(if needs_provider { 140.0 } else { 180.0 })
        .max_w_full()
        .min_h(42.0)
        .py(4.0)
        .px(14.0)
        .gap(9.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.card)
        .border(1.0, t.hair)
        .hover_fill(t.card_raised)
        .hover_border(t.hair_strong)
        .press_fill(k.c.pressed)
        .motion(crate::ui::motion::control())
        .help(format!("Open command palette ({cmd_chord})"))
        .child(icons::svg(&icons::SEARCH, 15.0, t.muted).a11y_hidden())
        .child(
            text(launcher_label)
                .font(k.text(TextStyle::new(13.5, 460.0).lh(18.0)))
                .color(t.body)
                .grow(1.0)
                .fluid()
                .truncate(),
        )
        .child(render_keycap(&cmd_chord, &t, k));
    let search_bar = headless::Button::new(kit_focus_ring(
        search_bar_body.cursor(Cursor::Pointer).hit(),
        k,
    ))
    .label(launcher_label)
    .shortcut(cmd_chord)
    .press_on_return(true)
    .on_press(|s: &mut DesktopState| {
        s.open_launcher("");
    })
    .build();

    let appearance_btn = sheet_button(
        row()
            .key("home-act-appearance")
            .min_h(42.0)
            .py(4.0)
            .max_w_full()
            .px(13.0)
            .gap(7.0)
            .items_center()
            .radius(t.r_control)
            .fill(t.card)
            .border(1.0, t.hair)
            .hover_fill(t.card_raised)
            .hover_border(t.hair_strong)
            .press_fill(k.c.pressed)
            .motion(crate::ui::motion::control())
            .help(format!(
                "Appearance · {} ({})",
                s.active_look_label(),
                resolved.name
            ))
            .child(icons::svg(&icons::PALETTE, 15.0, t.brand).a11y_hidden())
            .child(
                text("Appearance")
                    .font(k.text(TextStyle::new(13.0, 520.0).lh(18.0)))
                    .color(t.text),
            ),
        "Appearance",
        false,
        k,
        |s: &mut DesktopState| {
            s.run_named_action("appearance");
        },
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

    let mut header_right = row()
        .fluid()
        .max_w_full()
        .flex_wrap()
        .gaps(4.0, 12.0)
        .items_center();
    if needs_attention > 0 {
        header_right = header_right.child(sheet_button(
            row()
                .key("home-needs-attention-link")
                .min_w(24.0)
                .min_h(24.0)
                .gap(5.0)
                .px(6.0)
                .py(3.0)
                .radius(t.r_row)
                .items_center()
                .hover_fill(t.card)
                .child(
                    text("Needs attention")
                        .font(k.text(TextStyle::new(12.0, 520.0).lh(16.0)))
                        .color(t.warn),
                )
                .child(
                    text(needs_attention.to_string())
                        .font(k.text(TextStyle::new(11.5, 560.0).mono().lh(15.0)))
                        .color(t.warn),
                )
                .child(icons::svg(&icons::CHEVRON_RIGHT, 13.0, t.warn).a11y_hidden()),
            format!("Needs attention {needs_attention}"),
            false,
            k,
            |s: &mut DesktopState| {
                s.app.rail_dest = RailDestination::Sessions;
                s.app.sidebar_tab = SidebarTab::Priority;
                s.app.sidebar_folded = false;
            },
        ));
    }
    if pinned_or_working > 0 {
        header_right = header_right.child(sheet_button(
            row()
                .key("home-pinned-working-link")
                .min_w(24.0)
                .min_h(24.0)
                .gap(5.0)
                .px(6.0)
                .py(3.0)
                .radius(t.r_row)
                .items_center()
                .hover_fill(t.card)
                .child(
                    text("Pinned & working")
                        .font(k.text(TextStyle::new(12.0, 480.0).lh(16.0)))
                        .color(t.muted),
                )
                .child(
                    text(pinned_or_working.to_string())
                        .font(k.text(TextStyle::new(11.5, 520.0).mono().lh(15.0)))
                        .color(t.muted),
                )
                .child(icons::svg(&icons::CHEVRON_RIGHT, 13.0, t.faint).a11y_hidden()),
            format!("Pinned & working {pinned_or_working}"),
            false,
            k,
            |s: &mut DesktopState| {
                s.app.rail_dest = RailDestination::Sessions;
                s.app.sidebar_tab = SidebarTab::Priority;
                s.app.sidebar_folded = false;
            },
        ));
    } else if total_sessions > 0 && needs_attention == 0 {
        header_right = header_right.child(
            text("Jump back in")
                .font(k.text(TextStyle::new(12.0, 460.0).lh(16.0)))
                .color(t.muted),
        );
    }

    if total_sessions > 0 {
        header_right = header_right.child(sheet_button(
            row()
                .key("home-all-sessions-link")
                .min_w(24.0)
                .min_h(24.0)
                .gap(5.0)
                .px(6.0)
                .py(3.0)
                .radius(t.r_row)
                .items_center()
                .hover_fill(t.card)
                .child(
                    text("All sessions")
                        .font(k.text(TextStyle::new(12.0, 480.0).lh(16.0)))
                        .color(t.muted),
                )
                .child(
                    text(total_sessions.to_string())
                        .font(k.text(TextStyle::new(11.5, 520.0).mono().lh(15.0)))
                        .color(t.muted),
                )
                .child(icons::svg(&icons::CHEVRON_RIGHT, 13.0, t.faint).a11y_hidden()),
            format!("All sessions {total_sessions}"),
            false,
            k,
            |s: &mut DesktopState| {
                s.app.rail_dest = RailDestination::Sessions;
                s.app.sidebar_tab = SidebarTab::Recent;
                s.app.sidebar_folded = false;
            },
        ));
    }

    let section_header = row()
        .key("home-recent-header")
        .w_full()
        .pb(8.0)
        .flex_wrap()
        .gaps(4.0, 12.0)
        .items_center()
        .justify_between()
        .child(match (&workspaces, workspace) {
            (Some(view), Some(item)) => row()
                .key("home-workspace")
                .gap(10.0)
                .min_w(0.0)
                .items_center()
                .child(view.mark(s, item, 24.0, k))
                .child(
                    text(&item.name)
                        .font(k.text(TextStyle::new(19.0, 650.0).lh(26.0)))
                        .color(t.text)
                        .truncate(),
                ),
            _ => text("RECENT")
                .font(k.text(TextStyle::new(11.0, 620.0).lh(14.0).tracking(1.1)))
                .color(t.muted),
        })
        .children(workspace.is_none().then_some(header_right));

    let session_table = if sessions_loading(s, &counts) {
        row()
            .key("home-jump-loading")
            .w_full()
            .min_h(150.0)
            .gap(8.0)
            .center()
            .child(working_mark(WorkingKind::Spinner, 14.0, t.brand, "home-spinner", &t))
            .child(text("Loading sessions…").font(k.ty.ui_medium).color(t.muted))
    } else if top_sessions.is_empty() && workspace.is_some() {
        text("No sessions yet")
            .key("home-workspace-empty")
            .font(k.ty.ui)
            .color(t.muted)
            .py(18.0)
    } else if top_sessions.is_empty() {
        col()
            .key("home-jump-empty")
            .w_full()
            .py(34.0)
            .gap(8.0)
            .items_center()
            .child(
                text("No active sessions yet")
                    .font(k.text(TextStyle::new(14.5, 560.0).lh(20.0)))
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
                        k,
                        |s: &mut DesktopState| s.run_named_action("connect"),
                    ))
                    .child(text("·").font(k.ty.small).color(t.faint))
                    .child(render_inline_link(
                        "home-empty-import",
                        "Import Pi CLI sessions",
                        &t,
                        k,
                        |s: &mut DesktopState| s.run_named_action("pi-sessions"),
                    )),
            )
    } else {
        let count = top_sessions.len();
        let compact_rows = home_rows_compact(s, k);
        let priority = Priority::new(&s.app);
        let mut rows_col = col().key("home-jump-rows").w_full();
        for (idx, sess) in top_sessions.into_iter().enumerate() {
            let mark = priority.session_mark(sess);
            let is_unread = priority.unread(sess);

            rows_col = rows_col.child(render_session_row(
                idx + 1,
                sess,
                mark,
                is_unread,
                ref_ts,
                compact_rows,
                &t,
                k,
            ));
            if idx + 1 < count {
                rows_col = rows_col.child(
                    el().key(format!("home-row-div-{idx}"))
                        .w_full()
                        .h(1.0)
                        .fill(t.hair),
                );
            }
        }
        loaded(rows_col)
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
            k,
            |s: &mut DesktopState| s.open_launcher(""),
        ))
        .child(text("·").font(k.ty.small).color(t.faint))
        .child(render_inline_link(
            "home-all-sessions-inline",
            "All sessions",
            &t,
            k,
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
            k,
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
    let theme_str = format_theme_fact(s);
    let layout_str = format_layout_fact(s);

    let default_model_str = s
        .app
        .server_meta
        .default_model
        .as_ref()
        .map(|m| m.model_id.clone())
        .filter(|m| !m.trim().is_empty())
        .unwrap_or_else(|| "auto".to_string());

    // Web Lantern `themes/lantern/frame.css:220-232`: Home π uses `color-mix(--brand 78%, --bg)`
    // and `owner@pi-pocket` uses `--text`. Pocket look keeps `t.brand` and `t.faint` for `@`.
    let pi_color = if t.is_lantern {
        crate::theme_kit::mix(t.brand, t.pane, 0.22)
    } else {
        t.brand
    };
    let identity_color = if t.is_lantern { t.text } else { t.brand };
    let at_color = if t.is_lantern { t.text } else { t.faint };

    let pi_glyph = el()
        .key("home-neofetch-pi")
        .w(64.0)
        .pt(2.0)
        .center()
        .child(
            text("π")
                .font(TextStyle::new(62.0, 760.0).lh(62.0))
                .color(pi_color),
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
                        .font(k.text(TextStyle::new(13.5, 640.0).mono().lh(18.0)))
                        .color(identity_color)
                        .truncate(),
                )
                .child(
                    text("@")
                        .font(k.text(TextStyle::new(13.5, 500.0).mono().lh(18.0)))
                        .color(at_color),
                )
                .child(
                    text("pi-pocket")
                        .font(k.text(TextStyle::new(13.5, 640.0).mono().lh(18.0)))
                        .color(identity_color),
                ),
        )
        .child(sheet_button(
            row()
                .key("home-neofetch-conn")
                .min_w(24.0)
                .min_h(24.0)
                .gap(6.0)
                .px(7.0)
                .py(4.0)
                .radius(t.r_row)
                .items_center()
                .hover_fill(t.card)
                .help("Configure server connection")
                .child(t.status_dot(6.5, conn_color))
                .child(
                    text(format!("Pi Pocket {version_str}"))
                        .font(k.text(TextStyle::new(11.5, 460.0).mono().lh(15.0)))
                        .color(t.muted),
                ),
            format!("Pi Pocket {version_str}, configure server connection"),
            false,
            k,
            |s: &mut DesktopState| {
                s.run_named_action("connect");
            },
        ));

    let meta_grid = el()
        .key("home-neofetch-grid")
        .w_full()
        .auto_fill_columns(216.0)
        .gaps(5.0, 16.0)
        .child(render_meta_kv(k, "you", you_str, t.body, None, &t))
        .child(render_meta_kv(k, "guard", guard_str, guard_color, None, &t))
        .child(render_meta_kv(
            k,
            "sessions",
            sessions_summary,
            t.body,
            None,
            &t,
        ))
        .child(render_meta_kv(
            k,
            "models",
            s.app.models.len().to_string(),
            t.body,
            None,
            &t,
        ))
        .child(render_meta_kv(k, "theme", theme_str, t.body, None, &t))
        .child(render_meta_kv(k, "layout", layout_str, t.body, None, &t))
        .child(render_meta_kv(
            k,
            "server",
            host_str,
            t.body,
            Some(conn_color),
            &t,
        ))
        .child(render_meta_kv(
            k,
            "folder",
            default_folder.to_string(),
            t.body,
            None,
            &t,
        ))
        .child(render_meta_kv(
            k,
            "model",
            default_model_str,
            t.body,
            None,
            &t,
        ));

    let spec = resolved.spec;
    let swatches = [
        ("red", spec.red),
        ("yellow", spec.yellow),
        ("green", spec.green),
        ("cyan", spec.cyan),
        ("blue", spec.blue),
        ("magenta", spec.magenta),
        ("accent", spec.accent),
        ("fg", spec.fg),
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

    let footer_link_with_sep = |link: El| {
        row()
            .gap(4.0)
            .items_center()
            .child(link)
            .child(text("·").font(k.ty.small).color(t.faint))
    };

    let footer_links = row()
        .key("home-neofetch-links")
        .fluid()
        .gap(4.0)
        .items_center()
        .flex_wrap()
        .child(footer_link_with_sep(render_inline_link(
            "home-link-providers",
            "Providers",
            &t,
            k,
            |s: &mut DesktopState| s.run_named_action("providers"),
        )))
        .child(footer_link_with_sep(render_inline_link(
            "home-link-extensions",
            "Extensions",
            &t,
            k,
            |s: &mut DesktopState| s.run_named_action("extensions"),
        )))
        .child(footer_link_with_sep(render_inline_link(
            "home-link-settings",
            "Settings",
            &t,
            k,
            |s: &mut DesktopState| s.run_named_action("settings"),
        )))
        .child(render_inline_link(
            "home-link-shortcuts",
            "Shortcuts",
            &t,
            k,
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
                .pocket_scroll_bar(k),
        )
}

#[cfg(test)]
mod tests {
    use pp_protocol::types::{DesktopTheme, GuardStatus, ModelSummary, SessionApprovalBrief};
    use pp_state::{ConnectionStatus, ThemeLook};
    use rune::{Env, Runtime};

    use super::{
        can_start_session, format_guard_fact, format_layout_fact, format_sessions_fact,
        format_theme_fact, format_you_fact, home_recent_sessions, home_session_counts,
        needs_provider_sign_in,
    };
    use crate::app_state::DesktopState;
    use crate::text_flow::check::{assert_no_horizontal_overflow, rect_of};
    use crate::theme_kit::{PocketTokens, build_kit_cached_for_state};

    fn home_state() -> DesktopState {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("home");
        st
    }

    fn run_home(st: DesktopState, viewport: (f32, f32)) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(st, crate::ui::render_root, viewport, Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }
        rt
    }

    fn all_texts(rt: &Runtime<DesktopState>) -> Vec<String> {
        rt.elements()
            .into_iter()
            .filter(|e| !e.exiting)
            .filter_map(|e| e.text)
            .collect()
    }

    fn has_key(rt: &Runtime<DesktopState>, key: &str) -> bool {
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.key.as_deref() == Some(key))
    }

    #[test]
    fn conversation_size_keeps_home_shortcuts_and_action_strip_fixed() {
        let normal = run_home(home_state(), (1280.0, 900.0));
        let mut st = home_state();
        st.app.font_size = 32.0;
        let rt = run_home(st, (1280.0, 900.0));
        assert_no_horizontal_overflow(&rt, "home-", "large Home text");
        let shortcut = rt.elements().into_iter()
            .find(|e| e.text.as_deref() == Some("Alt N"))
            .unwrap();
        assert_eq!(shortcut.text_style.unwrap().size, super::KEYCAP.size);
        let button = rect_of(&rt, "home-act-new");
        assert_eq!(button, rect_of(&normal, "home-act-new"));
        assert!(shortcut.rect[0] + shortcut.rect[2] <= button[0] + button[2]);
    }

    #[test]
    fn home_waits_for_sessions_before_showing_empty_actions() {
        let mut st = home_state();
        st.app.sessions.clear();
        st.app.connection = ConnectionStatus::Connecting { url: String::new() };
        let mut rt = run_home(st, (800.0, 600.0));
        assert!(has_key(&rt, "home-jump-loading"));
        assert!(!has_key(&rt, "home-jump-empty"));
        rt.update(|s, _| {
            s.app.connection = ConnectionStatus::Connected { url: String::new() };
        });
        rt.frame(2.0);
        assert!(has_key(&rt, "home-empty-connect"));
        assert!(!has_key(&rt, "home-jump-loading"));
    }

    #[test]
    fn home_responsive_layout_at_900_and_1280_has_no_overflow() {
        for (vp, label) in [
            ((900.0, 700.0), "L-014 home 900x700"),
            ((1280.0, 800.0), "L-014 home 1280x800"),
            ((1920.0, 1080.0), "L-014 home 1920x1080"),
        ] {
            let rt = run_home(home_state(), vp);
            assert_no_horizontal_overflow(&rt, "home-", label);

            let strip = rect_of(&rt, "home-action-strip");
            let appearance = rect_of(&rt, "home-act-appearance");
            assert!(
                appearance[0] + appearance[2] <= strip[0] + strip[2] + 1.0,
                "{label}: Appearance button {appearance:?} clips past action strip {strip:?}"
            );
            assert!(
                appearance[0] + appearance[2] <= vp.0 + 1.0,
                "{label}: Appearance button {appearance:?} clips past viewport {vp:?}"
            );

            let fact_you = rect_of(&rt, "home-fact-you");
            let fact_guard = rect_of(&rt, "home-fact-guard");
            let fact_layout = rect_of(&rt, "home-fact-layout");
            assert!(
                fact_you[2] >= 200.0 && fact_layout[2] >= 200.0,
                "{label}: facts cells too narrow (you={fact_you:?}, layout={fact_layout:?})"
            );
            if vp.0 <= 900.0 {
                // At 900x700, Appearance wraps cleanly onto a second row below New session
                // and the facts grid stacks into a readable single-column list.
                let new_btn = rect_of(&rt, "home-act-new");
                assert!(
                    appearance[1] > new_btn[1] + 10.0,
                    "900x700: expected Appearance {appearance:?} to wrap below New session {new_btn:?}"
                );
                assert!(
                    fact_guard[1] > fact_you[1] + 5.0,
                    "900x700: expected facts grid to stack (you={fact_you:?}, guard={fact_guard:?})"
                );
            } else {
                // At 1280x800+, facts grid uses 2 columns side by side.
                assert!(
                    (fact_guard[1] - fact_you[1]).abs() <= 1.0 && fact_guard[0] > fact_you[0] + 100.0,
                    "{label}: expected 2-column facts grid (you={fact_you:?}, guard={fact_guard:?})"
                );
            }
        }
    }

    #[test]
    fn home_recent_list_ignores_sidebar_search() {
        let mut st = home_state();
        let baseline_ids: Vec<u64> = home_recent_sessions(&st).iter().map(|s| s.id).collect();
        assert!(!baseline_ids.is_empty(), "demo home must have active sessions");

        st.app.sidebar_search = "no-such-session-query-xyz".to_string();
        let filtered_ids: Vec<u64> = home_recent_sessions(&st).iter().map(|s| s.id).collect();
        assert_eq!(
            baseline_ids, filtered_ids,
            "L-029: Home RECENT list must stay independent of sidebar_search"
        );

        let rt = run_home(st, (1280.0, 800.0));
        for id in &baseline_ids {
            assert!(
                has_key(&rt, &format!("home-jump-{id}")),
                "L-029: expected home-jump-{id} row to stay visible during sidebar search"
            );
        }
    }

    #[test]
    fn home_promotes_sign_in_provider_when_owner_has_no_models() {
        let mut st = home_state();
        st.app.user.role = "owner".to_string();
        st.app.models.clear();
        assert!(needs_provider_sign_in(&st));
        assert!(can_start_session(&st));

        let rt = run_home(st, (1280.0, 800.0));
        assert!(
            has_key(&rt, "home-act-sign-in-provider"),
            "P-038: owner with 0 models must see Sign in to a provider"
        );
        let sign_in = rect_of(&rt, "home-act-sign-in-provider");
        let new_btn = rect_of(&rt, "home-act-new");
        assert!(
            sign_in[0] < new_btn[0],
            "P-038: Sign in to a provider {sign_in:?} must appear before New session {new_btn:?}"
        );
        let texts = all_texts(&rt);
        assert!(
            texts.iter().any(|t| t == "Sign in to a provider"),
            "P-038: expected Sign in to a provider button text"
        );
        assert!(
            texts.iter().any(|t| t == "Launcher"),
            "P-038: launcher label shortens to Launcher when sign-in button is shown"
        );
        assert_no_horizontal_overflow(&rt, "home-", "P-038 first-run 1280x800");

        // Also check first-run wraps cleanly at 900x700.
        let mut st_narrow = home_state();
        st_narrow.app.user.role = "owner".to_string();
        st_narrow.app.models.clear();
        let rt_narrow = run_home(st_narrow, (900.0, 700.0));
        assert_no_horizontal_overflow(&rt_narrow, "home-", "P-038 first-run 900x700");

        // Owner with at least one model hides Sign in to a provider.
        let mut st_models = home_state();
        st_models.app.user.role = "owner".to_string();
        st_models.app.models = vec![ModelSummary {
            provider: "anthropic".into(),
            id: "claude-sonnet-4".into(),
            name: "Claude Sonnet 4".into(),
            context_window: 200_000,
            reasoning: true,
            images: true,
            levels: Vec::new(),
            scoped: None,
            sign_in: None,
        }];
        assert!(!needs_provider_sign_in(&st_models));
        let rt_models = run_home(st_models, (1280.0, 800.0));
        assert!(!has_key(&rt_models, "home-act-sign-in-provider"));
        assert!(
            all_texts(&rt_models)
                .iter()
                .any(|t| t == "Find a session or command")
        );

        // Viewer with 0 models sees neither Sign in to a provider nor New session.
        let mut st_viewer = home_state();
        st_viewer.app.user.role = "viewer".to_string();
        st_viewer.app.models.clear();
        assert!(!needs_provider_sign_in(&st_viewer));
        assert!(!can_start_session(&st_viewer));
        let rt_viewer = run_home(st_viewer, (1280.0, 800.0));
        assert!(!has_key(&rt_viewer, "home-act-sign-in-provider"));
        assert!(!has_key(&rt_viewer, "home-act-new"));
    }

    #[test]
    fn home_facts_block_includes_web_parity_facts() {
        let mut st = home_state();
        st.app.user.name = "Alex Rivera".into();
        st.app.user.role = "owner".into();
        assert_eq!(format_you_fact(&st), "Alex Rivera (owner)");

        let k = build_kit_cached_for_state(&st);
        let t = k.ext::<PocketTokens>();

        st.app.guard = GuardStatus {
            available: false,
            enabled: false,
            ..GuardStatus::default()
        };
        assert_eq!(format_guard_fact(&st, &t).0, "off");

        st.app.guard.enabled = true;
        st.app.guard.available = false;
        assert_eq!(format_guard_fact(&st, &t).0, "failed to load");

        st.app.guard.available = true;
        st.app.guard.mode = None;
        assert_eq!(format_guard_fact(&st, &t).0, "Lancet Guard on");

        // Sessions fact: waiting + working + loading
        for sess in &mut st.app.sessions {
            sess.busy = false;
            sess.waiting = false;
            sess.approval = None;
            sess.limited = None;
            sess.background = None;
            sess.subagents = None;
        }
        st.app.sessions[0].busy = true;
        st.app.sessions[1].approval = Some(SessionApprovalBrief {
            id: "ap1".into(),
            conversation_id: st.app.sessions[1].id,
            tool: "bash".into(),
            subject: "ls".into(),
            reason: "check".into(),
            requested_by: None,
            form: None,
            at: 1,
            count: 1,
        });
        let counts = home_session_counts(&st);
        let sess_summary = format_sessions_fact(&st, &counts);
        assert!(
            sess_summary.contains("1 working") && sess_summary.contains("1 waiting"),
            "P-039: expected working and waiting counts in {sess_summary:?}"
        );

        let mut st_loading = home_state();
        st_loading.app.sessions.clear();
        st_loading.app.connection = ConnectionStatus::Connecting {
            url: "http://127.0.0.1:8080".into(),
        };
        let loading_counts = home_session_counts(&st_loading);
        assert_eq!(format_sessions_fact(&st_loading, &loading_counts), "Loading…");

        // Theme fact
        st.select_theme_id("pocket-dark");
        st.app.look = ThemeLook::Pocket;
        assert_eq!(format_theme_fact(&st), "Pocket");

        st.select_theme_id("tokyo-night");
        assert_eq!(format_theme_fact(&st), "Pocket · Tokyo Night");

        st.select_theme_id("desktop");
        st.app.desktop_theme = Some(DesktopTheme {
            name: "Rose Pine".into(),
            ..DesktopTheme::default()
        });
        assert_eq!(
            format_theme_fact(&st),
            "Pocket · Rose Pine (desktop)"
        );

        // Layout fact
        st.app.sidebar_folded = false;
        assert_eq!(format_layout_fact(&st), "tiled windows, sidebar open");
        st.app.sidebar_folded = true;
        assert_eq!(format_layout_fact(&st), "tiled windows, sidebar folded");

        // Rendered facts keys exist
        let rt = run_home(st, (1280.0, 800.0));
        for key in [
            "home-fact-you",
            "home-fact-guard",
            "home-fact-sessions",
            "home-fact-models",
            "home-fact-theme",
            "home-fact-layout",
            "home-fact-server",
            "home-fact-folder",
            "home-fact-model",
        ] {
            assert!(has_key(&rt, key), "P-039: expected fact row `{key}`");
        }
        let texts = all_texts(&rt);
        assert!(texts.iter().any(|x| x == "Alex Rivera (owner)"));
        assert!(texts.iter().any(|x| x == "Lancet Guard on"));
    }

    #[test]
    fn home_has_zero_a11y_audit_issues() {
        for (vp, needs_prov) in [
            ((1280.0, 800.0), false),
            ((900.0, 700.0), false),
            ((1280.0, 800.0), true),
            ((900.0, 700.0), true),
        ] {
            let mut st = home_state();
            if needs_prov {
                st.app.user.role = "owner".into();
                st.app.models.clear();
            }
            let rt = run_home(st, vp);
            let home_issues: Vec<_> = rt
                .a11y_audit()
                .into_iter()
                .filter(|issue| {
                    issue
                        .key
                        .as_deref()
                        .is_some_and(|k| k.starts_with("home-"))
                })
                .collect();
            assert!(
                home_issues.is_empty(),
                "Home a11y audit at {vp:?} (needs_provider={needs_prov}) failed: {home_issues:#?}"
            );
        }
    }

    #[test]
    fn t47_home_footer_fits_at_800_900_and_1280() {
        for (vp, label) in [
            ((800.0, 600.0), "SA-01 home footer 800x600"),
            ((900.0, 700.0), "SA-01 home footer 900x700"),
            ((1280.0, 800.0), "SA-01 home footer 1280x800"),
        ] {
            let rt = run_home(home_state(), vp);
            assert_no_horizontal_overflow(&rt, "home-neofetch-bottom", label);

            let bottom = rect_of(&rt, "home-neofetch-bottom");
            let links = rect_of(&rt, "home-neofetch-links");
            let shortcuts = rect_of(&rt, "home-link-shortcuts");

            assert!(
                links[0] + links[2] <= bottom[0] + bottom[2] + 1.0
                    && links[1] + links[3] <= bottom[1] + bottom[3] + 1.0,
                "{label}: footer links {links:?} overflow footer bottom {bottom:?}"
            );
            assert!(
                shortcuts[0] >= 0.0 && shortcuts[0] + shortcuts[2] <= vp.0 + 1.0,
                "{label}: Shortcuts link {shortcuts:?} runs outside window {vp:?}"
            );
            assert!(
                shortcuts[0] >= bottom[0] - 1.0
                    && shortcuts[0] + shortcuts[2] <= bottom[0] + bottom[2] + 1.0
                    && shortcuts[1] >= bottom[1] - 1.0
                    && shortcuts[1] + shortcuts[3] <= bottom[1] + bottom[3] + 1.0,
                "{label}: Shortcuts link {shortcuts:?} runs outside footer bottom {bottom:?}"
            );

            // Every "·" separator inside home-neofetch-links must stay attached after a link on
            // the same line so a wrapped line never starts with "·".
            let link_rects: Vec<[f32; 4]> = [
                "home-link-providers",
                "home-link-extensions",
                "home-link-settings",
                "home-link-shortcuts",
            ]
            .into_iter()
            .map(|k| rect_of(&rt, k))
            .collect();

            let dots: Vec<[f32; 4]> = rt
                .elements()
                .into_iter()
                .filter(|e| {
                    !e.exiting
                        && e.text.as_deref() == Some("·")
                        && e.path.contains("home-neofetch-links")
                })
                .map(|e| e.rect)
                .collect();
            assert_eq!(
                dots.len(),
                3,
                "{label}: expected 3 footer link separators, found {}",
                dots.len()
            );
            for dot in dots {
                let dot_cy = dot[1] + dot[3] * 0.5;
                let has_preceding_link = link_rects.iter().any(|r| {
                    let link_cy = r[1] + r[3] * 0.5;
                    (dot_cy - link_cy).abs() < 12.0 && r[0] + r[2] <= dot[0] + 1.0
                });
                assert!(
                    has_preceding_link,
                    "{label}: separator {dot:?} starts a line without a preceding link (links={link_rects:?})"
                );
            }

            let swatches = rect_of(&rt, "home-neofetch-swatches");
            let providers = rect_of(&rt, "home-link-providers");
            if vp.0 >= 1280.0 {
                // Wide desktop: swatches on the left, all footer links on the same row.
                let swatches_cy = swatches[1] + swatches[3] * 0.5;
                let providers_cy = providers[1] + providers[3] * 0.5;
                assert!(
                    (swatches_cy - providers_cy).abs() < 12.0
                        && providers[0] > swatches[0] + swatches[2],
                    "{label}: expected links {providers:?} beside swatches {swatches:?}"
                );
                assert!(
                    (shortcuts[1] - providers[1]).abs() < 2.0,
                    "{label}: expected all footer links on one line (providers={providers:?}, shortcuts={shortcuts:?})"
                );
            } else if vp.0 <= 800.0 {
                // At 800x600: links wrap onto a second row below swatches and Shortcuts wraps cleanly.
                assert!(
                    providers[1] > swatches[1] + swatches[3],
                    "{label}: expected links {providers:?} below swatches {swatches:?}"
                );
                assert!(
                    shortcuts[1] > providers[1] + 10.0,
                    "{label}: expected Shortcuts {shortcuts:?} to wrap onto a second links line below Providers {providers:?}"
                );
            } else {
                // At 900x700: links sit below swatches on a single unbroken line.
                assert!(
                    providers[1] > swatches[1] + swatches[3],
                    "{label}: expected links {providers:?} below swatches {swatches:?}"
                );
                assert!(
                    (shortcuts[1] - providers[1]).abs() < 2.0,
                    "{label}: expected all footer links on one line (providers={providers:?}, shortcuts={shortcuts:?})"
                );
            }
        }
    }

    #[test]
    fn t47_home_footer_narrow_wrap_keeps_separators_with_links() {
        for vp in [(740.0, 600.0), (800.0, 600.0)] {
            let label = format!("SA-01 narrow wrap {}x{}", vp.0, vp.1);
            let rt = run_home(home_state(), vp);
            assert_no_horizontal_overflow(&rt, "home-neofetch-bottom", &label);

            let bottom = rect_of(&rt, "home-neofetch-bottom");
            let link_rects: Vec<[f32; 4]> = [
                "home-link-providers",
                "home-link-extensions",
                "home-link-settings",
                "home-link-shortcuts",
            ]
            .into_iter()
            .map(|k| rect_of(&rt, k))
            .collect();

            for r in &link_rects {
                assert!(
                    r[0] >= bottom[0] - 1.0 && r[0] + r[2] <= bottom[0] + bottom[2] + 1.0,
                    "{label}: link {r:?} outside footer bottom {bottom:?}"
                );
                assert!(
                    r[0] >= 0.0 && r[0] + r[2] <= vp.0 + 1.0,
                    "{label}: link {r:?} outside window {vp:?}"
                );
            }

            let dots: Vec<[f32; 4]> = rt
                .elements()
                .into_iter()
                .filter(|e| {
                    !e.exiting
                        && e.text.as_deref() == Some("·")
                        && e.path.contains("home-neofetch-links")
                })
                .map(|e| e.rect)
                .collect();
            assert_eq!(dots.len(), 3, "{label}: expected 3 separators");
            for dot in dots {
                let dot_cy = dot[1] + dot[3] * 0.5;
                let has_preceding_link = link_rects.iter().any(|r| {
                    let link_cy = r[1] + r[3] * 0.5;
                    (dot_cy - link_cy).abs() < 12.0 && r[0] + r[2] <= dot[0] + 1.0
                });
                assert!(
                    has_preceding_link,
                    "{label}: separator {dot:?} starts a line without a preceding link (links={link_rects:?})"
                );
            }
        }
    }

    #[test]
    fn t56_se05_lantern_home_pi_and_identity_use_brand_mix_and_text() {
        use crate::theme_kit::{build_kit_cached_for_state, color_u32, mix};
        use pp_state::{ThemeLook, palette_by_id};

        for palette_id in ["pocket-dark", "gruvbox"] {
            let mut st = home_state();
            st.app.look = ThemeLook::Lantern;
            st.select_theme_id(palette_id);
            let t = *build_kit_cached_for_state(&st).ext::<PocketTokens>();
            let (_, pal) = palette_by_id(palette_id).unwrap();
            let rt = run_home(st, (1280.0, 800.0));
            let els = rt.elements();

            let pi_wrap = els
                .iter()
                .find(|e| !e.exiting && e.key.as_deref() == Some("home-neofetch-pi"))
                .expect("home-neofetch-pi");
            let pi_el = els
                .iter()
                .find(|e| !e.exiting && e.path.starts_with(&pi_wrap.path) && e.text.as_deref() == Some("π"))
                .expect("Home π text");
            let want_pi = mix(color_u32(pal.brand), color_u32(pal.bg), 0.22);
            assert_eq!(
                pi_el.text_color,
                Some(want_pi),
                "SE-05 ({palette_id} Lantern): Home π must use color-mix(--brand 78%, --bg) with --brand=--o-orange"
            );

            let ident = els
                .iter()
                .find(|e| !e.exiting && e.key.as_deref() == Some("home-neofetch-identity"))
                .expect("home-neofetch-identity");
            let host_el = els
                .iter()
                .find(|e| {
                    !e.exiting
                        && e.path.starts_with(&ident.path)
                        && e.text.as_deref() == Some("pi-pocket")
                })
                .expect("pi-pocket text");
            let user_el = els
                .iter()
                .find(|e| {
                    !e.exiting
                        && e.path.starts_with(&ident.path)
                        && e.text.as_deref() == Some("jordan")
                })
                .expect("owner handle text");
            assert_eq!(
                user_el.text_color,
                Some(t.text),
                "SE-05 ({palette_id} Lantern): owner handle must use t.text"
            );
            assert_eq!(
                host_el.text_color,
                Some(t.text),
                "SE-05 ({palette_id} Lantern): pi-pocket host must use t.text"
            );
        }

        // Pocket look remains unchanged: Home π and owner/pi-pocket use t.brand.
        let mut pocket_st = home_state();
        pocket_st.app.look = ThemeLook::Pocket;
        pocket_st.select_theme_id("pocket-dark");
        let pt = *build_kit_cached_for_state(&pocket_st).ext::<PocketTokens>();
        let prt = run_home(pocket_st, (1280.0, 800.0));
        let pels = prt.elements();
        let p_pi_wrap = pels
            .iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some("home-neofetch-pi"))
            .expect("pocket home-neofetch-pi");
        let p_pi = pels
            .iter()
            .find(|e| !e.exiting && e.path.starts_with(&p_pi_wrap.path) && e.text.as_deref() == Some("π"))
            .expect("pocket Home π");
        assert_eq!(p_pi.text_color, Some(pt.brand));
    }

    /// X-83: Home follows the list's rules. A read session that was renamed is not unread, a
    /// failed run already seen needs nobody, and the Jump back in rows are the `Alt+1..9` order,
    /// with or without a sidebar search.
    #[test]
    fn t41_x83_home_uses_the_priority_rules_and_the_shortcut_order() {
        use pp_state::{Priority, Slot};

        let mut st = home_state();
        let ids = |list: Vec<&pp_protocol::types::SessionListItem>| -> Vec<u64> {
            list.into_iter().map(|s| s.id).collect()
        };
        let s106 = st.app.sessions.iter_mut().find(|s| s.id == 106).expect("demo 106");
        s106.title = Some("Renamed after it was read".into());
        s106.updated_at = s106.ended_at.expect("106 ended") + 7_200_000;
        let s107 = st.app.sessions.iter_mut().find(|s| s.id == 107).expect("demo 107");
        s107.failed = Some(true);

        let priority = Priority::new(&st.app);
        for id in [106, 107] {
            let sess = st.app.session_by_id(id).expect("session");
            assert!(!priority.unread(sess), "{id} is read");
        }
        let counts = home_session_counts(&st);
        assert_eq!(counts.needs_attention, priority.count(Slot::Needs), "needs attention");

        let shortcuts: Vec<u64> = ids(st.app.ordered_sessions_for_shortcuts())
            .into_iter()
            .take(9)
            .collect();
        assert_eq!(ids(home_recent_sessions(&st)), shortcuts, "Home rows are the shortcuts");
        st.app.sidebar_search = "no-such-session-query-xyz".to_string();
        assert_eq!(ids(home_recent_sessions(&st)), shortcuts, "a search changes neither");
        assert_eq!(
            ids(st.app.ordered_sessions_for_shortcuts()).into_iter().take(9).collect::<Vec<_>>(),
            shortcuts
        );
    }

    #[test]
    fn t26_x188_home_menu_button_is_focusable() {
        let mut rt = run_home(home_state(), (1280.0, 800.0));
        let menu_el = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some("home-top-menu"))
            .expect("home-top-menu must render");
        assert_eq!(menu_el.role, "button", "X-188: Home menu button role");
        assert!(
            menu_el.focusable,
            "X-188: home-top-menu must be focusable"
        );
        assert_eq!(
            menu_el
                .accessible_name
                .as_deref()
                .or(menu_el.label.as_deref()),
            Some("Menu"),
            "X-188: home-top-menu must keep accessible name Menu"
        );

        let mut clock = 2.0;
        let press = |rt: &mut Runtime<DesktopState>, key: rune::Key, clock: &mut f64| {
            rt.key(rune::KeyEvent {
                key,
                mods: rune::Mods::NONE,
            });
            *clock += 0.1;
            rt.frame(*clock);
            *clock += 0.1;
            rt.frame(*clock);
        };

        let mut reached = false;
        for _ in 0..200 {
            press(&mut rt, rune::Key::Tab, &mut clock);
            if rt.presented_focus_key() == Some("home-top-menu") {
                reached = true;
                break;
            }
        }
        assert!(reached, "X-188: Tab must reach home-top-menu");

        press(&mut rt, rune::Key::Enter, &mut clock);
        assert_eq!(
            rt.state.app.active_modal,
            Some(pp_state::ActiveModal::SessionMenu),
            "X-188: Return on home-top-menu must open SessionMenu"
        );

        press(&mut rt, rune::Key::Escape, &mut clock);
        assert_eq!(
            rt.state.app.active_modal, None,
            "X-188: Escape must close SessionMenu"
        );
        assert_eq!(
            rt.presented_focus_key(),
            Some("home-top-menu"),
            "X-188: closing SessionMenu with Escape must restore focus to home-top-menu"
        );

        press(&mut rt, rune::Key::Text(" ".into()), &mut clock);
        assert_eq!(
            rt.state.app.active_modal,
            Some(pp_state::ActiveModal::SessionMenu),
            "X-188: Space on home-top-menu must open SessionMenu"
        );
    }
}

#[cfg(test)]
mod t65_tests {
    use std::collections::HashMap;

    use pp_protocol::types::{LinkRef, SessionListItem};
    use pp_state::{SeenClock, SidebarTab, folder_color_hex};
    use rune::{Color, Env, PaintCommand, Runtime};

    use crate::app_state::DesktopState;
    use crate::theme_kit::{PocketTokens, build_kit_cached_for_state, color_u32};

    const NOW: u64 = 1_800_000_000_000;

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum VisualMark {
        Waiting,
        Limited,
        Working,
        Failed,
        FailedSeen,
        Fresh,
        Seen,
    }

    fn color_close(a: Color, b: Color) -> bool {
        (a.r - b.r).abs() < 0.02
            && (a.g - b.g).abs() < 0.02
            && (a.b - b.b).abs() < 0.02
            && (a.a - b.a).abs() < 0.02
    }

    fn is_descendant_of(all: &[rune::ElementInfo], mut idx: usize, anc: usize) -> bool {
        if idx == anc {
            return true;
        }
        while let Some(p) = all[idx].parent {
            if p == anc {
                return true;
            }
            idx = p;
        }
        false
    }

    fn direct_children(all: &[rune::ElementInfo], anc: usize) -> Vec<usize> {
        all.iter()
            .enumerate()
            .filter(|(_, e)| !e.exiting && e.parent == Some(anc))
            .map(|(i, _)| i)
            .collect()
    }

    fn find_idx(all: &[rune::ElementInfo], key: &str) -> usize {
        all.iter()
            .position(|e| !e.exiting && e.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("expected element keyed `{key}`"))
    }

    struct MarkPaints {
        fills: Vec<Color>,
        borders: Vec<Color>,
        /// The icons in it, by name.
        icons: Vec<String>,
    }

    struct OpenSidebarMarks {
        home: MarkPaints,
        row: MarkPaints,
        tab: MarkPaints,
        home_failed_color: Option<Color>,
        home_limit_color: Option<Color>,
        tokens: PocketTokens,
    }

    struct MarkScenario {
        label: &'static str,
        sessions: Vec<SessionListItem>,
        seen: Vec<(u64, u64)>,
        id: u64,
        section: &'static str,
        want: VisualMark,
    }

    fn subtree_paints(rt: &mut Runtime<DesktopState>, root_idx: usize) -> MarkPaints {
        let all = rt.elements();
        let snap = rt.frame_snapshot(2.0);
        let mut fills = Vec::new();
        let mut borders = Vec::new();
        let mut icons = Vec::new();
        for cmd in &snap.snapshot.commands {
            match cmd {
                PaintCommand::Icon {
                    element_index: Some(idx),
                    name,
                    ..
                } if is_descendant_of(&all, *idx, root_idx) => icons.push(name.to_string()),
                PaintCommand::Fill {
                    element_index: Some(idx),
                    color,
                    ..
                } if *idx < all.len()
                    && !all[*idx].exiting
                    && is_descendant_of(&all, *idx, root_idx)
                    && color.a > 0.01 =>
                {
                    fills.push(*color);
                }
                PaintCommand::Border {
                    element_index: Some(idx),
                    color,
                    widths,
                    ..
                } if *idx < all.len()
                    && !all[*idx].exiting
                    && is_descendant_of(&all, *idx, root_idx)
                    && color.a > 0.01
                    && widths.iter().any(|w| *w > 0.0) =>
                {
                    borders.push(*color);
                }
                _ => {}
            }
        }
        MarkPaints { fills, borders, icons }
    }

    fn classify_mark(paints: &MarkPaints, folder_color: Color, t: &PocketTokens) -> VisualMark {
        let MarkPaints { fills, borders, .. } = paints;
        let has_fill = |c: Color| fills.iter().any(|f| color_close(*f, c));
        let has_border = |c: Color| borders.iter().any(|b| color_close(*b, c));

        let is_quadrant_working = fills.len() >= 4
            && has_fill(folder_color)
            && has_fill(folder_color.alpha(0.28));

        if has_border(t.warn) && !has_fill(t.warn_soft) {
            VisualMark::Limited
        } else if has_fill(t.warn) || has_fill(t.warn_soft) {
            VisualMark::Waiting
        } else if is_quadrant_working || has_fill(t.brand) || has_fill(t.brand_soft) {
            VisualMark::Working
        } else if has_fill(t.err) || has_fill(t.err_soft) {
            VisualMark::Failed
        } else if has_border(t.err.alpha(0.65)) {
            VisualMark::FailedSeen
        } else if has_fill(folder_color) {
            VisualMark::Fresh
        } else if borders
            .iter()
            .any(|b| color_close(*b, folder_color.alpha(0.70))
                || color_close(*b, folder_color.alpha(0.65))
                || color_close(*b, t.faint.alpha(0.75)))
            || (fills.is_empty() && borders.is_empty())
        {
            VisualMark::Seen
        } else {
            panic!(
                "unrecognized mark paints: fills={fills:?} borders={borders:?} folder={folder_color:?}"
            );
        }
    }

    /// The sidebar's row draws the web's marks: a shape for each state, in the state's color.
    fn classify_row(paints: &MarkPaints, t: &PocketTokens) -> VisualMark {
        let has_fill = |c: Color| paints.fills.iter().any(|f| color_close(*f, c));
        match &paints.icons[..] {
            [] if paints.fills.is_empty() && paints.borders.is_empty() => VisualMark::Seen,
            [icon] if icon == "close" && has_fill(t.err) => VisualMark::Failed,
            [icon] if icon == "close" => VisualMark::FailedSeen,
            _ if has_fill(t.brand) && !has_fill(t.brand.alpha(0.28)) => VisualMark::Fresh,
            _ => classify_mark(paints, t.brand, t),
        }
    }

    fn descendant_text_color(
        rt: &Runtime<DesktopState>,
        ancestor_key: &str,
        needle: &str,
    ) -> Option<Color> {
        let all = rt.elements();
        let anc = find_idx(&all, ancestor_key);
        all.iter()
            .enumerate()
            .find(|(i, e)| {
                !e.exiting
                    && e.text.as_deref() == Some(needle)
                    && is_descendant_of(&all, *i, anc)
            })
            .and_then(|(_, e)| e.text_color)
    }

    fn build_state(
        sessions: Vec<SessionListItem>,
        seen: &[(u64, u64)],
        sidebar_folded: bool,
        show_tabs: bool,
    ) -> DesktopState {
        let mut st = DesktopState::default();
        st.app.sessions = sessions;
        st.app.seen_at = seen.iter().copied().collect();
        st.app.seen_clock = SeenClock {
            since: Some(NOW - 40_000),
            offset_ms: Some(NOW as i64 - pp_state::priority::local_now_ms() as i64),
            ..SeenClock::default()
        };
        st.app.active_session = None;
        st.app.sidebar_folded = sidebar_folded;
        st.app.sidebar_tab = SidebarTab::Priority;
        st.app.show_session_tabs = show_tabs;
        st.quiet_expanded = true;
        st.app.sessions_rev = st.app.sessions_rev.wrapping_add(1);
        st
    }

    fn run_ui(st: DesktopState) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(
            st,
            crate::ui::render_root,
            (1280.0, 800.0),
            Env::new(true, 1.0),
        );
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }
        rt
    }

    fn base_session(id: u64, title: &str, updated_at: u64) -> SessionListItem {
        SessionListItem {
            id,
            title: Some(title.into()),
            cwd: "/work/pocket-app".into(),
            updated_at,
            ..SessionListItem::default()
        }
    }

    /// Inspects Home row, Sidebar row (given section), and Session tab for session `id`.
    #[inline(never)]
    fn inspect_open_sidebar_marks(
        sessions: Vec<SessionListItem>,
        seen: &[(u64, u64)],
        id: u64,
        row_section: &str,
    ) -> OpenSidebarMarks {
        let st = build_state(sessions, seen, false, true);
        let tokens = *build_kit_cached_for_state(&st).ext::<PocketTokens>();
        let mut rt = run_ui(st);
        let all = rt.elements();

        let home_row = find_idx(&all, &format!("home-jump-{id}"));
        let home_mark_idx = direct_children(&all, home_row)[0];

        let side_main = find_idx(&all, &format!("sess-main-{row_section}-{id}"));
        let side_mark_idx = direct_children(&all, side_main)[0];

        let tab = find_idx(&all, &format!("session-tab-{id}"));
        let tab_mark_idx = direct_children(&all, tab)[2];

        let home_failed_color = descendant_text_color(&rt, &format!("home-jump-{id}"), "Failed");
        let home_limit_color = descendant_text_color(&rt, &format!("home-jump-{id}"), "At limit");

        let home = subtree_paints(&mut rt, home_mark_idx);
        let row = subtree_paints(&mut rt, side_mark_idx);
        let tab = subtree_paints(&mut rt, tab_mark_idx);

        OpenSidebarMarks {
            home,
            row,
            tab,
            home_failed_color,
            home_limit_color,
            tokens,
        }
    }

    /// Inspects the folded rail tile mark for session `id`.
    #[inline(never)]
    fn inspect_folded_tile_mark(
        sessions: Vec<SessionListItem>,
        seen: &[(u64, u64)],
        id: u64,
    ) -> (MarkPaints, PocketTokens) {
        let st = build_state(sessions, seen, true, false);
        let t = *build_kit_cached_for_state(&st).ext::<PocketTokens>();
        let mut rt = run_ui(st);
        let all = rt.elements();
        let tile = find_idx(&all, &format!("rail-folded-sess-{id}"));
        let kids = direct_children(&all, tile);
        let dot_idx = *kids.last().expect("rail tile must have status dot child");
        (subtree_paints(&mut rt, dot_idx), t)
    }

    /// X-150: a seen failed run must NOT show as an active solid failure in Home, rail tile,
    /// sidebar row, or session tab; an unseen failed run still does.
    #[test]
    fn t65_x150_seen_failed_run_is_not_failed() {
        let seen_failed = SessionListItem {
            failed: Some(true),
            ended_at: Some(NOW - 10_000),
            ..base_session(701, "Seen failed", NOW - 10_000)
        };
        let unseen_failed = SessionListItem {
            failed: Some(true),
            ended_at: Some(NOW - 8_000),
            ..base_session(702, "Unseen failed", NOW - 8_000)
        };
        let sessions = vec![seen_failed, unseen_failed];
        let seen = [(701, NOW - 5_000)];
        let folder = color_u32(folder_color_hex("/work/pocket-app"));

        let open = inspect_open_sidebar_marks(sessions.clone(), &seen, 701, "quiet");
        let (tile_p, _) = inspect_folded_tile_mark(sessions.clone(), &seen, 701);
        let t = open.tokens;

        for (place, paints) in [
            ("Home", &open.home),
            ("Sidebar row", &open.row),
            ("Session tab", &open.tab),
            ("Rail tile", &tile_p),
        ] {
            assert!(
                !paints
                    .fills
                    .iter()
                    .any(|c| color_close(*c, t.err) || color_close(*c, t.err_soft)),
                "X-150 ({place}): seen failed run must not paint solid error fill: fills={:?}",
                paints.fills
            );
            let mark = if place == "Sidebar row" {
                classify_row(paints, &t)
            } else {
                classify_mark(paints, folder, &t)
            };
            assert_eq!(
                mark,
                VisualMark::FailedSeen,
                "X-150 ({place}): seen failed run must draw hollow FailedSeen mark"
            );
        }
        assert_ne!(
            open.home_failed_color,
            Some(t.err),
            "X-150 (Home): seen failed run status note must not be red error text"
        );

        let unseen = inspect_open_sidebar_marks(sessions.clone(), &seen, 702, "needs");
        let (u_tile, _) = inspect_folded_tile_mark(sessions, &seen, 702);
        for (place, paints) in [
            ("Home", &unseen.home),
            ("Sidebar row", &unseen.row),
            ("Session tab", &unseen.tab),
            ("Rail tile", &u_tile),
        ] {
            let mark = if place == "Sidebar row" {
                classify_row(paints, &t)
            } else {
                classify_mark(paints, folder, &t)
            };
            assert_eq!(
                mark,
                VisualMark::Failed,
                "X-150 ({place}): unseen failed run must draw solid Failed mark"
            );
        }
        assert_eq!(
            unseen.home_failed_color,
            Some(t.err),
            "X-150 (Home): unseen failed run status note must be red error text"
        );
    }

    /// X-150: a `limited` session waits to retry (warn), never shown as an error (red) or plain
    /// working (brand) across Home, rail tile, sidebar row, and session tab.
    #[test]
    fn t65_x150_limited_is_not_an_error() {
        let limited = SessionListItem {
            limited: Some(NOW + 60_000),
            ..base_session(703, "Rate limited", NOW - 1_000)
        };
        let sessions = vec![limited];
        let seen = [(703, NOW - 1_000)];
        let folder = color_u32(folder_color_hex("/work/pocket-app"));

        let open = inspect_open_sidebar_marks(sessions.clone(), &seen, 703, "working");
        let (tile_p, _) = inspect_folded_tile_mark(sessions, &seen, 703);
        let t = open.tokens;

        for (place, paints) in [
            ("Home", &open.home),
            ("Sidebar row", &open.row),
            ("Session tab", &open.tab),
            ("Rail tile", &tile_p),
        ] {
            assert!(
                !paints
                    .fills
                    .iter()
                    .chain(paints.borders.iter())
                    .any(|c| color_close(*c, t.err) || color_close(*c, t.err_soft)),
                "X-150 ({place}): limited session must never use error color: fills={:?} borders={:?}",
                paints.fills,
                paints.borders
            );
            let mark = if place == "Sidebar row" {
                classify_row(paints, &t)
            } else {
                classify_mark(paints, folder, &t)
            };
            assert_eq!(
                mark,
                VisualMark::Limited,
                "X-150 ({place}): limited session must draw Limited (warn) mark"
            );
        }
        assert_eq!(
            open.home_limit_color,
            Some(t.warn),
            "X-150 (Home): limited session must show At limit in warn color"
        );
    }

    /// X-150: Sidebar row, folded rail tile, Home row, and session tab all show the same mark
    /// for every session state.
    #[test]
    fn t65_x150_row_tile_home_and_tab_show_same_mark() {
        let subagent_waiting: HashMap<String, u32> = [("waiting".into(), 1)].into_iter().collect();
        let folder = color_u32(folder_color_hex("/work/pocket-app"));

        let scenarios = [
            MarkScenario {
                label: "card waiting",
                sessions: vec![SessionListItem {
                    waiting: true,
                    ..base_session(801, "Card waiting", NOW - 1_000)
                }],
                seen: vec![],
                id: 801,
                section: "needs",
                want: VisualMark::Waiting,
            },
            MarkScenario {
                label: "limited",
                sessions: vec![SessionListItem {
                    limited: Some(NOW + 60_000),
                    ..base_session(802, "Limited", NOW - 2_000)
                }],
                seen: vec![(802, NOW - 1_000)],
                id: 802,
                section: "working",
                want: VisualMark::Limited,
            },
            MarkScenario {
                label: "subagent waiting",
                sessions: vec![SessionListItem {
                    subagents: Some(subagent_waiting),
                    ..base_session(803, "Subagent waiting", NOW - 3_000)
                }],
                seen: vec![(803, NOW - 1_000)],
                id: 803,
                section: "working",
                want: VisualMark::Working,
            },
            MarkScenario {
                label: "lead with busy linked child",
                sessions: vec![
                    base_session(804, "Lead with busy child", NOW - 4_000),
                    SessionListItem {
                        busy: true,
                        linked_from: Some(LinkRef { id: 804 }),
                        ..base_session(805, "Busy linked child", NOW - 5_000)
                    },
                ],
                seen: vec![(804, NOW - 1_000)],
                id: 804,
                section: "working",
                want: VisualMark::Working,
            },
            MarkScenario {
                label: "unseen failed",
                sessions: vec![SessionListItem {
                    failed: Some(true),
                    ended_at: Some(NOW - 6_000),
                    ..base_session(806, "Unseen failed", NOW - 6_000)
                }],
                seen: vec![],
                id: 806,
                section: "needs",
                want: VisualMark::Failed,
            },
            MarkScenario {
                label: "seen failed",
                sessions: vec![SessionListItem {
                    failed: Some(true),
                    ended_at: Some(NOW - 7_000),
                    ..base_session(807, "Seen failed", NOW - 7_000)
                }],
                seen: vec![(807, NOW - 1_000)],
                id: 807,
                section: "quiet",
                want: VisualMark::FailedSeen,
            },
            MarkScenario {
                label: "fresh unread",
                sessions: vec![SessionListItem {
                    ended_at: Some(NOW - 8_000),
                    ..base_session(808, "Fresh unread", NOW - 8_000)
                }],
                seen: vec![],
                id: 808,
                section: "ready",
                want: VisualMark::Fresh,
            },
            MarkScenario {
                label: "seen idle",
                sessions: vec![SessionListItem {
                    ended_at: Some(NOW - 9_000),
                    ..base_session(809, "Seen idle", NOW - 9_000)
                }],
                seen: vec![(809, NOW - 1_000)],
                id: 809,
                section: "quiet",
                want: VisualMark::Seen,
            },
        ];

        for sc in scenarios {
            let open = inspect_open_sidebar_marks(sc.sessions.clone(), &sc.seen, sc.id, sc.section);
            let (tile_p, _) = inspect_folded_tile_mark(sc.sessions, &sc.seen, sc.id);
            let t = open.tokens;

            let home_m = classify_mark(&open.home, folder, &t);
            let row_m = classify_row(&open.row, &t);
            let tile_m = classify_mark(&tile_p, folder, &t);
            let tab_m = classify_mark(&open.tab, folder, &t);

            assert_eq!(row_m, sc.want, "{} (session {}): row mark", sc.label, sc.id);
            assert_eq!(
                tile_m, sc.want,
                "{} (session {}): rail tile mark",
                sc.label, sc.id
            );
            assert_eq!(
                home_m, sc.want,
                "{} (session {}): Home mark",
                sc.label, sc.id
            );
            assert_eq!(
                tab_m, sc.want,
                "{} (session {}): session tab mark",
                sc.label, sc.id
            );
            assert_eq!(row_m, tile_m, "{} (session {}): row == tile", sc.label, sc.id);
            assert_eq!(row_m, home_m, "{} (session {}): row == Home", sc.label, sc.id);
            assert_eq!(row_m, tab_m, "{} (session {}): row == tab", sc.label, sc.id);
        }
    }
}

#[cfg(test)]
mod t104_tests {
    use pp_protocol::types::{ServerEvent, ThemeInfo};
    use rune::{Env, Runtime};

    use super::format_theme_fact;
    use crate::app_state::DesktopState;
    use crate::text_flow::check::assert_no_horizontal_overflow;
    use crate::worker::BackendEvent;

    #[test]
    fn t104_x227_home_names_server_look() {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("home");
        let themes: Vec<ThemeInfo> = serde_json::from_str(
            r##"[
              {"id": "pocket", "name": "Pocket", "builtIn": true, "css": ["/themes/pocket/r1/theme.css"],
               "fonts": [], "rev": "r1", "usable": true},
              {"id": "gallery-look", "name": "Gallery Look",
               "description": "Stylesheet-only server look",
               "builtIn": false, "css": ["/themes/gallery-look/g1/theme.css"],
               "fonts": [], "rev": "g1", "usable": true}
            ]"##,
        )
        .expect("themes parse");
        st.apply_backend_event(BackendEvent::Server(ServerEvent::Themes(themes)));
        st.select_theme_id("tokyo-night");
        st.choose_server_look("gallery-look");
        assert_eq!(st.active_look_label(), "Gallery Look");

        assert_eq!(
            format_theme_fact(&st),
            "Gallery Look · Tokyo Night",
            "X-227: format_theme_fact must name the active server look"
        );
        st.select_theme_id("pocket-dark");
        assert_eq!(
            format_theme_fact(&st),
            "Gallery Look · Pocket neutral",
            "X-227: stylesheet-only server look with default palette must still name both"
        );
        st.select_theme_id("tokyo-night");

        let mut rt = Runtime::new(st, crate::ui::render_root, (1280.0, 800.0), Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }
        assert_no_horizontal_overflow(&rt, "home-", "T-104 home with server look");

        let texts: Vec<String> = rt
            .elements()
            .into_iter()
            .filter(|e| !e.exiting)
            .filter_map(|e| e.text)
            .collect();
        assert!(
            texts.iter().any(|x| x == "Gallery Look · Tokyo Night"),
            "X-227: Home theme fact must render server look name; got: {texts:?}"
        );
        let appearance_help = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some("home-act-appearance"))
            .and_then(|e| e.help)
            .unwrap_or_default();
        assert_eq!(
            appearance_help, "Appearance · Gallery Look (Tokyo Night)",
            "X-227: Home Appearance button tooltip must name the active server look"
        );
    }
}

#[cfg(test)]
mod t113_tests {
    use pp_protocol::types::{ServerEvent, ThemeInfo};
    use pp_state::ThemeLook;
    use rune::{Env, Runtime};

    use crate::app_state::DesktopState;
    use crate::text_flow::check::{assert_no_horizontal_overflow, horizontal_overflows, rect_of};
    use crate::worker::BackendEvent;

    #[inline(never)]
    fn check_recent_links_fit(viewport: (f32, f32), label: &str) {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("home");
        st.app.sidebar_folded = false;

        let mut rt = Runtime::new(st, crate::ui::render_root, viewport, Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }

        let header = rect_of(&rt, "home-recent-header");
        let link_keys = [
            "home-needs-attention-link",
            "home-pinned-working-link",
            "home-all-sessions-link",
        ];
        let mut link_rects = Vec::with_capacity(link_keys.len());
        for key in link_keys {
            let rect = rect_of(&rt, key);
            assert!(
                rect[2] > 0.0 && rect[3] > 0.0,
                "{label}: `{key}` should be visible, got rect {rect:?}"
            );
            assert!(
                rect[0] >= header[0] - 1.0 && rect[0] + rect[2] <= header[0] + header[2] + 1.0,
                "{label}: `{key}` {rect:?} runs outside home-recent-header {header:?}"
            );
            assert!(
                rect[0] >= -1.0 && rect[0] + rect[2] <= viewport.0 + 1.0,
                "{label}: `{key}` {rect:?} runs outside window width {}",
                viewport.0
            );
            link_rects.push(rect);
        }
        if viewport.0 >= 1280.0 {
            let first_y = link_rects[0][1];
            for (key, rect) in link_keys.iter().zip(link_rects.iter()) {
                assert!(
                    (rect[1] - first_y).abs() <= 1.0,
                    "{label}: at wide viewport `{key}` {rect:?} should stay on one row (y={first_y})"
                );
            }
        }

        let recent_overflows: Vec<String> = horizontal_overflows(&rt)
            .into_iter()
            .filter(|o| o.within("home-recent-header"))
            .map(|o| o.to_string())
            .collect();
        assert!(
            recent_overflows.is_empty(),
            "{label}: home-recent-header overflowed: {recent_overflows:?}"
        );
        assert_no_horizontal_overflow(&rt, "home-", label);
        assert!(
            rt.duplicate_keys().is_empty(),
            "{label}: duplicate keys: {:?}",
            rt.duplicate_keys()
        );
    }

    #[test]
    fn t113_sk02_recent_links_fit_at_800x600() {
        check_recent_links_fit((800.0, 600.0), "SK-02 home 800x600");
        check_recent_links_fit((1280.0, 800.0), "SK-02 home 1280x800");
    }

    fn server_themes() -> Vec<ThemeInfo> {
        serde_json::from_str(
            r##"[
              {"id": "pocket", "name": "Pocket", "builtIn": true,
               "css": ["/themes/pocket/r1/theme.css"], "fonts": [], "rev": "r1", "usable": true},
              {"id": "swk-studio", "name": "SW-K Studio",
               "description": "Stylesheet-only server look",
               "builtIn": false, "css": ["/themes/swk-studio/s1/theme.css"],
               "fonts": [], "rev": "s1", "usable": true},
              {"id": "swk-pair", "name": "SW-K Pair",
               "description": "Server color pair",
               "builtIn": false, "css": [],
               "colors": {"mode": "dark", "background": "#0f172a", "foreground": "#e2e8f0", "accent": "#38bdf8"},
               "colorsLight": {"mode": "light", "background": "#f8fafc", "foreground": "#0f172a", "accent": "#0284c7"},
               "fonts": [], "rev": "p1", "usable": true},
              {"id": "aurora-full", "name": "Aurora Full",
               "description": "Server look with its own colors",
               "builtIn": false, "css": ["/themes/aurora-full/a1/theme.css"],
               "colors": {"mode": "dark", "background": "#101820", "foreground": "#e6edf3", "accent": "#58a6ff"},
               "fonts": [], "rev": "a1", "usable": true}
            ]"##,
        )
        .expect("server themes parse")
    }

    #[inline(never)]
    fn rendered_theme_fact(
        look: Result<ThemeLook, &str>,
        theme_id: &str,
    ) -> String {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("home");
        st.apply_backend_event(BackendEvent::Server(ServerEvent::Themes(server_themes())));
        match look {
            Ok(builtin) => st.choose_look(builtin),
            Err(server_look) => st.choose_server_look(server_look),
        }
        st.select_theme_id(theme_id);

        let mut rt = Runtime::new(st, crate::ui::render_root, (1280.0, 800.0), Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }

        rt.elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some("home-fact-theme"))
            .and_then(|e| e.help)
            .and_then(|help| help.strip_prefix("theme: ").map(str::to_owned))
            .expect("home-fact-theme tooltip present")
    }

    #[test]
    fn t113_sk05_theme_fact_names_server_palette() {
        assert_eq!(
            rendered_theme_fact(Err("swk-studio"), "swk-pair"),
            "SW-K Studio · SW-K Pair",
            "SK-05: stylesheet-only server look + server palette must name both"
        );
        assert_eq!(
            rendered_theme_fact(Err("swk-studio"), "swk-pair@light"),
            "SW-K Studio · SW-K Pair · light",
            "SK-05: stylesheet-only server look + server pair half must name both"
        );
        assert_eq!(
            rendered_theme_fact(Ok(ThemeLook::Pocket), "swk-pair"),
            "Pocket · SW-K Pair",
            "SK-05: Pocket look + server palette must not collapse to Pocket"
        );
        assert_eq!(
            rendered_theme_fact(Ok(ThemeLook::Lantern), "swk-pair"),
            "Lantern · SW-K Pair",
            "SK-05: Lantern look + server palette must name the server palette"
        );
        assert_eq!(
            rendered_theme_fact(Err("aurora-full"), "aurora-full"),
            "Aurora Full",
            "SK-05: server look with its own colors should be named once"
        );
        assert_eq!(
            rendered_theme_fact(Err("aurora-full"), "swk-pair"),
            "Aurora Full · SW-K Pair",
            "SK-05: server look with a different server palette must name both"
        );
    }
}

#[cfg(test)]
mod t125_tests {
    use std::collections::HashMap;

    use pp_protocol::types::{
        DesktopTheme, ServerEvent, SessionApprovalBrief, SessionListItem, ThemeInfo,
    };
    use pp_state::ThemeLook;
    use rune::{Color, Env, PaintCommand, Runtime};

    use crate::app_state::DesktopState;
    use crate::text_flow::check::{assert_no_horizontal_overflow, rect_of};
    use crate::theme_kit::{PocketPaletteSpec, PocketTheme, color_u32};
    use crate::worker::BackendEvent;

    fn server_themes() -> Vec<ThemeInfo> {
        serde_json::from_str(
            r##"[
              {"id": "pocket", "name": "Pocket", "builtIn": true,
               "css": ["/themes/pocket/r1/theme.css"], "fonts": [], "rev": "r1", "usable": true},
              {"id": "swk-studio", "name": "SW-K Studio",
               "description": "Stylesheet-only server look",
               "builtIn": false, "css": ["/themes/swk-studio/s1/theme.css"],
               "fonts": [], "rev": "s1", "usable": true},
              {"id": "swk-pair", "name": "SW-K Pair",
               "description": "Server color pair",
               "builtIn": false, "css": [],
               "colors": {
                 "mode": "dark",
                 "background": "#0b1120",
                 "foreground": "#f1f5f9",
                 "accent": "#f97316",
                 "red": "#e11d48",
                 "yellow": "#eab308",
                 "green": "#10b981",
                 "cyan": "#06b6d4",
                 "blue": "#2563eb",
                 "magenta": "#a855f7"
               },
               "colorsLight": {
                 "mode": "light",
                 "background": "#f8fafc",
                 "foreground": "#0f172a",
                 "accent": "#0284c7",
                 "red": "#be123c",
                 "yellow": "#a16207",
                 "green": "#047857",
                 "cyan": "#0e7490",
                 "blue": "#1d4ed8",
                 "magenta": "#7e22ce"
               },
               "fonts": [], "rev": "p1", "usable": true}
            ]"##,
        )
        .expect("server themes parse")
    }

    fn custom_desktop_theme() -> DesktopTheme {
        let mut colors = HashMap::new();
        colors.insert("mode".into(), "dark".into());
        colors.insert("background".into(), "#191724".into());
        colors.insert("foreground".into(), "#e0def4".into());
        colors.insert("accent".into(), "#c4a7e7".into());
        colors.insert("red".into(), "#eb6f92".into());
        colors.insert("yellow".into(), "#f6c177".into());
        colors.insert("green".into(), "#9ccfd8".into());
        colors.insert("cyan".into(), "#31748f".into());
        colors.insert("blue".into(), "#56949f".into());
        colors.insert("magenta".into(), "#ea9a97".into());
        DesktopTheme {
            name: "Rose Pine".into(),
            stamp: "rose-pine-custom".into(),
            colors,
            ..DesktopTheme::default()
        }
    }

    fn color_close(a: Color, b: Color) -> bool {
        (a.r - b.r).abs() < 0.01
            && (a.g - b.g).abs() < 0.01
            && (a.b - b.b).abs() < 0.01
            && (a.a - b.a).abs() < 0.01
    }

    fn is_descendant_of(all: &[rune::ElementInfo], mut idx: usize, anc: usize) -> bool {
        if idx == anc {
            return true;
        }
        while let Some(p) = all[idx].parent {
            if p == anc {
                return true;
            }
            idx = p;
        }
        false
    }

    #[inline(never)]
    fn rendered_appearance_tooltip(
        look: Result<ThemeLook, &str>,
        theme_id: &str,
        desktop: Option<DesktopTheme>,
    ) -> String {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("home");
        st.apply_backend_event(BackendEvent::Server(ServerEvent::Themes(server_themes())));
        st.app.desktop_theme = desktop;
        match look {
            Ok(builtin) => st.choose_look(builtin),
            Err(server_look) => st.choose_server_look(server_look),
        }
        st.select_theme_id(theme_id);

        let mut rt = Runtime::new(st, crate::ui::render_root, (1280.0, 800.0), Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }

        rt.elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some("home-act-appearance"))
            .and_then(|e| e.help)
            .expect("home-act-appearance tooltip present")
    }

    #[test]
    fn t125_x273_appearance_tooltip_names_server_palette() {
        assert_eq!(
            rendered_appearance_tooltip(Err("swk-studio"), "swk-pair", None),
            "Appearance · SW-K Studio (SW-K Pair)",
            "X-273: Home Appearance tooltip must name the active server palette"
        );
        assert_eq!(
            rendered_appearance_tooltip(Err("swk-studio"), "swk-pair@light", None),
            "Appearance · SW-K Studio (SW-K Pair · light)",
            "X-273: Home Appearance tooltip must name the active server palette half"
        );
        assert_eq!(
            rendered_appearance_tooltip(Ok(ThemeLook::Pocket), "swk-pair", None),
            "Appearance · Pocket (SW-K Pair)",
            "X-273: Home Appearance tooltip with Pocket look must name server palette"
        );
        assert_eq!(
            rendered_appearance_tooltip(
                Ok(ThemeLook::Pocket),
                "desktop",
                Some(custom_desktop_theme()),
            ),
            "Appearance · Pocket (Rose Pine)",
            "X-273: Home Appearance tooltip with desktop palette must name desktop theme"
        );
    }

    #[inline(never)]
    fn inspect_footer_swatches(
        theme_id: &str,
        desktop: Option<DesktopTheme>,
    ) -> (Vec<(&'static str, String, Color)>, PocketPaletteSpec) {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("home");
        st.apply_backend_event(BackendEvent::Server(ServerEvent::Themes(server_themes())));
        st.app.desktop_theme = desktop;
        st.select_theme_id(theme_id);
        let expected_spec = PocketTheme::from_state(&st).spec;

        let mut rt = Runtime::new(st, crate::ui::render_root, (1280.0, 800.0), Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }
        let all = rt.elements();
        let snap = rt.frame_snapshot(2.0);

        let names = [
            "red", "yellow", "green", "cyan", "blue", "magenta", "accent", "fg",
        ];
        let mut out = Vec::with_capacity(names.len());
        for name in names {
            let key = format!("home-swatch-{name}");
            let idx = all
                .iter()
                .position(|e| !e.exiting && e.key.as_deref() == Some(key.as_str()))
                .unwrap_or_else(|| panic!("expected swatch `{key}`"));
            let help = all[idx]
                .help
                .clone()
                .unwrap_or_else(|| panic!("expected tooltip on `{key}`"));
            let fill = snap
                .snapshot
                .commands
                .iter()
                .find_map(|cmd| match cmd {
                    PaintCommand::Fill {
                        element_index: Some(ei),
                        color,
                        ..
                    } if *ei == idx && color.a > 0.01 => Some(*color),
                    _ => None,
                })
                .unwrap_or_else(|| panic!("expected Fill paint command on `{key}`"));
            out.push((name, help, fill));
        }

        (out, expected_spec)
    }

    fn assert_swatches_match_spec(
        label: &str,
        swatches: &[(&'static str, String, Color)],
        spec: &PocketPaletteSpec,
    ) {
        let want = [
            ("red", spec.red),
            ("yellow", spec.yellow),
            ("green", spec.green),
            ("cyan", spec.cyan),
            ("blue", spec.blue),
            ("magenta", spec.magenta),
            ("accent", spec.accent),
            ("fg", spec.fg),
        ];
        for ((got_name, got_help, got_fill), (want_name, want_hex)) in
            swatches.iter().zip(want.iter())
        {
            assert_eq!(got_name, want_name, "{label}: swatch order");
            assert_eq!(
                got_help,
                &format!("{want_name}: #{want_hex:06x}"),
                "X-274 ({label}): swatch `{want_name}` tooltip must reflect active theme color"
            );
            let want_color = color_u32(*want_hex);
            assert!(
                color_close(*got_fill, want_color),
                "X-274 ({label}): swatch `{want_name}` fill {got_fill:?} must match #{want_hex:06x} ({want_color:?})"
            );
        }
    }

    #[test]
    fn t125_x274_swatches_use_active_theme_colors() {
        let (server_swatches, server_spec) = inspect_footer_swatches("swk-pair", None);
        assert_swatches_match_spec("server dark palette", &server_swatches, &server_spec);

        let (light_swatches, light_spec) = inspect_footer_swatches("swk-pair@light", None);
        assert_swatches_match_spec("server light palette", &light_swatches, &light_spec);

        let (desktop_swatches, desktop_spec) =
            inspect_footer_swatches("desktop", Some(custom_desktop_theme()));
        assert_swatches_match_spec("desktop palette", &desktop_swatches, &desktop_spec);
    }

    #[inline(never)]
    fn check_recent_row_geometry(viewport: (f32, f32), expect_compact: bool, label: &str) {
        let now = 1_800_000_000_000u64;
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("home");
        st.app.sidebar_folded = false;
        st.app.sessions = vec![
            SessionListItem {
                id: 901,
                title: Some("Guard Approval Check".into()),
                cwd: "/work/analytics-api".into(),
                updated_at: now - 60_000,
                approval: Some(SessionApprovalBrief {
                    id: "ap-901".into(),
                    conversation_id: 901,
                    tool: "bash".into(),
                    subject: "ls -l ./pocket.sqlite".into(),
                    reason: "check".into(),
                    requested_by: None,
                    form: None,
                    at: now - 60_000,
                    count: 1,
                }),
                ..SessionListItem::default()
            },
            SessionListItem {
                id: 902,
                title: Some("Billing Webhook Retry Worker".into()),
                cwd: "/work/analytics-api".into(),
                model: Some("faux/faux-1".into()),
                updated_at: now - 120_000,
                ended_at: Some(now - 120_000),
                ..SessionListItem::default()
            },
            SessionListItem {
                id: 903,
                title: Some("Released Artifact Index".into()),
                cwd: "/work/rune-canvas".into(),
                model: Some("faux/faux-1".into()),
                updated_at: now - 180_000,
                ..SessionListItem::default()
            },
            SessionListItem {
                id: 904,
                title: Some("Tool Card Layout".into()),
                cwd: "/work/shop-web".into(),
                model: Some("faux/faux-1".into()),
                updated_at: now - 240_000,
                ..SessionListItem::default()
            },
            SessionListItem {
                id: 905,
                title: Some("Surface Contrast Pass".into()),
                cwd: "/work/shop-web".into(),
                model: Some("faux/faux-1".into()),
                updated_at: now - 300_000,
                ..SessionListItem::default()
            },
            SessionListItem {
                id: 906,
                title: Some("Long Session Title On Alt Six Slot".into()),
                cwd: "/work/very-long-workspace-folder-name-here".into(),
                model: Some("provider/very-long-model-identifier-v2".into()),
                updated_at: now - 360_000,
                ..SessionListItem::default()
            },
        ];
        st.app.sessions_rev = st.app.sessions_rev.wrapping_add(1);

        let mut rt = Runtime::new(st, crate::ui::render_root, viewport, Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }

        assert_no_horizontal_overflow(&rt, "home-", label);
        assert!(
            rt.duplicate_keys().is_empty(),
            "{label}: duplicate keys: {:?}",
            rt.duplicate_keys()
        );
        let home_a11y: Vec<_> = rt
            .a11y_audit()
            .into_iter()
            .filter(|issue| issue.key.as_deref().is_some_and(|k| k.starts_with("home-")))
            .collect();
        assert!(
            home_a11y.is_empty(),
            "{label}: home a11y issues: {home_a11y:#?}"
        );

        let all = rt.elements();
        for (id, title, folder) in [
            (901u64, "Guard Approval Check", "analytics-api"),
            (902u64, "Billing Webhook Retry Worker", "analytics-api"),
            (
                906u64,
                "Long Session Title On Alt Six Slot",
                "very-long-workspace-folder-name-here",
            ),
        ] {
            let row_key = format!("home-jump-{id}");
            let row_idx = all
                .iter()
                .position(|e| !e.exiting && e.key.as_deref() == Some(row_key.as_str()))
                .unwrap_or_else(|| panic!("{label}: missing `{row_key}`"));
            if id == 902 {
                let pane = all.iter().find(|e| e.key.as_deref() == Some("home-root")).unwrap().fill;
                for value in ["faux-1", "1m"] {
                    let ink = all.iter().enumerate()
                        .find(|(i, e)| is_descendant_of(&all, *i, row_idx) && e.text.as_deref() == Some(value))
                        .and_then(|(_, e)| e.text_color)
                        .unwrap();
                    assert!(crate::theme_kit::contrast_ratio(ink, pane) >= 4.5, "{value}");
                }
            }
            let row_rect = rect_of(&rt, &row_key);
            let title_rect = all
                .iter()
                .enumerate()
                .find(|(i, e)| {
                    !e.exiting
                        && is_descendant_of(&all, *i, row_idx)
                        && e.text.as_deref() == Some(title)
                })
                .map(|(_, e)| e.rect)
                .unwrap_or_else(|| panic!("{label}: missing title `{title}` in `{row_key}`"));
            let folder_rect = all
                .iter()
                .enumerate()
                .find(|(i, e)| {
                    !e.exiting
                        && is_descendant_of(&all, *i, row_idx)
                        && e.text.as_deref() == Some(folder)
                })
                .map(|(_, e)| e.rect)
                .unwrap_or_else(|| panic!("{label}: missing folder `{folder}` in `{row_key}`"));

            assert!(
                title_rect[0] >= row_rect[0] - 1.0
                    && title_rect[0] + title_rect[2] <= row_rect[0] + row_rect[2] + 1.0,
                "{label}: title {title_rect:?} runs outside row {row_rect:?}"
            );
            assert!(
                folder_rect[0] >= row_rect[0] - 1.0
                    && folder_rect[0] + folder_rect[2] <= row_rect[0] + row_rect[2] + 1.0,
                "{label}: folder {folder_rect:?} runs outside row {row_rect:?}"
            );

            if expect_compact {
                // At 800x600 with sidebar open, the old single-row layout squeezed titles to
                // ~70-90 pt (~8-10 chars). Compact 2-line rows must give the title >= 200 pt
                // and place the folder on the line below it.
                assert!(
                    title_rect[2] >= 200.0,
                    "X-275 ({label}): title `{title}` got only {:.1} pt (row={row_rect:?}, title={title_rect:?})",
                    title_rect[2]
                );
                assert!(
                    folder_rect[1] >= title_rect[1] + title_rect[3] - 1.0,
                    "X-275 ({label}): expected folder {folder_rect:?} below title {title_rect:?}"
                );
            } else {
                // Wide layout keeps folder and title on a single row.
                let title_cy = title_rect[1] + title_rect[3] * 0.5;
                let folder_cy = folder_rect[1] + folder_rect[3] * 0.5;
                assert!(
                    (title_cy - folder_cy).abs() < 6.0 && title_rect[0] > folder_rect[0],
                    "X-275 ({label}): wide row should keep folder {folder_rect:?} beside title {title_rect:?}"
                );
            }
        }
    }

    #[test]
    fn t125_x275_recent_title_width_at_800() {
        check_recent_row_geometry((800.0, 600.0), true, "X-275 home 800x600 sidebar open");
        check_recent_row_geometry((1280.0, 800.0), false, "X-275 home 1280x800 sidebar open");
    }
}

#[cfg(test)]
mod a11y1_tests {
    use pp_state::{ActiveModal, ConnectionStatus};
    use rune::{Env, Key, KeyEvent, Mods, Runtime};

    use super::home_recent_sessions;
    use crate::app_state::DesktopState;
    use crate::ui::a11y_budget_tests::{Counts, View, measure_prefixes};

    fn a11y1_connected_home_state() -> DesktopState {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.active_session = None;
        st.app.demo_mode = false;
        st.app.server_url = "https://pocket.example.test".into();
        st.app.connection = ConnectionStatus::Connected {
            url: st.app.server_url.clone(),
        };
        st.app.user.id = "u-me".into();
        st.app.user.role = "owner".into();
        st
    }

    fn a11y1_run_home(st: DesktopState, viewport: (f32, f32)) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(st, crate::ui::render_root, viewport, Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }
        rt
    }

    fn a11y1_tab_walk_keys(rt: &mut Runtime<DesktopState>, clock: &mut f64) -> Vec<String> {
        let mut stops = Vec::new();
        let mut first_key: Option<String> = None;
        for _ in 0..160 {
            rt.key(KeyEvent {
                key: Key::Tab,
                mods: Mods::NONE,
            });
            *clock += 0.05;
            rt.frame(*clock);
            let focused = rt.presented_focus_key().unwrap_or("").to_string();
            if !focused.is_empty() {
                if first_key.as_deref() == Some(focused.as_str()) {
                    break;
                }
                if first_key.is_none() {
                    first_key = Some(focused.clone());
                }
                stops.push(focused);
            }
        }
        stops
    }

    fn a11y1_tab_to(rt: &mut Runtime<DesktopState>, target: &str, clock: &mut f64) -> Result<(), Vec<String>> {
        let mut seen = Vec::new();
        for _ in 0..160 {
            rt.key(KeyEvent {
                key: Key::Tab,
                mods: Mods::NONE,
            });
            *clock += 0.05;
            rt.frame(*clock);
            let k = rt.presented_focus_key().unwrap_or("<none>").to_string();
            if seen.len() < 50 {
                seen.push(k.clone());
            }
            if k == target {
                return Ok(());
            }
        }
        Err(seen)
    }

    #[inline(never)]
    fn a11y1_check_home_controls_and_targets() {
        let st = a11y1_connected_home_state();
        let recent_ids: Vec<u64> = home_recent_sessions(&st).iter().map(|s| s.id).collect();
        assert_eq!(recent_ids.len(), 7, "demo Home should list 7 recent sessions");

        let mut rt = a11y1_run_home(st, (1280.0, 800.0));
        let mut clock = 2.0;
        let stops = a11y1_tab_walk_keys(&mut rt, &mut clock);

        let mut expected: Vec<String> = vec![
            "home-top-menu".into(),
            "home-act-new".into(),
            "home-act-launcher".into(),
            "home-act-appearance".into(),
            "home-needs-attention-link".into(),
            "home-pinned-working-link".into(),
            "home-all-sessions-link".into(),
        ];
        for id in &recent_ids {
            expected.push(format!("home-jump-{id}"));
        }
        expected.extend([
            "home-open-session".into(),
            "home-all-sessions-inline".into(),
            "home-pi-cli-inline".into(),
            "home-neofetch-conn".into(),
            "home-link-providers".into(),
            "home-link-extensions".into(),
            "home-link-settings".into(),
            "home-link-shortcuts".into(),
        ]);

        let els = rt.elements();
        for key in &expected {
            assert!(
                stops.iter().any(|k| k == key),
                "AY-01: Tab must reach `{key}`; visited stops: {stops:?}"
            );
            let el = els
                .iter()
                .find(|e| !e.exiting && e.key.as_deref() == Some(key.as_str()))
                .unwrap_or_else(|| panic!("AY-01: missing element `{key}`"));
            assert_eq!(el.role, "button", "AY-01: `{key}` must have button role");
            assert!(el.focusable, "AY-01: `{key}` must be focusable");
            assert!(
                el.label.as_deref().is_some_and(|l| !l.trim().is_empty()),
                "AY-01: `{key}` must have an accessible name"
            );
            assert!(
                el.target[2] >= 24.0 && el.target[3] >= 24.0,
                "AY-01: `{key}` hit target {:?} must be at least 24x24 pt",
                el.target
            );
        }
    }

    #[inline(never)]
    fn a11y1_check_keyboard_activation() {
        let mut rt = a11y1_run_home(a11y1_connected_home_state(), (1280.0, 800.0));
        let mut clock = 2.0;

        a11y1_tab_to(&mut rt, "home-act-new", &mut clock)
            .expect("AY-01: Tab must reach home-act-new");
        rt.key(KeyEvent {
            key: Key::Enter,
            mods: Mods::NONE,
        });
        clock += 0.1;
        rt.frame(clock);
        assert_eq!(
            rt.state.app.active_modal,
            Some(ActiveModal::NewSession),
            "AY-01: Return on home-act-new must open New Session"
        );
        rt.key(KeyEvent {
            key: Key::Escape,
            mods: Mods::NONE,
        });
        clock += 0.1;
        rt.frame(clock);
        assert_eq!(
            rt.state.app.active_modal, None,
            "AY-01: Escape must close New Session modal"
        );

        a11y1_tab_to(&mut rt, "home-act-appearance", &mut clock)
            .expect("AY-01: Tab must reach home-act-appearance");
        rt.key(KeyEvent {
            key: Key::Text(" ".into()),
            mods: Mods::NONE,
        });
        clock += 0.1;
        rt.frame(clock);
        assert_eq!(
            rt.state.app.active_modal,
            Some(ActiveModal::Appearance),
            "AY-01: Space on home-act-appearance must open Appearance"
        );
        rt.key(KeyEvent {
            key: Key::Escape,
            mods: Mods::NONE,
        });
        clock += 0.1;
        rt.frame(clock);
        assert_eq!(
            rt.state.app.active_modal, None,
            "AY-01: Escape must close Appearance modal"
        );

        a11y1_tab_to(&mut rt, "home-link-shortcuts", &mut clock)
            .expect("AY-01: Tab must reach home-link-shortcuts");
        rt.key(KeyEvent {
            key: Key::Text(" ".into()),
            mods: Mods::NONE,
        });
        clock += 0.1;
        rt.frame(clock);
        assert_eq!(
            rt.state.app.active_modal,
            Some(ActiveModal::Shortcuts),
            "AY-01: Space on home-link-shortcuts must open Shortcuts"
        );
        rt.key(KeyEvent {
            key: Key::Escape,
            mods: Mods::NONE,
        });
        clock += 0.1;
        rt.frame(clock);
        assert_eq!(
            rt.state.app.active_modal, None,
            "AY-01: Escape must close Shortcuts modal"
        );

        let first_id = home_recent_sessions(&rt.state)[0].id;
        let row_key = format!("home-jump-{first_id}");
        a11y1_tab_to(&mut rt, &row_key, &mut clock)
            .unwrap_or_else(|seen| panic!("AY-01: Tab must reach {row_key}; seen: {seen:?}"));
        rt.key(KeyEvent {
            key: Key::Enter,
            mods: Mods::NONE,
        });
        clock += 0.1;
        rt.frame(clock);
        assert_eq!(
            rt.state.app.active_session,
            Some(first_id),
            "AY-01: Return on {row_key} must select session {first_id}"
        );
    }

    #[inline(never)]
    fn a11y1_check_first_run_and_empty_stops() {
        let mut st = a11y1_connected_home_state();
        st.app.models.clear();
        st.app.sessions.clear();
        let mut rt = a11y1_run_home(st, (1280.0, 800.0));
        let mut clock = 2.0;
        let stops: Vec<String> = a11y1_tab_walk_keys(&mut rt, &mut clock)
            .into_iter()
            .filter(|k| k.starts_with("home-"))
            .collect();

        let expected: Vec<String> = vec![
            "home-top-menu".into(),
            "home-act-sign-in-provider".into(),
            "home-act-new".into(),
            "home-act-launcher".into(),
            "home-act-appearance".into(),
            "home-empty-connect".into(),
            "home-empty-import".into(),
            "home-open-session".into(),
            "home-all-sessions-inline".into(),
            "home-pi-cli-inline".into(),
            "home-neofetch-conn".into(),
            "home-link-providers".into(),
            "home-link-extensions".into(),
            "home-link-settings".into(),
            "home-link-shortcuts".into(),
        ];
        assert_eq!(
            stops, expected,
            "AY-01: first-run/empty Home Tab order must reach sign-in and empty links"
        );
    }

    #[inline(never)]
    fn a11y1_check_tab_order(viewport: (f32, f32), label: &str) {
        let st = a11y1_connected_home_state();
        let recent_ids: Vec<u64> = home_recent_sessions(&st).iter().map(|s| s.id).collect();
        let mut rt = a11y1_run_home(st, viewport);
        let mut clock = 2.0;
        let home_stops: Vec<String> = a11y1_tab_walk_keys(&mut rt, &mut clock)
            .into_iter()
            .filter(|k| k.starts_with("home-"))
            .collect();

        let mut expected: Vec<String> = vec![
            "home-top-menu".into(),
            "home-act-new".into(),
            "home-act-launcher".into(),
            "home-act-appearance".into(),
            "home-needs-attention-link".into(),
            "home-pinned-working-link".into(),
            "home-all-sessions-link".into(),
        ];
        for id in &recent_ids {
            expected.push(format!("home-jump-{id}"));
        }
        expected.extend([
            "home-open-session".into(),
            "home-all-sessions-inline".into(),
            "home-pi-cli-inline".into(),
            "home-neofetch-conn".into(),
            "home-link-providers".into(),
            "home-link-extensions".into(),
            "home-link-settings".into(),
            "home-link-shortcuts".into(),
        ]);

        assert_eq!(
            home_stops, expected,
            "AY-01 ({label}): Home Tab order must match web order (actions -> RECENT links -> 1 stop per row -> footer links)"
        );
    }

    #[test]
    fn a11y1_home_actions_are_tab_stops() {
        a11y1_check_home_controls_and_targets();
        a11y1_check_keyboard_activation();
        a11y1_check_first_run_and_empty_stops();
    }

    #[test]
    fn a11y1_home_tab_order_matches_web() {
        a11y1_check_tab_order((1280.0, 800.0), "1280x800 wide");
        a11y1_check_tab_order((800.0, 600.0), "800x600 compact");
    }

    #[test]
    fn a11y1_home_raw_budget_zero() {
        for (size, label) in [((1280.0, 800.0), "1280x800"), ((800.0, 600.0), "800x600")] {
            let got = measure_prefixes(View::Home, size, &["home-"]);
            assert_eq!(
                got,
                Counts::default(),
                "AY-01 ({label}): all home-* a11y counts (including Raw) must be zero, got {got:?}"
            );
        }
    }
}

#[cfg(test)]
mod a11y17_working_mark_tests {
    use pp_protocol::types::{ConversationHeader, SessionListItem};
    use pp_state::{RoomState, SeenClock, SidebarTab, folder_color_hex, palette_by_id};
    use rune::{Color, Env, PaintCommand, Runtime};

    use crate::app_state::DesktopState;
    use crate::theme_kit::{PocketTokens, build_kit_cached_for_state, color_u32};

    const NOW: u64 = 1_800_000_000_000;

    fn color_close(a: Color, b: Color) -> bool {
        (a.r - b.r).abs() < 0.02
            && (a.g - b.g).abs() < 0.02
            && (a.b - b.b).abs() < 0.02
            && (a.a - b.a).abs() < 0.02
    }

    fn is_descendant_of(all: &[rune::ElementInfo], mut idx: usize, anc: usize) -> bool {
        if idx == anc {
            return true;
        }
        while let Some(p) = all[idx].parent {
            if p == anc {
                return true;
            }
            idx = p;
        }
        false
    }

    fn direct_children(all: &[rune::ElementInfo], anc: usize) -> Vec<usize> {
        all.iter()
            .enumerate()
            .filter(|(_, e)| !e.exiting && e.parent == Some(anc))
            .map(|(i, _)| i)
            .collect()
    }

    fn find_idx(all: &[rune::ElementInfo], key: &str) -> usize {
        all.iter()
            .position(|e| !e.exiting && e.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("expected element keyed `{key}`"))
    }

    fn distinct_folder_cwd(t: &PocketTokens) -> (&'static str, Color) {
        for cand in ["/work/blue-service", "/work/green-api", "/work/violet-lab", "/work/teal-ui"] {
            let c = color_u32(folder_color_hex(cand));
            if !color_close(c, t.brand) {
                return (cand, c);
            }
        }
        panic!("could not find a folder cwd whose color differs from t.brand");
    }

    fn quadrant_fills_in(
        rt: &mut Runtime<DesktopState>,
        clock: f64,
        root_idx: usize,
    ) -> Vec<([f32; 4], Color)> {
        let all = rt.elements();
        let snap = rt.frame_snapshot(clock);
        snap.snapshot
            .commands
            .iter()
            .filter_map(|cmd| match cmd {
                PaintCommand::Fill {
                    element_index: Some(idx),
                    shape,
                    color,
                    ..
                } if *idx < all.len()
                    && !all[*idx].exiting
                    && is_descendant_of(&all, *idx, root_idx)
                    && color.a > 0.01 =>
                {
                    Some((shape.rect, *color))
                }
                _ => None,
            })
            .collect()
    }

    /// The working square (OWN-1c `working_mark`, X-125): 4 dim quadrants in the folder colour
    /// at 0.28, and exactly 1 lit quadrant at full folder colour on one of the 4 rects. Nothing
    /// in the accent colour, nothing else painted. 0.4 s later another quadrant is lit.
    fn assert_working_quadrant_mark(
        rt: &mut Runtime<DesktopState>,
        root_idx: usize,
        folder: Color,
        t: &PocketTokens,
        place: &str,
    ) {
        let lit_rect = |clock: f64, rt: &mut Runtime<DesktopState>| -> [f32; 4] {
            let fills = quadrant_fills_in(rt, clock, root_idx);
            assert!(
                color_close(folder, t.brand)
                    || !fills
                        .iter()
                        .any(|(_, c)| color_close(*c, t.brand) || color_close(*c, t.brand_soft)),
                "X-125 ({place}): working mark must not use t.brand/t.brand_soft; got {fills:?}"
            );
            let mut dims: Vec<[f32; 4]> = fills
                .iter()
                .filter(|(_, c)| color_close(*c, folder.alpha(0.28)))
                .map(|(r, _)| *r)
                .collect();
            let lit: Vec<[f32; 4]> = fills
                .iter()
                .filter(|(_, c)| color_close(*c, folder))
                .map(|(r, _)| *r)
                .collect();
            assert_eq!(
                fills.len(),
                dims.len() + lit.len(),
                "X-125 ({place}): every fill of the mark is in the folder colour; got {fills:?}"
            );
            dims.sort_by(|a, b| a.partial_cmp(b).expect("finite rects"));
            dims.dedup();
            assert_eq!(
                dims.len(),
                4,
                "X-125 ({place}): 4 distinct dim (0.28) folder-colour quadrants; got {fills:?}"
            );
            assert_eq!(
                lit.len(),
                1,
                "X-125 ({place}): exactly 1 lit folder-colour quadrant; got {fills:?}"
            );
            assert!(
                dims.contains(&lit[0]),
                "X-125 ({place}): the lit quadrant covers one of the 4 quadrants; got {fills:?}"
            );
            lit[0]
        };
        let lit_t0 = lit_rect(0.0, rt);
        let lit_t1 = lit_rect(0.4, rt);
        assert_ne!(
            lit_t0, lit_t1,
            "X-125 ({place}): quadrant spinner must step to the next quadrant after 0.4 s"
        );
    }

    #[inline(never)]
    fn check_home_sidebar_and_tab_working_marks(palette_id: &str) {
        let mut st = DesktopState::default();
        let (pal_idx, _) = palette_by_id(palette_id).expect("built-in palette");
        st.app.palette_index = pal_idx;
        st.theme_id = palette_id.into();
        let t = *build_kit_cached_for_state(&st).ext::<PocketTokens>();
        let (cwd, folder) = distinct_folder_cwd(&t);

        let working = SessionListItem {
            id: 901,
            title: Some("Running build".into()),
            cwd: cwd.into(),
            busy: true,
            updated_at: NOW - 1_000,
            ..SessionListItem::default()
        };
        st.app.sessions = vec![working];
        st.app.seen_clock = SeenClock {
            since: Some(NOW - 40_000),
            offset_ms: Some(NOW as i64 - pp_state::priority::local_now_ms() as i64),
            ..SeenClock::default()
        };
        st.app.active_session = None;
        st.app.sidebar_folded = false;
        st.app.sidebar_tab = SidebarTab::Priority;
        st.app.show_session_tabs = true;
        st.app.sessions_rev = st.app.sessions_rev.wrapping_add(1);

        // OWN-1c: test threads draw the marks still; this test checks the motion.
        crate::ui::working_mark::draw_still(false);
        let mut rt = Runtime::new(
            st,
            crate::ui::render_root,
            (1280.0, 800.0),
            Env::new(!t.is_light, 1.0),
        );
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }

        let all = rt.elements();
        let home_row = find_idx(&all, "home-jump-901");
        let home_mark = direct_children(&all, home_row)[0];
        let side_main = find_idx(&all, "sess-main-working-901");
        let side_mark = direct_children(&all, side_main)[0];
        let tab = find_idx(&all, "session-tab-901");
        let tab_mark = direct_children(&all, tab)[2];

        assert_working_quadrant_mark(&mut rt, home_mark, folder, &t, &format!("Home/{palette_id}"));
        // The sidebar's own square is in the accent color, as the web's list.
        let side: Vec<_> = quadrant_fills_in(&mut rt, 0.0, side_mark);
        assert!(side.iter().any(|(_, c)| color_close(*c, t.brand)), "Sidebar/{palette_id}: {side:?}");
        assert!(side.iter().any(|(_, c)| color_close(*c, t.brand.alpha(0.28))), "Sidebar/{palette_id}: {side:?}");
        assert_working_quadrant_mark(&mut rt, tab_mark, folder, &t, &format!("SessionTab/{palette_id}"));

        // Home status note ("Working") matches web `.splash-status` (`--body`), not `t.brand`.
        let working_text_color = all
            .iter()
            .enumerate()
            .find(|(i, e)| {
                !e.exiting
                    && e.text.as_deref() == Some("Working")
                    && is_descendant_of(&all, *i, home_row)
            })
            .and_then(|(_, e)| e.text_color)
            .expect("Home row must render 'Working' status note");
        assert!(
            color_close(working_text_color, t.body),
            "X-125 (Home/{palette_id}): 'Working' status text must use t.body ({:?}), got {:?}",
            t.body,
            working_text_color
        );
    }

    #[inline(never)]
    fn check_topbar_working_mark(palette_id: &str) {
        let mut st = DesktopState::default();
        let (pal_idx, _) = palette_by_id(palette_id).expect("built-in palette");
        st.app.palette_index = pal_idx;
        st.theme_id = palette_id.into();
        let t = *build_kit_cached_for_state(&st).ext::<PocketTokens>();
        let (cwd, _) = distinct_folder_cwd(&t);

        let working = SessionListItem {
            id: 902,
            title: Some("Active room".into()),
            cwd: cwd.into(),
            busy: true,
            updated_at: NOW - 1_000,
            ..SessionListItem::default()
        };
        st.app.sessions = vec![working];
        let mut room = RoomState {
            header: ConversationHeader {
                id: 902,
                title: "Active room".into(),
                cwd: cwd.into(),
                ..ConversationHeader::default()
            },
            ..RoomState::default()
        };
        room.live.busy = true;
        st.app.rooms.insert(902, room);
        st.app.active_session = Some(902);
        st.app.sessions_rev = st.app.sessions_rev.wrapping_add(1);

        // OWN-1c: test threads draw the marks still; this test checks the motion.
        crate::ui::working_mark::draw_still(false);
        let mut rt = Runtime::new(
            st,
            crate::ui::render_root,
            (1280.0, 800.0),
            Env::new(!t.is_light, 1.0),
        );
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }

        let all = rt.elements();
        let title_line = find_idx(&all, "topbar-title-line-902");
        let topbar_mark = direct_children(&all, title_line)[0];
        // The mark of the session's row, in its color.
        assert_working_quadrant_mark(&mut rt, topbar_mark, t.brand, &t, &format!("Topbar/{palette_id}"));
    }

    #[test]
    fn a11y17_x125_working_mark_uses_folder_color() {
        for palette_id in ["pocket-dark", "pocket-light"] {
            check_home_sidebar_and_tab_working_marks(palette_id);
            check_topbar_working_mark(palette_id);
        }
    }
}
