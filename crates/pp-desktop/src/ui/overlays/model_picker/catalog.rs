use super::*;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::Rc;

const EAGER_LIMIT: usize = 32;

#[derive(Default)]
pub(crate) struct CatalogCache(RefCell<Option<Rc<CatalogList>>>);

impl CatalogCache {
    pub(crate) fn clear(&self) {
        self.0.take();
    }

    pub(super) fn has_scoped(&self, models: &pp_state::ModelCatalog) -> bool {
        self.0
            .borrow()
            .as_ref()
            .filter(|c| c.source.same_snapshot(models))
            .map_or_else(
                || models.iter().any(|m| m.scoped == Some(true)),
                |c| c.source_scoped,
            )
    }

    pub(super) fn lookup(&self, key: &ModelKey) -> Option<usize> {
        self.0.borrow().as_ref()?.model_index.get(key).copied()
    }
}

pub(super) struct CatalogList {
    source: pp_state::ModelCatalog,
    source_scoped: bool,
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
    row_version: u64,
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
            && self.source.same_snapshot(&s.app.models)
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
        s: &DesktopState,
        k: &Kit,
        selected: Option<&ModelKey>,
        estimate: f32,
        render: impl Fn(&DesktopState, &ModelKey, bool, (usize, usize)) -> El + 'static,
    ) -> El {
        let count = self.entries.len();
        if !self.windowed() {
            let mut list = col()
                .key("model-picker-list")
                .role("listbox")
                .label("Models")
                .w_full()
                .min_w(0.0);
            for (i, key) in self.entries.iter().enumerate() {
                list = list.child(render(s, key, selected == Some(key), (i + 1, count)));
            }
            return list;
        }
        let prefix = if self.quick {
            "quick-model"
        } else {
            "compare-model"
        };
        let pinned = selected.and_then(|key| self.position(key));
        let keys = self.clone();
        let rows = self.clone();
        let design = k.ext::<pp_design::DesignTokens>();
        pp_design::VirtualList::new(prefix, "Models", count, estimate)
            .role("listbox")
            .inline(true)
            .gap(0.0)
            .version(self.row_version)
            .pinned_index(pinned)
            .overscan(0.5, 0.2)
            .build_with_state(
                s,
                pp_design::Ds::new(k, &design),
                move |_, i| keys.row_ids[i].clone().into(),
                move |s, i| {
                    let stop = pinned == Some(i);
                    let item = rows.item(s, i, stop, &render);
                    if stop {
                        // The pin owns the slot key. Keep the option, press intent and inline
                        // group heading keys on their original children.
                        col().w_full().min_w(0.0).child(item)
                    } else {
                        item
                    }
                },
            )
            .key("model-picker-list")
    }

    fn item(
        &self,
        s: &DesktopState,
        i: usize,
        stop: bool,
        render: &impl Fn(&DesktopState, &ModelKey, bool, (usize, usize)) -> El,
    ) -> El {
        let option = render(s, &self.entries[i], stop, (i + 1, self.entries.len()));
        // Rune cannot keep a header sticky across a pin. Attach it to the first option.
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
    let source = s.app.models.clone();
    let mut model_index = HashMap::with_capacity(s.app.models.len());
    let mut favorites = Vec::new();
    let mut groups: Vec<(String, Vec<ModelKey>)> = Vec::new();
    let mut provider_indices = HashMap::new();
    let mut source_scoped = false;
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
        source_scoped |= scoped;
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
    // Compute the producer revision only when the ordered catalog changes, not per frame.
    let row_ids: Vec<_> = entries
        .iter()
        .map(|key| format!("slot-{}", row_key(key)))
        .collect();
    let mut revision = DefaultHasher::new();
    row_ids.hash(&mut revision);
    let list = Rc::new(CatalogList {
        source,
        source_scoped,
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
        row_ids,
        row_version: revision.finish(),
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
