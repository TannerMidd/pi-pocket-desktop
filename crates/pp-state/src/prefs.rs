use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use pp_protocol::types::ConversationId;
use serde::{Deserialize, Serialize};

use crate::kept_widgets::KeptWidgets;
use crate::themes::{ColumnWidth, Density, ThemeLook, ThinkingMode};

/// Maximum number of sent prompts persisted in `LocalPrefs::sent_history`.
pub const MAX_SENT_HISTORY: usize = 100;

/// Most prompts kept for one `(server origin, person)` scope (web `HISTORY_MAX`, X-154).
pub const MAX_SCOPED_HISTORY: usize = 200;

/// Most viewed diff marks kept for one scope (X-93).
pub const MAX_SCOPED_VIEWED: usize = 2_000;

/// Most Mark unread marks kept for one scope (X-142).
pub const MAX_SCOPED_UNREAD: usize = 1_000;

/// Most pinned sessions kept in user order for one scope (P-016).
pub const MAX_SCOPED_PINS: usize = 1_000;

/// Most sidebar fold-state keys kept for one scope (X-329).
pub const MAX_SCOPED_CLOSED_GROUPS: usize = 512;

/// Prefix of sidebar fold keys stored in [`crate::AppState::expanded_groups`] (X-329).
pub const SIDEBAR_GROUP_KEY_PREFIX: &str = "sb-";

/// Key stored in [`ScopedPrefs::closed_groups`] when Priority's Quiet group (which starts
/// folded by default) was opened by the user (web `!key` convention, X-329).
pub const QUIET_OPEN_PREF_KEY: &str = "!sb-group:quiet";

/// Most scopes kept in the file: the newest stay (X-154).
pub const MAX_PREF_SCOPES: usize = 32;

/// Most dismissed extension start-up notice module names kept per server origin (X-209).
pub const MAX_DISMISSED_EXT_NOTICES_PER_ORIGIN: usize = 200;

/// Most per-kind entry presentation modes kept (web `MODE_LIMIT`, X-175).
pub const MAX_PRESENTATION_MODES: usize = 256;

/// Most status line slot ids kept in `status_order` / `status_hidden` (P-116).
pub const MAX_STATUS_SLOTS: usize = 64;

/// `true` when `mode` is one of the web's `PRESENTATION_MODES` (`open`, `folded`, `hidden`).
pub fn is_valid_presentation_mode(mode: &str) -> bool {
    matches!(mode, "open" | "folded" | "hidden")
}

/// Ordered map of per-kind entry presentation modes, oldest first and newest last
/// (web `choosePresentationMode` in `web/entry-presentation.js`, X-175 / X-268).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PresentationModes {
    entries: Vec<(String, String)>,
}

/// Iterator over `(kind, mode)` pairs in [`PresentationModes`], oldest first.
pub struct PresentationModesIter<'a>(std::slice::Iter<'a, (String, String)>);

impl<'a> Iterator for PresentationModesIter<'a> {
    type Item = (&'a String, &'a String);

    fn next(&mut self) -> Option<Self::Item> {
        self.0.next().map(|(k, v)| (k, v))
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        self.0.size_hint()
    }
}

impl ExactSizeIterator for PresentationModesIter<'_> {}

impl PresentationModes {
    pub fn new() -> Self {
        Self {
            entries: Vec::new(),
        }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn get(&self, kind: &str) -> Option<&String> {
        self.entries.iter().find(|(k, _)| k == kind).map(|(_, v)| v)
    }

    pub fn contains_key(&self, kind: &str) -> bool {
        self.entries.iter().any(|(k, _)| k == kind)
    }

    pub fn iter(&self) -> PresentationModesIter<'_> {
        PresentationModesIter(self.entries.iter())
    }

    /// Inserts `(kind, mode)` at the end (newest), moving an existing `kind` to the end.
    pub fn insert(&mut self, kind: String, mode: String) -> Option<String> {
        let prev = self
            .entries
            .iter()
            .position(|(k, _)| k == &kind)
            .map(|idx| self.entries.remove(idx).1);
        self.entries.push((kind, mode));
        prev
    }

    /// Records `mode` for `kind` at the end (newest) and evicts the oldest entries past
    /// [`MAX_PRESENTATION_MODES`]. Returns `false` (leaving order untouched) if `mode` is
    /// invalid or `kind` already has `mode` (web `choosePresentationMode`, X-268).
    pub fn choose(&mut self, kind: &str, mode: &str) -> bool {
        if !is_valid_presentation_mode(mode) {
            return false;
        }
        if self.get(kind).map(String::as_str) == Some(mode) {
            return false;
        }
        self.entries.retain(|(k, _)| k != kind);
        self.entries.push((kind.to_string(), mode.to_string()));
        if self.entries.len() > MAX_PRESENTATION_MODES {
            let excess = self.entries.len() - MAX_PRESENTATION_MODES;
            self.entries.drain(0..excess);
        }
        true
    }

    /// Drops invalid modes and evicts the oldest entries past [`MAX_PRESENTATION_MODES`].
    pub fn trim(&mut self) {
        self.entries
            .retain(|(_, mode)| is_valid_presentation_mode(mode));
        if self.entries.len() > MAX_PRESENTATION_MODES {
            let excess = self.entries.len() - MAX_PRESENTATION_MODES;
            self.entries.drain(0..excess);
        }
    }
}

impl<'a> IntoIterator for &'a PresentationModes {
    type Item = (&'a String, &'a String);
    type IntoIter = PresentationModesIter<'a>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl Serialize for PresentationModes {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        use serde::ser::SerializeMap;

        let mut map = serializer.serialize_map(Some(self.entries.len()))?;
        for (kind, mode) in &self.entries {
            map.serialize_entry(kind, mode)?;
        }
        map.end()
    }
}

impl<'de> Deserialize<'de> for PresentationModes {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct PresentationModeVisitor;

        impl<'de> serde::de::Visitor<'de> for PresentationModeVisitor {
            type Value = PresentationModes;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("a map of entry kinds to presentation modes")
            }

            fn visit_unit<E>(self) -> Result<Self::Value, E>
            where
                E: serde::de::Error,
            {
                Ok(PresentationModes::new())
            }

            fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
            where
                A: serde::de::MapAccess<'de>,
            {
                let mut seen: HashMap<String, (usize, Option<String>)> = HashMap::new();
                let mut seq: usize = 0;

                while let Some((key, value)) = map.next_entry::<String, serde_json::Value>()? {
                    let valid = match value {
                        serde_json::Value::String(mode) if is_valid_presentation_mode(&mode) => {
                            Some(mode)
                        }
                        _ => None,
                    };
                    seen.insert(key, (seq, valid));
                    seq += 1;
                }

                let mut valid_entries: Vec<(usize, String, String)> = seen
                    .into_iter()
                    .filter_map(|(key, (order, mode))| mode.map(|m| (order, key, m)))
                    .collect();

                valid_entries.sort_unstable_by_key(|(order, _, _)| *order);
                if valid_entries.len() > MAX_PRESENTATION_MODES {
                    let excess = valid_entries.len() - MAX_PRESENTATION_MODES;
                    valid_entries.drain(0..excess);
                }

                Ok(PresentationModes {
                    entries: valid_entries
                        .into_iter()
                        .map(|(_, key, mode)| (key, mode))
                        .collect(),
                })
            }
        }

        deserializer.deserialize_any(PresentationModeVisitor)
    }
}

/// A sent prompt of one conversation (web `history.js` record, X-154).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct KeptPrompt {
    pub conversation: ConversationId,
    pub text: String,
}

/// A file uploaded to the server for a draft: its server path only, never the file (X-62).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct KeptAttachment {
    pub path: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub mime: String,
    #[serde(default)]
    pub size: u64,
}

/// A rail shortcut needs only a name and an ID, never widget source or state.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub struct WidgetShortcut {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct WidgetBookmarks {
    /// Oldest first, as in the web app's rail.
    pub favorites: Vec<WidgetShortcut>,
    /// Most recently opened first.
    pub recent: Vec<String>,
}

impl WidgetBookmarks {
    pub fn is_empty(&self) -> bool {
        self.favorites.is_empty() && self.recent.is_empty()
    }

    pub fn trim(&mut self) {
        let mut seen = std::collections::HashSet::new();
        self.favorites.retain(|item| {
            crate::is_widget_id(&item.id)
                && !item.name.trim().is_empty()
                && item.name.encode_utf16().count() <= 80
                && seen.insert(item.id.clone())
        });
        self.favorites.truncate(500);
        seen.clear();
        self.recent.retain(|id| crate::is_widget_id(id) && seen.insert(id.clone()));
        self.recent.truncate(50);
    }
}

/// What one person keeps on one server (web `person-storage.js`): keyed by the server origin and
/// the person id, never by a token (X-142, X-154, X-82, X-62, X-93).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ScopedPrefs {
    pub origin: String,
    pub person: String,
    /// Runs that ended before this server time are old news (web `pocket.peekSince`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seen_since: Option<u64>,
    /// Sessions marked unread (web `pocket.unread`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unread: Vec<ConversationId>,
    /// Sent prompts, oldest first, at most [`MAX_SCOPED_HISTORY`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub history: Vec<KeptPrompt>,
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub drafts: HashMap<ConversationId, String>,
    /// Protected Reply blocks, in UTF-8 byte offsets into the corresponding draft.
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub draft_quotes: HashMap<ConversationId, Vec<std::ops::Range<usize>>>,
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub attachments: HashMap<ConversationId, Vec<KeptAttachment>>,
    /// Viewed marks `"{cid}:{path}"`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub viewed_diffs: Vec<String>,
    /// Viewed marks with the patch hash `"{cid}:{path}@{hash}"`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub viewed_diff_keys: Vec<String>,
    /// Chosen server theme look id for this server and person (X-229).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub look: Option<String>,
    /// Pinned sessions in user order for this server and person (P-016).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pinned_sessions: Vec<ConversationId>,
    /// Sidebar fold state for this server and person (web `pocket.closedGroups`, X-329):
    /// `"sb-*"` keys mark folded groups; `"!sb-group:quiet"` marks Quiet opened.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub closed_groups: Vec<String>,
    /// The step of the first-run walkthrough that the owner of a new profile is at.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub setup_step: Option<String>,
    /// The workspace that the sidebar shows (web `workspace`); none for all sessions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace: Option<String>,
    #[serde(
        default,
        deserialize_with = "crate::kept_widgets::readable",
        skip_serializing_if = "WidgetBookmarks::is_empty"
    )]
    pub widget_bookmarks: WidgetBookmarks,
    /// The widgets that are open, and where.
    #[serde(
        default,
        deserialize_with = "crate::kept_widgets::readable",
        skip_serializing_if = "KeptWidgets::is_empty"
    )]
    pub widgets: KeptWidgets,
}

fn dedup_pinned_in_order(list: &mut Vec<ConversationId>) {
    let mut seen = std::collections::HashSet::with_capacity(list.len());
    list.retain(|id| seen.insert(*id));
    if list.len() > MAX_SCOPED_PINS {
        list.truncate(MAX_SCOPED_PINS);
    }
}

fn trim_closed_groups(list: &mut Vec<String>) {
    let mut seen = std::collections::HashSet::with_capacity(list.len());
    list.retain(|key| {
        let valid = key.starts_with(SIDEBAR_GROUP_KEY_PREFIX)
            || key
                .strip_prefix('!')
                .is_some_and(|rest| rest.starts_with(SIDEBAR_GROUP_KEY_PREFIX));
        valid && seen.insert(key.clone())
    });
    if list.len() > MAX_SCOPED_CLOSED_GROUPS {
        let excess = list.len() - MAX_SCOPED_CLOSED_GROUPS;
        list.drain(0..excess);
    }
}

impl ScopedPrefs {
    /// `true` when the scope keeps nothing.
    pub fn is_empty(&self) -> bool {
        self.seen_since.is_none()
            && self.unread.is_empty()
            && self.history.is_empty()
            && self.drafts.is_empty()
            && self.attachments.is_empty()
            && self.viewed_diffs.is_empty()
            && self.viewed_diff_keys.is_empty()
            && self.look.is_none()
            && self.pinned_sessions.is_empty()
            && self.closed_groups.is_empty()
            && self.workspace.is_none()
            && self.setup_step.is_none()
            && self.widget_bookmarks.is_empty()
            && self.widgets.is_empty()
    }

    /// `true` when `origin` is a bare `scheme://host:port` origin and `person` is set, so the
    /// key can never carry a token, a path, or a query.
    pub fn has_safe_key(&self) -> bool {
        !self.person.trim().is_empty()
            && crate::normalize_origin(&self.origin).as_deref() == Some(self.origin.as_str())
    }

    fn trim(&mut self) {
        fn keep_last<T>(list: &mut Vec<T>, max: usize) {
            if list.len() > max {
                let excess = list.len() - max;
                list.drain(0..excess);
            }
        }
        keep_last(&mut self.history, MAX_SCOPED_HISTORY);
        keep_last(&mut self.unread, MAX_SCOPED_UNREAD);
        keep_last(&mut self.viewed_diffs, MAX_SCOPED_VIEWED);
        keep_last(&mut self.viewed_diff_keys, MAX_SCOPED_VIEWED);
        dedup_pinned_in_order(&mut self.pinned_sessions);
        trim_closed_groups(&mut self.closed_groups);
        self.widget_bookmarks.trim();
        self.widgets.trim();
        self.attachments.retain(|_, list| {
            list.retain(|a| !a.path.is_empty());
            !list.is_empty()
        });
        self.drafts.retain(|_, text| !text.is_empty());
        if let Some(id) = &mut self.look {
            let trimmed = id.trim();
            if trimmed.is_empty() || ThemeLook::from_id(trimmed).is_some() {
                self.look = None;
            } else if trimmed.len() != id.len() {
                *id = trimmed.to_string();
            }
        }
    }
}

fn default_look_id() -> String {
    ThemeLook::default().id().to_string()
}

fn default_theme_id() -> String {
    "pocket-dark".to_string()
}

pub const DEFAULT_TEXT_SIZE: f32 = 15.0;
pub const MIN_TEXT_SIZE: f32 = 10.0;
pub const MAX_TEXT_SIZE: f32 = 32.0;
pub const TEXT_SIZE_STEP: f32 = 0.5;

fn default_font_size() -> f32 {
    DEFAULT_TEXT_SIZE
}

/// The web `textSizeOf` rule applies to saved, typed and stepped sizes alike.
pub fn conversation_text_size(size: f32) -> f32 {
    if size.is_finite() {
        (size.clamp(MIN_TEXT_SIZE, MAX_TEXT_SIZE) / TEXT_SIZE_STEP).round() * TEXT_SIZE_STEP
    } else {
        DEFAULT_TEXT_SIZE
    }
}

fn deserialize_font_size<'de, D: serde::Deserializer<'de>>(d: D) -> Result<f32, D::Error> {
    let value = serde_json::Value::deserialize(d)?;
    let size = value
        .as_f64()
        .map(|n| n as f32)
        .or_else(|| value.as_str()?.trim().parse().ok())
        .unwrap_or(DEFAULT_TEXT_SIZE);
    Ok(conversation_text_size(size))
}

/// Web `railPins` (`web/theme.js`): Widgets shows on the rail until the person unpins it.
pub fn default_rail_pins() -> Vec<String> {
    vec!["core:widgets".to_string()]
}

fn default_true() -> bool {
    true
}

/// How Reply's quotes draw in the message box (`web/quote-box.js` `QUOTE_STYLES`, X-291).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum QuoteStyle {
    #[default]
    Fade,
    Tint,
    Ghost,
    Separate,
}

impl QuoteStyle {
    pub const ALL: &'static [QuoteStyle] = &[
        QuoteStyle::Fade,
        QuoteStyle::Tint,
        QuoteStyle::Ghost,
        QuoteStyle::Separate,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::Fade => "fade",
            Self::Tint => "tint",
            Self::Ghost => "ghost",
            Self::Separate => "separate",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Fade => "Fade",
            Self::Tint => "Tint",
            Self::Ghost => "Ghost",
            Self::Separate => "Separate",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        match id.trim().to_ascii_lowercase().as_str() {
            "fade" => Some(Self::Fade),
            "tint" => Some(Self::Tint),
            "ghost" => Some(Self::Ghost),
            "separate" => Some(Self::Separate),
            _ => None,
        }
    }
}

fn deserialize_quote_style<'de, D>(deserializer: D) -> Result<QuoteStyle, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(value
        .as_str()
        .and_then(QuoteStyle::from_id)
        .unwrap_or_default())
}

/// How pending lessons display when their activity group is folded
/// (`web/sheets/appearance.js` `foldedLessons`, P-055).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FoldedLessons {
    #[default]
    Card,
    Badge,
}

impl FoldedLessons {
    pub const ALL: &'static [FoldedLessons] = &[FoldedLessons::Card, FoldedLessons::Badge];

    pub fn id(self) -> &'static str {
        match self {
            Self::Card => "card",
            Self::Badge => "badge",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Card => "Card",
            Self::Badge => "Badge",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        match id.trim().to_ascii_lowercase().as_str() {
            "card" => Some(Self::Card),
            "badge" => Some(Self::Badge),
            _ => None,
        }
    }
}

fn deserialize_folded_lessons<'de, D>(deserializer: D) -> Result<FoldedLessons, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(value
        .as_str()
        .and_then(FoldedLessons::from_id)
        .unwrap_or_default())
}

/// Native animation motion preference (`web/theme.js` `motion`, P-054).
/// `Auto` follows the system's reduced-motion setting; `Full` always animates; `Fluid` adds
/// spring motion with gentle overshoot (`damping 0.78`, matching web `--ease-spring`); `Reduced`
/// holds motion still.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum MotionPref {
    #[default]
    Auto,
    Full,
    Fluid,
    Reduced,
}

impl MotionPref {
    pub const ALL: &'static [MotionPref] = &[
        MotionPref::Auto,
        MotionPref::Full,
        MotionPref::Fluid,
        MotionPref::Reduced,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Full => "full",
            Self::Fluid => "fluid",
            Self::Reduced => "reduced",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Full => "Full",
            Self::Fluid => "Fluid",
            Self::Reduced => "Reduced",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        match id.trim().to_ascii_lowercase().as_str() {
            "auto" => Some(Self::Auto),
            "full" => Some(Self::Full),
            "fluid" => Some(Self::Fluid),
            "reduced" => Some(Self::Reduced),
            _ => None,
        }
    }
}

fn deserialize_motion_pref<'de, D>(deserializer: D) -> Result<MotionPref, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(value
        .as_str()
        .and_then(MotionPref::from_id)
        .unwrap_or_default())
}

/// Where PiP opens (`web/theme.js` `pip`, `web/sheets/appearance.js` "PiP"):
/// `Floating` (default) opens a corner floating window over the app; `Board` opens PiP's own
/// conversation in the session's place.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PipMode {
    #[default]
    Floating,
    Board,
}

impl PipMode {
    pub const ALL: &'static [PipMode] = &[PipMode::Floating, PipMode::Board];

    pub fn id(self) -> &'static str {
        match self {
            Self::Floating => "floating",
            Self::Board => "board",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Floating => "Floating",
            Self::Board => "Board",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        match id.trim().to_ascii_lowercase().as_str() {
            "floating" => Some(Self::Floating),
            "board" => Some(Self::Board),
            _ => None,
        }
    }
}

fn deserialize_pip_mode<'de, D>(deserializer: D) -> Result<PipMode, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(value
        .as_str()
        .and_then(PipMode::from_id)
        .unwrap_or_default())
}

/// Local code/text ligatures preference (`web/style.css` `--ligatures: none`, `web/sheets/appearance.js`).
/// `Theme` (default) follows the active server theme's `typography.ligatures` (off by default,
/// matching web); `On` and `Off` override it locally for all active families.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CodeLigaturesPref {
    #[default]
    Theme,
    On,
    Off,
}

impl CodeLigaturesPref {
    pub const ALL: &'static [CodeLigaturesPref] = &[
        CodeLigaturesPref::Theme,
        CodeLigaturesPref::On,
        CodeLigaturesPref::Off,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::Theme => "theme",
            Self::On => "on",
            Self::Off => "off",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Theme => "Theme",
            Self::On => "On",
            Self::Off => "Off",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        match id.trim().to_ascii_lowercase().as_str() {
            "theme" | "auto" => Some(Self::Theme),
            "on" | "true" | "contextual" | "normal" => Some(Self::On),
            "off" | "false" | "none" => Some(Self::Off),
            _ => None,
        }
    }
}

fn deserialize_code_ligatures_pref<'de, D>(deserializer: D) -> Result<CodeLigaturesPref, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(match value {
        serde_json::Value::Bool(true) => CodeLigaturesPref::On,
        serde_json::Value::Bool(false) => CodeLigaturesPref::Off,
        serde_json::Value::String(s) => CodeLigaturesPref::from_id(&s).unwrap_or_default(),
        _ => CodeLigaturesPref::default(),
    })
}

/// How running and finished tool calls (and pending `!` shell rows) behave in the transcript.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ToolCallsPref {
    /// A running tool streams in its row and stays open with its output after finishing until
    /// manually folded (no collapse at hand-off, no jump).
    #[default]
    StayOpen,
    /// A running tool streams live output and collapses to its one-line step when finished.
    FoldWhenFinished,
    /// Hidden while running (the working indicator remains); the folded step appears on finish.
    OnlyWhenFinished,
}

impl ToolCallsPref {
    pub const ALL: &'static [ToolCallsPref] = &[
        ToolCallsPref::StayOpen,
        ToolCallsPref::FoldWhenFinished,
        ToolCallsPref::OnlyWhenFinished,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::StayOpen => "stay-open",
            Self::FoldWhenFinished => "fold-when-finished",
            Self::OnlyWhenFinished => "only-when-finished",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::StayOpen => "Stay open",
            Self::FoldWhenFinished => "Fold when finished",
            Self::OnlyWhenFinished => "Only when finished",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        match id.trim().to_ascii_lowercase().as_str() {
            "stay-open" | "stay_open" | "stayopen" => Some(Self::StayOpen),
            "fold-when-finished" | "fold_when_finished" | "foldwhenfinished" | "fold" => {
                Some(Self::FoldWhenFinished)
            }
            "only-when-finished" | "only_when_finished" | "onlywhenfinished" | "finished" => {
                Some(Self::OnlyWhenFinished)
            }
            _ => None,
        }
    }
}

fn deserialize_tool_calls_pref<'de, D>(deserializer: D) -> Result<ToolCallsPref, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(value
        .as_str()
        .and_then(ToolCallsPref::from_id)
        .unwrap_or_default())
}

/// Per-device notifications. Only the OS switches follow the server's all-on defaults.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct NotifyPrefs {
    /// Independent of the OS switches, including on upgrades from older profiles.
    #[serde(default)]
    pub in_app_completions: bool,
    /// Master switch for OS alerts.
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// "Pi finished": runs you took part in.
    #[serde(default = "default_true")]
    pub done: bool,
    /// "Approvals": Lancet Guard prompts, ask questions, and waiting cards.
    #[serde(default = "default_true")]
    pub approval: bool,
    /// "Waiting to retry": waits 10+ minutes to retry.
    #[serde(default = "default_true")]
    pub limit: bool,
    /// "Stalled work": subagent or linked session hits its stall limit.
    #[serde(default = "default_true")]
    pub stalled: bool,
    /// "Mentions": when someone @mentions you in a chat.
    #[serde(default = "default_true")]
    pub mention: bool,
    /// "Chat messages": in sessions you take part in.
    #[serde(default = "default_true")]
    pub chat: bool,
}

impl Default for NotifyPrefs {
    fn default() -> Self {
        Self {
            in_app_completions: false,
            enabled: true,
            done: true,
            approval: true,
            limit: true,
            stalled: true,
            mention: true,
            chat: true,
        }
    }
}

/// Local order and visibility overrides. Absent items keep their registered position.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(default)]
pub struct SlotLayout {
    pub order: Vec<String>,
    pub hidden: BTreeSet<String>,
    /// The items a person turned on that are off by default. `None`: no choice yet, or a file
    /// from before items could be off by default.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shown: Option<BTreeSet<String>>,
}

impl SlotLayout {
    pub fn is_empty(&self) -> bool {
        self.order.is_empty()
            && self.hidden.is_empty()
            && self.shown.as_ref().is_none_or(BTreeSet::is_empty)
    }
}

fn trim_slot_ids(order: &mut Vec<String>, hidden: &mut BTreeSet<String>) {
    let mut seen = BTreeSet::new();
    *order = order
        .iter()
        .map(|raw| raw.trim())
        .filter(|id| !id.is_empty() && seen.insert(*id))
        .take(MAX_STATUS_SLOTS)
        .map(str::to_owned)
        .collect();
    *hidden = hidden
        .iter()
        .map(|raw| raw.trim())
        .filter(|id| !id.is_empty())
        .take(MAX_STATUS_SLOTS)
        .map(str::to_owned)
        .collect();
}

/// Custom hold-to-talk shortcut for Assistant mode (`web/assistant-shortcut.js`, `LocalPrefs::assistant_shortcut`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub struct AssistantShortcut {
    /// Physical key code name in DOM `KeyboardEvent.code` form (`"Space"`, `"KeyV"`, `"F2"`, etc.).
    pub code: String,
    #[serde(default)]
    pub ctrl: bool,
    #[serde(default)]
    pub alt: bool,
    #[serde(default)]
    pub shift: bool,
    #[serde(default)]
    pub meta: bool,
}

impl AssistantShortcut {
    /// `true` when the shortcut has a non-empty key code and at least one modifier key.
    pub fn is_valid(&self) -> bool {
        !self.code.trim().is_empty() && (self.ctrl || self.alt || self.shift || self.meta)
    }
}

/// Persistent local desktop preferences saved to `~/.config/pi-pocket-rune/prefs.json`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LocalPrefs {
    #[serde(default = "default_look_id")]
    pub look: String,
    #[serde(default = "default_theme_id")]
    pub theme_id: String,
    #[serde(default)]
    pub density: Density,
    #[serde(default)]
    pub column_width: ColumnWidth,
    #[serde(default)]
    pub thinking_mode: ThinkingMode,
    #[serde(
        default = "default_font_size",
        deserialize_with = "deserialize_font_size"
    )]
    pub font_size: f32,
    #[serde(default)]
    pub pinned_sessions: Vec<ConversationId>,
    #[serde(default)]
    pub favorite_models: Vec<String>,
    #[serde(default)]
    pub viewed_diff_files: HashMap<String, bool>,
    #[serde(default)]
    pub work_cleared_at: HashMap<ConversationId, u64>,
    #[serde(default)]
    pub drafts: HashMap<ConversationId, String>,
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub draft_quotes: HashMap<ConversationId, Vec<std::ops::Range<usize>>>,
    #[serde(default)]
    pub sent_history: Vec<String>,
    #[serde(default)]
    pub tag_filter: Vec<String>,
    #[serde(default)]
    pub sidebar_width: Option<f32>,
    #[serde(default)]
    pub inspector_width: Option<f32>,
    #[serde(default)]
    pub presentation_mode: PresentationModes,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub access_mode: Option<String>,
    /// What each person keeps on each server (T-45). Old files have none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scopes: Vec<ScopedPrefs>,
    /// Diff layout of the Changes panel: `auto`, `unified`, or `split` (X-93).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diff_layout: Option<String>,
    /// Show hidden folders in the folder picker (`web/sheets/folder.js` `pocket.folderHidden`, P-020).
    #[serde(default)]
    pub show_hidden_folders: bool,
    /// Open new sessions in the server's default workspace (`pocket.folderAlwaysDefault`, P-021).
    #[serde(default)]
    pub always_default_folder: bool,
    /// Ask card choices/text drafts kept across a reload or restart (P-111). Secrets are not kept.
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub ask_drafts: HashMap<String, HashMap<String, String>>,
    /// Ask card typed-other drafts kept across a reload or restart (P-111).
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub ask_other_drafts: HashMap<String, HashMap<String, String>>,
    /// The inspector panel each session showed, oldest first (`panel-state.js`, P-044).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub session_inspector_tabs: Vec<(ConversationId, String)>,
    /// Shortcut ids pinned to the rail, in pin order (`web/theme.js` `railPins`, P-040).
    /// A file with no list has the default; an empty list is the person's choice.
    #[serde(default = "default_rail_pins")]
    pub rail_pins: Vec<String>,

    // Lanes: a package appends new items only at the end of its own lane.
    // ── lane: sessions.list ───────────────────────────────────────────
    //    sessions.list: add new items at the end of this lane.
    // ── end of sessions.list lane header ──
    // ── lane: sessions.actions ────────────────────────────────────────
    //    sessions.actions: add new items at the end of this lane.
    // ── end of sessions.actions lane header ──
    // ── lane: sessions.find ───────────────────────────────────────────
    //    sessions.find: add new items at the end of this lane.
    // ── end of sessions.find lane header ──
    // ── lane: conversation ────────────────────────────────────────────
    //    conversation: add new items at the end of this lane.
    // ── end of conversation lane header ──
    // ── lane: composer.send ───────────────────────────────────────────
    //    composer.send: add new items at the end of this lane.
    // ── end of composer.send lane header ──
    // ── lane: composer.queue ──────────────────────────────────────────
    //    composer.queue: add new items at the end of this lane.
    // ── end of composer.queue lane header ──
    // ── lane: composer.input ──────────────────────────────────────────
    //    composer.input: add new items at the end of this lane.
    // ── end of composer.input lane header ──
    // ── lane: composer.slash ──────────────────────────────────────────
    //    composer.slash: add new items at the end of this lane.
    // ── end of composer.slash lane header ──
    // ── lane: transcript.view ─────────────────────────────────────────
    //    transcript.view: add new items at the end of this lane.
    // ── end of transcript.view lane header ──
    // ── lane: transcript.tools ────────────────────────────────────────
    //    transcript.tools: add new items at the end of this lane.
    // ── end of transcript.tools lane header ──
    // ── lane: transcript.cards ────────────────────────────────────────
    //    transcript.cards: add new items at the end of this lane.
    // ── end of transcript.cards lane header ──
    // ── lane: transcript.live ─────────────────────────────────────────
    //    transcript.live: add new items at the end of this lane.
    // ── end of transcript.live lane header ──
    // ── lane: settings.providers ──────────────────────────────────────
    //    settings.providers: add new items at the end of this lane.
    // ── end of settings.providers lane header ──
    // ── lane: settings.server ─────────────────────────────────────────
    //    settings.server: add new items at the end of this lane.
    // ── end of settings.server lane header ──
    /// Ask GitHub for a newer Pi Pocket Desktop at start and every 6 hours (UPD).
    #[serde(default = "default_true")]
    pub check_app_updates: bool,
    // ── lane: settings.usage ──────────────────────────────────────────
    //    settings.usage: add new items at the end of this lane.
    // ── end of settings.usage lane header ──
    // ── lane: tools.memory_schedules ──────────────────────────────────
    //    tools.memory_schedules: add new items at the end of this lane.
    // ── end of tools.memory_schedules lane header ──
    // ── lane: tools.hooks_background ──────────────────────────────────
    //    tools.hooks_background: add new items at the end of this lane.
    // ── end of tools.hooks_background lane header ──
    // ── lane: boards.running ──────────────────────────────────────────
    //    boards.running: add new items at the end of this lane.
    // ── end of boards.running lane header ──
    // ── lane: boards.team ─────────────────────────────────────────────
    //    boards.team: add new items at the end of this lane.
    // ── end of boards.team lane header ──
    // ── lane: panels.changes ──────────────────────────────────────────
    //    panels.changes: add new items at the end of this lane.
    // ── end of panels.changes lane header ──
    // ── lane: panels.files_browser ────────────────────────────────────
    //    panels.files_browser: add new items at the end of this lane.
    // ── end of panels.files_browser lane header ──
    // ── lane: people ──────────────────────────────────────────────────
    //    people: add new items at the end of this lane.
    // ── end of people lane header ──
    // ── lane: appearance ──────────────────────────────────────────────
    //    appearance: add new items at the end of this lane.
    // ── end of appearance lane header ──
    /// Show a Reply button when selecting text in the transcript (`web/theme.js` `quoteReply`, X-291).
    #[serde(default = "default_true")]
    pub quote_reply: bool,
    /// Show an Ask PiP button when selecting text in the transcript (`web/theme.js` `askPipQuote`, X-291).
    #[serde(default = "default_true")]
    pub ask_pip_quote: bool,
    /// How Reply's quotes draw in the message box (`web/theme.js` `quoteStyle`, X-291).
    #[serde(default, deserialize_with = "deserialize_quote_style")]
    pub quote_style: QuoteStyle,
    #[serde(default, skip_serializing_if = "SlotLayout::is_empty")]
    pub topbar_layout: SlotLayout,
    #[serde(default, skip_serializing_if = "SlotLayout::is_empty")]
    pub places_layout: SlotLayout,
    #[serde(default, skip_serializing_if = "SlotLayout::is_empty")]
    pub reply_layout: SlotLayout,
    /// Custom order of status line slot ids (`web/slots.js` `layout.status.order`, P-116).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub status_order: Vec<String>,
    /// Hidden status line slot ids (`web/slots.js` `layout.status.hidden`, P-116).
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub status_hidden: BTreeSet<String>,
    /// Tiled windows look: pane gaps, rounded corners, and active border (`web/theme.js` `tiling`, P-054).
    /// Off for a new installation ([`Self::first_start`]).
    #[serde(default = "default_true")]
    pub tiling: bool,
    /// Show the desktop theme's wallpaper behind tiled window gaps (`web/theme.js` `wallpaper`, P-054).
    #[serde(default)]
    pub wallpaper: bool,
    /// Show the numbered session tabs strip above the chat (`web/theme.js` `sessionTabs`, P-054).
    #[serde(default)]
    pub show_session_tabs: bool,
    /// Show other sessions beside the chat, independent of the selected inspector.
    #[serde(default)]
    pub peeks: bool,
    /// Fold the session sidebar down to the places rail (`web/theme.js` `sidebar`, P-054).
    #[serde(default)]
    pub sidebar_folded: bool,
    /// Show the folder and the tags under each session's title in the sidebar.
    #[serde(default)]
    pub session_details: bool,
    /// Group the session list by workspace, not by folder (`web/theme.js` `sessionsBy`).
    #[serde(default)]
    pub group_by_workspace: bool,
    /// Keep activity groups collapsed by default (`web/theme.js` `foldActivity`, P-054).
    #[serde(default = "default_true")]
    pub fold_activity: bool,
    /// Motion preference for animated working marks (`web/theme.js` `motion`, P-054).
    #[serde(default, deserialize_with = "deserialize_motion_pref")]
    pub motion: MotionPref,
    /// How running and finished tool calls (and pending `!` shells) behave in the transcript.
    #[serde(default, deserialize_with = "deserialize_tool_calls_pref")]
    pub tool_calls: ToolCallsPref,
    /// Pending lessons in folded activity groups: card or badge (`web/theme.js` `foldedLessons`, P-055).
    #[serde(default, deserialize_with = "deserialize_folded_lessons")]
    pub folded_lessons: FoldedLessons,
    /// Wait for fresh updates before showing a cached session you return to (`web/theme.js` `waitForUpdates`, P-055).
    #[serde(default)]
    pub wait_for_updates: bool,
    /// Where PiP opens: floating corner window or full conversation view (`web/theme.js` `pip`).
    #[serde(default, deserialize_with = "deserialize_pip_mode")]
    pub pip_mode: PipMode,
    /// Local code ligatures preference: follow server theme (default, off) or override on/off.
    #[serde(default, deserialize_with = "deserialize_code_ligatures_pref")]
    pub code_ligatures: CodeLigaturesPref,
    /// Remembered floating PiP size `(width, height)` in points (`web/pip-window.js`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pip_floating_size: Option<(f32, f32)>,
    /// Remembered floating PiP drag offset `(dx, dy)` from the bottom-right anchor in points.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pip_floating_offset: Option<(f32, f32)>,
    // ── lane: extensions.ui ───────────────────────────────────────────
    //    extensions.ui: add new items at the end of this lane.
    // ── end of extensions.ui lane header ──
    /// Extension UI modules whose start-up notice was already dismissed, per bare server origin (X-209).
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub dismissed_extension_notices: HashMap<String, Vec<String>>,
    /// Custom order of composer slot ids (`web/slots.js` `layout.composer.order`, P-147).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub composer_order: Vec<String>,
    /// Hidden composer slot ids (`web/slots.js` `layout.composer.hidden`, P-147).
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub composer_hidden: BTreeSet<String>,
    // ── lane: extensions.gallery ──────────────────────────────────────
    //    extensions.gallery: add new items at the end of this lane.
    // ── end of extensions.gallery lane header ──
    // ── lane: extensions.relay ────────────────────────────────────────
    //    extensions.relay: add new items at the end of this lane.
    // ── end of extensions.relay lane header ──
    // ── lane: extensions.sandbox ──────────────────────────────────────
    //    extensions.sandbox: add new items at the end of this lane.
    // ── end of extensions.sandbox lane header ──
    // ── lane: design ──────────────────────────────────────────────────
    //    design: add new items at the end of this lane.
    // ── end of design lane header ──
    // ── lane: agy ─────────────────────────────────────────────────────
    //    agy: add new items at the end of this lane.
    // ── end of agy lane header ──
    // ── lane: pip_voice ───────────────────────────────────────────────
    //    pip_voice: add new items at the end of this lane.
    // ── end of pip_voice lane header ──
    /// Whether Assistant mode (hold-to-talk PiP voice overlay) is enabled on this device (`web/theme.js` `assistantMode`).
    #[serde(default = "default_true")]
    pub assistant_mode: bool,
    /// Whether PiP speaks replies aloud via Pippen voice in Assistant mode (`web/theme.js` `assistantSpeak`).
    #[serde(default)]
    pub assistant_speak: bool,
    /// Custom hold-to-talk shortcut for Assistant mode, or `None` for the platform default (`web/theme.js` `assistantShortcut`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assistant_shortcut: Option<AssistantShortcut>,
    // ── lane: notify ──────────────────────────────────────────────────
    //    notify: add new items at the end of this lane.
    // ── end of notify lane header ──
    /// Per-device notification settings.
    #[serde(default)]
    pub notify: NotifyPrefs,
    // ── lane: protocol ────────────────────────────────────────────────
    //    protocol: add new items at the end of this lane.
    // ── end of protocol lane header ──
}

impl Default for LocalPrefs {
    fn default() -> Self {
        Self {
            look: default_look_id(),
            theme_id: default_theme_id(),
            density: Density::default(),
            column_width: ColumnWidth::default(),
            thinking_mode: ThinkingMode::default(),
            font_size: default_font_size(),
            pinned_sessions: Vec::new(),
            favorite_models: Vec::new(),
            viewed_diff_files: HashMap::new(),
            work_cleared_at: HashMap::new(),
            drafts: HashMap::new(),
            draft_quotes: HashMap::new(),
            sent_history: Vec::new(),
            tag_filter: Vec::new(),
            sidebar_width: None,
            inspector_width: None,
            presentation_mode: PresentationModes::new(),
            access_mode: None,
            scopes: Vec::new(),
            diff_layout: None,
            show_hidden_folders: false,
            always_default_folder: false,
            ask_drafts: HashMap::new(),
            ask_other_drafts: HashMap::new(),
            session_inspector_tabs: Vec::new(),
            rail_pins: default_rail_pins(),
            // Lanes: a package appends new items only at the end of its own lane.
            // ── lane: sessions.list ───────────────────────────────────────────
            //    sessions.list: add new items at the end of this lane.
            // ── end of sessions.list lane header ──
            // ── lane: sessions.actions ────────────────────────────────────────
            //    sessions.actions: add new items at the end of this lane.
            // ── end of sessions.actions lane header ──
            // ── lane: sessions.find ───────────────────────────────────────────
            //    sessions.find: add new items at the end of this lane.
            // ── end of sessions.find lane header ──
            // ── lane: conversation ────────────────────────────────────────────
            //    conversation: add new items at the end of this lane.
            // ── end of conversation lane header ──
            // ── lane: composer.send ───────────────────────────────────────────
            //    composer.send: add new items at the end of this lane.
            // ── end of composer.send lane header ──
            // ── lane: composer.queue ──────────────────────────────────────────
            //    composer.queue: add new items at the end of this lane.
            // ── end of composer.queue lane header ──
            // ── lane: composer.input ──────────────────────────────────────────
            //    composer.input: add new items at the end of this lane.
            // ── end of composer.input lane header ──
            // ── lane: composer.slash ──────────────────────────────────────────
            //    composer.slash: add new items at the end of this lane.
            // ── end of composer.slash lane header ──
            // ── lane: transcript.view ─────────────────────────────────────────
            //    transcript.view: add new items at the end of this lane.
            // ── end of transcript.view lane header ──
            // ── lane: transcript.tools ────────────────────────────────────────
            //    transcript.tools: add new items at the end of this lane.
            // ── end of transcript.tools lane header ──
            // ── lane: transcript.cards ────────────────────────────────────────
            //    transcript.cards: add new items at the end of this lane.
            // ── end of transcript.cards lane header ──
            // ── lane: transcript.live ─────────────────────────────────────────
            //    transcript.live: add new items at the end of this lane.
            // ── end of transcript.live lane header ──
            // ── lane: settings.providers ──────────────────────────────────────
            //    settings.providers: add new items at the end of this lane.
            // ── end of settings.providers lane header ──
            // ── lane: settings.server ─────────────────────────────────────────
            //    settings.server: add new items at the end of this lane.
            // ── end of settings.server lane header ──
            check_app_updates: true,
            // ── lane: settings.usage ──────────────────────────────────────────
            //    settings.usage: add new items at the end of this lane.
            // ── end of settings.usage lane header ──
            // ── lane: tools.memory_schedules ──────────────────────────────────
            //    tools.memory_schedules: add new items at the end of this lane.
            // ── end of tools.memory_schedules lane header ──
            // ── lane: tools.hooks_background ──────────────────────────────────
            //    tools.hooks_background: add new items at the end of this lane.
            // ── end of tools.hooks_background lane header ──
            // ── lane: boards.running ──────────────────────────────────────────
            //    boards.running: add new items at the end of this lane.
            // ── end of boards.running lane header ──
            // ── lane: boards.team ─────────────────────────────────────────────
            //    boards.team: add new items at the end of this lane.
            // ── end of boards.team lane header ──
            // ── lane: panels.changes ──────────────────────────────────────────
            //    panels.changes: add new items at the end of this lane.
            // ── end of panels.changes lane header ──
            // ── lane: panels.files_browser ────────────────────────────────────
            //    panels.files_browser: add new items at the end of this lane.
            // ── end of panels.files_browser lane header ──
            // ── lane: people ──────────────────────────────────────────────────
            //    people: add new items at the end of this lane.
            // ── end of people lane header ──
            // ── lane: appearance ──────────────────────────────────────────────
            //    appearance: add new items at the end of this lane.
            // ── end of appearance lane header ──
            quote_reply: true,
            ask_pip_quote: true,
            quote_style: QuoteStyle::default(),
            topbar_layout: Default::default(),
            places_layout: Default::default(),
            reply_layout: Default::default(),
            status_order: Vec::new(),
            status_hidden: BTreeSet::new(),
            tiling: true,
            wallpaper: false,
            show_session_tabs: false,
            peeks: false,
            sidebar_folded: false,
            session_details: false,
            group_by_workspace: false,
            fold_activity: true,
            motion: MotionPref::default(),
            tool_calls: ToolCallsPref::default(),
            folded_lessons: FoldedLessons::default(),
            wait_for_updates: false,
            pip_mode: PipMode::default(),
            code_ligatures: CodeLigaturesPref::default(),
            pip_floating_size: None,
            pip_floating_offset: None,
            // ── lane: extensions.ui ───────────────────────────────────────────
            //    extensions.ui: add new items at the end of this lane.
            // ── end of extensions.ui lane header ──
            dismissed_extension_notices: HashMap::new(),
            composer_order: Vec::new(),
            composer_hidden: BTreeSet::new(),
            // ── lane: extensions.gallery ──────────────────────────────────────
            //    extensions.gallery: add new items at the end of this lane.
            // ── end of extensions.gallery lane header ──
            // ── lane: extensions.relay ────────────────────────────────────────
            //    extensions.relay: add new items at the end of this lane.
            // ── end of extensions.relay lane header ──
            // ── lane: extensions.sandbox ──────────────────────────────────────
            //    extensions.sandbox: add new items at the end of this lane.
            // ── end of extensions.sandbox lane header ──
            // ── lane: design ──────────────────────────────────────────────────
            //    design: add new items at the end of this lane.
            // ── end of design lane header ──
            // ── lane: agy ─────────────────────────────────────────────────────
            //    agy: add new items at the end of this lane.
            // ── end of agy lane header ──
            // ── lane: pip_voice ───────────────────────────────────────────────
            //    pip_voice: add new items at the end of this lane.
            // ── end of pip_voice lane header ──
            assistant_mode: true,
            assistant_speak: false,
            assistant_shortcut: None,
            // ── lane: notify ──────────────────────────────────────────────────
            //    notify: add new items at the end of this lane.
            // ── end of notify lane header ──
            notify: NotifyPrefs::default(),
            // ── lane: protocol ────────────────────────────────────────────────
            //    protocol: add new items at the end of this lane.
            // ── end of protocol lane header ──
        }
    }
}

/// Returns the app's config folder: `$XDG_CONFIG_HOME/pi-pocket-rune` when set,
/// else `%APPDATA%\pi-pocket-rune` on Windows,
/// else `~/.config/pi-pocket-rune`.
/// Windows does not set `HOME` (REL-1): there the home folder is `USERPROFILE`.
pub fn default_config_dir() -> Option<PathBuf> {
    let var = |key: &str| std::env::var_os(key).filter(|v| !v.is_empty());
    let windows = cfg!(windows);
    config_dir_from(
        var("XDG_CONFIG_HOME"),
        if windows { var("APPDATA") } else { None },
        var("HOME").or_else(|| if windows { var("USERPROFILE") } else { None }),
    )
}

/// [`default_config_dir`] from the values of `XDG_CONFIG_HOME`, `APPDATA` (Windows only) and the
/// home folder. Empty values count as unset.
pub(crate) fn config_dir_from(
    xdg_config_home: Option<std::ffi::OsString>,
    app_data: Option<std::ffi::OsString>,
    home: Option<std::ffi::OsString>,
) -> Option<PathBuf> {
    let set = |v: Option<std::ffi::OsString>| v.filter(|v| !v.is_empty()).map(PathBuf::from);
    let config = set(xdg_config_home)
        .or_else(|| set(app_data))
        .or_else(|| set(home).map(|home| home.join(".config")))?;

    Some(config.join("pi-pocket-rune"))
}

/// Returns the preferences file: `$XDG_CONFIG_HOME/pi-pocket-rune/prefs.json` when that is set,
/// else `%APPDATA%\pi-pocket-rune\prefs.json` on Windows,
/// else `~/.config/pi-pocket-rune/prefs.json`.
/// Windows does not set `HOME` (REL-1): there the home folder is `USERPROFILE`.
pub fn default_prefs_path() -> Option<PathBuf> {
    default_config_dir().map(|dir| dir.join("prefs.json"))
}

/// [`default_prefs_path`] from the values of `XDG_CONFIG_HOME`, `APPDATA` (Windows only) and the
/// home folder. Empty values count as unset.
#[cfg(test)]
fn prefs_path_from(
    xdg_config_home: Option<std::ffi::OsString>,
    app_data: Option<std::ffi::OsString>,
    home: Option<std::ffi::OsString>,
) -> Option<PathBuf> {
    config_dir_from(xdg_config_home, app_data, home).map(|dir| dir.join("prefs.json"))
}

/// Returns `<path>.bak` alongside `path` (e.g. `prefs.json` -> `prefs.json.bak`).
fn backup_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(".bak");
    PathBuf::from(name)
}

#[cfg(unix)]
pub(crate) fn ensure_private_dir(parent: &Path) -> io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};

    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(parent)?;
    // Tighten an existing directory left at 0755 by an earlier version (SEC-09).
    if let Ok(meta) = fs::metadata(parent)
        && meta.permissions().mode() & 0o077 != 0
    {
        let _ = fs::set_permissions(parent, fs::Permissions::from_mode(0o700));
    }
    Ok(())
}

#[cfg(not(unix))]
pub(crate) fn ensure_private_dir(parent: &Path) -> io::Result<()> {
    fs::create_dir_all(parent)
}

pub(crate) fn write_private_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    use std::io::Write;

    let mut opts = fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut file = opts.open(path)?;
    file.write_all(bytes)?;
    Ok(())
}

impl LocalPrefs {
    /// Loads preferences from the default config path, returning defaults if missing or corrupt.
    pub fn load() -> Self {
        match default_prefs_path() {
            Some(path) => Self::load_from(&path),
            None => Self::default(),
        }
    }

    /// What a new installation starts with. A file of an older version that does not name a
    /// setting gets [`Self::default`] for it, so nothing changes for a person who has the app.
    pub fn first_start() -> Self {
        Self {
            tiling: false,
            ..Self::default()
        }
    }

    /// Loads preferences from `path`: [`Self::first_start`] without a file, and defaults when it
    /// is not valid.
    ///
    /// If the file exists but fails to parse, it is renamed to `<path>.bak` (keeping one backup)
    /// and logged before returning defaults so a later save does not overwrite the corrupt file.
    pub fn load_from(path: &Path) -> Self {
        let bytes = match fs::read(path) {
            Ok(bytes) => bytes,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Self::first_start(),
            Err(err) => {
                eprintln!(
                    "pp-state: failed to read preferences at {}: {err}",
                    path.display()
                );
                return Self::default();
            }
        };
        let mut prefs = match serde_json::from_slice::<Self>(&bytes) {
            Ok(prefs) => prefs,
            Err(err) => {
                let bak = backup_path(path);
                #[cfg(not(unix))]
                let _ = fs::remove_file(&bak);
                match fs::rename(path, &bak) {
                    Ok(()) => {
                        #[cfg(unix)]
                        {
                            use std::os::unix::fs::PermissionsExt;
                            let _ = fs::set_permissions(&bak, fs::Permissions::from_mode(0o600));
                        }
                        eprintln!(
                            "pp-state: corrupt preferences at {} ({err}); backed up to {}",
                            path.display(),
                            bak.display()
                        );
                    }
                    Err(rename_err) => {
                        eprintln!(
                            "pp-state: corrupt preferences at {} ({err}); failed to back up to {}: {rename_err}",
                            path.display(),
                            bak.display()
                        );
                    }
                }
                return Self::default();
            }
        };
        prefs.trim_look();
        prefs.trim_pinned_sessions();
        prefs.trim_sent_history();
        prefs.trim_scopes();
        prefs.trim_dismissed_extension_notices();
        prefs.trim_presentation_mode();
        prefs.trim_layout_slots();
        prefs.trim_pip_geometry();
        prefs
    }

    /// Atomically saves preferences to the default config path.
    pub fn save(&self) -> io::Result<()> {
        let path = default_prefs_path().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "Could not determine config directory (HOME/XDG_CONFIG_HOME unset)",
            )
        })?;
        self.save_to(&path)
    }

    /// Atomically writes preferences to `path` via a sibling temporary file + rename.
    ///
    /// On Unix, creates the parent directory with mode `0700` and the temp file with mode `0600`
    /// so drafts and sent prompt history are never world-readable (SEC-09).
    pub fn save_to(&self, path: &Path) -> io::Result<()> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            ensure_private_dir(parent)?;
        }

        let mut normalized = self.clone();
        normalized.trim_look();
        normalized.trim_pinned_sessions();
        normalized.trim_sent_history();
        normalized.trim_scopes();
        normalized.trim_dismissed_extension_notices();
        normalized.trim_presentation_mode();
        normalized.trim_layout_slots();
        let bytes = serde_json::to_vec_pretty(&normalized)
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;

        let tmp_name = format!(
            ".{}.{}.tmp",
            path.file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("prefs.json"),
            uuid::Uuid::new_v4()
        );
        let tmp_path = path.with_file_name(tmp_name);

        if let Err(err) = write_private_file(&tmp_path, &bytes) {
            let _ = fs::remove_file(&tmp_path);
            return Err(err);
        }

        if let Err(err) = fs::rename(&tmp_path, path) {
            let _ = fs::remove_file(&tmp_path);
            return Err(err);
        }

        Ok(())
    }

    /// Appends an entry to `sent_history`, capping length to [`MAX_SENT_HISTORY`] (100).
    pub fn push_sent_history(&mut self, entry: impl Into<String>) {
        let text = entry.into();
        if text.trim().is_empty() {
            return;
        }
        if self.sent_history.last().is_some_and(|last| last == &text) {
            return;
        }
        self.sent_history.push(text);
        self.trim_sent_history();
    }

    /// The kept scope of `(origin, person)`, if any.
    pub fn scope(&self, origin: &str, person: &str) -> Option<&ScopedPrefs> {
        self.scopes
            .iter()
            .find(|s| s.origin == origin && s.person == person)
    }

    /// The kept scope of `(origin, person)`, made when missing.
    pub fn scope_mut(&mut self, origin: &str, person: &str) -> &mut ScopedPrefs {
        let at = match self
            .scopes
            .iter()
            .position(|s| s.origin == origin && s.person == person)
        {
            Some(at) => at,
            None => {
                self.scopes.push(ScopedPrefs {
                    origin: origin.to_string(),
                    person: person.to_string(),
                    ..ScopedPrefs::default()
                });
                self.scopes.len() - 1
            }
        };
        &mut self.scopes[at]
    }

    /// Caps each scope, and drops empty scopes and any scope whose key is not a bare origin and
    /// a person id (a key never carries a token).
    fn trim_scopes(&mut self) {
        for scope in &mut self.scopes {
            scope.trim();
        }
        self.scopes.retain(|s| s.has_safe_key() && !s.is_empty());
        if self.scopes.len() > MAX_PREF_SCOPES {
            let excess = self.scopes.len() - MAX_PREF_SCOPES;
            self.scopes.drain(0..excess);
        }
    }

    fn trim_look(&mut self) {
        let trimmed = self.look.trim();
        if trimmed.is_empty() {
            self.look = default_look_id();
        } else if let Some(builtin) = ThemeLook::from_id(trimmed) {
            self.look = builtin.id().to_string();
        } else if trimmed.len() != self.look.len() {
            self.look = trimmed.to_string();
        }
    }

    fn trim_sent_history(&mut self) {
        if self.sent_history.len() > MAX_SENT_HISTORY {
            let excess = self.sent_history.len() - MAX_SENT_HISTORY;
            self.sent_history.drain(0..excess);
        }
    }

    fn trim_pinned_sessions(&mut self) {
        dedup_pinned_in_order(&mut self.pinned_sessions);
    }

    /// Drops unsafe keys (anything other than a bare `scheme://host[:port]` origin), trims and
    /// deduplicates dismissed extension module names per server, and bounds both map and list
    /// sizes (T-45 scope safety pattern, X-209).
    fn trim_dismissed_extension_notices(&mut self) {
        self.dismissed_extension_notices.retain(|origin, modules| {
            if crate::normalize_origin(origin).as_deref() != Some(origin.as_str()) {
                return false;
            }
            let mut deduped = Vec::with_capacity(modules.len());
            for raw in modules.iter() {
                let name = raw.trim();
                if !name.is_empty() && !deduped.iter().any(|existing: &String| existing == name) {
                    deduped.push(name.to_string());
                }
            }
            if deduped.len() > MAX_DISMISSED_EXT_NOTICES_PER_ORIGIN {
                let excess = deduped.len() - MAX_DISMISSED_EXT_NOTICES_PER_ORIGIN;
                deduped.drain(0..excess);
            }
            *modules = deduped;
            !modules.is_empty()
        });
        if self.dismissed_extension_notices.len() > MAX_PREF_SCOPES {
            let mut keys: Vec<String> = self.dismissed_extension_notices.keys().cloned().collect();
            keys.sort();
            let excess = keys.len() - MAX_PREF_SCOPES;
            for drop_key in keys.into_iter().take(excess) {
                self.dismissed_extension_notices.remove(&drop_key);
            }
        }
    }

    /// Drops invalid presentation modes (anything other than `open`, `folded`, or `hidden`) and
    /// caps the ordered map to [`MAX_PRESENTATION_MODES`] newest entries (X-175, X-268).
    fn trim_presentation_mode(&mut self) {
        self.presentation_mode.trim();
    }

    fn trim_layout_slots(&mut self) {
        trim_slot_ids(&mut self.status_order, &mut self.status_hidden);
        trim_slot_ids(&mut self.composer_order, &mut self.composer_hidden);
        for layout in [
            &mut self.topbar_layout,
            &mut self.places_layout,
            &mut self.reply_layout,
        ] {
            trim_slot_ids(&mut layout.order, &mut layout.hidden);
            if let Some(shown) = &mut layout.shown {
                trim_slot_ids(&mut Vec::new(), shown);
            }
        }
    }

    /// Sanitizes remembered floating PiP dimensions and drag offset on load.
    fn trim_pip_geometry(&mut self) {
        if let Some((w, h)) = self.pip_floating_size {
            if !w.is_finite() || !h.is_finite() || w < 240.0 || h < 200.0 {
                self.pip_floating_size = None;
            } else {
                self.pip_floating_size = Some((w.clamp(320.0, 800.0), h.clamp(260.0, 1200.0)));
            }
        }
        if let Some((dx, dy)) = self.pip_floating_offset {
            if !dx.is_finite() || !dy.is_finite() {
                self.pip_floating_offset = None;
            } else {
                self.pip_floating_offset =
                    Some((dx.clamp(-4000.0, 4000.0), dy.clamp(-4000.0, 4000.0)));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rel1_prefs_path_without_home_uses_app_data_then_the_profile_folder() {
        let os = |s: &str| Some(std::ffi::OsString::from(s));
        let at = |parts: &[&str]| parts.iter().collect::<PathBuf>();
        // XDG_CONFIG_HOME wins everywhere.
        assert_eq!(
            prefs_path_from(os("/xdg"), os("/appdata"), os("/home/me")),
            Some(at(&["/xdg", "pi-pocket-rune", "prefs.json"]))
        );
        // Windows: APPDATA, also when HOME is set by a Unix-style shell.
        assert_eq!(
            prefs_path_from(None, os("/appdata"), os("/home/me")),
            Some(at(&["/appdata", "pi-pocket-rune", "prefs.json"]))
        );
        // Windows with no APPDATA, no HOME: the profile folder (`USERPROFILE`) as the home.
        assert_eq!(
            prefs_path_from(os(""), os(""), os("/users/me")),
            Some(at(&[
                "/users/me",
                ".config",
                "pi-pocket-rune",
                "prefs.json"
            ]))
        );
        assert_eq!(prefs_path_from(None, None, None), None);
        // This system always has a place for the preferences (HOME, or APPDATA / USERPROFILE).
        assert!(default_prefs_path().is_some());
    }

    #[test]
    fn load_save_roundtrip_and_history_cap() {
        let dir = std::env::temp_dir().join(format!("pp-prefs-test-{}", uuid::Uuid::new_v4()));
        let path = dir.join("prefs.json");

        // A missing file silently gives what a new installation starts with
        let defaults = LocalPrefs::load_from(&path);
        assert_eq!(defaults, LocalPrefs::first_start());
        assert_eq!(defaults.theme_id, "pocket-dark");
        assert_eq!(defaults.font_size, 15.0);

        let mut prefs = LocalPrefs {
            look: ThemeLook::Lantern.id().to_string(),
            theme_id: "desktop".into(),
            density: Density::Compact,
            column_width: ColumnWidth::Wide,
            thinking_mode: ThinkingMode::Open,
            font_size: 15.5,
            pinned_sessions: vec![10, 42],
            favorite_models: vec!["anthropic/claude-sonnet-4-6".into()],
            sidebar_width: Some(310.0),
            inspector_width: Some(420.0),
            tag_filter: vec!["backend".into()],
            access_mode: Some("cloudflare".into()),
            ..LocalPrefs::default()
        };
        prefs.viewed_diff_files.insert("src/main.rs".into(), true);
        prefs.work_cleared_at.insert(10, 1_700_000_000_000);
        prefs.drafts.insert(42, "draft message".into());
        prefs
            .presentation_mode
            .insert("42:art-1".into(), "open".into());

        for i in 0..120 {
            prefs.push_sent_history(format!("prompt {i}"));
        }
        assert_eq!(prefs.sent_history.len(), MAX_SENT_HISTORY);
        assert_eq!(
            prefs.sent_history.first().map(String::as_str),
            Some("prompt 20")
        );
        assert_eq!(
            prefs.sent_history.last().map(String::as_str),
            Some("prompt 119")
        );

        prefs.save_to(&path).expect("save should succeed");
        let loaded = LocalPrefs::load_from(&path);
        assert_eq!(loaded, prefs);

        // Corrupt JSON silently falls back to defaults
        fs::write(&path, b"{ not valid json").unwrap();
        assert_eq!(LocalPrefs::load_from(&path), LocalPrefs::default());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn conversation_size_restores_half_pixels_without_losing_other_prefs() {
        for (raw, expected) in [
            ("10", 10.0),
            ("15.5", 15.5),
            ("32", 32.0),
            ("0", 10.0),
            ("44", 32.0),
            ("15.24", 15.0),
            ("15.25", 15.5),
            (r#""19.5""#, 19.5),
            (r#""bad""#, 15.0),
            ("null", 15.0),
        ] {
            let json = format!(r#"{{"fontSize":{raw},"favoriteModels":["saved"]}}"#);
            let prefs: LocalPrefs = serde_json::from_str(&json).unwrap();
            assert_eq!(prefs.font_size, expected, "{json}");
            assert_eq!(prefs.favorite_models, ["saved"]);
            let copy: LocalPrefs =
                serde_json::from_value(serde_json::to_value(prefs).unwrap()).unwrap();
            assert_eq!(copy.font_size, expected);
        }
        assert_eq!(conversation_text_size(f32::NAN), DEFAULT_TEXT_SIZE);
    }

    #[test]
    fn old_prefs_with_unknown_fields_still_load() {
        let dir = std::env::temp_dir().join(format!("pp-prefs-unknown-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("prefs.json");
        fs::write(
            &path,
            br#"{"themeId":"lantern","fontSize":16.0,"splitSession":102}"#,
        )
        .unwrap();

        let loaded = LocalPrefs::load_from(&path);
        assert_eq!(loaded.theme_id, "lantern");
        assert_eq!(loaded.font_size, 16.0);

        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn t17_sec09_save_to_uses_private_modes() {
        use std::os::unix::fs::PermissionsExt;

        let root = std::env::temp_dir().join(format!("pp-prefs-sec09-{}", uuid::Uuid::new_v4()));
        let dir = root.join("pi-pocket-rune");
        let path = dir.join("prefs.json");

        let mut prefs = LocalPrefs::default();
        prefs.drafts.insert(1, "secret draft".into());
        prefs.push_sent_history("secret prompt");
        prefs.save_to(&path).expect("save_to should succeed");

        let dir_mode = fs::metadata(&dir).unwrap().permissions().mode();
        let file_mode = fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(
            dir_mode & 0o077,
            0,
            "prefs directory must not be group/world readable: {:o}",
            dir_mode & 0o777
        );
        assert_eq!(
            file_mode & 0o077,
            0,
            "prefs file must not be group/world readable: {:o}",
            file_mode & 0o777
        );

        // Even if an older version left 0755 dir and 0644 file, the next save tightens both.
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        prefs.save_to(&path).expect("resave should succeed");

        let dir_mode_after = fs::metadata(&dir).unwrap().permissions().mode();
        let file_mode_after = fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(
            dir_mode_after & 0o077,
            0,
            "existing prefs directory must be tightened: {:o}",
            dir_mode_after & 0o777
        );
        assert_eq!(
            file_mode_after & 0o077,
            0,
            "overwritten prefs file must be 0600: {:o}",
            file_mode_after & 0o777
        );

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn t17_st13_corrupt_prefs_renamed_to_bak_keeping_one() {
        let dir = std::env::temp_dir().join(format!("pp-prefs-bak-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("prefs.json");
        let bak_path = dir.join("prefs.json.bak");

        let first_corrupt = b"{ not valid json: first";
        fs::write(&path, first_corrupt).unwrap();
        assert_eq!(LocalPrefs::load_from(&path), LocalPrefs::default());
        assert!(
            bak_path.exists(),
            "corrupt prefs must be moved to prefs.json.bak"
        );
        assert_eq!(fs::read(&bak_path).unwrap(), first_corrupt);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let bak_mode = fs::metadata(&bak_path).unwrap().permissions().mode();
            assert_eq!(
                bak_mode & 0o077,
                0,
                "backup prefs file must not be group/world readable: {:o}",
                bak_mode & 0o777
            );
        }
        assert!(
            !path.exists(),
            "corrupt prefs.json should be renamed aside, not left in place"
        );

        // A second corrupt file replaces the single .bak rather than piling up backups.
        let second_corrupt = b"\xff\xfe not utf8 or json: second";
        fs::write(&path, second_corrupt).unwrap();
        assert_eq!(LocalPrefs::load_from(&path), LocalPrefs::default());
        assert_eq!(fs::read(&bak_path).unwrap(), second_corrupt);

        let entries: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .filter_map(Result::ok)
            .map(|e| e.file_name())
            .collect();
        assert_eq!(entries, vec![std::ffi::OsString::from("prefs.json.bak")]);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn t45_old_prefs_file_loads() {
        let dir = std::env::temp_dir().join(format!("pp-prefs-t45-old-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("prefs.json");
        // A file of the version before T-45: no `scopes`, no `diffLayout`.
        fs::write(
            &path,
            br#"{"themeId":"gruvbox","fontSize":15.0,"pinnedSessions":[3],
                "viewedDiffFiles":{"3:src/a.rs":true},"drafts":{"7":"old draft"},
                "sentHistory":["old prompt"],"tagFilter":["x"]}"#,
        )
        .unwrap();

        let loaded = LocalPrefs::load_from(&path);
        assert_eq!(
            loaded.theme_id, "gruvbox",
            "an old file must not reset to defaults"
        );
        assert_eq!(loaded.pinned_sessions, vec![3]);
        assert_eq!(loaded.drafts.get(&7).map(String::as_str), Some("old draft"));
        assert_eq!(loaded.sent_history, vec!["old prompt".to_string()]);
        assert!(loaded.scopes.is_empty());
        assert_eq!(loaded.diff_layout, None);
        assert!(
            !dir.join("prefs.json.bak").exists(),
            "an old file is not corrupt"
        );

        // The new fields round-trip, and a scope whose key could carry a token is never written.
        let mut prefs = loaded;
        prefs.diff_layout = Some("split".into());
        let kept = prefs.scope_mut("http://127.0.0.1:4001", "alice");
        kept.seen_since = Some(1_000);
        kept.unread = vec![5];
        prefs
            .scope_mut("http://127.0.0.1:4001/?token=SECRET", "alice")
            .unread = vec![6];
        prefs.scope_mut("http://127.0.0.1:4002", "").unread = vec![7];
        prefs.save_to(&path).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(!text.contains("SECRET"), "a token reached the prefs file");
        let again = LocalPrefs::load_from(&path);
        assert_eq!(again.diff_layout.as_deref(), Some("split"));
        assert_eq!(again.scopes.len(), 1);
        let kept = again.scope("http://127.0.0.1:4001", "alice").unwrap();
        assert_eq!(kept.seen_since, Some(1_000));
        assert_eq!(kept.unread, vec![5]);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn t91_x209_dismissed_extension_notices_roundtrip_and_sanitizes_origin() {
        let dir = std::env::temp_dir().join(format!("pp-prefs-t91-{}", uuid::Uuid::new_v4()));
        let path = dir.join("prefs.json");

        let mut prefs = LocalPrefs::default();
        prefs.dismissed_extension_notices.insert(
            "http://127.0.0.1:8787".into(),
            vec![
                "classifier-hub".into(),
                "  ".into(),
                "classifier-hub".into(),
                "hush".into(),
            ],
        );
        prefs.dismissed_extension_notices.insert(
            "http://127.0.0.1:8787/?token=SECRET".into(),
            vec!["bad-origin".into()],
        );
        prefs
            .dismissed_extension_notices
            .insert(String::new(), vec!["empty-origin".into()]);
        prefs
            .dismissed_extension_notices
            .insert("http://127.0.0.1:9999".into(), Vec::new());

        prefs.save_to(&path).expect("save prefs");
        let raw = fs::read_to_string(&path).expect("read saved json");
        assert!(!raw.contains("SECRET"), "token must never reach prefs.json");
        assert!(!raw.contains("bad-origin"));
        assert!(!raw.contains("empty-origin"));

        let loaded = LocalPrefs::load_from(&path);
        assert_eq!(loaded.dismissed_extension_notices.len(), 1);
        assert_eq!(
            loaded
                .dismissed_extension_notices
                .get("http://127.0.0.1:8787")
                .map(Vec::as_slice),
            Some(["classifier-hub".to_string(), "hush".to_string()].as_slice())
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn t104_x229_prefs_look_id_and_scoped_look_roundtrip() {
        let dir = std::env::temp_dir().join(format!("pp-prefs-t104-{}", uuid::Uuid::new_v4()));
        let path = dir.join("prefs.json");

        // Old prefs with built-in look names load without loss.
        fs::create_dir_all(&dir).unwrap();
        fs::write(&path, br#"{"look":"lantern","themeId":"gruvbox"}"#).unwrap();
        let old = LocalPrefs::load_from(&path);
        assert_eq!(old.look, "lantern");
        assert!(!dir.join("prefs.json.bak").exists());

        // Scoped server look keeps a non-empty custom id and drops built-in or empty ids.
        let mut prefs = LocalPrefs {
            look: "  ".into(),
            ..LocalPrefs::default()
        };
        prefs.scope_mut("http://127.0.0.1:4001", "alice").look = Some(" gallery-look ".into());
        prefs.scope_mut("http://127.0.0.1:4002", "alice").look = Some("pocket".into());
        prefs
            .scope_mut("http://127.0.0.1:4001/?token=SECRET", "alice")
            .look = Some("secret-look".into());

        prefs.save_to(&path).expect("save prefs");
        let raw = fs::read_to_string(&path).expect("read prefs");
        assert!(!raw.contains("SECRET"), "token must never reach prefs.json");
        assert!(!raw.contains("secret-look"));

        let loaded = LocalPrefs::load_from(&path);
        assert_eq!(loaded.look, "pocket", "blank look normalizes to pocket");
        assert_eq!(
            loaded
                .scope("http://127.0.0.1:4001", "alice")
                .and_then(|s| s.look.as_deref()),
            Some("gallery-look")
        );
        assert!(
            loaded.scope("http://127.0.0.1:4002", "alice").is_none(),
            "built-in look in scope is dropped so empty scope is not kept"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn b226e_p016_scoped_pin_order_roundtrip() {
        let dir = std::env::temp_dir().join(format!("pp-prefs-b226e-{}", uuid::Uuid::new_v4()));
        let path = dir.join("prefs.json");

        let mut prefs = LocalPrefs {
            pinned_sessions: vec![30, 10, 20, 10],
            ..LocalPrefs::default()
        };
        prefs
            .scope_mut("http://127.0.0.1:4001", "alice")
            .pinned_sessions = vec![103, 101, 102, 101];
        prefs
            .scope_mut("http://127.0.0.1:4001/?token=SECRET", "alice")
            .pinned_sessions = vec![999];

        prefs.save_to(&path).expect("save prefs");
        let raw = fs::read_to_string(&path).expect("read prefs");
        assert!(!raw.contains("SECRET"), "token must never reach prefs.json");
        assert!(!raw.contains("999"));

        let loaded = LocalPrefs::load_from(&path);
        assert_eq!(
            loaded.pinned_sessions,
            vec![30, 10, 20],
            "unscoped pins keep exact user order while deduplicating"
        );
        assert_eq!(
            loaded
                .scope("http://127.0.0.1:4001", "alice")
                .map(|s| s.pinned_sessions.as_slice()),
            Some([103, 101, 102].as_slice()),
            "scoped pins keep exact user order while deduplicating"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn t78_x175_invalid_modes_dropped_and_cap_256() {
        let dir = std::env::temp_dir().join(format!("pp-prefs-t78-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("prefs.json");
        let modes = ["open", "folded", "hidden"];

        // 1. 270 valid kinds interleaved with invalid string modes: drop invalid, keep 256 newest.
        let mut pairs = Vec::new();
        pairs.push(r#""x.bad.first":"slides""#.to_string());
        for i in 0..270usize {
            let mode = modes[i % modes.len()];
            pairs.push(format!(r#""x.mod.k{i:03}":"{mode}""#));
            if i == 10 {
                pairs.push(r#""x.bad.empty":"""#.to_string());
            } else if i == 135 {
                pairs.push(r#""x.bad.upper":"OPEN""#.to_string());
                pairs.push(r#""x.bad.space":" open ""#.to_string());
            }
        }
        pairs.push(r#""x.bad.last":"collapsed""#.to_string());
        let json = format!(r#"{{"presentationMode":{{{}}}}}"#, pairs.join(","));
        fs::write(&path, json).unwrap();

        let loaded = LocalPrefs::load_from(&path);
        assert!(
            !dir.join("prefs.json.bak").exists(),
            "valid json must not be treated as corrupt"
        );
        assert_eq!(
            loaded.presentation_mode.len(),
            256,
            "presentation_mode must be capped at 256 kinds on load"
        );
        for bad in [
            "x.bad.first",
            "x.bad.empty",
            "x.bad.upper",
            "x.bad.space",
            "x.bad.last",
        ] {
            assert!(
                !loaded.presentation_mode.contains_key(bad),
                "invalid mode entry {bad} must be dropped on load"
            );
        }
        for i in 0..14usize {
            let old_key = format!("x.mod.k{i:03}");
            assert!(
                !loaded.presentation_mode.contains_key(&old_key),
                "oldest entry {old_key} must be evicted past 256 kinds"
            );
        }
        for i in 14..270usize {
            let key = format!("x.mod.k{i:03}");
            let expected = modes[i % modes.len()];
            assert_eq!(
                loaded.presentation_mode.get(&key).map(String::as_str),
                Some(expected),
                "newest entry {key} must be retained with mode {expected}"
            );
        }

        // 2. Non-string JSON values are dropped without corrupting prefs or consuming cap slots.
        let mut mixed = vec![
            r#""x.bad.num":42"#.to_string(),
            r#""x.bad.null":null"#.to_string(),
            r#""x.bad.bool":true"#.to_string(),
            r#""x.bad.arr":["open"]"#.to_string(),
            r#""x.bad.obj":{"mode":"open"}"#.to_string(),
        ];
        for i in 0..256usize {
            let mode = modes[i % modes.len()];
            mixed.push(format!(r#""x.keep.k{i:03}":"{mode}""#));
        }
        fs::write(
            &path,
            format!(r#"{{"presentationMode":{{{}}}}}"#, mixed.join(",")),
        )
        .unwrap();

        let loaded_mixed = LocalPrefs::load_from(&path);
        assert!(
            !dir.join("prefs.json.bak").exists(),
            "non-string presentationMode values must be dropped, not mark prefs corrupt"
        );
        assert_eq!(loaded_mixed.presentation_mode.len(), 256);
        for i in 0..256usize {
            let key = format!("x.keep.k{i:03}");
            assert_eq!(
                loaded_mixed.presentation_mode.get(&key).map(String::as_str),
                Some(modes[i % modes.len()])
            );
        }

        // 3. Duplicate key takes its latest position and value; invalid override drops the key.
        let mut dup = Vec::new();
        dup.push(r#""x.dup.k000":"open""#.to_string());
        for i in 1..=257usize {
            dup.push(format!(r#""x.dup.k{i:03}":"folded""#));
        }
        dup.push(r#""x.dup.k255":"bogus""#.to_string());
        dup.push(r#""x.dup.k000":"hidden""#.to_string());
        fs::write(
            &path,
            format!(r#"{{"presentationMode":{{{}}}}}"#, dup.join(",")),
        )
        .unwrap();

        let loaded_dup = LocalPrefs::load_from(&path);
        assert_eq!(loaded_dup.presentation_mode.len(), 256);
        assert_eq!(
            loaded_dup
                .presentation_mode
                .get("x.dup.k000")
                .map(String::as_str),
            Some("hidden"),
            "key updated at the end must be kept as newest with its updated mode"
        );
        assert!(
            !loaded_dup.presentation_mode.contains_key("x.dup.k001"),
            "oldest surviving key must be evicted once k000 moves to the end"
        );
        assert!(
            !loaded_dup.presentation_mode.contains_key("x.dup.k255"),
            "key overridden with an invalid mode must be dropped"
        );

        // 4. Null presentationMode loads cleanly as empty.
        fs::write(&path, br#"{"presentationMode":null}"#).unwrap();
        let loaded_null = LocalPrefs::load_from(&path);
        assert!(!dir.join("prefs.json.bak").exists());
        assert!(loaded_null.presentation_mode.is_empty());

        // 5. save_to also strips invalid modes and bounds to 256 entries.
        let mut dirty = LocalPrefs::default();
        dirty
            .presentation_mode
            .insert("x.bad.save".into(), "slides".into());
        for i in 0..265usize {
            dirty
                .presentation_mode
                .insert(format!("x.save.k{i:03}"), modes[i % modes.len()].into());
        }
        dirty.save_to(&path).expect("save should succeed");
        let raw: serde_json::Value =
            serde_json::from_slice(&fs::read(&path).unwrap()).expect("saved json parses");
        let saved_map = raw["presentationMode"]
            .as_object()
            .expect("presentationMode object");
        assert_eq!(saved_map.len(), 256);
        assert!(!saved_map.contains_key("x.bad.save"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn t132_x291_prefs_round_trip() {
        let dir = std::env::temp_dir().join(format!("pp-prefs-t132-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("prefs.json");

        // Defaults match web/theme.js:106-110 (quoteReply: true, askPipQuote: true, quoteStyle: "fade").
        let defaults = LocalPrefs::default();
        assert!(defaults.quote_reply);
        assert!(defaults.ask_pip_quote);
        assert_eq!(defaults.quote_style, QuoteStyle::Fade);

        // An old prefs.json without the quote fields loads with those defaults and no .bak.
        fs::write(&path, br#"{"themeId":"gruvbox"}"#).unwrap();
        let from_old = LocalPrefs::load_from(&path);
        assert!(from_old.quote_reply);
        assert!(from_old.ask_pip_quote);
        assert_eq!(from_old.quote_style, QuoteStyle::Fade);
        assert!(!dir.join("prefs.json.bak").exists());

        // Non-default switches and every QuoteStyle variant round-trip with web JSON field names.
        for style in QuoteStyle::ALL.iter().copied() {
            let prefs = LocalPrefs {
                quote_reply: false,
                ask_pip_quote: false,
                quote_style: style,
                ..LocalPrefs::default()
            };
            prefs.save_to(&path).expect("save prefs");
            let raw: serde_json::Value =
                serde_json::from_slice(&fs::read(&path).unwrap()).expect("saved json parses");
            assert_eq!(raw["quoteReply"], serde_json::Value::Bool(false));
            assert_eq!(raw["askPipQuote"], serde_json::Value::Bool(false));
            assert_eq!(
                raw["quoteStyle"],
                serde_json::Value::String(style.id().into())
            );

            let loaded = LocalPrefs::load_from(&path);
            assert!(!loaded.quote_reply);
            assert!(!loaded.ask_pip_quote);
            assert_eq!(loaded.quote_style, style);
        }

        // Unknown future quoteStyle falls back to Fade without marking prefs corrupt (web quoteStyleOf).
        fs::write(
            &path,
            br#"{"quoteReply":true,"askPipQuote":false,"quoteStyle":"future-style"}"#,
        )
        .unwrap();
        let unknown = LocalPrefs::load_from(&path);
        assert!(unknown.quote_reply);
        assert!(!unknown.ask_pip_quote);
        assert_eq!(unknown.quote_style, QuoteStyle::Fade);
        assert!(!dir.join("prefs.json.bak").exists());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn b2_21c_prefs_default_os_on_in_app_completions_off_and_old_file_loads() {
        let dir = std::env::temp_dir().join(format!("pp-prefs-b221c-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("prefs.json");

        // Defaults: master switch and all 6 kinds on (`src/server/push.ts:34`).
        let defaults = LocalPrefs::default();
        assert_eq!(defaults.notify, NotifyPrefs::default());
        assert!(!defaults.notify.in_app_completions);
        assert!(defaults.notify.enabled);
        assert!(defaults.notify.done);
        assert!(defaults.notify.approval);
        assert!(defaults.notify.limit);
        assert!(defaults.notify.stalled);
        assert!(defaults.notify.mention);
        assert!(defaults.notify.chat);

        let raw: serde_json::Value =
            serde_json::to_value(&defaults).expect("LocalPrefs serializes");
        let notify = raw
            .get("notify")
            .and_then(|v| v.as_object())
            .expect("B2-21c: LocalPrefs must have a `notify` object (P-165)");
        for key in [
            "enabled", "done", "approval", "limit", "stalled", "mention", "chat",
        ] {
            assert_eq!(
                notify.get(key),
                Some(&serde_json::Value::Bool(true)),
                "B2-21c: notify.{key} must default to true"
            );
        }

        // An old prefs.json without `notify` uses the defaults and writes no .bak.
        fs::write(&path, br#"{"themeId":"gruvbox"}"#).unwrap();
        let from_old = LocalPrefs::load_from(&path);
        assert_eq!(from_old.notify, NotifyPrefs::default());
        assert!(!dir.join("prefs.json.bak").exists());

        // Existing OS choices do not opt a person into completion pop-ups.
        fs::write(&path, br#"{"notify":{"done":false,"mention":false}}"#).unwrap();
        let partial = LocalPrefs::load_from(&path);
        assert!(!partial.notify.in_app_completions);
        assert!(partial.notify.enabled);
        assert!(!partial.notify.done);
        assert!(partial.notify.approval);
        assert!(partial.notify.limit);
        assert!(partial.notify.stalled);
        assert!(!partial.notify.mention);
        assert!(partial.notify.chat);
        assert!(!dir.join("prefs.json.bak").exists());

        // Round-trip save/load preserves non-default settings.
        let custom = LocalPrefs {
            notify: NotifyPrefs {
                in_app_completions: true,
                enabled: false,
                done: false,
                approval: true,
                limit: false,
                stalled: false,
                mention: true,
                chat: false,
            },
            ..LocalPrefs::default()
        };
        custom.save_to(&path).expect("save custom notify prefs");
        let loaded = LocalPrefs::load_from(&path);
        assert_eq!(loaded.notify, custom.notify);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn b3_29d_prefs_status_slots_load_save_and_old_file() {
        let dir = std::env::temp_dir().join(format!("pp-prefs-b329d-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("prefs.json");

        // Old prefs.json without statusOrder / statusHidden loads cleanly without writing .bak.
        fs::write(&path, br#"{"themeId":"gruvbox"}"#).unwrap();
        let from_old = LocalPrefs::load_from(&path);
        assert_eq!(from_old.theme_id, "gruvbox");
        assert!(!dir.join("prefs.json.bak").exists());

        // Custom statusOrder / statusHidden round-trip through JSON, trimming whitespace and
        // deduplicating order while keeping first-seen order and unknown future/extension ids.
        fs::write(
            &path,
            br#"{"statusOrder":[" core:spend ","core:cache","core:spend","  ","ext:demo:pill"],"statusHidden":["core:cache","  ","desktop:help"]}"#,
        )
        .unwrap();
        let loaded = LocalPrefs::load_from(&path);
        assert!(!dir.join("prefs.json.bak").exists());

        let saved_path = dir.join("prefs-roundtrip.json");
        loaded.save_to(&saved_path).expect("save status slot prefs");
        let raw: serde_json::Value =
            serde_json::from_slice(&fs::read(&saved_path).unwrap()).expect("saved json parses");
        let order = raw
            .get("statusOrder")
            .and_then(|v| v.as_array())
            .expect("B3-29d: LocalPrefs must persist `statusOrder` (P-116)");
        let order_strs: Vec<&str> = order.iter().filter_map(|v| v.as_str()).collect();
        assert_eq!(
            order_strs,
            vec!["core:spend", "core:cache", "ext:demo:pill"],
            "B3-29d: statusOrder must preserve order, trim, and deduplicate"
        );
        let hidden = raw
            .get("statusHidden")
            .and_then(|v| v.as_array())
            .expect("B3-29d: LocalPrefs must persist `statusHidden` (P-116)");
        let hidden_strs: Vec<&str> = hidden.iter().filter_map(|v| v.as_str()).collect();
        assert_eq!(
            hidden_strs,
            vec!["core:cache", "desktop:help"],
            "B3-29d: statusHidden must persist non-empty ids in sorted order"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a11y26_x329_scoped_closed_groups_roundtrip_and_trim() {
        let dir = std::env::temp_dir().join(format!("pp-prefs-a11y26-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("prefs.json");

        let mut prefs = LocalPrefs::default();
        prefs
            .scope_mut("http://127.0.0.1:4001", "alice")
            .closed_groups = vec![
            "sb-bucket:today".into(),
            "sb-folder:/work/app".into(),
            "sb-bucket:today".into(),
            QUIET_OPEN_PREF_KEY.into(),
            "42:ag-1".into(),
            String::new(),
        ];
        prefs.save_to(&path).expect("save closed_groups prefs");

        let raw = fs::read_to_string(&path).unwrap();
        assert!(
            raw.contains("\"closedGroups\""),
            "X-329: ScopedPrefs must serialize closed_groups as camelCase `closedGroups`"
        );
        let loaded = LocalPrefs::load_from(&path);
        let scope = loaded
            .scope("http://127.0.0.1:4001", "alice")
            .expect("scope kept");
        assert_eq!(
            scope.closed_groups,
            vec![
                "sb-bucket:today".to_string(),
                "sb-folder:/work/app".to_string(),
                QUIET_OPEN_PREF_KEY.to_string(),
            ],
            "X-329: closed_groups must deduplicate and drop non-sidebar keys"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn layout_slots_load_old_prefs_trim_and_reset_independently() {
        let dir = std::env::temp_dir().join(format!("pp-slots-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("prefs.json");
        fs::write(&path, r#"{"statusHidden":["core:cache"]}"#).unwrap();
        let mut prefs = LocalPrefs::load_from(&path);
        assert!(prefs.topbar_layout.is_empty());
        assert!(prefs.places_layout.is_empty());
        assert!(prefs.reply_layout.is_empty());
        prefs.topbar_layout.order = [" core:files ", "core:files", "", "ext:future:item"]
            .map(str::to_string)
            .to_vec();
        prefs.places_layout.hidden.insert(" core:files ".into());
        prefs.reply_layout.order = vec!["core:copy".into(), "core:react".into()];
        prefs.reply_layout.hidden.insert("core:pin".into());
        prefs.save_to(&path).unwrap();
        let mut loaded = LocalPrefs::load_from(&path);
        assert_eq!(
            loaded.topbar_layout.order,
            ["core:files", "ext:future:item"]
        );
        assert!(loaded.places_layout.hidden.contains("core:files"));
        assert_eq!(loaded.reply_layout, prefs.reply_layout);
        loaded.places_layout = Default::default();
        loaded.save_to(&path).unwrap();
        let raw: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert!(raw.get("placesLayout").is_none());
        assert_eq!(raw["topbarLayout"]["order"][0], "core:files");
        assert_eq!(raw["replyLayout"]["hidden"][0], "core:pin");
        assert_eq!(raw["statusHidden"][0], "core:cache");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn p147_prefs_composer_slots_roundtrip_and_trim() {
        let dir = std::env::temp_dir().join(format!("pp-prefs-p147-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("prefs.json");

        fs::write(
            &path,
            br#"{"composerOrder":[" core:plan ","core:attach","core:plan","  ","ext:demo:pin"],"composerHidden":["core:history","  "]}"#,
        )
        .unwrap();
        let loaded = LocalPrefs::load_from(&path);
        assert_eq!(
            loaded.composer_order,
            vec!["core:plan", "core:attach", "ext:demo:pin"]
        );
        assert_eq!(
            loaded.composer_hidden.iter().map(String::as_str).collect::<Vec<_>>(),
            vec!["core:history"]
        );

        let saved_path = dir.join("prefs-out.json");
        loaded.save_to(&saved_path).expect("save composer prefs");
        let raw: serde_json::Value =
            serde_json::from_slice(&fs::read(&saved_path).unwrap()).expect("saved json parses");
        assert_eq!(
            raw.get("composerOrder"),
            Some(&serde_json::json!(["core:plan", "core:attach", "ext:demo:pin"]))
        );
        assert_eq!(
            raw.get("composerHidden"),
            Some(&serde_json::json!(["core:history"]))
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn par6_p054_p055_appearance_prefs_roundtrip_and_lenient_defaults() {
        let dir = std::env::temp_dir().join(format!("pp-prefs-par6-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("prefs.json");

        // Defaults match web defaults.
        let defaults = LocalPrefs::default();
        assert!(defaults.tiling);
        assert!(!defaults.wallpaper);
        assert!(!defaults.show_session_tabs);
        assert!(!defaults.sidebar_folded);
        assert!(!defaults.session_details);
        assert!(defaults.fold_activity);
        assert_eq!(defaults.motion, MotionPref::Auto);
        assert_eq!(defaults.tool_calls, ToolCallsPref::StayOpen);
        assert_eq!(defaults.folded_lessons, FoldedLessons::Card);
        assert!(!defaults.wait_for_updates);

        // A new installation has no tiles; a person who has the app keeps them.
        let first = LocalPrefs::load_from(&path);
        assert_eq!(first, LocalPrefs { tiling: false, ..LocalPrefs::default() });
        first.save_to(&path).unwrap();
        assert!(!LocalPrefs::load_from(&path).tiling);

        // Old JSON missing new fields falls back to defaults cleanly.
        fs::write(&path, r#"{"themeId":"pocket-dark"}"#).unwrap();
        let from_old = LocalPrefs::load_from(&path);
        assert!(from_old.tiling);
        assert!(!from_old.wallpaper);
        assert!(!from_old.show_session_tabs);
        assert!(!from_old.peeks);
        assert!(!from_old.sidebar_folded);
        assert!(!from_old.session_details);
        assert!(from_old.fold_activity);
        assert_eq!(from_old.motion, MotionPref::Auto);
        assert_eq!(from_old.tool_calls, ToolCallsPref::StayOpen);
        assert_eq!(from_old.folded_lessons, FoldedLessons::Card);
        assert!(!from_old.wait_for_updates);

        // Full roundtrip with non-default values.
        let custom = LocalPrefs {
            tiling: false,
            wallpaper: true,
            show_session_tabs: true,
            peeks: true,
            sidebar_folded: true,
            session_details: true,
            fold_activity: false,
            motion: MotionPref::Reduced,
            tool_calls: ToolCallsPref::OnlyWhenFinished,
            folded_lessons: FoldedLessons::Badge,
            wait_for_updates: true,
            ..LocalPrefs::default()
        };
        custom.save_to(&path).expect("save par6 prefs");
        let loaded = LocalPrefs::load_from(&path);
        assert!(!loaded.tiling);
        assert!(loaded.wallpaper);
        assert!(loaded.show_session_tabs);
        assert!(loaded.peeks);
        assert!(loaded.sidebar_folded);
        assert!(loaded.session_details);
        assert!(!loaded.fold_activity);
        assert_eq!(loaded.motion, MotionPref::Reduced);
        assert_eq!(loaded.tool_calls, ToolCallsPref::OnlyWhenFinished);
        assert_eq!(loaded.folded_lessons, FoldedLessons::Badge);
        assert!(loaded.wait_for_updates);

        // Also roundtrip FoldWhenFinished explicitly.
        let fold_custom = LocalPrefs {
            tool_calls: ToolCallsPref::FoldWhenFinished,
            ..LocalPrefs::default()
        };
        fold_custom.save_to(&path).expect("save fold_when_finished");
        let loaded_fold = LocalPrefs::load_from(&path);
        assert_eq!(loaded_fold.tool_calls, ToolCallsPref::FoldWhenFinished);

        // Web "fluid" maps to MotionPref::Fluid; unknown enum values fall back to defaults without corrupting file.
        fs::write(
            &path,
            r#"{"motion":"fluid","toolCalls":"fold-when-finished","foldedLessons":"unknown-mode","pipMode":"board","codeLigatures":"on"}"#,
        )
        .unwrap();
        let lenient = LocalPrefs::load_from(&path);
        assert_eq!(lenient.motion, MotionPref::Fluid);
        assert_eq!(lenient.tool_calls, ToolCallsPref::FoldWhenFinished);
        assert_eq!(lenient.folded_lessons, FoldedLessons::Card);
        assert_eq!(lenient.pip_mode, PipMode::Board);
        assert_eq!(lenient.code_ligatures, CodeLigaturesPref::On);

        fs::write(
            &path,
            r#"{"motion":"bogus","toolCalls":"bogus","pipMode":"bogus","codeLigatures":"bogus"}"#,
        )
        .unwrap();
        let unknown = LocalPrefs::load_from(&path);
        assert_eq!(unknown.motion, MotionPref::Auto);
        assert_eq!(unknown.tool_calls, ToolCallsPref::StayOpen);
        assert_eq!(unknown.pip_mode, PipMode::Floating);
        assert_eq!(unknown.code_ligatures, CodeLigaturesPref::Theme);

        // Floating PiP geometry & new appearance prefs roundtrip cleanly.
        let alpha7 = LocalPrefs {
            motion: MotionPref::Fluid,
            pip_mode: PipMode::Board,
            code_ligatures: CodeLigaturesPref::Off,
            pip_floating_size: Some((520.0, 610.0)),
            pip_floating_offset: Some((-40.0, -24.0)),
            ..LocalPrefs::default()
        };
        alpha7.save_to(&path).expect("save alpha7 prefs");
        let loaded_a7 = LocalPrefs::load_from(&path);
        assert_eq!(loaded_a7.motion, MotionPref::Fluid);
        assert_eq!(loaded_a7.pip_mode, PipMode::Board);
        assert_eq!(loaded_a7.code_ligatures, CodeLigaturesPref::Off);
        assert_eq!(loaded_a7.pip_floating_size, Some((520.0, 610.0)));
        assert_eq!(loaded_a7.pip_floating_offset, Some((-40.0, -24.0)));

        // Out-of-range floating PiP size is dropped rather than poisoning layout.
        fs::write(
            &path,
            r#"{"pipFloatingSize":[10.0,20.0],"codeLigatures":true}"#,
        )
        .unwrap();
        let sanitized = LocalPrefs::load_from(&path);
        assert_eq!(sanitized.pip_floating_size, None);
        assert_eq!(sanitized.code_ligatures, CodeLigaturesPref::On);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn assistant_voice_prefs_roundtrip_and_defaults() {
        let dir = std::env::temp_dir().join(format!("pp-state-voice-prefs-{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        let path = dir.join("prefs.json");

        let defaults = LocalPrefs::default();
        assert!(defaults.assistant_mode);
        assert!(!defaults.assistant_speak);
        assert!(defaults.assistant_shortcut.is_none());

        let custom = LocalPrefs {
            assistant_mode: false,
            assistant_speak: true,
            assistant_shortcut: Some(AssistantShortcut {
                code: "KeyZ".into(),
                ctrl: true,
                alt: true,
                shift: false,
                meta: false,
            }),
            ..LocalPrefs::default()
        };
        custom.save_to(&path).expect("save voice prefs");
        let loaded = LocalPrefs::load_from(&path);
        assert!(!loaded.assistant_mode);
        assert!(loaded.assistant_speak);
        assert_eq!(loaded.assistant_shortcut, custom.assistant_shortcut);

        let _ = fs::remove_dir_all(&dir);
    }
}
