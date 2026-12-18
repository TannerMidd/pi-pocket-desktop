use super::*;

impl PocketClient {
    /// GET `/api/x/gondolin/status`
    pub async fn gondolin_status(&self) -> Result<GondolinStatus, ProtocolError> {
        self.get_json_with_pocket_header("/api/x/gondolin/status")
            .await
    }

    /// POST `/api/x/gondolin/setup`: starts the host setup, or answers the one that runs.
    pub async fn gondolin_setup(&self) -> Result<GondolinSetupState, ProtocolError> {
        self.post_json("/api/x/gondolin/setup", &EmptyBody {}).await
    }

    /// GET `/api/x/gondolin/sandboxes`
    pub async fn gondolin_sandboxes(&self) -> Result<Vec<GondolinSandbox>, ProtocolError> {
        let resp: GondolinSandboxesResponse = self
            .get_json_with_pocket_header("/api/x/gondolin/sandboxes")
            .await?;
        Ok(resp.sandboxes)
    }

    /// POST `/api/x/gondolin/sandboxes`: makes a sandbox and a session in it.
    pub async fn gondolin_create_sandbox(
        &self,
        request: &GondolinCreateSandbox,
    ) -> Result<GondolinCreateSandboxResponse, ProtocolError> {
        self.post_json_long("/api/x/gondolin/sandboxes", request).await
    }

    /// POST `/api/x/gondolin/sandboxes/:id/stop`: saves `/workspace` and stops the VM.
    pub async fn gondolin_stop_sandbox(
        &self,
        id: &str,
    ) -> Result<GondolinOkResponse, ProtocolError> {
        let encoded_id = percent_encode_segment(id);
        self.post_json_long(
            &format!("/api/x/gondolin/sandboxes/{encoded_id}/stop"),
            &EmptyBody {},
        )
        .await
    }

    /// POST `/api/x/gondolin/sandboxes/:id/reset`
    pub async fn gondolin_reset_sandbox(
        &self,
        id: &str,
    ) -> Result<GondolinOkResponse, ProtocolError> {
        let encoded_id = percent_encode_segment(id);
        self.post_json_long(
            &format!("/api/x/gondolin/sandboxes/{encoded_id}/reset"),
            &EmptyBody {},
        )
        .await
    }

    /// DELETE `/api/x/gondolin/sandboxes/:id`: removes the sandbox and archives its sessions.
    pub async fn gondolin_delete_sandbox(
        &self,
        id: &str,
    ) -> Result<GondolinOkResponse, ProtocolError> {
        let encoded_id = percent_encode_segment(id);
        self.delete_json_long(&format!("/api/x/gondolin/sandboxes/{encoded_id}"))
            .await
    }

    /// GET `/api/x/gondolin/sandboxes/:id/diff`
    pub async fn gondolin_sandbox_diff(&self, id: &str) -> Result<GondolinDiff, ProtocolError> {
        let encoded_id = percent_encode_segment(id);
        self.get_json_with_pocket_header_long(&format!("/api/x/gondolin/sandboxes/{encoded_id}/diff"))
            .await
    }

    /// POST `/api/x/gondolin/sandboxes/:id/apply`: applies the reviewed diff to a new local branch.
    pub async fn gondolin_apply_sandbox(
        &self,
        id: &str,
        request: &GondolinApplyRequest,
    ) -> Result<GondolinApplyResponse, ProtocolError> {
        let encoded_id = percent_encode_segment(id);
        self.post_json_long(
            &format!("/api/x/gondolin/sandboxes/{encoded_id}/apply"),
            request,
        )
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::test_support::mock;
    use serde_json::json;

    macro_rules! sandbox {
        () => {
            r#"{
        "id": "sb-a1b2c3", "cwd": "gondolin://sb-a1b2c3/workspace", "name": "demo",
        "createdAt": 1765000000000.4, "source": { "kind": "repo", "sourcePath": "/src/app" },
        "networkMode": "allowlist", "allowedHosts": ["github.com"], "state": "stopped", "hasSnapshot": true
            }"#
        };
    }

    #[tokio::test]
    async fn gondolin_status_decodes_check_settings_and_maps() {
        let (client, handle) = mock(
            r#"{
                "installed": true,
                "check": { "ok": true, "lines": [{ "name": "kvm", "ok": true, "detail": "ok" }],
                           "backend": "krun", "images": [{ "name": "default", "git": true }] },
                "settings": { "backend": "auto", "image": "default", "networkMode": "allowlist",
                              "allowedHosts": ["github.com"], "memoryMb": 1024, "cpus": 2, "diskMb": 4096,
                              "idleMinutes": 30 },
                "sandboxes": [],
                "sandboxByConversation": { "12": "sb-a1b2c3" },
                "conversationBySandbox": { "sb-a1b2c3": { "id": 12, "archived": false } },
                "cwdByConversation": { "3": "/src/app" },
                "folders": ["/src/app"],
                "setup": { "running": false }
            }"#,
        )
        .await;
        let status = client.gondolin_status().await.unwrap();
        handle
            .await
            .unwrap()
            .assert_call("GET", "/api/x/gondolin/status", None);
        assert!(status.check.ok);
        assert_eq!(status.check.backend.as_deref(), Some("krun"));
        assert_eq!(status.settings.memory_mb, 1024);
        assert_eq!(status.sandbox_by_conversation["12"], "sb-a1b2c3");
        assert_eq!(status.conversation_by_sandbox["sb-a1b2c3"].id, 12);
        assert!(!status.setup.running);
    }

    #[tokio::test]
    async fn gondolin_setup_posts_empty_body() {
        let (client, handle) = mock(r#"{ "running": true, "lines": ["Downloading"] }"#).await;
        let state = client.gondolin_setup().await.unwrap();
        handle
            .await
            .unwrap()
            .assert_call("POST", "/api/x/gondolin/setup", Some(json!({})));
        assert!(state.running);
        assert_eq!(state.lines, vec!["Downloading".to_string()]);
    }

    #[tokio::test]
    async fn gondolin_sandboxes_lists() {
        let (client, handle) = mock(concat!(r#"{ "sandboxes": ["#, sandbox!(), "] }")).await;
        let list = client.gondolin_sandboxes().await.unwrap();
        handle
            .await
            .unwrap()
            .assert_call("GET", "/api/x/gondolin/sandboxes", None);
        assert_eq!(list[0].created_at, 1_765_000_000_000);
        assert_eq!(list[0].source.source_path.as_deref(), Some("/src/app"));
    }

    #[tokio::test]
    async fn gondolin_create_sandbox_sends_source() {
        let (client, handle) = mock(concat!(
            r#"{ "sandbox": "#,
            sandbox!(),
            r#", "conversationId": 44 }"#
        ))
        .await;
        let request = GondolinCreateSandbox {
            title: Some("demo".into()),
            source: "repo".into(),
            source_path: Some("/src/app".into()),
            include_uncommitted: true,
            network_mode: Some("off".into()),
            ..GondolinCreateSandbox::default()
        };
        let resp = client.gondolin_create_sandbox(&request).await.unwrap();
        handle.await.unwrap().assert_call(
            "POST",
            "/api/x/gondolin/sandboxes",
            Some(json!({
                "title": "demo",
                "source": "repo",
                "sourcePath": "/src/app",
                "includeUncommitted": true,
                "networkMode": "off"
            })),
        );
        assert_eq!(resp.conversation_id, 44);
        assert_eq!(resp.sandbox.unwrap().id, "sb-a1b2c3");
    }

    #[tokio::test]
    async fn gondolin_stop_sandbox_posts() {
        let (client, handle) = mock(r#"{ "ok": true }"#).await;
        let resp = client.gondolin_stop_sandbox("sb-a1b2c3").await.unwrap();
        handle.await.unwrap().assert_call(
            "POST",
            "/api/x/gondolin/sandboxes/sb-a1b2c3/stop",
            Some(json!({})),
        );
        assert!(resp.ok);
    }

    #[tokio::test]
    async fn gondolin_reset_sandbox_posts() {
        let (client, handle) = mock(r#"{ "ok": true }"#).await;
        let resp = client.gondolin_reset_sandbox("sb-a1b2c3").await.unwrap();
        handle.await.unwrap().assert_call(
            "POST",
            "/api/x/gondolin/sandboxes/sb-a1b2c3/reset",
            Some(json!({})),
        );
        assert!(resp.ok);
    }

    #[tokio::test]
    async fn gondolin_delete_sandbox_decodes_archived_sessions() {
        let (client, handle) = mock(r#"{ "ok": true, "archivedSessions": [12, 13] }"#).await;
        let resp = client.gondolin_delete_sandbox("sb-a1b2c3").await.unwrap();
        handle
            .await
            .unwrap()
            .assert_call("DELETE", "/api/x/gondolin/sandboxes/sb-a1b2c3", None);
        assert_eq!(resp.archived_sessions, vec![12, 13]);
    }

    #[tokio::test]
    async fn gondolin_sandbox_diff_decodes_patch() {
        let (client, handle) = mock(
            r#"{
                "ok": true, "patch": "diff --git a/x b/x", "patchHash": "ab12",
                "files": [{ "path": "x", "added": 2, "removed": 1, "status": "modified" }],
                "blocked": [], "riskyFiles": [{ "path": "package.json", "reason": "scripts" }],
                "totalAdded": 2, "totalRemoved": 1, "sourceRepo": "/src/app"
            }"#,
        )
        .await;
        let diff = client.gondolin_sandbox_diff("sb-a1b2c3").await.unwrap();
        handle
            .await
            .unwrap()
            .assert_call("GET", "/api/x/gondolin/sandboxes/sb-a1b2c3/diff", None);
        assert_eq!(diff.patch_hash, "ab12");
        assert_eq!(diff.files[0].status, "modified");
        assert_eq!(diff.risky_files[0].path, "package.json");
        assert_eq!(diff.source_repo.as_deref(), Some("/src/app"));
    }

    #[tokio::test]
    async fn gondolin_apply_sandbox_sends_patch_hash() {
        let (client, handle) =
            mock(r#"{ "branch": "sandbox/sb-a1b2c3", "commit": "abc123", "filesChanged": 1 }"#)
                .await;
        let request = GondolinApplyRequest {
            repo_path: Some("/src/app".into()),
            branch_name: Some("sandbox/sb-a1b2c3".into()),
            commit_message: None,
            patch_hash: "ab12".into(),
        };
        let resp = client
            .gondolin_apply_sandbox("sb-a1b2c3", &request)
            .await
            .unwrap();
        handle.await.unwrap().assert_call(
            "POST",
            "/api/x/gondolin/sandboxes/sb-a1b2c3/apply",
            Some(json!({
                "repoPath": "/src/app",
                "branchName": "sandbox/sb-a1b2c3",
                "patchHash": "ab12"
            })),
        );
        assert_eq!(resp.files_changed, 1);
        assert_eq!(resp.commit, "abc123");
    }
}
