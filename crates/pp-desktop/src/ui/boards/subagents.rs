use std::collections::{HashMap, HashSet};

use pp_protocol::types::{ConversationId, SubagentBoardEntry, SubagentRunsOn};
use pp_state::family::FamilyIndex;
use pp_state::AppAction;
use rune::{Color, Cursor, El, ScrollSpec, TextEdit, TextStyle, Tx, col, el, row, text};
use rune_kit::{Kit, ScrollBar, TextInput};

use crate::app_state::DesktopState;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;
use crate::worker::BackendCommand;

use super::{
    SUBAGENTS_CELL_LIMIT, SUBAGENTS_SEARCH_KEY,
    SUBAGENTS_TILE_LIMIT, WorkState, action_chip,
    icon_action_chip, is_board_expanded, lookup_approval_id, model_badge, small_pill, strip_markdown_preview, toggle_board_expanded, work_state_icon,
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
        let approval_hit = lookup_approval_id(s, s.app.rooms.get(&parent_id), sub_id);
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

    // Also include any loaded room.subagents not yet in s.app.subagents_board
    for (&pid, room) in &s.app.rooms {
        for sub in &room.subagents {
            if !seen.insert(sub.conversation_id) {
                continue;
            }
            let (parent_id, parent_title, parent_folder) = resolve_parent(pid, sub.conversation_id);
            let approval_hit = lookup_approval_id(s, Some(room), sub.conversation_id);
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
        .placeholder("Search agents, sessions, models…")
        .leading_icon(k.glyph.search)
        .width(Some(248.0))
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
        search_input = search_input
            .clear_button()
            .on_action(|st: &mut DesktopState, _tx: &mut Tx| {
                st.subagents_board_search.clear();
                if let Some(ed) = st.surface_text_edits.get_mut(SUBAGENTS_SEARCH_KEY) {
                    ed.clear();
                }
            });
    }

    let header = row()
        .key("subagents-board-header")
        .w_full()
        .h(56.0)
        .px(20.0)
        .gap(10.0)
        .items_center()
        .fill(t.pane)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(
            row()
                .gap(10.0)
                .items_center()
                .child(
                    el().size(30.0, 30.0)
                        .center()
                        .radius(8.0)
                        .fill(t.card)
                        .border(1.0, t.hair)
                        .child(icons::svg(&icons::LAYERS, 15.0, t.brand)),
                )
                .child(
                    col()
                        .gap(1.0)
                        .child(
                            text("Subagents Board")
                                .font(TextStyle::new(14.5, 640.0).lh(18.0))
                                .color(t.text),
                        )
                        .child(
                            text(format!(
                                "{} agents across {} sessions",
                                all_agents.len(),
                                unique_parents.len()
                            ))
                            .font(k.ty.small)
                            .color(t.muted),
                        ),
                ),
        )
        .child(el().grow(1.0))
        .child(search_input.build(k).key("subagents-board-search-input"))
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

    let mut pills = row().gap(6.0).items_center();
    for (val, label, count, accent) in filter_defs {
        let active = filter == val || (val.is_empty() && filter == "all");
        let val_owned = val.to_string();
        pills = pills.child(
            row()
                .key(format!("sub-filter-{label}"))
                .h(26.0)
                .px(10.0)
                .gap(5.5)
                .items_center()
                .radius(t.r_pill)
                .fill(if active { t.card_raised } else { t.card })
                .border(1.0, if active { accent.alpha(0.55) } else { t.hair })
                .hover_fill(t.card_raised)
                .cursor(Cursor::Pointer)
                .on_press(move |s: &mut DesktopState| {
                    s.subagents_board_filter = val_owned.clone();
                })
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
                        .font(TextStyle::new(10.0, 560.0).mono().lh(12.0))
                        .color(if active { t.text } else { t.faint }),
                ),
        );
    }

    let filter_bar = col()
        .key("subagents-filter-bar")
        .w_full()
        .px(20.0)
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

    // Left scrollable matrix column
    let mut matrix_col = col()
        .key("subagents-matrix-scroll")
        .grow(1.0)
        .h_full()
        .min_w(0.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .padding(20.0)
        .gap(14.0);

    if groups.is_empty() {
        matrix_col = matrix_col.child(
            col()
                .w_full()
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
                    .color(t.muted),
                )
                .child(
                    text("Spawned subagents appear here live as parent sessions delegate tasks.")
                        .font(k.ty.small)
                        .color(t.faint),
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
            let mut gh = row()
                .w_full()
                .min_w(0.0)
                .gap(8.0)
                .items_center()
                .child(
                    row()
                        .key(format!("sub-group-title-{pid}"))
                        .shrink()
                        .min_w(0.0)
                        .px(5.0)
                        .py(2.0)
                        .gap(5.0)
                        .items_center()
                        .radius(t.r_row)
                        .hover_fill(t.card_raised)
                        .cursor(Cursor::Pointer)
                        .on_press(move |s: &mut DesktopState| {
                            s.switch_to_session(pid);
                        })
                        .child(
                            text(&group.parent_title)
                                .font(k.ty.ui_medium)
                                .color(t.text)
                                .truncate()
                                .shrink()
                                .min_w(0.0),
                        )
                        .child(icons::svg(&icons::ARROW_UP_RIGHT, 12.0, t.muted)),
                );

            if !group.parent_folder.is_empty() {
                gh = gh.child(
                    text(&group.parent_folder)
                        .font(k.ty.small)
                        .color(t.faint)
                        .truncate(),
                );
            }

            gh = gh.child(el().grow(1.0));
            if group.waiting > 0 {
                gh = gh.child(small_pill(
                    format!("{} waiting", group.waiting),
                    t.warn,
                    t.warn_soft,
                    t.warn.alpha(0.40),
                    &t,
                ));
            }
            if group.failed > 0 {
                gh = gh.child(small_pill(
                    format!("{} failed", group.failed),
                    t.err,
                    t.err_soft,
                    t.err.alpha(0.40),
                    &t,
                ));
            }
            if group.working > 0 {
                gh = gh.child(small_pill(
                    format!("{} working", group.working),
                    t.brand,
                    t.brand_soft,
                    t.brand.alpha(0.40),
                    &t,
                ));
            }
            gh = gh.child(
                text(format!("{} total", group.agents.len()))
                    .font(TextStyle::new(10.5, 520.0).mono().lh(13.0))
                    .color(t.muted),
            );
            card = card.child(gh);

            // Interactive colored cell matrix capped at newest 32 cells (+ "+N older" pill)
            let visible_cells_count = if cells_expanded {
                group.agents.len()
            } else {
                group.agents.len().min(SUBAGENTS_CELL_LIMIT)
            };
            let hidden_cells = group.agents.len().saturating_sub(visible_cells_count);

            let mut grid = col().w_full().gap(5.0);
            let visible_cells = &group.agents[..visible_cells_count];
            for chunk in visible_cells.chunks(16) {
                let mut cell_row = row().gap(5.0).items_center();
                for ag in chunk {
                    let cid = ag.conv_id;
                    let selected = s.subagents_board_selected == Some(cid);
                    let (fg, bg) = ag.state.colors(&t);
                    cell_row = cell_row.child(
                        el().key(format!("sub-cell-{cid}"))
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
                            .cursor(Cursor::Pointer)
                            .help(format!("{} · {}", ag.name, ag.state.label()))
                            .on_press(move |s: &mut DesktopState| {
                                s.subagents_board_selected = Some(cid);
                            })
                            .child(work_state_icon(ag.state, 12.5, &t)),
                    );
                }
                grid = grid.child(cell_row);
            }

            if hidden_cells > 0 || (cells_expanded && group.agents.len() > SUBAGENTS_CELL_LIMIT) {
                let toggle_key = cells_key.clone();
                let pill_label = if hidden_cells > 0 {
                    format!("+{hidden_cells} older")
                } else {
                    "Show newest 32".to_string()
                };
                grid = grid.child(
                    row().pt(2.0).child(
                        el().key(format!("sub-cells-toggle-{pid}"))
                            .h(22.0)
                            .px(9.0)
                            .center()
                            .radius(t.r_pill)
                            .fill(t.well)
                            .border(1.0, t.hair)
                            .hover_fill(t.card_raised)
                            .cursor(Cursor::Pointer)
                            .on_press(move |s: &mut DesktopState| {
                                toggle_board_expanded(s, toggle_key.clone());
                            })
                            .child(
                                text(pill_label)
                                    .font(TextStyle::new(10.5, 560.0).mono().lh(13.0))
                                    .color(t.muted),
                            ),
                    ),
                );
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

                    let mut tile_top = row()
                        .w_full()
                        .min_w(0.0)
                        .gap(7.0)
                        .items_center()
                        .child(
                            el().size(18.0, 18.0)
                                .center()
                                .child(work_state_icon(ag.state, 13.5, &t)),
                        )
                        .child(
                            text(&ag.name)
                                .font(TextStyle::new(12.5, 600.0).lh(16.0))
                                .color(t.text)
                                .truncate()
                                .shrink()
                                .min_w(0.0),
                        );

                    if let Some((mname, _, other)) = ag.model_label() {
                        tile_top = tile_top.child(model_badge(mname, other, &t));
                    }

                    tile_top = tile_top.child(el().grow(1.0)).child(icon_action_chip(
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
                        .on_press(move |s: &mut DesktopState| {
                            s.subagents_board_selected = Some(cid);
                        })
                        .child(tile_top);

                    if !snippet.is_empty() {
                        tile = tile.child(
                            col().w_full().min_w(0.0).pl(25.0).child(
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
                                    .shrink()
                                    .min_w(0.0),
                            ),
                        );
                    }
                    tiles_col = tiles_col.child(tile);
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
                    tiles_col = tiles_col.child(
                        row()
                            .key(format!("sub-tiles-toggle-{pid}"))
                            .w_full()
                            .h(28.0)
                            .px(10.0)
                            .gap(5.0)
                            .center()
                            .radius(t.r_row)
                            .fill(t.well)
                            .border(1.0, t.hair)
                            .hover_fill(t.card_raised)
                            .cursor(Cursor::Pointer)
                            .on_press(move |s: &mut DesktopState| {
                                toggle_board_expanded(s, toggle_key.clone());
                            })
                            .child(text(btn_label).font(k.ty.small_medium).color(t.muted))
                            .child(icons::svg(&icons::CHEVRON_DOWN, 12.5, t.muted)),
                    );
                }

                card = card.child(tiles_col);
            }

            matrix_col = matrix_col.child(card);
        }
    }

    // Right scrollable panel: Needs Attention queue + Selected Agent Detail
    let mut right_col = col()
        .key("subagents-detail-scroll")
        .w(340.0)
        .h_full()
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .padding(20.0)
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
            el().w_full()
                .px(12.0)
                .py(11.0)
                .radius(t.r_card)
                .fill(t.card)
                .border(1.0, t.hair)
                .child(
                    text("All subagents are clear.")
                        .font(k.ty.small)
                        .color(t.faint),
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

            let mut btns = row().gap(5.0).items_center();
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
                                .font(TextStyle::new(12.5, 600.0).lh(16.0))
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
                    text(&ag.parent_title)
                        .font(k.ty.small)
                        .color(t.muted)
                        .truncate()
                        .shrink()
                        .min_w(0.0),
                );

            if !detail_txt.is_empty() {
                att_card = att_card.child(
                    col()
                        .w_full()
                        .min_w(0.0)
                        .child(text(detail_txt).font(k.ty.small).color(fg).wrap()),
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
                            .font(TextStyle::new(13.0, 620.0).lh(17.0))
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
                    .child(
                        row()
                            .key(format!("sub-detail-parent-{pid}"))
                            .w_full()
                            .min_w(0.0)
                            .px(8.0)
                            .py(4.0)
                            .gap(5.0)
                            .items_center()
                            .radius(t.r_row)
                            .fill(t.well)
                            .hover_fill(t.card_raised)
                            .cursor(Cursor::Pointer)
                            .on_press(move |s: &mut DesktopState| {
                                s.switch_to_session(pid);
                            })
                            .child(
                                text(&ag.parent_title)
                                    .font(k.ty.small_medium)
                                    .color(t.link)
                                    .truncate()
                                    .grow(1.0)
                                    .shrink()
                                    .min_w(0.0),
                            )
                            .child(icons::svg(&icons::ARROW_UP_RIGHT, 12.0, t.link)),
                    ),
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
                            .child(text(clean_asked).font(k.ty.small).color(t.body).wrap()),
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
                            .child(text(err).font(k.ty.small).color(t.err).wrap()),
                    ),
            );
        }

        let mut d_actions = row().w_full().gap(6.0).items_center().child(
            row()
                .key(format!("sub-detail-open-{cid}"))
                .grow(1.0)
                .h(28.0)
                .gap(5.0)
                .center()
                .radius(t.r_row)
                .fill(t.brand_soft)
                .border(1.0, t.brand.alpha(0.45))
                .hover_fill(t.brand.alpha(0.24))
                .cursor(Cursor::Pointer)
                .on_press(move |s: &mut DesktopState| {
                    s.open_subagent(cid);
                })
                .child(
                    text("Open transcript")
                        .font(k.ty.small_medium)
                        .color(t.brand),
                )
                .child(icons::svg(&icons::ARROW_UP_RIGHT, 12.5, t.brand)),
        );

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
            el().w_full()
                .padding(14.0)
                .radius(t.r_card)
                .fill(t.card)
                .border(1.0, t.hair)
                .child(
                    text("Click any cell in the matrix to inspect an agent.")
                        .font(k.ty.small)
                        .color(t.faint),
                ),
        );
    }

    right_col = right_col.child(detail_section);

    let body = row()
        .key("subagents-board-body")
        .grow(1.0)
        .w_full()
        .min_h(0.0)
        .child(matrix_col.scroll_bar(k))
        .child(right_col.scroll_bar(k));

    col()
        .key("workspace-board-subagents")
        .grow(1.0)
        .w_full()
        .min_h(0.0)
        .child(header)
        .child(filter_bar)
        .child(body)
}

