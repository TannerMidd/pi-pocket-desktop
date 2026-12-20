use pp_state::AppAction;
use rune::{El, col, row, text};
use rune_kit::Kit;
use serde_json::{Value, json};

use crate::app_state::DesktopState;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;

use super::super::widgets::{section_card, segment_item, segmented_container, toggle_row};

// --- Section 4: Git Worktrees ---

pub(super) fn render_worktrees(s: &DesktopState, k: &Kit, t: &PocketTokens) -> El {
    let wt_enabled = s.app.server_meta.worktrees_enabled;
    let wt_cleanup = s.app.server_meta.worktree_cleanup_on_complete;
    let wt_delay = s.app.server_meta.worktree_cleanup_delay_hours;

    let mut delay_seg = segmented_container(t);
    for &(label, hours) in &[
        ("1h", 1_u32),
        ("2h", 2),
        ("4h", 4),
        ("12h", 12),
        ("24h", 24),
    ] {
        let active = wt_delay == hours;
        delay_seg = delay_seg.child(segment_item(
            format!("settings-wt-delay-{hours}"),
            label,
            active,
            k,
            t,
            move |st: &mut DesktopState| {
                st.app.server_meta.worktree_cleanup_delay_hours = hours;
                st.dispatch(AppAction::UpdateServerSetting {
                    key: "worktreeCleanupDelayHours".to_string(),
                    value: json!(hours),
                });
            },
        ));
    }

    let wt_body = col()
        .w_full()
        .min_w(0.0)
        .gap(12.0)
        .child(toggle_row(
            "settings-wt-enabled",
            "Enable Git Worktrees",
            "Allow new sessions and forks to run in isolated git worktrees.",
            wt_enabled,
            k,
            t,
            |st: &mut DesktopState| {
                let next = !st.app.server_meta.worktrees_enabled;
                st.app.server_meta.worktrees_enabled = next;
                st.dispatch(AppAction::UpdateServerSetting {
                    key: "worktreesEnabled".to_string(),
                    value: Value::Bool(next),
                });
            },
        ))
        .child(toggle_row(
            "settings-wt-cleanup",
            "Cleanup on Complete",
            "Automatically clean up worktrees after a session finishes.",
            wt_cleanup,
            k,
            t,
            |st: &mut DesktopState| {
                let next = !st.app.server_meta.worktree_cleanup_on_complete;
                st.app.server_meta.worktree_cleanup_on_complete = next;
                st.dispatch(AppAction::UpdateServerSetting {
                    key: "worktreeCleanupOnComplete".to_string(),
                    value: Value::Bool(next),
                });
            },
        ))
        .child(
            row()
                .w_full()
                .min_h(42.0)
                .items_center()
                .justify_between()
                .gap(12.0)
                .flex_wrap()
                .child(
                    col()
                        .min_w(0.0)
                        .gap(3.0)
                        .child(text("Cleanup Delay").font(k.ty.ui_medium).color(t.text))
                        .child(
                            text("Time to retain completed worktrees before pruning.")
                                .font(k.ty.caption())
                                .color(t.muted),
                        ),
                )
                .child(delay_seg),
        );

    section_card(
        &icons::BRANCH,
        "Git Worktrees",
        "Manage isolated git worktree creation and automatic cleanup.",
        wt_body,
        k,
        t,
    )
}
