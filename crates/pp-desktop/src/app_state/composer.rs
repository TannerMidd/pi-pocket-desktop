//! Composer: submit, drafts, uploads, and insert.

use std::path::PathBuf;

use pp_protocol::types::{Attachment, ConversationId};
use pp_state::{AppAction, SendMode};

use crate::worker::{BackendCommand, infer_mime_from_path};

use super::{DesktopState, PendingAttachment};

impl DesktopState {
    /// Queues a local file upload as a pending composer attachment.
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
        self.pending_attachments.push(PendingAttachment {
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

    pub fn load_current_draft(&mut self) {
        let draft = self.app.active_draft().to_string();
        self.composer_edit.replace_text(&draft);
    }

    pub fn submit_composer(&mut self) {
        self.submit_composer_with_mode(self.app.send_mode);
    }

    pub fn submit_composer_with_mode(&mut self, mode: SendMode) {
        let raw = self.composer_edit.text.trim().to_string();
        let has_uploaded_attachments = self
            .pending_attachments
            .iter()
            .any(|a| a.uploaded.is_some());
        if raw.is_empty() && !has_uploaded_attachments {
            return;
        }
        let Some(id) = self.app.active_session else {
            return;
        };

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

        // Built-in client slash commands & server extension commands
        if raw.starts_with('/') && self.execute_slash_command(&raw) {
            self.composer_edit.clear();
            self.app.set_active_draft(String::new());
            self.save_prefs();
            return;
        }

        // Prepend quoted passage if present
        let final_text = if let Some((_, quote)) = self.app.quoted_entry.take() {
            let quoted_lines: String = quote
                .lines()
                .take(4)
                .map(|l| format!("> {l}"))
                .collect::<Vec<_>>()
                .join("\n");
            format!("{quoted_lines}\n\n{raw}")
        } else {
            raw.clone()
        };

        if !raw.is_empty() {
            self.app.sent_history.push(raw);
            if self.app.sent_history.len() > pp_state::prefs::MAX_SENT_HISTORY {
                let excess = self.app.sent_history.len() - pp_state::prefs::MAX_SENT_HISTORY;
                self.app.sent_history.drain(0..excess);
            }
        }
        self.app.history_idx = None;
        self.composer_edit.clear();
        self.app.set_active_draft(String::new());
        self.save_prefs();

        let attachments: Vec<Attachment> = self
            .pending_attachments
            .drain(..)
            .filter_map(|p| {
                p.uploaded.map(|u| Attachment {
                    path: u.path,
                    name: if u.name.is_empty() { p.filename } else { u.name },
                    mime: if u.mime.is_empty() { p.mime } else { u.mime },
                    size: u.size,
                })
            })
            .collect();

        if attachments.is_empty() {
            self.dispatch(AppAction::Submit {
                id,
                text: final_text,
                mode,
            });
        } else {
            self.send_command(BackendCommand::SubmitWithAttachments {
                id,
                text: final_text,
                mode,
                attachments,
            });
        }
    }
}
