use super::*;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CreateSessionBody<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    cwd: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    title: Option<&'a str>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    worktree: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct UpdateSessionBody<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    title: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    archived: Option<bool>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SwitchBody<'a> {
    connection: &'a str,
    c: Option<ConversationId>,
    seq: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PeeksBody<'a> {
    connection: &'a str,
    ids: &'a [ConversationId],
    /// The order number of the request: the server drops one below a number that it took (TR-05).
    seq: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DismissSubagentBody {
    at: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct HideSubagentBody {
    hidden: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    at: Option<u64>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct FolderFavoriteBody<'a> {
    path: &'a str,
    starred: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SeenItem {
    id: ConversationId,
    at: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SeenBody {
    items: Vec<SeenItem>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct VisibilityBody<'a> {
    tab: &'a str,
    visible: bool,
}

impl PocketClient {
    /// GET `/api/pocket/info` (no authentication required)
    pub async fn probe_info(&self) -> Result<PocketInfo, ProtocolError> {
        self.get_json_with_query("/api/pocket/info", &[], false)
            .await
    }

    /// GET `/api/sessions`
    pub async fn sessions(&self) -> Result<Vec<SessionListItem>, ProtocolError> {
        self.get_json("/api/sessions").await
    }

    /// POST `/api/sessions`
    pub async fn create_session(
        &self,
        cwd: Option<&str>,
        title: Option<&str>,
        worktree: bool,
    ) -> Result<ConversationId, ProtocolError> {
        let resp: IdResponse = self
            .post_json_long(
                "/api/sessions",
                &CreateSessionBody {
                    cwd,
                    title,
                    worktree,
                },
            )
            .await?;
        Ok(resp.id)
    }

    /// POST `/api/sessions/:id`
    pub async fn update_session(
        &self,
        id: ConversationId,
        title: Option<&str>,
        archived: Option<bool>,
    ) -> Result<(), ProtocolError> {
        let _: Value = self
            .post_json(
                &format!("/api/sessions/{id}"),
                &UpdateSessionBody { title, archived },
            )
            .await?;
        Ok(())
    }

    /// POST `/api/switch`
    pub async fn switch_conversation(
        &self,
        connection: &str,
        c: Option<ConversationId>,
        seq: u64,
    ) -> Result<(), ProtocolError> {
        let _: Value = self
            .post_json("/api/switch", &SwitchBody { connection, c, seq })
            .await?;
        Ok(())
    }

    /// POST `/api/peeks`: the sessions whose peeks `connection` wants; an empty list ends them.
    /// `seq` must grow with each request, so that the server drops a request that arrives late.
    pub async fn subscribe_peeks(
        &self,
        connection: &str,
        ids: &[ConversationId],
        seq: u64,
    ) -> Result<(), ProtocolError> {
        let _: Value = self
            .post_json(
                "/api/peeks",
                &PeeksBody {
                    connection,
                    ids,
                    seq,
                },
            )
            .await?;
        Ok(())
    }

    /// GET `/api/fs`
    pub async fn browse_fs(
        &self,
        path: Option<&str>,
        hidden: bool,
    ) -> Result<FsBrowseResponse, ProtocolError> {
        let mut query: Vec<(&str, &str)> = Vec::new();
        if let Some(p) = path {
            query.push(("path", p));
        }
        if hidden {
            query.push(("hidden", "1"));
        }
        self.get_json_with_query("/api/fs", &query, true).await
    }

    /// POST `/api/seen`
    pub async fn mark_seen(&self, items: &[(ConversationId, u64)]) -> Result<(), ProtocolError> {
        let body = SeenBody {
            items: items
                .iter()
                .map(|&(id, at)| SeenItem { id, at })
                .collect(),
        };
        let _: Value = self.post_json("/api/seen", &body).await?;
        Ok(())
    }

    /// POST `/api/visibility`
    pub async fn set_visibility(&self, tab: &str, visible: bool) -> Result<(), ProtocolError> {
        let _: Value = self
            .post_json("/api/visibility", &VisibilityBody { tab, visible })
            .await?;
        Ok(())
    }

    /// POST `/api/restart`
    pub async fn restart_server(&self) -> Result<(), ProtocolError> {
        let _: Value = self.post_json("/api/restart", &EmptyBody {}).await?;
        Ok(())
    }

    /// GET `/api/pi-sessions` (optionally `?q=...`)
    pub async fn get_pi_sessions(
        &self,
        q: Option<&str>,
    ) -> Result<PiCliSessionsResponse, ProtocolError> {
        let mut query: Vec<(&str, &str)> = Vec::new();
        if let Some(q_str) = q {
            query.push(("q", q_str));
        }
        self.get_json_with_query("/api/pi-sessions", &query, true)
            .await
    }

    /// POST `/api/pi-sessions/continue`
    pub async fn continue_pi_session(&self, path: &str) -> Result<ConversationId, ProtocolError> {
        let resp: IdResponse = self
            .post_json("/api/pi-sessions/continue", &PathBody { path })
            .await?;
        Ok(resp.id)
    }

    /// POST `/api/c/:id/dismiss`
    pub async fn dismiss_subagent(
        &self,
        conv_id: ConversationId,
        at: u64,
    ) -> Result<Value, ProtocolError> {
        self.post_json(&format!("/api/c/{conv_id}/dismiss"), &DismissSubagentBody { at })
            .await
    }

    /// POST `/api/c/:id/hidden`
    pub async fn set_subagent_hidden(
        &self,
        conv_id: ConversationId,
        hidden: bool,
        at: Option<u64>,
    ) -> Result<(), ProtocolError> {
        let _: Value = self
            .post_json(
                &format!("/api/c/{conv_id}/hidden"),
                &HideSubagentBody { hidden, at },
            )
            .await?;
        Ok(())
    }

    /// GET `/api/c/:id/worktree-preview` or `/api/worktree-preview?cwd=...`
    pub async fn get_worktree_preview(
        &self,
        conv_id: Option<ConversationId>,
        cwd: Option<&str>,
    ) -> Result<WorktreePreview, ProtocolError> {
        if let Some(id) = conv_id {
            self.get_json(&format!("/api/c/{id}/worktree-preview")).await
        } else {
            let mut query: Vec<(&str, &str)> = Vec::new();
            if let Some(c) = cwd {
                query.push(("cwd", c));
            }
            self.get_json_with_query("/api/worktree-preview", &query, true)
                .await
        }
    }

    /// POST `/api/folder-favorites` (`{ path, starred }`)
    pub async fn set_folder_favorite(
        &self,
        path: &str,
        favorite: bool,
    ) -> Result<(), ProtocolError> {
        let _: Value = self
            .post_json(
                "/api/folder-favorites",
                &FolderFavoriteBody {
                    path,
                    starred: favorite,
                },
            )
            .await?;
        Ok(())
    }

    /// POST `/api/workspaces`: makes a workspace or changes one, and answers all of the person's.
    pub async fn save_workspace(
        &self,
        change: &WorkspaceChange,
    ) -> Result<PersonWorkspaces, ProtocolError> {
        #[derive(serde::Deserialize)]
        struct Saved {
            workspaces: PersonWorkspaces,
        }
        let saved: Saved = self.post_json("/api/workspaces", change).await?;
        Ok(saved.workspaces)
    }

    /// POST `/api/workspaces/delete` (`{ id }`): takes a name away; its sessions stay.
    pub async fn delete_workspace(&self, id: &str) -> Result<WorkspaceDeleted, ProtocolError> {
        self.post_json("/api/workspaces/delete", &serde_json::json!({ "id": id }))
            .await
    }

    /// POST `/api/workspaces/restore`: puts a deleted workspace back.
    pub async fn restore_workspace(&self, deleted: &DeletedWorkspace) -> Result<(), ProtocolError> {
        let _: Value = self.post_json("/api/workspaces/restore", deleted).await?;
        Ok(())
    }

    /// POST `/api/fs` (`{ path }`)
    pub async fn create_folder(&self, path: &str) -> Result<(), ProtocolError> {
        let _: Value = self.post_json("/api/fs", &PathBody { path }).await?;
        Ok(())
    }

    // ── area: protocol ──

    /// GET `/api/pi-sessions/preview?path=`: a Pi CLI session to look at before it is continued (owner only).
    pub async fn pi_session_preview(&self, path: &str) -> Result<PiSessionPreview, ProtocolError> {
        self.get_json_with_query("/api/pi-sessions/preview", &[("path", path)], true)
            .await
    }
}

#[cfg(test)]
mod tests {
    use crate::client::test_support::mock;

    #[tokio::test]
    async fn pi_session_preview_route_and_shape() {
        let (client, server) = mock(
            r#"{"path":"/h/.pi/s 1.jsonl","title":"Fix CI","cwd":"/w/app","cwdExists":true,"messages":12,"model":"anthropic/claude","modelHere":false,"last":[{"role":"user","text":"why?"},{"role":"assistant","text":"because"}],"pocket":{"id":31,"behind":true}}"#,
        )
        .await;
        let preview = client.pi_session_preview("/h/.pi/s 1.jsonl").await.unwrap();
        assert_eq!(preview.title, "Fix CI");
        assert!(preview.cwd_exists && !preview.model_here);
        assert_eq!(preview.last.len(), 2);
        assert_eq!(preview.pocket.as_ref().map(|p| (p.id, p.behind)), Some((31, true)));
        server.await.unwrap().assert_call(
            "GET",
            "/api/pi-sessions/preview?path=%2Fh%2F.pi%2Fs+1.jsonl",
            None,
        );
    }

    /// TR-05: the peeks body carries its order number.
    #[tokio::test]
    async fn t19_tr05_peeks_body_carries_seq() {
        let (client, server) = mock("{}").await;
        client.subscribe_peeks("conn-1", &[4, 9], 3).await.unwrap();
        server.await.unwrap().assert_call(
            "POST",
            "/api/peeks",
            Some(serde_json::json!({"connection": "conn-1", "ids": [4, 9], "seq": 3})),
        );
    }
}
