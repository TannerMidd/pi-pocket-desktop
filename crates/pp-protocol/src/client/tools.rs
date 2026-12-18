use super::*;

/// The largest browser frame JPEG read into memory (X-237).
pub const MAX_BROWSER_FRAME_BYTES: usize = 16 * 1024 * 1024;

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
        let jpeg = read_body_capped(resp, MAX_BROWSER_FRAME_BYTES).await?;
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

    // ── area: protocol ──

    /// GET `/api/c/:id/background/jobs`: job status and recent adverse outcomes of the session and of the
    /// workers it leads. `after` is the `next` cursor of the page before.
    pub async fn get_background_jobs(
        &self,
        id: ConversationId,
        after: Option<&str>,
    ) -> Result<JobSupervision, ProtocolError> {
        let query: Vec<(&str, &str)> = after.map(|a| ("after", a)).into_iter().collect();
        self.get_json_with_query(&format!("/api/c/{id}/background/jobs"), &query, true)
            .await
    }

    /// POST `/api/c/:id/memory/:lessonId` with `{ text }`: change a lesson's text.
    pub async fn edit_memory(
        &self,
        id: ConversationId,
        lesson_id: &str,
        text: &str,
    ) -> Result<MemoryLesson, ProtocolError> {
        let encoded_lesson = percent_encode_segment(lesson_id);
        self.post_json(
            &format!("/api/c/{id}/memory/{encoded_lesson}"),
            &MemoryTextBody { text },
        )
        .await
    }

    /// POST `/api/c/:id/schedules`: a schedule in words or as data, with the person's time zone.
    pub async fn add_schedule(
        &self,
        id: ConversationId,
        schedule: &NewSchedule,
    ) -> Result<ScheduleItem, ProtocolError> {
        self.post_json(&format!("/api/c/{id}/schedules"), schedule)
            .await
    }

    /// PUT `/api/c/:id/schedules/:scheduleId`: change a schedule's text and time.
    pub async fn update_schedule(
        &self,
        id: ConversationId,
        schedule_id: &str,
        change: &ScheduleChange,
    ) -> Result<ScheduleItem, ProtocolError> {
        let encoded_schedule = percent_encode_segment(schedule_id);
        self.put_json(&format!("/api/c/{id}/schedules/{encoded_schedule}"), change)
            .await
    }

    /// POST `/api/hooks`: a webhook to a session or to PiP, signed or with the secret in its address.
    pub async fn create_hook_with(&self, hook: &NewHook) -> Result<HookView, ProtocolError> {
        self.post_json("/api/hooks", hook).await
    }

    /// POST `/api/hooks/:hookId` with `{ instructions }`.
    pub async fn update_hook_instructions(
        &self,
        hook_id: &str,
        instructions: &str,
    ) -> Result<HookView, ProtocolError> {
        let encoded_hook = percent_encode_segment(hook_id);
        self.post_json(
            &format!("/api/hooks/{encoded_hook}"),
            &InstructionsBody { instructions },
        )
        .await
    }

    /// POST `/api/hooks/:hookId/rotate`: a new secret, for a hook whose address or secret got out.
    pub async fn rotate_hook_secret(&self, hook_id: &str) -> Result<HookView, ProtocolError> {
        let encoded_hook = percent_encode_segment(hook_id);
        self.post_json(&format!("/api/hooks/{encoded_hook}/rotate"), &EmptyBody {})
            .await
    }

    /// POST `/api/repo-watches/:watchId/anyone` with `{ anyone }`: issues and PRs from anyone reach Pi, or
    /// only those of the repository's people.
    pub async fn set_repo_watch_anyone(
        &self,
        watch_id: &str,
        anyone: bool,
    ) -> Result<(), ProtocolError> {
        let encoded_watch = percent_encode_segment(watch_id);
        let _: Value = self
            .post_json(
                &format!("/api/repo-watches/{encoded_watch}/anyone"),
                &AnyoneBody { anyone },
            )
            .await?;
        Ok(())
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct MemoryTextBody<'a> {
    text: &'a str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct InstructionsBody<'a> {
    instructions: &'a str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AnyoneBody {
    anyone: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::test_support::mock;
    use serde_json::json;

    const SCHEDULE: &str = r#"{"id":"s1","version":"3","text":"check the deploy","next":1800000000000,"repeat":"every day at 09:00","every":{"at":"09:00"},"zone":"Europe/Berlin","runs":0,"createdAt":1700000000000}"#;
    const HOOK: &str = r#"{"id":"h1","name":"CI","instructions":"look","target":4,"signed":true,"anyone":false,"by":"u1","createdAt":1700000000000,"count":0,"path":"/hooks/h1","secret":"whsec"}"#;

    #[tokio::test]
    async fn background_jobs_with_and_without_cursor() {
        let (client, server) = mock(
            r#"{"current":[{"worker":"self","jobId":"j1","attemptId":"000201","attempt":2,"startedAt":1700000000000.5,"status":"running","processFreshness":"fresh","processAlive":true,"outputBytes":120}],"failures":[{"worker":"session-1","jobId":"j0","attemptId":"000100","attempt":1,"startedAt":1,"endedAt":2,"status":"exited","outcome":"lost","processFreshness":"unknown"}],"truncated":true,"next":"session-00000000-0000-0000-0000-000000000001"}"#,
        )
        .await;
        let jobs = client.get_background_jobs(3, None).await.unwrap();
        assert_eq!(jobs.current[0].attempt, 2);
        assert_eq!(jobs.current[0].process_alive, Some(true));
        assert_eq!(jobs.failures[0].outcome.as_deref(), Some("lost"));
        assert!(jobs.truncated);
        server
            .await
            .unwrap()
            .assert_call("GET", "/api/c/3/background/jobs", None);

        let (client, server) = mock(r#"{"current":[],"failures":[],"truncated":false}"#).await;
        client
            .get_background_jobs(3, Some("session-00000000-0000-0000-0000-000000000001"))
            .await
            .unwrap();
        server.await.unwrap().assert_call(
            "GET",
            "/api/c/3/background/jobs?after=session-00000000-0000-0000-0000-000000000001",
            None,
        );
    }

    #[tokio::test]
    async fn memory_edit_sends_text() {
        let (client, server) =
            mock(r#"{"id":"l 1","text":"Use cargo nextest","scope":"project"}"#).await;
        let lesson = client.edit_memory(3, "l 1", "Use cargo nextest").await.unwrap();
        assert_eq!(lesson.text, "Use cargo nextest");
        server.await.unwrap().assert_call(
            "POST",
            "/api/c/3/memory/l%201",
            Some(json!({"text": "Use cargo nextest"})),
        );
    }

    #[tokio::test]
    async fn schedule_add_in_words_and_as_data_and_update() {
        let (client, server) = mock(SCHEDULE).await;
        let words = NewSchedule {
            when: Some("in 2h check the deploy".into()),
            zone: Some("Europe/Berlin".into()),
            ..NewSchedule::default()
        };
        let made = client.add_schedule(3, &words).await.unwrap();
        assert_eq!(made.version.as_deref(), Some("3"));
        server.await.unwrap().assert_call(
            "POST",
            "/api/c/3/schedules",
            Some(json!({"when": "in 2h check the deploy", "zone": "Europe/Berlin"})),
        );

        let (client, server) = mock(SCHEDULE).await;
        let data = NewSchedule {
            text: Some("check the deploy".into()),
            every: Some(ScheduleRepeat::Every {
                minutes: 30,
                window: Some(RepeatWindow {
                    from: "09:00".into(),
                    to: "17:00".into(),
                    days: Some(vec![1, 2, 3, 4, 5]),
                }),
            }),
            zone: Some("UTC".into()),
            compact_before: Some(true),
            ..NewSchedule::default()
        };
        client.add_schedule(3, &data).await.unwrap();
        server.await.unwrap().assert_call(
            "POST",
            "/api/c/3/schedules",
            Some(json!({
                "text": "check the deploy",
                "every": {"minutes": 30, "window": {"from": "09:00", "to": "17:00", "days": [1, 2, 3, 4, 5]}},
                "zone": "UTC",
                "compactBefore": true
            })),
        );

        let (client, server) = mock(SCHEDULE).await;
        let change = ScheduleChange {
            text: "check the deploy".into(),
            next: Some(1_800_000_000_000),
            every: Some(ScheduleRepeat::At {
                at: "09:00".into(),
                days: None,
            }),
            version: Some("3".into()),
            ..ScheduleChange::default()
        };
        client.update_schedule(3, "s1", &change).await.unwrap();
        server.await.unwrap().assert_call(
            "PUT",
            "/api/c/3/schedules/s1",
            Some(json!({
                "text": "check the deploy",
                "next": 1_800_000_000_000_u64,
                "every": {"at": "09:00"},
                "version": "3"
            })),
        );

        let repeat: ScheduleRepeat = serde_json::from_value(json!({"at": "07:30", "days": [0, 6]})).unwrap();
        assert_eq!(
            repeat,
            ScheduleRepeat::At {
                at: "07:30".into(),
                days: Some(vec![0, 6])
            }
        );
    }

    #[tokio::test]
    async fn hook_create_edit_rotate_and_watch_anyone() {
        let (client, server) = mock(HOOK).await;
        let hook = NewHook {
            target: HookTarget::Pip,
            name: "CI".into(),
            instructions: "look".into(),
            signed: true,
            anyone: false,
        };
        let made = client.create_hook_with(&hook).await.unwrap();
        assert!(made.signed);
        assert_eq!(made.secret.as_deref(), Some("whsec"));
        server.await.unwrap().assert_call(
            "POST",
            "/api/hooks",
            Some(json!({"target": "pip", "name": "CI", "instructions": "look", "signed": true})),
        );

        let (client, server) = mock(HOOK).await;
        let to_session = NewHook {
            target: HookTarget::Session(4),
            anyone: true,
            ..hook.clone()
        };
        client.create_hook_with(&to_session).await.unwrap();
        server.await.unwrap().assert_call(
            "POST",
            "/api/hooks",
            Some(json!({"target": 4, "name": "CI", "instructions": "look", "signed": true, "anyone": true})),
        );

        let (client, server) = mock(HOOK).await;
        client.update_hook_instructions("h1", "look again").await.unwrap();
        server.await.unwrap().assert_call(
            "POST",
            "/api/hooks/h1",
            Some(json!({"instructions": "look again"})),
        );

        let (client, server) = mock(HOOK).await;
        client.rotate_hook_secret("h1").await.unwrap();
        server
            .await
            .unwrap()
            .assert_call("POST", "/api/hooks/h1/rotate", Some(json!({})));

        let (client, server) = mock(r#"{"ok":true}"#).await;
        client.set_repo_watch_anyone("w1", true).await.unwrap();
        server.await.unwrap().assert_call(
            "POST",
            "/api/repo-watches/w1/anyone",
            Some(json!({"anyone": true})),
        );
    }

    #[tokio::test]
    async fn t106_x237_oversized_browser_frame_is_refused() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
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
            let resp = b"HTTP/1.1 200 OK\r\nContent-Type: image/jpeg\r\nx-seq: 1\r\nx-width: 1280\r\nx-height: 720\r\nContent-Length: 20000000\r\nConnection: close\r\n\r\n\xff\xd8\xff";
            let _ = stream.write_all(resp).await;
            let _ = stream.shutdown().await;
        });

        let client = PocketClient::new(format!("http://{addr}"), "tok").unwrap();
        let err = client
            .fetch_browser_frame(5, 0)
            .await
            .expect_err("20 MB browser frame must be refused");
        match &err {
            ProtocolError::TooLarge { limit } => assert_eq!(*limit, 16 * 1024 * 1024),
            other => panic!("expected TooLarge(16 MB), got {other:?}"),
        }
        assert!(err.to_string().contains("larger than 16 MB"), "got {err}");
        let _ = server.await;
    }
}
