//! Size measurements and upper-bound guards for `DesktopState` and `AppState` (T-72 / X-168).

use std::mem::{size_of, size_of_val};

use pp_state::AppState;

use crate::app_state::DesktopState;

/// Upper bound on `size_of::<DesktopState>()`: post-boxing size rounded up to the next 1 KiB + 2 KiB room.
const DESKTOP_STATE_MAX_BYTES: usize = 8 * 1024;

/// Upper bound on `size_of::<AppState>()`: post-boxing size rounded up to the next 1 KiB + 2 KiB room.
const APP_STATE_MAX_BYTES: usize = 6 * 1024;

#[test]
fn t72_x168_desktop_state_size_is_bounded() {
    let actual = size_of::<DesktopState>();
    assert!(
        actual <= DESKTOP_STATE_MAX_BYTES,
        "DesktopState is {actual} bytes (limit {DESKTOP_STATE_MAX_BYTES} bytes). \
         Put the new large sub-state behind a Box (see T-72)"
    );
}

#[test]
fn t72_x168_app_state_size_is_bounded() {
    let actual = size_of::<AppState>();
    assert!(
        actual <= APP_STATE_MAX_BYTES,
        "AppState is {actual} bytes (limit {APP_STATE_MAX_BYTES} bytes). \
         Put the new large sub-state behind a Box (see T-72)"
    );
}

macro_rules! measure_fields {
    ($val:expr, [$($field:ident),* $(,)?]) => {{
        let v = &$val;
        let mut rows: Vec<(&'static str, usize)> = vec![
            $(
                (stringify!($field), size_of_val(&v.$field)),
            )*
        ];
        rows.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
        rows
    }};
}

#[test]
fn t72_x168_measure_state_sizes() {
    let state = DesktopState::default();

    let desktop_total = size_of::<DesktopState>();
    let app_total = size_of::<AppState>();

    let desktop_fields = measure_fields!(
        state,
        [
            app,
            theme_id,
            presentation_mode,
            // last_synced_palette_index (private usize)
            overlay,
            image_cache,
            decoded_images,
            svg_rasters,
            reply_images,
            image_requests_inflight,
            browser_frame_meta,
            browser_frame_rev,
            workspace_board,
            team_bar_open,
            team_bar_show_finished,
            team_bar_stop_confirm,
            team_bar_stop_jobs,
            subagents_board_filter,
            subagents_board_search,
            subagents_board_selected,
            running_board_window_hours,
            ask_drafts,
            ask_other_drafts,
            next_attachment_id,
            composer_inline_files,
            history_search_query,
            find_query,
            find_selected_idx,
            find_loading_history,
            highlighted_entry_id,
            scroll_to_entry_id,
            message_sheet_edit_mode,
            message_sheet_edit_text,
            message_sheet_worktree,
            message_sheet_model_picker,
            message_sheet_model_query,
            lightbox_image_key,
            lightbox_title,
            artifact_viewer,
            artifact_contents,
            agy_run_viewer,
            agy_expanded_steps,
            agy_step_diffs,
            agy_stop_armed,
            agy_expand_all,
            // agy_runs_requested (private HashSet<ConversationId>)
            // ask_someone_requested (private HashSet<ConversationId>)
            cleanup_plan,
            cleanup_age_days,
            cleanup_job,
            invite_role,
            invite_scope_session,
            invite_minutes,
            invite_as_owner,
            invite_qr_pixels,
            access_mode,
            access_switching,
            access_switch_error,
            regenerate_invite_on_hello,
            tag_edit_ids,
            tag_edit_input,
            diff_selected_idx,
            diff_wrap,
            undo_archive_ids,
            notice_hovered_id,
            notice_active_id,
            notice_active_deadline,
            exported_markdown_preview,
            last_seen_sent,
            composer_edit,
            sidebar_search_edit,
            launcher_edit,
            chat_edit,
            notes_edit,
            connect_url_edit,
            connect_token_edit,
            new_session_title_edit,
            new_session_cwd_edit,
            model_filter_edit,
            file_filter_edit,
            auto_compact_edit,
            instructions_edit,
            compact_instructions_edit,
            reset_handoff_edit,
            auth_prompt_edit,
            custom_prov_name_edit,
            custom_prov_url_edit,
            custom_prov_key_edit,
            budget_edit,
            ext_search_edit,
            ext_tab,
            ext_state_filter,
            ext_setting_edits,
            ext_setting_drafts,
            ext_confirm_toggle,
            memory_new_edit,
            memory_scope,
            schedule_when_edit,
            schedule_compact_before,
            hook_name_edit,
            hook_instructions_edit,
            pi_sessions_search_edit,
            browser_url_edit,
            pip_edit,
            rail_pins,
            last_left_session,
            peek_slots,
            peeks_enabled,
            peek_visibility,
            surface_pending,
            surface_pending_until,
            surface_busy,
            surface_error,
            surface_text_edits,
            surface_confirm,
            design,
            sidebar_pane,
            inspector_pane,
            active_resize,
            diff_state,
            diff_cache_key,
            autocomplete_idx,
            quiet_expanded,
            sidebar_limit,
            reviewing,
            transcript_limit,
            cmd_tx,
            event_rx,
            now_secs,
            session_index,
            worktree_remove_busy,
            worktree_remove_dirty,
            change_folder_session,
            undo_dismiss_seen,
            cleanup_ui,
            find,
            trust_deferred_folders,
            trust_requested_for,
            trust_load_error,
            trust_saving,
            pending_attachments,
            sending_messages,
            retry_requests,
            started_shells,
            queue_interrupt_pending,
            autocomplete_hide_slash,
            autocomplete_hidden_mention,
            composer_input,
            slash_keep_text,
            image_fetch_failed,
            image_auto_requested,
            code_copied,
            code_expanded,
            pane_scroll,
            live_clock_anchor,
            live_run_starts,
            live_why_expanded,
            live_last_tick_sec,
            live_retry_inflight,
            live_turn_exit,
            live_resync_asked,
            providers_search_edit,
            providers_subagent_search_edit,
            providers_subagent_filter,
            provider_refresh_loading,
            provider_refresh_result,
            provider_refresh_error,
            provider_refresh_errors,
            custom_prov,
            updates,
            usage_spend_ui,
            schedules_ui,
            memory_ui,
            hook_create_signed,
            hook_create_anyone,
            hook_create_target_pip,
            hook_creating,
            hook_fresh_id,
            hook_fresh_rotated,
            hook_editing_id,
            hook_edit_instructions,
            hook_edit_saving_id,
            hook_confirm_rotate_id,
            hook_rotating_id,
            hook_confirm_remove_id,
            watch_confirm_anyone_id,
            watch_confirm_remove_id,
            background_ui,
            activity_running_board_loaded_visit,
            changes_revert_pending,
            changes_inspector_width,
            changes_folded_dirs,
            changes_ui_gen,
            last_peeks_sent,
            file_viewer_wrap,
            file_viewer_ui_gen,
            files_tree_expanded,
            files_tree_ui_gen,
            file_viewer_preview,
            file_viewer_jump_gen,
            account_ui,
            notify,
            window_focused,
            visibility_sent,
            notify_sessions_rev,
            server_compat_dismissed,
            leaving_server,
            awaiting_switch,
            // prefs_saver (private PrefsSaver)
            connect_url_origin,
            connect_token_origin,
            connect_token_hint,
            local_start_try,
        ]
    );

    let app_fields = measure_fields!(
        state.app,
        [
            connection,
            server_url,
            server_token,
            connection_id,
            tab_id,
            switch_seq,
            user,
            users,
            models,
            guard,
            server_meta,
            folder_favorites,
            usage_summary,
            sessions,
            sessions_rev,
            active_session,
            rooms,
            peeks,
            peeks_rev,
            rail_dest,
            sidebar_tab,
            sidebar_folded,
            sidebar_search,
            show_session_tabs,
            pinned_sessions,
            seen_at,
            inspector,
            people_tab,
            diff_split,
            send_mode,
            drafts,
            sent_history,
            history_idx,
            quoted_entries,
            people_quote,
            expanded_tools,
            expanded_groups,
            expanded_thoughts,
            look,
            palette_index,
            preview_palette_id,
            density,
            column_width,
            thinking_mode,
            session_details,
            fold_activity,
            font_size,
            launcher_open,
            launcher_query,
            launcher_selected,
            active_modal,
            fs_browse,
            new_session_cwd,
            new_session_title,
            new_session_worktree,
            notices,
            next_notice_id,
            esc_pressed_at,
            demo_mode,
            providers,
            custom_providers,
            classifier_models,
            auth_flow,
            usage_snapshot,
            spend_summary,
            extensions,
            selected_extension_file,
            extension_settings,
            gallery_index,
            gallery_reach,
            gallery_update_preview,
            artifacts,
            hooks,
            running_board,
            subagents_board,
            pi_sessions,
            pip_status,
            pip_room,
            desktop_theme,
            session_tags,
            updates_status,
            shares,
            active_invite,
            favorite_models,
            viewed_diffs,
            work_cleared_at,
            tag_filter,
            multi_selected,
            expanded_families,
            seen_clock,
            worktree_previews,
            resync_needed,
            auth_flows_ended,
            auth_login_requested,
            background_rev,
            diff_layout,
            viewed_diff_keys,
            stale_viewed_diffs,
            server_tokens,
            pending_connect_token,
            connect_trial,
            connect_error,
            found_token_origins,
            pending_token_found,
            connect_keeps_current,
        ]
    );

    let desktop_measured_sum: usize = desktop_fields.iter().map(|(_, s)| *s).sum();
    let app_measured_sum: usize = app_fields.iter().map(|(_, s)| *s).sum();

    println!("=== DesktopState: {desktop_total} bytes (measured sum {desktop_measured_sum}, remainder/private+pad {}) ===", desktop_total.saturating_sub(desktop_measured_sum));
    for (name, sz) in &desktop_fields {
        let marker = if *sz > 256 { "  <-- >256" } else { "" };
        println!("  DesktopState.{name}: {sz}{marker}");
    }

    println!("\n=== AppState: {app_total} bytes (measured sum {app_measured_sum}, pad {}) ===", app_total.saturating_sub(app_measured_sum));
    for (name, sz) in &app_fields {
        let marker = if *sz > 256 { "  <-- >256" } else { "" };
        println!("  AppState.{name}: {sz}{marker}");
    }
}
