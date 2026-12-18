mod activity;
mod agent_cards;
mod approvals;
mod ask;
mod assistant;
mod dividers;
mod entry;
mod inline_artifact;
mod live;
mod shell;
mod tools;
mod user;
mod util;
mod wells;

use std::hash::{Hash, Hasher};

use pp_protocol::types::{
    ClientEntry, ConversationId,
};
use pp_state::{
    ActivityItem, ColumnWidth, Density, EARLIER_CONTEXT_ROWS, RoomState, TranscriptSegment,
    earlier_anchor, folder_color_hex, loaded_segments,
};
use rune::{Color, Cursor, El, ScrollSpec, col, el, row, text};
use rune_kit::{Kit, ScrollBar};

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketTokens, color_u32};
use crate::ui::icons;
use crate::worker::BackendCommand;

use self::activity::render_activity_group;
use self::approvals::render_approval_card;
use self::dividers::render_static_divider;
use self::entry::render_entry;
use self::live::render_live_section;
use self::user::parse_attached_image_lines;
use self::util::folder_basename;

#[derive(Clone, Copy)]
pub(crate) struct TranscriptMetrics {
    pub(crate) turn_gap: f32,
    pub(crate) block_gap: f32,
    pub(crate) pad_x: f32,
    pub(crate) pad_y: f32,
    pub(crate) card_pad: f32,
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
            rune::memo(format!("{pane_key}-segments-col"), segments_ver, || {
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

    let segments = loaded_segments(room);
    let total_segments = segments.len();
    let skip_count = total_segments.saturating_sub(s.transcript_limit);
    let context_anchor = earlier_anchor(room);
    let first_id = room.order.first().copied();
    let first_is_boundary = first_id
        .and_then(|id| room.entries.get(&id))
        .is_some_and(|e| matches!(e, ClientEntry::Compaction { .. } | ClientEntry::Reset { .. }));
    // History rows the active context has draw once, from the context (web `transcript.js:72-74`).
    let history_rows: Vec<&ClientEntry> = room
        .history_entries
        .iter()
        .filter(|entry| !room.entries.contains_key(&entry.id()))
        .collect();
    let history_before = if room.history_entries.is_empty() {
        first_id
    } else {
        room.history_next_before
            .or_else(|| room.history_entries.iter().map(ClientEntry::id).min())
    };
    let can_load_history = if room.history_entries.is_empty() {
        first_is_boundary
    } else {
        room.history_has_more
    };
    let can_show_earlier = skip_count > 0 || context_anchor.is_some() || can_load_history;

    if can_show_earlier {
        let label = if skip_count > 0 {
            format!("Show earlier turns ({skip_count} hidden)")
        } else if context_anchor.is_some() {
            "Show earlier".to_string()
        } else {
            "Show earlier history".to_string()
        };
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
                            } else if let Some(before) = context_anchor {
                                // The rows that load show at once, as the web shows them.
                                st.transcript_limit =
                                    st.transcript_limit.max(total_segments).saturating_add(40);
                                st.send_command(BackendCommand::LoadEarlierContext {
                                    id: conv_id,
                                    before,
                                    rows: Some(EARLIER_CONTEXT_ROWS),
                                });
                            } else {
                                st.send_command(BackendCommand::LoadEarlierHistory {
                                    id: conv_id,
                                    before: history_before,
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
    if !history_rows.is_empty() {
        for hist_entry in history_rows {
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
                            .key(format!("{pane_key}-entry-{eid}"))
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

pub(crate) fn has_ask_someone_extension(s: &DesktopState) -> bool {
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

