//! Contract test between the desktop's HTTP calls and the Pi Pocket server (X-03).
//!
//! Offline part (every `cargo test`):
//! - Every server route that the desktop calls (`/api/…`, `/a/…` string literals in
//!   `crates/*/src/**/*.rs`, so `client.rs` and a split `client/**` both count) must exist on the
//!   server. The server routes come from `tests/fixtures/server-routes-<version>.json`, which
//!   `scripts/contract/extract-routes.mjs` writes from the pinned web checkout.
//!   Known gaps: `tests/fixtures/desktop-route-gaps.txt`.
//! - Every server route that the desktop does not call must be triaged in
//!   `tests/fixtures/unused-server-routes.txt` with an ISSUES id or `n/a: <reason>`. A new server
//!   route that nobody has triaged fails the test.
//!
//! Live part (`--ignored`, needs a seeded throwaway server, see `scripts/contract/live.sh`):
//! every desktop GET route and the SSE stream are decoded into the `pp-protocol` types. A decode
//! error and each field that the desktop types drop must be triaged in
//! `tests/fixtures/unknown-fields.txt`, else the test fails.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use pp_protocol::{ConversationId, PocketClient, ProtocolError, ServerEvent, SseParser};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

#[test]
fn server_route_fixture_matches_install_pin() {
    let pin = pp_protocol::compat::TESTED_SERVER_VERSION;
    assert_eq!(load_server_routes().version, pin);
    let fixture = fixtures_dir().join(format!("server-routes-{pin}.json"));
    assert!(fixture.is_file(), "missing {}", fixture.display());
}

#[test]
fn desktop_routes_exist_on_the_server() {
    let server = load_server_routes();
    let desktop = scan_workspace();
    let gaps = load_desktop_gaps();
    if std::env::var_os("PP_CONTRACT_DUMP").is_some() {
        for d in &desktop {
            println!("desktop: {:<55} {}:{}", d.key(), d.file, d.line);
        }
    }
    let report = check_desktop_routes(&desktop, &server.routes, &gaps);
    for note in &report.notes {
        println!("note: {note}");
    }
    assert!(
        report.errors.is_empty(),
        "{} desktop route(s) do not exist on pi-pocket {}:\n  {}\n\nFix the route in pp-protocol, or, for a known gap, add \
         `METHOD /path  <ISSUES id> <text>` to tests/fixtures/desktop-route-gaps.txt.",
        report.errors.len(),
        server.version,
        report.errors.join("\n  ")
    );
}

#[test]
fn every_server_route_is_used_or_triaged() {
    let server = load_server_routes();
    let desktop = scan_workspace();
    let unused = load_unused_server_routes();
    let report = check_server_routes(&desktop, &server.routes, &unused);
    for note in &report.notes {
        println!("note: {note}");
    }
    assert!(
        report.errors.is_empty(),
        "{} problem(s) with the server routes of pi-pocket {}:\n  {}\n\nTriage each new server route in \
         tests/fixtures/unused-server-routes.txt as `METHOD /path  <ISSUES id or n/a: reason>`.",
        report.errors.len(),
        server.version,
        report.errors.join("\n  ")
    );
}

#[test]
fn allowlists_are_well_formed() {
    // The loaders panic on a bad line; this test names them on their own.
    let _ = load_desktop_gaps();
    let _ = load_unused_server_routes();
    let _ = load_unknown_fields();
}

#[test]
fn removing_a_used_route_from_the_server_fixture_fails() {
    let server = load_server_routes();
    let desktop = scan_workspace();
    let gaps = load_desktop_gaps();
    let submit = DesktopRoute::parse_key("POST /api/c/*/submit");
    assert!(
        desktop
            .iter()
            .any(|d| d.method == submit.method && d.segments == submit.segments),
        "the desktop must call POST /api/c/:id/submit"
    );
    let pruned: Vec<ServerRoute> = server
        .routes
        .iter()
        .filter(|r| !r.matches(&submit.method, &submit.segments))
        .cloned()
        .collect();
    assert!(pruned.len() < server.routes.len());
    let report = check_desktop_routes(&desktop, &pruned, &gaps);
    assert!(
        report
            .errors
            .iter()
            .any(|e| e.contains("POST /api/c/*/submit")),
        "expected a failure for the removed route, got {:?}",
        report.errors
    );
}

#[test]
fn optional_subscription_usage_gap_is_limited_to_the_registered_get() {
    let mut gaps = load_desktop_gaps();
    gaps.retain(|g| g.key.contains("/api/x/subscription-usage/"));
    let route = DesktopRoute::parse_key("GET /api/x/subscription-usage/usage");
    let wrong_method = DesktopRoute::parse_key("POST /api/x/subscription-usage/usage");
    let wrong_path = DesktopRoute::parse_key("GET /api/x/subscription-usage/other");
    let report = check_desktop_routes(&[route, wrong_method, wrong_path], &[], &gaps);
    assert_eq!(report.errors.len(), 2, "{:?}", report.errors);
    assert!(report.errors[0].starts_with("POST /api/x/subscription-usage/usage "));
    assert!(report.errors[1].starts_with("GET /api/x/subscription-usage/other "));
}

#[test]
fn a_new_untriaged_server_route_fails() {
    let server = load_server_routes();
    let desktop = scan_workspace();
    let unused = load_unused_server_routes();
    let mut routes = server.routes.clone();
    routes.push(ServerRoute::parse_key(
        "POST /api/c/:id/brand-new-thing",
        "test",
    ));
    let report = check_server_routes(&desktop, &routes, &unused);
    assert!(
        report
            .errors
            .iter()
            .any(|e| e.contains("POST /api/c/:id/brand-new-thing")),
        "expected a failure for the new route, got {:?}",
        report.errors
    );
}

#[test]
fn scanner_reads_the_single_file_layout() {
    let src = r##"
use reqwest::Method;

impl PocketClient {
    /// GET `/api/not-a-call` (a doc comment is not a call)
    pub async fn sessions(&self) -> Result<Vec<SessionListItem>, ProtocolError> {
        self.get_json("/api/sessions").await
    }

    pub async fn submit(&self, id: ConversationId) -> Result<(), ProtocolError> {
        let _: Value = self
            .post_json(
                &format!("/api/c/{id}/submit"),
                &body,
            )
            .await?;
        Ok(())
    }

    pub async fn upload(&self, conv_id: ConversationId) -> Result<(), ProtocolError> {
        let url = self.build_url(&format!("/api/c/{conv_id}/upload"), &[("name", "a b")])?;
        let resp = self.send_request(Method::POST, url, true, true, None).await?;
        Ok(())
    }

    pub async fn files(&self, id: ConversationId) -> Result<FileList, ProtocolError> {
        self.get_json_with_query(&format!("/api/c/{id}/view"), &[("path", "x")], true).await
    }

    pub async fn remove(&self, id: &str) -> Result<(), ProtocolError> {
        let _: Value = self.delete_json(&format!("/api/x/relay/connectors/{id}")).await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn t() {
        client.get_json("/api/only-in-tests");
        let s = "}"; // a brace in a string must not end the module
    }
}
"##;
    let routes = scan_rust_source("client.rs", src).expect("scan");
    let keys: Vec<String> = routes.iter().map(|r| r.key()).collect();
    assert_eq!(
        keys,
        vec![
            "GET /api/sessions",
            "POST /api/c/*/submit",
            "POST /api/c/*/upload",
            "GET /api/c/*/view",
            "DELETE /api/x/relay/connectors/*",
        ]
    );
}

#[test]
fn scanner_reads_the_split_layout() {
    let dir = std::env::temp_dir().join(format!("pp-contract-split-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let client = dir.join("crates/pp-protocol/src/client");
    std::fs::create_dir_all(&client).unwrap();
    std::fs::write(
        dir.join("crates/pp-protocol/src/lib.rs"),
        "pub mod client;\n",
    )
    .unwrap();
    std::fs::write(
        client.join("mod.rs"),
        "mod sessions;\nimpl PocketClient { pub async fn me(&self) { self.get_json(\"/api/me\").await } }\n",
    )
    .unwrap();
    std::fs::write(
        client.join("sessions.rs"),
        "impl PocketClient {\n    pub async fn goal(&self, id: u64) {\n        self.post_json(&format!(\"/api/c/{id}/goal\"), &b).await\n    }\n}\n",
    )
    .unwrap();
    let routes = scan_tree(&dir.join("crates")).expect("scan");
    let _ = std::fs::remove_dir_all(&dir);
    let mut keys: Vec<String> = routes.iter().map(|r| r.key()).collect();
    keys.sort();
    assert_eq!(keys, vec!["GET /api/me", "POST /api/c/*/goal"]);
}

#[test]
fn scanner_refuses_a_route_with_no_method() {
    let src = "fn path() -> String { format!(\"/api/c/{id}/mystery\") }\n";
    let err = scan_rust_source("x.rs", src).expect_err("no method");
    assert!(
        err.iter().any(|e| e.contains("/api/c/{id}/mystery")),
        "{err:?}"
    );
}

#[test]
fn unknown_field_finder() {
    // `typed` is what the desktop type keeps (decoded, then serialized again).
    let raw = serde_json::json!({
        "id": 1,
        "gone": null,
        "card": {"x": 1},
        "entries": [{"id": 2, "presentation": "raw"}],
        "nested": {"keep": true, "extra": 3}
    });
    let typed = serde_json::json!({
        "id": 1,
        "entries": [{"id": 2}],
        "nested": {"keep": true}
    });
    let mut found = BTreeSet::new();
    unknown_fields(&raw, &typed, "", &mut found);
    let found: Vec<&str> = found.iter().map(String::as_str).collect();
    assert_eq!(
        found,
        vec!["card", "entries[].presentation", "nested.extra"]
    );
}

#[test]
fn route_matching_rules() {
    let exact = ServerRoute::parse_key("GET /api/c/:id/files", "t");
    let open = ServerRoute::parse_key("POST /api/approvals/:param/**", "t");
    let d = |k: &str| DesktopRoute::parse_key(k);
    let files = d("GET /api/c/*/files");
    assert!(exact.matches(&files.method, &files.segments));
    let files_post = d("POST /api/c/*/files");
    assert!(!exact.matches(&files_post.method, &files_post.segments));
    let longer = d("GET /api/c/*/files/more");
    assert!(!exact.matches(&longer.method, &longer.segments));
    let approval = d("POST /api/approvals/*");
    assert!(open.matches(&approval.method, &approval.segments));
    let short = d("POST /api/approvals");
    assert!(!open.matches(&short.method, &short.segments));
    // A desktop placeholder matches a server literal: `/browser/{action}` reaches `/browser/navigate`.
    let nav = ServerRoute::parse_key("POST /api/c/:id/browser/navigate/**", "t");
    let any_action = d("POST /api/c/*/browser/*");
    assert!(nav.matches(&any_action.method, &any_action.segments));
}

// ── Fixtures ─────────────────────────────────────────────────────────────────────────────────

fn crate_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn fixtures_dir() -> PathBuf {
    crate_dir().join("tests/fixtures")
}

fn workspace_crates_dir() -> PathBuf {
    crate_dir().parent().expect("crates dir").to_path_buf()
}

/// One server route: `/api/c/:id/files` (exact) or `/api/running/**` (`open`: more parts may follow).
/// Method `ANY` is a top-level path that takes every method (`/a/…` artifacts).
#[derive(Debug, Clone)]
struct ServerRoute {
    key: String,
    method: String,
    /// Path parts after the leading `/`; `None` is a parameter.
    segments: Vec<Option<String>>,
    open: bool,
    source: String,
}

impl ServerRoute {
    fn parse_key(key: &str, source: &str) -> Self {
        let (method, path) = key.split_once(' ').expect("METHOD /path");
        let (path, open) = match path.strip_suffix("/**") {
            Some(p) => (p, true),
            None => (path, false),
        };
        let segments = path
            .split('/')
            .filter(|s| !s.is_empty())
            .map(|s| {
                if s.starts_with(':') {
                    None
                } else {
                    Some(s.to_string())
                }
            })
            .collect();
        ServerRoute {
            key: key.to_string(),
            method: method.to_string(),
            segments,
            open,
            source: source.to_string(),
        }
    }

    /// Does a desktop call (`*` = a value the desktop fills in) reach this route?
    fn matches(&self, method: &str, desktop: &[String]) -> bool {
        if method != self.method && self.method != "ANY" {
            return false;
        }
        let len_ok = if self.open {
            desktop.len() >= self.segments.len()
        } else {
            desktop.len() == self.segments.len()
        };
        len_ok
            && self.segments.iter().zip(desktop).all(|(s, d)| match s {
                None => true,
                Some(lit) => d == "*" || d == lit,
            })
    }
}

struct ServerFixture {
    version: String,
    routes: Vec<ServerRoute>,
}

impl ServerFixture {
    /// The first path parts the server answers (`api`, `a`, `x`, …): a desktop literal that starts
    /// with one of them is a call to the server.
    fn prefixes(&self) -> Vec<String> {
        let set: BTreeSet<String> = self
            .routes
            .iter()
            .filter_map(|r| r.segments.first().cloned().flatten())
            .filter(|p| !p.contains('.'))
            .collect();
        set.into_iter().collect()
    }
}

fn load_server_routes() -> ServerFixture {
    let dir = fixtures_dir();
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .expect("tests/fixtures")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("server-routes-") && n.ends_with(".json"))
        })
        .collect();
    files.sort();
    assert_eq!(
        files.len(),
        1,
        "tests/fixtures must hold exactly one server-routes-<version>.json, found {files:?}"
    );
    let text = std::fs::read_to_string(&files[0]).expect("read server routes");
    let doc: serde_json::Value = serde_json::from_str(&text).expect("server routes JSON");
    let version = doc["version"].as_str().expect("version").to_string();
    let routes = doc["routes"]
        .as_array()
        .expect("routes")
        .iter()
        .map(|r| {
            let key = r["key"].as_str().expect("route key");
            ServerRoute::parse_key(key, r["source"].as_str().unwrap_or(""))
        })
        .collect::<Vec<_>>();
    assert!(routes.len() > 100, "the server fixture looks truncated");
    ServerFixture { version, routes }
}

/// One allowlist line: `KEY  TAG [text]`, where TAG is an ISSUES id (`P-123`, `L-004`, `X-03`,
/// `Q-01`) or `n/a:`.
#[derive(Debug, Clone)]
struct Triage {
    key: String,
    reason: String,
    line: usize,
}

fn is_issue_id(tag: &str) -> bool {
    let tag = tag.trim_end_matches([',', ';']);
    let Some((prefix, number)) = tag.split_once('-') else {
        return false;
    };
    matches!(prefix, "P" | "L" | "X" | "Q")
        && !number.is_empty()
        && number.chars().all(|c| c.is_ascii_digit())
}

/// Reads an allowlist whose keys have `key_words` words (`METHOD /path` = 2).
fn load_allowlist(name: &str, key_words: usize) -> Vec<Triage> {
    let path = fixtures_dir().join(name);
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {name}: {e}"));
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    for (i, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let words: Vec<&str> = line.split_whitespace().collect();
        assert!(
            words.len() > key_words,
            "{name}:{}: a line needs `{}` and a reason: {line}",
            i + 1,
            if key_words == 2 {
                "METHOD /path"
            } else {
                "KEY"
            }
        );
        let key = words[..key_words].join(" ");
        let tag = words[key_words];
        assert!(
            is_issue_id(tag) || tag == "n/a:",
            "{name}:{}: the reason must start with an ISSUES id (P-123, L-004, X-03, Q-01) or `n/a:`, got `{tag}`",
            i + 1
        );
        if tag == "n/a:" {
            assert!(
                words.len() > key_words + 1,
                "{name}:{}: `n/a:` needs a reason",
                i + 1
            );
        }
        assert!(
            seen.insert(key.clone()),
            "{name}:{}: `{key}` is listed twice",
            i + 1
        );
        out.push(Triage {
            key,
            reason: words[key_words..].join(" "),
            line: i + 1,
        });
    }
    out
}

fn load_desktop_gaps() -> Vec<Triage> {
    load_allowlist("desktop-route-gaps.txt", 2)
}

fn load_unused_server_routes() -> Vec<Triage> {
    load_allowlist("unused-server-routes.txt", 2)
}

fn load_unknown_fields() -> Vec<Triage> {
    load_allowlist("unknown-fields.txt", 2)
}

// ── Desktop scanner ──────────────────────────────────────────────────────────────────────────

/// One HTTP call of the desktop: `POST /api/c/*/submit` (`*` = a value the code fills in).
#[derive(Debug, Clone, PartialEq, Eq)]
struct DesktopRoute {
    method: String,
    segments: Vec<String>,
    /// The literal as written, without the query.
    literal: String,
    file: String,
    line: usize,
}

impl DesktopRoute {
    fn parse_key(key: &str) -> Self {
        let (method, path) = key.split_once(' ').expect("METHOD /path");
        DesktopRoute {
            method: method.to_string(),
            segments: path_segments(path),
            literal: path.to_string(),
            file: String::new(),
            line: 0,
        }
    }

    fn key(&self) -> String {
        format!("{} /{}", self.method, self.segments.join("/"))
    }
}

fn path_segments(path: &str) -> Vec<String> {
    let path = path.split(['?', '#']).next().unwrap_or("");
    path.split('/')
        .filter(|s| !s.is_empty())
        .map(|s| {
            if s.contains('{') || s == "*" {
                "*".to_string()
            } else {
                s.to_string()
            }
        })
        .collect()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Class {
    Code,
    Comment,
    Str,
}

struct Lexed {
    chars: Vec<char>,
    class: Vec<Class>,
    /// String literals: (start of the opening quote, end after the closing quote, content).
    strings: Vec<(usize, usize, String)>,
}

/// Splits Rust source into code, comments, and string literals (enough for route scanning).
fn lex(src: &str) -> Lexed {
    let chars: Vec<char> = src.chars().collect();
    let n = chars.len();
    let mut class = vec![Class::Code; n];
    let mut strings = Vec::new();
    let mut i = 0;
    while i < n {
        let c = chars[i];
        let next = chars.get(i + 1).copied();
        if c == '/' && next == Some('/') {
            while i < n && chars[i] != '\n' {
                class[i] = Class::Comment;
                i += 1;
            }
            continue;
        }
        if c == '/' && next == Some('*') {
            let mut depth = 0usize;
            while i < n {
                if chars[i] == '/' && chars.get(i + 1) == Some(&'*') {
                    depth += 1;
                    class[i] = Class::Comment;
                    class[i + 1] = Class::Comment;
                    i += 2;
                    continue;
                }
                if chars[i] == '*' && chars.get(i + 1) == Some(&'/') {
                    depth -= 1;
                    class[i] = Class::Comment;
                    class[i + 1] = Class::Comment;
                    i += 2;
                    if depth == 0 {
                        break;
                    }
                    continue;
                }
                class[i] = Class::Comment;
                i += 1;
            }
            continue;
        }
        let ident_before = i > 0 && (chars[i - 1].is_alphanumeric() || chars[i - 1] == '_');
        // Raw strings: r"…", r#"…"#, br"…".
        if (c == 'r' || (c == 'b' && next == Some('r'))) && !ident_before {
            let mut j = if c == 'b' { i + 2 } else { i + 1 };
            let mut hashes = 0;
            while j < n && chars[j] == '#' {
                hashes += 1;
                j += 1;
            }
            if j < n && chars[j] == '"' {
                let start = i;
                let body = j + 1;
                let mut k = body;
                loop {
                    if k >= n {
                        break;
                    }
                    if chars[k] == '"' && (0..hashes).all(|h| chars.get(k + 1 + h) == Some(&'#')) {
                        break;
                    }
                    k += 1;
                }
                let content: String = chars[body..k.min(n)].iter().collect();
                let end = (k + 1 + hashes).min(n);
                for slot in class.iter_mut().take(end).skip(start) {
                    *slot = Class::Str;
                }
                strings.push((start, end, content));
                i = end;
                continue;
            }
        }
        if c == '"' {
            let start = i;
            let mut k = i + 1;
            let mut content = String::new();
            while k < n && chars[k] != '"' {
                if chars[k] == '\\' && k + 1 < n {
                    content.push(chars[k]);
                    content.push(chars[k + 1]);
                    k += 2;
                    continue;
                }
                content.push(chars[k]);
                k += 1;
            }
            let end = (k + 1).min(n);
            for slot in class.iter_mut().take(end).skip(start) {
                *slot = Class::Str;
            }
            strings.push((start, end, content));
            i = end;
            continue;
        }
        if c == '\'' {
            // A char literal ('x', '\n', '\u{1F600}'), else a lifetime.
            let is_char = (next == Some('\\'))
                || (chars.get(i + 2) == Some(&'\'') && next.is_some_and(|ch| ch != '\''));
            if is_char {
                let start = i;
                let mut k = i + 1;
                while k < n && chars[k] != '\'' {
                    if chars[k] == '\\' {
                        k += 1;
                    }
                    k += 1;
                }
                let end = (k + 1).min(n);
                for slot in class.iter_mut().take(end).skip(start) {
                    *slot = Class::Str;
                }
                i = end;
                continue;
            }
        }
        i += 1;
    }
    Lexed {
        chars,
        class,
        strings,
    }
}

impl Lexed {
    fn code_at(&self, i: usize) -> bool {
        self.class[i] == Class::Code
    }

    fn line_of(&self, pos: usize) -> usize {
        1 + self.chars[..pos].iter().filter(|c| **c == '\n').count()
    }

    fn code_starts_with(&self, pos: usize, word: &str) -> bool {
        word.chars()
            .enumerate()
            .all(|(k, w)| self.chars.get(pos + k) == Some(&w) && self.code_at(pos + k))
    }

    /// Ranges of `#[cfg(test)]` items (attribute to the closing brace or semicolon).
    fn test_ranges(&self) -> Vec<(usize, usize)> {
        let mut out = Vec::new();
        let n = self.chars.len();
        let mut i = 0;
        while i < n {
            if self.code_starts_with(i, "#[cfg(test)]") {
                let start = i;
                let mut k = i + "#[cfg(test)]".len();
                while k < n && !(self.code_at(k) && (self.chars[k] == '{' || self.chars[k] == ';'))
                {
                    k += 1;
                }
                if k < n && self.chars[k] == '{' {
                    let mut depth = 0i32;
                    while k < n {
                        if self.code_at(k) {
                            match self.chars[k] {
                                '{' => depth += 1,
                                '}' => {
                                    depth -= 1;
                                    if depth == 0 {
                                        break;
                                    }
                                }
                                _ => {}
                            }
                        }
                        k += 1;
                    }
                }
                out.push((start, (k + 1).min(n)));
                i = k + 1;
                continue;
            }
            i += 1;
        }
        out
    }

    /// The identifier of the call whose argument list holds `pos`: `post_json` in
    /// `self.post_json(&format!("/api/…"), …)` (a `format!` is looked through).
    fn enclosing_call(&self, pos: usize) -> Option<String> {
        let mut at = pos;
        loop {
            let open = self.unmatched_open_paren(at)?;
            let ident = self.ident_before(open)?;
            if ident.0 == "format" {
                at = ident.1;
                continue;
            }
            return Some(ident.0);
        }
    }

    fn unmatched_open_paren(&self, pos: usize) -> Option<usize> {
        let mut depth = 0i32;
        let mut k = pos;
        while k > 0 {
            k -= 1;
            if !self.code_at(k) {
                continue;
            }
            match self.chars[k] {
                ')' | ']' => depth += 1,
                '(' | '[' => {
                    if depth == 0 {
                        return (self.chars[k] == '(').then_some(k);
                    }
                    depth -= 1;
                }
                ';' | '{' | '}' if depth == 0 => return None,
                _ => {}
            }
        }
        None
    }

    /// The identifier right before `open` (skipping spaces and a macro `!`), and where it starts.
    fn ident_before(&self, open: usize) -> Option<(String, usize)> {
        let mut k = open;
        while k > 0 && self.chars[k - 1].is_whitespace() {
            k -= 1;
        }
        if k > 0 && self.chars[k - 1] == '!' {
            k -= 1;
        }
        let end = k;
        while k > 0 && (self.chars[k - 1].is_alphanumeric() || self.chars[k - 1] == '_') {
            k -= 1;
        }
        (k < end).then(|| (self.chars[k..end].iter().collect(), k))
    }

    /// The text of the `fn` that holds `pos` (from its `fn` to the next `fn`), code only.
    fn fn_region(&self, pos: usize) -> String {
        let is_fn_at = |k: usize| {
            self.code_starts_with(k, "fn ")
                && (k == 0 || !(self.chars[k - 1].is_alphanumeric() || self.chars[k - 1] == '_'))
        };
        let mut start = pos;
        while start > 0 && !is_fn_at(start) {
            start -= 1;
        }
        let mut end = pos;
        while end < self.chars.len() && !is_fn_at(end) {
            end += 1;
        }
        (start..end)
            .filter(|k| self.code_at(*k))
            .map(|k| self.chars[k])
            .filter(|c| !c.is_whitespace())
            .collect()
    }
}

fn method_of_call(ident: &str) -> Option<&'static str> {
    let verb = ident.split('_').next().unwrap_or("");
    match verb {
        "get" => Some("GET"),
        "post" => Some("POST"),
        "put" => Some("PUT"),
        "delete" => Some("DELETE"),
        "patch" => Some("PATCH"),
        _ => None,
    }
}

/// The method of a route literal that is not an argument of a `get_*`/`post_*` call: the one
/// `Method::X` (or `http().get(…)`) in its `fn`.
fn method_in_region(region: &str) -> Option<&'static str> {
    let mut found = BTreeSet::new();
    for (verb, method) in [
        ("GET", "GET"),
        ("POST", "POST"),
        ("PUT", "PUT"),
        ("DELETE", "DELETE"),
        ("PATCH", "PATCH"),
    ] {
        if region.contains(&format!("Method::{verb}")) {
            found.insert(method);
        }
        let lower = verb.to_ascii_lowercase();
        if region.contains(&format!("http().{lower}("))
            || region.contains(&format!("http.{lower}("))
        {
            found.insert(method);
        }
    }
    (found.len() == 1).then(|| *found.iter().next().expect("one"))
}

/// Every route literal of one Rust file (a string that starts with `/<prefix>/`, such as
/// `/api/…`), outside `#[cfg(test)]` items and comments.
fn scan_rust_source(file: &str, src: &str) -> Result<Vec<DesktopRoute>, Vec<String>> {
    scan_rust_source_with(file, src, &["api".to_string()])
}

fn scan_rust_source_with(
    file: &str,
    src: &str,
    prefixes: &[String],
) -> Result<Vec<DesktopRoute>, Vec<String>> {
    let lexed = lex(src);
    let tests = lexed.test_ranges();
    let mut routes = Vec::new();
    let mut errors = Vec::new();
    for (start, _end, content) in &lexed.strings {
        let is_route = prefixes.iter().any(|p| {
            content
                .strip_prefix('/')
                .and_then(|rest| rest.strip_prefix(p.as_str()))
                .is_some_and(|rest| rest.starts_with('/'))
        });
        if !is_route {
            continue;
        }
        if tests.iter().any(|(a, b)| start >= a && start < b) {
            continue;
        }
        let line = lexed.line_of(*start);
        let method = lexed
            .enclosing_call(*start)
            .and_then(|ident| method_of_call(&ident))
            .or_else(|| method_in_region(&lexed.fn_region(*start)));
        let literal = content.split(['?', '#']).next().unwrap_or("").to_string();
        match method {
            Some(method) => routes.push(DesktopRoute {
                method: method.to_string(),
                segments: path_segments(&literal),
                literal,
                file: file.to_string(),
                line,
            }),
            None => errors.push(format!(
                "{file}:{line}: cannot tell the HTTP method of \"{content}\" (call it through get_*/post_*/put_*/delete_*, or use one Method::X in its fn)"
            )),
        }
    }
    if errors.is_empty() {
        Ok(routes)
    } else {
        Err(errors)
    }
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<PathBuf> = entries.filter_map(|e| e.ok().map(|e| e.path())).collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// Scans `<crates>/*/src/**/*.rs`: the client in one file or split into modules, and any other
/// crate that calls a route.
fn scan_tree(crates: &Path) -> Result<Vec<DesktopRoute>, Vec<String>> {
    scan_tree_with(crates, &["api".to_string()])
}

fn scan_tree_with(crates: &Path, prefixes: &[String]) -> Result<Vec<DesktopRoute>, Vec<String>> {
    let mut files = Vec::new();
    let mut members: Vec<PathBuf> = std::fs::read_dir(crates)
        .expect("crates dir")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.join("src").is_dir())
        .collect();
    members.sort();
    for member in members {
        rust_files(&member.join("src"), &mut files);
    }
    let root = crates.parent().unwrap_or(crates);
    let mut routes = Vec::new();
    let mut errors = Vec::new();
    for file in files {
        let src = std::fs::read_to_string(&file).expect("read source");
        let label = file
            .strip_prefix(root)
            .unwrap_or(&file)
            .display()
            .to_string();
        match scan_rust_source_with(&label, &src, prefixes) {
            Ok(found) => routes.extend(found),
            Err(errs) => errors.extend(errs),
        }
    }
    if errors.is_empty() {
        Ok(routes)
    } else {
        Err(errors)
    }
}

fn scan_workspace() -> Vec<DesktopRoute> {
    let prefixes = load_server_routes().prefixes();
    let routes = scan_tree_with(&workspace_crates_dir(), &prefixes)
        .unwrap_or_else(|errs| panic!("route scanner:\n  {}", errs.join("\n  ")));
    assert!(
        routes.iter().any(|r| r.key() == "GET /api/sessions"),
        "the scanner found no GET /api/sessions: it no longer reads the client"
    );
    routes
}

// ── Checks ───────────────────────────────────────────────────────────────────────────────────

#[derive(Default)]
struct Report {
    errors: Vec<String>,
    notes: Vec<String>,
}

fn check_desktop_routes(
    desktop: &[DesktopRoute],
    server: &[ServerRoute],
    gaps: &[Triage],
) -> Report {
    let mut report = Report::default();
    let gap_keys: BTreeMap<&str, &Triage> = gaps.iter().map(|g| (g.key.as_str(), g)).collect();
    let mut used_gaps = BTreeSet::new();
    let mut seen = BTreeSet::new();
    for d in desktop {
        let key = d.key();
        if !seen.insert(key.clone()) {
            continue;
        }
        if server.iter().any(|s| s.matches(&d.method, &d.segments)) {
            continue;
        }
        if gap_keys.contains_key(key.as_str()) {
            used_gaps.insert(key.clone());
            continue;
        }
        report
            .errors
            .push(format!("{key}  ({}:{}, \"{}\")", d.file, d.line, d.literal));
    }
    for g in gaps {
        if !used_gaps.contains(&g.key) {
            report.errors.push(format!(
                "desktop-route-gaps.txt:{}: `{}` is no longer a gap (the server has it, or the desktop no longer calls it): remove the line",
                g.line, g.key
            ));
        }
    }
    report
}

fn check_server_routes(
    desktop: &[DesktopRoute],
    server: &[ServerRoute],
    unused: &[Triage],
) -> Report {
    let mut report = Report::default();
    let listed: BTreeMap<&str, &Triage> = unused.iter().map(|t| (t.key.as_str(), t)).collect();
    let server_keys: BTreeSet<&str> = server.iter().map(|s| s.key.as_str()).collect();
    for s in server {
        let used = desktop.iter().any(|d| s.matches(&d.method, &d.segments));
        match (used, listed.get(s.key.as_str())) {
            (true, Some(t)) => report.notes.push(format!(
                "unused-server-routes.txt:{}: `{}` is now called by the desktop ({}): the line can go",
                t.line, s.key, t.reason
            )),
            (false, None) => report
                .errors
                .push(format!("{}  (server {}) is not called by the desktop and not triaged", s.key, s.source)),
            _ => {}
        }
    }
    for t in unused {
        if !server_keys.contains(t.key.as_str()) {
            report.errors.push(format!(
                "unused-server-routes.txt:{}: `{}` is not a route of the server fixture",
                t.line, t.key
            ));
        }
    }
    report
}

// ── Live part ────────────────────────────────────────────────────────────────────────────────
//
// Run with `scripts/contract/live.sh` (it starts a seeded throwaway server), or against the data
// folder of a running throwaway server: `PP_CONTRACT_DATA_DIR=/path/to/throwaway/data cargo test
// -p pp-protocol --test contract -- --ignored --nocapture`.

/// The server under test: only a throwaway one. The test refuses the real data folder and a
/// folder with no running server (discovery would fall back to the default URL).
fn live_client() -> (PocketClient, String) {
    let Some(dir) = std::env::var_os("PP_CONTRACT_DATA_DIR") else {
        panic!(
            "PP_CONTRACT_DATA_DIR is not set. Run scripts/contract/live.sh, or point it at the data folder of a \
             seeded throwaway server (a `pi-pocket` data folder that is not your real `~/.pi-pocket`)."
        );
    };
    let dir = PathBuf::from(dir);
    let canon = std::fs::canonicalize(&dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display()));
    if let Some(home) = dirs::home_dir() {
        let real =
            std::fs::canonicalize(home.join(".pi-pocket")).unwrap_or(home.join(".pi-pocket"));
        assert!(
            canon != real,
            "refusing the real Pi Pocket data folder {}",
            real.display()
        );
    }
    let running = pp_protocol::read_running_server(&canon).unwrap_or_else(|| {
        panic!(
            "no running server in {} (launcher-running.json)",
            canon.display()
        )
    });
    let url = running.url.expect("launcher-running.json has no url");
    assert!(
        url.trim_end_matches('/') != pp_protocol::DEFAULT_LOCAL_URL.trim_end_matches('/'),
        "refusing the default server address {url}: the contract test needs a throwaway server"
    );
    let token = pp_protocol::read_owner_token(&canon).expect("owner token of the throwaway server");
    (PocketClient::new(&url, &token).expect("client"), token)
}

/// What the live probes found.
#[derive(Default)]
struct Live {
    covered: BTreeMap<String, String>,
    errors: Vec<String>,
    notes: Vec<String>,
    /// (source, field path) of fields that the desktop types drop.
    unknown: BTreeSet<(String, String)>,
}

fn is_missing_route(err: &ProtocolError) -> bool {
    matches!(err, ProtocolError::Api { status: 404, message } if message.contains("Unknown") && message.contains("route"))
}

/// Fields of `raw` that the typed value does not keep (`typed` = the decoded value serialized again).
fn unknown_fields(raw: &Value, typed: &Value, path: &str, out: &mut BTreeSet<String>) {
    let join = |key: &str| {
        if path.is_empty() {
            key.to_string()
        } else {
            format!("{path}.{key}")
        }
    };
    match (raw, typed) {
        (Value::Object(r), Value::Object(t)) => {
            for (k, v) in r {
                match t.get(k) {
                    Some(tv) => unknown_fields(v, tv, &join(k), out),
                    None if !v.is_null() => {
                        out.insert(join(k));
                    }
                    None => {}
                }
            }
        }
        (Value::Array(r), Value::Array(t)) => {
            let inner = format!("{path}[]");
            for (rv, tv) in r.iter().zip(t) {
                unknown_fields(rv, tv, &inner, out);
            }
        }
        (Value::Object(r), Value::Null) => {
            for k in r.keys() {
                out.insert(join(k));
            }
        }
        _ => {}
    }
}

impl Live {
    fn cover(&mut self, key: &str, outcome: impl Into<String>) {
        self.covered.insert(key.to_string(), outcome.into());
    }

    /// Records a failed call: a missing route or a decode error fails; a resource the seed lacks is a note.
    fn failed(&mut self, key: &str, err: &ProtocolError) {
        match err {
            _ if is_missing_route(err) => self
                .errors
                .push(format!("{key}: the live server has no such route ({err})")),
            ProtocolError::Api { status, message } => {
                self.notes.push(format!(
                    "{key}: not checked, the seeded server answers HTTP {status}: {message}"
                ));
                self.cover(key, format!("HTTP {status}"));
                return;
            }
            ProtocolError::Json(e) => {
                // Triaged like an unknown field (`(decode)`), so a known gap can be listed.
                self.notes
                    .push(format!("{key}: the response does not decode: {e}"));
                self.unknown
                    .insert((key.replacen(' ', "_", 1), "(decode)".into()));
                return self.cover(key, "no decode");
            }
            other => self.errors.push(format!("{key}: {other}")),
        }
        self.cover(key, "failed");
    }

    /// A JSON route: decode through the client method, then compare the raw body with what the type keeps.
    async fn json<T: Serialize>(
        &mut self,
        client: &PocketClient,
        key: &str,
        raw_path: &str,
        result: Result<T, ProtocolError>,
    ) {
        self.json_at(client, key, raw_path, "", result).await;
    }

    /// As `json`, for a client method that returns a part of the body (`pointer`, as `/entries`)
    /// and drops the rest.
    async fn json_at<T: Serialize>(
        &mut self,
        client: &PocketClient,
        key: &str,
        raw_path: &str,
        pointer: &str,
        result: Result<T, ProtocolError>,
    ) {
        let typed = match result {
            Ok(v) => v,
            Err(e) => return self.failed(key, &e),
        };
        let raw: Result<Value, ProtocolError> = if raw_path.starts_with("/api/x/") {
            client.get_json_with_pocket_header(raw_path).await
        } else {
            client.get_json(raw_path).await
        };
        let raw = match raw {
            Ok(v) => v,
            Err(e) => {
                self.errors.push(format!(
                    "{key}: raw GET {raw_path} failed after the typed call worked: {e}"
                ));
                return self.cover(key, "failed");
            }
        };
        let typed = serde_json::to_value(&typed).expect("serialize the decoded value");
        let mut found = BTreeSet::new();
        let part = if pointer.is_empty() {
            Some(&raw)
        } else {
            raw.pointer(pointer)
        };
        match part {
            Some(part) => unknown_fields(part, &typed, pointer.trim_start_matches('/'), &mut found),
            None => self
                .errors
                .push(format!("{key}: the body has no `{pointer}`")),
        }
        let source = key.replacen(' ', "_", 1);
        for f in found {
            self.unknown.insert((source.clone(), f));
        }
        self.cover(key, "decoded");
    }

    /// A text or bytes route: the call must work.
    fn plain<T>(&mut self, key: &str, result: Result<T, ProtocolError>) {
        match result {
            Ok(_) => self.cover(key, "ok"),
            Err(e) => self.failed(key, &e),
        }
    }

    fn skip(&mut self, key: &str, why: &str) {
        self.notes.push(format!("{key}: not checked: {why}"));
        self.cover(key, "skipped");
    }
}

/// Decodes one SSE payload as the desktop does (`pp_protocol::sse::parse_sse_event`) and returns
/// the value the type keeps, for the unknown-field compare.
fn decode_sse(event: &str, data: &str) -> Option<Result<Value, String>> {
    fn typed<T: DeserializeOwned + Serialize>(data: &str) -> Result<Value, String> {
        let v: T = serde_json::from_str(data).map_err(|e| e.to_string())?;
        serde_json::to_value(&v).map_err(|e| e.to_string())
    }
    use pp_protocol::*;
    use std::collections::HashMap;
    Some(match event {
        "hello" => typed::<HelloPayload>(data),
        "sessions" => typed::<Vec<SessionListItem>>(data),
        "switched" => typed::<SwitchedEvent>(data),
        "view" | "pipview" => typed::<ViewPayload>(data),
        "chat" => typed::<ChatEvent>(data),
        "notes" => typed::<NotesEvent>(data),
        "presence" => typed::<PresenceEvent>(data),
        "peek" => typed::<PeekSummary>(data),
        "users" => typed::<Vec<PersonSummary>>(data),
        "models" => typed::<Vec<ModelSummary>>(data),
        "folder-favorites" => typed::<Vec<String>>(data),
        "workspaces" => typed::<PersonWorkspaces>(data),
        "seen" => typed::<HashMap<String, u64>>(data),
        "usage" => {
            let raw: Value = serde_json::from_str(data).map_err(|e| e.to_string()).ok()?;
            if raw.get("providers").is_some() || raw.get("at").is_some() {
                typed::<UsageSnapshot>(data)
            } else {
                Ok(raw)
            }
        }
        "notice" => typed::<NoticeEvent>(data),
        "missing" => typed::<MissingEvent>(data),
        "embedder-notify" | "desktop-notify" | "notify" => typed::<EmbedderNotifyEvent>(data),
        "auth" => typed::<AuthEventPayload>(data),
        "ext" => typed::<ExtSseEvent>(data),
        "pip" => typed::<Option<PipStatus>>(data),
        "subagents" => typed::<Vec<SubagentBoardEntry>>(data),
        "browser" => typed::<BrowserState>(data).map(|mut v| {
            if let Value::Object(m) = &mut v {
                m.insert("conversationId".into(), Value::Null);
            }
            v
        }),
        _ => return None,
    })
}

/// Events with no payload to decode.
const SSE_NO_PAYLOAD: &[&str] = &["ping", "closing", "memory"];

/// Switches the stream to the next session of `queue`; false when none is left.
async fn next_view(
    client: &PocketClient,
    connection: &Option<String>,
    queue: &mut Vec<ConversationId>,
    seq: &mut u64,
    live: &mut Live,
) -> bool {
    let (Some(connection), Some(next)) = (connection, queue.pop()) else {
        return false;
    };
    *seq += 1;
    if let Err(e) = client
        .switch_conversation(connection, Some(next), *seq)
        .await
    {
        live.errors.push(format!("POST /api/switch to {next}: {e}"));
    }
    true
}

/// Reads the event stream while it views every session (main first) and decodes each payload.
async fn live_sse(
    client: &PocketClient,
    token: &str,
    sessions: &[ConversationId],
    live: &mut Live,
) {
    let main = sessions[0];
    use futures_util::StreamExt;
    let url = format!(
        "{}/api/events?tab=contract-test&p=4&embedder=notify&c={main}",
        client.base_url()
    );
    let resp = client
        .http()
        .get(&url)
        .bearer_auth(token)
        .header("accept", "text/event-stream")
        .send()
        .await
        .expect("GET /api/events");
    assert!(
        resp.status().is_success(),
        "GET /api/events: HTTP {}",
        resp.status()
    );
    let mut stream = resp.bytes_stream();
    let mut parser = SseParser::new();
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    let mut connection: Option<String> = None;
    let mut queue: Vec<ConversationId> = sessions.iter().rev().copied().collect();
    let mut seq = 0u64;
    let mut views = 0usize;
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(60);
    let mut quiet_until: Option<tokio::time::Instant> = None;
    loop {
        let stop_at = quiet_until.map_or(deadline, |q| q.min(deadline));
        let chunk = match tokio::time::timeout_at(stop_at, stream.next()).await {
            Ok(Some(Ok(bytes))) => bytes,
            Ok(Some(Err(e))) => {
                live.errors.push(format!("SSE stream error: {e}"));
                break;
            }
            Ok(None) | Err(_) => break,
        };
        for frame in parser.push_bytes(&chunk) {
            *seen.entry(frame.event.clone()).or_default() += 1;
            if SSE_NO_PAYLOAD.contains(&frame.event.as_str()) {
                continue;
            }
            let source = format!("sse:{}", frame.event);
            match decode_sse(&frame.event, &frame.data) {
                None => {
                    live.unknown.insert((source, "(event)".into()));
                }
                Some(Err(e)) => live
                    .errors
                    .push(format!("{source}: the payload does not decode: {e}")),
                Some(Ok(typed)) => {
                    if pp_protocol::parse_sse_event(&frame.event, &frame.data).is_none() {
                        live.errors.push(format!(
                            "{source}: decodes here but pp_protocol::parse_sse_event drops it: the test table and sse.rs disagree"
                        ));
                    }
                    let raw: Value = serde_json::from_str(&frame.data).unwrap_or(Value::Null);
                    let mut found = BTreeSet::new();
                    unknown_fields(&raw, &typed, "", &mut found);
                    for f in found {
                        live.unknown.insert((source.clone(), f));
                    }
                }
            }
            if frame.event == "hello"
                && connection.is_none()
                && let Some(ServerEvent::Hello(h)) =
                    pp_protocol::parse_sse_event("hello", &frame.data)
            {
                connection = Some(h.connection.clone());
                next_view(client, &connection, &mut queue, &mut seq, live).await;
            }
            if frame.event == "view" {
                views += 1;
                // Each session in turn: its view brings the fields that only some sessions have.
                if !next_view(client, &connection, &mut queue, &mut seq, live).await {
                    quiet_until.get_or_insert(
                        tokio::time::Instant::now() + std::time::Duration::from_secs(3),
                    );
                }
            }
        }
    }
    println!("SSE events seen: {seen:?}");
    for must in ["hello", "sessions", "view"] {
        if !seen.contains_key(must) {
            live.errors.push(format!("SSE: no `{must}` event in 60 s"));
        }
    }
    if views == 0 {
        live.notes.push("SSE: no view after the switch".into());
    }
    live.cover("GET /api/events", "decoded");
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a seeded throwaway server: run scripts/contract/live.sh"]
async fn live_server_responses_decode() {
    let (client, token) = live_client();
    let mut live = Live::default();
    let c = &client;

    // Context from the seed: the main session and things inside it.
    let sessions = client.sessions().await.expect("GET /api/sessions");
    let main = sessions
        .iter()
        .find(|s| {
            s.title
                .as_deref()
                .is_some_and(|t| t.contains("Polish Audit"))
        })
        .or_else(|| sessions.first())
        .map(|s| s.id)
        .expect("the seed has sessions");
    let history: Value = client
        .get_json(&format!("/api/c/{main}/history"))
        .await
        .expect("raw history");
    let entries: Vec<Value> = match &history {
        Value::Array(a) => a.clone(),
        other => other
            .get("entries")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default(),
    };
    let last_entry = entries
        .iter()
        .filter_map(|e| e.get("id").and_then(Value::as_u64))
        .max();
    let image_entry = entries.iter().find_map(|e| {
        let id = e.get("id")?.as_u64()?;
        // `images` is a count in the history (the bytes come from `/image/:entry/:index`).
        let has = match e.get("images") {
            Some(Value::Number(n)) => n.as_u64().is_some_and(|n| n > 0),
            Some(Value::Array(a)) => !a.is_empty(),
            _ => false,
        };
        has.then_some(id)
    });

    live.json(
        c,
        "GET /api/pocket/info",
        "/api/pocket/info",
        client.probe_info().await,
    )
    .await;
    live.json(c, "GET /api/me", "/api/me", client.me().await)
        .await;
    live.json(
        c,
        "GET /api/sessions",
        "/api/sessions",
        Ok::<_, ProtocolError>(sessions.clone()),
    )
    .await;
    live.json(
        c,
        "GET /api/artifacts",
        "/api/artifacts",
        client.get_artifacts().await,
    )
    .await;
    live.json(
        c,
        "GET /api/classifier-models",
        "/api/classifier-models",
        client.get_classifier_models().await,
    )
    .await;
    live.json(
        c,
        "GET /api/custom-providers",
        "/api/custom-providers",
        client.get_custom_providers().await,
    )
    .await;
    live.json(
        c,
        "GET /api/providers",
        "/api/providers",
        client.get_providers().await,
    )
    .await;
    live.json(
        c,
        "GET /api/extensions",
        "/api/extensions",
        client.get_extensions().await,
    )
    .await;
    live.json(
        c,
        "GET /api/fs",
        "/api/fs",
        client.browse_fs(None, false).await,
    )
    .await;
    live.json(c, "GET /api/hooks", "/api/hooks", client.get_hooks().await)
        .await;
    live.json(
        c,
        "GET /api/pi-sessions",
        "/api/pi-sessions",
        client.get_pi_sessions(None).await,
    )
    .await;
    live.json(
        c,
        "GET /api/running/board",
        "/api/running/board",
        client.get_running_board().await,
    )
    .await;
    live.json(c, "GET /api/spend", "/api/spend", client.get_spend().await)
        .await;
    live.json(
        c,
        "GET /api/subagents",
        "/api/subagents",
        client.get_subagents_board().await,
    )
    .await;
    live.json(
        c,
        "GET /api/theme",
        "/api/theme",
        client.get_desktop_theme().await,
    )
    .await;
    live.json(c, "GET /api/usage", "/api/usage", client.get_usage().await)
        .await;
    live.json(c, "GET /api/users", "/api/users", client.list_users().await)
        .await;
    live.json(
        c,
        "GET /api/worktree-preview",
        "/api/worktree-preview?cwd=%2Ftmp",
        client.get_worktree_preview(None, Some("/tmp")).await,
    )
    .await;
    live.json(
        c,
        "GET /api/x/session-cleanup/job",
        "/api/x/session-cleanup/job",
        client.cleanup_job().await,
    )
    .await;
    live.json(
        c,
        "GET /api/x/session-tags/tags",
        "/api/x/session-tags/tags",
        client.get_session_tags().await,
    )
    .await;
    live.json(
        c,
        "GET /api/x/updates/status",
        "/api/x/updates/status",
        client.get_updates_status().await,
    )
    .await;
    live.json(
        c,
        "GET /api/x/gallery/index",
        "/api/x/gallery/index",
        client.gallery_index(false).await,
    )
    .await;
    live.json_at(
        c,
        "GET /api/x/gallery/reach",
        "/api/x/gallery/reach",
        "/entries",
        client.gallery_reach().await,
    )
    .await;
    live.skip(
        "GET /api/x/subscription-usage/usage",
        "optional gallery extension; a live probe would request the owner's provider usage",
    );
    live.skip(
        "GET /api/x/gallery/update/*",
        "needs an extension installed from the gallery",
    );

    // Extension settings: the first module that has a settings form.
    let modules = client
        .get_extensions()
        .await
        .map(|r| r.modules)
        .unwrap_or_default();
    let mut settings_done = false;
    for m in &modules {
        let slug = m.file.trim_end_matches(".ts").trim_end_matches(".js");
        if let Ok(schema) = client.get_extension_settings(slug).await {
            let path = format!("/api/extension-settings/{slug}");
            live.json(
                c,
                "GET /api/extension-settings/*",
                &path,
                Ok::<_, ProtocolError>(schema),
            )
            .await;
            settings_done = true;
            break;
        }
    }
    if !settings_done {
        live.skip(
            "GET /api/extension-settings/*",
            "no module of the seed has a settings form",
        );
    }

    // The main session.
    let p = |tail: &str| format!("/api/c/{main}/{tail}");
    live.json(
        c,
        "GET /api/c/*/background",
        &p("background"),
        client.get_background(main).await,
    )
    .await;
    match client
        .get_background(main)
        .await
        .ok()
        .and_then(|b| b.tasks.first().map(|t| t.id.clone()))
    {
        Some(attempt) => {
            let r = client
                .get_background_output(main, &attempt, None, Some(2000))
                .await;
            live.json(
                c,
                "GET /api/c/*/background/*/output",
                &p(&format!("background/{attempt}/output?chars=2000")),
                r,
            )
            .await;
        }
        None => live.skip(
            "GET /api/c/*/background/*/output",
            "no background task in the seed",
        ),
    }
    live.json(
        c,
        "GET /api/c/*/branches",
        &p("branches"),
        client.get_branches(main).await,
    )
    .await;
    live.json(
        c,
        "GET /api/c/*/browser",
        &p("browser"),
        client.get_browser_state(main).await,
    )
    .await;
    live.json_at(
        c,
        "GET /api/c/*/browser/console",
        &p("browser/console"),
        "/entries",
        client.get_browser_console(main).await,
    )
    .await;
    live.json_at(
        c,
        "GET /api/c/*/browser/servers",
        &p("browser/servers"),
        "/servers",
        client.get_browser_servers(main).await,
    )
    .await;
    live.plain(
        "GET /api/c/*/browser/frame",
        client.fetch_browser_frame(main, 0).await,
    );
    let changes = client.get_changes(main).await;
    let changed = changes
        .as_ref()
        .ok()
        .and_then(|ch| ch.files.first().map(|f| f.path.clone()));
    live.json(c, "GET /api/c/*/changes", &p("changes"), changes)
        .await;
    match &changed {
        Some(path) => live.plain(
            "GET /api/c/*/changes/diff",
            client.get_diff(main, path).await,
        ),
        None => live.skip("GET /api/c/*/changes/diff", "no changed file in the seed"),
    }
    match last_entry {
        Some(id) => {
            live.json(
                c,
                "GET /api/c/*/context",
                &p(&format!("context?before={id}&rows=5")),
                client.load_context(main, id, 5).await,
            )
            .await;
            live.json(
                c,
                "GET /api/c/*/entry/*",
                &p(&format!("entry/{id}")),
                client.load_full_entry(main, id).await,
            )
            .await;
        }
        None => {
            live.skip("GET /api/c/*/context", "the main session has no entries");
            live.skip("GET /api/c/*/entry/*", "the main session has no entries");
        }
    }
    live.skip(
        "GET /api/c/*/download",
        "needs a design export file (POST export first)",
    );
    live.plain("GET /api/c/*/export", client.export_markdown(main).await);
    let files = client.list_files(main).await;
    let first_file = files.as_ref().ok().and_then(|f| f.files.first().cloned());
    live.json(c, "GET /api/c/*/files", &p("files"), files).await;
    match &first_file {
        Some(path) => {
            live.plain(
                "GET /api/c/*/file",
                client.fetch_session_file_bytes(main, path).await,
            );
            let enc: String = path
                .bytes()
                .map(|b| {
                    if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
                        (b as char).to_string()
                    } else {
                        format!("%{b:02X}")
                    }
                })
                .collect();
            live.json(
                c,
                "GET /api/c/*/view",
                &p(&format!("view?path={enc}")),
                client.view_file(main, path).await,
            )
            .await;
        }
        None => {
            live.skip("GET /api/c/*/file", "no file in the main session folder");
            live.skip("GET /api/c/*/view", "no file in the main session folder");
        }
    }
    live.json(
        c,
        "GET /api/c/*/history",
        &p("history"),
        client.load_history(main, None, None, None).await,
    )
    .await;
    match image_entry {
        Some(id) => live.plain(
            "GET /api/c/*/image/*/*",
            client.fetch_entry_image(main, id, 0).await,
        ),
        None => live.skip(
            "GET /api/c/*/image/*/*",
            "no image entry in the first history page",
        ),
    }
    live.json(
        c,
        "GET /api/c/*/memory",
        &p("memory"),
        client.get_memory(main, false).await,
    )
    .await;
    live.json(
        c,
        "GET /api/c/*/prompts",
        &p("prompts"),
        client.get_prompts(main).await,
    )
    .await;
    live.json(
        c,
        "GET /api/c/*/shares",
        &p("shares"),
        client.get_shares(main).await,
    )
    .await;
    live.json(
        c,
        "GET /api/c/*/worktree-preview",
        &p("worktree-preview"),
        client.get_worktree_preview(Some(main), None).await,
    )
    .await;

    // Extensions of the main session.
    let agy = client.get_agy_runs(main).await;
    let run = agy
        .as_ref()
        .ok()
        .and_then(|r| r.runs.first().map(|x| x.id.clone()));
    live.json(
        c,
        "GET /api/x/antigravity/runs/*",
        &format!("/api/x/antigravity/runs/{main}"),
        agy,
    )
    .await;
    match run {
        Some(run) => {
            live.json(
                c,
                "GET /api/x/antigravity/runs/*/*/steps",
                &format!("/api/x/antigravity/runs/{main}/{run}/steps?since=0&gen=&tail=50"),
                client.get_agy_steps(main, &run, 0, "", 50).await,
            )
            .await;
            live.plain(
                "GET /api/x/antigravity/runs/*/*/diff",
                client.get_agy_diff(main, &run, "").await,
            );
        }
        None => {
            live.skip(
                "GET /api/x/antigravity/runs/*/*/steps",
                "no Antigravity run in the seed",
            );
            live.skip(
                "GET /api/x/antigravity/runs/*/*/diff",
                "no Antigravity run in the seed",
            );
        }
    }
    live.json(
        c,
        "GET /api/x/ask-someone/questions/*",
        &format!("/api/x/ask-someone/questions/{main}"),
        client.get_ask_someone_questions(main).await,
    )
    .await;
    live.json(
        c,
        "GET /api/x/design/c/*/system",
        &format!("/api/x/design/c/{main}/system"),
        client.get_design_system(main).await,
    )
    .await;
    let mut design = None;
    for s in &sessions {
        if let Ok(list) = client.get_design_artifacts(s.id).await
            && let Some(first) = list.first()
        {
            design = Some((s.id, first.id.clone()));
            break;
        }
    }
    let design_conv = design.as_ref().map_or(main, |d| d.0);
    live.json_at(
        c,
        "GET /api/x/design/c/*/artifacts",
        &format!("/api/x/design/c/{design_conv}/artifacts"),
        "/artifacts",
        client.get_design_artifacts(design_conv).await,
    )
    .await;
    match &design {
        Some((conv, art)) => {
            live.json(
                c,
                "GET /api/x/design/c/*/designs/*",
                &format!("/api/x/design/c/{conv}/designs/{art}"),
                client.get_design_detail(*conv, art).await,
            )
            .await;
        }
        None => live.skip(
            "GET /api/x/design/c/*/designs/*",
            "no design artifact in the seed",
        ),
    }

    // A transcript artifact's content (`/a/…`).
    let artifacts = client.get_artifacts().await.unwrap_or_default();
    match artifacts.first() {
        Some(a) => live.plain(
            "GET /a/*/*/*",
            client
                .get_artifact_content(a.session, &a.id, &a.current.to_string())
                .await,
        ),
        None => live.skip("GET /a/*/*/*", "no artifact in the seed"),
    }

    let mut order = vec![main];
    order.extend(sessions.iter().map(|s| s.id).filter(|id| *id != main));
    live_sse(&client, &token, &order, &mut live).await;

    // Every desktop GET route has a probe, and every probe is a desktop GET route.
    let desktop: BTreeSet<String> = scan_workspace()
        .into_iter()
        .filter(|d| d.method == "GET")
        .map(|d| d.key())
        .collect();
    for key in &desktop {
        if !live.covered.contains_key(key) {
            live.errors.push(format!(
                "{key}: the desktop calls it, but the live test has no probe for it: add one"
            ));
        }
    }
    for key in live.covered.keys() {
        if !desktop.contains(key) {
            live.errors.push(format!("{key}: the live test probes it, but the desktop no longer calls it: remove the probe"));
        }
    }

    // Unknown fields against the triage list.
    let listed: BTreeMap<String, Triage> = load_unknown_fields()
        .into_iter()
        .map(|t| (t.key.clone(), t))
        .collect();
    let mut untriaged = Vec::new();
    let mut found_keys = BTreeSet::new();
    for (source, field) in &live.unknown {
        let key = format!("{source} {field}");
        found_keys.insert(key.clone());
        if !listed.contains_key(&key) {
            untriaged.push(key);
        }
    }
    for (key, t) in &listed {
        if !found_keys.contains(key) {
            live.notes.push(format!(
                "unknown-fields.txt:{}: `{key}` did not show up in this run (seed data dependent)",
                t.line
            ));
        }
    }

    println!("\nLive contract against {}:", client.base_url());
    for (key, outcome) in &live.covered {
        println!("  {outcome:<9} {key}");
    }
    for note in &live.notes {
        println!("note: {note}");
    }
    if !untriaged.is_empty() {
        println!(
            "\nUntriaged fields (add to tests/fixtures/unknown-fields.txt with an ISSUES id or n/a):"
        );
        for key in &untriaged {
            println!("{key}");
        }
    }
    let mut problems = live.errors.clone();
    problems.extend(untriaged.iter().map(|k| format!("untriaged field: {k}")));
    assert!(
        problems.is_empty(),
        "{} live contract problem(s):\n  {}",
        problems.len(),
        problems.join("\n  ")
    );
}
