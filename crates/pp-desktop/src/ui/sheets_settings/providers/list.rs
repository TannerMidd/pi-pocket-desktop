use pp_protocol::types::ProviderRow;
use pp_state::AppAction;
use rune::{El, col, row, text};
use rune_kit::Kit;

use crate::app_state::DesktopState;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;

use super::super::auth_flow::render_auth_flow_card;
use super::super::widgets::{section_card, badge_pill, badge_pill_icon, compact_icon_btn, danger_compact_icon_btn};

pub(super) fn append_builtin_providers_section(
    mut scroll_inner: El,
    s: &DesktopState,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    // Built-in Providers List
    let mut providers_col = col().w_full().min_w(0.0).gap(8.0);
    if s.app.providers.is_empty() {
        providers_col = providers_col.child(
            col()
                .w_full()
                .min_w(0.0)
                .padding(16.0)
                .items_center()
                .radius(t.r_card)
                .fill(t.card)
                .border(1.0, t.hair)
                .child(
                    text("No providers reported yet. Click Reload to fetch provider status.")
                        .font(k.ty.small)
                        .color(t.muted)
                        .wrap(),
                ),
        );
    } else {
        for p in &s.app.providers {
            providers_col = providers_col.child(render_provider_row(p, k, t));
            // A sign-in opens under its provider's row, as on the web.
            if let Some(flow) = s.app.auth_flow.as_ref().filter(|f| f.provider_id == p.id) {
                providers_col = providers_col.child(render_auth_flow_card(flow, s, k, t));
            }
        }
    }

    scroll_inner = scroll_inner.child(section_card(
        &icons::KEY,
        "Built-In Providers",
        "Sign in with OAuth or configure an API key per provider.",
        providers_col,
        k,
        t,
    ));

    scroll_inner
}

fn render_provider_row(p: &ProviderRow, k: &Kit, t: &PocketTokens) -> El {
    let status_label = if p.configured {
        p.label
            .as_deref()
            .filter(|l| !l.trim().is_empty())
            .unwrap_or("Configured")
    } else {
        "Not configured"
    };

    let status_pill = if p.configured {
        badge_pill_icon(&icons::CHECK, 12.5, status_label, t.ok, t.ok_soft, k, t)
    } else {
        badge_pill(status_label, t.faint, t.well, k, t)
    };

    let mut top_meta = row()
        .w_full()
        .gap(6.0)
        .flex_wrap()
        .items_center()
        .child(text(&p.name).font(k.ty.ui_medium).color(t.text).truncate())
        .child(status_pill);

    if let Some(src) = p.source.as_deref()
        && !src.trim().is_empty()
    {
        top_meta = top_meta.child(badge_pill(src, t.muted, t.well, k, t));
    }

    if p.models > 0 {
        top_meta = top_meta.child(badge_pill(
            &format!(
                "{} {}",
                p.models,
                if p.models == 1 { "model" } else { "models" }
            ),
            t.muted,
            t.well,
            k,
            t,
        ));
    }

    if let Some(msg) = p.needs_sign_in.as_deref()
        && !msg.trim().is_empty()
    {
        top_meta = top_meta.child(badge_pill(msg, t.warn, t.warn_soft, k, t));
    }

    let mut left_col = col().grow(1.0).min_w(0.0).gap(3.0).child(top_meta);
    if let Some(about) = p.about.as_deref()
        && !about.trim().is_empty()
    {
        left_col = left_col.child(
            col()
                .w_full()
                .min_w(0.0)
                .child(text(about).font(k.ty.small).color(t.muted).wrap()),
        );
    }

    let mut actions = row().gap(6.0).items_center();
    if p.api_key || p.oauth.is_none() {
        let pid = p.id.clone();
        actions = actions.child(compact_icon_btn(
            format!("prov-apikey-{}", p.id),
            &icons::KEY,
            13.0,
            "API Key",
            k,
            t,
            move |st: &mut DesktopState| {
                st.auth_prompt_edit.clear();
                st.app.note_auth_login(&pid, "api_key");
                st.dispatch(AppAction::ProviderLogin {
                    provider_id: pid.clone(),
                    login_type: "api_key".to_string(),
                });
            },
        ));
    }

    if p.oauth.is_some() {
        let pid = p.id.clone();
        actions = actions.child(compact_icon_btn(
            format!("prov-oauth-{}", p.id),
            &icons::ARROW_UP_RIGHT,
            13.0,
            "OAuth",
            k,
            t,
            move |st: &mut DesktopState| {
                st.auth_prompt_edit.clear();
                st.app.note_auth_login(&pid, "oauth");
                st.dispatch(AppAction::ProviderLogin {
                    provider_id: pid.clone(),
                    login_type: "oauth".to_string(),
                });
            },
        ));
    }

    if p.configured {
        let pid = p.id.clone();
        actions = actions.child(danger_compact_icon_btn(
            format!("prov-logout-{}", p.id),
            &icons::TRASH,
            13.0,
            "Sign out",
            k,
            t,
            move |st: &mut DesktopState| {
                st.dispatch(AppAction::ProviderLogout(pid.clone()));
            },
        ));
    }

    row()
        .key(format!("prov-row-{}", p.id))
        .w_full()
        .px(10.0)
        .py(9.0)
        .gap(10.0)
        .items_center()
        .radius(t.r_row)
        .fill(t.well)
        .border(1.0, t.hair)
        .child(left_col)
        .child(actions)
}

