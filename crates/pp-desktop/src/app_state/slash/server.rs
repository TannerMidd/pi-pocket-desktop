//! Slash commands for server-wide settings: theme, settings, extensions, providers, usage, updates.

use pp_protocol::types::ConversationId;
use pp_state::{
    BASE_SERVER_THEME, PALETTES, ThemeLook, palette_by_id, split_palette_id, web_palette_id,
};

use super::super::DesktopState;

fn find_entry<'a>(entries: &'a [(String, String)], needle: &str, words: &str) -> Option<&'a (String, String)> {
    entries
        .iter()
        .find(|(id, _)| id.eq_ignore_ascii_case(needle))
        .or_else(|| {
            entries.iter().find(|(id, name)| {
                id.to_ascii_lowercase().starts_with(needle)
                    || name.to_ascii_lowercase().starts_with(words)
            })
        })
}

impl DesktopState {
    fn slash_theme(&mut self, arg: &str) {
        if arg.is_empty() {
            self.run_named_action("appearance");
            return;
        }

        let words = arg.to_ascii_lowercase();
        let needle = words.split_whitespace().collect::<Vec<_>>().join("-");

        // 1. Looks first (built-in `ThemeLook` + usable stylesheet server themes; web `commands.js:473-502`).
        let mut looks: Vec<(String, String)> = Vec::new();
        looks.push((BASE_SERVER_THEME.to_string(), "Pocket".to_string()));
        let lantern_unusable = self.app.server_themes.as_deref().is_some_and(|themes| {
            themes
                .iter()
                .find(|t| t.id == ThemeLook::Lantern.id())
                .is_some_and(|t| !t.usable)
        });
        if !lantern_unusable {
            let lantern_name = self
                .server_theme(ThemeLook::Lantern.id())
                .map(|t| t.display_name().to_string())
                .unwrap_or_else(|| ThemeLook::Lantern.label().to_string());
            looks.push((ThemeLook::Lantern.id().to_string(), lantern_name));
        }
        if let Some(themes) = self.app.server_themes.as_deref() {
            for theme in themes {
                if theme.usable
                    && !theme.css.is_empty()
                    && theme.id != BASE_SERVER_THEME
                    && theme.id != ThemeLook::Lantern.id()
                {
                    looks.push((theme.id.clone(), theme.display_name().to_string()));
                }
            }
        }
        if let Some((id, name)) = find_entry(&looks, &needle, &words).cloned() {
            self.choose_server_look(&id);
            self.app.push_notice("info", format!("Theme: {name}."));
            return;
        }

        // 2. Server theme palettes (colors-only folders and pair halves).
        let mut server_palettes: Vec<(String, String)> = Vec::new();
        if let Some(themes) = self.app.server_themes.as_deref() {
            for theme in themes {
                if !theme.has_palette() || theme.id == BASE_SERVER_THEME {
                    continue;
                }
                let base_name = theme.display_name();
                for pid in theme.palette_ids() {
                    let display = match split_palette_id(&pid).and_then(|(_, h)| h.suffix()) {
                        Some(suffix) if theme.is_pair() => format!("{base_name} · {suffix}"),
                        _ => base_name.to_string(),
                    };
                    server_palettes.push((pid, display));
                }
            }
        }
        if let Some((pid, name)) = find_entry(&server_palettes, &needle, &words).cloned() {
            self.select_theme_id(pid);
            self.app.push_notice("info", format!("Colors: {name}."));
            return;
        }

        // 3. Built-in palettes (and `"desktop"` live Omarchy sync).
        if needle == "desktop"
            || (self.app.desktop_theme.is_some() && "desktop".starts_with(needle.as_str()))
        {
            self.select_theme_id("desktop");
            self.app
                .push_notice("info", "Colors: follow your desktop.");
            return;
        }

        if let Some((_, def)) = palette_by_id(&needle) {
            self.select_theme_id(def.id);
            self.app
                .push_notice("info", format!("Colors: {}.", def.name));
            return;
        }

        if let Some(def) = PALETTES.iter().find(|p| {
            p.id.starts_with(needle.as_str())
                || web_palette_id(p.id).starts_with(needle.as_str())
                || p.name.to_ascii_lowercase().starts_with(words.as_str())
        }) {
            self.select_theme_id(def.id);
            self.app
                .push_notice("info", format!("Colors: {}.", def.name));
            return;
        }

        self.slash_keep_text = true;
        self.app.push_notice(
            "error",
            format!("No theme or colors called “{arg}”. Try pocket, catppuccin, gruvbox, or desktop."),
        );
    }

    /// Runs `cmd` when it is a command of this group. Returns `None` for other commands.
    pub(super) fn slash_server(
        &mut self,
        cmd: &str,
        arg: &str,
        _active_id: Option<ConversationId>,
    ) -> Option<bool> {
        Some(match cmd {
            "updates" => {
                if !crate::ui::overlays::is_owner(self) {
                    return Some(false);
                }
                self.run_named_action("updates");
                true
            }
            "theme" => {
                self.slash_theme(arg);
                true
            }
            "settings" => {
                self.run_named_action("settings");
                true
            }
            "extensions" => {
                self.run_named_action("extensions");
                true
            }
            "providers" | "login" => {
                self.run_named_action("providers");
                true
            }
            "usage" => {
                self.run_named_action("usage-spend");
                true
            }
            _ => return None,
        })
    }
}
