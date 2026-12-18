//! Slash commands that act on the session: stop, compact, reset, fork, rename, archive, and more.

use std::time::{SystemTime, UNIX_EPOCH};

use pp_protocol::types::{
    AgentConfigView, ClientBlock, ClientEntry, ConversationId, NewSchedule, ScheduleItem,
};
use pp_state::{AppAction, InspectorTab};

use crate::worker::BackendCommand;
use crate::worker::cmd_schedules::device_iana_zone;

use super::super::{DesktopState, Overlay};

fn format_session_tokens(count: u64) -> String {
    if count >= 1_000_000 {
        if count.is_multiple_of(1_000_000) {
            format!("{}M", count / 1_000_000)
        } else {
            format!("{:.1}M", count as f64 / 1_000_000.0)
        }
    } else if count >= 1_000 {
        format!("{}k", (count as f64 / 1_000.0).round() as u64)
    } else {
        count.to_string()
    }
}

fn strip_date_suffix(model_id: &str) -> &str {
    if let Some((prefix, suffix)) = model_id.rsplit_once('-')
        && suffix.len() == 8
        && suffix.bytes().all(|b| b.is_ascii_digit())
    {
        return prefix;
    }
    model_id
}

fn session_model_label(agent: &AgentConfigView) -> String {
    let Some(model) = agent.model.as_ref() else {
        return "No model".to_string();
    };
    if let Some(name) = agent.model_name.as_deref().filter(|n| !n.trim().is_empty()) {
        return name.to_string();
    }
    strip_date_suffix(&model.model_id).to_string()
}

fn assistant_reply_text(entry: &ClientEntry) -> Option<String> {
    let ClientEntry::Assistant { blocks, .. } = entry else {
        return None;
    };
    let text = blocks
        .iter()
        .filter_map(|b| match b {
            ClientBlock::Text { text } => Some(text.as_str()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n");
    let trimmed = text.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

impl DesktopState {
    /// Runs `cmd` when it is a command of this group. Returns `None` for other commands.
    pub(super) fn slash_session(
        &mut self,
        cmd: &str,
        arg: &str,
        active_id: Option<ConversationId>,
    ) -> Option<bool> {
        Some(match cmd {
            "abort" | "stop" => {
                if let Some(id) = active_id {
                    self.dispatch(AppAction::Abort(id));
                }
                true
            }
            "compact" => {
                if let Some(id) = active_id {
                    if !arg.is_empty() {
                        self.dispatch(AppAction::CompactWithInstructions {
                            id,
                            instructions: Some(arg.to_string()),
                        });
                    } else {
                        self.dispatch(AppAction::Compact(id));
                    }
                }
                true
            }
            "reset" => {
                if let Some(id) = active_id {
                    if !arg.is_empty() {
                        self.dispatch(AppAction::ResetWithNote {
                            id,
                            note: Some(arg.to_string()),
                        });
                    } else {
                        self.dispatch(AppAction::Reset(id));
                    }
                }
                true
            }
            "fork" => {
                if let Some(id) = active_id {
                    let worktree = arg.contains("--worktree") || arg.eq_ignore_ascii_case("worktree");
                    self.send_command(BackendCommand::ForkSession {
                        id,
                        entry_id: None,
                        worktree,
                    });
                }
                true
            }
            "name" | "rename" => {
                if let Some(id) = active_id {
                    if arg.is_empty() {
                        self.open_overlay(Overlay::SessionActions { session_id: id });
                    } else {
                        self.dispatch(AppAction::UpdateSession {
                            id,
                            title: Some(arg.to_string()),
                            archived: None,
                        });
                    }
                } else {
                    self.app.push_notice("info", "Open a session to rename it.");
                }
                true
            }
            "remember" => {
                if arg.is_empty() {
                    if active_id.is_some() {
                        self.run_named_action("memory");
                    } else {
                        self.app
                            .push_notice("info", "Open a session to view memory lessons.");
                    }
                } else if self.app.user.role.eq_ignore_ascii_case("viewer") {
                    self.app
                        .push_notice("info", "Viewers cannot save memory lessons.");
                } else if let Some(id) = active_id {
                    let live = !self.app.demo_mode && self.cmd_tx.is_some();
                    if live && !self.app.connection.is_connected() {
                        self.slash_keep_text = true;
                        self.app.push_notice(
                            "error",
                            "You appear to be offline. Your command is still in the box: try again once the server is back.",
                        );
                    } else {
                        self.dispatch(AppAction::AddMemory {
                            id,
                            text: arg.to_string(),
                            scope: "project".to_string(),
                        });
                        let pending = !self.app.user.role.trim().is_empty()
                            && !self.app.user.role.eq_ignore_ascii_case("owner");
                        let msg = if pending {
                            "Remembered. Pi uses it once the owner approves it."
                        } else {
                            "Remembered. Pi gets it from its next message."
                        };
                        self.app.push_notice("info", msg);
                    }
                } else {
                    self.slash_keep_text = true;
                    self.app
                        .push_notice("info", "Open a session to remember a lesson.");
                }
                true
            }
            "schedule" | "schedules" => {
                if arg.is_empty() {
                    if active_id.is_some() {
                        self.run_named_action("schedules");
                    } else {
                        self.app
                            .push_notice("info", "Open a session to view schedules.");
                    }
                } else if let Some(id) = active_id {
                    let live = !self.app.demo_mode && self.cmd_tx.is_some();
                    if live && !self.app.connection.is_connected() {
                        self.slash_keep_text = true;
                        self.app.push_notice(
                            "error",
                            "You appear to be offline. Your command is still in the box: try again once the server is back.",
                        );
                    } else if live {
                        self.send_command(BackendCommand::AddSchedule {
                            conv_id: id,
                            schedule: NewSchedule {
                                when: Some(arg.to_string()),
                                zone: device_iana_zone(),
                                ..NewSchedule::default()
                            },
                        });
                    } else {
                        let now = SystemTime::now()
                            .duration_since(UNIX_EPOCH)
                            .map(|d| d.as_millis() as u64)
                            .unwrap_or(0);
                        let item = ScheduleItem {
                            id: format!("sched-{}", now % 100_000),
                            text: arg.to_string(),
                            next: now.saturating_add(3_600_000),
                            repeat: None,
                            every: None,
                            zone: device_iana_zone().unwrap_or_else(|| "UTC".to_string()),
                            runs: 0,
                            paused: None,
                            compact_before: None,
                            version: Some("1".to_string()),
                            by: None,
                            paused_by: None,
                            held: None,
                            skipped: None,
                            skipped_at: None,
                            created_at: Some(now),
                        };
                        let room = self.app.rooms.entry(id).or_default();
                        room.schedules.push(item);
                        room.schedules.sort_by_key(|s| s.next);
                        self.app.push_notice("info", "Scheduled.");
                    }
                } else {
                    self.slash_keep_text = true;
                    self.app
                        .push_notice("info", "Open a session to schedule a message.");
                }
                true
            }
            "copy" => {
                let last_reply = active_id
                    .and_then(|id| self.app.rooms.get(&id))
                    .and_then(|room| {
                        room.order
                            .iter()
                            .rev()
                            .filter_map(|eid| room.entries.get(eid))
                            .find_map(assistant_reply_text)
                    });
                if let Some(reply) = last_reply {
                    self.pending_clipboard = Some(reply);
                    self.app.push_notice("info", "Copied Pi’s last reply.");
                } else {
                    self.app.push_notice("info", "Pi has not replied yet.");
                }
                true
            }
            "session" => {
                if let Some(room) = active_id.and_then(|id| self.app.rooms.get(&id)) {
                    let level = if room.agent.reasoning == Some(true)
                        && !room.agent.thinking_level.is_empty()
                        && !room.agent.thinking_level.eq_ignore_ascii_case("off")
                    {
                        format!(" ({})", room.agent.thinking_level)
                    } else {
                        String::new()
                    };
                    let mut parts = vec![format!("{}{level}", session_model_label(&room.agent))];
                    if let Some(window) = room.agent.context_window.filter(|&w| w > 0) {
                        let used = room.stats.context_tokens.unwrap_or(0);
                        let pct = ((used as f64 / window as f64) * 100.0).round() as u64;
                        parts.push(format!(
                            "context {pct}% of {}",
                            format_session_tokens(window)
                        ));
                    }
                    parts.push(format!("${:.2}", room.stats.cost));
                    let cwd = if !room.agent.cwd.is_empty() {
                        room.agent.cwd.as_str()
                    } else {
                        room.header.cwd.as_str()
                    };
                    let short =
                        pp_state::paths::short_path(cwd, self.app.server_meta.home.as_deref());
                    if !short.is_empty() {
                        parts.push(short);
                    }
                    self.app.push_notice("info", parts.join(" · "));
                } else {
                    self.app
                        .push_notice("info", "Open a session to view session info.");
                }
                true
            }
            "resume" => {
                if self.app.sidebar_folded {
                    self.app.sidebar_folded = false;
                    self.save_prefs();
                }
                if arg.is_empty() {
                    self.open_launcher("@");
                } else {
                    self.open_launcher(&format!("@{arg}"));
                }
                true
            }
            "peek" => {
                self.open_inspector(InspectorTab::Peeks);
                true
            }
            "archive" => {
                if let Some(id) = active_id {
                    let currently_archived = self
                        .app
                        .session_by_id(id)
                        .is_some_and(pp_protocol::types::SessionListItem::is_archived);
                    if !currently_archived {
                        self.record_undo_archive(vec![id]);
                    }
                    self.dispatch(AppAction::UpdateSession {
                        id,
                        title: None,
                        archived: Some(!currently_archived),
                    });
                }
                true
            }
            "export" => {
                if let Some(id) = active_id {
                    self.send_command(BackendCommand::ExportMarkdown { id });
                }
                true
            }
            "tags" => {
                if !arg.is_empty() {
                    if let Some(pos) = self.app.tag_filter.iter().position(|t| t == arg) {
                        self.app.tag_filter.remove(pos);
                    } else {
                        self.app.tag_filter.push(arg.to_string());
                    }
                    self.save_prefs();
                } else if let Some(id) = active_id {
                    self.tag_edit_ids = vec![id];
                    self.tag_edit_input.clear();
                    self.open_overlay(Overlay::EditTags);
                } else {
                    self.open_overlay(Overlay::FilterTags);
                }
                true
            }
            "cleanup" => {
                if !self.app.user.role.eq_ignore_ascii_case("owner") {
                    return Some(false);
                }
                self.run_named_action("cleanup");
                true
            }
            "branch" => {
                self.run_named_action("branch-picker");
                true
            }
            "new" => {
                self.run_named_action("new-session");
                true
            }
            "instructions" => {
                self.run_named_action("session-instructions");
                true
            }
            _ => return None,
        })
    }
}
