//! Desktop adapters for shared controls whose Rune builders need local callbacks.

use pp_design::{Button, ButtonVariant, ControlSize, DesignTokens, Ds, IconId, Toggle};
use rune::{Color, El, Icon, TextStyle, row, text};
use rune_kit::Kit;

use super::{icons, modal, sheets_settings::widgets::sheet_button};
use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;

/// Rune audits the editable line itself, not its taller field shell. Leave the
/// font size and shell padding alone, including in compact search bars.
pub(super) fn editor_style(style: TextStyle) -> TextStyle {
    style.lh(style.line_px().max(pp_design::MIN_HIT_TARGET))
}

/// Read the pane width, not the constrained column. The latter feeds the
/// computed measure back into the next frame and can shrink on every resize.
pub(super) fn conversation_columns(
    s: &DesktopState,
    k: &Kit,
    pane: &str,
) -> Option<pp_design::ColumnMetrics> {
    let pref = match s.app.column_width {
        pp_state::ColumnWidth::Comfortable => pp_design::ColumnWidth::Comfortable,
        pp_state::ColumnWidth::Wide => pp_design::ColumnWidth::Wide,
        pp_state::ColumnWidth::Full => return None,
    };
    let look = k.ext::<DesignTokens>().look;
    let size = s.app.font_size;
    rune::memo::layout_with(pane, move |r| {
        pp_design::ColumnMetrics::compute(look, pref, r[2], size)
    })
}

/// Legacy inspectors and overlays assign the key *after* building a button.
/// Do not invent a label-derived key for those controls: labels can repeat.
pub(super) struct Action<'a> {
    label: &'a str,
    key: Option<String>,
    icon: Option<(&'static Icon, f32)>,
    trailing: bool,
    truncate: bool,
    variant: ButtonVariant,
    size: ControlSize,
    disabled: bool,
}

impl<'a> Action<'a> {
    pub(super) fn secondary(label: &'a str) -> Self {
        Self {
            label,
            key: None,
            icon: None,
            trailing: false,
            truncate: false,
            variant: ButtonVariant::Secondary,
            size: ControlSize::Lg,
            disabled: false,
        }
    }

    pub(super) fn primary(label: &'a str) -> Self {
        Self {
            variant: ButtonVariant::Primary,
            ..Self::secondary(label)
        }
    }

    pub(super) fn danger(label: &'a str) -> Self {
        Self {
            variant: ButtonVariant::Danger,
            ..Self::secondary(label)
        }
    }

    pub(super) fn key(mut self, key: impl Into<String>) -> Self {
        self.key = Some(key.into());
        self
    }

    pub(super) fn icon(mut self, icon: &'static Icon, size: f32) -> Self {
        self.icon = Some((icon, size));
        self
    }

    pub(super) fn trailing(mut self) -> Self {
        self.trailing = true;
        self
    }

    pub(super) fn truncate_label(mut self) -> Self {
        self.truncate = true;
        self
    }

    pub(super) fn small(mut self) -> Self {
        self.size = ControlSize::Sm;
        self
    }

    pub(super) fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub(super) fn build(
        self,
        k: &Kit,
        t: &PocketTokens,
        press: impl Fn(&mut DesktopState) + 'static,
    ) -> El {
        let design = k.ext::<DesignTokens>();
        let ds = Ds::new(k, &design);
        let small = self.size == ControlSize::Sm;
        let primary = self.variant == ButtonVariant::Primary;
        let danger = self.variant == ButtonVariant::Danger;
        let id = self.icon.and_then(|(icon, _)| {
            IconId::from_name(icon.name).filter(|id| std::ptr::eq(id.glyph(), icon))
        });
        let height = if small {
            self.size.min_height()
        } else {
            modal::ACTION_HEIGHT
        };
        let px = design.space.sx(if small { 9.0 } else { 14.0 }).max(7.0);
        let py = design.space.sy(if small { 4.0 } else { 8.0 }).max(2.0);
        let gap = design.space.sx(if small { 4.0 } else { 6.0 }).max(3.0);
        let mut button = if let Some(key) = self.key.as_ref()
            && !self.trailing
            && !self.truncate
            && !danger
            && (self.icon.is_none() || id.is_some())
        {
            let mut b = Button::new(key, self.label)
                .variant(self.variant)
                .size(self.size)
                .disabled(self.disabled);
            if let Some(icon) = id {
                b = b.icon(icon);
            }
            b.build(ds, press)
        } else {
            // Rune glyphs outside the registry, trailing glyphs and low-emphasis
            // destructive actions need a custom body, not a nested button.
            let ink = if danger {
                t.err
            } else if primary {
                design.accent.ink
            } else {
                design.ink.text
            };
            let label = text(self.label)
                .font(if small {
                    ds.ty.small_medium
                } else {
                    ds.ty.ui_medium
                })
                .color(ink);
            let label = if self.truncate {
                label.fluid().truncate()
            } else {
                label
            };
            let icon = self.icon.map(|(glyph, pt)| {
                icons::svg(
                    glyph,
                    pt,
                    if primary || danger {
                        ink
                    } else {
                        design.ink.muted
                    },
                )
                .a11y_hidden()
            });
            let mut body = row().items_center().min_w(pp_design::MIN_HIT_TARGET);
            if let Some(key) = self.key {
                body = body.key(key);
            }
            if primary {
                body = body
                    .fill(design.accent.fill)
                    .hover_fill(design.accent.fill_hover)
                    .press_fill(design.accent.fill_pressed);
            }
            if danger {
                body = body
                    .fill(t.err_soft)
                    .border(1.0, t.err.alpha(0.45))
                    .hover_fill(t.err.alpha(0.22))
                    .press_fill(t.err.alpha(0.32));
            }
            body = if self.trailing {
                body.child(label).children(icon)
            } else {
                body.children(icon).child(label)
            };
            sheet_button(body, self.label, self.disabled, k, press)
        };
        // The desktop sheet uses a flat secondary surface, including in Lantern.
        if self.variant == ButtonVariant::Secondary {
            button = button.fill(design.surface.card).border(1.0, t.hair_strong);
            if !self.disabled {
                button = button.hover_fill(k.c.hover).press_fill(k.c.pressed);
            }
        }
        button
            .min_h(height)
            .px(px)
            .py(py)
            .gap(gap)
            .radius(t.r_control)
            .motion(design.motion.control_spring())
    }
}

pub(super) fn choice(
    key: impl Into<String>,
    label: &str,
    active: bool,
    k: &Kit,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let d = k.ext::<DesignTokens>();
    let mut ds = Ds::new(k, &d);
    ds.ty.ui_medium = ds.ty.small_medium;
    Toggle::new(key, label, active)
        .size(ControlSize::Sm)
        .build(ds, on_press)
}

// The containing row owns the button role and the keyboard target. The
// visual affordance must not introduce a second toggle or Tab stop.
pub(super) fn switch_track(on: bool, inset: bool, t: &PocketTokens) -> El {
    let pad = if inset { 2.0 } else { 3.0 };
    let rest = if inset { t.well } else { t.card };
    row()
        .size(32.0 + pad * 2.0, 16.0 + pad * 2.0)
        .px(pad)
        .items_center()
        .justify_start()
        .radius(t.r_pill)
        .fill(if on { t.brand_fill } else { rest })
        .border(1.0, if on { t.brand_fill } else { t.hair_strong })
        .a11y_hidden()
        .child(
            super::motion::switch_thumb(rune::el(), on)
                .radius(t.r_pill)
                .fill(if on { t.brand_fill_ink } else { t.muted }),
        )
}

pub(super) fn check_mark(checked: bool, t: &PocketTokens) -> El {
    row()
        .size(18.0, 18.0)
        .center()
        .radius(4.0)
        .fill(if checked { t.brand_fill } else { t.well })
        .border(1.0, if checked { t.brand_fill } else { t.hair_strong })
        .a11y_hidden()
        .children(checked.then(|| icons::svg(&icons::CHECK, 12.0, t.brand_fill_ink)))
}

pub(super) fn badge(
    label: impl Into<String>,
    icon: Option<(&'static Icon, f32)>,
    fg: Color,
    bg: Color,
    k: &Kit,
) -> El {
    let d = k.ext::<DesignTokens>();
    row()
        .px(d.space.sx(7.0).max(5.0))
        .py(2.0)
        .gap(4.0)
        .items_center()
        .radius(d.radius.pill)
        .fill(bg)
        .fluid()
        .children(icon.map(|(glyph, size)| icons::svg(glyph, size, fg).a11y_hidden()))
        .child(
            text(label.into())
                .font(k.ty.small_medium)
                .color(fg)
                .truncate(),
        )
}

#[cfg(test)]
#[test]
fn shared_actions_activate_once_paint_focus_and_suppress_disabled_presses() {
    use rune::{Env, Key, KeyEvent, Mods, PaintCommand, Runtime, col};
    let mut rt = Runtime::new(
        DesktopState::default(),
        |s, _| {
            let kit = crate::theme_kit::build_kit_cached_for_state(s);
            let tokens = kit.ext::<PocketTokens>();
            let mut stack = col().items_start().gap(8.0).padding(12.0);
            for (key, action) in [
                ("apply", Action::primary("Apply")),
                (
                    "inspect",
                    Action::secondary("Inspect")
                        .icon(&icons::ARROW_UP_RIGHT, 12.0)
                        .trailing(),
                ),
                ("remove", Action::danger("Remove").truncate_label()),
                ("unavailable", Action::primary("Unavailable").disabled(true)),
                ("blocked", Action::danger("Blocked").disabled(true)),
            ] {
                stack = stack.child(
                    action
                        .key(key)
                        .build(&kit, &tokens, |st| st.app.switch_seq += 1),
                );
            }
            stack
        },
        (360.0, 340.0),
        Env::new(true, 1.0),
    );
    rt.frame(0.25);
    let mut expected = rt.state.app.switch_seq;
    for target in ["apply", "inspect", "remove"] {
        rt.update(|_, tx| tx.focus(target, true));
        rt.frame(0.25);
        assert_eq!(rt.presented_focus_key(), Some(target));
        assert!(rt.frame_snapshot(0.25).snapshot.commands.iter().any(|cmd| matches!(cmd,
            PaintCommand::Outline { width, offset, color, .. } if *width == pp_design::FOCUS_RING_WIDTH && *offset == pp_design::FOCUS_RING_OFFSET && color.a > 0.0
        )), "missing painted ring on {target}");
        for key in [Key::Enter, Key::Text(" ".into())] {
            rt.key(KeyEvent {
                key,
                mods: Mods::NONE,
            });
            rt.frame(0.25);
            expected += 1;
            assert_eq!(rt.state.app.switch_seq, expected, "{target}");
        }
        rt.click(target);
        expected += 1;
        assert_eq!(rt.state.app.switch_seq, expected, "{target}");
    }
    for target in ["unavailable", "blocked"] {
        let element = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(target))
            .unwrap();
        assert!(!element.focusable);
        let [x, y, w, h] = element.rect;
        rt.pointer_down(x + w / 2.0, y + h / 2.0);
        rt.pointer_up(x + w / 2.0, y + h / 2.0);
        rt.frame(0.25);
        assert_eq!(rt.state.app.switch_seq, expected, "{target}");
    }
}

#[cfg(test)]
#[test]
fn shared_action_geometry_and_names_follow_density_without_losing_targets() {
    use pp_state::{Density, MotionPref};
    use rune::{Env, Runtime, col};
    for (palette, motion) in [
        ("pocket-light", MotionPref::Reduced),
        ("tokyo-night", MotionPref::Full),
    ] {
        let mut state = DesktopState::default();
        state.app.palette_index = pp_state::palette_by_id(palette).unwrap().0;
        state.theme_id = palette.into();
        state.app.motion = motion;
        let mut rt = Runtime::new(
            state,
            |s, _| {
                let kit = crate::theme_kit::build_kit_cached_for_state(s);
                let t = kit.ext::<PocketTokens>();
                col()
                    .items_start()
                    .gap(4.0)
                    .padding(12.0)
                    .child(
                        Action::primary("Apply")
                            .key("apply")
                            .build(&kit, &t, |_| {}),
                    )
                    .child(
                        Action::secondary("Inspect")
                            .icon(&icons::ARROW_UP_RIGHT, 12.0)
                            .trailing()
                            .small()
                            .build(&kit, &t, |_| {})
                            .key("inspect"),
                    )
                    .child(choice("pin", "Pinned", true, &kit, |_| {}))
                    .child(modal::close_button("dismiss", "Close", &kit, |_| {}))
            },
            (360.0, 260.0),
            Env::new(true, 1.0),
        );
        let mut widths = Vec::new();
        for density in [Density::Comfortable, Density::Compact, Density::Tight] {
            rt.update(|s, _| s.app.density = density);
            for _ in 0..4 {
                rt.frame(0.25);
            }
            let elements = rt.elements();
            let buttons: Vec<_> = elements
                .iter()
                .filter(|e| !e.exiting && e.role == "button")
                .collect();
            let keys: Vec<_> = buttons.iter().map(|e| e.key.as_deref().unwrap()).collect();
            assert_eq!(keys, ["apply", "inspect", "pin", "dismiss"]);
            for (button, name) in buttons.iter().zip(["Apply", "Inspect", "Pinned", "Close"]) {
                assert_eq!(button.label.as_deref(), Some(name));
                assert!(
                    button.focusable
                        && button.rect[2] >= pp_design::MIN_HIT_TARGET
                        && button.rect[3] >= pp_design::MIN_HIT_TARGET
                );
            }
            assert!(buttons[0].rect[3] >= modal::ACTION_HEIGHT);
            assert_eq!(buttons[3].rect[2..], [36.0, 36.0]);
            widths.push(buttons[0].rect[2]);
        }
        assert!(widths[0] > widths[2], "{palette} widths: {widths:?}");
    }
}
