#[cfg(test)]
mod b112a_tests;
mod custom;
mod list;

use pp_state::AppAction;
use rune::{El, ScrollSpec, col, row};
use rune_kit::{Kit, ScrollBar};

use crate::app_state::DesktopState;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;

use super::widgets::{modal_shell, modal_header, compact_icon_btn};
use super::auth_flow::render_auth_flow_card;
use self::custom::append_custom_providers_section;
use self::list::append_builtin_providers_section;

// ---------------------------------------------------------------------------
// 3. Providers & Authentication Modal
// ---------------------------------------------------------------------------

pub fn render_providers_modal(s: &DesktopState, k: &Kit) -> El {
    let t = k.ext::<PocketTokens>();
    let configured_count = s.app.providers.iter().filter(|p| p.configured).count();
    let total_count = s.app.providers.len();
    let subtitle = if total_count > 0 {
        format!("{configured_count} of {total_count} providers configured")
    } else {
        "Manage API keys, OAuth sign-in, and custom OpenAI-compatible providers".to_string()
    };

    let header_actions = row()
        .gap(6.0)
        .items_center()
        .child(compact_icon_btn(
            "prov-refresh-models",
            &icons::RELOAD,
            13.0,
            "Refresh models",
            k,
            &t,
            |st: &mut DesktopState| {
                st.dispatch(AppAction::RefreshModels);
            },
        ))
        .child(compact_icon_btn(
            "prov-reload",
            &icons::RELOAD,
            13.0,
            "Reload",
            k,
            &t,
            |st: &mut DesktopState| {
                st.dispatch(AppAction::LoadProviders);
            },
        ));

    let header = modal_header(
        "providers",
        &icons::KEY,
        "Providers & Authentication",
        Some(&subtitle),
        Some(header_actions),
        k,
        &t,
    );

    let mut scroll_inner = col().w_full().min_w(0.0).padding(16.0).gap(14.0);

    // A sign-in whose provider has no row opens above the list (the row shows the others).
    if let Some(flow) = s
        .app
        .auth_flow
        .as_ref()
        .filter(|f| !s.app.providers.iter().any(|p| p.id == f.provider_id))
    {
        scroll_inner = scroll_inner.child(render_auth_flow_card(flow, s, k, &t));
    }

    scroll_inner = append_builtin_providers_section(scroll_inner, s, k, &t);
    scroll_inner = append_custom_providers_section(scroll_inner, s, k, &t);

    let mut scroll_body = col()
        .key("providers-modal-scroll")
        .label("Providers")
        .w_full()
        .h(480.0)
        .shrink()
        .min_h(0.0);
    // L-021: the sheet opens at the top. Without an autofocus target the modal focuses its first
    // text field (the custom provider form at the end of the list) and scrolls down to it. A
    // sign-in question keeps its own autofocus field.
    if s.app.auth_flow.as_ref().is_none_or(|f| f.prompt.is_none()) {
        scroll_body = scroll_body.focusable(true).no_focus_ring().autofocus();
    }
    let scroll_body = scroll_body
        .scroll(ScrollSpec::default())
        .child(scroll_inner)
        .scroll_bar(k);

    let card = col()
        .w_full()
        .min_w(0.0)
        .min_h(0.0)
        .child(header)
        .child(scroll_body);
    modal_shell("providers", 680.0, 620.0, &t, card)
}

