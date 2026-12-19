use pp_state::RoomState;
use rune::{El, row, text};
use rune_kit::Kit;

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;
use crate::ui::sheets_settings::widgets::sheet_button;

/// Renders the full-width `Back to main session` bar above the composer when the active
/// room has a parent session (subagent view), matching Pi Pocket Web's `ParentSessionButton`.
pub(crate) fn render_parent_bar(
    s: &DesktopState,
    room: &RoomState,
    k: &Kit,
    t: &PocketTokens,
) -> Option<El> {
    let parent = room.header.parent.as_ref()?;
    let parent_id = parent.id;
    let parent_title = if parent.title.trim().is_empty() {
        s.app
            .session_by_id(parent_id)
            .map(|sess| sess.display_title().to_string())
            .unwrap_or_else(|| format!("Session #{parent_id}"))
    } else {
        parent.title.clone()
    };

    let accessible_name = format!("Back to main session: {parent_title}");
    let tooltip = format!("Return to {parent_title}");

    let visual = row()
        .key("parent-bar")
        .w_full()
        .min_h(44.0)
        .items_center()
        .gap(8.0)
        .px(12.0)
        .py(8.0)
        .radius(t.r_card)
        .fill(t.card)
        .border(1.0, t.hair)
        .hover_fill(t.card_raised)
        .press_fill(k.c.pressed)
        .help(tooltip)
        .child(icons::svg(&icons::BACK, 16.0, t.brand).a11y_hidden())
        .child(
            text("Back to main session")
                .font(k.ty.small_medium)
                .color(t.brand),
        )
        .child(
            text(parent_title)
                .key("parent-bar-title")
                .font(k.ty.small)
                .color(t.muted)
                .truncate()
                .grow(1.0)
                .fluid()
                .a11y_hidden(),
        );

    Some(sheet_button(
        visual,
        accessible_name,
        false,
        k,
        move |st: &mut DesktopState| {
            st.select_session(parent_id);
        },
    ))
}

#[cfg(test)]
mod tests {
    use pp_protocol::types::{ParentRef, SessionListItem};
    use rune::{Color, Cx, El, Env, Key, KeyEvent, Mods, PaintCommand, Runtime, col};

    use crate::app_state::DesktopState;
    use crate::theme_kit::build_kit_cached_for_state;
    use crate::ui::composer::render_composer;

    fn composer_view(s: &DesktopState, _: &mut Cx<DesktopState>) -> El {
        let k = build_kit_cached_for_state(s);
        let room = s.app.active_room().expect("active demo room");
        col()
            .key("test-parent-bar-root")
            .w_full()
            .child(render_composer(s, room, &k))
    }

    fn color_close(a: Color, b: Color) -> bool {
        (a.r - b.r).abs() < 0.02
            && (a.g - b.g).abs() < 0.02
            && (a.b - b.b).abs() < 0.02
            && (a.a - b.a).abs() < 0.02
    }

    fn has_kit_focus_ring(rt: &mut Runtime<DesktopState>, clock: f64, ring_color: Color) -> bool {
        let snap = rt.frame_snapshot(clock);
        snap.snapshot.commands.iter().any(|cmd| {
            matches!(
                cmd,
                PaintCommand::Outline {
                    width,
                    color,
                    ..
                } if *width > 0.0 && color_close(*color, ring_color)
            )
        })
    }

    fn tab_until_key(rt: &mut Runtime<DesktopState>, target_key: &str, clock: &mut f64) -> bool {
        for _ in 0..40 {
            rt.key(KeyEvent {
                key: Key::Tab,
                mods: Mods::NONE,
            });
            *clock += 0.05;
            rt.frame(*clock);
            if rt.presented_focus_key() == Some(target_key) {
                return true;
            }
        }
        false
    }

    fn a11y_node_has_image_child(tree: &serde_json::Value, key: &str) -> bool {
        fn find_node<'a>(node: &'a serde_json::Value, key: &str) -> Option<&'a serde_json::Value> {
            if node.get("key").and_then(serde_json::Value::as_str) == Some(key) {
                return Some(node);
            }
            node.get("children")
                .and_then(serde_json::Value::as_array)
                .and_then(|kids| kids.iter().find_map(|c| find_node(c, key)))
        }
        fn has_image(node: &serde_json::Value) -> bool {
            if node.get("role").and_then(serde_json::Value::as_str) == Some("image") {
                return true;
            }
            node.get("children")
                .and_then(serde_json::Value::as_array)
                .is_some_and(|kids| kids.iter().any(has_image))
        }
        find_node(tree, key)
            .and_then(|n| n.get("children"))
            .and_then(serde_json::Value::as_array)
            .is_some_and(|kids| kids.iter().any(has_image))
    }

    #[inline(never)]
    fn check_parent_bar_activation(trigger: Key, trigger_name: &str) -> Vec<String> {
        let mut failures = Vec::new();
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        let active_id = st.app.active_session.expect("active session");
        st.app.sessions.push(SessionListItem {
            id: 7,
            title: Some("Main planning session".into()),
            ..SessionListItem::default()
        });
        let room = st.app.rooms.get_mut(&active_id).expect("active room");
        room.header.parent = Some(ParentRef {
            id: 7,
            title: "Main planning session".into(),
        });
        let ring_color = build_kit_cached_for_state(&st).c.border_focus;

        let mut rt = Runtime::new(st, composer_view, (640.0, 400.0), Env::new(true, 1.0));
        let mut clock = 0.0;
        for _ in 0..4 {
            rt.frame(clock);
            clock += 0.25;
        }

        let Some(bar) = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some("parent-bar"))
        else {
            return vec!["X-307: `parent-bar` did not render".into()];
        };
        if bar.role != "button" {
            failures.push(format!("X-307: `parent-bar` role must be `button`, got {:?}", bar.role));
        }
        if !bar.focusable {
            failures.push("X-307: `parent-bar` must be focusable (Tab stop)".into());
        }
        let name = bar.accessible_name.or(bar.label).unwrap_or_default();
        if name != "Back to main session: Main planning session" {
            failures.push(format!("X-307: unexpected `parent-bar` name: {name:?}"));
        }
        if bar.rect[2] < 24.0 || bar.rect[3] < 24.0 {
            failures.push(format!(
                "X-307: `parent-bar` rect {:.1}x{:.1} is smaller than 24x24 pt",
                bar.rect[2], bar.rect[3]
            ));
        }

        let tree: serde_json::Value =
            serde_json::from_str(&rt.accessibility_json().to_string()).expect("valid a11y json");
        if a11y_node_has_image_child(&tree, "parent-bar") {
            failures.push("X-307: `parent-bar` decorative BACK icon must be a11y_hidden".into());
        }

        for issue in rt.a11y_audit() {
            if issue.key.as_deref().is_some_and(|k| k.starts_with("parent-bar")) {
                failures.push(format!(
                    "X-307: `parent-bar` a11y audit issue {:?}: {}",
                    issue.rule, issue.detail
                ));
            }
        }

        if !tab_until_key(&mut rt, "parent-bar", &mut clock) {
            failures.push("X-307: Tab did not reach `parent-bar`".into());
        } else {
            if !has_kit_focus_ring(&mut rt, clock, ring_color) {
                failures.push("X-307: focused `parent-bar` must paint kit focus ring".into());
            }
            rt.key(KeyEvent {
                key: trigger,
                mods: Mods::NONE,
            });
            clock += 0.1;
            rt.frame(clock);
            if rt.state.app.active_session != Some(7) {
                failures.push(format!(
                    "X-307: {trigger_name} on `parent-bar` must switch to parent session 7, got {:?}",
                    rt.state.app.active_session
                ));
            }
        }

        failures
    }

    #[test]
    fn a11y20_x307_parent_bar_is_tab_stop() {
        let mut failures = Vec::new();
        failures.extend(check_parent_bar_activation(Key::Enter, "Return"));
        failures.extend(check_parent_bar_activation(Key::Text(" ".into()), "Space"));
        assert!(
            failures.is_empty(),
            "A11Y-20 X-307 parent-bar failures ({}):\n- {}",
            failures.len(),
            failures.join("\n- ")
        );
    }
}
