//! Native desktop port of the `pocket-relay` extension sheet (B3-32a + B3-32b: P-230).
//!
//! Displays configured relay connectors (Discord, Telegram, Slack, Matrix, RSS, HTTP), their
//! live connection status and errors, on/off toggles, inline-confirmed delete, and Add / Edit
//! connector forms.

mod form;
mod list;

use std::collections::{HashMap, HashSet};

use pp_protocol::types::{
    RelayConnectorKind, RelayConnectorStatus, RelayConnectorView, RelayConnectorsResponse,
};
use pp_state::ActiveModal;
use rune::{El, Icon, row};
use rune_kit::Kit;
use serde_json::Value;

use crate::app_state::DesktopState;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;
use crate::ui::sheets_settings::widgets::badge_pill;
use crate::ui::sidebar::{ToolTrailing, render_tool_row};
use crate::worker::BackendCommand;

pub(crate) use form::{RelayFormState, RelaySheetView};

/// Renders the Relay sheet modal card (`ActiveModal::Relay`), switching between the connector
/// list, kind picker, and Add / Edit form.
pub fn render_relay_modal(s: &DesktopState, k: &Kit) -> El {
    match &s.relay_ui.view {
        RelaySheetView::List => list::render_relay_list_modal(s, k),
        RelaySheetView::PickKind => form::render_kind_picker_modal(s, k),
        RelaySheetView::Form(form) => form::render_form_modal(s, form, k),
    }
}

/// Radio-tower icon matching `pi-pocket/src/server/extensions/pocket-relay/index.js:7`.
pub(crate) static RELAY_ICON: Icon = Icon {
    name: "relay",
    view: 24.0,
    body: r#"<path d="M4.9 16.1C1 12.2 1 5.8 4.9 1.9 M7.8 4.7a6.14 6.14 0 0 0-.8 7.5 M10 9a2 2 0 1 0 4 0 2 2 0 1 0-4 0 M16.2 4.8c2 2 2.26 5.11.8 7.47 M19.1 1.9a9.96 9.96 0 0 1 0 14.1 M9.5 18h5 M8 22l4-11 4 11" fill="none" stroke="currentColor" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

/// Menu hint badge computed from the loaded connectors (`pocket-relay/index.js:106-112`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RelayMenuHint {
    pub label: String,
    pub is_error: bool,
}

/// UI and cached server state for the Relay sheet, stored behind `Box` on `DesktopState`.
#[derive(Debug, Default)]
pub(crate) struct RelaySheetState {
    pub data: Option<RelayConnectorsResponse>,
    pub loading: bool,
    pub load_error: Option<String>,
    /// Connector id currently awaiting inline delete confirmation.
    pub confirm_delete_id: Option<String>,
    /// Connector ids with an in-flight toggle or delete request.
    pub busy_ids: HashSet<String>,
    /// Per-connector error text from a failed toggle or delete request.
    pub row_errors: HashMap<String, String>,
    /// Active view inside the Relay sheet (list, kind picker, or Add / Edit form).
    pub view: RelaySheetView,
}

impl RelaySheetState {
    /// Returns `"N failed"` when any connector is broken (`failed`, `stopped`, `no-connector`),
    /// else `"N on"` when any connector is enabled, else `None` (`pocket-relay/index.js:106-112`).
    pub(crate) fn menu_hint(&self) -> Option<RelayMenuHint> {
        let all = &self.data.as_ref()?.connectors;
        let broken = all
            .iter()
            .filter(|c| {
                matches!(
                    c.status.state.as_str(),
                    "failed" | "stopped" | "no-connector"
                )
            })
            .count();
        if broken > 0 {
            return Some(RelayMenuHint {
                label: format!("{broken} failed"),
                is_error: true,
            });
        }
        let on = all.iter().filter(|c| c.enabled).count();
        if on > 0 {
            return Some(RelayMenuHint {
                label: format!("{on} on"),
                is_error: false,
            });
        }
        None
    }

    /// Replaces a connector in place by `id`, or appends it if new (`pocket-relay/index.js:116-129`).
    pub(crate) fn upsert(&mut self, connector: RelayConnectorView) {
        let Some(data) = self.data.as_mut() else {
            return;
        };
        if let Some(existing) = data.connectors.iter_mut().find(|c| c.id == connector.id) {
            *existing = connector;
        } else {
            data.connectors.push(connector);
        }
    }

    /// Removes a connector by `id` and clears any transient state for it (`pocket-relay/index.js:131-135`).
    pub(crate) fn drop_connector(&mut self, id: &str) {
        if let Some(data) = self.data.as_mut() {
            data.connectors.retain(|c| c.id != id);
        }
        if self.confirm_delete_id.as_deref() == Some(id) {
            self.confirm_delete_id = None;
        }
        self.busy_ids.remove(id);
        self.row_errors.remove(id);
    }

    /// Applies an SSE `status` update to an existing connector (`pocket-relay/index.js:160-166`).
    pub(crate) fn apply_status_event(&mut self, id: &str, status: RelayConnectorStatus) {
        let Some(data) = self.data.as_mut() else {
            return;
        };
        if let Some(connector) = data.connectors.iter_mut().find(|c| c.id == id) {
            connector.status = status;
        }
    }

    /// Drops `confirm_delete_id` if the referenced connector no longer exists after a reload.
    pub(crate) fn prune_confirm(&mut self) {
        let Some(id) = self.confirm_delete_id.as_deref() else {
            return;
        };
        let still_exists = self
            .data
            .as_ref()
            .is_some_and(|d| d.connectors.iter().any(|c| c.id == id));
        if !still_exists {
            self.confirm_delete_id = None;
        }
    }

    /// Returns to the connector list view.
    pub(crate) fn close_form(&mut self) {
        self.view = RelaySheetView::List;
    }

    /// Opens the kind picker view to add a new connector.
    pub(crate) fn open_kind_picker(&mut self) {
        self.confirm_delete_id = None;
        self.view = RelaySheetView::PickKind;
    }

    /// Opens the Edit form for `connector` (never populating secret values).
    pub(crate) fn open_edit_form(
        &mut self,
        connector: &RelayConnectorView,
        kind: Option<&RelayConnectorKind>,
    ) {
        self.confirm_delete_id = None;
        self.view = RelaySheetView::Form(Box::new(RelayFormState::for_edit(connector, kind)));
    }

    /// Records a server save/delete error on the active form and re-enables saving.
    pub(crate) fn set_form_error(&mut self, error: String) {
        if let RelaySheetView::Form(form) = &mut self.view {
            form.saving = false;
            form.save_error = Some(error);
        }
    }

    /// Returns true if the active Edit form is currently editing `id`.
    pub(crate) fn is_editing(&self, id: &str) -> bool {
        matches!(
            &self.view,
            RelaySheetView::Form(form) if form.editing_id.as_deref() == Some(id)
        )
    }
}

/// Returns whether the Relay entry point is available for the current user and server.
///
/// Matches `pocket-relay.ts:159`: `web.client("pocket-relay", { access: "owner" })`.
pub(crate) fn relay_available(s: &DesktopState) -> bool {
    if !s.app.user.role.eq_ignore_ascii_case("owner")
        || !crate::ui::server_compat::server_feature_available(
            s,
            crate::ui::server_compat::ServerFeature::PocketRelay,
        )
    {
        return false;
    }
    s.app
        .server_meta
        .ui
        .iter()
        .any(|m| m.module == "pocket-relay")
        || crate::app_state::has_extension_named(&s.app.server_meta.extensions, "relay")
        || s.relay_ui.data.is_some()
}

/// Opens the Relay modal sheet and requests a fresh connector list (`pocket-relay/index.js:309-311`).
pub(crate) fn open_relay_sheet(st: &mut DesktopState) {
    st.app.active_modal = Some(ActiveModal::Relay);
    st.relay_ui.view = RelaySheetView::List;
    st.relay_ui.confirm_delete_id = None;
    st.relay_ui.load_error = None;
    if st.relay_ui.data.is_none() {
        st.relay_ui.loading = true;
    }
    st.send_command(BackendCommand::LoadRelayConnectors);
}

/// Handles `ext` SSE events emitted by `pocket-relay` (`changed` and `status`).
pub(crate) fn handle_relay_ext_event(st: &mut DesktopState, event: &str, data: &Value) {
    match event {
        "changed" => {
            st.send_command(BackendCommand::LoadRelayConnectors);
        }
        "status" => {
            if let Some(id) = data.get("id").and_then(Value::as_str)
                && let Some(status_val) = data.get("status")
                && let Ok(status) = serde_json::from_value::<RelayConnectorStatus>(status_val.clone())
            {
                st.relay_ui.apply_status_event(id, status);
            }
        }
        _ => {}
    }
}

/// Compact memo key for the Tools sidebar row so hint and availability updates repaint it.
pub(crate) fn relay_sidebar_memo_key(s: &DesktopState) -> (bool, Option<(String, bool)>) {
    let available = relay_available(s);
    let hint = s
        .relay_ui
        .menu_hint()
        .map(|h| (h.label, h.is_error));
    (available, hint)
}

/// Renders the trailing hint pill + chevron for the Relay row in the Session & App menu.
pub(crate) fn render_relay_menu_trailing(
    hint: Option<&RelayMenuHint>,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let mut trailing = row().gap(6.0).items_center();
    if let Some(h) = hint {
        let (fg, bg) = if h.is_error {
            (t.err, t.err_soft)
        } else {
            (t.brand, t.brand_soft)
        };
        trailing = trailing.child(badge_pill(&h.label, fg, bg, k, t).key("smenu-relay-hint"));
    }
    trailing.child(icons::svg(&icons::CHEVRON_RIGHT, 13.0, t.faint).a11y_hidden())
}

/// Renders the Relay row in the sidebar Tools page with its `"N on"` / `"N failed"` hint pill.
pub(crate) fn render_relay_tool_row(s: &DesktopState, t: &PocketTokens) -> Option<El> {
    if !relay_available(s) {
        return None;
    }
    let trailing = match s.relay_ui.menu_hint() {
        Some(h) => ToolTrailing::Mode(h.label),
        None => ToolTrailing::None,
    };
    Some(render_tool_row(
        "tool-relay",
        &RELAY_ICON,
        "Relay",
        "Connect Discord, Telegram, Slack & more",
        trailing,
        t,
        |st: &mut DesktopState| st.run_named_action("relay"),
    ))
}
