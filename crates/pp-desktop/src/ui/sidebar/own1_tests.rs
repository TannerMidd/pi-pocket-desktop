//! OWN-1: session activity in the session list, as the owner reported it on a real server. The
//! sessions come from a trimmed `sessions` payload (`own1_sessions.json`, the field names of
//! `src/server/app.ts:4072-4091`): a lead whose own turn has ended, with 20 background commands
//! and 4 linked sessions at work (2 busy, 1 with working subagents, 1 with a background run).

use pp_protocol::types::{LinkRef, SessionListItem};
use pp_state::{Priority, RailDestination, SeenClock, SidebarTab, Slot};
use rune::{Env, Runtime};

use crate::app_state::{DesktopState, WorkspaceBoard};
use crate::text_flow::check::{assert_no_horizontal_overflow, rect_of};

const NOW: u64 = 1_700_000_000_000;
const PAYLOAD: &str = include_str!("own1_sessions.json");

fn payload() -> Vec<SessionListItem> {
    serde_json::from_str(PAYLOAD).expect("the trimmed sessions payload decodes")
}

/// The payload in the Priority tab, every session read at `NOW` except those in `unread`.
fn state_with(sessions: Vec<SessionListItem>, unread: &[u64]) -> DesktopState {
    let mut st = DesktopState::new_with_demo(None, None, true);
    st.apply_scene("home");
    st.app.demo_mode = false;
    st.app.user.role = "owner".into();
    st.app.sidebar_folded = false;
    st.app.sidebar_tab = SidebarTab::Priority;
    st.quiet_expanded = true;
    st.app.active_session = None;
    st.app.pinned_sessions.clear();
    st.app.multi_selected.clear();
    st.app.expanded_families.clear();
    st.app.seen_clock = SeenClock::default();
    st.app.seen_at.clear();
    for sess in &sessions {
        if !unread.contains(&sess.id) {
            st.app.seen_at.insert(sess.id, NOW);
        }
    }
    st.app.sessions = sessions;
    st.app.sessions_rev = st.app.sessions_rev.wrapping_add(1);
    st
}

fn run(st: DesktopState) -> Runtime<DesktopState> {
    let mut rt = Runtime::new(
        st,
        crate::ui::render_root,
        (1280.0, 900.0),
        Env::new(true, 1.0),
    );
    for step in 0..4 {
        rt.frame(f64::from(step) * 0.5);
    }
    rt
}

fn has_key(rt: &Runtime<DesktopState>, key: &str) -> bool {
    rt.elements()
        .iter()
        .any(|e| !e.exiting && e.key.as_deref() == Some(key))
}

fn text_of(rt: &Runtime<DesktopState>, key: &str) -> String {
    rt.elements()
        .into_iter()
        .find(|e| !e.exiting && e.key.as_deref() == Some(key))
        .and_then(|e| e.text)
        .unwrap_or_else(|| panic!("expected a text element `{key}`"))
}

fn name_of(rt: &Runtime<DesktopState>, key: &str) -> String {
    let e = rt
        .elements()
        .into_iter()
        .find(|e| !e.exiting && e.key.as_deref() == Some(key))
        .unwrap_or_else(|| panic!("expected element `{key}`"));
    e.accessible_name.or(e.label).unwrap_or_default()
}

/// OWN-1a, point 1 (web `familyItems`, `web/sessions.js:569-692`): the lead and its 4 linked
/// sessions at work are all in Working, the linked ones one step in under the lead, and the badge
/// counts 5, as the web's "Working 5". Before: "Working 1", the 4 folded under the lead.
#[test]
fn own1a_working_lists_linked_sessions_at_work_under_their_lead() {
    let st = state_with(payload(), &[911]);
    {
        let priority = Priority::new(&st.app);
        for id in [900, 901, 902, 903, 904] {
            let sess = st.app.session_by_id(id).expect("session");
            assert_eq!(
                priority.slot_of(sess),
                Slot::Working,
                "session {id} is at work"
            );
        }
    }
    let rt = run(st);

    assert_eq!(
        text_of(&rt, "badge-sec-working"),
        "5",
        "Working counts every session row"
    );
    let _ = rect_of(&rt, "sess-row-working-900");
    for id in [901, 902, 903, 904] {
        let row = rect_of(&rt, &format!("sess-row-working-kid-900-{id}"));
        let lead = rect_of(&rt, "sess-row-working-900");
        assert!(
            row[1] > lead[1],
            "linked session {id} shows under its lead: {row:?} {lead:?}"
        );
        assert!(
            row[0] > lead[0],
            "linked session {id} is one step in: {row:?} {lead:?}"
        );
    }
    assert!(
        !has_key(&rt, "sess-row-working-kid-900-905"),
        "an archived link stays out"
    );
    let _ = rect_of(&rt, "sess-row-ready-911");
    let _ = rect_of(&rt, "sess-row-quiet-910");
    assert_eq!(text_of(&rt, "badge-sec-quiet-toggle"), "1");
    assert_no_horizontal_overflow(&rt, "sidebar-panel", "own1a-working-family");
}

/// OWN-1a (web `LeadRow`, `web/sessions.js:1100-1133`): when the lead is in another group, a
/// quiet lead row heads its sessions in Working, and it opens the lead's session.
#[test]
fn own1a_lead_in_another_group_heads_its_sessions_with_a_lead_row() {
    let st = state_with(payload(), &[900]);
    let mut rt = run(st);

    let _ = rect_of(&rt, "sess-row-ready-900");
    assert_eq!(
        text_of(&rt, "badge-sec-working"),
        "4",
        "the lead row is not a session row"
    );
    let lead = rect_of(&rt, "sess-lead-working-900");
    for id in [901, 902, 903, 904] {
        let row = rect_of(&rt, &format!("sess-row-working-kid-900-{id}"));
        assert!(
            row[1] > lead[1],
            "linked session {id} shows under the lead row"
        );
    }
    assert_eq!(
        name_of(&rt, "sess-lead-main-working-900"),
        "Storefront (cart rework)"
    );

    rt.click("sess-lead-main-working-900");
    rt.frame(2.5);
    assert_eq!(
        rt.state.app.active_session,
        Some(900),
        "the lead row opens the lead"
    );
}

/// OWN-1a (web `FAMILY_SHOWN`, `MoreRow`, `FAMILY_FILTER`): 5 sessions of a family, then "+3 more",
/// which opens the family on the Family Board filtered to Working.
#[test]
fn own1a_more_than_five_linked_sessions_fold_into_more() {
    let mut sessions = payload();
    for id in 920..924 {
        sessions.push(SessionListItem {
            id,
            title: Some(format!("Worker {id}")),
            cwd: "/work/pi-pocket".into(),
            created_at: NOW - 9_000,
            updated_at: NOW - 100_000 + id,
            linked_from: Some(LinkRef { id: 900 }),
            busy: true,
            ..SessionListItem::default()
        });
    }
    let mut rt = run(state_with(sessions, &[911]));

    assert_eq!(text_of(&rt, "badge-sec-working"), "9");
    let kids = rt
        .elements()
        .iter()
        .filter(|e| {
            !e.exiting
                && e.key
                    .as_deref()
                    .is_some_and(|k| k.starts_with("sess-row-working-kid-900-"))
        })
        .count();
    assert_eq!(kids, 5, "at most 5 sessions of a family show in a group");
    // OWN-1d (CO-01): the name starts with the visible "+3 more" (label-in-name).
    assert_eq!(
        name_of(&rt, "sess-fam-more-working-900"),
        "+3 more linked sessions of Storefront (cart rework)"
    );

    rt.click("sess-fam-more-working-900");
    rt.frame(2.5);
    assert_eq!(
        rt.state.workspace_board,
        Some(WorkspaceBoard::Family {
            root_id: 900,
            filter: "working".into(),
            page: 0,
        }),
        "+N more opens the family on the Family Board, filtered to Working"
    );
}

/// OWN-1a, side finding (web `descendantCount`, `web/session-tree.js:79`): a row's family count is
/// its sessions that are not archived (4), as the topbar's "N linked", not its direct links with
/// the archived ones (5). In Priority the button browses the family (web `familyButton`).
#[test]
fn own1a_family_count_is_the_non_archived_sessions() {
    let mut rt = run(state_with(payload(), &[911]));

    assert_eq!(text_of(&rt, "sess-fam-count-working-900"), "4");
    assert_eq!(
        name_of(&rt, "sess-fam-pill-working-900"),
        "4 linked sessions, browse"
    );

    rt.click("sess-fam-pill-working-900");
    rt.frame(2.5);
    assert_eq!(
        rt.state.workspace_board,
        Some(WorkspaceBoard::Family {
            root_id: 900,
            filter: "all".into(),
            page: 0,
        })
    );
    assert!(
        !rt.state.app.expanded_families.contains(&900),
        "Priority does not fold inline"
    );
}

/// The words of the a11y node `key` (its description), from the accessibility tree.
fn description_of(rt: &Runtime<DesktopState>, key: &str) -> Option<String> {
    fn find<'a>(node: &'a serde_json::Value, key: &str) -> Option<&'a serde_json::Value> {
        if node.get("key").and_then(serde_json::Value::as_str) == Some(key) {
            return Some(node);
        }
        node.get("children")
            .and_then(serde_json::Value::as_array)
            .and_then(|kids| kids.iter().find_map(|c| find(c, key)))
    }
    let tree: serde_json::Value =
        serde_json::from_str(&rt.accessibility_json().to_string()).expect("a11y json");
    let node = find(&tree, key).unwrap_or_else(|| panic!("`{key}` in the a11y tree"));
    node.get("description")
        .and_then(serde_json::Value::as_str)
        .map(str::to_string)
}

#[test]
fn folder_rows_keep_distinct_accessible_descriptions_without_the_second_line() {
    let rows = ["/home/me/one/app", "/home/me/two/app", ""]
        .into_iter()
        .enumerate()
        .map(|(i, cwd)| SessionListItem {
            id: i as u64 + 1,
            title: Some("New session".into()),
            cwd: cwd.into(),
            updated_at: NOW - i as u64,
            ..Default::default()
        })
        .collect();
    let mut st = state_with(rows, &[]);
    st.app.sidebar_tab = SidebarTab::Folders;
    st.app.server_meta.home = Some("/home/me".into());
    let rt = run(st);
    for (id, context) in [(1, "~/one/app"), (2, "~/two/app"), (3, "#3")] {
        let description = description_of(&rt, &format!("sess-main-folder-{id}")).unwrap();
        assert!(description.starts_with(context), "{description}");
    }
}

fn set(rt: &mut Runtime<DesktopState>, id: u64, clock: f64, f: impl FnOnce(&mut SessionListItem)) {
    let sess = rt
        .state
        .app
        .sessions
        .iter_mut()
        .find(|s| s.id == id)
        .expect("session");
    f(sess);
    rt.state.app.sessions_rev = rt.state.app.sessions_rev.wrapping_add(1);
    rt.invalidate();
    rt.frame(clock);
}

/// OWN-1b, point 2 (web `sessionStatus`, `web/sessions.js:1233-1257`): a lead whose turn ended
/// unseen, with only background commands left, shows a terminal chip of 20 (its description:
/// "Running commands in the background"), and no word and no unread dot; "Run ended" shows only when the
/// background work ends. Before: the solid unread dot alone, as if finished.
#[test]
fn own1b_idle_with_background_says_working_until_the_work_ends() {
    let sessions: Vec<SessionListItem> = payload()
        .into_iter()
        .filter(|s| s.linked_from.is_none())
        .collect();
    let mut rt = run(state_with(sessions, &[900]));

    let _ = rect_of(&rt, "sess-row-ready-900");
    assert!(!has_key(&rt, "sess-status-ready-900"), "the count of commands shows the work");
    assert_eq!(
        description_of(&rt, "sess-main-ready-900").as_deref(),
        Some("/work/pi-pocket, Running commands in the background")
    );
    assert_eq!(text_of(&rt, "sess-bg-count-ready-900"), "20");
    assert!(!has_key(&rt, "sess-unread-dot-ready-900"), "the lead works; no unread dot");

    set(&mut rt, 900, 2.5, |s| s.background = None);
    assert_eq!(text_of(&rt, "sess-status-ready-900"), "Run ended");
    assert!(!has_key(&rt, "sess-bg-ready-900"), "no background chip when nothing runs");
    assert!(!has_key(&rt, "sess-unread-dot-ready-900"), "\"Run ended\" says it is unread");
}

/// OWN-1b (web `stateMark` `:953-955`, `sessionStatus` `:1233-1246`): a lead whose turn ended
/// unseen, with linked sessions at work, draws the working mark ("Its linked sessions are
/// working") and no word.
#[test]
fn own1b_lead_of_working_links_says_its_linked_sessions_are_working() {
    let rt = run(state_with(payload(), &[900]));

    let _ = rect_of(&rt, "sess-row-ready-900");
    assert!(!has_key(&rt, "sess-status-ready-900"), "the mark says Working");
    assert_eq!(
        description_of(&rt, "sess-main-ready-900").as_deref(),
        Some("/work/pi-pocket, Its linked sessions are working")
    );
    // In the Working group the group says it (web: no status word there).
    assert!(!has_key(&rt, "sess-status-working-kid-900-901"));
    assert_eq!(
        description_of(&rt, "sess-main-working-kid-900-901").as_deref(),
        Some("/work/pi-pocket, Working")
    );
}

/// OWN-1b (web `:1453-1466`): a session with working subagents shows their count on a fork chip.
#[test]
fn own1b_working_subagents_show_their_count() {
    let rt = run(state_with(payload(), &[911]));

    assert_eq!(text_of(&rt, "sess-fork-count-working-kid-900-903"), "2");
    assert_eq!(text_of(&rt, "sess-bg-count-working-kid-900-904"), "1");
    assert_eq!(text_of(&rt, "sess-bg-count-working-900"), "20");
}

/// OWN-1b (web `sessionStatus` `:1233-1236`, `:1256-1260`): all background commands queued say
/// "Queued"; a truly idle session says nothing; an unread one says "Run ended".
#[test]
fn own1b_queued_idle_and_unread_words() {
    let mut sessions = payload();
    if let Some(s) = sessions.iter_mut().find(|s| s.id == 910) {
        s.background = Some(2);
        s.background_queued = Some(2);
    }
    let mut rt = run(state_with(sessions, &[911]));

    assert_eq!(text_of(&rt, "sess-status-working-910"), "Queued");
    assert_eq!(text_of(&rt, "sess-status-ready-911"), "Run ended");
    set(&mut rt, 910, 2.5, |s| {
        s.background = None;
        s.background_queued = None;
    });
    let _ = rect_of(&rt, "sess-row-quiet-910");
    assert!(!has_key(&rt, "sess-status-quiet-910"), "a truly idle session says nothing");
    assert_eq!(description_of(&rt, "sess-main-quiet-910").as_deref(), Some("/work/other"));
}

/// OWN-1c (web `.state-mark.working`, `web/style.css:8823-8859`): a working row and a working lead
/// row draw the stepping square; a row whose only work is in
/// the background, an unread row and an idle row do not (web `stateMark` leaves background work
/// to the status word). The squares step on Rune's timer, with no view rebuild per beat.
#[test]
fn own1c_working_rows_draw_the_stepping_square() {
    let st = state_with(payload(), &[911]);
    crate::ui::working_mark::draw_still(false);
    let mut rt = run(st);

    for key in [
        "row-working-working-900",
        "row-working-working-kid-900-901",
        "row-working-working-kid-900-902",
        "row-working-working-kid-900-903",
    ] {
        assert!(has_key(&rt, key), "`{key}`: a working row draws the square");
    }
    for key in [
        "row-working-working-kid-900-904",
        "row-working-ready-911",
        "row-working-quiet-910",
    ] {
        assert!(!has_key(&rt, key), "`{key}`: no square");
    }
    let lit = |rt: &Runtime<DesktopState>| {
        crate::ui::working_mark::tests::lit_step(rt, "row-working-working-900")
    };
    let rebuilds = rt.stats.rebuilds;
    let mut places = Vec::new();
    for _ in 0..4 {
        for _ in 0..8 {
            rt.frame(1.0 / 20.0);
        }
        places.push(lit(&rt));
    }
    places.dedup();
    assert_eq!(places.len(), 4, "the lit quadrant moves every 0.4 s: {places:?}");
    assert_eq!(rt.stats.rebuilds, rebuilds, "no view rebuild per beat");

    // The lead in another group: its lead row in Working and its own row draw the square too
    // (web `LeadRow` and `stateMark` `team`, `web/sessions.js:953-955`, `:1100-1133`).
    let st = state_with(payload(), &[900]);
    crate::ui::working_mark::draw_still(false);
    let rt = run(st);
    assert!(has_key(&rt, "lead-working-working-900"), "the lead row draws the square");
    assert!(has_key(&rt, "row-working-ready-900"), "the lead's own row draws the square");
}

/// The direct children of `sidebar-grouped-list` that have no key (their path ends in `#n`).
fn unkeyed_list_children(rt: &Runtime<DesktopState>) -> Vec<String> {
    let els = rt.elements();
    let list = els
        .iter()
        .find(|e| !e.exiting && e.key.as_deref() == Some("sidebar-grouped-list"))
        .expect("sidebar-grouped-list")
        .path
        .clone();
    let inside = format!("{list}/");
    els.iter()
        .filter(|e| !e.exiting)
        .filter_map(|e| e.path.strip_prefix(&inside))
        .filter(|rest| !rest.contains('/') && rest.starts_with('#'))
        .map(str::to_string)
        .collect()
}

/// OWN-1d, CO-03: every dynamic child of the Priority list has a key, so a linked session that
/// moves to another group (Mark all read) shifts no unkeyed sibling (Rune's key warning).
#[test]
fn own1d_co03_priority_list_children_are_keyed_when_a_child_moves() {
    let mut rt = run(state_with(payload(), &[900, 904]));
    rt.enable_key_warnings();
    rt.invalidate();
    rt.frame(2.0);
    let _ = rect_of(&rt, "sess-row-ready-kid-900-904");
    let _ = rect_of(&rt, "sess-lead-working-900");
    assert_eq!(unkeyed_list_children(&rt), Vec::<String>::new(), "before: no unkeyed child");

    rt.click("sec-ready-mark-all-read");
    let mut warnings = Vec::new();
    for step in 0..4 {
        rt.frame(2.5 + f64::from(step) * 0.25);
        warnings.extend(rt.key_warnings().unwrap_or(&[]).iter().cloned());
    }
    let _ = rect_of(&rt, "sess-row-working-kid-900-904");
    assert_eq!(unkeyed_list_children(&rt), Vec::<String>::new(), "after: no unkeyed child");
    assert!(
        !warnings.iter().any(|w| w.contains("unkeyed sibling shift")),
        "no unkeyed sibling shift: {warnings:#?}"
    );
}

/// OWN-1d, CO-01: the "+N more" button's name starts with the text it shows (label-in-name).
#[test]
fn own1d_co01_more_button_name_starts_with_its_text() {
    let mut sessions = payload();
    for id in 920..924 {
        sessions.push(SessionListItem {
            id,
            title: Some(format!("Worker {id}")),
            cwd: "/work/pi-pocket".into(),
            created_at: NOW - 9_000,
            updated_at: NOW - 100_000 + id,
            linked_from: Some(LinkRef { id: 900 }),
            busy: true,
            ..SessionListItem::default()
        });
    }
    let rt = run(state_with(sessions, &[911]));

    assert_eq!(
        name_of(&rt, "sess-fam-more-working-900"),
        "+3 more linked sessions of Storefront (cart rework)"
    );
    let issues: Vec<String> = rt
        .a11y_audit()
        .into_iter()
        .filter(|i| i.key.as_deref().is_some_and(|k| k.starts_with("sess-fam-more-")))
        .map(|i| format!("{:?} on {:?}: {}", i.rule, i.key, i.detail))
        .collect();
    assert!(issues.is_empty(), "the +N more button has no a11y issue: {issues:?}");
    assert_eq!(unkeyed_list_children(&rt), Vec::<String>::new(), "the +N more row has a key");

    // Quiet folded with the open session in it, and the "Show more" buttons: all keyed.
    let mut st = state_with(payload(), &[911]);
    st.quiet_expanded = false;
    st.app.active_session = Some(910);
    st.sidebar_limit = 2;
    let rt = run(st);
    let _ = rect_of(&rt, "sess-row-quiet-910");
    assert_eq!(unkeyed_list_children(&rt), Vec::<String>::new(), "folded Quiet and caps");
}

/// CB-01: the narrowest a row's title gets (`row.rs` `TITLE_MIN`).
const CB01_TITLE_MIN: f32 = 48.0;

/// The direct children of the element at `path`.
fn children_at<'a>(els: &'a [rune::ElementInfo], path: &str) -> Vec<&'a rune::ElementInfo> {
    let inside = format!("{path}/");
    els.iter()
        .filter(|e| !e.exiting)
        .filter(|e| {
            e.path
                .strip_prefix(&inside)
                .is_some_and(|rest| !rest.contains('/'))
        })
        .collect()
}

/// The row `tag`/`id` fits its line: every part of it lies inside it, no 2 parts overlap, and the
/// title keeps `CB01_TITLE_MIN`.
fn assert_title_line_fits(rt: &Runtime<DesktopState>, tag: &str, id: u64, label: &str) {
    let els = rt.elements();
    let main_key = format!("sess-main-{tag}-{id}");
    let main = els
        .iter()
        .find(|e| !e.exiting && e.key.as_deref() == Some(main_key.as_str()))
        .unwrap_or_else(|| panic!("{label}: `{main_key}`"));
    let title = rt
        .state
        .app
        .session_by_id(id)
        .expect("session")
        .display_title()
        .to_string();
    let title_el = els
        .iter()
        .find(|e| {
            !e.exiting
                && e.path.starts_with(&format!("{}/", main.path))
                && e.text.as_deref() == Some(title.as_str())
        })
        .unwrap_or_else(|| panic!("{label}: the title text of {id}"));
    let kids = children_at(&els, &main.path);
    let right = main.rect[0] + main.rect[2];
    for kid in &kids {
        let end = kid.rect[0] + kid.rect[2];
        assert!(
            end <= right + 1.0,
            "{label}: {:?} ends at {end:.2}, past the row's {right:.2}",
            kid.key.as_deref().unwrap_or(&kid.path)
        );
    }
    for pair in kids.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        assert!(
            a.rect[0] + a.rect[2] <= b.rect[0] + 0.5,
            "{label}: {:?} {:?} overlaps {:?} {:?}",
            a.key,
            a.rect,
            b.key,
            b.rect
        );
    }
    assert!(
        title_el.rect[2] >= CB01_TITLE_MIN - 0.5,
        "{label}: the title is {:.1} pt wide, under {CB01_TITLE_MIN}",
        title_el.rect[2]
    );
}

/// CB-01: the worst rows (a long title, the state word, the subagent chip, the background chip,
/// the family pill and the age) fit at the narrowest sidebar (220 pt) and at 300 pt: a top row,
/// a Priority child row one step in, and a lead row.
#[test]
fn own1d_cb01_busy_rows_fit_the_narrow_sidebar() {
    let long = "Pi Pocket desktop polish: the narrow sidebar row";
    let mut counts = std::collections::HashMap::new();
    counts.insert("working".to_string(), 2);
    let busy = |id: u64, parent: Option<u64>, background: u32| SessionListItem {
        id,
        title: Some(format!("{long} {id}")),
        cwd: "/work/pi-pocket".into(),
        created_at: NOW - 90_000,
        updated_at: NOW - 30_000 + id,
        ended_at: Some(NOW - 30_000 + id),
        linked_from: parent.map(|id| LinkRef { id }),
        subagents: Some(counts.clone()),
        background: Some(background),
        ..SessionListItem::default()
    };
    let sessions = vec![
        busy(181, None, 1),
        busy(182, Some(181), 12),
        SessionListItem {
            title: Some(format!("{long} 183")),
            subagents: None,
            background: None,
            ..busy(183, Some(182), 0)
        },
    ];
    for width in [220.0, 300.0] {
        let mut st = state_with(sessions.clone(), &[181, 182]);
        st.sidebar_pane.set_width(width);
        let rt = run(st);
        assert_no_horizontal_overflow(&rt, "sidebar-panel", &format!("cb01 {width}"));
        assert_title_line_fits(&rt, "ready", 181, &format!("{width} top row"));
        assert_title_line_fits(&rt, "ready-kid-181", 182, &format!("{width} child row"));
        assert_title_line_fits(
            &rt,
            "quiet-kid-181",
            183,
            &format!("{width} quiet child row"),
        );
        let lead = rect_of(&rt, "sess-lead-quiet-181");
        assert!(lead[2] > 0.0, "{width}: the lead row shows");
        assert!(
            rect_of(&rt, "sess-lead-main-quiet-181")[0]
                + rect_of(&rt, "sess-lead-main-quiet-181")[2]
                <= lead[0] + lead[2] + 1.0,
            "{width}: the lead row fits"
        );
        // The subagent chip gives way first, then the background chip (`row.rs` `side_fits`). The
        // working mark says the state, so there is no word, as on the web.
        let shown = |tag: &str, id: u64| -> Vec<&str> {
            ["sess-fork", "sess-bg", "sess-status", "sess-age"]
                .into_iter()
                .filter(|item| has_key(&rt, &format!("{item}-{tag}-{id}")))
                .collect()
        };
        let (top, kid) = if width < 300.0 {
            (vec!["sess-fork", "sess-bg"], vec!["sess-bg"])
        } else {
            (
                vec!["sess-fork", "sess-bg"],
                vec!["sess-fork", "sess-bg"],
            )
        };
        assert_eq!(shown("ready", 181), top, "{width}: top row");
        assert_eq!(shown("ready-kid-181", 182), kid, "{width}: child row");
        assert_eq!(
            description_of(&rt, "sess-main-ready-kid-181-182").as_deref(),
            Some("/work/pi-pocket, Working"),
            "{width}: the state is still said"
        );
    }
}

/// A long list still shows every session that needs an answer, or that works.
#[test]
fn priority_shows_every_session_that_needs_you_or_works() {
    let sessions = (1..=70)
        .map(|id| SessionListItem {
            id,
            title: Some(format!("Session {id}")),
            updated_at: NOW,
            waiting: id <= 30,
            busy: true,
            ..SessionListItem::default()
        })
        .collect();
    let rt = run(state_with(sessions, &[]));
    for id in 1..=70 {
        let group = if id <= 30 { "needs" } else { "working" };
        let _ = rect_of(&rt, &format!("sess-row-{group}-{id}"));
    }
}

/// A profile with every feature off has no way to the subagents.
#[test]
fn a_bare_profile_has_no_subagents_board_or_agents_tab() {
    let shown = |extensions: &[&str]| {
        let mut st = state_with(Vec::new(), &[]);
        st.app.subagents_board.clear();
        st.app.server_meta.extensions = extensions.iter().map(|e| e.to_string()).collect();
        st.app.rail_dest = RailDestination::Activity;
        st.app.inspector = pp_state::InspectorTab::People;
        st.open_workspace_board(WorkspaceBoard::Subagents);
        let opened = st.workspace_board.take().is_some();
        let rt = run(st);
        assert!(has_key(&rt, "activity-board-running"));
        [
            opened,
            has_key(&rt, "activity-board-subagents"),
            has_key(&rt, "insp-tab-Agents"),
        ]
    };
    assert_eq!(shown(&["pocket-core"]), [false; 3]);
    assert_eq!(shown(&["pocket-core", "pocket-subagents"]), [true; 3]);
}
