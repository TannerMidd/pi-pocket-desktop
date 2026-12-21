use std::time::{SystemTime, UNIX_EPOCH};

use pp_protocol::types::{BranchStatus, BranchUpstream, BranchesResponse, ConversationId};
use pp_state::{AppAction, RoomState};
use rune::{
    AutoComplete, Color, Cursor, El, Key, KeyEvent, ScrollSpec, TextEdit, Tx, col, el, row, text,
};
use rune_kit::{Kit, TextInput};

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketScrollBar, PocketTokens};
use crate::ui::icons;

use super::widgets::{
    badge_pill, close_active_modal, modal_header_with_icon, push_modal, secondary_button,
    secondary_icon_button,
};

// ---------------------------------------------------------------------------
// Branch Picker Modal (P-028, SB-05)
// ---------------------------------------------------------------------------

pub(super) const KEY_BRANCH_SEARCH: &str = "__overlay__:branch_search";
const SCOPE_BRANCH_PICKER: &str = "__overlay__:branch_picker";
const KEY_SELECTED: &str = "selected";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum BranchPickerMode {
    Standalone,
    InPlace,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum UpstreamMark {
    Gone,
    Divergence(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum BranchRow {
    Local {
        name: String,
        current: bool,
        subject: Option<String>,
        at: Option<u64>,
        upstream: Option<BranchUpstream>,
        worktree: Option<String>,
    },
    Remote {
        name: String,
        subject: String,
    },
    Create {
        name: String,
    },
}

pub(super) fn search_query(s: &DesktopState) -> &str {
    s.surface_text_edits
        .get(KEY_BRANCH_SEARCH)
        .map_or("", |ed| ed.text.as_str())
}

pub(super) fn selected_index(s: &DesktopState) -> usize {
    s.surface_pending
        .get(SCOPE_BRANCH_PICKER)
        .and_then(|m| m.get(KEY_SELECTED))
        .and_then(serde_json::Value::as_u64)
        .map_or(0, |n| n as usize)
}

pub(super) fn set_selected(st: &mut DesktopState, idx: usize) {
    st.surface_pending
        .entry(SCOPE_BRANCH_PICKER.to_string())
        .or_default()
        .insert(KEY_SELECTED.to_string(), serde_json::Value::from(idx as u64));
}

fn close_branch_picker(st: &mut DesktopState) {
    st.clear_branch_picker_transients();
    close_active_modal(st);
}

impl DesktopState {
    /// Removes the transient branch picker search and selected index (also used by the launcher's
    /// in-place Branches route when it closes or leaves).
    pub(crate) fn clear_branch_picker_transients(&mut self) {
        self.surface_text_edits.remove(KEY_BRANCH_SEARCH);
        self.surface_pending.remove(SCOPE_BRANCH_PICKER);
    }
}

/// Normalizes typed text into a valid branch name fragment (spaces become dashes, matching web).
pub(super) fn as_branch_name(raw: &str) -> String {
    raw.split_whitespace().collect::<Vec<_>>().join("-")
}

/// Returns the local name of a remote ref (`origin/feat/a` -> `feat/a`).
fn remote_local_name(remote_name: &str) -> &str {
    remote_name
        .split_once('/')
        .map_or(remote_name, |(_, rest)| rest)
}

fn format_upstream(upstream: &BranchUpstream) -> Option<UpstreamMark> {
    if upstream.gone {
        return Some(UpstreamMark::Gone);
    }
    match (upstream.ahead > 0, upstream.behind > 0) {
        (true, true) => Some(UpstreamMark::Divergence(format!(
            "↑{} ↓{}",
            upstream.ahead, upstream.behind
        ))),
        (true, false) => Some(UpstreamMark::Divergence(format!("↑{}", upstream.ahead))),
        (false, true) => Some(UpstreamMark::Divergence(format!("↓{}", upstream.behind))),
        (false, false) => None,
    }
}

pub(super) fn uncommitted_line(changed: u32) -> Option<String> {
    if changed == 0 {
        return None;
    }
    let noun = if changed == 1 { "file" } else { "files" };
    Some(format!(
        "{changed} uncommitted {noun} (carried over unless conflicting)."
    ))
}

pub(super) fn head_label(
    branches: Option<&BranchesResponse>,
    room: Option<&RoomState>,
) -> Option<(String, bool)> {
    if let Some(head) = branches.and_then(|b| b.head.as_ref()) {
        if let Some(branch) = head.branch.as_deref().filter(|s| !s.is_empty()) {
            return Some((branch.to_string(), false));
        }
        if let Some(detached) = head.detached.as_deref().filter(|s| !s.is_empty()) {
            return Some((detached.to_string(), true));
        }
    }
    if let Some(status) = room.and_then(|r| r.branch.as_ref()) {
        return match status {
            BranchStatus::Branch { branch } if !branch.is_empty() => Some((branch.clone(), false)),
            BranchStatus::Detached { detached } if !detached.is_empty() => {
                Some((detached.clone(), true))
            }
            _ => None,
        };
    }
    branches
        .and_then(|b| b.local.iter().find(|l| l.current))
        .map(|l| (l.name.clone(), false))
}

pub(super) fn why_not(s: &DesktopState, room: &RoomState) -> Option<&'static str> {
    if s.app.user.role.eq_ignore_ascii_case("viewer") {
        return Some("Viewers can see the branch, not switch it.");
    }
    if s.app.user.sessions.is_some() {
        return Some(
            "You were invited to one session: switching the branch changes the whole folder.",
        );
    }
    if room.turns.on && room.turns.driver.as_deref() != Some(s.app.user.id.as_str()) {
        return Some("Take turns is on: the driver switches branches.");
    }
    if room.live.busy {
        return Some("Pi is working: switch once it is done, or stop it.");
    }
    None
}

pub(super) fn build_rows(branches: &BranchesResponse, query: &str) -> Vec<BranchRow> {
    let needle = query.trim().to_ascii_lowercase();
    let matches = |name: &str| needle.is_empty() || name.to_ascii_lowercase().contains(&needle);

    let mut local: Vec<_> = branches
        .local
        .iter()
        .filter(|b| matches(&b.name))
        .collect();
    // Current branch first, then the rest newest first (server order).
    local.sort_by_key(|b| !b.current);

    let mut rows = Vec::with_capacity(local.len() + branches.remote.len() + 1);
    for b in local {
        rows.push(BranchRow::Local {
            name: b.name.clone(),
            current: b.current,
            subject: b.subject.clone(),
            at: b.at,
            upstream: b.upstream.clone(),
            worktree: b.worktree.clone(),
        });
    }

    for r in &branches.remote {
        let local_equiv = remote_local_name(&r.name);
        if branches.local.iter().any(|l| l.name == local_equiv) {
            continue;
        }
        if matches(&r.name) {
            rows.push(BranchRow::Remote {
                name: r.name.clone(),
                subject: r.subject.clone(),
            });
        }
    }

    let typed_name = as_branch_name(query);
    if !typed_name.is_empty()
        && !branches.local.iter().any(|b| b.name == typed_name)
        && !branches
            .remote
            .iter()
            .any(|b| remote_local_name(&b.name) == typed_name || b.name == typed_name)
    {
        rows.push(BranchRow::Create { name: typed_name });
    }

    rows
}

fn close_after_activate(st: &mut DesktopState, mode: BranchPickerMode) {
    match mode {
        BranchPickerMode::Standalone => close_branch_picker(st),
        BranchPickerMode::InPlace => st.close_launcher(false),
    }
}

pub(super) fn activate_row(
    st: &mut DesktopState,
    cid: ConversationId,
    row: BranchRow,
    blocked: Option<&str>,
    mode: BranchPickerMode,
) {
    match row {
        BranchRow::Local {
            name,
            current,
            worktree,
            ..
        } => {
            if current {
                if mode == BranchPickerMode::Standalone {
                    close_branch_picker(st);
                }
                return;
            }
            if let Some(wt) = worktree {
                st.app.push_notice(
                    "info",
                    format!("{name} is checked out in {wt}: git switches to it only there."),
                );
                return;
            }
            if let Some(reason) = blocked {
                st.app.push_notice("error", reason);
                return;
            }
            st.dispatch(AppAction::SwitchBranch {
                id: cid,
                name,
                create: false,
                track: None,
            });
            close_after_activate(st, mode);
        }
        BranchRow::Remote { name, .. } => {
            if let Some(reason) = blocked {
                st.app.push_notice("error", reason);
                return;
            }
            st.dispatch(AppAction::SwitchBranch {
                id: cid,
                name: String::new(),
                create: false,
                track: Some(name),
            });
            close_after_activate(st, mode);
        }
        BranchRow::Create { name } => {
            if let Some(reason) = blocked {
                st.app.push_notice("error", reason);
                return;
            }
            st.dispatch(AppAction::SwitchBranch {
                id: cid,
                name,
                create: true,
                track: None,
            });
            close_after_activate(st, mode);
        }
    }
}

fn move_selection(st: &mut DesktopState, delta: isize) {
    let Some(branches) = st.app.active_room().and_then(|r| r.branches.as_ref()) else {
        return;
    };
    let rows = build_rows(branches, search_query(st));
    if rows.is_empty() {
        return;
    }
    let len = rows.len();
    let cur = selected_index(st).min(len - 1);
    let next = if delta >= 0 {
        (cur + (delta as usize)) % len
    } else {
        let back = delta.unsigned_abs() % len;
        (cur + len - back) % len
    };
    set_selected(st, next);
}

pub(super) fn branch_row_key(row_item: &BranchRow) -> String {
    match row_item {
        BranchRow::Local { name, .. } => format!("branch-local-{name}"),
        BranchRow::Remote { name, .. } => format!("branch-remote-{name}"),
        BranchRow::Create { .. } => "branch-create".to_string(),
    }
}

/// The key of the active row: the search field names it as its active option (AY-15).
pub(super) fn active_row_key(s: &DesktopState) -> Option<String> {
    let branches = s.app.active_room()?.branches.as_ref()?;
    let rows = build_rows(branches, search_query(s));
    let last = rows.len().checked_sub(1)?;
    Some(branch_row_key(&rows[selected_index(s).min(last)]))
}

/// Moves the active row and scrolls the list so it shows.
pub(super) fn move_and_reveal_in(
    st: &mut DesktopState,
    delta: isize,
    scroll_key: &str,
    tx: &mut Tx,
) {
    move_selection(st, delta);
    if let Some(key) = active_row_key(st) {
        tx.scroll_into_view_in(scroll_key, key);
    }
}

fn move_and_reveal(st: &mut DesktopState, delta: isize, tx: &mut Tx) {
    move_and_reveal_in(st, delta, "branch-picker-scroll", tx);
}

pub(super) fn submit_selected_branch_mode(st: &mut DesktopState, mode: BranchPickerMode) {
    let Some(room) = st.app.active_room() else {
        return;
    };
    let cid = room.header.id;
    let blocked = why_not(st, room);
    let Some(branches) = room.branches.as_ref() else {
        return;
    };
    let rows = build_rows(branches, search_query(st));
    if rows.is_empty() {
        return;
    }
    let active = selected_index(st).min(rows.len() - 1);
    let picked = rows[active].clone();
    activate_row(st, cid, picked, blocked, mode);
}

fn submit_selected_branch(st: &mut DesktopState) {
    submit_selected_branch_mode(st, BranchPickerMode::Standalone);
}

pub(super) fn push_branch_picker(
    overlays: &mut Vec<El>,
    s: &DesktopState,
    k: &Kit,
    t: &PocketTokens,
) {
    let room = s.app.active_room();
    let cid = room.map(|r| r.header.id);
    let branches = room.and_then(|r| r.branches.as_ref());
    let blocked = room.and_then(|r| why_not(s, r));
    let query = search_query(s).to_string();
    let head = head_label(branches, room);

    let subtitle_owned = match &head {
        Some((label, true)) => format!("Detached at {label}"),
        Some((label, false)) => format!("On {label}"),
        None => "Switch to or make a branch".to_string(),
    };

    let header = modal_header_with_icon(
        &icons::BRANCH,
        "Switch Git Branch",
        Some(&subtitle_owned),
        k,
        t,
        close_branch_picker,
    )
    .key("branch-picker-header");

    let fallback_edit = TextEdit::default();
    let edit_ref = s
        .surface_text_edits
        .get(KEY_BRANCH_SEARCH)
        .unwrap_or(&fallback_edit);

    let search_input = TextInput::new(edit_ref)
        .text_style(crate::ui::controls::editor_style(k.ty.ui_compact))
        .placeholder("Switch to or make a branch")
        .width(None)
        .height(40.0)
        .autofocus()
        .auto_complete(AutoComplete::List)
        .active_descendant(active_row_key(s))
        .on_edit(|st: &mut DesktopState| {
            st.surface_text_edits
                .entry(KEY_BRANCH_SEARCH.to_string())
                .or_default()
        })
        .on_change(|st: &mut DesktopState, _tx: &mut Tx| {
            set_selected(st, 0);
        })
        .on_submit(|st: &mut DesktopState, _tx: &mut Tx| {
            submit_selected_branch(st);
        })
        .on_key_preview(|st: &mut DesktopState, ev: &KeyEvent, tx: &mut Tx| match ev.key {
            Key::Down if !ev.mods.alt => {
                move_and_reveal(st, 1, tx);
                true
            }
            Key::Up if !ev.mods.alt => {
                move_and_reveal(st, -1, tx);
                true
            }
            Key::Escape => {
                close_branch_picker(st);
                true
            }
            _ => false,
        })
        .build(k);

    let search_wrap = row()
        .key("branch-picker-search")
        .w_full()
        .px(28.0)
        .py(16.0)
        .gap(12.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(icons::svg(&icons::SEARCH, 15.0, t.muted))
        .child(el().grow(1.0).fluid().child(search_input));

    // AY-15: a listbox whose active option the search field names (web `branch-options`).
    let mut list_inner = col()
        .key("branch-picker-list")
        .role("listbox")
        .label("Branches")
        .w_full()
        .px(24.0)
        .py(16.0)
        .gap(6.0);
    match (cid, branches) {
        (Some(id), Some(br)) => {
            let rows = build_rows(br, &query);
            if rows.is_empty() {
                let empty_msg = if query.trim().is_empty() {
                    "No branches found.".to_string()
                } else {
                    format!("No branch matches “{}”.", query.trim())
                };
                list_inner = list_inner.child(
                    col()
                        .key("branch-empty-no-match")
                        .w_full()
                        .py(24.0)
                        .px(12.0)
                        .items_center()
                        .child(text(empty_msg).font(k.ty.small).color(t.muted).flow()),
                );
            } else {
                let active = selected_index(s).min(rows.len() - 1);
                let mut shown_remote_header = false;
                let from_label = head
                    .as_ref()
                    .map_or("HEAD", |(label, _)| label.as_str())
                    .to_string();

                for (idx, row_item) in rows.iter().enumerate() {
                    if matches!(row_item, BranchRow::Remote { .. }) && !shown_remote_header {
                        shown_remote_header = true;
                        list_inner = list_inner.child(
                            el().key("branch-section-remote")
                                .w_full()
                                .px(8.0)
                                .pt(12.0)
                                .pb(2.0)
                                .child(text("REMOTE").font(k.ty.ui_medium).color(t.muted)),
                        );
                    }

                    let is_selected = idx == active;
                    list_inner = list_inner.child(render_branch_row(
                        id,
                        row_item,
                        is_selected,
                        blocked,
                        &from_label,
                        br.changed,
                        BranchPickerMode::Standalone,
                        k,
                        t,
                    ));
                }
            }
        }
        (Some(_), None) => {
            list_inner = list_inner.child(
                col()
                    .key("branch-empty-loading")
                    .w_full()
                    .py(24.0)
                    .center()
                    .child(text("Asking git…").font(k.ty.small).color(t.muted)),
            );
        }
        (None, _) => {
            list_inner = list_inner.child(
                col()
                    .key("branch-empty-no-session")
                    .w_full()
                    .py(24.0)
                    .center()
                    .child(
                        text("Open a session to switch git branches.")
                            .font(k.ty.small)
                            .color(t.muted),
                    ),
            );
        }
    }

    let mut footer = row()
        .key("branch-picker-footer")
        .w_full()
        .px(28.0)
        .py(16.0)
        .gap(12.0)
        .items_center()
        .fill(t.card)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
        .child(
            text("↑↓ · ↵ · Esc")
                .font(k.ty.ui)
                .color(t.muted)
                .grow(1.0)
                .min_w(0.0)
                .truncate(),
        );

    if let Some(id) = cid {
        footer = footer.child(secondary_icon_button(
            &icons::RELOAD,
            "Refresh branches",
            k,
            t,
            move |st| {
                st.dispatch(AppAction::LoadBranches(id));
            },
        ));
    }
    footer = footer.child(secondary_button("Close", k, t, close_branch_picker));

    let mut card = col()
        .w_full()
        .min_h(0.0)
        .child(header)
        .child(search_wrap);

    if let Some(reason) = blocked {
        card = card.child(
            col()
                .key("branch-picker-blocked")
                .w_full()
                .px(28.0)
                .py(8.0)
                .fill(t.warn_soft)
                .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
                .child(text(reason).font(k.ty.small).color(t.warn).flow()),
        );
    }

    card = card.child(
        col()
            .key("branch-picker-scroll")
            .w_full()
            .h(480.0)
            .shrink()
            .min_h(0.0)
            .scroll(ScrollSpec::default())
            .child(list_inner)
            .pocket_scroll_bar(k),
    );

    if let Some(br) = branches
        && (br.changed > 0 || br.more > 0)
    {
        let mut info = col()
            .key("branch-picker-info")
            .w_full()
            .px(28.0)
            .py(8.0)
            .gap(2.0)
            .fill(t.card)
            .border_sides([1.0, 0.0, 0.0, 0.0], t.hair);

        if let Some(line) = uncommitted_line(br.changed) {
            info = info.child(
                text(line)
                    .key("branch-uncommitted")
                    .font(k.ty.small)
                    .color(t.muted)
                    .flow(),
            );
        }
        if br.more > 0 {
            info = info.child(
                text(format!("{} older branches are not listed.", br.more))
                    .key("branch-more")
                    .font(k.ty.small)
                    .color(t.faint)
                    .flow(),
            );
        }
        card = card.child(info);
    }

    card = card.child(footer);

    push_modal(
        overlays,
        "branch-picker",
        720.0,
        760.0,
        false,
        t,
        card,
        close_branch_picker,
    );
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_branch_row(
    cid: ConversationId,
    row_item: &BranchRow,
    is_selected: bool,
    blocked: Option<&'static str>,
    from_label: &str,
    changed: u32,
    mode: BranchPickerMode,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let row_key = branch_row_key(row_item);

    let is_current = matches!(row_item, BranchRow::Local { current: true, .. });

    let (fill, border, hover) = if is_selected {
        (t.brand_soft, t.brand.alpha(0.45), t.brand_soft)
    } else if is_current {
        (t.ok_soft, t.ok.alpha(0.35), t.ok_soft)
    } else {
        (Color::TRANSPARENT, Color::TRANSPARENT, k.c.hover)
    };

    let row_cl = row_item.clone();
    let mut item = row()
        .key(row_key)
        .w_full()
        .min_h(44.0)
        .px(14.0)
        .py(11.0)
        .gap(12.0)
        .items_center()
        .radius(t.r_row)
        .fill(fill)
        .border(1.0, border)
        .hover_fill(hover)
        .cursor(Cursor::Pointer)
        .hit()
        .role("option")
        .a11y_selected(is_selected)
        .on_press(move |st: &mut DesktopState| {
            activate_row(st, cid, row_cl.clone(), blocked, mode);
        });

    match row_item {
        BranchRow::Local {
            name,
            current,
            subject,
            at,
            upstream,
            worktree,
        } => {
            let sub_text = if let Some(wt) = worktree.as_deref() {
                format!("in another worktree: {wt}")
            } else if let Some(subj) = subject.as_deref().filter(|s| !s.is_empty()) {
                subj.to_string()
            } else if at.is_none() {
                "no commits yet".to_string()
            } else {
                String::new()
            };

            let mut text_col = col().grow(1.0).fluid().gap(2.0).child(
                text(name)
                    .font(k.ty.mono)
                    .color(if *current { t.ok } else { t.text })
                    .truncate(),
            );
            if !sub_text.is_empty() {
                text_col = text_col.child(text(sub_text).font(k.ty.ui).color(t.muted).truncate());
            }
            item = item.child(text_col);

            let mut trailing = row().gap(6.0).items_center();
            let mut has_trailing = false;
            if let Some(mark) = upstream.as_ref().and_then(format_upstream) {
                has_trailing = true;
                let pill = match mark {
                    UpstreamMark::Gone => badge_pill("gone", t.warn, t.warn.alpha(0.16), k, t),
                    UpstreamMark::Divergence(label) => el()
                        .px(6.0)
                        .py(2.0)
                        .radius(t.r_pill)
                        .fill(t.card)
                        .border(1.0, t.hair)
                        .child(text(label).font(k.ty.small.mono()).color(t.muted)),
                };
                trailing = trailing.child(pill);
            }
            if *current {
                has_trailing = true;
                trailing = trailing.child(badge_pill("Current", t.ok, t.ok.alpha(0.18), k, t));
            }
            if has_trailing {
                item = item.child(trailing);
            }
        }
        BranchRow::Remote { name, subject } => {
            let sub_text = if subject.is_empty() {
                "remote branch"
            } else {
                subject.as_str()
            };
            item = item
                .child(
                    col()
                        .grow(1.0)
                        .fluid()
                        .gap(2.0)
                        .child(text(name).font(k.ty.mono).color(t.text).truncate())
                        .child(text(sub_text).font(k.ty.ui).color(t.muted).truncate()),
                )
                .child(badge_pill("Remote", t.link, t.link.alpha(0.14), k, t));
        }
        BranchRow::Create { name } => {
            let sub = if changed > 0 {
                format!("from {from_label}, with your uncommitted changes")
            } else {
                format!("from {from_label}")
            };
            item = item
                .child(icons::svg(&icons::PLUS, 14.0, t.brand))
                .child(
                    col()
                        .grow(1.0)
                        .fluid()
                        .gap(2.0)
                        .child(
                            text(format!("Create {name}"))
                                .font(k.ty.ui_medium)
                                .color(t.text)
                                .truncate(),
                        )
                        .child(text(sub).font(k.ty.ui).color(t.muted).truncate()),
                )
                .child(badge_pill("New", t.brand, t.brand.alpha(0.16), k, t));
        }
    }

    item
}

/// Relative age text for an inline branch row (`ago_words` of elapsed time).
pub(super) fn branch_age_words(at: Option<u64>) -> Option<String> {
    let at = at?;
    if at == 0 {
        return None;
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()?
        .as_millis() as u64;
    Some(crate::ui::usage_view::ago_words(now.saturating_sub(at)))
}

/// One-line branch row for the launcher's in-place Branches route. It uses the same
/// `BranchRow`/`activate_row` rules as the standalone picker.
#[allow(clippy::too_many_arguments)]
pub(super) fn render_branch_row_inline(
    cid: ConversationId,
    row_item: &BranchRow,
    is_selected: bool,
    blocked: Option<&'static str>,
    from_label: &str,
    changed: u32,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let row_key = branch_row_key(row_item);
    let is_current = matches!(row_item, BranchRow::Local { current: true, .. });
    let (fill, border, hover) = if is_selected {
        (t.brand_soft, t.brand.alpha(0.45), t.brand_soft)
    } else if is_current {
        (t.ok_soft, t.ok.alpha(0.35), t.ok_soft)
    } else {
        (Color::TRANSPARENT, Color::TRANSPARENT, k.c.hover)
    };
    let row_cl = row_item.clone();
    let mut item = row()
        .key(row_key)
        .w_full()
        .min_w(0.0)
        .min_h(44.0)
        .px(12.0)
        .py(8.0)
        .gap(10.0)
        .items_center()
        .radius(t.r_row)
        .fill(fill)
        .border(1.0, border)
        .hover_fill(hover)
        .cursor(Cursor::Pointer)
        .hit()
        .role("option")
        .a11y_selected(is_selected)
        .on_press(move |st: &mut DesktopState| {
            activate_row(
                st,
                cid,
                row_cl.clone(),
                blocked,
                BranchPickerMode::InPlace,
            );
        });

    let rail = el()
        .w(3.0)
        .h(18.0)
        .radius(t.r_pill)
        .fill(if is_selected {
            t.brand
        } else {
            Color::TRANSPARENT
        })
        .a11y_hidden();

    let (icon_color, title_color) = if is_current {
        (t.ok, t.text)
    } else {
        (if is_selected { t.text } else { t.muted }, t.text)
    };

    match row_item {
        BranchRow::Local {
            name,
            current,
            subject,
            at,
            upstream,
            worktree,
        } => {
            let mut sub_parts: Vec<String> = Vec::new();
            if let Some(subj) = subject.as_deref().filter(|s| !s.trim().is_empty()) {
                sub_parts.push(subj.trim().to_string());
            } else if at.is_none() {
                sub_parts.push("no commits yet".to_string());
            }
            if let Some(age) = branch_age_words(*at) {
                sub_parts.push(age);
            }
            if let Some(wt) = worktree.as_deref().filter(|w| !w.trim().is_empty()) {
                sub_parts.push(format!("worktree {wt}"));
            }
            let sub = sub_parts.join(" · ");
            let mut text_col = col()
                .grow(1.0)
                .min_w(0.0)
                .fluid()
                .gap(1.0)
                .child(
                    text(name)
                        .font(k.ty.mono)
                        .color(title_color)
                        .truncate(),
                );
            if !sub.is_empty() {
                text_col = text_col.child(text(sub).font(k.ty.ui).color(t.muted).truncate());
            }
            item = item
                .child(rail)
                .child(
                    row()
                        .size(18.0, 18.0)
                        .center()
                        .child(icons::svg(&icons::BRANCH, 15.0, icon_color).a11y_hidden()),
                )
                .child(text_col);
            let mut trailing = row().gap(6.0).items_center();
            let mut has_trailing = false;
            if let Some(wt) = worktree.as_deref().filter(|w| !w.trim().is_empty()) {
                has_trailing = true;
                trailing = trailing.child(
                    text("worktree")
                        .font(k.ty.small.mono())
                        .color(t.muted)
                        .help(wt.to_string()),
                );
            }
            if let Some(mark) = upstream.as_ref().and_then(format_upstream) {
                has_trailing = true;
                let pill = match mark {
                    UpstreamMark::Gone => badge_pill("gone", t.warn, t.warn.alpha(0.16), k, t),
                    UpstreamMark::Divergence(label) => el()
                        .px(6.0)
                        .py(2.0)
                        .radius(t.r_pill)
                        .fill(t.card)
                        .border(1.0, t.hair)
                        .child(text(label).font(k.ty.small.mono()).color(t.muted)),
                };
                trailing = trailing.child(pill);
            }
            if *current {
                has_trailing = true;
                trailing = trailing.child(
                    text("Current")
                        .font(k.ty.small_medium)
                        .color(t.brand),
                );
            }
            if has_trailing {
                item = item.child(trailing);
            }
        }
        BranchRow::Remote { name, subject } => {
            let sub = if subject.is_empty() {
                "remote branch".to_string()
            } else {
                subject.clone()
            };
            item = item
                .child(rail)
                .child(
                    row()
                        .size(18.0, 18.0)
                        .center()
                        .child(icons::svg(&icons::BRANCH, 15.0, icon_color).a11y_hidden()),
                )
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .fluid()
                        .gap(1.0)
                        .child(text(name).font(k.ty.mono).color(title_color).truncate())
                        .child(text(sub).font(k.ty.ui).color(t.muted).truncate()),
                )
                .child(badge_pill("Remote", t.link, t.link.alpha(0.14), k, t));
        }
        BranchRow::Create { name } => {
            let sub = if changed > 0 {
                format!("from {from_label}, with your uncommitted changes")
            } else {
                format!("from {from_label}")
            };
            item = item
                .child(rail)
                .child(icons::svg(&icons::PLUS, 15.0, t.brand))
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .fluid()
                        .gap(1.0)
                        .child(
                            text(format!("Create branch “{name}”"))
                                .font(k.ty.ui_medium)
                                .color(t.text)
                                .truncate(),
                        )
                        .child(text(sub).font(k.ty.ui).color(t.muted).truncate()),
                )
                .child(badge_pill("New", t.brand, t.brand.alpha(0.16), k, t));
        }
    }
    item
}

#[cfg(test)]
mod tests {
    use super::*;
    use pp_protocol::types::{BranchHead, LocalBranch, RemoteBranch};
    use pp_state::ActiveModal;
    use rune::{Env, Mods, Runtime};

    use crate::text_flow::check::assert_no_horizontal_overflow;
    use crate::worker::BackendCommand;

    fn make_branch_state(
        branches: BranchesResponse,
    ) -> (
        DesktopState,
        tokio::sync::mpsc::UnboundedReceiver<BackendCommand>,
        ConversationId,
    ) {
        let (cmd_tx, cmd_rx) = tokio::sync::mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(cmd_tx), None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        let cid = st.app.active_session.expect("active demo session");
        let room = st.app.rooms.get_mut(&cid).expect("active demo room");
        room.live.busy = false;
        room.live.generation = None;
        room.live.tools.clear();
        room.turns.on = false;
        room.branches = Some(branches);
        st.app.active_modal = Some(ActiveModal::BranchPicker);
        (st, cmd_rx, cid)
    }

    fn run(st: DesktopState, viewport: (f32, f32)) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(st, crate::ui::render_root, viewport, Env::new(true, 1.0));
        for step in 0..3 {
            rt.frame(step as f64 * 0.25);
        }
        rt
    }

    fn has_exact_text(rt: &Runtime<DesktopState>, want: &str) -> bool {
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.text.as_deref() == Some(want))
    }

    fn has_key(rt: &Runtime<DesktopState>, want: &str) -> bool {
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.key.as_deref() == Some(want))
    }

    fn sample_branches(changed: u32) -> BranchesResponse {
        BranchesResponse {
            local: vec![
                LocalBranch {
                    name: "main".into(),
                    current: true,
                    subject: Some("Base commit".into()),
                    at: Some(1_700_000_000_000),
                    upstream: Some(BranchUpstream {
                        name: "origin/main".into(),
                        ahead: 0,
                        behind: 0,
                        gone: false,
                    }),
                    worktree: None,
                },
                LocalBranch {
                    name: "feat/polish".into(),
                    current: false,
                    subject: Some("Branch picker work".into()),
                    at: Some(1_700_000_100_000),
                    upstream: Some(BranchUpstream {
                        name: "origin/feat/polish".into(),
                        ahead: 2,
                        behind: 1,
                        gone: false,
                    }),
                    worktree: None,
                },
            ],
            remote: vec![RemoteBranch {
                name: "origin/x".into(),
                at: 1_700_000_200_000,
                subject: "Remote experiment".into(),
            }],
            changed,
            head: Some(BranchHead {
                branch: Some("main".into()),
                detached: None,
            }),
            more: 0,
        }
    }

    fn drain_switch_actions(
        rx: &mut tokio::sync::mpsc::UnboundedReceiver<BackendCommand>,
    ) -> Vec<AppAction> {
        let mut out = Vec::new();
        while let Ok(cmd) = rx.try_recv() {
            if let BackendCommand::App(act @ AppAction::SwitchBranch { .. }) = cmd {
                out.push(act);
            }
        }
        out
    }

    #[test]
    fn b330b_renders_local_remote_upstream_mark_and_filters() {
        let (st, _rx, _cid) = make_branch_state(sample_branches(0));
        let mut rt = run(st, (1100.0, 760.0));

        assert!(has_key(&rt, "branch-local-main"), "local main row missing");
        assert!(
            has_key(&rt, "branch-local-feat/polish"),
            "local feat/polish row missing"
        );
        assert!(
            has_key(&rt, "branch-remote-origin/x"),
            "remote origin/x row missing"
        );
        assert!(
            has_exact_text(&rt, "↑2 ↓1"),
            "expected upstream divergence mark `↑2 ↓1`"
        );
        assert!(
            rt.duplicate_keys().is_empty(),
            "duplicate keys: {:?}",
            rt.duplicate_keys()
        );
        assert_no_horizontal_overflow(&rt, "branch-picker", "branch picker initial render");

        // Search input has autofocus on open: typing filters immediately.
        rt.key(KeyEvent {
            key: Key::Text("feat".into()),
            mods: Mods::NONE,
        });
        rt.frame(1.0);

        assert!(
            has_key(&rt, "branch-local-feat/polish"),
            "matching local branch must stay visible"
        );
        assert!(
            !has_key(&rt, "branch-local-main"),
            "non-matching local branch must be filtered out"
        );
        assert!(
            !has_key(&rt, "branch-remote-origin/x"),
            "non-matching remote branch must be filtered out"
        );
    }

    #[test]
    fn b330b_typing_new_name_shows_create_and_return_dispatches_create() {
        let (st, mut rx, cid) = make_branch_state(sample_branches(0));
        let mut rt = run(st, (1100.0, 760.0));

        rt.key(KeyEvent {
            key: Key::Text("feat-x".into()),
            mods: Mods::NONE,
        });
        rt.frame(1.0);

        assert!(
            has_exact_text(&rt, "Create feat-x"),
            "typing a new branch name must show `Create feat-x`"
        );
        assert!(has_key(&rt, "branch-create"), "create row key missing");

        rt.key(KeyEvent {
            key: Key::Enter,
            mods: Mods::NONE,
        });
        rt.frame(1.5);

        let actions = drain_switch_actions(&mut rx);
        assert_eq!(actions.len(), 1, "expected one SwitchBranch action: {actions:?}");
        assert!(
            matches!(
                &actions[0],
                AppAction::SwitchBranch {
                    id,
                    name,
                    create: true,
                    track: None,
                } if *id == cid && name == "feat-x"
            ),
            "unexpected action: {:?}",
            actions[0]
        );
        assert_eq!(
            rt.state.app.active_modal, None,
            "picker must close after creating a branch"
        );
    }

    #[test]
    fn b330b_remote_row_dispatches_track_via_keyboard_navigation() {
        let (st, mut rx, cid) = make_branch_state(sample_branches(0));
        let mut rt = run(st, (1100.0, 760.0));

        // Rows: [0: main, 1: feat/polish, 2: origin/x]. Move Down twice to origin/x.
        rt.key(KeyEvent {
            key: Key::Down,
            mods: Mods::NONE,
        });
        rt.frame(1.0);
        rt.key(KeyEvent {
            key: Key::Down,
            mods: Mods::NONE,
        });
        rt.frame(1.25);
        rt.key(KeyEvent {
            key: Key::Enter,
            mods: Mods::NONE,
        });
        rt.frame(1.5);

        let actions = drain_switch_actions(&mut rx);
        assert_eq!(actions.len(), 1, "expected one SwitchBranch action: {actions:?}");
        assert!(
            matches!(
                &actions[0],
                AppAction::SwitchBranch {
                    id,
                    create: false,
                    track: Some(remote),
                    ..
                } if *id == cid && remote == "origin/x"
            ),
            "expected remote track SwitchBranch, got {:?}",
            actions[0]
        );
        assert_eq!(rt.state.app.active_modal, None);
    }

    #[test]
    fn b330b_up_wraps_to_last_row_and_escape_closes_picker() {
        let (st, mut rx, cid) = make_branch_state(sample_branches(0));
        let mut rt = run(st, (1100.0, 760.0));

        // Up from row 0 wraps to last row (origin/x); Esc closes without dispatching.
        rt.key(KeyEvent {
            key: Key::Up,
            mods: Mods::NONE,
        });
        rt.frame(1.0);
        assert_eq!(selected_index(&rt.state), 2);

        rt.key(KeyEvent {
            key: Key::Escape,
            mods: Mods::NONE,
        });
        rt.frame(1.25);

        assert_eq!(
            rt.state.app.active_modal, None,
            "Escape must close the branch picker"
        );
        assert!(
            drain_switch_actions(&mut rx).is_empty(),
            "Escape must not dispatch SwitchBranch"
        );

        // Re-open, press Up (wraps to remote origin/x), then Enter -> tracks origin/x.
        rt.update(|s, _| s.app.active_modal = Some(ActiveModal::BranchPicker));
        rt.frame(1.5);
        rt.key(KeyEvent {
            key: Key::Up,
            mods: Mods::NONE,
        });
        rt.frame(1.75);
        rt.key(KeyEvent {
            key: Key::Enter,
            mods: Mods::NONE,
        });
        rt.frame(2.0);

        let actions = drain_switch_actions(&mut rx);
        assert!(
            matches!(
                actions.as_slice(),
                [AppAction::SwitchBranch {
                    id,
                    create: false,
                    track: Some(remote),
                    ..
                }] if *id == cid && remote == "origin/x"
            ),
            "expected wrap-around Up+Return to track origin/x, got {actions:?}"
        );
    }

    #[test]
    fn b330b_uncommitted_count_text_and_gone_upstream_and_no_overflow() {
        let mut br = sample_branches(3);
        br.local.push(LocalBranch {
            name: "very-long-local-branch-name-without-any-spaces-to-check-truncation-inside-the-branch-picker-modal-row".into(),
            current: false,
            subject: Some(
                "A very long commit subject that keeps going past the modal width to verify truncation and layout stability".into(),
            ),
            at: Some(1_700_000_050_000),
            upstream: Some(BranchUpstream {
                name: "origin/gone-branch".into(),
                ahead: 0,
                behind: 0,
                gone: true,
            }),
            worktree: None,
        });
        br.remote.push(RemoteBranch {
            name: "origin/very-long-remote-branch-name-without-any-spaces-for-overflow-verification-in-headless-rune".into(),
            at: 1_700_000_060_000,
            subject: "Long remote branch commit subject line that must stay inside its column".into(),
        });
        br.more = 12;

        let (st, _rx, _cid) = make_branch_state(br);
        let rt = run(st, (860.0, 560.0));
        let rect = |key| crate::text_flow::check::rect_of(&rt, key);
        let panel = rect("branch-picker-panel");
        let scroll = rect("branch-picker-scroll");
        let footer = rect("branch-picker-footer");
        assert!(panel[2] >= 680.0 && scroll[3] >= 100.0);
        assert!(scroll[1] + scroll[3] <= footer[1]);
        assert!(footer[1] + footer[3] <= panel[1] + panel[3] + 1.0);

        assert!(
            has_exact_text(
                &rt,
                "3 uncommitted files (carried over unless conflicting)."
            ),
            "expected exact uncommitted file count line"
        );
        assert!(
            !has_exact_text(&rt, "Working tree has uncommitted changes"),
            "old generic uncommitted text must not appear"
        );
        assert!(
            has_exact_text(&rt, "gone"),
            "expected `gone` badge for deleted upstream"
        );
        assert!(
            rt.duplicate_keys().is_empty(),
            "duplicate keys: {:?}",
            rt.duplicate_keys()
        );
        assert_no_horizontal_overflow(
            &rt,
            "branch-picker",
            "branch picker with long names and uncommitted count",
        );

        // Singular noun check (`changed = 1`).
        let (st1, _rx1, _cid1) = make_branch_state(sample_branches(1));
        let rt1 = run(st1, (1100.0, 760.0));
        assert!(
            has_exact_text(
                &rt1,
                "1 uncommitted file (carried over unless conflicting)."
            ),
            "expected singular `1 uncommitted file`"
        );
    }

    #[test]
    fn b330b_remote_with_existing_local_is_omitted_and_remote_click_tracks() {
        let mut br = sample_branches(0);
        // `origin/main` already has local `main` so it must not appear in Remote.
        br.remote.insert(
            0,
            RemoteBranch {
                name: "origin/main".into(),
                at: 1_700_000_000_000,
                subject: "Duplicate of local main".into(),
            },
        );
        let (st, mut rx, cid) = make_branch_state(br);
        let mut rt = run(st, (1100.0, 760.0));

        assert!(
            !has_key(&rt, "branch-remote-origin/main"),
            "remote branch with an existing local branch must not be shown"
        );
        assert!(
            has_key(&rt, "branch-remote-origin/x"),
            "remote branch without a local branch must be shown"
        );

        // Typing `x` matches `origin/x` and must not offer `Create x`.
        rt.key(KeyEvent {
            key: Key::Text("x".into()),
            mods: Mods::NONE,
        });
        rt.frame(1.0);
        assert!(
            !has_key(&rt, "branch-create"),
            "typing a name that already exists as a remote branch must not show Create"
        );

        // Clicking the remote row dispatches `track: Some("origin/x")`.
        rt.click("branch-remote-origin/x");
        rt.frame(1.5);

        let actions = drain_switch_actions(&mut rx);
        assert!(
            matches!(
                actions.as_slice(),
                [AppAction::SwitchBranch {
                    id,
                    create: false,
                    track: Some(remote),
                    ..
                }] if *id == cid && remote == "origin/x"
            ),
            "clicking remote row must dispatch track: Some(\"origin/x\"), got {actions:?}"
        );
        assert_eq!(rt.state.app.active_modal, None);
    }
}
