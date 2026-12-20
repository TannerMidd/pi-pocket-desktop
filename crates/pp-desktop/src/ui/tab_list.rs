//! A keyboard tab list (A11Y-6, AY-06), as the web `role="tablist"` strips: each tab is a Tab
//! stop with role `tab`, an accessible name, the selected state, the kit focus ring, and Return
//! and Space. Left, Right, Home and End move the focus along the list.

use std::rc::Rc;

use rune::{El, Key, KeyEvent, Mods, Orientation, Tx};
use rune_kit::{FocusRingMetrics, Kit};

use crate::app_state::DesktopState;
use crate::ui::sheets_settings::widgets::sheet_button;

/// Gives `strip` the `tablist` role, its name, and a horizontal orientation.
pub(crate) fn tab_list(strip: El, name: impl Into<String>) -> El {
    strip
        .role("tablist")
        .label(name)
        .orientation(Orientation::Horizontal)
}

/// The keys of the tabs of 1 list, in order, for the arrow keys.
#[derive(Clone)]
pub(crate) struct TabNav {
    keys: Rc<[String]>,
    scroll: Option<Rc<str>>,
    inset_ring: bool,
}

impl TabNav {
    pub(crate) fn new(keys: impl IntoIterator<Item = String>) -> Self {
        Self {
            keys: keys.into_iter().collect(),
            scroll: None,
            inset_ring: false,
        }
    }

    /// The key of the scroll viewport that holds the tabs: an arrow key scrolls the new tab
    /// into view.
    pub(crate) fn scroll_in(mut self, key: &str) -> Self {
        self.scroll = Some(key.into());
        self
    }

    /// Draws the focus ring inside the tab, so a strip that clips its content does not cut it.
    pub(crate) fn inset_ring(mut self) -> Self {
        self.inset_ring = true;
        self
    }

    /// The tab at `index`. `content` is the visual tab; its key must be the key at `index`.
    pub(crate) fn tab(
        &self,
        index: usize,
        content: El,
        name: impl Into<String>,
        selected: bool,
        k: &Kit,
        on_select: impl Fn(&mut DesktopState) + 'static,
    ) -> El {
        let keys = Rc::clone(&self.keys);
        let scroll = self.scroll.clone();
        let mut tab = sheet_button(content.motion(super::motion::control()), name, false, k, on_select);
        if self.inset_ring {
            let width = k.metrics.focus_ring.unwrap_or_else(|| FocusRingMetrics::kit(k)).width;
            tab = tab.focus_ring(width, -width, k.c.border_focus);
        }
        tab.role("tab")
            .checked(selected)
            .position_in_set(index + 1, self.keys.len())
            .on_key(move |_: &mut DesktopState, ev: &KeyEvent, tx: &mut Tx| {
                let Some(target) = arrow_target(ev, index, keys.len()) else {
                    return false;
                };
                let key = keys[target].clone();
                tx.focus(key.clone(), true);
                if let Some(scroll) = scroll.as_deref() {
                    tx.scroll_into_view_in(scroll, key);
                }
                true
            })
    }
}

/// The index that an arrow key moves the focus to, from `index` in a list of `len` tabs.
fn arrow_target(ev: &KeyEvent, index: usize, len: usize) -> Option<usize> {
    if ev.mods != Mods::NONE || len <= 1 {
        return None;
    }
    match ev.key {
        Key::Right => Some((index + 1) % len),
        Key::Left => Some((index + len - 1) % len),
        Key::Home => Some(0),
        Key::End => Some(len - 1),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(key: Key) -> KeyEvent {
        KeyEvent {
            key,
            mods: Mods::NONE,
        }
    }

    #[test]
    fn a11y6_arrow_keys_wrap_and_jump() {
        assert_eq!(arrow_target(&key(Key::Right), 7, 8), Some(0));
        assert_eq!(arrow_target(&key(Key::Left), 0, 8), Some(7));
        assert_eq!(arrow_target(&key(Key::Home), 5, 8), Some(0));
        assert_eq!(arrow_target(&key(Key::End), 2, 8), Some(7));
        assert_eq!(arrow_target(&key(Key::Tab), 2, 8), None);
        assert_eq!(arrow_target(&key(Key::Right), 0, 1), None);
        let shifted = KeyEvent {
            key: Key::Right,
            mods: Mods::SHIFT,
        };
        assert_eq!(arrow_target(&shifted, 0, 8), None);
    }
}
