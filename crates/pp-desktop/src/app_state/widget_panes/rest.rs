//! Sleep: at most 10 pages run. A page that sleeps is closed, and its next page starts with what it left.
//!
//! The rules are those of `restPages` in `web/widget-layer.js` of the server. A page says what it leaves
//! (`leave`, `left`), and its next one takes it (`arrive`). A wake writes nothing: the page gets the newest shared
//! data first, and a text whose data changed in the meantime waits beside it for the person.

use super::{Call, Pane};
use crate::app_state::DesktopState;
use pp_protocol::client::widgets::Request;
use serde_json::{Value, json};
use std::hash::{DefaultHasher, Hash, Hasher};

/// How many pages run. Above it, the hidden ones that nobody looked at for the longest time sleep.
pub(crate) const AWAKE: usize = 10;
/// After this time the app asks a page again that had to stay awake. A page is quiet after the same time with no sound.
pub(super) const TRY_AGAIN: f64 = 60.0;
/// A page that does not say in this time what it leaves cannot say it.
const ANSWER: f64 = 1.0;
/// A page that says more after `left` was not done.
const SETTLE: f64 = 0.25;
/// A new start waits this long for a page that still saves.
const SAVES: f64 = 3.0;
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
    /// When the app asked the first time, and the last time.
    first: f64,
    at: f64,
    left: Option<Left>,
    /// The page goes with this answer. At a new start: the person agreed to lose what cannot be kept.
    last: bool,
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

/// The texts that nothing saved, made again from the fields that they may have. `aside` also has each text that waits
/// in its field for the person (at most 100), beside the 20 that newer data kept out.
pub(super) fn read_drafts(raw: &Value) -> Value {
    let clean = |key: &str, most: usize| -> Vec<Value> {
        raw[key].as_array().into_iter().flatten().filter_map(draft).take(most).collect()
    };
    json!({"drafts": clean("drafts", 100), "aside": clean("aside", 120)})
}

fn count(value: &Value, key: &str) -> usize {
    value[key].as_array().map_or(0, Vec::len)
}

fn drafts(value: &Value) -> usize {
    count(value, "drafts") + count(value, "aside")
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

    /// Nothing in the page needs it: no input that is not saved, no save, no question, and no sound in the last minute.
    fn idle(&self, now: f64) -> bool {
        drafts(&self.drafts) == 0 && self.long.is_none() && self.carry.is_none() && !self.busy() && now >= self.sound_at + TRY_AGAIN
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
        self.leaving = Some(Leaving { why, first: now, at: now, left: None, last: false });
        self.say(json!({"kind": "leave"}));
    }

    /// The texts that nothing saved. One that is too long to keep still counts for each question to the person.
    pub(super) fn heard_drafts(&mut self, raw: &Value) {
        self.tells = true;
        self.drafts = read_drafts(raw);
        let short = ["drafts", "aside"].iter().any(|key| count(&self.drafts, key) != count(raw, key));
        self.long = (short || raw["long"].is_u64()).then(|| {
            let mut hash = DefaultHasher::new();
            raw.to_string().hash(&mut hash);
            hash.finish()
        });
    }

    /// The person typed, and the page cannot say whether the text is saved.
    pub(crate) fn may_lose(&self) -> bool {
        self.typed && !self.tells
    }

    pub(super) fn has_drafts(&self) -> bool {
        drafts(&self.drafts) > 0
    }

    pub(super) fn long(&self) -> Option<u64> {
        self.long
    }

    /// `left`: what the page has that nothing saved.
    pub(super) fn heard_left(&mut self, raw: &Value, now: f64) {
        self.tells = true;
        if let Some(leaving) = self.leaving.as_mut() {
            leaving.left = read_left(raw, now);
        }
    }

    /// The page still works after it said what it leaves: that was not all.
    pub(super) fn heard_more(&mut self, now: f64) {
        if self.leaving.as_ref().is_some_and(|l| l.why == Why::Sleep && l.left.is_some()) {
            self.leaving = None;
            self.stay_until = now + TRY_AGAIN;
        }
    }

    /// The person's text that nothing saved, for the next page.
    pub(super) fn carry_texts(&mut self) {
        if self.carry.is_none() && drafts(&self.drafts) > 0 {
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
    pub(crate) fn keep_text(&mut self, words: &str) {
        self.drafts = json!({"drafts": [{"kind": "text", "words": words}], "aside": []});
    }

    #[cfg(test)]
    pub(crate) fn keep_aside(&mut self, words: &str) {
        self.drafts = json!({"drafts": [], "aside": [{"words": words, "here": true}]});
    }

    /// The texts that newer data kept out of their fields, and whether the page can put them back.
    pub(crate) fn aside(&self) -> Option<(String, bool)> {
        let all = self.drafts["aside"].as_array().filter(|a| !a.is_empty() && self.live)?;
        let mut words: Vec<&str> = Vec::new();
        for word in all.iter().filter_map(|d| d["words"].as_str()).map(str::trim) {
            // Many ticks are "a change" each.
            if !words.contains(&word) {
                words.push(word);
            }
        }
        Some((words.join("\n\n"), all.iter().any(|d| d["here"] == true)))
    }
}

impl DesktopState {
    /// The pages that go, and those that come back. Says whether the drawing changes, and gives the time to look again.
    pub(super) fn rest_panes(&mut self, now: f64) -> (bool, Option<f64>) {
        let drawn = |st: &Self| -> Vec<_> {
            st.panes.list.iter().map(|p| (p.offer, p.asks_load, p.asleep, p.live, p.notice.is_some(), p.aside())).collect()
        };
        let before = drawn(self);
        let next = self.rest_now(now);
        (before != drawn(self), next)
    }

    fn rest_now(&mut self, now: f64) -> Option<f64> {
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

    /// Goes on with a page that must go. Gives the time to look again.
    pub(super) fn finish_leave(&mut self, id: &str, now: f64) -> Option<f64> {
        let pane = self.pane_mut(id)?;
        let leaving = pane.leaving.as_ref()?;
        let (why, asked, last) = (leaving.why, leaving.at, leaving.last);
        let Some(left) = &leaving.left else {
            if now < asked + ANSWER {
                return Some(asked + ANSWER);
            }
            // No answer. Only the person can end such a page.
            pane.leaving = None;
            match why {
                Why::Sleep => pane.stay_until = now + TRY_AGAIN,
                Why::Version => pane.offer = true,
                Why::Reload if (pane.long.is_some() || pane.may_lose()) && !last => pane.asks_load = true,
                Why::Reload => {
                    pane.carry_texts();
                    self.next_page(id);
                }
            }
            return None;
        };
        let (at, safe) = (left.at, !left.held && !left.lost);
        match why {
            Why::Sleep if now < at + SETTLE => return Some(at + SETTLE),
            Why::Sleep => {
                let left = pane.leaving.take().and_then(|l| l.left);
                if !safe || pane.busy() || pane.seen.get().is_some() {
                    pane.stay_until = now + TRY_AGAIN;
                } else if let Some(left) = left {
                    pane.drafts = read_drafts(&left.carry);
                    pane.carry = Some(left.carry);
                    pane.drop_page();
                    pane.asleep = true;
                }
            }
            // The change comes with no click, so it needs a page with nothing in it.
            Why::Version if !safe || drafts(&left.carry) > 0 || !pane.idle(now) => {
                pane.leaving = None;
                pane.offer = true;
            }
            Why::Version if last => self.next_page(id),
            Why::Version if now < at + SETTLE => return Some(at + SETTLE),
            // The person can type at any time: the page says it again, and goes with that answer.
            Why::Version => {
                pane.ask_leave(why, now);
                if let Some(leaving) = pane.leaving.as_mut() {
                    leaving.last = true;
                }
                return Some(now + ANSWER);
            }
            Why::Reload if !last && (left.lost || pane.long.is_some()) => {
                pane.leaving = None;
                pane.asks_load = true;
            }
            // The person wants it now, but not without what the page still saves.
            Why::Reload if !pane.queue.is_empty() && now < leaving.first + SAVES => {
                if now < at + SETTLE {
                    return Some(at + SETTLE);
                }
                let first = leaving.first;
                pane.ask_leave(why, now);
                if let Some(leaving) = pane.leaving.as_mut() {
                    leaving.first = first;
                    leaving.last = last;
                }
                return Some(now + ANSWER);
            }
            Why::Reload => {
                pane.carry = pane.leaving.take().and_then(|l| l.left).map(|l| l.carry);
                self.next_page(id);
            }
        }
        None
    }

    /// The answer to the question before a new start that loses something. What can be kept still goes along.
    pub(crate) fn answer_load(&mut self, id: &str, yes: bool) {
        let now = self.now_secs;
        let Some(pane) = self.pane_mut(id) else { return };
        if std::mem::take(&mut pane.asks_load) && yes && pane.live {
            pane.ask_leave(Why::Reload, now);
            if let Some(leaving) = pane.leaving.as_mut() {
                leaving.last = true;
            }
        }
    }

    fn next_page(&mut self, id: &str) {
        if let Some(pane) = self.pane_mut(id) {
            pane.drop_page();
            self.start_pane(id);
        }
    }

    /// The page is not of the version that it must have. It changes with no click only when nothing can be lost.
    pub(super) fn change_version(&mut self, id: &str) {
        let now = self.now_secs;
        let Some(pane) = self.pane_mut(id) else { return };
        if pane.offer || pane.leaving.is_some() || pane.asleep {
            return;
        }
        if !pane.live {
            // It has no page, or one that did not start.
            pane.carry_texts();
            self.next_page(id);
        } else if pane.idle(now) {
            pane.ask_leave(Why::Version, now);
        } else {
            pane.offer = true;
        }
    }

    /// The person ran a version of a widget that is open. `None`: the newest one, which the next look finds.
    pub(super) fn choose_version(&mut self, id: &str, version: Option<u64>) {
        let Some(pane) = self.pane_mut(id) else { return };
        if pane.pinned == version {
            return;
        }
        pane.pinned = version;
        pane.offer = false;
        pane.due = 0.0;
        if version.is_some_and(|v| v != pane.version) {
            self.change_version(id);
        }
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
