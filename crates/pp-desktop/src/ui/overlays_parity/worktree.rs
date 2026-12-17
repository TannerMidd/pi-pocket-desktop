
use rune::{
    Cursor, El, ScrollSpec, Tx, col, row, text,
};
use rune_kit::{Kit, ScrollBar};

use crate::app_state::DesktopState;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;
use crate::worker::BackendCommand;

use crate::ui::overlays::{
    badge_pill, push_modal,
};

use super::widgets::{worktree_preview_banner, empty_state_box, parity_modal_header_with_actions, icon_secondary_button, kv_line};
use super::close_parity_overlay;

// ===========================================================================
// 12. Overlay::Worktree, Overlay::HistorySearch, Overlay::Trust
// ===========================================================================

pub(super) fn push_worktree(overlays: &mut Vec<El>, s: &DesktopState, k: &Kit, t: &PocketTokens) {
    let room = s.app.active_room();
    let cid = room.map(|r| r.header.id);

    let header = parity_modal_header_with_actions(
        &icons::BRANCH,
        t.brand,
        "Worktree Info",
        Some(room.map(|r| r.display_title()).unwrap_or("No active session")),
        cid.map(|id| {
            icon_secondary_button(&icons::RELOAD, "Refresh preview", k, t, move |st| {
                st.send_command(BackendCommand::LoadWorktreePreview {
                    conv_id: Some(id),
                    cwd: None,
                });
            })
        })
        .into_iter()
        .collect(),
        t,
    );

    let mut body = col().w_full().padding(16.0).gap(12.0);
    if let Some(room) = room {
        if let Some(wt) = room.header.worktree.as_ref() {
            let copy_path = wt.path.clone().unwrap_or_else(|| room.header.cwd.clone());
            body = body.child(
                col()
                    .w_full()
                    .padding(12.0)
                    .gap(6.0)
                    .radius(t.r_card)
                    .fill(t.card)
                    .border(1.0, t.brand.alpha(0.4))
                    .child(
                        row()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .child(badge_pill("Active Worktree", t.brand, t.brand_soft, k, t))
                            .child(
                                row()
                                    .key("wt-copy-path")
                                    .px(9.0)
                                    .py(4.5)
                                    .gap(5.0)
                                    .items_center()
                                    .radius(t.r_control)
                                    .fill(t.well)
                                    .border(1.0, t.hair)
                                    .hover_fill(k.c.hover)
                                    .cursor(Cursor::Pointer)
                                    .hit()
                                    .on_press(move |st: &mut DesktopState, tx: &mut Tx| {
                                        tx.copy(copy_path.clone());
                                        st.app.push_notice("info", "Copied worktree path");
                                    })
                                    .child(icons::svg(&icons::COPY, 12.0, t.muted))
                                    .child(text("Copy path").font(k.ty.small).color(t.text)),
                            ),
                    )
                    .child(kv_line("Branch", &wt.branch, k, t))
                    .child(kv_line(
                        "Path",
                        wt.path.as_deref().unwrap_or(&room.header.cwd),
                        k,
                        t,
                    ))
                    .child(kv_line("Source", &wt.source, k, t)),
            );
        } else {
            body = body.child(
                col()
                    .w_full()
                    .padding(12.0)
                    .gap(6.0)
                    .radius(t.r_card)
                    .fill(t.card)
                    .border(1.0, t.hair)
                    .child(
                        text("Standard Workspace Checkout")
                            .font(k.ty.ui_medium)
                            .color(t.text),
                    )
                    .child(kv_line("Folder", &room.header.cwd, k, t))
                    .child(kv_line(
                        "Git Repo",
                        match room.header.in_repository {
                            Some(true) => "Yes",
                            Some(false) => "No",
                            None => "Unknown",
                        },
                        k,
                        t,
                    )),
            );
        }

        if let Some(preview) = room.worktree_preview.as_ref() {
            body = body.child(
                col()
                    .w_full()
                    .gap(6.0)
                    .child(
                        text("LIVE WORKTREE PREVIEW")
                            .font(k.ty.small_medium)
                            .color(t.faint),
                    )
                    .child(worktree_preview_banner(preview, k, t)),
            );
        }
    } else {
        body = body.child(empty_state_box(
            "No active session",
            "Open a session to inspect git worktree details.",
            k,
            t,
        ));
    }

    let card = col().w_full().child(header).child(
        col()
            .key("worktree-scroll")
            .w_full()
            .h(340.0)
            .min_h(0.0)
            .scroll(ScrollSpec::default())
            .child(body)
            .scroll_bar(k),
    );

    push_modal(
        overlays,
        "worktree-info",
        560.0,
        460.0,
        false,
        t,
        card,
        close_parity_overlay,
    );
}

