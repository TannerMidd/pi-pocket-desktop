//! Slash commands typed in the composer.

use pp_state::AppAction;

use super::super::DesktopState;

mod compose;
mod panels;
mod server;
mod session;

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

        let cmd = cmd.as_str();

        if let Some(title) = self.app.off_feature(cmd) {
            let way = if self.app.user.role.eq_ignore_ascii_case("owner") {
                "Turn it on in Tools → Set up features."
            } else {
                "The owner can turn it on."
            };
            self.slash_keep_text = true;
            self.app
                .push_notice("info", format!("{title} is off, so /{cmd} does nothing. {way}"));
            return true;
        }

        // Command groups, in order. Each group returns `None` for a command it does not know.
        if let Some(handled) = self.slash_compose(cmd, arg, active_id) {
            return handled;
        }
        if let Some(handled) = self.slash_session(cmd, arg, active_id) {
            return handled;
        }
        if let Some(handled) = self.slash_panels(cmd, arg, active_id) {
            return handled;
        }
        if let Some(handled) = self.slash_server(cmd, arg, active_id) {
            return handled;
        }
        let other = cmd;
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
