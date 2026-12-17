use pp_protocol::types::SessionListItem;
use pp_state::{ConnectionStatus, InspectorTab, RailDestination, folder_color_hex};
use rune::{Color, Cursor, El, Icon, ScrollSpec, TextStyle, col, el, row, text};
use rune_kit::{Kit, ScrollBar};

use crate::app_state::DesktopState;
use crate::theme_kit::{PocketTokens, color_u32};
use crate::ui::icons;

fn user_initials(name: &str) -> String {
    let parts: Vec<&str> = name.split_whitespace().filter(|p| !p.is_empty()).collect();
    match parts.as_slice() {
        [] => "PI".to_string(),
        [single] => single.chars().take(2).collect::<String>().to_uppercase(),
        [first, last, ..] => {
            let a = first.chars().next().unwrap_or('P');
            let b = last.chars().next().unwrap_or('I');
            format!("{a}{b}").to_uppercase()
        }
    }
}

fn connection_dot_color(status: &ConnectionStatus, t: &PocketTokens) -> Color {
    match status {
        ConnectionStatus::Connected { .. } => t.ok,
        ConnectionStatus::Discovering
        | ConnectionStatus::Connecting { .. }
        | ConnectionStatus::Reconnecting { .. } => t.warn,
        ConnectionStatus::Disconnected | ConnectionStatus::Error { .. } => t.err,
    }
}

fn session_tile_status_color(
    sess: &SessionListItem,
    folder_color: Color,
    is_unread: bool,
    t: &PocketTokens,
) -> (Color, bool) {
    if sess.approval.is_some() {
        (t.warn, true)
    } else if sess.is_failed() || sess.has_failed_agents() || sess.limited.is_some() {
        (t.err, true)
    } else if sess.busy || sess.waiting || sess.background.unwrap_or(0) > 0 {
        (t.brand, true)
    } else if is_unread {
        (folder_color, true)
    } else {
        (folder_color.alpha(0.65), false)
    }
}

fn render_badge_pill(count: usize, fg: Color, bg: Color, t: &PocketTokens) -> El {
    let label = if count > 99 {
        "99+".to_string()
    } else {
        count.to_string()
    };
    el().min_w(14.0)
        .h(14.0)
        .px(3.5)
        .radius(t.r_pill)
        .fill(bg)
        .border(1.0, t.rail)
        .center()
        .child(
            text(label)
                .font(TextStyle::new(8.5, 700.0).lh(10.0))
                .color(fg),
        )
}

struct NavItemSpec<'a> {
    key: String,
    label: &'static str,
    icon: &'static Icon,
    active: bool,
    badge: Option<(usize, Color, Color)>,
    tooltip: &'static str,
    t: &'a PocketTokens,
}

fn render_nav_item(
    spec: NavItemSpec<'_>,
    on_click: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let t = spec.t;
    let label_style = TextStyle::new(9.5, if spec.active { 580.0 } else { 460.0 }).lh(11.5);
    let fg = if spec.active { t.text } else { t.muted };
    let icon_fg = if spec.active { t.brand } else { t.muted };
    let base_fill = if spec.active {
        t.card_raised
    } else {
        Color::TRANSPARENT
    };

    // Keep the icon strictly centered on the rail axis regardless of badge presence.
    let icon_slot = el()
        .w_full()
        .h(20.0)
        .center()
        .child(icons::svg(spec.icon, 17.0, icon_fg));

    let left_pip = el()
        .w(2.5)
        .h(18.0)
        .radius(t.r_pill)
        .fill(if spec.active { t.brand } else { Color::TRANSPARENT });

    let right_balance = el().w(2.5).h(18.0);

    let mut button_body = col()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .py(6.0)
        .px(2.0)
        .gap(2.5)
        .center()
        .radius(t.r_control)
        .fill(base_fill)
        .hover_fill(if spec.active { t.card_raised } else { t.card })
        .cursor(Cursor::Pointer)
        .help(spec.tooltip)
        .on_press(on_click)
        .child(icon_slot)
        .child(text(spec.label).font(label_style).color(fg).truncate());

    if let Some((count, badge_fg, badge_bg)) = spec.badge {
        button_body = button_body
            .child(render_badge_pill(count, badge_fg, badge_bg, t).absolute(30.0, 2.0));
    }

    row()
        .key(spec.key)
        .w(58.0)
        .gap(1.0)
        .items_center()
        .child(left_pip)
        .child(button_body)
        .child(right_balance)
}

fn render_account_button(s: &DesktopState, active: bool, t: &PocketTokens) -> El {
    let initials = user_initials(&s.app.user.name);
    let conn_color = connection_dot_color(&s.app.connection, t);
    let label_style = TextStyle::new(9.5, if active { 580.0 } else { 460.0 }).lh(11.5);
    let fg = if active { t.text } else { t.muted };
    let base_fill = if active {
        t.card_raised
    } else {
        Color::TRANSPARENT
    };

    let avatar = el()
        .size(25.0, 25.0)
        .radius(t.r_pill)
        .fill(if active { t.brand_soft } else { t.card_raised })
        .border(
            1.0,
            if active {
                t.brand.alpha(0.55)
            } else {
                t.hair_strong
            },
        )
        .center()
        .child(
            text(initials)
                .font(TextStyle::new(10.0, 640.0).lh(12.0))
                .color(if active { t.brand } else { t.text }),
        )
        .child(
            el().size(7.5, 7.5)
                .radius(t.r_pill)
                .fill(conn_color)
                .border(1.0, t.rail)
                .absolute(18.0, 18.0),
        );

    let left_pip = el()
        .w(2.5)
        .h(18.0)
        .radius(t.r_pill)
        .fill(if active { t.brand } else { Color::TRANSPARENT });

    let right_balance = el().w(2.5).h(18.0);

    let button_body = col()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .py(5.0)
        .px(2.0)
        .gap(3.0)
        .center()
        .radius(t.r_control)
        .fill(base_fill)
        .hover_fill(if active { t.card_raised } else { t.card })
        .cursor(Cursor::Pointer)
        .help(if s.app.user.name.is_empty() {
            format!("Account · {}", s.app.connection.label())
        } else {
            format!("{} · {}", s.app.user.name, s.app.connection.label())
        })
        .on_press(|s: &mut DesktopState| {
            s.app.rail_dest = RailDestination::Account;
            s.app.sidebar_folded = false;
        })
        .child(avatar)
        .child(text("Account").font(label_style).color(fg).truncate());

    row()
        .key("rail-dest-Account")
        .w(58.0)
        .gap(1.0)
        .items_center()
        .child(left_pip)
        .child(button_body)
        .child(right_balance)
}

fn render_folded_session_tile(
    slot: usize,
    sess: &SessionListItem,
    is_active: bool,
    is_unread: bool,
    t: &PocketTokens,
    k: &Kit,
) -> El {
    let folder_color = color_u32(folder_color_hex(&sess.cwd));
    let (dot_color, filled_dot) = session_tile_status_color(sess, folder_color, is_unread, t);
    let sess_id = sess.id;

    let status_dot = if filled_dot {
        el().size(6.5, 6.5).radius(t.r_pill).fill(dot_color)
    } else {
        el().size(6.5, 6.5)
            .radius(t.r_pill)
            .fill(Color::TRANSPARENT)
            .border(1.4, dot_color)
    };

    let border_col = if is_active {
        folder_color
    } else if sess.approval.is_some() {
        t.warn.alpha(0.55)
    } else {
        t.hair
    };

    row()
        .key(format!("rail-folded-sess-{sess_id}"))
        .w(44.0)
        .h(30.0)
        .px(5.0)
        .gap(4.0)
        .items_center()
        .justify_between()
        .radius(t.r_control)
        .fill(if is_active { t.card_raised } else { t.card })
        .border(1.0, border_col)
        .hover_fill(t.card_raised)
        .cursor(Cursor::Pointer)
        .help(format!(
            "[{}] {} · {}",
            slot,
            sess.display_title(),
            sess.folder_basename()
        ))
        .on_press(move |s: &mut DesktopState| {
            s.select_session(sess_id);
        })
        .child(el().w(2.5).h(14.0).radius(2.0).fill(folder_color))
        .child(
            text(slot.to_string())
                .font(k.ty.mono)
                .color(if is_active { t.text } else { t.muted }),
        )
        .child(status_dot)
}

fn render_utility_button(
    key: &'static str,
    tooltip: String,
    child: El,
    t: &PocketTokens,
    on_click: impl Fn(&mut DesktopState) + 'static,
) -> El {
    el().key(key)
        .size(34.0, 34.0)
        .center()
        .radius(t.r_control)
        .fill(Color::TRANSPARENT)
        .hover_fill(t.card)
        .cursor(Cursor::Pointer)
        .help(tooltip)
        .on_press(on_click)
        .child(child)
}

/// Renders the 56px left Places navigation rail flush against the Sidebar.
pub fn render_rail(s: &DesktopState, k: &Kit) -> El {
    let t = k.ext::<PocketTokens>();
    let on_home = s.app.active_session.is_none();
    let needs_you = s.app.needs_you_count();
    let working = s.app.working_count();
    let busy_subagents: usize = s
        .app
        .sessions
        .iter()
        .filter(|sess| !sess.is_archived())
        .map(|sess| {
            sess.subagents
                .as_ref()
                .and_then(|m| m.get("working"))
                .copied()
                .unwrap_or(0) as usize
        })
        .sum();

    // Top π brand mark button (solid coral rounded square returning Home)
    let brand_btn = el()
        .key("rail-brand-home")
        .size(36.0, 36.0)
        .center()
        .radius(t.r_card)
        .fill(t.brand)
        .hover_fill(t.brand.alpha(0.88))
        .cursor(Cursor::Pointer)
        .help(if on_home {
            "Pi Pocket Home"
        } else {
            "Return to Pi Pocket Home"
        })
        .on_press(|s: &mut DesktopState| {
            s.run_named_action("home");
        })
        .child(
            text("π")
                .font(TextStyle::new(22.0, 720.0).lh(24.0))
                .color(t.brand_ink),
        );

    let dest_active = |d: RailDestination| s.app.rail_dest == d && !s.app.sidebar_folded;

    let sessions_badge = if needs_you > 0 {
        Some((needs_you, t.brand_ink, t.brand))
    } else {
        None
    };

    let activity_count = working + needs_you;
    let activity_badge = if activity_count > 0 {
        Some((activity_count, t.ink_on(t.text), t.text))
    } else {
        None
    };

    let boards_badge = if busy_subagents > 0 {
        Some((busy_subagents, t.ink_on(t.warn), t.warn))
    } else {
        None
    };

    let nav_group = col()
        .key("rail-destinations")
        .w_full()
        .gap(3.0)
        .items_center()
        .child(render_nav_item(
            NavItemSpec {
                key: "rail-dest-Sessions".to_string(),
                label: "Sessions",
                icon: &icons::CHAT,
                active: dest_active(RailDestination::Sessions),
                badge: sessions_badge,
                tooltip: "Sessions",
                t: &t,
            },
            |s: &mut DesktopState| {
                s.app.rail_dest = RailDestination::Sessions;
                s.app.sidebar_folded = false;
            },
        ))
        .child(render_nav_item(
            NavItemSpec {
                key: "rail-dest-Activity".to_string(),
                label: "Activity",
                icon: &icons::PULSE,
                active: dest_active(RailDestination::Activity),
                badge: activity_badge,
                tooltip: "Activity feed",
                t: &t,
            },
            |s: &mut DesktopState| {
                s.app.rail_dest = RailDestination::Activity;
                s.app.sidebar_folded = false;
            },
        ))
        .child(render_nav_item(
            NavItemSpec {
                key: "rail-dest-Boards".to_string(),
                label: "Boards",
                icon: &icons::LAYERS,
                active: false,
                badge: boards_badge,
                tooltip: "Running & subagent boards",
                t: &t,
            },
            |s: &mut DesktopState| {
                s.run_named_action("toggle-running");
            },
        ))
        .child(render_nav_item(
            NavItemSpec {
                key: "rail-dest-Tools".to_string(),
                label: "Tools",
                icon: &icons::SLIDERS,
                active: dest_active(RailDestination::Tools),
                badge: None,
                tooltip: "Workspace tools",
                t: &t,
            },
            |s: &mut DesktopState| {
                s.app.rail_dest = RailDestination::Tools;
                s.app.sidebar_folded = false;
            },
        ))
        .child({
            let design_active = s.app.inspector == InspectorTab::Design;
            let design_count = s
                .app
                .active_session
                .map(|cid| s.design_artifacts_for(cid).len())
                .unwrap_or(0);
            let design_badge = if design_count > 0 && !design_active {
                Some((design_count, t.brand_ink, t.brand))
            } else {
                None
            };
            render_nav_item(
                NavItemSpec {
                    key: "rail-dest-Design".to_string(),
                    label: "Design",
                    icon: &icons::ARTIFACT,
                    active: design_active,
                    badge: design_badge,
                    tooltip: "Design Studio",
                    t: &t,
                },
                |s: &mut DesktopState| {
                    s.run_named_action("design");
                },
            )
        });

    // Middle area: flexible spacer, or compact 1..9 session tiles when sidebar is folded
    let middle = if s.app.sidebar_folded {
        let new_btn = el()
            .key("rail-folded-new")
            .size(40.0, 28.0)
            .center()
            .radius(t.r_control)
            .fill(t.brand_soft)
            .border(1.0, t.brand.alpha(0.35))
            .hover_fill(t.brand.alpha(0.24))
            .cursor(Cursor::Pointer)
            .help("New Session")
            .on_press(|s: &mut DesktopState| {
                s.run_named_action("new-session");
            })
            .child(icons::svg(&icons::PLUS, 15.0, t.brand));

        let mut tiles = col()
            .key("rail-folded-sessions-scroll")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .scroll(ScrollSpec::default())
            .items_center()
            .gap(4.0);

        for (idx, sess) in s
            .app
            .ordered_sessions_for_shortcuts()
            .into_iter()
            .take(9)
            .enumerate()
        {
            let seen = s.app.seen_at.get(&sess.id).copied().unwrap_or(0);
            let is_unread = sess
                .ended_at
                .is_some_and(|e| e.max(sess.updated_at) > seen)
                || sess.chat_at.is_some_and(|c| c > seen);
            tiles = tiles.child(render_folded_session_tile(
                idx + 1,
                sess,
                s.app.active_session == Some(sess.id),
                is_unread,
                &t,
                k,
            ));
        }

        col()
            .key("rail-folded-workspace")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .items_center()
            .gap(5.0)
            .child(el().w(28.0).h(1.0).fill(t.hair))
            .child(new_btn)
            .child(tiles.scroll_bar(k))
    } else {
        el().key("rail-spacer").grow(1.0)
    };

    // Bottom utility icons: Sidebar toggle, Appearance & Themes, Settings, Account avatar
    let fold_tip = if s.app.sidebar_folded {
        "Expand sidebar".to_string()
    } else {
        "Collapse sidebar".to_string()
    };
    let fold_btn = render_utility_button(
        "rail-toggle-sidebar",
        fold_tip,
        icons::svg(
            &icons::SIDEBAR,
            16.0,
            if s.app.sidebar_folded { t.text } else { t.muted },
        ),
        &t,
        |s: &mut DesktopState| {
            s.run_named_action("toggle-sidebar");
        },
    );

    let appearance_btn = render_utility_button(
        "rail-appearance",
        "Appearance & Themes".to_string(),
        icons::svg(&icons::PALETTE, 16.0, t.brand.alpha(0.85)),
        &t,
        |s: &mut DesktopState| {
            s.run_named_action("appearance");
        },
    );

    let settings_btn = render_utility_button(
        "rail-settings",
        "Settings & Auto-Compact".to_string(),
        icons::svg(&icons::SETTINGS, 16.0, t.muted),
        &t,
        |s: &mut DesktopState| {
            s.run_named_action("settings");
        },
    );

    let account_btn = render_account_button(s, dest_active(RailDestination::Account), &t);

    let bottom_controls = col()
        .key("rail-bottom-controls")
        .w_full()
        .gap(4.0)
        .items_center()
        .child(el().w(28.0).h(1.0).fill(t.hair))
        .child(fold_btn)
        .child(appearance_btn)
        .child(settings_btn)
        .child(account_btn);

    col()
        .key("rail")
        .w(64.0)
        .h_full()
        .min_h(0.0)
        .py(10.0)
        .px(3.0)
        .gap(8.0)
        .items_center()
        .fill(t.rail)
        .border_sides([0.0, 1.0, 0.0, 0.0], t.hair)
        .child(brand_btn)
        .child(nav_group)
        .child(middle)
        .child(bottom_controls)
}
