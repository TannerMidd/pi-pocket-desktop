#[cfg(test)]
mod b112a_tests;
#[cfg(test)]
mod t40_tests;
mod custom;
mod list;

use std::collections::HashSet;

use pp_protocol::types::ModelRefreshResult;
use pp_state::AppAction;
use rune::{Cursor, El, ScrollSpec, col, el, row, text};
use rune_kit::{Kit, ScrollBar, TextInput};

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;

pub use self::custom::CustomProviderFormState;
use self::custom::append_custom_providers_section;
use self::list::{
    append_builtin_providers_section, is_owner_role, provider_matches_error_key,
    provider_matches_query,
};
use super::auth_flow::render_auth_flow_card;
use super::widgets::{
    badge_pill, compact_btn, compact_icon_btn, compact_icon_btn_disabled, modal_header, modal_shell,
    section_card, segment_item, segmented_container,
};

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
        .child(compact_icon_btn_disabled(
            "prov-refresh-models",
            &icons::RELOAD,
            13.0,
            if s.provider_refresh_loading {
                "Refreshing…"
            } else {
                "Refresh models"
            },
            s.provider_refresh_loading,
            k,
            &t,
            |st: &mut DesktopState| {
                st.provider_refresh_loading = true;
                st.provider_refresh_error = None;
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

    let mut search_bar = row()
        .key("providers-search-bar")
        .w_full()
        .min_w(0.0)
        .px(16.0)
        .py(10.0)
        .gap(8.0)
        .items_center()
        .fill(t.card)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(
            el().key("providers-search-wrap")
                .grow(1.0)
                .min_w(0.0)
                .child(
                    TextInput::new(&s.providers_search_edit)
                        .placeholder("Search providers")
                        .leading_icon(k.glyph.search)
                        .width(None)
                        .on_edit(|st: &mut DesktopState| &mut st.providers_search_edit)
                        .build(k),
                ),
        );
    if !s.providers_search_edit.text.is_empty() {
        search_bar = search_bar.child(compact_btn(
            "providers-search-clear",
            "Clear",
            k,
            &t,
            |st: &mut DesktopState| {
                st.providers_search_edit.clear();
            },
        ));
    }

    let mut scroll_inner = col()
        .key("providers-scroll-inner")
        .w_full()
        .min_w(0.0)
        .padding(16.0)
        .gap(14.0);

    // Refresh models status strip (`web/model-refresh.js:72-87`, X-117).
    if let Some(status) = render_refresh_status(s, k, &t) {
        scroll_inner = scroll_inner.child(status);
    }

    // A sign-in whose provider row is not currently shown (unknown or hidden by search) opens above
    // the list (`web/sheets/providers.js:570-571`).
    let needle = s.providers_search_edit.text.trim().to_lowercase();
    if let Some(flow) = s.app.auth_flow.as_ref().filter(|f| {
        !s.app
            .providers
            .iter()
            .any(|p| p.id == f.provider_id && provider_matches_query(p, &needle))
    }) {
        scroll_inner = scroll_inner.child(render_auth_flow_card(flow, s, k, &t));
    }

    scroll_inner = append_builtin_providers_section(scroll_inner, s, k, &t);

    if is_owner_role(s) {
        scroll_inner = append_subagent_models_section(scroll_inner, s, k, &t);
    }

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
        .child(search_bar)
        .child(scroll_body);
    modal_shell("providers", 680.0, 620.0, &t, card)
}

fn format_refresh_summary(result: &ModelRefreshResult) -> String {
    let counts = if result.added == 0 && result.removed == 0 {
        format!("No model changes. {} models available.", result.total)
    } else {
        format!(
            "Models refreshed: {} added, {} removed. {} models available.",
            result.added, result.removed, result.total
        )
    };
    if result.offline {
        format!("Offline: reloaded cached models and configuration. {counts}")
    } else {
        counts
    }
}

fn render_refresh_status(s: &DesktopState, k: &Kit, t: &PocketTokens) -> Option<El> {
    if !s.provider_refresh_loading
        && s.provider_refresh_error.is_none()
        && s.provider_refresh_result.is_none()
    {
        return None;
    }

    let mut body = col()
        .key("providers-refresh-status")
        .w_full()
        .min_w(0.0)
        .px(12.0)
        .py(9.0)
        .gap(4.0)
        .radius(t.r_row)
        .fill(t.card)
        .border(1.0, t.hair);

    if s.provider_refresh_loading {
        body = body.child(
            text("Checking configured providers…")
                .key("providers-refresh-loading")
                .font(k.ty.small)
                .color(t.muted)
                .flow(),
        );
    }

    if let Some(err) = s.provider_refresh_error.as_deref() {
        body = body.child(
            text(format!("Could not refresh models: {err}"))
                .key("providers-refresh-error")
                .font(k.ty.small)
                .color(t.warn)
                .flow(),
        );
    }

    if let Some(res) = s.provider_refresh_result.as_ref() {
        body = body.child(
            text(format_refresh_summary(res))
                .key("providers-refresh-summary")
                .font(k.ty.small)
                .color(t.muted)
                .flow(),
        );

        // Per-provider errors whose provider matches a visible row render directly under that row
        // (`providers/list.rs`). Render any unmatched errors here so no refresh error is lost.
        let needle = s.providers_search_edit.text.trim().to_lowercase();
        for (idx, err) in res.errors.iter().enumerate() {
            let key = err.provider.trim().to_ascii_lowercase();
            let shown_on_row = s
                .app
                .providers
                .iter()
                .any(|p| provider_matches_query(p, &needle) && provider_matches_error_key(p, &key));
            if !shown_on_row {
                body = body.child(
                    text(format!("{}: {}", err.provider, err.message))
                        .key(format!("providers-refresh-unmatched-{idx}"))
                        .font(k.ty.small)
                        .color(t.warn)
                        .flow(),
                );
            }
        }
    }

    Some(body)
}

/// Subagent allowed-model chooser in the Providers sheet (`web/sheets/providers.js:29-204`, X-78).
fn append_subagent_models_section(
    mut scroll_inner: El,
    s: &DesktopState,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    const MAX_VISIBLE_UNFILTERED: usize = 12;
    const SEARCH_THRESHOLD: usize = 8;

    let allowed_set: HashSet<&str> = s
        .app
        .server_meta
        .subagent_models
        .iter()
        .map(String::as_str)
        .collect();

    struct Candidate {
        spec: String,
        display_name: String,
        provider_label: String,
        allowed: bool,
        not_signed_in: bool,
        needs_sign_in: bool,
    }

    let mut candidates: Vec<Candidate> = Vec::new();
    let mut seen_specs: HashSet<String> = HashSet::new();

    for m in &s.app.models {
        let spec = format!("{}/{}", m.provider, m.id);
        if !seen_specs.insert(spec.clone()) {
            continue;
        }
        let provider_label = s
            .app
            .providers
            .iter()
            .find(|p| p.id == m.provider)
            .map(|p| p.name.clone())
            .unwrap_or_else(|| m.provider.clone());
        let display_name = if m.name.trim().is_empty() {
            m.id.clone()
        } else {
            m.name.clone()
        };
        let allowed = allowed_set.contains(spec.as_str());
        candidates.push(Candidate {
            spec,
            display_name,
            provider_label,
            allowed,
            not_signed_in: false,
            needs_sign_in: m.sign_in.unwrap_or(false),
        });
    }

    // Allowed models that are not currently signed in stay listed so they can be seen and removed.
    for spec in &s.app.server_meta.subagent_models {
        if !seen_specs.insert(spec.clone()) {
            continue;
        }
        let (provider_id, model_id) = spec
            .split_once('/')
            .unwrap_or((spec.as_str(), spec.as_str()));
        let provider_label = s
            .app
            .providers
            .iter()
            .find(|p| p.id == provider_id)
            .map(|p| p.name.clone())
            .unwrap_or_else(|| provider_id.to_string());
        candidates.push(Candidate {
            spec: spec.clone(),
            display_name: model_id.to_string(),
            provider_label,
            allowed: true,
            not_signed_in: true,
            needs_sign_in: false,
        });
    }

    let allowed_count = s.app.server_meta.subagent_models.len();
    let summary_text = if allowed_count == 0 {
        "0 for subagents · None allowed (uses session's model)".to_string()
    } else {
        format!("{allowed_count} for subagents")
    };

    let filter = s.providers_subagent_filter;
    let model_needle = s.providers_subagent_search_edit.text.trim().to_lowercase();

    let controls = row()
        .key("prov-subagent-controls")
        .w_full()
        .min_w(0.0)
        .gap(8.0)
        .flex_wrap()
        .items_center()
        .justify_between()
        .child(
            segmented_container(t)
                .child(segment_item(
                    "prov-subagent-filter-all",
                    "All models",
                    filter == 0,
                    k,
                    t,
                    |st: &mut DesktopState| {
                        st.providers_subagent_filter = 0;
                    },
                ))
                .child(segment_item(
                    "prov-subagent-filter-allowed",
                    "Allowed",
                    filter == 1,
                    k,
                    t,
                    |st: &mut DesktopState| {
                        st.providers_subagent_filter = 1;
                    },
                )),
        )
        .child(
            text(summary_text)
                .key("prov-subagent-summary")
                .font(k.ty.small_medium)
                .color(if allowed_count > 0 { t.brand } else { t.muted })
                .flow(),
        );

    let mut body = col()
        .key("providers-subagent-models")
        .w_full()
        .min_w(0.0)
        .gap(8.0)
        .child(controls);

    if candidates.len() > SEARCH_THRESHOLD || !model_needle.is_empty() {
        body = body.child(
            el().key("prov-subagent-search-wrap")
                .w_full()
                .min_w(0.0)
                .child(
                    TextInput::new(&s.providers_subagent_search_edit)
                        .placeholder("Find a model")
                        .leading_icon(k.glyph.search)
                        .width(None)
                        .on_edit(|st: &mut DesktopState| &mut st.providers_subagent_search_edit)
                        .build(k),
                ),
        );
    }

    let filtered: Vec<&Candidate> = candidates
        .iter()
        .filter(|c| {
            let filter_ok = filter == 0 || c.allowed;
            let query_ok = model_needle.is_empty()
                || c.spec.to_lowercase().contains(&model_needle)
                || c.display_name.to_lowercase().contains(&model_needle)
                || c.provider_label.to_lowercase().contains(&model_needle);
            filter_ok && query_ok
        })
        .collect();

    if filtered.is_empty() {
        let empty_msg = if candidates.is_empty() {
            "No models: sign in to a provider first."
        } else if filter == 1 && model_needle.is_empty() {
            "No model is allowed yet: check some in All models."
        } else {
            "No model matches."
        };
        body = body.child(
            text(empty_msg)
                .key("prov-subagent-empty")
                .font(k.ty.small)
                .color(t.muted)
                .flow(),
        );
    } else {
        let limit = if filter == 0 && model_needle.is_empty() {
            MAX_VISIBLE_UNFILTERED
        } else {
            filtered.len()
        };
        let mut list_col = col()
            .key("prov-subagent-list")
            .w_full()
            .min_w(0.0)
            .gap(6.0);

        for c in filtered.iter().take(limit) {
            let spec_toggle = c.spec.clone();
            let next_allowed = !c.allowed;
            let checkbox = el()
                .size(16.0, 16.0)
                .center()
                .radius(4.0)
                .fill(if c.allowed { t.brand_fill } else { t.card })
                .border(
                    1.0,
                    if c.allowed {
                        t.brand_fill
                    } else {
                        t.hair_strong
                    },
                )
                .child(if c.allowed {
                    icons::svg(&icons::CHECK, 11.0, t.brand_fill_ink)
                } else {
                    el()
                });

            let mut title_row = row()
                .key(format!("prov-subagent-title-{}", c.spec))
                .w_full()
                .min_w(0.0)
                .gap(6.0)
                .flex_wrap()
                .items_center()
                .child(
                    text(&c.display_name)
                        .key(format!("prov-subagent-name-{}", c.spec))
                        .font(k.ty.small_medium)
                        .color(t.text)
                        .truncate()
                        .fluid(),
                )
                .child(
                    badge_pill(&c.provider_label, t.muted, t.card, k, t)
                        .key(format!("prov-subagent-prov-{}", c.spec)),
                );

            if c.not_signed_in {
                title_row = title_row.child(
                    badge_pill("not signed in", t.warn, t.warn_soft, k, t)
                        .key(format!("prov-subagent-state-{}", c.spec)),
                );
            } else if c.needs_sign_in {
                title_row = title_row.child(
                    badge_pill("needs sign-in", t.warn, t.warn_soft, k, t)
                        .key(format!("prov-subagent-state-{}", c.spec)),
                );
            }

            list_col = list_col.child(
                row()
                    .key(format!("prov-subagent-model-{}", c.spec))
                    .w_full()
                    .min_w(0.0)
                    .px(10.0)
                    .py(7.0)
                    .gap(8.0)
                    .items_center()
                    .radius(t.r_row)
                    .fill(if c.allowed { t.brand_soft } else { t.well })
                    .border(
                        1.0,
                        if c.allowed {
                            t.brand.alpha(0.4)
                        } else {
                            t.hair
                        },
                    )
                    .hover_fill(if c.allowed { t.brand_soft } else { k.c.hover })
                    .cursor(Cursor::Pointer)
                    .hit()
                    .on_press(move |st: &mut DesktopState| {
                        if next_allowed {
                            if !st
                                .app
                                .server_meta
                                .subagent_models
                                .iter()
                                .any(|m| m == &spec_toggle)
                            {
                                st.app
                                    .server_meta
                                    .subagent_models
                                    .push(spec_toggle.clone());
                            }
                        } else {
                            st.app
                                .server_meta
                                .subagent_models
                                .retain(|m| m != &spec_toggle);
                        }
                        st.dispatch(AppAction::SetSubagentModel {
                            model: spec_toggle.clone(),
                            allowed: next_allowed,
                        });
                    })
                    .child(checkbox)
                    .child(
                        col()
                            .grow(1.0)
                            .min_w(0.0)
                            .gap(2.0)
                            .child(title_row)
                            .child(
                                text(&c.spec)
                                    .font(k.ty.mono)
                                    .color(t.muted)
                                    .truncate()
                                    .fluid(),
                            ),
                    ),
            );
        }

        if filtered.len() > limit {
            list_col = list_col.child(
                text(format!(
                    "Showing {limit} of {} models — filter above to see more.",
                    filtered.len()
                ))
                .key("prov-subagent-more")
                .font(k.ty.small)
                .color(t.muted)
                .flow(),
            );
        }

        body = body.child(list_col);
    }

    scroll_inner = scroll_inner.child(
        section_card(
            &icons::CPU,
            "Subagent Models",
            "Checked models can be picked by subagents and linked sessions (none = session's model).",
            body,
            k,
            t,
        )
        .key("providers-subagent-section"),
    );

    scroll_inner
}
