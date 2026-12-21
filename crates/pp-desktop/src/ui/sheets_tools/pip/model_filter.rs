use pp_design::{DesignTokens, Ds, IconId, SearchField};
use rune::{El, TextEdit, row};
use rune_kit::Kit;

use super::{DesktopState, HashSet, ModelSummary, sheet_toggle};

const SEARCH: &str = "__pip__:model_search";

pub(super) fn clear_search(st: &mut DesktopState) {
    st.surface_text_edits.remove(SEARCH);
}

pub(super) fn query(s: &DesktopState) -> &str {
    s.surface_text_edits
        .get(SEARCH)
        .map_or("", |edit| edit.text.trim())
}

pub(super) fn search(s: &DesktopState, k: &Kit) -> El {
    let empty = TextEdit::default();
    let edit = s.surface_text_edits.get(SEARCH).unwrap_or(&empty);
    let tokens = k.ext::<DesignTokens>();
    SearchField::new("pip-model-search", edit)
        .label("Search PiP models by name, ID or provider")
        .placeholder("Search models")
        .build(
            Ds::new(k, &tokens),
            |st: &mut DesktopState| st.surface_text_edits.entry(SEARCH.into()).or_default(),
            Some(Box::new(clear_search)),
        )
}

fn favorite_id(m: &ModelSummary) -> String {
    format!("{}/{}", m.provider, m.id)
}

pub(super) fn filter_models<'a>(
    models: Vec<&'a ModelSummary>,
    show_all: bool,
    query: &str,
    favorites: &HashSet<String>,
) -> Vec<(&'a ModelSummary, bool)> {
    let query = query.to_lowercase();
    let mut visible = Vec::new();
    for m in models {
        if !show_all && m.scoped != Some(true) {
            continue;
        }
        let id = favorite_id(m);
        if !query.is_empty() {
            let fields = format!("{id} {}", m.name).to_lowercase();
            if !query.split_whitespace().all(|term| fields.contains(term)) {
                continue;
            }
        }
        visible.push((m, favorites.contains(&id)));
    }
    visible.sort_by_key(|&(_, favorite)| !favorite);
    visible
}

pub(super) fn star(m: &ModelSummary, label: &str, favorite: bool, k: &Kit) -> El {
    let id = favorite_id(m);
    let t = k.ext::<DesignTokens>();
    let ink = if favorite {
        t.status.warn_ink
    } else {
        t.ink.glyph
    };
    let body = row()
        .key(format!("pip-model-star-{}-{}", m.provider, m.id))
        .size(32.0, 32.0)
        .center()
        .radius(t.radius.control)
        .hover_fill(k.c.hover)
        .help(if favorite {
            "Remove from favorites"
        } else {
            "Add to favorites"
        })
        .child(IconId::Star.render(15.0, ink).a11y_hidden());
    let body = if favorite {
        body.fill(t.status.warn_soft)
    } else {
        body
    };
    sheet_toggle(
        body,
        format!("Favorite {label}"),
        None,
        favorite,
        k,
        move |st| {
            if !st.app.favorite_models.remove(&id) {
                st.app.favorite_models.insert(id.clone());
            }
            st.save_prefs();
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Env, Runtime};

    fn model(provider: &str, scoped: bool) -> ModelSummary {
        serde_json::from_value(serde_json::json!({
            "provider": provider, "id": "v2", "name": "Night Owl", "scoped": scoped
        }))
        .unwrap()
    }

    #[test]
    fn search_and_favorites_respect_scope_provider_and_catalog_order() {
        let a = model("alpha", true);
        let b = model("beta", false);
        let c = model("gamma", true);
        let favorites = HashSet::from(["beta/v2".to_string()]);
        let filter = |all, query: &str| {
            filter_models(vec![&a, &b, &c], all, query, &favorites)
                .into_iter()
                .map(|(m, starred)| (m.provider.as_str(), starred))
                .collect::<Vec<_>>()
        };
        assert_eq!(filter(false, ""), [("alpha", false), ("gamma", false)]);
        assert!(filter(false, "beta").is_empty());
        assert_eq!(filter(true, "OWL  beta/V2"), [("beta", true)]);
        assert_eq!(
            filter(true, "Night"),
            [("beta", true), ("alpha", false), ("gamma", false)]
        );
    }

    #[test]
    fn star_and_clear_keep_picker_open_and_preserve_pip_draft() {
        use super::super::{KEY_MODEL_OPEN, pip_flag, render_pip_model_picker, set_pip_flag};
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.app.models = vec![model("alpha", true)].into();
        st.app.favorite_models.clear();
        *st.pip_edit = TextEdit::new("draft");
        st.surface_text_edits
            .insert(SEARCH.into(), TextEdit::new("owl"));
        set_pip_flag(&mut st, KEY_MODEL_OPEN, true);
        let mut rt = Runtime::new(
            st,
            |s, _| {
                let k = crate::theme_kit::build_kit_cached_for_state(s);
                let t = k.ext::<super::super::PocketTokens>();
                render_pip_model_picker(s, 77, None, &k, &t)
            },
            (280.0, 320.0),
            Env::new(true, 1.0),
        );
        rt.frame(0.5);
        rt.click("pip-model-star-alpha-v2");
        rt.frame(0.5);
        assert!(rt.state.app.favorite_models.contains("alpha/v2"));
        assert_eq!(query(&rt.state), "owl");
        rt.click("pip-model-search-clear");
        rt.frame(0.5);
        assert_eq!(query(&rt.state), "");
        rt.click("pip-model-star-alpha-v2");
        rt.frame(0.5);
        assert!(rt.state.app.favorite_models.is_empty());
        assert!(pip_flag(&rt.state, KEY_MODEL_OPEN));
        assert_eq!(rt.state.pip_edit.text, "draft");
    }
}
