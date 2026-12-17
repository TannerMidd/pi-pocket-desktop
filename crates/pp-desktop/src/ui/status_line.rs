use pp_protocol::types::{AgyRunSummary, AskSomeoneQuestion, ConversationId, UsageSnapshot};
use pp_state::{ActiveModal, ConnectionStatus, InspectorTab, RoomState};
use rune::{Color, Cursor, El, col, el, row, spacer, text};
use rune_kit::Kit;

use crate::app_state::{AgyRunViewerState, DesktopState, Overlay};
use crate::theme_kit::PocketTokens;
use crate::ui::icons;
use crate::worker::BackendCommand;

/// Renders the crisp single-line bottom status footer with interactive pills for
/// connection, context window, Antigravity runs, Ask-Someone, throughput & cache,
/// provider usage, session spend/budget, background jobs, schedules, guard, and shortcuts.
pub fn render_status_line(s: &DesktopState, room: Option<&RoomState>, k: &Kit) -> El {
    let t = *k.ext::<PocketTokens>();
    let narrow = s.app.inspector.is_open();

    // Left cluster: connection dot+host, context pill, AGY runs pill, Ask-Someone pill, presence
    let mut left = row()
        .key("status-left")
        .items_center()
        .gap(if narrow { 7.0 } else { 10.0 })
        .shrink()
        .min_w(0.0)
        .clip_x();

    left = left.child(render_connection_pill(s, k, &t));

    if let Some(r) = room {
        if let Some(pct) = r.context_percent() {
            left = left.child(render_context_pill(pct, k, &t));
        } else if let Some(tokens) = r.stats.context_tokens
            && tokens > 0
        {
            left = left.child(render_context_tokens_pill(tokens, k, &t));
        }

        if let Some(agy_pill) = render_agy_pill(r.header.id, &r.agy_runs, k, &t) {
            left = left.child(agy_pill);
        }

        if let Some(ask_pill) =
            render_ask_someone_pill(r.header.id, &r.ask_someone_questions, k, &t)
        {
            left = left.child(ask_pill);
        }

        if !narrow && r.presence.len() > 1 {
            let count = r.presence.len();
            left = left.child(
                row()
                    .key("status-people")
                    .role("button")
                    .label(format!("{count} people in session"))
                    .help("Open People & side chat")
                    .cursor(Cursor::Pointer)
                    .hit()
                    .items_center()
                    .h(20.0)
                    .gap(5.0)
                    .px(6.0)
                    .radius(t.r_pill)
                    .fill(Color::TRANSPARENT)
                    .hover_fill(k.c.hover)
                    .on_press(|s: &mut DesktopState| {
                        s.open_inspector(InspectorTab::People);
                    })
                    .child(icons::svg(&icons::USERS, 11.5, t.link))
                    .child(
                        text(format!("{count} here"))
                            .font(k.ty.small_medium)
                            .color(t.muted),
                    ),
            );
        }
    }

    // Right cluster: TTFT & tok/s, cache %, provider usage, spend/budget, bg jobs, schedules, guard, shortcuts
    let mut right = row()
        .key("status-right")
        .items_center()
        .gap(if narrow { 7.0 } else { 10.0 });

    if let Some(r) = room {
        // TTFT & tok/s (e.g. `1.1s · 64 t/s`)
        if !narrow
            && let Some(perf) = format_perf_readout(r.stats.ttft_ms, r.stats.tokens_per_sec)
        {
            right = right.child(
                text(perf)
                    .font(k.ty.small.mono())
                    .color(t.muted),
            );
        }

        // Cache % (`cache 61%`)
        if !narrow
            && let Some(rate) = r.stats.cache_rate
            && rate.is_finite()
            && rate >= 0.0
        {
            let pct = if rate <= 1.0 { rate * 100.0 } else { rate };
            right = right.child(
                text(format!("cache {:.0}%", pct.clamp(0.0, 100.0).round()))
                    .font(k.ty.small.mono())
                    .color(t.muted),
            );
        }
    }

    // Provider Usage tightest window pill (e.g. `5h 42%`)
    if let Some(snap) = &s.app.usage_snapshot
        && let Some(usage_pill) = render_usage_tightest_pill(snap, k, &t)
    {
        right = right.child(usage_pill);
    }

    if let Some(r) = room {
        // Spend / Budget pill (`$810.59` or `$12.40/$50.00`)
        let spent = r.header.spend.spent.max(r.stats.cost);
        let budget = r
            .header
            .spend
            .budget
            .or_else(|| s.app.active_session_item().and_then(|item| item.budget));
        if spent > 0.0 || budget.is_some_and(|b| b > 0.0) {
            right = right.child(render_spend_pill(spent, budget, k, &t));
        }

        // Background Jobs pill (`4 jobs`)
        if let Some(jobs_pill) = render_background_jobs_pill(s, r, k, &t) {
            right = right.child(jobs_pill);
        }

        // Scheduled Messages pill (`N sched`)
        if let Some(sched_pill) = render_schedules_pill(r, k, &t) {
            right = right.child(sched_pill);
        }
    }

    // Clickable Guard pill (`guard active` / `guard off`)
    right = right.child(render_guard_pill(s, k, &t));

    // Shortcuts button (platform Mod+/)
    let shortcuts_help = format!("Show keyboard shortcuts ({})", icons::mod_chord("/"));
    right = right.child(
        row()
            .key("status-shortcuts")
            .role("button")
            .label("Keyboard shortcuts")
            .help(shortcuts_help)
            .cursor(Cursor::Pointer)
            .hit()
            .center()
            .size(22.0, 22.0)
            .radius(11.0)
            .fill(Color::TRANSPARENT)
            .hover_fill(k.c.hover)
            .on_press(|s: &mut DesktopState| {
                s.open_overlay(Overlay::Shortcuts);
            })
            .child(icons::svg(&icons::HELP, 13.0, t.muted)),
    );

    row()
        .key("status-line")
        .w_full()
        .h(28.0)
        .items_center()
        .gap(10.0)
        .px(12.0)
        .fill(t.rail)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
        .child(left)
        .child(spacer())
        .child(right)
}

// ---------------------------------------------------------------------------
// Left Cluster Pills
// ---------------------------------------------------------------------------

fn render_connection_pill(s: &DesktopState, k: &Kit, t: &PocketTokens) -> El {
    let (dot_color, label) = match &s.app.connection {
        ConnectionStatus::Connected { url } => {
            let text_label = if s.app.demo_mode {
                "Demo Mode".to_string()
            } else {
                display_host(url)
            };
            (t.ok, text_label)
        }
        ConnectionStatus::Discovering => (t.warn, "Discovering…".to_string()),
        ConnectionStatus::Connecting { url } => {
            (t.warn, format!("Connecting · {}", display_host(url)))
        }
        ConnectionStatus::Reconnecting { attempt, .. } => {
            (t.warn, format!("Reconnecting ({attempt})…"))
        }
        ConnectionStatus::Disconnected => {
            let text_label = if s.app.demo_mode {
                "Demo Mode".to_string()
            } else {
                "Offline".to_string()
            };
            (t.err, text_label)
        }
        ConnectionStatus::Error { message } => {
            let text_label = if message.trim().is_empty() {
                "Connection error".to_string()
            } else {
                format!("Error · {}", message.trim())
            };
            (t.err, text_label)
        }
    };

    row()
        .key("status-connection-pill")
        .role("button")
        .label(format!("Server connection: {label}"))
        .help("Configure Pi Pocket server connection")
        .cursor(Cursor::Pointer)
        .hit()
        .items_center()
        .h(20.0)
        .gap(6.0)
        .px(6.0)
        .radius(t.r_row)
        .fill(Color::TRANSPARENT)
        .hover_fill(k.c.hover)
        .shrink()
        .min_w(0.0)
        .max_w(210.0)
        .on_press(|s: &mut DesktopState| {
            s.run_named_action("connect");
        })
        .child(el().size(6.5, 6.5).radius(3.25).fill(dot_color))
        .child(
            text(label)
                .font(k.ty.small.mono())
                .color(t.muted)
                .truncate(),
        )
}

fn render_context_pill(pct: f32, k: &Kit, t: &PocketTokens) -> El {
    let clamped = pct.clamp(0.0, 100.0);
    let fill_color = if clamped >= 90.0 {
        t.err
    } else if clamped >= 75.0 {
        t.warn
    } else {
        t.brand
    };
    let pct_color = if clamped >= 75.0 { fill_color } else { t.text };
    let frac = (clamped / 100.0).clamp(0.0, 1.0);

    let bar_track = col()
        .w(38.0)
        .h(3.5)
        .radius(1.75)
        .fill(t.hair_strong)
        .clip_rounded(1.75)
        .child(el().w_frac(frac.max(if clamped > 0.0 { 0.04 } else { 0.0 })).h_full().fill(fill_color));

    row()
        .key("status-context-meter")
        .role("button")
        .label(format!("Context window {:.0}% used", clamped.round()))
        .help("Inspect context window, auto-compact & token breakdown")
        .cursor(Cursor::Pointer)
        .hit()
        .items_center()
        .h(20.0)
        .gap(6.0)
        .px(6.0)
        .radius(t.r_row)
        .fill(Color::TRANSPARENT)
        .hover_fill(k.c.hover)
        .on_press(|s: &mut DesktopState| {
            s.sync_auto_compact_edit();
            s.app.active_modal = Some(ActiveModal::ContextInfo);
        })
        .child(text("context").font(k.ty.small).color(t.muted))
        .child(bar_track)
        .child(
            text(format!("{:.0}%", clamped.round()))
                .font(k.ty.small_medium.mono())
                .color(pct_color),
        )
}

fn render_context_tokens_pill(tokens: u64, k: &Kit, t: &PocketTokens) -> El {
    row()
        .key("status-context-tokens")
        .role("button")
        .label("Inspect context usage")
        .help("Inspect context window & token breakdown")
        .cursor(Cursor::Pointer)
        .hit()
        .items_center()
        .h(20.0)
        .gap(5.0)
        .px(6.0)
        .radius(t.r_row)
        .fill(Color::TRANSPARENT)
        .hover_fill(k.c.hover)
        .on_press(|s: &mut DesktopState| {
            s.sync_auto_compact_edit();
            s.app.active_modal = Some(ActiveModal::ContextInfo);
        })
        .child(
            text(format!("context — {}", format_compact_tokens(tokens)))
                .font(k.ty.small.mono())
                .color(t.muted),
        )
}

fn render_agy_pill(
    room_id: ConversationId,
    runs: &[AgyRunSummary],
    k: &Kit,
    t: &PocketTokens,
) -> Option<El> {
    if runs.is_empty() {
        return None;
    }

    let active_runs: Vec<&AgyRunSummary> = runs.iter().filter(|r| is_agy_run_active(r)).collect();
    let active_count = active_runs.len();
    let total_count = runs.len();

    let (is_active, count, direct_run_id) = if active_count == 1 {
        (true, 1, Some(active_runs[0].id.clone()))
    } else if active_count > 1 {
        (true, active_count, None)
    } else if total_count == 1 {
        (false, 1, Some(runs[0].id.clone()))
    } else {
        (false, total_count, None)
    };

    let label = format!("AGY · {count}");
    let help = if is_active {
        format!("{count} active Antigravity run(s) — click to inspect")
    } else {
        format!("{count} Antigravity run(s) — click to view")
    };

    let mut pill = row()
        .key("status-agy-pill")
        .role("button")
        .label(label.clone())
        .help(help)
        .cursor(Cursor::Pointer)
        .hit()
        .items_center()
        .h(20.0)
        .gap(5.0)
        .px(7.0)
        .radius(t.r_pill)
        .fill(if is_active {
            t.brand_soft
        } else {
            Color::TRANSPARENT
        })
        .hover_fill(if is_active {
            t.brand.alpha(0.22)
        } else {
            k.c.hover
        });

    if is_active {
        pill = pill
            .border(1.0, t.brand.alpha(0.38))
            .child(el().size(5.5, 5.5).radius(2.75).fill(t.brand));
    }

    pill = pill.child(
        text(label)
            .font(if is_active {
                k.ty.small_medium.mono()
            } else {
                k.ty.small.mono()
            })
            .color(if is_active { t.brand } else { t.muted }),
    );

    Some(pill.on_press(move |s: &mut DesktopState| {
        if let Some(run_id) = direct_run_id.clone() {
            s.agy_run_viewer = Some(AgyRunViewerState {
                conv_id: room_id,
                run_id: run_id.clone(),
                steps: None,
                raw_mode: false,
                raw_output: None,
                steer_draft: String::new(),
            });
            s.open_overlay(Overlay::AgyRunView);
            s.send_command(BackendCommand::LoadAgySteps {
                conv_id: room_id,
                run_id,
                since: 0,
                r#gen: String::new(),
                tail: 200,
            });
        } else {
            s.open_overlay(Overlay::AgyRuns);
            s.send_command(BackendCommand::LoadAgyRuns { conv_id: room_id });
        }
    }))
}

fn render_ask_someone_pill(
    room_id: ConversationId,
    questions: &[AskSomeoneQuestion],
    k: &Kit,
    t: &PocketTokens,
) -> Option<El> {
    if questions.is_empty() {
        return None;
    }

    let mut unread_answers = 0usize;
    let mut drafts = 0usize;
    let mut sent = 0usize;

    for q in questions {
        let st = q.status.trim().to_ascii_lowercase();
        let has_answer = q.answer.is_some() || st == "answered";
        if has_answer && !q.used {
            unread_answers += 1;
        } else if st == "draft" || (!has_answer && q.link.is_none() && st.is_empty()) {
            drafts += 1;
        } else if !has_answer {
            sent += 1;
        }
    }

    let (label, fg, bg, border) = if unread_answers > 0 {
        (
            format!("{unread_answers} ans"),
            t.brand,
            t.brand_soft,
            Some(t.brand.alpha(0.38)),
        )
    } else if drafts > 0 {
        (
            format!("{drafts} q"),
            t.body,
            t.card_raised,
            Some(t.hair_strong),
        )
    } else if sent > 0 {
        (format!("{sent} out"), t.muted, Color::TRANSPARENT, None)
    } else {
        return None;
    };

    let mut pill = row()
        .key("status-ask-someone-pill")
        .role("button")
        .label(format!("Ask someone: {label}"))
        .help("Open Ask Someone questions & answers")
        .cursor(Cursor::Pointer)
        .hit()
        .items_center()
        .h(20.0)
        .gap(4.0)
        .px(7.0)
        .radius(t.r_pill)
        .fill(bg)
        .hover_fill(if unread_answers > 0 {
            t.brand.alpha(0.22)
        } else {
            k.c.hover
        });

    if let Some(bc) = border {
        pill = pill.border(1.0, bc);
    }

    Some(
        pill.on_press(move |s: &mut DesktopState| {
            s.open_overlay(Overlay::AskSomeone);
            s.send_command(BackendCommand::LoadAskSomeone { conv_id: room_id });
        })
        .child(
            text(label)
                .font(if unread_answers > 0 {
                    k.ty.small_medium.mono()
                } else {
                    k.ty.small.mono()
                })
                .color(fg),
        ),
    )
}

// ---------------------------------------------------------------------------
// Right Cluster Pills
// ---------------------------------------------------------------------------

fn render_usage_tightest_pill(snap: &UsageSnapshot, k: &Kit, t: &PocketTokens) -> Option<El> {
    let mut best: Option<(u32, String, String, String)> = None;

    for prov in &snap.providers {
        for win in &prov.windows {
            let Some(left) = win.left else {
                continue;
            };
            let used_pct = 100u32.saturating_sub(left.min(100));
            let replace = match &best {
                None => true,
                Some((best_used, _, _, _)) => used_pct > *best_used,
            };
            if replace {
                let short_tag = if !win.tag.trim().is_empty() {
                    win.tag.trim().to_string()
                } else if !win.label.trim().is_empty() {
                    win.label.trim().to_string()
                } else {
                    prov.name.trim().to_string()
                };
                best = Some((used_pct, short_tag, prov.name.clone(), win.state.clone()));
            }
        }
    }

    let (used_pct, short_tag, prov_name, win_state) = best?;
    let st_lower = win_state.trim().to_ascii_lowercase();
    let is_red = used_pct >= 95
        || matches!(
            st_lower.as_str(),
            "err" | "error" | "exhausted" | "critical" | "red" | "limited"
        );
    let is_amber = !is_red
        && (used_pct >= 75 || matches!(st_lower.as_str(), "warn" | "warning" | "low" | "yellow"));

    let (fg, bg, border) = if is_red {
        (t.err, t.err_soft, Some(t.err.alpha(0.38)))
    } else if is_amber {
        (t.warn, t.warn_soft, Some(t.warn.alpha(0.35)))
    } else {
        (t.muted, Color::TRANSPARENT, None)
    };

    let label = format!("{short_tag} {used_pct}%");
    let mut pill = row()
        .key("status-usage-pill")
        .role("button")
        .label(format!("Provider usage ({prov_name}): {label}"))
        .help("Inspect provider rate-limit windows & spend")
        .cursor(Cursor::Pointer)
        .hit()
        .items_center()
        .h(20.0)
        .px(6.0)
        .radius(t.r_pill)
        .fill(bg)
        .hover_fill(k.c.hover);

    if let Some(bc) = border {
        pill = pill.border(1.0, bc);
    }

    Some(
        pill.on_press(|s: &mut DesktopState| {
            s.run_named_action("usage-spend");
        })
        .child(
            text(label)
                .font(if is_red || is_amber {
                    k.ty.small_medium.mono()
                } else {
                    k.ty.small.mono()
                })
                .color(fg),
        ),
    )
}

fn render_spend_pill(spent: f64, budget: Option<f64>, k: &Kit, t: &PocketTokens) -> El {
    let (spend_text, color) = match budget {
        Some(b) if b > 0.0 => {
            let col = if spent >= b {
                t.err
            } else if spent >= b * 0.8 {
                t.warn
            } else {
                t.text
            };
            (format!("{}/{}", format_usd(spent), format_usd(b)), col)
        }
        _ => (format_usd(spent), t.text),
    };

    row()
        .key("status-spend")
        .role("button")
        .label(format!("Session spend: {spend_text}"))
        .help("View session spend, budgets & provider usage")
        .cursor(Cursor::Pointer)
        .hit()
        .items_center()
        .h(20.0)
        .px(6.0)
        .radius(t.r_row)
        .fill(Color::TRANSPARENT)
        .hover_fill(k.c.hover)
        .on_press(|s: &mut DesktopState| {
            s.run_named_action("usage-spend");
        })
        .child(text(spend_text).font(k.ty.small_medium.mono()).color(color))
}

fn render_background_jobs_pill(
    s: &DesktopState,
    room: &RoomState,
    k: &Kit,
    t: &PocketTokens,
) -> Option<El> {
    let running_in_room = room
        .background
        .iter()
        .filter(|b| b.status.eq_ignore_ascii_case("running") || b.queued)
        .count();

    let header_jobs = s
        .app
        .active_session_item()
        .map(|item| item.background.unwrap_or(0) as usize + item.background_queued.unwrap_or(0) as usize)
        .unwrap_or(0);

    let running_count = if room.background.is_empty() {
        header_jobs
    } else {
        running_in_room
    };

    let display_count = if running_count > 0 {
        running_count
    } else {
        room.background.len()
    };

    if display_count == 0 {
        return None;
    }

    let label = if display_count == 1 {
        "1 job".to_string()
    } else {
        format!("{display_count} jobs")
    };

    let pill = row()
        .key("status-jobs-pill")
        .role("button")
        .label(format!("Background jobs: {label}"))
        .help("Inspect and control background jobs")
        .cursor(Cursor::Pointer)
        .hit()
        .items_center()
        .h(20.0)
        .gap(5.0)
        .px(8.0)
        .radius(t.r_pill)
        .fill(t.card)
        .hover_fill(k.c.hover)
        .border(1.0, t.hair_strong)
        .on_press(|s: &mut DesktopState| {
            s.run_named_action("background");
        })
        .child(icons::svg(
            &icons::TERMINAL,
            11.5,
            if running_count > 0 { t.ok } else { t.muted },
        ))
        .child(
            text(label)
                .font(k.ty.small_medium.mono())
                .color(if running_count > 0 { t.body } else { t.muted }),
        );

    Some(pill)
}

fn render_schedules_pill(room: &RoomState, k: &Kit, t: &PocketTokens) -> Option<El> {
    let active_count = room
        .schedules
        .iter()
        .filter(|item| {
            item.paused
                .as_ref()
                .is_none_or(|v| v.is_null() || v.as_bool() == Some(false))
        })
        .count();

    if active_count == 0 {
        return None;
    }

    let label = format!("{active_count} sched");
    Some(
        row()
            .key("status-schedules-pill")
            .role("button")
            .label(format!("{active_count} active scheduled message(s)"))
            .help("Manage scheduled prompts for this session")
            .cursor(Cursor::Pointer)
            .hit()
            .items_center()
            .h(20.0)
            .gap(5.0)
            .px(7.0)
            .radius(t.r_pill)
            .fill(t.card)
            .hover_fill(k.c.hover)
            .border(1.0, t.hair)
            .on_press(|s: &mut DesktopState| {
                s.run_named_action("schedules");
            })
            .child(icons::svg(&icons::CLOCK, 11.5, t.muted))
            .child(text(label).font(k.ty.small_medium.mono()).color(t.muted)),
    )
}

fn render_guard_pill(s: &DesktopState, k: &Kit, t: &PocketTokens) -> El {
    let (label, fg, bg, border) = if s.app.guard.enabled {
        if s.app.guard.ready || s.app.guard.available {
            ("guard active", t.ok, t.ok_soft, t.ok.alpha(0.35))
        } else {
            ("guard…", t.warn, t.warn_soft, t.warn.alpha(0.35))
        }
    } else {
        (
            "guard off",
            t.warn.alpha(0.85),
            t.warn.alpha(0.08),
            t.warn.alpha(0.28),
        )
    };

    row()
        .key("status-guard")
        .role("button")
        .label(format!("Guard status: {label}"))
        .help("Configure safety guard & extensions")
        .cursor(Cursor::Pointer)
        .hit()
        .items_center()
        .h(20.0)
        .gap(5.0)
        .px(8.0)
        .radius(t.r_pill)
        .fill(bg)
        .hover_fill(if s.app.guard.enabled {
            t.ok.alpha(0.20)
        } else {
            t.warn.alpha(0.16)
        })
        .border(1.0, border)
        .on_press(|s: &mut DesktopState| {
            s.run_named_action("extensions");
        })
        .child(icons::svg(&icons::SHIELD, 12.0, fg))
        .child(text(label).font(k.ty.small_medium).color(fg))
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn is_agy_run_active(run: &AgyRunSummary) -> bool {
    let st = run.status.trim().to_ascii_lowercase();
    if matches!(
        st.as_str(),
        "running" | "queued" | "starting" | "pending" | "active"
    ) {
        return true;
    }
    if matches!(
        st.as_str(),
        "done" | "finished" | "completed" | "failed" | "error" | "stopped" | "cancelled" | "canceled"
    ) {
        return false;
    }
    run.ended_at.is_none() && run.outcome.trim().is_empty()
}

fn format_perf_readout(ttft_ms: Option<u64>, tps: Option<f64>) -> Option<String> {
    let ttft_str = ttft_ms.filter(|&ms| ms > 0).map(|ms| {
        if ms >= 1000 {
            format!("{:.1}s", ms as f64 / 1000.0)
        } else {
            format!("{ms}ms")
        }
    });
    let tps_str = tps
        .filter(|v| v.is_finite() && *v > 0.0)
        .map(|v| format!("{:.0} t/s", v.round()));

    match (ttft_str, tps_str) {
        (Some(a), Some(b)) => Some(format!("{a} · {b}")),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    }
}

fn format_usd(amount: f64) -> String {
    if amount > 0.0 && amount < 0.01 {
        format!("${amount:.3}")
    } else {
        format!("${amount:.2}")
    }
}

fn display_host(url: &str) -> String {
    let trimmed = url.trim().trim_end_matches('/');
    let without_scheme = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .unwrap_or(trimmed);
    if without_scheme.is_empty() {
        "local server".to_string()
    } else {
        without_scheme.to_string()
    }
}

fn format_compact_tokens(tokens: u64) -> String {
    if tokens >= 1_000_000 {
        format!("{:.1}M tok", tokens as f64 / 1_000_000.0)
    } else if tokens >= 1_000 {
        format!("{:.1}k tok", tokens as f64 / 1_000.0)
    } else {
        format!("{tokens} tok")
    }
}
