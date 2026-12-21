use std::time::{Duration, Instant};

use pp_protocol::types::ServerEvent;
use rune::{Tx, WakeKey};

use super::{BackendEvent, DesktopState};

const MAX_EVENTS: usize = 64;
pub(super) const BUDGET: Duration = Duration::from_millis(1);
const DRAIN_WAKE: WakeKey = WakeKey::new(0x0044_5241_494E);

#[derive(Default)]
pub(crate) struct EventDrain {
    // One lookahead distinguishes a full but finished batch from a real backlog.
    pending: Option<BackendEvent>,
    /// Raw events retired in the last poll, including no-ops and coalesced snapshots.
    pub(crate) processed: usize,
    pub(crate) coalesced: usize,
}

impl EventDrain {
    pub(crate) fn has_pending(&self) -> bool {
        self.pending.is_some()
    }
}

// Only adjacent, complete snapshots of the same target can replace each other.
// Every other event, including connection boundaries and live deltas, is a barrier.
fn superseded(event: &BackendEvent, next: &BackendEvent) -> bool {
    use BackendEvent::*;

    match (event, next) {
        (Server(ServerEvent::Presence(a)), Server(ServerEvent::Presence(b))) => {
            a.conversation_id == b.conversation_id
        }
        (BrowserFrame { conv_id: a, .. }, BrowserFrame { conv_id: b, .. }) => a == b,
        (DictationWaveform { session_id: a, .. }, DictationWaveform { session_id: b, .. }) => {
            a == b
        }
        (AssistantSpeechLevel { turn_seq: a, .. }, AssistantSpeechLevel { turn_seq: b, .. }) => {
            a == b
        }
        (AppUpdateProgress { .. }, AppUpdateProgress { .. }) => true,
        _ => false,
    }
}

impl DesktopState {
    pub(crate) fn poll_events(&mut self, tx: &mut Tx) -> bool {
        let resuming = self.event_drain.has_pending();
        let changed = self.drain_events();
        // Worker wakes can merge. Even a batch of invisible updates must make progress.
        if self.event_drain.has_pending() {
            tx.wake_at_key(DRAIN_WAKE, self.now_secs + 0.001);
        } else if resuming {
            tx.cancel_wake(DRAIN_WAKE);
        }
        changed
    }

    fn try_worker_event(&self) -> Option<BackendEvent> {
        self.event_rx.as_ref()?.try_recv().ok()
    }

    pub(super) fn drain_worker_events(&mut self, budget: Duration) -> bool {
        let started = Instant::now();
        let mut changed = false;
        self.event_drain.processed = 0;
        self.event_drain.coalesced = 0;
        let mut current = self
            .event_drain
            .pending
            .take()
            .or_else(|| self.try_worker_event());
        while let Some(event) = current {
            self.event_drain.processed += 1;
            current = self.try_worker_event();
            let full = self.event_drain.processed == MAX_EVENTS;
            // Always publish the last snapshot in this batch, even in a continuous stream.
            if !full
                && current
                    .as_ref()
                    .is_some_and(|next| superseded(&event, next))
                && started.elapsed() < budget
            {
                self.event_drain.coalesced += 1;
                continue;
            }
            if !self.backend_event_changes_nothing(&event) {
                changed |= self.take_backend_event_changed(event);
            }
            if full || started.elapsed() >= budget {
                self.event_drain.pending = current;
                break;
            }
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use pp_protocol::types::{PresenceEvent, PresencePerson};
    use rune::{App, AppSpec, Env};

    use super::*;

    fn progress(done: u64) -> BackendEvent {
        BackendEvent::AppUpdateProgress { done, total: None }
    }

    fn presence(conversation_id: u64, name: &str) -> BackendEvent {
        BackendEvent::Server(ServerEvent::Presence(PresenceEvent {
            conversation_id,
            people: vec![PresencePerson {
                id: "person".into(),
                name: name.into(),
                role: "owner".into(),
                tabs: 1,
                typing: None,
                away: None,
            }],
        }))
    }

    #[test]
    fn a_snapshot_stream_counts_toward_the_limit_and_publishes_each_batch() {
        let (tx, rx) = mpsc::channel();
        let mut state = DesktopState::new(None, Some(rx));
        for i in 1..=2 * MAX_EVENTS {
            tx.send(progress(i as u64)).unwrap();
        }
        for batch in 1..=2 {
            assert!(state.drain_worker_events(Duration::MAX));
            assert_eq!(state.event_drain.processed, MAX_EVENTS);
            assert_eq!(state.event_drain.coalesced, MAX_EVENTS - 1);
            let last = (batch * MAX_EVENTS) as u64;
            assert_eq!(state.app_update.progress, Some((last, None)));
            assert_eq!(state.event_drain.has_pending(), batch == 1);
        }
    }

    #[test]
    fn time_limit_yields_after_one_event_and_preserves_fifo_on_disconnect() {
        let (tx, rx) = mpsc::channel();
        let mut state = DesktopState::new(None, Some(rx));
        tx.send(progress(1)).unwrap();
        tx.send(progress(2)).unwrap();
        tx.send(BackendEvent::AppUpdateInstalling).unwrap();
        drop(tx);

        for done in [1, 2] {
            assert!(state.drain_worker_events(Duration::ZERO));
            assert_eq!(state.event_drain.processed, 1);
            assert_eq!(state.app_update.progress, Some((done, None)));
            assert!(state.event_drain.has_pending());
        }
        assert!(state.drain_worker_events(Duration::ZERO));
        assert!(state.app_update.installing);
        assert_eq!(state.app_update.progress, None);
        assert!(!state.event_drain.has_pending());
        assert!(!state.drain_worker_events(Duration::ZERO));
        assert_eq!(state.event_drain.processed, 0);
    }

    #[test]
    fn only_adjacent_snapshots_for_the_same_target_coalesce() {
        let (tx, rx) = mpsc::channel();
        let mut state = DesktopState::new(None, Some(rx));
        tx.send(presence(1, "first")).unwrap();
        tx.send(presence(1, "last")).unwrap();
        tx.send(presence(2, "before")).unwrap();
        for key in ["a", "b"] {
            tx.send(BackendEvent::ArtifactContentLoaded {
                key: key.into(),
                content: key.into(),
            })
            .unwrap();
        }
        tx.send(presence(2, "after")).unwrap();
        assert!(state.drain_worker_events(Duration::MAX));
        assert_eq!(state.event_drain.processed, 6);
        assert_eq!(state.event_drain.coalesced, 1);
        assert_eq!(state.artifact_contents.len(), 2);
        assert_eq!(state.app.rooms[&1].presence[0].name, "last");
        assert_eq!(state.app.rooms[&2].presence[0].name, "after");
    }

    #[test]
    fn media_updates_never_replace_another_stream() {
        let frame = |conv_id| BackendEvent::BrowserFrame {
            conv_id,
            seq: 1,
            width: 1,
            height: 1,
            jpeg: Vec::new(),
        };
        let wave = |session_id| BackendEvent::DictationWaveform {
            session_id,
            waveform: Default::default(),
        };
        let level = |turn_seq| BackendEvent::AssistantSpeechLevel {
            turn_seq,
            level: 0.5,
        };
        assert!(superseded(&frame(1), &frame(1)));
        assert!(!superseded(&frame(1), &frame(2)));
        assert!(superseded(&wave(1), &wave(1)));
        assert!(!superseded(&wave(1), &wave(2)));
        assert!(superseded(&level(1), &level(1)));
        assert!(!superseded(&level(1), &level(2)));
        assert!(!superseded(&level(1), &wave(1)));
    }

    #[test]
    fn invisible_batch_wakes_the_window_until_the_queue_is_empty() {
        let (tx, rx) = mpsc::channel();
        let spec = AppSpec {
            poll: Some(crate::poll),
            ..AppSpec::without_init("event drain", (240.0, 160.0), |_, _| rune::el())
        };
        let app = App::new(spec).init(move || DesktopState::new(None, Some(rx)));
        let mut rt = app.headless_runtime((240.0, 160.0), Env::new(true, 1.0));
        rt.frame(0.0);
        for _ in 0..MAX_EVENTS {
            tx.send(presence(1, "hidden")).unwrap();
        }
        tx.send(progress(42)).unwrap();
        drop(tx);
        rt.frame(0.0);
        assert_eq!(rt.state.app_update.progress, None);
        assert!(rt.state.event_drain.has_pending());
        for _ in 0..MAX_EVENTS {
            let wake = rt
                .next_wake()
                .expect("backlog needs a wake without a sender");
            assert!(wake <= Duration::from_millis(2));
            rt.frame(wake.as_secs_f64());
            if !rt.state.event_drain.has_pending() {
                break;
            }
        }
        assert_eq!(rt.state.app_update.progress, Some((42, None)));
        assert!(!rt.state.event_drain.has_pending());
        assert_eq!(rt.next_wake(), None);
    }
}
