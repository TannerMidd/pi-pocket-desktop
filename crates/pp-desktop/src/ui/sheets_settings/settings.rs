use pp_state::{AppAction, format_token_count};
use rune::{Cursor, El, ScrollSpec, col, row, text};
use rune_kit::{Kit, ScrollBar};
use serde_json::{Value, json};

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;

use super::widgets::{modal_shell, modal_header, section_card, segmented_container, segment_item, choice_pill, toggle_row, badge_pill, badge_pill_icon, secondary_icon_btn, danger_icon_btn, compact_btn};
use super::auto_compact::render_active_model_auto_compact_box;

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

