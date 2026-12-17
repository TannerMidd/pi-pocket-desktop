use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use pp_protocol::{ConversationId, PocketClient, ServerEvent};
use pp_state::AppAction;

/// Runs one [`AppAction`] against the server.
pub(super) async fn handle_action(
    client: PocketClient,
    conn_id: Option<String>,
    seq: u64,
    bg_attempt_ids: Arc<Mutex<HashMap<(ConversationId, u64), String>>>,
    action: AppAction,
    emit: &Arc<dyn Fn(ServerEvent) + Send + Sync>,
) -> Result<(), pp_protocol::ProtocolError> {
    match action {
        AppAction::SwitchSession(id) => {
            if let Some(cid) = conn_id {
                client.switch_conversation(&cid, id, seq).await?;
            }
        }
        AppAction::CreateSession {
            cwd,
            title,
            worktree,
        } => {
            let new_id = client
                .create_session(Some(&cwd), title.as_deref(), worktree)
                .await?;
            if let Some(cid) = conn_id {
                client.switch_conversation(&cid, Some(new_id), seq + 1).await?;
            }
        }
        AppAction::UpdateSession {
            id,
            title,
            archived,
        } => {
            client
                .update_session(id, title.as_deref(), archived)
                .await?;
        }
        AppAction::Submit { id, text, mode } => {
            let req_id = PocketClient::new_request_id();
            client
                .submit(id, &text, &req_id, Some(mode.as_api_str()), &[])
                .await?;
        }
        AppAction::Abort(id) => {
            client.abort(id).await?;
        }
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
        AppAction::RespondApproval { approval_id, allow } => {
            client.respond_approval(&approval_id, allow).await?;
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
        AppAction::RunShell {
            id,
            command,
            context,
        } => {
            let _ = client.run_shell(id, &command, context).await?;
        }
        AppAction::Fork {
            id,
            entry_id,
            worktree,
        } => {
            let forked = client.fork(id, entry_id, worktree).await?;
            if let Some(cid) = conn_id {
                client.switch_conversation(&cid, Some(forked), seq + 1).await?;
            }
        }
        AppAction::Compact(id) => {
            client.compact(id, None).await?;
        }
        AppAction::Reset(id) => {
            client.reset(id, None).await?;
        }
        AppAction::LoadFiles(id) => {
            let resp = client.list_files(id).await?;
            emit(ServerEvent::FilesLoaded {
                conversation_id: id,
                files: resp.files,
            });
        }
        AppAction::ViewFile { id, path } => {
            let view = client.view_file(id, &path).await?;
            emit(ServerEvent::FileViewed {
                conversation_id: id,
                view,
            });
        }
        AppAction::LoadChanges(id) => {
            let changes = client.get_changes(id).await?;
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
        AppAction::RevertChange { id, path } => {
            client.revert_change(id, &path).await?;
            let changes = client.get_changes(id).await?;
            emit(ServerEvent::ChangesLoaded {
                conversation_id: id,
                changes,
            });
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
        AppAction::SwitchBranch { id, name, create } => {
            let _ = client.switch_branch(id, &name, create).await?;
            let branches = client.get_branches(id).await?;
            emit(ServerEvent::BranchesLoaded {
                conversation_id: id,
                branches,
            });
        }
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
        AppAction::TurnsAction { id, action } => {
            client.turns_action(id, &action, None).await?;
        }
        AppAction::BrowseFs { path, hidden } => {
            let fs = client.browse_fs(path.as_deref(), hidden).await?;
            emit(ServerEvent::FsLoaded(fs));
        }
        AppAction::SubscribePeeks(ids) => {
            if let Some(cid) = conn_id {
                client.subscribe_peeks(&cid, &ids).await?;
            }
        }
        AppAction::RestartServer => {
            client.restart_server().await?;
        }
        // --- Full Feature Parity Actions ---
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
        AppAction::SetInstructions { id, text } => {
            client.set_instructions(id, &text).await?;
        }
        AppAction::CompactWithInstructions { id, instructions } => {
            client.compact(id, instructions.as_deref()).await?;
        }
        AppAction::ResetWithNote { id, note } => {
            client.reset(id, note.as_deref()).await?;
        }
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
        AppAction::RefreshModels => {
            client.refresh_models().await?;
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
        AppAction::LoadUsage => {
            let snap = client.get_usage().await?;
            emit(ServerEvent::UsageSnapshotLoaded(snap));
        }
        AppAction::RefreshUsage(provider) => {
            let snap = client.refresh_usage(provider.as_deref()).await?;
            emit(ServerEvent::UsageSnapshotLoaded(snap));
        }
        AppAction::LoadSpend => {
            let summary = client.get_spend().await?;
            emit(ServerEvent::SpendLoaded(summary));
        }
        AppAction::SetSessionBudget { session, budget } => {
            let summary = client.set_session_budget(session, budget).await?;
            emit(ServerEvent::SpendLoaded(summary));
        }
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
            let _ = client.create_schedule(id, &when, compact_before).await?;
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
        AppAction::LoadArtifacts => {
            let items = client.get_artifacts().await?;
            emit(ServerEvent::ArtifactsLoaded(items));
        }
        AppAction::DeleteArtifact { id, artifact_id } => {
            client.delete_artifact(id, &artifact_id).await?;
            let items = client.get_artifacts().await?;
            emit(ServerEvent::ArtifactsLoaded(items));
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
        AppAction::LoadRunningBoard => {
            let board = client.get_running_board().await?;
            emit(ServerEvent::RunningBoardLoaded(board));
        }
        AppAction::LoadSubagentsBoard => {
            let entries = client.get_subagents_board().await?;
            emit(ServerEvent::SubagentsBoardLoaded(entries));
            if let Some(cid) = conn_id {
                let _ = client.subscribe_subagents(&cid, true).await;
            }
        }
        AppAction::TogglePip(on) => {
            if let Some(cid) = conn_id {
                let pip = client.toggle_pip(&cid, on).await?;
                emit(ServerEvent::PipUpdated(pip));
            }
        }
        AppAction::LoadPiSessions(q) => {
            let resp = client.get_pi_sessions(q.as_deref()).await?;
            emit(ServerEvent::PiSessionsLoaded(resp.sessions));
        }
        AppAction::ContinuePiSession(path) => {
            let new_id = client.continue_pi_session(&path).await?;
            if let Some(cid) = conn_id {
                client.switch_conversation(&cid, Some(new_id), seq + 1).await?;
            }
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
        AppAction::InstallGuardModel => {
            let resp = client.install_guard_model().await?;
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
                message: "Extension settings saved".into(),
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
                    message: msg,
                }));
            }
        }
        AppAction::StopExtensionCommand { id, task_id } => {
            client.stop_extension_command(id, task_id).await?;
        }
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
        }
        AppAction::GalleryUninstall(name) => {
            client.gallery_uninstall(&name).await?;
            if let Ok(resp) = client.get_extensions().await {
                emit(ServerEvent::ExtensionsLoaded(resp));
            }
            if let Ok(index) = client.gallery_index(false).await {
                emit(ServerEvent::GalleryIndexLoaded(index));
            }
        }
        AppAction::ActSurface {
            id,
            surface_id,
            pv,
            set,
            event,
        } => {
            let _ = client
                .act_surface(id, &surface_id, pv, set, event.as_deref())
                .await?;
        }
        AppAction::Connect { .. } | AppAction::SpawnLocalServer => {}
    }
    Ok(())
}
