//! Declarative native extension slots across the desktop shell.
//!
//! Covers the native/declarative half of:
//! - P-167: Extension menu rows (`pocket.menu`) in the session menu.
//! - P-009: Session row extension action buttons (`pocket.sessionAction` with `row: true`).
//! - P-013: Select bar extension actions (`pocket.sessionAction`).
//! - P-147: Composer toolbar slot items, layout order, and extension buttons.
//!
//! Third-party browser modules run JavaScript in the web app (`web/extension-ui.js`) without a
//! declarative manifest from the server, so the desktop populates each slot from its native
//! built-in ports, server-declared `ServerMeta::extension_commands`, and `ServerMeta::ui` entries.

use std::collections::BTreeSet;

use pp_protocol::types::{ConversationId, ExtensionCommandInfo, SessionListItem};
use pp_state::{AppAction, Slot};
use rune::Icon;

use crate::app_state::{DesktopState, Overlay, has_extension_named};
use crate::ui::boards::can_steer;
use crate::ui::overlays::is_owner;
use crate::ui::server_compat::{ServerFeature, server_feature_available};
use crate::worker::BackendCommand;

use super::classifier_hub::classifier_hub_available;
use super::{OPEN_IN_WEB_LABEL, unsupported_modules};

// ---------------------------------------------------------------------------
// P-167: Extension Menu Rows (`pocket.menu`)
// ---------------------------------------------------------------------------

/// Action triggered when an extension menu row in the Session & App menu is activated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ExtMenuAction {
    /// Runs a native named/parity action id (such as `"classifier-hub"`).
    NativeAction(&'static str),
    /// Runs a server-declared extension slash command, or prefills it in the composer when
    /// it requires arguments (`<arg>` syntax).
    ExtensionCommand {
        command_id: String,
        name: String,
        prefill_only: bool,
    },
    /// Opens the current session (or `/`) in the web app for an extension whose UI runs only
    /// as browser JavaScript.
    OpenInWebApp,
}

/// One extension-contributed row in the Session & App menu (`session_menu.rs`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ExtMenuItem {
    /// Unique focus/element key suffix (prefixed with `smenu-ext-` by the menu).
    pub key_slug: String,
    pub label: String,
    pub desc: String,
    /// Optional trailing hint pill (for example `"Web"` or `"/cmd"`).
    pub hint: Option<String>,
    pub action: ExtMenuAction,
}

/// Whether `args` declares a required argument placeholder (`<…>` rather than optional `[…]`).
fn command_requires_args(args: Option<&str>) -> bool {
    args.is_some_and(|raw| {
        let trimmed = raw.trim();
        !trimmed.is_empty() && trimmed.contains('<')
    })
}

/// Session-scoped declarative extension rows for the "THIS SESSION" column (P-167).
///
/// Mirrors `web/sheets/menu.js:490`: server-declared conversation-scoped extension commands
/// appear in the session column when a session is open and this user can steer it.
pub(crate) fn session_menu_items(
    s: &DesktopState,
    has_session: bool,
    is_session: bool,
    steer: bool,
) -> Vec<ExtMenuItem> {
    if !has_session || !is_session || !steer {
        return Vec::new();
    }
    s.app
        .server_meta
        .extension_commands
        .iter()
        .filter(|cmd| !cmd.name.trim().is_empty())
        .filter(|cmd| cmd.scope.is_empty() || cmd.scope == "conversation")
        .map(menu_item_for_command)
        .collect()
}

/// App-scoped declarative extension rows for the "APP & SERVER" column (P-167).
///
/// Includes:
/// - Native built-in extension menu rows not already hard-coded (`Classifier Hub`, P-271).
/// - Global-scoped server-declared extension commands (when a session is open to run them on).
/// - Unsupported third-party `ServerMeta::ui` modules, with an "Open in web app" fallback row.
pub(crate) fn app_menu_items(s: &DesktopState, has_session: bool, steer: bool) -> Vec<ExtMenuItem> {
    let mut items = Vec::new();

    if classifier_hub_available(s) {
        items.push(ExtMenuItem {
            key_slug: "classifier-hub".to_string(),
            label: "Classifier Hub".to_string(),
            desc: "Classifier activity and verdicts".to_string(),
            hint: None,
            action: ExtMenuAction::NativeAction("classifier-hub"),
        });
    }

    if has_session && steer {
        for cmd in s
            .app
            .server_meta
            .extension_commands
            .iter()
            .filter(|cmd| !cmd.name.trim().is_empty())
            .filter(|cmd| !cmd.scope.is_empty() && cmd.scope != "conversation")
        {
            items.push(menu_item_for_command(cmd));
        }
    }

    for module in unsupported_modules(&s.app.server_meta.ui) {
        items.push(ExtMenuItem {
            key_slug: format!("web-{}", sanitize_key_slug(&module.module)),
            label: module.title,
            desc: format!("{OPEN_IN_WEB_LABEL} · browser extension"),
            hint: Some("Web".to_string()),
            action: ExtMenuAction::OpenInWebApp,
        });
    }

    items
}

fn menu_item_for_command(cmd: &ExtensionCommandInfo) -> ExtMenuItem {
    let name = cmd.name.trim();
    let desc = if cmd.description.trim().is_empty() {
        match cmd.args.as_deref().map(str::trim).filter(|a| !a.is_empty()) {
            Some(args) => format!("/{name} {args}"),
            None => format!("Run extension command /{name}"),
        }
    } else {
        cmd.description.trim().to_string()
    };
    ExtMenuItem {
        key_slug: format!("cmd-{}", sanitize_key_slug(name)),
        label: format!("/{name}"),
        desc,
        hint: None,
        action: ExtMenuAction::ExtensionCommand {
            command_id: cmd.id.clone(),
            name: name.to_string(),
            prefill_only: command_requires_args(cmd.args.as_deref()),
        },
    }
}

/// Executes an `ExtMenuAction` after closing the Session & App menu.
pub(crate) fn run_ext_menu_action(st: &mut DesktopState, action: &ExtMenuAction) {
    match action {
        ExtMenuAction::NativeAction(action_id) => {
            crate::ui::overlays::run_parity_or_named_action(st, action_id);
        }
        ExtMenuAction::ExtensionCommand {
            command_id,
            name,
            prefill_only,
        } => {
            if *prefill_only {
                st.insert_into_composer(format!("/{name} "));
            } else if let Some(conv_id) = st.app.active_session {
                st.dispatch(AppAction::RunExtensionCommand {
                    id: conv_id,
                    command_id: command_id.clone(),
                    args: String::new(),
                });
            } else {
                st.app
                    .push_notice("info", format!("Open a session to run /{name}."));
            }
        }
        ExtMenuAction::OpenInWebApp => {
            super::open_in_web_app(st);
        }
    }
}

// ---------------------------------------------------------------------------
// P-009 & P-013: Session Row Actions & Select-Bar Extension Actions
// ---------------------------------------------------------------------------

/// Maximum number of extension row action buttons shown on one session row (`web/sessions.js:1086`).
pub(crate) const ROW_ACTIONS_MAX: usize = 2;

/// Native action kind for a session row or bulk-select extension action.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SessionExtActionKind {
    EditTags,
    CleanUp,
    #[cfg(test)]
    TestAction(&'static str),
}

/// One extension action that can appear in the sidebar select bar (P-013) or on a session row (P-009).
#[derive(Debug, Clone, Copy)]
pub(crate) struct SessionExtAction {
    pub key: &'static str,
    pub label: &'static str,
    pub title: &'static str,
    pub module: &'static str,
    pub danger: bool,
    /// When `true`, viewers may use this action (`spec.access === "view"`, `web/extension-ui.js:2551`).
    pub allow_viewer: bool,
    /// When `true`, also shows as a compact icon button on each session row (`pocket.sessionAction` `row: true`).
    pub show_on_row: bool,
    pub icon: &'static Icon,
    pub kind: SessionExtActionKind,
}

impl SessionExtAction {
    /// Tooltip matching `web/sessions.js:4031` (`"{title} ({module})"`).
    pub(crate) fn select_bar_tooltip(&self) -> String {
        format!("{} ({})", self.title, self.module)
    }
}

fn extension_slot_enabled(s: &DesktopState, slug: &str) -> bool {
    // UI-only built-ins (`session-tags`, `session-cleanup`) are advertised in `server.ui`, not
    // `server.extensions`. When `server.ui` is populated, check it (or `server.extensions` if a
    // caller listed the module there); when `server.ui` is empty (demo/offline), allow built-ins.
    if s.app.server_meta.ui.is_empty() {
        return true;
    }
    s.app.server_meta.ui.iter().any(|m| m.module == slug)
        || has_extension_named(&s.app.server_meta.extensions, slug)
}

/// Native extension actions shown in the sidebar multi-select bar (P-013).
///
/// Mirrors `web/sessions.js:4027-4039` and `web/extension-ui.js:2547-2568`:
/// - `session-tags` ("Tags"): requires `can_steer` and `session-tags` enabled.
/// - `session-cleanup` ("Clean up"): owner-only and requires `ServerFeature::SessionCleanup`
///   and `session-cleanup` enabled.
pub(crate) fn session_select_actions(s: &DesktopState) -> Vec<SessionExtAction> {
    let steer = can_steer(s);
    let mut out = Vec::with_capacity(2);

    if steer && extension_slot_enabled(s, "session-tags") {
        out.push(SessionExtAction {
            key: "select-bar-tags",
            label: "Tags",
            title: "Edit tags",
            module: "Session tags",
            danger: false,
            allow_viewer: false,
            show_on_row: false,
            icon: &crate::ui::icons::TAG,
            kind: SessionExtActionKind::EditTags,
        });
    }

    if is_owner(s)
        && server_feature_available(s, ServerFeature::SessionCleanup)
        && extension_slot_enabled(s, "session-cleanup")
    {
        out.push(SessionExtAction {
            key: "select-bar-cleanup",
            label: "Clean up",
            title: "Remove and clean up",
            module: "Session cleanup",
            danger: true,
            allow_viewer: false,
            show_on_row: false,
            icon: &crate::ui::icons::TRASH,
            kind: SessionExtActionKind::CleanUp,
        });
    }

    out
}

/// Filters `actions` into the row action buttons shown on `sess` in `slot` (P-009).
///
/// Mirrors `web/sessions.js:1086, 1397-1398` and `web/extension-ui.js:2551`:
/// - Never shows row actions in `Slot::Needs` (where Review / Dismiss sit).
/// - Respects `can_steer || action.allow_viewer`.
/// - Keeps only `show_on_row` actions, capped at [`ROW_ACTIONS_MAX`] (2).
pub(crate) fn filter_session_row_actions(
    actions: &[SessionExtAction],
    slot: Option<Slot>,
    steer: bool,
) -> Vec<SessionExtAction> {
    if slot == Some(Slot::Needs) {
        return Vec::new();
    }
    actions
        .iter()
        .copied()
        .filter(|action| action.show_on_row && (steer || action.allow_viewer))
        .take(ROW_ACTIONS_MAX)
        .collect()
}

/// Extension row action buttons for `sess` in `slot` (P-009).
///
/// Built-in extensions in Pi Pocket 0.36.1 (`session-tags`, `session-cleanup`) keep `row: false`
/// on the web, so this returns empty on stock servers unless a native port or test registers a
/// `show_on_row` action.
pub(crate) fn session_row_actions(
    s: &DesktopState,
    _sess: &SessionListItem,
    slot: Option<Slot>,
) -> Vec<SessionExtAction> {
    #[cfg(test)]
    if let Some(injected) = test_row_actions_override() {
        return filter_session_row_actions(&injected, slot, can_steer(s));
    }
    let actions = session_select_actions(s);
    filter_session_row_actions(&actions, slot, can_steer(s))
}

/// Runs a [`SessionExtActionKind`] on `ids` (called by both row actions and the select bar).
pub(crate) fn run_session_ext_action(
    st: &mut DesktopState,
    kind: SessionExtActionKind,
    ids: Vec<ConversationId>,
) {
    match kind {
        SessionExtActionKind::EditTags => {
            st.tag_edit_ids = ids;
            st.tag_edit_input.clear();
            st.open_overlay(Overlay::EditTags);
        }
        SessionExtActionKind::CleanUp => {
            st.open_overlay(Overlay::SessionCleanup);
            st.send_command(BackendCommand::CleanupPlan {
                ids: Some(ids),
                older_than_days: None,
            });
            st.send_command(BackendCommand::CleanupJob);
        }
        #[cfg(test)]
        SessionExtActionKind::TestAction(name) => {
            let joined = ids.iter().map(u64::to_string).collect::<Vec<_>>().join(",");
            st.app
                .push_notice("info", format!("row-action:{name}:{joined}"));
        }
    }
}

// ---------------------------------------------------------------------------
// P-147: Composer Slot Items & Layout Order (`web/slots.js` `"composer"`)
// ---------------------------------------------------------------------------

/// Fold priority of an item in the composer toolbar (`web/composer-more.js:15`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum ComposerFold {
    /// Never folds (the model chip stays on the toolbar).
    Never,
    /// Folds first when the toolbar gets narrow (`Plan`, `History`, `Compact`, extension buttons).
    First,
    /// Folds only when even tighter to protect the model name (`Attach`).
    Second,
}

/// One native or extension item in the left-side composer slot (`web/slots.js` `"composer"`).
#[derive(Debug, Clone)]
#[allow(dead_code)]
pub(crate) struct ComposerSlotItem {
    /// Stable slot id (`"core:attach"`, `"core:model"`, `"core:plan"`, `"core:history"`,
    /// `"core:compact"`, or `"ext:<module>:<id>"`).
    pub id: String,
    pub label: String,
    pub order: u16,
    pub fixed: bool,
    pub fold: ComposerFold,
    /// Native extension action details when `id` starts with `"ext:"`.
    pub ext_button: Option<ExtComposerButton>,
}

/// Declarative descriptor for a native extension button in the composer toolbar (P-147).
#[derive(Debug, Clone)]
pub(crate) struct ExtComposerButton {
    pub module: String,
    pub title: String,
    pub icon: &'static Icon,
    pub toggle: bool,
    pub on: bool,
    pub badge: Option<String>,
    pub action: ExtComposerAction,
}

/// Action executed when a native extension composer button is pressed.
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(dead_code)]
pub(crate) enum ExtComposerAction {
    NativeAction(&'static str),
    #[cfg(test)]
    TestNotice(&'static str),
}

/// One item in the arranged composer slot (`arranged_composer_slot`), carrying user visibility.
#[derive(Debug, Clone)]
pub(crate) struct ArrangedComposerItem {
    pub item: ComposerSlotItem,
    pub hidden: bool,
}

/// Default core items of the desktop composer toolbar, in web order (`web/composer.js:2744-2820`).
pub(crate) fn core_composer_items() -> Vec<ComposerSlotItem> {
    vec![
        ComposerSlotItem {
            id: "core:attach".to_string(),
            label: "Attach files".to_string(),
            order: 200,
            fixed: false,
            fold: ComposerFold::Second,
            ext_button: None,
        },
        ComposerSlotItem {
            id: "core:model".to_string(),
            label: "Model".to_string(),
            order: 300,
            fixed: true,
            fold: ComposerFold::Never,
            ext_button: None,
        },
        ComposerSlotItem {
            id: "core:plan".to_string(),
            label: "Plan".to_string(),
            order: 400,
            fixed: false,
            fold: ComposerFold::First,
            ext_button: None,
        },
        ComposerSlotItem {
            id: "core:history".to_string(),
            label: "Prompt history".to_string(),
            order: 450,
            fixed: false,
            fold: ComposerFold::First,
            ext_button: None,
        },
        ComposerSlotItem {
            id: "core:compact".to_string(),
            label: "Compact context".to_string(),
            order: 480,
            fixed: false,
            fold: ComposerFold::First,
            ext_button: None,
        },
    ]
}

/// Native extension buttons in the composer slot (`order: 500`, `web/slots.js:14`).
///
/// Built-in extensions in Pi Pocket 0.36.1 register no `pocket.composerButton`, so this is empty
/// on stock servers unless a native port or test registers one.
pub(crate) fn extension_composer_items(_s: &DesktopState) -> Vec<ComposerSlotItem> {
    #[cfg(test)]
    if let Some(injected) = test_composer_buttons_override() {
        return injected;
    }
    Vec::new()
}

/// Arranges core + extension composer slot items according to user `order` and `hidden` prefs
/// (`web/slots.js:55-64, 113-151`).
///
/// Fixed items (`core:model`) stay in their default position and cannot be hidden. Named ids in
/// `custom_order` permute only the slots they occupy, so newly added extension buttons keep
/// their default place.
pub(crate) fn arranged_composer_slot(
    custom_order: &[String],
    hidden: &BTreeSet<String>,
    ext_items: Vec<ComposerSlotItem>,
) -> Vec<ArrangedComposerItem> {
    let mut all = core_composer_items();
    all.extend(ext_items);

    let mut indexed: Vec<(usize, ComposerSlotItem)> = all.into_iter().enumerate().collect();
    indexed.sort_by_key(|(idx, item)| (item.order, *idx));
    let list: Vec<ComposerSlotItem> = indexed.into_iter().map(|(_, item)| item).collect();

    let fixed_positions: Vec<(usize, ComposerSlotItem)> = list
        .iter()
        .enumerate()
        .filter(|(_, item)| item.fixed)
        .map(|(idx, item)| (idx, item.clone()))
        .collect();

    let mut movable: Vec<ComposerSlotItem> = list.into_iter().filter(|item| !item.fixed).collect();

    // `reorder` from `web/slots.js:55-64`: deduplicate `custom_order`, collect matching movable
    // items, then fill the exact indices they already occupy in the new order.
    let mut seen = BTreeSet::new();
    let named: Vec<ComposerSlotItem> = custom_order
        .iter()
        .filter(|id| seen.insert((*id).as_str()))
        .filter_map(|id| movable.iter().find(|item| &item.id == id).cloned())
        .collect();
    let named_ids: BTreeSet<String> = named.iter().map(|item| item.id.clone()).collect();
    let mut next_named = named.into_iter();
    for slot in &mut movable {
        if named_ids.contains(&slot.id)
            && let Some(replacement) = next_named.next()
        {
            *slot = replacement;
        }
    }

    for (idx, fixed_item) in fixed_positions {
        let at = idx.min(movable.len());
        movable.insert(at, fixed_item);
    }

    movable
        .into_iter()
        .map(|item| {
            let is_hidden = !item.fixed && hidden.contains(&item.id);
            ArrangedComposerItem {
                item,
                hidden: is_hidden,
            }
        })
        .collect()
}

/// Returns true when the user has customized composer toolbar order or visibility (`web/slots.js`).
pub(crate) fn has_custom_composer_layout(
    custom_order: &[String],
    hidden: &BTreeSet<String>,
) -> bool {
    !custom_order.is_empty() || !hidden.is_empty()
}

/// Moves a non-fixed composer slot item one step earlier (`-1`) or later (`1`) among movable items.
/// Clears `custom_order` when the order returns to default.
pub(crate) fn move_composer_slot(
    custom_order: &mut Vec<String>,
    ext_items: Vec<ComposerSlotItem>,
    slot_id: &str,
    delta: isize,
) {
    let default_movable: Vec<String> =
        arranged_composer_slot(&[], &BTreeSet::new(), ext_items.clone())
            .into_iter()
            .filter(|e| !e.item.fixed)
            .map(|e| e.item.id)
            .collect();
    let mut current: Vec<String> =
        arranged_composer_slot(custom_order, &BTreeSet::new(), ext_items)
            .into_iter()
            .filter(|e| !e.item.fixed)
            .map(|e| e.item.id)
            .collect();
    let Some(at) = current.iter().position(|id| id == slot_id) else {
        return;
    };
    let to = at as isize + delta;
    if to < 0 || to >= current.len() as isize {
        return;
    }
    current.swap(at, to as usize);
    if current == default_movable {
        custom_order.clear();
    } else {
        *custom_order = current;
    }
}

/// Shows or hides a non-fixed composer slot item (`web/slots.js` `setShown`).
pub(crate) fn set_composer_slot_shown(
    hidden: &mut BTreeSet<String>,
    slot_id: &str,
    fixed: bool,
    shown: bool,
) {
    if fixed {
        return;
    }
    if shown {
        hidden.remove(slot_id);
    } else {
        hidden.insert(slot_id.to_string());
    }
}

/// Restores default composer toolbar order and visibility (`web/slots.js` `resetSlot`).
pub(crate) fn reset_composer_slots(order: &mut Vec<String>, hidden: &mut BTreeSet<String>) {
    order.clear();
    hidden.clear();
}

/// Stable element-key slug for a composer slot id (`"core:attach"` -> `"core-attach"`).
pub(crate) fn composer_slot_key_slug(slot_id: &str) -> String {
    sanitize_key_slug(slot_id)
}

/// Executes an [`ExtComposerAction`].
pub(crate) fn run_ext_composer_action(st: &mut DesktopState, action: &ExtComposerAction) {
    match action {
        ExtComposerAction::NativeAction(action_id) => {
            crate::ui::overlays::run_parity_or_named_action(st, action_id);
        }
        #[cfg(test)]
        ExtComposerAction::TestNotice(msg) => {
            st.app.push_notice("info", *msg);
        }
    }
}

fn sanitize_key_slug(raw: &str) -> String {
    raw.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect()
}

#[cfg(test)]
thread_local! {
    static TEST_ROW_ACTIONS: std::cell::RefCell<Option<Vec<SessionExtAction>>> =
        const { std::cell::RefCell::new(None) };
    static TEST_COMPOSER_BUTTONS: std::cell::RefCell<Option<Vec<ComposerSlotItem>>> =
        const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
fn test_row_actions_override() -> Option<Vec<SessionExtAction>> {
    TEST_ROW_ACTIONS.with(|cell| cell.borrow().clone())
}

#[cfg(test)]
fn test_composer_buttons_override() -> Option<Vec<ComposerSlotItem>> {
    TEST_COMPOSER_BUTTONS.with(|cell| cell.borrow().clone())
}

#[cfg(test)]
pub(crate) fn with_test_row_actions<R>(actions: Vec<SessionExtAction>, f: impl FnOnce() -> R) -> R {
    struct Guard(Option<Vec<SessionExtAction>>);
    impl Drop for Guard {
        fn drop(&mut self) {
            TEST_ROW_ACTIONS.with(|cell| *cell.borrow_mut() = self.0.take());
        }
    }
    let prev = TEST_ROW_ACTIONS.with(|cell| cell.borrow_mut().replace(actions));
    let _guard = Guard(prev);
    f()
}

#[cfg(test)]
pub(crate) fn with_test_composer_buttons<R>(
    items: Vec<ComposerSlotItem>,
    f: impl FnOnce() -> R,
) -> R {
    struct Guard(Option<Vec<ComposerSlotItem>>);
    impl Drop for Guard {
        fn drop(&mut self) {
            TEST_COMPOSER_BUTTONS.with(|cell| *cell.borrow_mut() = self.0.take());
        }
    }
    let prev = TEST_COMPOSER_BUTTONS.with(|cell| cell.borrow_mut().replace(items));
    let _guard = Guard(prev);
    f()
}

#[cfg(test)]
mod tests {
    use pp_protocol::types::{ExtensionCommandInfo, ExtensionUiModuleInfo, SessionListItem};
    use pp_state::{ActiveModal, AppAction, SidebarTab, Slot};
    use rune::{Cx, El, Env, Runtime, col};
    use tokio::sync::mpsc;

    use super::*;
    use crate::text_flow::check::{assert_no_horizontal_overflow, rect_of};
    use crate::theme_kit::build_kit_cached_for_state;
    use crate::ui::composer::render_composer;

    fn run_app(st: DesktopState, viewport: (f32, f32)) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(st, crate::ui::render_root, viewport, Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.25);
        }
        rt
    }

    fn has_key(rt: &Runtime<DesktopState>, key: &str) -> bool {
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.key.as_deref() == Some(key))
    }

    fn find_el(rt: &Runtime<DesktopState>, key: &str) -> rune::ElementInfo {
        rt.elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("expected element `{key}`"))
    }

    fn drain(rx: &mut mpsc::UnboundedReceiver<BackendCommand>) -> Vec<BackendCommand> {
        let mut out = Vec::new();
        while let Ok(cmd) = rx.try_recv() {
            out.push(cmd);
        }
        out
    }

    /// P-167: Extension menu rows in Session & App menu (Classifier Hub, extension commands,
    /// and unsupported browser-UI modules with "Open in web app") with zero a11y issues.
    #[test]
    fn p167_session_menu_shows_declarative_extension_rows_and_dispatches() {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.app.user.role = "owner".into();
        st.app.active_modal = Some(ActiveModal::SessionMenu);
        st.app.server_meta.ui = vec![
            ExtensionUiModuleInfo {
                module: "classifier-hub".into(),
                title: "Classifier Hub".into(),
                url: "/x/classifier-hub/1/index.js".into(),
                tools: Vec::new(),
            },
            ExtensionUiModuleInfo {
                module: "change-atlas".into(),
                title: "Change Atlas".into(),
                url: "/x/change-atlas/1/index.js".into(),
                tools: Vec::new(),
            },
        ];
        st.app.server_meta.extension_commands = vec![
            ExtensionCommandInfo {
                id: "cmd-quick".into(),
                name: "quick-check".into(),
                description: "Run quick status check".into(),
                scope: "conversation".into(),
                args: Some("[verbose]".into()),
            },
            ExtensionCommandInfo {
                id: "cmd-target".into(),
                name: "deploy-to".into(),
                description: "Deploy to an environment".into(),
                scope: "conversation".into(),
                args: Some("<env>".into()),
            },
        ];

        let mut rt = run_app(st, (1280.0, 800.0));
        drain(&mut rx);

        assert!(has_key(&rt, "smenu-ext-classifier-hub"));
        assert!(has_key(&rt, "smenu-ext-cmd-quick-check"));
        assert!(has_key(&rt, "smenu-ext-cmd-deploy-to"));
        assert!(has_key(&rt, "smenu-ext-web-change-atlas"));

        let issues: Vec<_> = rt
            .a11y_audit()
            .into_iter()
            .filter(|i| {
                i.key
                    .as_deref()
                    .is_some_and(|k| k.starts_with("smenu-ext-"))
            })
            .collect();
        assert!(issues.is_empty(), "P-167 menu a11y issues: {issues:#?}");

        let activate_menu_row = |rt: &mut Runtime<DesktopState>, key: &str, clock: &mut f64| {
            let owned = key.to_string();
            rt.update(move |_, tx| {
                tx.focus(owned.clone(), true);
                tx.scroll_into_view_in("session-menu-scroll", owned.clone());
            });
            *clock += 0.1;
            rt.frame(*clock);
            rt.key(rune::KeyEvent {
                key: rune::Key::Enter,
                mods: rune::Mods::NONE,
            });
            *clock += 0.25;
            rt.frame(*clock);
        };
        let mut clock = 1.5;

        // 1. Optional-arg extension command dispatches RunExtensionCommand.
        activate_menu_row(&mut rt, "smenu-ext-cmd-quick-check", &mut clock);
        let cmds = drain(&mut rx);
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::App(AppAction::RunExtensionCommand { id: 101, command_id, .. })
                    if command_id == "cmd-quick"
            )),
            "optional-arg command must dispatch RunExtensionCommand: {cmds:?}"
        );

        // 2. Required-arg extension command prefills `/deploy-to ` in the composer.
        rt.update(|s, _| s.app.active_modal = Some(ActiveModal::SessionMenu));
        clock += 0.25;
        rt.frame(clock);
        activate_menu_row(&mut rt, "smenu-ext-cmd-deploy-to", &mut clock);
        assert!(
            rt.state.composer_edit.text.contains("/deploy-to "),
            "required-arg command must prefill composer, got {:?}",
            rt.state.composer_edit.text
        );

        // 3. Classifier Hub opens native Overlay::ClassifierHub.
        rt.update(|s, _| s.app.active_modal = Some(ActiveModal::SessionMenu));
        clock += 0.25;
        rt.frame(clock);
        activate_menu_row(&mut rt, "smenu-ext-classifier-hub", &mut clock);
        assert_eq!(rt.state.overlay, Some(Overlay::ClassifierHub));
        let cmds = drain(&mut rx);
        assert!(
            cmds.iter()
                .any(|c| matches!(c, BackendCommand::LoadClassifierActivity))
        );

        // 4. Unsupported browser-UI module opens in web app.
        rt.update(|s, _| {
            s.overlay = None;
            s.app.active_modal = Some(ActiveModal::SessionMenu);
        });
        clock += 0.25;
        rt.frame(clock);
        activate_menu_row(&mut rt, "smenu-ext-web-change-atlas", &mut clock);
        let cmds = drain(&mut rx);
        assert!(cmds.iter().any(
            |c| matches!(c, BackendCommand::OpenInWebApp { target, .. } if target == "/s/101")
        ));

        // 5. Viewer does not see steer-only extension commands or owner-only Classifier Hub.
        rt.update(|s, _| {
            s.app.user.role = "viewer".into();
            s.app.active_modal = Some(ActiveModal::SessionMenu);
        });
        clock += 0.25;
        rt.frame(clock);
        assert!(!has_key(&rt, "smenu-ext-classifier-hub"));
        assert!(!has_key(&rt, "smenu-ext-cmd-quick-check"));
        assert!(has_key(&rt, "smenu-ext-web-change-atlas"));
    }

    /// P-009: Session row extension action buttons enforce ROW_ACTIONS_MAX = 2, Slot::Needs
    /// suppression, viewer gating, >= 24x24 hit targets, and zero overflow at 220 pt and 320 pt.
    #[test]
    fn p009_session_row_actions_filter_and_layout() {
        let sample = vec![
            SessionExtAction {
                key: "a1",
                label: "Pin note",
                title: "Pin note",
                module: "Notes",
                danger: false,
                allow_viewer: false,
                show_on_row: true,
                icon: &crate::ui::icons::TAG,
                kind: SessionExtActionKind::TestAction("a1"),
            },
            SessionExtAction {
                key: "a2",
                label: "Inspect",
                title: "Inspect",
                module: "Atlas",
                danger: false,
                allow_viewer: true,
                show_on_row: true,
                icon: &crate::ui::icons::LAYERS,
                kind: SessionExtActionKind::TestAction("a2"),
            },
            SessionExtAction {
                key: "a3",
                label: "Third",
                title: "Third",
                module: "Extra",
                danger: false,
                allow_viewer: true,
                show_on_row: true,
                icon: &crate::ui::icons::SPARKLE,
                kind: SessionExtActionKind::TestAction("a3"),
            },
        ];

        assert_eq!(
            filter_session_row_actions(&sample, Some(Slot::Ready), true).len(),
            2
        );
        assert!(filter_session_row_actions(&sample, Some(Slot::Needs), true).is_empty());
        let viewer_acts = filter_session_row_actions(&sample, Some(Slot::Ready), false);
        assert_eq!(viewer_acts.len(), 2);
        assert_eq!(viewer_acts[0].key, "a2");

        for sb_w in [220.0, 320.0] {
            with_test_row_actions(sample.clone(), || {
                let mut st = DesktopState::new_with_demo(None, None, true);
                st.apply_scene("home");
                st.app.user.role = "owner".into();
                st.app.sidebar_folded = false;
                st.app.sidebar_tab = SidebarTab::Priority;
                st.sidebar_pane.set_width(sb_w);
                let now = 1_700_000_000_000u64;
                st.app.sessions = vec![
                    SessionListItem {
                        id: 701,
                        title: Some("Ready session with a fairly long title".into()),
                        cwd: "/work/shop-web".into(),
                        created_at: now - 5_000,
                        updated_at: now - 1_000,
                        ended_at: Some(now - 1_000),
                        ..SessionListItem::default()
                    },
                    SessionListItem {
                        id: 702,
                        title: Some("Waiting session".into()),
                        cwd: "/work/shop-web".into(),
                        created_at: now - 4_000,
                        updated_at: now - 500,
                        waiting: true,
                        ..SessionListItem::default()
                    },
                ];
                st.app.seen_at.clear();
                st.app.sessions_rev = st.app.sessions_rev.wrapping_add(1);

                let mut rt = run_app(st, (1280.0, 800.0));
                assert_no_horizontal_overflow(&rt, "sidebar-panel", &format!("p009-sb{sb_w}"));

                let a1 = find_el(&rt, "sess-ext-act-a1-ready-701");
                let a2 = find_el(&rt, "sess-ext-act-a2-ready-701");
                assert!(!has_key(&rt, "sess-ext-act-a3-ready-701"), "capped at 2");
                assert!(
                    !has_key(&rt, "sess-ext-act-a1-needs-702"),
                    "hidden in Slot::Needs"
                );
                assert!(a1.rect[2] >= 24.0 && a1.rect[3] >= 24.0);
                assert!(a2.rect[2] >= 24.0 && a2.rect[3] >= 24.0);
                assert_eq!(a1.role, "button");
                assert!(a1.focusable);

                rt.click("sess-ext-act-a1-ready-701");
                rt.frame(1.5);
                assert!(
                    rt.state
                        .app
                        .notices
                        .iter()
                        .any(|n| n.message == "row-action:a1:701"),
                    "clicking row action must invoke handler with [sess_id]"
                );
            });
        }
    }

    /// P-013: Select bar extension actions gate by role & extension availability, show
    /// web-parity tooltips, and clear selection when triggered.
    #[test]
    fn p013_select_bar_extension_actions_gating_and_clear() {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("home");
        st.app.sidebar_folded = false;
        st.app.sidebar_tab = SidebarTab::Priority;
        let now = 1_700_000_000_000u64;
        st.app.sessions = vec![SessionListItem {
            id: 801,
            title: Some("Selectable".into()),
            cwd: "/work/shop-web".into(),
            created_at: now - 5_000,
            updated_at: now - 1_000,
            ..SessionListItem::default()
        }];
        st.app.multi_selected.insert(801);

        // Viewer: neither Tags nor Clean up.
        st.app.user.role = "viewer".into();
        let rt_viewer = run_app(st, (1280.0, 800.0));
        assert!(!has_key(&rt_viewer, "select-bar-tags"));
        assert!(!has_key(&rt_viewer, "select-bar-cleanup"));

        // Owner with session-tags disabled in server.ui: Tags hides; Clean up stays when session-cleanup present.
        let mut st2 = DesktopState::new_with_demo(None, None, true);
        st2.apply_scene("home");
        st2.app.user.role = "owner".into();
        st2.app.sidebar_folded = false;
        st2.app.server_meta.extensions.clear();
        st2.app.server_meta.ui = vec![ExtensionUiModuleInfo {
            module: "session-cleanup".into(),
            title: "Session cleanup".into(),
            url: "/x/session-cleanup/1/index.js".into(),
            tools: Vec::new(),
        }];
        st2.app.sessions = vec![SessionListItem {
            id: 801,
            title: Some("Selectable".into()),
            cwd: "/work/shop-web".into(),
            created_at: now - 5_000,
            updated_at: now - 1_000,
            ..SessionListItem::default()
        }];
        st2.app.multi_selected.insert(801);
        let rt_no_tags = run_app(st2, (1280.0, 800.0));
        assert!(!has_key(&rt_no_tags, "select-bar-tags"));
        let cleanup_btn = find_el(&rt_no_tags, "select-bar-cleanup");
        assert_eq!(
            cleanup_btn.help.as_deref(),
            Some("Remove and clean up (Session cleanup)")
        );

        // Owner with session-tags enabled in server.ui: Tags appears, tooltip matches web, click clears selection & opens EditTags.
        let mut st3 = DesktopState::new_with_demo(None, None, true);
        st3.apply_scene("home");
        st3.app.user.role = "owner".into();
        st3.app.sidebar_folded = false;
        st3.app.server_meta.extensions.clear();
        st3.app.server_meta.ui = vec![ExtensionUiModuleInfo {
            module: "session-tags".into(),
            title: "Session tags".into(),
            url: "/x/session-tags/1/index.js".into(),
            tools: Vec::new(),
        }];
        st3.app.sessions = vec![SessionListItem {
            id: 801,
            title: Some("Selectable".into()),
            cwd: "/work/shop-web".into(),
            created_at: now - 5_000,
            updated_at: now - 1_000,
            ..SessionListItem::default()
        }];
        st3.app.multi_selected.insert(801);
        let mut rt_tags = run_app(st3, (1280.0, 800.0));
        let tags_btn = find_el(&rt_tags, "select-bar-tags");
        assert_eq!(tags_btn.help.as_deref(), Some("Edit tags (Session tags)"));
        rt_tags.click("select-bar-tags");
        rt_tags.frame(1.5);
        assert!(rt_tags.state.app.multi_selected.is_empty());
        assert_eq!(rt_tags.state.overlay, Some(Overlay::EditTags));
        assert_eq!(rt_tags.state.tag_edit_ids, vec![801]);
    }

    /// P-147: Composer slot ordering, hidden items, fixed model chip, extension buttons, and `⋯` overflow menu.
    #[test]
    fn p147_composer_slot_order_and_more_overflow() {
        let ext_item = ComposerSlotItem {
            id: "ext:demo:pin".into(),
            label: "Pin context".into(),
            order: 500,
            fixed: false,
            fold: ComposerFold::First,
            ext_button: Some(ExtComposerButton {
                module: "Demo".into(),
                title: "Pin context".into(),
                icon: &crate::ui::icons::SPARKLE,
                toggle: true,
                on: true,
                badge: Some("2".into()),
                action: ExtComposerAction::TestNotice("pin-toggled"),
            }),
        };

        // 1. Unit test: custom order swaps movable items while keeping core:model fixed and non-hideable.
        let order = vec![
            "core:plan".to_string(),
            "core:attach".to_string(),
            "core:history".to_string(),
        ];
        let mut hidden = BTreeSet::new();
        hidden.insert("core:model".to_string());
        hidden.insert("core:history".to_string());
        let arranged = arranged_composer_slot(&order, &hidden, vec![ext_item.clone()]);
        let visible_ids: Vec<&str> = arranged
            .iter()
            .filter(|a| !a.hidden)
            .map(|a| a.item.id.as_str())
            .collect();
        assert_eq!(
            visible_ids,
            vec![
                "core:plan",
                "core:model",
                "core:attach",
                "core:compact",
                "ext:demo:pin"
            ]
        );

        // 2. Headless layout test: wide shows ext button inline (no `⋯`); narrow folds into `⋯`
        //    with status dot & accessible label, zero overflow, and clicking item runs action.
        fn composer_view(s: &DesktopState, _: &mut Cx<DesktopState>) -> El {
            let k = build_kit_cached_for_state(s);
            let room = s.app.active_room().expect("active room");
            col()
                .key("test-main-col")
                .w_full()
                .child(render_composer(s, room, &k))
        }

        with_test_composer_buttons(vec![ext_item], || {
            // Wide (720 pt, idle): extension button renders inline, no `⋯` button.
            let mut st_wide = DesktopState::new_with_demo(None, None, true);
            st_wide.apply_scene("chat");
            if let Some(room) = st_wide.app.rooms.get_mut(&101) {
                room.live.busy = false;
                room.live.generation = None;
                room.live.tools.clear();
            }
            let mut rt_wide =
                Runtime::new(st_wide, composer_view, (720.0, 400.0), Env::new(true, 1.0));
            for step in 0..4 {
                rt_wide.frame(step as f64 * 0.25);
            }
            assert_no_horizontal_overflow(&rt_wide, "composer-toolbar", "p147-wide-720");
            assert!(has_key(&rt_wide, "composer-ext-ext:demo:pin"));
            assert!(!has_key(&rt_wide, "composer-more-btn"));

            // Narrow (360 pt, busy, plan on): controls fold into `⋯`, model chip stays >= 48 pt,
            // zero horizontal overflow, and opening `⋯` shows & runs folded items.
            let mut st_narrow = DesktopState::new_with_demo(None, None, true);
            st_narrow.apply_scene("chat");
            if let Some(room) = st_narrow.app.rooms.get_mut(&101) {
                room.live.busy = true;
                room.plan = Some(pp_protocol::types::PlanState {
                    on: true,
                    by: None,
                    at: None,
                });
            }
            let mut rt_narrow = Runtime::new(
                st_narrow,
                composer_view,
                (360.0, 400.0),
                Env::new(true, 1.0),
            );
            for step in 0..4 {
                rt_narrow.frame(step as f64 * 0.25);
            }
            assert_no_horizontal_overflow(&rt_narrow, "composer-toolbar", "p147-narrow-360");
            let more_btn = find_el(&rt_narrow, "composer-more-btn");
            assert_eq!(more_btn.role, "button");
            assert!(more_btn.focusable);
            assert!(more_btn.rect[2] >= 24.0 && more_btn.rect[3] >= 24.0);
            let more_name = more_btn
                .accessible_name
                .as_deref()
                .or(more_btn.label.as_deref())
                .unwrap_or("");
            assert!(
                more_name.starts_with("More actions") && more_name.contains("Pin context on"),
                "P-147: more button accessible name should list active folded items, got {more_name:?}"
            );
            assert!(
                has_key(&rt_narrow, "composer-more-dot"),
                "P-147: more button must show indicator dot when a folded item is active/badged"
            );
            let chip_rect = rect_of(&rt_narrow, "composer-model-chip");
            assert!(
                chip_rect[2] >= 48.0,
                "model chip stays readable: {chip_rect:?}"
            );

            // Open `⋯` menu and click the folded extension item.
            rt_narrow.click("composer-more-btn");
            rt_narrow.frame(1.5);
            assert!(has_key(&rt_narrow, "composer-more-menu"));
            assert!(has_key(&rt_narrow, "composer-more-item-ext:demo:pin"));
            rt_narrow.click("composer-more-item-ext:demo:pin");
            rt_narrow.frame(2.0);
            assert!(!has_key(&rt_narrow, "composer-more-menu"));
            assert!(
                rt_narrow
                    .state
                    .app
                    .notices
                    .iter()
                    .any(|n| n.message == "pin-toggled"),
                "clicking folded ext button in More menu must run its action"
            );
        });
    }
}
