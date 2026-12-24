//! Before a quit: 1 question, and only when a widget has text that nothing saved.
//!
//! Each page tells its texts as the person types, so the app asks no page here: a page that hangs cannot stop the quit.

use crate::app_state::DesktopState;
use rune::{QuitReason, QuitResponse, Tx};
use serde_json::Value;

/// The question, and the texts that it is about.
pub(crate) struct QuitAsk {
    /// The widgets, by name.
    pub names: Vec<String>,
    texts: Vec<(String, String)>,
}

/// What the person answered.
#[derive(Default)]
pub(crate) struct QuitAnswer {
    /// These texts may go. Another text needs another question.
    agreed: Vec<(String, String)>,
    /// They stay: the system must hear it.
    stays: bool,
}

/// Typed words. A slider or a check mark is no text. A text that waits in its field is in both lists, and an empty field
/// has its true words only in the first one.
fn words(drafts: &Value) -> Vec<&str> {
    let list = |key: &str| drafts[key].as_array().map_or(&[][..], Vec::as_slice);
    let waits = |d: &&Value| list("drafts").iter().any(|it| it["way"] == d["way"] && it["value"] == d["value"]);
    list("drafts")
        .iter()
        .chain(list("aside").iter().filter(|d| !waits(d)))
        .filter(|d| matches!(d["kind"].as_str(), Some("text" | "html")))
        .filter_map(|d| d["words"].as_str())
        .map(str::trim)
        .filter(|w| !w.is_empty())
        .collect()
}

impl DesktopState {
    /// Command+Q, the red button, the menu, or an app update wants to end the app. The end of the login session
    /// does not wait for an answer.
    pub(crate) fn ask_quit(&mut self, reason: QuitReason, tx: &mut Tx) -> QuitResponse {
        let mut ask = QuitAsk { names: Vec::new(), texts: Vec::new() };
        for pane in &self.panes.list {
            let words = words(&pane.drafts);
            if !words.is_empty() || pane.long().is_some() {
                ask.names.push(pane.title().to_owned());
                ask.texts.push((pane.id.clone(), format!("{:?}{}", pane.long(), words.join("\n"))));
            }
        }
        for (id, name, drafts) in &self.panes.closed {
            let words = words(drafts);
            if !words.is_empty() {
                ask.names.push(name.clone());
                ask.texts.push((id.clone(), format!("{:?}{}", None::<u64>, words.join("\n"))));
            }
        }
        if reason.is_session_end() || ask.texts.iter().all(|text| self.panes.quit_answer.agreed.contains(text)) {
            self.panes.quit_ask = None;
            return QuitResponse::Quit;
        }
        self.panes.quit_ask = Some(ask);
        self.panes.quit_answer = QuitAnswer::default();
        tx.focus_window("main");
        tx.focus_when_shown("widget-quit-cancel", true);
        QuitResponse::Defer
    }

    pub(crate) fn quit_anyway(&mut self, tx: &mut Tx) {
        if let Some(ask) = self.panes.quit_ask.take() {
            self.panes.quit_answer.agreed = ask.texts;
            // It goes on with what waited: the quit, or the app update.
            tx.request_quit();
        }
    }

    pub(crate) fn stay_open(&mut self) {
        if self.panes.quit_ask.take().is_some() {
            self.panes.quit_answer.stays = true;
        }
    }

    pub(super) fn tell_quit_answer(&mut self, tx: &mut Tx) {
        if std::mem::take(&mut self.panes.quit_answer.stays) {
            tx.cancel_quit();
        }
    }
}
