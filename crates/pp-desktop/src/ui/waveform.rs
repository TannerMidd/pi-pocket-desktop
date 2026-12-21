//! Shared listening status for the session and PiP composers.

use rune::{Anim, Curve, El, el, row, text};
use rune_kit::Kit;

use crate::app_state::{DICTATION_HINT_TEXT, DesktopState};
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;
use crate::ui::motion;

pub(super) fn render(s: &DesktopState, k: &Kit) -> El {
    let Some(waveform) = s.dictation.waveform() else {
        return el();
    };
    let t = k.ext::<PocketTokens>();
    let reduced = motion::is_reduced(s.app.motion);
    let ease = if reduced {
        Anim::INSTANT
    } else {
        Curve::tween(0.065, motion::WEB_EASE_OUT).into()
    };
    let mut bars = row()
        .key("dictation-waveform")
        .size(182.0, 32.0)
        .shrink()
        .min_w(126.0)
        .items_center()
        .justify_between()
        .px(8.0)
        .radius(t.r_control)
        .fill(t.well)
        .border(1.0, t.hair)
        .a11y_hidden();

    // Reduced motion: a four-step meter instead of a scrolling history.
    let steps = usize::from(*waveform.0.last().unwrap()).div_ceil(64);
    let lit = waveform.0.len() * steps / 4;
    for (i, level) in waveform.0.into_iter().enumerate() {
        let height = if reduced {
            if i < lit { 9.0 } else { 3.0 }
        } else {
            3.0 + 21.0 * f32::from(level) / 255.0
        };
        bars = bars.child(
            el().size(3.0, height)
                .radius(1.5)
                .fill(t.brand)
                .frame_motion(ease),
        );
    }

    row()
        .role("status")
        .label(DICTATION_HINT_TEXT)
        .w_full()
        .items_center()
        .gap(10.0)
        .pt(4.0)
        .child(bars)
        .child(
            text(DICTATION_HINT_TEXT)
                .font(k.ty.small)
                .color(t.muted)
                .flow()
                .a11y_hidden(),
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_state::DictationTarget;
    use crate::dictation::Waveform;
    use crate::text_flow::check::{assert_no_horizontal_overflow, rect_of};
    use crate::theme_kit::build_kit_cached_for_state;
    use crate::ui::composer::render_composer;
    use crate::worker::BackendEvent;
    use pp_protocol::types::HushStatus;
    use pp_state::MotionPref;
    use rune::{Env, Runtime, col};

    fn composer(width: f32, pref: MotionPref, system: bool) -> Runtime<DesktopState> {
        let mut state = DesktopState::new_with_demo(None, None, true);
        state.apply_scene("chat");
        state.app.motion = pref;
        let mut status = HushStatus::default();
        status.model.state = "ready".into();
        state.on_hush_status_loaded(status);
        assert!(state.start_dictation(DictationTarget::Session(101)));
        let mut rt = Runtime::new(
            state,
            |s, cx| {
                motion::follow(s.app.motion, cx.system_reduced_motion());
                cx.reduced_motion(motion::reduced());
                let k = build_kit_cached_for_state(s);
                col()
                    .w_full()
                    .child(render_composer(s, s.app.active_room().unwrap(), &k))
            },
            (width, 400.0),
            Env::new(true, 1.0),
        );
        rt.set_system_reduced_motion(system);
        rt.frame(0.0);
        rt.frame(0.5);
        rt
    }

    fn heights(rt: &Runtime<DesktopState>) -> Vec<f32> {
        let elements = rt.elements();
        let Some(index) = elements
            .iter()
            .position(|e| !e.exiting && e.key.as_deref() == Some("dictation-waveform"))
        else {
            return vec![];
        };
        elements
            .iter()
            .filter(|e| !e.exiting && e.parent == Some(index))
            .map(|e| e.rect[3])
            .collect()
    }

    fn update(rt: &mut Runtime<DesktopState>, waveform: Waveform) {
        rt.update(|s, _| {
            s.apply_backend_event(BackendEvent::DictationWaveform {
                session_id: s.dictation.active_session_id().unwrap(),
                waveform,
            });
        });
        rt.frame(0.0);
    }

    #[test]
    fn narrow_composer_shows_a_labeled_history_without_moving_the_toolbar() {
        let mut rt = composer(360.0, MotionPref::Full, false);
        assert_eq!(heights(&rt), vec![3.0; 28]);
        assert!(rt.a11y_json().contains(DICTATION_HINT_TEXT));
        let toolbar = rect_of(&rt, "composer-toolbar");
        let mut wave = Waveform::default();
        wave.0[25..].copy_from_slice(&[60, 128, 255]);
        update(&mut rt, wave);
        rt.frame(0.5);
        let h = heights(&rt);
        assert_eq!(h[24], 3.0);
        assert!(h[24] < h[25] && h[25] < h[26] && h[26] < h[27]);
        assert_eq!(h[27], 24.0);
        assert_eq!(toolbar, rect_of(&rt, "composer-toolbar"));
        assert_no_horizontal_overflow(&rt, "composer-dictation-hint", "listening at 360 pt");
        assert_no_horizontal_overflow(&rt, "composer-toolbar", "listening at 360 pt");
        rt.update(|s, _| s.stop_dictation(false));
        rt.frame(0.0);
        rt.frame(0.5);
        assert!(heights(&rt).is_empty());
        assert!(!rt.a11y_json().contains(DICTATION_HINT_TEXT));
        assert_eq!(rt.next_wake(), None);
    }

    #[test]
    fn reduced_motion_steps_without_scrolling_or_scheduling_wakes() {
        for (pref, system) in [(MotionPref::Reduced, false), (MotionPref::Auto, true)] {
            let mut rt = composer(640.0, pref, system);
            let mut wave = Waveform([255; 28]);
            wave.0[27] = 95;
            update(&mut rt, wave);
            let h = heights(&rt);
            assert_eq!(h[..14], [9.0; 14]);
            assert_eq!(h[14..], [3.0; 14]);
            update(&mut rt, Waveform([115; 28]));
            assert_eq!(heights(&rt), h);
            assert!(!rt.animating());
            assert_eq!(rt.next_wake(), None);
        }
    }
}
