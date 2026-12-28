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
//! - Images show through the server, and open large on a click (`pictures.rs`).
//! - `[src: e#N, e#M (clipped)]` citations become `e#N` links (P-107) when
//!   [`MdCtx::citations`] is on [`web/transcript-entries.js` `linkCompactionCitations`].

mod diff;
mod pictures;

pub(crate) use pictures::image_files;

use std::collections::HashSet;
use std::hash::{Hash, Hasher};
use std::rc::Rc;

use pp_protocol::types::ConversationId;
use rune::{
    Color, Cursor, Direction, El, LiveRegion, TextStyle, Tx, WakeKey, col, el, rich, row, text,
};
use rune_kit::markdown::{CodeFrame, TextLink};
use rune_kit::syntax::{Highlighter, SyntaxTheme};
use rune_kit::{FocusRingMetrics, Kit, Markdown, MarkdownStyle, headless};

use crate::app_state::{DesktopState, Overlay, has_extension_named};
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;

/// Destination prefix for inline code that names a file (see [`resolve_link`]).
const FILE_SCHEME: &str = "pocket-file:";

/// Text longer than this is not a path (`looksLikePath`).
const PATH_LIMIT: usize = 300;

/// The diagram and table width follows the column in steps of this many points, rounded down,
/// so a window resize re-runs a view with a diagram or table only once per step.
const DIAGRAM_WIDTH_STEP: f32 = 8.0;

/// Duration the code bar's Copy button displays `"Copied"` after a press (X-30, `web/ui.js:1006`).
const CODE_COPY_SECS: f64 = 1.2;

/// Wake key for expiring the transient `"Copied"` label on a code bar (X-30).
const CODE_COPY_WAKE_KEY: WakeKey = WakeKey::new(0x434F_4445_4350);

/// Fenced code blocks longer than this many lines fold to this many lines with a toggle (X-30).
const CODE_FOLD_LINES: usize = 30;

/// Opens a file of the session in the viewer: `(state, path, line, tx)`.
pub type OpenFileFn = Rc<dyn Fn(&mut DesktopState, &str, Option<u32>, &mut Tx)>;
/// Opens a session by its id: `(state, id, tx)`.
pub type OpenSessionFn = Rc<dyn Fn(&mut DesktopState, &str, &mut Tx)>;
/// Scrolls the transcript to an entry: `(state, entry id, tx)`.
pub type JumpEntryFn = Rc<dyn Fn(&mut DesktopState, u64, &mut Tx)>;

/// The look of the code bar and folded preview, taken from the kit once.
#[derive(Clone, Copy, Debug, PartialEq)]
struct CodeLook {
    fill: Color,
    border: Color,
    hover: Color,
    label: Color,
    muted: Color,
    link: Color,
    code_text: Color,
    label_font: TextStyle,
    button_font: TextStyle,
    code_font: TextStyle,
    syntax: SyntaxTheme,
    radius: f32,
    button_radius: f32,
    focus_ring_color: Color,
    focus_ring_width: f32,
    focus_ring_offset: f32,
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
            self.code_text,
            self.syntax,
            self.focus_ring_color,
        )
            .hash(h);
        for f in [self.label_font, self.button_font, self.code_font] {
            (
                f.size.to_bits(),
                f.weight.to_bits(),
                f.line_height.to_bits(),
            )
                .hash(h);
        }
        (
            self.radius.to_bits(),
            self.button_radius.to_bits(),
            self.focus_ring_width.to_bits(),
            self.focus_ring_offset.to_bits(),
        )
            .hash(h);
    }
}

/// Snapshot of code-bar interactive state (`Copied` label and long-block fold toggles) for one
/// Markdown view (X-30).
#[derive(Clone, Default)]
struct CodeBarState {
    scope: String,
    copied_block: Option<String>,
    expanded_blocks: Option<Rc<HashSet<String>>>,
}

impl CodeBarState {
    fn block_id(&self, index: usize) -> String {
        if self.scope.is_empty() {
            format!("code-{index}")
        } else {
            format!("{}#code-{index}", self.scope)
        }
    }

    fn is_copied(&self, block_id: &str) -> bool {
        self.copied_block.as_deref() == Some(block_id)
    }

    fn is_expanded(&self, block_id: &str) -> bool {
        self.expanded_blocks
            .as_ref()
            .is_some_and(|set| set.contains(block_id))
    }

    /// Scope-specific digest so changing a code block in one entry does not invalidate code
    /// blocks in other entries.
    fn key_hash(&self) -> u64 {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.scope.hash(&mut h);
        let prefix = if self.scope.is_empty() {
            "code-".to_owned()
        } else {
            format!("{}#code-", self.scope)
        };
        if let Some(copied) = &self.copied_block
            && copied.starts_with(&prefix)
        {
            copied.hash(&mut h);
        }
        if let Some(set) = &self.expanded_blocks {
            let mut xor = 0u64;
            let mut count = 0usize;
            for id in set.iter() {
                if id.starts_with(&prefix) {
                    let mut ih = std::collections::hash_map::DefaultHasher::new();
                    id.hash(&mut ih);
                    xor ^= ih.finish();
                    count += 1;
                }
            }
            (count, xor).hash(&mut h);
        }
        h.finish()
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
    /// The kit style with diagram/table widths set ([`Self::diagram_max_width`]); `None` keeps
    /// the kit default.
    style: Option<Rc<MarkdownStyle>>,
    look: CodeLook,
    diff_layout: pp_state::DiffLayout,
    code_state: CodeBarState,
    pictures: Option<pictures::Pictures>,
}

impl MdCtx {
    pub fn new(k: &Kit) -> MdCtx {
        let t = k.ext::<PocketTokens>().into_owned();
        let fr = k
            .metrics
            .focus_ring
            .unwrap_or_else(|| FocusRingMetrics::kit(k));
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
                code_text: k.c.text_base,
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
                code_font: TextStyle {
                    size: k.text_size(13.0),
                    line_height: k.text_size(20.0),
                    ..k.ty.mono
                },
                syntax: SyntaxTheme::from_kit(k),
                radius: t.r_card,
                button_radius: t.r_control,
                focus_ring_color: k.c.border_focus,
                focus_ring_width: fr.width,
                focus_ring_offset: fr.offset,
            },
            diff_layout: pp_state::DiffLayout::default(),
            code_state: CodeBarState::default(),
            pictures: None,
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
    #[allow(dead_code)]
    pub fn diagram_max_width(mut self, k: &Kit, points: f32) -> Self {
        let style = self
            .style
            .as_deref()
            .cloned()
            .unwrap_or_else(|| MarkdownStyle::from_kit(k))
            .diagram_max_width(points);
        self.style = Some(Rc::new(style));
        self
    }

    /// Configures diagram and table column widths on one [`MarkdownStyle`], and sets
    /// `table_fade(0.0)` + `text_width` for tables so Rune uses a stationary table frame with
    /// one keyed horizontal scroll viewport (X-97).
    fn apply_layout_style(
        mut self,
        k: &Kit,
        diagram_w: Option<f32>,
        table_w: Option<f32>,
        has_table: bool,
    ) -> Self {
        if diagram_w.is_none() && table_w.is_none() && !has_table {
            return self;
        }
        let mut style = self
            .style
            .as_deref()
            .cloned()
            .unwrap_or_else(|| MarkdownStyle::from_kit(k));
        if let Some(w) = diagram_w {
            style = style.diagram_max_width(w);
        }
        if has_table {
            style = style.table_fade(0.0);
        }
        if let Some(w) = table_w {
            style = style.text_width(w);
        }
        self.style = Some(Rc::new(style));
        self
    }

    /// Whether a click on `target` does something here.
    fn handles(&self, target: &LinkTarget) -> bool {
        match target {
            LinkTarget::Web(_) | LinkTarget::RefusedUserInfo(_) | LinkTarget::Widget { .. } => true,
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
    /// An `http(s)` link with a user name or password (`user:pass@`): never handed to the browser;
    /// pressing it shows a quiet notice with a Copy action (X-235).
    RefusedUserInfo(String),
    /// A file (or folder) of the session, at a line.
    File { path: String, line: Option<u32> },
    /// A session, by its id (`/s/<id>`).
    Session(String),
    /// A saved widget on this server. A link opens details, never a running script.
    Widget { id: String, version: Option<u64>, session: Option<u64> },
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
        return web_link_target(url);
    }
    if lower.starts_with("www.") {
        return web_link_target(&format!("https://{url}"));
    }
    if let Some(id) = url
        .strip_prefix("#pocket-entry-")
        .or_else(|| url.strip_prefix("e#"))
        .and_then(entry_id)
    {
        return LinkTarget::Entry(id);
    }
    if let Some(query) = url.strip_prefix("/?").or_else(|| url.strip_prefix('?'))
        && let Some(widget) = widget_target(query)
    {
        return widget;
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

/// Classifies `url` for the system browser: `http(s)` with a valid host and no user info, or
/// `mailto` with an address, validated with `url::Url` via [`crate::links`]. `http(s)` URLs with
/// user info (`user:pass@`) become [`LinkTarget::RefusedUserInfo`] (X-235).
fn web_link_target(url: &str) -> LinkTarget {
    match crate::links::classify_markdown_web_url(url) {
        crate::links::MarkdownWebUrl::Allowed(_) => LinkTarget::Web(url.to_owned()),
        crate::links::MarkdownWebUrl::RefusedUserInfo => {
            LinkTarget::RefusedUserInfo(url.to_owned())
        }
        crate::links::MarkdownWebUrl::Refused => LinkTarget::None,
    }
}

fn widget_target(query: &str) -> Option<LinkTarget> {
    let (mut id, mut version, mut session) = (None, None, None);
    for (name, value) in url::form_urlencoded::parse(query.as_bytes()) {
        match name.as_ref() {
            "widget" if id.is_none() && pp_state::is_widget_id(&value) => id = Some(value.into_owned()),
            "version" if version.is_none() => version = Some(entry_id(&value)?),
            "session" if session.is_none() => session = Some(entry_id(&value)?),
            _ => return None,
        }
    }
    Some(LinkTarget::Widget { id: id?, version, session })
}

fn same_server_widget(server: &str, link: &str) -> Option<LinkTarget> {
    let url = crate::links::safe_web_url(link)?;
    if url.path() != "/" || url.fragment().is_some() || url.origin() != crate::links::safe_web_url(server)?.origin() {
        return None;
    }
    widget_target(url.query()?)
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
pub(super) fn split_line(s: &str) -> (&str, Option<u32>) {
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

/// Rune passes only prose outside links, code and math. Keep sentence punctuation out of paths.
fn bare_file_links(run: &str) -> Vec<TextLink> {
    let mut links = Vec::new();
    let mut offset = 0;
    for word in run.split_inclusive(char::is_whitespace) {
        let token = word.trim_start_matches(['(', '[', '{', '\'', '"']);
        let start = offset + word.len() - token.len();
        offset += word.len();
        let path = token
            .trim_end()
            .trim_end_matches(['.', ',', ':', ';', '!', '?', ')', ']', '}', '\'', '"']);
        if path.contains(['.', '/'])
            && !path.contains('@')
            && !path.starts_with("//")
            && !is_app_route(path)
            && (!path.starts_with('/') || path[1..].contains(['/', '.']))
            && looks_like_path(path, false)
        {
            links.push(TextLink::new(
                start..start + path.len(),
                format!("{FILE_SCHEME}{path}"),
            ));
        }
    }
    links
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

/// Counts logical lines in a fenced code block, ignoring one trailing newline (`lineCount` in
/// `web/ui.js`).
fn code_line_count(source: &str) -> usize {
    let trimmed = source.strip_suffix('\n').unwrap_or(source);
    if trimmed.is_empty() {
        return 0;
    }
    trimmed.bytes().filter(|&b| b == b'\n').count() + 1
}

/// First `n` lines of `source`, without a trailing newline.
fn first_n_lines(source: &str, n: usize) -> &str {
    let trimmed = source.strip_suffix('\n').unwrap_or(source);
    if n == 0 {
        return "";
    }
    let mut seen = 0usize;
    for (i, b) in trimmed.bytes().enumerate() {
        if b == b'\n' {
            seen += 1;
            if seen == n {
                return &trimmed[..i];
            }
        }
    }
    trimmed
}

/// Whether a fenced code block holds SVG markup that Desktop can preview in the Image Lightbox
/// (`richKind` in `web/ui.js`, P-101).
fn is_svg_fence(language: Option<&str>, source: &str) -> bool {
    let lang = language.map(str::trim).unwrap_or("").to_ascii_lowercase();
    if matches!(lang.as_str(), "svg" | "svg+xml") {
        return !source.trim().is_empty();
    }
    if !lang.is_empty() && lang != "xml" {
        return false;
    }
    let mut s = source.trim_start();
    if let Some(rest) = s.strip_prefix("<?xml")
        && let Some(end) = rest.find("?>")
    {
        s = rest[end + 2..].trim_start();
    }
    s.get(..4).is_some_and(|p| p.eq_ignore_ascii_case("<svg"))
        && s.as_bytes()
            .get(4)
            .is_some_and(|b| b.is_ascii_whitespace() || *b == b'>')
}

/// A code block with a bar above its code: language, optional SVG Preview (P-101), transient
/// Copy/Copied button (X-30), and folding above [`CODE_FOLD_LINES`] lines (X-30).
fn code_frame(look: CodeLook, state: &CodeBarState, card: El, c: &CodeFrame<'_>) -> El {
    let source = c.source.to_owned();
    let label = code_label(c.language);
    let block_id = state.block_id(c.index);
    let is_copied = state.is_copied(&block_id);
    let total_lines = code_line_count(c.source);
    let long = !c.open && total_lines > CODE_FOLD_LINES;
    let expanded = long && state.is_expanded(&block_id);
    let folded = long && !expanded;
    let can_preview_svg = !c.open && is_svg_fence(c.language, c.source);

    let copy_block_id = block_id.clone();
    let copy_text = if is_copied { "Copied" } else { "Copy" };
    let copy_label = if is_copied {
        format!("Copied {label} code")
    } else {
        format!("Copy {label} code")
    };
    let copy_color = if is_copied { look.link } else { look.muted };
    let copy_body = row()
        .key("copy")
        .help("Copy the code")
        .h(24.0)
        .min_w(24.0)
        .px(9.0)
        .items_center()
        .radius(look.button_radius)
        .hover_fill(look.hover)
        .cursor(Cursor::Pointer)
        .hit()
        .focus_ring(
            look.focus_ring_width,
            look.focus_ring_offset,
            look.focus_ring_color,
        )
        .child(text(copy_text).font(look.button_font).color(copy_color));
    let copy = headless::Button::new(copy_body)
        .label(copy_label)
        .press_on_return(true)
        .on_press(move |st: &mut DesktopState, tx: &mut Tx| {
            tx.copy(source.clone());
            tx.announce("Copied", LiveRegion::Polite);
            let until = st.now_secs + CODE_COPY_SECS;
            st.code_copied = Some((copy_block_id.clone(), until));
            tx.wake_at_key(CODE_COPY_WAKE_KEY, until);
        })
        .build();

    let mut head = row()
        .key("head")
        .w_full()
        .h(34.0)
        .pl(14.0)
        .pr(6.0)
        .gap(6.0)
        .items_center()
        .child(
            text(label)
                .key("lang")
                .font(look.label_font)
                .color(look.label)
                .truncate()
                .fluid(),
        )
        .child(el().key("spacer").grow(1.0));

    if can_preview_svg {
        let svg_source = c.source.to_owned();
        let preview_body = row()
            .key("preview")
            .help("Preview this SVG image")
            .h(24.0)
            .min_w(24.0)
            .px(9.0)
            .items_center()
            .radius(look.button_radius)
            .hover_fill(look.hover)
            .cursor(Cursor::Pointer)
            .hit()
            .focus_ring(
                look.focus_ring_width,
                look.focus_ring_offset,
                look.focus_ring_color,
            )
            .child(text("Preview").font(look.button_font).color(look.muted));
        let preview = headless::Button::new(preview_body)
            .label("Preview SVG")
            .press_on_return(true)
            .on_press(move |st: &mut DesktopState, _: &mut Tx| {
                let mut h = std::collections::hash_map::DefaultHasher::new();
                svg_source.hash(&mut h);
                let key = format!("md-svg-{:016x}", h.finish());
                st.preview_svg(key.clone(), &svg_source);
                st.lightbox_image_key = Some(key);
                st.lightbox_title = "SVG Preview".to_owned();
                st.open_overlay(Overlay::ImageLightbox);
            })
            .build();
        head = head.child(preview);
    }

    head = head.child(copy);

    let body = if folded {
        let preview = first_n_lines(c.source, CODE_FOLD_LINES);
        let spans = Highlighter::builtin().shared_spans(c.language, preview, &look.syntax, 0);
        let preview_text = if spans.is_empty() {
            rich(preview.to_owned(), Vec::new())
        } else {
            El::rich_shared(preview.to_owned(), spans)
        }
        .font(look.code_font)
        .color(look.code_text)
        .by_line()
        .wrap_anywhere()
        .wrap_greedy()
        .selectable(true);
        col()
            .key("body")
            .role("code")
            .dir(Direction::Ltr)
            .w_full()
            .child(
                col()
                    .key("scroll")
                    .w_full()
                    .scroll_x()
                    .child(col().key("pad").px(12.0).py(12.0).child(preview_text)),
            )
    } else {
        card.key("body").border(0.0, Color::TRANSPARENT).radius(0.0)
    };

    let mut frame = col()
        .key(format!("code-{}", c.index))
        .w_full()
        .min_w(0.0)
        .radius(look.radius)
        .clip_rounded(look.radius)
        .fill(look.fill)
        .border(1.0, look.border)
        .child(head)
        .child(el().key("rule").w_full().h(1.0).fill(look.border))
        .child(body);

    if long {
        let fold_label = if expanded {
            "Show less".to_owned()
        } else {
            format!("Show all {total_lines} lines")
        };
        let toggle_id = block_id;
        let fold_body = row()
            .key("code-more")
            .help(if expanded {
                "Fold long code block"
            } else {
                "Expand full code block"
            })
            .w_full()
            .h(30.0)
            .min_w(24.0)
            .px(14.0)
            .items_center()
            .justify_center()
            .hover_fill(look.hover)
            .cursor(Cursor::Pointer)
            .hit()
            .focus_ring(
                look.focus_ring_width,
                look.focus_ring_offset,
                look.focus_ring_color,
            )
            .child(
                text(fold_label.clone())
                    .font(look.button_font)
                    .color(look.muted)
                    .truncate()
                    .fluid(),
            );
        let fold_btn = headless::Button::new(fold_body)
            .label(fold_label)
            .expanded(expanded)
            .press_on_return(true)
            .on_press(move |st: &mut DesktopState, _: &mut Tx| {
                if !st.code_expanded.remove(&toggle_id) {
                    st.code_expanded.insert(toggle_id.clone());
                }
            })
            .build();
        frame = frame
            .child(el().key("fold-rule").w_full().h(1.0).fill(look.border))
            .child(fold_btn);
    }

    frame
}

#[cfg(test)]
thread_local! {
    /// Lowest stack pointer observed inside `pocket_markdown` / its helpers during T-81 stack probe tests.
    static PROBE_MIN_SP: std::cell::Cell<usize> = const { std::cell::Cell::new(usize::MAX) };
}

#[cfg(test)]
#[inline(never)]
fn record_probe_sp() {
    let marker = 0usize;
    let sp = std::hint::black_box(&marker as *const usize as usize);
    PROBE_MIN_SP.with(|c| {
        if sp < c.get() {
            c.set(sp);
        }
    });
}

/// Heap-allocated [`Markdown`] builder whose `#[inline(never)]` single-step methods prevent
/// debug builds from reserving a separate ~4 KiB `Markdown` stack slot per chained call
/// (T-81 / X-182).
struct BoxedMd(Box<Markdown>);

impl BoxedMd {
    #[inline(never)]
    fn new(src: &str, citations: bool) -> Self {
        #[cfg(test)]
        record_probe_sp();
        let text = if citations {
            link_citations(src).0
        } else {
            src.to_owned()
        };
        Self(Box::new(Markdown::new(text)))
    }

    #[inline(never)]
    fn selectable(self, on: bool) -> Self {
        #[cfg(test)]
        record_probe_sp();
        Self(Box::new((*self.0).selectable(on)))
    }

    #[inline(never)]
    fn wrap_anywhere(self, on: bool) -> Self {
        #[cfg(test)]
        record_probe_sp();
        Self(Box::new((*self.0).wrap_anywhere(on)))
    }

    #[inline(never)]
    fn scroll_wide(self, on: bool) -> Self {
        #[cfg(test)]
        record_probe_sp();
        Self(Box::new((*self.0).scroll_wide(on)))
    }

    #[inline(never)]
    fn windowed(self, on: bool) -> Self {
        #[cfg(test)]
        record_probe_sp();
        Self(Box::new((*self.0).windowed(on)))
    }

    #[inline(never)]
    fn link_targets(self, targets_ctx: MdCtx) -> Self {
        #[cfg(test)]
        record_probe_sp();
        Self(Box::new((*self.0).link_targets(move |url| {
            targets_ctx.handles(&resolve_link(url, targets_ctx.base.as_deref()))
        })))
    }

    #[inline(never)]
    fn on_link_tx(self, press_ctx: MdCtx) -> Self {
        #[cfg(test)]
        record_probe_sp();
        Self(Box::new((*self.0).on_link_tx(
            move |st: &mut DesktopState, url: &str, tx: &mut Tx| {
                open_link(&press_ctx, st, url, tx);
            },
        )))
    }

    #[inline(never)]
    fn on_link_key(self, ctx: &MdCtx) -> Self {
        #[cfg(test)]
        record_probe_sp();
        Self(Box::new((*self.0).on_link_key((
            ctx.handler_key,
            ctx.base.as_deref(),
            ctx.on_open_file.is_some(),
            ctx.on_open_session.is_some(),
            ctx.on_jump_entry.is_some(),
        ))))
    }

    #[inline(never)]
    fn link_help(self) -> Self {
        #[cfg(test)]
        record_probe_sp();
        Self(Box::new((*self.0).link_help(link_help)))
    }

    #[inline(never)]
    fn link_help_key(self) -> Self {
        #[cfg(test)]
        record_probe_sp();
        Self(Box::new((*self.0).link_help_key(0u8)))
    }

    #[inline(never)]
    fn code_frame(self, look: CodeLook, code_state: CodeBarState) -> Self {
        #[cfg(test)]
        record_probe_sp();
        Self(Box::new((*self.0).code_frame(move |card, c| {
            code_frame(look, &code_state, card, c)
        })))
    }

    #[inline(never)]
    fn diff_frame(self, ctx: &MdCtx, width: f32, k: &Kit) -> Self {
        let k = k.clone();
        let state = ctx.code_state.clone();
        let font = ctx.look.code_font;
        let split = width >= 520.0 && ctx.diff_layout.is_split(width);
        Self(Box::new((*self.0).diff_frame(move |card, frame| {
            diff::render(card, frame, &state, split, font, &k)
        })))
    }

    #[inline(never)]
    fn pictures(self, pictures: &pictures::Pictures, k: &Kit) -> Self {
        Self(Box::new(pictures.add_to(*self.0, k)))
    }

    #[inline(never)]
    fn code_frame_key(self, code_key: (CodeLook, u64)) -> Self {
        #[cfg(test)]
        record_probe_sp();
        Self(Box::new((*self.0).code_frame_key(code_key)))
    }

    #[inline(never)]
    fn code_link(self, link: Color) -> Self {
        #[cfg(test)]
        record_probe_sp();
        Self(Box::new((*self.0).code_link(link, |code| {
            looks_like_path(code, false).then(|| format!("{FILE_SCHEME}{code}"))
        })))
    }

    #[inline(never)]
    fn bare_file_links(self) -> Self {
        Self(Box::new((*self.0).text_links((), bare_file_links)))
    }

    #[inline(never)]
    fn disable_inline_math(self) -> Self {
        #[cfg(test)]
        record_probe_sp();
        Self(Box::new((*self.0).inline_math_renderer(|_, _| None)))
    }

    #[inline(never)]
    fn disable_block_math(self) -> Self {
        #[cfg(test)]
        record_probe_sp();
        Self(Box::new((*self.0).math_renderer(|_, _| None)))
    }

    #[inline(never)]
    fn style(self, style: &MarkdownStyle) -> Self {
        #[cfg(test)]
        record_probe_sp();
        Self(Box::new((*self.0).style(MarkdownStyle::clone(style))))
    }

    #[inline(never)]
    fn key(self, key: String) -> Self {
        #[cfg(test)]
        record_probe_sp();
        Self(Box::new((*self.0).key(key)))
    }

    #[inline(never)]
    fn streaming(self, on: bool) -> Self {
        #[cfg(test)]
        record_probe_sp();
        Self(Box::new((*self.0).streaming(on)))
    }

    #[inline(never)]
    fn build(self, k: &Kit) -> El {
        #[cfg(test)]
        record_probe_sp();
        (*self.0).build(k)
    }

    #[allow(dead_code)]
    #[inline(never)]
    fn into_inner(self) -> Markdown {
        #[cfg(test)]
        record_probe_sp();
        *self.0
    }
}

/// Builds a heap-allocated [`Markdown`] with the app's links, code bar, wide-content scrolling,
/// and math rule so callers do not keep a ~4 KiB [`Markdown`] by value on the stack.
#[inline(never)]
fn pocket_markdown_boxed(src: &str, ctx: &MdCtx) -> BoxedMd {
    #[cfg(test)]
    record_probe_sp();
    let look = ctx.look;
    let code_state = ctx.code_state.clone();
    let code_key = (look, code_state.key_hash());
    let mut md = BoxedMd::new(src, ctx.citations)
        .selectable(true)
        .wrap_anywhere(true)
        .scroll_wide(true)
        .windowed(src.len() > 2048)
        .link_targets(ctx.clone())
        .on_link_tx(ctx.clone())
        .on_link_key(ctx)
        .link_help()
        .link_help_key()
        .code_frame(look, code_state)
        .code_frame_key(code_key);
    if ctx.on_open_file.is_some() {
        md = md.code_link(look.link);
        if ctx.base.is_none() {
            md = md.bare_file_links();
        }
    }
    if !ctx.math_inline && may_have_math(src) {
        md = md.disable_inline_math().disable_block_math();
    }
    if let Some(style) = &ctx.style {
        md = md.style(style);
    }
    md
}

/// Server Markdown with the app's links, code bar, wide-content scrolling and math rule.
/// Add a key and call `.build(k)`.
#[allow(dead_code)]
pub fn pocket_markdown(src: &str, ctx: &MdCtx) -> Markdown {
    pocket_markdown_boxed(src, ctx).into_inner()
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
    let mut ctx = MdCtx::new(k)
        .math(diagrams_on(s))
        .handler_key(conv)
        .on_open_session(|st, id, _| open_session_link(st, id));
    ctx.diff_layout = s.app.diff_layout;
    ctx.code_state.copied_block = s
        .code_copied
        .as_ref()
        .filter(|(_, until)| s.now_secs < *until)
        .map(|(id, _)| id.clone());
    if !s.code_expanded.is_empty() {
        ctx.code_state.expanded_blocks = Some(Rc::new(s.code_expanded.clone()));
    }
    let Some(conv) = conv else {
        return ctx;
    };
    ctx.citations(true)
        .on_open_file(move |st, path, line, _| st.open_file_in_viewer(conv, path, line))
        .on_jump_entry(move |st, id, _| {
            if st.app.active_session != Some(conv) {
                st.select_session(conv);
            }
            st.jump_to_transcript_entry(conv, id);
        })
}

/// Opens the session that a `/s/<id>` link names, when this server has it.
fn open_session_link(st: &mut DesktopState, id: &str) {
    match id.parse::<ConversationId>() {
        Ok(id) if st.app.session_by_id(id).is_some() => {
            st.close_assistant();
            st.select_session(id);
        }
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
    let mut ctx = md_ctx(s, conv, k);
    ctx.pictures = pictures::pictures(src, s, conv);
    if conv.is_some() {
        let body = crate::theme_kit::conversation_font(s, k);
        ctx.look.code_font = crate::theme_kit::conversation_code_font(body, k);
        let style = MarkdownStyle::from_kit(&k.with_text_scale(body.size / 14.0))
            .body_font(body)
            .code_block_font(ctx.look.code_font)
            .inline_code_font(crate::theme_kit::CODE_SCALE, 400.0);
        ctx.style = Some(Rc::new(style));
    }
    PocketMd::new(src, ctx)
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
        if let Some(key) = &self.key {
            ctx.code_state.scope = key.clone();
        }
        let has_diagram = may_have_diagram(self.src);
        let has_table = may_have_table(self.src);
        let has_diff = !self.streaming.unwrap_or(false)
            && (self.src.contains("@@ ")
                || self.src.contains("Binary files ")
                || self.src.contains("GIT binary patch"));
        let width = (has_diagram || has_table || has_diff)
            .then(|| self.key.as_deref().and_then(column_width))
            .flatten();
        ctx = ctx.apply_layout_style(
            k,
            has_diagram.then_some(width).flatten(),
            has_table.then_some(width).flatten(),
            has_table,
        );
        let mut md = pocket_markdown_boxed(self.src, &ctx);
        if let Some(pictures) = &ctx.pictures {
            md = md.pictures(pictures, k);
        }
        if has_diff {
            md = md.diff_frame(&ctx, width.unwrap_or_default(), k);
        }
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

/// Whether `src` can hold a GFM Markdown table.
fn may_have_table(src: &str) -> bool {
    src.contains('|') && src.contains('-')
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
    let target = match resolve_link(url, ctx.base.as_deref()) {
        LinkTarget::Web(url) => same_server_widget(&st.app.server_url, &url).unwrap_or(LinkTarget::Web(url)),
        target => target,
    };
    match target {
        LinkTarget::Widget { id, version, session } => {
            if !st.widgets_online() {
                st.app.push_notice("error", "Reconnect to open this widget.");
                return;
            }
            if let Some(session) = session {
                if st.app.session_by_id(session).is_none() {
                    st.app.push_notice("error", format!("Session {session} is not on this server."));
                    return;
                }
                st.select_session(session);
            }
            st.open_widget(id, version);
        }
        LinkTarget::Web(url) => {
            if let Err(err) = tx.open_url(&url) {
                st.app
                    .push_notice("error", format!("Could not open the link: {err:?}"));
            }
        }
        LinkTarget::RefusedUserInfo(raw_url) => {
            st.app.push_typed_notice(
                "info",
                "This link has a user name or password in it. Copy it if you trust it.",
                pp_state::UiNoticeAction::CopyText { text: raw_url },
            );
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
        LinkTarget::RefusedUserInfo(_) => Some(
            "This link has a user name or password in it. Copy it if you trust it.".into(),
        ),
        LinkTarget::File {
            path,
            line: Some(line),
        } => Some(format!("Open {path} at line {line}")),
        LinkTarget::File { path, line: None } => Some(format!("Open {path}")),
        LinkTarget::Session(id) => Some(format!("Open session {id}")),
        LinkTarget::Widget { id, .. } => Some(format!("Open widget {id}")),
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

    mod file_links;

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
    fn widget_links_stay_on_the_same_server_and_keep_the_version() {
        let server = "https://pocket.example";
        let target = LinkTarget::Widget { id: "thg_1".into(), version: Some(2), session: Some(3) };
        let path = "/?widget=thg_1&session=3&version=2";
        assert_eq!(resolve_link(path, None), target);
        assert_eq!(same_server_widget(server, &format!("{server}{path}")), Some(target));
        for other in ["http://pocket.example", "https://pocket.example:8443", "https://other.test", "https://x@pocket.example"] {
            assert_eq!(same_server_widget(server, &format!("{other}{path}")), None);
        }
        for query in ["widget=x&version=0", "widget=x&widget=y", "widget=..%2f", "widget=x&token=x"] {
            assert_eq!(widget_target(query), None);
        }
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
        let path = "/home/user/Development/a-very-long-folder-name-without-spaces/and-another-long-one/file_name.rs";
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
        assert_eq!(rt.state.highlighted_entry_id, Some(12));
        assert_eq!(rt.state.pending_scroll_to_entry, Some((101, 12)));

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
        press_link(&mut rt, "#pocket-entry-1");
        assert_eq!(rt.state.highlighted_entry_id, Some(1));
        assert_eq!(rt.state.scroll_to_entry_id, Some(1));
        press_link(&mut rt, "#pocket-entry-7");
        assert_eq!(rt.state.highlighted_entry_id, Some(7));
        assert_eq!(rt.state.pending_scroll_to_entry, Some((101, 7)));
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
        assert_eq!(
            resolve_link("https://user@example.com/", None),
            LinkTarget::RefusedUserInfo("https://user@example.com/".to_owned()),
            "userinfo URL must be refused with Copy notice (X-235)"
        );
    }

    // ---- T-27: X-97, X-30, P-101, X-66 ----

    #[test]
    #[cfg_attr(
        target_os = "macos",
        ignore = "X-97: Rune paint keep mismatch on macOS, upstream (issues/RUNE-UPSTREAM.md row 6)"
    )]
    fn t27_x97_three_markdown_tables_emit_no_paint_keep_mismatch() {
        // Exact wide 5-column table structure from SW-A (entry 56, `b3`) repeated 3 times,
        // plus prose and a mermaid diagram like entry 56 so every width/scroll transition
        // from SW-A is exercised.
        let table = |n: usize| {
            format!(
                "### Breakpoint Matrix {n}\n\n\
                 | Breakpoint | Width | Sidebar | Inspector | Expected Layout |\n\
                 | --- | ---: | --- | --- | --- |\n\
                 | Desktop Wide {n} | 1920px | Expanded (280px) | Open (460px) | Comfortable 3-column layout with generous transcript margins |\n\
                 | Laptop Standard {n} | 1280px | Expanded (260px) | Collapsible | Clean 2-column or compact 3-column with wrapped badges |\n\
                 | Narrow Window {n} | 900px | Collapsible rail | Overlay / Compact | Zero clipped buttons in topbar, composer, or status line |\n"
            )
        };
        // Put each of the 3 tables in its own `< 2048`-byte assistant entry (so `windowed` stays
        // `false`, matching SW-A/SW-C/SW-D entry 56), followed by 30 filler entries below so
        // `primary-scroll` (`stick_bottom: true`) places the mounted tables offscreen above the
        // viewport while viewport/inspector/sidebar widths change.
        let mut st = reply_state(&format!(
            "## Visual Parity & Layout Stress Test\n\n\
             > **Design goal:** Every transcript bubble, code block, table cell, and thinking summary must stay inside its column bounds.\n\n\
             {}\n\n\
             ```mermaid\nflowchart LR\n    A[Server] --> B[Stream]\n    B --> C[State]\n```\n",
            table(1),
        ));
        {
            let room = st.app.rooms.get_mut(&101).expect("demo room 101");
            for (eid, md) in [(2u64, table(2)), (3u64, table(3))] {
                room.entries.insert(
                    eid,
                    ClientEntry::Assistant {
                        id: eid,
                        blocks: vec![ClientBlock::Text { text: md }],
                        stop_reason: Some("stop".into()),
                        error: None,
                        model: None,
                        provider: None,
                        at: None,
                        partial: None,
                    },
                );
                room.order.push(eid);
            }
            for eid in 4u64..=30 {
                room.entries.insert(
                    eid,
                    ClientEntry::Assistant {
                        id: eid,
                        blocks: vec![ClientBlock::Text {
                            text: format!(
                                "Follow-up entry {eid}: Enough prose below the tables to push them \
                                 well above the viewport in `primary-scroll` while keeping each \
                                 table entry under the 2048-byte windowing threshold."
                            ),
                        }],
                        stop_reason: Some("stop".into()),
                        error: None,
                        model: None,
                        provider: None,
                        at: None,
                        partial: None,
                    },
                );
                room.order.push(eid);
            }
            room.entries_rev = room.entries_rev.wrapping_add(1);
        }
        let mut rt = Runtime::new(
            st,
            crate::ui::render_root,
            (1280.0, 800.0),
            Env::new(true, 1.0),
        );
        rt.set_paint_keep_strict(true);
        for font in rune_theme_opencode::FONTS {
            rt.add_static_font(font);
        }
        let (sans, mono) = rune_theme_opencode::FAMILIES;
        rt.set_font_families(sans, mono);
        rt.frame(0.0);
        rt.frame(0.5);
        let dt = 1.0 / 60.0;
        let step_frames = |rt: &mut Runtime<DesktopState>, n: usize| {
            for _ in 0..n {
                rt.frame(dt);
            }
        };
        // Every table must sit inside a stationary table frame with a stable keyed `"scroll"`
        // viewport (not the unkeyed `b3/#0` scroll_wide fallback whose cells inherit stale state).
        let els = rt.elements();
        let keyed_table_scrollers = els
            .iter()
            .filter(|e| {
                !e.exiting
                    && e.scroll_axes[0]
                    && e.key.as_deref() == Some("scroll")
                    && e.path.contains("-md-")
            })
            .count();
        assert!(
            keyed_table_scrollers >= 3,
            "all 3 Markdown tables must use a stable keyed `scroll` viewport (found {keyed_table_scrollers})"
        );
        // Tables are currently offscreen above the viewport (`stick_bottom: true` at bottom of 30 entries).
        // Shift `primary-col` horizontally (`ddx != 0`, `pinh.dy` unchanged!) by resizing between wide
        // viewports where `primary-col` stays at `max_w(860.0)` and by adjusting `sidebar_pane` width.
        for &(w, h) in &[
            (1400.0, 800.0),
            (1600.0, 800.0),
            (1920.0, 1080.0),
            (1280.0, 800.0),
        ] {
            rt.set_viewport((w, h), 1.0);
            step_frames(&mut rt, 4);
        }
        for step in 1..=6 {
            let w = 260.0 + (step as f32) * 12.0;
            rt.update(move |st, _| st.sidebar_pane.set_width(w));
            step_frames(&mut rt, 3);
        }
        // Shift offscreen tables vertically (`ddy != 0`, `pinh.dy` unchanged!) by prepending an entry
        // after releasing stick_bottom slightly.
        rt.wheel(640.0, 400.0, 40.0);
        step_frames(&mut rt, 8);
        rt.update(|st, _| {
            let room = st.app.rooms.get_mut(&101).unwrap();
            room.entries.insert(
                0,
                ClientEntry::Assistant {
                    id: 0,
                    blocks: vec![ClientBlock::Text {
                        text:
                            "Prepended entry to shift offscreen tables vertically.\n\nSecond line."
                                .into(),
                    }],
                    stop_reason: Some("stop".into()),
                    error: None,
                    model: None,
                    provider: None,
                    at: None,
                    partial: None,
                },
            );
            room.order.insert(0, 0);
            room.entries_rev = room.entries_rev.wrapping_add(1);
        });
        step_frames(&mut rt, 6);
        rt.update(|st, _| st.app.sidebar_folded = true);
        step_frames(&mut rt, 10);
        rt.update(|st, _| st.app.sidebar_folded = false);
        step_frames(&mut rt, 10);
        rt.update(|st, _| st.app.inspector = InspectorTab::Changes);
        step_frames(&mut rt, 10);
        rt.update(|st, _| st.app.inspector = InspectorTab::None);
        step_frames(&mut rt, 10);
        for &(w, h) in &[(900.0, 700.0), (800.0, 600.0), (1280.0, 800.0)] {
            rt.set_viewport((w, h), 1.0);
            step_frames(&mut rt, 6);
        }
        // Scroll all the way up so tables are visible onscreen, then shift horizontally and vertically.
        rt.update(|_, tx| {
            tx.release_stick_bottom("primary-scroll");
            tx.scroll_to_instant("primary-scroll", 0.0, 0.0);
        });
        step_frames(&mut rt, 10);
        for &(w, h) in &[(1400.0, 800.0), (1600.0, 800.0), (1280.0, 800.0)] {
            rt.set_viewport((w, h), 1.0);
            step_frames(&mut rt, 6);
        }
        rt.update(|st, _| st.app.sidebar_folded = true);
        step_frames(&mut rt, 10);
        rt.update(|st, _| st.app.sidebar_folded = false);
        step_frames(&mut rt, 10);
        rt.update(|st, _| st.app.inspector = InspectorTab::Changes);
        step_frames(&mut rt, 10);
        for &(w, h) in &[(900.0, 700.0), (1280.0, 800.0)] {
            rt.set_viewport((w, h), 1.0);
            step_frames(&mut rt, 6);
        }
        assert_eq!(
            rt.paint_keep_mismatches(),
            0,
            "Markdown tables must produce 0 paint keep mismatches"
        );
    }

    fn press_element_by_label(rt: &mut Runtime<DesktopState>, label: &str) {
        let btn = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.label.as_deref() == Some(label))
            .unwrap_or_else(|| panic!("no element with label {label:?}"));
        let (x, y) = (
            btn.rect[0] + btn.rect[2] / 2.0,
            btn.rect[1] + btn.rect[3] / 2.0,
        );
        rt.pointer_move(x, y);
        rt.frame(1.0 / 60.0);
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.5);
    }

    #[test]
    fn conversation_size_applies_to_both_speakers_not_chrome() {
        use crate::text_flow::check::assert_no_horizontal_overflow;
        for width in [420.0, 1440.0] {
            let mut st = reply_state("A short answer");
            st.app.sidebar_folded = true;
            let room = st.app.rooms.get_mut(&101).unwrap();
            room.entries.insert(2, t100_user_entry(2, "A question"));
            room.order.insert(0, 2);
            let mut rt = run_app(st, (width, 860.0));
            for (i, size) in [10.0, 15.5, 32.0].into_iter().enumerate() {
                rt.update(|s, _| s.app.font_size = size);
                rt.frame(2.0 + i as f64);
                rt.frame(2.5 + i as f64);
                let k = build_kit_cached_for_state(&rt.state);
                assert_eq!(k.ty.body.size, 14.0);
                assert_eq!(k.ty.ui.size, 13.0);
                for label in ["A short answer", "A question"] {
                    let e = rt
                        .elements()
                        .into_iter()
                        .find(|e| !e.exiting && e.text.as_deref() == Some(label))
                        .unwrap_or_else(|| panic!("missing {label} at {width}/{size}"));
                    assert_eq!(e.text_style.unwrap().size, size, "{label} at {width}");
                }
                assert_no_horizontal_overflow(&rt, "primary-md-", "scaled answer");
                assert_no_horizontal_overflow(&rt, "primary-user-", "scaled question");
                let prefs = rt.state.to_local_prefs();
                let mut restored = DesktopState::new_with_demo(None, None, true);
                restored.hydrate_from_prefs(prefs);
                assert_eq!(restored.app.font_size, size);
            }
        }
    }

    #[test]
    fn diff_fence_numbers_hunks_and_keeps_copy_and_source() {
        const PATCH: &str = "--- a/src/lib.rs\n+++ b/src/lib.rs\n@@ -1 +1 @@\n-before\n+after\n@@ -12 +12 @@ more\n-left\n+right";
        for (width, lang) in [(440.0, "patch"), (1620.0, "diff")] {
            let mut st = reply_state(&format!("```{lang}\n{PATCH}\n```"));
            st.app.sidebar_folded = true;
            st.app.column_width = pp_state::ColumnWidth::Full;
            let inspector_files = st.diff_state.files().to_vec();
            let mut rt = run_app(st, (width, 900.0));
            let board = rune::clipboard::memory();
            rt.use_clipboard(&board);
            let shown = |rt: &Runtime<DesktopState>, label: &str| {
                rt.elements()
                    .iter()
                    .any(|e| !e.exiting && e.text.as_deref() == Some(label))
            };
            for label in [
                "src/lib.rs",
                "@@ -1 +1 @@",
                "@@ -12 +12 @@ more",
                "12",
                "after",
            ] {
                assert!(shown(&rt, label), "missing {label:?} at {width}");
            }
            crate::text_flow::check::assert_no_horizontal_overflow(
                &rt,
                "diff-fence-",
                "reply diff",
            );
            press_element_by_label(&mut rt, "Copy patch");
            assert_eq!(board.text().as_deref().map(String::as_str), Some(PATCH));
            press_element_by_label(&mut rt, "Code for this diff");
            assert!(!shown(&rt, "src/lib.rs"));
            press_element_by_label(&mut rt, "Diff comparison");
            assert!(shown(&rt, "src/lib.rs"));
            assert_eq!(rt.state.diff_state.files(), inspector_files);
        }
    }

    #[test]
    fn diff_fence_fragments_and_incomplete_hunks_stay_colored_source() {
        for raw in ["-before\n+after", "@@ -1,2 +1,2 @@\n-before\n+after"] {
            let st = reply_state(&format!("```diff\n{raw}\n```"));
            let rt = run_app(st, (940.0, 620.0));
            assert!(
                rt.elements()
                    .iter()
                    .any(|e| e.text.as_deref().is_some_and(|s| s.contains("after")))
            );
            assert!(rt.find("diff-source").is_none());
        }
    }

    #[test]
    fn t27_x30_copy_shows_transient_copied_label_and_no_notice() {
        let code = "fn hello() {\n    println!(\"world\");\n}";
        let mut st = reply_state(&format!("```rust\n{code}\n```\n"));
        st.now_secs = 10.0;
        let mut rt = run_app(st, (1280.0, 800.0));
        let board = rune::clipboard::memory();
        rt.use_clipboard(&board);

        assert!(
            rt.elements()
                .iter()
                .any(|e| !e.exiting && e.text.as_deref() == Some("Copy")),
            "code bar must start with 'Copy'"
        );

        press_element_by_label(&mut rt, "Copy rust code");

        assert_eq!(board.text().as_deref().map(String::as_str), Some(code));
        assert!(
            rt.state.app.notices.is_empty(),
            "code bar Copy must not push a notice: {:?}",
            rt.state.app.notices
        );
        assert!(
            rt.elements()
                .iter()
                .any(|e| !e.exiting && e.text.as_deref() == Some("Copied")),
            "code bar must show 'Copied' immediately after press"
        );

        // Still "Copied" at +0.6 s.
        rt.update(|st, _| {
            st.now_secs = 10.6;
        });
        rt.frame(1.0 / 60.0);
        assert!(
            rt.elements()
                .iter()
                .any(|e| !e.exiting && e.text.as_deref() == Some("Copied")),
            "code bar must stay 'Copied' within 1.2 s"
        );

        // 1.3 s after press -> reverts to "Copy" and drain_events clears the timer.
        rt.update(|st, _| {
            st.now_secs = 11.3;
            let expired = st.drain_events();
            assert!(expired, "drain_events must return true when Copied expires");
        });
        rt.frame(1.0 / 60.0);
        assert!(
            rt.elements()
                .iter()
                .any(|e| !e.exiting && e.text.as_deref() == Some("Copy")),
            "code bar must return to 'Copy' after 1.3 s"
        );
        assert!(
            !rt.elements()
                .iter()
                .any(|e| !e.exiting && e.text.as_deref() == Some("Copied")),
            "'Copied' label must be cleared after 1.3 s"
        );
    }

    #[test]
    fn t27_x30_long_code_block_folds_at_30_lines_and_toggles() {
        let lines_60: Vec<String> = (1..=60)
            .map(|i| format!("let line_{i:02} = {i};"))
            .collect();
        let code_60 = lines_60.join("\n");
        let lines_30: Vec<String> = (1..=30)
            .map(|i| format!("let short_{i:02} = {i};"))
            .collect();
        let code_30 = lines_30.join("\n");
        let md = format!("```rust\n{code_60}\n```\n\n```rust\n{code_30}\n```\n");

        let mut rt = run_app(reply_state(&md), (1280.0, 2200.0));
        let board = rune::clipboard::memory();
        rt.use_clipboard(&board);
        rt.update(|_, tx| {
            tx.release_stick_bottom("primary-scroll");
            tx.scroll_to_instant("primary-scroll", 0.0, 0.0);
        });
        rt.frame(1.0 / 60.0);

        let has_text_part = |rt: &Runtime<DesktopState>, needle: &str| {
            rt.elements()
                .iter()
                .any(|e| !e.exiting && e.text.as_deref().is_some_and(|t| t.contains(needle)))
        };

        // 60-line block starts folded to 30 lines with "Show all 60 lines".
        assert!(
            has_text_part(&rt, "let line_30 = 30;"),
            "line 30 must be visible"
        );
        assert!(
            !has_text_part(&rt, "let line_31 = 31;"),
            "line 31 must be hidden while folded"
        );
        assert!(
            !has_text_part(&rt, "let line_60 = 60;"),
            "line 60 must be hidden while folded"
        );
        assert!(
            has_text_part(&rt, "Show all 60 lines"),
            "folded 60-line block must show 'Show all 60 lines'"
        );
        // 30-line block must NOT fold.
        assert!(
            has_text_part(&rt, "let short_30 = 30;"),
            "30-line block must show all 30 lines"
        );
        assert!(
            !has_text_part(&rt, "Show all 30 lines"),
            "30-line block must not fold"
        );

        // Copy while folded still copies all 60 lines.
        press_element_by_label(&mut rt, "Copy rust code");
        assert_eq!(
            board.text().as_deref().map(String::as_str),
            Some(code_60.as_str())
        );

        // Pressing "Show all 60 lines" expands all 60 lines and changes button to "Show less".
        press_element_by_label(&mut rt, "Show all 60 lines");
        assert!(
            has_text_part(&rt, "let line_60 = 60;"),
            "all 60 lines must be visible after expanding"
        );
        assert!(
            has_text_part(&rt, "Show less"),
            "expanded block must show 'Show less'"
        );

        // Pressing "Show less" folds back to 30 lines.
        press_element_by_label(&mut rt, "Show less");
        assert!(
            !has_text_part(&rt, "let line_60 = 60;"),
            "line 60 must be hidden again after folding"
        );
        assert!(
            has_text_part(&rt, "Show all 60 lines"),
            "re-folded block must show 'Show all 60 lines'"
        );
    }

    #[test]
    fn t27_p101_svg_fence_preview_opens_lightbox_and_html_has_no_preview() {
        let svg = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"64\" height=\"64\"><circle cx=\"32\" cy=\"32\" r=\"24\" fill=\"#e11d48\"/></svg>";
        let html = "<!doctype html><html><body><h1>Hi</h1></body></html>";

        // 1. SVG fence shows "Preview" button and opens ImageLightbox with cached SVG bytes.
        let mut rt_svg = run_app(
            reply_state(&format!("```svg\n{svg}\n```\n")),
            (1280.0, 800.0),
        );
        assert!(
            rt_svg
                .elements()
                .iter()
                .any(|e| !e.exiting && e.text.as_deref() == Some("Preview")),
            "SVG fence must show a Preview button"
        );
        press_element_by_label(&mut rt_svg, "Preview SVG");
        assert_eq!(
            rt_svg.state.overlay,
            Some(crate::app_state::Overlay::ImageLightbox),
            "pressing Preview on an SVG fence must open ImageLightbox"
        );
        let key = rt_svg
            .state
            .lightbox_image_key
            .clone()
            .expect("lightbox_image_key must be set");
        assert!(
            rt_svg.state.decoded_images.contains_key(&key),
            "SVG bytes must be submitted to decoded_images under {key}"
        );
        assert!(
            rt_svg
                .elements()
                .iter()
                .any(|e| !e.exiting && e.text.as_deref() == Some("SVG Preview")),
            "ImageLightbox must display the SVG Preview header"
        );

        // 2. Unmarked fence whose content starts with `<svg ...>` also gets a Preview button.
        let rt_bare_svg = run_app(reply_state(&format!("```\n{svg}\n```\n")), (1280.0, 800.0));
        assert!(
            rt_bare_svg
                .elements()
                .iter()
                .any(|e| !e.exiting && e.label.as_deref() == Some("Preview SVG")),
            "unmarked <svg> fence must also offer Preview"
        );

        // 3. HTML fence must NOT show a broken Preview button (no raw-HTML renderer in Desktop).
        let rt_html = run_app(
            reply_state(&format!("```html\n{html}\n```\n")),
            (1280.0, 800.0),
        );
        assert!(
            !rt_html
                .elements()
                .iter()
                .any(|e| !e.exiting && e.text.as_deref() == Some("Preview")),
            "HTML fence must not offer a Preview button while Desktop lacks an HTML viewer"
        );
    }

    #[test]
    fn t27_x66_four_column_table_in_550pt_column_has_no_overflow() {
        let md = "\
| Column One | Column Two | Column Three | Column Four |\n\
|---|---|---|---|\n\
| alpha-service | beta-component | gamma-pipeline | delta-deployment-target |\n\
| short | medium value here | another longer entry | fourth column value |\n";

        // 1. Direct 550 pt column check.
        DOC.with(|d| *d.borrow_mut() = (md.to_owned(), false));
        fn col550_view(s: &DesktopState, _: &mut Cx<DesktopState>) -> El {
            let k = build_kit_cached_for_state(s);
            let src = DOC.with(|d| d.borrow().0.clone());
            col()
                .key("col-550")
                .w(550.0)
                .child(reply_md(&src, s, Some(101), &k).key("md-550").build(&k))
        }
        let st = DesktopState::new_with_demo(None, None, true);
        let mut rt = Runtime::new(st, col550_view, (600.0, 800.0), Env::new(true, 1.0));
        rt.frame(0.0);
        rt.frame(0.5);
        crate::text_flow::check::assert_no_horizontal_overflow(
            &rt,
            "col-550",
            "X-66 4-column table in 550 pt column",
        );

        // 2. Full app at 1100 pt with Inspector open.
        let mut st_app = reply_state(md);
        st_app.app.inspector = InspectorTab::Changes;
        let rt_app = run_app(st_app, (1100.0, 800.0));
        crate::text_flow::check::assert_no_horizontal_overflow(
            &rt_app,
            "-md-1-0",
            "X-66 4-column table at 1100 pt with inspector open",
        );
    }

    // ---- T-60: X-97 (tables print `paint keep (scroll)` while the transcript scrolls) ----

    /// The reply of sweep SW-G (session 222): 3 Markdown tables, a 60-line code fence and an
    /// SVG fence, as `evidence/SW-G/06e-t27-3tables-tree.json` shows it.
    fn t60_sw_g_reply() -> String {
        let code: String = (2..=59)
            .map(|i| {
                format!(
                    "    let step_{i:02}: f32 = (viewport - column * 0.{}).max(120.0); // line {i} of 60\n",
                    (i + 1) % 9 + 1
                )
            })
            .collect();
        format!(
            "## T-27 Markdown Stress: 3 Tables, 60-line Code, SVG Preview\n\n\
             ### Table 1: Four-Column Matrix (X-66 half-width check)\n\n\
             | Component | Min Width | Scroll Behavior | Verification Target |\n\
             |---|---|---|---|\n\
             | Markdown Table | 550 pt | One keyed frame + H-scroll | Zero overflow at 1100pt w/ inspector |\n\
             | Code Fence | 280 pt | Horizontal scroll + Copy | Folds past 30 lines cleanly |\n\
             | SVG Preview | 240 pt | Lightbox modal preview | Renders vector artwork |\n\
             | Tool Body | 320 pt | Syntax colours + fold | Read & write steps highlighted |\n\n\
             ### Table 2: Wide Six-Column Horizontal Scroll Matrix\n\n\
             | Column One | Column Two | Column Three | Column Four | Column Five | Column Six Extended Notes |\n\
             |---|---|---|---|---|---|\n\
             | alpha-value-01 | beta-configuration | gamma-metric-value | delta-threshold-99 | epsilon-layout-check | Long trailing description to guarantee horizontal scroll overflow inside the single keyed scroll frame |\n\
             | alpha-value-02 | beta-configuration | gamma-metric-value | delta-threshold-42 | epsilon-layout-check | Second row verifying consistent column alignment and zero paint keep warnings |\n\n\
             ### Table 3: Compact Summary\n\n\
             | Metric | Status |\n\
             |---|---|\n\
             | Paint keep warnings | Expected 0 |\n\
             | Copy button feedback | Copied (~1.2s) |\n\n\
             ### 60-Line Rust Code Block\n\n\
             ```rust\npub fn verify_layout_metrics(viewport: f32, column: f32) -> f32 {{\n{code}}}\n```\n\n\
             ### SVG Fence Preview\n\n\
             ```svg\n<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 240 120\" width=\"240\" height=\"120\">\n  \
             <rect x=\"4\" y=\"4\" width=\"232\" height=\"112\" rx=\"12\" fill=\"#1e293b\" stroke=\"#ff7455\" stroke-width=\"3\"/>\n  \
             <circle cx=\"60\" cy=\"60\" r=\"28\" fill=\"#38bdf8\"/>\n  \
             <text x=\"108\" y=\"66\" fill=\"#f8fafc\" font-family=\"sans-serif\" font-size=\"18\">SW-G SVG</text>\n</svg>\n```\n"
        )
    }

    #[test]
    fn t60_x97_scrolling_tables_print_no_paint_keep() {
        let mut st = reply_state(&t60_sw_g_reply());
        {
            let room = st.app.rooms.get_mut(&101).expect("demo room 101");
            for eid in 2u64..=6 {
                room.entries.insert(
                    eid,
                    ClientEntry::Assistant {
                        id: eid,
                        blocks: vec![ClientBlock::Text {
                            text: format!(
                                "Follow-up entry {eid}: an aligned table.\n\n\
                                 | Left | Centre | Right | Notes |\n\
                                 |:---|:---:|---:|---|\n\
                                 | a-{eid} | centre value | 1{eid}.50 | Long notes that wrap inside the cell of an aligned table |\n\
                                 | b-{eid} | c | 2{eid}.75 | Short |\n"
                            ),
                        }],
                        stop_reason: Some("stop".into()),
                        error: None,
                        model: None,
                        provider: None,
                        at: None,
                        partial: None,
                    },
                );
                room.order.push(eid);
            }
            room.entries_rev = room.entries_rev.wrapping_add(1);
        }
        let mut rt = Runtime::new(
            st,
            crate::ui::render_root,
            (1280.0, 800.0),
            Env::new(true, 1.0),
        );
        // Strict: a mismatch panics with the path of the cell (`RUNE_PAINT_KEEP_STRICT=1`).
        rt.set_paint_keep_strict(true);
        for font in rune_theme_opencode::FONTS {
            rt.add_static_font(font);
        }
        let (sans, mono) = rune_theme_opencode::FAMILIES;
        rt.set_font_families(sans, mono);
        rt.frame(0.0);
        rt.frame(0.5);
        let dt = 1.0 / 60.0;
        let step = |rt: &mut Runtime<DesktopState>, n: usize| {
            for _ in 0..n {
                rt.frame(dt);
            }
        };
        rt.update(|_, tx| {
            tx.release_stick_bottom("primary-scroll");
            tx.scroll_to_instant("primary-scroll", 0.0, 0.0);
        });
        step(&mut rt, 10);
        // A person scrolls the transcript with the wheel, the pointer over the tables: down
        // through all 3 tables, then back up, in small and large steps.
        let (x, y) = (700.0, 420.0);
        rt.pointer_move(x, y);
        step(&mut rt, 2);
        for dy in [40.0, 40.0, 120.0, 40.0, 200.0, 40.0, 40.0, 120.0] {
            rt.wheel(x, y, dy);
            step(&mut rt, 6);
        }
        for dy in [-40.0, -120.0, -40.0, -200.0, -40.0, -120.0, -40.0, -400.0] {
            rt.wheel(x, y, dy);
            step(&mut rt, 6);
        }
        // Mouse-wheel notches that glide over frames (fractional scroll offsets), as a real wheel.
        for n in [1.0f32, 1.0, 1.0, -1.0, -1.0, -1.0, 1.0, 1.0] {
            let mut ev = rune::WheelEvent::new(0.0, n * 120.0).at(x, y);
            ev.notch = true;
            ev.ticks = Some(n);
            rt.wheel_event(ev);
            step(&mut rt, 9);
        }
        // Sideways on each table, then the transcript again.
        let tables: Vec<[f32; 4]> = rt
            .elements()
            .iter()
            .filter(|e| !e.exiting && e.key.as_deref() == Some("scroll") && e.path.contains("-md-"))
            .map(|e| e.rect)
            .collect();
        for r in tables {
            let (cx, cy) = (r[0] + r[2] * 0.5, (r[1] + r[3] * 0.5).clamp(80.0, 640.0));
            rt.pointer_move(cx, cy);
            for dx in [-60.0, -200.0, 60.0, 200.0] {
                rt.wheel_xy(cx, cy, dx, 0.0);
                step(&mut rt, 4);
            }
        }
        for dy in [60.0, 60.0, -60.0, -60.0] {
            rt.wheel(x, y, dy);
            step(&mut rt, 6);
        }
        assert_eq!(
            rt.paint_keep_mismatches(),
            0,
            "scrolling a reply with 3 Markdown tables must print no `paint keep` warning"
        );
    }

    // ---- T-60: SG-02 (the SVG Preview draws `<text>`) ----

    #[test]
    fn t60_sg02_svg_preview_swaps_in_the_drawing_with_text() {
        let svg = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"120\" height=\"40\"><text x=\"8\" y=\"28\" font-family=\"sans-serif\" font-size=\"20\">Label</text></svg>";
        let mut rt = run_app(
            reply_state(&format!("```svg\n{svg}\n```\n")),
            (1280.0, 800.0),
        );
        press_element_by_label(&mut rt, "Preview SVG");
        let key = rt
            .state
            .lightbox_image_key
            .clone()
            .expect("lightbox_image_key must be set");
        // The shapes show at once (T-27); the drawing with the app fonts comes from a job.
        assert!(rt.state.decoded_images.contains_key(&key));
        let mut polls = 0;
        while !rt.state.svg_raster_drawn(&key) {
            polls += 1;
            assert!(polls < 2000, "the SVG text job must finish");
            std::thread::sleep(std::time::Duration::from_millis(5));
            rt.update(|st, _| {
                st.finish_svg_rasters();
            });
        }
        let img = rt
            .state
            .decoded_images
            .get(&key)
            .expect("the drawing with text");
        assert_eq!(img.wait().ok(), Some([240, 80]));
        let drawn = img.id();
        // Preview again: no second job, and the drawing with text stays.
        rt.update(|st, _| st.overlay = None);
        rt.frame(0.5);
        press_element_by_label(&mut rt, "Preview SVG");
        assert!(rt.state.svg_raster_drawn(&key));
        assert!(!rt.state.finish_svg_rasters(), "no second job");
        assert_eq!(
            rt.state.decoded_images.get(&key).map(|i| i.id()),
            Some(drawn)
        );
    }

    // ---- T-81: X-182 (stack headroom of `pocket_markdown` and `PocketMd::build`) ----

    /// Upper bound on combined stack bytes from the caller of `PocketMd::build` down to
    /// `pocket_markdown` and its leaf builder steps (T-81 / X-182). Before the fix this was
    /// ~157 KiB in debug builds (`PocketMd::build` 56,912 B + `pocket_markdown` 100,176 B).
    const POCKET_MD_STACK_MAX_BYTES: usize = 48 * 1024;

    #[inline(never)]
    fn probe_pocket_md_build(src: &str, k: &Kit) -> usize {
        let base_marker = 0usize;
        let base_sp = std::hint::black_box(&base_marker as *const usize as usize);
        PROBE_MIN_SP.with(|c| c.set(usize::MAX));
        let ctx = MdCtx::new(k)
            .math(false)
            .citations(true)
            .on_open_file(|_, _, _, _| {})
            .on_open_session(|_, _, _| {})
            .on_jump_entry(|_, _, _| {});
        let _el = PocketMd::new(src, ctx)
            .key("t81-probe")
            .streaming(false)
            .selectable(true)
            .wrap_anywhere(true)
            .windowed(false)
            .build(k);
        let min_sp = PROBE_MIN_SP.with(|c| c.get());
        assert_ne!(min_sp, usize::MAX, "stack probe must run during PocketMd::build");
        base_sp.abs_diff(min_sp)
    }

    #[test]
    fn t81_x182_markdown_builder_stack_usage_is_bounded() {
        let st = DesktopState::new_with_demo(None, None, true);
        let k = build_kit_cached_for_state(&st);
        let src = "See [src: e#1] and `src/main.rs` and $x + y$:\n\n| A | B |\n|---|---|\n| 1 | 2 |\n\n```rust\nfn main() {}\n```\n";
        let used = probe_pocket_md_build(src, &k);
        eprintln!(
            "t81_x182_markdown_builder_stack_usage_is_bounded: used={used} B (limit {POCKET_MD_STACK_MAX_BYTES} B)"
        );
        assert!(
            used <= POCKET_MD_STACK_MAX_BYTES,
            "PocketMd::build + pocket_markdown used {used} B of stack \
             (limit {POCKET_MD_STACK_MAX_BYTES} B, see T-81 / X-182)"
        );
    }

    #[test]
    fn t81_x182_pocket_md_preserves_options_links_and_code_bar() {
        let src = "Check [src: e#7], `src/lib.rs`, [session](/s/42), and $a+b$:\n\n```rust\nfn demo() {}\n```\n";
        let mut rt = runtime(src, false, |s, _| {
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
                .on_jump_entry(|_, id, _| {
                    CALLS.with(|c| c.borrow_mut().push(format!("entry {id}")))
                });
            col().key("t81-wrap").w(360.0).child(
                PocketMd::new(&src, ctx)
                    .key("t81-md")
                    .streaming(false)
                    .selectable(true)
                    .wrap_anywhere(true)
                    .windowed(false)
                    .build(&k),
            )
        });
        assert!(
            rt.elements()
                .iter()
                .any(|e| e.key.as_deref() == Some("t81-md")),
            "PocketMd::key must apply to the built root element"
        );
        assert!(
            rt.elements()
                .iter()
                .any(|e| e.key.as_deref() == Some("copy")),
            "PocketMd::build must preserve the code bar Copy button"
        );
        press_link(&mut rt, "#pocket-entry-7");
        press_link(&mut rt, "pocket-file:src/lib.rs");
        press_link(&mut rt, "/s/42");
        assert_eq!(
            calls(),
            vec![
                "entry 7".to_owned(),
                "file src/lib.rs None".to_owned(),
                "session 42".to_owned(),
            ]
        );
    }

    // ---- T-100: X-235, X-228 ----

    fn t100_reply_state_with_cmds(
        md: &str,
    ) -> (
        DesktopState,
        tokio::sync::mpsc::UnboundedReceiver<crate::worker::BackendCommand>,
    ) {
        let (cmd_tx, cmd_rx) = tokio::sync::mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(cmd_tx), None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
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
        (st, cmd_rx)
    }

    fn t100_drain_cmds(
        rx: &mut tokio::sync::mpsc::UnboundedReceiver<crate::worker::BackendCommand>,
    ) -> Vec<crate::worker::BackendCommand> {
        let mut out = Vec::new();
        while let Ok(cmd) = rx.try_recv() {
            out.push(cmd);
        }
        out
    }

    fn t100_history_page_around(
        around: u64,
        entries: Vec<ClientEntry>,
    ) -> pp_protocol::types::HistoryPageResponse {
        let mut page = pp_protocol::types::HistoryPageResponse {
            entries,
            has_more: false,
            next_before: None,
            extra: std::collections::HashMap::new(),
        };
        pp_state::tag_history_page(&mut page, None, Some(around));
        page
    }

    fn t100_user_entry(id: u64, text: &str) -> ClientEntry {
        ClientEntry::User {
            id,
            text: text.to_owned(),
            images: 0,
            from: None,
            files: None,
            presentation: None,
            at: Some(1_700_000_000_000 + id * 1_000),
        }
    }

    #[inline(never)]
    fn t100_x235_click_and_copy_in_app() {
        let src = "See [UserPass](https://user:pass@example.com/secret-md), \
                   [Phish](https://good.com@evil.com/login), \
                   [Safe](https://example.com/ok), \
                   [Mail](mailto:alice@example.com), and \
                   [Bad](javascript:alert(1)).";
        let mut rt = run_app(reply_state(src), (1280.0, 800.0));
        let board = rune::clipboard::memory();
        rt.use_clipboard(&board);

        assert!(
            rt.find("javascript:alert(1)").is_none(),
            "other refused links must stay plain text"
        );

        press_link(&mut rt, "https://user:pass@example.com/secret-md");
        assert!(
            rt.take_url_requests().is_empty(),
            "Markdown link with user:pass@ must not open in the browser"
        );
        let notice = rt
            .state
            .app
            .front_notice(None)
            .expect("pressing a userinfo link must show a notice");
        assert_eq!(notice.level, "info", "notice must be a quiet info toast");
        assert_eq!(
            notice.message,
            "This link has a user name or password in it. Copy it if you trust it."
        );

        rt.frame(1.5);
        crate::text_flow::check::assert_no_horizontal_overflow(
            &rt,
            "notices-overlay",
            "t100_x235 notice",
        );

        let copy_btn = rt
            .elements()
            .iter()
            .find(|e| !e.exiting && e.role == "button" && e.label.as_deref() == Some("Copy"))
            .expect("notice must render a Copy button")
            .clone();
        assert!(copy_btn.focusable, "Copy button must be keyboard focusable");
        assert!(
            copy_btn.rect[2] >= 24.0 && copy_btn.rect[3] >= 24.0,
            "Copy button hit target must be >= 24x24: {:?}",
            copy_btn.rect
        );
        let copy_key = copy_btn.key.clone().expect("Copy button must have a key");
        rt.click(&copy_key);
        rt.frame(2.0);
        assert_eq!(
            board.text().as_deref().map(String::as_str),
            Some("https://user:pass@example.com/secret-md"),
            "Copy action must put the refused link text on the clipboard"
        );
        assert!(
            rt.take_url_requests().is_empty(),
            "Copy action must not open the link in the browser"
        );

        // Phishing-form link (`good.com@evil.com`): refused with notice and keyboard-activatable Copy.
        press_link(&mut rt, "https://good.com@evil.com/login");
        assert!(
            rt.take_url_requests().is_empty(),
            "phishing userinfo link must not open in the browser"
        );
        rt.frame(2.5);
        let phish_copy_key = rt
            .elements()
            .iter()
            .find(|e| !e.exiting && e.role == "button" && e.label.as_deref() == Some("Copy"))
            .and_then(|e| e.key.clone())
            .expect("phishing notice must render a Copy button");
        let mut clock = 2.6;
        let mut reached = false;
        for _ in 0..120 {
            rt.key(rune::KeyEvent {
                key: rune::Key::Tab,
                mods: rune::Mods::NONE,
            });
            clock += 0.05;
            rt.frame(clock);
            if rt.presented_focus_key() == Some(phish_copy_key.as_str()) {
                reached = true;
                break;
            }
        }
        assert!(
            reached,
            "notice Copy button must be reachable via Tab (last focus: {:?})",
            rt.presented_focus_key()
        );
        rt.key(rune::KeyEvent {
            key: rune::Key::Enter,
            mods: rune::Mods::NONE,
        });
        clock += 0.05;
        rt.frame(clock);
        assert_eq!(
            board.text().as_deref().map(String::as_str),
            Some("https://good.com@evil.com/login"),
            "Enter on focused Copy button must copy the link text"
        );

        // Safe web and mailto links still open normally.
        press_link(&mut rt, "https://example.com/ok");
        assert_eq!(rt.take_url_requests(), ["https://example.com/ok"]);
        press_link(&mut rt, "mailto:alice@example.com");
        assert_eq!(rt.take_url_requests(), ["mailto:alice@example.com"]);
    }

    #[test]
    fn t100_x235_markdown_userinfo_link_does_not_open_and_offers_copy() {
        for refused in [
            "https://user:pass@example.com/secret-md",
            "https://user@example.com/x",
            "https://:pass@example.com/x",
            "https://good.com@evil.com/login",
            "http://user:pass@example.com/x",
        ] {
            assert_eq!(
                crate::links::parse_markdown_web_url(refused),
                None,
                "parse_markdown_web_url must refuse userinfo link {refused:?}"
            );
        }
        for allowed in [
            "https://example.com/ok",
            "https://example.com/path/@handle",
            "mailto:alice@example.com",
        ] {
            assert!(
                crate::links::parse_markdown_web_url(allowed).is_some(),
                "parse_markdown_web_url must allow {allowed:?}"
            );
        }
        t100_x235_click_and_copy_in_app();
    }

    #[inline(never)]
    fn t100_x228_inline_entry_link_loads_history_and_highlights() {
        let (st, mut cmd_rx) =
            t100_reply_state_with_cmds("See [earlier turn](e#3) for details.");
        let mut rt = run_app(st, (1280.0, 800.0));
        let _ = t100_drain_cmds(&mut cmd_rx);

        press_link(&mut rt, "e#3");

        assert_eq!(
            rt.state.highlighted_entry_id,
            Some(3),
            "inline e#3 citation must highlight entry 3"
        );
        assert_eq!(
            rt.state.scroll_to_entry_id, None,
            "unloaded e#3 must wait for HistoryLoaded before setting scroll_to_entry_id"
        );
        let cmds = t100_drain_cmds(&mut cmd_rx);
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                crate::worker::BackendCommand::LoadEarlierHistory {
                    id: 101,
                    before: None,
                    around: Some(3),
                    until: None,
                }
            )),
            "unloaded inline e#3 must request LoadEarlierHistory around 3, got {cmds:?}"
        );

        rt.update(|st, _| {
            st.apply_backend_event(crate::worker::BackendEvent::Server(
                pp_protocol::types::ServerEvent::HistoryLoaded {
                    conversation_id: 101,
                    page: t100_history_page_around(
                        3,
                        vec![t100_user_entry(3, "Historical turn 3")],
                    ),
                },
            ));
        });
        assert_eq!(
            rt.state.scroll_to_entry_id,
            Some(3),
            "HistoryLoaded containing entry 3 must set scroll_to_entry_id"
        );
        rt.frame(2.0);
        let hist_rect = crate::text_flow::check::rect_of(&rt, "primary-entry-3");
        assert!(
            hist_rect[2] > 0.0 && hist_rect[3] > 0.0,
            "loaded history entry primary-entry-3 must mount with non-zero rect: {hist_rect:?}"
        );
    }

    #[inline(never)]
    fn t100_x228_compaction_citation_loaded_and_unloaded() {
        let (mut st, mut cmd_rx) = t100_reply_state_with_cmds("Latest reply.");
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
        let _ = t100_drain_cmds(&mut cmd_rx);

        // Already-loaded entry 1: highlights and scrolls immediately without fetching history.
        press_link(&mut rt, "#pocket-entry-1");
        assert_eq!(rt.state.highlighted_entry_id, Some(1));
        assert_eq!(rt.state.scroll_to_entry_id, Some(1));
        let cmds = t100_drain_cmds(&mut cmd_rx);
        assert!(
            !cmds.iter().any(|c| matches!(
                c,
                crate::worker::BackendCommand::LoadEarlierHistory { .. }
            )),
            "already-loaded e#1 must not fetch history, got {cmds:?}"
        );

        // Unloaded historical entry 7: highlights, requests history around 7, scrolls once loaded.
        press_link(&mut rt, "#pocket-entry-7");
        assert_eq!(rt.state.highlighted_entry_id, Some(7));
        assert_eq!(rt.state.scroll_to_entry_id, None);
        let cmds = t100_drain_cmds(&mut cmd_rx);
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                crate::worker::BackendCommand::LoadEarlierHistory {
                    id: 101,
                    before: None,
                    around: Some(7),
                    until: None,
                }
            )),
            "unloaded [src: e#7] citation must request LoadEarlierHistory around 7, got {cmds:?}"
        );

        rt.update(|st, _| {
            st.apply_backend_event(crate::worker::BackendEvent::Server(
                pp_protocol::types::ServerEvent::HistoryLoaded {
                    conversation_id: 101,
                    page: t100_history_page_around(
                        7,
                        vec![t100_user_entry(7, "Clipped historical entry 7")],
                    ),
                },
            ));
        });
        assert_eq!(rt.state.scroll_to_entry_id, Some(7));
        rt.frame(2.5);
        let hist_rect = crate::text_flow::check::rect_of(&rt, "primary-entry-7");
        assert!(
            hist_rect[2] > 0.0 && hist_rect[3] > 0.0,
            "loaded history entry primary-entry-7 must mount with non-zero rect: {hist_rect:?}"
        );
    }

    #[test]
    fn t100_x228_citation_loads_history_and_highlights() {
        t100_x228_inline_entry_link_loads_history_and_highlights();
        t100_x228_compaction_citation_loaded_and_unloaded();
    }

    #[inline(never)]
    fn a11y25_sm06_check_code_copy_in_code_frame() {
        let code = "fn answer() -> u32 {\n    42\n}";
        let mut st = reply_state(&format!("Here is the fix:\n\n```rust\n{code}\n```\n"));
        st.app.demo_mode = false;
        st.now_secs = 20.0;
        let ring_color = crate::theme_kit::build_kit_cached_for_state(&st).c.border_focus;

        let mut rt = run_app(st, (1280.0, 800.0));
        let board = rune::clipboard::memory();
        rt.use_clipboard(&board);

        let copy_el = rt
            .elements()
            .into_iter()
            .find(|e| {
                !e.exiting
                    && e.key.as_deref() == Some("copy")
                    && e.label.as_deref() == Some("Copy rust code")
            })
            .expect("SM-06: fenced code block must render a `copy` button");
        assert_eq!(copy_el.role, "button", "SM-06: code `copy` must be role=button");
        assert!(
            copy_el.focusable,
            "SM-06: code block `copy` button in code_frame must be focusable (Tab stop)"
        );
        assert!(
            copy_el.target[2] >= 24.0 && copy_el.target[3] >= 24.0,
            "SM-06: code `copy` must be >= 24x24 pt, got {}x{}",
            copy_el.target[2],
            copy_el.target[3]
        );

        let mut clock = 1.0;
        let mut steps = 0usize;
        let mut reached = false;
        for step in 1..=400 {
            rt.key(rune::KeyEvent {
                key: rune::Key::Tab,
                mods: rune::Mods::NONE,
            });
            clock += 0.05;
            rt.frame(clock);
            if rt.presented_focus_key() == Some("copy") {
                steps = step;
                reached = true;
                break;
            }
        }
        eprintln!(
            "a11y25_sm06_code_copy_focusable_in_code_frame: reached `copy` in {steps} Tab steps"
        );
        assert!(
            reached,
            "SM-06: Tab must reach code block `copy` button within 400 steps (last focus: {:?})",
            rt.presented_focus_key()
        );

        clock += 0.25;
        let snap = rt.frame_snapshot(clock);
        let has_ring = snap.snapshot.commands.iter().any(|cmd| {
            matches!(
                cmd,
                rune::PaintCommand::Outline {
                    width,
                    offset,
                    color,
                    ..
                } if (*width - 2.0).abs() < 0.05
                    && (*offset - 2.0).abs() < 0.05
                    && (color.r - ring_color.r).abs() < 0.02
                    && (color.g - ring_color.g).abs() < 0.02
                    && (color.b - ring_color.b).abs() < 0.02
            )
        });
        assert!(
            has_ring,
            "SM-06: focused code block `copy` button must paint the kit focus ring"
        );

        // Press Return to copy the code block.
        rt.key(rune::KeyEvent {
            key: rune::Key::Enter,
            mods: rune::Mods::NONE,
        });
        clock += 0.05;
        rt.frame(clock);
        assert_eq!(
            board.text().as_deref().map(String::as_str),
            Some(code),
            "SM-06: Return on focused code `copy` must copy code to clipboard"
        );

        // Confirm zero LabelInNameMismatch or other audit issues on `copy` even in Copied state.
        let bad: Vec<String> = rt
            .a11y_audit()
            .into_iter()
            .filter(|i| i.key.as_deref() == Some("copy"))
            .map(|i| format!("{i:?}"))
            .collect();
        assert!(
            bad.is_empty(),
            "SM-06: code `copy` button must have zero a11y audit issues after copying, got {bad:#?}"
        );
    }

    #[test]
    fn a11y25_sm06_code_copy_focusable_in_code_frame() {
        a11y25_sm06_check_code_copy_in_code_frame();
    }

    fn a11y26_has_kit_ring(
        rt: &mut Runtime<DesktopState>,
        clock: f64,
        ring_color: Color,
    ) -> bool {
        let snap = rt.frame_snapshot(clock);
        snap.snapshot.commands.iter().any(|cmd| {
            matches!(
                cmd,
                rune::PaintCommand::Outline {
                    width,
                    offset,
                    color,
                    ..
                } if (*width - 2.0).abs() < 0.05
                    && (*offset - 2.0).abs() < 0.05
                    && (color.r - ring_color.r).abs() < 0.02
                    && (color.g - ring_color.g).abs() < 0.02
                    && (color.b - ring_color.b).abs() < 0.02
            )
        })
    }

    fn a11y26_tab_to_key(
        rt: &mut Runtime<DesktopState>,
        target_key: &str,
        clock: &mut f64,
        test_name: &str,
    ) {
        let mut steps = 0usize;
        let mut reached = false;
        for step in 1..=400 {
            rt.key(rune::KeyEvent {
                key: rune::Key::Tab,
                mods: rune::Mods::NONE,
            });
            *clock += 0.05;
            rt.frame(*clock);
            if rt.presented_focus_key() == Some(target_key) {
                steps = step;
                reached = true;
                break;
            }
        }
        eprintln!("{test_name}: reached `{target_key}` in {steps} Tab steps");
        assert!(
            reached,
            "X-331: Tab must reach `{target_key}` within 400 steps (last focus: {:?})",
            rt.presented_focus_key()
        );
    }

    #[inline(never)]
    fn a11y26_x331_check_svg_preview_button() {
        let svg = "<svg viewBox=\"0 0 16 16\"><circle cx=\"8\" cy=\"8\" r=\"6\"/></svg>";
        let mut st = reply_state(&format!("Diagram:\n\n```svg\n{svg}\n```\n"));
        st.app.demo_mode = false;
        let ring_color = crate::theme_kit::build_kit_cached_for_state(&st).c.border_focus;

        let mut rt = run_app(st, (1280.0, 800.0));
        let preview_el = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some("preview"))
            .expect("X-331: SVG code block must render a `preview` button");
        assert_eq!(
            preview_el.role, "button",
            "X-331: `preview` must be role=button"
        );
        assert!(
            preview_el.focusable,
            "X-331: `preview` must be focusable (Tab stop)"
        );
        let name = preview_el
            .accessible_name
            .or(preview_el.label)
            .unwrap_or_default();
        assert!(
            name.starts_with("Preview"),
            "X-331: `preview` name must start with visible text `Preview`, got {name:?}"
        );
        assert!(
            preview_el.target[2] >= 24.0 && preview_el.target[3] >= 24.0,
            "X-331: `preview` must be >= 24x24 pt, got {}x{}",
            preview_el.target[2],
            preview_el.target[3]
        );
        let bad: Vec<String> = rt
            .a11y_audit()
            .into_iter()
            .filter(|i| i.key.as_deref() == Some("preview"))
            .map(|i| format!("{i:?}"))
            .collect();
        assert!(
            bad.is_empty(),
            "X-331: `preview` must have zero a11y audit issues, got {bad:#?}"
        );

        let mut clock = 1.0;
        a11y26_tab_to_key(
            &mut rt,
            "preview",
            &mut clock,
            "a11y26_x331_code_preview_and_more_are_keyboard_buttons",
        );
        clock += 0.25;
        assert!(
            a11y26_has_kit_ring(&mut rt, clock, ring_color),
            "X-331: focused `preview` button must paint the kit focus ring"
        );

        // Return opens the SVG lightbox.
        rt.key(rune::KeyEvent {
            key: rune::Key::Enter,
            mods: rune::Mods::NONE,
        });
        clock += 0.05;
        rt.frame(clock);
        assert_eq!(
            rt.state.overlay,
            Some(Overlay::ImageLightbox),
            "X-331: Return on `preview` must open ImageLightbox"
        );

        // Close lightbox via its close button and test Space activation as well.
        rt.click("modal-close-SVG Preview");
        for _ in 0..4 {
            clock += 0.25;
            rt.frame(clock);
        }
        assert_eq!(
            rt.state.overlay, None,
            "X-331: closing SVG Preview lightbox must clear overlay"
        );
        if rt.presented_focus_key() != Some("preview") {
            a11y26_tab_to_key(
                &mut rt,
                "preview",
                &mut clock,
                "a11y26_x331_code_preview_space",
            );
        }
        rt.key(rune::KeyEvent {
            key: rune::Key::Text(" ".into()),
            mods: rune::Mods::NONE,
        });
        clock += 0.05;
        rt.frame(clock);
        assert_eq!(
            rt.state.overlay,
            Some(Overlay::ImageLightbox),
            "X-331: Space on `preview` must open ImageLightbox"
        );
    }

    #[inline(never)]
    fn a11y26_x331_check_code_more_button() {
        let mut lines = String::new();
        for i in 1..=(CODE_FOLD_LINES + 8) {
            lines.push_str(&format!("let v_{i} = {i};\n"));
        }
        let mut st = reply_state(&format!("Long snippet:\n\n```rust\n{lines}```\n"));
        st.app.demo_mode = false;
        let ring_color = crate::theme_kit::build_kit_cached_for_state(&st).c.border_focus;

        let mut rt = run_app(st, (1280.0, 800.0));
        let more_el = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some("code-more"))
            .expect("X-331: long code block must render a `code-more` toggle");
        assert_eq!(
            more_el.role, "button",
            "X-331: `code-more` must be role=button"
        );
        assert!(
            more_el.focusable,
            "X-331: `code-more` must be focusable (Tab stop)"
        );
        assert_eq!(
            more_el.expanded,
            Some(false),
            "X-331: folded `code-more` must expose expanded=false"
        );
        let name = more_el
            .accessible_name
            .or(more_el.label)
            .unwrap_or_default();
        assert!(
            name.starts_with("Show all"),
            "X-331: folded `code-more` name must start with `Show all`, got {name:?}"
        );
        assert!(
            more_el.target[2] >= 24.0 && more_el.target[3] >= 24.0,
            "X-331: `code-more` must be >= 24x24 pt, got {}x{}",
            more_el.target[2],
            more_el.target[3]
        );
        let bad: Vec<String> = rt
            .a11y_audit()
            .into_iter()
            .filter(|i| i.key.as_deref() == Some("code-more"))
            .map(|i| format!("{i:?}"))
            .collect();
        assert!(
            bad.is_empty(),
            "X-331: folded `code-more` must have zero a11y audit issues, got {bad:#?}"
        );

        let mut clock = 1.0;
        a11y26_tab_to_key(
            &mut rt,
            "code-more",
            &mut clock,
            "a11y26_x331_code_more_button",
        );
        clock += 0.25;
        assert!(
            a11y26_has_kit_ring(&mut rt, clock, ring_color),
            "X-331: focused `code-more` button must paint the kit focus ring"
        );

        // Return expands the code block and flips expanded to true.
        rt.key(rune::KeyEvent {
            key: rune::Key::Enter,
            mods: rune::Mods::NONE,
        });
        clock += 0.05;
        rt.frame(clock);
        assert!(
            !rt.state.code_expanded.is_empty(),
            "X-331: Return on `code-more` must expand the long code block"
        );
        let expanded_el = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some("code-more"))
            .expect("X-331: expanded `code-more` must remain rendered");
        assert_eq!(
            expanded_el.expanded,
            Some(true),
            "X-331: expanded `code-more` must expose expanded=true"
        );
        let expanded_name = expanded_el
            .accessible_name
            .or(expanded_el.label)
            .unwrap_or_default();
        assert!(
            expanded_name.starts_with("Show less"),
            "X-331: expanded `code-more` name must start with `Show less`, got {expanded_name:?}"
        );

        // Space collapses the code block back to folded.
        rt.key(rune::KeyEvent {
            key: rune::Key::Text(" ".into()),
            mods: rune::Mods::NONE,
        });
        clock += 0.05;
        rt.frame(clock);
        assert!(
            rt.state.code_expanded.is_empty(),
            "X-331: Space on `code-more` must fold the code block back"
        );
        let refolded_el = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some("code-more"))
            .expect("X-331: refolded `code-more` must remain rendered");
        assert_eq!(
            refolded_el.expanded,
            Some(false),
            "X-331: refolded `code-more` must expose expanded=false"
        );
    }

    #[test]
    fn a11y26_x331_code_preview_and_more_are_keyboard_buttons() {
        a11y26_x331_check_svg_preview_button();
        a11y26_x331_check_code_more_button();
    }
}
