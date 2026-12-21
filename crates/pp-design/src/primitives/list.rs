//! List primitives: [`ListRow`], [`StickyGroupHeader`], [`GroupedListIndex`], and
//! [`VirtualList`] for sessions, pickers, settings groups, Design tokens, and menus.

use std::borrow::Cow;

use rune::{Color, Current, Cursor, El, GrowthSpec, ScrollSpec, col, row, text};
use rune_kit::{ScrollBar, headless};

use crate::a11y::{
    FocusGroupConfig, MIN_HIT_TARGET, apply_focus_group, ensure_hit_target_size, focus_ring,
    focus_ring_inset,
};
use crate::icons::IconId;
use crate::layout::TextFlow;
use crate::tokens::scroll_bar_style;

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

/// 20. State-free sticky section / group header for sidebars, pickers, and virtualized lists
/// (`web/themes/pocket/theme.css:734-780`).
///
/// Uses `sticky_top(0.0)` by default so headers remain pinned at the top of scroll viewports
/// (including [`VirtualList`] via `virtual_sticky_headers`) and paints an opaque backing surface
/// (`surface.panel` by default) so scrolled rows never bleed through behind stuck headers.
pub struct StickyGroupHeader {
    key: String,
    title: String,
    count: Option<usize>,
    attention: bool,
    uppercase: bool,
    sticky: bool,
    surface_fill: Option<Color>,
    trailing: Option<El>,
}

impl StickyGroupHeader {
    pub fn new(key: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            title: title.into(),
            count: None,
            attention: false,
            uppercase: true,
            sticky: true,
            surface_fill: None,
            trailing: None,
        }
    }

    pub fn count(mut self, count: usize) -> Self {
        self.count = Some(count);
        self
    }

    /// Highlights the header in `status.warn` (e.g. "Needs you" priority group).
    pub fn attention(mut self, attention: bool) -> Self {
        self.attention = attention;
        self
    }

    pub fn uppercase(mut self, uppercase: bool) -> Self {
        self.uppercase = uppercase;
        self
    }

    pub fn sticky(mut self, sticky: bool) -> Self {
        self.sticky = sticky;
        self
    }

    /// Overrides the opaque background painted behind the sticky header (defaults to `surface.panel`).
    pub fn surface_fill(mut self, fill: Color) -> Self {
        self.surface_fill = Some(fill);
        self
    }

    pub fn trailing(mut self, el: El) -> Self {
        self.trailing = Some(el);
        self
    }

    fn display_title(&self) -> String {
        if self.uppercase {
            self.title.to_uppercase()
        } else {
            self.title.clone()
        }
    }

    fn a11y_label(&self) -> String {
        match self.count {
            Some(n) => format!("{}, {n}", self.title),
            None => self.title.clone(),
        }
    }

    /// Builds a static (non-collapsible) sticky section heading (`role="heading"`, level 3).
    pub fn build(self, ds: Ds<'_>) -> El {
        let t = ds.tokens;
        let fill = self.surface_fill.unwrap_or(t.surface.panel);
        let name_ink = if self.attention {
            t.status.warn
        } else {
            t.ink.muted
        };
        let label = self.a11y_label();

        let mut left = row()
            .fluid()
            .items_center()
            .gap(t.space.sx(6.0).max(4.0))
            .child(
                text(self.display_title())
                    .font(ds.ty.badge)
                    .color(name_ink)
                    .truncate(),
            );
        if let Some(n) = self.count {
            left = left.child(text(n.to_string()).font(ds.ty.metadata).color(t.ink.muted));
        }

        let mut bar = row()
            .key(self.key)
            .role("heading")
            .level(3)
            .label(label)
            .w_full()
            .min_w(0.0)
            .min_h(t.space.sy_floor(28.0, MIN_HIT_TARGET))
            .items_center()
            .justify_between()
            .gap(t.space.sx(8.0).max(4.0))
            .px(t.space.sx(8.0).max(6.0))
            .py(t.space.sy(5.0).max(3.0))
            .fill(fill)
            .child(left);

        if let Some(trailing) = self.trailing {
            bar = bar.child(trailing);
        }
        if self.sticky {
            bar = bar.sticky_top(0.0);
        }
        bar
    }

    /// Builds a collapsible sticky section header (`role="button"`, `aria-expanded`, `>= 24pt` target).
    pub fn build_collapsible<S: 'static>(
        self,
        ds: Ds<'_>,
        expanded: bool,
        on_toggle: impl Fn(&mut S) + 'static,
    ) -> El {
        let t = ds.tokens;
        let fill = self.surface_fill.unwrap_or(t.surface.panel);
        let name_ink = if self.attention {
            t.status.warn
        } else {
            t.ink.muted
        };
        let chevron = if expanded {
            IconId::ChevronDown
        } else {
            IconId::ChevronRight
        };
        let label = self.a11y_label();

        let mut left = row()
            .fluid()
            .items_center()
            .gap(t.space.sx(6.0).max(4.0))
            .child(chevron.render(13.0, name_ink))
            .child(
                text(self.display_title())
                    .font(ds.ty.badge)
                    .color(name_ink)
                    .truncate(),
            );
        if let Some(n) = self.count {
            left = left.child(text(n.to_string()).font(ds.ty.metadata).color(t.ink.muted));
        }

        let mut bar = row()
            .key(self.key)
            .w_full()
            .min_w(0.0)
            .items_center()
            .justify_between()
            .gap(t.space.sx(8.0).max(4.0))
            .px(t.space.sx(8.0).max(6.0))
            .py(t.space.sy(5.0).max(3.0))
            .radius(t.radius.row)
            .fill(fill)
            .child(left);

        if let Some(trailing) = self.trailing {
            bar = bar.child(trailing);
        }

        let bar =
            ensure_hit_target_size(bar, MIN_HIT_TARGET, t.space.sy_floor(30.0, MIN_HIT_TARGET));
        let interactive = focus_ring_inset(
            bar.hover_fill(t.surface.hover)
                .press_fill(t.surface.pressed)
                .motion(t.motion.control_spring())
                .cursor(Cursor::Pointer)
                .hit(),
            t,
        );
        let mut btn = headless::Button::new(interactive)
            .label(label)
            .press_on_return(true)
            .on_press(on_toggle)
            .build()
            .expanded(expanded);

        if self.sticky {
            btn = btn.sticky_top(0.0);
        }
        btn
    }
}

/// One flattened entry in a grouped virtualized list ([`GroupedListIndex`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum VirtualEntry {
    /// Section header at `group` index.
    Header { group: usize },
    /// Data row `item` inside section `group`.
    Item { group: usize, item: usize },
}

/// Pure, allocation-light flat index mapping `(group_index, item_count, expanded)` into
/// linear [`VirtualList`] row indices plus sticky header positions.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GroupedListIndex {
    entries: Vec<VirtualEntry>,
    header_indices: Vec<usize>,
}

impl GroupedListIndex {
    /// Builds a flat index from `(item_count, expanded)` pairs for each section.
    /// Collapsed sections still include their `Header` row and omit their `Item` rows.
    pub fn from_groups<I>(groups: I) -> Self
    where
        I: IntoIterator<Item = (usize, bool)>,
    {
        let mut entries = Vec::new();
        let mut header_indices = Vec::new();
        for (group, (count, expanded)) in groups.into_iter().enumerate() {
            header_indices.push(entries.len());
            entries.push(VirtualEntry::Header { group });
            if expanded {
                for item in 0..count {
                    entries.push(VirtualEntry::Item { group, item });
                }
            }
        }
        Self {
            entries,
            header_indices,
        }
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    #[inline]
    pub fn get(&self, index: usize) -> Option<VirtualEntry> {
        self.entries.get(index).copied()
    }

    #[inline]
    pub fn entries(&self) -> &[VirtualEntry] {
        &self.entries
    }

    /// Indices of every [`VirtualEntry::Header`] row for passing to [`VirtualList::sticky_headers`].
    #[inline]
    pub fn sticky_header_indices(&self) -> &[usize] {
        &self.header_indices
    }
}

/// 21. State-free virtualized vertical list contract wrapping Rune's native `El::virtual_rows`,
/// `virtual_sticky_headers`, `virtual_rows_version`, `virtual_rows_append_only`, and styled
/// scrollbars (`scroll_bar_style`).
///
/// Only mounts rows intersecting the viewport plus overscan, keeping render/layout cost
/// `O(viewport)` even for 10,000+ rows (Sidebar sessions, Design tokens, Launcher, Model Picker).
pub struct VirtualList {
    key: String,
    label: String,
    role: &'static str,
    count: usize,
    estimated_row_height: f32,
    gap: f32,
    version: Option<u64>,
    append_only: bool,
    stick_bottom: bool,
    overscan: Option<(f32, f32)>,
    sticky_headers: Vec<usize>,
    height: Option<f32>,
    pad_x: f32,
    pad_y: f32,
    show_scrollbar: bool,
    roving_focus: Option<bool>,
}

impl VirtualList {
    pub fn new(
        key: impl Into<String>,
        label: impl Into<String>,
        count: usize,
        estimated_row_height: f32,
    ) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            role: "list",
            count,
            estimated_row_height: estimated_row_height.max(MIN_HIT_TARGET),
            gap: 2.0,
            version: None,
            append_only: false,
            stick_bottom: false,
            overscan: None,
            sticky_headers: Vec::new(),
            height: None,
            pad_x: 0.0,
            pad_y: 0.0,
            show_scrollbar: true,
            roving_focus: None,
        }
    }

    /// Enables a native Rune roving vertical focus group (single Tab stop, Up/Down/Home/End,
    /// `wrap` controls end wraparound vs clamping).
    pub fn roving_focus(mut self, wrap: bool) -> Self {
        self.roving_focus = Some(wrap);
        self
    }

    /// Overrides the ARIA role (default `"list"`; pass `"listbox"` for pickers/menus).
    pub fn role(mut self, role: &'static str) -> Self {
        self.role = role;
        self
    }

    pub fn gap(mut self, gap: f32) -> Self {
        self.gap = gap.max(0.0);
        self
    }

    /// Passes a producer revision hash to `El::virtual_rows_version` so layout skips scanning all keys.
    pub fn version(mut self, version: u64) -> Self {
        self.version = Some(version);
        self
    }

    /// Promises append-only growth for `O(appended)` commits (e.g. transcript / log streams).
    pub fn append_only(mut self, yes: bool) -> Self {
        self.append_only = yes;
        self
    }

    /// Keeps scroll pinned to bottom on new content (transcripts / logs).
    pub fn stick_bottom(mut self, yes: bool) -> Self {
        self.stick_bottom = yes;
        self
    }

    /// Tunes mounted overscan `(overscan_viewports, edge_trigger_viewports)`.
    pub fn overscan(mut self, overscan: f32, edge: f32) -> Self {
        self.overscan = Some((overscan, edge));
        self
    }

    /// Marks row indices as sticky headers (`El::virtual_sticky_headers`).
    pub fn sticky_headers(mut self, headers: impl IntoIterator<Item = usize>) -> Self {
        self.sticky_headers = headers.into_iter().collect();
        self
    }

    /// Fixes an explicit viewport height in logical points; omit (`None`) to `.grow(1.0).min_h(0.0)`.
    pub fn height(mut self, h: f32) -> Self {
        self.height = Some(h.max(MIN_HIT_TARGET));
        self
    }

    pub fn padding(mut self, px: f32, py: f32) -> Self {
        self.pad_x = px.max(0.0);
        self.pad_y = py.max(0.0);
        self
    }

    pub fn scrollbar(mut self, show: bool) -> Self {
        self.show_scrollbar = show;
        self
    }

    /// Builds the scrollable virtualized container with lazy row keying and building.
    pub fn build<S: 'static>(
        self,
        ds: Ds<'_>,
        row_key: impl for<'a> Fn(&'a S, usize) -> Cow<'a, str> + 'static,
        render_row: impl Fn(&S, usize) -> El + 'static,
    ) -> El {
        let t = ds.tokens;
        let growth = GrowthSpec {
            spring: t.motion.fold_spring(),
            ..GrowthSpec::default()
        };
        let mut inner = col()
            .key(format!("{}-rows", self.key))
            .role(self.role)
            .label(self.label)
            .w_full()
            .min_w(0.0)
            .gap(t.space.sy(self.gap))
            .growth(growth)
            .virtual_rows(self.count, self.estimated_row_height, row_key, render_row);

        if let Some(ver) = self.version {
            inner = inner.virtual_rows_version(ver);
        }
        if self.append_only {
            inner = inner.virtual_rows_append_only();
        }
        if let Some((over, edge)) = self.overscan {
            inner = inner.virtual_overscan(over, edge);
        }
        if !self.sticky_headers.is_empty() {
            inner = inner.virtual_sticky_headers(self.sticky_headers);
        }
        if self.pad_x > 0.0 {
            inner = inner.px(t.space.sx(self.pad_x));
        }
        if self.pad_y > 0.0 {
            inner = inner.py(t.space.sy(self.pad_y));
        }
        if let Some(wrap) = self.roving_focus {
            inner = apply_focus_group(inner, FocusGroupConfig::list(wrap));
        }

        let mut viewport = col()
            .key(self.key.clone())
            .w_full()
            .min_w(0.0)
            .min_h(0.0)
            .scroll(ScrollSpec {
                stick_bottom: self.stick_bottom,
            })
            .child(inner);

        viewport = if let Some(h) = self.height {
            viewport.h(h)
        } else {
            viewport.grow(1.0)
        };

        if self.show_scrollbar {
            viewport.scroll_bar_styled(scroll_bar_style(t))
        } else {
            viewport
        }
    }
}
