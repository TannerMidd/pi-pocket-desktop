//! UI state and pure helpers for Extensions gallery sub-views and inline editors:
//! - P-236: View source (`GET /api/x/gallery/source/:name`)
//! - P-235: Ask Pi to review (`GET /api/x/gallery/review/:name`, plan mode, submit)
//! - P-237: Gallery index source setting (`GET`/`POST /api/x/gallery/settings`)
//! - P-233: Share drop-in to gallery (`GET /api/x/gallery/share/:file`, entry draft + PR link)

use pp_protocol::types::{GalleryShareDraft, GallerySource};
use rune::TextEdit;
use serde_json::{Map, Value, json};

/// GitHub refuses pre-filled new-file URLs past this length (matches `web/sheets/gallery-share.js`).
pub(super) const SHARE_LINK_LIMIT: usize = 6000;

/// Boxed UI state for gallery sub-views and inline editors inside the Extensions modal.
#[derive(Debug, Default)]
pub(crate) struct GalleryUiState {
    // ── P-236: View source ────────────────────────────────────────────
    pub(crate) source_open: Option<String>,
    pub(crate) source_loading: bool,
    pub(crate) source_data: Option<GallerySource>,
    pub(crate) source_error: Option<String>,

    // ── P-235: Ask Pi to review ───────────────────────────────────────
    pub(crate) review_busy: Option<String>,

    // ── P-237: Gallery index source setting ───────────────────────────
    pub(crate) index_editing: bool,
    pub(crate) index_edit: TextEdit,
    pub(crate) index_default: Option<String>,
    pub(crate) index_busy: bool,
    pub(crate) index_error: Option<String>,

    // ── P-233: Share drop-in ──────────────────────────────────────────
    pub(crate) share_open: Option<String>,
    pub(crate) share_loading: bool,
    pub(crate) share_data: Option<GalleryShareDraft>,
    pub(crate) share_error: Option<String>,
    pub(crate) share_repo: TextEdit,
    pub(crate) share_commit: TextEdit,
    pub(crate) share_path: TextEdit,
    pub(crate) share_tags: TextEdit,
    pub(crate) share_author_name: TextEdit,
    pub(crate) share_github: TextEdit,
    pub(crate) share_name_touched: bool,
}

impl GalleryUiState {
    /// Opens the View source sub-view for `name` and marks it loading.
    pub(crate) fn open_source(&mut self, name: impl Into<String>) {
        self.close_share();
        self.source_open = Some(name.into());
        self.source_loading = true;
        self.source_data = None;
        self.source_error = None;
    }

    /// Closes the View source sub-view.
    pub(crate) fn close_source(&mut self) {
        self.source_open = None;
        self.source_loading = false;
        self.source_data = None;
        self.source_error = None;
    }

    /// Opens the Share drop-in sub-view for `file` and resets form inputs.
    pub(crate) fn open_share(&mut self, file: impl Into<String>) {
        self.close_source();
        self.share_open = Some(file.into());
        self.share_loading = true;
        self.share_data = None;
        self.share_error = None;
        self.share_repo.clear();
        self.share_commit.clear();
        self.share_path.clear();
        self.share_tags.clear();
        self.share_author_name.clear();
        self.share_github.clear();
        self.share_name_touched = false;
    }

    /// Closes the Share drop-in sub-view.
    pub(crate) fn close_share(&mut self) {
        self.share_open = None;
        self.share_loading = false;
        self.share_data = None;
        self.share_error = None;
    }

    /// Closes any active sub-view (source or share) when changing tabs or closing the modal.
    pub(crate) fn close_subview(&mut self) {
        self.close_source();
        self.close_share();
    }

    /// Opens the inline gallery index editor pre-filled with `current_address`.
    pub(crate) fn open_index_editor(&mut self, current_address: &str) {
        self.index_edit.replace_text(current_address);
        self.index_error = None;
        self.index_editing = true;
    }

    /// Closes the inline gallery index editor.
    pub(crate) fn close_index_editor(&mut self) {
        self.index_editing = false;
        self.index_busy = false;
        self.index_error = None;
    }
}

/// Human-readable byte size matching `web/ui.js` `formatBytes`.
pub(super) fn format_bytes(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

/// Normalized values typed by the drop-in author in the Share form (`web/sheets/gallery-share.js`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ShareTypedFields {
    pub(super) repo: String,
    pub(super) commit: String,
    pub(super) path: String,
    pub(super) tags: Vec<String>,
    pub(super) github: String,
    pub(super) name: String,
}

/// Per-field validation messages for the Share form (`web/sheets/gallery-share.js:18-50`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct ShareFieldProblems {
    pub(super) repo: Option<&'static str>,
    pub(super) commit: Option<&'static str>,
    pub(super) path: Option<&'static str>,
    pub(super) tags: Option<&'static str>,
    pub(super) github: Option<&'static str>,
    pub(super) name: Option<&'static str>,
}

impl ShareFieldProblems {
    pub(super) fn first(&self) -> Option<&'static str> {
        self.repo
            .or(self.commit)
            .or(self.path)
            .or(self.tags)
            .or(self.github)
            .or(self.name)
    }
}

fn is_github_owner(s: &str) -> bool {
    let bytes = s.as_bytes();
    if bytes.is_empty() || bytes.len() > 39 {
        return false;
    }
    bytes[0].is_ascii_alphanumeric()
        && bytes[1..]
            .iter()
            .all(|&b| b.is_ascii_alphanumeric() || b == b'-')
}

fn is_repo_name(s: &str) -> bool {
    let bytes = s.as_bytes();
    if bytes.is_empty() || bytes.len() > 100 || s == "." || s == ".." {
        return false;
    }
    bytes
        .iter()
        .all(|&b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

fn is_path_part(s: &str) -> bool {
    let bytes = s.as_bytes();
    if bytes.is_empty() || bytes.len() > 100 {
        return false;
    }
    (bytes[0].is_ascii_alphanumeric() || bytes[0] == b'_')
        && bytes[1..]
            .iter()
            .all(|&b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

fn is_tag(s: &str) -> bool {
    let bytes = s.as_bytes();
    if bytes.is_empty() || bytes.len() > 24 {
        return false;
    }
    (bytes[0].is_ascii_lowercase() || bytes[0].is_ascii_digit())
        && bytes[1..]
            .iter()
            .all(|&b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn is_full_sha40(s: &str) -> bool {
    s.len() == 40 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// Normalizes the Share form's inputs (`web/sheets/gallery-share.js:111-124`).
#[allow(clippy::too_many_arguments)]
pub(super) fn normalize_share_fields(
    repo_raw: &str,
    commit_raw: &str,
    path_raw: &str,
    tags_raw: &str,
    github_raw: &str,
    name_raw: &str,
    default_author_name: &str,
    name_touched: bool,
) -> ShareTypedFields {
    let repo_trimmed = repo_raw.trim();
    let repo_stripped = repo_trimmed
        .strip_prefix("https://github.com/")
        .unwrap_or(repo_trimmed)
        .trim_end_matches('/');
    let repo = repo_stripped
        .strip_suffix(".git")
        .unwrap_or(repo_stripped)
        .trim_end_matches('/')
        .to_string();

    let commit = commit_raw.trim().to_ascii_lowercase();
    let path = path_raw.trim().trim_matches('/').to_string();
    let tags: Vec<String> = tags_raw
        .split(|c: char| c.is_ascii_whitespace() || c == ',')
        .map(|tag| tag.trim().to_ascii_lowercase())
        .filter(|tag| !tag.is_empty())
        .collect();
    let github = github_raw
        .trim()
        .strip_prefix('@')
        .unwrap_or(github_raw.trim())
        .to_string();
    let name = if name_touched {
        name_raw.trim().to_string()
    } else {
        let candidate = name_raw.trim();
        if candidate.is_empty() {
            default_author_name.trim().to_string()
        } else {
            candidate.to_string()
        }
    };

    ShareTypedFields {
        repo,
        commit,
        path,
        tags,
        github,
        name,
    }
}

/// Validates normalized Share form fields (`web/sheets/gallery-share.js:18-50`).
pub(super) fn validate_share_fields(typed: &ShareTypedFields) -> ShareFieldProblems {
    let mut repo_parts = typed.repo.split('/');
    let owner = repo_parts.next().unwrap_or("");
    let repository = repo_parts.next().unwrap_or("");
    let has_extra = repo_parts.next().is_some();

    let repo = if typed.repo.is_empty() {
        Some("Give the GitHub repository with its files.")
    } else if has_extra || !is_github_owner(owner) || !is_repo_name(repository) {
        Some("Write it as owner/name, such as tannermidd/pocket-clock.")
    } else {
        None
    };

    let commit = if typed.commit.is_empty() {
        Some("Give the commit with its files.")
    } else if is_full_sha40(&typed.commit) {
        None
    } else {
        Some("Write the full commit ID: 40 letters and digits, from a to f and 0 to 9.")
    };

    let path_parts: Vec<&str> = if typed.path.is_empty() {
        Vec::new()
    } else {
        typed.path.split('/').collect()
    };
    let path = if path_parts.len() > 4 || path_parts.iter().any(|p| !is_path_part(p)) {
        Some("Write a folder of the repository, such as extension, four deep at most.")
    } else {
        None
    };

    let tags = if typed.tags.len() > 10 || typed.tags.iter().any(|t| !is_tag(t)) {
        Some("Use up to 10 tags of lowercase letters, digits, and -.")
    } else {
        None
    };

    let github = if typed.github.is_empty() || is_github_owner(&typed.github) {
        None
    } else {
        Some("Write your GitHub name only.")
    };

    let name = if typed.name.is_empty() || typed.name.chars().count() > 60 {
        Some("Give your name, 60 characters at most.")
    } else {
        None
    };

    ShareFieldProblems {
        repo,
        commit,
        path,
        tags,
        github,
        name,
    }
}

/// Merges the author's inputs into the server's draft entry and formats with 4-space JSON + `\n`
/// (`web/sheets/gallery-share.js:126-136`).
pub(super) fn build_share_entry_json(
    draft: &GalleryShareDraft,
    typed: &ShareTypedFields,
) -> String {
    let mut entry = draft.entry.clone();
    let Some(obj) = entry.as_object_mut() else {
        return format!("{}\n", entry);
    };

    obj.insert("tags".to_string(), json!(typed.tags));

    let mut author = Map::new();
    author.insert("name".to_string(), Value::String(typed.name.clone()));
    if !typed.github.is_empty() {
        author.insert("github".to_string(), Value::String(typed.github.clone()));
    }
    obj.insert("author".to_string(), Value::Object(author));

    let mut source = Map::new();
    source.insert("repo".to_string(), Value::String(typed.repo.clone()));
    source.insert("commit".to_string(), Value::String(typed.commit.clone()));
    if !typed.path.is_empty() {
        source.insert("path".to_string(), Value::String(typed.path.clone()));
    }
    obj.insert("source".to_string(), Value::Object(source));

    if let Ok(pretty2) = serde_json::to_string_pretty(&entry) {
        let mut out = String::with_capacity(pretty2.len() + 64);
        for line in pretty2.lines() {
            let lead = line.bytes().take_while(|&b| b == b' ').count();
            for _ in 0..lead {
                out.push_str("  ");
            }
            out.push_str(&line[lead..]);
            out.push('\n');
        }
        return out;
    }
    format!("{}\n", entry)
}

/// Returns the first reason keeping "Open a pull request" disabled (`web/sheets/gallery-share.js:138-143`).
pub(super) fn share_blocked_reason(
    draft: &GalleryShareDraft,
    problems: &ShareFieldProblems,
) -> Option<&'static str> {
    if !draft.problems.is_empty() {
        return Some("Fix the problems above first.");
    }
    if !draft.declares_known {
        return Some("Turn it on once, so what it declares is known, then look again.");
    }
    problems.first()
}

/// Percent-encodes a query component matching JS `encodeURIComponent`.
fn encode_uri_component(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.bytes() {
        match byte {
            b'A'..=b'Z'
            | b'a'..=b'z'
            | b'0'..=b'9'
            | b'-'
            | b'_'
            | b'.'
            | b'!'
            | b'~'
            | b'*'
            | b'\''
            | b'('
            | b')' => out.push(byte as char),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

/// Builds the GitHub "Open a pull request" URL (`web/sheets/gallery-share.js:144-145`).
///
/// Returns `(url, fell_back_to_unfilled)` where `fell_back_to_unfilled` is `true` when the
/// pre-filled link exceeds `SHARE_LINK_LIMIT` and the owner should copy/paste the JSON instead.
pub(super) fn build_share_pr_url(
    new_entry_page: Option<&str>,
    entry_json: &str,
) -> (Option<String>, bool) {
    let Some(base) = new_entry_page.map(str::trim).filter(|s| !s.is_empty()) else {
        return (None, false);
    };
    let sep = if base.contains('?') { '&' } else { '?' };
    let filled = format!("{base}{sep}value={}", encode_uri_component(entry_json));
    if filled.len() <= SHARE_LINK_LIMIT {
        (Some(filled), false)
    } else {
        (Some(base.to_string()), true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn share_validation_accepts_valid_inputs_and_normalizes() {
        let typed = normalize_share_fields(
            "https://github.com/tannermidd/pocket-clock.git/",
            "0123456789ABCDEF0123456789abcdef01234567",
            "/extension/sub/",
            "Usage, Limits  clock-1",
            "@tannermidd",
            "Tanner",
            "Default Name",
            true,
        );
        assert_eq!(typed.repo, "tannermidd/pocket-clock");
        assert_eq!(typed.commit, "0123456789abcdef0123456789abcdef01234567");
        assert_eq!(typed.path, "extension/sub");
        assert_eq!(typed.tags, vec!["usage", "limits", "clock-1"]);
        assert_eq!(typed.github, "tannermidd");
        assert_eq!(typed.name, "Tanner");

        let problems = validate_share_fields(&typed);
        assert_eq!(problems, ShareFieldProblems::default());
        assert_eq!(problems.first(), None);
    }

    #[test]
    fn share_validation_flags_bad_repo_commit_path_tags_github_and_name() {
        let typed = normalize_share_fields(
            "bad/repo/extra",
            "not-a-sha",
            "a/b/c/d/e",
            "BAD_TAG!",
            "bad_handle",
            "",
            "",
            true,
        );
        let p = validate_share_fields(&typed);
        assert!(p.repo.is_some());
        assert!(p.commit.is_some());
        assert!(p.path.is_some());
        assert!(p.tags.is_some());
        assert!(p.github.is_some());
        assert!(p.name.is_some());
    }

    #[test]
    fn share_entry_json_merges_fields_and_pr_url_respects_limit() {
        let draft = GalleryShareDraft {
            name: "my-tool".into(),
            entry: json!({
                "name": "my-tool",
                "title": "My Tool",
                "tags": [],
                "author": { "name": "Owner" },
                "source": { "repo": "", "commit": "", "path": "" },
                "files": [{ "name": "my-tool.ts", "size": 512 }]
            }),
            problems: Vec::new(),
            notes: Vec::new(),
            declares_known: true,
            repo_url: Some("https://github.com/o/gallery".into()),
            contributing_url: Some("https://github.com/o/gallery/blob/main/CONTRIBUTING.md".into()),
            new_entry_page: Some(
                "https://github.com/o/gallery/new/main?filename=entries/my-tool.json".into(),
            ),
        };
        let typed = normalize_share_fields(
            "o/my-tool",
            "0123456789abcdef0123456789abcdef01234567",
            "",
            "tools",
            "octocat",
            "Owner",
            "Owner",
            false,
        );
        let json_text = build_share_entry_json(&draft, &typed);
        let parsed: Value = serde_json::from_str(&json_text).expect("valid json");
        assert_eq!(parsed["source"]["repo"], "o/my-tool");
        assert_eq!(
            parsed["source"]["commit"],
            "0123456789abcdef0123456789abcdef01234567"
        );
        assert!(parsed["source"].get("path").is_none());
        assert_eq!(parsed["author"]["github"], "octocat");
        assert_eq!(parsed["tags"], json!(["tools"]));

        let (url, fell_back) = build_share_pr_url(draft.new_entry_page.as_deref(), &json_text);
        assert!(!fell_back);
        assert!(url.as_deref().is_some_and(|u| u.starts_with(
            "https://github.com/o/gallery/new/main?filename=entries/my-tool.json&value="
        )));

        let huge = "x".repeat(SHARE_LINK_LIMIT + 10);
        let (fallback_url, fell_back) = build_share_pr_url(draft.new_entry_page.as_deref(), &huge);
        assert!(fell_back);
        assert_eq!(fallback_url, draft.new_entry_page);
    }

    #[test]
    fn share_blocked_reason_respects_priority() {
        let mut draft = GalleryShareDraft {
            problems: vec!["Missing doc comment".into()],
            declares_known: false,
            ..GalleryShareDraft::default()
        };
        let empty = ShareFieldProblems {
            repo: Some("Give repo"),
            ..ShareFieldProblems::default()
        };
        assert_eq!(
            share_blocked_reason(&draft, &empty),
            Some("Fix the problems above first.")
        );

        draft.problems.clear();
        assert_eq!(
            share_blocked_reason(&draft, &empty),
            Some("Turn it on once, so what it declares is known, then look again.")
        );

        draft.declares_known = true;
        assert_eq!(share_blocked_reason(&draft, &empty), Some("Give repo"));
        assert_eq!(
            share_blocked_reason(&draft, &ShareFieldProblems::default()),
            None
        );
    }
}

#[cfg(test)]
mod par2_ui_tests {
    use pp_protocol::ServerEvent;
    use pp_protocol::types::{
        ExtensionModuleRow, ExtensionUiModuleInfo, ExtensionWebInfo, ExtensionsResponse,
        GalleryEntry, GalleryIndexResponse, GalleryInstalledItem, GallerySettings,
        GalleryShareDraft, GallerySource, GallerySourceFile, GuardStatus, ThemeInfo,
    };
    use pp_state::{ActiveModal, ConnectionStatus};
    use rune::{A11yAuditRule, Env, Runtime};
    use serde_json::json;
    use tokio::sync::mpsc::unbounded_channel;

    use crate::app_state::{DesktopState, Overlay};
    use crate::text_flow::check::assert_no_horizontal_overflow;
    use crate::worker::{BackendCommand, BackendEvent};

    const VIEW: (f32, f32) = (1280.0, 800.0);

    fn owner_state() -> (
        DesktopState,
        tokio::sync::mpsc::UnboundedReceiver<BackendCommand>,
    ) {
        let (tx, rx) = unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.app.server_url = "https://pocket.example.test".into();
        st.app.connection = ConnectionStatus::Connected {
            url: st.app.server_url.clone(),
        };
        st.app.user.id = "u-me".into();
        st.app.user.role = "owner".into();
        st.app.active_modal = Some(ActiveModal::Extensions);
        (st, rx)
    }

    fn settle(rt: &mut Runtime<DesktopState>, clock: &mut f64) {
        for _ in 0..4 {
            *clock += 0.25;
            rt.frame(*clock);
        }
    }

    fn press_key(rt: &mut Runtime<DesktopState>, key: &str, clock: &mut f64) {
        rt.click(key);
        *clock += 0.25;
        rt.frame(*clock);
        *clock += 0.25;
        rt.frame(*clock);
    }

    fn assert_no_gal_a11y_issues(rt: &Runtime<DesktopState>, label: &str) {
        let bad: Vec<String> = rt
            .a11y_audit()
            .into_iter()
            .filter(|i| {
                i.key
                    .as_deref()
                    .is_some_and(|k| k.starts_with("gal-") || k.starts_with("ext-"))
                    && matches!(
                        i.rule,
                        A11yAuditRule::UnnamedControl
                            | A11yAuditRule::LabelInNameMismatch
                            | A11yAuditRule::SmallTarget
                            | A11yAuditRule::FocusRoleMismatch
                    )
            })
            .map(|i| format!("{i:?}"))
            .collect();
        assert!(
            bad.is_empty(),
            "{label}: expected zero a11y issues on gal-*/ext-* controls, got: {bad:#?}"
        );
    }

    fn sample_gallery_index() -> GalleryIndexResponse {
        GalleryIndexResponse {
            address: "custom/gallery".into(),
            repo_url: Some("https://github.com/custom/gallery".into()),
            error: None,
            entries: vec![
                GalleryEntry {
                    kind: "theme".into(),
                    name: "dusk-look".into(),
                    title: "Dusk Look".into(),
                    description: "A warm dusk theme.".into(),
                    tags: vec!["dark".into()],
                    version: "1.0.0".into(),
                    pin: "pin-theme".into(),
                    source_url: None,
                    installed: Some(json!({ "name": "dusk-look", "version": "1.0.0" })),
                    declares: None,
                },
                GalleryEntry {
                    kind: "extension".into(),
                    name: "clock-ext".into(),
                    title: "Clock".into(),
                    description: "Shows the time.".into(),
                    tags: vec!["tools".into()],
                    version: "1.2.0".into(),
                    pin: "pin-clock".into(),
                    source_url: None,
                    installed: Some(json!({ "name": "clock-ext", "version": "1.2.0" })),
                    declares: None,
                },
            ],
            installed: vec![
                GalleryInstalledItem {
                    kind: "theme".into(),
                    name: "dusk-look".into(),
                    file: None,
                    title: "Dusk Look".into(),
                    version: "1.0.0".into(),
                    enabled: None,
                    update: None,
                    revoked: None,
                },
                GalleryInstalledItem {
                    kind: "extension".into(),
                    name: "clock-ext".into(),
                    file: Some("clock-ext.ts".into()),
                    title: "Clock".into(),
                    version: "1.2.0".into(),
                    enabled: Some(false),
                    update: None,
                    revoked: None,
                },
            ],
        }
    }

    #[test]
    fn par2_p236_p238_p235_p237_discover_flows_work_end_to_end() {
        let (mut st, mut rx) = owner_state();
        st.ext_tab = 1;
        st.app.gallery_index = Some(sample_gallery_index());
        let themes: Vec<ThemeInfo> = serde_json::from_value(json!([
            {
                "id": "dusk-look",
                "name": "Dusk Look",
                "builtIn": false,
                "css": ["/themes/dusk-look/v1/theme.css"],
                "usable": true
            }
        ]))
        .expect("theme fixture");
        st.apply_backend_event(BackendEvent::Server(ServerEvent::Themes(themes)));

        let mut rt = Runtime::new(st, crate::ui::render_root, VIEW, Env::new(true, 1.0));
        let mut clock = 0.0;
        settle(&mut rt, &mut clock);
        while rx.try_recv().is_ok() {}

        assert_no_horizontal_overflow(&rt, "extensions-modal-card", "discover initial");
        assert_no_gal_a11y_issues(&rt, "discover initial");

        // P-238: Pressing "Use this look" applies the server look and updates button state.
        assert_ne!(rt.state.active_look_id(), "dusk-look");
        press_key(&mut rt, "gal-use-look-dusk-look", &mut clock);
        assert_eq!(
            rt.state.active_look_id(),
            "dusk-look",
            "P-238: Use this look must switch active_look_id to dusk-look"
        );

        // P-235: Ask Pi to review refuses when Plan mode is off.
        rt.update(|st, _| {
            st.app.server_meta.extensions.clear();
            st.app.extensions = None;
        });
        settle(&mut rt, &mut clock);
        press_key(&mut rt, "gal-review-clock-ext", &mut clock);
        let cmds_off: Vec<_> = std::iter::from_fn(|| rx.try_recv().ok()).collect();
        assert!(
            !cmds_off
                .iter()
                .any(|c| matches!(c, BackendCommand::StartGalleryReview { .. })),
            "P-235: review must not start when Plan mode is off"
        );
        assert!(
            rt.state
                .app
                .notices
                .iter()
                .any(|n| n.message.contains("plan mode")),
            "P-235: refusing review must tell the user to turn Plan mode on"
        );

        // P-235: Once Plan mode is enabled, Ask Pi to review dispatches StartGalleryReview.
        rt.update(|st, _| {
            st.app.server_meta.extensions.push("pocket-plan".into());
        });
        settle(&mut rt, &mut clock);
        press_key(&mut rt, "gal-review-clock-ext", &mut clock);
        let cmds_on: Vec<_> = std::iter::from_fn(|| rx.try_recv().ok()).collect();
        assert!(
            cmds_on.iter().any(|c| matches!(
                c,
                BackendCommand::StartGalleryReview { name } if name == "clock-ext"
            )),
            "P-235: Ask Pi to review must dispatch StartGalleryReview; got {cmds_on:?}"
        );

        // P-237: Gallery index source editor opens, loads default, and saves new index.
        press_key(&mut rt, "gal-index-change", &mut clock);
        assert!(rt.state.gallery_ui.index_editing);
        let cmds_settings: Vec<_> = std::iter::from_fn(|| rx.try_recv().ok()).collect();
        assert!(
            cmds_settings
                .iter()
                .any(|c| matches!(c, BackendCommand::LoadGallerySettings))
        );
        rt.update(|st, _| {
            st.apply_backend_event(BackendEvent::GallerySettingsLoaded(GallerySettings {
                index: "custom/gallery".into(),
                default: "tannermidd/pi-pocket-gallery".into(),
            }));
        });
        settle(&mut rt, &mut clock);
        assert_no_horizontal_overflow(&rt, "extensions-modal-card", "discover index edit");
        assert_no_gal_a11y_issues(&rt, "discover index edit");

        press_key(&mut rt, "gal-index-reset", &mut clock);
        let cmds_save: Vec<_> = std::iter::from_fn(|| rx.try_recv().ok()).collect();
        assert!(cmds_save.iter().any(|c| matches!(
            c,
            BackendCommand::SaveGallerySettings { index } if index.is_empty()
        )));
        rt.update(|st, _| {
            st.apply_backend_event(BackendEvent::GallerySettingsSaved(GallerySettings {
                index: "tannermidd/pi-pocket-gallery".into(),
                default: "tannermidd/pi-pocket-gallery".into(),
            }));
        });
        assert!(!rt.state.gallery_ui.index_editing);
        assert_eq!(
            rt.state
                .app
                .gallery_index
                .as_ref()
                .map(|g| g.address.as_str()),
            Some("tannermidd/pi-pocket-gallery")
        );

        // P-236: View source opens sub-view, dispatches LoadGallerySource, renders files, Back closes.
        settle(&mut rt, &mut clock);
        press_key(&mut rt, "gal-view-source-extension-clock-ext", &mut clock);
        assert_eq!(
            rt.state.gallery_ui.source_open.as_deref(),
            Some("clock-ext")
        );
        let cmds_src: Vec<_> = std::iter::from_fn(|| rx.try_recv().ok()).collect();
        assert!(cmds_src.iter().any(|c| matches!(
            c,
            BackendCommand::LoadGallerySource { name } if name == "clock-ext"
        )));
        rt.update(|st, _| {
            st.apply_backend_event(BackendEvent::GallerySourceLoaded {
                name: "clock-ext".into(),
                source: GallerySource {
                    name: "clock-ext".into(),
                    title: "Clock".into(),
                    from: "installed".into(),
                    files: vec![GallerySourceFile {
                        name: "clock-ext.ts".into(),
                        size: 24,
                        missing: false,
                        binary: false,
                        text: Some("export default function() {}".into()),
                        pinned: true,
                    }],
                },
            });
        });
        settle(&mut rt, &mut clock);
        assert_no_horizontal_overflow(&rt, "extensions-modal-card", "gallery source view");
        assert_no_gal_a11y_issues(&rt, "gallery source view");
        let texts: Vec<String> = rt
            .elements()
            .into_iter()
            .filter(|e| !e.exiting)
            .filter_map(|e| e.text)
            .collect();
        assert!(texts.iter().any(|t| t == "Source: Clock"));
        assert!(texts.iter().any(|t| t == "Installed files."));
        assert!(texts.iter().any(|t| t == "clock-ext.ts"));

        press_key(&mut rt, "gal-source-back", &mut clock);
        assert!(rt.state.gallery_ui.source_open.is_none());
    }

    #[test]
    fn par2_p233_share_drop_in_and_p232_open_entry_points() {
        let (mut st, mut rx) = owner_state();
        st.ext_tab = 0;
        st.app.extensions = Some(ExtensionsResponse {
            modules: vec![
                ExtensionModuleRow {
                    file: "my-local.ts".into(),
                    title: "My Local".into(),
                    source: "drop-in".into(),
                    path: Some("~/.pi-pocket/extensions/my-local.ts".into()),
                    summary: "A local drop-in.".into(),
                    enabled: true,
                    required: false,
                    pip: None,
                    extensions: Vec::new(),
                    web: Some(ExtensionWebInfo {
                        commands: vec!["local-ping".into()],
                        client: Some("owner".into()),
                        ..ExtensionWebInfo::default()
                    }),
                    error: None,
                },
                ExtensionModuleRow {
                    file: "gallery.ts".into(),
                    title: "Gallery".into(),
                    source: "built-in".into(),
                    path: None,
                    summary: "Extension gallery.".into(),
                    enabled: true,
                    required: false,
                    pip: None,
                    extensions: Vec::new(),
                    web: None,
                    error: None,
                },
                ExtensionModuleRow {
                    file: "session-cleanup.ts".into(),
                    title: "Session cleanup".into(),
                    source: "built-in".into(),
                    path: None,
                    summary: "Clean up archived sessions.".into(),
                    enabled: true,
                    required: false,
                    pip: None,
                    extensions: Vec::new(),
                    web: Some(ExtensionWebInfo {
                        client: Some("owner".into()),
                        ..ExtensionWebInfo::default()
                    }),
                    error: None,
                },
            ],
            guard: GuardStatus::default(),
            drop_ins: Some("~/.pi-pocket/extensions".into()),
        });
        st.app.server_meta.ui.push(ExtensionUiModuleInfo {
            module: "session-cleanup".into(),
            title: "Session cleanup".into(),
            url: "/x/session-cleanup/1/index.js".into(),
            tools: Vec::new(),
        });
        st.app.selected_extension_file = Some("my-local.ts".into());

        let mut rt = Runtime::new(st, crate::ui::render_root, VIEW, Env::new(true, 1.0));
        let mut clock = 0.0;
        settle(&mut rt, &mut clock);
        while rx.try_recv().is_ok() {}

        assert_no_horizontal_overflow(&rt, "extensions-modal-card", "inspector local drop-in");
        assert_no_gal_a11y_issues(&rt, "inspector local drop-in");

        // P-232: local drop-in with web.client not in ServerMeta::ui shows plain no-address notice
        // and lists its slash command.
        let texts: Vec<String> = rt
            .elements()
            .into_iter()
            .filter(|e| !e.exiting)
            .filter_map(|e| e.text)
            .collect();
        assert!(
            texts
                .iter()
                .any(|t| t == "No web address is available for this extension's screen."),
            "P-232: entry with no web address must show plain notice; got {texts:?}"
        );
        assert!(
            texts
                .iter()
                .any(|t| t.contains("Slash commands: /local-ping")),
            "P-232: slash commands must show in entry points; got {texts:?}"
        );

        // P-233: Share… button opens Share view and loads draft.
        press_key(&mut rt, "ext-share-my-local.ts", &mut clock);
        assert_eq!(
            rt.state.gallery_ui.share_open.as_deref(),
            Some("my-local.ts")
        );
        let cmds_share: Vec<_> = std::iter::from_fn(|| rx.try_recv().ok()).collect();
        assert!(cmds_share.iter().any(|c| matches!(
            c,
            BackendCommand::LoadGalleryShare { file } if file == "my-local.ts"
        )));

        rt.update(|st, _| {
            st.apply_backend_event(BackendEvent::GalleryShareLoaded {
                file: "my-local.ts".into(),
                draft: Box::new(GalleryShareDraft {
                    name: "my-local".into(),
                    entry: json!({
                        "name": "my-local",
                        "author": { "name": "Owner" },
                        "files": [{ "name": "my-local.ts", "size": 512 }]
                    }),
                    problems: Vec::new(),
                    notes: Vec::new(),
                    declares_known: true,
                    repo_url: Some("https://github.com/o/g".into()),
                    contributing_url: Some(
                        "https://github.com/o/g/blob/main/CONTRIBUTING.md".into(),
                    ),
                    new_entry_page: Some(
                        "https://github.com/o/g/new/main?filename=entries/my-local.json".into(),
                    ),
                }),
            });
        });
        settle(&mut rt, &mut clock);
        assert_no_horizontal_overflow(&rt, "extensions-modal-card", "share view");
        assert_no_gal_a11y_issues(&rt, "share view");

        // Pre-filled author name from draft; PR button starts disabled until repo+commit are given.
        assert_eq!(rt.state.gallery_ui.share_author_name.text, "Owner");
        let pr_disabled = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some("gal-share-open-pr"))
            .expect("gal-share-open-pr");
        assert!(
            pr_disabled.disabled,
            "PR button must be disabled while repo/commit missing"
        );

        rt.update(|st, _| {
            st.gallery_ui.share_repo.replace_text("o/my-local");
            st.gallery_ui
                .share_commit
                .replace_text("0123456789abcdef0123456789abcdef01234567");
        });
        settle(&mut rt, &mut clock);
        let pr_enabled = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some("gal-share-open-pr"))
            .expect("gal-share-open-pr");
        assert!(
            !pr_enabled.disabled,
            "PR button must enable once fields are valid"
        );

        // Close Share view, then test P-232 "Open …" on gallery.ts and session-cleanup.ts.
        press_key(&mut rt, "gal-share-back", &mut clock);
        rt.update(|st, _| {
            st.app.selected_extension_file = Some("gallery.ts".into());
        });
        settle(&mut rt, &mut clock);
        press_key(&mut rt, "ext-open-entry-gallery.ts", &mut clock);
        assert_eq!(
            rt.state.ext_tab, 1,
            "P-232: Open Gallery must switch to Discover tab"
        );

        rt.update(|st, _| {
            st.ext_tab = 0;
            st.app.selected_extension_file = Some("session-cleanup.ts".into());
        });
        settle(&mut rt, &mut clock);
        press_key(&mut rt, "ext-open-entry-session-cleanup.ts", &mut clock);
        assert_eq!(
            rt.state.overlay,
            Some(Overlay::SessionCleanup),
            "P-232: Open Clean up must open SessionCleanup overlay"
        );
        assert_eq!(
            rt.state.app.active_modal, None,
            "P-232: opening an overlay entry point must close the Extensions modal"
        );
    }
}
