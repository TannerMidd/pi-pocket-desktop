use super::*;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct BrowserInputBody<'a> {
    events: &'a [Value],
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct BrowserConsoleResponse {
    #[serde(default)]
    entries: Vec<BrowserConsoleEntry>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct BrowserServersResponse {
    #[serde(default)]
    servers: Vec<BrowserServerItem>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AddMemoryBody<'a> {
    text: &'a str,
    scope: &'a str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ApproveMemoryBody<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    text: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    forget: Option<bool>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CreateScheduleBody<'a> {
    when: &'a str,
    compact_before: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PauseScheduleBody {
    paused: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CreateHookBody<'a> {
    target: ConversationId,
    name: &'a str,
    instructions: &'a str,
}

impl PocketClient {
    /// GET `/api/c/:id/memory` (optionally `?pending=all`)
    pub async fn get_memory(
        &self,
        id: ConversationId,
        pending_all: bool,
    ) -> Result<MemoryView, ProtocolError> {
        let query: &[(&str, &str)] = if pending_all {
            &[("pending", "all")]
        } else {
            &[]
        };
        self.get_json_with_query(&format!("/api/c/{id}/memory"), query, true)
            .await
    }

    /// POST `/api/c/:id/memory`
    pub async fn add_memory(
        &self,
        id: ConversationId,
        text: &str,
        scope: &str,
    ) -> Result<Value, ProtocolError> {
        self.post_json(
            &format!("/api/c/{id}/memory"),
            &AddMemoryBody { text, scope },
        )
        .await
    }

    /// POST `/api/c/:id/memory/:lessonId/approve` (optionally `?pending=all`)
    pub async fn approve_memory(
        &self,
        id: ConversationId,
        lesson_id: &str,
        text: Option<&str>,
        forget: Option<bool>,
        pending_all: bool,
    ) -> Result<Value, ProtocolError> {
        let encoded_lesson = percent_encode_segment(lesson_id);
        let query: &[(&str, &str)] = if pending_all {
            &[("pending", "all")]
        } else {
            &[]
        };
        self.post_json_with_query(
            &format!("/api/c/{id}/memory/{encoded_lesson}/approve"),
            query,
            &ApproveMemoryBody { text, forget },
        )
        .await
    }

    /// POST `/api/c/:id/memory/:lessonId/discard` (optionally `?pending=all`)
    pub async fn discard_memory(
        &self,
        id: ConversationId,
        lesson_id: &str,
        pending_all: bool,
    ) -> Result<Value, ProtocolError> {
        let encoded_lesson = percent_encode_segment(lesson_id);
        let query: &[(&str, &str)] = if pending_all {
            &[("pending", "all")]
        } else {
            &[]
        };
        self.post_json_with_query(
            &format!("/api/c/{id}/memory/{encoded_lesson}/discard"),
            query,
            &EmptyBody {},
        )
        .await
    }

    /// POST `/api/c/:id/memory/:lessonId/remove`
    pub async fn remove_memory(
        &self,
        id: ConversationId,
        lesson_id: &str,
    ) -> Result<Value, ProtocolError> {
        let encoded_lesson = percent_encode_segment(lesson_id);
        self.post_json(
            &format!("/api/c/{id}/memory/{encoded_lesson}/remove"),
            &EmptyBody {},
        )
        .await
    }

    /// POST `/api/c/:id/schedules`
    pub async fn create_schedule(
        &self,
        id: ConversationId,
        when: &str,
        compact_before: bool,
    ) -> Result<ScheduleItem, ProtocolError> {
        self.post_json(
            &format!("/api/c/{id}/schedules"),
            &CreateScheduleBody {
                when,
                compact_before,
            },
        )
        .await
    }

    /// POST `/api/c/:id/schedules/:scheduleId/pause`
    pub async fn pause_schedule(
        &self,
        id: ConversationId,
        schedule_id: &str,
        paused: bool,
    ) -> Result<ScheduleItem, ProtocolError> {
        let encoded_schedule = percent_encode_segment(schedule_id);
        self.post_json(
            &format!("/api/c/{id}/schedules/{encoded_schedule}/pause"),
            &PauseScheduleBody { paused },
        )
        .await
    }

    /// POST `/api/c/:id/schedules/:scheduleId/cancel`
    pub async fn cancel_schedule(
        &self,
        id: ConversationId,
        schedule_id: &str,
    ) -> Result<(), ProtocolError> {
        let encoded_schedule = percent_encode_segment(schedule_id);
        let _: Value = self
            .post_json(
                &format!("/api/c/{id}/schedules/{encoded_schedule}/cancel"),
                &EmptyBody {},
            )
            .await?;
        Ok(())
    }

    /// GET `/api/c/:id/background`
    pub async fn get_background(
        &self,
        id: ConversationId,
    ) -> Result<BackgroundTasksResponse, ProtocolError> {
        self.get_json(&format!("/api/c/{id}/background")).await
    }

    /// GET `/api/c/:id/background/:attemptId/output?chars=...(&from=...)`
    ///
    /// Note: the Pi Pocket server resolves output by `task.id` (attempt ID string such as
    /// `"000202"`), whereas `/stop` resolves by durable `task.taskId` (`u64`).
    pub async fn get_background_output(
        &self,
        id: ConversationId,
        attempt_id: &str,
        from: Option<u64>,
        chars: Option<usize>,
    ) -> Result<BackgroundOutputResponse, ProtocolError> {
        let encoded_attempt = percent_encode_segment(attempt_id);
        let chars_str = chars.map(|c| c.to_string());
        let from_str = from.map(|f| f.to_string());
        let mut query: Vec<(&str, &str)> = Vec::new();
        if let Some(ref c) = chars_str {
            query.push(("chars", c.as_str()));
        }
        if let Some(ref f) = from_str {
            query.push(("from", f.as_str()));
        }
        self.get_json_with_query_and_pocket_header(
            &format!("/api/c/{id}/background/{encoded_attempt}/output"),
            &query,
        )
        .await
    }

    /// POST `/api/c/:id/background/:taskId/stop`
    pub async fn stop_background(
        &self,
        id: ConversationId,
        task_id: u64,
    ) -> Result<(), ProtocolError> {
        let _: Value = self
            .post_json(
                &format!("/api/c/{id}/background/{task_id}/stop"),
                &EmptyBody {},
            )
            .await?;
        Ok(())
    }

    /// GET `/api/artifacts`
    pub async fn get_artifacts(&self) -> Result<Vec<ArtifactOverviewEntry>, ProtocolError> {
        self.get_json("/api/artifacts").await
    }

    /// GET `/api/hooks`
    pub async fn get_hooks(&self) -> Result<HooksResponse, ProtocolError> {
        self.get_json("/api/hooks").await
    }

    /// POST `/api/hooks`
    pub async fn create_hook(
        &self,
        target: ConversationId,
        name: &str,
        instructions: &str,
    ) -> Result<HookView, ProtocolError> {
        self.post_json(
            "/api/hooks",
            &CreateHookBody {
                target,
                name,
                instructions,
            },
        )
        .await
    }

    /// POST `/api/hooks/:hookId/remove`
    pub async fn remove_hook(&self, hook_id: &str) -> Result<(), ProtocolError> {
        let encoded_hook = percent_encode_segment(hook_id);
        let _: Value = self
            .post_json(&format!("/api/hooks/{encoded_hook}/remove"), &EmptyBody {})
            .await?;
        Ok(())
    }

    /// POST `/api/repo-watches/:watchId/remove`
    pub async fn remove_repo_watch(&self, watch_id: &str) -> Result<(), ProtocolError> {
        let encoded_watch = percent_encode_segment(watch_id);
        let _: Value = self
            .post_json(
                &format!("/api/repo-watches/{encoded_watch}/remove"),
                &EmptyBody {},
            )
            .await?;
        Ok(())
    }

    /// GET `/api/c/:id/browser`
    pub async fn get_browser_state(
        &self,
        id: ConversationId,
    ) -> Result<BrowserState, ProtocolError> {
        self.get_json(&format!("/api/c/{id}/browser")).await
    }

    /// POST `/api/c/:id/browser/:action`
    pub async fn browser_action(
        &self,
        id: ConversationId,
        action: &str,
        body: Value,
    ) -> Result<BrowserState, ProtocolError> {
        let encoded_action = percent_encode_segment(action);
        self.post_json(&format!("/api/c/{id}/browser/{encoded_action}"), &body)
            .await
    }

    /// GET `/api/c/:id/browser/console`
    pub async fn get_browser_console(
        &self,
        id: ConversationId,
    ) -> Result<Vec<BrowserConsoleEntry>, ProtocolError> {
        let resp: BrowserConsoleResponse = self
            .get_json(&format!("/api/c/{id}/browser/console"))
            .await?;
        Ok(resp.entries)
    }

    /// GET `/api/c/:id/browser/servers`
    pub async fn get_browser_servers(
        &self,
        id: ConversationId,
    ) -> Result<Vec<BrowserServerItem>, ProtocolError> {
        let resp: BrowserServersResponse = self
            .get_json(&format!("/api/c/{id}/browser/servers"))
            .await?;
        Ok(resp.servers)
    }

    /// GET `/api/c/:id/browser/frame?after=...`
    pub async fn fetch_browser_frame(
        &self,
        conv_id: ConversationId,
        after_seq: u64,
    ) -> Result<BrowserFramePoll, ProtocolError> {
        let after_str = after_seq.to_string();
        let url = self.build_url(
            &format!("/api/c/{conv_id}/browser/frame"),
            &[("after", after_str.as_str())],
        )?;
        let resp = self
            .send_request(Method::GET, url, true, false, None)
            .await?;
        if resp.status().as_u16() == 204 {
            let closed = resp.headers().contains_key("x-closed");
            return Ok(BrowserFramePoll::NoChange { closed });
        }
        let parse_u64 = |name: &str| -> u64 {
            resp.headers()
                .get(name)
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(0)
        };
        let seq = parse_u64("x-seq");
        let width = parse_u64("x-width") as u32;
        let height = parse_u64("x-height") as u32;
        let jpeg = resp.bytes().await?.to_vec();
        Ok(BrowserFramePoll::Frame(BrowserFrameResult {
            seq,
            width,
            height,
            jpeg,
        }))
    }

    /// POST `/api/c/:id/browser/input`
    pub async fn send_browser_input(
        &self,
        conv_id: ConversationId,
        events: &[Value],
    ) -> Result<(), ProtocolError> {
        let _: Value = self
            .post_json(
                &format!("/api/c/{conv_id}/browser/input"),
                &BrowserInputBody { events },
            )
            .await?;
        Ok(())
    }
}
