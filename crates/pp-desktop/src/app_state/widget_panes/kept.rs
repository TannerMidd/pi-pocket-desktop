//! The places survive a quit: what the settings file keeps of the widgets, and how they come back.
//!
//! Nothing here takes the focus. A page that comes back cannot start a sound: it needs a click first.

use super::places::{Anchor, DOCKS, FLOAT, FLOAT_MIN, dock_index};
use super::rest::AWAKE;
use super::{Call, Pane, Place};
use crate::app_state::DesktopState;
use pp_protocol::client::widgets::Request;
use pp_state::{KeptDock, KeptFloat, KeptWidget, KeptWidgets, KeptWindow, MAX_KEPT_WIDGETS, WidgetMemory, is_widget_id};
use serde_json::Value;
use std::hash::{DefaultHasher, Hash, Hasher};

/// A move of the mouse is many changes: the app saves when it was quiet for this time.
const QUIET: f64 = 1.0;

/// Count writes so each frame can check for changes without hashing all the JSON.
#[derive(Debug, Default)]
pub(crate) struct Memory {
    entries: WidgetMemory,
    revision: u64,
}

impl Memory {
    pub(super) fn get(&self, id: &str, live_hash: Option<&str>) -> Value {
        self.entries.get(id, live_hash)
    }

    pub(super) fn live_topics(&self, id: &str, hash: &str) -> Option<&[String]> {
        self.entries.live_topics(id, hash)
    }

    pub(super) fn set_live(&mut self, id: &str, hash: &str, topics: &[String], value: Value) {
        if self.entries.set_live(id, hash, topics, value) {
            self.revision += 1;
        }
    }

    pub(super) fn clear_live(&mut self, id: &str) {
        if self.entries.clear_live(id) {
            self.revision += 1;
        }
    }

    pub(super) fn set(&mut self, id: &str, live_hash: Option<&str>, value: Value) {
        if self.entries.set(id, live_hash, value) {
            self.revision += 1;
        }
    }
}

/// When the places changed, and which ones are saved.
#[derive(Debug, Default)]
pub(crate) struct Saved {
    /// The fingerprint that the settings follow.
    pub mark: u64,
    newest: u64,
    since: f64,
}

impl Place {
    fn from_key(key: &str) -> Option<Self> {
        [Self::Left, Self::Right, Self::Bottom, Self::Sidebar, Self::Float, Self::Window].into_iter().find(|p| p.key() == key)
    }
}

fn kept_float(at: Anchor) -> KeptFloat {
    KeptFloat {
        x: if at.from_right { "right" } else { "left" }.into(),
        dx: at.dx,
        y: if at.from_bottom { "bottom" } else { "top" }.into(),
        dy: at.dy,
        w: at.w,
        h: at.h,
    }
}

fn float_from(kept: &KeptFloat) -> Anchor {
    Anchor {
        from_right: kept.x == "right",
        dx: kept.dx,
        from_bottom: kept.y == "bottom",
        dy: kept.dy,
        w: kept.w,
        h: kept.h,
    }
}

/// The size of an own window: not below the smallest one, and not above the largest screen there is now.
pub(super) fn window_size((w, h): (f32, f32), screens: &[(f32, f32)]) -> (f32, f32) {
    let most = screens.iter().fold((0.0_f32, 0.0_f32), |most, s| (most.0.max(s.0), most.1.max(s.1)));
    let most = if screens.is_empty() { (f32::MAX, f32::MAX) } else { most };
    (w.min(most.0).max(FLOAT_MIN.0), h.min(most.1).max(FLOAT_MIN.1))
}

impl DesktopState {
    /// What the settings keep of the widgets for the person on the screen.
    pub(crate) fn kept_widgets(&self) -> KeptWidgets {
        let widgets = self
            .panes
            .list
            .iter()
            .map(|p| KeptWidget {
                id: p.id.clone(),
                version: p.pinned,
                name: p.name.clone(),
                place: p.place.key().into(),
                back: p.back.key().into(),
                folded: p.over.unwrap_or(p.folded),
                float: p.float.map(kept_float),
                window: Some(KeptWindow { at: p.window_at, w: p.window_size.0, h: p.window_size.1, top: p.top }),
                memory: None,
            })
            .collect();
        let docks = DOCKS
            .into_iter()
            .zip(self.panes.sizes)
            .zip(&self.panes.active)
            .filter(|((_, size), active)| size.is_some() || active.is_some())
            .map(|((dock, size), active)| (dock.key().to_owned(), KeptDock { size, active: active.clone() }))
            .collect();
        let revoking = self.panes.revocations.ids(&self.current_person_scope());
        KeptWidgets { widgets, docks, alerts: self.panes.alerts.clone(), memory: self.panes.memory.entries.clone(), revoking }
    }

    /// After a sign-in: each widget goes back to its place. Those in view start their pages, and the others too
    /// while there is room for them.
    pub(crate) fn restore_widgets(&mut self, mut kept: KeptWidgets) {
        kept.migrate_memory();
        self.panes.memory = Memory { entries: kept.memory, revision: 0 };
        self.panes.alerts = kept.alerts;
        let scope = self.current_person_scope();
        for id in kept.revoking {
            self.panes.memory.clear_live(&id);
            self.panes.revocations.restore(&scope, id);
        }
        for (name, dock) in kept.docks {
            if let Some(at) = Place::from_key(&name).and_then(dock_index) {
                if let Some(size) = self.panes.sizes.get_mut(at) {
                    *size = dock.size;
                }
                if let Some(active) = self.panes.active.get_mut(at) {
                    *active = dock.active;
                }
            }
        }
        let now = self.now_secs;
        for old in kept.widgets {
            if self.panes.list.len() >= MAX_KEPT_WIDGETS || !is_widget_id(&old.id) || self.pane_mut(&old.id).is_some() {
                continue;
            }
            let mut pane = Pane::new(old.id, old.version, now);
            if !old.name.is_empty() {
                pane.name = old.name;
            }
            pane.place = Place::from_key(&old.place).unwrap_or(Place::Right);
            pane.back = Place::from_key(&old.back).filter(|p| *p != Place::Window).unwrap_or(Place::Right);
            // An own window is never folded.
            pane.folded = old.folded && pane.place != Place::Window;
            pane.float = old.float.as_ref().map(float_from);
            if let Some(window) = old.window {
                pane.window_size = (window.w, window.h);
                pane.window_at = window.at;
                pane.top = window.top;
            }
            self.panes.list.push(pane);
        }
        let shows = |st: &Self, p: &Pane| match p.place {
            Place::Window => true,
            _ if p.folded => false,
            Place::Float => true,
            dock => st.active_pane(dock) == Some(&p.id),
        };
        let in_view: Vec<bool> = self.panes.list.iter().map(|p| shows(self, p)).collect();
        let mut room = AWAKE.saturating_sub(in_view.iter().filter(|v| **v).count());
        let mut start = Vec::new();
        for (pane, in_view) in self.panes.list.iter_mut().zip(in_view).rev() {
            pane.asleep = !in_view && room == 0;
            if !pane.asleep {
                room -= usize::from(!in_view);
                start.push((pane.id.clone(), pane.pinned));
            }
        }
        for (id, version) in start.into_iter().rev() {
            self.pane_call(&id, Call::Frame, Request::Frame { id: id.clone(), version });
        }
        self.panes.saved.mark = self.places_mark();
    }

    /// Sign-out: nothing of the widgets stays on this computer.
    pub(crate) fn forget_widgets(&mut self) {
        self.close_all_panes();
        *self.widget_index = Default::default();
        self.panes.alerts.clear();
    }

    /// A number for all that the settings keep of the widgets.
    fn places_mark(&self) -> u64 {
        if self.panes.list.is_empty() && self.panes.sizes == super::Sizes::default()
            && self.panes.alerts.is_empty() && self.panes.memory.entries.is_empty()
        {
            return 0;
        }
        let mut h = DefaultHasher::new();
        self.panes.memory.revision.hash(&mut h);
        for p in &self.panes.list {
            (&p.id, p.pinned, &p.name, p.place.key(), p.back.key(), p.over.unwrap_or(p.folded), p.top).hash(&mut h);
            p.float.map(|f| (f.from_right, f.from_bottom, [f.dx, f.dy, f.w, f.h].map(f32::to_bits))).hash(&mut h);
            (p.window_size.0.to_bits(), p.window_size.1.to_bits()).hash(&mut h);
            p.window_at.map(|(x, y)| (x.to_bits(), y.to_bits())).hash(&mut h);
        }
        (self.panes.sizes.map(|s| s.map(f32::to_bits)), &self.panes.active, &self.panes.alerts).hash(&mut h);
        h.finish()
    }

    /// Notes a change of the places when the person is done with it. Gives the time to look again.
    pub(super) fn follow_places(&mut self, now: f64) -> Option<f64> {
        let newest = self.places_mark();
        let saved = &mut self.panes.saved;
        if newest == saved.mark {
            saved.newest = newest;
            return None;
        }
        if newest != saved.newest {
            saved.newest = newest;
            saved.since = now;
        }
        if now - saved.since >= QUIET {
            saved.mark = newest;
            return None;
        }
        Some(saved.since + QUIET)
    }

    /// The screens there are now, in points.
    pub(super) fn screens() -> Vec<(f32, f32)> {
        rune::displays()
            .iter()
            .filter(|d| d.scale > 0.0)
            .map(|d| ((f64::from(d.size.0) / d.scale) as f32, (f64::from(d.size.1) / d.scale) as f32))
            .collect()
    }

    /// The window that a widget starts with. It has the usual size when nothing better is known.
    pub(super) const FIRST_WINDOW: (f32, f32) = FLOAT;
}
