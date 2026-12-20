use std::rc::Rc;

use pp_protocol::types::ProviderRow;
use pp_state::AppAction;
use rune::{Color, El, Key, KeyEvent, Mods, Tx, col, el, row, text};
use rune_kit::Kit;

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;

use super::super::widgets::{badge_pill, danger_icon_btn, secondary_icon_btn, sheet_toggle_tx};
use super::{DETAIL, ProviderPage, TITLE};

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

fn group(p: &ProviderRow) -> usize {
    if provider_needs_sign_in(p) {
        0
    } else if p.configured {
        1
    } else {
        2
    }
}

pub(super) fn filtered_providers<'a>(s: &'a DesktopState, needle: &str) -> Vec<&'a ProviderRow> {
    let mut rows: Vec<_> = s
        .app
        .providers
        .iter()
        .filter(|p| provider_matches_query(p, needle))
        .collect();
    rows.sort_by_cached_key(|p| (group(p), p.name.to_lowercase(), &p.name, &p.id));
    rows
}

pub(super) fn selected_provider<'a>(
    s: &DesktopState,
    rows: &[&'a ProviderRow],
) -> Option<&'a ProviderRow> {
    let id = match &s.provider_page {
        ProviderPage::Custom if is_owner_role(s) => return None,
        ProviderPage::Provider(id) => Some(id),
        _ => s.app.auth_flow.as_ref().map(|f| &f.provider_id),
    };
    rows.iter()
        .copied()
        .find(|p| Some(&p.id) == id)
        .or_else(|| rows.first().copied())
}

pub(super) fn provider_list(
    s: &DesktopState,
    k: &Kit,
    t: &PocketTokens,
    rows: &[&ProviderRow],
    selected: Option<&ProviderRow>,
    scroll: &'static str,
) -> El {
    let mut list = col()
        .key("providers-builtin-list")
        .w_full()
        .min_w(0.0)
        .px(10.0)
        .py(6.0)
        .gap(16.0);
    if s.app.providers.is_empty() {
        return list.child(
            text("No providers reported yet. Reload to check provider status.")
                .key("providers-empty")
                .font(k.ty.ui)
                .color(t.muted)
                .flow(),
        );
    }
    let ids: Rc<[String]> = rows.iter().map(|p| p.id.clone()).collect();
    let mut start = 0;
    for (idx, (slug, title, color)) in [
        ("needs-sign-in", "Needs sign-in", t.warn),
        ("signed-in", "Signed in", t.ok),
        ("not-configured", "Not configured", t.muted),
    ]
    .into_iter()
    .enumerate()
    {
        let end = start + rows[start..].iter().take_while(|p| group(p) == idx).count();
        if start == end {
            continue;
        }
        let head = row()
            .key(format!("providers-group-head-{slug}"))
            .w_full()
            .min_w(0.0)
            .px(10.0)
            .py(4.0)
            .items_center()
            .justify_between()
            .child(
                text(title)
                    .key(format!("providers-group-title-{slug}"))
                    .font(k.ty.ui_medium)
                    .color(color),
            )
            .child(
                text((end - start).to_string())
                    .key(format!("providers-group-count-{slug}"))
                    .font(k.ty.small_medium)
                    .color(t.muted),
            );
        let mut section = col()
            .key(format!("providers-group-{slug}"))
            .w_full()
            .min_w(0.0)
            .gap(3.0)
            .child(head);
        for (offset, p) in rows[start..end].iter().enumerate() {
            let index = start + offset;
            let active = selected.is_some_and(|q| q.id == p.id);
            let stop = active || (index == 0 && selected.is_none());
            let id = p.id.clone();
            let keys = Rc::clone(&ids);
            let label = if p.name.trim().is_empty() {
                &p.id
            } else {
                &p.name
            };
            let button = sheet_toggle_tx(
                provider_row(p, active, k, t),
                label,
                Some(&format!("{title} · {}", model_count(p))),
                active,
                k,
                move |st, tx| {
                    st.provider_page = ProviderPage::Provider(id.clone());
                    tx.scroll_to_instant(DETAIL, 0.0, 0.0);
                },
            )
            .tab_index(if stop { 0 } else { -1 })
            .position_in_set(index + 1, ids.len())
            .on_key(move |st: &mut DesktopState, ev: &KeyEvent, tx: &mut Tx| {
                if ev.mods != Mods::NONE {
                    return false;
                }
                let next = match ev.key {
                    Key::Down => (index + 1) % keys.len(),
                    Key::Up => (index + keys.len() - 1) % keys.len(),
                    Key::Home => 0,
                    Key::End => keys.len() - 1,
                    _ => return false,
                };
                let id = &keys[next];
                st.provider_page = ProviderPage::Provider(id.clone());
                tx.focus(format!("prov-row-{id}"), true);
                tx.scroll_into_view_in(scroll, format!("prov-row-{id}"));
                tx.scroll_to_instant(DETAIL, 0.0, 0.0);
                true
            });
            let mut item = col()
                .key(format!("prov-item-{}", p.id))
                .w_full()
                .min_w(0.0)
                .gap(4.0)
                .child(button);
            if let Some(error) = provider_refresh_error(s, p) {
                item = item.child(
                    text(error)
                        .key(format!("prov-refresh-err-{}", p.id))
                        .font(k.ty.small)
                        .color(t.warn)
                        .px(10.0)
                        .py(5.0)
                        .radius(t.r_row)
                        .fill(t.warn_soft)
                        .flow(),
                );
            }
            section = section.child(item);
        }
        list = list.child(section);
        start = end;
    }
    list
}

fn provider_row(p: &ProviderRow, active: bool, k: &Kit, t: &PocketTokens) -> El {
    let needs = provider_needs_sign_in(p);
    let (icon, ink) = if needs {
        (&icons::ALERT, t.warn)
    } else if p.configured {
        (&icons::CHECK, t.ok)
    } else if p.oauth.is_some() && !p.api_key {
        (&icons::ARROW_UP_RIGHT, t.muted)
    } else {
        (&icons::KEY, t.muted)
    };
    let fill = if active {
        t.brand_soft
    } else {
        Color::TRANSPARENT
    };
    let mut label = col().grow(1.0).min_w(0.0).gap(2.0).child(
        text(&p.name)
            .font(k.ty.ui_medium)
            .color(if active { t.text } else { t.body })
            .truncate(),
    );
    if p.configured || needs {
        let method = p
            .label
            .as_deref()
            .filter(|v| !v.trim().is_empty())
            .unwrap_or("Configured");
        let summary = if needs {
            "Sign in again".to_string()
        } else {
            format!("{method} · {}", model_count(p))
        };
        label = label.child(
            text(summary)
                .font(k.ty.small)
                .color(t.muted)
                .truncate()
                .a11y_hidden(),
        );
    }
    row()
        .key(format!("prov-row-{}", p.id))
        .w_full()
        .min_w(0.0)
        .min_h(40.0)
        .px(8.0)
        .py(8.0)
        .gap(10.0)
        .items_center()
        .radius(t.r_control)
        .fill(fill)
        .hover_fill(if active { fill } else { k.c.hover })
        .press_fill(k.c.pressed)
        .child(
            el().w(3.0)
                .h(24.0)
                .radius(t.r_pill)
                .fill(if active { t.brand } else { Color::TRANSPARENT })
                .a11y_hidden(),
        )
        .child(icons::svg(icon, 15.0, ink).a11y_hidden())
        .child(label)
}

fn model_count(p: &ProviderRow) -> String {
    format!(
        "{} {}",
        p.models,
        if p.models == 1 { "model" } else { "models" }
    )
}

pub(super) fn provider_detail(p: &ProviderRow, owner: bool, k: &Kit, t: &PocketTokens) -> El {
    let (status, ink, fill) = if provider_needs_sign_in(p) {
        ("Needs sign-in", t.warn, t.warn_soft)
    } else if p.configured {
        ("Signed in", t.ok, t.ok_soft)
    } else {
        ("Not configured", t.muted, t.well)
    };
    let title = row()
        .key(format!("prov-meta-{}", p.id))
        .w_full()
        .min_w(0.0)
        .gap(12.0)
        .items_center()
        .child(
            text(&p.name)
                .key(format!("prov-name-{}", p.id))
                .grow(1.0)
                .font(k.text(TITLE))
                .color(t.text)
                .truncate()
                .fluid(),
        )
        .child(badge_pill(status, ink, fill, k, t).key(format!("prov-status-{}", p.id)));
    let mut meta: Vec<&str> = Vec::new();
    for name in [
        p.label.as_deref().filter(|_| p.configured),
        p.source.as_deref(),
    ]
    .into_iter()
    .flatten()
    {
        if !name.trim().is_empty() && !meta.iter().any(|v| v.eq_ignore_ascii_case(name)) {
            meta.push(name);
        }
    }
    let models = model_count(p);
    if p.configured || p.models > 0 {
        meta.push(&models);
    } else {
        meta.push("Sign in to access models");
    }
    let mut detail = col()
        .key(format!("prov-detail-{}", p.id))
        .w_full()
        .min_w(0.0)
        .padding(16.0)
        .gap(10.0)
        .radius(t.r_card)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .child(
            row()
                .w_full()
                .min_w(0.0)
                .items_center()
                .gap(12.0)
                .child(
                    el().size(42.0, 42.0)
                        .radius(t.r_control)
                        .center()
                        .fill(t.brand_soft)
                        .child(icons::svg(&icons::KEY, 20.0, t.brand).a11y_hidden()),
                )
                .child(
                    col().grow(1.0).min_w(0.0).gap(2.0).child(title).child(
                        text(meta.join(" · "))
                            .key(format!("prov-models-{}", p.id))
                            .font(k.ty.ui)
                            .color(t.muted)
                            .flow(),
                    ),
                ),
        );
    for (key, value, ink) in [
        ("needs-signin", &p.needs_sign_in, t.warn),
        ("about", &p.about, t.body),
        ("pionly", &p.pi_only, t.warn),
    ] {
        if let Some(line) = value.as_deref().filter(|v| !v.trim().is_empty()) {
            detail = detail.child(
                text(line)
                    .key(format!("prov-{key}-{}", p.id))
                    .font(k.ty.ui)
                    .color(ink)
                    .flow(),
            );
        }
    }
    if owner {
        let mut actions = row()
            .key(format!("prov-actions-{}", p.id))
            .w_full()
            .min_w(0.0)
            .flex_wrap()
            .gap(8.0)
            .pt(4.0)
            .items_center();
        if p.api_key || p.oauth.is_none() {
            let pid = p.id.clone();
            actions = actions.child(secondary_icon_btn(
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
            actions = actions.child(secondary_icon_btn(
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
            actions = actions
                .child(el().grow(1.0).min_w(0.0))
                .child(danger_icon_btn(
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

        detail = detail.child(actions);
    }

    detail
}
