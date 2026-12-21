use std::collections::{HashMap, HashSet};

use pp_design::TypeScale;
use pp_protocol::types::{ConversationId, SubagentBoardEntry, SubagentRunsOn};
use pp_state::family::FamilyIndex;
use pp_state::AppAction;
use rune::{
    Color, Cursor, El, Key, KeyEvent, Mods, ScrollSpec, TextEdit, TextStyle, Tx, col, el, row,
    text,
};
use rune_kit::{Kit, TextInput};

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketScrollBar, PocketTokens};
use crate::ui::icons;
use crate::ui::sheets_settings::widgets::{kit_focus_ring, sheet_button, sheet_toggle};
use crate::worker::BackendCommand;

use super::{
    SUBAGENTS_CELL_LIMIT, SUBAGENTS_SEARCH_KEY,
    SUBAGENTS_TILE_LIMIT, WorkState, action_chip,
    icon_action_chip, is_board_expanded, lookup_approval_id, model_badge, open_room, small_pill, strip_markdown_preview, toggle_board_expanded, work_state_icon,
};

// ---------------------------------------------------------------------------
// 2A. Subagents Board
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct BoardAgent {
    conv_id: ConversationId,
    parent_id: ConversationId,
    parent_title: String,
    parent_folder: String,
    name: String,
    state: WorkState,
    runs_on: Option<SubagentRunsOn>,
    asked: Option<String>,
    error: Option<String>,
    unresolved_failure: bool,
    dismiss_at: u64,
    timestamp: u64,
    approval_id: Option<String>,
    approval_label: Option<String>,
}

impl BoardAgent {
    fn model_label(&self) -> Option<(String, Option<String>, bool)> {
        self.runs_on.as_ref().and_then(|ro| {
            if ro.name.trim().is_empty() {
                None
            } else {
                Some((ro.name.clone(), ro.thinking.clone(), ro.other))
            }
        })
    }
}

fn collect_subagents_board_items(s: &DesktopState) -> Vec<BoardAgent> {
    let family = FamilyIndex::build(&s.app.sessions);
    let mut out: Vec<BoardAgent> = Vec::new();
    let mut seen: HashSet<ConversationId> = HashSet::new();

    let resolve_parent =
        |raw_parent: ConversationId, sub_id: ConversationId| -> (ConversationId, String, String) {
            let pid = if raw_parent != 0 && raw_parent != sub_id {
                raw_parent
            } else {
                family.parent_of(sub_id).unwrap_or(raw_parent)
            };
            if let Some(sess) = s.app.session_by_id(pid) {
                (
                    pid,
                    sess.display_title().to_string(),
                    sess.folder_basename().to_string(),
                )
            } else if let Some(room) = s.app.rooms.get(&pid) {
                let folder = room
                    .header
                    .cwd
                    .trim_end_matches('/')
                    .rsplit('/')
                    .next()
                    .unwrap_or("")
                    .to_string();
                (pid, room.display_title().to_string(), folder)
            } else {
                (pid, format!("Session #{pid}"), String::new())
            }
        };

    let push_entry = |entry: &SubagentBoardEntry,
                      out: &mut Vec<BoardAgent>,
                      seen: &mut HashSet<ConversationId>| {
        let sub_id = if entry.conversation_id != 0 {
            entry.conversation_id
        } else {
            entry.id
        };
        if !seen.insert(sub_id) {
            return;
        }
        let (parent_id, parent_title, parent_folder) = resolve_parent(entry.id, sub_id);
        let approval_hit = lookup_approval_id(s, parent_id, sub_id);
        let approval_label = approval_hit.as_ref().map(|(_, l)| l.clone()).or_else(|| {
            entry.approval.as_ref().map(|ab| {
                if !ab.subject.trim().is_empty() {
                    format!("{} · {}", ab.tool, ab.subject)
                } else {
                    ab.tool.clone()
                }
            })
        });
        let ts = entry.answered_at.or(entry.asked_at).unwrap_or(0);
        out.push(BoardAgent {
            conv_id: sub_id,
            parent_id,
            parent_title,
            parent_folder,
            name: if entry.name.trim().is_empty() {
                format!("agent-{sub_id}")
            } else {
                entry.name.clone()
            },
            state: WorkState::from_str_state(entry.derived_state()),
            runs_on: entry.runs_on.clone(),
            asked: entry.asked.clone(),
            error: entry.error.clone(),
            unresolved_failure: entry.is_unresolved_failure(),
            dismiss_at: ts,
            timestamp: ts,
            approval_id: approval_hit.map(|(id, _)| id),
            approval_label,
        });
    };

    for entry in &s.app.subagents_board {
        push_entry(entry, &mut out, &mut seen);
    }

    // Also include the subagents of the open room not yet in s.app.subagents_board. A room that
    // the person left is stale (X-236): its subagents come from the board only.
    if let Some(pid) = s.app.active_session
        && let Some(room) = open_room(s, pid)
    {
        for sub in &room.subagents {
            if !seen.insert(sub.conversation_id) {
                continue;
            }
            let (parent_id, parent_title, parent_folder) = resolve_parent(pid, sub.conversation_id);
            let approval_hit = lookup_approval_id(s, parent_id, sub.conversation_id);
            let approval_label = approval_hit.as_ref().map(|(_, l)| l.clone()).or_else(|| {
                sub.approval.as_ref().map(|ab| {
                    if !ab.subject.trim().is_empty() {
                        format!("{} · {}", ab.tool, ab.subject)
                    } else {
                        ab.tool.clone()
                    }
                })
            });
            let ts = sub.answered_at.or(sub.asked_at).unwrap_or(0);
            out.push(BoardAgent {
                conv_id: sub.conversation_id,
                parent_id,
                parent_title,
                parent_folder,
                name: if sub.name.trim().is_empty() {
                    format!("agent-{}", sub.conversation_id)
                } else {
                    sub.name.clone()
                },
                state: WorkState::from_str_state(sub.derived_state()),
                runs_on: sub.runs_on.clone(),
                asked: sub.asked.clone().or_else(|| sub.task.clone()),
                error: sub.error.clone(),
                unresolved_failure: sub.is_unresolved_failure(),
                dismiss_at: ts,
                timestamp: ts,
                approval_id: approval_hit.map(|(id, _)| id),
                approval_label,
            });
        }
    }

    // Sort active/attention states first, then newest first within each state
    out.sort_by(|a, b| {
        a.state
            .cmp(&b.state)
            .then_with(|| b.timestamp.cmp(&a.timestamp))
            .then_with(|| a.parent_title.cmp(&b.parent_title))
            .then_with(|| a.name.cmp(&b.name))
    });
    out
}

pub(super) fn render_subagents_board(s: &DesktopState, k: &Kit) -> El {
    let t = k.ext::<PocketTokens>();
    let all_agents = collect_subagents_board_items(s);

    let mut c_waiting = 0usize;
    let mut c_failed = 0usize;
    let mut c_working = 0usize;
    let mut c_queued = 0usize;
    let mut c_stopped = 0usize;
    let mut c_done = 0usize;
    let mut unique_parents: HashSet<ConversationId> = HashSet::new();

    for ag in &all_agents {
        unique_parents.insert(ag.parent_id);
        match ag.state {
            WorkState::Waiting => c_waiting += 1,
            WorkState::Working => c_working += 1,
            WorkState::Queued => c_queued += 1,
            WorkState::Failed => c_failed += 1,
            WorkState::Stopped => c_stopped += 1,
            WorkState::Done => c_done += 1,
        }
    }

    let filter = s.subagents_board_filter.as_str();
    let needle = s.subagents_board_search.trim().to_ascii_lowercase();

    let filtered_agents: Vec<&BoardAgent> = all_agents
        .iter()
        .filter(|ag| {
            let state_ok = match filter {
                "" | "all" => true,
                other => ag.state.label() == other,
            };
            if !state_ok {
                return false;
            }
            if needle.is_empty() {
                return true;
            }
            ag.name.to_ascii_lowercase().contains(&needle)
                || ag.parent_title.to_ascii_lowercase().contains(&needle)
                || ag
                    .asked
                    .as_deref()
                    .is_some_and(|q| q.to_ascii_lowercase().contains(&needle))
                || ag
                    .runs_on
                    .as_ref()
                    .is_some_and(|ro| ro.name.to_ascii_lowercase().contains(&needle))
                || ag
                    .error
                    .as_deref()
                    .is_some_and(|e| e.to_ascii_lowercase().contains(&needle))
        })
        .collect();

    // Header: Title, totals, Search input, Refresh, Close
    let fallback_edit = TextEdit::new(&s.subagents_board_search);
    let edit_ref = s
        .surface_text_edits
        .get(SUBAGENTS_SEARCH_KEY)
        .unwrap_or(&fallback_edit);
    let init_search = s.subagents_board_search.clone();
    let mut search_input = TextInput::new(edit_ref)
        .text_style(crate::ui::controls::editor_style(k.ty.ui_compact))
        .placeholder("Search agents, sessions, models…")
        .leading_icon(k.glyph.search)
        .width(None)
        .height(28.0)
        .on_edit(move |st: &mut DesktopState| {
            st.surface_text_edits
                .entry(SUBAGENTS_SEARCH_KEY.to_string())
                .or_insert_with(|| TextEdit::new(&init_search))
        })
        .on_change(|st: &mut DesktopState, _tx: &mut Tx| {
            if let Some(ed) = st.surface_text_edits.get(SUBAGENTS_SEARCH_KEY) {
                st.subagents_board_search = ed.text.clone();
            }
        });
    if !s.subagents_board_search.is_empty() {
        let clear_btn = sheet_button(
            el().key("subagents-board-search-clear")
                .size(24.0, 24.0)
                .center()
                .radius(t.r_row)
                .hover_fill(t.card_raised)
                .help("Clear search")
                .child(icons::svg(&icons::CLOSE, 11.5, t.muted).a11y_hidden()),
            "Clear search",
            false,
            k,
            |st: &mut DesktopState| {
                st.subagents_board_search.clear();
                if let Some(ed) = st.surface_text_edits.get_mut(SUBAGENTS_SEARCH_KEY) {
                    ed.clear();
                }
            },
        );
        search_input = search_input.trailing(clear_btn);
    }

    let title_block = row()
        .grow(1.0)
        .flex_basis(170.0)
        .min_w(0.0)
        .max_w_full()
        .gap(10.0)
        .items_center()
        .child(
            el().size(30.0, 30.0)
                .center()
                .radius(t.r_card)
                .fill(t.card)
                .border(1.0, t.hair)
                .child(icons::svg(&icons::LAYERS, 15.0, t.brand)),
        )
        .child(
            col()
                .grow(1.0)
                .fluid()
                .gap(1.0)
                .child(
                    text("Subagents Board")
                        .font(TypeScale::chrome().section.lh(18.0))
                        .color(t.text)
                        .truncate()
                        .fluid(),
                )
                .child(
                    text(format!(
                        "{} agents across {} sessions",
                        all_agents.len(),
                        unique_parents.len()
                    ))
                    .font(k.ty.small)
                    .color(t.muted)
                    .truncate()
                    .fluid(),
                ),
        );

    let header_actions = row()
        .gap(6.0)
        .items_center()
        .child(icon_action_chip(
            "subagents-board-refresh".to_string(),
            Some(&icons::RELOAD),
            "Refresh",
            None,
            t.text,
            t.card,
            t.hair,
            t.card_raised,
            &t,
            k,
            |s: &mut DesktopState| {
                s.send_command(BackendCommand::LoadSubagentsBoard);
            },
        ))
        .child(
            icon_action_chip(
                "subagents-board-close".to_string(),
                Some(&icons::CLOSE),
                "Close",
                None,
                t.muted,
                t.card,
                t.hair,
                t.card_raised,
                &t,
                k,
                |s: &mut DesktopState| {
                    s.close_workspace_board();
                },
            )
            .help("Close Subagents Board (Esc)"),
        );

    let header_controls = row()
        .grow(1.0)
        .flex_basis(350.0)
        .min_w(0.0)
        .max_w_full()
        .flex_wrap()
        .gaps(6.0, 8.0)
        .items_center()
        .justify_end()
        .child(
            el().grow(1.0)
                .flex_basis(180.0)
                .min_w(140.0)
                .max_w(320.0)
                .child(search_input.build(k).key("subagents-board-search-input")),
        )
        .child(header_actions);

    let header = row()
        .key("subagents-board-header")
        .w_full()
        .min_w(0.0)
        .min_h(56.0)
        .px(16.0)
        .py(10.0)
        .gaps(8.0, 10.0)
        .items_center()
        .flex_wrap()
        .fill(t.pane)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(title_block)
        .child(header_controls);

    // Filter bar: proportional status bar + filter pills
    let total_f = all_agents.len().max(1) as f32;
    let mut prop_bar = row()
        .key("subagents-prop-bar")
        .w_full()
        .h(5.0)
        .radius(t.r_pill)
        .fill(t.well)
        .clip_rounded(t.r_pill);
    for (count, color) in [
        (c_waiting, t.warn),
        (c_failed, t.err),
        (c_working, t.brand),
        (c_queued, t.faint),
        (c_stopped, t.muted),
        (c_done, t.ok),
    ] {
        if count > 0 {
            prop_bar = prop_bar.child(el().grow(count as f32 / total_f).h_full().fill(color));
        }
    }

    let mut filter_defs: Vec<(&str, &str, usize, Color)> = vec![
        ("", "All", all_agents.len(), t.text),
        ("waiting", "Waiting", c_waiting, t.warn),
        ("failed", "Failed", c_failed, t.err),
        ("working", "Working", c_working, t.brand),
    ];
    if c_queued > 0 {
        filter_defs.push(("queued", "Queued", c_queued, t.muted));
    }
    filter_defs.push(("stopped", "Stopped", c_stopped, t.muted));
    filter_defs.push(("done", "Done", c_done, t.ok));

    let mut pills = row()
        .w_full()
        .min_w(0.0)
        .flex_wrap()
        .gaps(6.0, 6.0)
        .items_center();
    for (val, label, count, accent) in filter_defs {
        let active = filter == val || (val.is_empty() && filter == "all");
        let val_owned = val.to_string();
        let pill_body = row()
            .key(format!("sub-filter-{label}"))
            .min_w(24.0)
            .min_h(24.0)
            .h(26.0)
            .px(10.0)
            .gap(5.5)
            .items_center()
            .radius(t.r_pill)
            .fill(if active { t.card_raised } else { t.card })
            .border(1.0, if active { accent.alpha(0.55) } else { t.hair })
            .hover_fill(t.card_raised)
            .child(
                text(label)
                    .font(if active {
                        k.ty.small_medium
                    } else {
                        k.ty.small
                    })
                    .color(if active { accent } else { t.muted }),
            )
            .child(
                text(count.to_string())
                    .font(TypeScale::chrome().badge.mono())
                    .color(if active { t.text } else { t.faint }),
            );
        pills = pills.child(sheet_toggle(
            pill_body,
            format!("{label} {count}"),
            None,
            active,
            k,
            move |s: &mut DesktopState| {
                s.subagents_board_filter = val_owned.clone();
            },
        ));
    }

    let filter_bar = col()
        .key("subagents-filter-bar")
        .w_full()
        .min_w(0.0)
        .px(16.0)
        .py(12.0)
        .gap(9.0)
        .fill(t.well)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(prop_bar)
        .child(pills);

    // Group filtered agents by parent_id
    struct ParentGroup<'a> {
        parent_id: ConversationId,
        parent_title: String,
        parent_folder: String,
        agents: Vec<&'a BoardAgent>,
        waiting: usize,
        failed: usize,
        working: usize,
    }
    let mut group_map: HashMap<ConversationId, ParentGroup<'_>> = HashMap::new();
    for ag in &filtered_agents {
        let entry = group_map
            .entry(ag.parent_id)
            .or_insert_with(|| ParentGroup {
                parent_id: ag.parent_id,
                parent_title: ag.parent_title.clone(),
                parent_folder: ag.parent_folder.clone(),
                agents: Vec::new(),
                waiting: 0,
                failed: 0,
                working: 0,
            });
        match ag.state {
            WorkState::Waiting => entry.waiting += 1,
            WorkState::Failed => entry.failed += 1,
            WorkState::Working => entry.working += 1,
            _ => {}
        }
        entry.agents.push(*ag);
    }
    let mut groups: Vec<ParentGroup<'_>> = group_map.into_values().collect();
    groups.sort_by(|a, b| {
        let a_att = a.waiting + a.failed;
        let b_att = b.waiting + b.failed;
        b_att
            .cmp(&a_att)
            .then_with(|| b.working.cmp(&a.working))
            .then_with(|| b.agents.len().cmp(&a.agents.len()))
            .then_with(|| a.parent_title.cmp(&b.parent_title))
    });

    // Left matrix column (stacks above detail panel at narrow widths)
    let mut matrix_col = col()
        .key("subagents-matrix-scroll")
        .grow(2.0)
        .flex_basis(420.0)
        .min_w(0.0)
        .padding(16.0)
        .gap(14.0);

    if groups.is_empty() {
        matrix_col = matrix_col.child(
            col()
                .w_full()
                .min_w(0.0)
                .padding(28.0)
                .gap(8.0)
                .items_center()
                .radius(t.r_card)
                .fill(t.card)
                .border(1.0, t.hair)
                .child(icons::svg(&icons::LAYERS, 22.0, t.faint))
                .child(
                    text(if all_agents.is_empty() {
                        "No subagents reported across this workspace"
                    } else {
                        "No subagents match the current filter"
                    })
                    .font(k.ty.ui_medium)
                    .color(t.muted)
                    .flow(),
                )
                .child(
                    text("Spawned subagents appear here live as parent sessions delegate tasks.")
                        .font(k.ty.small)
                        .color(t.faint)
                        .flow(),
                ),
        );
    } else {
        for group in &groups {
            let pid = group.parent_id;
            let cells_key = format!("cells:{pid}");
            let tiles_key = format!("tiles:{pid}");
            let cells_expanded = is_board_expanded(s, &cells_key);
            let tiles_expanded = is_board_expanded(s, &tiles_key);

            let mut card = col()
                .key(format!("sub-group-{pid}"))
                .w_full()
                .min_w(0.0)
                .padding(16.0)
                .gap(12.0)
                .radius(t.r_card)
                .fill(t.card)
                .border(
                    1.0,
                    if group.waiting > 0 {
                        t.warn.alpha(0.40)
                    } else if group.failed > 0 {
                        t.err.alpha(0.38)
                    } else {
                        t.hair
                    },
                );

            // Group header row
            let group_title_btn = sheet_button(
                row()
                    .key(format!("sub-group-title-{pid}"))
                    .fluid()
                    .min_h(24.0)
                    .px(5.0)
                    .py(2.0)
                    .gap(5.0)
                    .items_center()
                    .radius(t.r_row)
                    .hover_fill(t.card_raised)
                    .help(format!("Open {}", group.parent_title))
                    .child(
                        text(&group.parent_title)
                            .font(k.ty.ui_medium)
                            .color(t.text)
                            .truncate()
                            .fluid(),
                    )
                    .child(icons::svg(&icons::ARROW_UP_RIGHT, 12.0, t.muted).a11y_hidden()),
                group.parent_title.clone(),
                false,
                k,
                move |s: &mut DesktopState| {
                    s.switch_to_session(pid);
                },
            );
            let mut gh_left = row()
                .grow(1.0)
                .flex_basis(180.0)
                .min_w(0.0)
                .max_w_full()
                .gap(6.0)
                .items_center()
                .child(group_title_btn);

            if !group.parent_folder.is_empty() {
                gh_left = gh_left.child(
                    text(&group.parent_folder)
                        .font(k.ty.small)
                        .color(t.faint)
                        .truncate()
                        .fluid()
                        .max_w(140.0),
                );
            }

            let mut gh_right = row()
                .fluid()
                .max_w_full()
                .flex_wrap()
                .gaps(4.0, 6.0)
                .items_center();
            if group.waiting > 0 {
                gh_right = gh_right.child(small_pill(
                    format!("{} waiting", group.waiting),
                    t.warn,
                    t.warn_soft,
                    t.warn.alpha(0.40),
                    &t,
                ));
            }
            if group.failed > 0 {
                gh_right = gh_right.child(small_pill(
                    format!("{} failed", group.failed),
                    t.err,
                    t.err_soft,
                    t.err.alpha(0.40),
                    &t,
                ));
            }
            if group.working > 0 {
                gh_right = gh_right.child(small_pill(
                    format!("{} working", group.working),
                    t.brand,
                    t.brand_soft,
                    t.brand.alpha(0.40),
                    &t,
                ));
            }
            gh_right = gh_right.child(
                text(format!("{} total", group.agents.len()))
                    .font(TextStyle::new(10.5, 520.0).mono().lh(13.0))
                    .color(t.muted),
            );

            let gh = row()
                .w_full()
                .min_w(0.0)
                .flex_wrap()
                .gaps(6.0, 8.0)
                .items_center()
                .child(gh_left)
                .child(gh_right);
            card = card.child(gh);

            // Interactive colored cell matrix capped at newest 32 cells (+ "+N older" pill)
            let visible_cells_count = if cells_expanded {
                group.agents.len()
            } else {
                group.agents.len().min(SUBAGENTS_CELL_LIMIT)
            };
            let hidden_cells = group.agents.len().saturating_sub(visible_cells_count);

            let mut grid = col().w_full().min_w(0.0).gap(5.0);
            let visible_cells = &group.agents[..visible_cells_count];
            let mut cell_row = row()
                .w_full()
                .min_w(0.0)
                .flex_wrap()
                .gaps(5.0, 5.0)
                .items_center();
            for ag in visible_cells {
                let cid = ag.conv_id;
                let selected = s.subagents_board_selected == Some(cid);
                let (fg, bg) = ag.state.colors(&t);
                let cell_label = format!("{}, {}", ag.name, ag.state.label());
                let cell_body = el()
                    .key(format!("sub-cell-{cid}"))
                    .size(26.0, 26.0)
                    .center()
                    .radius(t.r_row)
                    .fill(bg)
                    .border(
                        if selected { 2.0 } else { 1.0 },
                        if selected {
                            t.focus_ring
                        } else {
                            fg.alpha(0.42)
                        },
                    )
                    .hover_fill(fg.alpha(0.24))
                    .help(format!("{} · {}", ag.name, ag.state.label()))
                    .child(work_state_icon(ag.state, 12.5, &t).a11y_hidden());
                cell_row = cell_row.child(sheet_toggle(
                    cell_body,
                    cell_label,
                    None,
                    selected,
                    k,
                    move |s: &mut DesktopState| {
                        s.subagents_board_selected = Some(cid);
                    },
                ));
            }
            grid = grid.child(cell_row);

            if hidden_cells > 0 || (cells_expanded && group.agents.len() > SUBAGENTS_CELL_LIMIT) {
                let toggle_key = cells_key.clone();
                let pill_label = if hidden_cells > 0 {
                    format!("+{hidden_cells} older")
                } else {
                    "Show newest 32".to_string()
                };
                let cells_toggle = sheet_button(
                    el().key(format!("sub-cells-toggle-{pid}"))
                        .min_w(24.0)
                        .min_h(24.0)
                        .h(24.0)
                        .px(9.0)
                        .center()
                        .radius(t.r_pill)
                        .fill(t.well)
                        .border(1.0, t.hair)
                        .hover_fill(t.card_raised)
                        .child(
                            text(&pill_label)
                                .font(TextStyle::new(10.5, 560.0).mono().lh(13.0))
                                .color(t.muted),
                        ),
                    pill_label,
                    false,
                    k,
                    move |s: &mut DesktopState| {
                        toggle_board_expanded(s, toggle_key.clone());
                    },
                );
                grid = grid.child(row().pt(2.0).child(cells_toggle));
            }
            card = card.child(grid);

            // Expanded tiles: prioritize Waiting/Failed/Working/Queued/Selected, capped at 6
            let mut prioritized: Vec<&BoardAgent> = Vec::with_capacity(group.agents.len());
            let mut rest: Vec<&BoardAgent> = Vec::new();
            for &ag in &group.agents {
                let is_priority = matches!(
                    ag.state,
                    WorkState::Waiting | WorkState::Failed | WorkState::Working | WorkState::Queued
                ) || s.subagents_board_selected == Some(ag.conv_id);
                if is_priority {
                    prioritized.push(ag);
                } else {
                    rest.push(ag);
                }
            }
            prioritized.extend(rest);

            let tile_limit = if tiles_expanded {
                prioritized.len()
            } else {
                prioritized.len().min(SUBAGENTS_TILE_LIMIT)
            };
            let hidden_tiles = prioritized.len().saturating_sub(tile_limit);

            if tile_limit > 0 {
                let mut tiles_col = col().w_full().min_w(0.0).gap(6.0);
                for ag in &prioritized[..tile_limit] {
                    let cid = ag.conv_id;
                    let selected = s.subagents_board_selected == Some(cid);
                    let snippet = ag
                        .error
                        .as_deref()
                        .or(ag.approval_label.as_deref())
                        .or(ag.asked.as_deref())
                        .map(strip_markdown_preview)
                        .unwrap_or_default();

                    let mut tile_identity = row()
                        .grow(1.0)
                        .flex_basis(140.0)
                        .min_w(0.0)
                        .max_w_full()
                        .gap(7.0)
                        .items_center()
                        .child(
                            el().size(18.0, 18.0)
                                .center()
                                .a11y_hidden()
                                .child(work_state_icon(ag.state, 13.5, &t)),
                        )
                        .child(
                            text(&ag.name)
                                .font(TypeScale::chrome().small_medium)
                                .color(t.text)
                                .truncate()
                                .fluid(),
                        );

                    if let Some((mname, _, other)) = ag.model_label() {
                        tile_identity = tile_identity.child(model_badge(mname, other, &t));
                    }

                    let tile_top = row()
                        .w_full()
                        .min_w(0.0)
                        .flex_wrap()
                        .gaps(6.0, 7.0)
                        .items_center()
                        .child(tile_identity)
                        .child(icon_action_chip(
                            format!("sub-tile-open-{cid}"),
                            None,
                            "Open",
                            Some(&icons::ARROW_UP_RIGHT),
                            t.link,
                            t.card,
                            t.hair,
                            t.card_raised,
                            &t,
                            k,
                            move |s: &mut DesktopState| {
                                s.open_subagent(cid);
                            },
                        ));

                    let mut tile = col()
                        .key(format!("sub-tile-{cid}"))
                        .w_full()
                        .min_w(0.0)
                        .min_h(24.0)
                        .px(11.0)
                        .py(8.0)
                        .gap(4.0)
                        .radius(t.r_row)
                        .fill(if selected { t.card_raised } else { t.well })
                        .border(
                            1.0,
                            if selected {
                                t.focus_ring
                            } else {
                                t.hair
                            },
                        )
                        .hover_fill(t.card_raised)
                        .cursor(Cursor::Pointer)
                        .hit()
                        .focusable(true)
                        .role("button")
                        .checked(selected)
                        .on_press(move |s: &mut DesktopState| {
                            s.subagents_board_selected = Some(cid);
                        })
                        .on_key(move |s: &mut DesktopState, ev: &KeyEvent, tx: &mut Tx| {
                            if ev.mods != Mods::NONE || !tx.key_on_focused() {
                                return false;
                            }
                            let activate = matches!(&ev.key, Key::Enter)
                                || matches!(&ev.key, Key::Text(ch) if ch == " ");
                            if !activate {
                                return false;
                            }
                            s.subagents_board_selected = Some(cid);
                            true
                        })
                        .child(tile_top);

                    if !snippet.is_empty() {
                        tile = tile.child(
                            row().w_full().min_w(0.0).pl(25.0).child(
                                text(snippet)
                                    .font(k.ty.small)
                                    .color(if ag.state == WorkState::Failed {
                                        t.err
                                    } else if ag.state == WorkState::Waiting {
                                        t.warn
                                    } else {
                                        t.muted
                                    })
                                    .truncate()
                                    .fluid(),
                            ),
                        );
                    }
                    tiles_col = tiles_col.child(kit_focus_ring(tile, k));
                }

                if hidden_tiles > 0
                    || (tiles_expanded && prioritized.len() > SUBAGENTS_TILE_LIMIT)
                {
                    let toggle_key = tiles_key.clone();
                    let btn_label = if hidden_tiles > 0 {
                        format!("Show {hidden_tiles} more")
                    } else {
                        "Show fewer".to_string()
                    };
                    let tiles_toggle = sheet_button(
                        row()
                            .key(format!("sub-tiles-toggle-{pid}"))
                            .w_full()
                            .min_h(24.0)
                            .h(28.0)
                            .px(10.0)
                            .gap(5.0)
                            .center()
                            .radius(t.r_row)
                            .fill(t.well)
                            .border(1.0, t.hair)
                            .hover_fill(t.card_raised)
                            .child(text(&btn_label).font(k.ty.small_medium).color(t.muted))
                            .child(icons::svg(&icons::CHEVRON_DOWN, 12.5, t.muted).a11y_hidden()),
                        btn_label,
                        false,
                        k,
                        move |s: &mut DesktopState| {
                            toggle_board_expanded(s, toggle_key.clone());
                        },
                    );
                    tiles_col = tiles_col.child(tiles_toggle);
                }

                card = card.child(tiles_col);
            }

            matrix_col = matrix_col.child(card);
        }
    }

    // Right panel: Needs Attention queue + Selected Agent Detail (stacks below matrix at narrow widths)
    let mut right_col = col()
        .key("subagents-detail-scroll")
        .grow(1.0)
        .flex_basis(300.0)
        .min_w(0.0)
        .padding(16.0)
        .gap(14.0)
        .fill(t.well)
        .border_sides([0.0, 0.0, 0.0, 1.0], t.hair);

    // 1) Needs Attention Queue
    let attention_agents: Vec<&BoardAgent> = all_agents
        .iter()
        .filter(|ag| ag.state == WorkState::Waiting || ag.unresolved_failure)
        .collect();

    let mut att_section = col()
        .key("subagents-needs-attention")
        .w_full()
        .min_w(0.0)
        .gap(8.0)
        .child(
            row()
                .w_full()
                .gap(6.0)
                .items_center()
                .child(icons::svg(
                    &icons::ALERT,
                    13.0,
                    if attention_agents.is_empty() {
                        t.muted
                    } else {
                        t.warn
                    },
                ))
                .child(
                    text("NEEDS ATTENTION")
                        .font(TextStyle::new(10.5, 650.0).lh(13.0))
                        .color(if attention_agents.is_empty() {
                            t.muted
                        } else {
                            t.warn
                        }),
                )
                .child(small_pill(
                    attention_agents.len().to_string(),
                    if attention_agents.is_empty() {
                        t.muted
                    } else {
                        t.warn
                    },
                    if attention_agents.is_empty() {
                        t.card
                    } else {
                        t.warn_soft
                    },
                    t.hair,
                    &t,
                )),
        );

    if attention_agents.is_empty() {
        att_section = att_section.child(
            col()
                .w_full()
                .min_w(0.0)
                .px(12.0)
                .py(11.0)
                .radius(t.r_card)
                .fill(t.card)
                .border(1.0, t.hair)
                .child(
                    text("All subagents are clear.")
                        .font(k.ty.small)
                        .color(t.faint)
                        .flow(),
                ),
        );
    } else {
        for ag in attention_agents {
            let cid = ag.conv_id;
            let (fg, bg) = ag.state.colors(&t);
            let detail_txt = ag
                .approval_label
                .as_deref()
                .or(ag.error.as_deref())
                .or(ag.asked.as_deref())
                .map(strip_markdown_preview)
                .unwrap_or_default();

            let mut btns = row()
                .w_full()
                .min_w(0.0)
                .flex_wrap()
                .gaps(5.0, 5.0)
                .items_center();
            if let Some(aid) = &ag.approval_id {
                let aid_a = aid.clone();
                let aid_d = aid.clone();
                btns = btns
                    .child(action_chip(
                        format!("sub-att-allow-{cid}"),
                        "Allow",
                        t.ok,
                        t.ok_soft,
                        t.ok.alpha(0.45),
                        t.ok.alpha(0.22),
                        &t,
                        k,
                        move |s: &mut DesktopState| {
                            s.send_command(BackendCommand::RespondApprovalWithValues {
                                id: aid_a.clone(),
                                allow: true,
                                values: None,
                            });
                        },
                    ))
                    .child(action_chip(
                        format!("sub-att-deny-{cid}"),
                        "Deny",
                        t.err,
                        t.err_soft,
                        t.err.alpha(0.45),
                        t.err.alpha(0.22),
                        &t,
                        k,
                        move |s: &mut DesktopState| {
                            s.send_command(BackendCommand::RespondApprovalWithValues {
                                id: aid_d.clone(),
                                allow: false,
                                values: None,
                            });
                        },
                    ));
            }
            if ag.unresolved_failure {
                let at = ag.dismiss_at;
                btns = btns.child(action_chip(
                    format!("sub-att-dismiss-{cid}"),
                    "Dismiss",
                    t.muted,
                    t.well,
                    t.hair,
                    t.card_raised,
                    &t,
                    k,
                    move |s: &mut DesktopState| {
                        s.send_command(BackendCommand::DismissSubagent { conv_id: cid, at });
                    },
                ));
            }
            btns = btns.child(icon_action_chip(
                format!("sub-att-open-{cid}"),
                None,
                "Open",
                Some(&icons::ARROW_UP_RIGHT),
                t.link,
                t.well,
                t.hair,
                t.card_raised,
                &t,
                k,
                move |s: &mut DesktopState| {
                    s.open_subagent(cid);
                },
            ));

            let mut att_card = col()
                .key(format!("sub-att-card-{cid}"))
                .w_full()
                .min_w(0.0)
                .padding(11.0)
                .gap(6.0)
                .radius(t.r_card)
                .fill(t.card)
                .border(1.0, fg.alpha(0.40))
                .child(
                    row()
                        .w_full()
                        .min_w(0.0)
                        .gap(6.0)
                        .items_center()
                        .child(work_state_icon(ag.state, 13.0, &t))
                        .child(
                            text(&ag.name)
                                .font(TypeScale::chrome().small_medium)
                                .color(t.text)
                                .truncate()
                                .grow(1.0)
                                .shrink()
                                .min_w(0.0),
                        )
                        .child(small_pill(
                            ag.state.label().to_string(),
                            fg,
                            bg,
                            fg.alpha(0.35),
                            &t,
                        )),
                )
                .child(
                    row().w_full().min_w(0.0).child(
                        text(&ag.parent_title)
                            .font(k.ty.small)
                            .color(t.muted)
                            .truncate()
                            .fluid(),
                    ),
                );

            if !detail_txt.is_empty() {
                att_card = att_card.child(
                    col()
                        .w_full()
                        .min_w(0.0)
                        .child(text(detail_txt).font(k.ty.small).color(fg).flow()),
                );
            }

            att_card = att_card.child(btns);
            att_section = att_section.child(att_card);
        }
    }

    right_col = right_col.child(att_section);

    // 2) Selected Agent Detail card
    let selected_agent = s
        .subagents_board_selected
        .and_then(|sel| all_agents.iter().find(|ag| ag.conv_id == sel))
        .or_else(|| filtered_agents.first().copied());

    let mut detail_section = col()
        .key("subagents-selected-detail")
        .w_full()
        .min_w(0.0)
        .gap(8.0)
        .child(
            text("SELECTED AGENT")
                .font(TextStyle::new(10.5, 650.0).lh(13.0))
                .color(t.muted),
        );

    if let Some(ag) = selected_agent {
        let cid = ag.conv_id;
        let pid = ag.parent_id;
        let (fg, bg) = ag.state.colors(&t);

        let mut dcard = col()
            .key(format!("sub-detail-card-{cid}"))
            .w_full()
            .min_w(0.0)
            .padding(14.0)
            .gap(10.0)
            .radius(t.r_card)
            .fill(t.card)
            .border(1.0, t.hair_strong)
            .child(
                row()
                    .w_full()
                    .min_w(0.0)
                    .gap(7.0)
                    .items_center()
                    .child(work_state_icon(ag.state, 14.0, &t))
                    .child(
                        text(&ag.name)
                            .font(TypeScale::chrome().section.lh(17.0))
                            .color(t.text)
                            .truncate()
                            .grow(1.0)
                            .shrink()
                            .min_w(0.0),
                    )
                    .child(small_pill(
                        ag.state.label().to_string(),
                        fg,
                        bg,
                        fg.alpha(0.40),
                        &t,
                    )),
            )
            .child(
                col()
                    .w_full()
                    .min_w(0.0)
                    .gap(3.0)
                    .child(text("Parent session").font(k.ty.small).color(t.faint))
                    .child(sheet_button(
                        row()
                            .key(format!("sub-detail-parent-{pid}"))
                            .w_full()
                            .min_w(0.0)
                            .min_h(24.0)
                            .px(8.0)
                            .py(4.0)
                            .gap(5.0)
                            .items_center()
                            .radius(t.r_row)
                            .fill(t.well)
                            .hover_fill(t.card_raised)
                            .child(
                                text(&ag.parent_title)
                                    .font(k.ty.small_medium)
                                    .color(t.link)
                                    .truncate()
                                    .grow(1.0)
                                    .shrink()
                                    .min_w(0.0),
                            )
                            .child(icons::svg(&icons::ARROW_UP_RIGHT, 12.0, t.link).a11y_hidden()),
                        ag.parent_title.clone(),
                        false,
                        k,
                        move |s: &mut DesktopState| {
                            s.switch_to_session(pid);
                        },
                    )),
            );

        if let Some((mname, thinking, other)) = ag.model_label() {
            let mut mlabel = mname;
            if let Some(th) = thinking.filter(|x| !x.is_empty()) {
                mlabel.push_str(&format!(" ({th})"));
            }
            dcard = dcard.child(
                col()
                    .w_full()
                    .min_w(0.0)
                    .gap(3.0)
                    .child(text("Model").font(k.ty.small).color(t.faint))
                    .child(model_badge(mlabel, other, &t)),
            );
        }

        if let Some(asked) = ag.asked.as_deref().filter(|x| !x.trim().is_empty()) {
            let clean_asked = strip_markdown_preview(asked);
            dcard = dcard.child(
                col()
                    .w_full()
                    .min_w(0.0)
                    .gap(4.0)
                    .child(text("Prompt").font(k.ty.small).color(t.faint))
                    .child(
                        col()
                            .w_full()
                            .min_w(0.0)
                            .padding(9.0)
                            .radius(t.r_row)
                            .fill(t.well)
                            .border(1.0, t.hair)
                            .child(text(clean_asked).font(k.ty.small).color(t.body).flow()),
                    ),
            );
        }

        if let Some(err) = ag.error.as_deref().filter(|x| !x.trim().is_empty()) {
            dcard = dcard.child(
                col()
                    .w_full()
                    .min_w(0.0)
                    .gap(4.0)
                    .child(text("Error").font(k.ty.small_medium).color(t.err))
                    .child(
                        col()
                            .w_full()
                            .min_w(0.0)
                            .padding(9.0)
                            .radius(t.r_row)
                            .fill(t.err_soft)
                            .border(1.0, t.err.alpha(0.35))
                            .child(text(err).font(k.ty.small).color(t.err).flow()),
                    ),
            );
        }

        let mut d_actions = row()
            .w_full()
            .min_w(0.0)
            .flex_wrap()
            .gaps(6.0, 6.0)
            .items_center()
            .child(sheet_button(
                row()
                    .key(format!("sub-detail-open-{cid}"))
                    .grow(1.0)
                    .flex_basis(130.0)
                    .min_w(0.0)
                    .min_h(24.0)
                    .h(28.0)
                    .px(10.0)
                    .gap(5.0)
                    .center()
                    .radius(t.r_row)
                    .fill(t.brand_soft)
                    .border(1.0, t.brand.alpha(0.45))
                    .hover_fill(t.brand.alpha(0.24))
                    .child(
                        text("Open transcript")
                            .font(k.ty.small_medium)
                            .color(t.brand)
                            .truncate()
                            .fluid(),
                    )
                    .child(icons::svg(&icons::ARROW_UP_RIGHT, 12.5, t.brand).a11y_hidden()),
                "Open transcript",
                false,
                k,
                move |s: &mut DesktopState| {
                    s.open_subagent(cid);
                },
            ));

        if matches!(
            ag.state,
            WorkState::Waiting | WorkState::Working | WorkState::Queued
        ) {
            d_actions = d_actions.child(action_chip(
                format!("sub-detail-stop-{cid}"),
                "Stop",
                t.err,
                t.err_soft,
                t.err.alpha(0.45),
                t.err.alpha(0.22),
                &t,
                k,
                move |s: &mut DesktopState| {
                    s.dispatch(AppAction::Abort(cid));
                },
            ));
        }

        if ag.unresolved_failure {
            let at = ag.dismiss_at;
            d_actions = d_actions.child(action_chip(
                format!("sub-detail-dismiss-{cid}"),
                "Dismiss",
                t.muted,
                t.well,
                t.hair,
                t.card_raised,
                &t,
                k,
                move |s: &mut DesktopState| {
                    s.send_command(BackendCommand::DismissSubagent { conv_id: cid, at });
                },
            ));
        }

        dcard = dcard.child(d_actions);
        detail_section = detail_section.child(dcard);
    } else {
        detail_section = detail_section.child(
            col()
                .w_full()
                .min_w(0.0)
                .padding(14.0)
                .radius(t.r_card)
                .fill(t.card)
                .border(1.0, t.hair)
                .child(
                    text("Click any cell in the matrix to inspect an agent.")
                        .font(k.ty.small)
                        .color(t.faint)
                        .flow(),
                ),
        );
    }

    right_col = right_col.child(detail_section);

    let body_content = row()
        .key("subagents-board-body")
        .w_full()
        .min_w(0.0)
        .min_h_frac(1.0)
        .flex_wrap()
        .items_stretch()
        .child(matrix_col)
        .child(right_col);

    let body = col()
        .key("subagents-board-scroll")
        .grow(1.0)
        .w_full()
        .min_w(0.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(body_content)
        .pocket_scroll_bar(k);

    col()
        .key("workspace-board-subagents")
        .grow(1.0)
        .w_full()
        .min_w(0.0)
        .min_h(0.0)
        .child(header)
        .child(filter_bar)
        .child(body)
}

#[cfg(test)]
mod tests {
    use pp_protocol::types::{
        ApprovalRequest, SubagentApprovalBrief, SubagentBoardEntry, SubagentRunsOn,
    };
    use rune::{Env, Runtime};

    use crate::app_state::{DesktopState, WorkspaceBoard};
    use crate::text_flow::check::{assert_no_horizontal_overflow, rect_of};

    fn run_board(st: DesktopState, viewport: (f32, f32)) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(st, crate::ui::render_root, viewport, Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }
        rt
    }

    fn subagents_board_state() -> DesktopState {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.open_workspace_board(WorkspaceBoard::Subagents);

        let token = format!("tok_{}", "a1b2c3d4e5".repeat(12));
        let long_prompt = format!(
            "Audit the desktop app repository for wrapping bugs, layout overflow, and subagent API \
             errors across narrow and wide viewports, checking every header control, card action, \
             and detail panel with unbroken token {token} and verifying clean wrapping."
        );

        st.app.subagents_board = vec![
            SubagentBoardEntry {
                id: 101,
                conversation_id: 9001,
                name: "desktop-app-review".into(),
                runs_on: Some(SubagentRunsOn {
                    name: "faux-1".into(),
                    thinking: Some("medium".into()),
                    other: false,
                }),
                asked: Some(long_prompt.clone()),
                asked_at: Some(1_797_536_400_000),
                answered_at: Some(1_797_536_470_000),
                ..Default::default()
            },
            SubagentBoardEntry {
                id: 101,
                conversation_id: 9002,
                name: "approval-runner-with-long-agent-name".into(),
                busy: true,
                waiting: Some(true),
                runs_on: Some(SubagentRunsOn {
                    name: "claude-sonnet-4-6".into(),
                    thinking: Some("high".into()),
                    other: true,
                }),
                asked: Some(long_prompt.clone()),
                asked_at: Some(1_797_536_460_000),
                approval: Some(SubagentApprovalBrief {
                    tool: "bash".into(),
                    subject: format!("cargo test --workspace -- {token}"),
                }),
                ..Default::default()
            },
            SubagentBoardEntry {
                id: 101,
                conversation_id: 9003,
                name: "failed-worker".into(),
                failed: Some(true),
                runs_on: Some(SubagentRunsOn {
                    name: "faux-1".into(),
                    thinking: None,
                    other: false,
                }),
                asked: Some("Run integration verification".into()),
                error: Some(format!("Command exited 101 while checking {token}")),
                asked_at: Some(1_797_536_420_000),
                answered_at: Some(1_797_536_450_000),
                ..Default::default()
            },
        ];

        // Add enough agents to verify the cell matrix wraps instead of overflowing 16-wide rows.
        for i in 0..15u64 {
            st.app.subagents_board.push(SubagentBoardEntry {
                id: 101,
                conversation_id: 9100 + i,
                name: format!("batch-agent-{i}"),
                asked: Some("Quick background check".into()),
                answered_at: Some(1_797_536_300_000 + i * 1_000),
                ..Default::default()
            });
        }

        if let Some(room) = st.app.rooms.get_mut(&101) {
            room.approvals.push(ApprovalRequest {
                id: "appr-sub-9002".into(),
                conversation_id: Some(9002),
                tool: "bash".into(),
                subject: format!("cargo test --workspace -- {token}"),
                ..ApprovalRequest::default()
            });
        }
        st.subagents_board_selected = Some(9001);
        st
    }

    fn assert_rect_inside(inner: [f32; 4], outer: [f32; 4], label: &str) {
        const TOL: f32 = 1.0;
        assert!(
            inner[2] > 0.0 && inner[3] > 0.0,
            "{label}: zero-sized rect {inner:?}"
        );
        assert!(
            inner[0] >= outer[0] - TOL
                && inner[0] + inner[2] <= outer[0] + outer[2] + TOL
                && inner[1] >= outer[1] - TOL
                && inner[1] + inner[3] <= outer[1] + outer[3] + TOL,
            "{label}: inner {inner:?} escapes outer {outer:?}"
        );
    }

    #[test]
    fn b108d_l006_subagents_board_layout_at_900_and_1280() {
        for (vp, label) in [
            ((900.0, 700.0), "L-006 subagents board 900x700"),
            ((1280.0, 800.0), "L-006 subagents board 1280x800"),
        ] {
            let rt = run_board(subagents_board_state(), vp);
            let win = [0.0, 0.0, vp.0, vp.1];
            let header = rect_of(&rt, "subagents-board-header");
            let refresh = rect_of(&rt, "subagents-board-refresh");
            let close = rect_of(&rt, "subagents-board-close");
            let search = rect_of(&rt, "subagents-board-search-input");

            assert_rect_inside(refresh, win, &format!("{label}: Refresh inside window"));
            assert_rect_inside(close, win, &format!("{label}: Close inside window"));
            assert_rect_inside(refresh, header, &format!("{label}: Refresh inside header"));
            assert_rect_inside(close, header, &format!("{label}: Close inside header"));
            assert_rect_inside(search, header, &format!("{label}: Search inside header"));
            assert!(
                search[2] >= 120.0,
                "{label}: search input too narrow: {search:?}"
            );

            // Every visible Open button on a tile stays inside its tile and the window.
            let tile_opens: Vec<String> = rt
                .elements()
                .into_iter()
                .filter(|e| !e.exiting)
                .filter_map(|e| e.key)
                .filter(|k| k.starts_with("sub-tile-open-"))
                .collect();
            assert!(!tile_opens.is_empty(), "{label}: expected tile Open buttons");
            for open_key in tile_opens {
                let suffix = open_key.trim_start_matches("sub-tile-open-");
                let tile_key = format!("sub-tile-{suffix}");
                let open_rect = rect_of(&rt, &open_key);
                let tile_rect = rect_of(&rt, &tile_key);
                assert_rect_inside(
                    open_rect,
                    tile_rect,
                    &format!("{label}: {open_key} inside {tile_key}"),
                );
                assert!(
                    open_rect[0] >= 0.0 && open_rect[0] + open_rect[2] <= vp.0 + 1.0,
                    "{label}: {open_key} {open_rect:?} horizontally outside window {vp:?}"
                );
            }

            // Every Needs Attention Open button stays inside its card horizontally and vertically.
            let att_opens: Vec<String> = rt
                .elements()
                .into_iter()
                .filter(|e| !e.exiting)
                .filter_map(|e| e.key)
                .filter(|k| k.starts_with("sub-att-open-"))
                .collect();
            assert!(!att_opens.is_empty(), "{label}: expected attention Open buttons");
            for open_key in att_opens {
                let suffix = open_key.trim_start_matches("sub-att-open-");
                let card_key = format!("sub-att-card-{suffix}");
                let open_rect = rect_of(&rt, &open_key);
                let card_rect = rect_of(&rt, &card_key);
                assert_rect_inside(
                    open_rect,
                    card_rect,
                    &format!("{label}: {open_key} inside {card_key}"),
                );
            }

            // Selected agent "Open transcript" stays inside its detail card.
            let detail_open = rect_of(&rt, "sub-detail-open-9001");
            let detail_card = rect_of(&rt, "sub-detail-card-9001");
            assert_rect_inside(
                detail_open,
                detail_card,
                &format!("{label}: Open transcript inside detail card"),
            );

            // Responsive layout checks: wide = 2 columns side by side & 1-row header;
            // 900x700 = search wraps below title, matrix gets full width & detail stacks below.
            let matrix = rect_of(&rt, "subagents-matrix-scroll");
            let detail = rect_of(&rt, "subagents-detail-scroll");
            if vp.0 <= 900.0 {
                assert!(
                    matrix[2] >= 380.0,
                    "{label}: matrix column crushed too narrow: {matrix:?}"
                );
                assert!(
                    detail[1] >= matrix[1] + 50.0,
                    "{label}: expected detail column {detail:?} to stack below matrix {matrix:?}"
                );
                assert!(
                    search[1] > header[1] + 24.0,
                    "{label}: expected search {search:?} to wrap onto second header row (header={header:?})"
                );
            } else {
                assert!(
                    (detail[1] - matrix[1]).abs() <= 1.0 && detail[0] > matrix[0] + 200.0,
                    "{label}: expected 2-column board at wide viewport (matrix={matrix:?}, detail={detail:?})"
                );
                assert!(
                    (refresh[1] - search[1]).abs() <= 8.0 && (close[1] - search[1]).abs() <= 8.0,
                    "{label}: expected 1-row header at wide viewport (search={search:?}, refresh={refresh:?}, close={close:?})"
                );
            }

            assert_no_horizontal_overflow(&rt, "workspace-board-subagents", label);
        }
    }

    #[test]
    fn b108d_l006_subagents_board_handles_narrow_pane_with_long_unbroken_text() {
        let mut st = subagents_board_state();
        let token = format!("tok_{}", "z9y8x7w6v5".repeat(12));
        if let Some(sess) = st.app.sessions.iter_mut().find(|s| s.id == 101) {
            sess.title = Some(format!("Session_{token}"));
            sess.cwd = format!("/workspace/folder_{token}");
        }
        if let Some(first) = st.app.subagents_board.first_mut() {
            first.name = format!("agent_{token}");
            if let Some(ro) = first.runs_on.as_mut() {
                ro.name = format!("model_{token}");
            }
        }
        // Very narrow viewport: main pane is constrained near its minimum width.
        let rt = run_board(st, (720.0, 700.0));
        let header = rect_of(&rt, "subagents-board-header");
        let refresh = rect_of(&rt, "subagents-board-refresh");
        let close = rect_of(&rt, "subagents-board-close");
        assert_rect_inside(refresh, header, "narrow: Refresh inside header");
        assert_rect_inside(close, header, "narrow: Close inside header");
        assert_no_horizontal_overflow(&rt, "workspace-board-subagents", "L-006 narrow stress");
    }

    fn t107_has_key(rt: &Runtime<DesktopState>, key: &str) -> bool {
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.key.as_deref() == Some(key))
    }

    fn t107_has_text(rt: &Runtime<DesktopState>, needle: &str) -> bool {
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.text.as_deref().is_some_and(|t| t.contains(needle)))
    }

    /// Shows room `conv` as the person does: it becomes the active session, then its view comes
    /// (T-15 notes the rooms that the person left on each view).
    fn t107_show(st: &mut DesktopState, conv: u64, mut view: serde_json::Value) {
        view["conversation"] = serde_json::json!({"id": conv, "title": "T", "cwd": "/w"});
        let payload: pp_protocol::types::ViewPayload =
            serde_json::from_value(view).expect("view payload");
        st.app.active_session = Some(conv);
        pp_state::apply_server_event(
            &mut st.app,
            pp_protocol::ServerEvent::View(Box::new(payload)),
        );
    }

    /// The subagents board with subagent 9002 of session 101 waiting on a call. The person
    /// works in session 300 now; session 101 is a left room.
    fn t107_board_state() -> DesktopState {
        let mut st = DesktopState::new_with_demo(None, None, false);
        st.open_workspace_board(WorkspaceBoard::Subagents);
        st.app.sessions = [101u64, 300]
            .into_iter()
            .map(|id| pp_protocol::types::SessionListItem {
                id,
                title: Some(format!("Session {id}")),
                updated_at: 1_797_536_400_000,
                ..Default::default()
            })
            .collect();
        st.app.subagents_board = vec![SubagentBoardEntry {
            id: 101,
            conversation_id: 9002,
            name: "approval-runner".into(),
            busy: true,
            waiting: Some(true),
            asked_at: Some(1_797_536_460_000),
            approval: Some(SubagentApprovalBrief {
                tool: "bash".into(),
                subject: "cargo test".into(),
            }),
            ..Default::default()
        }];
        st
    }

    /// X-236: room 101 that the person left holds an old call of subagent 9002 and an old
    /// subagent 9500. The session list has no call: it was answered elsewhere. The board offers
    /// no Allow for the old call and shows no subagent from the left room.
    #[test]
    fn t107_x236_subagents_board_reads_no_left_room() {
        let mut st = t107_board_state();
        let mut left = pp_state::RoomState::default();
        left.header.id = 101;
        left.approvals.push(ApprovalRequest {
            id: "appr-old".into(),
            conversation_id: Some(9002),
            tool: "bash".into(),
            subject: "cargo test".into(),
            ..ApprovalRequest::default()
        });
        left.subagents.push(pp_protocol::types::SubagentSummary {
            conversation_id: 9500,
            name: "stale-agent".into(),
            busy: true,
            asked_at: Some(1_797_536_460_000),
            ..Default::default()
        });
        st.app.rooms.insert(101, left);
        let mut open = pp_state::RoomState::default();
        open.header.id = 300;
        st.app.rooms.insert(300, open);
        st.app.active_session = Some(300);

        let rt = run_board(st, (1280.0, 900.0));
        assert!(t107_has_text(&rt, "approval-runner"), "the board row shows");
        assert!(
            !t107_has_key(&rt, "sub-att-allow-9002") && !t107_has_key(&rt, "sub-att-deny-9002"),
            "an answered call must not offer Allow or Deny"
        );
        assert!(
            !t107_has_text(&rt, "stale-agent"),
            "a subagent of a left room must not show"
        );
    }

    /// X-236 after T-15: left room 101 holds more than 16 MB, so it goes when room 300 shows. The
    /// call of its subagent 9002 stays on the board from the session list (the oldest call of
    /// session 101, web `team-bar.js` `subagentCall`), and Allow answers it.
    #[test]
    fn t107_x236_evicted_room_keeps_board_row() {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let mut st = t107_board_state();
        st.cmd_tx = Some(tx);
        t107_show(
            &mut st,
            101,
            serde_json::json!({
                "full": true,
                "order": [1],
                // More than the 16 MB that T-15 keeps for the rooms that the person left.
                "entries": [{"kind": "user", "id": 1, "text": "x".repeat(16_100_000)}],
                "approvals": [{
                    "id": "appr-9002",
                    "conversationId": 9002,
                    "tool": "bash",
                    "subject": "cargo test",
                }],
            }),
        );
        t107_show(
            &mut st,
            300,
            serde_json::json!({
                "full": true,
                "order": [1],
                "entries": [{"kind": "user", "id": 1, "text": "hi"}],
            }),
        );
        assert!(
            !st.app.rooms.contains_key(&101),
            "T-15 must drop left room 101 (over 16 MB)"
        );
        st.app.sessions[0].approval = Some(pp_protocol::types::SessionApprovalBrief {
            id: "appr-9002".into(),
            conversation_id: 9002,
            tool: "bash".into(),
            subject: "cargo test".into(),
            reason: "Needs confirmation".into(),
            requested_by: None,
            form: None,
            at: 1_797_536_460_000,
            count: 1,
        });

        let mut rt = run_board(st, (1280.0, 900.0));
        while rx.try_recv().is_ok() {}
        assert!(
            t107_has_key(&rt, "sub-att-allow-9002"),
            "the waiting call must keep its Allow after its room went"
        );
        rt.click("sub-att-allow-9002");
        rt.frame(2.5);
        let mut answered = false;
        while let Ok(cmd) = rx.try_recv() {
            answered |= matches!(
                cmd,
                crate::worker::BackendCommand::RespondApprovalWithValues { ref id, allow: true, .. }
                    if id == "appr-9002"
            );
        }
        assert!(answered, "Allow must answer appr-9002");
    }

    fn a11y10_live_el(rt: &Runtime<DesktopState>, key: &str) -> rune::ElementInfo {
        rt.elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("AY-10: missing element `{key}`"))
    }

    fn a11y10_assert_control(rt: &Runtime<DesktopState>, key: &str, expected_prefix: Option<&str>) {
        let el = a11y10_live_el(rt, key);
        assert_eq!(
            el.role, "button",
            "AY-10: `{key}` must have role button, got {:?}",
            el.role
        );
        assert!(
            el.focusable,
            "AY-10: `{key}` must be a Tab stop (focusable)"
        );
        let name = el.accessible_name.or(el.label).unwrap_or_default();
        assert!(
            !name.trim().is_empty(),
            "AY-10: `{key}` must have a non-empty accessible name"
        );
        if let Some(prefix) = expected_prefix {
            assert!(
                name.starts_with(prefix),
                "AY-10: `{key}` accessible name {name:?} must start with {prefix:?}"
            );
        }
        assert!(
            el.rect[2] >= 24.0 - 0.5 && el.rect[3] >= 24.0 - 0.5,
            "AY-10: `{key}` must be at least 24x24 pt, got {:?}",
            el.rect
        );
    }

    fn a11y10_tab_to(rt: &mut Runtime<DesktopState>, target: &str, clock: &mut f64) -> usize {
        for step in 1..=400 {
            rt.key(rune::KeyEvent {
                key: rune::Key::Tab,
                mods: rune::Mods::NONE,
            });
            *clock += 0.05;
            rt.frame(*clock);
            if rt.presented_focus_key() == Some(target) {
                eprintln!("a11y10 subagents Tab to `{target}`: {step} presses");
                return step;
            }
        }
        panic!(
            "AY-10: Tab did not reach `{target}` within 400 presses (last focus: {:?})",
            rt.presented_focus_key()
        );
    }

    fn a11y10_press_key(rt: &mut Runtime<DesktopState>, key: rune::Key, clock: &mut f64) {
        rt.key(rune::KeyEvent {
            key,
            mods: rune::Mods::NONE,
        });
        *clock += 0.05;
        rt.frame(*clock);
    }

    #[inline(never)]
    fn a11y10_check_subagents_board_controls() {
        let mut rt = run_board(subagents_board_state(), (1280.0, 800.0));
        let mut clock = 3.0;

        for (key, prefix) in [
            ("sub-filter-All", Some("All")),
            ("sub-filter-Waiting", Some("Waiting")),
            ("sub-filter-Failed", Some("Failed")),
            ("sub-filter-Working", Some("Working")),
            ("sub-filter-Stopped", Some("Stopped")),
            ("sub-filter-Done", Some("Done")),
            ("sub-group-title-101", None),
            ("sub-cell-9001", Some("desktop-app-review")),
            ("sub-cell-9002", Some("approval-runner-with-long-agent-name")),
            ("sub-cell-9003", Some("failed-worker")),
            ("sub-tile-9001", Some("desktop-app-review")),
            ("sub-tile-9002", Some("approval-runner-with-long-agent-name")),
            ("sub-tile-open-9001", Some("Open")),
            ("sub-tiles-toggle-101", Some("Show")),
            ("sub-detail-parent-101", None),
            ("sub-detail-open-9001", Some("Open transcript")),
        ] {
            a11y10_assert_control(&rt, key, prefix);
        }

        let defects: Vec<String> = rt
            .a11y_audit()
            .into_iter()
            .filter(|i| {
                i.key
                    .as_deref()
                    .is_some_and(|k| k.starts_with("sub-"))
            })
            .filter(|i| {
                matches!(
                    i.rule,
                    rune::A11yAuditRule::UnnamedControl
                        | rune::A11yAuditRule::LabelInNameMismatch
                        | rune::A11yAuditRule::SmallTarget
                        | rune::A11yAuditRule::FocusRoleMismatch
                        | rune::A11yAuditRule::UnnamedImage
                        | rune::A11yAuditRule::DuplicateSiblingName
                )
            })
            .map(|i| format!("{:?} {:?}: {}", i.key, i.rule, i.detail))
            .collect();
        assert!(
            defects.is_empty(),
            "AY-10: subagents board controls have a11y defects: {defects:#?}"
        );

        // Return on filter pill activates it; Space on All clears the filter.
        a11y10_tab_to(&mut rt, "sub-filter-Waiting", &mut clock);
        a11y10_press_key(&mut rt, rune::Key::Enter, &mut clock);
        assert_eq!(
            rt.state.subagents_board_filter, "waiting",
            "AY-10: Return on sub-filter-Waiting must select waiting filter"
        );
        a11y10_tab_to(&mut rt, "sub-filter-All", &mut clock);
        a11y10_press_key(&mut rt, rune::Key::Text(" ".into()), &mut clock);
        assert_eq!(
            rt.state.subagents_board_filter, "",
            "AY-10: Space on sub-filter-All must reset filter"
        );

        // Return on matrix cell selects that agent.
        a11y10_tab_to(&mut rt, "sub-cell-9002", &mut clock);
        a11y10_press_key(&mut rt, rune::Key::Enter, &mut clock);
        assert_eq!(
            rt.state.subagents_board_selected,
            Some(9002),
            "AY-10: Return on sub-cell-9002 must select agent 9002"
        );

        // Space on tile selects that agent; Tab also reaches sub-tile-open inside it.
        a11y10_tab_to(&mut rt, "sub-tile-9003", &mut clock);
        a11y10_press_key(&mut rt, rune::Key::Text(" ".into()), &mut clock);
        assert_eq!(
            rt.state.subagents_board_selected,
            Some(9003),
            "AY-10: Space on sub-tile-9003 must select agent 9003"
        );
        a11y10_tab_to(&mut rt, "sub-tile-open-9003", &mut clock);

        // Return on tiles toggle expands tiles.
        a11y10_tab_to(&mut rt, "sub-tiles-toggle-101", &mut clock);
        a11y10_press_key(&mut rt, rune::Key::Enter, &mut clock);
        assert!(
            super::is_board_expanded(&rt.state, "tiles:101"),
            "AY-10: Return on sub-tiles-toggle-101 must expand tiles"
        );

        // Return on detail open transcript opens that subagent.
        a11y10_tab_to(&mut rt, "sub-detail-open-9003", &mut clock);
        a11y10_press_key(&mut rt, rune::Key::Enter, &mut clock);
        assert_eq!(
            rt.state.app.active_session,
            Some(9003),
            "AY-10: Return on sub-detail-open-9003 must open subagent 9003"
        );
    }

    #[inline(never)]
    fn a11y10_check_subagents_cells_toggle_and_parent_links() {
        let mut st = subagents_board_state();
        for i in 0..20u64 {
            st.app.subagents_board.push(SubagentBoardEntry {
                id: 101,
                conversation_id: 9200 + i,
                name: format!("extra-agent-{i}"),
                asked: Some("Extra check".into()),
                answered_at: Some(1_797_536_200_000 + i * 1_000),
                ..Default::default()
            });
        }
        let mut rt = run_board(st, (1280.0, 800.0));
        let mut clock = 3.0;

        a11y10_assert_control(&rt, "sub-cells-toggle-101", Some("+"));
        a11y10_tab_to(&mut rt, "sub-cells-toggle-101", &mut clock);
        a11y10_press_key(&mut rt, rune::Key::Enter, &mut clock);
        assert!(
            super::is_board_expanded(&rt.state, "cells:101"),
            "AY-10: Return on sub-cells-toggle-101 must expand cells"
        );

        a11y10_tab_to(&mut rt, "sub-detail-parent-101", &mut clock);
        a11y10_press_key(&mut rt, rune::Key::Text(" ".into()), &mut clock);
        assert_eq!(
            rt.state.app.active_session,
            Some(101),
            "AY-10: Space on sub-detail-parent-101 must switch to parent session 101"
        );
    }

    #[inline(never)]
    fn a11y10_check_subagents_group_title_keyboard() {
        let mut rt = run_board(subagents_board_state(), (1280.0, 800.0));
        let mut clock = 3.0;
        a11y10_tab_to(&mut rt, "sub-group-title-101", &mut clock);
        a11y10_press_key(&mut rt, rune::Key::Enter, &mut clock);
        assert_eq!(
            rt.state.app.active_session,
            Some(101),
            "AY-10: Return on sub-group-title-101 must switch to session 101"
        );
        assert!(
            rt.state.workspace_board.is_none(),
            "AY-10: switching to parent session must close board"
        );
    }

    #[inline(never)]
    fn a11y10_check_subagents_budget_zero() {
        use crate::ui::a11y_budget_tests::{Counts, View, measure_prefixes};

        let got = measure_prefixes(
            View::SubagentsBoard,
            (1280.0, 800.0),
            &[
                "sub-filter-",
                "sub-tile-",
                "sub-cell-",
                "sub-detail-",
                "sub-group-title-",
            ],
        );
        assert_eq!(
            got,
            Counts::default(),
            "AY-10: SubagentsBoard a11y counts for sub-* prefixes must be 0, got {got:?}"
        );
    }

    #[test]
    fn a11y10_subagents_board_controls_are_tab_stops() {
        a11y10_check_subagents_board_controls();
        a11y10_check_subagents_cells_toggle_and_parent_links();
        a11y10_check_subagents_group_title_keyboard();
        a11y10_check_subagents_budget_zero();
    }
}
