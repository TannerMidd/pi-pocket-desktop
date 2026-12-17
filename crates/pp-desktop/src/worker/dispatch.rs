use std::collections::HashMap;
use std::sync::atomic::AtomicU64;
use std::sync::{Arc, Mutex};

use pp_protocol::{ConversationId, PocketClient, ServerEvent};
use pp_state::AppAction;
use tracing::warn;

use super::{
    BackendCommand, BackendEvent, actions, cmd_agy, cmd_composer, cmd_conversation, cmd_design,
    cmd_extensions, cmd_panels, cmd_sessions, cmd_settings, cmd_tools,
};

/// Runs a single [`BackendCommand`], turning errors into `ServerEvent::ActionError` ONLY for
/// user-initiated commands. Passive/background commands log with `warn!` and emit per-feature
/// quiet failure events where applicable.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn execute_command(
    client: PocketClient,
    conn_id: Option<String>,
    tab_id: String,
    seq: u64,
    subagents_seq: Arc<AtomicU64>,
    bg_attempt_ids: Arc<Mutex<HashMap<(ConversationId, u64), String>>>,
    cmd: BackendCommand,
    emit: &Arc<dyn Fn(BackendEvent) + Send + Sync>,
    emit_srv: &Arc<dyn Fn(ServerEvent) + Send + Sync>,
) {
    let passive = cmd.is_passive();
    if let Err(err) = handle_command(
        client,
        conn_id,
        tab_id,
        seq,
        subagents_seq,
        bg_attempt_ids,
        cmd,
        emit,
        emit_srv,
    )
    .await
    {
        if passive {
            warn!("Passive backend command failed: {err}");
        } else {
            warn!("Backend command failed: {err}");
            emit_srv(ServerEvent::ActionError(err.to_string()));
        }
    }
}

/// Sends each [`BackendCommand`] to the handler of its area (one `cmd_*.rs` file per area group).
///
/// This `match` is exhaustive: a new command does not compile until it is routed here.
#[allow(clippy::too_many_arguments)]
async fn handle_command(
    client: PocketClient,
    conn_id: Option<String>,
    tab_id: String,
    seq: u64,
    subagents_seq: Arc<AtomicU64>,
    bg_attempt_ids: Arc<Mutex<HashMap<(ConversationId, u64), String>>>,
    cmd: BackendCommand,
    emit: &Arc<dyn Fn(BackendEvent) + Send + Sync>,
    emit_srv: &Arc<dyn Fn(ServerEvent) + Send + Sync>,
) -> Result<(), pp_protocol::ProtocolError> {
    match cmd {
        // ── area: panels (browser state load) ──
        cmd @ BackendCommand::App(AppAction::LoadBrowser(_)) => {
            cmd_panels::handle(client, emit, emit_srv, cmd).await?;
        }
        BackendCommand::App(action) => {
            actions::handle_action(client, conn_id, seq, bg_attempt_ids, action, emit_srv).await?;
        }
        // ── area: sessions ──
        cmd @ (BackendCommand::MarkSeen { .. }
        | BackendCommand::SetFolderFavorite { .. }
        | BackendCommand::CreateFolder { .. }) => {
            cmd_sessions::handle(client, emit_srv, cmd).await?;
        }
        // ── area: conversation, transcript ──
        cmd @ (BackendCommand::LoadWorktreePreview { .. }
        | BackendCommand::LoadEarlierContext { .. }
        | BackendCommand::LoadEarlierHistory { .. }
        | BackendCommand::LoadFullEntry { .. }
        | BackendCommand::ExportMarkdown { .. }
        | BackendCommand::RespondApprovalWithValues { .. }
        | BackendCommand::FetchEntryImage { .. }) => {
            cmd_conversation::handle(client, emit, emit_srv, cmd).await?;
        }
        // ── area: composer ──
        cmd @ (BackendCommand::ForkSession { .. }
        | BackendCommand::ResendEntry { .. }
        | BackendCommand::SubmitWithAttachments { .. }
        | BackendCommand::UploadAttachment { .. }) => {
            cmd_composer::handle(client, conn_id, seq, emit, emit_srv, cmd).await?;
        }
        // ── area: settings, people, appearance ──
        cmd @ (BackendCommand::CreateInvite { .. }
        | BackendCommand::CancelInvite { .. }
        | BackendCommand::ListUsers
        | BackendCommand::UpdateUser { .. }
        | BackendCommand::RemoveUser { .. }
        | BackendCommand::LoadDesktopTheme) => {
            cmd_settings::handle(client, emit_srv, cmd).await?;
        }
        // ── area: tools, boards ──
        cmd @ (BackendCommand::LoadArtifactContent { .. }
        | BackendCommand::LoadShares { .. }
        | BackendCommand::CreateShare { .. }
        | BackendCommand::RevokeShare { .. }
        | BackendCommand::DismissSubagent { .. }
        | BackendCommand::SetSubagentHidden { .. }
        | BackendCommand::SubscribeSubagents { .. }
        | BackendCommand::LoadRunningBoard
        | BackendCommand::LoadSubagentsBoard) => {
            cmd_tools::handle(client, conn_id, tab_id, subagents_seq, emit, emit_srv, cmd).await?;
        }
        // ── area: panels ──
        cmd @ (BackendCommand::SendBrowserInput { .. } | BackendCommand::FetchFileImage { .. }) => {
            cmd_panels::handle(client, emit, emit_srv, cmd).await?;
        }
        // ── area: extensions ──
        cmd @ (BackendCommand::LoadSessionTags
        | BackendCommand::UpdateSessionTags { .. }
        | BackendCommand::LoadAskSomeone { .. }
        | BackendCommand::CreateAskSomeoneLink { .. }
        | BackendCommand::DeleteAskSomeoneLink { .. }
        | BackendCommand::DeleteAskSomeone { .. }
        | BackendCommand::MarkAskSomeoneUsed { .. }
        | BackendCommand::LoadUpdatesStatus
        | BackendCommand::CheckUpdates
        | BackendCommand::ApplyUpdates { .. }
        | BackendCommand::CleanupPlan { .. }
        | BackendCommand::CleanupWorktrees { .. }
        | BackendCommand::CleanupRemove { .. }
        | BackendCommand::CleanupJob) => {
            cmd_extensions::handle(client, emit, emit_srv, cmd).await?;
        }
        // ── area: design ──
        cmd @ (BackendCommand::LoadDesignArtifacts { .. }
        | BackendCommand::LoadDesignDetail { .. }
        | BackendCommand::RenderDesignPreview { .. }
        | BackendCommand::ExportDesign { .. }
        | BackendCommand::RestoreDesignVersion { .. }
        | BackendCommand::AddDesignComment { .. }
        | BackendCommand::ToggleDesignComment { .. }
        | BackendCommand::DeleteDesignComment { .. }
        | BackendCommand::AcceptDesignFinding { .. }
        | BackendCommand::UnacceptDesignFinding { .. }
        | BackendCommand::LoadDesignSystem { .. }
        | BackendCommand::RunDesignCheck { .. }
        | BackendCommand::FixDesignExact { .. }) => {
            cmd_design::handle(client, emit, emit_srv, cmd).await?;
        }
        // ── area: agy ──
        cmd @ (BackendCommand::LoadAgyRuns { .. }
        | BackendCommand::LoadAgySteps { .. }
        | BackendCommand::LoadAgyDiff { .. }
        | BackendCommand::LoadAgyRawOutput { .. }
        | BackendCommand::StopAgyRun { .. }
        | BackendCommand::SteerAgyRun { .. }) => {
            cmd_agy::handle(client, emit, emit_srv, cmd).await?;
        }
        // Handled in the worker loop (`spawn.rs`); they never reach this dispatcher.
        BackendCommand::StartBrowserFrames { .. }
        | BackendCommand::StopBrowserFrames
        | BackendCommand::SetDesktopThemePolling { .. }
        | BackendCommand::StartAgyPolling { .. }
        | BackendCommand::StopAgyPolling
        | BackendCommand::SwitchAccessMode { .. } => {}
    }
    Ok(())
}
