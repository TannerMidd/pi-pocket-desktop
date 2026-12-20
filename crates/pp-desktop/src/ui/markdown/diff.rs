use std::collections::HashMap;

use rune_kit::diff::{DiffMode, DiffRowKind, DiffState, DiffView, FileDiff, Side, parse};
use rune_kit::markdown::DiffFrame;

use super::*;
use crate::ui::sheets_settings::widgets::{sheet_button, sheet_button_tx};

// Whole mode shares the transcript's scroll. Bound the number of elements a single fence
// can mount; exceptionally large patches still have Rune's colored source view.
const MAX_LINES: usize = 1500;
const MAX_BYTES: usize = 512 * 1024;

fn patch_files(source: &str) -> Option<Vec<FileDiff>> {
    if source.len() > MAX_BYTES || source.lines().take(MAX_LINES + 1).count() > MAX_LINES {
        return None;
    }
    let mut files = parse(source);
    if files.is_empty() && source.trim_start().starts_with("@@ ") {
        files = parse(&format!(
            "--- a/Patch\n+++ b/Patch\n{}",
            source.trim_start()
        ));
    }
    files.retain(|file| file.binary || !file.hunks.is_empty());
    // Rune repairs incomplete hunks by reducing the counts. Compare them to the
    // original ranges so an unfinished patch stays readable as colored source.
    let mut ranges = source
        .trim_start()
        .lines()
        .filter_map(|line| line.strip_prefix("@@ -"));
    let count = |range: &str| match range.split_once(',') {
        Some((_, n)) => n.parse::<u32>().ok(),
        None => Some(1),
    };
    for h in files.iter().flat_map(|f| &f.hunks) {
        let (old, rest) = ranges.next()?.split_once(" +")?;
        let (new, _) = rest.split_once(" @@")?;
        if h.lines.is_empty() || h.old_count != count(old)? || h.new_count != count(new)? {
            return None;
        }
    }
    (!files.is_empty() && ranges.next().is_none()).then_some(files)
}

fn comparison(files: Vec<FileDiff>, split: bool, font: TextStyle, k: &Kit, key: &str) -> El {
    let mut state = DiffState::new(files);
    state.set_wrap(true);
    state.set_mode(if split {
        DiffMode::Split
    } else {
        DiffMode::Unified
    });
    let mut headers = HashMap::new();
    for (index, file) in state.files().iter().enumerate() {
        for hunk in &file.hunks {
            let side = if hunk.old_count == 0 {
                Side::New
            } else {
                Side::Old
            };
            if let Some(i) = state.row_of_line(index, side, hunk.first(side)) {
                headers.insert(i, hunk.header());
            }
        }
    }
    let t = *k.ext::<PocketTokens>();
    let label = k.ty.ui_medium;
    let small = k.ty.small;
    // Never bind a reply to the inspector's editable state or context-fetch callbacks.
    // Whole mode builds all rows synchronously. The snapshot must not receive input.
    DiffView::new(|s: &DiffState| s, |s: &mut DiffState| s)
        .key(key)
        .whole(true)
        .code_font(font)
        .file_header(move |diff, index, _| {
            let file = &diff.files()[index];
            let name = match (&file.old_path, &file.new_path) {
                (Some(old), Some(new)) if old != new => format!("{old} → {new}"),
                _ => file.path().to_owned(),
            };
            row()
                .w_full()
                .min_w(0.0)
                .gap(8.0)
                .px(10.0)
                .items_center()
                .child(text(name).font(label).color(t.text).truncate_head().fluid())
                .child(
                    text(format!("+{}", file.additions()))
                        .font(small)
                        .color(t.ok),
                )
                .child(
                    text(format!("−{}", file.deletions()))
                        .font(small)
                        .color(t.err),
                )
        })
        .decorate_row(move |_, meta, line| {
            // Rune's expandable gap can be absent before a hunk starting on line 1.
            if matches!(meta.kind, DiffRowKind::Gap(_)) {
                return el().h(0.0);
            }
            if let Some(header) = headers.get(&meta.index) {
                return col()
                    .w_full()
                    .min_w(0.0)
                    .child(
                        row().w_full().px(10.0).py(4.0).fill(t.well).child(
                            text(header.clone())
                                .font(small.mono())
                                .color(t.muted)
                                .flow(),
                        ),
                    )
                    .child(line);
            }
            line
        })
        .build(&state, k)
        .inert()
}

pub(super) fn render(
    card: El,
    frame: &DiffFrame<'_>,
    state: &CodeBarState,
    split: bool,
    font: TextStyle,
    k: &Kit,
) -> El {
    if frame.open {
        return card;
    }
    let Some(files) = patch_files(frame.source) else {
        return card;
    };
    let id = format!(
        "{}:diff:{}",
        state.block_id(frame.index),
        pp_state::diff_patch_hash(frame.source)
    );
    let show_code = state.is_expanded(&id);
    let copied = state.is_copied(&id);
    let t = k.ext::<PocketTokens>();
    let button = |key, title: &'static str| {
        row()
            .key(key)
            .min_h(26.0)
            .px(8.0)
            .items_center()
            .radius(t.r_control)
            .hover_fill(k.c.hover)
            .child(text(title).font(k.ty.ui_medium).color(t.muted))
    };
    let change_id = id.clone();
    let toggle = sheet_button(
        button("diff-source", if show_code { "Diff" } else { "Code" }),
        if show_code {
            "Diff comparison"
        } else {
            "Code for this diff"
        },
        false,
        k,
        move |st| {
            if !st.code_expanded.remove(&change_id) {
                st.code_expanded.insert(change_id.clone());
            }
        },
    );
    let source = frame.source.to_owned();
    let copy_id = id.clone();
    let copy = sheet_button_tx(
        button("copy", if copied { "Copied" } else { "Copy" }),
        if copied { "Copied patch" } else { "Copy patch" },
        false,
        k,
        move |st, tx| {
            tx.copy(source.clone());
            tx.announce("Copied", LiveRegion::Polite);
            let until = st.now_secs + CODE_COPY_SECS;
            st.code_copied = Some((copy_id.clone(), until));
            tx.wake_at_key(CODE_COPY_WAKE_KEY, until);
        },
    );
    let body = if show_code {
        card
    } else {
        comparison(files, split, font, k, &id)
    };
    col()
        .key(format!("diff-fence-{}", frame.index))
        .w_full()
        .min_w(0.0)
        .radius(t.r_card)
        .clip_rounded(t.r_card)
        .border(1.0, t.hair)
        .fill(k.c.layer_01)
        .child(
            row()
                .w_full()
                .h(34.0)
                .items_center()
                .px(8.0)
                .gap(4.0)
                .child(
                    text("diff")
                        .font(k.ty.mono)
                        .color(t.muted)
                        .truncate()
                        .fluid(),
                )
                .child(toggle)
                .child(copy),
        )
        .child(body)
}
