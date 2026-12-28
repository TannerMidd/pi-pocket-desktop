use pp_protocol::types::{ConversationId, SessionListItem, SessionWorktree, WorktreeReleased};
use serde_json::Value;

use crate::paths::{recent_labels, short_path};
use crate::priority::Priority;
use crate::state::{AppState, InspectorTab, RoomState};
use crate::themes::{PALETTES, ThemeLook, ThinkingMode};

/// Definition of a slash command available from the message composer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SlashCommand {
    pub name: &'static str,
    pub args_hint: &'static str,
    pub description: &'static str,
}

/// Built-in Pi Pocket composer slash commands.
pub const SLASH_COMMANDS: &[SlashCommand] = &[
    SlashCommand {
        name: "plan",
        args_hint: "[on|off]",
        description: "Toggle read-only planning mode before editing files",
    },
    SlashCommand {
        name: "approve",
        args_hint: "",
        description: "Approve the active plan and start execution",
    },
    SlashCommand {
        name: "model",
        args_hint: "[name]",
        description: "Switch the session model or open the model picker",
    },
    SlashCommand {
        name: "think",
        args_hint: "<off|low|medium|high>",
        description: "Adjust model reasoning / thinking budget level",
    },
    SlashCommand {
        name: "compact",
        args_hint: "",
        description: "Summarize earlier turns to reclaim context window",
    },
    SlashCommand {
        name: "reset",
        args_hint: "",
        description: "Start a fresh context boundary in this session",
    },
    SlashCommand {
        name: "fork",
        args_hint: "[--worktree]",
        description: "Fork this conversation into a new branch or worktree",
    },
    SlashCommand {
        name: "branch",
        args_hint: "[name]",
        description: "Inspect or switch the session git branch",
    },
    SlashCommand {
        name: "changes",
        args_hint: "",
        description: "Open the git diff & modified files inspector",
    },
    SlashCommand {
        name: "files",
        args_hint: "[path]",
        description: "Browse files in the session workspace",
    },
    SlashCommand {
        name: "people",
        args_hint: "",
        description: "Open collaborators, side chat, notes, and pins",
    },
    SlashCommand {
        name: "theme",
        args_hint: "[name]",
        description: "Change the theme or the colors: a theme, an Omarchy palette, or desktop to follow yours",
    },
    SlashCommand {
        name: "new",
        args_hint: "[title]",
        description: "Create a new Pi Pocket session",
    },
    SlashCommand {
        name: "shell",
        args_hint: "<command>",
        description: "Run a local shell command inside the session cwd",
    },
    SlashCommand {
        name: "until",
        args_hint: "<command>",
        description: "Pi keeps going until a check passes, such as npm test (5 checks at most)",
    },
    SlashCommand {
        name: "goal",
        args_hint: "[command]",
        description: "Show the current goal, or keep going until a command passes",
    },
    SlashCommand {
        name: "watch",
        args_hint: "[PR number or URL]",
        description: "Watch this session's pull request: Pi fixes failed checks and answers reviews until it is merged",
    },
    SlashCommand {
        name: "turns",
        args_hint: "<take|yield|off>",
        description: "Manage collaborative turn-taking driver lock",
    },
    SlashCommand {
        name: "abort",
        args_hint: "",
        description: "Stop the currently running generation or tool call",
    },
    SlashCommand {
        name: "name",
        args_hint: "[title]",
        description: "Rename this session",
    },
    SlashCommand {
        name: "rename",
        args_hint: "[title]",
        description: "Rename the active conversation",
    },
    SlashCommand {
        name: "copy",
        args_hint: "",
        description: "Copy Pi's last reply",
    },
    SlashCommand {
        name: "session",
        args_hint: "",
        description: "Show the model, context use, and cost",
    },
    SlashCommand {
        name: "resume",
        args_hint: "",
        description: "Switch to another session",
    },
    SlashCommand {
        name: "login",
        args_hint: "",
        description: "Sign in to a model provider",
    },
    SlashCommand {
        name: "peek",
        args_hint: "",
        description: "Show or hide peek tiles: other sessions' live work beside this one",
    },
    SlashCommand {
        name: "archive",
        args_hint: "",
        description: "Archive or unarchive the active conversation",
    },
    SlashCommand {
        name: "shortcuts",
        args_hint: "",
        description: "Show keyboard shortcuts cheat sheet",
    },
    SlashCommand {
        name: "settings",
        args_hint: "",
        description: "Open server settings and model auto-compact thresholds",
    },
    SlashCommand {
        name: "extensions",
        args_hint: "",
        description: "Manage installed extensions, settings, and gallery",
    },
    SlashCommand {
        name: "providers",
        args_hint: "",
        description: "Configure model providers, API keys, OAuth, and custom endpoints",
    },
    SlashCommand {
        name: "usage",
        args_hint: "",
        description: "Inspect provider rate limits, usage windows, and session spend",
    },
    SlashCommand {
        name: "memory",
        args_hint: "",
        description: "View, add, or review pending agent memory lessons",
    },
    SlashCommand {
        name: "remember",
        args_hint: "<lesson>",
        description: "Keep a lesson for Pi in every session of this project",
    },
    SlashCommand {
        name: "schedule",
        args_hint: "<when> <message>",
        description: "Send Pi a message later or on repeat: in 2h …, tomorrow 9:00 …, every weekday 8:00 …",
    },
    SlashCommand {
        name: "background",
        args_hint: "",
        description: "Inspect running and finished background shell tasks",
    },
    SlashCommand {
        name: "artifacts",
        args_hint: "",
        description: "Browse and manage saved artifacts across sessions",
    },
    SlashCommand {
        name: "hooks",
        args_hint: "",
        description: "Configure webhook triggers and repository watches",
    },
    SlashCommand {
        name: "pip",
        args_hint: "",
        description: "Toggle the PiP sidekick assistant drawer",
    },
    SlashCommand {
        name: "browser",
        args_hint: "",
        description: "Open the embedded browser preview and console inspector",
    },
    SlashCommand {
        name: "instructions",
        args_hint: "",
        description: "Edit per-session custom instructions for the agent",
    },
    SlashCommand {
        name: "find",
        args_hint: "[query]",
        description: "Search messages and tool calls within the active transcript",
    },
    SlashCommand {
        name: "export",
        args_hint: "",
        description: "Export the active conversation transcript as Markdown",
    },
    SlashCommand {
        name: "invite",
        args_hint: "[role]",
        description: "Create a join link and QR code to invite someone or a device",
    },
    SlashCommand {
        name: "subagents",
        args_hint: "",
        description: "Open the subagents board and inspect active child agents",
    },
    SlashCommand {
        name: "running",
        args_hint: "",
        description: "Inspect all currently running sessions, tasks, and schedules",
    },
    SlashCommand {
        name: "tags",
        args_hint: "[tag]",
        description: "Manage or filter sessions by shared session tags",
    },
    SlashCommand {
        name: "cleanup",
        args_hint: "",
        description: "Review and clean up archived sessions and git worktrees",
    },
    SlashCommand {
        name: "updates",
        args_hint: "",
        description: "Check for and apply Pi Pocket server updates",
    },
    SlashCommand {
        name: "trust",
        args_hint: "",
        description: "Whether Pi trusts this project, for its own skills",
    },
    SlashCommand {
        name: "cwd",
        args_hint: "[folder]",
        description: "Change the working directory",
    },
];

/// Filters slash commands matching `prefix` (with or without leading `/`).
/// Prefix matches are ranked ahead of substring matches.
pub fn filter_slash_commands(prefix: &str) -> Vec<&'static SlashCommand> {
    let needle = prefix
        .trim()
        .strip_prefix('/')
        .unwrap_or(prefix.trim())
        .to_ascii_lowercase();

    if needle.is_empty() {
        return SLASH_COMMANDS.iter().collect();
    }

    let mut exact_prefix = Vec::new();
    let mut contains_match = Vec::new();

    for cmd in SLASH_COMMANDS {
        if cmd.name.starts_with(&needle) {
            exact_prefix.push(cmd);
        } else if cmd.name.contains(&needle)
            || cmd.description.to_ascii_lowercase().contains(&needle)
        {
            contains_match.push(cmd);
        }
    }

    exact_prefix.extend(contains_match);
    exact_prefix
}

/// Target payload executed when a `LauncherItem` is activated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LauncherItemKind {
    Action(&'static str),
    NewSessionInFolder(String),
    Session(ConversationId),
    Widget(String),
    Theme(usize),
    DynamicPalette(String),
    Look(ThemeLook),
    ServerLook(String),
}

impl LauncherItemKind {
    pub fn palette_id(&self) -> Option<&str> {
        match self {
            Self::Theme(idx) => PALETTES.get(*idx).map(|p| p.id),
            Self::DynamicPalette(id) => Some(id),
            _ => None,
        }
    }

    pub fn look_id(&self) -> Option<&str> {
        match self {
            Self::Look(look) => Some(look.id()),
            Self::ServerLook(id) => Some(id),
            _ => None,
        }
    }
}

/// A single selectable row inside the `Mod+K` Command Palette / Launcher.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LauncherItem {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub badge: String,
    pub kind: LauncherItemKind,
}

struct DynamicAction {
    item: LauncherItem,
    keywords: &'static str,
}

fn is_workspace_uri(cwd: &str) -> bool {
    let Some((scheme, _)) = cwd.split_once("://") else {
        return false;
    };
    let mut chars = scheme.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    first.is_ascii_alphabetic()
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-'))
}

fn active_cwd<'a>(
    room: Option<&'a RoomState>,
    session_entry: Option<&'a SessionListItem>,
) -> Option<&'a str> {
    room.map(|r| r.agent.cwd.as_str())
        .filter(|s| !s.is_empty())
        .or_else(|| room.map(|r| r.header.cwd.as_str()).filter(|s| !s.is_empty()))
        .or_else(|| {
            session_entry
                .map(|s| s.cwd.as_str())
                .filter(|s| !s.is_empty())
        })
}

fn active_released_worktree<'a>(
    room: Option<&'a RoomState>,
    session_entry: Option<&'a SessionListItem>,
) -> Option<&'a WorktreeReleased> {
    room.and_then(|r| r.header.worktree_released.as_ref())
        .or_else(|| session_entry.and_then(|s| s.worktree_released.as_ref()))
}

fn active_worktree<'a>(
    room: Option<&'a RoomState>,
    session_entry: Option<&'a SessionListItem>,
) -> Option<&'a SessionWorktree> {
    room.and_then(|r| r.header.worktree.as_ref())
        .or_else(|| session_entry.and_then(|s| s.worktree.as_ref()))
}

fn push_action(
    out: &mut Vec<DynamicAction>,
    id: &'static str,
    title: impl Into<String>,
    subtitle: impl Into<String>,
    keywords: &'static str,
    badge: impl Into<String>,
) {
    out.push(DynamicAction {
        item: LauncherItem {
            id: format!("action:{id}"),
            title: title.into(),
            subtitle: subtitle.into(),
            badge: badge.into(),
            kind: LauncherItemKind::Action(id),
        },
        keywords,
    });
}

/// Builds the context-aware launcher actions matching `pi-pocket/web/launcher.js:139-649`.
fn launcher_action_entries(state: &AppState) -> Vec<DynamicAction> {
    let conversation_id = state.active_session;
    let has_conversation = conversation_id.is_some();
    let room = state.active_room();
    let session_entry = state.active_session_item();
    let is_session = has_conversation
        && room.is_none_or(|r| r.header.kind.is_empty() || r.header.kind == "session");

    let can_steer = !state.user.role.eq_ignore_ascii_case("viewer");
    let is_owner = state.user.role.eq_ignore_ascii_case("owner");
    let scoped = state.user.sessions.is_some();
    let can_start = can_steer && !scoped;
    let collab = state
        .server_meta
        .extra
        .get("collab")
        .and_then(Value::as_u64)
        .unwrap_or(0)
        >= 2;
    let driving = room.is_none_or(|r| {
        !r.turns.on || r.turns.driver.as_deref() == Some(state.user.id.as_str())
    });
    let can_toggle_turns = can_steer
        && room.is_some_and(|r| {
            !r.turns.on
                || r.turns.driver.as_deref() == Some(state.user.id.as_str())
                || is_owner
                || r.turns.driver.is_none()
                || r.turns
                    .driver
                    .as_deref()
                    .is_none_or(|d| !r.presence.iter().any(|p| p.id == d))
        });

    let home = state.server_meta.home.as_deref();
    let here = if has_conversation {
        active_cwd(room, session_entry)
    } else {
        None
    };
    let released_worktree = if has_conversation {
        active_released_worktree(room, session_entry)
    } else {
        None
    };
    let released = released_worktree.is_some();
    let worktree = if has_conversation {
        active_worktree(room, session_entry)
    } else {
        None
    };
    let is_archived = room.is_some_and(|r| r.header.archived)
        || session_entry.is_some_and(SessionListItem::is_archived);
    let is_pip = room.is_some_and(|r| r.header.pip == Some(true));
    let has_unread =
        session_entry.is_some_and(|se| !se.is_archived() && Priority::new(state).unread(se));

    let files_available =
        has_conversation && can_steer && !released && !here.is_some_and(is_workspace_uri);
    let branch_status = room.and_then(|r| r.branch.as_ref());
    let branch_available =
        has_conversation && can_steer && !released && branch_status.is_some();
    let browser_available = has_conversation && state.feature_on("browser");
    let plan_available = is_session && can_steer && state.feature_on("plan");
    let schedules_available = is_session && state.feature_on("schedules");
    let memory_available = has_conversation && state.feature_on("memory");
    let triggers_on = state.feature_on("triggers");
    let watch_available = is_session
        && !is_pip
        && !released
        && triggers_on
        && can_steer
        && !room.is_some_and(|r| r.watch.as_ref().is_some_and(|w| w.status == "watching"));
    let trust_available = has_conversation && is_owner && !released;
    let pip_available = state.server_meta.pip;
    let gallery_available = is_owner && state.feature_on("gallery");
    let model_refresh_available = is_owner
        && state
            .server_meta
            .extra
            .get("refreshModels")
            .and_then(Value::as_bool)
            .unwrap_or(true);

    let mut out = Vec::with_capacity(48 + state.folder_favorites.len());

    if can_start {
        push_action(
            &mut out,
            "new-session",
            "New session",
            "Start a conversation in a folder or git worktree",
            "folder worktree",
            "Alt N",
        );
    }

    if can_start
        && let Some(dir) = here
        && !released
    {
        push_action(
            &mut out,
            "new-session-here",
            "New session here",
            short_path(dir, home),
            "in this folder",
            "",
        );
    }

    if is_owner {
        push_action(
            &mut out,
            "pi-sessions",
            "Continue a Pi session",
            "from Pi in the terminal",
            "import cli terminal",
            "",
        );
    }

    if has_conversation {
        push_action(
            &mut out,
            "go-home",
            "All sessions",
            "home",
            "overview launchpad",
            "",
        );
    }

    push_action(
        &mut out,
        "toggle-sidebar",
        if state.sidebar_folded {
            "Unfold the sidebar"
        } else {
            "Fold the sidebar"
        },
        "",
        "toggle sidebar sessions list",
        "Mod+B",
    );

    push_action(
        &mut out,
        "appearance",
        "Appearance",
        "theme, layout, display",
        "colors tiling motion text size thinking reply speed",
        "",
    );

    push_action(
        &mut out,
        "toggle-peeks",
        if state.inspector == InspectorTab::Peeks {
            "Hide peek tiles"
        } else {
            "Show peek tiles"
        },
        "other sessions beside this one",
        "peeks live",
        "Alt P",
    );

    push_action(
        &mut out,
        "toggle-thinking",
        if state.thinking_mode == ThinkingMode::Off {
            "Show thinking"
        } else {
            "Hide thinking"
        },
        "thoughts folded or open",
        "thoughts reasoning",
        "Alt T",
    );

    if has_conversation && can_steer {
        push_action(
            &mut out,
            "switch-model",
            "Switch model",
            "",
            "model provider reasoning",
            "Mod+M",
        );
    }

    if is_owner {
        push_action(
            &mut out,
            "default-model",
            "Default model",
            "fallback for new sessions",
            "owner project global",
            "",
        );
    }

    if browser_available {
        push_action(
            &mut out,
            "toggle-browser",
            if state.inspector == InspectorTab::Browser {
                "Close the browser"
            } else {
                "Open the browser"
            },
            "",
            "pages web preview",
            "Alt B",
        );
    }

    if has_conversation {
        push_action(
            &mut out,
            "session-artifacts",
            "Artifacts",
            "",
            "outputs html markdown svg",
            "",
        );
    }

    push_action(
        &mut out,
        "artifacts",
        "All artifacts",
        "across sessions",
        "outputs html markdown svg",
        "",
    );

    push_action(
        &mut out,
        "widgets",
        "All widgets",
        "across sessions",
        "library reusable html create share",
        "",
    );

    if files_available {
        push_action(
            &mut out,
            "open-files",
            if state.inspector == InspectorTab::Files {
                "Close the files"
            } else {
                "Files"
            },
            "",
            "browse folder workspace",
            "Alt E",
        );
        push_action(
            &mut out,
            "open-changes",
            "Changes",
            "",
            "diff review git",
            "",
        );
    }

    if branch_available
        && let Some(head) = branch_status
    {
        push_action(
            &mut out,
            "branch-picker",
            "Switch branch",
            format!("on {}", head.label()),
            "git branch checkout",
            "",
        );
    }

    if has_conversation && collab {
        push_action(
            &mut out,
            "chat-people",
            "Chat with people here",
            "",
            "people collaborators side chat notes pins",
            "",
        );
    }

    if has_conversation {
        push_action(
            &mut out,
            "find",
            "Find in this session",
            "",
            "search messages transcript",
            "Mod+F",
        );
    }

    if has_conversation && collab && can_toggle_turns {
        let turns_on = room.is_some_and(|r| r.turns.on);
        push_action(
            &mut out,
            "toggle-turns",
            if turns_on {
                "Turn off take turns"
            } else {
                "Take turns"
            },
            if turns_on {
                "anyone here can send to Pi again"
            } else {
                "one person drives Pi at a time"
            },
            "driver lock",
            "",
        );
    }

    if is_session && can_steer {
        push_action(
            &mut out,
            "rename-session",
            "Rename session",
            "",
            "title name",
            "",
        );
    }

    if is_session && can_start && !released {
        push_action(
            &mut out,
            "fork-session",
            "Fork session",
            "up to the last reply",
            "branch parallel",
            "",
        );
    }

    if plan_available {
        let plan_on = room
            .and_then(|r| r.plan.as_ref())
            .is_some_and(|p| p.on);
        push_action(
            &mut out,
            "toggle-plan",
            if plan_on {
                "Turn plan mode off"
            } else {
                "Turn plan mode on"
            },
            "Pi proposes, changes nothing",
            "plan",
            "",
        );
    }

    if is_session
        && let Some(cid) = conversation_id
    {
        let pinned = state.pinned_sessions.contains(&cid);
        push_action(
            &mut out,
            "toggle-pin",
            if pinned {
                "Unpin from the top"
            } else {
                "Pin to the top"
            },
            "this app",
            "pin anchor",
            "",
        );
    }

    if has_unread {
        push_action(
            &mut out,
            "mark-read",
            "Mark read",
            "this app",
            "read seen",
            "",
        );
    } else if is_session {
        push_action(
            &mut out,
            "mark-unread",
            "Mark unread",
            "this app",
            "unread",
            "",
        );
    }

    if !released
        && let Some(wt) = worktree
        && can_steer
    {
        push_action(
            &mut out,
            "worktree-info",
            "Worktree",
            wt.branch.clone(),
            "git branch",
            "",
        );
    } else if let Some(rel) = released_worktree
        && can_steer
    {
        push_action(
            &mut out,
            "worktree-info",
            "Worktree",
            format!("released · {}", rel.branch),
            "git branch released",
            "",
        );
    } else if has_conversation && can_steer && driving && !scoped && !released {
        push_action(
            &mut out,
            "change-cwd",
            "Working directory",
            here.map(|dir| short_path(dir, home)).unwrap_or_default(),
            "folder cwd",
            "",
        );
    }

    if trust_available {
        push_action(
            &mut out,
            "trust",
            "Project trust",
            "the project's own skills and model settings",
            "skills workspace",
            "",
        );
    }

    if is_session && can_steer && driving {
        let has_instructions = room
            .and_then(|r| r.agent.instructions.as_deref())
            .is_some_and(|s| !s.trim().is_empty());
        push_action(
            &mut out,
            "session-instructions",
            "Instructions for Pi",
            if has_instructions { "on" } else { "none" },
            "prompt system",
            "",
        );
    }

    if has_conversation && can_steer && driving {
        push_action(
            &mut out,
            "compact-custom",
            "Compact context",
            "summarize older messages",
            "compact summarize",
            "",
        );
        push_action(
            &mut out,
            "reset-handoff",
            "New context",
            "Pi starts fresh; history stays",
            "reset clear handoff",
            "",
        );
    }

    if memory_available {
        push_action(
            &mut out,
            "memory",
            "Memory",
            "lessons Pi keeps across sessions",
            "remember lessons",
            "",
        );
    }

    if watch_available {
        push_action(
            &mut out,
            "watch-pr",
            "Watch pull request",
            "fix CI, answer reviews",
            "github pr",
            "",
        );
    }

    if has_conversation {
        push_action(
            &mut out,
            "export-markdown",
            "Export as Markdown",
            "the whole history",
            "download export md",
            "",
        );
    }

    if schedules_available {
        push_action(
            &mut out,
            "schedules",
            "Scheduled messages",
            "",
            "schedule recurring cron",
            "",
        );
    }

    if has_conversation && !state.server_url.trim().is_empty() {
        push_action(
            &mut out,
            "copy-session-link",
            "Copy link to this session",
            "",
            "url share",
            "",
        );
    }

    if let Some(dir) = here {
        push_action(
            &mut out,
            "copy-folder-path",
            "Copy folder path",
            short_path(dir, home),
            "cwd directory",
            "",
        );
    }

    if has_conversation {
        push_action(
            &mut out,
            "session-menu",
            "Session menu",
            "",
            "menu more",
            "",
        );
    }

    if is_session && can_steer {
        push_action(
            &mut out,
            "toggle-archive",
            if is_archived {
                "Unarchive session"
            } else {
                "Archive session"
            },
            "",
            "archive restore",
            "",
        );
    }

    if pip_available {
        push_action(
            &mut out,
            "toggle-pip",
            "Ask PiP",
            "your assistant",
            "pip assistant",
            "Alt A",
        );
    }

    push_action(
        &mut out,
        "running-board",
        "Running now",
        "active runs and schedules",
        "running board tasks",
        "",
    );

    if is_session {
        push_action(
            &mut out,
            "background",
            "Background",
            "running commands",
            "jobs shell tasks",
            "",
        );
    }

    push_action(
        &mut out,
        "subagents-board",
        "Subagents",
        "across sessions",
        "subagents board workers",
        "",
    );

    if triggers_on && can_steer {
        push_action(
            &mut out,
            "hooks",
            "Webhooks and watches",
            "",
            "github hooks triggers watch pull request",
            "",
        );
    }

    let relay_available = is_owner
        && (state
            .server_meta
            .ui
            .iter()
            .any(|m| m.module == "pocket-relay")
            || state.feature_on("relay"));
    if relay_available {
        push_action(
            &mut out,
            "relay",
            "Relay",
            "Bring messages from Discord, Telegram, Slack, and more into a session",
            "relay connector discord telegram slack matrix rss bot",
            "",
        );
    }

    let sandbox_available = is_owner
        && (state
            .server_meta
            .ui
            .iter()
            .any(|m| m.module == "gondolin")
            || (!state.server_meta.extensions.is_empty() && state.feature_on("gondolin")));
    if sandbox_available {
        push_action(
            &mut out,
            "sandbox",
            "Sandbox (Gondolin)",
            "Create or manage isolated Gondolin micro-VM sandboxes",
            "sandbox gondolin vm isolated diff",
            "",
        );
    }

    if is_owner {
        push_action(
            &mut out,
            "providers",
            "Providers",
            "",
            "sign in api key models",
            "",
        );
        let wt_detail = if !state.server_meta.worktrees_enabled {
            "new worktrees off".to_string()
        } else if !state.workers_available() {
            "new worktrees on".to_string()
        } else if !state.server_meta.worktree_cleanup_on_complete {
            "new worktrees on · worker cleanup off".to_string()
        } else if state.server_meta.worktree_cleanup_delay_hours > 0 {
            format!(
                "new worktrees on · release after {}h",
                state.server_meta.worktree_cleanup_delay_hours
            )
        } else {
            "allow new worktrees and worker cleanup".to_string()
        };
        push_action(
            &mut out,
            "set-up-features",
            "Set up features",
            "",
            "walkthrough onboarding welcome turn on off extensions",
            "",
        );
        push_action(
            &mut out,
            "worktree-settings",
            "Worktrees",
            wt_detail,
            "git worktree settings allow cleanup release",
            "",
        );
        push_action(
            &mut out,
            "cleanup",
            "Clean up Archived Sessions",
            "Reclaim disk space and remove stale git worktrees",
            "archive worktrees disk space remove",
            "",
        );
    }

    if model_refresh_available {
        push_action(
            &mut out,
            "refresh-models",
            "Refresh models",
            "",
            "reload providers",
            "",
        );
    }

    push_action(
        &mut out,
        "extensions",
        "Extensions",
        "",
        "modules drop-ins",
        "",
    );

    if gallery_available {
        push_action(
            &mut out,
            "find-extensions",
            "Find extensions",
            "",
            "gallery browse install drop-ins",
            "",
        );
    }

    push_action(
        &mut out,
        "usage-spend",
        "Spend",
        "",
        "usage cost budget rate limits",
        "",
    );

    if collab {
        push_action(
            &mut out,
            "people-manage",
            "People and invites",
            "",
            "users roles collaborators",
            "",
        );
    } else {
        push_action(
            &mut out,
            "invite",
            "Sign in another device",
            "",
            "invite join qr",
            "",
        );
    }

    push_action(
        &mut out,
        "shortcuts",
        "Keyboard shortcuts",
        "",
        "hotkeys keys",
        "?",
    );

    if is_owner && state.server_meta.supervised {
        push_action(
            &mut out,
            "restart-server",
            "Restart server",
            "running work resumes",
            "reboot reload",
            "",
        );
    }

    // Desktop-specific actions kept discoverable in the palette
    if has_conversation {
        push_action(
            &mut out,
            "context-info",
            "Context & Usage Details",
            "Inspect token budget, cache hit rate, and spend",
            "tokens stats",
            "",
        );
    }

    push_action(
        &mut out,
        "settings",
        "Settings & Auto-Compact",
        "Configure server settings, worktrees, and per-model auto-compact",
        "auto-compact server guard",
        "",
    );

    push_action(
        &mut out,
        "connect",
        "Connect to Server",
        "Configure Pi Pocket server URL and access key",
        "server url token",
        "",
    );

    // Last: favorite folders (web/launcher.js:627-639), up to 100
    if can_start && !state.folder_favorites.is_empty() {
        let favs = &state.folder_favorites[..state.folder_favorites.len().min(100)];
        let names = recent_labels(favs, home);
        for (path, label) in favs.iter().zip(names) {
            out.push(DynamicAction {
                item: LauncherItem {
                    id: format!("action:new-favorite:{path}"),
                    title: format!("New session in {label}"),
                    subtitle: short_path(path, home),
                    badge: String::new(),
                    kind: LauncherItemKind::NewSessionInFolder(path.clone()),
                },
                keywords: "favorite folder",
            });
        }
    }

    out.retain(|entry| match entry.item.kind {
        LauncherItemKind::Action(id) => state.action_available(id),
        _ => true,
    });
    out
}

fn score_action(entry: &DynamicAction, q: &str) -> Option<i32> {
    let s_title = fuzzy_score(&entry.item.title, q);
    let s_sub = fuzzy_score(&entry.item.subtitle, q).map(|s| s - 80);
    let s_kw = fuzzy_score(entry.keywords, q).map(|s| s - 95);
    [s_title, s_sub, s_kw].into_iter().flatten().max()
}

/// Lightweight fuzzy match scorer returning `Some(score)` if every character of `query`
/// appears in order inside `haystack`, rewarding exact prefixes and word boundaries.
fn fuzzy_score(haystack: &str, query: &str) -> Option<i32> {
    if query.is_empty() {
        return Some(0);
    }
    let hay = haystack.to_ascii_lowercase();
    let q = query.to_ascii_lowercase();

    if hay == q {
        return Some(1000);
    }
    if hay.starts_with(&q) {
        return Some(800 - (hay.len() as i32).min(200));
    }
    if let Some(pos) = hay.find(&q) {
        let boundary_bonus = if pos == 0
            || hay
                .as_bytes()
                .get(pos.saturating_sub(1))
                .is_some_and(|b| matches!(b, b' ' | b'-' | b'_' | b'/' | b'.'))
        {
            120
        } else {
            0
        };
        return Some(500 + boundary_bonus - (pos as i32).min(200));
    }

    // Subsequence match
    let mut score = 100i32;
    let mut prev_match: Option<usize> = None;
    let mut hay_chars = hay.char_indices().peekable();

    for qc in q.chars() {
        let mut found = None;
        for (idx, hc) in hay_chars.by_ref() {
            if hc == qc {
                found = Some(idx);
                break;
            }
        }
        let idx = found?;
        if let Some(prev) = prev_match {
            if idx == prev + 1 {
                score += 25;
            } else {
                score -= ((idx - prev) as i32).min(15);
            }
        } else if idx == 0 {
            score += 30;
        }
        prev_match = Some(idx);
    }

    Some(score.max(1))
}

fn tag_score(state: &AppState, id: ConversationId, query: &str) -> Option<i32> {
    state
        .session_tags
        .get(&id)?
        .iter()
        .filter_map(|tag| fuzzy_score(tag, query))
        .max()
        .map(|score| score - 70)
}

fn session_to_item(state: &AppState, id: ConversationId) -> Option<LauncherItem> {
    let session = state.session_by_id(id)?;
    let status = if session.approval.is_some() {
        "Approval"
    } else if session.is_failed() {
        "Failed"
    } else if session.busy {
        "Working"
    } else if session.is_archived() {
        "Archived"
    } else {
        "Session"
    };
    let folder = session.folder_basename();
    let subtitle = match session.model.as_deref() {
        Some(model) if !model.is_empty() => format!("{folder} · {model}"),
        _ => folder.to_string(),
    };
    Some(LauncherItem {
        id: format!("session:{id}"),
        title: session.display_title().to_string(),
        subtitle,
        badge: status.to_string(),
        kind: LauncherItemKind::Session(id),
    })
}

fn look_to_item(state: &AppState, look: ThemeLook) -> LauncherItem {
    let badge = if state.look == look {
        "Active Look"
    } else {
        "Look"
    };
    LauncherItem {
        id: format!("look:{}", look.id()),
        title: format!("{} Look", look.label()),
        subtitle: look.description().to_string(),
        badge: badge.to_string(),
        kind: LauncherItemKind::Look(look),
    }
}

fn palette_to_item(state: &AppState, idx: usize) -> LauncherItem {
    let p = &PALETTES[idx];
    let badge = if state.palette_index == idx {
        "Active"
    } else {
        ""
    };
    LauncherItem {
        id: format!("theme:{}", p.id),
        title: p.name.to_string(),
        subtitle: if p.is_light {
            "light".to_string()
        } else {
            "dark".to_string()
        },
        badge: badge.to_string(),
        kind: LauncherItemKind::Theme(idx),
    }
}

fn builtin_looks(state: &AppState) -> impl Iterator<Item = LauncherItem> + '_ {
    ThemeLook::ALL.iter().copied().filter_map(|look| {
        let theme = state
            .server_themes
            .as_deref()
            .unwrap_or_default()
            .iter()
            .find(|theme| theme.id == look.id());
        if look == ThemeLook::Lantern && theme.is_some_and(|t| !t.usable) {
            return None;
        }
        let mut item = look_to_item(state, look);
        if let Some(theme) = theme.filter(|t| t.usable) {
            item.title = format!("{} Look", theme.display_name());
        }
        Some(item)
    })
}

fn score_themes(state: &AppState, query: &str, scoped: bool, items: &mut Vec<(i32, LauncherItem)>) {
    let mut add = |item: LauncherItem| {
        let look = item.kind.look_id();
        let Some(id) = look.or_else(|| item.kind.palette_id()) else {
            return;
        };
        let bonus = match (scoped, look.is_some()) {
            (true, true) => 50,
            (false, false) => -10,
            _ => 0,
        };
        if let Some(score) = fuzzy_score(&item.title, query)
            .into_iter()
            .chain(fuzzy_score(id, query))
            .chain(fuzzy_score(&format!("theme {} {id}", item.title), query))
            .max()
        {
            items.push((score + bonus, item));
        }
    };
    let themes = state.server_themes.as_deref().unwrap_or_default();
    for item in builtin_looks(state) {
        add(item);
    }
    for theme in themes {
        if theme.usable && !theme.css.is_empty() && ThemeLook::from_id(&theme.id).is_none() {
            add(LauncherItem {
                id: format!("look:{}", theme.id),
                title: format!("{} Look", theme.display_name()),
                subtitle: theme
                    .description
                    .clone()
                    .unwrap_or_else(|| theme.id.clone()),
                badge: String::new(),
                kind: LauncherItemKind::ServerLook(theme.id.clone()),
            });
        }
    }
    if let Some(desktop) = &state.desktop_theme {
        add(LauncherItem {
            id: "theme:desktop".into(),
            title: format!("Desktop · {}", desktop.name),
            subtitle: "Follows your Omarchy theme".into(),
            badge: String::new(),
            kind: LauncherItemKind::DynamicPalette("desktop".into()),
        });
    }
    for idx in 0..PALETTES.len() {
        add(palette_to_item(state, idx));
    }
    for theme in themes {
        for id in theme.palette_ids() {
            if id == "desktop" || crate::themes::palette_by_id(&id).is_some() {
                continue;
            }
            let name = theme.display_name();
            let title = match crate::themes::split_palette_id(&id).and_then(|(_, h)| h.suffix()) {
                Some(half) => format!("{name} · {half}"),
                None => name.to_string(),
            };
            add(LauncherItem {
                id: format!("theme:{id}"),
                title,
                subtitle: if theme.is_pair() && id == theme.id {
                    "Auto"
                } else {
                    "Colors"
                }
                .into(),
                badge: String::new(),
                kind: LauncherItemKind::DynamicPalette(id),
            });
        }
    }
}

/// Queries the Command Palette (`Mod+K`) launcher with prefix filtering:
/// - `>` searches desktop actions
/// - `@` searches sessions
/// - `#` searches visual looks & color palettes
/// - No prefix performs a unified fuzzy search across actions, sessions, looks, and palettes.
pub fn query_launcher(state: &AppState, query: &str) -> Vec<LauncherItem> {
    query_launcher_with_widgets(state, query, std::iter::empty())
}

/// Widgets participate in unified search only. A favorite also appears in the empty overview.
pub fn query_launcher_with_widgets<'a>(
    state: &AppState,
    query: &str,
    widgets: impl Iterator<Item = (&'a crate::WidgetShortcut, bool)>,
) -> Vec<LauncherItem> {
    let trimmed = query.trim();

    if let Some(rest) = trimmed.strip_prefix('>') {
        let q = rest.trim();
        let actions = launcher_action_entries(state);
        if q.is_empty() {
            return actions.into_iter().map(|entry| entry.item).collect();
        }
        let mut scored: Vec<(i32, LauncherItem)> = actions
            .into_iter()
            .filter_map(|entry| {
                let best = score_action(&entry, q)?;
                Some((best, entry.item))
            })
            .collect();
        scored.sort_by_key(|a| std::cmp::Reverse(a.0));
        return scored.into_iter().map(|(_, item)| item).collect();
    }

    if let Some(rest) = trimmed.strip_prefix('@') {
        let q = rest.trim();
        let mut sessions: Vec<(i32, u64, LauncherItem)> = state
            .sessions
            .iter()
            .filter_map(|s| {
                let title_score = fuzzy_score(s.display_title(), q);
                let cwd_score = fuzzy_score(&s.cwd, q).map(|sc| sc - 60);
                let model_score = s
                    .model
                    .as_deref()
                    .and_then(|m| fuzzy_score(m, q))
                    .map(|sc| sc - 90);
                let id_score = fuzzy_score(&format!("#{}", s.id), q).map(|sc| sc - 40);
                let best = [
                    title_score,
                    cwd_score,
                    model_score,
                    id_score,
                    tag_score(state, s.id, q),
                ]
                .into_iter()
                .flatten()
                .max()?;
                Some((best, s.updated_at, session_to_item(state, s.id)?))
            })
            .collect();
        sessions.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));
        return sessions.into_iter().map(|(_, _, item)| item).collect();
    }

    if let Some(rest) = trimmed.strip_prefix('#') {
        let q = rest.trim();
        let mut items: Vec<(i32, LauncherItem)> = Vec::new();
        score_themes(state, q, true, &mut items);
        if !q.is_empty() {
            items.sort_by_key(|a| std::cmp::Reverse(a.0));
        }
        return items.into_iter().map(|(_, item)| item).collect();
    }

    let needle = trimmed.to_lowercase();
    let widget_matches = widgets.filter_map(|(widget, favorite)| {
        if trimmed.is_empty() && !favorite {
            return None;
        }
        let score = fuzzy_score(&widget.name.to_lowercase(), &needle)? + if favorite { 2 } else { 0 };
        Some((score, LauncherItem {
            kind: LauncherItemKind::Widget(widget.id.clone()),
            id: format!("widget:{}", widget.id),
            title: widget.name.clone(),
            subtitle: "Widget".into(),
            badge: if favorite { "Favorite".into() } else { String::new() },
        }))
    });

    // Empty query: curated quick-access overview (top sessions, key actions, look toggles)
    if trimmed.is_empty() {
        let mut out = Vec::new();
        for s in state.ordered_sessions_for_shortcuts().into_iter().take(6) {
            if let Some(item) = session_to_item(state, s.id) {
                out.push(item);
            }
        }
        out.extend(widget_matches.map(|(_, item)| item));
        for entry in launcher_action_entries(state).into_iter().take(10) {
            out.push(entry.item);
        }
        out.extend(builtin_looks(state));
        for idx in 0..PALETTES.len().min(4) {
            out.push(palette_to_item(state, idx));
        }
        return out;
    }

    // Unified fuzzy search across sessions, actions, looks, and palettes
    let mut scored: Vec<(i32, LauncherItem)> = Vec::new();

    for entry in launcher_action_entries(state) {
        if let Some(score) = score_action(&entry, trimmed) {
            scored.push((score + 20, entry.item));
        }
    }

    for s in &state.sessions {
        let best = fuzzy_score(s.display_title(), trimmed)
            .into_iter()
            .chain(fuzzy_score(s.folder_basename(), trimmed).map(|sc| sc - 50))
            .chain(tag_score(state, s.id, trimmed))
            .chain(
                s.model
                    .as_deref()
                    .and_then(|m| fuzzy_score(m, trimmed))
                    .map(|sc| sc - 80),
            )
            .max();
        if let Some(score) = best
            && let Some(item) = session_to_item(state, s.id)
        {
            scored.push((score + 10, item));
        }
    }

    scored.extend(widget_matches);
    score_themes(state, trimmed, false, &mut scored);

    scored.sort_by_key(|a| std::cmp::Reverse(a.0));
    scored.into_iter().map(|(_, item)| item).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn t59_b111b_slash_commands_offers_cwd() {
        let by_prefix = filter_slash_commands("/c");
        let cwd = by_prefix
            .iter()
            .find(|c| c.name == "cwd")
            .expect("/c autocomplete must include /cwd");
        assert_eq!(cwd.args_hint, "[folder]");
        assert_eq!(cwd.description, "Change the working directory");

        let exact = filter_slash_commands("/cwd");
        assert_eq!(exact.first().map(|c| c.name), Some("cwd"));
    }

    #[test]
    fn b223a_p130_p132_slash_commands_offer_until_goal_watch() {
        let by_u = filter_slash_commands("/u");
        let until = by_u
            .iter()
            .find(|c| c.name == "until")
            .expect("/u autocomplete must include /until");
        assert_eq!(until.args_hint, "<command>");

        let goal = filter_slash_commands("/goal")
            .into_iter()
            .find(|c| c.name == "goal")
            .expect("/goal must be in SLASH_COMMANDS");
        assert_eq!(goal.args_hint, "[command]");

        let watch = filter_slash_commands("/watch")
            .into_iter()
            .find(|c| c.name == "watch")
            .expect("/watch must be in SLASH_COMMANDS");
        assert_eq!(watch.args_hint, "[PR number or URL]");
    }

    fn full_session_state() -> AppState {
        use pp_protocol::types::{
            AgentConfigView, BranchStatus, ConversationHeader, SessionListItem, TurnsState,
            UserInfo,
        };
        use serde_json::json;

        let mut st = AppState {
            connection_id: Some("conn-test".into()),
            server_url: "http://127.0.0.1:4242".into(),
            user: UserInfo {
                id: "u-owner".into(),
                name: "Owner".into(),
                role: "owner".into(),
                sessions: None,
            },
            folder_favorites: vec![
                "/home/owner/code/app".into(),
                "/home/owner/work/app".into(),
                "/home/owner/notes".into(),
            ],
            sessions: vec![SessionListItem {
                id: 42,
                title: Some("Fix launcher".into()),
                cwd: "/home/owner/code/app".into(),
                ..Default::default()
            }],
            active_session: Some(42),
            ..Default::default()
        };
        st.server_meta.home = Some("/home/owner".into());
        st.server_meta.supervised = true;
        st.server_meta.pip = true;
        st.server_meta.worktrees_enabled = true;
        st.server_meta.worktree_cleanup_on_complete = true;
        st.server_meta.worktree_cleanup_delay_hours = 24;
        st.server_meta.extensions = vec![
            "pocket-plan".into(),
            "pocket-schedules".into(),
            "pocket-triggers".into(),
            "pocket-browser".into(),
            "pocket-memory".into(),
            "pocket-gallery".into(),
            "pocket-artifacts".into(),
            "pocket-background".into(),
            "pocket-subagents".into(),
            "pocket-antigravity".into(),
            "pocket-things".into(),
        ];
        st.server_meta.extra.insert("collab".into(), json!(2));
        st.server_meta
            .extra
            .insert("refreshModels".into(), json!(true));
        st.rooms.insert(
            42,
            RoomState {
                header: ConversationHeader {
                    id: 42,
                    kind: "session".into(),
                    title: "Fix launcher".into(),
                    cwd: "/home/owner/code/app".into(),
                    ..Default::default()
                },
                agent: AgentConfigView {
                    cwd: "/home/owner/code/app".into(),
                    ..Default::default()
                },
                branch: Some(BranchStatus::Branch {
                    branch: "feat/launcher".into(),
                }),
                turns: TurnsState::default(),
                ..Default::default()
            },
        );
        st
    }

    fn action_ids(items: &[LauncherItem]) -> Vec<&'static str> {
        items
            .iter()
            .filter_map(|it| match &it.kind {
                LauncherItemKind::Action(id) => Some(*id),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn shell_launcher_searches_tenth_tag_in_both_scopes() {
        let mut st = full_session_state();
        let id = st.sessions[0].id;
        st.session_tags
            .insert(id, (1..=10).map(|i| format!("Milestone-{i}")).collect());
        for query in ["milestone-10", "@milestone-10"] {
            assert!(
                query_launcher(&st, query)
                    .iter()
                    .any(|i| i.kind == LauncherItemKind::Session(id))
            );
        }
    }

    #[test]
    fn shell_launcher_searches_dynamic_theme_names_and_ids_in_both_scopes() {
        use crate::themes::ServerTheme;
        let mut st = full_session_state();
        st.desktop_theme = Some(pp_protocol::types::DesktopTheme {
            name: "Sunbeam".into(),
            ..Default::default()
        });
        let pair = ServerTheme {
            id: "fjord".into(),
            name: "Glacier".into(),
            usable: true,
            css: vec!["theme.css".into()],
            colors: Some(Default::default()),
            colors_light: Some(Default::default()),
            ..Default::default()
        };
        st.server_themes = Some(vec![
            ServerTheme {
                id: "unusable".into(),
                usable: false,
                ..pair.clone()
            },
            ServerTheme {
                id: "colors-only".into(),
                css: vec![],
                ..pair.clone()
            },
            pair,
        ]);
        for prefix in ["#", ""] {
            let search = |q: &str| {
                query_launcher(&st, &format!("{prefix}{q}"))
                    .into_iter()
                    .map(|item| item.id)
                    .collect::<Vec<_>>()
            };
            let glacier = search("Glacier");
            for id in [
                "look:fjord",
                "theme:fjord",
                "theme:fjord@dark",
                "theme:fjord@light",
                "theme:colors-only",
            ] {
                assert!(glacier.iter().any(|key| key == id), "missing {id}");
            }
            assert!(
                !glacier
                    .iter()
                    .any(|id| id.contains("unusable") || id == "look:colors-only")
            );
            assert_eq!(search("fjord@light")[0], "theme:fjord@light");
            assert!(search("Sunbeam").iter().any(|id| id == "theme:desktop"));
        }
    }

    #[test]
    fn b225b_p031_launcher_lists_session_actions_when_a_session_is_open() {
        let st = full_session_state();
        let items = query_launcher(&st, ">");
        let ids = action_ids(&items);

        for expected in [
            "new-session",
            "new-session-here",
            "pi-sessions",
            "go-home",
            "toggle-sidebar",
            "appearance",
            "toggle-peeks",
            "toggle-thinking",
            "switch-model",
            "default-model",
            "toggle-browser",
            "session-artifacts",
            "artifacts",
            "open-files",
            "open-changes",
            "branch-picker",
            "chat-people",
            "find",
            "toggle-turns",
            "rename-session",
            "fork-session",
            "toggle-plan",
            "toggle-pin",
            "mark-unread",
            "change-cwd",
            "trust",
            "session-instructions",
            "compact-custom",
            "reset-handoff",
            "memory",
            "watch-pr",
            "export-markdown",
            "schedules",
            "copy-session-link",
            "copy-folder-path",
            "session-menu",
            "toggle-archive",
            "toggle-pip",
            "running-board",
            "background",
            "subagents-board",
            "hooks",
            "providers",
            "worktree-settings",
            "refresh-models",
            "extensions",
            "find-extensions",
            "usage-spend",
            "people-manage",
            "shortcuts",
            "restart-server",
        ] {
            assert!(
                ids.contains(&expected),
                "expected launcher action `{expected}` when session is open; got {ids:?}"
            );
        }

        // Check web-matching titles & dynamic details
        let branch = items
            .iter()
            .find(|i| matches!(i.kind, LauncherItemKind::Action("branch-picker")))
            .unwrap();
        assert_eq!(branch.title, "Switch branch");
        assert_eq!(branch.subtitle, "on feat/launcher");

        let here = items
            .iter()
            .find(|i| matches!(i.kind, LauncherItemKind::Action("new-session-here")))
            .unwrap();
        assert_eq!(here.title, "New session here");
        assert_eq!(here.subtitle, "~/code/app");

        let watch = items
            .iter()
            .find(|i| matches!(i.kind, LauncherItemKind::Action("watch-pr")))
            .unwrap();
        assert_eq!(watch.title, "Watch pull request");
    }

    #[test]
    fn b225b_p031_launcher_hides_session_actions_on_home() {
        let mut st = full_session_state();
        st.active_session = None;

        let items = query_launcher(&st, ">");
        let ids = action_ids(&items);

        for session_only in [
            "new-session-here",
            "go-home",
            "switch-model",
            "toggle-browser",
            "session-artifacts",
            "open-files",
            "open-changes",
            "branch-picker",
            "chat-people",
            "find",
            "toggle-turns",
            "rename-session",
            "fork-session",
            "toggle-plan",
            "toggle-pin",
            "mark-read",
            "mark-unread",
            "worktree-info",
            "change-cwd",
            "trust",
            "session-instructions",
            "compact-custom",
            "reset-handoff",
            "memory",
            "watch-pr",
            "export-markdown",
            "schedules",
            "copy-session-link",
            "copy-folder-path",
            "session-menu",
            "toggle-archive",
            "background",
            "context-info",
        ] {
            assert!(
                !ids.contains(&session_only),
                "session-only action `{session_only}` must be hidden on Home; got {ids:?}"
            );
        }

        // App-wide actions remain visible on Home
        for app_wide in [
            "new-session",
            "pi-sessions",
            "toggle-sidebar",
            "appearance",
            "toggle-peeks",
            "toggle-thinking",
            "default-model",
            "artifacts",
            "toggle-pip",
            "running-board",
            "subagents-board",
            "hooks",
            "providers",
            "worktree-settings",
            "refresh-models",
            "extensions",
            "find-extensions",
            "usage-spend",
            "people-manage",
            "shortcuts",
            "restart-server",
        ] {
            assert!(
                ids.contains(&app_wide),
                "app-wide action `{app_wide}` should be shown on Home"
            );
        }
    }

    #[test]
    fn b225b_p031_launcher_respects_owner_viewer_scoped_collab_and_extensions() {
        // Viewer cannot steer or access owner actions
        let mut viewer = full_session_state();
        viewer.user.role = "viewer".into();
        let viewer_ids = action_ids(&query_launcher(&viewer, ">"));
        for hidden in [
            "new-session",
            "new-session-here",
            "pi-sessions",
            "switch-model",
            "default-model",
            "open-files",
            "open-changes",
            "branch-picker",
            "toggle-turns",
            "rename-session",
            "fork-session",
            "toggle-plan",
            "change-cwd",
            "trust",
            "session-instructions",
            "compact-custom",
            "reset-handoff",
            "watch-pr",
            "toggle-archive",
            "hooks",
            "providers",
            "worktree-settings",
            "refresh-models",
            "find-extensions",
            "restart-server",
        ] {
            assert!(
                !viewer_ids.contains(&hidden),
                "viewer must not see `{hidden}`"
            );
        }
        assert!(viewer_ids.contains(&"find"));
        assert!(viewer_ids.contains(&"export-markdown"));
        assert!(viewer_ids.contains(&"chat-people"));

        // Scoped collaborator cannot start or fork sessions or change cwd
        let mut scoped = full_session_state();
        scoped.user.role = "editor".into();
        scoped.user.sessions = Some(vec![42]);
        let scoped_items = query_launcher(&scoped, ">");
        let scoped_ids = action_ids(&scoped_items);
        assert!(!scoped_ids.contains(&"new-session"));
        assert!(!scoped_ids.contains(&"new-session-here"));
        assert!(!scoped_ids.contains(&"fork-session"));
        assert!(!scoped_ids.contains(&"change-cwd"));
        assert!(
            !scoped_items
                .iter()
                .any(|i| matches!(i.kind, LauncherItemKind::NewSessionInFolder(_))),
            "scoped user must not see favorite-folder start actions"
        );
        // Non-owner does not see owner-only actions
        assert!(!scoped_ids.contains(&"default-model"));
        assert!(!scoped_ids.contains(&"trust"));
        assert!(!scoped_ids.contains(&"providers"));
        assert!(!scoped_ids.contains(&"restart-server"));

        // Non-collab hides chat/turns and shows "Sign in another device" instead of "People and invites"
        let mut solo = full_session_state();
        solo.server_meta.extra.remove("collab");
        let solo_ids = action_ids(&query_launcher(&solo, ">"));
        assert!(!solo_ids.contains(&"chat-people"));
        assert!(!solo_ids.contains(&"toggle-turns"));
        assert!(!solo_ids.contains(&"people-manage"));
        assert!(solo_ids.contains(&"invite"));

        // Turning off extensions hides their actions
        let mut no_ext = full_session_state();
        no_ext.server_meta.extensions = vec!["pocket-prompt".into()];
        let no_ext_ids = action_ids(&query_launcher(&no_ext, ">"));
        for ext_action in [
            "toggle-plan",
            "schedules",
            "memory",
            "watch-pr",
            "hooks",
            "toggle-browser",
            "find-extensions",
        ] {
            assert!(
                !no_ext_ids.contains(&ext_action),
                "disabled extension action `{ext_action}` must be hidden"
            );
        }
    }

    #[test]
    fn b225b_p031_launcher_lists_favorite_folders_with_disambiguated_labels() {
        let st = full_session_state();
        let items = query_launcher(&st, ">");
        let favs: Vec<(&str, &str, &str)> = items
            .iter()
            .filter_map(|it| match &it.kind {
                LauncherItemKind::NewSessionInFolder(path) => {
                    Some((it.title.as_str(), it.subtitle.as_str(), path.as_str()))
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            favs,
            vec![
                (
                    "New session in code/app",
                    "~/code/app",
                    "/home/owner/code/app"
                ),
                (
                    "New session in work/app",
                    "~/work/app",
                    "/home/owner/work/app"
                ),
                ("New session in notes", "~/notes", "/home/owner/notes"),
            ]
        );
    }

    #[test]
    fn b225b_x122_palette_subtitle_is_dark_or_light() {
        let st = AppState::default();
        let themes = query_launcher(&st, "#");
        let palettes: Vec<&LauncherItem> = themes
            .iter()
            .filter(|i| matches!(i.kind, LauncherItemKind::Theme(_)))
            .collect();
        assert!(!palettes.is_empty());

        for item in &palettes {
            assert!(
                item.subtitle == "dark" || item.subtitle == "light",
                "X-122: palette `{}` subtitle must be `dark` or `light`, got {:?}",
                item.title,
                item.subtitle
            );
            assert!(
                !item.subtitle.contains("look"),
                "X-122: palette `{}` subtitle must not mention a look: {:?}",
                item.title,
                item.subtitle
            );
        }

        let dark = palettes.iter().find(|i| i.id == "theme:pocket-dark").unwrap();
        assert_eq!(dark.subtitle, "dark");
        let light = palettes
            .iter()
            .find(|i| i.id == "theme:pocket-light")
            .unwrap();
        assert_eq!(light.subtitle, "light");
    }

    #[test]
    fn b225b_x151_trust_has_no_argument_hint() {
        let trust = filter_slash_commands("/trust")
            .into_iter()
            .find(|c| c.name == "trust")
            .expect("/trust must be in SLASH_COMMANDS");
        assert_eq!(
            trust.args_hint, "",
            "X-151: /trust takes no argument, got {:?}",
            trust.args_hint
        );
    }

    #[test]
    fn b223b_slash_commands_list_and_hints() {
        let expected = [
            ("remember", "<lesson>"),
            ("schedule", "<when> <message>"),
            ("name", "[title]"),
            ("rename", "[title]"),
            ("cwd", "[folder]"),
            ("copy", ""),
            ("session", ""),
            ("resume", ""),
            ("login", ""),
            ("peek", ""),
            ("model", "[name]"),
            ("theme", "[name]"),
        ];
        for (name, hint) in expected {
            let cmd = SLASH_COMMANDS
                .iter()
                .find(|c| c.name == name)
                .unwrap_or_else(|| panic!("B2-23b: /{name} must be in SLASH_COMMANDS"));
            assert_eq!(
                cmd.args_hint, hint,
                "B2-23b: /{name} args_hint must be {hint:?}, got {:?}",
                cmd.args_hint
            );
        }
    }
}
