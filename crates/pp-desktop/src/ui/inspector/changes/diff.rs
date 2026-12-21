use pp_protocol::types::ConversationId;
use rune::{Color, El, Icon, col, el, icon, row, text};
use rune_kit::Kit;
use rune_kit::diff::{
    DiffRowKind, DiffRowMeta, DiffState, DiffView, EXPAND_STEP, Expand, FileStatus, LineKind,
};

use crate::app_state::DesktopState;
use crate::theme_kit::{PocketTokens, build_kit_cached_for_state, scroll_bar_style};
use crate::ui::icons;
use crate::ui::sheets_settings::widgets::{sheet_button, sheet_toggle};
use crate::worker::BackendCommand;

use super::super::widgets::empty_state;

static EXPAND_UP: Icon = Icon {
    name: "changes-diff-expand-up",
    view: 16.0,
    body: r#"<path d="M4.5 9.5L8 6L11.5 9.5" stroke="currentColor" stroke-width="1.25" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#,
};
static EXPAND_DOWN: Icon = Icon {
    name: "changes-diff-expand-down",
    view: 16.0,
    body: r#"<path d="M4.5 6.5L8 10L11.5 6.5" stroke="currentColor" stroke-width="1.25" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#,
};
static EXPAND_ALL: Icon = Icon {
    name: "changes-diff-expand-all",
    view: 16.0,
    body: r#"<path d="M5 5.5L8 2.5L11 5.5M5 10.5L8 13.5L11 10.5" stroke="currentColor" stroke-width="1.25" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#,
};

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

fn render_diff_file_header(st: &DesktopState, file_idx: usize, collapsed: bool) -> El {
    let Some(file) = st.diff_state.files().get(file_idx) else {
        return el();
    };
    let k = build_kit_cached_for_state(st);
    let tok = *k.ext::<PocketTokens>();

    let toggle_label = if collapsed {
        "Expand file"
    } else {
        "Collapse file"
    };
    let toggle_icon = if collapsed {
        &icons::CHEVRON_RIGHT
    } else {
        &icons::CHEVRON_DOWN
    };
    let toggle_body = row()
        .key("toggle")
        .size(24.0, 24.0)
        .center()
        .radius(tok.r_row)
        .hover_fill(k.c.hover)
        .child(icons::svg(toggle_icon, 13.0, tok.muted).a11y_hidden());
    let toggle = sheet_button(toggle_body, toggle_label, false, &k, move |st| {
        st.diff_state.set_collapsed(file_idx, !collapsed);
        st.bump_changes_ui();
    })
    .expanded(!collapsed);

    let path_el = |p: &str, c: Color| {
        text(p)
            .font(k.ty.ui_medium)
            .color(c)
            .truncate_head()
            .min_w(0.0)
            .shrink()
    };
    let mut name = row().key("path").items_center().gap(6.0).min_w(0.0).shrink();
    name = match (file.status, file.old_path.as_deref(), file.new_path.as_deref()) {
        (FileStatus::Renamed | FileStatus::Copied, Some(a), Some(b)) => name
            .child(path_el(a, tok.muted).key("old"))
            .child(text("→").font(k.ty.ui_medium).color(tok.faint).key("arrow"))
            .child(path_el(b, tok.text).key("new")),
        _ => name.child(path_el(file.path(), tok.text).key("new")),
    };

    let status_meta = match file.status {
        FileStatus::Added => Some(("Added", tok.ok)),
        FileStatus::Deleted => Some(("Deleted", tok.err)),
        FileStatus::Renamed => Some(("Renamed", tok.muted)),
        FileStatus::Copied => Some(("Copied", tok.muted)),
        FileStatus::Modified => None,
    };

    let mut header = row()
        .w_full()
        .h_full()
        .px(10.0)
        .gap(8.0)
        .items_center()
        .fill(k.c.layer_01)
        .border_sides([0.0, 0.0, 1.0, 0.0], k.c.border_weak)
        .child(toggle)
        .child(name);

    if let Some((status_text, status_color)) = status_meta {
        header = header.child(
            text(status_text)
                .font(k.ty.small)
                .color(status_color)
                .key("status"),
        );
    }
    if let (Some(a), Some(b)) = (&file.old_mode, &file.new_mode)
        && a != b
    {
        header = header.child(
            text(format!("{a} → {b}"))
                .font(k.ty.small)
                .color(tok.faint)
                .key("mode"),
        );
    }

    header = header.child(row().key("space").grow(1.0).a11y_hidden());

    let adds = file.additions();
    let dels = file.deletions();
    if adds > 0 {
        header = header.child(
            text(format!("+{adds}"))
                .font(k.ty.small)
                .color(tok.ok)
                .key("adds"),
        );
    }
    if dels > 0 {
        header = header.child(
            text(format!("−{dels}"))
                .font(k.ty.small)
                .color(tok.err)
                .key("dels"),
        );
    }

    if let Some(cid) = st.app.active_session {
        let path = st
            .app
            .rooms
            .get(&cid)
            .and_then(|r| r.selected_diff_path.as_deref())
            .unwrap_or_else(|| file.path())
            .to_owned();
        if !path.is_empty() {
            let viewed = st.app.is_diff_viewed(cid, &path);
            let stale = st.app.is_diff_viewed_stale(cid, &path);
            let path_click = path.clone();

            let mut actions = row().key("actions").gap(6.0).items_center();
            if stale {
                actions = actions.child(
                    row()
                        .key("diff-header-stale")
                        .px(6.0)
                        .py(2.0)
                        .radius(tok.r_pill)
                        .fill(tok.warn_soft)
                        .help("It changed after you marked it viewed")
                        .child(text("changed").font(k.ty.small).color(tok.warn)),
                );
            }
            let check_box = row()
                .size(13.0, 13.0)
                .center()
                .radius(k.ext::<pp_design::DesignTokens>().radius.tag)
                .fill(if viewed { tok.ok } else { Color::TRANSPARENT })
                .border(1.0, if viewed { tok.ok } else { tok.hair_strong })
                .child(if viewed {
                    icons::svg(
                        &icons::CHECK,
                        9.5,
                        k.ext::<pp_design::DesignTokens>().status.ok_ink,
                    )
                    .a11y_hidden()
                } else {
                    el()
                });
            let viewed_label = if viewed {
                format!("Viewed, {path} — mark unviewed")
            } else {
                format!("Viewed, mark {path} as viewed")
            };
            let viewed_body = row()
                .key("diff-header-viewed")
                .min_w(24.0)
                .min_h(24.0)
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
                    k.c.hover
                })
                .help("Mark as viewed (v)")
                .child(check_box)
                .child(
                    text("Viewed")
                        .font(k.ty.small_medium)
                        .color(if viewed { tok.ok } else { tok.muted }),
                );
            let viewed_btn = sheet_toggle(viewed_body, viewed_label, None, viewed, &k, move |st| {
                let patch = st
                    .app
                    .rooms
                    .get(&cid)
                    .filter(|r| r.selected_diff_path.as_deref() == Some(path_click.as_str()))
                    .and_then(|r| r.selected_diff_patch.clone());
                st.app
                    .toggle_diff_viewed(cid, &path_click, patch.as_deref());
                st.bump_changes_ui();
                st.save_prefs();
            });
            header = header.child(actions.child(viewed_btn));
        }
    }

    header
}

fn render_diff_gap_row(st: &DesktopState, file_idx: usize, gap: usize) -> Option<El> {
    let file = st.diff_state.files().get(file_idx)?;
    let hidden = st.diff_state.hidden(file_idx, gap).unwrap_or(0);
    let last = gap == file.hunks.len();
    let k = build_kit_cached_for_state(st);
    let tok = *k.ext::<PocketTokens>();

    let expand_btn = |how: Expand, glyph: &'static Icon, label: String| {
        let key = match how {
            Expand::Up => "Up",
            Expand::Down => "Down",
            Expand::All => "All",
        };
        let body = row()
            .key(key)
            .size(24.0, 24.0)
            .center()
            .radius(tok.r_row)
            .hover_fill(k.c.hover)
            .child(icon(glyph, 16.0).color(tok.muted).a11y_hidden());
        sheet_button(body, label, false, &k, move |st: &mut DesktopState| {
            if st.diff_state.request_expand(file_idx, gap, how) {
                st.request_diff_context_text(file_idx);
            }
            st.bump_changes_ui();
        })
    };

    let mut buttons = Vec::new();
    let step = hidden.min(EXPAND_STEP);
    if hidden <= EXPAND_STEP {
        let label = if hidden == 1 {
            "Show 1 hidden line".to_owned()
        } else {
            format!("Show {hidden} hidden lines")
        };
        buttons.push(expand_btn(Expand::All, &EXPAND_ALL, label));
    } else {
        if gap > 0 {
            buttons.push(expand_btn(
                Expand::Down,
                &EXPAND_DOWN,
                format!("Show {step} more lines below"),
            ));
        }
        if !last {
            buttons.push(expand_btn(
                Expand::Up,
                &EXPAND_UP,
                format!("Show {step} more lines above"),
            ));
        }
    }

    let buttons_row = row()
        .key("expand")
        .h(32.0)
        .center()
        .gap(2.0)
        .children(buttons);

    let mut inner = row()
        .key("inner")
        .h(32.0)
        .px(8.0)
        .items_center()
        .gap(10.0)
        .min_w(0.0)
        .sticky_left(0.0)
        .child(buttons_row);

    if !st.diff_state.wrap() {
        inner = inner.max_w(st.changes_effective_width().max(200.0));
    }

    let count_text = if hidden == 1 {
        "1 unchanged line".to_owned()
    } else {
        format!("{hidden} unchanged lines")
    };
    if hidden > 0 {
        let count = text(&count_text)
            .font(k.ty.small)
            .color(tok.muted)
            .key("count");
        let all_el = if hidden > EXPAND_STEP {
            let body = row()
                .key("all")
                .px(6.0)
                .min_w(24.0)
                .min_h(24.0)
                .items_center()
                .radius(tok.r_row)
                .hover_fill(k.c.hover)
                .child(count);
            sheet_button(
                body,
                format!("{count_text}, show all"),
                false,
                &k,
                move |st: &mut DesktopState| {
                    if st.diff_state.request_expand(file_idx, gap, Expand::All) {
                        st.request_diff_context_text(file_idx);
                    }
                    st.bump_changes_ui();
                },
            )
        } else {
            row().key("all").px(6.0).child(count)
        };
        inner = inner.child(all_el);
    }

    let hunk_header = file.hunks.get(gap).map(|h| h.header());
    if let Some(header) = &hunk_header {
        inner = inner.child(
            text(header.clone())
                .font(k.ty.small)
                .color(tok.faint)
                .single_line()
                .min_w(0.0)
                .shrink()
                .truncate()
                .key("header"),
        );
    }

    let group_label = match hunk_header.as_deref() {
        Some(header) => format!("{count_text}, then {header}"),
        None => count_text,
    };
    Some(
        row()
            .w_full()
            .h(32.0)
            .items_center()
            .fill(tok.well)
            .role("group")
            .label(group_label)
            .child(inner),
    )
}

pub(super) fn render_diff_area(
    s: &DesktopState,
    no_changed_files: bool,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    if !s.diff_state.files().is_empty() {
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
                .file_header(render_diff_file_header)
                .decorate_row(|st: &DesktopState, meta: DiffRowMeta, row_el: El| {
                    if let DiffRowKind::Gap(gap) = meta.kind {
                        render_diff_gap_row(st, meta.file, gap).unwrap_or(row_el)
                    } else {
                        row_el
                    }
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
