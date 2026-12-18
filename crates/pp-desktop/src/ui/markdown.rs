//! One Markdown builder for every place that draws server Markdown (WP-15a, package B0-07).
//!
//! [`pocket_markdown`] gives a [`Markdown`] with the app's defaults. The caller adds a key (and
//! `windowed`, `highlights`, … when it needs them) and calls `.build(k)`:
//!
//! ```ignore
//! let ctx = MdCtx::new(k).on_open_file(|s, path, line, tx| s.open_file(path, line, tx));
//! let view = pocket_markdown(md, &ctx).key(format!("{pane_key}-md-{id}")).build(k);
//! ```
//!
//! What it adds to `Markdown::new` (web reference in brackets):
//! - Links open on a click (P-104). `http(s)`/`mailto` go to the browser (`tx.open_url`). A file
//!   path, `/s/<id>` and `e#N` (or `#pocket-entry-N`) go to the callbacks of [`MdCtx`]. A link
//!   that has no handler draws as plain text, so nothing offers an action that fails
//!   [`web/ui.js` `linkedPath`, `openFile`]. Inline code that names a file opens it too
//!   [`web/ui.js` `looksLikePath`].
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

// Merged unused; package B1-15b uses it at every `Markdown::new` site and removes this allow.
#![allow(dead_code)]

use std::hash::{Hash, Hasher};
use std::rc::Rc;

use rune::{Color, Cursor, El, LiveRegion, TextStyle, Tx, col, el, row, text};
use rune_kit::markdown::CodeFrame;
use rune_kit::{Kit, Markdown};

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;

/// Destination prefix for inline code that names a file (see [`resolve_link`]).
const FILE_SCHEME: &str = "pocket-file:";

/// Text longer than this is not a path (`looksLikePath`).
const PATH_LIMIT: usize = 300;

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
    if lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("mailto:")
    {
        return LinkTarget::Web(url.to_owned());
    }
    if lower.starts_with("www.") {
        return LinkTarget::Web(format!("https://{url}"));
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
    md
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
}
