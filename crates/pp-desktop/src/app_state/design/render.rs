//! Non-writing Design snapshots. Each visible surface has one bounded cache slot.
use std::collections::HashMap;
mod live;

use pp_protocol::types::{
    ConversationId, DesignArtifactSummary, DesignCommentTarget, DesignHit, DesignPoint,
    DesignRenderRequest, DesignSnapshot,
};
use rune::{Image, TextEdit};
use serde_json::json;

use super::{DesignCanvasDock, DesignTab, DesktopState};
use crate::worker::BackendCommand;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub(crate) enum DesignSlot {
    Canvas,
    Before,
    After,
    Check,
    Component,
    Variation,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Default)]
pub(crate) enum DesignPick {
    #[default]
    Inspect,
    Comment,
    Text,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct RenderSpec {
    pub room: ConversationId,
    pub slot: DesignSlot,
    pub request: DesignRenderRequest,
    revision: Option<String>,
    accepted: Vec<String>,
    generation: u64,
}

pub(crate) struct DesignFrame {
    pub serial: u64,
    pub image: Image,
    pub snapshot: Box<DesignSnapshot>,
}

struct Entry {
    spec: RenderSpec,
    serial: u64,
    result: Option<Result<DesignFrame, String>>,
}

struct PendingPick {
    serial: u64,
    frame: u64,
    point: DesignPoint,
    action: DesignPick,
}

#[derive(Default)]
pub(crate) struct DesignRender {
    next: u64,
    generation: u64,
    entries: HashMap<DesignSlot, Entry>,
    pending: Option<PendingPick>,
    pub selected: Option<(u64, DesignCommentTarget)>,
    pub action: DesignPick,
    pub component: Option<(String, Option<String>)>,
    pub variation: Option<String>,
    pub present: bool,
    live_gate: crate::worker::LiveGate,
    pub live: Option<live::Session>,
    pub page: TextEdit,
    pub size: HashMap<DesignSlot, [f32; 2]>,
}

impl DesignRender {
    pub fn invalidate_check(&mut self) {
        self.entries.remove(&DesignSlot::Check);
    }

    pub fn refresh(&mut self) {
        self.live = None;
        self.generation = self.generation.wrapping_add(1);
        self.entries.clear();
        self.pending = None;
        self.selected = None;
    }

    pub fn reset(&mut self) {
        self.refresh();
        self.present = false;
        self.component = None;
        self.variation = None;
        self.action = DesignPick::Inspect;
    }

    pub fn frame(&self, spec: &RenderSpec) -> Option<&DesignFrame> {
        self.entries
            .get(&spec.slot)
            .filter(|e| e.spec == *spec)?
            .result
            .as_ref()?
            .as_ref()
            .ok()
    }

    pub fn error(&self, spec: &RenderSpec) -> Option<&str> {
        self.entries
            .get(&spec.slot)
            .filter(|e| e.spec == *spec)?
            .result
            .as_ref()?
            .as_ref()
            .err()
            .map(String::as_str)
    }

    pub fn busy(&self, slot: DesignSlot) -> bool {
        self.entries.get(&slot).is_some_and(|e| e.result.is_none())
    }

    pub fn picking(&self, serial: u64) -> bool {
        self.pending.as_ref().is_some_and(|p| p.frame == serial)
    }

    fn serial(&mut self) -> u64 {
        self.next = self.next.wrapping_add(1);
        self.next
    }
}

impl DesktopState {
    pub fn open_design_present(&mut self) {
        self.design.render.live = None;
        self.design.render.present = true;
        self.design.render.pending = None;
    }

    pub fn close_design_present(&mut self) {
        self.design.render.live = None;
        self.design.render.present = false;
    }

    pub(crate) fn design_artifact_spec(
        &self,
        room: ConversationId,
        art: &DesignArtifactSummary,
        version: u32,
        slot: DesignSlot,
    ) -> RenderSpec {
        let target = self.design_check_target(room, &art.id, version);
        let check = slot == DesignSlot::Check;
        let mut accepted = Vec::new();
        if check && let Some(detail) = self.design.detail_by_key.get(&(room, art.id.clone())) {
            accepted.extend(detail.accepted.keys().cloned());
            accepted.sort_unstable();
        }
        let slide = art.is_deck().then(|| {
            let max = self
                .design
                .deck_slide_count_by_key
                .get(&(room, art.id.clone(), version))
                .copied()
                .unwrap_or(100)
                .max(1);
            self.design.deck_slide.clamp(1, max)
        });
        RenderSpec {
            slot,
            room,
            revision: target.revision,
            accepted,
            generation: self.design.render.generation,
            request: DesignRenderRequest {
                id: Some(art.id.clone()),
                version: Some(version),
                viewport: self.design.effective_viewport_api_str(),
                color_scheme: target.color_scheme,
                mode: target.mode,
                tweaks: if check {
                    None
                } else {
                    self.design.active_tweaks_value(room, &art.id)
                },
                scale: 1.0,
                slide,
                check,
                ..Default::default()
            },
        }
    }

    pub(crate) fn design_component_spec(
        &self,
        room: ConversationId,
        slug: &str,
        state: Option<&str>,
        mode: Option<&str>,
    ) -> RenderSpec {
        let sys = self.design_system_of(room);
        let mut component = json!({"slug": slug});
        if let Some(state) = state {
            component["state"] = json!(state);
        }
        let scheme = mode
            .and_then(|m| sys?.schemes.get(m))
            .map(String::as_str)
            .unwrap_or(if mode == Some("dark") {
                "dark"
            } else {
                "light"
            });
        RenderSpec {
            slot: DesignSlot::Component,
            room,
            revision: sys.map(|s| s.revision.clone()),
            generation: self.design.render.generation,
            accepted: Vec::new(),
            request: DesignRenderRequest {
                component: Some(component),
                viewport: "820x640".into(),
                color_scheme: scheme.into(),
                mode: mode.map(str::to_owned),
                scale: 1.0,
                full_page: true,
                ..Default::default()
            },
        }
    }

    pub fn design_render_available(&self) -> bool {
        !self.app.demo_mode
            && self.app.connection.is_connected()
            && self.app.user.sessions.is_none()
            && self.cmd_tx.as_ref().is_some_and(|tx| !tx.is_closed())
    }

    pub(crate) fn request_design_render(&mut self, spec: RenderSpec) {
        if !self.design_render_available()
            || self.app.active_session != Some(spec.room)
            || spec.generation != self.design.render.generation
            || self
                .design
                .render
                .entries
                .get(&spec.slot)
                .is_some_and(|entry| entry.result.is_none() || entry.spec == spec)
        {
            return;
        }
        let render = &mut self.design.render;
        if spec.slot == DesignSlot::Canvas {
            render.pending = None;
            render.selected = None;
        }
        let serial = render.serial();
        let conv_id = spec.room;
        let request = Box::new(spec.request.clone());
        render.entries.insert(
            spec.slot,
            Entry {
                spec,
                serial,
                result: None,
            },
        );
        self.send_command(BackendCommand::RenderDesign {
            conv_id,
            serial,
            request,
            point: None,
        });
    }

    pub(crate) fn finish_design_render(
        &mut self,
        room: ConversationId,
        serial: u64,
        result: Result<(Image, Box<DesignSnapshot>), String>,
    ) {
        let Some(slot) = self.design.render.entries.iter().find_map(|(slot, e)| {
            (e.serial == serial && e.spec.room == room && e.result.is_none()).then_some(*slot)
        }) else {
            return;
        };
        let render = &mut self.design.render;
        let entry = render.entries.get_mut(&slot).unwrap();
        if self.app.active_session != Some(room) || entry.spec.generation != render.generation {
            render.entries.remove(&slot);
            return;
        }
        let request = &entry.spec.request;
        entry.result = Some(result.and_then(|(image, snapshot)| {
            if !matches_snapshot(request, &snapshot) {
                return Err(
                    "The preview did not match the requested design. Refresh to try again.".into(),
                );
            }
            Ok(DesignFrame {
                serial,
                image,
                snapshot,
            })
        }));
        if slot == DesignSlot::Canvas
            && let Some(Ok(frame)) = &entry.result
            && let Some(n) = frame
                .snapshot
                .deck
                .as_ref()
                .and_then(|d| d["count"].as_u64())
                .filter(|n| (1..=100).contains(n))
            && let (Some(id), Some(version)) = (&request.id, request.version)
        {
            self.design
                .deck_slide_count_by_key
                .insert((room, id.clone(), version), n as u32);
        }
    }

    fn active_canvas_spec(&self) -> Option<RenderSpec> {
        let room = self.app.active_session?;
        if self.design.tab != DesignTab::Canvas
            || self.design.compare.active
            || self.design.render.present
        {
            return None;
        }
        let id = self.design.selected_artifact.as_deref()?;
        let art = self
            .design_artifacts_for(room)
            .into_iter()
            .find(|a| a.id == id)?;
        Some(self.design_artifact_spec(
            room,
            &art,
            self.design.selected_version?,
            DesignSlot::Canvas,
        ))
    }

    pub(crate) fn pick_design_point(&mut self, frame: u64, point: DesignPoint) {
        let Some(spec) = self.active_canvas_spec() else {
            return;
        };
        let action = self.design.render.action;
        if !self.design_render_available()
            || (action != DesignPick::Inspect && !self.design_system_can_edit())
        {
            return;
        }
        let render = &mut self.design.render;
        let Some(current) = render.frame(&spec).filter(|f| f.serial == frame) else {
            return;
        };
        let info = &current.snapshot.frame;
        if !(0.0..info.css_width as f32).contains(&point.x)
            || !(0.0..info.css_height as f32).contains(&point.y)
            || render.pending.is_some()
        {
            return;
        }
        let serial = render.serial();
        render.pending = Some(PendingPick {
            serial,
            frame,
            point,
            action,
        });
        self.send_command(BackendCommand::RenderDesign {
            conv_id: spec.room,
            serial,
            request: Box::new(spec.request),
            point: Some(point),
        });
    }

    pub(crate) fn finish_design_hit(
        &mut self,
        room: ConversationId,
        serial: u64,
        result: Result<Box<DesignHit>, String>,
    ) {
        if self.app.active_session != Some(room)
            || self
                .design
                .render
                .pending
                .as_ref()
                .is_none_or(|p| p.serial != serial)
        {
            return;
        }
        let pick = self.design.render.pending.take().unwrap();
        let Some(spec) = self.active_canvas_spec().filter(|spec| spec.room == room) else {
            return;
        };
        let Some(frame) = self
            .design
            .render
            .frame(&spec)
            .filter(|f| f.serial == pick.frame)
        else {
            return;
        };
        if self.design.render.action != pick.action
            || !self.design_render_available()
            || (pick.action != DesignPick::Inspect && !self.design_system_can_edit())
        {
            return;
        }
        let hit = match result {
            Ok(hit) => hit,
            Err(error) => {
                self.app
                    .push_notice("error", format!("Could not inspect the preview: {error}"));
                return;
            }
        };
        let snapshot = &frame.snapshot;
        if hit.render_key != snapshot.render_key
            || hit.revision != snapshot.revision
            || (hit.point.x - pick.point.x).abs() > 0.06
            || (hit.point.y - pick.point.y).abs() > 0.06
            || (hit.scroll.x - snapshot.scroll.x).abs() > 0.1
            || (hit.scroll.y - snapshot.scroll.y).abs() > 0.1
        {
            self.design.render.refresh();
            self.app.push_notice(
                "warning",
                "The design changed. Pick again on the refreshed preview.",
            );
            return;
        }
        self.apply_design_pick(spec, pick.frame, pick.action, hit.target, hit.text_block);
    }

    fn apply_design_pick(
        &mut self,
        spec: RenderSpec,
        frame: u64,
        action: DesignPick,
        element: Option<DesignCommentTarget>,
        block: Option<DesignCommentTarget>,
    ) {
        let room = spec.room;
        let target = if action == DesignPick::Text {
            block
        } else {
            element
        };
        let Some(target) = target.filter(|t| !t.selector.trim().is_empty()) else {
            self.design.render.selected = None;
            self.app.push_notice(
                "info",
                if action == DesignPick::Text {
                    "No editable text here."
                } else {
                    "No element here."
                },
            );
            return;
        };
        self.design.render.selected = Some((frame, target.clone()));
        if action == DesignPick::Inspect {
            return;
        }
        let key = (
            room,
            spec.request.id.unwrap(),
            spec.request.version.unwrap(),
        );
        let draft = self.design.review_drafts.entry(key).or_default();
        if action == DesignPick::Comment {
            if !draft.comment.text.is_empty() || !draft.comment_selector.text.is_empty() {
                self.app.push_notice(
                    "warning",
                    "Finish your current comment before picking another target.",
                );
            } else {
                draft.comment_selector = TextEdit::new(&target.selector);
                draft.comment_target = Some(target);
            }
            self.design.tab = DesignTab::Comments;
        } else {
            if !draft.selector.text.is_empty()
                || !draft.before.text.is_empty()
                || !draft.after.text.is_empty()
            {
                self.app.push_notice(
                    "warning",
                    "Finish your current text edit before picking another target.",
                );
            } else {
                draft.selector = TextEdit::new(&target.selector);
                draft.before = TextEdit::new(&target.text);
                draft.picked = Some((target.selector, target.pid));
            }
            self.design.canvas_dock = DesignCanvasDock::Edits;
        }
        self.design.render.action = DesignPick::Inspect;
    }
}

fn matches_snapshot(request: &DesignRenderRequest, snapshot: &DesignSnapshot) -> bool {
    if snapshot.render_key.is_empty()
        || (request.check && snapshot.check.is_none())
        || snapshot.frame.css_width == 0
        || snapshot.frame.css_height == 0
    {
        return false;
    }
    if let Some(wanted) = &request.component {
        return snapshot.revision.starts_with("cmp:")
            && snapshot
                .component
                .as_ref()
                .is_some_and(|c| c["slug"] == wanted["slug"] && c["state"] == wanted["state"]);
    }
    snapshot.revision.starts_with("art:")
        && snapshot.artifact.as_ref().is_some_and(|a| {
            a["id"].as_str() == request.id.as_deref()
                && a["version"].as_u64() == request.version.map(u64::from)
        })
        && request.slide.is_none_or(|n| {
            snapshot
                .deck
                .as_ref()
                .is_some_and(|deck| deck["slide"] == n)
        })
}
