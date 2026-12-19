//! Persistence, startup probing, and fallback resolution for the remembered server connection.

use std::path::PathBuf;
use std::time::Duration;

use pp_protocol::{PocketClient, ProtocolError};
use pp_state::{SavedConnection, SavedConnectionLoad};
use tracing::{info, warn};

use super::config::LaunchConfig;

/// Startup probe timeout for a saved remote server before falling back to local discovery.
pub(crate) const SAVED_PROBE_TIMEOUT: Duration = Duration::from_secs(4);

/// Handle to the owner-only `connection.json` file.
///
/// Production builds use `pp_state::default_connection_path()`; tests default to disabled so no
/// test can touch the host user's config directory unless it passes an explicit temporary path.
#[derive(Clone, Debug)]
pub(crate) struct SavedConnectionStore {
    path: Option<PathBuf>,
}

impl SavedConnectionStore {
    /// Production store pointing at `connection.json` beside `prefs.json`.
    /// Disabled automatically under `cfg!(test)`.
    pub(crate) fn default_store() -> Self {
        if cfg!(test) {
            Self::disabled()
        } else {
            Self {
                path: pp_state::default_connection_path(),
            }
        }
    }

    /// No-op store that never reads or writes disk.
    pub(crate) fn disabled() -> Self {
        Self { path: None }
    }

    /// Store bound to an explicit file path (for tests using temp directories).
    #[cfg(test)]
    pub(crate) fn at_path(path: PathBuf) -> Self {
        Self { path: Some(path) }
    }

    pub(crate) fn load(&self) -> SavedConnectionLoad {
        match &self.path {
            Some(path) => SavedConnection::load_from(path),
            None => SavedConnectionLoad::Missing,
        }
    }

    /// Atomically saves `(url, token)` in canonical form. Returns the saved record when persisted.
    pub(crate) fn save(&self, url: &str, token: &str) -> Option<SavedConnection> {
        let Some(path) = &self.path else {
            return None;
        };
        let Some(conn) = SavedConnection::new(url, token) else {
            warn!("Refusing to save invalid server URL");
            return None;
        };
        if let Err(err) = conn.save_to(path) {
            warn!(url = %conn.url, "Failed to save server connection: {err}");
            return None;
        }
        Some(conn)
    }

    /// Removes `connection.json` if present.
    pub(crate) fn clear(&self) {
        let Some(path) = &self.path else {
            return;
        };
        if let Err(err) = SavedConnection::clear_at(path) {
            warn!("Failed to clear saved server connection: {err}");
        }
    }
}

/// Why a startup probe of the saved server did not succeed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SavedProbeError {
    /// The server answered HTTP 401 or 403 and refused the saved access key.
    AuthRefused,
    /// The server did not answer within the short startup timeout.
    TimedOut,
    /// The server answered with another HTTP error status (e.g. 502/503).
    HttpStatus(u16),
    /// Could not reach the server (connection refused, DNS failure, TLS error, non-Pi-Pocket).
    Unreachable,
}

/// Health and auth check (`GET /api/me`) for a saved server with [`SAVED_PROBE_TIMEOUT`].
pub(crate) async fn probe_saved_server(url: &str, token: &str) -> Result<(), SavedProbeError> {
    probe_saved_server_with_timeout(url, token, SAVED_PROBE_TIMEOUT).await
}

/// Health and auth check (`GET /api/me`) for a saved server with a caller-specified `timeout`.
pub(crate) async fn probe_saved_server_with_timeout(
    url: &str,
    token: &str,
    timeout: Duration,
) -> Result<(), SavedProbeError> {
    let Ok(client) = PocketClient::new(url, token) else {
        return Err(SavedProbeError::Unreachable);
    };
    match tokio::time::timeout(timeout, client.me()).await {
        Err(_) => Err(SavedProbeError::TimedOut),
        Ok(Ok(_)) => Ok(()),
        Ok(Err(ProtocolError::Api {
            status: 401 | 403, ..
        })) => Err(SavedProbeError::AuthRefused),
        Ok(Err(ProtocolError::Api { status, .. })) => Err(SavedProbeError::HttpStatus(status)),
        Ok(Err(ProtocolError::Http(err))) if err.is_timeout() => Err(SavedProbeError::TimedOut),
        Ok(Err(_)) => Err(SavedProbeError::Unreachable),
    }
}

/// Non-fatal startup notice naming the saved server and why the app fell back.
pub(crate) fn fallback_notice(url: &str, err: &SavedProbeError, using_local: bool) -> String {
    let reason = match err {
        SavedProbeError::AuthRefused => "refused the saved access key".to_string(),
        SavedProbeError::TimedOut => "did not answer in time".to_string(),
        SavedProbeError::HttpStatus(status) => format!("returned HTTP {status}"),
        SavedProbeError::Unreachable => "did not answer".to_string(),
    };
    if using_local {
        format!("Saved server {url} {reason}; using this computer's server.")
    } else {
        format!("Saved server {url} {reason}.")
    }
}

/// Notice and Connect dialog prefill info when startup fell back from a saved server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StartupFallback {
    pub(crate) url: String,
    pub(crate) message: String,
    pub(crate) kept: bool,
}

/// Selected initial connection target at startup.
#[derive(Clone, PartialEq, Eq)]
pub(crate) enum StartupTarget {
    /// Explicit `--url` or `PI_POCKET_URL` (+ optional `PI_POCKET_TOKEN`).
    Explicit { url: String, token: String },
    /// Remembered server from `connection.json` that answered and accepted its key.
    Saved(SavedConnection),
    /// Running local server discovered from `launcher-running.json`.
    LocalRunning {
        url: String,
        token: String,
        access_mode: Option<String>,
    },
    /// Auto-spawn a local server.
    AutoSpawn,
    /// No server available and auto-spawn disabled.
    Disconnected,
}

impl std::fmt::Debug for StartupTarget {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Explicit { url, .. } => f
                .debug_struct("Explicit")
                .field("url", url)
                .field("token", &"***")
                .finish(),
            Self::Saved(conn) => f.debug_tuple("Saved").field(conn).finish(),
            Self::LocalRunning {
                url, access_mode, ..
            } => f
                .debug_struct("LocalRunning")
                .field("url", url)
                .field("token", &"***")
                .field("access_mode", access_mode)
                .finish(),
            Self::AutoSpawn => f.write_str("AutoSpawn"),
            Self::Disconnected => f.write_str("Disconnected"),
        }
    }
}

/// Complete outcome of startup connection resolution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StartupResolution {
    pub(crate) target: StartupTarget,
    /// Remembered connection still on disk after resolution (if any).
    pub(crate) saved_connection: Option<SavedConnection>,
    /// Fallback notice and Connect dialog prefill when a saved server could not be used.
    pub(crate) fallback: Option<StartupFallback>,
}

/// Resolves startup connection precedence:
/// 1. Explicit `--url` / `PI_POCKET_URL` (+ `PI_POCKET_TOKEN`) — never reads or modifies saved file.
/// 2. Saved connection from `connection.json` — probed first; on success skips local discovery/spawn.
///    On 401/403, clears the saved file; on unreachable/timeout/other errors, keeps the saved file.
/// 3. Existing local discovery (`launcher-running.json`) -> auto-spawn -> disconnected.
pub(crate) async fn resolve_startup_with<PS, PSFut, PL, PLFut>(
    cfg: &LaunchConfig,
    store: &SavedConnectionStore,
    probe_saved: PS,
    probe_local: PL,
) -> StartupResolution
where
    PS: FnOnce(String, String) -> PSFut,
    PSFut: std::future::Future<Output = Result<(), SavedProbeError>>,
    PL: FnOnce() -> PLFut,
    PLFut: std::future::Future<Output = Option<(String, String, Option<String>)>>,
{
    if let Some(url) = cfg.url.clone() {
        return StartupResolution {
            target: StartupTarget::Explicit {
                url,
                token: cfg.token.clone().unwrap_or_default(),
            },
            saved_connection: None,
            fallback: None,
        };
    }

    let mut saved_connection: Option<SavedConnection> = None;
    let mut failed_saved: Option<(String, SavedProbeError, bool)> = None;

    match store.load() {
        SavedConnectionLoad::Missing => {}
        SavedConnectionLoad::Corrupt { reason, removed } => {
            warn!(
                reason = %reason,
                removed,
                "Ignoring corrupt saved server connection file"
            );
        }
        SavedConnectionLoad::Loaded(saved) => {
            match probe_saved(saved.url.clone(), saved.token.clone()).await {
                Ok(()) => {
                    info!(url = %saved.url, "Connecting to saved Pi Pocket server");
                    return StartupResolution {
                        target: StartupTarget::Saved(saved.clone()),
                        saved_connection: Some(saved),
                        fallback: None,
                    };
                }
                Err(err) => {
                    let kept = if err == SavedProbeError::AuthRefused {
                        warn!(
                            url = %saved.url,
                            "Saved server refused the saved access key; clearing saved connection"
                        );
                        store.clear();
                        false
                    } else {
                        warn!(
                            url = %saved.url,
                            reason = ?err,
                            "Saved server did not answer at startup; falling back to local server"
                        );
                        saved_connection = Some(saved.clone());
                        true
                    };
                    failed_saved = Some((saved.url, err, kept));
                }
            }
        }
    }

    let (target, using_local) = if let Some((url, token, access_mode)) = probe_local().await {
        (
            StartupTarget::LocalRunning {
                url,
                token,
                access_mode,
            },
            true,
        )
    } else if cfg.auto_spawn {
        (StartupTarget::AutoSpawn, true)
    } else {
        (StartupTarget::Disconnected, false)
    };

    let fallback = failed_saved.map(|(url, err, kept)| StartupFallback {
        message: fallback_notice(&url, &err, using_local),
        url,
        kept,
    });

    StartupResolution {
        target,
        saved_connection,
        fallback,
    }
}
