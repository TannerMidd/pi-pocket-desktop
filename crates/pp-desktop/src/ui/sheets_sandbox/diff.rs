//! Sandbox diff review and owner-only Apply view (B3-33b: P-231).
//!
//! Mirrors `pi-pocket/src/server/extensions/gondolin/index.js:158-391`, reusing the app's
//! `rune_kit::diff::DiffView` read-only and guarding Apply with both the owner-only rule and
//! an inline confirmation that summarizes exactly what will be created.

use pp_protocol::types::{GondolinApplyRequest, GondolinDiff, GondolinPatchFile};
use rune::{Color, Cursor, El, ScrollSpec, Tx, col, el, row, text};
use rune_kit::diff::{DiffMode, DiffView};
use rune_kit::{Kit, TextInput, headless};

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketScrollBar, PocketTokens, scroll_bar_style};
use crate::ui::icons;
use crate::ui::sheets_settings::widgets::{
    badge_pill, compact_btn, compact_icon_btn, compact_icon_btn_disabled, kit_focus_ring,
    modal_header, segment_item, segmented_container, sheet_button, sheet_toggle,
};
use crate::worker::BackendCommand;

use super::{SANDBOX_ICON, is_sandbox_owner};

/// Maximum changed filenames listed individually inside the Apply confirmation box.
const MAX_CONFIRM_FILES: usize = 6;

fn render_error_box(key: String, message: &str, k: &Kit, t: &PocketTokens) -> El {
    col()
        .key(key)
        .w_full()
        .min_w(0.0)
        .padding(10.0)
        .radius(8.0)
        .fill(t.err_soft)
        .border(1.0, t.err.alpha(0.45))
        .child(text(message).font(k.ty.small).color(t.err).flow())
}

fn primary_action_btn(
    key: impl Into<String>,
    label: &str,
    disabled: bool,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let body = row()
        .key(key.into())
        .px(12.0)
        .py(6.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.brand_fill)
        .child(text(label).font(k.ty.small_medium).color(t.brand_fill_ink));
    sheet_button(body, label, disabled, k, on_press)
}

fn file_status_style<'a>(status: &'a str, t: &PocketTokens) -> (&'a str, Color, Color) {
    match status {
        "added" => ("added", t.ok, t.ok_soft),
        "deleted" => ("deleted", t.err, t.err_soft),
        "renamed" => ("renamed", t.warn, t.warn_soft),
        "modified" => ("modified", t.brand, t.brand_soft),
        other => (
            if other.is_empty() { "changed" } else { other },
            t.muted,
            t.well,
        ),
    }
}

fn file_display_path(file: &GondolinPatchFile) -> String {
    match file
        .old_path
        .as_deref()
        .map(str::trim)
        .filter(|old| !old.is_empty() && *old != file.path.as_str())
    {
        Some(old) => format!("{old} -> {}", file.path),
        None => file.path.clone(),
    }
}

fn short_commit(commit: &str) -> &str {
    let end = commit
        .char_indices()
        .nth(8)
        .map_or(commit.len(), |(idx, _)| idx);
    &commit[..end]
}

fn request_reload_diff(st: &mut DesktopState, sandbox_id: String) {
    if st.sandbox_ui.diff_loading {
        return;
    }
    st.sandbox_ui.diff_loading = true;
    st.sandbox_ui.diff_error = None;
    st.sandbox_ui.apply_confirm = false;
    st.sandbox_ui.apply_error = None;
    st.send_command(BackendCommand::LoadSandboxDiff { id: sandbox_id });
}

/// Validates Apply inputs and opens the inline confirmation prompt without applying yet.
fn arm_apply_confirm(st: &mut DesktopState) {
    if !is_sandbox_owner(st) || st.sandbox_ui.applying || st.sandbox_ui.diff_loading {
        return;
    }
    let Some(diff) = st.sandbox_ui.diff_data.as_deref() else {
        st.sandbox_ui.apply_error =
            Some("Review the diff first before applying sandbox changes.".to_string());
        return;
    };
    if !diff.ok {
        st.sandbox_ui.apply_error =
            Some("This patch is blocked for safety and cannot be applied.".to_string());
        return;
    }
    if diff.files.is_empty() {
        st.sandbox_ui.apply_error = Some("There are no changes to apply.".to_string());
        return;
    }
    if diff.patch_hash.trim().is_empty() {
        st.sandbox_ui.apply_error =
            Some("Review the diff again: missing patch hash for apply.".to_string());
        return;
    }
    if st.sandbox_ui.apply_repo_edit.text.trim().is_empty() {
        st.sandbox_ui.apply_error =
            Some("Specify a target local git repository path.".to_string());
        return;
    }
    if st.sandbox_ui.apply_branch_edit.text.trim().is_empty() {
        st.sandbox_ui.apply_error = Some("Enter a new branch name.".to_string());
        return;
    }
    st.sandbox_ui.apply_error = None;
    st.sandbox_ui.apply_confirm = true;
}

/// Dispatches `BackendCommand::ApplySandbox` after owner confirmation.
fn confirm_apply_sandbox(st: &mut DesktopState) {
    if !is_sandbox_owner(st) || st.sandbox_ui.applying || !st.sandbox_ui.apply_confirm {
        return;
    }
    let Some(sandbox_id) = st.sandbox_ui.review_id.clone() else {
        return;
    };
    let Some(diff) = st.sandbox_ui.diff_data.as_deref() else {
        st.sandbox_ui.apply_confirm = false;
        st.sandbox_ui.apply_error =
            Some("Review the diff first before applying sandbox changes.".to_string());
        return;
    };
    if !diff.ok || diff.files.is_empty() || diff.patch_hash.trim().is_empty() {
        st.sandbox_ui.apply_confirm = false;
        return;
    }

    let repo_path = st.sandbox_ui.apply_repo_edit.text.trim().to_string();
    let branch_name = st.sandbox_ui.apply_branch_edit.text.trim().to_string();
    let commit_message = st.sandbox_ui.apply_commit_edit.text.trim().to_string();
    if repo_path.is_empty() || branch_name.is_empty() {
        st.sandbox_ui.apply_confirm = false;
        st.sandbox_ui.apply_error =
            Some("Specify both a target repository path and a new branch name.".to_string());
        return;
    }

    let request = GondolinApplyRequest {
        repo_path: Some(repo_path),
        branch_name: Some(branch_name),
        commit_message: (!commit_message.is_empty()).then_some(commit_message),
        patch_hash: diff.patch_hash.clone(),
    };
    st.sandbox_ui.applying = true;
    st.sandbox_ui.apply_confirm = false;
    st.sandbox_ui.apply_error = None;
    st.send_command(BackendCommand::ApplySandbox {
        id: sandbox_id,
        request: Box::new(request),
    });
}

fn render_blocked_banner(reasons: &[String], k: &Kit, t: &PocketTokens) -> El {
    let mut box_el = col()
        .key("sandbox-diff-blocked")
        .w_full()
        .min_w(0.0)
        .padding(10.0)
        .gap(5.0)
        .radius(8.0)
        .fill(t.err_soft)
        .border(1.0, t.err.alpha(0.45))
        .child(
            row()
                .w_full()
                .min_w(0.0)
                .gap(6.0)
                .items_center()
                .child(icons::svg(&icons::ALERT, 13.5, t.err).a11y_hidden())
                .child(
                    text("Patch blocked for safety:")
                        .font(k.ty.small_medium)
                        .color(t.err)
                        .flow(),
                ),
        );
    for (idx, reason) in reasons.iter().enumerate() {
        box_el = box_el.child(
            text(format!("• {reason}"))
                .key(format!("sandbox-diff-blocked-{idx}"))
                .font(k.ty.small)
                .color(t.err)
                .flow(),
        );
    }
    box_el
}

fn render_risky_banner(diff: &GondolinDiff, k: &Kit, t: &PocketTokens) -> El {
    let mut box_el = col()
        .key("sandbox-diff-risky")
        .w_full()
        .min_w(0.0)
        .padding(10.0)
        .gap(5.0)
        .radius(8.0)
        .fill(t.warn_soft)
        .border(1.0, t.warn.alpha(0.45))
        .child(
            row()
                .w_full()
                .min_w(0.0)
                .gap(6.0)
                .items_center()
                .child(icons::svg(&icons::ALERT, 13.5, t.warn).a11y_hidden())
                .child(
                    text("High-risk files changed — review carefully before running code:")
                        .font(k.ty.small_medium)
                        .color(t.warn)
                        .flow(),
                ),
        );
    for (idx, risk) in diff.risky_files.iter().enumerate() {
        box_el = box_el.child(
            text(format!("• {} — {}", risk.path, risk.reason))
                .key(format!("sandbox-diff-risky-{idx}"))
                .font(k.ty.small)
                .color(t.text)
                .flow(),
        );
    }
    box_el
}

fn render_copy_patch_btn(patch: String, k: &Kit, t: &PocketTokens) -> El {
    let body = row()
        .key("sandbox-diff-copy-patch")
        .px(9.0)
        .py(4.0)
        .gap(5.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .hover_fill(k.c.hover)
        .child(icons::svg(&icons::COPY, 12.0, t.muted).a11y_hidden())
        .child(text("Copy patch").font(k.ty.small_medium).color(t.text));
    let content = kit_focus_ring(body.cursor(Cursor::Pointer).hit(), k);
    headless::Button::new(content)
        .label("Copy patch")
        .press_on_return(true)
        .on_press(move |_st: &mut DesktopState, tx: &mut Tx| {
            tx.copy(patch.clone());
        })
        .build()
}

fn render_files_summary_card(
    diff: &GondolinDiff,
    s: &DesktopState,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let wrap_on = s.sandbox_ui.diff_wrap;
    let split_on = s.sandbox_ui.diff_split;

    let wrap_btn = {
        let body = row()
            .key("sandbox-diff-wrap-toggle")
            .px(8.0)
            .py(4.0)
            .items_center()
            .radius(t.r_control)
            .fill(if wrap_on { t.brand_soft } else { t.card })
            .border(
                1.0,
                if wrap_on {
                    t.brand.alpha(0.45)
                } else {
                    t.hair_strong
                },
            )
            .hover_fill(if wrap_on { t.brand_soft } else { k.c.hover })
            .child(
                text("Wrap")
                    .font(k.ty.small_medium)
                    .color(if wrap_on { t.brand } else { t.text }),
            );
        sheet_toggle(
            body,
            "Wrap long lines",
            Some("Toggle soft line wrap in diff view"),
            wrap_on,
            k,
            |st: &mut DesktopState| {
                st.sandbox_ui.diff_wrap = !st.sandbox_ui.diff_wrap;
                st.sandbox_ui.diff_state.set_wrap(st.sandbox_ui.diff_wrap);
            },
        )
    };

    let mode_ctrl = segmented_container(t)
        .child(segment_item(
            "sandbox-diff-mode-unified",
            "Unified",
            !split_on,
            k,
            t,
            |st: &mut DesktopState| {
                st.sandbox_ui.diff_split = false;
                st.sandbox_ui.diff_state.set_mode(DiffMode::Unified);
            },
        ))
        .child(segment_item(
            "sandbox-diff-mode-split",
            "Split",
            split_on,
            k,
            t,
            |st: &mut DesktopState| {
                st.sandbox_ui.diff_split = true;
                st.sandbox_ui.diff_state.set_mode(DiffMode::Split);
            },
        ));

    let mut controls = row()
        .key("sandbox-diff-controls")
        .gap(6.0)
        .flex_wrap()
        .items_center()
        .child(wrap_btn)
        .child(mode_ctrl);
    if !diff.patch.is_empty() {
        controls = controls.child(render_copy_patch_btn(diff.patch.clone(), k, t));
    }

    let summary_text = format!(
        "{} file(s) changed (+{} / -{})",
        diff.files.len(),
        diff.total_added,
        diff.total_removed
    );

    let head = row()
        .key("sandbox-diff-summary-head")
        .w_full()
        .min_w(0.0)
        .gap(8.0)
        .flex_wrap()
        .items_center()
        .child(
            text(summary_text)
                .key("sandbox-diff-summary")
                .font(k.ty.ui_medium)
                .color(t.text)
                .grow(1.0)
                .flow(),
        )
        .child(controls);

    let mut file_list = col()
        .key("sandbox-diff-file-list")
        .w_full()
        .min_w(0.0)
        .gap(4.0);

    for (idx, file) in diff.files.iter().enumerate() {
        let (st_label, st_fg, st_bg) = file_status_style(&file.status, t);
        let path_text = file_display_path(file);
        let stats_text = format!("+{} / -{}", file.added, file.removed);

        file_list = file_list.child(
            row()
                .key(format!("sandbox-diff-file-{idx}"))
                .w_full()
                .min_w(0.0)
                .px(8.0)
                .py(5.0)
                .gap(8.0)
                .flex_wrap()
                .items_center()
                .radius(6.0)
                .fill(t.well)
                .border(1.0, t.hair)
                .child(badge_pill(st_label, st_fg, st_bg, k, t))
                .child(
                    text(path_text)
                        .key(format!("sandbox-diff-file-path-{idx}"))
                        .font(k.ty.mono)
                        .color(t.text)
                        .grow(1.0)
                        .flow(),
                )
                .child(
                    text(stats_text)
                        .key(format!("sandbox-diff-file-stats-{idx}"))
                        .font(k.ty.small)
                        .color(t.muted),
                ),
        );
    }

    col()
        .key("sandbox-diff-summary-card")
        .w_full()
        .min_w(0.0)
        .padding(12.0)
        .gap(8.0)
        .radius(t.r_card)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .child(head)
        .child(file_list)
}

fn render_diff_viewer(diff: &GondolinDiff, s: &DesktopState, k: &Kit, t: &PocketTokens) -> El {
    if !s.sandbox_ui.diff_state.files().is_empty() {
        col()
            .key("sandbox-diff-host")
            .w_full()
            .min_w(0.0)
            .h(320.0)
            .min_h(0.0)
            .radius(t.r_card)
            .fill(t.card)
            .border(1.0, t.hair_strong)
            .clip_rounded(t.r_card)
            .child(
                DiffView::new(
                    |st: &DesktopState| st.sandbox_ui.diff_state.as_ref(),
                    |st: &mut DesktopState| st.sandbox_ui.diff_state.as_mut(),
                )
                .key("sandbox-diff-view")
                .scroll_bar_styled(scroll_bar_style(k))
                .build(s, k),
            )
    } else if !diff.patch.trim().is_empty() {
        col()
            .key("sandbox-diff-raw-patch")
            .w_full()
            .min_w(0.0)
            .max_h(300.0)
            .min_h(0.0)
            .padding(10.0)
            .radius(t.r_card)
            .fill(t.well)
            .border(1.0, t.hair_strong)
            .scroll(ScrollSpec::default())
            .child(text(&diff.patch).font(k.ty.mono).color(t.text).flow())
            .pocket_scroll_bar(k)
    } else {
        el().key("sandbox-diff-no-patch")
    }
}

fn render_apply_confirm_box(
    diff: &GondolinDiff,
    s: &DesktopState,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let repo = s.sandbox_ui.apply_repo_edit.text.trim();
    let branch = s.sandbox_ui.apply_branch_edit.text.trim();
    let summary = format!(
        "Create branch {branch} in {repo} with {} changed file(s) (+{} / -{}).",
        diff.files.len(),
        diff.total_added,
        diff.total_removed
    );

    let mut files_preview = col()
        .key("sandbox-apply-confirm-files")
        .w_full()
        .min_w(0.0)
        .gap(2.0);
    for (idx, file) in diff.files.iter().take(MAX_CONFIRM_FILES).enumerate() {
        files_preview = files_preview.child(
            text(format!(
                "• {} ({}, +{}/-{})",
                file_display_path(file),
                file.status,
                file.added,
                file.removed
            ))
            .key(format!("sandbox-apply-confirm-file-{idx}"))
            .font(k.ty.small)
            .color(t.text)
            .flow(),
        );
    }
    if diff.files.len() > MAX_CONFIRM_FILES {
        let rest = diff.files.len() - MAX_CONFIRM_FILES;
        files_preview = files_preview.child(
            text(format!("…and {rest} more file(s)"))
                .key("sandbox-apply-confirm-more")
                .font(k.ty.small)
                .color(t.muted)
                .flow(),
        );
    }

    let mut box_el = col()
        .key("sandbox-apply-confirm-box")
        .w_full()
        .min_w(0.0)
        .padding(10.0)
        .gap(8.0)
        .radius(8.0)
        .fill(t.warn_soft)
        .border(1.0, t.warn.alpha(0.45))
        .child(
            text("Confirm apply to new branch")
                .key("sandbox-apply-confirm-title")
                .font(k.ty.small_medium)
                .color(t.text)
                .flow(),
        )
        .child(
            text(summary)
                .key("sandbox-apply-confirm-summary")
                .font(k.ty.small)
                .color(t.text)
                .flow(),
        )
        .child(files_preview);

    if !diff.risky_files.is_empty() {
        box_el = box_el.child(
            text(format!(
                "Includes {} high-risk file(s) flagged above.",
                diff.risky_files.len()
            ))
            .key("sandbox-apply-confirm-risky")
            .font(k.ty.small_medium)
            .color(t.warn)
            .flow(),
        );
    }

    box_el = box_el
        .child(
            text("Git hooks are disabled; your active working tree will not be modified.")
                .key("sandbox-apply-confirm-safety")
                .font(k.ty.small)
                .color(t.muted)
                .flow(),
        )
        .child(
            row()
                .key("sandbox-apply-confirm-actions")
                .w_full()
                .min_w(0.0)
                .gap(6.0)
                .justify_end()
                .items_center()
                .child(compact_btn(
                    "sandbox-apply-confirm-cancel",
                    "Cancel",
                    k,
                    t,
                    |st: &mut DesktopState| {
                        st.sandbox_ui.apply_confirm = false;
                    },
                ))
                .child(primary_action_btn(
                    "sandbox-apply-confirm-go",
                    if s.sandbox_ui.applying {
                        "Applying…"
                    } else {
                        "Confirm apply"
                    },
                    s.sandbox_ui.applying,
                    k,
                    t,
                    confirm_apply_sandbox,
                )),
        );

    box_el
}

fn render_apply_section(diff: &GondolinDiff, s: &DesktopState, k: &Kit, t: &PocketTokens) -> El {
    if !is_sandbox_owner(s) {
        return col()
            .key("sandbox-apply-owner-only")
            .w_full()
            .min_w(0.0)
            .padding(12.0)
            .radius(t.r_card)
            .fill(t.card)
            .border(1.0, t.hair)
            .child(
                text("Only the server owner can apply sandbox changes to a local git branch.")
                    .font(k.ty.small)
                    .color(t.muted)
                    .flow(),
            );
    }

    let repo_input = TextInput::new(&s.sandbox_ui.apply_repo_edit)
        .placeholder("/path/to/repo")
        .width(None)
        .on_edit(|st: &mut DesktopState| {
            st.sandbox_ui.apply_confirm = false;
            &mut st.sandbox_ui.apply_repo_edit
        })
        .on_submit(|st: &mut DesktopState, _tx: &mut Tx| {
            arm_apply_confirm(st);
        })
        .build(k);

    let branch_input = TextInput::new(&s.sandbox_ui.apply_branch_edit)
        .placeholder("sandbox/sb-id")
        .width(None)
        .on_edit(|st: &mut DesktopState| {
            st.sandbox_ui.apply_confirm = false;
            &mut st.sandbox_ui.apply_branch_edit
        })
        .on_submit(|st: &mut DesktopState, _tx: &mut Tx| {
            arm_apply_confirm(st);
        })
        .build(k);

    let commit_input = TextInput::new(&s.sandbox_ui.apply_commit_edit)
        .placeholder("Apply sandbox changes")
        .width(None)
        .on_edit(|st: &mut DesktopState| {
            st.sandbox_ui.apply_confirm = false;
            &mut st.sandbox_ui.apply_commit_edit
        })
        .on_submit(|st: &mut DesktopState, _tx: &mut Tx| {
            arm_apply_confirm(st);
        })
        .build(k);

    let mut form = col()
        .key("sandbox-apply-section")
        .w_full()
        .min_w(0.0)
        .padding(12.0)
        .gap(10.0)
        .radius(t.r_card)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .child(
            row()
                .key("sandbox-apply-heading")
                .w_full()
                .min_w(0.0)
                .gap(6.0)
                .items_center()
                .child(icons::svg(&icons::BRANCH, 13.5, t.brand).a11y_hidden())
                .child(
                    text("Apply to a new local git branch")
                        .font(k.ty.ui_medium)
                        .color(t.text)
                        .flow(),
                ),
        )
        .child(
            text("Applies to a new branch with git hooks disabled; your active checkout is untouched.")
                .key("sandbox-apply-caption")
                .font(k.ty.small)
                .color(t.muted)
                .flow(),
        )
        .child(
            col()
                .key("sandbox-apply-repo-field")
                .w_full()
                .min_w(0.0)
                .gap(4.0)
                .child(
                    text("Target repository")
                        .font(k.ty.small_medium)
                        .color(t.muted),
                )
                .child(
                    el().key("sandbox-apply-repo-slot")
                        .w_full()
                        .min_w(0.0)
                        .child(repo_input),
                ),
        )
        .child(
            col()
                .key("sandbox-apply-branch-field")
                .w_full()
                .min_w(0.0)
                .gap(4.0)
                .child(
                    text("New branch name")
                        .font(k.ty.small_medium)
                        .color(t.muted),
                )
                .child(
                    el().key("sandbox-apply-branch-slot")
                        .w_full()
                        .min_w(0.0)
                        .child(branch_input),
                ),
        )
        .child(
            col()
                .key("sandbox-apply-commit-field")
                .w_full()
                .min_w(0.0)
                .gap(4.0)
                .child(
                    text("Commit message (optional)")
                        .font(k.ty.small_medium)
                        .color(t.muted),
                )
                .child(
                    el().key("sandbox-apply-commit-slot")
                        .w_full()
                        .min_w(0.0)
                        .child(commit_input),
                ),
        );

    if let Some(err) = s.sandbox_ui.apply_error.as_deref() {
        form = form.child(render_error_box(
            "sandbox-apply-error".into(),
            err,
            k,
            t,
        ));
    }

    let apply_label = if s.sandbox_ui.applying {
        "Applying…"
    } else {
        "Apply to new branch"
    };
    form = form.child(
        row()
            .key("sandbox-apply-actions")
            .w_full()
            .min_w(0.0)
            .gap(8.0)
            .flex_wrap()
            .items_center()
            .child(primary_action_btn(
                "sandbox-apply-btn",
                apply_label,
                s.sandbox_ui.applying || s.sandbox_ui.diff_loading,
                k,
                t,
                arm_apply_confirm,
            )),
    );

    if s.sandbox_ui.apply_confirm {
        form = form.child(render_apply_confirm_box(diff, s, k, t));
    }

    form
}

/// Renders the Sandbox diff & Apply view inside the `ActiveModal::Sandbox` dialog.
pub(super) fn render_sandbox_diff_modal(sandbox_id: &str, s: &DesktopState, k: &Kit) -> El {
    let t = k.ext::<PocketTokens>();
    let sid_refresh = sandbox_id.to_string();

    let header_actions = row()
        .key("sandbox-diff-header-actions")
        .gap(6.0)
        .items_center()
        .child(compact_icon_btn_disabled(
            "sandbox-diff-refresh-btn",
            &icons::RELOAD,
            12.5,
            "Refresh",
            s.sandbox_ui.diff_loading,
            k,
            &t,
            move |st: &mut DesktopState| {
                request_reload_diff(st, sid_refresh.clone());
            },
        ))
        .child(compact_icon_btn(
            "sandbox-diff-back-btn",
            &icons::BACK,
            12.5,
            "Back",
            k,
            &t,
            |st: &mut DesktopState| {
                st.sandbox_ui.close_diff();
            },
        ));

    let title = format!("Review changes · {sandbox_id}");
    let subtitle = if s.sandbox_ui.diff_loading {
        "Inspecting diff inside sandbox…".to_string()
    } else if let Some(diff) = s.sandbox_ui.diff_data.as_deref() {
        if diff.files.is_empty() {
            "No changes in /workspace".to_string()
        } else {
            format!(
                "{} file(s) changed (+{} / -{})",
                diff.files.len(),
                diff.total_added,
                diff.total_removed
            )
        }
    } else if s.sandbox_ui.diff_error.is_some() {
        "Could not inspect sandbox diff".to_string()
    } else {
        "Read-only patch review".to_string()
    };

    let header = modal_header(
        "sandbox-diff",
        &SANDBOX_ICON,
        &title,
        Some(&subtitle),
        Some(header_actions),
        k,
        &t,
    );

    let mut body_inner = col()
        .key("sandbox-diff-body-inner")
        .w_full()
        .min_w(0.0)
        .padding(14.0)
        .gap(12.0);

    if s.sandbox_ui.diff_loading {
        body_inner = body_inner.child(
            col()
                .key("sandbox-diff-loading")
                .w_full()
                .min_w(0.0)
                .padding(16.0)
                .radius(t.r_card)
                .fill(t.card)
                .border(1.0, t.hair)
                .child(
                    text("Inspecting diff inside sandbox…")
                        .font(k.ty.small)
                        .color(t.muted)
                        .flow(),
                ),
        );
    }

    if let Some(err) = s.sandbox_ui.diff_error.as_deref() {
        let sid_retry = sandbox_id.to_string();
        body_inner = body_inner
            .child(render_error_box("sandbox-diff-error".into(), err, k, &t))
            .child(
                row()
                    .key("sandbox-diff-error-actions")
                    .w_full()
                    .min_w(0.0)
                    .justify_end()
                    .child(compact_icon_btn(
                        "sandbox-diff-try-again",
                        &icons::RELOAD,
                        12.5,
                        "Try again",
                        k,
                        &t,
                        move |st: &mut DesktopState| {
                            request_reload_diff(st, sid_retry.clone());
                        },
                    )),
            );
    }

    if let Some(applied) = s.sandbox_ui.applied.as_ref() {
        let msg = format!(
            "Created branch {} ({}) with {} file(s). Your live working tree was not modified.",
            applied.branch,
            short_commit(&applied.commit),
            applied.files_changed
        );
        body_inner = body_inner.child(
            row()
                .key("sandbox-diff-applied")
                .w_full()
                .min_w(0.0)
                .padding(10.0)
                .gap(8.0)
                .items_center()
                .radius(8.0)
                .fill(t.ok_soft)
                .border(1.0, t.ok.alpha(0.45))
                .child(icons::svg(&icons::CHECK, 14.0, t.ok).a11y_hidden())
                .child(text(msg).font(k.ty.small).color(t.text).flow()),
        );
    }

    if !s.sandbox_ui.diff_loading
        && let Some(diff) = s.sandbox_ui.diff_data.as_deref()
    {
        if !diff.blocked.is_empty() {
            body_inner = body_inner.child(render_blocked_banner(&diff.blocked, k, &t));
        }
        if !diff.risky_files.is_empty() {
            body_inner = body_inner.child(render_risky_banner(diff, k, &t));
        }

        if diff.files.is_empty() {
            if diff.blocked.is_empty() {
                body_inner = body_inner.child(
                    col()
                        .key("sandbox-diff-empty")
                        .w_full()
                        .min_w(0.0)
                        .padding(14.0)
                        .radius(t.r_card)
                        .fill(t.card)
                        .border(1.0, t.hair)
                        .child(
                            text("No changes in /workspace.")
                                .font(k.ty.small)
                                .color(t.muted)
                                .flow(),
                        ),
                );
            }
        } else {
            body_inner = body_inner
                .child(render_files_summary_card(diff, s, k, &t))
                .child(render_diff_viewer(diff, s, k, &t));
            if diff.ok {
                body_inner = body_inner.child(render_apply_section(diff, s, k, &t));
            }
        }
    }

    col()
        .key("sandbox-diff-modal-card")
        .w_full()
        .min_w(0.0)
        .min_h(0.0)
        .child(header)
        .child(
            col()
                .key("sandbox-diff-scroll")
                .w_full()
                .min_w(0.0)
                .h(540.0)
                .shrink()
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(body_inner)
                .pocket_scroll_bar(k),
        )
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use pp_protocol::types::{
        ExtensionUiModuleInfo, GondolinApplyResponse, GondolinDiff, GondolinHostCheck,
        GondolinPatchFile, GondolinRiskyFile, GondolinSandbox, GondolinSandboxSource,
        GondolinStatus,
    };
    use pp_state::ActiveModal;
    use rune::{Env, Key, KeyEvent, Mods, Runtime};
    use tokio::sync::mpsc;

    use crate::app_state::DesktopState;
    use crate::text_flow::check::{assert_no_horizontal_overflow, rect_of};
    use crate::worker::{BackendCommand, BackendEvent};

    const VIEW: (f32, f32) = (1280.0, 800.0);

    fn run(st: DesktopState, size: (f32, f32)) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(st, crate::ui::render_root, size, Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.25);
        }
        rt
    }

    fn settle(rt: &mut Runtime<DesktopState>, from: f64) {
        for step in 1..=4 {
            rt.frame(from + step as f64 * 0.25);
        }
    }

    fn scroll_into_view(
        rt: &mut Runtime<DesktopState>,
        scroller_key: &str,
        target_key: &str,
        clock: &mut f64,
    ) {
        for _ in 0..20 {
            let scroller = rect_of(rt, scroller_key);
            let target = rect_of(rt, target_key);
            if target[1] + target[3] <= scroller[1] + scroller[3] - 4.0
                && target[1] >= scroller[1] + 4.0
            {
                return;
            }
            let delta = if target[1] + target[3] > scroller[1] + scroller[3] - 4.0 {
                -((target[1] + target[3]) - (scroller[1] + scroller[3] - 32.0)).max(120.0)
            } else {
                (scroller[1] + 32.0 - target[1]).max(120.0)
            };
            rt.wheel(scroller[0] + 8.0, scroller[1] + 8.0, delta);
            *clock += 0.1;
            settle(rt, *clock);
            *clock += 1.25;
        }
        panic!("scroll_into_view({scroller_key}, {target_key}) failed");
    }

    fn click_key(rt: &mut Runtime<DesktopState>, key: &str, clock: &mut f64) {
        let _ = rect_of(rt, key);
        rt.click(key);
        *clock += 0.1;
        rt.frame(*clock);
        settle(rt, *clock);
        *clock += 1.25;
    }

    fn all_texts(rt: &Runtime<DesktopState>) -> Vec<String> {
        rt.elements()
            .into_iter()
            .filter(|e| !e.exiting)
            .filter_map(|e| e.text)
            .collect()
    }

    fn has_key(rt: &Runtime<DesktopState>, key: &str) -> bool {
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.key.as_deref() == Some(key))
    }

    fn sample_status() -> GondolinStatus {
        GondolinStatus {
            installed: true,
            check: GondolinHostCheck {
                ok: true,
                ..Default::default()
            },
            sandboxes: vec![GondolinSandbox {
                id: "sb-alpha".into(),
                cwd: "gondolin://sb-alpha/workspace".into(),
                name: "Alpha experiment".into(),
                source: GondolinSandboxSource {
                    kind: "repo".into(),
                    source_path: Some("/src/my-app".into()),
                    ..Default::default()
                },
                network_mode: "allowlist".into(),
                state: "running".into(),
                ..Default::default()
            }],
            sandbox_by_conversation: HashMap::new(),
            conversation_by_sandbox: HashMap::new(),
            cwd_by_conversation: HashMap::new(),
            ..Default::default()
        }
    }

    fn sample_diff() -> GondolinDiff {
        GondolinDiff {
            ok: true,
            patch: concat!(
                "diff --git a/src/app.ts b/src/app.ts\n",
                "index 1111111..2222222 100644\n",
                "--- a/src/app.ts\n",
                "+++ b/src/app.ts\n",
                "@@ -1,2 +1,3 @@\n",
                " export const version = 1;\n",
                "-export const mode = \"old\";\n",
                "+export const mode = \"sandboxed\";\n",
                "+export const ready = true;\n",
                "diff --git a/package.json b/package.json\n",
                "index 3333333..4444444 100644\n",
                "--- a/package.json\n",
                "+++ b/package.json\n",
                "@@ -1,2 +1,3 @@\n",
                " {\n",
                "+  \"scripts\": { \"postinstall\": \"echo hi\" },\n",
                "   \"name\": \"demo\"\n",
                " }\n",
            )
            .to_string(),
            patch_hash: "a".repeat(64),
            files: vec![
                GondolinPatchFile {
                    path: "src/app.ts".into(),
                    old_path: None,
                    added: 2,
                    removed: 1,
                    status: "modified".into(),
                },
                GondolinPatchFile {
                    path: "package.json".into(),
                    old_path: None,
                    added: 1,
                    removed: 0,
                    status: "modified".into(),
                },
            ],
            blocked: Vec::new(),
            risky_files: vec![GondolinRiskyFile {
                path: "package.json".into(),
                reason: "Defines npm lifecycle scripts".into(),
            }],
            total_added: 3,
            total_removed: 1,
            source_repo: Some("/src/my-app".into()),
        }
    }

    fn make_state(role: &str) -> (DesktopState, mpsc::UnboundedReceiver<BackendCommand>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, false);
        st.app.user.role = role.into();
        st.app.server_meta.ui.push(ExtensionUiModuleInfo {
            module: "gondolin".into(),
            title: "Sandbox (Gondolin)".into(),
            url: "/x/gondolin/1/index.js".into(),
            tools: Vec::new(),
        });
        st.sandbox_ui.data = Some(sample_status());
        st.sandbox_ui.init_form_defaults(st.app.active_session);
        st.app.active_modal = Some(ActiveModal::Sandbox);
        (st, rx)
    }

    #[test]
    fn b333b_p231_diff_renders_files() {
        let (st, mut rx) = make_state("owner");
        let mut rt = run(st, VIEW);
        while rx.try_recv().is_ok() {}
        let mut clock = 2.0;

        // Click the Diff button on sb-alpha in the Sandbox list.
        scroll_into_view(&mut rt, "sandbox-scroll", "sandbox-diff-sb-alpha", &mut clock);
        click_key(&mut rt, "sandbox-diff-sb-alpha", &mut clock);

        assert_eq!(rt.state.sandbox_ui.review_id.as_deref(), Some("sb-alpha"));
        assert!(rt.state.sandbox_ui.diff_loading);

        let mut sent_load_diff = false;
        while let Ok(cmd) = rx.try_recv() {
            if matches!(cmd, BackendCommand::LoadSandboxDiff { ref id } if id == "sb-alpha") {
                sent_load_diff = true;
            }
        }
        assert!(sent_load_diff, "clicking Diff must dispatch LoadSandboxDiff");

        // Deliver the multi-file unified diff from the backend.
        rt.update(|s, _| {
            s.apply_backend_event(BackendEvent::SandboxDiffLoaded {
                id: "sb-alpha".into(),
                diff: Box::new(sample_diff()),
            });
        });
        clock += 0.1;
        settle(&mut rt, clock);
        clock += 1.25;

        assert_eq!(
            rt.state.sandbox_ui.diff_state.files().len(),
            2,
            "DiffState must parse both changed files from the unified patch"
        );
        let _ = rect_of(&rt, "sandbox-diff-summary-card");
        let _ = rect_of(&rt, "sandbox-diff-file-0");
        let _ = rect_of(&rt, "sandbox-diff-file-1");
        let _ = rect_of(&rt, "sandbox-diff-host");
        let _ = rect_of(&rt, "sandbox-diff-view");
        let _ = rect_of(&rt, "sandbox-diff-risky");

        let joined = all_texts(&rt).join("\n");
        assert!(
            joined.contains("2 file(s) changed (+3 / -1)"),
            "missing summary counts:\n{joined}"
        );
        assert!(joined.contains("src/app.ts"), "missing src/app.ts:\n{joined}");
        assert!(joined.contains("package.json"), "missing package.json:\n{joined}");
        assert!(
            joined.contains("Defines npm lifecycle scripts"),
            "missing risky file warning:\n{joined}"
        );
        assert!(
            joined.contains("sandboxed"),
            "read-only DiffView must render parsed patch hunk lines:\n{joined}"
        );
        assert_no_horizontal_overflow(&rt, "sandbox", "Sandbox diff view with 2 files");

        // Switching to Split mode and toggling Wrap updates DiffState cleanly without overflow.
        click_key(&mut rt, "sandbox-diff-mode-split", &mut clock);
        assert!(rt.state.sandbox_ui.diff_split);
        click_key(&mut rt, "sandbox-diff-wrap-toggle", &mut clock);
        assert!(rt.state.sandbox_ui.diff_wrap);
        assert_no_horizontal_overflow(&rt, "sandbox", "Sandbox diff view in Split+Wrap mode");

        // Toggling Back returns to the Sandbox list.
        click_key(&mut rt, "sandbox-diff-back-btn", &mut clock);
        assert_eq!(rt.state.sandbox_ui.review_id, None);
        assert!(has_key(&rt, "sandbox-scroll"));
        assert!(!has_key(&rt, "sandbox-diff-scroll"));
    }

    #[inline(never)]
    fn assert_non_owner_cannot_apply(role: &str) {
        let (mut st, mut rx) = make_state(role);
        st.sandbox_ui.open_diff("sb-alpha".into());
        st.sandbox_ui.apply_diff_loaded("sb-alpha", sample_diff());
        let mut rt = run(st, VIEW);
        while rx.try_recv().is_ok() {}

        assert!(
            !has_key(&rt, "sandbox-apply-section"),
            "non-owner ({role}) must not see Apply form"
        );
        assert!(
            !has_key(&rt, "sandbox-apply-btn"),
            "non-owner ({role}) must not see Apply button"
        );
        assert!(
            has_key(&rt, "sandbox-apply-owner-only"),
            "non-owner ({role}) must see owner-only note"
        );

        // Even a direct programmatic call refuses to arm or dispatch Apply for non-owners.
        rt.update(|s, _| {
            super::arm_apply_confirm(s);
            s.sandbox_ui.apply_confirm = true;
            super::confirm_apply_sandbox(s);
        });
        assert!(
            rx.try_recv().is_err(),
            "non-owner ({role}) must never send BackendCommand::ApplySandbox"
        );
    }

    #[inline(never)]
    fn assert_owner_apply_asks_first_and_shows_errors() {
        let (mut st, mut rx) = make_state("owner");
        st.sandbox_ui.open_diff("sb-alpha".into());
        st.sandbox_ui.apply_diff_loaded("sb-alpha", sample_diff());
        let mut rt = run(st, VIEW);
        while rx.try_recv().is_ok() {}
        let mut clock = 2.0;

        assert_eq!(rt.state.sandbox_ui.apply_repo_edit.text, "/src/my-app");
        assert_eq!(rt.state.sandbox_ui.apply_branch_edit.text, "sandbox/sb-alpha");

        // Pressing Apply opens confirmation summarizing what changes and does NOT apply yet.
        scroll_into_view(&mut rt, "sandbox-diff-scroll", "sandbox-apply-btn", &mut clock);
        click_key(&mut rt, "sandbox-apply-btn", &mut clock);

        assert!(rt.state.sandbox_ui.apply_confirm);
        assert!(
            rx.try_recv().is_err(),
            "pressing Apply must ask for confirmation first"
        );

        scroll_into_view(
            &mut rt,
            "sandbox-diff-scroll",
            "sandbox-apply-confirm-box",
            &mut clock,
        );
        let joined = all_texts(&rt).join("\n");
        assert!(
            joined.contains("Create branch sandbox/sb-alpha in /src/my-app with 2 changed file(s) (+3 / -1)."),
            "confirm box must state branch, repo, and file summary:\n{joined}"
        );
        assert!(
            joined.contains("src/app.ts"),
            "confirm box must list changed files:\n{joined}"
        );
        assert!(
            joined.contains("your active working tree will not be modified"),
            "confirm box must state active tree safety:\n{joined}"
        );
        assert_no_horizontal_overflow(&rt, "sandbox", "Sandbox apply confirm box");

        // Cancel dismisses confirmation without applying.
        scroll_into_view(
            &mut rt,
            "sandbox-diff-scroll",
            "sandbox-apply-confirm-cancel",
            &mut clock,
        );
        click_key(&mut rt, "sandbox-apply-confirm-cancel", &mut clock);
        assert!(!rt.state.sandbox_ui.apply_confirm);
        assert!(rx.try_recv().is_err());

        // Press Apply again, then Confirm apply -> sends ApplySandbox with patchHash.
        scroll_into_view(&mut rt, "sandbox-diff-scroll", "sandbox-apply-btn", &mut clock);
        click_key(&mut rt, "sandbox-apply-btn", &mut clock);
        scroll_into_view(
            &mut rt,
            "sandbox-diff-scroll",
            "sandbox-apply-confirm-go",
            &mut clock,
        );
        click_key(&mut rt, "sandbox-apply-confirm-go", &mut clock);

        assert!(rt.state.sandbox_ui.applying);
        assert!(!rt.state.sandbox_ui.apply_confirm);
        let mut sent_apply = false;
        while let Ok(cmd) = rx.try_recv() {
            if let BackendCommand::ApplySandbox { id, request } = cmd
                && id == "sb-alpha"
                && request.repo_path.as_deref() == Some("/src/my-app")
                && request.branch_name.as_deref() == Some("sandbox/sb-alpha")
                && request.patch_hash == "a".repeat(64)
            {
                sent_apply = true;
            }
        }
        assert!(sent_apply, "confirming apply must send BackendCommand::ApplySandbox");

        // Readable apply error displays inline.
        rt.update(|s, _| {
            s.apply_backend_event(BackendEvent::SandboxApplyFailed {
                id: "sb-alpha".into(),
                error: "Branch sandbox/sb-alpha already exists.".into(),
            });
        });
        clock += 0.1;
        settle(&mut rt, clock);
        clock += 1.25;
        assert!(!rt.state.sandbox_ui.applying);
        let err_texts = all_texts(&rt).join("\n");
        assert!(
            err_texts.contains("Branch sandbox/sb-alpha already exists."),
            "missing readable apply error:\n{err_texts}"
        );

        // Successful apply renders confirmation banner with branch and short commit.
        rt.update(|s, _| {
            s.apply_backend_event(BackendEvent::SandboxApplied {
                id: "sb-alpha".into(),
                result: GondolinApplyResponse {
                    branch: "sandbox/sb-alpha".into(),
                    commit: "deadbeef12345678".into(),
                    files_changed: 2,
                },
            });
        });
        clock += 0.1;
        settle(&mut rt, clock);
        let ok_texts = all_texts(&rt).join("\n");
        assert!(
            ok_texts.contains("Created branch sandbox/sb-alpha (deadbeef) with 2 file(s)."),
            "missing applied success banner:\n{ok_texts}"
        );

        // Keyboard Tab reaches T-46 header buttons in the diff view.
        let mut reached_back = false;
        for _ in 0..20 {
            rt.key(KeyEvent {
                key: Key::Tab,
                mods: Mods::NONE,
            });
            clock += 0.05;
            rt.frame(clock);
            if rt.presented_focus_key() == Some("sandbox-diff-back-btn") {
                reached_back = true;
                break;
            }
        }
        assert!(
            reached_back,
            "Tab inside Sandbox diff view must reach sandbox-diff-back-btn; focus = {:?}",
            rt.presented_focus_key()
        );
    }

    #[test]
    fn b333b_p231_apply_only_for_owner_and_asks_first() {
        assert_non_owner_cannot_apply("editor");
        assert_non_owner_cannot_apply("viewer");
        assert_owner_apply_asks_first_and_shows_errors();
    }

    #[test]
    fn b333b_p231_diff_blocked_error_and_long_text_overflow() {
        let long = "VeryLongUnbreakableSandboxDiffPathSegmentWithoutSpaces_0123456789_abcdefghij";
        let (mut st, _rx) = make_state("owner");
        st.sandbox_ui.open_diff("sb-alpha".into());
        let mut diff = sample_diff();
        diff.ok = false;
        diff.blocked = vec![format!("Refused symlink path {long}")];
        diff.risky_files = vec![GondolinRiskyFile {
            path: format!("nested/{long}/package.json"),
            reason: format!("High risk script {long}"),
        }];
        diff.files = vec![GondolinPatchFile {
            path: format!("nested/{long}/index.ts"),
            old_path: Some(format!("old/{long}/index.ts")),
            added: 12,
            removed: 4,
            status: "renamed".into(),
        }];
        st.sandbox_ui.apply_diff_loaded("sb-alpha", diff);
        let mut rt = run(st, (720.0, 640.0));

        assert!(has_key(&rt, "sandbox-diff-blocked"));
        assert!(
            !has_key(&rt, "sandbox-apply-section"),
            "blocked patch must hide Apply form"
        );
        assert_no_horizontal_overflow(
            &rt,
            "sandbox",
            "Sandbox diff view with blocked banner and long unbreakable paths",
        );

        // A subsequent diff error must clear stale diff data so it cannot be applied.
        rt.update(|s, _| {
            s.apply_backend_event(BackendEvent::SandboxDiffFailed {
                id: "sb-alpha".into(),
                error: format!("Sandbox inspection timed out: {long}"),
            });
        });
        settle(&mut rt, 2.0);
        assert!(rt.state.sandbox_ui.diff_data.is_none());
        assert!(rt.state.sandbox_ui.diff_state.files().is_empty());
        assert!(has_key(&rt, "sandbox-diff-error"));
        assert!(!has_key(&rt, "sandbox-diff-empty"));
        assert_no_horizontal_overflow(
            &rt,
            "sandbox",
            "Sandbox diff error state with long unbreakable error text",
        );
    }
}
