//! Server version warning (X-01) and feature compatibility table (X-42): a banner at the top of
//! the main pane when the connected Pi Pocket server reports a version outside
//! `pp_protocol::compat::SUPPORTED_SERVER_RANGE`, plus a table of server-versioned features so
//! controls that rely on newer routes can be gated and listed in the older-server banner.

use pp_protocol::compat::{ServerCompat, Version, check_server_version, supported_label};
use pp_state::ConnectionStatus;
use rune::{Cursor, El, row, text};
use rune_kit::Kit;

use super::icons;
use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;

/// A desktop feature whose server routes were introduced in a specific Pi Pocket release.
///
/// Follow-up packages can gate UI controls with [`feature_available`] or
/// [`server_feature_available`] so older servers do not trigger 404s.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ServerFeature {
    /// Worktree preview & pre-creation space checks and owner worktree settings (Pi Pocket 0.36.0).
    WorktreePreview,
    /// Worktree inventory and automatic worktree cleanup in Session cleanup (Pi Pocket 0.35.0).
    WorktreeCleanup,
    /// Per-model auto-compaction threshold (Pi Pocket 0.33.2).
    ModelAutoCompact,
    /// Download a viewed artifact version (Pi Pocket 0.33.2).
    ArtifactDownload,
    /// Cross-device read state sync (Pi Pocket 0.33.0).
    CrossDeviceSeen,
    /// Assistant mode / Ask PiP turns (Pi Pocket 0.32.0).
    AssistantMode,
    /// Antigravity delegated runs (Pi Pocket 0.32.0).
    Antigravity,
    /// Voice dictation via Hush (Pi Pocket 0.32.0).
    VoiceDictation,
    /// Voice read-aloud via Pippen Voice (Pi Pocket 0.32.0).
    VoiceReadAloud,
    /// Usage tracking and refresh (Pi Pocket 0.31.0).
    Usage,
    /// Classifier models, local classifier setup, and Classifier Hub activity (Pi Pocket 0.31.0).
    ClassifierHub,
    /// Gondolin VM sandboxes (Pi Pocket 0.31.0).
    Gondolin,
    /// Interactive surfaces actions (Pi Pocket 0.31.0).
    Surfaces,
    /// Background jobs supervision (Pi Pocket 0.31.0).
    BackgroundJobs,
    /// Hide / quiet sessions (Pi Pocket 0.31.0).
    HiddenSessions,
    /// Scheduled session purge on restart (Pi Pocket 0.31.0).
    ScheduledSessionPurge,
    /// One-time sign-in link for "Open in web app" (Pi Pocket 0.30.0).
    SignInLink,
    /// Session cleanup plan, remove, and worktree clean-up (Pi Pocket 0.30.0).
    SessionCleanup,
    /// Delete an artifact (Pi Pocket 0.30.0).
    ArtifactDelete,
    /// Pocket Relay connectors (Pi Pocket 0.29.0).
    PocketRelay,
    /// Design System tokens, checks, docs, and export (Pi Pocket 0.27.0).
    DesignSystem,
    /// Design Studio workspace, comments, tweaks, and export (Pi Pocket 0.26.0).
    DesignStudio,
}

/// One row of [`SERVER_FEATURES`]: a feature and the first Pi Pocket server version that shipped
/// its routes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FeatureRequirement {
    pub feature: ServerFeature,
    /// Short human-readable name shown in the compatibility banner.
    pub label: &'static str,
    /// Minimum server release (`(major, minor, patch)`) that provides this feature's routes.
    pub min_version_parts: (u64, u64, u64),
}

impl FeatureRequirement {
    /// Minimum [`Version`] that supports this feature.
    pub const fn min_version(&self) -> Version {
        let (major, minor, patch) = self.min_version_parts;
        Version::new(major, minor, patch)
    }

    /// Short display string for the minimum version (`0.36` when patch is 0, else `0.33.2`).
    pub fn short_version(&self) -> String {
        format_short_version(self.min_version_parts)
    }
}

fn format_short_version((major, minor, patch): (u64, u64, u64)) -> String {
    if patch == 0 {
        format!("{major}.{minor}")
    } else {
        format!("{major}.{minor}.{patch}")
    }
}

/// Version-gated desktop features, newest server requirement first.
///
/// Derived from `crates/pp-protocol/tests/fixtures/server-routes-0.36.1.json` and the Pi Pocket
/// server release history (`v0.26.0` through `v0.36.1`).
pub const SERVER_FEATURES: &[FeatureRequirement] = &[
    FeatureRequirement {
        feature: ServerFeature::WorktreePreview,
        label: "Worktree preview & settings",
        min_version_parts: (0, 36, 0),
    },
    FeatureRequirement {
        feature: ServerFeature::WorktreeCleanup,
        label: "Worktree cleanup",
        min_version_parts: (0, 35, 0),
    },
    FeatureRequirement {
        feature: ServerFeature::ModelAutoCompact,
        label: "Per-model auto-compaction",
        min_version_parts: (0, 33, 2),
    },
    FeatureRequirement {
        feature: ServerFeature::ArtifactDownload,
        label: "Artifact download",
        min_version_parts: (0, 33, 2),
    },
    FeatureRequirement {
        feature: ServerFeature::CrossDeviceSeen,
        label: "Cross-device read state",
        min_version_parts: (0, 33, 0),
    },
    FeatureRequirement {
        feature: ServerFeature::AssistantMode,
        label: "Assistant mode (PiP)",
        min_version_parts: (0, 32, 0),
    },
    FeatureRequirement {
        feature: ServerFeature::Antigravity,
        label: "Antigravity runs",
        min_version_parts: (0, 32, 0),
    },
    FeatureRequirement {
        feature: ServerFeature::VoiceDictation,
        label: "Voice dictation (Hush)",
        min_version_parts: (0, 32, 0),
    },
    FeatureRequirement {
        feature: ServerFeature::VoiceReadAloud,
        label: "Voice read-aloud (Pippen Voice)",
        min_version_parts: (0, 32, 0),
    },
    FeatureRequirement {
        feature: ServerFeature::Usage,
        label: "Usage tracking",
        min_version_parts: (0, 31, 0),
    },
    FeatureRequirement {
        feature: ServerFeature::ClassifierHub,
        label: "Classifier models",
        min_version_parts: (0, 31, 0),
    },
    FeatureRequirement {
        feature: ServerFeature::Gondolin,
        label: "Gondolin sandboxes",
        min_version_parts: (0, 31, 0),
    },
    FeatureRequirement {
        feature: ServerFeature::Surfaces,
        label: "Interactive surfaces",
        min_version_parts: (0, 31, 0),
    },
    FeatureRequirement {
        feature: ServerFeature::BackgroundJobs,
        label: "Background jobs",
        min_version_parts: (0, 31, 0),
    },
    FeatureRequirement {
        feature: ServerFeature::HiddenSessions,
        label: "Hide sessions",
        min_version_parts: (0, 31, 0),
    },
    FeatureRequirement {
        feature: ServerFeature::ScheduledSessionPurge,
        label: "Scheduled session purge",
        min_version_parts: (0, 31, 0),
    },
    FeatureRequirement {
        feature: ServerFeature::SignInLink,
        label: "Open in web app",
        min_version_parts: (0, 30, 0),
    },
    FeatureRequirement {
        feature: ServerFeature::SessionCleanup,
        label: "Session cleanup",
        min_version_parts: (0, 30, 0),
    },
    FeatureRequirement {
        feature: ServerFeature::ArtifactDelete,
        label: "Artifact delete",
        min_version_parts: (0, 30, 0),
    },
    FeatureRequirement {
        feature: ServerFeature::PocketRelay,
        label: "Pocket Relay",
        min_version_parts: (0, 29, 0),
    },
    FeatureRequirement {
        feature: ServerFeature::DesignSystem,
        label: "Design System",
        min_version_parts: (0, 27, 0),
    },
    FeatureRequirement {
        feature: ServerFeature::DesignStudio,
        label: "Design Studio",
        min_version_parts: (0, 26, 0),
    },
];

/// Looks up the [`FeatureRequirement`] entry for `feature`.
#[allow(dead_code)] // Exported for follow-up UI gating packages (X-42).
pub fn feature_requirement(feature: ServerFeature) -> &'static FeatureRequirement {
    SERVER_FEATURES
        .iter()
        .find(|entry| entry.feature == feature)
        .expect("every ServerFeature variant must be listed in SERVER_FEATURES")
}

/// Returns `true` when a server reporting `server_version` supports `feature`.
///
/// When `server_version` is `None`, blank, or not valid SemVer (for example in demo mode, before
/// `hello` arrives, or on an unversioned dev build), this returns `true` so controls are only
/// hidden when the server is known to be older than the feature's minimum version.
#[allow(dead_code)] // Exported for follow-up UI gating packages (X-42).
pub fn feature_available(feature: ServerFeature, server_version: Option<&str>) -> bool {
    let raw = server_version.map(str::trim).filter(|s| !s.is_empty());
    let Some(raw) = raw else {
        return true;
    };
    let Ok(version) = raw.parse::<Version>() else {
        return true;
    };
    version >= feature_requirement(feature).min_version()
}

/// Convenience wrapper around [`feature_available`] for the currently connected server.
///
/// Returns `true` in demo mode, while disconnected, or before `hello` arrives.
#[allow(dead_code)] // Exported for follow-up UI gating packages (X-42).
pub fn server_feature_available(s: &DesktopState, feature: ServerFeature) -> bool {
    if s.app.demo_mode
        || s.app.connection_id.is_none()
        || !matches!(s.app.connection, ConnectionStatus::Connected { .. })
    {
        return true;
    }
    feature_available(feature, s.app.server_meta.pocket_version.as_deref())
}

/// All features in [`SERVER_FEATURES`] whose minimum server version is newer than `server_version`.
pub fn missing_features(server_version: &Version) -> Vec<&'static FeatureRequirement> {
    SERVER_FEATURES
        .iter()
        .filter(|entry| *server_version < entry.min_version())
        .collect()
}

/// All features unavailable on the currently connected server (empty unless connected to an older
/// server whose reported version is below at least one entry in [`SERVER_FEATURES`]).
#[allow(dead_code)] // Exported for follow-up UI gating packages (X-42).
pub fn missing_features_for_state(s: &DesktopState) -> Vec<&'static FeatureRequirement> {
    match connected_server_compat(s) {
        Some(ServerCompat::Older { version }) => missing_features(&version),
        _ => Vec::new(),
    }
}

/// The compatibility of the connected server, or `None` before the server's `hello` arrives, while
/// the connection is down, and in demo mode.
pub fn connected_server_compat(s: &DesktopState) -> Option<ServerCompat> {
    if s.app.demo_mode
        || s.app.connection_id.is_none()
        || !matches!(s.app.connection, ConnectionStatus::Connected { .. })
    {
        return None;
    }
    Some(check_server_version(
        s.app.server_meta.pocket_version.as_deref(),
    ))
}

/// The key that a dismissal is stored under: the version the server reports (empty when none).
fn dismiss_key(s: &DesktopState) -> String {
    s.app
        .server_meta
        .pocket_version
        .as_deref()
        .map(str::trim)
        .unwrap_or_default()
        .to_string()
}

/// Builds the warning string for an older server, naming the unavailable features when any routes
/// are missing for `version`.
fn older_server_warning(version: &Version, fallback: String) -> String {
    let missing = missing_features(version);
    if missing.is_empty() {
        return fallback;
    }
    let highest_needed = missing
        .iter()
        .max_by_key(|entry| entry.min_version_parts)
        .map(|entry| entry.short_version())
        .unwrap_or_else(supported_label);
    let names: Vec<&str> = missing.iter().map(|entry| entry.label).collect();
    let label = supported_label();
    format!(
        "Pi Pocket server {version} is older than this app supports ({label}). \
         Needs Pi Pocket {highest_needed} or newer: {}. Update the server.",
        names.join(", ")
    )
}

/// The banner text, or `None` when the server is supported or the user dismissed the warning for
/// this server version.
pub fn server_compat_banner_text(s: &DesktopState) -> Option<String> {
    let compat = connected_server_compat(s)?;
    let warning = compat.warning()?;
    if s.server_compat_dismissed.as_deref() == Some(dismiss_key(s).as_str()) {
        return None;
    }
    match &compat {
        ServerCompat::Older { version } => Some(older_server_warning(version, warning)),
        _ => Some(warning),
    }
}

/// The warning banner, or `None` when there is nothing to show.
pub fn render_server_compat_banner(s: &DesktopState, k: &Kit) -> Option<El> {
    let message = server_compat_banner_text(s)?;
    let t = k.ext::<PocketTokens>().into_owned();

    let dismiss = row()
        .key("server-compat-dismiss")
        .role("button")
        .label("Dismiss the server version warning")
        .help("Hide until the server version changes")
        .cursor(Cursor::Pointer)
        .hit()
        .size(24.0, 24.0)
        .center()
        .radius(t.r_control)
        .hover_fill(k.c.hover)
        .on_press(|s: &mut DesktopState| {
            s.server_compat_dismissed = Some(dismiss_key(s));
        })
        .child(icons::svg(&icons::CLOSE, 13.0, t.muted));

    Some(
        row()
            .key("server-compat-banner")
            .role("status")
            .label(message.clone())
            .w_full()
            .items_center()
            .gap(8.0)
            .px(12.0)
            .py(6.0)
            .fill(t.warn_soft)
            .border_sides([0.0, 0.0, 1.0, 0.0], t.warn.alpha(0.5))
            .child(icons::svg(&icons::ALERT, 15.0, t.warn))
            .child(
                text(message)
                    .font(k.ty.small)
                    .color(t.text)
                    .flow()
                    .grow(1.0),
            )
            .child(dismiss),
    )
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;
    use pp_protocol::compat::TESTED_SERVER_VERSION;
    use rune::{Env, Runtime};

    use crate::text_flow::check::assert_no_horizontal_overflow;

    #[inline(never)]
    fn connected(version: Option<&str>) -> DesktopState {
        let mut s = DesktopState::default();
        s.app.demo_mode = false;
        s.app.connection_id = Some("conn-1".into());
        s.app.connection = ConnectionStatus::Connected {
            url: "http://127.0.0.1:8787".into(),
        };
        s.app.server_meta.pocket_version = version.map(str::to_string);
        s
    }

    #[inline(never)]
    fn banner_for_version(version: &str) -> String {
        let s = connected(Some(version));
        server_compat_banner_text(&s).expect("expected older-server banner")
    }

    #[inline(never)]
    fn assert_banner_layout_fits(version: &str, viewport: (f32, f32), label: &str) {
        let s = connected(Some(version));
        let mut rt = Runtime::new(s, crate::ui::render_root, viewport, Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }
        let banner = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some("server-compat-banner"))
            .unwrap_or_else(|| panic!("{label}: expected server-compat-banner in element tree"));
        assert!(
            banner.rect[2] > 0.0 && banner.rect[3] > 0.0,
            "{label}: expected non-zero banner rect, got {:?}",
            banner.rect
        );
        assert_no_horizontal_overflow(&rt, "server-compat-banner", label);
    }

    #[test]
    fn no_banner_for_a_supported_server() {
        let s = connected(Some(TESTED_SERVER_VERSION));
        assert!(connected_server_compat(&s).is_some_and(|c| c.is_supported()));
        assert_eq!(server_compat_banner_text(&s), None);
    }

    #[test]
    fn banner_for_newer_older_and_unknown_servers() {
        let newer = server_compat_banner_text(&connected(Some("9.0.0"))).unwrap();
        assert!(
            newer.contains("9.0.0") && newer.contains("newer"),
            "{newer}"
        );

        let old = connected(Some("0.1.0"));
        let older = server_compat_banner_text(&old).unwrap();
        assert!(
            older.contains("0.1.0") && older.contains("older"),
            "{older}"
        );
        assert!(matches!(
            connected_server_compat(&old),
            Some(ServerCompat::Older { .. })
        ));

        assert!(server_compat_banner_text(&connected(None)).is_some());
    }

    #[test]
    fn no_banner_before_hello_offline_or_in_demo() {
        let mut s = connected(Some("9.0.0"));
        s.app.connection_id = None;
        assert_eq!(server_compat_banner_text(&s), None);

        let mut s = connected(Some("9.0.0"));
        s.app.connection = ConnectionStatus::Disconnected;
        assert_eq!(server_compat_banner_text(&s), None);

        let mut s = connected(Some("9.0.0"));
        s.app.demo_mode = true;
        assert_eq!(server_compat_banner_text(&s), None);
    }

    #[test]
    fn dismissal_lasts_until_the_version_changes() {
        let mut s = connected(Some("9.0.0"));
        s.server_compat_dismissed = Some("9.0.0".into());
        assert_eq!(server_compat_banner_text(&s), None);
        s.app.server_meta.pocket_version = Some("9.1.0".into());
        assert!(server_compat_banner_text(&s).is_some());
    }

    #[inline(never)]
    fn check_state_gating(
        version: Option<&str>,
        demo: bool,
        connected_ok: bool,
    ) -> (bool, bool, usize) {
        let mut s = connected(version);
        s.app.demo_mode = demo;
        if !connected_ok {
            s.app.connection = ConnectionStatus::Disconnected;
        }
        (
            server_feature_available(&s, ServerFeature::WorktreePreview),
            server_feature_available(&s, ServerFeature::WorktreeCleanup),
            missing_features_for_state(&s).len(),
        )
    }

    #[test]
    fn t30_x42_feature_table_hides_newer_routes_for_old_version() {
        // Table integrity: unique variants, descending min_version, non-empty labels, and every
        // feature is available on the tested server version.
        let mut seen = HashSet::new();
        for pair in SERVER_FEATURES.windows(2) {
            assert!(
                pair[0].min_version() >= pair[1].min_version(),
                "SERVER_FEATURES must stay sorted newest-first: {:?} < {:?}",
                pair[0].min_version(),
                pair[1].min_version()
            );
        }
        for entry in SERVER_FEATURES {
            assert!(
                seen.insert(entry.feature),
                "duplicate feature in SERVER_FEATURES: {:?}",
                entry.feature
            );
            assert!(
                !entry.label.trim().is_empty(),
                "empty label for {:?}",
                entry.feature
            );
            assert!(
                feature_available(entry.feature, Some(TESTED_SERVER_VERSION)),
                "{:?} must be available on TESTED_SERVER_VERSION ({TESTED_SERVER_VERSION})",
                entry.feature
            );
        }

        // Exact boundary checks across release versions.
        assert!(feature_available(
            ServerFeature::WorktreePreview,
            Some("0.36.1")
        ));
        assert!(feature_available(
            ServerFeature::WorktreePreview,
            Some("0.36.0")
        ));
        assert!(!feature_available(
            ServerFeature::WorktreePreview,
            Some("0.36.0-beta.1")
        ));
        assert!(!feature_available(
            ServerFeature::WorktreePreview,
            Some("0.35.0")
        ));
        assert!(!feature_available(
            ServerFeature::WorktreePreview,
            Some("v0.35.0")
        ));

        assert!(feature_available(
            ServerFeature::WorktreeCleanup,
            Some("0.35.0")
        ));
        assert!(!feature_available(
            ServerFeature::WorktreeCleanup,
            Some("0.34.0")
        ));

        assert!(feature_available(
            ServerFeature::ModelAutoCompact,
            Some("0.33.2")
        ));
        assert!(!feature_available(
            ServerFeature::ModelAutoCompact,
            Some("0.33.1")
        ));
        assert!(feature_available(
            ServerFeature::ArtifactDownload,
            Some("0.33.2")
        ));
        assert!(!feature_available(
            ServerFeature::ArtifactDownload,
            Some("0.33.0")
        ));

        assert!(feature_available(
            ServerFeature::CrossDeviceSeen,
            Some("0.33.0")
        ));
        assert!(!feature_available(
            ServerFeature::CrossDeviceSeen,
            Some("0.32.0")
        ));

        assert!(feature_available(ServerFeature::Antigravity, Some("0.32.0")));
        assert!(!feature_available(
            ServerFeature::Antigravity,
            Some("0.31.3")
        ));
        assert!(feature_available(
            ServerFeature::AssistantMode,
            Some("0.32.0")
        ));
        assert!(!feature_available(
            ServerFeature::AssistantMode,
            Some("0.31.0")
        ));

        assert!(feature_available(ServerFeature::Usage, Some("0.31.0")));
        assert!(!feature_available(ServerFeature::Usage, Some("0.30.0")));

        assert!(feature_available(
            ServerFeature::SessionCleanup,
            Some("0.30.0")
        ));
        assert!(!feature_available(
            ServerFeature::SessionCleanup,
            Some("0.29.0")
        ));
        assert!(feature_available(ServerFeature::PocketRelay, Some("0.29.0")));
        assert!(!feature_available(
            ServerFeature::PocketRelay,
            Some("0.28.0")
        ));
        assert!(feature_available(
            ServerFeature::DesignSystem,
            Some("0.27.0")
        ));
        assert!(!feature_available(
            ServerFeature::DesignSystem,
            Some("0.26.0")
        ));
        assert!(feature_available(
            ServerFeature::DesignStudio,
            Some("0.26.0")
        ));
        assert!(!feature_available(
            ServerFeature::DesignStudio,
            Some("0.25.0")
        ));

        // Newer, missing, or unparseable server versions do not hide controls.
        assert!(feature_available(
            ServerFeature::WorktreePreview,
            Some("0.37.0")
        ));
        assert!(feature_available(ServerFeature::WorktreePreview, None));
        assert!(feature_available(ServerFeature::WorktreePreview, Some("")));
        assert!(feature_available(
            ServerFeature::WorktreePreview,
            Some("dev")
        ));

        // DesktopState helper gates only when connected (non-demo) to an older server.
        assert_eq!(
            check_state_gating(Some("0.35.0"), false, true),
            (false, true, 1)
        );
        assert_eq!(
            check_state_gating(Some("0.34.0"), false, true),
            (false, false, 2)
        );
        assert_eq!(
            check_state_gating(Some("0.36.1"), false, true),
            (true, true, 0)
        );
        assert_eq!(
            check_state_gating(Some("0.34.0"), true, true),
            (true, true, 0)
        );
        assert_eq!(
            check_state_gating(Some("0.34.0"), false, false),
            (true, true, 0)
        );
        assert_eq!(
            feature_requirement(ServerFeature::WorktreePreview).short_version(),
            "0.36"
        );
        assert_eq!(
            feature_requirement(ServerFeature::ModelAutoCompact).short_version(),
            "0.33.2"
        );
    }

    #[test]
    fn t30_x42_banner_lists_missing_features() {
        let b35 = banner_for_version("0.35.0");
        assert!(
            b35.contains("Needs Pi Pocket 0.36 or newer:"),
            "expected 'Needs Pi Pocket 0.36 or newer:' in banner, got: {b35}"
        );
        assert!(
            b35.contains("Worktree preview & settings"),
            "expected 0.36 feature listed for 0.35.0 server, got: {b35}"
        );
        assert!(
            !b35.contains("Worktree cleanup"),
            "0.35.0 already has Worktree cleanup, should not list it: {b35}"
        );
        assert!(
            !b35.contains("Some features may not work"),
            "older banner should list specific missing features, got: {b35}"
        );

        let b34 = banner_for_version("0.34.0");
        assert!(
            b34.contains("Needs Pi Pocket 0.36 or newer:")
                && b34.contains("Worktree preview & settings")
                && b34.contains("Worktree cleanup"),
            "expected 0.36 and 0.35 features listed for 0.34.0 server, got: {b34}"
        );
        assert!(
            !b34.contains("Per-model auto-compaction"),
            "0.34.0 already has Per-model auto-compaction (0.33.2), got: {b34}"
        );

        let b31 = banner_for_version("0.31.0");
        assert!(
            b31.contains("Per-model auto-compaction")
                && b31.contains("Artifact download")
                && b31.contains("Antigravity runs"),
            "expected 0.32/0.33.2 features listed for 0.31.0 server, got: {b31}"
        );
        assert!(
            !b31.contains("Usage tracking"),
            "0.31.0 already has Usage tracking, got: {b31}"
        );

        // 0.36.0 is below the 0.36.1 pin but already has every 0.36.0 route, so it falls back
        // to the generic older-server warning without falsely claiming features are missing.
        let b36_0 = banner_for_version("0.36.0");
        assert!(
            b36_0.contains("0.36.0")
                && b36_0.contains("older")
                && !b36_0.contains("Needs Pi Pocket"),
            "expected fallback warning for 0.36.0, got: {b36_0}"
        );

        // Headless Rune layout proof: long older-server banner wraps cleanly with no horizontal
        // overflow at both desktop and narrow widths.
        assert_banner_layout_fits("0.34.0", (1280.0, 800.0), "older-banner-0.34-1280");
        assert_banner_layout_fits("0.25.0", (760.0, 640.0), "older-banner-0.25-760");
    }
}
