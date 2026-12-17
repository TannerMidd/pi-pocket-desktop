use super::*;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PipResponse {
    #[serde(default)]
    pip: Option<PipStatus>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ConnectionToggleBody<'a> {
    connection: &'a str,
    on: bool,
}

impl PocketClient {
    /// GET `/api/running/board`
    pub async fn get_running_board(&self) -> Result<RunningBoard, ProtocolError> {
        self.get_json("/api/running/board").await
    }

    /// GET `/api/subagents`
    pub async fn get_subagents_board(&self) -> Result<Vec<SubagentBoardEntry>, ProtocolError> {
        self.get_json("/api/subagents").await
    }

    /// POST `/api/subagents`
    pub async fn subscribe_subagents(
        &self,
        connection: &str,
        on: bool,
    ) -> Result<(), ProtocolError> {
        let _: Value = self
            .post_json("/api/subagents", &ConnectionToggleBody { connection, on })
            .await?;
        Ok(())
    }

    /// POST `/api/pip`
    pub async fn toggle_pip(
        &self,
        connection: &str,
        on: bool,
    ) -> Result<Option<PipStatus>, ProtocolError> {
        let resp: PipResponse = self
            .post_json("/api/pip", &ConnectionToggleBody { connection, on })
            .await?;
        Ok(resp.pip)
    }
}
