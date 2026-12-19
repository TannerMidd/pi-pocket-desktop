use pp_protocol::types::ConversationId;
use rune::{Color, Cursor, El, col, el, row, text};
use rune_kit::Kit;
use rune_kit::diff::{DiffState, DiffView, LineKind};

use crate::app_state::DesktopState;
use crate::theme_kit::{PocketTokens, scroll_bar_style};
use crate::ui::icons;
use crate::worker::BackendCommand;

use super::super::widgets::empty_state;

/// Returns `true` when every non-removed line of `file_idx`'s hunks still matches the
/// corresponding 1-based line in `body` (matching `web/diff.js:513-526`).
pub(super) fn diff_text_matches_hunks(diff_state: &DiffState, file_idx: usize, body: &str) -> bool {
    let Some(file) = diff_state.files().get(file_idx) else {
        return false;
    };
    if file.hunks.is_empty() {
        return false;
    }
    let trimmed = body.strip_suffix('\n').unwrap_or(body);
    let lines: Vec<&str> = trimmed
        .split('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l))
        .collect();
    let mut checked = 0usize;
    for hunk in &file.hunks {
        for line in &hunk.lines {
            if line.kind == LineKind::Removed {
                continue;
            }
            if let Some(new_no) = line.new {
                let Some(idx) = (new_no as usize).checked_sub(1) else {
                    return false;
                };
                if lines.get(idx).copied() != Some(line.text.as_str()) {
                    return false;
                }
                checked += 1;
            }
        }
    }
    checked > 0
}

impl DesktopState {
    /// Fetches whole-file text for `file_idx` so `DiffView` can expand hidden context lines
    /// between hunks (`P-208`).
    pub(crate) fn request_diff_context_text(&mut self, file_idx: usize) {
        let Some(cid) = self.app.active_session else {
            self.diff_state.fail_file_text(file_idx);
            return;
        };
        let path = self
            .app
            .rooms
            .get(&cid)
            .and_then(|r| r.selected_diff_path.clone())
            .or_else(|| {
                self.diff_state
                    .files()
                    .get(file_idx)
                    .map(|f| f.path().to_owned())
            });
        let Some(path) = path else {
            self.diff_state.fail_file_text(file_idx);
            return;
        };

        // Reuse already-loaded untruncated text from the Files tab if it matches this path.
        let cached = self
            .app
            .rooms
            .get(&cid)
            .and_then(|r| r.selected_file_view.as_ref())
            .filter(|v| {
                v.path == path && v.kind == "text" && !v.truncated.unwrap_or(false)
            })
            .and_then(|v| v.text.clone());

        if let Some(body) = cached {
            self.apply_diff_context_text(cid, &path, file_idx, Some(body));
            return;
        }

        if self.cmd_tx.is_some() && !self.app.demo_mode {
            self.send_command(BackendCommand::LoadDiffContext {
                conv_id: cid,
                path,
                file_idx,
            });
        } else {
            self.diff_state.fail_file_text(file_idx);
            self.bump_changes_ui();
        }
    }

    /// Attaches fetched whole-file text to `self.diff_state` when it still matches the open
    /// diff's hunks; otherwise cancels pending gap expansions cleanly (`P-208`).
    pub(crate) fn apply_diff_context_text(
        &mut self,
        conv_id: ConversationId,
        path: &str,
        file_idx: usize,
        text: Option<String>,
    ) {
        if self.app.active_session != Some(conv_id) {
            return;
        }
        let matches_selected = self
            .app
            .rooms
            .get(&conv_id)
            .and_then(|r| r.selected_diff_path.as_deref())
            == Some(path);
        let matches_file = self
            .diff_state
            .files()
            .get(file_idx)
            .is_some_and(|f| f.path() == path);
        if !matches_selected && !matches_file {
            return;
        }
        match text {
            Some(body) if diff_text_matches_hunks(&self.diff_state, file_idx, &body) => {
                self.diff_state.attach_file_text(file_idx, body);
            }
            _ => {
                self.diff_state.fail_file_text(file_idx);
            }
        }
        self.bump_changes_ui();
    }
}

pub(super) fn render_diff_area(
    s: &DesktopState,
    no_changed_files: bool,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    if !s.diff_state.files().is_empty() {
        let tok = *t;
        let font_med = k.ty.small_medium;
        let font_small = k.ty.small;
        let hover_bg = k.c.hover;

        col()
            .key("changes-diff-host")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .child(
                DiffView::new(
                    |st: &DesktopState| &st.diff_state,
                    |st: &mut DesktopState| &mut st.diff_state,
                )
                .key("inspector-diff")
                .scroll_bar_styled(scroll_bar_style(k))
                .on_fetch_text(|st: &mut DesktopState, file_idx: usize, _tx| {
                    st.request_diff_context_text(file_idx);
                })
                .header_actions(move |st: &DesktopState, file_idx: usize| {
                    let Some(cid) = st.app.active_session else {
                        return el();
                    };
                    let path = st
                        .app
                        .rooms
                        .get(&cid)
                        .and_then(|r| r.selected_diff_path.as_deref())
                        .or_else(|| st.diff_state.files().get(file_idx).map(|f| f.path()))
                        .unwrap_or("")
                        .to_owned();
                    if path.is_empty() {
                        return el();
                    }
                    let viewed = st.app.is_diff_viewed(cid, &path);
                    let stale = st.app.is_diff_viewed_stale(cid, &path);
                    let path_click = path.clone();

                    let mut actions = row().gap(6.0).items_center();
                    if stale {
                        actions = actions.child(
                            row()
                                .key("diff-header-stale")
                                .px(6.0)
                                .py(2.0)
                                .radius(tok.r_pill)
                                .fill(tok.warn_soft)
                                .help("It changed after you marked it viewed")
                                .child(text("changed").font(font_small).color(tok.warn)),
                        );
                    }
                    let check_box = row()
                        .size(13.0, 13.0)
                        .center()
                        .radius(3.0)
                        .fill(if viewed { tok.ok } else { Color::TRANSPARENT })
                        .border(
                            1.0,
                            if viewed { tok.ok } else { tok.hair_strong },
                        )
                        .child(if viewed {
                            icons::svg(&icons::CHECK, 9.5, Color::WHITE)
                        } else {
                            el()
                        });
                    let viewed_btn = row()
                        .key("diff-header-viewed")
                        .px(7.0)
                        .py(3.0)
                        .gap(5.0)
                        .items_center()
                        .radius(tok.r_control)
                        .fill(if viewed { tok.ok_soft } else { tok.card })
                        .border(
                            1.0,
                            if viewed {
                                tok.ok.alpha(0.55)
                            } else {
                                tok.hair_strong
                            },
                        )
                        .hover_fill(if viewed {
                            tok.ok.alpha(0.22)
                        } else {
                            hover_bg
                        })
                        .cursor(Cursor::Pointer)
                        .hit()
                        .role("button")
                        .focusable(true)
                        .press_on_return()
                        .label(if viewed {
                            format!("Viewed {path} — click to mark unviewed")
                        } else {
                            format!("Mark {path} as viewed")
                        })
                        .help("Mark as viewed (v)")
                        .on_press(move |st: &mut DesktopState| {
                            let patch = st
                                .app
                                .rooms
                                .get(&cid)
                                .filter(|r| {
                                    r.selected_diff_path.as_deref() == Some(path_click.as_str())
                                })
                                .and_then(|r| r.selected_diff_patch.clone());
                            st.app
                                .toggle_diff_viewed(cid, &path_click, patch.as_deref());
                            st.bump_changes_ui();
                            st.save_prefs();
                        })
                        .child(check_box)
                        .child(
                            text("Viewed")
                                .font(font_med)
                                .color(if viewed { tok.ok } else { tok.muted }),
                        );
                    actions.child(viewed_btn)
                })
                .build(s, k),
            )
    } else {
        empty_state(
            if no_changed_files {
                "No changes to review"
            } else {
                "Select a file to inspect its diff"
            },
            if no_changed_files {
                "Edits made by Pi or in your workspace will appear here."
            } else {
                "Click any modified file above to load its unified or split diff."
            },
            k,
            t,
        )
    }
}
