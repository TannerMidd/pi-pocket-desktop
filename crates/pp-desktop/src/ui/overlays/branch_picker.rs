use pp_state::AppAction;
use rune::{Color, Cursor, El, ScrollSpec, col, el, row, text};
use rune_kit::{Kit, ScrollBar};

use crate::app_state::DesktopState;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;

use super::widgets::{push_modal, modal_header_with_icon, close_active_modal, badge_pill, secondary_icon_button, secondary_button};

// ---------------------------------------------------------------------------
// Branch Picker Modal
// ---------------------------------------------------------------------------

pub(super) fn push_branch_picker(overlays: &mut Vec<El>, s: &DesktopState, k: &Kit, t: &PocketTokens) {
    let room = s.app.active_room();
    let cid = room.map(|r| r.header.id);
    let branches = room.and_then(|r| r.branches.as_ref());

    let subtitle = branches.map(|b| {
        if b.changed > 0 {
            "Working tree has uncommitted changes"
        } else {
            "Select a local branch to check out"
        }
    });

    let header = modal_header_with_icon(
        &icons::BRANCH,
        "Switch Git Branch",
        subtitle,
        k,
        t,
        close_active_modal,
    );

    let mut list_inner = col().w_full().padding(12.0).gap(4.0);
    match (cid, branches) {
        (Some(id), Some(br)) if !br.local.is_empty() => {
            for b in &br.local {
                let name_cl = b.name.clone();
                let is_current = b.current;
                let mut item = row()
                    .key(format!("branch-{}", b.name))
                    .w_full()
                    .px(10.0)
                    .py(8.0)
                    .gap(8.0)
                    .items_center()
                    .radius(t.r_row)
                    .fill(if is_current {
                        t.ok_soft
                    } else {
                        Color::TRANSPARENT
                    })
                    .border(
                        1.0,
                        if is_current {
                            t.ok.alpha(0.35)
                        } else {
                            Color::TRANSPARENT
                        },
                    )
                    .hover_fill(if is_current { t.ok_soft } else { k.c.hover })
                    .cursor(Cursor::Pointer)
                    .hit()
                    .on_press(move |st: &mut DesktopState| {
                        if !is_current {
                            st.dispatch(AppAction::SwitchBranch {
                                id,
                                name: name_cl.clone(),
                                create: false,
                            });
                        }
                        st.app.active_modal = None;
                    })
                    .child(
                        col()
                            .grow(1.0)
                            .min_w(0.0)
                            .gap(2.0)
                            .child(
                                text(&b.name)
                                    .font(k.ty.mono)
                                    .color(if is_current { t.ok } else { t.text })
                                    .truncate(),
                            )
                            .child(
                                text(b.subject.as_deref().unwrap_or(""))
                                    .font(k.ty.small)
                                    .color(t.muted)
                                    .truncate(),
                            ),
                    );

                if is_current {
                    item = item.child(badge_pill("Current", t.ok, t.ok.alpha(0.18), k, t));
                }
                list_inner = list_inner.child(item);
            }
        }
        (Some(_), _) => {
            list_inner = list_inner.child(
                col().w_full().py(24.0).center().child(
                    text("No local branches loaded yet.")
                        .font(k.ty.small)
                        .color(t.muted),
                ),
            );
        }
        (None, _) => {
            list_inner = list_inner.child(
                col().w_full().py(24.0).center().child(
                    text("Open a session to switch git branches.")
                        .font(k.ty.small)
                        .color(t.muted),
                ),
            );
        }
    }

    let mut footer = row()
        .w_full()
        .px(16.0)
        .py(10.0)
        .items_center()
        .justify_between()
        .fill(t.card)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.hair);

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
    } else {
        footer = footer.child(el());
    }
    footer = footer.child(secondary_button("Close", k, t, close_active_modal));

    let card = col()
        .w_full()
        .min_h(0.0)
        .child(header)
        .child(
            col()
                .key("branch-picker-scroll")
                .w_full()
                .h(320.0)
                .shrink()
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(list_inner)
                .scroll_bar(k),
        )
        .child(footer);

    push_modal(
        overlays,
        "branch-picker",
        500.0,
        500.0,
        false,
        t,
        card,
        close_active_modal,
    );
}

