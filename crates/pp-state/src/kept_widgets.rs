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
/// All device memory together: the settings file stays small.
const MAX_ALL_MEMORY: usize = 1 << 20;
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

fn each_readable<'de, D: Deserializer<'de>>(from: D) -> Result<Vec<KeptWidget>, D::Error> {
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
    /// The device memory, as JSON.
    #[serde(default, skip_serializing_if = "Option::is_none")]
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
        self.widgets.is_empty() && self.docks.is_empty() && self.alerts.is_empty()
    }

    /// Takes out what cannot be right: unknown ids, a widget 2 times, sizes that are no numbers, too much of all.
    pub(crate) fn trim(&mut self) {
        let mut seen = HashSet::new();
        self.widgets.retain(|w| is_widget_id(&w.id) && seen.insert(w.id.clone()));
        let excess = self.widgets.len().saturating_sub(MAX_KEPT_WIDGETS);
        self.widgets.drain(..excess);
        let mut room = MAX_ALL_MEMORY;
        // The last widgets were used last: they keep their memory first.
        for widget in self.widgets.iter_mut().rev() {
            widget.name = widget.name.chars().take(200).collect();
            widget.float.take_if(|f| ![f.dx, f.dy, f.w, f.h].iter().all(|n| n.is_finite()));
            widget.window.take_if(|w| {
                !(w.w.is_finite() && w.h.is_finite() && w.at.is_none_or(|(x, y)| x.is_finite() && y.is_finite()))
            });
            widget.memory.take_if(|m| m.len() > MAX_WIDGET_MEMORY.min(room));
            room -= widget.memory.as_ref().map_or(0, String::len);
        }
        self.docks.retain(|_, dock| {
            dock.size.take_if(|size| !size.is_finite());
            dock.size.is_some() || dock.active.is_some()
        });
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
    fn a_layout_is_the_same_after_a_save_and_a_load() {
        let folder = std::env::temp_dir().join(format!("pp-widgets-{}", uuid::Uuid::new_v4()));
        let path = folder.join("prefs.json");
        let widgets = KeptWidgets {
            widgets: vec![KeptWidget {
                id: "thg_a".into(),
                version: Some(2),
                name: "Desk".into(),
                place: "window".into(),
                back: "bottom".into(),
                folded: false,
                float: Some(KeptFloat { x: "right".into(), dx: 24.0, y: "bottom".into(), dy: 88.0, w: 340.0, h: 420.0 }),
                window: Some(KeptWindow { at: Some((-1200.0, 80.5)), w: 500.0, h: 300.0, top: false }),
                memory: Some("{\"bpm\":92}".into()),
            }],
            docks: BTreeMap::from([("right".into(), KeptDock { size: Some(400.0), active: Some("thg_a".into()) })]),
            alerts: BTreeMap::from([("thg_a".into(), false)]),
        };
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
