//! Sleep: at most 10 pages run. A page that sleeps is closed, and its next page starts with what it left.
//!
//! The rules are those of `restPages` in `web/widget-layer.js` of the server. A page says what it leaves
//! (`leave`, `left`), and its next one takes it (`arrive`). A new page starts with the shared data only. The person's
//! texts wait in a line above it, and only a click on "Put back" gives them to the widget.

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

/// What would lose something that the person entered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Loss {
    Load,
    Close,
}

/// A page that must go says first what nothing saved.
pub(crate) struct Leaving {
    pub why: Why,
    /// When the app asked the first time, and the last time.
    first: f64,
    at: f64,
    left: Option<Left>,
    /// The person agreed to lose what cannot be kept.
    last: bool,
}

struct Left {
    at: f64,
    carry: Value,
    /// It has a password, a file, a text that is not saved, or something that the page holds.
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
        "html" => text(value, 200_000),
        "text" => text(value, 20_000),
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

/// The person's texts that nothing saved, made again from the fields that they may have. `drafts` stand in their fields.
/// `aside` waits for the person's click: after a new start that can be all the texts of the last page. The newest are last.
pub(super) fn read_drafts(raw: &Value) -> Value {
    let clean = |key: &str, most: usize| -> Vec<Value> {
        let mut all: Vec<Value> = each(raw, key).filter_map(draft).collect();
        all.drain(..all.len().saturating_sub(most));
        all
    };
    json!({"drafts": clean("drafts", 100), "aside": clean("aside", 120)})
}

fn each<'a>(value: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    value[key].as_array().into_iter().flatten()
}

fn count(value: &Value, key: &str) -> usize {
    each(value, key).count()
}

/// The words of all texts.
pub(super) fn words_of(drafts: &Value) -> String {
    let words: Vec<&str> = ["drafts", "aside"].iter().flat_map(|key| each(drafts, key)).filter_map(|d| d["words"].as_str()).collect();
    words.join("\n")
}

fn drafts(value: &Value) -> usize {
    count(value, "drafts") + count(value, "aside")
}

/// What a page takes that starts with only the texts.
fn carry_of(drafts: &Value) -> Value {
    json!({"drafts": drafts["drafts"], "aside": drafts["aside"], "scrolled": [], "x": 0, "y": 0})
}

/// What a page left, made again from the fields that it may have. `None`: this is not an answer.
fn read_left(raw: &Value, at: f64) -> Option<Left> {
    if !["drafts", "aside", "scrolled"].iter().all(|key| raw[*key].is_array()) {
        return None;
    }
    let mut carry = read_drafts(raw);
    // A text that the app cannot read is a text that would go.
    let short = ["drafts", "aside"].iter().any(|key| count(&carry, key) != count(raw, key));
    let number = |key: &str| raw[key].as_f64().unwrap_or(0.0);
    let scrolled = raw["scrolled"].as_array().into_iter().flatten().take(20);
    let scrolled: Vec<&Value> = scrolled
        .filter(|e| e.as_array().is_some_and(|e| e.len() == 2) && text(&e[0], 2000) && e[1].is_number())
        .collect();
    carry["scrolled"] = json!(scrolled);
    carry["x"] = json!(number("x"));
    carry["y"] = json!(number("y"));
    Some(Left { at, carry, held: raw["held"] == true, lost: raw["lost"] != false || short })
}

impl Pane {
    /// Its page runs, or starts now.
    fn runs(&self) -> bool {
        !self.asleep && (self.web.is_some() || self.page.is_some())
    }

    /// A change on its way, or a question to the person: the page must stay for the answer.
    fn busy(&self) -> bool {
        !self.queue.is_empty() || self.ask.is_some() || self.link.is_some()
            || self.subscription.as_ref().is_some_and(|s| s.asking || s.busy)
    }

    /// Nothing in the page needs it: no input that is not saved, no save, no question, and no sound in the last minute.
    fn idle(&self, now: f64) -> bool {
        !self.unsaved() && self.carry.is_none() && !self.busy() && now >= self.sound_at + TRY_AGAIN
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

    /// The person's texts that nothing saved. One that is too long to keep still counts for each question to the person.
    pub(super) fn heard_drafts(&mut self, raw: &Value) {
        self.tells = true;
        self.drafts = read_drafts(raw);
        let short = ["drafts", "aside"].iter().any(|key| count(&self.drafts, key) != count(raw, key));
        self.long = (short || raw["long"].is_u64()).then(|| {
            let mut hash = DefaultHasher::new();
            // Not `base`: it can change with no change of the text.
            (words_of(raw), raw["long"].as_u64()).hash(&mut hash);
            hash.finish()
        });
        // The page said before what it leaves: this is newer.
        if let Some(left) = self.leaving.as_mut().and_then(|l| l.left.as_mut()) {
            for key in ["drafts", "aside"] {
                left.carry[key] = self.drafts[key].clone();
            }
        }
    }

    /// The texts that a quit would lose, to tell one question from another.
    pub(super) fn unsaved_texts(&self) -> Option<String> {
        self.unsaved().then(|| format!("{:?}{}", self.long, words_of(&self.drafts)))
    }

    fn unsaved(&self) -> bool {
        self.has_drafts() || self.long.is_some()
    }

    /// The app cannot keep a text, or cannot know whether it is saved.
    pub(super) fn loses_text(&self) -> bool {
        self.long.is_some() || self.may_lose() || self.live_hash.is_some() && self.typed
    }

    /// The person typed, and the page cannot say whether the text is saved.
    pub(crate) fn may_lose(&self) -> bool {
        self.typed && !self.tells
    }

    pub(super) fn has_drafts(&self) -> bool {
        drafts(&self.drafts) > 0
    }

    /// `left`: what the page has that nothing saved.
    pub(super) fn heard_left(&mut self, raw: &Value, now: f64) {
        self.tells = true;
        if let Some(leaving) = self.leaving.as_mut() {
            leaving.left = read_left(raw, now);
        }
    }

    /// The page still works, or the person types, after it said what it leaves: that was not all. It stays, but not when
    /// the person asked for a new start.
    pub(super) fn heard_more(&mut self, now: f64) {
        match self.leaving.as_ref().filter(|l| l.left.is_some()).map(|l| l.why) {
            Some(Why::Sleep) => self.stay_until = now + TRY_AGAIN,
            Some(Why::Version) => self.offer = true,
            Some(Why::Reload) | None => return,
        }
        self.leaving = None;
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

    /// What the line shows, and whether the page can put it back. The page picks the same texts for the click (`next` in
    /// `thing-frame.ts` of the server): the newest one of each field, and first those that can go back.
    pub(crate) fn aside(&self) -> Option<(String, bool)> {
        let all = self.drafts["aside"].as_array().filter(|a| !a.is_empty() && self.live)?;
        let newest = || all.iter().enumerate().filter(|(i, d)| !all.iter().skip(i + 1).any(|later| later["way"] == d["way"])).map(|(_, d)| d);
        let here = newest().any(|d| d["here"] == true);
        let words: Vec<&str> = newest().filter(|d| !here || d["here"] == true).filter_map(|d| d["words"].as_str()).map(str::trim).collect();
        Some((words.join("\n\n"), here))
    }
}

impl DesktopState {
    /// The pages that go, and those that come back. Says whether the drawing changes, and gives the time to look again.
    pub(super) fn rest_panes(&mut self, now: f64) -> (bool, Option<f64>) {
        let drawn = |st: &Self| -> Vec<_> {
            st.panes.list.iter().map(|p| (p.offer, p.asks_loss, p.asleep, p.live, p.notice.is_some(), p.aside())).collect()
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
        // The page said more. The app hears that first.
        if !pane.inbox.borrow().is_empty() {
            return Some(now);
        }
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
                Why::Reload if pane.loses_text() && !last => pane.asks_loss = Some(Loss::Load),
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
            // The change comes with no click, so nothing in the page may need it. The page says so, also while the
            // person is in a field.
            Why::Version if !safe || !pane.idle(now) => {
                pane.leaving = None;
                pane.offer = true;
            }
            Why::Reload if !last && (left.lost || pane.loses_text()) => {
                pane.leaving = None;
                pane.asks_loss = Some(Loss::Load);
            }
            // A key can be on its way from the page.
            Why::Version if now < at + SETTLE => return Some(at + SETTLE),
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
            Why::Version | Why::Reload => {
                pane.carry = pane.leaving.take().and_then(|l| l.left).map(|l| l.carry);
                self.next_page(id);
            }
        }
        None
    }

    /// The answer to the question before a new start or a close that loses something. What can be kept still goes along.
    pub(crate) fn answer_loss(&mut self, id: &str, yes: bool) {
        let now = self.now_secs;
        let Some(pane) = self.pane_mut(id) else { return };
        match pane.asks_loss.take().filter(|_| yes) {
            Some(Loss::Close) => self.close_pane(id),
            Some(Loss::Load) if pane.live => {
                pane.ask_leave(Why::Reload, now);
                if let Some(leaving) = pane.leaving.as_mut() {
                    leaving.last = true;
                }
            }
            _ => {}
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

    /// The person answers for the texts that wait: they go in now, or away.
    pub(crate) fn answer_aside(&mut self, id: &str, put_back: bool) {
        if let Some(pane) = self.pane_mut(id) {
            pane.say(json!({"kind": if put_back { "put-back" } else { "forget" }}));
        }
    }
}
