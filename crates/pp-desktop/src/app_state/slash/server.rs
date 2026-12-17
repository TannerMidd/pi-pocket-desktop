//! Slash commands for server-wide settings: theme, settings, extensions, providers, usage, updates.

use pp_protocol::types::ConversationId;
use pp_state::palette_by_id;

use super::super::DesktopState;

impl DesktopState {
    /// Runs `cmd` when it is a command of this group. Returns `None` for other commands.
    pub(super) fn slash_server(
        &mut self,
        cmd: &str,
        arg: &str,
        _active_id: Option<ConversationId>,
    ) -> Option<bool> {
        Some(match cmd {
            "updates" => {
                self.run_named_action("updates");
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
            _ => return None,
        })
    }
}
