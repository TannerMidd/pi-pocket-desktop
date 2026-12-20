use super::*;

/// The largest Pippen speech PCM body read into memory (X-237).
pub const MAX_PCM_BODY_BYTES: usize = 64 * 1024 * 1024;

/// The total time limit of `POST /api/x/updates/apply` (X-248): above the server's
/// 20-minute `NPM_TIMEOUT_MS` (plus git fetch overhead) so a long `npm` install finishes
/// before the client times out.
pub const UPDATE_APPLY_TIMEOUT: Duration = Duration::from_secs(25 * 60);

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct UpdateSessionTagsBody<'a> {
    ids: &'a [ConversationId],
    #[serde(skip_serializing_if = "<[String]>::is_empty")]
    add: &'a [String],
    #[serde(skip_serializing_if = "<[String]>::is_empty")]
    remove: &'a [String],
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SteerAgyRunBody<'a> {
    message: &'a str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct HoursBody {
    hours: u32,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ApplyUpdatesBody {
    confirm_warning: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CleanupPlanBody<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    ids: Option<&'a [ConversationId]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    older_than_days: Option<u32>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CleanupIdsBody<'a> {
    ids: &'a [ConversationId],
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CleanupRemoveBody<'a> {
    ids: &'a [ConversationId],
    #[serde(rename = "async", skip_serializing_if = "std::ops::Not::not")]
    async_mode: bool,
}

impl PocketClient {
    /// GET `/api/x/session-tags/tags`
    pub async fn get_session_tags(&self) -> Result<SessionTagsResponse, ProtocolError> {
        self.get_json_with_pocket_header("/api/x/session-tags/tags")
            .await
    }

    /// POST `/api/x/session-tags/tags`
    pub async fn update_session_tags(
        &self,
        ids: &[ConversationId],
        add: &[String],
        remove: &[String],
    ) -> Result<SessionTagsResponse, ProtocolError> {
        self.post_json(
            "/api/x/session-tags/tags",
            &UpdateSessionTagsBody { ids, add, remove },
        )
        .await
    }

    /// GET `/api/x/antigravity/runs/:convId`
    pub async fn get_agy_runs(
        &self,
        conv_id: ConversationId,
    ) -> Result<AgyRunsResponse, ProtocolError> {
        self.get_json_with_pocket_header(&format!("/api/x/antigravity/runs/{conv_id}"))
            .await
    }

    /// GET `/api/x/antigravity/runs/:convId/:runId/steps?since=...&gen=...&tail=...`
    pub async fn get_agy_steps(
        &self,
        conv_id: ConversationId,
        run_id: &str,
        since: u64,
        r#gen: &str,
        tail: usize,
    ) -> Result<AgyStepsResponse, ProtocolError> {
        let encoded_run = percent_encode_segment(run_id);
        let since_str = since.to_string();
        let tail_str = tail.to_string();
        let mut query: Vec<(&str, &str)> = vec![("since", since_str.as_str())];
        if !r#gen.is_empty() {
            query.push(("gen", r#gen));
        }
        if tail > 0 {
            query.push(("tail", tail_str.as_str()));
        }
        self.get_json_with_query_and_pocket_header(
            &format!("/api/x/antigravity/runs/{conv_id}/{encoded_run}/steps"),
            &query,
        )
        .await
    }

    /// POST `/api/x/antigravity/runs/:convId/:runId/stop`
    pub async fn stop_agy_run(
        &self,
        conv_id: ConversationId,
        run_id: &str,
    ) -> Result<Value, ProtocolError> {
        let encoded_run = percent_encode_segment(run_id);
        self.post_json(
            &format!("/api/x/antigravity/runs/{conv_id}/{encoded_run}/stop"),
            &EmptyBody {},
        )
        .await
    }

    /// POST `/api/x/antigravity/runs/:convId/:runId/steer`
    pub async fn steer_agy_run(
        &self,
        conv_id: ConversationId,
        run_id: &str,
        message: &str,
    ) -> Result<(), ProtocolError> {
        let encoded_run = percent_encode_segment(run_id);
        let _: Value = self
            .post_json(
                &format!("/api/x/antigravity/runs/{conv_id}/{encoded_run}/steer"),
                &SteerAgyRunBody { message },
            )
            .await?;
        Ok(())
    }

    /// GET `/api/x/antigravity/runs/:convId/:runId/diff?path=...`
    pub async fn get_agy_diff(
        &self,
        conv_id: ConversationId,
        run_id: &str,
        path: &str,
    ) -> Result<Value, ProtocolError> {
        let encoded_run = percent_encode_segment(run_id);
        self.get_json_with_query_and_pocket_header(
            &format!("/api/x/antigravity/runs/{conv_id}/{encoded_run}/diff"),
            &[("path", path)],
        )
        .await
    }

    /// GET `/api/x/ask-someone/questions/:convId`
    pub async fn get_ask_someone_questions(
        &self,
        conv_id: ConversationId,
    ) -> Result<AskSomeoneListResponse, ProtocolError> {
        self.get_json_with_pocket_header(&format!("/api/x/ask-someone/questions/{conv_id}"))
            .await
    }

    /// POST `/api/x/ask-someone/questions/:convId/:qid/link`
    pub async fn create_ask_someone_link(
        &self,
        conv_id: ConversationId,
        qid: &str,
        hours: u32,
    ) -> Result<Value, ProtocolError> {
        let encoded_qid = percent_encode_segment(qid);
        self.post_json(
            &format!("/api/x/ask-someone/questions/{conv_id}/{encoded_qid}/link"),
            &HoursBody { hours },
        )
        .await
    }

    /// DELETE `/api/x/ask-someone/questions/:convId/:qid/link`
    pub async fn delete_ask_someone_link(
        &self,
        conv_id: ConversationId,
        qid: &str,
    ) -> Result<(), ProtocolError> {
        let encoded_qid = percent_encode_segment(qid);
        let _: Value = self
            .delete_json(&format!(
                "/api/x/ask-someone/questions/{conv_id}/{encoded_qid}/link"
            ))
            .await?;
        Ok(())
    }

    /// DELETE `/api/x/ask-someone/questions/:convId/:qid`
    pub async fn delete_ask_someone_question(
        &self,
        conv_id: ConversationId,
        qid: &str,
    ) -> Result<(), ProtocolError> {
        let encoded_qid = percent_encode_segment(qid);
        let _: Value = self
            .delete_json(&format!(
                "/api/x/ask-someone/questions/{conv_id}/{encoded_qid}"
            ))
            .await?;
        Ok(())
    }

    /// POST `/api/x/ask-someone/questions/:convId/:qid/used`
    pub async fn mark_ask_someone_used(
        &self,
        conv_id: ConversationId,
        qid: &str,
    ) -> Result<(), ProtocolError> {
        let encoded_qid = percent_encode_segment(qid);
        let _: Value = self
            .post_json(
                &format!("/api/x/ask-someone/questions/{conv_id}/{encoded_qid}/used"),
                &EmptyBody {},
            )
            .await?;
        Ok(())
    }

    /// GET `/api/x/updates/status`
    pub async fn get_updates_status(&self) -> Result<UpdatesStatus, ProtocolError> {
        self.get_json_with_pocket_header("/api/x/updates/status")
            .await
    }

    /// POST `/api/x/updates/check`
    pub async fn check_updates(&self) -> Result<UpdatesStatus, ProtocolError> {
        self.post_json_long("/api/x/updates/check", &EmptyBody {}).await
    }

    async fn post_json_with_timeout<B: Serialize + ?Sized, T: DeserializeOwned>(
        &self,
        path: &str,
        body: &B,
        timeout: Duration,
    ) -> Result<T, ProtocolError> {
        let url = self.build_url(path, &[])?;
        let payload = serde_json::to_string(body)?;
        let resp = self
            .send_request_within(Method::POST, url, true, true, Some(payload), Some(timeout))
            .await?;
        read_json(resp).await
    }

    /// POST `/api/x/updates/apply`
    pub async fn apply_updates(&self, confirm_warning: bool) -> Result<Value, ProtocolError> {
        self.post_json_with_timeout(
            "/api/x/updates/apply",
            &ApplyUpdatesBody { confirm_warning },
            UPDATE_APPLY_TIMEOUT,
        )
        .await
    }

    /// POST `/api/x/session-cleanup/plan`
    pub async fn cleanup_plan(
        &self,
        ids: Option<&[ConversationId]>,
        older_than_days: Option<u32>,
    ) -> Result<CleanupPlanResponse, ProtocolError> {
        self.post_json_long(
            "/api/x/session-cleanup/plan",
            &CleanupPlanBody {
                ids,
                older_than_days,
            },
        )
        .await
    }

    /// POST `/api/x/session-cleanup/clean-up`
    pub async fn cleanup_worktrees(
        &self,
        ids: &[ConversationId],
    ) -> Result<Value, ProtocolError> {
        self.post_json_long("/api/x/session-cleanup/clean-up", &CleanupIdsBody { ids })
            .await
    }

    /// POST `/api/x/session-cleanup/remove`
    pub async fn cleanup_remove(
        &self,
        ids: &[ConversationId],
        async_mode: bool,
    ) -> Result<Value, ProtocolError> {
        self.post_json_long(
            "/api/x/session-cleanup/remove",
            &CleanupRemoveBody { ids, async_mode },
        )
        .await
    }

    /// GET `/api/x/session-cleanup/job`
    pub async fn cleanup_job(&self) -> Result<CleanupJobResponse, ProtocolError> {
        self.get_json_with_pocket_header("/api/x/session-cleanup/job")
            .await
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ApplyUpdatesWithBusyBody {
    confirm_warning: bool,
    allow_busy: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AutoCleanupPreviewBody {
    #[serde(skip_serializing_if = "Option::is_none")]
    idle_days: Option<u32>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AutoCleanupConfigBody {
    #[serde(skip_serializing_if = "Option::is_none")]
    enabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    idle_days: Option<u32>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SchedulePurgeBody {
    compact: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct HushTierBody<'a> {
    tier: &'a str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct HushListenBody<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    stream: Option<&'a str>,
    pcm: &'a str,
    end: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PippenSpeakBody<'a> {
    text: &'a str,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    queue: bool,
}

fn header_text(headers: &HeaderMap, name: &str) -> Option<String> {
    headers
        .get(name)
        .and_then(|value| value.to_str().ok())
        .map(str::to_string)
}

impl PocketClient {
    /// POST `/api/x/updates/apply` with `allowBusy`: the server updates while sessions work when it is true.
    pub async fn apply_updates_with(
        &self,
        confirm_warning: bool,
        allow_busy: bool,
    ) -> Result<UpdatesApplyResponse, ProtocolError> {
        self.post_json_with_timeout(
            "/api/x/updates/apply",
            &ApplyUpdatesWithBusyBody {
                confirm_warning,
                allow_busy,
            },
            UPDATE_APPLY_TIMEOUT,
        )
        .await
    }

    /// POST `/api/x/session-cleanup/worktree-inventory`
    pub async fn cleanup_worktree_inventory(&self) -> Result<WorktreeInventory, ProtocolError> {
        let resp: WorktreeInventoryResponse = self
            .post_json_long("/api/x/session-cleanup/worktree-inventory", &EmptyBody {})
            .await?;
        Ok(resp.inventory)
    }

    /// GET `/api/x/session-cleanup/auto-cleanup`
    pub async fn cleanup_auto_status(&self) -> Result<AutoCleanupStatus, ProtocolError> {
        let resp: AutoCleanupStatusResponse = self
            .get_json_with_pocket_header("/api/x/session-cleanup/auto-cleanup")
            .await?;
        Ok(resp.auto_cleanup)
    }

    /// POST `/api/x/session-cleanup/auto-cleanup-preview`: `None` uses the configured days.
    pub async fn cleanup_auto_preview(
        &self,
        idle_days: Option<u32>,
    ) -> Result<AutoCleanupPreview, ProtocolError> {
        let resp: AutoCleanupPreviewResponse = self
            .post_json_long(
                "/api/x/session-cleanup/auto-cleanup-preview",
                &AutoCleanupPreviewBody { idle_days },
            )
            .await?;
        Ok(resp.preview)
    }

    /// POST `/api/x/session-cleanup/auto-cleanup-config`: changes only the parts that are `Some`.
    pub async fn cleanup_auto_config(
        &self,
        enabled: Option<bool>,
        idle_days: Option<u32>,
    ) -> Result<AutoCleanupStatus, ProtocolError> {
        let resp: AutoCleanupStatusResponse = self
            .post_json(
                "/api/x/session-cleanup/auto-cleanup-config",
                &AutoCleanupConfigBody { enabled, idle_days },
            )
            .await?;
        Ok(resp.auto_cleanup)
    }

    /// POST `/api/x/session-cleanup/schedule-purge`: the purge runs at the next server start.
    pub async fn cleanup_schedule_purge(
        &self,
        compact: bool,
    ) -> Result<ScheduledPurge, ProtocolError> {
        let resp: SchedulePurgeResponse = self
            .post_json(
                "/api/x/session-cleanup/schedule-purge",
                &SchedulePurgeBody { compact },
            )
            .await?;
        Ok(resp.scheduled)
    }

    /// POST `/api/x/session-cleanup/cancel-purge`: true when a scheduled purge was cancelled.
    pub async fn cleanup_cancel_purge(&self) -> Result<bool, ProtocolError> {
        let resp: CancelPurgeResponse = self
            .post_json("/api/x/session-cleanup/cancel-purge", &EmptyBody {})
            .await?;
        Ok(resp.cancelled)
    }

    /// GET `/api/x/antigravity/models` (`?refresh=1` skips the server's cache)
    pub async fn get_agy_models(&self, refresh: bool) -> Result<AgyModelsResponse, ProtocolError> {
        let query: &[(&str, &str)] = if refresh { &[("refresh", "1")] } else { &[] };
        self.get_json_with_query_and_pocket_header("/api/x/antigravity/models", query)
            .await
    }

    /// GET `/api/x/antigravity/agents` (`?refresh=1` skips the server's cache)
    pub async fn get_agy_agents(&self, refresh: bool) -> Result<AgyAgentsResponse, ProtocolError> {
        let query: &[(&str, &str)] = if refresh { &[("refresh", "1")] } else { &[] };
        self.get_json_with_query_and_pocket_header("/api/x/antigravity/agents", query)
            .await
    }

    /// GET `/api/x/hush/status`
    pub async fn hush_status(&self) -> Result<HushStatus, ProtocolError> {
        self.get_json_with_pocket_header("/api/x/hush/status").await
    }

    /// POST `/api/x/hush/setup`: starts the download of the chosen tier.
    pub async fn hush_setup(&self) -> Result<HushStatus, ProtocolError> {
        self.post_json("/api/x/hush/setup", &EmptyBody {}).await
    }

    /// DELETE `/api/x/hush/setup`: removes the models and the runtime.
    pub async fn hush_remove(&self) -> Result<HushStatus, ProtocolError> {
        self.delete_json("/api/x/hush/setup").await
    }

    /// PUT `/api/extension-settings/hush`: chooses the Hush tier (`lite` or `accurate`).
    pub async fn hush_set_tier(
        &self,
        tier: &str,
    ) -> Result<ExtensionSettingsSchema, ProtocolError> {
        self.put_json("/api/extension-settings/hush", &HushTierBody { tier })
            .await
    }

    /// POST `/api/x/hush/listen`: one piece of a dictation (base64 PCM). `stream` is `None` for the first piece.
    pub async fn hush_listen(
        &self,
        stream: Option<&str>,
        pcm_base64: &str,
        end: bool,
    ) -> Result<HushListenResponse, ProtocolError> {
        self.post_json(
            "/api/x/hush/listen",
            &HushListenBody {
                stream,
                pcm: pcm_base64,
                end,
            },
        )
        .await
    }

    /// GET `/api/x/pippen-voice/status`
    pub async fn pippen_voice_status(&self) -> Result<LocalModelStatus, ProtocolError> {
        self.get_json_with_pocket_header("/api/x/pippen-voice/status")
            .await
    }

    /// POST `/api/x/pippen-voice/setup`
    pub async fn pippen_voice_setup(&self) -> Result<LocalModelStatus, ProtocolError> {
        self.post_json("/api/x/pippen-voice/setup", &EmptyBody {})
            .await
    }

    /// DELETE `/api/x/pippen-voice/setup`
    pub async fn pippen_voice_remove(&self) -> Result<LocalModelStatus, ProtocolError> {
        self.delete_json("/api/x/pippen-voice/setup").await
    }

    /// POST `/api/x/pippen-voice/prepare`: starts the voice engine before the first reply.
    pub async fn pippen_voice_prepare(&self) -> Result<PippenPrepareResponse, ProtocolError> {
        self.post_json("/api/x/pippen-voice/prepare", &EmptyBody {})
            .await
    }

    /// POST `/api/x/pippen-voice/speak`: streams raw PCM16LE audio chunks as the server synthesizes
    /// them, enforcing [`MAX_PCM_BODY_BYTES`] across the stream. Dropping the returned
    /// [`PippenSpeechStream`] aborts the HTTP request and cancels synthesis on the server.
    pub async fn pippen_voice_speak_stream(
        &self,
        text: &str,
        queue: bool,
    ) -> Result<PippenSpeechStream, ProtocolError> {
        let url = self.build_url("/api/x/pippen-voice/speak", &[])?;
        let payload = serde_json::to_string(&PippenSpeakBody { text, queue })?;
        let resp = self
            .send_request(Method::POST, url, true, true, Some(payload))
            .await?;
        if resp
            .content_length()
            .is_some_and(|len| len > MAX_PCM_BODY_BYTES as u64)
        {
            return Err(ProtocolError::TooLarge {
                limit: MAX_PCM_BODY_BYTES,
            });
        }
        let headers = resp.headers().clone();
        Ok(PippenSpeechStream {
            sample_rate: header_text(&headers, "x-sample-rate")
                .and_then(|v| v.parse().ok())
                .filter(|&r| r > 0)
                .unwrap_or(24_000),
            channels: header_text(&headers, "x-channels")
                .and_then(|v| v.parse().ok())
                .filter(|&c| c > 0)
                .unwrap_or(1),
            sample_format: header_text(&headers, "x-sample-format"),
            max_bytes: MAX_PCM_BODY_BYTES,
            read_bytes: 0,
            resp,
        })
    }

    /// POST `/api/x/pippen-voice/speak`: the whole PCM audio of `text`. `queue` keeps the person's part that plays.
    pub async fn pippen_voice_speak(
        &self,
        text: &str,
        queue: bool,
    ) -> Result<PippenSpeech, ProtocolError> {
        let url = self.build_url("/api/x/pippen-voice/speak", &[])?;
        let payload = serde_json::to_string(&PippenSpeakBody { text, queue })?;
        let resp = self
            .send_request(Method::POST, url, true, true, Some(payload))
            .await?;
        let headers = resp.headers().clone();
        let pcm = read_body_capped(resp, MAX_PCM_BODY_BYTES).await?;
        Ok(PippenSpeech {
            sample_rate: header_text(&headers, "x-sample-rate").and_then(|v| v.parse().ok()),
            channels: header_text(&headers, "x-channels").and_then(|v| v.parse().ok()),
            sample_format: header_text(&headers, "x-sample-format"),
            pcm,
        })
    }

    /// GET `/api/x/classifier-hub/activity`
    pub async fn classifier_activity(&self) -> Result<ClassifierActivity, ProtocolError> {
        self.get_json_with_pocket_header("/api/x/classifier-hub/activity")
            .await
    }
}

impl PocketClient {
    /// PUT `/api/x/ask-someone/questions/:source/:id`: change a draft question's title and words.
    pub async fn edit_ask_someone_question(
        &self,
        conv_id: ConversationId,
        qid: &str,
        title: &str,
        text: &str,
    ) -> Result<(), ProtocolError> {
        let encoded_qid = percent_encode_segment(qid);
        let _: Value = self
            .put_json(
                &format!("/api/x/ask-someone/questions/{conv_id}/{encoded_qid}"),
                &AskSomeoneEditBody { title, text },
            )
            .await?;
        Ok(())
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AskSomeoneEditBody<'a> {
    title: &'a str,
    text: &'a str,
}

/// Live PCM stream returned by [`PocketClient::pippen_voice_speak_stream`].
pub struct PippenSpeechStream {
    pub sample_rate: u32,
    pub channels: u16,
    pub sample_format: Option<String>,
    max_bytes: usize,
    read_bytes: usize,
    resp: reqwest::Response,
}

impl PippenSpeechStream {
    /// Reads the next raw PCM chunk from the server, or `Ok(None)` when synthesis ends.
    pub async fn next_chunk(&mut self) -> Result<Option<Vec<u8>>, ProtocolError> {
        let Some(chunk) = self.resp.chunk().await? else {
            return Ok(None);
        };
        if chunk.len() > self.max_bytes.saturating_sub(self.read_bytes) {
            return Err(ProtocolError::TooLarge {
                limit: self.max_bytes,
            });
        }
        self.read_bytes += chunk.len();
        Ok(Some(chunk.to_vec()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::test_support::{mock, mock_with};
    use serde_json::json;

    const MODEL_STATUS: &str = r#"{
        "state": "ready", "detail": "Set up (v1.2).", "model": "pocket-tts-18m-fp16", "sizeMb": 40,
        "version": "1.2", "latestVersion": "1.3", "updateAvailable": true
    }"#;

    #[tokio::test]
    async fn apply_updates_with_sends_allow_busy() {
        let (client, handle) = mock(r#"{ "restarting": true, "version": "0.37.0" }"#).await;
        let resp: UpdatesApplyResponse = client.apply_updates_with(true, true).await.unwrap();
        handle.await.unwrap().assert_call(
            "POST",
            "/api/x/updates/apply",
            Some(json!({ "confirmWarning": true, "allowBusy": true })),
        );
        assert!(resp.restarting);
        assert_eq!(resp.version, "0.37.0");
    }

    #[tokio::test]
    async fn cleanup_worktree_inventory_decodes_summary() {
        let (client, handle) = mock(
            r#"{ "inventory": {
                "scannedAt": 1765000000000.2, "rootPath": "/wt",
                "folders": [{ "name": "a", "path": "/wt/a", "kind": "orphan",
                              "ownership": { "status": "unknown" }, "lastActivitySource": "folder-mtime",
                              "gitState": "clean", "eligibleForRemoval": true, "bytes": 2048 }],
                "staleRegistrations": [], "branches": [], "repos": [],
                "summary": { "folderCount": 1, "eligibleCount": 1, "eligibleBytes": 2048 },
                "limits": { "maxEntries": 200, "timedOut": false },
                "errors": []
            } }"#,
        )
        .await;
        let inv = client.cleanup_worktree_inventory().await.unwrap();
        handle.await.unwrap().assert_call(
            "POST",
            "/api/x/session-cleanup/worktree-inventory",
            Some(json!({})),
        );
        assert_eq!(inv.scanned_at, 1_765_000_000_000);
        assert_eq!(inv.folders[0].kind, "orphan");
        assert!(inv.folders[0].eligible_for_removal);
        assert_eq!(inv.summary.eligible_bytes, 2048);
        assert_eq!(inv.limits.max_entries, 200);
    }

    #[tokio::test]
    async fn cleanup_auto_status_gets_auto_cleanup() {
        let (client, handle) = mock(
            r#"{ "autoCleanup": { "config": { "enabled": true, "idleDays": 30 }, "running": false,
                 "lastOutcome": null, "minIdleDays": 7, "maxIdleDays": 365,
                 "maxRemovalsPerSweep": 20, "maxEvaluationsPerRun": 200 } }"#,
        )
        .await;
        let status = client.cleanup_auto_status().await.unwrap();
        handle
            .await
            .unwrap()
            .assert_call("GET", "/api/x/session-cleanup/auto-cleanup", None);
        assert!(status.config.enabled);
        assert_eq!(status.config.idle_days, 30);
        assert_eq!(status.min_idle_days, 7);
        assert!(status.last_outcome.is_none());
    }

    #[tokio::test]
    async fn cleanup_auto_preview_sends_idle_days() {
        let (client, handle) = mock(
            r#"{ "preview": { "idleDays": 14,
                 "eligible": [{ "sessionId": 5, "title": "Old", "branch": "pi/old", "path": "/wt/old",
                                "updatedAt": 1700000000000, "bytes": 100 }],
                 "skipped": [{ "sessionId": 6, "title": "Busy", "reason": "changes" }],
                 "skippedTotal": 1, "estimatedBytes": 100, "bytesTruncated": false,
                 "maxRemovalsPerSweep": 20, "evaluatedCount": 2, "totalCandidates": 2,
                 "truncated": false, "timedOut": false } }"#,
        )
        .await;
        let preview = client.cleanup_auto_preview(Some(14)).await.unwrap();
        handle.await.unwrap().assert_call(
            "POST",
            "/api/x/session-cleanup/auto-cleanup-preview",
            Some(json!({ "idleDays": 14 })),
        );
        assert_eq!(preview.eligible[0].session_id, 5);
        assert_eq!(preview.skipped[0].reason, "changes");
        assert_eq!(preview.estimated_bytes, 100);
    }

    #[tokio::test]
    async fn cleanup_auto_config_sends_only_given_parts() {
        let (client, handle) = mock(
            r#"{ "autoCleanup": { "config": { "enabled": false, "idleDays": 30 }, "running": false } }"#,
        )
        .await;
        let status = client.cleanup_auto_config(Some(false), None).await.unwrap();
        handle.await.unwrap().assert_call(
            "POST",
            "/api/x/session-cleanup/auto-cleanup-config",
            Some(json!({ "enabled": false })),
        );
        assert!(!status.config.enabled);
    }

    #[tokio::test]
    async fn cleanup_schedule_purge_sends_compact() {
        let (client, handle) = mock(
            r#"{ "scheduled": { "sessions": 3, "compact": true, "requestedAt": 1765000000000 } }"#,
        )
        .await;
        let scheduled = client.cleanup_schedule_purge(true).await.unwrap();
        handle.await.unwrap().assert_call(
            "POST",
            "/api/x/session-cleanup/schedule-purge",
            Some(json!({ "compact": true })),
        );
        assert_eq!(scheduled.sessions, 3);
        assert!(scheduled.compact);
        assert_eq!(scheduled.requested_at, 1_765_000_000_000);
    }

    #[tokio::test]
    async fn cleanup_cancel_purge_returns_cancelled() {
        let (client, handle) = mock(r#"{ "cancelled": true }"#).await;
        assert!(client.cleanup_cancel_purge().await.unwrap());
        handle.await.unwrap().assert_call(
            "POST",
            "/api/x/session-cleanup/cancel-purge",
            Some(json!({})),
        );
    }

    #[tokio::test]
    async fn get_agy_models_sends_refresh() {
        let (client, handle) = mock(
            r#"{ "binary": "/usr/bin/agy", "fetchedAt": 1765000000000.7, "backgroundEnabled": true,
                 "models": [{ "id": "gemini-4", "label": "Gemini 4", "family": "gemini", "variant": "high",
                              "orchestrator": true, "bakedEffort": false }] }"#,
        )
        .await;
        let resp = client.get_agy_models(true).await.unwrap();
        handle
            .await
            .unwrap()
            .assert_call("GET", "/api/x/antigravity/models?refresh=1", None);
        assert_eq!(resp.models[0].id, "gemini-4");
        assert!(resp.models[0].orchestrator);
        assert_eq!(resp.fetched_at, 1_765_000_000_001);
        assert!(resp.background_enabled);
    }

    #[tokio::test]
    async fn get_agy_agents_decodes_error() {
        let (client, handle) = mock(
            r#"{ "agents": [], "binary": "", "fetchedAt": 1765000000000, "backgroundEnabled": false,
                 "error": "agy is not installed" }"#,
        )
        .await;
        let resp = client.get_agy_agents(false).await.unwrap();
        handle
            .await
            .unwrap()
            .assert_call("GET", "/api/x/antigravity/agents", None);
        assert!(resp.agents.is_empty());
        assert_eq!(resp.error.as_deref(), Some("agy is not installed"));
    }

    #[tokio::test]
    async fn hush_status_decodes_tiers() {
        let (client, handle) = mock(
            r#"{ "state": "missing", "detail": "Set up downloads…", "model": "hush-base", "sizeMb": 80,
                 "latestVersion": "2.0", "tier": "base",
                 "tiers": [{ "id": "base", "label": "Base", "engine": "whisper", "sizeMb": 80, "ramMb": 300,
                             "installed": false }] }"#,
        )
        .await;
        let status = client.hush_status().await.unwrap();
        handle
            .await
            .unwrap()
            .assert_call("GET", "/api/x/hush/status", None);
        assert_eq!(status.model.state, "missing");
        assert_eq!(status.tier, "base");
        assert_eq!(status.tiers[0].ram_mb, 300);
    }

    #[tokio::test]
    async fn hush_setup_posts() {
        let (client, handle) =
            mock(r#"{ "state": "installing", "detail": "Downloading…", "tier": "base" }"#).await;
        let status = client.hush_setup().await.unwrap();
        handle
            .await
            .unwrap()
            .assert_call("POST", "/api/x/hush/setup", Some(json!({})));
        assert_eq!(status.model.state, "installing");
    }

    #[tokio::test]
    async fn hush_remove_deletes_setup() {
        let (client, handle) = mock(r#"{ "state": "missing", "tier": "base" }"#).await;
        let status = client.hush_remove().await.unwrap();
        handle
            .await
            .unwrap()
            .assert_call("DELETE", "/api/x/hush/setup", None);
        assert_eq!(status.model.state, "missing");
    }

    #[tokio::test]
    async fn hush_setup_reports_400_unavailable_detail() {
        let (client, handle) = mock_with(
            "400 Bad Request",
            "application/json",
            br#"{ "error": "Hush needs an ONNX runtime build for this platform." }"#.to_vec(),
        )
        .await;
        let err = client.hush_setup().await.unwrap_err();
        handle
            .await
            .unwrap()
            .assert_call("POST", "/api/x/hush/setup", Some(json!({})));
        assert!(
            matches!(
                &err,
                ProtocolError::Api { status: 400, message }
                    if message == "Hush needs an ONNX runtime build for this platform."
            ),
            "unexpected error: {err}"
        );
    }

    #[tokio::test]
    async fn hush_remove_reports_409_while_installing() {
        let (client, handle) = mock_with(
            "409 Conflict",
            "application/json",
            br#"{ "error": "Setup is under way." }"#.to_vec(),
        )
        .await;
        let err = client.hush_remove().await.unwrap_err();
        handle
            .await
            .unwrap()
            .assert_call("DELETE", "/api/x/hush/setup", None);
        assert!(
            matches!(
                &err,
                ProtocolError::Api { status: 409, message } if message == "Setup is under way."
            ),
            "unexpected error: {err}"
        );
    }

    #[tokio::test]
    async fn hush_set_tier_puts_tier_setting() {
        let (client, handle) = mock(
            r#"{ "fields": [{ "name": "tier", "label": "Model", "type": "choice" }],
                 "values": { "tier": "accurate" }, "set": ["tier"] }"#,
        )
        .await;
        let schema = client.hush_set_tier("accurate").await.unwrap();
        handle.await.unwrap().assert_call(
            "PUT",
            "/api/extension-settings/hush",
            Some(json!({ "tier": "accurate" })),
        );
        assert_eq!(schema.values.get("tier"), Some(&json!("accurate")));
    }

    #[tokio::test]
    async fn hush_listen_sends_stream_pcm_and_end() {
        let (client, handle) =
            mock(r#"{ "stream": "s1", "final": ["hello"], "partial": "wor" }"#).await;
        let resp = client.hush_listen(Some("s1"), "AAAA", true).await.unwrap();
        handle.await.unwrap().assert_call(
            "POST",
            "/api/x/hush/listen",
            Some(json!({ "stream": "s1", "pcm": "AAAA", "end": true })),
        );
        assert_eq!(resp.stream, "s1");
        assert_eq!(resp.final_text, vec!["hello".to_string()]);
        assert_eq!(resp.partial, "wor");
    }

    #[tokio::test]
    async fn pippen_voice_status_decodes() {
        let (client, handle) = mock(MODEL_STATUS).await;
        let status = client.pippen_voice_status().await.unwrap();
        handle
            .await
            .unwrap()
            .assert_call("GET", "/api/x/pippen-voice/status", None);
        assert_eq!(status.version.as_deref(), Some("1.2"));
        assert!(status.update_available);
        assert_eq!(status.size_mb, 40);
    }

    #[tokio::test]
    async fn pippen_voice_setup_posts() {
        let (client, handle) = mock(MODEL_STATUS).await;
        let status = client.pippen_voice_setup().await.unwrap();
        handle
            .await
            .unwrap()
            .assert_call("POST", "/api/x/pippen-voice/setup", Some(json!({})));
        assert_eq!(status.state, "ready");
    }

    #[tokio::test]
    async fn pippen_voice_remove_deletes_setup() {
        let (client, handle) = mock(r#"{ "state": "missing", "detail": "" }"#).await;
        let status = client.pippen_voice_remove().await.unwrap();
        handle
            .await
            .unwrap()
            .assert_call("DELETE", "/api/x/pippen-voice/setup", None);
        assert_eq!(status.state, "missing");
    }

    #[tokio::test]
    async fn pippen_voice_prepare_decodes_sample_rate() {
        let (client, handle) = mock(r#"{ "ready": true, "sampleRate": 24000 }"#).await;
        let resp = client.pippen_voice_prepare().await.unwrap();
        handle
            .await
            .unwrap()
            .assert_call("POST", "/api/x/pippen-voice/prepare", Some(json!({})));
        assert!(resp.ready);
        assert_eq!(resp.sample_rate, 24000);
    }

    #[tokio::test]
    async fn pippen_voice_speak_returns_pcm_bytes() {
        let (client, handle) =
            mock_with("200 OK", "application/octet-stream", vec![1, 0, 2, 0]).await;
        let speech = client.pippen_voice_speak("Hello.", true).await.unwrap();
        handle.await.unwrap().assert_call(
            "POST",
            "/api/x/pippen-voice/speak",
            Some(json!({ "text": "Hello.", "queue": true })),
        );
        assert_eq!(speech.pcm, vec![1, 0, 2, 0]);
        assert_eq!(speech.sample_rate, None);
    }

    #[tokio::test]
    async fn pippen_voice_speak_stream_yields_chunks_and_defaults() {
        let (client, handle) =
            mock_with("200 OK", "application/octet-stream", vec![3, 0, 4, 0, 5, 0]).await;
        let mut stream = client
            .pippen_voice_speak_stream("Hello there.", false)
            .await
            .unwrap();
        assert_eq!(stream.sample_rate, 24_000);
        assert_eq!(stream.channels, 1);
        let mut all = Vec::new();
        while let Some(chunk) = stream.next_chunk().await.unwrap() {
            all.extend_from_slice(&chunk);
        }
        handle.await.unwrap().assert_call(
            "POST",
            "/api/x/pippen-voice/speak",
            Some(json!({ "text": "Hello there." })),
        );
        assert_eq!(all, vec![3, 0, 4, 0, 5, 0]);

        let (client, handle) =
            mock_with("200 OK", "application/octet-stream", vec![7, 0]).await;
        let mut queued = client
            .pippen_voice_speak_stream("Next part.", true)
            .await
            .unwrap();
        let mut all_q = Vec::new();
        while let Some(chunk) = queued.next_chunk().await.unwrap() {
            all_q.extend_from_slice(&chunk);
        }
        handle.await.unwrap().assert_call(
            "POST",
            "/api/x/pippen-voice/speak",
            Some(json!({ "text": "Next part.", "queue": true })),
        );
        assert_eq!(all_q, vec![7, 0]);
    }

    #[tokio::test]
    async fn ask_someone_edit_draft() {
        let (client, server) = mock("{}").await;
        client
            .edit_ask_someone_question(4, "q 1", "Budget", "Is 5k fine?")
            .await
            .unwrap();
        server.await.unwrap().assert_call(
            "PUT",
            "/api/x/ask-someone/questions/4/q%201",
            Some(json!({"title": "Budget", "text": "Is 5k fine?"})),
        );
    }

    #[tokio::test]
    async fn classifier_activity_decodes_totals_and_recent() {
        let (client, handle) = mock(
            r#"{ "startedAt": 1765000000000, "classifierModel": null,
                 "totals": [{ "source": "relay-inbound", "answered": 4, "failed": 1, "timedOut": 2 }],
                 "recent": [{ "source": "relay-inbound", "at": 1765000000100, "elapsedMs": 812,
                              "status": "answered", "verdicts": ["question"] }] }"#,
        )
        .await;
        let activity = client.classifier_activity().await.unwrap();
        handle
            .await
            .unwrap()
            .assert_call("GET", "/api/x/classifier-hub/activity", None);
        assert_eq!(activity.totals[0].timed_out, 2);
        assert_eq!(activity.recent[0].elapsed_ms, 812);
        assert_eq!(activity.recent[0].verdicts, vec!["question".to_string()]);
        assert!(activity.classifier_model.is_none());
    }

    async fn spawn_raw_server(
        answer: Vec<u8>,
        delay: Duration,
    ) -> (String, tokio::task::JoinHandle<()>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else {
                    return;
                };
                let mut buf = Vec::new();
                let mut tmp = [0u8; 4096];
                while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
                    let n = stream.read(&mut tmp).await.unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    buf.extend_from_slice(&tmp[..n]);
                }
                if !delay.is_zero() {
                    tokio::time::sleep(delay).await;
                }
                let _ = stream.write_all(&answer).await;
                let _ = stream.shutdown().await;
            }
        });
        (format!("http://{addr}"), handle)
    }

    #[tokio::test]
    async fn t106_x237_oversized_pippen_pcm_is_refused() {
        let answer = b"HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: 70000000\r\nConnection: close\r\n\r\n\x01\x00\x02\x00".to_vec();
        let (base, server) = spawn_raw_server(answer, Duration::ZERO).await;
        let client = PocketClient::new(base, "tok").unwrap();

        let err = client
            .pippen_voice_speak("Hello.", false)
            .await
            .expect_err("70 MB PCM body must be refused");
        match &err {
            ProtocolError::TooLarge { limit } => assert_eq!(*limit, 64 * 1024 * 1024),
            other => panic!("expected TooLarge(64 MB), got {other:?}"),
        }
        assert!(err.to_string().contains("larger than 64 MB"), "got {err}");
        server.abort();
    }

    #[tokio::test]
    async fn t106_x248_apply_updates_limit_above_npm_timeout() {
        const SERVER_NPM_TIMEOUT: Duration = Duration::from_secs(20 * 60);
        assert!(
            UPDATE_APPLY_TIMEOUT > SERVER_NPM_TIMEOUT,
            "UPDATE_APPLY_TIMEOUT ({UPDATE_APPLY_TIMEOUT:?}) must exceed server NPM_TIMEOUT_MS (20 min)"
        );
        assert_eq!(UPDATE_APPLY_TIMEOUT, Duration::from_secs(25 * 60));

        let body = r#"{"restarting":true,"version":"0.37.0"}"#;
        let answer = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        )
        .into_bytes();
        let (base, server) = spawn_raw_server(answer, Duration::from_millis(250)).await;
        let client = PocketClient::new(base, "tok")
            .unwrap()
            .with_request_timeout(Duration::from_millis(50))
            .with_long_request_timeout(Duration::from_millis(50));

        // Other slow routes still use LONG_REQUEST_TIMEOUT and time out at 50 ms.
        let check_err = client
            .check_updates()
            .await
            .expect_err("check_updates must time out at long_request_timeout");
        assert!(
            matches!(check_err, ProtocolError::Http(ref err) if err.is_timeout()),
            "expected timeout on check_updates, got {check_err:?}"
        );

        // apply_updates and apply_updates_with use UPDATE_APPLY_TIMEOUT (25 min),
        // not LONG_REQUEST_TIMEOUT (10 min).
        client
            .apply_updates(false)
            .await
            .expect("apply_updates must not be cut off by long_request_timeout");
        let applied = client
            .apply_updates_with(false, true)
            .await
            .expect("apply_updates_with must not be cut off by long_request_timeout");
        assert!(applied.restarting);
        assert_eq!(applied.version, "0.37.0");

        // And the helper still enforces a finite timeout when the server stalls.
        let stall_err: ProtocolError = tokio::time::timeout(
            Duration::from_secs(20),
            client.post_json_with_timeout::<_, Value>(
                "/api/x/updates/apply",
                &EmptyBody {},
                Duration::from_millis(50),
            ),
        )
        .await
        .expect("post_json_with_timeout must enforce its timeout")
        .expect_err("stalled server must time out");
        assert!(
            matches!(stall_err, ProtocolError::Http(ref err) if err.is_timeout()),
            "expected timeout, got {stall_err:?}"
        );
        server.abort();
    }

    #[tokio::test]
    async fn hush_listen_carries_stream_id_in_order_and_ends() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let responses = vec![
            r#"{"stream":"stream-42","final":[],"partial":"hel"}"#,
            r#"{"stream":"stream-42","final":["hello"],"partial":"wor"}"#,
            r#"{"stream":"stream-42","final":["world"],"partial":""}"#,
        ];

        let server = tokio::spawn(async move {
            let mut seen = Vec::new();
            for body in responses {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut buf = Vec::new();
                let mut tmp = [0u8; 4096];
                let header_end = loop {
                    let n = stream.read(&mut tmp).await.unwrap();
                    assert!(n > 0);
                    buf.extend_from_slice(&tmp[..n]);
                    if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        break pos + 4;
                    }
                };
                let head = String::from_utf8_lossy(&buf[..header_end]).to_string();
                let content_len: usize = head
                    .lines()
                    .find_map(|line| {
                        let (k, v) = line.split_once(':')?;
                        k.eq_ignore_ascii_case("content-length")
                            .then(|| v.trim().parse().ok())
                            .flatten()
                    })
                    .unwrap_or(0);
                while buf.len() < header_end + content_len {
                    let n = stream.read(&mut tmp).await.unwrap();
                    if n == 0 {
                        break;
                    }
                    buf.extend_from_slice(&tmp[..n]);
                }
                let req_body: Value = serde_json::from_slice(&buf[header_end..]).unwrap();
                seen.push((head, req_body));
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                stream.write_all(resp.as_bytes()).await.unwrap();
                let _ = stream.shutdown().await;
            }
            seen
        });

        let client = PocketClient::new(format!("http://{addr}"), "tok").unwrap();

        let r1 = client.hush_listen(None, "AQAC", false).await.unwrap();
        assert_eq!(r1.stream, "stream-42");
        assert!(r1.final_text.is_empty());
        assert_eq!(r1.partial, "hel");

        let r2 = client
            .hush_listen(Some(&r1.stream), "AwAE", false)
            .await
            .unwrap();
        assert_eq!(r2.stream, "stream-42");
        assert_eq!(r2.final_text, vec!["hello"]);
        assert_eq!(r2.partial, "wor");

        let r3 = client
            .hush_listen(Some(&r2.stream), "", true)
            .await
            .unwrap();
        assert_eq!(r3.stream, "stream-42");
        assert_eq!(r3.final_text, vec!["world"]);
        assert_eq!(r3.partial, "");

        let seen = server.await.unwrap();
        assert_eq!(seen.len(), 3);
        for (head, _) in &seen {
            assert!(head.starts_with("POST /api/x/hush/listen HTTP/1.1\r\n"));
            assert!(head.to_ascii_lowercase().contains("x-pocket: 1\r\n"));
        }
        assert_eq!(seen[0].1, json!({ "pcm": "AQAC", "end": false }));
        assert_eq!(
            seen[1].1,
            json!({ "stream": "stream-42", "pcm": "AwAE", "end": false })
        );
        assert_eq!(
            seen[2].1,
            json!({ "stream": "stream-42", "pcm": "", "end": true })
        );
    }

    #[tokio::test]
    async fn hush_listen_propagates_400_409_429_503_messages() {
        let cases = [
            (
                "400 Bad Request",
                400u16,
                "pcm is base64 audio, 4 seconds at most.",
            ),
            (
                "409 Conflict",
                409u16,
                "Hush is not set up. The owner sets it up in Menu → Pocket Models.",
            ),
            (
                "429 Too Many Requests",
                429u16,
                "Send one piece of a dictation at a time.",
            ),
            (
                "503 Service Unavailable",
                503u16,
                "Too many people dictate at once. Try again in a moment.",
            ),
        ];

        for (http_status, expected_code, expected_msg) in cases {
            let body = json!({ "error": expected_msg }).to_string().into_bytes();
            let (client, handle) = mock_with(http_status, "application/json", body).await;
            let err = client
                .hush_listen(None, "AAAA", false)
                .await
                .expect_err("expected HTTP error");
            let _ = handle.await.unwrap();
            match err {
                ProtocolError::Api { status, message } => {
                    assert_eq!(status, expected_code);
                    assert_eq!(message, expected_msg);
                }
                other => panic!("expected ProtocolError::Api({expected_code}), got {other:?}"),
            }
        }
    }
}
