//! Slash commands that act on the session: stop, compact, reset, fork, rename, archive, and more.

use pp_protocol::types::ConversationId;
use pp_state::AppAction;

use crate::worker::BackendCommand;

use super::super::{DesktopState, Overlay};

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
            "rename" if !arg.is_empty() => {
                if let Some(id) = active_id {
                    self.dispatch(AppAction::UpdateSession {
                        id,
                        title: Some(arg.to_string()),
                        archived: None,
                    });
                }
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
                self.run_named_action("cleanup");
                true
            }
            "trust" => {
                if !arg.is_empty()
                    && let Some(id) = active_id
                {
                    if let Some(ext_cmd) = self
                        .app
                        .server_meta
                        .extension_commands
                        .iter()
                        .find(|c| c.name.eq_ignore_ascii_case("trust"))
                        .cloned()
                    {
                        self.dispatch(AppAction::RunExtensionCommand {
                            id,
                            command_id: ext_cmd.id,
                            args: arg.to_string(),
                        });
                    } else {
                        self.open_overlay(Overlay::Trust);
                    }
                } else {
                    self.open_overlay(Overlay::Trust);
                }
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
            "split" => {
                self.toggle_split_pane();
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
