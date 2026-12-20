use pp_protocol::types::WorktreePreview;
use rune::{Cursor, El, col, el, row, text};
use rune_kit::{Kit, headless};

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;
use crate::ui::sheets_settings::widgets::kit_focus_ring;
use crate::worker::BackendCommand;

use super::super::widgets::{checkbox_box, secondary_button};

/// The folder currently chosen in the New Session modal (trimmed).
pub(super) fn effective_cwd(s: &DesktopState) -> String {
    let edited = s.new_session_cwd_edit.text.trim();
    if !edited.is_empty() {
        edited.to_string()
    } else {
        s.app.new_session_cwd.trim().to_string()
    }
}

/// The loaded worktree preview for `cwd`, keyed by folder path (`P-024`).
pub(super) fn worktree_preview_for<'a>(
    s: &'a DesktopState,
    cwd: &str,
) -> Option<&'a WorktreePreview> {
    let target = cwd.trim();
    if target.is_empty() {
        return None;
    }
    s.app.worktree_previews.get(target)
}

/// Whether `cwd` has a ready worktree preview (matching web `worktree-preview.js`:
/// `preview.ok === true && preview.status === "ready"`).
///
/// On servers older than 0.36.0 (without `ServerFeature::WorktreePreview`), returns `true` so
/// session creation is not blocked waiting for a preview route that does not exist.
pub(super) fn worktree_preview_ready(s: &DesktopState, cwd: &str) -> bool {
    if !crate::ui::server_compat::server_feature_available(
        s,
        crate::ui::server_compat::ServerFeature::WorktreePreview,
    ) {
        return true;
    }
    worktree_preview_for(s, cwd).is_some_and(|p| p.ok && p.status == "ready")
}

/// Requests a folder-keyed worktree preview when `target` is non-empty and the server supports it.
pub(super) fn request_worktree_preview(st: &mut DesktopState, target: &str) {
    if !crate::ui::server_compat::server_feature_available(
        st,
        crate::ui::server_compat::ServerFeature::WorktreePreview,
    ) {
        return;
    }
    let trimmed = target.trim();
    if trimmed.is_empty() {
        return;
    }
    st.app.new_session_cwd = trimmed.to_string();
    st.send_command(BackendCommand::LoadWorktreePreview {
        conv_id: None,
        cwd: Some(trimmed.to_string()),
    });
}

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
    let worktree_visual = row()
        .key("new-session-worktree-toggle")
        .w_full()
        .px(14.0)
        .py(12.0)
        .gap(10.0)
        .items_center()
        .radius(t.r_card)
        .fill(t.card)
        .border(
            1.0,
            if worktree_on
        && crate::ui::server_compat::server_feature_available(
            s,
            crate::ui::server_compat::ServerFeature::WorktreePreview,
        )
    {
                t.brand.alpha(0.45)
            } else {
                t.hair
            },
        )
        .hover_fill(k.c.hover)
        .cursor(Cursor::Pointer)
        .hit()
        .child(checkbox_box(worktree_on, k, t).a11y_hidden())
        .child(
            col()
                .grow(1.0)
                .fluid()
                .gap(4.0)
                .child(
                    text("Create Git Worktree")
                        .font(k.ty.ui_medium)
                        .color(t.text),
                )
                .child(
                    text("Start on a dedicated branch & worktree without touching your main checkout.")
                        .font(k.ty.small)
                        .color(t.muted)
                        .flow()
                        .a11y_hidden(),
                ),
        );
    // AY-15 (INBOX T-128): a named switch with its on and off state (web `role="switch"`): a
    // Tab stop with the focus ring; Return and Space turn it on and off.
    let worktree_toggle = headless::Switch::new(worktree_on, kit_focus_ring(worktree_visual, k))
        .label("Create Git Worktree")
        .description("Start on a dedicated branch & worktree without touching your main checkout.")
        .press_on_return(true)
        .on_toggle(move |st: &mut DesktopState| {
            st.app.new_session_worktree = !st.app.new_session_worktree;
            if st.app.new_session_worktree {
                let target = effective_cwd(st);
                let target = if target.is_empty() {
                    cwd_for_wt.clone()
                } else {
                    target
                };
                request_worktree_preview(st, &target);
            }
        })
        .build();
    form_body = form_body.child(worktree_toggle);

    if worktree_on
        && crate::ui::server_compat::server_feature_available(
            s,
            crate::ui::server_compat::ServerFeature::WorktreePreview,
        )
    {
        let preview = worktree_preview_for(s, current_cwd);
        let (dot_col, bg_col, status_line, detail_line, low_space_warn) =
            if let Some(prev) = preview {
                let placement = prev.extra.get("placement").and_then(|v| v.as_object());
                let dest_label = placement
                    .and_then(|p| p.get("destinationLabel"))
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                let dest_path = placement
                    .and_then(|p| p.get("destinationPath"))
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                let low_space = prev
                    .extra
                    .get("space")
                    .and_then(|v| v.get("lowSpaceWarning"))
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let guidance = prev
                    .extra
                    .get("guidance")
                    .and_then(|v| v.as_array())
                    .and_then(|arr| arr.first())
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty());

                let mut bits = Vec::new();
                if let Some(label) = dest_label {
                    bits.push(format!("Destination: {label}"));
                } else if !prev.status.trim().is_empty() {
                    bits.push(prev.status.trim().to_string());
                }
                if let Some(b) = prev.branch.as_deref().map(str::trim).filter(|b| !b.is_empty()) {
                    bits.push(format!("branch: {b}"));
                }
                if let Some(r) = prev.reason.as_deref().map(str::trim).filter(|r| !r.is_empty()) {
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

                let detail = dest_path
                    .map(str::to_string)
                    .or_else(|| (!prev.ok).then(|| guidance.map(str::to_string)).flatten());

                let (dot, bg) = if !prev.ok {
                    (t.err, t.err_soft)
                } else if low_space {
                    (t.warn, t.warn_soft)
                } else {
                    (t.ok, t.ok_soft)
                };
                (dot, bg, summary, detail, prev.ok && low_space)
            } else if current_cwd.trim().is_empty() {
                (
                    t.muted,
                    t.well,
                    "Choose a workspace folder to preview worktree placement.".to_string(),
                    None,
                    false,
                )
            } else {
                (
                    t.link,
                    t.well,
                    "Checking worktree destination and free space…".to_string(),
                    None,
                    false,
                )
            };

        let mut text_col = col()
            .grow(1.0)
            .fluid()
            .gap(4.0)
            .child(text(status_line).font(k.ty.small).color(t.text).flow());
        if let Some(detail) = detail_line {
            text_col = text_col.child(text(detail).font(k.ty.small).color(t.muted).flow());
        }
        if low_space_warn {
            text_col = text_col.child(
                text("Low free space will remain on this drive after checkout.")
                    .font(k.ty.small)
                    .color(t.warn)
                    .flow(),
            );
        }

        form_body = form_body.child(
            row()
                .key("new-session-wt-preview")
                .w_full()
                .px(14.0)
                .py(12.0)
                .gap(8.0)
                .items_center()
                .radius(t.r_row)
                .fill(bg_col)
                .border(1.0, dot_col.alpha(0.38))
                .child(el().size(7.0, 7.0).radius(t.r_pill).fill(dot_col))
                .child(text_col)
                .child(
                    secondary_button("Preview", k, t, |st| {
                        let target = effective_cwd(st);
                        request_worktree_preview(st, &target);
                    })
                    .key("new-session-wt-preview-btn"),
                ),
        );
    }

    form_body
}
