use pp_protocol::types::ProviderRow;
use pp_state::AppAction;
use rune::{El, col, row, text};
use rune_kit::Kit;

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;

use super::super::auth_flow::render_auth_flow_card;
use super::ProvidersSearch;
use super::super::widgets::{
    badge_pill, badge_pill_icon, compact_btn, compact_icon_btn, danger_compact_icon_btn,
    section_card,
};

/// Returns true when the current user has owner permissions (or demo/default role is unset).
pub(super) fn is_owner_role(s: &DesktopState) -> bool {
    s.app.user.role.trim().is_empty() || s.app.user.role.eq_ignore_ascii_case("owner")
}

/// Case-insensitive name and id filter matching `web/sheets/providers.js:537-543`.
pub(super) fn provider_matches_query(p: &ProviderRow, needle: &str) -> bool {
    needle.is_empty()
        || p.id.to_lowercase().contains(needle)
        || p.name.to_lowercase().contains(needle)
}

/// Returns true when a provider reports an expired/missing sign-in reason.
pub(super) fn provider_needs_sign_in(p: &ProviderRow) -> bool {
    p.needs_sign_in
        .as_deref()
        .is_some_and(|m| !m.trim().is_empty())
}

/// Returns true when a refresh error provider key matches this provider row.
pub(super) fn provider_matches_error_key(p: &ProviderRow, key_lower: &str) -> bool {
    p.id.trim().eq_ignore_ascii_case(key_lower) || p.name.trim().eq_ignore_ascii_case(key_lower)
}

/// Looks up the latest model refresh error for `p`, if any (X-117).
pub(super) fn provider_refresh_error<'a>(s: &'a DesktopState, p: &ProviderRow) -> Option<&'a str> {
    let id_key = p.id.trim().to_ascii_lowercase();
    if let Some(msg) = s.provider_refresh_errors.get(&id_key) {
        return Some(msg.as_str());
    }
    let name_key = p.name.trim().to_ascii_lowercase();
    s.provider_refresh_errors.get(&name_key).map(String::as_str)
}

pub(super) fn append_builtin_providers_section(
    mut scroll_inner: El,
    s: &DesktopState,
    k: &Kit,
    t: &PocketTokens,
    search: ProvidersSearch<'_>,
) -> El {
    let raw_query = search.query.trim();
    let needle = raw_query.to_lowercase();
    let clear_search = search.clear;
    let owner = is_owner_role(s);

    let mut providers_col = col()
        .key("providers-builtin-list")
        .w_full()
        .min_w(0.0)
        .gap(16.0);
    if s.app.providers.is_empty() {
        providers_col = providers_col.child(
            col()
                .key("providers-empty")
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
                        .flow(),
                ),
        );
    } else {
        let mut needs_sign_in_rows: Vec<&ProviderRow> = Vec::new();
        let mut signed_in_rows: Vec<&ProviderRow> = Vec::new();
        let mut not_configured_rows: Vec<&ProviderRow> = Vec::new();

        for p in &s.app.providers {
            if !provider_matches_query(p, &needle) {
                continue;
            }
            if provider_needs_sign_in(p) {
                needs_sign_in_rows.push(p);
            } else if p.configured {
                signed_in_rows.push(p);
            } else {
                not_configured_rows.push(p);
            }
        }

        let sort_rows = |rows: &mut Vec<&ProviderRow>| {
            rows.sort_by(|a, b| {
                a.name
                    .to_lowercase()
                    .cmp(&b.name.to_lowercase())
                    .then_with(|| a.name.cmp(&b.name))
                    .then_with(|| a.id.cmp(&b.id))
            });
        };
        sort_rows(&mut needs_sign_in_rows);
        sort_rows(&mut signed_in_rows);
        sort_rows(&mut not_configured_rows);

        // Web order (`web/sheets/providers.js:552-559`):
        // Needs sign-in -> Signed in -> Not configured (skipping empty groups).
        let mut groups: Vec<(&'static str, &'static str, Vec<&ProviderRow>)> = Vec::new();
        if !needs_sign_in_rows.is_empty() {
            groups.push(("needs-sign-in", "Needs sign-in", needs_sign_in_rows));
        }
        if !signed_in_rows.is_empty() {
            groups.push(("signed-in", "Signed in", signed_in_rows));
        }
        if !not_configured_rows.is_empty() {
            groups.push(("not-configured", "Not configured", not_configured_rows));
        }

        if groups.is_empty() {
            providers_col = providers_col.child(
                col()
                    .key("providers-search-empty")
                    .w_full()
                    .min_w(0.0)
                    .padding(16.0)
                    .gap(8.0)
                    .items_center()
                    .radius(t.r_card)
                    .fill(t.well)
                    .border(1.0, t.hair)
                    .child(
                        text(format!("No providers match \"{raw_query}\"."))
                            .font(k.ty.small_medium)
                            .color(t.muted)
                            .flow(),
                    )
                    .child(compact_btn(
                        "providers-search-empty-clear",
                        "Clear search",
                        k,
                        t,
                        move |st: &mut DesktopState| {
                            clear_search(st);
                        },
                    )),
            );
        } else {
            // Where sign-ins live, said once: beside Signed in, else Not configured, else first
            // group (`web/sheets/providers.js:561-568`).
            let note_slug = groups
                .iter()
                .find(|(slug, _, _)| *slug == "signed-in")
                .or_else(|| groups.iter().find(|(slug, _, _)| *slug == "not-configured"))
                .or_else(|| groups.first())
                .map(|(slug, _, _)| *slug);
            let auth_note = if owner {
                "Shared with Pi · ~/.pi/agent/auth.json"
            } else {
                "Shared with Pi · ~/.pi/agent/auth.json · only the owner can change them"
            };

            for (slug, title, rows) in groups {
                let mut head = row()
                    .key(format!("providers-group-head-{slug}"))
                    .w_full()
                    .min_w(0.0)
                    .gap(8.0)
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .child(
                        row()
                            .key(format!("providers-group-title-{slug}"))
                            .gap(6.0)
                            .items_center()
                            .child(text(title).font(k.ty.ui_medium).color(t.text))
                            .child(badge_pill(
                                &rows.len().to_string(),
                                t.muted,
                                t.well,
                                k,
                                t,
                            )),
                    );

                if note_slug == Some(slug) {
                    head = head.child(
                        text(auth_note)
                            .key("providers-auth-json-note")
                            .font(k.ty.small)
                            .color(t.muted)
                            .flow(),
                    );
                }

                let mut group_col = col()
                    .key(format!("providers-group-{slug}"))
                    .w_full()
                    .min_w(0.0)
                    .gap(10.0)
                    .child(head);

                for p in rows {
                    let mut item = col()
                        .key(format!("prov-item-{}", p.id))
                        .w_full()
                        .min_w(0.0)
                        .gap(4.0)
                        .child(render_provider_row(p, owner, k, t));

                    if let Some(err_msg) = provider_refresh_error(s, p) {
                        item = item.child(
                            row()
                                .key(format!("prov-refresh-err-{}", p.id))
                                .w_full()
                                .min_w(0.0)
                                .px(10.0)
                                .py(6.0)
                                .gap(6.0)
                                .items_center()
                                .radius(t.r_row)
                                .fill(t.warn_soft)
                                .border(1.0, t.warn.alpha(0.35))
                                .child(icons::svg(&icons::ALERT, 13.0, t.warn))
                                .child(
                                    text(err_msg)
                                        .font(k.ty.small)
                                        .color(t.warn)
                                        .flow(),
                                ),
                        );
                    }

                    // A sign-in opens under its provider's row, as on the web.
                    if let Some(flow) = s.app.auth_flow.as_ref().filter(|f| f.provider_id == p.id) {
                        item = item.child(render_auth_flow_card(flow, s, k, t));
                    }

                    group_col = group_col.child(item);
                }

                providers_col = providers_col.child(group_col);
            }
        }
    }

    scroll_inner = scroll_inner.child(
        section_card(
            &icons::KEY,
            "Built-In Providers",
            "Sign in with OAuth or configure an API key per provider.",
            providers_col,
            k,
            t,
        )
        .key("providers-builtin-section"),
    );

    scroll_inner
}

fn render_provider_row(p: &ProviderRow, owner: bool, k: &Kit, t: &PocketTokens) -> El {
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
        .key(format!("prov-meta-{}", p.id))
        .w_full()
        .min_w(0.0)
        .gap(6.0)
        .flex_wrap()
        .items_center()
        .child(
            text(&p.name)
                .key(format!("prov-name-{}", p.id))
                .font(k.ty.ui_medium)
                .color(t.text)
                .truncate()
                .fluid(),
        )
        .child(status_pill.key(format!("prov-status-{}", p.id)));

    if let Some(src) = p.source.as_deref()
        && !src.trim().is_empty()
    {
        top_meta = top_meta.child(
            badge_pill(src, t.muted, t.well, k, t).key(format!("prov-source-{}", p.id)),
        );
    }

    if p.models > 0 {
        top_meta = top_meta.child(
            badge_pill(
                &format!(
                    "{} {}",
                    p.models,
                    if p.models == 1 { "model" } else { "models" }
                ),
                t.muted,
                t.well,
                k,
                t,
            )
            .key(format!("prov-models-{}", p.id)),
        );
    }

    if let Some(msg) = p.needs_sign_in.as_deref()
        && !msg.trim().is_empty()
    {
        top_meta = top_meta.child(
            badge_pill(msg, t.warn, t.warn_soft, k, t).key(format!("prov-needs-signin-{}", p.id)),
        );
    }

    let mut left_col = col()
        .key(format!("prov-info-{}", p.id))
        .grow(1.0)
        .min_w(0.0)
        .gap(3.0)
        .child(top_meta);
    if let Some(about) = p.about.as_deref()
        && !about.trim().is_empty()
    {
        left_col = left_col.child(
            col()
                .key(format!("prov-about-{}", p.id))
                .w_full()
                .min_w(0.0)
                .child(text(about).font(k.ty.small).color(t.muted).flow()),
        );
    }
    if let Some(pi_only) = p.pi_only.as_deref()
        && !pi_only.trim().is_empty()
    {
        left_col = left_col.child(
            col()
                .key(format!("prov-pionly-{}", p.id))
                .w_full()
                .min_w(0.0)
                .child(text(pi_only).font(k.ty.small).color(t.warn).flow()),
        );
    }

    let mut row_el = row()
        .key(format!("prov-row-{}", p.id))
        .w_full()
        .min_w(0.0)
        .min_h(52.0)
        .px(16.0)
        .py(12.0)
        .gap(12.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.well)
        .border(1.0, t.hair)
        .child(left_col);

    if owner {
        let mut actions = row()
            .key(format!("prov-actions-{}", p.id))
            .gap(8.0)
            .items_center();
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

        row_el = row_el.child(actions);
    }

    row_el
}
