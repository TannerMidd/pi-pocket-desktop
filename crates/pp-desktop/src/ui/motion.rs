//! Renderer-owned UI motion. Durations are in seconds.

use std::cell::Cell;

use pp_design::motion::{EASE_EXIT, POPOVER_ENTER, SHEET_ENTER, T_EXIT};
use pp_design::{MotionPolicy, MotionPref as DesignMotionPref};
use pp_state::MotionPref;
use rune::{Anim, Beat, Curve, El, Sequence, Spring, Transition};

use crate::app_state::DesktopState;

#[derive(Default)]
pub(crate) struct WindowUi {
    pub(crate) theme: crate::theme_kit::WindowTheme,
    pub(super) catalog: super::overlays::CatalogCache,
    pub(super) picker_epoch: u64,
    pub(super) selection: super::sidebar::SelectionTrack,
    pub(super) groups: super::sidebar::GroupState,
    pub(super) mode_menu: MenuState,
    pub(super) more_menu: MenuState,
    pub(super) mode_menu_fallback: Cell<bool>,
    #[cfg(any(test, feature = "perf"))]
    pub(crate) builds: super::MemoBuilds,
    system_reduced: Cell<bool>,
}

#[derive(Default)]
pub(super) struct MenuState {
    open: Cell<bool>,
    generation: std::rc::Rc<Cell<u64>>,
}

impl MenuState {
    pub(super) fn open(&self) -> bool {
        rune::memo::track_generation(&self.generation);
        self.open.get()
    }

    pub(super) fn set(&self, open: bool) {
        if self.open.replace(open) != open {
            self.generation.set(self.generation.get().wrapping_add(1));
        }
    }
}

pub(crate) use pp_design::motion::EASE_OUT as WEB_EASE_OUT;
#[cfg(test)]
pub(crate) use pp_design::motion::FLUID_SPRING;

const fn resolve(pref: MotionPref, system_reduced: bool) -> MotionPolicy {
    let pref = match pref {
        MotionPref::Auto => DesignMotionPref::Auto,
        MotionPref::Full => DesignMotionPref::Full,
        MotionPref::Fluid => DesignMotionPref::Fluid,
        MotionPref::Reduced => DesignMotionPref::Reduced,
    };
    MotionPolicy::resolve(pref, system_reduced)
}

pub(crate) fn policy(s: &DesktopState) -> MotionPolicy {
    resolve(s.app.motion, s.window_ui.system_reduced.get())
}

// Stateless element builders receive only the current render's values. Poll and event
// handlers read DesktopState, never the last view to run on this thread.
thread_local! {
    static FRAME: Cell<(MotionPref, MotionPolicy)> = const {
        Cell::new((MotionPref::Auto, resolve(MotionPref::Auto, false)))
    };
}

#[must_use = "keep the guard alive until the view has been built"]
pub(super) struct FrameGuard {
    previous: (MotionPref, MotionPolicy),
    _thread: std::marker::PhantomData<std::rc::Rc<()>>,
}

impl Drop for FrameGuard {
    fn drop(&mut self) {
        FRAME.set(self.previous);
    }
}

pub(super) fn follow(s: &DesktopState, system_reduced: bool) -> FrameGuard {
    s.window_ui.system_reduced.set(system_reduced);
    enter(s.app.motion, system_reduced)
}

pub(super) fn enter(pref: MotionPref, system_reduced: bool) -> FrameGuard {
    FrameGuard {
        previous: FRAME.replace((pref, resolve(pref, system_reduced))),
        _thread: std::marker::PhantomData,
    }
}

pub(crate) fn is_reduced(s: &DesktopState) -> bool {
    policy(s).is_reduced()
}

pub(super) fn preference() -> MotionPref {
    FRAME.get().0
}

fn frame_policy() -> MotionPolicy {
    FRAME.get().1
}

pub(super) fn reduced() -> bool {
    frame_policy().is_reduced()
}

pub(super) fn control() -> Spring {
    frame_policy().control_spring()
}

// Both switch tracks have 16 pt of travel inside their padding and border.
pub(super) fn switch_thumb(el: El, on: bool) -> El {
    frame_policy().apply_switch_thumb(el.size(14.0, 14.0), 16.0, on)
}

pub(super) fn meter() -> Anim {
    frame_policy().ease_out(0.18)
}

fn presence(el: El, transition: Transition, enter: f32, exit: f32) -> El {
    let policy = frame_policy();
    if policy.is_reduced() {
        return el.transition(Transition::none()).mount_whole();
    }
    el.transition(transition)
        .transition_motion(policy.ease_out(enter), policy.ease_out(exit))
}

// The outermost removed node owns the exit. Do not add a second entrance to its children.
pub(super) fn layer(el: El) -> El {
    let policy = frame_policy();
    let layer = policy.apply_layer(el);
    if policy.is_fluid() {
        // Unmount on the exit deadline rather than waiting for a spring tail.
        layer.transition_motion(Anim::INSTANT, Curve::tween(T_EXIT, EASE_EXIT))
    } else {
        layer
    }
}

pub(super) fn backdrop(el: El) -> El {
    frame_policy().apply_backdrop(el)
}

pub(super) fn panel(el: El) -> El {
    let policy = frame_policy();
    if policy.is_reduced() {
        return el.transition(Transition::none()).mount_whole();
    }
    let rise = if policy.is_fluid() {
        policy.sheet_spring().into()
    } else {
        policy.ease_out(SHEET_ENTER)
    };
    let mut transition = Transition::scale(0.94).combined(Transition::offset(0.0, 12.0));
    transition.insertion.opacity = 1.0;
    el.transition(transition)
        .transition_motion(rise, policy.exit())
        .enter_in_instant()
}

pub(super) fn menu(el: El, from_y: f32) -> El {
    presence(
        el,
        Transition::offset(0.0, from_y).combined(Transition::opacity()),
        POPOVER_ENTER,
        T_EXIT,
    )
}

pub(super) fn glyph(el: El) -> El {
    presence(el, Transition::opacity(), 0.10, 0.10)
}

// A server update has no input cause. A keyed sequence plays once even on that commit,
// without opting the rest of the window into layout animation.
pub(super) fn loaded(el: El) -> El {
    const FADE: &[Beat] = &[
        Beat::new(0.0).opacity(0.0),
        Beat::new(POPOVER_ENTER as f64)
            .opacity(1.0)
            .easing(WEB_EASE_OUT),
    ];
    let el = el.transition(Transition::none()).mount_whole();
    if reduced() {
        el
    } else {
        el.sequence(Sequence::new(FADE))
    }
}

pub(super) fn notice(el: El, alert: bool) -> El {
    frame_policy().apply_notice(el, alert)
}

pub(super) fn notice_layer(el: El) -> El {
    el.transition(Transition::opacity())
        .transition_motion(Anim::INSTANT, frame_policy().exit())
}

#[cfg(test)]
mod tests {
    use super::*;
    use pp_state::ActiveModal;
    use rune::{Env, Runtime, col, el, row};

    #[test]
    fn window_and_transcript_follow_the_design_motion_policy() {
        use crate::ui::transcript::motion as transcript;
        use pp_design::MotionLevel;

        let mut state = DesktopState::default();
        for (pref, design_pref) in [
            (MotionPref::Auto, DesignMotionPref::Auto),
            (MotionPref::Full, DesignMotionPref::Full),
            (MotionPref::Fluid, DesignMotionPref::Fluid),
            (MotionPref::Reduced, DesignMotionPref::Reduced),
        ] {
            state.app.motion = pref;
            for system in [false, true] {
                let expected = MotionPolicy::resolve(design_pref, system);
                let mode = match expected.level {
                    MotionLevel::Reduced => 0,
                    MotionLevel::Full => 1,
                    MotionLevel::Fluid => 2,
                };
                {
                    let _frame = follow(&state, system);
                    assert_eq!(frame_policy(), expected);
                    assert_eq!(control(), expected.control_spring());
                }
                assert_eq!(policy(&state), expected);
                assert_eq!(transcript::motion_mode_key(&state), mode);
            }
        }
    }

    #[test]
    fn nested_views_restore_motion_and_poll_reads_its_own_window() {
        let mut a = DesktopState::default();
        let mut b = DesktopState::default();
        a.app.motion = MotionPref::Auto;
        b.app.motion = MotionPref::Auto;
        {
            let _outer = follow(&a, true);
            assert!(reduced());
            {
                let _inner = follow(&b, false);
                assert!(!reduced());
                assert!(is_reduced(&a));
            }
            assert!(reduced());
            assert!(!is_reduced(&b));
            {
                let _inner = enter(MotionPref::Fluid, true);
                assert_eq!(preference(), MotionPref::Fluid);
            }
            assert_eq!(preference(), MotionPref::Auto);
        }
        assert!(!reduced());
        assert!(is_reduced(&a));
        assert!(!is_reduced(&b));
    }

    #[test]
    fn dialogs_enter_once_and_restore_the_settled_workspace() {
        for (pref, system, instant) in [
            (MotionPref::Auto, false, false),
            (MotionPref::Auto, true, true),
            (MotionPref::Reduced, false, true),
            (MotionPref::Full, true, false),
            (MotionPref::Fluid, true, false),
        ] {
            let mut st = DesktopState::new_with_demo(None, None, true);
            st.apply_scene("chat");
            st.app.motion = pref;
            let mut rt = Runtime::new(
                st,
                crate::ui::render_root,
                (1200.0, 800.0),
                Env::new(true, 1.0),
            );
            rt.set_system_reduced_motion(system);
            rt.frame(0.0);
            rt.frame(0.6);
            rt.update(|s, tx| {
                s.app.active_modal = Some(ActiveModal::Appearance);
                tx.animated();
            });
            rt.frame(0.0);
            assert_eq!(rt.presented("settings-workspace-panel").unwrap().1, 1.0, "{pref:?}");
            let scrim = rt.presented("settings-workspace-scrim").unwrap().1;
            assert_eq!(scrim > 0.99, instant, "{pref:?} scrim: {scrim}");
            let initial_scale = rt.presented_pose("settings-workspace-panel").unwrap().scale();
            assert!((initial_scale - if instant { 1.0 } else { 0.94 }).abs() < 0.001);
            rt.frame(0.05);
            let panel = rt
                .elements()
                .into_iter()
                .find(|el| el.key.as_deref() == Some("settings-workspace-panel"))
                .unwrap();
            assert_eq!(panel.opacity, 1.0, "{pref:?}");
            if instant {
                assert_eq!(panel.scale, 1.0);
            } else {
                assert!(panel.scale < 1.0, "{pref:?}: scale {}", panel.scale);
            }
            rt.frame(0.6);
            assert_eq!(rt.presented("settings-workspace-panel").unwrap().1, 1.0);
            rt.update(|s, tx| {
                s.app.active_modal = None;
                tx.animated();
            });
            rt.frame(0.0);
            let exiting = |rt: &Runtime<DesktopState>| {
                rt.elements()
                    .iter()
                    .any(|el| el.exiting && el.key.as_deref() == Some("settings-workspace-layer"))
            };
            assert_eq!(exiting(&rt), !instant);
            if !instant {
                rt.frame(0.08);
                let layer = rt
                    .elements()
                    .into_iter()
                    .find(|el| el.exiting && el.key.as_deref() == Some("settings-workspace-layer"))
                    .unwrap();
                assert!(
                    (0.97..1.0).contains(&layer.scale),
                    "{pref:?} {}",
                    layer.scale
                );
                assert!(layer.opacity > 0.0 && layer.opacity < 1.0);
            }
            rt.frame(0.08);
            assert!(!exiting(&rt));
        }
    }

    #[test]
    fn popup_and_control_motion_respect_reduced_and_stop_waking() {
        for pref in [MotionPref::Full, MotionPref::Reduced] {
            let mut rt = Runtime::new(
                (pref, false),
                |&(pref, open), cx| {
                    let _motion = enter(pref, cx.system_reduced_motion());
                    cx.reduced_motion(reduced());
                    let bar = el()
                        .key("meter")
                        .h(8.0)
                        .w(if open { 120.0 } else { 20.0 })
                        .frame_motion(meter());
                    let knob = row().w(30.0).child(switch_thumb(el().key("thumb"), open));
                    let root = col().w_full().h_full().child(bar).child(knob);
                    if !open {
                        return root;
                    }
                    let item = |key| el().key(key).size(100.0, 20.0);
                    root.child(menu(item("menu"), 5.0))
                        .child(panel(item("launcher")))
                        .child(glyph(item("glyph")))
                        .child(loaded(item("preview")))
                        .child(notice(item("toast"), false))
                },
                (300.0, 300.0),
                Env::new(true, 1.0),
            );
            rt.frame(0.0);
            rt.update(|s, tx| {
                s.1 = true;
                tx.animated();
            });
            rt.frame(0.0);
            rt.frame(0.04);
            let instant = pref == MotionPref::Reduced;
            assert_eq!(rt.presented("launcher").unwrap().1, 1.0, "{pref:?}");
            for key in ["menu", "glyph", "preview", "toast"] {
                let opacity = rt.presented(key).unwrap().1;
                assert_eq!(opacity > 0.99, instant, "{pref:?} {key}: {opacity}");
            }
            assert_eq!(rt.presented("meter").unwrap().0[2] > 119.9, instant);
            assert_eq!(rt.presented("thumb").unwrap().0[0] > 15.9, instant);
            assert_eq!(rt.animating(), !instant);
            rt.frame(0.26);
            rt.frame(0.02);
            assert!(
                !rt.animating(),
                "{pref:?}: {:?}",
                rt.elements()
                    .iter()
                    .filter(|el| el.moving)
                    .map(|el| &el.key)
                    .collect::<Vec<_>>()
            );
            assert_eq!(rt.next_wake(), None);
            rt.update(|_, tx| tx.instant());
            rt.frame(0.0);
            assert_eq!(rt.presented("preview").unwrap().1, 1.0);
            assert_eq!(rt.presented("toast").unwrap().1, 1.0);
        }
    }
}
