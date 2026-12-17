mod diff;
mod row;

use pp_protocol::types::{
    BranchStatus, ChangedFile, ConversationId,
};
use pp_state::{AppAction, RoomState};
use rune::{
    Color, Cursor, El, ScrollSpec, col, el, row, text,
};
use rune_kit::{Kit, ScrollBar};

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;

use super::widgets::{empty_state, badge_pill, icon_small_button};
use self::diff::render_diff_area;
use self::row::render_changed_file_row;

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
        st.dispatch(AppAction::LoadDiff { id: cid, path });
        st.sync_diff_state();
        st.diff_state.set_wrap(st.diff_wrap);
    }
}

pub(crate) fn render_changes_tab(
    s: &DesktopState,
    room: Option<&RoomState>,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let Some(room) = room else {
        return empty_state(
            "No active session",
            "Select a session to inspect git changes.",
            k,
            t,
        );
    };
    let cid = room.header.id;

    let branch_label = room
        .changes
        .as_ref()
        .and_then(|c| c.repo.as_ref())
        .and_then(|r| r.branch.as_deref())
        .or_else(|| room.branch.as_ref().map(BranchStatus::label))
        .unwrap_or("HEAD");

    let changed_files: &[ChangedFile] = room
        .changes
        .as_ref()
        .map_or(&[], |c| c.files.as_slice());

    let total_files = changed_files.len();
    let viewed_count = changed_files
        .iter()
        .filter(|f| s.app.viewed_diffs.contains(&format!("{cid}:{}", f.path)))
        .count();

    let current_idx = room
        .selected_diff_path
        .as_deref()
        .and_then(|sel| changed_files.iter().position(|f| f.path == sel))
        .unwrap_or_else(|| s.diff_selected_idx.min(total_files.saturating_sub(1)));

    let can_prev = total_files > 1 && current_idx > 0;
    let can_next = total_files > 1 && current_idx + 1 < total_files;

    let prev_btn = {
        let fg = if can_prev { t.text } else { t.faint };
        let icon_fg = if can_prev { t.muted } else { t.faint };
        let mut btn = row()
            .key("changes-prev-file")
            .px(7.0)
            .py(4.0)
            .gap(3.5)
            .items_center()
            .radius(t.r_control)
            .fill(if can_prev { t.card } else { Color::TRANSPARENT })
            .border(1.0, if can_prev { t.hair_strong } else { t.hair })
            .child(icons::svg(&icons::BACK, 12.5, icon_fg))
            .child(text("Prev").font(k.ty.small_medium).color(fg));
        if can_prev {
            let target = current_idx - 1;
            btn = btn
                .hover_fill(t.card_raised)
                .cursor(Cursor::Pointer)
                .hit()
                .help("Previous changed file (k)")
                .on_press(move |st: &mut DesktopState| {
                    select_diff_file_at(st, cid, target);
                });
        }
        btn
    };

    let next_btn = {
        let fg = if can_next { t.text } else { t.faint };
        let icon_fg = if can_next { t.muted } else { t.faint };
        let mut btn = row()
            .key("changes-next-file")
            .px(7.0)
            .py(4.0)
            .gap(3.5)
            .items_center()
            .radius(t.r_control)
            .fill(if can_next { t.card } else { Color::TRANSPARENT })
            .border(1.0, if can_next { t.hair_strong } else { t.hair })
            .child(text("Next").font(k.ty.small_medium).color(fg))
            .child(icons::svg(&icons::CHEVRON_RIGHT, 12.5, icon_fg));
        if can_next {
            let target = current_idx + 1;
            btn = btn
                .hover_fill(t.card_raised)
                .cursor(Cursor::Pointer)
                .hit()
                .help("Next changed file (j)")
                .on_press(move |st: &mut DesktopState| {
                    select_diff_file_at(st, cid, target);
                });
        }
        btn
    };

    let wrap_toggle = row()
        .key("changes-wrap-toggle")
        .px(8.0)
        .py(4.0)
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
        .cursor(Cursor::Pointer)
        .hit()
        .help("Toggle soft line wrap (w)")
        .on_press(|st: &mut DesktopState| {
            st.diff_wrap = !st.diff_wrap;
            st.diff_state.set_wrap(st.diff_wrap);
        })
        .child(
            text("Wrap")
                .font(k.ty.small_medium)
                .color(if s.diff_wrap { t.brand } else { t.text }),
        );

    let mode_label = if s.app.diff_split { "Split" } else { "Unified" };
    let mode_icon = if s.app.diff_split {
        &icons::SPLIT
    } else {
        &icons::DIFF
    };
    let mode_toggle = row()
        .key("changes-mode-toggle")
        .px(8.0)
        .py(4.0)
        .gap(4.5)
        .items_center()
        .radius(t.r_control)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .hover_fill(t.card_raised)
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(|st: &mut DesktopState| {
            st.app.diff_split = !st.app.diff_split;
            st.sync_diff_state();
            st.diff_state.set_wrap(st.diff_wrap);
        })
        .child(icons::svg(mode_icon, 12.0, t.muted))
        .child(text(mode_label).font(k.ty.small_medium).color(t.text));

    let refresh_btn =
        icon_small_button(&icons::RELOAD, "Refresh", k, t, move |st: &mut DesktopState| {
            st.dispatch(AppAction::LoadChanges(cid));
        });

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
        .child(
            text(format!(
                "{total_files} {}",
                if total_files == 1 { "file" } else { "files" }
            ))
            .font(k.ty.small)
            .color(t.muted),
        );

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

    let strip_ver = (
        cid,
        changed_files.len(),
        changed_files.first().map(|f| f.path.as_str()),
        changed_files.last().map(|f| f.path.as_str()),
        room.selected_diff_path.as_deref(),
        viewed_count,
        s.app.viewed_diffs.len(),
        s.theme_memo_key(),
    );
    let strip_inner = rune::memo("changes-file-strip-memo", strip_ver, || {
        let mut strip_inner = col().w_full().padding(6.0).gap(3.0);
        if changed_files.is_empty() {
            strip_inner = strip_inner.child(
                col().w_full().py(14.0).center().child(
                    text("Working tree is clean")
                        .font(k.ty.small)
                        .color(t.muted),
                ),
            );
        } else {
            for (idx, file) in changed_files.iter().enumerate() {
                let viewed_key = format!("{cid}:{}", file.path);
                let is_viewed = s.app.viewed_diffs.contains(&viewed_key);
                strip_inner = strip_inner.child(render_changed_file_row(
                    cid,
                    idx,
                    file,
                    room.selected_diff_path.as_deref() == Some(file.path.as_str()),
                    is_viewed,
                    k,
                    t,
                ));
            }
        }
        strip_inner
    });

    let file_strip = col()
        .key("changes-file-strip")
        .w_full()
        .max_h(168.0)
        .min_h(0.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .scroll(ScrollSpec::default())
        .child(strip_inner)
        .scroll_bar(k);

    let diff_area = render_diff_area(s, changed_files.is_empty(), k, t);

    col()
        .key("changes-tab")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(toolbar)
        .child(file_strip)
        .child(diff_area)
}

