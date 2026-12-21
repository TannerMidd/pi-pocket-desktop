//! List row primitive ([`ListRow`]) for sessions, pickers, settings groups, and menus.

use rune::{Color, Current, Cursor, El, col, row, text};
use rune_kit::headless;

use crate::a11y::{MIN_HIT_TARGET, ensure_hit_target_size, focus_ring, focus_ring_inset};
use crate::icons::IconId;
use crate::layout::TextFlow;

use super::Ds;

/// 19. State-free selectable/interactive list row (`surface.row_on` selected, `radius.row`,
/// `>= 24pt` height floor, optional inset focus ring for clipped scroll containers).
pub struct ListRow {
    key: String,
    title: String,
    subtitle: Option<String>,
    leading_icon: Option<IconId>,
    leading: Option<El>,
    trailing: Option<El>,
    selected: bool,
    current_page: bool,
    disabled: bool,
    inset_ring: bool,
}

impl ListRow {
    pub fn new(key: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            title: title.into(),
            subtitle: None,
            leading_icon: None,
            leading: None,
            trailing: None,
            selected: false,
            current_page: false,
            disabled: false,
            inset_ring: true,
        }
    }

    pub fn subtitle(mut self, subtitle: impl Into<String>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }

    pub fn icon(mut self, icon: IconId) -> Self {
        self.leading_icon = Some(icon);
        self
    }

    pub fn leading(mut self, el: El) -> Self {
        self.leading = Some(el);
        self
    }

    pub fn trailing(mut self, el: El) -> Self {
        self.trailing = Some(el);
        self
    }

    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    pub fn current_page(mut self, current: bool) -> Self {
        self.current_page = current;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn inset_ring(mut self, inset: bool) -> Self {
        self.inset_ring = inset;
        self
    }

    pub fn build<S: 'static>(self, ds: Ds<'_>, on_press: impl Fn(&mut S) + 'static) -> El {
        let t = ds.tokens;
        let fill = if self.selected || self.current_page {
            t.surface.row_on
        } else {
            Color::TRANSPARENT
        };
        let title_ink = if self.selected || self.current_page {
            t.ink.text
        } else {
            t.ink.body
        };

        let mut body = col().fluid().gap(2.0).child(
            text(self.title.clone())
                .font(if self.selected || self.current_page {
                    ds.ty.ui_medium
                } else {
                    ds.ty.ui
                })
                .color(title_ink)
                .truncate(),
        );
        if let Some(ref sub) = self.subtitle {
            body = body.child(
                text(sub.clone())
                    .font(ds.ty.small)
                    .color(t.ink.muted)
                    .truncate(),
            );
        }

        let mut content = row()
            .key(self.key)
            .w_full()
            .min_w(0.0)
            .items_center()
            .gap(t.space.sx(10.0).max(6.0))
            .px(t.space.sx(10.0).max(8.0))
            .py(t.space.sy(7.0).max(4.0))
            .radius(t.radius.row)
            .fill(fill);

        if let Some(leading) = self.leading {
            content = content.child(leading);
        } else if let Some(icon) = self.leading_icon {
            let icon_color = if self.selected || self.current_page {
                t.accent.accent
            } else {
                t.ink.glyph
            };
            content = content.child(icon.render(15.0, icon_color));
        }
        content = content.child(body);
        if let Some(trailing) = self.trailing {
            content = content.child(trailing);
        }

        let content = ensure_hit_target_size(content, MIN_HIT_TARGET, 32.0);
        let a11y_label = match &self.subtitle {
            Some(sub) => format!("{} {sub}", self.title),
            None => self.title,
        };

        let mut built = if self.disabled {
            headless::Button::new(content.opacity(0.48))
                .label(a11y_label)
                .disabled(true)
                .build()
        } else {
            let interactive = content
                .hover_fill(if self.selected || self.current_page {
                    t.surface.row_on
                } else {
                    t.surface.hover
                })
                .press_fill(t.surface.pressed)
                .motion(t.motion.control_spring())
                .cursor(Cursor::Pointer)
                .hit();
            let ringed = if self.inset_ring {
                focus_ring_inset(interactive, t)
            } else {
                focus_ring(interactive, t)
            };
            headless::Button::new(ringed)
                .label(a11y_label)
                .press_on_return(true)
                .on_press(on_press)
                .build()
        };

        if self.current_page {
            built = built.current(Current::Page);
        } else if self.selected {
            built = built.checked(true);
        }
        built
    }
}
