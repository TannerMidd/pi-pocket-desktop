use pp_protocol::types::{AuthEventPayload, CustomProviderRow, ProviderRow, UsageProvider, UsageWindow};
use pp_state::{AppAction, format_token_count, parse_token_count};
use rune::{Color, Cursor, El, Icon, ScrollSpec, Tx, col, el, row, text};
use rune_kit::{Kit, ScrollBar, TextInput};
use serde_json::{Value, json};

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;

// ---------------------------------------------------------------------------
// 1. Enhanced Context & Auto-Compact Modal
// ---------------------------------------------------------------------------

pub fn render_context_info_enhanced(s: &DesktopState, k: &Kit) -> El {
    let t = k.ext::<PocketTokens>();
    let room = s.app.active_room();
    let subtitle = room
        .and_then(|r| r.agent.model_name.as_deref())
        .or_else(|| {
            room.and_then(|r| r.agent.model.as_ref())
                .map(|m| m.model_id.as_str())
        })
        .unwrap_or("No active session");

    let header = modal_header(
        "ctx-enhanced",
        &icons::COMPACT,
        "Context & Auto-Compact",
        Some(subtitle),
        None,
        k,
        &t,
    );

    let body = if let Some(room) = room {
        let cid = room.header.id;
        let used = room.stats.context_tokens.unwrap_or(0);
        let window = room.agent.context_window.unwrap_or(0);
        let pct = room.context_percent().unwrap_or(0.0);
        let frac = (pct / 100.0).clamp(0.0, 1.0);
        let bar_color = if pct >= 85.0 {
            t.err
        } else if pct >= 65.0 {
            t.warn
        } else {
            t.ok
        };

        let token_summary = if window > 0 {
            format!(
                "{} / {} ({:.0}%)",
                format_tokens(used),
                format_tokens(window),
                pct
            )
        } else {
            format!("{} tokens", format_tokens(used))
        };

        let mut summary_right = row().gap(6.0).items_center();
        if room.stats.context_estimated == Some(true) {
            summary_right = summary_right.child(badge_pill("est.", t.muted, t.well, k, &t));
        }
        summary_right = summary_right.child(text(token_summary).font(k.ty.mono).color(t.text));

        let usage_box = col()
            .w_full()
            .min_w(0.0)
            .padding(13.0)
            .gap(8.0)
            .radius(10.0)
            .fill(t.card)
            .border(1.0, t.hair_strong)
            .child(
                row()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap(8.0)
                    .child(text("Context Window").font(k.ty.small_medium).color(t.muted))
                    .child(summary_right),
            )
            .child(progress_bar(frac, 8.0, bar_color, &t));

        let cache_str = room
            .stats
            .cache_rate
            .map(|r| {
                let p = if r <= 1.0 { r * 100.0 } else { r };
                format!("{:.0}%", p.clamp(0.0, 100.0))
            })
            .unwrap_or_else(|| "—".to_string());

        let spent = room.stats.cost.max(room.header.spend.spent);
        let spend_str = match room.header.spend.budget {
            Some(b) if b > 0.0 => format!("${spent:.2} / ${b:.2}"),
            _ => format!("${spent:.2}"),
        };

        let speed_str = match (room.stats.tokens_per_sec, room.stats.ttft_ms) {
            (Some(tps), Some(ttft)) => format!("{tps:.0} tok/s · {ttft}ms"),
            (Some(tps), None) => format!("{tps:.0} tok/s"),
            (None, Some(ttft)) => format!("{ttft}ms TTFT"),
            (None, None) => "—".to_string(),
        };

        let metrics = row()
            .w_full()
            .gap(8.0)
            .child(metric_tile("Cache Hit Rate", &cache_str, t.ok, k, &t))
            .child(metric_tile("Spend", &spend_str, t.text, k, &t))
            .child(metric_tile("Throughput", &speed_str, t.link, k, &t));

        let active_model_key = room
            .agent
            .model
            .as_ref()
            .map(|m| format!("{}/{}", m.provider, m.model_id));

        let auto_compact_card = render_active_model_auto_compact_box(
            "ctx-ac",
            active_model_key.as_deref(),
            s,
            k,
            &t,
        );

        let primary_actions = row()
            .w_full()
            .gap(8.0)
            .flex_wrap()
            .items_center()
            .child(primary_icon_btn(
                "ctx-btn-compact-now",
                &icons::COMPACT,
                13.5,
                "Compact now",
                k,
                &t,
                move |st: &mut DesktopState| {
                    st.dispatch(AppAction::Compact(cid));
                    st.app.active_modal = None;
                },
            ))
            .child(secondary_btn(
                "ctx-btn-compact-custom",
                "Compact with instructions…",
                k,
                &t,
                |st: &mut DesktopState| {
                    st.run_named_action("compact-custom");
                },
            ))
            .child(secondary_btn(
                "ctx-btn-reset-handoff",
                "New context…",
                k,
                &t,
                |st: &mut DesktopState| {
                    st.run_named_action("reset-handoff");
                },
            ));

        let secondary_actions = row()
            .w_full()
            .gap(8.0)
            .flex_wrap()
            .items_center()
            .justify_between()
            .child(secondary_icon_btn(
                "ctx-btn-session-instructions",
                &icons::EDIT,
                13.0,
                "Session instructions…",
                k,
                &t,
                |st: &mut DesktopState| {
                    st.run_named_action("session-instructions");
                },
            ))
            .child(secondary_icon_btn(
                "ctx-btn-all-settings",
                &icons::SLIDERS,
                13.5,
                "All Server Settings…",
                k,
                &t,
                |st: &mut DesktopState| {
                    st.run_named_action("settings");
                },
            ));

        col()
            .w_full()
            .min_w(0.0)
            .padding(16.0)
            .gap(12.0)
            .child(usage_box)
            .child(metrics)
            .child(auto_compact_card)
            .child(primary_actions)
            .child(secondary_actions)
    } else {
        col()
            .w_full()
            .min_w(0.0)
            .padding(24.0)
            .gap(12.0)
            .items_center()
            .child(
                col().w_full().min_w(0.0).items_center().child(
                    text("Open a session to inspect context window usage, spend, and per-model auto-compact thresholds.")
                        .font(k.ty.small)
                        .color(t.muted)
                        .wrap(),
                ),
            )
            .child(secondary_icon_btn(
                "ctx-empty-all-settings",
                &icons::SLIDERS,
                13.5,
                "All Server Settings…",
                k,
                &t,
                |st: &mut DesktopState| {
                    st.run_named_action("settings");
                },
            ))
    };

    let scroll_body = col()
        .key("ctx-enhanced-scroll")
        .w_full()
        .max_h(560.0)
        .shrink()
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(body)
        .scroll_bar(k);

    let card = col()
        .w_full()
        .min_w(0.0)
        .min_h(0.0)
        .child(header)
        .child(scroll_body);
    modal_shell("ctx-enhanced", 580.0, 640.0, &t, card)
}

// ---------------------------------------------------------------------------
// 2. Full Server Settings Modal
// ---------------------------------------------------------------------------

pub fn render_settings_modal(s: &DesktopState, k: &Kit) -> El {
    let t = k.ext::<PocketTokens>();
    let subtitle = s
        .app
        .server_meta
        .pocket_version
        .as_deref()
        .map(|v| format!("Pi Pocket server v{v} · Changes apply immediately"))
        .unwrap_or_else(|| "Server defaults, auto-compact, approvals, and worktrees".to_string());

    let header = modal_header(
        "settings-studio",
        &icons::SLIDERS,
        "Server Settings",
        Some(&subtitle),
        None,
        k,
        &t,
    );

    let mut content = col().w_full().min_w(0.0).padding(16.0).gap(14.0);

    // --- Section 1: Auto-Compact ---
    let active_model_key = s
        .app
        .active_room()
        .and_then(|r| r.agent.model.as_ref())
        .map(|m| format!("{}/{}", m.provider, m.model_id));

    let mut ac_body = col()
        .w_full()
        .min_w(0.0)
        .gap(10.0)
        .child(render_active_model_auto_compact_box(
            "settings-ac",
            active_model_key.as_deref(),
            s,
            k,
            &t,
        ));

    // All configured model_auto_compact_at overrides
    let mut overrides: Vec<(&String, &u64)> = s
        .app
        .server_meta
        .model_auto_compact_at
        .iter()
        .collect();
    overrides.sort_by_key(|(a, _)| *a);

    let mut overrides_col = col().w_full().min_w(0.0).gap(6.0).child(
        text("Configured Model Overrides")
            .font(k.ty.small_medium)
            .color(t.muted),
    );
    if overrides.is_empty() {
        overrides_col = overrides_col.child(
            col().w_full().min_w(0.0).child(
                text("No custom per-model auto-compact overrides configured.")
                    .font(k.ty.small)
                    .color(t.faint)
                    .wrap(),
            ),
        );
    } else {
        for (model_id, &tokens) in overrides {
            let model_cl = model_id.clone();
            overrides_col = overrides_col.child(
                row()
                    .key(format!("settings-ac-ov-{model_id}"))
                    .w_full()
                    .px(10.0)
                    .py(6.0)
                    .gap(8.0)
                    .items_center()
                    .radius(t.r_row)
                    .fill(t.well)
                    .border(1.0, t.hair)
                    .child(
                        text(model_id)
                            .font(k.ty.mono)
                            .color(t.text)
                            .grow(1.0)
                            .min_w(0.0)
                            .truncate(),
                    )
                    .child(badge_pill(
                        &format_token_count(tokens),
                        t.brand,
                        t.brand_soft,
                        k,
                        &t,
                    ))
                    .child(compact_btn(
                        format!("settings-ac-ov-reset-{model_id}"),
                        "Reset",
                        k,
                        &t,
                        move |st: &mut DesktopState| {
                            st.app.server_meta.model_auto_compact_at.remove(&model_cl);
                            st.dispatch(AppAction::SetModelAutoCompact {
                                model: model_cl.clone(),
                                tokens: None,
                            });
                        },
                    )),
            );
        }
    }
    ac_body = ac_body.child(overrides_col);

    // PiP Auto-Compact segmented control
    let pip_at = s.app.server_meta.pip_compact_at;
    let pip_opts: &[(&str, u64)] = &[
        ("As sessions do", 0),
        ("40k", 40_000),
        ("60k", 60_000),
        ("100k", 100_000),
    ];
    let mut pip_seg = segmented_container(&t);
    for &(label, val) in pip_opts {
        let active = pip_at == val;
        pip_seg = pip_seg.child(segment_item(
            format!("settings-pip-ac-{val}"),
            label,
            active,
            k,
            &t,
            move |st: &mut DesktopState| {
                st.app.server_meta.pip_compact_at = val;
                st.dispatch(AppAction::UpdateServerSetting {
                    key: "pipCompactAt".to_string(),
                    value: json!(val),
                });
            },
        ));
    }
    ac_body = ac_body.child(
        row()
            .w_full()
            .items_center()
            .justify_between()
            .gap(10.0)
            .flex_wrap()
            .child(
                col()
                    .min_w(0.0)
                    .gap(1.0)
                    .child(text("PiP Auto-Compact").font(k.ty.ui_medium).color(t.text))
                    .child(
                        text("Context threshold for the PiP assistant.")
                            .font(k.ty.small)
                            .color(t.muted),
                    ),
            )
            .child(pip_seg),
    );

    content = content.child(section_card(
        &icons::COMPACT,
        "Auto-Compact",
        "Keep long sessions responsive by compacting before the full context window.",
        ac_body,
        k,
        &t,
    ));

    // --- Section 2: Lancet Guard & Approvals ---
    let cur_rule = s
        .app
        .server_meta
        .approval_rule
        .as_deref()
        .unwrap_or("anyone");
    let mut approval_seg = segmented_container(&t);
    for &(label, val) in &[("Anyone", "anyone"), ("Requires someone else", "others")] {
        let active = cur_rule.eq_ignore_ascii_case(val);
        approval_seg = approval_seg.child(segment_item(
            format!("settings-approval-rule-{val}"),
            label,
            active,
            k,
            &t,
            move |st: &mut DesktopState| {
                st.app.server_meta.approval_rule = Some(val.to_string());
                st.dispatch(AppAction::UpdateServerSetting {
                    key: "approvalRule".to_string(),
                    value: Value::String(val.to_string()),
                });
            },
        ));
    }

    let guard_badge = if s.app.guard.enabled && s.app.guard.ready {
        badge_pill_icon(&icons::SHIELD, 12.5, "Lancet Guard active", t.ok, t.ok_soft, k, &t)
    } else if s.app.guard.enabled {
        badge_pill_icon(&icons::SHIELD, 12.5, "Lancet Guard warming up", t.warn, t.warn_soft, k, &t)
    } else if s.app.guard.available {
        badge_pill_icon(&icons::SHIELD, 12.5, "Lancet Guard available", t.muted, t.well, k, &t)
    } else {
        badge_pill("Guard status unknown", t.faint, t.well, k, &t)
    };

    let guard_body = col()
        .w_full()
        .min_w(0.0)
        .gap(8.0)
        .child(
            row()
                .w_full()
                .items_center()
                .justify_between()
                .gap(10.0)
                .flex_wrap()
                .child(
                    col()
                        .min_w(0.0)
                        .gap(1.0)
                        .child(text("Approval Rule").font(k.ty.ui_medium).color(t.text))
                        .child(
                            text("Who may approve gated tool requests.")
                                .font(k.ty.small)
                                .color(t.muted),
                        ),
                )
                .child(approval_seg),
        )
        .child(row().w_full().items_center().gap(8.0).child(guard_badge));

    content = content.child(section_card(
        &icons::SHIELD,
        "Lancet Guard & Approvals",
        "Control approval sign-off rules for protected actions.",
        guard_body,
        k,
        &t,
    ));

    // --- Section 3: Rate-Limit Wait ---
    let cur_limit_wait = s.app.server_meta.limit_wait_hours;
    let mut limit_seg = segmented_container(&t);
    for &(label, hours) in &[
        ("Off", 0_u32),
        ("1h", 1),
        ("6h", 6),
        ("12h", 12),
        ("24h", 24),
    ] {
        let active = cur_limit_wait == hours;
        limit_seg = limit_seg.child(segment_item(
            format!("settings-limit-wait-{hours}"),
            label,
            active,
            k,
            &t,
            move |st: &mut DesktopState| {
                st.app.server_meta.limit_wait_hours = hours;
                st.dispatch(AppAction::UpdateServerSetting {
                    key: "limitWaitHours".to_string(),
                    value: json!(hours),
                });
            },
        ));
    }

    let limit_body = row()
        .w_full()
        .items_center()
        .justify_between()
        .gap(10.0)
        .flex_wrap()
        .child(
            col()
                .min_w(0.0)
                .gap(1.0)
                .child(text("Max Wait Window").font(k.ty.ui_medium).color(t.text))
                .child(
                    text("Wait automatically when a provider hits rate limits.")
                        .font(k.ty.small)
                        .color(t.muted),
                ),
        )
        .child(limit_seg);

    content = content.child(section_card(
        &icons::CLOCK,
        "Rate-Limit Wait",
        "Pause and retry runs automatically instead of failing immediately on quota windows.",
        limit_body,
        k,
        &t,
    ));

    // --- Section 4: Git Worktrees ---
    let wt_enabled = s.app.server_meta.worktrees_enabled;
    let wt_cleanup = s.app.server_meta.worktree_cleanup_on_complete;
    let wt_delay = s.app.server_meta.worktree_cleanup_delay_hours;

    let mut delay_seg = segmented_container(&t);
    for &(label, hours) in &[
        ("1h", 1_u32),
        ("2h", 2),
        ("4h", 4),
        ("12h", 12),
        ("24h", 24),
    ] {
        let active = wt_delay == hours;
        delay_seg = delay_seg.child(segment_item(
            format!("settings-wt-delay-{hours}"),
            label,
            active,
            k,
            &t,
            move |st: &mut DesktopState| {
                st.app.server_meta.worktree_cleanup_delay_hours = hours;
                st.dispatch(AppAction::UpdateServerSetting {
                    key: "worktreeCleanupDelayHours".to_string(),
                    value: json!(hours),
                });
            },
        ));
    }

    let wt_body = col()
        .w_full()
        .min_w(0.0)
        .gap(8.0)
        .child(toggle_row(
            "settings-wt-enabled",
            "Enable Git Worktrees",
            "Allow new sessions and forks to run in isolated git worktrees.",
            wt_enabled,
            k,
            &t,
            |st: &mut DesktopState| {
                let next = !st.app.server_meta.worktrees_enabled;
                st.app.server_meta.worktrees_enabled = next;
                st.dispatch(AppAction::UpdateServerSetting {
                    key: "worktreesEnabled".to_string(),
                    value: Value::Bool(next),
                });
            },
        ))
        .child(toggle_row(
            "settings-wt-cleanup",
            "Cleanup on Complete",
            "Automatically clean up worktrees after a session finishes.",
            wt_cleanup,
            k,
            &t,
            |st: &mut DesktopState| {
                let next = !st.app.server_meta.worktree_cleanup_on_complete;
                st.app.server_meta.worktree_cleanup_on_complete = next;
                st.dispatch(AppAction::UpdateServerSetting {
                    key: "worktreeCleanupOnComplete".to_string(),
                    value: Value::Bool(next),
                });
            },
        ))
        .child(
            row()
                .w_full()
                .items_center()
                .justify_between()
                .gap(10.0)
                .flex_wrap()
                .child(
                    col()
                        .min_w(0.0)
                        .gap(1.0)
                        .child(text("Cleanup Delay").font(k.ty.ui_medium).color(t.text))
                        .child(
                            text("Time to retain completed worktrees before pruning.")
                                .font(k.ty.small)
                                .color(t.muted),
                        ),
                )
                .child(delay_seg),
        );

    content = content.child(section_card(
        &icons::BRANCH,
        "Git Worktrees",
        "Manage isolated git worktree creation and automatic cleanup.",
        wt_body,
        k,
        &t,
    ));

    // --- Section 5: Default Model ---
    let default_model_desc = if let Some(spec) = &s.app.server_meta.default_model {
        match spec.thinking_level.as_deref() {
            Some(tl) if !tl.is_empty() => {
                format!("{}/{} (thinking: {tl})", spec.provider, spec.model_id)
            }
            _ => format!("{}/{}", spec.provider, spec.model_id),
        }
    } else {
        "No explicit default (server chooses automatically)".to_string()
    };

    let mut dm_actions = row().gap(8.0).items_center().child(secondary_icon_btn(
        "settings-default-model-picker",
        &icons::CPU,
        13.0,
        "Open Model Picker…",
        k,
        &t,
        |st: &mut DesktopState| {
            st.run_named_action("model-picker");
        },
    ));
    if s.app.server_meta.default_model.is_some() {
        dm_actions = dm_actions.child(danger_icon_btn(
            "settings-default-model-clear",
            &icons::TRASH,
            13.0,
            "Clear default",
            k,
            &t,
            |st: &mut DesktopState| {
                st.app.server_meta.default_model = None;
                st.dispatch(AppAction::UpdateServerSetting {
                    key: "defaultModel".to_string(),
                    value: Value::Null,
                });
            },
        ));
    }

    let dm_body = row()
        .w_full()
        .items_center()
        .justify_between()
        .gap(10.0)
        .flex_wrap()
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(text("Current Default").font(k.ty.small_medium).color(t.muted))
                .child(text(default_model_desc).font(k.ty.mono).color(t.text).truncate()),
        )
        .child(dm_actions);

    content = content.child(section_card(
        &icons::CPU,
        "Default Model",
        "Model assigned to newly created sessions.",
        dm_body,
        k,
        &t,
    ));

    // --- Section 6: Classifier Model ---
    let cur_classifier = s.app.server_meta.classifier_model.as_deref();
    let none_active = cur_classifier.is_none_or(|v| v.trim().is_empty());

    let mut clf_pills = row().w_full().gap(6.0).flex_wrap().items_center().child(
        choice_pill(
            "settings-clf-none",
            "Default / None",
            none_active,
            k,
            &t,
            |st: &mut DesktopState| {
                st.app.server_meta.classifier_model = None;
                st.dispatch(AppAction::UpdateServerSetting {
                    key: "classifierModel".to_string(),
                    value: Value::Null,
                });
            },
        ),
    );

    for (idx, opt) in s.app.classifier_models.iter().take(12).enumerate() {
        let spec = opt.spec.clone();
        let active = cur_classifier == Some(opt.spec.as_str());
        let label = if opt.name.trim().is_empty() {
            opt.spec.as_str()
        } else {
            opt.name.as_str()
        };
        clf_pills = clf_pills.child(choice_pill(
            format!("settings-clf-{idx}-{}", opt.spec),
            label,
            active,
            k,
            &t,
            move |st: &mut DesktopState| {
                st.app.server_meta.classifier_model = Some(spec.clone());
                st.dispatch(AppAction::UpdateServerSetting {
                    key: "classifierModel".to_string(),
                    value: Value::String(spec.clone()),
                });
            },
        ));
    }

    content = content.child(section_card(
        &icons::SPARKLE,
        "Classifier Model",
        "Fast model used for session titles, summaries, and lightweight classification.",
        clf_pills,
        k,
        &t,
    ));

    // --- Section 7: Subagent Allowed Models ---
    let mut allowed_chips = row().w_full().gap(6.0).flex_wrap().items_center();
    if s.app.server_meta.subagent_models.is_empty() {
        allowed_chips = allowed_chips.child(
            text("No explicit allowlist — subagents may use any available model.")
                .font(k.ty.small)
                .color(t.faint),
        );
    } else {
        for (idx, model_spec) in s.app.server_meta.subagent_models.iter().enumerate() {
            let model_cl = model_spec.clone();
            allowed_chips = allowed_chips.child(
                row()
                    .key(format!("settings-sub-allowed-{idx}-{model_spec}"))
                    .px(9.0)
                    .py(4.0)
                    .gap(6.0)
                    .items_center()
                    .radius(t.r_pill)
                    .fill(t.brand_soft)
                    .border(1.0, t.brand.alpha(0.45))
                    .hover_fill(t.err_soft)
                    .fluid()
                    .cursor(Cursor::Pointer)
                    .hit()
                    .on_press(move |st: &mut DesktopState| {
                        st.app
                            .server_meta
                            .subagent_models
                            .retain(|m| m != &model_cl);
                        st.dispatch(AppAction::SetSubagentModel {
                            model: model_cl.clone(),
                            allowed: false,
                        });
                    })
                    .child(text(model_spec).font(k.ty.mono).color(t.brand).truncate())
                    .child(icons::svg(&icons::CLOSE, 11.5, t.brand)),
            );
        }
    }

    let mut quick_add = row().w_full().gap(6.0).flex_wrap().items_center();
    let mut added_count = 0usize;
    for (idx, m) in s.app.models.iter().enumerate() {
        if added_count >= 12 {
            break;
        }
        let spec = format!("{}/{}", m.provider, m.id);
        if s.app.server_meta.subagent_models.iter().any(|x| x == &spec) {
            continue;
        }
        added_count += 1;
        let label = if m.name.trim().is_empty() {
            m.id.as_str()
        } else {
            m.name.as_str()
        };
        let spec_cl = spec.clone();
        quick_add = quick_add.child(
            row()
                .key(format!("settings-sub-add-{idx}-{spec}"))
                .px(9.0)
                .py(4.0)
                .gap(5.0)
                .items_center()
                .radius(t.r_pill)
                .fill(t.well)
                .border(1.0, t.hair)
                .hover_fill(k.c.hover)
                .cursor(Cursor::Pointer)
                .hit()
                .on_press(move |st: &mut DesktopState| {
                    if !st
                        .app
                        .server_meta
                        .subagent_models
                        .iter()
                        .any(|x| x == &spec_cl)
                    {
                        st.app.server_meta.subagent_models.push(spec_cl.clone());
                    }
                    st.dispatch(AppAction::SetSubagentModel {
                        model: spec_cl.clone(),
                        allowed: true,
                    });
                })
                .child(icons::svg(&icons::PLUS, 11.5, t.muted))
                .child(text(label).font(k.ty.small_medium).color(t.body)),
        );
    }

    let mut subagent_body = col()
        .w_full()
        .min_w(0.0)
        .gap(8.0)
        .child(
            text("Allowed Models (click chip to remove)")
                .font(k.ty.small_medium)
                .color(t.muted),
        )
        .child(allowed_chips);
    if added_count > 0 {
        subagent_body = subagent_body
            .child(
                text("Quick Add")
                    .font(k.ty.small_medium)
                    .color(t.muted),
            )
            .child(quick_add);
    }

    content = content.child(section_card(
        &icons::USERS,
        "Subagent Allowed Models",
        "Restrict which models spawned subagents are permitted to run.",
        subagent_body,
        k,
        &t,
    ));

    let scroll_body = col()
        .key("settings-modal-scroll")
        .w_full()
        .h(540.0)
        .shrink()
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(content)
        .scroll_bar(k);

    let card = col()
        .w_full()
        .min_w(0.0)
        .min_h(0.0)
        .child(header)
        .child(scroll_body);
    modal_shell("settings-studio", 680.0, 640.0, &t, card)
}

// ---------------------------------------------------------------------------
// 3. Providers & Authentication Modal
// ---------------------------------------------------------------------------

pub fn render_providers_modal(s: &DesktopState, k: &Kit) -> El {
    let t = k.ext::<PocketTokens>();
    let configured_count = s.app.providers.iter().filter(|p| p.configured).count();
    let total_count = s.app.providers.len();
    let subtitle = if total_count > 0 {
        format!("{configured_count} of {total_count} providers configured")
    } else {
        "Manage API keys, OAuth sign-in, and custom OpenAI-compatible providers".to_string()
    };

    let header_actions = row()
        .gap(6.0)
        .items_center()
        .child(compact_icon_btn(
            "prov-refresh-models",
            &icons::RELOAD,
            13.0,
            "Refresh models",
            k,
            &t,
            |st: &mut DesktopState| {
                st.dispatch(AppAction::RefreshModels);
            },
        ))
        .child(compact_icon_btn(
            "prov-reload",
            &icons::RELOAD,
            13.0,
            "Reload",
            k,
            &t,
            |st: &mut DesktopState| {
                st.dispatch(AppAction::LoadProviders);
            },
        ));

    let header = modal_header(
        "providers",
        &icons::KEY,
        "Providers & Authentication",
        Some(&subtitle),
        Some(header_actions),
        k,
        &t,
    );

    let mut scroll_inner = col().w_full().min_w(0.0).padding(16.0).gap(14.0);

    // Live Interactive Sign-In Card
    if let Some(flow) = &s.app.auth_flow {
        scroll_inner = scroll_inner.child(render_auth_flow_card(flow, s, k, &t));
    }

    // Built-in Providers List
    let mut providers_col = col().w_full().min_w(0.0).gap(8.0);
    if s.app.providers.is_empty() {
        providers_col = providers_col.child(
            col()
                .w_full()
                .min_w(0.0)
                .padding(16.0)
                .items_center()
                .radius(t.r_card)
                .fill(t.card)
                .border(1.0, t.hair)
                .child(
                    text("No providers reported yet. Click Reload to fetch provider status.")
                        .font(k.ty.small)
                        .color(t.muted)
                        .wrap(),
                ),
        );
    } else {
        for p in &s.app.providers {
            providers_col = providers_col.child(render_provider_row(p, k, &t));
        }
    }

    scroll_inner = scroll_inner.child(section_card(
        &icons::KEY,
        "Built-In Providers",
        "Sign in with OAuth or configure an API key per provider.",
        providers_col,
        k,
        &t,
    ));

    // Custom Providers Section
    let mut custom_col = col().w_full().min_w(0.0).gap(8.0);
    if s.app.custom_providers.is_empty() {
        custom_col = custom_col.child(
            col().w_full().min_w(0.0).child(
                text("No custom OpenAI-compatible providers added yet.")
                    .font(k.ty.small)
                    .color(t.faint)
                    .wrap(),
            ),
        );
    } else {
        for cp in &s.app.custom_providers {
            custom_col = custom_col.child(render_custom_provider_row(cp, k, &t));
        }
    }

    // Compact inline Add form
    let name_input = el()
        .key("custom-prov-name-wrap")
        .grow(1.0)
        .min_w(0.0)
        .child(
            TextInput::new(&s.custom_prov_name_edit)
                .placeholder("Name (e.g. Ollama)")
                .width(None)
                .on_edit(|st: &mut DesktopState| &mut st.custom_prov_name_edit)
                .build(k),
        );
    let url_input = el()
        .key("custom-prov-url-wrap")
        .grow(1.4)
        .min_w(0.0)
        .child(
            TextInput::new(&s.custom_prov_url_edit)
                .placeholder("https://api.example.com/v1")
                .width(None)
                .on_edit(|st: &mut DesktopState| &mut st.custom_prov_url_edit)
                .build(k),
        );
    let key_input = el()
        .key("custom-prov-key-wrap")
        .grow(1.0)
        .min_w(0.0)
        .child(
            TextInput::new(&s.custom_prov_key_edit)
                .secure()
                .placeholder("API key (optional)")
                .width(None)
                .on_edit(|st: &mut DesktopState| &mut st.custom_prov_key_edit)
                .on_submit(|st: &mut DesktopState, _tx: &mut Tx| {
                    submit_custom_provider(st);
                })
                .build(k),
        );

    let add_form = col()
        .w_full()
        .min_w(0.0)
        .padding(10.0)
        .gap(8.0)
        .radius(t.r_card)
        .fill(t.well)
        .border(1.0, t.hair)
        .child(
            text("Add Custom Provider")
                .font(k.ty.small_medium)
                .color(t.text),
        )
        .child(
            row()
                .w_full()
                .gap(8.0)
                .items_center()
                .child(name_input)
                .child(url_input),
        )
        .child(
            row()
                .w_full()
                .gap(8.0)
                .items_center()
                .child(key_input)
                .child(primary_icon_btn(
                    "custom-prov-add-btn",
                    &icons::PLUS,
                    13.5,
                    "Add Provider",
                    k,
                    &t,
                    submit_custom_provider,
                )),
        );

    custom_col = custom_col.child(add_form);

    scroll_inner = scroll_inner.child(section_card(
        &icons::GLOBE,
        "Custom Providers",
        "Connect local or OpenAI-compatible endpoints (Ollama, vLLM, LiteLLM, etc.).",
        custom_col,
        k,
        &t,
    ));

    let scroll_body = col()
        .key("providers-modal-scroll")
        .w_full()
        .h(480.0)
        .shrink()
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(scroll_inner)
        .scroll_bar(k);

    let card = col()
        .w_full()
        .min_w(0.0)
        .min_h(0.0)
        .child(header)
        .child(scroll_body);
    modal_shell("providers", 680.0, 620.0, &t, card)
}

fn submit_custom_provider(st: &mut DesktopState) {
    let name = st.custom_prov_name_edit.text.trim().to_string();
    let base_url = st.custom_prov_url_edit.text.trim().to_string();
    let key = st.custom_prov_key_edit.text.trim().to_string();

    if name.is_empty() || base_url.is_empty() {
        st.app
            .push_notice("warning", "Enter both a provider name and base URL");
        return;
    }

    let no_key = key.is_empty();
    let api_key = (!no_key).then_some(key);

    st.dispatch(AppAction::CreateCustomProvider {
        name,
        base_url,
        api_key,
        no_key,
    });
    st.custom_prov_name_edit.clear();
    st.custom_prov_url_edit.clear();
    st.custom_prov_key_edit.clear();
}

fn render_auth_flow_card(
    flow: &AuthEventPayload,
    s: &DesktopState,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let provider_label = if flow.provider_name.trim().is_empty() {
        flow.provider_id.as_str()
    } else {
        flow.provider_name.as_str()
    };

    let ev = flow.event.as_ref();
    let auth_url = ev.and_then(|v| {
        v.get("url")
            .or_else(|| v.get("authUrl"))
            .or_else(|| v.get("auth_url"))
            .or_else(|| v.get("verificationUri"))
            .or_else(|| v.get("verification_uri"))
            .and_then(Value::as_str)
    });
    let device_code = ev.and_then(|v| {
        v.get("deviceCode")
            .or_else(|| v.get("device_code"))
            .and_then(Value::as_str)
    });
    let user_code = ev.and_then(|v| {
        v.get("userCode")
            .or_else(|| v.get("user_code"))
            .or_else(|| v.get("code"))
            .and_then(Value::as_str)
    });
    let event_instructions = ev.and_then(|v| {
        v.get("instructions")
            .or_else(|| v.get("message"))
            .and_then(Value::as_str)
    });

    let prompt_val = flow.prompt.as_ref();
    let prompt_msg = prompt_val.and_then(|v| {
        v.get("message")
            .or_else(|| v.get("label"))
            .or_else(|| v.get("prompt"))
            .and_then(Value::as_str)
    });
    let prompt_placeholder = prompt_val
        .and_then(|v| v.get("placeholder").and_then(Value::as_str))
        .unwrap_or("Paste code or API key…");
    let prompt_secret = prompt_val
        .and_then(|v| {
            v.get("secret")
                .or_else(|| v.get("password"))
                .and_then(Value::as_bool)
        })
        .unwrap_or(false);

    let is_error = flow.error.as_deref().is_some_and(|e| !e.trim().is_empty())
        || flow.ok == Some(false)
        || flow.step.eq_ignore_ascii_case("error");
    let is_done = flow.ok == Some(true)
        || flow.step.eq_ignore_ascii_case("done")
        || flow.step.eq_ignore_ascii_case("complete");

    let border_col = if is_error {
        t.err.alpha(0.55)
    } else if is_done {
        t.ok.alpha(0.55)
    } else {
        t.brand.alpha(0.55)
    };
    let fill_col = if is_error {
        t.err_soft
    } else if is_done {
        t.ok_soft
    } else {
        t.brand_soft
    };

    let mut card = col()
        .key(format!("prov-auth-flow-{}", flow.flow_id))
        .w_full()
        .min_w(0.0)
        .padding(12.0)
        .gap(8.0)
        .radius(10.0)
        .fill(fill_col)
        .border(1.0, border_col);

    let step_badge = if is_error {
        badge_pill_icon(&icons::ALERT, 12.0, "Sign-in error", t.err, t.card_raised, k, t)
    } else if is_done {
        badge_pill_icon(&icons::CHECK, 12.5, "Signed in", t.ok, t.card_raised, k, t)
    } else {
        badge_pill(&flow.step, t.brand, t.card_raised, k, t)
    };

    card = card.child(
        row()
            .w_full()
            .items_center()
            .justify_between()
            .gap(8.0)
            .child(
                text(format!("Sign in · {provider_label}"))
                    .font(k.ty.body_medium)
                    .color(t.text)
                    .grow(1.0)
                    .min_w(0.0)
                    .truncate(),
            )
            .child(step_badge),
    );

    if let Some(instr) = event_instructions
        && !instr.trim().is_empty()
    {
        card = card.child(
            col()
                .w_full()
                .min_w(0.0)
                .child(text(instr).font(k.ty.small).color(t.body).wrap()),
        );
    }

    if let Some(url) = auth_url
        && !url.trim().is_empty()
    {
        card = card.child(
            col()
                .w_full()
                .min_w(0.0)
                .padding(8.0)
                .gap(3.0)
                .radius(t.r_row)
                .fill(t.card_raised)
                .border(1.0, t.hair)
                .child(text("Authorization URL").font(k.ty.small_medium).color(t.muted))
                .child(text(url).font(k.ty.mono).color(t.link).wrap()),
        );
    }

    if user_code.is_some() || device_code.is_some() {
        let mut codes_row = row().w_full().gap(10.0).flex_wrap().items_center();
        if let Some(uc) = user_code
            && !uc.trim().is_empty()
        {
            codes_row = codes_row.child(
                col()
                    .px(10.0)
                    .py(6.0)
                    .gap(2.0)
                    .radius(t.r_row)
                    .fill(t.card_raised)
                    .border(1.0, t.hair_strong)
                    .child(text("User Code").font(k.ty.small).color(t.muted))
                    .child(text(uc).font(k.ty.mono).color(t.text)),
            );
        }
        if let Some(dc) = device_code
            && !dc.trim().is_empty()
        {
            codes_row = codes_row.child(
                col()
                    .px(10.0)
                    .py(6.0)
                    .gap(2.0)
                    .radius(t.r_row)
                    .fill(t.card_raised)
                    .border(1.0, t.hair)
                    .child(text("Device Code").font(k.ty.small).color(t.muted))
                    .child(text(dc).font(k.ty.mono).color(t.body)),
            );
        }
        card = card.child(codes_row);
    }

    if let Some(err) = flow.error.as_deref()
        && !err.trim().is_empty()
    {
        card = card.child(
            col()
                .w_full()
                .min_w(0.0)
                .padding(8.0)
                .radius(t.r_row)
                .fill(t.card_raised)
                .border(1.0, t.err.alpha(0.4))
                .child(text(err).font(k.ty.small_medium).color(t.err).wrap()),
        );
    }

    if let Some(details) = flow.details.as_deref()
        && !details.trim().is_empty()
    {
        card = card.child(
            col()
                .w_full()
                .min_w(0.0)
                .child(text(details).font(k.ty.small).color(t.muted).wrap()),
        );
    }

    let flow_id_for_cancel = flow.flow_id.clone();
    if let Some(pid) = flow.prompt_id.clone() {
        let prompt_label = prompt_msg.unwrap_or("Enter response:");
        let flow_id_submit = flow.flow_id.clone();
        let pid_submit = pid.clone();
        let flow_id_submit_btn = flow.flow_id.clone();
        let pid_submit_btn = pid.clone();
        let flow_id_cancel_btn = flow.flow_id.clone();
        let pid_cancel_btn = pid;

        let mut ti = TextInput::new(&s.auth_prompt_edit);
        if prompt_secret {
            ti = ti.secure();
        }
        let input_el = ti
            .placeholder(prompt_placeholder)
            .width(None)
            .autofocus()
            .on_edit(|st: &mut DesktopState| &mut st.auth_prompt_edit)
            .on_submit(move |st: &mut DesktopState, _tx: &mut Tx| {
                let value = st.auth_prompt_edit.text.trim().to_string();
                st.auth_prompt_edit.clear();
                st.dispatch(AppAction::AnswerAuthPrompt {
                    flow_id: flow_id_submit.clone(),
                    prompt_id: pid_submit.clone(),
                    value: Some(value),
                    cancel: false,
                });
            })
            .build(k);

        card = card
            .child(
                col().w_full().min_w(0.0).child(
                    text(prompt_label)
                        .font(k.ty.small_medium)
                        .color(t.text)
                        .wrap(),
                ),
            )
            .child(
                row()
                    .w_full()
                    .gap(8.0)
                    .items_center()
                    .child(
                        el().key("prov-auth-prompt-wrap")
                            .grow(1.0)
                            .min_w(0.0)
                            .child(input_el),
                    )
                    .child(primary_btn(
                        "prov-auth-submit",
                        "Submit",
                        k,
                        t,
                        move |st: &mut DesktopState| {
                            let value = st.auth_prompt_edit.text.trim().to_string();
                            st.auth_prompt_edit.clear();
                            st.dispatch(AppAction::AnswerAuthPrompt {
                                flow_id: flow_id_submit_btn.clone(),
                                prompt_id: pid_submit_btn.clone(),
                                value: Some(value),
                                cancel: false,
                            });
                        },
                    ))
                    .child(secondary_btn(
                        "prov-auth-cancel",
                        "Cancel",
                        k,
                        t,
                        move |st: &mut DesktopState| {
                            st.auth_prompt_edit.clear();
                            st.dispatch(AppAction::AnswerAuthPrompt {
                                flow_id: flow_id_cancel_btn.clone(),
                                prompt_id: pid_cancel_btn.clone(),
                                value: None,
                                cancel: true,
                            });
                        },
                    )),
            );
    } else if is_done || is_error {
        card = card.child(
            row().w_full().gap(8.0).items_center().child(secondary_btn(
                "prov-auth-dismiss",
                "Dismiss",
                k,
                t,
                |st: &mut DesktopState| {
                    st.app.auth_flow = None;
                    st.auth_prompt_edit.clear();
                },
            )),
        );
    } else {
        card = card.child(
            row()
                .w_full()
                .gap(8.0)
                .items_center()
                .justify_between()
                .child(
                    text("Waiting for authentication to complete…")
                        .font(k.ty.small)
                        .color(t.muted),
                )
                .child(secondary_btn(
                    "prov-auth-cancel-flow",
                    "Cancel",
                    k,
                    t,
                    move |st: &mut DesktopState| {
                        st.auth_prompt_edit.clear();
                        st.dispatch(AppAction::CancelAuthFlow(flow_id_for_cancel.clone()));
                    },
                )),
        );
    }

    card
}

fn render_provider_row(p: &ProviderRow, k: &Kit, t: &PocketTokens) -> El {
    let status_label = if p.configured {
        p.label
            .as_deref()
            .filter(|l| !l.trim().is_empty())
            .unwrap_or("Configured")
    } else {
        "Not configured"
    };

    let status_pill = if p.configured {
        badge_pill_icon(&icons::CHECK, 12.5, status_label, t.ok, t.ok_soft, k, t)
    } else {
        badge_pill(status_label, t.faint, t.well, k, t)
    };

    let mut top_meta = row()
        .w_full()
        .gap(6.0)
        .flex_wrap()
        .items_center()
        .child(text(&p.name).font(k.ty.ui_medium).color(t.text).truncate())
        .child(status_pill);

    if let Some(src) = p.source.as_deref()
        && !src.trim().is_empty()
    {
        top_meta = top_meta.child(badge_pill(src, t.muted, t.well, k, t));
    }

    if p.models > 0 {
        top_meta = top_meta.child(badge_pill(
            &format!(
                "{} {}",
                p.models,
                if p.models == 1 { "model" } else { "models" }
            ),
            t.muted,
            t.well,
            k,
            t,
        ));
    }

    if let Some(msg) = p.needs_sign_in.as_deref()
        && !msg.trim().is_empty()
    {
        top_meta = top_meta.child(badge_pill(msg, t.warn, t.warn_soft, k, t));
    }

    let mut left_col = col().grow(1.0).min_w(0.0).gap(3.0).child(top_meta);
    if let Some(about) = p.about.as_deref()
        && !about.trim().is_empty()
    {
        left_col = left_col.child(
            col()
                .w_full()
                .min_w(0.0)
                .child(text(about).font(k.ty.small).color(t.muted).wrap()),
        );
    }

    let mut actions = row().gap(6.0).items_center();
    if p.api_key || p.oauth.is_none() {
        let pid = p.id.clone();
        actions = actions.child(compact_icon_btn(
            format!("prov-apikey-{}", p.id),
            &icons::KEY,
            13.0,
            "API Key",
            k,
            t,
            move |st: &mut DesktopState| {
                st.auth_prompt_edit.clear();
                st.dispatch(AppAction::ProviderLogin {
                    provider_id: pid.clone(),
                    login_type: "api_key".to_string(),
                });
            },
        ));
    }

    if p.oauth.is_some() {
        let pid = p.id.clone();
        actions = actions.child(compact_icon_btn(
            format!("prov-oauth-{}", p.id),
            &icons::ARROW_UP_RIGHT,
            13.0,
            "OAuth",
            k,
            t,
            move |st: &mut DesktopState| {
                st.auth_prompt_edit.clear();
                st.dispatch(AppAction::ProviderLogin {
                    provider_id: pid.clone(),
                    login_type: "oauth".to_string(),
                });
            },
        ));
    }

    if p.configured {
        let pid = p.id.clone();
        actions = actions.child(danger_compact_icon_btn(
            format!("prov-logout-{}", p.id),
            &icons::TRASH,
            13.0,
            "Sign out",
            k,
            t,
            move |st: &mut DesktopState| {
                st.dispatch(AppAction::ProviderLogout(pid.clone()));
            },
        ));
    }

    row()
        .key(format!("prov-row-{}", p.id))
        .w_full()
        .px(10.0)
        .py(9.0)
        .gap(10.0)
        .items_center()
        .radius(t.r_row)
        .fill(t.well)
        .border(1.0, t.hair)
        .child(left_col)
        .child(actions)
}

fn render_custom_provider_row(cp: &CustomProviderRow, k: &Kit, t: &PocketTokens) -> El {
    let id_del = cp.id.clone();
    let mut meta_row = row()
        .w_full()
        .gap(6.0)
        .items_center()
        .child(text(&cp.name).font(k.ty.ui_medium).color(t.text).truncate());
    if !cp.models.is_empty() {
        meta_row = meta_row.child(badge_pill(
            &format!("{} models", cp.models.len()),
            t.muted,
            t.card,
            k,
            t,
        ));
    }
    if !cp.key.trim().is_empty() {
        meta_row = meta_row.child(badge_pill_icon(
            &icons::CHECK,
            12.0,
            "Key set",
            t.ok,
            t.ok_soft,
            k,
            t,
        ));
    }

    row()
        .key(format!("custom-prov-row-{}", cp.id))
        .w_full()
        .px(10.0)
        .py(8.0)
        .gap(10.0)
        .items_center()
        .radius(t.r_row)
        .fill(t.well)
        .border(1.0, t.hair)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(meta_row)
                .child(
                    text(&cp.base_url)
                        .font(k.ty.mono)
                        .color(t.muted)
                        .truncate(),
                ),
        )
        .child(danger_compact_icon_btn(
            format!("custom-prov-del-{}", cp.id),
            &icons::TRASH,
            13.0,
            "Delete",
            k,
            t,
            move |st: &mut DesktopState| {
                st.dispatch(AppAction::DeleteCustomProvider(id_del.clone()));
            },
        ))
}

// ---------------------------------------------------------------------------
// 4. Usage & Spend Modal
// ---------------------------------------------------------------------------

pub fn render_usage_spend_modal(s: &DesktopState, k: &Kit) -> El {
    let t = k.ext::<PocketTokens>();

    let header_actions = compact_icon_btn(
        "usage-refresh-all",
        &icons::RELOAD,
        13.5,
        "Refresh Usage",
        k,
        &t,
        |st: &mut DesktopState| {
            st.dispatch(AppAction::RefreshUsage(None));
            st.dispatch(AppAction::LoadSpend);
        },
    );

    let header = modal_header(
        "usage-spend",
        &icons::DOLLAR,
        "Usage & Spend",
        Some("Provider rate-limit windows, session spend, and budgets"),
        Some(header_actions),
        k,
        &t,
    );

    let mut content = col().w_full().min_w(0.0).padding(16.0).gap(16.0);

    // --- Section 1: Provider Rate-Limit Windows ---
    let usage_body = if let Some(snap) = &s.app.usage_snapshot {
        if snap.providers.is_empty() {
            col().w_full().min_w(0.0).padding(10.0).child(
                text("No provider rate-limit windows reported yet.")
                    .font(k.ty.small)
                    .color(t.muted)
                    .wrap(),
            )
        } else {
            let mut list = col().w_full().min_w(0.0).gap(10.0);
            for prov in &snap.providers {
                list = list.child(render_usage_provider_card(prov, k, &t));
            }
            list
        }
    } else {
        col().w_full().min_w(0.0).padding(10.0).child(
            text("Usage snapshot not loaded yet. Click Refresh Usage above to query configured providers.")
                .font(k.ty.small)
                .color(t.muted)
                .wrap(),
        )
    };

    content = content.child(section_card(
        &icons::PULSE,
        "Provider Rate-Limit Windows",
        "Live remaining quota across configured subscriptions and API keys.",
        usage_body,
        k,
        &t,
    ));

    // --- Section 2: Spend & Budgets ---
    let spend_body = if let Some(spend) = &s.app.spend_summary {
        let total_spent = spend
            .total
            .unwrap_or_else(|| spend.sessions.iter().map(|r| r.spent).sum());

        let total_banner = row()
            .w_full()
            .px(12.0)
            .py(10.0)
            .gap(12.0)
            .items_center()
            .justify_between()
            .radius(t.r_row)
            .fill(t.well)
            .border(1.0, t.hair_strong)
            .child(
                col()
                    .min_w(0.0)
                    .gap(2.0)
                    .child(text("Total Recorded Spend").font(k.ty.small_medium).color(t.muted))
                    .child(
                        text(format!("${total_spent:.2}"))
                            .font(k.ty.body_medium)
                            .color(t.text),
                    ),
            )
            .child(
                row()
                    .gap(6.0)
                    .items_center()
                    .child(badge_pill(
                        &format!(
                            "{} {}",
                            spend.sessions.len(),
                            if spend.sessions.len() == 1 {
                                "session"
                            } else {
                                "sessions"
                            }
                        ),
                        t.muted,
                        t.card,
                        k,
                        &t,
                    ))
                    .child(badge_pill(
                        &format!(
                            "{} {}",
                            spend.people.len(),
                            if spend.people.len() == 1 {
                                "person"
                            } else {
                                "people"
                            }
                        ),
                        t.muted,
                        t.card,
                        k,
                        &t,
                    )),
            );

        // Shared budget amount input used by per-session Set buttons
        let budget_bar = row()
            .w_full()
            .gap(8.0)
            .items_center()
            .child(
                text("Budget ($)")
                    .font(k.ty.small_medium)
                    .color(t.muted),
            )
            .child(
                el().key("spend-budget-edit-wrap")
                    .w(120.0)
                    .child(
                        TextInput::new(&s.budget_edit)
                            .placeholder("e.g. 5.00")
                            .width(None)
                            .on_edit(|st: &mut DesktopState| &mut st.budget_edit)
                            .build(k),
                    ),
            )
            .child(
                col().grow(1.0).min_w(0.0).child(
                    text("Enter a dollar amount, then click Set on a session row.")
                        .font(k.ty.small)
                        .color(t.faint)
                        .wrap(),
                ),
            );

        // Per-Session Spend Rows
        let mut sessions_col = col().w_full().min_w(0.0).gap(6.0).child(
            text("By Session")
                .font(k.ty.small_medium)
                .color(t.muted),
        );
        if spend.sessions.is_empty() {
            sessions_col = sessions_col.child(
                text("No session spend recorded.")
                    .font(k.ty.small)
                    .color(t.faint),
            );
        } else {
            for sess in &spend.sessions {
                let sid = sess.id;
                let title = if sess.title.trim().is_empty() {
                    format!("Session #{sid}")
                } else {
                    sess.title.clone()
                };
                let (spend_label, spend_color) = match sess.budget {
                    Some(b) if b > 0.0 => {
                        let col = if sess.spent >= b {
                            t.err
                        } else if sess.spent >= b * 0.8 {
                            t.warn
                        } else {
                            t.text
                        };
                        (format!("${:.2} / ${:.2}", sess.spent, b), col)
                    }
                    _ => (format!("${:.2}", sess.spent), t.text),
                };

                let mut sess_left = col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(3.0)
                    .child(
                        row()
                            .w_full()
                            .gap(6.0)
                            .items_center()
                            .child(
                                text(title)
                                    .font(k.ty.ui_compact)
                                    .color(t.text)
                                    .grow(1.0)
                                    .min_w(0.0)
                                    .truncate(),
                            )
                            .child(text(spend_label).font(k.ty.mono).color(spend_color)),
                    );

                if let Some(b) = sess.budget
                    && b > 0.0
                {
                    let frac = (sess.spent / b).clamp(0.0, 1.0) as f32;
                    let bar_col = if frac >= 1.0 {
                        t.err
                    } else if frac >= 0.8 {
                        t.warn
                    } else {
                        t.ok
                    };
                    sess_left = sess_left.child(progress_bar(frac, 4.0, bar_col, &t));
                }

                let mut sess_btns = row().gap(5.0).items_center().child(compact_btn(
                    format!("spend-sess-set-{sid}"),
                    "Set",
                    k,
                    &t,
                    move |st: &mut DesktopState| {
                        let raw = st.budget_edit.text.trim().trim_start_matches('$').trim();
                        match raw.parse::<f64>() {
                            Ok(val) if val.is_finite() && val > 0.0 => {
                                st.dispatch(AppAction::SetSessionBudget {
                                    session: sid,
                                    budget: Some(val),
                                });
                            }
                            _ => {
                                st.app.push_notice(
                                    "warning",
                                    "Enter a positive dollar budget (e.g. 5.00) before clicking Set",
                                );
                            }
                        }
                    },
                ));

                if sess.budget.is_some() {
                    sess_btns = sess_btns.child(danger_compact_icon_btn(
                        format!("spend-sess-clear-{sid}"),
                        &icons::TRASH,
                        13.0,
                        "Clear",
                        k,
                        &t,
                        move |st: &mut DesktopState| {
                            st.dispatch(AppAction::SetSessionBudget {
                                session: sid,
                                budget: None,
                            });
                        },
                    ));
                }

                sessions_col = sessions_col.child(
                    row()
                        .key(format!("spend-sess-row-{sid}"))
                        .w_full()
                        .px(10.0)
                        .py(7.0)
                        .gap(10.0)
                        .items_center()
                        .radius(t.r_row)
                        .fill(t.well)
                        .border(1.0, t.hair)
                        .child(sess_left)
                        .child(sess_btns),
                );
            }
        }

        // Per-Person Spend Rows
        let mut people_col = col().w_full().min_w(0.0).gap(6.0).child(
            text("By Person")
                .font(k.ty.small_medium)
                .color(t.muted),
        );
        if spend.people.is_empty() {
            people_col = people_col.child(
                text("No per-person spend breakdown available.")
                    .font(k.ty.small)
                    .color(t.faint),
            );
        } else {
            for person in &spend.people {
                let display_name = if person.name.trim().is_empty() {
                    person.id.as_str()
                } else {
                    person.name.as_str()
                };
                let amount_str = match person.budget {
                    Some(b) if b > 0.0 => format!("${:.2} / ${:.2}", person.spent, b),
                    _ => format!("${:.2}", person.spent),
                };
                people_col = people_col.child(
                    row()
                        .key(format!("spend-person-row-{}", person.id))
                        .w_full()
                        .px(10.0)
                        .py(7.0)
                        .gap(10.0)
                        .items_center()
                        .justify_between()
                        .radius(t.r_row)
                        .fill(t.well)
                        .border(1.0, t.hair)
                        .child(
                            text(display_name)
                                .font(k.ty.ui_compact)
                                .color(t.text)
                                .grow(1.0)
                                .min_w(0.0)
                                .truncate(),
                        )
                        .child(text(amount_str).font(k.ty.mono).color(t.text)),
                );
            }
        }

        col()
            .w_full()
            .min_w(0.0)
            .gap(10.0)
            .child(total_banner)
            .child(budget_bar)
            .child(sessions_col)
            .child(people_col)
    } else {
        col().w_full().min_w(0.0).padding(10.0).child(
            text("Spend summary not loaded yet. Click Refresh Usage above to load spend and budgets.")
                .font(k.ty.small)
                .color(t.muted)
                .wrap(),
        )
    };

    content = content.child(section_card(
        &icons::DOLLAR,
        "Spend & Budgets",
        "Track session and collaborator API costs and enforce per-session budgets.",
        spend_body,
        k,
        &t,
    ));

    let scroll_body = col()
        .key("usage-spend-scroll")
        .w_full()
        .h(500.0)
        .shrink()
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(content)
        .scroll_bar(k);

    let card = col()
        .w_full()
        .min_w(0.0)
        .min_h(0.0)
        .child(header)
        .child(scroll_body);
    modal_shell("usage-spend", 660.0, 620.0, &t, card)
}

fn render_usage_provider_card(prov: &UsageProvider, k: &Kit, t: &PocketTokens) -> El {
    let kind_label = match prov.kind.to_ascii_lowercase().as_str() {
        "subscription" | "oauth" | "sub" => "Subscription",
        "api_key" | "apikey" | "key" => "API Key",
        "" => "",
        _ => prov.kind.as_str(),
    };

    let mut header_left = row()
        .grow(1.0)
        .min_w(0.0)
        .gap(6.0)
        .flex_wrap()
        .items_center()
        .child(text(&prov.name).font(k.ty.ui_medium).color(t.text).truncate());

    if !kind_label.is_empty() {
        let is_sub = kind_label.eq_ignore_ascii_case("subscription");
        header_left = header_left.child(badge_pill(
            kind_label,
            if is_sub { t.link } else { t.muted },
            if is_sub { t.brand_soft } else { t.card },
            k,
            t,
        ));
    }

    if !prov.status.trim().is_empty() {
        let st_lower = prov.status.to_ascii_lowercase();
        let (fg, bg) = if st_lower.contains("err") || st_lower.contains("fail") {
            (t.err, t.err_soft)
        } else if st_lower.contains("warn") || st_lower.contains("stale") {
            (t.warn, t.warn_soft)
        } else {
            (t.ok, t.ok_soft)
        };
        header_left = header_left.child(badge_pill(&prov.status, fg, bg, k, t));
    }

    let mut header_row = row()
        .w_full()
        .items_center()
        .justify_between()
        .gap(8.0)
        .child(header_left);

    if prov.refreshable == Some(true) {
        let pid = prov.id.clone();
        header_row = header_row.child(compact_icon_btn(
            format!("usage-prov-refresh-{}", prov.id),
            &icons::RELOAD,
            13.0,
            "Refresh",
            k,
            t,
            move |st: &mut DesktopState| {
                st.dispatch(AppAction::RefreshUsage(Some(pid.clone())));
            },
        ));
    }

    let mut card = col()
        .key(format!("usage-prov-card-{}", prov.id))
        .w_full()
        .min_w(0.0)
        .padding(10.0)
        .gap(8.0)
        .radius(t.r_row)
        .fill(t.well)
        .border(1.0, t.hair)
        .child(header_row);

    if prov.windows.is_empty() {
        card = card.child(
            text("No active rate-limit windows reported.")
                .font(k.ty.small)
                .color(t.faint),
        );
    } else {
        for (idx, win) in prov.windows.iter().enumerate() {
            card = card.child(render_usage_window_row(&prov.id, idx, win, k, t));
        }
    }

    card
}

fn render_usage_window_row(
    prov_id: &str,
    idx: usize,
    win: &UsageWindow,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let title = if !win.label.trim().is_empty() {
        win.label.as_str()
    } else if !win.tag.trim().is_empty() {
        win.tag.as_str()
    } else {
        "Window"
    };

    let state_color = match win.state.to_ascii_lowercase().as_str() {
        "err" | "error" | "exhausted" | "critical" | "red" | "limited" => t.err,
        "warn" | "warning" | "low" | "yellow" => t.warn,
        "ok" | "good" | "green" => t.ok,
        _ => match win.left {
            Some(l) if l <= 10 => t.err,
            Some(l) if l <= 25 => t.warn,
            _ => t.ok,
        },
    };

    let right_text = match (win.left, win.detail.as_deref().filter(|d| !d.trim().is_empty())) {
        (Some(left), Some(detail)) => format!("{left}% left · {detail}"),
        (Some(left), None) => format!("{left}% left"),
        (None, Some(detail)) => detail.to_string(),
        (None, None) => "—".to_string(),
    };

    let mut label_row = row()
        .grow(1.0)
        .min_w(0.0)
        .gap(6.0)
        .items_center()
        .child(text(title).font(k.ty.small_medium).color(t.body).truncate());

    if !win.tag.trim().is_empty() && win.tag != title {
        label_row = label_row.child(badge_pill(&win.tag, t.muted, t.card, k, t));
    }
    if let Some(model) = win.model.as_deref()
        && !model.trim().is_empty()
    {
        label_row = label_row.child(badge_pill(model, t.faint, t.card, k, t));
    }

    let mut item = col()
        .key(format!("usage-win-{prov_id}-{idx}-{}", win.id))
        .w_full()
        .min_w(0.0)
        .gap(4.0)
        .child(
            row()
                .w_full()
                .items_center()
                .justify_between()
                .gap(8.0)
                .child(label_row)
                .child(text(right_text).font(k.ty.mono).color(state_color)),
        );

    if let Some(left) = win.left {
        let frac = (left.min(100) as f32) / 100.0;
        item = item.child(progress_bar(frac, 6.0, state_color, t));
    }

    item
}

// ---------------------------------------------------------------------------
// Shared Auto-Compact Per-Model Editor
// ---------------------------------------------------------------------------

fn render_active_model_auto_compact_box(
    key_prefix: &str,
    model_key: Option<&str>,
    s: &DesktopState,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let mut box_col = col()
        .w_full()
        .min_w(0.0)
        .padding(13.0)
        .gap(8.0)
        .radius(10.0)
        .fill(t.card)
        .border(1.0, t.hair_strong);

    let Some(model_key) = model_key else {
        return box_col
            .child(
                text("Per-Model Auto-Compact")
                    .font(k.ty.small_medium)
                    .color(t.muted),
            )
            .child(
                col().w_full().min_w(0.0).child(
                    text("Open a session with an active model to set its custom auto-compact threshold.")
                        .font(k.ty.small)
                        .color(t.faint)
                        .wrap(),
                ),
            );
    };

    let custom_tokens = s
        .app
        .server_meta
        .model_auto_compact_at
        .get(model_key)
        .copied();
    let status_badge = match custom_tokens {
        Some(tokens) => badge_pill(
            &format!("Auto-compacts at {}", format_token_count(tokens)),
            t.brand,
            t.brand_soft,
            k,
            t,
        ),
        None => badge_pill("Model default", t.muted, t.well, k, t),
    };

    let model_for_submit = model_key.to_string();
    let model_for_save = model_key.to_string();
    let model_for_reset = model_key.to_string();

    let input_el = TextInput::new(&s.auto_compact_edit)
        .placeholder("e.g. 400k")
        .width(None)
        .on_edit(|st: &mut DesktopState| &mut st.auto_compact_edit)
        .on_submit(move |st: &mut DesktopState, _tx: &mut Tx| {
            save_model_auto_compact(st, &model_for_submit);
        })
        .build(k);

    box_col = box_col
        .child(
            row()
                .w_full()
                .items_center()
                .justify_between()
                .gap(8.0)
                .flex_wrap()
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(2.0)
                        .child(
                            text("Per-Model Auto-Compact")
                                .font(k.ty.small_medium)
                                .color(t.muted),
                        )
                        .child(text(model_key).font(k.ty.mono).color(t.text).truncate()),
                )
                .child(status_badge),
        )
        .child(
            row()
                .w_full()
                .gap(8.0)
                .items_center()
                .child(
                    el().key(format!("{key_prefix}-input-wrap"))
                        .grow(1.0)
                        .min_w(0.0)
                        .child(input_el),
                )
                .child(primary_btn(
                    format!("{key_prefix}-save"),
                    "Save",
                    k,
                    t,
                    move |st: &mut DesktopState| {
                        save_model_auto_compact(st, &model_for_save);
                    },
                ))
                .child(secondary_btn(
                    format!("{key_prefix}-reset"),
                    "Reset",
                    k,
                    t,
                    move |st: &mut DesktopState| {
                        st.app
                            .server_meta
                            .model_auto_compact_at
                            .remove(&model_for_reset);
                        st.auto_compact_edit.clear();
                        st.dispatch(AppAction::SetModelAutoCompact {
                            model: model_for_reset.clone(),
                            tokens: None,
                        });
                    },
                )),
        );

    box_col
}

fn save_model_auto_compact(st: &mut DesktopState, model_key: &str) {
    let raw = st.auto_compact_edit.text.trim().to_string();
    if raw.is_empty() {
        st.app.push_notice(
            "warning",
            "Enter a token count (e.g. 400k or 1.5m), or click Reset",
        );
        return;
    }
    let Some(tokens) = parse_token_count(&raw) else {
        st.app.push_notice(
            "warning",
            format!("Invalid token count \"{raw}\" — try values like 400k or 1.5m"),
        );
        return;
    };

    st.app
        .server_meta
        .model_auto_compact_at
        .insert(model_key.to_string(), tokens);
    st.auto_compact_edit
        .replace_text(format_token_count(tokens));
    st.dispatch(AppAction::SetModelAutoCompact {
        model: model_key.to_string(),
        tokens: Some(tokens),
    });
}

// ---------------------------------------------------------------------------
// Shared Modal Shell & UI Primitives
// ---------------------------------------------------------------------------

fn close_modal(st: &mut DesktopState) {
    st.app.active_modal = None;
    st.app.preview_palette_index = None;
}

fn modal_shell(key: &str, width: f32, max_h: f32, t: &PocketTokens, card: El) -> El {
    let panel = card
        .key(format!("{key}-panel"))
        .role("dialog")
        .w_full()
        .max_h(max_h)
        .min_h(0.0)
        .shrink()
        .fill(t.card_raised)
        .radius(14.0)
        .border(1.0, t.hair_strong)
        .shadow(
            18.0,
            48.0,
            Color::BLACK.alpha(if t.is_light { 0.16 } else { 0.52 }),
        )
        .clip_rounded(14.0)
        .modal(true, close_modal);

    let frame = col()
        .key(format!("{key}-frame"))
        .w(width)
        .max_w_frac(0.92)
        .max_h_frac(0.90)
        .min_h(0.0)
        .shrink()
        .child(panel);

    col()
        .key(format!("{key}-backdrop"))
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .padding(24.0)
        .center()
        .fill(t.desk.alpha(0.62))
        .child(frame)
}

fn modal_header(
    key_prefix: &str,
    icon: &'static Icon,
    title: &str,
    subtitle: Option<&str>,
    extra: Option<El>,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let icon_badge = el()
        .size(28.0, 28.0)
        .center()
        .radius(8.0)
        .fill(t.brand_soft)
        .border(1.0, t.brand.alpha(0.28))
        .child(icons::svg(icon, 14.0, t.brand));

    let mut title_col = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(2.0)
        .child(text(title).font(k.ty.body_medium).color(t.text));
    if let Some(sub) = subtitle {
        title_col = title_col.child(text(sub).font(k.ty.small).color(t.muted).truncate());
    }

    let close_btn = row()
        .key(format!("{key_prefix}-close"))
        .size(28.0, 28.0)
        .center()
        .radius(7.0)
        .hover_fill(k.c.hover)
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(close_modal)
        .child(icons::svg(&icons::CLOSE, 14.5, t.muted));

    let mut header_row = row()
        .w_full()
        .px(16.0)
        .py(12.0)
        .gap(10.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(icon_badge)
        .child(title_col);

    if let Some(extra_el) = extra {
        header_row = header_row.child(extra_el);
    }

    header_row.child(close_btn)
}

fn section_card(
    icon: &'static Icon,
    title: &str,
    subtitle: &str,
    body: El,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    col()
        .w_full()
        .min_w(0.0)
        .padding(13.0)
        .gap(10.0)
        .radius(10.0)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .child(
            col()
                .w_full()
                .min_w(0.0)
                .gap(3.0)
                .child(
                    row()
                        .w_full()
                        .gap(7.0)
                        .items_center()
                        .child(
                            el().size(22.0, 22.0)
                                .center()
                                .radius(6.0)
                                .fill(t.brand_soft)
                                .child(icons::svg(icon, 13.5, t.brand)),
                        )
                        .child(text(title).font(k.ty.ui_medium).color(t.text)),
                )
                .child(text(subtitle).font(k.ty.small).color(t.muted).wrap()),
        )
        .child(body)
}

fn metric_tile(label: &str, value: &str, value_color: Color, k: &Kit, t: &PocketTokens) -> El {
    col()
        .grow(1.0)
        .min_w(0.0)
        .padding(10.0)
        .gap(3.0)
        .radius(10.0)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .child(text(label).font(k.ty.small).color(t.muted).truncate())
        .child(text(value).font(k.ty.ui_medium).color(value_color).truncate())
}

fn progress_bar(frac: f32, height: f32, color: Color, t: &PocketTokens) -> El {
    let f = frac.clamp(0.0, 1.0);
    if f <= 0.0 {
        el().w_full().h(height).radius(t.r_pill).fill(t.well)
    } else if f >= 1.0 {
        el().w_full()
            .h(height)
            .radius(t.r_pill)
            .fill(t.well)
            .child(el().w_full().h_full().radius(t.r_pill).fill(color))
    } else {
        row()
            .w_full()
            .h(height)
            .radius(t.r_pill)
            .fill(t.well)
            .clip_rounded(t.r_pill)
            .child(el().h_full().grow(f).fill(color))
            .child(el().h_full().grow(1.0 - f))
    }
}

fn segmented_container(t: &PocketTokens) -> El {
    row()
        .padding(2.0)
        .gap(2.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.well)
        .border(1.0, t.hair)
}

fn segment_item(
    key: impl Into<String>,
    label: &str,
    active: bool,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    row()
        .key(key.into())
        .px(9.0)
        .py(4.0)
        .radius(t.r_row)
        .fill(if active {
            t.brand_soft
        } else {
            Color::TRANSPARENT
        })
        .border(
            1.0,
            if active {
                t.brand.alpha(0.5)
            } else {
                Color::TRANSPARENT
            },
        )
        .hover_fill(if active { t.brand_soft } else { k.c.hover })
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(on_press)
        .child(
            text(label)
                .font(k.ty.small_medium)
                .color(if active { t.brand } else { t.muted }),
        )
}

fn choice_pill(
    key: impl Into<String>,
    label: &str,
    active: bool,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    row()
        .key(key.into())
        .px(9.0)
        .py(4.0)
        .radius(t.r_pill)
        .fill(if active { t.brand_soft } else { t.well })
        .border(
            1.0,
            if active {
                t.brand.alpha(0.45)
            } else {
                t.hair
            },
        )
        .hover_fill(if active { t.brand_soft } else { k.c.hover })
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(on_press)
        .child(
            text(label)
                .font(k.ty.small_medium)
                .color(if active { t.brand } else { t.body }),
        )
}

fn toggle_row(
    key: impl Into<String>,
    title: &str,
    desc: &str,
    on: bool,
    k: &Kit,
    t: &PocketTokens,
    on_toggle: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let track = row()
        .w(38.0)
        .h(22.0)
        .px(3.0)
        .items_center()
        .justify_start()
        .radius(t.r_pill)
        .fill(if on { t.brand } else { t.card })
        .border(1.0, if on { t.brand } else { t.hair_strong })
        .child(if on { el().grow(1.0) } else { el() })
        .child(
            el().size(14.0, 14.0)
                .radius(t.r_pill)
                .fill(if on { t.brand_ink } else { t.muted }),
        );

    row()
        .key(key.into())
        .w_full()
        .px(11.0)
        .py(9.0)
        .gap(12.0)
        .items_center()
        .radius(8.0)
        .fill(if on { t.brand_soft } else { t.well })
        .border(1.0, if on { t.brand.alpha(0.35) } else { t.hair })
        .hover_fill(k.c.hover)
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(on_toggle)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(1.0)
                .child(text(title).font(k.ty.ui_medium).color(t.text))
                .child(text(desc).font(k.ty.small).color(t.muted).wrap()),
        )
        .child(track)
}

fn badge_pill(label: &str, fg: Color, bg: Color, k: &Kit, t: &PocketTokens) -> El {
    el().px(7.0)
        .py(2.0)
        .radius(t.r_pill)
        .fill(bg)
        .fluid()
        .child(text(label).font(k.ty.small_medium).color(fg).truncate())
}

fn badge_pill_icon(
    icon: &'static Icon,
    icon_size: f32,
    label: &str,
    fg: Color,
    bg: Color,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    row()
        .px(7.0)
        .py(2.0)
        .gap(4.0)
        .items_center()
        .radius(t.r_pill)
        .fill(bg)
        .fluid()
        .child(icons::svg(icon, icon_size, fg))
        .child(text(label).font(k.ty.small_medium).color(fg).truncate())
}

fn primary_btn(
    key: impl Into<String>,
    label: &str,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    row()
        .key(key.into())
        .px(12.0)
        .py(6.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.brand)
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(on_press)
        .child(text(label).font(k.ty.small_medium).color(t.brand_ink))
}

fn primary_icon_btn(
    key: impl Into<String>,
    icon: &'static Icon,
    icon_size: f32,
    label: &str,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    row()
        .key(key.into())
        .px(12.0)
        .py(6.0)
        .gap(6.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.brand)
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(on_press)
        .child(icons::svg(icon, icon_size, t.brand_ink))
        .child(text(label).font(k.ty.small_medium).color(t.brand_ink))
}

fn secondary_btn(
    key: impl Into<String>,
    label: &str,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    row()
        .key(key.into())
        .px(11.0)
        .py(6.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .hover_fill(k.c.hover)
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(on_press)
        .child(text(label).font(k.ty.small_medium).color(t.text))
}

fn secondary_icon_btn(
    key: impl Into<String>,
    icon: &'static Icon,
    icon_size: f32,
    label: &str,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    row()
        .key(key.into())
        .px(11.0)
        .py(6.0)
        .gap(6.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .hover_fill(k.c.hover)
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(on_press)
        .child(icons::svg(icon, icon_size, t.muted))
        .child(text(label).font(k.ty.small_medium).color(t.text))
}

fn danger_icon_btn(
    key: impl Into<String>,
    icon: &'static Icon,
    icon_size: f32,
    label: &str,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    row()
        .key(key.into())
        .px(11.0)
        .py(6.0)
        .gap(6.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.err_soft)
        .border(1.0, t.err.alpha(0.45))
        .hover_fill(t.err.alpha(0.22))
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(on_press)
        .child(icons::svg(icon, icon_size, t.err))
        .child(text(label).font(k.ty.small_medium).color(t.err))
}

fn compact_btn(
    key: impl Into<String>,
    label: &str,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    row()
        .key(key.into())
        .px(9.0)
        .py(4.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .hover_fill(k.c.hover)
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(on_press)
        .child(text(label).font(k.ty.small_medium).color(t.text))
}

fn compact_icon_btn(
    key: impl Into<String>,
    icon: &'static Icon,
    icon_size: f32,
    label: &str,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    row()
        .key(key.into())
        .px(9.0)
        .py(4.0)
        .gap(5.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .hover_fill(k.c.hover)
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(on_press)
        .child(icons::svg(icon, icon_size, t.muted))
        .child(text(label).font(k.ty.small_medium).color(t.text))
}

fn danger_compact_icon_btn(
    key: impl Into<String>,
    icon: &'static Icon,
    icon_size: f32,
    label: &str,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    row()
        .key(key.into())
        .px(9.0)
        .py(4.0)
        .gap(5.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.err_soft)
        .border(1.0, t.err.alpha(0.42))
        .hover_fill(t.err.alpha(0.22))
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(on_press)
        .child(icons::svg(icon, icon_size, t.err))
        .child(text(label).font(k.ty.small_medium).color(t.err))
}

fn format_tokens(tokens: u64) -> String {
    if tokens >= 1_000_000 {
        format!("{:.2}M", tokens as f64 / 1_000_000.0)
    } else if tokens >= 1_000 {
        format!("{:.1}k", tokens as f64 / 1_000.0)
    } else {
        tokens.to_string()
    }
}
