//! The places of a person's widgets, as the app keeps them on this computer.
//!
//! The fields have the names of the stored layout of the web app (`docs/plans/widgets-anywhere.md`
//! of the server, section 7). The name, the device memory, and the alert answers stay here only.

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::{BTreeMap, HashSet};

/// The most widgets that are open at a time.
pub const MAX_KEPT_WIDGETS: usize = 32;
/// The longest device memory of a widget, as JSON.
pub const MAX_WIDGET_MEMORY: usize = 65_536;
/// Like the web app, count writes to different live versions separately.
const MAX_MEMORIES: usize = 100;
const MAX_ALERT_ANSWERS: usize = 256;

/// A widget that a page or a file names: the server makes ids of these characters only.
pub fn is_widget_id(id: &str) -> bool {
    (1..=80).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// A part that does not read is as if it was not there. It never costs the other settings.
pub(crate) fn readable<'de, D: Deserializer<'de>, T: DeserializeOwned + Default>(from: D) -> Result<T, D::Error> {
    let value = serde_json::Value::deserialize(from)?;
    Ok(serde_json::from_value(value).unwrap_or_default())
}

fn each_readable<'de, D: Deserializer<'de>, T: DeserializeOwned>(from: D) -> Result<Vec<T>, D::Error> {
    let all: Vec<serde_json::Value> = readable(from)?;
    Ok(all.into_iter().filter_map(|one| serde_json::from_value(one).ok()).collect())
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct KeptWidgets {
    /// Tabs from left to right, and floats from back to front.
    #[serde(deserialize_with = "each_readable")]
    pub widgets: Vec<KeptWidget>,
    /// By name: `left`, `right`, `bottom`, `sidebar`.
    #[serde(deserialize_with = "readable")]
    pub docks: BTreeMap<String, KeptDock>,
    /// Whether a widget may alert with a sound, by widget: only what the person answered.
    #[serde(deserialize_with = "readable")]
    pub alerts: BTreeMap<String, bool>,
    /// Only widget IDs. An uncertain DELETE must not silently enable a feed on restart.
    #[serde(default, deserialize_with = "readable", skip_serializing_if = "Vec::is_empty")]
    pub revoking: Vec<String>,
    #[serde(skip_serializing_if = "WidgetMemory::is_empty")]
    pub memory: WidgetMemory,
}

/// Device memory in write order, oldest first. It belongs to the account, not the open tabs.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
#[serde(transparent)]
pub struct WidgetMemory(Vec<Entry>);

impl<'de> Deserialize<'de> for WidgetMemory {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        let mut memory = Self::default();
        for entry in each_readable(from)? {
            memory.write(entry);
        }
        Ok(memory)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
struct Entry {
    id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    live_hash: Option<String>,
    /// All the topics that could have contributed to this value. Never infer them from a new page.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    topics: Vec<String>,
    // Keep JSON as text so its nesting depth cannot make the preferences unreadable.
    json: String,
}

impl WidgetMemory {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn get(&self, id: &str, live_hash: Option<&str>) -> serde_json::Value {
        self.0.iter().rev()
            .find(|entry| entry.id == id && entry.live_hash.as_deref() == live_hash)
            .and_then(|entry| serde_json::from_str(&entry.json).ok())
            .unwrap_or_default()
    }

    /// Null clears the value, but still counts as a write in the web app's list.
    pub fn set(&mut self, id: &str, live_hash: Option<&str>, value: serde_json::Value) -> bool {
        self.write(Entry { id: id.into(), live_hash: live_hash.map(str::to_owned), topics: Vec::new(), json: value.to_string() })
    }

    pub fn set_live(&mut self, id: &str, hash: &str, topics: &[String], value: serde_json::Value) -> bool {
        !topics.is_empty() && self.write(Entry {
            id: id.into(), live_hash: Some(hash.into()), topics: topics.to_vec(), json: value.to_string(),
        })
    }

    pub fn live_topics(&self, id: &str, hash: &str) -> Option<&[String]> {
        self.0.iter().find(|e| e.id == id && e.live_hash.as_deref() == Some(hash) && !e.topics.is_empty() && e.json != "null")
            .map(|entry| entry.topics.as_slice())
    }

    pub fn clear_live(&mut self, id: &str) -> bool {
        let before = self.0.len();
        self.0.retain(|entry| entry.id != id || entry.live_hash.is_none());
        self.0.len() != before
    }

    fn write(&mut self, entry: Entry) -> bool {
        if !is_widget_id(&entry.id)
            || entry.live_hash.as_ref().is_some_and(|hash| hash.is_empty() || hash.len() > 256)
            || entry.topics.len() > 4
            || entry.topics.iter().any(|t| !matches!(t.as_str(), "agents" | "jobs" | "usage" | "events"))
            || entry.json.encode_utf16().count() > MAX_WIDGET_MEMORY
            || serde_json::from_str::<serde_json::Value>(&entry.json).is_err()
        {
            return false;
        }
        self.0.retain(|old| old.id != entry.id || old.live_hash != entry.live_hash);
        self.0.push(entry);
        if self.0.len() > MAX_MEMORIES {
            self.0.remove(0);
        }
        true
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct KeptDock {
    pub size: Option<f32>,
    pub active: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct KeptWidget {
    pub id: String,
    /// `None` follows the newest version.
    #[serde(default)]
    pub version: Option<u64>,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub place: String,
    #[serde(default)]
    pub back: String,
    #[serde(default)]
    pub folded: bool,
    #[serde(default, deserialize_with = "readable", skip_serializing_if = "Option::is_none")]
    pub float: Option<KeptFloat>,
    #[serde(default, deserialize_with = "readable", skip_serializing_if = "Option::is_none")]
    pub window: Option<KeptWindow>,
    /// Older releases kept ordinary memory only while the widget was open.
    #[serde(default, deserialize_with = "readable", skip_serializing_if = "Option::is_none")]
    pub memory: Option<String>,
}

/// The distance to the nearest 2 edges of the app.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct KeptFloat {
    /// `left` or `right`.
    pub x: String,
    pub dx: f32,
    /// `top` or `bottom`.
    pub y: String,
    pub dy: f32,
    pub w: f32,
    pub h: f32,
}

/// The own window, in points of the desktop.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct KeptWindow {
    /// `None`: it never had a window.
    #[serde(default)]
    pub at: Option<(f64, f64)>,
    pub w: f32,
    pub h: f32,
    #[serde(default = "yes")]
    pub top: bool,
}

const fn yes() -> bool {
    true
}

impl KeptWidgets {
    pub fn is_empty(&self) -> bool {
        self.widgets.is_empty() && self.docks.is_empty() && self.alerts.is_empty() && self.revoking.is_empty() && self.memory.is_empty()
    }

    /// Import old tab values before the separate list, so a newer write (even null) wins.
    pub fn migrate_memory(&mut self) {
        if self.widgets.iter().all(|widget| widget.memory.is_none()) {
            return;
        }
        let saved = std::mem::take(&mut self.memory);
        for widget in &mut self.widgets {
            if let Some(json) = widget.memory.take() {
                self.memory.write(Entry { id: widget.id.clone(), live_hash: None, topics: Vec::new(), json });
            }
        }
        for entry in saved.0 {
            self.memory.write(entry);
        }
    }

    /// Takes out what cannot be right: unknown ids, a widget 2 times, sizes that are no numbers, too much of all.
    pub(crate) fn trim(&mut self) {
        let mut seen = HashSet::new();
        self.widgets.retain(|w| is_widget_id(&w.id) && seen.insert(w.id.clone()));
        let excess = self.widgets.len().saturating_sub(MAX_KEPT_WIDGETS);
        self.widgets.drain(..excess);
        self.migrate_memory();
        for widget in &mut self.widgets {
            widget.name = widget.name.chars().take(200).collect();
            widget.float.take_if(|f| ![f.dx, f.dy, f.w, f.h].iter().all(|n| n.is_finite()));
            widget.window.take_if(|w| {
                !(w.w.is_finite() && w.h.is_finite() && w.at.is_none_or(|(x, y)| x.is_finite() && y.is_finite()))
            });
        }
        self.docks.retain(|_, dock| {
            dock.size.take_if(|size| !size.is_finite());
            dock.size.is_some() || dock.active.is_some()
        });
        self.revoking.retain(|id| is_widget_id(id));
        self.revoking.sort();
        self.revoking.dedup();
        self.alerts.retain(|id, _| is_widget_id(id));
        while self.alerts.len() > MAX_ALERT_ANSWERS {
            self.alerts.pop_first();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{LocalPrefs, ScopedPrefs};
    use serde_json::json;

    #[test]
    fn a_broken_layout_costs_only_the_broken_part() {
        let mut scope: ScopedPrefs = serde_json::from_value(json!({
            "origin": "http://127.0.0.1:1", "person": "p", "workspace": "work",
            "widgets": {
                "widgets": [
                    {"id": "thg_a", "place": "float", "float": {"x": "right", "dx": "far"}},
                    {"id": 4},
                    "text",
                    {"id": "../x", "place": "left"},
                    {"id": "thg_a", "place": "left"},
                    {"id": "thg_b", "place": "window", "window": {"w": 300.0, "h": 200.0}, "memory": "x".repeat(70_000)},
                ],
                "docks": 7,
                "alerts": {"thg_a": true, "a b": true}
            }
        }))
        .expect("the other settings stay");
        scope.widgets.trim();
        let kept = &scope.widgets;
        assert_eq!(scope.workspace.as_deref(), Some("work"));
        assert_eq!(kept.widgets.iter().map(|w| w.id.as_str()).collect::<Vec<_>>(), ["thg_a", "thg_b"]);
        assert_eq!(kept.widgets[0].float, None);
        assert!(kept.widgets[1].window.as_ref().is_some_and(|w| w.top) && kept.widgets[1].memory.is_none());
        assert_eq!((kept.docks.len(), kept.alerts.len()), (0, 1));
        let odd: ScopedPrefs = serde_json::from_value(json!({"origin": "o", "person": "p", "widgets": [1]})).expect("reads");
        assert!(odd.widgets.is_empty());
    }

    #[test]
    fn live_memory_keeps_its_permission_scope_across_a_restart() {
        let mut memory = WidgetMemory::default();
        let topics = ["agents".to_owned(), "usage".to_owned()];
        assert!(memory.set("a", None, json!(1)));
        assert!(memory.set_live("a", "1:hash", &topics, json!(2)));
        assert!(memory.set_live("b", "1:hash", &topics, json!(3)));
        assert!(!memory.set_live("a", "1:hash", &[], json!(4)));
        let mut saved: WidgetMemory = serde_json::from_value(json!(memory)).unwrap();
        assert_eq!(saved.live_topics("a", "1:hash"), Some(topics.as_slice()));
        assert_eq!(saved.live_topics("a", "2:hash"), None);
        assert_eq!(saved.live_topics("a", "1:other"), None);
        assert!(saved.clear_live("a"));
        assert!(saved.get("a", Some("1:hash")).is_null());
        assert_eq!(saved.get("a", None), 1);
        assert_eq!(saved.get("b", Some("1:hash")), 3);
    }

    #[test]
    fn memory_survives_closed_tabs_and_never_crosses_live_versions() {
        let mut kept: KeptWidgets = serde_json::from_value(json!({
            "widgets": [
                {"id": "a", "version": 2, "memory": "42"},
                {"id": "b", "memory": "true"},
                {"id": "c", "memory": "invalid"}
            ],
            "memory": [
                {"id": "a", "liveHash": "one", "json": "1"},
                {"id": "a", "liveHash": "two", "json": "2"},
                {"id": "a", "liveHash": 3, "json": "3"},
                {"id": "b", "json": "null"}
            ]
        })).expect("reads");
        kept.trim();
        assert!(kept.widgets.iter().all(|widget| widget.memory.is_none()));
        kept.widgets.clear();
        assert!(!kept.is_empty());
        let again: KeptWidgets = serde_json::from_value(json!(kept)).expect("reads");
        assert_eq!(again.memory.get("a", None), json!(42));
        assert_eq!(again.memory.get("a", Some("one")), json!(1));
        assert_eq!(again.memory.get("a", Some("two")), json!(2));
        assert!(again.memory.get("a", Some("three")).is_null());
        assert!(again.memory.get("b", None).is_null());
        assert_eq!(again.memory.0.len(), 4);
    }

    #[test]
    fn only_writes_refresh_the_last_100_keys() {
        let mut memory = WidgetMemory::default();
        for n in 0..100 {
            assert!(memory.set(&n.to_string(), None, json!(n)));
        }
        assert!(memory.set("0", None, json!(99)));
        assert_eq!(memory.get("1", None), json!(1));
        assert!(!memory.set("1", None, json!("x".repeat(MAX_WIDGET_MEMORY))));
        assert!(memory.set("0", Some("live"), json!(100)));
        assert!(memory.get("1", None).is_null());
        assert_eq!(memory.get("0", None), json!(99));
        assert!(memory.set("0", None, json!(null)));
        assert!(memory.get("0", None).is_null());
        assert_eq!(memory.get("0", Some("live")), json!(100));
    }

    #[test]
    fn a_layout_is_the_same_after_a_save_and_a_load() {
        let folder = std::env::temp_dir().join(format!("pp-widgets-{}", uuid::Uuid::new_v4()));
        let path = folder.join("prefs.json");
        let mut widgets = KeptWidgets {
            widgets: vec![KeptWidget {
                id: "thg_a".into(),
                version: Some(2),
                name: "Desk".into(),
                place: "window".into(),
                back: "bottom".into(),
                folded: false,
                float: Some(KeptFloat { x: "right".into(), dx: 24.0, y: "bottom".into(), dy: 88.0, w: 340.0, h: 420.0 }),
                window: Some(KeptWindow { at: Some((-1200.0, 80.5)), w: 500.0, h: 300.0, top: false }),
                memory: None,
            }],
            docks: BTreeMap::from([("right".into(), KeptDock { size: Some(400.0), active: Some("thg_a".into()) })]),
            alerts: BTreeMap::from([("thg_a".into(), false)]),
            memory: WidgetMemory::default(),
            revoking: Vec::new(),
        };
        assert!(widgets.memory.set("thg_a", None, json!({"bpm": 92})));
        let prefs = LocalPrefs {
            scopes: vec![ScopedPrefs {
                origin: "http://127.0.0.1:1".into(),
                person: "p".into(),
                widgets: widgets.clone(),
                ..ScopedPrefs::default()
            }],
            ..LocalPrefs::default()
        };
        prefs.save_to(&path).expect("saves");
        assert_eq!(LocalPrefs::load_from(&path).scopes[0].widgets, widgets);
        let _ = std::fs::remove_dir_all(folder);
    }
}
