use super::*;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

const EAGER_LIMIT: usize = 32;

// The state exposes mutable vectors (including same-size replacements). Compare
// exactly the fields used for grouping, identity and filtering, not pointers or
// room revisions. Cap retention at one catalog per open window.
struct Source {
    key: ModelKey,
    name: String,
    scoped: bool,
}

#[derive(Default)]
pub(crate) struct CatalogCache(RefCell<Option<Rc<CatalogList>>>);

impl CatalogCache {
    pub(crate) fn clear(&self) {
        self.0.take();
    }

    pub(super) fn lookup(&self, key: &ModelKey) -> Option<usize> {
        self.0.borrow().as_ref()?.model_index.get(key).copied()
    }
}

pub(super) struct CatalogList {
    source: Vec<Source>,
    model_index: HashMap<ModelKey, usize>,
    starred: HashSet<String>,
    scope: PickerScope,
    query: String,
    quick: bool,
    current: Option<ModelKey>,
    pub(super) scoped_count: usize,
    pub(super) all_count: usize,
    pub(super) starred_count: usize,
    pub(super) has_scoped: bool,
    pub(super) favorites: Vec<ModelKey>,
    pub(super) groups: Vec<(String, Vec<ModelKey>)>,
    pub(super) entries: Vec<ModelKey>,
    pub(super) all_has_matches: bool,
    positions: HashMap<ModelKey, usize>,
    row_ids: Vec<String>,
    headers: HashMap<usize, Option<String>>,
}

impl CatalogList {
    fn matches(
        &self,
        s: &DesktopState,
        scope: PickerScope,
        query: &str,
        quick: bool,
        current: &Option<ModelKey>,
    ) -> bool {
        self.scope == scope
            && self.query == query
            && self.quick == quick
            && &self.current == current
            && self.starred == s.app.favorite_models
            && self.source.len() == s.app.models.len()
            && self.source.iter().zip(&s.app.models).all(|(src, m)| {
                src.key.id == m.id
                    && src.key.provider == m.provider
                    && src.name == m.name
                    && src.scoped == (m.scoped == Some(true))
            })
    }

    pub(super) fn position(&self, key: &ModelKey) -> Option<usize> {
        self.positions.get(key).copied()
    }

    pub(super) fn windowed(&self) -> bool {
        self.entries.len() > EAGER_LIMIT
    }

    // Keep the one roving option mounted even outside the viewport. Rune can
    // then reveal the focus target and the filter always has a live descendant.
    pub(super) fn mount(
        self: &Rc<Self>,
        mut list: El,
        s: &DesktopState,
        selected: Option<&ModelKey>,
        estimate: f32,
        render: impl Fn(&DesktopState, &ModelKey, bool) -> El + Clone + 'static,
    ) -> El {
        let count = self.entries.len();
        if !self.windowed() {
            for key in &self.entries {
                list = list.child(render(s, key, selected == Some(key)));
            }
            return list;
        }
        let before = if self.quick {
            "quick-model-before"
        } else {
            "compare-model-before"
        };
        let after = if self.quick {
            "quick-model-after"
        } else {
            "compare-model-after"
        };
        let window = |id: &'static str, start: usize, end: usize| {
            let keys = self.clone();
            let rows = self.clone();
            let render = render.clone();
            col()
                .key(id)
                .w_full()
                .min_w(0.0)
                .growth(rune::GrowthSpec::default())
                .virtual_rows(
                    end - start,
                    estimate,
                    move |_: &DesktopState, i| keys.row_ids[start + i].clone().into(),
                    move |s: &DesktopState, i| rows.item(s, start + i, false, &render),
                )
                .virtual_overscan(0.5, 0.2)
        };
        let Some(i) = selected.and_then(|key| self.position(key)) else {
            return list.child(window(before, 0, count));
        };
        if i > 0 {
            list = list.child(window(before, 0, i));
        }
        list = list.child(self.item(s, i, true, &render));
        if i + 1 < count {
            list = list.child(window(after, i + 1, count));
        }
        list
    }

    fn item(
        &self,
        s: &DesktopState,
        i: usize,
        stop: bool,
        render: &impl Fn(&DesktopState, &ModelKey, bool) -> El,
    ) -> El {
        let option = render(s, &self.entries[i], stop).position_in_set(i + 1, self.entries.len());
        if let Some(provider) = self.headers.get(&i) {
            let k = crate::theme_kit::build_kit_cached_for_state(s);
            let t = k.ext::<PocketTokens>();
            group_header(provider.as_deref(), &k, &t).child(option)
        } else {
            option
        }
    }
}

pub(super) fn build_catalog(s: &DesktopState, scope: PickerScope, query: &str) -> Rc<CatalogList> {
    let quick = quick::session(s).is_some();
    let current = if quick { current_model_key(s) } else { None };
    let slot = &s.window_ui.catalog.0;
    if let Some(cached) = slot
        .borrow()
        .as_ref()
        .filter(|c| c.matches(s, scope, query, quick, &current))
    {
        return cached.clone();
    }
    let mut source = Vec::with_capacity(s.app.models.len());
    let mut model_index = HashMap::with_capacity(s.app.models.len());
    let mut favorites = Vec::new();
    let mut groups: Vec<(String, Vec<ModelKey>)> = Vec::new();
    let mut provider_indices = HashMap::new();
    let mut scoped_count = 0;
    let mut starred_count = 0;
    let mut all_has_matches = false;
    let words = query.to_ascii_lowercase();
    for (i, m) in s.app.models.iter().enumerate() {
        let key = ModelKey {
            provider: m.provider.clone(),
            id: m.id.clone(),
        };
        let scoped = m.scoped == Some(true);
        source.push(Source {
            key: key.clone(),
            name: m.name.clone(),
            scoped,
        });
        let std::collections::hash_map::Entry::Vacant(entry) = model_index.entry(key.clone())
        else {
            continue;
        };
        entry.insert(i);
        let starred = is_favorite(s, m);
        scoped_count += usize::from(scoped);
        starred_count += usize::from(starred);
        if !words.is_empty() {
            let haystack = format!("{}/{} {}", m.provider, m.id, m.name).to_ascii_lowercase();
            if !words.split_whitespace().all(|word| haystack.contains(word)) {
                continue;
            }
        }
        all_has_matches = true;
        if (scope == PickerScope::Scoped && !scoped) || (scope == PickerScope::Starred && !starred)
        {
            continue;
        }
        if starred {
            favorites.push(key);
        } else {
            let group = *provider_indices.entry(&m.provider).or_insert_with(|| {
                groups.push((m.provider.clone(), Vec::new()));
                groups.len() - 1
            });
            groups[group].1.push(key);
        }
    }
    let mut entries = favorites.clone();
    let mut headers = HashMap::new();
    if !quick && !entries.is_empty() {
        headers.insert(0, None);
    }
    for (provider, models) in &groups {
        if !quick {
            headers.insert(entries.len(), Some(provider.clone()));
        }
        entries.extend(models.iter().cloned());
    }
    if let Some(i) = current
        .as_ref()
        .and_then(|k| entries.iter().position(|entry| entry == k))
    {
        entries[..=i].rotate_right(1);
    }
    let list = Rc::new(CatalogList {
        source,
        all_count: model_index.len(),
        model_index,
        starred: s.app.favorite_models.clone(),
        scope,
        query: query.to_owned(),
        quick,
        current,
        scoped_count,
        starred_count,
        has_scoped: scoped_count > 0,
        favorites,
        groups,
        all_has_matches: scope == PickerScope::Scoped && entries.is_empty() && all_has_matches,
        row_ids: entries.iter().map(row_key).collect(),
        positions: entries
            .iter()
            .cloned()
            .enumerate()
            .map(|(i, key)| (key, i))
            .collect(),
        entries,
        headers,
    });
    slot.replace(Some(list.clone()));
    list
}
