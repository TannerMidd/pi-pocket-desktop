use super::*;
use crate::worker::BackendCommand;
use pp_protocol::types::{ModelRef, ModelSummary};
use pp_state::{AppAction, MotionPref};
use rune::{Ime, Key, KeyEvent, Mods};

const CHIP: &str = "composer-model-chip";
const PANEL: &str = "quick-model-picker";

fn settle(rt: &mut Runtime<DesktopState>) {
    for _ in 0..20 {
        rt.frame(FRAME_SECS);
    }
}

fn key(rt: &mut Runtime<DesktopState>, key: Key) {
    rt.key(KeyEvent {
        key,
        mods: Mods::NONE,
    });
    rt.frame(FRAME_SECS);
}

pub(super) fn catalog(
    history: u64,
    light: bool,
    motion: MotionPref,
) -> (
    Runtime<DesktopState>,
    mpsc::Sender<BackendEvent>,
    ViewPayload,
) {
    let (mut rt, tx, mut base) = stream_runtime(history);
    rt.update(|s, _| {
        s.app.motion = motion;
        let palette = if light { "pocket-light" } else { "tokyo-night" };
        s.app.palette_index = pp_state::palette_by_id(palette).unwrap().0;
        s.theme_id = palette.into();
        s.app.user.role = "owner".into();
        s.app.favorite_models.clear();
        s.app.models = (0..200)
            .map(|i| ModelSummary {
                provider: "bench".into(),
                id: format!("m{i:03}"),
                name: format!("Model {i:03}"),
                context_window: 128000,
                reasoning: false,
                images: true,
                levels: vec![],
                scoped: Some(true),
                sign_in: None,
            })
            .collect();
        let room = s.app.rooms.get_mut(&101).unwrap();
        room.agent.model = Some(ModelRef {
            provider: "bench".into(),
            model_id: "m000".into(),
        });
        room.agent.model_name = Some("Model 000".into());
        room.agent.thinking_level = "off".into();
        base.agent = room.agent.clone();
    });
    settle(&mut rt);
    (rt, tx, base)
}

#[test]
fn picker_stream_preserves_draft_ime_selection_anchor_and_focus() {
    for (light, motion) in [(true, MotionPref::Reduced), (false, MotionPref::Full)] {
        let (mut rt, tx, base) = catalog(120, light, motion);
        let (out, mut commands) = tokio::sync::mpsc::unbounded_channel();
        rt.click_by_role_in("composer-card", "textbox", "Steer or queue a follow-up…");
        rt.frame(FRAME_SECS);
        rt.update(|s, _| {
            s.cmd_tx = Some(out);
            s.composer_edit.replace_text("draft here");
            s.composer_edit.set_caret(6);
        });
        settle(&mut rt);
        assert!(rt.state.composer_edit.focused);
        rt.ime(Ime::Preedit("とう".into(), Some((6, 6)), vec![]));
        tx.send(view_delta(&base, 0)).unwrap();
        rt.frame(FRAME_SECS);
        assert_eq!(rt.state.composer_edit.preedit().unwrap().0, "とう");
        assert_eq!(rt.state.composer_edit.text, "draft here");
        rt.ime(Ime::Commit("東京".into()));
        rt.frame(FRAME_SECS);
        rt.update(|s, tx| {
            s.composer_edit.set_selection(6, 12);
            tx.release_stick_bottom("primary-scroll");
            tx.scroll_to_instant("primary-scroll", 0.0, 350.0);
        });
        settle(&mut rt);
        let before = rt.scroll_offset_f64("primary-scroll").unwrap().1;
        assert_eq!(rt.scroll_pinned("primary-scroll"), Some(false));
        assert!(before > 0.0);
        // Runtime::click first runs settle_all, which re-pins stick-bottom viewports.
        // Use the same pointer events as the window to preserve the reader's position.
        let [x, y, w, h] = rect_of(&rt, CHIP);
        let (x, y) = (x + w * 0.5, y + h * 0.5);
        rt.pointer_move(x, y);
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        settle(&mut rt);
        let design = crate::theme_kit::build_kit_cached_for_state(&rt.state);
        let d = design.ext::<pp_design::DesignTokens>();
        assert_eq!(d.is_light, light);
        assert_eq!(
            d.motion.level == pp_design::MotionLevel::Reduced,
            motion == MotionPref::Reduced
        );
        let [x, y, w, h] = rect_of(&rt, PANEL);
        let [cx, cy, _, _] = rect_of(&rt, CHIP);
        assert!((x - cx).abs() < 1.0 && (cy - y - h - 6.0).abs() < 1.0);
        assert!((w - 344.0).abs() < 1.0);
        let opened = rt.scroll_offset_f64("primary-scroll").unwrap().1;
        let rows = rt.state.transcript_inputs.rows.get();
        let columns = rt.state.transcript_inputs.columns.get();
        rt.ime(Ime::Preedit("19".into(), Some((2, 2)), vec![]));
        for i in 1..21 {
            tx.send(view_delta(&base, i)).unwrap();
            rt.frame(FRAME_SECS);
        }
        assert_eq!(
            rt.state
                .model_picker
                .as_ref()
                .unwrap()
                .filter
                .preedit()
                .unwrap()
                .0,
            "19"
        );
        assert_eq!(rt.state.transcript_inputs.rows.get(), rows);
        assert_eq!(rt.state.transcript_inputs.columns.get(), columns);
        let after = rect_of(&rt, PANEL);
        assert!(
            [x, y, w, h]
                .into_iter()
                .zip(after)
                .all(|(a, b)| (a - b).abs() < 1.0)
        );
        let streamed = rt.scroll_offset_f64("primary-scroll").unwrap().1;
        rt.ime(Ime::Commit("199".into()));
        rt.frame(FRAME_SECS);
        assert!(has_key(&rt, "model-row-bench-m199"));
        key(&mut rt, Key::Enter);
        settle(&mut rt);
        assert!(!has_key(&rt, PANEL));
        assert_eq!(rt.presented_focus_key(), Some(CHIP));
        let mut configured = vec![];
        while let Ok(cmd) = commands.try_recv() {
            if let BackendCommand::App(AppAction::Configure {
                id,
                model: Some(model),
                ..
            }) = cmd
            {
                configured.push((id, model.model_id));
            }
        }
        assert_eq!(configured, vec![(101, "m199".to_string())]);
        let editor = &rt.state.composer_edit;
        assert_eq!(editor.text, "draft 東京here");
        assert_eq!(rt.state.draft_for(101), editor.text);
        assert_eq!((editor.anchor, editor.focus), (6, 12));
        let closed = rt.scroll_offset_f64("primary-scroll").unwrap().1;
        assert!(
            [opened, streamed, closed]
                .into_iter()
                .all(|y| (y - before).abs() < 1.0),
            "{motion:?} offsets: {before} → {opened} → {streamed} → {closed}"
        );
        assert!(!rt.state.app.resync_needed);
    }
}
