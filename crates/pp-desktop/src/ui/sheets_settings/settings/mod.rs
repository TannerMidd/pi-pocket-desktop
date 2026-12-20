mod assistant;
mod auto_compact;
mod classifier;
mod default_model;
mod guard;
mod rate_limit;
mod subagents;
mod worktrees;

#[cfg(test)]
#[path = "tests.rs"]
mod b112d_tests;

use rune::{El, col};
use rune_kit::Kit;

use crate::app_state::DesktopState;
use crate::theme_kit::PocketTokens;
use crate::ui::server_compat::{ServerFeature, server_feature_available};

pub(crate) use self::assistant::render_assistant_pane;
pub(crate) use self::default_model::apply_default_model;

/// Real Auto-Compact & Models pane body for the unified Settings workspace.
pub(crate) fn render_models_pane(s: &DesktopState, k: &Kit, t: &PocketTokens) -> El {
    let mut pane = col()
        .key("settings-models-pane")
        .w_full()
        .min_w(0.0)
        .padding(24.0)
        .gap(20.0)
        .children(auto_compact::render_auto_compact(s, k, t))
        .child(default_model::render_default_model(s, k, t));
    if server_feature_available(s, ServerFeature::ClassifierHub) {
        pane = pane.child(classifier::render_classifier(s, k, t));
    }
    pane = pane.child(subagents::render_subagents(s, k, t));
    pane
}

/// Real Guard & Runtime pane body for the unified Settings workspace.
pub(crate) fn render_runtime_pane(s: &DesktopState, k: &Kit, t: &PocketTokens) -> El {
    col()
        .key("settings-runtime-pane")
        .w_full()
        .min_w(0.0)
        .padding(24.0)
        .gap(20.0)
        .child(guard::render_guard(s, k, t))
        .child(rate_limit::render_rate_limit(s, k, t))
        .children(
            server_feature_available(s, ServerFeature::WorktreePreview)
                .then(|| worktrees::render_worktrees(s, k, t)),
        )
}
