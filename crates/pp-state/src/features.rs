//! Whether the features that the owner turns on in Extensions are on, for the controls that need one
//! (web `web/features.js`). The server's `hello` names the extensions it runs, and it comes again when
//! one starts or stops, so a control that asks as it draws comes and goes with its feature. What a
//! feature made before it was turned off stays in reach.
//!
//! Also the texts of the built-in features (`features.json`), for the walkthrough.

use std::sync::LazyLock;

use pp_protocol::compat::Version;
use serde::Deserialize;

use crate::state::AppState;

/// What the web app says about the built-in features, from the server package that the app bundles
/// (`scripts/feature-data.mjs`).
#[derive(Debug, Deserialize)]
pub struct FeatureCatalog {
    /// The groups, in the order the walkthrough shows them.
    pub groups: Vec<String>,
    pub features: Vec<FeatureText>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FeatureText {
    /// The module's file, such as `plan.ts`.
    pub file: String,
    pub group: String,
    /// The web app's icon name.
    pub icon: String,
    pub line: String,
    pub does: String,
    #[serde(default)]
    pub helps: Option<String>,
    #[serde(default)]
    pub note: Option<String>,
    /// The modules that this one cannot work without.
    #[serde(default)]
    pub needs: Vec<String>,
}

pub static FEATURES: LazyLock<FeatureCatalog> = LazyLock::new(|| {
    serde_json::from_str(include_str!("features.json")).expect("features.json is generated")
});

impl FeatureCatalog {
    pub fn get(&self, file: &str) -> Option<&FeatureText> {
        self.features.iter().find(|f| f.file == file)
    }
}

/// The first server with the widget routes.
const WIDGETS_SINCE: &str = "0.37.0-beta.1";

/// The extension that a slash command needs, and that feature's name for people.
fn command_feature(command: &str) -> Option<(&'static str, &'static str)> {
    Some(match command {
        "plan" | "approve" => ("plan", "Plan mode"),
        "schedule" | "schedules" => ("schedules", "Scheduled messages"),
        "remember" | "memory" => ("memory", "Memory"),
        "until" | "goal" => ("goals", "Done when"),
        "watch" | "hooks" => ("triggers", "Triggers"),
        "browser" => ("browser", "Browser"),
        "pip" => ("pip", "PiP"),
        "artifacts" => ("artifacts", "Artifacts"),
        "background" => ("background", "Background commands"),
        "subagents" => ("subagents", "Subagents"),
        "tags" => ("session-tags", "Session tags"),
        "cleanup" => ("session-cleanup", "Session cleanup"),
        "design" | "design-open" => ("design", "Design Studio"),
        _ => return None,
    })
}

impl AppState {
    fn extension_runs(&self, name: &str) -> bool {
        self.server_meta.extensions.iter().any(|raw| {
            let raw = raw.strip_suffix(".ts").unwrap_or(raw);
            raw.strip_prefix("pocket-")
                .unwrap_or(raw)
                .eq_ignore_ascii_case(name)
        })
    }

    /// The feature's extension runs: `feature_on("plan")` for `pocket-plan`. Before the first
    /// `hello` nothing is known, and everything counts as on. A server always runs a few.
    pub fn feature_on(&self, name: &str) -> bool {
        self.server_meta.extensions.is_empty() || self.extension_runs(name)
    }

    /// A module that only adds screens, such as `session-tags`: `server.ui` names it, not
    /// `server.extensions`.
    pub fn ui_module_on(&self, module: &str) -> bool {
        self.feature_on(module) || self.server_meta.ui.iter().any(|m| m.module == module)
    }

    /// The owner turned the module off, so it can have saved work. One that nobody chose, as in a
    /// new profile, has none. A server before 0.37 does not say.
    fn turned_off(&self, file: &str) -> bool {
        self.server_meta
            .choices
            .as_ref()
            .is_some_and(|choices| choices.off.iter().any(|off| off == file))
    }

    /// The server has the widget routes (`/api/things`), also while the extension is off.
    fn has_widget_routes(&self) -> bool {
        let version = self.server_meta.pocket_version.as_deref();
        version
            .and_then(|version| version.parse::<Version>().ok())
            .is_none_or(|version| {
                version >= WIDGETS_SINCE.parse().expect("a valid version")
            })
    }

    /// Pi can make widgets, or could before. The owner can open their page also without this.
    pub fn widgets_in_use(&self) -> bool {
        self.has_widget_routes() && (self.feature_on("things") || self.turned_off("things.ts"))
    }

    fn is_owner(&self) -> bool {
        self.user.role.eq_ignore_ascii_case("owner")
    }

    /// Pi can start subagents, or sessions have some that the board shows.
    fn subagents_available(&self) -> bool {
        self.feature_on("subagents")
            || self
                .active_room()
                .is_some_and(|room| !room.subagents.is_empty())
            || self.sessions.iter().any(|session| {
                session.subagents.as_ref().is_some_and(|counts| {
                    counts.iter().any(|(state, count)| {
                        *count > 0
                            && match state.as_str() {
                                "working" | "running" | "waiting" => true,
                                "failed" | "stopped" | "done" => !session.is_archived(),
                                _ => false,
                            }
                    })
                })
            })
    }

    /// Agent Teams has workers, or sessions are left from it, whose worktrees the release settings
    /// are about.
    pub fn workers_available(&self) -> bool {
        self.feature_on("agent-teams")
            || self
                .sessions
                .iter()
                .any(|s| s.linked_from.is_some() || s.linked_origin == Some(true))
    }

    /// Whether the feature behind a named action is there. `true` for an action that needs none.
    pub fn action_available(&self, action: &str) -> bool {
        let room = self.active_room();
        match action {
            "toggle-plan" => self.feature_on("plan"),
            "toggle-browser" => self.feature_on("browser"),
            "memory" => self.feature_on("memory"),
            "schedules" => self.feature_on("schedules"),
            "watch-pr" | "hooks" => self.feature_on("triggers"),
            "design" => self.feature_on("design"),
            "find-extensions" => self.feature_on("gallery"),
            "toggle-pip" => self.server_meta.pip,
            "agy-defaults" => self.feature_on("antigravity"),
            "agy-runs" => {
                self.feature_on("antigravity") || room.is_some_and(|r| !r.agy_runs.is_empty())
            }
            "ask-someone" => self.ui_module_on("ask-someone"),
            "edit-tags" | "filter-tags" => self.ui_module_on("session-tags"),
            "cleanup" => self.ui_module_on("session-cleanup"),
            "session-artifacts" => {
                self.feature_on("artifacts") || room.is_some_and(|r| !r.artifacts.is_empty())
            }
            "artifacts" => self.feature_on("artifacts") || self.turned_off("artifacts.ts"),
            "widgets" => self.widgets_in_use() || (self.has_widget_routes() && self.is_owner()),
            "subagents-board" | "toggle-subagents" => self.subagents_available(),
            "background" => {
                self.feature_on("background")
                    || room.is_some_and(|r| !r.background.is_empty())
                    || self
                        .active_session_item()
                        .is_some_and(|s| s.background.unwrap_or(0) > 0)
            }
            _ => true,
        }
    }

    /// The feature that the slash command needs, when that feature is off: its name for people.
    pub fn off_feature(&self, command: &str) -> Option<&'static str> {
        let (feature, title) = command_feature(command)?;
        let there = match feature {
            "artifacts" => self.action_available("session-artifacts"),
            "pip" => self.server_meta.pip,
            "background" => self.action_available("background"),
            "subagents" => self.action_available("subagents-board"),
            _ => self.ui_module_on(feature),
        };
        (!there).then_some(title)
    }
}

#[cfg(test)]
mod tests {
    use pp_protocol::types::{ExtensionChoices, SessionListItem};

    use super::*;

    /// The server of a new profile, with every feature off.
    fn bare() -> AppState {
        let mut state = AppState {
            connection_id: Some("c1".into()),
            ..AppState::default()
        };
        state.user.role = "owner".into();
        state.server_meta.extensions =
            vec!["pocket-core".into(), "pocket-prompt".into(), "pocket-updates".into()];
        state.server_meta.choices = Some(ExtensionChoices {
            on: vec!["updates.ts".into()],
            off: Vec::new(),
        });
        state
    }

    const GATED: &[&str] = &[
        "toggle-plan",
        "toggle-browser",
        "memory",
        "schedules",
        "hooks",
        "design",
        "find-extensions",
        "toggle-pip",
        "agy-runs",
        "ask-someone",
        "edit-tags",
        "cleanup",
        "session-artifacts",
        "artifacts",
        "subagents-board",
        "background",
    ];

    #[test]
    fn a_bare_server_has_no_control_of_a_feature() {
        let state = bare();
        for action in GATED {
            assert!(!state.action_available(action), "{action}");
        }
        for action in ["find", "extensions", "widgets"] {
            assert!(state.action_available(action), "{action}");
        }
        assert_eq!(state.off_feature("plan"), Some("Plan mode"));
        assert_eq!(state.off_feature("model"), None);
        assert!(!state.workers_available());
    }

    #[test]
    fn widgets_need_a_server_that_has_their_routes() {
        let mut state = bare();
        for (version, there) in [("0.36.7", false), ("0.37.0-beta.1", true), ("0.37.0", true)] {
            state.server_meta.pocket_version = Some(version.into());
            assert_eq!(state.action_available("widgets"), there, "{version}");
        }
    }

    #[test]
    fn a_control_comes_and_goes_with_its_extension() {
        let mut state = bare();
        state.server_meta.extensions.push("pocket-plan".into());
        assert!(state.action_available("toggle-plan"));
        assert_eq!(state.off_feature("plan"), None);
        assert!(!state.action_available("memory"));
        state.server_meta.extensions.pop();
        assert!(!state.action_available("toggle-plan"));
    }

    #[test]
    fn saved_work_stays_in_reach() {
        let mut state = bare();
        state.user.role = "guest".into();
        assert!(!state.action_available("artifacts"));
        assert!(!state.action_available("widgets"));
        state.server_meta.choices = Some(ExtensionChoices {
            on: Vec::new(),
            off: vec!["artifacts.ts".into(), "things.ts".into()],
        });
        assert!(state.action_available("artifacts"));
        assert!(state.action_available("widgets"));

        // A server before 0.37 sends no choices.
        state.server_meta.choices = None;
        assert!(!state.action_available("artifacts"));

        state.sessions.push(SessionListItem {
            id: 1,
            background: Some(1),
            subagents: Some([("done".to_string(), 1)].into()),
            ..Default::default()
        });
        state.active_session = Some(1);
        assert!(state.action_available("background"));
        assert!(state.action_available("subagents-board"));
    }

    #[test]
    fn the_catalog_names_only_what_it_has() {
        assert!(FEATURES.features.len() > 30);
        for feature in &FEATURES.features {
            assert!(FEATURES.groups.contains(&feature.group), "{}", feature.file);
            for need in &feature.needs {
                assert!(FEATURES.get(need).is_some(), "{} needs {need}", feature.file);
            }
        }
    }
}
