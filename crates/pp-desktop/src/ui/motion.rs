//! Renderer-owned UI motion. Durations are in seconds.

use std::cell::Cell;

use pp_state::MotionPref;
use rune::{Anim, Beat, Curve, Easing, El, Sequence, Spring, Transition};

pub(crate) const FLUID_SPRING: Spring = Spring::new(0.36, 0.22);

pub(crate) const WEB_EASE_OUT: Easing = Easing::cubic(0.16, 0.72, 0.30, 1.0);
const CONTROL: f32 = 0.12;
const POPUP: f32 = 0.16;
const PANEL: f32 = 0.24;
const EXIT: f32 = 0.14;

thread_local! {
    static SYSTEM_REDUCED: Cell<bool> = const { Cell::new(false) };
    static CURRENT_MOTION: Cell<MotionPref> = const { Cell::new(MotionPref::Auto) };
}

pub(super) fn follow(pref: MotionPref, system_reduced: bool) {
    SYSTEM_REDUCED.set(system_reduced);
    CURRENT_MOTION.set(pref);
}

pub(super) fn is_reduced(pref: MotionPref) -> bool {
    match pref {
        MotionPref::Reduced => true,
        MotionPref::Full | MotionPref::Fluid => false,
        MotionPref::Auto => SYSTEM_REDUCED.get(),
    }
}

pub(crate) fn reduced() -> bool {
    is_reduced(CURRENT_MOTION.get())
}

pub(super) fn ease(seconds: f32) -> Anim {
    if reduced() {
        Anim::INSTANT
    } else {
        Curve::tween(seconds, WEB_EASE_OUT).into()
    }
}

pub(super) fn control() -> Spring {
    if reduced() {
        Spring::NONE
    } else {
        Spring::new(CONTROL, 0.0)
    }
}

// Both switch tracks have 16 pt of travel inside their padding and border.
pub(super) fn switch_thumb(el: El, on: bool) -> El {
    el.size(14.0, 14.0)
        .offset(if on { 16.0 } else { 0.0 }, 0.0)
        .offset_motion(ease(POPUP))
}

pub(super) fn meter() -> Anim {
    ease(0.18)
}

fn presence(el: El, transition: Transition, enter: f32, exit: f32) -> El {
    if reduced() {
        return el.transition(Transition::none()).mount_whole();
    }
    el.transition(transition)
        .transition_motion(ease(enter), ease(exit))
}

// The outermost removed node owns the exit. Do not add a second entrance to its children.
pub(super) fn layer(el: El) -> El {
    if reduced() {
        return el.transition(Transition::none()).mount_whole();
    }
    el.transition(Transition::asymmetric(
        Transition::identity(),
        Transition::scale(0.97).combined(Transition::offset(0.0, 8.0)),
    ))
    .transition_motion(Anim::INSTANT, Curve::tween(EXIT, Easing::EASE_IN))
}

pub(super) fn backdrop(el: El) -> El {
    presence(el, Transition::opacity(), POPUP, EXIT)
}

pub(super) fn panel(el: El) -> El {
    if reduced() {
        return el.transition(Transition::none()).mount_whole();
    }
    let rise = if CURRENT_MOTION.get() == MotionPref::Fluid {
        FLUID_SPRING.into()
    } else {
        ease(PANEL)
    };
    let mut transition = Transition::scale(0.94).combined(Transition::offset(0.0, 12.0));
    transition.insertion.opacity = 1.0;
    el.transition(transition)
        .transition_motion(rise, ease(EXIT))
        .enter_in_instant()
}

pub(super) fn menu(el: El, from_y: f32) -> El {
    presence(
        el,
        Transition::offset(0.0, from_y).combined(Transition::opacity()),
        0.14,
        EXIT,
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
        Beat::new(POPUP as f64).opacity(1.0).easing(WEB_EASE_OUT),
    ];
    let el = el.transition(Transition::none()).mount_whole();
    if reduced() {
        el
    } else {
        el.sequence(Sequence::new(FADE))
    }
}

pub(super) fn notice(el: El, alert: bool) -> El {
    const fn beats(y: f32) -> [Beat; 2] {
        [
            Beat::new(0.0).opacity(0.0).translate(0.0, y),
            Beat::new(0.18)
                .opacity(1.0)
                .translate(0.0, 0.0)
                .easing(WEB_EASE_OUT),
        ]
    }
    const TOP: &[Beat] = &beats(-6.0);
    const BOTTOM: &[Beat] = &beats(6.0);
    let el = notice_layer(el).mount_whole();
    if reduced() {
        el
    } else {
        el.sequence(Sequence::new(if alert { TOP } else { BOTTOM }))
    }
}

pub(super) fn notice_layer(el: El) -> El {
    el.transition(Transition::opacity())
        .transition_motion(Anim::INSTANT, ease(CONTROL))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_state::DesktopState;
    use pp_state::ActiveModal;
    use rune::{Env, Runtime, col, el, row};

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
                    follow(pref, cx.system_reduced_motion());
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
