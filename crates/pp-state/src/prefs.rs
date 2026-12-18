use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use pp_protocol::types::ConversationId;
use serde::{Deserialize, Serialize};

use crate::themes::{ColumnWidth, Density, ThemeLook, ThinkingMode};

/// Maximum number of sent prompts persisted in `LocalPrefs::sent_history`.
pub const MAX_SENT_HISTORY: usize = 100;

fn default_theme_id() -> String {
    "pocket-dark".to_string()
}

fn default_font_size() -> f32 {
    14.0
}

/// Persistent local desktop preferences saved to `~/.config/pi-pocket-rune/prefs.json`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LocalPrefs {
    #[serde(default)]
    pub look: ThemeLook,
    #[serde(default = "default_theme_id")]
    pub theme_id: String,
    #[serde(default)]
    pub density: Density,
    #[serde(default)]
    pub column_width: ColumnWidth,
    #[serde(default)]
    pub thinking_mode: ThinkingMode,
    #[serde(default = "default_font_size")]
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
    #[serde(default)]
    pub sent_history: Vec<String>,
    #[serde(default)]
    pub tag_filter: Vec<String>,
    #[serde(default)]
    pub sidebar_width: Option<f32>,
    #[serde(default)]
    pub inspector_width: Option<f32>,
    #[serde(default)]
    pub presentation_mode: HashMap<String, String>,
    #[serde(default)]
    pub access_mode: Option<String>,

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
    // ── lane: extensions.ui ───────────────────────────────────────────
    //    extensions.ui: add new items at the end of this lane.
    // ── end of extensions.ui lane header ──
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
    // ── lane: notify ──────────────────────────────────────────────────
    //    notify: add new items at the end of this lane.
    // ── end of notify lane header ──
    // ── lane: protocol ────────────────────────────────────────────────
    //    protocol: add new items at the end of this lane.
    // ── end of protocol lane header ──
}

impl Default for LocalPrefs {
    fn default() -> Self {
        Self {
            look: ThemeLook::default(),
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
            sent_history: Vec::new(),
            tag_filter: Vec::new(),
            sidebar_width: None,
            inspector_width: None,
            presentation_mode: HashMap::new(),
            access_mode: None,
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
            // ── lane: extensions.ui ───────────────────────────────────────────
            //    extensions.ui: add new items at the end of this lane.
            // ── end of extensions.ui lane header ──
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
            // ── lane: notify ──────────────────────────────────────────────────
            //    notify: add new items at the end of this lane.
            // ── end of notify lane header ──
            // ── lane: protocol ────────────────────────────────────────────────
            //    protocol: add new items at the end of this lane.
            // ── end of protocol lane header ──
        }
    }
}

/// Returns `~/.config/pi-pocket-rune/prefs.json` (respecting `XDG_CONFIG_HOME` when set).
pub fn default_prefs_path() -> Option<PathBuf> {
    if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME")
        && !xdg.is_empty()
    {
        return Some(PathBuf::from(xdg).join("pi-pocket-rune").join("prefs.json"));
    }
    let home = std::env::var_os("HOME").filter(|v| !v.is_empty())?;
    Some(
        PathBuf::from(home)
            .join(".config")
            .join("pi-pocket-rune")
            .join("prefs.json"),
    )
}

impl LocalPrefs {
    /// Loads preferences from the default config path, silently returning defaults if missing or corrupt.
    pub fn load() -> Self {
        match default_prefs_path() {
            Some(path) => Self::load_from(&path),
            None => Self::default(),
        }
    }

    /// Loads preferences from `path`, silently falling back to defaults on missing or invalid files.
    pub fn load_from(path: &Path) -> Self {
        let Ok(raw) = fs::read_to_string(path) else {
            return Self::default();
        };
        let Ok(mut prefs) = serde_json::from_str::<Self>(&raw) else {
            return Self::default();
        };
        prefs.trim_sent_history();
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
    pub fn save_to(&self, path: &Path) -> io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }

        let mut normalized = self.clone();
        normalized.trim_sent_history();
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

        if let Err(err) = fs::write(&tmp_path, &bytes) {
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

    fn trim_sent_history(&mut self) {
        if self.sent_history.len() > MAX_SENT_HISTORY {
            let excess = self.sent_history.len() - MAX_SENT_HISTORY;
            self.sent_history.drain(0..excess);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn load_save_roundtrip_and_history_cap() {
        let dir = std::env::temp_dir().join(format!("pp-prefs-test-{}", uuid::Uuid::new_v4()));
        let path = dir.join("prefs.json");

        // Missing file silently returns defaults
        let defaults = LocalPrefs::load_from(&path);
        assert_eq!(defaults, LocalPrefs::default());
        assert_eq!(defaults.theme_id, "pocket-dark");
        assert_eq!(defaults.font_size, 14.0);

        let mut prefs = LocalPrefs {
            look: ThemeLook::Lantern,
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
            .insert("42:art-1".into(), "slides".into());

        for i in 0..120 {
            prefs.push_sent_history(format!("prompt {i}"));
        }
        assert_eq!(prefs.sent_history.len(), MAX_SENT_HISTORY);
        assert_eq!(prefs.sent_history.first().map(String::as_str), Some("prompt 20"));
        assert_eq!(prefs.sent_history.last().map(String::as_str), Some("prompt 119"));

        prefs.save_to(&path).expect("save should succeed");
        let loaded = LocalPrefs::load_from(&path);
        assert_eq!(loaded, prefs);

        // Corrupt JSON silently falls back to defaults
        fs::write(&path, b"{ not valid json").unwrap();
        assert_eq!(LocalPrefs::load_from(&path), LocalPrefs::default());

        let _ = fs::remove_dir_all(&dir);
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
}
