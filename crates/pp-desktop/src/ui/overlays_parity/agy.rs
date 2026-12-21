
use pp_protocol::types::{
    AgyRunSummary, ConversationId,
};
use rune::{
    Color, Cursor, El, Icon, ScrollSpec, TextEdit, TextStyle, Tx, col,
    el, row, text,
};
use rune_kit::{AnsiLog, AnsiLogView, Kit, TextInput};
use serde_json::Value;

use crate::app_state::{AgyRunViewerState, DesktopState, Overlay};
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketScrollBar, PocketTokens};
use crate::ui::icons;
use crate::ui::markdown::plain_md;
use crate::worker::BackendCommand;

use crate::ui::overlays::{
    badge_pill, path_basename, push_modal,
};

use super::widgets::{truncate_chars, empty_state_box, parity_modal_header_with_actions, icon_primary_button, trailing_icon_primary_button, icon_secondary_button, icon_danger_button};
use crate::ui::sheets_extensions::render_agy_defaults_sheet;
use super::{EDIT_PREFIX, close_parity_overlay};

// ===========================================================================
// 8. Overlay::AgyRuns & Overlay::AgyRunView (antigravity)
// ===========================================================================

fn is_agy_running(run: &AgyRunSummary) -> bool {
    matches!(
        run.status.to_ascii_lowercase().as_str(),
        "running" | "queued" | "pending" | "starting" | "active"
    ) || (run.ended_at.is_none() && run.outcome.is_empty() && run.status != "finished")
}


/// Owner-wide Antigravity defaults sheet (P-229): model and agent catalogs and guardrails.
pub(super) fn push_agy_defaults(
    overlays: &mut Vec<El>,
    s: &DesktopState,
    k: &Kit,
    t: &PocketTokens,
) {
    let header = parity_modal_header_with_actions(
        &icons::SPARKLE,
        t.spark,
        "Antigravity defaults",
        Some("Owner-wide model, agent & guardrails"),
        Vec::new(),
        k,
    );
    let card = col()
        .w_full()
        .min_h(0.0)
        .child(header)
        .child(render_agy_defaults_sheet(s, k));
    push_modal(
        overlays,
        "agy-defaults",
        860.0,
        820.0,
        false,
        t,
        card,
        close_parity_overlay,
    );
}

pub(super) fn push_agy_runs(overlays: &mut Vec<El>, s: &DesktopState, k: &Kit, t: &PocketTokens) {
    let room = s.app.active_room();
    let cid = room.map(|r| r.header.id);
    let runs: &[AgyRunSummary] = room.map(|r| r.agy_runs.as_slice()).unwrap_or(&[]);

    let header = parity_modal_header_with_actions(
        &icons::SPARKLE,
        t.spark,
        "Antigravity Runs",
        Some(&format!("{} run(s) in session", runs.len())),
        cid.map(|id| {
            icon_secondary_button(&icons::RELOAD, "Refresh", k, t, move |st| {
                st.send_command(BackendCommand::LoadAgyRuns { conv_id: id });
            })
        })
        .into_iter()
        .collect(),
        k,
    );

    let running: Vec<&AgyRunSummary> = runs.iter().filter(|r| is_agy_running(r)).collect();
    let finished: Vec<&AgyRunSummary> = runs.iter().filter(|r| !is_agy_running(r)).collect();

    let mut list_inner = super::sections();
    if cid.is_none() {
        list_inner = list_inner.child(empty_state_box(
            "No active session",
            "Open a session to inspect Antigravity runs.",
            k,
            t,
        ));
    } else if room.is_some_and(|r| r.agy_eligible == Some(false)) {
        list_inner = list_inner.child(empty_state_box(
            "Antigravity unavailable here",
            "Subagent and board conversations are not ordinary sessions.",
            k,
            t,
        ));
    } else if let Some(err) = room.and_then(|r| r.agy_error.as_deref())
        && runs.is_empty()
    {
        list_inner = list_inner.child(empty_state_box(
            "Could not load Antigravity runs",
            err,
            k,
            t,
        ));
    } else if runs.is_empty() {
        list_inner = list_inner.child(empty_state_box(
            "No Antigravity runs",
            "Runs launched via the Antigravity extension appear here.",
            k,
            t,
        ));
    } else if let Some(conv_id) = cid {
        if !running.is_empty() {
            let mut grp = col().w_full().gap(12.0).child(
                text(format!("RUNNING ({})", running.len()))
                    .font(k.ty.ui_medium)
                    .color(t.ok),
            );
            for run in running {
                grp = grp.child(render_agy_run_card(conv_id, run, true, k, t));
            }
            list_inner = list_inner.child(grp);
        }
        if !finished.is_empty() {
            let mut grp = col().w_full().gap(12.0).child(
                text(format!("FINISHED ({})", finished.len()))
                    .font(k.ty.ui_medium)
                    .color(t.faint),
            );
            for run in finished {
                grp = grp.child(render_agy_run_card(conv_id, run, false, k, t));
            }
            list_inner = list_inner.child(grp);
        }
    }

    let card = col().w_full().child(header).child(super::scroll_body(
        "agy-runs-scroll",
        620.0,
        list_inner,
        k,
    ));

    push_modal(
        overlays,
        "agy-runs",
        800.0,
        740.0,
        false,
        t,
        card,
        close_parity_overlay,
    );
}

fn render_agy_run_card(
    conv_id: ConversationId,
    run: &AgyRunSummary,
    running: bool,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let title = run
        .title
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(&run.id);
    let status_lbl = if !run.status.is_empty() {
        run.status.as_str()
    } else if !run.outcome.is_empty() {
        run.outcome.as_str()
    } else if running {
        "running"
    } else {
        "finished"
    };
    let (st_fg, st_bg) = if run.error.is_some() || run.outcome.eq_ignore_ascii_case("failed") {
        (t.err, t.err_soft)
    } else if running {
        (t.ok, t.ok_soft)
    } else {
        (t.muted, t.well)
    };

    let mut meta_parts = Vec::new();
    if let Some(model) = run.model.as_deref().filter(|m| !m.is_empty()) {
        meta_parts.push(model.to_string());
    }
    meta_parts.push(format!("{} tools", run.tool_count));
    if let Some(turns) = run.turns {
        meta_parts.push(format!("{turns} turns"));
    }
    if let Some(last) = run.last_tool.as_deref().filter(|l| !l.is_empty()) {
        meta_parts.push(format!("last: {last}"));
    }

    let run_id_open = run.id.clone();
    let run_id_stop = run.id.clone();

    let mut actions = row().gap(6.0).items_center();
    if running {
        actions = actions.child(icon_danger_button(
            format!("agy-stop-run-{run_id_stop}"),
            &icons::STOP,
            "Stop",
            k,
            t,
            move |st| {
                st.send_command(BackendCommand::StopAgyRun {
                    conv_id,
                    run_id: run_id_stop.clone(),
                });
            },
        ));
    }
    actions = actions.child(trailing_icon_primary_button(
        "Open",
        &icons::ARROW_RIGHT,
        k,
        t,
        move |st| {
            st.agy_run_viewer = Some(Box::new(AgyRunViewerState {
                conv_id,
                run_id: run_id_open.clone(),
                steps: None,
                raw_mode: false,
                raw_output: None,
                steer_draft: String::new(),
            }));
            st.open_overlay(Overlay::AgyRunView);
        },
    ));

    let mut card = col()
        .key(format!("agy-run-{}", run.id))
        .w_full()
        .padding(16.0)
        .gap(6.0)
        .radius(t.r_card)
        .fill(t.card)
        .border(1.0, if running { t.ok.alpha(0.38) } else { t.hair })
        .child(
            row()
                .w_full()
                .gap(8.0)
                .items_center()
                .child(badge_pill(status_lbl, st_fg, st_bg, k, t))
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(3.0)
                        .child(text(title).font(k.ty.ui_medium).color(t.text).truncate())
                        .child(
                            text(meta_parts.join(" · "))
                                .font(k.ty.small)
                                .color(t.muted)
                                .truncate(),
                        ),
                )
                .child(actions),
        );

    if let Some(err) = run.error.as_deref().filter(|e| !e.is_empty()) {
        card = card.child(
            col()
                .w_full()
                .min_w(0.0)
                .padding(12.0)
                .radius(t.r_row)
                .fill(t.err_soft)
                .child(text(err).font(k.ty.small).color(t.err).wrap()),
        );
    }

    card
}

fn agy_friendly_tool_name(raw: &str) -> &str {
    match raw {
        "read_file" => "ReadFile",
        "run_command" => "Shell",
        "edit_file" => "Edit",
        "write_file" => "WriteFile",
        "manage_task" => "Task",
        "schedule" => "Schedule",
        "search_web" => "WebSearch",
        "invoke_subagent" => "Subagent",
        "update_steps" => "Plan",
        "send_message" => "Message",
        "define_subagent" => "DefineSubagent",
        "manage_subagents" => "Subagents",
        "run_workflow" => "Workflow",
        "" => "Tool",
        other => other,
    }
}

fn agy_tool_icon(raw: &str) -> &'static Icon {
    match raw {
        "run_command" | "shell" | "bash" => &icons::TERMINAL,
        "edit_file" | "write_file" => &icons::EDIT,
        "read_file" => &icons::FILE,
        "search_web" => &icons::SEARCH,
        "invoke_subagent" | "define_subagent" | "manage_subagents" => &icons::CPU,
        "update_steps" => &icons::PLAN,
        _ => &icons::TERMINAL,
    }
}

fn agy_fmt_secs(secs: f64) -> String {
    if !secs.is_finite() || secs < 0.0 {
        return String::new();
    }
    if secs >= 60.0 {
        let mins = (secs / 60.0).floor() as u64;
        let rem = (secs % 60.0).round() as u64;
        format!("{mins}m{rem:02}s")
    } else if secs < 10.0 {
        format!("{secs:.1}s")
    } else {
        format!("{}s", secs.round() as u64)
    }
}

fn agy_fmt_tokens(count: u64) -> String {
    if count >= 1_000_000 {
        format!("{:.1}M", count as f64 / 1_000_000.0)
    } else if count >= 1_000 {
        format!("{:.1}k", count as f64 / 1_000.0)
    } else {
        count.to_string()
    }
}

fn agy_usage_total(usage: Option<&Value>) -> u64 {
    let Some(u) = usage else {
        return 0;
    };
    let as_u64 = |k: &str| {
        u.get(k)
            .and_then(|v| v.as_u64().or_else(|| v.as_f64().map(|f| f.max(0.0).round() as u64)))
            .unwrap_or(0)
    };
    let total = as_u64("total");
    if total > 0 {
        total
    } else {
        as_u64("input") + as_u64("output") + as_u64("thinking") + as_u64("cacheRead")
    }
}

fn agy_value_to_string(v: Option<&Value>) -> String {
    match v {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.clone(),
        Some(other) => other.to_string(),
    }
}

fn agy_step_is_open(
    s: &DesktopState,
    step_key: &str,
    default_open: bool,
) -> bool {
    let force_closed_key = format!("!{step_key}");
    if s.agy_expanded_steps.contains(&force_closed_key) {
        false
    } else if s.agy_expanded_steps.contains(step_key) {
        true
    } else {
        s.agy_expand_all || default_open
    }
}

fn toggle_agy_step_open(st: &mut DesktopState, step_key: &str, currently_open: bool) {
    let force_closed_key = format!("!{step_key}");
    if currently_open {
        st.agy_expanded_steps.remove(step_key);
        st.agy_expanded_steps.insert(force_closed_key);
    } else {
        st.agy_expanded_steps.remove(&force_closed_key);
        st.agy_expanded_steps.insert(step_key.to_string());
    }
}

fn agy_tui_chip(label: &str, fg: Color, bg: Color, k: &Kit, t: &PocketTokens) -> El {
    row()
        .px(7.0)
        .py(2.0)
        .items_center()
        .radius(t.r_pill)
        .fill(bg)
        .border(1.0, fg.alpha(0.28))
        .fluid()
        .child(text(label).font(k.ty.mono).color(fg).truncate())
}

fn agy_tui_toolbar_btn(
    key: &str,
    icon: Option<&'static Icon>,
    label: &str,
    active: bool,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let (bg, border, fg) = if active {
        (t.brand_soft, t.brand.alpha(0.45), t.brand)
    } else {
        (t.card, t.hair_strong, t.text)
    };
    let mut btn = row()
        .key(key)
        .min_h(38.0)
        .px(12.0)
        .py(4.5)
        .gap(5.0)
        .items_center()
        .radius(t.r_control)
        .fill(bg)
        .border(1.0, border)
        .hover_fill(if active { t.brand_soft } else { t.card_raised })
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(on_press);
    if let Some(ic) = icon {
        btn = btn.child(icons::svg(ic, 12.5, if active { t.brand } else { t.muted }));
    }
    btn.child(text(label).font(k.ty.mono).color(fg))
}

pub(super) fn push_agy_run_view(overlays: &mut Vec<El>, s: &DesktopState, k: &Kit, t: &PocketTokens) {
    let Some(viewer) = s.agy_run_viewer.as_ref() else {
        push_agy_runs(overlays, s, k, t);
        return;
    };

    let conv_id = viewer.conv_id;
    let run_id = viewer.run_id.clone();
    let raw_mode = viewer.raw_mode;

    let session_runs = s
        .app
        .rooms
        .get(&conv_id)
        .map(|r| r.agy_runs.as_slice())
        .unwrap_or(&[]);
    let run_summary = session_runs.iter().find(|r| r.id == run_id);
    let total_runs = session_runs.len();

    let steps_resp = viewer.steps.as_ref();
    let meta = steps_resp.map(|r| &r.meta);
    let run_val = steps_resp.map(|r| &r.run);

    let run_status = run_val
        .and_then(|v| v.get("status").and_then(Value::as_str))
        .or_else(|| run_summary.map(|r| r.status.as_str()))
        .unwrap_or("");
    let run_outcome = run_val
        .and_then(|v| v.get("outcome").and_then(Value::as_str))
        .or_else(|| run_summary.map(|r| r.outcome.as_str()))
        .unwrap_or("");
    let live = matches!(run_status, "running" | "starting")
        || (run_status.is_empty() && run_summary.is_some_and(is_agy_running));

    let raw_cwd = meta
        .and_then(|m| m.get("cwd").and_then(Value::as_str))
        .filter(|c| !c.is_empty() && *c != "." && *c != "./")
        .or_else(|| run_val.and_then(|r| r.get("cwd").and_then(Value::as_str)))
        .or_else(|| run_summary.map(|r| r.cwd.as_str()))
        .unwrap_or("");
    let folder = path_basename(raw_cwd);

    let model_name = meta
        .and_then(|m| m.get("model").and_then(Value::as_str))
        .or_else(|| run_summary.and_then(|r| r.model.as_deref()))
        .filter(|m| !m.is_empty());
    let agent_name = meta
        .and_then(|m| m.get("agent").and_then(Value::as_str))
        .or_else(|| run_summary.and_then(|r| r.agent.as_deref()))
        .filter(|a| !a.is_empty());
    let mode_name = meta
        .and_then(|m| m.get("mode").and_then(Value::as_str))
        .filter(|m| !m.is_empty());

    let can_steer = live
        && steps_resp
            .and_then(|r| r.steer.get("can").and_then(Value::as_bool))
            .unwrap_or_else(|| run_summary.is_some_and(|r| r.can_steer));
    let steer_reason = steps_resp
        .and_then(|r| r.steer.get("reason").and_then(Value::as_str))
        .or_else(|| run_summary.and_then(|r| r.steer_reason.as_deref()));

    // ── Top TUI Banner (dark monospace terminal header) ─────────────────────
    let title_str = if folder.is_empty() {
        format!("agy · {run_id}")
    } else {
        format!("agy · {run_id} · {folder}/")
    };

    let mut banner_left = row()
        .grow(1.0)
        .min_w(0.0)
        .gap(8.0)
        .items_center()
        .child(text("◆").font(TextStyle::new(13.0, 700.0).lh(16.0)).color(t.brand))
        .child(
            text(title_str)
                .font(k.ty.body_medium.mono())
                .color(t.text)
                .truncate(),
        );
    if let Some(m) = model_name {
        banner_left = banner_left.child(agy_tui_chip(m, t.brand, t.brand_soft, k, t));
    }
    if let Some(a) = agent_name {
        banner_left = banner_left.child(agy_tui_chip(a, t.spark, t.card, k, t));
    }
    if let Some(md) = mode_name {
        banner_left = banner_left.child(agy_tui_chip(md, t.link, t.card, k, t));
    }

    let all_runs_label = if total_runs > 0 {
        format!("All runs ({total_runs})")
    } else {
        "All runs".to_string()
    };

    let banner = row()
        .w_full()
        .px(28.0)
        .py(16.0)
        .gap(10.0)
        .items_center()
        .fill(t.well)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair_strong)
        .child(banner_left)
        .child(agy_tui_toolbar_btn(
            "agy-all-runs-btn",
            Some(&icons::LAYERS),
            &all_runs_label,
            false,
            k,
            t,
            move |st| {
                st.open_overlay(Overlay::AgyRuns);
                st.send_command(BackendCommand::LoadAgyRuns { conv_id });
            },
        ))
        .child(crate::ui::modal::close_button("agy-view-close", "Close", k, close_parity_overlay));

    let mut feed = col().w_full().min_w(0.0).padding(24.0).gap(12.0);

    if raw_mode {
        let rid_raw_load = run_id.clone();
        match viewer.raw_output.as_deref() {
            None => {
                feed = feed.child(
                    col()
                        .w_full()
                        .py(36.0)
                        .gap(10.0)
                        .center()
                        .child(
                            text("Reading raw terminal output…")
                                .font(k.ty.mono)
                                .color(t.muted),
                        )
                        .child(agy_tui_toolbar_btn(
                            "agy-raw-retry",
                            Some(&icons::RELOAD),
                            "Load raw log",
                            false,
                            k,
                            t,
                            move |st| {
                                st.send_command(BackendCommand::LoadAgyRawOutput {
                                    conv_id,
                                    run_id: rid_raw_load.clone(),
                                });
                            },
                        )),
                );
            }
            Some(raw) if raw.trim().is_empty() => {
                feed = feed.child(
                    col()
                        .w_full()
                        .py(36.0)
                        .center()
                        .child(
                            text("It printed nothing yet.")
                                .font(k.ty.mono)
                                .color(t.muted),
                        ),
                );
            }
            Some(raw) => {
                let capped = if raw.len() > 24_000 {
                    let start = raw.len() - 24_000;
                    let safe_start = raw
                        .char_indices()
                        .find(|(idx, _)| *idx >= start)
                        .map(|(idx, _)| idx)
                        .unwrap_or(0);
                    &raw[safe_start..]
                } else {
                    raw
                };
                let ansi = AnsiLog::parse(capped);
                let ansi_view = AnsiLogView::new(&ansi)
                    .plain()
                    .wrap_anywhere(true)
                    .internal_scroll(false)
                    .pad_x(10.0)
                    .pad_y(8.0)
                    .build(k);
                feed = feed.child(
                    col()
                        .key("agy-raw-well")
                        .w_full()
                        .min_w(0.0)
                        .radius(t.r_row)
                        .fill(t.well)
                        .border(1.0, t.hair_strong)
                        .child(ansi_view),
                );
            }
        }
    } else {
        match steps_resp {
            None => {
                feed = feed.child(
                    col()
                        .w_full()
                        .py(48.0)
                        .gap(6.0)
                        .center()
                        .child(text("◆ Reading the run…").font(k.ty.mono).color(t.brand))
                        .child(
                            text("Streaming steps from Antigravity CLI")
                                .font(k.ty.small)
                                .color(t.muted),
                        ),
                );
            }
            Some(resp) => {
                // Opening brief block (`> ...`)
                if let Some(brief) = resp.brief.as_deref().filter(|b| !b.trim().is_empty()) {
                    let brief_long = brief.lines().count() > 3 || brief.chars().count() > 220;
                    let brief_open = s.agy_expanded_steps.contains("__brief__");
                    let shown = if brief_long && !brief_open {
                        truncate_chars(brief, 220)
                    } else {
                        brief.to_string()
                    };
                    let mut brief_col = col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(4.0)
                        .child(text(shown).font(k.ty.mono).color(t.text).wrap());
                    if brief_long {
                        brief_col = brief_col.child(
                            el().key("agy-brief-toggle")
                                .cursor(Cursor::Pointer)
                                .hit()
                                .on_press(|st: &mut DesktopState| {
                                    if !st.agy_expanded_steps.remove("__brief__") {
                                        st.agy_expanded_steps.insert("__brief__".to_string());
                                    }
                                })
                                .child(
                                    text(if brief_open {
                                        "[- collapse task]"
                                    } else {
                                        "[+ expand task]"
                                    })
                                    .font(k.ty.mono)
                                    .color(t.brand),
                                ),
                        );
                    }
                    feed = feed.child(
                        row()
                            .key("agy-brief")
                            .w_full()
                            .min_w(0.0)
                            .px(10.0)
                            .py(8.0)
                            .gap(8.0)
                            .items_start()
                            .radius(t.r_row)
                            .fill(t.well)
                            .border(1.0, t.brand.alpha(0.32))
                            .child(text(">").font(k.ty.mono).color(t.brand))
                            .child(brief_col),
                    );
                }

                // Delivered steering messages
                for (si, steer) in resp
                    .steers
                    .iter()
                    .enumerate()
                    .filter(|(_, st)| st.get("delivered").and_then(Value::as_bool) == Some(true))
                {
                    feed = feed.child(render_agy_steer_line(si, steer, k, t));
                }

                // Trimmed / earlier folded summary
                if resp.gone > 0 {
                    feed = feed.child(
                        text(format!(
                            "··· oldest {}B of log trimmed",
                            agy_fmt_tokens(resp.gone)
                        ))
                        .font(k.ty.mono)
                        .color(t.faint),
                    );
                }
                if let Some(earlier) = resp.earlier.as_ref() {
                    let count = earlier.get("count").and_then(Value::as_u64).unwrap_or(0);
                    let summary = earlier
                        .get("summary")
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    if count > 0 {
                        let rid_full = run_id.clone();
                        feed = feed.child(
                            row()
                                .key("agy-earlier-fold")
                                .w_full()
                                .px(10.0)
                                .py(6.0)
                                .gap(6.0)
                                .items_center()
                                .radius(t.r_row)
                                .fill(t.well)
                                .border(1.0, t.hair)
                                .hover_fill(t.card)
                                .cursor(Cursor::Pointer)
                                .hit()
                                .on_press(move |st: &mut DesktopState| {
                                    st.send_command(BackendCommand::LoadAgySteps {
                                        conv_id,
                                        run_id: rid_full.clone(),
                                        since: 0,
                                        r#gen: String::new(),
                                        tail: 0,
                                    });
                                })
                                .child(
                                    text(format!(
                                        "··· {count} earlier steps ({summary}) · load all"
                                    ))
                                    .font(k.ty.mono)
                                    .color(t.muted),
                                ),
                        );
                    }
                }

                // Find newest plan key (defaults open like run-view.js)
                let newest_plan_key: Option<String> = resp
                    .steps
                    .iter()
                    .rev()
                    .find(|st| {
                        st.get("kind")
                            .or_else(|| st.get("type"))
                            .and_then(Value::as_str)
                            == Some("plan")
                    })
                    .and_then(|st| st.get("key").and_then(Value::as_str))
                    .map(String::from);

                if resp.steps.is_empty() {
                    feed = feed.child(
                        col()
                            .w_full()
                            .py(28.0)
                            .center()
                            .child(
                                text(if live {
                                    "Waiting for first step from Antigravity…"
                                } else {
                                    "No steps recorded for this run."
                                })
                                .font(k.ty.mono)
                                .color(t.muted),
                            ),
                    );
                } else {
                    for (idx, step) in resp.steps.iter().enumerate() {
                        if let Some(el_step) = render_agy_tui_step(
                            s,
                            conv_id,
                            &run_id,
                            idx,
                            step,
                            live,
                            newest_plan_key.as_deref(),
                            k,
                            t,
                        ) {
                            feed = feed.child(el_step);
                        }
                    }
                }

                // Queued (not yet delivered) steering messages
                for (si, steer) in resp
                    .steers
                    .iter()
                    .enumerate()
                    .filter(|(_, st)| st.get("delivered").and_then(Value::as_bool) != Some(true))
                {
                    feed = feed.child(render_agy_steer_line(si + 1000, steer, k, t));
                }

                // Live thinking indicator when no non-user step is currently ACTIVE
                let has_active_step = resp.steps.iter().any(|st| {
                    st.get("state").and_then(Value::as_str) == Some("ACTIVE")
                        && st
                            .get("kind")
                            .and_then(Value::as_str)
                            .is_some_and(|k_str| k_str != "user" && k_str != "system")
                });
                if live && !has_active_step {
                    feed = feed.child(
                        row()
                            .key("agy-thinking-line")
                            .w_full()
                            .px(6.0)
                            .py(4.0)
                            .gap(6.0)
                            .items_center()
                            .child(el().size(7.0, 7.0).radius(t.r_pill).fill(t.spark))
                            .child(text("Thinking…").font(k.ty.mono).color(t.spark)),
                    );
                }

                // Final agy-report card OR ended/error box
                let result = resp.meta.get("result");
                let result_status = result
                    .and_then(|r| r.get("status").and_then(Value::as_str))
                    .unwrap_or("");
                let finished_reason = result
                    .and_then(|r| r.get("finishedReason").and_then(Value::as_str))
                    .filter(|s| !s.is_empty());
                let has_report = resp.meta.get("report").is_some_and(|v| !v.is_null());
                let is_success = result_status == "SUCCESS" && finished_reason.is_none();

                if has_report || (!live && is_success && result.is_some()) {
                    feed = feed.child(render_agy_report_card(
                        &resp.meta,
                        run_outcome,
                        k,
                        t,
                    ));
                } else if !live
                    && (result_status == "ERROR"
                        || finished_reason.is_some()
                        || run_status == "stopped"
                        || (result.is_some() && !is_success))
                {
                    let rid_raw_err = run_id.clone();
                    feed = feed.child(render_agy_ended_box(
                        &resp.meta,
                        run_status,
                        run_outcome,
                        conv_id,
                        rid_raw_err,
                        k,
                        t,
                    ));
                }
            }
        }
    }

    let terminal_screen = col()
        .key("agy-steps-scroll")
        .w_full()
        .h(600.0)
        .shrink()
        .min_h(0.0)
        .fill(t.desk)
        .scroll(ScrollSpec::default())
        .child(feed)
        .pocket_scroll_bar(k);

    // ── Bottom Steering Prompt ──────────────────────────────────────────────
    let steer_bar = if can_steer {
        let steer_key = format!("{EDIT_PREFIX}agy_steer:{run_id}");
        let fallback_edit = TextEdit::new(&viewer.steer_draft);
        let edit_ref = s
            .surface_text_edits
            .get(&steer_key)
            .unwrap_or(&fallback_edit);
        let init_steer = viewer.steer_draft.clone();
        let sk_edit = steer_key.clone();
        let sk_change = steer_key.clone();
        let sk_submit = steer_key.clone();
        let sk_btn = steer_key.clone();
        let rid_sub = run_id.clone();
        let rid_btn = run_id.clone();

        let steer_input = TextInput::new(edit_ref)
            .placeholder("Send a steering update to Antigravity…")
            .width(None)
            .height(40.0)
            .on_edit(move |st: &mut DesktopState| {
                st.surface_text_edits
                    .entry(sk_edit.clone())
                    .or_insert_with(|| TextEdit::new(&init_steer))
            })
            .on_change(move |st: &mut DesktopState, _tx: &mut Tx| {
                if let Some(ed) = st.surface_text_edits.get(&sk_change)
                    && let Some(v) = st.agy_run_viewer.as_mut()
                {
                    v.steer_draft = ed.text.clone();
                }
            })
            .on_submit(move |st: &mut DesktopState, _tx: &mut Tx| {
                submit_agy_steer(st, conv_id, &rid_sub, &sk_submit);
            })
            .build(k);

        row()
            .w_full()
            .px(28.0)
            .py(12.0)
            .gap(8.0)
            .items_center()
            .fill(t.well)
            .border_sides([1.0, 0.0, 0.0, 0.0], t.hair_strong)
            .child(
                text(">")
                    .font(TextStyle::new(14.0, 700.0).lh(18.0).mono())
                    .color(t.brand),
            )
            .child(el().grow(1.0).min_w(0.0).child(steer_input))
            .child(icon_primary_button(&icons::SEND, "Send", k, t, move |st| {
                submit_agy_steer(st, conv_id, &rid_btn, &sk_btn);
            }))
    } else {
        let hint = if live {
            steer_reason.unwrap_or("Steer is not open for this run.")
        } else {
            "Ask Pi to resume this run."
        };
        row()
            .w_full()
            .px(28.0)
            .py(12.0)
            .gap(8.0)
            .items_center()
            .fill(t.well)
            .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
            .child(text(">").font(k.ty.mono).color(t.faint))
            .child(text(hint).font(k.ty.mono).color(t.faint).truncate())
    };

    // ── Bottom TUI Status & Toolbar ─────────────────────────────────────────
    let active_step_label: Option<String> = steps_resp.and_then(|resp| {
        resp.steps.iter().rev().find_map(|st| {
            if st.get("state").and_then(Value::as_str) != Some("ACTIVE") {
                return None;
            }
            let kind = st.get("kind").and_then(Value::as_str).unwrap_or("");
            match kind {
                "text" => Some("writing response".to_string()),
                "tool" => {
                    let nm = st
                        .get("name")
                        .and_then(Value::as_str)
                        .map(agy_friendly_tool_name)
                        .unwrap_or("tool");
                    Some(nm.to_string())
                }
                "subagent" => Some("subagent".to_string()),
                _ => None,
            }
        })
    });

    let result_obj = meta.and_then(|m| m.get("result"));
    let result_st = result_obj
        .and_then(|r| r.get("status").and_then(Value::as_str))
        .unwrap_or("");
    let (status_dot, status_text, status_fg) = if live {
        if let Some(act) = active_step_label {
            ("●", format!("running · {act}"), t.warn)
        } else {
            ("●", "running · thinking".to_string(), t.spark)
        }
    } else if result_st == "ERROR"
        || result_obj
            .and_then(|r| r.get("finishedReason").and_then(Value::as_str))
            .is_some_and(|s| !s.is_empty())
    {
        ("✗", "error".to_string(), t.err)
    } else if run_status == "stopped" {
        ("■", "stopped".to_string(), t.warn)
    } else if result_st == "SUCCESS" || run_status == "exited" {
        ("✓", "exited".to_string(), t.ok)
    } else if !run_outcome.is_empty() {
        ("·", run_outcome.to_string(), t.muted)
    } else {
        ("·", "idle".to_string(), t.muted)
    };

    let step_count = meta
        .and_then(|m| m.get("steps").and_then(Value::as_u64))
        .unwrap_or_else(|| steps_resp.map(|r| r.steps.len() as u64).unwrap_or(0));
    let tool_count = steps_resp
        .map(|r| {
            r.steps
                .iter()
                .filter(|st| st.get("kind").and_then(Value::as_str) == Some("tool"))
                .count() as u64
        })
        .unwrap_or_else(|| run_summary.map(|r| u64::from(r.tool_count)).unwrap_or(0));
    let turns_count = result_obj
        .and_then(|r| r.get("turns").and_then(Value::as_u64))
        .or_else(|| run_summary.and_then(|r| r.turns.map(u64::from)));
    let total_tok = agy_usage_total(meta.and_then(|m| m.get("usage")))
        .max(agy_usage_total(result_obj.and_then(|r| r.get("usage"))));

    let mut status_bits = vec![format!("{step_count} steps"), format!("{tool_count} tools")];
    if let Some(turns) = turns_count
        && turns > 0
    {
        status_bits.push(format!("{turns} {}", if turns == 1 { "turn" } else { "turns" }));
    }
    if total_tok > 0 {
        status_bits.push(format!("{} tok", agy_fmt_tokens(total_tok)));
    }

    let status_left = row()
        .grow(1.0)
        .min_w(0.0)
        .gap(8.0)
        .items_center()
        .child(
            text(format!("{status_dot} {status_text}"))
                .font(TextStyle::new(12.0, 600.0).lh(16.0).mono())
                .color(status_fg)
                .truncate(),
        )
        .child(
            text(status_bits.join(" · "))
                .font(k.ty.mono)
                .color(t.muted)
                .truncate(),
        );

    let rid_raw_toggle = run_id.clone();
    let rid_refresh = run_id.clone();
    let rid_stop = run_id.clone();

    let mut toolbar_right = row().gap(6.0).items_center();

    // Steps / Raw toggle (auto-loads raw output when entering Raw mode)
    toolbar_right = toolbar_right.child(agy_tui_toolbar_btn(
        "agy-toggle-raw",
        Some(&icons::TERMINAL),
        if raw_mode { "Steps" } else { "Raw" },
        raw_mode,
        k,
        t,
        move |st| {
            let mut should_load_raw = false;
            if let Some(v) = st.agy_run_viewer.as_mut() {
                v.raw_mode = !v.raw_mode;
                if v.raw_mode {
                    should_load_raw = true;
                }
            }
            if should_load_raw {
                st.send_command(BackendCommand::LoadAgyRawOutput {
                    conv_id,
                    run_id: rid_raw_toggle.clone(),
                });
            }
        },
    ));

    // Expand all / Collapse toggle
    if !raw_mode {
        toolbar_right = toolbar_right.child(agy_tui_toolbar_btn(
            "agy-toggle-expand",
            None,
            if s.agy_expand_all {
                "Collapse"
            } else {
                "Expand all"
            },
            s.agy_expand_all,
            k,
            t,
            |st| {
                st.agy_expand_all = !st.agy_expand_all;
                st.agy_expanded_steps.clear();
            },
        ));
    }

    // Refresh
    toolbar_right = toolbar_right.child(agy_tui_toolbar_btn(
        "agy-refresh-btn",
        Some(&icons::RELOAD),
        "Refresh",
        false,
        k,
        t,
        move |st| {
            st.send_command(BackendCommand::LoadAgySteps {
                conv_id,
                run_id: rid_refresh.clone(),
                since: 0,
                r#gen: String::new(),
                tail: 300,
            });
            if st.agy_run_viewer.as_ref().is_some_and(|v| v.raw_mode) {
                st.send_command(BackendCommand::LoadAgyRawOutput {
                    conv_id,
                    run_id: rid_refresh.clone(),
                });
            }
        },
    ));

    // Two-step Stop -> Confirm Stop / Keep when live
    if live {
        if s.agy_stop_armed {
            toolbar_right = toolbar_right
                .child(icon_danger_button(
                    "agy-stop-confirm",
                    &icons::STOP,
                    "Confirm Stop",
                    k,
                    t,
                    move |st| {
                        st.agy_stop_armed = false;
                        st.send_command(BackendCommand::StopAgyRun {
                            conv_id,
                            run_id: rid_stop.clone(),
                        });
                        st.app.push_notice("info", format!("Stopped Antigravity run {rid_stop}."));
                    },
                ))
                .child(agy_tui_toolbar_btn(
                    "agy-stop-keep",
                    None,
                    "Keep",
                    false,
                    k,
                    t,
                    |st| {
                        st.agy_stop_armed = false;
                    },
                ));
        } else {
            toolbar_right = toolbar_right.child(icon_danger_button(
                "agy-stop-arm",
                &icons::STOP,
                "Stop",
                k,
                t,
                |st| {
                    st.agy_stop_armed = true;
                },
            ));
        }
    }

    let status_toolbar = row()
        .w_full()
        .px(28.0)
        .py(12.0)
        .gap(10.0)
        .items_center()
        .fill(t.card)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.hair_strong)
        .child(status_left)
        .child(toolbar_right);

    let card = col()
        .w_full()
        .fill(t.desk)
        .child(banner)
        .child(terminal_screen)
        .child(steer_bar)
        .child(status_toolbar);

    push_modal(
        overlays,
        "agy-run-view",
        920.0,
        820.0,
        false,
        t,
        card,
        close_parity_overlay,
    );
}

fn submit_agy_steer(st: &mut DesktopState, conv_id: ConversationId, run_id: &str, key: &str) {
    let msg = st
        .surface_text_edits
        .get(key)
        .map(|e| e.text.trim().to_string())
        .or_else(|| {
            st.agy_run_viewer
                .as_ref()
                .map(|v| v.steer_draft.trim().to_string())
        })
        .unwrap_or_default();
    if msg.is_empty() {
        return;
    }
    if let Some(ed) = st.surface_text_edits.get_mut(key) {
        ed.clear();
    }
    if let Some(v) = st.agy_run_viewer.as_mut() {
        v.steer_draft.clear();
    }
    st.send_command(BackendCommand::SteerAgyRun {
        conv_id,
        run_id: run_id.to_string(),
        message: msg,
    });
    st.app
        .push_notice("info", "Queued: Antigravity receives it before its next model call.");
}

fn render_agy_steer_line(idx: usize, steer: &Value, k: &Kit, t: &PocketTokens) -> El {
    let from = match steer.get("from").and_then(Value::as_str) {
        Some("owner") => "you",
        Some(other) if !other.is_empty() => other,
        _ => "Pi",
    };
    let delivered = steer.get("delivered").and_then(Value::as_bool) == Some(true);
    let msg = steer
        .get("message")
        .or_else(|| steer.get("text"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let badge_fg = if delivered { t.ok } else { t.warn };
    let badge_bg = if delivered { t.ok_soft } else { t.warn_soft };
    let badge_lbl = if delivered { "delivered" } else { "queued" };

    row()
        .key(format!("agy-steer-{idx}"))
        .w_full()
        .min_w(0.0)
        .px(10.0)
        .py(7.0)
        .gap(8.0)
        .items_start()
        .radius(t.r_row)
        .fill(t.card)
        .border(1.0, t.link.alpha(0.35))
        .child(text(">").font(k.ty.mono).color(t.link))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(3.0)
                .child(
                    row()
                        .gap(6.0)
                        .items_center()
                        .child(text(format!("steer · {from}")).font(k.ty.mono).color(t.link).truncate())
                        .child(agy_tui_chip(badge_lbl, badge_fg, badge_bg, k, t)),
                )
                .child(text(msg).font(k.ty.mono).color(t.text).wrap()),
        )
}

#[allow(clippy::too_many_arguments)]
fn render_agy_tui_step(
    s: &DesktopState,
    conv_id: ConversationId,
    run_id: &str,
    idx: usize,
    step: &Value,
    live: bool,
    newest_plan_key: Option<&str>,
    k: &Kit,
    t: &PocketTokens,
) -> Option<El> {
    let kind = step
        .get("kind")
        .or_else(|| step.get("type"))
        .and_then(Value::as_str)
        .unwrap_or("step");
    let step_key = step
        .get("key")
        .and_then(Value::as_str)
        .map(String::from)
        .unwrap_or_else(|| format!("step-{idx}"));

    match kind {
        "text" => Some(render_agy_text_step(idx, &step_key, step, k, t)),
        "tool" | "tool_call" | "toolcall" => Some(render_agy_tool_step(
            s, conv_id, run_id, idx, &step_key, step, live, k, t,
        )),
        "plan" => {
            let default_open = newest_plan_key == Some(step_key.as_str());
            Some(render_agy_plan_step(
                s,
                idx,
                &step_key,
                step,
                default_open,
                k,
                t,
            ))
        }
        "subagent" | "agent" => Some(render_agy_subagent_step(s, idx, &step_key, step, k, t)),
        "user" => {
            if step.get("opening").and_then(Value::as_bool) == Some(true) {
                return None;
            }
            let msg = step
                .get("text")
                .or_else(|| step.get("message"))
                .and_then(Value::as_str)
                .filter(|m| !m.trim().is_empty())
                .unwrap_or("input delivered");
            Some(
                row()
                    .key(format!("agy-user-{idx}-{step_key}"))
                    .w_full()
                    .px(10.0)
                    .py(6.0)
                    .gap(6.0)
                    .items_center()
                    .radius(t.r_row)
                    .fill(t.card)
                    .border(1.0, t.link.alpha(0.3))
                    .child(text("›").font(k.ty.mono).color(t.link))
                    .child(text(msg).font(k.ty.mono).color(t.link).flow()),
            )
        }
        "checkpoint" => {
            let secs = step
                .get("seconds")
                .and_then(Value::as_f64)
                .map(agy_fmt_secs)
                .filter(|s| !s.is_empty());
            let label = match secs {
                Some(sec) => format!("⟲ context compacted · {sec}"),
                None => "⟲ context compacted".to_string(),
            };
            Some(
                row()
                    .key(format!("agy-ckpt-{idx}-{step_key}"))
                    .w_full()
                    .px(8.0)
                    .py(3.0)
                    .child(text(label).font(k.ty.mono).color(t.faint)),
            )
        }
        "notice" => {
            let msg = step.get("text").and_then(Value::as_str).unwrap_or("");
            if msg.is_empty() {
                return None;
            }
            Some(
                row()
                    .key(format!("agy-notice-{idx}-{step_key}"))
                    .w_full()
                    .px(10.0)
                    .py(6.0)
                    .gap(6.0)
                    .radius(t.r_row)
                    .fill(t.warn_soft)
                    .border(1.0, t.warn.alpha(0.35))
                    .child(text("!").font(k.ty.mono).color(t.warn))
                    .child(text(msg).font(k.ty.mono).color(t.warn).flow()),
            )
        }
        "system" => None,
        _ => {
            let body = step
                .get("text")
                .or_else(|| step.get("summary"))
                .or_else(|| step.get("output"))
                .and_then(Value::as_str)
                .map(|s| truncate_chars(s, 300))
                .unwrap_or_else(|| truncate_chars(&step.to_string(), 240));
            Some(
                row()
                    .key(format!("agy-other-{idx}-{step_key}"))
                    .w_full()
                    .px(10.0)
                    .py(6.0)
                    .gap(8.0)
                    .radius(t.r_row)
                    .fill(t.card)
                    .border(1.0, t.hair)
                    .child(agy_tui_chip(kind, t.muted, t.well, k, t))
                    .child(text(body).font(k.ty.mono).color(t.body).flow()),
            )
        }
    }
}

fn render_agy_text_step(
    idx: usize,
    step_key: &str,
    step: &Value,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let state = step.get("state").and_then(Value::as_str).unwrap_or("DONE");
    let thinking = step.get("thinking").and_then(Value::as_u64).unwrap_or(0);
    let secs = step.get("seconds").and_then(Value::as_f64);
    let body = step.get("text").and_then(Value::as_str).unwrap_or("");
    let has_report = step.get("hasReport").and_then(Value::as_bool) == Some(true);

    let mut wrap = col()
        .key(format!("agy-text-{idx}-{step_key}"))
        .w_full()
        .min_w(0.0)
        .gap(4.0);

    if state != "ACTIVE" && thinking > 0 {
        let sec_str = secs.map(agy_fmt_secs).unwrap_or_default();
        let thought_lbl = if sec_str.is_empty() {
            format!("✻ Thought · {} tok", agy_fmt_tokens(thinking))
        } else {
            format!("✻ Thought for {sec_str} · {} tok", agy_fmt_tokens(thinking))
        };
        wrap = wrap.child(
            row()
                .px(6.0)
                .child(text(thought_lbl).font(k.ty.mono).color(t.spark.alpha(0.85))),
        );
    }

    if !body.trim().is_empty() {
        let md = plain_md(body, k)
            .key(format!("agy-md-{idx}-{step_key}"))
            .selectable(true)
            .wrap_anywhere(true)
            .build(k);
        wrap = wrap.child(
            row()
                .w_full()
                .min_w(0.0)
                .px(8.0)
                .py(6.0)
                .gap(8.0)
                .items_start()
                .child(text("✦").font(k.ty.mono).color(t.brand))
                .child(col().grow(1.0).min_w(0.0).child(md)),
        );
    }

    if has_report {
        wrap = wrap.child(
            row()
                .px(22.0)
                .child(text("⎿ agy-report below").font(k.ty.mono).color(t.faint)),
        );
    }

    wrap
}

#[allow(clippy::too_many_arguments)]
fn render_agy_tool_step(
    s: &DesktopState,
    conv_id: ConversationId,
    run_id: &str,
    idx: usize,
    step_key: &str,
    step: &Value,
    live: bool,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let raw_name = step
        .get("name")
        .or_else(|| step.get("tool"))
        .and_then(Value::as_str)
        .unwrap_or("tool");
    let display_name = agy_friendly_tool_name(raw_name);
    let icon = agy_tool_icon(raw_name);
    let state = step.get("state").and_then(Value::as_str).unwrap_or("DONE");
    let is_active = state == "ACTIVE";
    let detail = step
        .get("detail")
        .or_else(|| step.get("path"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let path = step.get("path").and_then(Value::as_str).filter(|p| !p.is_empty());
    let secs = step
        .get("seconds")
        .and_then(Value::as_f64)
        .map(agy_fmt_secs)
        .filter(|s| !s.is_empty());
    let exit_code = step.get("exit").and_then(Value::as_i64);
    let error = step
        .get("error")
        .and_then(Value::as_str)
        .filter(|e| !e.trim().is_empty());
    let output = step
        .get("output")
        .and_then(Value::as_str)
        .filter(|o| !o.trim().is_empty());

    let open = agy_step_is_open(s, step_key, is_active);

    let (st_fg, st_bg) = match state {
        "ACTIVE" => (t.warn, t.warn_soft),
        "ERROR" => (t.err, t.err_soft),
        "STOPPED" => (t.warn, t.warn_soft),
        _ => (t.ok, t.ok_soft),
    };

    let key_for_toggle = step_key.to_string();
    let mut header = row()
        .key(format!("agy-tool-hdr-{idx}-{step_key}"))
        .w_full()
        .min_w(0.0)
        .px(10.0)
        .py(7.0)
        .gap(7.0)
        .items_center()
        .hover_fill(t.card_raised)
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(move |st: &mut DesktopState| {
            toggle_agy_step_open(st, &key_for_toggle, open);
        })
        .child(icons::svg(
            if open {
                &icons::CHEVRON_DOWN
            } else {
                &icons::CHEVRON_RIGHT
            },
            12.0,
            t.faint,
        ))
        .child(icons::svg(icon, 13.0, if is_active { t.warn } else { t.link }))
        .child(
            text(display_name)
                .font(TextStyle::new(12.0, 620.0).lh(16.0).mono())
                .color(t.text)
                .truncate(),
        )
        .child(
            text(detail)
                .font(k.ty.mono)
                .color(t.muted)
                .grow(1.0)
                .min_w(0.0)
                .truncate(),
        );

    if let Some(code) = exit_code {
        let (efg, ebg) = if code == 0 {
            (t.ok, t.ok_soft)
        } else {
            (t.err, t.err_soft)
        };
        header = header.child(agy_tui_chip(&format!("exit {code}"), efg, ebg, k, t));
    }
    if let Some(sec) = secs {
        header = header.child(text(sec).font(k.ty.mono).color(t.faint));
    }
    header = header.child(agy_tui_chip(state, st_fg, st_bg, k, t));

    let mut block = col()
        .key(format!("agy-tool-{idx}-{step_key}"))
        .w_full()
        .min_w(0.0)
        .radius(t.r_row)
        .fill(t.card)
        .border(
            1.0,
            if is_active {
                t.warn.alpha(0.45)
            } else if state == "ERROR" {
                t.err.alpha(0.4)
            } else {
                t.hair
            },
        )
        .child(header);

    if !open
        && let Some(err) = error
    {
        block = block.child(
            row()
                .w_full()
                .px(12.0)
                .pb(7.0)
                .child(
                    text(format!("⎿ {}", truncate_chars(err, 180)))
                        .font(k.ty.mono)
                        .color(t.err)
                        .flow(),
                ),
        );
    }

    if open {
        let mut body = col()
            .w_full()
            .min_w(0.0)
            .px(12.0)
            .pb(10.0)
            .pt(6.0)
            .gap(6.0)
            .border_sides([1.0, 0.0, 0.0, 0.0], t.hair);

        // CommandLine or structured args
        if let Some(cmd) = step
            .get("args")
            .and_then(|a| a.get("CommandLine"))
            .and_then(Value::as_str)
            .filter(|c| !c.is_empty())
        {
            body = body.child(
                row()
                    .w_full()
                    .min_w(0.0)
                    .px(8.0)
                    .py(5.0)
                    .gap(6.0)
                    .radius(t.r_control)
                    .fill(t.well)
                    .child(text("$").font(k.ty.mono).color(t.ok))
                    .child(text(cmd).font(k.ty.mono).color(t.text).flow()),
            );
        } else if let Some(args_obj) = step.get("args").and_then(Value::as_object) {
            let mut arg_lines = col().w_full().min_w(0.0).gap(2.0);
            let mut any_arg = false;
            for (ak, av) in args_obj {
                let val_str = agy_value_to_string(Some(av));
                if path.is_some_and(|p| p == val_str) || val_str.is_empty() {
                    continue;
                }
                any_arg = true;
                arg_lines = arg_lines.child(
                    text(format!("{ak}: {}", truncate_chars(&val_str, 240)))
                        .font(k.ty.mono)
                        .color(t.muted)
                        .wrap(),
                );
            }
            if any_arg {
                body = body.child(arg_lines);
            }
        }

        if is_active && live {
            body = body.child(
                text("● Running… (output arrives when it ends)")
                    .font(k.ty.mono)
                    .color(t.warn),
            );
        }

        if let Some(out) = output {
            let clipped_out = truncate_chars(out, 4000);
            body = body.child(
                col()
                    .w_full()
                    .min_w(0.0)
                    .px(10.0)
                    .py(8.0)
                    .radius(t.r_control)
                    .fill(t.well)
                    .border(1.0, t.hair)
                    .child(text(clipped_out).font(k.ty.mono).color(t.body).wrap()),
            );
        }

        if let Some(err) = error {
            body = body.child(
                col()
                    .w_full()
                    .min_w(0.0)
                    .px(10.0)
                    .py(7.0)
                    .radius(t.r_control)
                    .fill(t.err_soft)
                    .border(1.0, t.err.alpha(0.35))
                    .child(text(format!("✗ {err}")).font(k.ty.mono).color(t.err).wrap()),
            );
        }

        // On-demand git diff for edit_file / write_file
        let is_edit = matches!(raw_name, "edit_file" | "write_file");
        if is_edit && let Some(file_path) = path {
            let p_owned = file_path.to_string();
            let rid_diff = run_id.to_string();
            if let Some(diff_raw) = s.agy_step_diffs.get(file_path) {
                body = body.child(render_agy_inline_diff(
                    conv_id,
                    rid_diff,
                    p_owned,
                    diff_raw,
                    k,
                    t,
                ));
            } else {
                body = body.child(
                    row().child(agy_tui_toolbar_btn(
                        &format!("agy-diff-btn-{idx}-{step_key}"),
                        Some(&icons::DIFF),
                        "Diff",
                        false,
                        k,
                        t,
                        move |st| {
                            st.send_command(BackendCommand::LoadAgyDiff {
                                conv_id,
                                run_id: rid_diff.clone(),
                                path: p_owned.clone(),
                            });
                        },
                    )),
                );
            }
        }

        block = block.child(body);
    }

    block
}

fn render_agy_inline_diff(
    conv_id: ConversationId,
    run_id: String,
    path: String,
    diff_raw: &str,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let mut box_el = col()
        .w_full()
        .min_w(0.0)
        .px(10.0)
        .py(8.0)
        .gap(2.0)
        .radius(t.r_control)
        .fill(t.well)
        .border(1.0, t.hair_strong);

    if let Some(info) = diff_raw.strip_prefix("#info:") {
        box_el = box_el.child(text(info).font(k.ty.mono).color(t.muted));
    } else {
        let all_lines: Vec<&str> = diff_raw.lines().collect();
        let first_hunk = all_lines
            .iter()
            .position(|l| l.starts_with("@@"))
            .unwrap_or(0);
        let slice = &all_lines[first_hunk..];
        let max_lines = 120;
        for line in slice.iter().take(max_lines) {
            let (fg, bg) = if line.starts_with('+') && !line.starts_with("+++") {
                (t.ok, t.ok_soft)
            } else if line.starts_with('-') && !line.starts_with("---") {
                (t.err, t.err_soft)
            } else if line.starts_with("@@") {
                (t.link, Color::TRANSPARENT)
            } else {
                (t.muted, Color::TRANSPARENT)
            };
            box_el = box_el.child(
                el().w_full()
                    .min_w(0.0)
                    .px(4.0)
                    .py(1.0)
                    .fill(bg)
                    .child(text(*line).font(k.ty.mono).color(fg).flow()),
            );
        }
        if slice.len() > max_lines {
            box_el = box_el.child(
                text(format!("… {} more diff lines omitted", slice.len() - max_lines))
                    .font(k.ty.mono)
                    .color(t.faint),
            );
        }
    }

    let p_reload = path.clone();
    let rid_reload = run_id;
    box_el.child(
        row()
            .pt(4.0)
            .justify_between()
            .items_center()
            .child(
                text("Working tree vs HEAD")
                    .font(k.ty.mono)
                    .color(t.faint),
            )
            .child(agy_tui_toolbar_btn(
                &format!("agy-diff-reload-{path}"),
                Some(&icons::RELOAD),
                "Reload diff",
                false,
                k,
                t,
                move |st| {
                    st.send_command(BackendCommand::LoadAgyDiff {
                        conv_id,
                        run_id: rid_reload.clone(),
                        path: p_reload.clone(),
                    });
                },
            )),
    )
}

fn render_agy_plan_step(
    s: &DesktopState,
    idx: usize,
    step_key: &str,
    step: &Value,
    default_open: bool,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let items = step
        .get("plan")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let done_count = items
        .iter()
        .filter(|it| {
            matches!(
                it.get("status")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_ascii_lowercase()
                    .as_str(),
                "done" | "completed" | "complete"
            )
        })
        .count();

    let open = agy_step_is_open(s, step_key, default_open);
    let key_for_toggle = step_key.to_string();

    let header = row()
        .key(format!("agy-plan-hdr-{idx}-{step_key}"))
        .w_full()
        .px(10.0)
        .py(7.0)
        .gap(7.0)
        .items_center()
        .hover_fill(t.card_raised)
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(move |st: &mut DesktopState| {
            toggle_agy_step_open(st, &key_for_toggle, open);
        })
        .child(icons::svg(
            if open {
                &icons::CHEVRON_DOWN
            } else {
                &icons::CHEVRON_RIGHT
            },
            12.0,
            t.faint,
        ))
        .child(icons::svg(&icons::PLAN, 13.0, t.spark))
        .child(
            text("Plan")
                .font(TextStyle::new(12.0, 620.0).lh(16.0).mono())
                .color(t.text),
        )
        .child(
            text(format!("{done_count}/{} done", items.len()))
                .font(k.ty.mono)
                .color(t.muted)
                .grow(1.0),
        )
        .child(agy_tui_chip("PLAN", t.spark, t.well, k, t));

    let mut card = col()
        .key(format!("agy-plan-{idx}-{step_key}"))
        .w_full()
        .min_w(0.0)
        .radius(t.r_row)
        .fill(t.card)
        .border(1.0, t.spark.alpha(0.32))
        .child(header);

    if open {
        let mut checklist = col()
            .w_full()
            .min_w(0.0)
            .px(12.0)
            .py(8.0)
            .gap(4.0)
            .border_sides([1.0, 0.0, 0.0, 0.0], t.hair);
        for item in items {
            let status = item
                .get("status")
                .and_then(Value::as_str)
                .unwrap_or("pending")
                .to_ascii_lowercase();
            let title = item.get("title").and_then(Value::as_str).unwrap_or("");
            let (glyph, g_color, t_color) = match status.as_str() {
                "done" | "completed" | "complete" => ("✓", t.ok, t.muted),
                "in_progress" => ("◼", t.warn, t.text),
                "skipped" | "cancelled" | "canceled" => ("⊘", t.faint, t.faint),
                "failed" | "error" => ("✗", t.err, t.err),
                _ => ("◻", t.muted, t.body),
            };
            checklist = checklist.child(
                row()
                    .w_full()
                    .min_w(0.0)
                    .gap(7.0)
                    .items_start()
                    .child(text(glyph).font(k.ty.mono).color(g_color))
                    .child(text(title).font(k.ty.mono).color(t_color).flow()),
            );
        }
        card = card.child(checklist);
    }

    card
}

fn render_agy_subagent_step(
    s: &DesktopState,
    idx: usize,
    step_key: &str,
    step: &Value,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let state = step.get("state").and_then(Value::as_str).unwrap_or("DONE");
    let detail = step.get("detail").and_then(Value::as_str).unwrap_or("");
    let secs = step
        .get("seconds")
        .and_then(Value::as_f64)
        .map(agy_fmt_secs)
        .filter(|s| !s.is_empty());
    let agents = step
        .get("agents")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);

    let open = agy_step_is_open(s, step_key, state == "ACTIVE");
    let key_for_toggle = step_key.to_string();

    let (st_fg, st_bg) = match state {
        "ACTIVE" => (t.warn, t.warn_soft),
        "ERROR" => (t.err, t.err_soft),
        _ => (t.brand, t.brand_soft),
    };

    let mut header = row()
        .key(format!("agy-sub-hdr-{idx}-{step_key}"))
        .w_full()
        .px(10.0)
        .py(7.0)
        .gap(7.0)
        .items_center()
        .hover_fill(t.card_raised)
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(move |st: &mut DesktopState| {
            toggle_agy_step_open(st, &key_for_toggle, open);
        })
        .child(icons::svg(
            if open {
                &icons::CHEVRON_DOWN
            } else {
                &icons::CHEVRON_RIGHT
            },
            12.0,
            t.faint,
        ))
        .child(icons::svg(&icons::CPU, 13.0, t.brand))
        .child(
            text("Subagent")
                .font(TextStyle::new(12.0, 620.0).lh(16.0).mono())
                .color(t.text),
        )
        .child(
            text(detail)
                .font(k.ty.mono)
                .color(t.muted)
                .grow(1.0)
                .min_w(0.0)
                .truncate(),
        );
    if let Some(sec) = secs {
        header = header.child(text(sec).font(k.ty.mono).color(t.faint));
    }
    header = header.child(agy_tui_chip(state, st_fg, st_bg, k, t));

    let mut card = col()
        .key(format!("agy-sub-{idx}-{step_key}"))
        .w_full()
        .min_w(0.0)
        .radius(t.r_row)
        .fill(t.card)
        .border(1.0, t.brand.alpha(0.3))
        .child(header);

    if open {
        let mut body = col()
            .w_full()
            .min_w(0.0)
            .px(12.0)
            .py(8.0)
            .gap(6.0)
            .border_sides([1.0, 0.0, 0.0, 0.0], t.hair);
        for agent in agents {
            let role = agent.get("role").and_then(Value::as_str).unwrap_or("");
            let atype = agent.get("type").and_then(Value::as_str).unwrap_or("");
            let prompt = agent.get("prompt").and_then(Value::as_str).unwrap_or("");
            let heading = match (atype.is_empty(), role.is_empty()) {
                (false, false) => format!("{atype} · {role}"),
                (false, true) => atype.to_string(),
                (true, false) => role.to_string(),
                (true, true) => "subagent".to_string(),
            };
            let mut sub_col = col()
                .w_full()
                .min_w(0.0)
                .gap(4.0)
                .child(text(heading).font(k.ty.mono).color(t.text));
            if !prompt.is_empty() {
                sub_col = sub_col.child(
                    col()
                        .w_full()
                        .min_w(0.0)
                        .px(8.0)
                        .py(6.0)
                        .radius(t.r_control)
                        .fill(t.well)
                        .border(1.0, t.hair)
                        .child(
                            text(truncate_chars(prompt, 1200))
                                .font(k.ty.mono)
                                .color(t.body)
                                .wrap(),
                        ),
                );
            }
            body = body.child(sub_col);
        }
        card = card.child(body);
    }

    card
}

fn render_agy_report_card(
    meta: &Value,
    run_outcome: &str,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let report = meta.get("report");
    let result = meta.get("result");
    let report_status = report
        .and_then(|r| r.get("status").and_then(Value::as_str))
        .or_else(|| result.and_then(|r| r.get("status").and_then(Value::as_str)))
        .filter(|s| !s.is_empty())
        .unwrap_or(if run_outcome.is_empty() {
            "completed"
        } else {
            run_outcome
        });
    let is_bad = matches!(report_status, "failed" | "blocked")
        || result.and_then(|r| r.get("status").and_then(Value::as_str)) == Some("ERROR");
    let accent = if is_bad { t.err } else { t.ok };
    let border = if is_bad {
        t.err.alpha(0.45)
    } else {
        t.ok.alpha(0.42)
    };

    let mut card = col()
        .key("agy-report-card")
        .w_full()
        .min_w(0.0)
        .padding(12.0)
        .gap(8.0)
        .radius(t.r_card)
        .fill(t.well)
        .border(1.0, border)
        .child(
            row()
                .w_full()
                .justify_between()
                .items_center()
                .child(
                    text(format!("agy-report · {report_status}"))
                        .font(TextStyle::new(12.5, 680.0).lh(16.0).mono())
                        .color(accent),
                ),
        );

    if let Some(summary) = report
        .and_then(|r| r.get("summary").and_then(Value::as_str))
        .filter(|s| !s.is_empty())
    {
        card = card.child(text(summary).font(k.ty.mono).color(t.text).wrap());
    }

    if let Some(files) = report
        .and_then(|r| r.get("files_changed").and_then(Value::as_array))
        .filter(|a| !a.is_empty())
    {
        let mut sec = col().w_full().min_w(0.0).gap(3.0).child(
            text("files_changed")
                .font(TextStyle::new(11.0, 620.0).lh(15.0).mono())
                .color(t.muted),
        );
        for f in files {
            let fpath = f
                .get("path")
                .and_then(Value::as_str)
                .or_else(|| f.as_str())
                .unwrap_or("");
            let change = f.get("change").and_then(Value::as_str).unwrap_or("");
            let line = if change.is_empty() {
                format!("• {fpath}")
            } else {
                format!("• {fpath} — {change}")
            };
            sec = sec.child(text(line).font(k.ty.mono).color(t.link).wrap());
        }
        card = card.child(sec);
    }

    if let Some(checks) = report
        .and_then(|r| r.get("verification").and_then(Value::as_array))
        .filter(|a| !a.is_empty())
    {
        let mut sec = col().w_full().min_w(0.0).gap(3.0).child(
            text("verification")
                .font(TextStyle::new(11.0, 620.0).lh(15.0).mono())
                .color(t.muted),
        );
        for chk in checks {
            let exit_code = chk.get("exit_code").and_then(Value::as_i64);
            let ok = exit_code.is_none() || exit_code == Some(0);
            let claim = agy_value_to_string(chk.get("claim"));
            let cmd = chk.get("command").and_then(Value::as_str).unwrap_or("");
            let glyph = if ok { "✓" } else { "✗" };
            let mut chk_col = col()
                .grow(1.0)
                .min_w(0.0)
                .gap(1.0)
                .child(text(claim).font(k.ty.mono).color(t.text).wrap());
            if !cmd.is_empty() {
                let code_lbl = exit_code
                    .map(|c| format!(" (exit {c})"))
                    .unwrap_or_default();
                chk_col = chk_col.child(
                    text(format!("$ {cmd}{code_lbl}"))
                        .font(k.ty.mono)
                        .color(t.muted)
                        .wrap(),
                );
            }
            sec = sec.child(
                row()
                    .w_full()
                    .min_w(0.0)
                    .gap(6.0)
                    .items_start()
                    .child(text(glyph).font(k.ty.mono).color(if ok { t.ok } else { t.err }))
                    .child(chk_col),
            );
        }
        card = card.child(sec);
    }

    if let Some(decisions) = report
        .and_then(|r| r.get("decisions_needed").and_then(Value::as_array))
        .filter(|a| !a.is_empty())
    {
        let mut sec = col().w_full().min_w(0.0).gap(3.0).child(
            text("decisions_needed")
                .font(TextStyle::new(11.0, 620.0).lh(15.0).mono())
                .color(t.muted),
        );
        for d in decisions {
            let q = d
                .get("question")
                .and_then(Value::as_str)
                .or_else(|| d.as_str())
                .unwrap_or("");
            sec = sec.child(text(format!("? {q}")).font(k.ty.mono).color(t.warn).wrap());
        }
        card = card.child(sec);
    }

    if let Some(err) = meta
        .get("reportError")
        .and_then(Value::as_str)
        .filter(|e| !e.is_empty())
    {
        card = card.child(text(err).font(k.ty.mono).color(t.err).wrap());
    }

    // Usage summary footer inside report card
    if let Some(usage) = result
        .and_then(|r| r.get("usage"))
        .or_else(|| meta.get("usage"))
    {
        let get_n = |key: &str| usage.get(key).and_then(Value::as_u64).unwrap_or(0);
        let turns = result.and_then(|r| r.get("turns").and_then(Value::as_u64));
        let mut parts = vec![
            format!("{} in", agy_fmt_tokens(get_n("input"))),
            format!("{} out", agy_fmt_tokens(get_n("output"))),
            format!("{} thinking", agy_fmt_tokens(get_n("thinking"))),
            format!("{} cache", agy_fmt_tokens(get_n("cacheRead"))),
        ];
        if let Some(tn) = turns
            && tn > 0
        {
            parts.push(format!("{tn} {}", if tn == 1 { "turn" } else { "turns" }));
        }
        card = card.child(
            text(parts.join(" · "))
                .font(k.ty.mono)
                .color(t.faint)
                .wrap(),
        );
    }

    card
}

fn render_agy_ended_box(
    meta: &Value,
    run_status: &str,
    run_outcome: &str,
    conv_id: ConversationId,
    run_id: String,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let result = meta.get("result");
    let stopped = run_status == "stopped" && result.is_none();
    let finished_reason = result
        .and_then(|r| r.get("finishedReason").and_then(Value::as_str))
        .filter(|s| !s.is_empty());
    let err_msg = result
        .and_then(|r| r.get("error").and_then(Value::as_str))
        .filter(|s| !s.is_empty());
    let legend = if stopped {
        "■ stopped".to_string()
    } else if let Some(fr) = finished_reason {
        format!("✗ ended early · {fr}")
    } else if result.and_then(|r| r.get("status").and_then(Value::as_str)) == Some("ERROR") {
        "✗ ended with an error".to_string()
    } else {
        format!(
            "✗ {}",
            if run_outcome.is_empty() {
                "ended"
            } else {
                run_outcome
            }
        )
    };
    let (accent, bg) = if stopped {
        (t.warn, t.warn_soft)
    } else {
        (t.err, t.err_soft)
    };

    let mut box_el = col()
        .key("agy-ended-box")
        .w_full()
        .min_w(0.0)
        .padding(12.0)
        .gap(6.0)
        .radius(t.r_card)
        .fill(bg)
        .border(1.0, accent.alpha(0.45))
        .child(
            text(legend)
                .font(TextStyle::new(12.5, 660.0).lh(16.0).mono())
                .color(accent),
        );
    if let Some(msg) = err_msg {
        box_el = box_el.child(text(msg).font(k.ty.mono).color(t.text).wrap());
    }
    box_el = box_el
        .child(
            text("Turn did not finish; work may be incomplete. Ask Pi to resume.")
                .font(k.ty.mono)
                .color(t.muted)
                .wrap(),
        )
        .child(row().child(agy_tui_toolbar_btn(
            "agy-ended-raw-btn",
            Some(&icons::TERMINAL),
            "Raw log",
            false,
            k,
            t,
            move |st| {
                if let Some(v) = st.agy_run_viewer.as_mut() {
                    v.raw_mode = true;
                }
                st.send_command(BackendCommand::LoadAgyRawOutput {
                    conv_id,
                    run_id: run_id.clone(),
                });
            },
        )));
    box_el
}

