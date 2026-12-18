use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;

use pp_protocol::types::{ClientEntry, ConversationId};
use pp_state::RoomState;
use rune::{Color, Cursor, El, Tx, col, el, row, text};
use rune_kit::Kit;

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketTokens, mix};
use crate::ui::icons;
use crate::worker::BackendCommand;

use super::util::truncate_chars;

// ---------------------------------------------------------------------------
// Shell, Command & Pending Shell Entries (P-088, P-108, P-109)
// ---------------------------------------------------------------------------

/// How many trailing lines of command output show before "Show all N lines"
/// (matches `SHELL_LINES = 12` in `web/transcript-entries.js:685`).
pub(crate) const SHELL_SHOWN_LINES: usize = 12;

/// Thresholds matching `web/transcript-entries.js:768` for folding a long command header.
const LONG_COMMAND_LINES: usize = 3;
const LONG_COMMAND_CHARS: usize = 240;

thread_local! {
    /// Render-side mirror of expanded shell entry ids for the legacy 9-arg
    /// [`render_shell_entry`] called from unowned `ui/transcript/entry.rs`.
    /// Once `entry.rs` switches to [`render_shell_or_command_entry`], this mirror can go.
    static LEGACY_SHELL_OPEN: RefCell<HashSet<u64>> = RefCell::new(HashSet::new());
    static LEGACY_SHELL_GEN: Rc<Cell<u64>> = Rc::new(Cell::new(0));
}

fn legacy_shell_is_open(id: u64) -> bool {
    LEGACY_SHELL_GEN.with(rune::memo::track_generation);
    LEGACY_SHELL_OPEN.with(|slot| slot.borrow().contains(&id))
}

fn set_legacy_shell_open(id: u64, open: bool) {
    let changed = LEGACY_SHELL_OPEN.with(|slot| {
        let mut set = slot.borrow_mut();
        if open {
            set.insert(id)
        } else {
            set.remove(&id)
        }
    });
    if changed {
        LEGACY_SHELL_GEN.with(|g| g.set(g.get().wrapping_add(1)));
    }
}

fn shell_expand_key(conv_id: Option<ConversationId>, id: u64) -> String {
    match conv_id {
        Some(cid) => format!("shell:{cid}:{id}"),
        None => format!("shell:legacy:{id}"),
    }
}

fn pane_conv_id(s: &DesktopState, pane_key: &str) -> Option<ConversationId> {
    if pane_key == "secondary" {
        s.app.split_session.or(s.app.active_session)
    } else {
        s.app.active_session
    }
}

fn is_terminal_shell_status(status: &str) -> bool {
    matches!(
        status.trim().to_ascii_lowercase().as_str(),
        "done" | "ok" | "completed" | "stopped" | "failed" | "error" | "timeout" | "interrupted"
            | "cancelled" | "canceled"
    )
}

/// Strips the server's `"running "` prefix from a running-board `pocket.shell` label
/// (`pi-pocket/src/server/running.ts:261`).
fn strip_running_prefix(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("running a command") {
        return String::new();
    }
    if trimmed.len() >= 8 && trimmed[..8].eq_ignore_ascii_case("running ") {
        let rest = trimmed[8..].trim();
        if rest.eq_ignore_ascii_case("a command") {
            return String::new();
        }
        return rest.to_string();
    }
    trimmed.to_string()
}

/// A running `!` shell task of a conversation that has no finished entry yet (P-088).
#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PendingShellRow {
    pub task_id: u64,
    pub command: String,
    pub output: Option<String>,
}

/// Collects running `!` shell tasks for `room` from `room.live.tools` and
/// `s.app.running_board`, suppressing any task whose finished `ClientEntry::Shell`
/// has already arrived in `room.entries`.
///
/// Wire into `D:ui/transcript/mod.rs` (owned by B1-19a) right next to `render_live_section`.
#[allow(dead_code)]
pub(crate) fn pending_shells_for_room(s: &DesktopState, room: &RoomState) -> Vec<PendingShellRow> {
    let conv_id = room.header.id;
    let finished_ids: HashSet<u64> = room
        .entries
        .values()
        .filter_map(|entry| match entry {
            ClientEntry::Shell {
                task_id: Some(tid), ..
            } => Some(*tid),
            _ => None,
        })
        .collect();

    let mut seen_ids: HashSet<u64> = HashSet::new();
    let mut rows: Vec<PendingShellRow> = Vec::new();

    // 1. Live tool slots sent by the view (if a server streams shell progress there).
    for slot in &room.live.tools {
        let is_shell = slot.name.eq_ignore_ascii_case("pocket.shell")
            || slot.name.eq_ignore_ascii_case("shell");
        if !is_shell || is_terminal_shell_status(&slot.status) {
            continue;
        }
        let Some(task_id) = slot.task_id else {
            continue;
        };
        if finished_ids.contains(&task_id) || !seen_ids.insert(task_id) {
            continue;
        }
        let command = slot
            .details
            .as_ref()
            .and_then(|d| {
                d.get("command")
                    .or_else(|| d.get("label"))
                    .and_then(|v| v.as_str())
            })
            .map(strip_running_prefix)
            .unwrap_or_default();
        let output = slot
            .output
            .as_deref()
            .map(str::trim_end)
            .filter(|o| !o.is_empty())
            .map(ToOwned::to_owned);
        rows.push(PendingShellRow {
            task_id,
            command,
            output,
        });
    }

    // 2. Running board tasks for this session (`kind == "pocket.shell"`, non-subagent).
    if let Some(board) = &s.app.running_board {
        for sess in &board.sessions {
            if sess.id != conv_id {
                continue;
            }
            for task in &sess.tasks {
                if task.kind != "pocket.shell"
                    || task.subagent.is_some()
                    || is_terminal_shell_status(&task.status)
                    || finished_ids.contains(&task.id)
                    || !seen_ids.insert(task.id)
                {
                    continue;
                }
                rows.push(PendingShellRow {
                    task_id: task.id,
                    command: strip_running_prefix(&task.label),
                    output: None,
                });
            }
        }
    }

    rows.sort_by_key(|r| r.task_id);
    rows
}

/// Renders pending `!` shell rows for `room`, each showing `"Running <cmd>…"` and a **Stop**
/// button that dispatches [`BackendCommand::StopShell`] (P-088).
///
/// Ready to be called from `D:ui/transcript/mod.rs` (owned by B1-19a).
#[allow(dead_code)]
pub(crate) fn render_pending_shells(
    s: &DesktopState,
    room: &RoomState,
    pane_key: &str,
    k: &Kit,
    t: &PocketTokens,
) -> Option<El> {
    let pending = pending_shells_for_room(s, room);
    if pending.is_empty() {
        return None;
    }

    let conv_id = room.header.id;
    let can_stop = !s.app.user.role.eq_ignore_ascii_case("viewer");

    let mut stack = col()
        .key(format!("{pane_key}-sh-pending"))
        .w_full()
        .min_w(0.0)
        .gap(8.0);

    for item in pending {
        let task_id = item.task_id;
        let label = if item.command.is_empty() {
            "Running command…".to_string()
        } else {
            format!("Running {}…", item.command)
        };

        let mut hdr = row()
            .key(format!("{pane_key}-sh-pend-{task_id}-hdr"))
            .w_full()
            .min_w(0.0)
            .items_center()
            .gap(8.0)
            .px(12.0)
            .py(8.0)
            .fill(t.card)
            .child(
                el().key(format!("{pane_key}-sh-pend-{task_id}-ico"))
                    .child(icons::svg(&icons::TERMINAL, 13.5, t.brand)),
            )
            .child(
                text(label)
                    .key(format!("{pane_key}-sh-pend-{task_id}-cmd"))
                    .font(k.ty.mono)
                    .color(t.text)
                    .grow(1.0)
                    .flow()
                    .selectable(true)
                    .selection_color(k.selection()),
            );

        if can_stop {
            hdr = hdr.child(
                row()
                    .key(format!("{pane_key}-sh-pend-{task_id}-stop"))
                    .items_center()
                    .gap(5.0)
                    .px(9.0)
                    .py(4.0)
                    .radius(t.r_control)
                    .fill(t.err_soft)
                    .hover_fill(mix(t.err_soft, t.err, 0.22))
                    .press_fill(mix(t.err_soft, t.err, 0.35))
                    .border(1.0, mix(t.hair, t.err, 0.5))
                    .cursor(Cursor::Pointer)
                    .role("button")
                    .label("Stop")
                    .on_press(move |st: &mut DesktopState| {
                        st.send_command(BackendCommand::StopShell { conv_id, task_id });
                    })
                    .child(
                        el().key(format!("{pane_key}-sh-pend-{task_id}-stop-ico"))
                            .child(icons::svg(&icons::STOP, 11.5, t.err)),
                    )
                    .child(
                        text("Stop")
                            .key(format!("{pane_key}-sh-pend-{task_id}-stop-lbl"))
                            .font(k.ty.small_medium)
                            .color(t.err),
                    ),
            );
        }

        let mut card = col()
            .key(format!("{pane_key}-sh-pend-{task_id}"))
            .w_full()
            .min_w(0.0)
            .radius(t.r_card)
            .fill(t.card)
            .border(1.0, mix(t.hair, t.brand, 0.45))
            .clip_rounded(t.r_card)
            .child(hdr);

        if let Some(out) = item.output.as_deref() {
            let lines: Vec<&str> = out.split('\n').collect();
            let shown = if lines.len() > SHELL_SHOWN_LINES {
                format!(
                    "…\n{}",
                    lines[lines.len() - SHELL_SHOWN_LINES..].join("\n")
                )
            } else {
                out.to_string()
            };
            card = card.child(render_shell_output_body(
                format!("{pane_key}-sh-pend-{task_id}"),
                shown,
                k,
                t,
            ));
        }

        stack = stack.child(card);
    }

    Some(stack)
}

/// Maps a shell entry's `status` and `code` to the web end label (`web/transcript-entries.js:677-774`).
/// Returns `None` when the command exited cleanly (`status == "done"` and `code == 0`).
pub(crate) fn shell_end_label(status: &str, code: Option<i32>) -> Option<String> {
    let st = status.trim();
    if st.eq_ignore_ascii_case("timeout") {
        Some("timed out".to_string())
    } else if st.eq_ignore_ascii_case("failed") || st.eq_ignore_ascii_case("error") {
        Some("could not run".to_string())
    } else if st.eq_ignore_ascii_case("interrupted") {
        Some("cut off by a restart".to_string())
    } else if st.eq_ignore_ascii_case("stopped") {
        Some("stopped".to_string())
    } else if st.is_empty()
        || st.eq_ignore_ascii_case("done")
        || st.eq_ignore_ascii_case("ok")
    {
        match code {
            Some(0) | None => None,
            Some(c) => Some(format!("exit {c}")),
        }
    } else {
        Some(st.to_string())
    }
}

/// Builds the meta line (`"who · exit N · not shown to Pi"`) and failure flag for a `!` shell entry.
pub(crate) fn shell_meta_line(
    name: Option<&str>,
    by: Option<&str>,
    status: &str,
    code: Option<i32>,
    context: Option<bool>,
) -> (String, bool) {
    let end = shell_end_label(status, code);
    let failed = end.is_some();
    let mut parts: Vec<String> = Vec::new();
    if let Some(who) = name
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .or_else(|| by.map(str::trim).filter(|v| !v.is_empty()))
    {
        parts.push(who.to_string());
    }
    if let Some(end_label) = end {
        parts.push(end_label);
    }
    if context == Some(false) {
        parts.push("not shown to Pi".to_string());
    }
    (parts.join(" · "), failed)
}

/// Builds the meta line (`"<name> · not shown to Pi"`) and failure flag for an extension command entry.
#[allow(dead_code)]
pub(crate) fn command_meta_line(
    name: Option<&str>,
    by: Option<&str>,
    status: &str,
) -> (String, bool) {
    let end = shell_end_label(status, None);
    let failed = end.is_some();
    let mut parts: Vec<String> = Vec::new();
    if let Some(who) = name
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .or_else(|| by.map(str::trim).filter(|v| !v.is_empty()))
    {
        parts.push(who.to_string());
    }
    if let Some(end_label) = end {
        parts.push(end_label);
    }
    parts.push("not shown to Pi".to_string());
    (parts.join(" · "), failed)
}

fn is_long_command(command: &str) -> bool {
    command.split('\n').count() > LONG_COMMAND_LINES || command.chars().count() > LONG_COMMAND_CHARS
}

fn fold_command_preview(command: &str) -> String {
    let lines: Vec<&str> = command.split('\n').collect();
    if lines.len() > LONG_COMMAND_LINES {
        let joined = lines[..LONG_COMMAND_LINES].join("\n");
        let clipped = truncate_chars(&joined, LONG_COMMAND_CHARS);
        if clipped.ends_with('…') {
            clipped
        } else {
            format!("{clipped}…")
        }
    } else {
        truncate_chars(command, LONG_COMMAND_CHARS)
    }
}

fn format_shell_command(command: &str) -> String {
    if command.starts_with("$ ") {
        command.to_string()
    } else {
        format!("$ {command}")
    }
}

#[allow(dead_code)]
fn format_extension_command(command: &str) -> String {
    if command.starts_with('/') {
        command.to_string()
    } else {
        format!("/{command}")
    }
}

/// Full-parity renderer for [`ClientEntry::Shell`] and [`ClientEntry::Command`] (P-108, P-109).
///
/// Ready to replace the two legacy `render_shell_entry` calls in `D:ui/transcript/entry.rs`
/// (which is outside B2-19d's owned files; logged in `issues/INBOX.md`).
#[allow(dead_code)]
pub(crate) fn render_shell_or_command_entry(
    s: &DesktopState,
    room: &RoomState,
    entry: &ClientEntry,
    pane_key: &str,
    k: &Kit,
    t: &PocketTokens,
) -> Option<El> {
    let conv_id = room.header.id;
    match entry {
        ClientEntry::Shell {
            id,
            command,
            output,
            status,
            code,
            by,
            name,
            context,
            truncated,
            ..
        } => Some(render_shell_card(
            s,
            conv_id,
            *id,
            command,
            output,
            status,
            *code,
            name.as_deref(),
            by.as_deref(),
            *context,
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
            by,
            name,
            truncated,
            ..
        } => Some(render_command_card(
            s,
            conv_id,
            *id,
            command,
            output,
            status,
            name.as_deref(),
            by.as_deref(),
            truncated.unwrap_or(false),
            pane_key,
            k,
            t,
        )),
        _ => None,
    }
}

/// Renders a finished `!` / `!!` shell entry with full metadata, last-12-lines fold,
/// Load everything, and Copy output (P-108).
#[allow(dead_code, clippy::too_many_arguments)]
pub(crate) fn render_shell_card(
    s: &DesktopState,
    conv_id: ConversationId,
    id: u64,
    command: &str,
    output: &str,
    status: &str,
    code: Option<i32>,
    name: Option<&str>,
    by: Option<&str>,
    context: Option<bool>,
    truncated: bool,
    pane_key: &str,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let (meta, failed) = shell_meta_line(name, by, status, code, context);
    let expand_key = shell_expand_key(Some(conv_id), id);
    let open = s.app.expanded_tools.contains(&expand_key);
    let formatted_cmd = format_shell_command(command);
    render_output_card(
        OutputCardSpec {
            conv_id: Some(conv_id),
            id,
            formatted_cmd,
            long_command: is_long_command(command),
            meta,
            failed,
            output,
            truncated,
            open,
            legacy_mirror: false,
            pane_key,
        },
        k,
        t,
    )
}

/// Renders an extension command card (`/cmd`, extension/runner name, `"not shown to Pi"`,
/// last-12-lines fold, Load everything, and Copy output; P-109).
#[allow(dead_code, clippy::too_many_arguments)]
pub(crate) fn render_command_card(
    s: &DesktopState,
    conv_id: ConversationId,
    id: u64,
    command: &str,
    output: &str,
    status: &str,
    name: Option<&str>,
    by: Option<&str>,
    truncated: bool,
    pane_key: &str,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let (meta, failed) = command_meta_line(name, by, status);
    let expand_key = shell_expand_key(Some(conv_id), id);
    let open = s.app.expanded_tools.contains(&expand_key);
    let formatted_cmd = format_extension_command(command);
    render_output_card(
        OutputCardSpec {
            conv_id: Some(conv_id),
            id,
            formatted_cmd,
            long_command: is_long_command(command),
            meta,
            failed,
            output,
            truncated,
            open,
            legacy_mirror: false,
            pane_key,
        },
        k,
        t,
    )
}

/// Legacy 9-argument entry point kept for unowned `D:ui/transcript/entry.rs`.
/// Provides last-12-lines fold + Show all N lines, Load everything, Copy output,
/// web end-state labels, and `.flow()` wrapping right away.
#[allow(clippy::too_many_arguments)]
pub(super) fn render_shell_entry(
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
    let (meta, failed) = shell_meta_line(None, None, status, code, None);
    let open = legacy_shell_is_open(id);
    let formatted_cmd = format_shell_command(command);
    render_output_card(
        OutputCardSpec {
            conv_id: None,
            id,
            formatted_cmd,
            long_command: is_long_command(command),
            meta,
            failed,
            output,
            truncated,
            open,
            legacy_mirror: true,
            pane_key,
        },
        k,
        t,
    )
}

struct OutputCardSpec<'a> {
    conv_id: Option<ConversationId>,
    id: u64,
    formatted_cmd: String,
    long_command: bool,
    meta: String,
    failed: bool,
    output: &'a str,
    truncated: bool,
    open: bool,
    legacy_mirror: bool,
    pane_key: &'a str,
}

fn render_output_card(spec: OutputCardSpec<'_>, k: &Kit, t: &PocketTokens) -> El {
    let id = spec.id;
    let conv_id = spec.conv_id;
    let pane_key = spec.pane_key;
    let open = spec.open;
    let legacy_mirror = spec.legacy_mirror;
    let prefix = format!("{pane_key}-sh-{id}");

    let trimmed = spec.output.trim_end();
    let lines: Vec<&str> = if trimmed.is_empty() {
        Vec::new()
    } else {
        trimmed.split('\n').collect()
    };
    let total_lines = lines.len();
    let long_output = total_lines > SHELL_SHOWN_LINES;
    let shown_output = if long_output && !open {
        format!(
            "…\n{}",
            lines[total_lines - SHELL_SHOWN_LINES..].join("\n")
        )
    } else {
        trimmed.to_string()
    };

    let display_cmd = if spec.long_command && !open {
        fold_command_preview(&spec.formatted_cmd)
    } else {
        spec.formatted_cmd
    };

    let icon_color = if spec.failed { t.err } else { t.brand };

    let cmd_row = row()
        .key(format!("{prefix}-cmd-row"))
        .w_full()
        .min_w(0.0)
        .items_start()
        .gap(8.0)
        .child(
            el().key(format!("{prefix}-ico"))
                .pt(2.0)
                .child(icons::svg(&icons::TERMINAL, 13.5, icon_color)),
        )
        .child(
            text(display_cmd)
                .key(format!("{prefix}-cmd"))
                .font(k.ty.mono)
                .color(t.text)
                .grow(1.0)
                .flow()
                .selectable(true)
                .selection_color(k.selection()),
        );

    let mut header = col()
        .key(format!("{prefix}-hdr"))
        .w_full()
        .min_w(0.0)
        .gap(4.0)
        .px(12.0)
        .py(8.0)
        .fill(t.card)
        .child(cmd_row);

    if !spec.meta.is_empty() {
        header = header.child(
            text(spec.meta)
                .key(format!("{prefix}-meta"))
                .font(k.ty.small)
                .color(if spec.failed { t.err } else { t.muted })
                .w_full()
                .flow(),
        );
    }

    let border_color = if spec.failed {
        mix(t.hair, t.err, 0.45)
    } else {
        t.hair
    };

    let mut card = col()
        .key(prefix.clone())
        .w_full()
        .min_w(0.0)
        .radius(t.r_card)
        .fill(t.card)
        .border(1.0, border_color)
        .clip_rounded(t.r_card)
        .child(header);

    if !trimmed.is_empty() {
        card = card.child(render_shell_output_body(prefix.clone(), shown_output, k, t));
    }

    let show_toggle = long_output || spec.long_command;
    let show_load = spec.truncated;
    let show_copy = !trimmed.is_empty() || spec.truncated;

    if show_toggle || show_load || show_copy {
        let mut actions = row()
            .key(format!("{prefix}-actions"))
            .w_full()
            .min_w(0.0)
            .flex_wrap()
            .items_center()
            .gap(8.0)
            .px(12.0)
            .pb(8.0)
            .pt(if trimmed.is_empty() { 2.0 } else { 0.0 });

        if show_toggle {
            let toggle_label = if open {
                "Show less".to_string()
            } else if !long_output {
                "Show all".to_string()
            } else if spec.truncated {
                format!("Show the last {total_lines} lines")
            } else {
                format!("Show all {total_lines} lines")
            };
            let expand_key = shell_expand_key(conv_id, id);
            actions = actions.child(
                action_link_btn(
                    format!("{prefix}-toggle"),
                    toggle_label,
                    t.link,
                    k,
                    t,
                )
                .on_press(move |st: &mut DesktopState| {
                    let next_open = !open;
                    if next_open {
                        st.app.expanded_tools.insert(expand_key.clone());
                    } else {
                        st.app.expanded_tools.remove(&expand_key);
                    }
                    if legacy_mirror {
                        set_legacy_shell_open(id, next_open);
                    }
                }),
            );
        }

        if show_load {
            let expand_key = shell_expand_key(conv_id, id);
            let pane_owned = pane_key.to_string();
            actions = actions.child(
                action_link_btn(
                    format!("{prefix}-load"),
                    "Load everything".to_string(),
                    t.link,
                    k,
                    t,
                )
                .on_press(move |st: &mut DesktopState| {
                    st.app.expanded_tools.insert(expand_key.clone());
                    if legacy_mirror {
                        set_legacy_shell_open(id, true);
                    }
                    if let Some(cid) = conv_id.or_else(|| pane_conv_id(st, &pane_owned)) {
                        st.send_command(BackendCommand::LoadFullEntry {
                            id: cid,
                            entry_id: id,
                        });
                    }
                }),
            );
        }

        if show_copy {
            let copy_text = trimmed.to_string();
            let truncated = spec.truncated;
            let pane_owned = pane_key.to_string();
            actions = actions.child(
                action_link_btn(
                    format!("{prefix}-copy"),
                    "Copy output".to_string(),
                    t.muted,
                    k,
                    t,
                )
                .on_press(move |st: &mut DesktopState, tx: &mut Tx| {
                    tx.copy(copy_text.clone());
                    if truncated {
                        if let Some(cid) = conv_id.or_else(|| pane_conv_id(st, &pane_owned)) {
                            st.send_command(BackendCommand::LoadFullEntry {
                                id: cid,
                                entry_id: id,
                            });
                        }
                        st.app.push_notice(
                            "info",
                            "Copied visible output; loading the full output…",
                        );
                    } else {
                        st.app.push_notice("info", "Copied the output.");
                    }
                }),
            );
        }

        card = card.child(actions);
    }

    card
}

fn render_shell_output_body(prefix: String, shown_output: String, k: &Kit, t: &PocketTokens) -> El {
    col()
        .key(format!("{prefix}-body"))
        .w_full()
        .min_w(0.0)
        .px(10.0)
        .pb(8.0)
        .pt(6.0)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
        .child(
            col()
                .key(format!("{prefix}-well"))
                .w_full()
                .min_w(0.0)
                .px(10.0)
                .py(8.0)
                .radius(t.r_row)
                .fill(t.well)
                .border(1.0, t.hair)
                .clip_rounded(t.r_row)
                .child(
                    text(shown_output)
                        .key(format!("{prefix}-output"))
                        .font(k.ty.mono)
                        .color(t.body)
                        .w_full()
                        .flow()
                        .selectable(true)
                        .selection_color(k.selection()),
                ),
        )
}

fn action_link_btn(key: String, label: String, color: Color, k: &Kit, t: &PocketTokens) -> El {
    el().key(key.clone())
        .px(7.0)
        .py(3.0)
        .radius(t.r_control)
        .fill(Color::TRANSPARENT)
        .hover_fill(k.c.hover)
        .press_fill(k.c.pressed)
        .cursor(Cursor::Pointer)
        .role("button")
        .label(label.clone())
        .child(
            text(label)
                .key(format!("{key}-lbl"))
                .font(k.ty.small_medium)
                .color(color),
        )
}

#[cfg(test)]
mod tests {
    use pp_protocol::types::{
        ClientEntry, ClientToolSlot, RunningBoard, RunningBoardSession, RunningBoardTask,
    };
    use rune::{Cx, El, Env, Runtime, col};
    use serde_json::json;

    use crate::app_state::DesktopState;
    use crate::text_flow::check::assert_no_horizontal_overflow;
    use crate::theme_kit::{PocketTokens, build_kit_cached_for_state};
    use crate::worker::BackendCommand;

    use super::{render_pending_shells, render_shell_or_command_entry};

    fn render_shell_harness(s: &DesktopState, cx: &mut Cx<DesktopState>) -> El {
        let k = build_kit_cached_for_state(s);
        crate::theme_kit::apply_view_defaults(cx, &k);
        let t = k.ext::<PocketTokens>().into_owned();
        let room = s.app.rooms.get(&101).expect("room 101");

        let mut root = col()
            .key("shell-test-root")
            .w_full()
            .min_w(0.0)
            .padding(12.0)
            .gap(10.0)
            .fill(t.pane);

        for eid in &room.order {
            if let Some(entry) = room.entries.get(eid)
                && let Some(card) = render_shell_or_command_entry(s, room, entry, "primary", &k, &t)
            {
                root = root.child(card);
            }
        }

        if let Some(pending) = render_pending_shells(s, room, "primary", &k, &t) {
            root = root.child(pending);
        }

        root
    }

    fn test_state(
        entries: Vec<ClientEntry>,
    ) -> (
        DesktopState,
        tokio::sync::mpsc::UnboundedReceiver<BackendCommand>,
    ) {
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        let room = st.app.rooms.get_mut(&101).expect("demo room 101");
        room.entries.clear();
        room.order.clear();
        room.live.tools.clear();
        for entry in entries {
            let eid = entry.id();
            room.order.push(eid);
            room.entries.insert(eid, entry);
        }
        room.entries_rev = room.entries_rev.wrapping_add(1);
        (st, rx)
    }

    fn run_harness(st: DesktopState, viewport: (f32, f32)) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(st, render_shell_harness, viewport, Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }
        rt
    }

    fn settle(rt: &mut Runtime<DesktopState>, start: usize) {
        for step in start..(start + 4) {
            rt.frame(step as f64 * 0.5);
        }
    }

    fn text_of(rt: &Runtime<DesktopState>, key: &str) -> String {
        rt.elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
            .and_then(|e| e.text)
            .unwrap_or_else(|| panic!("missing element with key `{key}`"))
    }

    fn has_text(rt: &Runtime<DesktopState>, needle: &str) -> bool {
        rt.elements()
            .into_iter()
            .any(|e| !e.exiting && e.text.as_deref().is_some_and(|t| t.contains(needle)))
    }

    #[test]
    fn b219d_p108_shell_meta_who_exit_not_shown_to_pi_and_expand() {
        let output = (1..=40)
            .map(|n| format!("line-{n:02}"))
            .collect::<Vec<_>>()
            .join("\n");
        let entries = vec![
            ClientEntry::Shell {
                id: 1,
                command: "cargo test".into(),
                output: output.clone(),
                status: "done".into(),
                code: Some(2),
                by: Some("u-alice".into()),
                name: Some("Alice".into()),
                context: Some(false),
                task_id: Some(11),
                truncated: Some(false),
            },
            ClientEntry::Shell {
                id: 2,
                command: "git status".into(),
                output: "clean".into(),
                status: "done".into(),
                code: Some(0),
                by: Some("u-bob".into()),
                name: Some("Bob".into()),
                context: Some(true),
                task_id: Some(12),
                truncated: Some(false),
            },
            ClientEntry::Shell {
                id: 3,
                command: "sleep 999".into(),
                output: String::new(),
                status: "timeout".into(),
                code: None,
                by: None,
                name: Some("Carol".into()),
                context: Some(true),
                task_id: Some(13),
                truncated: Some(false),
            },
        ];
        let (st, _rx) = test_state(entries);
        let mut rt = run_harness(st, (1280.0, 1600.0));
        let board = rune::clipboard::memory();
        rt.use_clipboard(&board);

        assert_eq!(
            text_of(&rt, "primary-sh-1-cmd"),
            "$ cargo test",
            "shell command must have `$ ` prefix"
        );
        assert_eq!(
            text_of(&rt, "primary-sh-1-meta"),
            "Alice · exit 2 · not shown to Pi",
            "P-108: meta must include who, exit code, and `not shown to Pi` when context is false"
        );
        assert_eq!(
            text_of(&rt, "primary-sh-2-meta"),
            "Bob",
            "P-108: exit 0 with context=true shows only who"
        );
        assert_eq!(
            text_of(&rt, "primary-sh-3-meta"),
            "Carol · timed out",
            "P-108: timeout maps to `timed out`"
        );

        assert!(
            has_text(&rt, "Show all 40 lines"),
            "P-108: 40-line output must offer `Show all 40 lines`"
        );
        let folded = text_of(&rt, "primary-sh-1-output");
        assert!(
            !folded.contains("line-01")
                && folded.starts_with("…\n")
                && folded.contains("line-29")
                && folded.contains("line-40"),
            "P-108: collapsed output must show only last 12 lines: {folded}"
        );

        rt.click("primary-sh-1-toggle");
        settle(&mut rt, 4);
        assert!(
            has_text(&rt, "Show less"),
            "P-108: expanded card shows `Show less`"
        );
        let expanded = text_of(&rt, "primary-sh-1-output");
        assert!(
            expanded.contains("line-01") && expanded.contains("line-40"),
            "P-108: pressing Show all expands to all 40 lines: {expanded}"
        );

        rt.click("primary-sh-1-copy");
        settle(&mut rt, 8);
        assert_eq!(
            board.text().as_deref().map(String::as_str),
            Some(output.as_str()),
            "P-108: Copy output writes the output to the clipboard"
        );
    }

    #[test]
    fn b219d_p108_shell_load_everything_and_truncated_label() {
        let output = (1..=20)
            .map(|n| format!("tail-{n:02}"))
            .collect::<Vec<_>>()
            .join("\n");
        let entry = ClientEntry::Shell {
            id: 5,
            command: "cat huge.log".into(),
            output,
            status: "done".into(),
            code: Some(0),
            by: None,
            name: Some("Alice".into()),
            context: Some(true),
            task_id: Some(15),
            truncated: Some(true),
        };
        let (st, mut rx) = test_state(vec![entry]);
        let mut rt = run_harness(st, (1280.0, 900.0));

        assert!(
            has_text(&rt, "Show the last 20 lines"),
            "clipped output uses `Show the last N lines`"
        );
        assert!(
            has_text(&rt, "Load everything"),
            "clipped output offers `Load everything`"
        );

        while rx.try_recv().is_ok() {}
        rt.click("primary-sh-5-load");
        settle(&mut rt, 4);
        let mut loaded = Vec::new();
        while let Ok(cmd) = rx.try_recv() {
            if let BackendCommand::LoadFullEntry { id, entry_id } = cmd {
                loaded.push((id, entry_id));
            }
        }
        assert_eq!(
            loaded,
            vec![(101, 5)],
            "Load everything must send LoadFullEntry"
        );
    }

    #[test]
    fn b219d_p109_extension_command_entry_slash_name_and_not_shown_to_pi() {
        let entry = ClientEntry::Command {
            id: 7,
            command: "deploy prod".into(),
            output: "Deployed v1.2.3".into(),
            status: "done".into(),
            by: Some("u-alice".into()),
            name: Some("Deployer".into()),
            task_id: Some(17),
            truncated: Some(false),
        };
        let (st, _rx) = test_state(vec![entry]);
        let mut rt = run_harness(st, (1280.0, 900.0));
        let board = rune::clipboard::memory();
        rt.use_clipboard(&board);

        assert_eq!(
            text_of(&rt, "primary-sh-7-cmd"),
            "/deploy prod",
            "P-109: extension command must have `/` prefix"
        );
        assert_eq!(
            text_of(&rt, "primary-sh-7-meta"),
            "Deployer · not shown to Pi",
            "P-109: extension command meta must show extension name and `not shown to Pi`"
        );
        rt.click("primary-sh-7-copy");
        settle(&mut rt, 4);
        assert_eq!(
            board.text().as_deref().map(String::as_str),
            Some("Deployed v1.2.3")
        );
    }

    #[test]
    fn b219d_p088_pending_shell_rows_and_stop_command() {
        let finished = ClientEntry::Shell {
            id: 20,
            command: "echo already-done".into(),
            output: "already-done".into(),
            status: "done".into(),
            code: Some(0),
            by: None,
            name: Some("Alice".into()),
            context: Some(true),
            task_id: Some(78),
            truncated: Some(false),
        };
        let (mut st, mut rx) = test_state(vec![finished]);
        st.app.running_board = Some(RunningBoard {
            now: 1_760_000_000_000,
            sessions: vec![
                RunningBoardSession {
                    id: 101,
                    title: "Active".into(),
                    busy: false,
                    approvals: 0,
                    cwd: "/work".into(),
                    model: None,
                    spent: 0.0,
                    tasks: vec![
                        RunningBoardTask {
                            id: 77,
                            kind: "pocket.shell".into(),
                            label: "running sleep 60".into(),
                            status: "running".into(),
                            subagent: None,
                        },
                        // Already finished in room.entries -> must be suppressed.
                        RunningBoardTask {
                            id: 78,
                            kind: "pocket.shell".into(),
                            label: "running echo already-done".into(),
                            status: "running".into(),
                            subagent: None,
                        },
                        // Subagent task -> must not show in parent transcript.
                        RunningBoardTask {
                            id: 79,
                            kind: "pocket.shell".into(),
                            label: "running subagent cmd".into(),
                            status: "running".into(),
                            subagent: Some("helper".into()),
                        },
                    ],
                },
                // Different room -> must not show in room 101.
                RunningBoardSession {
                    id: 202,
                    title: "Other".into(),
                    busy: false,
                    approvals: 0,
                    cwd: "/other".into(),
                    model: None,
                    spent: 0.0,
                    tasks: vec![RunningBoardTask {
                        id: 80,
                        kind: "pocket.shell".into(),
                        label: "running other room cmd".into(),
                        status: "running".into(),
                        subagent: None,
                    }],
                },
            ],
            schedules: Vec::new(),
        });
        st.app.rooms.get_mut(&101).unwrap().live.tools.push(ClientToolSlot {
            call_id: "sh-88".into(),
            task_id: Some(88),
            name: "pocket.shell".into(),
            status: "running".into(),
            output: None,
            details: Some(json!({ "command": "cargo build" })),
        });

        let mut rt = run_harness(st, (1280.0, 900.0));
        assert_eq!(
            text_of(&rt, "primary-sh-pend-77-cmd"),
            "Running sleep 60…",
            "P-088: running board shell task must show `Running <cmd>…`"
        );
        assert_eq!(
            text_of(&rt, "primary-sh-pend-88-cmd"),
            "Running cargo build…",
            "P-088: live slot shell task must show `Running <cmd>…`"
        );
        assert!(
            !has_text(&rt, "already-done…")
                && !has_text(&rt, "subagent cmd")
                && !has_text(&rt, "other room cmd"),
            "P-088: finished, subagent, and other-room shell tasks must not appear"
        );

        while rx.try_recv().is_ok() {}
        rt.click("primary-sh-pend-77-stop");
        settle(&mut rt, 4);

        let mut stopped = Vec::new();
        while let Ok(cmd) = rx.try_recv() {
            if let BackendCommand::StopShell { conv_id, task_id } = cmd {
                stopped.push((conv_id, task_id));
            }
        }
        assert_eq!(
            stopped,
            vec![(101, 77)],
            "P-088: pressing Stop must send BackendCommand::StopShell"
        );

        // Viewers cannot stop running shell commands.
        rt.update(|s, _| s.app.user.role = "viewer".into());
        settle(&mut rt, 8);
        assert!(
            !rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("primary-sh-pend-77-stop")),
            "P-088: Stop button must hide for viewers"
        );
    }

    #[test]
    fn b219d_p088_p108_p109_narrow_390x844_500_char_line_no_overflow() {
        let long_500 = "z".repeat(500);
        let entries = vec![
            ClientEntry::Shell {
                id: 30,
                command: format!("echo {long_500}"),
                output: format!("{long_500}\nsecond-line"),
                status: "done".into(),
                code: Some(1),
                by: None,
                name: Some("Alice-With-A-Long-Display-Name".into()),
                context: Some(false),
                task_id: Some(300),
                truncated: Some(true),
            },
            ClientEntry::Command {
                id: 31,
                command: format!("ext-run {long_500}"),
                output: long_500.clone(),
                status: "done".into(),
                by: None,
                name: Some("Super-Extension".into()),
                task_id: Some(301),
                truncated: Some(false),
            },
        ];
        let (mut st, _rx) = test_state(entries);
        st.app.running_board = Some(RunningBoard {
            now: 1_760_000_000_000,
            sessions: vec![RunningBoardSession {
                id: 101,
                title: "Narrow".into(),
                busy: false,
                approvals: 0,
                cwd: "/work".into(),
                model: None,
                spent: 0.0,
                tasks: vec![RunningBoardTask {
                    id: 302,
                    kind: "pocket.shell".into(),
                    label: format!("running {long_500}"),
                    status: "running".into(),
                    subagent: None,
                }],
            }],
            schedules: Vec::new(),
        });

        let rt = run_harness(st, (390.0, 844.0));
        assert_no_horizontal_overflow(
            &rt,
            "",
            "B2-19d P-088/P-108/P-109 500-char lines at 390x844",
        );
    }
}
