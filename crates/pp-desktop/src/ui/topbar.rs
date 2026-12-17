use pp_protocol::types::SessionListItem;
use pp_state::family::FamilyIndex;
use pp_state::{AppAction, InspectorTab, RoomState, folder_color_hex};
use rune::{Color, Cursor, El, Icon, TextStyle, Tx, col, el, row, text};
use rune_kit::Kit;

use crate::app_state::{DesktopState, Overlay, WorkspaceBoard};
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketTokens, color_u32};
use crate::ui::icons;
use crate::worker::BackendCommand;

fn cwd_basename(cwd: &str) -> &str {
    cwd.trim_end_matches('/')
        .rsplit('/')
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or(cwd)
}

fn has_extension(s: &DesktopState, slug: &str) -> bool {
    s.app.server_meta.extensions.iter().any(|e| {
        e.strip_suffix(".ts")
            .unwrap_or(e)
            .eq_ignore_ascii_case(slug)
    })
}

fn format_thousands(n: u32) -> String {
    let digits = n.to_string();
    let len = digits.len();
    if len <= 3 {
        return digits;
    }
    let mut out = String::with_capacity(len + (len - 1) / 3);
    for (idx, ch) in digits.chars().enumerate() {
        if idx > 0 && (len - idx).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

fn tab_status_dot(
    sess: &SessionListItem,
    folder_color: Color,
    is_unread: bool,
    t: &PocketTokens,
) -> El {
    if sess.approval.is_some() {
        el().size(7.0, 7.0).radius(t.r_pill).fill(t.warn)
    } else if sess.is_failed() || sess.has_failed_agents() || sess.limited.is_some() {
        el().size(7.0, 7.0).radius(t.r_pill).fill(t.err)
    } else if sess.busy || sess.waiting || sess.background.unwrap_or(0) > 0 {
        el().size(7.0, 7.0).radius(t.r_pill).fill(t.brand)
    } else if is_unread {
        el().size(7.0, 7.0).radius(t.r_pill).fill(folder_color)
    } else {
        el().size(7.0, 7.0)
            .radius(t.r_pill)
            .fill(Color::TRANSPARENT)
            .border(1.5, folder_color.alpha(0.65))
    }
}

/// Renders the horizontal numbered session tabs strip (`1..9`).
/// Returns an empty zero-height element when hidden or when no sessions exist.
pub fn render_session_tabs(s: &DesktopState, k: &Kit) -> El {
    if !s.app.show_session_tabs || s.app.sessions.is_empty() {
        return el().key("session-tabs-hidden");
    }

    let t = k.ext::<PocketTokens>();
    let ordered = s.app.ordered_sessions_for_shortcuts();
    if ordered.is_empty() {
        return el().key("session-tabs-empty");
    }

    let mut strip = row()
        .key("session-tabs-scroll")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .h_full()
        .items_center()
        .gap(4.0)
        .scroll_x();

    for (idx, sess) in ordered.into_iter().take(9).enumerate() {
        let sess_id = sess.id;
        let is_active = s.app.active_session == Some(sess_id);
        let is_split = s.app.split_session == Some(sess_id);
        let folder_color = color_u32(folder_color_hex(&sess.cwd));

        let seen = s.app.seen_at.get(&sess_id).copied().unwrap_or(0);
        let is_unread = sess
            .ended_at
            .is_some_and(|e| e.max(sess.updated_at) > seen)
            || sess.chat_at.is_some_and(|c| c > seen);

        let tab_fill = if is_active {
            t.card_raised
        } else if is_split {
            t.card
        } else {
            Color::TRANSPARENT
        };

        let mut tab = row()
            .key(format!("session-tab-{sess_id}"))
            .h(26.0)
            .max_w(196.0)
            .px(8.0)
            .gap(6.0)
            .items_center()
            .radius(t.r_row)
            .fill(tab_fill)
            .border(
                1.0,
                if is_active {
                    t.hair_strong
                } else if is_split {
                    t.hair
                } else {
                    Color::TRANSPARENT
                },
            )
            .hover_fill(if is_active { t.card_raised } else { t.card })
            .cursor(Cursor::Pointer)
            .help(format!(
                "[{}] {} · {}",
                idx + 1,
                sess.display_title(),
                sess.folder_basename()
            ))
            .on_press(move |s: &mut DesktopState| {
                s.select_session(sess_id);
            })
            .child(
                el().w(3.0)
                    .h(14.0)
                    .radius(2.0)
                    .fill(if is_active {
                        folder_color
                    } else {
                        folder_color.alpha(0.65)
                    }),
            )
            .child(
                text(format!("{}", idx + 1))
                    .font(TextStyle::new(10.5, 500.0).mono().lh(14.0))
                    .color(if is_active { t.muted } else { t.faint }),
            )
            .child(tab_status_dot(sess, folder_color, is_unread, &t))
            .child(
                text(sess.display_title())
                    .font(if is_active {
                        k.ty.small_medium
                    } else {
                        k.ty.small
                    })
                    .color(if is_active { t.text } else { t.muted })
                    .truncate()
                    .shrink()
                    .min_w(0.0),
            );

        if is_split && !is_active {
            tab = tab.child(icons::svg(&icons::SPLIT, 11.5, t.link));
        }

        strip = strip.child(tab);
    }

    let new_tab_btn = el()
        .key("session-tab-new")
        .size(24.0, 24.0)
        .center()
        .radius(t.r_row)
        .fill(Color::TRANSPARENT)
        .hover_fill(t.card_raised)
        .cursor(Cursor::Pointer)
        .help("New Session")
        .on_press(|s: &mut DesktopState| {
            s.run_named_action("new-session");
        })
        .child(icons::svg(&icons::PLUS, 13.5, t.muted));

    row()
        .key("session-tabs")
        .w_full()
        .h(34.0)
        .px(10.0)
        .gap(6.0)
        .items_center()
        .fill(t.well)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(strip)
        .child(new_tab_btn)
}

#[allow(clippy::too_many_arguments)]
fn topbar_icon_button(
    key: String,
    glyph: &'static Icon,
    badge: Option<(String, Color, Color, Color)>,
    dot: Option<Color>,
    active: bool,
    tooltip: String,
    t: &PocketTokens,
    on_click: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let (fill, border, fg, hover) = if active {
        (
            t.brand_soft,
            t.brand.alpha(0.38),
            t.brand,
            t.brand.alpha(0.22),
        )
    } else {
        (
            Color::TRANSPARENT,
            Color::TRANSPARENT,
            t.muted,
            t.card_raised,
        )
    };

    let has_extra = badge.is_some() || dot.is_some();
    let mut btn = row()
        .key(key)
        .h(28.0)
        .min_w(if has_extra { 34.0 } else { 28.0 })
        .px(if has_extra { 7.0 } else { 0.0 })
        .gap(4.5)
        .center()
        .radius(7.0)
        .fill(fill)
        .border(1.0, border)
        .hover_fill(hover)
        .cursor(Cursor::Pointer)
        .help(tooltip)
        .on_press(on_click)
        .child(icons::svg(glyph, 15.0, fg));

    if let Some(dot_color) = dot {
        btn = btn.child(el().size(6.0, 6.0).radius(t.r_pill).fill(dot_color));
    }

    if let Some((badge_text, badge_fg, badge_bg, badge_border)) = badge {
        btn = btn.child(
            el().min_w(16.0)
                .h(16.0)
                .px(4.5)
                .center()
                .radius(t.r_pill)
                .fill(badge_bg)
                .border(1.0, badge_border)
                .child(
                    text(badge_text)
                        .font(TextStyle::new(9.5, 620.0).mono().lh(11.0))
                        .color(badge_fg),
                ),
        );
    }

    btn
}

fn room_status_dot(s: &DesktopState, room: &RoomState, t: &PocketTokens) -> El {
    let sess = s.app.session_by_id(room.header.id);
    let has_approval =
        !room.approvals.is_empty() || sess.is_some_and(|x| x.approval.is_some() || x.waiting);
    let has_error = sess.is_some_and(|x| x.is_failed() || x.limited.is_some())
        || room.live.limit.is_some();
    let is_busy = room.is_busy() || sess.is_some_and(|x| x.busy);

    if has_approval {
        el().size(14.0, 14.0)
            .radius(t.r_pill)
            .fill(t.warn_soft)
            .border(1.0, t.warn.alpha(0.55))
            .center()
            .child(el().size(6.0, 6.0).radius(t.r_pill).fill(t.warn))
    } else if has_error {
        el().size(14.0, 14.0)
            .radius(t.r_pill)
            .fill(t.err_soft)
            .border(1.0, t.err.alpha(0.55))
            .center()
            .child(el().size(6.0, 6.0).radius(t.r_pill).fill(t.err))
    } else if is_busy {
        el().size(14.0, 14.0)
            .radius(t.r_pill)
            .fill(t.brand_soft)
            .border(1.0, t.brand.alpha(0.45))
            .center()
            .child(el().size(6.5, 6.5).radius(t.r_pill).fill(t.brand))
    } else {
        el().size(8.0, 8.0)
            .radius(t.r_pill)
            .fill(Color::TRANSPARENT)
            .border(1.5, t.muted.alpha(0.65))
    }
}

/// Counts actively running or waiting subagents in a room (matching Pi Pocket Web's
/// topbar live pill predicate: strictly `busy || waiting`, never historical finished runs).
fn active_room_subagent_counts(room: &RoomState) -> (usize, usize) {
    let mut active = 0usize;
    let mut waiting = 0usize;
    for sub in &room.subagents {
        let is_waiting = sub.waiting.unwrap_or(false);
        if is_waiting {
            waiting += 1;
            active += 1;
        } else if sub.busy {
            active += 1;
        }
    }
    (active, waiting)
}

/// Renders the compact conversation header topbar for the active room.
pub fn render_topbar(s: &DesktopState, room: &RoomState, k: &Kit) -> El {
    let t = k.ext::<PocketTokens>();
    let room_id = room.header.id;
    let cwd = if !room.header.cwd.is_empty() {
        room.header.cwd.as_str()
    } else {
        room.agent.cwd.as_str()
    };
    let folder_color = color_u32(folder_color_hex(cwd));
    let folder_name = cwd_basename(cwd);
    let narrow_pane = s.app.inspector.is_open();
    let is_subagent = room.header.kind == "subagent" || room.header.parent.is_some();

    // Title line: status dot + clickable bold session title + plan pill
    let mut title_line = row()
        .key(format!("topbar-title-line-{room_id}"))
        .w_full()
        .min_w(0.0)
        .gap(7.0)
        .items_center()
        .child(room_status_dot(s, room, &t))
        .child(
            el().key(format!("topbar-title-btn-{room_id}"))
                .shrink()
                .min_w(0.0)
                .px(3.0)
                .py(1.0)
                .radius(t.r_row)
                .hover_fill(t.card)
                .cursor(Cursor::Pointer)
                .help("Session actions, rename & archive")
                .on_press(move |s: &mut DesktopState| {
                    s.open_overlay(Overlay::SessionActions {
                        session_id: room_id,
                    });
                })
                .child(
                    text(room.display_title())
                        .font(TextStyle::new(13.5, 620.0).lh(17.0))
                        .color(t.text)
                        .truncate()
                        .shrink()
                        .min_w(0.0),
                ),
        );

    if room.plan.as_ref().is_some_and(|p| p.on) {
        title_line = title_line.child(
            el().key(format!("topbar-plan-{room_id}"))
                .px(6.0)
                .py(1.5)
                .radius(t.r_pill)
                .fill(t.warn_soft)
                .border(1.0, t.warn.alpha(0.42))
                .hover_fill(t.warn.alpha(0.22))
                .cursor(Cursor::Pointer)
                .help("Plan mode active — click to toggle")
                .on_press(|s: &mut DesktopState| {
                    s.run_named_action("toggle-plan");
                })
                .child(text("Plan").font(k.ty.small_medium).color(t.warn)),
        );
    }

    // Subtitle line: Subagent parent jump + model pill, OR folder + git branch + worktree
    let mut sub_line = row()
        .key(format!("topbar-sub-line-{room_id}"))
        .w_full()
        .min_w(0.0)
        .clip_x()
        .gap(6.0)
        .items_center();

    if is_subagent {
        let parent_info = room
            .header
            .parent
            .as_ref()
            .map(|p| {
                let title = if p.title.trim().is_empty() {
                    s.app
                        .session_by_id(p.id)
                        .map(|x| x.display_title().to_string())
                        .unwrap_or_else(|| format!("Session #{}", p.id))
                } else {
                    p.title.clone()
                };
                (p.id, title)
            })
            .or_else(|| {
                let fam = FamilyIndex::build(&s.app.sessions);
                fam.parent_of(room_id).map(|pid| {
                    let title = s
                        .app
                        .session_by_id(pid)
                        .map(|x| x.display_title().to_string())
                        .unwrap_or_else(|| format!("Session #{pid}"));
                    (pid, title)
                })
            });

        if let Some((pid, ptitle)) = parent_info {
            sub_line = sub_line.child(
                row()
                    .key(format!("topbar-subagent-parent-{pid}"))
                    .fluid()
                    .h(20.0)
                    .px(5.0)
                    .items_center()
                    .radius(t.r_row)
                    .fill(Color::TRANSPARENT)
                    .hover_fill(t.card_raised)
                    .cursor(Cursor::Pointer)
                    .hit()
                    .help(format!("Back to {ptitle}"))
                    .on_press(move |s: &mut DesktopState| {
                        s.switch_to_session(pid);
                    })
                    .child(
                        text(format!("subagent of {ptitle}"))
                            .font(TextStyle::new(11.5, 450.0).lh(15.0))
                            .color(t.muted)
                            .truncate()
                            .shrink()
                            .min_w(0.0),
                    ),
            );
        } else {
            sub_line = sub_line.child(
                text("subagent of ?")
                    .key(format!("topbar-subagent-parent-unknown-{room_id}"))
                    .font(TextStyle::new(11.5, 450.0).lh(15.0))
                    .color(t.muted)
                    .truncate()
                    .shrink()
                    .min_w(0.0),
            );
        }

        let model_label = room
            .agent
            .model_name
            .as_deref()
            .filter(|m| !m.trim().is_empty())
            .or_else(|| {
                room.agent
                    .model
                    .as_ref()
                    .map(|m| m.model_id.as_str())
                    .filter(|m| !m.is_empty())
            })
            .unwrap_or("Select model");

        sub_line = sub_line.child(
            row()
                .key(format!("topbar-subagent-model-{room_id}"))
                .fluid()
                .h(21.0)
                .px(7.0)
                .gap(4.0)
                .items_center()
                .radius(t.r_pill)
                .fill(t.card)
                .border(1.0, t.hair)
                .hover_fill(t.card_raised)
                .cursor(Cursor::Pointer)
                .help(format!("Change subagent model ({})", icons::mod_chord("M")))
                .on_press(|s: &mut DesktopState| {
                    s.open_overlay(Overlay::ModelPicker);
                })
                .child(
                    text(model_label)
                        .font(TextStyle::new(10.5, 520.0).mono().lh(13.0))
                        .color(t.muted)
                        .truncate(),
                ),
        );
    } else {
        if !folder_name.is_empty() {
            sub_line = sub_line.child(
                row()
                    .gap(4.5)
                    .items_center()
                    .shrink()
                    .min_w(0.0)
                    .child(el().size(6.0, 6.0).radius(2.0).fill(folder_color))
                    .child(
                        text(folder_name)
                            .font(TextStyle::new(11.0, 480.0).lh(14.0))
                            .color(t.muted)
                            .truncate(),
                    ),
            );
        }

        let branch_label = room
            .branch
            .as_ref()
            .map(|b| b.label())
            .or_else(|| room.header.worktree.as_ref().map(|w| w.branch.as_str()));

        if let Some(branch) = branch_label
            && !branch.is_empty()
        {
            sub_line = sub_line.child(
                row()
                    .key(format!("topbar-branch-{room_id}"))
                    .h(19.0)
                    .px(6.5)
                    .gap(4.0)
                    .items_center()
                    .shrink()
                    .min_w(0.0)
                    .radius(t.r_pill)
                    .fill(t.card)
                    .border(1.0, t.hair)
                    .hover_fill(t.card_raised)
                    .cursor(Cursor::Pointer)
                    .help("Switch Git branch")
                    .on_press(|s: &mut DesktopState| {
                        s.run_named_action("branch-picker");
                    })
                    .child(icons::svg(&icons::BRANCH, 12.0, t.muted))
                    .child(
                        text(branch)
                            .font(TextStyle::new(10.5, 500.0).mono().lh(13.0))
                            .color(t.muted)
                            .truncate()
                            .shrink()
                            .min_w(0.0),
                    ),
            );
        }

        if room.header.worktree.is_some() {
            let cwd_owned = cwd.to_string();
            let wt_label = if narrow_pane { "wt" } else { "worktree" };
            sub_line = sub_line.child(
                el().key(format!("topbar-worktree-{room_id}"))
                    .h(19.0)
                    .px(6.0)
                    .center()
                    .radius(t.r_pill)
                    .fill(t.ok_soft)
                    .border(1.0, t.ok.alpha(0.38))
                    .hover_fill(t.ok.alpha(0.22))
                    .cursor(Cursor::Pointer)
                    .help("Inspect Git worktree")
                    .on_press(move |s: &mut DesktopState| {
                        s.send_command(BackendCommand::LoadWorktreePreview {
                            conv_id: Some(room_id),
                            cwd: Some(cwd_owned.clone()),
                        });
                        s.open_overlay(Overlay::Worktree);
                    })
                    .child(
                        text(wt_label)
                            .font(TextStyle::new(10.0, 560.0).lh(12.0))
                            .color(t.ok),
                    ),
            );
        }
    }

    let left = col()
        .key(format!("topbar-left-{room_id}"))
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .clip_x()
        .gap(2.0)
        .justify_center()
        .child(title_line)
        .child(sub_line);

    // Right cluster: crisp GPU vector icon buttons & refined pills matching Pi Pocket Web
    let mut right = row()
        .key(format!("topbar-right-{room_id}"))
        .gap(3.0)
        .items_center();

    // 1. Changes diff pill (formatted thousands + clean file count + DIFF icon)
    let changed_count = room.changed_files_count();
    let changes_active = s.app.inspector == InspectorTab::Changes;
    if changed_count > 0 {
        let (total_add, total_del) = room.changes.as_ref().map_or((0u32, 0u32), |c| {
            c.files.iter().fold((0u32, 0u32), |(a, d), f| {
                (a + f.added.unwrap_or(0), d + f.removed.unwrap_or(0))
            })
        });

        let mut diff_pill = row()
            .key(format!("topbar-changes-{room_id}"))
            .h(28.0)
            .px(9.0)
            .gap(5.5)
            .items_center()
            .radius(7.0)
            .fill(if changes_active {
                t.brand_soft
            } else {
                t.card
            })
            .border(
                1.0,
                if changes_active {
                    t.brand.alpha(0.38)
                } else {
                    t.hair
                },
            )
            .hover_fill(if changes_active {
                t.brand.alpha(0.22)
            } else {
                t.card_raised
            })
            .cursor(Cursor::Pointer)
            .help("Toggle Changes & Diff inspector (Alt+E)")
            .on_press(|s: &mut DesktopState| s.open_inspector(InspectorTab::Changes))
            .child(icons::svg(
                &icons::DIFF,
                14.0,
                if changes_active { t.brand } else { t.muted },
            ));

        if narrow_pane {
            diff_pill = diff_pill.child(
                text(format_thousands(changed_count as u32))
                    .font(TextStyle::new(11.0, 560.0).mono().lh(14.0))
                    .color(if changes_active { t.brand } else { t.text }),
            );
        } else {
            let files_word = if changed_count > 99 {
                format!("{} files", format_thousands(changed_count as u32))
            } else if changed_count == 1 {
                "1 file changed".to_string()
            } else {
                format!("{changed_count} files changed")
            };
            diff_pill = diff_pill.child(
                text(files_word)
                    .font(TextStyle::new(11.0, 520.0).lh(14.0))
                    .color(if changes_active { t.brand } else { t.text }),
            );
        }

        if total_add > 0 {
            diff_pill = diff_pill.child(
                text(format!("+{}", format_thousands(total_add)))
                    .font(TextStyle::new(11.0, 560.0).mono().lh(14.0))
                    .color(t.ok),
            );
        }
        if total_del > 0 && !narrow_pane {
            diff_pill = diff_pill.child(
                text(format!("-{}", format_thousands(total_del)))
                    .font(TextStyle::new(11.0, 560.0).mono().lh(14.0))
                    .color(t.err),
            );
        }
        right = right.child(diff_pill);
    } else {
        right = right.child(topbar_icon_button(
            format!("topbar-changes-{room_id}"),
            &icons::DIFF,
            None,
            None,
            changes_active,
            "Toggle Changes & Diff inspector (Alt+E)".into(),
            &t,
            |s: &mut DesktopState| s.open_inspector(InspectorTab::Changes),
        ));
    }

    // 2. Browser icon (when pocket-browser enabled)
    let browser_enabled = has_extension(s, "pocket-browser")
        || room.browser.as_ref().is_some_and(|b| b.available);
    if browser_enabled {
        let browser_open = room.browser.as_ref().is_some_and(|b| b.open);
        right = right.child(topbar_icon_button(
            format!("topbar-browser-{room_id}"),
            &icons::GLOBE,
            None,
            if browser_open { Some(t.ok) } else { None },
            s.app.inspector == InspectorTab::Browser,
            "Toggle Live Browser preview (Alt+B)".into(),
            &t,
            |s: &mut DesktopState| s.open_inspector(InspectorTab::Browser),
        ));
    }

    // 2b. Design Studio icon (when pocket-design enabled or room has HTML artifacts)
    let design_artifacts_count = s.design_artifacts_for(room_id).len();
    let design_enabled = has_extension(s, "pocket-design")
        || has_extension(s, "design")
        || design_artifacts_count > 0;
    if design_enabled {
        let design_badge = if design_artifacts_count > 0 {
            Some((
                design_artifacts_count.to_string(),
                t.muted,
                t.well,
                t.hair,
            ))
        } else {
            None
        };
        right = right.child(topbar_icon_button(
            format!("topbar-design-{room_id}"),
            &icons::ARTIFACT,
            design_badge,
            None,
            s.app.inspector == InspectorTab::Design,
            "Toggle Design Studio (/design-open)".into(),
            &t,
            |s: &mut DesktopState| s.run_named_action("design"),
        ));
    }

    // 3. Files icon
    right = right.child(topbar_icon_button(
        format!("topbar-files-{room_id}"),
        &icons::FILE,
        None,
        None,
        s.app.inspector == InspectorTab::Files,
        "Toggle Workspace Files inspector".into(),
        &t,
        |s: &mut DesktopState| s.open_inspector(InspectorTab::Files),
    ));

    // 4. Peeks / Grid icon
    right = right.child(topbar_icon_button(
        format!("topbar-peeks-{room_id}"),
        &icons::GRID,
        None,
        None,
        s.app.inspector == InspectorTab::Peeks,
        "Toggle Live Session Peeks (Alt+P)".into(),
        &t,
        |s: &mut DesktopState| s.open_inspector(InspectorTab::Peeks),
    ));

    // 5. Subagents Live Pill — strictly visible ONLY when active_count > 0 (never historical count!)
    let (active_subagents, waiting_subagents) = active_room_subagent_counts(room);
    if active_subagents > 0 {
        let default_open = waiting_subagents > 0;
        let bar_open = s
            .team_bar_open
            .get(&room_id)
            .copied()
            .unwrap_or(default_open);

        let accent = if waiting_subagents > 0 {
            t.warn
        } else {
            t.brand
        };

        let mut pill = row()
            .key(format!("topbar-subagents-live-{room_id}"))
            .h(28.0)
            .px(8.0)
            .gap(5.0)
            .items_center()
            .radius(7.0)
            .fill(if bar_open {
                t.brand_soft
            } else if waiting_subagents > 0 {
                t.warn_soft
            } else {
                t.card
            })
            .border(
                1.0,
                if waiting_subagents > 0 {
                    t.warn.alpha(0.45)
                } else {
                    t.brand.alpha(0.38)
                },
            )
            .hover_fill(if waiting_subagents > 0 {
                t.warn.alpha(0.20)
            } else {
                t.brand.alpha(0.20)
            })
            .cursor(Cursor::Pointer)
            .help("Toggle active subagents bar")
            .on_press(move |s: &mut DesktopState| {
                let cur = s
                    .team_bar_open
                    .get(&room_id)
                    .copied()
                    .unwrap_or(default_open);
                s.team_bar_open.insert(room_id, !cur);
            })
            .child(icons::svg(&icons::CPU, 14.0, accent))
            .child(
                text(active_subagents.to_string())
                    .font(TextStyle::new(11.0, 620.0).mono().lh(13.0))
                    .color(t.text),
            );

        if waiting_subagents > 0 {
            pill = pill.child(
                el().min_w(16.0)
                    .h(16.0)
                    .px(4.5)
                    .center()
                    .radius(t.r_pill)
                    .fill(t.warn)
                    .child(
                        text(format!("!{waiting_subagents}"))
                            .font(TextStyle::new(9.5, 700.0).mono().lh(11.0))
                            .color(t.ink_on(t.warn)),
                    ),
            );
        }

        right = right.child(pill);
    }

    // 6. Tags icon
    let session_tags_count = s
        .app
        .session_tags
        .get(&room_id)
        .map_or(0, Vec::len);
    let tags_badge = if session_tags_count > 0 {
        Some((session_tags_count.to_string(), t.muted, t.well, t.hair))
    } else {
        None
    };
    let tags_active = s.overlay == Some(Overlay::EditTags);
    right = right.child(topbar_icon_button(
        format!("topbar-tags-{room_id}"),
        &icons::TAG,
        tags_badge,
        None,
        tags_active,
        if has_extension(s, "session-tags") || session_tags_count > 0 {
            format!("Edit session tags ({session_tags_count})")
        } else {
            "Edit session tags".into()
        },
        &t,
        move |s: &mut DesktopState| {
            s.tag_edit_ids = vec![room_id];
            s.tag_edit_input.clear();
            s.open_overlay(Overlay::EditTags);
        },
    ));

    // 7. Find icon
    right = right.child(topbar_icon_button(
        format!("topbar-find-{room_id}"),
        &icons::SEARCH,
        None,
        None,
        s.overlay == Some(Overlay::Find),
        format!("Find in session ({})", icons::mod_chord("F")),
        &t,
        |s: &mut DesktopState| s.open_find(""),
    ));

    // 8. People / Chat icon (subtle count pill; coral highlight only when unread)
    let online_count = if !room.presence.is_empty() {
        room.presence.len()
    } else if !room.viewers.is_empty() {
        room.viewers.len()
    } else {
        room.clients as usize
    };
    let seen = s.app.seen_at.get(&room_id).copied().unwrap_or(0);
    let chat_unread = s
        .app
        .session_by_id(room_id)
        .and_then(|x| x.chat_at)
        .is_some_and(|c| c > seen);
    let people_badge = if online_count > 0 {
        if chat_unread {
            Some((
                online_count.to_string(),
                t.brand_ink,
                t.brand,
                t.brand.alpha(0.6),
            ))
        } else {
            Some((online_count.to_string(), t.muted, t.well, t.hair))
        }
    } else {
        None
    };
    right = right.child(topbar_icon_button(
        format!("topbar-people-{room_id}"),
        &icons::USERS,
        people_badge,
        if chat_unread && online_count == 0 {
            Some(t.brand)
        } else {
            None
        },
        s.app.inspector == InspectorTab::People,
        "Toggle People, Side Chat & Notes inspector".into(),
        &t,
        |s: &mut DesktopState| s.open_inspector(InspectorTab::People),
    ));

    // 9. Split pane toggle
    right = right.child(topbar_icon_button(
        format!("topbar-split-{room_id}"),
        &icons::SPLIT,
        None,
        None,
        s.app.split_session.is_some(),
        format!("Toggle dual-pane split workspace ({})", icons::mod_chord("\\")),
        &t,
        |s: &mut DesktopState| s.toggle_split_pane(),
    ));

    // 10. Menu button
    let menu_btn = row()
        .key(format!("topbar-menu-{room_id}"))
        .h(28.0)
        .px(8.0)
        .gap(5.0)
        .center()
        .radius(7.0)
        .fill(Color::TRANSPARENT)
        .hover_fill(t.card_raised)
        .cursor(Cursor::Pointer)
        .help("Session & App Menu (Settings, Extensions, Memory, Schedules, Providers)")
        .on_press(|s: &mut DesktopState| s.run_named_action("session-menu"))
        .child(icons::svg(&icons::MORE, 15.0, t.muted))
        .child(text("Menu").font(k.ty.small_medium).color(t.text));

    right = right.child(menu_btn);

    row()
        .key(format!("topbar-{room_id}"))
        .w_full()
        .h(52.0)
        .px(14.0)
        .gap(10.0)
        .items_center()
        .fill(t.pane)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(left)
        .child(right)
}

/// Renders the slim linked sessions & subagents shortcut bar directly below Topbar.
pub fn render_linked_sessions_bar(s: &DesktopState, room: &RoomState, k: &Kit) -> El {
    let room_id = room.header.id;
    let family = FamilyIndex::build(&s.app.sessions);

    let lead_id = family.parent_of(room_id);
    let children = family.children_of(room_id);
    let total_kids = family
        .nodes
        .get(&room_id)
        .map_or(children.len(), |n| n.end.saturating_sub(n.start + 1));
    let has_children = total_kids > 0;
    let subagent_count = room.subagents.len();

    if lead_id.is_none() && total_kids == 0 {
        return el().key("linked-sessions-hidden");
    }

    let t = k.ext::<PocketTokens>();
    let active_kids = family.active_kids(room_id);
    let total_descendants = total_kids;
    let att = family.family_attention(room_id);

    let mut bar = row()
        .key(format!("linked-sessions-bar-{room_id}"))
        .w_full()
        .px(18.0)
        .py(6.0)
        .gap(8.0)
        .items_center()
        .fill(t.panel.alpha(0.55))
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair);

    if let Some(pid) = lead_id {
        let lead_sess = s.app.session_by_id(pid);
        let lead_title = lead_sess
            .map(|x| x.display_title().to_string())
            .unwrap_or_else(|| format!("Session #{pid}"));

        let seen = s.app.seen_at.get(&pid).copied().unwrap_or(0);
        let lead_unread = lead_sess.is_some_and(|x| {
            x.ended_at.is_some_and(|e| e.max(x.updated_at) > seen)
                || x.chat_at.is_some_and(|c| c > seen)
        });

        let mut lead_btn = row()
            .key(format!("linked-lead-btn-{pid}"))
            .h(22.0)
            .px(7.0)
            .gap(5.0)
            .items_center()
            .radius(t.r_row)
            .fill(Color::TRANSPARENT)
            .hover_fill(t.card_raised)
            .cursor(Cursor::Pointer)
            .help(format!("Jump to lead session: {lead_title}"))
            .on_press(move |s: &mut DesktopState| {
                s.switch_to_session(pid);
            })
            .child(icons::svg(&icons::FORK, 13.0, t.muted))
            .child(text("Lead").font(k.ty.small).color(t.muted))
            .child(
                text(lead_title)
                    .font(k.ty.small_medium)
                    .color(t.text)
                    .truncate()
                    .max_w(220.0),
            );

        if lead_unread {
            lead_btn = lead_btn.child(el().size(6.0, 6.0).radius(t.r_pill).fill(t.brand));
        }

        bar = bar.child(lead_btn);
    }

    if has_children {
        let default_filter = if active_kids == 0 {
            "archived".to_string()
        } else {
            "all".to_string()
        };
        let label = if active_kids == 0 {
            format!("Archived links ({total_descendants})")
        } else {
            format!("{active_kids} linked")
        };

        let mut kids_btn = row()
            .key(format!("linked-kids-btn-{room_id}"))
            .h(22.0)
            .px(7.0)
            .gap(5.5)
            .items_center()
            .radius(t.r_row)
            .fill(Color::TRANSPARENT)
            .hover_fill(t.card_raised)
            .cursor(Cursor::Pointer)
            .help("Open Linked Sessions Family Explorer")
            .on_press(move |s: &mut DesktopState| {
                s.open_workspace_board(WorkspaceBoard::Family {
                    root_id: room_id,
                    filter: default_filter.clone(),
                    page: 0,
                });
            })
            .child(icons::svg(&icons::FORK, 13.0, t.muted))
            .child(
                text(label)
                    .font(k.ty.small_medium)
                    .color(if active_kids == 0 { t.muted } else { t.text }),
            );

        if att.waiting > 0 {
            kids_btn = kids_btn.child(
                el().px(5.5)
                    .py(1.0)
                    .radius(t.r_pill)
                    .fill(t.warn_soft)
                    .border(1.0, t.warn.alpha(0.38))
                    .child(
                        text(format!("{} waiting", att.waiting))
                            .font(TextStyle::new(10.0, 600.0).mono().lh(12.0))
                            .color(t.warn),
                    ),
            );
        }

        if att.failed > 0 {
            kids_btn = kids_btn.child(
                el().px(5.5)
                    .py(1.0)
                    .radius(t.r_pill)
                    .fill(t.err_soft)
                    .border(1.0, t.err.alpha(0.38))
                    .child(
                        text(format!("{} failed", att.failed))
                            .font(TextStyle::new(10.0, 600.0).mono().lh(12.0))
                            .color(t.err),
                    ),
            );
        }

        kids_btn = kids_btn.child(icons::svg(&icons::CHEVRON_RIGHT, 12.0, t.muted));

        bar = bar.child(kids_btn);
    }

    bar = bar.child(el().grow(1.0));

    let has_subagents_or_workers = subagent_count > 0
        || active_kids > 0
        || !s.app.subagents_board.is_empty();
    if has_subagents_or_workers {
        let mut board_pill = row()
            .key(format!("linked-subagents-board-{room_id}"))
            .h(22.0)
            .px(8.0)
            .gap(5.0)
            .items_center()
            .radius(t.r_pill)
            .fill(t.card.alpha(0.70))
            .border(1.0, t.hair)
            .hover_fill(t.card_raised)
            .cursor(Cursor::Pointer)
            .help("Open workspace-wide Subagents Board")
            .on_press(|s: &mut DesktopState| {
                s.open_workspace_board(WorkspaceBoard::Subagents);
            })
            .child(icons::svg(&icons::LAYERS, 12.5, t.muted))
            .child(
                text(if subagent_count > 0 {
                    "Subagents"
                } else {
                    "Subagents board"
                })
                .font(k.ty.small_medium)
                .color(t.muted),
            );

        if subagent_count > 0 {
            board_pill = board_pill.child(
                el().px(5.0)
                    .py(0.5)
                    .radius(t.r_pill)
                    .fill(t.well)
                    .child(
                        text(subagent_count.to_string())
                            .font(TextStyle::new(10.0, 540.0).mono().lh(12.0))
                            .color(t.faint),
                    ),
            );
        }

        board_pill = board_pill.child(icons::svg(&icons::ARROW_UP_RIGHT, 11.5, t.faint));
        bar = bar.child(board_pill);
    }

    bar
}

/// Renders the active floating toast notice as a top-center overlay (max 520 pt wide)
/// that does not shift page layout, pauses auto-dismiss on hover, and matches `web/notices.js`.
pub fn render_notices(s: &DesktopState, k: &Kit) -> El {
    let front = s.app.front_notice(s.notice_hovered_id);
    let has_undo_ids = !s.undo_archive_ids.is_empty();

    if front.is_none() && !has_undo_ids {
        return el().key("notices-empty");
    }

    let t = k.ext::<PocketTokens>();
    let (notice_id, message, level_lower, is_undo) = if let Some(n) = front {
        (
            n.id,
            n.message.clone(),
            n.level.to_ascii_lowercase(),
            n.label.as_deref() == Some("Undo") && has_undo_ids,
        )
    } else {
        let count = s.undo_archive_ids.len();
        let msg = if count == 1 {
            "Archived 1 session".to_string()
        } else {
            format!("Archived {count} sessions")
        };
        (0u64, msg, "info".to_string(), true)
    };

    let stacked_count = s.app.notices.len();
    let (accent, border, is_alert) = if level_lower.contains("err") || level_lower == "danger" {
        (t.err, t.err.alpha(0.45), true)
    } else if level_lower.contains("warn") {
        (t.warn, t.warn.alpha(0.45), true)
    } else {
        (t.brand, t.hair_strong, false)
    };

    let lead_icon = if is_alert {
        el().pt(2.0).child(icons::svg(&icons::ALERT, 15.0, accent))
    } else {
        el().pt(5.0).child(
            el().size(8.0, 8.0)
                .radius(t.r_pill)
                .fill(accent)
                .border(2.0, accent.alpha(0.22)),
        )
    };

    let dismiss_btn = el()
        .key(format!("notice-dismiss-{notice_id}"))
        .size(22.0, 22.0)
        .center()
        .radius(t.r_row)
        .fill(Color::TRANSPARENT)
        .hover_fill(t.card_raised)
        .cursor(Cursor::Pointer)
        .hit()
        .help("Dismiss notice")
        .on_press(move |st: &mut DesktopState| {
            if notice_id != 0 {
                st.dismiss_notice_by_id(notice_id);
            } else {
                st.undo_archive_ids.clear();
            }
        })
        .child(icons::svg(&icons::CLOSE, 13.0, t.muted));

    let mut card = row()
        .key(format!("notice-{notice_id}"))
        .w_full()
        .max_w(520.0)
        .min_h(44.0)
        .px(14.0)
        .py(11.0)
        .gap(11.0)
        .items_start()
        .radius(t.r_card)
        .fill(t.panel)
        .border(1.0, border)
        .shadow(
            8.0,
            24.0,
            Color::BLACK.alpha(if t.is_light { 0.14 } else { 0.44 }),
        )
        .hit()
        .on_hover_change(move |st: &mut DesktopState, inside: bool, tx: &mut Tx| {
            if notice_id != 0 {
                st.set_notice_hovered(notice_id, inside, tx);
            }
        })
        .child(lead_icon)
        .child(
            text(message)
                .key(format!("notice-text-{notice_id}"))
                .font(TextStyle::new(13.0, 500.0).lh(18.0))
                .color(t.text)
                .wrap()
                .wrap_anywhere()
                .grow(1.0)
                .shrink()
                .min_w(0.0),
        );

    if stacked_count > 1 {
        card = card.child(
            el().key("notices-clear-all")
                .px(6.0)
                .py(2.0)
                .radius(t.r_pill)
                .fill(t.well)
                .border(1.0, t.hair)
                .hover_fill(t.card_raised)
                .cursor(Cursor::Pointer)
                .hit()
                .help("Clear all notices")
                .on_press(|st: &mut DesktopState| {
                    st.clear_all_notices();
                })
                .child(
                    text(format!("+{}", stacked_count - 1))
                        .font(TextStyle::new(11.0, 540.0).mono().lh(14.0))
                        .color(t.muted),
                ),
        );
    }

    if is_undo {
        card = card.child(
            el().key("notice-undo-archive")
                .px(8.0)
                .py(2.0)
                .radius(t.r_pill)
                .fill(t.brand_soft)
                .border(1.0, t.brand.alpha(0.48))
                .hover_fill(t.brand.alpha(0.24))
                .cursor(Cursor::Pointer)
                .hit()
                .help("Restore archived session(s)")
                .on_press(move |st: &mut DesktopState| {
                    let ids = std::mem::take(&mut st.undo_archive_ids);
                    let restored = ids.len();
                    for id in ids {
                        st.dispatch(AppAction::UpdateSession {
                            id,
                            title: None,
                            archived: Some(false),
                        });
                    }
                    if notice_id != 0 {
                        st.dismiss_notice_by_id(notice_id);
                    }
                    if restored > 0 {
                        st.app.push_notice(
                            "info",
                            if restored == 1 {
                                "Restored 1 archived session".to_string()
                            } else {
                                format!("Restored {restored} archived sessions")
                            },
                        );
                    }
                })
                .child(text("Undo").font(k.ty.small_medium).color(t.brand)),
        );
    }

    card = card.child(dismiss_btn);

    col()
        .key("notices-overlay")
        .absolute(0.0, 0.0)
        .w_full()
        .pt(12.0)
        .px(10.0)
        .items_center()
        .child(card)
}

#[cfg(test)]
mod tests {
    use super::*;
    use pp_protocol::types::SubagentSummary;

    #[test]
    fn format_thousands_inserts_commas() {
        assert_eq!(format_thousands(0), "0");
        assert_eq!(format_thousands(42), "42");
        assert_eq!(format_thousands(999), "999");
        assert_eq!(format_thousands(1_000), "1,000");
        assert_eq!(format_thousands(29_123), "29,123");
        assert_eq!(format_thousands(1_234_567), "1,234,567");
    }

    #[test]
    fn active_subagent_counts_ignore_finished_history() {
        let mut room = RoomState::default();
        for i in 1..=104 {
            room.subagents.push(SubagentSummary {
                conversation_id: i,
                name: format!("done-{i}"),
                busy: false,
                waiting: Some(false),
                ..Default::default()
            });
        }
        assert_eq!(active_room_subagent_counts(&room), (0, 0));

        room.subagents.push(SubagentSummary {
            conversation_id: 200,
            name: "worker-1".into(),
            busy: true,
            waiting: Some(false),
            ..Default::default()
        });
        room.subagents.push(SubagentSummary {
            conversation_id: 201,
            name: "worker-2".into(),
            busy: true,
            waiting: Some(true),
            ..Default::default()
        });
        assert_eq!(active_room_subagent_counts(&room), (2, 1));
    }
}
