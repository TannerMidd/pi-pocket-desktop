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
pub fn feature_requirement(feature: ServerFeature) -> &'static FeatureRequirement {
    SERVER_FEATURES
        .iter()
        .find(|entry| entry.feature == feature)
        .expect("every ServerFeature variant must be listed in SERVER_FEATURES")
}

/// Tooltip / reason text for a control gated by `feature`.
pub fn feature_needs_version(feature: ServerFeature) -> String {
    format!(
        "Needs Pi Pocket {} or newer",
        feature_requirement(feature).short_version()
    )
}

/// Returns `true` when a server reporting `server_version` supports `feature`.
///
/// When `server_version` is `None`, blank, or not valid SemVer (for example in demo mode, before
/// `hello` arrives, or on an unversioned dev build), this returns `true` so controls are only
/// hidden when the server is known to be older than the feature's minimum version.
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
/// `false` also for a feature that the owner turned off in Extensions. Returns `true` in demo mode,
/// while disconnected, or before `hello` arrives.
pub fn server_feature_available(s: &DesktopState, feature: ServerFeature) -> bool {
    if s.app.demo_mode
        || s.app.connection_id.is_none()
        || !matches!(s.app.connection, ConnectionStatus::Connected { .. })
    {
        return true;
    }
    feature_available(feature, s.app.server_meta.pocket_version.as_deref())
        && match feature {
            ServerFeature::DesignStudio | ServerFeature::DesignSystem => s.app.feature_on("design"),
            ServerFeature::AssistantMode => s.app.server_meta.pip,
            _ => true,
        }
}

/// Compact bitmask of [`SERVER_FEATURES`] availability for memo keys (`ui/memo_versions.rs`).
pub fn feature_mask(s: &DesktopState) -> u32 {
    let mut mask = 0u32;
    for (idx, entry) in SERVER_FEATURES.iter().enumerate() {
        if server_feature_available(s, entry.feature) {
            mask |= 1u32 << idx;
        }
    }
    mask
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

    // -----------------------------------------------------------------------
    // T-109 (X-247): Older server hides or disables controls for each feature
    // -----------------------------------------------------------------------

    #[inline(never)]
    fn connected_owner_with_room(version: &str) -> DesktopState {
        let mut s = DesktopState::new_with_demo(None, None, false);
        s.app.demo_mode = false;
        s.app.connection_id = Some("conn-1".into());
        s.app.connection = ConnectionStatus::Connected {
            url: "http://127.0.0.1:8787".into(),
        };
        let mut room = pp_state::RoomState::default();
        room.header.id = 101;
        room.header.title = "Compat test session".into();
        room.header.cwd = "/tmp/repo".into();
        room.agent.cwd = "/tmp/repo".into();
        room.agent.model = Some(pp_protocol::types::ModelRef {
            provider: "anthropic".into(),
            model_id: "claude-sonnet-4".into(),
        });
        s.app.rooms.insert(101, room);
        s.app.sessions.push(pp_protocol::types::SessionListItem {
            id: 101,
            title: Some("Compat test session".into()),
            cwd: "/tmp/repo".into(),
            updated_at: 10_000,
            ..Default::default()
        });
        s.app.active_session = Some(101);
        s.app.user.role = "owner".into();
        s.app.server_meta.pocket_version = Some(version.to_string());
        s.app.server_meta.pip = true;
        s.app.server_meta.extensions = vec![
            "pocket-design.ts".into(),
            "antigravity.ts".into(),
            "pocket-relay.ts".into(),
            "gondolin.ts".into(),
        ];
        s.app.server_meta.ui = vec![
            pp_protocol::types::ExtensionUiModuleInfo {
                module: "session-cleanup".into(),
                title: "Session cleanup".into(),
                url: "/x/session-cleanup".into(),
                tools: Vec::new(),
            },
            pp_protocol::types::ExtensionUiModuleInfo {
                module: "pocket-relay".into(),
                title: "Pocket Relay".into(),
                url: "/x/pocket-relay".into(),
                tools: Vec::new(),
            },
            pp_protocol::types::ExtensionUiModuleInfo {
                module: "gondolin".into(),
                title: "Gondolin".into(),
                url: "/x/gondolin".into(),
                tools: Vec::new(),
            },
            pp_protocol::types::ExtensionUiModuleInfo {
                module: "custom-web".into(),
                title: "Custom Web".into(),
                url: "/x/custom-web".into(),
                tools: Vec::new(),
            },
        ];
        s
    }

    #[inline(never)]
    fn run_frames(s: DesktopState) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(s, crate::ui::render_root, (1280.0, 800.0), Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }
        rt
    }

    fn has_key(rt: &Runtime<DesktopState>, key: &str) -> bool {
        rt.elements()
            .into_iter()
            .any(|e| !e.exiting && e.key.as_deref() == Some(key))
    }

    fn has_key_prefix(rt: &Runtime<DesktopState>, prefix: &str) -> bool {
        rt.elements()
            .into_iter()
            .any(|e| !e.exiting && e.key.as_deref().is_some_and(|k| k.starts_with(prefix)))
    }

    fn has_key_suffix(rt: &Runtime<DesktopState>, suffix: &str) -> bool {
        rt.elements()
            .into_iter()
            .any(|e| !e.exiting && e.key.as_deref().is_some_and(|k| k.ends_with(suffix)))
    }

    #[inline(never)]
    fn cleanup_sections_at(version: &str) -> (bool, bool, bool) {
        let mut s = connected_owner_with_room(version);
        s.cleanup_plan = Some(pp_protocol::types::CleanupPlanResponse {
            sessions: vec![serde_json::json!({
                "id": 42,
                "title": "Archived chat",
                "bytes": 1024,
            })],
            storage: serde_json::json!({
                "fileBytes": 4096,
                "pendingPurge": 2,
            }),
            job: None,
            auto_cleanup: None,
        });
        s.open_overlay(crate::app_state::Overlay::SessionCleanup);
        let rt = run_frames(s);
        assert_no_horizontal_overflow(&rt, "cleanup-scroll", &format!("cleanup-{version}"));
        (
            has_key(&rt, "cleanup-worktree-inventory"),
            has_key(&rt, "cleanup-auto-section"),
            has_key(&rt, "cleanup-database-section"),
        )
    }

    #[test]
    fn t109_x247_old_server_hides_worktree_cleanup() {
        // 0.34.0 (< 0.35.0): hides Worktree inventory and Automatic worktree cleanup,
        // while keeping Database purge scheduling (0.31.0).
        assert_eq!(
            cleanup_sections_at("0.34.0"),
            (false, false, true),
            "0.34.0 must hide WorktreeCleanup sections while keeping ScheduledSessionPurge"
        );
        // 0.35.0: shows both WorktreeCleanup sections and ScheduledSessionPurge.
        assert_eq!(
            cleanup_sections_at("0.35.0"),
            (true, true, true),
            "0.35.0 must show WorktreeCleanup sections"
        );
        // 0.30.0 (< 0.31.0): hides ScheduledSessionPurge as well.
        assert_eq!(
            cleanup_sections_at("0.30.0"),
            (false, false, false),
            "0.30.0 must hide ScheduledSessionPurge and WorktreeCleanup"
        );
    }

    #[inline(never)]
    fn settings_controls_at(version: &str) -> (bool, bool, bool) {
        let mut s = connected_owner_with_room(version);
        s.open_settings_section(crate::app_state::SettingsSection::Models);
        let rt = run_frames(s);
        let auto_compact = has_key(&rt, "settings-ac-save");
        let classifier = has_key(&rt, "settings-clf-none");
        drop(rt);

        let mut s = connected_owner_with_room(version);
        s.open_settings_section(crate::app_state::SettingsSection::Runtime);
        let rt = run_frames(s);
        (
            has_key(&rt, "settings-wt-enabled"),
            auto_compact,
            classifier,
        )
    }

    #[inline(never)]
    fn context_auto_compact_at(version: &str) -> bool {
        let mut s = connected_owner_with_room(version);
        s.app.active_modal = Some(pp_state::ActiveModal::ContextInfo);
        let rt = run_frames(s);
        has_key(&rt, "ctx-ac-save")
    }

    #[inline(never)]
    fn worktree_preview_controls_at(version: &str) -> (bool, bool, bool) {
        let mut s = connected_owner_with_room(version);
        s.open_overlay(crate::app_state::Overlay::Worktree);
        let rt = run_frames(s);
        let has_refresh = has_key(&rt, "wt-refresh-preview");
        drop(rt);

        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let mut s2 = connected_owner_with_room(version);
        s2.cmd_tx = Some(tx);
        s2.app.new_session_cwd = "/tmp/repo".into();
        s2.new_session_cwd_edit.replace_text("/tmp/repo");
        s2.app.new_session_worktree = true;
        s2.app.active_modal = Some(pp_state::ActiveModal::NewSession);
        let rt2 = run_frames(s2);
        let start_disabled = rt2
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some("new-session-start-btn"))
            .is_some_and(|e| e.disabled);
        let mut sent_preview = false;
        while let Ok(cmd) = rx.try_recv() {
            if matches!(cmd, crate::worker::BackendCommand::LoadWorktreePreview { .. }) {
                sent_preview = true;
            }
        }
        (has_refresh, start_disabled, sent_preview)
    }

    #[inline(never)]
    fn artifact_viewer_controls_at(version: &str) -> (bool, bool) {
        let mut s = connected_owner_with_room(version);
        let cid = s.app.active_session.unwrap_or(1);
        s.artifact_viewer = Some(crate::app_state::ArtifactViewerState {
            conv_id: cid,
            artifact_id: "hero.html".into(),
            title: "Hero".into(),
            artifact_type: "html".into(),
            version: 1,
            versions: 1,
            content: Some("<h1>Hi</h1>".into()),
            loading: false,
            share_open: false,
            share_hours: Some(24),
            share_follow_newest: true,
        });
        s.open_overlay(crate::app_state::Overlay::ArtifactViewer);
        let rt = run_frames(s);
        (
            has_key(&rt, "artifact-download-btn"),
            has_key(&rt, "artifact-open-design"),
        )
    }

    #[inline(never)]
    fn cross_device_seen_emits_at(version: &str) -> bool {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let mut s = connected_owner_with_room(version);
        s.cmd_tx = Some(tx);
        let cid = s.app.active_session.unwrap_or(1);
        s.maybe_mark_seen(cid);
        let mut sent = false;
        while let Ok(cmd) = rx.try_recv() {
            if matches!(cmd, crate::worker::BackendCommand::MarkSeen { .. }) {
                sent = true;
            }
        }
        sent
    }

    #[inline(never)]
    fn session_menu_control_at(version: &str, query: &str, key: &str) -> bool {
        let mut s = connected_owner_with_room(version);
        s.app.active_modal = Some(pp_state::ActiveModal::SessionMenu);
        crate::ui::overlays::filter_menu(&mut s, query);
        let rt = run_frames(s);
        has_key(&rt, key)
    }

    #[inline(never)]
    fn inspector_tabs_at(version: &str) -> (bool, bool) {
        let mut s = connected_owner_with_room(version);
        s.app.inspector = pp_state::InspectorTab::Files;
        let rt = run_frames(s);
        (has_key(&rt, "insp-tab-PiP"), has_key(&rt, "insp-tab-Design"))
    }

    #[inline(never)]
    fn launcher_action_present_at(version: &str, query: &str, action_id: &str) -> bool {
        let mut s = connected_owner_with_room(version);
        s.app.launcher_open = true;
        s.app.launcher_query = query.to_string();
        let rt = run_frames(s);
        has_key_suffix(&rt, &format!("-action:{action_id}"))
    }

    #[inline(never)]
    fn status_line_agy_at(version: &str) -> bool {
        let mut s = connected_owner_with_room(version);
        if let Some(room) = s.app.active_room_mut() {
            room.agy_runs = serde_json::from_value(serde_json::json!([
                {"id": "run-1", "status": "running"}
            ]))
            .expect("valid agy run");
        }
        let rt = run_frames(s);
        has_key(&rt, "status-agy-pill")
    }

    #[inline(never)]
    fn sidebar_tools_usage_at(version: &str) -> bool {
        let mut s = connected_owner_with_room(version);
        s.app.rail_dest = pp_state::RailDestination::Tools;
        s.app.sidebar_folded = false;
        let rt = run_frames(s);
        has_key(&rt, "tool-usage-spend")
    }

    #[inline(never)]
    fn surface_button_state_at(version: &str) -> (bool, bool) {
        let mut s = connected_owner_with_room(version);
        let mut components = std::collections::HashMap::new();
        components.insert(
            "root".to_string(),
            serde_json::json!({ "type": "Column", "children": ["go"] }),
        );
        components.insert(
            "go".to_string(),
            serde_json::json!({
                "type": "Button",
                "label": "Approve",
                "action": { "event": { "name": "approve" } }
            }),
        );
        let mut can = std::collections::HashMap::new();
        can.insert("go".to_string(), true);
        let surface = pp_protocol::types::SurfaceView {
            id: "s-compat".into(),
            title: "Check".into(),
            status: "open".into(),
            who: "owner".into(),
            by: String::new(),
            call_id: "c1".into(),
            rev: 1,
            pv: 1,
            root: "root".into(),
            components,
            data: serde_json::json!({}),
            computed: None,
            waiting: true,
            final_note: None,
            fallbacks: std::collections::HashMap::new(),
            can,
        };
        if let Some(room) = s.app.active_room_mut() {
            room.surfaces.insert("s-compat".into(), surface);
        }
        fn render_surface_view(st: &DesktopState, _cx: &mut rune::Cx<DesktopState>) -> El {
            let k = crate::theme_kit::build_kit_cached_for_state(st);
            let cid = st.app.active_session.unwrap_or(1);
            let surf = st
                .app
                .rooms
                .get(&cid)
                .and_then(|r| r.surfaces.get("s-compat"))
                .expect("surface present");
            crate::ui::surfaces::render_surface_card(st, cid, surf, "primary", &k)
        }
        let mut rt = Runtime::new(
            s,
            render_surface_view,
            (720.0, 520.0),
            Env::new(true, 1.0),
        );
        for step in 0..3 {
            rt.frame(step as f64 * 0.5);
        }
        let disabled = rt
            .elements()
            .into_iter()
            .find(|e| {
                !e.exiting
                    && e.key
                        .as_deref()
                        .is_some_and(|k| k.ends_with("-go-btn"))
            })
            .is_some_and(|e| e.disabled);
        let has_reason = rt
            .elements()
            .into_iter()
            .any(|e| {
                !e.exiting
                    && e.text
                        .as_deref()
                        .is_some_and(|txt| txt.contains("Needs Pi Pocket 0.31 or newer"))
            });
        (disabled, has_reason)
    }

    #[inline(never)]
    fn background_jobs_toggle_at(version: &str) -> bool {
        let mut s = connected_owner_with_room(version);
        s.app.active_modal = Some(pp_state::ActiveModal::Background);
        let rt = run_frames(s);
        has_key(&rt, "bg-jobs-toggle")
    }

    #[inline(never)]
    fn hidden_sessions_emits_at(version: &str) -> bool {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let mut s = connected_owner_with_room(version);
        s.cmd_tx = Some(tx);
        s.app.subagents_board.push(pp_protocol::types::SubagentBoardEntry {
            id: 777,
            conversation_id: 777,
            hidden: true,
            ..Default::default()
        });
        s.open_subagent(777);
        let mut sent = false;
        while let Ok(cmd) = rx.try_recv() {
            if matches!(cmd, crate::worker::BackendCommand::SetSubagentHidden { .. }) {
                sent = true;
            }
        }
        sent
    }

    #[inline(never)]
    fn sign_in_link_notice_button_at(version: &str) -> (bool, bool) {
        let mut s = connected_owner_with_room(version);
        s.app.notices.push(pp_state::UiNotice {
            id: 99,
            level: "info".into(),
            message: "Custom Web adds screens that the desktop app cannot show.".into(),
            label: Some(crate::ext_ui::OPEN_IN_WEB_LABEL.into()),
            action: Some(pp_state::UiNoticeAction::OpenInWebApp {
                server_origin: Some("http://127.0.0.1:8787".into()),
                modules: vec!["custom-web".into()],
            }),
            link: None,
            user_action: false,
            connection: false,
            life_secs: 8.0,
            remaining_secs: 8.0,
            created_at: Some(0.0),
        });
        let rt = run_frames(s);
        let has_notice_btn = has_key_prefix(&rt, "notice-open-web-");
        drop(rt);

        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let mut s2 = connected_owner_with_room(version);
        s2.cmd_tx = Some(tx);
        crate::ext_ui::open_in_web_app(&mut s2);
        let mut requested_owner_link = false;
        while let Ok(cmd) = rx.try_recv() {
            if let crate::worker::BackendCommand::OpenInWebApp { owner, .. } = cmd {
                requested_owner_link = owner;
            }
        }
        (has_notice_btn, requested_owner_link)
    }

    #[inline(never)]
    fn artifact_delete_button_at(version: &str) -> bool {
        let mut s = connected_owner_with_room(version);
        s.app.artifacts = vec![pp_protocol::types::ArtifactOverviewEntry {
            session: 1,
            session_title: "Demo".into(),
            id: "chart".into(),
            title: "Chart".into(),
            kind_type: "html".into(),
            current: 1,
            versions: 1,
            size: 512,
            updated_at: 1000,
        }];
        s.app.active_modal = Some(pp_state::ActiveModal::Artifacts);
        let rt = run_frames(s);
        has_key_prefix(&rt, "art-del-")
    }

    #[inline(never)]
    fn design_system_tabs_at(version: &str) -> (bool, bool) {
        let mut s = connected_owner_with_room(version);
        s.app.inspector = pp_state::InspectorTab::Design;
        let rt = run_frames(s);
        (
            has_key(&rt, "design-tab-System"),
            has_key(&rt, "design-tab-Check"),
        )
    }

    #[inline(never)]
    fn design_studio_chrome_at(version: &str) -> (bool, bool) {
        let mut s = connected_owner_with_room(version);
        // Off in the bar by default.
        s.app.topbar_layout.shown = Some(["ext:design:design".to_string()].into());
        let rt = run_frames(s);
        (
            crate::ui::layout_slots::places(&rt.state).any(|p| p.action == "design"),
            has_key_prefix(&rt, "topbar-design-"),
        )
    }

    #[test]
    fn t109_x247_old_server_feature_table_gates_every_control() {
        // Every ServerFeature in SERVER_FEATURES is covered here.
        let mut covered = HashSet::new();

        // 1. WorktreePreview (0.36.0)
        covered.insert(ServerFeature::WorktreePreview);
        assert!(!settings_controls_at("0.35.0").0, "0.35.0 hides worktree settings");
        assert!(settings_controls_at("0.36.0").0, "0.36.0 shows worktree settings");
        assert_eq!(
            worktree_preview_controls_at("0.35.0"),
            (false, false, false),
            "0.35.0 hides preview refresh, does not block Create Session, and sends no preview"
        );
        assert!(
            worktree_preview_controls_at("0.36.0").0,
            "0.36.0 shows preview refresh"
        );

        // 2. WorktreeCleanup (0.35.0) — also tested in t109_x247_old_server_hides_worktree_cleanup
        covered.insert(ServerFeature::WorktreeCleanup);
        assert!(!cleanup_sections_at("0.34.0").0);
        assert!(cleanup_sections_at("0.35.0").0);

        // 3. ModelAutoCompact (0.33.2)
        covered.insert(ServerFeature::ModelAutoCompact);
        assert!(!settings_controls_at("0.33.1").1, "0.33.1 hides settings auto-compact");
        assert!(settings_controls_at("0.33.2").1, "0.33.2 shows settings auto-compact");
        assert!(!context_auto_compact_at("0.33.1"), "0.33.1 hides context auto-compact");
        assert!(context_auto_compact_at("0.33.2"), "0.33.2 shows context auto-compact");

        // 4. ArtifactDownload (0.33.2)
        covered.insert(ServerFeature::ArtifactDownload);
        assert!(!artifact_viewer_controls_at("0.33.1").0, "0.33.1 hides artifact Download");
        assert!(artifact_viewer_controls_at("0.33.2").0, "0.33.2 shows artifact Download");

        // 5. CrossDeviceSeen (0.33.0)
        covered.insert(ServerFeature::CrossDeviceSeen);
        assert!(!cross_device_seen_emits_at("0.32.0"), "0.32.0 skips POST /api/seen");
        assert!(cross_device_seen_emits_at("0.33.0"), "0.33.0 sends POST /api/seen");

        // 6. AssistantMode (0.32.0)
        covered.insert(ServerFeature::AssistantMode);
        assert!(
            !session_menu_control_at("0.31.0", "PiP", "smenu-act-toggle-pip"),
            "0.31.0 hides PiP in menu"
        );
        assert!(
            session_menu_control_at("0.32.0", "PiP", "smenu-act-toggle-pip"),
            "0.32.0 shows PiP in menu"
        );
        assert!(!inspector_tabs_at("0.31.0").0, "0.31.0 hides PiP inspector tab");
        assert!(inspector_tabs_at("0.32.0").0, "0.32.0 shows PiP inspector tab");
        assert!(!launcher_action_present_at("0.31.0", ">pip", "toggle-pip"));
        assert!(launcher_action_present_at("0.32.0", ">pip", "toggle-pip"));

        // 7. Antigravity (0.32.0)
        covered.insert(ServerFeature::Antigravity);
        assert!(
            !session_menu_control_at("0.31.0", "Antigravity runs", "smenu-act-agy-runs"),
            "0.31.0 hides Agy in menu"
        );
        assert!(
            session_menu_control_at("0.32.0", "Antigravity runs", "smenu-act-agy-runs"),
            "0.32.0 shows Agy in menu"
        );
        assert!(!status_line_agy_at("0.31.0"), "0.31.0 hides Agy status pill");
        assert!(status_line_agy_at("0.32.0"), "0.32.0 shows Agy status pill");
        assert!(!launcher_action_present_at("0.31.0", ">antigravity", "agy-runs"));
        assert!(launcher_action_present_at("0.32.0", ">antigravity", "agy-runs"));

        // 8 & 9. VoiceDictation / VoiceReadAloud (0.32.0) — no desktop UI controls yet (B3-37a..e)
        covered.insert(ServerFeature::VoiceDictation);
        covered.insert(ServerFeature::VoiceReadAloud);
        assert!(!feature_available(ServerFeature::VoiceDictation, Some("0.31.9")));
        assert!(feature_available(ServerFeature::VoiceDictation, Some("0.32.0")));
        assert!(!feature_available(ServerFeature::VoiceReadAloud, Some("0.31.9")));
        assert!(feature_available(ServerFeature::VoiceReadAloud, Some("0.32.0")));

        // 10. Usage (0.31.0)
        covered.insert(ServerFeature::Usage);
        assert!(
            !session_menu_control_at("0.30.0", "Usage", "smenu-act-usage-spend"),
            "0.30.0 hides Usage in menu"
        );
        assert!(
            session_menu_control_at("0.31.0", "Usage", "smenu-act-usage-spend"),
            "0.31.0 shows Usage in menu"
        );
        assert!(!sidebar_tools_usage_at("0.30.0"), "0.30.0 hides Usage in Tools");
        assert!(sidebar_tools_usage_at("0.31.0"), "0.31.0 shows Usage in Tools");
        assert!(!launcher_action_present_at("0.30.0", ">usage", "usage-spend"));
        assert!(launcher_action_present_at("0.31.0", ">usage", "usage-spend"));

        // 11. ClassifierHub (0.31.0)
        covered.insert(ServerFeature::ClassifierHub);
        assert!(!settings_controls_at("0.30.0").2, "0.30.0 hides Classifier Model settings");
        assert!(settings_controls_at("0.31.0").2, "0.31.0 shows Classifier Model settings");

        // 12. Gondolin (0.31.0)
        covered.insert(ServerFeature::Gondolin);
        assert!(
            !session_menu_control_at("0.30.0", "sandbox", "smenu-act-sandbox"),
            "0.30.0 hides Sandbox in menu"
        );
        assert!(
            session_menu_control_at("0.31.0", "sandbox", "smenu-act-sandbox"),
            "0.31.0 shows Sandbox in menu"
        );

        // 13. Surfaces (0.31.0)
        covered.insert(ServerFeature::Surfaces);
        assert_eq!(
            surface_button_state_at("0.30.0"),
            (true, true),
            "0.30.0 disables surface button with 'Needs Pi Pocket 0.31 or newer'"
        );
        assert_eq!(
            surface_button_state_at("0.31.0"),
            (false, false),
            "0.31.0 enables surface button"
        );

        // 14. BackgroundJobs (0.31.0)
        covered.insert(ServerFeature::BackgroundJobs);
        assert!(!background_jobs_toggle_at("0.30.0"), "0.30.0 hides Background jobs toggle");
        assert!(background_jobs_toggle_at("0.31.0"), "0.31.0 shows Background jobs toggle");

        // 15. HiddenSessions (0.31.0)
        covered.insert(ServerFeature::HiddenSessions);
        assert!(!hidden_sessions_emits_at("0.30.0"), "0.30.0 skips SetSubagentHidden");
        assert!(hidden_sessions_emits_at("0.31.0"), "0.31.0 sends SetSubagentHidden");

        // 16. ScheduledSessionPurge (0.31.0)
        covered.insert(ServerFeature::ScheduledSessionPurge);
        assert!(!cleanup_sections_at("0.30.0").2, "0.30.0 hides DB purge section");
        assert!(cleanup_sections_at("0.31.0").2, "0.31.0 shows DB purge section");

        // 17. SignInLink (0.30.0)
        covered.insert(ServerFeature::SignInLink);
        assert_eq!(
            sign_in_link_notice_button_at("0.29.0"),
            (false, false),
            "0.29.0 hides Open in web app button and skips sign-in-link"
        );
        assert_eq!(
            sign_in_link_notice_button_at("0.30.0"),
            (true, true),
            "0.30.0 shows Open in web app button and uses sign-in-link"
        );

        // 18. SessionCleanup (0.30.0)
        covered.insert(ServerFeature::SessionCleanup);
        assert!(
            !session_menu_control_at("0.29.0", "archived", "smenu-act-cleanup"),
            "0.29.0 hides Cleanup in menu"
        );
        assert!(
            session_menu_control_at("0.30.0", "archived", "smenu-act-cleanup"),
            "0.30.0 shows Cleanup in menu"
        );
        assert!(!launcher_action_present_at("0.29.0", ">cleanup", "cleanup"));
        assert!(launcher_action_present_at("0.30.0", ">cleanup", "cleanup"));

        // 19. ArtifactDelete (0.30.0)
        covered.insert(ServerFeature::ArtifactDelete);
        assert!(!artifact_delete_button_at("0.29.0"), "0.29.0 hides artifact Delete");
        assert!(artifact_delete_button_at("0.30.0"), "0.30.0 shows artifact Delete");

        // 20. PocketRelay (0.29.0)
        covered.insert(ServerFeature::PocketRelay);
        assert!(
            !session_menu_control_at("0.28.0", "Relay", "smenu-act-relay"),
            "0.28.0 hides Relay in menu"
        );
        assert!(
            session_menu_control_at("0.29.0", "Relay", "smenu-act-relay"),
            "0.29.0 shows Relay in menu"
        );

        // 21. DesignSystem (0.27.0)
        covered.insert(ServerFeature::DesignSystem);
        assert_eq!(design_system_tabs_at("0.26.0"), (false, false), "0.26.0 hides System/Check tabs");
        assert_eq!(design_system_tabs_at("0.27.0"), (true, true), "0.27.0 shows System/Check tabs");

        // 22. DesignStudio (0.26.0)
        covered.insert(ServerFeature::DesignStudio);
        assert!(
            !session_menu_control_at("0.25.0", "Design Studio", "smenu-act-design"),
            "0.25.0 hides Design in menu"
        );
        assert!(
            session_menu_control_at("0.26.0", "Design Studio", "smenu-act-design"),
            "0.26.0 shows Design in menu"
        );
        assert_eq!(design_studio_chrome_at("0.25.0"), (false, false), "0.25.0 hides rail/topbar Design");
        assert_eq!(design_studio_chrome_at("0.26.0"), (true, true), "0.26.0 shows rail/topbar Design");
        assert!(!inspector_tabs_at("0.25.0").1, "0.25.0 hides Design inspector tab");
        assert!(inspector_tabs_at("0.26.0").1, "0.26.0 shows Design inspector tab");
        assert!(!artifact_viewer_controls_at("0.25.0").1, "0.25.0 hides Open in Design button");
        assert!(artifact_viewer_controls_at("0.26.0").1, "0.26.0 shows Open in Design button");

        for entry in SERVER_FEATURES {
            assert!(
                covered.contains(&entry.feature),
                "SERVER_FEATURES entry {:?} is missing from T-109 gating table test",
                entry.feature
            );
        }
    }
}
