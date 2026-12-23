//! Ordered queues for user commands (TR-06).
//!
//! The worker loop starts one task for each command, and reqwest sends parallel requests on
//! different pooled connections. Two sends, a send and a stop, or two renames could reach the
//! server in the other order. A user command of one conversation now waits for the commands of
//! that conversation that came before it. Commands with no conversation share one global queue.
//! Loads, polls, and long jobs stay parallel.

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use pp_protocol::ConversationId;
use pp_state::AppAction;
use tokio::sync::mpsc as tokio_mpsc;
use tokio::task::JoinHandle;

use crate::worker::BackendCommand;

/// The ordered queue that a user command runs in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Lane {
    /// The commands of one conversation.
    Conversation(ConversationId),
    /// User commands that name no conversation (settings, providers, approvals, people).
    Global,
}

/// The queue of `cmd`, or `None` when it runs at once, next to the others.
pub(crate) fn lane_of(cmd: &BackendCommand) -> Option<Lane> {
    if cmd.is_passive() || runs_alongside(cmd) {
        return None;
    }
    Some(conversation_of(cmd).map_or(Lane::Global, Lane::Conversation))
}

/// User commands that read, export, or run long: they change nothing that a later command of
/// the same queue depends on, and a long one must not hold the queue.
fn runs_alongside(cmd: &BackendCommand) -> bool {
    matches!(
        cmd,
        BackendCommand::App(
            AppAction::SwitchSession(_)
                | AppAction::Connect { .. }
                | AppAction::SpawnLocalServer
                | AppAction::ViewFile { .. }
                | AppAction::RefreshModels
                | AppAction::RefreshUsage(_)
                | AppAction::LoadGallery { .. }
                | AppAction::GalleryPreviewUpdate(_)
                | AppAction::InstallGuardModel
        ) | BackendCommand::ExportMarkdown { .. }
            | BackendCommand::UploadAttachment { .. }
            | BackendCommand::CheckUpdates
            | BackendCommand::ApplyUpdates { .. }
            | BackendCommand::OpenInWebApp { .. }
            | BackendCommand::SwitchFeature { .. }
            | BackendCommand::FinishSetup
            | BackendCommand::ExportDesign { .. }
            | BackendCommand::DownloadSessionFile { .. }
    )
}

/// The conversation that a user command changes, if it names one.
fn conversation_of(cmd: &BackendCommand) -> Option<ConversationId> {
    use BackendCommand as B;
    match cmd {
        B::App(
            AppAction::UpdateSession { id, .. }
            | AppAction::Fork { id, .. }
            | AppAction::Configure { id, .. }
            | AppAction::ConfigurePip { id, .. }
            | AppAction::SetPlan { id, .. }
            | AppAction::ApprovePlan(id)
            | AppAction::Compact(id)
            | AppAction::Reset(id)
            | AppAction::SwitchBranch { id, .. }
            | AppAction::SetInstructions { id, .. }
            | AppAction::CompactWithInstructions { id, .. }
            | AppAction::ResetWithNote { id, .. }
            | AppAction::Submit { id, .. }
            | AppAction::RunShell { id, .. }
            | AppAction::Withdraw { id, .. }
            | AppAction::MoveQueued { id, .. }
            | AppAction::HeldSend(id)
            | AppAction::HeldDrop { id, .. }
            | AppAction::DeleteArtifact { id, .. }
            | AppAction::ActSurface { id, .. }
            | AppAction::Abort(id)
            | AppAction::TurnsAction { id, .. }
            | AppAction::SetSessionBudget { session: id, .. }
            | AppAction::AddMemory { id, .. }
            | AppAction::ApproveMemory { id, .. }
            | AppAction::DiscardMemory { id, .. }
            | AppAction::RemoveMemory { id, .. }
            | AppAction::CreateSchedule { id, .. }
            | AppAction::PauseSchedule { id, .. }
            | AppAction::CancelSchedule { id, .. }
            | AppAction::StopBackground { id, .. }
            | AppAction::CreateHook { target: id, .. }
            | AppAction::RevertChange { id, .. }
            | AppAction::BrowserAction { id, .. }
            | AppAction::SendChat { id, .. }
            | AppAction::ToggleReaction { id, .. }
            | AppAction::TogglePin { id, .. }
            | AppAction::SaveNotes { id, .. }
            | AppAction::RunExtensionCommand { id, .. }
            | AppAction::StopExtensionCommand { id, .. }
            | AppAction::RemoveWorktree { id, .. },
        ) => Some(*id),
        B::ForkSession { id, .. }
        | B::ResendEntry { id, .. }
        | B::SubmitWithAttachments { id, .. }
        | B::SubmitToPip { id, .. }
        | B::SetGoal { id, .. }
        | B::ClearGoal { id }
        | B::WatchPr { id, .. }
        | B::UnwatchPr { id } => Some(*id),
        B::CreateShare { conv_id, .. }
        | B::RevokeShare { conv_id, .. }
        | B::CreateAskSomeoneLink { conv_id, .. }
        | B::DeleteAskSomeoneLink { conv_id, .. }
        | B::DeleteAskSomeone { conv_id, .. }
        | B::MarkAskSomeoneUsed { conv_id, .. }
        | B::StopTask { conv_id, .. }
        | B::DismissSubagent { conv_id, .. }
        | B::SetSubagentHidden { conv_id, .. }
        | B::SendBrowserInput { conv_id, .. }
        | B::RevealSessionPath { conv_id, .. }
        | B::RestoreDesignVersion { conv_id, .. }
        | B::AddDesignComment { conv_id, .. }
        | B::ToggleDesignComment { conv_id, .. }
        | B::DeleteDesignComment { conv_id, .. }
        | B::AcceptDesignFinding { conv_id, .. }
        | B::UnacceptDesignFinding { conv_id, .. }
        | B::FixDesignExact { conv_id, .. }
        | B::SaveDesignSystem { conv_id, .. }
        | B::PublishDesignSystemDocs { conv_id }
        | B::ExportDesignSystem { conv_id }
        | B::ResolveDesignCommentsBatch { conv_id, .. }
        | B::SaveDesignTweaks { conv_id, .. }
        | B::StopAgyRun { conv_id, .. }
        | B::SteerAgyRun { conv_id, .. }
        | B::StopShell { conv_id, .. }
        | B::EditQueued { conv_id, .. }
        | B::EditHeld { conv_id, .. }
        | B::RetryLimit { conv_id }
        | B::StopWorkerBackgroundJobs { conv_id }
        | B::EditMemory { conv_id, .. }
        | B::AddSchedule { conv_id, .. }
        | B::UpdateSchedule { conv_id, .. } => Some(*conv_id),
        B::CreateInvite { session, .. } => *session,
        _ => None,
    }
}

type Job = Pin<Box<dyn Future<Output = ()> + Send>>;

/// One queue: a task that runs its jobs one after the other.
struct Queue {
    tx: tokio_mpsc::UnboundedSender<Job>,
    /// Jobs sent and not yet done. Only the owner adds; the task subtracts.
    pending: Arc<AtomicUsize>,
    task: JoinHandle<()>,
}

impl Queue {
    fn start() -> Self {
        let (tx, mut rx) = tokio_mpsc::unbounded_channel::<Job>();
        let pending = Arc::new(AtomicUsize::new(0));
        let done = pending.clone();
        let task = tokio::spawn(async move {
            while let Some(job) = rx.recv().await {
                // A job of its own task: a panic in one command does not stop the queue.
                let _ = tokio::spawn(job).await;
                done.fetch_sub(1, Ordering::SeqCst);
            }
        });
        Self { tx, pending, task }
    }

    fn is_idle(&self) -> bool {
        self.pending.load(Ordering::SeqCst) == 0 || self.task.is_finished()
    }
}

/// The ordered queues of the worker loop. A queue starts on first use and ends when it is idle
/// at the next command. All queues end when this value is dropped: each task runs the jobs it
/// has and then stops.
#[derive(Default)]
pub(crate) struct OrderedQueues {
    queues: HashMap<Lane, Queue>,
}

impl OrderedQueues {
    /// Runs `job` after the earlier jobs of `lane`, or at once when `lane` is `None`.
    pub(crate) fn run(
        &mut self,
        lane: Option<Lane>,
        job: impl Future<Output = ()> + Send + 'static,
    ) {
        let job: Job = Box::pin(job);
        let Some(lane) = lane else {
            tokio::spawn(job);
            return;
        };
        self.queues.retain(|_, queue| !queue.is_idle());
        let queue = self.queues.entry(lane).or_insert_with(Queue::start);
        queue.pending.fetch_add(1, Ordering::SeqCst);
        if let Err(tokio_mpsc::error::SendError(job)) = queue.tx.send(job) {
            // The task is gone: the earlier jobs ended with it, so a new queue keeps the order.
            let fresh = Queue::start();
            fresh.pending.fetch_add(1, Ordering::SeqCst);
            let _ = fresh.tx.send(job);
            *queue = fresh;
        }
    }

    /// The number of queues that are open now.
    #[cfg(test)]
    pub(crate) fn open_queues(&self) -> usize {
        self.queues.len()
    }

    /// The tasks of the open queues.
    #[cfg(test)]
    pub(crate) fn take_tasks(&mut self) -> Vec<JoinHandle<()>> {
        let queues = std::mem::take(&mut self.queues);
        queues
            .into_values()
            .map(|queue| {
                drop(queue.tx);
                queue.task
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::time::Duration;

    use pp_state::SendMode;

    use super::*;

    fn submit(id: ConversationId) -> BackendCommand {
        BackendCommand::App(AppAction::Submit {
            id,
            text: "hi".into(),
            mode: SendMode::Steer,
        })
    }

    #[test]
    fn t08_tr06_user_commands_get_their_conversation_queue() {
        assert_eq!(lane_of(&submit(4)), Some(Lane::Conversation(4)));
        assert_eq!(
            lane_of(&BackendCommand::App(AppAction::Abort(4))),
            Some(Lane::Conversation(4))
        );
        assert_eq!(
            lane_of(&BackendCommand::App(AppAction::SaveNotes {
                id: 5,
                text: String::new(),
                rev: 1,
            })),
            Some(Lane::Conversation(5))
        );
        assert_eq!(
            lane_of(&BackendCommand::App(AppAction::MoveQueued {
                id: 6,
                submission_id: 1,
                mode: SendMode::FollowUp,
            })),
            Some(Lane::Conversation(6))
        );
        assert_eq!(
            lane_of(&BackendCommand::StopShell {
                conv_id: 8,
                task_id: 1,
            }),
            lane_of(&BackendCommand::App(AppAction::RunShell {
                id: 8,
                command: "ls".into(),
                context: false,
            }))
        );
        assert_eq!(
            lane_of(&BackendCommand::SubmitWithAttachments {
                id: 7,
                text: String::new(),
                mode: SendMode::Steer,
                attachments: Vec::new(),
                request_id: "r".into(),
                inline_files: false,
            }),
            Some(Lane::Conversation(7))
        );
        assert_eq!(
            lane_of(&BackendCommand::App(AppAction::RespondApproval {
                approval_id: "a".into(),
                allow: true,
            })),
            Some(Lane::Global)
        );
        assert_eq!(
            lane_of(&BackendCommand::App(AppAction::UpdateServerSetting {
                key: "k".into(),
                value: serde_json::Value::Null,
            })),
            Some(Lane::Global)
        );
    }

    #[test]
    fn t08_tr06_loads_and_long_jobs_run_alongside() {
        for cmd in [
            BackendCommand::App(AppAction::LoadFiles(4)),
            BackendCommand::App(AppAction::LoadBranches(4)),
            BackendCommand::LoadEarlierContext {
                id: 4,
                before: 9,
                rows: None,
            },
            BackendCommand::ExportMarkdown { id: 4 },
            BackendCommand::UploadAttachment {
                conv_id: 4,
                local_id: 1,
                path: "/tmp/a".into(),
            },
            BackendCommand::ApplyUpdates {
                confirm_warning: false,
                allow_busy: false,
            },
            BackendCommand::App(AppAction::SwitchSession(Some(4))),
        ] {
            assert_eq!(lane_of(&cmd), None, "{cmd:?}");
        }
    }

    #[tokio::test]
    async fn t08_tr06_a_panic_does_not_stop_the_queue() {
        let mut queues = OrderedQueues::default();
        let seen = Arc::new(Mutex::new(Vec::new()));
        queues.run(Some(Lane::Global), async { panic!("one command fails") });
        let after = seen.clone();
        queues.run(Some(Lane::Global), async move {
            after.lock().unwrap().push("next");
        });
        for task in queues.take_tasks() {
            tokio::time::timeout(Duration::from_secs(5), task)
                .await
                .expect("queue ends")
                .expect("queue task does not panic");
        }
        assert_eq!(*seen.lock().unwrap(), vec!["next"]);
    }

    #[tokio::test]
    async fn t08_tr06_idle_queues_end_and_busy_ones_stay() {
        let mut queues = OrderedQueues::default();
        queues.run(Some(Lane::Conversation(1)), async {});
        let (release_tx, release_rx) = tokio::sync::oneshot::channel::<()>();
        queues.run(Some(Lane::Conversation(2)), async move {
            let _ = release_rx.await;
        });
        assert_eq!(queues.open_queues(), 2);
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        while queues.queues[&Lane::Conversation(1)]
            .pending
            .load(Ordering::SeqCst)
            > 0
        {
            assert!(tokio::time::Instant::now() < deadline, "job 1 ends");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        queues.run(None, async {});
        queues.run(Some(Lane::Global), async {});
        assert!(!queues.queues.contains_key(&Lane::Conversation(1)));
        assert!(queues.queues.contains_key(&Lane::Conversation(2)));
        let _ = release_tx.send(());
        for task in queues.take_tasks() {
            tokio::time::timeout(Duration::from_secs(5), task)
                .await
                .expect("queue ends when its sender drops")
                .expect("queue task does not panic");
        }
    }

    #[test]
    fn t39_b107d_edit_queued_and_edit_held_use_conversation_lane() {
        assert_eq!(
            lane_of(&BackendCommand::EditQueued {
                conv_id: 9,
                submission_id: 1,
            }),
            Some(Lane::Conversation(9)),
            "EditQueued must run in its conversation queue, not Global"
        );
        assert_eq!(
            lane_of(&BackendCommand::EditHeld {
                conv_id: 9,
                key: "held-1".into(),
            }),
            Some(Lane::Conversation(9)),
            "EditHeld must run in its conversation queue, not Global"
        );
    }

    #[test]
    fn t50_x100_retry_limit_and_stop_jobs_use_conversation_lane() {
        assert_eq!(
            lane_of(&BackendCommand::RetryLimit { conv_id: 5 }),
            Some(Lane::Conversation(5)),
            "RetryLimit must run in order with the sends and the Abort of its conversation"
        );
        assert_eq!(
            lane_of(&BackendCommand::StopWorkerBackgroundJobs { conv_id: 5 }),
            Some(Lane::Conversation(5)),
            "Stop jobs must run after the Abort of its worker"
        );
        assert_eq!(
            lane_of(&BackendCommand::RetryLimit { conv_id: 5 }),
            lane_of(&BackendCommand::App(AppAction::Abort(5)))
        );
    }

    #[test]
    fn t59_b111b_remove_worktree_uses_conversation_lane() {
        assert_eq!(
            lane_of(&BackendCommand::App(AppAction::RemoveWorktree {
                id: 12,
                force: false,
            })),
            Some(Lane::Conversation(12)),
            "RemoveWorktree must run in its conversation lane, not Global"
        );
        assert_eq!(
            lane_of(&BackendCommand::App(AppAction::RemoveWorktree {
                id: 12,
                force: true,
            })),
            Some(Lane::Conversation(12))
        );
    }

    #[test]
    fn b223a_p130_p132_goal_and_watch_use_conversation_lane() {
        for cmd in [
            BackendCommand::SetGoal {
                id: 15,
                command: "npm test".into(),
                request_id: Some("r1".into()),
            },
            BackendCommand::ClearGoal { id: 15 },
            BackendCommand::WatchPr {
                id: 15,
                pr: Some("12".into()),
                request_id: Some("r2".into()),
            },
            BackendCommand::UnwatchPr { id: 15 },
        ] {
            assert_eq!(
                lane_of(&cmd),
                Some(Lane::Conversation(15)),
                "goal/watch command must run in its conversation lane: {cmd:?}"
            );
        }
    }

    #[test]
    fn b335b_p205_reveal_uses_conversation_lane() {
        assert_eq!(
            lane_of(&BackendCommand::RevealSessionPath {
                conv_id: 21,
                path: "src/lib.rs".into(),
            }),
            Some(Lane::Conversation(21)),
            "RevealSessionPath must run in its conversation queue, not Global"
        );
        assert_eq!(
            lane_of(&BackendCommand::DownloadSessionFile {
                conv_id: 21,
                path: "src/lib.rs".into(),
                dest: std::path::PathBuf::from("/tmp/lib.rs"),
            }),
            None,
            "DownloadSessionFile runs alongside so downloads do not block conversation queues"
        );
    }

    #[test]
    fn t66_x156_schedule_commands_use_conversation_lane() {
        let add = BackendCommand::AddSchedule {
            conv_id: 19,
            schedule: pp_protocol::types::NewSchedule::default(),
        };
        let update = BackendCommand::UpdateSchedule {
            conv_id: 19,
            schedule_id: "sched-1".into(),
            change: pp_protocol::types::ScheduleChange::default(),
        };
        let cancel = BackendCommand::App(AppAction::CancelSchedule {
            id: 19,
            schedule_id: "sched-1".into(),
        });

        assert_eq!(
            lane_of(&add),
            Some(Lane::Conversation(19)),
            "AddSchedule must run in its conversation queue, not Global"
        );
        assert_eq!(
            lane_of(&update),
            Some(Lane::Conversation(19)),
            "UpdateSchedule must run in its conversation queue, not Global"
        );
        assert_eq!(
            lane_of(&add),
            lane_of(&cancel),
            "AddSchedule and CancelSchedule for the same conversation must share one queue"
        );
        assert_eq!(
            lane_of(&update),
            lane_of(&cancel),
            "UpdateSchedule and CancelSchedule for the same conversation must share one queue"
        );
    }
}
