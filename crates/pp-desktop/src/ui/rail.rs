use pp_protocol::types::SessionListItem;
use pp_state::{
    ConnectionStatus, InspectorTab, Priority, RailDestination, SessionMark, Slot, folder_color_hex,
};
use rune::{Color, Current, Cursor, El, Icon, ScrollSpec, Side, TextStyle, col, el, row, text};
use rune_kit::Kit;

use crate::app_state::{DesktopState, WorkspaceBoard};
use crate::theme_kit::{PocketScrollBar, PocketTokens, color_u32};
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

/// Makes `body` a named rail button that Tab, Space and Return reach: role, accessible name,
/// tooltip to the right (so it never covers the next rail button), and `aria-current` when it
/// is the open place. Rune hides the tooltip on press until the pointer leaves the button.
fn rail_button(body: El, name: impl Into<String>, tooltip: impl Into<String>, current: bool) -> El {
    let body = body
        .role("button")
        .focusable(true)
        .press_on_return()
        .label(name)
        .help(tooltip)
        .help_side(Side::Right);
    if current {
        body.current(Current::Page)
    } else {
        body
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
    mark: SessionMark,
    folder_color: Color,
    t: &PocketTokens,
) -> (Color, bool) {
    match mark {
        SessionMark::Waiting => (t.warn, true),
        SessionMark::Limited => (t.warn, false),
        SessionMark::Working => (folder_color, true),
        SessionMark::Failed => (t.err, true),
        SessionMark::FailedSeen => (t.err.alpha(0.65), false),
        SessionMark::Fresh => (folder_color, true),
        SessionMark::Seen => (folder_color.alpha(0.65), false),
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
        .border(1.0, super::rail_surface(t))
        .center()
        .child(
            text(label)
                .font(TextStyle::new(8.5, 700.0).lh(10.0))
                .color(fg)
                .a11y_hidden(),
        )
}

struct NavItemSpec<'a> {
    key: String,
    label: &'static str,
    icon: &'static Icon,
    active: bool,
    badge: Option<(usize, Color, Color)>,
    tooltip: String,
    t: &'a PocketTokens,
}

fn render_nav_item(spec: NavItemSpec<'_>, on_click: impl Fn(&mut DesktopState) + 'static) -> El {
    let t = spec.t;
    let label_style = TextStyle::new(11.0, 500.0).lh(14.0);
    let fg = if spec.active { t.text } else { t.muted };
    let icon_fg = if spec.active { t.brand } else { t.muted };
    let base_fill = if spec.active { t.brand_soft } else { Color::TRANSPARENT };

    let mut button_body = col()
        .key(spec.key)
        .size(56.0, 48.0)
        .gap(2.0)
        .center()
        .radius(t.r_control)
        .fill(base_fill)
        .hover_fill(if spec.active { base_fill } else { t.card })
        .cursor(Cursor::Pointer)
        .on_press(on_click)
        .child(icons::svg(spec.icon, 19.0, icon_fg))
        .child(text(spec.label).font(label_style).color(fg).truncate());
    let name = match spec.badge {
        Some((count, ..)) => format!("{} ({count})", spec.label),
        None => spec.label.to_string(),
    };
    button_body = rail_button(button_body, name, spec.tooltip, spec.active);

    if let Some((count, badge_fg, badge_bg)) = spec.badge {
        button_body = button_body
            .child(render_badge_pill(count, badge_fg, badge_bg, t).pin(None, Some(2.0), Some(2.0), None));
    }

    button_body
}

fn render_account_button(s: &DesktopState, active: bool, t: &PocketTokens) -> El {
    let initials = user_initials(&s.app.user.name);
    let conn_color = connection_dot_color(&s.app.connection, t);
    let label_style = TextStyle::new(11.0, 500.0).lh(14.0);
    let fg = if active { t.text } else { t.muted };
    let base_fill = if active { t.brand_soft } else { Color::TRANSPARENT };
    let avatar_border = if active {
        t.brand.alpha(0.55)
    } else {
        t.hair_strong
    };

    let avatar_face = if let Some(ver) = s.avatar_version_for(&s.app.user.id, None) {
        s.request_avatar_image(&s.app.user.id, ver);
        let cache_key = DesktopState::avatar_image_key(&s.app.user.id, ver);
        if let Some(img) = s.decoded_images.get(&cache_key)
            && img.error().is_none()
        {
            Some(
                el().key("rail-account-avatar-img")
                    .size(25.0, 25.0)
                    .radius(12.5)
                    .clip_rounded(12.5)
                    .fill(t.card_raised)
                    .border(1.0, avatar_border)
                    .pixels_fit(img.pixels(), rune::SurfaceFit::Fill),
            )
        } else {
            None
        }
    } else {
        None
    };

    let avatar_core = avatar_face.unwrap_or_else(|| {
        el().size(25.0, 25.0)
            .radius(t.r_round)
            .fill(if active { t.brand_soft } else { t.card_raised })
            .border(1.0, avatar_border)
            .center()
            .child(
                text(initials)
                    .font(TextStyle::new(10.0, 640.0).lh(12.0))
                    .color(if active { t.brand } else { t.text })
                    .a11y_hidden(),
            )
    });

    let avatar = el()
        .size(25.0, 25.0)
        .child(avatar_core)
        .child(
            el().size(7.5, 7.5)
                .radius(t.r_round)
                .fill(conn_color)
                .border(1.0, super::rail_surface(t))
                .absolute(18.0, 18.0),
        );

    let button_body = col()
        .key("rail-dest-Account")
        .size(56.0, 48.0)
        .gap(2.0)
        .center()
        .radius(t.r_control)
        .fill(base_fill)
        .hover_fill(if active { base_fill } else { t.card })
        .cursor(Cursor::Pointer)
        .on_press(|s: &mut DesktopState| {
            s.sync_account_name_from_state();
            s.app.rail_dest = RailDestination::Account;
            s.app.sidebar_folded = false;
        })
        .child(avatar)
        .child(text("Account").font(label_style).color(fg).truncate());
    let tip = if s.app.user.name.is_empty() {
        format!("Account · {}", s.app.connection.label())
    } else {
        format!("{} · {}", s.app.user.name, s.app.connection.label())
    };
    let name = if s.app.user.name.is_empty() {
        tip.clone()
    } else {
        format!("Account · {tip}")
    };
    rail_button(button_body, name, tip, active)
}

fn render_folded_session_tile(
    slot: usize,
    sess: &SessionListItem,
    is_active: bool,
    mark: SessionMark,
    t: &PocketTokens,
    k: &Kit,
) -> El {
    let folder_color = color_u32(folder_color_hex(&sess.cwd));
    let (dot_color, filled_dot) = session_tile_status_color(mark, folder_color, t);
    let sess_id = sess.id;

    let status_dot = if mark == SessionMark::Working {
        // OWN-1c: the folded rail draws the web's working square (`web/style.css:8823-8859`).
        crate::ui::working_mark::working_mark(
            crate::ui::working_mark::WorkingKind::Quadrant,
            7.0,
            dot_color,
            &format!("rail-working-{sess_id}"),
            t,
        )
    } else if mark == SessionMark::Limited {
        el().size(7.0, 7.0)
            .radius(t.r_round)
            .fill(Color::TRANSPARENT)
            .border(1.4, dot_color)
            .center()
            .child(el().size(2.0, 2.0).radius(t.r_round).fill(dot_color))
    } else if filled_dot {
        el().size(6.5, 6.5).radius(t.r_round).fill(dot_color)
    } else {
        el().size(6.5, 6.5)
            .radius(t.r_round)
            .fill(Color::TRANSPARENT)
            .border(1.4, dot_color)
    };

    let border_col = if is_active {
        folder_color
    } else if mark == SessionMark::Waiting {
        t.warn.alpha(0.55)
    } else {
        t.hair
    };

    let tile = row()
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
        .on_press(move |s: &mut DesktopState| {
            s.select_session(sess_id);
        })
        .child(el().w(2.5).h(14.0).radius(2.0).fill(folder_color))
        .child(text(slot.to_string()).font(k.ty.mono).color(if is_active {
            t.text
        } else {
            t.muted
        }))
        .child(status_dot);
    let place = format!("{} · {}", sess.display_title(), sess.folder_basename());
    let name = format!("{slot} · {place}");
    let tip = format!("[{slot}] {place}");
    rail_button(tile, name, tip, is_active)
}

fn render_utility_button(
    key: &'static str,
    tooltip: String,
    child: El,
    t: &PocketTokens,
    on_click: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let body = el()
        .key(key)
        .size(34.0, 34.0)
        .center()
        .radius(t.r_control)
        .fill(Color::TRANSPARENT)
        .hover_fill(t.card)
        .cursor(Cursor::Pointer)
        .on_press(on_click)
        .child(child);
    rail_button(body, tooltip.clone(), tooltip, false)
}

/// Whether the feature behind a pinned shortcut is there. The pin itself is kept.
pub(super) fn rail_pin_available(s: &DesktopState, id: &str) -> bool {
    match id {
        "core:peeks" => s.supports_peeks(),
        "core:subagents" => s.app.action_available("subagents-board"),
        "core:pip" => s.app.action_available("toggle-pip"),
        "core:all-artifacts" => s.app.action_available("artifacts"),
        _ => true,
    }
}

/// Renders the 64px left Places navigation rail flush against the Sidebar.
pub fn render_rail(s: &DesktopState, k: &Kit) -> El {
    let t = k.ext::<PocketTokens>();
    let on_home = s.app.active_session.is_none();
    let priority = Priority::new(&s.app);
    let needs_you = priority.count(Slot::Needs);
    // X-86: the Activity badge counts what works and waits, as the web rail (`workCounts`).
    let work = priority.work_counts();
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

    // Top π brand mark button (Pocket: a tile in the accent fill; Lantern: the π alone), returning Home
    let brand_btn = el()
        .key("rail-brand-home")
        .size(31.0, 31.0)
        .center()
        .radius(t.r_control)
        .fill(t.mark_fill)
        .child(
            text("π")
                .font(TextStyle::new(20.0, t.mark_weight).lh(22.0))
                .color(t.mark_ink)
                .a11y_hidden(),
        );
    let brand_btn = el()
        .size(56.0, 44.0)
        .center()
        .cursor(Cursor::Pointer)
        .on_press(|s: &mut DesktopState| {
            s.run_named_action("home");
        })
        .child(brand_btn.hover_fill(t.mark_fill_hover));
    let brand_btn = rail_button(
        brand_btn,
        "Home",
        if on_home {
            "Pi Pocket Home"
        } else {
            "Return to Pi Pocket Home"
        },
        on_home,
    );

    let dest_active = |d: RailDestination| s.app.rail_dest == d && !s.app.sidebar_folded;

    let sessions_badge = if needs_you > 0 {
        Some((needs_you, t.pane, t.warn))
    } else {
        None
    };

    let activity_count = work.total();
    let activity_tip = if activity_count > 0 {
        format!("Activity feed · {}", work.words())
    } else {
        "Activity feed".to_string()
    };
    let activity_badge = if activity_count > 0 {
        Some((activity_count, t.count_ink, t.count_fill))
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
        .gap(6.0)
        .items_center()
        .child(render_nav_item(
            NavItemSpec {
                key: "rail-dest-Sessions".to_string(),
                label: "Sessions",
                icon: &icons::CHAT,
                active: dest_active(RailDestination::Sessions),
                badge: sessions_badge,
                tooltip: "Sessions".into(),
                t: &t,
            },
            |s: &mut DesktopState| {
                if s.app.rail_dest == RailDestination::Sessions {
                    s.run_named_action("toggle-sidebar");
                } else {
                    s.app.rail_dest = RailDestination::Sessions;
                    s.app.sidebar_folded = false;
                }
            },
        ))
        .child(render_nav_item(
            NavItemSpec {
                key: "rail-dest-Activity".to_string(),
                label: "Activity",
                icon: &icons::PULSE,
                active: dest_active(RailDestination::Activity),
                badge: activity_badge,
                tooltip: activity_tip,
                t: &t,
            },
            |s: &mut DesktopState| {
                let already_open = crate::ui::sidebar::is_activity_page_open(s);
                s.app.rail_dest = RailDestination::Activity;
                s.app.sidebar_folded = false;
                if already_open {
                    s.send_command(crate::worker::BackendCommand::LoadRunningBoard);
                }
            },
        ))
        .child(render_nav_item(
            NavItemSpec {
                key: "rail-dest-Boards".to_string(),
                label: "Boards",
                icon: &icons::LAYERS,
                active: false,
                badge: boards_badge,
                tooltip: "Running & subagent boards".into(),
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
                icon: &icons::GRID,
                active: dest_active(RailDestination::Tools),
                badge: None,
                tooltip: "Workspace tools".into(),
                t: &t,
            },
            |s: &mut DesktopState| {
                s.app.rail_dest = if !s.app.sidebar_folded && s.app.rail_dest == RailDestination::Tools {
                    RailDestination::Sessions
                } else {
                    RailDestination::Tools
                };
                s.app.sidebar_folded = false;
            },
        ))
        .children(
            crate::ui::server_compat::server_feature_available(
                s,
                crate::ui::server_compat::ServerFeature::DesignStudio,
            )
            .then(|| {
                let design_active = s.app.inspector == InspectorTab::Design;
                let design_count = s
                    .app
                    .active_session
                    .map(|cid| s.design_artifacts_for(cid).len())
                    .unwrap_or(0);
                let design_badge = if design_count > 0 && !design_active {
                    Some((design_count, t.count_ink, t.count_fill))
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
                        tooltip: "Design Studio".into(),
                        t: &t,
                    },
                    |s: &mut DesktopState| {
                        s.run_named_action("design");
                    },
                )
            }),
        );

    let mut pins_col = col()
        .key("rail-pins")
        .w_full()
        .gap(6.0)
        .items_center();
    for id in &s.rail_pins {
        if !rail_pin_available(s, id) {
            continue;
        }
        let (label, icon, tooltip) = match id.as_str() {
            "core:running" => ("Running", &icons::PULSE, "Running now"),
            "core:subagents" => ("Subagents", &icons::FORK, "Subagents"),
            "core:pip" => ("PiP", &icons::PIP, "PiP, your assistant (Alt+A)"),
            "core:peeks" => ("Peeks", &icons::GRID, "Peek at other sessions (Alt+P)"),
            "core:extensions" => ("Extensions", &icons::SPARKLE, "Extensions"),
            "core:all-artifacts" => ("Artifacts", &icons::ARTIFACT, "All artifacts"),
            _ => continue,
        };
        let active = match id.as_str() {
            "core:running" => s.workspace_board == Some(WorkspaceBoard::Running),
            "core:subagents" => s.workspace_board == Some(WorkspaceBoard::Subagents),
            "core:pip" => s.is_pip_shown(),
            "core:peeks" => s.peeks_enabled,
            "core:extensions" => s.app.active_modal == Some(pp_state::ActiveModal::Extensions),
            "core:all-artifacts" => s.app.active_modal == Some(pp_state::ActiveModal::Artifacts),
            _ => false,
        };
        let id_owned = id.clone();
        pins_col = pins_col.child(render_nav_item(
            NavItemSpec {
                key: format!("rail-pin-{id}"),
                label,
                icon,
                active,
                badge: None,
                tooltip: tooltip.to_string(),
                t: &t,
            },
            move |st: &mut DesktopState| match id_owned.as_str() {
                "core:running" => st.run_named_action("running-board"),
                "core:subagents" => st.run_named_action("subagents-board"),
                "core:pip" => st.run_named_action("toggle-pip"),
                "core:peeks" => st.toggle_peeks(),
                "core:extensions" => st.run_named_action("extensions"),
                "core:all-artifacts" => st.run_named_action("artifacts"),
                _ => {}
            },
        ));
    }

    let mut places = col()
        .key("rail-places-scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(6.0)
        .items_center()
        .scroll(ScrollSpec::default())
        .child(nav_group)
        .children((!s.rail_pins.is_empty()).then_some(pins_col));
    if s.app.sidebar_folded {
        let new_btn = el()
            .key("rail-folded-new")
            .size(40.0, 28.0)
            .center()
            .radius(t.r_control)
            .fill(t.brand_soft)
            .border(1.0, t.brand.alpha(0.35))
            .hover_fill(t.brand.alpha(0.24))
            .cursor(Cursor::Pointer)
            .on_press(|s: &mut DesktopState| {
                s.run_named_action("new-session");
            })
            .child(icons::svg(&icons::PLUS, 15.0, t.brand));
        let new_btn = rail_button(new_btn, "New session", "New session", false);

        let mut tiles = col()
            .key("rail-folded-sessions")
            .w_full()
            .items_center()
            .gap(4.0);

        for (idx, sess) in priority.workspace_order().into_iter().take(9).enumerate() {
            let mark = priority.session_mark(sess);
            tiles = tiles.child(render_folded_session_tile(
                idx + 1,
                sess,
                s.app.active_session == Some(sess.id),
                mark,
                &t,
                k,
            ));
        }

        places = places.child(
            col()
                .key("rail-folded-workspace")
                .w_full()
                .items_center()
                .gap(5.0)
                .child(el().w(28.0).h(1.0).fill(t.hair))
                .child(new_btn)
                .child(tiles),
        );
    }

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
            if s.app.sidebar_folded {
                t.text
            } else {
                t.muted
            },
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
        .pt(5.0)
        .pb(12.0)
        .px(4.0)
        .gap(6.0)
        .items_center()
        .fill(super::rail_surface(&t))
        .child(brand_btn)
        .child(places.pocket_scroll_bar(k))
        .child(bottom_controls)
}

#[cfg(test)]
mod tests {
    use rune::{Env, Runtime};

    use crate::app_state::DesktopState;
    use crate::theme_kit::{PocketTokens, build_kit_cached_for_state, tooltip_look};

    fn run(st: DesktopState) -> Runtime<DesktopState> {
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

    fn light_state() -> DesktopState {
        let mut st = DesktopState::default();
        st.app.palette_index = pp_state::palette_by_id("pocket-light")
            .map(|(i, _)| i)
            .expect("pocket-light palette");
        st
    }

    fn rail_path(rt: &Runtime<DesktopState>) -> String {
        rt.elements()
            .into_iter()
            .find(|e| matches!(e.key.as_deref(), Some("rail" | "rail-memo")))
            .map(|e| e.path)
            .expect("rail is drawn")
    }

    /// Every rail element with a tooltip: (path, role, name, help, rect).
    fn rail_buttons(rt: &Runtime<DesktopState>) -> Vec<rune::ElementInfo> {
        let root = rail_path(rt);
        rt.elements()
            .into_iter()
            .filter(|e| !e.exiting && e.path.starts_with(&root) && e.help.is_some())
            .collect()
    }

    fn center(r: [f32; 4]) -> (f32, f32) {
        (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0)
    }

    fn key_rect(rt: &Runtime<DesktopState>, key: &str) -> [f32; 4] {
        rt.elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
            .map(|e| e.rect)
            .unwrap_or_else(|| panic!("no element keyed {key}"))
    }

    fn hover_until_tip(rt: &mut Runtime<DesktopState>, at: (f32, f32), clock: &mut f64) {
        rt.pointer_move(at.0, at.1);
        *clock += 1.0 / 60.0;
        rt.frame(*clock);
        *clock += 1.0;
        rt.frame(*clock);
    }

    #[test]
    fn rail_mark_and_destinations_match_web_sizes() {
        let rt = run(DesktopState::default());
        let mark = key_rect(&rt, "rail-brand-home");
        assert_eq!(&mark[2..], &[31.0, 31.0]);
        for key in ["rail-dest-Sessions", "rail-dest-Tools", "rail-dest-Account"] {
            let rect = key_rect(&rt, key);
            assert_eq!(&rect[2..], &[56.0, 48.0], "{key}");
        }
    }

    #[test]
    fn short_rail_scrolls_places_and_keeps_account_and_toggle_visible() {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.rail_pins = ["core:subagents", "core:running", "core:pip", "core:peeks"]
            .map(String::from).to_vec();
        let mut rt = Runtime::new(st, crate::ui::render_root, (1080.0, 480.0), Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(f64::from(step) * 0.5);
        }
        let area = key_rect(&rt, "rail-places-scroll");
        let bottom = area[1] + area[3];
        assert!(key_rect(&rt, "rail-pin-core:peeks")[1] > bottom);
        assert!(key_rect(&rt, "rail-toggle-sidebar")[1] >= bottom);
        let account = key_rect(&rt, "rail-dest-Account");
        assert!(account[1] + account[3] <= 480.0);
        for (i, folded) in [true, false].into_iter().enumerate() {
            rt.click("rail-dest-Sessions");
            rt.frame(2.0 + i as f64 * 0.5);
            assert_eq!(rt.state.app.sidebar_folded, folded);
            assert_eq!(key_rect(&rt, "rail-dest-Account"), account);
        }
    }

    #[test]
    fn every_rail_button_has_a_role_and_a_name() {
        for folded in [false, true] {
            let mut st = DesktopState::default();
            st.app.sidebar_folded = folded;
            let rt = run(st);
            let buttons = rail_buttons(&rt);
            assert!(
                buttons.len() >= 10,
                "folded={folded}: {} rail buttons",
                buttons.len()
            );
            for b in &buttons {
                assert_eq!(b.role, "button", "{} must be a button", b.path);
                assert!(b.focusable, "{} must take keyboard focus", b.path);
                let name = b
                    .accessible_name
                    .clone()
                    .or(b.label.clone())
                    .unwrap_or_default();
                assert!(!name.trim().is_empty(), "{} has no accessible name", b.path);
                let quoted = format!("\"{name}\"");
                for issue in rt.a11y_audit() {
                    assert!(
                        !issue.detail.contains(&quoted),
                        "rail button {name}: {:?} {}",
                        issue.rule,
                        issue.detail
                    );
                }
            }
            let rail_issues: Vec<_> = rt
                .a11y_audit()
                .into_iter()
                .filter(|i| i.key.as_deref().is_some_and(|k| k.starts_with("rail")))
                .map(|i| format!("{:?} {}", i.rule, i.detail))
                .collect();
            assert!(rail_issues.is_empty(), "folded={folded}: {rail_issues:?}");
        }
    }

    #[test]
    fn tooltip_uses_the_palette_in_dark_and_light_themes() {
        for (st, dark) in [(DesktopState::default(), true), (light_state(), false)] {
            let k = build_kit_cached_for_state(&st);
            let t = k.ext::<PocketTokens>();
            assert_eq!(t.is_light, !dark);
            let mut rt = run(st);
            let mut clock = 2.0;
            let at = center(key_rect(&rt, "rail-settings"));
            hover_until_tip(&mut rt, at, &mut clock);
            let (text, _) = rt.help_tooltip().expect("settings tooltip shows on hover");
            assert_eq!(text, "Settings & Auto-Compact");
            let look = rt.core().help_look();
            let want = tooltip_look(&k);
            assert_eq!(look.fill, want.fill);
            assert_eq!(
                look.fill, t.card_raised,
                "tooltip fill is the raised card token"
            );
            assert_eq!(look.ink, t.text, "tooltip ink is the text token");
            let white = rune::Color::WHITE;
            if dark {
                assert_ne!(look.fill, white, "no white tooltip in a dark theme");
                assert!(
                    crate::theme_kit::relative_luminance(look.fill) < 0.1,
                    "dark theme tooltip must be dark"
                );
            }
            assert!(crate::theme_kit::contrast_ratio(look.fill, look.ink) >= 4.5);
        }
    }

    #[test]
    fn rail_tooltip_opens_to_the_right_of_the_rail() {
        let mut rt = run(DesktopState::default());
        let mut clock = 2.0;
        let r = key_rect(&rt, "rail-appearance");
        hover_until_tip(&mut rt, center(r), &mut clock);
        let (_, tip) = rt.help_tooltip().expect("tooltip shows");
        assert!(
            tip[0] >= r[0] + r[2],
            "tooltip {tip:?} must sit right of button {r:?}"
        );
    }

    #[test]
    fn press_closes_the_tooltip_and_it_stays_closed() {
        for key in [
            "rail-dest-Activity",
            "rail-dest-Tools",
            "rail-settings",
            "rail-toggle-sidebar",
        ] {
            let mut rt = run(DesktopState::default());
            let mut clock = 2.0;
            let at = center(key_rect(&rt, key));
            hover_until_tip(&mut rt, at, &mut clock);
            assert!(rt.help_tooltip().is_some(), "{key}: tooltip shows on hover");
            rt.pointer_down(at.0, at.1);
            clock += 1.0 / 60.0;
            rt.frame(clock);
            rt.pointer_up(at.0, at.1);
            for _ in 0..4 {
                clock += 1.0 / 60.0;
                rt.frame(clock);
            }
            clock += 1.5;
            rt.frame(clock);
            assert!(
                rt.help_tooltip().is_none(),
                "{key}: tooltip must stay closed after a press"
            );
        }
    }

    #[test]
    fn return_on_a_focused_rail_button_opens_its_place() {
        let mut rt = run(DesktopState::default());
        assert_ne!(rt.state.app.rail_dest, pp_state::RailDestination::Tools);
        rt.focus_by_role("button", "Tools");
        rt.frame(2.1);
        rt.key(rune::KeyEvent {
            key: rune::Key::Enter,
            mods: rune::Mods::default(),
        });
        rt.frame(2.2);
        assert_eq!(rt.state.app.rail_dest, pp_state::RailDestination::Tools);
    }

    #[test]
    #[ignore = "Rune upstream (issues/INBOX.md, L-017): a press in the frame of the pointer move \
                finds the tooltip Idle, so it does not suppress it; the tooltip opens 600 ms later"]
    fn quick_click_shows_no_tooltip_after_it() {
        // A click that lands in the same frame as the pointer move (a synthetic click from a
        // test driver or a warp-and-click) must not open the tooltip later.
        for key in ["rail-dest-Activity", "rail-settings"] {
            let mut rt = run(DesktopState::default());
            let mut clock = 2.0;
            let at = center(key_rect(&rt, key));
            rt.pointer_move(at.0, at.1);
            rt.pointer_down(at.0, at.1);
            rt.pointer_up(at.0, at.1);
            for _ in 0..4 {
                clock += 1.0 / 60.0;
                rt.frame(clock);
            }
            clock += 1.5;
            rt.frame(clock);
            assert!(
                rt.help_tooltip().is_none(),
                "{key}: no tooltip after a quick click"
            );
        }
    }

    /// X-86: the Activity badge counts what works and waits, as web `workCounts`: 1 working
    /// and 1 waiting session give 2; an unseen failed run needs the person but is not at work.
    #[test]
    fn t41_x86_activity_badge_counts_working_and_waiting_as_the_web() {
        use pp_protocol::types::{SessionApprovalBrief, SessionListItem};

        let mut st = DesktopState::default();
        st.app.sessions = vec![
            SessionListItem { id: 1, busy: true, updated_at: 3, ..SessionListItem::default() },
            SessionListItem {
                id: 2,
                waiting: true,
                updated_at: 2,
                approval: Some(SessionApprovalBrief {
                    id: "ask".into(),
                    conversation_id: 2,
                    tool: "bash".into(),
                    subject: "ls".into(),
                    reason: String::new(),
                    requested_by: None,
                    form: None,
                    at: 1,
                    count: 1,
                }),
                ..SessionListItem::default()
            },
            SessionListItem {
                id: 3,
                failed: Some(true),
                ended_at: Some(1),
                updated_at: 1,
                ..SessionListItem::default()
            },
        ];
        let rt = run(st);
        let buttons = rail_buttons(&rt);
        let activity = buttons
            .iter()
            .find(|e| e.label.as_deref().is_some_and(|l| l.starts_with("Activity")))
            .expect("Activity button");
        assert_eq!(activity.label.as_deref(), Some("Activity (2)"));
        assert_eq!(activity.help.as_deref(), Some("Activity feed · 1 working · 1 waiting"));
        let sessions = buttons
            .iter()
            .find(|e| e.label.as_deref().is_some_and(|l| l.starts_with("Sessions")))
            .expect("Sessions button");
        assert_eq!(sessions.label.as_deref(), Some("Sessions (2)"), "the call and the failure");
    }

    #[inline(never)]
    fn a11y26_x332_check_rail_working_mark(palette_id: &str) {
        use pp_protocol::types::SessionListItem;
        use pp_state::{SeenClock, folder_color_hex, palette_by_id};
        use rune::{Color, PaintCommand};

        use crate::theme_kit::color_u32;

        const NOW: u64 = 1_800_000_000_000;

        let color_close = |a: Color, b: Color| {
            (a.r - b.r).abs() < 0.02
                && (a.g - b.g).abs() < 0.02
                && (a.b - b.b).abs() < 0.02
                && (a.a - b.a).abs() < 0.02
        };

        let mut st = DesktopState::default();
        let (pal_idx, _) = palette_by_id(palette_id).expect("built-in palette");
        st.app.palette_index = pal_idx;
        st.theme_id = palette_id.into();
        st.app.sidebar_folded = true;
        let t = *build_kit_cached_for_state(&st).ext::<PocketTokens>();

        let (cwd, folder) = [
            "/work/blue-service",
            "/work/green-api",
            "/work/violet-lab",
            "/work/teal-ui",
        ]
        .into_iter()
        .map(|cand| (cand, color_u32(folder_color_hex(cand))))
        .find(|(_, c)| !color_close(*c, t.brand))
        .expect("folder cwd with color distinct from t.brand");

        st.app.sessions = vec![SessionListItem {
            id: 901,
            title: Some("Running build".into()),
            cwd: cwd.into(),
            busy: true,
            updated_at: NOW - 1_000,
            ..SessionListItem::default()
        }];
        st.app.seen_clock = SeenClock {
            since: Some(NOW - 40_000),
            offset_ms: Some(NOW as i64 - pp_state::priority::local_now_ms() as i64),
            ..SeenClock::default()
        };

        // OWN-1c: test threads draw the marks still; this test checks the motion.
        crate::ui::working_mark::draw_still(false);
        let mut rt = run(st);
        let all = rt.elements();
        let tile_idx = all
            .iter()
            .position(|e| !e.exiting && e.key.as_deref() == Some("rail-folded-sess-901"))
            .expect("X-332: folded rail session tile must render");
        let children: Vec<usize> = all
            .iter()
            .enumerate()
            .filter(|(_, e)| !e.exiting && e.parent == Some(tile_idx))
            .map(|(i, _)| i)
            .collect();
        let dot_idx = *children
            .last()
            .expect("X-332: folded rail tile must have a status mark child");

        let is_descendant = |mut idx: usize, anc: usize| -> bool {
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
        };

        let fills_at = |rt: &mut Runtime<DesktopState>, clock: f64| -> Vec<([f32; 4], Color)> {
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
                        && is_descendant(*idx, dot_idx)
                        && color.a > 0.01 =>
                    {
                        Some((shape.rect, *color))
                    }
                    _ => None,
                })
                .collect()
        };

        // OWN-1c `working_mark` in the folder colour: 4 dim quadrants at 0.28 and exactly 1 lit
        // quadrant at full folder colour on one of them; nothing in the accent, nothing else.
        let lit_at = |rt: &mut Runtime<DesktopState>, clock: f64| -> [f32; 4] {
            let fills = fills_at(rt, clock);
            assert!(
                !fills
                    .iter()
                    .any(|(_, c)| color_close(*c, t.brand) || color_close(*c, t.brand_soft)),
                "X-332 ({palette_id}): rail Working mark must not use t.brand; got {fills:?}"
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
                "X-332 ({palette_id}): every fill of the mark is in the folder colour; got {fills:?}"
            );
            dims.sort_by(|a, b| a.partial_cmp(b).expect("finite rects"));
            dims.dedup();
            assert_eq!(
                dims.len(),
                4,
                "X-332 ({palette_id}): 4 distinct dim folder-colour quadrants; got {fills:?}"
            );
            assert_eq!(
                lit.len(),
                1,
                "X-332 ({palette_id}): exactly 1 lit folder-colour quadrant; got {fills:?}"
            );
            assert!(
                dims.contains(&lit[0]),
                "X-332 ({palette_id}): the lit quadrant covers one of the 4; got {fills:?}"
            );
            lit[0]
        };
        let lit_t0 = lit_at(&mut rt, 0.0);
        let lit_t1 = lit_at(&mut rt, 0.4);
        assert_ne!(
            lit_t0, lit_t1,
            "X-332 ({palette_id}): rail Working quadrant spinner must advance after 0.4 s"
        );
        crate::text_flow::check::assert_no_horizontal_overflow(
            &rt,
            "rail-folded-sess-901",
            "X-332 folded rail tile",
        );
    }

    #[test]
    fn a11y26_x332_rail_working_mark_uses_folder_color() {
        a11y26_x332_check_rail_working_mark("pocket-dark");
        a11y26_x332_check_rail_working_mark("pocket-light");
    }

    #[test]
    fn t143_x347_rail_badge_three_digits_fits() {
        use pp_protocol::types::{ConversationHeader, SessionArtifact, SessionListItem};
        use pp_state::{InspectorTab, RoomState};

        let mut st = DesktopState::default();
        let cid = 101;
        st.app.active_session = Some(cid);
        st.app.inspector = InspectorTab::None;
        st.app.sessions.push(SessionListItem {
            id: cid,
            title: Some("Design test".into()),
            cwd: "/tmp/repo".into(),
            ..SessionListItem::default()
        });
        let mut room = RoomState {
            header: ConversationHeader {
                id: cid,
                kind: "session".into(),
                title: "Design test".into(),
                cwd: "/tmp/repo".into(),
                ..ConversationHeader::default()
            },
            ..RoomState::default()
        };
        for i in 0..123 {
            room.artifacts.push(SessionArtifact {
                id: format!("art-{i}"),
                title: format!("Artifact {i}"),
                r#type: "html".into(),
                versions: 1,
                current: 1,
                size: 128,
                updated_at: 1_765_970_000_000 + i as u64,
                ..SessionArtifact::default()
            });
        }
        st.app.rooms.insert(cid, room);
        assert_eq!(st.design_artifacts_for(cid).len(), 123);

        let rt = run(st);
        let all = rt.elements();
        let design_idx = all
            .iter()
            .position(|e| !e.exiting && e.key.as_deref() == Some("rail-dest-Design"))
            .expect("X-347: rail-dest-Design must render");
        let is_descendant = |mut idx: usize, anc: usize| -> bool {
            while let Some(p) = all[idx].parent {
                if p == anc {
                    return true;
                }
                idx = p;
            }
            false
        };
        let badge_text = all
            .iter()
            .enumerate()
            .find(|(idx, e)| {
                !e.exiting
                    && is_descendant(*idx, design_idx)
                    && e.text.as_deref() == Some("99+")
            })
            .expect("X-347: 123 artifacts must display 99+ badge under rail-dest-Design");
        let badge_pill_idx = all[badge_text.0].parent.expect("badge pill parent");
        let button_body_idx = all[badge_pill_idx].parent.expect("button body parent");
        eprintln!(
            "T-143 X-347: rail-dest-Design={:?} button_body={:?} inset={:?} badge_pill={:?}",
            all[design_idx].rect,
            all[button_body_idx].rect,
            all[button_body_idx].inset,
            all[badge_pill_idx].rect,
        );

        crate::text_flow::check::assert_no_horizontal_overflow(
            &rt,
            "rail-dest-Design",
            "X-347 rail Design 3-digit badge",
        );
        crate::text_flow::check::assert_no_horizontal_overflow(
            &rt,
            "rail",
            "X-347 rail 3-digit badge",
        );
    }
}


#[cfg(test)]
mod p040_tests {
    use rune::{Env, Runtime};

    use super::*;

    fn state() -> DesktopState {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st
    }

    fn element_keys(rt: &Runtime<DesktopState>) -> Vec<String> {
        rt.elements()
            .into_iter()
            .filter(|e| !e.exiting)
            .filter_map(|e| e.key.clone())
            .collect()
    }

    #[test]
    fn p040_pin_adds_entry_persists_and_unpin_removes_it() {
        let mut st = state();
        st.toggle_rail_pin("core:subagents");
        st.toggle_rail_pin("core:running");
        st.toggle_rail_pin("core:pip");
        assert_eq!(
            st.rail_pins,
            vec!["core:subagents", "core:running", "core:pip"],
            "pins keep pin order"
        );
        let prefs = st.to_local_prefs();
        assert_eq!(prefs.rail_pins, st.rail_pins);

        let mut restarted = state();
        restarted.hydrate_from_prefs(prefs);
        assert_eq!(restarted.rail_pins, st.rail_pins);

        let mut rt = Runtime::new(restarted, crate::ui::render_root, (1280.0, 800.0), Env::new(true, 1.0));
        rt.frame(0.0);
        let keys = element_keys(&rt);
        let a = keys.iter().position(|k| k == "rail-pin-core:subagents");
        let b = keys.iter().position(|k| k == "rail-pin-core:running");
        let c = keys.iter().position(|k| k == "rail-pin-core:pip");
        assert!(a.is_some() && b.is_some() && c.is_some(), "rail pins render: {keys:?}");
        assert!(a < b && b < c, "rail pins follow pin order");
        assert!(keys.iter().any(|k| k == "rail-dest-Sessions"), "existing rail items stay");

        rt.update(|st, _| st.toggle_rail_pin("core:running"));
        assert_eq!(rt.state.rail_pins, vec!["core:subagents", "core:pip"]);
        rt.frame(0.1);
        let keys = element_keys(&rt);
        assert!(!keys.iter().any(|k| k == "rail-pin-core:running"), "unpinned item leaves the rail");
        assert!(keys.iter().any(|k| k == "rail-pin-core:subagents"));

        // A pin opens its place.
        rt.click("rail-pin-core:subagents");
        rt.frame(0.2);
        assert_eq!(
            rt.state.workspace_board,
            Some(crate::app_state::WorkspaceBoard::Subagents)
        );
        // The Peeks pin opens the Peeks panel.
        rt.update(|st, _| st.toggle_rail_pin("core:peeks"));
        rt.frame(0.3);
        rt.click("rail-pin-core:peeks");
        rt.frame(0.4);
        assert!(rt.state.peeks_enabled);
    }

    #[test]
    fn p040_rail_keeps_existing_items_when_nothing_is_pinned() {
        let rt = {
            let mut rt = Runtime::new(state(), crate::ui::render_root, (1280.0, 800.0), Env::new(true, 1.0));
            rt.frame(0.0);
            rt
        };
        let keys = element_keys(&rt);
        assert!(keys.iter().any(|k| k == "rail-dest-Sessions"));
        assert!(!keys.iter().any(|k| k.starts_with("rail-pins")));
    }
}
