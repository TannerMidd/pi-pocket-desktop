use super::*;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ClientBlock {
    Text {
        #[serde(default)]
        text: String,
    },
    Thinking {
        #[serde(default)]
        text: String,
        #[serde(default)]
        redacted: Option<bool>,
        #[serde(default)]
        partial: Option<bool>,
    },
    ToolCall {
        #[serde(default)]
        id: String,
        #[serde(default)]
        name: String,
        #[serde(default)]
        args: Value,
        #[serde(default)]
        clipped: Option<HashMap<String, u64>>,
        #[serde(default)]
        partial: Option<bool>,
    },
    #[serde(other)]
    Unknown,
}

/// Delta-capable block inside `live.generation.message` when `keep` is present.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum LiveBlockItem {
    Text {
        #[serde(default)]
        from: Option<usize>,
        #[serde(default)]
        text: String,
    },
    Thinking {
        #[serde(default)]
        from: Option<usize>,
        #[serde(default)]
        text: String,
        #[serde(default)]
        redacted: Option<bool>,
        #[serde(default)]
        partial: Option<bool>,
    },
    ToolCall {
        #[serde(default)]
        id: String,
        #[serde(default)]
        name: String,
        #[serde(default)]
        args: Value,
        #[serde(default)]
        clipped: Option<HashMap<String, u64>>,
        #[serde(default)]
        partial: Option<bool>,
    },
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveMessagePayload {
    #[serde(default)]
    pub keep: Option<usize>,
    #[serde(default)]
    pub blocks: Vec<LiveBlockItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RetryInfo {
    #[serde(default, deserialize_with = "de_u64_lenient")]
    pub at: u64,
    #[serde(default)]
    pub error: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveGeneration {
    #[serde(default)]
    pub attempt: u32,
    #[serde(default)]
    pub message: Option<LiveMessagePayload>,
    #[serde(default)]
    pub retry: Option<RetryInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientToolSlot {
    pub call_id: String,
    #[serde(default)]
    pub task_id: Option<u64>,
    pub name: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub output: Option<String>,
    #[serde(default)]
    pub details: Option<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveCompaction {
    #[serde(default)]
    pub reason: String,
    #[serde(default)]
    pub blocking: bool,
    #[serde(default)]
    pub attempt: u32,
    #[serde(default)]
    pub retry: Option<RetryInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct LiveLimit {
    #[serde(default)]
    pub provider: String,
    #[serde(default)]
    pub model_id: Option<String>,
    #[serde(default)]
    pub kind: String,
    #[serde(default, deserialize_with = "de_u64_lenient")]
    pub until: u64,
    /// The reset time the provider gave (milliseconds since epoch), when it gave one.
    #[serde(default, deserialize_with = "de_opt_u64_lenient")]
    pub reset_at: Option<u64>,
    #[serde(default)]
    pub reason: String,
    #[serde(default)]
    pub tries: u32,
    #[serde(default)]
    pub probing: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ClientLiveUpdate {
    #[serde(default)]
    pub busy: bool,
    #[serde(default)]
    pub generation: Option<LiveGeneration>,
    #[serde(default)]
    pub tools: Vec<ClientToolSlot>,
    #[serde(default)]
    pub compactions: Vec<LiveCompaction>,
    #[serde(default)]
    pub limit: Option<LiveLimit>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Attachment {
    pub path: String,
    pub name: String,
    pub mime: String,
    #[serde(default)]
    pub size: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ClientEntry {
    WidgetSend {
        id: u64,
        thing: String,
        name: String,
        version: u64,
        json: String,
        by: String,
        #[serde(rename = "byName")]
        by_name: String,
        #[serde(default, deserialize_with = "de_opt_u64_lenient")]
        at: Option<u64>,
    },
    User {
        id: u64,
        #[serde(default)]
        text: String,
        #[serde(default)]
        images: u32,
        #[serde(default)]
        from: Option<String>,
        #[serde(default)]
        files: Option<Vec<Value>>,
        #[serde(default, deserialize_with = "de_opt_u64_lenient")]
        at: Option<u64>,
        /// Set while a module presents this input as a folded line.
        #[serde(default)]
        presentation: Option<EntryPresentation>,
    },
    Assistant {
        id: u64,
        #[serde(default)]
        blocks: Vec<ClientBlock>,
        #[serde(default, rename = "stopReason")]
        stop_reason: Option<String>,
        #[serde(default)]
        error: Option<String>,
        #[serde(default)]
        model: Option<String>,
        #[serde(default)]
        provider: Option<String>,
        #[serde(default, deserialize_with = "de_opt_u64_lenient")]
        at: Option<u64>,
        #[serde(default)]
        partial: Option<bool>,
    },
    ToolResult {
        id: u64,
        #[serde(default, rename = "callId")]
        call_id: String,
        #[serde(default)]
        name: String,
        #[serde(default)]
        text: String,
        #[serde(default, rename = "isError")]
        is_error: bool,
        #[serde(default, deserialize_with = "de_opt_u64_lenient")]
        at: Option<u64>,
        #[serde(default)]
        details: Option<Value>,
        #[serde(default)]
        clipped: Option<Value>,
        #[serde(default)]
        images: Option<u32>,
        #[serde(default)]
        partial: Option<bool>,
    },
    Compaction {
        id: u64,
        #[serde(default)]
        summary: String,
    },
    Reset {
        id: u64,
        #[serde(default)]
        text: Option<String>,
    },
    Shell {
        id: u64,
        #[serde(default)]
        command: String,
        #[serde(default)]
        output: String,
        #[serde(default)]
        status: String,
        #[serde(default)]
        code: Option<i32>,
        /// Who ran it (user id).
        #[serde(default)]
        by: Option<String>,
        /// Who ran it (display name).
        #[serde(default)]
        name: Option<String>,
        /// Pi sees the command and its output (`!`); `false` for `!!`.
        #[serde(default)]
        context: Option<bool>,
        /// The task that ran it, for Stop while it runs.
        #[serde(default, rename = "taskId")]
        task_id: Option<u64>,
        /// The server sends the full output's length (a number) when the view clipped it; older servers a flag.
        #[serde(default, deserialize_with = "de_opt_flag_lenient")]
        truncated: Option<bool>,
    },
    Command {
        id: u64,
        #[serde(default)]
        command: String,
        #[serde(default)]
        output: String,
        #[serde(default)]
        status: String,
        #[serde(default)]
        by: Option<String>,
        #[serde(default)]
        name: Option<String>,
        #[serde(default, rename = "taskId")]
        task_id: Option<u64>,
        /// The server sends the full output's length (a number) when the view clipped it; older servers a flag.
        #[serde(default, deserialize_with = "de_opt_flag_lenient")]
        truncated: Option<bool>,
    },
    Note {
        id: u64,
        #[serde(default)]
        text: String,
        #[serde(default)]
        name: String,
    },
    TurnNote {
        id: u64,
        #[serde(default)]
        text: String,
        #[serde(default)]
        source: String,
    },
    FromPi {
        id: u64,
        #[serde(default)]
        title: String,
        #[serde(default)]
        file: String,
    },
    Other {
        id: u64,
        #[serde(default, rename = "entryKind")]
        entry_kind: Option<String>,
    },
}

impl ClientEntry {
    pub fn id(&self) -> u64 {
        match self {
            Self::WidgetSend { id, .. }
            | Self::User { id, .. }
            | Self::Assistant { id, .. }
            | Self::ToolResult { id, .. }
            | Self::Compaction { id, .. }
            | Self::Reset { id, .. }
            | Self::Shell { id, .. }
            | Self::Command { id, .. }
            | Self::Note { id, .. }
            | Self::TurnNote { id, .. }
            | Self::FromPi { id, .. }
            | Self::Other { id, .. } => *id,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct UploadedAttachment {
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub mime: String,
    #[serde(default)]
    pub size: u64,
}

// ── area: protocol ──

/// A queued or held message taken back into the message box (`edit-queued`, `held` with `edit`).
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct EditableDraft {
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub attachments: Vec<Attachment>,
}

/// How a module presents a user entry (`presentation` of a `user` entry): a folded line with a label.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct EntryPresentation {
    /// The module's entry kind, `x.<module>.<name>`.
    #[serde(default)]
    pub entry_kind: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub summary: Option<String>,
    /// The full text's length, when the live view clipped it (load it with `/entry/:id`).
    #[serde(default)]
    pub clipped: Option<u64>,
    /// A user message that a `userPrefix` matched: it can be sent again.
    #[serde(default)]
    pub prefixed: bool,
}
