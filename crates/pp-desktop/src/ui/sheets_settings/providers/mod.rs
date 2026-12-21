#[cfg(test)]
mod b112a_tests;
mod custom;
mod list;
#[cfg(test)]
mod t40_tests;

use std::collections::HashSet;

use pp_protocol::types::ModelRefreshResult;
use pp_state::AppAction;
use rune::{Cursor, El, ScrollSpec, TextEdit, TextStyle, Tx, col, el, row, text};
use rune_kit::{Kit, TextInput, headless};

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketScrollBar, PocketTokens};
use crate::ui::{icons, modal, overlays::OverlayGeometry};

pub use self::custom::CustomProviderFormState;
use self::custom::append_custom_providers_section;
use self::list::{is_owner_role, provider_matches_error_key, provider_matches_query};
use super::auth_flow::render_auth_flow_card;
use super::widgets::{
    badge_pill, close_modal, compact_btn, kit_focus_ring, primary_btn, segment_item,
    segmented_container, sheet_button, sheet_button_tx, sheet_toggle_tx,
};

const TITLE: TextStyle = TextStyle::new(20.0, 650.0).lh(26.0);
const SECTION: TextStyle = TextStyle::new(17.0, 620.0).lh(23.0);
const DETAIL: &str = "providers-detail-scroll";

#[derive(Default)]
pub(crate) enum ProviderPage {
    #[default]
    First,
    Provider(String),
    Custom,
}

/// Keep the picker's seeded search independent of the standalone search.
pub(crate) struct ProvidersRoute<'a> {
    pub edit: &'a TextEdit,
    pub edit_mut: fn(&mut DesktopState) -> &mut TextEdit,
    pub back: Option<El>,
    pub close: El,
    pub compact: bool,
}

pub(crate) fn render_providers_modal(s: &DesktopState, k: &Kit, geometry: OverlayGeometry) -> El {
    let t = k.ext::<PocketTokens>();
    let route = ProvidersRoute {
        edit: &s.providers_search_edit,
        edit_mut: |st| &mut st.providers_search_edit,
        back: None,
        close: modal::close_button("providers-close", "Close", k, close_modal),
        compact: geometry.window.0 < 960.0 || geometry.window.1 < 700.0,
    };
    let card = render_providers_body(s, k, &t, route).child(
        row()
            .key("providers-footer")
            .w_full()
            .min_w(0.0)
            .px(20.0)
            .py(10.0)
            .items_center()
            .gap(12.0)
            .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
            .child(el().grow(1.0).min_w(0.0).child(auth_note(s, k, &t)))
            .child(primary_btn("providers-done", "Done", k, &t, close_modal)),
    );
    modal::workspace_shell(
        "providers",
        geometry.window,
        geometry.top_inset,
        &t,
        card,
        close_modal,
    )
}

fn auth_note(s: &DesktopState, k: &Kit, t: &PocketTokens) -> El {
    let note = if is_owner_role(s) {
        "Shared with Pi · ~/.pi/agent/auth.json"
    } else {
        "Shared with Pi · ~/.pi/agent/auth.json · only the owner can change them"
    };
    row()
        .key("providers-auth-json-note")
        .w_full()
        .min_w(0.0)
        .gap(8.0)
        .items_center()
        .child(icons::svg(&icons::SHIELD, 15.0, t.muted).a11y_hidden())
        .child(text(note).font(k.ty.small).color(t.muted).flow())
}

fn refresh_button(s: &DesktopState, k: &Kit, t: &PocketTokens) -> El {
    let label = if s.provider_refresh_loading {
        "Refreshing…"
    } else {
        "Refresh models"
    };
    sheet_button_tx(
        row()
            .key("prov-refresh-models")
            .min_h(36.0)
            .px(12.0)
            .gap(7.0)
            .items_center()
            .radius(t.r_control)
            .fill(t.card)
            .border(1.0, t.hair_strong)
            .hover_fill(k.c.hover)
            .press_fill(k.c.pressed)
            .child(icons::svg(&icons::RELOAD, 14.0, t.body).a11y_hidden())
            .child(text(label).font(k.ty.ui_medium).color(t.text)),
        label,
        s.provider_refresh_loading,
        k,
        |st, tx| {
            tx.scroll_to_instant(DETAIL, 0.0, 0.0);
            st.provider_refresh_loading = true;
            st.provider_refresh_error = None;
            st.dispatch(AppAction::RefreshModels);
        },
    )
}

pub(crate) fn render_providers_body(
    s: &DesktopState,
    k: &Kit,
    t: &PocketTokens,
    route: ProvidersRoute<'_>,
) -> El {
    let inline = route.back.is_some();
    let compact = route.compact;
    let owner = is_owner_role(s);
    let custom = owner && matches!(s.provider_page, ProviderPage::Custom);
    let count = s.app.providers.iter().filter(|p| p.configured).count();
    let total = s.app.providers.len();
    let mut title = text("Providers").font(k.text(TITLE)).color(t.text);
    if inline {
        title = sheet_button_tx(
            row()
                .key("model-picker-providers")
                .min_h(36.0)
                .items_center()
                .radius(t.r_control)
                .hover_fill(k.c.hover)
                .child(title),
            "Providers",
            false,
            k,
            |_, tx| tx.focus("model-picker-providers-search", true),
        );
    }
    let header = row()
        .key("providers-header")
        .w_full()
        .min_w(0.0)
        .items_center()
        .px(18.0)
        .py(if compact { 10.0 } else { 14.0 })
        .gap(12.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .children(route.back)
        .child(title)
        .child(
            text(format!("{count} of {total} configured"))
                .grow(1.0)
                .font(k.ty.ui)
                .color(t.muted)
                .truncate()
                .fluid(),
        )
        .child(refresh_button(s, k, t))
        .child(route.close);

    let scroll = if inline {
        "model-picker-providers-scroll"
    } else {
        "providers-modal-scroll"
    };
    let search_key = if inline {
        "model-picker-providers-search"
    } else {
        "providers-search-wrap"
    };
    let edit_mut = route.edit_mut;
    let clear = move |st: &mut DesktopState, tx: &mut Tx| {
        edit_mut(st).clear();
        st.provider_page = ProviderPage::First;
        tx.scroll_to_instant(scroll, 0.0, 0.0);
        tx.scroll_to_instant(DETAIL, 0.0, 0.0);
        tx.focus(search_key, true);
    };
    let mut input = TextInput::new(route.edit)
        .placeholder("Search providers")
        .label(if inline {
            "Filter providers"
        } else {
            "Search providers"
        })
        .leading_icon(k.glyph.search)
        .width(None)
        .height(36.0)
        .on_edit(edit_mut)
        .on_change(move |st: &mut DesktopState, tx: &mut Tx| {
            st.provider_page = ProviderPage::First;
            tx.scroll_to_instant(scroll, 0.0, 0.0);
            tx.scroll_to_instant(DETAIL, 0.0, 0.0);
        });
    if !route.edit.text.is_empty() {
        input = input.trailing(sheet_button_tx(
            el().key("providers-search-clear")
                .size(24.0, 24.0)
                .center()
                .radius(t.r_row)
                .help("Clear search")
                .hover_fill(k.c.hover)
                .child(icons::svg(&icons::CLOSE, 12.0, t.body).a11y_hidden()),
            "Clear search",
            false,
            k,
            clear,
        ));
    }
    let search = row()
        .key("providers-search-bar")
        .w_full()
        .min_w(0.0)
        .px(14.0)
        .pt(14.0)
        .pb(8.0)
        .gap(6.0)
        .items_center()
        .child(
            el().key(search_key)
                .grow(1.0)
                .min_w(0.0)
                .child(input.build(k)),
        )
        .child(sheet_button(
            el().key("prov-reload")
                .size(32.0, 32.0)
                .center()
                .radius(t.r_control)
                .hover_fill(k.c.hover)
                .help("Reload provider status")
                .child(icons::svg(&icons::RELOAD, 15.0, t.muted).a11y_hidden()),
            "Reload",
            false,
            k,
            |st| st.dispatch(AppAction::LoadProviders),
        ));
    let query = route.edit.text.trim();
    let needle = query.to_lowercase();
    let rows = list::filtered_providers(s, &needle);
    let selected = list::selected_provider(s, &rows);
    let mut catalog = col()
        .key(scroll)
        .label("Providers")
        .w_full()
        .min_w(0.0)
        .grow(1.0)
        .shrink()
        .min_h(0.0);
    if !inline
        && s.app
            .auth_flow
            .as_ref()
            .is_none_or(|flow| flow.prompt.is_none())
    {
        catalog = catalog.focusable(true).no_focus_ring().autofocus();
    }
    let mut items = list::provider_list(s, k, t, &rows, selected, scroll);
    if !s.app.providers.is_empty() && rows.is_empty() {
        items = items.child(
            col()
                .key("providers-search-empty")
                .w_full()
                .min_w(0.0)
                .padding(10.0)
                .gap(8.0)
                .items_center()
                .child(
                    text(format!("No providers match \"{query}\"."))
                        .font(k.ty.ui)
                        .color(t.muted)
                        .flow(),
                )
                .child(sheet_button_tx(
                    row()
                        .key("providers-search-empty-clear")
                        .min_h(34.0)
                        .px(10.0)
                        .items_center()
                        .radius(t.r_control)
                        .hover_fill(k.c.hover)
                        .child(text("Clear search").font(k.ty.ui_medium).color(t.brand)),
                    "Clear search",
                    false,
                    k,
                    clear,
                )),
        );
    }
    let mut rail = col()
        .key("providers-rail")
        .w(if compact { 244.0 } else { 302.0 })
        .min_h(0.0)
        .fill(t.rail)
        .border_sides([0.0, 1.0, 0.0, 0.0], t.hair)
        .child(search)
        .child(
            catalog
                .scroll(ScrollSpec::default())
                .child(items)
                .pocket_scroll_bar(k),
        );
    if owner {
        let link = row()
            .key("providers-custom")
            .w_full()
            .min_w(0.0)
            .min_h(40.0)
            .px(12.0)
            .gap(9.0)
            .items_center()
            .radius(t.r_control)
            .fill(if custom { t.brand_soft } else { t.card })
            .border(1.0, if custom { t.brand } else { t.hair_strong })
            .hover_fill(k.c.hover)
            .child(icons::svg(&icons::GLOBE, 16.0, t.brand).a11y_hidden())
            .child(
                text("Custom providers")
                    .grow(1.0)
                    .font(k.ty.ui_medium)
                    .color(t.text)
                    .truncate()
                    .fluid(),
            )
            .child(
                text(s.app.custom_providers.len().to_string())
                    .font(k.ty.ui_medium)
                    .color(t.muted)
                    .a11y_hidden(),
            );
        rail = rail.child(
            col()
                .key("providers-custom-nav")
                .w_full()
                .padding(12.0)
                .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
                .child(sheet_toggle_tx(
                    link,
                    "Custom providers",
                    Some(&format!("{} configured", s.app.custom_providers.len())),
                    custom,
                    k,
                    move |st, tx| {
                        st.provider_page = if custom {
                            ProviderPage::First
                        } else {
                            ProviderPage::Custom
                        };
                        tx.scroll_to_instant(DETAIL, 0.0, 0.0);
                    },
                )),
        );
    }
    let mut detail = col()
        .key("providers-scroll-inner")
        .min_h_frac(1.0)
        .w_full()
        .min_w(0.0)
        .padding(if compact { 16.0 } else { 24.0 })
        .gap(if compact { 14.0 } else { 20.0 });
    if let Some(flow) = &s.app.auth_flow {
        detail = detail.child(render_auth_flow_card(flow, s, k, t));
    }
    if let Some(status) = render_refresh_status(s, k, t, &needle) {
        detail = detail.child(status);
    }
    if custom {
        detail = append_custom_providers_section(detail, s, k, t);
    } else {
        if let Some(p) = selected {
            detail = detail.child(list::provider_detail(p, owner, k, t));
        }
        if owner {
            detail = append_subagent_models_section(detail, s, k, t);
        }
    }
    if inline {
        detail = detail.child(auth_note(s, k, t));
    }
    let pane = col()
        .key(DETAIL)
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(detail)
        .pocket_scroll_bar(k);
    col().w_full().min_w(0.0).min_h(0.0).child(header).child(
        row()
            .key("providers-split")
            .w_full()
            .min_w(0.0)
            .min_h(0.0)
            .grow(1.0)
            .shrink()
            .child(rail)
            .child(pane),
    )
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

fn render_refresh_status(s: &DesktopState, k: &Kit, t: &PocketTokens, needle: &str) -> Option<El> {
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
        for (idx, err) in res.errors.iter().enumerate() {
            let key = err.provider.trim().to_ascii_lowercase();
            let shown_on_row =
                s.app.providers.iter().any(|p| {
                    provider_matches_query(p, needle) && provider_matches_error_key(p, &key)
                });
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
    scroll_inner: El,
    s: &DesktopState,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    const PAGE_SIZE: usize = 12;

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
        context_window: u64,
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
            context_window: m.context_window,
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
            context_window: 0,
            allowed: true,
            not_signed_in: true,
            needs_sign_in: false,
        });
    }

    let allowed_count = s.app.server_meta.subagent_models.len();
    let summary_text = if allowed_count == 0 {
        "0 allowed · Using session model".to_string()
    } else {
        format!("{allowed_count} for subagents")
    };

    let filter = s.providers_subagent_filter;
    let model_needle = s.providers_subagent_search_edit.text.trim().to_lowercase();

    let heading = row()
        .key("prov-subagent-heading")
        .w_full()
        .min_w(0.0)
        .gap(10.0)
        .items_center()
        .child(
            text("Subagent Models")
                .grow(1.0)
                .font(k.text(SECTION))
                .color(t.text)
                .truncate()
                .fluid(),
        )
        .child(
            text(summary_text)
                .key("prov-subagent-summary")
                .font(k.ty.ui_medium)
                .color(if allowed_count > 0 { t.brand } else { t.muted }),
        );
    let controls = row()
        .key("prov-subagent-controls")
        .w_full()
        .min_w(0.0)
        .gap(10.0)
        .items_center()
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
            el().key("prov-subagent-search-wrap")
                .grow(1.0)
                .min_w(0.0)
                .child(
                    TextInput::new(&s.providers_subagent_search_edit)
                        .placeholder("Find a model")
                        .label("Find a model")
                        .leading_icon(k.glyph.search)
                        .width(None)
                        .height(36.0)
                        .on_edit(|st: &mut DesktopState| &mut st.providers_subagent_search_edit)
                        .on_change(|_: &mut DesktopState, tx: &mut Tx| {
                            tx.scroll_to_instant("prov-subagent-scroll", 0.0, 0.0);
                        })
                        .build(k),
                ),
        );
    let mut body = col()
        .key("providers-subagent-models")
        .grow(1.0)
        .w_full()
        .min_w(0.0)
        .gap(12.0)
        .child(
            col()
                .key("providers-subagent-heading")
                .w_full()
                .min_w(0.0)
                .gap(4.0)
                .child(heading)
                .child(
                    text("Choose models across all providers for subagents and linked sessions.")
                        .font(k.ty.ui)
                        .color(t.muted)
                        .flow(),
                ),
        )
        .child(controls);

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
            PAGE_SIZE + s.subagent_extra_rows
        } else {
            filtered.len()
        };
        let mut list_col = col().key("prov-subagent-list").w_full().min_w(0.0).gap(8.0);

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
                    icons::svg(&icons::CHECK, 11.0, t.brand_fill_ink).a11y_hidden()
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
                        .grow(1.0)
                        .font(k.ty.ui_medium)
                        .color(t.text)
                        .truncate()
                        .fluid(),
                );

            if c.not_signed_in {
                title_row = title_row.child(
                    badge_pill("not signed in", t.warn, t.warn_soft, k, t)
                        .key(format!("prov-subagent-state-{}", c.spec))
                        .a11y_hidden(),
                );
            } else if c.needs_sign_in {
                title_row = title_row.child(
                    badge_pill("needs sign-in", t.warn, t.warn_soft, k, t)
                        .key(format!("prov-subagent-state-{}", c.spec))
                        .a11y_hidden(),
                );
            }

            let mut row_body = row()
                .key(format!("prov-subagent-model-{}", c.spec))
                .w_full()
                .min_w(0.0)
                .min_h(48.0)
                .px(14.0)
                .py(10.0)
                .gap(10.0)
                .items_center()
                .radius(t.r_control)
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
                .child(checkbox)
                .child(
                    col().grow(1.0).min_w(0.0).gap(2.0).child(title_row).child(
                        text(&c.spec)
                            .font(k.ty.small.mono())
                            .color(t.muted)
                            .truncate()
                            .fluid()
                            .a11y_hidden(),
                    ),
                );
            let mut provider = col()
                .items_end()
                .min_w(0.0)
                .max_w_frac(0.4)
                .gap(2.0)
                .a11y_hidden()
                .child(
                    text(&c.provider_label)
                        .key(format!("prov-subagent-prov-{}", c.spec))
                        .font(k.ty.small_medium)
                        .color(t.body)
                        .truncate(),
                );
            if c.context_window > 0 {
                provider = provider.child(
                    text(format!(
                        "{} context",
                        pp_state::format_token_count(c.context_window)
                    ))
                    .font(k.ty.small)
                    .color(t.muted)
                    .truncate(),
                );
            }
            row_body = row_body.child(provider);
            let mut cb = headless::Checkbox::new(c.allowed, kit_focus_ring(row_body, k))
                .label(format!("{} ({})", c.display_name, c.spec))
                .on_toggle(move |st: &mut DesktopState| {
                    if next_allowed {
                        if !st
                            .app
                            .server_meta
                            .subagent_models
                            .iter()
                            .any(|m| m == &spec_toggle)
                        {
                            st.app.server_meta.subagent_models.push(spec_toggle.clone());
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
                });
            if c.not_signed_in {
                cb = cb.description("not signed in");
            } else if c.needs_sign_in {
                cb = cb.description("needs sign-in");
            }
            list_col = list_col.child(cb.build().press_on_return());
        }

        if filtered.len() > limit {
            list_col = list_col.child(
                row()
                    .key("prov-subagent-more")
                    .w_full()
                    .min_w(0.0)
                    .items_center()
                    .justify_between()
                    .child(
                        text(format!("Showing {limit} of {} models", filtered.len()))
                            .font(k.ty.small)
                            .color(t.muted)
                            .flow(),
                    )
                    .child(compact_btn("prov-subagent-next", "Show more", k, t, |st| {
                        st.subagent_extra_rows += PAGE_SIZE
                    })),
            );
        }

        // Reserve the remaining pane for models. Long sign-in cards can still scroll the pane.
        body = body.child(
            col()
                .key("prov-subagent-scroll")
                .label("Subagent models")
                .w_full()
                .min_w(0.0)
                .h(122.0)
                .grow(1.0)
                .scroll(ScrollSpec::default())
                .child(list_col.padding(4.0))
                .pocket_scroll_bar(k),
        );
    }

    scroll_inner.child(body)
}

#[cfg(test)]
mod t62_tests {
    use pp_protocol::types::{ModelSummary, ProviderRow};
    use pp_state::{ActiveModal, AppAction};
    use rune::{A11yAuditRule, Color, Env, Key, KeyEvent, Mods, PaintCommand, Runtime};
    use serde_json::{Value, json};
    use tokio::sync::mpsc;

    use crate::app_state::DesktopState;
    use crate::theme_kit::{PocketTokens, build_kit_cached_for_state};
    use crate::worker::BackendCommand;

    const VIEW: (f32, f32) = (1280.0, 800.0);

    fn find_el(rt: &Runtime<DesktopState>, key: &str) -> rune::ElementInfo {
        rt.elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("expected element with key `{key}`"))
    }

    fn find_a11y_node<'a>(node: &'a Value, key: &str) -> Option<&'a Value> {
        if node.get("key").and_then(Value::as_str) == Some(key) {
            return Some(node);
        }
        node.get("children")
            .and_then(Value::as_array)
            .and_then(|kids| kids.iter().find_map(|c| find_a11y_node(c, key)))
    }

    fn key_press(rt: &mut Runtime<DesktopState>, key: Key, clock: &mut f64) {
        rt.key(KeyEvent {
            key,
            mods: Mods::NONE,
        });
        *clock += 0.05;
        rt.frame(*clock);
    }

    fn has_kit_focus_ring(rt: &mut Runtime<DesktopState>, clock: f64, ring_color: Color) -> bool {
        let snap = rt.frame_snapshot(clock);
        snap.snapshot.commands.iter().any(|cmd| {
            matches!(
                cmd,
                PaintCommand::Outline {
                    width,
                    offset,
                    color,
                    ..
                } if (*width - 2.0).abs() < 0.05
                    && (*offset - 2.0).abs() < 0.05
                    && (color.r - ring_color.r).abs() < 1e-3
                    && (color.g - ring_color.g).abs() < 1e-3
                    && (color.b - ring_color.b).abs() < 1e-3
                    && (color.a - ring_color.a).abs() < 1e-3
            )
        })
    }

    #[test]
    fn t62_x147_subagent_model_rows_checkbox_role_name_checked_focus_and_toggle() {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, false);
        st.app.user.role = "owner".to_string();
        st.app.active_modal = Some(ActiveModal::Providers);
        st.app.auth_flow = None;
        st.app.providers = vec![
            serde_json::from_value::<ProviderRow>(json!({
                "id": "anthropic",
                "name": "Anthropic",
                "configured": true,
                "apiKey": true,
                "oauth": "Sign in",
                "models": 2
            }))
            .expect("anthropic"),
            serde_json::from_value::<ProviderRow>(json!({
                "id": "openai",
                "name": "OpenAI",
                "configured": true,
                "apiKey": true,
                "oauth": null,
                "models": 2
            }))
            .expect("openai"),
        ];
        st.app.models = vec![
            ModelSummary {
                provider: "anthropic".into(),
                id: "claude-sonnet-4-6".into(),
                name: "Claude Sonnet 4.6".into(),
                context_window: 200_000,
                reasoning: true,
                images: true,
                levels: vec!["off".into(), "high".into()],
                scoped: Some(false),
                sign_in: Some(false),
            },
            ModelSummary {
                provider: "openai".into(),
                id: "gpt-5.4".into(),
                name: "GPT-5.4".into(),
                context_window: 128_000,
                reasoning: true,
                images: true,
                levels: vec!["off".into(), "medium".into()],
                scoped: Some(false),
                sign_in: Some(false),
            },
        ]
        .into();
        st.app.server_meta.subagent_models = vec!["anthropic/claude-sonnet-4-6".into()];

        let k_ref = build_kit_cached_for_state(&st);
        let t_ref = *k_ref.ext::<PocketTokens>();
        let focus_ring_color = k_ref.c.border_focus;

        let mut rt = Runtime::new(st, crate::ui::render_root, VIEW, Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.25);
        }
        while rx.try_recv().is_ok() {}

        let checked_key = "prov-subagent-model-anthropic/claude-sonnet-4-6";
        let unchecked_key = "prov-subagent-model-openai/gpt-5.4";

        let checked_el = find_el(&rt, checked_key);
        let unchecked_el = find_el(&rt, unchecked_key);

        // Rest appearance & roomy desktop geometry stay intact and no focus ring paints at rest.
        assert_eq!(checked_el.fill, t_ref.brand_soft);
        assert_eq!(checked_el.radius, t_ref.r_control);
        assert!(
            checked_el.rect[2] >= 580.0 && checked_el.rect[3] >= 48.0,
            "X-147: checked subagent row must have roomy desktop proportions, got {:?}",
            checked_el.rect
        );
        assert_eq!(unchecked_el.fill, t_ref.well);
        assert_eq!(unchecked_el.radius, t_ref.r_control);
        assert!(
            unchecked_el.rect[2] >= 580.0 && unchecked_el.rect[3] >= 48.0,
            "X-147: unchecked subagent row must have roomy desktop proportions, got {:?}",
            unchecked_el.rect
        );
        assert!(
            !has_kit_focus_ring(&mut rt, 1.0, focus_ring_color),
            "X-147: subagent rows must not paint a focus ring at rest"
        );

        // Role checkbox, accessible name, focusability, and checked/unchecked states.
        assert_eq!(
            checked_el.role, "checkbox",
            "X-147: allowed row must have role checkbox"
        );
        assert!(checked_el.focusable, "X-147: allowed row must be focusable");
        let checked_name = checked_el
            .accessible_name
            .clone()
            .or(checked_el.label.clone())
            .unwrap_or_default();
        assert!(
            checked_name.starts_with("Claude Sonnet 4.6"),
            "X-147: checked row accessible name must start with display name, got {checked_name:?}"
        );

        assert_eq!(
            unchecked_el.role, "checkbox",
            "X-147: unallowed row must have role checkbox"
        );
        assert!(
            unchecked_el.focusable,
            "X-147: unallowed row must be focusable"
        );
        let unchecked_name = unchecked_el
            .accessible_name
            .clone()
            .or(unchecked_el.label.clone())
            .unwrap_or_default();
        assert!(
            unchecked_name.starts_with("GPT-5.4"),
            "X-147: unchecked row accessible name must start with display name, got {unchecked_name:?}"
        );

        let a11y_tree: Value = serde_json::from_str(&rt.accessibility_json().to_string())
            .expect("valid accessibility json");
        let a11y_checked = find_a11y_node(&a11y_tree, checked_key).expect("checked row in a11y");
        assert_eq!(a11y_checked["role"], "check-box");
        let checked_states = a11y_checked["states"]
            .as_array()
            .expect("checked row states");
        assert!(
            checked_states.iter().any(|s| s.as_str() == Some("checked")),
            "X-147: allowed row must expose checked state, got {checked_states:?}"
        );

        let a11y_unchecked =
            find_a11y_node(&a11y_tree, unchecked_key).expect("unchecked row in a11y");
        assert_eq!(a11y_unchecked["role"], "check-box");
        let unchecked_states = a11y_unchecked["states"]
            .as_array()
            .expect("unchecked row states");
        assert!(
            unchecked_states
                .iter()
                .any(|s| s.as_str() == Some("unchecked")),
            "X-147: unallowed row must expose unchecked state, got {unchecked_states:?}"
        );

        // Zero structural a11y audit regressions on subagent model rows (count never grows).
        let issues = rt.a11y_audit();
        assert!(
            issues.len() <= 14,
            "X-147: Providers a11y count must not grow above baseline 14 (got {}): {issues:#?}",
            issues.len()
        );
        let bad_rows: Vec<_> = issues
            .iter()
            .filter(|i| {
                matches!(
                    i.rule,
                    A11yAuditRule::UnnamedControl
                        | A11yAuditRule::FocusRoleMismatch
                        | A11yAuditRule::LabelInNameMismatch
                        | A11yAuditRule::DuplicateSiblingName
                        | A11yAuditRule::UnnamedImage
                )
            })
            .collect();
        assert!(
            bad_rows.is_empty(),
            "X-147: Providers sheet with subagent checkboxes must have zero structural a11y issues: {bad_rows:#?}"
        );

        // Tab reaches the unchecked subagent row, paints focus ring, Space toggles ON, Return toggles OFF.
        let mut clock = 2.0;
        let mut reached = false;
        for _ in 0..60 {
            key_press(&mut rt, Key::Tab, &mut clock);
            if rt.presented_focus_key() == Some(unchecked_key) {
                reached = true;
                break;
            }
        }
        assert!(
            reached,
            "X-147: Tab must reach `{unchecked_key}`; focus = {:?}",
            rt.presented_focus_key()
        );
        assert!(
            has_kit_focus_ring(&mut rt, clock, focus_ring_color),
            "X-147: focused subagent row must paint kit focus ring"
        );

        key_press(&mut rt, Key::Text(" ".into()), &mut clock);
        assert!(
            rt.state
                .app
                .server_meta
                .subagent_models
                .iter()
                .any(|m| m == "openai/gpt-5.4"),
            "X-147: Space on focused subagent row must check it"
        );
        let mut cmds = Vec::new();
        while let Ok(c) = rx.try_recv() {
            cmds.push(c);
        }
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::App(AppAction::SetSubagentModel { model, allowed: true })
                    if model == "openai/gpt-5.4"
            )),
            "X-147: Space must dispatch SetSubagentModel(allowed=true), got {cmds:?}"
        );
        let after_space_a11y: Value = serde_json::from_str(&rt.accessibility_json().to_string())
            .expect("valid accessibility json");
        let after_space_states = find_a11y_node(&after_space_a11y, unchecked_key)
            .expect("row after space")["states"]
            .as_array()
            .expect("states array");
        assert!(
            after_space_states
                .iter()
                .any(|s| s.as_str() == Some("checked")),
            "X-147: checked state must flip to checked after Space, got {after_space_states:?}"
        );

        key_press(&mut rt, Key::Enter, &mut clock);
        assert!(
            !rt.state
                .app
                .server_meta
                .subagent_models
                .iter()
                .any(|m| m == "openai/gpt-5.4"),
            "X-147: Return on focused subagent row must uncheck it"
        );
        cmds.clear();
        while let Ok(c) = rx.try_recv() {
            cmds.push(c);
        }
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::App(AppAction::SetSubagentModel { model, allowed: false })
                    if model == "openai/gpt-5.4"
            )),
            "X-147: Return must dispatch SetSubagentModel(allowed=false), got {cmds:?}"
        );
    }
}
