//! T-110: a `poll` source that reported a change with no state change (X-246). The Background
//! sheet asks for the job list every 3 s; the same list again must not make `poll` return true.

use std::sync::mpsc;

use pp_protocol::ServerEvent;
use pp_protocol::types::BackgroundTaskItem;
use rune::{Env, Runtime};
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};

use crate::app_state::DesktopState;
use crate::worker::{BackendCommand, BackendEvent};

const CONV: u64 = 7;

struct Rig {
    st: DesktopState,
    events: mpsc::Sender<BackendEvent>,
    _rx: UnboundedReceiver<BackendCommand>,
}

#[inline(never)]
fn rig() -> Rig {
    let (cmd_tx, cmd_rx) = unbounded_channel();
    let (ev_tx, ev_rx) = mpsc::channel();
    let st = DesktopState::new_with_demo(Some(cmd_tx), Some(ev_rx), false);
    Rig {
        st,
        events: ev_tx,
        _rx: cmd_rx,
    }
}

fn jobs(status: &str) -> Vec<BackgroundTaskItem> {
    vec![BackgroundTaskItem {
        id: "attempt-1".into(),
        task_id: 1,
        command: "for i in $(seq 1 60); do echo $i; sleep 1; done".into(),
        cwd: "/tmp".into(),
        status: status.into(),
        started_at: 1_000,
        ..Default::default()
    }]
}

fn list(tasks: Vec<BackgroundTaskItem>) -> BackendEvent {
    BackendEvent::Server(ServerEvent::BackgroundLoaded {
        conversation_id: CONV,
        tasks,
    })
}

#[test]
fn t110_x246_same_background_list_again_is_no_change() {
    let mut r = rig();
    r.events.send(list(jobs("exited"))).unwrap();
    assert!(r.st.drain_events(), "the first job list is a change");
    let rev = r.st.app.background_rev;

    r.events.send(list(jobs("exited"))).unwrap();
    assert!(
        !r.st.drain_events(),
        "the same job list again (the Background sheet's 3 s refresh) is no change"
    );
    assert_eq!(r.st.app.background_rev, rev, "no new background revision");

    r.events.send(list(jobs("running"))).unwrap();
    assert!(r.st.drain_events(), "a job list that differs is a change");
    assert_ne!(r.st.app.background_rev, rev);
    assert_eq!(r.st.app.rooms[&CONV].background[0].status, "running");
}

/// The whole app `poll`, as Rune calls it: a second poll with no new data returns false.
#[test]
fn t110_x246_second_poll_with_the_same_list_returns_false() {
    let r = rig();
    let events = r.events.clone();
    let mut rt = Runtime::new(
        r.st,
        crate::ui::render_root,
        (1280.0, 800.0),
        Env::new(true, 1.0),
    );
    let poll = |rt: &mut Runtime<DesktopState>, now: f64| {
        let mut changed = false;
        rt.update(|s, tx| changed = crate::poll(s, now, tx));
        rt.frame(now);
        changed
    };
    for step in 0..4 {
        poll(&mut rt, f64::from(step) * 0.5);
    }

    events.send(list(jobs("exited"))).unwrap();
    assert!(poll(&mut rt, 3.0), "the first job list is a change");
    assert!(!poll(&mut rt, 3.5), "no new data: no change");

    events.send(list(jobs("exited"))).unwrap();
    assert!(
        !poll(&mut rt, 6.0),
        "the same job list again: poll must not say that it changed something"
    );
}
