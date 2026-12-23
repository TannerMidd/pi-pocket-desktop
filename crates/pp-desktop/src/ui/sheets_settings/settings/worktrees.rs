use pp_state::AppAction;
use rune::{El, col};
use rune_kit::Kit;
use serde_json::{Value, json};

use crate::app_state::DesktopState;
use crate::theme_kit::PocketTokens;

use super::super::widgets::{
    segment_item, segmented_container, settings_group_heading, settings_hairline_card,
    settings_segment_row, settings_toggle_row,
};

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

    let mut enabled_row = settings_toggle_row(
        "settings-wt-enabled",
        "Enable Git Worktrees",
        "Allow new sessions and forks to run in isolated git worktrees.",
        wt_enabled,
        false,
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
    );
    if s.settings_ws.pending_focus.as_deref() == Some("settings-wt-enabled") {
        enabled_row = enabled_row.autofocus();
    }

    let cleanup_row = settings_toggle_row(
        "settings-wt-cleanup",
        "Cleanup on Complete",
        "Automatically clean up worktrees after a session finishes.",
        wt_cleanup,
        false,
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
    );

    let delay_row = settings_segment_row(
        "settings-wt-delay-row",
        "Cleanup Delay",
        Some("Time to retain completed worktrees before pruning."),
        true,
        delay_seg,
        k,
        t,
    );

    col()
        .key("settings-worktrees-section")
        .w_full()
        .min_w(0.0)
        .gap(10.0)
        .child(settings_group_heading(
            "settings-worktrees-heading",
            "GIT WORKTREES",
            Some("Isolated worktree creation & cleanup"),
            None,
            k,
            t,
        ))
        .child(settings_hairline_card(
            "settings-worktrees-card",
            if s.app.workers_available() {
                vec![enabled_row, cleanup_row, delay_row]
            } else {
                vec![enabled_row]
            },
            t,
        ))
}
