use super::*;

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
        self.post_json("/api/x/updates/check", &EmptyBody {}).await
    }

    /// POST `/api/x/updates/apply`
    pub async fn apply_updates(&self, confirm_warning: bool) -> Result<Value, ProtocolError> {
        self.post_json(
            "/api/x/updates/apply",
            &ApplyUpdatesBody { confirm_warning },
        )
        .await
    }

    /// POST `/api/x/session-cleanup/plan`
    pub async fn cleanup_plan(
        &self,
        ids: Option<&[ConversationId]>,
        older_than_days: Option<u32>,
    ) -> Result<CleanupPlanResponse, ProtocolError> {
        self.post_json(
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
        self.post_json("/api/x/session-cleanup/clean-up", &CleanupIdsBody { ids })
            .await
    }

    /// POST `/api/x/session-cleanup/remove`
    pub async fn cleanup_remove(
        &self,
        ids: &[ConversationId],
        async_mode: bool,
    ) -> Result<Value, ProtocolError> {
        self.post_json(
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
