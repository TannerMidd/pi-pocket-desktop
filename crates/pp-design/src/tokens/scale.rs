//! Radius, density/spacing, and elevation token scales mirroring Pi Pocket Web.

use rune::{Color, El, Shadow};
use serde::{Deserialize, Serialize};

use super::palette::ThemeLook;

/// Global spacing density (`data-density` in `web/style.css:284-286,338-348`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Density {
    #[default]
    Comfortable,
    Compact,
    Tight,
}

impl Density {
    pub const ALL: &'static [Density] = &[Density::Comfortable, Density::Compact, Density::Tight];

    #[inline]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Comfortable => "comfortable",
            Self::Compact => "compact",
            Self::Tight => "tight",
        }
    }

    #[inline]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Comfortable => "Comfortable",
            Self::Compact => "Compact",
            Self::Tight => "Tight",
        }
    }
}

/// Complete corner radius scale (`--r-*` in `web/style.css`, `themes/pocket/theme.css`, `themes/lantern/frame.css`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RadiusScale {
    /// State squares and color chips (`--r-mark`).
    pub mark: f32,
    /// Inline code, keycaps, small tags (`--r-tag`).
    pub tag: f32,
    /// Selected segment thumb inside its track (`--r-seg`).
    pub seg: f32,
    /// List rows and compact buttons (`--r-row`).
    pub row: f32,
    /// Standard controls, inputs, segmented tracks (`--r-control` / `--radius`).
    pub control: f32,
    /// Cards, code blocks, primary containers (`--r-card`).
    pub card: f32,
    /// Standard window/pane corners (`--r-window`).
    pub window: f32,
    /// Tiled window corners on wide viewports `>= 960pt` (`themes/pocket/theme.css:267`).
    pub window_tiled: f32,
    /// Modals, workspace sheets, composer box (`--r-sheet`).
    pub sheet: f32,
    /// Floating popovers, menus, toasts, PiP (`--r-float`).
    pub float: f32,
    /// Full pill / circular avatar radius (`--r-pill`).
    pub pill: f32,
}

impl RadiusScale {
    /// Web base stylesheet (`web/style.css:248-257`).
    pub const fn base() -> Self {
        Self {
            mark: 2.0,
            tag: 4.0,
            seg: 5.0,
            row: 6.0,
            control: 7.0,
            card: 8.0,
            window: 10.0,
            window_tiled: 10.0,
            sheet: 12.0,
            float: 12.0,
            pill: 999.0,
        }
    }

    /// Pocket look (`web/themes/pocket/theme.css:94-103,266-268`).
    pub const fn pocket() -> Self {
        Self {
            mark: 3.0,
            tag: 6.0,
            seg: 7.0,
            row: 9.0,
            control: 10.0,
            card: 12.0,
            window: 14.0,
            window_tiled: 16.0,
            sheet: 16.0,
            float: 16.0,
            pill: 999.0,
        }
    }

    /// Lantern look (`web/themes/lantern/frame.css:17-25`).
    pub const fn lantern() -> Self {
        Self {
            mark: 3.0,
            tag: 5.0,
            seg: 6.0,
            row: 6.0,
            control: 8.0,
            card: 8.0,
            window: 10.0,
            window_tiled: 10.0,
            sheet: 12.0,
            float: 12.0,
            pill: 999.0,
        }
    }

    #[inline]
    pub const fn for_look(look: ThemeLook) -> Self {
        match look {
            ThemeLook::Pocket => Self::pocket(),
            ThemeLook::Lantern => Self::lantern(),
        }
    }

    /// Effective window corner radius for a tiled viewport of width `viewport_w`.
    #[inline]
    pub const fn effective_window(self, tiled: bool, viewport_w: f32) -> f32 {
        if tiled && viewport_w >= 960.0 {
            self.window_tiled
        } else {
            self.window
        }
    }
}

/// Global spacing multipliers and conversation leading (`--space-x`, `--space-y`, `--leading`, `--gap-*`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpacingScale {
    pub density: Density,
    /// Horizontal spacing multiplier (`1.0 / 0.85 / 0.70`).
    pub x: f32,
    /// Vertical spacing multiplier (`1.0 / 0.70 / 0.45`).
    pub y: f32,
    /// Conversation reading line-height multiplier.
    pub leading: f32,
    /// Outer tiled gap (`--gap-out`: Pocket `8.0`, Lantern `6.0`).
    pub gap_out: f32,
    /// Inner tiled gap (`--gap-in`: Pocket `4.0`, Lantern `3.0`).
    pub gap_in: f32,
    /// Standard structural border thickness (`--border`: `1.0`).
    pub border: f32,
    /// Activity timeline rule x-center (`--timeline-x`).
    pub timeline_x: f32,
    /// Activity step mark diameter (`--step-mark-size`).
    pub step_mark_size: f32,
    /// Gap between step mark and label (`--step-gap`).
    pub step_gap: f32,
}

impl SpacingScale {
    /// Derives spacing multipliers and look-specific leading/gaps matching web CSS.
    pub const fn for_look_and_density(look: ThemeLook, density: Density) -> Self {
        let (x, y, base_leading) = match density {
            Density::Comfortable => (
                1.0,
                1.0,
                match look {
                    ThemeLook::Pocket => 1.56,
                    ThemeLook::Lantern => 1.65 + 0.05,
                },
            ),
            Density::Compact => (
                0.85,
                0.70,
                match look {
                    ThemeLook::Pocket => 1.50,
                    ThemeLook::Lantern => 1.50 + 0.05,
                },
            ),
            Density::Tight => (
                0.70,
                0.45,
                match look {
                    ThemeLook::Pocket => 1.40,
                    ThemeLook::Lantern => 1.40 + 0.05,
                },
            ),
        };
        let (gap_out, gap_in, timeline_x, step_mark_size) = match look {
            ThemeLook::Pocket => (8.0, 4.0, 22.0, 20.0),
            ThemeLook::Lantern => (6.0, 3.0, 22.5, 19.0),
        };
        Self {
            density,
            x,
            y,
            leading: base_leading,
            gap_out,
            gap_in,
            border: 1.0,
            timeline_x,
            step_mark_size,
            step_gap: 10.0,
        }
    }

    /// Scales a horizontal spacing value by `self.x`, rounded to device-clean points.
    #[inline]
    pub fn sx(self, base: f32) -> f32 {
        (base * self.x).round()
    }

    /// Scales a vertical spacing value by `self.y`, rounded to device-clean points.
    #[inline]
    pub fn sy(self, base: f32) -> f32 {
        (base * self.y).round()
    }

    /// Scales a vertical spacing value by `self.y`, never dropping below `floor`.
    #[inline]
    pub fn sy_floor(self, base: f32, floor: f32) -> f32 {
        self.sy(base).max(floor)
    }
}

/// One elevation recipe: analytical drop shadow, optional hairline ring, and optional 1px inset top lip.
///
/// Matches Pocket's tonal planes + `--lip` + `--shadow`/`--pop` and Lantern's flat-at-rest aesthetic
/// with zero `backdrop_blur` (preserving 60Hz/120Hz headroom).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ElevationLevel {
    pub shadow: Option<Shadow>,
    pub ring_color: Color,
    pub ring_width: f32,
    pub top_lip: Option<Color>,
}

impl ElevationLevel {
    /// Applies this elevation's border ring, analytical drop shadow, and top specular lip to `el`.
    pub fn apply(self, mut el: El) -> El {
        if self.ring_width > 0.0 && self.ring_color.a > 0.0 {
            el = el.border(self.ring_width, self.ring_color);
        }
        if let Some(shadow) = self.shadow {
            el = el.box_shadow(shadow);
        }
        if let Some(lip) = self.top_lip
            && lip.a > 0.0
        {
            el = el.box_shadow(Shadow {
                x: 0.0,
                y: 1.0,
                blur: 0.0,
                spread: 0.0,
                color: lip,
                inset: true,
            });
        }
        el
    }
}

/// Semantic elevation hierarchy (`flat`, `lift`, `pop`, `sheet`, `float`, plus tiled window ring).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ElevationScale {
    /// Base shadow color token (`--sh`).
    pub shadow_color: Color,
    /// Active tiled window focus ring width (`--window-ring`: Pocket `2.0`, Lantern `0.0`).
    pub window_ring_width: f32,
    /// Active tiled window focus ring color (`--window-ring`: Pocket `focus_soft`, Lantern transparent).
    pub window_ring_color: Color,
    /// Subtle rest shadow for tiled windows on Pocket wide viewports `>= 960pt` (`0 6px 24px -14px var(--sh)`).
    pub window_tiled_shadow: Option<Shadow>,
    /// Cards at rest (no drop shadow; subtle hairline).
    pub flat: ElevationLevel,
    /// Raised interactive surfaces such as composer (`--shadow` + `--lip`).
    pub lift: ElevationLevel,
    /// Anchored popovers, menus, tooltips (`--pop`).
    pub pop: ElevationLevel,
    /// Modal dialogs, workspace sheets, command launcher.
    pub sheet: ElevationLevel,
    /// Floating windows (PiP, toasts, banners).
    pub float: ElevationLevel,
}

impl ElevationScale {
    #[allow(clippy::too_many_arguments)]
    pub fn derive(
        look: ThemeLook,
        is_light: bool,
        is_pocket_neutral_light: bool,
        hair: Color,
        hair_2: Color,
        line: Color,
        lip: Color,
        focus_soft: Color,
    ) -> Self {
        let shadow_color = match (look, is_light, is_pocket_neutral_light) {
            (ThemeLook::Lantern, false, _) => Color::BLACK.alpha(0.45),
            (ThemeLook::Lantern, true, _) => Color::srgb(0x282846).alpha(0.14),
            (ThemeLook::Pocket, false, _) => Color::BLACK.alpha(0.72),
            (ThemeLook::Pocket, true, true) => Color::srgb(0x10141c).alpha(0.14),
            (ThemeLook::Pocket, true, false) => Color::srgb(0x101420).alpha(0.18),
        };

        match look {
            ThemeLook::Pocket => Self {
                shadow_color,
                window_ring_width: 2.0,
                window_ring_color: focus_soft,
                window_tiled_shadow: Some(Shadow {
                    x: 0.0,
                    y: 6.0,
                    blur: 24.0,
                    spread: -14.0,
                    color: shadow_color,
                    inset: false,
                }),
                flat: ElevationLevel {
                    shadow: None,
                    ring_color: hair,
                    ring_width: 1.0,
                    top_lip: None,
                },
                lift: ElevationLevel {
                    shadow: Some(Shadow {
                        x: 0.0,
                        y: 10.0,
                        blur: 28.0,
                        spread: -18.0,
                        color: shadow_color,
                        inset: false,
                    }),
                    ring_color: hair,
                    ring_width: 1.0,
                    top_lip: Some(lip),
                },
                pop: ElevationLevel {
                    shadow: Some(Shadow {
                        x: 0.0,
                        y: 24.0,
                        blur: 48.0,
                        spread: -18.0,
                        color: shadow_color,
                        inset: false,
                    }),
                    ring_color: hair_2,
                    ring_width: 1.0,
                    top_lip: Some(lip),
                },
                sheet: ElevationLevel {
                    shadow: Some(Shadow {
                        x: 0.0,
                        y: 22.0,
                        blur: 52.0,
                        spread: -16.0,
                        color: shadow_color,
                        inset: false,
                    }),
                    ring_color: hair_2,
                    ring_width: 1.0,
                    top_lip: Some(lip),
                },
                float: ElevationLevel {
                    shadow: Some(Shadow {
                        x: 0.0,
                        y: 24.0,
                        blur: 48.0,
                        spread: -18.0,
                        color: shadow_color,
                        inset: false,
                    }),
                    ring_color: hair_2,
                    ring_width: 1.0,
                    top_lip: Some(lip),
                },
            },
            ThemeLook::Lantern => Self {
                shadow_color,
                window_ring_width: 0.0,
                window_ring_color: Color::TRANSPARENT,
                window_tiled_shadow: None,
                flat: ElevationLevel {
                    shadow: None,
                    ring_color: hair,
                    ring_width: 1.0,
                    top_lip: None,
                },
                // Lantern: "No shadows at rest; what floats gets a hairline and a faint drop."
                lift: ElevationLevel {
                    shadow: None,
                    ring_color: line,
                    ring_width: 1.0,
                    top_lip: None,
                },
                pop: ElevationLevel {
                    shadow: Some(Shadow {
                        x: 0.0,
                        y: 16.0,
                        blur: 40.0,
                        spread: -20.0,
                        color: shadow_color,
                        inset: false,
                    }),
                    ring_color: line,
                    ring_width: 1.0,
                    top_lip: None,
                },
                sheet: ElevationLevel {
                    shadow: Some(Shadow {
                        x: 0.0,
                        y: 18.0,
                        blur: 44.0,
                        spread: -18.0,
                        color: shadow_color,
                        inset: false,
                    }),
                    ring_color: line,
                    ring_width: 1.0,
                    top_lip: None,
                },
                float: ElevationLevel {
                    shadow: Some(Shadow {
                        x: 0.0,
                        y: 16.0,
                        blur: 40.0,
                        spread: -20.0,
                        color: shadow_color,
                        inset: false,
                    }),
                    ring_color: line,
                    ring_width: 1.0,
                    top_lip: None,
                },
            },
        }
    }
}
