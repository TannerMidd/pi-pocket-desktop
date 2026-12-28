//! Applies [`BackendEvent`]s from the worker to the desktop state.

use pp_protocol::types::ServerEvent;
use pp_state::{ActiveModal, AppAction, InspectorTab, apply_server_event};

use crate::worker::{BackendCommand, BackendEvent};

use super::{DesktopState, Overlay, format_agy_diff_value, merge_agy_steps_response};

impl DesktopState {
    /// Applies a single [`BackendEvent`] from the background worker onto [`DesktopState`].
    pub fn apply_backend_event(&mut self, ev: BackendEvent) {
        let _ = self.apply_backend_event_changed(ev);
    }

    /// Applies a single [`BackendEvent`] and returns whether any value read by a view changed
    /// (X-277). Returns `true` unless a handler explicitly filters a no-op update.
    pub(super) fn apply_backend_event_changed(&mut self, ev: BackendEvent) -> bool {
        match ev {
            BackendEvent::Server(ServerEvent::Presence(pres_ev)) => {
                let cid = pres_ev.conversation_id;
                let visible_change = self.app.active_session == Some(cid)
                    && !self
                        .app
                        .rooms
                        .get(&cid)
                        .is_some_and(|room| presence_same(&room.presence, &pres_ev.people));
                apply_server_event(&mut self.app, ServerEvent::Presence(pres_ev));
                return visible_change;
            }
            BackendEvent::Server(ServerEvent::Notify(notify)) => {
                if !self.on_embedder_notify(&notify) {
                    return false;
                }
                let before = (
                    self.app.front_notice(self.notice_hovered_id).map(|n| n.id),
                    self.app.notices.len(),
                );
                apply_server_event(&mut self.app, ServerEvent::Notify(notify));
                let after = (
                    self.app.front_notice(self.notice_hovered_id).map(|n| n.id),
                    self.app.notices.len(),
                );
                return before != after;
            }
            BackendEvent::Server(
                sev @ ServerEvent::FileViewed {
                    conversation_id,
                    request_id,
                    ..
                },
            ) => {
                if self
                    .app
                    .rooms
                    .get(&conversation_id)
                    .and_then(|r| r.file_view_request)
                    != Some(request_id)
                {
                    return false;
                }
                apply_server_event(&mut self.app, sev);
                if let Some(view) = self.app.rooms[&conversation_id].selected_file_view.as_ref()
                    && !view.display.is_empty()
                    && !view.display.starts_with(['/', '~'])
                {
                    let path = view.display.clone();
                    self.reveal_file_in_tree(conversation_id, &path);
                }
                self.bump_file_viewer_ui();
            }
            BackendEvent::Server(ServerEvent::ExtensionsChanged) => self.load_features(),
            BackendEvent::Server(ServerEvent::Widget(event)) => self.widget_event(event),
            ev @ (BackendEvent::Server(_) | BackendEvent::SessionHello { .. }) => {
                let sev = match ev {
                    BackendEvent::SessionHello { hello, scope } => {
                        // The previous account has already been forgotten. Install the grant
                        // before restore_kept_scope requests the first widget frames.
                        if self.widget_scope.as_ref().is_some_and(|old| !std::sync::Arc::ptr_eq(old, &scope)) {
                            self.disconnect_widgets();
                            self.widget_stream_changed();
                        }
                        self.widget_scope = Some(scope);
                        ServerEvent::Hello(hello)
                    }
                    BackendEvent::Server(sev) => sev,
                    _ => unreachable!(),
                };
                let is_hello = matches!(sev, ServerEvent::Hello(_));
                let is_list = matches!(sev, ServerEvent::Sessions(_));
                let connection_ended = matches!(
                    sev,
                    ServerEvent::Reconnecting { .. }
                        | ServerEvent::Disconnected { .. }
                        | ServerEvent::Closing
                );
                let check_codex_access = matches!(
                    sev,
                    ServerEvent::Hello(_)
                        | ServerEvent::Reconnecting { .. }
                        | ServerEvent::Disconnected { .. }
                        | ServerEvent::Closing
                );
                let is_users = matches!(sev, ServerEvent::Users(_));
                let history_loaded = match &sev {
                    ServerEvent::HistoryLoaded {
                        conversation_id,
                        page,
                    } => {
                        let around = page
                            .extra
                            .get(pp_state::HISTORY_REQUEST_KEY)
                            .and_then(|req| req.get("around"))
                            .and_then(serde_json::Value::as_u64);
                        Some((*conversation_id, page.entries.len(), around))
                    }
                    _ => None,
                };
                let is_invite_created = matches!(sev, ServerEvent::InviteCreated(_));
                let view_conv_id = match &sev {
                    ServerEvent::View(v) => Some(v.conversation.id),
                    _ => None,
                };
                let missing_conv_id = match &sev {
                    ServerEvent::Missing(m) => Some(m.conversation_id),
                    _ => None,
                };
                let is_disconnected = matches!(sev, ServerEvent::Disconnected { .. });
                let sync_notes = matches!(sev, ServerEvent::Notes(_));
                let is_action_error = matches!(sev, ServerEvent::ActionError(_));
                let pi_sessions_loaded = matches!(sev, ServerEvent::PiSessionsLoaded(_));
                let sync_diff = matches!(
                    sev,
                    ServerEvent::DiffLoaded { .. }
                        | ServerEvent::ChangesLoaded { .. }
                        | ServerEvent::View(_)
                );
                let sync_ext_settings = match &sev {
                    ServerEvent::ExtensionSettingsLoaded { slug, .. } => Some(slug.clone()),
                    _ => None,
                };
                let ext_settings_invalidated = match &sev {
                    ServerEvent::ExtEvent(e) if e.event == "pocket:settings" => {
                        Some(e.module.clone())
                    }
                    _ => None,
                };
                let design_ext_event = match &sev {
                    ServerEvent::ExtEvent(e)
                        if e.module.eq_ignore_ascii_case("design")
                            || e.module.eq_ignore_ascii_case("pocket-design") =>
                    {
                        Some((e.event.clone(), e.data.clone()))
                    }
                    _ => None,
                };
                let relay_ext_event = match &sev {
                    ServerEvent::ExtEvent(e) if e.module == "pocket-relay" => {
                        Some((e.event.clone(), e.data.clone()))
                    }
                    _ => None,
                };
                let sandbox_ext_event = match &sev {
                    ServerEvent::ExtEvent(e) if e.module == "gondolin" => {
                        Some((e.event.clone(), e.data.clone()))
                    }
                    _ => None,
                };
                let hush_ext_event = match &sev {
                    ServerEvent::ExtEvent(e) if e.module == "hush" => {
                        Some((e.event.clone(), e.data.clone()))
                    }
                    _ => None,
                };
                let pippen_ext_event = match &sev {
                    ServerEvent::ExtEvent(e) if e.module == "pippen-voice" => {
                        Some((e.event.clone(), e.data.clone()))
                    }
                    _ => None,
                };
                let is_disconnected_or_closing =
                    matches!(sev, ServerEvent::Disconnected { .. } | ServerEvent::Closing);
                let prev_detected_access = if is_hello {
                    self.app.server_meta.access.clone()
                } else {
                    None
                };
                let prev_connection_id = if is_hello {
                    self.app.connection_id.clone()
                } else {
                    None
                };
                let updates_status_arrived = matches!(sev, ServerEvent::UpdatesStatusLoaded(_))
                    || matches!(
                        &sev,
                        ServerEvent::ExtEvent(e) if e.module == "updates" && e.event == "status"
                    );
                let activity_jobs_before =
                    crate::ui::sidebar::capture_activity_jobs_before(&self.app, &sev);
                let files_event = crate::ui::composer::capture_files_event(&self.app, &sev);
                let themes_listed = is_hello || matches!(sev, ServerEvent::Themes(_));
                let pip_unavailable = matches!(sev, ServerEvent::PipUpdated(None));
                let pip_event = is_hello
                    || matches!(sev, ServerEvent::PipUpdated(_) | ServerEvent::PipView(_));
                let usage_arrived = matches!(sev, ServerEvent::UsageSnapshotLoaded(_))
                    || matches!(&sev, ServerEvent::Usage(val) if val.get("providers").is_some());
                let auth_succeeded = matches!(
                    &sev,
                    ServerEvent::AuthEvent(ev) if ev.step == "done" && ev.ok == Some(true)
                );
                let memory_rev_before = self.app.memory_rev;
                apply_server_event(&mut self.app, sev);
                self.drop_switch_notices();
                // A `hello` also comes on the same connection, before a switch has its answer.
                if connection_ended
                    || (is_hello && self.app.connection_id != prev_connection_id)
                {
                    self.drop_setup_requests();
                    self.widget_stream_changed();
                }
                if connection_ended {
                    self.disconnect_widgets();
                }
                if check_codex_access {
                    self.recheck_codex_usage(
                        is_hello && self.app.connection_id != prev_connection_id,
                    );
                }
                if auth_succeeded {
                    self.usage_spend_ui.clear_cooldown();
                }
                if usage_arrived {
                    self.on_usage_snapshot_loaded();
                }
                if let Some(cid) = view_conv_id {
                    self.on_server_view_for_cache(cid);
                }
                if is_action_error {
                    self.notes_saving = None;
                    self.agy_defaults.saving = false;
                }
                if pi_sessions_loaded {
                    self.ensure_pi_session_selection();
                }
                if themes_listed {
                    self.request_theme_stylesheets();
                }
                if is_disconnected_or_closing
                    || (pip_unavailable && self.pip_conversation_id().is_none())
                {
                    self.restore_pending_pip();
                }
                if pip_event {
                    self.sync_pip_after_server_event(is_hello);
                }
                if self.app.memory_rev != memory_rev_before {
                    crate::ui::sheets_tools::on_memory_changed(self);
                }
                if updates_status_arrived {
                    self.on_updates_status_updated();
                }
                // A live delta that did not fit asks once for a full view (ST-08).
                if is_hello {
                    self.live_resync_asked = false;
                    self.account_ui.name_saving = false;
                    self.account_ui.name_prev = None;
                    self.account_ui.avatar_busy = false;
                    self.account_ui.avatar_prev = None;
                }
                if is_hello || is_users {
                    self.sync_account_name_from_state();
                }
                if std::mem::take(&mut self.app.resync_needed) && !self.live_resync_asked {
                    self.live_resync_asked = true;
                    self.send_command(BackendCommand::Resync);
                }
                if is_list {
                    self.app.follow_open_session();
                }
                if is_hello {
                    self.migrate_legacy_drafts_once();
                    self.restore_kept_scope();
                    self.app.follow_open_session();
                    self.sync_setup_after_hello();
                    if self.app.server_meta.access.is_none() && prev_detected_access.is_some() {
                        self.app.server_meta.access = prev_detected_access;
                    }
                    if self.app.inspector == InspectorTab::Peeks && !self.supports_peeks() {
                        self.app.inspector = InspectorTab::None;
                    }
                    if !self.app.action_available("subagents-board") {
                        if self.app.inspector == InspectorTab::Subagents {
                            self.app.inspector = InspectorTab::None;
                        }
                        if self.workspace_board == Some(super::WorkspaceBoard::Subagents) {
                            self.workspace_board = None;
                        }
                    }
                    self.agy_runs_requested.clear();
                    self.ask_someone_requested.clear();
                    self.trust_requested_for.clear();
                    self.trust_load_error.clear();
                    self.trust_saving = None;
                    if !self.access_switching
                        && let Some(mode) = self
                            .app
                            .server_meta
                            .access
                            .as_ref()
                            .map(|a| a.mode.as_str())
                            .filter(|m| pp_protocol::types::is_valid_access_mode(m))
                    {
                        self.access_mode = mode.to_string();
                    }
                    if self.regenerate_invite_on_hello {
                        self.regenerate_invite_on_hello = false;
                        if self.overlay == Some(Overlay::Invite) {
                            self.create_current_invite();
                        }
                    }
                    if self.theme_id == "desktop" {
                        self.send_command(BackendCommand::SetDesktopThemePolling { enabled: true });
                    }
                    if self.updates.polling_since.is_some() {
                        self.send_command(BackendCommand::LoadUpdatesStatus);
                    }
                    if crate::ui::sheets_relay::relay_available(self) && !self.app.demo_mode {
                        self.send_command(BackendCommand::LoadRelayConnectors);
                    }
                    if crate::ui::sheets_sandbox::sandbox_available(self) && !self.app.demo_mode {
                        self.send_command(BackendCommand::LoadSandboxStatus);
                    }
                    self.maybe_load_hush_status();
                    self.maybe_load_pippen_status();
                    self.sync_assistant_with_server();
                    if let Some(cid) = self.app.active_session {
                        self.maybe_load_room_extensions(cid, true);
                        self.maybe_load_trust(cid, false);
                    }
                    if self.app.connection_id.is_some()
                        && self.app.connection_id != prev_connection_id
                    {
                        self.last_peeks_sent = None;
                        self.resubscribe_open_panels();
                    }
                    // Once per module and server: the extension screens that only the web app can show (X-80, X-209).
                    if let Some(notice) = crate::ext_ui::unseen_startup_unsupported_notice(self) {
                        let server_origin = pp_state::normalize_origin(&self.app.server_url);
                        let modules: Vec<String> = notice
                            .modules
                            .iter()
                            .map(|each| each.module.clone())
                            .collect();
                        self.ext_notices
                            .mark_notified_this_launch(&self.app.server_url, &notice);
                        self.app.push_labeled_typed_notice(
                            "info",
                            notice.body(),
                            notice.action_label(),
                            pp_state::UiNoticeAction::OpenInWebApp {
                                server_origin,
                                modules,
                            },
                        );
                    }
                }
                if is_invite_created {
                    self.sync_invite_qr();
                    if !self.access_switching
                        && let Some(mode) = self
                            .app
                            .active_invite
                            .as_ref()
                            .and_then(|inv| inv.access.as_ref())
                            .map(|a| a.mode.as_str())
                            .filter(|m| pp_protocol::types::is_valid_access_mode(m))
                    {
                        self.access_mode = mode.to_string();
                    }
                }
                if is_disconnected {
                    self.session_hold.holding = None;
                }
                if let Some(cid) = missing_conv_id {
                    if self.session_hold.holding == Some(cid) {
                        self.session_hold.holding = None;
                    }
                    self.session_hold.seen_snapshots.remove(&cid);
                }
                if let Some(cid) = view_conv_id {
                    if self.session_hold.holding == Some(cid) {
                        self.session_hold.holding = None;
                    }
                    self.record_session_seen_snapshot(cid);
                }
                if let Some(cid) = view_conv_id
                    && self.app.active_session == Some(cid)
                {
                    self.maybe_mark_seen(cid);
                    if !self.app.demo_mode {
                        self.prefetch_visible_entry_images(cid);
                        self.maybe_load_room_extensions(cid, false);
                        self.maybe_load_trust(cid, false);
                        if self.app.inspector == InspectorTab::Design {
                            self.maybe_reload_design_artifacts(cid);
                        }
                    }
                }
                if sync_notes {
                    self.sync_notes_editor();
                }
                if sync_diff {
                    self.sync_diff_state();
                }
                if let Some(slug) = sync_ext_settings {
                    self.sync_extension_setting_edits(&slug);
                }
                if let Some(slug) = ext_settings_invalidated
                    && self.app.active_modal == Some(ActiveModal::Extensions)
                {
                    self.dispatch(AppAction::LoadExtensionSettings(slug));
                }
                if let Some((ev_name, data)) = design_ext_event {
                    self.handle_design_ext_event(&ev_name, &data);
                }
                if let Some((ev_name, data)) = relay_ext_event {
                    crate::ui::sheets_relay::handle_relay_ext_event(self, &ev_name, &data);
                }
                if let Some((ev_name, data)) = sandbox_ext_event {
                    crate::ui::sheets_sandbox::handle_sandbox_ext_event(self, &ev_name, &data);
                }
                if let Some((ev_name, data)) = hush_ext_event {
                    if ev_name == "status"
                        && let Ok(status) =
                            serde_json::from_value::<pp_protocol::types::HushStatus>(data.clone())
                    {
                        self.hush_ui.status_updated(status);
                    }
                    self.handle_hush_ext_event(&ev_name, &data);
                    self.sync_assistant_with_server();
                    self.advance_assistant_setup_run();
                }
                if let Some((ev_name, data)) = pippen_ext_event {
                    self.handle_pippen_ext_event(&ev_name, &data);
                }
                if is_disconnected_or_closing {
                    self.stop_dictation(true);
                    self.close_assistant();
                } else {
                    self.stop_session_dictation_if_leaving();
                }
                if view_conv_id.is_some() {
                    self.prune_surface_pending();
                }
                if is_hello {
                    if let Some(local) = self.app.server_meta.local_classifier.clone() {
                        self.hush_ui.sync_pulse_from_hello(local);
                    } else if !self.app.user.role.eq_ignore_ascii_case("owner") {
                        self.hush_ui.pulse_status = None;
                        self.hush_ui.pulse_loading = false;
                        self.hush_ui.pulse_busy = false;
                    }
                }
                if is_hello && self.app.rooms.is_empty() {
                    self.find.reset();
                    self.session_hold.holding = None;
                    self.session_hold.seen_snapshots.clear();
                }
                if let Some((cid, count, around)) = history_loaded {
                    self.on_find_history_loaded(cid, count);
                    self.on_history_loaded_scroll(cid, around);
                }
                if crate::ui::sidebar::activity_jobs_changed(
                    self,
                    activity_jobs_before,
                    is_hello,
                    prev_connection_id.as_deref(),
                ) {
                    self.send_command(BackendCommand::LoadRunningBoard);
                }
                crate::ui::composer::handle_files_event(self, files_event);
            }
            // Lanes: a package appends new items only at the end of its own lane.
            // ── lane: sessions.list ───────────────────────────────────────────
            //    sessions.list: add new items at the end of this lane.
            // ── end of sessions.list lane header ──
            // ── lane: sessions.actions ────────────────────────────────────────
            //    sessions.actions: add new items at the end of this lane.
            // ── end of sessions.actions lane header ──
            BackendEvent::CleanupPlanLoaded(plan) => {
                self.cleanup_ui.plan_error = None;
                self.cleanup_job = plan.job.clone();
                if let Some(auto_val) = plan.auto_cleanup.as_ref()
                    && let Ok(status) = serde_json::from_value::<
                        pp_protocol::types::AutoCleanupStatus,
                    >(auto_val.clone())
                {
                    if status.config.idle_days > 0 {
                        self.cleanup_ui.auto_selected_days = status.config.idle_days;
                    }
                    self.cleanup_ui.auto_status = Some(status);
                }
                if plan.storage.is_object() {
                    self.cleanup_ui.scheduled_purge = plan
                        .storage
                        .get("scheduledPurge")
                        .filter(|v| !v.is_null())
                        .and_then(|v| {
                            serde_json::from_value::<pp_protocol::types::ScheduledPurge>(v.clone())
                                .ok()
                        });
                }
                self.cleanup_plan = Some(plan);
            }
            BackendEvent::CleanupJobLoaded(job) => {
                self.cleanup_job = job.job;
            }
            BackendEvent::CleanupWorktreeInventoryLoaded(inventory) => {
                self.cleanup_ui.inventory_scanning = false;
                self.cleanup_ui.inventory_error = None;
                self.cleanup_ui.inventory = Some(inventory);
            }
            BackendEvent::CleanupWorktreeInventoryFailed { error } => {
                self.cleanup_ui.inventory_scanning = false;
                self.cleanup_ui.inventory_removing_label = None;
                self.cleanup_ui.inventory_error = Some(error);
            }
            BackendEvent::CleanupInventoryRemoveDone => {
                self.cleanup_ui.inventory_removing_label = None;
            }
            BackendEvent::CleanupAutoStatusLoaded(status) => {
                self.cleanup_ui.auto_loading_status = false;
                self.cleanup_ui.auto_saving = false;
                self.cleanup_ui.auto_confirm_enable = false;
                self.cleanup_ui.auto_error = None;
                if status.config.idle_days > 0 {
                    self.cleanup_ui.auto_selected_days = status.config.idle_days;
                }
                self.cleanup_ui.auto_status = Some(status);
            }
            BackendEvent::CleanupAutoPreviewLoaded {
                preview,
                open_confirm,
            } => {
                self.cleanup_ui.auto_loading_preview = false;
                self.cleanup_ui.auto_error = None;
                self.cleanup_ui.auto_preview = Some(preview);
                if open_confirm {
                    self.cleanup_ui.auto_confirm_enable = true;
                }
            }
            BackendEvent::CleanupAutoFailed { error } => {
                self.cleanup_ui.auto_loading_status = false;
                self.cleanup_ui.auto_loading_preview = false;
                self.cleanup_ui.auto_saving = false;
                self.cleanup_ui.auto_error = Some(error);
            }
            BackendEvent::CleanupPurgeScheduled(scheduled) => {
                self.cleanup_ui.purge_busy = false;
                self.cleanup_ui.purge_confirm_compact = false;
                self.cleanup_ui.purge_error = None;
                self.cleanup_ui.scheduled_purge = Some(scheduled);
            }
            BackendEvent::CleanupPurgeCancelled { cancelled } => {
                self.cleanup_ui.purge_busy = false;
                self.cleanup_ui.purge_confirm_compact = false;
                self.cleanup_ui.purge_error = None;
                if cancelled {
                    self.cleanup_ui.scheduled_purge = None;
                }
            }
            BackendEvent::CleanupPurgeFailed { error } => {
                self.cleanup_ui.purge_busy = false;
                self.cleanup_ui.purge_error = Some(error);
            }
            BackendEvent::CleanupPlanFailed { error } => {
                self.cleanup_plan = None;
                self.cleanup_ui.plan_error = Some(error);
            }
            BackendEvent::WorktreeRemoved { conv_id } => {
                let branch = self
                    .worktree_remove_busy
                    .take()
                    .filter(|(id, _)| *id == conv_id)
                    .map(|(_, branch)| branch)
                    .or_else(|| {
                        self.app
                            .rooms
                            .get(&conv_id)
                            .and_then(|r| r.header.worktree.as_ref())
                            .map(|wt| wt.branch.clone())
                    })
                    .unwrap_or_default();
                if self.worktree_remove_dirty == Some(conv_id) {
                    self.worktree_remove_dirty = None;
                }
                if self.overlay == Some(Overlay::Worktree)
                    && self.app.active_session == Some(conv_id)
                {
                    self.overlay = None;
                    self.change_folder_session = None;
                }
                let notice = if branch.is_empty() {
                    "Removed the worktree.".to_string()
                } else {
                    format!("Removed the worktree. The branch {branch} stays.")
                };
                self.app.push_notice("info", notice);
            }
            BackendEvent::WorktreeRemoveDirty { conv_id } => {
                if self
                    .worktree_remove_busy
                    .as_ref()
                    .is_some_and(|(id, _)| *id == conv_id)
                {
                    self.worktree_remove_busy = None;
                }
                self.worktree_remove_dirty = Some(conv_id);
            }
            BackendEvent::WorktreeRemoveFailed { conv_id } => {
                if self
                    .worktree_remove_busy
                    .as_ref()
                    .is_some_and(|(id, _)| *id == conv_id)
                {
                    self.worktree_remove_busy = None;
                }
            }
            BackendEvent::SurfaceActed {
                conv_id,
                surface_id,
                rev,
            } => {
                let paths: Vec<String> = self
                    .surface_pending
                    .get(&surface_id)
                    .map(|p| p.keys().cloned().collect())
                    .unwrap_or_default();
                if !paths.is_empty() {
                    let untils = self
                        .surface_pending_until
                        .entry(surface_id.clone())
                        .or_default();
                    for path in paths {
                        untils.entry(path).or_insert(rev);
                    }
                }
                self.surface_busy.remove(&surface_id);
                self.surface_error.remove(&surface_id);
                let _ = conv_id;
                self.prune_surface_pending();
            }
            BackendEvent::SurfaceActionFailed {
                conv_id,
                surface_id,
                error,
            } => {
                let _ = conv_id;
                self.surface_pending.remove(&surface_id);
                self.surface_pending_until.remove(&surface_id);
                self.surface_busy.remove(&surface_id);
                let message = if error.trim().is_empty() {
                    "That did not work".to_string()
                } else {
                    error
                };
                self.surface_error.insert(surface_id, message);
            }
            // ── lane: sessions.find ───────────────────────────────────────────
            //    sessions.find: add new items at the end of this lane.
            // ── end of sessions.find lane header ──
            BackendEvent::HistoryPageFailed { conv_id } => {
                self.on_find_history_page_failed(conv_id);
                if self
                    .pending_scroll_to_entry
                    .is_some_and(|(cid, _)| cid == conv_id)
                {
                    self.pending_scroll_to_entry = None;
                }
            }
            // ── lane: conversation ────────────────────────────────────────────
            //    conversation: add new items at the end of this lane.
            // ── end of conversation lane header ──
            BackendEvent::ContextPageLoaded {
                conv_id,
                before,
                entries,
            } => {
                let page_empty = entries.is_empty();
                let prev_anchor = self
                    .app
                    .rooms
                    .get(&conv_id)
                    .and_then(pp_state::earlier_anchor);
                let applied = pp_state::merge_context_page(&mut self.app, conv_id, before, entries);
                self.on_find_context_page_loaded(conv_id, before, prev_anchor, applied, page_empty);
            }
            BackendEvent::ContextPageFailed { conv_id } => {
                self.on_find_context_page_failed(conv_id);
            }
            BackendEvent::FullEntryLoaded { conv_id, entry } => {
                let room = self.app.rooms.entry(conv_id).or_default();
                let eid = entry.id();
                let rev = room.entry_revs.entry(eid).or_insert(0);
                *rev = rev.wrapping_add(1);
                room.entries.insert(eid, entry);
                room.entries_rev = room.entries_rev.wrapping_add(1);
                self.on_find_full_entry_loaded(conv_id, eid);
            }
            BackendEvent::FullEntryFailed { conv_id, entry_id } => {
                self.on_find_full_entry_failed(conv_id, entry_id);
            }
            BackendEvent::ExportedMarkdown {
                conv_id: _,
                markdown,
            } => {
                self.exported_markdown_preview = Some(markdown);
                self.app
                    .push_notice("info", "Exported transcript as Markdown");
            }
            BackendEvent::TrustLoaded { conv_id, trust } => {
                let current_cwd = self
                    .app
                    .rooms
                    .get(&conv_id)
                    .map(super::effective_room_cwd)
                    .unwrap_or("")
                    .to_string();
                let stale = !current_cwd.is_empty()
                    && self
                        .trust_requested_for
                        .get(&conv_id)
                        .is_some_and(|req| req != &current_cwd);
                if !stale {
                    self.trust_load_error.remove(&conv_id);
                    let room = self.app.rooms.entry(conv_id).or_default();
                    let key_cwd = if current_cwd.is_empty() {
                        trust.folder.clone()
                    } else {
                        current_cwd
                    };
                    room.project_trust = Some((key_cwd, trust));
                }
            }
            BackendEvent::TrustLoadFailed { conv_id, error } => {
                let cwd = self
                    .app
                    .rooms
                    .get(&conv_id)
                    .map(super::effective_room_cwd)
                    .unwrap_or("")
                    .to_string();
                self.trust_load_error.insert(conv_id, (cwd, error));
            }
            BackendEvent::TrustUpdated {
                conv_id,
                choice,
                trust,
            } => {
                if self.trust_saving == Some(conv_id) {
                    self.trust_saving = None;
                }
                self.trust_load_error.remove(&conv_id);
                self.trust_deferred_folders.remove(&trust.folder);

                let current_cwd = self
                    .app
                    .rooms
                    .get(&conv_id)
                    .map(super::effective_room_cwd)
                    .unwrap_or("")
                    .to_string();
                let key_cwd = if current_cwd.is_empty() {
                    trust.folder.clone()
                } else {
                    current_cwd
                };
                let notice = super::format_trust_notice(
                    choice,
                    &trust,
                    self.app.server_meta.home.as_deref(),
                );
                let room = self.app.rooms.entry(conv_id).or_default();
                room.project_trust = Some((key_cwd, trust));
                if !self.app.demo_mode {
                    self.dispatch(AppAction::LoadPrompts(conv_id));
                }
                if self.overlay == Some(Overlay::Trust) && self.app.active_session == Some(conv_id)
                {
                    self.overlay = None;
                }
                self.app.push_notice("info", notice);
            }
            BackendEvent::TrustUpdateFailed { conv_id } => {
                if self.trust_saving == Some(conv_id) {
                    self.trust_saving = None;
                }
            }
            // ── lane: composer.send ───────────────────────────────────────────
            //    composer.send: add new items at the end of this lane.
            // ── end of composer.send lane header ──
            BackendEvent::SwitchedToNewSession(new_id) => {
                self.select_session(new_id);
            }
            BackendEvent::SubmitAccepted {
                conv_id,
                request_id,
            } => {
                self.submit_accepted(conv_id, &request_id);
            }
            BackendEvent::SubmitFailed {
                conv_id,
                request_id,
                error,
            } => {
                self.submit_failed(conv_id, &request_id, &error);
            }
            BackendEvent::ShellStarted {
                conv_id,
                task_id,
                command,
            } => {
                let server = pp_state::normalize_server_url(&self.app.server_url);
                let now = self.now_secs;
                let is_new_shell = !self.started_shells.iter().any(|sh| {
                    sh.server == server
                        && sh.is_fresh(now)
                        && sh.conv_id == conv_id
                        && sh.task_id == task_id
                });
                self.started_shells.retain(|sh| {
                    sh.server == server
                        && sh.is_fresh(now)
                        && !(sh.conv_id == conv_id && sh.task_id == task_id)
                });
                let started = crate::ui::transcript::StartedShell {
                    conv_id,
                    task_id,
                    command,
                    server,
                    at_secs: now,
                };
                self.started_shells.push(started);
                if is_new_shell && crate::ui::sidebar::is_activity_page_open(self) {
                    self.send_command(BackendCommand::LoadRunningBoard);
                }
            }
            // ── lane: composer.queue ──────────────────────────────────────────
            //    composer.queue: add new items at the end of this lane.
            // ── end of composer.queue lane header ──
            BackendEvent::DraftTakenBack { conv_id, draft } => {
                self.apply_taken_back_draft(conv_id, draft);
            }
            // ── lane: composer.input ──────────────────────────────────────────
            //    composer.input: add new items at the end of this lane.
            // ── end of composer.input lane header ──
            BackendEvent::AttachmentUploaded {
                conv_id,
                local_id,
                result,
                preview_bytes,
            } => {
                let mut preview_to_decode: Option<(String, Vec<u8>)> = None;
                let mut err_notice: Option<String> = None;
                if let Some(att) = self
                    .pending_attachments
                    .of_mut(conv_id)
                    .iter_mut()
                    .find(|a| a.local_id == local_id)
                {
                    att.uploading = false;
                    match result {
                        Ok(uploaded) => {
                            att.size = uploaded.size;
                            if !uploaded.mime.is_empty() {
                                att.mime = uploaded.mime.clone();
                            }
                            att.uploaded = Some(uploaded);
                            att.error = None;
                            if let Some(bytes) = preview_bytes {
                                let key = format!("upload:{local_id}");
                                att.preview_key = Some(key.clone());
                                preview_to_decode = Some((key, bytes));
                            }
                        }
                        Err(err) => {
                            att.error = Some(err.clone());
                            err_notice = Some(err);
                        }
                    }
                }
                if let Some((key, bytes)) = preview_to_decode {
                    self.cache_image_bytes(key, bytes);
                }
                if let Some(err) = err_notice {
                    self.app
                        .push_notice("error", format!("Attachment upload failed: {err}"));
                }
            }
            // ── lane: composer.slash ──────────────────────────────────────────
            //    composer.slash: add new items at the end of this lane.
            // ── end of composer.slash lane header ──
            BackendEvent::SlashCommandAccepted {
                conv_id,
                request_id,
            } => {
                self.submit_accepted(conv_id, &request_id);
            }
            BackendEvent::SlashCommandFailed {
                conv_id,
                request_id,
                error,
            } => {
                self.slash_command_failed(conv_id, &request_id, &error);
            }
            // ── lane: transcript.view ─────────────────────────────────────────
            //    transcript.view: add new items at the end of this lane.
            // ── end of transcript.view lane header ──
            BackendEvent::ReplyImageAnswer { key, request, bytes } => {
                self.take_reply_image_answer(key, request, bytes);
            }
            BackendEvent::ImageBytesReady { key, bytes } => {
                let is_file = key.starts_with("file:");
                let file_key = is_file.then(|| key.clone());
                if is_file
                    && key.to_ascii_lowercase().ends_with(".svg")
                    && let Ok(svg_src) = std::str::from_utf8(&bytes)
                    && svg_src.contains("<svg")
                {
                    self.preview_svg(key, svg_src);
                } else {
                    self.cache_image_bytes(key, bytes);
                }
                if let Some(file_key) = file_key {
                    self.attach_restored_preview_for_key(&file_key);
                    self.bump_file_viewer_ui();
                }
            }
            BackendEvent::ImageFetchFailed { key } => {
                self.mark_image_fetch_failed(&key);
                if key.starts_with("file:") {
                    self.bump_file_viewer_ui();
                }
            }
            // ── lane: transcript.tools ────────────────────────────────────────
            //    transcript.tools: add new items at the end of this lane.
            // ── end of transcript.tools lane header ──
            // ── lane: transcript.cards ────────────────────────────────────────
            //    transcript.cards: add new items at the end of this lane.
            // ── end of transcript.cards lane header ──
            BackendEvent::ArtifactContentLoaded { key, content } => {
                self.artifact_contents.insert(key.clone(), content.clone());
                let img_key = format!("artifact:{key}");
                self.image_fetch_failed.remove(&img_key);
                self.image_auto_requested
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&img_key);
                if is_svg_artifact_payload(&self.app, &key, &content) {
                    self.preview_svg(img_key, &content);
                }
                if let Some(viewer) = &mut self.artifact_viewer {
                    let expected_ver = format!(
                        "{}:{}:{}",
                        viewer.conv_id, viewer.artifact_id, viewer.version
                    );
                    let expected_latest =
                        format!("{}:{}:latest", viewer.conv_id, viewer.artifact_id);
                    if key == expected_ver || key == expected_latest {
                        viewer.content = Some(content);
                        viewer.loading = false;
                    }
                }
            }
            BackendEvent::ArtifactContentFailed { key } => {
                self.mark_image_fetch_failed(&format!("artifact:{key}"));
                if let Some(viewer) = &mut self.artifact_viewer {
                    let expected_ver = format!(
                        "{}:{}:{}",
                        viewer.conv_id, viewer.artifact_id, viewer.version
                    );
                    let expected_latest =
                        format!("{}:{}:latest", viewer.conv_id, viewer.artifact_id);
                    if key == expected_ver || key == expected_latest {
                        viewer.loading = false;
                    }
                }
            }
            BackendEvent::AskSomeoneFailed { conv_id, error } => {
                let room = self.app.rooms.entry(conv_id).or_default();
                room.ask_someone_error = Some(error);
            }
            BackendEvent::Widget { ticket, result } => self.widget_result(ticket, result),
            // ── lane: transcript.live ─────────────────────────────────────────
            //    transcript.live: add new items at the end of this lane.
            // ── end of transcript.live lane header ──
            BackendEvent::LimitRetryResult { conv_id, accepted } => {
                self.live_retry_inflight.remove(&conv_id);
                if !accepted {
                    self.app
                        .push_notice("info", "Already trying: wait a moment.");
                }
            }
            BackendEvent::LimitRetryFailed { conv_id } => {
                self.live_retry_inflight.remove(&conv_id);
            }
            // ── lane: settings.providers ──────────────────────────────────────
            //    settings.providers: add new items at the end of this lane.
            // ── end of settings.providers lane header ──
            BackendEvent::ModelsRefreshed(result) => {
                self.provider_refresh_loading = false;
                self.provider_refresh_error = None;
                self.provider_refresh_errors.clear();
                for err in &result.errors {
                    let key = err.provider.trim().to_ascii_lowercase();
                    if !key.is_empty() && !err.message.trim().is_empty() {
                        self.provider_refresh_errors
                            .insert(key, err.message.clone());
                    }
                }
                self.provider_refresh_result = Some(result);
            }
            BackendEvent::ModelsRefreshFailed(err) => {
                self.provider_refresh_loading = false;
                self.provider_refresh_result = None;
                self.provider_refresh_errors.clear();
                self.provider_refresh_error = Some(err);
            }
            BackendEvent::CustomModelsDiscovered { models } => {
                self.custom_prov.apply_discovered(models);
            }
            BackendEvent::CustomModelsDiscoverFailed { error } => {
                self.custom_prov.discover_loading = false;
                self.custom_prov.discover_error = Some(error);
            }
            BackendEvent::CustomProviderSaved { .. } => {
                self.custom_prov_name_edit.clear();
                self.custom_prov_url_edit.clear();
                self.custom_prov_key_edit.clear();
                self.custom_prov.reset_form();
            }
            BackendEvent::CustomProviderSaveFailed { error } => {
                self.custom_prov.save_loading = false;
                self.custom_prov.save_error = Some(error);
            }
            // ── lane: settings.server ─────────────────────────────────────────
            //    settings.server: add new items at the end of this lane.
            // ── end of settings.server lane header ──
            BackendEvent::UpdatesStatusFailed { error } => {
                self.on_updates_status_failed(error);
            }
            BackendEvent::UpdatesCheckFailed { error } => {
                self.on_updates_check_failed(error);
            }
            BackendEvent::UpdatesApplyStarted { version } => {
                self.on_updates_apply_started(version);
            }
            BackendEvent::UpdatesApplyBusy { message } => {
                self.on_updates_apply_busy(message);
            }
            BackendEvent::UpdatesApplyFailed {
                error,
                lost_contact,
            } => {
                self.on_updates_apply_failed(error, lost_contact);
            }
            BackendEvent::ManagedServerUpdated {
                version,
                managed_dir,
            } => {
                self.on_managed_server_updated(version, managed_dir);
            }
            ev @ (BackendEvent::AppUpdateChecking
            | BackendEvent::AppUpdateChecked { .. }
            | BackendEvent::AppUpdateProgress { .. }
            | BackendEvent::AppUpdateInstalling
            | BackendEvent::AppUpdateStopped
            | BackendEvent::AppUpdateRestarting
            | BackendEvent::AppUpdateManual { .. }
            | BackendEvent::AppUpdateFailed { .. }
            | BackendEvent::AppUpdateLastResult { .. }) => {
                self.on_app_update_event(ev);
            }
            BackendEvent::ManagedServerUpdateFailed { error } => {
                self.on_managed_server_update_failed(error);
            }
            // ── lane: settings.usage ──────────────────────────────────────────
            //    settings.usage: add new items at the end of this lane.
            // ── end of settings.usage lane header ──
            BackendEvent::SpendBudgetSaved => {
                self.usage_spend_ui.on_save_succeeded();
                self.budget_edit.clear();
            }
            BackendEvent::SpendBudgetFailed { error } => {
                self.usage_spend_ui.on_save_failed(error);
            }
            BackendEvent::CodexUsageLoaded { request_id, result } => {
                self.on_codex_usage(request_id, result);
            }
            BackendEvent::UsageLoaded => {
                self.on_usage_loaded();
            }
            BackendEvent::UsageLoadFailed { error } => {
                self.on_usage_load_failed(&error);
            }
            BackendEvent::UsageRefreshed(result) => {
                self.on_usage_refreshed(&result);
            }
            BackendEvent::UsageRefreshFailed { error } => {
                self.on_usage_refresh_failed(&error);
            }
            // ── lane: tools.memory_schedules ──────────────────────────────────
            //    tools.memory_schedules: add new items at the end of this lane.
            // ── end of tools.memory_schedules lane header ──
            BackendEvent::ScheduleSaved { conv_id, item } => {
                let room = self.app.rooms.entry(conv_id).or_default();
                if let Some(existing) = room.schedules.iter_mut().find(|s| s.id == item.id) {
                    *existing = item;
                } else {
                    room.schedules.push(item);
                }
                room.schedules.sort_by_key(|s| s.next);
                if self.schedules_ui.is_editing_conv(conv_id) {
                    self.schedules_ui.close_editor();
                }
            }
            BackendEvent::ScheduleSaveFailed { conv_id, error } => {
                if self.schedules_ui.is_editing_conv(conv_id) {
                    self.schedules_ui.on_save_failed(error);
                }
            }
            BackendEvent::MemoryEdited { conv_id, lesson } => {
                if self.memory_ui.is_editing(conv_id, &lesson.id) {
                    self.memory_ui.cancel_edit();
                }
                if let Some(view) = self
                    .app
                    .rooms
                    .get_mut(&conv_id)
                    .and_then(|r| r.memory.as_mut())
                    && let Some(existing) = view.lessons.iter_mut().find(|l| l.id == lesson.id)
                {
                    *existing = lesson;
                }
            }
            BackendEvent::MemoryEditFailed {
                conv_id,
                lesson_id,
                error,
            } => {
                if self.memory_ui.is_editing(conv_id, &lesson_id) {
                    self.memory_ui.edit_saving = false;
                    self.memory_ui.edit_error = Some(error);
                }
            }
            // ── lane: tools.hooks_background ──────────────────────────────────
            //    tools.hooks_background: add new items at the end of this lane.
            // ── end of tools.hooks_background lane header ──
            BackendEvent::HookCreated(hook) => {
                self.hook_creating = false;
                self.hook_name_edit.clear();
                self.hook_instructions_edit.clear();
                self.hook_create_anyone = false;
                self.hook_fresh_id = Some(hook.id.clone());
                self.hook_fresh_rotated = false;
                let hooks_resp = self
                    .app
                    .hooks
                    .get_or_insert_with(pp_protocol::types::HooksResponse::default);
                if let Some(existing) = hooks_resp.hooks.iter_mut().find(|h| h.id == hook.id) {
                    *existing = hook;
                } else {
                    hooks_resp.hooks.insert(0, hook);
                }
            }
            BackendEvent::HookCreateFailed => {
                self.hook_creating = false;
            }
            BackendEvent::HookUpdated(mut updated) => {
                if self.hook_edit_saving_id.as_deref() == Some(updated.id.as_str()) {
                    self.hook_edit_saving_id = None;
                }
                if self.hook_editing_id.as_deref() == Some(updated.id.as_str()) {
                    self.hook_editing_id = None;
                }
                if let Some(hooks_resp) = self.app.hooks.as_mut()
                    && let Some(existing) = hooks_resp.hooks.iter_mut().find(|h| h.id == updated.id)
                {
                    if updated.target_title.is_empty() {
                        updated.target_title = existing.target_title.clone();
                    }
                    updated.pip = updated.pip || existing.pip;
                    if updated.secret.is_none() {
                        updated.secret = existing.secret.clone();
                    }
                    *existing = updated;
                }
            }
            BackendEvent::HookUpdateFailed { hook_id } => {
                if self.hook_edit_saving_id.as_deref() == Some(hook_id.as_str()) {
                    self.hook_edit_saving_id = None;
                }
            }
            BackendEvent::HookRotated(mut rotated) => {
                if self.hook_rotating_id.as_deref() == Some(rotated.id.as_str()) {
                    self.hook_rotating_id = None;
                }
                let signed = rotated.signed;
                self.hook_fresh_id = Some(rotated.id.clone());
                self.hook_fresh_rotated = true;
                if let Some(hooks_resp) = self.app.hooks.as_mut()
                    && let Some(existing) = hooks_resp.hooks.iter_mut().find(|h| h.id == rotated.id)
                {
                    if rotated.target_title.is_empty() {
                        rotated.target_title = existing.target_title.clone();
                    }
                    rotated.pip = rotated.pip || existing.pip;
                    *existing = rotated;
                }
                let notice = if signed {
                    "New secret ready. Use Copy secret to paste it into GitHub."
                } else {
                    "New address ready. Use Copy address to update what posts to it."
                };
                self.app.push_notice("info", notice);
            }
            BackendEvent::HookRotateFailed { hook_id } => {
                if self.hook_rotating_id.as_deref() == Some(hook_id.as_str()) {
                    self.hook_rotating_id = None;
                }
            }
            BackendEvent::BackgroundOutputPolled {
                conv_id,
                task_id,
                attempt_id,
                requested_from,
                output,
            } => {
                return self.apply_background_output_polled(
                    conv_id,
                    task_id,
                    attempt_id,
                    requested_from,
                    output,
                );
            }
            BackendEvent::BackgroundOutputFailed {
                conv_id,
                task_id,
                error,
            } => {
                self.apply_background_output_failed(conv_id, task_id, error);
            }
            BackendEvent::BackgroundJobsLoaded {
                conv_id,
                after,
                page,
            } => {
                self.apply_background_jobs_loaded(conv_id, after, page);
            }
            BackendEvent::BackgroundJobsFailed {
                conv_id,
                after,
                error,
            } => {
                self.apply_background_jobs_failed(conv_id, after, error);
            }
            // ── lane: boards.running ──────────────────────────────────────────
            //    boards.running: add new items at the end of this lane.
            // ── end of boards.running lane header ──
            // ── lane: boards.team ─────────────────────────────────────────────
            //    boards.team: add new items at the end of this lane.
            // ── end of boards.team lane header ──
            // ── lane: panels.changes ──────────────────────────────────────────
            //    panels.changes: add new items at the end of this lane.
            // ── end of panels.changes lane header ──
            BackendEvent::DiffContextLoaded {
                conv_id,
                path,
                file_idx,
                text,
            } => {
                self.apply_diff_context_text(conv_id, &path, file_idx, text);
            }
            BackendEvent::ChangesLoadFailed { conv_id, error } => {
                let room = self.app.rooms.entry(conv_id).or_default();
                if room.changes.is_none() {
                    room.changes_error = Some(error);
                    self.bump_changes_ui();
                }
            }
            // ── lane: panels.files_browser ────────────────────────────────────
            //    panels.files_browser: add new items at the end of this lane.
            // ── end of panels.files_browser lane header ──
            BackendEvent::BrowserFrame {
                conv_id,
                seq,
                width,
                height,
                jpeg,
            } => {
                let key = format!("browser:{conv_id}");
                self.cache_image_bytes(key, jpeg);
                self.browser_frame_meta
                    .insert(conv_id, (seq, width, height));
                self.browser_frame_rev = self.browser_frame_rev.wrapping_add(1);
            }
            BackendEvent::BrowserLoadFailed { conv_id, error } => {
                let room = self.app.rooms.entry(conv_id).or_default();
                room.browser = None;
                room.browser_error = Some(error);
            }
            BackendEvent::FileDownloaded {
                dest,
                server_origin,
            } => {
                let matches_current = match server_origin
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    Some(origin) => match (
                        pp_state::normalize_origin(origin),
                        pp_state::normalize_origin(&self.app.server_url),
                    ) {
                        (Some(a), Some(b)) => a == b,
                        _ => {
                            !self.app.server_url.trim().is_empty()
                                && pp_state::normalize_server_url(origin)
                                    == pp_state::normalize_server_url(&self.app.server_url)
                        }
                    },
                    None => true,
                };
                if matches_current {
                    let short = crate::ui::topbar::notices::short_display_path(&dest);
                    self.app.push_typed_notice(
                        "info",
                        format!("Saved to {short}"),
                        pp_state::UiNoticeAction::ShowInFolder { path: dest },
                    );
                }
            }
            // ── lane: people ──────────────────────────────────────────────────
            //    people: add new items at the end of this lane.
            // ── end of people lane header ──
            BackendEvent::DetectedServerAccess { mode, url } => {
                if pp_protocol::types::is_valid_access_mode(&mode) {
                    if !self.access_switching {
                        self.access_mode = mode.clone();
                    }
                    if self.app.server_meta.access.is_none() {
                        self.app.server_meta.access =
                            Some(pp_protocol::types::ServerAccessInfo { mode, url });
                    }
                }
            }
            BackendEvent::AccessModeSwitched {
                mode,
                url: _,
                message,
            } => {
                self.access_switching = false;
                self.access_switch_from_connect = false;
                self.access_switch_error = None;
                self.access_mode = mode;
                self.app.push_notice("info", message);
            }
            BackendEvent::AccessModeError {
                mode: _,
                message,
                external_command,
            } => {
                self.access_switching = false;
                self.access_switch_from_connect = false;
                self.regenerate_invite_on_hello = false;
                // X-170: an access switch ended the local start that the dialog waited for.
                if std::mem::take(&mut self.local_start_try) {
                    self.app.connect_keeps_current = false;
                }
                self.access_switch_error = Some((message.clone(), external_command));
                self.app.push_notice("warning", message);
            }
            BackendEvent::AccessSwitchEnded { mode: _, message } => {
                // X-194: the panel leaves "Switching…"; the local start of the dialog goes on.
                self.access_switching = false;
                self.access_switch_from_connect = false;
                self.regenerate_invite_on_hello = false;
                self.access_switch_error = Some((message.clone(), None));
                self.app.push_notice("info", message);
            }
            BackendEvent::MyNameSaved { name } => {
                self.on_my_name_saved(name);
            }
            BackendEvent::MyNameSaveFailed => {
                self.on_my_name_save_failed();
            }
            BackendEvent::AvatarUpdated => {
                self.on_avatar_updated();
            }
            BackendEvent::AvatarRemoved => {
                self.on_avatar_removed();
            }
            BackendEvent::AvatarActionFailed => {
                self.on_avatar_action_failed();
            }
            BackendEvent::SignedOut => {
                self.on_signed_out_event();
            }
            // ── lane: appearance ──────────────────────────────────────────────
            //    appearance: add new items at the end of this lane.
            // ── end of appearance lane header ──
            BackendEvent::ThemeStylesheetsLoaded { tokens } => {
                self.apply_theme_stylesheet_tokens(tokens);
            }
            BackendEvent::ThemeMade { id, name, .. } => {
                self.on_theme_made(id, name);
            }
            BackendEvent::ThemeEditOpened { conv_id, draft } => {
                self.set_draft_for(conv_id, draft);
                self.reset_settings_workspace_if_open();
                self.app.active_modal = None;
            }
            BackendEvent::ThemeNotice { message } => {
                self.app.push_notice("info", message);
            }
            // ── lane: extensions.ui ───────────────────────────────────────────
            //    extensions.ui: add new items at the end of this lane.
            // ── end of extensions.ui lane header ──
            BackendEvent::ClassifierActivityLoaded(activity) => {
                self.classifier_hub.data = Some(*activity);
                self.classifier_hub.loading = false;
                self.classifier_hub.error = None;
            }
            BackendEvent::ClassifierActivityFailed { error } => {
                self.classifier_hub.loading = false;
                self.classifier_hub.error = Some(error);
            }
            BackendEvent::FeaturesLoaded { load, result } => {
                self.on_features_loaded(load, result);
                self.recheck_codex_usage(false);
            }
            BackendEvent::FeatureSwitched {
                file,
                enabled,
                error,
            } => self.on_feature_switched(file, enabled, error),
            BackendEvent::SetupFinished(result) => self.on_setup_finished(result),
            // ── lane: extensions.gallery ──────────────────────────────────────
            //    extensions.gallery: add new items at the end of this lane.
            // ── end of extensions.gallery lane header ──
            BackendEvent::GallerySourceLoaded { name, source } => {
                if self.gallery_ui.source_open.as_deref() == Some(name.as_str()) {
                    self.gallery_ui.source_loading = false;
                    self.gallery_ui.source_error = None;
                    self.gallery_ui.source_data = Some(source);
                }
            }
            BackendEvent::GallerySourceFailed { name, error } => {
                if self.gallery_ui.source_open.as_deref() == Some(name.as_str()) {
                    self.gallery_ui.source_loading = false;
                    self.gallery_ui.source_error = Some(error);
                }
            }
            BackendEvent::GalleryReviewStarted { conv_id: _ } => {
                self.gallery_ui.review_busy = None;
                self.gallery_ui.close_subview();
                self.reset_settings_workspace_if_open();
                self.app.active_modal = None;
                self.app
                    .push_notice("info", "Reviewing in plan mode (read-only).");
            }
            BackendEvent::GalleryReviewFailed {
                name: _,
                conv_id,
                error,
            } => {
                self.gallery_ui.review_busy = None;
                if conv_id.is_some() {
                    self.gallery_ui.close_subview();
                    self.reset_settings_workspace_if_open();
                    self.app.active_modal = None;
                }
                self.app.push_notice("error", error);
            }
            BackendEvent::GallerySettingsLoaded(settings) => {
                self.gallery_ui.index_default = Some(settings.default);
                if let Some(index) = self.app.gallery_index.as_mut()
                    && index.address.trim().is_empty()
                {
                    index.address = settings.index;
                }
            }
            BackendEvent::GallerySettingsSaved(settings) => {
                self.gallery_ui.index_busy = false;
                self.gallery_ui.index_editing = false;
                self.gallery_ui.index_error = None;
                self.gallery_ui.index_default = Some(settings.default);
                if let Some(index) = self.app.gallery_index.as_mut() {
                    index.address = settings.index;
                }
            }
            BackendEvent::GallerySettingsFailed { error } => {
                self.gallery_ui.index_busy = false;
                self.gallery_ui.index_error = Some(error);
            }
            BackendEvent::GalleryShareLoaded { file, draft } => {
                if self.gallery_ui.share_open.as_deref() == Some(file.as_str()) {
                    self.gallery_ui.share_loading = false;
                    self.gallery_ui.share_error = None;
                    if !self.gallery_ui.share_name_touched
                        && let Some(author_name) = draft
                            .entry
                            .get("author")
                            .and_then(|a| a.get("name"))
                            .and_then(|n| n.as_str())
                    {
                        self.gallery_ui.share_author_name.replace_text(author_name);
                    }
                    self.gallery_ui.share_data = Some(*draft);
                }
            }
            BackendEvent::GalleryShareFailed { file, error } => {
                if self.gallery_ui.share_open.as_deref() == Some(file.as_str()) {
                    self.gallery_ui.share_loading = false;
                    self.gallery_ui.share_error = Some(error);
                }
            }
            // ── lane: extensions.relay ────────────────────────────────────────
            //    extensions.relay: add new items at the end of this lane.
            // ── end of extensions.relay lane header ──
            BackendEvent::RelayConnectorsLoaded(resp) => {
                self.relay_ui.data = Some(resp);
                self.relay_ui.loading = false;
                self.relay_ui.load_error = None;
                self.relay_ui.prune_confirm();
            }
            BackendEvent::RelayConnectorsFailed { error } => {
                self.relay_ui.loading = false;
                self.relay_ui.load_error = Some(error);
            }
            BackendEvent::RelayConnectorUpdated(view) => {
                self.relay_ui.busy_ids.remove(&view.id);
                self.relay_ui.row_errors.remove(&view.id);
                self.relay_ui.upsert(*view);
            }
            BackendEvent::RelayConnectorUpdateFailed { id, error } => {
                self.relay_ui.busy_ids.remove(&id);
                self.relay_ui.row_errors.insert(id, error);
            }
            BackendEvent::RelayConnectorDeleted { id } => {
                if self.relay_ui.is_editing(&id) {
                    self.relay_ui.close_form();
                }
                self.relay_ui.drop_connector(&id);
            }
            BackendEvent::RelayConnectorDeleteFailed { id, error } => {
                self.relay_ui.busy_ids.remove(&id);
                if self.relay_ui.is_editing(&id) {
                    self.relay_ui.set_form_error(error.clone());
                }
                self.relay_ui.row_errors.insert(id, error);
            }
            BackendEvent::RelayConnectorCreated(view) => {
                self.relay_ui.upsert(*view);
                self.relay_ui.close_form();
                self.send_command(BackendCommand::LoadRelayConnectors);
            }
            BackendEvent::RelayConnectorSaved(view) => {
                self.relay_ui.busy_ids.remove(&view.id);
                self.relay_ui.row_errors.remove(&view.id);
                self.relay_ui.upsert(*view);
                self.relay_ui.close_form();
                self.send_command(BackendCommand::LoadRelayConnectors);
            }
            BackendEvent::RelayConnectorSaveFailed { error } => {
                self.relay_ui.set_form_error(error);
            }
            // ── lane: extensions.sandbox ──────────────────────────────────────
            //    extensions.sandbox: add new items at the end of this lane.
            // ── end of extensions.sandbox lane header ──
            BackendEvent::SandboxStatusLoaded(status) => {
                self.sandbox_ui.data = Some(*status);
                self.sandbox_ui.loading = false;
                self.sandbox_ui.load_error = None;
                self.sandbox_ui.prune_confirm();
                self.sandbox_ui.init_form_defaults(self.app.active_session);
            }
            BackendEvent::SandboxStatusFailed { error } => {
                self.sandbox_ui.loading = false;
                self.sandbox_ui.load_error = Some(error);
            }
            BackendEvent::SandboxSetupStarted(setup) => {
                self.sandbox_ui.apply_setup_started(setup);
                self.send_command(BackendCommand::LoadSandboxStatus);
            }
            BackendEvent::SandboxSetupFailed { error } => {
                self.sandbox_ui.setting_up = false;
                self.sandbox_ui.setup_error = Some(error);
            }
            BackendEvent::SandboxCreated(resp) => {
                self.sandbox_ui.creating = false;
                self.sandbox_ui.create_error = None;
                self.sandbox_ui.title_edit.clear();
                self.send_command(BackendCommand::LoadSandboxStatus);
                if self.app.active_modal == Some(ActiveModal::Sandbox) {
                    self.app.active_modal = None;
                }
                if resp.conversation_id != 0 {
                    self.select_session(resp.conversation_id);
                }
            }
            BackendEvent::SandboxCreateFailed { error } => {
                self.sandbox_ui.creating = false;
                self.sandbox_ui.create_error = Some(error);
            }
            BackendEvent::SandboxStopped { id } => {
                self.sandbox_ui.mark_stopped(&id);
                self.send_command(BackendCommand::LoadSandboxStatus);
            }
            BackendEvent::SandboxReset { id } => {
                self.sandbox_ui.mark_reset(&id);
                self.send_command(BackendCommand::LoadSandboxStatus);
            }
            BackendEvent::SandboxDeleted { id } => {
                self.sandbox_ui.drop_sandbox(&id);
                self.send_command(BackendCommand::LoadSandboxStatus);
            }
            BackendEvent::SandboxActionFailed { id, error } => {
                self.sandbox_ui.row_busy.remove(&id);
                self.sandbox_ui.row_errors.insert(id, error);
            }
            BackendEvent::SandboxDiffLoaded { id, diff } => {
                self.sandbox_ui.apply_diff_loaded(&id, *diff);
            }
            BackendEvent::SandboxDiffFailed { id, error } => {
                self.sandbox_ui.apply_diff_failed(&id, error);
            }
            BackendEvent::SandboxApplied { id, result } => {
                self.sandbox_ui.apply_sandbox_applied(&id, result);
            }
            BackendEvent::SandboxApplyFailed { id, error } => {
                self.sandbox_ui.apply_sandbox_failed(&id, error);
            }
            // ── lane: extensions.hush ────────────────────────────────────────
            //    extensions.hush: add new items at the end of this lane.
            // ── end of extensions.hush lane header ──
            BackendEvent::HushStatusLoaded(status) => {
                self.hush_ui.status_updated((*status).clone());
                self.on_hush_status_loaded(*status);
                self.sync_assistant_with_server();
                self.advance_assistant_setup_run();
            }
            BackendEvent::HushFailed { error } => {
                self.hush_ui.failed(error.clone());
                self.fail_assistant_setup_step("hush", error);
            }
            BackendEvent::PippenStatusLoaded(status) => {
                self.hush_ui.pippen_status_updated((*status).clone());
                self.on_pippen_status_loaded(*status);
                self.advance_assistant_setup_run();
            }
            BackendEvent::PippenUnavailable => {
                self.assistant.pippen_status = None;
                self.hush_ui.pippen_marked_off();
            }
            BackendEvent::PippenFailed { error } => {
                self.hush_ui.pippen_failed(error.clone());
                self.fail_assistant_setup_step("pippen", error);
            }
            BackendEvent::LocalClassifierLoaded(status) => {
                let status = *status;
                if status.state != "ready"
                    && self.app.server_meta.classifier_model.as_deref()
                        == Some(crate::ui::sheets_extensions::LOCAL_CLASSIFIER_SPEC)
                {
                    self.app.server_meta.classifier_model = None;
                }
                self.app.server_meta.local_classifier = Some(status.clone());
                self.hush_ui.pulse_status_updated(status);
            }
            BackendEvent::LocalClassifierFailed { error } => {
                self.hush_ui.pulse_failed(error);
            }
            // ── lane: design ──────────────────────────────────────────────────
            //    design: add new items at the end of this lane.
            // ── end of design lane header ──
            BackendEvent::DesignArtifactsLoaded { conv_id, artifacts } => {
                if self.app.active_session == Some(conv_id) {
                    self.design.artifacts_loading = false;
                    self.design.artifacts_error = None;
                    let selected = match self.design.selected_artifact.as_ref() {
                        Some(id) => artifacts.iter().find(|a| a.id == *id),
                        None => artifacts.first(),
                    };
                    match (selected, self.design.selected_version) {
                        (Some(art), None) => {
                            let version = art.latest_version();
                            self.design.selected_artifact = Some(art.id.clone());
                            self.design.selected_version = Some(version);
                            self.send_command(BackendCommand::LoadDesignDetail {
                                conv_id,
                                artifact_id: art.id.clone(),
                            });
                            self.send_command(BackendCommand::LoadDesignSource {
                                conv_id,
                                artifact_id: art.id.clone(),
                                version,
                            });
                        }
                        (Some(art), Some(v)) if art.versions.iter().any(|m| m.version == v) => {}
                        _ if self.design.selected_artifact.is_some() => {
                            // Keep the requested target, but let a successful empty list show starters.
                            if !artifacts.is_empty() {
                                self.design.artifacts_error = Some("The selected design or version is unavailable. Refresh or choose another design.".into());
                            }
                            self.design.check = None;
                        }
                        _ => {}
                    }
                }
                self.design.artifacts_by_room.insert(conv_id, artifacts);
            }
            BackendEvent::DesignArtifactsFailed { conv_id, error } => {
                if self.app.active_session == Some(conv_id) {
                    self.design.artifacts_loading = false;
                    self.design.artifacts_error = Some(error);
                }
            }
            BackendEvent::DesignDetailLoaded {
                conv_id,
                artifact_id,
                detail,
            } => {
                let key = (conv_id, artifact_id.clone());
                if !self.design.tweaks_draft_by_key.contains_key(&key)
                    && let Some(serde_json::Value::Object(map)) = detail.tweaks.as_ref()
                    && !map.is_empty()
                {
                    self.design
                        .tweaks_draft_by_key
                        .insert(key.clone(), map.clone());
                }
                if self.design.check.as_ref().is_some_and(|check| {
                    check.target.conv_id == conv_id && check.target.artifact_id == artifact_id
                }) && self.design.detail_by_key.get(&key).is_some_and(|old| {
                    old.accepted.len() != detail.accepted.len()
                        || old
                            .accepted
                            .keys()
                            .any(|id| !detail.accepted.contains_key(id))
                }) {
                    self.design.check = None;
                }
                self.design.detail_by_key.insert(key, detail);
            }
            BackendEvent::DesignDetailFailed {
                conv_id: _,
                artifact_id: _,
                error: _,
            } => {}
            BackendEvent::DesignExported {
                conv_id,
                artifact_id,
                version,
                export,
            } => {
                if self.app.active_session == Some(conv_id)
                    && self.design.selected_artifact.as_ref() == Some(&artifact_id)
                    && self.design.selected_version == version
                {
                    self.design.last_export = Some((conv_id, artifact_id, version, export));
                }
            }
            BackendEvent::DesignVersionRestored {
                conv_id,
                artifact_id,
                new_version,
            } => {
                if self.app.active_session == Some(conv_id)
                    && self.design.selected_artifact.as_deref() == Some(artifact_id.as_str())
                {
                    self.design.selected_version = Some(new_version);
                    self.design.check = None;
                }
            }
            BackendEvent::DesignSystemLoaded { conv_id, response } => {
                self.design.system_loading = false;
                self.design.system_error = None;
                if response.unchanged {
                    if let Some(draft) = self.design.system_drafts.get_mut(&conv_id) {
                        draft.reload_keeps_edits = false;
                    }
                } else {
                    if self.app.active_session == Some(conv_id)
                        && let Some(sys) = response.system.as_ref()
                    {
                        self.design.retain_system_mode(&sys.modes);
                    }
                    if self.design_system_of(conv_id).map(|s| &s.revision)
                        != response.system.as_ref().map(|s| &s.revision)
                        && let Some(draft) = self.design.system_drafts.get_mut(&conv_id)
                    {
                        draft.clear_history();
                    }
                    if let Some(draft) = self.design.system_drafts.get_mut(&conv_id)
                        && let Some(sys) = response.system.as_ref()
                        && std::mem::take(&mut draft.reload_keeps_edits)
                        && draft.has_edits()
                    {
                        draft.base_revision =
                            (!sys.revision.is_empty()).then(|| sys.revision.clone());
                    }
                    self.design.system_by_room.insert(conv_id, response);
                    self.prune_design_system_fields(conv_id);
                }
            }
            BackendEvent::DesignSystemFailed { conv_id, error } => {
                if self.app.active_session == Some(conv_id) {
                    self.design.system_loading = false;
                    self.design.system_error = Some(error);
                }
            }
            BackendEvent::DesignCheckLoaded { request, response } => {
                self.finish_design_check(request, Ok(response))
            }
            BackendEvent::DesignCheckFailed { request, error } => {
                self.finish_design_check(request, Err(error))
            }
            BackendEvent::DesignSystemSaved {
                conv_id,
                kind,
                base_revision,
                system,
            } => {
                self.design_system_saved(conv_id, kind, base_revision, *system);
            }
            BackendEvent::DesignSystemSaveRefused {
                conv_id,
                kind,
                error,
                problems,
            } => {
                let status = super::design::DesignSaveStatus::Refused { error, problems };
                self.design_system_save_failed(conv_id, kind, status);
            }
            BackendEvent::DesignSystemSaveConflict {
                conv_id,
                kind,
                error,
            } => {
                let status = super::design::DesignSaveStatus::Conflict { message: error };
                self.design_system_save_failed(conv_id, kind, status);
            }
            BackendEvent::DesignSystemDocsPublished { conv_id, docs } => {
                self.design.system_docs_busy = false;
                if self.app.active_session == Some(conv_id) {
                    self.design.tab = super::design::DesignTab::Canvas;
                    self.select_design_artifact(docs.id, Some(docs.version));
                }
            }
            BackendEvent::DesignSystemDocsFailed { conv_id, error } => {
                self.design.system_docs_busy = false;
                if self.app.active_session == Some(conv_id) {
                    self.app
                        .push_notice("error", format!("Design system: {error}"));
                }
            }
            BackendEvent::DesignSystemExported { conv_id, export } => {
                self.design.system_export_busy = false;
                if self.app.active_session == Some(conv_id) {
                    self.design.last_system_export = Some(export);
                }
            }
            BackendEvent::DesignSystemExportFailed { conv_id, error } => {
                self.design.system_export_busy = false;
                if self.app.active_session == Some(conv_id) {
                    self.app
                        .push_notice("error", format!("Design system: {error}"));
                }
            }
            BackendEvent::DesignTweaksSaved {
                conv_id,
                artifact_id,
                values,
            } => {
                self.design.tweaks_saving = false;
                let key = (conv_id, artifact_id.clone());
                let cleared = match values {
                    Some(serde_json::Value::Object(map)) if !map.is_empty() => {
                        self.design.tweaks_draft_by_key.insert(key, map);
                        false
                    }
                    _ => {
                        self.design.tweaks_draft_by_key.remove(&key);
                        true
                    }
                };
                if self.app.active_session == Some(conv_id) {
                    self.app.push_notice(
                        "info",
                        if cleared {
                            "Reset design tweaks."
                        } else {
                            "Saved design tweaks."
                        },
                    );
                }
            }
            BackendEvent::DesignTweaksSaveFailed {
                conv_id,
                artifact_id: _,
                error,
            } => {
                self.design.tweaks_saving = false;
                if self.app.active_session == Some(conv_id) {
                    self.app.push_notice("error", format!("Tweaks: {error}"));
                }
            }
            BackendEvent::DesignLive {
                conv_id,
                serial,
                update,
            } => {
                self.finish_design_live(conv_id, serial, *update);
            }
            BackendEvent::DesignRendered {
                conv_id,
                serial,
                result,
            } => {
                self.finish_design_render(conv_id, serial, result);
            }
            BackendEvent::DesignHitTested {
                conv_id,
                serial,
                result,
            } => {
                self.finish_design_hit(conv_id, serial, result);
            }
            BackendEvent::DesignSourceLoaded {
                conv_id,
                artifact_id,
                version,
                html,
            } => {
                self.ingest_design_source(conv_id, artifact_id, version, &html);
            }
            // ── lane: agy ─────────────────────────────────────────────────────
            //    agy: add new items at the end of this lane.
            // ── end of agy lane header ──
            BackendEvent::WorkspaceSaved {
                draft,
                change,
                result,
            } => {
                self.on_workspace_saved(&draft, &change, result);
            }
            BackendEvent::WorkspaceDeleted {
                name,
                folders,
                answer,
            } => self.on_workspace_deleted(&name, &folders, *answer),
            BackendEvent::WorkspaceRestored { deleted, result } => {
                self.on_workspace_restored(deleted, result);
            }
            BackendEvent::AgyCatalogsLoaded { models, agents } => {
                self.apply_agy_catalogs(models, agents);
            }
            BackendEvent::AgyCatalogsFailed { error } => {
                self.agy_catalogs_failed(error);
            }
            BackendEvent::AgyRunsStatus {
                conv_id,
                eligible,
                runs,
                error,
            } => {
                let room = self.app.rooms.entry(conv_id).or_default();
                room.agy_eligible = Some(eligible);
                room.agy_error = error;
                if eligible {
                    if room.agy_error.is_none() {
                        room.agy_runs = runs;
                    }
                } else {
                    room.agy_runs.clear();
                }
            }
            BackendEvent::AgyStepsLoaded {
                conv_id,
                run_id,
                steps,
            } => {
                if let Some(viewer) = &mut self.agy_run_viewer
                    && viewer.conv_id == conv_id
                    && viewer.run_id == run_id
                {
                    merge_agy_steps_response(&mut viewer.steps, steps);
                }
            }
            BackendEvent::AgyDiffLoaded {
                conv_id,
                run_id,
                path,
                diff,
            } => {
                if let Some(viewer) = &self.agy_run_viewer
                    && viewer.conv_id == conv_id
                    && viewer.run_id == run_id
                {
                    let formatted = format_agy_diff_value(&diff);
                    self.agy_step_diffs.insert(path, formatted);
                }
            }
            BackendEvent::AgyRawOutputLoaded {
                conv_id,
                run_id,
                output,
            } => {
                if let Some(viewer) = &mut self.agy_run_viewer
                    && viewer.conv_id == conv_id
                    && viewer.run_id == run_id
                {
                    viewer.raw_output = Some(output);
                }
            }
            BackendEvent::PiSessionPreviewLoaded { path, preview } => {
                if self.pi_sessions_ui.selected == path {
                    self.pi_sessions_ui.preview = Some(*preview);
                    self.pi_sessions_ui.error = None;
                    self.pi_sessions_ui.loading = false;
                }
            }
            BackendEvent::PiSessionPreviewFailed { path, error } => {
                if self.pi_sessions_ui.selected == path {
                    self.pi_sessions_ui.preview = None;
                    self.pi_sessions_ui.error = Some(error);
                    self.pi_sessions_ui.loading = false;
                }
            }
            // ── lane: pip_voice ───────────────────────────────────────────────
            //    pip_voice: add new items at the end of this lane.
            // ── end of pip_voice lane header ──
            BackendEvent::PipOpenFailed => self.restore_pending_pip(),
            BackendEvent::DictationResult {
                session_id,
                final_text,
                partial,
            } => {
                if !self.handle_assistant_dictation_result(session_id, &final_text, &partial) {
                    self.on_dictation_result(session_id, &final_text, &partial);
                }
            }
            BackendEvent::DictationError {
                session_id,
                message,
            } => {
                if !self.handle_assistant_dictation_error(session_id, &message) {
                    self.on_dictation_error(session_id, message);
                }
            }
            BackendEvent::DictationEnded { session_id } => {
                if !self.handle_assistant_dictation_ended(session_id) {
                    self.on_dictation_ended(session_id);
                }
            }
            BackendEvent::DictationWaveform {
                session_id,
                waveform,
            } => {
                if self.handle_assistant_dictation_waveform(session_id, waveform) {
                    return true;
                }
                return self.dictation.update_waveform(session_id, waveform);
            }
            BackendEvent::AssistantAskFailed {
                turn_seq,
                status,
                error,
            } => {
                self.on_assistant_ask_failed(turn_seq, status, error);
            }
            BackendEvent::AssistantTurnSnapshot { turn_seq, turn } => {
                self.on_assistant_turn_snapshot(turn_seq, *turn);
            }
            BackendEvent::AssistantTurnStopped { turn_seq, error } => {
                self.on_assistant_turn_stopped(turn_seq, error);
            }
            BackendEvent::AssistantSpeechLevel { turn_seq, level } => {
                self.on_assistant_speech_level(turn_seq, level);
            }
            BackendEvent::AssistantSpeechEnded {
                turn_seq,
                utterance_id,
            } => {
                self.on_assistant_speech_ended(turn_seq, utterance_id);
            }
            BackendEvent::AssistantSpeechFailed {
                turn_seq,
                utterance_id,
                error,
            } => {
                self.on_assistant_speech_failed(turn_seq, utterance_id, error);
            }
            // ── lane: notify ──────────────────────────────────────────────────
            //    notify: add new items at the end of this lane.
            // ── end of notify lane header ──
            // ── lane: protocol ────────────────────────────────────────────────
            //    protocol: add new items at the end of this lane.
            // ── end of protocol lane header ──
            BackendEvent::ConnectionStarted { url, token } => {
                self.widget_scope = None;
                self.disconnect_widgets();
                self.widget_stream_changed();
                self.on_connection_started(url, token.0);
            }
            BackendEvent::ConnectProbeFailed { url, reason } => {
                self.on_connect_probe_failed(&url, &reason);
            }
            BackendEvent::LocalStartFailed { reason } => {
                self.on_local_start_failed(reason);
            }
            BackendEvent::SavedServerChanged { url } => {
                self.on_saved_server_changed(url);
            }
            BackendEvent::SavedServerFallback { url, message, kept } => {
                self.on_saved_server_fallback(url, message, kept);
            }
        }
        true
    }
}

fn presence_same(
    a: &[pp_protocol::types::PresencePerson],
    b: &[pp_protocol::types::PresencePerson],
) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(x, y)| {
            x.id == y.id
                && x.name == y.name
                && x.role == y.role
                && x.tabs == y.tabs
                && x.typing == y.typing
                && x.away == y.away
        })
}

fn is_svg_artifact_payload(app: &pp_state::AppState, key: &str, content: &str) -> bool {
    let mut parts = key.splitn(3, ':');
    if let (Some(cid_s), Some(art_id), _) = (parts.next(), parts.next(), parts.next())
        && let Ok(cid) = cid_s.parse::<pp_protocol::types::ConversationId>()
        && let Some(room) = app.rooms.get(&cid)
        && let Some(art) = room.artifacts.iter().find(|a| a.id == art_id)
        && art.r#type.to_ascii_lowercase().contains("svg")
    {
        return true;
    }

    let trimmed = content.trim_start();
    let head: String = trimmed.chars().take(32).collect();
    let head_lower = head.to_ascii_lowercase();
    if head_lower.starts_with("<!doctype") || head_lower.starts_with("<html") {
        return false;
    }
    if head_lower.starts_with("<svg") {
        return true;
    }
    if head_lower.starts_with("<?xml") {
        let probe: String = trimmed.chars().take(512).collect();
        let lower = probe.to_ascii_lowercase();
        if let Some(svg_pos) = lower.find("<svg") {
            return lower
                .find("<html")
                .is_none_or(|html_pos| svg_pos < html_pos);
        }
    }
    false
}
