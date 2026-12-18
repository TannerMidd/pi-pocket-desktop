//! Composer: submit, drafts, uploads, and insert.

use std::collections::HashMap;
use std::ops::{Deref, DerefMut};
use std::path::PathBuf;

use pp_protocol::PocketClient;
use pp_protocol::types::{Attachment, ConversationId};
use pp_state::{AppAction, SendMode};
use rune::TextEdit;

use crate::worker::{BackendCommand, infer_mime_from_path};

use super::{DesktopState, PendingAttachment};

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

    /// Every attachment of every session.
    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut PendingAttachment> {
        self.lists
            .values_mut()
            .flatten()
            .chain(self.loose.iter_mut())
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
    /// The words the person typed, without the quote.
    pub text: String,
    pub quote: Option<(u64, String)>,
    pub attachments: Vec<PendingAttachment>,
    /// What went (words with quote, and file paths): the same message sent again keeps its
    /// request id, so the server finds a first send that did go instead of posting a second.
    pub fingerprint: String,
}

/// `true` when `edit` names a file with `@` (a file pill, or `@path/with.ext`), as the
/// "Send @files along" strip of the composer.
pub(crate) fn mentions_files(edit: &TextEdit) -> bool {
    if edit.pills().any(|(_, id)| id.starts_with("file:")) {
        return true;
    }
    edit.text.split_whitespace().any(|token| {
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

fn quote_lines(quote: &str) -> String {
    quote
        .lines()
        .take(4)
        .map(|l| format!("> {l}"))
        .collect::<Vec<_>>()
        .join("\n")
}

impl DesktopState {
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

    /// Places a generated prompt or feedback message into the session composer for review before sending.
    pub fn insert_into_composer(&mut self, msg: String) {
        if self.app.active_session.is_some_and(|id| self.is_sending(id)) {
            return;
        }
        let existing = self.composer_edit.text.trim();
        let next = if existing.is_empty() {
            msg
        } else {
            format!("{existing}\n\n{msg}")
        };
        self.composer_edit.replace_text(&next);
        self.app.set_active_draft(next);
        self.save_prefs();
    }

    pub fn save_current_draft(&mut self) {
        self.app.set_active_draft(self.composer_edit.text.clone());
        self.save_prefs();
    }

    /// Loads the draft and the attachments of the session on screen into the composer.
    pub fn load_current_draft(&mut self) {
        let draft = self.app.active_draft().to_string();
        self.composer_edit.replace_text(&draft);
        self.pending_attachments.show(self.app.active_session);
        self.autocomplete_idx = 0;
        self.autocomplete_hide_slash = false;
        self.autocomplete_hidden_mention = None;
        self.reset_interrupt_if_idle();
    }

    /// `true` while a message of session `id` waits for the server's answer.
    pub fn is_sending(&self, id: ConversationId) -> bool {
        self.sending_messages.values().any(|m| m.conv_id == id)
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

    fn is_unextended_goal_or_watch(&self, raw: &str) -> bool {
        let Some(rest) = raw.trim().strip_prefix('/') else {
            return false;
        };
        let mut parts = rest.splitn(2, char::is_whitespace);
        let cmd = parts.next().unwrap_or("");
        let arg = parts.next().unwrap_or("").trim();
        if arg.is_empty() {
            return false;
        }
        let is_goal_or_watch =
            cmd.eq_ignore_ascii_case("goal") || cmd.eq_ignore_ascii_case("watch");
        is_goal_or_watch
            && !self
                .app
                .server_meta
                .extension_commands
                .iter()
                .any(|c| c.name.eq_ignore_ascii_case(cmd))
    }

    /// Sends a plain text message through the composer send path (`SubmitWithAttachments` with a
    /// `SendingMessage` record, offline refusal, and `SendMode::Interrupt` reset). Used by
    /// `/goal` and `/watch` when invoked via `execute_slash_command` without a server extension.
    pub(super) fn submit_text_via_send_path(
        &mut self,
        id: ConversationId,
        raw: String,
        mode: SendMode,
    ) -> bool {
        if self.is_sending(id) {
            return false;
        }
        let live = !self.app.demo_mode && self.cmd_tx.is_some();
        if live && !self.app.connection.is_connected() {
            self.app.push_notice(
                "error",
                "You appear to be offline. Your message is still in the box: send it again once the server is back.",
            );
            return false;
        }

        let room_busy = self.app.rooms.get(&id).is_some_and(|r| r.is_busy());
        let effective_mode = if mode == SendMode::Interrupt && !room_busy {
            SendMode::Steer
        } else {
            mode
        };
        if self.app.send_mode == SendMode::Interrupt {
            self.app.send_mode = SendMode::Steer;
        }

        if !live {
            self.dispatch(AppAction::Submit {
                id,
                text: raw,
                mode: effective_mode,
            });
            return true;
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
                text: raw.clone(),
                quote: None,
                attachments: Vec::new(),
                fingerprint,
            },
        );
        self.send_command(BackendCommand::SubmitWithAttachments {
            id,
            text: raw,
            mode: effective_mode,
            attachments: Vec::new(),
            request_id,
            inline_files: false,
        });
        true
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
        let raw = self.composer_edit.text.trim().to_string();
        let has_uploaded_attachments = self
            .pending_attachments
            .of(id)
            .iter()
            .any(|a| a.uploaded.is_some());
        if raw.is_empty() && !has_uploaded_attachments {
            return;
        }

        // Direct shell execution (`!!cmd` hidden, `!cmd` in context)
        if let Some(cmd) = raw.strip_prefix("!!") {
            let cmd = cmd.trim();
            if !cmd.is_empty() {
                self.composer_edit.clear();
                self.app.set_active_draft(String::new());
                self.dispatch(AppAction::RunShell {
                    id,
                    command: cmd.to_string(),
                    context: false,
                });
                return;
            }
        } else if let Some(cmd) = raw.strip_prefix('!') {
            let cmd = cmd.trim();
            if !cmd.is_empty() {
                self.composer_edit.clear();
                self.app.set_active_draft(String::new());
                self.dispatch(AppAction::RunShell {
                    id,
                    command: cmd.to_string(),
                    context: true,
                });
                return;
            }
        }

        // Built-in client slash commands & server extension commands.
        // `/goal <arg>` and `/watch <arg>` without a server extension fall through to the normal
        // composer send path (X-72) so offline refusal and failure recovery apply.
        if raw.starts_with('/')
            && !self.is_unextended_goal_or_watch(&raw)
            && self.execute_slash_command(&raw)
        {
            self.composer_edit.clear();
            self.app.set_active_draft(String::new());
            self.save_prefs();
            return;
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

        let inline_files = self.composer_inline_files && mentions_files(&self.composer_edit);
        let quote = self.app.take_quoted_entry(id);
        let final_text = match &quote {
            Some((_, q)) => format!("{}\n\n{raw}", quote_lines(q)),
            None => raw.clone(),
        };

        if !raw.is_empty() {
            self.app.sent_history.push(raw.clone());
            if self.app.sent_history.len() > pp_state::prefs::MAX_SENT_HISTORY {
                let excess = self.app.sent_history.len() - pp_state::prefs::MAX_SENT_HISTORY;
                self.app.sent_history.drain(0..excess);
            }
        }
        self.app.history_idx = None;
        self.composer_edit.clear();
        self.autocomplete_idx = 0;
        self.autocomplete_hide_slash = false;
        self.autocomplete_hidden_mention = None;
        self.app.set_active_draft(String::new());
        self.save_prefs();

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
                text: raw,
                quote,
                attachments: sent,
                fingerprint,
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
        self.sending_messages.remove(request_id);
        if self
            .retry_requests
            .get(&conv_id)
            .is_some_and(|(_, kept)| kept == request_id)
        {
            self.retry_requests.remove(&conv_id);
        }
        if self.app.send_mode == SendMode::Interrupt {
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
        self.retry_requests
            .insert(conv_id, (msg.fingerprint, request_id.to_string()));

        let list = self.pending_attachments.of_mut(conv_id);
        let later = std::mem::replace(list, msg.attachments);
        list.extend(later);

        let on_screen = self.app.active_session == Some(conv_id);
        let mut words = msg.text;
        if let Some(quote) = msg.quote {
            if self.app.quoted_entry_of(conv_id).is_none() {
                self.app.set_quoted_entry(conv_id, Some(quote));
            } else {
                words = format!("{}\n\n{words}", quote_lines(&quote.1));
            }
        }

        // A send of files only has no words to give back: its chips are back.
        if !words.is_empty() {
            self.restore_words(conv_id, on_screen, &words);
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

    /// Puts `words` back in the composer of `conv_id`, above anything typed since.
    fn restore_words(&mut self, conv_id: ConversationId, on_screen: bool, words: &str) {
        if !on_screen {
            let draft = match self.app.drafts.get(&conv_id) {
                Some(d) if !d.trim().is_empty() => format!("{words}\n\n{d}"),
                _ => words.to_string(),
            };
            self.app.drafts.insert(conv_id, draft);
            return;
        }
        if self.composer_edit.text.trim().is_empty() {
            self.composer_edit.replace_text(words);
        } else {
            // Insert above, so the caret, the selection, and the file pills of the new text stay.
            let added = format!("{words}\n\n");
            let (anchor, focus) = (self.composer_edit.anchor, self.composer_edit.focus);
            self.composer_edit.set_selection(0, 0);
            self.composer_edit.insert(&added);
            self.composer_edit
                .set_selection(anchor + added.len(), focus + added.len());
        }
        self.app.set_active_draft(self.composer_edit.text.clone());
    }
}
