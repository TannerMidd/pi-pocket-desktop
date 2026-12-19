//! Slash commands that steer the agent turn: model, thinking, plan, shell, goal, watch, turns.

use std::collections::HashSet;

use pp_protocol::types::{ConversationId, GoalState, ModelRef, ModelSummary, WatchState};
use pp_state::AppAction;

use crate::worker::BackendCommand;

use super::super::DesktopState;
use super::super::composer::SlashSendStart;

/// Models matching what someone typed: exact `provider/id`, `id`, or `name` first,
/// then every whitespace-separated word anywhere in `provider/id name` (`web/commands.js:121-141`).
fn find_models<'a>(models: &'a [ModelSummary], query: &str) -> Vec<&'a ModelSummary> {
    let mut seen: HashSet<(&str, &str)> = HashSet::with_capacity(models.len());
    let mut unique: Vec<&'a ModelSummary> = Vec::with_capacity(models.len());
    for m in models {
        if seen.insert((m.provider.as_str(), m.id.as_str())) {
            unique.push(m);
        }
    }

    let needle = query.to_ascii_lowercase();
    let exact: Vec<&'a ModelSummary> = unique
        .iter()
        .copied()
        .filter(|m| {
            format!("{}/{}", m.provider, m.id).eq_ignore_ascii_case(&needle)
                || m.id.eq_ignore_ascii_case(&needle)
                || m.name.eq_ignore_ascii_case(&needle)
        })
        .collect();
    if !exact.is_empty() {
        return exact;
    }

    let words: Vec<&str> = needle.split_whitespace().collect();
    unique
        .into_iter()
        .filter(|m| {
            let haystack = format!("{}/{} {}", m.provider, m.id, m.name).to_ascii_lowercase();
            words.iter().all(|word| haystack.contains(word))
        })
        .collect()
}

fn format_goal_summary(g: &GoalState) -> String {
    match g.status.as_str() {
        "met" if g.max > 0 => format!(
            "Goal done: {} passes (check {} of {}).",
            g.command, g.tries, g.max
        ),
        "met" => format!("Goal done: {} passes.", g.command),
        "gave-up" if g.max > 0 => format!(
            "Goal stopped: {} still fails after {} checks.",
            g.command, g.max
        ),
        "gave-up" => format!("Goal stopped: {} still fails.", g.command),
        _ if g.tries > 0 && g.max > 0 => format!(
            "Current goal: until {} passes (check {} of {} failed).",
            g.command, g.tries, g.max
        ),
        _ => format!("Current goal: until {} passes.", g.command),
    }
}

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
                if arg.is_empty() {
                    self.model_filter_edit.clear();
                    self.run_named_action("model-picker");
                    return Some(true);
                }

                let mut found: Vec<(String, String)> = find_models(&self.app.models, arg)
                    .into_iter()
                    .map(|m| (m.provider.clone(), m.id.clone()))
                    .collect();

                // The same model from several providers: keep the current provider (`web/commands.js:150-157`).
                if found.len() > 1 && found.iter().all(|(_, id)| id == &found[0].1) {
                    let current_provider = active_id
                        .and_then(|id| self.app.rooms.get(&id))
                        .and_then(|r| r.agent.model.as_ref())
                        .map(|m| m.provider.as_str());
                    if let Some(cur) = current_provider
                        && let Some(chosen) = found.iter().find(|(p, _)| p == cur).cloned()
                    {
                        found = vec![chosen];
                    }
                }

                if found.len() == 1 {
                    let (provider, model_id) = found.remove(0);
                    if let Some(id) = active_id {
                        self.dispatch(AppAction::Configure {
                            id,
                            model: Some(ModelRef { provider, model_id }),
                            thinking_level: None,
                            cwd: None,
                        });
                    } else {
                        self.app
                            .push_notice("info", "Open a session to switch models.");
                    }
                } else if found.is_empty()
                    && self.app.models.is_empty()
                    && let (Some(id), Some((provider, model_id))) = (active_id, arg.split_once('/'))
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
                    if found.is_empty() {
                        self.app
                            .push_notice("info", format!("No model matches “{arg}”."));
                        self.model_filter_edit.clear();
                    } else {
                        self.model_filter_edit.replace_text(arg);
                    }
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
            "until" => {
                if arg.is_empty() {
                    self.slash_keep_text = true;
                    self.app.push_notice(
                        "error",
                        "Say which command has to pass, such as /until npm test.",
                    );
                } else if let Some(id) = active_id {
                    self.set_goal_from_slash(id, arg, format!("/until {arg}"));
                } else {
                    self.slash_keep_text = true;
                    self.app.push_notice("info", "Open a session to set a goal.");
                }
                true
            }
            "goal" => {
                if let Some(id) = active_id {
                    if arg.is_empty() {
                        let msg = match self.app.rooms.get(&id).and_then(|r| r.goal.as_ref()) {
                            Some(g) => format_goal_summary(g),
                            None => "No goal is set for this session. Use /until <command> or /goal <command> to set one.".to_string(),
                        };
                        self.app.push_notice("info", msg);
                    } else {
                        self.set_goal_from_slash(id, arg, format!("/goal {arg}"));
                    }
                } else {
                    self.slash_keep_text = true;
                    self.app.push_notice("info", "Open a session to set a goal.");
                }
                true
            }
            "watch" => {
                if let Some(id) = active_id {
                    let raw = if arg.is_empty() {
                        "/watch".to_string()
                    } else {
                        format!("/watch {arg}")
                    };
                    let pr = (!arg.is_empty()).then(|| arg.to_string());
                    self.watch_pr_from_slash(id, pr, raw);
                } else {
                    self.slash_keep_text = true;
                    self.app
                        .push_notice("info", "Open a session to watch a pull request.");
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

    fn set_goal_from_slash(&mut self, id: ConversationId, command: &str, raw: String) {
        match self.begin_slash_send(id, raw) {
            SlashSendStart::Refused => {}
            SlashSendStart::Live(request_id) => {
                self.send_command(BackendCommand::SetGoal {
                    id,
                    command: command.to_string(),
                    request_id: Some(request_id),
                });
            }
            SlashSendStart::Demo => {
                let by = (!self.app.user.name.is_empty()).then(|| self.app.user.name.clone());
                self.app.rooms.entry(id).or_default().goal = Some(GoalState {
                    command: command.to_string(),
                    by,
                    status: "working".into(),
                    tries: 0,
                    max: 5,
                });
                self.app.push_notice(
                    "info",
                    format!(
                        "Pi keeps going until {command} passes, checked after each answer."
                    ),
                );
            }
        }
    }

    fn watch_pr_from_slash(&mut self, id: ConversationId, pr: Option<String>, raw: String) {
        match self.begin_slash_send(id, raw) {
            SlashSendStart::Refused => {}
            SlashSendStart::Live(request_id) => {
                self.send_command(BackendCommand::WatchPr {
                    id,
                    pr,
                    request_id: Some(request_id),
                });
            }
            SlashSendStart::Demo => {
                self.apply_demo_watch(id, pr.as_deref());
            }
        }
    }

    /// Starts watching a pull request from a UI button such as the session menu (`P-132`).
    pub(crate) fn watch_pr_from_action(&mut self, id: ConversationId, pr: Option<String>) {
        let live = !self.app.demo_mode && self.cmd_tx.is_some();
        if live && !self.app.connection.is_connected() {
            self.app.push_notice(
                "error",
                "You appear to be offline. Try again once the server is back.",
            );
            return;
        }
        if live {
            self.send_command(BackendCommand::WatchPr {
                id,
                pr,
                request_id: None,
            });
        } else {
            self.apply_demo_watch(id, pr.as_deref());
        }
    }

    /// Drops or dismisses the active session's goal (`POST /api/c/:id/goal { clear: true }`, P-130).
    pub(crate) fn clear_goal(&mut self, id: ConversationId) {
        let live = !self.app.demo_mode && self.cmd_tx.is_some();
        if live && !self.app.connection.is_connected() {
            self.app.push_notice(
                "error",
                "You appear to be offline. Try again once the server is back.",
            );
            return;
        }
        if live {
            self.send_command(BackendCommand::ClearGoal { id });
        } else if let Some(room) = self.app.rooms.get_mut(&id) {
            room.goal = None;
        }
    }

    /// Stops or dismisses the active session's pull request watch (`POST /api/c/:id/watch { stop: true }`, P-132).
    pub(crate) fn unwatch_pr(&mut self, id: ConversationId) {
        let live = !self.app.demo_mode && self.cmd_tx.is_some();
        if live && !self.app.connection.is_connected() {
            self.app.push_notice(
                "error",
                "You appear to be offline. Try again once the server is back.",
            );
            return;
        }
        if live {
            self.send_command(BackendCommand::UnwatchPr { id });
        } else if let Some(room) = self.app.rooms.get_mut(&id) {
            room.watch = None;
        }
    }

    fn apply_demo_watch(&mut self, id: ConversationId, pr: Option<&str>) {
        let number = pr
            .and_then(|raw| raw.trim().trim_start_matches('#').parse::<u64>().ok())
            .unwrap_or(1);
        self.app.rooms.entry(id).or_default().watch = Some(WatchState {
            number,
            url: String::new(),
            title: String::new(),
            status: "watching".into(),
            ..Default::default()
        });
        self.app.push_notice(
            "info",
            format!(
                "Watching PR #{number}: Pi hears when its checks fail, it has conflicts, or reviewers comment, until it is merged."
            ),
        );
    }
}
