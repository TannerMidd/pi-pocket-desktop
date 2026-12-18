//! One Markdown builder for every place that draws server Markdown (WP-15a, packages B0-07 and
//! B1-15b).
//!
//! Every screen starts with [`reply_md`] (a session's transcript, release notes, artifacts) or
//! [`plain_md`] (where no state is at hand). Both give a [`PocketMd`], which takes the same
//! `key`, `streaming`, … calls as [`Markdown`] and ends with `.build(k)`:
//!
//! ```ignore
//! let view = reply_md(md, s, Some(conv_id), k).key(format!("{pane_key}-md-{id}")).build(k);
//! ```
//!
//! [`pocket_markdown`] is the layer below: a [`Markdown`] with the app's defaults for an
//! [`MdCtx`].
//!
//! What it adds to `Markdown::new` (web reference in brackets):
//! - Links open on a click (P-104). `http(s)` with a host and `mailto` go to the browser
//!   (`tx.open_url`). A file path, `/s/<id>` and `e#N` (or `#pocket-entry-N`) go to the callbacks
//!   of [`MdCtx`]. A link that has no handler draws as plain text, so nothing offers an action that
//!   fails [`web/ui.js` `linkedPath`, `openFile`]. Inline code that names a file opens it too
//!   [`web/ui.js` `looksLikePath`].
//! - A Mermaid diagram is as wide as the Markdown column (P-105). Rune turns a `flowchart LR`
//!   top-down when it is wider than its room; with Rune's fixed 680 pt room that happened in a
//!   column that had space for it. [`PocketMd`] reads the width of its own keyed element.
//! - Code blocks get a bar with the language (or `text`) and a Copy button (P-102, L-030)
//!   [`web/ui.js` `codeBlock`].
//! - Long code lines and wide tables scroll sideways (`scroll_wide(true)`). Reason: the web app
//!   does the same (`.md pre` and `.md table` have `overflow-x: auto` in `web/style.css`).
//!   Wrapped code loses its indentation (L-030), and in a narrow column Rune narrows each table
//!   column to 120 pt and then clips it (INBOX). Prose still breaks long words (`wrap_anywhere`).
//! - Math (P-106) only when [`MdCtx::math`] is on, as the web app draws it only with the
//!   `diagrams` extension (`src/server/extensions/diagrams/index.js:345-355`). Rune's `Dialect`
//!   has no switch for math: the parser always finds `$…$`. Off, this builder sets per-document
//!   renderers that return `None`, so inline math stays its source text and a `math`/`latex`
//!   fence stays a code block.
//! - `[src: e#N, e#M (clipped)]` citations become `e#N` links (P-107) when
//!   [`MdCtx::citations`] is on [`web/transcript-entries.js` `linkCompactionCitations`].

use std::hash::{Hash, Hasher};
use std::rc::Rc;

use pp_protocol::types::ConversationId;
use rune::{Color, Cursor, El, LiveRegion, TextStyle, Tx, col, el, row, text};
use rune_kit::markdown::CodeFrame;
use rune_kit::{Kit, Markdown, MarkdownStyle};

use crate::app_state::{DesktopState, has_extension_named};
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;

/// Destination prefix for inline code that names a file (see [`resolve_link`]).
const FILE_SCHEME: &str = "pocket-file:";

/// Text longer than this is not a path (`looksLikePath`).
const PATH_LIMIT: usize = 300;

/// The diagram width follows the column in steps of this many points, rounded down, so a window
/// resize re-runs a view with a diagram only once per step.
const DIAGRAM_WIDTH_STEP: f32 = 8.0;

/// The longest link the browser gets (Rune's own limit for `Tx::open_url`).
const URL_LIMIT: usize = 8192;

/// Opens a file of the session in the viewer: `(state, path, line, tx)`.
pub type OpenFileFn = Rc<dyn Fn(&mut DesktopState, &str, Option<u32>, &mut Tx)>;
/// Opens a session by its id: `(state, id, tx)`.
pub type OpenSessionFn = Rc<dyn Fn(&mut DesktopState, &str, &mut Tx)>;
/// Scrolls the transcript to an entry: `(state, entry id, tx)`.
pub type JumpEntryFn = Rc<dyn Fn(&mut DesktopState, u64, &mut Tx)>;

/// The look of the code bar, taken from the kit once.
#[derive(Clone, Copy, Debug, PartialEq)]
struct CodeLook {
    fill: Color,
    border: Color,
    hover: Color,
    label: Color,
    muted: Color,
    link: Color,
    label_font: TextStyle,
    button_font: TextStyle,
    radius: f32,
    button_radius: f32,
}

impl Hash for CodeLook {
    fn hash<H: Hasher>(&self, h: &mut H) {
        (
            self.fill,
            self.border,
            self.hover,
            self.label,
            self.muted,
            self.link,
        )
            .hash(h);
        for f in [self.label_font, self.button_font] {
            (
                f.size.to_bits(),
                f.weight.to_bits(),
                f.line_height.to_bits(),
            )
                .hash(h);
        }
        (self.radius.to_bits(), self.button_radius.to_bits()).hash(h);
    }
}

/// Where a Markdown view is, and what its links can open.
#[derive(Clone)]
pub struct MdCtx {
    on_open_file: Option<OpenFileFn>,
    on_open_session: Option<OpenSessionFn>,
    on_jump_entry: Option<JumpEntryFn>,
    /// Draw `$…$`, `$$…$$` and `math`/`latex` fences as math.
    pub math_inline: bool,
    /// Turn `[src: e#N]` citations into links (compaction summaries).
    pub citations: bool,
    /// The folder of the Markdown file shown, for relative links (`Markdown` `base` on the web).
    pub base: Option<String>,
    /// Everything the callbacks capture that can change (a session id, say). Settled blocks
    /// stay memoised until it changes.
    pub handler_key: u64,
    /// The kit style with the diagram width set ([`Self::diagram_max_width`]); `None` keeps the
    /// kit default.
    style: Option<Rc<MarkdownStyle>>,
    look: CodeLook,
}

impl MdCtx {
    pub fn new(k: &Kit) -> MdCtx {
        let t = k.ext::<PocketTokens>().into_owned();
        MdCtx {
            on_open_file: None,
            on_open_session: None,
            on_jump_entry: None,
            math_inline: false,
            citations: false,
            base: None,
            handler_key: 0,
            style: None,
            look: CodeLook {
                fill: k.c.layer_01,
                border: k.c.border_muted,
                hover: k.c.hover,
                label: t.body,
                muted: t.muted,
                link: t.link,
                label_font: TextStyle {
                    size: 12.0,
                    weight: 600.0,
                    line_height: 16.0,
                    ..k.ty.mono
                },
                button_font: TextStyle {
                    size: 12.0,
                    line_height: 16.0,
                    ..k.ty.small_medium
                },
                radius: t.r_card,
                button_radius: t.r_control,
            },
        }
    }

    pub fn on_open_file(
        mut self,
        f: impl Fn(&mut DesktopState, &str, Option<u32>, &mut Tx) + 'static,
    ) -> Self {
        self.on_open_file = Some(Rc::new(f));
        self
    }

    pub fn on_open_session(
        mut self,
        f: impl Fn(&mut DesktopState, &str, &mut Tx) + 'static,
    ) -> Self {
        self.on_open_session = Some(Rc::new(f));
        self
    }

    pub fn on_jump_entry(mut self, f: impl Fn(&mut DesktopState, u64, &mut Tx) + 'static) -> Self {
        self.on_jump_entry = Some(Rc::new(f));
        self
    }

    /// Math on or off (the web app draws math only with the `diagrams` extension on).
    pub fn math(mut self, on: bool) -> Self {
        self.math_inline = on;
        self
    }

    pub fn citations(mut self, on: bool) -> Self {
        self.citations = on;
        self
    }

    /// For a Markdown file in the viewer (`fromBase` on the web). No screen draws one yet.
    #[allow(dead_code)]
    pub fn base(mut self, folder: impl Into<String>) -> Self {
        self.base = Some(folder.into());
        self
    }

    pub fn handler_key(mut self, key: impl Hash) -> Self {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        key.hash(&mut h);
        self.handler_key = h.finish();
        self
    }

    /// The widest a Mermaid diagram draws, in points: the real width of the Markdown column
    /// (P-105). Not a larger maximum: the diagram card would be wider than the column.
    pub fn diagram_max_width(mut self, k: &Kit, points: f32) -> Self {
        self.style = Some(Rc::new(
            MarkdownStyle::from_kit(k).diagram_max_width(points),
        ));
        self
    }

    /// Whether a click on `target` does something here.
    fn handles(&self, target: &LinkTarget) -> bool {
        match target {
            LinkTarget::Web(_) => true,
            LinkTarget::File { .. } => self.on_open_file.is_some(),
            LinkTarget::Session(_) => self.on_open_session.is_some(),
            LinkTarget::Entry(_) => self.on_jump_entry.is_some(),
            LinkTarget::None => false,
        }
    }
}

/// What a link in Markdown opens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkTarget {
    /// A web page or a mail address, for the system browser.
    Web(String),
    /// A file (or folder) of the session, at a line.
    File { path: String, line: Option<u32> },
    /// A session, by its id (`/s/<id>`).
    Session(String),
    /// An entry of this transcript (`e#N`, `#pocket-entry-N`).
    Entry(u64),
    /// Nothing the app opens: the link draws as text.
    None,
}

/// What `url` opens. `base` is the folder of the Markdown file shown, for relative paths.
pub fn resolve_link(url: &str, base: Option<&str>) -> LinkTarget {
    let url = url.trim();
    if url.is_empty() {
        return LinkTarget::None;
    }
    if let Some(path) = url.strip_prefix(FILE_SCHEME) {
        return file_target(path);
    }
    let lower = url.to_ascii_lowercase();
    if lower.starts_with("http:") || lower.starts_with("https:") || lower.starts_with("mailto:") {
        return web_link(url).map_or(LinkTarget::None, LinkTarget::Web);
    }
    if lower.starts_with("www.") {
        return web_link(&format!("https://{url}")).map_or(LinkTarget::None, LinkTarget::Web);
    }
    if let Some(id) = url
        .strip_prefix("#pocket-entry-")
        .or_else(|| url.strip_prefix("e#"))
        .and_then(entry_id)
    {
        return LinkTarget::Entry(id);
    }
    // Split in two: the contract test reads a whole `/s/…` literal as a server API call.
    if let Some(rest) = url.strip_prefix('/').and_then(|p| p.strip_prefix("s/")) {
        let id = rest.split(['/', '?', '#']).next().unwrap_or("");
        if !id.is_empty() {
            return LinkTarget::Session(id.to_owned());
        }
        return LinkTarget::None;
    }
    match linked_path(url) {
        Some(path) => file_target(&from_base(&path, base)),
        None => LinkTarget::None,
    }
}

/// `url` when the system browser may open it: `http(s)` with a valid host, or `mailto` with an
/// address. A space, a control character, a bad `%` escape or a host that is not a name or an
/// IP address gives `None`. `Tx::open_url` checks it again.
fn web_link(url: &str) -> Option<String> {
    if url.len() > URL_LIMIT
        || url.chars().any(|c| {
            c.is_whitespace()
                || c.is_control()
                || matches!(c, '\\' | '"' | '<' | '>' | '`' | '^' | '{' | '|' | '}')
        })
        || bad_escape(url)
    {
        return None;
    }
    let (scheme, rest) = url.split_once(':')?;
    let ok = match scheme.to_ascii_lowercase().as_str() {
        "http" | "https" => {
            let after = rest.strip_prefix("//")?;
            let end = after.find(['/', '?', '#']).unwrap_or(after.len());
            valid_authority(&after[..end])
        }
        "mailto" => {
            let to = rest.split(['?', '#']).next().unwrap_or("");
            !to.is_empty() && !rest.starts_with('/') && to.contains('@')
        }
        _ => false,
    };
    ok.then(|| url.to_owned())
}

/// A `%` not followed by two hex digits, or `%00`.
fn bad_escape(url: &str) -> bool {
    url.match_indices('%').any(|(i, _)| {
        url.get(i + 1..i + 3)
            .is_none_or(|h| h == "00" || !h.bytes().all(|b| b.is_ascii_hexdigit()))
    })
}

/// `user@host:port` of a web link: a host name (letters, digits, `-`, `.`) or a bracketed IPv6
/// address, and an optional numeric port.
fn valid_authority(authority: &str) -> bool {
    let host_port = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let (host, port) = if let Some(v6) = host_port.strip_prefix('[') {
        let Some((addr, tail)) = v6.split_once(']') else {
            return false;
        };
        if addr.is_empty()
            || !addr
                .chars()
                .all(|c| c.is_ascii_hexdigit() || matches!(c, ':' | '.'))
        {
            return false;
        }
        (addr, tail.strip_prefix(':'))
    } else {
        match host_port.rsplit_once(':') {
            Some((h, p)) => (h, Some(p)),
            None => (host_port, None),
        }
    };
    let host_ok = host_port.starts_with('[')
        || host.split('.').all(|label| {
            !label.is_empty()
                && !label.starts_with('-')
                && label
                    .chars()
                    .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_'))
        });
    let port_ok =
        port.is_none_or(|p| !p.is_empty() && p.len() <= 5 && p.bytes().all(|b| b.is_ascii_digit()));
    host_ok && port_ok
}

fn entry_id(s: &str) -> Option<u64> {
    (!s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
        .then(|| s.parse().ok())
        .flatten()
        .filter(|&n| n > 0)
}

/// `path:42` (or `path:42-50`) as the path and its first line (`openFile`).
fn file_target(path: &str) -> LinkTarget {
    let (core, line) = split_line(path);
    LinkTarget::File {
        path: core.to_owned(),
        line,
    }
}

/// Splits a trailing `:N` or `:N-M` off `s`.
fn split_line(s: &str) -> (&str, Option<u32>) {
    let b = s.as_bytes();
    let digits_before = |end: usize| {
        b[..end]
            .iter()
            .rev()
            .take_while(|c| c.is_ascii_digit())
            .count()
    };
    let last = digits_before(b.len());
    if last == 0 {
        return (s, None);
    }
    let at = b.len() - last;
    if at > 0 && b[at - 1] == b'-' {
        let n = digits_before(at - 1);
        let start = at - 1 - n;
        if n > 0 && start > 0 && b[start - 1] == b':' {
            return (&s[..start - 1], s[start..at - 1].parse().ok());
        }
    }
    if at > 0 && b[at - 1] == b':' {
        return (&s[..at - 1], s[at..].parse().ok());
    }
    (s, None)
}

/// A local file link, with the path rules of inline code. App routes and URL schemes are not files
/// (`linkedPath` in `web/ui.js`).
pub fn linked_path(href: &str) -> Option<String> {
    let path = percent_decode(href)?;
    let (without_line, _) = split_line(&path);
    if has_scheme(without_line) || without_line.starts_with("//") || is_app_route(&path) {
        return None;
    }
    looks_like_path(&path, true).then_some(path)
}

fn has_scheme(s: &str) -> bool {
    let Some(colon) = s.find(':') else {
        return false;
    };
    let head = &s[..colon];
    let mut chars = head.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-'))
}

fn is_app_route(path: &str) -> bool {
    ["/api", "/a", "/s", "/login", "/join", "/share"]
        .iter()
        .any(|route| {
            path.strip_prefix(route)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with(['/', '?', '#']))
        })
}

/// `decodeURIComponent`: `None` for a bad escape or bytes that are not UTF-8.
fn percent_decode(s: &str) -> Option<String> {
    if !s.contains('%') {
        return Some(s.to_owned());
    }
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let hex = s.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// A linked path relative to the Markdown file it is in (`fromBase` in `web/ui.js`).
fn from_base(path: &str, base: Option<&str>) -> String {
    let Some(base) = base else {
        return path.to_owned();
    };
    if path.starts_with(['~', '/']) {
        return path.to_owned();
    }
    let mut parts: Vec<&str> = base.trim_end_matches('/').split('/').collect();
    for part in path.split('/') {
        match part {
            ".." => {
                if parts.len() > 1 {
                    parts.pop();
                }
            }
            "." => {}
            p => parts.push(p),
        }
    }
    parts.join("/")
}

/// File types common enough that `name.ext` alone is surely a file (`FILE_TYPES` in `web/ui.js`).
const FILE_TYPES: &[&str] = &[
    "ts", "tsx", "js", "jsx", "mjs", "cjs", "json", "jsonc", "md", "mdx", "txt", "css", "scss",
    "html", "htm", "py", "rs", "go", "java", "kt", "rb", "php", "cs", "c", "h", "cc", "cpp", "hpp",
    "swift", "sh", "bash", "zsh", "fish", "yml", "yaml", "toml", "ini", "cfg", "conf", "env",
    "lock", "sql", "xml", "svg", "png", "jpg", "jpeg", "gif", "webp", "pdf", "vue", "svelte",
    "astro", "lua", "zig", "dart", "ex", "exs", "erl", "hs", "ml", "nix", "gradle", "csv", "log",
    "diff", "patch",
];

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// A char of a path name: `[\w@.+-]`, and with spaces allowed also `&(),`.
fn is_name_char(c: char, spaced: bool) -> bool {
    is_word(c)
        || matches!(c, '@' | '.' | '+' | '-')
        || (spaced && matches!(c, '&' | '(' | ')' | ','))
}

/// One path name: no space at its start or end, and never two in a row (when `spaced`).
fn is_name(s: &str, spaced: bool) -> bool {
    if s.is_empty() {
        return false;
    }
    if !spaced {
        return s.chars().all(|c| is_name_char(c, false));
    }
    s.split(' ')
        .all(|w| !w.is_empty() && w.chars().all(|c| is_name_char(c, true)))
}

/// Ends with `.ext` (1 to 10 ASCII letters or digits): the extension.
fn ext_of(s: &str) -> Option<&str> {
    let dot = s.rfind('.')?;
    let ext = &s[dot + 1..];
    (1..=10)
        .contains(&ext.len())
        .then_some(ext)
        .filter(|e| e.bytes().all(|b| b.is_ascii_alphanumeric()))
}

/// Whether text (inline code, or a link's destination when `linked`) names a file or folder:
/// `src/app.ts`, `./run.sh`, `~/notes.md`, `app.ts:42`, `package.json`, `reports/2026/`.
/// A port of `looksLikePath` in `web/ui.js`.
pub fn looks_like_path(text: &str, linked: bool) -> bool {
    if text.chars().count() > PATH_LIMIT || text.is_empty() {
        return false;
    }
    let spaced = text.contains(' ');
    if spaced && !linked && !spaced_command_ok(text) {
        return false;
    }

    // Anchored at home, the top, or here: `~/.bashrc`, `/etc/hosts`, `./run`.
    let core = text.strip_suffix('/').unwrap_or_else(|| split_line(text).0);
    let rest = ["~/", "../", "./", "/"]
        .iter()
        .find_map(|p| core.strip_prefix(p));
    if let Some(rest) = rest
        && text != "/"
        && rest.split('/').all(|n| is_name(n, spaced))
        && (!spaced
            || !text.starts_with('/')
            || text.strip_suffix('/').unwrap_or(text).split('/').count() > 2)
    {
        return true;
    }

    if matches!(
        text,
        "Makefile" | "Dockerfile" | "LICENSE" | ".gitignore" | ".env"
    ) || text
        .strip_prefix(".env.")
        .is_some_and(|e| !e.is_empty() && e.chars().all(is_word))
    {
        return true;
    }

    // A folder by its ending `/`, with a folder before it: `reports/Q2 review/plan/`.
    if let Some(folders) = text.strip_suffix('/')
        && folders.contains('/')
        && folders.split('/').all(|n| is_name(n, spaced))
    {
        return true;
    }

    // `dir/dir/name.ext` (with an optional `:line`).
    let core = split_line(text).0;
    let (dirs, file) = match core.rfind('/') {
        Some(i) => (&core[..=i], &core[i + 1..]),
        None => ("", core),
    };
    if !dirs.is_empty()
        && !dirs[..dirs.len() - 1]
            .split('/')
            .all(|n| is_name(n, spaced))
    {
        return false;
    }
    let Some(ext) = ext_of(file) else {
        return false;
    };
    let stem = &file[..file.len() - ext.len() - 1];
    let mut chars = stem.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if first == '.' || first == ' ' || !is_name_char(first, spaced) {
        return false;
    }
    let mut prev_space = false;
    for c in chars {
        if c == ' ' {
            if !spaced || prev_space {
                return false;
            }
            prev_space = true;
        } else if is_name_char(c, spaced) {
            prev_space = false;
        } else {
            return false;
        }
    }
    !dirs.is_empty() || (!spaced && FILE_TYPES.contains(&ext.to_ascii_lowercase().as_str()))
}

/// The extra rules for inline code with a space: a command with words after it stays code.
fn spaced_command_ok(text: &str) -> bool {
    let anchored = text.starts_with("~/") || text.starts_with("./") || text.starts_with("../");
    let first = if anchored {
        ""
    } else {
        text.strip_prefix('/')
            .unwrap_or(text)
            .split('/')
            .next()
            .unwrap_or("")
    };
    if first.contains(' ') {
        return false;
    }
    // A flag: `-x` or `--x` at the start or after a space.
    let b = text.as_bytes();
    let word_at = |i: usize| b.get(i).is_some_and(|&c| is_word(c as char));
    for i in 0..b.len() {
        if b[i] == b'-'
            && (i == 0 || b[i - 1] == b' ')
            && (word_at(i + 1) || (b.get(i + 1) == Some(&b'-') && word_at(i + 2)))
        {
            return false;
        }
    }
    // A name with an extension ends its path: `./run.sh prod`.
    for (i, _) in text.match_indices('.') {
        let rest = &b[i + 1..];
        if !rest.first().is_some_and(u8::is_ascii_alphabetic) {
            continue;
        }
        let n = rest
            .iter()
            .take_while(|c| c.is_ascii_alphanumeric())
            .count();
        let mut j = n;
        if matches!(rest.get(j), Some(b',' | b';')) {
            j += 1;
        }
        if rest.get(j) == Some(&b' ') {
            return false;
        }
    }
    // It ends with a folder's `/` or a file's extension (and a line).
    text.ends_with('/') || ext_of(text).is_some() || ext_of(split_line(text).0).is_some()
}

/// One source a compaction summary cites.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CitedSource {
    pub id: u64,
    pub clipped: bool,
}

/// `[src: e#42, e#51 (clipped)]` citations as `[e#42](#pocket-entry-42)` links, and the cited
/// entries in order. Code blocks and inline code stay as they are.
/// A port of `linkCompactionCitations` in `web/transcript-entries.js`.
pub fn link_citations(src: &str) -> (String, Vec<CitedSource>) {
    let mut sources: Vec<CitedSource> = Vec::new();
    if !src.contains("[src:") {
        return (src.to_owned(), sources);
    }
    let mut out = String::with_capacity(src.len());
    let mut i = 0;
    while i < src.len() {
        let rest = &src[i..];
        let line_start = i == 0 || src.as_bytes()[i - 1] == b'\n';
        if line_start && let Some(len) = fence_len(rest) {
            out.push_str(&rest[..len]);
            i += len;
            continue;
        }
        if rest.starts_with('`')
            && !rest.starts_with("``")
            && let Some(end) = rest[1..]
                .find(['`', '\n'])
                .filter(|&e| e > 0 && rest[1 + e..].starts_with('`'))
        {
            out.push_str(&rest[..end + 2]);
            i += end + 2;
            continue;
        }
        if rest.starts_with("[src:")
            && let Some((len, items)) = citation(rest)
        {
            let mut links = Vec::new();
            for (id, clipped) in items {
                match sources.iter_mut().find(|s| s.id == id) {
                    Some(s) => s.clipped |= clipped,
                    None => sources.push(CitedSource { id, clipped }),
                }
                let label = if clipped {
                    format!("e#{id} (clipped)")
                } else {
                    format!("e#{id}")
                };
                links.push(format!("[{label}](#pocket-entry-{id})"));
            }
            out.push_str(&links.join(" "));
            i += len;
            continue;
        }
        let c = rest.chars().next().unwrap_or(' ');
        out.push(c);
        i += c.len_utf8();
    }
    (out, sources)
}

/// Length of a fenced code block that starts `s` (its fence at the line start), up to its
/// closing fence line or the end.
fn fence_len(s: &str) -> Option<usize> {
    let ch = s.chars().next().filter(|c| matches!(c, '`' | '~'))?;
    let n = s.chars().take_while(|&c| c == ch).count();
    if n < 3 {
        return None;
    }
    let fence = &s[..n];
    let open_end = s.find('\n')? + 1;
    let mut at = open_end;
    loop {
        let line_end = s[at..].find('\n').map_or(s.len(), |e| at + e);
        let line = &s[at..line_end];
        if at > open_end
            && line
                .strip_prefix(fence)
                .is_some_and(|t| t.chars().all(|c| c == ' ' || c == '\t'))
        {
            return Some(line_end);
        }
        if line_end >= s.len() {
            return Some(s.len());
        }
        at = line_end + 1;
    }
}

/// A `[src: …]` citation at the start of `s`: its length and its `(id, clipped)` items.
fn citation(s: &str) -> Option<(usize, Vec<(u64, bool)>)> {
    let end = s.find(']')?;
    let inner = s["[src:".len()..end].trim_start();
    if inner.ends_with(char::is_whitespace) {
        return None;
    }
    let mut items = Vec::new();
    for raw in inner.split(',') {
        let raw = raw.trim();
        let digits = raw.strip_prefix("e#")?;
        let n = digits.bytes().take_while(u8::is_ascii_digit).count();
        if n == 0 {
            return None;
        }
        let tail = digits[n..].trim_start();
        let clipped = match tail {
            "" => false,
            "(clipped)" => true,
            _ => return None,
        };
        if let Some(id) = digits[..n].parse::<u64>().ok().filter(|&id| id > 0) {
            items.push((id, clipped));
        }
    }
    if items.is_empty() {
        return None;
    }
    Some((end + 1, items))
}

/// Whether `src` can hold math (`$`, `\(`, `\[`) or a math fence.
fn may_have_math(src: &str) -> bool {
    src.contains('$')
        || src.contains("\\(")
        || src.contains("\\[")
        || src.contains("math")
        || src.contains("latex")
}

/// The fence label: the language as written (lower case), or `text`.
fn code_label(language: Option<&str>) -> String {
    language
        .filter(|l| {
            !l.is_empty()
                && l.len() <= 40
                && l.chars()
                    .all(|c| c.is_ascii_alphanumeric() || "+#._-".contains(c))
        })
        .map_or_else(|| "text".to_owned(), str::to_ascii_lowercase)
}

/// A code block with a bar above its code: the language, and Copy.
fn code_frame(look: CodeLook, card: El, c: &CodeFrame<'_>) -> El {
    let source = c.source.to_owned();
    let label = code_label(c.language);
    let copy = row()
        .key("copy")
        .role("button")
        .label(format!("Copy {label} code"))
        .help("Copy the code")
        .h(24.0)
        .min_w(24.0)
        .px(9.0)
        .items_center()
        .radius(look.button_radius)
        .hover_fill(look.hover)
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(move |st: &mut DesktopState, tx: &mut Tx| {
            tx.copy(source.clone());
            tx.announce("Copied", LiveRegion::Polite);
            st.app.push_notice("info", "Copied.");
        })
        .child(text("Copy").font(look.button_font).color(look.muted));
    let head = row()
        .key("head")
        .w_full()
        .h(34.0)
        .pl(14.0)
        .pr(6.0)
        .gap(8.0)
        .items_center()
        .child(
            text(label)
                .font(look.label_font)
                .color(look.label)
                .truncate()
                .fluid(),
        )
        .child(el().grow(1.0))
        .child(copy);
    col()
        .key(format!("code-{}", c.index))
        .w_full()
        .min_w(0.0)
        .radius(look.radius)
        .clip_rounded(look.radius)
        .fill(look.fill)
        .border(1.0, look.border)
        .child(head)
        .child(el().key("rule").w_full().h(1.0).fill(look.border))
        .child(card.border(0.0, Color::TRANSPARENT).radius(0.0))
}

/// Server Markdown with the app's links, code bar, wide-content scrolling and math rule.
/// Add a key and call `.build(k)`.
pub fn pocket_markdown(src: &str, ctx: &MdCtx) -> Markdown {
    let md = if ctx.citations {
        Markdown::new(link_citations(src).0)
    } else {
        Markdown::new(src)
    };
    let look = ctx.look;
    let targets_ctx = ctx.clone();
    let press_ctx = ctx.clone();
    let mut md = md
        .selectable(true)
        .wrap_anywhere(true)
        .scroll_wide(true)
        .windowed(src.len() > 2048)
        .link_targets(move |url| {
            targets_ctx.handles(&resolve_link(url, targets_ctx.base.as_deref()))
        })
        .on_link_tx(move |st: &mut DesktopState, url: &str, tx: &mut Tx| {
            open_link(&press_ctx, st, url, tx);
        })
        .on_link_key((
            ctx.handler_key,
            ctx.base.as_deref(),
            ctx.on_open_file.is_some(),
            ctx.on_open_session.is_some(),
            ctx.on_jump_entry.is_some(),
        ))
        .link_help(link_help)
        .link_help_key(0u8)
        .code_frame(move |card, c| code_frame(look, card, c))
        .code_frame_key(look);
    if ctx.on_open_file.is_some() {
        md = md.code_link(look.link, |code| {
            looks_like_path(code, false).then(|| format!("{FILE_SCHEME}{code}"))
        });
    }
    if !ctx.math_inline && may_have_math(src) {
        md = md
            .inline_math_renderer(|_, _| None)
            .math_renderer(|_, _| None);
    }
    if let Some(style) = &ctx.style {
        md = md.style(MarkdownStyle::clone(style));
    }
    md
}

/// Whether the web app's `diagrams` extension is on: it draws math (P-106).
pub fn diagrams_on(s: &DesktopState) -> bool {
    s.app.server_meta.ui.iter().any(|m| m.module == "diagrams")
        || has_extension_named(&s.app.server_meta.extensions, "diagrams")
}

/// The [`MdCtx`] of server Markdown. With `conv`, the text is from that session's transcript:
/// a file link opens in its Files viewer, `e#N` and `[src: e#N]` scroll to the entry. Without
/// it (release notes, artifacts, Pip), file and entry links draw as text. Both open `/s/<id>`
/// and web links, and draw math when the `diagrams` extension is on.
pub fn md_ctx(s: &DesktopState, conv: Option<ConversationId>, k: &Kit) -> MdCtx {
    let ctx = MdCtx::new(k)
        .math(diagrams_on(s))
        .handler_key(conv)
        .on_open_session(|st, id, _| open_session_link(st, id));
    let Some(conv) = conv else {
        return ctx;
    };
    ctx.citations(true)
        .on_open_file(move |st, path, line, _| st.open_file_in_viewer(conv, path, line))
        .on_jump_entry(move |st, id, _| {
            if st.app.active_session != Some(conv) {
                st.select_session(conv);
            }
            st.scroll_to_entry_id = Some(id);
        })
}

/// Opens the session that a `/s/<id>` link names, when this server has it.
fn open_session_link(st: &mut DesktopState, id: &str) {
    match id.parse::<ConversationId>() {
        Ok(id) if st.app.session_by_id(id).is_some() => st.select_session(id),
        _ => st
            .app
            .push_notice("error", format!("Session {id} is not on this server.")),
    }
}

/// Server Markdown with every link, the code bar, math and the column-wide diagrams (see
/// [`md_ctx`]). Use it for each Markdown a screen draws.
pub fn reply_md<'a>(
    src: &'a str,
    s: &DesktopState,
    conv: Option<ConversationId>,
    k: &Kit,
) -> PocketMd<'a> {
    PocketMd::new(src, md_ctx(s, conv, k))
}

/// [`reply_md`] where no state is at hand: web links, the code bar and column-wide diagrams;
/// no math, and file, session and entry links draw as text.
pub fn plain_md<'a>(src: &'a str, k: &Kit) -> PocketMd<'a> {
    PocketMd::new(src, MdCtx::new(k))
}

/// A [`pocket_markdown`] builder with the [`Markdown`] calls the screens use. At `build` it
/// reads the width of its own keyed element and gives it to Mermaid (P-105): a view (or a
/// `memo`) that builds it re-runs when that width changes by a step, so the width needs no
/// place in a memo version.
#[must_use]
pub struct PocketMd<'a> {
    src: &'a str,
    ctx: MdCtx,
    key: Option<String>,
    streaming: Option<bool>,
    selectable: Option<bool>,
    wrap_anywhere: Option<bool>,
    windowed: Option<bool>,
}

impl<'a> PocketMd<'a> {
    pub fn new(src: &'a str, ctx: MdCtx) -> Self {
        PocketMd {
            src,
            ctx,
            key: None,
            streaming: None,
            selectable: None,
            wrap_anywhere: None,
            windowed: None,
        }
    }

    /// [`Markdown::key`]. A Markdown with a diagram needs it: the width is read by this key.
    pub fn key(mut self, key: impl Into<String>) -> Self {
        self.key = Some(key.into());
        self
    }

    pub fn streaming(mut self, on: bool) -> Self {
        self.streaming = Some(on);
        self
    }

    pub fn selectable(mut self, on: bool) -> Self {
        self.selectable = Some(on);
        self
    }

    pub fn wrap_anywhere(mut self, on: bool) -> Self {
        self.wrap_anywhere = Some(on);
        self
    }

    pub fn windowed(mut self, on: bool) -> Self {
        self.windowed = Some(on);
        self
    }

    pub fn build(self, k: &Kit) -> El {
        let mut ctx = self.ctx;
        if may_have_diagram(self.src)
            && let Some(width) = self.key.as_deref().and_then(column_width)
        {
            ctx = ctx.diagram_max_width(k, width);
        }
        let mut md = pocket_markdown(self.src, &ctx);
        if let Some(key) = self.key {
            md = md.key(key);
        }
        if let Some(on) = self.streaming {
            md = md.streaming(on);
        }
        if let Some(on) = self.selectable {
            md = md.selectable(on);
        }
        if let Some(on) = self.wrap_anywhere {
            md = md.wrap_anywhere(on);
        }
        if let Some(on) = self.windowed {
            md = md.windowed(on);
        }
        md.build(k)
    }
}

/// Whether `src` can hold a Mermaid fence.
fn may_have_diagram(src: &str) -> bool {
    src.contains("mermaid")
}

/// The laid-out width of the element keyed `key`, rounded down to [`DIAGRAM_WIDTH_STEP`].
/// `None` before its first layout (Rune runs the view again in the same frame) and outside a
/// view.
fn column_width(key: &str) -> Option<f32> {
    let steps = rune::memo::layout_with(key, |r| (r[2] / DIAGRAM_WIDTH_STEP).floor() as u32)?;
    (steps > 0).then_some(steps as f32 * DIAGRAM_WIDTH_STEP)
}

/// Opens what a pressed link names.
fn open_link(ctx: &MdCtx, st: &mut DesktopState, url: &str, tx: &mut Tx) {
    match resolve_link(url, ctx.base.as_deref()) {
        LinkTarget::Web(url) => {
            if let Err(err) = tx.open_url(&url) {
                st.app
                    .push_notice("error", format!("Could not open the link: {err:?}"));
            }
        }
        LinkTarget::File { path, line } => {
            if let Some(f) = &ctx.on_open_file {
                f(st, &path, line, tx);
            }
        }
        LinkTarget::Session(id) => {
            if let Some(f) = &ctx.on_open_session {
                f(st, &id, tx);
            }
        }
        LinkTarget::Entry(id) => {
            if let Some(f) = &ctx.on_jump_entry {
                f(st, id, tx);
            }
        }
        LinkTarget::None => {}
    }
}

/// The tooltip of a link: where it goes.
fn link_help(url: &str) -> Option<String> {
    match resolve_link(url, None) {
        LinkTarget::Web(url) => Some(url),
        LinkTarget::File {
            path,
            line: Some(line),
        } => Some(format!("Open {path} at line {line}")),
        LinkTarget::File { path, line: None } => Some(format!("Open {path}")),
        LinkTarget::Session(id) => Some(format!("Open session {id}")),
        LinkTarget::Entry(id) => Some(format!("Go to e#{id}")),
        LinkTarget::None => None,
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use rune::{Cx, Env, Runtime};

    use super::*;
    use crate::theme_kit::build_kit_cached_for_state;

    thread_local! {
        /// The document the test view draws, and its math switch.
        static DOC: RefCell<(String, bool)> = const { RefCell::new((String::new(), false)) };
        /// What the link callbacks were called with.
        static CALLS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    }

    fn view(s: &DesktopState, _: &mut Cx<DesktopState>) -> El {
        let k = build_kit_cached_for_state(s);
        let (src, math) = DOC.with(|d| d.borrow().clone());
        let ctx = MdCtx::new(&k)
            .math(math)
            .citations(true)
            .on_open_file(|_, path, line, _| {
                CALLS.with(|c| c.borrow_mut().push(format!("file {path} {line:?}")))
            })
            .on_open_session(|_, id, _| {
                CALLS.with(|c| c.borrow_mut().push(format!("session {id}")))
            })
            .on_jump_entry(|_, id, _| CALLS.with(|c| c.borrow_mut().push(format!("entry {id}"))));
        col()
            .key("md-test")
            .w(360.0)
            .child(pocket_markdown(&src, &ctx).key("md").build(&k))
    }

    /// A view with only the browser handler: no app callbacks.
    fn bare_view(s: &DesktopState, _: &mut Cx<DesktopState>) -> El {
        let k = build_kit_cached_for_state(s);
        let src = DOC.with(|d| d.borrow().0.clone());
        col()
            .w(360.0)
            .child(pocket_markdown(&src, &MdCtx::new(&k)).key("md").build(&k))
    }

    fn runtime(
        src: &str,
        math: bool,
        f: fn(&DesktopState, &mut Cx<DesktopState>) -> El,
    ) -> Runtime<DesktopState> {
        DOC.with(|d| *d.borrow_mut() = (src.to_owned(), math));
        CALLS.with(|c| c.borrow_mut().clear());
        let st = DesktopState::new_with_demo(None, None, true);
        let mut rt = Runtime::new(st, f, (400.0, 600.0), Env::new(true, 1.0));
        rt.frame(0.0);
        rt.frame(0.5);
        rt
    }

    fn press_link(rt: &mut Runtime<DesktopState>, url: &str) {
        let (x, y) = rt.find(url).unwrap_or_else(|| panic!("no link to {url}"));
        rt.pointer_move(x, y);
        rt.frame(1.0);
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1.1);
    }

    fn calls() -> Vec<String> {
        CALLS.with(|c| c.borrow().clone())
    }

    #[test]
    fn resolves_link_targets() {
        let web = |u: &str| LinkTarget::Web(u.to_owned());
        let file = |p: &str, line| LinkTarget::File {
            path: p.to_owned(),
            line,
        };
        assert_eq!(
            resolve_link("https://example.com/a", None),
            web("https://example.com/a")
        );
        assert_eq!(resolve_link("HTTP://x.org", None), web("HTTP://x.org"));
        assert_eq!(resolve_link("mailto:a@b.c", None), web("mailto:a@b.c"));
        assert_eq!(
            resolve_link("www.example.com", None),
            web("https://www.example.com")
        );
        assert_eq!(resolve_link("src/app.ts", None), file("src/app.ts", None));
        assert_eq!(
            resolve_link("src/app.ts:42", None),
            file("src/app.ts", Some(42))
        );
        assert_eq!(
            resolve_link("src/app.ts:42-50", None),
            file("src/app.ts", Some(42))
        );
        assert_eq!(
            resolve_link("~/notes%20old/plan.md", None),
            file("~/notes old/plan.md", None)
        );
        assert_eq!(
            resolve_link("./b.md", Some("docs/guide")),
            file("docs/guide/b.md", None)
        );
        assert_eq!(
            resolve_link("../b.md", Some("docs/guide")),
            file("docs/b.md", None)
        );
        assert_eq!(
            resolve_link("/etc/hosts", Some("docs")),
            file("/etc/hosts", None)
        );
        assert_eq!(
            resolve_link("pocket-file:/s/x.ts", None),
            file("/s/x.ts", None)
        );
        assert_eq!(
            resolve_link("/s/abc-123", None),
            LinkTarget::Session("abc-123".into())
        );
        assert_eq!(
            resolve_link("/s/abc/files?x=1", None),
            LinkTarget::Session("abc".into())
        );
        assert_eq!(resolve_link("e#42", None), LinkTarget::Entry(42));
        assert_eq!(resolve_link("#pocket-entry-7", None), LinkTarget::Entry(7));
        for none in [
            "e#0",
            "e#x",
            "/s/",
            "/api/x",
            "javascript:alert(1)",
            "file:///etc/hosts",
            "//host/x.ts",
            "#top",
            "store.state",
            "%zz.ts",
            "",
        ] {
            assert_eq!(resolve_link(none, None), LinkTarget::None, "{none}");
        }
    }

    #[test]
    fn finds_paths_like_the_web_app() {
        for path in [
            "src/app.ts",
            "./run.sh",
            "~/notes.md",
            "app.ts:42",
            "package.json",
            "reports/2026/",
            "~/.bashrc",
            "/etc/hosts",
            "Makefile",
            ".env.local",
            "crates/pp-desktop/src/ui/markdown.rs:12-20",
        ] {
            assert!(looks_like_path(path, false), "{path}");
        }
        for code in [
            "store.state",
            "npm run build",
            "/compact keep the plan",
            "git diff src/app.ts",
            "./run.sh prod",
            "/usr/bin/env node",
            "src/a.ts and src/b.ts",
            "/",
            "x",
            "fn main()",
            "a  b/c.ts",
        ] {
            assert!(!looks_like_path(code, false), "{code}");
        }
        assert!(looks_like_path("~/Documents/Q2 review/plan/", false));
        assert!(looks_like_path("notes/Site visit.md", true));
        assert!(!looks_like_path("/etc/hosts (read-only)", false));
    }

    #[test]
    fn links_citations_outside_code() {
        let (out, sources) = link_citations("See [src: e#42, e#51 (clipped)] and [src: e#42].");
        assert_eq!(
            out,
            "See [e#42](#pocket-entry-42) [e#51 (clipped)](#pocket-entry-51) and [e#42](#pocket-entry-42)."
        );
        assert_eq!(
            sources,
            vec![
                CitedSource {
                    id: 42,
                    clipped: false
                },
                CitedSource {
                    id: 51,
                    clipped: true
                }
            ]
        );
        let code = "`[src: e#1]`\n```\n[src: e#2]\n```\n[src: e#3 ] [src: e#0]";
        assert_eq!(link_citations(code).0, code);
        assert_eq!(
            link_citations("ünï [src: e#9]").0,
            "ünï [e#9](#pocket-entry-9)"
        );
    }

    #[test]
    fn link_press_calls_its_handler() {
        let src = "Open [the file](src/app.ts:7), [the session](/s/abc), [the turn](e#12), \
                   [the site](https://example.com/x), `docs/plan.md` and [src: e#5].";
        let mut rt = runtime(src, false, view);
        press_link(&mut rt, "src/app.ts:7");
        press_link(&mut rt, "/s/abc");
        press_link(&mut rt, "e#12");
        press_link(&mut rt, "pocket-file:docs/plan.md");
        press_link(&mut rt, "#pocket-entry-5");
        assert_eq!(
            calls(),
            [
                "file src/app.ts Some(7)",
                "session abc",
                "entry 12",
                "file docs/plan.md None",
                "entry 5"
            ]
        );
        press_link(&mut rt, "https://example.com/x");
        assert_eq!(rt.take_url_requests(), ["https://example.com/x"]);
    }

    #[test]
    fn links_without_a_handler_are_text() {
        let src = "[file](src/app.ts) [session](/s/abc) [turn](e#3) [bad](javascript:alert(1)) [site](https://example.com)";
        let rt = runtime(src, false, bare_view);
        for url in ["src/app.ts", "/s/abc", "e#3", "javascript:alert(1)"] {
            assert!(rt.find(url).is_none(), "{url} must not be a link");
        }
        assert!(rt.find("https://example.com").is_some());
    }

    #[test]
    fn copy_copies_the_fence_text() {
        let code = "fn main() {\n    println!(\"hi\");\n}";
        let mut rt = runtime(&format!("Text\n\n```Rust\n{code}\n```\n"), false, view);
        let board = rune::clipboard::memory();
        rt.use_clipboard(&board);
        let els = rt.elements();
        let label = els
            .iter()
            .find(|e| e.text.as_deref() == Some("rust"))
            .expect("language label");
        let copy = els
            .iter()
            .find(|e| e.key.as_deref() == Some("copy"))
            .expect("copy button");
        assert_eq!(copy.role, "button");
        assert_eq!(copy.label.as_deref(), Some("Copy rust code"));
        assert!(
            copy.rect[2] >= 24.0 && copy.rect[3] >= 24.0,
            "hit target {:?}",
            copy.rect
        );
        assert!(label.rect[1] < copy.rect[1] + copy.rect[3]);
        rt.click("copy");
        rt.frame(1.0);
        assert_eq!(board.text().as_deref().map(String::as_str), Some(code));
    }

    #[test]
    fn bare_fence_is_labelled_text() {
        let rt = runtime("```\nplain\n```\n", false, view);
        assert!(
            rt.elements()
                .iter()
                .any(|e| e.text.as_deref() == Some("text"))
        );
    }

    #[test]
    fn long_code_lines_scroll_inside_the_column() {
        let long = "x".repeat(400);
        let rt = runtime(
            &format!(
                "```\n    let a = \"{long}\";\n```\n\n| a | b | c | d | e | f |\n|---|---|---|---|---|---|\n| {long} | 2 | 3 | 4 | 5 | 6 |\n"
            ),
            false,
            view,
        );
        let els = rt.elements();
        assert!(
            els.iter().any(|e| e.scroll_axes[0]),
            "a sideways scroll viewport"
        );
        let root = els
            .iter()
            .find(|e| e.key.as_deref() == Some("md-test"))
            .expect("root");
        let right = root.rect[0] + root.rect[2];
        let frame = els
            .iter()
            .find(|e| e.key.as_deref() == Some("code-0"))
            .expect("code frame");
        assert!(
            frame.rect[0] + frame.rect[2] <= right + 0.5,
            "code frame {:?} inside {right}",
            frame.rect
        );
        let code = els
            .iter()
            .find(|e| {
                e.text
                    .as_deref()
                    .is_some_and(|t| t.starts_with("    let a"))
            })
            .expect("code text");
        assert!(
            code.rect[3] < 40.0,
            "the long line stays one line: {:?}",
            code.rect
        );
        crate::text_flow::check::assert_no_horizontal_overflow(
            &rt,
            "md-test",
            "wide code and table",
        );
    }

    #[test]
    fn long_prose_and_paths_wrap_in_a_narrow_column() {
        let path = "/mnt/games/Development/a-very-long-folder-name-without-spaces/and-another-long-one/file_name.rs";
        let rt = runtime(
            &format!(
                "Read [{path}]({path}) and `{path}` then {path}.\n\n> quote {path}\n\n- item {path}"
            ),
            false,
            view,
        );
        crate::text_flow::check::assert_no_horizontal_overflow(&rt, "md-test", "long paths");
    }

    /// Removes the test's process-wide inline math renderer, also when the test fails.
    struct InlineMathProbe;

    impl Drop for InlineMathProbe {
        fn drop(&mut self) {
            rune_kit::markdown::uninstall_inline_math_renderer();
        }
    }

    /// Math on: the active inline renderer draws `$…$` (a process-wide probe here stands in for
    /// the built-in one, which draws on a background worker). Math off: the per-document
    /// renderer of the builder wins and the source stays text.
    #[test]
    fn math_renders_only_when_turned_on() {
        let _probe = InlineMathProbe;
        rune_kit::markdown::install_inline_math_renderer(|raw, _| {
            (raw == "$x^2$").then(|| {
                let pixels = rune::Pixels::new();
                pixels.set(4, 4, vec![255u8; 4 * 4 * 4]);
                rune::InlineImage::new(pixels, 14.0, 10.0, 2.0).label("probe-math")
            })
        });
        let src = "Square $x^2$ here";
        let on = runtime(src, true, view);
        assert!(
            on.a11y_json().contains("probe-math"),
            "math on draws $x^2$ as math"
        );
        let off = runtime(src, false, view);
        assert!(
            !off.a11y_json().contains("probe-math"),
            "math off keeps $x^2$ as text"
        );
        let shown = off
            .elements()
            .iter()
            .find_map(|e| e.text.clone().filter(|t| t.starts_with("Square")))
            .unwrap();
        assert!(shown.contains("$x^2$"), "off shows the source: {shown}");
    }

    /// The built-in renderer (the `math` feature) draws a closed `math` fence once its
    /// background worker is done: the code block goes away.
    #[test]
    fn math_fence_renders_when_on() {
        let mut rt = runtime("```math\nE = mc^2\n```\n", true, view);
        let has_code = |rt: &Runtime<DesktopState>| rt.elements().iter().any(|e| e.role == "code");
        let mut wait = 0;
        while has_code(&rt) && wait < 400 {
            std::thread::sleep(std::time::Duration::from_millis(50));
            rt.update(|_, _| {});
            rt.frame(1.0 + f64::from(wait));
            wait += 1;
        }
        assert!(
            !has_code(&rt),
            "the math fence still draws as code after {wait} waits"
        );
    }

    #[test]
    fn math_fence_stays_code_when_off() {
        let rt = runtime("```math\nE = mc^2\n```\n", false, view);
        assert!(
            rt.elements()
                .iter()
                .any(|e| e.text.as_deref() == Some("math")),
            "code bar with label math"
        );
    }

    // ---- B1-15b: the app's screens use the builder (P-104, P-102, P-105, X-18) ----

    use pp_protocol::types::{ClientBlock, ClientEntry};
    use pp_state::InspectorTab;

    /// The demo chat with one reply: `md` is the text of assistant entry 1 in room 101.
    fn reply_state(md: &str) -> DesktopState {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.inspector = InspectorTab::None;
        assert_eq!(st.app.active_session, Some(101), "demo chat room");
        let room = st.app.rooms.get_mut(&101).expect("demo room 101");
        room.entries.clear();
        room.history_entries.clear();
        room.live_blocks.clear();
        room.live.busy = false;
        room.live.tools.clear();
        room.surfaces.clear();
        room.entries.insert(
            1,
            ClientEntry::Assistant {
                id: 1,
                blocks: vec![ClientBlock::Text { text: md.into() }],
                stop_reason: Some("stop".into()),
                error: None,
                model: None,
                provider: None,
                at: None,
                partial: None,
            },
        );
        room.order = vec![1];
        room.entries_rev = room.entries_rev.wrapping_add(1);
        st
    }

    /// The whole app (`render_root`) at `viewport`.
    fn run_app(st: DesktopState, viewport: (f32, f32)) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(st, crate::ui::render_root, viewport, Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(f64::from(step) * 0.5);
        }
        rt
    }

    /// The rect of the reply's Markdown (key `…-md-1-0`).
    fn reply_rect(rt: &Runtime<DesktopState>) -> [f32; 4] {
        rt.elements()
            .iter()
            .find(|e| !e.exiting && e.key.as_deref().is_some_and(|k| k.ends_with("-md-1-0")))
            .expect("the reply's Markdown")
            .rect
    }

    /// The card of the diagram (role `figure`).
    fn figure(rt: &Runtime<DesktopState>) -> [f32; 4] {
        rt.elements()
            .iter()
            .find(|e| !e.exiting && e.role == "figure")
            .expect("a diagram figure")
            .rect
    }

    /// The box around the diagram's nodes (keys `n:A` …), as drawn before the fit scale.
    fn nodes_box(rt: &Runtime<DesktopState>) -> [f32; 4] {
        let nodes: Vec<[f32; 4]> = rt
            .elements()
            .iter()
            .filter(|e| {
                !e.exiting
                    && e.role == "image"
                    && e.key
                        .as_deref()
                        .is_some_and(|k| k.starts_with("n:") && !k.contains('.'))
            })
            .map(|e| e.rect)
            .collect();
        assert_eq!(nodes.len(), 5, "five nodes");
        let x0 = nodes.iter().map(|r| r[0]).fold(f32::MAX, f32::min);
        let y0 = nodes.iter().map(|r| r[1]).fold(f32::MAX, f32::min);
        let x1 = nodes.iter().map(|r| r[0] + r[2]).fold(f32::MIN, f32::max);
        let y1 = nodes.iter().map(|r| r[1] + r[3]).fold(f32::MIN, f32::max);
        [x0, y0, x1 - x0, y1 - y0]
    }

    #[test]
    fn b115b_p104_reply_links_open_their_targets() {
        let src = "See [the site](https://example.com/x), [the turn](e#12), \
                   [the plan](docs/plan.md:3) and [the other session](/s/102).";
        let mut rt = run_app(reply_state(src), (1280.0, 800.0));

        press_link(&mut rt, "https://example.com/x");
        assert_eq!(rt.take_url_requests(), ["https://example.com/x"]);

        press_link(&mut rt, "e#12");
        assert_eq!(rt.state.scroll_to_entry_id, Some(12));

        press_link(&mut rt, "docs/plan.md:3");
        assert_eq!(rt.state.app.inspector, InspectorTab::Files);
        assert_eq!(
            rt.state.app.rooms[&101].selected_file_path.as_deref(),
            Some("docs/plan.md")
        );

        press_link(&mut rt, "/s/102");
        assert_eq!(rt.state.app.active_session, Some(102));
        assert!(
            rt.take_url_requests().is_empty(),
            "no app link goes to the OS"
        );
    }

    #[test]
    fn b115b_p104_unsafe_links_stay_text() {
        let src = "[a](javascript:alert(1)) [b](file:///etc/passwd) [c](https://) \
                   [d](http:example.com) [e](/s/999999) [f](https://ok.example)";
        let rt = run_app(reply_state(src), (1280.0, 800.0));
        for url in [
            "javascript:alert(1)",
            "file:///etc/passwd",
            "https://",
            "http:example.com",
        ] {
            assert!(rt.find(url).is_none(), "{url} must not be a link");
        }
        assert!(rt.find("https://ok.example").is_some());
    }

    #[test]
    fn b115b_p104_unknown_session_link_tells_the_user() {
        let mut rt = run_app(reply_state("[gone](/s/999999)"), (1280.0, 800.0));
        press_link(&mut rt, "/s/999999");
        assert_eq!(rt.state.app.active_session, Some(101));
        assert!(
            rt.state
                .app
                .notices
                .iter()
                .any(|n| n.message.contains("999999")),
            "a notice names the missing session"
        );
    }

    #[test]
    fn b115b_p102_reply_code_has_label_and_copy() {
        let code = "fn main() {\n    println!(\"hi\");\n}";
        let mut rt = run_app(
            reply_state(&format!("Here:\n\n```rust\n{code}\n```\n")),
            (1280.0, 800.0),
        );
        let board = rune::clipboard::memory();
        rt.use_clipboard(&board);
        let els = rt.elements();
        assert!(
            els.iter().any(|e| e.text.as_deref() == Some("rust")),
            "language label"
        );
        let copy = els
            .iter()
            .find(|e| e.label.as_deref() == Some("Copy rust code"))
            .expect("Copy button");
        let (x, y) = (
            copy.rect[0] + copy.rect[2] / 2.0,
            copy.rect[1] + copy.rect[3] / 2.0,
        );
        rt.pointer_move(x, y);
        rt.frame(3.0);
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(3.1);
        assert_eq!(board.text().as_deref().map(String::as_str), Some(code));
    }

    #[test]
    fn b115b_x18_wide_table_and_long_code_scroll_at_900() {
        let head: Vec<String> = (1..=12).map(|i| format!("column {i}")).collect();
        let cells: Vec<String> = (1..=12).map(|i| format!("value-{i}-long")).collect();
        let long = "x".repeat(300);
        let src = format!(
            "| {} |\n|{}\n| {} |\n\n```js\nconst a = \"{long}\";\n```\n",
            head.join(" | "),
            "---|".repeat(12),
            cells.join(" | "),
        );
        let rt = run_app(reply_state(&src), (900.0, 700.0));
        let els = rt.elements();
        let md = reply_rect(&rt);
        let in_md = |r: [f32; 4]| r[0] >= md[0] - 0.5 && r[0] + r[2] <= md[0] + md[2] + 0.5;
        let scrollers = els
            .iter()
            .filter(|e| !e.exiting && e.scroll_axes[0] && in_md(e.rect))
            .count();
        assert!(
            scrollers >= 2,
            "table and code scroll sideways: {scrollers}"
        );
        let code = els
            .iter()
            .find(|e| e.text.as_deref().is_some_and(|t| t.starts_with("const a")))
            .expect("code line");
        assert!(
            code.rect[3] < 40.0,
            "the code line stays one line: {:?}",
            code.rect
        );
        crate::text_flow::check::assert_no_horizontal_overflow(
            &rt,
            "-md-1-0",
            "900x700 table and code",
        );
    }

    /// Five steps, left to right: about 860 pt wide drawn flat. Rune's default 680 pt room
    /// turns it top-down (above 828 pt); a 780 pt column keeps it flat (up to 951 pt).
    const FLOW_LR: &str = "```mermaid\nflowchart LR\n    A[Read the full brief] --> B[Make the worktree]\n    \
        B --> C[Write all the code] --> D[Run all the tests] --> E[Send the final report]\n```\n";

    /// A reply in a column 220 pt narrower than the window, built inside a `memo` whose
    /// version never changes: the diagram width must still follow the column.
    fn column_view(s: &DesktopState, cx: &mut Cx<DesktopState>) -> El {
        let k = build_kit_cached_for_state(s);
        let w = cx.window_width() - 220.0;
        col()
            .key("page")
            .w_full()
            .child(col().key("column").w(w).child(rune::memo("reply", 0u8, || {
                reply_md(FLOW_LR, s, Some(101), &k).key("reply").build(&k)
            })))
    }

    fn column_runtime() -> Runtime<DesktopState> {
        let st = DesktopState::new_with_demo(None, None, true);
        let mut rt = Runtime::new(st, column_view, (1000.0, 900.0), Env::new(true, 1.0));
        rt.frame(0.0);
        rt.frame(0.5);
        rt
    }

    #[test]
    fn b115b_p105_flowchart_lr_stays_left_to_right_in_780() {
        let rt = column_runtime();
        let md = crate::text_flow::check::rect_of(&rt, "reply");
        let fig = figure(&rt);
        let nodes = nodes_box(&rt);
        eprintln!("b115b column 780: markdown {md:?} card {fig:?} nodes {nodes:?}");
        assert!(
            (md[2] - 780.0).abs() < 1.0,
            "Markdown fills the column: {md:?}"
        );
        assert!(nodes[2] > nodes[3], "LR draws wider than tall: {nodes:?}");
        assert!(
            fig[0] + fig[2] <= md[0] + md[2] + 0.5,
            "card inside the column: {fig:?}"
        );
    }

    #[test]
    fn b115b_p105_diagram_follows_a_narrower_column() {
        let mut rt = column_runtime();
        let wide = figure(&rt);
        rt.set_viewport((640.0, 900.0), 1.0);
        rt.frame(1.0);
        rt.frame(1.5);
        let md = crate::text_flow::check::rect_of(&rt, "reply");
        let fig = figure(&rt);
        eprintln!("b115b column 420: markdown {md:?} card {fig:?} (was {wide:?})");
        assert!(
            (md[2] - 420.0).abs() < 1.0,
            "Markdown fills the column: {md:?}"
        );
        assert!(
            fig[0] + fig[2] <= md[0] + md[2] + 0.5,
            "card inside 420: {fig:?}"
        );
        crate::text_flow::check::assert_no_horizontal_overflow(&rt, "column", "420 column");
    }

    #[test]
    fn b115b_p105_flowchart_lr_in_the_app_at_1280() {
        let rt = run_app(reply_state(FLOW_LR), (1280.0, 800.0));
        let md = reply_rect(&rt);
        let fig = figure(&rt);
        let nodes = nodes_box(&rt);
        eprintln!("b115b app 1280x800: markdown {md:?} card {fig:?} nodes {nodes:?}");
        assert!(nodes[2] > nodes[3], "LR draws wider than tall: {nodes:?}");
        assert!(
            fig[0] + fig[2] <= md[0] + md[2] + 0.5,
            "card inside the reply: {fig:?}"
        );
    }

    #[test]
    fn b115b_p107_compaction_citation_jumps() {
        let mut st = reply_state("x");
        let room = st.app.rooms.get_mut(&101).unwrap();
        room.entries.insert(
            2,
            ClientEntry::Compaction {
                id: 2,
                summary: "The plan changed.\n\nWe kept the tests [src: e#1, e#7 (clipped)].\n\nMore lines follow here."
                    .into(),
            },
        );
        room.order = vec![1, 2];
        room.entries_rev = room.entries_rev.wrapping_add(1);
        st.app.expanded_tools.insert("div-2".into());
        let mut rt = run_app(st, (1280.0, 800.0));
        press_link(&mut rt, "#pocket-entry-7");
        assert_eq!(rt.state.scroll_to_entry_id, Some(7));
    }

    #[test]
    fn b115b_web_links_are_parsed_first() {
        for bad in [
            "https://",
            "http:example.com",
            "https://exa mple.com",
            "https://.example.com",
            "https://example.com:99x/a",
            "https://[zz]/",
            "mailto:",
            "mailto://x",
            "www.",
            "https://example.com/%zz",
            "https://example.com/%00",
        ] {
            assert_eq!(resolve_link(bad, None), LinkTarget::None, "{bad}");
        }
        for good in [
            "https://example.com",
            "http://localhost:8080/a?b=1#c",
            "https://user@example.com/",
            "https://[::1]:3000/",
            "https://bücher.example/",
            "mailto:a@b.c?subject=hi",
        ] {
            assert_eq!(
                resolve_link(good, None),
                LinkTarget::Web(good.to_owned()),
                "{good}"
            );
        }
    }
}
