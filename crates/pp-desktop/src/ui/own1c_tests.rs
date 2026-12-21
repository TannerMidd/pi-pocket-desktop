//! OWN-1c: each place that shows work draws the web's animated working mark
//! (`ui/working_mark.rs`) for a working state, and no working mark for idle, unread, failed and
//! waiting states. The marks animate on Rune's own timer, with no view rebuild per beat.

use pp_protocol::types::{ApprovalRequest, BackgroundTaskItem, LinkRef, SessionListItem};
use pp_state::{RoomState, SeenClock};
use rune::{Env, Runtime};

use crate::app_state::DesktopState;

const OPEN: u64 = 501;
const NOW: u64 = 1_800_000_000_000;

fn has(rt: &Runtime<DesktopState>, key: &str) -> bool {
    rt.elements()
        .iter()
        .any(|e| !e.exiting && e.key.as_deref() == Some(key))
}

fn session(id: u64) -> SessionListItem {
    SessionListItem {
        id,
        title: Some(format!("Session {id}")),
        cwd: "/work/pocket-app".into(),
        updated_at: NOW - 60_000,
        ..SessionListItem::default()
    }
}

/// The open session `open` (seen after its last update unless `unread`) and `others`.
fn state(open: SessionListItem, others: Vec<SessionListItem>, unread: bool) -> DesktopState {
    let mut st = DesktopState::new_with_demo(None, None, true);
    st.apply_scene("chat");
    st.app.demo_mode = false;
    st.app.server_url = "https://pocket.example.test".into();
    st.app.connection = pp_state::ConnectionStatus::Connected {
        url: st.app.server_url.clone(),
    };
    st.app.user.id = "u-me".into();
    st.app.user.role = "owner".into();
    let id = open.id;
    st.app.sessions = std::iter::once(open).chain(others).collect();
    st.app.active_session = Some(id);
    st.app.rooms.clear();
    let mut room = RoomState::default();
    room.header.id = id;
    room.header.title = "Mark test".into();
    room.header.cwd = "/work/pocket-app".into();
    st.app.rooms.insert(id, room);
    st.app.seen_at.clear();
    for sess in &st.app.sessions {
        let seen = if unread && sess.id == id {
            NOW - 120_000
        } else {
            NOW
        };
        st.app.seen_at.insert(sess.id, seen);
    }
    st.app.seen_clock = SeenClock {
        since: Some(NOW - 400_000),
        offset_ms: Some(NOW as i64 - pp_state::priority::local_now_ms() as i64),
        ..SeenClock::default()
    };
    st.app.sessions_rev = st.app.sessions_rev.wrapping_add(1);
    // The state made this test thread draw the marks still; these tests check the motion.
    crate::ui::working_mark::draw_still(false);
    st
}

fn run(st: DesktopState) -> Runtime<DesktopState> {
    let mut rt = Runtime::new(
        st,
        crate::ui::render_root,
        (1280.0, 800.0),
        Env::new(true, 1.0),
    );
    rt.check_live_only(false);
    for _ in 0..4 {
        rt.frame(0.25);
    }
    rt
}

fn busy(mut s: SessionListItem) -> SessionListItem {
    s.busy = true;
    s
}

fn failed(mut s: SessionListItem) -> SessionListItem {
    s.failed = Some(true);
    s.ended_at = Some(NOW - 30_000);
    s.updated_at = NOW - 30_000;
    s
}

fn waiting(mut s: SessionListItem) -> SessionListItem {
    s.waiting = true;
    s
}

fn background(mut s: SessionListItem, running: u32, queued: u32) -> SessionListItem {
    s.background = Some(running + queued);
    s.background_queued = Some(queued);
    s
}

fn linked_to(mut s: SessionListItem, lead: u64) -> SessionListItem {
    s.linked_from = Some(LinkRef { id: lead });
    s
}

/// The topbar's mark for the open session: working for its own run, its background commands
/// (web `sessionStatus`, `web/sessions.js:1233-1246`) and its working linked sessions (web
/// `stateMark` `team`, `web/sessions.js:953-955`); no working mark otherwise.
#[test]
fn own1c_topbar_mark_follows_work_background_and_linked_sessions() {
    let key = format!("topbar-working-{OPEN}");
    let working = [
        ("busy", state(busy(session(OPEN)), vec![], false)),
        (
            "background",
            state(background(session(OPEN), 1, 0), vec![], false),
        ),
        (
            "linked session at work",
            state(
                session(OPEN),
                vec![busy(linked_to(session(502), OPEN))],
                false,
            ),
        ),
    ];
    for (what, st) in working {
        let rt = run(st);
        assert!(has(&rt, &key), "topbar: {what} must show the working mark");
        assert!(rt.next_wake().is_some(), "topbar: {what}: the mark steps");
    }
    let still = [
        ("idle", state(session(OPEN), vec![], false)),
        ("unread", state(session(OPEN), vec![], true)),
        ("failed", state(failed(session(OPEN)), vec![], true)),
        ("waiting", state(waiting(session(OPEN)), vec![], false)),
        (
            "queued background only",
            state(background(session(OPEN), 0, 1), vec![], false),
        ),
        (
            "failed, not read, with background",
            state(background(failed(session(OPEN)), 1, 0), vec![], true),
        ),
    ];
    for (what, st) in still {
        let rt = run(st);
        assert!(
            !has(&rt, &key),
            "topbar: {what} must not show the working mark"
        );
    }
}

/// Session tabs: web `tabState` (`web/tab-order.js:24-38`) makes a busy session or one with
/// background commands "working", and the strip animates it (`web/style.css:1397-1401`).
#[test]
fn own1c_session_tabs_mark_working_tabs() {
    let with_tabs = |open, others| {
        let mut st = state(open, others, false);
        st.app.show_session_tabs = true;
        st
    };
    let rt = run(with_tabs(
        session(OPEN),
        vec![
            busy(session(502)),
            background(session(503), 2, 0),
            failed(session(504)),
            waiting(session(505)),
            session(506),
        ],
    ));
    assert!(
        has(&rt, "tab-working-502"),
        "a busy tab shows the working mark"
    );
    assert!(
        has(&rt, "tab-working-503"),
        "a tab with background commands shows the working mark"
    );
    for id in [OPEN, 504, 505, 506] {
        assert!(
            !has(&rt, &format!("tab-working-{id}")),
            "tab {id} is not working"
        );
    }
}

/// The folded rail draws the session square (web `.state-mark.working`, `web/style.css:8823`).
#[test]
fn own1c_folded_rail_marks_working_sessions() {
    let mut st = state(
        session(OPEN),
        vec![
            busy(session(502)),
            failed(session(503)),
            waiting(session(504)),
        ],
        false,
    );
    st.app.sidebar_folded = true;
    let rt = run(st);
    assert!(
        has(&rt, "rail-folded-sess-502"),
        "the folded rail shows its tiles"
    );
    assert!(
        has(&rt, "rail-working-502"),
        "a busy session's tile shows the working mark"
    );
    for id in [OPEN, 503, 504] {
        assert!(
            !has(&rt, &format!("rail-working-{id}")),
            "rail tile {id} is not working"
        );
    }
}

/// Home's "Jump back in" draws the session square (web `web/home.js:69`,
/// `.state-mark.working`, `web/style.css:8823-8859`).
#[test]
fn own1c_home_marks_working_sessions() {
    let mut st = state(
        session(OPEN),
        vec![
            busy(session(502)),
            failed(session(503)),
            waiting(session(504)),
        ],
        false,
    );
    st.app.active_session = None;
    let rt = run(st);
    assert!(has(&rt, "home-jump-502"), "Home lists the sessions");
    assert!(
        has(&rt, "home-working-502"),
        "a busy session shows the working mark"
    );
    for id in [OPEN, 503, 504] {
        assert!(
            !has(&rt, &format!("home-working-{id}")),
            "Home row {id} is not working"
        );
    }
}

/// Team bar: a working row shows the spinner (`web/team-bar.js:540-546`), and the header dots
/// of working and waiting rows pulse (`web/style.css:24491-24494`, `:31304-31307`).
#[test]
fn own1c_team_bar_rows_spin_and_header_dots_pulse() {
    let mut st = state(
        session(OPEN),
        vec![
            busy(linked_to(session(601), OPEN)),
            waiting(busy(linked_to(session(602), OPEN))),
            failed(linked_to(session(603), OPEN)),
        ],
        false,
    );
    st.team_bar_open.insert(OPEN, true);
    let rt = run(st);
    assert!(
        has(&rt, "team-row-spinner-601"),
        "a working linked session row shows the spinner"
    );
    assert!(
        !has(&rt, "team-row-spinner-602"),
        "a waiting row shows its own mark"
    );
    assert!(
        !has(&rt, "team-row-spinner-603"),
        "a failed row shows its own mark"
    );
    assert!(
        has(&rt, &format!("team-dot-{OPEN}-601")),
        "a working header dot pulses"
    );
    assert!(
        has(&rt, &format!("team-dot-{OPEN}-602")),
        "a waiting header dot pulses"
    );
    assert!(
        !has(&rt, &format!("team-dot-{OPEN}-603")),
        "a failed header dot is still"
    );
}

/// The "Working 46s" line: its dot pulses (`web/style.css:4600-4619`), except while a call
/// waits for a person (`.live-line.waiting .live-dot`, `web/style.css:4621-4625`).
#[test]
fn own1c_live_line_dot_pulses_unless_waiting() {
    let mut st = state(busy(session(OPEN)), vec![], false);
    st.app.rooms.get_mut(&OPEN).unwrap().live.busy = true;
    let rt = run(st);
    assert!(has(&rt, "primary-liveline-dot"), "the live line shows");
    assert!(
        has(&rt, "primary-liveline-dot-lit"),
        "a working live line dot pulses"
    );

    let mut st = state(waiting(busy(session(OPEN))), vec![], false);
    let room = st.app.rooms.get_mut(&OPEN).unwrap();
    room.live.busy = true;
    room.approvals.push(ApprovalRequest {
        id: "a1".into(),
        tool: "bash".into(),
        ..Default::default()
    });
    let rt = run(st);
    assert!(
        has(&rt, "primary-liveline-dot"),
        "the live line shows while it waits"
    );
    assert!(
        !has(&rt, "primary-liveline-dot-lit"),
        "a waiting live line dot is still"
    );
}

/// The status line's jobs pill: its dot pulses while commands run (`web/status-line.js:698-735`,
/// `web/style.css:6524-6531`); finished jobs alone show no pulse.
#[test]
fn own1c_status_line_jobs_dot_pulses_while_jobs_run() {
    let rt = run(state(background(session(OPEN), 2, 0), vec![], false));
    assert!(has(&rt, "status-jobs-pill"), "the jobs pill shows");
    assert!(has(&rt, "status-jobs-pulse"), "running jobs pulse");

    let mut st = state(session(OPEN), vec![], false);
    st.app.rooms.get_mut(&OPEN).unwrap().background = vec![BackgroundTaskItem {
        id: "job-1".into(),
        status: "done".into(),
        ..Default::default()
    }];
    let rt = run(st);
    assert!(has(&rt, "status-jobs-pill"), "finished jobs keep the pill");
    assert!(!has(&rt, "status-jobs-pulse"), "finished jobs do not pulse");
}

/// The whole app: with no session at work nothing animates and no working mark shows; with 1
/// session at work its marks step without a view rebuild per beat, and stop when it stops.
#[test]
fn own1c_app_animates_only_while_work_runs_and_never_rebuilds_per_beat() {
    let mut rt = run(state(session(OPEN), vec![session(502)], false));
    for _ in 0..60 {
        rt.frame(1.0 / 20.0);
    }
    assert!(!rt.animating(), "no work: nothing animates");
    assert!(
        rt.next_wake().is_none_or(|w| w.as_secs_f64() > 0.25),
        "no work: no working-mark beat wakes the app, got {:?}",
        rt.next_wake()
    );

    let mut rt = run(state(
        background(session(OPEN), 1, 0),
        vec![session(502)],
        false,
    ));
    assert!(has(&rt, &format!("topbar-working-{OPEN}")));
    assert!(has(&rt, "head-working-sec-working-lit"));
    for _ in 0..20 {
        rt.frame(1.0 / 20.0);
    }
    let rebuilds = rt.stats.rebuilds;
    let lit = |rt: &Runtime<DesktopState>| {
        crate::ui::working_mark::tests::lit_step(rt, &format!("topbar-working-{OPEN}"))
    };
    let mut places = Vec::new();
    for _ in 0..4 {
        for _ in 0..8 {
            rt.frame(1.0 / 20.0);
        }
        places.push(lit(&rt));
    }
    places.dedup();
    assert_eq!(
        places.len(),
        4,
        "the lit quadrant moves every 0.4 s: {places:?}"
    );
    assert_eq!(rt.stats.rebuilds, rebuilds, "no view rebuild per beat");

    rt.update(|s, _| {
        for sess in &mut s.app.sessions {
            sess.background = Some(0);
        }
        s.app.sessions_rev = s.app.sessions_rev.wrapping_add(1);
    });
    for _ in 0..20 {
        rt.frame(1.0 / 20.0);
    }
    assert!(
        !has(&rt, &format!("topbar-working-{OPEN}")),
        "the mark goes when the work ends"
    );
    assert!(has(&rt, "sec-working"), "the open session keeps its slot");
    assert!(
        !has(&rt, "head-working-sec-working-lit"),
        "the held row must not keep the header animation alive"
    );
    assert!(!rt.animating(), "the animation stops when the work ends");
    assert!(
        rt.next_wake().is_none_or(|w| w.as_secs_f64() > 0.25),
        "no beat wakes the app after the work ends, got {:?}",
        rt.next_wake()
    );
}

/// Test threads draw the marks still: a coarse headless step (`Runtime::frame` with a large `dt`,
/// as many tests pass the absolute clock) must not run a frame at every beat inside it.
#[test]
fn own1c_test_threads_draw_the_marks_still() {
    let st = state(background(session(OPEN), 1, 0), vec![], false);
    crate::ui::working_mark::draw_still(true);
    let mut rt = run(st);
    assert!(
        has(&rt, &format!("topbar-working-{OPEN}")),
        "the still mark shows"
    );
    let frames = rt.stats.commits;
    rt.frame(1_000.0);
    assert!(
        rt.next_wake().is_none_or(|w| w.as_secs_f64() > 0.25),
        "a still mark asks for no beat, got {:?}",
        rt.next_wake()
    );
    assert!(
        rt.stats.commits <= frames + 2,
        "no frame per beat inside a long step"
    );
}

/// OWN-1f (CC-02, the live check on a real window: 1 square 10.00 frames a second, an open
/// working session 20.00, a team bar 19.75): the whole app redraws only when a mark's picture
/// changes. (a) 1 working session: its squares (topbar and row) step every 0.4 s, 2.5 frames a
/// second; (b) a square and the jobs pulse: the pulse's 10 a second, the square adds none;
/// (c) the team bar (spinners, pulsing dots, squares): 10 a second.
#[test]
fn own1f_app_redraws_only_when_a_mark_changes() {
    let rate = |st: DesktopState| {
        let mut rt = run(st);
        crate::ui::working_mark::tests::redraws_per_s(&mut rt, 2.0);
        crate::ui::working_mark::tests::redraws_per_s(&mut rt, 8.0)
    };
    let idle = rate(state(session(OPEN), vec![session(502)], false));
    let mut subagents = session(OPEN);
    subagents.subagents = Some([("working".to_string(), 1)].into_iter().collect());
    let square = rate(state(subagents, vec![session(502)], false));
    let pulse = rate(state(
        background(session(OPEN), 1, 0),
        vec![session(502)],
        false,
    ));
    let mut team = state(
        session(OPEN),
        vec![
            busy(linked_to(session(601), OPEN)),
            busy(linked_to(session(602), OPEN)),
            waiting(busy(linked_to(session(603), OPEN))),
        ],
        false,
    );
    team.team_bar_open.insert(OPEN, true);
    let team = rate(team);
    let got = format!(
        "idle {idle:.2}/s, (a) square {square:.2}/s, (b) square + pulse {pulse:.2}/s, \
         (c) team bar {team:.2}/s"
    );
    assert!(idle <= 1.0, "no work: at most 1 frame a second: {got}");
    assert!(
        (square - idle - 2.5).abs() <= 0.2,
        "(a) 2.5 frames a second: {got}"
    );
    assert!(
        (pulse - idle - 10.0).abs() <= 0.3,
        "(b) 10 frames a second: {got}"
    );
    assert!(
        (team - idle - 10.0).abs() <= 0.3,
        "(c) 10 frames a second: {got}"
    );
}

/// CPU time of this thread in seconds (`/proc/thread-self/stat` `utime + stime`).
#[cfg(target_os = "linux")]
fn thread_cpu_s() -> f64 {
    let stat = std::fs::read_to_string("/proc/thread-self/stat").expect("thread stat");
    let after_name = &stat[stat.rfind(')').expect("stat name") + 2..];
    let fields: Vec<&str> = after_name.split_whitespace().collect();
    // Fields 14 and 15 of the whole line; field 3 (`state`) is the first after the name.
    let ticks: u64 = fields[11].parse::<u64>().unwrap() + fields[12].parse::<u64>().unwrap();
    ticks as f64 / 100.0
}

/// OWN-1c cost: runs the whole app view headless for 30 s of wall-clock time, waiting until each
/// `Runtime::next_wake` as a window host does, and prints the CPU time it used. A run by hand
/// only (`cargo test -p pp-desktop own1c_measure -- --ignored --nocapture`).
#[cfg(target_os = "linux")]
#[test]
#[ignore = "a 90 s measurement on the wall clock; run by hand"]
fn own1c_measure_cpu_30s() {
    use std::time::{Duration, Instant};

    let mut subagents = session(OPEN);
    subagents.subagents = Some([("working".to_string(), 1)].into_iter().collect());
    let cases = [
        (
            "no working session",
            state(session(OPEN), vec![session(502)], false),
        ),
        (
            "1 working session (topbar and row squares, 2.5 Hz)",
            state(subagents, vec![session(502)], false),
        ),
        (
            "background jobs (squares + jobs pulse, 10 Hz)",
            state(background(session(OPEN), 1, 0), vec![session(502)], false),
        ),
    ];
    for (label, st) in cases {
        let mut rt = run(st);
        let cpu0 = thread_cpu_s();
        let start = Instant::now();
        let mut last = start;
        let mut frames = 0u32;
        while start.elapsed() < Duration::from_secs(30) {
            let wait = rt
                .next_wake()
                .unwrap_or(Duration::from_secs(1))
                .min(Duration::from_secs(1));
            std::thread::park_timeout(wait);
            let now = Instant::now();
            rt.frame((now - last).as_secs_f64());
            last = now;
            frames += 1;
        }
        let cpu = thread_cpu_s() - cpu0;
        let wall = start.elapsed().as_secs_f64();
        println!(
            "OWN1C-CPU {label}: {cpu:.2} s CPU in {wall:.1} s ({:.2} % of 1 core), {frames} frames, \
             {} rebuilds",
            cpu / wall * 100.0,
            rt.stats.rebuilds
        );
    }
}
