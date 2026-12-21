//! Desktop adapters for shared controls whose Rune builders need local callbacks.

use pp_design::{
    Badge, BadgeTone, Button, ButtonVariant, ControlSize, DesignTokens, Ds, IconId, Toggle,
};
use rune::{Color, El, Icon, TextStyle, row, text};
use rune_kit::Kit;

use super::{icons, modal, sheets_settings::widgets::sheet_button};
use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;

/// Rune audits the editable line itself, not its taller field shell. Leave the
/// font size and shell padding alone, including in compact search bars.
pub(super) fn editor_style(style: TextStyle) -> TextStyle {
    pp_design::a11y::editor_text_style(style)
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

fn registered_icon((icon, _): (&'static Icon, f32)) -> Option<IconId> {
    IconId::from_name(icon.name).filter(|id| std::ptr::eq(id.glyph(), icon))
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
            variant: ButtonVariant::DangerSoft,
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
        let danger = self.variant == ButtonVariant::DangerSoft;
        let id = self.icon.and_then(registered_icon);
        let height = if small {
            self.size.min_height()
        } else {
            modal::ACTION_HEIGHT
        };
        let px = design.space.sx(if small { 9.0 } else { 14.0 }).max(7.0);
        let py = design.space.sy(if small { 4.0 } else { 8.0 }).max(2.0);
        let gap = design.space.sx(if small { 4.0 } else { 6.0 }).max(3.0);
        let mut button = if let Some(key) = self.key.as_ref()
            && (self.icon.is_none() || id.is_some())
        {
            let mut b = Button::new(key, self.label)
                .variant(self.variant)
                .truncate_label(self.truncate)
                .size(self.size)
                .disabled(self.disabled);
            if let Some(icon) = id {
                b = if self.trailing {
                    b.trailing_icon(icon)
                } else {
                    b.icon(icon)
                };
            }
            b.build(ds, press)
        } else {
            // Legacy callers can still add a key after construction or pass a custom glyph.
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
                label
                    .fluid()
                    .truncate()
                    .help_when_truncated(self.label.to_owned())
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
    let ds = Ds::new(k, &d);
    Toggle::new(key, label, active)
        .truncate_label(true)
        .size(ControlSize::Sm)
        .build(ds, on_press)
}

// The link and accent can coincide. Calibrate the ink against the link wash in that case.
fn badge_tone(fg: Color, d: &DesignTokens) -> Option<BadgeTone> {
    [
        (d.accent.link, BadgeTone::Link),
        (d.ink.muted, BadgeTone::Neutral),
        (d.status.ok, BadgeTone::Ok),
        (d.status.warn, BadgeTone::Warn),
        (d.status.err, BadgeTone::Err),
        (d.accent.spark, BadgeTone::Spark),
        (d.accent.accent, BadgeTone::Accent),
    ]
    .into_iter()
    .find_map(|(ink, tone)| (fg == ink).then_some(tone))
}

pub(super) fn badge(
    label: impl Into<String>,
    icon: Option<(&'static Icon, f32)>,
    fg: Color,
    bg: Color,
    k: &Kit,
) -> El {
    let d = k.ext::<DesignTokens>();
    let label = label.into();
    let px = d.space.sx(7.0).max(5.0);
    let id = icon.and_then(registered_icon);
    if let Some(tone) = badge_tone(fg, &d)
        && (icon.is_none() || id.is_some())
    {
        let mut badge = Badge::new(label).tone(tone).truncate_label(true);
        if let Some(id) = id {
            badge = badge.icon(id);
        }
        let pill = badge.build(Ds::new(k, &d)).px(px);
        return if tone == BadgeTone::Link {
            pill
        } else {
            pill.fill(bg).border(0.0, Color::TRANSPARENT)
        };
    }
    row()
        .px(px)
        .py(2.0)
        .gap(4.0)
        .items_center()
        .radius(d.radius.pill)
        .fill(bg)
        .fluid()
        .max_w_full()
        .children(icon.map(|(glyph, size)| icons::svg(glyph, size, fg).a11y_hidden()))
        .child(
            text(label.clone())
                .font(pp_design::TypeScale::chrome().badge)
                .color(fg)
                .truncate()
                .help_when_truncated(label),
        )
}

#[cfg(test)]
#[test]
fn desktop_adapters_keep_full_names_and_one_target_per_narrow_action() {
    use rune::{Env, Runtime, col};
    const LONG: &str =
        "Show the saved preview for the selected version of the design with a long title";
    let mut rt = Runtime::new(
        DesktopState::default(),
        |s, _| {
            let kit = crate::theme_kit::build_kit_cached_for_state(s);
            let t = kit.ext::<PocketTokens>();
            col()
                .key("narrow")
                .w(320.0)
                .padding(12.0)
                .items_start()
                .gap(8.0)
                .child(
                    Action::secondary(LONG)
                        .key("inspect")
                        .icon(&icons::ARROW_UP_RIGHT, 12.5)
                        .trailing()
                        .small()
                        .truncate_label()
                        .build(&kit, &t, |s| s.app.switch_seq += 1),
                )
                .child(choice("choose", LONG, true, &kit, |s| {
                    s.app.switch_seq += 1
                }))
                .child(badge(LONG, None, t.ok, t.ok_soft, &kit).key("status"))
                .child(badge(LONG, None, t.link, t.card, &kit).key("link"))
                .child(
                    badge(LONG, Some((&icons::BRANCH, 11.5)), t.link, t.card, &kit).key("branch"),
                )
                .child(
                    badge(
                        LONG,
                        Some((&icons::CHECK, 12.0)),
                        t.link.alpha(0.8),
                        t.card,
                        &kit,
                    )
                    .key("custom"),
                )
        },
        (320.0, 320.0),
        Env::new(true, 1.0),
    );
    rt.frame(0.25);
    crate::text_flow::check::assert_no_horizontal_overflow(&rt, "narrow", "desktop label adapters");
    let elements = rt.elements();
    assert_eq!(
        elements
            .iter()
            .filter(|e| e.focusable && !e.exiting)
            .count(),
        2
    );
    let k = crate::theme_kit::build_kit_cached_for_state(&rt.state);
    let d = k.ext::<DesignTokens>();
    let (wash, ink, border) = BadgeTone::Link.badge_colors(&d, false);
    for key in ["inspect", "choose", "status", "link", "branch", "custom"] {
        let root = elements
            .iter()
            .find(|e| e.key.as_deref() == Some(key))
            .unwrap();
        let label = elements
            .iter()
            .find(|e| e.path.starts_with(&root.path) && e.text.as_deref() == Some(LONG))
            .unwrap();
        assert!(label.truncate && label.text_cut, "{key}");
        if matches!(key, "link" | "branch") {
            assert!(!root.focusable);
            assert_eq!(root.fill, wash, "{key}");
            assert_eq!(root.border_color, Some(border), "{key}");
            assert_eq!(label.text_color, Some(ink), "{key}");
        }
        if root.focusable {
            assert_eq!(root.label.as_deref(), Some(LONG));
            let before = rt.state.app.switch_seq;
            rt.click(key);
            rt.frame(0.25);
            assert_eq!(rt.state.app.switch_seq, before + 1);
        }
    }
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
                (
                    "discard",
                    Action::danger("Discard").icon(&icons::TRASH, 12.0),
                ),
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
    for target in ["apply", "inspect", "remove", "discard"] {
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
