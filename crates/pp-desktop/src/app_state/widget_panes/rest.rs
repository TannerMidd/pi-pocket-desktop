//! Sleep: at most 10 pages run. A page that sleeps is closed, and its next page starts with what it left.
//!
//! The rules are those of `restPages` in `web/widget-layer.js` of the server. A page says what it leaves
//! (`leave`, `left`), and its next one takes it (`arrive`). A wake writes nothing: the page gets the newest shared
//! data first, and a text whose data changed in the meantime waits beside it for the person.

use super::{Call, Pane};
use crate::app_state::DesktopState;
use pp_protocol::client::widgets::Request;
use serde_json::{Value, json};

/// How many pages run. Above it, the hidden ones that nobody looked at for the longest time sleep.
pub(crate) const AWAKE: usize = 10;
/// After this time the app asks a page again that had to stay awake. A page is quiet after the same time with no sound.
pub(super) const TRY_AGAIN: f64 = 60.0;
/// A page that does not say in this time what it leaves cannot say it.
const ANSWER: f64 = 1.0;
/// A page that says more after `left` was not done.
const SETTLE: f64 = 0.25;
/// A page of an older server does not say when it has drawn.
pub(super) const DRAWN: f64 = 0.7;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Why {
    Sleep,
    /// A newer version is there.
    Version,
    /// The person asked for a new start.
    Reload,
}

/// A page that must go says first what nothing saved.
pub(crate) struct Leaving {
    pub why: Why,
    at: f64,
    left: Option<Left>,
}

struct Left {
    at: f64,
    carry: Value,
    /// It has a password, a file, or something that the page holds.
    held: bool,
    /// A part cannot go along.
    lost: bool,
}

fn text(value: &Value, most: usize) -> bool {
    // The page counts as JavaScript does.
    value.as_str().is_some_and(|t| t.len() <= most || t.encode_utf16().count() <= most)
}

fn draft(raw: &Value) -> Option<Value> {
    let value = &raw["value"];
    let kind = raw["kind"].as_str()?;
    let fits = match kind {
        "mark" => value.is_boolean(),
        "html" => text(value, 200_000),
        "text" | "pick" => text(value, 20_000),
        _ => false,
    };
    let base = raw["base"].as_u64()?;
    if !fits || !text(&raw["way"], 2000) || !text(&raw["words"], 200_000) {
        return None;
    }
    let mut out = json!({"way": raw["way"], "kind": kind, "value": value, "words": raw["words"], "base": base});
    if let Some(here) = raw.get("here") {
        out["here"] = json!(here == true);
    }
    Some(out)
}

/// The texts that nothing saved, made again from the fields that they may have.
pub(super) fn read_drafts(raw: &Value) -> Value {
    let clean = |key: &str, most: usize| -> Vec<Value> {
        raw[key].as_array().into_iter().flatten().filter_map(draft).take(most).collect()
    };
    json!({"drafts": clean("drafts", 100), "aside": clean("aside", 20)})
}

fn count(value: &Value, key: &str) -> usize {
    value[key].as_array().map_or(0, Vec::len)
}

/// What a page takes that starts with only the texts.
fn carry_of(drafts: &Value) -> Value {
    json!({
        "drafts": drafts["drafts"], "aside": drafts["aside"], "revision": -1, "scrolled": [], "tabs": [],
        "focus": null, "caret": null, "x": 0, "y": 0, "held": false, "lost": false,
    })
}

/// What a page left, made again from the fields that it may have. `None`: this is not an answer.
fn read_left(raw: &Value, at: f64) -> Option<Left> {
    if !["drafts", "aside", "scrolled", "tabs"].iter().all(|key| raw[*key].is_array()) {
        return None;
    }
    let mut carry = read_drafts(raw);
    // A text that the app cannot read is a text that would go.
    let short = ["drafts", "aside"].iter().any(|key| count(&carry, key) != count(raw, key));
    let list = |key: &str| raw[key].as_array().into_iter().flatten().take(20);
    let number = |key: &str| raw[key].as_f64().unwrap_or(0.0);
    let scrolled: Vec<&Value> = list("scrolled")
        .filter(|e| e.as_array().is_some_and(|e| e.len() == 2) && text(&e[0], 2000) && e[1].is_number())
        .collect();
    // They count by their place: with a wrong one, none goes along.
    let tabs: Vec<&Value> = if list("tabs").all(|t| text(t, 200)) { list("tabs").collect() } else { Vec::new() };
    let caret = raw["caret"].as_array().filter(|c| c.len() == 2 && c.iter().all(Value::is_u64));
    carry["scrolled"] = json!(scrolled);
    carry["tabs"] = json!(tabs);
    carry["revision"] = raw["revision"].as_u64().map_or(json!(-1), |n| json!(n));
    carry["focus"] = if text(&raw["focus"], 2000) { raw["focus"].clone() } else { Value::Null };
    carry["caret"] = json!(caret);
    carry["x"] = json!(number("x"));
    carry["y"] = json!(number("y"));
    let (held, lost) = (raw["held"] == true, raw["lost"] != false || short);
    carry["held"] = json!(held);
    carry["lost"] = json!(lost);
    Some(Left { at, carry, held, lost })
}

impl Pane {
    /// Its page runs, or starts now.
    fn runs(&self) -> bool {
        !self.asleep && (self.web.is_some() || self.page.is_some())
    }

    /// A change on its way, or a question to the person: the page must stay for the answer.
    fn busy(&self) -> bool {
        !self.queue.is_empty() || self.ask.is_some() || self.link.is_some()
    }

    fn can_rest(&self, now: f64) -> bool {
        self.live
            && self.seen.get().is_none()
            && self.leaving.is_none()
            && self.carry.is_none()
            && !self.busy()
            && now >= self.stay_until
            && now >= self.sound_at + TRY_AGAIN
    }

    pub(super) fn ask_leave(&mut self, why: Why, now: f64) {
        self.leaving = Some(Leaving { why, at: now, left: None });
        self.say(json!({"kind": "leave"}));
    }

    /// `left`: what the page has that nothing saved.
    pub(super) fn heard_left(&mut self, raw: &Value, now: f64) {
        if let Some(leaving) = self.leaving.as_mut() {
            leaving.left = read_left(raw, now);
        }
    }

    /// The page still works after it said what it leaves: that was not all.
    pub(super) fn heard_more(&mut self, now: f64) {
        if self.leaving.as_ref().is_some_and(|l| l.left.is_some()) {
            self.leaving = None;
            self.stay_until = now + TRY_AGAIN;
        }
    }

    /// The person's text that nothing saved, for the next page.
    pub(super) fn carry_texts(&mut self) {
        if self.carry.is_none() && count(&self.drafts, "drafts") + count(&self.drafts, "aside") > 0 {
            self.carry = Some(carry_of(&self.drafts));
        }
    }

    /// The new page has drawn the newest shared data. Only now it hears what the last one left.
    pub(super) fn arrive(&mut self) {
        self.arrive_at = None;
        if self.live && let Some(carry) = self.carry.take() {
            self.drafts = read_drafts(&carry);
            self.say(json!({"kind": "arrive", "carry": carry}));
        }
    }

    #[cfg(test)]
    pub(crate) fn keep_aside(&mut self, words: &str) {
        self.drafts = json!({"drafts": [], "aside": [{"words": words, "here": true}]});
    }

    /// The texts that newer data kept out of their fields, and whether the page can put them back.
    pub(crate) fn aside(&self) -> Option<(String, bool)> {
        let all = self.drafts["aside"].as_array().filter(|a| !a.is_empty() && self.live)?;
        let words: Vec<&str> = all.iter().filter_map(|d| d["words"].as_str()).map(str::trim).collect();
        Some((words.join("\n\n"), all.iter().any(|d| d["here"] == true)))
    }
}

impl DesktopState {
    /// The pages that go, and those that come back. Gives the time to look again.
    pub(super) fn rest_panes(&mut self, now: f64) -> Option<f64> {
        let mut next: Option<f64> = None;
        let mut soon = |at: f64| next = Some(next.map_or(at, |n: f64| n.min(at)));
        let mut wake = Vec::new();
        for pane in &mut self.panes.list {
            if pane.seen.get().is_some() {
                pane.last_seen = now;
                if std::mem::take(&mut pane.asleep) {
                    wake.push(pane.id.clone());
                }
            }
            // A page that nobody can ask about its sound could play: it does not sleep.
            if pane.web.as_ref().is_some_and(|web| web.plays().unwrap_or(true)) {
                pane.sound_at = now;
            }
            if let Some(at) = pane.arrive_at {
                if now >= at {
                    pane.arrive();
                } else {
                    soon(at);
                }
            }
        }
        for id in wake {
            self.start_pane(&id);
        }
        let ids: Vec<String> = self.panes.list.iter().filter(|p| p.leaving.is_some()).map(|p| p.id.clone()).collect();
        for id in ids {
            if let Some(at) = self.finish_leave(&id, now) {
                soon(at);
            }
        }
        let list = &mut self.panes.list;
        let runs = list.iter().filter(|p| p.runs()).count();
        let going = list.iter().any(|p| p.leaving.is_some());
        if runs > AWAKE && !going {
            let oldest = list.iter_mut().filter(|p| p.can_rest(now)).min_by(|a, b| a.last_seen.total_cmp(&b.last_seen));
            if let Some(pane) = oldest {
                pane.ask_leave(Why::Sleep, now);
                soon(now + ANSWER);
            }
        }
        next
    }

    /// Closes the page when all of it can go along. Gives the time to look again.
    fn finish_leave(&mut self, id: &str, now: f64) -> Option<f64> {
        let pane = self.pane_mut(id)?;
        let leaving = pane.leaving.as_ref()?;
        let why = leaving.why;
        let done = match &leaving.left {
            Some(left) if now < left.at + SETTLE => return Some(left.at + SETTLE),
            None if now < leaving.at + ANSWER => return Some(leaving.at + ANSWER),
            // No answer: only the person, or a new version, can end such a page.
            None => why != Why::Sleep,
            Some(left) => match why {
                Why::Sleep => !left.held && !left.lost,
                Why::Version => !left.held,
                Why::Reload => true,
            },
        };
        let hidden = pane.seen.get().is_none();
        let quiet = why == Why::Reload || !pane.busy();
        let left = pane.leaving.take().and_then(|l| l.left);
        if !done || !quiet || (why == Why::Sleep && !hidden) {
            pane.stay_until = now + TRY_AGAIN;
            return None;
        }
        match left {
            Some(left) => pane.carry = Some(left.carry),
            None => pane.carry_texts(),
        }
        pane.drop_page();
        if why == Why::Sleep {
            pane.asleep = true;
        } else {
            self.start_pane(id);
        }
        None
    }

    /// A new page with the newest shared data.
    pub(super) fn start_pane(&mut self, id: &str) {
        let Some(pane) = self.pane_mut(id) else { return };
        pane.asleep = false;
        pane.notice = None;
        let version = pane.pinned;
        self.pane_call(id, Call::Frame, Request::Frame { id: id.to_owned(), version });
    }

    /// The person answers for a text that newer data kept out: it goes in now, or away.
    pub(crate) fn answer_aside(&mut self, id: &str, put_back: bool) {
        if let Some(pane) = self.pane_mut(id) {
            pane.say(json!({"kind": if put_back { "put-back" } else { "forget" }}));
        }
    }
}
