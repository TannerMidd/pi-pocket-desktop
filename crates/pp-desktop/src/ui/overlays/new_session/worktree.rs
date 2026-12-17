use rune::{Cursor, El, col, el, row, text};
use rune_kit::Kit;

use crate::app_state::DesktopState;
use crate::theme_kit::PocketTokens;
use crate::worker::BackendCommand;

use super::super::widgets::{checkbox_box, secondary_button};

pub(super) fn append_worktree_section(
    mut form_body: El,
    s: &DesktopState,
    current_cwd: &str,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    // Git Worktree checkbox toggle + live WorktreePreview status line
    let worktree_on = s.app.new_session_worktree;
    let cwd_for_wt = current_cwd.to_string();
    let worktree_toggle = row()
        .key("new-session-worktree-toggle")
        .w_full()
        .px(10.0)
        .py(8.0)
        .gap(10.0)
        .items_center()
        .radius(t.r_card)
        .fill(t.card)
        .border(
            1.0,
            if worktree_on {
                t.brand.alpha(0.45)
            } else {
                t.hair
            },
        )
        .hover_fill(k.c.hover)
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(move |st: &mut DesktopState| {
            st.app.new_session_worktree = !st.app.new_session_worktree;
            if st.app.new_session_worktree {
                let p = st.new_session_cwd_edit.text.trim().to_string();
                let target = if p.is_empty() {
                    cwd_for_wt.clone()
                } else {
                    p
                };
                let matching_cid = st.app.active_room().and_then(|r| {
                    (r.header.cwd == target).then_some(r.header.id)
                });
                st.send_command(BackendCommand::LoadWorktreePreview {
                    conv_id: matching_cid,
                    cwd: (!target.is_empty()).then_some(target),
                });
            }
        })
        .child(checkbox_box(worktree_on, k, t))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(1.0)
                .child(
                    text("Create Git Worktree")
                        .font(k.ty.ui_medium)
                        .color(t.text),
                )
                .child(
                    text("Start on a dedicated branch & worktree without touching your main checkout.")
                        .font(k.ty.small)
                        .color(t.muted)
                        .wrap(),
                ),
        );
    form_body = form_body.child(worktree_toggle);

    if worktree_on {
        let preview = s.app.active_room().and_then(|r| r.worktree_preview.as_ref());
        let (dot_col, bg_col, status_line) = if let Some(prev) = preview {
            let mut bits = Vec::new();
            if !prev.status.is_empty() {
                bits.push(prev.status.clone());
            }
            if let Some(b) = prev.branch.as_deref().filter(|b| !b.is_empty()) {
                bits.push(format!("branch: {b}"));
            }
            if let Some(r) = prev.reason.as_deref().filter(|r| !r.is_empty()) {
                bits.push(r.to_string());
            }
            let summary = if bits.is_empty() {
                if prev.ok {
                    "Git worktree ready".to_string()
                } else {
                    "Worktree unavailable".to_string()
                }
            } else {
                bits.join(" · ")
            };
            if prev.ok {
                (t.ok, t.ok_soft, summary)
            } else {
                (t.warn, t.warn_soft, summary)
            }
        } else {
            (
                t.link,
                t.well,
                "Worktree preview will verify git repository eligibility for this folder."
                    .to_string(),
            )
        };

        form_body = form_body.child(
            row()
                .key("new-session-wt-preview")
                .w_full()
                .px(10.0)
                .py(7.0)
                .gap(8.0)
                .items_center()
                .radius(t.r_row)
                .fill(bg_col)
                .border(1.0, dot_col.alpha(0.38))
                .child(el().size(7.0, 7.0).radius(t.r_pill).fill(dot_col))
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .child(text(status_line).font(k.ty.small).color(t.text).wrap()),
                )
                .child(secondary_button("Preview", k, t, |st| {
                    let p = st.new_session_cwd_edit.text.trim().to_string();
                    let matching_cid = st.app.active_room().and_then(|r| {
                        (r.header.cwd == p).then_some(r.header.id)
                    });
                    st.send_command(BackendCommand::LoadWorktreePreview {
                        conv_id: matching_cid,
                        cwd: (!p.is_empty()).then_some(p),
                    });
                })),
        );
    }

    form_body
}
