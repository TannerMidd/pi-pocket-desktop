use std::collections::HashMap;

use pp_protocol::types::{
    AgentConfigView, ApprovalRequest, AskChoice, AskField, AskForm, BranchStatus, BranchesResponse,
    ChangedFile, ChangesResponse, ChatMessage, ChatQuote, ClientBlock, ClientEntry,
    ClientLiveUpdate, ClientToolSlot, ConversationHeader, ConversationSpend, ConversationStats,
    FileViewResponse, GuardStatus, InboxItem, LinkRef, LiveGeneration, LocalBranch, ModelRef,
    ModelSummary, NamedPerson, NotesEvent, PeekSummary, PersonSummary, PinItem, PresencePerson,
    PromptTemplate, RepoMeta, ServerMeta, SessionApprovalBrief, SessionListItem, SessionStep,
    SessionWorktree, SubagentApprovalBrief, SubagentBoardEntry, SubagentRunsOn, SubagentSummary,
    SurfaceView, TurnsState, UserInfo,
};
use serde_json::json;

use crate::state::{
    ActiveModal, AppState, ConnectionStatus, InspectorTab, PeopleTab, RailDestination, RoomState,
    SendMode, SidebarTab,
};
use crate::themes::{ThemeLook, palette_by_id};

const NOW_MS: u64 = 1_760_000_000_000;

const SAMPLE_DIFF_PATCH: &str = r#"diff --git a/crates/pp-state/src/reducer.rs b/crates/pp-state/src/reducer.rs
index 4b9c21a..9e84d10 100644
--- a/crates/pp-state/src/reducer.rs
+++ b/crates/pp-state/src/reducer.rs
@@ -12,11 +12,24 @@ use crate::state::{AppState, ConnectionStatus, RoomState, SidebarTab};
-fn splice_text(existing: &mut String, from: usize, delta: &str) {
-    existing.truncate(from.min(existing.len()));
-    existing.push_str(delta);
+/// Converts a UTF-16 code unit offset (as emitted by JS/Node servers) into a valid
+/// UTF-8 byte boundary inside `s`, clamping cleanly to `s.len()`.
+fn utf16_offset_to_byte_index(s: &str, utf16_offset: usize) -> usize {
+    if s.is_ascii() {
+        return utf16_offset.min(s.len());
+    }
+    let mut utf16_seen = 0usize;
+    for (byte_idx, ch) in s.char_indices() {
+        if utf16_seen >= utf16_offset {
+            return byte_idx;
+        }
+        utf16_seen += ch.len_utf16();
+    }
+    s.len()
+}
+
+fn splice_text(existing: &mut String, from: usize, delta: &str) {
+    let byte_idx = utf16_offset_to_byte_index(existing, from);
+    existing.truncate(byte_idx);
+    existing.push_str(delta);
 }
@@ -148,7 +161,11 @@ fn apply_view_payload(room: &mut RoomState, view: ViewPayload) {
-    if let Some(order_slice) = view.order {
-        room.order = order_slice;
+    if let Some(order_slice) = view.order {
+        if let Some(from) = view.order_from {
+            let start = from.min(room.order.len());
+            room.order.truncate(start);
+            room.order.extend(order_slice);
+        } else {
+            room.order = order_slice;
+        }
     }
"#;

const SAMPLE_ASSISTANT_MARKDOWN: &str = r#"I refactored the SSE live-delta reducer and verified the Rune transcript pipeline end-to-end.

### What Changed
1. **UTF-16 safe delta splicing**: `apply_live_message_delta` now maps JS UTF-16 `from` offsets onto valid UTF-8 char boundaries before truncating and appending streaming tokens.
2. **Incremental `order_from` patching**: `apply_view_payload` preserves untouched prefixes and retains slow-changing fields (`inbox`, `subagents`, `pins`, `branch`) whenever `full == false`.
3. **Collapsible activity groups**: Consecutive thinking blocks and tool call/result pairs fold into a single `TranscriptSegment::ActivityGroup`.

```rust
pub fn apply_live_message_delta(blocks: &mut Vec<ClientBlock>, payload: &LiveMessagePayload) {
    let Some(keep) = payload.keep else {
        *blocks = payload.blocks.iter().map(live_item_to_client_block).collect();
        return;
    };
    let base = keep.min(blocks.len());
    for (offset, item) in payload.blocks.iter().enumerate() {
        apply_block_at(blocks, base + offset, item);
    }
    blocks.truncate(base + payload.blocks.len());
}
```

| Metric | Before | After | Delta |
| --- | ---: | ---: | ---: |
| Frame reconcile time | 1.84 ms | 0.21 ms | -88.6% |
| Allocations / SSE tick | 46 | 3 | -93.5% |
| Prompt cache hit rate | 74% | 89% | +15.0% |
| Unit tests (`pp-state`) | 0 | 12 | +12 pass |

```mermaid
flowchart LR
    SSE["SSE Stream (tokio)"] --> Reducer["apply_server_event"]
    Reducer --> Room["RoomState (entries + live_blocks)"]
    Room --> Segments["build_transcript_segments"]
    Segments --> Rune["Rune GPU Renderer"]
```

Ready to push `feat/rune-renderer` and run the full workspace check once you approve the git push below."#;

fn build_primary_room() -> RoomState {
    let mut entries: HashMap<u64, ClientEntry> = HashMap::new();

    entries.insert(
        1,
        ClientEntry::User {
            id: 1,
            text: "Refactor the SSE delta applier in `pp-state` so multi-byte UTF-8 chunks never panic, wire up collapsible ActivityGroups for thinking + tool calls, and run `cargo test -p pp-state`.".into(),
            images: 0,
            from: Some("u-jordan".into()),
            files: None,
            at: Some(NOW_MS - 360_000),
            presentation: None,
        },
    );

    entries.insert(
        2,
        ClientEntry::Assistant {
            id: 2,
            blocks: vec![
                ClientBlock::Thinking {
                    text: "Let's inspect `crates/pp-state/src/reducer.rs` first to check how `LiveMessagePayload` deltas and incremental `ViewPayload` frames are reconciled. Node/TS computes `from` in UTF-16 code units, so slicing Rust `&str` directly by byte index could panic on em-dashes or emoji.".into(),
                    redacted: None,
                    partial: None,
                },
                ClientBlock::ToolCall {
                    id: "call_read_1".into(),
                    name: "read".into(),
                    args: json!({
                        "path": "crates/pp-state/src/reducer.rs",
                        "offset": 1,
                        "limit": 90
                    }),
                    clipped: None,
                    partial: None,
                },
                ClientBlock::ToolCall {
                    id: "call_edit_2".into(),
                    name: "edit".into(),
                    args: json!({
                        "path": "crates/pp-state/src/reducer.rs",
                        "oldText": "existing.truncate(from.min(existing.len()));",
                        "newText": "let byte_idx = utf16_offset_to_byte_index(existing, from);\nexisting.truncate(byte_idx);"
                    }),
                    clipped: None,
                    partial: None,
                },
            ],
            stop_reason: Some("toolUse".into()),
            error: None,
            model: Some("claude-sonnet-4-6".into()),
            provider: Some("anthropic".into()),
            at: Some(NOW_MS - 310_000),
            partial: None,
        },
    );

    entries.insert(
        3,
        ClientEntry::ToolResult {
            id: 3,
            call_id: "call_read_1".into(),
            name: "read".into(),
            text: "1: use std::collections::{HashMap, HashSet};\n2: use pp_protocol::types::*;\n...\n14: fn splice_text(existing: &mut String, from: usize, delta: &str) {\n15:     existing.truncate(from.min(existing.len()));\n16:     existing.push_str(delta);\n17: }".into(),
            is_error: false,
            at: Some(NOW_MS - 305_000),
            details: Some(json!({ "lines": 90, "path": "crates/pp-state/src/reducer.rs" })),
            clipped: None,
            images: None,
            partial: None,
        },
    );

    entries.insert(
        4,
        ClientEntry::ToolResult {
            id: 4,
            call_id: "call_edit_2".into(),
            name: "edit".into(),
            text: "Successfully replaced text in crates/pp-state/src/reducer.rs.".into(),
            is_error: false,
            at: Some(NOW_MS - 295_000),
            details: Some(json!({
                "diff": "@@ -14,3 +14,17 @@\n-    existing.truncate(from.min(existing.len()));\n+    let byte_idx = utf16_offset_to_byte_index(existing, from);\n+    existing.truncate(byte_idx);\n     existing.push_str(delta);"
            })),
            clipped: None,
            images: None,
            partial: None,
        },
    );

    entries.insert(
        5,
        ClientEntry::Assistant {
            id: 5,
            blocks: vec![
                ClientBlock::Thinking {
                    text: "Now let's run the full `pp-state` test suite to confirm delta splicing, incremental view preservation, priority bucketing, and transcript grouping all pass without warnings.".into(),
                    redacted: None,
                    partial: None,
                },
                ClientBlock::ToolCall {
                    id: "call_bash_3".into(),
                    name: "bash".into(),
                    args: json!({
                        "command": "cargo test -p pp-state"
                    }),
                    clipped: None,
                    partial: None,
                },
            ],
            stop_reason: Some("toolUse".into()),
            error: None,
            model: Some("claude-sonnet-4-6".into()),
            provider: Some("anthropic".into()),
            at: Some(NOW_MS - 250_000),
            partial: None,
        },
    );

    entries.insert(
        6,
        ClientEntry::ToolResult {
            id: 6,
            call_id: "call_bash_3".into(),
            name: "bash".into(),
            text: "\x1b[32m   Compiling\x1b[0m pp-protocol v0.1.0\n\x1b[32m   Compiling\x1b[0m pp-state v0.1.0\n\x1b[32m    Finished\x1b[0m `test` profile [unoptimized + debuginfo] target(s) in 1.42s\n\x1b[36m     Running\x1b[0m unittests src/lib.rs (target/debug/deps/pp_state)\n\nrunning 12 tests\ntest tests::live_delta_full_and_incremental ... \x1b[32mok\x1b[0m\ntest tests::incremental_view_preserves_slow_fields ... \x1b[32mok\x1b[0m\ntest tests::priority_buckets_classification ... \x1b[32mok\x1b[0m\ntest tests::transcript_segments_group_activity ... \x1b[32mok\x1b[0m\ntest tests::launcher_prefixes_and_fuzzy ... \x1b[32mok\x1b[0m\ntest tests::demo_scenes_populate_cleanly ... \x1b[32mok\x1b[0m\n\ntest result: \x1b[32mok\x1b[0m. 12 passed; 0 failed; 0 ignored; finished in 0.01s".into(),
            is_error: false,
            at: Some(NOW_MS - 240_000),
            details: Some(json!({ "exitCode": 0, "durationMs": 1420 })),
            clipped: None,
            images: None,
            partial: None,
        },
    );

    entries.insert(
        7,
        ClientEntry::Assistant {
            id: 7,
            blocks: vec![ClientBlock::Text {
                text: SAMPLE_ASSISTANT_MARKDOWN.into(),
            }],
            stop_reason: Some("endTurn".into()),
            error: None,
            model: Some("claude-sonnet-4-6".into()),
            provider: Some("anthropic".into()),
            at: Some(NOW_MS - 180_000),
            partial: None,
        },
    );

    entries.insert(
        8,
        ClientEntry::User {
            id: 8,
            text: "Looks great! Push `feat/rune-renderer` to origin so CI picks it up, and prepare the desktop preview.".into(),
            images: 0,
            from: Some("u-jordan".into()),
            files: None,
            at: Some(NOW_MS - 35_000),
            presentation: None,
        },
    );

    let mut reactions: HashMap<String, HashMap<String, Vec<String>>> = HashMap::new();
    let mut entry7_reactions: HashMap<String, Vec<String>> = HashMap::new();
    entry7_reactions.insert("🔥".into(), vec!["u-jordan".into(), "u-elena".into()]);
    entry7_reactions.insert("✅".into(), vec!["u-marcus".into()]);
    reactions.insert("7".into(), entry7_reactions);

    let mut authors = HashMap::new();
    authors.insert("u-jordan".into(), "Jordan".into());
    authors.insert("u-elena".into(), "Elena".into());
    authors.insert("u-marcus".into(), "Marcus".into());

    RoomState {
        header: ConversationHeader {
            id: 101,
            kind: "session".into(),
            title: "Refactor SSE stream & Rune renderer".into(),
            cwd: "/home/user/Development/pi-pocket-rune".into(),
            archived: false,
            pip: Some(false),
            parent: None,
            subagent_name: None,
            forked_from: None,
            spend: ConversationSpend {
                spent: 0.14,
                budget: Some(5.00),
            },
            worktree: Some(SessionWorktree {
                path: Some("/home/user/Development/pi-pocket-rune".into()),
                branch: "feat/rune-renderer".into(),
                source: "main".into(),
            }),
            worktree_released: None,
            in_repository: Some(true),
        },
        entries,
        entry_revs: HashMap::new(),
        entries_rev: 1,
        order: vec![1, 2, 3, 4, 5, 6, 7, 8],
        live_blocks: vec![
            ClientBlock::Thinking {
                text: "Pushing `feat/rune-renderer` touches the shared remote, so Lancet Guard requires explicit approval before running `git push`.".into(),
                redacted: None,
                partial: Some(false),
            },
            ClientBlock::Text {
                text: "Waiting for Lancet Guard approval to push `feat/rune-renderer` to `origin`…".into(),
            },
        ],
        live: ClientLiveUpdate {
            busy: true,
            generation: Some(LiveGeneration {
                attempt: 1,
                message: None,
                retry: None,
            }),
            tools: vec![ClientToolSlot {
                call_id: "call_push_4".into(),
                task_id: Some(901),
                name: "bash".into(),
                status: "waiting_approval".into(),
                output: Some("git push -u origin feat/rune-renderer".into()),
                details: None,
            }],
            compactions: Vec::new(),
            limit: None,
        },
        agent: AgentConfigView {
            model: Some(ModelRef {
                provider: "anthropic".into(),
                model_id: "claude-sonnet-4-6".into(),
            }),
            thinking_level: "medium".into(),
            cwd: "/home/user/Development/pi-pocket-rune".into(),
            instructions: Some("Keep Rust builds warning-free and prefer zero-copy slices.".into()),
            available: true,
            model_name: Some("Claude Sonnet 4.6".into()),
            context_window: Some(200_000),
            reasoning: Some(true),
            images: Some(true),
            levels: Some(vec![
                "off".into(),
                "low".into(),
                "medium".into(),
                "high".into(),
            ]),
        },
        stats: ConversationStats {
            cost: 0.14,
            cache_rate: Some(0.89),
            context_tokens: Some(84_000), // 42% of 200k
            tokens_per_sec: Some(118.4),
            ttft_ms: Some(320),
            context_estimated: Some(false),
        },
        clients: 3,
        viewers: vec!["Jordan".into(), "Elena".into(), "Marcus".into()],
        approvals: vec![ApprovalRequest {
            id: "appr-901".into(),
            conversation_id: Some(101),
            tool: "bash".into(),
            subject: "git push -u origin feat/rune-renderer".into(),
            reason: "Lancet Guard: Remote git push modifies shared origin branch `feat/rune-renderer`.".into(),
            command: Some("git push -u origin feat/rune-renderer".into()),
            requested_by: Some("claude-sonnet-4-6".into()),
            at: Some(NOW_MS - 12_000),
            form: None,
            extra: HashMap::new(),
            ..ApprovalRequest::default()
        }],
        inbox: vec![InboxItem {
            id: 401,
            mode: "followUp".into(),
            by: Some("Jordan".into()),
            name: Some("Jordan".into()),
            text: Some("Also capture a screenshot of the desktop workspace once CI passes.".into()),
            label: Some("Follow-up".into()),
            summary: Some("Capture desktop screenshot after CI".into()),
        }],
        held: Vec::new(),
        subagents: vec![
            SubagentSummary {
                conversation_id: 201,
                name: "protocol-audit".into(),
                status: "running".into(),
                model: Some("claude-sonnet-4-6".into()),
                waiting: Some(false),
                task: Some("Verify camelCase serde mappings against server schema".into()),
                busy: true,
                ..SubagentSummary::default()
            },
            SubagentSummary {
                conversation_id: 202,
                name: "diff-renderer".into(),
                status: "done".into(),
                model: Some("gpt-5.4".into()),
                waiting: Some(false),
                task: Some("Audit unified and split diff hunk gutter alignment".into()),
                ..SubagentSummary::default()
            },
        ],
        authors,
        reactions,
        pins: vec![
            PinItem {
                entry_id: Some(7),
                chat_id: None,
                by: Some("Elena".into()),
                at: Some(NOW_MS - 120_000),
            },
            PinItem {
                entry_id: Some(1),
                chat_id: None,
                by: Some("Jordan".into()),
                at: Some(NOW_MS - 350_000),
            },
        ],
        turns: TurnsState {
            on: false,
            driver: Some("u-jordan".into()),
            asks: Vec::new(),
        },
        plan: None,
        branch: Some(BranchStatus::Branch {
            branch: "feat/rune-renderer".into(),
        }),
        workspace_unavailable: None,
        goal: None,
        watch: None,
        chat: vec![
            ChatMessage {
                id: "chat-1".into(),
                user_id: "u-elena".into(),
                name: "Elena".into(),
                text: "@jordan The UTF-16 offset fix solved the em-dash crash we saw in Lantern mode!".into(),
                at: NOW_MS - 150_000,
                kind: None,
                mentions: Some(vec!["jordan".into()]),
                quote: Some(ChatQuote {
                    entry_id: 7,
                    text: "UTF-16 safe delta splicing: apply_live_message_delta now maps JS UTF-16 from offsets...".into(),
                }),
            },
            ChatMessage {
                id: "chat-2".into(),
                user_id: "u-marcus".into(),
                name: "Marcus".into(),
                text: "@elena @jordan Confirmed — frame reconcile dropped from 1.84 ms to 0.21 ms on 4K HiDPI.".into(),
                at: NOW_MS - 95_000,
                kind: None,
                mentions: Some(vec!["elena".into(), "jordan".into()]),
                quote: None,
            },
            ChatMessage {
                id: "chat-3".into(),
                user_id: "u-jordan".into(),
                name: "Jordan".into(),
                text: "Approving the `git push` now so we can verify the Linux CI matrix.".into(),
                at: NOW_MS - 20_000,
                kind: None,
                mentions: None,
                quote: None,
            },
        ],
        notes: Some(NotesEvent {
            conversation_id: 101,
            text: "# Release Checklist — Rune Desktop\n- [x] Verify UTF-16 delta splicing on emoji & CJK\n- [x] Collapsible ActivityGroups with ANSI bash output\n- [ ] Approve `git push` & verify Linux + macOS builds\n- [ ] Review workspace keyboard focus ring".into(),
            rev: 4,
            by: Some("Elena".into()),
            at: Some(NOW_MS - 80_000),
        }),
        presence: vec![
            PresencePerson {
                id: "u-jordan".into(),
                name: "Jordan".into(),
                role: "owner".into(),
                tabs: 2,
                typing: None,
                away: Some(false),
            },
            PresencePerson {
                id: "u-elena".into(),
                name: "Elena".into(),
                role: "editor".into(),
                tabs: 1,
                typing: Some("chat".into()),
                away: Some(false),
            },
            PresencePerson {
                id: "u-marcus".into(),
                name: "Marcus".into(),
                role: "editor".into(),
                tabs: 1,
                typing: None,
                away: Some(false),
            },
        ],
        files: vec![
            "Cargo.toml".into(),
            "crates/pp-protocol/src/types.rs".into(),
            "crates/pp-state/src/lib.rs".into(),
            "crates/pp-state/src/themes.rs".into(),
            "crates/pp-state/src/state.rs".into(),
            "crates/pp-state/src/reducer.rs".into(),
            "crates/pp-state/src/commands.rs".into(),
            "crates/pp-state/src/demo.rs".into(),
            "crates/pp-desktop/src/main.rs".into(),
            "crates/pp-desktop/src/view/transcript.rs".into(),
            "crates/pp-desktop/src/view/composer.rs".into(),
        ],
        selected_file_path: Some("crates/pp-state/src/reducer.rs".into()),
        selected_file_view: Some(FileViewResponse {
            path: "crates/pp-state/src/reducer.rs".into(),
            display: "crates/pp-state/src/reducer.rs".into(),
            kind: "file".into(),
            size: 14_280,
            text: Some("pub fn apply_live_message_delta(blocks: &mut Vec<ClientBlock>, payload: &LiveMessagePayload) {\n    // ...\n}".into()),
            truncated: Some(false),
            entries: None,
        }),
        changes: Some(ChangesResponse {
            repo: Some(RepoMeta {
                root: "/home/user/Development/pi-pocket-rune".into(),
                branch: Some("feat/rune-renderer".into()),
                head: Some("9e84d10".into()),
            }),
            files: vec![
                ChangedFile {
                    path: "crates/pp-state/src/reducer.rs".into(),
                    kind: "modified".into(),
                    added: Some(42),
                    removed: Some(8),
                    by_pi: true,
                    version: None,
                },
                ChangedFile {
                    path: "crates/pp-state/src/themes.rs".into(),
                    kind: "modified".into(),
                    added: Some(118),
                    removed: Some(14),
                    by_pi: true,
                    version: None,
                },
                ChangedFile {
                    path: "crates/pp-desktop/src/view/transcript.rs".into(),
                    kind: "modified".into(),
                    added: Some(67),
                    removed: Some(21),
                    by_pi: true,
                    version: None,
                },
                ChangedFile {
                    path: "crates/pp-desktop/src/view/composer.rs".into(),
                    kind: "added".into(),
                    added: Some(95),
                    removed: Some(0),
                    by_pi: false,
                    version: None,
                },
            ],
            more: 0,
            pi_only: Vec::new(),
        }),
        selected_diff_path: Some("crates/pp-state/src/reducer.rs".into()),
        selected_diff_patch: Some(SAMPLE_DIFF_PATCH.into()),
        branches: Some(BranchesResponse {
            local: vec![
                LocalBranch {
                    name: "feat/rune-renderer".into(),
                    current: true,
                    subject: Some("Refactor SSE delta applier & ActivityGroup folding".into()),
                    at: None,
                    upstream: None,
                    worktree: None,
                },
                LocalBranch {
                    name: "main".into(),
                    current: false,
                    subject: Some("Initial workspace scaffold".into()),
                    at: None,
                    upstream: None,
                    worktree: None,
                },
                LocalBranch {
                    name: "fix/worktree-cleanup".into(),
                    current: false,
                    subject: Some("Prune orphaned worktree refs on archive".into()),
                    at: None,
                    upstream: None,
                    worktree: None,
                },
            ],
            changed: 2,
            head: None,
            remote: Vec::new(),
            more: 0,
        }),
        prompts: vec![
            PromptTemplate {
                name: "review-diff".into(),
                description: "Review all staged and unstaged changes for regressions".into(),
                argument_hint: Some("[focus-area]".into()),
                skill: Some(false),
            },
            PromptTemplate {
                name: "bench-render".into(),
                description: "Profile Rune frame time on a 200-entry transcript".into(),
                argument_hint: None,
                skill: Some(true),
            },
        ],
        ..RoomState::default()
    }
}

fn build_secondary_room() -> RoomState {
    let mut entries: HashMap<u64, ClientEntry> = HashMap::new();

    entries.insert(
        1,
        ClientEntry::User {
            id: 1,
            text: "Audit the Lancet Guard policy rules for `bash` and `edit` tools. Flag any command patterns that can bypass workspace write isolation.".into(),
            images: 0,
            from: Some("u-elena".into()),
            files: None,
            at: Some(NOW_MS - 210_000),
            presentation: None,
        },
    );

    entries.insert(
        2,
        ClientEntry::Assistant {
            id: 2,
            blocks: vec![
                ClientBlock::Thinking {
                    text: "Scanning Lancet Guard rule definitions and checking symlink / subshell escape patterns.".into(),
                    redacted: None,
                    partial: None,
                },
                ClientBlock::ToolCall {
                    id: "call_guard_1".into(),
                    name: "read".into(),
                    args: json!({ "path": "server/guard/rules.ts", "offset": 1, "limit": 80 }),
                    clipped: None,
                    partial: None,
                },
            ],
            stop_reason: Some("toolUse".into()),
            error: None,
            model: Some("claude-opus-4-6".into()),
            provider: Some("anthropic".into()),
            at: Some(NOW_MS - 180_000),
            partial: None,
        },
    );

    entries.insert(
        3,
        ClientEntry::ToolResult {
            id: 3,
            call_id: "call_guard_1".into(),
            name: "read".into(),
            text: "export const DEFAULT_RULES = [\n  { tool: 'bash', pattern: /git\\s+push/, action: 'ask' },\n  { tool: 'bash', pattern: /rm\\s+-rf/, action: 'ask' },\n];".into(),
            is_error: false,
            at: Some(NOW_MS - 175_000),
            details: None,
            clipped: None,
            images: None,
            partial: None,
        },
    );

    RoomState {
        header: ConversationHeader {
            id: 102,
            kind: "session".into(),
            title: "Audit Lancet approval rules".into(),
            cwd: "/home/user/Development/pi-pocket-server".into(),
            archived: false,
            pip: Some(false),
            parent: None,
            subagent_name: None,
            forked_from: None,
            spend: ConversationSpend {
                spent: 0.27,
                budget: Some(5.00),
            },
            worktree: None,
            worktree_released: None,
            in_repository: Some(true),
        },
        entries,
        entry_revs: HashMap::new(),
        entries_rev: 1,
        order: vec![1, 2, 3],
        live_blocks: vec![
            ClientBlock::Thinking {
                text: "Cross-checking `env -C` and `git -C` path overrides against the sandbox allowlist…".into(),
                redacted: None,
                partial: Some(true),
            },
            ClientBlock::Text {
                text: "Found 2 edge cases in `server/guard/rules.ts`:\n- `git -C /outside push` bypasses the simple `git push` regex\n- Symlink targets inside `.git/hooks` should trigger an approval prompt".into(),
            },
        ],
        live: ClientLiveUpdate {
            busy: true,
            generation: Some(LiveGeneration {
                attempt: 1,
                message: None,
                retry: None,
            }),
            tools: Vec::new(),
            compactions: Vec::new(),
            limit: None,
        },
        agent: AgentConfigView {
            model: Some(ModelRef {
                provider: "anthropic".into(),
                model_id: "claude-opus-4-6".into(),
            }),
            thinking_level: "high".into(),
            cwd: "/home/user/Development/pi-pocket-server".into(),
            instructions: None,
            available: true,
            model_name: Some("Claude Opus 4.6".into()),
            context_window: Some(200_000),
            reasoning: Some(true),
            images: Some(true),
            levels: Some(vec!["off".into(), "low".into(), "medium".into(), "high".into()]),
        },
        stats: ConversationStats {
            cost: 0.27,
            cache_rate: Some(0.92),
            context_tokens: Some(52_000),
            tokens_per_sec: Some(74.2),
            ttft_ms: Some(480),
            context_estimated: Some(false),
        },
        clients: 2,
        viewers: vec!["Jordan".into(), "Elena".into()],
        subagents: vec![
            SubagentSummary {
                conversation_id: 211,
                name: "symlink-fuzz".into(),
                status: "running".into(),
                model: Some("claude-sonnet-4-6".into()),
                waiting: Some(false),
                task: Some("Fuzzing relative path escapes in guard matcher".into()),
                busy: true,
                ..SubagentSummary::default()
            },
            SubagentSummary {
                conversation_id: 212,
                name: "shell-ast".into(),
                status: "running".into(),
                model: Some("claude-sonnet-4-6".into()),
                waiting: Some(false),
                task: Some("Checking command substitution and heredoc parsing".into()),
                busy: true,
                ..SubagentSummary::default()
            },
        ],
        branch: Some(BranchStatus::Branch {
            branch: "sec/lancet-v2".into(),
        }),
        ..RoomState::default()
    }
}

fn populate_home_base(state: &mut AppState) {
    *state = AppState::default();
    state.demo_mode = true;
    state.server_url = "http://127.0.0.1:4242".into();
    state.connection = ConnectionStatus::Connected {
        url: state.server_url.clone(),
    };
    state.connection_id = Some("conn-demo-desktop-01".into());
    state.rail_dest = RailDestination::Sessions;
    state.sidebar_tab = SidebarTab::Priority;
    state.show_session_tabs = false;
    state.inspector = InspectorTab::None;
    state.people_tab = PeopleTab::Chat;
    state.send_mode = SendMode::Steer;
    state.look = ThemeLook::Pocket;
    state.palette_index = 0;

    state.user = UserInfo {
        id: "u-jordan".into(),
        name: "Jordan".into(),
        role: "owner".into(),
        sessions: None,
    };

    state.users = vec![
        PersonSummary {
            id: "u-jordan".into(),
            name: "Jordan".into(),
            role: "owner".into(),
            avatar: None,
            online: true,
            last_seen: Some(NOW_MS),
            sessions: Some(vec![101, 102]),
        },
        PersonSummary {
            id: "u-elena".into(),
            name: "Elena".into(),
            role: "editor".into(),
            avatar: None,
            online: true,
            last_seen: Some(NOW_MS - 5_000),
            sessions: Some(vec![101, 102]),
        },
        PersonSummary {
            id: "u-marcus".into(),
            name: "Marcus".into(),
            role: "editor".into(),
            avatar: None,
            online: true,
            last_seen: Some(NOW_MS - 30_000),
            sessions: Some(vec![101, 103]),
        },
    ];

    state.models = vec![
        ModelSummary {
            provider: "anthropic".into(),
            id: "claude-opus-4-6".into(),
            name: "Claude Opus 4.6".into(),
            context_window: 200_000,
            reasoning: true,
            images: true,
            levels: vec!["off".into(), "low".into(), "medium".into(), "high".into()],
            scoped: Some(false),
            sign_in: Some(false),
        },
        ModelSummary {
            provider: "anthropic".into(),
            id: "claude-sonnet-4-6".into(),
            name: "Claude Sonnet 4.6".into(),
            context_window: 200_000,
            reasoning: true,
            images: true,
            levels: vec!["off".into(), "low".into(), "medium".into(), "high".into()],
            scoped: Some(false),
            sign_in: Some(false),
        },
        ModelSummary {
            provider: "openai".into(),
            id: "gpt-5.4".into(),
            name: "GPT-5.4".into(),
            context_window: 256_000,
            reasoning: true,
            images: true,
            levels: vec!["low".into(), "medium".into(), "high".into()],
            scoped: Some(false),
            sign_in: Some(false),
        },
        ModelSummary {
            provider: "google".into(),
            id: "gemini-2.5-pro".into(),
            name: "Gemini 2.5 Pro".into(),
            context_window: 1_000_000,
            reasoning: true,
            images: true,
            levels: vec!["off".into(), "medium".into(), "high".into()],
            scoped: Some(false),
            sign_in: Some(false),
        },
    ];

    state.guard = GuardStatus {
        available: true,
        enabled: true,
        ready: true,
        detail: Some("Lancet Guard active".into()),
        mode: Some("strict".into()),
        model: Some(json!({ "installed": true, "name": "lancet-v2" })),
        extra: HashMap::new(),
    };

    *state.server_meta = ServerMeta {
        pocket_version: Some(pp_protocol::compat::TESTED_SERVER_VERSION.into()),
        supervised: true,
        started_at: Some(NOW_MS - 7_200_000),
        home: Some("/home/user".into()),
        default_cwd: Some("/home/user/Development/pi-pocket-rune".into()),
        extensions: [
            "agent-teams",
            "antigravity",
            "artifacts",
            "ask-someone",
            "background",
            "browser",
            "design",
            "gallery",
            "goals",
            "memory",
            "pip",
            "plan",
            "schedules",
            "session-cleanup",
            "session-tags",
            "subagents",
            "things",
            "triggers",
        ]
        .map(|name| format!("pocket-{name}"))
        .to_vec(),
        build: Some("rune-desktop-preview".into()),
        reactions: vec!["🔥".into(), "✅".into(), "👀".into(), "🚀".into(), "❤️".into()],
        approval_rule: Some("ask-remote-and-destructive".into()),
        worktrees_enabled: true,
        pip: true,
        peeks: true,
        extra: HashMap::new(),
        ..ServerMeta::default()
    };

    state.folder_favorites = vec![
        "/home/user/Development/pi-pocket-rune".into(),
        "/home/user/Development/pi-pocket-server".into(),
        "/home/user/Development/rune-ui".into(),
    ];
    state.new_session_cwd = "/home/user/Development/pi-pocket-rune".into();
    state.usage_summary = Some("42% ctx · 89% cache · $1.84 today".into());

    let mut sub_102 = HashMap::new();
    sub_102.insert("running".into(), 2);
    sub_102.insert("done".into(), 1);

    let mut sub_103 = HashMap::new();
    sub_103.insert("running".into(), 1);

    // 7 realistic sessions across all 4 priority buckets:
    // - 1 Needs You (101: approval pending)
    // - 2 Working with subagents (102, 103)
    // - 2 Ready to Read (104, 105: ended_at > seen_at)
    // - 2 Quiet (106, 107: seen_at >= updated_at)
    state.sessions = vec![
        SessionListItem {
            id: 101,
            title: Some("Refactor SSE stream & Rune renderer".into()),
            cwd: "/home/user/Development/pi-pocket-rune".into(),
            created_at: NOW_MS - 3_600_000,
            updated_at: NOW_MS - 12_000,
            created_by: Some("Jordan".into()),
            busy: true,
            queued: Some(1),
            step: Some(SessionStep {
                text: "Waiting for Lancet approval on git push".into(),
                at: NOW_MS - 12_000,
                eta: None,
            }),
            approval: Some(SessionApprovalBrief {
                id: "appr-901".into(),
                conversation_id: 101,
                tool: "bash".into(),
                subject: "git push -u origin feat/rune-renderer".into(),
                reason: "Remote git push modifies shared origin branch".into(),
                requested_by: Some("claude-sonnet-4-6".into()),
                form: None,
                at: NOW_MS - 12_000,
                count: 1,
            }),
            model: Some("Claude Sonnet 4.6".into()),
            people: Some(vec![
                NamedPerson {
                    id: "u-jordan".into(),
                    name: "Jordan".into(),
                },
                NamedPerson {
                    id: "u-elena".into(),
                    name: "Elena".into(),
                },
                NamedPerson {
                    id: "u-marcus".into(),
                    name: "Marcus".into(),
                },
            ]),
            worktree: Some(SessionWorktree {
                path: Some("/home/user/Development/pi-pocket-rune".into()),
                branch: "feat/rune-renderer".into(),
                source: "main".into(),
            }),
            spend: Some(0.14),
            ..SessionListItem::default()
        },
        SessionListItem {
            id: 102,
            title: Some("Audit Lancet approval rules".into()),
            cwd: "/home/user/Development/pi-pocket-server".into(),
            created_at: NOW_MS - 2_800_000,
            updated_at: NOW_MS - 25_000,
            created_by: Some("Elena".into()),
            busy: true,
            step: Some(SessionStep {
                text: "Tracing symlink & git -C policy hooks…".into(),
                at: NOW_MS - 25_000,
                eta: Some(45),
            }),
            model: Some("Claude Opus 4.6".into()),
            subagents: Some(sub_102),
            people: Some(vec![
                NamedPerson {
                    id: "u-elena".into(),
                    name: "Elena".into(),
                },
                NamedPerson {
                    id: "u-jordan".into(),
                    name: "Jordan".into(),
                },
            ]),
            spend: Some(0.27),
            ..SessionListItem::default()
        },
        SessionListItem {
            id: 103,
            title: Some("Optimize glyph atlas packing".into()),
            cwd: "/home/user/Development/rune-ui".into(),
            created_at: NOW_MS - 2_200_000,
            updated_at: NOW_MS - 48_000,
            created_by: Some("Marcus".into()),
            busy: true,
            step: Some(SessionStep {
                text: "Benchmarking shelf allocator on CJK glyphs…".into(),
                at: NOW_MS - 48_000,
                eta: Some(90),
            }),
            model: Some("GPT-5.4".into()),
            subagents: Some(sub_103),
            spend: Some(0.19),
            ..SessionListItem::default()
        },
        SessionListItem {
            id: 104,
            title: Some("Add ANSI color parser for bash output".into()),
            cwd: "/home/user/Development/pi-pocket-rune".into(),
            created_at: NOW_MS - 5_400_000,
            updated_at: NOW_MS - 180_000,
            created_by: Some("Jordan".into()),
            ended_at: Some(NOW_MS - 180_000),
            model: Some("Claude Sonnet 4.6".into()),
            spend: Some(0.09),
            ..SessionListItem::default()
        },
        SessionListItem {
            id: 105,
            title: Some("Fix git worktree cleanup on fork".into()),
            cwd: "/home/user/Development/pi-pocket-server".into(),
            created_at: NOW_MS - 7_200_000,
            updated_at: NOW_MS - 420_000,
            created_by: Some("Elena".into()),
            ended_at: Some(NOW_MS - 420_000),
            model: Some("Gemini 2.5 Pro".into()),
            spend: Some(0.11),
            ..SessionListItem::default()
        },
        SessionListItem {
            id: 106,
            title: Some("Design keyboard shortcut cheat sheet".into()),
            cwd: "/home/user/Development/pi-pocket-rune".into(),
            created_at: NOW_MS - 14_400_000,
            updated_at: NOW_MS - 3_600_000,
            created_by: Some("Jordan".into()),
            ended_at: Some(NOW_MS - 3_600_000),
            model: Some("Claude Sonnet 4.6".into()),
            spend: Some(0.06),
            ..SessionListItem::default()
        },
        SessionListItem {
            id: 107,
            title: Some("Update Cargo workspace dev profiles".into()),
            cwd: "/home/user/Development/pi-pocket-rune".into(),
            created_at: NOW_MS - 28_800_000,
            updated_at: NOW_MS - 10_800_000,
            created_by: Some("Marcus".into()),
            ended_at: Some(NOW_MS - 10_800_000),
            model: Some("GPT-5.4".into()),
            spend: Some(0.04),
            ..SessionListItem::default()
        },
    ];

    // Mark 106 and 107 as seen (quiet), leave 104 and 105 unseen (ready_to_read)
    state.seen_at.insert(104, NOW_MS - 900_000);
    state.seen_at.insert(105, NOW_MS - 1_200_000);
    state.seen_at.insert(106, NOW_MS - 3_600_000);
    state.seen_at.insert(107, NOW_MS - 10_800_000);

    state.pin_session(101);
    state.pin_session(102);

    state.rooms.insert(101, build_primary_room());
    state.rooms.insert(102, build_secondary_room());

    state.peeks.insert(
        102,
        PeekSummary {
            conversation_id: 102,
            lines: vec![
                json!({ "kind": "thinking", "text": "Cross-checking git -C overrides..." }),
                json!({ "kind": "text", "text": "Found 2 edge cases in server/guard/rules.ts" }),
            ],
            agents: vec![
                json!({ "name": "symlink-fuzz", "status": "running" }),
                json!({ "name": "shell-ast", "status": "running" }),
            ],
            approvals: Vec::new(),
        },
    );
}

fn demo_linked_children_for_101() -> Vec<SessionListItem> {
    vec![
        SessionListItem {
            id: 301,
            title: Some("Verify Wayland HiDPI scale factors".into()),
            cwd: "/home/user/Development/pi-pocket-rune".into(),
            created_at: NOW_MS - 1_200_000,
            updated_at: NOW_MS - 30_000,
            created_by: Some("Jordan".into()),
            busy: true,
            waiting: true,
            linked_from: Some(LinkRef { id: 101 }),
            model: Some("Claude Sonnet 4.6".into()),
            approval: Some(SessionApprovalBrief {
                id: "appr-sub-301".into(),
                conversation_id: 301,
                tool: "bash".into(),
                subject: "psql --dry-run -f migrations/0042_indexes.sql".into(),
                reason: "Dry-run migration check against staging replica".into(),
                requested_by: Some("u-jordan".into()),
                form: None,
                at: NOW_MS - 30_000,
                count: 1,
            }),
            spend: Some(0.05),
            ..SessionListItem::default()
        },
        SessionListItem {
            id: 302,
            title: Some("Audit unified diff hunk alignment".into()),
            cwd: "/home/user/Development/pi-pocket-rune".into(),
            created_at: NOW_MS - 1_500_000,
            updated_at: NOW_MS - 90_000,
            created_by: Some("Jordan".into()),
            busy: true,
            linked_from: Some(LinkRef { id: 101 }),
            model: Some("GPT-5.4".into()),
            spend: Some(0.08),
            ..SessionListItem::default()
        },
        SessionListItem {
            id: 303,
            title: Some("Profile transcript scroll FPS".into()),
            cwd: "/home/user/Development/pi-pocket-rune".into(),
            created_at: NOW_MS - 2_100_000,
            updated_at: NOW_MS - 240_000,
            created_by: Some("Elena".into()),
            ended_at: Some(NOW_MS - 240_000),
            linked_from: Some(LinkRef { id: 101 }),
            model: Some("Claude Sonnet 4.6".into()),
            spend: Some(0.04),
            ..SessionListItem::default()
        },
        SessionListItem {
            id: 304,
            title: Some("Cross-check protocol camelCase fixtures".into()),
            cwd: "/home/user/Development/pi-pocket-rune".into(),
            created_at: NOW_MS - 2_900_000,
            updated_at: NOW_MS - 600_000,
            created_by: Some("Marcus".into()),
            ended_at: Some(NOW_MS - 600_000),
            linked_from: Some(LinkRef { id: 101 }),
            model: Some("Gemini 2.5 Pro".into()),
            spend: Some(0.03),
            ..SessionListItem::default()
        },
    ]
}

fn demo_subagents_board_entries() -> Vec<SubagentBoardEntry> {
    vec![
        SubagentBoardEntry {
            id: 101,
            name: "deploy-check".into(),
            conversation_id: 301,
            busy: true,
            waiting: Some(true),
            runs_on: Some(SubagentRunsOn {
                name: "Claude Sonnet 4.6".into(),
                thinking: Some("high".into()),
                other: false,
            }),
            asked: Some("Run database migration dry-run against staging replica".into()),
            asked_at: Some(NOW_MS - 45_000),
            approval: Some(SubagentApprovalBrief {
                tool: "bash".into(),
                subject: "psql --dry-run -f migrations/0042_indexes.sql".into(),
            }),
            ..SubagentBoardEntry::default()
        },
        SubagentBoardEntry {
            id: 101,
            name: "wayland-dpi".into(),
            conversation_id: 302,
            busy: false,
            failed: Some(true),
            dealt: false,
            runs_on: Some(SubagentRunsOn {
                name: "GPT-5.4".into(),
                thinking: Some("medium".into()),
                other: true,
            }),
            asked: Some("Verify fractional scaling on 1.5x Sway output".into()),
            asked_at: Some(NOW_MS - 320_000),
            answered_at: Some(NOW_MS - 190_000),
            error: Some("wl_output scale assertion failed: expected 150%, got 100%".into()),
            ..SubagentBoardEntry::default()
        },
        SubagentBoardEntry {
            id: 102,
            name: "symlink-fuzz".into(),
            conversation_id: 211,
            busy: true,
            runs_on: Some(SubagentRunsOn {
                name: "Claude Opus 4.6".into(),
                thinking: Some("high".into()),
                other: false,
            }),
            asked: Some("Fuzz relative path escapes in Lancet Guard matcher".into()),
            asked_at: Some(NOW_MS - 120_000),
            ..SubagentBoardEntry::default()
        },
        SubagentBoardEntry {
            id: 103,
            name: "glyph-bench".into(),
            conversation_id: 221,
            busy: true,
            runs_on: Some(SubagentRunsOn {
                name: "Gemini 2.5 Pro".into(),
                thinking: None,
                other: true,
            }),
            asked: Some("Profile shelf atlas packing across 12k CJK glyphs".into()),
            asked_at: Some(NOW_MS - 75_000),
            ..SubagentBoardEntry::default()
        },
        SubagentBoardEntry {
            id: 102,
            name: "legacy-ast".into(),
            conversation_id: 213,
            busy: false,
            stopped: Some(true),
            runs_on: Some(SubagentRunsOn {
                name: "Claude Sonnet 4.6".into(),
                thinking: Some("low".into()),
                other: false,
            }),
            asked: Some("Scan deprecated bash v1 parser rules".into()),
            asked_at: Some(NOW_MS - 900_000),
            answered_at: Some(NOW_MS - 640_000),
            ..SubagentBoardEntry::default()
        },
        SubagentBoardEntry {
            id: 101,
            name: "diff-renderer".into(),
            conversation_id: 202,
            busy: false,
            runs_on: Some(SubagentRunsOn {
                name: "GPT-5.4".into(),
                thinking: Some("medium".into()),
                other: true,
            }),
            asked: Some("Audit unified and split diff hunk gutter alignment".into()),
            asked_at: Some(NOW_MS - 1_500_000),
            answered_at: Some(NOW_MS - 1_100_000),
            ..SubagentBoardEntry::default()
        },
    ]
}

fn populate_boards_scene(state: &mut AppState) {
    populate_home_base(state);
    state.sidebar_tab = SidebarTab::Recent;
    state.active_session = Some(101);
    state.inspector = InspectorTab::None;

    // Spread older sessions across Yesterday and Earlier buckets for chronological Recent view.
    for sess in &mut state.sessions {
        match sess.id {
            105 => {
                sess.updated_at = NOW_MS - 95_000_000;
                sess.ended_at = Some(NOW_MS - 95_000_000);
            }
            106 => {
                sess.updated_at = NOW_MS - 115_000_000;
                sess.ended_at = Some(NOW_MS - 115_000_000);
            }
            107 => {
                sess.updated_at = NOW_MS - 520_000_000;
                sess.ended_at = Some(NOW_MS - 520_000_000);
            }
            _ => {}
        }
    }

    state.sessions.extend(demo_linked_children_for_101());
    state.expanded_families.insert(101);
    state.subagents_board = demo_subagents_board_entries();
}

fn populate_ask_scene(state: &mut AppState) {
    populate_home_base(state);
    state.active_session = Some(101);
    state.inspector = InspectorTab::None;

    state.sessions.extend(demo_linked_children_for_101());
    state.expanded_families.insert(101);

    if let Some(room) = state.rooms.get_mut(&101) {
        // Add a green-bordered `[background] Task 0001f7 ...` TASK ENDED card in the transcript.
        let bg_text = concat!(
            "[background] Task 0001f7 exited with code 0 after 14.2s.\n",
            "Command: `cargo test --workspace --no-fail-fast`\n",
            "<background-output>\n",
            "running 118 tests\n",
            "test result: ok. 118 passed; 0 failed; 0 ignored; finished in 2.31s\n",
            "</background-output>"
        );
        room.entries.insert(
            9,
            ClientEntry::User {
                id: 9,
                text: bg_text.into(),
                images: 0,
                from: None,
                files: None,
                at: Some(NOW_MS - 18_000),
                presentation: None,
            },
        );
        room.order.push(9);

        // Rich multi-question AskForm approval (`choices`, `multiple`, `other`) so AskCard renders live.
        let ask_form = AskForm {
            title: "Release & Verification Plan".into(),
            text: Some(
                "Before tagging `v0.15.0-rc1`, confirm the deployment target and verification gates."
                    .into(),
            ),
            submit: "Continue release".into(),
            fields: vec![
                AskField {
                    name: "target_env".into(),
                    label: "Where should we ship this preview build?".into(),
                    header: Some("Deployment Target".into()),
                    choices: Some(vec![
                        AskChoice {
                            label: "Staging canary".into(),
                            description: Some(
                                "Roll out to internal Linux & macOS testers first".into(),
                            ),
                        },
                        AskChoice {
                            label: "Nightly channel".into(),
                            description: Some(
                                "Publish signed artifacts to the public nightly feed".into(),
                            ),
                        },
                        AskChoice {
                            label: "Local bundle only".into(),
                            description: Some(
                                "Build release binaries without uploading".into(),
                            ),
                        },
                    ]),
                    multiple: false,
                    other: true,
                    secret: false,
                    placeholder: Some("Custom environment or channel…".into()),
                    autocomplete: None,
                },
                AskField {
                    name: "checks".into(),
                    label: "Which verification gates should run before tagging?".into(),
                    header: Some("Verification Gates".into()),
                    choices: Some(vec![
                        AskChoice {
                            label: "Headless screenshot diff".into(),
                            description: Some(
                                "Render all Rune demo scenes and verify zero duplicate keys".into(),
                            ),
                        },
                        AskChoice {
                            label: "Zero-warning clippy".into(),
                            description: Some(
                                "Enforce `cargo clippy --workspace --all-targets`".into(),
                            ),
                        },
                        AskChoice {
                            label: "Protocol fixture round-trip".into(),
                            description: Some(
                                "Validate SSE & REST serde schemas against server v0.14".into(),
                            ),
                        },
                    ]),
                    multiple: true,
                    other: true,
                    secret: false,
                    placeholder: Some("Additional check command…".into()),
                    autocomplete: None,
                },
                AskField {
                    name: "release_note".into(),
                    label: "Short changelog highlight".into(),
                    header: Some("Release Note".into()),
                    choices: None,
                    multiple: false,
                    other: false,
                    secret: false,
                    placeholder: Some("e.g. Zero-copy UTF-16 delta reducer & live TeamBar".into()),
                    autocomplete: None,
                },
            ],
        };

        let ask_form_val = serde_json::to_value(&ask_form).ok();
        room.approvals = vec![ApprovalRequest {
            id: "ask-902".into(),
            conversation_id: Some(101),
            tool: "ask".into(),
            subject: "Release & Verification Plan".into(),
            reason: "Confirm target environment and pre-tag checks".into(),
            command: None,
            requested_by: Some("u-jordan".into()),
            at: Some(NOW_MS - 8_000),
            form: ask_form_val,
            extra: HashMap::new(),
            ..ApprovalRequest::default()
        }];

        // Populate live subagents across all 4 states (working, waiting, failed, done) for unfolded TeamBar.
        room.subagents = vec![
            SubagentSummary {
                conversation_id: 201,
                name: "protocol-audit".into(),
                status: "working".into(),
                model: Some("claude-sonnet-4-6".into()),
                runs_on: Some(SubagentRunsOn {
                    name: "Claude Sonnet 4.6".into(),
                    thinking: Some("medium".into()),
                    other: false,
                }),
                waiting: Some(false),
                task: Some("Verify camelCase serde mappings against server schema".into()),
                asked: Some("Verify camelCase serde mappings against server schema".into()),
                asked_at: Some(NOW_MS - 80_000),
                busy: true,
                ..SubagentSummary::default()
            },
            SubagentSummary {
                conversation_id: 301,
                name: "deploy-check".into(),
                status: "waiting".into(),
                model: Some("claude-sonnet-4-6".into()),
                runs_on: Some(SubagentRunsOn {
                    name: "Claude Sonnet 4.6".into(),
                    thinking: Some("high".into()),
                    other: false,
                }),
                waiting: Some(true),
                busy: true,
                asked: Some("Run staging migration dry-run before release".into()),
                asked_at: Some(NOW_MS - 45_000),
                approval: Some(SubagentApprovalBrief {
                    tool: "bash".into(),
                    subject: "psql --dry-run -f migrations/0042_indexes.sql".into(),
                }),
                ..SubagentSummary::default()
            },
            SubagentSummary {
                conversation_id: 302,
                name: "wayland-dpi".into(),
                status: "failed".into(),
                model: Some("gpt-5.4".into()),
                runs_on: Some(SubagentRunsOn {
                    name: "GPT-5.4".into(),
                    thinking: Some("medium".into()),
                    other: true,
                }),
                failed: true,
                dealt: false,
                asked: Some("Verify fractional scaling on 1.5x Sway output".into()),
                asked_at: Some(NOW_MS - 320_000),
                answered_at: Some(NOW_MS - 190_000),
                error: Some("wl_output scale assertion failed: expected 150%, got 100%".into()),
                ..SubagentSummary::default()
            },
            SubagentSummary {
                conversation_id: 202,
                name: "diff-renderer".into(),
                status: "done".into(),
                model: Some("gpt-5.4".into()),
                runs_on: Some(SubagentRunsOn {
                    name: "GPT-5.4".into(),
                    thinking: Some("medium".into()),
                    other: true,
                }),
                waiting: Some(false),
                task: Some("Audit unified and split diff hunk gutter alignment".into()),
                asked: Some("Audit unified and split diff hunk gutter alignment".into()),
                asked_at: Some(NOW_MS - 500_000),
                answered_at: Some(NOW_MS - 210_000),
                ..SubagentSummary::default()
            },
        ];
    }
}

fn demo_surface_done() -> SurfaceView {
    let mut components = HashMap::new();
    components.insert(
        "root".into(),
        json!({
            "type": "Column",
            "gap": "m",
            "children": ["intro", "status", "scope"]
        }),
    );
    components.insert(
        "intro".into(),
        json!({
            "type": "Text",
            "style": "caption",
            "text": "Verified surface elevation, status ink darkening, and button contrast across all built-in palettes and Omarchy colors.toml."
        }),
    );
    components.insert(
        "status".into(),
        json!({
            "type": "Status",
            "state": "ok",
            "label": "Theme & contrast checks",
            "detail": "14 palettes + live Omarchy light/dark sync passed WCAG AA (>= 4.5:1)"
        }),
    );
    components.insert(
        "scope".into(),
        json!({
            "type": "ChoicePicker",
            "label": "Verified scope",
            "bind": "/scope",
            "options": ["Light & Lantern", "Tools & Surfaces", "All 14 palettes"]
        }),
    );

    SurfaceView {
        id: "surf-01-done".into(),
        title: "Pre-flight Theme & Contrast Audit".into(),
        status: "done".into(),
        who: "owner".into(),
        by: "pi".into(),
        call_id: String::new(),
        rev: 2,
        pv: 2,
        root: "root".into(),
        components,
        data: json!({ "scope": "All 14 palettes" }),
        computed: None,
        waiting: false,
        final_note: Some(json!(
            "Completed — all 14 palettes & Omarchy themes pass WCAG AA contrast"
        )),
        fallbacks: HashMap::new(),
        can: HashMap::new(),
    }
}

fn demo_surface_open() -> SurfaceView {
    let mut components = HashMap::new();
    components.insert(
        "root".into(),
        json!({
            "type": "Column",
            "gap": "m",
            "children": ["prompt", "target", "chk_wcag", "chk_surf", "div", "actions"]
        }),
    );
    components.insert(
        "prompt".into(),
        json!({
            "type": "Text",
            "text": "Pick the visual verification profile to capture before merging Pass 4."
        }),
    );
    components.insert(
        "target".into(),
        json!({
            "type": "ChoicePicker",
            "label": "Snapshot preset",
            "bind": "/target",
            "options": [
                { "value": "light", "label": "Light Mode + Diff" },
                { "value": "tools", "label": "Tools + Surfaces" },
                { "value": "matrix", "label": "Full Theme Matrix" }
            ]
        }),
    );
    components.insert(
        "chk_wcag".into(),
        json!({
            "type": "CheckBox",
            "label": "Enforce >= 4.5:1 WCAG AA contrast on brand & status pills",
            "bind": "/checks/wcag"
        }),
    );
    components.insert(
        "chk_surf".into(),
        json!({
            "type": "CheckBox",
            "label": "Capture open + done interactive Pocket Surface cards",
            "bind": "/checks/surfaces"
        }),
    );
    components.insert("div".into(), json!({ "type": "Divider" }));
    components.insert(
        "actions".into(),
        json!({
            "type": "Row",
            "gap": "s",
            "children": ["btn_run", "btn_preview", "btn_skip"]
        }),
    );
    components.insert(
        "btn_run".into(),
        json!({
            "type": "Button",
            "label": "Run visual audit",
            "style": "primary",
            "action": { "event": { "name": "run_audit" } }
        }),
    );
    components.insert(
        "btn_preview".into(),
        json!({
            "type": "Button",
            "label": "Preview locally",
            "style": "default",
            "action": { "event": { "name": "preview" } }
        }),
    );
    components.insert(
        "btn_skip".into(),
        json!({
            "type": "Button",
            "label": "Skip",
            "style": "danger",
            "action": { "event": { "name": "skip", "confirm": "Skip visual snapshot checks?" } }
        }),
    );

    let mut can = HashMap::new();
    for id in ["target", "chk_wcag", "chk_surf", "btn_run", "btn_preview", "btn_skip"] {
        can.insert(id.into(), true);
    }

    SurfaceView {
        id: "surf-02-open".into(),
        title: "Select Visual Verification Targets".into(),
        status: "open".into(),
        who: "owner".into(),
        by: "pi".into(),
        call_id: String::new(),
        rev: 1,
        pv: 1,
        root: "root".into(),
        components,
        data: json!({
            "target": "tools",
            "checks": {
                "wcag": true,
                "surfaces": true
            }
        }),
        computed: None,
        waiting: true,
        final_note: None,
        fallbacks: HashMap::new(),
        can,
    }
}

fn populate_light_scene(state: &mut AppState) {
    populate_home_base(state);
    state.palette_index = palette_by_id("pocket-light").map_or(1, |(idx, _)| idx);
    state.look = ThemeLook::Pocket;
    state.rail_dest = RailDestination::Sessions;
    state.active_session = Some(101);
    state.inspector = InspectorTab::Changes;
    state.diff_split = false;

    if let Some(room) = state.rooms.get_mut(&101) {
        room.live_blocks.clear();
        room.live.busy = false;
        room.live.tools.clear();
        room.approvals.clear();
        room.surfaces.insert("surf-02-open".into(), demo_surface_open());
    }
}

fn populate_tools_scene(state: &mut AppState) {
    populate_home_base(state);
    state.palette_index = palette_by_id("pocket-dark").map_or(0, |(idx, _)| idx);
    state.look = ThemeLook::Pocket;
    state.rail_dest = RailDestination::Tools;
    state.active_session = Some(101);
    state.inspector = InspectorTab::None;

    if let Some(room) = state.rooms.get_mut(&101) {
        room.live_blocks.clear();
        room.live.busy = false;
        room.live.tools.clear();
        room.approvals.clear();
        room.surfaces.insert("surf-01-done".into(), demo_surface_done());
        room.surfaces.insert("surf-02-open".into(), demo_surface_open());
    }
}

/// Populates `state` with rich, realistic Pi Pocket demo data for screenshot tests,
/// design iteration, and offline preview mode.
///
/// Supported scenes: `"home"`, `"chat"`, `"diff"`, `"people"`, `"launcher"`,
/// `"lantern"`, `"light"`, `"tools"`, `"connect"`, `"appearance"`, `"boards"`, `"ask"`.
pub fn apply_demo_scene(state: &mut AppState, scene: &str) {
    match scene.trim().to_ascii_lowercase().as_str() {
        "home" => {
            populate_home_base(state);
            state.active_session = None;
            state.inspector = InspectorTab::None;
        }
        "chat" => {
            populate_home_base(state);
            state.active_session = Some(101);
            state.inspector = InspectorTab::None;
        }
        "diff" => {
            populate_home_base(state);
            state.active_session = Some(101);
            state.inspector = InspectorTab::Changes;
            state.diff_split = false;
        }
        "people" => {
            populate_home_base(state);
            state.active_session = Some(101);
            state.inspector = InspectorTab::People;
            state.people_tab = PeopleTab::Chat;
        }
        "launcher" => {
            populate_home_base(state);
            state.active_session = Some(101);
            state.launcher_open = true;
            state.launcher_query.clear();
            state.launcher_selected = 0;
        }
        "lantern" => {
            populate_home_base(state);
            state.active_session = Some(101);
            state.look = ThemeLook::Lantern;
            state.palette_index = palette_by_id("lantern").map_or(2, |(idx, _)| idx);
        }
        "light" => {
            populate_light_scene(state);
        }
        "tools" => {
            populate_tools_scene(state);
        }
        "connect" => {
            *state = AppState::default();
            state.demo_mode = true;
            state.connection = ConnectionStatus::Disconnected;
            state.server_url = "http://127.0.0.1:8787".into();
            state.server_token = String::new();
            state.active_session = None;
            state.inspector = InspectorTab::None;
            state.active_modal = Some(ActiveModal::Connect);
        }
        "appearance" => {
            populate_home_base(state);
            state.active_session = Some(101);
            state.inspector = InspectorTab::None;
            state.active_modal = Some(ActiveModal::Appearance);
        }
        "boards" => {
            populate_boards_scene(state);
        }
        "ask" => {
            populate_ask_scene(state);
        }
        _ => {
            // Default fallback: rich active chat scene
            populate_home_base(state);
            state.active_session = Some(101);
            state.inspector = InspectorTab::None;
        }
    }
}
