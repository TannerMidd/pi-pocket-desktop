use rune::{Cursor, El, ScrollSpec, Tx, col, el, row, text};
use rune_kit::{Kit, ScrollBar};

use crate::app_state::DesktopState;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;

use super::widgets::{push_modal, modal_header_with_icon, close_active_modal, secondary_button};
use super::run_parity_or_named_action;

// ---------------------------------------------------------------------------
// Session & App Menu Modal (2-Column Scrollable Parity Menu)
// ---------------------------------------------------------------------------

pub(super) fn push_session_menu(overlays: &mut Vec<El>, s: &DesktopState, k: &Kit, t: &PocketTokens) {
    let has_session = s.app.active_session.is_some();
    let subtitle = s
        .app
        .active_room()
        .map(|r| r.display_title().to_string())
        .unwrap_or_else(|| s.app.server_url.clone());

    let header = modal_header_with_icon(&icons::MENU, "Menu", Some(&subtitle), k, t, close_active_modal);

    let find_label = format!("Find in session ({})", icons::mod_chord("F"));
    let history_label = format!("Prompt History ({})", icons::mod_chord("R"));
    let session_items: &[(&str, &str, &str)] = &[
        (
            "design",
            "Design Studio",
            "HTML designs, comments, tweaks & design system",
        ),
        ("find", &find_label, "Search transcript & history"),
        (
            "export-markdown",
            "Export Markdown",
            "Export conversation transcript as .md",
        ),
        ("edit-tags", "Edit Session Tags", "Add or remove session tags"),
        ("agy-runs", "Antigravity Runs", "Inspect & steer Antigravity runs"),
        (
            "ask-someone",
            "Questions for Others",
            "Share questions & feed answers to Pi",
        ),
        ("worktree-info", "Worktree Info", "Git worktree branch & preview"),
        ("trust", "Project Trust", "Workspace skills & settings trust"),
        (
            "history-search",
            &history_label,
            "Search & insert past prompts",
        ),
        (
            "compact",
            "Compact context",
            "Summarize conversation history",
        ),
        (
            "compact-custom",
            "Compact w/ instructions",
            "Focus what compaction keeps",
        ),
        (
            "reset-handoff",
            "New context",
            "Start fresh with optional handoff note",
        ),
        (
            "session-instructions",
            "Session instructions",
            "Edit per-session system guidance",
        ),
        ("memory", "Memory", "Lessons & pending approvals"),
        ("schedules", "Schedules", "Automated recurring prompts"),
        (
            "background",
            "Background jobs",
            "Monitor and stop shell tasks",
        ),
        (
            "toggle-browser",
            "Browser panel",
            "Live server browser & console",
        ),
        ("toggle-pip", "PiP assistant", "Meta-assistant side panel"),
        ("fork", "Fork session", "Branch conversation from here"),
    ];

    let app_items: &[(&str, &str, &str)] = &[
        (
            "subagents-board",
            "Subagents Board",
            "Live subagent workers & statuses",
        ),
        (
            "running-board",
            "Running Board",
            "All active runs, tasks & schedules",
        ),
        (
            "people-manage",
            "People & Invites",
            "Collaborators, roles & join links",
        ),
        (
            "filter-tags",
            "Filter by Tags",
            "Filter sidebar sessions by shared tags",
        ),
        (
            "cleanup",
            "Clean up Archived Sessions",
            "Reclaim disk space & stale worktrees",
        ),
        (
            "updates",
            "Update Pi Pocket",
            "Check version, notes & restart server",
        ),
        (
            "settings",
            "Server Settings & Auto-Compact",
            "Thresholds, defaults & workspace",
        ),
        (
            "extensions",
            "Extensions & Gallery",
            "Install, configure & reload modules",
        ),
        (
            "providers",
            "Providers & Models",
            "API keys, OAuth & custom endpoints",
        ),
        (
            "usage-spend",
            "Usage & Spend",
            "Rate windows, quotas & budgets",
        ),
        (
            "artifacts",
            "All Artifacts",
            "Browse HTML, Markdown & SVG outputs",
        ),
        ("hooks", "Hooks & Watches", "Webhooks & repository triggers"),
        (
            "pi-sessions",
            "Import Pi CLI Session",
            "Continue a local terminal session",
        ),
        (
            "appearance",
            "Appearance",
            "Omarchy theme, palettes & layout",
        ),
        (
            "shortcuts",
            "Keyboard Shortcuts",
            "Quick navigation & composer keys",
        ),
        (
            "connect",
            "Server Connection",
            "Switch server URL or auth token",
        ),
    ];

    let mut left_col = col()
        .key("menu-col-session")
        .grow(1.0)
        .min_w(0.0)
        .gap(4.0)
        .child(
            el().px(8.0)
                .pb(4.0)
                .child(text("THIS SESSION").font(k.ty.small_medium).color(t.muted)),
        );
    let show_watch_pr = watch_pr_menu_available(s);
    for &(action_id, label, desc) in session_items {
        left_col = left_col.child(session_menu_row(action_id, label, desc, has_session, k, t));
        if action_id == "schedules" && show_watch_pr {
            left_col = left_col.child(watch_pr_menu_row(k, t));
        }
    }

    let mut right_col = col()
        .key("menu-col-app")
        .grow(1.0)
        .min_w(0.0)
        .gap(4.0)
        .child(
            el().px(8.0)
                .pb(4.0)
                .child(text("APP & SERVER").font(k.ty.small_medium).color(t.muted)),
        );
    for &(action_id, label, desc) in app_items {
        right_col = right_col.child(session_menu_row(action_id, label, desc, true, k, t));
    }

    let mut scroll_inner = col().w_full().padding(14.0).gap(12.0);

    // Exported Markdown ready-to-copy banner
    if let Some(md) = s.exported_markdown_preview.as_ref() {
        let md_copy = md.clone();
        let line_count = md.lines().count();
        let byte_len = md.len();
        scroll_inner = scroll_inner.child(
            row()
                .key("exported-md-banner")
                .w_full()
                .padding(10.0)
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
                                .font(k.ty.small_medium)
                                .color(t.ok),
                        )
                        .child(
                            text(format!("{line_count} lines · {byte_len} bytes"))
                                .font(k.ty.small)
                                .color(t.muted),
                        ),
                )
                .child(
                    row()
                        .key("exported-md-copy")
                        .px(10.0)
                        .py(5.0)
                        .radius(t.r_control)
                        .fill(t.brand_fill)
                        .cursor(Cursor::Pointer)
                        .hit()
                        .on_press(move |st: &mut DesktopState, tx: &mut Tx| {
                            tx.copy(md_copy.clone());
                            st.app.push_notice("info", "Copied exported Markdown");
                        })
                        .child(
                            text("Copy Markdown")
                                .font(k.ty.small_medium)
                                .color(t.brand_fill_ink),
                        ),
                )
                .child(secondary_button("Clear", k, t, |st| {
                    st.exported_markdown_preview = None;
                })),
        );
    }

    scroll_inner = scroll_inner.child(
        row()
            .key("menu-columns")
            .w_full()
            .gap(12.0)
            .items_start()
            .child(left_col)
            .child(el().w(1.0).h_full().fill(t.hair))
            .child(right_col),
    );

    let card = col().w_full().min_h(0.0).child(header).child(
        col()
            .key("session-menu-scroll")
            .w_full()
            .h(490.0)
            .shrink()
            .min_h(0.0)
            .scroll(ScrollSpec::default())
            .child(scroll_inner)
            .scroll_bar(k),
    );

    push_modal(
        overlays,
        "session-menu",
        720.0,
        620.0,
        false,
        t,
        card,
        close_active_modal,
    );
}

fn session_menu_row(
    action_id: &'static str,
    label: &str,
    desc: &str,
    enabled: bool,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let mut row_el = row()
        .key(format!("smenu-act-{action_id}"))
        .w_full()
        .px(10.0)
        .py(7.0)
        .gap(8.0)
        .items_center()
        .radius(t.r_row)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(1.0)
                .child(
                    text(label)
                        .font(k.ty.ui_medium)
                        .color(if enabled { t.text } else { t.faint })
                        .truncate(),
                )
                .child(
                    text(desc)
                        .font(k.ty.small)
                        .color(if enabled { t.muted } else { t.faint })
                        .truncate(),
                ),
        )
        .child(icons::svg(
            &icons::CHEVRON_RIGHT,
            13.0,
            if enabled { t.faint } else { t.hair_strong },
        ));

    if enabled {
        row_el = row_el
            .hover_fill(k.c.hover)
            .cursor(Cursor::Pointer)
            .hit()
            .on_press(move |st: &mut DesktopState| {
                st.app.active_modal = None;
                run_parity_or_named_action(st, action_id);
            });
    }

    row_el
}

/// Whether the active session may start watching a pull request (`web/sheets/menu.js:659-669`).
fn watch_pr_menu_available(s: &DesktopState) -> bool {
    let Some(room) = s.app.active_room() else {
        return false;
    };
    if !crate::ui::boards::can_steer(s) {
        return false;
    }
    if !room.header.kind.is_empty() && room.header.kind != "session" {
        return false;
    }
    if room.header.pip == Some(true) || room.header.worktree_released.is_some() {
        return false;
    }
    if room.watch.as_ref().is_some_and(|w| w.status == "watching") {
        return false;
    }
    s.app.server_meta.extensions.is_empty()
        || crate::app_state::has_extension_named(&s.app.server_meta.extensions, "triggers")
}

fn watch_pr_menu_row(k: &Kit, t: &PocketTokens) -> El {
    let content = row()
        .w_full()
        .px(10.0)
        .py(7.0)
        .gap(8.0)
        .items_center()
        .radius(t.r_row)
        .hover_fill(k.c.hover)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(1.0)
                .child(
                    text("Watch pull request")
                        .font(k.ty.ui_medium)
                        .color(t.text)
                        .truncate(),
                )
                .child(
                    text("Fix CI, answer reviews")
                        .font(k.ty.small)
                        .color(t.muted)
                        .truncate(),
                ),
        )
        .child(icons::svg(&icons::CHEVRON_RIGHT, 13.0, t.faint));

    crate::ui::sheets_settings::widgets::sheet_button(
        content,
        "Watch pull request",
        false,
        k,
        |st: &mut DesktopState| {
            st.app.active_modal = None;
            run_parity_or_named_action(st, "watch-pr");
        },
    )
    .key("smenu-act-watch-pr")
}

