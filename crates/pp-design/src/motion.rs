//! Unified motion policy, web-aligned curves and durations, retargetable springs,
//! and reduced-motion enforcement (zero `thread_local!` state).

use rune::{
    Anim, Beat, Curve, Easing, El, GrowthSpec, Sequence, Spring, StreamEdge, Transition, edge,
};
use rune_motion::Animated;
use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------------------
// Canonical web motion curves & durations (`web/style.css:291-327`)
// ---------------------------------------------------------------------------

/// `--ease-out`: `cubic-bezier(0.23, 1, 0.32, 1)` (Hyprland easeOutQuint).
pub const EASE_OUT: Easing = Easing::cubic(0.23, 1.0, 0.32, 1.0);
/// `--ease-in-out`: `cubic-bezier(0.65, 0.05, 0.36, 1)` (easeInOutCubic).
pub const EASE_IN_OUT: Easing = Easing::cubic(0.65, 0.05, 0.36, 1.0);
/// `--ease-almost`: `cubic-bezier(0.5, 0.5, 0.75, 1)` (almostLinear).
pub const EASE_ALMOST: Easing = Easing::cubic(0.5, 0.5, 0.75, 1.0);
/// `--ease-glide`: `cubic-bezier(0.16, 1, 0.3, 1)` (Fluid easeOutExpo).
pub const EASE_GLIDE: Easing = Easing::cubic(0.16, 1.0, 0.3, 1.0);
/// `--ease-exit`: `cubic-bezier(0.4, 0, 1, 1)` (accelerating exit).
pub const EASE_EXIT: Easing = Easing::cubic(0.4, 0.0, 1.0, 1.0);

/// `--t-hover`: 140 ms.
pub const T_HOVER: f32 = 0.14;
/// `--t-out`: 150 ms.
pub const T_OUT: f32 = 0.15;
/// `--t-exit`: 150 ms.
pub const T_EXIT: f32 = 0.15;
/// `--t-fade`: 175 ms.
pub const T_FADE: f32 = 0.175;
/// `--t-in`: 410 ms.
pub const T_IN: f32 = 0.41;
/// `--t-glide`: 420 ms.
pub const T_GLIDE: f32 = 0.42;
/// `--t-border`: 540 ms.
pub const T_BORDER: f32 = 0.54;
/// `--t-spring`: 560 ms.
pub const T_SPRING: f32 = 0.56;
/// `--stagger`: 24 ms per staggered item.
pub const STAGGER: f32 = 0.024;

// Desktop-tuned snappy interactive timings (staying within the <= 650ms settle budget).
pub const SWITCH_ENTER: f32 = 0.16;
pub const POPOVER_ENTER: f32 = 0.16;
pub const SHEET_ENTER: f32 = 0.22;
pub const FOLD_ENTER: f32 = 0.20;
pub const ARRIVAL_ENTER: f32 = 0.22;
/// Hard ceiling for finite transitions to return to rest (`next_wake() == None`).
pub const MAX_SETTLE_SECONDS: f64 = 0.65;

/// Bounded cascade limits for list/transcript entrance tracks.
pub const MAX_STAGGER_INDEX: usize = 5;
pub const VISIBLE_ENTRANCE_WINDOW: usize = 12;

/// Critically damped control hover/press spring (`140ms`, bounce `0.0`).
pub const CONTROL_SPRING: Spring = Spring::new(T_HOVER, 0.0);
/// Critically damped switch/segmented thumb spring (`160ms`).
pub const SWITCH_SPRING: Spring = Spring::new(SWITCH_ENTER, 0.0);
/// Critically damped popover/menu spring (`160ms`).
pub const POPOVER_SPRING: Spring = Spring::new(POPOVER_ENTER, 0.0);
/// Critically damped modal/sheet spring (`220ms`).
pub const SHEET_SPRING: Spring = Spring::new(SHEET_ENTER, 0.0);
/// Critically damped tool/activity fold disclosure spring (`200ms`).
pub const FOLD_SPRING: Spring = Spring::new(FOLD_ENTER, 0.0);
/// Fluid spring (`ζ = 0.78`, exact ~2% overshoot matching `web/style.css:299`) for modals, sheets, and PiP — settles within `<= 0.65s`.
pub const FLUID_SPRING: Spring = Spring::new(0.22, 0.22);
/// Fluid spring for switches and segmented thumbs.
pub const FLUID_SWITCH_SPRING: Spring = Spring::new(0.26, 0.14);
/// Fluid spring for popovers and anchored menus.
pub const FLUID_POPOVER_SPRING: Spring = Spring::new(0.26, 0.16);
/// Fluid spring for tool/activity fold disclosures.
pub const FLUID_FOLD_SPRING: Spring = Spring::new(0.28, 0.16);
/// Fluid spring for staggered transcript arrivals.
pub const FLUID_ARRIVAL_SPRING: Spring = Spring::new(0.38, 0.16);

/// User motion preference (`Appearance -> Motion`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum MotionPref {
    #[default]
    Auto,
    Full,
    Fluid,
    Reduced,
}

/// Effective resolved motion level after combining [`MotionPref`] with the OS reduced-motion setting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MotionLevel {
    Reduced,
    Full,
    Fluid,
}

/// Immutable, `Copy` motion policy threaded through [`crate::tokens::DesignTokens`] with zero `thread_local!`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MotionPolicy {
    pub pref: MotionPref,
    pub system_reduced: bool,
    pub level: MotionLevel,
}

impl Default for MotionPolicy {
    fn default() -> Self {
        Self::resolve(MotionPref::Auto, false)
    }
}

impl MotionPolicy {
    /// Resolves effective motion behavior from user preference and OS reduced-motion flag.
    #[inline]
    pub const fn resolve(pref: MotionPref, system_reduced: bool) -> Self {
        let level = match pref {
            MotionPref::Reduced => MotionLevel::Reduced,
            MotionPref::Full => MotionLevel::Full,
            MotionPref::Fluid => MotionLevel::Fluid,
            MotionPref::Auto => {
                if system_reduced {
                    MotionLevel::Reduced
                } else {
                    MotionLevel::Full
                }
            }
        };
        Self {
            pref,
            system_reduced,
            level,
        }
    }

    #[inline]
    pub const fn full() -> Self {
        Self::resolve(MotionPref::Full, false)
    }

    #[inline]
    pub const fn fluid() -> Self {
        Self::resolve(MotionPref::Fluid, false)
    }

    #[inline]
    pub const fn reduced() -> Self {
        Self::resolve(MotionPref::Reduced, true)
    }

    #[inline]
    pub const fn is_reduced(self) -> bool {
        matches!(self.level, MotionLevel::Reduced)
    }

    #[inline]
    pub const fn is_fluid(self) -> bool {
        matches!(self.level, MotionLevel::Fluid)
    }

    /// Control hover/press/border transition spring (`Spring::NONE` under Reduced).
    #[inline]
    pub const fn control_spring(self) -> Spring {
        if self.is_reduced() {
            Spring::NONE
        } else {
            CONTROL_SPRING
        }
    }

    /// Switch & segmented thumb spring (`Spring::NONE` under Reduced).
    #[inline]
    pub const fn switch_spring(self) -> Spring {
        match self.level {
            MotionLevel::Reduced => Spring::NONE,
            MotionLevel::Full => SWITCH_SPRING,
            MotionLevel::Fluid => FLUID_SWITCH_SPRING,
        }
    }

    /// Popover / anchored menu spring (`Spring::NONE` under Reduced).
    #[inline]
    pub const fn popover_spring(self) -> Spring {
        match self.level {
            MotionLevel::Reduced => Spring::NONE,
            MotionLevel::Full => POPOVER_SPRING,
            MotionLevel::Fluid => FLUID_POPOVER_SPRING,
        }
    }

    /// Modal / sheet / launcher entrance spring (`Spring::NONE` under Reduced).
    #[inline]
    pub const fn sheet_spring(self) -> Spring {
        match self.level {
            MotionLevel::Reduced => Spring::NONE,
            MotionLevel::Full => SHEET_SPRING,
            MotionLevel::Fluid => FLUID_SPRING,
        }
    }

    /// Tool/activity fold disclosure spring (`Spring::NONE` under Reduced).
    #[inline]
    pub const fn fold_spring(self) -> Spring {
        match self.level {
            MotionLevel::Reduced => Spring::NONE,
            MotionLevel::Full => FOLD_SPRING,
            MotionLevel::Fluid => FLUID_FOLD_SPRING,
        }
    }

    /// Whether layout-moving preference toggles (`sidebar`, `width`, `tiling`) morph smoothly
    /// (`web/theme.js:276,288` — only in Fluid mode, never in Full or Reduced).
    #[inline]
    pub const fn morphs_layout(self) -> bool {
        self.is_fluid()
    }

    /// Transcript/list arrival spring (`Spring::NONE` under Reduced).
    #[inline]
    pub const fn arrival_spring(self) -> Spring {
        match self.level {
            MotionLevel::Reduced => Spring::NONE,
            MotionLevel::Full => Spring::new(ARRIVAL_ENTER, 0.0),
            MotionLevel::Fluid => FLUID_ARRIVAL_SPRING,
        }
    }

    /// Standard ease-out animation curve (`Anim::INSTANT` under Reduced).
    #[inline]
    pub fn ease_out(self, seconds: f32) -> Anim {
        if self.is_reduced() {
            Anim::INSTANT
        } else {
            let easing = if self.is_fluid() {
                EASE_GLIDE
            } else {
                EASE_OUT
            };
            Curve::tween(seconds, easing).into()
        }
    }

    /// Standard ease-in-out animation curve (`Anim::INSTANT` under Reduced).
    #[inline]
    pub fn ease_in_out(self, seconds: f32) -> Anim {
        if self.is_reduced() {
            Anim::INSTANT
        } else if self.is_fluid() {
            Spring::new(seconds.max(0.14), 0.0).into()
        } else {
            Curve::tween(seconds, EASE_IN_OUT).into()
        }
    }

    /// Exit animation (`0.15s` accelerating exit in Full, critically damped in Fluid, instant in Reduced).
    #[inline]
    pub fn exit(self) -> Anim {
        match self.level {
            MotionLevel::Reduced => Anim::INSTANT,
            MotionLevel::Full => Curve::tween(T_EXIT, EASE_EXIT).into(),
            MotionLevel::Fluid => Spring::new(T_EXIT, 0.0).into(),
        }
    }

    /// Finite-deadline exit tween (`T_EXIT` with `EASE_EXIT`, or `Anim::INSTANT` under Reduced).
    ///
    /// Use on outermost overlay unmount layers so dialogs/sheets unmount on the `150ms` deadline
    /// instead of holding a spring tail open under Fluid motion.
    #[inline]
    pub fn exit_tween(self) -> Anim {
        if self.is_reduced() {
            Anim::INSTANT
        } else {
            Curve::tween(T_EXIT, EASE_EXIT).into()
        }
    }

    /// Smooth progress/meter fill animation (`180ms` ease-out, `Anim::INSTANT` under Reduced).
    #[inline]
    pub fn meter_anim(self) -> Anim {
        self.ease_out(0.18)
    }

    /// Clipped vertical fold/expand [`GrowthSpec`] for collapsible tool cards and activity groups.
    #[inline]
    pub fn fold_growth(self) -> GrowthSpec {
        GrowthSpec {
            spring: self.fold_spring(),
            edge: StreamEdge {
                clip: true,
                mask_max: 0.0,
                line_lag: false,
                ..edge::NO_MASK
            },
        }
    }

    /// Stagger delay in seconds for item `index`, capped at [`MAX_STAGGER_INDEX`] (`0.0` under Reduced).
    #[inline]
    pub fn stagger_delay(self, index: usize) -> f32 {
        if self.is_reduced() || index >= VISIBLE_ENTRANCE_WINDOW {
            return 0.0;
        }
        (index.min(MAX_STAGGER_INDEX) as f32) * STAGGER
    }

    /// Applies outermost overlay exit ownership (single exit owner rule) with a finite `T_EXIT`
    /// unmount deadline in both Full and Fluid modes.
    pub fn apply_layer(self, el: El) -> El {
        if self.is_reduced() {
            return el.transition(Transition::none()).mount_whole();
        }
        el.transition(Transition::asymmetric(
            Transition::identity(),
            Transition::scale(0.97).combined(Transition::offset(0.0, 8.0)),
        ))
        .transition_motion(Anim::INSTANT, self.exit_tween())
    }

    /// One-shot fade-in sequence for async-loaded content (e.g. previews, hydrated rows) that
    /// plays once without opting surrounding layout into transition animations.
    pub fn apply_loaded(self, el: El) -> El {
        const FADE: &[Beat] = &[
            Beat::new(0.0).opacity(0.0),
            Beat::new(POPOVER_ENTER as f64)
                .opacity(1.0)
                .easing(EASE_OUT),
        ];
        let base = el.transition(Transition::none()).mount_whole();
        if self.is_reduced() {
            base
        } else {
            base.sequence(Sequence::new(FADE))
        }
    }

    /// Applies independent backdrop scrim opacity fade.
    pub fn apply_backdrop(self, el: El) -> El {
        if self.is_reduced() {
            return el.transition(Transition::none()).mount_whole();
        }
        el.transition(Transition::opacity())
            .transition_motion(self.ease_out(POPOVER_ENTER), self.exit())
    }

    /// Applies modal/sheet panel entrance: stays opaque (`opacity: 1.0`) from frame 0 and animates
    /// transform (`scale`/`y`) via retargetable spring so backdrop blending stays crisp.
    pub fn apply_panel(self, el: El) -> El {
        if self.is_reduced() {
            return el.transition(Transition::none()).mount_whole();
        }
        let mut transition = Transition::scale(0.96).combined(Transition::offset(0.0, 10.0));
        transition.insertion.opacity = 1.0;
        el.transition(transition)
            .transition_motion(self.sheet_spring(), self.exit())
            .enter_in_instant()
    }

    /// Applies anchored popover/menu presence (`from_y` offset + opacity).
    pub fn apply_popover(self, el: El, from_y: f32) -> El {
        if self.is_reduced() {
            return el.transition(Transition::none()).mount_whole();
        }
        el.transition(Transition::offset(0.0, from_y).combined(Transition::opacity()))
            .transition_motion(self.popover_spring(), self.exit())
    }

    /// Applies retargetable spring offset motion to a switch thumb.
    pub fn apply_switch_thumb(self, el: El, travel_x: f32, on: bool) -> El {
        let motion: Anim = if self.is_reduced() {
            Anim::INSTANT
        } else {
            self.switch_spring().into()
        };
        el.offset(if on { travel_x } else { 0.0 }, 0.0)
            .offset_motion(motion)
    }

    /// Applies toast/notice entrance (`top` slides down, `bottom` slides up) and subtle opacity exit.
    pub fn apply_notice(self, el: El, from_top: bool) -> El {
        const TOP: &[Beat] = &[
            Beat::new(0.0).opacity(0.0).translate(0.0, -6.0),
            Beat::new(0.18)
                .opacity(1.0)
                .translate(0.0, 0.0)
                .easing(EASE_OUT),
        ];
        const BOTTOM: &[Beat] = &[
            Beat::new(0.0).opacity(0.0).translate(0.0, 6.0),
            Beat::new(0.18)
                .opacity(1.0)
                .translate(0.0, 0.0)
                .easing(EASE_OUT),
        ];
        let base = el
            .transition(Transition::opacity())
            .transition_motion(Anim::INSTANT, self.exit())
            .mount_whole();
        if self.is_reduced() {
            base
        } else {
            base.sequence(Sequence::new(if from_top { TOP } else { BOTTOM }))
        }
    }
}

/// Velocity-preserving, retargetable 1D spring helper backed by `rune_motion::Animated<f32>`.
///
/// Honors [`MotionPolicy::is_reduced`] by snapping immediately with zero velocity, while normal
/// and Fluid modes inherit instantaneous velocity across mid-flight target changes and gesture
/// handoffs.
#[derive(Clone, Copy, Debug)]
pub struct RetargetableSpring {
    inner: Animated<f32>,
    spring: Spring,
}

impl RetargetableSpring {
    pub fn new(initial: f32, spring: Spring) -> Self {
        Self {
            inner: Animated::new(initial),
            spring,
        }
    }

    /// Immediately jumps to `value` with zero velocity.
    #[inline]
    pub fn snap(&mut self, value: f32) {
        self.inner.set(value);
    }

    /// Animates toward `target` at time `now` (in seconds), inheriting current velocity.
    /// Snaps immediately when `policy.is_reduced()`.
    pub fn animate_to(&mut self, target: f32, policy: MotionPolicy, now: f64) {
        if policy.is_reduced() {
            self.inner.set(target);
            return;
        }
        self.inner.animate_to(target, self.spring, now);
    }

    /// Replaces the spring parameters and retargets toward `target`, preserving instantaneous velocity.
    pub fn animate_with(&mut self, target: f32, spring: Spring, policy: MotionPolicy, now: f64) {
        self.spring = spring;
        self.animate_to(target, policy, now);
    }

    /// Retargets mid-flight toward `target`, inheriting exact position and velocity at `now`.
    pub fn retarget(&mut self, target: f32, policy: MotionPolicy, now: f64) {
        if policy.is_reduced() {
            self.inner.set(target);
            return;
        }
        if self.inner.is_settled(now) {
            self.inner.animate_to(target, self.spring, now);
        } else {
            self.inner.retarget(target, now);
        }
    }

    /// Hands off an interactive gesture release with explicit initial `velocity` toward `target`.
    pub fn release(&mut self, velocity: f32, target: f32, policy: MotionPolicy, now: f64) {
        if policy.is_reduced() {
            self.inner.set(target);
            return;
        }
        self.inner.release(velocity, target, self.spring, now);
    }

    #[inline]
    pub fn sample(&self, now: f64) -> f32 {
        self.inner.sample(now)
    }

    #[inline]
    pub fn velocity(&self, now: f64) -> f32 {
        self.inner.velocity(now)
    }

    #[inline]
    pub fn target(&self) -> f32 {
        self.inner.target()
    }

    #[inline]
    pub fn is_settled(&self, now: f64) -> bool {
        self.inner.is_settled(now)
    }

    #[inline]
    pub fn settle_time(&self) -> f64 {
        self.inner.settle_time()
    }
}
