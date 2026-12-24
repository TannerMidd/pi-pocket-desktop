//! A widget's alert: "Time for a break". It marks the widget. After this person's yes for this widget, it also plays
//! the app's short sound, and shows a notification of the system while another app is in front.
//!
//! The rules are those of `web/widget-alert.js` of the server. The app rings at the time that a widget gave
//! (`short({ until, alert })`), so it is right also while the page sleeps.

use super::{Pane, now_ms, one_line};
use crate::app_state::DesktopState;

/// The shortest time between 2 sounds of 1 widget: a page in a loop is 1 alert.
const QUIET_MS: f64 = 10_000.0;
pub(super) const LONGEST_MS: f64 = 24.0 * 60.0 * 60.0 * 1000.0;
/// The front part of the id of a notification of a widget.
pub(crate) const NOTICE: &str = "widget-";

/// The text of an alert, from a page: 1 line, 120 characters.
pub(super) fn read_alert(text: Option<&str>) -> Option<String> {
    let text: String = one_line(text.unwrap_or_default()).chars().take(120).collect();
    (!text.is_empty()).then_some(text)
}

impl Pane {
    /// Something in it waits for the person.
    pub(crate) fn wants(&self) -> bool {
        self.needs || self.rang
    }
}

impl DesktopState {
    /// The app has the keyboard, with its main window or with the window of a widget.
    fn in_front(&self) -> bool {
        self.window_focused || self.panes.list.iter().any(|p| p.focused)
    }

    /// Tells the person: a mark until they see the widget, and the sound that they allowed.
    pub(super) fn ring(&mut self, id: &str, text: Option<&str>) {
        let (now, front) = (now_ms(), self.in_front());
        let allowed = self.panes.alerts.get(id).copied();
        let notify = self.app.notify_prefs.enabled && !front;
        let Some(pane) = self.pane_mut(id) else { return };
        pane.rang = true;
        let Some(text) = text else { return };
        if allowed.is_none() {
            pane.asks_alert = true;
        }
        if allowed != Some(true) || now - pane.rang_at < QUIET_MS {
            return;
        }
        pane.rang_at = now;
        let title = pane.title().to_owned();
        crate::chime::play();
        if notify {
            self.notify.post_widget(&format!("{NOTICE}{id}"), &title, text);
        }
    }

    /// The person saw the widget: the mark and the notification go away.
    pub(super) fn see_alert(&mut self, id: &str) -> bool {
        let front = self.in_front();
        let Some(pane) = self.pane_mut(id) else { return false };
        if !(pane.rang && front && pane.seen.get().is_some()) {
            return false;
        }
        pane.rang = false;
        self.notify.withdraw(&format!("{NOTICE}{id}"));
        true
    }

    /// The person's answer, on this computer. A yes plays the sound, so that they know it.
    pub(crate) fn allow_alerts(&mut self, id: &str, yes: bool) {
        self.panes.menu = None;
        self.panes.alerts.insert(id.to_owned(), yes);
        if let Some(pane) = self.pane_mut(id) {
            pane.asks_alert = false;
        }
        if yes {
            crate::chime::play();
        }
    }

    /// A click on the notification of a widget.
    pub(crate) fn show_pane(&mut self, id: &str) {
        let Some(pane) = self.pane_mut(id) else { return };
        pane.folded = false;
        if let Some(window) = &pane.window {
            window.focus();
        }
        self.raise_pane(id);
    }
}
