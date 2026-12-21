use pp_design::DesignTokens;
use rune::{Color, El, col, el, text};
use rune_kit::{AnsiLog, AnsiLogView, Kit};

use crate::theme_kit::{PocketTokens, mix};

use super::util::{MAX_DIFF_LINES, MAX_TOOL_OUTPUT_BYTES, MAX_TOOL_OUTPUT_LINES, cap_output};

// Keep rows directly under the keyed well for selection and virtual scrolling.
fn output_well(key: &str, k: &Kit, t: &PocketTokens) -> El {
    let d = k.ext::<DesignTokens>();
    col()
        .key(key.to_owned())
        .w_full()
        .min_w(0.0)
        .radius(d.radius.row)
        .fill(d.surface.code_bg)
        .border(1.0, t.hair)
        .clip_rounded(d.radius.row)
}

fn with_omission(well: El, key: &str, hidden: usize, unit: &str, k: &Kit, t: &PocketTokens) -> El {
    if hidden == 0 {
        return well;
    }
    well.child(
        el().key(format!("{key}-more"))
            .w_full()
            .px(10.0)
            .py(5.0)
            .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
            .child(
                text(format!("… {hidden} more {unit} omitted"))
                    .font(k.ty.small)
                    .color(k.ext::<DesignTokens>().ink.faint),
            ),
    )
}

pub(crate) fn render_ansi_well(key: String, raw: &str, k: &Kit, t: &PocketTokens) -> El {
    let (capped, hidden_lines) = cap_output(raw, MAX_TOOL_OUTPUT_LINES, MAX_TOOL_OUTPUT_BYTES);
    let log = AnsiLog::parse(&capped);
    let view = AnsiLogView::new(&log)
        .plain()
        .wrap_anywhere(true)
        .internal_scroll(false)
        .pad_x(10.0)
        .pad_y(8.0)
        .build(k);

    let well = output_well(&key, k, t).child(view);
    with_omission(well, &key, hidden_lines, "lines", k, t)
}

pub(crate) fn render_mono_well(key: String, raw: &str, k: &Kit, t: &PocketTokens) -> El {
    let (capped, hidden_lines) = cap_output(raw, MAX_TOOL_OUTPUT_LINES, MAX_TOOL_OUTPUT_BYTES);

    let well = output_well(&key, k, t).child(
        col()
            .key(format!("{key}-txt"))
            .w_full()
            .px(10.0)
            .py(8.0)
            .child(
                text(capped)
                    .font(k.ty.mono)
                    .color(t.body)
                    .wrap_anywhere()
                    .selectable(true)
                    .selection_color(k.selection()),
            ),
    );

    with_omission(well, &key, hidden_lines, "lines", k, t)
}

fn diff_line(line: &str, k: &Kit, t: &PocketTokens) -> El {
    let (fg, bg) = if line.starts_with("@@") {
        (t.link, mix(t.well, t.link, 0.09))
    } else if line.starts_with('+') && !line.starts_with("+++") {
        (t.ok, t.ok_soft)
    } else if line.starts_with('-') && !line.starts_with("---") {
        (t.err, t.err_soft)
    } else {
        (t.muted, Color::TRANSPARENT)
    };
    col().w_full().px(10.0).py(1.0).fill(bg).child(
        text(if line.is_empty() { " " } else { line })
            .font(k.ty.mono)
            .color(fg)
            .wrap_anywhere()
            .selectable(true)
            .selection_color(k.selection()),
    )
}

fn windowed_diff(key: &str, lines: Vec<String>, k: &Kit, t: &PocketTokens) -> El {
    use crate::app_state::DesktopState;
    use std::hash::{DefaultHasher, Hash, Hasher};
    use std::rc::Rc;

    let mut revision = DefaultHasher::new();
    lines.hash(&mut revision);
    let count = lines.len();
    let doc: Rc<[String]> = lines.into();
    let rows = doc.clone();
    let (kit, tokens) = (k.clone(), *t);
    let prefix = format!("{key}-l-");
    col()
        .key(format!("{key}-lines"))
        .w_full()
        .min_w(0.0)
        .selection_group(true)
        .growth(rune::GrowthSpec {
            edge: rune::edge::NO_MASK,
            ..Default::default()
        })
        .virtual_rows(
            count,
            k.ty.mono.line_height + 2.0,
            move |_: &DesktopState, i| format!("{prefix}{i}").into(),
            move |_: &DesktopState, i| diff_line(&rows[i], &kit, &tokens),
        )
        .virtual_overscan(0.75, 0.35)
        .virtual_row_set_pos(move |i| Some((i + 1, Some(count))))
        .virtual_document_copy(revision.finish(), move |range| {
            let (start, end) = (range.start(), range.end());
            let selected = doc.get(start.row_index()..=end.row_index())?;
            let mut out = String::new();
            for (i, line) in selected.iter().enumerate() {
                if i != 0 {
                    out.push('\n');
                }
                // Empty rows paint a spacer but have no source bytes.
                if !line.is_empty() {
                    let from = if i == 0 { start.byte_offset() } else { 0 };
                    let to = if i + 1 == selected.len() {
                        end.byte_offset()
                    } else {
                        line.len()
                    };
                    out.push_str(line.get(from..to)?);
                }
            }
            Some(out)
        })
}

pub(crate) fn render_diff_well(
    key: String,
    mut lines: Vec<String>,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let hidden = lines.len().saturating_sub(MAX_DIFF_LINES);
    lines.truncate(MAX_DIFF_LINES);
    let mut stack = output_well(&key, k, t).py(4.0);

    // Keep short patches eager. Long patches share the transcript viewport, not a nested scroll.
    if lines.len() > 48 {
        stack = stack.child(windowed_diff(&key, lines, k, t));
    } else {
        stack = stack.selection_group(true);
        for (idx, line) in lines.iter().enumerate() {
            stack = stack.child(diff_line(line, k, t).key(format!("{key}-l-{idx}")));
        }
    }

    with_omission(stack, &key, hidden, "diff lines", k, t)
}

#[cfg(test)]
#[path = "virtual_diff_tests.rs"]
mod virtual_diff_tests;

#[test]
fn output_wells_keep_keys_and_only_show_omissions_for_capped_output() {
    use crate::app_state::DesktopState;
    use crate::theme_kit::build_kit_cached_for_state;
    use rune::{Env, Runtime};

    let state = DesktopState::new(None, None);
    let ground = build_kit_cached_for_state(&state)
        .ext::<DesignTokens>()
        .surface
        .code_bg;
    let mut rt = Runtime::new(
        state,
        |s, _| {
            let k = build_kit_cached_for_state(s);
            let t = k.ext::<PocketTokens>();
            let raw = format!("first\n{}", "x".repeat(MAX_TOOL_OUTPUT_BYTES));
            col()
                .w_full()
                .child(render_ansi_well("ansi".into(), &raw, &k, &t))
                .child(render_mono_well("mono".into(), &raw, &k, &t))
                .child(render_diff_well(
                    "diff".into(),
                    vec!["+ line".into()],
                    &k,
                    &t,
                ))
        },
        (520.0, 300.0),
        Env::new(true, 1.0),
    );
    rt.frame(0.016);
    let elements = rt.elements();
    let find = |key: &str| elements.iter().find(|e| e.key.as_deref() == Some(key));
    for key in ["ansi", "mono", "diff"] {
        assert_eq!(find(key).unwrap().fill, ground, "{key}");
    }
    for key in ["ansi-more", "mono-txt", "mono-more", "diff-l-0"] {
        assert!(find(key).is_some(), "{key}");
    }
    assert!(find("diff-more").is_none());
}

pub(crate) fn status_pill(
    key: String,
    label: &str,
    fg: Color,
    bg: Color,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    el().key(key)
        .px(7.0)
        .py(2.0)
        .radius(t.r_pill)
        .fill(bg)
        .child(text(label).font(k.ty.small_medium).color(fg))
}
