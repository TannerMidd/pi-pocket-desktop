use std::ops::Range;
use std::path::PathBuf;

use pp_protocol::types::{ConversationId, GoalState, HeldItem, InboxItem, WatchState};
use pp_state::{
    AppAction, ColumnWidth, RoomState, SendMode, filter_slash_commands,
};
use rune::{
    Color, Cursor, El, FileDialogOptions, Key, KeyEvent, ScrollSpec, Shadow, SurfaceFit, TextEdit,
    Tx, col, el, row, spacer, text,
};
use rune_kit::{
    Badge, BadgeVariant, Button, ButtonSkin, ButtonVariant, ControlSize, Kit, ScrollBar, TextArea,
};

use crate::app_state::{DesktopState, Overlay, PendingAttachment};
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;

/// Renders the floating Pi Pocket message composer, stacked context strips
/// (plan mode, turn-taking driver, goal/watch pills, held messages, queued inbox,
/// quoted excerpt), and inline `/` command & `@` file autocomplete popup.
pub fn render_composer(s: &DesktopState, room: &RoomState, k: &Kit) -> El {
    let t = *k.ext::<PocketTokens>();
    let room_id = room.header.id;

    let mut column = col().key("composer-column").w_full().gap(6.0);
    match s.app.column_width {
        ColumnWidth::Comfortable => column = column.max_w(860.0),
        ColumnWidth::Wide => column = column.max_w(1200.0),
        ColumnWidth::Full => {}
    }

    // 1. Stacked context bars above the composer card
    if let Some(plan) = &room.plan
        && plan.on
    {
        column = column.child(render_plan_bar(room_id, plan.by.as_deref(), k, &t));
    }

    if room.turns.on {
        column = column.child(render_driver_bar(s, room, k, &t));
    }

    if room.goal.is_some() || room.watch.is_some() {
        column = column.child(render_goal_watch_bar(
            room.goal.as_ref(),
            room.watch.as_ref(),
            k,
            &t,
        ));
    }

    if !room.held.is_empty() {
        column = column.child(render_held_bar(room_id, &room.held, k, &t));
    }

    if !room.inbox.is_empty() {
        column = column.child(render_queued_inbox_strip(room_id, &room.inbox, k, &t));
    }

    if let Some((entry_id, ref excerpt)) = s.app.quoted_entry {
        column = column.child(render_quote_strip(entry_id, excerpt, k, &t));
    }

    // 2. Inline floating autocomplete popup (directly above the composer card)
    if let Some(popup) = render_autocomplete_popup(s, room, k, &t) {
        column = column.child(popup);
    }

    // 3. Main floating composer card
    column = column.child(render_composer_card(s, room, k, &t));

    col()
        .key("composer-wrap")
        .w_full()
        .items_center()
        .px(16.0)
        .pt(6.0)
        .pb(8.0)
        .child(column)
}

// ---------------------------------------------------------------------------
// Context Bars
// ---------------------------------------------------------------------------

fn render_plan_bar(room_id: ConversationId, by: Option<&str>, k: &Kit, t: &PocketTokens) -> El {
    let mut subtitle = String::from("Plan mode · read-only exploration");
    if let Some(name) = by
        && !name.trim().is_empty()
    {
        subtitle.push_str(" · by ");
        subtitle.push_str(name);
    }

    let warn_ink = t.ink_on(t.warn);
    let approve_skin = ButtonSkin::for_variant(k, ButtonVariant::Submit)
        .fill(t.warn)
        .ink(warn_ink)
        .icon(warn_ink)
        .hover(k.on(k.c.submit_hover, t.warn))
        .pressed(k.on(k.c.contrast_pressed, t.warn));

    row()
        .key("composer-plan-bar")
        .w_full()
        .items_center()
        .gap(8.0)
        .px(12.0)
        .py(6.0)
        .radius(t.r_row)
        .fill(t.warn_soft)
        .border(1.0, t.warn.alpha(0.35))
        .child(el().size(7.0, 7.0).radius(3.5).fill(t.warn))
        .child(
            text(subtitle)
                .font(k.ty.text_xsmall_medium)
                .color(t.warn)
                .truncate()
                .grow(1.0),
        )
        .child(
            Button::new("Turn off")
                .variant(ButtonVariant::Ghost)
                .control_size(ControlSize::Mini)
                .on_press(move |s: &mut DesktopState| {
                    s.dispatch(AppAction::SetPlan {
                        id: room_id,
                        on: false,
                    });
                })
                .build(k),
        )
        .child(
            Button::new("Approve plan")
                .control_size(ControlSize::Mini)
                .skin(approve_skin)
                .on_press(move |s: &mut DesktopState| {
                    s.dispatch(AppAction::ApprovePlan(room_id));
                })
                .build(k),
        )
}

fn render_driver_bar(s: &DesktopState, room: &RoomState, k: &Kit, t: &PocketTokens) -> El {
    let room_id = room.header.id;
    let is_me = room.turns.driver.as_deref().is_some_and(|d| {
        (!s.app.user.id.is_empty() && d == s.app.user.id)
            || (!s.app.user.name.is_empty() && d.eq_ignore_ascii_case(&s.app.user.name))
    });

    let label = if is_me {
        "You have the wheel".to_string()
    } else if let Some(driver) = room.turns.driver.as_deref().filter(|d| !d.is_empty()) {
        format!("{driver} is driving")
    } else {
        "Turn-taking active · open wheel".to_string()
    };

    let (action_label, action_name) = if is_me {
        ("Release", "yield")
    } else {
        ("Take wheel", "take")
    };

    let mut bar = row()
        .key("composer-driver-bar")
        .w_full()
        .items_center()
        .gap(8.0)
        .px(12.0)
        .py(6.0)
        .radius(t.r_row)
        .fill(t.card)
        .border(1.0, if is_me { t.ok.alpha(0.35) } else { t.hair })
        .child(
            el().size(7.0, 7.0)
                .radius(3.5)
                .fill(if is_me { t.ok } else { t.link }),
        )
        .child(
            text(label)
                .font(k.ty.text_xsmall_medium)
                .color(if is_me { t.ok } else { t.body })
                .truncate()
                .grow(1.0),
        );

    if !room.turns.asks.is_empty() {
        let asks_label = format!("{} waiting", room.turns.asks.len());
        bar = bar.child(
            Badge::new(asks_label)
                .variant(BadgeVariant::Subtle)
                .non_live()
                .build(k),
        );
    }

    bar.child(
        Button::new(action_label)
            .variant(if is_me {
                ButtonVariant::Outline
            } else {
                ButtonVariant::Neutral
            })
            .control_size(ControlSize::Mini)
            .on_press(move |s: &mut DesktopState| {
                s.dispatch(AppAction::TurnsAction {
                    id: room_id,
                    action: action_name.to_string(),
                });
            })
            .build(k),
    )
}

fn render_goal_watch_bar(
    goal: Option<&GoalState>,
    watch: Option<&WatchState>,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let mut strip = row()
        .key("composer-goal-watch-bar")
        .w_full()
        .items_center()
        .flex_wrap()
        .gap(6.0);

    if let Some(g) = goal {
        let (fg, bg) = status_tint(&g.status, t);
        let mut label = format!("Goal: {}", truncate_chars(&g.command, 48));
        if !g.status.is_empty() {
            label.push_str(" · ");
            label.push_str(&g.status);
        }
        if g.max > 0 {
            label.push_str(&format!(" ({}/{})", g.tries, g.max));
        }
        strip = strip.child(
            row()
                .key("composer-goal-pill")
                .fluid()
                .items_center()
                .gap(6.0)
                .px(9.0)
                .py(4.0)
                .radius(t.r_pill)
                .fill(bg)
                .border(1.0, fg.alpha(0.3))
                .child(el().size(6.0, 6.0).radius(3.0).fill(fg))
                .child(
                    text(label)
                        .font(k.ty.small_medium.mono())
                        .color(fg)
                        .truncate(),
                ),
        );
    }

    if let Some(w) = watch {
        let (fg, bg) = status_tint(&w.status, t);
        let mut label = format!("PR #{}", w.number);
        if !w.title.trim().is_empty() {
            label.push_str(" · ");
            label.push_str(&truncate_chars(&w.title, 36));
        }
        if !w.status.is_empty() {
            label.push_str(" · ");
            label.push_str(&w.status);
        }
        strip = strip.child(
            row()
                .key("composer-watch-pill")
                .fluid()
                .items_center()
                .gap(6.0)
                .px(9.0)
                .py(4.0)
                .radius(t.r_pill)
                .fill(bg)
                .border(1.0, fg.alpha(0.3))
                .child(el().size(6.0, 6.0).radius(3.0).fill(fg))
                .child(text(label).font(k.ty.small_medium).color(fg).truncate()),
        );
    }

    strip
}

fn render_held_bar(
    room_id: ConversationId,
    held: &[HeldItem],
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let header_text = if held.len() == 1 {
        "1 held message".to_string()
    } else {
        format!("{} held messages", held.len())
    };

    let mut container = col()
        .key("composer-held-bar")
        .w_full()
        .gap(4.0)
        .px(10.0)
        .py(6.0)
        .radius(t.r_row)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .child(
            row()
                .w_full()
                .items_center()
                .gap(8.0)
                .child(
                    text(header_text)
                        .font(k.ty.text_xsmall_medium)
                        .color(t.muted),
                )
                .child(spacer())
                .child(
                    Button::new("Send all")
                        .variant(ButtonVariant::Neutral)
                        .control_size(ControlSize::Mini)
                        .on_press(move |s: &mut DesktopState| {
                            s.dispatch(AppAction::HeldSend(room_id));
                        })
                        .build(k),
                ),
        );

    for item in held {
        let key_clone = item.key.clone();
        let mode = parse_send_mode(&item.mode);
        let preview = single_line_preview(&item.text, "(empty)");
        container = container.child(
            row()
                .key(format!("held-item-{}", item.key))
                .w_full()
                .items_center()
                .gap(6.0)
                .px(6.0)
                .py(3.0)
                .radius(t.r_row)
                .fill(t.well)
                .child(mode_badge(mode, k, t))
                .child(
                    text(preview)
                        .font(k.ty.text_xsmall)
                        .color(t.body)
                        .truncate()
                        .grow(1.0),
                )
                .child(dismiss_icon_button(
                    format!("held-drop-{}", item.key),
                    "Drop held message",
                    k,
                    t,
                    move |s: &mut DesktopState| {
                        s.dispatch(AppAction::HeldDrop {
                            id: room_id,
                            key: key_clone.clone(),
                        });
                    },
                )),
        );
    }

    container
}

fn render_queued_inbox_strip(
    room_id: ConversationId,
    inbox: &[InboxItem],
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let mut strip = col()
        .key("composer-inbox-strip")
        .w_full()
        .gap(4.0)
        .px(10.0)
        .py(6.0)
        .radius(t.r_row)
        .fill(t.card)
        .border(1.0, t.hair);

    for item in inbox {
        let submission_id = item.id;
        let current_mode = parse_send_mode(&item.mode);
        let next_mode = current_mode.next();
        let raw_preview = item
            .text
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| item.summary.as_deref().filter(|s| !s.trim().is_empty()))
            .or_else(|| item.label.as_deref().filter(|s| !s.trim().is_empty()))
            .unwrap_or("Queued message");
        let preview = single_line_preview(raw_preview, "Queued message");

        strip = strip.child(
            row()
                .key(format!("inbox-row-{submission_id}"))
                .w_full()
                .items_center()
                .gap(6.0)
                .px(6.0)
                .py(3.0)
                .radius(t.r_row)
                .fill(t.well)
                .child(mode_badge(current_mode, k, t))
                .child(
                    text(preview)
                        .font(k.ty.text_xsmall)
                        .color(t.body)
                        .truncate()
                        .grow(1.0),
                )
                .child(
                    row()
                        .key(format!("inbox-cycle-{submission_id}"))
                        .role("button")
                        .label(format!("Switch queued mode to {}", next_mode.label()))
                        .help(format!("Change mode to {}", next_mode.label()))
                        .cursor(Cursor::Pointer)
                        .hit()
                        .items_center()
                        .gap(4.0)
                        .px(6.0)
                        .py(2.0)
                        .radius(t.r_row)
                        .fill(Color::TRANSPARENT)
                        .hover_fill(k.c.hover)
                        .on_press(move |s: &mut DesktopState| {
                            s.dispatch(AppAction::MoveQueued {
                                id: room_id,
                                submission_id,
                                mode: next_mode,
                            });
                        })
                        .child(icons::svg(&icons::ARROW_RIGHT, 11.0, t.muted))
                        .child(text(next_mode.label()).font(k.ty.small).color(t.muted)),
                )
                .child(dismiss_icon_button(
                    format!("inbox-withdraw-{submission_id}"),
                    "Withdraw queued message",
                    k,
                    t,
                    move |s: &mut DesktopState| {
                        s.dispatch(AppAction::Withdraw {
                            id: room_id,
                            submission_id,
                        });
                    },
                )),
        );
    }

    strip
}

fn render_quote_strip(entry_id: u64, excerpt: &str, k: &Kit, t: &PocketTokens) -> El {
    let preview = single_line_preview(excerpt, "(quoted passage)");
    row()
        .key("composer-quote-strip")
        .w_full()
        .items_center()
        .gap(8.0)
        .px(10.0)
        .py(5.0)
        .radius(t.r_row)
        .fill(t.card)
        .border_sides([1.0, 1.0, 1.0, 3.0], t.link.alpha(0.75))
        .child(
            text(format!("Quoting #{entry_id}"))
                .font(k.ty.small_medium)
                .color(t.link),
        )
        .child(
            text(preview)
                .font(k.ty.text_xsmall)
                .color(t.muted)
                .truncate()
                .grow(1.0),
        )
        .child(dismiss_icon_button(
            "composer-quote-dismiss".to_string(),
            "Clear quote",
            k,
            t,
            |s: &mut DesktopState| {
                s.app.quoted_entry = None;
            },
        ))
}

// ---------------------------------------------------------------------------
// Inline Floating Autocomplete Popup (`/` commands & `@` files)
// ---------------------------------------------------------------------------

#[derive(Clone)]
enum AutocompleteKind {
    Slash(Vec<SlashCandidate>),
    File {
        token_range: Range<usize>,
        files: Vec<String>,
    },
}

#[derive(Clone)]
struct SlashCandidate {
    name: String,
    args_hint: String,
    description: String,
    badge: Option<&'static str>,
}

fn resolve_autocomplete(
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
}

fn handle_composer_key_preview(s: &mut DesktopState, ev: &KeyEvent) -> bool {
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
    let Some(ac) = resolve_autocomplete(&s.composer_edit, room, &s.app.server_meta.extension_commands) else {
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

fn render_autocomplete_popup(
    s: &DesktopState,
    room: &RoomState,
    k: &Kit,
    t: &PocketTokens,
) -> Option<El> {
    let ac = resolve_autocomplete(&s.composer_edit, room, &s.app.server_meta.extension_commands)?;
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
            let mut rows = col().key("ac-slash-rows").w_full().gap(2.0);
            for (idx, item) in items.into_iter().enumerate() {
                let selected = idx == active;
                let cmd_clone = item.clone();

                let mut row_el = row()
                    .key(format!("ac-slash-{}", item.name))
                    .role("option")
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
            let mut rows = col().key("ac-file-rows").w_full().gap(2.0);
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

// ---------------------------------------------------------------------------
// Main Floating Composer Card
// ---------------------------------------------------------------------------

fn render_composer_card(s: &DesktopState, room: &RoomState, k: &Kit, t: &PocketTokens) -> El {
    let room_id = room.header.id;
    let busy = room.is_busy();
    let trimmed = s.composer_edit.text.trim_start();
    let shell_mode = if trimmed.starts_with("!!") {
        Some(false) // private shell
    } else if trimmed.starts_with('!') {
        Some(true) // shared shell
    } else {
        None
    };

    let border_color = if shell_mode.is_some() {
        t.warn.alpha(0.75)
    } else if s.composer_edit.focused {
        t.brand
    } else {
        t.hair_strong
    };

    let card_shadow = Shadow {
        x: 0.0,
        y: 3.0,
        blur: 14.0,
        spread: 0.0,
        color: Color::BLACK.alpha(if t.is_light { 0.07 } else { 0.28 }),
        inset: false,
    };

    let mut card = col()
        .key("composer-card")
        .w_full()
        .radius(14.0)
        .fill(t.card)
        .border(1.0, border_color)
        .box_shadow(card_shadow)
        .on_drop_files(
            move |s: &mut DesktopState, paths: &[PathBuf], _tx: &mut Tx| {
                for path in paths {
                    s.enqueue_attachment_upload(room_id, path.clone());
                }
            },
        );

    // Shell mode banner inside top of composer card
    if let Some(shared_with_pi) = shell_mode {
        let (badge_text, desc_text, accent_fg, banner_bg) = if shared_with_pi {
            (
                "$ !",
                "Direct shell · shared with Pi",
                t.warn,
                t.warn_soft,
            )
        } else {
            (
                "$ !!",
                "Private shell · hidden from Pi",
                t.spark,
                t.spark.alpha(0.12),
            )
        };
        card = card.child(
            row()
                .key("composer-shell-banner")
                .w_full()
                .items_center()
                .gap(8.0)
                .px(12.0)
                .py(5.0)
                .fill(banner_bg)
                .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
                .child(icons::svg(&icons::TERMINAL, 12.5, accent_fg))
                .child(
                    Badge::new(badge_text)
                        .mono()
                        .non_live()
                        .colors(accent_fg.alpha(0.18), accent_fg, Some(accent_fg.alpha(0.35)))
                        .build(k),
                )
                .child(
                    text(desc_text)
                        .font(k.ty.text_xsmall_medium)
                        .color(accent_fg),
                ),
        );
    }

    let mut inner = col()
        .key("composer-card-inner")
        .w_full()
        .px(12.0)
        .pt(10.0)
        .pb(8.0);

    // Pending attachment chips row above input
    if !s.pending_attachments.is_empty() {
        inner = inner.child(render_pending_attachments_row(s, k, t));
    }

    // Native Rune multi-line TextArea
    let placeholder = if busy {
        "Steer or queue a follow-up…"
    } else {
        "Ask Pi anything…"
    };

    let editor = TextArea::new(&s.composer_edit)
        .width(None)
        .auto_grow(1, 8)
        .plain()
        .placeholder(placeholder)
        .on_key_preview(|s: &mut DesktopState, ev: &KeyEvent, _tx: &mut Tx| {
            handle_composer_key_preview(s, ev)
        })
        .on_edit(|s: &mut DesktopState| &mut s.composer_edit)
        .on_change(|s: &mut DesktopState, _tx: &mut Tx| {
            s.save_current_draft();
            s.autocomplete_idx = 0;
        })
        .on_submit(|s: &mut DesktopState, _tx: &mut Tx| {
            if !has_blocking_attachments(s) {
                s.submit_composer();
            }
        })
        .build(k);

    inner = inner.child(el().w_full().child(editor));

    // Inline `@file` "Send along" toggle chip when text contains @file path or file pill
    if shell_mode.is_none() && has_at_file_mention(&s.composer_edit) {
        inner = inner.child(render_inline_files_strip(s.composer_inline_files, k, t));
    }

    // Bottom toolbar row inside the composer card
    let toolbar = render_composer_toolbar(s, room, room_id, shell_mode.is_some(), k, t);
    inner = inner.child(toolbar);

    card.child(inner)
}

fn render_pending_attachments_row(s: &DesktopState, k: &Kit, t: &PocketTokens) -> El {
    let mut chips = row()
        .key("composer-attachments-row")
        .w_full()
        .flex_wrap()
        .items_center()
        .gap(6.0)
        .pb(6.0);

    for att in &s.pending_attachments {
        chips = chips.child(render_attachment_chip(s, att, k, t));
    }

    chips
}

fn render_attachment_chip(
    s: &DesktopState,
    att: &PendingAttachment,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let local_id = att.local_id;
    let has_err = att.error.is_some();

    let border_color = if has_err {
        t.err.alpha(0.5)
    } else if att.uploading {
        t.warn.alpha(0.35)
    } else {
        t.hair_strong
    };

    let thumb = if let Some(key) = att.preview_key.as_deref()
        && let Some(img) = s.decoded_images.get(key)
    {
        el().size(28.0, 28.0)
            .radius(6.0)
            .clip_rounded(6.0)
            .pixels_fit(img.pixels(), SurfaceFit::Fill)
    } else {
        let icon = if att.mime.starts_with("image/") {
            &icons::EYE
        } else {
            &icons::CLIP
        };
        row()
            .center()
            .size(28.0, 28.0)
            .radius(6.0)
            .fill(t.card_raised)
            .child(icons::svg(icon, 14.0, t.muted))
    };

    let mut meta = row().items_center().gap(5.0).min_w(0.0);
    if att.size > 0 {
        meta = meta.child(
            text(format_byte_size(att.size))
                .font(k.ty.small.mono())
                .color(t.faint),
        );
    }

    if att.uploading {
        meta = meta.child(
            text("uploading…")
                .font(k.ty.small_medium)
                .color(t.warn),
        );
    } else if let Some(err) = &att.error {
        meta = meta.child(
            text(truncate_chars(err, 28))
                .font(k.ty.small_medium)
                .color(t.err)
                .truncate(),
        );
    } else {
        meta = meta.child(el().size(6.0, 6.0).radius(3.0).fill(t.ok));
    }

    let info = col()
        .min_w(0.0)
        .max_w(168.0)
        .gap(1.0)
        .child(
            text(&att.filename)
                .font(k.ty.small_medium)
                .color(if has_err { t.err } else { t.body })
                .truncate(),
        )
        .child(meta);

    row()
        .key(format!("pending-att-{local_id}"))
        .items_center()
        .gap(7.0)
        .pl(5.0)
        .pr(6.0)
        .py(4.0)
        .radius(9.0)
        .fill(if has_err { t.err_soft } else { t.well })
        .border(1.0, border_color)
        .child(thumb)
        .child(info)
        .child(dismiss_icon_button(
            format!("pending-att-remove-{local_id}"),
            "Remove attachment",
            k,
            t,
            move |s: &mut DesktopState| {
                s.pending_attachments.retain(|a| a.local_id != local_id);
            },
        ))
}

fn render_inline_files_strip(inline_on: bool, k: &Kit, t: &PocketTokens) -> El {
    let label = if inline_on {
        "Send @files along: On"
    } else {
        "Send @files along: Off"
    };
    let (fill, border, fg) = if inline_on {
        (t.brand_soft, t.brand.alpha(0.45), t.brand)
    } else {
        (t.well, t.hair, t.muted)
    };

    row()
        .key("composer-inline-files-row")
        .w_full()
        .items_center()
        .pt(4.0)
        .child(
            row()
                .key("composer-inline-files-pill")
                .role("button")
                .label(label)
                .help("Include contents of @mentioned files inline with your message")
                .cursor(Cursor::Pointer)
                .hit()
                .preserve_focus_on_press(true)
                .items_center()
                .gap(5.0)
                .px(9.0)
                .py(3.0)
                .radius(t.r_pill)
                .fill(fill)
                .hover_fill(if inline_on { t.brand.alpha(0.22) } else { t.card_raised })
                .border(1.0, border)
                .on_press(|s: &mut DesktopState| {
                    s.composer_inline_files = !s.composer_inline_files;
                })
                .child(icons::svg(&icons::CLIP, 12.5, fg))
                .child(text(label).font(k.ty.small_medium).color(fg)),
        )
}

fn render_composer_toolbar(
    s: &DesktopState,
    room: &RoomState,
    room_id: ConversationId,
    is_shell: bool,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let plan_on = room.plan.as_ref().is_some_and(|p| p.on);
    let busy = room.is_busy();
    let is_empty = s.composer_edit.text.trim().is_empty();
    let is_subagent = room.header.kind == "subagent";

    let uploading_any = s.pending_attachments.iter().any(|a| a.uploading);
    let error_any = s.pending_attachments.iter().any(|a| a.error.is_some());
    let has_ready_attachments = s.pending_attachments.iter().any(|a| a.uploaded.is_some());
    let blocked_by_attachments = uploading_any || error_any;
    let can_submit = (!is_empty || has_ready_attachments) && !blocked_by_attachments;

    // Left controls: Attach, Model + Thinking pill, Plan pill (non-subagent), History Search, Compact/queue pill
    let mut left = row()
        .key("composer-toolbar-left")
        .items_center()
        .gap(6.0)
        .shrink()
        .min_w(0.0);

    // Attach button
    left = left.child(
        row()
            .key("composer-attach-btn")
            .role("button")
            .label("Attach files")
            .help("Attach files (or drag and drop onto composer)")
            .cursor(Cursor::Pointer)
            .hit()
            .center()
            .size(28.0, 28.0)
            .radius(8.0)
            .fill(Color::TRANSPARENT)
            .hover_fill(t.card_raised)
            .on_press(move |_s: &mut DesktopState, tx: &mut Tx| {
                tx.open_files(
                    FileDialogOptions {
                        title: "Attach files".into(),
                        ..Default::default()
                    },
                    move |s: &mut DesktopState, res, _| {
                        if let Ok(Some(paths)) = res {
                            for p in paths {
                                s.enqueue_attachment_upload(room_id, p);
                            }
                        }
                    },
                );
            })
            .child(icons::svg(&icons::CLIP, 15.0, t.muted)),
    );

    // Model + Thinking pill
    left = left.child(render_model_chip(room, k, t));

    // Plan mode pill — hidden for subagent rooms (matching Web parity)
    if !is_subagent {
        let plan_fg = if plan_on { t.brand } else { t.muted };
        left = left.child(
            row()
                .key("composer-plan-toggle")
                .role("button")
                .label(if plan_on {
                    "Disable plan mode"
                } else {
                    "Enable plan mode"
                })
                .help("Toggle read-only planning mode (/plan)")
                .cursor(Cursor::Pointer)
                .hit()
                .items_center()
                .h(28.0)
                .gap(5.5)
                .px(10.0)
                .radius(8.0)
                .fill(if plan_on { t.brand_soft } else { t.well })
                .hover_fill(if plan_on {
                    t.brand.alpha(0.22)
                } else {
                    t.card_raised
                })
                .border(
                    1.0,
                    if plan_on {
                        t.brand.alpha(0.45)
                    } else {
                        t.hair
                    },
                )
                .on_press(move |s: &mut DesktopState| {
                    s.dispatch(AppAction::SetPlan {
                        id: room_id,
                        on: !plan_on,
                    });
                })
                .child(icons::svg(&icons::PLAN, 13.0, plan_fg))
                .child(text("Plan").font(k.ty.small_medium).color(plan_fg)),
        );
    }

    // History search button
    left = left.child(
        row()
            .key("composer-history-btn")
            .role("button")
            .label("Search prompt history")
            .help("Prompt history (Ctrl R)")
            .cursor(Cursor::Pointer)
            .hit()
            .center()
            .size(28.0, 28.0)
            .radius(8.0)
            .fill(Color::TRANSPARENT)
            .hover_fill(t.card_raised)
            .on_press(|s: &mut DesktopState| {
                s.open_overlay(Overlay::HistorySearch);
            })
            .child(icons::svg(&icons::HISTORY, 14.5, t.muted)),
    );

    // Compact subtle pill when context >= 70%
    if let Some(pct) = room.context_percent()
        && pct >= 70.0
    {
        let compact_fg = if pct >= 85.0 { t.err } else { t.warn };
        let compact_bg = if pct >= 85.0 { t.err_soft } else { t.warn_soft };
        left = left.child(
            row()
                .key("composer-compact-pill")
                .role("button")
                .label("Compact context")
                .help("Summarize earlier turns to reclaim context window (/compact)")
                .cursor(Cursor::Pointer)
                .hit()
                .items_center()
                .h(28.0)
                .gap(5.0)
                .px(9.0)
                .radius(8.0)
                .fill(compact_bg)
                .hover_fill(compact_fg.alpha(0.22))
                .border(1.0, compact_fg.alpha(0.35))
                .on_press(move |s: &mut DesktopState| {
                    s.dispatch(AppAction::Compact(room_id));
                })
                .child(icons::svg(&icons::COMPACT, 12.5, compact_fg))
                .child(
                    text(format!("Compact · {:.0}%", pct.round()))
                        .font(k.ty.small_medium)
                        .color(compact_fg),
                ),
        );
    } else if !room.inbox.is_empty() {
        left = left.child(
            row()
                .key("composer-queue-badge")
                .items_center()
                .h(24.0)
                .px(8.0)
                .radius(t.r_pill)
                .fill(t.well)
                .border(1.0, t.hair)
                .child(
                    text(format!("{} queued", room.inbox.len()))
                        .font(k.ty.small)
                        .color(t.muted),
                ),
        );
    }

    // Right controls: (when busy: Steer/Queue toggle + circular Stop) + circular coral Send
    let mut right = row()
        .key("composer-toolbar-right")
        .items_center()
        .gap(6.0);

    if busy {
        right = right.child(render_send_mode_segment(s.app.send_mode, k, t));

        right = right.child(
            row()
                .key("composer-stop-btn")
                .role("button")
                .label("Stop generation")
                .help("Stop active generation (Esc twice)")
                .cursor(Cursor::Pointer)
                .hit()
                .center()
                .size(30.0, 30.0)
                .radius(15.0)
                .fill(t.err_soft)
                .hover_fill(t.err.alpha(0.24))
                .border(1.0, t.err.alpha(0.42))
                .on_press(move |s: &mut DesktopState| {
                    s.dispatch(AppAction::Abort(room_id));
                })
                .child(icons::svg(&icons::STOP, 12.0, t.err)),
        );
    }

    let send_help = if error_any {
        "Remove or retry failed attachment before sending"
    } else if uploading_any {
        "Waiting for attachments to finish uploading…"
    } else if is_shell {
        "Run shell command (Enter)"
    } else if busy {
        match s.app.send_mode {
            SendMode::Steer => "Steer current run (Enter)",
            SendMode::FollowUp => "Queue follow-up message (Enter)",
            SendMode::Interrupt => "Interrupt and send (Enter)",
        }
    } else {
        "Send message (Enter)"
    };

    let send_icon = if is_shell {
        &icons::TERMINAL
    } else {
        &icons::SEND
    };
    let send_icon_size = if is_shell {
        13.5
    } else if busy {
        14.5
    } else {
        15.0
    };
    let active_fill = if is_shell { t.warn } else { t.brand };

    let mut send_btn = row()
        .key("composer-send-btn")
        .role("button")
        .label(send_help)
        .help(send_help)
        .center()
        .size(30.0, 30.0)
        .radius(15.0);

    if can_submit {
        send_btn = send_btn
            .cursor(Cursor::Pointer)
            .hit()
            .fill(active_fill)
            .hover_fill(k.on(k.c.submit_hover, active_fill))
            .on_press(|s: &mut DesktopState| {
                if !has_blocking_attachments(s) {
                    s.submit_composer();
                }
            })
            .child(icons::svg(send_icon, send_icon_size, t.brand_ink));
    } else {
        send_btn = send_btn
            .cursor(if blocked_by_attachments {
                Cursor::NotAllowed
            } else {
                Cursor::Default
            })
            .hit()
            .fill(t.card_raised)
            .border(1.0, if error_any { t.err.alpha(0.4) } else { t.hair })
            .child(icons::svg(
                send_icon,
                send_icon_size,
                if error_any { t.err.alpha(0.7) } else { t.faint },
            ));
    }

    right = right.child(send_btn);

    row()
        .key("composer-toolbar")
        .w_full()
        .items_center()
        .gap(8.0)
        .pt(6.0)
        .child(left)
        .child(spacer())
        .child(right)
}

fn render_model_chip(room: &RoomState, k: &Kit, t: &PocketTokens) -> El {
    let model_label = short_model_label(room);
    let thinking = room.agent.thinking_level.trim();
    let show_thinking = !thinking.is_empty() && !thinking.eq_ignore_ascii_case("off");
    let model_help = format!("Switch model and thinking level ({})", icons::mod_chord("M"));

    let mut chip = row()
        .key("composer-model-chip")
        .role("button")
        .label(format!("Model: {model_label}"))
        .help(model_help)
        .cursor(Cursor::Pointer)
        .hit()
        .items_center()
        .h(28.0)
        .gap(5.0)
        .px(10.0)
        .radius(8.0)
        .fill(t.well)
        .hover_fill(t.card_raised)
        .border(1.0, t.hair)
        .shrink()
        .min_w(0.0)
        .on_press(|s: &mut DesktopState| {
            s.model_filter_edit.clear();
            s.open_overlay(Overlay::ModelPicker);
        })
        .child(
            text(model_label)
                .font(k.ty.small_medium)
                .color(t.text)
                .truncate(),
        );

    if show_thinking {
        chip = chip
            .child(text("·").font(k.ty.small).color(t.faint))
            .child(
                text(thinking.to_ascii_lowercase())
                    .font(k.ty.small)
                    .color(t.muted),
            );
    }

    chip.child(icons::svg(&icons::CHEVRON_DOWN, 12.0, t.muted))
}

fn render_send_mode_segment(active: SendMode, k: &Kit, t: &PocketTokens) -> El {
    let mut seg = row()
        .key("composer-send-mode-segment")
        .items_center()
        .gap(2.0)
        .padding(2.0)
        .radius(t.r_pill)
        .fill(t.well)
        .border(1.0, t.hair);

    let options: &[(SendMode, &str)] = if active == SendMode::Interrupt {
        &[
            (SendMode::Steer, "Steer"),
            (SendMode::FollowUp, "Queue"),
            (SendMode::Interrupt, "Interrupt"),
        ]
    } else {
        &[(SendMode::Steer, "Steer"), (SendMode::FollowUp, "Queue")]
    };

    for &(mode, short_label) in options {
        let is_active = mode == active;
        let active_fg = match mode {
            SendMode::Steer => t.brand,
            SendMode::FollowUp => t.text,
            SendMode::Interrupt => t.warn,
        };
        seg = seg.child(
            row()
                .key(format!("send-mode-{}", mode.as_api_str()))
                .role("button")
                .label(format!("Send mode: {short_label}"))
                .help(match mode {
                    SendMode::Steer => "Deliver immediately to steer the active turn",
                    SendMode::FollowUp => "Queue message as a follow-up after this turn",
                    SendMode::Interrupt => "Interrupt active generation and send now",
                })
                .cursor(Cursor::Pointer)
                .hit()
                .items_center()
                .px(8.0)
                .py(3.0)
                .radius(t.r_pill)
                .fill(if is_active {
                    t.card_raised
                } else {
                    Color::TRANSPARENT
                })
                .hover_fill(if is_active { t.card_raised } else { k.c.hover })
                .on_press(move |s: &mut DesktopState| {
                    s.app.send_mode = mode;
                })
                .child(
                    text(short_label)
                        .font(if is_active {
                            k.ty.small_medium
                        } else {
                            k.ty.small
                        })
                        .color(if is_active { active_fg } else { t.muted }),
                ),
        );
    }

    seg
}

// ---------------------------------------------------------------------------
// Small Helpers
// ---------------------------------------------------------------------------

fn has_blocking_attachments(s: &DesktopState) -> bool {
    s.pending_attachments
        .iter()
        .any(|att| att.uploading || att.error.is_some())
}

fn has_at_file_mention(edit: &TextEdit) -> bool {
    if edit.pills().any(|(_, id)| id.starts_with("file:")) {
        return true;
    }
    for token in edit.text.split_whitespace() {
        let cleaned = token.trim_matches(|c: char| {
            matches!(c, '(' | ')' | '[' | ']' | '{' | '}' | ',' | ';' | '"' | '\'')
        });
        if let Some(rest) = cleaned.strip_prefix('@')
            && !rest.is_empty()
            && !rest.contains('@')
            && (rest.contains('/') || rest.contains('.'))
        {
            return true;
        }
    }
    false
}

fn format_byte_size(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.1} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.0} KB", (b / KB).round().max(1.0))
    } else {
        format!("{bytes} B")
    }
}

fn short_model_label(room: &RoomState) -> String {
    if let Some(m) = &room.agent.model
        && !m.model_id.trim().is_empty()
    {
        return m
            .model_id
            .rsplit('/')
            .next()
            .unwrap_or(&m.model_id)
            .to_string();
    }
    if let Some(name) = room
        .agent
        .model_name
        .as_deref()
        .filter(|n| !n.trim().is_empty())
    {
        return name.to_string();
    }
    "Select model".to_string()
}

fn parse_send_mode(raw: &str) -> SendMode {
    match raw.trim().to_ascii_lowercase().as_str() {
        "followup" | "follow_up" | "follow-up" | "queue" => SendMode::FollowUp,
        "interrupt" => SendMode::Interrupt,
        _ => SendMode::Steer,
    }
}

fn mode_badge(mode: SendMode, k: &Kit, t: &PocketTokens) -> El {
    let (fill, fg) = match mode {
        SendMode::Steer => (t.link.alpha(0.14), t.link),
        SendMode::FollowUp => (t.card_raised, t.muted),
        SendMode::Interrupt => (t.warn_soft, t.warn),
    };
    Badge::new(mode.label())
        .non_live()
        .colors(fill, fg, Some(fg.alpha(0.3)))
        .build(k)
}

fn status_tint(status: &str, t: &PocketTokens) -> (Color, Color) {
    let s = status.trim().to_ascii_lowercase();
    if matches!(s.as_str(), "pass" | "passed" | "success" | "done" | "clean" | "ok") {
        (t.ok, t.ok_soft)
    } else if matches!(s.as_str(), "fail" | "failed" | "error" | "failing") {
        (t.err, t.err_soft)
    } else {
        (t.warn, t.warn_soft)
    }
}

fn dismiss_icon_button(
    key: String,
    a11y_label: &'static str,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    row()
        .key(key)
        .role("button")
        .label(a11y_label)
        .cursor(Cursor::Pointer)
        .hit()
        .center()
        .size(20.0, 20.0)
        .radius(t.r_row)
        .fill(Color::TRANSPARENT)
        .hover_fill(k.c.hover)
        .on_press(on_press)
        .child(icons::svg(&icons::CLOSE, 12.0, t.muted))
}

fn single_line_preview(raw: &str, fallback: &str) -> String {
    let collapsed: String = raw
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if collapsed.is_empty() {
        fallback.to_string()
    } else {
        collapsed
    }
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    let mut iter = s.chars();
    let head: String = iter.by_ref().take(max_chars).collect();
    if iter.next().is_some() {
        format!("{head}…")
    } else {
        head
    }
}
