//! Server access mode, invite QR code, and invites.

use crate::worker::BackendCommand;

use super::DesktopState;

impl DesktopState {
    /// Returns the effective server access mode (`"local"`, `"lan"`, `"cloudflare"`,
    /// `"tailscale"`, or `"tailscale-serve"`), preferring server-reported access metadata.
    pub fn effective_access_mode(&self) -> &str {
        if let Some(mode) = self
            .app
            .active_invite
            .as_ref()
            .and_then(|inv| inv.access.as_ref())
            .map(|a| a.mode.as_str())
            .filter(|m| !m.is_empty())
        {
            return mode;
        }
        if let Some(mode) = self
            .app
            .server_meta
            .access
            .as_ref()
            .map(|a| a.mode.as_str())
            .filter(|m| !m.is_empty())
        {
            return mode;
        }
        self.access_mode.as_str()
    }

    /// Returns the active public/tunnel/tailnet URL reported by the server, if any.
    pub fn effective_access_url(&self) -> Option<&str> {
        self.app
            .active_invite
            .as_ref()
            .and_then(|inv| inv.access.as_ref())
            .and_then(|a| a.url.as_deref())
            .filter(|u| !u.is_empty())
            .or_else(|| {
                self.app
                    .server_meta
                    .access
                    .as_ref()
                    .and_then(|a| a.url.as_deref())
                    .filter(|u| !u.is_empty())
            })
    }

    /// Rasterizes and caches the QR code [`Pixels`] for `self.app.active_invite`.
    pub fn sync_invite_qr(&mut self) {
        let Some(inv) = self.app.active_invite.as_ref() else {
            self.invite_qr_pixels = None;
            return;
        };
        if self
            .invite_qr_pixels
            .as_ref()
            .is_some_and(|(code, _)| code == &inv.code)
        {
            return;
        }
        self.invite_qr_pixels = inv
            .svg
            .as_deref()
            .and_then(crate::qr::qr_svg_to_pixels)
            .map(|px| (inv.code.clone(), px));
    }

    /// Whether the connected server has collaboration mode enabled (`server.collab >= 2`,
    /// matching `web/people-state.js` `collab()`).
    pub fn is_collab_mode(&self) -> bool {
        self.app
            .server_meta
            .extra
            .get("collab")
            .and_then(|v| v.as_u64())
            .unwrap_or(0)
            >= 2
    }

    /// Sends a `CreateInvite` request matching the current Invite dialog settings.
    ///
    /// Matches `web/sheets/people.js`:
    /// - Owner device pairing (`as_owner` for an owner): `{ role: "owner" }`.
    /// - Collaboration mode (`server.collab >= 2`): `{ role, session?, minutes }`.
    /// - Outside collaboration mode: `{ minutes }` only (X-15).
    pub fn create_current_invite(&mut self) {
        let is_owner = self.app.user.role.eq_ignore_ascii_case("owner");
        let as_owner = self.invite_as_owner && is_owner;
        let (role, session, minutes) = if as_owner {
            (Some("owner".to_string()), None, None)
        } else if self.is_collab_mode() {
            let session = if self.invite_scope_session {
                self.app.active_session
            } else {
                None
            };
            (
                Some(self.invite_role.clone()),
                session,
                Some(self.invite_minutes),
            )
        } else {
            (None, None, Some(self.invite_minutes))
        };
        self.send_command(BackendCommand::CreateInvite {
            role,
            session,
            minutes,
        });
    }

    /// Asks the worker to restart the managed local server with `--access <mode>`. The choice is
    /// for this run only: it is not saved for the next launch (SEC-01).
    pub fn request_access_mode_switch(
        &mut self,
        mode: impl Into<String>,
        regenerate_invite: bool,
    ) {
        let mode = mode.into();
        if !pp_protocol::types::is_valid_access_mode(&mode) {
            self.app
                .push_notice("error", format!("Unsupported access mode: {mode}"));
            return;
        }
        self.access_mode = mode.clone();
        self.access_switching = true;
        self.access_switch_from_connect = false;
        self.access_switch_error = None;
        self.regenerate_invite_on_hello = regenerate_invite;
        self.send_command(BackendCommand::SwitchAccessMode { mode });
    }

    /// An access switch from the chips of the Connect dialog (SL-01). While a connection works,
    /// a close of the dialog stops the switch ([`Self::end_connect_try_if_closed`]).
    pub fn request_access_mode_switch_in_connect(&mut self, mode: impl Into<String>) {
        self.request_access_mode_switch(mode, false);
        self.access_switch_from_connect = self.access_switching
            && self.app.connection.is_connected()
            && self.app.connection_id.is_some();
    }
}
