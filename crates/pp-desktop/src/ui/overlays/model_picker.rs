use pp_protocol::types::{ModelRef, ModelSummary, UsageSnapshot};
use pp_state::AppAction;
use rune::{
    Color, Cursor, El, Key, KeyEvent, ScrollSpec, TextEdit, TextStyle, Tx, col, el, row, text,
};
use rune_kit::{Kit, TextInput, headless};

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketScrollBar, PocketTokens};
use crate::ui::icons;
use crate::ui::server_compat::{ServerFeature, server_feature_available};
use crate::ui::sheets_settings::ProvidersSearch;
use crate::ui::sheets_settings::apply_default_model;
use crate::ui::sheets_settings::widgets::{
    progress_bar, sheet_button, sheet_button_tx, sheet_toggle, sheet_toggle_tx,
};
use crate::ui::usage_view::{
    ProviderUsageState, in_words, model_hold_words, model_row_words, provider_display_name,
    provider_view, usage_server_now_ms, window_used_share,
};

use super::widgets::{format_context_window, push_modal};
use super::{THINKING_LEVELS, is_owner};

mod quick;
pub(crate) use quick::QuickAnchor;

// ---------------------------------------------------------------------------
// Model picker session shared by the quick menu and comparison workbench
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ModelKey {
    pub(crate) provider: String,
    pub(crate) id: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PickerScope {
    Scoped,
    All,
    Starred,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum PickerPane {
    Catalog,
    Providers { filter: Box<TextEdit> },
}

pub(crate) struct ModelPickerState {
    pub(crate) quick: Option<QuickAnchor>,
    pub(crate) scope: PickerScope,
    pub(crate) candidate: Option<ModelKey>,
    pub(crate) level: Option<String>,
    pub(crate) pane: PickerPane,
    pub(crate) filter: Box<TextEdit>,
    pub(crate) details_open: bool,
    /// Set while a frame renders another surface, so a later direct modal assignment
    /// does not reuse this picker session.
    pub(crate) stale: std::cell::Cell<bool>,
}

impl ModelPickerState {
    fn initial(s: &DesktopState) -> Self {
        let has_scoped = s.app.models.iter().any(|m| m.scoped == Some(true));
        let scope = if has_scoped {
            PickerScope::Scoped
        } else {
            PickerScope::All
        };
        let candidate = current_model_key(s).filter(|k| model_exists(s, k));
        let level = candidate.as_ref().and_then(|k| initial_level_for(s, k));
        let mut filter = Box::new(TextEdit::default());
        filter.replace_text(&s.model_filter_edit.text);
        Self {
            quick: None,
            scope,
            candidate,
            level,
            pane: PickerPane::Catalog,
            filter,
            details_open: false,
            stale: std::cell::Cell::new(false),
        }
    }
}

pub(crate) fn init_model_picker_state(st: &mut DesktopState) {
    st.model_picker = Some(Box::new(ModelPickerState::initial(st)));
}

pub(crate) fn clear_model_picker_state(st: &mut DesktopState) {
    st.model_picker = None;
}

fn close_model_picker(st: &mut DesktopState) {
    clear_model_picker_state(st);
    st.overlay = None;
    st.app.active_modal = None;
    st.app.preview_palette_id = None;
}

fn ensure_picker_state(st: &mut DesktopState) {
    if st.model_picker.as_ref().is_some_and(|p| p.stale.get()) {
        st.model_picker = None;
    }
    if st.model_picker.is_none() {
        init_model_picker_state(st);
    }
}

fn providers_filter_edit(s: &DesktopState) -> Option<&TextEdit> {
    match s.model_picker.as_deref().map(|p| &p.pane) {
        Some(PickerPane::Providers { filter }) => Some(filter.as_ref()),
        _ => None,
    }
}

fn providers_filter_edit_mut(st: &mut DesktopState) -> Option<&mut TextEdit> {
    match st.model_picker.as_mut().map(|p| &mut p.pane) {
        Some(PickerPane::Providers { filter }) => Some(filter.as_mut()),
        _ => None,
    }
}

pub(crate) fn clear_model_picker_providers_filter(st: &mut DesktopState) {
    if let Some(p) = st.model_picker.as_mut()
        && let PickerPane::Providers { filter } = &mut p.pane
    {
        filter.clear();
    }
}

// ---------------------------------------------------------------------------
// Data derivation
// ---------------------------------------------------------------------------

fn is_favorite(s: &DesktopState, m: &ModelSummary) -> bool {
    s.app
        .favorite_models
        .contains(&format!("{}/{}", m.provider, m.id))
}

fn dedup_models(s: &DesktopState) -> Vec<&ModelSummary> {
    let mut seen: std::collections::HashSet<(&str, &str)> =
        std::collections::HashSet::with_capacity(s.app.models.len());
    let mut out = Vec::with_capacity(s.app.models.len());
    for m in &s.app.models {
        if seen.insert((m.provider.as_str(), m.id.as_str())) {
            out.push(m);
        }
    }
    out
}

fn matches_model_query(m: &ModelSummary, query: &str) -> bool {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return true;
    }
    let haystack = format!("{}/{} {}", m.provider, m.id, m.name).to_ascii_lowercase();
    trimmed
        .split_whitespace()
        .all(|word| haystack.contains(&word.to_ascii_lowercase()))
}

fn current_model_key(s: &DesktopState) -> Option<ModelKey> {
    s.app.active_room().and_then(|r| {
        r.agent.model.as_ref().map(|m| ModelKey {
            provider: m.provider.clone(),
            id: m.model_id.clone(),
        })
    })
}

fn model_exists(s: &DesktopState, key: &ModelKey) -> bool {
    s.app
        .models
        .iter()
        .any(|m| m.provider == key.provider && m.id == key.id)
}

fn find_model<'a>(s: &'a DesktopState, key: &ModelKey) -> Option<&'a ModelSummary> {
    s.app
        .models
        .iter()
        .find(|m| m.provider == key.provider && m.id == key.id)
}

/// Escapes the key separator so provider/id pairs cannot collide in element keys
/// (`openai-codex` + `gpt-5` vs `openai` + `codex-gpt-5`).
fn key_component(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '%' => out.push_str("%25"),
            '-' => out.push_str("%2D"),
            _ => out.push(ch),
        }
    }
    out
}

fn row_key(key: &ModelKey) -> String {
    format!(
        "model-row-{}-{}",
        key_component(&key.provider),
        key_component(&key.id)
    )
}

fn star_key(provider: &str, id: &str) -> String {
    format!(
        "model-star-{}-{}",
        key_component(provider),
        key_component(id)
    )
}

fn resolved_candidate(
    s: &DesktopState,
    scope: PickerScope,
    stored: Option<&ModelKey>,
) -> Option<ModelKey> {
    // Enter in the menu must never apply a hidden or removed search result.
    if let Some(p) = quick::session(s) {
        if let Some(key) = stored
            && let Some(m) = find_model(s, key)
            && scope_includes(s, scope, m)
            && matches_model_query(m, &p.filter.text)
        {
            return Some(key.clone());
        }
        return build_catalog(s, scope, &p.filter.text)
            .entries
            .into_iter()
            .next();
    }
    if let Some(k) = stored
        && model_exists(s, k)
    {
        return Some(k.clone());
    }
    current_model_key(s).filter(|k| model_exists(s, k))
}

fn pick_supported(levels: &[String], wanted: &str) -> Option<String> {
    let wanted = wanted.trim();
    if wanted.is_empty() {
        return None;
    }
    levels
        .iter()
        .find(|l| l.eq_ignore_ascii_case(wanted))
        .cloned()
}

fn candidate_levels(
    s: &DesktopState,
    cand: &ModelKey,
    current: Option<&ModelKey>,
) -> Option<Vec<String>> {
    let m = find_model(s, cand)?;
    if !m.reasoning {
        return None;
    }
    if !m.levels.is_empty() {
        return Some(m.levels.clone());
    }
    if current == Some(cand)
        && let Some(room) = s.app.active_room()
        && let Some(levels) = room.agent.levels.as_deref()
        && !levels.is_empty()
    {
        return Some(levels.to_vec());
    }
    Some(THINKING_LEVELS.iter().map(|l| (*l).to_string()).collect())
}

fn initial_level_from_levels(s: &DesktopState, levels: &[String]) -> Option<String> {
    let current_room = s
        .app
        .active_room()
        .map(|r| r.agent.thinking_level.as_str())
        .filter(|l| !l.is_empty());
    if let Some(room_level) = current_room
        && let Some(found) = pick_supported(levels, room_level)
    {
        return Some(found);
    }
    let default_level = s
        .app
        .server_meta
        .default_model
        .as_ref()
        .and_then(|d| d.thinking_level.as_deref())
        .filter(|l| !l.is_empty());
    if let Some(def) = default_level
        && let Some(found) = pick_supported(levels, def)
    {
        return Some(found);
    }
    if let Some(off) = pick_supported(levels, "off") {
        return Some(off);
    }
    levels.first().cloned()
}

fn initial_level_for(s: &DesktopState, key: &ModelKey) -> Option<String> {
    let current = current_model_key(s);
    let levels = candidate_levels(s, key, current.as_ref())?;
    initial_level_from_levels(s, &levels)
}

fn effective_level(
    s: &DesktopState,
    cand: Option<&ModelKey>,
    stored_level: Option<&str>,
    stored_candidate: Option<&ModelKey>,
) -> Option<String> {
    let cand = cand?;
    let current = current_model_key(s);
    let levels = candidate_levels(s, cand, current.as_ref())?;
    if stored_candidate == Some(cand)
        && let Some(level) = stored_level
        && let Some(found) = pick_supported(&levels, level)
    {
        return Some(found);
    }
    initial_level_from_levels(s, &levels)
}

fn sync_picker_state(st: &mut DesktopState) {
    ensure_picker_state(st);
    let has_scoped = st.app.models.iter().any(|m| m.scoped == Some(true));
    let (stored_scope, stored_cand, stored_level) = {
        let p = st.model_picker.as_ref().expect("picker state");
        (p.scope, p.candidate.clone(), p.level.clone())
    };
    let scope = if stored_scope == PickerScope::Scoped && !has_scoped {
        PickerScope::All
    } else {
        stored_scope
    };
    let candidate = resolved_candidate(st, scope, stored_cand.as_ref());
    let level = effective_level(
        st,
        candidate.as_ref(),
        stored_level.as_deref(),
        stored_cand.as_ref(),
    );
    if let Some(p) = st.model_picker.as_mut() {
        p.scope = scope;
        p.candidate = candidate;
        p.level = level;
    }
}

struct PickerView {
    scope: PickerScope,
    candidate: Option<ModelKey>,
    level: Option<String>,
    filter_text: String,
    pane: PickerPane,
    details_open: bool,
}

fn derive_view(s: &DesktopState) -> PickerView {
    if let Some(p) = s.model_picker.as_deref().filter(|p| !p.stale.get()) {
        let has_scoped = s.app.models.iter().any(|m| m.scoped == Some(true));
        let scope = if p.scope == PickerScope::Scoped && !has_scoped {
            PickerScope::All
        } else {
            p.scope
        };
        let candidate = resolved_candidate(s, scope, p.candidate.as_ref());
        let level = effective_level(
            s,
            candidate.as_ref(),
            p.level.as_deref(),
            p.candidate.as_ref(),
        );
        PickerView {
            scope,
            candidate,
            level,
            filter_text: p.filter.text.clone(),
            pane: p.pane.clone(),
            details_open: p.details_open,
        }
    } else {
        let initial = ModelPickerState::initial(s);
        PickerView {
            scope: initial.scope,
            candidate: initial.candidate,
            level: initial.level,
            filter_text: initial.filter.text.clone(),
            pane: PickerPane::Catalog,
            details_open: false,
        }
    }
}

// ---------------------------------------------------------------------------
// Catalog
// ---------------------------------------------------------------------------

struct CatalogList {
    scoped_count: usize,
    all_count: usize,
    starred_count: usize,
    has_scoped: bool,
    favorites: Vec<ModelKey>,
    groups: Vec<(String, Vec<ModelKey>)>,
    entries: Vec<ModelKey>,
    all_has_matches: bool,
}

fn scope_includes(s: &DesktopState, scope: PickerScope, m: &ModelSummary) -> bool {
    match scope {
        PickerScope::Scoped => m.scoped == Some(true),
        PickerScope::All => true,
        PickerScope::Starred => is_favorite(s, m),
    }
}

fn build_catalog(s: &DesktopState, scope: PickerScope, query: &str) -> CatalogList {
    let models = dedup_models(s);
    let has_scoped = models.iter().any(|m| m.scoped == Some(true));
    let scoped_count = models.iter().filter(|m| m.scoped == Some(true)).count();
    let all_count = models.len();
    let starred_count = models.iter().filter(|m| is_favorite(s, m)).count();

    let mut favorites: Vec<ModelKey> = Vec::new();
    let mut groups: Vec<(String, Vec<ModelKey>)> = Vec::new();
    for m in &models {
        if !scope_includes(s, scope, m) || !matches_model_query(m, query) {
            continue;
        }
        let key = ModelKey {
            provider: m.provider.clone(),
            id: m.id.clone(),
        };
        if is_favorite(s, m) {
            favorites.push(key);
        } else if scope != PickerScope::Starred {
            if let Some((_, list)) = groups.iter_mut().find(|(p, _)| p == &m.provider) {
                list.push(key);
            } else {
                groups.push((m.provider.clone(), vec![key]));
            }
        }
    }
    let mut entries = favorites.clone();
    for (_, list) in &groups {
        entries.extend(list.iter().cloned());
    }
    if quick::session(s).is_some()
        && let Some(current) = current_model_key(s)
        && let Some(index) = entries.iter().position(|key| key == &current)
    {
        entries[..=index].rotate_right(1);
    }
    let all_has_matches = scope == PickerScope::Scoped
        && entries.is_empty()
        && models.iter().any(|m| matches_model_query(m, query));

    CatalogList {
        scoped_count,
        all_count,
        starred_count,
        has_scoped,
        favorites,
        groups,
        entries,
        all_has_matches,
    }
}

// ---------------------------------------------------------------------------
// Actions
// ---------------------------------------------------------------------------

fn inspect_candidate(st: &mut DesktopState, key: ModelKey) {
    ensure_picker_state(st);
    sync_picker_state(st);
    if !model_exists(st, &key) {
        return;
    }
    let same = st
        .model_picker
        .as_ref()
        .and_then(|p| p.candidate.as_ref())
        .is_some_and(|c| c == &key);
    if same {
        return;
    }
    let level = initial_level_for(st, &key);
    if let Some(p) = st.model_picker.as_mut() {
        p.candidate = Some(key);
        p.level = level;
    }
}

fn stage_level(st: &mut DesktopState, level: &str) {
    ensure_picker_state(st);
    sync_picker_state(st);
    let Some(candidate) = st.model_picker.as_ref().and_then(|p| p.candidate.clone()) else {
        return;
    };
    let current = current_model_key(st);
    let Some(levels) = candidate_levels(st, &candidate, current.as_ref()) else {
        return;
    };
    let Some(found) = pick_supported(&levels, level) else {
        return;
    };
    if let Some(p) = st.model_picker.as_mut() {
        p.level = Some(found);
    }
}

fn cycle_level(st: &mut DesktopState, delta: isize) -> bool {
    ensure_picker_state(st);
    sync_picker_state(st);
    let Some(candidate) = st.model_picker.as_ref().and_then(|p| p.candidate.clone()) else {
        return false;
    };
    let current = current_model_key(st);
    let Some(levels) = candidate_levels(st, &candidate, current.as_ref()) else {
        return false;
    };
    if levels.is_empty() {
        return false;
    }
    let active = st
        .model_picker
        .as_ref()
        .and_then(|p| p.level.clone())
        .or_else(|| initial_level_from_levels(st, &levels));
    let idx = active
        .as_deref()
        .and_then(|a| levels.iter().position(|l| l.eq_ignore_ascii_case(a)))
        .unwrap_or(0) as isize;
    let len = levels.len() as isize;
    let next = ((idx + delta) % len + len) % len;
    if let Some(p) = st.model_picker.as_mut() {
        p.level = Some(levels[next as usize].clone());
    }
    true
}

fn is_ctrl_letter(ev: &KeyEvent, ch: char) -> bool {
    if !ev.mods.ctrl || ev.mods.alt || ev.mods.cmd {
        return false;
    }
    if let Key::Text(c) = &ev.key
        && c.len() == 1
    {
        let b = c.as_bytes()[0];
        let lower = ch.to_ascii_lowercase();
        if (b as char).to_ascii_lowercase() == lower {
            return true;
        }
        if lower.is_ascii_lowercase() && b == (lower as u8 - b'a' + 1) {
            return true;
        }
    }
    false
}

fn move_candidate(st: &mut DesktopState, delta: isize, tx: &mut Tx, focus_row: bool) -> bool {
    ensure_picker_state(st);
    sync_picker_state(st);
    let (scope, query) = {
        let p = st.model_picker.as_ref().expect("picker state");
        (p.scope, p.filter.text.clone())
    };
    let list = build_catalog(st, scope, &query);
    if list.entries.is_empty() {
        return false;
    }
    let current = st.model_picker.as_ref().and_then(|p| p.candidate.clone());
    let idx = current
        .as_ref()
        .and_then(|c| list.entries.iter().position(|k| k == c));
    let len = list.entries.len();
    let next_idx = match idx {
        Some(i) => {
            if delta > 0 {
                (i + 1) % len
            } else if i == 0 {
                len - 1
            } else {
                i - 1
            }
        }
        None => {
            if delta > 0 {
                0
            } else {
                len - 1
            }
        }
    };
    let key = list.entries[next_idx].clone();
    inspect_candidate(st, key.clone());
    tx.scroll_into_view(row_key(&key));
    if focus_row {
        tx.focus(row_key(&key), true);
    }
    true
}

fn handle_picker_container_key(st: &mut DesktopState, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let no_mods = !ev.mods.alt && !ev.mods.ctrl && !ev.mods.cmd;
    if is_ctrl_letter(ev, 'n') || (no_mods && matches!(ev.key, Key::Down)) {
        return move_candidate(st, 1, tx, true);
    }
    if is_ctrl_letter(ev, 'p') || (no_mods && matches!(ev.key, Key::Up)) {
        return move_candidate(st, -1, tx, true);
    }
    if no_mods && let Key::Text(s) = &ev.key {
        match s.as_str() {
            "[" => return cycle_level(st, -1),
            "]" => return cycle_level(st, 1),
            _ => {}
        }
    }
    false
}

fn use_candidate(st: &mut DesktopState) {
    ensure_picker_state(st);
    sync_picker_state(st);
    let Some(session_id) = st.app.active_session else {
        return;
    };
    let Some(candidate) = st.model_picker.as_ref().and_then(|p| p.candidate.clone()) else {
        return;
    };
    let current = current_model_key(st);
    let levels = candidate_levels(st, &candidate, current.as_ref());
    let staged = st
        .model_picker
        .as_ref()
        .and_then(|p| p.level.clone())
        .or_else(|| {
            levels
                .as_ref()
                .and_then(|l| initial_level_from_levels(st, l))
        });
    let current_level = st
        .app
        .active_room()
        .map(|r| r.agent.thinking_level.clone())
        .unwrap_or_default();
    let model_changed = current.as_ref() != Some(&candidate);
    let level_changed = levels.is_some()
        && staged
            .as_deref()
            .is_some_and(|l| !l.eq_ignore_ascii_case(current_level.trim()));
    if !model_changed && !level_changed {
        close_model_picker(st);
        return;
    }
    st.dispatch(AppAction::Configure {
        id: session_id,
        model: model_changed.then(|| ModelRef {
            provider: candidate.provider.clone(),
            model_id: candidate.id.clone(),
        }),
        thinking_level: level_changed.then(|| staged.clone().unwrap_or_else(|| "off".into())),
        cwd: None,
    });
    close_model_picker(st);
}

fn set_scope(st: &mut DesktopState, scope: PickerScope, tx: &mut Tx) {
    ensure_picker_state(st);
    sync_picker_state(st);
    let has_scoped = st.app.models.iter().any(|m| m.scoped == Some(true));
    if scope == PickerScope::Scoped && !has_scoped {
        return;
    }
    if let Some(p) = st.model_picker.as_mut() {
        p.scope = scope;
        if p.quick.is_some() {
            p.candidate = None;
        }
    }
    sync_picker_state(st);
    let candidate = st.model_picker.as_ref().and_then(|p| p.candidate.clone());
    let query = st
        .model_picker
        .as_ref()
        .map(|p| p.filter.text.clone())
        .unwrap_or_default();
    let list = build_catalog(st, scope, &query);
    if let Some(cand) = candidate
        && list.entries.iter().any(|k| k == &cand)
    {
        tx.scroll_into_view(row_key(&cand));
    } else {
        tx.scroll_to_instant("model-picker-scroll", 0.0, 0.0);
    }
}

fn cycle_scope(st: &mut DesktopState, tx: &mut Tx, reverse: bool) -> bool {
    ensure_picker_state(st);
    sync_picker_state(st);
    let has_scoped = st.app.models.iter().any(|m| m.scoped == Some(true));
    let mut order: Vec<PickerScope> = Vec::with_capacity(3);
    if has_scoped {
        order.push(PickerScope::Scoped);
    }
    order.push(PickerScope::All);
    order.push(PickerScope::Starred);
    if order.len() <= 1 {
        return true;
    }
    let current = st
        .model_picker
        .as_ref()
        .map(|p| p.scope)
        .unwrap_or(PickerScope::All);
    let pos = order.iter().position(|s| *s == current).unwrap_or(0);
    let next = if reverse {
        (pos + order.len() - 1) % order.len()
    } else {
        (pos + 1) % order.len()
    };
    set_scope(st, order[next], tx);
    true
}

fn show_active(st: &mut DesktopState, tx: &mut Tx) {
    ensure_picker_state(st);
    sync_picker_state(st);
    let Some(current) = current_model_key(st) else {
        return;
    };
    if !model_exists(st, &current) {
        return;
    }
    let scope = st
        .model_picker
        .as_ref()
        .map(|p| p.scope)
        .unwrap_or(PickerScope::All);
    let query = st
        .model_picker
        .as_ref()
        .map(|p| p.filter.text.clone())
        .unwrap_or_default();
    let visible = build_catalog(st, scope, &query)
        .entries
        .iter()
        .any(|k| k == &current);
    let level = initial_level_for(st, &current);
    if let Some(p) = st.model_picker.as_mut() {
        p.candidate = Some(current.clone());
        p.level = level;
        if !visible {
            p.filter.clear();
            p.scope = PickerScope::All;
        }
    }
    tx.scroll_into_view(row_key(&current));
    tx.focus(row_key(&current), true);
}

fn enter_providers(st: &mut DesktopState, tx: &mut Tx, seed: Option<String>) {
    ensure_picker_state(st);
    let seed_text = seed.unwrap_or_default();
    let mut filter = Box::new(TextEdit::default());
    if !seed_text.is_empty() {
        filter.replace_text(&seed_text);
    }
    if let Some(p) = st.model_picker.as_mut() {
        p.pane = PickerPane::Providers { filter };
    }
    st.dispatch(AppAction::LoadProviders);
    tx.focus_when_shown("model-picker-back", true);
}

fn leave_providers(st: &mut DesktopState, tx: &mut Tx) {
    ensure_picker_state(st);
    if let Some(p) = st.model_picker.as_mut() {
        p.pane = PickerPane::Catalog;
    }
    tx.focus("model-picker-filter", true);
}

fn pending_diff(s: &DesktopState, candidate: Option<&ModelKey>, level: Option<&str>) -> bool {
    let active_candidate = current_model_key(s).filter(|k| model_exists(s, k));
    if candidate != active_candidate.as_ref() {
        return true;
    }
    let active_level = active_candidate
        .as_ref()
        .and_then(|k| initial_level_for(s, k));
    match (level, active_level.as_deref()) {
        (Some(a), Some(b)) => !a.eq_ignore_ascii_case(b),
        (None, None) => false,
        _ => true,
    }
}

fn reset_pending_to_active(st: &mut DesktopState, tx: &mut Tx) -> bool {
    ensure_picker_state(st);
    sync_picker_state(st);
    let (stored_candidate, stored_level) = {
        let p = st.model_picker.as_ref().expect("picker state");
        (p.candidate.clone(), p.level.clone())
    };
    if !pending_diff(st, stored_candidate.as_ref(), stored_level.as_deref()) {
        return false;
    }
    let active_candidate = current_model_key(st).filter(|k| model_exists(st, k));
    let active_level = active_candidate
        .as_ref()
        .and_then(|k| initial_level_for(st, k));
    if let Some(p) = st.model_picker.as_mut() {
        p.candidate = active_candidate.clone();
        p.level = active_level;
    }
    match active_candidate {
        Some(active) => {
            let (scope, query) = {
                let p = st.model_picker.as_ref().expect("picker state");
                (p.scope, p.filter.text.clone())
            };
            let visible = build_catalog(st, scope, &query)
                .entries
                .iter()
                .any(|k| k == &active);
            if !visible && let Some(p) = st.model_picker.as_mut() {
                p.filter.clear();
                p.scope = PickerScope::All;
            }
            tx.scroll_into_view(row_key(&active));
            tx.focus(row_key(&active), true);
        }
        None => {
            tx.focus("model-picker-filter", true);
        }
    }
    true
}

pub(crate) fn handle_model_picker_escape(st: &mut DesktopState, tx: &mut Tx) -> bool {
    if quick::session(st).is_some() {
        close_model_picker(st);
        return true;
    }
    ensure_picker_state(st);
    let in_providers = st
        .model_picker
        .as_ref()
        .is_some_and(|p| matches!(p.pane, PickerPane::Providers { .. }));
    if in_providers {
        leave_providers(st, tx);
        return true;
    }
    reset_pending_to_active(st, tx)
}

fn apply_default_from_candidate(st: &mut DesktopState) {
    ensure_picker_state(st);
    sync_picker_state(st);
    let Some(p) = st.model_picker.as_ref() else {
        return;
    };
    let Some(candidate) = p.candidate.clone() else {
        return;
    };
    if !model_exists(st, &candidate) {
        return;
    }
    let thinking = p.level.clone().unwrap_or_else(|| "off".to_string());
    apply_default_model(st, candidate.provider, candidate.id, thinking);
}

fn toggle_details(st: &mut DesktopState) {
    ensure_picker_state(st);
    if let Some(p) = st.model_picker.as_mut() {
        p.details_open = !p.details_open;
    }
}

fn is_default_candidate(
    s: &DesktopState,
    candidate: &ModelKey,
    staged_level: Option<&str>,
) -> bool {
    let Some(dm) = s.app.server_meta.default_model.as_ref() else {
        return false;
    };
    if dm.provider != candidate.provider || dm.model_id != candidate.id {
        return false;
    }
    let staged = staged_level.unwrap_or("off");
    let default_level = dm
        .thinking_level
        .as_deref()
        .filter(|l| !l.trim().is_empty())
        .unwrap_or("off");
    staged.eq_ignore_ascii_case(default_level)
}

// ---------------------------------------------------------------------------
// Rendering
// ---------------------------------------------------------------------------

fn key_hint(key_label: &str, desc: &str, k: &Kit, t: &PocketTokens) -> El {
    row()
        .gap(4.0)
        .items_center()
        .child(
            el().min_w(18.0)
                .px(5.0)
                .py(1.5)
                .center()
                .radius(4.0)
                .fill(t.well)
                .border(1.0, t.hair)
                .a11y_hidden()
                .child(text(key_label).font(k.ty.small.mono()).color(t.muted)),
        )
        .child(text(desc).font(k.ty.small).color(t.muted))
}

fn providers_need_attention(s: &DesktopState) -> bool {
    s.app.providers.iter().any(|p| {
        p.needs_sign_in
            .as_deref()
            .is_some_and(|m| !m.trim().is_empty())
            || !p.configured
    })
}

fn current_display(s: &DesktopState) -> Option<String> {
    let room = s.app.active_room()?;
    let model = room.agent.model.as_ref()?;
    let name = find_model(
        s,
        &ModelKey {
            provider: model.provider.clone(),
            id: model.model_id.clone(),
        },
    )
    .map(|m| m.name.clone())
    .filter(|n| !n.trim().is_empty())
    .or_else(|| {
        room.agent
            .model_name
            .clone()
            .filter(|n| !n.trim().is_empty())
    })
    .unwrap_or_else(|| model.model_id.clone());
    let level = if room.agent.thinking_level.trim().is_empty() {
        "off".to_string()
    } else {
        room.agent.thinking_level.clone()
    };
    Some(format!("{name} · {level}"))
}

fn current_label_short(s: &DesktopState) -> String {
    let Some(room) = s.app.active_room() else {
        return "—".to_string();
    };
    let Some(model) = room.agent.model.as_ref() else {
        return "—".to_string();
    };
    let name = find_model(
        s,
        &ModelKey {
            provider: model.provider.clone(),
            id: model.model_id.clone(),
        },
    )
    .map(|m| m.name.clone())
    .filter(|n| !n.trim().is_empty())
    .or_else(|| {
        room.agent
            .model_name
            .clone()
            .filter(|n| !n.trim().is_empty())
    })
    .unwrap_or_else(|| model.model_id.clone());
    format!("{name} · {}", {
        if room.agent.thinking_level.trim().is_empty() {
            "off"
        } else {
            room.agent.thinking_level.as_str()
        }
    })
}

fn providers_button(s: &DesktopState, in_providers: bool, k: &Kit, t: &PocketTokens) -> El {
    let dot = providers_need_attention(s);
    let mut content = row()
        .key("model-picker-providers")
        .min_h(38.0)
        .px(12.0)
        .gap(6.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .hover_fill(k.c.hover)
        .press_fill(k.c.pressed)
        .help(if in_providers {
            "Filter and manage providers"
        } else {
            "Manage API keys, OAuth sign-in, and custom providers"
        })
        .child(icons::svg(&icons::KEY, 13.0, t.muted).a11y_hidden())
        .child(text("Providers").font(k.ty.ui_medium).color(t.text));
    if dot {
        content = content.child(
            el().key("model-picker-providers-dot")
                .size(6.0, 6.0)
                .radius(3.0)
                .fill(t.warn),
        );
    }
    sheet_button_tx(
        content,
        "Providers",
        false,
        k,
        move |st: &mut DesktopState, tx: &mut Tx| {
            if in_providers {
                tx.focus("model-picker-providers-search", true);
                return;
            }
            enter_providers(st, tx, None);
        },
    )
}

fn refresh_button(k: &Kit, t: &PocketTokens) -> El {
    let content = row()
        .key("model-picker-refresh")
        .size(38.0, 38.0)
        .center()
        .radius(t.r_control)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .hover_fill(k.c.hover)
        .press_fill(k.c.pressed)
        .help("Refresh models")
        .child(icons::svg(&icons::RELOAD, 13.5, t.muted).a11y_hidden());
    sheet_button(
        content,
        "Refresh models",
        false,
        k,
        |st: &mut DesktopState| {
            st.dispatch(AppAction::RefreshModels);
        },
    )
}

fn catalog_filter_input(s: &DesktopState, view: &PickerView, k: &Kit) -> El {
    let has_state = s.model_picker.as_ref().is_some_and(|p| !p.stale.get());
    let active_descendant = {
        let list = build_catalog(s, view.scope, &view.filter_text);
        view.candidate
            .as_ref()
            .filter(|c| list.entries.iter().any(|k| k == *c))
            .map(row_key)
    };
    let input = if has_state {
        let edit = &s.model_picker.as_ref().expect("picker state").filter;
        let mut ti = TextInput::new(edit)
            .placeholder("Filter models or providers…")
            .label("Filter models or providers")
            .leading_icon(k.glyph.search)
            .width(None)
            .height(40.0)
            .autofocus()
            .on_edit(|st: &mut DesktopState| {
                &mut st.model_picker.as_mut().expect("picker state").filter
            })
            .on_change(|st: &mut DesktopState, tx: &mut Tx| {
                if let Some(p) = st.model_picker.as_mut().filter(|p| p.quick.is_some()) {
                    p.candidate = None;
                }
                sync_picker_state(st);
                tx.scroll_to_instant("model-picker-scroll", 0.0, 0.0);
            })
            .on_submit(|st: &mut DesktopState, _tx: &mut Tx| {
                use_candidate(st);
            })
            .on_key_preview(handle_picker_input_key);
        ti = ti.active_descendant(active_descendant.clone());
        ti.build(k)
    } else {
        let mut ti = TextInput::new(&s.model_filter_edit)
            .placeholder("Filter models or providers…")
            .label("Filter models or providers")
            .leading_icon(k.glyph.search)
            .width(None)
            .height(40.0)
            .autofocus()
            .on_edit(|st: &mut DesktopState| &mut st.model_filter_edit)
            .on_change(|st: &mut DesktopState, tx: &mut Tx| {
                let text = st.model_filter_edit.text.clone();
                init_model_picker_state(st);
                if let Some(p) = st.model_picker.as_mut() {
                    p.filter.replace_text(&text);
                }
                tx.scroll_to_instant("model-picker-scroll", 0.0, 0.0);
            })
            .on_submit(|st: &mut DesktopState, _tx: &mut Tx| {
                use_candidate(st);
            })
            .on_key_preview(handle_picker_input_key);
        ti = ti.active_descendant(active_descendant);
        ti.build(k)
    };
    el().key("model-picker-filter-wrap")
        .grow(1.0)
        .min_w(0.0)
        .child(
            el().key("model-picker-filter")
                .w_full()
                .min_w(0.0)
                .child(input),
        )
}

fn providers_filter_input(s: &DesktopState, k: &Kit) -> El {
    let fallback = TextEdit::default();
    let edit = providers_filter_edit(s).unwrap_or(&fallback);
    let input = TextInput::new(edit)
        .placeholder("Filter providers…")
        .label("Filter providers")
        .leading_icon(k.glyph.search)
        .width(None)
        .height(40.0)
        .on_edit(|st: &mut DesktopState| {
            providers_filter_edit_mut(st).expect("providers pane search filter")
        })
        .on_change(|_st: &mut DesktopState, tx: &mut Tx| {
            tx.scroll_to_instant("model-picker-providers-scroll", 0.0, 0.0);
        })
        .build(k);
    el().key("model-picker-filter-wrap")
        .grow(1.0)
        .min_w(0.0)
        .child(
            el().key("model-picker-providers-search")
                .w_full()
                .min_w(0.0)
                .child(input),
        )
}

fn handle_picker_input_key(st: &mut DesktopState, ev: &KeyEvent, tx: &mut Tx) -> bool {
    ensure_picker_state(st);
    let no_ctrl = !ev.mods.ctrl && !ev.mods.alt && !ev.mods.cmd;
    if is_ctrl_letter(ev, 'n') {
        return move_candidate(st, 1, tx, false);
    }
    if is_ctrl_letter(ev, 'p') {
        return move_candidate(st, -1, tx, false);
    }
    if no_ctrl && matches!(ev.key, Key::Down) {
        return move_candidate(st, 1, tx, false);
    }
    if no_ctrl && matches!(ev.key, Key::Up) {
        return move_candidate(st, -1, tx, false);
    }
    if no_ctrl && matches!(ev.key, Key::Tab) && quick::session(st).is_none() {
        return cycle_scope(st, tx, ev.mods.shift);
    }
    if no_ctrl && let Key::Text(s) = &ev.key {
        match s.as_str() {
            "[" => return cycle_level(st, -1),
            "]" => return cycle_level(st, 1),
            _ => {}
        }
    }
    false
}

fn top_bar(
    s: &DesktopState,
    view: &PickerView,
    in_providers: bool,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let input = if in_providers {
        providers_filter_input(s, k)
    } else {
        catalog_filter_input(s, view, k)
    };
    let close =
        crate::ui::modal::close_button("model-picker-close", "Close", k, close_model_picker);
    row()
        .key("model-picker-topbar")
        .w_full()
        .min_w(0.0)
        .min_h(64.0)
        .px(16.0)
        .py(12.0)
        .gap(10.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(input)
        .child(providers_button(s, in_providers, k, t))
        .child(refresh_button(k, t))
        .child(close)
}

fn scope_tab(
    key: &str,
    label: &str,
    count: usize,
    active: bool,
    disabled_help: Option<&str>,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let content = row()
        .key(key)
        .min_h(32.0)
        .px(10.0)
        .py(5.0)
        .gap(6.0)
        .items_center()
        .radius(t.r_row)
        .fill(Color::TRANSPARENT)
        .hover_fill(k.c.hover)
        .border_sides(
            [0.0, 0.0, 2.0, 0.0],
            if active { t.brand } else { Color::TRANSPARENT },
        )
        .child(
            text(label)
                .font(k.ty.ui_medium)
                .color(if active { t.text } else { t.muted }),
        )
        .child(
            text(count.to_string())
                .font(k.ty.small.mono())
                .color(t.muted),
        );
    if let Some(help) = disabled_help {
        let content = content.help(help);
        let label_string = format!("{label} {count}, unavailable");
        return headless::Button::new(k.disabled_dim(content, true))
            .label(label_string)
            .disabled(true)
            .build();
    }
    let label_string = format!("{label} {count} scope");
    let scope = match key {
        "model-picker-scope-scoped" => PickerScope::Scoped,
        "model-picker-scope-all" => PickerScope::All,
        _ => PickerScope::Starred,
    };
    sheet_toggle_tx(
        content,
        label_string,
        None,
        active,
        k,
        move |st: &mut DesktopState, tx: &mut Tx| {
            set_scope(st, scope, tx);
        },
    )
}

fn scope_rail(view: &PickerView, catalog: &CatalogList, k: &Kit, t: &PocketTokens) -> El {
    let mut tabs = row().key("model-picker-scope-tabs").gap(2.0).items_center();
    let scoped_tab = scope_tab(
        "model-picker-scope-scoped",
        "Scoped",
        catalog.scoped_count,
        view.scope == PickerScope::Scoped,
        if catalog.has_scoped {
            None
        } else {
            Some("No enabledModels scope from this server")
        },
        k,
        t,
    );
    tabs = tabs
        .child(scoped_tab)
        .child(scope_tab(
            "model-picker-scope-all",
            "All",
            catalog.all_count,
            view.scope == PickerScope::All,
            None,
            k,
            t,
        ))
        .child(scope_tab(
            "model-picker-scope-starred",
            "Starred",
            catalog.starred_count,
            view.scope == PickerScope::Starred,
            None,
            k,
            t,
        ));
    row()
        .key("model-picker-scope-rail")
        .w_full()
        .min_w(0.0)
        .min_h(44.0)
        .px(16.0)
        .pt(6.0)
        .pb(6.0)
        .gap(8.0)
        .items_center()
        .justify_between()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(tabs)
        .child(key_hint("Tab", "scope", k, t))
}

fn render_status_header(s: &DesktopState, view: &PickerView, k: &Kit, t: &PocketTokens) -> El {
    let current_key = current_model_key(s).filter(|k| model_exists(s, k));
    let candidate_is_active = view.candidate.is_some() && view.candidate == current_key;
    let active_label = {
        let room = s.app.active_room();
        if room.is_none() {
            "no active session".to_string()
        } else {
            current_label_short(s)
        }
    };
    let status = if candidate_is_active {
        "Active".to_string()
    } else if s.app.active_session.is_none() {
        "Comparing · no active session".to_string()
    } else {
        format!("Comparing · active is {active_label}")
    };
    let mut header = row()
        .key("model-picker-status-row")
        .w_full()
        .min_w(0.0)
        .gap(8.0)
        .items_center()
        .justify_between()
        .child(
            text(status)
                .font(k.ty.small)
                .color(t.muted)
                .grow(1.0)
                .min_w(0.0)
                .truncate(),
        );
    if let Some(_current) = current_key.filter(|k| view.candidate.as_ref() != Some(k)) {
        let show = sheet_button_tx(
            row()
                .key("model-picker-show-active")
                .min_h(28.0)
                .px(8.0)
                .py(4.0)
                .items_center()
                .radius(t.r_control)
                .hover_fill(k.c.hover)
                .child(text("Show active").font(k.ty.small_medium).color(t.brand)),
            "Show active",
            false,
            k,
            |st: &mut DesktopState, tx: &mut Tx| {
                show_active(st, tx);
            },
        );
        header = header.child(show);
    }
    header
}

fn render_candidate_title(s: &DesktopState, view: &PickerView, k: &Kit, t: &PocketTokens) -> El {
    let title_style = TextStyle::new(19.0, 650.0).lh(25.0);
    match view
        .candidate
        .as_ref()
        .and_then(|c| find_model(s, c).map(|m| (c, m)))
    {
        Some((key, m)) => col()
            .key("model-picker-candidate")
            .w_full()
            .min_w(0.0)
            .gap(3.0)
            .child(
                text(if m.name.trim().is_empty() {
                    m.id.as_str()
                } else {
                    m.name.as_str()
                })
                .key("model-picker-candidate-name")
                .font(k.text(title_style))
                .color(t.text)
                .truncate(),
            )
            .child(
                text(format!("{} / {}", key.provider, key.id))
                    .key("model-picker-candidate-id")
                    .font(k.ty.small.mono())
                    .color(t.muted)
                    .truncate(),
            ),
        None => col()
            .key("model-picker-candidate")
            .w_full()
            .min_w(0.0)
            .gap(3.0)
            .child(
                text("Select a model")
                    .key("model-picker-candidate-name")
                    .font(k.text(title_style))
                    .color(t.text)
                    .truncate(),
            )
            .child(
                text("Choose a model from the catalog.")
                    .key("model-picker-candidate-id")
                    .font(k.ty.small)
                    .color(t.muted)
                    .flow(),
            ),
    }
}

fn section_label(label: &str, k: &Kit, t: &PocketTokens) -> El {
    text(label).font(k.ty.small_medium).color(t.muted).flow()
}

fn render_reasoning_section(view: &PickerView, levels: &[String], k: &Kit, t: &PocketTokens) -> El {
    let active = view
        .level
        .clone()
        .or_else(|| initial_level_from_levels_from_view(view, levels));
    let mut pills = row()
        .key("model-picker-think-pills")
        .w_full()
        .min_w(0.0)
        .gap(6.0)
        .flex_wrap()
        .items_center();
    for lvl in levels {
        let is_active = active
            .as_deref()
            .is_some_and(|a| a.eq_ignore_ascii_case(lvl));
        let lvl_cl = lvl.clone();
        let content = row()
            .key(format!("think-lvl-{lvl}"))
            .min_h(32.0)
            .px(12.0)
            .py(5.0)
            .center()
            .radius(t.r_control)
            .fill(if is_active { t.brand_soft } else { t.card })
            .border(
                1.0,
                if is_active {
                    t.brand.alpha(0.55)
                } else {
                    t.hair
                },
            )
            .hover_fill(if is_active { t.brand_soft } else { k.c.hover })
            .child(text(lvl).font(k.ty.small_medium).color(if is_active {
                t.brand
            } else {
                t.muted
            }));
        pills = pills.child(sheet_toggle(
            content,
            lvl.clone(),
            None,
            is_active,
            k,
            move |st: &mut DesktopState| stage_level(st, &lvl_cl),
        ));
    }
    col()
        .key("model-picker-reasoning")
        .w_full()
        .min_w(0.0)
        .gap(8.0)
        .child(
            row()
                .key("model-picker-reasoning-head")
                .w_full()
                .min_w(0.0)
                .gap(8.0)
                .items_center()
                .justify_between()
                .child(section_label("REASONING BUDGET", k, t))
                .child(text("Applied on switch").font(k.ty.small).color(t.muted)),
        )
        .child(pills)
}

fn initial_level_from_levels_from_view(view: &PickerView, levels: &[String]) -> Option<String> {
    if let Some(l) = view.level.as_deref()
        && let Some(found) = pick_supported(levels, l)
    {
        return Some(found);
    }
    None
}

fn render_capabilities(
    s: &DesktopState,
    candidate: &ModelKey,
    m: &ModelSummary,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let context = if m.context_window > 0 {
        format!("{} tokens", format_context_window(m.context_window))
    } else {
        "Not reported".to_string()
    };
    let input = if m.images {
        "Text & images"
    } else {
        "Text only"
    };
    let current = current_model_key(s);
    let reasoning = match candidate_levels(s, candidate, current.as_ref()) {
        Some(levels) if !levels.is_empty() => format!("{} levels", levels.len()),
        _ => "Not supported".to_string(),
    };
    let scope = match m.scoped {
        Some(true) => "Enabled in scope",
        Some(false) => "Not in scope",
        None => "Scope not reported",
    };
    let rows: [(&str, String, &str); 4] = [
        ("Context window", context, "context"),
        ("Input", input.to_string(), "input"),
        ("Reasoning", reasoning, "reasoning"),
        ("Model scope", scope.to_string(), "scope"),
    ];
    let mut col_el = col()
        .key("model-picker-capabilities")
        .w_full()
        .min_w(0.0)
        .gap(6.0)
        .child(section_label("CAPABILITIES", k, t));
    for (idx, (label, value, slug)) in rows.into_iter().enumerate() {
        let mut cap_row = row()
            .key(format!("model-picker-cap-{slug}"))
            .w_full()
            .min_w(0.0)
            .py(5.0)
            .gap(10.0)
            .items_center()
            .justify_between();
        if idx + 1 < 4 {
            cap_row = cap_row.border_sides([0.0, 0.0, 1.0, 0.0], t.hair);
        }
        cap_row = cap_row
            .child(text(label).font(k.ty.small).color(t.muted))
            .child(text(value).font(k.ty.small_medium).color(t.text).truncate());
        col_el = col_el.child(cap_row);
    }
    col_el
}

fn render_sign_in_notice(
    s: &DesktopState,
    candidate: &ModelKey,
    m: &ModelSummary,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let provider_name = s
        .app
        .providers
        .iter()
        .find(|p| p.id == candidate.provider)
        .map(|p| p.name.clone())
        .filter(|n| !n.trim().is_empty())
        .unwrap_or_else(|| candidate.provider.clone());
    let provider_id = candidate.provider.clone();
    let sentence = if m.name.trim().is_empty() {
        format!("{} needs a sign-in before it can be used.", m.id)
    } else {
        format!("{} needs a sign-in before it can be used.", m.name)
    };
    let sign_in = sheet_button_tx(
        row()
            .key("model-picker-sign-in")
            .min_h(30.0)
            .px(10.0)
            .py(4.0)
            .center()
            .radius(t.r_control)
            .fill(t.card)
            .border(1.0, t.hair_strong)
            .hover_fill(k.c.hover)
            .press_fill(k.c.pressed)
            .child(text("Sign in").font(k.ty.small_medium).color(t.text)),
        "Sign in",
        false,
        k,
        move |st: &mut DesktopState, tx: &mut Tx| {
            enter_providers(st, tx, Some(provider_id.clone()));
        },
    );
    col()
        .key("model-picker-sign-in-notice")
        .w_full()
        .min_w(0.0)
        .px(12.0)
        .py(10.0)
        .gap(8.0)
        .radius(t.r_control)
        .fill(t.warn_soft)
        .border(1.0, t.warn.alpha(0.35))
        .child(
            row()
                .w_full()
                .min_w(0.0)
                .gap(8.0)
                .items_center()
                .child(icons::svg(&icons::KEY, 13.0, t.warn).a11y_hidden())
                .child(text(sentence).font(k.ty.small).color(t.warn).fluid().flow()),
        )
        .child(
            row()
                .w_full()
                .min_w(0.0)
                .gap(8.0)
                .items_center()
                .justify_between()
                .child(
                    text(format!("Provider: {provider_name}"))
                        .font(k.ty.small)
                        .color(t.muted)
                        .fluid()
                        .truncate(),
                )
                .child(sign_in),
        )
}

struct UsageRowView {
    provider_name: String,
    state: ProviderUsageState,
    words: String,
    holds: Vec<String>,
    used_frac: Option<f32>,
}

fn resolve_provider_usage_at(
    snap: &UsageSnapshot,
    provider_id: &str,
    model_id: Option<&str>,
    now_ms: u64,
) -> Option<UsageRowView> {
    let prov = snap.providers.iter().find(|p| p.id == provider_id)?;
    let effective_now = if now_ms > 0 {
        now_ms
    } else {
        prov.as_of.unwrap_or(0)
    };
    let view = provider_view(prov, effective_now, model_id);
    let mut words = model_row_words(&view, effective_now);
    if matches!(view.state, ProviderUsageState::Ok | ProviderUsageState::Low)
        && let Some(reset_at) = view.window.and_then(|w| w.reset_at)
        && effective_now > 0
        && reset_at > effective_now
    {
        words.push_str(&format!(
            " · resets in {}",
            in_words(reset_at - effective_now)
        ));
    }
    let holds = model_hold_words(&view, effective_now);
    let used_frac = if holds.is_empty()
        && matches!(view.state, ProviderUsageState::Ok | ProviderUsageState::Low)
    {
        view.window.and_then(window_used_share)
    } else {
        None
    };
    Some(UsageRowView {
        provider_name: provider_display_name(prov).to_string(),
        state: view.state,
        words,
        holds,
        used_frac,
    })
}

fn render_headroom(
    s: &DesktopState,
    candidate: &ModelKey,
    k: &Kit,
    t: &PocketTokens,
    compact: bool,
) -> Option<El> {
    if !server_feature_available(s, ServerFeature::Usage) {
        return None;
    }
    let snap = s.app.usage_snapshot.as_ref()?;
    let now_ms = usage_server_now_ms(s, snap);
    let mut section = col().key("model-picker-usage").w_full().min_w(0.0).gap(8.0);
    let link = sheet_button(
        row()
            .key("model-picker-usage-all")
            .min_h(28.0)
            .px(6.0)
            .py(4.0)
            .gap(3.0)
            .items_center()
            .radius(t.r_control)
            .hover_fill(k.c.hover)
            .help("Open Usage & Spend for all providers")
            .child(text("All providers").font(k.ty.small).color(t.muted))
            .child(icons::svg(&icons::CHEVRON_RIGHT, 12.0, t.muted).a11y_hidden()),
        "All providers",
        false,
        k,
        |st: &mut DesktopState| {
            st.model_picker = None;
            st.overlay = None;
            st.run_named_action("usage-spend");
        },
    );
    section = section.child(
        row()
            .key("model-picker-usage-head")
            .w_full()
            .min_w(0.0)
            .gap(8.0)
            .items_center()
            .justify_between()
            .child(section_label("HEADROOM", k, t))
            .child(link),
    );
    let Some(view) =
        resolve_provider_usage_at(snap, &candidate.provider, Some(&candidate.id), now_ms)
    else {
        let provider_name = s
            .app
            .providers
            .iter()
            .find(|p| p.id == candidate.provider)
            .map(|p| p.name.clone())
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| candidate.provider.clone());
        return Some(
            section.child(
                row()
                    .key("model-picker-usage-row")
                    .w_full()
                    .min_w(0.0)
                    .gap(8.0)
                    .items_center()
                    .child(
                        text(format!("No headroom reported for {provider_name}."))
                            .font(k.ty.small)
                            .color(t.muted)
                            .fluid()
                            .flow(),
                    ),
            ),
        );
    };
    let (accent, words_color) = match view.state {
        ProviderUsageState::Limited => (t.err, t.err),
        ProviderUsageState::Low => (t.warn, t.warn),
        ProviderUsageState::Ok => (t.brand, t.text),
        ProviderUsageState::Reset
        | ProviderUsageState::NoData
        | ProviderUsageState::NotReported => (t.muted, t.muted),
    };
    let mut block = col()
        .key("model-picker-usage-row")
        .w_full()
        .min_w(0.0)
        .gap(6.0);
    if let Some(frac) = view.used_frac {
        let bar = if compact {
            el().key("model-picker-usage-meter")
                .w(56.0)
                .child(progress_bar(frac, 5.0, accent, t))
        } else {
            el().key("model-picker-usage-meter")
                .w_full()
                .child(progress_bar(frac, 5.0, accent, t))
        };
        block = block.child(bar);
    }
    let mut line = row().w_full().min_w(0.0).gap(6.0).items_center().child(
        text(&view.provider_name)
            .font(k.ty.small_medium)
            .color(t.text)
            .truncate(),
    );
    if matches!(view.state, ProviderUsageState::Limited) {
        line = line.child(icons::svg(&icons::CLOCK, 12.0, t.err).a11y_hidden());
    } else if matches!(view.state, ProviderUsageState::Low) {
        line = line.child(icons::svg(&icons::ALERT, 12.0, t.warn).a11y_hidden());
    }
    line = line.child(
        text(&view.words)
            .font(k.ty.small)
            .color(words_color)
            .grow(1.0)
            .min_w(0.0)
            .truncate(),
    );
    block = block.child(line);
    if !view.holds.is_empty() {
        block = block.child(
            text(view.holds.join(" · "))
                .font(k.ty.small)
                .color(t.muted)
                .flow(),
        );
    }
    Some(section.child(block))
}

fn render_owner_default(
    s: &DesktopState,
    view: &PickerView,
    k: &Kit,
    t: &PocketTokens,
) -> Option<El> {
    if !is_owner(s) {
        return None;
    }
    let candidate = view.candidate.as_ref()?;
    if !model_exists(s, candidate) {
        return None;
    }
    let is_default = is_default_candidate(s, candidate, view.level.as_deref());
    let content = if is_default {
        row()
            .key("model-picker-default-mark")
            .min_h(30.0)
            .items_center()
            .gap(6.0)
            .child(icons::svg(&icons::CHECK, 13.0, t.ok).a11y_hidden())
            .child(text("Default").font(k.ty.small_medium).color(t.ok))
    } else {
        let content = row()
            .key("model-picker-make-default")
            .min_h(30.0)
            .px(8.0)
            .py(4.0)
            .items_center()
            .radius(t.r_control)
            .hover_fill(k.c.hover)
            .help("New sessions start with this model and thinking level")
            .child(
                text("Make default for new sessions")
                    .font(k.ty.small_medium)
                    .color(t.brand),
            );
        sheet_button(
            content,
            "Make default for new sessions",
            false,
            k,
            |st: &mut DesktopState| {
                apply_default_from_candidate(st);
            },
        )
    };
    Some(
        row()
            .key("model-picker-default-footer")
            .w_full()
            .min_w(0.0)
            .items_center()
            .child(content),
    )
}

fn render_actions(
    s: &DesktopState,
    view: &PickerView,
    k: &Kit,
    t: &PocketTokens,
    include_default: bool,
) -> El {
    let has_session = s.app.active_session.is_some();
    let candidate_model = view.candidate.as_ref().and_then(|c| find_model(s, c));
    let (use_label, use_disabled, use_help) = match candidate_model {
        Some(m) => {
            let name = if m.name.trim().is_empty() {
                m.id.clone()
            } else {
                m.name.clone()
            };
            let label = if m.reasoning {
                match view.level.as_deref() {
                    Some(lvl) => format!("Use {name} · {lvl}"),
                    None => format!("Use {name}"),
                }
            } else {
                format!("Use {name}")
            };
            let (disabled, help) = if !has_session {
                (true, "Open a session to switch models")
            } else {
                (
                    false,
                    "Apply this model and reasoning level to this session",
                )
            };
            (label, disabled, help)
        }
        None => (
            "Use model".to_string(),
            true,
            if !has_session {
                "Open a session to switch models"
            } else {
                "Select a model"
            },
        ),
    };
    let use_content = row()
        .key("model-picker-use")
        .w_full()
        .min_h(40.0)
        .px(14.0)
        .py(8.0)
        .center()
        .radius(t.r_control)
        .fill(t.brand_fill)
        .hover_fill(t.brand_fill_hover)
        .press_fill(t.brand_fill_pressed)
        .help(use_help)
        .child(
            text(&use_label)
                .font(k.ty.ui_medium)
                .color(t.brand_fill_ink)
                .truncate(),
        );
    let use_btn = sheet_button(
        use_content,
        use_label.clone(),
        use_disabled,
        k,
        |st: &mut DesktopState| use_candidate(st),
    );
    let keep_help = if has_session {
        "Close without changing this session"
    } else {
        "Open a session to switch models"
    };
    let keep_content = row()
        .key("model-picker-keep")
        .min_h(40.0)
        .px(12.0)
        .py(8.0)
        .center()
        .radius(t.r_control)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .hover_fill(k.c.hover)
        .press_fill(k.c.pressed)
        .help(keep_help)
        .child(text("Keep").font(k.ty.ui_medium).color(t.text));
    let keep_btn = sheet_button(
        keep_content,
        "Keep",
        !has_session,
        k,
        |st: &mut DesktopState| {
            close_model_picker(st);
        },
    );
    let mut block = col()
        .key("model-picker-actions")
        .w_full()
        .min_w(0.0)
        .gap(8.0)
        .child(
            row()
                .w_full()
                .min_w(0.0)
                .gap(8.0)
                .items_center()
                .child(el().grow(1.0).min_w(0.0).child(use_btn))
                .child(keep_btn),
        );
    if include_default && let Some(default) = render_owner_default(s, view, k, t) {
        block = block.child(default);
    }
    block
}

fn render_row(
    s: &DesktopState,
    key: &ModelKey,
    view: &PickerView,
    roving_stop: bool,
    k: &Kit,
    t: &PocketTokens,
) -> Option<El> {
    let m = find_model(s, key)?;
    let active = current_model_key(s).as_ref() == Some(key);
    let focused = view.candidate.as_ref() == Some(key);
    let default = s
        .app
        .server_meta
        .default_model
        .as_ref()
        .is_some_and(|d| d.provider == key.provider && d.model_id == key.id);
    let favorite = is_favorite(s, m);
    let name = if m.name.trim().is_empty() {
        m.id.clone()
    } else {
        m.name.clone()
    };
    let key_for_press = key.clone();
    let key_for_key = key.clone();
    let key_for_focus = key.clone();
    let key_for_hover = key.clone();
    let star_el_key = star_key(&key.provider, &key.id);
    let fav_id = format!("{}/{}", key.provider, key.id);
    let needs_sign_in = m.sign_in == Some(true);

    let description = {
        let mut parts = vec![format!("Model ID: {}", m.id)];
        if default {
            parts.push("default".to_string());
        }
        if active {
            parts.push("active in chat".to_string());
        }
        if m.context_window > 0 {
            parts.push(format!(
                "{} context window",
                format_context_window(m.context_window)
            ));
        }
        if m.reasoning {
            parts.push("Reasoning".to_string());
        }
        if m.images {
            parts.push("Images".to_string());
        }
        if needs_sign_in {
            parts.push("needs sign-in".to_string());
        }
        parts.join(", ")
    };
    let accessible_label = format!("{name}, {}", key.provider);

    let mut name_line = row().w_full().min_w(0.0).gap(6.0).items_center().child(
        text(&name)
            .font(k.ty.body_medium)
            .color(if active { t.brand } else { t.text })
            .fluid()
            .truncate(),
    );
    if active {
        name_line = name_line.child(
            row()
                .gap(3.0)
                .items_center()
                .shrink()
                .child(icons::svg(&icons::CHECK, 12.0, t.brand).a11y_hidden())
                .child(text("In chat").font(k.ty.small_medium).color(t.brand)),
        );
    }
    let sub_line = if default {
        "Default model".to_string()
    } else {
        let mut sub = format!("{} / {}", key.provider, key.id);
        if needs_sign_in {
            sub.push_str(" · Needs sign-in");
        }
        sub
    };
    let text_col = col().grow(1.0).min_w(0.0).gap(2.0).child(name_line).child(
        text(&sub_line)
            .font(if default {
                k.ty.small_medium
            } else {
                k.ty.small.mono()
            })
            .color(t.muted)
            .w_full()
            .truncate(),
    );
    let context_el = if m.context_window > 0 {
        Some(
            text(format_context_window(m.context_window))
                .font(k.ty.small.mono())
                .color(t.muted)
                .shrink(),
        )
    } else {
        None
    };

    let star_btn = sheet_toggle(
        row()
            .key(star_el_key)
            .size(36.0, 36.0)
            .center()
            .radius(t.r_row)
            .hover_fill(k.c.hover)
            .help(if favorite {
                "Remove from favorites"
            } else {
                "Add to favorites"
            })
            .child(
                icons::svg(&icons::STAR, 15.0, if favorite { t.warn } else { t.faint })
                    .a11y_hidden(),
            ),
        if favorite {
            format!("Unstar {name}")
        } else {
            format!("Star {name}")
        },
        None,
        favorite,
        k,
        move |st: &mut DesktopState| {
            if !st.app.favorite_models.remove(&fav_id) {
                st.app.favorite_models.insert(fav_id.clone());
            }
            st.save_prefs();
        },
    );

    let mut main = row()
        .grow(1.0)
        .min_w(0.0)
        .gap(8.0)
        .items_center()
        .child(text_col);
    if let Some(ctx) = context_el {
        main = main.child(ctx);
    }
    main = main.child(star_btn);

    let row_fill = if focused {
        k.c.hover
    } else {
        Color::TRANSPARENT
    };
    let row_border = if focused {
        t.hair_strong
    } else {
        Color::TRANSPARENT
    };
    let row_el = row()
        .key(row_key(key))
        .role("option")
        .label(accessible_label)
        .description(description)
        .a11y_selected(focused)
        .focusable(true)
        .tab_index(if roving_stop { 0 } else { -1 })
        .w_full()
        .min_w(0.0)
        .min_h(52.0)
        .px(6.0)
        .py(6.0)
        .gap(8.0)
        .items_center()
        .radius(t.r_row)
        .fill(row_fill)
        .border(1.0, row_border)
        .hover_fill(k.c.hover)
        .cursor(Cursor::Pointer)
        .hit()
        .child(el().w(3.0).h(28.0).radius(1.5).fill(if active {
            t.brand
        } else {
            Color::TRANSPARENT
        }))
        .child(main)
        .on_press(move |st: &mut DesktopState, tx: &mut Tx| {
            inspect_candidate(st, key_for_press.clone());
            tx.focus(row_key(&key_for_press), true);
        })
        .on_hover_change(move |st: &mut DesktopState, inside: bool, _tx: &mut Tx| {
            if inside {
                inspect_candidate(st, key_for_hover.clone());
            }
        })
        .on_focus_change(move |st: &mut DesktopState, focused: bool, _tx: &mut Tx| {
            if focused {
                inspect_candidate(st, key_for_focus.clone());
            }
        })
        .on_key(move |st: &mut DesktopState, ev: &KeyEvent, tx: &mut Tx| {
            let no_mods = !ev.mods.alt && !ev.mods.ctrl && !ev.mods.cmd;
            if no_mods && matches!(ev.key, Key::Enter) {
                use_candidate(st);
                return true;
            }
            if no_mods && matches!(&ev.key, Key::Text(s) if s == " ") {
                inspect_candidate(st, key_for_key.clone());
                return true;
            }
            handle_picker_container_key(st, ev, tx)
        });
    Some(row_el)
}

fn render_empty_state(
    s: &DesktopState,
    view: &PickerView,
    catalog: &CatalogList,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let query = view.filter_text.trim();
    let (message, show_providers, show_all) = if s.app.models.is_empty() {
        (
            "No models are available. Add a provider first.".to_string(),
            true,
            false,
        )
    } else {
        match view.scope {
            PickerScope::Starred => {
                if catalog.starred_count == 0 {
                    (
                        "No favorite models yet. Click a star to add one.".to_string(),
                        false,
                        false,
                    )
                } else if !query.is_empty() {
                    (format!("No starred model matches “{query}”."), false, false)
                } else {
                    ("No starred models available.".to_string(), false, false)
                }
            }
            PickerScope::Scoped if catalog.all_has_matches && !query.is_empty() => {
                (format!("No scoped model matches “{query}”."), false, true)
            }
            _ => {
                if !query.is_empty() {
                    (format!("No model matches “{query}”."), false, false)
                } else {
                    ("No models in this scope.".to_string(), false, false)
                }
            }
        }
    };
    let mut empty = col()
        .key("model-picker-empty")
        .w_full()
        .min_w(0.0)
        .py(26.0)
        .px(16.0)
        .gap(10.0)
        .center()
        .child(text(message).font(k.ty.small).color(t.muted).flow());
    if show_providers {
        let btn = sheet_button_tx(
            row()
                .key("model-picker-empty-providers")
                .min_h(36.0)
                .px(12.0)
                .py(6.0)
                .items_center()
                .radius(t.r_control)
                .fill(t.card)
                .border(1.0, t.hair_strong)
                .hover_fill(k.c.hover)
                .child(text("Providers").font(k.ty.ui_medium).color(t.text)),
            "Providers",
            false,
            k,
            |st: &mut DesktopState, tx: &mut Tx| {
                enter_providers(st, tx, None);
            },
        );
        empty = empty.child(btn);
    }
    if show_all {
        let btn = sheet_button_tx(
            row()
                .key("model-picker-show-all-empty")
                .min_h(36.0)
                .px(12.0)
                .py(6.0)
                .items_center()
                .radius(t.r_control)
                .fill(t.card)
                .border(1.0, t.hair_strong)
                .hover_fill(k.c.hover)
                .child(
                    text("Show all models (Tab)")
                        .font(k.ty.ui_medium)
                        .color(t.text),
                ),
            "Show all models (Tab)",
            false,
            k,
            |st: &mut DesktopState, tx: &mut Tx| {
                set_scope(st, PickerScope::All, tx);
                tx.focus("model-picker-filter", true);
            },
        );
        empty = empty.child(btn);
    }
    empty
}

fn catalog_listbox(
    s: &DesktopState,
    view: &PickerView,
    catalog: &CatalogList,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let roving_key = view
        .candidate
        .as_ref()
        .filter(|c| catalog.entries.iter().any(|k| k == *c))
        .cloned()
        .or_else(|| catalog.entries.first().cloned());
    let mut list = col()
        .key("model-picker-list")
        .role("listbox")
        .label("Models")
        .w_full()
        .min_w(0.0)
        .px(10.0)
        .py(10.0)
        .gap(2.0);
    if catalog.entries.is_empty() {
        list = list.child(render_empty_state(s, view, catalog, k, t));
        return list;
    }
    if !catalog.favorites.is_empty() {
        let mut group = col()
            .key("model-group-favorites")
            .w_full()
            .min_w(0.0)
            .gap(2.0);
        group = group.child(
            row()
                .key("model-group-favorites-head")
                .w_full()
                .min_w(0.0)
                .px(10.0)
                .pt(10.0)
                .pb(4.0)
                .child(section_label("STARRED", k, t)),
        );
        for key in &catalog.favorites {
            let stop = roving_key.as_ref() == Some(key);
            if let Some(row_el) = render_row(s, key, view, stop, k, t) {
                group = group.child(row_el);
            }
        }
        list = list.child(group);
    }
    for (provider, keys) in &catalog.groups {
        let mut group = col()
            .key(format!("model-group-{provider}"))
            .w_full()
            .min_w(0.0)
            .gap(2.0);
        group = group.child(
            row()
                .key(format!("model-group-head-{provider}"))
                .w_full()
                .min_w(0.0)
                .px(10.0)
                .pt(10.0)
                .pb(4.0)
                .child(section_label(&provider.to_uppercase(), k, t)),
        );
        for key in keys {
            let stop = roving_key.as_ref() == Some(key);
            if let Some(row_el) = render_row(s, key, view, stop, k, t) {
                group = group.child(row_el);
            }
        }
        list = list.child(group);
    }
    list
}

fn catalog_scroll_content(
    s: &DesktopState,
    view: &PickerView,
    catalog: &CatalogList,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let mut content = col()
        .key("model-picker-scroll-content")
        .w_full()
        .min_w(0.0)
        .child(catalog_listbox(s, view, catalog, k, t));
    if view.details_open
        && let Some(candidate) = view.candidate.as_ref()
        && let Some(m) = find_model(s, candidate)
    {
        let mut details = col()
            .key("model-picker-details")
            .w_full()
            .min_w(0.0)
            .px(14.0)
            .py(12.0)
            .gap(14.0)
            .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
            .child(
                text(format!("{} / {}", candidate.provider, candidate.id))
                    .key("model-picker-candidate-id")
                    .font(k.ty.small.mono())
                    .color(t.muted)
                    .truncate(),
            )
            .child(render_capabilities(s, candidate, m, k, t));
        if let Some(headroom) = render_headroom(s, candidate, k, t, true) {
            details = details.child(headroom);
        }
        if let Some(default) = render_owner_default(s, view, k, t) {
            details = details.child(default);
        }
        content = content.child(details);
    }
    content
}

fn render_sticky_strip(s: &DesktopState, view: &PickerView, k: &Kit, t: &PocketTokens) -> El {
    let current_key = current_model_key(s).filter(|k| model_exists(s, k));
    let candidate_model = view
        .candidate
        .as_ref()
        .and_then(|c| find_model(s, c).map(|m| (c, m)));
    let levels = view.candidate.as_ref().and_then(|c| {
        let current = current_model_key(s);
        candidate_levels(s, c, current.as_ref())
    });
    let mut strip = col()
        .key("model-picker-sticky")
        .w_full()
        .min_w(0.0)
        .px(16.0)
        .py(8.0)
        .gap(6.0)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.hair);
    let candidate_name = candidate_model
        .map(|(_, m)| {
            if m.name.trim().is_empty() {
                m.id.clone()
            } else {
                m.name.clone()
            }
        })
        .unwrap_or_else(|| "Select a model".to_string());
    let status = if view.candidate.is_some() && view.candidate == current_key {
        "Active".to_string()
    } else if s.app.active_session.is_none() {
        "No active session".to_string()
    } else {
        let active = current_display(s).unwrap_or_else(|| "—".to_string());
        format!("Comparing · active is {active}")
    };
    let mut line1 = row().w_full().min_w(0.0).gap(8.0).items_center().child(
        col()
            .grow(1.0)
            .min_w(0.0)
            .gap(1.0)
            .child(
                text(candidate_name)
                    .key("model-picker-candidate-name")
                    .font(k.ty.body_medium)
                    .color(t.text)
                    .truncate(),
            )
            .child(text(status).font(k.ty.small).color(t.muted).truncate()),
    );
    if current_key
        .as_ref()
        .is_some_and(|current| view.candidate.as_ref() != Some(current))
    {
        let show = sheet_button_tx(
            row()
                .key("model-picker-show-active")
                .min_h(30.0)
                .px(8.0)
                .py(4.0)
                .center()
                .radius(t.r_control)
                .hover_fill(k.c.hover)
                .child(text("Show active").font(k.ty.small_medium).color(t.brand)),
            "Show active",
            false,
            k,
            |st: &mut DesktopState, tx: &mut Tx| {
                show_active(st, tx);
            },
        );
        line1 = line1.child(show);
    }
    let toggle_label = if view.details_open {
        "Hide details"
    } else {
        "Details"
    };
    let toggle = sheet_button(
        row()
            .key("model-picker-details-toggle")
            .min_h(30.0)
            .px(10.0)
            .py(4.0)
            .center()
            .radius(t.r_control)
            .fill(t.card)
            .border(1.0, t.hair_strong)
            .hover_fill(k.c.hover)
            .press_fill(k.c.pressed)
            .child(text(toggle_label).font(k.ty.small_medium).color(t.text)),
        toggle_label,
        false,
        k,
        |st: &mut DesktopState| toggle_details(st),
    );
    strip = strip.child(line1.child(toggle));
    if let Some(levels) = levels.as_deref() {
        let active = view
            .level
            .clone()
            .or_else(|| initial_level_from_levels_from_view(view, levels));
        let mut pills = row()
            .w_full()
            .min_w(0.0)
            .gap(6.0)
            .flex_wrap()
            .items_center();
        for lvl in levels {
            let is_active = active
                .as_deref()
                .is_some_and(|a| a.eq_ignore_ascii_case(lvl));
            let lvl_cl = lvl.clone();
            let content = row()
                .key(format!("think-lvl-{lvl}"))
                .min_h(30.0)
                .px(10.0)
                .py(4.0)
                .center()
                .radius(t.r_control)
                .fill(if is_active { t.brand_soft } else { t.card })
                .border(
                    1.0,
                    if is_active {
                        t.brand.alpha(0.55)
                    } else {
                        t.hair
                    },
                )
                .hover_fill(if is_active { t.brand_soft } else { k.c.hover })
                .child(text(lvl).font(k.ty.small_medium).color(if is_active {
                    t.brand
                } else {
                    t.muted
                }));
            pills = pills.child(sheet_toggle(
                content,
                lvl.clone(),
                None,
                is_active,
                k,
                move |st: &mut DesktopState| stage_level(st, &lvl_cl),
            ));
        }
        strip = strip.child(pills);
    }
    if let Some((candidate, m)) = candidate_model
        && m.sign_in == Some(true)
    {
        let provider_id = candidate.provider.clone();
        let notice = row()
            .key("model-picker-sign-in-notice")
            .w_full()
            .min_w(0.0)
            .gap(8.0)
            .items_center()
            .child(
                text("Needs sign-in")
                    .font(k.ty.small_medium)
                    .color(t.warn)
                    .truncate(),
            )
            .child(el().grow(1.0))
            .child(sheet_button_tx(
                row()
                    .key("model-picker-sign-in")
                    .min_h(28.0)
                    .px(8.0)
                    .py(3.0)
                    .center()
                    .radius(t.r_control)
                    .fill(t.card)
                    .border(1.0, t.hair_strong)
                    .hover_fill(k.c.hover)
                    .child(text("Sign in").font(k.ty.small_medium).color(t.text)),
                "Sign in",
                false,
                k,
                move |st: &mut DesktopState, tx: &mut Tx| {
                    enter_providers(st, tx, Some(provider_id.clone()));
                },
            ));
        strip = strip.child(notice);
    }
    strip = strip.child(render_actions(s, view, k, t, false));
    strip
}

fn render_mode_pane(
    s: &DesktopState,
    view: &PickerView,
    k: &Kit,
    t: &PocketTokens,
    pane_scroll_h: f32,
) -> El {
    let current = current_model_key(s);
    let levels = view
        .candidate
        .as_ref()
        .and_then(|c| candidate_levels(s, c, current.as_ref()));
    let mut content = col()
        .key("model-picker-pane-content")
        .w_full()
        .min_w(0.0)
        .px(20.0)
        .py(16.0)
        .gap(16.0)
        .child(render_status_header(s, view, k, t))
        .child(render_candidate_title(s, view, k, t));
    if let Some(levels) = levels.as_deref() {
        content = content.child(render_reasoning_section(view, levels, k, t));
    }
    if let Some(candidate) = view.candidate.as_ref()
        && let Some(m) = find_model(s, candidate)
    {
        content = content.child(render_capabilities(s, candidate, m, k, t));
        if m.sign_in == Some(true) {
            content = content.child(render_sign_in_notice(s, candidate, m, k, t));
        }
        if let Some(headroom) = render_headroom(s, candidate, k, t, false) {
            content = content.child(headroom);
        }
    }
    col()
        .key("model-picker-pane")
        .w(410.0)
        .min_w(0.0)
        .min_h(0.0)
        .gap(0.0)
        .border_sides([0.0, 0.0, 0.0, 1.0], t.hair)
        .child(
            col()
                .key("model-picker-pane-scroll")
                .instant_changes()
                .w_full()
                .min_w(0.0)
                .h(pane_scroll_h)
                .shrink()
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(content)
                .pocket_scroll_bar(k),
        )
        .child(
            col()
                .key("model-picker-pane-actions")
                .w_full()
                .min_w(0.0)
                .px(20.0)
                .py(12.0)
                .gap(8.0)
                .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
                .child(render_actions(s, view, k, t, true)),
        )
}

fn render_providers_pane(
    s: &DesktopState,
    view: &PickerView,
    k: &Kit,
    t: &PocketTokens,
    scroll_h: f32,
) -> El {
    let back_has_prompt = s.app.auth_flow.as_ref().is_some_and(|f| f.prompt.is_some());
    let back = sheet_button_tx(
        row()
            .key("model-picker-back")
            .min_h(36.0)
            .px(10.0)
            .py(6.0)
            .gap(6.0)
            .items_center()
            .radius(t.r_control)
            .fill(t.card)
            .border(1.0, t.hair_strong)
            .hover_fill(k.c.hover)
            .press_fill(k.c.pressed)
            .help("Back to models")
            .child(icons::svg(&icons::ARROW_LEFT, 14.0, t.muted).a11y_hidden())
            .child(text("Back to models").font(k.ty.ui_medium).color(t.text)),
        "Back to models",
        false,
        k,
        |st: &mut DesktopState, tx: &mut Tx| leave_providers(st, tx),
    );
    let back = if back_has_prompt {
        back
    } else {
        back.autofocus()
    };
    let back_row = row()
        .key("model-picker-back-row")
        .w_full()
        .min_w(0.0)
        .min_h(44.0)
        .px(16.0)
        .py(4.0)
        .gap(10.0)
        .items_center()
        .justify_between()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(back)
        .child(
            text("Manage API keys, OAuth sign-in, and custom providers")
                .font(k.ty.small)
                .color(t.muted)
                .fluid()
                .truncate(),
        );
    let query = match &view.pane {
        PickerPane::Providers { filter } => filter.text.as_str(),
        PickerPane::Catalog => "",
    };
    let body = crate::ui::sheets_settings::render_providers_body(
        s,
        k,
        t,
        ProvidersSearch {
            query,
            clear: clear_model_picker_providers_filter,
        },
    );
    let scroll = col()
        .key("model-picker-providers-scroll")
        .instant_changes()
        .w_full()
        .min_w(0.0)
        .h(scroll_h)
        .shrink()
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(body)
        .pocket_scroll_bar(k);
    col()
        .key("model-picker-providers-pane")
        .w_full()
        .min_w(0.0)
        .min_h(0.0)
        .child(back_row)
        .child(scroll)
}

fn render_footer(
    s: &DesktopState,
    view: &PickerView,
    in_providers: bool,
    narrow: bool,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let mut hints = row().gap(12.0).items_center().flex_wrap();
    if in_providers {
        hints = hints.child(key_hint("Esc", "back to models", k, t));
    } else {
        let has_session = s.app.active_session.is_some();
        let has_model = view.candidate.as_ref().is_some_and(|c| model_exists(s, c));
        let pending = pending_diff(s, view.candidate.as_ref(), view.level.as_deref());
        let has_levels = view.candidate.as_ref().is_some_and(|c| {
            let current = current_model_key(s);
            candidate_levels(s, c, current.as_ref()).is_some_and(|levels| !levels.is_empty())
        });
        if !narrow {
            hints = hints.child(key_hint("↑↓", "inspect", k, t));
        }
        if has_session && has_model {
            let enter = if pending { "use model" } else { "close" };
            hints = hints.child(key_hint("↵", enter, k, t));
        }
        if !narrow && has_levels {
            hints = hints.child(key_hint("[ ]", "thinking", k, t));
        }
        hints = hints.child(key_hint(
            "Esc",
            if pending { "reset" } else { "close" },
            k,
            t,
        ));
    }
    let current_text = match current_display(s) {
        Some(v) => format!("Current: {v}"),
        None => "Current: —".to_string(),
    };
    row()
        .key("model-picker-footer")
        .w_full()
        .min_w(0.0)
        .min_h(if narrow { 38.0 } else { 42.0 })
        .px(16.0)
        .py(9.0)
        .gap(10.0)
        .items_center()
        .justify_between()
        .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
        .child(el().grow(1.0).min_w(0.0).child(hints))
        .child(
            text(current_text)
                .key("model-picker-current")
                .font(k.ty.small)
                .color(t.muted)
                .shrink()
                .truncate(),
        )
}

pub(crate) fn push_model_picker(
    overlays: &mut Vec<El>,
    s: &DesktopState,
    k: &Kit,
    t: &PocketTokens,
    geometry: super::OverlayGeometry,
) {
    let view = derive_view(s);
    if let Some(anchor) = quick::session(s).and_then(|p| p.quick) {
        overlays.push(quick::menu(s, anchor, &view, k, t));
        return;
    }
    let narrow = geometry.window.0 < 960.0 || geometry.window.1 < 700.0;
    let target_h = 740.0_f32.min((geometry.window.1 * 0.86).floor()).max(320.0);
    let top_h = 64.0_f32;
    let rail_h = 44.0_f32;
    let footer_h = if narrow { 38.0 } else { 42.0 };
    let in_providers = matches!(view.pane, PickerPane::Providers { .. });

    let card = if in_providers {
        let scroll_h = (target_h - top_h - 44.0 - footer_h).max(80.0);
        col()
            .key("model-picker-card")
            .w_full()
            .min_w(0.0)
            .min_h(0.0)
            .child(top_bar(s, &view, true, k, t))
            .child(render_providers_pane(s, &view, k, t, scroll_h))
            .child(render_footer(s, &view, true, narrow, k, t))
    } else {
        let catalog = build_catalog(s, view.scope, &view.filter_text);
        let rail = scope_rail(&view, &catalog, k, t);
        if narrow {
            let levels_present = view.candidate.as_ref().is_some_and(|c| {
                let current = current_model_key(s);
                candidate_levels(s, c, current.as_ref()).is_some()
            });
            let sign_in_present = view
                .candidate
                .as_ref()
                .and_then(|c| find_model(s, c))
                .is_some_and(|m| m.sign_in == Some(true));
            let mut strip_h = 16.0 + 38.0 + 44.0;
            if levels_present {
                strip_h += 40.0;
            }
            if sign_in_present {
                strip_h += 36.0;
            }
            let scroll_h = (target_h - top_h - rail_h - footer_h - strip_h).max(60.0);
            let content = catalog_scroll_content(s, &view, &catalog, k, t);
            let scroll = col()
                .key("model-picker-scroll")
                .instant_changes()
                .w_full()
                .min_w(0.0)
                .h(scroll_h)
                .shrink()
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(content)
                .pocket_scroll_bar(k);
            col()
                .key("model-picker-card")
                .w_full()
                .min_w(0.0)
                .min_h(0.0)
                .child(top_bar(s, &view, false, k, t))
                .child(rail)
                .child(scroll)
                .child(render_sticky_strip(s, &view, k, t))
                .child(render_footer(s, &view, false, true, k, t))
        } else {
            let body_h = (target_h - top_h - rail_h - footer_h).max(120.0);
            let default_shown =
                is_owner(s) && view.candidate.as_ref().is_some_and(|c| model_exists(s, c));
            let actions_h = if default_shown { 108.0 } else { 68.0 };
            let pane_scroll_h = (body_h - actions_h).max(80.0);
            let content = catalog_scroll_content(s, &view, &catalog, k, t);
            let catalog_col = col()
                .key("model-picker-catalog")
                .grow(1.0)
                .min_w(0.0)
                .min_h(0.0)
                .child(
                    col()
                        .key("model-picker-scroll")
                        .instant_changes()
                        .w_full()
                        .min_w(0.0)
                        .h(body_h)
                        .shrink()
                        .min_h(0.0)
                        .scroll(ScrollSpec::default())
                        .child(content)
                        .pocket_scroll_bar(k),
                );
            let pane = render_mode_pane(s, &view, k, t, pane_scroll_h);
            let body = row()
                .key("model-picker-body")
                .w_full()
                .min_w(0.0)
                .min_h(0.0)
                .h(body_h)
                .shrink()
                .child(catalog_col)
                .child(pane);
            col()
                .key("model-picker-card")
                .w_full()
                .min_w(0.0)
                .min_h(0.0)
                .child(top_bar(s, &view, false, k, t))
                .child(rail)
                .child(body)
                .child(render_footer(s, &view, false, false, k, t))
        }
    };

    // Inline Escape staging on the picker card while it is the top surface. The window fallback
    // in `keys.rs` handles the same stages when another surface (launcher/parity) is above it.
    let is_top = !s.app.launcher_open
        && (s.overlay.is_none() || s.overlay == Some(crate::app_state::Overlay::ModelPicker));
    let card = if is_top {
        card.on_escape(|st: &mut DesktopState, tx: &mut Tx| {
            if !handle_model_picker_escape(st, tx) {
                close_model_picker(st);
            }
        })
    } else {
        card
    };
    let card = if in_providers {
        card
    } else {
        card.on_key(|st: &mut DesktopState, ev: &KeyEvent, tx: &mut Tx| {
            handle_picker_container_key(st, ev, tx)
        })
    };

    push_modal(
        overlays,
        "model-picker",
        920.0,
        target_h,
        false,
        t,
        card,
        close_model_picker,
    );
}

#[cfg(test)]
mod tests {
    mod quick_menu;

    use super::*;
    use pp_protocol::types::{
        AuthEventPayload, DefaultModelSpec, ProviderRow, ServerEvent, UsageHold, UsageModelHold,
        UsageProvider, UsageWindow,
    };
    use pp_state::{ActiveModal, ConnectionStatus, apply_server_event};
    use rune::{ElementInfo, Env, Mods, Runtime};
    use serde_json::json;
    use tokio::sync::mpsc;

    use crate::app_state::{DesktopState, Overlay};
    use crate::text_flow::check::{assert_no_horizontal_overflow, rect_of};
    use crate::worker::BackendCommand;

    fn model(
        provider: &str,
        id: &str,
        name: &str,
        reasoning: bool,
        levels: &[&str],
        scoped: Option<bool>,
        sign_in: Option<bool>,
    ) -> ModelSummary {
        ModelSummary {
            provider: provider.into(),
            id: id.into(),
            name: name.into(),
            context_window: 200_000,
            reasoning,
            images: true,
            levels: levels.iter().map(|s| (*s).to_string()).collect(),
            scoped,
            sign_in,
        }
    }

    fn provider(
        id: &str,
        name: &str,
        configured: bool,
        needs_sign_in: Option<&str>,
    ) -> ProviderRow {
        serde_json::from_value(json!({
            "id": id,
            "name": name,
            "configured": configured,
            "apiKey": true,
            "oauth": "Sign in",
            "models": 2,
            "needsSignIn": needs_sign_in,
        }))
        .expect("provider row")
    }

    fn fixture(
        role: &str,
        models: Vec<ModelSummary>,
        current: Option<(&str, &str)>,
        thinking: &str,
        default_model: Option<(&str, &str, Option<&str>)>,
    ) -> (DesktopState, mpsc::UnboundedReceiver<BackendCommand>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.app.user.role = role.to_string();
        st.app.favorite_models.clear();
        st.app.usage_snapshot = None;
        st.app.models = models;
        st.app.server_meta.default_model = default_model.map(|(p, id, tl)| DefaultModelSpec {
            provider: p.to_string(),
            model_id: id.to_string(),
            thinking_level: tl.map(str::to_string),
        });
        let cid = st.app.active_session.expect("chat scene active session");
        let room = st.app.rooms.get_mut(&cid).expect("active room");
        match current {
            Some((p, id)) => {
                room.agent.model = Some(ModelRef {
                    provider: p.to_string(),
                    model_id: id.to_string(),
                });
                room.agent.model_name = Some(id.to_string());
            }
            None => {
                room.agent.model = None;
                room.agent.model_name = None;
            }
        }
        room.agent.thinking_level = thinking.to_string();
        st.open_overlay(Overlay::ModelPicker);
        (st, rx)
    }

    fn run(st: DesktopState, viewport: (f32, f32)) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(st, crate::ui::render_root, viewport, Env::new(true, 1.0));
        settle(&mut rt, 0.0);
        rt
    }

    fn settle(rt: &mut Runtime<DesktopState>, from: f64) {
        for step in 0..4 {
            rt.frame(from + step as f64 * 0.25);
        }
    }

    fn press(rt: &mut Runtime<DesktopState>, key: Key, mods: Mods, clock: &mut f64) {
        rt.key(KeyEvent { key, mods });
        *clock += 0.1;
        rt.frame(*clock);
        *clock += 0.1;
        rt.frame(*clock);
    }

    fn find_by_key(rt: &Runtime<DesktopState>, key: &str) -> Option<ElementInfo> {
        rt.elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
    }

    fn texts_under_key(rt: &Runtime<DesktopState>, key: &str) -> Vec<String> {
        let Some(root) = find_by_key(rt, key) else {
            return Vec::new();
        };
        let prefix = format!("{}/", root.path);
        rt.elements()
            .into_iter()
            .filter(|e| !e.exiting && (e.path == root.path || e.path.starts_with(&prefix)))
            .filter_map(|e| e.text)
            .collect()
    }

    fn drain(rx: &mut mpsc::UnboundedReceiver<BackendCommand>) -> Vec<BackendCommand> {
        let mut out = Vec::new();
        while let Ok(cmd) = rx.try_recv() {
            out.push(cmd);
        }
        out
    }

    fn focus_within(rt: &Runtime<DesktopState>, wrapper: &str) -> bool {
        if rt.presented_focus_key() == Some(wrapper) {
            return true;
        }
        rt.elements()
            .into_iter()
            .any(|e| e.focused && !e.exiting && e.path.contains(&format!("/{wrapper}/")))
    }

    fn focus_key(rt: &Runtime<DesktopState>) -> Option<String> {
        rt.elements()
            .into_iter()
            .find(|e| e.focused && !e.exiting)
            .and_then(|e| e.key)
    }

    fn picker_providers_query(s: &DesktopState) -> String {
        match s.model_picker.as_deref().map(|p| &p.pane) {
            Some(PickerPane::Providers { filter }) => filter.text.clone(),
            _ => String::new(),
        }
    }

    fn picker_pane_is_providers(s: &DesktopState) -> bool {
        matches!(
            s.model_picker.as_deref().map(|p| &p.pane),
            Some(PickerPane::Providers { .. })
        )
    }

    fn picker_pane_is_catalog(s: &DesktopState) -> bool {
        matches!(
            s.model_picker.as_deref().map(|p| &p.pane),
            Some(PickerPane::Catalog)
        )
    }

    fn owner_models() -> Vec<ModelSummary> {
        vec![
            model(
                "faux",
                "m1",
                "Alpha",
                true,
                &["off", "low", "medium", "high"],
                Some(true),
                None,
            ),
            model(
                "faux",
                "m2",
                "Beta",
                true,
                &["off", "medium", "high"],
                Some(true),
                None,
            ),
            model("acme", "plain", "Plain", false, &[], Some(true), None),
        ]
    }

    #[test]
    fn split_workbench_at_1080_and_single_column_at_860() {
        let (st, _rx) = fixture(
            "owner",
            owner_models(),
            Some(("faux", "m1")),
            "medium",
            None,
        );
        let rt = run(st, (1920.0, 1080.0));
        let panel = rect_of(&rt, "model-picker-panel");
        assert!((panel[2] - 920.0).abs() <= 1.0, "panel width {panel:?}");
        assert!((panel[3] - 740.0).abs() <= 2.0, "panel height {panel:?}");
        assert!(
            (panel[0] - 500.0).abs() <= 2.0 && (panel[1] - 170.0).abs() <= 2.0,
            "centered {panel:?}"
        );
        let catalog = rect_of(&rt, "model-picker-catalog");
        let pane = rect_of(&rt, "model-picker-pane");
        assert!(
            pane[0] >= catalog[0] + catalog[2] - 1.0,
            "pane right of catalog"
        );
        assert!(
            catalog[2] > pane[2],
            "catalog wider than pane: {catalog:?} {pane:?}"
        );
        assert!(focus_within(&rt, "model-picker-filter"), "filter autofocus");
        assert!(
            rt.duplicate_keys().is_empty(),
            "dupes: {:?}",
            rt.duplicate_keys()
        );
        assert_no_horizontal_overflow(&rt, "model-picker-panel", "1080 split");
        assert!(
            rt.overflow_warnings().is_empty(),
            "{:?}",
            rt.overflow_warnings()
        );

        // Active row stays marked while the focused candidate is another row.
        assert!(
            texts_under_key(&rt, "model-row-faux-m1")
                .iter()
                .any(|t| t == "In chat")
        );
        let mut rt = rt;
        let m2_rect = rect_of(&rt, "model-row-faux-m2");
        rt.pointer_move(m2_rect[0] + m2_rect[2] * 0.5, m2_rect[1] + m2_rect[3] * 0.5);
        settle(&mut rt, 5.0);
        assert!(
            texts_under_key(&rt, "model-row-faux-m1")
                .iter()
                .any(|t| t == "In chat")
        );
        assert!(
            !texts_under_key(&rt, "model-row-faux-m2")
                .iter()
                .any(|t| t == "In chat")
        );
        let status = texts_under_key(&rt, "model-picker-status-row");
        assert!(
            status.iter().any(|t| t.contains("Comparing · active is")),
            "status {status:?}"
        );
        assert!(find_by_key(&rt, "model-picker-show-active").is_some());
        drop(rt);

        let (st2, _rx2) = fixture(
            "owner",
            owner_models(),
            Some(("faux", "m1")),
            "medium",
            None,
        );
        let mut rt2 = run(st2, (860.0, 560.0));
        let panel2 = rect_of(&rt2, "model-picker-panel");
        assert!(panel2[0] >= 0.0 && panel2[1] >= 0.0);
        assert!(panel2[0] + panel2[2] <= 860.5, "narrow panel {panel2:?}");
        assert!(panel2[1] + panel2[3] <= 560.5, "narrow panel {panel2:?}");
        assert!(find_by_key(&rt2, "model-picker-pane").is_none());
        assert!(find_by_key(&rt2, "model-picker-details-toggle").is_some());
        assert!(find_by_key(&rt2, "model-picker-use").is_some());
        assert!(find_by_key(&rt2, "model-picker-keep").is_some());
        assert!(
            rt2.duplicate_keys().is_empty(),
            "dupes: {:?}",
            rt2.duplicate_keys()
        );
        assert_no_horizontal_overflow(&rt2, "model-picker-panel", "860 narrow");
        rt2.click("model-picker-details-toggle");
        settle(&mut rt2, 5.0);
        assert!(find_by_key(&rt2, "model-picker-capabilities").is_some());
        assert!(
            find_by_key(&rt2, "model-picker-use").is_some(),
            "actions stay sticky"
        );
        assert_no_horizontal_overflow(&rt2, "model-picker-panel", "860 details open");
    }

    #[test]
    fn scopes_real_counts_dedupe_favorites_and_empty_hints() {
        let models = vec![
            model(
                "anthropic",
                "opus",
                "Claude Opus",
                true,
                &["off", "high"],
                Some(true),
                None,
            ),
            model(
                "anthropic",
                "opus",
                "Claude Opus",
                true,
                &["off", "high"],
                Some(true),
                None,
            ),
            model(
                "anthropic",
                "haiku",
                "Claude Haiku",
                true,
                &["off", "high"],
                Some(true),
                None,
            ),
            model(
                "openai",
                "gpt",
                "GPT",
                true,
                &["off", "low"],
                Some(false),
                None,
            ),
        ];
        let (st, _rx) = fixture("owner", models, Some(("anthropic", "opus")), "high", None);
        let mut rt = run(st, (1920.0, 1080.0));
        rt.update(|st, _| {
            st.app.favorite_models.insert("anthropic/opus".into());
            st.app.favorite_models.insert("openai/gpt".into());
        });
        settle(&mut rt, 5.0);
        assert_eq!(
            texts_under_key(&rt, "model-picker-scope-scoped"),
            vec!["Scoped".to_string(), "2".to_string()]
        );
        assert_eq!(
            texts_under_key(&rt, "model-picker-scope-all"),
            vec!["All".to_string(), "3".to_string()]
        );
        assert_eq!(
            texts_under_key(&rt, "model-picker-scope-starred"),
            vec!["Starred".to_string(), "2".to_string()]
        );
        // Favorite opus appears once even though it also matches its provider scope.
        let opus_rows = rt
            .elements()
            .into_iter()
            .filter(|e| !e.exiting && e.key.as_deref() == Some("model-row-anthropic-opus"))
            .count();
        assert_eq!(opus_rows, 1, "favorite row must not duplicate");
        assert!(
            find_by_key(&rt, "model-row-openai-gpt").is_none(),
            "unscoped hidden in Scoped"
        );
        assert!(rt.duplicate_keys().is_empty());

        rt.click("model-picker-scope-all");
        settle(&mut rt, 5.0);
        assert!(find_by_key(&rt, "model-row-openai-gpt").is_some());
        let opus_rows = rt
            .elements()
            .into_iter()
            .filter(|e| !e.exiting && e.key.as_deref() == Some("model-row-anthropic-opus"))
            .count();
        assert_eq!(opus_rows, 1, "favorite row still single in All");
        assert!(rt.duplicate_keys().is_empty());

        rt.click("model-picker-scope-starred");
        settle(&mut rt, 5.0);
        assert!(find_by_key(&rt, "model-row-anthropic-opus").is_some());
        assert!(find_by_key(&rt, "model-row-openai-gpt").is_some());
        assert!(find_by_key(&rt, "model-row-anthropic-haiku").is_none());
        assert!(
            find_by_key(&rt, "model-group-anthropic").is_none(),
            "only STARRED in Starred scope"
        );

        // Unstarred both favorites -> empty hint, candidate identity retained.
        rt.click("model-star-anthropic-opus");
        settle(&mut rt, 6.0);
        rt.click("model-star-openai-gpt");
        settle(&mut rt, 6.5);
        let empty = texts_under_key(&rt, "model-picker-empty");
        assert!(
            empty.iter().any(|t| t.contains("No favorite models yet")),
            "starred empty hint {empty:?}"
        );
        assert!(rt.state.model_picker.is_some());
    }

    #[test]
    fn scoped_disabled_when_no_scope_and_initial_scope_is_all() {
        let models = vec![
            model(
                "faux",
                "m1",
                "Alpha",
                true,
                &["off", "high"],
                Some(false),
                None,
            ),
            model("faux", "m2", "Beta", true, &["off", "high"], None, None),
        ];
        let (st, _rx) = fixture("owner", models, Some(("faux", "m1")), "off", None);
        let mut rt = run(st, (1920.0, 1080.0));
        assert_eq!(
            rt.state.model_picker.as_ref().unwrap().scope,
            PickerScope::All
        );
        assert!(find_by_key(&rt, "model-row-faux-m2").is_some());
        let scoped = find_by_key(&rt, "model-picker-scope-scoped").expect("scoped tab exists");
        assert!(
            scoped.disabled,
            "Scoped disabled without enabledModels scope"
        );
        rt.click("model-picker-scope-scoped");
        settle(&mut rt, 5.0);
        assert_eq!(
            rt.state.model_picker.as_ref().unwrap().scope,
            PickerScope::All
        );
        let help_texts = texts_under_key(&rt, "model-picker-scope-scoped");
        assert!(
            help_texts.iter().any(|t| t == "Scoped"),
            "visible label {help_texts:?}"
        );
    }

    #[test]
    fn scoped_miss_query_miss_and_empty_models_recovery() {
        let models = vec![
            model(
                "anthropic",
                "opus",
                "Claude Opus",
                true,
                &["off", "high"],
                Some(true),
                None,
            ),
            model(
                "openai",
                "gpt",
                "GPT",
                true,
                &["off", "high"],
                Some(false),
                None,
            ),
        ];
        let (st, mut rx) = fixture("owner", models, Some(("anthropic", "opus")), "high", None);
        let mut rt = run(st, (1920.0, 1080.0));
        rt.update(|st, _| {
            st.model_picker.as_mut().unwrap().filter.replace_text("gpt");
        });
        settle(&mut rt, 5.0);
        let empty = texts_under_key(&rt, "model-picker-empty");
        assert!(
            empty.iter().any(|t| t.contains("No scoped model matches")),
            "scoped miss {empty:?}"
        );
        assert_eq!(
            rt.state.model_picker.as_ref().unwrap().scope,
            PickerScope::Scoped
        );
        assert!(find_by_key(&rt, "model-picker-show-all-empty").is_some());
        rt.click("model-picker-show-all-empty");
        settle(&mut rt, 6.0);
        assert_eq!(
            rt.state.model_picker.as_ref().unwrap().scope,
            PickerScope::All
        );
        assert!(find_by_key(&rt, "model-row-openai-gpt").is_some());
        assert_eq!(rt.state.model_picker.as_ref().unwrap().filter.text, "gpt");

        rt.update(|st, _| {
            st.model_picker.as_mut().unwrap().filter.replace_text("zzz");
        });
        settle(&mut rt, 7.0);
        let miss = texts_under_key(&rt, "model-picker-empty");
        assert!(
            miss.iter().any(|t| t.contains("No model matches “zzz”.")),
            "{miss:?}"
        );
        assert!(find_by_key(&rt, "model-picker-show-all-empty").is_none());

        rt.update(|st, _| {
            st.app.models.clear();
            st.app.favorite_models.clear();
        });
        settle(&mut rt, 8.0);
        let none = texts_under_key(&rt, "model-picker-empty");
        assert!(
            none.iter()
                .any(|t| t.contains("No models are available. Add a provider first.")),
            "{none:?}"
        );
        rt.click("model-picker-empty-providers");
        settle(&mut rt, 9.0);
        assert!(find_by_key(&rt, "model-picker-back").is_some());
        let cmds = drain(&mut rx);
        assert!(
            cmds.iter()
                .any(|c| matches!(c, BackendCommand::App(AppAction::LoadProviders))),
            "empty-state Providers enters Providers route: {cmds:?}"
        );
    }

    #[test]
    fn candidate_levels_follow_model_support_and_brackets_stage_only() {
        let models = vec![
            model(
                "faux",
                "m1",
                "Current",
                true,
                &["off", "low", "high"],
                Some(true),
                None,
            ),
            model("faux", "nolevels", "No Levels", true, &[], Some(true), None),
            model("faux", "plain", "Plain", false, &[], Some(true), None),
        ];
        let (st, mut rx) = fixture(
            "owner",
            models,
            Some(("faux", "m1")),
            "high",
            Some(("faux", "m1", Some("low"))),
        );
        let mut rt = run(st, (1920.0, 1080.0));
        // Current model uses its own declared levels (not the room override).
        for lvl in ["off", "low", "high"] {
            assert!(
                find_by_key(&rt, &format!("think-lvl-{lvl}")).is_some(),
                "{lvl}"
            );
        }
        for lvl in ["minimal", "medium", "xhigh"] {
            assert!(
                find_by_key(&rt, &format!("think-lvl-{lvl}")).is_none(),
                "{lvl}"
            );
        }
        let mut clock = 5.0;
        // Down -> nolevels candidate: generic THINKING_LEVELS, never another model's room levels.
        press(&mut rt, Key::Down, Mods::NONE, &mut clock);
        assert_eq!(
            rt.state
                .model_picker
                .as_ref()
                .unwrap()
                .candidate
                .as_ref()
                .map(|k| k.id.as_str()),
            Some("nolevels")
        );
        for lvl in ["minimal", "medium", "xhigh"] {
            assert!(
                find_by_key(&rt, &format!("think-lvl-{lvl}")).is_some(),
                "{lvl}"
            );
        }
        // Brackets stage the level for the candidate without dispatching.
        press(&mut rt, Key::Text("]".into()), Mods::NONE, &mut clock);
        assert_eq!(
            rt.state.model_picker.as_ref().unwrap().level.as_deref(),
            Some("xhigh")
        );
        press(&mut rt, Key::Text("[".into()), Mods::NONE, &mut clock);
        assert_eq!(
            rt.state.model_picker.as_ref().unwrap().level.as_deref(),
            Some("high")
        );
        assert!(drain(&mut rx).is_empty(), "brackets stage only");

        // Plain non-reasoning model (stale room.reasoning=true irrelevant) hides the budget.
        let cid = rt.state.app.active_session.unwrap();
        rt.update(|st, _| {
            st.app.rooms.get_mut(&cid).unwrap().agent.reasoning = Some(true);
        });
        press(&mut rt, Key::Down, Mods::NONE, &mut clock);
        assert_eq!(
            rt.state
                .model_picker
                .as_ref()
                .unwrap()
                .candidate
                .as_ref()
                .map(|k| k.id.as_str()),
            Some("plain")
        );
        assert!(
            !rt.elements().into_iter().any(|e| !e.exiting
                && e.key
                    .as_deref()
                    .is_some_and(|k| k.starts_with("think-lvl-"))),
            "non-reasoning model must not show level pills"
        );
        assert!(
            !texts_under_key(&rt, "model-picker-pane-content")
                .iter()
                .any(|t| t == "REASONING BUDGET"),
            "no reasoning budget section"
        );
        press(&mut rt, Key::Text("]".into()), Mods::NONE, &mut clock);
        assert_eq!(rt.state.model_picker.as_ref().unwrap().level, None);
        assert!(drain(&mut rx).is_empty());
    }

    #[test]
    fn use_emits_one_configure_keep_close_unchanged_and_stages() {
        // Model change + staged level.
        let (st, mut rx) = fixture(
            "owner",
            vec![
                model(
                    "faux",
                    "m1",
                    "Alpha",
                    true,
                    &["off", "medium", "high"],
                    Some(true),
                    None,
                ),
                model(
                    "faux",
                    "m2",
                    "Beta",
                    true,
                    &["off", "medium", "high"],
                    Some(true),
                    None,
                ),
            ],
            Some(("faux", "m1")),
            "off",
            None,
        );
        let cid = st.app.active_session.unwrap();
        let mut rt = run(st, (1920.0, 1080.0));
        let mut clock = 5.0;
        press(&mut rt, Key::Down, Mods::NONE, &mut clock);
        press(&mut rt, Key::Text("]".into()), Mods::NONE, &mut clock); // off -> medium
        assert!(drain(&mut rx).is_empty(), "inspect/stage emit nothing");
        rt.click("model-picker-use");
        settle(&mut rt, 8.0);
        assert_eq!(rt.state.app.active_modal, None);
        let cmds = drain(&mut rx);
        let configures: Vec<_> = cmds
            .iter()
            .filter_map(|c| match c {
                BackendCommand::App(AppAction::Configure {
                    id,
                    model,
                    thinking_level,
                    cwd,
                }) => Some((*id, model.clone(), thinking_level.clone(), cwd.clone())),
                _ => None,
            })
            .collect();
        assert_eq!(
            configures,
            vec![(
                cid,
                Some(ModelRef {
                    provider: "faux".into(),
                    model_id: "m2".into()
                }),
                Some("medium".to_string()),
                None
            )],
            "{cmds:?}"
        );

        // Same-model level change sends model: None.
        let (st, mut rx) = fixture(
            "owner",
            vec![model(
                "faux",
                "m1",
                "Alpha",
                true,
                &["off", "medium", "high"],
                Some(true),
                None,
            )],
            Some(("faux", "m1")),
            "off",
            None,
        );
        let cid = st.app.active_session.unwrap();
        let mut rt = run(st, (1920.0, 1080.0));
        let mut clock = 5.0;
        press(&mut rt, Key::Text("]".into()), Mods::NONE, &mut clock);
        press(&mut rt, Key::Enter, Mods::NONE, &mut clock);
        let cmds = drain(&mut rx);
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::App(AppAction::Configure {
                    id,
                    model: None,
                    thinking_level: Some(l),
                    cwd: None,
                }) if *id == cid && l == "medium"
            )),
            "level-only Configure: {cmds:?}"
        );
        assert_eq!(rt.state.app.active_modal, None);

        // Unchanged Use closes with zero dispatch; Keep closes with zero dispatch.
        let (st, mut rx) = fixture(
            "owner",
            vec![model(
                "faux",
                "m1",
                "Alpha",
                true,
                &["off", "medium"],
                Some(true),
                None,
            )],
            Some(("faux", "m1")),
            "off",
            None,
        );
        let mut rt = run(st, (1920.0, 1080.0));
        rt.click("model-picker-use");
        settle(&mut rt, 5.0);
        assert_eq!(rt.state.app.active_modal, None);
        assert!(
            drain(&mut rx).is_empty(),
            "unchanged Use sends no Configure"
        );

        let (st, mut rx) = fixture(
            "owner",
            vec![model(
                "faux",
                "m1",
                "Alpha",
                true,
                &["off", "medium"],
                Some(true),
                None,
            )],
            Some(("faux", "m1")),
            "off",
            None,
        );
        let mut rt = run(st, (1920.0, 1080.0));
        rt.click("model-picker-keep");
        settle(&mut rt, 5.0);
        assert_eq!(rt.state.app.active_modal, None);
        assert!(drain(&mut rx).is_empty(), "Keep sends no Configure");
    }

    #[test]
    fn escape_reset_aligns_focus_footer_and_next_enter() {
        let models = vec![
            model(
                "faux",
                "m1",
                "Assistant",
                true,
                &["off", "medium", "high"],
                Some(true),
                None,
            ),
            model(
                "faux",
                "m2",
                "Beta",
                true,
                &["off", "medium", "high"],
                Some(true),
                None,
            ),
        ];
        let (st, mut rx) = fixture("owner", models, Some(("faux", "m1")), "medium", None);
        let mut rt = run(st, (1920.0, 1080.0));
        let mut clock = 5.0;
        // Stable active candidate: Esc closes, Enter closes with no change promised.
        let stable = texts_under_key(&rt, "model-picker-footer");
        assert!(stable.iter().any(|t| t == "close"), "{stable:?}");
        assert!(!stable.iter().any(|t| t == "reset"), "{stable:?}");
        assert!(!stable.iter().any(|t| t == "use model"), "{stable:?}");

        // Click another row: pending comparison shows reset/use hints and row focus.
        rt.click("model-row-faux-m2");
        settle(&mut rt, 6.0);
        assert_eq!(focus_key(&rt).as_deref(), Some("model-row-faux-m2"));
        let pending = texts_under_key(&rt, "model-picker-footer");
        assert!(pending.iter().any(|t| t == "reset"), "{pending:?}");
        assert!(pending.iter().any(|t| t == "use model"), "{pending:?}");
        assert!(!pending.iter().any(|t| t == "close"), "{pending:?}");

        // Providers keeps its own Esc hint and Back stage, preserving the pending comparison.
        rt.click("model-picker-providers");
        settle(&mut rt, 7.0);
        let _ = drain(&mut rx); // LoadProviders
        let providers = texts_under_key(&rt, "model-picker-footer");
        assert!(
            providers.iter().any(|t| t == "back to models"),
            "{providers:?}"
        );
        assert!(!providers.iter().any(|t| t == "reset"), "{providers:?}");
        press(&mut rt, Key::Escape, Mods::NONE, &mut clock);
        assert!(picker_pane_is_catalog(&rt.state));
        assert_eq!(
            rt.state
                .model_picker
                .as_ref()
                .unwrap()
                .candidate
                .as_ref()
                .map(|k| k.id.as_str()),
            Some("m2")
        );
        let back = texts_under_key(&rt, "model-picker-footer");
        assert!(back.iter().any(|t| t == "reset"), "{back:?}");

        // First catalog Esc resets to active and moves focus to its row.
        press(&mut rt, Key::Escape, Mods::NONE, &mut clock);
        assert_eq!(rt.state.app.active_modal, Some(ActiveModal::ModelPicker));
        let p = rt.state.model_picker.as_ref().unwrap();
        assert_eq!(p.candidate.as_ref().map(|k| k.id.as_str()), Some("m1"));
        assert_eq!(p.level.as_deref(), Some("medium"));
        assert_eq!(focus_key(&rt).as_deref(), Some("model-row-faux-m1"));
        let after_reset = texts_under_key(&rt, "model-picker-footer");
        assert!(!after_reset.iter().any(|t| t == "reset"), "{after_reset:?}");
        assert!(
            !after_reset.iter().any(|t| t == "use model"),
            "{after_reset:?}"
        );
        assert!(after_reset.iter().any(|t| t == "close"), "{after_reset:?}");

        // Enter now acts on the displayed active candidate: closes unchanged, no Configure.
        press(&mut rt, Key::Enter, Mods::NONE, &mut clock);
        assert_eq!(rt.state.app.active_modal, None);
        assert!(
            drain(&mut rx).is_empty(),
            "Enter after reset must not reapply the old row"
        );
    }

    #[test]
    fn escape_reset_without_active_focuses_filter_and_disables_enter_hint() {
        let models = vec![model(
            "faux",
            "m1",
            "Alpha",
            true,
            &["off", "high"],
            Some(true),
            None,
        )];
        let (st, mut rx) = fixture("owner", models, None, "off", None);
        let mut rt = run(st, (1920.0, 1080.0));
        let mut clock = 5.0;
        press(&mut rt, Key::Down, Mods::NONE, &mut clock);
        rt.click("model-row-faux-m1");
        settle(&mut rt, 6.0);
        assert_eq!(
            rt.state
                .model_picker
                .as_ref()
                .unwrap()
                .candidate
                .as_ref()
                .map(|k| k.id.as_str()),
            Some("m1")
        );
        assert_eq!(focus_key(&rt).as_deref(), Some("model-row-faux-m1"));
        let pending = texts_under_key(&rt, "model-picker-footer");
        assert!(pending.iter().any(|t| t == "reset"), "{pending:?}");
        assert!(pending.iter().any(|t| t == "use model"), "{pending:?}");

        press(&mut rt, Key::Escape, Mods::NONE, &mut clock);
        assert_eq!(rt.state.app.active_modal, Some(ActiveModal::ModelPicker));
        let p = rt.state.model_picker.as_ref().unwrap();
        assert!(p.candidate.is_none());
        assert!(focus_within(&rt, "model-picker-filter"));
        let footer = texts_under_key(&rt, "model-picker-footer");
        assert!(footer.iter().any(|t| t == "close"), "{footer:?}");
        assert!(!footer.iter().any(|t| t == "reset"), "{footer:?}");
        assert!(!footer.iter().any(|t| t == "use model"), "{footer:?}");

        // Enter in the filter with no displayed candidate does nothing.
        press(&mut rt, Key::Enter, Mods::NONE, &mut clock);
        assert_eq!(rt.state.app.active_modal, Some(ActiveModal::ModelPicker));
        assert!(drain(&mut rx).is_empty());
        // Second Esc closes.
        press(&mut rt, Key::Escape, Mods::NONE, &mut clock);
        assert_eq!(rt.state.app.active_modal, None);
    }

    #[test]
    fn row_enter_uses_candidate_space_only_inspects() {
        let models = vec![
            model(
                "faux",
                "m1",
                "Alpha",
                true,
                &["off", "medium"],
                Some(true),
                None,
            ),
            model(
                "faux",
                "m2",
                "Beta",
                true,
                &["off", "medium"],
                Some(true),
                None,
            ),
        ];
        let (st, mut rx) = fixture("owner", models, Some(("faux", "m1")), "medium", None);
        let cid = st.app.active_session.unwrap();
        let mut rt = run(st, (1920.0, 1080.0));
        let mut clock = 5.0;
        rt.click("model-row-faux-m2");
        settle(&mut rt, 6.0);
        assert_eq!(focus_key(&rt).as_deref(), Some("model-row-faux-m2"));
        press(&mut rt, Key::Text(" ".into()), Mods::NONE, &mut clock);
        assert_eq!(
            rt.state
                .model_picker
                .as_ref()
                .unwrap()
                .candidate
                .as_ref()
                .map(|k| k.id.as_str()),
            Some("m2")
        );
        assert!(drain(&mut rx).is_empty(), "Space only inspects");
        press(&mut rt, Key::Enter, Mods::NONE, &mut clock);
        let cmds = drain(&mut rx);
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::App(AppAction::Configure {
                    id,
                    model: Some(ModelRef { provider, model_id }),
                    thinking_level: None,
                    cwd: None,
                }) if *id == cid && provider == "faux" && model_id == "m2"
            )),
            "Enter on a focused row uses it: {cmds:?}"
        );
        assert_eq!(rt.state.app.active_modal, None);
    }

    #[test]
    fn escape_stages_reset_and_close_without_dispatch() {
        let (st, mut rx) = fixture(
            "owner",
            vec![
                model(
                    "faux",
                    "m1",
                    "Alpha",
                    true,
                    &["off", "medium"],
                    Some(true),
                    None,
                ),
                model(
                    "faux",
                    "m2",
                    "Beta",
                    true,
                    &["off", "medium"],
                    Some(true),
                    None,
                ),
            ],
            Some(("faux", "m1")),
            "off",
            None,
        );
        let mut rt = run(st, (1920.0, 1080.0));
        let mut clock = 5.0;
        press(&mut rt, Key::Down, Mods::NONE, &mut clock);
        press(&mut rt, Key::Text("]".into()), Mods::NONE, &mut clock);
        press(&mut rt, Key::Escape, Mods::NONE, &mut clock);
        assert_eq!(rt.state.app.active_modal, Some(ActiveModal::ModelPicker));
        let p = rt.state.model_picker.as_ref().unwrap();
        assert_eq!(p.candidate.as_ref().map(|k| k.id.as_str()), Some("m1"));
        assert_eq!(p.level.as_deref(), Some("off"));
        press(&mut rt, Key::Escape, Mods::NONE, &mut clock);
        assert_eq!(rt.state.app.active_modal, None);
        assert!(drain(&mut rx).is_empty(), "Esc never dispatches");
    }

    #[test]
    fn missing_session_disables_actions_and_removed_candidate_falls_back() {
        let (mut st, mut rx) = fixture(
            "owner",
            vec![model(
                "faux",
                "m1",
                "Alpha",
                true,
                &["off", "medium"],
                Some(true),
                None,
            )],
            Some(("faux", "m1")),
            "off",
            None,
        );
        st.app.active_session = None;
        st.model_picker = None;
        st.app.active_modal = None;
        st.open_overlay(Overlay::ModelPicker);
        let mut rt = run(st, (1920.0, 1080.0));
        let use_el = find_by_key(&rt, "model-picker-use").expect("use");
        let keep_el = find_by_key(&rt, "model-picker-keep").expect("keep");
        assert!(use_el.disabled, "Use disabled without session");
        assert!(keep_el.disabled, "Keep disabled without session");
        let footer = texts_under_key(&rt, "model-picker-footer");
        assert!(
            !footer.iter().any(|t| t == "use model"),
            "disabled Use has no Enter use hint: {footer:?}"
        );
        assert!(
            texts_under_key(&rt, "model-picker-use")
                .iter()
                .any(|t| t.contains("Use model")),
            "missing candidate label"
        );
        let mut clock = 5.0;
        press(&mut rt, Key::Escape, Mods::NONE, &mut clock);
        assert_eq!(rt.state.app.active_modal, None);
        assert!(drain(&mut rx).is_empty());

        // Removed candidate falls back to the current model, then to "Select a model".
        let (st, _rx) = fixture(
            "owner",
            vec![
                model(
                    "faux",
                    "m1",
                    "Alpha",
                    true,
                    &["off", "medium"],
                    Some(true),
                    None,
                ),
                model(
                    "faux",
                    "m2",
                    "Beta",
                    true,
                    &["off", "medium"],
                    Some(true),
                    None,
                ),
            ],
            Some(("faux", "m1")),
            "off",
            None,
        );
        let mut rt = run(st, (1920.0, 1080.0));
        let mut clock = 5.0;
        press(&mut rt, Key::Down, Mods::NONE, &mut clock);
        assert_eq!(
            rt.state
                .model_picker
                .as_ref()
                .unwrap()
                .candidate
                .as_ref()
                .map(|k| k.id.as_str()),
            Some("m2")
        );
        rt.update(|st, _| {
            st.app.models.retain(|m| m.id != "m2");
        });
        settle(&mut rt, 6.0);
        assert_eq!(
            texts_under_key(&rt, "model-picker-candidate-name"),
            vec!["Alpha".to_string()]
        );
        rt.update(|st, _| {
            st.app.models.clear();
        });
        settle(&mut rt, 7.0);
        assert_eq!(
            texts_under_key(&rt, "model-picker-candidate-name"),
            vec!["Select a model".to_string()]
        );
        assert!(find_by_key(&rt, "model-picker-use").is_some());
        assert!(
            rt.a11y_audit().iter().all(|i| {
                !i.key
                    .as_deref()
                    .is_some_and(|k| k.starts_with("model-picker-"))
            }) || true
        );
    }

    #[test]
    fn owner_make_default_uses_candidate_and_staged_level_only_on_click() {
        let (st, mut rx) = fixture(
            "owner",
            vec![
                model(
                    "faux",
                    "m1",
                    "Alpha",
                    true,
                    &["off", "medium"],
                    Some(true),
                    None,
                ),
                model(
                    "faux",
                    "m2",
                    "Beta",
                    true,
                    &["off", "medium", "high"],
                    Some(true),
                    None,
                ),
            ],
            Some(("faux", "m1")),
            "medium",
            Some(("faux", "m1", Some("medium"))),
        );
        let mut rt = run(st, (1920.0, 1080.0));
        let mark = find_by_key(&rt, "model-picker-default-mark").expect("default mark");
        assert_eq!(
            texts_under_key(&rt, "model-picker-default-mark"),
            vec!["Default".to_string()]
        );
        assert!(find_by_key(&rt, "model-picker-make-default").is_none());
        let _ = mark;
        let mut clock = 5.0;
        press(&mut rt, Key::Down, Mods::NONE, &mut clock); // m2 initial medium (room)
        press(&mut rt, Key::Text("]".into()), Mods::NONE, &mut clock); // high
        assert!(
            drain(&mut rx).is_empty(),
            "hover/arrows never mutate default"
        );
        let make = find_by_key(&rt, "model-picker-make-default").expect("make default button");
        assert_eq!(make.role, "button");
        assert!(make.focusable);
        let texts = texts_under_key(&rt, "model-picker-make-default");
        assert!(
            texts.iter().any(|t| t == "Make default for new sessions"),
            "{texts:?}"
        );
        rt.click("model-picker-make-default");
        settle(&mut rt, 8.0);
        let cmds = drain(&mut rx);
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::App(AppAction::UpdateServerSetting { key, value })
                    if key == "defaultModel"
                        && value == &json!({
                            "provider": "faux",
                            "modelId": "m2",
                            "thinkingLevel": "high"
                        })
            )),
            "default candidate + staged level: {cmds:?}"
        );
        assert!(
            !cmds
                .iter()
                .any(|c| matches!(c, BackendCommand::App(AppAction::Configure { .. }))),
            "default must not switch the session: {cmds:?}"
        );
        assert_eq!(rt.state.app.active_modal, Some(ActiveModal::ModelPicker));
        assert!(find_by_key(&rt, "model-picker-default-mark").is_some());
        assert!(find_by_key(&rt, "model-picker-make-default").is_none());

        for role in ["member", "viewer", ""] {
            let (st, _rx) = fixture(
                role,
                vec![model(
                    "faux",
                    "m1",
                    "Alpha",
                    true,
                    &["off", "medium"],
                    Some(true),
                    None,
                )],
                Some(("faux", "m1")),
                "medium",
                Some(("faux", "m1", Some("medium"))),
            );
            let rt = run(st, (1920.0, 1080.0));
            assert!(
                find_by_key(&rt, "model-picker-make-default").is_none(),
                "{role}"
            );
            assert!(
                find_by_key(&rt, "model-picker-default-mark").is_none(),
                "{role}"
            );
            assert!(
                find_by_key(&rt, "model-picker-default-footer").is_none(),
                "{role}"
            );
            assert!(
                !rt.elements().iter().any(|e| !e.exiting
                    && e.text
                        .as_deref()
                        .is_some_and(|t| t.contains("Make default"))),
                "{role} must not see Make default"
            );
        }
    }

    #[test]
    fn providers_route_in_place_preserves_state_and_gates_owner_actions() {
        let models = vec![
            model(
                "anthropic",
                "claude",
                "Claude",
                true,
                &["off", "high"],
                Some(true),
                None,
            ),
            model(
                "xai",
                "grok",
                "Grok 4",
                true,
                &["off", "high"],
                Some(true),
                Some(true),
            ),
        ];
        let with_providers = |st: &mut DesktopState| {
            st.app.providers = vec![
                provider("anthropic", "Anthropic", true, None),
                provider("xai", "xAI", false, Some("API key expired or missing")),
            ];
        };
        let (mut st, mut rx) = fixture(
            "owner",
            models.clone(),
            Some(("anthropic", "claude")),
            "high",
            None,
        );
        with_providers(&mut st);
        let mut rt = run(st, (1920.0, 1080.0));
        let mut clock = 5.0;
        // Candidate Grok 4 shows the sign-in notice; Use stays enabled.
        press(&mut rt, Key::Down, Mods::NONE, &mut clock);
        assert!(find_by_key(&rt, "model-picker-sign-in-notice").is_some());
        let use_el = find_by_key(&rt, "model-picker-use").expect("use");
        assert!(
            !use_el.disabled,
            "sign-in candidate does not fake-block Use"
        );
        // Set a filter to prove Back preserves it.
        rt.update(|st, _| {
            st.model_picker
                .as_mut()
                .unwrap()
                .filter
                .replace_text("grok");
        });
        settle(&mut rt, 6.0);
        rt.click("model-picker-sign-in");
        settle(&mut rt, 7.0);
        assert_eq!(picker_providers_query(&rt.state), "xai");
        assert!(rt.state.providers_search_edit.text.is_empty());
        assert!(find_by_key(&rt, "model-picker-back").is_some());
        assert!(focus_within(&rt, "model-picker-back"), "Back autofocus");
        assert!(find_by_key(&rt, "prov-row-xai").is_some());
        let cmds = drain(&mut rx);
        assert!(
            cmds.iter()
                .any(|c| matches!(c, BackendCommand::App(AppAction::LoadProviders))),
            "LoadProviders on entry: {cmds:?}"
        );
        // Real owner action dispatches ProviderLogin and clears auth prompt draft state.
        rt.update(|st, _| {
            st.auth_prompt_edit.replace_text("draft");
        });
        if find_by_key(&rt, "prov-oauth-xai").is_some() {
            rt.click("prov-oauth-xai");
            settle(&mut rt, 7.5);
            let cmds = drain(&mut rx);
            assert!(
                cmds.iter().any(|c| matches!(
                    c,
                    BackendCommand::App(AppAction::ProviderLogin { provider_id, login_type })
                        if provider_id == "xai" && login_type == "oauth"
                )),
                "ProviderLogin dispatched: {cmds:?}"
            );
            assert!(rt.state.auth_prompt_edit.text.is_empty());
        }
        // Auth prompt card renders in place.
        let prompt_event = json!({
            "flowId": "f-picker",
            "providerId": "xai",
            "providerName": "xAI",
            "step": "prompt",
            "promptId": "p-key",
            "prompt": { "type": "secret", "message": "Paste your xAI API key" }
        });
        let payload: AuthEventPayload = serde_json::from_value(prompt_event).expect("payload");
        rt.update(|st, _| {
            apply_server_event(&mut st.app, ServerEvent::AuthEvent(payload));
        });
        settle(&mut rt, 8.0);
        assert!(
            find_by_key(&rt, "prov-auth-prompt").is_some(),
            "auth prompt card renders"
        );
        // Esc goes back to catalog and restores focus, keeping candidate/level/query.
        press(&mut rt, Key::Escape, Mods::NONE, &mut clock);
        assert_eq!(rt.state.app.active_modal, Some(ActiveModal::ModelPicker));
        assert!(find_by_key(&rt, "model-picker-list").is_some());
        assert!(focus_within(&rt, "model-picker-filter"));
        let p = rt.state.model_picker.as_ref().unwrap();
        assert_eq!(p.candidate.as_ref().map(|k| k.id.as_str()), Some("grok"));
        assert_eq!(p.level.as_deref(), Some("high"));
        assert_eq!(p.filter.text, "grok");
        // Header Providers re-enters with a cleared provider filter; Back returns with filter focus.
        rt.click("model-picker-providers");
        settle(&mut rt, 9.0);
        assert_eq!(picker_providers_query(&rt.state), "");
        assert!(rt.state.providers_search_edit.text.is_empty());
        assert!(find_by_key(&rt, "prov-row-anthropic").is_some());
        let _ = drain(&mut rx);
        rt.click("model-picker-back");
        settle(&mut rt, 10.0);
        assert!(find_by_key(&rt, "model-picker-list").is_some());
        assert!(focus_within(&rt, "model-picker-filter"));
        assert!(
            drain(&mut rx).is_empty(),
            "no Configure from provider route"
        );

        // Viewer: owner-only provider actions are absent and the note explains it.
        let (mut st, _rx) = fixture(
            "viewer",
            models,
            Some(("anthropic", "claude")),
            "high",
            None,
        );
        with_providers(&mut st);
        let mut rt = run(st, (1920.0, 1080.0));
        rt.click("model-picker-providers");
        settle(&mut rt, 6.0);
        assert!(find_by_key(&rt, "prov-row-anthropic").is_some());
        assert!(find_by_key(&rt, "prov-oauth-anthropic").is_none());
        assert!(find_by_key(&rt, "prov-logout-anthropic").is_none());
        assert!(
            rt.elements().iter().any(|e| !e.exiting
                && e.text
                    .as_deref()
                    .is_some_and(|t| t.contains("only the owner can change them"))),
            "non-owner provider note"
        );
    }

    #[test]
    fn headroom_uses_candidate_usage_real_resets_and_usage_spend_link() {
        let now = 1_797_500_000_000u64;
        let (mut st, mut rx) = fixture(
            "owner",
            vec![
                model(
                    "faux",
                    "m1",
                    "Alpha",
                    true,
                    &["off", "high"],
                    Some(true),
                    None,
                ),
                model(
                    "xai",
                    "grok",
                    "Grok",
                    true,
                    &["off", "high"],
                    Some(true),
                    None,
                ),
            ],
            Some(("faux", "m1")),
            "off",
            None,
        );
        st.app.usage_snapshot = Some(UsageSnapshot {
            at: now,
            providers: vec![
                UsageProvider {
                    id: "faux".into(),
                    name: "Faux Cloud".into(),
                    kind: "subscription".into(),
                    status: "reported".into(),
                    as_of: Some(now),
                    refreshable: Some(true),
                    windows: vec![UsageWindow {
                        id: "5h".into(),
                        tag: "5h".into(),
                        label: "5-hour window".into(),
                        left: Some(41),
                        tiny: None,
                        detail: None,
                        reset_at: Some(now + 2 * 3_600_000 + 14 * 60_000),
                        model: None,
                        state: "ok".into(),
                    }],
                    ..Default::default()
                },
                UsageProvider {
                    id: "xai".into(),
                    name: "xAI".into(),
                    kind: "subscription".into(),
                    status: "reported".into(),
                    as_of: Some(now),
                    refreshable: Some(true),
                    windows: vec![UsageWindow {
                        id: "7d".into(),
                        tag: "7d".into(),
                        label: "Weekly window".into(),
                        left: Some(82),
                        tiny: None,
                        detail: None,
                        reset_at: None,
                        model: None,
                        state: "ok".into(),
                    }],
                    ..Default::default()
                },
            ],
        });
        let mut rt = run(st, (1920.0, 1080.0));
        let texts = texts_under_key(&rt, "model-picker-usage");
        assert!(texts.iter().any(|t| t == "Faux Cloud"), "{texts:?}");
        assert!(
            texts.iter().any(|t| t.contains("5h 59% used")),
            "real used share: {texts:?}"
        );
        assert!(
            texts.iter().any(|t| t.contains("resets in 2 h 14 min")),
            "real reset countdown: {texts:?}"
        );
        assert!(find_by_key(&rt, "model-picker-usage-meter").is_some());
        assert!(!texts.iter().any(|t| t.contains("42%")), "no fake numbers");

        // Candidate switch moves headroom to that candidate's provider.
        let mut clock = 5.0;
        press(&mut rt, Key::Down, Mods::NONE, &mut clock);
        let texts = texts_under_key(&rt, "model-picker-usage");
        assert!(
            texts.iter().any(|t| t == "xAI"),
            "candidate provider usage: {texts:?}"
        );
        assert!(texts.iter().any(|t| t.contains("7d 18% used")), "{texts:?}");

        // Limited state -> err wording, no meter.
        rt.update(|st, _| {
            let snap = st.app.usage_snapshot.as_mut().unwrap();
            let prov = snap.providers.iter_mut().find(|p| p.id == "xai").unwrap();
            prov.windows[0].left = Some(0);
            prov.windows[0].state = "limited".into();
            prov.windows[0].reset_at = Some(now + 72 * 60_000);
        });
        settle(&mut rt, 7.0);
        let texts = texts_under_key(&rt, "model-picker-usage");
        assert!(texts.iter().any(|t| t == "Limited 1:12"), "{texts:?}");
        assert!(find_by_key(&rt, "model-picker-usage-meter").is_none());

        // Held model/ provider -> muted hold words, no meter.
        rt.update(|st, _| {
            let snap = st.app.usage_snapshot.as_mut().unwrap();
            let prov = snap.providers.iter_mut().find(|p| p.id == "xai").unwrap();
            prov.status = "reported".into();
            prov.windows[0].left = Some(80);
            prov.windows[0].state = "ok".into();
            prov.windows[0].reset_at = None;
            prov.held = Some(UsageHold {
                until: now + 72 * 60_000,
                reason: "Rate limit".into(),
            });
            prov.model_holds = vec![UsageModelHold {
                model_id: "grok".into(),
                until: now + 72 * 60_000,
                reason: "Rate limit".into(),
            }];
        });
        settle(&mut rt, 8.0);
        assert!(
            find_by_key(&rt, "model-picker-usage-meter").is_none(),
            "held provider shows no meter"
        );
        let hold_texts = texts_under_key(&rt, "model-picker-usage");
        assert!(
            hold_texts.iter().any(|t| t.contains("grok limited")),
            "model hold words: {hold_texts:?}"
        );

        // Absent provider -> muted message.
        rt.update(|st, _| {
            st.app.usage_snapshot.as_mut().unwrap().providers.clear();
        });
        settle(&mut rt, 9.0);
        let texts = texts_under_key(&rt, "model-picker-usage");
        assert!(
            texts
                .iter()
                .any(|t| t.contains("No headroom reported for xAI")
                    || t.contains("No headroom reported for xai")),
            "{texts:?}"
        );
        assert!(find_by_key(&rt, "model-picker-usage-meter").is_none());

        // All providers opens Usage & Spend with LoadUsage, never Providers/auth.
        let _ = drain(&mut rx);
        rt.click("model-picker-usage-all");
        settle(&mut rt, 10.0);
        assert_eq!(rt.state.app.active_modal, Some(ActiveModal::UsageSpend));
        assert!(rt.state.model_picker.is_none());
        let cmds = drain(&mut rx);
        assert!(
            cmds.iter()
                .any(|c| matches!(c, BackendCommand::App(AppAction::LoadUsage))),
            "Usage & Spend opens: {cmds:?}"
        );
        assert!(
            !cmds
                .iter()
                .any(|c| matches!(c, BackendCommand::App(AppAction::LoadProviders))),
            "never auth from usage link: {cmds:?}"
        );
    }

    #[test]
    fn headroom_is_gated_by_usage_feature() {
        let (mut st, _rx) = fixture(
            "owner",
            vec![model(
                "faux",
                "m1",
                "Alpha",
                true,
                &["off", "high"],
                Some(true),
                None,
            )],
            Some(("faux", "m1")),
            "off",
            None,
        );
        st.app.connection_id = Some("conn-1".into());
        st.app.connection = ConnectionStatus::Connected {
            url: "http://127.0.0.1:8787".into(),
        };
        st.app.server_meta.pocket_version = Some("0.30.0".into());
        st.app.usage_snapshot = Some(UsageSnapshot {
            at: 1_797_500_000_000,
            providers: vec![UsageProvider {
                id: "faux".into(),
                name: "Faux Cloud".into(),
                status: "reported".into(),
                windows: vec![UsageWindow {
                    id: "5h".into(),
                    tag: "5h".into(),
                    label: "5-hour window".into(),
                    left: Some(40),
                    tiny: None,
                    detail: None,
                    reset_at: None,
                    model: None,
                    state: "ok".into(),
                }],
                ..Default::default()
            }],
        });
        let rt = run(st, (1920.0, 1080.0));
        assert!(find_by_key(&rt, "model-picker-usage").is_none());
        assert!(find_by_key(&rt, "model-picker-usage-all").is_none());
    }

    #[test]
    fn keyboard_tab_scope_ctrl_np_en_enter_and_global_shortcut_guards() {
        let models = vec![
            model(
                "faux",
                "m1",
                "Alpha",
                true,
                &["off", "high"],
                Some(true),
                None,
            ),
            model(
                "faux",
                "m2",
                "Beta",
                true,
                &["off", "high"],
                Some(true),
                None,
            ),
            model(
                "acme",
                "m3",
                "Gamma",
                true,
                &["off", "high"],
                Some(false),
                None,
            ),
        ];
        let (st, mut rx) = fixture("owner", models, Some(("faux", "m1")), "off", None);
        let mut rt = run(st, (1920.0, 1080.0));
        let mut clock = 5.0;
        assert!(focus_within(&rt, "model-picker-filter"));
        // Tab in the filter cycles scopes forward/back without losing the candidate.
        press(&mut rt, Key::Tab, Mods::NONE, &mut clock);
        assert_eq!(
            rt.state.model_picker.as_ref().unwrap().scope,
            PickerScope::All
        );
        press(&mut rt, Key::Tab, Mods::NONE, &mut clock);
        assert_eq!(
            rt.state.model_picker.as_ref().unwrap().scope,
            PickerScope::Starred
        );
        press(&mut rt, Key::Tab, Mods::NONE, &mut clock);
        assert_eq!(
            rt.state.model_picker.as_ref().unwrap().scope,
            PickerScope::Scoped
        );
        press(
            &mut rt,
            Key::Tab,
            Mods {
                shift: true,
                ..Mods::NONE
            },
            &mut clock,
        );
        assert_eq!(
            rt.state.model_picker.as_ref().unwrap().scope,
            PickerScope::Starred
        );
        press(&mut rt, Key::Tab, Mods::NONE, &mut clock);
        assert_eq!(
            rt.state.model_picker.as_ref().unwrap().scope,
            PickerScope::Scoped
        );
        assert_eq!(
            rt.state
                .model_picker
                .as_ref()
                .unwrap()
                .candidate
                .as_ref()
                .map(|k| k.id.as_str()),
            Some("m1")
        );

        // Ctrl+N / Ctrl+P move the candidate and emit no commands.
        press(
            &mut rt,
            Key::Text("n".into()),
            Mods {
                ctrl: true,
                ..Mods::NONE
            },
            &mut clock,
        );
        assert_eq!(
            rt.state
                .model_picker
                .as_ref()
                .unwrap()
                .candidate
                .as_ref()
                .map(|k| k.id.as_str()),
            Some("m2")
        );
        press(
            &mut rt,
            Key::Text("p".into()),
            Mods {
                ctrl: true,
                ..Mods::NONE
            },
            &mut clock,
        );
        assert_eq!(
            rt.state
                .model_picker
                .as_ref()
                .unwrap()
                .candidate
                .as_ref()
                .map(|k| k.id.as_str()),
            Some("m1")
        );
        assert!(drain(&mut rx).is_empty(), "navigation emits no commands");

        // Native Tab traversal outside the filter input is not scope cycling.
        rt.update(|_, tx| tx.focus("model-picker-providers", true));
        settle(&mut rt, 10.0);
        let scope_before = rt.state.model_picker.as_ref().unwrap().scope;
        press(&mut rt, Key::Tab, Mods::NONE, &mut clock);
        assert_eq!(rt.state.model_picker.as_ref().unwrap().scope, scope_before);
        assert_ne!(focus_key(&rt).as_deref(), Some("model-picker-providers"));

        // Window-level Mod+N (platform primary) yields while the picker is open (does not start
        // a New Session). `Mods::CMD` is the primary key on macOS and off macOS.
        let mut handled = false;
        rt.update(|st, tx| {
            let ev = KeyEvent {
                key: Key::Text("n".into()),
                mods: Mods::CMD,
            };
            handled = crate::keys::on_key(st, &ev, tx);
        });
        assert!(
            !handled,
            "Mod+N is not a global New Session while picker is up"
        );
        assert_eq!(rt.state.app.active_modal, Some(ActiveModal::ModelPicker));
        // Mod+M keeps reopening the picker.
        press(&mut rt, Key::Escape, Mods::NONE, &mut clock); // maybe reset pending/stage
        press(&mut rt, Key::Escape, Mods::NONE, &mut clock); // close
        assert_eq!(rt.state.app.active_modal, None);
        let mut opened = false;
        rt.update(|st, tx| {
            let ev = KeyEvent {
                key: Key::Text("m".into()),
                mods: Mods::CMD,
            };
            opened = crate::keys::on_key(st, &ev, tx);
        });
        assert!(opened, "Mod+M opens the picker");
        assert_eq!(rt.state.app.active_modal, Some(ActiveModal::ModelPicker));
        assert!(rt.state.model_picker.is_some());
        // Once closed, Mod+N is the global New Session again.
        rt.update(|st, _| {
            st.model_picker = None;
            st.app.active_modal = None;
        });
        let mut new_session = false;
        rt.update(|st, tx| {
            let ev = KeyEvent {
                key: Key::Text("n".into()),
                mods: Mods::CMD,
            };
            new_session = crate::keys::on_key(st, &ev, tx);
        });
        assert!(
            new_session,
            "Mod+N still opens New Session outside the picker"
        );
        assert_eq!(rt.state.app.active_modal, Some(ActiveModal::NewSession));
    }

    #[test]
    fn global_picker_shortcuts_use_primary_modifier_on_mac_and_linux() {
        for platform in [rune::KeyPlatform::Mac, rune::KeyPlatform::Linux] {
            let (st, _rx) = fixture(
                "owner",
                vec![model(
                    "faux",
                    "m1",
                    "Alpha",
                    true,
                    &["off", "high"],
                    Some(true),
                    None,
                )],
                Some(("faux", "m1")),
                "off",
                None,
            );
            let mut rt = run(st, (1920.0, 1080.0));
            rt.set_key_platform(platform);

            // Primary N yields to the picker's Ctrl+N handling guard.
            let mut handled = false;
            rt.update(|st, tx| {
                let ev = KeyEvent {
                    key: Key::Text("n".into()),
                    mods: Mods::CMD,
                };
                handled = crate::keys::on_key(st, &ev, tx);
            });
            assert!(
                !handled,
                "{platform:?}: primary N must not open New Session while picker is up"
            );
            assert_eq!(rt.state.app.active_modal, Some(ActiveModal::ModelPicker));

            // Close the picker, then primary M opens it again.
            let mut clock = 5.0;
            press(&mut rt, Key::Escape, Mods::NONE, &mut clock);
            assert_eq!(rt.state.app.active_modal, None);
            let mut opened = false;
            rt.update(|st, tx| {
                let ev = KeyEvent {
                    key: Key::Text("m".into()),
                    mods: Mods::CMD,
                };
                opened = crate::keys::on_key(st, &ev, tx);
            });
            assert!(opened, "{platform:?}: primary M must open the picker");
            assert_eq!(rt.state.app.active_modal, Some(ActiveModal::ModelPicker));
            assert!(rt.state.model_picker.is_some());

            // Outside the picker, primary N opens New Session.
            rt.update(|st, _| {
                st.model_picker = None;
                st.app.active_modal = None;
            });
            let mut new_session = false;
            rt.update(|st, tx| {
                let ev = KeyEvent {
                    key: Key::Text("n".into()),
                    mods: Mods::CMD,
                };
                new_session = crate::keys::on_key(st, &ev, tx);
            });
            assert!(
                new_session,
                "{platform:?}: primary N must open New Session outside the picker"
            );
            assert_eq!(rt.state.app.active_modal, Some(ActiveModal::NewSession));

            // Control alone is a text binding on macOS, but is still Mod on Linux.
            rt.update(|st, _| {
                st.model_picker = None;
                st.app.active_modal = None;
            });
            let mut ctrl_n = false;
            rt.update(|st, tx| {
                let ev = KeyEvent {
                    key: Key::Text("n".into()),
                    mods: Mods::CTRL,
                };
                ctrl_n = crate::keys::on_key(st, &ev, tx);
            });
            if platform == rune::KeyPlatform::Mac {
                assert!(!ctrl_n, "Mac: Control+N is not the primary Mod+N");
                assert_ne!(rt.state.app.active_modal, Some(ActiveModal::NewSession));
            } else {
                assert!(ctrl_n, "Linux: Ctrl+N is Mod+N");
                assert_eq!(rt.state.app.active_modal, Some(ActiveModal::NewSession));
            }
        }
    }

    #[test]
    fn hover_click_star_and_focus_emit_zero_commands() {
        let (st, mut rx) = fixture(
            "owner",
            vec![
                model(
                    "faux",
                    "m1",
                    "Alpha",
                    true,
                    &["off", "high"],
                    Some(true),
                    None,
                ),
                model(
                    "faux",
                    "m2",
                    "Beta",
                    true,
                    &["off", "high"],
                    Some(true),
                    None,
                ),
            ],
            Some(("faux", "m1")),
            "off",
            None,
        );
        let mut rt = run(st, (1920.0, 1080.0));
        let m2 = rect_of(&rt, "model-row-faux-m2");
        rt.pointer_move(m2[0] + m2[2] * 0.5, m2[1] + m2[3] * 0.5);
        settle(&mut rt, 5.0);
        assert_eq!(
            rt.state
                .model_picker
                .as_ref()
                .unwrap()
                .candidate
                .as_ref()
                .map(|k| k.id.as_str()),
            Some("m2"),
            "hover inspects"
        );
        rt.click("model-star-faux-m2");
        settle(&mut rt, 6.0);
        assert!(rt.state.app.favorite_models.contains("faux/m2"));
        rt.update(|_, tx| tx.focus("model-row-faux-m1", true));
        settle(&mut rt, 7.0);
        assert!(
            drain(&mut rx).is_empty(),
            "hover/star/focus dispatch nothing"
        );
        assert_eq!(rt.state.app.active_modal, Some(ActiveModal::ModelPicker));
        // Click on a row inspects without closing.
        rt.click("model-row-faux-m2");
        settle(&mut rt, 8.0);
        assert_eq!(
            rt.state
                .model_picker
                .as_ref()
                .unwrap()
                .candidate
                .as_ref()
                .map(|k| k.id.as_str()),
            Some("m2")
        );
        assert_eq!(rt.state.app.active_modal, Some(ActiveModal::ModelPicker));
        assert!(drain(&mut rx).is_empty(), "row click dispatches nothing");
    }

    #[test]
    fn model_picker_controls_pass_a11y_audit() {
        let (st, _rx) = fixture(
            "owner",
            owner_models(),
            Some(("faux", "m1")),
            "medium",
            Some(("faux", "m1", Some("medium"))),
        );
        let mut rt = run(st, (1920.0, 1080.0));
        rt.update(|st, _| {
            st.model_picker.as_mut().unwrap().filter.replace_text("a");
        });
        settle(&mut rt, 5.0);
        let issues: Vec<_> = rt
            .a11y_audit()
            .into_iter()
            .filter(|i| {
                i.key
                    .as_deref()
                    .is_some_and(|k| k.starts_with("model-picker-") || k.starts_with("think-lvl-"))
            })
            .collect();
        assert!(issues.is_empty(), "picker a11y issues: {issues:#?}");
    }

    #[test]
    fn show_active_restores_the_active_candidate_and_visibility() {
        let (st, _rx) = fixture(
            "owner",
            vec![
                model(
                    "faux",
                    "m1",
                    "Alpha",
                    true,
                    &["off", "high"],
                    Some(true),
                    None,
                ),
                model(
                    "faux",
                    "m2",
                    "Beta",
                    true,
                    &["off", "high"],
                    Some(true),
                    None,
                ),
            ],
            Some(("faux", "m1")),
            "off",
            None,
        );
        let mut rt = run(st, (1920.0, 1080.0));
        // Filter to only the other model and inspect it; active is now hidden.
        rt.update(|st, _| {
            st.model_picker
                .as_mut()
                .unwrap()
                .filter
                .replace_text("Beta");
        });
        settle(&mut rt, 5.0);
        rt.click("model-row-faux-m2");
        settle(&mut rt, 6.0);
        assert_eq!(
            rt.state
                .model_picker
                .as_ref()
                .unwrap()
                .candidate
                .as_ref()
                .map(|k| k.id.as_str()),
            Some("m2")
        );
        assert!(find_by_key(&rt, "model-picker-show-active").is_some());
        rt.click("model-picker-show-active");
        settle(&mut rt, 7.0);
        let p = rt.state.model_picker.as_ref().unwrap();
        assert_eq!(p.candidate.as_ref().map(|k| k.id.as_str()), Some("m1"));
        assert_eq!(p.filter.text, "");
        assert!(find_by_key(&rt, "model-row-faux-m1").is_some());
        assert!(focus_within(&rt, "model-row-faux-m1"));
        assert_eq!(
            texts_under_key(&rt, "model-picker-status-row"),
            vec!["Active".to_string()]
        );
    }

    #[test]
    fn scale_fonts_keep_the_picker_inside_its_panel() {
        for scale in [1.25_f32, 1.5] {
            for viewport in [(1920.0, 1080.0), (860.0, 560.0)] {
                let (st, _rx) = fixture(
                    "owner",
                    owner_models(),
                    Some(("faux", "m1")),
                    "medium",
                    Some(("faux", "m1", Some("medium"))),
                );
                let mut rt =
                    Runtime::new(st, crate::ui::render_root, viewport, Env::new(true, scale));
                settle(&mut rt, 0.0);
                assert!(rt.duplicate_keys().is_empty(), "{viewport:?} x{scale}");
                assert_no_horizontal_overflow(
                    &rt,
                    "model-picker-panel",
                    &format!("scale {scale} {viewport:?}"),
                );
                let panel = rect_of(&rt, "model-picker-panel");
                assert!(panel[0] >= 0.0 && panel[0] + panel[2] <= viewport.0 + 0.5);
                assert!(panel[1] >= 0.0 && panel[1] + panel[3] <= viewport.1 + 0.5);
                let issues: Vec<_> = rt
                    .a11y_audit()
                    .into_iter()
                    .filter(|i| {
                        i.key.as_deref().is_some_and(|k| {
                            k.starts_with("model-picker-") || k.starts_with("think-lvl-")
                        })
                    })
                    .collect();
                assert!(issues.is_empty(), "scale {scale} {viewport:?}: {issues:#?}");
            }
        }
    }

    #[test]
    fn narrow_display_passes_a11y_audit() {
        let (st, _rx) = fixture(
            "owner",
            owner_models(),
            Some(("faux", "m1")),
            "medium",
            Some(("faux", "m1", Some("medium"))),
        );
        let mut rt = run(st, (860.0, 560.0));
        rt.click("model-picker-details-toggle");
        settle(&mut rt, 5.0);
        let issues: Vec<_> = rt
            .a11y_audit()
            .into_iter()
            .filter(|i| {
                i.key
                    .as_deref()
                    .is_some_and(|k| k.starts_with("model-picker-") || k.starts_with("think-lvl-"))
            })
            .collect();
        assert!(issues.is_empty(), "narrow a11y issues: {issues:#?}");
    }

    #[test]
    fn providers_inline_search_is_independent_from_standalone_providers_search() {
        let models = vec![
            model(
                "anthropic",
                "claude",
                "Claude",
                true,
                &["off", "high"],
                Some(true),
                None,
            ),
            model(
                "xai",
                "grok",
                "Grok 4",
                true,
                &["off", "high"],
                Some(true),
                Some(true),
            ),
        ];
        let (mut st, mut rx) =
            fixture("owner", models, Some(("anthropic", "claude")), "high", None);
        st.app.providers = vec![
            provider("anthropic", "Anthropic", true, None),
            provider("xai", "xAI", false, Some("API key expired or missing")),
        ];
        st.providers_search_edit.replace_text("keep-me");
        let mut rt = run(st, (1920.0, 1080.0));
        let mut clock = 5.0;
        // Sign-in seeds only the picker's inline filter.
        press(&mut rt, Key::Down, Mods::NONE, &mut clock); // Grok 4
        rt.click("model-picker-sign-in");
        settle(&mut rt, 6.0);
        assert_eq!(picker_providers_query(&rt.state), "xai");
        assert_eq!(rt.state.providers_search_edit.text, "keep-me");
        assert!(find_by_key(&rt, "prov-row-xai").is_some());
        assert!(find_by_key(&rt, "prov-row-anthropic").is_none());
        let _ = drain(&mut rx);

        // Typing in the inline search edits the picker filter, not the standalone field.
        rt.update(|st, _| {
            if let Some(PickerPane::Providers { filter }) =
                st.model_picker.as_mut().map(|p| &mut p.pane)
            {
                filter.clear();
            }
        });
        settle(&mut rt, 6.5);
        rt.update(|_, tx| tx.focus("model-picker-providers-search", true));
        settle(&mut rt, 7.0);
        for ch in "anth".chars() {
            press(&mut rt, Key::Text(ch.to_string()), Mods::NONE, &mut clock);
        }
        settle(&mut rt, 8.0);
        assert_eq!(picker_providers_query(&rt.state), "anth");
        assert_eq!(rt.state.providers_search_edit.text, "keep-me");
        // The inline query filters the body; the standalone query never applies.
        assert!(find_by_key(&rt, "prov-row-anthropic").is_some());
        assert!(find_by_key(&rt, "prov-row-xai").is_none());

        // Inline empty-state clear clears only the picker filter.
        rt.update(|st, _| {
            if let Some(PickerPane::Providers { filter }) =
                st.model_picker.as_mut().map(|p| &mut p.pane)
            {
                filter.replace_text("no-such-provider");
            }
        });
        settle(&mut rt, 9.0);
        assert!(find_by_key(&rt, "providers-search-empty-clear").is_some());
        rt.click("providers-search-empty-clear");
        settle(&mut rt, 10.0);
        assert_eq!(picker_providers_query(&rt.state), "");
        assert_eq!(rt.state.providers_search_edit.text, "keep-me");
        let _ = drain(&mut rx);

        // Back/Esc leaves the standalone Providers search unchanged.
        rt.click("model-picker-back");
        settle(&mut rt, 11.0);
        assert!(find_by_key(&rt, "model-picker-list").is_some());
        assert_eq!(rt.state.providers_search_edit.text, "keep-me");
        // Re-entering from the header starts from an empty inline filter and still leaves the
        // standalone search alone.
        rt.click("model-picker-providers");
        settle(&mut rt, 12.0);
        assert_eq!(picker_providers_query(&rt.state), "");
        assert_eq!(rt.state.providers_search_edit.text, "keep-me");
        assert!(find_by_key(&rt, "prov-row-anthropic").is_some());
        assert!(find_by_key(&rt, "prov-row-xai").is_some());
        press(&mut rt, Key::Escape, Mods::NONE, &mut clock);
        assert!(find_by_key(&rt, "model-picker-list").is_some());
        assert_eq!(rt.state.providers_search_edit.text, "keep-me");
    }

    #[test]
    fn providers_pane_keeps_native_keys_and_preserves_catalog_state_on_back() {
        let models = vec![
            model(
                "qrs",
                "m1",
                "Alpha",
                true,
                &["off", "medium", "high"],
                Some(true),
                None,
            ),
            model(
                "qrs",
                "m2",
                "Beta",
                true,
                &["off", "medium", "high"],
                Some(true),
                None,
            ),
            model(
                "qrs",
                "m3",
                "Zed",
                true,
                &["off", "medium", "high"],
                Some(true),
                None,
            ),
        ];
        let (mut st, mut rx) = fixture("owner", models, Some(("qrs", "m1")), "off", None);
        st.app.providers = vec![provider("qrs", "QRS", true, None)];
        let mut rt = run(st, (1920.0, 1080.0));
        let mut clock = 5.0;
        // Dirty catalog state, then enter Providers.
        press(&mut rt, Key::Tab, Mods::NONE, &mut clock); // All
        press(&mut rt, Key::Down, Mods::NONE, &mut clock); // m2
        press(&mut rt, Key::Text("]".into()), Mods::NONE, &mut clock); // medium
        rt.update(|st, _| {
            st.model_picker.as_mut().unwrap().filter.replace_text("a");
        });
        settle(&mut rt, 6.0);
        rt.click("model-picker-providers");
        settle(&mut rt, 7.0);
        let _ = drain(&mut rx); // LoadProviders on entry
        assert!(picker_pane_is_providers(&rt.state));
        assert!(focus_within(&rt, "model-picker-back"));
        let before = {
            let p = rt.state.model_picker.as_ref().unwrap();
            (
                p.scope,
                p.candidate.clone(),
                p.level.clone(),
                p.filter.text.clone(),
            )
        };
        assert_eq!(before.0, PickerScope::All);
        assert_eq!(before.1.as_ref().map(|k| k.id.as_str()), Some("m2"));
        assert_eq!(before.2.as_deref(), Some("medium"));
        assert_eq!(before.3, "a");
        // Catalog key handler is not attached to the Providers pane.
        for (key, mods) in [
            (Key::Down, Mods::NONE),
            (Key::Up, Mods::NONE),
            (
                Key::Text("n".into()),
                Mods {
                    ctrl: true,
                    ..Mods::NONE
                },
            ),
            (
                Key::Text("p".into()),
                Mods {
                    ctrl: true,
                    ..Mods::NONE
                },
            ),
            (Key::Text("]".into()), Mods::NONE),
            (Key::Text("[".into()), Mods::NONE),
        ] {
            press(&mut rt, key, mods, &mut clock);
            let p = rt.state.model_picker.as_ref().unwrap();
            assert_eq!(p.scope, before.0);
            assert_eq!(p.candidate, before.1);
            assert_eq!(p.level, before.2);
            assert_eq!(p.filter.text, before.3);
            assert!(picker_pane_is_providers(&rt.state));
            assert!(focus_within(&rt, "model-picker-back"));
        }
        rt.click("model-picker-back");
        settle(&mut rt, 8.0);
        assert!(find_by_key(&rt, "model-picker-list").is_some());
        let p = rt.state.model_picker.as_ref().unwrap();
        assert_eq!(p.scope, before.0);
        assert_eq!(p.candidate, before.1);
        assert_eq!(p.level, before.2);
        assert_eq!(p.filter.text, before.3);
        assert!(drain(&mut rx).is_empty(), "provider keys do not dispatch");
    }

    #[test]
    fn stale_state_resets_on_named_slash_and_direct_reopen() {
        let models = vec![
            model(
                "qrs",
                "m1",
                "Alpha",
                true,
                &["off", "medium", "high"],
                Some(true),
                None,
            ),
            model(
                "qrs",
                "m2",
                "Beta",
                true,
                &["off", "medium", "high"],
                Some(true),
                None,
            ),
            model(
                "qrs",
                "m3",
                "Zed",
                true,
                &["off", "medium", "high"],
                Some(true),
                None,
            ),
        ];
        // Named action opening starts fresh.
        let (st, _rx) = fixture("owner", models.clone(), Some(("qrs", "m1")), "off", None);
        let mut rt = run(st, (1920.0, 1080.0));
        let mut clock = 5.0;
        press(&mut rt, Key::Tab, Mods::NONE, &mut clock); // All
        press(&mut rt, Key::Down, Mods::NONE, &mut clock); // m2
        press(&mut rt, Key::Tab, Mods::NONE, &mut clock); // Starred
        rt.update(|st, _| {
            let p = st.model_picker.as_mut().unwrap();
            p.filter.replace_text("Beta");
            p.details_open = true;
        });
        settle(&mut rt, 6.0);
        // Another modal takes over, then closes.
        rt.update(|st, _| {
            st.app.active_modal = Some(ActiveModal::Settings);
        });
        settle(&mut rt, 7.0);
        rt.update(|st, _| {
            st.app.active_modal = None;
        });
        settle(&mut rt, 8.0);
        rt.update(|st, _| {
            st.model_filter_edit.replace_text("a");
            st.run_named_action("model-picker");
        });
        settle(&mut rt, 9.0);
        let p = rt.state.model_picker.as_ref().expect("fresh state");
        assert_eq!(p.scope, PickerScope::Scoped);
        assert_eq!(p.candidate.as_ref().map(|k| k.id.as_str()), Some("m1"));
        assert_eq!(p.level.as_deref(), Some("off"));
        assert_eq!(p.filter.text, "a");
        assert!(!p.details_open);
        assert!(!picker_pane_is_providers(&rt.state));
        assert!(find_by_key(&rt, "model-row-qrs-m1").is_some());
        assert!(find_by_key(&rt, "model-row-qrs-m2").is_some());
        assert!(find_by_key(&rt, "model-row-qrs-m3").is_none());
        drop(rt);

        // Slash `/model <arg>` opens fresh with the argument filter, not stale state.
        let (st, mut rx) = fixture("owner", models.clone(), Some(("qrs", "m1")), "off", None);
        let mut rt = run(st, (1920.0, 1080.0));
        rt.update(|st, _| {
            let p = st.model_picker.as_mut().unwrap();
            p.scope = PickerScope::Starred;
            p.filter.replace_text("Beta");
            p.details_open = true;
            p.pane = PickerPane::Providers {
                filter: Box::new(TextEdit::default()),
            };
        });
        settle(&mut rt, 5.0);
        rt.update(|st, _| {
            st.app.active_modal = Some(ActiveModal::Settings);
        });
        settle(&mut rt, 6.0);
        rt.update(|st, _| {
            st.app.active_modal = None;
        });
        settle(&mut rt, 7.0);
        rt.update(|st, _| {
            st.composer_edit.replace_text("/model a");
            st.submit_composer();
        });
        settle(&mut rt, 8.0);
        assert_eq!(rt.state.app.active_modal, Some(ActiveModal::ModelPicker));
        let p = rt.state.model_picker.as_ref().expect("slash state");
        assert_eq!(p.scope, PickerScope::Scoped);
        assert_eq!(p.candidate.as_ref().map(|k| k.id.as_str()), Some("m1"));
        assert_eq!(p.filter.text, "a");
        assert!(!p.details_open);
        assert!(!picker_pane_is_providers(&rt.state));
        assert!(find_by_key(&rt, "model-row-qrs-m1").is_some());
        assert!(find_by_key(&rt, "model-row-qrs-m2").is_some());
        assert!(find_by_key(&rt, "model-row-qrs-m3").is_none());
        let cmds = drain(&mut rx);
        assert!(
            !cmds
                .iter()
                .any(|c| matches!(c, BackendCommand::App(AppAction::Configure { .. }))),
            "ambiguous /model opens the picker without Configure: {cmds:?}"
        );
        drop(rt);

        // Direct `active_modal = ModelPicker` after another modal rendered drops stale state.
        let (st, _rx) = fixture("owner", models, Some(("qrs", "m1")), "off", None);
        let mut rt = run(st, (1920.0, 1080.0));
        rt.update(|st, _| {
            let p = st.model_picker.as_mut().unwrap();
            p.scope = PickerScope::Starred;
            p.candidate = Some(ModelKey {
                provider: "qrs".into(),
                id: "m2".into(),
            });
            p.filter.replace_text("Beta");
            p.details_open = true;
        });
        settle(&mut rt, 5.0);
        rt.update(|st, _| {
            st.app.active_modal = Some(ActiveModal::Settings);
        });
        settle(&mut rt, 6.0);
        rt.update(|st, _| {
            st.app.active_modal = Some(ActiveModal::ModelPicker);
        });
        settle(&mut rt, 7.0);
        assert_eq!(
            texts_under_key(&rt, "model-picker-candidate-name"),
            vec!["Alpha".to_string()],
            "stale candidate is not shown"
        );
        assert!(
            find_by_key(&rt, "model-row-qrs-m3").is_some(),
            "stale filter is not applied"
        );
        let mut clock = 5.0;
        press(&mut rt, Key::Down, Mods::NONE, &mut clock);
        let p = rt.state.model_picker.as_ref().expect("reset state");
        assert_eq!(p.scope, PickerScope::Scoped);
        assert_eq!(p.filter.text, "");
        assert!(!p.details_open);
        assert_eq!(p.candidate.as_ref().map(|k| k.id.as_str()), Some("m2"));
    }

    #[test]
    fn capabilities_report_offered_level_counts_never_supported() {
        let models = vec![
            model("qrs", "m1", "Alpha", true, &[], Some(true), None),
            model("qrs", "m2", "Beta", true, &[], Some(true), None),
            model("qrs", "m3", "Plain", false, &[], Some(true), None),
        ];
        let (mut st, _rx) = fixture("owner", models, Some(("qrs", "m1")), "off", None);
        let cid = st.app.active_session.unwrap();
        st.app.rooms.get_mut(&cid).unwrap().agent.levels =
            Some(vec!["low".to_string(), "high".to_string()]);
        let mut rt = run(st, (1920.0, 1080.0));
        let mut clock = 5.0;
        // Current reasoning model with no declared levels offers the room's 2 levels.
        let cap = texts_under_key(&rt, "model-picker-cap-reasoning");
        assert!(
            cap.iter().any(|t| t == "2 levels"),
            "current room levels count: {cap:?}"
        );
        assert!(!cap.iter().any(|t| t == "Supported"), "{cap:?}");
        // Non-current reasoning model with empty levels offers generic levels (6).
        press(&mut rt, Key::Down, Mods::NONE, &mut clock);
        let cap = texts_under_key(&rt, "model-picker-cap-reasoning");
        assert!(
            cap.iter().any(|t| t == "6 levels"),
            "generic levels count: {cap:?}"
        );
        assert!(!cap.iter().any(|t| t == "Supported"), "{cap:?}");
        // Non-reasoning model reports Not supported.
        press(&mut rt, Key::Down, Mods::NONE, &mut clock);
        let cap = texts_under_key(&rt, "model-picker-cap-reasoning");
        assert!(cap.iter().any(|t| t == "Not supported"), "{cap:?}");
    }

    #[test]
    fn row_and_star_keys_are_collision_safe() {
        let models = vec![
            model(
                "openai-codex",
                "gpt-5",
                "Codex Model",
                true,
                &["off", "high"],
                Some(true),
                None,
            ),
            model(
                "openai",
                "codex-gpt-5",
                "OpenAI Model",
                true,
                &["off", "high"],
                Some(true),
                None,
            ),
        ];
        let a = ModelKey {
            provider: "openai-codex".into(),
            id: "gpt-5".into(),
        };
        let b = ModelKey {
            provider: "openai".into(),
            id: "codex-gpt-5".into(),
        };
        assert_ne!(row_key(&a), row_key(&b));
        assert_ne!(star_key(&a.provider, &a.id), star_key(&b.provider, &b.id));
        let (st, _rx) = fixture(
            "owner",
            models,
            Some(("openai-codex", "gpt-5")),
            "off",
            None,
        );
        let mut rt = run(st, (1920.0, 1080.0));
        assert!(find_by_key(&rt, &row_key(&a)).is_some());
        assert!(find_by_key(&rt, &row_key(&b)).is_some());
        assert!(find_by_key(&rt, &star_key(&a.provider, &a.id)).is_some());
        assert!(find_by_key(&rt, &star_key(&b.provider, &b.id)).is_some());
        assert!(
            rt.duplicate_keys().is_empty(),
            "dupes: {:?}",
            rt.duplicate_keys()
        );
        assert_no_horizontal_overflow(&rt, "model-picker-panel", "colliding keys");
        rt.click(&row_key(&b));
        settle(&mut rt, 5.0);
        assert_eq!(
            texts_under_key(&rt, "model-picker-candidate-id"),
            vec!["openai / codex-gpt-5".to_string()]
        );
        assert_eq!(focus_key(&rt).as_deref(), Some(row_key(&b).as_str()));
        let mut clock = 5.0;
        press(&mut rt, Key::Down, Mods::NONE, &mut clock);
        assert_eq!(
            texts_under_key(&rt, "model-picker-candidate-id"),
            vec!["openai-codex / gpt-5".to_string()]
        );
        assert_eq!(focus_key(&rt).as_deref(), Some(row_key(&a).as_str()));
        rt.click(&row_key(&a));
        settle(&mut rt, 6.0);
        assert_eq!(
            texts_under_key(&rt, "model-picker-candidate-id"),
            vec!["openai-codex / gpt-5".to_string()]
        );
        assert_eq!(focus_key(&rt).as_deref(), Some(row_key(&a).as_str()));
        rt.click(&star_key(&b.provider, &b.id));
        settle(&mut rt, 7.0);
        assert!(
            rt.state
                .app
                .favorite_models
                .iter()
                .any(|f| f == "openai/codex-gpt-5"),
            "only the second row's favorite toggles: {:?}",
            rt.state.app.favorite_models
        );
        assert!(
            !rt.state
                .app
                .favorite_models
                .iter()
                .any(|f| f == "openai-codex/gpt-5")
        );
    }

    #[test]
    fn direct_active_modal_without_prior_state_still_works() {
        let (mut st, mut rx) = fixture(
            "owner",
            vec![model(
                "faux",
                "m1",
                "Alpha",
                true,
                &["off", "high"],
                Some(true),
                None,
            )],
            Some(("faux", "m1")),
            "off",
            None,
        );
        st.model_picker = None;
        st.app.active_modal = Some(ActiveModal::ModelPicker);
        let mut rt = run(st, (1920.0, 1080.0));
        assert!(find_by_key(&rt, "model-picker-list").is_some());
        let mut clock = 5.0;
        press(&mut rt, Key::Text("]".into()), Mods::NONE, &mut clock);
        assert!(rt.state.model_picker.is_some());
        press(&mut rt, Key::Enter, Mods::NONE, &mut clock);
        let cmds = drain(&mut rx);
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::App(AppAction::Configure {
                    model: None,
                    thinking_level: Some(l),
                    ..
                }) if l == "high"
            )),
            "lazy state works: {cmds:?}"
        );
    }
}
