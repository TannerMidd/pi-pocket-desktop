//! OWN-1c: the animated "working" marks of the web app, shared by every place that shows work.
//!
//! - [`WorkingKind::Quadrant`]: web `.state-mark.working` (`web/style.css:8823-8859`): 4 dim
//!   quadrants with 1 lit quadrant that steps clockwise every 0.4 s (1.6 s for the cycle).
//! - [`WorkingKind::Spinner`]: web `.spinner` (`web/style.css:781-830`): the same quadrants on the
//!   line colour, 1 lit quadrant that steps every 0.2 s, from the accent toward the spark.
//! - [`WorkingKind::Pulse`]: web `@keyframes pulse` 1.4 s (`web/style.css:4843-4847`), as on
//!   `.agents-dot.working` and the status line `.background-now .dot`.
//! - [`WorkingKind::LivePulse`]: web `@keyframes live-pulse` 1.8 s (`web/style.css:4600-4619`), the
//!   "Working 46s" line's `.live-dot` (its opacity only, as `LIVE_PULSE` says).
//!
//! Every mark is a Rune `DotCycle` (OWN-1f): dots whose opacity follows a wall-clock `Cycle`.
//! Rune redraws it only on its own steps, on a grid of the app clock that all marks share, with
//! no view rebuild; it arms no wake when the window hides or the mark is out of view. Under the
//! system's reduced-motion setting each dot holds its `still` opacity: the web's reduced-motion
//! pose (the top-left quadrant for the square, the top-right one for the spinner, full opacity
//! for the pulses). The pulse dots carry a soft ring, so a still pulse dot differs in shape from
//! the solid "not read" dot. Every mark is hidden from assistive technology: its owner element
//! says the state in words.
use std::cell::Cell;
use std::sync::LazyLock;

use pp_state::MotionPref;
use rune::{Color, Cycle, DotCycle, DotCycleDot, Easing, El, Shadow, col, el, row};

use crate::theme_kit::PocketTokens;

thread_local! {
    /// Whether this thread draws the marks still: their first step, with no cycle.
    static STILL: Cell<bool> = const { Cell::new(false) };
    /// The app's Appearance motion setting, updated each frame in `ui::render_root` (P-054).
    static MOTION_PREF: Cell<MotionPref> = const { Cell::new(MotionPref::Auto) };
}

/// Applies the user's Appearance motion setting for this frame (P-054).
pub(crate) fn follow_motion(motion: MotionPref) {
    MOTION_PREF.set(motion);
}

/// Makes this thread draw the marks still (`true`) or moving (`false`).
///
/// Test threads draw them still (`DesktopState::new_with_demo`, beside the CIFIX-1 font hook): a
/// headless `Runtime::frame(dt)` runs 1 frame at each wake inside `dt`, and many tests pass the
/// absolute clock as `dt`, so a mark that wakes at 10 Hz would run thousands of frames. The
/// OWN-1c tests turn the motion on again.
#[cfg(test)]
pub(crate) fn draw_still(still: bool) {
    STILL.set(still);
}

/// Whether this thread draws the marks still.
#[cfg(test)]
pub(crate) fn draws_still() -> bool {
    STILL.get()
}

/// Which of the web's working marks to draw.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkingKind {
    /// Session square: 4 quadrants, 1 lit stepping clockwise every 0.4 s, in the given colour.
    Quadrant,
    /// Inline spinner: 4 quadrants, 1 lit stepping clockwise every 0.2 s, accent toward spark.
    Spinner,
    /// Dot that pulses its opacity, 1.4 s, with a soft ring.
    Pulse,
    /// Dot that pulses its opacity, 1.8 s, with a 4 pt soft ring.
    LivePulse,
}

/// Redraw rate of the stepping square (Hz): its picture changes every 0.4 s.
pub const QUADRANT_FPS: f32 = 2.5;
/// Redraw rate of the spinner (Hz): its picture changes every 0.2 s.
pub const SPINNER_FPS: f32 = 5.0;
/// Redraw rate of the pulses (Hz). At 10 a second the largest opacity change between 2 frames is
/// 0.20 (`Pulse`, at the steepest point of its 1.4 s curve) and 0.12 (`LivePulse`), on a dot of 6
/// to 8 pt; 20 a second halves them at twice the frames. Its 0.1 s grid holds every 0.4 s and
/// 0.2 s step, so a square or a spinner beside a pulse adds no frame.
pub const PULSE_FPS: f32 = 10.0;

/// Web `--ease-in-out`.
const WEB_EASE_IN_OUT: Easing = Easing::cubic(0.65, 0.05, 0.36, 1.0);
/// Web: `color-mix(in oklab, currentColor 28%, transparent)`, the square's dim quadrants.
const DIM: f32 = 0.28;

// Every mark is a `DotCycle`: dots whose opacity follows a `Cycle` of the wall clock. Rune draws a
// dot cycle at its `fps` on a grid of the app clock (`(floor(clock * fps) + 1) / fps`, and it
// samples the curve on the same grid), so all marks of the same rate are in phase and share 1
// wake, a mark redraws only on its own steps, and on macOS Core Animation can draw it with no app
// wake. A hidden window, a mark out of view and reduced motion arm no wake.

/// 1 lit step out of 4: full opacity for the quarter of the period around phase 0, `off` for the
/// rest. The steps are centred on the samples (`k / 4` of the period), so a sample never lands
/// on an edge.
const fn one_of_four(off: f32) -> [(f32, f32); 6] {
    [
        (0.0, 1.0),
        (0.125, 1.0),
        (0.125, off),
        (0.875, off),
        (0.875, 1.0),
        (1.0, 1.0),
    ]
}

/// The lit dot of a quadrant: drawn in its step, not drawn in the 3 others (the quadrant under it
/// shows).
static STEP_STOPS: [(f32, f32); 6] = one_of_four(0.0);

/// A dot that fills its element's box (`view` 1), lit in step `step` of 4 of a `period`.
const fn step_dot(period: f32, step: u8, stops: &'static [(f32, f32)], fps: f32) -> DotCycleDot {
    let still = if step == 0 { 1.0 } else { stops[2].1 };
    DotCycleDot {
        x: 0.0,
        y: 0.0,
        size: 1.0,
        radius: 0.0,
        still,
        cycle: Some(Cycle {
            period,
            phase: step as f32 / 4.0,
            stops,
            still,
            fps,
        }),
    }
}

/// The square's quadrants in their order: top-left (the web's reduced-motion pose), top-right,
/// bottom-right, bottom-left (clockwise). The web starts the same cycle 1 step earlier, on the
/// bottom-left quadrant; nobody can see the difference.
static QUADRANT_DOTS: [[DotCycleDot; 1]; 4] = [
    [step_dot(1.6, 0, &STEP_STOPS, QUADRANT_FPS)],
    [step_dot(1.6, 1, &STEP_STOPS, QUADRANT_FPS)],
    [step_dot(1.6, 2, &STEP_STOPS, QUADRANT_FPS)],
    [step_dot(1.6, 3, &STEP_STOPS, QUADRANT_FPS)],
];
/// The spinner's quadrants from the first step: top-right (the web's reduced-motion pose),
/// bottom-right, bottom-left, top-left.
static SPINNER_DOTS: [[DotCycleDot; 1]; 4] = [
    [step_dot(0.8, 0, &STEP_STOPS, SPINNER_FPS)],
    [step_dot(0.8, 1, &STEP_STOPS, SPINNER_FPS)],
    [step_dot(0.8, 2, &STEP_STOPS, SPINNER_FPS)],
    [step_dot(0.8, 3, &STEP_STOPS, SPINNER_FPS)],
];

/// The opacity of a pulse that goes from 1 to `low` and back with `ease` in `period` seconds,
/// at each 1 / `PULSE_FPS` s sample.
fn pulse_stops(period: f32, low: f32, ease: Easing) -> Vec<(f32, f32)> {
    let n = (period * PULSE_FPS).round() as u32;
    (0..=n)
        .map(|k| {
            let x = k as f32 / n as f32;
            let v = if x <= 0.5 {
                1.0 + (low - 1.0) * ease.eval(x * 2.0)
            } else {
                low + (1.0 - low) * ease.eval(x * 2.0 - 1.0)
            };
            (x, v)
        })
        .collect()
}

/// A round dot that fills its element's box and pulses its opacity on `stops`.
fn pulse_dot_of(period: f32, stops: &'static [(f32, f32)]) -> [DotCycleDot; 1] {
    [DotCycleDot {
        x: 0.0,
        y: 0.0,
        size: 1.0,
        radius: 0.5,
        still: 1.0,
        cycle: Some(Cycle {
            period,
            phase: 0.0,
            stops,
            still: 1.0,
            fps: PULSE_FPS,
        }),
    }]
}

/// Web `@keyframes pulse { 50% { opacity: 0.35 } }` with the default `ease`, 1.4 s.
static PULSE_STOPS: LazyLock<Vec<(f32, f32)>> =
    LazyLock::new(|| pulse_stops(1.4, 0.35, Easing::EASE));
static PULSE_DOTS: LazyLock<[DotCycleDot; 1]> = LazyLock::new(|| pulse_dot_of(1.4, &PULSE_STOPS));
/// Web `@keyframes live-pulse { 50% { opacity: 0.58; scale: 0.88 } }`, `--ease-in-out`, 1.8 s.
/// The opacity only: on the 8 pt dot the web's scale is 1 pt.
static LIVE_PULSE_STOPS: LazyLock<Vec<(f32, f32)>> =
    LazyLock::new(|| pulse_stops(1.8, 0.58, WEB_EASE_IN_OUT));
static LIVE_PULSE_DOTS: LazyLock<[DotCycleDot; 1]> =
    LazyLock::new(|| pulse_dot_of(1.8, &LIVE_PULSE_STOPS));

/// The same dots, held at their first step (`still`), in a still thread.
fn still_dots(dots: &'static [DotCycleDot; 1]) -> &'static [DotCycleDot] {
    thread_local! {
        static STILL_DOTS: std::cell::RefCell<Vec<(usize, &'static [DotCycleDot])>> =
            const { std::cell::RefCell::new(Vec::new()) };
    }
    let id = dots.as_ptr() as usize;
    STILL_DOTS.with_borrow_mut(|known| {
        if let Some((_, still)) = known.iter().find(|(k, _)| *k == id) {
            return *still;
        }
        let still: &'static [DotCycleDot] = Box::leak(Box::new([DotCycleDot {
            cycle: None,
            ..dots[0]
        }]));
        known.push((id, still));
        still
    })
}

/// `e` drawing `dots` in `color` at `fps`, respecting test stillness and the Appearance
/// motion setting (`Auto` follows OS reduced-motion, `Full` always animates, `Reduced` holds still).
fn animate(e: El, dots: &'static [DotCycleDot; 1], color: Color, fps: f32) -> El {
    let motion = MOTION_PREF.get();
    let (dots, essential): (&'static [DotCycleDot], bool) =
        if STILL.get() || motion == MotionPref::Reduced {
            (still_dots(dots), false)
        } else {
            (
                dots,
                matches!(motion, MotionPref::Full | MotionPref::Fluid),
            )
        };
    e.dot_cycle(DotCycle {
        view: 1.0,
        color,
        fps,
        dots,
        essential,
    })
}

/// The key of the first moving part of a mark: the top-left lit quadrant of
/// [`WorkingKind::Quadrant`], the dot of a pulse. The harness lists marks by it.
pub fn lit_key(key: &str) -> String {
    format!("{key}-lit")
}

/// One of the web's animated working marks, `size` points square, keyed `key`. `color` is the
/// square's or the pulse dot's colour: the desktop draws work in its accent (the web draws the
/// square in the folder's colour); the spinner takes its colours from the theme. Hidden from
/// assistive technology.
pub fn working_mark(kind: WorkingKind, size: f32, color: Color, key: &str, t: &PocketTokens) -> El {
    match kind {
        WorkingKind::Quadrant => quadrant(size, color, key),
        WorkingKind::Spinner => spinner(size, key, t),
        WorkingKind::Pulse => pulse_dot(size, color, (size * 0.25).max(1.5), &PULSE_DOTS, key),
        WorkingKind::LivePulse => pulse_dot(size, color, 4.0, &LIVE_PULSE_DOTS, key),
    }
}

/// The sizes the stepping square comes in.
fn quadrant_size(size: f32) -> f32 {
    if size < 7.5 {
        7.0
    } else if size < 9.0 {
        8.0
    } else if size < 11.0 {
        10.0
    } else {
        12.0
    }
}

/// The key of quadrant `step` (0 top-left, then clockwise) of a square.
fn quadrant_key(key: &str, step: usize) -> String {
    match step {
        0 => lit_key(key),
        _ => format!("{key}-lit-{step}"),
    }
}

fn quadrant(size: f32, color: Color, key: &str) -> El {
    // Quadrants are (size - 1) / 2 points with a 1 point gap, as the web's 8 px square
    // (3.5 + 1 + 3.5). Each dim quadrant holds its lit dot, which fills it in its step: the lit
    // dot has the quadrant's pixels and stays inside its box.
    let size = quadrant_size(size);
    let q = (size - 1.0) / 2.0;
    let dim = color.alpha(color.a * DIM);
    let cell = |step: usize| {
        el().size(q, q).fill(dim).child(animate(
            el().key(quadrant_key(key, step)).size(q, q),
            &QUADRANT_DOTS[step],
            color,
            QUADRANT_FPS,
        ))
    };
    col()
        .key(key.to_string())
        .size(size, size)
        .gap(1.0)
        .clip_rounded(1.5)
        .a11y_hidden()
        .child(row().gap(1.0).child(cell(0)).child(cell(1)))
        .child(row().gap(1.0).child(cell(3)).child(cell(2)))
}

fn spinner(size: f32, key: &str, t: &PocketTokens) -> El {
    // Web: quadrants of `calc(50% - 1px)` with a 2 px gap, at least 11 px.
    let size = size.max(11.0);
    let q = size / 2.0 - 1.0;
    let accent = t.brand;
    let cell = |place: &str, step: usize, lit: Color| {
        el().size(q, q).fill(t.hair_strong).child(animate(
            el().key(format!("{key}-{place}")).size(q, q),
            &SPINNER_DOTS[step],
            lit,
            SPINNER_FPS,
        ))
    };
    col()
        .key(key.to_string())
        .size(size, size)
        .gap(2.0)
        .a11y_hidden()
        .child(
            row()
                .gap(2.0)
                .child(cell("tl", 3, accent.mix(t.spark, 0.33)))
                .child(cell("tr", 0, accent.mix(t.spark, 0.67))),
        )
        .child(
            row()
                .gap(2.0)
                .child(cell("bl", 2, accent))
                .child(cell("br", 1, t.spark)),
        )
}

fn pulse_dot(size: f32, color: Color, ring: f32, dots: &'static [DotCycleDot; 1], key: &str) -> El {
    // The ring stays at its full strength while the dot pulses (the web fades both).
    let dot = el()
        .key(lit_key(key))
        .size(size, size)
        .radius(size / 2.0)
        .box_shadow(Shadow {
            x: 0.0,
            y: 0.0,
            blur: 0.0,
            spread: ring,
            color: color.alpha(color.a * 0.18),
            inset: false,
        });
    el().key(key.to_string())
        .size(size, size)
        .center()
        .a11y_hidden()
        .child(animate(dot, dots, color, PULSE_FPS))
}
#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use rune::{Cx, Env, Runtime};

    struct Probe {
        kind: Option<WorkingKind>,
        size: f32,
        /// With no working mark: draw the solid "not read" dot, or nothing.
        unread: bool,
    }

    thread_local! {
        static TOKENS: PocketTokens = {
            let st = crate::app_state::DesktopState::default();
            *crate::theme_kit::build_kit_cached_for_state(&st).ext::<PocketTokens>()
        };
    }

    /// The theme tokens; the state that gives them makes the thread still, so the motion goes on
    /// again after.
    fn tokens() -> PocketTokens {
        let t = TOKENS.with(|t| *t);
        draw_still(false);
        t
    }

    fn view(s: &Probe, _: &mut Cx<Probe>) -> El {
        let t = tokens();
        let mut root = col().key("probe").size(80.0, 80.0).px(10.0).py(10.0);
        root = match s.kind {
            Some(kind) => root.child(working_mark(kind, s.size, t.brand, "m", &t)),
            // The "not read" mark the rows draw: a solid dot.
            None if s.unread => root.child(
                el().key("m")
                    .size(s.size, s.size)
                    .radius(s.size / 2.0)
                    .fill(t.brand),
            ),
            None => root,
        };
        root
    }

    fn runtime(kind: Option<WorkingKind>, size: f32) -> Runtime<Probe> {
        let mut rt = Runtime::new(
            Probe {
                kind,
                size,
                unread: true,
            },
            view,
            (80.0, 80.0),
            Env::new(true, 1.0),
        );
        rt.check_live_only(false);
        rt.frame(0.0);
        rt
    }

    /// Advances the runtime clock to `at` seconds in 1/60 s frames.
    fn run_to(rt: &mut Runtime<Probe>, at: f64) {
        while rt.clock() + 1e-9 < at {
            let dt = (at - rt.clock()).min(1.0 / 60.0);
            rt.frame(dt);
        }
    }

    /// The strongest alpha drawn exactly on the box of the element `key`: a lit dot draws 1, the
    /// dim quadrant under an unlit one its own alpha.
    pub(crate) fn drawn_alpha<S: 'static>(rt: &Runtime<S>, key: &str) -> f32 {
        let (r, _) = rt
            .presented(key)
            .unwrap_or_else(|| panic!("expected a mark part `{key}`"));
        rt.instances()
            .iter()
            .filter(|q| (0..4).all(|i| (q.rect[i] - r[i]).abs() < 0.6))
            .map(|q| q.fill[3])
            .fold(0.0, f32::max)
    }

    /// Which quadrant of the square `key` is lit: 0 top-left, 1 top-right, 2 bottom-right,
    /// 3 bottom-left; `None` when none or more than 1 is.
    pub(crate) fn lit_step<S: 'static>(rt: &Runtime<S>, key: &str) -> Option<usize> {
        let lit: Vec<usize> = (0..4)
            .filter(|step| drawn_alpha(rt, &quadrant_key(key, *step)) > 0.9)
            .collect();
        (lit.len() == 1).then(|| lit[0])
    }

    /// Which quadrant is lit: 0 top-left, 1 top-right, 2 bottom-right, 3 bottom-left.
    fn lit_quadrant(rt: &Runtime<Probe>) -> usize {
        lit_step(rt, "m").expect("1 lit quadrant")
    }

    #[test]
    fn own1c_quadrant_steps_clockwise_every_0_4_s() {
        let mut rt = runtime(Some(WorkingKind::Quadrant), 8.0);
        let mut seen = Vec::new();
        // 50 ms after each step, so a step that lands on its sample's frame cannot round wrong.
        for at in [0.05, 0.45, 0.85, 1.25, 1.65, 2.05] {
            run_to(&mut rt, at);
            seen.push(lit_quadrant(&rt));
        }
        assert_eq!(
            seen,
            vec![0, 1, 2, 3, 0, 1],
            "web state-quadrant: 1 lit quadrant steps clockwise every 0.4 s (1.6 s a cycle)"
        );
        assert!(
            rt.next_wake().is_some(),
            "the square keeps stepping on its own timer"
        );
        // Steps hold: the lit quadrant does not move inside a step.
        run_to(&mut rt, 2.35);
        assert_eq!(
            lit_quadrant(&rt),
            1,
            "the lit quadrant holds until the next 0.4 s step"
        );
    }

    #[test]
    fn own1c_quadrant_sizes_keep_the_web_geometry() {
        for size in [7.0, 8.0, 10.0, 12.0] {
            let mut rt = runtime(Some(WorkingKind::Quadrant), size);
            run_to(&mut rt, 0.45);
            let (root, _) = rt.presented("m").unwrap();
            let (lit, _) = rt.presented(&quadrant_key("m", 1)).unwrap();
            let q = (size - 1.0) / 2.0;
            assert!(
                (root[2] - size).abs() < 0.01,
                "size {size}: mark is {size} pt"
            );
            assert!(
                (lit[2] - q).abs() < 0.01,
                "size {size}: lit quadrant is {q} pt"
            );
            assert!(
                (lit[0] + lit[2] - (root[0] + root[2])).abs() < 0.01,
                "size {size}: at 0.4 s the lit quadrant fills the top-right corner"
            );
            assert_eq!(lit_quadrant(&rt), 1);
        }
    }

    /// OWN-1f (CC-01): every part of the square is laid out inside the box of its parent, in
    /// every step (before, the lit quadrant was moved by a translate out of the top-left one).
    #[test]
    fn own1f_square_parts_stay_inside_their_parents() {
        let mut rt = runtime(Some(WorkingKind::Quadrant), 10.0);
        for at in [0.05, 0.45, 0.85, 1.25] {
            run_to(&mut rt, at);
            for e in rt.elements().iter().filter(|e| !e.exiting) {
                let Some(parent) = rt
                    .elements()
                    .into_iter()
                    .filter(|p| !p.exiting && e.path.starts_with(&format!("{}/", p.path)))
                    .max_by_key(|p| p.path.len())
                else {
                    continue;
                };
                if !e.path.contains("/m") {
                    continue;
                }
                let (c, p) = (e.rect, parent.rect);
                assert!(
                    c[0] >= p[0] - 0.01
                        && c[1] >= p[1] - 0.01
                        && c[0] + c[2] <= p[0] + p[2] + 0.01
                        && c[1] + c[3] <= p[1] + p[3] + 0.01,
                    "at {at} s `{}` {c:?} is outside `{}` {p:?}",
                    e.path,
                    parent.path
                );
            }
        }
    }

    #[test]
    fn own1c_reduced_motion_holds_the_top_left_quadrant() {
        let mut rt = Runtime::new(
            Probe {
                kind: Some(WorkingKind::Quadrant),
                size: 8.0,
                unread: false,
            },
            view,
            (80.0, 80.0),
            Env::new(true, 1.0),
        );
        rt.set_system_reduced_motion(true);
        rt.frame(0.0);
        for at in [0.05, 0.45, 0.85, 1.25] {
            run_to(&mut rt, at);
            assert_eq!(
                lit_quadrant(&rt),
                0,
                "reduced motion: the top-left quadrant stays lit at {at} s"
            );
        }
        assert!(!rt.animating(), "reduced motion: nothing animates");
        assert_eq!(
            rt.next_wake(),
            None,
            "reduced motion: the mark asks for no wake"
        );
    }

    #[test]
    fn own1c_spinner_lights_one_quadrant_clockwise_every_0_2_s() {
        let mut rt = runtime(Some(WorkingKind::Spinner), 12.0);
        let lit = |rt: &Runtime<Probe>| -> Vec<&'static str> {
            ["tl", "tr", "br", "bl"]
                .into_iter()
                .filter(|p| drawn_alpha(rt, &format!("m-{p}")) > 0.9)
                .collect()
        };
        let mut seen = Vec::new();
        for at in [0.05, 0.25, 0.45, 0.65, 0.85] {
            run_to(&mut rt, at);
            seen.push(lit(&rt));
        }
        assert_eq!(
            seen,
            vec![vec!["tr"], vec!["br"], vec!["bl"], vec!["tl"], vec!["tr"]]
        );

        let mut still = Runtime::new(
            Probe {
                kind: Some(WorkingKind::Spinner),
                size: 12.0,
                unread: false,
            },
            view,
            (80.0, 80.0),
            Env::new(true, 1.0),
        );
        still.set_system_reduced_motion(true);
        still.frame(0.0);
        run_to(&mut still, 0.45);
        assert_eq!(
            lit(&still),
            vec!["tr"],
            "web reduced motion: the spinner's top-right quadrant"
        );
    }

    #[test]
    fn own1c_pulses_follow_the_web_periods() {
        for (kind, period, low) in [
            (WorkingKind::Pulse, 1.4, 0.35),
            (WorkingKind::LivePulse, 1.8, 0.58),
        ] {
            let mut rt = runtime(Some(kind), 8.0);
            run_to(&mut rt, period / 2.0);
            let mid = drawn_alpha(&rt, "m-lit");
            assert!(
                (mid - low).abs() < 0.03,
                "{kind:?}: opacity {low} at half the period, got {mid}"
            );
            run_to(&mut rt, period);
            let end = drawn_alpha(&rt, "m-lit");
            assert!(
                end > 0.97,
                "{kind:?}: back to full opacity after {period} s, got {end}"
            );
        }
    }

    #[test]
    fn own1c_still_pulse_differs_from_the_unread_dot_in_shape() {
        let mut rt = Runtime::new(
            Probe {
                kind: Some(WorkingKind::Pulse),
                size: 7.0,
                unread: false,
            },
            view,
            (80.0, 80.0),
            Env::new(true, 1.0),
        );
        rt.set_system_reduced_motion(true);
        rt.frame(0.0);
        let working = rt.presented_pose("m-lit").expect("pulse dot");
        let unread = runtime(None, 7.0);
        let unread_pose = unread.presented_pose("m").expect("unread dot");
        assert!(
            working.shadows().iter().any(|s| s.spread >= 1.5),
            "a still pulse dot keeps its ring"
        );
        assert!(
            unread_pose.shadows().is_empty(),
            "the unread dot is a plain solid dot"
        );
        // The square is not a dot at all: 4 quadrants.
        let rt = runtime(Some(WorkingKind::Quadrant), 8.0);
        let quads = rt
            .elements()
            .iter()
            .filter(|e| !e.exiting && e.fill.a > 0.0 && e.rect[2] < 4.0)
            .count();
        assert_eq!(quads, 4, "the square has 4 quadrants");
        assert_eq!(lit_step(&rt, "m"), Some(0), "1 of them lit");
    }

    /// A square drawn as this thread draws it (no change to the thread's motion).
    fn still_view(_: &(), _: &mut Cx<()>) -> El {
        let t = TOKENS.with(|t| *t);
        col()
            .size(40.0, 40.0)
            .child(working_mark(WorkingKind::Quadrant, 8.0, t.brand, "m", &t))
    }

    #[test]
    fn own1c_product_threads_move_and_test_threads_hold_the_marks() {
        let product = std::thread::spawn(draws_still).join().unwrap();
        assert!(
            !product,
            "a thread with no test hook draws the marks moving"
        );
        let held = std::thread::spawn(|| {
            let _ = crate::app_state::DesktopState::default();
            draws_still()
        })
        .join()
        .unwrap();
        assert!(held, "a test thread's DesktopState draws the marks still");
        // The still pose is the first beat: the lit quadrant on the top-left, no wake.
        let still = std::thread::spawn(|| {
            TOKENS.with(|_| ());
            draw_still(true);
            let mut rt = Runtime::new((), still_view, (40.0, 40.0), Env::new(true, 1.0));
            rt.frame(0.0);
            rt.frame(0.45);
            (lit_step(&rt, "m") == Some(0), rt.next_wake())
        })
        .join()
        .unwrap();
        assert!(still.0, "a still square lights the top-left quadrant");
        assert_eq!(still.1, None, "a still square asks for no wake");
    }

    #[test]
    fn own1c_marks_are_hidden_from_assistive_technology() {
        let nodes = |rt: &Runtime<Probe>| rt.a11y_json().matches("\"role\"").count();
        let mut empty = runtime(None, 8.0);
        empty.update(|s, _| s.unread = false);
        empty.frame(0.1);
        let baseline = nodes(&empty);
        for kind in [
            WorkingKind::Quadrant,
            WorkingKind::Spinner,
            WorkingKind::Pulse,
            WorkingKind::LivePulse,
        ] {
            let rt = runtime(Some(kind), 8.0);
            assert_eq!(
                nodes(&rt),
                baseline,
                "{kind:?} must add no node to the accessibility tree: {}",
                rt.a11y_json()
            );
        }
    }

    #[test]
    fn own1c_marks_animate_without_rebuilding_the_view() {
        for kind in [
            WorkingKind::Quadrant,
            WorkingKind::Spinner,
            WorkingKind::Pulse,
            WorkingKind::LivePulse,
        ] {
            let mut rt = runtime(Some(kind), 8.0);
            run_to(&mut rt, 0.2);
            let rebuilds = rt.stats.rebuilds;
            let commits = rt.stats.commits;
            run_to(&mut rt, 3.2);
            // A paced track wakes the window on its own timer, at its rate, instead of asking for
            // every display frame (`Runtime::animating`).
            let fps = match kind {
                WorkingKind::Quadrant => QUADRANT_FPS,
                WorkingKind::Spinner => SPINNER_FPS,
                WorkingKind::Pulse | WorkingKind::LivePulse => PULSE_FPS,
            };
            let wake = rt.next_wake().expect("the track asks for its next beat");
            assert!(
                wake.as_secs_f64() <= 1.0 / f64::from(fps) + 1e-6,
                "{kind:?}: next beat within 1/{fps} s, got {wake:?}"
            );
            assert!(
                !rt.animating(),
                "{kind:?}: no display-rate frames, only its own beats"
            );
            assert_eq!(
                rt.stats.rebuilds, rebuilds,
                "{kind:?}: no view rebuild per beat"
            );
            assert_eq!(rt.stats.commits, commits, "{kind:?}: no commit per beat");
        }
    }

    #[test]
    fn own1c_no_mark_no_wake_and_the_animation_stops_with_the_mark() {
        let mut rt = runtime(None, 8.0);
        run_to(&mut rt, 1.0);
        assert!(rt.presented("m").is_some(), "the unread dot shows");
        assert!(!rt.animating(), "no working mark: nothing animates");
        assert_eq!(rt.next_wake(), None, "no working mark: no wake");

        let mut rt = runtime(Some(WorkingKind::Quadrant), 8.0);
        run_to(&mut rt, 1.0);
        assert!(
            rt.next_wake().is_some(),
            "the working mark wakes for its next beat"
        );
        rt.update(|s, _| {
            s.kind = None;
            s.unread = false;
        });
        run_to(&mut rt, 2.0);
        assert!(
            !rt.animating(),
            "the animation stops when the mark goes away"
        );
        assert_eq!(rt.next_wake(), None, "no wake after the mark goes away");
    }

    /// Frames a window host draws in `secs` seconds of the runtime clock: it sleeps until each
    /// `Runtime::next_wake` and draws 1 frame there.
    pub(crate) fn redraws_per_s<S: 'static>(rt: &mut Runtime<S>, secs: f64) -> f64 {
        let end = rt.clock() + secs;
        let mut frames = 0u32;
        while let Some(wake) = rt.next_wake() {
            let dt = wake.as_secs_f64();
            if rt.clock() + dt > end + 1e-9 || frames > 10_000 {
                break;
            }
            rt.frame(dt.max(1e-6));
            frames += 1;
        }
        f64::from(frames) / secs
    }

    /// Several marks in a row, `m0`, `m1`, ...
    struct Many {
        marks: Vec<WorkingKind>,
    }

    fn many_view(s: &Many, _: &mut Cx<Many>) -> El {
        let t = tokens();
        let mut marks = row().key("many").gap(4.0).px(4.0).py(4.0);
        for (i, kind) in s.marks.iter().enumerate() {
            marks = marks.child(working_mark(*kind, 8.0, t.brand, &format!("m{i}"), &t));
        }
        marks
    }

    /// The marks `kinds`, each shown `stagger` seconds after the one before (so each starts in
    /// its own phase), then measured for 8 s.
    fn redraw_rate(kinds: &[WorkingKind], stagger: f64) -> f64 {
        let mut rt = Runtime::new(
            Many { marks: Vec::new() },
            many_view,
            (120.0, 40.0),
            Env::new(true, 1.0),
        );
        rt.check_live_only(false);
        rt.frame(0.0);
        for kind in kinds {
            rt.update(|s, _| s.marks.push(*kind));
            let at = rt.clock() + stagger;
            while rt.clock() + 1e-9 < at {
                rt.frame((at - rt.clock()).min(1.0 / 60.0));
            }
        }
        redraws_per_s(&mut rt, 8.0)
    }

    /// OWN-1f (CC-02): a mark redraws only when its picture changes, and marks share 1 timer.
    /// The square changes every 0.4 s (2.5 a second) and the spinner every 0.2 s (5 a second).
    /// The pulses sample their curve 10 times a second: the 0.1 s grid holds the 0.4 s and the
    /// 0.2 s steps, so a square or a spinner beside a pulse adds no frame.
    #[test]
    fn own1f_each_mark_redraws_only_when_its_picture_changes() {
        use WorkingKind::*;
        let cases: [(&str, &[WorkingKind], f64); 6] = [
            ("1 square", &[Quadrant], 2.5),
            (
                "3 squares, shown at other times",
                &[Quadrant, Quadrant, Quadrant],
                2.5,
            ),
            ("1 spinner", &[Spinner], 5.0),
            (
                "a square and 3 spinners",
                &[Quadrant, Spinner, Spinner, Spinner],
                5.0,
            ),
            ("a square and a pulse", &[Quadrant, Pulse], 10.0),
            (
                "square, spinner, pulse, live pulse",
                &[Quadrant, Spinner, Pulse, LivePulse],
                10.0,
            ),
        ];
        let mut got = Vec::new();
        let mut ok = true;
        for (what, kinds, want) in cases {
            let rate = redraw_rate(kinds, 0.13);
            ok &= (rate - want).abs() <= 0.15;
            got.push(format!("{what}: {rate:.2}/s (want {want})"));
        }
        assert!(ok, "redraws a second: {got:#?}");
    }

    #[test]
    fn own1c_hidden_window_does_not_wake_for_the_mark() {
        let mut rt = runtime(Some(WorkingKind::Quadrant), 8.0);
        run_to(&mut rt, 0.5);
        assert!(rt.next_wake().is_some());
        rt.set_live_visible(false);
        assert_eq!(
            rt.next_wake(),
            None,
            "a hidden window does not wake for a working mark"
        );
    }

    #[test]
    fn par6_p054_motion_pref_auto_full_and_reduced() {
        // Reduced: still and no wake even when system reduced motion is off.
        follow_motion(MotionPref::Reduced);
        let mut rt_red = runtime(Some(WorkingKind::Quadrant), 8.0);
        rt_red.set_system_reduced_motion(false);
        rt_red.frame(0.0);
        rt_red.frame(0.5);
        assert!(
            !rt_red.animating(),
            "MotionPref::Reduced must hold working marks still"
        );
        assert_eq!(
            rt_red.next_wake(),
            None,
            "MotionPref::Reduced must arm no wake"
        );
        assert_eq!(lit_step(&rt_red, "m"), Some(0));

        // Full: animates and arms wakes even when system reduced motion is on.
        follow_motion(MotionPref::Full);
        let mut rt_full = runtime(Some(WorkingKind::Quadrant), 8.0);
        rt_full.set_system_reduced_motion(true);
        run_to(&mut rt_full, 0.5);
        assert!(
            rt_full.next_wake().is_some(),
            "MotionPref::Full must keep arming wakes under system reduced motion"
        );
        assert_eq!(
            lit_step(&rt_full, "m"),
            Some(1),
            "MotionPref::Full must advance quadrant steps under system reduced motion"
        );

        // Auto: follows system reduced motion.
        follow_motion(MotionPref::Auto);
        let mut rt_auto = runtime(Some(WorkingKind::Quadrant), 8.0);
        rt_auto.set_system_reduced_motion(true);
        rt_auto.frame(0.0);
        assert_eq!(
            rt_auto.next_wake(),
            None,
            "MotionPref::Auto must respect system reduced motion"
        );
    }
}
