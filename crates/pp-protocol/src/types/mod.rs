use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;

mod session;
mod view;
mod entries;
mod workspace;
mod settings;
mod tools;
mod extensions;
mod design;
mod x_relay;
mod x_gondolin;

pub use session::*;
pub use view::*;
pub use entries::*;
pub use workspace::*;
pub use settings::*;
pub use tools::*;
pub use extensions::*;
pub use design::*;
pub use x_relay::*;
pub use x_gondolin::*;

pub type ConversationId = u64;

/// Deserializes a millisecond/epoch timestamp (`u64`) leniently from JSON integers,
/// floating-point numbers (e.g. Node.js `performance.timeOrigin + performance.now()`),
/// or `null` (defaulting to `0`).
pub fn de_u64_lenient<'de, D>(deserializer: D) -> Result<u64, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(de_opt_u64_lenient(deserializer)?.unwrap_or(0))
}

/// Deserializes an optional millisecond/epoch timestamp (`Option<u64>`) leniently from
/// JSON `null`, integers, or floating-point numbers (rounded and clamped `>= 0`).
pub fn de_opt_u64_lenient<'de, D>(deserializer: D) -> Result<Option<u64>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    struct LenientOptU64Visitor;

    impl<'de> serde::de::Visitor<'de> for LenientOptU64Visitor {
        type Value = Option<u64>;

        fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
            formatter.write_str("null, integer, or non-negative float timestamp")
        }

        fn visit_unit<E>(self) -> Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_none<E>(self) -> Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_some<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
        where
            D: serde::Deserializer<'de>,
        {
            deserializer.deserialize_any(self)
        }

        fn visit_u64<E>(self, v: u64) -> Result<Self::Value, E> {
            Ok(Some(v))
        }

        fn visit_i64<E>(self, v: i64) -> Result<Self::Value, E> {
            Ok(Some(v.max(0) as u64))
        }

        fn visit_f64<E>(self, v: f64) -> Result<Self::Value, E> {
            if !v.is_finite() || v <= 0.0 {
                Ok(Some(0))
            } else if v >= u64::MAX as f64 {
                Ok(Some(u64::MAX))
            } else {
                Ok(Some(v.round() as u64))
            }
        }
    }

    deserializer.deserialize_option(LenientOptU64Visitor)
}

/// Deserializes `subagentsHeld` / `linkedReportsHeld`, which on the wire may be a boolean,
/// a non-empty reason string (truthy), or JSON `null` (`Some(false)` so incremental frames clear it).
fn deserialize_opt_bool_or_reason<'de, D>(deserializer: D) -> Result<Option<bool>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let val = Value::deserialize(deserializer)?;
    match val {
        Value::Null => Ok(Some(false)),
        Value::Bool(b) => Ok(Some(b)),
        Value::String(s) => Ok(Some(!s.trim().is_empty())),
        _ => Ok(Some(true)),
    }
}

fn deserialize_u32_or_bool<'de, D>(deserializer: D) -> Result<u32, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let val = Value::deserialize(deserializer)?;
    match val {
        Value::Null => Ok(0),
        Value::Bool(b) => Ok(u32::from(b)),
        Value::Number(n) => Ok(n.as_u64().unwrap_or(0) as u32),
        _ => Ok(0),
    }
}

/// Deserializes an optional flag that the server can send as a boolean, a count (more than 0 is true), or a
/// non-empty text; `null` is `None`.
pub fn de_opt_flag_lenient<'de, D>(deserializer: D) -> Result<Option<bool>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(match Option::<Value>::deserialize(deserializer)? {
        None | Some(Value::Null) => None,
        Some(Value::Bool(b)) => Some(b),
        Some(Value::Number(n)) => Some(n.as_f64().is_some_and(|v| v > 0.0)),
        Some(Value::String(text)) => Some(!text.trim().is_empty()),
        Some(_) => Some(true),
    })
}

/// Deserializes a flag that the server can send as a boolean or a count (more than 0 is true); `null` is false.
pub fn de_flag_lenient<'de, D>(deserializer: D) -> Result<bool, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(de_opt_flag_lenient(deserializer)?.unwrap_or(false))
}

/// Deserializes a count that older servers sent as a flag: `true` is 1, `false` and `null` are 0.
pub fn de_count_lenient<'de, D>(deserializer: D) -> Result<u32, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(match Option::<Value>::deserialize(deserializer)? {
        Some(Value::Number(n)) => n.as_u64().map_or(0, |v| u32::try_from(v).unwrap_or(u32::MAX)),
        Some(Value::Bool(b)) => u32::from(b),
        _ => 0,
    })
}

/// Deserializes a field that the server sends only when it changes and clears with `null`: absent is
/// `None` (keep the old value, with `#[serde(default)]`), `null` is `Some(None)`, a value is `Some(Some(v))`.
pub fn de_double_option<'de, D, T>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer).map(Some)
}

/// Deserializes a list and leaves out each item that does not decode (with a warning), so one item in an
/// unknown shape cannot drop the whole event. The web client takes any shape.
pub fn de_vec_tolerant<'de, D, T>(deserializer: D) -> Result<Vec<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::de::DeserializeOwned,
{
    let items = Option::<Vec<Value>>::deserialize(deserializer)?.unwrap_or_default();
    Ok(items
        .into_iter()
        .filter_map(|item| match serde_json::from_value(item) {
            Ok(value) => Some(value),
            Err(err) => {
                tracing::warn!("left out a list item that does not decode: {err}");
                None
            }
        })
        .collect())
}

/// Deserializes transcript entries one by one: an entry that does not decode becomes `ClientEntry::Other`
/// with its id and kind (it keeps its place in the order), so one bad entry cannot drop a whole view.
pub fn de_entries_tolerant<'de, D>(deserializer: D) -> Result<Vec<ClientEntry>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let items = Option::<Vec<Value>>::deserialize(deserializer)?.unwrap_or_default();
    Ok(decode_entries_tolerant(items))
}

/// Decodes transcript entries one by one, as `de_entries_tolerant` does. An item without a numeric `id`
/// is left out.
pub fn decode_entries_tolerant(items: Vec<Value>) -> Vec<ClientEntry> {
    items
        .into_iter()
        .filter_map(|item| {
            let id = item.get("id").and_then(Value::as_u64);
            let kind = item.get("kind").and_then(Value::as_str).map(str::to_string);
            match serde_json::from_value::<ClientEntry>(item) {
                Ok(entry) => Some(entry),
                Err(err) => {
                    tracing::warn!("entry {id:?} ({kind:?}) does not decode: {err}");
                    id.map(|id| ClientEntry::Other {
                        id,
                        entry_kind: kind,
                    })
                }
            }
        })
        .collect()
}

/// Typed events emitted from the background SSE / HTTP client to the Rune UI thread.
///
/// Variants are grouped in lanes (`// lane: …`), as the registries of `pp-state` and `pp-desktop`.
#[derive(Debug, Clone)]
pub enum ServerEvent {
    // Lanes: a package appends new items only at the end of its own lane.
    // ── lane: sessions.list ───────────────────────────────────────────────
    //    sessions.list: add new items at the end of this lane.
    // ── end of sessions.list lane header ──
    Sessions(Vec<SessionListItem>),
    Switched(SwitchedEvent),
    Seen(HashMap<String, u64>),
    Peek(PeekSummary),
    SessionTagsLoaded(HashMap<ConversationId, Vec<String>>),
    // ── lane: sessions.actions ────────────────────────────────────────────
    //    sessions.actions: add new items at the end of this lane.
    // ── end of sessions.actions lane header ──
    WorktreePreviewLoaded {
        conversation_id: Option<ConversationId>,
        cwd: Option<String>,
        preview: WorktreePreview,
    },
    FolderFavorites(Vec<String>),
    /// The person's own workspaces, after a change on any of their devices.
    Workspaces(PersonWorkspaces),
    // ── lane: sessions.find ───────────────────────────────────────────────
    //    sessions.find: add new items at the end of this lane.
    // ── end of sessions.find lane header ──
    HistoryLoaded { conversation_id: ConversationId, page: HistoryPageResponse },
    // ── lane: conversation ────────────────────────────────────────────────
    //    conversation: add new items at the end of this lane.
    // ── end of conversation lane header ──
    View(Box<ViewPayload>),
    PromptsLoaded { conversation_id: ConversationId, prompts: Vec<PromptTemplate> },
    // ── lane: composer.send ───────────────────────────────────────────────
    //    composer.send: add new items at the end of this lane.
    // ── end of composer.send lane header ──
    // ── lane: composer.queue ──────────────────────────────────────────────
    //    composer.queue: add new items at the end of this lane.
    // ── end of composer.queue lane header ──
    // ── lane: composer.input ──────────────────────────────────────────────
    //    composer.input: add new items at the end of this lane.
    // ── end of composer.input lane header ──
    // ── lane: composer.slash ──────────────────────────────────────────────
    //    composer.slash: add new items at the end of this lane.
    // ── end of composer.slash lane header ──
    // ── lane: transcript.view ─────────────────────────────────────────────
    //    transcript.view: add new items at the end of this lane.
    // ── end of transcript.view lane header ──
    // ── lane: transcript.tools ────────────────────────────────────────────
    //    transcript.tools: add new items at the end of this lane.
    // ── end of transcript.tools lane header ──
    // ── lane: transcript.cards ────────────────────────────────────────────
    //    transcript.cards: add new items at the end of this lane.
    // ── end of transcript.cards lane header ──
    AskSomeoneLoaded { conversation_id: ConversationId, questions: Vec<AskSomeoneQuestion> },
    // ── lane: transcript.live ─────────────────────────────────────────────
    //    transcript.live: add new items at the end of this lane.
    // ── end of transcript.live lane header ──
    // ── lane: settings.providers ──────────────────────────────────────────
    //    settings.providers: add new items at the end of this lane.
    // ── end of settings.providers lane header ──
    AuthEvent(AuthEventPayload),
    Models(Vec<ModelSummary>),
    ProvidersLoaded(Vec<ProviderRow>),
    CustomProvidersLoaded(Vec<CustomProviderRow>),
    ClassifierModelsLoaded(Vec<ClassifierModelOption>),
    ModelAutoCompactUpdated(HashMap<String, u64>),
    SubagentModelsUpdated(Vec<String>),
    // ── lane: settings.server ─────────────────────────────────────────────
    //    settings.server: add new items at the end of this lane.
    // ── end of settings.server lane header ──
    UpdatesStatusLoaded(UpdatesStatus),
    // ── lane: settings.usage ──────────────────────────────────────────────
    //    settings.usage: add new items at the end of this lane.
    // ── end of settings.usage lane header ──
    Usage(Value),
    UsageSnapshotLoaded(UsageSnapshot),
    SpendLoaded(SpendSummary),
    // ── lane: tools.memory_schedules ──────────────────────────────────────
    //    tools.memory_schedules: add new items at the end of this lane.
    // ── end of tools.memory_schedules lane header ──
    MemoryChanged,
    MemoryLoaded { conversation_id: ConversationId, view: MemoryView },
    // ── lane: tools.hooks_background ──────────────────────────────────────
    //    tools.hooks_background: add new items at the end of this lane.
    // ── end of tools.hooks_background lane header ──
    BackgroundLoaded { conversation_id: ConversationId, tasks: Vec<BackgroundTaskItem> },
    BackgroundOutputLoaded { conversation_id: ConversationId, task_id: u64, output: BackgroundOutputResponse },
    ArtifactsLoaded(Vec<ArtifactOverviewEntry>),
    HooksLoaded(HooksResponse),
    PiSessionsLoaded(Vec<PiCliSessionItem>),
    // ── lane: boards.running ──────────────────────────────────────────────
    //    boards.running: add new items at the end of this lane.
    // ── end of boards.running lane header ──
    RunningBoardLoaded(RunningBoard),
    // ── lane: boards.team ─────────────────────────────────────────────────
    //    boards.team: add new items at the end of this lane.
    // ── end of boards.team lane header ──
    SubagentsBoardLoaded(Vec<SubagentBoardEntry>),
    // ── lane: panels.changes ──────────────────────────────────────────────
    //    panels.changes: add new items at the end of this lane.
    // ── end of panels.changes lane header ──
    ChangesLoaded { conversation_id: ConversationId, changes: ChangesResponse },
    DiffLoaded { conversation_id: ConversationId, path: String, patch: String },
    BranchesLoaded { conversation_id: ConversationId, branches: BranchesResponse },
    // ── lane: panels.files_browser ────────────────────────────────────────
    //    panels.files_browser: add new items at the end of this lane.
    // ── end of panels.files_browser lane header ──
    FilesLoaded { conversation_id: ConversationId, files: Vec<String> },
    FileViewed {
        conversation_id: ConversationId,
        request_id: u64,
        result: Result<FileViewResponse, String>,
    },
    FsLoaded(FsBrowseResponse),
    BrowserStateLoaded { conversation_id: ConversationId, state: BrowserState },
    BrowserConsoleLoaded { conversation_id: ConversationId, entries: Vec<BrowserConsoleEntry> },
    BrowserServersLoaded { conversation_id: ConversationId, servers: Vec<BrowserServerItem> },
    SharesLoaded { conversation_id: ConversationId, shares: SharesResponse },
    // ── lane: people ──────────────────────────────────────────────────────
    //    people: add new items at the end of this lane.
    // ── end of people lane header ──
    Chat(ChatEvent),
    Notes(NotesEvent),
    Presence(PresenceEvent),
    Users(Vec<PersonSummary>),
    InviteCreated(InviteResponse),
    // ── lane: appearance ──────────────────────────────────────────────────
    //    appearance: add new items at the end of this lane.
    // ── end of appearance lane header ──
    DesktopThemeLoaded(Option<DesktopTheme>),
    /// `themes`: the server's theme list changed (a theme came, went, or changed its files).
    Themes(Vec<ThemeInfo>),
    // ── lane: extensions.ui ───────────────────────────────────────────────
    //    extensions.ui: add new items at the end of this lane.
    // ── end of extensions.ui lane header ──
    ExtEvent(ExtSseEvent),
    /// For the open widget only. Do not put its data in the session model or logs.
    Widget(crate::client::widgets::WidgetEvent),
    /// This window changed the extensions: their list is to be read again.
    ExtensionsChanged,
    ExtensionSettingsLoaded { slug: String, schema: ExtensionSettingsSchema },
    // ── lane: extensions.gallery ──────────────────────────────────────────
    //    extensions.gallery: add new items at the end of this lane.
    // ── end of extensions.gallery lane header ──
    GalleryIndexLoaded(GalleryIndexResponse),
    GalleryReachLoaded(HashMap<String, Value>),
    GalleryUpdatePreviewLoaded(GalleryUpdatePreview),
    // ── lane: extensions.relay ────────────────────────────────────────────
    //    extensions.relay: add new items at the end of this lane.
    // ── end of extensions.relay lane header ──
    // ── lane: extensions.sandbox ──────────────────────────────────────────
    //    extensions.sandbox: add new items at the end of this lane.
    // ── end of extensions.sandbox lane header ──
    // ── lane: design ──────────────────────────────────────────────────────
    //    design: add new items at the end of this lane.
    // ── end of design lane header ──
    // ── lane: agy ─────────────────────────────────────────────────────────
    //    agy: add new items at the end of this lane.
    // ── end of agy lane header ──
    AgyRunsLoaded { conversation_id: ConversationId, runs: Vec<AgyRunSummary> },
    // ── lane: pip_voice ───────────────────────────────────────────────────
    //    pip_voice: add new items at the end of this lane.
    // ── end of pip_voice lane header ──
    PipUpdated(Option<PipStatus>),
    PipView(Box<ViewPayload>),
    // ── lane: notify ──────────────────────────────────────────────────────
    //    notify: add new items at the end of this lane.
    // ── end of notify lane header ──
    Notify(EmbedderNotifyEvent),
    Notice(NoticeEvent),
    // ── lane: protocol ────────────────────────────────────────────────────
    //    protocol: add new items at the end of this lane.
    // ── end of protocol lane header ──
    Connected { url: String },
    Reconnecting { attempt: u32, reason: String },
    Disconnected { reason: String },
    Hello(Box<HelloPayload>),
    Missing(MissingEvent),
    Closing,
    ActionError(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deserializes_live_background_payload_with_float_timestamps() {
        let json = r#"{
            "tasks": [
                {
                    "id": "000202",
                    "taskId": 2095140,
                    "command": "agy --agent pi-worker --output-format stream-json",
                    "cwd": "/home/user/Development/pi-pocket-rune",
                    "status": "exited",
                    "queued": false,
                    "outcome": "exited 0",
                    "code": 0,
                    "notify": true,
                    "startedAt": 1797538591002.4092,
                    "endedAt": 1797539435747.1414,
                    "source": "antigravity"
                },
                {
                    "id": "000203",
                    "taskId": 2095141,
                    "command": "cargo test",
                    "cwd": "/tmp",
                    "status": "running",
                    "queued": false,
                    "outcome": "running",
                    "code": null,
                    "notify": false,
                    "startedAt": 1797539500000.9,
                    "endedAt": null,
                    "source": null
                }
            ]
        }"#;

        let resp: BackgroundTasksResponse = serde_json::from_str(json).unwrap();
        assert_eq!(resp.tasks.len(), 2);

        let first = &resp.tasks[0];
        assert_eq!(first.id, "000202");
        assert_eq!(first.task_id, 2_095_140);
        assert_eq!(first.status, "exited");
        assert_eq!(first.code, Some(0));
        assert!(first.notify);
        assert_eq!(first.source.as_deref(), Some("antigravity"));
        assert_eq!(first.started_at, 1_797_538_591_002);
        assert_eq!(first.ended_at, Some(1_797_539_435_747));

        let second = &resp.tasks[1];
        assert_eq!(second.id, "000203");
        assert!(!second.notify);
        assert!(second.source.is_none());
        assert_eq!(second.started_at, 1_797_539_500_001);
        assert_eq!(second.ended_at, None);
    }

    #[test]
    fn deserializes_live_agy_runs_payload_with_float_timestamps() {
        let json = r#"{
            "eligible": true,
            "runs": [
                {
                    "id": "000202",
                    "title": "Fix background task timestamps and virtual terminal",
                    "status": "exited",
                    "outcome": "exited 0",
                    "startedAt": 1797538591002.4092,
                    "endedAt": 1797539435747.1414,
                    "cwd": "/home/user/Development/pi-pocket-rune",
                    "folder": "pi-pocket-rune",
                    "conversationId": "conv-abc-123",
                    "model": "gemini-4-neon-high",
                    "agent": "pi-worker",
                    "resultStatus": "SUCCESS",
                    "hasReport": true,
                    "toolCount": 14,
                    "lastTool": "run_command (cargo test)",
                    "turns": 6,
                    "canSteer": false
                }
            ]
        }"#;

        let resp: AgyRunsResponse = serde_json::from_str(json).unwrap();
        assert!(resp.eligible);
        assert_eq!(resp.runs.len(), 1);
        let run = &resp.runs[0];
        assert_eq!(run.id, "000202");
        assert_eq!(run.started_at, 1_797_538_591_002);
        assert_eq!(run.ended_at, Some(1_797_539_435_747));
        assert_eq!(run.model.as_deref(), Some("gemini-4-neon-high"));
        assert_eq!(run.agent.as_deref(), Some("pi-worker"));
        assert_eq!(run.tool_count, 14);
        assert_eq!(run.turns, Some(6));
        assert!(run.has_report);
    }

    #[test]
    fn lenient_timestamps_handle_null_negative_and_floats() {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Sample {
            #[serde(default, deserialize_with = "de_u64_lenient")]
            a: u64,
            #[serde(default, deserialize_with = "de_u64_lenient")]
            b: u64,
            #[serde(default, deserialize_with = "de_opt_u64_lenient")]
            c: Option<u64>,
            #[serde(default, deserialize_with = "de_opt_u64_lenient")]
            d: Option<u64>,
        }

        let s: Sample =
            serde_json::from_str(r#"{"a": null, "b": -42, "c": 12.6, "d": null}"#).unwrap();
        assert_eq!(s.a, 0);
        assert_eq!(s.b, 0);
        assert_eq!(s.c, Some(13));
        assert_eq!(s.d, None);
    }

    #[test]
    fn deserializes_design_artifacts_detail_system_and_check_payloads() {
        let artifacts_json = r#"{
            "artifacts": [
                {
                    "id": "hero-v1",
                    "title": "Landing Hero",
                    "group": "hero-explorations",
                    "kind": "deck",
                    "versions": [
                        { "version": 1, "size": 4200, "createdAt": 1765000000123.4 },
                        { "version": 2, "size": 4512, "createdAt": 1765000099000, "restoredFrom": 1 }
                    ]
                }
            ]
        }"#;
        let arts: DesignArtifactsResponse = serde_json::from_str(artifacts_json).unwrap();
        assert_eq!(arts.artifacts.len(), 1);
        assert_eq!(arts.artifacts[0].latest_version(), 2);
        assert!(arts.artifacts[0].is_deck());
        assert_eq!(arts.artifacts[0].group.as_deref(), Some("hero-explorations"));
        assert_eq!(arts.artifacts[0].versions[1].restored_from, Some(1));

        let detail_json = r#"{
            "comments": [
                {
                    "id": "ab12cd34",
                    "version": 2,
                    "text": "Tighten CTA contrast",
                    "by": "u1",
                    "byName": "Jordan",
                    "at": 1765000100000.5,
                    "target": { "selector": "button.cta", "tag": "button", "text": "Start", "html": "<button>", "styles": {} }
                }
            ],
            "tweaks": { "--radius": "12px" },
            "accepted": {
                "contrast-1a2b3c4d5e": { "by": "u1", "byName": "Jordan", "at": 1765000100000, "rule": "contrast", "message": "ok" }
            }
        }"#;
        let detail: DesignDetailResponse = serde_json::from_str(detail_json).unwrap();
        assert_eq!(detail.comments.len(), 1);
        assert!(!detail.comments[0].is_resolved());
        assert_eq!(detail.comments[0].target.selector, "button.cta");
        assert!(detail.accepted.contains_key("contrast-1a2b3c4d5e"));

        let sys_json = r##"{
            "system": {
                "name": "Pocket UI",
                "modes": ["light", "dark"],
                "schemes": { "light": "light", "dark": "dark" },
                "tokens": [
                    {
                        "name": "color.brand",
                        "cssVar": "--color-brand",
                        "type": "color",
                        "tier": "semantic",
                        "modes": {
                            "light": { "value": "#e85d3c", "css": "#e85d3c", "hex": "#e85d3c" }
                        }
                    }
                ],
                "components": [
                    { "slug": "button", "name": "Button", "description": "Primary CTA", "states": ["default", "hover"], "tokens": ["color.brand"] }
                ],
                "guidelines": "Keep contrast above 4.5:1.",
                "problems": [],
                "revision": "rev123"
            },
            "legacy": null
        }"##;
        let sys: DesignSystemResponse = serde_json::from_str(sys_json).unwrap();
        assert!(sys.exists());
        assert_eq!(sys.name(), "Pocket UI");
        let sd = sys.system.unwrap();
        assert_eq!(sd.tokens.len(), 1);
        assert_eq!(sd.tokens[0].token_type, "color");
        assert_eq!(sd.components.len(), 1);

        let check_json = r#"{
            "id": "hero-v1",
            "version": 2,
            "report": {
                "colorScheme": "dark",
                "findings": [
                    {
                        "id": "contrast-1a2b3c4d5e",
                        "rule": "contrast",
                        "level": "error",
                        "selector": "button.cta",
                        "message": "Contrast ratio 2.8:1 is below 4.5:1",
                        "suggestion": "--color-brand",
                        "fixable": true
                    }
                ],
                "accepted": [],
                "summary": { "errors": 1, "warnings": 0, "elements": 42 },
                "withoutSystem": false
            }
        }"#;
        let check: DesignCheckResponse = serde_json::from_str(check_json).unwrap();
        assert_eq!(check.version, 2);
        assert_eq!(check.report.findings.len(), 1);
        assert_eq!(check.report.summary.errors, 1);
        assert!(check.report.findings[0].fixable);
    }

    #[test]
    fn server_access_info_and_invite_serde_roundtrip() {
        assert!(is_valid_access_mode("local"));
        assert!(is_valid_access_mode("lan"));
        assert!(is_valid_access_mode("cloudflare"));
        assert!(is_valid_access_mode("tailscale"));
        assert!(is_valid_access_mode("tailscale-serve"));
        assert!(!is_valid_access_mode("ngrok"));
        assert_eq!(access_mode_label("cloudflare"), "Cloudflare");
        assert_eq!(access_mode_label("tailscale-serve"), "TS Serve");

        let invite_json = r#"{
            "code": "ABCD1234",
            "minutes": 15,
            "grant": { "role": "owner" },
            "url": "https://demo.trycloudflare.com/join/ABCD1234",
            "svg": "<svg viewBox=\"0 0 31 31\"></svg>",
            "alternatives": ["http://192.168.1.5:8787/join/ABCD1234"],
            "local": false,
            "access": { "mode": "cloudflare", "url": "https://demo.trycloudflare.com" }
        }"#;
        let inv: InviteResponse = serde_json::from_str(invite_json).unwrap();
        assert_eq!(inv.code, "ABCD1234");
        assert_eq!(inv.minutes, 15);
        assert_eq!(inv.grant.role, "owner");
        assert!(!inv.local);
        assert_eq!(
            inv.access,
            Some(ServerAccessInfo {
                mode: "cloudflare".into(),
                url: Some("https://demo.trycloudflare.com".into()),
            })
        );

        let meta_json = r#"{
            "pocketVersion": "0.12.0",
            "access": { "mode": "tailscale-serve", "url": "https://box.tailnet.ts.net" }
        }"#;
        let meta: ServerMeta = serde_json::from_str(meta_json).unwrap();
        assert_eq!(
            meta.access,
            Some(ServerAccessInfo {
                mode: "tailscale-serve".into(),
                url: Some("https://box.tailnet.ts.net".into()),
            })
        );
    }

    // ── area: protocol ──

    #[test]
    fn branches_changed_is_a_count_on_the_wire() {
        let json = r#"{"head":{"branch":"main"},"local":[{"name":"main","current":true,"at":1700000000000,"subject":"Init","upstream":{"name":"origin/main","ahead":0,"behind":2,"gone":false}}],"remote":[{"name":"origin/feature","at":1700000000000,"subject":"WIP"}],"more":0,"changed":3}"#;
        let branches: BranchesResponse = serde_json::from_str(json).unwrap();
        assert_eq!(branches.changed, 3);
        assert_eq!(branches.local[0].name, "main");
        assert_eq!(branches.local[0].upstream.as_ref().map(|u| u.behind), Some(2));
        assert_eq!(branches.remote[0].name, "origin/feature");
        assert_eq!(
            branches.head.as_ref().and_then(|h| h.branch.as_deref()),
            Some("main")
        );

        let clean: BranchesResponse =
            serde_json::from_str(r#"{"local":[],"remote":[],"more":0,"changed":0}"#).unwrap();
        assert_eq!(clean.changed, 0);
        let old: BranchesResponse = serde_json::from_str(r#"{"local":[],"changed":true}"#).unwrap();
        assert_eq!(old.changed, 1);
    }

    #[test]
    fn shell_and_command_entries_decode_a_truncated_count() {
        let entries: Vec<ClientEntry> = serde_json::from_str(
            r#"[{"id":5,"kind":"shell","command":"cargo build","by":"u1","name":"Ada","context":true,"output":"…end","code":0,"status":"done","taskId":9,"truncated":48210},
                {"id":6,"kind":"command","command":"/deploy","by":"u1","name":"Ada","output":"ok","taskId":10},
                {"id":7,"kind":"shell","command":"ls","by":"u1","name":"Ada","context":false,"output":"a","status":"done","taskId":11}]"#,
        )
        .unwrap();
        match &entries[0] {
            ClientEntry::Shell { truncated, code, .. } => {
                assert_eq!(*truncated, Some(true));
                assert_eq!(*code, Some(0));
            }
            other => panic!("expected a shell entry, got {other:?}"),
        }
        assert!(matches!(&entries[1], ClientEntry::Command { truncated: None, .. }));
        assert!(matches!(&entries[2], ClientEntry::Shell { truncated: None, .. }));
    }

    #[test]
    fn lenient_flags_accept_bool_count_and_null() {
        #[derive(Deserialize)]
        struct Probe {
            #[serde(default, deserialize_with = "de_opt_flag_lenient")]
            a: Option<bool>,
            #[serde(default, deserialize_with = "de_flag_lenient")]
            b: bool,
        }
        let p: Probe = serde_json::from_str(r#"{"a":0,"b":true}"#).unwrap();
        assert_eq!((p.a, p.b), (Some(false), true));
        let p: Probe = serde_json::from_str(r#"{"a":null,"b":2}"#).unwrap();
        assert_eq!((p.a, p.b), (None, true));
        let p: Probe = serde_json::from_str(r#"{}"#).unwrap();
        assert_eq!((p.a, p.b), (None, false));
    }

    #[test]
    fn session_list_item_card_linked_reports_and_worktree_released() {
        let item: SessionListItem = serde_json::from_str(
            r#"{"id":12,"title":"Worker","cwd":"/w","createdAt":1,"updatedAt":2,"busy":false,"waiting":true,
                "card":{"title":"Pick a plan","at":1700000000000,"conversationId":14},
                "linkedReports":false,
                "worktreeReleased":{"branch":"pocket/w-1","source":"/w","at":1700000000001,"state":"released","trigger":"accept","lastEntryId":40},
                "failedAgents":[{"name":"fix","conversationId":15,"at":1700000000002}]}"#,
        )
        .unwrap();
        let card = item.card.as_ref().unwrap();
        assert_eq!((card.title.as_str(), card.conversation_id), ("Pick a plan", 14));
        assert_eq!(item.linked_reports, Some(false));
        assert!(item.worktree_released.as_ref().unwrap().is_released());
        assert_eq!(item.failed_agents.as_ref().unwrap()[0].at, 1_700_000_000_002);
    }

    #[test]
    fn hook_and_repo_watch_views_keep_the_new_fields() {
        let hooks: HooksResponse = serde_json::from_str(
            r#"{"hooks":[{"id":"h1","name":"CI","instructions":"look","target":4,"signed":true,"anyone":true,"by":"u1","createdAt":1,"count":2,"lastAt":3,"path":"/hooks/h1","targetTitle":"App","pip":false}],
                "repoWatches":[{"id":"w1","repo":"o/r","events":["issues"],"instructions":"","branch":"main","anyone":true,"target":4,"by":"u1","byPi":true,"createdAt":1,"count":0,"errors":0,"targetTitle":"PiP","pip":true}],
                "base":null}"#,
        )
        .unwrap();
        assert!(hooks.hooks[0].signed && hooks.hooks[0].anyone);
        assert_eq!(hooks.hooks[0].last_at, Some(3));
        assert!(hooks.repo_watches[0].anyone && hooks.repo_watches[0].by_pi);
    }

    #[test]
    fn theme_info_reads_typed_fields() {
        let theme: ThemeInfo = serde_json::from_str(
            r#"{"id":"mine","name":"Mine","builtIn":false,"css":[],"fonts":[],"typography":{"mono":"Iosevka","ligatures":false,"own":{"mono":"Fira Code"}},"problem":"bad css","usable":false,"extraField":1}"#,
        )
        .unwrap();
        assert!(!theme.built_in);
        assert_eq!(theme.usable, Some(false));
        assert_eq!(
            theme
                .typography
                .as_ref()
                .and_then(|t| t.own.as_ref())
                .and_then(|o| o.mono.as_deref()),
            Some("Fira Code")
        );
        assert!(theme.extra.contains_key("extraField"));
    }

    #[test]
    fn user_presentation_and_shell_fields() {
        let entries: Vec<ClientEntry> = serde_json::from_str(
            r#"[{"id":3,"kind":"user","text":"<deploy …>","images":0,"presentation":{"entryKind":"x.deploy.run","label":"Deploy","summary":"prod","clipped":9000,"prefixed":true}},
                {"id":4,"kind":"shell","command":"make","by":"u1","name":"Ada","context":false,"output":"ok","status":"done","taskId":21}]"#,
        )
        .unwrap();
        match &entries[0] {
            ClientEntry::User { presentation: Some(p), .. } => {
                assert_eq!((p.label.as_str(), p.clipped, p.prefixed), ("Deploy", Some(9000), true));
            }
            other => panic!("expected a presented user entry, got {other:?}"),
        }
        match &entries[1] {
            ClientEntry::Shell { name, context, task_id, .. } => {
                assert_eq!((name.as_deref(), *context, *task_id), (Some("Ada"), Some(false), Some(21)));
            }
            other => panic!("expected a shell entry, got {other:?}"),
        }
    }

    #[test]
    fn view_decisions_linked_peers_and_artifacts_ended() {
        let view: ViewPayload = serde_json::from_str(
            r#"{"conversation":{"id":1,"title":"T","cwd":"/w"},
                "decisions":{"call_1":{"allow":true,"by":"Ada","userId":"u1","at":1700000000000},"call_2":{"allow":false,"by":"Lancet","userId":"","at":2,"ask":true}},
                "linkedPeers":{"session-abc":7},
                "artifactsEnded":{"dash":3},
                "schedules":[{"id":"s1","version":"0","text":"t","next":1,"zone":"UTC","by":"u1","runs":0,"skipped":2,"skippedAt":3,"createdAt":4,"paused":5,"pausedBy":"u2","held":"The session is stopped"}]}"#,
        )
        .unwrap();
        let decisions = view.decisions.as_ref().unwrap();
        assert!(decisions["call_1"].allow && !decisions["call_2"].allow && decisions["call_2"].ask);
        assert_eq!(view.linked_peers.as_ref().unwrap()["session-abc"], 7);
        assert_eq!(view.artifacts_ended.as_ref().unwrap()["dash"], 3);
        let schedule = &view.schedules.as_ref().unwrap()[0];
        assert_eq!(schedule.skipped, Some(2));
        assert_eq!(schedule.held.as_deref(), Some("The session is stopped"));
        assert_eq!(schedule.paused_by.as_deref(), Some("u2"));
    }

    #[test]
    fn themes_event_variant_carries_the_list() {
        let themes: Vec<ThemeInfo> =
            serde_json::from_str(r#"[{"id":"a","name":"A","builtIn":true,"usable":true}]"#).unwrap();
        let event = ServerEvent::Themes(themes);
        assert!(matches!(event, ServerEvent::Themes(ref list) if list[0].id == "a"));
    }

    #[test]
    fn hello_and_users_decode_an_avatar_version_number() {
        let hello: HelloPayload = serde_json::from_str(
            r#"{"connection":"c1","user":{"id":"u1","name":"Ada","role":"owner"},
                "users":[{"id":"u1","name":"Ada","role":"owner","avatar":1765970000000,"online":true},
                         {"id":"u2","name":"Bo","role":"guest"}],
                "models":[],"server":{}}"#,
        )
        .unwrap();
        assert_eq!(hello.connection, "c1");
        assert_eq!(hello.users[0].avatar, Some(1_765_970_000_000));
        assert_eq!(hello.users[1].avatar, None);

        let users: Vec<PersonSummary> =
            serde_json::from_str(r#"[{"id":"u1","name":"Ada","role":"owner","avatar":1765970000000}]"#)
                .unwrap();
        assert_eq!(users[0].avatar, Some(1_765_970_000_000));
    }

    #[test]
    fn hello_leaves_out_a_person_in_an_unknown_shape() {
        let hello: HelloPayload = serde_json::from_str(
            r#"{"connection":"c1","user":{"id":"u1","name":"Ada","role":"owner"},
                "users":[{"id":"u1","name":"Ada","role":"owner"},{"name":42}]}"#,
        )
        .unwrap();
        assert_eq!(hello.users.len(), 1);
    }

    #[test]
    fn view_with_clipped_shell_and_one_bad_entry_still_decodes() {
        let view: ViewPayload = serde_json::from_str(
            r#"{"conversation":{"id":1,"title":"T","cwd":"/w"},
                "entries":[
                  {"id":1,"kind":"user","text":"hi","images":0},
                  {"id":2,"kind":"shell","command":"cat big","by":"u1","name":"Ada","context":true,"output":"…","status":"done","taskId":3,"truncated":5000},
                  {"id":3,"kind":"command","command":"/x","by":"u1","name":"Ada","output":"…","taskId":4,"truncated":12},
                  {"id":4,"kind":"assistant","blocks":"not a list"},
                  {"kind":"user","text":"no id"}
                ],
                "order":[1,2,3,4],
                "live":{"busy":true}}"#,
        )
        .unwrap();
        assert_eq!(view.entries.len(), 4);
        assert!(matches!(&view.entries[1], ClientEntry::Shell { truncated: Some(true), .. }));
        assert!(matches!(&view.entries[2], ClientEntry::Command { truncated: Some(true), .. }));
        match &view.entries[3] {
            ClientEntry::Other { id, entry_kind } => {
                assert_eq!((*id, entry_kind.as_deref()), (4, Some("assistant")));
            }
            other => panic!("expected a placeholder, got {other:?}"),
        }
    }

    #[test]
    fn view_null_clears_goal_watch_branch_and_workspace_warning() {
        let cleared: ViewPayload = serde_json::from_str(
            r#"{"conversation":{"id":1,"title":"T","cwd":"/w"},"goal":null,"watch":null,"branch":null,"workspaceUnavailable":null}"#,
        )
        .unwrap();
        assert!(matches!(cleared.goal, Some(None)));
        assert!(matches!(cleared.watch, Some(None)));
        assert!(matches!(cleared.branch, Some(None)));
        assert_eq!(cleared.workspace_unavailable, Some(None));

        let untouched: ViewPayload =
            serde_json::from_str(r#"{"conversation":{"id":1,"title":"T","cwd":"/w"}}"#).unwrap();
        assert!(untouched.goal.is_none() && untouched.watch.is_none());
        assert!(untouched.branch.is_none() && untouched.workspace_unavailable.is_none());

        let set: ViewPayload = serde_json::from_str(
            r#"{"conversation":{"id":1,"title":"T","cwd":"/w"},"workspaceUnavailable":"The folder is gone"}"#,
        )
        .unwrap();
        assert_eq!(
            set.workspace_unavailable,
            Some(Some("The folder is gone".to_string()))
        );
    }

    #[test]
    fn t32_x52_conversation_header_decodes_worktree_released() {
        let json = r#"{
            "id": 12,
            "kind": "session",
            "title": "Worker",
            "cwd": "/repo/main",
            "worktreeReleased": {
                "branch": "pocket/w-12",
                "at": 1700000000123,
                "state": "released"
            },
            "inRepository": true
        }"#;
        let header: ConversationHeader = serde_json::from_str(json).unwrap();
        let rel = header.worktree_released.as_ref().expect("worktreeReleased");
        assert_eq!(rel.branch, "pocket/w-12");
        assert_eq!(rel.at, 1_700_000_000_123);
        assert_eq!(rel.state, "released");
        assert!(rel.is_released());
        assert_eq!(rel.source, None);

        let serialized = serde_json::to_value(&header).unwrap();
        assert_eq!(serialized["worktreeReleased"]["state"], "released");
    }

    #[test]
    fn t32_x70_session_artifact_keeps_exact_version_list() {
        let json = r#"{
            "id": "dash",
            "title": "Metrics Dashboard",
            "type": "text/html",
            "versions": [
                {"version": 1, "size": 120, "createdAt": 1700000000001},
                {"version": 4, "size": 340, "createdAt": 1700000000004, "assets": 2}
            ]
        }"#;
        let art: SessionArtifact = serde_json::from_str(json).unwrap();
        assert_eq!(art.versions, 2);
        assert_eq!(art.current, 4);
        assert_eq!(art.size, 340);
        assert_eq!(art.updated_at, 1_700_000_000_004);
        assert_eq!(art.version_list, vec![1, 4]);

        // Round-trip through Serialize/Deserialize keeps the exact list.
        let again: SessionArtifact =
            serde_json::from_value(serde_json::to_value(&art).unwrap()).unwrap();
        assert_eq!(again.version_list, vec![1, 4]);

        // Legacy count format leaves version_list empty.
        let legacy: SessionArtifact =
            serde_json::from_str(r#"{"id":"old","title":"Old","type":"text/html","current":3,"versions":3}"#)
                .unwrap();
        assert_eq!(legacy.versions, 3);
        assert!(legacy.version_list.is_empty());
    }

    #[test]
    fn t32_x76_running_board_task_decodes_conversation_id() {
        let json = r#"{
            "now": 1700000000000,
            "sessions": [{
                "id": 101,
                "title": "Parent",
                "busy": true,
                "approvals": 0,
                "cwd": "/repo",
                "spent": 0.12,
                "tasks": [{
                    "id": 77,
                    "kind": "pocket.shell",
                    "label": "!cargo test",
                    "status": "running",
                    "conversationId": 202,
                    "subagent": "builder"
                }]
            }]
        }"#;
        let board: RunningBoard = serde_json::from_str(json).unwrap();
        let task = &board.sessions[0].tasks[0];
        assert_eq!(task.conversation_id, Some(202));
        assert_eq!(task.subagent.as_deref(), Some("builder"));

        let serialized = serde_json::to_value(&board).unwrap();
        assert_eq!(serialized["sessions"][0]["tasks"][0]["conversationId"], 202);
    }

    #[test]
    fn t32_x77_auth_event_payload_decodes_login_type() {
        let json = r#"{
            "flowId": "flow-1",
            "providerId": "anthropic",
            "providerName": "Anthropic",
            "step": "done",
            "ok": false,
            "loginType": "api_key",
            "error": "Sign-in did not finish. Try again.",
            "details": "401 unauthorized"
        }"#;
        let payload: AuthEventPayload = serde_json::from_str(json).unwrap();
        assert_eq!(payload.ok, Some(false));
        assert_eq!(payload.login_type.as_deref(), Some("api_key"));

        let serialized = serde_json::to_value(&payload).unwrap();
        assert_eq!(serialized["loginType"], "api_key");
    }

    #[test]
    fn t32_x92_changes_response_decodes_pi_only_and_file_version() {
        let json = r#"{
            "repo": {"root": "/repo", "branch": "main", "head": "abc1234"},
            "files": [{
                "path": "src/main.rs",
                "kind": "modified",
                "added": 12,
                "removed": 3,
                "byPi": true,
                "version": "1024:1700000000123"
            }],
            "more": 0,
            "piOnly": [
                {"path": "README.md", "entryId": 42}
            ]
        }"#;
        let changes: ChangesResponse = serde_json::from_str(json).unwrap();
        assert_eq!(
            changes.files[0].version.as_deref(),
            Some("1024:1700000000123")
        );
        assert_eq!(
            changes.pi_only,
            vec![PiEditedFile {
                path: "README.md".into(),
                entry_id: 42,
            }]
        );

        let serialized = serde_json::to_value(&changes).unwrap();
        assert_eq!(serialized["files"][0]["version"], "1024:1700000000123");
        assert_eq!(serialized["piOnly"][0]["path"], "README.md");
        assert_eq!(serialized["piOnly"][0]["entryId"], 42);
    }

    #[test]
    fn t32_x113_live_limit_decodes_reset_at() {
        let json = r#"{
            "provider": "anthropic",
            "modelId": "claude-sonnet-4-6",
            "scope": "account",
            "kind": "reset",
            "until": 1700000060000,
            "resetAt": 1700000055000,
            "reason": "Rate limit reached",
            "tries": 2,
            "probing": false
        }"#;
        let limit: LiveLimit = serde_json::from_str(json).unwrap();
        assert_eq!(limit.until, 1_700_000_060_000);
        assert_eq!(limit.reset_at, Some(1_700_000_055_000));

        let serialized = serde_json::to_value(&limit).unwrap();
        assert_eq!(serialized["resetAt"], 1_700_000_055_000_u64);
    }
}
