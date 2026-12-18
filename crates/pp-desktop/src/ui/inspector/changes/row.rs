use std::hash::{Hash, Hasher};

use pp_protocol::types::{ChangedFile, ConversationId};
use pp_state::{AppAction, InspectorTab};
use rune::{Color, Cursor, El, TextStyle, Tx, WakeKey, el, row, text};
use rune_kit::{Kit, headless};

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;
use crate::ui::sheets_settings::widgets::{kit_focus_ring, sheet_button};

use super::super::files::is_image_path;
use super::super::widgets::badge_pill;

/// Confirmation window in seconds for two-step Revert/Delete (matches `web/diff.js:1366`).
pub(crate) const REVERT_CONFIRM_SECS: f64 = 4.0;

/// Keyed wake handle for expiring armed two-step revert confirmations.
const REVERT_WAKE_KEY: WakeKey = WakeKey::new(0x5245_5654_4346);

/// Returns `true` for files that are new since the last commit (reverting them deletes the file).
pub(crate) fn is_new_file_kind(kind: &str) -> bool {
    matches!(
        kind.trim().to_ascii_lowercase().as_str(),
        "new" | "added" | "a" | "n" | "untracked" | "?"
    )
}

/// Returns `true` for files that are deleted and therefore cannot be opened in the file viewer.
pub(crate) fn is_deleted_file_kind(kind: &str) -> bool {
    matches!(
        kind.trim().to_ascii_lowercase().as_str(),
        "d" | "deleted" | "removed"
    )
}

/// Returns `true` for renamed files, which cannot be reverted (`web/diff.js:1399`).
pub(crate) fn is_renamed_file_kind(kind: &str) -> bool {
    matches!(kind.trim().to_ascii_lowercase().as_str(), "r" | "renamed")
}

/// Info notice text shown after reverting or deleting a changed file (`web/diff.js:1375-1380`).
pub(crate) fn revert_notice_text(path: &str, is_new: bool) -> String {
    if is_new {
        format!("Deleted {path}.")
    } else {
        format!("{path} is as the last commit has it.")
    }
}

fn is_within_confirm_window(now: f64, armed_at: f64) -> bool {
    let elapsed = now - armed_at;
    elapsed.is_finite() && (0.0..REVERT_CONFIRM_SECS).contains(&elapsed)
}

impl DesktopState {
    /// Returns `true` if `(cid, path)` has an active two-step revert confirmation within 4 s.
    pub(crate) fn is_revert_pending(&self, cid: ConversationId, path: &str) -> bool {
        self.changes_revert_pending
            .get(&(cid, path.to_string()))
            .is_some_and(|&armed_at| is_within_confirm_window(self.now_secs, armed_at))
    }

    /// Removes any two-step revert confirmations whose 4 s window has expired.
    pub(crate) fn prune_expired_revert_pending(&mut self) -> bool {
        let now = self.now_secs;
        let before = self.changes_revert_pending.len();
        self.changes_revert_pending
            .retain(|_, &mut armed_at| is_within_confirm_window(now, armed_at));
        let pruned = self.changes_revert_pending.len() != before;
        if pruned {
            self.bump_changes_ui();
        }
        pruned
    }

    /// Schedules (or cancels) the keyed wake for the soonest pending revert confirmation expiry.
    fn schedule_revert_wake(&self, tx: &mut Tx) {
        let earliest = self
            .changes_revert_pending
            .values()
            .copied()
            .filter(|at| at.is_finite())
            .map(|at| at + REVERT_CONFIRM_SECS)
            .reduce(f64::min);
        match earliest {
            Some(due) => tx.wake_at_key(REVERT_WAKE_KEY, due),
            None => tx.cancel_wake(REVERT_WAKE_KEY),
        }
    }

    /// Advances armed revert confirmations on logical clock `now`, returning `true` when any
    /// confirmation expired so the caller can rebuild the UI.
    pub(crate) fn tick_revert_pending(&mut self, now: f64, tx: &mut Tx) -> bool {
        self.now_secs = now;
        let changed = self.prune_expired_revert_pending();
        self.schedule_revert_wake(tx);
        changed
    }

    /// Compact memo signature of active pending revert confirmations for `cid`.
    pub(crate) fn revert_pending_memo_sig(&self, cid: ConversationId) -> u64 {
        let mut active: Vec<&str> = self
            .changes_revert_pending
            .iter()
            .filter_map(|((id, path), &armed_at)| {
                (*id == cid && is_within_confirm_window(self.now_secs, armed_at))
                    .then_some(path.as_str())
            })
            .collect();
        active.sort_unstable();
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        active.hash(&mut hasher);
        hasher.finish()
    }

    /// Handles a press on a changed file's Revert/Delete button:
    /// - Viewers (`!can_steer`) cannot revert.
    /// - First press arms the confirmation for 4 s and dispatches nothing.
    /// - Second press within 4 s dispatches [`AppAction::RevertChange`] with `is_new` (the worker
    ///   emits the web completion notice once the server confirms; offline demo pushes it locally).
    /// - A press after more than 4 s re-arms instead of reverting.
    pub(crate) fn press_revert_change(
        &mut self,
        cid: ConversationId,
        path: &str,
        is_new: bool,
        tx: Option<&mut Tx>,
    ) -> bool {
        if !crate::ui::boards::can_steer(self) {
            return false;
        }
        self.prune_expired_revert_pending();
        let key = (cid, path.to_string());
        let dispatched = if self.is_revert_pending(cid, path) {
            self.changes_revert_pending.remove(&key);
            self.bump_changes_ui();
            let offline_demo = self.app.demo_mode || self.cmd_tx.is_none();
            self.dispatch(AppAction::RevertChange {
                id: cid,
                path: path.to_string(),
                is_new,
            });
            if offline_demo {
                self.app
                    .push_notice("info", revert_notice_text(path, is_new));
            }
            true
        } else {
            self.changes_revert_pending.insert(key, self.now_secs);
            self.bump_changes_ui();
            false
        };
        if let Some(tx) = tx {
            self.schedule_revert_wake(tx);
        }
        dispatched
    }

    /// Opens a changed file in the in-app Files inspector viewer (`files.rs:273-284`).
    pub(crate) fn open_changed_file(&mut self, cid: ConversationId, path: &str) {
        if let Some(r) = self.app.rooms.get_mut(&cid) {
            r.selected_file_path = Some(path.to_string());
        }
        if self.app.inspector != InspectorTab::Files {
            self.open_inspector(InspectorTab::Files);
        }
        self.dispatch(AppAction::ViewFile {
            id: cid,
            path: path.to_string(),
        });
        if is_image_path(path) {
            self.ensure_file_image(cid, path);
        }
    }
}

/// Renders a changed-file row reading the pending revert state and steer permission directly
/// from [`DesktopState`].
#[allow(clippy::too_many_arguments)]
pub(super) fn render_changed_file_row_for_state(
    s: &DesktopState,
    cid: ConversationId,
    idx: usize,
    file: &ChangedFile,
    selected: bool,
    viewed: bool,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let confirming = s.is_revert_pending(cid, &file.path);
    let can_revert = crate::ui::boards::can_steer(s) && !is_renamed_file_kind(&file.kind);
    let (badge_ch, badge_fg, badge_bg) = change_kind_badge(&file.kind, t);
    let is_new = is_new_file_kind(&file.kind);
    let is_deleted = is_deleted_file_kind(&file.kind);
    let path_for_viewed = file.path.clone();
    let path_for_diff = file.path.clone();
    let path_for_open = file.path.clone();
    let path_for_revert = file.path.clone();

    let viewed_box = row()
        .size(16.0, 16.0)
        .center()
        .radius(4.0)
        .fill(if viewed { t.ok_soft } else { t.well })
        .border(
            1.0,
            if viewed {
                t.ok.alpha(0.60)
            } else {
                t.hair_strong
            },
        )
        .child(if viewed {
            icons::svg(&icons::CHECK, 11.0, t.ok).a11y_hidden()
        } else {
            el()
        });
    let viewed_hit = row()
        .key(format!("chg-viewed-{}", file.path))
        .size(24.0, 24.0)
        .center()
        .radius(t.r_row)
        .hover_fill(if viewed { t.ok.alpha(0.24) } else { k.c.hover })
        .cursor(Cursor::Pointer)
        .hit()
        .help(if viewed {
            "Viewed — click to mark unviewed"
        } else {
            "Mark file as viewed"
        })
        .child(viewed_box);
    let viewed_btn = headless::Checkbox::new(viewed, kit_focus_ring(viewed_hit, k))
        .label(format!("Viewed, {}", file.path))
        .on_toggle(move |st: &mut DesktopState| {
            let patch = st
                .app
                .rooms
                .get(&cid)
                .filter(|r| r.selected_diff_path.as_deref() == Some(path_for_viewed.as_str()))
                .and_then(|r| r.selected_diff_patch.clone());
            st.app
                .toggle_diff_viewed(cid, &path_for_viewed, patch.as_deref());
            st.bump_changes_ui();
            st.save_prefs();
        })
        .build()
        .press_on_return();

    let mut select_label = format!("{badge_ch} {}", file.path);
    let mut select_body = row()
        .key(format!("chg-select-{}", file.path))
        .grow(1.0)
        .fluid()
        .min_w(24.0)
        .min_h(24.0)
        .gap(5.0)
        .items_center()
        .radius(t.r_row)
        .child(
            el().size(18.0, 18.0)
                .center()
                .radius(4.0)
                .fill(badge_bg)
                .child(text(badge_ch).font(k.ty.small_medium).color(badge_fg)),
        )
        .child(
            text(&file.path)
                .font(k.ty.small_medium)
                .color(if selected {
                    t.text
                } else if viewed {
                    t.muted
                } else {
                    t.body
                })
                .grow(1.0)
                .fluid()
                .truncate(),
        );

    if file.by_pi {
        select_label.push_str(" Pi");
        select_body = select_body.child(badge_pill("Pi", t.brand, t.brand_soft, k, t));
    }

    let added_n = file.added.filter(|&n| n > 0);
    let removed_n = file.removed.filter(|&n| n > 0);
    if added_n.is_some() || removed_n.is_some() {
        let stat_style = TextStyle::new(11.0, 600.0).mono().lh(13.0);
        let mut stats = row()
            .px(5.0)
            .py(1.5)
            .gap(4.0)
            .items_center()
            .radius(t.r_pill)
            .fill(t.well);
        if let Some(added) = added_n {
            select_label.push_str(&format!(" +{added}"));
            stats = stats.child(text(format!("+{added}")).font(stat_style).color(t.ok));
        }
        if let Some(removed) = removed_n {
            select_label.push_str(&format!(" −{removed}"));
            stats = stats.child(text(format!("−{removed}")).font(stat_style).color(t.err));
        }
        select_body = select_body.child(stats);
    }

    let select_part = sheet_button(
        select_body,
        select_label,
        false,
        k,
        move |st: &mut DesktopState| {
            st.diff_selected_idx = idx;
            if let Some(r) = st.app.rooms.get_mut(&cid) {
                r.selected_diff_path = Some(path_for_diff.clone());
            }
            st.dispatch(AppAction::LoadDiff {
                id: cid,
                path: path_for_diff.clone(),
            });
            st.sync_diff_state();
            st.diff_state.set_wrap(st.diff_wrap);
            st.bump_changes_ui();
        },
    );

    let open_btn = (!is_deleted).then(|| {
        let open_body = row()
            .key(format!("open-{}", file.path))
            .min_w(24.0)
            .min_h(24.0)
            .px(6.0)
            .py(2.0)
            .gap(3.5)
            .items_center()
            .radius(t.r_row)
            .fill(Color::TRANSPARENT)
            .border(1.0, t.hair)
            .hover_fill(t.card_raised)
            .hover_border(t.hair_strong)
            .help("Open the file")
            .child(icons::svg(&icons::FILE, 11.5, t.muted).a11y_hidden())
            .child(text("Open").font(k.ty.small).color(t.muted));
        sheet_button(
            open_body,
            format!("Open {}", file.path),
            false,
            k,
            move |st: &mut DesktopState| {
                st.open_changed_file(cid, &path_for_open);
            },
        )
    });

    let revert_btn = can_revert.then(|| {
        let (revert_text, revert_a11y, revert_help) = match (is_new, confirming) {
            (true, false) => (
                "Delete",
                format!("Delete new file {}", file.path),
                "Delete this new file",
            ),
            (true, true) => (
                "Delete?",
                format!("Delete? Confirm deleting new file {}", file.path),
                "Click again to delete this new file",
            ),
            (false, false) => (
                "Revert",
                format!("Revert {}", file.path),
                "Undo the changes to this file",
            ),
            (false, true) => (
                "Undo?",
                format!("Undo? Confirm revert {}", file.path),
                "Click again to throw these changes away",
            ),
        };

        let mut btn = row()
            .key(format!("revert-{}", file.path))
            .min_w(24.0)
            .min_h(24.0)
            .px(6.5)
            .py(2.0)
            .gap(3.5)
            .items_center()
            .radius(t.r_row)
            .fill(if confirming {
                t.err_soft
            } else {
                Color::TRANSPARENT
            })
            .border(
                1.0,
                if confirming {
                    t.err.alpha(0.55)
                } else {
                    t.hair
                },
            )
            .hover_fill(if confirming {
                t.err.alpha(0.24)
            } else {
                t.err_soft
            })
            .hover_border(t.err.alpha(if confirming { 0.75 } else { 0.45 }))
            .help(revert_help);

        if !confirming {
            let icon = if is_new {
                &icons::TRASH
            } else {
                &icons::HISTORY
            };
            btn = btn.child(
                el().key(format!("revert-icon-{}", file.path))
                    .child(icons::svg(icon, 11.5, t.muted).a11y_hidden()),
            );
        }

        let btn = btn.child(
            text(revert_text)
                .key(format!("revert-label-{}", file.path))
                .font(if confirming {
                    k.ty.small_medium
                } else {
                    k.ty.small
                })
                .color(if confirming { t.err } else { t.muted }),
        );
        let btn = kit_focus_ring(btn.cursor(Cursor::Pointer).hit(), k);
        headless::Button::new(btn)
            .label(revert_a11y)
            .press_on_return(true)
            .on_press(move |st: &mut DesktopState, tx: &mut Tx| {
                st.press_revert_change(cid, &path_for_revert, is_new, Some(tx));
            })
            .build()
    });

    let mut row_el = row()
        .key(format!("chg-{}", file.path))
        .w_full()
        .min_w(0.0)
        .px(4.0)
        .py(2.0)
        .gap(4.0)
        .items_center()
        .radius(t.r_row)
        .fill(if selected {
            t.brand_soft
        } else {
            Color::TRANSPARENT
        })
        .border(
            1.0,
            if selected {
                t.brand.alpha(0.35)
            } else {
                Color::TRANSPARENT
            },
        )
        .hover_fill(if selected { t.brand_soft } else { k.c.hover })
        .child(viewed_btn)
        .child(select_part);

    if let Some(open) = open_btn {
        row_el = row_el.child(open);
    }

    if let Some(revert) = revert_btn {
        row_el = row_el.child(revert);
    }

    row_el
}

pub(super) fn change_kind_badge(kind: &str, t: &PocketTokens) -> (&'static str, Color, Color) {
    match kind.trim().to_ascii_lowercase().as_str() {
        "m" | "modified" => ("M", t.warn, t.warn_soft),
        "a" | "added" => ("A", t.ok, t.ok_soft),
        "d" | "deleted" | "removed" => ("D", t.err, t.err_soft),
        "r" | "renamed" => ("R", t.link, t.card_raised),
        "n" | "new" | "untracked" | "?" => ("N", t.ok, t.ok_soft),
        _ => ("M", t.warn, t.warn_soft),
    }
}

#[cfg(test)]
mod tests {
    use pp_protocol::types::{ChangedFile, ChangesResponse, RepoMeta, SessionListItem};
    use pp_state::{AppAction, InspectorTab, RoomState};
    use rune::{Cx, El, Env, Runtime, col};
    use tokio::sync::mpsc as tokio_mpsc;

    use crate::app_state::DesktopState;
    use crate::text_flow::check::assert_no_horizontal_overflow;
    use crate::theme_kit::{PocketTokens, build_kit_cached_for_state};
    use crate::worker::BackendCommand;

    use super::{render_changed_file_row_for_state, revert_notice_text};

    fn changes_runtime(
        files: Vec<ChangedFile>,
        now_secs: f64,
    ) -> (
        Runtime<DesktopState>,
        tokio_mpsc::UnboundedReceiver<BackendCommand>,
    ) {
        let (tx, rx) = tokio_mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, false);
        st.now_secs = now_secs;
        let cid = 101;
        st.app.sessions.push(SessionListItem {
            id: cid,
            title: Some("Changes check".into()),
            cwd: "/tmp/demo".into(),
            ..Default::default()
        });
        let mut room = RoomState::default();
        room.header.id = cid;
        room.header.title = "Changes check".into();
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

        let mut rt = Runtime::new(
            st,
            crate::ui::render_root,
            (1440.0, 900.0),
            Env::new(true, 1.0),
        );
        for step in 0..4 {
            rt.frame(step as f64 * 0.016);
        }
        (rt, rx)
    }

    fn drain_cmds(rx: &mut tokio_mpsc::UnboundedReceiver<BackendCommand>) -> Vec<BackendCommand> {
        let mut out = Vec::new();
        while let Ok(cmd) = rx.try_recv() {
            out.push(cmd);
        }
        out
    }

    fn element_text_inside(rt: &Runtime<DesktopState>, parent_key: &str) -> String {
        let all = rt.elements();
        let Some(p_idx) = all
            .iter()
            .position(|e| !e.exiting && e.key.as_deref() == Some(parent_key))
        else {
            panic!("missing element `{parent_key}`");
        };
        let mut parts = Vec::new();
        for (idx, e) in all.iter().enumerate() {
            if e.exiting {
                continue;
            }
            let mut cur = Some(idx);
            let mut inside = false;
            while let Some(i) = cur {
                if i == p_idx {
                    inside = true;
                    break;
                }
                cur = all[i].parent;
            }
            if inside && let Some(txt) = &e.text {
                parts.push(txt.as_str());
            }
        }
        parts.join(" ")
    }

    #[test]
    fn b109a_revert_requires_two_presses_within_four_seconds() {
        let files = vec![ChangedFile {
            path: "app.rs".into(),
            kind: "modified".into(),
            added: Some(4),
            removed: Some(1),
            by_pi: false,
            ..ChangedFile::default()
        }];
        let (mut rt, mut rx) = changes_runtime(files, 10.0);
        drain_cmds(&mut rx);

        // Accessible name names the action and file.
        let revert_el = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some("revert-app.rs"))
            .expect("revert button must render");
        assert_eq!(
            revert_el.accessible_name.as_deref(),
            Some("Revert app.rs"),
            "accessible name must say what Revert does"
        );
        assert!(
            revert_el.focusable,
            "revert button must be keyboard focusable"
        );

        // First press arms confirmation; no RevertChange is queued.
        rt.click("revert-app.rs");
        rt.frame(0.016);
        let cmds = drain_cmds(&mut rx);
        assert!(
            !cmds
                .iter()
                .any(|c| matches!(c, BackendCommand::App(AppAction::RevertChange { .. }))),
            "first press must NOT queue RevertChange: {cmds:?}"
        );
        assert_eq!(element_text_inside(&rt, "revert-app.rs"), "Undo?");
        assert_eq!(
            rt.state.changes_revert_pending.get(&(101, "app.rs".into())),
            Some(&10.0)
        );

        // Second press within 4 s queues RevertChange with is_new: false; the worker emits the
        // completion notice once the server confirms (no premature optimistic notice).
        rt.state.now_secs = 12.5;
        rt.click("revert-app.rs");
        rt.frame(0.016);
        let cmds = drain_cmds(&mut rx);
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::App(AppAction::RevertChange {
                    id: 101,
                    path,
                    is_new: false
                }) if path == "app.rs"
            )),
            "second press within 4 s must queue RevertChange(is_new: false): {cmds:?}"
        );
        assert!(
            rt.state.app.notices.is_empty(),
            "connected revert must wait for worker completion notice: {:?}",
            rt.state.app.notices
        );
        assert_eq!(
            revert_notice_text("app.rs", false),
            "app.rs is as the last commit has it."
        );
        assert_eq!(element_text_inside(&rt, "revert-app.rs"), "Revert");

        // Arm again at t = 20.0, then inject t = 24.5 (> 4 s): second press must NOT revert.
        rt.state.now_secs = 20.0;
        rt.click("revert-app.rs");
        rt.frame(0.016);
        drain_cmds(&mut rx);

        rt.state.now_secs = 24.5;
        rt.click("revert-app.rs");
        rt.frame(0.016);
        let cmds = drain_cmds(&mut rx);
        assert!(
            !cmds
                .iter()
                .any(|c| matches!(c, BackendCommand::App(AppAction::RevertChange { .. }))),
            "second press after > 4 s must NOT queue RevertChange: {cmds:?}"
        );
        assert_eq!(
            rt.state.changes_revert_pending.get(&(101, "app.rs".into())),
            Some(&24.5),
            "expired second press re-arms confirmation at the new timestamp"
        );
    }

    #[test]
    fn b109a_added_file_shows_delete_wording_and_notice() {
        let files = vec![
            ChangedFile {
                path: "new_file.rs".into(),
                kind: "added".into(),
                added: Some(12),
                removed: Some(0),
                by_pi: true,
                ..ChangedFile::default()
            },
            ChangedFile {
                path: "untracked.rs".into(),
                kind: "new".into(),
                added: Some(3),
                removed: Some(0),
                by_pi: false,
                ..ChangedFile::default()
            },
        ];
        let (mut rt, mut rx) = changes_runtime(files, 10.0);
        drain_cmds(&mut rx);

        for path in ["new_file.rs", "untracked.rs"] {
            let key = format!("revert-{path}");
            let revert_el = rt
                .elements()
                .into_iter()
                .find(|e| !e.exiting && e.key.as_deref() == Some(key.as_str()))
                .expect("delete button must render");
            assert_eq!(
                revert_el.accessible_name.as_deref(),
                Some(format!("Delete new file {path}").as_str()),
                "accessible name must warn that the new file is deleted"
            );
            assert_eq!(element_text_inside(&rt, &key), "Delete");
        }

        // First press switches to "Delete?" and queues nothing.
        rt.click("revert-new_file.rs");
        rt.frame(0.016);
        let cmds = drain_cmds(&mut rx);
        assert!(
            !cmds
                .iter()
                .any(|c| matches!(c, BackendCommand::App(AppAction::RevertChange { .. }))),
            "first press on added file must NOT queue RevertChange"
        );
        assert_eq!(element_text_inside(&rt, "revert-new_file.rs"), "Delete?");

        // Second press within 4 s queues RevertChange with is_new: true; worker emits notice.
        rt.state.now_secs = 11.0;
        rt.click("revert-new_file.rs");
        rt.frame(0.016);
        let cmds = drain_cmds(&mut rx);
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::App(AppAction::RevertChange {
                    id: 101,
                    path,
                    is_new: true
                }) if path == "new_file.rs"
            )),
            "second press on added file must queue RevertChange(is_new: true): {cmds:?}"
        );
        assert!(
            rt.state.app.notices.is_empty(),
            "connected delete must wait for worker completion notice: {:?}",
            rt.state.app.notices
        );
        assert_eq!(revert_notice_text("new_file.rs", true), "Deleted new_file.rs.");
    }

    #[test]
    fn b109a_open_button_opens_file_in_viewer() {
        let files = vec![
            ChangedFile {
                path: "src/app.rs".into(),
                kind: "modified".into(),
                added: Some(5),
                removed: Some(2),
                by_pi: false,
                ..ChangedFile::default()
            },
            ChangedFile {
                path: "removed.rs".into(),
                kind: "deleted".into(),
                added: Some(0),
                removed: Some(10),
                by_pi: false,
                ..ChangedFile::default()
            },
        ];
        let (mut rt, mut rx) = changes_runtime(files, 10.0);
        drain_cmds(&mut rx);

        let open_el = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some("open-src/app.rs"))
            .expect("Open button must render for non-deleted file");
        assert_eq!(
            open_el.accessible_name.as_deref(),
            Some("Open src/app.rs"),
            "Open button must have an accessible name"
        );
        assert!(open_el.focusable, "Open button must be keyboard focusable");
        assert!(
            !rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("open-removed.rs")),
            "deleted files must not show an Open button"
        );

        rt.click("open-src/app.rs");
        rt.frame(0.016);

        let room = rt.state.app.rooms.get(&101).expect("room 101");
        assert_eq!(room.selected_file_path.as_deref(), Some("src/app.rs"));
        assert_eq!(rt.state.app.inspector, InspectorTab::Files);
        let cmds = drain_cmds(&mut rx);
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::App(AppAction::ViewFile { id: 101, path }) if path == "src/app.rs"
            )),
            "clicking Open must queue AppAction::ViewFile: {cmds:?}"
        );
    }

    #[test]
    fn b109a_state_render_expires_pending_after_four_seconds() {
        fn view(s: &DesktopState, _cx: &mut Cx<DesktopState>) -> El {
            let file = ChangedFile {
                path: "app.rs".into(),
                kind: "modified".into(),
                added: Some(1),
                removed: Some(0),
                by_pi: false,
                ..ChangedFile::default()
            };
            let k = build_kit_cached_for_state(s);
            let t = k.ext::<PocketTokens>();
            col()
                .key("row-host")
                .w(420.0)
                .child(render_changed_file_row_for_state(
                    s, 101, 0, &file, false, false, &k, &t,
                ))
        }

        let mut st = DesktopState::new_with_demo(None, None, true);
        st.now_secs = 10.0;

        let mut rt = Runtime::new(st, view, (460.0, 120.0), Env::new(true, 1.0));
        rt.frame(0.0);
        assert_eq!(element_text_inside(&rt, "revert-app.rs"), "Revert");

        let sig_idle = rt.state.revert_pending_memo_sig(101);
        rt.click("revert-app.rs");
        rt.frame(0.016);
        assert_eq!(element_text_inside(&rt, "revert-app.rs"), "Undo?");
        let sig_armed = rt.state.revert_pending_memo_sig(101);
        assert_ne!(sig_idle, sig_armed, "memo signature changes while armed");

        // Advance logical clock past 4 s without clicking: tick_revert_pending expires it and
        // render_changed_file_row_for_state reads DesktopState and reverts to idle.
        let mut expired = false;
        rt.update(|s, tx| {
            expired = s.tick_revert_pending(14.1, tx);
        });
        rt.frame(0.016);
        assert!(expired, "tick_revert_pending must report expiry past 4 s");
        assert!(!rt.state.is_revert_pending(101, "app.rs"));
        assert_eq!(element_text_inside(&rt, "revert-app.rs"), "Revert");
        assert_eq!(rt.state.revert_pending_memo_sig(101), sig_idle);
    }

    #[test]
    fn b109a_changes_rows_fit_without_horizontal_overflow() {
        let files = vec![
            ChangedFile {
                path: "crates/pp-desktop/src/ui/a-very-long-directory-name-without-spaces/and-a-very-long-file-name.rs".into(),
                kind: "modified".into(),
                added: Some(123),
                removed: Some(45),
                by_pi: true,
                ..ChangedFile::default()
            },
            ChangedFile {
                path: "crates/pp-desktop/src/ui/another-long-path-without-spaces/brand_new_module.rs".into(),
                kind: "added".into(),
                added: Some(99),
                removed: Some(0),
                by_pi: true,
                ..ChangedFile::default()
            },
        ];
        let (mut rt, _rx) = changes_runtime(files, 10.0);
        rt.update(|s, _tx| {
            s.inspector_pane.set_width(280.0);
        });
        rt.frame(0.016);
        assert_no_horizontal_overflow(&rt, "changes-file-strip", "B1-09a narrow inspector idle");

        // Arm both rows ("Undo?" and "Delete?") and re-check overflow.
        let p0 = "crates/pp-desktop/src/ui/a-very-long-directory-name-without-spaces/and-a-very-long-file-name.rs";
        let p1 = "crates/pp-desktop/src/ui/another-long-path-without-spaces/brand_new_module.rs";
        rt.update(|s, _tx| {
            s.changes_revert_pending.insert((101, p0.into()), 10.0);
            s.changes_revert_pending.insert((101, p1.into()), 10.0);
            s.bump_changes_ui();
        });
        rt.frame(0.016);
        assert_eq!(element_text_inside(&rt, &format!("revert-{p0}")), "Undo?");
        assert_eq!(element_text_inside(&rt, &format!("revert-{p1}")), "Delete?");
        assert_no_horizontal_overflow(&rt, "changes-file-strip", "B1-09a narrow inspector armed");
    }

    #[test]
    fn t36_x56_viewer_and_renamed_file_hide_revert() {
        let files = vec![
            ChangedFile {
                path: "modified.rs".into(),
                kind: "modified".into(),
                added: Some(2),
                removed: Some(1),
                by_pi: false,
                ..ChangedFile::default()
            },
            ChangedFile {
                path: "moved.rs".into(),
                kind: "renamed".into(),
                added: Some(0),
                removed: Some(0),
                by_pi: false,
                ..ChangedFile::default()
            },
            ChangedFile {
                path: "moved_short.rs".into(),
                kind: "R".into(),
                added: Some(0),
                removed: Some(0),
                by_pi: false,
                ..ChangedFile::default()
            },
        ];
        let (mut rt, _rx) = changes_runtime(files, 10.0);

        // Owner sees Revert on modified files, never on renamed files.
        rt.update(|s, _| {
            s.app.user.role = "owner".into();
        });
        rt.frame(0.016);
        assert!(
            rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("revert-modified.rs")),
            "owner must see Revert on modified file"
        );
        assert!(
            !rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("revert-moved.rs")),
            "renamed file must NOT show Revert"
        );
        assert!(
            !rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("revert-moved_short.rs")),
            "renamed ('R') file must NOT show Revert"
        );

        // Viewer sees NO Revert button on any file.
        rt.update(|s, _| {
            s.app.user.role = "viewer".into();
        });
        rt.frame(0.016);
        assert!(
            !rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("revert-modified.rs")),
            "viewer must NOT see Revert on modified file"
        );
        assert!(
            !rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("revert-moved.rs")),
            "viewer must NOT see Revert on renamed file"
        );
    }
}
