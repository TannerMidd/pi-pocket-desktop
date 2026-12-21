use pp_protocol::types::DesignVersionMeta;
use pp_state::InspectorTab;
use rune::{Cx, Env, Runtime};

use super::*;
use crate::theme_kit::build_kit_cached_for_state;
use crate::ui::design::render_design_studio;

fn studio(s: &DesktopState, _: &mut Cx<DesktopState>) -> El {
    render_design_studio(s, &build_kit_cached_for_state(s))
}

#[test]
fn presentation_takes_focus_navigates_and_returns_to_the_deck() {
    let mut s = DesktopState::new_with_demo(None, None, true);
    s.apply_scene("chat");
    s.app.inspector = InspectorTab::Design;
    let id = s.app.active_session.unwrap();
    let deck = DesignArtifactSummary {
        id: "pitch".into(),
        title: "Pitch".into(),
        kind: "deck".into(),
        group: None,
        versions: vec![DesignVersionMeta {
            version: 1,
            size: 2048,
            created_at: 1,
            restored_from: None,
        }],
    };
    s.design.selected_artifact = Some(deck.id.clone());
    s.design.selected_version = Some(1);
    s.design.deck_slide = 2;
    s.design
        .deck_slide_count_by_key
        .insert((id, deck.id.clone(), 1), 4);
    s.design.artifacts_by_room.insert(id, vec![deck]);
    let mut rt = Runtime::new(s, studio, (800.0, 1400.0), Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(0.5);
    rt.click(TRIGGER);
    rt.frame(1.0);
    assert_eq!(rt.presented_focus_key(), Some(STAGE));
    assert_eq!(rt.state.design.deck_slide, 2);
    rt.click("design-present-prev");
    rt.frame(1.5);
    assert_eq!(rt.state.design.deck_slide, 1);
    rt.click("design-present-next");
    rt.frame(2.0);
    assert_eq!(rt.state.design.deck_slide, 2);
    let mut clock = 2.0;
    for (key, expected) in [
        (Key::End, 4),
        (Key::Right, 4),
        (Key::Left, 3),
        (Key::Home, 1),
        (Key::Left, 1),
        (Key::Text(" ".into()), 2),
        (Key::Right, 3),
        (Key::Escape, 3),
    ] {
        rt.key(KeyEvent {
            key,
            mods: Mods::NONE,
        });
        clock += 0.1;
        rt.frame(clock);
        assert_eq!(rt.state.design.deck_slide, expected);
    }
    assert!(!rt.state.design.render.present);
    assert_eq!(rt.presented_focus_key(), Some(TRIGGER));
    rt.click(TRIGGER);
    rt.frame(3.5);
    rt.click("design-present-exit");
    rt.frame(4.0);
    assert!(!rt.state.design.render.present);
    assert_eq!(rt.state.design.deck_slide, 3);
}
