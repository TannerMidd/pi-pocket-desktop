use super::*;

fn popup(
    subagent: bool,
    viewport: (f32, f32),
) -> (
    Runtime<DesktopState>,
    mpsc::UnboundedReceiver<BackendCommand>,
) {
    let (mut st, rx) = fixture(
        "owner",
        owner_models(),
        Some(("faux", "m2")),
        "medium",
        None,
    );
    close_model_picker(&mut st);
    let trigger = if subagent {
        st.app.rooms.get_mut(&101).unwrap().header.kind = "subagent".into();
        "topbar-subagent-model-101"
    } else {
        "composer-model-chip"
    };
    let mut rt = run(st, viewport);
    rt.click(trigger);
    settle(&mut rt, 1.0);
    assert!(focus_within(&rt, "model-picker-filter"));
    assert!(find_by_key(&rt, "model-picker-panel").is_none());
    let [x, y, w, h] = rect_of(&rt, "quick-model-picker");
    let [ax, ay, aw, ah] = rect_of(&rt, trigger);
    assert!(x >= 0.0 && x + w <= viewport.0 && y >= 0.0 && y + h <= viewport.1);
    assert!(w <= 360.0 && h < 440.0);
    // In line with the left edge of its button, or with the right edge near the window's side.
    let right = (x + w - ax - aw).abs() < 1.0;
    assert!((x - ax).abs() < 1.0 || right, "{x} {w} {ax} {aw}");
    let gap = if subagent { y - ay - ah } else { ay - y - h };
    assert!((5.0..=7.0).contains(&gap), "gap {gap}");
    assert!(rect_of(&rt, "model-row-faux-m2")[1] < rect_of(&rt, "model-row-faux-m1")[1]);
    (rt, rx)
}

#[test]
fn anchored_menu_escape_cancels_and_restores_focus() {
    for subagent in [false, true] {
        for size in [(1920.0, 1080.0), (860.0, 560.0)] {
            let (mut rt, mut rx) = popup(subagent, size);
            let issues: Vec<_> = rt
                .a11y_audit()
                .into_iter()
                .filter(|i| {
                    i.key.as_deref().is_some_and(|k| {
                        k.starts_with("quick-model-")
                            || k.starts_with("model-")
                            || k.starts_with("think-lvl-")
                    })
                })
                .collect();
            assert!(issues.is_empty(), "{issues:#?}");
            let mut clock = 2.0;
            press(&mut rt, Key::Down, Mods::NONE, &mut clock);
            press(&mut rt, Key::Text("]".into()), Mods::NONE, &mut clock);
            let view = derive_view(&rt.state);
            assert_eq!(view.candidate.unwrap().id, "m1");
            assert_eq!(view.level.as_deref(), Some("high"));
            press(&mut rt, Key::Escape, Mods::NONE, &mut clock);
            assert!(rt.state.app.active_modal.is_none());
            let trigger = if subagent {
                "topbar-subagent-model-101"
            } else {
                "composer-model-chip"
            };
            assert_eq!(focus_key(&rt).as_deref(), Some(trigger));
            assert!(drain(&mut rx).is_empty());
        }
    }
}

#[test]
fn filter_enter_and_refetch_only_apply_a_visible_match() {
    let (mut rt, mut rx) = popup(false, (860.0, 560.0));
    let mut clock = 2.0;
    press(
        &mut rt,
        Key::Text("faux alpha".into()),
        Mods::NONE,
        &mut clock,
    );
    assert_eq!(derive_view(&rt.state).candidate.unwrap().id, "m1");
    rt.update(|st, _| st.app.models.retain(|m| m.id != "m1"));
    settle(&mut rt, 3.0);
    clock = 4.0;
    press(&mut rt, Key::Enter, Mods::NONE, &mut clock);
    assert!(rt.state.model_picker.is_some());
    assert!(drain(&mut rx).is_empty());
    rt.update(|st, _| st.app.models = owner_models());
    settle(&mut rt, 5.0);
    clock = 6.0;
    press(&mut rt, Key::Text("]".into()), Mods::NONE, &mut clock);
    press(&mut rt, Key::Enter, Mods::NONE, &mut clock);
    assert!(rt.state.model_picker.is_none());
    let cmds = drain(&mut rx);
    assert!(
        matches!(&cmds[..], [BackendCommand::App(AppAction::Configure {
        id: 101, model: Some(m), thinking_level: Some(level), cwd: None,
    })] if m.model_id == "m1" && level == "high"),
        "{cmds:?}"
    );
}

#[test]
fn click_model_or_thinking_applies_once_to_the_active_room() {
    for (subagent, key) in [(true, "model-row-acme-plain"), (false, "think-lvl-high")] {
        let (mut rt, mut rx) = popup(subagent, (1920.0, 1080.0));
        rt.click(key);
        settle(&mut rt, 2.0);
        assert!(rt.state.model_picker.is_none());
        let cmds = drain(&mut rx);
        let [
            BackendCommand::App(AppAction::Configure {
                id: 101,
                model,
                thinking_level,
                cwd: None,
            }),
        ] = &cmds[..]
        else {
            panic!("{cmds:?}");
        };
        assert_eq!(
            model.as_ref().map(|m| m.model_id.as_str()),
            subagent.then_some("plain")
        );
        assert_eq!(thinking_level.as_deref(), (!subagent).then_some("high"));
    }
}

#[test]
fn scoped_menu_keeps_the_current_model_visible_and_supports_tab() {
    let mut models = owner_models();
    models[1].scoped = Some(false);
    let (mut st, mut rx) = fixture("owner", models, Some(("faux", "m2")), "medium", None);
    close_model_picker(&mut st);
    let mut rt = run(st, (860.0, 560.0));
    rt.click("composer-model-chip");
    settle(&mut rt, 1.0);
    assert_eq!(derive_view(&rt.state).scope, PickerScope::All);
    assert!(find_by_key(&rt, "model-row-faux-m2").is_some());
    let mut clock = 2.0;
    press(&mut rt, Key::Tab, Mods::NONE, &mut clock);
    assert_eq!(focus_key(&rt).as_deref(), Some("model-picker-refresh"));
    rt.click("quick-model-scoped");
    settle(&mut rt, 3.0);
    let view = derive_view(&rt.state);
    assert_eq!(view.scope, PickerScope::Scoped);
    assert_eq!(view.candidate.unwrap().id, "m1");
    assert!(find_by_key(&rt, "model-row-faux-m2").is_none());
    assert!(drain(&mut rx).is_empty());
}

#[test]
fn compare_and_mod_m_expand_without_dispatching() {
    for shortcut in [false, true] {
        let (mut rt, mut rx) = popup(false, (1920.0, 1080.0));
        let mut clock = 2.0;
        press(&mut rt, Key::Text("alpha".into()), Mods::NONE, &mut clock);
        if shortcut {
            rt.update(|st, tx| {
                assert!(crate::keys::on_key(
                    st,
                    &KeyEvent {
                        key: Key::Text("m".into()),
                        mods: Mods::CMD
                    },
                    tx
                ));
            });
        } else {
            rt.click("quick-model-compare");
        }
        settle(&mut rt, 3.0);
        assert!(find_by_key(&rt, "quick-model-picker").is_none());
        assert!(find_by_key(&rt, "model-picker-body").is_some());
        assert!(focus_within(&rt, "model-picker-filter"));
        let view = derive_view(&rt.state);
        assert_eq!(view.filter_text, "alpha");
        assert_eq!(view.candidate.unwrap().id, "m1");
        assert!(drain(&mut rx).is_empty());
    }
}
