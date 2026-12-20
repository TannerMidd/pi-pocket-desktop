use std::ops::Range;

use rune::{InputCause, Key, KeyEvent, Mark, MarkRange, TextEdit};

use super::{DesktopState, quote_lines};

// The composer is a plain field (no formatting commands or rich paste). Reserve its
// italic mark for Reply. Rune moves these byte ranges with edits and records them in
// the same undo group as the text, including when two passages are identical.
pub(crate) fn inline_quotes(edit: &TextEdit) -> impl Iterator<Item = Range<usize>> + '_ {
    edit.marks()
        .iter()
        .filter(|m| m.mark == Mark::Italic && whole_block(&edit.text, &m.range()))
        .map(MarkRange::range)
}

pub(super) fn whole_block(text: &str, r: &Range<usize>) -> bool {
    text.get(r.clone()).is_some_and(|s| {
        s.split('\n').all(|line| line.starts_with('>'))
            && (r.start == 0 || text.as_bytes()[r.start - 1] == b'\n')
            && (r.end == text.len() || text.as_bytes()[r.end] == b'\n')
    })
}

pub(super) fn set_quotes(edit: &mut TextEdit, quotes: &[Range<usize>]) {
    let mut marks = edit.marks().to_vec();
    marks.retain(|m| m.mark != Mark::Italic);
    marks.extend(
        quotes
            .iter()
            .cloned()
            .map(|r| MarkRange::new(r, Mark::Italic)),
    );
    edit.set_marks(marks);
}

pub(crate) fn quoted_line(line: &str) -> bool {
    let trimmed = line.trim_start_matches(' ');
    line.len() - trimmed.len() <= 3 && trimmed.starts_with('>')
}

pub(super) fn message_text(
    text: &str,
    quotes: &[Range<usize>],
    expand: impl Fn(&str) -> String,
) -> String {
    let mut parts = Vec::new();
    let mut last = 0;
    for r in quotes {
        let words = expand(text[last..r.start].trim_matches('\n'));
        if !words.trim().is_empty() {
            parts.push(words);
        }
        parts.push(text[r.clone()].to_string());
        last = r.end;
    }
    let rest = expand(text[last..].trim_matches('\n'));
    if !rest.trim().is_empty() {
        parts.push(rest);
    }
    parts.join("\n\n")
}

fn append(edit: &mut TextEdit, passage: &str) {
    let before = edit.text.trim_end();
    let at = before.len();
    let gap = if before.is_empty() {
        ""
    } else if before
        .rsplit('\n')
        .next()
        .is_some_and(|line| line.starts_with('>'))
    {
        "\n\n"
    } else {
        "\n"
    };
    let block = quote_lines(passage);
    let start = at + gap.len();
    let mut ranges: Vec<_> = inline_quotes(edit).collect();
    ranges.push(start..start + block.len());
    edit.undo_group(|edit| {
        edit.set_selection(at, edit.text.len());
        edit.insert(&format!("{gap}{block}\n"));
        set_quotes(edit, &ranges);
    });
}

fn remove(edit: &mut TextEdit, block: Range<usize>) {
    let before = &edit.text[..block.start];
    let after = &edit.text[block.end..];
    let (start, end) = if after.trim().is_empty() {
        let head = before.trim_end_matches('\n');
        let under = head
            .rsplit('\n')
            .next()
            .is_some_and(|line| line.starts_with('>'));
        (head.len() + usize::from(under), edit.text.len())
    } else {
        let rest = if before.is_empty() || before.ends_with("\n\n") {
            after.trim_start_matches('\n')
        } else {
            after.strip_prefix('\n').unwrap_or(after)
        };
        (before.len(), edit.text.len() - rest.len())
    };
    edit.set_selection(start, end);
    edit.insert("");
}

/// Only a selection that covers a whole block may replace it. This also checks
/// whether a change from either side would join other words onto a quote line.
fn broken(edit: &TextEdit, from: usize, to: usize, insert: &str) -> Option<Range<usize>> {
    inline_quotes(edit).find(|r| {
        if (from <= r.start && to >= r.end) || r.end < from || r.start > to {
            false
        } else if from == r.end {
            if insert.is_empty() {
                to < edit.text.len() && edit.text.as_bytes()[to] != b'\n'
            } else {
                !insert.starts_with('\n')
            }
        } else if to == r.start {
            if insert.is_empty() {
                from > 0 && edit.text.as_bytes()[from - 1] != b'\n'
            } else {
                !insert.ends_with('\n')
            }
        } else {
            true
        }
    })
}

/// Typing, pasting or inserting a prompt inside a quote goes on the line below it.
/// Return false when Rune can make the edit normally, including typing coalescence.
pub(super) fn write_at_quote(edit: &mut TextEdit, insert: &str) -> bool {
    let (a, b) = edit.range();
    if !inline_quotes(edit).any(|r| a <= r.end && b >= r.start) {
        return false;
    }
    let redirect = broken(edit, a, b, insert);
    edit.undo_group(|edit| {
        if let Some(block) = redirect {
            if block.end == edit.text.len() {
                edit.set_caret(block.end);
                edit.insert("\n");
            } else if inline_quotes(edit).any(|r| r.start == block.end + 1) {
                edit.set_caret(block.end + 1);
                edit.insert("\n");
            }
            edit.set_caret(block.end + 1);
        }
        let (from, to) = edit.range();
        let ranges: Vec<_> = inline_quotes(edit)
            .filter_map(|r| {
                if r.end <= from {
                    Some(r)
                } else if r.start >= to {
                    let at = from + insert.len();
                    Some(at + (r.start - to)..at + (r.end - to))
                } else {
                    None
                }
            })
            .collect();
        edit.insert(insert);
        // Replacing a selection normally inherits its first character's formatting.
        set_quotes(edit, &ranges);
    });
    true
}

impl DesktopState {
    pub(crate) fn append_inline_quote(&mut self, passage: &str) {
        append(&mut self.composer_edit, passage);
        self.save_current_draft();
    }

    pub(crate) fn insert_composer_text(&mut self, text: &str) {
        if !write_at_quote(&mut self.composer_edit, text) {
            self.composer_edit.insert(text);
        }
        self.save_current_draft();
    }

    pub(crate) fn remove_inline_quotes(&mut self, start: Option<usize>) {
        let ranges: Vec<_> = inline_quotes(&self.composer_edit)
            .filter(|r| start.is_none_or(|at| at == r.start))
            .collect();
        self.composer_edit.undo_group(|edit| {
            for r in ranges.into_iter().rev() {
                remove(edit, r);
            }
        });
        self.save_current_draft();
    }

    /// Host edits (IME, context menu, accessibility) can bypass key preview. Amend a
    /// partial change before saving, so undo never visits a damaged quote.
    pub(crate) fn protect_inline_quotes(&mut self, cause: Option<InputCause>) {
        if matches!(cause, Some(InputCause::Undo | InputCause::Redo)) {
            return;
        }
        let Some(scope) = self.active_session_scope() else {
            return;
        };
        let Some(before) = self.composer_input.drafts.entries.get(&scope) else {
            return;
        };
        let edit = &mut self.composer_edit;
        if before.quotes.is_empty() || before.text == edit.text {
            return;
        }
        let old = &before.text;
        let new = &edit.text;
        if before
            .quotes
            .iter()
            .map(|r| &old[r.clone()])
            .eq(inline_quotes(edit).map(|r| &new[r]))
        {
            return;
        }
        // Compare the suffix first, bounded by the caret to disambiguate repeated words.
        let tail = old
            .chars()
            .rev()
            .zip(new[edit.focus..].chars().rev())
            .take_while(|(a, b)| a == b)
            .map(|(c, _)| c.len_utf8())
            .sum::<usize>();
        let to = old.len() - tail;
        let end = new.len() - tail;
        let from = old[..to]
            .chars()
            .zip(new[..end].chars())
            .take_while(|(a, b)| a == b)
            .map(|(c, _)| c.len_utf8())
            .sum::<usize>();
        let removed = before
            .quotes
            .iter()
            .filter(|r| from <= r.start && r.end <= to)
            .count();
        if removed > 0
            && before.quotes.len() == removed + inline_quotes(edit).count()
            && !before
                .quotes
                .iter()
                .any(|r| (r.start < from && from < r.end) || (r.start < to && to < r.end))
        {
            return;
        }
        let insert = new[from..end].to_string();
        edit.amend_text(old.clone());
        set_quotes(edit, &before.quotes);
        edit.set_selection(from, to);
        if !insert.is_empty() && !matches!(cause, Some(InputCause::Drop)) {
            write_at_quote(edit, &insert);
        }
    }

    pub(crate) fn inline_quote_key(&mut self, ev: &KeyEvent) -> bool {
        let marked = self.composer_input.marked_quote.take();
        let edit = &mut self.composer_edit;
        if edit.preedit().is_some() || inline_quotes(edit).next().is_none() {
            return false;
        }
        let (a, b) = edit.range();
        let plain = !ev.mods.primary() && !ev.mods.ctrl && !ev.mods.alt;
        if ev.key == Key::Backspace && plain && a == b {
            let above = inline_quotes(edit).find(|r| a == r.end + 1);
            if let Some(r) = above {
                if marked == Some(r.start) {
                    self.remove_inline_quotes(marked);
                } else {
                    self.composer_input.marked_quote = Some(r.start);
                }
                return true;
            }
        }
        match &ev.key {
            Key::Enter if ev.mods.shift || ev.mods.alt => {
                if a == b && inline_quotes(edit).any(|r| a == r.start) {
                    edit.undo_group(|edit| {
                        edit.insert("\n");
                        edit.set_caret(a);
                    });
                } else if !write_at_quote(edit, "\n") {
                    return false;
                }
            }
            Key::Text(s) if plain && !s.is_empty() && write_at_quote(edit, s) => {}
            Key::Backspace | Key::Delete | Key::Command('x') => {
                // Use Rune's word and grapheme boundaries instead of guessing delete lengths.
                let mut probe = edit.view_snapshot();
                let _ = probe.key(ev, None);
                let removed = edit.text.len().saturating_sub(probe.text.len());
                return removed != 0
                    && broken(edit, probe.focus, probe.focus + removed, "").is_some();
            }
            _ => return false,
        }
        self.save_current_draft();
        true
    }
}
