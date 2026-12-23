//! Live Settings search: control-level and category matches, gated by the same feature flags
//! and permissions that decide which controls are visible in the workspace.

use pp_state::{ThemeLook, format_token_count};

use crate::app_state::{DesktopState, SettingsSection};
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;
use crate::ui::server_compat::{ServerFeature, server_feature_available};
use crate::ui::sheets_settings::widgets::sheet_button_tx;
use rune::{El, col, row, text};
use rune_kit::Kit;

use super::{SCROLL_KEY, navigate_to_entry};

#[derive(Clone, Debug)]
pub(super) struct SearchEntry {
    pub(super) section: SettingsSection,
    pub(super) title: String,
    pub(super) desc: String,
    pub(super) path: String,
    pub(super) keywords: String,
    pub(super) target: String,
}

impl SearchEntry {
    fn new(
        section: SettingsSection,
        title: impl Into<String>,
        desc: impl Into<String>,
        keywords: impl Into<String>,
        target: impl Into<String>,
    ) -> Self {
        let title = title.into();
        let desc = desc.into();
        let path = format!("{} · {}", section.scope(), section.title());
        Self {
            section,
            title,
            desc,
            path,
            keywords: keywords.into(),
            target: target.into(),
        }
    }

    fn matches(&self, words: &[String]) -> bool {
        let hay = format!(
            "{} {} {} {}",
            self.title, self.desc, self.path, self.keywords
        )
        .to_ascii_lowercase();
        words.iter().all(|word| hay.contains(word))
    }
}

fn category_entry(section: SettingsSection, keywords: &str) -> SearchEntry {
    SearchEntry {
        section,
        title: section.title().to_string(),
        desc: format!("Open the {} category.", section.title()),
        path: format!("{} · Category", section.scope()),
        keywords: format!("{} category section settings", keywords),
        target: section.nav_key(),
    }
}

fn memory_available(s: &DesktopState) -> bool {
    s.app
        .server_meta
        .extensions
        .iter()
        .any(|ext| ext.eq_ignore_ascii_case("pocket-memory"))
        || s.app
            .active_room()
            .is_some_and(|room| room.memory.is_some())
}

/// The visible, gate- and permission-aware Settings search index for `s`.
pub(super) fn search_entries(s: &DesktopState) -> Vec<SearchEntry> {
    // Categories: keyword search always lands on a real category.
    let mut out = vec![
        category_entry(
            SettingsSection::Notifications,
            "notifications alerts pop-ups os device",
        ),
        category_entry(
            SettingsSection::Appearance,
            "appearance reading look palette font layout motion device",
        ),
        category_entry(
            SettingsSection::Assistant,
            "assistant voice speech pippen hush shortcut hold to talk spoken replies device",
        ),
        category_entry(
            SettingsSection::Models,
            "models default auto-compact auto compact classifier subagents server",
        ),
        category_entry(
            SettingsSection::Runtime,
            "runtime guard approvals rate limit worktree worktrees server",
        ),
    ];

    // Notifications (device-local, always present).
    out.push(SearchEntry::new(
        SettingsSection::Notifications,
        "In-app completion pop-ups",
        "Show “Pi finished”, “Completed” and “Outcome unclear” in the app. Off by default on each device.",
        "pop-up popup toast completion finished unclear in-app",
        "notifications-in-app-completions",
    ));
    out.push(SearchEntry::new(
        SettingsSection::Notifications,
        "OS notifications on this device",
        "Show OS alerts when this window is not in focus",
        "os desktop alert system notifications master",
        "notifications-enabled",
    ));
    for (key, title, desc, keywords) in [
        (
            "notifications-kind-done",
            "Pi finished",
            "Runs you took part in",
            "done finished complete runs",
        ),
        (
            "notifications-kind-approval",
            "Approvals",
            "Lancet Guard prompts (allow or deny from the notification)",
            "approval guard allow deny prompt",
        ),
        (
            "notifications-kind-limit",
            "Waiting to retry",
            "Waits 10+ minutes to retry",
            "retry rate limit quota wait",
        ),
        (
            "notifications-kind-stalled",
            "Stalled work",
            "Subagent or linked session hits its stall limit",
            "stalled subagent linked session",
        ),
        (
            "notifications-kind-mention",
            "Mentions",
            "When someone @mentions you in a chat",
            "mentions @mention chat",
        ),
        (
            "notifications-kind-chat",
            "Chat messages",
            "In sessions you take part in",
            "chat messages replies",
        ),
    ] {
        out.push(SearchEntry::new(
            SettingsSection::Notifications,
            title,
            desc,
            keywords,
            key,
        ));
    }
    if s.app.notify_prefs.enabled {
        out.push(SearchEntry::new(
            SettingsSection::Notifications,
            "Send a test notification",
            "Confirm that OS notifications work on this device.",
            "test notification send os alert check",
            "notifications-send-test",
        ));
    }

    // Appearance & Reading (device-local; real controls only).
    for &look in ThemeLook::ALL {
        out.push(SearchEntry::new(
            SettingsSection::Appearance,
            look.label(),
            look.description(),
            format!("look appearance {} theme", look.id()),
            format!("look-card-{}", look.id()),
        ));
    }
    if let Some(themes) = s.app.server_themes.as_deref() {
        for theme in themes.iter().filter(|theme| {
            theme.usable
                && !theme.css.is_empty()
                && !theme.has_palette()
                && ThemeLook::from_id(&theme.id).is_none()
        }) {
            out.push(SearchEntry::new(
                SettingsSection::Appearance,
                theme.display_name(),
                theme
                    .description
                    .as_deref()
                    .filter(|d| !d.trim().is_empty())
                    .unwrap_or("Server stylesheet look"),
                format!("look server theme stylesheet {}", theme.id),
                format!("look-card-{}", theme.id),
            ));
        }
    }
    out.push(SearchEntry::new(
        SettingsSection::Appearance,
        "Font Size",
        "Conversation only · 10–32 px in half-pixel steps",
        "font size scale reading text zoom transcript 10 13 15 17 20 32",
        "appearance-font-inc",
    ));
    out.push(SearchEntry::new(
        SettingsSection::Appearance,
        "Column Width",
        "Reading column width: Comfortable, Wide or Full.",
        "column width reading measure comfortable wide full",
        "appearance-column-width-comfortable",
    ));
    out.push(SearchEntry::new(
        SettingsSection::Appearance,
        "Switch sessions with",
        "Sidebar or tabs above the chat.",
        "switch sessions sidebar tabs navigation",
        "appearance-switch-sidebar",
    ));
    out.push(SearchEntry::new(
        SettingsSection::Appearance,
        "Motion",
        "Auto follows your system setting; Full, Fluid or Reduced motion.",
        "motion animation reduced fluid spring system",
        "appearance-motion-auto",
    ));
    out.push(SearchEntry::new(
        SettingsSection::Appearance,
        "Density",
        "Spacing scale for lists and conversation chrome.",
        "density compact comfortable tight spacing",
        "appearance-density-comfortable",
    ));
    out.push(SearchEntry::new(
        SettingsSection::Appearance,
        "Session details",
        "Show the folder and tags under each session title.",
        "session details sidebar folder tags rows",
        "appearance-session-details",
    ));
    out.push(SearchEntry::new(
        SettingsSection::Appearance,
        "Thinking",
        "Show or fold assistant thinking blocks.",
        "thinking reasoning folded open off",
        "appearance-thinking-folded",
    ));
    out.push(SearchEntry::new(
        SettingsSection::Appearance,
        "Tool calls",
        "How running and finished tool calls behave.",
        "tool calls stay open fold when finished only",
        "appearance-tool-calls-stay-open",
    ));
    out.push(SearchEntry::new(
        SettingsSection::Appearance,
        "Keep activity folded",
        "Keep thinking and tool calls collapsed, even while running.",
        "keep activity folded collapse reasoning tools",
        "appearance-fold-activity",
    ));
    if memory_available(s) {
        out.push(SearchEntry::new(
            SettingsSection::Appearance,
            "Lessons in folded activity",
            "Pending lessons: show Approve card or count badge.",
            "lessons folded activity memory card badge",
            "appearance-folded-lessons-card",
        ));
    }
    out.push(SearchEntry::new(
        SettingsSection::Appearance,
        "Wait for updates",
        "Wait for fresh updates before showing a session you return to.",
        "wait updates hold refresh session",
        "appearance-wait-for-updates",
    ));
    out.push(SearchEntry::new(
        SettingsSection::Appearance,
        "Tiled windows",
        "Wide screens: pane gaps and active border.",
        "tiled windows gaps border desktop",
        "appearance-tiling",
    ));
    out.push(SearchEntry::new(
        SettingsSection::Appearance,
        "Peek tiles",
        "Active sessions beside this one (Alt+P).",
        "peek tiles inspector sessions alt p",
        "appearance-peeks",
    ));
    if s.app.desktop_theme.as_ref().is_some_and(|dt| dt.wallpaper) {
        out.push(SearchEntry::new(
            SettingsSection::Appearance,
            "Desktop wallpaper",
            "Requires Tiled windows and Desktop colors.",
            "desktop wallpaper background omarchy tiled",
            "appearance-wallpaper",
        ));
    }
    out.push(SearchEntry::new(
        SettingsSection::Appearance,
        "Sidebar",
        "Open or fold the sessions sidebar.",
        "sidebar open folded sessions navigation",
        "appearance-sidebar-open",
    ));
    if s.app.server_meta.pip && server_feature_available(s, ServerFeature::AssistantMode) {
        out.push(SearchEntry::new(
            SettingsSection::Appearance,
            "PiP",
            "Corner window or full conversation view.",
            "pip assistant floating board corner",
            "appearance-pip-floating",
        ));
    }
    out.push(SearchEntry::new(
        SettingsSection::Appearance,
        "Code ligatures",
        "Joined glyphs in code (=>, !=).",
        "code ligatures font glyphs theme on off",
        "appearance-code-ligatures-theme",
    ));
    out.push(SearchEntry::new(
        SettingsSection::Appearance,
        "Colors & palettes",
        "Choose a color palette; hover any palette to preview live.",
        "palette palettes colors theme desktop gruvbox nord catppuccin",
        "pal-card-desktop-omarchy",
    ));
    if let Some(themes) = s.app.server_themes.as_deref()
        && let Some(first) = themes.first()
    {
        out.push(SearchEntry::new(
            SettingsSection::Appearance,
            "Themes on this server",
            "Server theme folders, colors, fonts and owner tools.",
            "server themes theme folder gallery colors fonts",
            format!("server-theme-{}", first.id),
        ));
    }
    if s.is_theme_owner() {
        let current = s.theme_default();
        let here = s.theme_default_here();
        let same = match &current {
            Some(current) => *current == here,
            None => here.look == pp_state::BASE_SERVER_THEME && here.colors == "pocket-neutral",
        };
        if !same {
            out.push(SearchEntry::new(
                SettingsSection::Appearance,
                "Default for new browsers",
                "Use the current theme and colors as the default for new browsers.",
                "theme default new browsers owner",
                "theme-default-use",
            ));
        } else if current.is_some() {
            out.push(SearchEntry::new(
                SettingsSection::Appearance,
                "Default for new browsers",
                "Reset the default theme for new browsers.",
                "theme default new browsers owner reset",
                "theme-default-reset",
            ));
        }
    }
    out.push(SearchEntry::new(
        SettingsSection::Appearance,
        "Reply to a passage",
        "Show a Reply button when selecting text in Pi's replies.",
        "reply quote passage selection message box",
        "appearance-quote-reply",
    ));
    if s.app.quote_reply {
        out.push(SearchEntry::new(
            SettingsSection::Appearance,
            "Quotes in the message box",
            "Inline style or a separate strip above the box.",
            "quotes quote style fade tint ghost separate message box",
            "appearance-quote-style-fade",
        ));
    }
    if s.app.server_meta.pip && server_feature_available(s, ServerFeature::AssistantMode) {
        out.push(SearchEntry::new(
            SettingsSection::Appearance,
            "Ask PiP about a passage",
            "Show a PiP button when selecting text in Pi's replies.",
            "ask pip passage selection",
            "appearance-ask-pip-quote",
        ));
    }
    out.push(SearchEntry::new(
        SettingsSection::Appearance,
        "Status line items",
        "Choose which items appear in the status line and their order.",
        "status line items order hide show reset",
        "appearance-status-toggle-core-context",
    ));
    out.push(SearchEntry::new(
        SettingsSection::Appearance,
        "Message box buttons",
        "Choose which buttons appear in the message box and their order.",
        "message box buttons composer order hide show reset",
        "appearance-composer-toggle-core-plan",
    ));
    out.push(SearchEntry::new(
        SettingsSection::Appearance,
        "Top bar buttons",
        "Choose which session tools appear beside the title and in More.",
        "layout topbar order hide show reset files changes browser people",
        "appearance-topbar-toggle-core-subagents",
    ));
    out.push(SearchEntry::new(
        SettingsSection::Appearance,
        "Places",
        "Arrange the shortcuts in Tools and the session menu.",
        "layout places shortcuts order hide show reset launcher branch chat",
        "appearance-places-toggle-core-files",
    ));
    out.push(SearchEntry::new(
        SettingsSection::Appearance,
        "Under Pi’s answers",
        "Choose the time and actions shown under each answer.",
        "layout reply actions order hide show reset react discuss pin copy",
        "appearance-reply-toggle-core-time",
    ));

    // Assistant & Voice (device-local).
    out.push(SearchEntry::new(
        SettingsSection::Assistant,
        "Assistant mode",
        "Talk to PiP with the hold-to-talk shortcut or the Assistant overlay.",
        "assistant mode voice pip hold to talk mic",
        "settings-assistant-mode",
    ));
    out.push(SearchEntry::new(
        SettingsSection::Assistant,
        "Hold-to-talk shortcut",
        "Custom key chord to hold anywhere in the app and speak to PiP.",
        "shortcut hotkey keybinding hold to talk voice assistant",
        "settings-assistant-shortcut",
    ));
    out.push(SearchEntry::new(
        SettingsSection::Assistant,
        "Spoken replies",
        "Read PiP's replies aloud using Pippen voice on this server.",
        "spoken replies tts pippen voice speech audio",
        "settings-assistant-speak",
    ));
    if crate::ui::boards::can_steer(s) {
        out.push(SearchEntry::new(
            SettingsSection::Assistant,
            "Pocket Models voice setup",
            "Set up Hush dictation and Pippen voice on this server.",
            "pocket models hush pippen voice dictation setup",
            "settings-assistant-setup",
        ));
    }

    // Auto-Compact & Models (server; feature gates and real data).
    if server_feature_available(s, ServerFeature::ModelAutoCompact) {
        let active_model = s
            .app
            .active_room()
            .and_then(|r| r.agent.model.as_ref())
            .map(|m| format!("{}/{}", m.provider, m.model_id));
        if let Some(model_key) = active_model {
            out.push(SearchEntry::new(
                SettingsSection::Models,
                "Per-Model Auto-Compact",
                format!("Custom context threshold for {model_key}."),
                "auto-compact autocompact context token override save reset",
                "settings-ac-input-wrap",
            ));
        }
        let mut overrides: Vec<(&String, &u64)> =
            s.app.server_meta.model_auto_compact_at.iter().collect();
        overrides.sort_by_key(|(id, _)| *id);
        if let Some((first_id, tokens)) = overrides.first() {
            out.push(SearchEntry::new(
                SettingsSection::Models,
                "Configured Model Overrides",
                format!(
                    "{} override{} configured, including {} at {}.",
                    overrides.len(),
                    if overrides.len() == 1 { "" } else { "s" },
                    first_id,
                    format_token_count(**tokens),
                ),
                "auto-compact overrides model threshold reset",
                format!("settings-ac-ov-reset-{first_id}"),
            ));
        }
    }
    if server_feature_available(s, ServerFeature::AssistantMode) {
        out.push(SearchEntry::new(
            SettingsSection::Models,
            "PiP Auto-Compact",
            "Context threshold for the PiP assistant.",
            "pip auto-compact auto compact context threshold assistant",
            "settings-pip-ac-0",
        ));
    }
    out.push(SearchEntry::new(
        SettingsSection::Models,
        "Default Model",
        "Model assigned to newly created sessions.",
        "default model new session thinking choose clear",
        "settings-default-model-picker",
    ));
    if s.app.server_meta.default_model.is_some() {
        out.push(SearchEntry::new(
            SettingsSection::Models,
            "Clear default model",
            "Use project, last picked, then Pi global defaults for new sessions.",
            "clear default model new session",
            "settings-default-model-clear",
        ));
    }
    if server_feature_available(s, ServerFeature::ClassifierHub) {
        out.push(SearchEntry::new(
            SettingsSection::Models,
            "Classifier Model",
            "Fast model used for session titles, summaries, and lightweight classification.",
            "classifier model pulse nano titles summaries",
            "settings-clf-none",
        ));
        out.push(SearchEntry::new(
            SettingsSection::Models,
            "Pocket Models",
            "Local dictation and Pulse Nano classifier setup.",
            "pocket models hush pulse nano local classifier dictation",
            "settings-clf-pocket-models",
        ));
    }
    if s.app.server_meta.subagent_models.is_empty() {
        if let Some((idx, m)) = s.app.models.iter().enumerate().next() {
            out.push(SearchEntry::new(
                SettingsSection::Models,
                "Subagent Allowed Models",
                "Restrict which models spawned subagents may run.",
                "subagent allowed models allowlist quick add",
                format!("settings-sub-add-{idx}-{}/{}", m.provider, m.id),
            ));
        }
    } else {
        out.push(SearchEntry::new(
            SettingsSection::Models,
            "Subagent Allowed Models",
            "Restrict which models spawned subagents may run.",
            "subagent allowed models allowlist remove",
            format!(
                "settings-sub-allowed-0-{}",
                s.app.server_meta.subagent_models[0]
            ),
        ));
    }

    // Guard & Runtime (server; feature gates).
    out.push(SearchEntry::new(
        SettingsSection::Runtime,
        "Lancet Guard & Approvals",
        "Approval Rule: Anyone or Requires someone else.",
        "lancet guard approval rule protected actions sign-off",
        "settings-approval-rule-anyone",
    ));
    out.push(SearchEntry::new(
        SettingsSection::Runtime,
        "Rate-Limit Wait",
        "Max Wait Window: wait automatically when a provider hits rate limits.",
        "rate limit wait quota hours retry off 1h 6h 12h 24h",
        "settings-limit-wait-6",
    ));
    if server_feature_available(s, ServerFeature::WorktreePreview) {
        out.push(SearchEntry::new(
            SettingsSection::Runtime,
            "Git Worktrees",
            "Enable isolated git worktrees, cleanup on complete and delay.",
            "git worktree worktrees cleanup prune delay enabled",
            "settings-wt-enabled",
        ));
    }

    if !crate::app_state::pip_available(s) {
        out.retain(|entry| entry.section != SettingsSection::Assistant);
    }
    out
}

pub(super) fn filter_entries(s: &DesktopState, query: &str) -> Vec<SearchEntry> {
    let words: Vec<String> = query
        .trim()
        .to_ascii_lowercase()
        .split_whitespace()
        .map(str::to_string)
        .collect();
    if words.is_empty() {
        return Vec::new();
    }
    search_entries(s)
        .into_iter()
        .filter(|entry| entry.matches(&words))
        .collect()
}

pub(super) fn render_search_results(
    s: &DesktopState,
    k: &Kit,
    t: &PocketTokens,
    query: &str,
) -> El {
    let entries = filter_entries(s, query);
    let count_text = if entries.len() == 1 {
        "1 matching setting".to_string()
    } else {
        format!("{} matching settings", entries.len())
    };

    let clear_body = row()
        .key("settings-search-clear-results")
        .min_h(32.0)
        .px(10.0)
        .py(4.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .hover_fill(k.c.hover)
        .press_fill(k.c.pressed)
        .child(text("Clear filter").font(k.ty.small_medium).color(t.text));
    let clear_btn = sheet_button_tx(
        clear_body,
        "Clear filter",
        false,
        k,
        |st: &mut DesktopState, tx: &mut rune::Tx| {
            st.settings_ws.search_edit.clear();
            tx.focus("settings-search-input", true);
            tx.scroll_to_instant(SCROLL_KEY, 0.0, 0.0);
        },
    );

    let mut content = col()
        .key("settings-search-results")
        .w_full()
        .min_w(0.0)
        .padding(24.0)
        .gap(14.0)
        .child(
            row()
                .key("settings-search-meta")
                .w_full()
                .min_w(0.0)
                .items_center()
                .justify_between()
                .gap(12.0)
                .child(text(count_text).font(k.ty.small_medium).color(t.muted))
                .child(clear_btn),
        );

    if entries.is_empty() {
        content = content.child(
            col()
                .key("settings-search-empty")
                .w_full()
                .min_w(0.0)
                .py(24.0)
                .gap(6.0)
                .child(
                    text(format!("No setting matches “{}”.", query.trim()))
                        .font(k.ty.ui_medium)
                        .color(t.text)
                        .flow(),
                )
                .child(
                    text("Try appearance, notifications, models, runtime, worktree or guard.")
                        .font(k.ty.small)
                        .color(t.muted)
                        .flow(),
                ),
        );
        return content;
    }

    let rows: Vec<El> = entries
        .into_iter()
        .enumerate()
        .map(|(idx, entry)| {
            let key = format!("settings-search-result-{idx}");
            let section = entry.section;
            let target = entry.target.clone();
            // Accessible name starts with the visible text order (path, then title).
            let label = format!("{} {}", entry.path, entry.title);
            let description = entry.desc.clone();
            let body = row()
                .key(key.clone())
                .w_full()
                .min_w(0.0)
                .min_h(58.0)
                .px(14.0)
                .py(10.0)
                .gap(12.0)
                .items_center()
                .radius(t.r_card)
                .fill(t.card)
                .border(1.0, t.hair)
                .hover_fill(k.c.hover)
                .press_fill(k.c.pressed)
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(2.0)
                        .child(text(entry.path).font(k.ty.small).color(t.muted).truncate())
                        .child(text(entry.title).font(k.ty.ui_medium).color(t.text).flow())
                        .child(
                            text(entry.desc)
                                .font(k.ty.small)
                                .color(t.muted)
                                .flow()
                                .a11y_hidden(),
                        ),
                )
                .child(text("Open →").font(k.ty.small).color(t.muted).a11y_hidden());
            sheet_button_tx(
                body,
                label,
                false,
                k,
                move |st: &mut DesktopState, tx: &mut rune::Tx| {
                    navigate_to_entry(st, tx, section, &target);
                },
            )
            .description(description)
        })
        .collect();

    content.child(
        col()
            .key("settings-search-list")
            .w_full()
            .min_w(0.0)
            .gap(8.0)
            .children(rows),
    )
}
