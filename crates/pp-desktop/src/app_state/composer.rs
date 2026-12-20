//! Composer: submit, drafts, uploads, and insert.

use std::collections::HashMap;
use std::ops::{Deref, DerefMut, Range};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use pp_protocol::PocketClient;
use pp_protocol::types::{Attachment, ConversationId, TypingPlace};
use pp_state::{AppAction, SendMode};
use rune::{ClipboardContent, TextEdit};

use crate::worker::{BackendCommand, infer_mime_from_path};

use super::history::{PersonScope, PromptHistoryStore, SessionScope};
use super::{DesktopState, PendingAttachment};

mod inline;
pub(crate) use inline::{inline_quotes, quoted_line};

/// A pasted text longer than this many lines becomes a placeholder (`web/composer-drafts.js:11`).
pub const PASTE_LINES: usize = 20;

/// A pasted text longer than this many characters becomes a placeholder (`web/composer-drafts.js:12`).
pub const PASTE_CHARS: usize = 2000;

/// Minimum interval between repeated typing pings for the same session and place (`web/people-state.js:187`).
pub const TYPING_THROTTLE_SECS: f64 = 3.0;

/// A whole long-paste placeholder token found inside a composer draft.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PasteToken {
    pub start: usize,
    pub end: usize,
    pub n: u64,
}

/// Counts lines the same way as web `value.replace(/\n$/, "").split("\n").length`.
pub fn paste_line_count(value: &str) -> usize {
    let trimmed = value
        .strip_suffix("\r\n")
        .or_else(|| value.strip_suffix('\n'))
        .unwrap_or(value);
    trimmed.split('\n').count()
}

/// `true` when `value` exceeds the long-paste line or character threshold (`PASTE_LINES` / `PASTE_CHARS`).
pub fn is_long_paste(value: &str) -> bool {
    paste_line_count(value) > PASTE_LINES || value.chars().count() > PASTE_CHARS
}

/// Formats the web-parity placeholder label (`web/composer-drafts.js:16-20`).
pub fn paste_label(n: u64, value: &str) -> String {
    let lines = paste_line_count(value);
    if lines > 1 {
        format!("[Pasted text #{n} · {lines} lines]")
    } else {
        format!("[Pasted text #{n} · {} characters]", value.chars().count())
    }
}

/// Finds every whole `[Pasted text #n · N (lines|characters)]` token whose `n` exists in `pastes`
/// (`web/composer-drafts.js:22-26`).
pub fn paste_tokens(text: &str, pastes: &HashMap<u64, String>) -> Vec<PasteToken> {
    const PREFIX: &str = "[Pasted text #";
    const MID: &str = " · ";
    const SUFFIX_LINES: &str = " lines]";
    const SUFFIX_CHARS: &str = " characters]";

    let mut tokens = Vec::new();
    let mut cursor = 0;
    while let Some(rel) = text[cursor..].find(PREFIX) {
        let start = cursor + rel;
        let after_prefix = start + PREFIX.len();
        let rest = &text[after_prefix..];
        let n_digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        if n_digits == 0 {
            cursor = after_prefix;
            continue;
        }
        let Ok(n) = rest[..n_digits].parse::<u64>() else {
            cursor = after_prefix;
            continue;
        };
        let after_n = &rest[n_digits..];
        let Some(after_mid) = after_n.strip_prefix(MID) else {
            cursor = after_prefix;
            continue;
        };
        let count_digits = after_mid.bytes().take_while(u8::is_ascii_digit).count();
        if count_digits == 0 {
            cursor = after_prefix;
            continue;
        }
        let after_count = &after_mid[count_digits..];
        let suffix_len = if after_count.starts_with(SUFFIX_LINES) {
            SUFFIX_LINES.len()
        } else if after_count.starts_with(SUFFIX_CHARS) {
            SUFFIX_CHARS.len()
        } else {
            cursor = after_prefix;
            continue;
        };
        let end = after_prefix + n_digits + MID.len() + count_digits + suffix_len;
        if pastes.contains_key(&n) {
            tokens.push(PasteToken { start, end, n });
            cursor = end;
        } else {
            cursor = after_prefix;
        }
    }
    tokens
}

/// Finds paste numbers whose placeholder was edited/broken so it no longer forms a whole token
/// (`web/composer-drafts.js:28-38`).
pub fn broken_pastes(text: &str, pastes: &HashMap<u64, String>) -> Vec<u64> {
    const NEEDLE: &str = "Pasted text #";

    let whole = paste_tokens(text, pastes);
    let mut broken = Vec::new();
    let mut cursor = 0;
    while let Some(rel) = text[cursor..].find(NEEDLE) {
        let idx = cursor + rel;
        let after = idx + NEEDLE.len();
        let rest = &text[after..];
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        if digits > 0
            && let Ok(n) = rest[..digits].parse::<u64>()
            && pastes.contains_key(&n)
            && !whole.iter().any(|t| idx > t.start && idx < t.end)
        {
            broken.push(n);
        }
        cursor = after;
    }
    broken
}

/// Replaces every whole placeholder token in `text` with its stored pasted text; broken tokens
/// remain verbatim as typed (`web/composer-drafts.js:182-184`).
pub fn expand_pastes(text: &str, pastes: &HashMap<u64, String>) -> String {
    let tokens = paste_tokens(text, pastes);
    if tokens.is_empty() {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for tok in tokens {
        out.push_str(&text[last..tok.start]);
        if let Some(full) = pastes.get(&tok.n) {
            out.push_str(full);
        } else {
            out.push_str(&text[tok.start..tok.end]);
        }
        last = tok.end;
    }
    out.push_str(&text[last..]);
    out
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct TypingSent {
    conv_id: ConversationId,
    place: Option<TypingPlace>,
    at_secs: f64,
}

type DraftTexts = HashMap<ConversationId, String>;
type DraftQuotes = HashMap<ConversationId, Vec<Range<usize>>>;

#[derive(Debug, Default)]
struct Draft {
    text: String,
    quotes: Vec<Range<usize>>,
}

impl Draft {
    fn from_prefs(
        texts: DraftTexts,
        mut quotes: DraftQuotes,
    ) -> impl Iterator<Item = (ConversationId, Self)> {
        texts.into_iter().filter_map(move |(id, text)| {
            if text.is_empty() {
                return None;
            }
            let mut ranges = quotes.remove(&id).unwrap_or_default();
            let mut last = 0;
            ranges.retain(|r| {
                if r.start < last || !inline::whole_block(&text, r) {
                    return false;
                }
                last = r.end;
                true
            });
            Some((
                id,
                Self {
                    text,
                    quotes: ranges,
                },
            ))
        })
    }

    fn export(&self, id: ConversationId, (texts, quotes): &mut (DraftTexts, DraftQuotes)) {
        texts.insert(id, self.text.clone());
        if !self.quotes.is_empty() {
            quotes.insert(id, self.quotes.clone());
        }
    }
}

/// Per-server, per-person, per-conversation drafts with one-time legacy migration.
#[derive(Debug, Default)]
pub struct ScopedDrafts {
    entries: HashMap<SessionScope, Draft>,
    legacy_pending: HashMap<ConversationId, Draft>,
}

impl ScopedDrafts {
    fn migrate_legacy_once(&mut self, person: &PersonScope) -> bool {
        if self.legacy_pending.is_empty() {
            return false;
        }
        for (id, draft) in self.legacy_pending.drain() {
            self.entries.entry(person.session(id)).or_insert(draft);
        }
        true
    }

    fn get(&self, scope: &SessionScope) -> &str {
        self.entries.get(scope).map_or("", |draft| &draft.text)
    }

    fn set(&mut self, scope: SessionScope, text: String, quotes: Vec<Range<usize>>) {
        if text.is_empty() {
            self.entries.remove(&scope);
        } else {
            self.entries.insert(scope, Draft { text, quotes });
        }
    }

    pub(super) fn export(&self) -> HashMap<PersonScope, (DraftTexts, DraftQuotes)> {
        let mut out = HashMap::new();
        for (scope, draft) in &self.entries {
            draft.export(
                scope.conversation_id,
                out.entry(scope.person_scope()).or_default(),
            );
        }
        out
    }

    pub(super) fn import(&mut self, person: &PersonScope, texts: DraftTexts, quotes: DraftQuotes) {
        for (id, draft) in Draft::from_prefs(texts, quotes) {
            self.entries.entry(person.session(id)).or_insert(draft);
        }
    }
}

#[derive(Debug, Default)]
pub struct ComposerInputState {
    pastes: HashMap<ConversationId, HashMap<u64, String>>,
    last_typing: Option<TypingSent>,
    next_pasted_image_seq: u64,
    drafts: ScopedDrafts,
    history: PromptHistoryStore,
    pub(crate) marked_quote: Option<usize>,
}

impl ComposerInputState {
    pub(super) fn load_legacy_drafts(&mut self, texts: DraftTexts, quotes: DraftQuotes) {
        self.drafts.legacy_pending = Draft::from_prefs(texts, quotes).collect();
    }

    pub(crate) fn drafts(&self) -> &ScopedDrafts {
        &self.drafts
    }

    pub(crate) fn drafts_mut(&mut self) -> &mut ScopedDrafts {
        &mut self.drafts
    }

    pub(crate) fn history(&self) -> &PromptHistoryStore {
        &self.history
    }

    pub(crate) fn history_mut(&mut self) -> &mut PromptHistoryStore {
        &mut self.history
    }
    /// Stored long-paste entries for session `id`, if any.
    pub fn pastes_of(&self, id: ConversationId) -> Option<&HashMap<u64, String>> {
        self.pastes.get(&id)
    }

    /// Stores a long paste for session `id` and returns `(n, label)`.
    pub fn store_paste(&mut self, id: ConversationId, value: String) -> (u64, String) {
        let entry = self.pastes.entry(id).or_default();
        let n = entry.keys().copied().max().unwrap_or(0).saturating_add(1);
        let label = paste_label(n, &value);
        entry.insert(n, value);
        (n, label)
    }

    /// Expands all whole paste placeholders in `text` using session `id`'s stored pastes.
    pub fn expand(&self, id: ConversationId, text: &str) -> String {
        match self.pastes.get(&id) {
            Some(map) if !map.is_empty() => expand_pastes(text, map),
            _ => text.to_string(),
        }
    }

    /// Clears stored pastes for session `id` after sending.
    pub fn clear_pastes(&mut self, id: ConversationId) {
        self.pastes.remove(&id);
    }

    fn next_image_seq(&mut self) -> u64 {
        self.next_pasted_image_seq = self.next_pasted_image_seq.saturating_add(1);
        self.next_pasted_image_seq
    }
}

/// The composer attachments of each session (P-128).
///
/// It dereferences to the list of the session on screen (see [`SessionAttachments::show`]), so the
/// composer shows and removes only the chips of that session. [`SessionAttachments::iter_mut`]
/// walks the lists of all sessions: a local id is unique, so an upload result finds its chip after
/// a switch to another session.
#[derive(Debug, Default)]
pub struct SessionAttachments {
    lists: HashMap<ConversationId, Vec<PendingAttachment>>,
    shown: Option<ConversationId>,
    loose: Vec<PendingAttachment>,
    /// Local source path for each pending attachment, kept so a failed upload can be retried (P-127).
    source_paths: HashMap<u64, PathBuf>,
}

impl SessionAttachments {
    /// Makes `id` the session whose list the composer shows.
    pub fn show(&mut self, id: Option<ConversationId>) {
        self.shown = id;
        self.loose.clear();
        self.lists.retain(|_, list| !list.is_empty());
    }

    /// The attachments of session `id`.
    pub fn of(&self, id: ConversationId) -> &[PendingAttachment] {
        self.lists.get(&id).map_or(&[], Vec::as_slice)
    }

    /// The attachments of session `id`, to change.
    pub fn of_mut(&mut self, id: ConversationId) -> &mut Vec<PendingAttachment> {
        self.lists.entry(id).or_default()
    }

    /// Drops `local_id` from every session's list and the loose list.
    pub fn remove_everywhere(&mut self, local_id: u64) {
        for list in self.lists.values_mut() {
            list.retain(|a| a.local_id != local_id);
        }
        self.loose.retain(|a| a.local_id != local_id);
        self.lists.retain(|_, list| !list.is_empty());
    }

    /// Every attachment of every session.
    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut PendingAttachment> {
        self.lists
            .values_mut()
            .flatten()
            .chain(self.loose.iter_mut())
    }

    /// Remembers the local path of `local_id` so a failed upload can retry with the same file.
    pub fn set_source_path(&mut self, local_id: u64, path: PathBuf) {
        self.source_paths.insert(local_id, path);
    }

    /// Local source path recorded for `local_id`, if any.
    pub fn source_path(&self, local_id: u64) -> Option<&PathBuf> {
        self.source_paths.get(&local_id)
    }

    /// Drops the recorded source path for `local_id`.
    pub fn remove_source_path(&mut self, local_id: u64) {
        self.source_paths.remove(&local_id);
    }

    /// The uploaded files of each session, for the prefs file (X-62). A file that still uploads
    /// or failed is not kept (web `saveAttached`).
    pub fn uploaded(
        &self,
    ) -> impl Iterator<Item = (ConversationId, &pp_protocol::types::UploadedAttachment)> {
        self.lists.iter().flat_map(|(id, list)| {
            list.iter()
                .filter(|a| !a.uploading && a.error.is_none())
                .filter_map(move |a| a.uploaded.as_ref().map(|u| (*id, u)))
        })
    }
}

impl Deref for SessionAttachments {
    type Target = Vec<PendingAttachment>;

    fn deref(&self) -> &Vec<PendingAttachment> {
        self.shown
            .and_then(|id| self.lists.get(&id))
            .unwrap_or(&self.loose)
    }
}

impl DerefMut for SessionAttachments {
    fn deref_mut(&mut self) -> &mut Vec<PendingAttachment> {
        match self.shown {
            Some(id) => self.lists.entry(id).or_default(),
            None => &mut self.loose,
        }
    }
}

impl<'a> IntoIterator for &'a SessionAttachments {
    type Item = &'a PendingAttachment;
    type IntoIter = std::slice::Iter<'a, PendingAttachment>;

    fn into_iter(self) -> Self::IntoIter {
        self.deref().iter()
    }
}

/// A message on its way to the server (P-121). It stays until the server accepts it, so a
/// failed send can give back its text, quote, and attachments.
#[derive(Debug, Clone)]
pub struct SendingMessage {
    pub conv_id: ConversationId,
    /// Text for failure restore. Inline replies retain their original spacing and placeholders.
    pub text: String,
    pub inline_quotes: Vec<Range<usize>>,
    pub quotes: Vec<(u64, String)>,
    pub attachments: Vec<PendingAttachment>,
    /// What went (words with quote, and file paths): the same message sent again keeps its
    /// request id, so the server finds a first send that did go instead of posting a second.
    pub fingerprint: String,
    /// `true` when sent from PiP's inspector box (X-297): restores into `pip_edit` and `pip_quote`.
    pub from_pip: bool,
    /// The quote that went with a PiP send, so a failure gives it back (`web/pip.js` `giveBackQuote`).
    pub pip_quote: Option<PipQuote>,
}

/// `true` when an uploaded attachment MIME type can render a thumbnail preview
/// (`web/composer-drafts.js` `chipOf`: `/^image\/(?!heic|heif)/`).
pub(crate) fn is_previewable_image_mime(mime: &str) -> bool {
    let lower = mime.trim().to_ascii_lowercase();
    let Some(sub) = lower.strip_prefix("image/") else {
        return false;
    };
    !sub.starts_with("heic") && !sub.starts_with("heif")
}

/// Returns the server upload path of a restored image attachment that has no preview yet (X-191).
pub(crate) fn restored_image_upload_path(att: &PendingAttachment) -> Option<&str> {
    if att.uploading || att.error.is_some() || att.preview_key.is_some() {
        return None;
    }
    let uploaded = att.uploaded.as_ref()?;
    if uploaded.path.is_empty() {
        return None;
    }
    let mime = if att.mime.is_empty() {
        uploaded.mime.as_str()
    } else {
        att.mime.as_str()
    };
    is_previewable_image_mime(mime).then_some(uploaded.path.as_str())
}

/// Cache key (`file:{conv_id}:{path}`) used for a restored attachment thumbnail fetched from the server.
pub(crate) fn restored_attachment_preview_key(conv_id: ConversationId, path: &str) -> String {
    format!("file:{conv_id}:{path}")
}

/// `true` when `edit` names a file with `@` (a file pill, or `@path/with.ext`), as the
/// "Send @files along" strip of the composer.
pub(crate) fn mentions_files(edit: &TextEdit) -> bool {
    if edit.pills().any(|(range, id)| {
        id.starts_with("file:")
            && !quoted_line(edit.text[..range.start].rsplit('\n').next().unwrap_or(""))
    }) {
        return true;
    }
    let mut tokens = edit
        .text
        .lines()
        .filter(|line| !quoted_line(line))
        .flat_map(str::split_whitespace);
    tokens.any(|token| {
        let cleaned = token.trim_matches(|c: char| {
            matches!(
                c,
                '(' | ')' | '[' | ']' | '{' | '}' | ',' | ';' | '"' | '\''
            )
        });
        cleaned.strip_prefix('@').is_some_and(|rest| {
            !rest.is_empty() && !rest.contains('@') && (rest.contains('/') || rest.contains('.'))
        })
    })
}

/// Text selected in one reply, for its Reply pill (P-117, `web/quote-reply.js` `selected`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplySelection {
    pub conv_id: ConversationId,
    pub entry_id: u64,
    /// The key of the quote root that holds the selection (a reply, a step body, a shell card,
    /// or a person's message): the pill joins its modal scope.
    pub anchor: String,
    /// The key of the transcript scroll view: the pill stays inside it.
    pub bounds: String,
    pub text: String,
}

/// The passage over PiP's box (X-289, `web/pip.js` `pipQuote`): it goes quoted before the next
/// message to PiP, with the session it came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PipQuote {
    pub text: String,
    pub session: Option<ConversationId>,
}

/// The longest passage a quote keeps, in characters (`web/quote-text.js` `QUOTE_MAX`).
const QUOTE_MAX: usize = 1500;

/// A passage as quote lines, all of them (P-138, `web/quote-text.js` `quoteLines`).
fn quote_lines(quote: &str) -> String {
    let text = quote.trim().replace("\r\n", "\n").replace('\r', "\n");
    let cut = match text.char_indices().nth(QUOTE_MAX) {
        Some((at, _)) => format!("{}…", text[..at].trim_end()),
        None => text,
    };
    cut.split('\n')
        .map(|l| if l.is_empty() { ">".to_string() } else { format!("> {l}") })
        .collect::<Vec<_>>()
        .join("\n")
}

/// `reply` with each quote first, in order, a quote of its own (`web/quote-text.js` `withQuotes`).
fn with_quotes(quotes: &[(u64, String)], reply: &str) -> String {
    if quotes.is_empty() {
        return reply.to_string();
    }
    let mut parts: Vec<String> = quotes.iter().map(|(_, q)| quote_lines(q)).collect();
    parts.push(reply.to_string());
    parts.join("\n\n").trim_end().to_string()
}

/// Result of starting an async composer slash command (`SetGoal`, `WatchPr`) through the send path.
pub(super) enum SlashSendStart {
    Live(String),
    Demo,
    Refused,
}

impl DesktopState {
    /// Puts `passage` of session `session` in the quote strip over PiP's box, opens PiP, and
    /// focuses its box (X-186, X-289, `web/pip.js` `quotePip`), and drops the selection's Reply
    /// pill.
    pub(crate) fn ask_pip_about(&mut self, passage: &str, session: Option<ConversationId>) {
        self.reply_selection = None;
        let passage = passage.trim();
        if passage.is_empty() {
            return;
        }
        self.pip_quote = Some(Box::new(PipQuote {
            text: passage.to_string(),
            session,
        }));
        self.pip_edit.focused = true;
        if !self.is_pip_shown() {
            self.open_pip();
        }
    }

    /// Takes PiP's quote: `words` with the passage quoted first (`web/quote-text.js`
    /// `withQuote`), and the original quote for `about` and failure restore. `None` without a quote.
    pub(crate) fn take_pip_quote(&mut self, words: &str) -> Option<(String, PipQuote)> {
        let quote = *self.pip_quote.take()?;
        let text = format!("{}\n\n{words}", quote_lines(&quote.text));
        Some((text.trim_end().to_string(), quote))
    }

    /// Queues a local file upload as a pending composer attachment of session `conv_id`.
    pub fn enqueue_attachment_upload(&mut self, conv_id: ConversationId, path: PathBuf) {
        let local_id = self.next_attachment_id;
        self.next_attachment_id = self.next_attachment_id.saturating_add(1);
        let filename = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("attachment")
            .to_string();
        let mime = infer_mime_from_path(&path).to_string();
        let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        self.pending_attachments.set_source_path(local_id, path.clone());
        self.pending_attachments
            .of_mut(conv_id)
            .push(PendingAttachment {
                local_id,
                filename,
                mime,
                size,
                uploading: true,
                error: None,
                uploaded: None,
                preview_key: None,
            });
        self.send_command(BackendCommand::UploadAttachment {
            conv_id,
            local_id,
            path,
        });
    }

    /// Retries a failed attachment upload with its original local file (P-127).
    pub fn retry_attachment_upload(&mut self, conv_id: ConversationId, local_id: u64) -> bool {
        let Some(path) = self.pending_attachments.source_path(local_id).cloned() else {
            return false;
        };
        let Some(att) = self
            .pending_attachments
            .of_mut(conv_id)
            .iter_mut()
            .find(|a| a.local_id == local_id)
        else {
            return false;
        };
        att.uploading = true;
        att.error = None;
        self.send_command(BackendCommand::UploadAttachment {
            conv_id,
            local_id,
            path,
        });
        true
    }

    /// Removes a pending attachment chip and forgets its stored retry path.
    pub fn remove_pending_attachment(&mut self, local_id: u64) {
        self.pending_attachments.remove_everywhere(local_id);
        self.pending_attachments.remove_source_path(local_id);
    }

    /// Binds already-cached server previews for restored image attachments of `conv_id`, and
    /// queues a deduplicated `FetchFileImage` for any restored image whose preview is not loaded
    /// or known-failed yet (X-191).
    pub(crate) fn sync_restored_attachment_previews(&mut self, conv_id: ConversationId) {
        if self.pending_attachments.of(conv_id).is_empty() {
            return;
        }
        let mut to_request = Vec::new();
        for att in self.pending_attachments.of_mut(conv_id) {
            let Some(path) = restored_image_upload_path(att) else {
                continue;
            };
            let key = restored_attachment_preview_key(conv_id, path);
            if let Some(img) = self.decoded_images.get(&key) {
                if img.error().is_none() {
                    att.preview_key = Some(key);
                }
            } else if !self.image_fetch_failed.contains(&key) {
                to_request.push(path.to_string());
            }
        }
        for path in to_request {
            self.request_file_image(conv_id, &path);
        }
    }

    /// Sets `preview_key` on any restored image attachment in `conv_id` whose uploaded server path
    /// matches a `file:{conv_id}:{path}` cache entry that just loaded (X-191).
    pub(crate) fn attach_restored_preview_for_key(&mut self, key: &str) {
        let Some(rest) = key.strip_prefix("file:") else {
            return;
        };
        let Some((cid_s, path)) = rest.split_once(':') else {
            return;
        };
        let Ok(conv_id) = cid_s.parse::<ConversationId>() else {
            return;
        };
        if self.pending_attachments.of(conv_id).is_empty() {
            return;
        }
        if self
            .decoded_images
            .get(key)
            .is_none_or(|img| img.error().is_some())
        {
            return;
        }
        for att in self.pending_attachments.of_mut(conv_id) {
            if restored_image_upload_path(att) == Some(path) {
                att.preview_key = Some(key.to_string());
            }
        }
    }

    /// Handles clipboard paste into the composer input: files and images become attachment
    /// uploads (P-125), long text becomes a `[Pasted text #n · …]` placeholder (P-126), and
    /// ordinary short text returns `false` so Rune performs normal plain-text insertion.
    pub fn handle_composer_paste(
        &mut self,
        conv_id: ConversationId,
        content: &ClipboardContent,
    ) -> bool {
        if self.is_sending(conv_id) {
            return true;
        }
        if !content.files().is_empty() {
            for path in content.files() {
                self.enqueue_attachment_upload(conv_id, path.clone());
            }
            return true;
        }
        if let Some(img) = content.image() {
            let millis = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_millis())
                .unwrap_or(0);
            let seq = self.composer_input.next_image_seq();
            let dir = std::env::temp_dir()
                .join("pi-pocket-pasted")
                .join(format!("{}-{seq}", std::process::id()));
            let path = dir.join(format!("pasted-{millis}.png"));
            if let Err(err) = std::fs::create_dir_all(&dir).and_then(|_| std::fs::write(&path, img.png())) {
                self.app.push_notice("error", format!("Could not save pasted image: {err}"));
            } else {
                self.enqueue_attachment_upload(conv_id, path);
            }
            return true;
        }
        let text = content.text();
        if is_long_paste(text) {
            let (_, label) = self.composer_input.store_paste(conv_id, text.to_string());
            if !inline::write_at_quote(&mut self.composer_edit, &label) {
                self.composer_edit.paste(&label);
            }
        } else if text.is_empty() || !inline::write_at_quote(&mut self.composer_edit, text) {
            return false;
        }
        self.save_current_draft();
        self.autocomplete_idx = 0;
        self.note_composer_typing(conv_id);
        true
    }

    /// Sends a throttled typing indicator (`POST /api/c/:id/typing`, P-049): at most once every
    /// `TYPING_THROTTLE_SECS` (3 s) for the same session and place, and `None` immediately when
    /// stopping.
    pub fn note_typing(&mut self, conv_id: ConversationId, place: Option<TypingPlace>) {
        let now = self.now_secs;
        match place {
            None => {
                let was_active = self
                    .composer_input
                    .last_typing
                    .is_some_and(|prev| prev.conv_id == conv_id && prev.place.is_some());
                if !was_active {
                    return;
                }
                self.composer_input.last_typing = Some(TypingSent {
                    conv_id,
                    place: None,
                    at_secs: now,
                });
                self.send_command(BackendCommand::SendTyping {
                    id: conv_id,
                    place: None,
                });
            }
            Some(_) => {
                let throttled = self.composer_input.last_typing.is_some_and(|prev| {
                    let elapsed = now - prev.at_secs;
                    prev.conv_id == conv_id
                        && prev.place == place
                        && elapsed.is_finite()
                        && (0.0..TYPING_THROTTLE_SECS).contains(&elapsed)
                });
                if throttled {
                    return;
                }
                self.composer_input.last_typing = Some(TypingSent {
                    conv_id,
                    place,
                    at_secs: now,
                });
                self.send_command(BackendCommand::SendTyping { id: conv_id, place });
            }
        }
    }

    /// Updates typing state from the current composer text (`web/composer.js:929`): empty text
    /// or a `/` command clears typing (`None`), otherwise reports `TypingPlace::Pi`.
    pub fn note_composer_typing(&mut self, conv_id: ConversationId) {
        let trimmed = self.composer_edit.text.trim();
        let place = if trimmed.is_empty() || trimmed.starts_with('/') {
            None
        } else {
            Some(TypingPlace::Pi)
        };
        self.note_typing(conv_id, place);
    }

    /// Migrates legacy unscoped drafts (`LocalPrefs::drafts`) once into the current
    /// `(server_origin, person_id)` scope.
    pub fn migrate_legacy_drafts_once(&mut self) -> bool {
        let person = self.current_person_scope();
        self.composer_input.drafts.migrate_legacy_once(&person)
    }

    /// Returns the draft for `conv_id` in the current `(server_origin, person_id)` scope.
    pub fn draft_for(&self, conv_id: ConversationId) -> &str {
        let scope = self.current_session_scope(conv_id);
        self.composer_input.drafts.get(&scope)
    }

    /// Updates the draft for `conv_id` in the current `(server_origin, person_id)` scope,
    /// mirroring into `app.drafts` for current-scope compatibility.
    pub fn set_draft_for(&mut self, conv_id: ConversationId, text: String) {
        let scope = self.current_session_scope(conv_id);
        let label_changed = {
            let prev = self.composer_input.drafts.get(&scope).trim();
            let next = text.trim();
            prev.is_empty() != next.is_empty()
                || (!next.is_empty()
                    && self
                        .app
                        .session_by_id(conv_id)
                        .is_some_and(|s| s.title.as_deref().is_none_or(|t| t.trim().is_empty()))
                    && (prev.contains("[Pasted text #") != next.contains("[Pasted text #")
                        || prev.split_whitespace().count() != next.split_whitespace().count()))
        };
        let quotes = if self.app.active_session == Some(conv_id) && self.composer_edit.text == text
        {
            inline_quotes(&self.composer_edit).collect()
        } else {
            Vec::new()
        };
        self.composer_input.drafts.set(scope, text.clone(), quotes);
        if text.is_empty() {
            self.app.drafts.remove(&conv_id);
        } else {
            self.app.drafts.insert(conv_id, text);
        }
        if label_changed {
            self.app.sessions_rev = self.app.sessions_rev.wrapping_add(1);
        }
    }

    /// Returns the draft for the active session in the current `(server_origin, person_id)` scope.
    pub fn active_draft(&self) -> &str {
        self.app
            .active_session
            .map(|id| self.draft_for(id))
            .unwrap_or("")
    }

    /// Updates the draft for the active session in the current `(server_origin, person_id)` scope.
    pub fn set_active_draft(&mut self, text: String) {
        if let Some(id) = self.app.active_session {
            self.set_draft_for(id, text);
        }
    }

    /// Draft map to write into the unscoped `LocalPrefs::drafts`: the drafts typed before a
    /// `hello` named the person, or the legacy drafts that no `hello` claimed yet. The drafts of a
    /// known person go to `LocalPrefs::scopes` (X-154).
    pub(super) fn drafts_for_prefs(&self) -> (DraftTexts, DraftQuotes) {
        let person = self.current_person_scope();
        let drafts = &self.composer_input.drafts;
        let mut out = (HashMap::new(), HashMap::new());
        if person.person_id.is_empty() {
            for (scope, draft) in &drafts.entries {
                if scope.person_scope() == person {
                    draft.export(scope.conversation_id, &mut out);
                }
            }
        }
        if out.0.is_empty() {
            for (&id, draft) in &drafts.legacy_pending {
                draft.export(id, &mut out);
            }
        }
        out
    }

    /// Places a generated prompt or feedback message into the session composer for review before sending.
    pub fn insert_into_composer(&mut self, msg: String) {
        if self.app.active_session.is_some_and(|id| self.is_sending(id)) {
            return;
        }
        let at = self.composer_edit.text.trim_end().len();
        let end = self.composer_edit.text.len();
        self.composer_edit.set_selection(at, end);
        let added = if at == 0 { msg } else { format!("\n\n{msg}") };
        self.insert_composer_text(&added);
    }

    pub fn save_current_draft(&mut self) {
        self.composer_input.marked_quote = None;
        self.set_active_draft(self.composer_edit.text.clone());
        self.save_prefs();
    }

    /// Loads the draft and the attachments of the session on screen into the composer.
    pub fn load_current_draft(&mut self) {
        self.stop_session_dictation_if_leaving();
        if let Some(prev) = self.composer_input.last_typing
            && prev.place.is_some()
            && Some(prev.conv_id) != self.app.active_session
        {
            self.note_typing(prev.conv_id, None);
        }
        self.migrate_legacy_drafts_once();
        self.reset_history_browsing();
        let draft = self.active_draft().to_string();
        self.composer_input.marked_quote = None;
        self.composer_edit.replace_text(&draft);
        if let Some(scope) = self.active_session_scope()
            && let Some(saved) = self.composer_input.drafts.entries.get(&scope)
        {
            inline::set_quotes(&mut self.composer_edit, &saved.quotes);
        }
        self.app.set_active_draft(draft);
        self.pending_attachments.show(self.app.active_session);
        if let Some(id) = self.app.active_session {
            self.sync_restored_attachment_previews(id);
        }
        self.autocomplete_idx = 0;
        self.autocomplete_hide_slash = false;
        self.autocomplete_hidden_mention = None;
        self.reset_interrupt_if_idle();
    }

    /// `true` while a message of session `id` waits for the server's answer.
    pub fn is_sending(&self, id: ConversationId) -> bool {
        self.sending_messages
            .values()
            .any(|m| !m.from_pip && m.conv_id == id)
    }

    /// Resets an unused `SendMode::Interrupt` back to `SendMode::Steer` when the active room
    /// is idle (`web/composer.js:598-602`). `Steer` and `FollowUp` stay as chosen.
    pub(crate) fn reset_interrupt_if_idle(&mut self) -> bool {
        if self.app.send_mode == SendMode::Interrupt
            && !self.app.active_room().is_some_and(|r| r.is_busy())
        {
            self.app.send_mode = SendMode::Steer;
            return true;
        }
        false
    }

    /// Prepares a composer slash command (`SetGoal`, `WatchPr`) to run through the send path:
    /// refuses while offline (leaving the text in the box), or records a `SendingMessage` so a
    /// server failure restores the text into the composer (T-39).
    pub(super) fn begin_slash_send(
        &mut self,
        id: ConversationId,
        raw: String,
    ) -> SlashSendStart {
        if self.is_sending(id) {
            self.slash_keep_text = true;
            return SlashSendStart::Refused;
        }
        let live = !self.app.demo_mode && self.cmd_tx.is_some();
        if live && !self.app.connection.is_connected() {
            self.slash_keep_text = true;
            self.app.push_notice(
                "error",
                "You appear to be offline. Your command is still in the box: try again once the server is back.",
            );
            return SlashSendStart::Refused;
        }
        if !live {
            return SlashSendStart::Demo;
        }
        let fingerprint = format!("{raw}\u{0}");
        let request_id = match self.retry_requests.remove(&id) {
            Some((kept_fingerprint, kept_id)) if kept_fingerprint == fingerprint => kept_id,
            _ => PocketClient::new_request_id(),
        };
        self.sending_messages.insert(
            request_id.clone(),
            SendingMessage {
                conv_id: id,
                text: raw,
                inline_quotes: Vec::new(),
                quotes: Vec::new(),
                attachments: Vec::new(),
                fingerprint,
                from_pip: false,
                pip_quote: None,
            },
        );
        SlashSendStart::Live(request_id)
    }

    pub fn submit_composer(&mut self) {
        self.submit_composer_with_mode(self.app.send_mode);
    }

    pub fn submit_composer_with_mode(&mut self, mode: SendMode) {
        let Some(id) = self.app.active_session else {
            return;
        };
        if self.is_sending(id) {
            return;
        }
        self.pending_attachments.show(Some(id));
        let raw = self.composer_edit.text.trim();
        let has_uploaded_attachments = self
            .pending_attachments
            .of(id)
            .iter()
            .any(|a| a.uploaded.is_some());
        let pip_board = self.is_pip_board_open() && !self.is_pip_panel_open();
        let pip_quote = pip_board && self.pip_quote.is_some();
        if raw.is_empty() && !has_uploaded_attachments && !pip_quote {
            return;
        }
        let ranges: Vec<_> = inline_quotes(&self.composer_edit).collect();
        let expanded = if ranges.is_empty() {
            self.composer_input.expand(id, raw)
        } else {
            inline::message_text(&self.composer_edit.text, &ranges, |words| {
                self.composer_input.expand(id, words)
            })
        };
        let pip_command = expanded
            .split_whitespace()
            .next()
            .is_some_and(|cmd| cmd.eq_ignore_ascii_case("/pip"));
        if (!ranges.is_empty()
            || self.app.quoted_entry_of(id).is_some()
            || (pip_quote && !pip_command))
            && expanded.trim_start().starts_with(['/', '!'])
        {
            self.app.push_notice("info", "A quote cannot go with a command. Remove the quotes to run it.");
            return;
        }

        // Direct shell execution (`!!cmd` hidden, `!cmd` in context)
        if let Some(cmd) = expanded.strip_prefix("!!") {
            let cmd = cmd.trim();
            if !cmd.is_empty() {
                self.stop_dictation_for_target(super::DictationTarget::Session(id), true);
                self.remember_sent_prompt(id, &expanded);
                self.reset_history_browsing();
                self.composer_edit.clear();
                self.composer_input.clear_pastes(id);
                self.note_typing(id, None);
                self.set_active_draft(String::new());
                self.dispatch(AppAction::RunShell {
                    id,
                    command: cmd.to_string(),
                    context: false,
                });
                return;
            }
        } else if let Some(cmd) = expanded.strip_prefix('!') {
            let cmd = cmd.trim();
            if !cmd.is_empty() {
                self.stop_dictation_for_target(super::DictationTarget::Session(id), true);
                self.remember_sent_prompt(id, &expanded);
                self.reset_history_browsing();
                self.composer_edit.clear();
                self.composer_input.clear_pastes(id);
                self.note_typing(id, None);
                self.set_active_draft(String::new());
                self.dispatch(AppAction::RunShell {
                    id,
                    command: cmd.to_string(),
                    context: true,
                });
                return;
            }
        }

        // Built-in client slash commands & server extension commands.
        if expanded.starts_with('/') {
            self.slash_keep_text = false;
            // /pip can switch to Board immediately. Clear the source before loading its draft.
            if pip_command || self.execute_slash_command(&expanded) {
                if std::mem::take(&mut self.slash_keep_text) {
                    return;
                }
                self.stop_dictation_for_target(super::DictationTarget::Session(id), true);
                self.remember_sent_prompt(id, &expanded);
                self.reset_history_browsing();
                self.composer_edit.clear();
                self.composer_input.clear_pastes(id);
                self.note_typing(id, None);
                self.set_active_draft(String::new());
                self.save_prefs();
                if pip_command {
                    self.execute_slash_command(&expanded);
                }
                return;
            }
        }

        // As web `composer.js`: refuse while offline, and keep the words in the box.
        let live = !self.app.demo_mode && self.cmd_tx.is_some();
        if live && !self.app.connection.is_connected() {
            self.app.push_notice(
                "error",
                "You appear to be offline. Your message is still in the box: send it again once the server is back.",
            );
            return;
        }

        let room_busy = self.app.rooms.get(&id).is_some_and(|r| r.is_busy());
        let effective_mode = if mode == SendMode::Interrupt && !room_busy {
            SendMode::Steer
        } else {
            mode
        };
        // Interrupting stops the run: do not let the next message stop one by habit
        // (`web/composer.js:1301-1304`).
        if self.app.send_mode == SendMode::Interrupt {
            self.app.send_mode = SendMode::Steer;
        }

        // What shows is what goes: stop dictation before clearing the box (`web/composer.js:1224`).
        self.stop_dictation_for_target(super::DictationTarget::Session(id), true);

        let inline_files = self.composer_inline_files && mentions_files(&self.composer_edit);
        let quotes = self.app.take_quoted_entries(id);
        let final_text = with_quotes(&quotes, &expanded);

        if !expanded.is_empty() {
            self.remember_sent_prompt(id, &expanded);
        }
        self.reset_history_browsing();
        let restore = if ranges.is_empty() || !live {
            self.composer_input.clear_pastes(id);
            expanded
        } else {
            // Paste labels remain scoped to this locked composer until acceptance.
            self.composer_edit.text.clone()
        };
        self.composer_input.marked_quote = None;
        self.composer_edit.clear();
        self.note_typing(id, None);
        self.autocomplete_idx = 0;
        self.autocomplete_hide_slash = false;
        self.autocomplete_hidden_mention = None;
        self.set_active_draft(String::new());
        self.save_prefs();

        // Keep the session renderer’s file-mention and structured quote path when needed.
        if pip_board && (pip_quote || (!inline_files && quotes.is_empty())) {
            crate::ui::sheets_tools::send_pip_message(self, id, final_text, true, effective_mode);
            return;
        }
        if !live {
            // Demo mode: the local fallback echoes the message.
            self.dispatch(AppAction::Submit {
                id,
                text: final_text,
                mode: effective_mode,
            });
            return;
        }

        // Only uploaded files go; files still uploading stay for the next message.
        let (sent, kept): (Vec<_>, Vec<_>) = std::mem::take(self.pending_attachments.of_mut(id))
            .into_iter()
            .partition(|p| p.uploaded.is_some());
        for p in &sent {
            self.pending_attachments.remove_source_path(p.local_id);
        }
        *self.pending_attachments.of_mut(id) = kept;
        let attachments: Vec<Attachment> = sent
            .iter()
            .filter_map(|p| {
                p.uploaded.as_ref().map(|u| Attachment {
                    path: u.path.clone(),
                    name: if u.name.is_empty() {
                        p.filename.clone()
                    } else {
                        u.name.clone()
                    },
                    mime: if u.mime.is_empty() {
                        p.mime.clone()
                    } else {
                        u.mime.clone()
                    },
                    size: u.size,
                })
            })
            .collect();

        let fingerprint = format!(
            "{final_text}\u{0}{}",
            attachments
                .iter()
                .map(|a| a.path.as_str())
                .collect::<Vec<_>>()
                .join("\u{0}")
        );
        let request_id = match self.retry_requests.remove(&id) {
            Some((kept_fingerprint, kept_id)) if kept_fingerprint == fingerprint => kept_id,
            _ => PocketClient::new_request_id(),
        };
        self.sending_messages.insert(
            request_id.clone(),
            SendingMessage {
                conv_id: id,
                text: restore,
                inline_quotes: ranges,
                quotes,
                attachments: sent,
                fingerprint,
                from_pip: false,
                pip_quote: None,
            },
        );
        self.send_command(BackendCommand::SubmitWithAttachments {
            id,
            text: final_text,
            mode: effective_mode,
            attachments,
            request_id,
            inline_files,
        });
    }

    /// The server accepted the message `request_id`: forget its sending record.
    pub fn submit_accepted(&mut self, conv_id: ConversationId, request_id: &str) {
        let sent = self.sending_messages.remove(request_id);
        if sent.as_ref().is_some_and(|m| !m.inline_quotes.is_empty()) {
            self.composer_input.clear_pastes(conv_id);
        }
        let from_pip = sent.is_some_and(|m| m.from_pip);
        if self
            .retry_requests
            .get(&conv_id)
            .is_some_and(|(_, kept)| kept == request_id)
        {
            self.retry_requests.remove(&conv_id);
        }
        if !from_pip && self.app.send_mode == SendMode::Interrupt {
            self.app.send_mode = SendMode::Steer;
        }
    }

    /// The message `request_id` did not go (P-121): give its words, quote, and attachments back
    /// to the composer of its session, and keep anything typed since. Says so in a notice.
    pub fn submit_failed(&mut self, conv_id: ConversationId, request_id: &str, error: &str) {
        let Some(msg) = self.sending_messages.remove(request_id) else {
            self.app
                .push_notice("error", format!("Message not sent: {error}"));
            return;
        };
        if msg.from_pip {
            crate::ui::sheets_tools::restore_failed_pip_send(self, conv_id, request_id, msg, error);
            return;
        }
        self.retry_requests
            .insert(conv_id, (msg.fingerprint, request_id.to_string()));

        let list = self.pending_attachments.of_mut(conv_id);
        let later = std::mem::replace(list, msg.attachments);
        list.extend(later);

        let on_screen = self.app.active_session == Some(conv_id);
        let mut words = msg.text;
        let mut ranges = msg.inline_quotes;
        if !msg.quotes.is_empty() {
            if self.app.quoted_entry_of(conv_id).is_none() {
                for quote in msg.quotes {
                    self.app.push_quoted_entry(conv_id, quote);
                }
            } else {
                let prefix = with_quotes(&msg.quotes, "");
                let shift = prefix.len() + 2;
                for r in &mut ranges {
                    *r = r.start + shift..r.end + shift;
                }
                words = format!("{prefix}\n\n{words}");
            }
        }

        // A send of files only has no words to give back: its chips are back.
        if !words.is_empty() {
            self.restore_draft(conv_id, on_screen, &words, ranges);
            if !on_screen && self.is_pip_panel_open() && self.is_pip_target(conv_id) {
                self.take_board_draft(conv_id);
            }
        }
        self.save_prefs();

        let place = if on_screen {
            "Your message is back in the box."
        } else {
            "Your message is back in the draft of its session."
        };
        self.app
            .push_notice("error", format!("Message not sent: {error}. {place}"));
    }

    /// A composer slash command (`SetGoal` / `WatchPr`) did not succeed (T-39): restore its text
    /// back into the composer of its session and show the error notice.
    pub fn slash_command_failed(&mut self, conv_id: ConversationId, request_id: &str, error: &str) {
        let Some(msg) = self.sending_messages.remove(request_id) else {
            self.app.push_notice("error", error.to_string());
            return;
        };
        self.retry_requests
            .insert(conv_id, (msg.fingerprint, request_id.to_string()));
        let on_screen = self.app.active_session == Some(conv_id);
        if !msg.text.is_empty() {
            self.restore_words(conv_id, on_screen, &msg.text);
        }
        self.save_prefs();
        let place = if on_screen {
            "Your command is back in the box."
        } else {
            "Your command is back in the draft of its session."
        };
        let err_clean = error.trim().trim_end_matches('.');
        self.app
            .push_notice("error", format!("{err_clean}. {place}"));
    }

    /// Puts `words` back in the composer of `conv_id`, above anything typed since.
    pub(crate) fn restore_words(&mut self, conv_id: ConversationId, on_screen: bool, words: &str) {
        self.restore_draft(conv_id, on_screen, words, Vec::new());
    }

    fn restore_draft(
        &mut self,
        conv_id: ConversationId,
        on_screen: bool,
        words: &str,
        mut ranges: Vec<Range<usize>>,
    ) {
        if !on_screen {
            let scope = self.current_session_scope(conv_id);
            let mut text = words.to_string();
            if let Some(existing) = self.composer_input.drafts.entries.get(&scope)
                && !existing.text.trim().is_empty()
            {
                text.push_str("\n\n");
                let shift = text.len();
                ranges.extend(
                    existing
                        .quotes
                        .iter()
                        .map(|r| r.start + shift..r.end + shift),
                );
                text.push_str(&existing.text);
            }
            self.set_draft_for(conv_id, text);
            if let Some(draft) = self.composer_input.drafts.entries.get_mut(&scope) {
                draft.quotes = ranges;
            }
            return;
        }
        if self.composer_edit.text.trim().is_empty() {
            self.composer_edit.replace_text(words);
            inline::set_quotes(&mut self.composer_edit, &ranges);
        } else {
            // Preserve any later text, file pills, selection and inline quotes.
            self.composer_edit.undo_group(|edit| {
                let added = format!("{words}\n\n");
                let (anchor, focus) = (edit.anchor, edit.focus);
                edit.set_caret(0);
                edit.insert(&added);
                ranges.extend(inline_quotes(edit));
                inline::set_quotes(edit, &ranges);
                edit.set_selection(anchor + added.len(), focus + added.len());
            });
        }
        self.set_active_draft(self.composer_edit.text.clone());
    }
}
