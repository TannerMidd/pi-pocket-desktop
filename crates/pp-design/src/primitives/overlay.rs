//! Overlay, dialog, popover, context menu, and toast primitives:
//! [`ModalShell`], [`WorkspaceShell`], [`Popover`], [`ContextMenu`], and [`Toast`].

use std::rc::Rc;

use rune::{Color, Cursor, El, HasPopup, Transition, col, el, row, text};
use rune_kit::headless;

use crate::a11y::{
    FocusGroupConfig, MIN_HIT_TARGET, alert_region, apply_focus_group, ensure_hit_target_size,
    focus_ring_inset, status_region,
};
use crate::icons::IconId;
use crate::layout::TextFlow;
use crate::tokens::composite_over;

use super::button::{ButtonVariant, IconButton};
use super::{ControlSize, Ds};

/// Standard viewport edge margin around modals and workspace sheets.
pub const MODAL_EDGE: f32 = 24.0;
/// Maximum workspace sheet dimensions (`1040×820`, matching unified Settings workspace).
pub const WORKSPACE_WIDTH: f32 = 1040.0;
pub const WORKSPACE_MAX_HEIGHT: f32 = 820.0;

/// Shared modal / sheet header with optional leading icon tile, title, subtitle, and close button.
pub fn sheet_header<S: 'static>(
    key_prefix: &str,
    icon: Option<IconId>,
    title: impl Into<String>,
    subtitle: Option<&str>,
    ds: Ds<'_>,
    on_close: impl Fn(&mut S) + 'static,
) -> El {
    sheet_header_with_actions(key_prefix, icon, title, subtitle, [], ds, on_close)
}

/// Shared modal / sheet header with optional extra header actions before the close button.
pub fn sheet_header_with_actions<S: 'static>(
    key_prefix: &str,
    icon: Option<IconId>,
    title: impl Into<String>,
    subtitle: Option<&str>,
    actions: impl IntoIterator<Item = El>,
    ds: Ds<'_>,
    on_close: impl Fn(&mut S) + 'static,
) -> El {
    let t = ds.tokens;
    let border = composite_over(t.border.hair, t.surface.sheet);
    let mut left = row().fluid().items_center().gap(t.space.sx(10.0).max(6.0));

    if let Some(ic) = icon {
        left = left.child(
            row()
                .size(30.0, 30.0)
                .center()
                .radius(t.radius.row)
                .fill(t.accent.brand_soft)
                .child(ic.render(15.0, t.accent.brand).a11y_hidden()),
        );
    }

    let mut titles = col().fluid().gap(2.0).child(
        text(title.into())
            .font(ds.ty.title)
            .color(t.ink.text)
            .truncate(),
    );
    if let Some(sub) = subtitle {
        titles = titles.child(text(sub).font(ds.ty.small).color(t.ink.muted).truncate());
    }
    left = left.child(titles);

    let close_btn = IconButton::new(format!("{key_prefix}-close"), IconId::Close, "Close")
        .variant(ButtonVariant::Ghost)
        .size(ControlSize::Sm)
        .tooltip("Close")
        .build(ds, on_close);

    let mut header_row = row()
        .w_full()
        .min_w(0.0)
        .items_center()
        .justify_between()
        .gap(t.space.sx(10.0).max(6.0))
        .px(t.space.sx(20.0).max(12.0))
        .py(t.space.sy(14.0).max(10.0))
        .child(left)
        .children(actions);
    header_row = header_row.child(close_btn);

    col()
        .key(format!("{key_prefix}-header"))
        .w_full()
        .min_w(0.0)
        .child(header_row)
        .child(el().w_full().h(1.0).fill(border))
}

/// Shared modal / sheet action footer separated by a top hairline with right-aligned wrapping actions.
pub fn sheet_footer(ds: Ds<'_>) -> El {
    let t = ds.tokens;
    let border = composite_over(t.border.hair, t.surface.sheet);
    row()
        .w_full()
        .min_w(0.0)
        .px(t.space.sx(20.0).max(12.0))
        .py(t.space.sy(14.0).max(10.0))
        .gap(t.space.sx(10.0).max(6.0))
        .items_center()
        .justify_end()
        .flex_wrap()
        .border_sides([1.0, 0.0, 0.0, 0.0], border)
}

/// 15. State-free modal dialog shell: opaque panel from frame 0, independent scrim fade,
/// single exit owner, focus trap + Escape/outside dismiss.
pub struct ModalShell {
    key: String,
    label: String,
    width: f32,
    max_height: f32,
    top_aligned: bool,
    focus_return: Option<String>,
}

impl ModalShell {
    pub fn new(key: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            width: 620.0,
            max_height: 680.0,
            top_aligned: false,
            focus_return: None,
        }
    }

    pub fn width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }

    pub fn max_height(mut self, max_h: f32) -> Self {
        self.max_height = max_h;
        self
    }

    pub fn top_aligned(mut self, top: bool) -> Self {
        self.top_aligned = top;
        self
    }

    /// Sets an explicit fallback focus-return target key when the modal closes without a prior
    /// focused element.
    pub fn focus_return(mut self, key: impl Into<String>) -> Self {
        self.focus_return = Some(key.into());
        self
    }

    pub fn build<S: 'static>(
        self,
        ds: Ds<'_>,
        content: El,
        on_dismiss: impl Fn(&mut S) + 'static,
    ) -> El {
        let t = ds.tokens;
        let mut panel = t
            .elevation
            .sheet
            .apply(
                content
                    .key(format!("{}-panel", self.key))
                    .role("dialog")
                    .label(self.label)
                    .w_full()
                    .max_h(self.max_height)
                    .min_h(0.0)
                    .shrink()
                    .fill(t.surface.sheet)
                    .radius(t.radius.sheet)
                    .clip_rounded(t.radius.sheet),
            )
            .modal(true, on_dismiss);
        if let Some(target) = self.focus_return {
            panel = panel.focus_return(target);
        }

        let frame = col()
            .key(format!("{}-frame", self.key))
            .transition(Transition::none())
            .w(self.width.clamp(360.0, 920.0))
            .max_w_frac(1.0)
            .max_h_frac(if self.top_aligned { 0.90 } else { 0.86 })
            .min_h(0.0)
            .shrink()
            .child(t.motion.apply_panel(panel));

        let position = if self.top_aligned {
            col().pt(52.0).px(MODAL_EDGE).items_center()
        } else {
            col().px(MODAL_EDGE).center()
        };

        let scrim = t.motion.apply_backdrop(
            el().key(format!("{}-scrim", self.key))
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .enter_in_instant()
                .fill(t.surface.scrim)
                .outline(96.0, 0.0, t.surface.scrim)
                .a11y_hidden(),
        );

        t.motion.apply_layer(
            col()
                .key(format!("{}-layer", self.key))
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .child(scrim)
                .child(
                    position
                        .w_full()
                        .h_full()
                        .transition(Transition::none())
                        .child(frame),
                ),
        )
    }
}

/// 16. State-free wide workspace / sheet shell (`1040×820` responsive cap with safe top inset).
pub struct WorkspaceShell {
    key: String,
    label: String,
    viewport: (f32, f32),
    top_inset: f32,
    focus_return: Option<String>,
}

impl WorkspaceShell {
    pub fn new(key: impl Into<String>, label: impl Into<String>, viewport: (f32, f32)) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            viewport,
            top_inset: 0.0,
            focus_return: None,
        }
    }

    pub fn top_inset(mut self, inset: f32) -> Self {
        self.top_inset = inset.max(0.0);
        self
    }

    /// Sets an explicit fallback focus-return target key when the workspace closes without a prior
    /// focused element.
    pub fn focus_return(mut self, key: impl Into<String>) -> Self {
        self.focus_return = Some(key.into());
        self
    }

    /// Computes `(width, height)` of the workspace frame for this viewport.
    pub fn resolved_size(&self) -> (f32, f32) {
        let avail_w = (self.viewport.0 - 2.0 * MODAL_EDGE).max(0.0);
        let avail_h = (self.viewport.1 - self.top_inset - 2.0 * MODAL_EDGE).max(0.0);
        (
            WORKSPACE_WIDTH.min(avail_w),
            WORKSPACE_MAX_HEIGHT.min(avail_h),
        )
    }

    pub fn build<S: 'static>(
        self,
        ds: Ds<'_>,
        content: El,
        on_dismiss: impl Fn(&mut S) + 'static,
    ) -> El {
        let t = ds.tokens;
        let (width, height) = self.resolved_size();

        let mut panel = t
            .elevation
            .sheet
            .apply(
                content
                    .key(format!("{}-panel", self.key))
                    .role("dialog")
                    .label(self.label)
                    .w_full()
                    .h(height)
                    .min_h(0.0)
                    .shrink()
                    .fill(t.surface.panel)
                    .radius(t.radius.sheet)
                    .clip_rounded(t.radius.sheet),
            )
            .modal(true, on_dismiss);
        if let Some(target) = self.focus_return {
            panel = panel.focus_return(target);
        }

        let frame = col()
            .key(format!("{}-frame", self.key))
            .transition(Transition::none())
            .w(width)
            .h(height)
            .max_w_frac(1.0)
            .min_h(0.0)
            .shrink()
            .child(t.motion.apply_panel(panel));

        let position = col()
            .pt(self.top_inset + MODAL_EDGE)
            .px(MODAL_EDGE)
            .pb(MODAL_EDGE)
            .w_full()
            .h_full()
            .items_center()
            .justify_center()
            .transition(Transition::none())
            .child(frame);

        let scrim = t.motion.apply_backdrop(
            el().key(format!("{}-scrim", self.key))
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .enter_in_instant()
                .fill(t.surface.scrim)
                .outline(96.0, 0.0, t.surface.scrim)
                .a11y_hidden(),
        );

        t.motion.apply_layer(
            col()
                .key(format!("{}-layer", self.key))
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .child(scrim)
                .child(position),
        )
    }
}

/// 17a. State-free anchored popover contract backed by `rune_kit::headless::Popover`.
pub struct Popover {
    key: String,
    label: String,
    open: bool,
    placement: rune_kit::Placement,
    gap: f32,
}

impl Popover {
    pub fn new(key: impl Into<String>, label: impl Into<String>, open: bool) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            open,
            placement: rune_kit::Placement::BottomStart,
            gap: 6.0,
        }
    }

    pub fn placement(mut self, placement: rune_kit::Placement) -> Self {
        self.placement = placement;
        self
    }

    pub fn gap(mut self, gap: f32) -> Self {
        self.gap = gap;
        self
    }

    /// Returns the anchored trigger element and, when `open`, appends the elevated floating
    /// surface (with outside-press / Escape dismissal and focus return) to `layer`.
    pub fn build<S: 'static>(
        self,
        ds: Ds<'_>,
        trigger: El,
        content: El,
        layer: &mut Vec<El>,
        on_close: impl Fn(&mut S) + 'static,
    ) -> El {
        let t = ds.tokens;
        let surface = t.elevation.pop.apply(
            col()
                .radius(t.radius.float)
                .fill(t.surface.sheet)
                .px(t.space.sx(8.0).max(6.0))
                .py(t.space.sy(8.0).max(6.0))
                .clip_rounded(t.radius.float)
                .child(content),
        );
        let motion = t.motion;
        headless::Popover::new(self.key)
            .label(self.label)
            .open(self.open)
            .placement(self.placement)
            .gap(self.gap)
            .trigger(trigger)
            .content(surface)
            .on_close(on_close)
            .wrap_anchored(move |el| motion.apply_popover(el, -5.0))
            .build(layer)
    }
}

/// One action entry in a [`ContextMenu`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuItem {
    pub id: String,
    pub label: String,
    pub icon: Option<IconId>,
    pub shortcut: Option<String>,
    pub danger: bool,
    pub disabled: bool,
}

impl MenuItem {
    pub fn new(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            icon: None,
            shortcut: None,
            danger: false,
            disabled: false,
        }
    }

    pub fn icon(mut self, icon: IconId) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn shortcut(mut self, shortcut: impl Into<String>) -> Self {
        self.shortcut = Some(shortcut.into());
        self
    }

    pub fn danger(mut self, danger: bool) -> Self {
        self.danger = danger;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

/// 17b. State-free context / action menu (`role="menu"`, native Rune roving `focus_group`
/// with single Tab stop, vertical arrow / Home / End navigation, disabled-item skipping,
/// wraparound, manual Enter/Space activation, and `>= 24pt` rows).
pub struct ContextMenu {
    key: String,
    label: String,
    items: Vec<MenuItem>,
    min_width: f32,
    wrap: bool,
}

impl ContextMenu {
    pub fn new(key: impl Into<String>, label: impl Into<String>, items: Vec<MenuItem>) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            items,
            min_width: 184.0,
            wrap: true,
        }
    }

    pub fn min_width(mut self, w: f32) -> Self {
        self.min_width = w.max(120.0);
        self
    }

    pub fn wrap(mut self, wrap: bool) -> Self {
        self.wrap = wrap;
        self
    }

    /// Builds the menu surface directly (use inside [`Popover`] or as a floating context layer).
    pub fn build<S: 'static>(self, ds: Ds<'_>, on_select: impl Fn(&mut S, usize) + 'static) -> El {
        let t = ds.tokens;
        let on_select = Rc::new(on_select);
        let total = self.items.len();
        let group_cfg = FocusGroupConfig {
            wrap: self.wrap,
            ..FocusGroupConfig::menu()
        };

        let mut list = apply_focus_group(
            col()
                .key(self.key.clone())
                .role("menu")
                .label(self.label)
                .min_w(self.min_width)
                .padding(4.0)
                .gap(2.0)
                .radius(t.radius.float)
                .fill(t.surface.sheet),
            group_cfg,
        );

        for (idx, item) in self.items.into_iter().enumerate() {
            let ink = if item.danger {
                t.status.err
            } else {
                t.ink.body
            };
            let item_key = format!("{}-item-{}", self.key, item.id);
            let mut line = row()
                .key(item_key)
                .w_full()
                .min_w(0.0)
                .items_center()
                .justify_between()
                .gap(t.space.sx(10.0).max(6.0))
                .px(t.space.sx(10.0).max(8.0))
                .py(t.space.sy(6.0).max(4.0))
                .radius(t.radius.row);

            let mut left = row().fluid().items_center().gap(t.space.sx(8.0).max(6.0));
            if let Some(icon) = item.icon {
                left = left.child(icon.render(14.0, ink));
            }
            left = left.child(
                text(item.label.clone())
                    .font(ds.ty.ui)
                    .color(ink)
                    .truncate(),
            );
            line = line.child(left);

            if let Some(ref sc) = item.shortcut {
                line = line.child(
                    text(sc.clone())
                        .font(ds.ty.keycap)
                        .color(t.ink.muted)
                        .a11y_hidden(),
                );
            }

            let line = ensure_hit_target_size(line, MIN_HIT_TARGET, MIN_HIT_TARGET);
            let built = if item.disabled {
                line.role("menuitem")
                    .label(item.label)
                    .position_in_set(idx + 1, total)
                    .disabled(true)
                    .opacity(0.48)
            } else {
                let cb = Rc::clone(&on_select);
                let interactive = focus_ring_inset(
                    line.hover_fill(t.surface.hover)
                        .press_fill(t.surface.pressed)
                        .motion(t.motion.control_spring())
                        .cursor(Cursor::Pointer)
                        .hit(),
                    t,
                );
                let mut btn = headless::Button::new(interactive)
                    .label(item.label)
                    .press_on_return(true)
                    .on_press(move |s: &mut S| cb(s, idx));
                if let Some(sc) = item.shortcut {
                    btn = btn.shortcut(sc);
                }
                btn.build().role("menuitem").position_in_set(idx + 1, total)
            };

            list = list.child(built);
        }

        t.elevation.pop.apply(list)
    }

    /// Pairs a trigger with this [`ContextMenu`] inside an anchored [`Popover`] (`aria-haspopup="menu"`).
    pub fn build_anchored<S: 'static>(
        self,
        ds: Ds<'_>,
        trigger: El,
        open: bool,
        layer: &mut Vec<El>,
        on_select: impl Fn(&mut S, usize) + 'static,
        on_close: impl Fn(&mut S) + 'static,
    ) -> El {
        let key = format!("{}-popover", self.key);
        let label = self.label.clone();
        let motion = ds.tokens.motion;
        let menu_el = self.build(ds, on_select);
        headless::Popover::new(key)
            .role("menu")
            .has_popup(Some(HasPopup::Menu))
            .label(label)
            .open(open)
            .placement(rune_kit::Placement::BottomStart)
            .gap(4.0)
            .trigger(trigger)
            .content(menu_el)
            .on_close(on_close)
            .wrap_anchored(move |el| motion.apply_popover(el, -5.0))
            .build(layer)
    }
}

/// Semantic tone for [`Toast`] / status notifications.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ToastTone {
    #[default]
    Info,
    Ok,
    Warn,
    Err,
}

/// 18. State-free toast / status notice with polite (`status`) or assertive (`alert`) live region.
pub struct Toast {
    key: String,
    message: String,
    detail: Option<String>,
    tone: ToastTone,
    from_top: bool,
}

impl Toast {
    pub fn new(key: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            message: message.into(),
            detail: None,
            tone: ToastTone::Info,
            from_top: false,
        }
    }

    pub fn detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    pub fn tone(mut self, tone: ToastTone) -> Self {
        self.tone = tone;
        self
    }

    pub fn from_top(mut self, top: bool) -> Self {
        self.from_top = top;
        self
    }

    /// Renders a non-dismissible status/alert toast.
    pub fn build(self, ds: Ds<'_>) -> El {
        self.build_inner::<()>(ds, None)
    }

    /// Renders a dismissible toast with a `>= 24×24pt` close button.
    pub fn build_dismissible<S: 'static>(
        self,
        ds: Ds<'_>,
        on_dismiss: impl Fn(&mut S) + 'static,
    ) -> El {
        self.build_inner(ds, Some(Box::new(on_dismiss)))
    }

    fn build_inner<S: 'static>(
        self,
        ds: Ds<'_>,
        on_dismiss: Option<Box<dyn Fn(&mut S) + 'static>>,
    ) -> El {
        let t = ds.tokens;
        let (icon, accent, border_tint): (IconId, Color, Color) = match self.tone {
            ToastTone::Info => (
                IconId::Info,
                t.accent.link,
                composite_over(t.border.hair_2, t.surface.sheet),
            ),
            ToastTone::Ok => (IconId::Check, t.status.ok, t.status.ok.alpha(0.42)),
            ToastTone::Warn => (IconId::Alert, t.status.warn, t.status.warn_line),
            ToastTone::Err => (IconId::Alert, t.status.err, t.status.err_line),
        };

        let mut copy = col().fluid().gap(2.0).child(
            text(self.message)
                .font(ds.ty.ui_medium)
                .color(t.ink.text)
                .flow(),
        );
        if let Some(detail) = self.detail {
            copy = copy.child(text(detail).font(ds.ty.small).color(t.ink.muted).flow());
        }

        let mut bar = row()
            .key(self.key.clone())
            .w_full()
            .max_w(420.0)
            .items_center()
            .gap(t.space.sx(10.0).max(6.0))
            .px(t.space.sx(14.0).max(10.0))
            .py(t.space.sy(10.0).max(8.0))
            .radius(t.radius.float)
            .fill(t.surface.sheet)
            .border(1.0, border_tint)
            .child(icon.render(16.0, accent))
            .child(copy);

        if let Some(dismiss_cb) = on_dismiss {
            bar = bar.child(
                IconButton::new(
                    format!("{}-dismiss", self.key),
                    IconId::Close,
                    "Dismiss notice",
                )
                .variant(ButtonVariant::Ghost)
                .size(ControlSize::Sm)
                .build(ds, move |s: &mut S| dismiss_cb(s)),
            );
        }

        let elevated = t.elevation.float.apply(bar);
        let live = match self.tone {
            ToastTone::Err | ToastTone::Warn => alert_region(elevated),
            ToastTone::Info | ToastTone::Ok => status_region(elevated),
        };
        t.motion.apply_notice(live, self.from_top)
    }
}
