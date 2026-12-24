use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use pp_protocol::{ConversationId, PocketClient, ServerEvent};
use pp_state::AppAction;
use tracing::warn;

use super::{
    BackendCommand, BackendEvent, actions, cmd_agy, cmd_cleanup, cmd_composer, cmd_conversation,
    cmd_design, cmd_extensions, cmd_panels, cmd_sessions, cmd_settings, cmd_shell, cmd_tasks,
    cmd_tools, cmd_updates, user_facing_error,
};

/// Runs a single [`BackendCommand`], turning errors into `ServerEvent::ActionError` ONLY for
/// user-initiated commands. Passive/background commands log with `warn!` and emit per-feature
/// quiet failure events where applicable.
///
/// `seq` is the order number of the command: the PiP, peeks, or subagents counter for a
/// subscription (TR-05), else the switch counter.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn execute_command(
    client: PocketClient,
    conn_id: Option<String>,
    seq: u64,
    bg_attempt_ids: Arc<Mutex<HashMap<(ConversationId, u64), String>>>,
    cmd: BackendCommand,
    emit: &Arc<dyn Fn(BackendEvent) + Send + Sync>,
    emit_srv: &Arc<dyn Fn(ServerEvent) + Send + Sync>,
) {
    let passive = cmd.is_passive();
    let origin = super::server_origin_of(client.base_url());
    let tagged_srv: Arc<dyn Fn(ServerEvent) + Send + Sync> = {
        let emit_srv = emit_srv.clone();
        Arc::new(move |ev: ServerEvent| {
            emit_srv(super::tag_server_notice(ev, &origin));
        })
    };
    if let Err(err) =
        handle_command(client, conn_id, seq, bg_attempt_ids, cmd, emit, &tagged_srv).await
    {
        if passive {
            warn!("Passive backend command failed: {err}");
        } else {
            warn!("Backend command failed: {err}");
            tagged_srv(ServerEvent::ActionError(user_facing_error(&err)));
        }
    }
}

/// Sends each [`BackendCommand`] to the handler of its area (`cmd_*.rs`), grouped in lanes.
///
/// This `match` is exhaustive: a new command does not compile until it is routed here.
#[allow(clippy::too_many_arguments)]
async fn handle_command(
    client: PocketClient,
    conn_id: Option<String>,
    seq: u64,
    bg_attempt_ids: Arc<Mutex<HashMap<(ConversationId, u64), String>>>,
    cmd: BackendCommand,
    emit: &Arc<dyn Fn(BackendEvent) + Send + Sync>,
    emit_srv: &Arc<dyn Fn(ServerEvent) + Send + Sync>,
) -> Result<(), pp_protocol::ProtocolError> {
    match cmd {
        cmd @ BackendCommand::App(AppAction::LoadBrowser(_)) => {
            cmd_panels::handle(client, emit, emit_srv, cmd).await?;
        }
        BackendCommand::App(action) => {
            actions::handle_action(client, conn_id, seq, bg_attempt_ids, action, emit_srv, emit)
                .await?;
        }
        // Lanes: a package appends new items only at the end of its own lane.
        // ── lane: sessions.list ───────────────────────────────────────────
        //    sessions.list: add new items at the end of this lane.
        // ── end of sessions.list lane header ──
        cmd @ (BackendCommand::MarkSeen { .. }
        | BackendCommand::SetVisibility { .. }
        | BackendCommand::LoadPiSessionPreview { .. }) => {
            cmd_sessions::handle(client, emit, emit_srv, cmd).await?;
        }
        // ── lane: sessions.actions ────────────────────────────────────────
        //    sessions.actions: add new items at the end of this lane.
        // ── end of sessions.actions lane header ──
        cmd @ (BackendCommand::SetFolderFavorite { .. }
        | BackendCommand::CreateFolder { .. }
        | BackendCommand::SaveWorkspace { .. }
        | BackendCommand::DeleteWorkspace { .. }
        | BackendCommand::RestoreWorkspace(_)) => {
            cmd_sessions::handle(client, emit, emit_srv, cmd).await?;
        }
        cmd @ (BackendCommand::LoadSessionTags
        | BackendCommand::UpdateSessionTags { .. }
        | BackendCommand::CleanupPlan { .. }
        | BackendCommand::CleanupWorktrees { .. }
        | BackendCommand::CleanupRemove { .. }
        | BackendCommand::CleanupJob) => {
            cmd_extensions::handle(client, emit, emit_srv, cmd).await?;
        }
        cmd @ (BackendCommand::CleanupWorktreeInventory
        | BackendCommand::CleanupInventoryRemoveWorktrees { .. }
        | BackendCommand::CleanupAutoStatus
        | BackendCommand::CleanupAutoPreview { .. }
        | BackendCommand::CleanupAutoConfig { .. }
        | BackendCommand::CleanupSchedulePurge { .. }
        | BackendCommand::CleanupCancelPurge { .. }) => {
            cmd_cleanup::handle(client, emit, emit_srv, cmd).await?;
        }
        // ── lane: sessions.find ───────────────────────────────────────────
        //    sessions.find: add new items at the end of this lane.
        // ── end of sessions.find lane header ──
        cmd @ BackendCommand::LoadEarlierHistory { .. } => {
            cmd_conversation::handle(client, emit, emit_srv, cmd).await?;
        }
        // ── lane: conversation ────────────────────────────────────────────
        //    conversation: add new items at the end of this lane.
        // ── end of conversation lane header ──
        cmd @ (BackendCommand::LoadWorktreePreview { .. }
        | BackendCommand::LoadEarlierContext { .. }
        | BackendCommand::LoadFullEntry { .. }
        | BackendCommand::ExportMarkdown { .. }) => {
            cmd_conversation::handle(client, emit, emit_srv, cmd).await?;
        }
        cmd @ BackendCommand::StopShell { .. } => {
            cmd_shell::handle(client, emit_srv, cmd).await?;
        }
        cmd @ (BackendCommand::LoadTrust { .. } | BackendCommand::SetTrust { .. }) => {
            super::cmd_trust::handle(client, emit, cmd).await?;
        }
        // ── lane: composer.send ───────────────────────────────────────────
        //    composer.send: add new items at the end of this lane.
        // ── end of composer.send lane header ──
        cmd @ (BackendCommand::ForkSession { .. }
        | BackendCommand::ResendEntry { .. }
        | BackendCommand::SubmitWithAttachments { .. }
        | BackendCommand::SubmitToPip { .. }) => {
            cmd_composer::handle(client, emit, emit_srv, cmd).await?;
        }
        // ── lane: composer.queue ──────────────────────────────────────────
        //    composer.queue: add new items at the end of this lane.
        // ── end of composer.queue lane header ──
        cmd @ (BackendCommand::EditQueued { .. } | BackendCommand::EditHeld { .. }) => {
            super::cmd_queue::handle(client, emit, cmd).await?;
        }
        // ── lane: composer.input ──────────────────────────────────────────
        //    composer.input: add new items at the end of this lane.
        // ── end of composer.input lane header ──
        cmd @ BackendCommand::UploadAttachment { .. } => {
            cmd_composer::handle(client, emit, emit_srv, cmd).await?;
        }
        cmd @ BackendCommand::SendTyping { .. } => {
            super::cmd_typing::handle(client, cmd).await?;
        }
        // ── lane: composer.slash ──────────────────────────────────────────
        //    composer.slash: add new items at the end of this lane.
        // ── end of composer.slash lane header ──
        cmd @ (BackendCommand::SetGoal { .. }
        | BackendCommand::ClearGoal { .. }
        | BackendCommand::WatchPr { .. }
        | BackendCommand::UnwatchPr { .. }) => {
            super::cmd_goal::handle(client, emit, emit_srv, cmd).await?;
        }
        // ── lane: transcript.view ─────────────────────────────────────────
        //    transcript.view: add new items at the end of this lane.
        // ── end of transcript.view lane header ──
        cmd @ BackendCommand::FetchEntryImage { .. } => {
            cmd_conversation::handle(client, emit, emit_srv, cmd).await?;
        }
        // ── lane: transcript.tools ────────────────────────────────────────
        //    transcript.tools: add new items at the end of this lane.
        // ── end of transcript.tools lane header ──
        // ── lane: transcript.cards ────────────────────────────────────────
        //    transcript.cards: add new items at the end of this lane.
        // ── end of transcript.cards lane header ──
        cmd @ BackendCommand::RespondApprovalWithValues { .. } => {
            cmd_conversation::handle(client, emit, emit_srv, cmd).await?;
        }
        cmd @ (BackendCommand::LoadArtifactContent { .. }
        | BackendCommand::LoadShares { .. }
        | BackendCommand::CreateShare { .. }
        | BackendCommand::RevokeShare { .. }) => {
            cmd_tools::handle(client, emit, emit_srv, cmd).await?;
        }
        cmd @ (BackendCommand::LoadAskSomeone { .. }
        | BackendCommand::CreateAskSomeoneLink { .. }
        | BackendCommand::DeleteAskSomeoneLink { .. }
        | BackendCommand::DeleteAskSomeone { .. }
        | BackendCommand::MarkAskSomeoneUsed { .. }) => {
            cmd_extensions::handle(client, emit, emit_srv, cmd).await?;
        }
        cmd @ BackendCommand::DownloadArtifact { .. } => {
            super::cmd_artifacts::handle(client, emit, cmd).await?;
        }
        BackendCommand::Widget { ticket, request } => {
            let result = client.widget(*request).await.map(Box::new).map_err(|err| {
                let status = match &err {
                    pp_protocol::ProtocolError::Api { status, .. } => Some(*status),
                    _ => None,
                };
                let message = match status {
                    Some(404) => "Widget not found or this server does not support Widgets.".into(),
                    Some(401 | 403) => "You do not have permission for this widget action.".into(),
                    _ => user_facing_error(&err),
                };
                super::WidgetError { status, message }
            });
            emit(BackendEvent::Widget { ticket, result });
        }
        // ── lane: transcript.live ─────────────────────────────────────────
        //    transcript.live: add new items at the end of this lane.
        // ── end of transcript.live lane header ──
        cmd @ BackendCommand::RetryLimit { .. } => {
            super::cmd_limits::handle(client, emit, cmd).await?;
        }
        // Handled in the worker loop (`spawn/connect.rs` `resync`); it never reaches this dispatcher.
        BackendCommand::Resync => {}
        // ── lane: settings.providers ──────────────────────────────────────
        //    settings.providers: add new items at the end of this lane.
        // ── end of settings.providers lane header ──
        cmd @ (BackendCommand::DiscoverCustomModels { .. }
        | BackendCommand::CreateCustomProvider { .. }
        | BackendCommand::UpdateCustomProvider { .. }) => {
            super::cmd_providers::handle(client, emit, emit_srv, cmd).await?;
        }
        // ── lane: settings.server ─────────────────────────────────────────
        //    settings.server: add new items at the end of this lane.
        // ── end of settings.server lane header ──
        cmd @ (BackendCommand::LoadUpdatesStatus
        | BackendCommand::CheckUpdates
        | BackendCommand::ApplyUpdates { .. }
        | BackendCommand::UpdateManagedServer) => {
            cmd_updates::handle(client, emit, emit_srv, cmd).await?;
        }
        // Handled in the worker loop (`spawn/mod.rs`, UPD): they need no server.
        BackendCommand::SetAppUpdateChecks { .. }
        | BackendCommand::CheckAppUpdate
        | BackendCommand::ApplyAppUpdate { .. } => {}
        // ── lane: settings.usage ──────────────────────────────────────────
        //    settings.usage: add new items at the end of this lane.
        // ── end of settings.usage lane header ──
        BackendCommand::SetPersonBudget { person, budget } => {
            match client.set_person_budget(&person, budget).await {
                Ok(summary) => {
                    emit_srv(ServerEvent::SpendLoaded(summary));
                    emit(BackendEvent::SpendBudgetSaved);
                }
                Err(err) => {
                    emit(BackendEvent::SpendBudgetFailed {
                        error: user_facing_error(&err),
                    });
                    return Err(err);
                }
            }
        }
        BackendCommand::LoadCodexUsage {
            connection,
            request_id,
            fresh,
        } => {
            // Do not log or forward errors from this multi-account report.
            let result = if conn_id.as_deref() != Some(&connection) {
                Err("The connection changed. Try again.")
            } else {
                match client.codex_usage(fresh).await {
                    Ok(Some(usage)) => Ok(usage),
                    Ok(None) => {
                        Err("No ChatGPT report. Check the Codex CLI sign-in on the server.")
                    }
                    Err(pp_protocol::ProtocolError::Api {
                        status: 401 | 403 | 404,
                        ..
                    }) => Err("Subscription usage is unavailable for this account or server."),
                    Err(_) => Err("Could not load ChatGPT limits. Try again."),
                }
            };
            emit(BackendEvent::CodexUsageLoaded { request_id, result });
        }
        // ── lane: tools.memory_schedules ──────────────────────────────────
        //    tools.memory_schedules: add new items at the end of this lane.
        // ── end of tools.memory_schedules lane header ──
        cmd @ (BackendCommand::AddSchedule { .. } | BackendCommand::UpdateSchedule { .. }) => {
            super::cmd_schedules::handle(client, emit, cmd).await?;
        }
        cmd @ BackendCommand::EditMemory { .. } => {
            super::cmd_memory::handle(client, emit, emit_srv, cmd).await?;
        }
        // ── lane: tools.hooks_background ──────────────────────────────────
        //    tools.hooks_background: add new items at the end of this lane.
        // ── end of tools.hooks_background lane header ──
        cmd @ (BackendCommand::CreateHookWith(_)
        | BackendCommand::UpdateHookInstructions { .. }
        | BackendCommand::RotateHookSecret { .. }
        | BackendCommand::SetRepoWatchAnyone { .. }) => {
            super::cmd_hooks::handle(client, emit, emit_srv, cmd).await?;
        }
        cmd @ (BackendCommand::PollBackgroundOutput { .. }
        | BackendCommand::LoadBackgroundJobs { .. }) => {
            super::cmd_background::handle(client, bg_attempt_ids, emit, emit_srv, cmd).await?;
        }
        // ── lane: boards.running ──────────────────────────────────────────
        //    boards.running: add new items at the end of this lane.
        // ── end of boards.running lane header ──
        cmd @ BackendCommand::LoadRunningBoard => {
            cmd_tools::handle(client, emit, emit_srv, cmd).await?;
        }
        cmd @ BackendCommand::StopTask { .. } => {
            cmd_tasks::handle(client, emit_srv, cmd).await?;
        }
        // ── lane: boards.team ─────────────────────────────────────────────
        //    boards.team: add new items at the end of this lane.
        // ── end of boards.team lane header ──
        cmd @ (BackendCommand::DismissSubagent { .. }
        | BackendCommand::SetSubagentHidden { .. }
        | BackendCommand::LoadSubagentsBoard) => {
            cmd_tools::handle(client, emit, emit_srv, cmd).await?;
        }
        BackendCommand::SubscribeSubagents { on } => {
            cmd_panels::subscribe_subagents(&client, conn_id.as_deref(), on, seq).await?;
        }
        cmd @ BackendCommand::StopWorkerBackgroundJobs { .. } => {
            cmd_tasks::handle(client, emit_srv, cmd).await?;
        }
        // ── lane: panels.changes ──────────────────────────────────────────
        //    panels.changes: add new items at the end of this lane.
        // ── end of panels.changes lane header ──
        BackendCommand::LoadDiffContext {
            conv_id,
            path,
            file_idx,
        } => {
            let text = match client.view_file(conv_id, &path).await {
                Ok(view) if view.kind == "text" && !view.truncated.unwrap_or(false) => view.text,
                _ => None,
            };
            emit(BackendEvent::DiffContextLoaded {
                conv_id,
                path,
                file_idx,
                text,
            });
        }
        // ── lane: panels.files_browser ────────────────────────────────────
        //    panels.files_browser: add new items at the end of this lane.
        // ── end of panels.files_browser lane header ──
        // Handled in the worker loop (`spawn.rs`); it never reaches this dispatcher.
        BackendCommand::StartBrowserFrames { .. } | BackendCommand::StopBrowserFrames => {}
        cmd @ (BackendCommand::SendBrowserInput { .. }
        | BackendCommand::FetchFileImage { .. }
        | BackendCommand::FetchReplyImage { .. }
        | BackendCommand::DownloadSessionFile { .. }
        | BackendCommand::RevealSessionPath { .. }) => {
            cmd_panels::handle(client, emit, emit_srv, cmd).await?;
        }
        // ── lane: people ──────────────────────────────────────────────────
        //    people: add new items at the end of this lane.
        // ── end of people lane header ──
        cmd @ (BackendCommand::CreateInvite { .. }
        | BackendCommand::CancelInvite { .. }
        | BackendCommand::ListUsers
        | BackendCommand::UpdateUser { .. }
        | BackendCommand::RemoveUser { .. }) => {
            cmd_settings::handle(client, emit_srv, cmd).await?;
        }
        // Handled in the worker loop (`spawn.rs`); it never reaches this dispatcher.
        BackendCommand::SwitchAccessMode { .. } => {}
        cmd @ (BackendCommand::SetMyName { .. }
        | BackendCommand::UploadAvatar { .. }
        | BackendCommand::RemoveAvatar
        | BackendCommand::FetchAvatar { .. }
        | BackendCommand::SignOut) => {
            super::cmd_account::handle(client, emit, emit_srv, cmd).await?;
        }
        // ── lane: appearance ──────────────────────────────────────────────
        //    appearance: add new items at the end of this lane.
        // ── end of appearance lane header ──
        cmd @ BackendCommand::LoadDesktopTheme => {
            cmd_settings::handle(client, emit_srv, cmd).await?;
        }
        // Handled in the worker loop (`spawn.rs`); it never reaches this dispatcher.
        BackendCommand::SetDesktopThemePolling { .. } => {}
        cmd @ (BackendCommand::LoadServerThemes
        | BackendCommand::LoadThemeStylesheets { .. }
        | BackendCommand::SetThemeDefault { .. }
        | BackendCommand::DuplicateTheme { .. }
        | BackendCommand::SetThemeFonts { .. }
        | BackendCommand::EditThemeWithPi { .. }
        | BackendCommand::DeleteTheme { .. }
        | BackendCommand::FetchThemeWallpaper { .. }) => {
            super::cmd_themes::handle(client, emit, emit_srv, cmd).await?;
        }
        // ── lane: extensions.ui ───────────────────────────────────────────
        //    extensions.ui: add new items at the end of this lane.
        // ── end of extensions.ui lane header ──
        cmd @ (BackendCommand::OpenInWebApp { .. }
        | BackendCommand::LoadFeatures { .. }
        | BackendCommand::SwitchFeature { .. }
        | BackendCommand::FinishSetup) => {
            cmd_extensions::handle(client, emit, emit_srv, cmd).await?;
        }
        cmd @ BackendCommand::LoadClassifierActivity => {
            super::cmd_classifier_hub::handle(client, emit, cmd).await?;
        }
        // ── lane: extensions.gallery ──────────────────────────────────────
        //    extensions.gallery: add new items at the end of this lane.
        // ── end of extensions.gallery lane header ──
        cmd @ (BackendCommand::LoadGallerySource { .. }
        | BackendCommand::StartGalleryReview { .. }
        | BackendCommand::LoadGallerySettings
        | BackendCommand::SaveGallerySettings { .. }
        | BackendCommand::LoadGalleryShare { .. }) => {
            cmd_extensions::handle(client, emit, emit_srv, cmd).await?;
        }
        // ── lane: extensions.relay ────────────────────────────────────────
        //    extensions.relay: add new items at the end of this lane.
        // ── end of extensions.relay lane header ──
        cmd @ (BackendCommand::LoadRelayConnectors
        | BackendCommand::ToggleRelayConnector { .. }
        | BackendCommand::DeleteRelayConnector { .. }
        | BackendCommand::CreateRelayConnector { .. }
        | BackendCommand::UpdateRelayConnector { .. }) => {
            super::cmd_relay::handle(client, emit, cmd).await?;
        }
        // ── lane: extensions.sandbox ──────────────────────────────────────
        //    extensions.sandbox: add new items at the end of this lane.
        // ── end of extensions.sandbox lane header ──
        cmd @ (BackendCommand::LoadSandboxStatus
        | BackendCommand::StartSandboxSetup
        | BackendCommand::CreateSandbox { .. }
        | BackendCommand::StopSandbox { .. }
        | BackendCommand::ResetSandbox { .. }
        | BackendCommand::DeleteSandbox { .. }
        | BackendCommand::LoadSandboxDiff { .. }
        | BackendCommand::ApplySandbox { .. }) => {
            super::cmd_sandbox::handle(client, emit, emit_srv, cmd).await?;
        }
        // ── lane: extensions.hush ────────────────────────────────────────
        //    extensions.hush: add new items at the end of this lane.
        // ── end of extensions.hush lane header ──
        cmd @ (BackendCommand::LoadHushStatus
        | BackendCommand::HushSetup
        | BackendCommand::HushRemove
        | BackendCommand::HushSetTier { .. }
        | BackendCommand::LoadLocalClassifier
        | BackendCommand::SetupLocalClassifier
        | BackendCommand::RemoveLocalClassifier
        | BackendCommand::LoadPippenStatus
        | BackendCommand::PippenSetup
        | BackendCommand::PippenRemove) => {
            super::cmd_hush::handle(client, emit, cmd).await?;
        }
        // ── lane: design ──────────────────────────────────────────────────
        //    design: add new items at the end of this lane.
        // ── end of design lane header ──
        cmd @ (BackendCommand::LoadDesignArtifacts { .. }
        | BackendCommand::LoadDesignDetail { .. }
        | BackendCommand::StartDesignLive { .. }
        | BackendCommand::RenderDesign { .. }
        | BackendCommand::ExportDesign { .. }
        | BackendCommand::RestoreDesignVersion { .. }
        | BackendCommand::AddDesignComment { .. }
        | BackendCommand::ToggleDesignComment { .. }
        | BackendCommand::DeleteDesignComment { .. }
        | BackendCommand::AcceptDesignFinding { .. }
        | BackendCommand::UnacceptDesignFinding { .. }
        | BackendCommand::LoadDesignSystem { .. }
        | BackendCommand::RunDesignCheck { .. }
        | BackendCommand::FixDesignExact { .. }
        | BackendCommand::SaveDesignSystem { .. }
        | BackendCommand::PublishDesignSystemDocs { .. }
        | BackendCommand::ExportDesignSystem { .. }
        | BackendCommand::ResolveDesignCommentsBatch { .. }
        | BackendCommand::SaveDesignTweaks { .. }
        | BackendCommand::LoadDesignSource { .. }) => {
            cmd_design::handle(client, emit, emit_srv, cmd).await?;
        }
        // ── lane: agy ─────────────────────────────────────────────────────
        //    agy: add new items at the end of this lane.
        // ── end of agy lane header ──
        cmd @ (BackendCommand::LoadAgyRuns { .. }
        | BackendCommand::LoadAgySteps { .. }
        | BackendCommand::LoadAgyDiff { .. }
        | BackendCommand::LoadAgyRawOutput { .. }
        | BackendCommand::LoadAgyCatalogs { .. }
        | BackendCommand::StopAgyRun { .. }
        | BackendCommand::SteerAgyRun { .. }) => {
            cmd_agy::handle(client, emit, emit_srv, cmd).await?;
        }
        // Handled in the worker loop (`spawn.rs`); it never reaches this dispatcher.
        BackendCommand::StartAgyPolling { .. } | BackendCommand::StopAgyPolling => {}
        // ── lane: pip_voice ───────────────────────────────────────────────
        //    pip_voice: add new items at the end of this lane.
        // ── end of pip_voice lane header ──
        // Handled in the worker loop (`spawn/mod.rs`); they never reach this dispatcher.
        BackendCommand::StartDictation { .. }
        | BackendCommand::StopDictation { .. }
        | BackendCommand::AbortDictation { .. }
        | BackendCommand::AssistantAsk { .. }
        | BackendCommand::StopAssistantTurn { .. }
        | BackendCommand::AssistantPrepareSpeech
        | BackendCommand::AssistantPrefetchSpeech { .. }
        | BackendCommand::AssistantSpeak { .. }
        | BackendCommand::AssistantStopSpeech => {}
        // ── lane: notify ──────────────────────────────────────────────────
        //    notify: add new items at the end of this lane.
        // ── end of notify lane header ──
        // ── lane: protocol ────────────────────────────────────────────────
        //    protocol: add new items at the end of this lane.
        // ── end of protocol lane header ──
        // Handled in the worker loop (`spawn/connect.rs` `ConnectAttempts`); they never reach
        // this dispatcher.
        BackendCommand::TryConnect { .. }
        | BackendCommand::CancelConnect
        | BackendCommand::ForgetSavedServer
        | BackendCommand::StopServersForQuit { .. } => {}
    }
    Ok(())
}
