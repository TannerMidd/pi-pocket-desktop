mod diff;
mod row;

use std::collections::BTreeMap;

use pp_protocol::types::{BranchStatus, ChangedFile, ConversationId, PiEditedFile};
use pp_state::{AppAction, DiffLayout, RoomState};
use rune::{Color, El, ScrollSpec, TextStyle, col, el, row, text};
use rune_kit::Kit;
use rune_kit::diff::DiffMode;

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketScrollBar, PocketTokens};
use crate::ui::icons;
use crate::ui::motion::loaded;
use crate::ui::sheets_settings::widgets::{sheet_button, sheet_toggle};
use crate::ui::working_mark::{WorkingKind, working_mark};

use self::diff::render_diff_area;
use self::row::render_changed_file_row_for_state;
pub(crate) use self::row::revert_notice_text;
use super::widgets::{badge_pill, empty_state, icon_primary_button, icon_small_button};

// ---------------------------------------------------------------------------
// Changes Tab state helpers (layout mode, Auto threshold, folder tree)
// ---------------------------------------------------------------------------

impl DesktopState {
    /// Bumps the generation cell tracked by `render_changes_tab` so enclosing memos
    /// (`inspector-window` and `changes-file-strip-memo`) rebuild on the next frame.
    pub(crate) fn bump_changes_ui(&self) {
        self.changes_ui_gen
            .set(self.changes_ui_gen.get().wrapping_add(1));
    }

    /// Best known width of the Changes inspector in logical points.
    pub(crate) fn changes_effective_width(&self) -> f32 {
        if self.changes_inspector_width > 0.0 {
            self.changes_inspector_width
        } else {
            self.inspector_pane.width()
        }
    }

    /// Applies `split` directly to `self.diff_state` in place (preserving scroll and expanded
    /// context gaps), syncing from the active room patch first if `diff_state` is empty.
    fn apply_diff_mode_now(&mut self, split: bool) {
        let mode = if split {
            DiffMode::Split
        } else {
            DiffMode::Unified
        };
        if self.diff_state.files().is_empty() {
            self.sync_diff_state();
        } else if let Some((id, path, patch_len, _)) = self.diff_cache_key.take() {
            self.diff_cache_key = Some((id, path, patch_len, split));
        }
        self.diff_state.set_mode(mode);
        self.diff_state.set_wrap(self.diff_wrap);
    }

    /// Sets the diff layout preference (`Auto`, `Unified`, or `Split`) and updates `DiffState`
    /// immediately in the same frame (`L-026`, `P-206`).
    pub(crate) fn set_diff_layout(&mut self, layout: DiffLayout) {
        self.app.diff_layout = layout;
        let want_split = layout.is_split(self.changes_effective_width());
        self.app.diff_split = want_split;
        self.apply_diff_mode_now(want_split);
        self.bump_changes_ui();
    }

    /// Updates the measured Changes inspector width and switches `DiffState` mode when
    /// `DiffLayout::Auto` crosses the 900 pt threshold (`P-206`). Returns `true` when UI state
    /// changed and needs a view rebuild.
    pub(crate) fn sync_changes_inspector_width(&mut self, width: f32) -> bool {
        if !width.is_finite() || width <= 0.0 {
            return false;
        }
        let prev_narrow = self.changes_effective_width() < 340.0;
        self.changes_inspector_width = width;
        let now_narrow = width < 340.0;
        let mut changed = prev_narrow != now_narrow;
        if self.app.diff_layout == DiffLayout::Auto {
            let want_split = DiffLayout::Auto.is_split(width);
            let want_mode = if want_split {
                DiffMode::Split
            } else {
                DiffMode::Unified
            };
            let mode_differs =
                !self.diff_state.files().is_empty() && self.diff_state.mode() != want_mode;
            if self.app.diff_split != want_split || mode_differs {
                self.app.diff_split = want_split;
                self.apply_diff_mode_now(want_split);
                changed = true;
            }
        }
        if changed {
            self.bump_changes_ui();
        }
        changed
    }

    /// Toggles collapsed state for a directory node in the Changes file tree (`P-209`).
    pub(crate) fn toggle_changes_dir(&mut self, dir_path: &str) {
        if !self.changes_folded_dirs.remove(dir_path) {
            self.changes_folded_dirs.insert(dir_path.to_owned());
        }
        self.bump_changes_ui();
    }

    /// Jumps to the next (`forward == true`) or previous (`forward == false`) change hunk in the
    /// Changes diff view, advancing to the adjacent changed file at the boundary (`P-035`).
    pub(crate) fn step_diff_change(&mut self, forward: bool, tx: &mut rune::Tx) -> bool {
        if self.diff_state.files().is_empty() {
            self.sync_diff_state();
        }
        if self.diff_state.next_hunk(forward, tx) {
            self.bump_changes_ui();
            return true;
        }
        let Some(cid) = self.app.active_session else {
            return false;
        };
        let target = {
            let Some(room) = self.app.rooms.get(&cid) else {
                return false;
            };
            let Some(changes) = room.changes.as_ref() else {
                return false;
            };
            if changes.files.len() <= 1 {
                return false;
            }
            let cur = room
                .selected_diff_path
                .as_deref()
                .and_then(|sel| changes.files.iter().position(|f| f.path == sel))
                .unwrap_or_else(|| self.diff_selected_idx.min(changes.files.len() - 1));
            if forward {
                (cur + 1 < changes.files.len()).then_some(cur + 1)
            } else {
                cur.checked_sub(1)
            }
        };
        let Some(next_idx) = target else {
            return false;
        };
        select_diff_file_at(self, cid, next_idx);
        true
    }

    /// Cycles the Changes diff layout (`Auto -> Split -> Unified -> Auto`) and posts a brief
    /// status notice matching `web/diff.js` (`P-035`).
    pub(crate) fn cycle_diff_layout(&mut self) -> DiffLayout {
        let next = self.app.diff_layout.next();
        self.set_diff_layout(next);
        self.save_prefs();
        self.app.push_notice(
            "info",
            format!("Diffs: {}.", next.label().to_ascii_lowercase()),
        );
        next
    }
}

// ---------------------------------------------------------------------------
// Folder Tree builder (matching `web/diff.js` `treeOf` + single-child joining)
// ---------------------------------------------------------------------------

struct DirNode<'a> {
    name: String,
    full_path: String,
    dirs: BTreeMap<String, DirNode<'a>>,
    files: Vec<(usize, &'a ChangedFile)>,
}

impl<'a> DirNode<'a> {
    fn new(name: String, full_path: String) -> Self {
        Self {
            name,
            full_path,
            dirs: BTreeMap::new(),
            files: Vec::new(),
        }
    }

    fn count_files(&self) -> usize {
        let nested: usize = self.dirs.values().map(DirNode::count_files).sum();
        self.files.len() + nested
    }
}

fn build_changes_tree<'a>(files: &'a [ChangedFile]) -> DirNode<'a> {
    let mut root = DirNode::new(String::new(), String::new());
    for (idx, file) in files.iter().enumerate() {
        let mut parts = file.path.split('/').peekable();
        let mut cur = &mut root;
        let mut prefix = String::new();
        while let Some(part) = parts.next() {
            if parts.peek().is_none() {
                cur.files.push((idx, file));
                break;
            }
            if part.is_empty() {
                continue;
            }
            if !prefix.is_empty() {
                prefix.push('/');
            }
            prefix.push_str(part);
            let full = prefix.clone();
            cur = cur
                .dirs
                .entry(part.to_owned())
                .or_insert_with(|| DirNode::new(part.to_owned(), full));
        }
    }
    compact_single_child_dirs(&mut root);
    sort_tree_files(&mut root);
    root
}

fn compact_single_child_dirs(node: &mut DirNode<'_>) {
    let old_dirs = std::mem::take(&mut node.dirs);
    for (_, mut child) in old_dirs {
        while child.files.is_empty() && child.dirs.len() == 1 {
            let (_, only) = child.dirs.pop_first().expect("len == 1");
            child = DirNode {
                name: format!("{}/{}", child.name, only.name),
                full_path: only.full_path,
                dirs: only.dirs,
                files: only.files,
            };
        }
        compact_single_child_dirs(&mut child);
        node.dirs.insert(child.name.clone(), child);
    }
}

fn sort_tree_files(node: &mut DirNode<'_>) {
    node.files.sort_by(|a, b| a.1.path.cmp(&b.1.path));
    for dir in node.dirs.values_mut() {
        sort_tree_files(dir);
    }
}

#[allow(clippy::too_many_arguments)]
fn render_tree_node(
    s: &DesktopState,
    cid: ConversationId,
    room: &RoomState,
    node: &DirNode<'_>,
    depth: usize,
    k: &Kit,
    t: &PocketTokens,
    out: &mut Vec<El>,
) {
    let eff_w = if s.changes_inspector_width > 0.0 {
        s.changes_inspector_width.min(s.inspector_pane.width())
    } else {
        s.inspector_pane.width()
    };
    let narrow = eff_w < 340.0;
    let dir_indent = if narrow {
        (depth.min(2) as f32) * 6.0
    } else {
        (depth.min(3) as f32) * 10.0
    };
    let file_indent = if narrow {
        0.0
    } else {
        (depth.min(3) as f32) * 10.0
    };

    for dir in node.dirs.values() {
        let collapsed = s.changes_folded_dirs.contains(&dir.full_path);
        let dir_path = dir.full_path.clone();
        let file_count = dir.count_files();
        let chevron = if collapsed {
            &icons::CHEVRON_RIGHT
        } else {
            &icons::CHEVRON_DOWN
        };
        let label = format!("{}/", dir.name);
        let files_word = if file_count == 1 { "file" } else { "files" };
        let dir_a11y = format!(
            "{label} {file_count} {files_word}, {}",
            if collapsed { "expand" } else { "collapse" }
        );

        let dir_body = row()
            .key(format!("chg-dir-{}", dir.full_path))
            .w_full()
            .min_h(24.0)
            .pl(6.0 + dir_indent)
            .pr(8.0)
            .py(3.5)
            .gap(5.0)
            .items_center()
            .radius(t.r_row)
            .hover_fill(k.c.hover)
            .child(icons::svg(chevron, 11.0, t.muted).a11y_hidden())
            .child(icons::svg(&icons::FOLDER, 12.0, t.muted).a11y_hidden())
            .child(
                text(label)
                    .font(k.ty.small_medium)
                    .color(t.muted)
                    .grow(1.0)
                    .fluid()
                    .truncate(),
            )
            .child(
                text(format!("{file_count}"))
                    .font(k.ty.small)
                    .color(t.faint),
            );
        let dir_row = sheet_button(dir_body, dir_a11y, false, k, move |st: &mut DesktopState| {
            st.toggle_changes_dir(&dir_path);
        })
        .expanded(!collapsed);
        out.push(dir_row);

        if !collapsed {
            render_tree_node(s, cid, room, dir, depth + 1, k, t, out);
        }
    }

    for &(idx, file) in &node.files {
        let is_viewed = s.app.is_diff_viewed(cid, &file.path);
        let file_row = render_changed_file_row_for_state(
            s,
            cid,
            idx,
            file,
            room.selected_diff_path.as_deref() == Some(file.path.as_str()),
            is_viewed,
            k,
            t,
        );
        if file_indent > 0.0 {
            out.push(
                col()
                    .key(format!("chg-tree-row-{}", file.path))
                    .w_full()
                    .pl(file_indent)
                    .child(file_row),
            );
        } else {
            out.push(file_row);
        }
    }
}

// ---------------------------------------------------------------------------
// Changes Tab
// ---------------------------------------------------------------------------

fn select_diff_file_at(st: &mut DesktopState, cid: ConversationId, idx: usize) {
    let target_path = st
        .app
        .rooms
        .get(&cid)
        .and_then(|r| r.changes.as_ref())
        .and_then(|c| c.files.get(idx))
        .map(|f| f.path.clone());

    if let Some(path) = target_path {
        st.diff_selected_idx = idx;
        if let Some(r) = st.app.rooms.get_mut(&cid) {
            r.selected_diff_path = Some(path.clone());
        }
        let want_split = st.app.diff_layout.is_split(st.changes_effective_width());
        st.app.diff_split = want_split;
        st.dispatch(AppAction::LoadDiff { id: cid, path });
        st.sync_diff_state();
        st.diff_state.set_mode(if want_split {
            DiffMode::Split
        } else {
            DiffMode::Unified
        });
        st.diff_state.set_wrap(st.diff_wrap);
        st.bump_changes_ui();
    }
}

/// Memo key for `changes-file-strip-memo`, including pending revert state and steer permission
/// so row buttons rebuild immediately when revert confirmations or user role change (`X-54`, `X-56`).
fn changes_strip_memo_key(
    s: &DesktopState,
    cid: ConversationId,
    room: &RoomState,
    changed_files: &[ChangedFile],
    viewed_count: usize,
) -> u64 {
    use std::hash::{Hash, Hasher};

    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    (
        (
            cid,
            changed_files.len(),
            changed_files.first().map(|f| f.path.as_str()),
            changed_files.last().map(|f| f.path.as_str()),
            room.selected_diff_path.as_deref(),
            viewed_count,
            s.app.viewed_diffs.len(),
            s.app.viewed_diff_keys.len(),
        ),
        (
            s.app.stale_viewed_diffs.len(),
            room.diff_patch_hashes.len(),
            s.changes_folded_dirs.len(),
            s.revert_pending_memo_sig(cid),
            crate::ui::boards::can_steer(s),
            s.changes_effective_width().min(s.inspector_pane.width()) < 340.0,
            s.changes_ui_gen.get(),
            s.chrome_memo_key(),
        ),
    )
        .hash(&mut hasher);
    hasher.finish()
}

/// Renders the "Pi also edited (no uncommitted change)" / "Pi wrote or edited" list from
/// `changes.pi_only` (`web/diff.js:2204-2216`, `X-24`).
fn render_pi_only_section(
    s: &DesktopState,
    has_repo: bool,
    pi_only: &[PiEditedFile],
    grow: bool,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let title = if has_repo {
        "Pi also edited (no uncommitted change)"
    } else {
        "Pi wrote or edited"
    };
    let home = s.app.server_meta.home.as_deref();
    let path_style = TextStyle::new(12.0, 500.0).mono().lh(16.0);

    let mut list = col()
        .w_full()
        .min_w(0.0)
        .px(8.0)
        .py(8.0)
        .gap(3.0)
        .child(
            text(title)
                .key("changes-pi-only-title")
                .font(k.ty.small_medium)
                .color(t.muted)
                .w_full()
                .flow(),
        );

    for (idx, each) in pi_only.iter().enumerate() {
        let display_path = pp_state::paths::short_path(&each.path, home);
        let entry_id = each.entry_id;
        let pi_a11y = format!("{display_path} show — jump to Pi's edit in the transcript");
        let item_body = row()
            .key(format!("chg-pi-only-{idx}-{}", each.entry_id))
            .w_full()
            .min_h(24.0)
            .px(8.0)
            .py(5.0)
            .gap(8.0)
            .items_center()
            .radius(t.r_row)
            .hover_fill(k.c.hover)
            .help("Jump to Pi's edit in the transcript")
            .child(
                text(display_path)
                    .font(path_style)
                    .color(t.body)
                    .grow(1.0)
                    .fluid()
                    .truncate(),
            )
            .child(text("show").font(k.ty.small).color(t.muted));

        let item = sheet_button(
            item_body,
            pi_a11y,
            entry_id == 0,
            k,
            move |st: &mut DesktopState| {
                st.highlighted_entry_id = Some(entry_id);
                st.scroll_to_entry_id = Some(entry_id);
            },
        );
        list = list.child(item);
    }

    let mut section = col().key("changes-pi-only").w_full().min_w(0.0).min_h(0.0);
    if grow {
        section = section.grow(1.0);
    } else {
        section = section
            .max_h(160.0)
            .border_sides([1.0, 0.0, 0.0, 0.0], t.hair);
    }
    section
        .scroll(ScrollSpec::default())
        .child(list)
        .pocket_scroll_bar(k)
}

pub(crate) fn render_changes_tab(
    s: &DesktopState,
    room: Option<&RoomState>,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    rune::memo::track_generation(&s.changes_ui_gen);

    let (Some(cid), Some(room)) = (s.app.active_session, room) else {
        return empty_state(
            "No active session",
            "Select a session to inspect git changes.",
            k,
            t,
        );
    };

    let branch_label = room
        .changes
        .as_ref()
        .and_then(|c| c.repo.as_ref())
        .and_then(|r| r.branch.as_deref())
        .or_else(|| room.branch.as_ref().map(BranchStatus::label))
        .unwrap_or(if room.changes.is_some() { "HEAD" } else { "…" });

    let changed_files: &[ChangedFile] = room
        .changes
        .as_ref()
        .map_or(&[], |c| c.files.as_slice());

    let total_files = changed_files.len();
    let viewed_count = changed_files
        .iter()
        .filter(|f| s.app.is_diff_viewed(cid, &f.path))
        .count();

    let current_idx = room
        .selected_diff_path
        .as_deref()
        .and_then(|sel| changed_files.iter().position(|f| f.path == sel))
        .unwrap_or_else(|| s.diff_selected_idx.min(total_files.saturating_sub(1)));

    let can_prev = total_files > 1 && current_idx > 0;
    let can_next = total_files > 1 && current_idx + 1 < total_files;

    let prev_btn = {
        let target = current_idx.saturating_sub(1);
        let body = row()
            .key("changes-prev-file")
            .min_w(24.0)
            .min_h(24.0)
            .px(7.0)
            .py(4.0)
            .gap(3.5)
            .items_center()
            .radius(t.r_control)
            .fill(if can_prev { t.card } else { Color::TRANSPARENT })
            .border(1.0, if can_prev { t.hair_strong } else { t.hair })
            .hover_fill(t.card_raised)
            .help("Previous changed file (k)")
            .child(icons::svg(&icons::BACK, 12.5, t.muted).a11y_hidden())
            .child(text("Prev").font(k.ty.small_medium).color(t.text));
        sheet_button(
            body,
            "Prev changed file",
            !can_prev,
            k,
            move |st: &mut DesktopState| {
                select_diff_file_at(st, cid, target);
            },
        )
    };

    let next_btn = {
        let target = current_idx + 1;
        let body = row()
            .key("changes-next-file")
            .min_w(24.0)
            .min_h(24.0)
            .px(7.0)
            .py(4.0)
            .gap(3.5)
            .items_center()
            .radius(t.r_control)
            .fill(if can_next { t.card } else { Color::TRANSPARENT })
            .border(1.0, if can_next { t.hair_strong } else { t.hair })
            .hover_fill(t.card_raised)
            .help("Next changed file (j)")
            .child(text("Next").font(k.ty.small_medium).color(t.text))
            .child(icons::svg(&icons::CHEVRON_RIGHT, 12.5, t.muted).a11y_hidden());
        sheet_button(
            body,
            "Next changed file",
            !can_next,
            k,
            move |st: &mut DesktopState| {
                select_diff_file_at(st, cid, target);
            },
        )
    };

    let wrap_body = row()
        .key("changes-wrap-toggle")
        .min_w(24.0)
        .min_h(24.0)
        .px(8.0)
        .py(4.0)
        .items_center()
        .radius(t.r_control)
        .fill(if s.diff_wrap { t.brand_soft } else { t.card })
        .border(
            1.0,
            if s.diff_wrap {
                t.brand.alpha(0.45)
            } else {
                t.hair_strong
            },
        )
        .hover_fill(if s.diff_wrap {
            t.brand.alpha(0.22)
        } else {
            t.card_raised
        })
        .help("Toggle soft line wrap (w)")
        .child(
            text("Wrap")
                .font(k.ty.small_medium)
                .color(if s.diff_wrap { t.brand } else { t.text }),
        );
    let wrap_toggle = sheet_toggle(
        wrap_body,
        "Wrap long lines",
        None,
        s.diff_wrap,
        k,
        |st: &mut DesktopState| {
            st.diff_wrap = !st.diff_wrap;
            st.diff_state.set_wrap(st.diff_wrap);
            st.bump_changes_ui();
        },
    );

    let layout_segment = |layout: DiffLayout, key: &'static str, help: &'static str| {
        let active = s.app.diff_layout == layout;
        let body = row()
            .key(key)
            .min_w(24.0)
            .min_h(24.0)
            .px(7.0)
            .py(3.0)
            .items_center()
            .radius(t.r_control - 2.0)
            .fill(if active {
                t.brand_soft
            } else {
                Color::TRANSPARENT
            })
            .hover_fill(if active {
                t.brand.alpha(0.22)
            } else {
                t.card_raised
            })
            .help(help)
            .child(
                text(layout.label())
                    .font(k.ty.small_medium)
                    .color(if active { t.brand } else { t.muted }),
            );
        sheet_toggle(
            body,
            format!("{} diff layout", layout.label()),
            None,
            active,
            k,
            move |st: &mut DesktopState| {
                st.set_diff_layout(layout);
            },
        )
    };

    let mode_toggle = row()
        .key("changes-mode-toggle")
        .padding(2.0)
        .gap(2.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .role("group")
        .label("Diff layout")
        .child(layout_segment(
            DiffLayout::Auto,
            "changes-mode-auto",
            "Auto layout: split when inspector is at least 900 pt wide",
        ))
        .child(layout_segment(
            DiffLayout::Unified,
            "changes-mode-unified",
            "Unified diff layout",
        ))
        .child(layout_segment(
            DiffLayout::Split,
            "changes-mode-split",
            "Side-by-side split diff layout",
        ));

    let reload = move |st: &mut DesktopState| st.dispatch(AppAction::LoadChanges(cid));
    let refresh_btn =
        icon_small_button(&icons::RELOAD, "Refresh", k, t, reload).key("changes-refresh");

    let viewed_badge = if total_files > 0 {
        let all_done = viewed_count == total_files;
        Some(badge_pill(
            &format!("{viewed_count} / {total_files} viewed"),
            if all_done { t.ok } else { t.muted },
            if all_done { t.ok_soft } else { t.card_raised },
            k,
            t,
        ))
    } else {
        None
    };

    let branch_pill = row()
        .px(7.0)
        .py(2.0)
        .gap(4.0)
        .items_center()
        .radius(t.r_pill)
        .fill(t.card_raised)
        .fluid()
        .child(icons::svg(&icons::BRANCH, 11.5, t.link))
        .child(text(branch_label).font(k.ty.small_medium).color(t.link).truncate());

    let mut top_meta = row()
        .w_full()
        .gap(6.0)
        .items_center()
        .flex_wrap()
        .child(branch_pill)
        .children(room.changes.as_ref().map(|_| {
            text(format!(
                "{total_files} {}",
                if total_files == 1 { "file" } else { "files" }
            ))
            .font(k.ty.small)
            .color(t.muted)
        }));

    if let Some(vb) = viewed_badge {
        top_meta = top_meta.child(vb);
    }

    let toolbar = col()
        .key("changes-toolbar")
        .w_full()
        .px(10.0)
        .py(8.0)
        .gap(6.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(top_meta)
        .child(
            row()
                .w_full()
                .gap(5.0)
                .items_center()
                .flex_wrap()
                .child(prev_btn)
                .child(next_btn)
                .child(el().grow(1.0))
                .child(wrap_toggle)
                .child(mode_toggle)
                .child(refresh_btn),
        );

    let root = col()
        .key("changes-tab")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .on_layout_tx(|st: &mut DesktopState, rect, tx| {
            if !st.sync_changes_inspector_width(rect[2]) {
                tx.live_only();
            }
        })
        .child(toolbar);

    let Some(changes) = &room.changes else {
        if let Some(error) = &room.changes_error {
            return root.child(
                empty_state("Could not load changes", error, k, t)
                    .key("changes-error")
                    .child(
                        icon_primary_button(&icons::RELOAD, "Retry", k, t, reload)
                            .key("changes-retry"),
                    ),
            );
        }
        return root.child(
            row()
                .key("changes-loading")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .center()
                .gap(8.0)
                .child(working_mark(WorkingKind::Spinner, 14.0, t.brand, "changes-spinner", t))
                .child(text("Loading changes…").font(k.ty.small).color(t.muted)),
        );
    };

    let strip_ver = changes_strip_memo_key(s, cid, room, changed_files, viewed_count);
    let strip_inner = rune::memo("changes-file-strip-memo", strip_ver, || {
        let mut strip_inner = col().w_full().min_w(0.0).px(4.0).py(6.0).gap(3.0);
        if changed_files.is_empty() {
            strip_inner = strip_inner.child(
                col().w_full().py(14.0).center().child(
                    text("Working tree is clean")
                        .font(k.ty.small)
                        .color(t.muted),
                ),
            );
        } else {
            let tree = build_changes_tree(changed_files);
            let mut rows = Vec::with_capacity(changed_files.len() + tree.dirs.len());
            render_tree_node(s, cid, room, &tree, 0, k, t, &mut rows);
            strip_inner = strip_inner.children(rows);
        }
        strip_inner
    });

    let file_strip = col()
        .key("changes-file-strip")
        .w_full()
        .min_w(0.0)
        .max_h(168.0)
        .min_h(0.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .scroll(ScrollSpec::default())
        .child(strip_inner)
        .pocket_scroll_bar(k);

    let has_repo = changes.repo.is_some();
    let pi_only = &changes.pi_only;
    let empty = changed_files.is_empty();
    let mut body = col().key("changes-content").w_full().grow(1.0).min_h(0.0);
    if has_repo || !empty {
        body = body.child(file_strip);
    }
    if !empty || pi_only.is_empty() {
        body = body.child(render_diff_area(s, empty, k, t));
    }
    if !pi_only.is_empty() {
        body = body.child(render_pi_only_section(s, has_repo, pi_only, empty, k, t));
    }
    root.child(loaded(body))
}

#[cfg(test)]
mod tests {
    use pp_protocol::types::{
        ChangedFile, ChangesResponse, RepoMeta, ServerEvent, SessionListItem,
    };
    use pp_state::{AppAction, DIFF_AUTO_SPLIT_WIDTH, DiffLayout, InspectorTab, RoomState};
    use rune::{Env, Runtime};
    use rune_kit::diff::DiffMode;
    use tokio::sync::mpsc as tokio_mpsc;

    use crate::app_state::DesktopState;
    use crate::text_flow::check::assert_no_horizontal_overflow;
    use crate::theme_kit::{PocketTokens, build_kit_cached_for_state};
    use crate::worker::{BackendCommand, BackendEvent};

    fn long_line_patch() -> String {
        let long_tail = "segment_".repeat(52); // > 400 chars
        [
            "diff --git a/src/long.rs b/src/long.rs",
            "--- a/src/long.rs",
            "+++ b/src/long.rs",
            "@@ -1,3 +1,3 @@",
            " fn demo() {",
            "-    let old = 1;",
            &format!("+    let very_long_line = \"{long_tail}\";"),
            " }",
            "",
        ]
        .join("\n")
    }

    fn changes_runtime_with_files(
        files: Vec<ChangedFile>,
        selected_path: Option<&str>,
        patch: Option<String>,
        viewport: (f32, f32),
    ) -> (
        Runtime<DesktopState>,
        tokio_mpsc::UnboundedReceiver<BackendCommand>,
    ) {
        let (tx, rx) = tokio_mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, false);
        let cid = 101;
        st.app.sessions.push(SessionListItem {
            id: cid,
            title: Some("Diff check".into()),
            cwd: "/tmp/demo".into(),
            ..Default::default()
        });
        let mut room = RoomState::default();
        room.header.id = cid;
        room.header.title = "Diff check".into();
        room.header.cwd = "/tmp/demo".into();
        room.changes = Some(ChangesResponse {
            repo: Some(RepoMeta {
                root: "/tmp/demo".into(),
                branch: Some("main".into()),
                head: Some("abc1234".into()),
            }),
            files,
            more: 0,
            ..ChangesResponse::default()
        });
        st.app.rooms.insert(cid, room);
        st.app.active_session = Some(cid);
        st.app.inspector = InspectorTab::Changes;
        st.diff_wrap = false;
        if let (Some(path), Some(patch)) = (selected_path, patch) {
            st.apply_backend_event(BackendEvent::Server(ServerEvent::DiffLoaded {
                conversation_id: cid,
                path: path.into(),
                patch,
            }));
        }

        let mut rt = Runtime::new(st, crate::ui::render_root, viewport, Env::new(true, 1.0));
        for step in 0..6 {
            rt.frame(step as f64 * 0.5);
        }
        (rt, rx)
    }

    fn changes_runtime_with_patch(
        path: &str,
        patch: String,
        viewport: (f32, f32),
    ) -> Runtime<DesktopState> {
        let (rt, _rx) = changes_runtime_with_files(
            vec![ChangedFile {
                path: path.into(),
                kind: "modified".into(),
                added: Some(1),
                removed: Some(1),
                by_pi: false,
                ..ChangedFile::default()
            }],
            Some(path),
            Some(patch),
            viewport,
        );
        rt
    }

    fn is_descendant_of(all: &[rune::ElementInfo], idx: usize, anc_idx: usize) -> bool {
        let mut cur = all[idx].parent;
        while let Some(i) = cur {
            if i == anc_idx {
                return true;
            }
            cur = all[i].parent;
        }
        false
    }

    fn element_text_inside(rt: &Runtime<DesktopState>, parent_key: &str) -> String {
        let all = rt.elements();
        let p_idx = all
            .iter()
            .position(|e| !e.exiting && e.key.as_deref() == Some(parent_key))
            .unwrap_or_else(|| panic!("missing element `{parent_key}`"));
        all.iter()
            .enumerate()
            .filter(|(idx, e)| !e.exiting && is_descendant_of(&all, *idx, p_idx))
            .filter_map(|(_, e)| e.text.as_deref())
            .collect::<Vec<_>>()
            .join(" ")
    }

    fn drain_cmds(rx: &mut tokio_mpsc::UnboundedReceiver<BackendCommand>) -> Vec<BackendCommand> {
        let mut out = Vec::new();
        while let Ok(cmd) = rx.try_recv() {
            out.push(cmd);
        }
        out
    }

    #[test]
    fn changes_waits_for_a_response_before_reporting_a_clean_tree() {
        let (mut rt, _rx) = changes_runtime_with_files(Vec::new(), None, None, (1280.0, 800.0));
        let changes = rt.state.app.rooms[&101].changes.clone().unwrap();
        rt.update(|s, _| {
            s.app.rooms.get_mut(&101).unwrap().changes = None;
            s.bump_changes_ui();
        });
        rt.frame(3.0);
        let pending = element_text_inside(&rt, "changes-tab");
        assert!(pending.contains("Loading changes"));
        assert!(!pending.contains("clean") && !pending.contains("No changes"));
        assert!(!pending.contains("0 files"));
        rt.update(|s, _| {
            s.apply_backend_event(BackendEvent::Server(ServerEvent::ChangesLoaded {
                conversation_id: 101,
                changes,
            }));
        });
        rt.frame(3.5);
        let ready = element_text_inside(&rt, "changes-tab");
        assert!(ready.contains("Working tree is clean"));
        assert!(!ready.contains("Loading changes"));
    }

    #[test]
    fn changes_initial_failure_replaces_spinner_and_retry_reloads_the_room() {
        let (mut rt, mut rx) = changes_runtime_with_files(Vec::new(), None, None, (1280.0, 800.0));
        let changes = rt.state.app.rooms[&101].changes.clone().unwrap();
        rt.update(|s, _| {
            s.app.rooms.get_mut(&101).unwrap().changes = None;
        });
        rt.frame(3.0);
        assert!(element_text_inside(&rt, "changes-tab").contains("Loading changes"));

        let failure = BackendEvent::ChangesLoadFailed {
            conv_id: 101,
            error: "Cannot reach the server".into(),
        };
        rt.update(|s, _| s.apply_backend_event(failure.clone()));
        rt.frame(3.5);
        let failed = element_text_inside(&rt, "changes-tab");
        assert!(failed.contains("Cannot reach the server") && failed.contains("Retry"));
        assert!(!failed.contains("Loading changes") && !failed.contains("clean"));

        drain_cmds(&mut rx);
        rt.click("changes-retry");
        rt.frame(4.0);
        assert!(
            drain_cmds(&mut rx)
                .iter()
                .any(|cmd| matches!(cmd, BackendCommand::App(AppAction::LoadChanges(101))))
        );
        assert!(element_text_inside(&rt, "changes-tab").contains("Loading changes"));

        rt.update(|s, _| {
            s.apply_backend_event(BackendEvent::Server(ServerEvent::ChangesLoaded {
                conversation_id: 101,
                changes,
            }));
            s.apply_backend_event(failure);
        });
        rt.frame(4.5);
        assert!(rt.state.app.rooms[&101].changes_error.is_none());
        assert!(element_text_inside(&rt, "changes-tab").contains("Working tree is clean"));
    }

    #[test]
    fn b109b_l026_long_diff_line_shows_visible_scrollbar_at_rest_without_overflow() {
        let rt = changes_runtime_with_patch("src/long.rs", long_line_patch(), (1280.0, 800.0));
        let k = build_kit_cached_for_state(&rt.state);
        let t = *k.ext::<PocketTokens>();
        let all = rt.elements();
        let diff_idx = all
            .iter()
            .position(|e| !e.exiting && e.key.as_deref() == Some("inspector-diff"))
            .expect("inspector-diff must render");

        let visible_x_thumbs = all
            .iter()
            .enumerate()
            .filter(|(idx, e)| {
                !e.exiting
                    && is_descendant_of(&all, *idx, diff_idx)
                    && e.rect[2] > e.rect[3]
                    && e.rect[2] > 0.0
                    && e.rect[3] > 0.0
                    && e.opacity > 0.0
                    && e.layer_opacity > 0.0
                    && e.effective_fill.unwrap_or(e.fill) == t.hair_strong
            })
            .count();
        assert!(
            visible_x_thumbs >= 1,
            "unwrapped 400-char diff line must show a visible horizontal scroll thumb at rest (L-026)"
        );
        assert_no_horizontal_overflow(&rt, "inspector-slot", "B1-09b long diff line at 1280x800");
    }

    #[test]
    fn b109b_l026_split_press_switches_diff_mode_in_same_frame() {
        let mut rt = changes_runtime_with_patch("src/long.rs", long_line_patch(), (1280.0, 800.0));
        assert_eq!(rt.state.diff_state.mode(), DiffMode::Unified);

        // Press the Split button in the toolbar; DiffState mode must switch in the same frame.
        rt.click("changes-mode-split");
        assert_eq!(
            rt.state.diff_state.mode(),
            DiffMode::Split,
            "pressing Split must switch DiffState mode immediately in the same frame"
        );
        assert_eq!(rt.state.app.diff_layout, DiffLayout::Split);
        assert!(rt.state.app.diff_split);

        rt.frame(0.016);
        assert_eq!(rt.state.diff_state.mode(), DiffMode::Split);

        // Press Unified; DiffState mode must switch back in the same frame.
        rt.click("changes-mode-unified");
        assert_eq!(rt.state.diff_state.mode(), DiffMode::Unified);
        assert_eq!(rt.state.app.diff_layout, DiffLayout::Unified);
        assert!(!rt.state.app.diff_split);
    }

    #[test]
    fn b109b_p206_auto_layout_splits_at_900_and_unifies_below() {
        let mut rt = changes_runtime_with_patch("src/long.rs", long_line_patch(), (1280.0, 800.0));
        assert_eq!(rt.state.app.diff_layout, DiffLayout::Auto);
        assert_eq!(rt.state.diff_state.mode(), DiffMode::Unified);

        // In Auto mode, widening the inspector to >= 900 pt switches to Split immediately.
        let mut switched = false;
        rt.update(|s, _| {
            switched = s.sync_changes_inspector_width(DIFF_AUTO_SPLIT_WIDTH);
        });
        assert!(switched, "crossing 900 pt in Auto mode must trigger a rebuild");
        assert_eq!(rt.state.diff_state.mode(), DiffMode::Split);
        assert!(rt.state.app.diff_split);

        // Explicit Unified stays Unified even at 1000 pt.
        rt.click("changes-mode-unified");
        assert_eq!(rt.state.diff_state.mode(), DiffMode::Unified);
        rt.update(|s, _| {
            assert!(!s.sync_changes_inspector_width(1000.0));
        });
        assert_eq!(rt.state.diff_state.mode(), DiffMode::Unified);

        // Returning to Auto while still >= 900 pt switches immediately to Split.
        rt.click("changes-mode-auto");
        assert_eq!(rt.state.diff_state.mode(), DiffMode::Split);

        // Narrowing below 900 pt switches Auto back to Unified.
        rt.update(|s, _| {
            assert!(s.sync_changes_inspector_width(DIFF_AUTO_SPLIT_WIDTH - 10.0));
        });
        assert_eq!(rt.state.diff_state.mode(), DiffMode::Unified);
    }

    #[test]
    fn b109b_p207_viewed_state_resets_when_patch_changes() {
        let patch_v1 = "diff --git a/src/app.rs b/src/app.rs\n\
                        --- a/src/app.rs\n\
                        +++ b/src/app.rs\n\
                        @@ -1,2 +1,2 @@\n\
                        -let a = 1;\n\
                        +let a = 2;\n"
            .to_string();
        let patch_v2 = "diff --git a/src/app.rs b/src/app.rs\n\
                        --- a/src/app.rs\n\
                        +++ b/src/app.rs\n\
                        @@ -1,2 +1,2 @@\n\
                        -let a = 1;\n\
                        +let a = 3;\n"
            .to_string();

        let mut rt = changes_runtime_with_patch("src/app.rs", patch_v1, (1280.0, 800.0));
        let key_v1 = rt
            .state
            .app
            .current_diff_viewed_key(101, "src/app.rs")
            .expect("v1 viewed key");

        rt.click("diff-header-viewed");
        rt.frame(0.016);
        assert!(
            rt.state.app.viewed_diff_keys.contains(&key_v1),
            "marking viewed must store the patch-hashed key"
        );
        assert!(
            element_text_inside(&rt, "changes-toolbar").contains("1 / 1 viewed"),
            "file must be marked viewed before patch changes: {}",
            element_text_inside(&rt, "changes-toolbar")
        );

        rt.update(|s, _| {
            s.apply_backend_event(BackendEvent::Server(ServerEvent::DiffLoaded {
                conversation_id: 101,
                path: "src/app.rs".into(),
                patch: patch_v2,
            }));
        });
        rt.frame(0.016);

        let key_v2 = rt
            .state
            .app
            .current_diff_viewed_key(101, "src/app.rs")
            .expect("v2 viewed key");
        assert_ne!(key_v1, key_v2, "viewed key must change when patch changes");
        assert!(
            element_text_inside(&rt, "changes-toolbar").contains("0 / 1 viewed"),
            "changing the patch must invalidate the viewed mark (P-207): {}",
            element_text_inside(&rt, "changes-toolbar")
        );
        assert!(
            rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("diff-header-stale")),
            "stale 'changed' badge must render after patch changes"
        );
    }

    #[test]
    fn b109b_p208_hidden_context_expand_fetches_and_attaches_file_text() {
        let mut full_lines: Vec<String> = (1..=35).map(|i| format!("line {i}")).collect();
        full_lines[1] = "line 2 edited".into();
        full_lines[32] = "line 33 edited".into();
        let full_text = format!("{}\n", full_lines.join("\n"));

        let patch = [
            "diff --git a/src/multi.rs b/src/multi.rs",
            "--- a/src/multi.rs",
            "+++ b/src/multi.rs",
            "@@ -1,4 +1,4 @@",
            " line 1",
            "-line 2",
            "+line 2 edited",
            " line 3",
            " line 4",
            "@@ -32,4 +32,4 @@",
            " line 32",
            "-line 33",
            "+line 33 edited",
            " line 34",
            " line 35",
            "",
        ]
        .join("\n");

        let (mut rt, mut rx) = changes_runtime_with_files(
            vec![ChangedFile {
                path: "src/multi.rs".into(),
                kind: "modified".into(),
                added: Some(2),
                removed: Some(2),
                by_pi: false,
                ..ChangedFile::default()
            }],
            Some("src/multi.rs"),
            Some(patch),
            (1280.0, 800.0),
        );
        drain_cmds(&mut rx);

        let hidden_before = rt.state.diff_state.hidden(0, 1).unwrap_or(0);
        assert!(
            hidden_before > 20,
            "multi-hunk diff must have hidden lines between hunks: {hidden_before}"
        );
        let rows_before = rt.state.diff_state.row_count();

        // Click an expand control in the gap between hunk 0 and hunk 1.
        let expand_el = rt
            .elements()
            .into_iter()
            .find(|e| {
                !e.exiting
                    && e.key.as_deref() == Some("Down")
                    && e.path.contains("inspector-diff")
            })
            .expect("DiffView must render an expand-context button on the gap");
        assert!(expand_el.rect[2] > 0.0 && expand_el.rect[3] > 0.0);
        rt.click("Down");
        rt.frame(0.016);

        let cmds = drain_cmds(&mut rx);
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::LoadDiffContext { conv_id: 101, path, file_idx: 0 } if path == "src/multi.rs"
            )),
            "clicking expand must queue LoadDiffContext: {cmds:?}"
        );

        // Stale/mismatched text must be rejected and not attach.
        rt.update(|s, _| {
            s.apply_backend_event(BackendEvent::DiffContextLoaded {
                conv_id: 101,
                path: "src/multi.rs".into(),
                file_idx: 0,
                text: Some("completely different content\n".into()),
            });
        });
        assert!(
            !rt.state.diff_state.can_expand(0),
            "mismatched file text must not attach"
        );

        // Trigger expand again and deliver matching full text.
        rt.click("Down");
        rt.frame(0.016);
        rt.update(|s, _| {
            s.apply_backend_event(BackendEvent::DiffContextLoaded {
                conv_id: 101,
                path: "src/multi.rs".into(),
                file_idx: 0,
                text: Some(full_text),
            });
        });
        rt.frame(0.016);

        assert!(rt.state.diff_state.can_expand(0));
        assert!(
            rt.state.diff_state.row_count() > rows_before,
            "attaching file text must expand hidden context rows: before={rows_before} after={}",
            rt.state.diff_state.row_count()
        );
        assert!(
            rt.state.diff_state.hidden(0, 1).unwrap_or(0) < hidden_before,
            "hidden line count must decrease after expand"
        );
    }

    #[test]
    fn b109b_p209_file_tree_joins_single_child_dirs_and_folds_without_overflow() {
        let files = vec![
            ChangedFile {
                path: "README.md".into(),
                kind: "modified".into(),
                added: Some(2),
                removed: Some(1),
                by_pi: false,
                ..ChangedFile::default()
            },
            ChangedFile {
                path: "crates/pp-desktop/src/alpha.rs".into(),
                kind: "modified".into(),
                added: Some(10),
                removed: Some(3),
                by_pi: true,
                ..ChangedFile::default()
            },
            ChangedFile {
                path: "crates/pp-desktop/src/beta.rs".into(),
                kind: "added".into(),
                added: Some(25),
                removed: Some(0),
                by_pi: false,
                ..ChangedFile::default()
            },
        ];
        let (mut rt, _rx) = changes_runtime_with_files(files, None, None, (1280.0, 800.0));

        // Single-child folders `crates` -> `pp-desktop` -> `src` must join into one folder row.
        assert!(
            rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("chg-dir-crates/pp-desktop/src")),
            "single-child directories must join into `crates/pp-desktop/src`"
        );
        assert!(
            rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("chg-crates/pp-desktop/src/alpha.rs")),
            "files inside an open folder must render"
        );

        // Narrow to 280 pt and confirm zero horizontal overflow in the tree strip.
        rt.update(|s, _| {
            s.inspector_pane.set_width(280.0);
        });
        rt.frame(0.016);
        assert_no_horizontal_overflow(&rt, "changes-file-strip", "B1-09b folder tree at 280 pt");

        // Clicking the folder header folds its children while keeping root files visible.
        rt.click("chg-dir-crates/pp-desktop/src");
        rt.frame(0.016);
        assert!(
            !rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("chg-crates/pp-desktop/src/alpha.rs")),
            "folding the directory must hide its child rows"
        );
        assert!(
            rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("chg-README.md")),
            "root-level files must remain visible when a folder is folded"
        );
    }

    #[test]
    fn t36_x54_revert_pending_changes_strip_memo_key_and_rebuilds_from_state() {
        let files = vec![ChangedFile {
            path: "src/app.rs".into(),
            kind: "modified".into(),
            added: Some(2),
            removed: Some(1),
            by_pi: false,
            ..ChangedFile::default()
        }];
        let (mut rt, _rx) = changes_runtime_with_files(files, None, None, (1280.0, 800.0));
        rt.state.now_secs = 10.0;
        rt.frame(0.016);
        assert_eq!(element_text_inside(&rt, "revert-src/app.rs"), "Revert");

        let key_before = {
            let room = rt.state.app.rooms.get(&101).expect("room 101");
            let files = room.changes.as_ref().map_or(&[][..], |c| c.files.as_slice());
            super::changes_strip_memo_key(&rt.state, 101, room, files, 0)
        };
        let sig_before = rt.state.revert_pending_memo_sig(101);
        // Mutate DesktopState directly (without any thread-local mirror): the strip memo key
        // must change and the row inside `changes-file-strip-memo` must render "Undo?".
        rt.update(|s, _| {
            s.changes_revert_pending
                .insert((101, "src/app.rs".into()), 10.0);
            s.bump_changes_ui();
        });
        rt.frame(0.016);

        let key_after = {
            let room = rt.state.app.rooms.get(&101).expect("room 101");
            let files = room.changes.as_ref().map_or(&[][..], |c| c.files.as_slice());
            super::changes_strip_memo_key(&rt.state, 101, room, files, 0)
        };
        let sig_after = rt.state.revert_pending_memo_sig(101);
        assert_ne!(
            sig_before, sig_after,
            "revert_pending_memo_sig must change when a file becomes revert-pending"
        );
        assert_ne!(
            key_before, key_after,
            "changes_strip_memo_key must change when a file becomes revert-pending"
        );
        assert_eq!(
            element_text_inside(&rt, "revert-src/app.rs"),
            "Undo?",
            "strip row must read revert state from DesktopState without a thread-local mirror"
        );

        // Expiring past 4 s via tick_revert_pending resets the memo signature and button text.
        rt.update(|s, tx| {
            assert!(s.tick_revert_pending(14.5, tx));
        });
        rt.frame(0.016);
        assert_eq!(rt.state.revert_pending_memo_sig(101), sig_before);
        assert_eq!(element_text_inside(&rt, "revert-src/app.rs"), "Revert");
    }

    #[test]
    fn t36_x54_row_and_keyboard_viewed_toggles_use_patch_hash() {
        let patch_v1 = "diff --git a/src/lib.rs b/src/lib.rs\n\
                        --- a/src/lib.rs\n\
                        +++ b/src/lib.rs\n\
                        @@ -1,2 +1,2 @@\n\
                        -let x = 1;\n\
                        +let x = 2;\n"
            .to_string();
        let patch_v2 = "diff --git a/src/lib.rs b/src/lib.rs\n\
                        --- a/src/lib.rs\n\
                        +++ b/src/lib.rs\n\
                        @@ -1,2 +1,2 @@\n\
                        -let x = 1;\n\
                        +let x = 99;\n"
            .to_string();

        let mut rt = changes_runtime_with_patch("src/lib.rs", patch_v1, (1280.0, 800.0));
        let key_v1 = rt
            .state
            .app
            .current_diff_viewed_key(101, "src/lib.rs")
            .expect("v1 viewed key");

        // 1) Row checkbox uses AppState::toggle_diff_viewed (records patch-hashed key).
        rt.click("chg-viewed-src/lib.rs");
        rt.frame(0.016);
        assert!(
            rt.state.app.viewed_diff_keys.contains(&key_v1),
            "row viewed toggle must record the patch-hashed key via toggle_diff_viewed"
        );
        assert!(rt.state.app.is_diff_viewed(101, "src/lib.rs"));

        // Clicking again clears both viewed_diffs and viewed_diff_keys.
        rt.click("chg-viewed-src/lib.rs");
        rt.frame(0.016);
        assert!(!rt.state.app.viewed_diff_keys.contains(&key_v1));
        assert!(!rt.state.app.is_diff_viewed(101, "src/lib.rs"));

        // 2) Keyboard `v` uses AppState::toggle_diff_viewed (records patch-hashed key).
        let key_v = rune::KeyEvent {
            key: rune::Key::Text("v".into()),
            mods: rune::Mods::default(),
        };
        let mut handled = false;
        rt.update(|s, tx| {
            handled = crate::keys::on_key(s, &key_v, tx);
        });
        rt.frame(0.016);
        assert!(handled, "`v` shortcut must be handled in Changes tab");
        assert!(
            rt.state.app.viewed_diff_keys.contains(&key_v1),
            "keyboard `v` toggle must record the patch-hashed key via toggle_diff_viewed"
        );

        // Changing the patch invalidates the keyboard-marked viewed state.
        rt.update(|s, _| {
            s.apply_backend_event(BackendEvent::Server(ServerEvent::DiffLoaded {
                conversation_id: 101,
                path: "src/lib.rs".into(),
                patch: patch_v2,
            }));
        });
        rt.frame(0.016);
        assert!(
            !rt.state.app.is_diff_viewed(101, "src/lib.rs"),
            "patch change must invalidate viewed state set via keyboard `v`"
        );
    }

    #[test]
    fn t36_x94_docked_changes_reaches_900_and_auto_splits_at_1920x1080() {
        let mut rt = changes_runtime_with_patch("src/long.rs", long_line_patch(), (1920.0, 1080.0));
        assert_eq!(rt.state.app.diff_layout, DiffLayout::Auto);

        rt.update(|s, _| {
            s.inspector_pane.set_width(DIFF_AUTO_SPLIT_WIDTH);
        });
        for _ in 0..6 {
            rt.frame(0.5);
        }

        let slot = crate::text_flow::check::rect_of(&rt, "inspector-slot");
        assert!(
            slot[2] >= DIFF_AUTO_SPLIT_WIDTH - 0.5,
            "docked Changes inspector at 1920x1080 must reach >= 900 pt, got {:.1}",
            slot[2]
        );
        assert!(
            rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("inspector-resize")),
            "inspector at 1920x1080 must be docked (resize gutter present)"
        );
        assert_eq!(
            rt.state.diff_state.mode(),
            DiffMode::Split,
            "Auto layout at 900 pt docked width must show Split diff"
        );
        assert!(rt.state.app.diff_split);
        assert_no_horizontal_overflow(&rt, "inspector-slot", "T-36 X-94 docked 900pt at 1920x1080");
    }

    #[test]
    fn t36_x24_pi_only_renders_group_and_jumps_to_entry() {
        use pp_protocol::types::PiEditedFile;

        let (mut rt, _rx) = changes_runtime_with_files(Vec::new(), None, None, (1280.0, 800.0));
        rt.update(|s, _| {
            s.app.server_meta.home = Some("/home/user".into());
            if let Some(room) = s.app.rooms.get_mut(&101)
                && let Some(changes) = room.changes.as_mut()
            {
                changes.pi_only = vec![
                    PiEditedFile {
                        path: "/home/user/project/src/alpha.rs".into(),
                        entry_id: 41,
                    },
                    PiEditedFile {
                        path: "/home/user/project/src/beta.rs".into(),
                        entry_id: 88,
                    },
                ];
            }
        });
        rt.frame(0.016);

        let group_text = element_text_inside(&rt, "changes-pi-only");
        assert!(
            group_text.contains("Pi also edited (no uncommitted change)"),
            "repo session with pi_only must show web group title: {group_text:?}"
        );
        let pi_rows: Vec<_> = rt
            .elements()
            .into_iter()
            .filter(|e| {
                !e.exiting
                    && e.key
                        .as_deref()
                        .is_some_and(|k| k.starts_with("chg-pi-only-"))
            })
            .collect();
        assert_eq!(pi_rows.len(), 2, "must render 2 pi_only rows");
        assert!(
            group_text.contains("~/project/src/alpha.rs")
                && group_text.contains("~/project/src/beta.rs"),
            "pi_only rows must shorten home paths: {group_text:?}"
        );
        assert!(
            group_text.contains("show"),
            "pi_only rows must include the 'show' label: {group_text:?}"
        );

        // Clicking a pi_only row jumps to its transcript entry.
        rt.click("chg-pi-only-1-88");
        rt.frame(0.016);
        assert_eq!(rt.state.scroll_to_entry_id, Some(88));
        assert_eq!(rt.state.highlighted_entry_id, Some(88));

        // Without a git repo, title matches web: "Pi wrote or edited".
        rt.update(|s, _| {
            if let Some(room) = s.app.rooms.get_mut(&101)
                && let Some(changes) = room.changes.as_mut()
            {
                changes.repo = None;
            }
        });
        rt.frame(0.016);
        let no_repo_text = element_text_inside(&rt, "changes-pi-only");
        assert!(
            no_repo_text.contains("Pi wrote or edited"),
            "non-repo session with pi_only must show 'Pi wrote or edited': {no_repo_text:?}"
        );

        // Narrow width with a very long path and alongside uncommitted changes must not overflow.
        rt.update(|s, _| {
            s.inspector_pane.set_width(280.0);
            if let Some(room) = s.app.rooms.get_mut(&101)
                && let Some(changes) = room.changes.as_mut()
            {
                changes.repo = Some(RepoMeta {
                    root: "/home/user/project".into(),
                    branch: Some("main".into()),
                    head: Some("abc1234".into()),
                });
                changes.files = vec![ChangedFile {
                    path: "src/changed.rs".into(),
                    kind: "modified".into(),
                    added: Some(3),
                    removed: Some(1),
                    by_pi: true,
                    ..ChangedFile::default()
                }];
                changes.pi_only[0].path =
                    "/home/user/very-long-directory-without-spaces/and-another-very-long-segment/deeply_nested_file_name.rs".into();
            }
        });
        for _ in 0..4 {
            rt.frame(0.5);
        }
        assert!(
            element_text_inside(&rt, "changes-pi-only")
                .contains("Pi also edited (no uncommitted change)"),
            "pi_only group must also render alongside uncommitted changed files"
        );
        assert_no_horizontal_overflow(&rt, "inspector-slot", "T-36 X-24 pi_only narrow 280pt");
    }

    const A11Y7_PREFIXES: &[&str] = &[
        "chg-", "changes-", "diff-", "open-", "revert-", "all", "All", "toggle",
    ];
    const A11Y7_TAB_BOUND: usize = 400;

    fn a11y7_demo_state() -> DesktopState {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.app.server_url = "https://pocket.example.test".into();
        st.app.connection = pp_state::ConnectionStatus::Connected {
            url: st.app.server_url.clone(),
        };
        st.app.user.id = "u-me".into();
        st.app.user.role = "owner".into();
        st.open_inspector(InspectorTab::Changes);
        st
    }

    fn a11y7_step_key(rt: &mut Runtime<DesktopState>, clock: &mut f64, key: rune::Key) {
        rt.key(rune::KeyEvent {
            key,
            mods: rune::Mods::NONE,
        });
        for _ in 0..3 {
            *clock += 0.25;
            rt.frame(*clock);
        }
    }

    fn a11y7_tab_to(rt: &mut Runtime<DesktopState>, clock: &mut f64, target: &str) -> usize {
        let mut seen = Vec::new();
        for step in 1..=A11Y7_TAB_BOUND {
            a11y7_step_key(rt, clock, rune::Key::Tab);
            let now = rt.presented_focus_key().map(str::to_owned);
            if now.as_deref() == Some(target) {
                eprintln!("A11Y-7 Tab to `{target}`: {step} presses");
                return step;
            }
            seen.push(now.unwrap_or_else(|| "<none>".into()));
        }
        panic!(
            "AY-07: {A11Y7_TAB_BOUND} Tab presses never reached `{target}`; focus visited: {}",
            seen.join(", ")
        );
    }

    fn a11y7_live(rt: &Runtime<DesktopState>, key: &str) -> rune::ElementInfo {
        rt.elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("AY-07: missing live element `{key}`"))
    }

    fn a11y7_assert_target_24(el: &rune::ElementInfo, key: &str) {
        assert!(
            el.target[2] >= 24.0 && el.target[3] >= 24.0,
            "AY-07: `{key}` hit target {:?} must be at least 24x24 pt",
            el.target
        );
    }

    #[inline(never)]
    fn a11y7_check_demo_tab_stops_and_targets() {
        let mut rt = Runtime::new(
            a11y7_demo_state(),
            crate::ui::render_root,
            (1280.0, 800.0),
            Env::new(true, 1.0),
        );
        let mut clock = 0.0;
        for _ in 0..6 {
            clock += 0.25;
            rt.frame(clock);
        }

        // At file 0, Prev is a disabled named button (T-121 pattern), not an unnamed raw hit.
        let prev = a11y7_live(&rt, "changes-prev-file");
        assert_eq!(prev.role, "button", "AY-07: `changes-prev-file` must have role button");
        assert!(prev.disabled, "AY-07: `changes-prev-file` must be disabled on the first file");
        assert!(!prev.focusable, "AY-07: disabled `changes-prev-file` must not be a Tab stop");
        let prev_name = prev.accessible_name.as_deref().unwrap_or("");
        assert!(
            prev_name.starts_with("Prev"),
            "AY-07: `changes-prev-file` name {prev_name:?} must start with \"Prev\""
        );

        let mut visited: Vec<String> = Vec::new();
        let mut first_key: Option<String> = None;
        for step in 1..=A11Y7_TAB_BOUND {
            a11y7_step_key(&mut rt, &mut clock, rune::Key::Tab);
            let cur = rt
                .presented_focus_key()
                .map_or_else(|| "<none>".to_owned(), str::to_owned);
            if step == 1 {
                first_key = Some(cur.clone());
            } else if first_key.as_deref() == Some(cur.as_str()) {
                eprintln!("A11Y-7 full Tab cycle in InspectorChanges: {} stops", visited.len());
                break;
            }
            visited.push(cur);
        }
        eprintln!("A11Y-7 visited {} Tab stops in InspectorChanges", visited.len());
        let changes_stops: Vec<&str> = visited
            .iter()
            .filter(|k| A11Y7_PREFIXES.iter().any(|p| k.starts_with(p)))
            .map(String::as_str)
            .collect();
        eprintln!(
            "A11Y-7 Changes panel Tab stops ({}): {:?}",
            changes_stops.len(),
            changes_stops
        );

        let required = [
            "changes-next-file",
            "changes-wrap-toggle",
            "changes-mode-auto",
            "changes-mode-unified",
            "changes-mode-split",
            "chg-dir-crates",
            "chg-dir-crates/pp-desktop/src/view",
            "chg-viewed-crates/pp-desktop/src/view/composer.rs",
            "chg-select-crates/pp-desktop/src/view/composer.rs",
            "open-crates/pp-desktop/src/view/composer.rs",
            "revert-crates/pp-desktop/src/view/composer.rs",
            "chg-viewed-crates/pp-desktop/src/view/transcript.rs",
            "chg-select-crates/pp-desktop/src/view/transcript.rs",
            "open-crates/pp-desktop/src/view/transcript.rs",
            "revert-crates/pp-desktop/src/view/transcript.rs",
            "chg-dir-crates/pp-state/src",
            "chg-viewed-crates/pp-state/src/reducer.rs",
            "chg-select-crates/pp-state/src/reducer.rs",
            "open-crates/pp-state/src/reducer.rs",
            "revert-crates/pp-state/src/reducer.rs",
            "toggle",
            "diff-header-viewed",
            "All",
        ];

        for key in required {
            assert!(
                visited.iter().any(|k| k == key),
                "AY-07: `{key}` must be a Tab stop in InspectorChanges; visited: {:?}",
                visited
                    .iter()
                    .filter(|k| A11Y7_PREFIXES.iter().any(|p| k.starts_with(p)))
                    .collect::<Vec<_>>()
            );
            let el = a11y7_live(&rt, key);
            assert!(el.focusable, "AY-07: `{key}` must be focusable");
            a11y7_assert_target_24(&el, key);
        }

        let viewed_chk = a11y7_live(&rt, "chg-viewed-crates/pp-desktop/src/view/composer.rs");
        assert_eq!(
            viewed_chk.role, "checkbox",
            "AY-07: file viewed toggle must have role checkbox"
        );
    }

    #[inline(never)]
    fn a11y7_check_keyboard_activation() {
        let mut rt = Runtime::new(
            a11y7_demo_state(),
            crate::ui::render_root,
            (1280.0, 800.0),
            Env::new(true, 1.0),
        );
        let mut clock = 0.0;
        for _ in 0..6 {
            clock += 0.25;
            rt.frame(clock);
        }
        let cid = rt.state.app.active_session.expect("active demo session");

        // Next file with Space, then Prev file with Return.
        a11y7_tab_to(&mut rt, &mut clock, "changes-next-file");
        let before_path = rt.state.app.rooms[&cid].selected_diff_path.clone();
        a11y7_step_key(&mut rt, &mut clock, rune::Key::Text(" ".into()));
        let after_next = rt.state.app.rooms[&cid].selected_diff_path.clone();
        assert_ne!(
            after_next, before_path,
            "AY-07: Space on `changes-next-file` must advance to the next file"
        );

        let prev = a11y7_live(&rt, "changes-prev-file");
        assert!(!prev.disabled && prev.focusable, "AY-07: Prev must enable on file 1");
        a11y7_assert_target_24(&prev, "changes-prev-file");
        a11y7_tab_to(&mut rt, &mut clock, "changes-prev-file");
        a11y7_step_key(&mut rt, &mut clock, rune::Key::Enter);
        assert_eq!(
            rt.state.app.rooms[&cid].selected_diff_path, before_path,
            "AY-07: Return on `changes-prev-file` must return to the first file"
        );

        // File viewed checkbox: Space toggles on, Return toggles off.
        let composer_path = "crates/pp-desktop/src/view/composer.rs";
        let viewed_key = format!("chg-viewed-{composer_path}");
        a11y7_tab_to(&mut rt, &mut clock, &viewed_key);
        assert!(!rt.state.app.is_diff_viewed(cid, composer_path));
        a11y7_step_key(&mut rt, &mut clock, rune::Key::Text(" ".into()));
        assert!(
            rt.state.app.is_diff_viewed(cid, composer_path),
            "AY-07: Space on `{viewed_key}` must mark the file viewed"
        );
        a11y7_step_key(&mut rt, &mut clock, rune::Key::Enter);
        assert!(
            !rt.state.app.is_diff_viewed(cid, composer_path),
            "AY-07: Return on `{viewed_key}` must mark the file unviewed"
        );

        // File select row: Return selects composer.rs.
        let select_key = format!("chg-select-{composer_path}");
        a11y7_tab_to(&mut rt, &mut clock, &select_key);
        a11y7_step_key(&mut rt, &mut clock, rune::Key::Enter);
        assert_eq!(
            rt.state.app.rooms[&cid].selected_diff_path.as_deref(),
            Some(composer_path),
            "AY-07: Return on `{select_key}` must select the file"
        );

        // Diff header Viewed toggle: Space marks viewed, Return unmarks.
        a11y7_tab_to(&mut rt, &mut clock, "diff-header-viewed");
        a11y7_step_key(&mut rt, &mut clock, rune::Key::Text(" ".into()));
        assert!(
            rt.state.app.is_diff_viewed(cid, composer_path),
            "AY-07: Space on `diff-header-viewed` must mark the file viewed"
        );
        a11y7_step_key(&mut rt, &mut clock, rune::Key::Enter);
        assert!(
            !rt.state.app.is_diff_viewed(cid, composer_path),
            "AY-07: Return on `diff-header-viewed` must mark the file unviewed"
        );

        // Diff header collapse toggle: Space collapses, Return expands.
        a11y7_tab_to(&mut rt, &mut clock, "toggle");
        assert!(!rt.state.diff_state.collapsed(0));
        a11y7_step_key(&mut rt, &mut clock, rune::Key::Text(" ".into()));
        assert!(
            rt.state.diff_state.collapsed(0),
            "AY-07: Space on diff `toggle` must collapse the file"
        );
        a11y7_step_key(&mut rt, &mut clock, rune::Key::Enter);
        assert!(
            !rt.state.diff_state.collapsed(0),
            "AY-07: Return on diff `toggle` must expand the file"
        );
    }

    #[inline(never)]
    fn a11y7_check_multi_hunk_and_pi_only() {
        use pp_protocol::types::PiEditedFile;

        let patch = [
            "diff --git a/src/multi.rs b/src/multi.rs",
            "--- a/src/multi.rs",
            "+++ b/src/multi.rs",
            "@@ -1,3 +1,3 @@",
            " line 1",
            "-line 2",
            "+line 2 edited",
            " line 3",
            "@@ -32,3 +32,3 @@",
            " line 32",
            "-line 33",
            "+line 33 edited",
            " line 34",
            "",
        ]
        .join("\n");
        let (mut rt, _rx) = changes_runtime_with_files(
            vec![ChangedFile {
                path: "src/multi.rs".into(),
                kind: "modified".into(),
                added: Some(2),
                removed: Some(2),
                by_pi: false,
                ..ChangedFile::default()
            }],
            Some("src/multi.rs"),
            Some(patch),
            (1280.0, 800.0),
        );
        rt.update(|s, _| {
            if let Some(room) = s.app.rooms.get_mut(&101)
                && let Some(changes) = room.changes.as_mut()
            {
                changes.pi_only = vec![PiEditedFile {
                    path: "src/touched.rs".into(),
                    entry_id: 42,
                }];
            }
            s.bump_changes_ui();
        });
        for _ in 0..4 {
            rt.frame(0.25);
        }

        for key in ["Down", "Up", "all", "chg-pi-only-0-42"] {
            let el = a11y7_live(&rt, key);
            assert!(el.focusable, "AY-07: `{key}` must be focusable");
            a11y7_assert_target_24(&el, key);
        }
        let all_el = a11y7_live(&rt, "all");
        let all_name = all_el.accessible_name.as_deref().unwrap_or("");
        assert!(
            all_name.to_ascii_lowercase().starts_with("28 unchanged lines"),
            "AY-07: `all` label {all_name:?} must start with visible text \"28 unchanged lines\""
        );
        let pi_el = a11y7_live(&rt, "chg-pi-only-0-42");
        let pi_name = pi_el.accessible_name.as_deref().unwrap_or("");
        assert!(
            pi_name.starts_with("src/touched.rs"),
            "AY-07: `chg-pi-only-0-42` label {pi_name:?} must start with visible text"
        );
    }

    #[test]
    fn a11y7_changes_controls_are_tab_stops() {
        a11y7_check_demo_tab_stops_and_targets();
        a11y7_check_keyboard_activation();
        a11y7_check_multi_hunk_and_pi_only();
    }

    #[inline(never)]
    fn a11y7_check_visible_names_and_narrow_fit() {
        let mut rt = Runtime::new(
            a11y7_demo_state(),
            crate::ui::render_root,
            (1280.0, 800.0),
            Env::new(true, 1.0),
        );
        let mut clock = 0.0;
        for _ in 0..6 {
            clock += 0.25;
            rt.frame(clock);
        }

        for (key, expected_prefix) in [
            ("chg-dir-crates", "crates/ 4"),
            ("chg-dir-crates/pp-desktop/src/view", "pp-desktop/src/view/ 2"),
            ("chg-dir-crates/pp-state/src", "pp-state/src/ 2"),
        ] {
            let el = a11y7_live(&rt, key);
            let name = el.accessible_name.as_deref().unwrap_or("");
            assert!(
                name.starts_with(expected_prefix),
                "AY-07: `{key}` name {name:?} must start with visible text {expected_prefix:?}"
            );
            assert!(
                name.to_ascii_lowercase().contains("collapse"),
                "AY-07: expanded `{key}` name {name:?} must mention collapse"
            );
        }

        // Collapsing a folder flips the accessible name to mention expand while keeping the prefix.
        rt.click("chg-dir-crates/pp-state/src");
        for _ in 0..3 {
            clock += 0.25;
            rt.frame(clock);
        }
        let folded = a11y7_live(&rt, "chg-dir-crates/pp-state/src");
        let folded_name = folded.accessible_name.as_deref().unwrap_or("");
        assert!(
            folded_name.starts_with("pp-state/src/ 2")
                && folded_name.to_ascii_lowercase().contains("expand"),
            "AY-07: collapsed folder name {folded_name:?} must start with visible text and say expand"
        );

        // Diff header Viewed starts with "Viewed" both unviewed and viewed.
        let unviewed = a11y7_live(&rt, "diff-header-viewed");
        let unviewed_name = unviewed.accessible_name.as_deref().unwrap_or("");
        assert!(
            unviewed_name.starts_with("Viewed"),
            "AY-07: unviewed `diff-header-viewed` name {unviewed_name:?} must start with \"Viewed\""
        );
        rt.click("diff-header-viewed");
        for _ in 0..3 {
            clock += 0.25;
            rt.frame(clock);
        }
        let viewed = a11y7_live(&rt, "diff-header-viewed");
        let viewed_name = viewed.accessible_name.as_deref().unwrap_or("");
        assert!(
            viewed_name.starts_with("Viewed"),
            "AY-07: viewed `diff-header-viewed` name {viewed_name:?} must start with \"Viewed\""
        );

        // DiffView unchanged-lines "all" button (hunk 1, >20 hidden lines) starts with its visible count text.
        let all_el = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some("all") && e.role == "button")
            .expect("AY-07: missing expandable `all` button in demo diff");
        let all_name = all_el.accessible_name.as_deref().unwrap_or("");
        assert!(
            all_name.to_ascii_lowercase().starts_with("132 unchanged lines"),
            "AY-07: `all` name {all_name:?} must start with \"132 unchanged lines\""
        );

        // Narrow width must still fit without horizontal overflow after 24pt targets.
        rt.update(|s, _| {
            s.inspector_pane.set_width(280.0);
        });
        for _ in 0..4 {
            clock += 0.25;
            rt.frame(clock);
        }
        assert_no_horizontal_overflow(&rt, "changes-file-strip", "AY-07 narrow 280pt file strip");
    }

    #[test]
    fn a11y7_changes_names_start_with_visible_text() {
        a11y7_check_visible_names_and_narrow_fit();
        let got = crate::ui::a11y_budget_tests::measure_prefixes(
            crate::ui::a11y_budget_tests::View::InspectorChanges,
            (1280.0, 800.0),
            A11Y7_PREFIXES,
        );
        assert_eq!(
            got,
            crate::ui::a11y_budget_tests::Counts::default(),
            "AY-07: InspectorChanges A11Y-7 prefixes must have zero audit issues and zero raw hits"
        );
    }
}
