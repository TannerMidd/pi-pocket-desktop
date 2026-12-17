use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};

use pp_protocol::types::{
    ApprovalRequest, AskField, AskForm, ClientBlock, ClientEntry, ClientToolSlot, ConversationId,
};
use pp_state::{
    ActiveModal, ActivityItem, AppAction, ColumnWidth, Density, InspectorTab, PeopleTab, RoomState,
    SendMode, ThemeLook, ThinkingMode, TranscriptSegment, build_transcript_segments,
    folder_color_hex,
};
use rune::{Color, Cursor, El, ScrollSpec, SurfaceFit, TextEdit, TextStyle, Tx, col, el, row, text};
use rune_kit::{AnsiLog, AnsiLogView, Kit, Markdown, ScrollBar, TextInput};
use serde_json::Value;

use crate::app_state::{AgyRunViewerState, DesktopState, Overlay, full_entry_markdown};
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketTokens, color_u32, mix};
use crate::ui::icons;
use crate::worker::BackendCommand;

const MAX_TOOL_OUTPUT_LINES: usize = 220;
const MAX_TOOL_OUTPUT_BYTES: usize = 28_000;
const MAX_DIFF_LINES: usize = 180;
const AGENT_CARD_PREVIEW_LINES: usize = 8;

#[derive(Clone, Copy)]
struct TranscriptMetrics {
    turn_gap: f32,
    block_gap: f32,
    pad_x: f32,
    pad_y: f32,
    card_pad: f32,
}

impl TranscriptMetrics {
    fn from_density(density: Density) -> Self {
        match density {
            Density::Comfortable => Self {
                turn_gap: 18.0,
                block_gap: 10.0,
                pad_x: 24.0,
                pad_y: 20.0,
                card_pad: 14.0,
            },
            Density::Compact => Self {
                turn_gap: 13.0,
                block_gap: 7.0,
                pad_x: 20.0,
                pad_y: 14.0,
                card_pad: 11.0,
            },
            Density::Tight => Self {
                turn_gap: 9.0,
                block_gap: 5.0,
                pad_x: 16.0,
                pad_y: 10.0,
                card_pad: 9.0,
            },
        }
    }
}

/// Renders the scrollable conversation transcript, collapsible activity timelines,
/// GPU-accelerated Markdown, ANSI terminal output, live streaming state, rich agent/task
/// cards, inline images, AskCard forms, and Lancet Guard approval cards.
pub fn render_transcript_pane(
    s: &DesktopState,
    room: &RoomState,
    pane_key: &str,
    is_secondary: bool,
    k: &Kit,
) -> El {
    let t = *k.ext::<PocketTokens>();
    let metrics = TranscriptMetrics::from_density(s.app.density);
    let conv_id = room.header.id;

    let mut content = col()
        .key(format!("{pane_key}-col"))
        .w_full()
        .min_w(0.0)
        .px(metrics.pad_x)
        .pt(metrics.pad_y.max(16.0))
        .pb(metrics.pad_y)
        .gap(metrics.turn_gap);

    content = match s.app.column_width {
        ColumnWidth::Comfortable => content.max_w(860.0),
        ColumnWidth::Wide => content.max_w(1200.0),
        ColumnWidth::Full => content,
    };

    if let Some(fork) = &room.header.forked_from {
        content = content.child(render_fork_banner(fork.id, fork.entry_id, pane_key, k, &t));
    }

    if let Some(reason) = room
        .workspace_unavailable
        .as_deref()
        .filter(|r| !r.trim().is_empty())
    {
        content = content.child(render_workspace_warning(reason, pane_key, k, &t));
    }

    let has_live = !room.live_blocks.is_empty()
        || !room.live.tools.is_empty()
        || room.live.busy
        || !room.live.compactions.is_empty()
        || room.live.limit.is_some();

    if room.order.is_empty() && room.history_entries.is_empty() && !has_live {
        content = content.child(render_empty_state(room, pane_key, k, &t));
    } else {
        let theme_key = s.theme_memo_key();
        let has_ask_someone = has_ask_someone_extension(s);
        let has_inline_surfaces = room.surfaces.values().any(|sv| !sv.call_id.is_empty());

        let segments_el = if has_inline_surfaces {
            render_transcript_segments_col(
                s,
                room,
                pane_key,
                metrics,
                theme_key,
                has_ask_someone,
                k,
                &t,
            )
        } else {
            let pins_sig: (usize, u64) = (
                room.pins.len(),
                room.pins
                    .iter()
                    .filter_map(|p| p.entry_id)
                    .fold(0u64, |acc, id| acc ^ id.wrapping_mul(0x9e3779b97f4a7c15)),
            );
            let reactions_sig: (usize, usize) = (
                room.reactions.len(),
                room.reactions
                    .values()
                    .map(|m| m.values().map(Vec::len).sum::<usize>())
                    .sum(),
            );
            let segments_ver = (
                (
                    conv_id,
                    room.entries_rev,
                    room.order.len(),
                    room.order.first().copied(),
                    room.order.last().copied(),
                    room.history_entries.len(),
                    room.history_has_more,
                    room.history_next_before,
                ),
                (
                    pins_sig,
                    reactions_sig,
                    room.subagents.len(),
                    room.is_busy(),
                    s.transcript_limit,
                    s.highlighted_entry_id,
                    s.app.expanded_tools.len(),
                    s.app.expanded_groups.len(),
                ),
                (
                    s.app.expanded_thoughts.len(),
                    s.decoded_images.len(),
                    s.image_requests_inflight.len(),
                    has_ask_someone,
                    s.app.user.id.as_str(),
                    s.app.user.name.as_str(),
                    s.app.server_meta.reactions.len(),
                    theme_key,
                ),
            );
            rune::memo(format!("{pane_key}-segments-memo"), segments_ver, || {
                render_transcript_segments_col(
                    s,
                    room,
                    pane_key,
                    metrics,
                    theme_key,
                    has_ask_someone,
                    k,
                    &t,
                )
            })
        };
        content = content.child(segments_el);

        if has_live {
            content = content.child(render_live_section(s, room, pane_key, metrics, k, &t));
        }
    }

    // Only render unanchored surfaces (empty `call_id`, e.g. demo scenes) at the bottom;
    // real `ui` tool-call surfaces render inline at their creating tool call and disappear
    // once that turn is compacted away (matching Pi Pocket Web's `InlineRow` / `surfaceOfCall`).
    if !room.surfaces.is_empty() {
        let mut unanchored_surfaces: Vec<&String> = room
            .surfaces
            .iter()
            .filter(|(_, sv)| sv.call_id.is_empty())
            .map(|(sid, _)| sid)
            .collect();
        if !unanchored_surfaces.is_empty() {
            unanchored_surfaces.sort();
            let mut surfaces_col = col()
                .key(format!("{pane_key}-surfaces"))
                .w_full()
                .min_w(0.0)
                .gap(10.0);
            for sid in unanchored_surfaces {
                if let Some(surface) = room.surfaces.get(sid) {
                    surfaces_col = surfaces_col.child(crate::ui::surfaces::render_surface_card(
                        s,
                        conv_id,
                        surface,
                        pane_key,
                        k,
                    ));
                }
            }
            content = content.child(surfaces_col);
        }
    }

    if !room.approvals.is_empty() {
        let mut approvals_col = col()
            .key(format!("{pane_key}-approvals"))
            .w_full()
            .min_w(0.0)
            .gap(10.0);
        for approval in &room.approvals {
            approvals_col =
                approvals_col.child(render_approval_card(s, approval, pane_key, k, &t));
        }
        content = content.child(approvals_col);
    }

    // Gentle bottom breathing room above the composer.
    content = content.child(el().key(format!("{pane_key}-bottom-pad")).h(14.0));

    let viewport = col()
        .key(format!("{pane_key}-scroll"))
        .grow(1.0)
        .min_h(0.0)
        .w_full()
        .items_center()
        .scroll(ScrollSpec { stick_bottom: true })
        .child(content)
        .scroll_bar(k);

    let mut root = col()
        .key(format!("{pane_key}-root"))
        .grow(1.0)
        .min_h(0.0)
        .min_w(0.0)
        .w_full()
        .fill(t.pane);

    if is_secondary {
        root = root.child(render_secondary_header(room, pane_key, k, &t));
    }

    root.child(el().key(format!("{pane_key}-top-gap")).h(6.0))
        .child(viewport)
}

#[allow(clippy::too_many_arguments)]
fn render_transcript_segments_col(
    s: &DesktopState,
    room: &RoomState,
    pane_key: &str,
    metrics: TranscriptMetrics,
    theme_key: (crate::theme_kit::PocketPaletteSpec, u32, u8, u8, u8, bool, u64),
    has_ask_someone: bool,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let conv_id = room.header.id;
    let mut seg_col = col()
        .key(format!("{pane_key}-segments-col"))
        .w_full()
        .min_w(0.0)
        .gap(metrics.turn_gap);

    let segments = build_transcript_segments(room);
    let total_segments = segments.len();
    let skip_count = total_segments.saturating_sub(s.transcript_limit);
    let first_id = room.order.first().copied();
    let first_is_boundary = first_id
        .and_then(|id| room.entries.get(&id))
        .is_some_and(|e| matches!(e, ClientEntry::Compaction { .. } | ClientEntry::Reset { .. }));
    let has_earlier_context = first_id.is_some_and(|id| id > 1);
    let can_show_earlier =
        skip_count > 0 || has_earlier_context || room.history_has_more || first_is_boundary;

    if can_show_earlier {
        let label = if skip_count > 0 {
            format!("Show earlier turns ({skip_count} hidden)")
        } else if first_is_boundary || room.history_has_more {
            "Show earlier history".to_string()
        } else {
            "Show earlier".to_string()
        };
        let next_before = room.history_next_before.or(first_id);
        seg_col = seg_col.child(
            row()
                .key(format!("{pane_key}-show-earlier"))
                .w_full()
                .justify_center()
                .child(
                    el().key(format!("{pane_key}-show-earlier-btn"))
                        .px(12.0)
                        .py(5.0)
                        .radius(t.r_pill)
                        .fill(t.card)
                        .border(1.0, t.hair)
                        .hover_fill(t.card_raised)
                        .cursor(Cursor::Pointer)
                        .on_press(move |st: &mut DesktopState| {
                            if skip_count > 0 {
                                st.transcript_limit = st.transcript_limit.saturating_add(40);
                            } else if has_earlier_context && !first_is_boundary {
                                if let Some(before) = first_id {
                                    st.send_command(BackendCommand::LoadEarlierContext {
                                        id: conv_id,
                                        before,
                                        from: None,
                                    });
                                }
                            } else {
                                st.send_command(BackendCommand::LoadEarlierHistory {
                                    id: conv_id,
                                    before: next_before,
                                    around: None,
                                    until: None,
                                });
                            }
                        })
                        .child(text(label).font(k.ty.small_medium).color(t.muted)),
                ),
        );
    }

    // Render pre-compaction history entries above a clear divider when loaded
    if !room.history_entries.is_empty() {
        for hist_entry in &room.history_entries {
            let eid = hist_entry.id();
            let is_highlighted = s.highlighted_entry_id == Some(eid);
            let img_sig = entry_image_state_sig(s, conv_id, hist_entry);
            let memo_ver = (
                conv_id,
                eid,
                is_highlighted,
                s.app.expanded_tools.len(),
                img_sig,
                theme_key,
            );
            let entry_key = if room.entries.contains_key(&eid) {
                format!("{pane_key}-hist-wrap-{eid}")
            } else {
                format!("{pane_key}-entry-{eid}")
            };
            seg_col = seg_col.child(rune::memo(
                format!("{pane_key}-memo-hist-{eid}"),
                memo_ver,
                || {
                    let rendered = render_entry(
                        s,
                        room,
                        hist_entry,
                        false,
                        false,
                        has_ask_someone,
                        pane_key,
                        metrics,
                        k,
                        t,
                    )
                    .unwrap_or_else(|| el().key(format!("{pane_key}-hist-empty-{eid}")));
                    let wrapped = wrap_highlight_if_needed(
                        rendered,
                        is_highlighted,
                        format!("{pane_key}-hist-hl-{eid}"),
                        t,
                    );
                    col().w_full().min_w(0.0).child(
                        col()
                            .key(entry_key)
                            .w_full()
                            .min_w(0.0)
                            .child(wrapped),
                    )
                },
            ));
        }
        seg_col = seg_col.child(render_static_divider(
            format!("{pane_key}-hist-divider"),
            &icons::COMPACT,
            "Earlier history (before compaction)",
            t.spark,
            k,
            t,
        ));
    }

    let latest_assistant_id = room
        .order
        .iter()
        .rev()
        .find_map(|id| match room.entries.get(id) {
            Some(ClientEntry::Assistant { id, .. }) => Some(*id),
            _ => None,
        });
    let room_busy = room.is_busy();

    for (seg_idx, segment) in segments.iter().enumerate().skip(skip_count) {
        match segment {
            TranscriptSegment::Entry(entry) => {
                let eid = entry.id();
                let entry_rev = room.entry_revs.get(&eid).copied().unwrap_or(0);
                let is_pinned = room.is_pinned_entry(eid);
                let react_count: usize = room
                    .reactions
                    .get(&eid.to_string())
                    .map(|m| m.values().map(Vec::len).sum())
                    .unwrap_or(0);
                let expanded_count = s.app.expanded_tools.len();
                let is_highlighted = s.highlighted_entry_id == Some(eid);
                let is_latest = latest_assistant_id == Some(eid);
                let latest_busy = is_latest && room_busy;
                let img_sig = entry_image_state_sig(s, conv_id, entry);
                let subagents_len = room.subagents.len();
                let memo_ver = (
                    conv_id,
                    entry_rev,
                    is_pinned,
                    react_count,
                    expanded_count,
                    is_highlighted,
                    is_latest,
                    latest_busy,
                    img_sig,
                    has_ask_someone,
                    subagents_len,
                    theme_key,
                );
                seg_col = seg_col.child(rune::memo(
                    format!("{pane_key}-memo-entry-{eid}"),
                    memo_ver,
                    || {
                        let rendered = render_entry(
                            s,
                            room,
                            entry,
                            is_latest,
                            room_busy,
                            has_ask_someone,
                            pane_key,
                            metrics,
                            k,
                            t,
                        )
                        .unwrap_or_else(|| el().key(format!("{pane_key}-empty-{eid}")));
                        let wrapped = wrap_highlight_if_needed(
                            rendered,
                            is_highlighted,
                            format!("{pane_key}-hl-{eid}"),
                            t,
                        );
                        col().w_full().min_w(0.0).child(
                            col()
                                .key(format!("{pane_key}-entry-{eid}"))
                                .w_full()
                                .min_w(0.0)
                                .child(wrapped),
                        )
                    },
                ));
            }
            TranscriptSegment::ActivityGroup {
                id,
                items,
                total_tools,
                has_error,
                has_running,
            } => {
                let toggle_key = format!("{conv_id}:{id}");
                let group_open = s.app.expanded_groups.contains(&toggle_key);
                let has_inline_surface = !room.surfaces.is_empty()
                    && items.iter().any(|item| {
                        matches!(
                            item,
                            ActivityItem::Tool {
                                call_id,
                                name,
                                is_error,
                                ..
                            } if *name == "ui"
                                && !*is_error
                                && room
                                    .surfaces
                                    .values()
                                    .any(|sv| !sv.call_id.is_empty() && sv.call_id == *call_id)
                        )
                    });
                if has_inline_surface {
                    seg_col = seg_col.child(render_activity_group(
                        s,
                        room,
                        id,
                        seg_idx,
                        items,
                        *total_tools,
                        *has_error,
                        *has_running,
                        pane_key,
                        metrics,
                        k,
                        t,
                    ));
                } else {
                    let img_sig = activity_group_image_sig(s, conv_id, items);
                    let memo_ver = (
                        conv_id,
                        room.entries_rev,
                        group_open,
                        s.app.expanded_tools.len(),
                        s.app.expanded_thoughts.len(),
                        *total_tools,
                        *has_error,
                        *has_running,
                        room.subagents.len(),
                        img_sig,
                        theme_key,
                    );
                    seg_col = seg_col.child(rune::memo(
                        format!("{pane_key}-seg-grp-{id}"),
                        memo_ver,
                        || {
                            render_activity_group(
                                s,
                                room,
                                id,
                                seg_idx,
                                items,
                                *total_tools,
                                *has_error,
                                *has_running,
                                pane_key,
                                metrics,
                                k,
                                t,
                            )
                        },
                    ));
                }
            }
        }
    }

    seg_col
}

fn wrap_highlight_if_needed(inner: El, highlighted: bool, key: String, t: &PocketTokens) -> El {
    if !highlighted {
        return inner;
    }
    col()
        .key(key)
        .w_full()
        .min_w(0.0)
        .padding(8.0)
        .radius(t.r_card)
        .fill(t.brand.alpha(0.14))
        .border(1.5, t.brand.alpha(0.65))
        .child(inner)
}

fn has_ask_someone_extension(s: &DesktopState) -> bool {
    s.app.server_meta.extensions.iter().any(|e| {
        let base = e.strip_suffix(".ts").unwrap_or(e);
        base.eq_ignore_ascii_case("ask-someone")
            || base.eq_ignore_ascii_case("pocket-ask-someone")
    })
}

fn entry_image_state_sig(s: &DesktopState, conv_id: ConversationId, entry: &ClientEntry) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    match entry {
        ClientEntry::User {
            id, text, images, ..
        } => {
            for idx in 0..(*images as usize) {
                let key = format!("entry:{conv_id}:{id}:{idx}");
                s.decoded_images.contains_key(&key).hash(&mut hasher);
                s.image_requests_inflight.contains(&key).hash(&mut hasher);
            }
            if *images == 0 {
                for (path, _) in parse_attached_image_lines(text) {
                    let key = format!("file:{conv_id}:{path}");
                    s.decoded_images.contains_key(&key).hash(&mut hasher);
                    s.image_requests_inflight.contains(&key).hash(&mut hasher);
                }
            }
        }
        ClientEntry::ToolResult { id, images, .. } => {
            for idx in 0..(images.unwrap_or(0) as usize) {
                let key = format!("entry:{conv_id}:{id}:{idx}");
                s.decoded_images.contains_key(&key).hash(&mut hasher);
                s.image_requests_inflight.contains(&key).hash(&mut hasher);
            }
        }
        _ => {}
    }
    hasher.finish()
}

fn activity_group_image_sig(
    s: &DesktopState,
    conv_id: ConversationId,
    items: &[ActivityItem<'_>],
) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    for item in items {
        let result_entry = match item {
            ActivityItem::Tool { result, .. } => *result,
            ActivityItem::OrphanToolResult { entry } => Some(*entry),
            ActivityItem::Thinking { .. } => None,
        };
        if let Some(entry) = result_entry {
            entry_image_state_sig(s, conv_id, entry).hash(&mut hasher);
        }
    }
    hasher.finish()
}

fn render_secondary_header(
    room: &RoomState,
    pane_key: &str,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let conv_id = room.header.id;
    let dot_color = color_u32(folder_color_hex(&room.header.cwd));
    let branch_label = room
        .branch
        .as_ref()
        .map(|b| b.label().to_string())
        .or_else(|| room.header.worktree.as_ref().map(|w| w.branch.clone()));

    let mut left = row()
        .key(format!("{pane_key}-sec-left"))
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .items_center()
        .gap(8.0)
        .child(
            el().key(format!("{pane_key}-sec-dot"))
                .size(8.0, 8.0)
                .radius(t.r_pill)
                .fill(dot_color),
        )
        .child(
            text(room.display_title())
                .font(k.ty.ui_medium)
                .color(t.text)
                .truncate(),
        );

    if let Some(branch) = branch_label.filter(|b| !b.trim().is_empty()) {
        left = left.child(
            row()
                .key(format!("{pane_key}-sec-branch"))
                .fluid()
                .max_w(240.0)
                .items_center()
                .gap(4.0)
                .px(7.0)
                .py(2.0)
                .radius(t.r_pill)
                .fill(t.well)
                .border(1.0, t.hair)
                .child(icons::svg(&icons::BRANCH, 11.5, t.muted))
                .child(
                    text(branch)
                        .font(k.ty.small)
                        .color(t.muted)
                        .truncate(),
                ),
        );
    }

    let focus_btn = el()
        .key(format!("{pane_key}-sec-focus"))
        .px(9.0)
        .py(4.0)
        .radius(t.r_control)
        .fill(t.card)
        .hover_fill(k.c.hover)
        .press_fill(k.c.pressed)
        .border(1.0, t.hair)
        .cursor(Cursor::Pointer)
        .on_press(move |s: &mut DesktopState| {
            let prev_primary = s.app.active_session;
            s.select_session(conv_id);
            if prev_primary != Some(conv_id) {
                s.app.split_session = prev_primary;
            } else {
                s.app.split_session = None;
            }
        })
        .child(text("Focus").font(k.ty.small_medium).color(t.text));

    let close_btn = row()
        .key(format!("{pane_key}-sec-close"))
        .size(24.0, 24.0)
        .center()
        .radius(t.r_control)
        .fill(Color::TRANSPARENT)
        .hover_fill(k.c.hover)
        .press_fill(k.c.pressed)
        .cursor(Cursor::Pointer)
        .on_press(|s: &mut DesktopState| {
            s.app.split_session = None;
        })
        .child(icons::svg(&icons::CLOSE, 13.5, t.muted));

    row()
        .key(format!("{pane_key}-sec-hdr"))
        .w_full()
        .items_center()
        .gap(8.0)
        .px(14.0)
        .py(7.0)
        .fill(t.panel)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(left)
        .child(focus_btn)
        .child(close_btn)
}

fn render_fork_banner(
    fork_id: ConversationId,
    entry_id: Option<u64>,
    pane_key: &str,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let label = match entry_id {
        Some(eid) => format!("Forked from session #{fork_id} · entry #{eid}"),
        None => format!("Forked from session #{fork_id}"),
    };

    row()
        .key(format!("{pane_key}-fork-banner"))
        .w_fit()
        .items_center()
        .gap(7.0)
        .px(11.0)
        .py(5.0)
        .radius(t.r_pill)
        .fill(t.card)
        .hover_fill(k.c.hover)
        .border(1.0, t.hair)
        .cursor(Cursor::Pointer)
        .on_press(move |s: &mut DesktopState| {
            s.select_session(fork_id);
        })
        .child(icons::svg(&icons::FORK, 13.0, t.link))
        .child(text(label).font(k.ty.small_medium).color(t.muted))
}

fn render_workspace_warning(
    reason: &str,
    pane_key: &str,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    row()
        .key(format!("{pane_key}-ws-warn"))
        .w_full()
        .items_center()
        .gap(8.0)
        .px(12.0)
        .py(8.0)
        .radius(t.r_card)
        .fill(t.warn_soft)
        .border(1.0, t.warn)
        .child(icons::svg(&icons::ALERT, 15.0, t.warn))
        .child(
            text(reason)
                .font(k.ty.ui)
                .color(t.text)
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .wrap_anywhere(),
        )
}

fn render_empty_state(room: &RoomState, pane_key: &str, k: &Kit, t: &PocketTokens) -> El {
    let folder = folder_basename(&room.header.cwd);
    let dot_color = color_u32(folder_color_hex(&room.header.cwd));
    let branch_label = room
        .branch
        .as_ref()
        .map(|b| b.label().to_string())
        .or_else(|| room.header.worktree.as_ref().map(|w| w.branch.clone()));

    let mut path_row = row()
        .key(format!("{pane_key}-empty-path"))
        .items_center()
        .gap(8.0)
        .flex_wrap()
        .child(
            el().key(format!("{pane_key}-empty-dot"))
                .size(7.0, 7.0)
                .radius(t.r_pill)
                .fill(dot_color),
        )
        .child(
            text(if room.header.cwd.is_empty() {
                "No workspace path"
            } else {
                room.header.cwd.as_str()
            })
            .font(k.ty.mono)
            .color(t.muted)
            .flow(),
        );

    if let Some(branch) = branch_label.filter(|b| !b.trim().is_empty()) {
        path_row = path_row.child(
            row()
                .key(format!("{pane_key}-empty-branch"))
                .fluid()
                .items_center()
                .gap(4.0)
                .px(7.0)
                .py(2.0)
                .radius(t.r_pill)
                .fill(t.well)
                .border(1.0, t.hair)
                .child(icons::svg(&icons::BRANCH, 11.5, t.muted))
                .child(text(branch).font(k.ty.small).color(t.muted).truncate()),
        );
    }

    col()
        .key(format!("{pane_key}-empty"))
        .w_full()
        .py(48.0)
        .items_center()
        .child(
            col()
                .key(format!("{pane_key}-empty-card"))
                .w_full()
                .max_w(520.0)
                .px(22.0)
                .py(20.0)
                .gap(10.0)
                .radius(t.r_window)
                .fill(t.card)
                .border(1.0, t.hair)
                .child(
                    row()
                        .key(format!("{pane_key}-empty-hdr"))
                        .w_full()
                        .min_w(0.0)
                        .items_center()
                        .gap(10.0)
                        .child(
                            el().key(format!("{pane_key}-empty-badge"))
                                .size(28.0, 28.0)
                                .center()
                                .radius(t.r_control)
                                .fill(t.brand_soft)
                                .child(text("π").font(k.ty.body_medium).color(t.brand)),
                        )
                        .child(
                            text(format!("Ready in {folder}"))
                                .font(k.ty.body_medium)
                                .color(t.text)
                                .truncate(),
                        ),
                )
                .child(path_row)
                .child(
                    text("Ask a question, describe a change, type / for slash commands, or !cmd to run a shell command.")
                        .font(k.ty.ui)
                        .color(t.faint)
                        .wrap(),
                ),
        )
}

#[allow(clippy::too_many_arguments)]
fn render_entry(
    s: &DesktopState,
    room: &RoomState,
    entry: &ClientEntry,
    is_latest: bool,
    room_busy: bool,
    has_ask_someone: bool,
    pane_key: &str,
    metrics: TranscriptMetrics,
    k: &Kit,
    t: &PocketTokens,
) -> Option<El> {
    match entry {
        ClientEntry::User {
            id,
            text: body,
            images,
            from,
            files,
            at,
        } => Some(render_user_entry(
            s,
            room,
            *id,
            body,
            *images,
            from.as_deref(),
            files.as_deref(),
            *at,
            pane_key,
            metrics,
            k,
            t,
        )),
        ClientEntry::Assistant {
            id,
            blocks,
            stop_reason,
            error,
            model,
            at,
            ..
        } => render_assistant_entry(
            s,
            room,
            entry,
            *id,
            blocks,
            stop_reason.as_deref(),
            error.as_deref(),
            model.as_deref(),
            *at,
            is_latest,
            room_busy,
            has_ask_someone,
            pane_key,
            metrics,
            k,
            t,
        ),
        ClientEntry::ToolResult {
            id,
            call_id,
            name,
            text: body,
            is_error,
            details,
            clipped,
            images,
            ..
        } => Some(render_standalone_tool_result(
            s,
            room,
            *id,
            call_id,
            name,
            body,
            *is_error,
            details.as_ref(),
            clipped.as_ref().is_some_and(is_clipped_value),
            images.unwrap_or(0),
            pane_key,
            k,
            t,
        )),
        ClientEntry::Shell {
            id,
            command,
            output,
            status,
            code,
            truncated,
        } => Some(render_shell_entry(
            *id,
            command,
            output,
            status,
            *code,
            truncated.unwrap_or(false),
            pane_key,
            k,
            t,
        )),
        ClientEntry::Command {
            id,
            command,
            output,
            status,
            truncated,
        } => Some(render_shell_entry(
            *id,
            command,
            output,
            status,
            None,
            truncated.unwrap_or(false),
            pane_key,
            k,
            t,
        )),
        ClientEntry::Compaction { id, summary } => Some(render_divider_card(
            s,
            *id,
            &icons::COMPACT,
            "Context compacted",
            summary,
            t.spark,
            pane_key,
            k,
            t,
        )),
        ClientEntry::Reset { id, text: note } => Some(render_divider_card(
            s,
            *id,
            &icons::RELOAD,
            "Session reset",
            note.as_deref().unwrap_or(""),
            t.muted,
            pane_key,
            k,
            t,
        )),
        ClientEntry::Note { id, text: body, name } => {
            let title = if name.trim().is_empty() {
                "Note".to_string()
            } else {
                format!("Note · {name}")
            };
            Some(render_divider_card(
                s,
                *id,
                &icons::EDIT,
                &title,
                body,
                t.link,
                pane_key,
                k,
                t,
            ))
        }
        ClientEntry::TurnNote {
            id,
            text: body,
            source,
        } => {
            let title = if source.trim().is_empty() {
                "Turn note".to_string()
            } else {
                source.clone()
            };
            Some(render_divider_card(
                s,
                *id,
                &icons::SPARKLE,
                &title,
                body,
                t.muted,
                pane_key,
                k,
                t,
            ))
        }
        ClientEntry::FromPi { id, title, file } => {
            let summary = match (title.trim(), file.trim()) {
                ("", f) => f.to_string(),
                (ti, "") => ti.to_string(),
                (ti, f) => format!("{ti} ({f})"),
            };
            Some(render_divider_card(
                s,
                *id,
                &icons::TERMINAL,
                "Imported from Pi",
                &summary,
                t.brand,
                pane_key,
                k,
                t,
            ))
        }
        ClientEntry::Other { id, entry_kind } => {
            let label = entry_kind.as_deref().unwrap_or("event");
            Some(render_divider_card(
                s,
                *id,
                &icons::SPARKLE,
                label,
                "",
                t.faint,
                pane_key,
                k,
                t,
            ))
        }
    }
}

// ---------------------------------------------------------------------------
// Agent / Task / Background / Schedule / Goal / Linked Event Cards
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
enum AgentTone {
    Ok,
    Err,
    Warn,
    Agent,
    Outside,
}

impl AgentTone {
    fn color(self, t: &PocketTokens) -> Color {
        match self {
            Self::Ok => t.ok,
            Self::Err => t.err,
            Self::Warn => t.warn,
            Self::Agent => t.link,
            Self::Outside => t.spark,
        }
    }
}

enum AgentBodyKind {
    Code,
    Markdown,
    Plain,
    Quiet,
}

struct ParsedAgentCard {
    icon: &'static rune::Icon,
    tone: AgentTone,
    state_badge: String,
    source: String,
    title: String,
    command: Option<String>,
    body: Option<(AgentBodyKind, String)>,
    outcome: Option<String>,
    meta: Vec<String>,
    agy_run: Option<String>,
    subagent_name: Option<String>,
}

fn parse_agent_cards(body: &str, from: Option<&str>) -> Option<Vec<ParsedAgentCard>> {
    let trimmed = body.trim();
    if trimmed.is_empty() {
        return None;
    }

    // Only treat un-authored / non-person messages as background/subagent/goal cards,
    // except `[scheduled] ` which can carry an author.
    let authored = from.is_some_and(|f| !f.trim().is_empty());

    if !authored {
        if trimmed.starts_with("[background] Task ")
            || trimmed.starts_with("[Background task")
            || trimmed.starts_with("TASK ENDED")
        {
            let cards = parse_background_cards(trimmed);
            if !cards.is_empty() {
                return Some(cards);
            }
            // Fallback for custom/demo `[Background task` or `TASK ENDED` messages
            let (first_line, rest) = trimmed.split_once('\n').unwrap_or((trimmed, ""));
            return Some(vec![ParsedAgentCard {
                icon: &icons::TERMINAL,
                tone: AgentTone::Ok,
                state_badge: "TASK ENDED".to_string(),
                source: "Background task".to_string(),
                title: first_line
                    .trim_start_matches("[Background task]")
                    .trim_start_matches("TASK ENDED")
                    .trim_start_matches(['·', ':', ' ', ']'])
                    .trim()
                    .to_string(),
                command: None,
                body: (!rest.trim().is_empty())
                    .then(|| (AgentBodyKind::Code, rest.trim().to_string())),
                outcome: None,
                meta: Vec::new(),
                agy_run: None,
                subagent_name: None,
            }]);
        }
        if trimmed.starts_with("[subagent ") {
            let cards = parse_subagent_report_cards(trimmed);
            if !cards.is_empty() {
                return Some(cards);
            }
        }
        if trimmed.starts_with("[goal] `")
            && let Some(card) = parse_goal_card(trimmed)
        {
            return Some(vec![card]);
        }
        if trimmed.starts_with("[via ")
            && let Some(card) = parse_via_card(trimmed)
        {
            return Some(vec![card]);
        }
    }

    if let Some(rest) = trimmed.strip_prefix("[scheduled] ") {
        if !authored
            && rest.starts_with("[via ")
            && let Some(mut card) = parse_via_card(rest)
        {
            card.meta.push("Scheduled".to_string());
            return Some(vec![card]);
        }
        let who = from
            .filter(|f| !f.trim().is_empty())
            .unwrap_or("Pi")
            .to_string();
        return Some(vec![ParsedAgentCard {
            icon: &icons::CLOCK,
            tone: AgentTone::Agent,
            state_badge: "SCHEDULED".to_string(),
            source: "Set up earlier".to_string(),
            title: who,
            command: None,
            body: (!rest.trim().is_empty())
                .then(|| (AgentBodyKind::Markdown, rest.trim().to_string())),
            outcome: None,
            meta: Vec::new(),
            agy_run: None,
            subagent_name: None,
        }]);
    }

    None
}

fn split_prefixed_parts(text: &str, marker: &str) -> Vec<String> {
    let mut parts: Vec<String> = Vec::new();
    for chunk in text.split("\n\n") {
        if !parts.is_empty() && !chunk.starts_with(marker) {
            if let Some(last) = parts.last_mut() {
                last.push_str("\n\n");
                last.push_str(chunk);
            }
        } else {
            parts.push(chunk.to_string());
        }
    }
    parts
}

fn parse_background_cards(text: &str) -> Vec<ParsedAgentCard> {
    let mut cards = Vec::new();
    for part in split_prefixed_parts(text, "[background] Task ") {
        if let Some(card) = parse_single_background_card(&part) {
            cards.push(card);
        }
    }
    cards
}

fn parse_single_background_card(part: &str) -> Option<ParsedAgentCard> {
    let rest_after_prefix = part.strip_prefix("[background] Task ")?;
    let (head_line, after_head) = rest_after_prefix.split_once('\n')?;
    let (id, after_id) = head_line.split_once(' ')?;
    let (ended_raw, took_raw) = after_id.rsplit_once(" after ")?;
    let took = took_raw.trim_end_matches('.').trim();
    if took.is_empty() || took.len() > 24 {
        return None;
    }

    let (cmd_line, body_rest) = after_head.split_once('\n').unwrap_or((after_head, ""));
    let command_raw = cmd_line.strip_prefix("Command: ")?.trim();
    let command = unquote_command(command_raw);

    let output = extract_fenced_tag(body_rest, "background-output");
    let agy_run = output.as_deref().and_then(|out| extract_agy_run_id(out, id));

    let (tone, exit_meta, extra_ended) = if let Some(after_code) = ended_raw.strip_prefix("exited with code ") {
        let code_end = after_code
            .find(|c: char| c == ',' || c == ';' || c.is_whitespace())
            .unwrap_or(after_code.len());
        let code_str = &after_code[..code_end];
        let trailing = after_code[code_end..].trim_start_matches([',', ';', ' ']);
        let tone = if code_str == "0" {
            AgentTone::Ok
        } else {
            AgentTone::Err
        };
        (tone, format!("Exit code {code_str}"), trailing.to_string())
    } else {
        (AgentTone::Warn, capitalize_first(ended_raw), String::new())
    };

    let mut meta = vec![exit_meta, format!("Took {took}")];
    if !extra_ended.is_empty() {
        meta.push(capitalize_first(&extra_ended));
    }
    if output.is_some() && body_rest.starts_with("The end of its output") {
        meta.push("Only the end of its output".to_string());
    }

    let body = match output {
        Some(out) => Some((AgentBodyKind::Code, out)),
        None => Some((AgentBodyKind::Quiet, "It printed nothing.".to_string())),
    };

    Some(ParsedAgentCard {
        icon: &icons::TERMINAL,
        tone,
        state_badge: "TASK ENDED".to_string(),
        source: "Background task".to_string(),
        title: format!("Task {id}"),
        command: (!command.is_empty()).then_some(command),
        body,
        outcome: None,
        meta,
        agy_run,
        subagent_name: None,
    })
}

fn extract_agy_run_id(output: &str, expected_id: &str) -> Option<String> {
    let marker = "with the antigravity tool: action output, id ";
    let idx = output.rfind(marker)?;
    let tail = output[idx + marker.len()..].trim();
    let run_id = tail.trim_end_matches('.').trim();
    if run_id.len() >= 6 && run_id.len() <= 16 && run_id == expected_id {
        Some(run_id.to_string())
    } else {
        None
    }
}

fn parse_subagent_report_cards(text: &str) -> Vec<ParsedAgentCard> {
    let mut cards = Vec::new();
    for part in split_prefixed_parts(text, "[subagent ") {
        if let Some(card) = parse_single_subagent_card(&part) {
            cards.push(card);
        }
    }
    cards
}

fn parse_single_subagent_card(part: &str) -> Option<ParsedAgentCard> {
    let inner = part.strip_prefix("[subagent ")?;
    let close = inner.find(']')?;
    let header = &inner[..close];
    let written = inner[close + 1..].trim();

    let mut parts = header.splitn(3, ' ');
    let name = parts.next()?.trim();
    let verb = parts.next()?.trim();
    let after = parts.next().unwrap_or("").trim();

    let (base_state, tone) = match verb {
        "answered" => ("REPORT", AgentTone::Agent),
        "failed" => ("FAILED", AgentTone::Err),
        "stopped" => ("STOPPED", AgentTone::Warn),
        "stalled" => ("STALLED", AgentTone::Warn),
        _ => return None,
    };

    let (unlabelled, outcome) = take_reported_outcome(written);
    let body_text = extract_fenced_tag(&unlabelled, "subagent-report")
        .unwrap_or_else(|| unlabelled.trim().to_string());

    let mut meta = Vec::new();
    let state_badge = if verb != "answered" && !after.is_empty() {
        if let Some((more, why)) = after.split_once(':') {
            let why_trimmed = why.trim();
            if !why_trimmed.is_empty() {
                meta.push(why_trimmed.to_string());
            }
            let more_trimmed = more.trim();
            if more_trimmed.is_empty() {
                base_state.to_string()
            } else {
                format!("{base_state} {}", more_trimmed.to_ascii_uppercase())
            }
        } else {
            format!("{base_state} {}", after.to_ascii_uppercase())
        }
    } else {
        base_state.to_string()
    };

    Some(ParsedAgentCard {
        icon: &icons::FORK,
        tone,
        state_badge,
        source: "Subagent".to_string(),
        title: name.to_string(),
        command: None,
        body: (!body_text.trim().is_empty())
            .then(|| (AgentBodyKind::Markdown, body_text.trim().to_string())),
        outcome,
        meta,
        agy_run: None,
        subagent_name: Some(name.to_string()),
    })
}

fn parse_goal_card(text: &str) -> Option<ParsedAgentCard> {
    let rest = text.strip_prefix("[goal] `")?;
    let cmd_end = rest.find("` ")?;
    let command = &rest[..cmd_end];
    let after_cmd = &rest[cmd_end + 2..];

    let (failed, after_what) = if let Some(r) = after_cmd.strip_prefix("still fails ") {
        (true, r)
    } else {
        let r = after_cmd.strip_prefix("was cut off by a server restart ")?;
        (false, r)
    };

    let after_paren = after_what.strip_prefix('(')?;
    let paren_end = after_paren.find("). ")?;
    let how = &after_paren[..paren_end];
    let said = after_paren[paren_end + 3..]
        .trim_end()
        .trim_end_matches("Keep working until it passes.")
        .trim();

    Some(ParsedAgentCard {
        icon: if failed { &icons::ALERT } else { &icons::CHECK },
        tone: if failed { AgentTone::Err } else { AgentTone::Warn },
        state_badge: if failed { "CHECK FAILED" } else { "CHECK CUT OFF" }.to_string(),
        source: "Goal".to_string(),
        title: "Goal check".to_string(),
        command: (!command.is_empty()).then(|| command.to_string()),
        body: (!said.is_empty()).then(|| (AgentBodyKind::Markdown, said.to_string())),
        outcome: None,
        meta: if how.is_empty() {
            Vec::new()
        } else {
            vec![capitalize_first(how)]
        },
        agy_run: None,
        subagent_name: None,
    })
}

fn parse_via_card(text: &str) -> Option<ParsedAgentCard> {
    let rest = text.strip_prefix("[via ")?;
    let close = rest.find("] ")?;
    let label = rest[..close].trim();
    if label.is_empty() || label.len() > 300 || label.contains('\n') {
        return None;
    }
    let mut sent = rest[close + 2..].trim();
    let scheduled = if let Some(stripped) = sent.strip_prefix("[scheduled] ") {
        sent = stripped.trim();
        true
    } else {
        false
    };

    if let Some(addr) = label.strip_prefix("linked session ") {
        let (unlabelled, outcome) = take_reported_outcome(sent);
        let fenced = extract_fenced_tag(&unlabelled, "linked-session-message");
        let done = unlabelled.contains("finished its run");
        let failed = unlabelled.contains("failed:");
        let stopped = unlabelled.contains("was stopped");
        if fenced.is_none() && !done && !failed && !stopped {
            return None;
        }
        let body_text = fenced.unwrap_or_default();
        let body = if stopped && (body_text.trim().is_empty() || body_text.trim() == "its run was stopped") {
            Some((AgentBodyKind::Quiet, "It was stopped before it answered.".to_string()))
        } else if body_text.trim().is_empty() {
            None
        } else {
            Some((
                if failed { AgentBodyKind::Plain } else { AgentBodyKind::Markdown },
                body_text.trim().to_string(),
            ))
        };
        let mut meta = Vec::new();
        if scheduled {
            meta.push("Scheduled".to_string());
        }
        return Some(ParsedAgentCard {
            icon: &icons::FORK,
            tone: if failed {
                AgentTone::Err
            } else if stopped {
                AgentTone::Warn
            } else {
                AgentTone::Agent
            },
            state_badge: if done {
                "FINAL ANSWER"
            } else if failed {
                "FAILED"
            } else if stopped {
                "STOPPED"
            } else {
                "MESSAGE"
            }
            .to_string(),
            source: "Linked session".to_string(),
            title: addr.trim().to_string(),
            command: None,
            body,
            outcome,
            meta,
            agy_run: None,
            subagent_name: None,
        });
    }

    let is_pip = label == "PiP";
    let webhook = label.strip_prefix("webhook ");
    let watch = label.strip_prefix("watch ").or_else(|| (label == "PR watch").then_some("Pull request"));
    let mut meta = Vec::new();
    if scheduled {
        meta.push("Scheduled".to_string());
    }

    Some(ParsedAgentCard {
        icon: if is_pip {
            &icons::PIP
        } else if webhook.is_some() {
            &icons::WEBHOOK
        } else if watch.is_some() {
            &icons::EYE
        } else {
            &icons::SPARKLE
        },
        tone: if is_pip { AgentTone::Agent } else { AgentTone::Outside },
        state_badge: if is_pip {
            "MESSAGE"
        } else if webhook.is_some() {
            "WEBHOOK"
        } else if watch.is_some() {
            "WATCH"
        } else {
            "APP EVENT"
        }
        .to_string(),
        source: if is_pip {
            "PiP"
        } else if webhook.is_some() {
            "Webhook"
        } else if watch.is_some() {
            "GitHub"
        } else {
            "Sent by the app"
        }
        .to_string(),
        title: webhook
            .or(watch)
            .unwrap_or(label)
            .to_string(),
        command: None,
        body: (!sent.is_empty()).then(|| {
            (
                if is_pip { AgentBodyKind::Markdown } else { AgentBodyKind::Plain },
                sent.to_string(),
            )
        }),
        outcome: None,
        meta,
        agy_run: None,
        subagent_name: None,
    })
}

fn extract_fenced_tag(text: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}>\n");
    let close = format!("\n</{tag}>");
    let start = text.find(&open)?;
    let content_start = start + open.len();
    let end_rel = text[content_start..].find(&close)?;
    Some(text[content_start..content_start + end_rel].to_string())
}

fn take_reported_outcome(text: &str) -> (String, Option<String>) {
    let trimmed = text.trim_end();
    if let Some(idx) = trimmed.rfind("\nReported outcome") {
        let line = &trimmed[idx + 1..];
        if let Some((_, val)) = line.split_once(": ") {
            let label = val.trim().trim_end_matches('.').to_string();
            return (trimmed[..idx].to_string(), Some(label));
        }
    }
    (text.to_string(), None)
}

fn unquote_command(raw: &str) -> String {
    if raw.len() >= 2 {
        if raw.starts_with('`') && raw.ends_with('`') {
            return raw[1..raw.len() - 1].to_string();
        }
        if raw.starts_with('“') && raw.ends_with('”') {
            let inner = raw.trim_start_matches('“').trim_end_matches('”');
            return inner.to_string();
        }
    }
    raw.to_string()
}

fn capitalize_first(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) => c.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

#[allow(clippy::too_many_arguments)]
fn render_agent_cards(
    s: &DesktopState,
    room: &RoomState,
    entry_id: u64,
    cards: &[ParsedAgentCard],
    at: Option<u64>,
    pane_key: &str,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let conv_id = room.header.id;
    let raw_toggle_key = format!("raw:{conv_id}:{entry_id}");
    let time_str = at.map(format_clock_hm);

    let mut stack = col()
        .key(format!("{pane_key}-agent-{entry_id}"))
        .w_full()
        .min_w(0.0)
        .gap(10.0);

    for (card_idx, card) in cards.iter().enumerate() {
        let accent = card.tone.color(t);
        let expand_key = format!("agent-all:{conv_id}:{entry_id}:{card_idx}");
        let show_all = s.app.expanded_tools.contains(&expand_key);

        let mut meta_line = row()
            .key(format!("{pane_key}-agent-{entry_id}-{card_idx}-meta"))
            .items_center()
            .gap(6.0)
            .flex_wrap()
            .child(
                text(card.state_badge.as_str())
                    .font(k.ty.small_medium)
                    .color(accent),
            )
            .child(text("·").font(k.ty.small).color(t.faint))
            .child(text(card.source.as_str()).font(k.ty.small).color(t.muted).truncate());

        if let Some(ref ts) = time_str {
            meta_line = meta_line
                .child(text("·").font(k.ty.small).color(t.faint))
                .child(text(ts.as_str()).font(k.ty.small).color(t.muted));
        }

        let header_left = row()
            .key(format!("{pane_key}-agent-{entry_id}-{card_idx}-hl"))
            .grow(1.0)
            .min_w(0.0)
            .items_center()
            .gap(10.0)
            .child(
                row()
                    .key(format!("{pane_key}-agent-{entry_id}-{card_idx}-ic"))
                    .size(24.0, 24.0)
                    .center()
                    .radius(t.r_row)
                    .fill(accent.alpha(0.14))
                    .child(icons::svg(card.icon, 13.5, accent)),
            )
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(2.0)
                    .child(meta_line)
                    .child(
                        text(card.title.as_str())
                            .font(k.ty.ui_medium)
                            .color(t.text)
                            .truncate(),
                    ),
            );

        // Top-right action button: Open report → (AgyRunView / Subagent / MessageActions)
        let agy_run_opt = card.agy_run.clone();
        let sub_conv_opt = card.subagent_name.as_deref().and_then(|name| {
            room.subagents
                .iter()
                .find(|a| a.name == name)
                .map(|a| a.conversation_id)
        });
        let action_label = if agy_run_opt.is_some() {
            "Open report"
        } else if sub_conv_opt.is_some() {
            "Open subagent"
        } else {
            "Open report"
        };

        let open_btn = row()
            .key(format!("{pane_key}-agent-{entry_id}-{card_idx}-open"))
            .items_center()
            .gap(4.0)
            .px(8.0)
            .py(4.0)
            .radius(t.r_control)
            .fill(Color::TRANSPARENT)
            .hover_fill(accent.alpha(0.12))
            .cursor(Cursor::Pointer)
            .on_press(move |st: &mut DesktopState| {
                if let Some(ref run_id) = agy_run_opt {
                    open_agy_run_viewer(st, conv_id, run_id);
                } else if let Some(sub_id) = sub_conv_opt {
                    st.open_subagent(sub_id);
                } else {
                    st.open_overlay(Overlay::MessageActions { entry_id });
                }
            })
            .child(text(action_label).font(k.ty.small_medium).color(accent))
            .child(icons::svg(&icons::ARROW_RIGHT, 12.0, accent));

        let header = row()
            .key(format!("{pane_key}-agent-{entry_id}-{card_idx}-hdr"))
            .w_full()
            .min_w(0.0)
            .items_center()
            .gap(10.0)
            .px(14.0)
            .py(11.0)
            .child(header_left)
            .child(open_btn);

        let mut body_col = col()
            .key(format!("{pane_key}-agent-{entry_id}-{card_idx}-body"))
            .w_full()
            .min_w(0.0)
            .child(header);

        let mut total_output_lines = 0usize;

        if card.command.is_some() || card.body.is_some() {
            let mut inner = col()
                .key(format!("{pane_key}-agent-{entry_id}-{card_idx}-inner"))
                .w_full()
                .min_w(0.0)
                .px(14.0)
                .py(10.0)
                .gap(9.0)
                .border_sides([1.0, 0.0, 0.0, 0.0], t.hair);

            if let Some(ref cmd) = card.command {
                let shown_cmd = if show_all {
                    cmd.clone()
                } else {
                    truncate_chars(cmd, 260)
                };
                inner = inner.child(
                    text(shown_cmd)
                        .font(k.ty.mono)
                        .color(t.muted)
                        .wrap()
                        .wrap_anywhere()
                        .selectable(true)
                        .selection_color(k.selection()),
                );
            }

            if let Some((ref kind, ref body_text)) = card.body {
                match kind {
                    AgentBodyKind::Code | AgentBodyKind::Plain => {
                        let lines: Vec<&str> = body_text.lines().collect();
                        total_output_lines = lines.len();
                        let shown_text = if show_all || lines.len() <= AGENT_CARD_PREVIEW_LINES {
                            body_text.clone()
                        } else {
                            lines[..AGENT_CARD_PREVIEW_LINES].join("\n")
                        };
                        inner = inner.child(
                            col()
                                .key(format!("{pane_key}-agent-{entry_id}-{card_idx}-well"))
                                .w_full()
                                .min_w(0.0)
                                .px(12.0)
                                .py(10.0)
                                .radius(t.r_row)
                                .fill(t.well)
                                .border(1.0, t.hair)
                                .child(
                                    text(shown_text)
                                        .font(k.ty.mono)
                                        .color(t.body)
                                        .wrap()
                                        .wrap_anywhere()
                                        .selectable(true)
                                        .selection_color(k.selection()),
                                ),
                        );
                    }
                    AgentBodyKind::Markdown => {
                        let lines: Vec<&str> = body_text.lines().collect();
                        total_output_lines = lines.len();
                        let preview_owned;
                        let shown_md = if show_all || lines.len() <= AGENT_CARD_PREVIEW_LINES {
                            body_text.as_str()
                        } else {
                            preview_owned = lines[..AGENT_CARD_PREVIEW_LINES].join("\n");
                            preview_owned.as_str()
                        };
                        inner = inner.child(
                            Markdown::new(shown_md)
                                .key(format!("{pane_key}-agent-{entry_id}-{card_idx}-md"))
                                .selectable(true)
                                .wrap_anywhere(true)
                                .windowed(shown_md.len() > 2048)
                                .build(k),
                        );
                    }
                    AgentBodyKind::Quiet => {
                        inner = inner.child(
                            text(body_text.as_str())
                                .font(k.ty.small.italic())
                                .color(t.faint),
                        );
                    }
                }
            }

            body_col = body_col.child(inner);
        }

        if total_output_lines > AGENT_CARD_PREVIEW_LINES {
            let ek = expand_key.clone();
            let toggle_text = if show_all {
                "Show less".to_string()
            } else {
                format!("Show all · {total_output_lines} lines")
            };
            body_col = body_col.child(
                row()
                    .key(format!("{pane_key}-agent-{entry_id}-{card_idx}-toggle"))
                    .w_full()
                    .justify_center()
                    .py(7.0)
                    .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
                    .hover_fill(k.c.hover)
                    .cursor(Cursor::Pointer)
                    .on_press(move |st: &mut DesktopState| {
                        if !st.app.expanded_tools.remove(&ek) {
                            st.app.expanded_tools.insert(ek.clone());
                        }
                    })
                    .child(text(toggle_text).font(k.ty.small_medium).color(t.muted)),
            );
        }

        // Bottom footer row: Exit code 0  Took 14m 20s   |   Show raw
        let mut foot_left = row()
            .key(format!("{pane_key}-agent-{entry_id}-{card_idx}-fl"))
            .grow(1.0)
            .min_w(0.0)
            .items_center()
            .gap(12.0)
            .flex_wrap();

        if let Some(ref outcome) = card.outcome {
            foot_left = foot_left.child(
                el().key(format!("{pane_key}-agent-{entry_id}-{card_idx}-outc"))
                    .px(7.0)
                    .py(2.0)
                    .radius(t.r_pill)
                    .fill(accent.alpha(0.14))
                    .fluid()
                    .child(
                        text(outcome.as_str())
                            .font(k.ty.small_medium)
                            .color(accent)
                            .truncate(),
                    ),
            );
        }
        for (m_idx, item) in card.meta.iter().enumerate() {
            foot_left = foot_left.child(
                text(item.as_str())
                    .key(format!("{pane_key}-agent-{entry_id}-{card_idx}-m-{m_idx}"))
                    .font(k.ty.small)
                    .color(t.muted)
                    .truncate(),
            );
        }

        let rk = raw_toggle_key.clone();
        let show_raw_btn = el()
            .key(format!("{pane_key}-agent-{entry_id}-{card_idx}-raw"))
            .px(7.0)
            .py(3.0)
            .radius(t.r_control)
            .hover_fill(k.c.hover)
            .cursor(Cursor::Pointer)
            .on_press(move |st: &mut DesktopState| {
                st.app.expanded_tools.insert(rk.clone());
            })
            .child(text("Show raw").font(k.ty.small).color(t.muted));

        let more_btn = row()
            .key(format!("{pane_key}-agent-{entry_id}-{card_idx}-more"))
            .h(24.0)
            .px(6.0)
            .center()
            .radius(6.0)
            .hover_fill(t.card_raised)
            .cursor(Cursor::Pointer)
            .on_press(move |st: &mut DesktopState| {
                st.open_overlay(Overlay::MessageActions { entry_id });
            })
            .child(icons::svg(&icons::MORE, 13.0, t.muted));

        body_col = body_col.child(
            row()
                .key(format!("{pane_key}-agent-{entry_id}-{card_idx}-foot"))
                .w_full()
                .min_w(0.0)
                .items_center()
                .gap(8.0)
                .px(14.0)
                .py(8.0)
                .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
                .child(foot_left)
                .child(show_raw_btn)
                .child(more_btn),
        );

        let card_shell = row()
            .key(format!("{pane_key}-agent-{entry_id}-{card_idx}"))
            .w_full()
            .min_w(0.0)
            .items_stretch()
            .radius(t.r_card)
            .fill(t.card)
            .border(1.0, t.hair)
            .clip_rounded(t.r_card)
            .child(
                el().key(format!("{pane_key}-agent-{entry_id}-{card_idx}-stripe"))
                    .w(3.0)
                    .fill(accent),
            )
            .child(body_col.grow(1.0));

        stack = stack.child(card_shell);
    }

    stack
}

// ---------------------------------------------------------------------------
// User Entries & Inline Entry Images
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn render_user_entry(
    s: &DesktopState,
    room: &RoomState,
    id: u64,
    body: &str,
    images: u32,
    from: Option<&str>,
    files: Option<&[Value]>,
    at: Option<u64>,
    pane_key: &str,
    metrics: TranscriptMetrics,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let conv_id = room.header.id;
    let raw_key = format!("raw:{conv_id}:{id}");
    let showing_raw = s.app.expanded_tools.contains(&raw_key);
    let parsed_cards = parse_agent_cards(body, from);

    if let Some(ref cards) = parsed_cards
        && !showing_raw
    {
        return render_agent_cards(s, room, id, cards, at, pane_key, k, t);
    }

    let is_multiplayer = room.clients > 1 || room.authors.len() > 1 || room.presence.len() > 1;
    let is_subagent_room = room.header.kind == "subagent";
    let author_from_room = room.authors.get(&id.to_string()).map(String::as_str);
    let effective_from = author_from_room
        .or(from)
        .filter(|f| !f.trim().is_empty());
    let resolved_author = effective_from
        .map(|f| {
            s.app
                .users
                .iter()
                .find(|u| u.id == f)
                .map(|u| u.name.as_str())
                .or_else(|| {
                    if !s.app.user.id.is_empty() && s.app.user.id == f {
                        Some(s.app.user.name.as_str())
                    } else {
                        None
                    }
                })
                .unwrap_or(f)
        })
        .or_else(|| is_subagent_room.then_some("Main agent"));
    let show_author = resolved_author.is_some_and(|author| {
        let is_self = (!s.app.user.id.is_empty() && effective_from == Some(s.app.user.id.as_str()))
            || (!s.app.user.name.is_empty() && author == s.app.user.name);
        is_multiplayer || !is_self
    });

    let attachments = build_attachment_strip(images, files, pane_key, id, k, t);
    let entry_images_el = render_entry_images(s, conv_id, id, images, body, pane_key, k, t);
    let time_str = at.map(format_clock_hm);

    let mut actions_row = row()
        .key(format!("{pane_key}-user-{id}-acts"))
        .items_center()
        .gap(6.0)
        .pt(2.0);

    if let Some(ref ts) = time_str {
        actions_row = actions_row.child(text(ts.as_str()).font(k.ty.small).color(t.faint));
    }

    if parsed_cards.is_some() && showing_raw {
        let rk = raw_key.clone();
        actions_row = actions_row.child(
            el().key(format!("{pane_key}-user-{id}-showcard"))
                .px(6.0)
                .py(2.0)
                .radius(t.r_control)
                .hover_fill(k.c.hover)
                .cursor(Cursor::Pointer)
                .on_press(move |st: &mut DesktopState| {
                    st.app.expanded_tools.remove(&rk);
                })
                .child(text("Show card").font(k.ty.small_medium).color(t.link)),
        );
    }

    actions_row = actions_row
        .child(
            row()
                .key(format!("{pane_key}-user-{id}-editfork"))
                .role("button")
                .label("Edit or fork message")
                .h(24.0)
                .px(6.0)
                .items_center()
                .gap(4.5)
                .radius(6.0)
                .hover_fill(t.card_raised)
                .cursor(Cursor::Pointer)
                .hit()
                .on_press(move |st: &mut DesktopState| {
                    st.open_overlay(Overlay::MessageActions { entry_id: id });
                })
                .child(icons::svg(&icons::EDIT, 12.5, t.faint))
                .child(text("Edit / Fork").font(k.ty.small).color(t.faint)),
        )
        .child(
            row()
                .key(format!("{pane_key}-user-{id}-more"))
                .role("button")
                .label("Message actions")
                .h(24.0)
                .px(6.0)
                .center()
                .radius(6.0)
                .hover_fill(t.card_raised)
                .cursor(Cursor::Pointer)
                .hit()
                .on_press(move |st: &mut DesktopState| {
                    st.open_overlay(Overlay::MessageActions { entry_id: id });
                })
                .child(icons::svg(&icons::MORE, 13.0, t.muted)),
        );

    match s.app.look {
        ThemeLook::Pocket => {
            let mut bubble = col()
                .key(format!("{pane_key}-user-{id}-card"))
                .max_w_frac(0.78)
                .min_w(0.0)
                .px(metrics.card_pad + 2.0)
                .py(metrics.card_pad - 2.0)
                .gap(6.0)
                .radius(t.r_card)
                .fill(t.card_raised)
                .border(1.0, t.hair);

            if show_author && let Some(author) = resolved_author {
                bubble = bubble.child(
                    row()
                        .key(format!("{pane_key}-user-{id}-meta"))
                        .items_center()
                        .gap(6.0)
                        .child(
                            el().key(format!("{pane_key}-user-{id}-badge"))
                                .px(6.0)
                                .py(1.0)
                                .radius(t.r_pill)
                                .fill(t.well)
                                .child(text(author).font(k.ty.small_medium).color(t.muted)),
                        ),
                );
            }

            if !body.is_empty() {
                bubble = bubble.child(
                    text(body)
                        .font(k.ty.body)
                        .color(t.text)
                        .wrap()
                        .wrap_anywhere()
                        .selectable(true)
                        .selection_color(k.selection()),
                );
            }

            if let Some(imgs) = entry_images_el {
                bubble = bubble.child(imgs);
            }

            if let Some(strip) = attachments {
                bubble = bubble.child(strip);
            }

            col()
                .key(format!("{pane_key}-user-{id}"))
                .w_full()
                .min_w(0.0)
                .items_end()
                .gap(3.0)
                .child(bubble)
                .child(actions_row)
        }
        ThemeLook::Lantern => {
            let warm_tint = mix(t.pane, t.brand, if t.is_light { 0.065 } else { 0.06 });
            let editorial_font = k.ty.body.lh(k.ty.body.line_px() * 1.15);

            let mut block = col()
                .key(format!("{pane_key}-user-{id}"))
                .w_full()
                .min_w(0.0)
                .pl(16.0)
                .pr(14.0)
                .py(metrics.card_pad)
                .gap(6.0)
                .radius(t.r_row)
                .fill(warm_tint)
                .border_sides([0.0, 0.0, 0.0, 3.0], t.brand);

            if let Some(author) = resolved_author.filter(|_| show_author) {
                block = block.child(text(author).font(k.ty.small_medium).color(t.brand));
            }

            if !body.is_empty() {
                block = block.child(
                    text(body)
                        .font(editorial_font)
                        .color(t.text)
                        .wrap()
                        .wrap_anywhere()
                        .selectable(true)
                        .selection_color(k.selection()),
                );
            }

            if let Some(imgs) = entry_images_el {
                block = block.child(imgs);
            }

            if let Some(strip) = attachments {
                block = block.child(strip);
            }

            block.child(actions_row)
        }
    }
}

/// Parses `- <path> (<name>, image/..., ...)` attachment lines embedded in user prompts.
fn parse_attached_image_lines(body: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for line in body.lines() {
        let trimmed = line.trim();
        let Some(rest) = trimmed.strip_prefix("- ") else {
            continue;
        };
        let Some((path_part, meta_part)) = rest.split_once(" (") else {
            continue;
        };
        if !meta_part.contains("image/") {
            continue;
        }
        let path = path_part.trim();
        let name = meta_part
            .split(',')
            .next()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| folder_basename(path));
        if !path.is_empty() {
            out.push((path.to_string(), name.to_string()));
        }
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn render_entry_images(
    s: &DesktopState,
    conv_id: ConversationId,
    entry_id: u64,
    images_count: u32,
    body_for_attached: &str,
    pane_key: &str,
    k: &Kit,
    t: &PocketTokens,
) -> Option<El> {
    let attached_imgs = if images_count == 0 && !body_for_attached.is_empty() {
        parse_attached_image_lines(body_for_attached)
    } else {
        Vec::new()
    };

    if images_count == 0 && attached_imgs.is_empty() {
        return None;
    }

    let mut strip = row()
        .key(format!("{pane_key}-eimgs-{entry_id}"))
        .w_full()
        .min_w(0.0)
        .items_center()
        .gap(8.0)
        .flex_wrap();

    if images_count > 0 {
        for idx in 0..(images_count as usize) {
            let key = format!("entry:{conv_id}:{entry_id}:{idx}");
            let label = format!("Image #{}", idx + 1);
            if let Some(img) = s.decoded_images.get(&key) {
                let key_press = key.clone();
                let title_press = format!("Entry #{entry_id} · {label}");
                strip = strip.child(
                    el().key(format!("{pane_key}-eimg-{entry_id}-{idx}"))
                        .w(180.0)
                        .h(120.0)
                        .radius(8.0)
                        .clip_rounded(8.0)
                        .fill(t.well)
                        .border(1.0, t.hair)
                        .cursor(Cursor::Pointer)
                        .pixels_fit(img.pixels(), SurfaceFit::Fit)
                        .on_press(move |st: &mut DesktopState| {
                            st.lightbox_image_key = Some(key_press.clone());
                            st.lightbox_title = title_press.clone();
                            st.open_overlay(Overlay::ImageLightbox);
                        }),
                );
            } else {
                let inflight = s.image_requests_inflight.contains(&key);
                let btn_label = if inflight {
                    format!("Loading image #{}…", idx + 1)
                } else {
                    format!("Load image #{}", idx + 1)
                };
                strip = strip.child(
                    row()
                        .key(format!("{pane_key}-eimg-ph-{entry_id}-{idx}"))
                        .px(12.0)
                        .py(9.0)
                        .gap(6.0)
                        .items_center()
                        .radius(8.0)
                        .fill(t.well)
                        .hover_fill(k.c.hover)
                        .border(1.0, t.hair_strong)
                        .cursor(Cursor::Pointer)
                        .on_press(move |st: &mut DesktopState| {
                            st.ensure_entry_image(conv_id, entry_id, idx);
                        })
                        .child(icons::svg(&icons::EYE, 13.0, t.muted))
                        .child(text(btn_label).font(k.ty.small_medium).color(t.muted)),
                );
            }
        }
    } else {
        for (idx, (path, name)) in attached_imgs.into_iter().enumerate() {
            let key = format!("file:{conv_id}:{path}");
            if let Some(img) = s.decoded_images.get(&key) {
                let key_press = key.clone();
                let title_press = name.clone();
                strip = strip.child(
                    el().key(format!("{pane_key}-fimg-{entry_id}-{idx}"))
                        .w(180.0)
                        .h(120.0)
                        .radius(8.0)
                        .clip_rounded(8.0)
                        .fill(t.well)
                        .border(1.0, t.hair)
                        .cursor(Cursor::Pointer)
                        .pixels_fit(img.pixels(), SurfaceFit::Fit)
                        .on_press(move |st: &mut DesktopState| {
                            st.lightbox_image_key = Some(key_press.clone());
                            st.lightbox_title = title_press.clone();
                            st.open_overlay(Overlay::ImageLightbox);
                        }),
                );
            } else {
                let inflight = s.image_requests_inflight.contains(&key);
                let btn_label = if inflight {
                    format!("Loading {name}…")
                } else {
                    format!("Load {name}")
                };
                let path_press = path.clone();
                strip = strip.child(
                    row()
                        .key(format!("{pane_key}-fimg-ph-{entry_id}-{idx}"))
                        .px(12.0)
                        .py(9.0)
                        .gap(6.0)
                        .items_center()
                        .radius(8.0)
                        .fill(t.well)
                        .hover_fill(k.c.hover)
                        .border(1.0, t.hair_strong)
                        .cursor(Cursor::Pointer)
                        .on_press(move |st: &mut DesktopState| {
                            st.ensure_file_image(conv_id, &path_press);
                        })
                        .child(icons::svg(&icons::EYE, 13.0, t.muted))
                        .child(text(btn_label).font(k.ty.small_medium).color(t.muted)),
                );
            }
        }
    }

    Some(strip)
}

fn build_attachment_strip(
    images: u32,
    files: Option<&[Value]>,
    pane_key: &str,
    entry_id: u64,
    k: &Kit,
    t: &PocketTokens,
) -> Option<El> {
    let file_names: Vec<String> = files
        .unwrap_or(&[])
        .iter()
        .filter_map(|v| {
            v.get("name")
                .and_then(Value::as_str)
                .or_else(|| v.get("path").and_then(Value::as_str))
                .or_else(|| v.as_str())
                .map(|s| folder_basename(s).to_string())
        })
        .collect();

    if images == 0 && file_names.is_empty() {
        return None;
    }

    let mut strip = row()
        .key(format!("{pane_key}-user-{entry_id}-att"))
        .items_center()
        .gap(6.0)
        .flex_wrap();

    if images > 0 {
        let label = if images == 1 {
            "1 image".to_string()
        } else {
            format!("{images} images")
        };
        strip = strip.child(
            row()
                .key(format!("{pane_key}-user-{entry_id}-imgs"))
                .items_center()
                .gap(4.0)
                .px(7.0)
                .py(2.0)
                .radius(t.r_pill)
                .fill(t.well)
                .border(1.0, t.hair)
                .child(icons::svg(&icons::EYE, 11.5, t.muted))
                .child(text(label).font(k.ty.small).color(t.muted)),
        );
    }

    for (idx, fname) in file_names.iter().enumerate() {
        strip = strip.child(
            row()
                .key(format!("{pane_key}-user-{entry_id}-file-{idx}"))
                .fluid()
                .items_center()
                .gap(4.0)
                .px(7.0)
                .py(2.0)
                .radius(t.r_pill)
                .fill(t.well)
                .border(1.0, t.hair)
                .child(icons::svg(&icons::FILE, 11.5, t.muted))
                .child(text(fname.as_str()).font(k.ty.small).color(t.muted).truncate()),
        );
    }

    Some(strip)
}

// ---------------------------------------------------------------------------
// Activity Groups & Rich Tool Cards
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn render_activity_group(
    s: &DesktopState,
    room: &RoomState,
    group_id: &str,
    seg_idx: usize,
    items: &[ActivityItem<'_>],
    total_tools: usize,
    has_error: bool,
    has_running: bool,
    pane_key: &str,
    metrics: TranscriptMetrics,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let toggle_key = format!("{}:{group_id}", room.header.id);
    let default_open = !s.app.fold_activity || has_running || has_error;
    let is_expanded = default_open ^ s.app.expanded_groups.contains(&toggle_key);

    let status_icon = if has_running {
        el().size(7.0, 7.0).radius(3.5).fill(t.brand)
    } else if has_error {
        icons::svg(&icons::ALERT, 12.5, t.err)
    } else {
        icons::svg(&icons::CHECK, 12.5, t.ok)
    };

    let summary_text = format_activity_summary(items, total_tools, s.app.thinking_mode);
    let chevron_icon = if is_expanded {
        &icons::CHEVRON_DOWN
    } else {
        &icons::CHEVRON_RIGHT
    };

    let toggle_key_press = toggle_key.clone();
    let header_pill = row()
        .key(format!("{pane_key}-ag-{seg_idx}-{group_id}-hdr"))
        .w_fit()
        .items_center()
        .gap(7.0)
        .px(11.0)
        .py(5.0)
        .radius(t.r_pill)
        .fill(if is_expanded { t.card } else { t.well })
        .hover_fill(k.c.hover)
        .press_fill(k.c.pressed)
        .border(
            1.0,
            if has_error {
                mix(t.hair, t.err, 0.45)
            } else if has_running {
                mix(t.hair, t.brand, 0.45)
            } else {
                t.hair
            },
        )
        .cursor(Cursor::Pointer)
        .on_press(move |state: &mut DesktopState| {
            if !state.app.expanded_groups.remove(&toggle_key_press) {
                state.app.expanded_groups.insert(toggle_key_press.clone());
            }
        })
        .child(status_icon)
        .child(text(summary_text).font(k.ty.small_medium).color(t.muted))
        .child(icons::svg(chevron_icon, 12.0, t.faint));

    // Render inline `ui` Pocket Surfaces directly at their tool-call anchor (matching Web `InlineRow`),
    // even when surrounding tool activity is folded.
    let mut inline_surfaces: Vec<&pp_protocol::types::SurfaceView> = Vec::new();
    for item in items {
        if let ActivityItem::Tool {
            call_id,
            name,
            is_error,
            ..
        } = item
            && *name == "ui"
            && !*is_error
            && let Some(surface) = room
                .surfaces
                .values()
                .find(|sv| !sv.call_id.is_empty() && sv.call_id == *call_id)
        {
            inline_surfaces.push(surface);
        }
    }

    let mut group_col = col()
        .key(format!("{pane_key}-ag-{seg_idx}-{group_id}"))
        .w_full()
        .min_w(0.0)
        .gap(metrics.block_gap)
        .child(header_pill);

    for surface in &inline_surfaces {
        group_col = group_col.child(crate::ui::surfaces::render_surface_card(
            s,
            room.header.id,
            surface,
            pane_key,
            k,
        ));
    }

    if is_expanded {
        let mut rail = col()
            .key(format!("{pane_key}-ag-{seg_idx}-{group_id}-rail"))
            .min_w(0.0)
            .ml(10.0)
            .pl(14.0)
            .py(2.0)
            .gap(metrics.block_gap)
            .border_sides([0.0, 0.0, 0.0, 2.0], t.hair_strong);

        let mut rendered_any = false;
        for (item_idx, item) in items.iter().enumerate() {
            match item {
                ActivityItem::Thinking {
                    entry_id,
                    block_index,
                    text: thought,
                    redacted,
                    partial,
                } => {
                    if let Some(node) = render_thinking_item(
                        s,
                        room.header.id,
                        format!("thought-{entry_id}-{block_index}"),
                        thought,
                        *redacted,
                        *partial,
                        pane_key,
                        k,
                        t,
                    ) {
                        rail = rail.child(node);
                        rendered_any = true;
                    }
                }
                ActivityItem::Tool {
                    entry_id,
                    call_id,
                    name,
                    args,
                    result,
                    live_slot,
                    is_error,
                    is_running,
                } => {
                    rail = rail.child(render_tool_card(
                        s,
                        room,
                        *entry_id,
                        item_idx,
                        call_id,
                        name,
                        args,
                        *result,
                        *live_slot,
                        *is_error,
                        *is_running,
                        pane_key,
                        k,
                        t,
                    ));
                    rendered_any = true;
                }
                ActivityItem::OrphanToolResult { entry } => {
                    if let ClientEntry::ToolResult {
                        id,
                        call_id,
                        name,
                        text: body,
                        is_error,
                        details,
                        clipped,
                        images,
                        ..
                    } = entry
                    {
                        rail = rail.child(render_standalone_tool_result(
                            s,
                            room,
                            *id,
                            call_id,
                            name,
                            body,
                            *is_error,
                            details.as_ref(),
                            clipped.as_ref().is_some_and(is_clipped_value),
                            images.unwrap_or(0),
                            pane_key,
                            k,
                            t,
                        ));
                        rendered_any = true;
                    }
                }
            }
        }

        if rendered_any {
            group_col = group_col.child(rail);
        }
    }

    group_col
}

fn format_activity_summary(
    items: &[ActivityItem<'_>],
    total_tools: usize,
    thinking_mode: ThinkingMode,
) -> String {
    let mut tool_names: Vec<String> = Vec::new();
    let mut thought_count = 0usize;

    for item in items {
        match item {
            ActivityItem::Thinking { .. } => {
                if thinking_mode != ThinkingMode::Off {
                    thought_count += 1;
                }
            }
            ActivityItem::Tool { name, args, .. } => {
                let label = friendly_tool_label(name, args);
                if !label.is_empty() && !tool_names.contains(&label) {
                    tool_names.push(label);
                }
            }
            ActivityItem::OrphanToolResult {
                entry: ClientEntry::ToolResult { name, .. },
            } => {
                if !name.is_empty() && !tool_names.iter().any(|n| n == name) {
                    tool_names.push(name.clone());
                }
            }
            ActivityItem::OrphanToolResult { .. } => {}
        }
    }

    let step_count = if total_tools > 0 {
        total_tools
    } else {
        thought_count.max(items.len())
    };
    let step_word = if step_count == 1 { "step" } else { "steps" };

    if !tool_names.is_empty() {
        let joined = if tool_names.len() > 4 {
            format!("{} +{}", tool_names[..4].join(", "), tool_names.len() - 4)
        } else {
            tool_names.join(", ")
        };
        format!("{step_count} {step_word} · {joined}")
    } else if thought_count > 0 {
        if thought_count == 1 {
            "1 thought".to_string()
        } else {
            format!("{thought_count} thoughts")
        }
    } else {
        format!("{step_count} {step_word}")
    }
}

#[allow(clippy::too_many_arguments)]
fn render_thinking_item(
    s: &DesktopState,
    conv_id: ConversationId,
    thought_id: String,
    thought: &str,
    redacted: bool,
    partial: bool,
    pane_key: &str,
    k: &Kit,
    t: &PocketTokens,
) -> Option<El> {
    if s.app.thinking_mode == ThinkingMode::Off {
        return None;
    }

    let trimmed = thought.trim();
    if trimmed.is_empty() && !redacted && !partial {
        return None;
    }

    let toggle_key = format!("{conv_id}:{thought_id}");
    let default_open = s.app.thinking_mode == ThinkingMode::Open;
    let is_open = default_open ^ s.app.expanded_thoughts.contains(&toggle_key);

    let preview = if redacted {
        "Redacted reasoning".to_string()
    } else {
        let first_line = trimmed.lines().next().unwrap_or("");
        truncate_chars(first_line, 96)
    };

    let header_label = if partial { "Thinking…" } else { "Thought" };
    let chevron_icon = if is_open {
        &icons::CHEVRON_DOWN
    } else {
        &icons::CHEVRON_RIGHT
    };

    let toggle_press = toggle_key.clone();
    let mut hdr = row()
        .key(format!("{pane_key}-{thought_id}-hdr"))
        .w_full()
        .min_w(0.0)
        .items_center()
        .gap(6.0)
        .px(6.0)
        .py(4.0)
        .radius(t.r_row)
        .fill(Color::TRANSPARENT)
        .hover_fill(k.c.hover)
        .cursor(Cursor::Pointer)
        .on_press(move |state: &mut DesktopState| {
            if !state.app.expanded_thoughts.remove(&toggle_press) {
                state.app.expanded_thoughts.insert(toggle_press.clone());
            }
        })
        .child(icons::svg(chevron_icon, 12.0, t.muted))
        .child(text(header_label).font(k.ty.small_medium).color(t.muted));

    if !is_open && !preview.is_empty() {
        hdr = hdr.child(
            text(preview)
                .font(k.ty.small.italic())
                .color(t.faint)
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .truncate(),
        );
    }

    let mut container = col()
        .key(format!("{pane_key}-{thought_id}"))
        .w_full()
        .min_w(0.0)
        .gap(4.0)
        .child(hdr);

    if is_open {
        let body_text = if redacted {
            "Reasoning content was redacted by the model provider."
        } else if trimmed.is_empty() {
            "…"
        } else {
            trimmed
        };
        container = container.child(
            col().key(format!("{pane_key}-{thought_id}-body"))
                .w_full()
                .px(11.0)
                .py(8.0)
                .radius(t.r_row)
                .fill(mix(t.pane, t.well, 0.65))
                .border(1.0, t.hair)
                .child(
                    text(body_text)
                        .font(k.ty.ui.italic())
                        .color(t.muted)
                        .wrap()
                        .wrap_anywhere()
                        .selectable(true)
                        .selection_color(k.selection()),
                ),
        );
    }

    Some(container)
}

fn friendly_tool_label(name: &str, args: &Value) -> String {
    let lower = name.to_ascii_lowercase();
    match lower.as_str() {
        "subagent" => args
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("subagent")
            .to_string(),
        "team" | "agent-teams" => match args.get("action").and_then(Value::as_str) {
            Some("start") => "start session".to_string(),
            Some("message" | "send") => "message session".to_string(),
            Some("list") => "list sessions".to_string(),
            Some("read") => "read session".to_string(),
            Some("accept") => "accept worker".to_string(),
            Some("stop") => "stop session".to_string(),
            Some("step") => "set step".to_string(),
            _ => "team".to_string(),
        },
        "antigravity" => match args
            .get("action")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(act) => format!("antigravity · {act}"),
            None => "antigravity".to_string(),
        },
        "transcript_search" => "search history".to_string(),
        "transcript_read" => "read history".to_string(),
        "ask_someone" => "draft a question".to_string(),
        "codemode" => "codemode".to_string(),
        _ => name.to_string(),
    }
}

fn is_clipped_value(val: &Value) -> bool {
    match val {
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_u64().unwrap_or(0) > 0,
        Value::Object(map) => !map.is_empty(),
        Value::String(s) => !s.trim().is_empty(),
        _ => false,
    }
}

fn call_has_clipped_args(room: &RoomState, entry_id: u64, call_id: &str) -> bool {
    let Some(ClientEntry::Assistant { blocks, .. }) = room.entries.get(&entry_id) else {
        return false;
    };
    blocks.iter().any(|b| match b {
        ClientBlock::ToolCall { id, clipped, .. } if id == call_id => {
            clipped.as_ref().is_some_and(|m| !m.is_empty())
        }
        _ => false,
    })
}

fn open_agy_run_viewer(st: &mut DesktopState, conv_id: ConversationId, run_id: &str) {
    st.agy_run_viewer = Some(AgyRunViewerState {
        conv_id,
        run_id: run_id.to_string(),
        steps: None,
        raw_mode: false,
        raw_output: None,
        steer_draft: String::new(),
    });
    st.send_command(BackendCommand::LoadAgySteps {
        conv_id,
        run_id: run_id.to_string(),
        since: 0,
        r#gen: String::new(),
        tail: 200,
    });
    st.open_overlay(Overlay::AgyRunView);
}

#[allow(clippy::too_many_arguments)]
fn render_tool_card(
    s: &DesktopState,
    room: &RoomState,
    entry_id: u64,
    item_idx: usize,
    call_id: &str,
    name: &str,
    args: &Value,
    result: Option<&ClientEntry>,
    live_slot: Option<&ClientToolSlot>,
    is_error: bool,
    is_running: bool,
    pane_key: &str,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let conv_id = room.header.id;
    let lower = name.to_ascii_lowercase();
    let toggle_key = if call_id.is_empty() {
        format!("{conv_id}:tool-{entry_id}-{item_idx}")
    } else {
        format!("{conv_id}:{call_id}")
    };
    let stable_id = if call_id.is_empty() {
        format!("{entry_id}-{item_idx}")
    } else {
        format!("{entry_id}-{item_idx}-{call_id}")
    };

    let details = result
        .and_then(|r| match r {
            ClientEntry::ToolResult { details, .. } => details.as_ref(),
            _ => None,
        })
        .or_else(|| live_slot.and_then(|slot| slot.details.as_ref()));

    // Keep completed `ask` answers & errors & running tools open by default
    let has_ask_answers = lower == "ask"
        && details
            .and_then(|d| d.get("answers"))
            .and_then(Value::as_array)
            .is_some_and(|a| !a.is_empty());
    let default_open = is_error || is_running || has_ask_answers;
    let is_open = default_open ^ s.app.expanded_tools.contains(&toggle_key);

    let (icon, icon_color) = tool_icon(name, t);
    let display_name = friendly_tool_label(name, args);
    let subject = extract_tool_subject(name, args);

    let (status_label, status_fg, status_bg) = if is_error {
        ("error", t.err, t.err_soft)
    } else if is_running {
        ("running", t.brand, t.brand_soft)
    } else if let Some(slot) = live_slot
        && slot.status.eq_ignore_ascii_case("waiting_approval")
    {
        ("approval", t.warn, t.warn_soft)
    } else if result.is_some() {
        ("done", t.ok, t.ok_soft)
    } else {
        ("pending", t.muted, t.well)
    };

    let duration_hint = details
        .and_then(|d| d.get("durationMs").and_then(Value::as_u64))
        .map(format_duration_ms);

    // Quick inline action button in header for special tools (`subagent`, `antigravity`, `ask_someone`)
    let header_action: Option<El> = if lower == "subagent" {
        let sub_conv_id = details
            .and_then(|d| d.get("conversationId").or_else(|| d.get("conversation_id")))
            .and_then(|v| {
                v.as_u64()
                    .or_else(|| v.as_str().and_then(|s| s.parse::<u64>().ok()))
            })
            .or_else(|| {
                let target_name = args.get("name").and_then(Value::as_str)?;
                room.subagents
                    .iter()
                    .find(|a| a.name == target_name)
                    .map(|a| a.conversation_id)
            });
        sub_conv_id.map(|target_id| {
            row()
                .key(format!("{pane_key}-tc-{stable_id}-open-sub"))
                .items_center()
                .gap(4.0)
                .px(8.0)
                .py(2.0)
                .radius(t.r_control)
                .fill(t.brand_soft)
                .hover_fill(t.brand.alpha(0.24))
                .cursor(Cursor::Pointer)
                .on_press(move |st: &mut DesktopState| {
                    st.open_subagent(target_id);
                })
                .child(text("Open").font(k.ty.small_medium).color(t.brand))
                .child(icons::svg(&icons::ARROW_RIGHT, 11.5, t.brand))
        })
    } else if lower == "antigravity" {
        let run_id_opt = details
            .and_then(|d| d.get("id").or_else(|| d.get("runId")))
            .and_then(Value::as_str)
            .or_else(|| args.get("id").and_then(Value::as_str))
            .map(ToOwned::to_owned);
        Some(
            row()
                .key(format!("{pane_key}-tc-{stable_id}-open-agy"))
                .items_center()
                .gap(4.0)
                .px(8.0)
                .py(2.0)
                .radius(t.r_control)
                .fill(t.ok_soft)
                .hover_fill(t.ok.alpha(0.22))
                .cursor(Cursor::Pointer)
                .on_press(move |st: &mut DesktopState| {
                    if let Some(ref rid) = run_id_opt {
                        open_agy_run_viewer(st, conv_id, rid);
                    } else {
                        st.send_command(BackendCommand::LoadAgyRuns { conv_id });
                        st.open_overlay(Overlay::AgyRuns);
                    }
                })
                .child(text("Open run").font(k.ty.small_medium).color(t.ok))
                .child(icons::svg(&icons::ARROW_RIGHT, 11.5, t.ok)),
        )
    } else if lower == "ask_someone" {
        Some(
            row()
                .key(format!("{pane_key}-tc-{stable_id}-ask-someone"))
                .items_center()
                .gap(4.0)
                .px(8.0)
                .py(2.0)
                .radius(t.r_control)
                .fill(t.card_raised)
                .hover_fill(k.c.hover)
                .border(1.0, t.hair)
                .cursor(Cursor::Pointer)
                .on_press(move |st: &mut DesktopState| {
                    st.send_command(BackendCommand::LoadAskSomeone { conv_id });
                    st.open_overlay(Overlay::AskSomeone);
                })
                .child(text("Questions").font(k.ty.small_medium).color(t.link))
                .child(icons::svg(&icons::ARROW_RIGHT, 11.5, t.link)),
        )
    } else {
        None
    };

    let toggle_press = toggle_key.clone();
    let mut header = row()
        .key(format!("{pane_key}-tc-{stable_id}-hdr"))
        .w_full()
        .min_w(0.0)
        .items_center()
        .gap(8.0)
        .px(10.0)
        .py(7.0)
        .cursor(Cursor::Pointer)
        .hover_fill(k.c.hover)
        .on_press(move |state: &mut DesktopState| {
            if !state.app.expanded_tools.remove(&toggle_press) {
                state.app.expanded_tools.insert(toggle_press.clone());
            }
        })
        .child(icons::svg(icon, 13.5, icon_color))
        .child(text(display_name).font(k.ty.ui_medium).color(t.text).truncate());

    if !subject.is_empty() {
        header = header.child(
            text(subject)
                .font(k.ty.mono)
                .color(t.muted)
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .truncate(),
        );
    } else {
        header = header.child(el().grow(1.0));
    }

    if let Some(act_btn) = header_action {
        header = header.child(act_btn);
    }

    if let Some(dur) = duration_hint {
        header = header.child(text(dur).font(k.ty.small).color(t.faint));
    }

    header = header
        .child(status_pill(
            format!("{pane_key}-tc-{stable_id}-st"),
            status_label,
            status_fg,
            status_bg,
            k,
            t,
        ))
        .child(icons::svg(
            if is_open {
                &icons::CHEVRON_DOWN
            } else {
                &icons::CHEVRON_RIGHT
            },
            12.5,
            t.faint,
        ));

    let border_col = if is_error {
        mix(t.hair, t.err, 0.5)
    } else if is_running {
        mix(t.hair, t.brand, 0.4)
    } else {
        t.hair
    };

    let mut card = col()
        .key(format!("{pane_key}-tc-{stable_id}"))
        .w_full()
        .min_w(0.0)
        .radius(t.r_card)
        .fill(t.card)
        .border(1.0, border_col)
        .clip_rounded(t.r_card)
        .child(header);

    if is_open {
        card = card.child(render_tool_body(
            s,
            room,
            entry_id,
            call_id,
            &stable_id,
            name,
            args,
            result,
            live_slot,
            pane_key,
            k,
            t,
        ));
    }

    card
}

#[allow(clippy::too_many_arguments)]
fn render_tool_body(
    s: &DesktopState,
    room: &RoomState,
    entry_id: u64,
    call_id: &str,
    stable_id: &str,
    name: &str,
    args: &Value,
    result: Option<&ClientEntry>,
    live_slot: Option<&ClientToolSlot>,
    pane_key: &str,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let conv_id = room.header.id;
    let lower = name.to_ascii_lowercase();
    let (result_id, result_text, result_clipped, result_images) = match result {
        Some(ClientEntry::ToolResult {
            id,
            text,
            clipped,
            images,
            ..
        }) => (
            Some(*id),
            text.as_str(),
            clipped.as_ref().is_some_and(is_clipped_value),
            images.unwrap_or(0),
        ),
        _ => (
            None,
            live_slot
                .and_then(|slot| slot.output.as_deref())
                .unwrap_or(""),
            false,
            0,
        ),
    };
    let call_clipped = call_has_clipped_args(room, entry_id, call_id);
    let details = result
        .and_then(|r| match r {
            ClientEntry::ToolResult { details, .. } => details.as_ref(),
            _ => None,
        })
        .or_else(|| live_slot.and_then(|slot| slot.details.as_ref()));

    let mut body = col()
        .key(format!("{pane_key}-tc-{stable_id}-body"))
        .w_full()
        .min_w(0.0)
        .px(10.0)
        .pt(6.0)
        .pb(10.0)
        .gap(8.0)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.hair);

    // Inline tool-result images (e.g. `read` image or browser screenshot)
    if let Some(res_id) = result_id
        && result_images > 0
        && let Some(imgs_el) =
            render_entry_images(s, conv_id, res_id, result_images, "", pane_key, k, t)
    {
        body = body.child(imgs_el);
    }

    // Special tool: `ask` completed answers (<dl>-style Q&A summary)
    if lower == "ask"
        && let Some(answers) = details
            .and_then(|d| d.get("answers"))
            .and_then(Value::as_array)
            .filter(|a| !a.is_empty())
    {
        body = body.child(render_ask_answers_dl(
            format!("{pane_key}-tc-{stable_id}-ask-ans"),
            answers,
            k,
            t,
        ));
        return maybe_append_load_full(body, conv_id, entry_id, result_id, call_clipped, result_clipped, stable_id, pane_key, k, t);
    }

    // Special tool: `codemode` (code snippet preview + nested inner tool-call timeline)
    if lower == "codemode" {
        if let Some(code) = args.get("code").and_then(Value::as_str).filter(|c| !c.trim().is_empty()) {
            body = body.child(render_mono_well(
                format!("{pane_key}-tc-{stable_id}-cm-code"),
                code,
                k,
                t,
            ));
        }
        let nested = details
            .and_then(|d| d.get("calls").or_else(|| d.get("steps")))
            .and_then(Value::as_array);
        if let Some(calls) = nested
            && !calls.is_empty()
        {
            let mut timeline = col()
                .key(format!("{pane_key}-tc-{stable_id}-cm-calls"))
                .w_full()
                .min_w(0.0)
                .px(10.0)
                .py(7.0)
                .gap(4.0)
                .radius(t.r_row)
                .fill(t.well)
                .border(1.0, t.hair);

            for (c_idx, call_val) in calls.iter().enumerate() {
                let st = call_val
                    .get("status")
                    .and_then(Value::as_str)
                    .unwrap_or("ok");
                let st_icon = match st {
                    "ok" | "done" => icons::svg(&icons::CHECK, 12.0, t.ok),
                    "running" => el().size(6.0, 6.0).radius(3.0).fill(t.brand),
                    "cancelled" | "canceled" => icons::svg(&icons::CLOSE, 11.5, t.muted),
                    _ => icons::svg(&icons::ALERT, 12.0, t.err),
                };
                let cname = call_val
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("call");
                let dur = call_val
                    .get("durationMs")
                    .and_then(Value::as_u64)
                    .map(format_duration_ms);
                let err_txt = call_val.get("error").and_then(Value::as_str);

                let mut item_row = row()
                    .key(format!("{pane_key}-tc-{stable_id}-cm-{c_idx}"))
                    .w_full()
                    .min_w(0.0)
                    .items_center()
                    .gap(7.0)
                    .child(st_icon)
                    .child(text(cname).font(k.ty.mono).color(t.text).truncate());

                if let Some(d) = dur {
                    item_row = item_row.child(text(d).font(k.ty.small).color(t.faint));
                }
                if let Some(e) = err_txt.filter(|s| !s.trim().is_empty()) {
                    item_row = item_row.child(
                        text(truncate_chars(e, 100))
                            .font(k.ty.small)
                            .color(t.err)
                            .grow(1.0)
                            .shrink()
                            .min_w(0.0)
                            .truncate(),
                    );
                }
                timeline = timeline.child(item_row);
            }
            body = body.child(timeline);
        }
        if !result_text.is_empty() {
            body = body.child(render_mono_well(
                format!("{pane_key}-tc-{stable_id}-cm-out"),
                result_text,
                k,
                t,
            ));
        }
        return maybe_append_load_full(body, conv_id, entry_id, result_id, call_clipped, result_clipped, stable_id, pane_key, k, t);
    }

    // Special tool: `transcript_search` & `transcript_read` (clickable `e#<id>` hit rows)
    if matches!(lower.as_str(), "transcript_search" | "transcript_read") {
        let hits_arr = details
            .and_then(|d| d.get("hits").or_else(|| d.get("entries")))
            .and_then(Value::as_array);
        if let Some(hits) = hits_arr
            && !hits.is_empty()
        {
            let mut hit_list = col()
                .key(format!("{pane_key}-tc-{stable_id}-hits"))
                .w_full()
                .min_w(0.0)
                .gap(5.0);

            for (h_idx, hit) in hits.iter().enumerate() {
                let Some(hit_eid) = hit
                    .get("entryId")
                    .or_else(|| hit.get("entry_id"))
                    .and_then(Value::as_u64)
                else {
                    continue;
                };
                let role_lbl = hit
                    .get("roleLabel")
                    .or_else(|| hit.get("role"))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let clipped_hit = hit
                    .get("clipped")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let snippet = hit
                    .get("snippet")
                    .or_else(|| hit.get("preview"))
                    .and_then(Value::as_str)
                    .map(|s| truncate_chars(s.trim(), 200))
                    .unwrap_or_default();
                let in_current = room.entries.contains_key(&hit_eid);

                let mut chip = row()
                    .key(format!("{pane_key}-tc-{stable_id}-hit-chip-{h_idx}"))
                    .items_center()
                    .gap(5.0)
                    .px(8.0)
                    .py(3.0)
                    .radius(t.r_pill)
                    .fill(t.brand_soft)
                    .hover_fill(t.brand.alpha(0.24))
                    .border(1.0, t.brand.alpha(0.38))
                    .cursor(Cursor::Pointer)
                    .on_press(move |st: &mut DesktopState| {
                        st.highlighted_entry_id = Some(hit_eid);
                        if !in_current {
                            st.send_command(BackendCommand::LoadEarlierHistory {
                                id: conv_id,
                                before: None,
                                around: Some(hit_eid),
                                until: None,
                            });
                        }
                        st.app.push_notice("info", format!("Jumped to e#{hit_eid}"));
                    })
                    .child(text(format!("e#{hit_eid}")).font(k.ty.mono).color(t.brand));

                if !role_lbl.is_empty() {
                    chip = chip.child(
                        text(format!("· {role_lbl}"))
                            .font(k.ty.small)
                            .color(t.muted),
                    );
                }
                if clipped_hit {
                    chip = chip.child(text("clipped").font(k.ty.small).color(t.faint));
                }

                let mut hit_row = row()
                    .key(format!("{pane_key}-tc-{stable_id}-hit-{h_idx}"))
                    .w_full()
                    .min_w(0.0)
                    .items_center()
                    .gap(8.0)
                    .child(chip);

                if !snippet.is_empty() {
                    hit_row = hit_row.child(
                        text(snippet)
                            .font(k.ty.small)
                            .color(t.muted)
                            .grow(1.0)
                            .shrink()
                            .min_w(0.0)
                            .truncate(),
                    );
                }
                hit_list = hit_list.child(hit_row);
            }
            body = body.child(hit_list);
            return maybe_append_load_full(body, conv_id, entry_id, result_id, call_clipped, result_clipped, stable_id, pane_key, k, t);
        }
    }

    // Standard `bash` / `shell`
    if matches!(
        lower.as_str(),
        "bash" | "shell" | "sh" | "exec" | "terminal"
    ) {
        if let Some(cmd) = args
            .get("command")
            .or_else(|| args.get("cmd"))
            .and_then(Value::as_str)
            .filter(|c| !c.trim().is_empty())
        {
            body = body.child(
                row()
                    .key(format!("{pane_key}-tc-{stable_id}-cmd"))
                    .w_full()
                    .min_w(0.0)
                    .items_start()
                    .gap(6.0)
                    .px(10.0)
                    .py(6.0)
                    .radius(t.r_row)
                    .fill(t.well)
                    .border(1.0, t.hair)
                    .child(text("$").font(k.ty.mono).color(t.brand))
                    .child(
                        text(cmd)
                            .font(k.ty.mono)
                            .color(t.text)
                            .grow(1.0)
                            .shrink()
                            .min_w(0.0)
                            .wrap_anywhere()
                            .selectable(true)
                            .selection_color(k.selection()),
                    ),
            );
        }

        if !result_text.is_empty() {
            body = body.child(render_ansi_well(
                format!("{pane_key}-tc-{stable_id}-ansi"),
                result_text,
                k,
                t,
            ));
        } else {
            body = body.child(text("No output").font(k.ty.small).color(t.faint));
        }
        return maybe_append_load_full(body, conv_id, entry_id, result_id, call_clipped, result_clipped, stable_id, pane_key, k, t);
    }

    // Standard `edit` / `patch`
    if matches!(lower.as_str(), "edit" | "str_replace" | "patch" | "apply_patch") {
        let diff_lines = extract_edit_diff_lines(args, details, result_text);
        if !diff_lines.is_empty() {
            body = body.child(render_diff_well(
                format!("{pane_key}-tc-{stable_id}-diff"),
                &diff_lines,
                k,
                t,
            ));
            if !result_text.trim().is_empty() && !looks_like_diff(result_text) {
                body = body.child(
                    text(result_text.trim())
                        .font(k.ty.small)
                        .color(t.muted)
                        .wrap()
                        .wrap_anywhere(),
                );
            }
            return maybe_append_load_full(body, conv_id, entry_id, result_id, call_clipped, result_clipped, stable_id, pane_key, k, t);
        }
    }

    // Subagent message preview
    if lower == "subagent"
        && let Some(msg) = args.get("message").and_then(Value::as_str).filter(|m| !m.trim().is_empty())
    {
        body = body.child(
            col().key(format!("{pane_key}-tc-{stable_id}-submsg"))
                .w_full()
                .px(10.0)
                .py(7.0)
                .radius(t.r_row)
                .fill(t.well)
                .border(1.0, t.hair)
                .child(
                    text(msg)
                        .font(k.ty.ui)
                        .color(t.body)
                        .wrap()
                        .wrap_anywhere()
                        .selectable(true)
                        .selection_color(k.selection()),
                ),
        );
    } else if let Some(arg_summary) = format_tool_args_summary(name, args) {
        body = body.child(
            col().key(format!("{pane_key}-tc-{stable_id}-args"))
                .w_full()
                .px(10.0)
                .py(6.0)
                .radius(t.r_row)
                .fill(t.well)
                .border(1.0, t.hair)
                .child(
                    text(arg_summary)
                        .font(k.ty.mono)
                        .color(t.muted)
                        .wrap_anywhere()
                        .selectable(true)
                        .selection_color(k.selection()),
                ),
        );
    }

    if !result_text.is_empty() {
        if result_text.contains('\x1b') {
            body = body.child(render_ansi_well(
                format!("{pane_key}-tc-{stable_id}-ansi"),
                result_text,
                k,
                t,
            ));
        } else {
            body = body.child(render_mono_well(
                format!("{pane_key}-tc-{stable_id}-out"),
                result_text,
                k,
                t,
            ));
        }
    }

    maybe_append_load_full(
        body,
        conv_id,
        entry_id,
        result_id,
        call_clipped,
        result_clipped,
        stable_id,
        pane_key,
        k,
        t,
    )
}

#[allow(clippy::too_many_arguments)]
fn maybe_append_load_full(
    mut body: El,
    conv_id: ConversationId,
    call_entry_id: u64,
    result_entry_id: Option<u64>,
    call_clipped: bool,
    result_clipped: bool,
    stable_id: &str,
    pane_key: &str,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    if !call_clipped && !result_clipped {
        return body;
    }
    let target_id = if result_clipped {
        result_entry_id.unwrap_or(call_entry_id)
    } else {
        call_entry_id
    };
    body = body.child(
        row()
            .key(format!("{pane_key}-tc-{stable_id}-loadfull"))
            .w_full()
            .items_center()
            .gap(8.0)
            .child(
                el().key(format!("{pane_key}-tc-{stable_id}-loadfull-btn"))
                    .px(10.0)
                    .py(4.0)
                    .radius(t.r_control)
                    .fill(t.card_raised)
                    .hover_fill(k.c.hover)
                    .border(1.0, t.hair_strong)
                    .cursor(Cursor::Pointer)
                    .on_press(move |st: &mut DesktopState| {
                        st.send_command(BackendCommand::LoadFullEntry {
                            id: conv_id,
                            entry_id: target_id,
                        });
                        if call_clipped && result_clipped && result_entry_id.is_some() {
                            st.send_command(BackendCommand::LoadFullEntry {
                                id: conv_id,
                                entry_id: call_entry_id,
                            });
                        }
                    })
                    .child(text("Load everything").font(k.ty.small_medium).color(t.link)),
            ),
    );
    body
}

fn render_ask_answers_dl(key: String, answers: &[Value], k: &Kit, t: &PocketTokens) -> El {
    let mut dl = col()
        .key(key.clone())
        .w_full()
        .min_w(0.0)
        .px(12.0)
        .py(9.0)
        .gap(8.0)
        .radius(t.r_row)
        .fill(t.well)
        .border(1.0, t.hair);

    for (idx, item) in answers.iter().enumerate() {
        let header = item
            .get("header")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty());
        let question = item
            .get("question")
            .or_else(|| item.get("label"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let answer = item
            .get("answer")
            .and_then(Value::as_str)
            .unwrap_or("");

        let mut dt_row = row()
            .key(format!("{key}-dt-{idx}"))
            .w_full()
            .min_w(0.0)
            .items_center()
            .gap(6.0)
            .flex_wrap();

        if let Some(h) = header {
            dt_row = dt_row.child(
                el().px(6.0)
                    .py(1.0)
                    .radius(t.r_pill)
                    .fill(t.brand_soft)
                    .fluid()
                    .child(text(h).font(k.ty.small_medium).color(t.brand).truncate()),
            );
        }
        if !question.is_empty() {
            dt_row = dt_row.child(
                text(question)
                    .key(format!("{key}-q-{idx}"))
                    .font(k.ty.small_medium)
                    .color(t.muted)
                    .flow(),
            );
        }

        let entry_col = col()
            .key(format!("{key}-qa-{idx}"))
            .w_full()
            .min_w(0.0)
            .gap(3.0)
            .child(dt_row)
            .child(
                text(answer)
                    .font(k.ty.ui)
                    .color(t.text)
                    .wrap()
                    .wrap_anywhere()
                    .selectable(true)
                    .selection_color(k.selection()),
            );

        dl = dl.child(entry_col);
    }

    dl
}

#[allow(clippy::too_many_arguments)]
fn render_standalone_tool_result(
    s: &DesktopState,
    room: &RoomState,
    id: u64,
    call_id: &str,
    name: &str,
    body: &str,
    is_error: bool,
    details: Option<&Value>,
    clipped: bool,
    images: u32,
    pane_key: &str,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let conv_id = room.header.id;
    let stable_id = if call_id.is_empty() {
        format!("res-{id}")
    } else {
        format!("res-{call_id}")
    };
    let toggle_key = format!("{conv_id}:{stable_id}");
    let default_open = is_error;
    let is_open = default_open ^ s.app.expanded_tools.contains(&toggle_key);

    let (icon, icon_color) = tool_icon(name, t);
    let title = if name.trim().is_empty() {
        "tool result"
    } else {
        name
    };
    let (st_label, st_fg, st_bg) = if is_error {
        ("error", t.err, t.err_soft)
    } else {
        ("done", t.ok, t.ok_soft)
    };

    let toggle_press = toggle_key.clone();
    let header = row()
        .key(format!("{pane_key}-tr-{stable_id}-hdr"))
        .w_full()
        .min_w(0.0)
        .items_center()
        .gap(8.0)
        .px(10.0)
        .py(7.0)
        .cursor(Cursor::Pointer)
        .hover_fill(k.c.hover)
        .on_press(move |state: &mut DesktopState| {
            if !state.app.expanded_tools.remove(&toggle_press) {
                state.app.expanded_tools.insert(toggle_press.clone());
            }
        })
        .child(icons::svg(icon, 13.5, icon_color))
        .child(text(title).font(k.ty.ui_medium).color(t.text).truncate())
        .child(el().grow(1.0))
        .child(status_pill(
            format!("{pane_key}-tr-{stable_id}-st"),
            st_label,
            st_fg,
            st_bg,
            k,
            t,
        ))
        .child(icons::svg(
            if is_open {
                &icons::CHEVRON_DOWN
            } else {
                &icons::CHEVRON_RIGHT
            },
            12.5,
            t.faint,
        ));

    let mut card = col()
        .key(format!("{pane_key}-tr-{stable_id}"))
        .w_full()
        .min_w(0.0)
        .radius(t.r_card)
        .fill(t.card)
        .border(1.0, if is_error { t.err } else { t.hair })
        .clip_rounded(t.r_card)
        .child(header);

    if is_open && (!body.is_empty() || images > 0 || clipped) {
        let mut inner = col()
            .key(format!("{pane_key}-tr-{stable_id}-body"))
            .w_full()
            .min_w(0.0)
            .px(10.0)
            .pt(6.0)
            .pb(10.0)
            .gap(6.0)
            .border_sides([1.0, 0.0, 0.0, 0.0], t.hair);

        if images > 0
            && let Some(imgs_el) = render_entry_images(s, conv_id, id, images, "", pane_key, k, t)
        {
            inner = inner.child(imgs_el);
        }

        if let Some(diff) = details
            .and_then(|d| d.get("diff"))
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
        {
            let lines: Vec<String> = diff.lines().map(ToOwned::to_owned).collect();
            inner = inner.child(render_diff_well(
                format!("{pane_key}-tr-{stable_id}-diff"),
                &lines,
                k,
                t,
            ));
        } else if !body.is_empty() {
            if body.contains('\x1b') || name.eq_ignore_ascii_case("bash") {
                inner = inner.child(render_ansi_well(
                    format!("{pane_key}-tr-{stable_id}-ansi"),
                    body,
                    k,
                    t,
                ));
            } else {
                inner = inner.child(render_mono_well(
                    format!("{pane_key}-tr-{stable_id}-out"),
                    body,
                    k,
                    t,
                ));
            }
        }

        if clipped {
            inner = inner.child(
                el().key(format!("{pane_key}-tr-{stable_id}-loadfull"))
                    .w_fit()
                    .px(10.0)
                    .py(4.0)
                    .radius(t.r_control)
                    .fill(t.card_raised)
                    .hover_fill(k.c.hover)
                    .border(1.0, t.hair_strong)
                    .cursor(Cursor::Pointer)
                    .on_press(move |st: &mut DesktopState| {
                        st.send_command(BackendCommand::LoadFullEntry {
                            id: conv_id,
                            entry_id: id,
                        });
                    })
                    .child(text("Load everything").font(k.ty.small_medium).color(t.link)),
            );
        }

        card = card.child(inner);
    }

    card
}

// ---------------------------------------------------------------------------
// Assistant Entries, Coral `π` Avatar, Inline Footer, & TurnRecovery
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn render_assistant_entry(
    s: &DesktopState,
    room: &RoomState,
    entry: &ClientEntry,
    id: u64,
    blocks: &[ClientBlock],
    stop_reason: Option<&str>,
    error: Option<&str>,
    model: Option<&str>,
    at: Option<u64>,
    is_latest: bool,
    room_busy: bool,
    has_ask_someone: bool,
    pane_key: &str,
    metrics: TranscriptMetrics,
    k: &Kit,
    t: &PocketTokens,
) -> Option<El> {
    let mut thoughts_col = col()
        .key(format!("{pane_key}-asst-{id}-thoughts"))
        .w_full()
        .min_w(0.0)
        .gap(4.0);
    let mut has_thoughts = false;

    let mut body_col = col()
        .key(format!("{pane_key}-asst-{id}-body"))
        .grow(1.0)
        .min_w(0.0)
        .gap(metrics.block_gap);
    let mut has_reply_body = false;
    let mut quote_source = String::new();

    for (idx, block) in blocks.iter().enumerate() {
        match block {
            ClientBlock::Thinking {
                text: thought,
                redacted,
                partial,
            } => {
                if let Some(node) = render_thinking_item(
                    s,
                    room.header.id,
                    format!("asst-thought-{id}-{idx}"),
                    thought,
                    redacted.unwrap_or(false),
                    partial.unwrap_or(false),
                    pane_key,
                    k,
                    t,
                ) {
                    thoughts_col = thoughts_col.child(node);
                    has_thoughts = true;
                }
            }
            ClientBlock::Text { text: md } if !md.trim().is_empty() => {
                if quote_source.is_empty() {
                    quote_source = extract_quote_excerpt(md);
                }
                let md_el = Markdown::new(md)
                    .key(format!("{pane_key}-md-{id}-{idx}"))
                    .selectable(true)
                    .wrap_anywhere(true)
                    .windowed(md.len() > 2048)
                    .build(k);
                body_col = body_col.child(md_el);
                has_reply_body = true;
            }
            ClientBlock::Text { .. } | ClientBlock::ToolCall { .. } | ClientBlock::Unknown => {}
        }
    }

    let is_error_stop = error.is_some_and(|e| !e.trim().is_empty()) || stop_reason == Some("error");
    let is_aborted = stop_reason == Some("aborted");

    if is_error_stop {
        let err_msg = error
            .filter(|e| !e.trim().is_empty())
            .unwrap_or("The model request failed.");
        let mut err_card = col()
            .key(format!("{pane_key}-asst-{id}-err"))
            .w_full()
            .min_w(0.0)
            .px(12.0)
            .py(10.0)
            .gap(8.0)
            .radius(t.r_card)
            .fill(t.err_soft)
            .border(1.0, t.err)
            .child(
                row()
                    .key(format!("{pane_key}-asst-{id}-err-hdr"))
                    .items_center()
                    .gap(6.0)
                    .child(icons::svg(&icons::ALERT, 14.5, t.err))
                    .child(text("Model request failed").font(k.ty.ui_medium).color(t.err)),
            )
            .child(
                text(err_msg)
                    .font(k.ty.ui)
                    .color(t.text)
                    .wrap()
                    .wrap_anywhere()
                    .selectable(true)
                    .selection_color(k.selection()),
            );

        if is_latest && !room_busy {
            err_card = err_card.child(render_turn_recovery_error(
                room,
                id,
                err_msg,
                pane_key,
                k,
                t,
            ));
        }

        body_col = body_col.child(err_card);
        has_reply_body = true;
    }

    if is_aborted {
        let mut stopped_row = row()
            .key(format!("{pane_key}-asst-{id}-aborted"))
            .w_full()
            .min_w(0.0)
            .items_center()
            .gap(10.0)
            .pt(2.0)
            .child(text("Stopped.").font(k.ty.small).color(t.muted));

        if is_latest && !room_busy {
            let conv_id = room.header.id;
            stopped_row = stopped_row.child(
                row()
                    .key(format!("{pane_key}-asst-{id}-continue"))
                    .items_center()
                    .gap(5.0)
                    .px(10.0)
                    .py(4.0)
                    .radius(t.r_control)
                    .fill(t.card_raised)
                    .hover_fill(k.c.hover)
                    .press_fill(k.c.pressed)
                    .border(1.0, t.hair_strong)
                    .cursor(Cursor::Pointer)
                    .on_press(move |st: &mut DesktopState| {
                        st.dispatch(AppAction::Submit {
                            id: conv_id,
                            text: "Continue".to_string(),
                            mode: SendMode::FollowUp,
                        });
                    })
                    .child(text("Continue").font(k.ty.small_medium).color(t.text))
                    .child(icons::svg(&icons::ARROW_RIGHT, 12.0, t.text)),
            );
        }

        body_col = body_col.child(stopped_row);
        has_reply_body = true;
    }

    if !has_thoughts && !has_reply_body {
        return None;
    }

    let full_md = full_entry_markdown(entry);
    if has_reply_body {
        body_col = body_col.child(render_answer_actions(
            s,
            room,
            id,
            model,
            at,
            full_md,
            quote_source,
            has_ask_someone,
            pane_key,
            k,
            t,
        ));
    }

    let mut outer = col()
        .key(format!("{pane_key}-asst-{id}"))
        .w_full()
        .min_w(0.0)
        .gap(6.0);

    if has_thoughts {
        outer = outer.child(thoughts_col);
    }

    if has_reply_body {
        // Crisp coral `π` avatar glyph on the left margin, aligned cleanly with the first paragraph.
        let pi_avatar = el()
            .key(format!("{pane_key}-asst-{id}-pi"))
            .w(22.0)
            .pt(1.0)
            .child(
                text("π")
                    .font(TextStyle::new(15.0, 700.0).lh(22.0))
                    .color(t.brand),
            );

        outer = outer.child(
            row()
                .key(format!("{pane_key}-asst-{id}-row"))
                .w_full()
                .min_w(0.0)
                .items_start()
                .gap(8.0)
                .child(pi_avatar)
                .child(body_col),
        );
    }

    Some(outer)
}

fn find_latest_user_prompt(room: &RoomState) -> Option<(u64, String)> {
    for &eid in room.order.iter().rev() {
        if let Some(ClientEntry::User {
            id,
            text,
            from,
            ..
        }) = room.entries.get(&eid)
        {
            let trimmed = text.trim();
            if trimmed.is_empty() {
                continue;
            }
            if parse_agent_cards(trimmed, from.as_deref()).is_some() {
                continue;
            }
            return Some((*id, trimmed.to_string()));
        }
    }
    None
}

fn render_turn_recovery_error(
    room: &RoomState,
    entry_id: u64,
    error_text: &str,
    pane_key: &str,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let conv_id = room.header.id;
    let lower = error_text.to_ascii_lowercase();
    let wants_compact = lower.contains("context")
        || lower.contains("token")
        || lower.contains("too long")
        || lower.contains("overflow")
        || lower.contains("max_tokens");
    let wants_providers = lower.contains("401")
        || lower.contains("403")
        || lower.contains("auth")
        || lower.contains("key")
        || lower.contains("token expired")
        || lower.contains("unauthorized")
        || lower.contains("forbidden")
        || lower.contains("credential");

    let mut bar = row()
        .key(format!("{pane_key}-rec-{entry_id}"))
        .w_full()
        .min_w(0.0)
        .items_center()
        .gap(7.0)
        .pt(2.0)
        .flex_wrap();

    if let Some((last_uid, last_text)) = find_latest_user_prompt(room) {
        bar = bar.child(recovery_button(
            format!("{pane_key}-rec-{entry_id}-resend"),
            "Resend text only",
            k,
            t,
            move |st: &mut DesktopState| {
                st.send_command(BackendCommand::ResendEntry {
                    id: conv_id,
                    entry_id: last_uid,
                    text: Some(last_text.clone()),
                    model: None,
                    worktree: false,
                });
            },
        ));
    }

    bar = bar.child(recovery_button(
        format!("{pane_key}-rec-{entry_id}-model"),
        "Switch model…",
        k,
        t,
        move |st: &mut DesktopState| {
            st.open_overlay(Overlay::ModelPicker);
        },
    ));

    if wants_compact {
        bar = bar.child(recovery_button(
            format!("{pane_key}-rec-{entry_id}-compact"),
            "Compact context",
            k,
            t,
            move |st: &mut DesktopState| {
                st.dispatch(AppAction::Compact(conv_id));
            },
        ));
    }

    if wants_providers {
        bar = bar.child(recovery_button(
            format!("{pane_key}-rec-{entry_id}-providers"),
            "Providers…",
            k,
            t,
            move |st: &mut DesktopState| {
                st.overlay = None;
                st.app.active_modal = Some(ActiveModal::Providers);
            },
        ));
    }

    bar
}

fn recovery_button(
    key: String,
    label: &str,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    el().key(key)
        .px(10.0)
        .py(4.0)
        .radius(t.r_control)
        .fill(t.card_raised)
        .hover_fill(k.c.hover)
        .press_fill(k.c.pressed)
        .border(1.0, t.hair_strong)
        .cursor(Cursor::Pointer)
        .on_press(on_press)
        .child(text(label).font(k.ty.small_medium).color(t.text))
}

#[allow(clippy::too_many_arguments)]
fn render_answer_actions(
    s: &DesktopState,
    room: &RoomState,
    entry_id: u64,
    model: Option<&str>,
    at: Option<u64>,
    full_markdown: String,
    quote_source: String,
    has_ask_someone: bool,
    pane_key: &str,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let conv_id = room.header.id;
    let is_pinned = room.is_pinned_entry(entry_id);
    let my_uid = s.app.user.id.as_str();
    let rx_picker_key = format!("rxpick:{conv_id}:{entry_id}");
    let rx_picker_open = s.app.expanded_tools.contains(&rx_picker_key);

    let mut bar = row()
        .key(format!("{pane_key}-act-{entry_id}"))
        .w_full()
        .min_w(0.0)
        .items_center()
        .gap(5.0)
        .pt(3.0)
        .flex_wrap();

    // Timestamp (HH:MM)
    if let Some(ts) = at {
        bar = bar
            .child(
                text(format_clock_hm(ts))
                    .key(format!("{pane_key}-act-{entry_id}-ts"))
                    .font(k.ty.small)
                    .color(t.faint),
            )
            .child(el().w(1.0).h(12.0).mx(3.0).fill(t.hair));
    }

    // Existing reaction pills (sorted deterministically)
    let entry_key = entry_id.to_string();
    if let Some(by_emoji) = room.reactions.get(&entry_key) {
        let mut pairs: Vec<(&String, &Vec<String>)> = by_emoji
            .iter()
            .filter(|(_, users)| !users.is_empty())
            .collect();
        pairs.sort_by_key(|(a, _)| *a);

        for (r_idx, (emoji, users)) in pairs.into_iter().enumerate() {
            let mine = !my_uid.is_empty() && users.iter().any(|u| u == my_uid);
            let emoji_owned = emoji.clone();
            bar = bar.child(
                row()
                    .key(format!("{pane_key}-act-{entry_id}-rx-{r_idx}"))
                    .items_center()
                    .gap(4.0)
                    .px(7.0)
                    .py(2.0)
                    .radius(t.r_pill)
                    .fill(if mine { t.brand_soft } else { t.card })
                    .hover_fill(k.c.hover)
                    .border(1.0, if mine { t.brand } else { t.hair })
                    .cursor(Cursor::Pointer)
                    .on_press(move |state: &mut DesktopState| {
                        state.dispatch(AppAction::ToggleReaction {
                            id: conv_id,
                            entry_id,
                            emoji: emoji_owned.clone(),
                        });
                    })
                    .child(text(emoji.as_str()).font(k.ty.small).color(t.text))
                    .child(
                        text(users.len().to_string())
                            .font(k.ty.small_medium)
                            .color(if mine { t.brand } else { t.muted }),
                    ),
            );
        }
    }

    // Reaction picker toggle
    let rx_toggle_key = rx_picker_key.clone();
    bar = bar.child(
        action_icon_btn(
            format!("{pane_key}-act-{entry_id}-react"),
            "Add reaction",
            &icons::SMILE,
            if rx_picker_open { t.brand } else { t.muted },
            if rx_picker_open { t.brand_soft } else { Color::TRANSPARENT },
            k,
            t,
        )
        .on_press(move |state: &mut DesktopState| {
            if !state.app.expanded_tools.remove(&rx_toggle_key) {
                state.app.expanded_tools.insert(rx_toggle_key.clone());
            }
        }),
    );

    // Inline quick reaction bar when reaction picker is toggled open
    if rx_picker_open {
        let defaults: Vec<String> = if s.app.server_meta.reactions.is_empty() {
            vec![
                "👍".into(),
                "❤️".into(),
                "🔥".into(),
                "👀".into(),
                "🎉".into(),
            ]
        } else {
            s.app.server_meta.reactions.iter().take(6).cloned().collect()
        };
        let mut picker_row = row()
            .key(format!("{pane_key}-act-{entry_id}-rxbar"))
            .items_center()
            .gap(2.0)
            .px(4.0)
            .py(2.0)
            .radius(t.r_pill)
            .fill(t.card)
            .border(1.0, t.hair_strong);
        for (p_idx, emoji) in defaults.into_iter().enumerate() {
            let emoji_owned = emoji.clone();
            let close_key = rx_picker_key.clone();
            picker_row = picker_row.child(
                el().key(format!("{pane_key}-act-{entry_id}-rxopt-{p_idx}"))
                    .px(5.0)
                    .py(1.0)
                    .radius(t.r_pill)
                    .hover_fill(k.c.hover)
                    .cursor(Cursor::Pointer)
                    .on_press(move |state: &mut DesktopState| {
                        state.app.expanded_tools.remove(&close_key);
                        state.dispatch(AppAction::ToggleReaction {
                            id: conv_id,
                            entry_id,
                            emoji: emoji_owned.clone(),
                        });
                    })
                    .child(text(emoji).font(k.ty.small).color(t.text)),
            );
        }
        bar = bar.child(picker_row);
    }

    // Discuss button: quotes reply into People side-chat & opens People inspector
    let discuss_quote = if quote_source.is_empty() {
        format!("Entry #{entry_id}")
    } else {
        quote_source.clone()
    };
    bar = bar.child(
        action_icon_btn(
            format!("{pane_key}-act-{entry_id}-discuss"),
            "Discuss in People side chat",
            &icons::CHAT,
            t.muted,
            Color::TRANSPARENT,
            k,
            t,
        )
        .on_press(move |state: &mut DesktopState| {
            state.app.quoted_entry = Some((entry_id, discuss_quote.clone()));
            state.app.people_tab = PeopleTab::Chat;
            if state.app.inspector != InspectorTab::People {
                state.open_inspector(InspectorTab::People);
            }
        }),
    );

    // Pin button
    let pin_btn = if is_pinned {
        action_chip_icon(
            format!("{pane_key}-act-{entry_id}-pin"),
            "Unpin message",
            &icons::PIN,
            "Pinned",
            t.brand,
            t.brand_soft,
            k,
            t,
        )
    } else {
        action_icon_btn(
            format!("{pane_key}-act-{entry_id}-pin"),
            "Pin message",
            &icons::PIN,
            t.muted,
            Color::TRANSPARENT,
            k,
            t,
        )
    };
    bar = bar.child(pin_btn.on_press(move |state: &mut DesktopState| {
        state.dispatch(AppAction::TogglePin {
            id: conv_id,
            entry_id,
        });
    }));

    bar = bar.child(el().w(1.0).h(12.0).mx(3.0).fill(t.hair));

    // Copy button: copies FULL untruncated markdown (`full_entry_markdown`)!
    if !full_markdown.is_empty() {
        let copy_payload = full_markdown.clone();
        bar = bar.child(
            action_chip_icon(
                format!("{pane_key}-act-{entry_id}-copy"),
                "Copy reply as Markdown",
                &icons::COPY,
                "Copy",
                t.muted,
                Color::TRANSPARENT,
                k,
                t,
            )
            .on_press(move |state: &mut DesktopState, tx: &mut Tx| {
                tx.copy(copy_payload.clone());
                state.app.push_notice("info", "Copied reply");
            }),
        );
    }

    // Ask someone button (when ask-someone / pocket-ask-someone extension is enabled)
    if has_ask_someone && !full_markdown.is_empty() {
        let first_80 = truncate_chars(
            &full_markdown
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .collect::<Vec<_>>()
                .join(" "),
            80,
        );
        let prompt = format!(
            "Use ask_someone to write a question for someone who has not seen this chat, about your answer that starts \"{first_80}\". Give them the background they need to answer."
        );
        bar = bar.child(
            action_chip_icon(
                format!("{pane_key}-act-{entry_id}-ask-someone"),
                "Draft an Ask Someone question about this reply",
                &icons::HELP,
                "Ask someone",
                t.muted,
                Color::TRANSPARENT,
                k,
                t,
            )
            .on_press(move |state: &mut DesktopState| {
                state.composer_edit.replace_text(&prompt);
                state.app.set_active_draft(prompt.clone());
                state
                    .app
                    .push_notice("info", "Drafted ask_someone prompt in composer");
            }),
        );
    }

    // More button -> opens Overlay::MessageActions { entry_id }
    bar = bar.child(
        action_chip_icon(
            format!("{pane_key}-act-{entry_id}-more"),
            "More message actions",
            &icons::MORE,
            "More",
            t.muted,
            Color::TRANSPARENT,
            k,
            t,
        )
        .on_press(move |state: &mut DesktopState| {
            state.open_overlay(Overlay::MessageActions { entry_id });
        }),
    );

    if let Some(m) = model.filter(|m| !m.trim().is_empty()) {
        bar = bar.child(el().grow(1.0)).child(
            text(m)
                .key(format!("{pane_key}-act-{entry_id}-model"))
                .font(k.ty.small)
                .color(t.faint)
                .truncate(),
        );
    }

    bar
}

fn action_icon_btn(
    key: String,
    tooltip: &'static str,
    glyph: &'static rune::Icon,
    fg: Color,
    bg: Color,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    row()
        .key(key)
        .role("button")
        .label(tooltip)
        .help(tooltip)
        .h(24.0)
        .px(6.0)
        .center()
        .radius(6.0)
        .fill(bg)
        .hover_fill(t.card_raised)
        .press_fill(k.c.pressed)
        .cursor(Cursor::Pointer)
        .hit()
        .child(icons::svg(glyph, 13.5, fg))
}

#[allow(clippy::too_many_arguments)]
fn action_chip_icon(
    key: String,
    tooltip: &'static str,
    glyph: &'static rune::Icon,
    label: &str,
    fg: Color,
    bg: Color,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    row()
        .key(key)
        .role("button")
        .label(tooltip)
        .help(tooltip)
        .h(24.0)
        .px(6.0)
        .items_center()
        .gap(4.5)
        .radius(6.0)
        .fill(bg)
        .hover_fill(t.card_raised)
        .press_fill(k.c.pressed)
        .cursor(Cursor::Pointer)
        .hit()
        .child(icons::svg(glyph, 13.5, fg))
        .child(text(label).font(k.ty.small_medium).color(fg))
}

// ---------------------------------------------------------------------------
// Shell, Command & Divider Entries
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn render_shell_entry(
    id: u64,
    command: &str,
    output: &str,
    status: &str,
    code: Option<i32>,
    truncated: bool,
    pane_key: &str,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let (badge_text, badge_fg, badge_bg) = match code {
        Some(0) => ("exit 0".to_string(), t.ok, t.ok_soft),
        Some(c) => (format!("exit {c}"), t.err, t.err_soft),
        None => {
            let st = status.trim();
            if st.eq_ignore_ascii_case("ok") || st.eq_ignore_ascii_case("done") {
                (st.to_string(), t.ok, t.ok_soft)
            } else if st.eq_ignore_ascii_case("error") || st.eq_ignore_ascii_case("failed") {
                (st.to_string(), t.err, t.err_soft)
            } else if st.eq_ignore_ascii_case("running") {
                ("running".to_string(), t.brand, t.brand_soft)
            } else if !st.is_empty() {
                (st.to_string(), t.muted, t.well)
            } else {
                ("shell".to_string(), t.muted, t.well)
            }
        }
    };

    let header = row()
        .key(format!("{pane_key}-sh-{id}-hdr"))
        .w_full()
        .min_w(0.0)
        .items_center()
        .gap(8.0)
        .px(12.0)
        .py(8.0)
        .fill(t.card)
        .child(icons::svg(&icons::TERMINAL, 13.5, t.brand))
        .child(
            text(command)
                .font(k.ty.mono)
                .color(t.text)
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .truncate(),
        )
        .child(status_pill(
            format!("{pane_key}-sh-{id}-code"),
            &badge_text,
            badge_fg,
            badge_bg,
            k,
            t,
        ));

    let mut card = col()
        .key(format!("{pane_key}-sh-{id}"))
        .w_full()
        .min_w(0.0)
        .radius(t.r_card)
        .fill(t.card)
        .border(
            1.0,
            if code.is_some_and(|c| c != 0) {
                mix(t.hair, t.err, 0.45)
            } else {
                t.hair
            },
        )
        .clip_rounded(t.r_card)
        .child(header);

    if !output.is_empty() {
        card = card.child(
            col()
                .key(format!("{pane_key}-sh-{id}-body"))
                .w_full()
                .min_w(0.0)
                .px(10.0)
                .pb(10.0)
                .pt(2.0)
                .gap(6.0)
                .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
                .child(render_ansi_well(
                    format!("{pane_key}-sh-{id}-ansi"),
                    output,
                    k,
                    t,
                )),
        );
    }

    if truncated {
        card = card.child(
            el().key(format!("{pane_key}-sh-{id}-trunc"))
                .px(12.0)
                .pb(8.0)
                .child(
                    text("Output truncated by server")
                        .font(k.ty.small)
                        .color(t.faint),
                ),
        );
    }

    card
}

fn render_static_divider(
    key: String,
    icon: &'static rune::Icon,
    title: &str,
    accent: Color,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let pill = row()
        .key(format!("{key}-pill"))
        .items_center()
        .gap(6.0)
        .px(11.0)
        .py(4.0)
        .radius(t.r_pill)
        .fill(t.card)
        .border(1.0, t.hair)
        .fluid()
        .child(icons::svg(icon, 12.5, accent))
        .child(text(title).font(k.ty.small_medium).color(t.muted).truncate());

    row()
        .key(key)
        .w_full()
        .items_center()
        .gap(10.0)
        .child(el().grow(1.0).h(1.0).fill(t.hair))
        .child(pill)
        .child(el().grow(1.0).h(1.0).fill(t.hair))
}

#[allow(clippy::too_many_arguments)]
fn render_divider_card(
    s: &DesktopState,
    id: u64,
    icon: &'static rune::Icon,
    title: &str,
    summary: &str,
    accent: Color,
    pane_key: &str,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let trimmed = summary.trim();
    let single_line = !trimmed.is_empty() && !trimmed.contains('\n') && trimmed.len() <= 72;
    let has_expandable = !trimmed.is_empty() && !single_line;
    let toggle_key = format!("div-{id}");
    let expanded = has_expandable && s.app.expanded_tools.contains(&toggle_key);

    let mut pill = row()
        .key(format!("{pane_key}-div-{id}-pill"))
        .items_center()
        .gap(6.0)
        .px(11.0)
        .py(4.0)
        .radius(t.r_pill)
        .fill(t.card)
        .border(1.0, t.hair)
        .fluid()
        .child(icons::svg(icon, 12.5, accent))
        .child(text(title).font(k.ty.small_medium).color(t.muted).truncate());

    if single_line {
        pill = pill.child(text("·").font(k.ty.small).color(t.faint)).child(
            text(trimmed)
                .font(k.ty.small)
                .color(t.faint)
                .truncate(),
        );
    } else if has_expandable {
        let tk = toggle_key.clone();
        pill = pill
            .hover_fill(t.card_raised)
            .cursor(Cursor::Pointer)
            .on_press(move |st: &mut DesktopState| {
                if !st.app.expanded_tools.remove(&tk) {
                    st.app.expanded_tools.insert(tk.clone());
                }
            })
            .child(text("·").font(k.ty.small).color(t.faint))
            .child(
                row()
                    .items_center()
                    .gap(3.0)
                    .child(
                        text(if expanded { "Hide summary" } else { "Show summary" })
                            .font(k.ty.small)
                            .color(t.link),
                    )
                    .child(icons::svg(
                        if expanded {
                            &icons::CHEVRON_DOWN
                        } else {
                            &icons::CHEVRON_RIGHT
                        },
                        11.5,
                        t.link,
                    )),
            );
    }

    let line = row()
        .key(format!("{pane_key}-div-{id}-row"))
        .w_full()
        .items_center()
        .gap(10.0)
        .child(el().grow(1.0).h(1.0).fill(t.hair))
        .child(pill)
        .child(el().grow(1.0).h(1.0).fill(t.hair));

    let mut wrapper = col()
        .key(format!("{pane_key}-div-{id}"))
        .w_full()
        .min_w(0.0)
        .gap(8.0)
        .child(line);

    if expanded {
        let cleaned = trimmed.replace("<summary>", "").replace("</summary>", "");
        wrapper = wrapper.child(
            col()
                .key(format!("{pane_key}-div-{id}-summary"))
                .w_full()
                .min_w(0.0)
                .px(14.0)
                .py(12.0)
                .radius(t.r_card)
                .fill(t.card)
                .border(1.0, t.hair)
                .child(
                    Markdown::new(cleaned.trim())
                        .key(format!("{pane_key}-div-{id}-md"))
                        .selectable(true)
                        .wrap_anywhere(true)
                        .windowed(cleaned.len() > 2048)
                        .build(k),
                ),
        );
    }

    wrapper
}

// ---------------------------------------------------------------------------
// Live Streaming Section
// ---------------------------------------------------------------------------

fn render_live_section(
    s: &DesktopState,
    room: &RoomState,
    pane_key: &str,
    metrics: TranscriptMetrics,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let mut section = col()
        .key(format!("{pane_key}-live-sec"))
        .w_full()
        .min_w(0.0)
        .gap(metrics.block_gap);

    let mut paired_calls: HashSet<&str> = HashSet::new();
    for entry in room.entries.values() {
        if let ClientEntry::Assistant { blocks, .. } = entry {
            for b in blocks {
                if let ClientBlock::ToolCall { id, .. } = b
                    && !id.is_empty()
                {
                    paired_calls.insert(id.as_str());
                }
            }
        }
    }

    for (idx, block) in room.live_blocks.iter().enumerate() {
        match block {
            ClientBlock::Thinking {
                text: thought,
                redacted,
                partial,
            } => {
                if let Some(node) = render_thinking_item(
                    s,
                    room.header.id,
                    format!("live-thought-{idx}"),
                    thought,
                    redacted.unwrap_or(false),
                    partial.unwrap_or(true),
                    pane_key,
                    k,
                    t,
                ) {
                    section = section.child(node);
                }
            }
            ClientBlock::Text { text: txt } if !txt.trim().is_empty() => {
                let md = Markdown::new(txt)
                    .streaming(true)
                    .key(format!("{pane_key}-live-{idx}"))
                    .selectable(true)
                    .wrap_anywhere(true)
                    .build(k);
                let pi_avatar = el()
                    .key(format!("{pane_key}-live-{idx}-pi"))
                    .w(22.0)
                    .pt(1.0)
                    .child(
                        text("π")
                            .font(TextStyle::new(15.0, 700.0).lh(22.0))
                            .color(t.brand),
                    );
                section = section.child(
                    row()
                        .key(format!("{pane_key}-live-{idx}-row"))
                        .w_full()
                        .min_w(0.0)
                        .items_start()
                        .gap(8.0)
                        .child(pi_avatar)
                        .child(col().grow(1.0).min_w(0.0).child(md)),
                );
            }
            ClientBlock::ToolCall {
                id, name, args, ..
            } => {
                let already_in_slots = room.live.tools.iter().any(|slot| slot.call_id == *id);
                if !already_in_slots {
                    let (icon, icon_color) = tool_icon(name, t);
                    let display_name = friendly_tool_label(name, args);
                    let subj = extract_tool_subject(name, args);
                    section = section.child(
                        row()
                            .key(format!("{pane_key}-live-tc-{idx}"))
                            .w_full()
                            .min_w(0.0)
                            .items_center()
                            .gap(8.0)
                            .px(10.0)
                            .py(7.0)
                            .radius(t.r_card)
                            .fill(t.card)
                            .border(1.0, mix(t.hair, t.brand, 0.4))
                            .child(icons::svg(icon, 13.5, icon_color))
                            .child(text(display_name).font(k.ty.ui_medium).color(t.text).truncate())
                            .child(
                                text(subj)
                                    .font(k.ty.mono)
                                    .color(t.muted)
                                    .grow(1.0)
                                    .shrink()
                                    .min_w(0.0)
                                    .truncate(),
                            )
                            .child(status_pill(
                                format!("{pane_key}-live-tc-{idx}-st"),
                                "preparing",
                                t.brand,
                                t.brand_soft,
                                k,
                                t,
                            )),
                    );
                }
            }
            ClientBlock::Text { .. } | ClientBlock::Unknown => {}
        }
    }

    for (idx, slot) in room.live.tools.iter().enumerate() {
        if !slot.call_id.is_empty() && paired_calls.contains(slot.call_id.as_str()) {
            continue;
        }
        section = section.child(render_live_tool_slot(slot, idx, pane_key, k, t));
    }

    section = section.child(render_live_line(s, room, pane_key, k, t));
    section
}

fn render_live_tool_slot(
    slot: &ClientToolSlot,
    idx: usize,
    pane_key: &str,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let slot_id = if slot.call_id.is_empty() {
        format!("slot-{idx}")
    } else {
        slot.call_id.clone()
    };
    let (icon, icon_color) = tool_icon(&slot.name, t);
    let (st_label, st_fg, st_bg, border_tint) =
        if slot.status.eq_ignore_ascii_case("waiting_approval") {
            ("approval", t.warn, t.warn_soft, t.warn)
        } else if slot.status.eq_ignore_ascii_case("error")
            || slot.status.eq_ignore_ascii_case("failed")
        {
            ("error", t.err, t.err_soft, t.err)
        } else if slot.status.eq_ignore_ascii_case("done") {
            ("done", t.ok, t.ok_soft, t.ok)
        } else {
            ("running", t.brand, t.brand_soft, t.brand)
        };

    let header = row()
        .key(format!("{pane_key}-lt-{slot_id}-hdr"))
        .w_full()
        .min_w(0.0)
        .items_center()
        .gap(8.0)
        .px(10.0)
        .py(7.0)
        .child(icons::svg(icon, 13.5, icon_color))
        .child(text(slot.name.as_str()).font(k.ty.ui_medium).color(t.text).truncate())
        .child(el().grow(1.0))
        .child(status_pill(
            format!("{pane_key}-lt-{slot_id}-st"),
            st_label,
            st_fg,
            st_bg,
            k,
            t,
        ));

    let mut card = col()
        .key(format!("{pane_key}-lt-{slot_id}"))
        .w_full()
        .min_w(0.0)
        .radius(t.r_card)
        .fill(t.card)
        .border(1.0, mix(t.hair, border_tint, 0.45))
        .clip_rounded(t.r_card)
        .child(header);

    if let Some(output) = slot.output.as_deref().filter(|o| !o.trim().is_empty()) {
        card = card.child(
            col()
                .key(format!("{pane_key}-lt-{slot_id}-body"))
                .w_full()
                .min_w(0.0)
                .px(10.0)
                .pt(2.0)
                .pb(10.0)
                .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
                .child(render_ansi_well(
                    format!("{pane_key}-lt-{slot_id}-ansi"),
                    output,
                    k,
                    t,
                )),
        );
    }

    card
}

fn render_live_line(
    _s: &DesktopState,
    room: &RoomState,
    pane_key: &str,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let conv_id = room.header.id;

    let is_thinking_tail = matches!(
        room.live_blocks.last(),
        Some(ClientBlock::Thinking { partial, .. }) if partial.unwrap_or(true)
    );

    let (dot_color, status_text): (Color, String) = if !room.approvals.is_empty() {
        (t.warn, "Waiting for approval".to_string())
    } else if let Some(limit) = &room.live.limit {
        let detail = if !limit.reason.trim().is_empty() {
            format!("Rate limited · {}", truncate_chars(&limit.reason, 48))
        } else if !limit.provider.trim().is_empty() {
            format!("Rate limited ({})", limit.provider)
        } else {
            "Rate limited".to_string()
        };
        (t.warn, detail)
    } else if !room.live.compactions.is_empty() {
        (t.spark, "Compacting…".to_string())
    } else if room
        .live
        .generation
        .as_ref()
        .and_then(|g| g.retry.as_ref())
        .is_some()
    {
        (t.warn, "Retrying…".to_string())
    } else if is_thinking_tail {
        (t.brand, "Thinking…".to_string())
    } else if !room.live.tools.is_empty() {
        let running_names: Vec<&str> = room
            .live
            .tools
            .iter()
            .map(|tl| tl.name.as_str())
            .filter(|n| !n.is_empty())
            .take(2)
            .collect();
        if running_names.is_empty() {
            (t.brand, "Working…".to_string())
        } else {
            (t.brand, format!("Running {}…", running_names.join(", ")))
        }
    } else {
        (t.brand, "Working…".to_string())
    };

    let mut pill = row()
        .key(format!("{pane_key}-liveline"))
        .w_full()
        .min_w(0.0)
        .items_center()
        .gap(9.0)
        .px(12.0)
        .py(7.0)
        .radius(t.r_card)
        .fill(t.card)
        .border(1.0, mix(t.hair, dot_color, 0.32))
        .child(
            el().key(format!("{pane_key}-liveline-dot"))
                .size(8.0, 8.0)
                .radius(t.r_pill)
                .fill(dot_color),
        )
        .child(text(status_text).font(k.ty.ui_medium).color(t.text).truncate());

    if let Some(tps) = room.stats.tokens_per_sec.filter(|v| *v > 0.0) {
        pill = pill.child(
            text(format!("{tps:.0} tok/s"))
                .font(k.ty.small)
                .color(t.faint),
        );
    }

    pill = pill.child(el().grow(1.0)).child(
        row()
            .key(format!("{pane_key}-liveline-stop"))
            .items_center()
            .gap(5.0)
            .px(9.0)
            .py(4.0)
            .radius(t.r_control)
            .fill(t.err_soft)
            .hover_fill(mix(t.err_soft, t.err, 0.22))
            .border(1.0, mix(t.hair, t.err, 0.5))
            .cursor(Cursor::Pointer)
            .on_press(move |state: &mut DesktopState| {
                state.dispatch(AppAction::Abort(conv_id));
            })
            .child(icons::svg(&icons::STOP, 11.5, t.err))
            .child(text("Stop").font(k.ty.small_medium).color(t.err)),
    );

    pill
}

// ---------------------------------------------------------------------------
// AskCard Interactive Multi-Question Forms & Lancet Guard Approval Cards
// ---------------------------------------------------------------------------

fn render_approval_card(
    s: &DesktopState,
    approval: &ApprovalRequest,
    pane_key: &str,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    if let Some(form) = approval.parsed_form() {
        return render_ask_card(s, approval, &form, pane_key, k, t);
    }

    let aid = approval.id.as_str();
    let tool_label = if approval.tool.trim().is_empty() {
        "tool"
    } else {
        approval.tool.as_str()
    };

    let code_subject = approval
        .command
        .as_deref()
        .filter(|c| !c.trim().is_empty())
        .unwrap_or(approval.subject.as_str());

    let own_call = s.app.server_meta.approval_rule.as_deref() == Some("others")
        && s.app.user.role != "owner"
        && !s.app.user.id.is_empty()
        && approval.requested_by.as_deref() == Some(s.app.user.id.as_str());

    let mut header = row()
        .key(format!("{pane_key}-appr-{aid}-hdr"))
        .w_full()
        .min_w(0.0)
        .items_center()
        .gap(8.0)
        .child(icons::svg(&icons::SHIELD, 15.0, t.warn))
        .child(
            text(format!("Approval required · {tool_label}"))
                .font(k.ty.ui_medium)
                .color(t.warn)
                .truncate(),
        )
        .child(el().grow(1.0));

    if let Some(by) = approval
        .requested_by
        .as_deref()
        .filter(|b| !b.trim().is_empty())
    {
        header = header.child(
            el().key(format!("{pane_key}-appr-{aid}-by"))
                .px(7.0)
                .py(2.0)
                .radius(t.r_pill)
                .fill(t.well)
                .border(1.0, t.hair)
                .fluid()
                .child(text(by).font(k.ty.small).color(t.muted).truncate()),
        );
    }

    let mut card = col()
        .key(format!("{pane_key}-appr-{aid}"))
        .w_full()
        .min_w(0.0)
        .padding(14.0)
        .gap(10.0)
        .radius(t.r_window)
        .fill(t.warn_soft)
        .border(1.5, t.warn)
        .child(header);

    if !approval.reason.trim().is_empty() {
        card = card.child(
            text(approval.reason.as_str())
                .font(k.ty.ui)
                .color(t.text)
                .wrap()
                .wrap_anywhere()
                .selectable(true)
                .selection_color(k.selection()),
        );
    }

    if !code_subject.trim().is_empty() {
        let prefix = if tool_label.eq_ignore_ascii_case("bash")
            || tool_label.eq_ignore_ascii_case("shell")
            || approval.command.is_some()
        {
            "$ "
        } else {
            ""
        };
        card = card.child(
            col().key(format!("{pane_key}-appr-{aid}-code"))
                .w_full()
                .px(10.0)
                .py(8.0)
                .radius(t.r_row)
                .fill(t.well)
                .border(1.0, t.hair_strong)
                .child(
                    text(format!("{prefix}{code_subject}"))
                        .font(k.ty.mono)
                        .color(t.text)
                        .wrap_anywhere()
                        .selectable(true)
                        .selection_color(k.selection()),
                ),
        );
    }

    if own_call {
        card = card.child(
            text("Approval rule requires another member to approve your own tool call.")
                .font(k.ty.small)
                .color(t.muted)
                .wrap(),
        );
    }

    let deny_id = approval.id.clone();
    let allow_id = approval.id.clone();

    let deny_btn = el()
        .key(format!("{pane_key}-appr-{aid}-deny"))
        .px(13.0)
        .py(6.0)
        .radius(t.r_control)
        .fill(t.card_raised)
        .hover_fill(t.err_soft)
        .press_fill(k.c.pressed)
        .border(1.0, t.hair_strong)
        .cursor(Cursor::Pointer)
        .on_press(move |state: &mut DesktopState| {
            respond_approval_with_values(state, deny_id.clone(), false, None);
        })
        .child(text("Deny").font(k.ty.ui_medium).color(t.err));

    let mut allow_btn = el()
        .key(format!("{pane_key}-appr-{aid}-allow"))
        .px(15.0)
        .py(6.0)
        .radius(t.r_control)
        .fill(if own_call {
            t.card_raised.alpha(0.55)
        } else {
            t.brand
        })
        .child(text("Allow").font(k.ty.ui_medium).color(if own_call {
            t.faint
        } else {
            t.brand_ink
        }));

    if !own_call {
        let brand_hover = if t.is_light {
            mix(t.brand, t.text, 0.12)
        } else {
            mix(t.brand, t.text, 0.10)
        };
        let brand_press = if t.is_light {
            mix(t.brand, t.text, 0.22)
        } else {
            mix(t.brand, t.desk, 0.14)
        };
        allow_btn = allow_btn
            .hover_fill(brand_hover)
            .press_fill(brand_press)
            .cursor(Cursor::Pointer)
            .on_press(move |state: &mut DesktopState| {
                respond_approval_with_values(state, allow_id.clone(), true, None);
            });
    }

    card.child(
        row()
            .key(format!("{pane_key}-appr-{aid}-actions"))
            .w_full()
            .justify_end()
            .items_center()
            .gap(8.0)
            .child(deny_btn)
            .child(allow_btn),
    )
}

fn respond_approval_with_values(
    state: &mut DesktopState,
    id: String,
    allow: bool,
    values: Option<HashMap<String, String>>,
) {
    state.ask_drafts.remove(&id);
    state.ask_other_drafts.remove(&id);
    let prefix_other = format!("ask-other:{id}:");
    let prefix_plain = format!("ask-plain:{id}:");
    state
        .surface_text_edits
        .retain(|k, _| !k.starts_with(&prefix_other) && !k.starts_with(&prefix_plain));

    for room in state.app.rooms.values_mut() {
        room.approvals.retain(|a| a.id != id);
    }
    for sess in &mut state.app.sessions {
        if sess.approval.as_ref().is_some_and(|a| a.id == id) {
            sess.approval = None;
            sess.waiting = false;
        }
    }

    let notice = if values.is_some() {
        if allow { "Answer submitted" } else { "Question declined" }
    } else if allow {
        "Approval allowed"
    } else {
        "Approval denied"
    };
    state.app.push_notice("info", notice);
    state.send_command(BackendCommand::RespondApprovalWithValues { id, allow, values });
}

fn collect_ask_values(s: &DesktopState, approval_id: &str, form: &AskForm) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let drafts = s.ask_drafts.get(approval_id);
    let others = s.ask_other_drafts.get(approval_id);

    for field in &form.fields {
        let has_choices = field.choices.as_ref().is_some_and(|c| !c.is_empty());
        let val = if has_choices {
            let other_val = others
                .and_then(|m| m.get(&field.name))
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty());
            other_val.unwrap_or_else(|| {
                drafts
                    .and_then(|m| m.get(&field.name))
                    .cloned()
                    .unwrap_or_default()
            })
        } else {
            drafts
                .and_then(|m| m.get(&field.name))
                .cloned()
                .unwrap_or_default()
        };
        out.insert(field.name.clone(), val);
    }
    out
}

fn render_ask_card(
    s: &DesktopState,
    approval: &ApprovalRequest,
    form: &AskForm,
    pane_key: &str,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let aid = approval.id.as_str();
    let owner_id = s
        .app
        .users
        .iter()
        .find(|u| u.role == "owner")
        .map(|u| u.id.as_str());
    let target_uid = approval.requested_by.as_deref().or(owner_id);
    let mine = s.app.user.id.is_empty()
        || target_uid.is_none()
        || target_uid == Some(s.app.user.id.as_str());

    let who = approval
        .requested_by
        .as_deref()
        .and_then(|uid| s.app.users.iter().find(|u| u.id == uid).map(|u| u.name.as_str()))
        .unwrap_or("the person Pi works for");

    let collected = collect_ask_values(s, aid, form);
    let ready = !form.fields.is_empty()
        && form
            .fields
            .iter()
            .all(|f| collected.get(&f.name).is_some_and(|v| !v.trim().is_empty()));
    let has_plain_field = form
        .fields
        .iter()
        .any(|f| f.choices.as_ref().is_none_or(Vec::is_empty));

    let title_str = if form.title.trim().is_empty() {
        "Question from Pi"
    } else {
        form.title.as_str()
    };

    let mut header_col = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(3.0)
        .child(text(title_str).font(k.ty.body_medium).color(t.text).wrap());

    if let Some(ref intro) = form.text
        && !intro.trim().is_empty()
    {
        header_col = header_col.child(
            text(intro.as_str())
                .font(k.ty.ui)
                .color(t.muted)
                .wrap()
                .wrap_anywhere(),
        );
    }

    let header = row()
        .key(format!("{pane_key}-ask-{aid}-hdr"))
        .w_full()
        .min_w(0.0)
        .items_start()
        .gap(10.0)
        .child(
            row()
                .size(26.0, 26.0)
                .center()
                .radius(t.r_control)
                .fill(t.brand_soft)
                .child(icons::svg(&icons::HELP, 14.5, t.brand)),
        )
        .child(header_col);

    let mut card = col()
        .key(format!("{pane_key}-ask-{aid}"))
        .w_full()
        .min_w(0.0)
        .padding(16.0)
        .gap(12.0)
        .radius(t.r_window)
        .fill(t.card)
        .border(1.5, t.brand.alpha(0.65))
        .child(header);

    if mine {
        for (f_idx, field) in form.fields.iter().enumerate() {
            card = card.child(render_ask_field(s, aid, f_idx, field, pane_key, k, t));
        }

        if has_plain_field {
            card = card.child(
                col().w_full().min_w(0.0).child(
                    text("What you type goes to the page or tool that asked. Pi does not see it.")
                        .font(k.ty.small)
                        .color(t.faint)
                        .wrap(),
                ),
            );
        }
    } else {
        card = card.child(
            col().w_full().min_w(0.0).child(
                text(format!("Waiting for {who} to answer."))
                    .font(k.ty.small)
                    .color(t.muted)
                    .wrap(),
            ),
        );
    }

    let decline_id = approval.id.clone();
    let decline_btn = el()
        .key(format!("{pane_key}-ask-{aid}-decline"))
        .px(13.0)
        .py(6.0)
        .radius(t.r_control)
        .fill(t.card_raised)
        .hover_fill(t.err_soft)
        .press_fill(k.c.pressed)
        .border(1.0, t.hair_strong)
        .cursor(Cursor::Pointer)
        .on_press(move |st: &mut DesktopState| {
            respond_approval_with_values(st, decline_id.clone(), false, None);
        })
        .child(text("Decline").font(k.ty.ui_medium).color(t.err));

    let mut actions = row()
        .key(format!("{pane_key}-ask-{aid}-actions"))
        .w_full()
        .justify_end()
        .items_center()
        .gap(8.0)
        .child(decline_btn);

    if mine {
        let submit_label = if form.submit.trim().is_empty() {
            "Submit"
        } else {
            form.submit.as_str()
        };
        let submit_id = approval.id.clone();
        let submit_values = collected;

        let mut submit_btn = el()
            .key(format!("{pane_key}-ask-{aid}-submit"))
            .px(16.0)
            .py(6.0)
            .radius(t.r_control)
            .fill(if ready {
                t.brand
            } else {
                t.card_raised.alpha(0.55)
            })
            .border(1.0, if ready { t.brand } else { t.hair })
            .child(text(submit_label).font(k.ty.ui_medium).color(if ready {
                t.brand_ink
            } else {
                t.faint
            }));

        if ready {
            let brand_hover = if t.is_light {
                mix(t.brand, t.text, 0.12)
            } else {
                mix(t.brand, t.text, 0.10)
            };
            let brand_press = if t.is_light {
                mix(t.brand, t.text, 0.22)
            } else {
                mix(t.brand, t.desk, 0.14)
            };
            submit_btn = submit_btn
                .hover_fill(brand_hover)
                .press_fill(brand_press)
                .cursor(Cursor::Pointer)
                .on_press(move |st: &mut DesktopState| {
                    respond_approval_with_values(
                        st,
                        submit_id.clone(),
                        true,
                        Some(submit_values.clone()),
                    );
                });
        }

        actions = actions.child(submit_btn);
    }

    card.child(actions)
}

#[allow(clippy::too_many_arguments)]
fn render_ask_field(
    s: &DesktopState,
    approval_id: &str,
    field_idx: usize,
    field: &AskField,
    pane_key: &str,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let mut field_col = col()
        .key(format!("{pane_key}-ask-{approval_id}-f-{field_idx}"))
        .w_full()
        .min_w(0.0)
        .gap(7.0);

    // Optional header badge + question label
    let mut label_row = row()
        .w_full()
        .min_w(0.0)
        .items_center()
        .gap(7.0)
        .flex_wrap();

    if let Some(ref hdr) = field.header
        && !hdr.trim().is_empty()
    {
        label_row = label_row.child(
            el().px(7.0)
                .py(2.0)
                .radius(t.r_pill)
                .fill(t.brand_soft)
                .fluid()
                .child(text(hdr.as_str()).font(k.ty.small_medium).color(t.brand).truncate()),
        );
    }

    if !field.label.trim().is_empty() {
        label_row = label_row.child(
            col().grow(1.0).min_w(0.0).child(
                text(field.label.as_str())
                    .font(k.ty.ui_medium)
                    .color(t.text)
                    .wrap()
                    .wrap_anywhere(),
            ),
        );
    }

    if field.multiple {
        label_row = label_row.child(
            text("Choose one or more")
                .font(k.ty.small)
                .color(t.faint),
        );
    }

    field_col = field_col.child(label_row);

    if let Some(ref choices) = field.choices
        && !choices.is_empty()
    {
        let current_draft = s
            .ask_drafts
            .get(approval_id)
            .and_then(|m| m.get(&field.name))
            .map(String::as_str)
            .unwrap_or("");
        let selected_labels: HashSet<&str> = current_draft
            .lines()
            .filter(|l| !l.is_empty())
            .collect();
        let all_choice_labels: Vec<String> = choices.iter().map(|c| c.label.clone()).collect();

        let mut choices_col = col()
            .key(format!("{pane_key}-ask-{approval_id}-f-{field_idx}-ch"))
            .w_full()
            .min_w(0.0)
            .gap(6.0);

        for (c_idx, choice) in choices.iter().enumerate() {
            let is_selected = selected_labels.contains(choice.label.as_str());
            let aid_owned = approval_id.to_string();
            let fname_owned = field.name.clone();
            let label_owned = choice.label.clone();
            let ordered_labels = all_choice_labels.clone();
            let multiple = field.multiple;
            let other_edit_key = format!("ask-other:{approval_id}:{}", field.name);

            let indicator_el = if multiple {
                row()
                    .mt(2.0)
                    .size(16.0, 16.0)
                    .center()
                    .radius(4.0)
                    .fill(if is_selected { t.brand } else { t.card })
                    .border(
                        1.2,
                        if is_selected { t.brand } else { t.hair_strong },
                    )
                    .child(if is_selected {
                        icons::svg(&icons::CHECK, 11.0, t.brand_ink)
                    } else {
                        el()
                    })
            } else {
                row()
                    .mt(2.0)
                    .size(16.0, 16.0)
                    .center()
                    .radius(8.0)
                    .fill(Color::TRANSPARENT)
                    .border(
                        1.5,
                        if is_selected { t.brand } else { t.hair_strong },
                    )
                    .child(if is_selected {
                        el().size(8.0, 8.0).radius(4.0).fill(t.brand)
                    } else {
                        el()
                    })
            };

            let mut text_stack = col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(
                    text(choice.label.as_str())
                        .font(k.ty.ui_medium)
                        .color(if is_selected { t.brand } else { t.text })
                        .wrap()
                        .wrap_anywhere(),
                );

            if let Some(ref desc) = choice.description
                && !desc.trim().is_empty()
            {
                text_stack = text_stack.child(
                    text(desc.as_str())
                        .font(k.ty.small)
                        .color(t.muted)
                        .wrap()
                        .wrap_anywhere(),
                );
            }

            let choice_card = row()
                .key(format!("{pane_key}-ask-{approval_id}-f-{field_idx}-c-{c_idx}"))
                .w_full()
                .min_w(0.0)
                .items_start()
                .gap(9.0)
                .px(11.0)
                .py(8.0)
                .radius(t.r_row)
                .fill(if is_selected { t.brand_soft } else { t.well })
                .hover_fill(if is_selected {
                    t.brand.alpha(0.18)
                } else {
                    k.c.hover
                })
                .border(
                    1.0,
                    if is_selected {
                        t.brand.alpha(0.65)
                    } else {
                        t.hair
                    },
                )
                .cursor(Cursor::Pointer)
                .on_press(move |st: &mut DesktopState| {
                    let entry = st.ask_drafts.entry(aid_owned.clone()).or_default();
                    let next_val = if multiple {
                        let cur = entry.get(&fname_owned).cloned().unwrap_or_default();
                        let mut cur_set: HashSet<String> = cur
                            .lines()
                            .filter(|l| !l.is_empty())
                            .map(ToOwned::to_owned)
                            .collect();
                        if !cur_set.remove(&label_owned) {
                            cur_set.insert(label_owned.clone());
                        }
                        ordered_labels
                            .iter()
                            .filter(|lbl| cur_set.contains(*lbl))
                            .cloned()
                            .collect::<Vec<_>>()
                            .join("\n")
                    } else {
                        label_owned.clone()
                    };
                    if next_val.is_empty() {
                        entry.remove(&fname_owned);
                    } else {
                        entry.insert(fname_owned.clone(), next_val);
                    }
                    if let Some(om) = st.ask_other_drafts.get_mut(&aid_owned) {
                        om.remove(&fname_owned);
                    }
                    st.surface_text_edits.remove(&other_edit_key);
                })
                .child(indicator_el)
                .child(text_stack);

            choices_col = choices_col.child(choice_card);
        }

        field_col = field_col.child(choices_col);

        if field.other {
            let edit_key = format!("ask-other:{approval_id}:{}", field.name);
            let current_other = s
                .ask_other_drafts
                .get(approval_id)
                .and_then(|m| m.get(&field.name))
                .cloned()
                .unwrap_or_default();
            let fallback_edit = TextEdit::new(&current_other);
            let edit_ref = s
                .surface_text_edits
                .get(&edit_key)
                .unwrap_or(&fallback_edit);

            let ek_edit = edit_key.clone();
            let init_edit = current_other.clone();
            let ek_chg = edit_key.clone();
            let aid_chg = approval_id.to_string();
            let fname_chg = field.name.clone();
            let placeholder = field
                .placeholder
                .as_deref()
                .filter(|p| !p.trim().is_empty())
                .unwrap_or("Or type your own answer…");

            let other_input = TextInput::new(edit_ref)
                .placeholder(placeholder)
                .width(None)
                .on_edit(move |st: &mut DesktopState| {
                    st.surface_text_edits
                        .entry(ek_edit.clone())
                        .or_insert_with(|| TextEdit::new(&init_edit))
                })
                .on_change(move |st: &mut DesktopState, _tx: &mut Tx| {
                    let val = st
                        .surface_text_edits
                        .get(&ek_chg)
                        .map(|e| e.text.clone())
                        .unwrap_or_default();
                    if val.trim().is_empty() {
                        if let Some(m) = st.ask_other_drafts.get_mut(&aid_chg) {
                            m.remove(&fname_chg);
                        }
                    } else {
                        st.ask_other_drafts
                            .entry(aid_chg.clone())
                            .or_default()
                            .insert(fname_chg.clone(), val);
                        if let Some(m) = st.ask_drafts.get_mut(&aid_chg) {
                            m.remove(&fname_chg);
                        }
                    }
                })
                .build(k);

            field_col = field_col.child(other_input);
        }
    } else {
        // Plain text / secret field
        let edit_key = format!("ask-plain:{approval_id}:{}", field.name);
        let current_val = s
            .ask_drafts
            .get(approval_id)
            .and_then(|m| m.get(&field.name))
            .cloned()
            .unwrap_or_default();
        let fallback_edit = TextEdit::new(&current_val);
        let edit_ref = s
            .surface_text_edits
            .get(&edit_key)
            .unwrap_or(&fallback_edit);

        let ek_edit = edit_key.clone();
        let init_edit = current_val.clone();
        let ek_chg = edit_key.clone();
        let aid_chg = approval_id.to_string();
        let fname_chg = field.name.clone();
        let placeholder = field
            .placeholder
            .as_deref()
            .filter(|p| !p.trim().is_empty())
            .unwrap_or("Type your answer…");

        let mut ti = TextInput::new(edit_ref);
        if field.secret {
            ti = ti.secure();
        }
        let plain_input = ti
            .placeholder(placeholder)
            .width(None)
            .on_edit(move |st: &mut DesktopState| {
                st.surface_text_edits
                    .entry(ek_edit.clone())
                    .or_insert_with(|| TextEdit::new(&init_edit))
            })
            .on_change(move |st: &mut DesktopState, _tx: &mut Tx| {
                let val = st
                    .surface_text_edits
                    .get(&ek_chg)
                    .map(|e| e.text.clone())
                    .unwrap_or_default();
                if val.is_empty() {
                    if let Some(m) = st.ask_drafts.get_mut(&aid_chg) {
                        m.remove(&fname_chg);
                    }
                } else {
                    st.ask_drafts
                        .entry(aid_chg.clone())
                        .or_default()
                        .insert(fname_chg.clone(), val);
                }
            })
            .build(k);

        field_col = field_col.child(plain_input);
    }

    field_col
}

// ---------------------------------------------------------------------------
// Output Wells & Formatting Helpers
// ---------------------------------------------------------------------------

fn render_ansi_well(key: String, raw: &str, k: &Kit, t: &PocketTokens) -> El {
    let (capped, hidden_lines) = cap_output(raw, MAX_TOOL_OUTPUT_LINES, MAX_TOOL_OUTPUT_BYTES);
    let log = AnsiLog::parse(&capped);
    let view = AnsiLogView::new(&log)
        .plain()
        .wrap_anywhere(true)
        .internal_scroll(false)
        .pad_x(10.0)
        .pad_y(8.0)
        .build(k);

    let mut box_el = col()
        .key(key.clone())
        .w_full()
        .min_w(0.0)
        .radius(t.r_row)
        .fill(t.well)
        .border(1.0, t.hair)
        .clip_rounded(t.r_row)
        .child(view);

    if hidden_lines > 0 {
        box_el = box_el.child(
            el().key(format!("{key}-more"))
                .w_full()
                .px(10.0)
                .py(5.0)
                .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
                .child(
                    text(format!("… {hidden_lines} more lines omitted"))
                        .font(k.ty.small)
                        .color(t.faint),
                ),
        );
    }

    box_el
}

fn render_mono_well(key: String, raw: &str, k: &Kit, t: &PocketTokens) -> El {
    let (capped, hidden_lines) = cap_output(raw, MAX_TOOL_OUTPUT_LINES, MAX_TOOL_OUTPUT_BYTES);

    let mut box_el = col()
        .key(key.clone())
        .w_full()
        .min_w(0.0)
        .radius(t.r_row)
        .fill(t.well)
        .border(1.0, t.hair)
        .clip_rounded(t.r_row)
        .child(
            col().key(format!("{key}-txt"))
                .w_full()
                .px(10.0)
                .py(8.0)
                .child(
                    text(capped)
                        .font(k.ty.mono)
                        .color(t.body)
                        .wrap_anywhere()
                        .selectable(true)
                        .selection_color(k.selection()),
                ),
        );

    if hidden_lines > 0 {
        box_el = box_el.child(
            el().key(format!("{key}-more"))
                .w_full()
                .px(10.0)
                .py(5.0)
                .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
                .child(
                    text(format!("… {hidden_lines} more lines omitted"))
                        .font(k.ty.small)
                        .color(t.faint),
                ),
        );
    }

    box_el
}

fn render_diff_well(key: String, lines: &[String], k: &Kit, t: &PocketTokens) -> El {
    let total = lines.len();
    let shown = total.min(MAX_DIFF_LINES);
    let hidden = total.saturating_sub(shown);

    let mut stack = col()
        .key(key.clone())
        .w_full()
        .min_w(0.0)
        .py(4.0)
        .radius(t.r_row)
        .fill(t.well)
        .border(1.0, t.hair)
        .clip_rounded(t.r_row)
        .selection_group(true);

    for (idx, line) in lines.iter().take(shown).enumerate() {
        let (fg, bg) = if line.starts_with("@@") {
            (t.link, mix(t.well, t.link, 0.09))
        } else if line.starts_with('+') && !line.starts_with("+++") {
            (t.ok, t.ok_soft)
        } else if line.starts_with('-') && !line.starts_with("---") {
            (t.err, t.err_soft)
        } else {
            (t.muted, Color::TRANSPARENT)
        };

        let display_line = if line.is_empty() { " " } else { line.as_str() };

        stack = stack.child(
            col().key(format!("{key}-l-{idx}"))
                .w_full()
                .px(10.0)
                .py(1.0)
                .fill(bg)
                .child(
                    text(display_line)
                        .font(k.ty.mono)
                        .color(fg)
                        .wrap_anywhere()
                        .selectable(true)
                        .selection_color(k.selection()),
                ),
        );
    }

    if hidden > 0 {
        stack = stack.child(
            el().key(format!("{key}-more"))
                .w_full()
                .px(10.0)
                .py(5.0)
                .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
                .child(
                    text(format!("… {hidden} more diff lines omitted"))
                        .font(k.ty.small)
                        .color(t.faint),
                ),
        );
    }

    stack
}

fn status_pill(
    key: String,
    label: &str,
    fg: Color,
    bg: Color,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    el().key(key)
        .px(7.0)
        .py(2.0)
        .radius(t.r_pill)
        .fill(bg)
        .child(text(label).font(k.ty.small_medium).color(fg))
}

fn tool_icon(name: &str, t: &PocketTokens) -> (&'static rune::Icon, Color) {
    match name.to_ascii_lowercase().as_str() {
        "bash" | "shell" | "sh" | "exec" | "terminal" => (&icons::TERMINAL, t.brand),
        "read" | "view" | "cat" | "file_read" => (&icons::FILE, t.link),
        "edit" | "write" | "patch" | "str_replace" | "apply_patch" => (&icons::EDIT, t.warn),
        "grep" | "search" | "find" | "glob" | "rg" | "ripgrep" | "transcript_search" => {
            (&icons::SEARCH, t.spark)
        }
        "transcript_read" => (&icons::BOOK, t.spark),
        "subagent" | "team" | "agent-teams" | "agent" | "task" | "spawn" => (&icons::FORK, t.spark),
        "antigravity" => (&icons::SPARKLE, t.ok),
        "ask" => (&icons::HELP, t.brand),
        "ask_someone" => (&icons::CHAT, t.link),
        "code" | "codemode" | "eval" | "python" | "node" => (&icons::CPU, t.ok),
        "browser" | "web" | "fetch" | "web_search" | "open_url" => (&icons::GLOBE, t.link),
        _ => (&icons::LAYERS, t.muted),
    }
}

fn extract_tool_subject(name: &str, args: &Value) -> String {
    let lower = name.to_ascii_lowercase();
    let get_str = |key: &str| {
        args.get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
    };

    let raw = match lower.as_str() {
        "bash" | "shell" | "sh" | "exec" | "terminal" => get_str("command")
            .or_else(|| get_str("cmd"))
            .map(|s| s.lines().next().unwrap_or(s).to_string()),
        "read" | "view" | "cat" | "file_read" => {
            get_str("path")
                .or_else(|| get_str("file_path"))
                .or_else(|| get_str("file"))
                .map(|p| match args.get("offset").and_then(Value::as_u64) {
                    Some(off) if off > 1 => format!("{p}:{off}"),
                    _ => p.to_string(),
                })
        }
        "edit" | "write" | "patch" | "str_replace" | "apply_patch" => get_str("path")
            .or_else(|| get_str("file_path"))
            .or_else(|| get_str("file"))
            .map(ToOwned::to_owned),
        "grep" | "search" | "find" | "glob" | "rg" | "ripgrep" => {
            let pat = get_str("pattern")
                .or_else(|| get_str("query"))
                .or_else(|| get_str("glob"));
            let path = get_str("path");
            match (pat, path) {
                (Some(p), Some(dir)) => Some(format!("{p} in {dir}")),
                (Some(p), None) => Some(p.to_string()),
                (None, Some(dir)) => Some(dir.to_string()),
                (None, None) => None,
            }
        }
        "transcript_search" => get_str("query").map(|q| format!("“{q}”")),
        "transcript_read" => args
            .get("entryId")
            .or_else(|| args.get("entry_id"))
            .and_then(Value::as_u64)
            .map(|id| format!("e#{id}")),
        "codemode" => get_str("code").and_then(|code| {
            code.lines()
                .map(str::trim)
                .find(|l| !l.is_empty() && !l.starts_with("//"))
                .map(ToOwned::to_owned)
        }),
        "browser" | "web" | "fetch" | "web_search" | "open_url" => get_str("url")
            .or_else(|| get_str("query"))
            .map(ToOwned::to_owned),
        "subagent" => get_str("message")
            .or_else(|| get_str("action"))
            .or_else(|| get_str("task"))
            .map(|s| s.lines().next().unwrap_or(s).to_string()),
        "team" | "agent-teams" => get_str("to")
            .or_else(|| get_str("title"))
            .or_else(|| get_str("text"))
            .map(|s| s.lines().next().unwrap_or(s).to_string()),
        "antigravity" => get_str("id")
            .or_else(|| get_str("prompt"))
            .or_else(|| get_str("message"))
            .map(|s| s.lines().next().unwrap_or(s).to_string()),
        "ask" => args
            .get("questions")
            .and_then(Value::as_array)
            .and_then(|qs| {
                if qs.len() == 1 {
                    qs[0].get("question").and_then(Value::as_str).map(ToOwned::to_owned)
                } else {
                    let headers: Vec<&str> = qs
                        .iter()
                        .filter_map(|q| q.get("header").and_then(Value::as_str))
                        .collect();
                    (!headers.is_empty()).then(|| headers.join(" · "))
                }
            }),
        "ask_someone" => get_str("question")
            .or_else(|| get_str("title"))
            .map(|s| s.lines().next().unwrap_or(s).to_string()),
        _ => get_str("path")
            .or_else(|| get_str("command"))
            .or_else(|| get_str("query"))
            .or_else(|| get_str("pattern"))
            .or_else(|| get_str("url"))
            .or_else(|| {
                args.as_object().and_then(|map| {
                    map.values()
                        .find_map(|v| v.as_str().map(str::trim).filter(|s| !s.is_empty()))
                })
            })
            .map(|s| s.lines().next().unwrap_or(s).to_string()),
    };

    raw.map(|s| truncate_chars(&s, 110)).unwrap_or_default()
}

fn format_tool_args_summary(name: &str, args: &Value) -> Option<String> {
    let obj = args.as_object()?;
    if obj.is_empty() {
        return None;
    }

    let lower = name.to_ascii_lowercase();
    if matches!(lower.as_str(), "read" | "view" | "file_read") {
        let path = obj
            .get("path")
            .or_else(|| obj.get("file_path"))
            .and_then(Value::as_str)?;
        let offset = obj.get("offset").and_then(Value::as_u64);
        let limit = obj.get("limit").and_then(Value::as_u64);
        return Some(match (offset, limit) {
            (Some(o), Some(l)) => format!("{path} (lines {o}..{})", o.saturating_add(l)),
            (Some(o), None) => format!("{path} (from line {o})"),
            (None, Some(l)) => format!("{path} (limit {l} lines)"),
            (None, None) => path.to_string(),
        });
    }

    if lower == "write" {
        let path = obj
            .get("path")
            .or_else(|| obj.get("file_path"))
            .and_then(Value::as_str)?;
        let bytes = obj
            .get("content")
            .or_else(|| obj.get("text"))
            .and_then(Value::as_str)
            .map(str::len);
        return Some(match bytes {
            Some(b) => format!("{path} ({b} bytes)"),
            None => path.to_string(),
        });
    }

    let mut pairs: Vec<String> = Vec::new();
    for (k, v) in obj {
        let rendered = match v {
            Value::String(s) => truncate_chars(s.lines().next().unwrap_or(s), 80),
            Value::Number(n) => n.to_string(),
            Value::Bool(b) => b.to_string(),
            Value::Null => continue,
            other => truncate_chars(&other.to_string(), 80),
        };
        pairs.push(format!("{k}: {rendered}"));
        if pairs.len() >= 5 {
            break;
        }
    }

    if pairs.is_empty() {
        None
    } else {
        Some(pairs.join(" · "))
    }
}

fn extract_edit_diff_lines(
    args: &Value,
    details: Option<&Value>,
    result_text: &str,
) -> Vec<String> {
    if let Some(diff) = details
        .and_then(|d| d.get("diff"))
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
    {
        return diff.lines().map(ToOwned::to_owned).collect();
    }

    let old_text = args
        .get("oldText")
        .or_else(|| args.get("old_text"))
        .or_else(|| args.get("old_str"))
        .or_else(|| args.get("old_string"))
        .and_then(Value::as_str);
    let new_text = args
        .get("newText")
        .or_else(|| args.get("new_text"))
        .or_else(|| args.get("new_str"))
        .or_else(|| args.get("new_string"))
        .and_then(Value::as_str);

    if old_text.is_some() || new_text.is_some() {
        let mut out = Vec::new();
        if let Some(old) = old_text {
            for line in old.lines() {
                out.push(format!("- {line}"));
            }
        }
        if let Some(new) = new_text {
            for line in new.lines() {
                out.push(format!("+ {line}"));
            }
        }
        if !out.is_empty() {
            return out;
        }
    }

    if looks_like_diff(result_text) {
        return result_text.lines().map(ToOwned::to_owned).collect();
    }

    Vec::new()
}

fn looks_like_diff(text: &str) -> bool {
    let mut plus = 0usize;
    let mut minus = 0usize;
    for line in text.lines().take(40) {
        if line.starts_with("@@ ") {
            return true;
        }
        if line.starts_with('+') && !line.starts_with("+++") {
            plus += 1;
        } else if line.starts_with('-') && !line.starts_with("---") {
            minus += 1;
        }
    }
    plus > 0 && minus > 0
}

fn cap_output(raw: &str, max_lines: usize, max_bytes: usize) -> (String, usize) {
    let total_lines = raw.lines().count();
    let mut out = String::new();
    let mut kept = 0usize;

    for (idx, line) in raw.lines().enumerate() {
        if idx >= max_lines {
            break;
        }
        let extra = line.len() + usize::from(idx > 0);
        if !out.is_empty() && out.len() + extra > max_bytes {
            break;
        }
        if idx > 0 {
            out.push('\n');
        }
        if line.len() > max_bytes {
            out.push_str(&truncate_chars(line, 512));
        } else {
            out.push_str(line);
        }
        kept += 1;
    }

    (out, total_lines.saturating_sub(kept))
}

fn extract_quote_excerpt(md: &str) -> String {
    let mut lines = Vec::new();
    for line in md.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with("```") {
            continue;
        }
        lines.push(trimmed);
        if lines.len() >= 3 {
            break;
        }
    }
    truncate_chars(&lines.join(" "), 220)
}

fn folder_basename(cwd: &str) -> &str {
    cwd.trim_end_matches('/')
        .rsplit('/')
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or("workspace")
}

fn format_clock_hm(ts: u64) -> String {
    let secs = if ts > 10_000_000_000 { ts / 1000 } else { ts };
    let tod = secs % 86_400;
    let h = tod / 3600;
    let m = (tod % 3600) / 60;
    format!("{h:02}:{m:02}")
}

fn format_duration_ms(ms: u64) -> String {
    if ms < 1_000 {
        format!("{ms}ms")
    } else if ms < 60_000 {
        format!("{:.1}s", ms as f64 / 1_000.0)
    } else {
        let mins = ms / 60_000;
        let secs = (ms % 60_000) / 1_000;
        format!("{mins}m {secs}s")
    }
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    let mut chars = s.chars();
    let mut out = String::new();
    for _ in 0..max_chars {
        match chars.next() {
            Some(c) => out.push(c),
            None => return out,
        }
    }
    if chars.next().is_some() {
        out.push('…');
    }
    out
}
