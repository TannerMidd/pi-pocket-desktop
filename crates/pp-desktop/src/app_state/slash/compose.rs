//! Slash commands that steer the agent turn: model, thinking, plan, shell, goal, watch, turns.

use pp_protocol::types::{ConversationId, ModelRef};
use pp_state::AppAction;

use super::super::DesktopState;

impl DesktopState {
    /// Runs `cmd` when it is a command of this group. Returns `None` for other commands.
    pub(super) fn slash_compose(
        &mut self,
        cmd: &str,
        arg: &str,
        active_id: Option<ConversationId>,
    ) -> Option<bool> {
        Some(match cmd {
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
            "cwd" => {
                if let Some(id) = active_id {
                    if arg.is_empty() {
                        crate::ui::overlays::new_session::folder_picker::open_change_folder(
                            self, id,
                        );
                        self.open_overlay(crate::app_state::Overlay::Worktree);
                    } else {
                        let resolved = if arg.starts_with('/') || arg.starts_with('~') {
                            arg.to_string()
                        } else {
                            let base = self
                                .app
                                .rooms
                                .get(&id)
                                .map(|r| {
                                    if !r.agent.cwd.is_empty() {
                                        r.agent.cwd.as_str()
                                    } else {
                                        r.header.cwd.as_str()
                                    }
                                })
                                .filter(|s| !s.is_empty())
                                .or(self.app.server_meta.default_cwd.as_deref())
                                .unwrap_or("~");
                            format!("{}/{}", base.trim_end_matches('/'), arg)
                        };
                        self.dispatch(AppAction::Configure {
                            id,
                            model: None,
                            thinking_level: None,
                            cwd: Some(resolved),
                        });
                    }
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
                        self.submit_text_via_send_path(
                            id,
                            format!("/goal {arg}"),
                            self.app.send_mode,
                        );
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
                        self.submit_text_via_send_path(
                            id,
                            format!("/watch {arg}"),
                            self.app.send_mode,
                        );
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
            _ => return None,
        })
    }
}
