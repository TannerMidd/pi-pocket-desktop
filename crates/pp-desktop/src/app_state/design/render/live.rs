use super::{
    DesignFrame, DesignPick, DesignSlot, DesignTab, DesktopState, RenderSpec, matches_snapshot,
};
use crate::worker::{BackendCommand, DesignLiveUpdate, LiveCommand};
use pp_protocol::types::{ConversationId, DesignPoint};
use serde_json::{Value, json};
use tokio::sync::{mpsc, watch};

enum Change {
    Slide(u32),
    Tweaks(Option<Value>),
}

pub(crate) struct Session {
    pub serial: u64,
    spec: RenderSpec,
    pub present: bool,
    pub frame: Option<DesignFrame>,
    pub inspect: Option<DesignPick>,
    pub follow_up: Option<String>,
    pub saved: bool,
    pub highlighted: bool,
    seq: Option<u64>,
    _owner: watch::Sender<()>,
    input: Option<mpsc::Sender<LiveCommand>>,
    pending: Option<(u64, DesignPick)>,
    syncing: Option<(u64, Change)>,
}

impl Session {
    pub fn matches(&self, spec: &RenderSpec, present: bool) -> bool {
        let request = &self.spec.request;
        let next = &spec.request;
        self.present == present
            && self.spec.room == spec.room
            && self.spec.revision == spec.revision
            && self.spec.generation == spec.generation
            && request.id == next.id
            && request.version == next.version
            && request.viewport == next.viewport
            && request.mode == next.mode
            && request.color_scheme == next.color_scheme
    }
    pub fn needs_sync(&self, spec: &RenderSpec) -> bool {
        self.input.is_some()
            && self.syncing.is_none()
            && (self.spec.request.slide != spec.request.slide
                || (!self.present && self.spec.request.tweaks != spec.request.tweaks))
    }
}

impl DesktopState {
    fn live_spec(&self) -> Option<RenderSpec> {
        if !self.design_render_available()
            || !self.design_system_can_edit()
            || self.design.tab != DesignTab::Canvas
            || self.design.compare.active
        {
            return None;
        }
        let room = self.app.active_session?;
        let id = self.design.selected_artifact.as_deref()?;
        let art = self
            .design_artifacts_for(room)
            .into_iter()
            .find(|a| a.id == id)?;
        if self.design.render.present && !art.is_deck() {
            return None;
        }
        Some(self.design_artifact_spec(
            room,
            &art,
            self.design.selected_version?,
            DesignSlot::Canvas,
        ))
    }

    pub fn start_design_live(&mut self) {
        let Some(spec) = self.live_spec() else {
            return;
        };
        if self.design.render.live.is_some() {
            return;
        }
        let present = self.design.render.present;
        let serial = self.design.render.serial();
        let request = Box::new(spec.request.clone());
        let conv_id = spec.room;
        self.design.render.page.clear();
        self.design.render.pending = None;
        self.design.render.selected = None;
        let (owner, lease) = self.design.render.live_gate.lease();
        self.design.render.live = Some(Session {
            _owner: owner,
            syncing: None,
            serial,
            spec,
            present,
            frame: None,
            inspect: None,
            follow_up: None,
            saved: false,
            highlighted: false,
            seq: None,
            input: None,
            pending: None,
        });
        self.send_command(BackendCommand::StartDesignLive {
            conv_id,
            serial,
            request,
            present,
            lease,
        });
    }

    pub fn stop_design_live(&mut self, serial: u64) {
        if self
            .design
            .render
            .live
            .as_ref()
            .is_some_and(|l| l.serial == serial)
        {
            self.design.render.live = None;
            self.design.render.selected = None;
        }
    }

    fn current_live(&self, serial: u64) -> bool {
        self.design.render.live.as_ref().is_some_and(|l| {
            l.serial == serial
                && self
                    .live_spec()
                    .is_some_and(|s| l.matches(&s, self.design.render.present))
        })
    }

    pub(crate) fn finish_design_live(
        &mut self,
        room: ConversationId,
        serial: u64,
        update: DesignLiveUpdate,
    ) {
        if !self.current_live(serial) || self.app.active_session != Some(room) {
            self.stop_design_live(serial);
            return;
        }
        let session = self.design.render.live.as_mut().unwrap();
        match update {
            DesignLiveUpdate::Closed(reason) => {
                self.stop_design_live(serial);
                if let Some(reason) = reason {
                    self.app
                        .push_notice("warning", format!("Live preview stopped: {reason}"));
                }
            }
            DesignLiveUpdate::Error(reason) => {
                self.app.push_notice("warning", reason);
            }
            DesignLiveUpdate::Rejected { request_id, reason } => {
                session.pending.take_if(|(id, _)| *id == request_id);
                if let Some((_, change)) = session.syncing.take_if(|(id, _)| *id == request_id) {
                    let old = session.spec.request.clone();
                    // Never undo an edit that was made while this request was in flight.
                    match change {
                        Change::Slide(index) if self.design.deck_slide == index => {
                            self.design.deck_slide = old.slide.unwrap_or(1);
                        }
                        Change::Tweaks(wanted)
                            if self
                                .design
                                .active_tweaks_value(room, old.id.as_deref().unwrap())
                                == wanted =>
                        {
                            let key = (room, old.id.unwrap());
                            self.design
                                .tweaks_text_edits
                                .retain(|(r, id, _), _| (*r, id) != (room, &key.1));
                            self.design.tweaks_draft_by_key.insert(
                                key,
                                old.tweaks
                                    .and_then(|v| v.as_object().cloned())
                                    .unwrap_or_default(),
                            );
                        }
                        _ => {}
                    }
                    self.sync_design_live(serial);
                }
                self.app.push_notice("warning", reason);
            }
            DesignLiveUpdate::StateSaved => session.saved = true,
            DesignLiveUpdate::FollowUp(text) => {
                if !session.present {
                    session.follow_up = Some(text);
                }
            }
            DesignLiveUpdate::Frame {
                request_id,
                seq,
                input,
                image,
                snapshot,
                result,
                action,
            } => {
                if session.seq.is_some_and(|old| seq <= old) {
                    return;
                }
                if session.seq.is_none() {
                    if !matches_snapshot(&session.spec.request, &snapshot) || input.is_none() {
                        self.stop_design_live(serial);
                        return;
                    }
                    session.input = input;
                } else if input.is_some() {
                    return;
                }
                session.seq = Some(seq);
                let synced = session.syncing.take_if(|(id, _)| *id == request_id);
                if let Some((_, change)) = synced {
                    match change {
                        Change::Slide(index) => session.spec.request.slide = Some(index),
                        Change::Tweaks(values) => session.spec.request.tweaks = values,
                    }
                }
                if let Some(deck) = snapshot.deck.as_ref()
                    && let Some(total) = deck["count"].as_u64().filter(|n| (1..=100).contains(n))
                {
                    let req = &session.spec.request;
                    self.design.deck_slide_count_by_key.insert(
                        (room, req.id.clone().unwrap(), req.version.unwrap()),
                        total as u32,
                    );
                }
                session.frame = Some(DesignFrame {
                    serial,
                    image,
                    snapshot,
                });
                if action == "highlight" {
                    session.highlighted = result["count"].as_u64().unwrap_or(0) > 0;
                }
                if action == "pick"
                    && let Some((_, kind)) = session.pending.take_if(|(id, _)| *id == request_id)
                    && session.inspect == Some(kind)
                {
                    let spec = session.spec.clone();
                    let target = serde_json::from_value(result["target"].clone()).ok();
                    let block = serde_json::from_value(result["textBlock"].clone()).ok();
                    self.apply_design_pick(spec, serial, kind, target, block);
                } else if matches!(action.as_str(), "slide" | "tweak-set") {
                    self.sync_design_live(serial);
                }
            }
        }
    }

    pub fn design_live_command(&mut self, serial: u64, command: Value) -> bool {
        self.queue_live(serial, command).is_some()
    }

    fn queue_live(&mut self, serial: u64, command: Value) -> Option<u64> {
        let request_id = self.design.render.serial();
        if !self.current_live(serial) {
            return None;
        }
        let session = self.design.render.live.as_ref().unwrap();
        if session.present
            && !matches!(
                command["type"].as_str(),
                Some("input" | "slide" | "goto" | "highlight")
            )
        {
            return None;
        }
        let input = session.input.as_ref()?;
        let transient = command["event"]["kind"] == "move" || command.get("hoverPoint").is_some();
        if transient && input.capacity() < 30 {
            return None;
        }
        if input.try_send((request_id, command)).is_err() {
            self.stop_design_live(serial);
            self.app.push_notice(
                "warning",
                "Live preview stopped. Its input queue was unavailable.",
            );
            return None;
        }
        Some(request_id)
    }

    pub fn sync_design_live(&mut self, serial: u64) {
        let Some(next) = self.live_spec() else {
            return;
        };
        let Some(session) = self
            .design
            .render
            .live
            .as_ref()
            .filter(|l| l.serial == serial && l.needs_sync(&next))
        else {
            return;
        };
        let old = session.spec.request.clone();
        let req = &next.request;
        let (change, command) = if let Some(index) = req.slide.filter(|s| old.slide != Some(*s)) {
            (Change::Slide(index), json!({"type":"slide","index":index}))
        } else {
            let mut values = req
                .tweaks
                .as_ref()
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            if let Some(map) = old.tweaks.as_ref().and_then(Value::as_object) {
                for key in map.keys() {
                    values.entry(key.clone()).or_insert(Value::Null);
                }
            }
            (
                Change::Tweaks(req.tweaks.clone()),
                json!({"type":"tweak-set","values":values}),
            )
        };
        if let Some(request_id) = self.queue_live(serial, command) {
            self.design.render.live.as_mut().unwrap().syncing = Some((request_id, change));
        }
    }

    pub(crate) fn design_live_mode(&mut self, serial: u64, inspect: Option<DesignPick>) {
        if !self.design_live_command(
            serial,
            json!({"type":"inspect","enabled":inspect.is_some()}),
        ) {
            return;
        }
        let session = self.design.render.live.as_mut().unwrap();
        let before = session.inspect;
        session.inspect = inspect;
        session.pending = None;
        self.design.render.selected = None;
        if (before == Some(DesignPick::Text)) != (inspect == Some(DesignPick::Text)) {
            self.design_live_command(
                serial,
                json!({"type":"edit-text","enabled":inspect==Some(DesignPick::Text)}),
            );
        }
    }

    pub fn design_live_hover(&mut self, serial: u64, point: DesignPoint) {
        self.design_live_command(
            serial,
            json!({"type":"inspect","enabled":true,"hoverPoint":point}),
        );
    }

    pub fn design_live_input(&mut self, serial: u64, event: Value) {
        if self
            .design
            .render
            .live
            .as_ref()
            .is_some_and(|s| s.inspect.is_none())
        {
            self.design_live_command(serial, json!({"type":"input","event":event}));
        }
    }

    pub fn design_live_pick(&mut self, serial: u64, point: DesignPoint) {
        let Some(session) = self.design.render.live.as_ref() else {
            return;
        };
        let Some(action) = session.inspect else {
            return;
        };
        if session.pending.is_none()
            && let Some(request_id) = self.queue_live(serial, json!({"type":"pick","point":point}))
        {
            self.design.render.live.as_mut().unwrap().pending = Some((request_id, action));
        }
    }

    pub fn preview_design_text(&mut self, serial: u64) {
        let Some(spec) = self.live_spec() else {
            return;
        };
        let key = (
            spec.room,
            spec.request.id.unwrap(),
            spec.request.version.unwrap(),
        );
        let Some(draft) = self.design.review_drafts.get(&key) else {
            return;
        };
        let selector = draft.selector.text.trim();
        if selector.is_empty() || draft.after.text.chars().count() > 2000 {
            self.app.push_notice(
                "warning",
                "Choose text and enter a replacement of up to 2,000 characters.",
            );
            return;
        }
        let mut command = json!({"type":"edit-text","selector":selector,"text":draft.after.text});
        if let Some((picked, Some(pid))) = &draft.picked
            && picked == selector
        {
            command["pid"] = json!(pid);
        }
        self.design_live_command(serial, command);
    }
}
