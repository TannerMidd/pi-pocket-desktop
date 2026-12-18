use pp_protocol::types::ConversationId;

use crate::state::AppState;
use crate::themes::{PALETTES, ThemeLook};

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
        args_hint: "[provider/id]",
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
        args_hint: "[palette]",
        description: "Switch palette or open the Appearance customizer",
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
        name: "rename",
        args_hint: "<title>",
        description: "Rename the active conversation",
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
        name: "schedule",
        args_hint: "[when]",
        description: "Manage scheduled prompts and recurring runs for this session",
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
        args_hint: "[trust|distrust]",
        description: "Manage project trust for local skills in this workspace",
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
    Session(ConversationId),
    Theme(usize),
    Look(ThemeLook),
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

struct ActionSpec {
    id: &'static str,
    title: &'static str,
    subtitle: &'static str,
    badge: &'static str,
}

const LAUNCHER_ACTIONS: &[ActionSpec] = &[
    ActionSpec {
        id: "new-session",
        title: "New Session",
        subtitle: "Start a conversation in a folder or git worktree",
        badge: "Mod+N",
    },
    ActionSpec {
        id: "switch-model",
        title: "Switch Model",
        subtitle: "Change model provider, reasoning level, or context",
        badge: "Mod+M",
    },
    ActionSpec {
        id: "toggle-sidebar",
        title: "Toggle Sidebar",
        subtitle: "Fold or expand the sessions list",
        badge: "Mod+B",
    },
    ActionSpec {
        id: "open-changes",
        title: "Inspect Git Changes",
        subtitle: "Open modified files and unified/split diffs",
        badge: "Changes",
    },
    ActionSpec {
        id: "open-files",
        title: "Browse Workspace Files",
        subtitle: "Inspect repository files in the right drawer",
        badge: "Files",
    },
    ActionSpec {
        id: "open-people",
        title: "Open People & Side Chat",
        subtitle: "Collaborator presence, chat, notes, and pins",
        badge: "People",
    },
    ActionSpec {
        id: "toggle-plan",
        title: "Toggle Plan Mode",
        subtitle: "Switch read-only planning mode for the active room",
        badge: "Plan",
    },
    ActionSpec {
        id: "appearance",
        title: "Appearance & Themes",
        subtitle: "Customize look, palette, density, and font size",
        badge: "Theme",
    },
    ActionSpec {
        id: "branch-picker",
        title: "Switch Git Branch",
        subtitle: "Checkout or create a local branch",
        badge: "Git",
    },
    ActionSpec {
        id: "compact-session",
        title: "Compact Context",
        subtitle: "Summarize earlier transcript turns",
        badge: "Action",
    },
    ActionSpec {
        id: "fork-session",
        title: "Fork Session",
        subtitle: "Branch this conversation into a parallel session",
        badge: "Action",
    },
    ActionSpec {
        id: "connect",
        title: "Connect to Server",
        subtitle: "Configure Pi Pocket server URL and access token",
        badge: "Server",
    },
    ActionSpec {
        id: "context-info",
        title: "Context & Usage Details",
        subtitle: "Inspect token budget, cache hit rate, and spend",
        badge: "Stats",
    },
    ActionSpec {
        id: "shortcuts",
        title: "Keyboard Shortcuts",
        subtitle: "View all desktop hotkeys",
        badge: "Mod+/",
    },
    ActionSpec {
        id: "go-home",
        title: "Go to Home Overview",
        subtitle: "Return to the desktop launchpad",
        badge: "Home",
    },
    ActionSpec {
        id: "settings",
        title: "Settings & Auto-Compact",
        subtitle: "Configure server settings, worktrees, and per-model auto-compact",
        badge: "Settings",
    },
    ActionSpec {
        id: "extensions",
        title: "Extensions & Gallery",
        subtitle: "Enable, configure, reload, or install extensions from the gallery",
        badge: "Extensions",
    },
    ActionSpec {
        id: "providers",
        title: "Providers & Models",
        subtitle: "Manage provider sign-ins, API keys, custom endpoints, and models",
        badge: "Providers",
    },
    ActionSpec {
        id: "usage-spend",
        title: "Usage & Spend",
        subtitle: "View subscription usage limits, session budgets, and spend summary",
        badge: "Usage",
    },
    ActionSpec {
        id: "memory",
        title: "Memory",
        subtitle: "Review, approve, or add project and personal memory lessons",
        badge: "Memory",
    },
    ActionSpec {
        id: "schedules",
        title: "Schedules",
        subtitle: "Create, pause, or cancel scheduled session prompts",
        badge: "Schedules",
    },
    ActionSpec {
        id: "background",
        title: "Background Jobs",
        subtitle: "Inspect live output and stop background commands",
        badge: "Jobs",
    },
    ActionSpec {
        id: "artifacts",
        title: "Artifacts",
        subtitle: "Browse saved artifacts across all sessions",
        badge: "Artifacts",
    },
    ActionSpec {
        id: "hooks",
        title: "Hooks",
        subtitle: "Manage webhook endpoints and GitHub repository watches",
        badge: "Hooks",
    },
    ActionSpec {
        id: "pi-sessions",
        title: "Import Pi Session",
        subtitle: "Continue a local Pi CLI session inside Pi Pocket",
        badge: "Import",
    },
    ActionSpec {
        id: "toggle-browser",
        title: "Browser Panel",
        subtitle: "Open or close the live browser preview and console panel",
        badge: "Browser",
    },
    ActionSpec {
        id: "toggle-pip",
        title: "PiP Assistant",
        subtitle: "Toggle the PiP assistant panel",
        badge: "PiP",
    },
    ActionSpec {
        id: "session-instructions",
        title: "Session Instructions",
        subtitle: "Edit persistent custom instructions for the active session",
        badge: "Session",
    },
    ActionSpec {
        id: "compact-custom",
        title: "Compact with Instructions",
        subtitle: "Summarize context with custom compaction instructions",
        badge: "Action",
    },
    ActionSpec {
        id: "reset-handoff",
        title: "Reset with Handoff",
        subtitle: "Start a fresh context window carrying a handoff note",
        badge: "Action",
    },
];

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

fn action_to_item(spec: &ActionSpec) -> LauncherItem {
    LauncherItem {
        id: format!("action:{}", spec.id),
        title: spec.title.to_string(),
        subtitle: spec.subtitle.to_string(),
        badge: spec.badge.to_string(),
        kind: LauncherItemKind::Action(spec.id),
    }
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
    } else if p.is_light {
        "Light"
    } else {
        "Dark"
    };
    LauncherItem {
        id: format!("theme:{}", p.id),
        title: p.name.to_string(),
        subtitle: format!("{} · {} look", p.id, p.look_hint.label()),
        badge: badge.to_string(),
        kind: LauncherItemKind::Theme(idx),
    }
}

/// Queries the Command Palette (`Mod+K`) launcher with prefix filtering:
/// - `>` searches desktop actions
/// - `@` searches sessions
/// - `#` searches visual looks & color palettes
/// - No prefix performs a unified fuzzy search across actions, sessions, looks, and palettes.
pub fn query_launcher(state: &AppState, query: &str) -> Vec<LauncherItem> {
    let trimmed = query.trim();

    if let Some(rest) = trimmed.strip_prefix('>') {
        let q = rest.trim();
        let mut scored: Vec<(i32, LauncherItem)> = LAUNCHER_ACTIONS
            .iter()
            .filter_map(|spec| {
                let s1 = fuzzy_score(spec.title, q);
                let s2 = fuzzy_score(spec.subtitle, q).map(|s| s - 80);
                let best = s1.into_iter().chain(s2).max()?;
                Some((best, action_to_item(spec)))
            })
            .collect();
        if !q.is_empty() {
            scored.sort_by_key(|a| std::cmp::Reverse(a.0));
        }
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
                let best = [title_score, cwd_score, model_score, id_score]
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
        for &look in ThemeLook::ALL {
            let item = look_to_item(state, look);
            if let Some(score) = fuzzy_score(&item.title, q)
                .into_iter()
                .chain(fuzzy_score(look.id(), q))
                .max()
            {
                items.push((score + 50, item));
            }
        }
        for (idx, p) in PALETTES.iter().enumerate() {
            let item = palette_to_item(state, idx);
            if let Some(score) = fuzzy_score(p.name, q)
                .into_iter()
                .chain(fuzzy_score(p.id, q))
                .max()
            {
                items.push((score, item));
            }
        }
        if !q.is_empty() {
            items.sort_by_key(|a| std::cmp::Reverse(a.0));
        }
        return items.into_iter().map(|(_, item)| item).collect();
    }

    // Empty query: curated quick-access overview (top sessions, key actions, look toggles)
    if trimmed.is_empty() {
        let mut out = Vec::new();
        for s in state.ordered_sessions_for_shortcuts().into_iter().take(5) {
            if let Some(item) = session_to_item(state, s.id) {
                out.push(item);
            }
        }
        for spec in LAUNCHER_ACTIONS.iter().take(6) {
            out.push(action_to_item(spec));
        }
        for &look in ThemeLook::ALL {
            out.push(look_to_item(state, look));
        }
        for idx in 0..PALETTES.len().min(4) {
            out.push(palette_to_item(state, idx));
        }
        return out;
    }

    // Unified fuzzy search across sessions, actions, looks, and palettes
    let mut scored: Vec<(i32, LauncherItem)> = Vec::new();

    for spec in LAUNCHER_ACTIONS {
        let best = fuzzy_score(spec.title, trimmed)
            .into_iter()
            .chain(fuzzy_score(spec.subtitle, trimmed).map(|s| s - 90))
            .max();
        if let Some(score) = best {
            scored.push((score + 20, action_to_item(spec)));
        }
    }

    for s in &state.sessions {
        let best = fuzzy_score(s.display_title(), trimmed)
            .into_iter()
            .chain(fuzzy_score(s.folder_basename(), trimmed).map(|sc| sc - 50))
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

    for &look in ThemeLook::ALL {
        let item = look_to_item(state, look);
        let best = fuzzy_score(&item.title, trimmed)
            .into_iter()
            .chain(fuzzy_score(look.id(), trimmed))
            .max();
        if let Some(score) = best {
            scored.push((score, item));
        }
    }

    for (idx, p) in PALETTES.iter().enumerate() {
        let best = fuzzy_score(p.name, trimmed)
            .into_iter()
            .chain(fuzzy_score(p.id, trimmed))
            .max();
        if let Some(score) = best {
            scored.push((score - 10, palette_to_item(state, idx)));
        }
    }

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
}
