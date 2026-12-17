//! Slash commands typed in the composer.

use pp_protocol::types::ModelRef;
use pp_state::{AppAction, InspectorTab, palette_by_id};

use crate::worker::BackendCommand;

use super::{DesktopState, Overlay, WorkspaceBoard};

impl DesktopState {
    /// Executes a composer slash command (e.g. `"/plan on"`, `"/find foo"`, `"/updates"`).
    /// Returns `true` if handled locally or dispatched as a command.
    pub fn execute_slash_command(&mut self, raw: &str) -> bool {
        let Some(rest) = raw.trim().strip_prefix('/') else {
            return false;
        };
        let mut parts = rest.splitn(2, char::is_whitespace);
        let cmd = parts.next().unwrap_or("").to_ascii_lowercase();
        let arg = parts.next().unwrap_or("").trim();
        let active_id = self.app.active_session;

        match cmd.as_str() {
            "model" => {
                if let (Some(id), Some((provider, model_id))) = (active_id, arg.split_once('/'))
                    && !provider.is_empty()
                    && !model_id.is_empty()
                {
                    self.dispatch(AppAction::Configure {
                        id,
                        model: Some(ModelRef {
                            provider: provider.to_string(),
                            model_id: model_id.to_string(),
                        }),
                        thinking_level: None,
                        cwd: None,
                    });
                } else {
                    self.run_named_action("model-picker");
                }
                true
            }
            "think" | "thinking" => {
                if let Some(id) = active_id
                    && !arg.is_empty()
                {
                    self.dispatch(AppAction::Configure {
                        id,
                        model: None,
                        thinking_level: Some(arg.to_string()),
                        cwd: None,
                    });
                } else {
                    self.run_named_action("toggle-thinking");
                }
                true
            }
            "plan" => {
                if let Some(id) = active_id {
                    if arg.eq_ignore_ascii_case("on") {
                        self.dispatch(AppAction::SetPlan { id, on: true });
                    } else if arg.eq_ignore_ascii_case("off") {
                        self.dispatch(AppAction::SetPlan { id, on: false });
                    } else {
                        self.run_named_action("toggle-plan");
                    }
                }
                true
            }
            "approve" => {
                if let Some(id) = active_id {
                    self.dispatch(AppAction::ApprovePlan(id));
                }
                true
            }
            "shell" => {
                if let Some(id) = active_id {
                    if !arg.is_empty() {
                        self.dispatch(AppAction::RunShell {
                            id,
                            command: arg.to_string(),
                            context: true,
                        });
                    } else {
                        self.app.push_notice("info", "Usage: /shell <command>");
                    }
                }
                true
            }
            "goal" => {
                if let Some(id) = active_id {
                    if let Some(ext_cmd) = self
                        .app
                        .server_meta
                        .extension_commands
                        .iter()
                        .find(|c| c.name.eq_ignore_ascii_case("goal"))
                        .cloned()
                    {
                        self.dispatch(AppAction::RunExtensionCommand {
                            id,
                            command_id: ext_cmd.id,
                            args: arg.to_string(),
                        });
                    } else if !arg.is_empty() {
                        self.dispatch(AppAction::Submit {
                            id,
                            text: format!("/goal {arg}"),
                            mode: self.app.send_mode,
                        });
                    } else {
                        self.app.push_notice("info", "Usage: /goal <test-command>");
                    }
                }
                true
            }
            "watch" => {
                if let Some(id) = active_id {
                    if let Some(ext_cmd) = self
                        .app
                        .server_meta
                        .extension_commands
                        .iter()
                        .find(|c| c.name.eq_ignore_ascii_case("watch"))
                        .cloned()
                    {
                        self.dispatch(AppAction::RunExtensionCommand {
                            id,
                            command_id: ext_cmd.id,
                            args: arg.to_string(),
                        });
                    } else if !arg.is_empty() {
                        self.dispatch(AppAction::Submit {
                            id,
                            text: format!("/watch {arg}"),
                            mode: self.app.send_mode,
                        });
                    } else {
                        self.app.push_notice("info", "Usage: /watch <pr-number>");
                    }
                }
                true
            }
            "turns" => {
                if let Some(id) = active_id {
                    let act = if arg.is_empty() { "take" } else { arg };
                    self.dispatch(AppAction::TurnsAction {
                        id,
                        action: act.to_string(),
                    });
                }
                true
            }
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
            "find" => {
                self.open_find(arg);
                true
            }
            "export" => {
                if let Some(id) = active_id {
                    self.send_command(BackendCommand::ExportMarkdown { id });
                }
                true
            }
            "invite" => {
                if !arg.is_empty() {
                    self.invite_role = arg.to_string();
                }
                self.open_overlay(Overlay::Invite);
                true
            }
            "people" => {
                self.open_overlay(Overlay::People);
                self.send_command(BackendCommand::ListUsers);
                true
            }
            "subagents" => {
                self.open_workspace_board(WorkspaceBoard::Subagents);
                true
            }
            "running" => {
                self.open_workspace_board(WorkspaceBoard::Running);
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
            "updates" => {
                self.run_named_action("updates");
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
            "files" => {
                self.open_inspector(InspectorTab::Files);
                true
            }
            "changes" => {
                self.open_inspector(InspectorTab::Changes);
                true
            }
            "chat" => {
                self.open_inspector(InspectorTab::People);
                true
            }
            "peeks" => {
                self.open_inspector(InspectorTab::Peeks);
                true
            }
            "branch" => {
                self.run_named_action("branch-picker");
                true
            }
            "theme" => {
                if arg.eq_ignore_ascii_case("desktop") {
                    self.select_theme_id("desktop");
                } else if !arg.is_empty()
                    && let Some((_, def)) = palette_by_id(arg)
                {
                    self.select_theme_id(def.id);
                } else {
                    self.open_launcher("#");
                }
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
            "shortcuts" => {
                self.open_overlay(Overlay::Shortcuts);
                true
            }
            "settings" => {
                self.run_named_action("settings");
                true
            }
            "extensions" => {
                self.run_named_action("extensions");
                true
            }
            "providers" => {
                self.run_named_action("providers");
                true
            }
            "usage" => {
                self.run_named_action("usage-spend");
                true
            }
            "memory" => {
                self.run_named_action("memory");
                true
            }
            "schedule" | "schedules" => {
                self.run_named_action("schedules");
                true
            }
            "background" => {
                self.run_named_action("background");
                true
            }
            "artifacts" => {
                self.run_named_action("artifacts");
                true
            }
            "hooks" => {
                self.run_named_action("hooks");
                true
            }
            "pip" => {
                self.run_named_action("toggle-pip");
                true
            }
            "browser" => {
                self.run_named_action("toggle-browser");
                true
            }
            "design" | "design-open" => {
                let target = if arg.is_empty() {
                    None
                } else {
                    Some(arg.to_string())
                };
                self.open_design_studio(target);
                true
            }
            "instructions" => {
                self.run_named_action("session-instructions");
                true
            }
            other => {
                // Check server-registered extension commands (`hello.server.extensionCommands`)
                if let Some(id) = active_id
                    && let Some(ext_cmd) = self
                        .app
                        .server_meta
                        .extension_commands
                        .iter()
                        .find(|c| c.name.eq_ignore_ascii_case(other))
                        .cloned()
                {
                    self.dispatch(AppAction::RunExtensionCommand {
                        id,
                        command_id: ext_cmd.id,
                        args: arg.to_string(),
                    });
                    true
                } else {
                    false
                }
            }
        }
    }
}
