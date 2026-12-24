//! What a workspace is, apart from the UI (web `web/workspaces-model.js`): a name for one or more folders. Each folder
//! that has sessions and no name is one by itself, so nobody has to set anything up; the server keeps only what a person
//! named. A session is always in exactly one: the one with its folder, or, for a linked session, the one of its lead.

use std::collections::{HashMap, HashSet};

use pp_protocol::types::{ConversationId, PersonWorkspaces, SessionListItem};

use crate::family::FamilyIndex;
use crate::paths::name_of;
use crate::state::AppState;

/// One workspace, with the sessions in it that are not archived, the newest first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Workspace {
    /// `ws:…`, or `dir:<path>` for a folder without a name.
    pub id: String,
    pub name: String,
    pub folders: Vec<String>,
    /// The person gave the name.
    pub named: bool,
    pub sessions: Vec<ConversationId>,
}

/// Every workspace in the person's order, and where each session is.
#[derive(Debug, Clone, Default)]
pub struct WorkspaceList {
    pub list: Vec<Workspace>,
    /// The id of each session's workspace.
    of: HashMap<ConversationId, String>,
    /// The folder that says which workspace each session is in.
    homes: HashMap<ConversationId, String>,
}

/// A folder's path with no separator at its end, but for a root's own (`/`, `C:\`): as the server stores it.
fn clean(path: &str) -> &str {
    let sep = |c: char| c == '/' || c == '\\';
    let bytes = path.as_bytes();

    if bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && path[2..].chars().all(sep)
    {
        return &path[..3];
    }

    let short = path.trim_end_matches(sep);

    if short.is_empty() { path } else { short }
}

/// Where each worktree in the list was made from, by its folder.
fn worktree_sources(sessions: &[SessionListItem]) -> HashMap<&str, &str> {
    sessions
        .iter()
        .filter_map(|session| {
            let tree = session.worktree.as_ref()?;

            Some((clean(tree.path.as_deref()?), clean(&tree.source)))
        })
        .collect()
}

/// The folder a session's work belongs to: its own, or, in a worktree, the one the worktree was made from.
fn source_of<'a>(session: &'a SessionListItem, worktrees: &HashMap<&str, &'a str>) -> &'a str {
    let released = || session.worktree_released.as_ref()?.source.as_deref();
    let mut path = clean(
        session
            .worktree
            .as_ref()
            .map(|tree| tree.source.as_str())
            .or_else(released)
            .unwrap_or(&session.cwd),
    );

    // A worktree can be made from a session that is in one itself.
    for _ in 0..8 {
        match worktrees.get(path) {
            Some(source) => path = source,
            None => break,
        }
    }

    path
}

/// The folder that says which workspace each session is in: the one rule for it. A linked session goes with the lead at
/// the top of its family, wherever it works itself, so a team stays together. One whose lead is not in the list (deleted,
/// or not this person's to see) goes by its own folder.
fn home_folders<'a>(
    sessions: &'a [SessionListItem],
    family: &FamilyIndex,
) -> HashMap<ConversationId, &'a str> {
    let worktrees = worktree_sources(sessions);
    let by_id: HashMap<ConversationId, &SessionListItem> =
        sessions.iter().map(|session| (session.id, session)).collect();

    sessions
        .iter()
        .map(|session| {
            let mut top = session.id;

            // The index has no cycle.
            while let Some(parent) = family.parent_of(top) {
                top = parent;
            }

            (session.id, source_of(by_id.get(&top).unwrap_or(&session), &worktrees))
        })
        .collect()
}

/// Folder names, each with its parent's where two are the same.
fn labels(paths: &[&str], home: Option<&str>) -> Vec<String> {
    let names: Vec<String> = paths.iter().map(|path| name_of(path, home)).collect();
    let mut count: HashMap<&str, usize> = HashMap::new();

    for name in &names {
        *count.entry(name).or_default() += 1;
    }

    names
        .iter()
        .zip(paths)
        .map(|(name, path)| {
            if name == "~" {
                "Home".to_string()
            } else if count[name.as_str()] > 1 {
                let parts: Vec<&str> = path.split(['/', '\\']).collect();

                parts[parts.len().saturating_sub(2)..].join("/")
            } else {
                name.clone()
            }
        })
        .collect()
}

/// A workspace's letter: the first letter or number of its name.
pub fn workspace_letter(name: &str) -> String {
    name.chars()
        .find(|each| each.is_alphanumeric())
        .map_or_else(|| "•".to_string(), |each| each.to_uppercase().collect())
}

/// How many colors a workspace's mark can have.
pub const WORKSPACE_COLORS: usize = 6;

/// A steady color for a folder, from its last part (web `folderColor`): an index below [`WORKSPACE_COLORS`].
fn folder_color(path: &str) -> usize {
    let name = path.trim_end_matches('/').rsplit('/').next().unwrap_or("");
    let hash = name.chars().fold(0u32, |hash, each| {
        let unit = each.encode_utf16(&mut [0; 2])[0];

        hash.wrapping_mul(31).wrapping_add(u32::from(unit))
    });

    hash as usize % WORKSPACE_COLORS
}

/// A color for each of `own`, its own unless it would stand next to its like.
fn spread_colors(mut own: Vec<usize>) -> Vec<usize> {
    for at in 1..own.len() {
        if own[at] == own[at - 1] {
            let next = own.get(at + 1).copied();

            own[at] = (0..WORKSPACE_COLORS)
                .map(|step| (own[at] + step) % WORKSPACE_COLORS)
                .find(|each| *each != own[at] && Some(*each) != next)
                .unwrap_or(own[at]);
        }
    }

    own
}

impl WorkspaceList {
    /// Every workspace of `sessions`. The newest session gives the order until the person moves a workspace; from then on
    /// one that is not in that order yet comes first.
    pub fn new(sessions: &[SessionListItem], saved: &PersonWorkspaces, home: Option<&str>) -> Self {
        let homes = home_folders(sessions, &FamilyIndex::build(sessions));
        let mut items: Vec<Workspace> = saved
            .items
            .iter()
            .map(|item| Workspace {
                id: item.id.clone(),
                name: item.name.clone(),
                folders: item.folders.clone(),
                named: true,
                sessions: Vec::new(),
            })
            .collect();
        let mut owners: HashMap<String, usize> = HashMap::new();

        for (at, item) in items.iter().enumerate() {
            for folder in &item.folders {
                owners.insert(clean(folder).to_string(), at);
            }
        }

        let mut newest: Vec<&SessionListItem> = sessions.iter().collect();
        newest.sort_by(|a, b| b.updated_at.cmp(&a.updated_at).then_with(|| b.id.cmp(&a.id)));

        let mut of = HashMap::with_capacity(sessions.len());
        let mut latest = vec![u64::MAX; items.len()];

        for session in newest {
            let folder = homes[&session.id];
            let at = *owners.entry(folder.to_string()).or_insert_with(|| {
                items.push(Workspace {
                    id: format!("dir:{folder}"),
                    folders: vec![folder.to_string()],
                    ..Workspace::default()
                });
                latest.push(u64::MAX);
                items.len() - 1
            });

            of.insert(session.id, items[at].id.clone());

            if !session.is_archived() {
                if items[at].sessions.is_empty() {
                    latest[at] = session.updated_at;
                }

                items[at].sessions.push(session.id);
            }
        }

        // One with only archived sessions is not listed, but its sessions still have it.
        let mut listed: Vec<(Workspace, u64)> = items
            .into_iter()
            .zip(latest)
            .filter(|(item, _)| item.named || !item.sessions.is_empty())
            .collect();
        let folders: Vec<String> = listed
            .iter()
            .filter(|(item, _)| !item.named)
            .map(|(item, _)| item.folders[0].clone())
            .collect();
        let paths: Vec<&str> = folders.iter().map(String::as_str).collect();
        let mut names = labels(&paths, home).into_iter();

        for (item, _) in listed.iter_mut().filter(|(item, _)| !item.named) {
            item.name = names.next().unwrap_or_default();
        }

        let place: HashMap<&str, usize> = saved
            .order
            .iter()
            .enumerate()
            .map(|(at, id)| (id.as_str(), at + 1))
            .collect();

        listed.sort_by_key(|(item, latest)| {
            (
                place.get(item.id.as_str()).copied().unwrap_or(0),
                std::cmp::Reverse(*latest),
            )
        });

        Self {
            list: listed.into_iter().map(|(item, _)| item).collect(),
            of,
            homes: homes
                .into_iter()
                .map(|(id, folder)| (id, folder.to_string()))
                .collect(),
        }
    }

    pub fn get(&self, id: &str) -> Option<&Workspace> {
        self.list.iter().find(|item| item.id == id)
    }

    /// The id of the workspace that has session `id`.
    pub fn id_of(&self, id: ConversationId) -> Option<&str> {
        self.of.get(&id).map(String::as_str)
    }

    /// The folder that session `id` is under in its workspace: its lead's, or the one its worktree was made from.
    pub fn folder_of(&self, id: ConversationId) -> Option<&str> {
        self.homes.get(&id).map(String::as_str)
    }

    /// The color of each listed workspace, as an index below [`WORKSPACE_COLORS`]: its first folder's own, so it stays as
    /// others come and go.
    pub fn colors(&self) -> Vec<usize> {
        spread_colors(
            self.list
                .iter()
                .map(|item| folder_color(item.folders.first().unwrap_or(&item.name)))
                .collect(),
        )
    }

    /// The color of the workspace `id`.
    pub fn color_of(&self, id: &str) -> usize {
        let at = self.list.iter().position(|item| item.id == id);

        at.map_or(0, |at| self.colors()[at])
    }

    /// How many rows the sessions of `folders` take together in a list: a linked session folds under the one that started
    /// it, so it does not count.
    pub fn row_count(&self, sessions: &[SessionListItem], folders: &[String]) -> usize {
        let within = |id: ConversationId| {
            self.folder_of(id)
                .is_some_and(|home| folders.iter().any(|folder| clean(folder) == home))
        };
        let shown: HashSet<ConversationId> = sessions
            .iter()
            .filter(|session| !session.is_archived() && within(session.id))
            .map(|session| session.id)
            .collect();
        let family = FamilyIndex::build(sessions);

        shown
            .iter()
            .filter(|id| family.parent_of(**id).is_none_or(|parent| !shown.contains(&parent)))
            .count()
    }

    /// The names of the workspaces that have one of `folders`.
    pub fn names_for(&self, folders: &[String]) -> Vec<String> {
        let mut names: Vec<String> = Vec::new();

        for item in &self.list {
            if item.folders.iter().any(|each| folders.contains(each)) && !names.contains(&item.name)
            {
                names.push(item.name.clone());
            }
        }

        names
    }
}

/// Every folder in use, the newest first: also those where only linked sessions of a lead elsewhere work.
pub fn used_folders(sessions: &[SessionListItem]) -> Vec<String> {
    let worktrees = worktree_sources(sessions);
    let mut newest: Vec<&SessionListItem> =
        sessions.iter().filter(|session| !session.is_archived()).collect();
    newest.sort_by(|a, b| b.updated_at.cmp(&a.updated_at).then_with(|| b.id.cmp(&a.id)));

    let mut folders: Vec<String> = Vec::new();

    for session in newest {
        let folder = source_of(session, &worktrees);

        if !folders.iter().any(|each| each == folder) {
            folders.push(folder.to_string());
        }
    }

    folders
}

impl AppState {
    /// Whether the server keeps workspaces for this person. Someone invited to one session has nothing to group.
    pub fn workspaces_available(&self) -> bool {
        self.workspaces.is_some() && self.user.sessions.is_none()
    }

    /// Whether the session list is grouped by workspace.
    pub fn workspaces_on(&self) -> bool {
        self.group_by_workspace && self.workspaces_available()
    }

    /// Every workspace of this person, as the server's list is now.
    pub fn workspace_list(&self) -> WorkspaceList {
        self.workspace_list_with(self.workspaces.as_ref())
    }

    /// Every workspace of this person, with the names in `saved`.
    pub fn workspace_list_with(&self, saved: Option<&PersonWorkspaces>) -> WorkspaceList {
        WorkspaceList::new(
            &self.sessions,
            saved.unwrap_or(&PersonWorkspaces::default()),
            self.server_meta.home.as_deref(),
        )
    }

    /// The workspace that the sidebar shows, or `None` for all of them.
    pub fn current_workspace(&self) -> Option<Workspace> {
        let id = self.workspace.as_deref().filter(|_| self.workspaces_on())?;

        self.workspace_list().get(id).cloned()
    }

    /// The sessions of the workspace that shows, archived ones too, or `None` for all of them.
    pub fn workspace_scope(&self) -> Option<HashSet<ConversationId>> {
        let id = self.workspace.as_deref().filter(|_| self.workspaces_on())?;
        let all = self.workspace_list();

        all.get(id)?;

        Some(
            all.of
                .iter()
                .filter(|(_, workspace)| *workspace == id)
                .map(|(session, _)| *session)
                .collect(),
        )
    }

    /// Takes the names that the server sent.
    pub fn set_workspaces(&mut self, workspaces: Option<PersonWorkspaces>) {
        if self.workspaces != workspaces {
            self.workspaces = workspaces;
            self.sessions_rev = self.sessions_rev.wrapping_add(1);
        }
    }

    /// Shows one workspace, or all of them. Another workspace is another list: nothing in it is selected.
    pub fn show_workspace(&mut self, id: Option<String>) {
        if self.workspace != id {
            self.workspace = id;
            self.multi_selected.clear();
            self.sessions_rev = self.sessions_rev.wrapping_add(1);
        }
    }

    /// The list follows the open session: one from a notification or the launcher shows in its own workspace. Once for
    /// each session that opens, so the person can look at another workspace beside it.
    pub fn follow_open_session(&mut self) {
        let open = self.active_session;

        if open == self.workspace_followed || self.workspaces.is_none() {
            return;
        }

        // A session just made is not in the list yet.
        if open.is_some_and(|id| self.session_by_id(id).is_none()) {
            return;
        }

        self.workspace_followed = open;

        if let (Some(open), Some(shown)) = (open, self.current_workspace()) {
            let own = self.workspace_list().id_of(open).map(str::to_string);

            if own.as_ref() != Some(&shown.id) {
                self.show_workspace(own);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use pp_protocol::types::{LinkRef, NamedWorkspace, SessionWorktree, WorktreeReleased};

    use super::*;

    fn session(id: u64, cwd: &str) -> SessionListItem {
        SessionListItem {
            id,
            cwd: cwd.into(),
            updated_at: 1_000 - id,
            ..SessionListItem::default()
        }
    }

    fn linked(id: u64, cwd: &str, from: u64) -> SessionListItem {
        SessionListItem {
            linked_from: Some(LinkRef { id: from }),
            ..session(id, cwd)
        }
    }

    fn in_worktree(session: SessionListItem, source: &str) -> SessionListItem {
        SessionListItem {
            worktree: Some(SessionWorktree {
                path: Some(session.cwd.clone()),
                branch: "b".into(),
                source: source.into(),
            }),
            ..session
        }
    }

    fn saved(items: &[(&str, &str, &[&str])], order: &[&str]) -> PersonWorkspaces {
        PersonWorkspaces {
            items: items
                .iter()
                .map(|(id, name, folders)| NamedWorkspace {
                    id: (*id).into(),
                    name: (*name).into(),
                    folders: folders.iter().map(|each| (*each).into()).collect(),
                })
                .collect(),
            order: order.iter().map(|each| (*each).into()).collect(),
        }
    }

    fn names(all: &WorkspaceList) -> Vec<&str> {
        all.list.iter().map(|item| item.name.as_str()).collect()
    }

    fn folders(list: &[&str]) -> Vec<String> {
        list.iter().map(|each| (*each).to_string()).collect()
    }

    // The cases of the web app's `test/workspaces-model.test.ts`.

    #[test]
    fn each_folder_with_sessions_is_a_workspace_by_itself_the_newest_first() {
        let mut sessions = vec![
            session(1, "/home/me/dev/shop"),
            session(2, "/home/me"),
            session(3, "/work/api"),
            session(4, "/home/me/dev/shop/"),
            session(5, "/other/api"),
            session(6, "/old"),
        ];
        sessions[5].archived = Some(true);
        let all = WorkspaceList::new(&sessions, &PersonWorkspaces::default(), Some("/home/me"));

        assert_eq!(names(&all), ["shop", "Home", "work/api", "other/api"]);
        assert_eq!(all.id_of(4), all.id_of(1));
        assert_eq!(all.id_of(6), Some("dir:/old"), "an archived session has one too");
    }

    #[test]
    fn a_name_holds_its_own_folders_and_a_worktree_is_in_its_source() {
        let mut released = session(4, "/trees/gone");
        released.worktree_released = Some(WorktreeReleased {
            source: Some("/dev/api".into()),
            ..WorktreeReleased::default()
        });
        let sessions = vec![
            session(1, "/dev/shop"),
            in_worktree(linked(2, "/trees/shop-tests", 1), "/dev/shop"),
            in_worktree(session(3, "/trees/deeper"), "/trees/shop-tests"),
            released,
            session(5, "/dev/shop/packages/one"),
        ];
        let saved = saved(
            &[
                ("ws:shop", "Shop", &["/dev/shop", "/dev/api"]),
                ("ws:none", "Empty", &["/dev/none"]),
            ],
            &["ws:none"],
        );
        let all = WorkspaceList::new(&sessions, &saved, Some("/home/me"));

        for id in 1..=4 {
            assert_eq!(all.id_of(id), Some("ws:shop"), "session {id}");
        }
        assert_eq!(all.id_of(5), Some("dir:/dev/shop/packages/one"));
        assert_eq!(names(&all).last(), Some(&"Empty"), "a placed one comes last");
        assert_eq!(all.row_count(&sessions, &saved.items[0].folders), 3);
        assert_eq!(all.row_count(&sessions, &[]), 0);
    }

    #[test]
    fn a_linked_session_is_in_the_workspace_of_its_top_lead() {
        let sessions = vec![
            session(1, "/dev/app"),
            linked(2, "/code", 1),
            linked(3, "/code/beta", 1),
            linked(4, "/video", 1),
            // A worker of a worker, in a worktree of one more folder.
            in_worktree(linked(5, "/trees/desktop", 3), "/code/desktop"),
            session(6, "/video"),
            // Its lead is deleted.
            linked(7, "/lost", 99),
        ];
        let all = WorkspaceList::new(&sessions, &PersonWorkspaces::default(), None);

        assert_eq!(names(&all), ["app", "video", "lost"]);
        for id in 1..=5 {
            assert_eq!(all.id_of(id), Some("dir:/dev/app"), "session {id}");
        }
        assert_eq!(all.folder_of(5), Some("/dev/app"), "under its lead's folder too");
        // The team is one row, and a folder with workers only has none, but can still be chosen.
        assert_eq!(all.row_count(&sessions, &folders(&["/dev/app"])), 1);
        assert_eq!(all.row_count(&sessions, &folders(&["/code"])), 0);
        let used = used_folders(&sessions);
        assert!(["/code", "/code/beta", "/code/desktop"].iter().all(|each| used.contains(&each.to_string())));

        // A name on a worker's folder does not take it from its lead.
        let named = saved(&[("ws:code", "Code", &["/code"])], &[]);
        let all = WorkspaceList::new(&sessions, &named, None);
        assert_eq!(all.id_of(2), Some("dir:/dev/app"));
    }

    #[test]
    fn a_color_gives_way_only_next_to_its_like() {
        assert_eq!(spread_colors(vec![0, 0, 1, 0]), [0, 2, 1, 0]);
        let same = spread_colors(vec![0; 40]);
        assert!(same.windows(2).all(|pair| pair[0] != pair[1]));
        // The same colors as the web app gives: `hashOf(name) % 6`.
        assert_eq!(folder_color("/dev/webshop"), folder_color("/other/webshop/"));
        assert_eq!(folder_color("/a"), 97 % 6);
    }

    #[test]
    fn a_drive_root_is_a_folder_and_a_mark_is_the_first_letter() {
        let named = saved(&[("ws:disk", "Disk", &["C:\\"])], &[]);
        let sessions = [session(1, "C:\\"), session(2, "D:\\")];
        let all = WorkspaceList::new(&sessions, &named, Some("C:\\Users\\me"));

        assert_eq!(all.id_of(1), Some("ws:disk"));
        assert_eq!(all.id_of(2), Some("dir:D:\\"));
        let marks: Vec<String> =
            ["webshop", ".pi", "42", "écrit", "—"].iter().map(|name| workspace_letter(name)).collect();
        assert_eq!(marks, ["W", "P", "4", "É", "•"]);
    }

    #[test]
    fn the_shown_workspace_follows_the_open_session_once() {
        let mut state = AppState {
            sessions: vec![session(1, "/a"), session(2, "/b"), linked(3, "/b", 1)],
            group_by_workspace: true,
            ..AppState::default()
        };
        state.show_workspace(Some("dir:/a".into()));
        assert_eq!(state.workspace_scope(), None, "a server without workspaces shows all");

        state.set_workspaces(Some(PersonWorkspaces::default()));
        assert_eq!(state.workspace_scope(), Some(HashSet::from([1, 3])));
        let order: Vec<u64> = state.ordered_sessions_for_shortcuts().iter().map(|s| s.id).collect();
        assert_eq!(order.len(), 2, "the shortcuts number the sessions that show: {order:?}");

        state.active_session = Some(3);
        state.follow_open_session();
        assert_eq!(state.workspace.as_deref(), Some("dir:/a"), "a worker is in its lead's");
        state.active_session = Some(2);
        state.follow_open_session();
        assert_eq!(state.workspace.as_deref(), Some("dir:/b"));

        // The person can look at another one beside the open session.
        state.show_workspace(Some("dir:/a".into()));
        state.follow_open_session();
        assert_eq!(state.workspace.as_deref(), Some("dir:/a"));

        state.user.sessions = Some(vec![2]);
        assert!(!state.workspaces_on(), "someone invited to one session has none");
    }
}
