use pp_state::SlotLayout;

use crate::app_state::{DesktopState, is_worktree_released};
use crate::ext_ui::slots::apply_slot_order;
use crate::ui::boards::can_steer;
use crate::ui::server_compat::{ServerFeature, server_feature_available};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Group {
    Topbar,
    Places,
    Reply,
}

#[derive(Clone, Copy)]
pub(super) struct Item {
    pub id: &'static str,
    pub label: &'static str,
    pub fixed: bool,
    /// Off until a person turns it on in Appearance. Its action stays in the Menu.
    pub extra: bool,
}

const fn item(id: &'static str, label: &'static str) -> Item {
    Item {
        id,
        label,
        fixed: false,
        extra: false,
    }
}

const fn extra(id: &'static str, label: &'static str) -> Item {
    Item {
        id,
        label,
        fixed: false,
        extra: true,
    }
}

const fn fixed(id: &'static str, label: &'static str) -> Item {
    Item {
        id,
        label,
        fixed: true,
        extra: false,
    }
}

impl Group {
    // Include native extension defaults before applying the saved order: an item that is not there
    // for a while never changes the order.
    fn defaults(self) -> &'static [Item] {
        const TOPBAR: &[Item] = &[
            extra("core:subagents", "Subagents working"),
            extra("core:peeks", "Peek tiles"),
            extra("core:browser", "Browser"),
            extra("ext:design:design", "Design Studio"),
            extra("ext:antigravity:runs", "Antigravity runs"),
            extra("ext:session-tags:edit", "Edit tags"),
            extra("core:artifacts", "Artifacts"),
            item("desktop:find", "Find"),
            item("core:files", "Files"),
            item("core:changes", "Changes"),
            item("core:people", "People, when others are there"),
            fixed("core:menu", "Menu"),
            fixed("core:pip-close", "Close PiP"),
        ];
        const PLACES: &[Item] = &[
            item("core:files", "Files"),
            item("core:changes", "Changes"),
            item("core:browser", "Browser"),
            item("core:artifacts", "Artifacts"),
            item("core:chat", "Chat"),
            item("core:find", "Find"),
            item("core:launcher", "Launcher"),
            item("core:branch", "Branch"),
            item("core:pip", "PiP"),
            item("core:peeks", "Peeks"),
            item("ext:design:design", "Design Studio"),
        ];
        const REPLY: &[Item] = &[
            item("core:time", "Message time"),
            item("core:react", "React"),
            item("core:discuss", "Discuss"),
            item("core:pin", "Pin"),
            item("core:copy", "Copy"),
            item("ext:ask-someone:ask", "Ask someone"),
            fixed("core:more", "More"),
        ];
        match self {
            Self::Topbar => TOPBAR,
            Self::Places => PLACES,
            Self::Reply => REPLY,
        }
    }

    pub fn layout(self, s: &DesktopState) -> &SlotLayout {
        match self {
            Self::Topbar => &s.app.topbar_layout,
            Self::Places => &s.app.places_layout,
            Self::Reply => &s.app.reply_layout,
        }
    }

    pub fn layout_mut(self, s: &mut DesktopState) -> &mut SlotLayout {
        match self {
            Self::Topbar => &mut s.app.topbar_layout,
            Self::Places => &mut s.app.places_layout,
            Self::Reply => &mut s.app.reply_layout,
        }
    }

    /// Every item in the saved order, also those of a feature that is off.
    fn arranged(self, s: &DesktopState) -> Vec<Item> {
        let mut items = self.defaults().to_vec();
        apply_slot_order(&mut items, &self.layout(s).order, |i| {
            (!i.fixed).then_some(i.id)
        });
        items
    }

    /// The items that Appearance lists: those whose feature is there.
    pub fn listed(self, s: &DesktopState) -> impl Iterator<Item = Item> + '_ {
        self.arranged(s).into_iter().filter(|item| {
            s.app.action_available(match item.id {
                "core:subagents" => "subagents-board",
                "core:browser" => "toggle-browser",
                "core:artifacts" => "session-artifacts",
                "core:pip" => "toggle-pip",
                "ext:design:design" => "design",
                "ext:antigravity:runs" => "agy-runs",
                "ext:session-tags:edit" => "edit-tags",
                "ext:ask-someone:ask" => "ask-someone",
                other => other,
            })
        })
    }

    /// Whether a person sees the item. A saved order from before some items were off by default
    /// was a choice for the bar of that time: it keeps every item that is not hidden.
    pub fn shows(self, s: &DesktopState, item: Item) -> bool {
        let layout = self.layout(s);
        if item.fixed {
            return true;
        }
        match &layout.shown {
            Some(shown) if item.extra => shown.contains(item.id),
            None if item.extra && layout.order.is_empty() => false,
            _ => !layout.hidden.contains(item.id),
        }
    }

    pub fn visible(self, s: &DesktopState) -> impl Iterator<Item = Item> + '_ {
        self.listed(s).filter(move |i| self.shows(s, *i))
    }

    /// Writes down which of the items that are off by default show now, before a change.
    fn keep_extras(self, s: &mut DesktopState) {
        if self.layout(s).shown.is_some() || !self.defaults().iter().any(|i| i.extra) {
            return;
        }
        let shown = self
            .defaults()
            .iter()
            .filter(|i| i.extra && self.shows(s, **i))
            .map(|i| i.id.to_owned())
            .collect();
        self.layout_mut(s).shown = Some(shown);
    }

    pub fn set_shown(self, s: &mut DesktopState, id: &str, on: bool) {
        let Some(item) = self.defaults().iter().find(|i| i.id == id && !i.fixed) else {
            return;
        };
        self.keep_extras(s);
        let layout = self.layout_mut(s);
        let (set, add) = match &mut layout.shown {
            Some(shown) if item.extra => (shown, on),
            _ => (&mut layout.hidden, !on),
        };
        if add {
            set.insert(id.to_owned());
        } else {
            set.remove(id);
        }
    }

    pub fn move_by(self, s: &mut DesktopState, id: &str, delta: isize) {
        self.keep_extras(s);
        let mut ids: Vec<_> = self
            .arranged(s)
            .into_iter()
            .filter(|i| !i.fixed)
            .map(|i| i.id)
            .collect();
        let seen: Vec<_> = self.listed(s).filter(|i| !i.fixed).map(|i| i.id).collect();
        let Some(other) = seen
            .iter()
            .position(|&other| other == id)
            .and_then(|at| seen.get(at.checked_add_signed(delta)?))
        else {
            return;
        };
        let place = |id: &str| ids.iter().position(|&each| each == id).expect("a listed id");
        let (at, to) = (place(id), place(other));
        ids.swap(at, to);
        let order = &mut self.layout_mut(s).order;
        if ids
            .iter()
            .copied()
            .eq(self.defaults().iter().filter(|i| !i.fixed).map(|i| i.id))
        {
            order.clear();
        } else {
            *order = ids.into_iter().map(str::to_owned).collect();
        }
    }
}

pub(super) struct Place {
    pub item: Item,
    pub action: &'static str,
    pub description: &'static str,
}

/// Whether the chat's top bar has the item, as far as the person's choice goes.
pub(super) fn bar_shows(s: &DesktopState, id: &str) -> bool {
    Group::Topbar.visible(s).any(|item| item.id == id)
}

/// The Places of the session menu: also those that a person turned off in Places, when the top
/// bar does not have them. Each tool stays in reach in 1 of the 2.
pub(super) fn menu_places(s: &DesktopState) -> impl Iterator<Item = Place> + '_ {
    places_of(s, |s, item| {
        Group::Places.shows(s, item)
            || match item.id {
                "core:launcher" | "core:pip" => false,
                // They have no button of their own that always shows.
                "core:branch" | "core:chat" => true,
                "core:find" => !bar_shows(s, "desktop:find"),
                id => !bar_shows(s, id),
            }
    })
}

/// Tools and the session menu are two views of the same Places, not the independent rail pins.
pub(super) fn places(s: &DesktopState) -> impl Iterator<Item = Place> + '_ {
    places_of(s, |s, item| Group::Places.shows(s, item))
}

fn places_of(
    s: &DesktopState,
    show: impl Fn(&DesktopState, Item) -> bool,
) -> impl Iterator<Item = Place> {
    let room = s.app.active_room();
    let workspace = can_steer(s)
        && s.app
            .active_session
            .is_some_and(|id| !is_worktree_released(s, id));
    let files = workspace
        && room.is_none_or(|r| !r.header.cwd.contains("://") && !r.agent.cwd.contains("://"));
    Group::Places.listed(s).filter(move |item| show(s, *item)).filter_map(move |item| {
        let (action, description) = match item.id {
            "core:files" if files => ("toggle-files", "Browse workspace files"),
            "core:changes" if files => ("toggle-changes", "Inspect modified files and patches"),
            "core:browser" if s.app.active_session.is_some() => {
                ("toggle-browser", "Live server browser & console")
            }
            "core:artifacts" if s.app.active_session.is_some() => {
                ("session-artifacts", "View session outputs")
            }
            "core:chat" if s.app.active_session.is_some() && s.is_collab_mode() => {
                ("chat-people", "Open side chat")
            }
            "core:find" if s.app.active_session.is_some() => {
                ("find", "Search transcript & history")
            }
            "core:launcher" => ("launcher", "Jump to sessions, actions & themes"),
            "core:branch" if workspace && room.is_some_and(|r| r.branch.is_some()) => {
                ("branch-picker", "Switch Git branch")
            }
            "core:pip" if server_feature_available(s, ServerFeature::AssistantMode) => {
                ("toggle-pip", "PiP assistant")
            }
            "core:peeks" if s.supports_peeks() => ("toggle-peeks", "Monitor background rooms live"),
            "ext:design:design"
                if s.app.active_session.is_some()
                    && server_feature_available(s, ServerFeature::DesignStudio) =>
            {
                ("design", "HTML designs, comments, tweaks & design system")
            }
            _ => return None,
        };
        Some(Place {
            item,
            action,
            description,
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_slots_partial_order_keeps_extensions_fixed_anchors_and_later_items() {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.app.reply_layout.order = [
            "core:more",
            "core:copy",
            "core:copy",
            "ext:missing:action",
            "core:time",
        ]
        .map(str::to_string)
        .to_vec();
        st.app.reply_layout.hidden.insert("core:more".into());
        let ids = |s: &DesktopState| Group::Reply.visible(s).map(|i| i.id).collect::<Vec<_>>();
        assert_eq!(
            ids(&st),
            [
                "core:copy",
                "core:react",
                "core:discuss",
                "core:pin",
                "core:time",
                "ext:ask-someone:ask",
                "core:more",
            ]
        );
        Group::Reply.move_by(&mut st, "ext:ask-someone:ask", -1);
        Group::Reply.move_by(&mut st, "core:more", -1);
        assert_eq!(
            &ids(&st)[4..],
            &["ext:ask-someone:ask", "core:time", "core:more"]
        );
    }
}
