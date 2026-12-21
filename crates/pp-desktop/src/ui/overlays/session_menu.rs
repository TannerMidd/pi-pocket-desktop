use rune::{Cursor, El, Key, KeyEvent, ScrollSpec, Tx, col, el, row, text};
use rune_kit::{Kit, headless};

use crate::app_state::{DesktopState, has_extension_named, is_worktree_released};
use crate::ext_ui::slots::{ExtMenuItem, app_menu_items, run_ext_menu_action, session_menu_items};
use crate::theme_kit::{PocketScrollBar, PocketTokens};
use crate::ui::boards::can_steer;
use crate::ui::icons;
use crate::ui::server_compat::{ServerFeature, server_feature_available};
use crate::ui::sheets_settings::widgets::{
    badge_pill, kit_focus_ring, modal_header, secondary_btn, sheet_button, sheet_toggle,
};

use super::run_parity_or_named_action;
use super::widgets::{close_active_modal, push_modal};

// ---------------------------------------------------------------------------
// Session & App Menu Modal (2-Column Scrollable Parity Menu)
// ---------------------------------------------------------------------------

struct MenuAccess {
    has_session: bool,
    is_session: bool,
    is_owner: bool,
    can_steer: bool,
    scoped: bool,
    can_start: bool,
    collab: bool,
    driving: bool,
    can_toggle_turns: bool,
    turns_on: bool,
    turns_driver_name: Option<String>,
    released: bool,
    has_worktree: bool,
    has_link: bool,
    memory_available: bool,
    schedules_available: bool,
    triggers_available: bool,
    assistant_available: bool,
    agy_available: bool,
    cleanup_available: bool,
    usage_available: bool,
    watch_pr_available: bool,
    relay_available: bool,
    relay_hint: Option<crate::ui::sheets_relay::RelayMenuHint>,
    sandbox_available: bool,
    /// A newer Pi Pocket Desktop (UPD): its version.
    app_update: Option<String>,
}

impl MenuAccess {
    fn from_state(s: &DesktopState) -> Self {
        let has_session = s.app.active_session.is_some();
        let room = s.app.active_room();
        let session_entry = s.app.active_session_item();
        let is_session = has_session
            && room.is_none_or(|r| r.header.kind.is_empty() || r.header.kind == "session");
        let is_owner = s.app.user.role.eq_ignore_ascii_case("owner");
        let steer = can_steer(s);
        let scoped = s.app.user.sessions.is_some();
        let can_start = steer && !scoped;
        let collab = s.is_collab_mode();
        let driving = room.is_none_or(|r| {
            !r.turns.on || r.turns.driver.as_deref() == Some(s.app.user.id.as_str())
        });
        let can_toggle_turns = steer
            && room.is_some_and(|r| {
                !r.turns.on
                    || r.turns.driver.as_deref() == Some(s.app.user.id.as_str())
                    || is_owner
                    || r.turns.driver.is_none()
                    || r.turns
                        .driver
                        .as_deref()
                        .is_none_or(|d| !r.presence.iter().any(|p| p.id == d))
            });
        let turns_on = room.is_some_and(|r| r.turns.on);
        let turns_driver_name = if turns_on {
            room.and_then(|r| r.turns.driver.as_deref()).map(|driver_id| {
                if driver_id == s.app.user.id {
                    "you".to_string()
                } else {
                    room.and_then(|r| {
                        r.presence
                            .iter()
                            .find(|p| p.id == driver_id)
                            .map(|p| p.name.clone())
                    })
                    .or_else(|| {
                        s.app
                            .users
                            .iter()
                            .find(|u| u.id == driver_id)
                            .map(|u| u.name.clone())
                    })
                    .unwrap_or_else(|| driver_id.to_string())
                }
            })
        } else {
            None
        };
        let released = s
            .app
            .active_session
            .is_some_and(|id| is_worktree_released(s, id));
        let has_worktree = room.is_some_and(|r| r.header.worktree.is_some())
            || session_entry.is_some_and(|e| e.worktree.is_some());
        let has_link = s.active_session_link().is_some();
        let memory_available = has_session && extension_available(s, "memory");
        let schedules_available = is_session && extension_available(s, "schedules");
        let triggers_available = extension_available(s, "triggers");
        let assistant_available = crate::app_state::assistant_enabled(s);
        let agy_available = server_feature_available(s, ServerFeature::Antigravity);
        let cleanup_available = server_feature_available(s, ServerFeature::SessionCleanup);
        let usage_available = server_feature_available(s, ServerFeature::Usage);
        let watch_pr_available = watch_pr_menu_available(s);
        let relay_available = crate::ui::sheets_relay::relay_available(s);
        let relay_hint = s.relay_ui.menu_hint();
        let sandbox_available = crate::ui::sheets_sandbox::sandbox_available(s);

        Self {
            has_session,
            is_session,
            is_owner,
            can_steer: steer,
            scoped,
            can_start,
            collab,
            driving,
            can_toggle_turns,
            turns_on,
            turns_driver_name,
            released,
            has_worktree,
            has_link,
            memory_available,
            schedules_available,
            triggers_available,
            assistant_available,
            agy_available,
            cleanup_available,
            usage_available,
            watch_pr_available,
            relay_available,
            relay_hint,
            sandbox_available,
            app_update: (!s.app_update.busy())
                .then(|| s.app_update.latest.as_ref().map(|r| r.version.clone()))
                .flatten(),
        }
    }
}

enum MenuRowSpec {
    Action {
        action_id: &'static str,
        label: String,
        desc: String,
    },
    CopyLink,
    TakeTurns {
        on: bool,
        desc: String,
    },
    Relay {
        hint: Option<crate::ui::sheets_relay::RelayMenuHint>,
    },
    ExtItem(ExtMenuItem),
}

impl MenuRowSpec {
    fn key(&self) -> String {
        match self {
            Self::Action { action_id, .. } => format!("smenu-act-{action_id}"),
            Self::CopyLink => "smenu-act-copy-link".to_string(),
            Self::TakeTurns { .. } => "smenu-act-toggle-turns".to_string(),
            Self::Relay { .. } => "smenu-act-relay".to_string(),
            Self::ExtItem(item) => format!("smenu-ext-{}", item.key_slug),
        }
    }
}

struct RowNav {
    next: String,
    prev: String,
    first: String,
    last: String,
    left: Option<String>,
    right: Option<String>,
}

fn extension_available(s: &DesktopState, name: &str) -> bool {
    s.app.server_meta.extensions.is_empty()
        || has_extension_named(&s.app.server_meta.extensions, name)
}

fn build_session_rows(s: &DesktopState, access: &MenuAccess) -> Vec<MenuRowSpec> {
    if !access.has_session {
        return Vec::new();
    }

    let mut rows = Vec::with_capacity(22);
    let push_act = |out: &mut Vec<MenuRowSpec>, action_id: &'static str, label: String, desc: &str| {
        out.push(MenuRowSpec::Action {
            action_id,
            label,
            desc: desc.to_string(),
        });
    };

    if access.has_link {
        rows.push(MenuRowSpec::CopyLink);
    }

    if access.collab && access.can_toggle_turns {
        let desc = if access.turns_on {
            match access.turns_driver_name.as_deref() {
                Some("you") => "On · you are driving · turn off so anyone can send".to_string(),
                Some(name) => format!("On · {name} driving · turn off so anyone can send"),
                None => "On · turn off so anyone can send".to_string(),
            }
        } else {
            "Off · one driver at a time".to_string()
        };
        rows.push(MenuRowSpec::TakeTurns {
            on: access.turns_on,
            desc,
        });
    }

    for place in crate::ui::layout_slots::places(s) {
        let label = match place.action {
            "find" => format!("Find in session ({})", icons::mod_chord("F")),
            "launcher" => format!("Launcher ({})", icons::mod_chord("K")),
            _ => place.item.label.to_string(),
        };
        push_act(&mut rows, place.action, label, place.description);
    }
    push_act(
        &mut rows,
        "export-markdown",
        "Export Markdown".to_string(),
        "Export conversation transcript as .md",
    );

    if access.is_session && access.can_steer {
        push_act(
            &mut rows,
            "edit-tags",
            "Edit Session Tags".to_string(),
            "Add or remove session tags",
        );
    }
    if access.is_session && access.is_owner && access.agy_available {
        push_act(
            &mut rows,
            "agy-runs",
            "Antigravity Runs".to_string(),
            "Inspect & steer Antigravity runs",
        );
    }
    if access.is_session && access.can_steer {
        push_act(
            &mut rows,
            "ask-someone",
            "Questions for Others".to_string(),
            "Share questions & feed answers to Pi",
        );
    }
    if access.can_steer
        && (access.has_worktree || access.released || (access.driving && !access.scoped))
    {
        push_act(
            &mut rows,
            "worktree-info",
            "Worktree Info".to_string(),
            "Git worktree branch & preview",
        );
    }
    if access.is_owner && !access.released {
        push_act(
            &mut rows,
            "trust",
            "Project Trust".to_string(),
            "Workspace skills & settings trust",
        );
    }
    if access.can_steer {
        push_act(
            &mut rows,
            "history-search",
            format!("Prompt History ({})", icons::mod_chord("R")),
            "Search & insert past prompts",
        );
    }
    if access.can_steer && access.driving {
        push_act(
            &mut rows,
            "compact",
            "Compact context".to_string(),
            "Summarize conversation history",
        );
        push_act(
            &mut rows,
            "compact-custom",
            "Compact w/ instructions".to_string(),
            "Focus what compaction keeps",
        );
        push_act(
            &mut rows,
            "reset-handoff",
            "New context".to_string(),
            "Start fresh with optional handoff note",
        );
    }
    if access.is_session && access.can_steer && access.driving {
        push_act(
            &mut rows,
            "session-instructions",
            "Session instructions".to_string(),
            "Edit per-session system guidance",
        );
    }
    if access.memory_available {
        push_act(
            &mut rows,
            "memory",
            "Memory".to_string(),
            "Lessons & pending approvals",
        );
    }
    if access.schedules_available {
        push_act(
            &mut rows,
            "schedules",
            "Schedules".to_string(),
            "Automated recurring prompts",
        );
    }
    if access.watch_pr_available {
        push_act(
            &mut rows,
            "watch-pr",
            "Watch pull request".to_string(),
            "Fix CI, answer reviews",
        );
    }
    if access.is_session {
        push_act(
            &mut rows,
            "background",
            "Background jobs".to_string(),
            "Monitor and stop shell tasks",
        );
    }
    if access.assistant_available {
        push_act(
            &mut rows,
            "assistant",
            "Assistant mode".to_string(),
            "Voice conversation with PiP",
        );
    }
    if access.is_session && access.can_start && !access.released {
        push_act(
            &mut rows,
            "fork",
            "Fork session".to_string(),
            "Branch conversation from here",
        );
    }

    for item in session_menu_items(s, access.has_session, access.is_session, access.can_steer) {
        rows.push(MenuRowSpec::ExtItem(item));
    }

    rows
}

fn build_app_rows(s: &DesktopState, access: &MenuAccess) -> Vec<MenuRowSpec> {
    let mut rows = Vec::with_capacity(16);
    let push_act = |out: &mut Vec<MenuRowSpec>, action_id: &'static str, label: &str, desc: &str| {
        out.push(MenuRowSpec::Action {
            action_id,
            label: label.to_string(),
            desc: desc.to_string(),
        });
    };

    push_act(
        &mut rows,
        "subagents-board",
        "Subagents Board",
        "Live subagent workers & statuses",
    );
    push_act(
        &mut rows,
        "running-board",
        "Running Board",
        "All active runs, tasks & schedules",
    );
    if access.collab {
        let people_desc = if access.can_steer {
            "Collaborators, roles & join links"
        } else {
            "Collaborators & roles · you can view"
        };
        push_act(&mut rows, "people-manage", "People & Invites", people_desc);
    } else if access.is_owner {
        push_act(
            &mut rows,
            "people-manage",
            "People & Invites",
            "Sign in another device & join links",
        );
    }
    push_act(
        &mut rows,
        "filter-tags",
        "Filter by Tags",
        "Filter sidebar sessions by shared tags",
    );
    // UPD: this app's own update is for every person, not only the server's owner.
    if !access.is_owner
        && let Some(v) = access.app_update.as_ref()
    {
        push_act(
            &mut rows,
            "updates",
            "Update Pi Pocket Desktop",
            &format!("{v} is available"),
        );
    }
    if access.is_owner {
        if access.cleanup_available {
            push_act(
                &mut rows,
                "cleanup",
                "Clean up Archived Sessions",
                "Reclaim disk space & stale worktrees",
            );
        }
        let desc = access.app_update.as_ref().map_or_else(
            || "Check version, notes & restart server".to_string(),
            |v| format!("Pi Pocket Desktop {v} is available"),
        );
        push_act(&mut rows, "updates", "Update Pi Pocket", &desc);
        push_act(
            &mut rows,
            "settings",
            "Server Settings & Auto-Compact",
            "Thresholds, defaults & workspace",
        );
    }
    push_act(
        &mut rows,
        "extensions",
        "Extensions & Gallery",
        if access.is_owner {
            "Install, configure & reload modules"
        } else {
            "Installed modules & status"
        },
    );
    if access.is_owner {
        push_act(
            &mut rows,
            "providers",
            "Providers & Models",
            "API keys, OAuth & custom endpoints",
        );
    }
    if !access.has_session && access.assistant_available {
        push_act(
            &mut rows,
            "assistant",
            "Assistant mode",
            "Voice conversation with PiP",
        );
    }
    push_act(
        &mut rows,
        "pocket-models",
        "Pocket Models",
        "Local dictation (Hush), Pippen voice & Pulse Nano",
    );
    if access.usage_available {
        push_act(
            &mut rows,
            "usage-spend",
            "Usage & Spend",
            if access.is_owner {
                "Rate windows, quotas & budgets"
            } else {
                "Your usage & spend"
            },
        );
    }
    push_act(
        &mut rows,
        "artifacts",
        "All Artifacts",
        "Browse HTML, Markdown & SVG outputs",
    );
    if access.can_steer && access.triggers_available {
        push_act(
            &mut rows,
            "hooks",
            "Hooks & Watches",
            "Webhooks & repository triggers",
        );
    }
    push_act(
        &mut rows,
        "notifications",
        "Notifications",
        "In-app completion pop-ups & OS alerts",
    );
    if access.relay_available {
        rows.push(MenuRowSpec::Relay {
            hint: access.relay_hint.clone(),
        });
    }
    if access.sandbox_available {
        push_act(
            &mut rows,
            "sandbox",
            "Sandbox (Gondolin)",
            "Isolated micro-VM sandboxes",
        );
    }
    for item in app_menu_items(s, access.has_session, access.can_steer) {
        rows.push(MenuRowSpec::ExtItem(item));
    }
    if access.is_owner {
        push_act(
            &mut rows,
            "pi-sessions",
            "Import Pi CLI Session",
            "Continue a local terminal session",
        );
    }
    push_act(
        &mut rows,
        "appearance",
        "Appearance",
        "Omarchy theme, palettes & layout",
    );
    push_act(
        &mut rows,
        "shortcuts",
        "Keyboard Shortcuts",
        "Quick navigation & composer keys",
    );
    push_act(
        &mut rows,
        "connect",
        "Server Connection",
        "Switch server URL or auth token",
    );
    if access.is_owner && access.agy_available {
        push_act(
            &mut rows,
            "agy-defaults",
            "Antigravity defaults",
            "Owner-wide model & guardrails",
        );
    }

    rows
}

pub(super) fn push_session_menu(overlays: &mut Vec<El>, s: &DesktopState, k: &Kit, t: &PocketTokens) {
    let access = MenuAccess::from_state(s);
    let subtitle = s
        .app
        .active_room()
        .map(|r| r.display_title().to_string())
        .unwrap_or_else(|| s.app.server_url.clone());

    let header = modal_header(
        "session-menu",
        &icons::MENU,
        "Menu",
        Some(&subtitle),
        None,
        k,
        t,
    );

    let left_specs = build_session_rows(s, &access);
    let right_specs = build_app_rows(s, &access);

    let left_keys: Vec<String> = left_specs.iter().map(MenuRowSpec::key).collect();
    let right_keys: Vec<String> = right_specs.iter().map(MenuRowSpec::key).collect();
    let mut all_keys = Vec::with_capacity(left_keys.len() + right_keys.len());
    all_keys.extend(left_keys.iter().cloned());
    all_keys.extend(right_keys.iter().cloned());

    let total = all_keys.len();
    let make_nav = |flat_idx: usize, is_left: bool, col_idx: usize| -> RowNav {
        let next = all_keys[(flat_idx + 1) % total].clone();
        let prev = all_keys[(flat_idx + total - 1) % total].clone();
        let first = all_keys[0].clone();
        let last = all_keys[total - 1].clone();
        let right = if is_left && !right_keys.is_empty() {
            Some(right_keys[col_idx.min(right_keys.len() - 1)].clone())
        } else {
            None
        };
        let left = if !is_left && !left_keys.is_empty() {
            Some(left_keys[col_idx.min(left_keys.len() - 1)].clone())
        } else {
            None
        };
        RowNav {
            next,
            prev,
            first,
            last,
            left,
            right,
        }
    };

    let mut left_col = col()
        .key("menu-col-session")
        .grow(1.0)
        .min_w(0.0)
        .gap(4.0)
        .child(
            el().px(8.0)
                .pb(6.0)
                .child(text("THIS SESSION").font(k.ty.ui_medium).color(t.muted)),
        );
    for (col_idx, spec) in left_specs.iter().enumerate() {
        let nav = make_nav(col_idx, true, col_idx);
        left_col = left_col.child(render_menu_row(spec, nav, k, t));
    }

    let mut right_col = col()
        .key("menu-col-app")
        .grow(1.0)
        .min_w(0.0)
        .gap(4.0)
        .child(
            el().px(8.0)
                .pb(6.0)
                .child(text("APP & SERVER").font(k.ty.ui_medium).color(t.muted)),
        );
    for (col_idx, spec) in right_specs.iter().enumerate() {
        let nav = make_nav(left_keys.len() + col_idx, false, col_idx);
        right_col = right_col.child(render_menu_row(spec, nav, k, t));
    }

    let mut scroll_inner = col().w_full().padding(24.0).gap(16.0);

    // Exported Markdown ready-to-copy banner
    if let Some(md) = s.exported_markdown_preview.as_ref() {
        let md_copy = md.clone();
        let line_count = md.lines().count();
        let byte_len = md.len();
        let copy_body = row()
            .key("exported-md-copy")
            .min_h(38.0)
            .px(14.0)
            .py(6.0)
            .items_center()
            .radius(t.r_control)
            .fill(t.brand_fill)
            .child(
                text("Copy Markdown")
                    .font(k.ty.ui_medium)
                    .color(t.brand_fill_ink),
            );
        let copy_btn = sheet_button_tx(
            copy_body,
            "Copy Markdown",
            None,
            k,
            move |st: &mut DesktopState, tx: &mut Tx| {
                tx.copy(md_copy.clone());
                st.app.push_notice("info", "Copied exported Markdown");
            },
        );
        let clear_btn = secondary_btn("exported-md-clear", "Clear", k, t, |st| {
            st.exported_markdown_preview = None;
        });

        scroll_inner = scroll_inner.child(
            row()
                .key("exported-md-banner")
                .w_full()
                .padding(16.0)
                .gap(8.0)
                .items_center()
                .radius(t.r_card)
                .fill(t.ok_soft)
                .border(1.0, t.ok.alpha(0.45))
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(1.0)
                        .child(
                            text("Exported Markdown Ready")
                                .font(k.ty.ui_medium)
                                .color(t.ok)
                                .truncate(),
                        )
                        .child(
                            text(format!("{line_count} lines · {byte_len} bytes"))
                                .font(k.ty.small)
                                .color(t.muted)
                                .truncate(),
                        ),
                )
                .child(copy_btn)
                .child(clear_btn),
        );
    }

    let columns = if left_specs.is_empty() {
        row()
            .key("menu-columns")
            .w_full()
            .gap(16.0)
            .items_start()
            .child(right_col)
    } else {
        row()
            .key("menu-columns")
            .w_full()
            .gap(16.0)
            .items_start()
            .child(left_col)
            .child(el().w(1.0).h_full().fill(t.hair))
            .child(right_col)
    };
    scroll_inner = scroll_inner.child(columns);

    let first_row_key = all_keys.first().cloned();
    let last_row_key = all_keys.last().cloned();
    let mut card = col().w_full().min_h(0.0).child(header).child(
        col()
            .key("session-menu-scroll")
            .w_full()
            .h(700.0)
            .shrink()
            .min_h(0.0)
            .scroll(ScrollSpec::default())
            .child(scroll_inner)
            .pocket_scroll_bar(k),
    );
    if let (Some(first), Some(last)) = (first_row_key, last_row_key) {
        card = card.on_key(move |_st: &mut DesktopState, ev: &KeyEvent, tx: &mut Tx| {
            if ev.mods.alt || ev.mods.ctrl || ev.mods.cmd {
                return false;
            }
            match ev.key {
                Key::Down | Key::Home => {
                    tx.focus(first.clone(), true);
                    tx.scroll_into_view_in("session-menu-scroll", first.clone());
                    true
                }
                Key::Up | Key::End => {
                    tx.focus(last.clone(), true);
                    tx.scroll_into_view_in("session-menu-scroll", last.clone());
                    true
                }
                _ => false,
            }
        });
    }

    push_modal(
        overlays,
        "session-menu",
        920.0,
        800.0,
        false,
        t,
        card,
        close_active_modal,
    );
}

fn sheet_button_tx(
    content: El,
    label: impl Into<String>,
    description: Option<&str>,
    k: &Kit,
    on_press: impl Fn(&mut DesktopState, &mut Tx) + 'static,
) -> El {
    let content = kit_focus_ring(content.cursor(Cursor::Pointer).hit(), k);
    let mut btn = headless::Button::new(content)
        .label(label)
        .press_on_return(true)
        .on_press(on_press);
    if let Some(desc) = description {
        btn = btn.description(desc);
    }
    btn.build()
}

fn attach_row_nav(el: El, nav: RowNav) -> El {
    el.chain_on_key(move |_st: &mut DesktopState, ev: &KeyEvent, tx: &mut Tx| {
        if ev.mods.alt || ev.mods.ctrl || ev.mods.cmd {
            return false;
        }
        match ev.key {
            Key::Down => {
                tx.focus(nav.next.clone(), true);
                tx.scroll_into_view_in("session-menu-scroll", nav.next.clone());
                true
            }
            Key::Up => {
                tx.focus(nav.prev.clone(), true);
                tx.scroll_into_view_in("session-menu-scroll", nav.prev.clone());
                true
            }
            Key::Home => {
                tx.focus(nav.first.clone(), true);
                tx.scroll_into_view_in("session-menu-scroll", nav.first.clone());
                true
            }
            Key::End => {
                tx.focus(nav.last.clone(), true);
                tx.scroll_into_view_in("session-menu-scroll", nav.last.clone());
                true
            }
            Key::Right => {
                if let Some(ref target) = nav.right {
                    tx.focus(target.clone(), true);
                    tx.scroll_into_view_in("session-menu-scroll", target.clone());
                    true
                } else {
                    false
                }
            }
            Key::Left => {
                if let Some(ref target) = nav.left {
                    tx.focus(target.clone(), true);
                    tx.scroll_into_view_in("session-menu-scroll", target.clone());
                    true
                } else {
                    false
                }
            }
            _ => false,
        }
    })
}

fn menu_row_content(label: &str, desc: &str, trailing: El, k: &Kit, t: &PocketTokens) -> El {
    row()
        .w_full()
        .min_w(0.0)
        .px(12.0)
        .py(7.0)
        .gap(8.0)
        .items_center()
        .radius(t.r_row)
        .hover_fill(k.c.hover)
        .press_fill(k.c.pressed)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(text(label).font(k.ty.body_medium).color(t.text).truncate())
                .child(
                    text(desc)
                        .font(k.ty.ui)
                        .color(t.muted)
                        .truncate()
                        .a11y_hidden(),
                ),
        )
        .child(trailing)
}

fn render_menu_row(spec: &MenuRowSpec, nav: RowNav, k: &Kit, t: &PocketTokens) -> El {
    let row_el = match spec {
        MenuRowSpec::Action {
            action_id,
            label,
            desc,
        } => {
            let id = *action_id;
            let content = menu_row_content(
                label,
                desc,
                icons::svg(&icons::CHEVRON_RIGHT, 13.0, t.faint).a11y_hidden(),
                k,
                t,
            )
            .key(spec.key());
            sheet_button(content, label.as_str(), false, k, move |st: &mut DesktopState| {
                st.app.active_modal = None;
                run_parity_or_named_action(st, id);
            })
            .description(desc.as_str())
        }
        MenuRowSpec::CopyLink => {
            let desc = "Other signed-in devices can open it";
            let content = menu_row_content(
                "Copy link",
                desc,
                icons::svg(&icons::CHEVRON_RIGHT, 13.0, t.faint).a11y_hidden(),
                k,
                t,
            )
            .key(spec.key());
            sheet_button_tx(
                content,
                "Copy link",
                Some(desc),
                k,
                |st: &mut DesktopState, tx: &mut Tx| {
                    st.app.active_modal = None;
                    if let Some(url) = st.active_session_link() {
                        tx.copy(url);
                        st.app.push_notice(
                            "info",
                            "Link copied. Other signed-in devices can open it.",
                        );
                    }
                },
            )
        }
        MenuRowSpec::Relay { hint } => {
            let desc = "Discord, Telegram, Slack, Matrix, RSS & HTTP";
            let trailing =
                crate::ui::sheets_relay::render_relay_menu_trailing(hint.as_ref(), k, t);
            let content = menu_row_content("Relay", desc, trailing, k, t).key(spec.key());
            sheet_button(content, "Relay", false, k, |st: &mut DesktopState| {
                st.app.active_modal = None;
                run_parity_or_named_action(st, "relay");
            })
            .description(desc)
        }
        MenuRowSpec::ExtItem(item) => {
            let mut trailing = row().gap(6.0).items_center().a11y_hidden();
            if let Some(hint) = item.hint.as_deref() {
                trailing = trailing.child(badge_pill(hint, t.muted, t.well, k, t));
            }
            trailing = trailing.child(icons::svg(&icons::CHEVRON_RIGHT, 13.0, t.faint));
            let content =
                menu_row_content(&item.label, &item.desc, trailing, k, t).key(spec.key());
            let action = item.action.clone();
            sheet_button(
                content,
                item.label.as_str(),
                false,
                k,
                move |st: &mut DesktopState| {
                    st.app.active_modal = None;
                    run_ext_menu_action(st, &action);
                },
            )
            .description(item.desc.as_str())
        }
        MenuRowSpec::TakeTurns { on, desc } => {
            let on_state = *on;
            let track = row()
                .w(34.0)
                .h(20.0)
                .px(3.0)
                .items_center()
                .justify_start()
                .radius(t.r_round)
                .fill(if on_state { t.brand_fill } else { t.card })
                .border(1.0, if on_state { t.brand_fill } else { t.hair_strong })
                .a11y_hidden()
                .child(if on_state { el().grow(1.0) } else { el() })
                .child(
                    el().size(12.0, 12.0)
                        .radius(t.r_round)
                        .fill(if on_state { t.brand_fill_ink } else { t.muted }),
                );
            let state_pill = el()
                .px(6.0)
                .py(2.0)
                .radius(t.r_pill)
                .fill(if on_state { t.brand_soft } else { t.well })
                .a11y_hidden()
                .child(
                    text(if on_state { "On" } else { "Off" })
                        .font(k.ty.small_medium)
                        .color(if on_state { t.brand } else { t.muted }),
                );
            let trailing = row()
                .gap(6.0)
                .items_center()
                .a11y_hidden()
                .child(state_pill)
                .child(track);
            let content = menu_row_content("Take turns", desc, trailing, k, t).key(spec.key());
            sheet_toggle(
                content,
                "Take turns",
                Some(desc.as_str()),
                on_state,
                k,
                |st: &mut DesktopState| {
                    st.app.active_modal = None;
                    st.run_named_action("toggle-turns");
                },
            )
        }
    };

    attach_row_nav(row_el, nav)
}

/// Whether the active session may start watching a pull request (`web/sheets/menu.js:659-669`).
fn watch_pr_menu_available(s: &DesktopState) -> bool {
    let Some(room) = s.app.active_room() else {
        return false;
    };
    if !can_steer(s) {
        return false;
    }
    if !room.header.kind.is_empty() && room.header.kind != "session" {
        return false;
    }
    if room.header.pip == Some(true) || is_worktree_released(s, room.header.id) {
        return false;
    }
    if room.watch.as_ref().is_some_and(|w| w.status == "watching") {
        return false;
    }
    extension_available(s, "triggers")
}

#[cfg(test)]
mod b223c_tests {
    use pp_protocol::types::{PresencePerson, TurnsState, UserInfo};
    use pp_state::{ActiveModal, AppAction};
    use rune::{A11yAuditRule, Color, Env, Key, KeyEvent, Mods, PaintCommand, Runtime};
    use serde_json::{Value, json};
    use tokio::sync::mpsc;

    use crate::app_state::DesktopState;
    use crate::text_flow::check::assert_no_horizontal_overflow;
    use crate::theme_kit::build_kit_cached_for_state;
    use crate::worker::BackendCommand;

    const VIEW: (f32, f32) = (1280.0, 800.0);
    // Exact a11y_audit() count recorded on unmodified session_menu.rs (evidence/B2-23c/01-before-fix.txt).
    const BASELINE_SESSION_MENU_A11Y_ISSUES: usize = 3;

    fn menu_state(
        role: &str,
        collab: bool,
    ) -> (DesktopState, mpsc::UnboundedReceiver<BackendCommand>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.app.server_url = "https://pocket.example.test".into();
        st.app.connection = pp_state::ConnectionStatus::Connected {
            url: st.app.server_url.clone(),
        };
        st.app.user = UserInfo {
            id: "u-me".into(),
            name: "Me".into(),
            role: role.into(),
            sessions: None,
        };
        st.app.server_meta.extensions = vec![
            "pocket-triggers".into(),
            "pocket-schedules".into(),
            "pocket-memory".into(),
            "pocket-browser".into(),
        ];
        st.app.server_meta.pip = true;
        if collab {
            st.app.server_meta.extra.insert("collab".into(), json!(2));
        } else {
            st.app.server_meta.extra.remove("collab");
        }
        if let Some(cid) = st.app.active_session
            && let Some(room) = st.app.rooms.get_mut(&cid)
        {
            room.watch = None;
            room.header.worktree_released = None;
            room.turns = TurnsState::default();
            room.presence = vec![PresencePerson {
                id: "u-me".into(),
                name: "Me".into(),
                role: role.into(),
                tabs: 1,
                typing: None,
                away: None,
            }];
        }
        st.app.active_modal = Some(ActiveModal::SessionMenu);
        (st, rx)
    }

    fn run(st: DesktopState, viewport: (f32, f32)) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(st, crate::ui::render_root, viewport, Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }
        rt
    }

    fn key_press(rt: &mut Runtime<DesktopState>, key: Key, clock: &mut f64) {
        rt.key(KeyEvent {
            key,
            mods: Mods::NONE,
        });
        *clock += 0.05;
        rt.frame(*clock);
    }

    fn has_key(rt: &Runtime<DesktopState>, key: &str) -> bool {
        rt.elements()
            .into_iter()
            .any(|e| !e.exiting && e.key.as_deref() == Some(key))
    }

    fn find_el(rt: &Runtime<DesktopState>, key: &str) -> rune::ElementInfo {
        rt.elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("expected element with key `{key}`"))
    }

    fn drain_cmds(rx: &mut mpsc::UnboundedReceiver<BackendCommand>) -> Vec<BackendCommand> {
        let mut out = Vec::new();
        while let Ok(cmd) = rx.try_recv() {
            out.push(cmd);
        }
        out
    }

    fn color_close(a: Color, b: Color) -> bool {
        (a.r - b.r).abs() < 1e-3
            && (a.g - b.g).abs() < 1e-3
            && (a.b - b.b).abs() < 1e-3
            && (a.a - b.a).abs() < 1e-3
    }

    fn has_kit_focus_ring(
        rt: &mut Runtime<DesktopState>,
        clock: f64,
        ring_color: Color,
    ) -> bool {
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

    fn find_a11y_node<'a>(node: &'a Value, key: &str) -> Option<&'a Value> {
        if node.get("key").and_then(Value::as_str) == Some(key) {
            return Some(node);
        }
        node.get("children")
            .and_then(Value::as_array)
            .and_then(|kids| kids.iter().find_map(|c| find_a11y_node(c, key)))
    }

    #[test]
    fn b223c_x159_every_menu_row_has_button_role_name_and_focus() {
        let (mut st, _rx) = menu_state("owner", true);
        st.exported_markdown_preview = Some("# Transcript\nHello".into());
        let rt = run(st, VIEW);

        let rows: Vec<_> = rt
            .elements()
            .into_iter()
            .filter(|e| {
                !e.exiting
                    && e.key
                        .as_deref()
                        .is_some_and(|k| k.starts_with("smenu-act-"))
            })
            .collect();
        assert!(
            rows.len() >= 15,
            "expected at least 15 session menu rows, got {}",
            rows.len()
        );

        let a11y_tree: Value = serde_json::from_str(&rt.accessibility_json().to_string())
            .expect("valid accessibility json");

        for row_el in &rows {
            let key = row_el.key.as_deref().unwrap_or("<none>");
            assert!(row_el.rect[3] >= 44.0, "menu row {key} is too short");
            assert_eq!(
                row_el.role, "button",
                "X-159: menu row `{key}` must have role=\"button\", got {:?}",
                row_el.role
            );
            let name = row_el
                .accessible_name
                .clone()
                .or(row_el.label.clone())
                .unwrap_or_default();
            assert!(
                !name.trim().is_empty(),
                "X-159: menu row `{key}` must have a non-empty accessible name"
            );
            assert!(
                row_el.focusable,
                "X-159: menu row `{key}` must be keyboard focusable"
            );
            let a11y_node = find_a11y_node(&a11y_tree, key)
                .unwrap_or_else(|| panic!("X-159: menu row `{key}` missing from a11y tree"));
            assert_eq!(a11y_node["role"], "button");
        }

        // Header close button and exported-markdown banner controls must also be accessible buttons.
        for key in ["session-menu-close", "exported-md-copy", "exported-md-clear"] {
            let btn = find_el(&rt, key);
            assert_eq!(btn.role, "button", "X-159: `{key}` must have role button");
            assert!(btn.focusable, "X-159: `{key}` must be focusable");
            let name = btn
                .accessible_name
                .clone()
                .or(btn.label.clone())
                .unwrap_or_default();
            assert!(!name.trim().is_empty(), "X-159: `{key}` must have a name");
        }

        assert!(
            rt.duplicate_keys().is_empty(),
            "session menu duplicate keys: {:?}",
            rt.duplicate_keys()
        );
        assert_no_horizontal_overflow(&rt, "session-menu-panel", "session menu (1280x800)");

        // Narrow viewport and no-session (Home) state must also stay overflow-free with valid buttons.
        let (st_narrow, _rx_narrow) = menu_state("owner", true);
        let rt_narrow = run(st_narrow, (760.0, 620.0));
        assert_no_horizontal_overflow(&rt_narrow, "session-menu-panel", "session menu (760x620)");
        let panel = find_el(&rt_narrow, "session-menu-panel").rect;
        let left = find_el(&rt_narrow, "menu-col-session").rect;
        let right = find_el(&rt_narrow, "menu-col-app").rect;
        assert!(left[0] - panel[0] >= 24.0);
        assert!(right[0] - left[0] - left[2] >= 16.0);
        assert!(panel[0] + panel[2] - right[0] - right[2] >= 24.0);

        let (mut st_home, _rx_home) = menu_state("owner", true);
        st_home.app.active_session = None;
        let rt_home = run(st_home, VIEW);
        assert!(
            !has_key(&rt_home, "menu-col-session"),
            "session column must be hidden when no session is open"
        );
        assert!(has_key(&rt_home, "smenu-act-appearance"));
        assert_no_horizontal_overflow(&rt_home, "session-menu-panel", "session menu (no session)");
    }

    #[test]
    fn b223c_x159_return_on_focused_row_runs_it() {
        let (st, _rx) = menu_state("owner", true);
        let focus_ring_color = build_kit_cached_for_state(&st).c.border_focus;
        let mut rt = run(st, VIEW);
        let mut clock = 2.0;

        let mut reached = false;
        for _ in 0..50 {
            key_press(&mut rt, Key::Tab, &mut clock);
            if rt.presented_focus_key() == Some("smenu-act-find") {
                reached = true;
                break;
            }
        }
        assert!(
            reached,
            "X-159: Tab must reach `smenu-act-find`; final focus = {:?}",
            rt.presented_focus_key()
        );
        assert!(
            has_kit_focus_ring(&mut rt, clock, focus_ring_color),
            "X-159: focused menu row must paint the kit focus ring"
        );

        key_press(&mut rt, Key::Enter, &mut clock);
        assert_eq!(
            rt.state.app.active_modal, None,
            "X-159: Return on focused menu row must close the menu"
        );
        assert_eq!(
            rt.state.overlay,
            Some(crate::app_state::Overlay::Find),
            "X-159: Return on focused `Find` row must open Find overlay"
        );

        // Space must also activate a focused menu row (Appearance).
        rt.update(|s, _| {
            s.overlay = None;
            s.app.active_modal = Some(ActiveModal::SessionMenu);
        });
        clock += 0.5;
        rt.frame(clock);
        let mut reached_app = false;
        for _ in 0..60 {
            key_press(&mut rt, Key::Tab, &mut clock);
            if rt.presented_focus_key() == Some("smenu-act-appearance") {
                reached_app = true;
                break;
            }
        }
        assert!(reached_app, "X-159: Tab must reach `smenu-act-appearance`");
        key_press(&mut rt, Key::Text(" ".into()), &mut clock);
        assert_eq!(
            rt.state.app.active_modal,
            Some(ActiveModal::Appearance),
            "X-159: Space on focused Appearance row must open Appearance modal"
        );
    }

    #[test]
    fn b223c_x159_arrow_keys_navigate_and_escape_restores_focus() {
        let (mut st, _rx) = menu_state("owner", true);
        st.app.active_modal = None;
        let mut rt = run(st, VIEW);
        let mut clock = 2.0;

        // Check topbar menu button focusability and open from a focused opener.
        let opener_key = rt
            .elements()
            .into_iter()
            .find(|e| {
                !e.exiting
                    && e.key.as_deref() == Some("topbar-menu-101")
                    && e.focusable
            })
            .and_then(|e| e.key)
            .or_else(|| {
                rt.elements()
                    .into_iter()
                    .find(|e| !e.exiting && e.focusable && e.key.is_some())
                    .and_then(|e| e.key)
            })
            .expect("expected a focusable opener element");

        rt.update(|_, tx| tx.focus(opener_key.clone(), true));
        clock += 0.05;
        rt.frame(clock);
        assert_eq!(rt.presented_focus_key(), Some(opener_key.as_str()));

        // Open Session Menu.
        rt.update(|s, _| s.run_named_action("session-menu"));
        clock += 0.25;
        rt.frame(clock);
        assert_eq!(rt.state.app.active_modal, Some(ActiveModal::SessionMenu));

        // Collect visible row keys in left-then-right order.
        let row_keys: Vec<String> = rt
            .elements()
            .into_iter()
            .filter_map(|e| {
                if !e.exiting
                    && e.key
                        .as_deref()
                        .is_some_and(|k| k.starts_with("smenu-act-"))
                {
                    e.key
                } else {
                    None
                }
            })
            .collect();
        assert!(row_keys.len() >= 4, "need multiple menu rows to test arrows");

        // Focus first row, then ArrowDown -> row 1 -> ArrowDown -> row 2 -> ArrowUp -> row 1.
        rt.update(|_, tx| tx.focus(row_keys[0].clone(), true));
        clock += 0.05;
        rt.frame(clock);
        assert_eq!(rt.presented_focus_key(), Some(row_keys[0].as_str()));

        key_press(&mut rt, Key::Down, &mut clock);
        assert_eq!(
            rt.presented_focus_key(),
            Some(row_keys[1].as_str()),
            "X-159: Down arrow must move focus to next menu row"
        );

        key_press(&mut rt, Key::Down, &mut clock);
        assert_eq!(
            rt.presented_focus_key(),
            Some(row_keys[2].as_str()),
            "X-159: second Down arrow must move focus to row 2"
        );

        key_press(&mut rt, Key::Up, &mut clock);
        assert_eq!(
            rt.presented_focus_key(),
            Some(row_keys[1].as_str()),
            "X-159: Up arrow must move focus back to row 1"
        );

        key_press(&mut rt, Key::End, &mut clock);
        assert_eq!(
            rt.presented_focus_key(),
            row_keys.last().map(String::as_str),
            "X-159: End must jump focus to last menu row"
        );

        key_press(&mut rt, Key::Home, &mut clock);
        assert_eq!(
            rt.presented_focus_key(),
            Some(row_keys[0].as_str()),
            "X-159: Home must jump focus to first menu row"
        );

        // Right arrow moves from left column into right column; Left moves back.
        key_press(&mut rt, Key::Right, &mut clock);
        assert_eq!(
            rt.presented_focus_key(),
            Some("smenu-act-subagents-board"),
            "X-159: Right arrow from first session row must focus first app row"
        );
        key_press(&mut rt, Key::Left, &mut clock);
        assert_eq!(
            rt.presented_focus_key(),
            Some(row_keys[0].as_str()),
            "X-159: Left arrow from first app row must focus first session row"
        );

        // Down arrow from header Close button enters first menu row.
        rt.update(|_, tx| tx.focus("session-menu-close", true));
        clock += 0.05;
        rt.frame(clock);
        key_press(&mut rt, Key::Down, &mut clock);
        assert_eq!(
            rt.presented_focus_key(),
            Some(row_keys[0].as_str()),
            "X-159: Down arrow from header close button must focus first menu row"
        );

        // Esc closes the menu and restores focus to the opener.
        key_press(&mut rt, Key::Escape, &mut clock);
        clock += 0.1;
        rt.frame(clock);
        assert_eq!(
            rt.state.app.active_modal, None,
            "X-159: Escape must close the session menu"
        );
        assert_eq!(
            rt.presented_focus_key(),
            Some(opener_key.as_str()),
            "X-159: Escape must return focus to the opener `{opener_key}`"
        );
    }

    #[test]
    fn layout_slots_places_match_tools_and_menu_and_keep_access_checks() {
        for viewport in [(860.0, 620.0), (1440.0, 900.0)] {
            let (mut st, _rx) = menu_state("owner", true);
            st.app.rail_dest = pp_state::RailDestination::Tools;
            st.app.sidebar_folded = false;
            st.app.places_layout.order = vec!["core:find".into(), "core:files".into()];
            st.app.places_layout.hidden.insert("core:changes".into());
            let mut rt = run(st, viewport);
            for (find, files, changes) in [
                ("tool-find", "tool-files", "tool-changes"),
                (
                    "smenu-act-find",
                    "smenu-act-toggle-files",
                    "smenu-act-toggle-changes",
                ),
            ] {
                assert!(find_el(&rt, find).rect[1] < find_el(&rt, files).rect[1]);
                assert!(!has_key(&rt, changes));
            }
            assert_no_horizontal_overflow(&rt, "sidebar-tools-page", "custom Places");
            assert_no_horizontal_overflow(&rt, "session-menu-panel", "custom Places");
            rt.update(|st, _| {
                st.app.places_layout = Default::default();
                st.app.user.role = "viewer".into();
            });
            rt.frame(2.0);
            rt.frame(2.5);
            assert!(!has_key(&rt, "smenu-act-toggle-files"));
            assert!(!has_key(&rt, "tool-files"));
            assert!(has_key(&rt, "smenu-act-find"));
        }
    }

    #[test]
    fn b223c_x07_viewer_does_not_see_providers() {
        // 1. Viewer: must NOT see owner-only or steer-only rows, MUST see viewer-allowed rows.
        let (st_viewer, _rx) = menu_state("viewer", true);
        let rt_viewer = run(st_viewer, VIEW);
        for hidden in [
            "smenu-act-providers",
            "smenu-act-settings",
            "smenu-act-cleanup",
            "smenu-act-updates",
            "smenu-act-pi-sessions",
            "smenu-act-trust",
            "smenu-act-agy-runs",
            "smenu-act-hooks",
            "smenu-act-watch-pr",
            "smenu-act-toggle-turns",
            "smenu-act-fork",
            "smenu-act-compact",
            "smenu-act-compact-custom",
            "smenu-act-reset-handoff",
            "smenu-act-session-instructions",
            "smenu-act-edit-tags",
            "smenu-act-ask-someone",
            "smenu-act-worktree-info",
            "smenu-act-history-search",
        ] {
            assert!(
                !has_key(&rt_viewer, hidden),
                "X-07: viewer must NOT see `{hidden}`"
            );
        }
        for visible in [
            "smenu-act-copy-link",
            "smenu-act-find",
            "smenu-act-export-markdown",
            "smenu-act-appearance",
            "smenu-act-shortcuts",
            "smenu-act-usage-spend",
            "smenu-act-extensions",
            "smenu-act-artifacts",
            "smenu-act-people-manage",
            "smenu-act-connect",
        ] {
            assert!(
                has_key(&rt_viewer, visible),
                "X-07: viewer must still see `{visible}`"
            );
        }

        // 2. Non-owner collaborator (editor): sees steer rows, NOT owner-only rows.
        let (st_editor, _rx2) = menu_state("editor", true);
        let rt_editor = run(st_editor, VIEW);
        for hidden in [
            "smenu-act-providers",
            "smenu-act-settings",
            "smenu-act-cleanup",
            "smenu-act-updates",
            "smenu-act-pi-sessions",
            "smenu-act-trust",
            "smenu-act-agy-runs",
        ] {
            assert!(
                !has_key(&rt_editor, hidden),
                "X-07: editor (non-owner) must NOT see `{hidden}`"
            );
        }
        for visible in [
            "smenu-act-compact",
            "smenu-act-fork",
            "smenu-act-hooks",
            "smenu-act-watch-pr",
            "smenu-act-toggle-turns",
            "smenu-act-edit-tags",
            "smenu-act-ask-someone",
        ] {
            assert!(
                has_key(&rt_editor, visible),
                "X-07: editor must see `{visible}`"
            );
        }

        // 3. Owner sees owner-only rows.
        let (st_owner, _rx3) = menu_state("owner", true);
        let rt_owner = run(st_owner, VIEW);
        for visible in [
            "smenu-act-providers",
            "smenu-act-settings",
            "smenu-act-trust",
            "smenu-act-pi-sessions",
            "smenu-act-cleanup",
            "smenu-act-updates",
            "smenu-act-agy-runs",
        ] {
            assert!(
                has_key(&rt_owner, visible),
                "X-07: owner must see `{visible}`"
            );
        }

        // 4. Scoped collaborator cannot fork sessions.
        let (mut st_scoped, _rx4) = menu_state("editor", true);
        st_scoped.app.user.sessions = Some(vec![101]);
        let rt_scoped = run(st_scoped, VIEW);
        assert!(
            !has_key(&rt_scoped, "smenu-act-fork"),
            "X-07: scoped collaborator must NOT see `smenu-act-fork`"
        );

        // 5. Non-driver collaborator while another online driver holds take-turns cannot steer context or toggle turns.
        let (mut st_waiting, _rx5) = menu_state("editor", true);
        if let Some(room) = st_waiting.app.rooms.get_mut(&101) {
            room.turns = TurnsState {
                on: true,
                driver: Some("u-driver".into()),
                asks: vec![],
            };
            room.presence.push(PresencePerson {
                id: "u-driver".into(),
                name: "Driver".into(),
                role: "editor".into(),
                tabs: 1,
                typing: None,
                away: None,
            });
        }
        let rt_waiting = run(st_waiting, VIEW);
        for hidden in [
            "smenu-act-compact",
            "smenu-act-compact-custom",
            "smenu-act-reset-handoff",
            "smenu-act-session-instructions",
            "smenu-act-toggle-turns",
        ] {
            assert!(
                !has_key(&rt_waiting, hidden),
                "X-07: non-driver while turns active must NOT see `{hidden}`"
            );
        }

        // 6. Extension-gated and PiP rows hide when their extension / feature is off.
        let (mut st_min_ext, _rx6) = menu_state("owner", true);
        st_min_ext.app.server_meta.extensions = vec!["pocket-goals".into()];
        st_min_ext.app.server_meta.pip = false;
        if let Some(room) = st_min_ext.app.rooms.get_mut(&101) {
            room.browser = None;
        }
        let rt_min_ext = run(st_min_ext, VIEW);
        for hidden in [
            "smenu-act-memory",
            "smenu-act-schedules",
            "smenu-act-toggle-browser",
            "smenu-act-hooks",
            "smenu-act-watch-pr",
            "smenu-act-toggle-pip",
        ] {
            assert!(
                !has_key(&rt_min_ext, hidden),
                "X-07: disabled extension/feature must hide `{hidden}`"
            );
        }
    }

    #[test]
    fn b223c_p164_take_turns_toggle_row_state_and_dispatch() {
        let (st, mut rx) = menu_state("owner", true);
        let mut rt = run(st, VIEW);
        drain_cmds(&mut rx);

        // Off state initially.
        let row_off = find_el(&rt, "smenu-act-toggle-turns");
        assert_eq!(row_off.role, "button");
        assert!(row_off.focusable);
        let name = row_off
            .accessible_name
            .clone()
            .or(row_off.label.clone())
            .unwrap_or_default();
        assert_eq!(name, "Take turns");
        let a11y_off: Value = serde_json::from_str(&rt.accessibility_json().to_string())
            .expect("valid accessibility json");
        let node_off = find_a11y_node(&a11y_off, "smenu-act-toggle-turns")
            .expect("Take turns row in a11y tree");
        assert!(
            !node_off["states"]
                .as_array()
                .is_some_and(|s| s.iter().any(|v| v.as_str() == Some("checked"))),
            "P-164: Take turns must not report checked/pressed when turns are off, got {node_off}"
        );

        // Activate via Return -> turns on.
        let mut clock = 2.0;
        rt.update(|_, tx| tx.focus("smenu-act-toggle-turns", true));
        clock += 0.05;
        rt.frame(clock);
        key_press(&mut rt, Key::Enter, &mut clock);
        assert_eq!(rt.state.app.active_modal, None);
        let cmds_on = drain_cmds(&mut rx);
        assert!(
            cmds_on.iter().any(|c| matches!(
                c,
                BackendCommand::App(AppAction::TurnsAction { id: 101, action }) if action == "on"
            )),
            "P-164: activating Take turns when off must dispatch TurnsAction(on), got {cmds_on:?}"
        );

        // Now mark turns on and reopen menu -> reports checked/on and Space turns it off.
        rt.update(|s, _| {
            if let Some(room) = s.app.rooms.get_mut(&101) {
                room.turns = TurnsState {
                    on: true,
                    driver: Some("u-me".into()),
                    asks: vec![],
                };
            }
            s.app.active_modal = Some(ActiveModal::SessionMenu);
        });
        clock += 0.25;
        rt.frame(clock);
        let a11y_on: Value = serde_json::from_str(&rt.accessibility_json().to_string())
            .expect("valid accessibility json");
        let node_on = find_a11y_node(&a11y_on, "smenu-act-toggle-turns")
            .expect("Take turns row in a11y tree when on");
        assert!(
            node_on["states"]
                .as_array()
                .is_some_and(|s| s.iter().any(|v| v.as_str() == Some("checked"))),
            "P-164: Take turns must report checked/pressed when turns are on, got {node_on}"
        );

        rt.update(|_, tx| tx.focus("smenu-act-toggle-turns", true));
        clock += 0.05;
        rt.frame(clock);
        key_press(&mut rt, Key::Text(" ".into()), &mut clock);
        assert_eq!(rt.state.app.active_modal, None);
        let cmds_off = drain_cmds(&mut rx);
        assert!(
            cmds_off.iter().any(|c| matches!(
                c,
                BackendCommand::App(AppAction::TurnsAction { id: 101, action }) if action == "off"
            )),
            "P-164: activating Take turns when on must dispatch TurnsAction(off), got {cmds_off:?}"
        );

        // Hidden outside collaboration mode.
        let (st_solo, _rx_solo) = menu_state("owner", false);
        let rt_solo = run(st_solo, VIEW);
        assert!(
            !has_key(&rt_solo, "smenu-act-toggle-turns"),
            "P-164: Take turns must be hidden outside collaboration mode"
        );
    }

    #[test]
    fn b223c_copy_link_row_copies_session_url_and_notifies() {
        let (st, _rx) = menu_state("viewer", true);
        let mut rt = run(st, VIEW);

        let row_el = find_el(&rt, "smenu-act-copy-link");
        assert_eq!(row_el.role, "button");
        assert!(row_el.focusable);
        let name = row_el
            .accessible_name
            .clone()
            .or(row_el.label.clone())
            .unwrap_or_default();
        assert_eq!(name, "Copy link");

        let mut clock = 2.0;
        rt.update(|_, tx| tx.focus("smenu-act-copy-link", true));
        clock += 0.05;
        rt.frame(clock);
        key_press(&mut rt, Key::Enter, &mut clock);
        assert_eq!(rt.state.app.active_modal, None);
        assert!(
            rt.state
                .app
                .notices
                .iter()
                .any(|n| n.message.contains("Link copied")),
            "Copy link must push Link copied notice, got {:?}",
            rt.state.app.notices
        );
    }

    #[test]
    fn b223c_x159_session_menu_a11y_audit_count_drops() {
        let (mut st, _rx) = menu_state("owner", true);
        st.exported_markdown_preview = Some("# Exported\nLine 2".into());
        let rt = run(st, VIEW);
        let issues = rt.a11y_audit();
        assert!(
            issues.len() < BASELINE_SESSION_MENU_A11Y_ISSUES,
            "X-159: session menu a11y issue count must go down ({} vs baseline {BASELINE_SESSION_MENU_A11Y_ISSUES}): {issues:#?}",
            issues.len()
        );
        assert!(
            issues.is_empty(),
            "X-159: session menu must have zero a11y audit issues: {issues:#?}"
        );
        let bad: Vec<_> = issues
            .iter()
            .filter(|i| {
                matches!(
                    i.rule,
                    A11yAuditRule::UnnamedControl
                        | A11yAuditRule::FocusRoleMismatch
                        | A11yAuditRule::LabelInNameMismatch
                )
            })
            .collect();
        assert!(
            bad.is_empty(),
            "X-159: session menu must have zero UnnamedControl/FocusRoleMismatch/LabelInNameMismatch issues (total={}): {bad:#?}",
            issues.len()
        );
    }
    #[test]
    fn p229_antigravity_defaults_row_shows_for_owner_in_app_menu() {
        let (st, _rx) = menu_state("owner", true);
        let rt = run(st, VIEW);
        assert!(
            has_key(&rt, "smenu-act-agy-defaults"),
            "P-229: owner app menu must list Antigravity defaults"
        );
    }

}

