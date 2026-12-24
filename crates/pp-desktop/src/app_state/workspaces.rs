//! Workspaces in the window: which one shows, what the New and Edit sheet changed, and the saves (web `workspaces.js`).
//! What a workspace is: `pp_state::workspaces`.

use pp_protocol::types::{
    DeletedWorkspace, PersonWorkspaces, WorkspaceChange, WorkspaceDeleted,
};
use pp_state::paths::name_of;
use pp_state::{ActiveModal, AppAction, UiNoticeAction, Workspace, WorkspaceList, used_folders};

use super::{DesktopState, Overlay};
use crate::worker::BackendCommand;

/// What the person changed in the New or Edit sheet, over the workspace as it is now: a change on another device shows
/// there, and stays.
#[derive(Debug, Clone)]
pub(crate) struct WorkspaceDraft {
    /// The workspace as it was when the sheet opened; none for a new one.
    pub(crate) opened: Option<Workspace>,
    /// The id of a workspace that is not made yet. Each opening of the sheet has its own, so it also names the draft:
    /// an answer to an earlier save leaves this one alone.
    pub(crate) made: String,
    pub(crate) add: Vec<String>,
    pub(crate) remove: Vec<String>,
    /// How many places the person moved it.
    pub(crate) moved: isize,
    /// The folders to choose from, in an order that stays while the person picks.
    rows: Vec<String>,
    pub(crate) busy: bool,
    /// The folder picker is open over the sheet.
    pub(crate) picking: bool,
}

impl WorkspaceDraft {
    pub(crate) fn add_folder(&mut self, path: &str) {
        self.remove.retain(|each| each != path);
        if !self.add.iter().any(|each| each == path) {
            self.add.push(path.to_string());
        }
        if !self.rows.iter().any(|each| each == path) {
            self.rows.insert(0, path.to_string());
        }
    }
}

/// The workspace sheet as it is now.
pub(crate) struct WorkspaceForm {
    /// The workspace to change; one that is gone meanwhile stays what the person edits, and the server refuses it.
    pub(crate) item: Option<Workspace>,
    /// Its folders with the person's changes.
    pub(crate) folders: Vec<String>,
    /// Every folder to choose from.
    pub(crate) rows: Vec<String>,
    /// The name to save: the typed one, or the first folder's.
    pub(crate) called: String,
    /// The first folder's name, for a workspace that has no typed name.
    pub(crate) usual: String,
    /// The person has another workspace with this name.
    pub(crate) taken: bool,
    /// Its place in the list now, and the one that the person moved it to.
    pub(crate) at: Option<usize>,
    pub(crate) spot: usize,
}

impl WorkspaceForm {
    pub(crate) fn ready(&self) -> bool {
        !self.folders.is_empty() && !self.taken
    }
}

/// Names in a sentence: `A`, `A and B`, `A, B and C`, `A, B and 3 more`.
fn sentence(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [one, two] => format!("{one} and {two}"),
        [one, two, three] => format!("{one}, {two} and {three}"),
        [one, two, rest @ ..] => format!("{one}, {two} and {} more", rest.len()),
    }
}

impl DesktopState {
    /// The key of the sheet's name field in `surface_text_edits`.
    pub(crate) const WORKSPACE_NAME: &'static str = "__overlay__:workspace_name";
    /// The key of the search in the switcher and in the sheet's folders.
    pub(crate) const WORKSPACE_FIND: &'static str = "__overlay__:workspace_find";

    /// New: in the workspace that shows, a menu of its folders; else the folder picker.
    pub(crate) fn start_new_session(&mut self, home: bool) {
        if let Some(item) = self.app.current_workspace() {
            self.open_overlay(Overlay::WorkspaceStart { id: item.id, home });
            return;
        }

        // The folder is on the server, which can be another machine: only the server knows a good
        // default. With none, the field stays empty and the browse asks the server for its own
        // default folder.
        let known = |path: Option<String>| path.filter(|p| !p.trim().is_empty());
        let server_default = known(self.app.server_meta.default_cwd.clone());
        let folder = if self.always_default_folder {
            server_default
        } else {
            known(self.active_session_cwd()).or(server_default)
        }
        .or_else(|| known(self.app.server_meta.home.clone()));

        self.open_new_session_in(folder);
    }

    /// The New session dialog, with `folder` in its field.
    pub(crate) fn open_new_session_in(&mut self, folder: Option<String>) {
        let cwd_text = folder.clone().unwrap_or_default();

        self.overlay = None;
        self.workspace_draft = None;
        self.app.new_session_cwd = cwd_text.clone();
        self.new_session_cwd_edit.replace_text(&cwd_text);
        self.new_session_title_edit.clear();
        self.app.active_modal = Some(ActiveModal::NewSession);
        let hidden = self.show_hidden_folders;
        self.dispatch(AppAction::BrowseFs {
            path: folder,
            hidden,
        });
    }

    /// Shows a workspace, or all sessions, from the switcher: its list, and Home beside it.
    pub(crate) fn pick_workspace(&mut self, id: Option<String>) {
        self.close_workspace_overlay();
        self.app.show_workspace(id);
        self.close_workspace_board();
        self.dispatch(AppAction::SwitchSession(None));
    }

    /// Closes the workspace menus and the sheet.
    pub(crate) fn close_workspace_overlay(&mut self) {
        self.workspace_draft = None;
        crate::ui::overlays_parity::close_parity_overlay(self);
    }

    /// The switcher under the sidebar's title.
    pub(crate) fn open_workspace_switcher(&mut self) {
        self.surface_text_edits.remove(Self::WORKSPACE_FIND);
        self.open_overlay(Overlay::Workspaces);
    }

    /// New (`None`) and Edit.
    pub(crate) fn open_workspace_sheet(&mut self, id: Option<&str>) {
        let all = self.app.workspace_list();
        let opened = id.and_then(|id| all.get(id)).cloned();
        let mut rows: Vec<String> = Vec::new();
        let own = opened.iter().flat_map(|item| item.folders.iter().cloned());
        let others = all.list.iter().flat_map(|item| item.folders.iter().cloned());

        // Its own first, then every folder in use, the newest first.
        for folder in own.chain(others).chain(used_folders(&self.app.sessions)) {
            if !rows.contains(&folder) {
                rows.push(folder);
            }
        }

        let name = opened.as_ref().map_or("", |item| item.name.as_str());

        self.surface_text_edits
            .insert(Self::WORKSPACE_NAME.into(), rune::TextEdit::new(name));
        self.surface_text_edits.remove(Self::WORKSPACE_FIND);
        self.workspace_draft = Some(Box::new(WorkspaceDraft {
            opened,
            made: format!("ws:{}", uuid::Uuid::new_v4()),
            add: Vec::new(),
            remove: Vec::new(),
            moved: 0,
            rows,
            busy: false,
            picking: false,
        }));
        self.open_overlay(Overlay::Workspace);
    }

    /// The sheet's workspace with the person's changes, in `all`.
    pub(crate) fn workspace_form(&self, all: &WorkspaceList) -> Option<WorkspaceForm> {
        let draft = self.workspace_draft.as_deref()?;
        let opened = draft.opened.as_ref();
        let at = opened.and_then(|item| all.list.iter().position(|each| each.id == item.id));
        let item = at.map(|at| all.list[at].clone()).or_else(|| opened.cloned());
        let own: &[String] = item.as_ref().map_or(&[], |item| &item.folders);
        let mut folders: Vec<String> = own
            .iter()
            .filter(|each| !draft.remove.contains(each))
            .cloned()
            .collect();

        for folder in &draft.add {
            if !folders.contains(folder) {
                folders.push(folder.clone());
            }
        }

        let mut rows = draft.rows.clone();
        rows.extend(folders.iter().filter(|each| !draft.rows.contains(each)).cloned());

        let home = self.app.server_meta.home.as_deref();
        let usual = folders.first().map(|folder| name_of(folder, home)).unwrap_or_default();
        let typed = self
            .surface_text_edits
            .get(Self::WORKSPACE_NAME)
            .map_or("", |edit| edit.text.trim());
        let called = if typed.is_empty() { usual.clone() } else { typed.to_string() };
        let taken = all.list.iter().enumerate().any(|(each, item)| {
            item.named && Some(each) != at && item.name.to_lowercase() == called.to_lowercase()
        });
        let last = all.list.len().saturating_sub(1);
        let spot = at.map_or(0, |at| at.saturating_add_signed(draft.moved).min(last));

        Some(WorkspaceForm {
            item,
            folders,
            rows,
            called,
            usual,
            taken,
            at,
            spot,
        })
    }

    /// Checks or unchecks a folder in the sheet.
    pub(crate) fn toggle_workspace_folder(&mut self, folder: &str) {
        let Some(form) = self.workspace_form(&self.app.workspace_list()) else {
            return;
        };
        let on = form.folders.iter().any(|each| each == folder);
        let own = form.item.is_some_and(|item| item.folders.iter().any(|each| each == folder));
        let Some(draft) = self.workspace_draft.as_deref_mut() else {
            return;
        };

        draft.add.retain(|each| each != folder);
        draft.remove.retain(|each| each != folder);

        if on && own {
            draft.remove.push(folder.to_string());
        } else if !on && !own {
            draft.add.push(folder.to_string());
        }
    }

    /// Saves the sheet: only what the person changed goes to the server, so another device's change stays.
    pub(crate) fn save_workspace(&mut self) {
        let all = self.app.workspace_list();
        let Some(form) = self.workspace_form(&all).filter(WorkspaceForm::ready) else {
            return;
        };
        let Some(draft) = self.workspace_draft.as_deref_mut().filter(|draft| !draft.busy) else {
            return;
        };
        let named = form.item.as_ref().filter(|item| item.named);
        let id = named.map_or(&draft.made, |item| &item.id).clone();
        let own: &[String] = form.item.as_ref().map_or(&[], |item| &item.folders);
        let opened_as = draft.opened.as_ref().map(|item| item.name.as_str());
        let order = form.at.filter(|at| *at != form.spot).map(|at| {
            let mut ids: Vec<String> = all.list.iter().map(|item| item.id.clone()).collect();
            ids.remove(at);
            ids.insert(form.spot, id.clone());
            ids
        });
        let change = WorkspaceChange {
            id,
            create: named.is_none(),
            name: (named.is_none() || opened_as != Some(form.called.as_str()))
                .then(|| form.called.clone()),
            add: match named {
                Some(_) => draft.add.iter().filter(|each| !own.contains(each)).cloned().collect(),
                None => form.folders.clone(),
            },
            remove: draft.remove.iter().filter(|each| own.contains(each)).cloned().collect(),
            replaces: form.item.as_ref().filter(|item| !item.named).map(|item| item.id.clone()),
            order_was: order
                .as_ref()
                .map(|_| self.app.workspaces.clone().unwrap_or_default().order),
            order,
        };

        if change.name.is_none()
            && change.add.is_empty()
            && change.remove.is_empty()
            && change.order.is_none()
        {
            self.close_workspace_overlay();
            self.app.show_workspace(Some(change.id));
            return;
        }

        draft.busy = true;
        let draft = draft.made.clone();
        self.send_command(BackendCommand::SaveWorkspace {
            draft,
            change: Box::new(change),
        });
    }

    /// The server's answer to a save. A refused one leaves the sheet as it was. The names on the screen come from the
    /// server's `workspaces` event alone: this answer can be older than the newest event, so only the notice uses it.
    pub(crate) fn on_workspace_saved(
        &mut self,
        draft: &str,
        change: &WorkspaceChange,
        result: Result<PersonWorkspaces, String>,
    ) {
        // The person can have closed this sheet, and opened another.
        let open = self.workspace_draft.as_deref_mut().filter(|open| open.made == draft);
        let still_open = open.is_some();
        let now = match result {
            Ok(now) => now,
            Err(error) => {
                if let Some(open) = open {
                    open.busy = false;
                }
                self.app.push_notice("error", error);
                return;
            }
        };

        if still_open {
            if self.overlay == Some(Overlay::Workspace) {
                self.close_workspace_overlay();
            } else {
                self.workspace_draft = None;
            }

            self.app.show_workspace(Some(change.id.clone()));

            if change.create && change.replaces.is_none() {
                self.dispatch(AppAction::SwitchSession(None));
            }
        }

        let all = self.app.workspace_list_with(Some(&now));
        let Some(item) = all.get(&change.id) else {
            return;
        };
        let places = all.names_for(&change.remove);

        if !places.is_empty() {
            let text = format!("Moved out of {}. Now in {}.", item.name, sentence(&places));
            self.app.push_notice("info", text);
        } else if !change.add.is_empty() && item.folders.len() > 1 {
            // The folders were workspaces of their own, and are gone from the list.
            let home = self.app.server_meta.home.as_deref();
            let names: Vec<String> = change.add.iter().map(|each| name_of(each, home)).collect();
            let verb = if names.len() == 1 { "is" } else { "are" };
            let text = format!("{} {verb} now in {}.", sentence(&names), item.name);
            self.app.push_notice("info", text);
        }
    }

    /// Takes the name of the sheet's workspace away.
    pub(crate) fn delete_workspace(&mut self) {
        let form = self.workspace_form(&self.app.workspace_list());
        let Some(item) = form.and_then(|form| form.item).filter(|item| item.named) else {
            return;
        };

        self.close_workspace_overlay();
        self.send_command(BackendCommand::DeleteWorkspace {
            id: item.id,
            name: item.name,
            folders: item.folders,
        });
    }

    /// A workspace is deleted. The notice says where its sessions are now, and can put it back.
    pub(crate) fn on_workspace_deleted(
        &mut self,
        name: &str,
        folders: &[String],
        answer: WorkspaceDeleted,
    ) {
        let gone = answer.deleted.as_ref().map(|deleted| deleted.id.as_str());

        if gone.is_none() || self.app.workspace.as_deref() == gone {
            self.app.show_workspace(None);
        }

        let folders = answer.deleted.as_ref().map_or(folders, |deleted| &deleted.folders);
        let places = self.app.workspace_list_with(Some(&answer.workspaces)).names_for(folders);
        let mut text = format!("Deleted {name}.");

        if !places.is_empty() {
            text.push_str(&format!(" Its sessions are now in {}.", sentence(&places)));
        }

        match answer.deleted {
            // One that another device deleted first is that device's to put back.
            None => self.app.push_notice("info", text),
            Some(deleted) => self.offer_workspace_undo("info", text, Box::new(deleted)),
        }
    }

    fn offer_workspace_undo(&mut self, level: &str, text: String, deleted: Box<DeletedWorkspace>) {
        let undo = UiNoticeAction::RestoreWorkspace(deleted);
        self.app.push_labeled_typed_notice(level, text, "Undo", undo);
    }

    /// The answer to Undo. One that failed can be tried again: the notice has all that is left of the workspace.
    pub(crate) fn on_workspace_restored(
        &mut self,
        deleted: Box<DeletedWorkspace>,
        result: Result<(), String>,
    ) {
        match result {
            Ok(()) => self.app.show_workspace(Some(deleted.id)),
            Err(error) => {
                let text = format!("{} is not back. {error}", deleted.name);
                self.offer_workspace_undo("error", text, deleted);
            }
        }
    }
}
