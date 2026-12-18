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
//! Every mark is a renderer-owned `El::sequence` track: Rune samples it on its own timer at the
//! `fps` below, without a view rebuild, and stops it when the element leaves the tree or the window
//! hides. Under the system's reduced-motion setting a repeating sequence holds its first beat, so
//! the first beat of each mark is the web's reduced-motion pose (the top-left quadrant for the
//! square, the top-right one for the spinner, full opacity for the pulses). The pulse dots carry a
//! soft ring, so a still pulse dot differs in shape from the solid "not read" dot. Every mark is
//! hidden from assistive technology: its owner element says the state in words.
use rune::{Beat, Color, Easing, El, Sequence, Shadow, StepPosition, col, el, row};

use crate::theme_kit::PocketTokens;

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

/// Sample rate of the stepping square (Hz): a step lands at most 0.1 s late.
pub const QUADRANT_FPS: f32 = 10.0;
/// Sample rate of the spinner (Hz): its steps are 0.2 s apart.
pub const SPINNER_FPS: f32 = 20.0;
/// Sample rate of the pulses (Hz).
pub const PULSE_FPS: f32 = 20.0;

const STEP: Easing = Easing::Steps(1, StepPosition::End);
/// Web `--ease-in-out`.
const WEB_EASE_IN_OUT: Easing = Easing::cubic(0.65, 0.05, 0.36, 1.0);

/// The lit quadrant's beats for a square whose quadrants are `step` points apart. The cycle
/// starts on the top-left quadrant, the web's reduced-motion pose, and goes clockwise: top-left,
/// top-right, bottom-right, bottom-left. The web starts the same cycle 1 step earlier, on the
/// bottom-left quadrant; each mark starts its own cycle when it shows, so nobody can see the
/// difference.
const fn quadrant_beats(step: f32) -> [Beat; 5] {
    [
        Beat::new(0.0).translate(0.0, 0.0),
        Beat::new(0.4).translate(step, 0.0).easing(STEP),
        Beat::new(0.8).translate(step, step).easing(STEP),
        Beat::new(1.2).translate(0.0, step).easing(STEP),
        Beat::new(1.6).translate(0.0, 0.0).easing(STEP),
    ]
}

// Quadrants are (size - 1) / 2 points with a 1 point gap, as the web's 8 px square
// (3.5 + 1 + 3.5): the lit one moves (size + 1) / 2 points a step.
static QUAD_7: [Beat; 5] = quadrant_beats(4.0);
static QUAD_8: [Beat; 5] = quadrant_beats(4.5);
static QUAD_10: [Beat; 5] = quadrant_beats(5.5);
static QUAD_12: [Beat; 5] = quadrant_beats(6.5);

/// The sizes the stepping square comes in, with their beats.
fn quadrant_table(size: f32) -> (f32, &'static [Beat]) {
    if size < 7.5 {
        (7.0, &QUAD_7)
    } else if size < 9.0 {
        (8.0, &QUAD_8)
    } else if size < 11.0 {
        (10.0, &QUAD_10)
    } else {
        (12.0, &QUAD_12)
    }
}

// The spinner lights 1 quadrant at a time by opacity, so each quadrant keeps the web's colour for
// its place. Order from the first beat: top-right (the web's reduced-motion pose), bottom-right,
// bottom-left, top-left.
static SPIN_TR: [Beat; 3] = [
    Beat::new(0.0).opacity(1.0),
    Beat::new(0.2).opacity(0.0).easing(STEP),
    Beat::new(0.8).opacity(1.0).easing(STEP),
];
static SPIN_BR: [Beat; 4] = [
    Beat::new(0.0).opacity(0.0),
    Beat::new(0.2).opacity(1.0).easing(STEP),
    Beat::new(0.4).opacity(0.0).easing(STEP),
    Beat::new(0.8).opacity(0.0).easing(Easing::LINEAR),
];
static SPIN_BL: [Beat; 4] = [
    Beat::new(0.0).opacity(0.0),
    Beat::new(0.4).opacity(1.0).easing(STEP),
    Beat::new(0.6).opacity(0.0).easing(STEP),
    Beat::new(0.8).opacity(0.0).easing(Easing::LINEAR),
];
static SPIN_TL: [Beat; 3] = [
    Beat::new(0.0).opacity(0.0),
    Beat::new(0.6).opacity(1.0).easing(STEP),
    Beat::new(0.8).opacity(0.0).easing(STEP),
];

/// Web `@keyframes pulse { 50% { opacity: 0.35 } }` with the default `ease`, 1.4 s.
static PULSE: [Beat; 3] = [
    Beat::new(0.0).opacity(1.0),
    Beat::new(0.7).opacity(0.35).easing(Easing::EASE),
    Beat::new(1.4).opacity(1.0).easing(Easing::EASE),
];

/// Web `@keyframes live-pulse { 50% { opacity: 0.58; scale: 0.88 } }`, `--ease-in-out`, 1.8 s.
/// The opacity only: a scale beat makes Rune draw every display frame (`Runtime::animating`),
/// while an opacity beat stays on the sequence's own 20 Hz timer. On the 8 pt dot the web's
/// scale is 1 pt.
static LIVE_PULSE: [Beat; 3] = [
    Beat::new(0.0).opacity(1.0),
    Beat::new(0.9).opacity(0.58).easing(WEB_EASE_IN_OUT),
    Beat::new(1.8).opacity(1.0).easing(WEB_EASE_IN_OUT),
];

fn repeating(beats: &'static [Beat], fps: f32) -> Sequence {
    Sequence::new(beats).repeating().fps(fps)
}

/// The key of the moving part of a mark: the lit quadrant of [`WorkingKind::Quadrant`], the dot
/// of a pulse. Tests read its presented rectangle and opacity.
pub fn lit_key(key: &str) -> String {
    format!("{key}-lit")
}

/// One of the web's animated working marks, `size` points square, keyed `key` (stable, so the
/// animation keeps its phase while the view rebuilds). `color` is the square's colour (the
/// folder's colour where the web uses `--folder`) or the pulse dot's colour; the spinner takes
/// its colours from the theme. Hidden from assistive technology.
pub fn working_mark(kind: WorkingKind, size: f32, color: Color, key: &str, t: &PocketTokens) -> El {
    match kind {
        WorkingKind::Quadrant => quadrant(size, color, key),
        WorkingKind::Spinner => spinner(size, key, t),
        WorkingKind::Pulse => pulse_dot(size, color, (size * 0.25).max(1.5), &PULSE, key),
        WorkingKind::LivePulse => pulse_dot(size, color, 4.0, &LIVE_PULSE, key),
    }
}

fn quadrant(size: f32, color: Color, key: &str) -> El {
    let (size, beats) = quadrant_table(size);
    let q = (size - 1.0) / 2.0;
    // Web: `color-mix(in oklab, currentColor 28%, transparent)`.
    let dim = color.alpha(color.a * 0.28);
    let cell = || el().size(q, q).fill(dim);
    // The top-left cell holds the lit quadrant, which moves over the others: its row and the
    // cell paint last, so the lit quadrant is never under a dim one.
    let lit = el()
        .key(lit_key(key))
        .size(q, q)
        .fill(color)
        .sequence(repeating(beats, QUADRANT_FPS));
    col()
        .key(key.to_string())
        .size(size, size)
        .gap(1.0)
        .clip_rounded(1.5)
        .a11y_hidden()
        .child(
            row()
                .gap(1.0)
                .paint_order(1)
                .child(cell().paint_order(1).child(lit))
                .child(cell()),
        )
        .child(row().gap(1.0).child(cell()).child(cell()))
}

fn spinner(size: f32, key: &str, t: &PocketTokens) -> El {
    // Web: quadrants of `calc(50% - 1px)` with a 2 px gap, at least 11 px.
    let size = size.max(11.0);
    let q = size / 2.0 - 1.0;
    let accent = t.brand;
    let cell = |place: &str, beats: &'static [Beat], lit: Color| {
        el().size(q, q).fill(t.hair_strong).child(
            el().key(format!("{key}-{place}"))
                .size(q, q)
                .fill(lit)
                .sequence(repeating(beats, SPINNER_FPS)),
        )
    };
    col()
        .key(key.to_string())
        .size(size, size)
        .gap(2.0)
        .a11y_hidden()
        .child(
            row()
                .gap(2.0)
                .child(cell("tl", &SPIN_TL, accent.mix(t.spark, 0.33)))
                .child(cell("tr", &SPIN_TR, accent.mix(t.spark, 0.67))),
        )
        .child(
            row()
                .gap(2.0)
                .child(cell("bl", &SPIN_BL, accent))
                .child(cell("br", &SPIN_BR, t.spark)),
        )
}

fn pulse_dot(size: f32, color: Color, ring: f32, beats: &'static [Beat], key: &str) -> El {
    let fps = PULSE_FPS;
    el().key(key.to_string())
        .size(size, size)
        .center()
        .a11y_hidden()
        .child(
            el().key(lit_key(key))
                .size(size, size)
                .radius(size / 2.0)
                .fill(color)
                .box_shadow(Shadow {
                    x: 0.0,
                    y: 0.0,
                    blur: 0.0,
                    spread: ring,
                    color: color.alpha(color.a * 0.18),
                    inset: false,
                })
                .sequence(repeating(beats, fps)),
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Cx, Env, Runtime};

    struct Probe {
        kind: Option<WorkingKind>,
        size: f32,
        /// With no working mark: draw the solid "not read" dot, or nothing.
        unread: bool,
    }

    fn tokens() -> PocketTokens {
        let st = crate::app_state::DesktopState::default();
        *crate::theme_kit::build_kit_cached_for_state(&st).ext::<PocketTokens>()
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

    /// Which quadrant is lit: 0 top-left, 1 top-right, 2 bottom-right, 3 bottom-left.
    fn lit_quadrant(rt: &Runtime<Probe>) -> usize {
        let (root, _) = rt.presented("m").expect("mark");
        let (lit, _) = rt.presented("m-lit").expect("lit quadrant");
        let right = lit[0] - root[0] > 1.0;
        let bottom = lit[1] - root[1] > 1.0;
        match (right, bottom) {
            (false, false) => 0,
            (true, false) => 1,
            (true, true) => 2,
            (false, true) => 3,
        }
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
            let (lit, _) = rt.presented("m-lit").unwrap();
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
                .filter(|p| {
                    rt.presented(&format!("m-{p}"))
                        .is_some_and(|(_, o)| o > 0.5)
                })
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
            let (_, mid) = rt.presented("m-lit").unwrap();
            assert!(
                (mid - low).abs() < 0.03,
                "{kind:?}: opacity {low} at half the period, got {mid}"
            );
            run_to(&mut rt, period);
            let (_, end) = rt.presented("m-lit").unwrap();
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
        assert!(
            quads >= 5,
            "the square has 4 dim quadrants and the lit one, got {quads}"
        );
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
}
