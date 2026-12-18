use std::ops::Range;

use pp_state::{
    RoomState, SendMode, filter_slash_commands,
};
use rune::{
    Color, Cursor, El, Key, KeyEvent, ScrollSpec, Shadow, TextEdit, col, row, spacer, text,
};
use rune_kit::{
    Badge, BadgeVariant, Kit, ScrollBar,
};

use crate::app_state::DesktopState;
use crate::theme_kit::PocketTokens;

use super::has_blocking_attachments;

// ---------------------------------------------------------------------------
// Inline Floating Autocomplete Popup (`/` commands & `@` files)
// ---------------------------------------------------------------------------

#[derive(Clone)]
pub(super) enum AutocompleteKind {
    Slash(Vec<SlashCandidate>),
    File {
        token_range: Range<usize>,
        files: Vec<String>,
    },
}

#[derive(Clone)]
pub(super) struct SlashCandidate {
    name: String,
    args_hint: String,
    description: String,
    badge: Option<&'static str>,
}

pub(super) fn sync_autocomplete_dismissal(s: &mut DesktopState) {
    let text = s.composer_edit.text.as_str();
    if !text.starts_with('/') || text == "/" {
        s.autocomplete_hide_slash = false;
    }
    let trailing_at_start = find_trailing_at_token(&s.composer_edit).map(|(r, _)| r.start);
    if s.autocomplete_hidden_mention.is_some()
        && s.autocomplete_hidden_mention != trailing_at_start
    {
        s.autocomplete_hidden_mention = None;
    }
}

pub(super) fn resolve_autocomplete_for_state(
    s: &DesktopState,
    room: &RoomState,
) -> Option<AutocompleteKind> {
    let ac = resolve_autocomplete(
        &s.composer_edit,
        room,
        &s.app.server_meta.extension_commands,
    )?;
    match &ac {
        AutocompleteKind::Slash(_) if s.autocomplete_hide_slash => None,
        AutocompleteKind::File { token_range, .. }
            if s.autocomplete_hidden_mention == Some(token_range.start) =>
        {
            None
        }
        _ => Some(ac),
    }
}

pub(super) fn active_autocomplete_option_key(
    s: &DesktopState,
    room: &RoomState,
) -> Option<String> {
    let ac = resolve_autocomplete_for_state(s, room)?;
    match ac {
        AutocompleteKind::Slash(items) => {
            let active = s.autocomplete_idx.min(items.len().checked_sub(1)?);
            Some(format!("ac-slash-{}", items[active].name))
        }
        AutocompleteKind::File { files, .. } => {
            let active = s.autocomplete_idx.min(files.len().checked_sub(1)?);
            Some(format!("ac-file-{active}"))
        }
    }
}

pub(super) fn resolve_autocomplete(
    edit: &TextEdit,
    room: &RoomState,
    ext_commands: &[pp_protocol::types::ExtensionCommandInfo],
) -> Option<AutocompleteKind> {
    let text = edit.text.as_str();
    if text.is_empty() {
        return None;
    }

    // Slash commands: starts with '/' and contains no whitespace yet
    if text.starts_with('/') && !text.contains(char::is_whitespace) {
        let needle = text.strip_prefix('/').unwrap_or("").to_ascii_lowercase();
        let mut items: Vec<SlashCandidate> = Vec::new();
        let mut seen_names: Vec<String> = Vec::new();

        for cmd in filter_slash_commands(text) {
            seen_names.push(cmd.name.to_ascii_lowercase());
            items.push(SlashCandidate {
                name: cmd.name.to_string(),
                args_hint: cmd.args_hint.to_string(),
                description: cmd.description.to_string(),
                badge: None,
            });
        }

        // Room custom prompt templates / skills
        let mut prompt_matches: Vec<(i32, SlashCandidate)> = Vec::new();
        for p in &room.prompts {
            let lower_name = p.name.to_ascii_lowercase();
            if seen_names.iter().any(|n| n == &lower_name) {
                continue;
            }
            let score = if needle.is_empty() {
                Some(0)
            } else if lower_name.starts_with(&needle) {
                Some(200)
            } else if lower_name.contains(&needle) {
                Some(100)
            } else if p.description.to_ascii_lowercase().contains(&needle) {
                Some(50)
            } else {
                None
            };
            if let Some(sc) = score {
                let badge = if p.skill == Some(true) {
                    Some("skill")
                } else {
                    Some("prompt")
                };
                prompt_matches.push((
                    sc,
                    SlashCandidate {
                        name: p.name.clone(),
                        args_hint: p.argument_hint.clone().unwrap_or_default(),
                        description: p.description.clone(),
                        badge,
                    },
                ));
            }
        }
        // Server-registered extension slash commands
        for ec in ext_commands {
            let lower_name = ec.name.to_ascii_lowercase();
            if seen_names.iter().any(|n| n == &lower_name) {
                continue;
            }
            let score = if needle.is_empty() {
                Some(-1)
            } else if lower_name.starts_with(&needle) {
                Some(180)
            } else if lower_name.contains(&needle) {
                Some(90)
            } else if ec.description.to_ascii_lowercase().contains(&needle) {
                Some(40)
            } else {
                None
            };
            if let Some(sc) = score {
                seen_names.push(lower_name);
                prompt_matches.push((
                    sc,
                    SlashCandidate {
                        name: ec.name.clone(),
                        args_hint: ec.args.clone().unwrap_or_default(),
                        description: ec.description.clone(),
                        badge: Some("ext"),
                    },
                ));
            }
        }
        prompt_matches.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.name.cmp(&b.1.name)));
        items.extend(prompt_matches.into_iter().map(|(_, c)| c));
        items.truncate(24);

        if items.is_empty() {
            return None;
        }
        return Some(AutocompleteKind::Slash(items));
    }

    // `@file` mention at the end of composer text
    if let Some((token_range, query)) = find_trailing_at_token(edit) {
        let files = match_room_files(&room.files, query, 24);
        if files.is_empty() {
            return None;
        }
        return Some(AutocompleteKind::File { token_range, files });
    }

    None
}

fn find_trailing_at_token(edit: &TextEdit) -> Option<(Range<usize>, &str)> {
    let text = edit.text.as_str();
    if text.is_empty() || text.ends_with(char::is_whitespace) {
        return None;
    }
    let start = match text.rfind(char::is_whitespace) {
        Some(ws_idx) => {
            let ch_len = text[ws_idx..]
                .chars()
                .next()
                .map_or(1, char::len_utf8);
            ws_idx + ch_len
        }
        None => 0,
    };
    let end = text.len();
    let token = &text[start..end];
    let query = token.strip_prefix('@')?;

    // Do not re-trigger autocomplete on a token that is already a native Rune pill
    if edit.pills().any(|(r, _)| r.start < end && r.end > start) {
        return None;
    }

    Some((start..end, query))
}

fn match_room_files(files: &[String], query: &str, limit: usize) -> Vec<String> {
    if files.is_empty() {
        return Vec::new();
    }
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return files.iter().take(limit).cloned().collect();
    }

    let mut scored: Vec<(i32, &str)> = files
        .iter()
        .filter_map(|path| {
            let score = file_match_score(path, &q)?;
            Some((score, path.as_str()))
        })
        .collect();

    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.len().cmp(&b.1.len())));
    scored
        .into_iter()
        .take(limit)
        .map(|(_, p)| p.to_string())
        .collect()
}

fn file_match_score(path: &str, q_lower: &str) -> Option<i32> {
    let lower = path.to_ascii_lowercase();
    let basename = lower.rsplit('/').next().unwrap_or(&lower);

    if basename == q_lower {
        return Some(1000);
    }
    if basename.starts_with(q_lower) {
        return Some(850 - (basename.len() as i32).min(150));
    }
    if lower.starts_with(q_lower) {
        return Some(750 - (lower.len() as i32).min(150));
    }
    if let Some(pos) = basename.find(q_lower) {
        return Some(650 - (pos as i32).min(120));
    }
    if let Some(pos) = lower.find(q_lower) {
        let boundary = pos > 0 && matches!(lower.as_bytes()[pos - 1], b'/' | b'_' | b'-' | b'.');
        return Some(480 + if boundary { 60 } else { 0 } - (pos as i32).min(150));
    }

    // Subsequence fuzzy fallback
    let mut score = 120i32;
    let mut prev: Option<usize> = None;
    let mut iter = lower.char_indices();
    for qc in q_lower.chars() {
        let mut found = None;
        for (idx, hc) in iter.by_ref() {
            if hc == qc {
                found = Some(idx);
                break;
            }
        }
        let idx = found?;
        if let Some(p) = prev {
            if idx == p + 1 {
                score += 20;
            } else {
                score -= ((idx - p) as i32).min(12);
            }
        }
        prev = Some(idx);
    }
    Some(score.max(1))
}

fn apply_slash_candidate(s: &mut DesktopState, cmd: &SlashCandidate) {
    s.autocomplete_hide_slash = false;
    s.autocomplete_hidden_mention = None;
    if cmd.args_hint.trim().is_empty() {
        s.composer_edit.replace_text(format!("/{}", cmd.name));
        s.autocomplete_idx = 0;
        s.submit_composer();
    } else {
        s.composer_edit.replace_text(format!("/{} ", cmd.name));
        s.save_current_draft();
        s.autocomplete_idx = 0;
    }
}

fn apply_file_candidate(s: &mut DesktopState, token_range: Range<usize>, path: &str) {
    let end = token_range.end.min(s.composer_edit.text.len());
    let start = token_range.start.min(end);
    s.composer_edit
        .replace_with_pill(start..end, format!("file:{path}"), &format!("@{path}"));
    s.composer_edit.insert(" ");
    s.save_current_draft();
    s.autocomplete_idx = 0;
    s.autocomplete_hidden_mention = None;
}

pub(super) fn handle_composer_key_preview(s: &mut DesktopState, ev: &KeyEvent) -> bool {
    // Mod+Enter submits with alternate delivery mode while busy (Steer <-> FollowUp)
    if matches!(ev.key, Key::Enter) && ev.mods.primary() && !ev.mods.shift {
        if !has_blocking_attachments(s) {
            let alt_mode = match s.app.send_mode {
                SendMode::Steer => SendMode::FollowUp,
                SendMode::FollowUp => SendMode::Steer,
                SendMode::Interrupt => SendMode::Steer,
            };
            s.submit_composer_with_mode(alt_mode);
        }
        return true;
    }

    // Up/Down history recall when composer is empty or already browsing sent history
    if !ev.mods.primary() && !ev.mods.alt && !ev.mods.shift && !s.app.sent_history.is_empty() {
        let browsing = s.app.history_idx.is_some();
        let empty = s.composer_edit.text.trim().is_empty();
        if matches!(ev.key, Key::Up) && (empty || browsing) {
            let next_idx = match s.app.history_idx {
                None => s.app.sent_history.len() - 1,
                Some(0) => 0,
                Some(i) => i - 1,
            };
            s.app.history_idx = Some(next_idx);
            let item = s.app.sent_history[next_idx].clone();
            s.composer_edit.replace_text(&item);
            s.save_current_draft();
            return true;
        }
        if matches!(ev.key, Key::Down)
            && browsing
            && let Some(i) = s.app.history_idx
        {
            if i + 1 < s.app.sent_history.len() {
                let next_idx = i + 1;
                s.app.history_idx = Some(next_idx);
                let item = s.app.sent_history[next_idx].clone();
                s.composer_edit.replace_text(&item);
            } else {
                s.app.history_idx = None;
                s.composer_edit.clear();
            }
            s.save_current_draft();
            return true;
        }
    }

    let Some(room) = s.app.active_room() else {
        return false;
    };
    let Some(ac) = resolve_autocomplete_for_state(s, room) else {
        return false;
    };

    let count = match &ac {
        AutocompleteKind::Slash(items) => items.len(),
        AutocompleteKind::File { files, .. } => files.len(),
    };
    if count == 0 {
        return false;
    }

    match ev.key {
        Key::Escape if !ev.mods.primary() && !ev.mods.ctrl && !ev.mods.alt && !ev.mods.shift => {
            match ac {
                AutocompleteKind::Slash(_) => {
                    s.autocomplete_hide_slash = true;
                }
                AutocompleteKind::File { token_range, .. } => {
                    s.autocomplete_hidden_mention = Some(token_range.start);
                }
            }
            s.autocomplete_idx = 0;
            true
        }
        Key::Down => {
            s.autocomplete_idx = (s.autocomplete_idx + 1) % count;
            true
        }
        Key::Up => {
            s.autocomplete_idx = if s.autocomplete_idx == 0 {
                count - 1
            } else {
                s.autocomplete_idx - 1
            };
            true
        }
        Key::Tab => {
            let idx = s.autocomplete_idx.min(count - 1);
            match ac {
                AutocompleteKind::Slash(items) => apply_slash_candidate(s, &items[idx]),
                AutocompleteKind::File { token_range, files } => {
                    apply_file_candidate(s, token_range, &files[idx]);
                }
            }
            true
        }
        Key::Enter if !ev.mods.shift && !ev.mods.cmd && !ev.mods.ctrl && !ev.mods.alt => {
            let idx = s.autocomplete_idx.min(count - 1);
            match ac {
                AutocompleteKind::Slash(items) => apply_slash_candidate(s, &items[idx]),
                AutocompleteKind::File { token_range, files } => {
                    apply_file_candidate(s, token_range, &files[idx]);
                }
            }
            true
        }
        _ => false,
    }
}

pub(super) fn render_autocomplete_popup(
    s: &DesktopState,
    room: &RoomState,
    k: &Kit,
    t: &PocketTokens,
) -> Option<El> {
    let ac = resolve_autocomplete_for_state(s, room)?;
    let shadow = Shadow {
        x: 0.0,
        y: -4.0,
        blur: 16.0,
        spread: 0.0,
        color: Color::BLACK.alpha(if t.is_light { 0.08 } else { 0.32 }),
        inset: false,
    };

    let scroll_key = match &ac {
        AutocompleteKind::Slash(_) => "ac-slash-scroll",
        AutocompleteKind::File { .. } => "ac-file-scroll",
    };

    let (title, list_el) = match ac {
        AutocompleteKind::Slash(items) => {
            let active = s.autocomplete_idx.min(items.len().saturating_sub(1));
            let mut rows = col()
                .key("ac-slash-rows")
                .role("listbox")
                .label("Slash commands")
                .w_full()
                .gap(2.0);
            for (idx, item) in items.into_iter().enumerate() {
                let selected = idx == active;
                let cmd_clone = item.clone();

                let mut row_el = row()
                    .key(format!("ac-slash-{}", item.name))
                    .role("option")
                    .a11y_selected(selected)
                    .w_full()
                    .items_center()
                    .gap(8.0)
                    .px(10.0)
                    .py(6.0)
                    .radius(t.r_row)
                    .fill(if selected { t.brand_soft } else { Color::TRANSPARENT })
                    .hover_fill(if selected { t.brand_soft } else { k.c.hover })
                    .cursor(Cursor::Pointer)
                    .hit()
                    .preserve_focus_on_press(true)
                    .on_press(move |s: &mut DesktopState| {
                        apply_slash_candidate(s, &cmd_clone);
                    })
                    .child(
                        text(format!("/{}", item.name))
                            .font(k.ty.ui_medium.mono())
                            .color(if selected { t.brand } else { t.text })
                            .truncate(),
                    );

                if !item.args_hint.is_empty() {
                    row_el = row_el.child(
                        text(item.args_hint)
                            .font(k.ty.small.mono())
                            .color(t.faint)
                            .truncate(),
                    );
                }

                if let Some(badge_label) = item.badge {
                    row_el = row_el.child(
                        Badge::new(badge_label)
                            .variant(BadgeVariant::Accent)
                            .non_live()
                            .build(k),
                    );
                }

                row_el = row_el.child(
                    text(item.description)
                        .font(k.ty.text_xsmall)
                        .color(t.muted)
                        .truncate()
                        .grow(1.0),
                );

                rows = rows.child(row_el);
            }
            ("Slash commands", rows)
        }
        AutocompleteKind::File { token_range, files } => {
            let active = s.autocomplete_idx.min(files.len().saturating_sub(1));
            let mut rows = col()
                .key("ac-file-rows")
                .role("listbox")
                .label("Attach workspace file")
                .w_full()
                .gap(2.0);
            for (idx, path) in files.into_iter().enumerate() {
                let selected = idx == active;
                let path_clone = path.clone();
                let range_clone = token_range.clone();
                let (dir_part, file_name) = match path.rsplit_once('/') {
                    Some((d, f)) => (Some(d.to_string()), f.to_string()),
                    None => (None, path.clone()),
                };

                let mut row_el = row()
                    .key(format!("ac-file-{idx}"))
                    .role("option")
                    .a11y_selected(selected)
                    .w_full()
                    .items_center()
                    .gap(8.0)
                    .px(10.0)
                    .py(6.0)
                    .radius(t.r_row)
                    .fill(if selected { t.brand_soft } else { Color::TRANSPARENT })
                    .hover_fill(if selected { t.brand_soft } else { k.c.hover })
                    .cursor(Cursor::Pointer)
                    .hit()
                    .preserve_focus_on_press(true)
                    .on_press(move |s: &mut DesktopState| {
                        apply_file_candidate(s, range_clone.clone(), &path_clone);
                    })
                    .child(
                        text("@")
                            .font(k.ty.small_medium.mono())
                            .color(if selected { t.brand } else { t.link }),
                    )
                    .child(
                        text(file_name)
                            .font(k.ty.ui_medium.mono())
                            .color(if selected { t.text } else { t.body })
                            .truncate(),
                    );

                if let Some(dir) = dir_part {
                    row_el = row_el.child(
                        text(dir)
                            .font(k.ty.small.mono())
                            .color(t.faint)
                            .truncate_middle()
                            .grow(1.0),
                    );
                }

                rows = rows.child(row_el);
            }
            ("Attach workspace file", rows)
        }
    };

    let scrollable_list = col()
        .key(scroll_key)
        .w_full()
        .min_h(0.0)
        .max_h(260.0)
        .scroll(ScrollSpec::default())
        .child(list_el)
        .scroll_bar(k);

    Some(
        col()
            .key("composer-autocomplete-popup")
            .w_full()
            .min_h(0.0)
            .padding(6.0)
            .gap(4.0)
            .radius(t.r_card)
            .fill(t.card_raised)
            .border(1.0, t.hair_strong)
            .box_shadow(shadow)
            .child(
                row()
                    .w_full()
                    .items_center()
                    .px(8.0)
                    .py(2.0)
                    .child(text(title).font(k.ty.small_medium).color(t.muted))
                    .child(spacer())
                    .child(
                        text("↑↓ select · Tab / ↵ insert")
                            .font(k.ty.small)
                            .color(t.faint),
                    ),
            )
            .child(scrollable_list),
    )
}

#[cfg(test)]
mod tests {
    use rune::{Env, Key, KeyEvent, Mods, Runtime};

    use crate::app_state::DesktopState;
    use crate::worker::LaunchConfig;

    fn chat_runtime() -> Runtime<DesktopState> {
        let cfg = LaunchConfig {
            url: None,
            token: None,
            data_dir: None,
            repo_dir: std::path::PathBuf::from("/mnt/games/Development/pi-pocket"),
            auto_spawn: false,
            access_mode: None,
            demo_scene: Some("chat".into()),
        };
        let mut rt = crate::build_app(cfg).headless_runtime((1280.0, 800.0), Env::new(true, 1.0));
        rt.frame(0.0);
        // Ensure active room has files so `@` produces popup rows, and is idle for blur test.
        rt.update(|s, _| {
            if let Some(room) = s.app.active_room_mut() {
                room.live.busy = false;
                if room.files.is_empty() {
                    room.files = vec![
                        "README.md".into(),
                        "Cargo.toml".into(),
                        "src/main.rs".into(),
                        "src/lib.rs".into(),
                        "docs/guide.md".into(),
                        "package.json".into(),
                    ];
                }
            }
        });
        rt.frame(0.016);
        rt
    }

    fn focus_composer(rt: &mut Runtime<DesktopState>) {
        let placeholder = if rt.state.app.active_room().is_some_and(|r| r.is_busy()) {
            "Steer or queue a follow-up…"
        } else {
            "Ask Pi anything…"
        };
        rt.click_by_role_in("composer-card", "textbox", placeholder);
        rt.frame(0.032);
        assert!(
            rt.state.composer_edit.focused,
            "composer textarea must be focused"
        );
    }

    fn popup_open(rt: &Runtime<DesktopState>) -> bool {
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.key.as_deref() == Some("composer-autocomplete-popup"))
    }

    fn popup_a11y_issues(rt: &Runtime<DesktopState>, prefix: &str) -> Vec<String> {
        rt.a11y_audit()
            .into_iter()
            .filter(|issue| {
                matches!(
                    issue.rule.as_str(),
                    "focus-role-mismatch" | "unnamed-control" | "duplicate-sibling-name"
                ) && issue.key.as_deref().is_some_and(|k| {
                    k.starts_with(prefix) || k == "composer-autocomplete-popup"
                })
            })
            .map(|issue| format!("{issue:?}"))
            .collect()
    }

    #[test]
    fn sb01_escape_closes_at_popup_keeps_focus_and_fixes_a11y() {
        let mut rt = chat_runtime();
        focus_composer(&mut rt);

        rt.key(KeyEvent {
            key: Key::Text("@".into()),
            mods: Mods::NONE,
        });
        rt.frame(0.048);
        assert!(popup_open(&rt), "`@` must open autocomplete popup");

        let issues = popup_a11y_issues(&rt, "ac-file-");
        assert!(
            issues.is_empty(),
            "`@` popup rows must have 0 role/name a11y issues, got {}: {issues:?}",
            issues.len()
        );

        // First Escape dismisses popup and keeps focus in composer.
        rt.key(KeyEvent {
            key: Key::Escape,
            mods: Mods::NONE,
        });
        rt.frame(0.064);
        assert!(
            !popup_open(&rt),
            "Escape with `@` popup open must close the popup"
        );
        assert!(
            rt.state.composer_edit.focused,
            "Escape closing `@` popup must keep focus in the composer"
        );

        // Typing continues into the focused composer and does not immediately re-open the hidden `@`.
        rt.key(KeyEvent {
            key: Key::Text("a".into()),
            mods: Mods::NONE,
        });
        rt.frame(0.080);
        assert_eq!(rt.state.composer_edit.text, "@a");
        assert!(
            !popup_open(&rt),
            "typing onto a dismissed `@` mention must keep popup closed"
        );

        // Second Escape (popup already closed) does what Escape did before (blurs idle composer).
        rt.key(KeyEvent {
            key: Key::Escape,
            mods: Mods::NONE,
        });
        rt.frame(0.096);
        assert!(
            !rt.state.composer_edit.focused,
            "second Escape with popup closed must blur idle composer as before"
        );
    }

    #[test]
    fn sb01_escape_closes_slash_popup_keeps_focus_and_fixes_a11y() {
        let mut rt = chat_runtime();
        // Make room busy so we also verify first Escape does not arm double-Esc abort,
        // while second Escape does.
        rt.update(|s, _| {
            if let Some(room) = s.app.active_room_mut() {
                room.live.busy = true;
            }
        });
        rt.frame(0.032);
        focus_composer(&mut rt);

        rt.key(KeyEvent {
            key: Key::Text("/".into()),
            mods: Mods::NONE,
        });
        rt.frame(0.048);
        assert!(popup_open(&rt), "`/` must open slash autocomplete popup");

        let issues = popup_a11y_issues(&rt, "ac-slash-");
        assert!(
            issues.is_empty(),
            "`/` popup rows must have 0 role/name a11y issues, got {}: {issues:?}",
            issues.len()
        );

        // First Escape dismisses slash popup, keeps focus, and does NOT arm double-Esc abort.
        rt.key(KeyEvent {
            key: Key::Escape,
            mods: Mods::NONE,
        });
        rt.frame(0.064);
        assert!(
            !popup_open(&rt),
            "Escape with `/` popup open must close the popup"
        );
        assert!(
            rt.state.composer_edit.focused,
            "Escape closing `/` popup must keep focus in the composer"
        );
        assert!(
            rt.state.app.esc_pressed_at.is_none(),
            "first Escape closing `/` popup must not arm double-Esc abort"
        );

        // Typing onto the dismissed `/` keeps it hidden; deleting back to `/` re-opens it.
        rt.key(KeyEvent {
            key: Key::Text("m".into()),
            mods: Mods::NONE,
        });
        rt.frame(0.080);
        assert_eq!(rt.state.composer_edit.text, "/m");
        assert!(
            !popup_open(&rt),
            "typing after dismissing `/` must keep popup hidden"
        );
        rt.key(KeyEvent {
            key: Key::Backspace,
            mods: Mods::NONE,
        });
        rt.frame(0.096);
        assert_eq!(rt.state.composer_edit.text, "/");
        assert!(
            popup_open(&rt),
            "deleting back to `/` must allow slash popup to re-open"
        );

        // Dismiss again, then second Escape does what Escape did before (blurs composer).
        rt.key(KeyEvent {
            key: Key::Escape,
            mods: Mods::NONE,
        });
        rt.frame(0.112);
        assert!(!popup_open(&rt));
        assert!(rt.state.composer_edit.focused);

        rt.key(KeyEvent {
            key: Key::Escape,
            mods: Mods::NONE,
        });
        rt.frame(0.128);
        assert!(
            !rt.state.composer_edit.focused,
            "second Escape with popup closed must blur composer as before"
        );

        // Next Escape with composer unfocused while busy arms double-Esc abort.
        rt.key(KeyEvent {
            key: Key::Escape,
            mods: Mods::NONE,
        });
        rt.frame(0.144);
        assert!(
            rt.state.app.esc_pressed_at.is_some(),
            "Escape after composer blurs while busy must arm double-Esc abort"
        );
    }
}
