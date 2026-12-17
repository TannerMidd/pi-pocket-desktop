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
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SwitchBranchBody<'a> {
    name: &'a str,
    create: bool,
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
            .post_json(&format!("/api/c/{id}/fork"), &ForkBody { entry_id, worktree })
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

    /// POST `/api/c/:id/shell`
    pub async fn run_shell(
        &self,
        id: ConversationId,
        command: &str,
        context: bool,
    ) -> Result<u64, ProtocolError> {
        let resp: TaskIdResponse = self
            .post_json(
                &format!("/api/c/{id}/shell"),
                &ShellBody { command, context },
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
    ) -> Result<String, ProtocolError> {
        let resp: BranchResponse = self
            .post_json(
                &format!("/api/c/{id}/branch"),
                &SwitchBranchBody { name, create },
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
        self.get_json_with_query(
            &format!("/api/c/{id}/context"),
            &[("before", &before_str), ("rows", &rows_str)],
            true,
        )
        .await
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
            let entries: Vec<ClientEntry> = serde_json::from_value(val)?;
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
}
