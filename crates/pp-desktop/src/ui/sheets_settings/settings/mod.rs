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

use rune::{El, ScrollSpec, col, el};
use rune_kit::Kit;

use crate::app_state::DesktopState;
use crate::theme_kit::{PocketScrollBar, PocketTokens};
use crate::ui::icons;
use crate::ui::server_compat::{ServerFeature, server_feature_available};

pub(crate) use self::default_model::apply_default_model;
pub(crate) use self::default_model::set_default_model_picker_open;
use self::default_model::{is_default_model_picker_open, render_default_model_picker};
use super::widgets::{modal_header, modal_shell};

// ---------------------------------------------------------------------------
// 2. Full Server Settings Modal
// ---------------------------------------------------------------------------

pub fn render_settings_modal(s: &DesktopState, k: &Kit) -> El {
    let t = k.ext::<PocketTokens>();
    let default_picker_open = is_default_model_picker_open();
    let subtitle = s
        .app
        .server_meta
        .pocket_version
        .as_deref()
        .map(|v| format!("Pi Pocket server v{v} · Changes apply immediately"))
        .unwrap_or_else(|| "Server defaults, auto-compact, approvals, and worktrees".to_string());

    let header = modal_header(
        "settings-studio",
        &icons::SLIDERS,
        "Server Settings",
        Some(&subtitle),
        None,
        k,
        &t,
    );

    let content = col()
        .w_full()
        .min_w(0.0)
        .padding(16.0)
        .gap(14.0)
        .children(auto_compact::render_auto_compact(s, k, &t))
        .child(guard::render_guard(s, k, &t))
        .child(rate_limit::render_rate_limit(s, k, &t))
        .children(
            server_feature_available(s, ServerFeature::WorktreePreview)
                .then(|| worktrees::render_worktrees(s, k, &t)),
        )
        .child(default_model::render_default_model(s, k, &t))
        .children(
            server_feature_available(s, ServerFeature::ClassifierHub)
                .then(|| classifier::render_classifier(s, k, &t)),
        )
        .child(subagents::render_subagents(s, k, &t));

    let scroll_body = col()
        .key("settings-modal-scroll")
        .w_full()
        .h(540.0)
        .shrink()
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(content)
        .pocket_scroll_bar(k);

    let card = col()
        .w_full()
        .min_w(0.0)
        .min_h(0.0)
        .child(header)
        .child(scroll_body);
    let settings_modal = modal_shell("settings-studio", 680.0, 640.0, &t, card);
    let mut stack = el()
        .key("settings-studio-stack")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .child(settings_modal);
    if default_picker_open {
        stack = stack.child(render_default_model_picker(s, k, &t));
    }
    crate::ui::motion::layer(stack)
}
