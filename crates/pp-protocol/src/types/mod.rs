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
#[derive(Debug, Clone)]
pub enum ServerEvent {
    Connected { url: String },
    Reconnecting { attempt: u32, reason: String },
    Disconnected { reason: String },
    Hello(Box<HelloPayload>),
    Sessions(Vec<SessionListItem>),
    Switched(SwitchedEvent),
    View(Box<ViewPayload>),
    Chat(ChatEvent),
    Notes(NotesEvent),
    Presence(PresenceEvent),
    Peek(PeekSummary),
    Users(Vec<PersonSummary>),
    Models(Vec<ModelSummary>),
    FolderFavorites(Vec<String>),
    Seen(HashMap<String, u64>),
    Usage(Value),
    Notice(NoticeEvent),
    Missing(MissingEvent),
    Notify(EmbedderNotifyEvent),
    Closing,
    // Responses to async on-demand fetches:
    FilesLoaded { conversation_id: ConversationId, files: Vec<String> },
    FileViewed { conversation_id: ConversationId, view: FileViewResponse },
    ChangesLoaded { conversation_id: ConversationId, changes: ChangesResponse },
    DiffLoaded { conversation_id: ConversationId, path: String, patch: String },
    BranchesLoaded { conversation_id: ConversationId, branches: BranchesResponse },
    PromptsLoaded { conversation_id: ConversationId, prompts: Vec<PromptTemplate> },
    FsLoaded(FsBrowseResponse),
    // Full Feature Parity events & async responses:
    AuthEvent(AuthEventPayload),
    ExtEvent(ExtSseEvent),
    MemoryChanged,
    PipUpdated(Option<PipStatus>),
    PipView(Box<ViewPayload>),
    SubagentsBoardLoaded(Vec<SubagentBoardEntry>),
    BrowserStateLoaded { conversation_id: ConversationId, state: BrowserState },
    BrowserConsoleLoaded { conversation_id: ConversationId, entries: Vec<BrowserConsoleEntry> },
    BrowserServersLoaded { conversation_id: ConversationId, servers: Vec<BrowserServerItem> },
    ProvidersLoaded(Vec<ProviderRow>),
    CustomProvidersLoaded(Vec<CustomProviderRow>),
    ClassifierModelsLoaded(Vec<ClassifierModelOption>),
    UsageSnapshotLoaded(UsageSnapshot),
    SpendLoaded(SpendSummary),
    ModelAutoCompactUpdated(HashMap<String, u64>),
    SubagentModelsUpdated(Vec<String>),
    MemoryLoaded { conversation_id: ConversationId, view: MemoryView },
    BackgroundLoaded { conversation_id: ConversationId, tasks: Vec<BackgroundTaskItem> },
    BackgroundOutputLoaded { conversation_id: ConversationId, task_id: u64, output: BackgroundOutputResponse },
    ArtifactsLoaded(Vec<ArtifactOverviewEntry>),
    HooksLoaded(HooksResponse),
    RunningBoardLoaded(RunningBoard),
    PiSessionsLoaded(Vec<PiCliSessionItem>),
    ExtensionsLoaded(ExtensionsResponse),
    ExtensionSettingsLoaded { slug: String, schema: ExtensionSettingsSchema },
    GalleryIndexLoaded(GalleryIndexResponse),
    GalleryReachLoaded(HashMap<String, Value>),
    GalleryUpdatePreviewLoaded(GalleryUpdatePreview),
    // 100% Web Parity async responses:
    DesktopThemeLoaded(Option<DesktopTheme>),
    SessionTagsLoaded(HashMap<ConversationId, Vec<String>>),
    UpdatesStatusLoaded(UpdatesStatus),
    SharesLoaded { conversation_id: ConversationId, shares: SharesResponse },
    InviteCreated(InviteResponse),
    HistoryLoaded { conversation_id: ConversationId, page: HistoryPageResponse },
    WorktreePreviewLoaded { conversation_id: Option<ConversationId>, preview: WorktreePreview },
    AgyRunsLoaded { conversation_id: ConversationId, runs: Vec<AgyRunSummary> },
    AskSomeoneLoaded { conversation_id: ConversationId, questions: Vec<AskSomeoneQuestion> },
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
                    "cwd": "/mnt/games/Development/pi-pocket-rune",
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
                    "cwd": "/mnt/games/Development/pi-pocket-rune",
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
                    "byName": "Tanner",
                    "at": 1765000100000.5,
                    "target": { "selector": "button.cta", "tag": "button", "text": "Start", "html": "<button>", "styles": {} }
                }
            ],
            "tweaks": { "--radius": "12px" },
            "accepted": {
                "contrast-1a2b3c4d5e": { "by": "u1", "byName": "Tanner", "at": 1765000100000, "rule": "contrast", "message": "ok" }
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
        assert!(branches.changed);
        assert_eq!(branches.local[0].name, "main");

        let clean: BranchesResponse =
            serde_json::from_str(r#"{"local":[],"remote":[],"more":0,"changed":0}"#).unwrap();
        assert!(!clean.changed);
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
}
