//! Contract test between the desktop's HTTP calls and the Pi Pocket server (X-03).
//!
//! Offline part (every `cargo test`):
//! - Every `/api/…` route that the desktop calls (string literals in `crates/*/src/**/*.rs`, so
//!   `client.rs` and a split `client/**` both count) must exist on the server. The server routes
//!   come from `tests/fixtures/server-routes-<version>.json`, which
//!   `scripts/contract/extract-routes.mjs` writes from the pinned web checkout.
//!   Known gaps: `tests/fixtures/desktop-route-gaps.txt`.
//! - Every server route that the desktop does not call must be triaged in
//!   `tests/fixtures/unused-server-routes.txt` with an ISSUES id or `n/a: <reason>`. A new server
//!   route that nobody has triaged fails the test.
//!
//! Live part (`--ignored`, needs a seeded throwaway server, see `scripts/contract/live.sh`):
//! every desktop GET route and the SSE stream are decoded into the `pp-protocol` types. A decode
//! error fails; fields that the desktop types drop are compared with
//! `tests/fixtures/unknown-fields.txt`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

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
