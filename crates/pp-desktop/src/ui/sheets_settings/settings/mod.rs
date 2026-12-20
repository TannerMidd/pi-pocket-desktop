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

use rune::{El, ScrollSpec, col, el, row, text};
use rune_kit::Kit;

use crate::app_state::DesktopState;
use crate::theme_kit::{PocketScrollBar, PocketTokens};
use crate::ui::server_compat::{ServerFeature, server_feature_available};
use crate::ui::{icons, motion};

pub(crate) use self::default_model::apply_default_model;
pub(crate) use self::default_model::set_default_model_picker_open;
use self::default_model::{is_default_model_picker_open, render_default_model_picker};
use super::widgets::{close_modal, modal_header, modal_shell, sheet_button};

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
        .px(28.0)
        .py(24.0)
        .gap(18.0)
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
        .min_w(0.0)
        .shrink()
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(content)
        .pocket_scroll_bar(k);

    let done_btn = sheet_button(
        row()
            .key("settings-studio-done")
            .min_h(38.0)
            .px(16.0)
            .py(8.0)
            .items_center()
            .radius(t.r_control)
            .fill(t.card)
            .border(1.0, t.hair_strong)
            .motion(motion::control())
            .hover_fill(k.c.hover)
            .press_fill(k.c.pressed)
            .child(text("Done").font(k.ty.ui_medium).color(t.text)),
        "Done",
        false,
        k,
        close_modal,
    );

    let footer = row()
        .key("settings-studio-footer")
        .w_full()
        .min_w(0.0)
        .px(28.0)
        .py(16.0)
        .gap(12.0)
        .items_center()
        .justify_between()
        .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
        .child(
            text("Changes save and apply immediately.")
                .font(k.ty.caption())
                .color(t.muted),
        )
        .child(done_btn);

    let card = col()
        .w_full()
        .min_w(0.0)
        .min_h(0.0)
        .child(header)
        .child(scroll_body)
        .child(footer);
    let settings_modal = modal_shell("settings-studio", 860.0, 780.0, &t, card);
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
