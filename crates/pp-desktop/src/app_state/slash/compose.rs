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
            _ => return None,
        })
    }
}
