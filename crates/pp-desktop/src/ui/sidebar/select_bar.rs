
use pp_protocol::types::ConversationId;
use pp_state::{AppAction, Priority, SidebarTab};
use rune::{El, col, el, row, text};
use rune_kit::Kit;

use crate::app_state::DesktopState;
use crate::ext_ui::slots::{run_session_ext_action, session_select_actions};
use crate::theme_kit::PocketTokens;
use crate::ui::boards::can_steer;
use crate::ui::icons;
use crate::ui::sheets_settings::widgets::sheet_button;

use super::groups::mark_group_all_read;
use super::row::clear_selection_anchor;

pub(super) fn render_bulk_select_bar(s: &DesktopState, t: &PocketTokens, k: &Kit) -> El {
    let selected_ids: Vec<ConversationId> = {
        let mut ids: Vec<ConversationId> = s.app.multi_selected.iter().copied().collect();
        ids.sort_unstable();
        ids
    };
    let count = selected_ids.len();
    let in_archived = s.app.sidebar_tab == SidebarTab::Archived;
    let is_session_archived = |id: ConversationId| {
        s.app
            .session_by_id(id)
            .map_or(in_archived, |sess| sess.is_archived())
    };
    let restoring = !selected_ids.is_empty()
        && selected_ids.iter().copied().all(is_session_archived);
    let can_pin_chosen = !selected_ids.is_empty()
        && selected_ids
            .iter()
            .copied()
            .all(|id| !is_session_archived(id));
    let all_pinned = !selected_ids.is_empty()
        && selected_ids
            .iter()
            .all(|id| s.app.pinned_sessions.contains(id));

    let priority = Priority::new(&s.app);
    let unread_ids: Vec<ConversationId> = selected_ids
        .iter()
        .copied()
        .filter(|id| {
            s.app
                .session_by_id(*id)
                .is_some_and(|sess| !sess.is_archived() && priority.unread(sess))
        })
        .collect();

    let action_btn = |key: &'static str,
                      label: &'static str,
                      help: Option<String>,
                      danger: bool,
                      on_click: Box<dyn Fn(&mut DesktopState)>|
     -> El {
        let mut visual = el()
            .key(key)
            .min_h(24.0)
            .px(7.0)
            .py(4.0)
            .center()
            .radius(t.r_row)
            .fill(if danger { t.err_soft } else { t.card_raised })
            .border(
                1.0,
                if danger {
                    t.err.alpha(0.4)
                } else {
                    t.hair_strong
                },
            )
            .hover_fill(if danger {
                t.err.alpha(0.24)
            } else {
                k.c.hover
            })
            .child(
                text(label)
                    .font(k.ty.small_medium)
                    .color(if danger { t.err } else { t.text }),
            );
        if let Some(tip) = help {
            visual = visual.help(tip);
        }
        sheet_button(visual, label, false, k, move |st: &mut DesktopState| {
            on_click(st);
        })
    };

    let mut actions_row = row().w_full().gap(5.0).flex_wrap().items_center();

    if can_steer(s) {
        let ids_archive = selected_ids.clone();
        actions_row = actions_row.child(action_btn(
            "select-bar-archive",
            if restoring { "Unarchive" } else { "Archive" },
            None,
            false,
            Box::new(move |st: &mut DesktopState| {
                let target_archived = !restoring;
                if target_archived {
                    st.record_undo_archive(ids_archive.clone());
                }
                for &id in &ids_archive {
                    st.dispatch(AppAction::UpdateSession {
                        id,
                        title: None,
                        archived: Some(target_archived),
                    });
                }
                st.app.multi_selected.clear();
                clear_selection_anchor(st);
                st.app.sessions_rev = st.app.sessions_rev.wrapping_add(1);
            }),
        ));
    }

    if can_pin_chosen {
        let ids_pin = selected_ids.clone();
        actions_row = actions_row.child(action_btn(
            "select-bar-pin",
            if all_pinned { "Unpin" } else { "Pin" },
            None,
            false,
            Box::new(move |st: &mut DesktopState| {
                if all_pinned {
                    for &id in &ids_pin {
                        st.app.unpin_session(id);
                    }
                } else {
                    for &id in &ids_pin {
                        st.app.pin_session(id);
                    }
                }
                st.app.sessions_rev = st.app.sessions_rev.wrapping_add(1);
                st.save_prefs();
            }),
        ));
    }

    if !unread_ids.is_empty() {
        actions_row = actions_row.child(action_btn(
            "select-bar-mark-read",
            "Mark read",
            None,
            false,
            Box::new(move |st: &mut DesktopState| {
                let had_local_unread = unread_ids
                    .iter()
                    .any(|id| st.app.seen_clock.is_unread(*id));
                mark_group_all_read(st, &unread_ids);
                st.app.multi_selected.clear();
                clear_selection_anchor(st);
                st.app.sessions_rev = st.app.sessions_rev.wrapping_add(1);
                if had_local_unread {
                    st.save_prefs();
                }
            }),
        ));
    }

    // Extension bulk actions (`pocket.sessionAction`, P-013)
    for action in session_select_actions(s) {
        let ids_for_action = selected_ids.clone();
        let kind = action.kind;
        actions_row = actions_row.child(action_btn(
            action.key,
            action.label,
            Some(action.select_bar_tooltip()),
            action.danger,
            Box::new(move |st: &mut DesktopState| {
                st.app.multi_selected.clear();
                clear_selection_anchor(st);
                st.app.sessions_rev = st.app.sessions_rev.wrapping_add(1);
                run_session_ext_action(st, kind, ids_for_action.clone());
            }),
        ));
    }

    col()
        .key("sidebar-select-bar")
        .w_full()
        .px(10.0)
        .py(8.0)
        .gap(7.0)
        .fill(t.card)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.hair_strong)
        .child(
            row()
                .w_full()
                .items_center()
                .justify_between()
                .child(
                    row()
                        .gap(5.0)
                        .items_center()
                        .child(
                            text(count.to_string())
                                .font(k.ty.small_medium)
                                .color(t.brand),
                        )
                        .child(text("selected").font(k.ty.small).color(t.muted)),
                )
                .child(sheet_button(
                    el().key("select-bar-clear")
                        .size(24.0, 24.0)
                        .center()
                        .radius(t.r_row)
                        .hover_fill(t.card_raised)
                        .help("Clear selection")
                        .child(icons::svg(&icons::CLOSE, 12.0, t.muted).a11y_hidden()),
                    "Clear selection",
                    false,
                    k,
                    |st: &mut DesktopState| {
                        st.app.multi_selected.clear();
                        clear_selection_anchor(st);
                        st.app.sessions_rev = st.app.sessions_rev.wrapping_add(1);
                    },
                )),
        )
        .child(actions_row)
}

#[cfg(test)]
mod tests {
    use pp_protocol::types::SessionListItem;
    use pp_state::{Priority, SidebarTab};
    use rune::{Color, Env, Key, KeyEvent, Mods, PaintCommand, Runtime};
    use tokio::sync::mpsc;

    use crate::app_state::DesktopState;
    use crate::text_flow::check::{assert_no_horizontal_overflow, rect_of};
    use crate::theme_kit::build_kit_cached_for_state;
    use crate::ui::sidebar::has_undo_mark_read;
    use crate::worker::BackendCommand;

    fn run(st: DesktopState, viewport: (f32, f32)) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(st, crate::ui::render_root, viewport, Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }
        rt
    }

    fn has_key(rt: &Runtime<DesktopState>, key: &str) -> bool {
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.key.as_deref() == Some(key))
    }

    fn find_el(rt: &Runtime<DesktopState>, key: &str) -> rune::ElementInfo {
        rt.elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("expected element with key `{key}`"))
    }

    fn key_press(rt: &mut Runtime<DesktopState>, key: Key, clock: &mut f64) {
        rt.key(KeyEvent {
            key,
            mods: Mods::NONE,
        });
        *clock += 0.05;
        rt.frame(*clock);
    }

    fn color_close(a: Color, b: Color) -> bool {
        (a.r - b.r).abs() < 1e-3
            && (a.g - b.g).abs() < 1e-3
            && (a.b - b.b).abs() < 1e-3
            && (a.a - b.a).abs() < 1e-3
    }

    fn has_kit_focus_ring(
        rt: &mut Runtime<DesktopState>,
        clock: f64,
        ring_color: Color,
    ) -> bool {
        let snap = rt.frame_snapshot(clock);
        snap.snapshot.commands.iter().any(|cmd| {
            matches!(
                cmd,
                PaintCommand::Outline {
                    width,
                    offset,
                    color,
                    ..
                } if (*width - 2.0).abs() < 0.05
                    && (*offset - 2.0).abs() < 0.05
                    && color_close(*color, ring_color)
            )
        })
    }

    #[inline(never)]
    fn mark_read_narrow_layout_check(sb_w: f32) {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("home");
        st.app.sidebar_folded = false;
        st.app.sidebar_tab = SidebarTab::Priority;
        st.sidebar_pane.set_width(sb_w);
        let now = 1_700_000_000_000u64;
        st.app.sessions = vec![SessionListItem {
            id: 399,
            title: Some("Unread task".into()),
            cwd: "/work/shop-web".into(),
            created_at: now - 5_000,
            updated_at: now - 1_000,
            ended_at: Some(now - 1_000),
            ..SessionListItem::default()
        }];
        st.app.seen_at.clear();
        st.app.multi_selected.insert(399);
        st.app.sessions_rev = st.app.sessions_rev.wrapping_add(1);

        let rt = run(st, (1280.0, 800.0));
        let r = rect_of(&rt, "select-bar-mark-read");
        assert!(
            r[2] > 20.0 && r[3] > 10.0,
            "P-012 sb={sb_w}: Mark read button must have non-zero rect: {r:?}"
        );
        assert_no_horizontal_overflow(
            &rt,
            "sidebar-panel",
            &format!("b326d-select-bar-sb{sb_w}"),
        );
    }

    /// P-012: Select bar shows "Mark read" when any selected non-archived session is unread,
    /// hides it when all selected sessions are already read, marks each selected unread session
    /// seen without ever lowering an existing seen mark (T-10 / T-65), clears local unread marks
    /// and selection, and exposes an accessible keyboard button with focus ring.
    #[test]
    fn b326d_p012_select_bar_mark_read() {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, false);
        st.apply_scene("home");
        st.app.demo_mode = false;
        st.app.user.role = "owner".into();
        st.app.sidebar_folded = false;
        st.app.sidebar_tab = SidebarTab::Priority;
        st.quiet_expanded = true;
        let focus_ring_color = build_kit_cached_for_state(&st).c.border_focus;

        let now = 1_700_000_000_000u64;
        st.app.sessions = vec![
            // 301: finished unseen.
            SessionListItem {
                id: 301,
                title: Some("Finished unseen".into()),
                cwd: "/work/shop-web".into(),
                created_at: now - 5_000,
                updated_at: now - 2_000,
                ended_at: Some(now - 2_000),
                ..SessionListItem::default()
            },
            // 302: newer seen_at from another device + local Mark unread flag (must never lower seen_at).
            SessionListItem {
                id: 302,
                title: Some("Marked unread with newer seen".into()),
                cwd: "/work/shop-web".into(),
                created_at: now - 6_000,
                updated_at: now - 3_000,
                ended_at: Some(now - 3_000),
                ..SessionListItem::default()
            },
            // 303: already read (must remain untouched).
            SessionListItem {
                id: 303,
                title: Some("Already read".into()),
                cwd: "/work/shop-web".into(),
                created_at: now - 7_000,
                updated_at: now - 4_000,
                ended_at: Some(now - 4_000),
                ..SessionListItem::default()
            },
            // 304: unread, NOT selected (must stay unread).
            SessionListItem {
                id: 304,
                title: Some("Other unread".into()),
                cwd: "/work/shop-web".into(),
                created_at: now - 8_000,
                updated_at: now - 1_500,
                ended_at: Some(now - 1_500),
                ..SessionListItem::default()
            },
        ];
        st.app.seen_at.clear();
        st.app.seen_at.insert(302, now + 50_000);
        st.app.seen_clock.set_unread(302, true);
        st.app.seen_at.insert(303, now + 10_000);
        // Start with only the already-read session 303 selected -> Mark read hidden.
        st.app.multi_selected.insert(303);
        st.app.sessions_rev = st.app.sessions_rev.wrapping_add(1);

        let mut rt = run(st, (1280.0, 800.0));
        while rx.try_recv().is_ok() {}
        assert!(
            !has_key(&rt, "select-bar-mark-read"),
            "P-012: Mark read must be hidden when no selected session is unread"
        );

        // Add 301 and 302 to selection -> Mark read appears as an accessible keyboard button.
        rt.state.app.multi_selected.insert(301);
        rt.state.app.multi_selected.insert(302);
        rt.state.app.sessions_rev = rt.state.app.sessions_rev.wrapping_add(1);
        rt.invalidate();
        let mut clock = 2.5;
        rt.frame(clock);

        let btn = find_el(&rt, "select-bar-mark-read");
        assert_eq!(btn.role, "button", "P-012: Mark read must have role button");
        assert!(btn.focusable, "P-012: Mark read must be Tab-focusable");
        assert_eq!(
            btn.accessible_name.as_deref().or(btn.label.as_deref()),
            Some("Mark read"),
            "P-012: Mark read must have accessible name"
        );
        let a11y_issues: Vec<String> = rt
            .a11y_audit()
            .into_iter()
            .filter(|i| i.key.as_deref() == Some("select-bar-mark-read"))
            .map(|i| format!("{:?}: {}", i.rule, i.detail))
            .collect();
        assert!(
            a11y_issues.is_empty(),
            "P-012: Mark read button must have zero a11y issues: {a11y_issues:?}"
        );

        // Tab to Mark read, verify focus ring, activate with Return.
        let mut focused = false;
        for _ in 0..120 {
            key_press(&mut rt, Key::Tab, &mut clock);
            if rt.presented_focus_key() == Some("select-bar-mark-read") {
                focused = true;
                break;
            }
        }
        assert!(focused, "P-012: Tab must reach select-bar-mark-read");
        assert!(
            has_kit_focus_ring(&mut rt, clock, focus_ring_color),
            "P-012: Tab-focused Mark read must paint the kit focus ring"
        );

        key_press(&mut rt, Key::Enter, &mut clock);

        let mut cmds = Vec::new();
        while let Ok(cmd) = rx.try_recv() {
            cmds.push(cmd);
        }

        // 301 is marked seen and sent to server.
        assert!(
            rt.state.app.seen_at.get(&301).copied().unwrap_or(0) >= now - 2_000,
            "P-012: session 301 must have seen_at updated"
        );
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::MarkSeen { items }
                    if items.iter().any(|&(id, ts)| id == 301 && ts >= now - 2_000)
            )),
            "P-012: must send MarkSeen for unread session 301: {cmds:?}"
        );

        // 302 keeps its higher seen_at (T-10 / T-65: never lower a mark) and clears local unread.
        assert_eq!(
            rt.state.app.seen_at.get(&302).copied(),
            Some(now + 50_000),
            "P-012 / T-65: Mark read must never lower an existing newer seen_at"
        );
        assert!(
            !rt.state.app.seen_clock.is_unread(302),
            "P-012: Mark read must clear local unread flag on 302"
        );

        // 303 keeps its higher seen_at untouched.
        assert_eq!(
            rt.state.app.seen_at.get(&303).copied(),
            Some(now + 10_000),
            "P-012 / T-65: already-read session 303 must keep its seen_at"
        );

        let priority = Priority::new(&rt.state.app);
        assert!(
            !priority.unread(rt.state.app.session_by_id(301).unwrap()),
            "P-012: 301 must be read"
        );
        assert!(
            !priority.unread(rt.state.app.session_by_id(302).unwrap()),
            "P-012: 302 must be read"
        );
        assert!(
            priority.unread(rt.state.app.session_by_id(304).unwrap()),
            "P-012: unselected session 304 must stay unread"
        );

        assert!(
            rt.state.app.multi_selected.is_empty(),
            "P-012: Mark read must clear multi_selected"
        );
        assert!(
            !has_key(&rt, "sidebar-select-bar"),
            "P-012: select bar must hide once selection is cleared"
        );
        assert!(
            rt.state
                .app
                .notices
                .iter()
                .any(|n| n.label.as_deref() == Some("Undo") && n.message == "Marked 2 read."),
            "P-012: Mark read must push an Undo notice: {:?}",
            rt.state.app.notices
        );
        assert!(
            has_undo_mark_read(&rt.state),
            "P-012: Undo snapshot must be recorded"
        );

        // Layout check at narrow (220 pt) and standard (320 pt) sidebar widths.
        mark_read_narrow_layout_check(220.0);
        mark_read_narrow_layout_check(320.0);
    }

    #[inline(never)]
    fn t117_assert_archive_visibility(
        role: &str,
        tab: SidebarTab,
        archived: bool,
        expect_visible: bool,
        expect_label: Option<&str>,
        sb_w: f32,
    ) {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("home");
        st.app.user.role = role.into();
        st.app.sidebar_folded = false;
        st.app.sidebar_tab = tab;
        st.sidebar_pane.set_width(sb_w);
        let now = 1_700_000_000_000u64;
        st.app.sessions = vec![SessionListItem {
            id: 401,
            title: Some("Sample session".into()),
            cwd: "/work/shop-web".into(),
            created_at: now - 5_000,
            updated_at: now - 1_000,
            archived: Some(archived),
            ..SessionListItem::default()
        }];
        st.app.multi_selected.insert(401);
        st.app.sessions_rev = st.app.sessions_rev.wrapping_add(1);

        let rt = run(st, (1280.0, 800.0));
        assert!(
            has_key(&rt, "sidebar-select-bar"),
            "X-259: select bar must render when a session is selected"
        );
        assert_eq!(
            has_key(&rt, "select-bar-archive"),
            expect_visible,
            "X-259: role={role:?} tab={tab:?} archived={archived} expected select-bar-archive={expect_visible}"
        );
        if let Some(expected) = expect_label {
            let el = find_el(&rt, "select-bar-archive");
            let name = el
                .accessible_name
                .as_deref()
                .or(el.label.as_deref())
                .unwrap_or_default();
            assert_eq!(
                name, expected,
                "X-259: select-bar-archive label for role={role:?} archived={archived}"
            );
        }
        assert_no_horizontal_overflow(
            &rt,
            "sidebar-panel",
            &format!("t117-x259-archive-{role}-{archived}-sb{sb_w}"),
        );
    }

    /// X-259: Viewers cannot steer, so the select bar hides Archive and Unarchive for them.
    #[test]
    fn t117_x259_viewer_select_bar_has_no_archive() {
        t117_assert_archive_visibility("viewer", SidebarTab::Priority, false, false, None, 220.0);
        t117_assert_archive_visibility("viewer", SidebarTab::Archived, true, false, None, 320.0);
        t117_assert_archive_visibility("Viewer", SidebarTab::Priority, false, false, None, 320.0);
        t117_assert_archive_visibility(
            "editor",
            SidebarTab::Priority,
            false,
            true,
            Some("Archive"),
            320.0,
        );
        t117_assert_archive_visibility(
            "owner",
            SidebarTab::Archived,
            true,
            true,
            Some("Unarchive"),
            220.0,
        );
    }

    #[inline(never)]
    fn t117_assert_pin_visibility(
        tab: SidebarTab,
        selected: &[u64],
        pinned: &[u64],
        expect_visible: bool,
        expect_label: Option<&str>,
    ) {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("home");
        st.app.user.role = "owner".into();
        st.app.sidebar_folded = false;
        st.app.sidebar_tab = tab;
        let now = 1_700_000_000_000u64;
        st.app.sessions = vec![
            SessionListItem {
                id: 501,
                title: Some("Active one".into()),
                cwd: "/work/shop-web".into(),
                created_at: now - 5_000,
                updated_at: now - 1_000,
                archived: Some(false),
                ..SessionListItem::default()
            },
            SessionListItem {
                id: 502,
                title: Some("Archived one".into()),
                cwd: "/work/shop-web".into(),
                created_at: now - 6_000,
                updated_at: now - 2_000,
                archived: Some(true),
                ..SessionListItem::default()
            },
        ];
        st.app.pinned_sessions = pinned.to_vec();
        for &id in selected {
            st.app.multi_selected.insert(id);
        }
        st.app.sessions_rev = st.app.sessions_rev.wrapping_add(1);

        let rt = run(st, (1280.0, 800.0));
        assert_eq!(
            has_key(&rt, "select-bar-pin"),
            expect_visible,
            "X-259: tab={tab:?} selected={selected:?} pinned={pinned:?} expected select-bar-pin={expect_visible}"
        );
        if let Some(expected) = expect_label {
            let el = find_el(&rt, "select-bar-pin");
            let name = el
                .accessible_name
                .as_deref()
                .or(el.label.as_deref())
                .unwrap_or_default();
            assert_eq!(
                name, expected,
                "X-259: select-bar-pin label for selected={selected:?} pinned={pinned:?}"
            );
        }
        assert_no_horizontal_overflow(
            &rt,
            "sidebar-panel",
            &format!("t117-x259-pin-{tab:?}-{selected:?}"),
        );
    }

    /// X-259: The select bar hides Pin and Unpin whenever any selected session is archived.
    #[test]
    fn t117_x259_archived_selection_has_no_pin() {
        // Archived session only (unpinned and pinned) -> no Pin/Unpin.
        t117_assert_pin_visibility(SidebarTab::Archived, &[502], &[], false, None);
        t117_assert_pin_visibility(SidebarTab::Archived, &[502], &[502], false, None);
        // Mixed selection (one active + one archived) -> no Pin/Unpin.
        t117_assert_pin_visibility(SidebarTab::Priority, &[501, 502], &[], false, None);
        t117_assert_pin_visibility(SidebarTab::Priority, &[501, 502], &[501, 502], false, None);
        // Active session only -> Pin when unpinned, Unpin when pinned.
        t117_assert_pin_visibility(SidebarTab::Priority, &[501], &[], true, Some("Pin"));
        t117_assert_pin_visibility(SidebarTab::Priority, &[501], &[501], true, Some("Unpin"));
    }
}

