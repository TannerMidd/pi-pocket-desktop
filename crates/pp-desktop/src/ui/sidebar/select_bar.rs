
use pp_protocol::types::ConversationId;
use pp_state::{
    AppAction, SidebarTab,
};
use rune::{Cursor, El, col, el, row, text};
use rune_kit::Kit;

use crate::app_state::{DesktopState, Overlay};
use crate::theme_kit::PocketTokens;
use crate::ui::icons;
use crate::worker::BackendCommand;


pub(super) fn render_bulk_select_bar(s: &DesktopState, t: &PocketTokens, k: &Kit) -> El {
    let selected_ids: Vec<ConversationId> = {
        let mut ids: Vec<ConversationId> = s.app.multi_selected.iter().copied().collect();
        ids.sort_unstable();
        ids
    };
    let count = selected_ids.len();
    let in_archived = s.app.sidebar_tab == SidebarTab::Archived;
    let all_pinned = !selected_ids.is_empty()
        && selected_ids
            .iter()
            .all(|id| s.app.pinned_sessions.contains(id));

    let ids_archive = selected_ids.clone();
    let ids_pin = selected_ids.clone();
    let ids_tags = selected_ids.clone();
    let ids_cleanup = selected_ids;

    let action_btn = |key: &'static str,
                      label: &'static str,
                      danger: bool,
                      on_click: Box<dyn Fn(&mut DesktopState)>|
     -> El {
        el().key(key)
            .px(7.0)
            .py(4.0)
            .radius(t.r_row)
            .fill(if danger { t.err_soft } else { t.card_raised })
            .border(
                1.0,
                if danger {
                    t.err.alpha(0.4)
                } else {
                    t.hair_strong
                },
            )
            .hover_fill(if danger {
                t.err.alpha(0.24)
            } else {
                k.c.hover
            })
            .cursor(Cursor::Pointer)
            .hit()
            .on_press(move |st: &mut DesktopState| on_click(st))
            .child(
                text(label)
                    .font(k.ty.small_medium)
                    .color(if danger { t.err } else { t.text }),
            )
    };

    col()
        .key("sidebar-select-bar")
        .w_full()
        .px(10.0)
        .py(8.0)
        .gap(7.0)
        .fill(t.card)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.hair_strong)
        .child(
            row()
                .w_full()
                .items_center()
                .justify_between()
                .child(
                    row()
                        .gap(5.0)
                        .items_center()
                        .child(
                            text(count.to_string())
                                .font(k.ty.small_medium)
                                .color(t.brand),
                        )
                        .child(text("selected").font(k.ty.small).color(t.muted)),
                )
                .child(
                    el().key("select-bar-clear")
                        .size(20.0, 20.0)
                        .center()
                        .radius(t.r_row)
                        .hover_fill(t.card_raised)
                        .cursor(Cursor::Pointer)
                        .hit()
                        .help("Clear selection")
                        .on_press(|st: &mut DesktopState| {
                            st.app.multi_selected.clear();
                            st.app.sessions_rev = st.app.sessions_rev.wrapping_add(1);
                        })
                        .child(icons::svg(&icons::CLOSE, 12.0, t.muted)),
                ),
        )
        .child(
            row()
                .w_full()
                .gap(5.0)
                .flex_wrap()
                .items_center()
                .child(action_btn(
                    "select-bar-archive",
                    if in_archived { "Unarchive" } else { "Archive" },
                    false,
                    Box::new(move |st: &mut DesktopState| {
                        let target_archived = !in_archived;
                        if target_archived {
                            st.record_undo_archive(ids_archive.clone());
                        }
                        for &id in &ids_archive {
                            st.dispatch(AppAction::UpdateSession {
                                id,
                                title: None,
                                archived: Some(target_archived),
                            });
                        }
                        st.app.multi_selected.clear();
                        st.app.sessions_rev = st.app.sessions_rev.wrapping_add(1);
                    }),
                ))
                .child(action_btn(
                    "select-bar-pin",
                    if all_pinned { "Unpin" } else { "Pin" },
                    false,
                    Box::new(move |st: &mut DesktopState| {
                        if all_pinned {
                            for &id in &ids_pin {
                                st.app.pinned_sessions.remove(&id);
                            }
                        } else {
                            for &id in &ids_pin {
                                st.app.pinned_sessions.insert(id);
                            }
                        }
                        st.app.sessions_rev = st.app.sessions_rev.wrapping_add(1);
                        st.save_prefs();
                    }),
                ))
                .child(action_btn(
                    "select-bar-tags",
                    "Tags",
                    false,
                    Box::new(move |st: &mut DesktopState| {
                        st.tag_edit_ids = ids_tags.clone();
                        st.tag_edit_input.clear();
                        st.open_overlay(Overlay::EditTags);
                    }),
                ))
                .child(action_btn(
                    "select-bar-cleanup",
                    "Clean up",
                    true,
                    Box::new(move |st: &mut DesktopState| {
                        st.open_overlay(Overlay::SessionCleanup);
                        st.send_command(BackendCommand::CleanupPlan {
                            ids: Some(ids_cleanup.clone()),
                            older_than_days: None,
                        });
                        st.send_command(BackendCommand::CleanupJob);
                    }),
                )),
        )
}

