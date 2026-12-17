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

    // Live Interactive Sign-In Card
    if let Some(flow) = &s.app.auth_flow {
        scroll_inner = scroll_inner.child(render_auth_flow_card(flow, s, k, &t));
    }

    scroll_inner = append_builtin_providers_section(scroll_inner, s, k, &t);
    scroll_inner = append_custom_providers_section(scroll_inner, s, k, &t);

    let scroll_body = col()
        .key("providers-modal-scroll")
        .w_full()
        .h(480.0)
        .shrink()
        .min_h(0.0)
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

