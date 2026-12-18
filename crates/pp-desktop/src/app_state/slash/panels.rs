//! Slash commands that open panels, boards, and sheets.

use pp_protocol::types::ConversationId;
use pp_state::InspectorTab;

use crate::worker::BackendCommand;

use super::super::{DesktopState, Overlay, WorkspaceBoard};

impl DesktopState {
    /// Runs `cmd` when it is a command of this group. Returns `None` for other commands.
    pub(super) fn slash_panels(
        &mut self,
        cmd: &str,
        arg: &str,
        _active_id: Option<ConversationId>,
    ) -> Option<bool> {
        Some(match cmd {
            "find" => {
                self.open_find(arg);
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
            "shortcuts" => {
                self.open_overlay(Overlay::Shortcuts);
                true
            }
            "trust" => {
                self.open_overlay(Overlay::Trust);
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
            _ => return None,
        })
    }
}
