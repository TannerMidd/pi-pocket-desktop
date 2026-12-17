#[path = "overlays_parity.rs"]
mod overlays_parity;

use pp_protocol::types::{ModelRef, ModelSummary};
use pp_state::{
    ActiveModal, AppAction, ColumnWidth, ConnectionStatus, Density, LauncherItem,
    LauncherItemKind, PALETTES, Palette, PaletteDef, ThemeLook, ThinkingMode, palette_at,
    query_launcher,
};
use rune::{Color, Cursor, El, Key, KeyEvent, ScrollSpec, TextEdit, Tx, col, el, row, text};
use rune_kit::{Kit, ScrollBar, TextInput};

use crate::app_state::{DesktopState, Overlay, WorkspaceBoard};
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketTokens, color_u32};
use crate::ui::icons;
use crate::worker::BackendCommand;

fn localize_shortcut(raw: &str) -> String {
    if let Some(rest) = raw.strip_prefix("Mod+") {
        icons::mod_chord(rest)
    } else if let Some(rest) = raw.strip_prefix('⌘') {
        icons::mod_chord(rest)
    } else if raw.contains("Mod+") || raw.contains('⌘') || raw.contains("Ctrl+") {
        raw.replace("Mod+", icons::MOD_KEY)
            .replace('⌘', icons::MOD_KEY)
            .replace("Ctrl+", "Ctrl ")
    } else {
        raw.to_string()
    }
}

const THINKING_LEVELS: &[&str] = &["off", "minimal", "low", "medium", "high", "xhigh"];
const KEY_NEW_FOLDER: &str = "__overlay__:new_folder";

/// Extra parity actions exposed in both the `Mod+K` Launcher and Session Menu.
struct ParityActionSpec {
    id: &'static str,
    title: &'static str,
    subtitle: &'static str,
    badge: &'static str,
}

const PARITY_LAUNCHER_ACTIONS: &[ParityActionSpec] = &[
    ParityActionSpec {
        id: "design",
        title: "Design Studio",
        subtitle: "Open interactive HTML designs, versions, comments, tweaks & design system",
        badge: "Design",
    },
    ParityActionSpec {
        id: "find",
        title: "Find in session (Mod+F)",
        subtitle: "Search messages, tool calls, shell output, and history in this session",
        badge: "Mod+F",
    },
    ParityActionSpec {
        id: "export-markdown",
        title: "Export Markdown",
        subtitle: "Export the active session transcript as Markdown",
        badge: "Export",
    },
    ParityActionSpec {
        id: "subagents-board",
        title: "Subagents Board",
        subtitle: "Monitor and steer active child subagent sessions",
        badge: "Board",
    },
    ParityActionSpec {
        id: "running-board",
        title: "Running Board",
        subtitle: "Inspect all currently running sessions, tasks, and schedules",
        badge: "Board",
    },
    ParityActionSpec {
        id: "people-manage",
        title: "People & Invites",
        subtitle: "Manage collaborator roles, access scopes, and invite links",
        badge: "People",
    },
    ParityActionSpec {
        id: "invite",
        title: "Create Invite Link",
        subtitle: "Generate a one-time join code and shareable link",
        badge: "Invite",
    },
    ParityActionSpec {
        id: "edit-tags",
        title: "Edit Session Tags",
        subtitle: "Add or remove shared tags on the active session",
        badge: "Tags",
    },
    ParityActionSpec {
        id: "filter-tags",
        title: "Filter by Tags",
        subtitle: "Filter the sessions sidebar by one or more tags",
        badge: "Tags",
    },
    ParityActionSpec {
        id: "agy-runs",
        title: "Antigravity Runs",
        subtitle: "Inspect, steer, or stop Antigravity runs in this session",
        badge: "Agy",
    },
    ParityActionSpec {
        id: "ask-someone",
        title: "Questions for Others",
        subtitle: "Manage external questions, links, and received answers",
        badge: "Ask",
    },
    ParityActionSpec {
        id: "cleanup",
        title: "Clean up Archived Sessions",
        subtitle: "Reclaim disk space and remove stale git worktrees",
        badge: "Cleanup",
    },
    ParityActionSpec {
        id: "updates",
        title: "Update Pi Pocket",
        subtitle: "Check for new releases, review notes, and update server",
        badge: "Update",
    },
    ParityActionSpec {
        id: "worktree-info",
        title: "Worktree Info",
        subtitle: "Inspect git worktree branch, path, and live preview status",
        badge: "Git",
    },
    ParityActionSpec {
        id: "trust",
        title: "Project Trust",
        subtitle: "Review workspace trust status for local skills and settings",
        badge: "Trust",
    },
    ParityActionSpec {
        id: "history-search",
        title: "Prompt History (Ctrl+R)",
        subtitle: "Search and insert previously sent prompts into the composer",
        badge: "Ctrl+R",
    },
];

/// Returns all active floating overlays (modals, rich parity overlays, and the `Mod+K`
/// command palette) to mount above the workspace via `rune_kit::root(body, overlays)`.
pub fn render_overlays(s: &DesktopState, k: &Kit) -> Vec<El> {
    let t = k.ext::<PocketTokens>();
    let mut overlays = Vec::new();

    if let Some(modal) = s.app.active_modal {
        match modal {
            ActiveModal::ModelPicker => push_model_picker(&mut overlays, s, k, &t),
            ActiveModal::NewSession => push_new_session(&mut overlays, s, k, &t),
            ActiveModal::Appearance => push_appearance(&mut overlays, s, k, &t),
            ActiveModal::Connect => push_connect(&mut overlays, s, k, &t),
            ActiveModal::BranchPicker => push_branch_picker(&mut overlays, s, k, &t),
            ActiveModal::Shortcuts => push_shortcuts(&mut overlays, k, &t),
            ActiveModal::ContextInfo => {
                overlays.push(crate::ui::sheets_settings::render_context_info_enhanced(
                    s, k,
                ));
            }
            ActiveModal::Settings => {
                overlays.push(crate::ui::sheets_settings::render_settings_modal(s, k));
            }
            ActiveModal::Providers => {
                overlays.push(crate::ui::sheets_settings::render_providers_modal(s, k));
            }
            ActiveModal::UsageSpend => {
                overlays.push(crate::ui::sheets_settings::render_usage_spend_modal(s, k));
            }
            ActiveModal::Extensions => {
                let card = crate::ui::sheets_extensions::render_extensions_modal(s, k);
                push_modal(
                    &mut overlays,
                    "extensions",
                    960.0,
                    660.0,
                    false,
                    &t,
                    card,
                    close_active_modal,
                );
            }
            ActiveModal::Memory => {
                let card = crate::ui::sheets_tools::render_memory_modal(s, k);
                push_modal(
                    &mut overlays,
                    "memory",
                    640.0,
                    620.0,
                    false,
                    &t,
                    card,
                    close_active_modal,
                );
            }
            ActiveModal::Schedules => {
                let card = crate::ui::sheets_tools::render_schedules_modal(s, k);
                push_modal(
                    &mut overlays,
                    "schedules",
                    640.0,
                    600.0,
                    false,
                    &t,
                    card,
                    close_active_modal,
                );
            }
            ActiveModal::Background => {
                let card = crate::ui::sheets_tools::render_background_modal(s, k);
                push_modal(
                    &mut overlays,
                    "background",
                    720.0,
                    620.0,
                    false,
                    &t,
                    card,
                    close_active_modal,
                );
            }
            ActiveModal::Artifacts => {
                let card = crate::ui::sheets_tools::render_artifacts_modal(s, k);
                push_modal(
                    &mut overlays,
                    "artifacts",
                    720.0,
                    620.0,
                    false,
                    &t,
                    card,
                    close_active_modal,
                );
            }
            ActiveModal::Hooks => {
                let card = crate::ui::sheets_tools::render_hooks_modal(s, k);
                push_modal(
                    &mut overlays,
                    "hooks",
                    680.0,
                    620.0,
                    false,
                    &t,
                    card,
                    close_active_modal,
                );
            }
            ActiveModal::PiSessions => {
                let card = crate::ui::sheets_tools::render_pi_sessions_modal(s, k);
                push_modal(
                    &mut overlays,
                    "pi-sessions",
                    660.0,
                    620.0,
                    false,
                    &t,
                    card,
                    close_active_modal,
                );
            }
            ActiveModal::SessionInstructions
            | ActiveModal::CompactCustom
            | ActiveModal::ResetHandoff => {
                let card = crate::ui::sheets_tools::render_session_text_modal(s, modal, k);
                push_modal(
                    &mut overlays,
                    "session-text",
                    600.0,
                    520.0,
                    false,
                    &t,
                    card,
                    close_active_modal,
                );
            }
            ActiveModal::SessionMenu => push_session_menu(&mut overlays, s, k, &t),
        }
    }

    if s.overlay.is_some() {
        overlays.extend(overlays_parity::render_parity_overlay(s, k));
    }

    if s.app.launcher_open {
        push_launcher(&mut overlays, s, k, &t);
    }

    overlays
}

// ---------------------------------------------------------------------------
// Parity Action Dispatcher
// ---------------------------------------------------------------------------

fn run_parity_or_named_action(st: &mut DesktopState, action_id: &str) {
    match action_id {
        "export-markdown" => {
            if let Some(id) = st.app.active_session {
                st.send_command(BackendCommand::ExportMarkdown { id });
                st.app.active_modal = Some(ActiveModal::SessionMenu);
            } else {
                st.app
                    .push_notice("info", "Open a session to export as Markdown");
            }
        }
        "edit-tags" => {
            if let Some(id) = st.app.active_session {
                st.tag_edit_ids = vec![id];
                st.tag_edit_input.clear();
                st.open_overlay(Overlay::EditTags);
                st.send_command(BackendCommand::LoadSessionTags);
            } else {
                st.open_overlay(Overlay::FilterTags);
                st.send_command(BackendCommand::LoadSessionTags);
            }
        }
        "filter-tags" => {
            st.open_overlay(Overlay::FilterTags);
            st.send_command(BackendCommand::LoadSessionTags);
        }
        "agy-runs" => {
            if let Some(id) = st.app.active_session {
                st.open_overlay(Overlay::AgyRuns);
                st.send_command(BackendCommand::LoadAgyRuns { conv_id: id });
            } else {
                st.open_overlay(Overlay::AgyRuns);
            }
        }
        "ask-someone" => {
            if let Some(id) = st.app.active_session {
                st.open_overlay(Overlay::AskSomeone);
                st.send_command(BackendCommand::LoadAskSomeone { conv_id: id });
            } else {
                st.open_overlay(Overlay::AskSomeone);
            }
        }
        "worktree-info" => {
            st.open_overlay(Overlay::Worktree);
            if let Some(id) = st.app.active_session {
                st.send_command(BackendCommand::LoadWorktreePreview {
                    conv_id: Some(id),
                    cwd: None,
                });
            }
        }
        "history-search" => {
            st.open_overlay(Overlay::HistorySearch);
        }
        "subagents-board" => {
            st.open_workspace_board(WorkspaceBoard::Subagents);
        }
        "running-board" => {
            st.open_workspace_board(WorkspaceBoard::Running);
        }
        other => st.run_named_action(other),
    }
}

// ---------------------------------------------------------------------------
// Shared Modal Shell
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
pub(super) fn push_modal<F>(
    overlays: &mut Vec<El>,
    key: &str,
    width: f32,
    max_h: f32,
    top_aligned: bool,
    t: &PocketTokens,
    card: El,
    on_dismiss: F,
) where
    F: Fn(&mut DesktopState) + 'static,
{
    overlays.push(
        el().key(format!("{key}-scrim"))
            .absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .fill(t.desk.alpha(0.62))
            .a11y_hidden(),
    );

    let panel = card
        .key(format!("{key}-panel"))
        .role("dialog")
        .w_full()
        .max_h(max_h)
        .min_h(0.0)
        .shrink()
        .fill(t.card_raised)
        .radius(t.r_window)
        .border(1.0, t.hair_strong)
        .shadow(
            18.0,
            48.0,
            Color::BLACK.alpha(if t.is_light { 0.16 } else { 0.52 }),
        )
        .clip_rounded(t.r_window)
        .modal(true, on_dismiss);

    let frame = col()
        .key(format!("{key}-frame"))
        .w(width)
        .max_w_frac(0.92)
        .max_h_frac(0.86)
        .min_h(0.0)
        .shrink()
        .child(panel);

    let layer = if top_aligned {
        col().pt(68.0).px(24.0).pb(24.0).items_center()
    } else {
        col().padding(24.0).center()
    };

    overlays.push(
        layer
            .key(format!("{key}-layer"))
            .absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .child(frame),
    );
}

fn modal_header_with_icon(
    icon: &'static rune::Icon,
    title: &str,
    subtitle: Option<&str>,
    k: &Kit,
    t: &PocketTokens,
    on_close: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let mut title_col = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(2.0)
        .child(text(title).font(k.ty.body_medium).color(t.text));
    if let Some(sub) = subtitle {
        title_col = title_col.child(text(sub).font(k.ty.small).color(t.muted).truncate());
    }

    let icon_badge = row()
        .size(28.0, 28.0)
        .center()
        .radius(t.r_control)
        .fill(t.card)
        .border(1.0, t.hair)
        .child(icons::svg(icon, 14.5, t.brand));

    let close_btn = row()
        .size(26.0, 26.0)
        .center()
        .radius(t.r_control)
        .hover_fill(k.c.hover)
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(on_close)
        .child(icons::svg(&icons::CLOSE, 14.0, t.muted));

    row()
        .w_full()
        .px(16.0)
        .py(12.0)
        .gap(10.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(icon_badge)
        .child(title_col)
        .child(close_btn)
}

fn close_active_modal(st: &mut DesktopState) {
    st.app.active_modal = None;
    st.app.preview_palette_index = None;
    st.surface_text_edits.remove(KEY_NEW_FOLDER);
}

// ---------------------------------------------------------------------------
// Command Palette / Launcher (Mod+K)
// ---------------------------------------------------------------------------

fn query_launcher_augmented(s: &DesktopState, query: &str) -> Vec<LauncherItem> {
    let mut base = query_launcher(&s.app, query);
    for it in &mut base {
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

    let mut extra: Vec<LauncherItem> = Vec::new();
    for spec in PARITY_LAUNCHER_ACTIONS {
        let already = base.iter().any(|it| it.id == format!("action:{}", spec.id));
        if already {
            continue;
        }
        let title = localize_shortcut(spec.title);
        let badge = localize_shortcut(spec.badge);
        let matches = q.is_empty()
            || title.to_ascii_lowercase().contains(&q)
            || spec.title.to_ascii_lowercase().contains(&q)
            || spec.subtitle.to_ascii_lowercase().contains(&q)
            || spec.id.to_ascii_lowercase().contains(&q);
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

fn execute_launcher_entry(st: &mut DesktopState, item: &LauncherItem) {
    match item.kind {
        LauncherItemKind::Session(id) => {
            st.close_launcher(false);
            st.select_session(id);
        }
        LauncherItemKind::Theme(palette_idx) => {
            let id = palette_at(palette_idx).id.to_string();
            st.select_theme_id(id);
            st.app.launcher_open = false;
        }
        LauncherItemKind::Look(look) => {
            st.app.look = look;
            st.close_launcher(false);
            st.save_prefs();
        }
        LauncherItemKind::Action(action_id) => {
            st.close_launcher(false);
            run_parity_or_named_action(st, action_id);
        }
    }
}

fn push_launcher(overlays: &mut Vec<El>, s: &DesktopState, k: &Kit, t: &PocketTokens) {
    let items = query_launcher_augmented(s, &s.app.launcher_query);
    let visible: Vec<LauncherItem> = items.into_iter().take(24).collect();
    let total_visible = visible.len();
    let selected = if total_visible == 0 {
        0
    } else {
        s.app.launcher_selected.min(total_visible - 1)
    };

    let prefix_pill = |prefix: &'static str, label: &'static str| -> El {
        let active = !prefix.is_empty() && s.app.launcher_query.trim_start().starts_with(prefix);
        row()
            .key(format!("launcher-prefix-{label}"))
            .px(8.0)
            .py(3.0)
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
            .cursor(Cursor::Pointer)
            .hit()
            .on_press(move |st: &mut DesktopState| {
                let next = if active { "" } else { prefix };
                st.open_launcher(next);
            })
            .child(
                text(label)
                    .font(k.ty.small_medium)
                    .color(if active { t.brand } else { t.muted }),
            )
    };

    let prefix_row = row()
        .key("launcher-prefixes")
        .w_full()
        .px(14.0)
        .pt(12.0)
        .pb(6.0)
        .gap(6.0)
        .items_center()
        .child(prefix_pill(">", "> Actions"))
        .child(prefix_pill("@", "@ Sessions"))
        .child(prefix_pill("#", "# Themes"))
        .child(el().grow(1.0))
        .child(text(icons::mod_chord("K")).font(k.ty.small.mono()).color(t.faint));

    let search_input = TextInput::new(&s.launcher_edit)
        .placeholder("Search actions (>), sessions (@), or themes (#)…")
        .width(None)
        .large()
        .autofocus()
        .on_edit(|st: &mut DesktopState| &mut st.launcher_edit)
        .on_change(|st: &mut DesktopState, _tx: &mut Tx| {
            st.app.launcher_query = st.launcher_edit.text.clone();
            st.app.launcher_selected = 0;
            st.app.preview_palette_index = None;
        })
        .on_submit(|st: &mut DesktopState, _tx: &mut Tx| {
            let list = query_launcher_augmented(st, &st.app.launcher_query);
            if let Some(item) = list.get(st.app.launcher_selected).cloned() {
                execute_launcher_entry(st, &item);
            } else {
                st.close_launcher(false);
            }
        })
        .on_key_preview(|st: &mut DesktopState, ev: &KeyEvent, _tx: &mut Tx| {
            let list = query_launcher_augmented(st, &st.app.launcher_query);
            let len = list.len().min(24);
            match ev.key {
                Key::Down => {
                    if len > 0 {
                        st.app.launcher_selected = (st.app.launcher_selected + 1) % len;
                        sync_launcher_theme_preview(st, &list);
                    }
                    true
                }
                Key::Up => {
                    if len > 0 {
                        st.app.launcher_selected = if st.app.launcher_selected == 0 {
                            len - 1
                        } else {
                            st.app.launcher_selected - 1
                        };
                        sync_launcher_theme_preview(st, &list);
                    }
                    true
                }
                Key::Escape => {
                    st.close_launcher(false);
                    true
                }
                _ => false,
            }
        })
        .build(k);

    let search_wrap = row()
        .w_full()
        .px(14.0)
        .pb(10.0)
        .gap(8.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(icons::svg(&icons::SEARCH, 15.0, t.muted))
        .child(el().grow(1.0).min_w(0.0).child(search_input));

    let mut list_inner = col().w_full().padding(8.0).gap(3.0);
    if visible.is_empty() {
        list_inner = list_inner.child(
            col().w_full().py(26.0).center().child(
                text("No matching actions, sessions, or themes")
                    .font(k.ty.small)
                    .color(t.muted),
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
        .w_full()
        .h(380.0)
        .shrink()
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(list_inner)
        .scroll_bar(k);

    let footer = row()
        .key("launcher-footer")
        .w_full()
        .px(14.0)
        .py(8.0)
        .items_center()
        .justify_between()
        .fill(t.card)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
        .child(
            text("↑↓ navigate · ↵ select · hover theme to preview · Esc close")
                .font(k.ty.small)
                .color(t.faint),
        )
        .child(
            text(format!("{total_visible} shown"))
                .font(k.ty.small)
                .color(t.faint),
        );

    let card = col()
        .w_full()
        .min_h(0.0)
        .child(prefix_row)
        .child(search_wrap)
        .child(results)
        .child(footer);

    push_modal(overlays, "launcher", 600.0, 560.0, true, t, card, |st| {
        st.close_launcher(false);
    });
}

fn sync_launcher_theme_preview(st: &mut DesktopState, items: &[LauncherItem]) {
    if let Some(item) = items.get(st.app.launcher_selected)
        && let LauncherItemKind::Theme(palette_idx) = item.kind
    {
        st.app.preview_palette_index = Some(palette_idx);
        return;
    }
    st.app.preview_palette_index = None;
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
            let p = palette_at(palette_idx);
            row()
                .gap(3.0)
                .items_center()
                .px(5.0)
                .py(4.0)
                .radius(t.r_row)
                .fill(color_u32(p.bg))
                .border(1.0, t.hair)
                .child(el().size(8.0, 8.0).radius(t.r_pill).fill(color_u32(p.brand)))
                .child(el().size(8.0, 8.0).radius(t.r_pill).fill(color_u32(p.accent)))
                .child(el().size(8.0, 8.0).radius(t.r_pill).fill(color_u32(p.fg)))
        }
        LauncherItemKind::Look(_) => row()
            .size(22.0, 22.0)
            .center()
            .radius(t.r_row)
            .fill(t.card)
            .border(1.0, t.hair)
            .child(icons::svg(&icons::PALETTE, 13.0, t.brand)),
        LauncherItemKind::Session(_) => el()
            .size(18.0, 18.0)
            .center()
            .child(el().size(7.0, 7.0).radius(t.r_pill).fill(t.link)),
        LauncherItemKind::Action(_) => row()
            .size(18.0, 18.0)
            .center()
            .child(icons::svg(&icons::CHEVRON_RIGHT, 13.0, t.muted)),
    };

    let item_cl = item.clone();
    let mut row_el = row()
        .key(format!("launcher-row-{idx}-{}", item.id))
        .w_full()
        .px(10.0)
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
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(move |st: &mut DesktopState| {
            execute_launcher_entry(st, &item_cl);
        })
        .child(leading)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(1.0)
                .child(
                    text(&item.title)
                        .font(k.ty.ui_medium)
                        .color(if selected { t.text } else { t.body })
                        .truncate(),
                )
                .child(
                    text(&item.subtitle)
                        .font(k.ty.small)
                        .color(t.muted)
                        .truncate(),
                ),
        )
        .child(badge_pill(
            &item.badge,
            if selected { t.brand } else { t.muted },
            if selected {
                t.brand.alpha(0.18)
            } else {
                t.card
            },
            k,
            t,
        ));

    if let LauncherItemKind::Theme(palette_idx) = item.kind {
        row_el = row_el.on_hover_change(move |st: &mut DesktopState, inside: bool, _tx: &mut Tx| {
            if inside {
                st.app.preview_palette_index = Some(palette_idx);
                st.app.launcher_selected = idx;
            } else if st.app.preview_palette_index == Some(palette_idx) {
                st.app.preview_palette_index = None;
            }
        });
    }

    row_el
}

// ---------------------------------------------------------------------------
// Session & App Menu Modal (2-Column Scrollable Parity Menu)
// ---------------------------------------------------------------------------

fn push_session_menu(overlays: &mut Vec<El>, s: &DesktopState, k: &Kit, t: &PocketTokens) {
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
    for &(action_id, label, desc) in session_items {
        left_col = left_col.child(session_menu_row(action_id, label, desc, has_session, k, t));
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
                        .fill(t.brand)
                        .cursor(Cursor::Pointer)
                        .hit()
                        .on_press(move |st: &mut DesktopState, tx: &mut Tx| {
                            tx.copy(md_copy.clone());
                            st.app.push_notice("info", "Copied exported Markdown");
                        })
                        .child(
                            text("Copy Markdown")
                                .font(k.ty.small_medium)
                                .color(t.brand_ink),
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

// ---------------------------------------------------------------------------
// Model Picker Modal
// ---------------------------------------------------------------------------

pub(super) fn push_model_picker(
    overlays: &mut Vec<El>,
    s: &DesktopState,
    k: &Kit,
    t: &PocketTokens,
) {
    let active_cid = s.app.active_session;
    let room = s.app.active_room();
    let current_model = room.and_then(|r| r.agent.model.as_ref());
    let current_thinking = room
        .map(|r| r.agent.thinking_level.as_str())
        .filter(|lvl| !lvl.is_empty())
        .unwrap_or("off");

    let header = row()
        .w_full()
        .px(16.0)
        .py(12.0)
        .gap(10.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(
            row()
                .size(28.0, 28.0)
                .center()
                .radius(t.r_control)
                .fill(t.card)
                .border(1.0, t.hair)
                .child(icons::svg(&icons::CPU, 14.5, t.brand)),
        )
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(
                    text("Model & Reasoning")
                        .font(k.ty.body_medium)
                        .color(t.text),
                )
                .child(
                    text(
                        room.and_then(|r| r.agent.model_name.as_deref())
                            .unwrap_or("Choose a model and thinking budget"),
                    )
                    .font(k.ty.small)
                    .color(t.muted)
                    .truncate(),
                ),
        )
        .child(secondary_icon_button(
            &icons::RELOAD,
            "Refresh models",
            k,
            t,
            |st| {
                st.dispatch(AppAction::RefreshModels);
            },
        ))
        .child(
            row()
                .key("model-picker-close")
                .size(26.0, 26.0)
                .center()
                .radius(t.r_control)
                .hover_fill(k.c.hover)
                .cursor(Cursor::Pointer)
                .hit()
                .on_press(|st: &mut DesktopState| {
                    st.app.active_modal = None;
                    st.overlay = None;
                })
                .child(icons::svg(&icons::CLOSE, 14.0, t.muted)),
        );

    let filter_input = TextInput::new(&s.model_filter_edit)
        .placeholder("Filter models or providers…")
        .width(None)
        .autofocus()
        .on_edit(|st: &mut DesktopState| &mut st.model_filter_edit)
        .build(k);

    let mut thinking_row = row().w_full().gap(5.0).flex_wrap().items_center().child(
        text("Thinking")
            .font(k.ty.small_medium)
            .color(t.muted)
            .pr(4.0),
    );
    for &lvl in THINKING_LEVELS {
        let active = current_thinking.eq_ignore_ascii_case(lvl);
        thinking_row = thinking_row.child(
            row()
                .key(format!("think-lvl-{lvl}"))
                .px(9.0)
                .py(4.0)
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
                .cursor(Cursor::Pointer)
                .hit()
                .on_press(move |st: &mut DesktopState| {
                    if let Some(id) = active_cid {
                        st.dispatch(AppAction::Configure {
                            id,
                            model: None,
                            thinking_level: Some(lvl.to_string()),
                            cwd: None,
                        });
                    }
                })
                .child(
                    text(lvl)
                        .font(k.ty.small_medium)
                        .color(if active { t.brand } else { t.muted }),
                ),
        );
    }

    let controls = col()
        .w_full()
        .px(16.0)
        .py(10.0)
        .gap(10.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(filter_input)
        .child(thinking_row);

    let needle = s.model_filter_edit.text.trim().to_ascii_lowercase();
    let mut providers: Vec<String> = Vec::new();
    let mut favorite_matches: Vec<&ModelSummary> = Vec::new();
    let mut filtered_models: Vec<&ModelSummary> = Vec::new();
    for m in &s.app.models {
        let matches = needle.is_empty()
            || m.name.to_ascii_lowercase().contains(&needle)
            || m.id.to_ascii_lowercase().contains(&needle)
            || m.provider.to_ascii_lowercase().contains(&needle);
        if matches {
            let fav_key = format!("{}/{}", m.provider, m.id);
            if s.app.favorite_models.contains(&fav_key) {
                favorite_matches.push(m);
            }
            if !providers.iter().any(|p| p == &m.provider) {
                providers.push(m.provider.clone());
            }
            filtered_models.push(m);
        }
    }

    const MAX_SHOWN_MODELS: usize = 60;
    let total_matched = filtered_models.len();
    let mut rendered_models = 0usize;
    let mut list_inner = col().w_full().padding(12.0).gap(12.0);
    if filtered_models.is_empty() {
        list_inner = list_inner.child(
            col().w_full().py(24.0).center().child(
                text(if s.app.models.is_empty() {
                    "No models reported by server"
                } else {
                    "No matching models"
                })
                .font(k.ty.small)
                .color(t.muted),
            ),
        );
    } else {
        // Pinned FAVORITES group at the very top
        if !favorite_matches.is_empty() {
            let mut fav_group = col().w_full().gap(4.0).child(
                row()
                    .items_center()
                    .gap(5.0)
                    .px(6.0)
                    .child(icons::svg(&icons::STAR, 12.0, t.warn))
                    .child(
                        text(format!("FAVORITES ({})", favorite_matches.len()))
                            .font(k.ty.small_medium)
                            .color(t.warn),
                    ),
            );
            for m in &favorite_matches {
                let is_active = current_model
                    .is_some_and(|cm| cm.provider == m.provider && cm.model_id == m.id);
                fav_group = fav_group.child(render_model_row(
                    "fav",
                    m,
                    is_active,
                    true,
                    active_cid,
                    k,
                    t,
                ));
            }
            list_inner = list_inner.child(fav_group);
        }

        for provider in providers {
            if rendered_models >= MAX_SHOWN_MODELS {
                break;
            }
            let mut group = col().w_full().gap(4.0).child(
                text(provider.to_uppercase())
                    .font(k.ty.small_medium)
                    .color(t.faint)
                    .px(6.0),
            );

            for m in filtered_models.iter().filter(|m| m.provider == provider) {
                if rendered_models >= MAX_SHOWN_MODELS {
                    break;
                }
                rendered_models += 1;
                let is_active = current_model
                    .is_some_and(|cm| cm.provider == m.provider && cm.model_id == m.id);
                let is_fav = s
                    .app
                    .favorite_models
                    .contains(&format!("{}/{}", m.provider, m.id));
                group = group.child(render_model_row(
                    "all",
                    m,
                    is_active,
                    is_fav,
                    active_cid,
                    k,
                    t,
                ));
            }
            list_inner = list_inner.child(group);
        }
        if total_matched > rendered_models {
            list_inner = list_inner.child(
                el().w_full().py(8.0).center().child(
                    text(format!(
                        "Showing {rendered_models} of {total_matched} models — type above to filter"
                    ))
                    .font(k.ty.small)
                    .color(t.faint),
                ),
            );
        }
    }

    let card = col()
        .w_full()
        .min_h(0.0)
        .child(header)
        .child(controls)
        .child(
            col()
                .key("model-picker-scroll")
                .w_full()
                .h(380.0)
                .shrink()
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(list_inner)
                .scroll_bar(k),
        );

    push_modal(
        overlays,
        "model-picker",
        600.0,
        620.0,
        false,
        t,
        card,
        |st| {
            st.app.active_modal = None;
            st.overlay = None;
        },
    );
}

fn render_model_row(
    group_prefix: &str,
    m: &ModelSummary,
    is_active: bool,
    is_fav: bool,
    active_cid: Option<pp_protocol::types::ConversationId>,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let prov_cl = m.provider.clone();
    let id_cl = m.id.clone();
    let fav_key = format!("{}/{}", m.provider, m.id);

    let mut badges = row().gap(5.0).items_center();
    if m.context_window > 0 {
        badges = badges.child(badge_pill(
            &format_context_window(m.context_window),
            t.muted,
            t.card,
            k,
            t,
        ));
    }
    if m.reasoning {
        badges = badges.child(badge_pill("Reasoning", t.spark, t.card, k, t));
    }
    if m.images {
        badges = badges.child(badge_pill("Images", t.link, t.card, k, t));
    }
    if is_active {
        badges = badges.child(icons::svg(&icons::CHECK, 14.0, t.brand));
    }

    let star_btn = row()
        .key(format!("model-star-{group_prefix}-{}-{}", m.provider, m.id))
        .size(26.0, 26.0)
        .center()
        .radius(t.r_row)
        .hover_fill(k.c.hover)
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(move |st: &mut DesktopState| {
            if !st.app.favorite_models.remove(&fav_key) {
                st.app.favorite_models.insert(fav_key.clone());
            }
            st.save_prefs();
        })
        .child(icons::svg(
            &icons::STAR,
            13.5,
            if is_fav { t.warn } else { t.faint },
        ));

    let select_area = row()
        .key(format!(
            "model-select-{group_prefix}-{}-{}",
            m.provider, m.id
        ))
        .grow(1.0)
        .min_w(0.0)
        .px(8.0)
        .py(7.0)
        .gap(10.0)
        .items_center()
        .radius(t.r_row)
        .hover_fill(if is_active { t.brand_soft } else { k.c.hover })
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(move |st: &mut DesktopState| {
            if let Some(id) = active_cid {
                st.dispatch(AppAction::Configure {
                    id,
                    model: Some(ModelRef {
                        provider: prov_cl.clone(),
                        model_id: id_cl.clone(),
                    }),
                    thinking_level: None,
                    cwd: None,
                });
            }
            st.app.active_modal = None;
            st.overlay = None;
        })
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(1.0)
                .child(
                    text(&m.name)
                        .font(k.ty.ui_medium)
                        .color(if is_active { t.brand } else { t.text })
                        .truncate(),
                )
                .child(
                    text(&m.id)
                        .font(k.ty.mono)
                        .color(t.faint)
                        .truncate(),
                ),
        )
        .child(badges);

    row()
        .key(format!("model-row-{group_prefix}-{}-{}", m.provider, m.id))
        .w_full()
        .px(4.0)
        .py(1.0)
        .gap(4.0)
        .items_center()
        .radius(t.r_row)
        .fill(if is_active {
            t.brand_soft
        } else {
            Color::TRANSPARENT
        })
        .border(
            1.0,
            if is_active {
                t.brand.alpha(0.42)
            } else {
                Color::TRANSPARENT
            },
        )
        .child(star_btn)
        .child(select_area)
}

// ---------------------------------------------------------------------------
// New Session Modal
// ---------------------------------------------------------------------------

fn push_new_session(overlays: &mut Vec<El>, s: &DesktopState, k: &Kit, t: &PocketTokens) {
    let header = modal_header_with_icon(
        &icons::FOLDER,
        "New Session",
        Some("Choose a workspace folder or isolate work in a git worktree."),
        k,
        t,
        close_active_modal,
    );

    let title_field = col()
        .w_full()
        .gap(4.0)
        .child(
            text("Title (optional)")
                .font(k.ty.small_medium)
                .color(t.muted),
        )
        .child(
            TextInput::new(&s.new_session_title_edit)
                .placeholder("e.g. Refactor diff renderer…")
                .width(None)
                .autofocus()
                .on_edit(|st: &mut DesktopState| &mut st.new_session_title_edit)
                .build(k),
        );

    let current_cwd = s.new_session_cwd_edit.text.trim().to_string();
    let current_is_fav = !current_cwd.is_empty()
        && s.app
            .folder_favorites
            .iter()
            .any(|f| f == &current_cwd);
    let cwd_for_star = current_cwd.clone();

    let cwd_input = TextInput::new(&s.new_session_cwd_edit)
        .placeholder("/path/to/workspace")
        .width(None)
        .on_edit(|st: &mut DesktopState| &mut st.new_session_cwd_edit)
        .on_change(|st: &mut DesktopState, _tx: &mut Tx| {
            st.app.new_session_cwd = st.new_session_cwd_edit.text.clone();
        })
        .on_submit(|st: &mut DesktopState, _tx: &mut Tx| {
            let p = st.new_session_cwd_edit.text.trim().to_string();
            if !p.is_empty() {
                st.dispatch(AppAction::BrowseFs {
                    path: Some(p),
                    hidden: false,
                });
            }
        })
        .build(k);

    let star_cwd_btn = row()
        .key("new-session-star-cwd")
        .size(30.0, 30.0)
        .center()
        .radius(t.r_control)
        .fill(t.card)
        .border(
            1.0,
            if current_is_fav {
                t.warn.alpha(0.55)
            } else {
                t.hair_strong
            },
        )
        .hover_fill(k.c.hover)
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(move |st: &mut DesktopState| {
            let p = if cwd_for_star.is_empty() {
                st.new_session_cwd_edit.text.trim().to_string()
            } else {
                cwd_for_star.clone()
            };
            if p.is_empty() {
                return;
            }
            let starred = !st.app.folder_favorites.iter().any(|f| f == &p);
            if starred {
                st.app.folder_favorites.push(p.clone());
            } else {
                st.app.folder_favorites.retain(|f| f != &p);
            }
            st.send_command(BackendCommand::SetFolderFavorite { path: p, starred });
        })
        .child(icons::svg(
            &icons::STAR,
            14.0,
            if current_is_fav { t.warn } else { t.muted },
        ));

    let browse_btn = secondary_button("Browse", k, t, |st: &mut DesktopState| {
        let p = st.new_session_cwd_edit.text.trim().to_string();
        st.dispatch(AppAction::BrowseFs {
            path: (!p.is_empty()).then_some(p),
            hidden: false,
        });
    });

    let cwd_field = col()
        .w_full()
        .gap(4.0)
        .child(
            text("Workspace path")
                .font(k.ty.small_medium)
                .color(t.muted),
        )
        .child(
            row()
                .w_full()
                .gap(6.0)
                .items_center()
                .child(el().grow(1.0).min_w(0.0).child(cwd_input))
                .child(star_cwd_btn)
                .child(browse_btn),
        );

    let mut form_body = col()
        .w_full()
        .padding(16.0)
        .gap(12.0)
        .child(title_field)
        .child(cwd_field);

    // Favorite folders quick pills with unstar button
    if !s.app.folder_favorites.is_empty() {
        let mut fav_pills = row().w_full().gap(6.0).flex_wrap().items_center();
        for fav in &s.app.folder_favorites {
            let fav_path = fav.clone();
            let fav_unstar = fav.clone();
            let active = s.new_session_cwd_edit.text.trim() == fav.as_str();
            let short = path_basename(fav);
            fav_pills = fav_pills.child(
                row()
                    .key(format!("fav-dir-{fav}"))
                    .fluid()
                    .px(8.0)
                    .py(4.0)
                    .gap(5.0)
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
                    .child(
                        row()
                            .key(format!("fav-dir-pick-{fav}"))
                            .fluid()
                            .gap(4.0)
                            .items_center()
                            .cursor(Cursor::Pointer)
                            .hit()
                            .on_press(move |st: &mut DesktopState| {
                                st.app.new_session_cwd = fav_path.clone();
                                st.new_session_cwd_edit.replace_text(&fav_path);
                                st.dispatch(AppAction::BrowseFs {
                                    path: Some(fav_path.clone()),
                                    hidden: false,
                                });
                            })
                            .child(icons::svg(&icons::STAR, 11.5, t.warn))
                            .child(
                                text(short)
                                    .font(k.ty.small_medium)
                                    .color(if active { t.brand } else { t.text })
                                    .truncate(),
                            ),
                    )
                    .child(
                        row()
                            .key(format!("fav-dir-rm-{fav}"))
                            .size(16.0, 16.0)
                            .center()
                            .radius(4.0)
                            .hover_fill(k.c.hover)
                            .cursor(Cursor::Pointer)
                            .hit()
                            .on_press(move |st: &mut DesktopState| {
                                st.app.folder_favorites.retain(|f| f != &fav_unstar);
                                st.send_command(BackendCommand::SetFolderFavorite {
                                    path: fav_unstar.clone(),
                                    starred: false,
                                });
                            })
                            .child(icons::svg(&icons::CLOSE, 11.0, t.faint)),
                    ),
            );
        }
        form_body = form_body.child(
            col()
                .w_full()
                .gap(5.0)
                .child(text("Favorites").font(k.ty.small_medium).color(t.muted))
                .child(fav_pills),
        );
    }

    // Inline + Folder creator row
    let fallback_new_folder = TextEdit::default();
    let new_folder_ref = s
        .surface_text_edits
        .get(KEY_NEW_FOLDER)
        .unwrap_or(&fallback_new_folder);
    let base_dir = s
        .app
        .fs_browse
        .as_ref()
        .map(|b| b.path.clone())
        .filter(|p| !p.is_empty())
        .unwrap_or_else(|| current_cwd.clone());
    let base_dir_sub = base_dir.clone();
    let base_dir_btn = base_dir.clone();

    let new_folder_input = TextInput::new(new_folder_ref)
        .placeholder("New folder name (inside current directory)…")
        .width(None)
        .on_edit(|st: &mut DesktopState| {
            st.surface_text_edits
                .entry(KEY_NEW_FOLDER.to_string())
                .or_default()
        })
        .on_submit(move |st: &mut DesktopState, _tx: &mut Tx| {
            submit_create_folder(st, &base_dir_sub);
        })
        .build(k);

    form_body = form_body.child(
        row()
            .w_full()
            .gap(6.0)
            .items_center()
            .child(el().grow(1.0).min_w(0.0).child(new_folder_input))
            .child(secondary_button("+ Folder", k, t, move |st| {
                submit_create_folder(st, &base_dir_btn);
            })),
    );

    // Browsable directory list from `s.app.fs_browse`
    if let Some(browse) = s.app.fs_browse.as_ref() {
        let mut dir_rows = col().w_full().padding(6.0).gap(2.0);
        if let Some(parent) = browse.parent.as_ref() {
            let parent_path = parent.clone();
            dir_rows = dir_rows.child(
                row()
                    .key("fs-parent-row")
                    .w_full()
                    .px(8.0)
                    .py(5.0)
                    .gap(6.0)
                    .items_center()
                    .radius(t.r_row)
                    .hover_fill(k.c.hover)
                    .cursor(Cursor::Pointer)
                    .hit()
                    .on_press(move |st: &mut DesktopState| {
                        st.app.new_session_cwd = parent_path.clone();
                        st.new_session_cwd_edit.replace_text(&parent_path);
                        st.dispatch(AppAction::BrowseFs {
                            path: Some(parent_path.clone()),
                            hidden: false,
                        });
                    })
                    .child(icons::svg(&icons::ARROW_LEFT, 12.0, t.link))
                    .child(text("..").font(k.ty.mono).color(t.link))
                    .child(
                        text(parent)
                            .font(k.ty.small)
                            .color(t.faint)
                            .grow(1.0)
                            .min_w(0.0)
                            .truncate(),
                    ),
            );
        }
        if browse.dirs.is_empty() {
            dir_rows = dir_rows.child(
                text("No subdirectories")
                    .font(k.ty.small)
                    .color(t.faint)
                    .px(8.0)
                    .py(6.0),
            );
        } else {
            for dir in &browse.dirs {
                let target_path = dir.path.clone();
                let fav_path = dir.path.clone();
                let is_fav = s.app.folder_favorites.iter().any(|f| f == &dir.path);

                dir_rows = dir_rows.child(
                    row()
                        .key(format!("fs-dir-{}", dir.path))
                        .w_full()
                        .px(4.0)
                        .py(2.0)
                        .gap(4.0)
                        .items_center()
                        .radius(t.r_row)
                        .child(
                            row()
                                .key(format!("fs-dir-open-{}", dir.path))
                                .grow(1.0)
                                .min_w(0.0)
                                .px(6.0)
                                .py(4.0)
                                .gap(6.0)
                                .items_center()
                                .radius(t.r_row)
                                .hover_fill(k.c.hover)
                                .cursor(Cursor::Pointer)
                                .hit()
                                .on_press(move |st: &mut DesktopState| {
                                    st.app.new_session_cwd = target_path.clone();
                                    st.new_session_cwd_edit.replace_text(&target_path);
                                    st.dispatch(AppAction::BrowseFs {
                                        path: Some(target_path.clone()),
                                        hidden: false,
                                    });
                                })
                                .child(icons::svg(&icons::FOLDER, 12.5, t.muted))
                                .child(
                                    text(&dir.name)
                                        .font(k.ty.ui_compact)
                                        .color(t.text)
                                        .truncate(),
                                ),
                        )
                        .child(
                            row()
                                .key(format!("fs-dir-star-{}", dir.path))
                                .size(24.0, 24.0)
                                .center()
                                .radius(t.r_row)
                                .hover_fill(k.c.hover)
                                .cursor(Cursor::Pointer)
                                .hit()
                                .on_press(move |st: &mut DesktopState| {
                                    let starred =
                                        !st.app.folder_favorites.iter().any(|f| f == &fav_path);
                                    if starred {
                                        st.app.folder_favorites.push(fav_path.clone());
                                    } else {
                                        st.app.folder_favorites.retain(|f| f != &fav_path);
                                    }
                                    st.send_command(BackendCommand::SetFolderFavorite {
                                        path: fav_path.clone(),
                                        starred,
                                    });
                                })
                                .child(icons::svg(
                                    &icons::STAR,
                                    12.5,
                                    if is_fav { t.warn } else { t.faint },
                                )),
                        ),
                );
            }
        }

        form_body = form_body.child(
            col()
                .w_full()
                .gap(4.0)
                .child(
                    row()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .gap(8.0)
                        .child(text("Directories").font(k.ty.small_medium).color(t.muted))
                        .child(
                            text(&browse.path)
                                .font(k.ty.mono)
                                .color(t.faint)
                                .truncate(),
                        ),
                )
                .child(
                    col()
                        .key("new-session-fs-scroll")
                        .w_full()
                        .h(160.0)
                        .min_h(0.0)
                        .radius(t.r_card)
                        .fill(t.well)
                        .border(1.0, t.hair)
                        .scroll(ScrollSpec::default())
                        .child(dir_rows)
                        .scroll_bar(k),
                ),
        );
    }

    // Git Worktree checkbox toggle + live WorktreePreview status line
    let worktree_on = s.app.new_session_worktree;
    let cwd_for_wt = current_cwd.clone();
    let worktree_toggle = row()
        .key("new-session-worktree-toggle")
        .w_full()
        .px(10.0)
        .py(8.0)
        .gap(10.0)
        .items_center()
        .radius(t.r_card)
        .fill(t.card)
        .border(
            1.0,
            if worktree_on {
                t.brand.alpha(0.45)
            } else {
                t.hair
            },
        )
        .hover_fill(k.c.hover)
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(move |st: &mut DesktopState| {
            st.app.new_session_worktree = !st.app.new_session_worktree;
            if st.app.new_session_worktree {
                let p = st.new_session_cwd_edit.text.trim().to_string();
                let target = if p.is_empty() {
                    cwd_for_wt.clone()
                } else {
                    p
                };
                let matching_cid = st.app.active_room().and_then(|r| {
                    (r.header.cwd == target).then_some(r.header.id)
                });
                st.send_command(BackendCommand::LoadWorktreePreview {
                    conv_id: matching_cid,
                    cwd: (!target.is_empty()).then_some(target),
                });
            }
        })
        .child(checkbox_box(worktree_on, k, t))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(1.0)
                .child(
                    text("Create Git Worktree")
                        .font(k.ty.ui_medium)
                        .color(t.text),
                )
                .child(
                    text("Start on a dedicated branch & worktree without touching your main checkout.")
                        .font(k.ty.small)
                        .color(t.muted)
                        .wrap(),
                ),
        );
    form_body = form_body.child(worktree_toggle);

    if worktree_on {
        let preview = s.app.active_room().and_then(|r| r.worktree_preview.as_ref());
        let (dot_col, bg_col, status_line) = if let Some(prev) = preview {
            let mut bits = Vec::new();
            if !prev.status.is_empty() {
                bits.push(prev.status.clone());
            }
            if let Some(b) = prev.branch.as_deref().filter(|b| !b.is_empty()) {
                bits.push(format!("branch: {b}"));
            }
            if let Some(r) = prev.reason.as_deref().filter(|r| !r.is_empty()) {
                bits.push(r.to_string());
            }
            let summary = if bits.is_empty() {
                if prev.ok {
                    "Git worktree ready".to_string()
                } else {
                    "Worktree unavailable".to_string()
                }
            } else {
                bits.join(" · ")
            };
            if prev.ok {
                (t.ok, t.ok_soft, summary)
            } else {
                (t.warn, t.warn_soft, summary)
            }
        } else {
            (
                t.link,
                t.well,
                "Worktree preview will verify git repository eligibility for this folder."
                    .to_string(),
            )
        };

        form_body = form_body.child(
            row()
                .key("new-session-wt-preview")
                .w_full()
                .px(10.0)
                .py(7.0)
                .gap(8.0)
                .items_center()
                .radius(t.r_row)
                .fill(bg_col)
                .border(1.0, dot_col.alpha(0.38))
                .child(el().size(7.0, 7.0).radius(t.r_pill).fill(dot_col))
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .child(text(status_line).font(k.ty.small).color(t.text).wrap()),
                )
                .child(secondary_button("Preview", k, t, |st| {
                    let p = st.new_session_cwd_edit.text.trim().to_string();
                    let matching_cid = st.app.active_room().and_then(|r| {
                        (r.header.cwd == p).then_some(r.header.id)
                    });
                    st.send_command(BackendCommand::LoadWorktreePreview {
                        conv_id: matching_cid,
                        cwd: (!p.is_empty()).then_some(p),
                    });
                })),
        );
    }

    let footer = row()
        .w_full()
        .px(16.0)
        .py(12.0)
        .gap(8.0)
        .items_center()
        .justify_end()
        .fill(t.card)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
        .child(secondary_button("Cancel", k, t, close_active_modal))
        .child(primary_button(
            "Create Session",
            k,
            t,
            |st: &mut DesktopState| {
                let raw_cwd = st.new_session_cwd_edit.text.trim().to_string();
                let cwd = if raw_cwd.is_empty() {
                    st.app.new_session_cwd.clone()
                } else {
                    raw_cwd
                };
                if cwd.is_empty() {
                    st.app
                        .push_notice("warning", "Choose a workspace directory first");
                    return;
                }
                let raw_title = st.new_session_title_edit.text.trim().to_string();
                let title = (!raw_title.is_empty()).then_some(raw_title);
                let worktree = st.app.new_session_worktree;
                st.dispatch(AppAction::CreateSession {
                    cwd,
                    title,
                    worktree,
                });
                st.app.active_modal = None;
                st.surface_text_edits.remove(KEY_NEW_FOLDER);
            },
        ));

    let card = col()
        .w_full()
        .min_h(0.0)
        .child(header)
        .child(
            col()
                .key("new-session-scroll")
                .w_full()
                .h(450.0)
                .shrink()
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(form_body)
                .scroll_bar(k),
        )
        .child(footer);

    push_modal(
        overlays,
        "new-session",
        580.0,
        650.0,
        false,
        t,
        card,
        close_active_modal,
    );
}

fn submit_create_folder(st: &mut DesktopState, base_dir: &str) {
    let raw = st
        .surface_text_edits
        .get(KEY_NEW_FOLDER)
        .map(|e| e.text.trim().to_string())
        .unwrap_or_default();
    if raw.is_empty() {
        return;
    }
    let full_path = if raw.starts_with('/') || base_dir.is_empty() {
        raw
    } else {
        format!("{}/{}", base_dir.trim_end_matches('/'), raw)
    };
    if let Some(ed) = st.surface_text_edits.get_mut(KEY_NEW_FOLDER) {
        ed.clear();
    }
    st.app.new_session_cwd = full_path.clone();
    st.new_session_cwd_edit.replace_text(&full_path);
    st.send_command(BackendCommand::CreateFolder { path: full_path });
}

// ---------------------------------------------------------------------------
// Appearance & Themes Modal
// ---------------------------------------------------------------------------

fn push_appearance(overlays: &mut Vec<El>, s: &DesktopState, k: &Kit, t: &PocketTokens) {
    let is_desktop_theme = s.theme_id == "desktop";
    let desktop_name = s
        .app
        .desktop_theme
        .as_ref()
        .map(|dt| dt.name.as_str())
        .filter(|n| !n.trim().is_empty())
        .unwrap_or("System colors.toml");
    let subtitle = if is_desktop_theme {
        format!("Desktop ({desktop_name}) · {} look", s.app.look.label())
    } else {
        format!("{} · {} look", s.app.active_palette().name, s.app.look.label())
    };
    let header = modal_header_with_icon(
        &icons::PALETTE,
        "Appearance & Layout",
        Some(&subtitle),
        k,
        t,
        close_active_modal,
    );

    // 1. Look selector cards (Pocket vs Lantern)
    let mut look_row = row().w_full().gap(10.0);
    for &look in ThemeLook::ALL {
        let active = s.app.look == look;
        look_row = look_row.child(
            col()
                .key(format!("look-card-{}", look.id()))
                .grow(1.0)
                .min_w(0.0)
                .padding(12.0)
                .gap(4.0)
                .radius(t.r_card)
                .fill(if active { t.brand_soft } else { t.card })
                .border(
                    1.0,
                    if active {
                        t.brand.alpha(0.55)
                    } else {
                        t.hair
                    },
                )
                .hover_fill(if active { t.brand_soft } else { k.c.hover })
                .cursor(Cursor::Pointer)
                .hit()
                .on_press(move |st: &mut DesktopState| {
                    st.app.look = look;
                    st.save_prefs();
                })
                .child(
                    row()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .child(
                            text(look.label())
                                .font(k.ty.ui_medium)
                                .color(if active { t.brand } else { t.text }),
                        )
                        .child(if active {
                            badge_pill("Active", t.brand, t.brand.alpha(0.18), k, t)
                        } else {
                            el()
                        }),
                )
                .child(
                    text(look.description())
                        .font(k.ty.small)
                        .color(t.muted)
                        .wrap(),
                ),
        );
    }

    // 2. Omarchy Follow Desktop card + 14 static Palette cards
    let desktop_swatches = if let Some(dt) = s.app.desktop_theme.as_ref() {
        let pal = Palette::from_desktop_theme(&dt.name, &dt.colors);
        row()
            .gap(4.0)
            .items_center()
            .px(6.0)
            .py(4.0)
            .radius(t.r_row)
            .fill(color_u32(pal.bg_dark))
            .border(1.0, t.hair)
            .child(swatch_dot(color_u32(pal.bg), t.hair))
            .child(swatch_dot(color_u32(pal.bg_light), t.hair))
            .child(swatch_dot(color_u32(pal.brand), Color::TRANSPARENT))
            .child(swatch_dot(color_u32(pal.accent), Color::TRANSPARENT))
    } else {
        row()
            .gap(4.0)
            .items_center()
            .px(6.0)
            .py(4.0)
            .radius(t.r_row)
            .fill(t.well)
            .border(1.0, t.hair)
            .child(swatch_dot(t.pane, t.hair))
            .child(swatch_dot(t.card_raised, t.hair))
            .child(swatch_dot(t.brand, Color::TRANSPARENT))
            .child(swatch_dot(t.link, Color::TRANSPARENT))
    };

    let desktop_card = row()
        .key("pal-card-desktop-omarchy")
        .w_full()
        .px(12.0)
        .py(10.0)
        .gap(12.0)
        .items_center()
        .radius(t.r_card)
        .fill(if is_desktop_theme {
            t.brand_soft
        } else {
            t.card
        })
        .border(
            1.0,
            if is_desktop_theme {
                t.brand
            } else {
                t.hair_strong
            },
        )
        .hover_fill(if is_desktop_theme {
            t.brand_soft
        } else {
            k.c.hover
        })
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(|st: &mut DesktopState| {
            st.select_theme_id("desktop");
            st.save_prefs();
            st.send_command(BackendCommand::LoadDesktopTheme);
            st.send_command(BackendCommand::SetDesktopThemePolling { enabled: true });
        })
        .child(desktop_swatches)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(
                    text("Follow Desktop (Omarchy)")
                        .font(k.ty.ui_medium)
                        .color(if is_desktop_theme { t.brand } else { t.text })
                        .truncate(),
                )
                .child(
                    text(format!("Live sync · {desktop_name}"))
                        .font(k.ty.small)
                        .color(t.muted)
                        .truncate(),
                ),
        )
        .child(if is_desktop_theme {
            badge_pill("Active", t.brand, t.brand.alpha(0.18), k, t)
        } else {
            badge_pill("Live", t.link, t.well, k, t)
        });

    let mut palette_grid = col().w_full().gap(8.0).child(desktop_card);
    for chunk in PALETTES.chunks(2).enumerate() {
        let (row_idx, pair) = chunk;
        let mut grid_row = row().key(format!("pal-row-{row_idx}")).w_full().gap(8.0);
        for (offset, pal) in pair.iter().enumerate() {
            let idx = row_idx * 2 + offset;
            let selected = !is_desktop_theme && s.app.palette_index == idx;
            let previewed = s.app.preview_palette_index == Some(idx);
            grid_row = grid_row.child(render_palette_card(idx, pal, selected, previewed, k, t));
        }
        if pair.len() == 1 {
            grid_row = grid_row.child(el().grow(1.0).min_w(0.0));
        }
        palette_grid = palette_grid.child(grid_row);
    }

    // 3. Layout & Reading Controls (all persist prefs on change)
    let density_ctrl = segmented_row(
        "Density",
        k,
        t,
        Density::ALL.iter().copied().map(|d| {
            let active = s.app.density == d;
            (
                d.label(),
                active,
                Box::new(move |st: &mut DesktopState| {
                    st.app.density = d;
                    st.save_prefs();
                }) as Box<dyn Fn(&mut DesktopState)>,
            )
        }),
    );

    let width_ctrl = segmented_row(
        "Column Width",
        k,
        t,
        ColumnWidth::ALL.iter().copied().map(|w| {
            let active = s.app.column_width == w;
            (
                w.label(),
                active,
                Box::new(move |st: &mut DesktopState| {
                    st.app.column_width = w;
                    st.save_prefs();
                }) as Box<dyn Fn(&mut DesktopState)>,
            )
        }),
    );

    let thinking_ctrl = segmented_row(
        "Thinking",
        k,
        t,
        ThinkingMode::ALL.iter().copied().map(|m| {
            let active = s.app.thinking_mode == m;
            (
                m.label(),
                active,
                Box::new(move |st: &mut DesktopState| {
                    st.app.thinking_mode = m;
                    st.save_prefs();
                }) as Box<dyn Fn(&mut DesktopState)>,
            )
        }),
    );

    let font_size_row = row()
        .w_full()
        .items_center()
        .justify_between()
        .gap(12.0)
        .child(text("Font Size").font(k.ty.ui_medium).color(t.text))
        .child(
            row()
                .gap(6.0)
                .items_center()
                .child(secondary_button("−", k, t, |st: &mut DesktopState| {
                    st.app.font_size = (st.app.font_size - 1.0).clamp(11.0, 20.0);
                    st.save_prefs();
                }))
                .child(
                    el().w(54.0)
                        .py(4.0)
                        .center()
                        .radius(t.r_control)
                        .fill(t.well)
                        .border(1.0, t.hair)
                        .child(
                            text(format!("{:.0}px", s.app.font_size))
                                .font(k.ty.mono)
                                .color(t.text),
                        ),
                )
                .child(secondary_button("+", k, t, |st: &mut DesktopState| {
                    st.app.font_size = (st.app.font_size + 1.0).clamp(11.0, 20.0);
                    st.save_prefs();
                }))
                .child(secondary_button("Reset", k, t, |st: &mut DesktopState| {
                    st.app.font_size = 14.0;
                    st.save_prefs();
                })),
        );

    let tabs_toggle = toggle_setting_row(
        "Session Tabs",
        "Show the open session tab strip across the top of the workspace",
        s.app.show_session_tabs,
        k,
        t,
        |st: &mut DesktopState| {
            st.app.show_session_tabs = !st.app.show_session_tabs;
            st.save_prefs();
        },
    );

    let fold_toggle = toggle_setting_row(
        "Fold Activity",
        "Group consecutive thinking and tool calls into compact collapsible rows",
        s.app.fold_activity,
        k,
        t,
        |st: &mut DesktopState| {
            st.app.fold_activity = !st.app.fold_activity;
            st.save_prefs();
        },
    );

    let body = col()
        .w_full()
        .padding(16.0)
        .gap(16.0)
        .child(
            col()
                .w_full()
                .gap(8.0)
                .child(text("LOOK").font(k.ty.small_medium).color(t.faint))
                .child(look_row),
        )
        .child(
            col()
                .w_full()
                .gap(8.0)
                .child(
                    row()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .child(
                            text(format!("PALETTES ({})", PALETTES.len()))
                                .font(k.ty.small_medium)
                                .color(t.faint),
                        )
                        .child(
                            text("Hover any palette to preview live")
                                .font(k.ty.small)
                                .color(t.faint),
                        ),
                )
                .child(palette_grid),
        )
        .child(
            col()
                .w_full()
                .gap(10.0)
                .pt(4.0)
                .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
                .child(
                    text("LAYOUT & READING")
                        .font(k.ty.small_medium)
                        .color(t.faint),
                )
                .child(density_ctrl)
                .child(width_ctrl)
                .child(thinking_ctrl)
                .child(font_size_row)
                .child(tabs_toggle)
                .child(fold_toggle),
        );

    let card = col()
        .w_full()
        .min_h(0.0)
        .child(header)
        .child(
            col()
                .key("appearance-scroll")
                .w_full()
                .h(540.0)
                .shrink()
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(body)
                .scroll_bar(k),
        );

    push_modal(
        overlays,
        "appearance",
        660.0,
        680.0,
        false,
        t,
        card,
        close_active_modal,
    );
}

fn render_palette_card(
    idx: usize,
    pal: &PaletteDef,
    selected: bool,
    previewed: bool,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let pal_id = pal.id;
    let swatches = row()
        .gap(4.0)
        .items_center()
        .px(6.0)
        .py(4.0)
        .radius(t.r_row)
        .fill(color_u32(pal.bg_dark))
        .border(1.0, t.hair)
        .child(swatch_dot(color_u32(pal.bg), t.hair))
        .child(swatch_dot(color_u32(pal.bg_light), t.hair))
        .child(swatch_dot(color_u32(pal.brand), Color::TRANSPARENT))
        .child(swatch_dot(color_u32(pal.accent), Color::TRANSPARENT));

    let border_col = if selected {
        t.brand
    } else if previewed {
        t.link
    } else {
        t.hair
    };

    row()
        .key(format!("pal-card-{}", pal.id))
        .grow(1.0)
        .min_w(0.0)
        .px(10.0)
        .py(8.0)
        .gap(10.0)
        .items_center()
        .radius(t.r_card)
        .fill(if selected { t.brand_soft } else { t.card })
        .border(1.0, border_col)
        .hover_fill(if selected { t.brand_soft } else { k.c.hover })
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(move |st: &mut DesktopState| {
            st.select_theme_id(pal_id);
            st.save_prefs();
        })
        .on_hover_change(move |st: &mut DesktopState, inside: bool, _tx: &mut Tx| {
            if inside {
                st.app.preview_palette_index = Some(idx);
            } else if st.app.preview_palette_index == Some(idx) {
                st.app.preview_palette_index = None;
            }
        })
        .child(swatches)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(1.0)
                .child(
                    text(pal.name)
                        .font(k.ty.small_medium)
                        .color(if selected { t.brand } else { t.text })
                        .truncate(),
                )
                .child(
                    text(if pal.is_light { "Light" } else { "Dark" })
                        .font(k.ty.small)
                        .color(t.faint),
                ),
        )
        .child(if selected {
            icons::svg(&icons::CHECK, 14.0, t.brand)
        } else {
            el()
        })
}

fn swatch_dot(fill: Color, border: Color) -> El {
    el().size(12.0, 12.0)
        .radius(3.0)
        .fill(fill)
        .border(1.0, border)
}

fn segmented_row<'a>(
    label: &str,
    k: &Kit,
    t: &PocketTokens,
    options: impl IntoIterator<Item = (&'a str, bool, Box<dyn Fn(&mut DesktopState)>)>,
) -> El {
    let mut group = row()
        .padding(3.0)
        .gap(3.0)
        .radius(t.r_control)
        .fill(t.well)
        .border(1.0, t.hair);

    for (opt_label, active, on_press) in options {
        group = group.child(
            row()
                .px(10.0)
                .py(4.0)
                .radius(t.r_row)
                .fill(if active {
                    t.card_raised
                } else {
                    Color::TRANSPARENT
                })
                .border(
                    1.0,
                    if active {
                        t.hair_strong
                    } else {
                        Color::TRANSPARENT
                    },
                )
                .hover_fill(if active { t.card_raised } else { k.c.hover })
                .cursor(Cursor::Pointer)
                .hit()
                .on_press(move |st: &mut DesktopState| on_press(st))
                .child(
                    text(opt_label)
                        .font(k.ty.small_medium)
                        .color(if active { t.text } else { t.muted }),
                ),
        );
    }

    row()
        .w_full()
        .items_center()
        .justify_between()
        .gap(12.0)
        .child(text(label).font(k.ty.ui_medium).color(t.text))
        .child(group)
}

fn toggle_setting_row(
    title: &str,
    desc: &str,
    on: bool,
    k: &Kit,
    t: &PocketTokens,
    on_toggle: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let track = row()
        .w(36.0)
        .h(20.0)
        .px(2.0)
        .items_center()
        .justify_start()
        .radius(t.r_pill)
        .fill(if on { t.brand } else { t.well })
        .border(1.0, if on { t.brand } else { t.hair_strong })
        .child(if on { el().grow(1.0) } else { el() })
        .child(
            el().size(14.0, 14.0)
                .radius(t.r_pill)
                .fill(if on { t.brand_ink } else { t.muted }),
        );

    row()
        .w_full()
        .px(10.0)
        .py(8.0)
        .gap(12.0)
        .items_center()
        .radius(t.r_card)
        .fill(t.card)
        .border(1.0, t.hair)
        .hover_fill(k.c.hover)
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(on_toggle)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(1.0)
                .child(text(title).font(k.ty.ui_medium).color(t.text))
                .child(text(desc).font(k.ty.small).color(t.muted).wrap()),
        )
        .child(track)
}

// ---------------------------------------------------------------------------
// Connect to Server Modal
// ---------------------------------------------------------------------------

fn push_connect(overlays: &mut Vec<El>, s: &DesktopState, k: &Kit, t: &PocketTokens) {
    let header = modal_header_with_icon(
        &icons::GLOBE,
        "Connect to Pi Pocket Server",
        Some("Link Pi Pocket Desktop to a local or remote Pi Pocket server."),
        k,
        t,
        close_active_modal,
    );

    let (status_dot, status_bg, status_detail) = match &s.app.connection {
        ConnectionStatus::Connected { url } => (t.ok, t.ok_soft, format!("Connected to {url}")),
        ConnectionStatus::Connecting { url } => (t.link, t.card, format!("Connecting to {url}…")),
        ConnectionStatus::Discovering => (
            t.link,
            t.card,
            "Discovering local Pi Pocket server…".to_string(),
        ),
        ConnectionStatus::Reconnecting {
            url,
            attempt,
            reason,
        } => (
            t.warn,
            t.warn_soft,
            format!("Reconnecting to {url} (attempt {attempt}): {reason}"),
        ),
        ConnectionStatus::Error { message } => (t.err, t.err_soft, message.clone()),
        ConnectionStatus::Disconnected => (
            t.faint,
            t.card,
            "Not connected to a server".to_string(),
        ),
    };

    let status_banner = row()
        .w_full()
        .px(12.0)
        .py(9.0)
        .gap(8.0)
        .items_center()
        .radius(t.r_card)
        .fill(status_bg)
        .border(1.0, status_dot.alpha(0.35))
        .child(el().size(8.0, 8.0).radius(t.r_pill).fill(status_dot))
        .child(
            text(status_detail)
                .font(k.ty.small_medium)
                .color(t.text)
                .grow(1.0)
                .min_w(0.0)
                .wrap(),
        );

    let url_field = col()
        .w_full()
        .gap(4.0)
        .child(text("Server URL").font(k.ty.small_medium).color(t.muted))
        .child(
            TextInput::new(&s.connect_url_edit)
                .placeholder("http://127.0.0.1:8787")
                .width(None)
                .autofocus()
                .on_edit(|st: &mut DesktopState| &mut st.connect_url_edit)
                .on_submit(|st: &mut DesktopState, _tx: &mut Tx| {
                    submit_connect(st);
                })
                .build(k),
        );

    let token_field = col()
        .w_full()
        .gap(4.0)
        .child(
            text("Bearer Token (optional)")
                .font(k.ty.small_medium)
                .color(t.muted),
        )
        .child(
            TextInput::new(&s.connect_token_edit)
                .secure()
                .placeholder("Paste server access token…")
                .width(None)
                .on_edit(|st: &mut DesktopState| &mut st.connect_token_edit)
                .on_submit(|st: &mut DesktopState, _tx: &mut Tx| {
                    submit_connect(st);
                })
                .build(k),
        );

    let actions = row()
        .w_full()
        .gap(8.0)
        .flex_wrap()
        .items_center()
        .child(primary_button("Connect", k, t, submit_connect))
        .child(secondary_button(
            "Start Local Pi Pocket Server",
            k,
            t,
            |st: &mut DesktopState| {
                st.dispatch(AppAction::SpawnLocalServer);
            },
        ))
        .child(
            row()
                .key("connect-open-invite-qr")
                .px(10.0)
                .py(5.5)
                .gap(5.5)
                .items_center()
                .radius(t.r_control)
                .fill(t.card)
                .border(1.0, t.hair_strong)
                .hover_fill(k.c.hover)
                .cursor(Cursor::Pointer)
                .hit()
                .on_press(|st: &mut DesktopState| {
                    st.app.active_modal = None;
                    st.open_overlay(Overlay::Invite);
                })
                .child(icons::svg(&icons::QR_CODE, 13.0, t.brand))
                .child(text("Invite / Phone QR").font(k.ty.small_medium).color(t.text)),
        );

    let access_panel = overlays_parity::render_access_mode_panel("connect-access", false, s, k, t);

    let hint = col()
        .w_full()
        .padding(10.0)
        .gap(3.0)
        .radius(t.r_card)
        .fill(t.well)
        .border(1.0, t.hair)
        .child(
            text("Auto-discovery")
                .font(k.ty.small_medium)
                .color(t.text),
        )
        .child(
            col().w_full().min_w(0.0).child(
                text("Pi Pocket Desktop automatically discovers local server settings and tokens from ~/.pi-pocket/config.json when available.")
                    .font(k.ty.small)
                    .color(t.muted)
                    .wrap(),
            ),
        );

    let body = col()
        .w_full()
        .padding(16.0)
        .gap(12.0)
        .child(status_banner)
        .child(access_panel)
        .child(url_field)
        .child(token_field)
        .child(actions)
        .child(hint);

    let card = col().w_full().min_h(0.0).child(header).child(
        col()
            .key("connect-scroll")
            .w_full()
            .max_h(520.0)
            .shrink()
            .min_h(0.0)
            .scroll(ScrollSpec::default())
            .child(body)
            .scroll_bar(k),
    );

    push_modal(
        overlays,
        "connect",
        560.0,
        620.0,
        false,
        t,
        card,
        close_active_modal,
    );
}

fn submit_connect(st: &mut DesktopState) {
    let url = st.connect_url_edit.text.trim().to_string();
    if url.is_empty() {
        st.app.push_notice("warning", "Enter a server URL");
        return;
    }
    let token = st.connect_token_edit.text.trim().to_string();
    st.dispatch(AppAction::Connect { url, token });
    st.app.active_modal = None;
}

// ---------------------------------------------------------------------------
// Branch Picker Modal
// ---------------------------------------------------------------------------

fn push_branch_picker(overlays: &mut Vec<El>, s: &DesktopState, k: &Kit, t: &PocketTokens) {
    let room = s.app.active_room();
    let cid = room.map(|r| r.header.id);
    let branches = room.and_then(|r| r.branches.as_ref());

    let subtitle = branches.map(|b| {
        if b.changed {
            "Working tree has uncommitted changes"
        } else {
            "Select a local branch to check out"
        }
    });

    let header = modal_header_with_icon(
        &icons::BRANCH,
        "Switch Git Branch",
        subtitle,
        k,
        t,
        close_active_modal,
    );

    let mut list_inner = col().w_full().padding(12.0).gap(4.0);
    match (cid, branches) {
        (Some(id), Some(br)) if !br.local.is_empty() => {
            for b in &br.local {
                let name_cl = b.name.clone();
                let is_current = b.current;
                let mut item = row()
                    .key(format!("branch-{}", b.name))
                    .w_full()
                    .px(10.0)
                    .py(8.0)
                    .gap(8.0)
                    .items_center()
                    .radius(t.r_row)
                    .fill(if is_current {
                        t.ok_soft
                    } else {
                        Color::TRANSPARENT
                    })
                    .border(
                        1.0,
                        if is_current {
                            t.ok.alpha(0.35)
                        } else {
                            Color::TRANSPARENT
                        },
                    )
                    .hover_fill(if is_current { t.ok_soft } else { k.c.hover })
                    .cursor(Cursor::Pointer)
                    .hit()
                    .on_press(move |st: &mut DesktopState| {
                        if !is_current {
                            st.dispatch(AppAction::SwitchBranch {
                                id,
                                name: name_cl.clone(),
                                create: false,
                            });
                        }
                        st.app.active_modal = None;
                    })
                    .child(
                        col()
                            .grow(1.0)
                            .min_w(0.0)
                            .gap(2.0)
                            .child(
                                text(&b.name)
                                    .font(k.ty.mono)
                                    .color(if is_current { t.ok } else { t.text })
                                    .truncate(),
                            )
                            .child(
                                text(b.subject.as_deref().unwrap_or(""))
                                    .font(k.ty.small)
                                    .color(t.muted)
                                    .truncate(),
                            ),
                    );

                if is_current {
                    item = item.child(badge_pill("Current", t.ok, t.ok.alpha(0.18), k, t));
                }
                list_inner = list_inner.child(item);
            }
        }
        (Some(_), _) => {
            list_inner = list_inner.child(
                col().w_full().py(24.0).center().child(
                    text("No local branches loaded yet.")
                        .font(k.ty.small)
                        .color(t.muted),
                ),
            );
        }
        (None, _) => {
            list_inner = list_inner.child(
                col().w_full().py(24.0).center().child(
                    text("Open a session to switch git branches.")
                        .font(k.ty.small)
                        .color(t.muted),
                ),
            );
        }
    }

    let mut footer = row()
        .w_full()
        .px(16.0)
        .py(10.0)
        .items_center()
        .justify_between()
        .fill(t.card)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.hair);

    if let Some(id) = cid {
        footer = footer.child(secondary_icon_button(
            &icons::RELOAD,
            "Refresh branches",
            k,
            t,
            move |st| {
                st.dispatch(AppAction::LoadBranches(id));
            },
        ));
    } else {
        footer = footer.child(el());
    }
    footer = footer.child(secondary_button("Close", k, t, close_active_modal));

    let card = col()
        .w_full()
        .min_h(0.0)
        .child(header)
        .child(
            col()
                .key("branch-picker-scroll")
                .w_full()
                .h(320.0)
                .shrink()
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(list_inner)
                .scroll_bar(k),
        )
        .child(footer);

    push_modal(
        overlays,
        "branch-picker",
        500.0,
        500.0,
        false,
        t,
        card,
        close_active_modal,
    );
}

// ---------------------------------------------------------------------------
// Keyboard Shortcuts Modal
// ---------------------------------------------------------------------------

pub(super) fn push_shortcuts(overlays: &mut Vec<El>, k: &Kit, t: &PocketTokens) {
    let header = modal_header_with_icon(
        &icons::KEYBOARD,
        "Keyboard Shortcuts",
        Some("Global hotkeys and workspace navigation"),
        k,
        t,
        |st| {
            st.app.active_modal = None;
            st.overlay = None;
        },
    );

    let left_items = [
        (icons::mod_chord("K"), "Command Palette / Launcher"),
        (icons::mod_chord("F"), "Find in active session"),
        (icons::mod_chord("R"), "Search prompt history"),
        ("Alt 1..9".to_string(), "Jump to session 1–9"),
        (icons::mod_chord("N"), "New session"),
        (icons::mod_chord("B"), "Fold / expand sidebar"),
        (icons::mod_chord("\\"), "Toggle split pane"),
    ];
    let right_items = [
        ("Alt E".to_string(), "Toggle Files / Changes"),
        ("Alt T".to_string(), "Cycle thinking mode"),
        (icons::mod_chord("M"), "Switch model & reasoning"),
        ("Esc Esc".to_string(), "Stop active Pi run"),
        (icons::mod_chord("/"), "Show keyboard shortcuts"),
        (icons::mod_chord("Enter"), "Send prompt"),
    ];

    let build_col = |title: &str, items: &[(String, &str)]| -> El {
        let mut c = col()
            .grow(1.0)
            .min_w(0.0)
            .gap(8.0)
            .child(text(title).font(k.ty.small_medium).color(t.faint));
        for (keys, desc) in items {
            c = c.child(
                row()
                    .w_full()
                    .px(10.0)
                    .py(7.0)
                    .gap(10.0)
                    .items_center()
                    .justify_between()
                    .radius(t.r_row)
                    .fill(t.card)
                    .border(1.0, t.hair)
                    .child(
                        text(*desc)
                            .font(k.ty.small)
                            .color(t.body)
                            .grow(1.0)
                            .min_w(0.0)
                            .truncate(),
                    )
                    .child(
                        el().px(7.0)
                            .py(2.0)
                            .radius(4.0)
                            .fill(t.well)
                            .border(1.0, t.hair_strong)
                            .child(text(keys.as_str()).font(k.ty.mono).color(t.text)),
                    ),
            );
        }
        c
    };

    let body = row()
        .w_full()
        .padding(16.0)
        .gap(16.0)
        .items_start()
        .child(build_col("NAVIGATION & LAYOUT", &left_items))
        .child(build_col("INSPECTOR & AGENT", &right_items));

    let card = col().w_full().min_h(0.0).child(header).child(
        col()
            .key("shortcuts-scroll")
            .w_full()
            .h(360.0)
            .shrink()
            .min_h(0.0)
            .scroll(ScrollSpec::default())
            .child(body)
            .scroll_bar(k),
    );

    push_modal(
        overlays,
        "shortcuts",
        660.0,
        480.0,
        false,
        t,
        card,
        |st| {
            st.app.active_modal = None;
            st.overlay = None;
        },
    );
}

// ---------------------------------------------------------------------------
// Shared Primitives & Formatters
// ---------------------------------------------------------------------------

pub(super) fn checkbox_box(checked: bool, _k: &Kit, t: &PocketTokens) -> El {
    row()
        .size(18.0, 18.0)
        .center()
        .radius(4.0)
        .fill(if checked { t.brand } else { t.well })
        .border(1.0, if checked { t.brand } else { t.hair_strong })
        .child(if checked {
            icons::svg(&icons::CHECK, 11.5, t.brand_ink)
        } else {
            el()
        })
}

pub(super) fn badge_pill(label: &str, fg: Color, bg: Color, k: &Kit, t: &PocketTokens) -> El {
    el().px(7.0)
        .py(2.0)
        .radius(t.r_pill)
        .fill(bg)
        .child(text(label).font(k.ty.small_medium).color(fg))
}

pub(super) fn primary_button(
    label: &str,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    row()
        .px(12.0)
        .py(6.0)
        .radius(t.r_control)
        .fill(t.brand)
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(on_press)
        .child(text(label).font(k.ty.small_medium).color(t.brand_ink))
}

fn secondary_icon_button(
    icon: &'static rune::Icon,
    label: &str,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    row()
        .items_center()
        .gap(5.5)
        .px(11.0)
        .py(6.0)
        .radius(t.r_control)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .hover_fill(k.c.hover)
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(on_press)
        .child(icons::svg(icon, 13.0, t.muted))
        .child(text(label).font(k.ty.small_medium).color(t.text))
}

pub(super) fn secondary_button(
    label: &str,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    row()
        .px(11.0)
        .py(6.0)
        .radius(t.r_control)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .hover_fill(k.c.hover)
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(on_press)
        .child(text(label).font(k.ty.small_medium).color(t.text))
}

pub(super) fn path_basename(path: &str) -> &str {
    path.trim_end_matches('/')
        .rsplit('/')
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or(path)
}

fn format_context_window(tokens: u64) -> String {
    if tokens >= 1_000_000 {
        if tokens.is_multiple_of(1_000_000) {
            format!("{}M", tokens / 1_000_000)
        } else {
            format!("{:.1}M", tokens as f64 / 1_000_000.0)
        }
    } else if tokens >= 1_000 {
        format!("{}k", tokens / 1_000)
    } else {
        tokens.to_string()
    }
}

#[cfg(test)]
mod scroll_tests {
    use super::*;
    use rune::{Env, Runtime};
    use serde_json::json;

    fn make_rich_state() -> DesktopState {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");

        // Populate rich Extensions data (20 modules + rich capabilities/settings schema)
        let mut modules = Vec::new();
        for i in 0..20 {
            let tools: Vec<String> = (0..16).map(|j| format!("ext_{i}_tool_{j}")).collect();
            modules.push(json!({
                "file": format!("mod_{i:02}.mjs"),
                "title": format!("Extension Module #{i:02}"),
                "source": if i % 3 == 0 { "drop-in" } else { "bundled" },
                "summary": "Long summary description for scroll verification across list and inspector panes.",
                "enabled": i % 2 == 0,
                "required": i == 0,
                "extensions": [{
                    "name": format!("ext-{i}"),
                    "tools": tools,
                    "hooks": ["before_turn", "after_turn", "on_tool_call"],
                    "sections": ["guide", "rules", "examples"]
                }],
                "web": {
                    "settings": true,
                    "routes": [
                        "GET /api/x/mod/status",
                        "POST /api/x/mod/action",
                        "GET /api/x/mod/items",
                        "DELETE /api/x/mod/items/:id"
                    ],
                    "commands": ["cmd-a", "cmd-b", "cmd-c", "cmd-d"]
                }
            }));
        }
        st.app.extensions = Some(
            serde_json::from_value(json!({
                "modules": modules,
                "guard": { "installed": true, "enabled": true, "mode": "audit" },
                "dropIns": "/tmp/pi-pocket-dropins"
            }))
            .expect("valid ExtensionsResponse fixture"),
        );
        st.app.extension_settings.insert(
            "mod_00.mjs".to_string(),
            serde_json::from_value(json!({
                "module": "mod_00.mjs",
                "fields": [
                    { "name": "mode", "label": "Mode", "type": "select", "description": "Execution mode", "default": "auto", "choices": [{"value": "auto", "label": "Auto"}, {"value": "strict", "label": "Strict"}] },
                    { "name": "flag_a", "label": "Enable Feature A", "type": "boolean", "description": "Toggle A", "default": true },
                    { "name": "flag_b", "label": "Enable Feature B", "type": "boolean", "description": "Toggle B", "default": false },
                    { "name": "endpoint", "label": "Endpoint URL", "type": "string", "description": "Target endpoint", "default": "https://example.local" },
                    { "name": "timeout", "label": "Timeout (ms)", "type": "number", "description": "Request timeout", "default": 5000 }
                ]
            }))
            .expect("valid ExtensionSettingsSchema fixture"),
        );

        // Populate rich Gallery Discover + Updates + Diff Preview
        let entries: Vec<_> = (0..18)
            .map(|i| {
                json!({
                    "kind": "extension",
                    "name": format!("gallery-ext-{i:02}"),
                    "title": format!("Community Extension #{i:02}"),
                    "description": "A rich community extension with plenty of metadata to overflow the Discover viewport.",
                    "tags": ["productivity", "tools", "ai"],
                    "version": "1.2.3",
                    "pin": "sha256:abcdef0123456789"
                })
            })
            .collect();
        let installed: Vec<_> = (0..12)
            .map(|i| {
                json!({
                    "kind": "extension",
                    "name": if i == 0 { "demo-ext".to_string() } else { format!("installed-ext-{i:02}") },
                    "title": format!("Installed Gallery Extension #{i:02}"),
                    "version": "1.0.0",
                    "enabled": true,
                    "update": { "version": "2.0.0", "pin": "sha256:9999" }
                })
            })
            .collect();
        st.app.gallery_index = Some(
            serde_json::from_value(json!({
                "address": "https://gallery.pi-pocket.test/index.json",
                "entries": entries,
                "installed": installed
            }))
            .expect("valid GalleryIndexResponse fixture"),
        );
        let diff_lines: String = (0..40)
            .map(|i| format!("+ added line {i:02} in extension update diff preview\n"))
            .collect();
        st.app.gallery_update_preview = Some(
            serde_json::from_value(json!({
                "name": "demo-ext",
                "title": "Demo Extension",
                "diff": diff_lines,
                "enabled": true,
                "to": { "version": "2.0.0", "pin": "sha256:9999" }
            }))
            .expect("valid GalleryUpdatePreview fixture"),
        );

        // Populate Providers & Usage
        st.app.providers = (0..14)
            .map(|i| {
                serde_json::from_value(json!({
                    "id": format!("prov-{i:02}"),
                    "name": format!("Provider #{i:02}"),
                    "configured": i % 2 == 0,
                    "apiKey": true,
                    "models": 12
                }))
                .expect("valid ProviderRow fixture")
            })
            .collect();
        let usage_providers: Vec<_> = (0..10)
            .map(|i| {
                json!({
                    "id": format!("prov-{i:02}"),
                    "name": format!("Provider #{i:02}"),
                    "kind": "subscription",
                    "status": "ok",
                    "windows": [
                        { "label": "5h window", "usedPercent": 42.0, "resetAt": 1_797_550_000_000u64 },
                        { "label": "7d window", "usedPercent": 67.0, "resetAt": 1_797_800_000_000u64 }
                    ]
                })
            })
            .collect();
        st.app.usage_snapshot = Some(
            serde_json::from_value(json!({
                "providers": usage_providers
            }))
            .expect("valid UsageSnapshot fixture"),
        );

        // Populate Background tasks + tall ANSI output on active room
        if let Some(cid) = st.app.active_session
            && let Some(room) = st.app.rooms.get_mut(&cid)
        {
            room.background = (0..12)
                .map(|i| {
                    serde_json::from_value(json!({
                        "id": format!("bg-{i:02}"),
                        "taskId": i + 1,
                        "command": format!("cargo test --package crate_{i:02}"),
                        "status": if i == 0 { "running" } else { "exited" },
                        "code": if i == 0 { serde_json::Value::Null } else { json!(0) }
                    }))
                    .expect("valid BackgroundTaskItem fixture")
                })
                .collect();
            room.selected_bg_task = Some(1);
            room.selected_bg_output = Some(
                (0..60)
                    .map(|i| format!("\x1b[32m[line {i:02}]\x1b[0m background task log output\n"))
                    .collect(),
            );
        }

        // Populate Artifacts & Pi Sessions
        st.app.artifacts = (0..20)
            .map(|i| {
                serde_json::from_value(json!({
                    "id": format!("art-{i:02}"),
                    "session": st.app.active_session.unwrap_or(1),
                    "title": format!("Artifact Document #{i:02}"),
                    "type": "html",
                    "versions": 3,
                    "current": 3
                }))
                .expect("valid ArtifactOverviewEntry fixture")
            })
            .collect();
        st.app.pi_sessions = (0..20)
            .map(|i| {
                serde_json::from_value(json!({
                    "path": format!("/tmp/pi-sessions/sess_{i:02}.jsonl"),
                    "title": format!("CLI Session #{i:02}"),
                    "cwd": "/mnt/games/Development/pi-pocket-rune",
                    "messages": 24
                }))
                .expect("valid PiCliSessionItem fixture")
            })
            .collect();

        st
    }

    fn verify_scrolls(
        st: DesktopState,
        viewport: (f32, f32),
        panel_key: &str,
        scroll_key: &str,
        label: &str,
    ) {
        let mut rt = Runtime::new(st, crate::ui::render_root, viewport, Env::new(true, 1.0));
        rt.frame(0.0);

        let dupes = rt.duplicate_keys();
        assert!(
            dupes.is_empty(),
            "{label} ({viewport:?}): duplicate keys found: {dupes:?}"
        );

        let panel_rect = rt
            .presented(panel_key)
            .unwrap_or_else(|| panic!("{label} ({viewport:?}): missing panel `{panel_key}`"))
            .0;
        let scroll_rect = rt
            .presented(scroll_key)
            .unwrap_or_else(|| panic!("{label} ({viewport:?}): missing scroll `{scroll_key}`"))
            .0;

        assert!(
            scroll_rect[3] >= 40.0,
            "{label} ({viewport:?}): scroll `{scroll_key}` collapsed to height {:.1}",
            scroll_rect[3]
        );
        assert!(
            scroll_rect[1] + scroll_rect[3] <= panel_rect[1] + panel_rect[3] + 1.5,
            "{label} ({viewport:?}): scroll `{scroll_key}` bottom ({:.1}) overflows panel `{panel_key}` bottom ({:.1})",
            scroll_rect[1] + scroll_rect[3],
            panel_rect[1] + panel_rect[3]
        );

        let (_, max_y) = rt
            .scroll_max_f64(scroll_key)
            .unwrap_or_else(|| panic!("{label} ({viewport:?}): `{scroll_key}` is not a live scroll viewport"));
        assert!(
            max_y > 10.0,
            "{label} ({viewport:?}): expected `{scroll_key}` to overflow (max_y={max_y:.1}, rect={scroll_rect:?})"
        );

        let before = rt.scroll_offset_f64(scroll_key).map_or(0.0, |(_, y)| y);
        let cx = scroll_rect[0] + scroll_rect[2] * 0.5;
        let cy = scroll_rect[1] + scroll_rect[3] * 0.5;
        rt.wheel(cx, cy, -160.0);
        for step in 1..=6 {
            rt.frame(step as f64 * 0.016);
        }
        let after = rt.scroll_offset_f64(scroll_key).map_or(0.0, |(_, y)| y);
        assert!(
            after > before + 1.0,
            "{label} ({viewport:?}): wheel at ({cx:.1}, {cy:.1}) did NOT scroll `{scroll_key}` (before={before:.1}, after={after:.1}, max_y={max_y:.1})"
        );
    }

    #[test]
    fn extensions_and_settings_dialogs_scroll_at_standard_and_short_viewports() {
        for viewport in [(1440.0, 900.0), (1100.0, 520.0)] {
            // Extensions: Installed left list
            {
                let mut st = make_rich_state();
                st.app.active_modal = Some(ActiveModal::Extensions);
                st.ext_tab = 0;
                verify_scrolls(
                    st,
                    viewport,
                    "extensions-panel",
                    "ext-module-list-scroll",
                    "Extensions/Installed/List",
                );
            }
            // Extensions: Installed right inspector
            {
                let mut st = make_rich_state();
                st.app.active_modal = Some(ActiveModal::Extensions);
                st.ext_tab = 0;
                verify_scrolls(
                    st,
                    viewport,
                    "extensions-panel",
                    "ext-inspector-scroll",
                    "Extensions/Installed/Inspector",
                );
            }
            // Extensions: Discover tab
            {
                let mut st = make_rich_state();
                st.app.active_modal = Some(ActiveModal::Extensions);
                st.ext_tab = 1;
                verify_scrolls(
                    st,
                    viewport,
                    "extensions-panel",
                    "ext-discover-scroll",
                    "Extensions/Discover",
                );
            }
            // Extensions: Updates tab + Gallery diff scroll
            {
                let mut st = make_rich_state();
                st.app.active_modal = Some(ActiveModal::Extensions);
                st.ext_tab = 2;
                st.app.gallery_update_preview = None;
                verify_scrolls(
                    st,
                    viewport,
                    "extensions-panel",
                    "ext-updates-scroll",
                    "Extensions/Updates",
                );
            }
            {
                let mut st = make_rich_state();
                st.app.active_modal = Some(ActiveModal::Extensions);
                st.ext_tab = 2;
                verify_scrolls(
                    st,
                    viewport,
                    "extensions-panel",
                    "gal-diff-scroll-demo-ext",
                    "Extensions/Updates/Diff",
                );
            }
            // Settings & Auto-Compact
            {
                let mut st = make_rich_state();
                st.app.active_modal = Some(ActiveModal::Settings);
                verify_scrolls(
                    st,
                    viewport,
                    "settings-studio-panel",
                    "settings-modal-scroll",
                    "Settings",
                );
            }
            // Providers & Models
            {
                let mut st = make_rich_state();
                st.app.active_modal = Some(ActiveModal::Providers);
                verify_scrolls(
                    st,
                    viewport,
                    "providers-panel",
                    "providers-modal-scroll",
                    "Providers",
                );
            }
            // Usage & Spend
            {
                let mut st = make_rich_state();
                st.app.active_modal = Some(ActiveModal::UsageSpend);
                verify_scrolls(
                    st,
                    viewport,
                    "usage-spend-panel",
                    "usage-spend-scroll",
                    "UsageSpend",
                );
            }
            // Appearance & Themes
            {
                let mut st = make_rich_state();
                st.app.active_modal = Some(ActiveModal::Appearance);
                verify_scrolls(
                    st,
                    viewport,
                    "appearance-panel",
                    "appearance-scroll",
                    "Appearance",
                );
            }
            // Background Jobs: tasks list & ANSI output
            {
                let mut st = make_rich_state();
                st.app.active_modal = Some(ActiveModal::Background);
                verify_scrolls(
                    st,
                    viewport,
                    "background-panel",
                    "bg-tasks-scroll",
                    "Background/Tasks",
                );
            }
            {
                let mut st = make_rich_state();
                st.app.active_modal = Some(ActiveModal::Background);
                verify_scrolls(
                    st,
                    viewport,
                    "background-panel",
                    "bg-output-scroll",
                    "Background/Output",
                );
            }
            // Session Menu, Artifacts, Pi Sessions, Launcher
            {
                let mut st = make_rich_state();
                st.app.active_modal = Some(ActiveModal::SessionMenu);
                verify_scrolls(
                    st,
                    viewport,
                    "session-menu-panel",
                    "session-menu-scroll",
                    "SessionMenu",
                );
            }
            {
                let mut st = make_rich_state();
                st.app.active_modal = Some(ActiveModal::Artifacts);
                verify_scrolls(
                    st,
                    viewport,
                    "artifacts-panel",
                    "art-list-scroll",
                    "Artifacts",
                );
            }
            {
                let mut st = make_rich_state();
                st.app.active_modal = Some(ActiveModal::PiSessions);
                verify_scrolls(
                    st,
                    viewport,
                    "pi-sessions-panel",
                    "pi-sess-scroll",
                    "PiSessions",
                );
            }
            {
                let mut st = make_rich_state();
                st.app.launcher_open = true;
                verify_scrolls(
                    st,
                    viewport,
                    "launcher-panel",
                    "launcher-results",
                    "Launcher",
                );
            }
        }

        // Context & Auto-Compact scrolls cleanly when taller than a compact window
        {
            let mut st = make_rich_state();
            st.app.active_modal = Some(ActiveModal::ContextInfo);
            verify_scrolls(
                st,
                (1100.0, 380.0),
                "ctx-enhanced-panel",
                "ctx-enhanced-scroll",
                "ContextInfo/ShortViewport",
            );
        }
    }

    #[test]
    fn design_studio_parity_action_is_searchable_in_launcher() {
        let st = make_rich_state();
        let items = query_launcher_augmented(&st, ">design");
        assert!(
            items.iter().any(|it| it.id == "action:design" && it.title == "Design Studio"),
            "expected Design Studio action in launcher results: {items:?}"
        );
    }
}
