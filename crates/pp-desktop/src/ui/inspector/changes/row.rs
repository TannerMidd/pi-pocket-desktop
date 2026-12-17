use pp_protocol::types::{
    ChangedFile, ConversationId,
};
use pp_state::AppAction;
use rune::{
    Color, Cursor, El, TextStyle, el, row, text,
};
use rune_kit::Kit;

use crate::app_state::DesktopState;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;

use super::super::widgets::badge_pill;

#[allow(clippy::too_many_arguments)]
pub(super) fn render_changed_file_row(
    cid: ConversationId,
    idx: usize,
    file: &ChangedFile,
    selected: bool,
    viewed: bool,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let (badge_ch, badge_fg, badge_bg) = change_kind_badge(&file.kind, t);
    let path_for_diff = file.path.clone();
    let path_for_revert = file.path.clone();
    let viewed_key = format!("{cid}:{}", file.path);

    let viewed_btn = row()
        .key(format!("chg-viewed-{}", file.path))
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
        .hover_fill(if viewed { t.ok.alpha(0.24) } else { k.c.hover })
        .cursor(Cursor::Pointer)
        .hit()
        .help(if viewed {
            "Viewed — click to mark unviewed"
        } else {
            "Mark file as viewed"
        })
        .on_press(move |st: &mut DesktopState| {
            if !st.app.viewed_diffs.remove(&viewed_key) {
                st.app.viewed_diffs.insert(viewed_key.clone());
            }
            st.save_prefs();
        })
        .child(if viewed {
            icons::svg(&icons::CHECK, 11.0, t.ok)
        } else {
            el()
        });

    let mut select_part = row()
        .key(format!("chg-select-{}", file.path))
        .grow(1.0)
        .min_w(0.0)
        .gap(6.0)
        .items_center()
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(move |st: &mut DesktopState| {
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
        })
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
                .min_w(0.0)
                .truncate(),
        );

    if file.by_pi {
        select_part = select_part.child(badge_pill("Pi", t.brand, t.brand_soft, k, t));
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
            stats = stats.child(text(format!("+{added}")).font(stat_style).color(t.ok));
        }
        if let Some(removed) = removed_n {
            stats = stats.child(text(format!("−{removed}")).font(stat_style).color(t.err));
        }
        select_part = select_part.child(stats);
    }

    let revert_btn = row()
        .key(format!("revert-{}", file.path))
        .px(6.5)
        .py(3.0)
        .gap(3.5)
        .items_center()
        .radius(t.r_row)
        .fill(Color::TRANSPARENT)
        .border(1.0, t.hair)
        .hover_fill(t.err_soft)
        .hover_border(t.err.alpha(0.45))
        .cursor(Cursor::Pointer)
        .hit()
        .help("Revert changes to this file")
        .on_press(move |st: &mut DesktopState| {
            st.dispatch(AppAction::RevertChange {
                id: cid,
                path: path_for_revert.clone(),
            });
        })
        .child(icons::svg(&icons::HISTORY, 11.5, t.muted))
        .child(text("Revert").font(k.ty.small).color(t.muted));

    row()
        .key(format!("chg-{}", file.path))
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
        .child(select_part)
        .child(revert_btn)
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

