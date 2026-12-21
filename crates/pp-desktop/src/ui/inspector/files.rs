use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};

use pp_protocol::types::ConversationId;
use pp_state::{AppAction, RoomState};
use rune::{
    Color, Cursor, El, Icon, Key, KeyEvent, ScrollSpec, Span, Tx, col, el, rich, row, text,
};
use rune_kit::{Kit, TextInput};

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketScrollBar, PocketTokens, ensure_contrast};
use crate::ui::icons;
use crate::ui::sheets_settings::widgets::{kit_focus_ring, sheet_button};

use super::file_viewer::render_file_viewer;
use super::header::open_session_artifact_viewer;
use super::widgets::{badge_pill, empty_state, split_path_parts};

/// Lucide `chevrons-down-up` matching Pi Pocket Web's `collapse` icon (`web/ui.js:1467`).
static COLLAPSE_FOLDERS_ICON: Icon = Icon {
    name: "collapse-folders",
    view: 24.0,
    body: r#"<path d="M7 20l5-5 5 5M7 4l5 5 5-5" fill="none" stroke="currentColor" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

pub(super) fn is_image_path(path: &str) -> bool {
    let ext = path
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    matches!(
        ext.as_str(),
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "svg" | "bmp" | "ico" | "avif"
    )
}

pub(super) fn insert_at_path_into_composer(st: &mut DesktopState, path: &str) {
    let mention = format!("@{path}");
    let cur = &st.composer_edit.text;
    let space = if cur.is_empty() || cur.ends_with(char::is_whitespace) {
        ""
    } else {
        " "
    };
    let at = cur.len();
    st.composer_edit.set_caret(at);
    st.insert_composer_text(&format!("{space}{mention} "));
    st.app
        .push_notice("info", format!("Attached {mention} to composer"));
}

// ---------------------------------------------------------------------------
// Per-session Files tree state helpers (`B3-35a`, `P-201`)
// ---------------------------------------------------------------------------

impl DesktopState {
    /// Bumps the generation cell tracked by `render_files_tab` so enclosing memos
    /// (`inspector-window` and `files-list-memo`) rebuild on the next frame.
    pub(crate) fn bump_files_tree_ui(&self) {
        self.files_tree_ui_gen
            .set(self.files_tree_ui_gen.get().wrapping_add(1));
    }

    pub(crate) fn has_expanded_file_dirs(&self, cid: ConversationId) -> bool {
        self.files_tree_expanded
            .get(&cid)
            .is_some_and(|set| !set.is_empty())
    }

    pub(crate) fn set_file_dir_expanded(&mut self, cid: ConversationId, dir_path: &str, open: bool) {
        let changed = if open {
            self.files_tree_expanded
                .entry(cid)
                .or_default()
                .insert(dir_path.to_owned())
        } else {
            self.files_tree_expanded
                .get_mut(&cid)
                .is_some_and(|set| set.remove(dir_path))
        };
        if changed {
            self.bump_files_tree_ui();
        }
    }

    pub(crate) fn toggle_file_dir(&mut self, cid: ConversationId, dir_path: &str) {
        let set = self.files_tree_expanded.entry(cid).or_default();
        if !set.remove(dir_path) {
            set.insert(dir_path.to_owned());
        }
        self.bump_files_tree_ui();
    }

    pub(crate) fn collapse_all_file_dirs(&mut self, cid: ConversationId) {
        if let Some(set) = self.files_tree_expanded.get_mut(&cid)
            && !set.is_empty()
        {
            set.clear();
            self.bump_files_tree_ui();
        }
    }

    pub(crate) fn reveal_file_in_tree(&mut self, cid: ConversationId, file_path: &str) {
        let clean = normalize_rel_path(file_path);
        let mut changed = false;
        let set = self.files_tree_expanded.entry(cid).or_default();
        let mut prefix = String::new();
        let mut parts = clean.split('/').filter(|p| !p.is_empty()).peekable();
        while let Some(part) = parts.next() {
            if parts.peek().is_none() {
                break;
            }
            if !prefix.is_empty() {
                prefix.push('/');
            }
            prefix.push_str(part);
            if set.insert(prefix.clone()) {
                changed = true;
            }
        }
        if changed {
            self.bump_files_tree_ui();
        }
    }
}

// ---------------------------------------------------------------------------
// Tree data model & change map
// ---------------------------------------------------------------------------

const MAX_SHOWN_MATCHES: usize = 100;
const MAX_SHOWN_TREE_ROWS: usize = 1000;
const TREE_INDENT_STEP: f32 = 12.0;
const TREE_INDENT_MAX: f32 = 72.0;

fn normalize_rel_path(raw: &str) -> &str {
    let mut s = raw.trim();
    loop {
        if let Some(rest) = s.strip_prefix("./") {
            s = rest;
        } else if let Some(rest) = s.strip_prefix('/') {
            s = rest;
        } else {
            break;
        }
    }
    s.trim_end_matches('/')
}

fn dir_key(path: &str) -> String {
    format!("files-dir-{path}")
}

fn file_key(path: &str) -> String {
    format!("files-file-{path}")
}

struct FileTreeDir {
    name: String,
    path: String,
    dirs: HashMap<String, FileTreeDir>,
    files: Vec<(String, String)>, // (display name, original path)
}

impl FileTreeDir {
    fn new(name: String, path: String) -> Self {
        Self {
            name,
            path,
            dirs: HashMap::new(),
            files: Vec::new(),
        }
    }

    fn insert_file(&mut self, raw_path: &str) {
        let clean = normalize_rel_path(raw_path);
        if clean.is_empty() {
            return;
        }
        let mut parts = clean.split('/').filter(|p| !p.is_empty()).peekable();
        let mut cur = self;
        let mut prefix = String::new();
        while let Some(part) = parts.next() {
            if parts.peek().is_none() {
                if !cur.files.iter().any(|(_, existing)| existing == raw_path) {
                    cur.files.push((part.to_owned(), raw_path.to_owned()));
                }
                break;
            }
            if !prefix.is_empty() {
                prefix.push('/');
            }
            prefix.push_str(part);
            let full = prefix.clone();
            cur = cur
                .dirs
                .entry(part.to_owned())
                .or_insert_with(|| FileTreeDir::new(part.to_owned(), full));
        }
    }

    fn sorted_dirs(&self) -> Vec<&FileTreeDir> {
        let mut dirs: Vec<&FileTreeDir> = self.dirs.values().collect();
        dirs.sort_by(|a, b| {
            a.name
                .to_ascii_lowercase()
                .cmp(&b.name.to_ascii_lowercase())
                .then_with(|| a.name.cmp(&b.name))
        });
        dirs
    }

    fn sorted_files(&self) -> Vec<(&str, &str)> {
        let mut files: Vec<(&str, &str)> = self
            .files
            .iter()
            .map(|(n, p)| (n.as_str(), p.as_str()))
            .collect();
        files.sort_by(|a, b| {
            a.0.to_ascii_lowercase()
                .cmp(&b.0.to_ascii_lowercase())
                .then_with(|| a.0.cmp(b.0))
        });
        files
    }

    fn first_child_key(&self) -> Option<String> {
        if let Some(first_dir) = self.sorted_dirs().first() {
            return Some(dir_key(&first_dir.path));
        }
        self.sorted_files().first().map(|(_, p)| file_key(p))
    }
}

struct ChangeIndex {
    files: HashMap<String, String>,
    dirs: HashSet<String>,
}

impl ChangeIndex {
    fn from_room(room: &RoomState) -> Self {
        let mut files = HashMap::new();
        let mut dirs = HashSet::new();

        let Some(changes) = room.changes.as_ref() else {
            return Self { files, dirs };
        };

        let session_cwd = if !room.agent.cwd.is_empty() {
            room.agent.cwd.trim_end_matches('/')
        } else {
            room.header.cwd.trim_end_matches('/')
        };

        let repo_subdir = changes.repo.as_ref().and_then(|repo| {
            let root = repo.root.trim_end_matches('/');
            if !root.is_empty() && !session_cwd.is_empty() {
                session_cwd
                    .strip_prefix(root)
                    .and_then(|r| r.strip_prefix('/'))
                    .filter(|r| !r.is_empty())
            } else {
                None
            }
        });

        let mut mark = |rel: &str, kind: &str| {
            let clean = normalize_rel_path(rel);
            if clean.is_empty() {
                return;
            }
            files
                .entry(clean.to_owned())
                .or_insert_with(|| kind.to_owned());
            let mut prefix = String::new();
            let mut parts = clean.split('/').filter(|p| !p.is_empty()).peekable();
            while let Some(part) = parts.next() {
                if parts.peek().is_none() {
                    break;
                }
                if !prefix.is_empty() {
                    prefix.push('/');
                }
                prefix.push_str(part);
                dirs.insert(prefix.clone());
            }
        };

        for f in &changes.files {
            let rel = normalize_rel_path(&f.path);
            if let Some(sub) = repo_subdir
                && let Some(stripped) = rel.strip_prefix(sub).and_then(|r| r.strip_prefix('/'))
            {
                mark(stripped, &f.kind);
                continue;
            }
            mark(rel, &f.kind);
        }

        for pf in &changes.pi_only {
            let candidate = if !session_cwd.is_empty()
                && let Some(rest) = pf
                    .path
                    .strip_prefix(session_cwd)
                    .and_then(|r| r.strip_prefix('/'))
            {
                rest
            } else {
                pf.path.as_str()
            };
            mark(candidate, "modified");
        }

        Self { files, dirs }
    }

    fn file_kind(&self, path: &str) -> Option<&str> {
        self.files
            .get(normalize_rel_path(path))
            .map(String::as_str)
    }

    fn dir_has_changes(&self, dir_path: &str) -> bool {
        self.dirs.contains(dir_path)
    }
}

fn change_visual(kind: &str, t: &PocketTokens) -> (Color, &'static str, &'static str) {
    match kind {
        "added" | "new" => (t.ok, "A", "Added"),
        "deleted" => (t.err, "D", "Deleted"),
        "renamed" => (t.warn, "R", "Renamed"),
        _ => (t.warn, "M", "Modified"),
    }
}

struct VisibleRow {
    is_dir: bool,
    path: String,
    name: String,
    depth: usize,
    is_open: bool,
    has_changes: bool,
    change_kind: Option<String>,
    parent_dir: Option<String>,
    first_child_key: Option<String>,
}

impl VisibleRow {
    fn key(&self) -> String {
        if self.is_dir {
            dir_key(&self.path)
        } else {
            file_key(&self.path)
        }
    }
}

fn flatten_visible_tree(
    node: &FileTreeDir,
    expanded: &HashSet<String>,
    changes: &ChangeIndex,
    depth: usize,
    parent_dir: Option<&str>,
    out: &mut Vec<VisibleRow>,
    truncated: &mut bool,
) {
    for dir in node.sorted_dirs() {
        if out.len() >= MAX_SHOWN_TREE_ROWS {
            *truncated = true;
            return;
        }
        let is_open = expanded.contains(&dir.path);
        let first_child_key = is_open.then(|| dir.first_child_key()).flatten();
        out.push(VisibleRow {
            is_dir: true,
            path: dir.path.clone(),
            name: dir.name.clone(),
            depth,
            is_open,
            has_changes: changes.dir_has_changes(&dir.path),
            change_kind: None,
            parent_dir: parent_dir.map(str::to_owned),
            first_child_key,
        });
        if is_open {
            flatten_visible_tree(
                dir,
                expanded,
                changes,
                depth + 1,
                Some(&dir.path),
                out,
                truncated,
            );
            if *truncated {
                return;
            }
        }
    }

    for (name, full_path) in node.sorted_files() {
        if out.len() >= MAX_SHOWN_TREE_ROWS {
            *truncated = true;
            return;
        }
        let change_kind = changes.file_kind(full_path).map(str::to_owned);
        out.push(VisibleRow {
            is_dir: false,
            path: full_path.to_owned(),
            name: name.to_owned(),
            depth,
            is_open: false,
            has_changes: change_kind.is_some(),
            change_kind,
            parent_dir: parent_dir.map(str::to_owned),
            first_child_key: None,
        });
    }
}

fn open_file_from_tree(st: &mut DesktopState, cid: ConversationId, path: &str) {
    st.reveal_file_in_tree(cid, path);
    st.open_file_in_viewer(cid, path, None);
    if is_image_path(path) {
        st.ensure_file_image(cid, path);
    }
}

fn files_list_hash(files: &[String]) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    files.len().hash(&mut h);
    for f in files {
        f.hash(&mut h);
    }
    h.finish()
}

fn changes_hash(room: &RoomState) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    room.agent.cwd.hash(&mut h);
    room.header.cwd.hash(&mut h);
    if let Some(c) = room.changes.as_ref() {
        c.repo.as_ref().map(|r| r.root.as_str()).hash(&mut h);
        c.files.len().hash(&mut h);
        for f in &c.files {
            f.path.hash(&mut h);
            f.kind.hash(&mut h);
        }
        c.pi_only.len().hash(&mut h);
        for pf in &c.pi_only {
            pf.path.hash(&mut h);
        }
    }
    h.finish()
}

fn expanded_hash(expanded: Option<&HashSet<String>>) -> u64 {
    let Some(set) = expanded else {
        return 0;
    };
    let mut items: Vec<&str> = set.iter().map(String::as_str).collect();
    items.sort_unstable();
    let mut h = std::collections::hash_map::DefaultHasher::new();
    items.len().hash(&mut h);
    for item in items {
        item.hash(&mut h);
    }
    h.finish()
}

// ---------------------------------------------------------------------------
// Files Tab
// ---------------------------------------------------------------------------

pub(super) fn render_files_tab(
    s: &DesktopState,
    room: Option<&RoomState>,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    rune::memo::track_generation(&s.files_tree_ui_gen);
    rune::memo::track_generation(&s.file_viewer_ui_gen);

    let Some(room) = room else {
        return empty_state(
            "No active session",
            "Select a session to browse workspace files.",
            k,
            t,
        );
    };
    let cid = room.header.id;
    let theme_key = s.chrome_memo_key();
    let needle = s.file_filter_edit.text.trim().to_ascii_lowercase();
    let has_expanded = s.has_expanded_file_dirs(cid);

    // Precompute the first focusable row key so ArrowDown in the filter input jumps into the list.
    let first_focus_key: Option<String> = if needle.is_empty() {
        let mut root_dir = FileTreeDir::new(String::new(), String::new());
        for p in &room.files {
            root_dir.insert_file(p);
        }
        root_dir.first_child_key()
    } else {
        room.files
            .iter()
            .find(|p| p.to_ascii_lowercase().contains(&needle))
            .map(|p| file_key(p))
    };

    let filter_input = TextInput::new(&s.file_filter_edit)
        .text_style(crate::ui::controls::editor_style(k.ty.ui_compact))
        .height(28.0)
        .placeholder("Filter files…")
        .width(None)
        .on_edit(|st: &mut DesktopState| &mut st.file_filter_edit)
        .build(k);

    let first_key_for_input = first_focus_key.clone();
    let filter_wrap = el()
        .key("files-filter-wrap")
        .grow(1.0)
        .fluid()
        .on_key_preview(move |st: &mut DesktopState, ev: &KeyEvent, tx: &mut Tx| {
            if ev.mods.alt || ev.mods.ctrl || ev.mods.cmd {
                return false;
            }
            match ev.key {
                Key::Escape if !st.file_filter_edit.text.is_empty() => {
                    st.file_filter_edit.replace_text("");
                    true
                }
                Key::Down => {
                    if let Some(ref target) = first_key_for_input {
                        tx.focus(target.clone(), true);
                        tx.scroll_into_view_in("files-list-scroll", target.clone());
                        true
                    } else {
                        false
                    }
                }
                _ => false,
            }
        })
        .child(filter_input);

    let collapse_all_btn = sheet_button(
        row()
            .key("files-collapse-all")
            .size(26.0, 26.0)
            .center()
            .radius(t.r_control)
            .fill(t.card)
            .border(1.0, t.hair_strong)
            .hover_fill(t.card_raised)
            .help("Collapse all folders")
            .child(icons::svg(&COLLAPSE_FOLDERS_ICON, 13.5, t.muted).a11y_hidden()),
        "Collapse all folders",
        !has_expanded,
        k,
        move |st: &mut DesktopState| {
            st.collapse_all_file_dirs(cid);
        },
    );

    let refresh_btn = sheet_button(
        row()
            .key("files-refresh")
            .size(26.0, 26.0)
            .center()
            .radius(t.r_control)
            .fill(t.card)
            .border(1.0, t.hair_strong)
            .hover_fill(t.card_raised)
            .help("Refresh")
            .child(icons::svg(&icons::RELOAD, 13.0, t.muted).a11y_hidden()),
        "Refresh",
        false,
        k,
        move |st: &mut DesktopState| {
            st.dispatch(AppAction::LoadFiles(cid));
            st.dispatch(AppAction::LoadChanges(cid));
        },
    );

    let toolbar = row()
        .key("files-toolbar")
        .w_full()
        .px(10.0)
        .py(8.0)
        .gap(6.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(filter_wrap)
        .child(collapse_all_btn)
        .child(refresh_btn);

    let has_preview = room.selected_file_view.is_some()
        || room.file_view_request.is_some()
        || room.file_view_error.is_some();
    let expanded_set = s.files_tree_expanded.get(&cid);

    let list_inner = rune::memo(
        "files-list-memo",
        (
            cid,
            files_list_hash(&room.files),
            changes_hash(room),
            expanded_hash(expanded_set),
            s.files_tree_ui_gen.get(),
            room.selected_file_path.as_deref(),
            needle.as_str(),
            room.artifacts.len(),
            theme_key,
        ),
        || {
            let changes = ChangeIndex::from_room(room);
            let muted = ensure_contrast(t.muted, t.panel, 4.5, t.is_light);
            let mut list_col = col().w_full().padding(6.0).gap(2.0);

            // Session Artifacts quick-open strip
            if !room.artifacts.is_empty() {
                let all_artifacts_btn = sheet_button(
                    row()
                        .key("files-all-artifacts")
                        .min_w(24.0)
                        .min_h(24.0)
                        .px(6.0)
                        .py(4.0)
                        .gap(3.0)
                        .items_center()
                        .justify_center()
                        .radius(t.r_row)
                        .hover_fill(k.c.hover)
                        .child(text("All").font(k.ty.small_medium).color(t.link))
                        .child(icons::svg(&icons::ARROW_RIGHT, 11.5, t.link).a11y_hidden()),
                    "All",
                    false,
                    k,
                    |st: &mut DesktopState| {
                        st.run_named_action("artifacts");
                    },
                );

                let mut art_sec = col()
                    .key("files-session-artifacts")
                    .w_full()
                    .pb(6.0)
                    .gap(4.0)
                    .child(
                        row()
                            .w_full()
                            .px(6.0)
                            .py(2.0)
                            .items_center()
                            .justify_between()
                            .child(
                                row()
                                    .gap(5.0)
                                    .items_center()
                                    .child(icons::svg(&icons::ARTIFACT, 12.0, t.faint).a11y_hidden())
                                    .child(
                                        text(format!("SESSION ARTIFACTS ({})", room.artifacts.len()))
                                            .font(k.ty.small_medium)
                                            .color(muted),
                                    ),
                            )
                            .child(all_artifacts_btn),
                    );

                for (idx, art) in room.artifacts.iter().enumerate() {
                    let art_clone = art.clone();
                    let title = if art.title.trim().is_empty() {
                        art.id.as_str()
                    } else {
                        art.title.as_str()
                    };
                    let kind_str = if art.r#type.is_empty() {
                        "artifact"
                    } else {
                        art.r#type.as_str()
                    };
                    let ver = art.current.max(1);
                    let row_desc = format!("{kind_str} · v{ver}");
                    art_sec = art_sec.child(
                        sheet_button(
                            row()
                                .key(format!("file-tab-art-{idx}-{}", art.id))
                                .w_full()
                                .min_h(24.0)
                                .px(8.0)
                                .py(5.0)
                                .gap(6.0)
                                .items_center()
                                .radius(t.r_row)
                                .fill(t.card)
                                .border(1.0, t.hair)
                                .hover_fill(t.card_raised)
                                .child(
                                    badge_pill(kind_str, t.spark, t.card_raised, k, t)
                                        .a11y_hidden(),
                                )
                                .child(
                                    text(title)
                                        .font(k.ty.small_medium)
                                        .color(t.text)
                                        .grow(1.0)
                                        .fluid()
                                        .truncate(),
                                )
                                .child(
                                    text(format!("v{ver}"))
                                        .font(k.ty.mono)
                                        .color(t.muted)
                                        .a11y_hidden(),
                                ),
                            title,
                            false,
                            k,
                            move |st: &mut DesktopState| {
                                open_session_artifact_viewer(st, cid, &art_clone);
                            },
                        )
                        .description(row_desc),
                    );
                }
                list_col = list_col
                    .child(art_sec)
                    .child(el().key("files-session-artifacts-sep").w_full().h(1.0).fill(t.hair));
            }

            if room.files.is_empty() {
                list_col = list_col.child(
                    col().key("files-empty").w_full().py(20.0).center().child(
                        text("No workspace files loaded")
                            .font(k.ty.small)
                            .color(t.muted),
                    ),
                );
            } else if !needle.is_empty() {
                // Filter active: flat list of matching files with their folder path.
                let filtered: Vec<&String> = room
                    .files
                    .iter()
                    .filter(|path| path.to_ascii_lowercase().contains(&needle))
                    .collect();

                if filtered.is_empty() {
                    list_col = list_col.child(
                        col().key("files-empty").w_full().py(20.0).center().child(
                            text("No matching files")
                                .font(k.ty.small)
                                .color(t.muted),
                        ),
                    );
                } else {
                    let total_files = filtered.len();
                    let shown_paths: Vec<&String> =
                        filtered.into_iter().take(MAX_SHOWN_MATCHES).collect();
                    let row_keys: Vec<String> = shown_paths.iter().map(|p| file_key(p)).collect();
                    let first_key = row_keys.first().cloned();
                    let last_key = row_keys.last().cloned();

                    let mut matches_col = col()
                        .key("files-matches")
                        .w_full()
                        .gap(2.0)
                        .role("listbox")
                        .label("Matching files")
                        .focus_group()
                        .no_focus_follows();

                    for (idx, path) in shown_paths.into_iter().enumerate() {
                        let selected = room.selected_file_path.as_deref() == Some(path.as_str());
                        let (dir, name) = split_path_parts(path);
                        let path_click = path.clone();
                        let change_kind = changes.file_kind(path);
                        let prev_key = idx.checked_sub(1).map(|i| row_keys[i].clone());
                        let next_key = row_keys.get(idx + 1).cloned();
                        let fk = first_key.clone();
                        let lk = last_key.clone();

                        let label_el = if dir.is_empty() {
                            text(name)
                                .font(if selected {
                                    k.ty.small_medium
                                } else {
                                    k.ty.ui_compact
                                })
                                .color(if selected { t.brand } else { t.text })
                                .grow(1.0)
                                .fluid()
                                .truncate()
                        } else {
                            let combined = format!("{name}  {dir}");
                            let name_end = name.len();
                            let dir_start = name_end + 2;
                            let spans = vec![
                                Span::new(0, name_end)
                                    .weight(if selected { 600.0 } else { 540.0 })
                                    .color(if selected { t.brand } else { t.text }),
                                Span::new(dir_start, combined.len())
                                    .size(k.ty.small.size)
                                    .color(muted),
                            ];
                            rich(combined, spans)
                                .font(k.ty.ui_compact)
                                .color(t.text)
                                .grow(1.0)
                                .fluid()
                                .truncate()
                        };

                        let mut row_el = row()
                            .key(file_key(path))
                            .w_full()
                            .px(8.0)
                            .py(5.0)
                            .gap(6.0)
                            .items_center()
                            .radius(t.r_row)
                            .fill(if selected {
                                t.brand_soft
                            } else {
                                Color::TRANSPARENT
                            })
                            .hover_fill(if selected { t.brand_soft } else { k.c.hover })
                            .cursor(Cursor::Pointer)
                            .hit()
                            .role("option")
                            .label(path.as_str())
                            .focusable(true)
                            .focus_selected(selected)
                            .press_on_return()
                            .on_press(move |st: &mut DesktopState| {
                                open_file_from_tree(st, cid, &path_click);
                            })
                            .on_key(move |_st: &mut DesktopState, ev: &KeyEvent, tx: &mut Tx| {
                                if ev.mods.alt || ev.mods.ctrl || ev.mods.cmd {
                                    return false;
                                }
                                let target = match ev.key {
                                    Key::Down => next_key.as_ref(),
                                    Key::Up => prev_key.as_ref(),
                                    Key::Home => fk.as_ref(),
                                    Key::End => lk.as_ref(),
                                    _ => return false,
                                };
                                if let Some(key) = target {
                                    tx.focus(key.clone(), true);
                                    tx.scroll_into_view_in("files-list-scroll", key.clone());
                                }
                                true
                            })
                            .child(
                                icons::svg(
                                    &icons::FILE,
                                    13.0,
                                    if selected { t.brand } else { t.muted },
                                )
                                .a11y_hidden(),
                            )
                            .child(label_el);

                        if let Some(kind) = change_kind {
                            let (dot_color, letter, help_label) = change_visual(kind, t);
                            row_el = row_el.child(
                                row()
                                    .gap(4.0)
                                    .items_center()
                                    .child(
                                        el().key(format!("files-file-dot-{path}"))
                                            .size(6.0, 6.0)
                                            .radius(t.r_pill)
                                            .fill(dot_color)
                                            .help(help_label),
                                    )
                                    .child(
                                        text(letter)
                                            .font(k.ty.small_medium)
                                            .color(dot_color),
                                    ),
                            );
                        }

                        matches_col = matches_col.child(kit_focus_ring(row_el, k));
                    }

                    list_col = list_col.child(matches_col);

                    if total_files > MAX_SHOWN_MATCHES {
                        list_col = list_col.child(
                            el().key("files-truncated").w_full().py(6.0).center().child(
                                text(format!(
                                    "Showing {MAX_SHOWN_MATCHES} of {total_files} matching files — refine filter"
                                ))
                                .font(k.ty.small)
                                .color(muted)
                                .flow(),
                            ),
                        );
                    }
                }
            } else {
                // Folder tree mode: folders first, then files, sorted by name.
                let mut root_dir = FileTreeDir::new(String::new(), String::new());
                for path in &room.files {
                    root_dir.insert_file(path);
                }
                let empty_expanded = HashSet::new();
                let expanded = expanded_set.unwrap_or(&empty_expanded);
                let mut visible = Vec::new();
                let mut truncated = false;
                flatten_visible_tree(
                    &root_dir,
                    expanded,
                    &changes,
                    0,
                    None,
                    &mut visible,
                    &mut truncated,
                );

                let row_keys: Vec<String> = visible.iter().map(VisibleRow::key).collect();
                let first_key = row_keys.first().cloned();
                let last_key = row_keys.last().cloned();

                let mut tree_col = col()
                    .key("files-tree")
                    .w_full()
                    .gap(2.0)
                    .role("tree")
                    .label("Files")
                    .focus_group()
                    .no_focus_follows();

                for (idx, item) in visible.into_iter().enumerate() {
                    let indent = ((item.depth as f32) * TREE_INDENT_STEP).min(TREE_INDENT_MAX);
                    let prev_key = idx.checked_sub(1).map(|i| row_keys[i].clone());
                    let next_key = row_keys.get(idx + 1).cloned();
                    let fk = first_key.clone();
                    let lk = last_key.clone();
                    let parent_key = item.parent_dir.as_deref().map(dir_key);
                    let first_child = item.first_child_key.clone();
                    let is_dir = item.is_dir;
                    let is_open = item.is_open;
                    let path_for_key = item.path.clone();

                    let row_el = if item.is_dir {
                        let dir_path_click = item.path.clone();
                        let chevron = if item.is_open {
                            &icons::CHEVRON_DOWN
                        } else {
                            &icons::CHEVRON_RIGHT
                        };
                        let is_dot = item.name.starts_with('.');
                        let mut dir_row = row()
                            .key(dir_key(&item.path))
                            .w_full()
                            .min_h(24.0)
                            .pl(8.0 + indent)
                            .pr(8.0)
                            .py(4.5)
                            .gap(5.0)
                            .items_center()
                            .radius(t.r_row)
                            .hover_fill(k.c.hover)
                            .cursor(Cursor::Pointer)
                            .hit()
                            .role("treeitem")
                            .level((item.depth + 1) as u32)
                            .expanded(item.is_open)
                            .label(format!("{}, folder", item.name))
                            .focusable(true)
                            .press_on_return()
                            .on_press(move |st: &mut DesktopState| {
                                st.toggle_file_dir(cid, &dir_path_click);
                            })
                            .child(icons::svg(chevron, 11.5, t.faint).a11y_hidden())
                            .child(icons::svg(&icons::FOLDER, 13.0, t.muted).a11y_hidden())
                            .child(
                                text(&item.name)
                                    .font(k.ty.small_medium)
                                    .color(if is_dot { t.muted } else { t.text })
                                    .grow(1.0)
                                    .fluid()
                                    .truncate(),
                            );

                        if item.has_changes {
                            dir_row = dir_row.child(
                                el().key(format!("files-dir-dot-{}", item.path))
                                    .size(6.0, 6.0)
                                    .radius(t.r_pill)
                                    .fill(if item.is_open {
                                        t.warn.alpha(0.65)
                                    } else {
                                        t.warn
                                    })
                                    .help("Has changes"),
                            );
                        }
                        dir_row
                    } else {
                        let selected =
                            room.selected_file_path.as_deref() == Some(item.path.as_str());
                        let file_path_click = item.path.clone();
                        let is_dot = item.name.starts_with('.');
                        let name_color = if selected {
                            t.brand
                        } else if item.change_kind.as_deref() == Some("deleted") {
                            t.err
                        } else if is_dot {
                            t.muted
                        } else {
                            t.text
                        };

                        let mut file_row = row()
                            .key(file_key(&item.path))
                            .w_full()
                            .pl(8.0 + indent)
                            .pr(8.0)
                            .py(4.5)
                            .gap(5.0)
                            .items_center()
                            .radius(t.r_row)
                            .fill(if selected {
                                t.brand_soft
                            } else {
                                Color::TRANSPARENT
                            })
                            .hover_fill(if selected { t.brand_soft } else { k.c.hover })
                            .cursor(Cursor::Pointer)
                            .hit()
                            .role("treeitem")
                            .level((item.depth + 1) as u32)
                            .label(item.name.as_str())
                            .focusable(true)
                            .focus_selected(selected)
                            .press_on_return()
                            .on_press(move |st: &mut DesktopState| {
                                open_file_from_tree(st, cid, &file_path_click);
                            })
                            .child(el().w(11.5).h(1.0).a11y_hidden())
                            .child(
                                icons::svg(
                                    &icons::FILE,
                                    13.0,
                                    if selected { t.brand } else { t.muted },
                                )
                                .a11y_hidden(),
                            )
                            .child(
                                text(&item.name)
                                    .font(if selected {
                                        k.ty.small_medium
                                    } else {
                                        k.ty.ui_compact
                                    })
                                    .color(name_color)
                                    .grow(1.0)
                                    .fluid()
                                    .truncate(),
                            );

                        if let Some(ref kind) = item.change_kind {
                            let (dot_color, letter, help_label) = change_visual(kind, t);
                            file_row = file_row.child(
                                row()
                                    .gap(4.0)
                                    .items_center()
                                    .child(
                                        el().key(format!("files-file-dot-{}", item.path))
                                            .size(6.0, 6.0)
                                            .radius(t.r_pill)
                                            .fill(dot_color)
                                            .help(help_label),
                                    )
                                    .child(
                                        text(letter)
                                            .font(k.ty.small_medium)
                                            .color(dot_color),
                                    ),
                            );
                        }
                        file_row
                    };

                    let row_el = row_el.on_key(
                        move |st: &mut DesktopState, ev: &KeyEvent, tx: &mut Tx| {
                            // Alt+Up/Down stays session switching (as in `web/files-panel.js:544`).
                            if ev.mods.alt || ev.mods.ctrl || ev.mods.cmd {
                                return false;
                            }
                            match ev.key {
                                Key::Down => {
                                    if let Some(ref next) = next_key {
                                        tx.focus(next.clone(), true);
                                        tx.scroll_into_view_in("files-list-scroll", next.clone());
                                    }
                                    true
                                }
                                Key::Up => {
                                    if let Some(ref prev) = prev_key {
                                        tx.focus(prev.clone(), true);
                                        tx.scroll_into_view_in("files-list-scroll", prev.clone());
                                    }
                                    true
                                }
                                Key::Home => {
                                    if let Some(ref first) = fk {
                                        tx.focus(first.clone(), true);
                                        tx.scroll_into_view_in("files-list-scroll", first.clone());
                                    }
                                    true
                                }
                                Key::End => {
                                    if let Some(ref last) = lk {
                                        tx.focus(last.clone(), true);
                                        tx.scroll_into_view_in("files-list-scroll", last.clone());
                                    }
                                    true
                                }
                                Key::Right => {
                                    if is_dir {
                                        if !is_open {
                                            st.set_file_dir_expanded(cid, &path_for_key, true);
                                        } else if let Some(ref child) = first_child {
                                            tx.focus(child.clone(), true);
                                            tx.scroll_into_view_in(
                                                "files-list-scroll",
                                                child.clone(),
                                            );
                                        }
                                    }
                                    true
                                }
                                Key::Left => {
                                    if is_dir && is_open {
                                        st.set_file_dir_expanded(cid, &path_for_key, false);
                                    } else if let Some(ref parent) = parent_key {
                                        tx.focus(parent.clone(), true);
                                        tx.scroll_into_view_in(
                                            "files-list-scroll",
                                            parent.clone(),
                                        );
                                    }
                                    true
                                }
                                _ => false,
                            }
                        },
                    );

                    tree_col = tree_col.child(kit_focus_ring(row_el, k));
                }

                list_col = list_col.child(tree_col);

                if truncated {
                    list_col = list_col.child(
                        el().key("files-truncated").w_full().py(6.0).center().child(
                            text(format!(
                                "Only the first {MAX_SHOWN_TREE_ROWS} visible entries are listed — type to filter"
                            ))
                            .font(k.ty.small)
                            .color(muted)
                            .flow(),
                        ),
                    );
                }
            }

            list_col
        },
    );

    let file_list = col()
        .key("files-list-scroll")
        .w_full()
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(list_inner);

    let file_list = if has_preview {
        file_list
            .h(184.0)
            .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
            .pocket_scroll_bar(k)
    } else {
        file_list.grow(1.0).pocket_scroll_bar(k)
    };

    let mut root = col()
        .key("files-tab")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(toolbar)
        .child(file_list);

    if let Some(view) = room.selected_file_view.as_ref() {
        root = root.child(render_file_viewer(s, cid, view, k, t));
    } else if has_preview && let Some(path) = room.selected_file_path.as_deref() {
        let mut status = col()
            .key("file-viewer-status")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .scroll(ScrollSpec::default())
            .padding(14.0)
            .gap(10.0)
            .child(text(path).font(k.ty.small_medium).color(t.text).flow());
        if let Some(error) = &room.file_view_error {
            let path = path.to_owned();
            let line = room.selected_file_line;
            status = status
                .child(
                    text(error)
                        .key("file-viewer-error")
                        .font(k.ty.small)
                        .color(t.muted)
                        .flow(),
                )
                .child(sheet_button(
                    row()
                        .key("file-viewer-retry")
                        .min_h(28.0)
                        .items_center()
                        .child(text("Retry").font(k.ty.small_medium).color(t.link)),
                    "Retry opening file",
                    false,
                    k,
                    move |st: &mut DesktopState| st.open_file_in_viewer(cid, &path, line),
                ));
        } else {
            status = status.child(
                text("Loading file…")
                    .key("file-viewer-loading")
                    .font(k.ty.small)
                    .color(t.muted),
            );
        }
        root = root.child(status.pocket_scroll_bar(k));
    }

    root
}

#[cfg(test)]
mod tests {
    use pp_protocol::types::{ChangedFile, ChangesResponse, ConversationId, RepoMeta};
    use pp_state::InspectorTab;
    use rune::{Env, Key, KeyEvent, Mods, Runtime};

    use crate::app_state::DesktopState;
    use crate::text_flow::check::{assert_no_horizontal_overflow, rect_of};

    fn files_tab_runtime(
        files: Vec<&str>,
        changes: Option<ChangesResponse>,
        viewport: (f32, f32),
    ) -> (Runtime<DesktopState>, ConversationId) {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.inspector = InspectorTab::Files;
        let cid = st.app.active_session.expect("active demo session");
        let room = st.app.rooms.get_mut(&cid).expect("active demo room");
        room.files = files.into_iter().map(str::to_owned).collect();
        room.changes = changes;
        room.selected_file_path = None;
        room.selected_file_view = None;
        room.artifacts.clear();

        let mut rt = Runtime::new(st, crate::ui::render_root, viewport, Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }
        (rt, cid)
    }

    fn has_key(rt: &Runtime<DesktopState>, key: &str) -> bool {
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.key.as_deref() == Some(key))
    }

    fn is_disabled(rt: &Runtime<DesktopState>, key: &str) -> bool {
        rt.elements()
            .iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("missing element `{key}`"))
            .disabled
    }

    fn pump(rt: &mut Runtime<DesktopState>, clock: &mut f64) {
        for _ in 0..3 {
            *clock += 0.1;
            rt.frame(*clock);
        }
    }

    #[test]
    fn file_filter_limit_hint_has_readable_contrast() {
        use crate::theme_kit::{PocketTokens, build_kit_cached_for_state, contrast_ratio};

        let files: Vec<_> = (0..=super::MAX_SHOWN_MATCHES)
            .map(|i| format!("src/file{i}.rs"))
            .collect();
        let (mut rt, _) = files_tab_runtime(
            files.iter().map(String::as_str).collect(),
            None,
            (1280.0, 800.0),
        );
        rt.update(|st, _| st.file_filter_edit.replace_text(".rs"));
        rt.frame(2.0);
        let panel = build_kit_cached_for_state(&rt.state)
            .ext::<PocketTokens>()
            .panel;
        let hint = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.text.as_deref().is_some_and(|s| s.ends_with("refine filter")))
            .expect("file match limit hint");
        assert!(contrast_ratio(hint.text_color.unwrap(), panel) >= 4.5);
    }

    #[test]
    fn b335a_p201_tree_groups_by_folder_and_collapse_all_closes_every_folder() {
        let (mut rt, cid) = files_tab_runtime(
            vec![
                "README.md",
                "Cargo.toml",
                "src/main.rs",
                "src/ui/tree.rs",
                "src/ui/app.rs",
                "docs/guide.md",
            ],
            None,
            (1280.0, 800.0),
        );
        let mut clock = 2.0;

        assert!(has_key(&rt, "files-dir-docs"), "top-level folder docs must render");
        assert!(has_key(&rt, "files-dir-src"), "top-level folder src must render");
        assert!(has_key(&rt, "files-file-Cargo.toml"), "top-level file Cargo.toml must render");
        assert!(has_key(&rt, "files-file-README.md"), "top-level file README.md must render");

        // Folders first, then files, sorted by name.
        let y_docs = rect_of(&rt, "files-dir-docs")[1];
        let y_src = rect_of(&rt, "files-dir-src")[1];
        let y_cargo = rect_of(&rt, "files-file-Cargo.toml")[1];
        let y_readme = rect_of(&rt, "files-file-README.md")[1];
        assert!(
            y_docs < y_src && y_src < y_cargo && y_cargo < y_readme,
            "folders must sort before files by name: docs={y_docs}, src={y_src}, cargo={y_cargo}, readme={y_readme}"
        );

        // Nested rows stay hidden while folders are collapsed.
        assert!(!has_key(&rt, "files-dir-src/ui"));
        assert!(!has_key(&rt, "files-file-src/main.rs"));
        assert!(!has_key(&rt, "files-file-src/ui/app.rs"));
        assert!(!has_key(&rt, "files-file-docs/guide.md"));
        assert!(is_disabled(&rt, "files-collapse-all"));

        // Expand `src`: nested folder `src/ui` comes before `src/main.rs`.
        rt.click("files-dir-src");
        pump(&mut rt, &mut clock);
        assert!(has_key(&rt, "files-dir-src/ui"));
        assert!(has_key(&rt, "files-file-src/main.rs"));
        assert!(!has_key(&rt, "files-file-src/ui/app.rs"));
        assert!(
            rect_of(&rt, "files-dir-src/ui")[1] < rect_of(&rt, "files-file-src/main.rs")[1],
            "nested folders must appear before sibling files"
        );
        assert!(!is_disabled(&rt, "files-collapse-all"));

        // Expand `src/ui` and `docs`.
        rt.click("files-dir-src/ui");
        pump(&mut rt, &mut clock);
        rt.click("files-dir-docs");
        pump(&mut rt, &mut clock);
        assert!(has_key(&rt, "files-file-src/ui/app.rs"));
        assert!(has_key(&rt, "files-file-src/ui/tree.rs"));
        assert!(
            rect_of(&rt, "files-file-src/ui/app.rs")[1]
                < rect_of(&rt, "files-file-src/ui/tree.rs")[1]
        );
        assert!(has_key(&rt, "files-file-docs/guide.md"));

        // Collapse all folders closes every open folder at once.
        rt.click("files-collapse-all");
        pump(&mut rt, &mut clock);
        assert!(!has_key(&rt, "files-dir-src/ui"));
        assert!(!has_key(&rt, "files-file-src/main.rs"));
        assert!(!has_key(&rt, "files-file-src/ui/app.rs"));
        assert!(!has_key(&rt, "files-file-docs/guide.md"));
        assert!(is_disabled(&rt, "files-collapse-all"));

        // Per-session folder open state: open `src` in session 1, verify session 2 stays closed.
        rt.click("files-dir-src");
        pump(&mut rt, &mut clock);
        assert!(has_key(&rt, "files-file-src/main.rs"));

        let other_cid = rt
            .state
            .app
            .rooms
            .keys()
            .copied()
            .find(|&id| id != cid)
            .expect("second demo room");
        rt.update(|st, _| {
            let other_room = st.app.rooms.get_mut(&other_cid).unwrap();
            other_room.files = vec!["other_dir/only_in_2.rs".into(), "src/other.rs".into()];
            other_room.selected_file_view = None;
            other_room.artifacts.clear();
            st.app.active_session = Some(other_cid);
        });
        pump(&mut rt, &mut clock);
        assert!(has_key(&rt, "files-dir-other_dir"));
        assert!(has_key(&rt, "files-dir-src"));
        assert!(
            !has_key(&rt, "files-file-src/other.rs"),
            "folder open state must be per-session"
        );

        rt.update(|st, _| {
            st.app.active_session = Some(cid);
        });
        pump(&mut rt, &mut clock);
        assert!(!has_key(&rt, "files-dir-other_dir"));
        assert!(
            has_key(&rt, "files-file-src/main.rs"),
            "returning to session must keep its open folders"
        );

        // Filter shows matching files flat with their folder path even when collapsed.
        rt.click("files-collapse-all");
        pump(&mut rt, &mut clock);
        rt.update(|st, _| {
            st.file_filter_edit.replace_text("tree");
        });
        pump(&mut rt, &mut clock);
        assert!(has_key(&rt, "files-file-src/ui/tree.rs"));
        assert!(!has_key(&rt, "files-dir-src"));

        // Clearing filter returns to tree.
        rt.update(|st, _| {
            st.file_filter_edit.replace_text("");
        });
        pump(&mut rt, &mut clock);
        assert!(has_key(&rt, "files-dir-src"));
        assert!(!has_key(&rt, "files-file-src/ui/tree.rs"));
        assert!(
            rt.duplicate_keys().is_empty(),
            "duplicate keys: {:?}",
            rt.duplicate_keys()
        );
    }

    #[test]
    fn b335a_p201_arrow_right_opens_left_closes() {
        let (mut rt, cid) = files_tab_runtime(
            vec!["Cargo.toml", "docs/a.md", "src/app.rs", "src/ui/panel.rs"],
            None,
            (1280.0, 800.0),
        );
        let mut clock = 2.0;

        // Tab reaches the tree in a single Tab stop; the next Tab leaves the tree.
        // The bound is only a guard against an endless loop: the sidebar and the
        // transcript hold many Tab stops before the inspector (A11Y-3, A11Y-5).
        let mut reached_tree = false;
        let mut tabs_to_tree = 0;
        for _ in 0..400 {
            tabs_to_tree += 1;
            rt.key(KeyEvent {
                key: Key::Tab,
                mods: Mods::NONE,
            });
            clock += 0.05;
            rt.frame(clock);
            if rt.presented_focus_key() == Some("files-dir-docs") {
                reached_tree = true;
                break;
            }
        }
        assert!(reached_tree, "Tab must reach the first tree row (pressed Tab {tabs_to_tree} times)");
        eprintln!("b335a_p201: Tab stops before the file tree: {tabs_to_tree}");

        rt.key(KeyEvent {
            key: Key::Tab,
            mods: Mods::NONE,
        });
        clock += 0.05;
        rt.frame(clock);
        let after_tab = rt.presented_focus_key().map(str::to_owned);
        assert!(
            !after_tab
                .as_deref()
                .is_some_and(|k| k.starts_with("files-dir-") || k.starts_with("files-file-")),
            "tree must expose one Tab stop; second Tab moved to {after_tab:?}"
        );

        // Focus first row and navigate with Down / Right / Enter / Left / Home / End.
        rt.update(|_, tx| tx.focus("files-dir-docs", true));
        pump(&mut rt, &mut clock);
        assert_eq!(rt.presented_focus_key(), Some("files-dir-docs"));

        // Down -> files-dir-src
        rt.key(KeyEvent {
            key: Key::Down,
            mods: Mods::NONE,
        });
        pump(&mut rt, &mut clock);
        assert_eq!(rt.presented_focus_key(), Some("files-dir-src"));
        assert!(!has_key(&rt, "files-dir-src/ui"));

        // Right on closed folder opens it without moving focus away.
        rt.key(KeyEvent {
            key: Key::Right,
            mods: Mods::NONE,
        });
        pump(&mut rt, &mut clock);
        assert!(has_key(&rt, "files-dir-src/ui"), "Right must open collapsed folder");
        assert!(has_key(&rt, "files-file-src/app.rs"));
        assert_eq!(rt.presented_focus_key(), Some("files-dir-src"));

        // Right on open folder moves focus into its first child.
        rt.key(KeyEvent {
            key: Key::Right,
            mods: Mods::NONE,
        });
        pump(&mut rt, &mut clock);
        assert_eq!(rt.presented_focus_key(), Some("files-dir-src/ui"));

        // Down moves to sibling file `src/app.rs`.
        rt.key(KeyEvent {
            key: Key::Down,
            mods: Mods::NONE,
        });
        pump(&mut rt, &mut clock);
        assert_eq!(rt.presented_focus_key(), Some("files-file-src/app.rs"));

        // Return opens the focused file.
        rt.key(KeyEvent {
            key: Key::Enter,
            mods: Mods::NONE,
        });
        pump(&mut rt, &mut clock);
        assert_eq!(
            rt.state.app.rooms[&cid].selected_file_path.as_deref(),
            Some("src/app.rs"),
            "Return must open the focused file"
        );

        // Left on a file moves focus up to its parent folder.
        rt.key(KeyEvent {
            key: Key::Left,
            mods: Mods::NONE,
        });
        pump(&mut rt, &mut clock);
        assert_eq!(rt.presented_focus_key(), Some("files-dir-src"));

        // Left on an open folder closes it.
        rt.key(KeyEvent {
            key: Key::Left,
            mods: Mods::NONE,
        });
        pump(&mut rt, &mut clock);
        assert!(!has_key(&rt, "files-dir-src/ui"), "Left must close open folder");
        assert!(!has_key(&rt, "files-file-src/app.rs"));
        assert_eq!(rt.presented_focus_key(), Some("files-dir-src"));

        // End -> last visible row; Home -> first visible row.
        rt.key(KeyEvent {
            key: Key::End,
            mods: Mods::NONE,
        });
        pump(&mut rt, &mut clock);
        assert_eq!(rt.presented_focus_key(), Some("files-file-Cargo.toml"));

        rt.key(KeyEvent {
            key: Key::Home,
            mods: Mods::NONE,
        });
        pump(&mut rt, &mut clock);
        assert_eq!(rt.presented_focus_key(), Some("files-dir-docs"));
    }

    #[test]
    fn b335a_p201_changed_file_and_its_folders_have_a_dot() {
        let changes = ChangesResponse {
            repo: Some(RepoMeta {
                root: "/workspace".into(),
                branch: Some("main".into()),
                head: Some("abc123".into()),
            }),
            files: vec![ChangedFile {
                path: "src/ui/panel.rs".into(),
                kind: "modified".into(),
                added: Some(12),
                removed: Some(3),
                by_pi: true,
                version: None,
            }],
            more: 0,
            pi_only: Vec::new(),
        };
        let (mut rt, _cid) = files_tab_runtime(
            vec![
                "Cargo.toml",
                "docs/readme.md",
                "src/lib.rs",
                "src/ui/panel.rs",
            ],
            Some(changes),
            (1280.0, 800.0),
        );
        let mut clock = 2.0;

        // Collapsed parent folder with changes has a dot; unchanged folder/file do not.
        assert!(has_key(&rt, "files-dir-dot-src"));
        assert!(!has_key(&rt, "files-dir-dot-docs"));
        assert!(!has_key(&rt, "files-file-dot-Cargo.toml"));

        // Expand folders down to the changed file.
        rt.click("files-dir-src");
        pump(&mut rt, &mut clock);
        rt.click("files-dir-src/ui");
        pump(&mut rt, &mut clock);

        assert!(has_key(&rt, "files-dir-dot-src"));
        assert!(has_key(&rt, "files-dir-dot-src/ui"));
        assert!(has_key(&rt, "files-file-dot-src/ui/panel.rs"));
        assert!(!has_key(&rt, "files-file-dot-src/lib.rs"));
    }

    #[test]
    fn b335a_p201_deep_path_no_horizontal_overflow() {
        let deep = "level1-workspace-root/level2-crates-directory/level3-desktop-client/\
            level4-inspector-components/level5-folder-tree-module/\
            level6-deeply-nested-subdirectory/\
            extremely_long_implementation_file_name_without_spaces.rs";
        let dirs = [
            "level1-workspace-root",
            "level1-workspace-root/level2-crates-directory",
            "level1-workspace-root/level2-crates-directory/level3-desktop-client",
            "level1-workspace-root/level2-crates-directory/level3-desktop-client/level4-inspector-components",
            "level1-workspace-root/level2-crates-directory/level3-desktop-client/level4-inspector-components/level5-folder-tree-module",
            "level1-workspace-root/level2-crates-directory/level3-desktop-client/level4-inspector-components/level5-folder-tree-module/level6-deeply-nested-subdirectory",
        ];

        for viewport in [(1280.0, 800.0), (900.0, 700.0)] {
            let changes = ChangesResponse {
                repo: Some(RepoMeta {
                    root: "/workspace".into(),
                    branch: Some("main".into()),
                    head: Some("abc123".into()),
                }),
                files: vec![ChangedFile {
                    path: deep.into(),
                    kind: "modified".into(),
                    added: Some(5),
                    removed: Some(1),
                    by_pi: false,
                    version: None,
                }],
                more: 0,
                pi_only: Vec::new(),
            };
            let (mut rt, _cid) = files_tab_runtime(vec![deep, "Cargo.toml"], Some(changes), viewport);
            let mut clock = 2.0;

            for d in dirs {
                rt.click(&format!("files-dir-{d}"));
                pump(&mut rt, &mut clock);
            }

            assert!(
                has_key(&rt, &format!("files-file-{deep}")),
                "6-level deep file must render at {viewport:?}"
            );
            assert_no_horizontal_overflow(
                &rt,
                "files-tab",
                &format!("B3-35a 6-level deep tree at {viewport:?}"),
            );
            assert!(
                rt.duplicate_keys().is_empty(),
                "duplicate keys at {viewport:?}: {:?}",
                rt.duplicate_keys()
            );
        }
    }

    fn a11y23_demo_artifact(id: &str, title: &str, r#type: &str, current: u32) -> pp_protocol::types::SessionArtifact {
        pp_protocol::types::SessionArtifact {
            id: id.into(),
            title: title.into(),
            r#type: r#type.into(),
            kind: None,
            group: None,
            current,
            versions: current,
            version_list: Vec::new(),
            size: 256,
            updated_at: 1,
        }
    }

    fn a11y23_color_close(a: rune::Color, b: rune::Color) -> bool {
        (a.r - b.r).abs() < 0.02
            && (a.g - b.g).abs() < 0.02
            && (a.b - b.b).abs() < 0.02
            && (a.a - b.a).abs() < 0.02
    }

    fn a11y23_has_kit_focus_ring(rt: &mut Runtime<DesktopState>, clock: f64, ring_color: rune::Color) -> bool {
        let snap = rt.frame_snapshot(clock);
        snap.snapshot.commands.iter().any(|cmd| {
            matches!(
                cmd,
                rune::PaintCommand::Outline {
                    width,
                    offset,
                    color,
                    ..
                } if (*width - 2.0).abs() < 0.05
                    && (*offset - 2.0).abs() < 0.05
                    && a11y23_color_close(*color, ring_color)
            )
        })
    }

    fn a11y23_tab_to(
        rt: &mut Runtime<DesktopState>,
        target: &str,
        clock: &mut f64,
        ring_color: rune::Color,
    ) {
        let mut count = 0usize;
        let mut reached = false;
        for step in 1..=400 {
            rt.key(KeyEvent {
                key: Key::Tab,
                mods: Mods::NONE,
            });
            *clock += 0.05;
            rt.frame(*clock);
            count = step;
            if rt.presented_focus_key() == Some(target) {
                reached = true;
                break;
            }
        }
        eprintln!("a11y23_x317: Tab presses to `{target}`: {count}");
        assert!(
            reached,
            "X-317: Tab must reach `{target}` within 400 steps (last focused = {:?})",
            rt.presented_focus_key()
        );
        *clock += 0.05;
        assert!(
            a11y23_has_kit_focus_ring(rt, *clock, ring_color),
            "X-317: focused `{target}` must paint the kit focus ring"
        );
    }

    fn a11y23_assert_button(rt: &Runtime<DesktopState>, key: &str, expected_name: &str) {
        let el = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("X-317: missing live element `{key}`"));
        assert_eq!(el.role, "button", "X-317: `{key}` must have role button");
        assert!(el.focusable, "X-317: `{key}` must be a Tab stop");
        assert!(
            el.target[2] >= 24.0 && el.target[3] >= 24.0,
            "X-317: `{key}` hit target must be >= 24x24 pt, got {}x{}",
            el.target[2],
            el.target[3]
        );
        let name = el.accessible_name.or(el.label).unwrap_or_default();
        assert_eq!(
            name, expected_name,
            "X-317: `{key}` accessible name must match visible text {expected_name:?}, got {name:?}"
        );
        let bad: Vec<String> = rt
            .a11y_audit()
            .into_iter()
            .filter(|i| {
                i.key.as_deref() == Some(key)
                    && matches!(
                        i.rule,
                        rune::A11yAuditRule::UnnamedControl
                            | rune::A11yAuditRule::LabelInNameMismatch
                            | rune::A11yAuditRule::SmallTarget
                            | rune::A11yAuditRule::FocusRoleMismatch
                            | rune::A11yAuditRule::DuplicateSiblingName
                    )
            })
            .map(|i| format!("{i:?}"))
            .collect();
        assert!(
            bad.is_empty(),
            "X-317: `{key}` must have zero a11y audit issues, got {bad:#?}"
        );
    }

    fn a11y23_artifacts_runtime(viewport: (f32, f32)) -> (Runtime<DesktopState>, ConversationId, rune::Color) {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.inspector = InspectorTab::Files;
        let cid = st.app.active_session.expect("active demo session");
        let room = st.app.rooms.get_mut(&cid).expect("active demo room");
        room.files = vec!["Cargo.toml".into(), "src/main.rs".into()];
        room.selected_file_path = None;
        room.selected_file_view = None;
        room.artifacts = vec![
            a11y23_demo_artifact("art-1", "Architecture Diagram", "html", 2),
            a11y23_demo_artifact("art-2", "Benchmark Chart", "svg", 1),
        ];
        let ring_color = crate::theme_kit::build_kit_cached_for_state(&st).c.border_focus;

        let mut rt = Runtime::new(st, crate::ui::render_root, viewport, Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }
        (rt, cid, ring_color)
    }

    #[inline(never)]
    fn a11y23_check_artifacts_strip_enter_and_audit() {
        let (mut rt, _cid, ring_color) = a11y23_artifacts_runtime((1280.0, 800.0));
        let mut clock = 2.0;

        a11y23_assert_button(&rt, "files-all-artifacts", "All");
        a11y23_assert_button(&rt, "file-tab-art-0-art-1", "Architecture Diagram");
        a11y23_assert_button(&rt, "file-tab-art-1-art-2", "Benchmark Chart");

        // No unhidden decorative images inside the artifacts strip.
        let all = rt.elements();
        let strip_idx = all
            .iter()
            .position(|e| !e.exiting && e.key.as_deref() == Some("files-session-artifacts"))
            .expect("X-317: files-session-artifacts must render");
        let strip_imgs: Vec<_> = all
            .iter()
            .enumerate()
            .filter(|(idx, e)| {
                if e.exiting || (e.role != "image" && e.role != "img") {
                    return false;
                }
                let mut cur = Some(*idx);
                while let Some(i) = cur {
                    if i == strip_idx {
                        return true;
                    }
                    cur = all[i].parent;
                }
                false
            })
            .map(|(_, e)| (e.key.clone(), e.path.clone(), e.role))
            .collect();
        assert!(
            strip_imgs.is_empty(),
            "X-317: decorative icons in files-session-artifacts must be a11y_hidden, got {strip_imgs:?}"
        );

        assert_no_horizontal_overflow(
            &rt,
            "files-session-artifacts",
            "A11Y-23 X-317 artifacts strip at 1280x800",
        );

        // Tab to "All" and press Return -> opens Artifacts modal.
        a11y23_tab_to(&mut rt, "files-all-artifacts", &mut clock, ring_color);
        rt.key(KeyEvent {
            key: Key::Enter,
            mods: Mods::NONE,
        });
        pump(&mut rt, &mut clock);
        assert_eq!(
            rt.state.app.active_modal,
            Some(pp_state::ActiveModal::Artifacts),
            "X-317: Return on `files-all-artifacts` must open the Artifacts modal"
        );

        // Close modal and Tab to first artifact row; press Return -> opens ArtifactViewer.
        rt.update(|s, _| {
            s.app.active_modal = None;
        });
        pump(&mut rt, &mut clock);

        a11y23_tab_to(&mut rt, "file-tab-art-0-art-1", &mut clock, ring_color);
        rt.key(KeyEvent {
            key: Key::Enter,
            mods: Mods::NONE,
        });
        pump(&mut rt, &mut clock);
        assert_eq!(
            rt.state.overlay,
            Some(crate::app_state::Overlay::ArtifactViewer),
            "X-317: Return on `file-tab-art-0-art-1` must open ArtifactViewer"
        );
        assert_eq!(
            rt.state
                .artifact_viewer
                .as_ref()
                .map(|v| v.artifact_id.as_str()),
            Some("art-1"),
            "X-317: Return on `file-tab-art-0-art-1` must load art-1"
        );
    }

    #[inline(never)]
    fn a11y23_check_artifacts_strip_space_and_narrow() {
        let (mut rt, _cid, ring_color) = a11y23_artifacts_runtime((900.0, 700.0));
        let mut clock = 2.0;

        assert_no_horizontal_overflow(
            &rt,
            "files-session-artifacts",
            "A11Y-23 X-317 artifacts strip at 900x700",
        );

        a11y23_tab_to(&mut rt, "file-tab-art-1-art-2", &mut clock, ring_color);
        rt.key(KeyEvent {
            key: Key::Text(" ".into()),
            mods: Mods::NONE,
        });
        pump(&mut rt, &mut clock);
        assert_eq!(
            rt.state.overlay,
            Some(crate::app_state::Overlay::ArtifactViewer),
            "X-317: Space on `file-tab-art-1-art-2` must open ArtifactViewer"
        );
        assert_eq!(
            rt.state
                .artifact_viewer
                .as_ref()
                .map(|v| v.artifact_id.as_str()),
            Some("art-2"),
            "X-317: Space on `file-tab-art-1-art-2` must load art-2"
        );
    }

    #[test]
    fn a11y23_x317_artifacts_strip_is_keyboard_reachable() {
        a11y23_check_artifacts_strip_enter_and_audit();
        a11y23_check_artifacts_strip_space_and_narrow();
    }
}

