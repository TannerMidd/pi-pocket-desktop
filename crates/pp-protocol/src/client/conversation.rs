use super::*;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TaskIdResponse {
    task_id: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct BranchResponse {
    branch: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PinResponse {
    pinned: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SavedNotesResponse {
    #[serde(default)]
    conversation_id: Option<ConversationId>,
    #[serde(default)]
    text: String,
    #[serde(default)]
    rev: u64,
    #[serde(default)]
    by: Option<String>,
    #[serde(default, deserialize_with = "crate::types::de_opt_u64_lenient")]
    at: Option<u64>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ForkBody {
    #[serde(skip_serializing_if = "Option::is_none")]
    entry_id: Option<u64>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    worktree: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ResendBody<'a> {
    entry_id: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    text: Option<&'a str>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CompactBody<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    instructions: Option<&'a str>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ResetBody<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    note: Option<&'a str>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ConfigureBody<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    model: Option<&'a ModelRef>,
    #[serde(skip_serializing_if = "Option::is_none")]
    thinking_level: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cwd: Option<&'a str>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SetPlanBody {
    on: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ApprovePlanBody {
    approve: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ApprovalBody<'a> {
    allow: bool,
    source: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    values: Option<HashMap<String, String>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CreateShareBody<'a> {
    id: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    version: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    hours: Option<u32>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ShellBody<'a> {
    command: &'a str,
    context: bool,
    request_id: &'a str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SwitchBranchBody<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<&'a str>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    create: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    track: Option<&'a str>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ChatQuoteRef {
    entry_id: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SendChatBody<'a> {
    text: &'a str,
    request_id: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    quote: Option<ChatQuoteRef>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ReactBody<'a> {
    entry_id: u64,
    emoji: &'a str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PinBody {
    entry_id: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SaveNotesBody<'a> {
    text: &'a str,
    rev: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TurnsBody<'a> {
    action: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    to: Option<&'a str>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TextBody<'a> {
    text: &'a str,
}

impl PocketClient {
    /// POST `/api/c/:id/abort`
    pub async fn abort(&self, id: ConversationId) -> Result<(), ProtocolError> {
        let _: Value = self
            .post_json(&format!("/api/c/{id}/abort"), &EmptyBody {})
            .await?;
        Ok(())
    }

    /// POST `/api/c/:id/fork`
    pub async fn fork(
        &self,
        id: ConversationId,
        entry_id: Option<u64>,
        worktree: bool,
    ) -> Result<ConversationId, ProtocolError> {
        let resp: IdResponse = self
            .post_json_long(&format!("/api/c/{id}/fork"), &ForkBody { entry_id, worktree })
            .await?;
        Ok(resp.id)
    }

    /// POST `/api/c/:id/resend`
    pub async fn resend(
        &self,
        id: ConversationId,
        entry_id: u64,
        text: Option<&str>,
    ) -> Result<ConversationId, ProtocolError> {
        let resp: IdResponse = self
            .post_json(&format!("/api/c/{id}/resend"), &ResendBody { entry_id, text })
            .await?;
        Ok(resp.id)
    }

    /// POST `/api/c/:id/compact`
    pub async fn compact(
        &self,
        id: ConversationId,
        instructions: Option<&str>,
    ) -> Result<(), ProtocolError> {
        let _: Value = self
            .post_json(
                &format!("/api/c/{id}/compact"),
                &CompactBody { instructions },
            )
            .await?;
        Ok(())
    }

    /// POST `/api/c/:id/reset`
    pub async fn reset(
        &self,
        id: ConversationId,
        note: Option<&str>,
    ) -> Result<(), ProtocolError> {
        let _: Value = self
            .post_json(&format!("/api/c/{id}/reset"), &ResetBody { note })
            .await?;
        Ok(())
    }

    /// POST `/api/c/:id/configure`
    pub async fn configure(
        &self,
        id: ConversationId,
        model: Option<&ModelRef>,
        thinking_level: Option<&str>,
        cwd: Option<&str>,
    ) -> Result<(), ProtocolError> {
        let _: Value = self
            .post_json(
                &format!("/api/c/{id}/configure"),
                &ConfigureBody {
                    model,
                    thinking_level,
                    cwd,
                },
            )
            .await?;
        Ok(())
    }

    /// POST `/api/c/:id/plan`
    pub async fn set_plan(&self, id: ConversationId, on: bool) -> Result<(), ProtocolError> {
        let _: Value = self
            .post_json(&format!("/api/c/{id}/plan"), &SetPlanBody { on })
            .await?;
        Ok(())
    }

    /// POST `/api/c/:id/plan` with `{"approve": true}`
    pub async fn approve_plan(&self, id: ConversationId) -> Result<(), ProtocolError> {
        let _: Value = self
            .post_json(
                &format!("/api/c/{id}/plan"),
                &ApprovePlanBody { approve: true },
            )
            .await?;
        Ok(())
    }

    /// POST `/api/approvals/:id` with `{"allow": allow, "source": "app"}`
    pub async fn respond_approval(
        &self,
        approval_id: &str,
        allow: bool,
    ) -> Result<(), ProtocolError> {
        self.respond_approval_with_values(approval_id, allow, None)
            .await
    }

    /// POST `/api/approvals/:id` with `{"allow": allow, "source": "app", "values"?: ...}`
    pub async fn respond_approval_with_values(
        &self,
        approval_id: &str,
        allow: bool,
        values: Option<HashMap<String, String>>,
    ) -> Result<(), ProtocolError> {
        let encoded_path = encode_approval_path(approval_id);
        let _: Value = self
            .post_json(
                &format!("/api/approvals/{encoded_path}"),
                &ApprovalBody {
                    allow,
                    source: "app",
                    values,
                },
            )
            .await?;
        Ok(())
    }

    /// POST `/api/c/:id/shell` with a new request id.
    pub async fn run_shell(
        &self,
        id: ConversationId,
        command: &str,
        context: bool,
    ) -> Result<u64, ProtocolError> {
        self.run_shell_with_request_id(id, command, context, &Self::new_request_id())
            .await
    }

    /// POST `/api/c/:id/shell`. Sending the same `request_id` again finds the first run instead of a second.
    pub async fn run_shell_with_request_id(
        &self,
        id: ConversationId,
        command: &str,
        context: bool,
        request_id: &str,
    ) -> Result<u64, ProtocolError> {
        let resp: TaskIdResponse = self
            .post_json(
                &format!("/api/c/{id}/shell"),
                &ShellBody {
                    command,
                    context,
                    request_id,
                },
            )
            .await?;
        Ok(resp.task_id)
    }

    /// GET `/api/c/:id/files`
    pub async fn list_files(
        &self,
        id: ConversationId,
    ) -> Result<FilesListResponse, ProtocolError> {
        self.get_json(&format!("/api/c/{id}/files")).await
    }

    /// GET `/api/c/:id/view?path=...`
    pub async fn view_file(
        &self,
        id: ConversationId,
        path: &str,
    ) -> Result<FileViewResponse, ProtocolError> {
        self.get_json_with_query(&format!("/api/c/{id}/view"), &[("path", path)], true)
            .await
    }

    /// GET `/api/c/:id/changes`
    pub async fn get_changes(
        &self,
        id: ConversationId,
    ) -> Result<ChangesResponse, ProtocolError> {
        self.get_json(&format!("/api/c/{id}/changes")).await
    }

    /// GET `/api/c/:id/changes/diff?path=...`
    pub async fn get_diff(
        &self,
        id: ConversationId,
        path: &str,
    ) -> Result<String, ProtocolError> {
        self.get_text_with_query(&format!("/api/c/{id}/changes/diff"), &[("path", path)])
            .await
    }

    /// POST `/api/c/:id/changes/revert`
    pub async fn revert_change(
        &self,
        id: ConversationId,
        path: &str,
    ) -> Result<(), ProtocolError> {
        let _: Value = self
            .post_json(&format!("/api/c/{id}/changes/revert"), &PathBody { path })
            .await?;
        Ok(())
    }

    /// GET `/api/c/:id/branches`
    pub async fn get_branches(
        &self,
        id: ConversationId,
    ) -> Result<BranchesResponse, ProtocolError> {
        self.get_json(&format!("/api/c/{id}/branches")).await
    }

    /// POST `/api/c/:id/branch`
    pub async fn switch_branch(
        &self,
        id: ConversationId,
        name: &str,
        create: bool,
        track: Option<&str>,
    ) -> Result<String, ProtocolError> {
        let name = if name.trim().is_empty() {
            None
        } else {
            Some(name)
        };
        let resp: BranchResponse = self
            .post_json_long(
                &format!("/api/c/{id}/branch"),
                &SwitchBranchBody {
                    name,
                    create,
                    track,
                },
            )
            .await?;
        Ok(resp.branch)
    }

    /// POST `/api/c/:id/chat`
    pub async fn send_chat(
        &self,
        id: ConversationId,
        text: &str,
        request_id: &str,
        quote_entry_id: Option<u64>,
    ) -> Result<ChatMessage, ProtocolError> {
        self.post_json(
            &format!("/api/c/{id}/chat"),
            &SendChatBody {
                text,
                request_id,
                quote: quote_entry_id.map(|entry_id| ChatQuoteRef { entry_id }),
            },
        )
        .await
    }

    /// POST `/api/c/:id/react`
    pub async fn toggle_reaction(
        &self,
        id: ConversationId,
        entry_id: u64,
        emoji: &str,
    ) -> Result<(), ProtocolError> {
        let _: Value = self
            .post_json(&format!("/api/c/{id}/react"), &ReactBody { entry_id, emoji })
            .await?;
        Ok(())
    }

    /// POST `/api/c/:id/pin`
    pub async fn toggle_pin(
        &self,
        id: ConversationId,
        entry_id: u64,
    ) -> Result<bool, ProtocolError> {
        let resp: PinResponse = self
            .post_json(&format!("/api/c/{id}/pin"), &PinBody { entry_id })
            .await?;
        Ok(resp.pinned)
    }

    /// POST `/api/c/:id/notes`
    pub async fn save_notes(
        &self,
        id: ConversationId,
        text: &str,
        rev: u64,
    ) -> Result<NotesEvent, ProtocolError> {
        let saved: SavedNotesResponse = self
            .post_json(&format!("/api/c/{id}/notes"), &SaveNotesBody { text, rev })
            .await?;
        Ok(NotesEvent {
            conversation_id: saved.conversation_id.unwrap_or(id),
            text: saved.text,
            rev: saved.rev,
            by: saved.by,
            at: saved.at,
        })
    }

    /// POST `/api/c/:id/turns`
    pub async fn turns_action(
        &self,
        id: ConversationId,
        action: &str,
        to: Option<&str>,
    ) -> Result<(), ProtocolError> {
        let _: Value = self
            .post_json(&format!("/api/c/{id}/turns"), &TurnsBody { action, to })
            .await?;
        Ok(())
    }

    /// GET `/api/c/:id/prompts`
    pub async fn get_prompts(
        &self,
        id: ConversationId,
    ) -> Result<Vec<PromptTemplate>, ProtocolError> {
        self.get_json(&format!("/api/c/{id}/prompts")).await
    }

    /// GET `/api/c/:id/context`
    pub async fn load_context(
        &self,
        id: ConversationId,
        before: u64,
        rows: u32,
    ) -> Result<Vec<ClientEntry>, ProtocolError> {
        let before_str = before.to_string();
        let rows_str = rows.to_string();
        let items: Vec<Value> = self
            .get_json_with_query(
                &format!("/api/c/{id}/context"),
                &[("before", &before_str), ("rows", &rows_str)],
                true,
            )
            .await?;
        Ok(decode_entries_tolerant(items))
    }

    /// GET `/api/c/:id/entry/:entryId`
    pub async fn load_full_entry(
        &self,
        id: ConversationId,
        entry_id: u64,
    ) -> Result<ClientEntry, ProtocolError> {
        self.get_json(&format!("/api/c/{id}/entry/{entry_id}")).await
    }

    /// POST `/api/c/:id/instructions`
    pub async fn set_instructions(
        &self,
        id: ConversationId,
        text: &str,
    ) -> Result<(), ProtocolError> {
        let _: Value = self
            .post_json(&format!("/api/c/{id}/instructions"), &TextBody { text })
            .await?;
        Ok(())
    }

    /// DELETE `/api/c/:id/artifacts/:artifactId`
    pub async fn delete_artifact(
        &self,
        id: ConversationId,
        artifact_id: &str,
    ) -> Result<(), ProtocolError> {
        let encoded_artifact = percent_encode_segment(artifact_id);
        let _: Value = self
            .delete_json(&format!("/api/c/{id}/artifacts/{encoded_artifact}"))
            .await?;
        Ok(())
    }

    /// GET `/api/c/:id/history` (accepts both server JSON array `ClientEntry[]` and object page shape)
    pub async fn load_history(
        &self,
        conv_id: ConversationId,
        before: Option<u64>,
        around: Option<u64>,
        until: Option<u64>,
    ) -> Result<HistoryPageResponse, ProtocolError> {
        let before_s = before.map(|v| v.to_string());
        let around_s = around.map(|v| v.to_string());
        let until_s = until.map(|v| v.to_string());
        let mut query: Vec<(&str, &str)> = Vec::new();
        if let Some(ref b) = before_s {
            query.push(("before", b.as_str()));
        }
        if let Some(ref a) = around_s {
            query.push(("around", a.as_str()));
        }
        if let Some(ref u) = until_s {
            query.push(("until", u.as_str()));
        }
        let val: Value = self
            .get_json_with_query(&format!("/api/c/{conv_id}/history"), &query, true)
            .await?;
        if val.is_array() {
            let items: Vec<Value> = serde_json::from_value(val)?;
            let entries = decode_entries_tolerant(items);
            let next_before = entries.first().map(ClientEntry::id);
            let has_more = entries.len() >= 400;
            Ok(HistoryPageResponse {
                entries,
                has_more,
                next_before,
                extra: HashMap::new(),
            })
        } else {
            Ok(serde_json::from_value(val)?)
        }
    }

    /// GET `/api/c/:id/export`
    pub async fn export_markdown(&self, conv_id: ConversationId) -> Result<String, ProtocolError> {
        self.get_text(&format!("/api/c/{conv_id}/export")).await
    }

    /// GET `/api/c/:id/image/:entryId/:index`
    pub async fn fetch_entry_image(
        &self,
        conv_id: ConversationId,
        entry_id: u64,
        index: usize,
    ) -> Result<Vec<u8>, ProtocolError> {
        self.get_bytes_with_query(&format!("/api/c/{conv_id}/image/{entry_id}/{index}"), &[])
            .await
    }

    /// GET `/api/c/:id/file?path=...`
    pub async fn fetch_session_file_bytes(
        &self,
        conv_id: ConversationId,
        path: &str,
    ) -> Result<Vec<u8>, ProtocolError> {
        self.get_bytes_with_query(&format!("/api/c/{conv_id}/file"), &[("path", path)])
            .await
    }

    /// GET `/a/:convId/:artifactId/:version`
    pub async fn get_artifact_content(
        &self,
        conv_id: ConversationId,
        artifact_id: &str,
        version: &str,
    ) -> Result<String, ProtocolError> {
        let encoded_art = percent_encode_segment(artifact_id);
        let encoded_ver = percent_encode_segment(version);
        self.get_text(&format!("/a/{conv_id}/{encoded_art}/{encoded_ver}"))
            .await
    }

    /// GET `/api/c/:id/shares`
    pub async fn get_shares(&self, conv_id: ConversationId) -> Result<SharesResponse, ProtocolError> {
        self.get_json(&format!("/api/c/{conv_id}/shares")).await
    }

    /// POST `/api/c/:id/shares`
    pub async fn create_share(
        &self,
        conv_id: ConversationId,
        artifact_id: &str,
        version: Option<u32>,
        hours: Option<u32>,
    ) -> Result<ShareView, ProtocolError> {
        self.post_json(
            &format!("/api/c/{conv_id}/shares"),
            &CreateShareBody {
                id: artifact_id,
                version,
                hours,
            },
        )
        .await
    }

    /// POST `/api/c/:id/shares/:token`
    pub async fn revoke_share(
        &self,
        conv_id: ConversationId,
        token: &str,
    ) -> Result<(), ProtocolError> {
        let encoded_tok = percent_encode_segment(token);
        let _: Value = self
            .post_json(&format!("/api/c/{conv_id}/shares/{encoded_tok}"), &EmptyBody {})
            .await?;
        Ok(())
    }

    /// GET `/api/c/:id/download?path=<relative>` (raw file bytes, e.g. exported PNG/PDF/etc.)
    pub async fn download_session_file(
        &self,
        conv_id: ConversationId,
        relative_path: &str,
    ) -> Result<Vec<u8>, ProtocolError> {
        self.get_bytes_with_query(
            &format!("/api/c/{conv_id}/download"),
            &[("path", relative_path)],
        )
        .await
    }

    // ── area: protocol ──

    /// POST `/api/c/:id/shell/:taskId/stop`: stop a running `!` command.
    pub async fn stop_shell(&self, id: ConversationId, task_id: u64) -> Result<(), ProtocolError> {
        let _: Value = self
            .post_json(&format!("/api/c/{id}/shell/{task_id}/stop"), &EmptyBody {})
            .await?;
        Ok(())
    }

    /// POST `/api/c/:id/goal` with `{ command }`: Pi keeps working until `command` passes.
    pub async fn set_goal(&self, id: ConversationId, command: &str) -> Result<(), ProtocolError> {
        let _: Value = self
            .post_json(&format!("/api/c/{id}/goal"), &GoalBody { command: Some(command), clear: false })
            .await?;
        Ok(())
    }

    /// POST `/api/c/:id/goal` with `{ clear: true }`.
    pub async fn clear_goal(&self, id: ConversationId) -> Result<(), ProtocolError> {
        let _: Value = self
            .post_json(&format!("/api/c/{id}/goal"), &GoalBody { command: None, clear: true })
            .await?;
        Ok(())
    }

    /// POST `/api/c/:id/watch`: watch the session's pull request, or `pr` (a number or an address).
    pub async fn watch_pr(
        &self,
        id: ConversationId,
        pr: Option<&str>,
    ) -> Result<WatchStarted, ProtocolError> {
        self.post_json(&format!("/api/c/{id}/watch"), &WatchBody { pr, stop: false })
            .await
    }

    /// POST `/api/c/:id/watch` with `{ stop: true }`.
    pub async fn unwatch_pr(&self, id: ConversationId) -> Result<(), ProtocolError> {
        let _: Value = self
            .post_json(&format!("/api/c/{id}/watch"), &WatchBody { pr: None, stop: true })
            .await?;
        Ok(())
    }

    /// POST `/api/c/:id/worktree` with `{ remove: true, force }`. `force` removes it with uncommitted changes.
    pub async fn remove_worktree(&self, id: ConversationId, force: bool) -> Result<(), ProtocolError> {
        let _: Value = self
            .post_json_long(
                &format!("/api/c/{id}/worktree"),
                &RemoveWorktreeBody { remove: true, force },
            )
            .await?;
        Ok(())
    }

    /// GET `/api/c/:id/trust`: whether Pi trusts the session's project.
    pub async fn get_trust(&self, id: ConversationId) -> Result<ProjectTrust, ProtocolError> {
        self.get_json(&format!("/api/c/{id}/trust")).await
    }

    /// POST `/api/c/:id/trust` with `{ choice }` (owner only).
    pub async fn set_trust(
        &self,
        id: ConversationId,
        choice: TrustChoice,
    ) -> Result<ProjectTrust, ProtocolError> {
        self.post_json(&format!("/api/c/{id}/trust"), &TrustBody { choice })
            .await
    }

    /// POST `/api/c/:id/reveal` with `{ path }`: show a path in the server machine's file manager (owner only).
    pub async fn reveal_path(&self, id: ConversationId, path: &str) -> Result<(), ProtocolError> {
        let _: Value = self
            .post_json(&format!("/api/c/{id}/reveal"), &PathBody { path })
            .await?;
        Ok(())
    }

    /// POST `/api/c/:id/limit/retry`: a run that waits for its provider's limit tries now.
    /// `false`: no run waited.
    pub async fn retry_limit(&self, id: ConversationId) -> Result<bool, ProtocolError> {
        let resp: OkResponse = self
            .post_json(&format!("/api/c/{id}/limit/retry"), &EmptyBody {})
            .await?;
        Ok(resp.ok)
    }

    /// POST `/api/c/:id/typing` with `{ where }`: where the person types; `None` stops it.
    pub async fn send_typing(
        &self,
        id: ConversationId,
        place: Option<TypingPlace>,
    ) -> Result<(), ProtocolError> {
        let _: Value = self
            .post_json(&format!("/api/c/{id}/typing"), &TypingBody { place })
            .await?;
        Ok(())
    }

    /// GET `/api/c/:id/artifacts/:artifactId/download(?version=)`: an artifact version as a file (bytes;
    /// a ZIP when it has assets).
    pub async fn download_artifact(
        &self,
        id: ConversationId,
        artifact_id: &str,
        version: Option<u32>,
    ) -> Result<Vec<u8>, ProtocolError> {
        let encoded_artifact = percent_encode_segment(artifact_id);
        let version = version.map(|v| v.to_string());
        let query: Vec<(&str, &str)> = version.as_deref().map(|v| ("version", v)).into_iter().collect();
        self.get_bytes_with_query(
            &format!("/api/c/{id}/artifacts/{encoded_artifact}/download"),
            &query,
        )
        .await
    }

    /// POST `/api/c/:id/branch` with `{ track, name? }`: make a local branch that follows the remote branch
    /// `track` (as `origin/feature`), and switch to it. `name` defaults to the remote branch's own name.
    pub async fn track_branch(
        &self,
        id: ConversationId,
        track: &str,
        name: Option<&str>,
    ) -> Result<String, ProtocolError> {
        let resp: BranchResponse = self
            .post_json(&format!("/api/c/{id}/branch"), &TrackBranchBody { track, name })
            .await?;
        Ok(resp.branch)
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct GoalBody<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    command: Option<&'a str>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    clear: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct WatchBody<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    pr: Option<&'a str>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    stop: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RemoveWorktreeBody {
    remove: bool,
    force: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TrustBody {
    choice: TrustChoice,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TypingBody {
    #[serde(rename = "where")]
    place: Option<TypingPlace>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TrackBranchBody<'a> {
    track: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<&'a str>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OkResponse {
    #[serde(default)]
    ok: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::test_support::mock;
    use serde_json::json;

    #[tokio::test]
    async fn shell_sends_request_id_and_stop_route() {
        let (client, server) = mock(r#"{"taskId":12}"#).await;
        let task = client
            .run_shell_with_request_id(3, "ls -la", false, "req-1")
            .await
            .unwrap();
        assert_eq!(task, 12);
        server.await.unwrap().assert_call(
            "POST",
            "/api/c/3/shell",
            Some(json!({"command": "ls -la", "context": false, "requestId": "req-1"})),
        );

        let (client, server) = mock(r#"{"taskId":13}"#).await;
        client.run_shell(3, "pwd", true).await.unwrap();
        let body = server.await.unwrap().body_json();
        assert_eq!(body["context"], true);
        assert!(body["requestId"].as_str().is_some_and(|id| id.len() >= 8));

        let (client, server) = mock(r#"{"ok":true}"#).await;
        client.stop_shell(3, 12).await.unwrap();
        server
            .await
            .unwrap()
            .assert_call("POST", "/api/c/3/shell/12/stop", Some(json!({})));
    }

    #[tokio::test]
    async fn goal_set_and_clear() {
        let (client, server) = mock(r#"{"ok":true}"#).await;
        client.set_goal(4, "cargo test").await.unwrap();
        server
            .await
            .unwrap()
            .assert_call("POST", "/api/c/4/goal", Some(json!({"command": "cargo test"})));

        let (client, server) = mock(r#"{"ok":true}"#).await;
        client.clear_goal(4).await.unwrap();
        server
            .await
            .unwrap()
            .assert_call("POST", "/api/c/4/goal", Some(json!({"clear": true})));
    }

    #[tokio::test]
    async fn watch_start_and_stop() {
        let (client, server) = mock(r#"{"number":42}"#).await;
        let watch = client.watch_pr(5, Some("42")).await.unwrap();
        assert_eq!(watch.number, 42);
        server
            .await
            .unwrap()
            .assert_call("POST", "/api/c/5/watch", Some(json!({"pr": "42"})));

        let (client, server) = mock(r#"{"number":7}"#).await;
        client.watch_pr(5, None).await.unwrap();
        server
            .await
            .unwrap()
            .assert_call("POST", "/api/c/5/watch", Some(json!({})));

        let (client, server) = mock(r#"{"ok":true}"#).await;
        client.unwatch_pr(5).await.unwrap();
        server
            .await
            .unwrap()
            .assert_call("POST", "/api/c/5/watch", Some(json!({"stop": true})));
    }

    #[tokio::test]
    async fn worktree_remove_with_force() {
        let (client, server) = mock(r#"{"ok":true}"#).await;
        client.remove_worktree(6, true).await.unwrap();
        server.await.unwrap().assert_call(
            "POST",
            "/api/c/6/worktree",
            Some(json!({"remove": true, "force": true})),
        );
    }

    #[tokio::test]
    async fn trust_get_and_set() {
        const TRUST: &str = r#"{"folder":"/w/app","parent":"/w","saved":null,"defaultProjectTrust":"ask","trusted":false,"folders":["/w/app/.agents/skills"],"skills":[{"name":"deploy","description":"Ship it"}],"ownSkills":[],"settings":true,"ask":true}"#;
        let (client, server) = mock(TRUST).await;
        let trust = client.get_trust(7).await.unwrap();
        assert_eq!(trust.folder, "/w/app");
        assert_eq!(trust.parent.as_deref(), Some("/w"));
        assert!(trust.ask && trust.settings && !trust.trusted);
        assert_eq!(trust.skills[0].name, "deploy");
        server.await.unwrap().assert_call("GET", "/api/c/7/trust", None);

        let (client, server) = mock(TRUST).await;
        client.set_trust(7, TrustChoice::TrustParent).await.unwrap();
        server.await.unwrap().assert_call(
            "POST",
            "/api/c/7/trust",
            Some(json!({"choice": "trust-parent"})),
        );
    }

    #[tokio::test]
    async fn reveal_retry_limit_and_typing() {
        let (client, server) = mock(r#"{"ok":true}"#).await;
        client.reveal_path(8, "src/main.rs").await.unwrap();
        server
            .await
            .unwrap()
            .assert_call("POST", "/api/c/8/reveal", Some(json!({"path": "src/main.rs"})));

        let (client, server) = mock(r#"{"ok":false}"#).await;
        assert!(!client.retry_limit(8).await.unwrap());
        server
            .await
            .unwrap()
            .assert_call("POST", "/api/c/8/limit/retry", Some(json!({})));

        let (client, server) = mock(r#"{"ok":true}"#).await;
        client.send_typing(8, Some(TypingPlace::Chat)).await.unwrap();
        server
            .await
            .unwrap()
            .assert_call("POST", "/api/c/8/typing", Some(json!({"where": "chat"})));

        let (client, server) = mock(r#"{"ok":true}"#).await;
        client.send_typing(8, None).await.unwrap();
        server
            .await
            .unwrap()
            .assert_call("POST", "/api/c/8/typing", Some(json!({"where": null})));
    }

    #[tokio::test]
    async fn artifact_download_with_and_without_version() {
        let (client, server) =
            crate::client::test_support::mock_with("200 OK", "application/zip", vec![b'P', b'K']).await;
        let bytes = client.download_artifact(3, "dash board", Some(2)).await.unwrap();
        assert_eq!(bytes, vec![b'P', b'K']);
        server.await.unwrap().assert_call(
            "GET",
            "/api/c/3/artifacts/dash%20board/download?version=2",
            None,
        );

        let (client, server) =
            crate::client::test_support::mock_with("200 OK", "text/html", b"<p>".to_vec()).await;
        client.download_artifact(3, "dash", None).await.unwrap();
        server
            .await
            .unwrap()
            .assert_call("GET", "/api/c/3/artifacts/dash/download", None);
    }

    #[tokio::test]
    async fn track_remote_branch() {
        let (client, server) = mock(r#"{"branch":"feature"}"#).await;
        let branch = client.track_branch(9, "origin/feature", None).await.unwrap();
        assert_eq!(branch, "feature");
        server.await.unwrap().assert_call(
            "POST",
            "/api/c/9/branch",
            Some(json!({"track": "origin/feature"})),
        );
    }

    #[tokio::test]
    async fn b330b_switch_branch_sends_local_create_and_track_bodies() {
        // Local branch switch omits `create` and `track`.
        let (client, server) = mock(r#"{"branch":"main"}"#).await;
        let branch = client.switch_branch(9, "main", false, None).await.unwrap();
        assert_eq!(branch, "main");
        server.await.unwrap().assert_call(
            "POST",
            "/api/c/9/branch",
            Some(json!({"name": "main"})),
        );

        // Create a new local branch sets `create: true` and omits `track`.
        let (client, server) = mock(r#"{"branch":"feat-x"}"#).await;
        let branch = client.switch_branch(9, "feat-x", true, None).await.unwrap();
        assert_eq!(branch, "feat-x");
        server.await.unwrap().assert_call(
            "POST",
            "/api/c/9/branch",
            Some(json!({"name": "feat-x", "create": true})),
        );

        // Track a remote branch sends `{ "track": "origin/x" }` without an empty `name`.
        let (client, server) = mock(r#"{"branch":"x"}"#).await;
        let branch = client
            .switch_branch(9, "", false, Some("origin/x"))
            .await
            .unwrap();
        assert_eq!(branch, "x");
        server.await.unwrap().assert_call(
            "POST",
            "/api/c/9/branch",
            Some(json!({"track": "origin/x"})),
        );
    }
}
