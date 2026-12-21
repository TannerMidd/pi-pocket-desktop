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
    let [ax, ay, _, ah] = rect_of(&rt, trigger);
    assert!(x >= 0.0 && x + w <= viewport.0 && y >= 0.0 && y + h <= viewport.1);
    assert!(w <= 360.0 && h < 440.0 && (x - ax).abs() < 1.0);
    let gap = if subagent { y - ay - ah } else { ay - y - h };
    assert!((5.0..=7.0).contains(&gap), "gap {gap}");
    assert!(rect_of(&rt, "model-row-faux-m2")[1] < rect_of(&rt, "model-row-faux-m1")[1]);
    (rt, rx)
}

fn large_popup(
    subagent: bool,
) -> (
    Runtime<DesktopState>,
    mpsc::UnboundedReceiver<BackendCommand>,
) {
    let models = (0..400)
        .map(|i| {
            model(
                "catalog",
                &format!("m{i:03}"),
                &format!("Model {i:03}"),
                false,
                &[],
                Some(true),
                Some(i == 399),
            )
        })
        .collect();
    let (mut st, rx) = fixture("owner", models, Some(("catalog", "m200")), "off", None);
    close_model_picker(&mut st);
    st.app.favorite_models.insert("catalog/m300".into());
    let trigger = if subagent {
        st.app.rooms.get_mut(&101).unwrap().header.kind = "subagent".into();
        "topbar-subagent-model-101"
    } else {
        "composer-model-chip"
    };
    let mut rt = run(st, (1280.0, 800.0));
    rt.click(trigger);
    settle(&mut rt, 1.0);
    (rt, rx)
}

fn assert_filter_target(rt: &Runtime<DesktopState>, key: &str) {
    fn active(node: &serde_json::Value) -> Option<&str> {
        if node["states"]
            .as_array()
            .is_some_and(|states| states.iter().any(|s| s == "focused"))
        {
            return node["activeDescendant"].as_str();
        }
        node["children"].as_array()?.iter().find_map(active)
    }
    assert!(focus_within(rt, "model-picker-filter"));
    let tree: serde_json::Value =
        serde_json::from_str(&rt.accessibility_json().to_string()).unwrap();
    assert_eq!(active(&tree), Some(key));
    assert_eq!(find_by_key(rt, key).unwrap().role, "option");
    assert_eq!(
        find_by_key(rt, "model-picker-list").unwrap().role,
        "listbox"
    );
    fn selected(node: &serde_json::Value, keys: &mut Vec<String>) {
        if let Some(id) = node["key"]
            .as_str()
            .filter(|id| id.starts_with("model-row-"))
        {
            let states = node["states"]
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or_default();
            assert!(
                !states
                    .iter()
                    .any(|state| state == "checked" || state == "unchecked")
            );
            if states.iter().any(|state| state == "selected") {
                keys.push(id.to_owned());
            }
        }
        if let Some(children) = node["children"].as_array() {
            for child in children {
                selected(child, keys);
            }
        }
    }
    let mut keys = Vec::new();
    selected(&tree, &mut keys);
    assert_eq!(keys, [key]);
}

#[test]
fn catalog_refresh_during_press_never_applies_the_replacement() {
    for button in [
        "model-picker-make-default",
        "model-picker-use",
        "think-lvl-high",
        "model-row-faux-m1",
    ] {
        let (mut rt, mut rx) = popup(false, (1920.0, 1080.0));
        if button.starts_with("model-picker-") {
            rt.click("quick-model-compare");
            settle(&mut rt, 2.0);
        }
        if button != "model-row-faux-m1" {
            rt.update(|s, _| {
                inspect_candidate(
                    s,
                    ModelKey {
                        provider: "faux".into(),
                        id: "m1".into(),
                    },
                )
            });
            settle(&mut rt, 3.0);
        }
        let [x, y, w, h] = rect_of(&rt, button);
        let (x, y) = (x + w * 0.5, y + h * 0.5);
        rt.pointer_down(x, y);
        rt.frame(0.016);
        rt.update(|s, _| s.app.models.retain(|m| m.id != "m1"));
        settle(&mut rt, 4.0);
        assert_eq!(derive_view(&rt.state).candidate.unwrap().id, "m2");
        rt.pointer_up(x, y);
        settle(&mut rt, 5.0);
        assert!(drain(&mut rx).is_empty(), "{button} applied a replacement");
        assert!(
            rt.state.model_picker.is_some(),
            "{button} closed the picker"
        );
        if button == "model-picker-make-default" {
            rt.click(button);
            settle(&mut rt, 6.0);
            assert!(
                matches!(drain(&mut rx).as_slice(), [BackendCommand::App(AppAction::UpdateServerSetting { key, .. })] if key == "defaultModel")
            );
        }
    }
}

#[test]
fn large_catalog_windows_rows_but_keeps_the_filter_target_mounted() {
    let (mut rt, mut rx) = large_popup(false);
    let current = "model-row-catalog-m200";
    let favorite = "model-row-catalog-m300";
    assert_filter_target(&rt, current);
    assert!(rect_of(&rt, current)[1] < rect_of(&rt, favorite)[1]);
    assert!(rect_of(&rt, favorite)[1] < rect_of(&rt, "model-row-catalog-m000")[1]);
    assert!(find_by_key(&rt, "model-row-catalog-m399").is_none());
    let mounted = rt
        .elements()
        .iter()
        .filter(|e| !e.exiting && e.role == "option")
        .count();
    assert!((3..40).contains(&mounted), "mounted {mounted} options");
    rt.update(|_, tx| tx.scroll_to_bottom_instant("model-picker-scroll"));
    settle(&mut rt, 2.0);
    assert_filter_target(&rt, current);
    assert!(find_by_key(&rt, favorite).is_none());
    assert!(
        texts_under_key(&rt, "model-row-catalog-m399")
            .iter()
            .any(|s| s.contains("Needs sign-in"))
    );
    assert!(drain(&mut rx).is_empty());
}

fn assert_option_position(rt: &Runtime<DesktopState>, key: &str, position: u64, size: u64) {
    fn find<'a>(node: &'a serde_json::Value, key: &str) -> Option<&'a serde_json::Value> {
        if node["key"] == key {
            return Some(node);
        }
        node["children"]
            .as_array()?
            .iter()
            .find_map(|child| find(child, key))
    }
    let tree: serde_json::Value =
        serde_json::from_str(&rt.accessibility_json().to_string()).unwrap();
    let option = find(&tree, key).unwrap_or_else(|| panic!("missing {key}"));
    assert_eq!(option["position"], position, "{key}");
    // Rune puts the position on the option and the total on the ordered-set container.
    let list = find(&tree, "model-picker-list").expect("model listbox");
    assert_eq!(list["setSize"], size, "{key}");
    assert_eq!(
        rt.elements()
            .iter()
            .filter(|e| !e.exiting && e.key.as_deref() == Some(key))
            .count(),
        1,
        "duplicate option {key}"
    );
}

#[test]
fn large_catalog_cancels_held_press_when_same_model_changes_level() {
    let (mut rt, mut rx) = large_popup(false);
    let target = "model-row-catalog-m000";
    rt.update(|s, _| {
        let model = &mut s.app.models[0];
        model.reasoning = true;
        model.levels = vec!["low".into()];
    });
    settle(&mut rt, 2.0);
    assert_filter_target(&rt, "model-row-catalog-m200");
    let [x, y, w, h] = rect_of(&rt, target);
    let (x, y) = (x + w * 0.5, y + h * 0.5);
    rt.pointer_down(x, y);
    rt.frame(0.016);
    rt.update(|s, _| s.app.models[0].levels = vec!["high".into()]);
    settle(&mut rt, 3.0);
    rt.pointer_up(x, y);
    settle(&mut rt, 4.0);
    let commands = drain(&mut rx);
    assert!(commands.is_empty(), "stale press applied {commands:?}");
    assert_filter_target(&rt, "model-row-catalog-m200");

    rt.click(target);
    settle(&mut rt, 5.0);
    let commands = drain(&mut rx);
    assert!(
        matches!(&commands[..], [BackendCommand::App(AppAction::Configure {
            id: 101, model: Some(m), thinking_level: Some(level), ..
        })] if m.model_id == "m000" && level == "high"),
        "fresh click: {commands:?}"
    );
}

#[test]
fn large_catalog_same_length_reorder_keeps_global_positions_and_cancels_held_press() {
    let (mut rt, mut rx) = large_popup(false);
    let current = "model-row-catalog-m200";
    let first = "model-row-catalog-m300";
    let next = "model-row-catalog-m001";
    assert_option_position(&rt, current, 1, 400);
    assert_option_position(&rt, first, 2, 400);
    let [x, y, w, h] = rect_of(&rt, first);
    let (x, y) = (x + w * 0.5, y + h * 0.5);
    rt.pointer_down(x, y);
    rt.frame(0.016);
    rt.update(|s, _| {
        s.app.favorite_models.clear();
        s.app.favorite_models.insert("catalog/m001".into());
    });
    settle(&mut rt, 2.0);
    assert_filter_target(&rt, current);
    assert_option_position(&rt, next, 2, 400);
    assert!(find_by_key(&rt, first).is_none());
    rt.pointer_up(x, y);
    settle(&mut rt, 3.0);
    assert!(drain(&mut rx).is_empty());
    assert_filter_target(&rt, current);
    let mut clock = 4.0;
    press(&mut rt, Key::Up, Mods::NONE, &mut clock);
    settle(&mut rt, clock);
    assert_option_position(&rt, "model-row-catalog-m399", 400, 400);
}

#[test]
fn large_catalog_reuses_streamed_rows_and_invalidates_actual_search_inputs() {
    let (mut rt, _) = large_popup(false);
    let catalog = |s: &DesktopState| build_catalog(s, PickerScope::Scoped, "");
    let initial = catalog(&rt.state);
    rt.update(|s, _| s.now_secs += 1.0);
    settle(&mut rt, 2.0);
    assert!(Rc::ptr_eq(&initial, &catalog(&rt.state)));
    rt.update(|s, _| s.app.models[399].name = "Renamed".into());
    let renamed = catalog(&rt.state);
    assert!(!Rc::ptr_eq(&initial, &renamed));
    assert!(Rc::ptr_eq(&renamed, &catalog(&rt.state)));
    rt.update(|s, _| {
        s.app.models[397].scoped = Some(false);
        s.app.favorite_models.insert("catalog/m398".into());
    });
    let refreshed = catalog(&rt.state);
    assert!(!Rc::ptr_eq(&initial, &refreshed));
    assert_eq!(refreshed.entries.len(), 399);
    assert_eq!(refreshed.entries[2].id, "m398");
    let filtered = build_catalog(&rt.state, PickerScope::All, "rENamed cATalog");
    assert_eq!(filtered.entries.len(), 1);
    assert_eq!(filtered.entries[0].id, "m399");
}

#[test]
fn large_catalog_compare_windows_groups_and_reveals_the_roving_choice() {
    let (mut rt, mut rx) = large_popup(false);
    rt.click("quick-model-compare");
    settle(&mut rt, 2.0);
    let mounted = rt
        .elements()
        .iter()
        .filter(|el| !el.exiting && el.role == "option")
        .count();
    assert!((2..50).contains(&mounted), "mounted {mounted} options");
    assert!(find_by_key(&rt, "model-row-catalog-m399").is_none());
    assert!(find_by_key(&rt, "model-row-catalog-m200").is_some());
    // m300 and m000 start groups. m001 has neither a group heading nor the pin.
    assert_option_position(&rt, "model-row-catalog-m001", 3, 400);
    rt.update(|s, tx| show_active(s, tx));
    settle(&mut rt, 3.0);
    assert_eq!(rt.presented_focus_key(), Some("model-row-catalog-m200"));
    let mut clock = 4.0;
    press(&mut rt, Key::Down, Mods::NONE, &mut clock);
    settle(&mut rt, clock);
    assert_eq!(rt.presented_focus_key(), Some("model-row-catalog-m201"));
    assert_option_position(&rt, "model-row-catalog-m201", 203, 400);
    assert_option_position(&rt, "model-row-catalog-m200", 202, 400);
    let [_, y, _, h] = rect_of(&rt, "model-row-catalog-m201");
    let [_, top, _, height] = rect_of(&rt, "model-picker-scroll");
    assert!(y >= top - 1.0 && y + h <= top + height + 1.0);
    assert!(drain(&mut rx).is_empty());
}

#[test]
fn large_catalog_keyboard_wrap_reveals_the_last_option_on_both_anchors() {
    for subagent in [false, true] {
        let (mut rt, mut rx) = large_popup(subagent);
        let mut clock = 2.0;
        for (key, id) in [
            (Key::Up, "m399"),
            (Key::Up, "m398"),
            (Key::Down, "m399"),
            (Key::Down, "m200"),
        ] {
            press(&mut rt, key, Mods::NONE, &mut clock);
            settle(&mut rt, clock);
            clock += 1.0;
            let target = format!("model-row-catalog-{id}");
            assert_filter_target(&rt, &target);
            let [_, y, _, h] = rect_of(&rt, &target);
            let [_, top, _, height] = rect_of(&rt, "model-picker-scroll");
            assert!(
                y >= top - 1.0 && y + h <= top + height + 1.0,
                "{id} at {y}, viewport {top} + {height}"
            );
        }
        assert!(drain(&mut rx).is_empty());
    }
}

#[test]
fn large_catalog_filter_resets_scroll_and_applies_only_the_match() {
    let (mut rt, mut rx) = large_popup(false);
    let mut clock = 2.0;
    press(&mut rt, Key::Up, Mods::NONE, &mut clock);
    press(&mut rt, Key::Text("m1".into()), Mods::NONE, &mut clock);
    assert_filter_target(&rt, "model-row-catalog-m100");
    assert!(rt.scroll_offset_f64("model-picker-scroll").unwrap().1 < 1.0);
    press(&mut rt, Key::Text("75".into()), Mods::NONE, &mut clock);
    assert_filter_target(&rt, "model-row-catalog-m175");
    assert!(find_by_key(&rt, "model-row-catalog-m100").is_none());
    press(&mut rt, Key::Enter, Mods::NONE, &mut clock);
    let commands = drain(&mut rx);
    assert!(
        matches!(&commands[..], [BackendCommand::App(AppAction::Configure {
        id: 101, model: Some(m), ..
    })] if m.provider == "catalog" && m.model_id == "m175"),
        "{commands:?}"
    );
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
    rt.update(|st, _| st.app.models = owner_models().into());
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
