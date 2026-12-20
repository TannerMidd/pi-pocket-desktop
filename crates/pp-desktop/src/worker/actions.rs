use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use pp_protocol::{ConversationId, PocketClient, ServerEvent};
use pp_state::AppAction;

use super::BackendEvent;

/// Runs one [`AppAction`] against the server.
///
/// `emit` sends server events; `emit_ev` sends desktop events, such as
/// [`BackendEvent::SwitchedToNewSession`].
pub(super) async fn handle_action(
    client: PocketClient,
    conn_id: Option<String>,
    seq: u64,
    bg_attempt_ids: Arc<Mutex<HashMap<(ConversationId, u64), String>>>,
    action: AppAction,
    emit: &Arc<dyn Fn(ServerEvent) + Send + Sync>,
    emit_ev: &Arc<dyn Fn(BackendEvent) + Send + Sync>,
) -> Result<(), pp_protocol::ProtocolError> {
    match action {
        // Lanes: a package appends new items only at the end of its own lane.
        // ── lane: sessions.list ───────────────────────────────────────────
        //    sessions.list: add new items at the end of this lane.
        // ── end of sessions.list lane header ──
        // One switch owner (TR-01, TR-13): only `SwitchSession` posts `/api/switch`. A command
        // that makes a session (`CreateSession`, `Fork`, `ContinuePiSession`, `ForkSession`,
        // `ResendEntry`) emits `BackendEvent::SwitchedToNewSession`, and `select_session` sends
        // the one `SwitchSession` with the next counter value. The worker loop still grows the
        // counter for `ForkSession` and `ResendEntry` too (`spawn/mod.rs`): that leaves gaps, which
        // are harmless, because the server needs growing numbers, not consecutive ones.
        // The worker loop runs `SwitchSession` itself (`spawn/connect.rs` `switch_session`, TR-02):
        // it owns the wanted-session slot and the reconnect wake. This arm serves a direct
        // `execute_command` call and posts the same way: a failed switch is no error.
        AppAction::SwitchSession(id) => {
            super::spawn::post_switch(&client, conn_id.as_deref(), id, seq).await;
        }
        AppAction::CreateSession {
            cwd,
            title,
            worktree,
        } => {
            let new_id = client
                .create_session(Some(&cwd), title.as_deref(), worktree)
                .await?;
            emit_ev(BackendEvent::SwitchedToNewSession(new_id));
        }
        AppAction::BrowseFs { path, hidden } => {
            let fs = client.browse_fs(path.as_deref(), hidden).await?;
            emit(ServerEvent::FsLoaded(fs));
        }
        // ── lane: sessions.actions ────────────────────────────────────────
        //    sessions.actions: add new items at the end of this lane.
        // ── end of sessions.actions lane header ──
        AppAction::UpdateSession {
            id,
            title,
            archived,
        } => {
            client
                .update_session(id, title.as_deref(), archived)
                .await?;
        }
        AppAction::Fork {
            id,
            entry_id,
            worktree,
        } => {
            let forked = client.fork(id, entry_id, worktree).await?;
            emit_ev(BackendEvent::SwitchedToNewSession(forked));
        }
        AppAction::RemoveWorktree { id, force } => match client.remove_worktree(id, force).await {
            Ok(()) => {
                emit_ev(BackendEvent::WorktreeRemoved { conv_id: id });
            }
            Err(pp_protocol::ProtocolError::Api {
                status: 409,
                ref message,
            }) if message.to_ascii_lowercase().contains("uncommitted changes") => {
                emit_ev(BackendEvent::WorktreeRemoveDirty { conv_id: id });
            }
            Err(err) => {
                emit_ev(BackendEvent::WorktreeRemoveFailed { conv_id: id });
                return Err(err);
            }
        },
        // ── lane: sessions.find ───────────────────────────────────────────
        //    sessions.find: add new items at the end of this lane.
        // ── end of sessions.find lane header ──
        // ── lane: conversation ────────────────────────────────────────────
        //    conversation: add new items at the end of this lane.
        // ── end of conversation lane header ──
        AppAction::ConfigurePip {
            id,
            model,
            thinking_level,
        } => {
            client
                .configure_pip(id, model.as_ref(), thinking_level.as_deref())
                .await?;
        }
        AppAction::Configure {
            id,
            model,
            thinking_level,
            cwd,
        } => {
            client
                .configure(
                    id,
                    model.as_ref(),
                    thinking_level.as_deref(),
                    cwd.as_deref(),
                )
                .await?;
        }
        AppAction::SetPlan { id, on } => {
            client.set_plan(id, on).await?;
        }
        AppAction::ApprovePlan(id) => {
            client.approve_plan(id).await?;
        }
        AppAction::Compact(id) => {
            client.compact(id, None).await?;
        }
        AppAction::Reset(id) => {
            client.reset(id, None).await?;
        }
        AppAction::LoadBranches(id) => {
            let branches = client.get_branches(id).await?;
            emit(ServerEvent::BranchesLoaded {
                conversation_id: id,
                branches,
            });
        }
        AppAction::LoadPrompts(id) => {
            let prompts = client.get_prompts(id).await?;
            emit(ServerEvent::PromptsLoaded {
                conversation_id: id,
                prompts,
            });
        }
        AppAction::SwitchBranch {
            id,
            name,
            create,
            track,
        } => {
            let _ = client
                .switch_branch(id, &name, create, track.as_deref())
                .await?;
            let branches = client.get_branches(id).await?;
            emit(ServerEvent::BranchesLoaded {
                conversation_id: id,
                branches,
            });
        }
        AppAction::SetInstructions { id, text } => {
            client.set_instructions(id, &text).await?;
        }
        AppAction::CompactWithInstructions { id, instructions } => {
            client.compact(id, instructions.as_deref()).await?;
        }
        AppAction::ResetWithNote { id, note } => {
            client.reset(id, note.as_deref()).await?;
        }
        // ── lane: composer.send ───────────────────────────────────────────
        //    composer.send: add new items at the end of this lane.
        // ── end of composer.send lane header ──
        AppAction::Submit { id, text, mode } => {
            let req_id = PocketClient::new_request_id();
            client
                .submit(id, &text, &req_id, Some(mode.as_api_str()), &[])
                .await?;
        }
        AppAction::RunShell {
            id,
            command,
            context,
        } => {
            let task_id = client.run_shell(id, &command, context).await?;
            // This window lists the command it started at once (X-119, web `pendingShells`).
            emit_ev(BackendEvent::ShellStarted {
                conv_id: id,
                task_id,
                command: command.clone(),
            });
            // The pending `!` row (with Stop) reads the Running board: reload it at once, and
            // list the new task when the board was read before the task showed (P-088).
            match client.get_running_board().await {
                Ok(mut board) => {
                    if let Some(session) = board.sessions.iter_mut().find(|s| s.id == id)
                        && !session.tasks.iter().any(|t| t.id == task_id)
                    {
                        session.tasks.push(pp_protocol::types::RunningBoardTask {
                            id: task_id,
                            kind: "pocket.shell".into(),
                            label: format!("running {command}"),
                            status: "running".into(),
                            conversation_id: Some(id),
                            subagent: None,
                        });
                    }
                    emit(ServerEvent::RunningBoardLoaded(board));
                }
                Err(err) => {
                    tracing::warn!("Running board reload after RunShell failed: {err}");
                }
            }
        }
        // ── lane: composer.queue ──────────────────────────────────────────
        //    composer.queue: add new items at the end of this lane.
        // ── end of composer.queue lane header ──
        AppAction::Withdraw { id, submission_id } => {
            client.withdraw(id, submission_id).await?;
        }
        AppAction::MoveQueued {
            id,
            submission_id,
            mode,
        } => {
            client
                .move_queued(id, submission_id, mode.as_api_str())
                .await?;
        }
        AppAction::HeldSend(id) => {
            let _ = client.held_action(id, "send", None).await?;
        }
        AppAction::HeldDrop { id, key } => {
            let _ = client.held_action(id, "drop", Some(&key)).await?;
        }
        // ── lane: composer.input ──────────────────────────────────────────
        //    composer.input: add new items at the end of this lane.
        // ── end of composer.input lane header ──
        // ── lane: composer.slash ──────────────────────────────────────────
        //    composer.slash: add new items at the end of this lane.
        // ── end of composer.slash lane header ──
        // ── lane: transcript.view ─────────────────────────────────────────
        //    transcript.view: add new items at the end of this lane.
        // ── end of transcript.view lane header ──
        // ── lane: transcript.tools ────────────────────────────────────────
        //    transcript.tools: add new items at the end of this lane.
        // ── end of transcript.tools lane header ──
        // ── lane: transcript.cards ────────────────────────────────────────
        //    transcript.cards: add new items at the end of this lane.
        // ── end of transcript.cards lane header ──
        AppAction::RespondApproval { approval_id, allow } => {
            client.respond_approval(&approval_id, allow).await?;
        }
        AppAction::LoadArtifacts => {
            let items = client.get_artifacts().await?;
            emit(ServerEvent::ArtifactsLoaded(items));
        }
        AppAction::DeleteArtifact { id, artifact_id } => {
            client.delete_artifact(id, &artifact_id).await?;
            let items = client.get_artifacts().await?;
            emit(ServerEvent::ArtifactsLoaded(items));
        }
        AppAction::ActSurface {
            id,
            surface_id,
            pv,
            set,
            event,
        } => {
            match client
                .act_surface(id, &surface_id, pv, set, event.as_deref())
                .await
            {
                Ok(resp) => {
                    emit_ev(BackendEvent::SurfaceActed {
                        conv_id: id,
                        surface_id,
                        rev: resp.rev,
                    });
                }
                Err(err) => {
                    emit_ev(BackendEvent::SurfaceActionFailed {
                        conv_id: id,
                        surface_id,
                        error: super::user_facing_error(&err),
                    });
                }
            }
        }
        // ── lane: transcript.live ─────────────────────────────────────────
        //    transcript.live: add new items at the end of this lane.
        // ── end of transcript.live lane header ──
        AppAction::Abort(id) => {
            client.abort(id).await?;
        }
        AppAction::TurnsAction { id, action } => {
            client.turns_action(id, &action, None).await?;
        }
        // ── lane: settings.providers ──────────────────────────────────────
        //    settings.providers: add new items at the end of this lane.
        // ── end of settings.providers lane header ──
        AppAction::LoadProviders => {
            let rows = client.get_providers().await?;
            emit(ServerEvent::ProvidersLoaded(rows));
            if let Ok(custom) = client.get_custom_providers().await {
                emit(ServerEvent::CustomProvidersLoaded(custom));
            }
            if let Ok(classifiers) = client.get_classifier_models().await {
                emit(ServerEvent::ClassifierModelsLoaded(classifiers));
            }
        }
        AppAction::ProviderLogin {
            provider_id,
            login_type,
        } => {
            let _flow_id = client.provider_login(&provider_id, &login_type).await?;
        }
        AppAction::ProviderLogout(provider_id) => {
            client.provider_logout(&provider_id).await?;
            let rows = client.get_providers().await?;
            emit(ServerEvent::ProvidersLoaded(rows));
        }
        AppAction::AnswerAuthPrompt {
            flow_id,
            prompt_id,
            value,
            cancel,
        } => {
            client
                .answer_auth_prompt(&flow_id, &prompt_id, value.as_deref(), cancel)
                .await?;
        }
        AppAction::CancelAuthFlow(flow_id) => {
            client.cancel_auth_flow(&flow_id).await?;
        }
        AppAction::CreateCustomProvider {
            name,
            base_url,
            api_key,
            no_key,
        } => {
            let _ = client
                .create_custom_provider(&name, &base_url, api_key.as_deref(), no_key)
                .await?;
            let custom = client.get_custom_providers().await?;
            emit(ServerEvent::CustomProvidersLoaded(custom));
        }
        AppAction::DeleteCustomProvider(id) => {
            client.delete_custom_provider(&id).await?;
            let custom = client.get_custom_providers().await?;
            emit(ServerEvent::CustomProvidersLoaded(custom));
        }
        // ── lane: settings.server ─────────────────────────────────────────
        //    settings.server: add new items at the end of this lane.
        // ── end of settings.server lane header ──
        AppAction::RestartServer => {
            client.restart_server().await?;
            emit(ServerEvent::Notice(pp_protocol::types::NoticeEvent {
                level: "info".into(),
                message: "Restarting… Running work continues after the restart.".into(),
                link: None,
                server_origin: super::server_origin_of(client.base_url()),
            }));
        }
        AppAction::SetModelAutoCompact { model, tokens } => {
            let map = client.set_model_auto_compact(&model, tokens).await?;
            emit(ServerEvent::ModelAutoCompactUpdated(map));
        }
        AppAction::UpdateServerSetting { key, value } => {
            client.update_setting(&key, value).await?;
        }
        AppAction::SetSubagentModel { model, allowed } => {
            let list = client.set_subagent_model(&model, allowed).await?;
            emit(ServerEvent::SubagentModelsUpdated(list));
        }
        AppAction::RefreshModels => match client.refresh_models().await {
            Ok(result) => {
                emit_ev(BackendEvent::ModelsRefreshed(result.clone()));
                let mut notice = model_refresh_notice(&result);
                notice.server_origin = super::server_origin_of(client.base_url());
                emit(ServerEvent::Notice(notice));
            }
            Err(err) => {
                let message = super::user_facing_error(&err);
                emit_ev(BackendEvent::ModelsRefreshFailed(message));
                return Err(err);
            }
        },
        AppAction::InstallGuardModel => {
            let resp = client.install_guard_model().await?;
            emit(ServerEvent::ExtensionsLoaded(resp));
        }
        // ── lane: settings.usage ──────────────────────────────────────────
        //    settings.usage: add new items at the end of this lane.
        // ── end of settings.usage lane header ──
        AppAction::LoadUsage => match client.get_usage().await {
            Ok(snap) => {
                emit(ServerEvent::UsageSnapshotLoaded(snap));
                emit_ev(BackendEvent::UsageLoaded);
            }
            Err(err) => {
                emit_ev(BackendEvent::UsageLoadFailed {
                    error: super::user_facing_error(&err),
                });
                return Err(err);
            }
        },
        AppAction::RefreshUsage(provider) => {
            match client.refresh_usage(provider.as_deref()).await {
                Ok(result) => {
                    emit(ServerEvent::UsageSnapshotLoaded(result.snapshot()));
                    emit_ev(BackendEvent::UsageRefreshed(result));
                }
                Err(err) => {
                    emit_ev(BackendEvent::UsageRefreshFailed {
                        error: super::user_facing_error(&err),
                    });
                    return Err(err);
                }
            }
        }
        AppAction::LoadSpend => {
            let summary = client.get_spend().await?;
            emit(ServerEvent::SpendLoaded(summary));
        }
        AppAction::SetSessionBudget { session, budget } => {
            match client.set_session_budget(session, budget).await {
                Ok(summary) => {
                    emit(ServerEvent::SpendLoaded(summary));
                    emit_ev(BackendEvent::SpendBudgetSaved);
                }
                Err(err) => {
                    emit_ev(BackendEvent::SpendBudgetFailed {
                        error: super::user_facing_error(&err),
                    });
                    return Err(err);
                }
            }
        }
        // ── lane: tools.memory_schedules ──────────────────────────────────
        //    tools.memory_schedules: add new items at the end of this lane.
        // ── end of tools.memory_schedules lane header ──
        AppAction::LoadMemory { id, pending_all } => {
            let view = client.get_memory(id, pending_all).await?;
            emit(ServerEvent::MemoryLoaded {
                conversation_id: id,
                view,
            });
        }
        AppAction::AddMemory { id, text, scope } => {
            let _ = client.add_memory(id, &text, &scope).await?;
            let view = client.get_memory(id, false).await?;
            emit(ServerEvent::MemoryLoaded {
                conversation_id: id,
                view,
            });
        }
        AppAction::ApproveMemory {
            id,
            lesson_id,
            text,
            forget,
            pending_all,
        } => {
            let _ = client
                .approve_memory(id, &lesson_id, text.as_deref(), forget, pending_all)
                .await?;
            let view = client.get_memory(id, pending_all).await?;
            emit(ServerEvent::MemoryLoaded {
                conversation_id: id,
                view,
            });
        }
        AppAction::DiscardMemory {
            id,
            lesson_id,
            pending_all,
        } => {
            let _ = client.discard_memory(id, &lesson_id, pending_all).await?;
            let view = client.get_memory(id, pending_all).await?;
            emit(ServerEvent::MemoryLoaded {
                conversation_id: id,
                view,
            });
        }
        AppAction::RemoveMemory { id, lesson_id } => {
            let _ = client.remove_memory(id, &lesson_id).await?;
            let view = client.get_memory(id, false).await?;
            emit(ServerEvent::MemoryLoaded {
                conversation_id: id,
                view,
            });
        }
        AppAction::CreateSchedule {
            id,
            when,
            compact_before,
        } => {
            let schedule = pp_protocol::types::NewSchedule {
                when: Some(when),
                zone: super::cmd_schedules::device_iana_zone(),
                compact_before: compact_before.then_some(true),
                ..Default::default()
            };
            let _ = client.add_schedule(id, &schedule).await?;
        }
        AppAction::PauseSchedule {
            id,
            schedule_id,
            paused,
        } => {
            let _ = client.pause_schedule(id, &schedule_id, paused).await?;
        }
        AppAction::CancelSchedule { id, schedule_id } => {
            client.cancel_schedule(id, &schedule_id).await?;
        }
        // ── lane: tools.hooks_background ──────────────────────────────────
        //    tools.hooks_background: add new items at the end of this lane.
        // ── end of tools.hooks_background lane header ──
        AppAction::LoadBackground(id) => {
            let resp = client.get_background(id).await?;
            if let Ok(mut map) = bg_attempt_ids.lock() {
                for t in &resp.tasks {
                    map.insert((id, t.task_id), t.id.clone());
                }
            }
            emit(ServerEvent::BackgroundLoaded {
                conversation_id: id,
                tasks: resp.tasks,
            });
        }
        AppAction::LoadBackgroundOutput { id, task_id } => {
            let cached_attempt = bg_attempt_ids
                .lock()
                .ok()
                .and_then(|map| map.get(&(id, task_id)).cloned());
            let attempt_id = if let Some(aid) = cached_attempt {
                aid
            } else {
                // Refresh task list so we resolve durable `taskId` -> string attempt `id` (e.g. "000202")
                let mut resolved = None;
                if let Ok(resp) = client.get_background(id).await {
                    if let Ok(mut map) = bg_attempt_ids.lock() {
                        for t in &resp.tasks {
                            if t.task_id == task_id {
                                resolved = Some(t.id.clone());
                            }
                            map.insert((id, t.task_id), t.id.clone());
                        }
                    }
                    emit(ServerEvent::BackgroundLoaded {
                        conversation_id: id,
                        tasks: resp.tasks,
                    });
                }
                resolved.unwrap_or_else(|| task_id.to_string())
            };
            let output = client
                .get_background_output(id, &attempt_id, None, Some(20_000))
                .await?;
            emit(ServerEvent::BackgroundOutputLoaded {
                conversation_id: id,
                task_id,
                output,
            });
        }
        AppAction::StopBackground { id, task_id } => {
            client.stop_background(id, task_id).await?;
            let resp = client.get_background(id).await?;
            if let Ok(mut map) = bg_attempt_ids.lock() {
                for t in &resp.tasks {
                    map.insert((id, t.task_id), t.id.clone());
                }
            }
            emit(ServerEvent::BackgroundLoaded {
                conversation_id: id,
                tasks: resp.tasks,
            });
        }
        AppAction::LoadHooks => {
            let hooks = client.get_hooks().await?;
            emit(ServerEvent::HooksLoaded(hooks));
        }
        AppAction::CreateHook {
            target,
            name,
            instructions,
        } => {
            let _ = client.create_hook(target, &name, &instructions).await?;
            let hooks = client.get_hooks().await?;
            emit(ServerEvent::HooksLoaded(hooks));
        }
        AppAction::RemoveHook(hook_id) => {
            client.remove_hook(&hook_id).await?;
            let hooks = client.get_hooks().await?;
            emit(ServerEvent::HooksLoaded(hooks));
        }
        AppAction::RemoveRepoWatch(watch_id) => {
            client.remove_repo_watch(&watch_id).await?;
            let hooks = client.get_hooks().await?;
            emit(ServerEvent::HooksLoaded(hooks));
        }
        AppAction::LoadPiSessions(q) => {
            let resp = client.get_pi_sessions(q.as_deref()).await?;
            emit(ServerEvent::PiSessionsLoaded(resp.sessions));
        }
        AppAction::ContinuePiSession(path) => {
            let new_id = client.continue_pi_session(&path).await?;
            emit_ev(BackendEvent::SwitchedToNewSession(new_id));
        }
        // ── lane: boards.running ──────────────────────────────────────────
        //    boards.running: add new items at the end of this lane.
        // ── end of boards.running lane header ──
        AppAction::LoadRunningBoard => {
            let board = client.get_running_board().await?;
            emit(ServerEvent::RunningBoardLoaded(board));
        }
        // ── lane: boards.team ─────────────────────────────────────────────
        //    boards.team: add new items at the end of this lane.
        // ── end of boards.team lane header ──
        // `seq` is the peeks counter of the worker loop (TR-05). With no open connection this
        // sends nothing: the next `hello` subscribes again (TR-04).
        AppAction::SubscribePeeks(ids) => {
            if let Some(cid) = conn_id {
                client.subscribe_peeks(&cid, &ids, seq).await?;
            }
        }
        // The board subscription is `BackendCommand::SubscribeSubagents`, which has its own
        // order number (TR-05).
        AppAction::LoadSubagentsBoard => {
            let entries = client.get_subagents_board().await?;
            emit(ServerEvent::SubagentsBoardLoaded(entries));
        }
        // ── lane: panels.changes ──────────────────────────────────────────
        //    panels.changes: add new items at the end of this lane.
        // ── end of panels.changes lane header ──
        AppAction::LoadChanges(id) => {
            let changes = client.get_changes(id).await.inspect_err(|err| {
                emit_ev(BackendEvent::ChangesLoadFailed {
                    conv_id: id,
                    error: super::user_facing_error(err),
                });
            })?;
            let first_path = changes.files.first().map(|f| f.path.clone());
            emit(ServerEvent::ChangesLoaded {
                conversation_id: id,
                changes,
            });
            if let Some(p) = first_path
                && let Ok(patch) = client.get_diff(id, &p).await
            {
                emit(ServerEvent::DiffLoaded {
                    conversation_id: id,
                    path: p,
                    patch,
                });
            }
        }
        AppAction::LoadDiff { id, path } => {
            let patch = client.get_diff(id, &path).await?;
            emit(ServerEvent::DiffLoaded {
                conversation_id: id,
                path,
                patch,
            });
        }
        AppAction::RevertChange { id, path, is_new } => {
            client.revert_change(id, &path).await?;
            emit(ServerEvent::Notice(pp_protocol::types::NoticeEvent {
                level: "info".into(),
                message: crate::ui::inspector::revert_notice_text(&path, is_new),
                link: None,
                server_origin: super::server_origin_of(client.base_url()),
            }));
            let changes = client.get_changes(id).await?;
            emit(ServerEvent::ChangesLoaded {
                conversation_id: id,
                changes,
            });
        }
        // ── lane: panels.files_browser ────────────────────────────────────
        //    panels.files_browser: add new items at the end of this lane.
        // ── end of panels.files_browser lane header ──
        AppAction::LoadFiles(id) => {
            let resp = client.list_files(id).await?;
            emit(ServerEvent::FilesLoaded {
                conversation_id: id,
                files: resp.files,
            });
        }
        AppAction::ViewFile {
            id,
            path,
            request_id,
        } => {
            let result = client
                .view_file(id, &path)
                .await
                .map_err(|err| super::user_facing_error(&err));
            emit(ServerEvent::FileViewed {
                conversation_id: id,
                request_id,
                result,
            });
        }
        AppAction::LoadBrowser(id) => {
            let state = client.get_browser_state(id).await?;
            emit(ServerEvent::BrowserStateLoaded {
                conversation_id: id,
                state,
            });
            if let Ok(entries) = client.get_browser_console(id).await {
                emit(ServerEvent::BrowserConsoleLoaded {
                    conversation_id: id,
                    entries,
                });
            }
            if let Ok(servers) = client.get_browser_servers(id).await {
                emit(ServerEvent::BrowserServersLoaded {
                    conversation_id: id,
                    servers,
                });
            }
        }
        AppAction::BrowserAction { id, action, body } => {
            let state = client.browser_action(id, &action, body).await?;
            emit(ServerEvent::BrowserStateLoaded {
                conversation_id: id,
                state,
            });
        }
        // ── lane: people ──────────────────────────────────────────────────
        //    people: add new items at the end of this lane.
        // ── end of people lane header ──
        AppAction::SendChat {
            id,
            text,
            quote_entry_id,
        } => {
            let req_id = PocketClient::new_request_id();
            let _ = client.send_chat(id, &text, &req_id, quote_entry_id).await?;
        }
        AppAction::ToggleReaction {
            id,
            entry_id,
            emoji,
        } => {
            client.toggle_reaction(id, entry_id, &emoji).await?;
        }
        AppAction::TogglePin { id, entry_id } => {
            let _ = client.toggle_pin(id, entry_id).await?;
        }
        AppAction::SaveNotes { id, text, rev } => {
            let notes = client.save_notes(id, &text, rev).await?;
            emit(ServerEvent::Notes(notes));
        }
        // ── lane: appearance ──────────────────────────────────────────────
        //    appearance: add new items at the end of this lane.
        // ── end of appearance lane header ──
        // ── lane: extensions.ui ───────────────────────────────────────────
        //    extensions.ui: add new items at the end of this lane.
        // ── end of extensions.ui lane header ──
        AppAction::LoadExtensions => {
            let resp = client.get_extensions().await?;
            emit(ServerEvent::ExtensionsLoaded(resp));
        }
        AppAction::SetExtensionEnabled { file, enabled } => {
            let resp = client.set_extension_enabled(&file, enabled).await?;
            emit(ServerEvent::ExtensionsLoaded(resp));
        }
        AppAction::ReloadExtension(file) => {
            let resp = client.reload_extension(&file).await?;
            emit(ServerEvent::ExtensionsLoaded(resp));
        }
        AppAction::LoadExtensionSettings(slug) => {
            let schema = client.get_extension_settings(&slug).await?;
            emit(ServerEvent::ExtensionSettingsLoaded { slug, schema });
        }
        AppAction::SaveExtensionSettings { slug, patch } => {
            let schema = client.put_extension_settings(&slug, patch).await?;
            emit(ServerEvent::ExtensionSettingsLoaded { slug, schema });
            emit(ServerEvent::Notice(pp_protocol::types::NoticeEvent {
                level: "info".into(),
                link: None,
                message: "Extension settings saved".into(),
                server_origin: super::server_origin_of(client.base_url()),
            }));
        }
        AppAction::RunExtensionCommand {
            id,
            command_id,
            args,
        } => {
            let req_id = PocketClient::new_request_id();
            let receipt = client
                .run_extension_command(id, &command_id, &args, &req_id)
                .await?;
            if receipt.kind == "toast"
                && let Some(msg) = receipt.message
            {
                emit(ServerEvent::Notice(pp_protocol::types::NoticeEvent {
                    level: receipt.level.unwrap_or_else(|| "info".into()),
                    link: None,
                    message: msg,
                    server_origin: super::server_origin_of(client.base_url()),
                }));
            }
        }
        AppAction::StopExtensionCommand { id, task_id } => {
            client.stop_extension_command(id, task_id).await?;
        }
        // ── lane: extensions.gallery ──────────────────────────────────────
        //    extensions.gallery: add new items at the end of this lane.
        // ── end of extensions.gallery lane header ──
        AppAction::LoadGallery { refresh } => {
            let index = client.gallery_index(refresh).await?;
            emit(ServerEvent::GalleryIndexLoaded(index));
            if let Ok(reach) = client.gallery_reach().await {
                emit(ServerEvent::GalleryReachLoaded(reach));
            }
        }
        AppAction::GalleryInstall {
            name,
            pin,
            enable_file,
        } => {
            let _ = client.gallery_install(&name, &pin).await?;
            if let Some(file) = enable_file {
                let resp = client.set_extension_enabled(&file, true).await?;
                emit(ServerEvent::ExtensionsLoaded(resp));
            } else if let Ok(resp) = client.get_extensions().await {
                emit(ServerEvent::ExtensionsLoaded(resp));
            }
            if let Ok(index) = client.gallery_index(false).await {
                emit(ServerEvent::GalleryIndexLoaded(index));
            }
            if let Ok(themes) = client.get_themes().await {
                emit(ServerEvent::Themes(themes));
            }
        }
        AppAction::GalleryPreviewUpdate(name) => {
            let preview = client.gallery_update_preview(&name).await?;
            emit(ServerEvent::GalleryUpdatePreviewLoaded(preview));
        }
        AppAction::GalleryApplyUpdate { name, pin, enabled } => {
            let _ = client.gallery_update_apply(&name, &pin, enabled).await?;
            if let Ok(resp) = client.get_extensions().await {
                emit(ServerEvent::ExtensionsLoaded(resp));
            }
            if let Ok(index) = client.gallery_index(true).await {
                emit(ServerEvent::GalleryIndexLoaded(index));
            }
            if let Ok(themes) = client.get_themes().await {
                emit(ServerEvent::Themes(themes));
            }
        }
        AppAction::GalleryUninstall(name) => {
            client.gallery_uninstall(&name).await?;
            if let Ok(resp) = client.get_extensions().await {
                emit(ServerEvent::ExtensionsLoaded(resp));
            }
            if let Ok(index) = client.gallery_index(false).await {
                emit(ServerEvent::GalleryIndexLoaded(index));
            }
            if let Ok(themes) = client.get_themes().await {
                emit(ServerEvent::Themes(themes));
            }
        }
        // ── lane: extensions.relay ────────────────────────────────────────
        //    extensions.relay: add new items at the end of this lane.
        // ── end of extensions.relay lane header ──
        // ── lane: extensions.sandbox ──────────────────────────────────────
        //    extensions.sandbox: add new items at the end of this lane.
        // ── end of extensions.sandbox lane header ──
        // ── lane: design ──────────────────────────────────────────────────
        //    design: add new items at the end of this lane.
        // ── end of design lane header ──
        // ── lane: agy ─────────────────────────────────────────────────────
        //    agy: add new items at the end of this lane.
        // ── end of agy lane header ──
        // ── lane: pip_voice ───────────────────────────────────────────────
        //    pip_voice: add new items at the end of this lane.
        // ── end of pip_voice lane header ──
        // `seq` is the PiP counter of the worker loop (TR-05). With no open connection this sends
        // nothing: the next `hello` turns the PiP view on again (TR-04).
        AppAction::TogglePip(on) => {
            if let Some(cid) = conn_id {
                let result = client.toggle_pip(&cid, on, seq).await;
                if on && !matches!(&result, Ok(Some(pip)) if pip.id > 0) {
                    emit_ev(BackendEvent::PipOpenFailed);
                }
                emit(ServerEvent::PipUpdated(result?));
            } else if on {
                emit_ev(BackendEvent::PipOpenFailed);
            }
        }
        // ── lane: notify ──────────────────────────────────────────────────
        //    notify: add new items at the end of this lane.
        // ── end of notify lane header ──
        // ── lane: protocol ────────────────────────────────────────────────
        //    protocol: add new items at the end of this lane.
        // ── end of protocol lane header ──
        AppAction::Connect { .. } | AppAction::SpawnLocalServer => {}
    }
    Ok(())
}

/// Formats the completion summary of `POST /api/models/refresh` (`web/model-refresh.js:40-47`).
pub(crate) fn model_refresh_summary(result: &pp_protocol::types::ModelRefreshResult) -> String {
    let counts = if result.added == 0 && result.removed == 0 {
        format!("No model changes. {} models available.", result.total)
    } else {
        format!(
            "Models refreshed: {} added, {} removed. {} models available.",
            result.added, result.removed, result.total
        )
    };
    let prefix = if result.offline {
        "Offline: reloaded cached models and configuration. "
    } else {
        ""
    };
    format!("{prefix}{counts}")
}

/// Formats the `POST /api/models/refresh` result notice to match `web/model-refresh.js:24-27, 40-47`.
pub(crate) fn model_refresh_notice(
    result: &pp_protocol::types::ModelRefreshResult,
) -> pp_protocol::types::NoticeEvent {
    let summary = model_refresh_summary(result);
    let has_errors = !result.errors.is_empty();
    let suffix = if has_errors {
        " Some providers could not refresh. See Providers for details."
    } else {
        ""
    };
    pp_protocol::types::NoticeEvent {
        level: if has_errors { "error" } else { "info" }.to_string(),
        message: format!("{summary}{suffix}"),
        link: None,
        server_origin: None,
    }
}
