use std::cell::Cell;
use std::rc::Rc;

use pp_protocol::types::{DefaultModelSpec, GuardDisplayState, ModelSummary};
use pp_state::{AppAction, format_token_count};
use rune::{Color, Cursor, El, ScrollSpec, col, el, row, text};
use rune_kit::{Kit, ScrollBar, TextInput};
use serde_json::{Value, json};

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;

use super::widgets::{
    badge_pill, badge_pill_icon, choice_pill, compact_btn, compact_icon_btn, danger_icon_btn,
    format_tokens, modal_header, modal_shell, primary_btn, secondary_icon_btn, section_card,
    segment_item, segmented_container, toggle_row,
};
use super::auto_compact::render_active_model_auto_compact_box;

const DEFAULT_THINKING_LEVELS: &[&str] = &["off", "minimal", "low", "medium", "high", "xhigh"];

thread_local! {
    /// Whether the Server Settings "Default model" picker ("for default" mode) is open.
    static DEFAULT_MODEL_PICKER_OPEN: Cell<bool> = const { Cell::new(false) };
    static DEFAULT_MODEL_PICKER_GEN: Rc<Cell<u64>> = Rc::new(Cell::new(0));
}

fn is_default_model_picker_open() -> bool {
    DEFAULT_MODEL_PICKER_GEN.with(rune::memo::track_generation);
    DEFAULT_MODEL_PICKER_OPEN.get()
}

fn set_default_model_picker_open(open: bool) {
    if DEFAULT_MODEL_PICKER_OPEN.replace(open) != open {
        DEFAULT_MODEL_PICKER_GEN.with(|g| g.set(g.get().wrapping_add(1)));
    }
}

fn close_default_model_picker(st: &mut DesktopState) {
    set_default_model_picker_open(false);
    st.model_filter_edit.clear();
}

/// Formats `server.defaultModel` to match `web/sheets/model.js:33-49` and `web/sheets/menu.js:864-865`.
fn default_model_label(chosen: Option<&DefaultModelSpec>, models: &[ModelSummary]) -> String {
    let Some(spec) = chosen else {
        return "project, last picked, then Pi global".to_string();
    };
    if let Some(model) = models
        .iter()
        .find(|each| each.provider == spec.provider && each.id == spec.model_id)
    {
        let mut label = if model.name.trim().is_empty() {
            model.id.clone()
        } else {
            model.name.clone()
        };
        if model.reasoning {
            let tl = spec
                .thinking_level
                .as_deref()
                .filter(|v| !v.is_empty())
                .unwrap_or("off");
            label.push_str(&format!(" · {tl}"));
        }
        if model.sign_in == Some(true) {
            label.push_str(" (needs sign-in)");
        }
        label
    } else {
        format!("{} (not signed in)", spec.model_id)
    }
}

fn pick_thinking_level_for_model(model: &ModelSummary, preferred: Option<&str>) -> String {
    if !model.reasoning {
        return "off".to_string();
    }
    let wanted = preferred.filter(|v| !v.is_empty()).unwrap_or("off");
    if model.levels.is_empty() {
        return wanted.to_string();
    }
    if let Some(exact) = model
        .levels
        .iter()
        .find(|lvl| lvl.eq_ignore_ascii_case(wanted))
    {
        return exact.clone();
    }
    if let Some(off) = model
        .levels
        .iter()
        .find(|lvl| lvl.eq_ignore_ascii_case("off"))
    {
        return off.clone();
    }
    model
        .levels
        .first()
        .cloned()
        .unwrap_or_else(|| "off".to_string())
}

pub(crate) fn apply_default_model(
    st: &mut DesktopState,
    provider: String,
    model_id: String,
    thinking_level: String,
) {
    st.app.server_meta.default_model = Some(DefaultModelSpec {
        provider: provider.clone(),
        model_id: model_id.clone(),
        thinking_level: Some(thinking_level.clone()),
    });
    st.dispatch(AppAction::UpdateServerSetting {
        key: "defaultModel".to_string(),
        value: json!({
            "provider": provider,
            "modelId": model_id,
            "thinkingLevel": thinking_level,
        }),
    });
}

fn clear_default_model(st: &mut DesktopState) {
    st.app.server_meta.default_model = None;
    st.dispatch(AppAction::UpdateServerSetting {
        key: "defaultModel".to_string(),
        value: Value::Null,
    });
}

// ---------------------------------------------------------------------------
// 2. Full Server Settings Modal
// ---------------------------------------------------------------------------

pub fn render_settings_modal(s: &DesktopState, k: &Kit) -> El {
    let t = k.ext::<PocketTokens>();
    let default_picker_open = is_default_model_picker_open();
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

    let guard_badge = match s.app.guard.display_state() {
        GuardDisplayState::Active => badge_pill_icon(
            &icons::SHIELD,
            12.5,
            "Lancet Guard on",
            t.ok,
            t.ok_soft,
            k,
            &t,
        ),
        GuardDisplayState::WarmingUp => badge_pill_icon(
            &icons::SHIELD,
            12.5,
            "Lancet Guard warming up",
            t.warn,
            t.warn_soft,
            k,
            &t,
        ),
        GuardDisplayState::Off => badge_pill_icon(
            &icons::SHIELD,
            12.5,
            "Lancet Guard off",
            t.muted,
            t.well,
            k,
            &t,
        ),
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
    let has_default_model = s.app.server_meta.default_model.is_some();
    let default_model_desc =
        default_model_label(s.app.server_meta.default_model.as_ref(), &s.app.models);

    let mut dm_actions = row().gap(8.0).items_center().child(secondary_icon_btn(
        "settings-default-model-picker",
        &icons::CPU,
        13.0,
        "Choose…",
        k,
        &t,
        |st: &mut DesktopState| {
            st.model_filter_edit.clear();
            set_default_model_picker_open(true);
        },
    ));
    if has_default_model {
        dm_actions = dm_actions.child(danger_icon_btn(
            "settings-default-model-clear",
            &icons::TRASH,
            13.0,
            "Clear default",
            k,
            &t,
            clear_default_model,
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
                .child(
                    text(default_model_desc)
                        .font(if has_default_model {
                            k.ty.ui_medium
                        } else {
                            k.ty.small
                        })
                        .color(if has_default_model { t.text } else { t.muted })
                        .truncate(),
                ),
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
    let settings_modal = modal_shell("settings-studio", 680.0, 640.0, &t, card);
    let mut stack = el()
        .key("settings-studio-stack")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .child(settings_modal);
    if default_picker_open {
        stack = stack.child(render_default_model_picker(s, k, &t));
    }
    stack
}

fn matches_model_query(model: &ModelSummary, query: &str) -> bool {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return true;
    }
    let haystack = format!("{}/{} {}", model.provider, model.id, model.name).to_ascii_lowercase();
    trimmed
        .to_ascii_lowercase()
        .split_whitespace()
        .all(|word| haystack.contains(word))
}

fn render_default_model_picker(s: &DesktopState, k: &Kit, t: &PocketTokens) -> El {
    let chosen = s.app.server_meta.default_model.as_ref();
    let chosen_model = chosen.and_then(|spec| {
        s.app
            .models
            .iter()
            .find(|m| m.provider == spec.provider && m.id == spec.model_id)
    });
    let fallback_thinking = chosen
        .and_then(|spec| spec.thinking_level.as_deref())
        .or_else(|| {
            s.app
                .active_room()
                .map(|r| r.agent.thinking_level.as_str())
                .filter(|v| !v.is_empty())
        })
        .unwrap_or("off")
        .to_string();

    let header = row()
        .w_full()
        .px(16.0)
        .py(12.0)
        .gap(10.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(
            el().size(28.0, 28.0)
                .center()
                .radius(8.0)
                .fill(t.brand_soft)
                .border(1.0, t.brand.alpha(0.28))
                .child(icons::svg(&icons::CPU, 14.0, t.brand)),
        )
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(
                    text("Default model")
                        .font(k.ty.body_medium)
                        .color(t.text)
                        .truncate(),
                )
                .child(
                    text("For new sessions")
                        .font(k.ty.small)
                        .color(t.muted)
                        .truncate(),
                ),
        )
        .child(compact_icon_btn(
            "settings-default-model-refresh",
            &icons::RELOAD,
            13.0,
            "Refresh models",
            k,
            t,
            |st: &mut DesktopState| {
                st.dispatch(AppAction::RefreshModels);
            },
        ))
        .child(
            row()
                .key("settings-default-model-close")
                .size(28.0, 28.0)
                .center()
                .radius(7.0)
                .hover_fill(k.c.hover)
                .cursor(Cursor::Pointer)
                .hit()
                .on_press(close_default_model_picker)
                .child(icons::svg(&icons::CLOSE, 14.5, t.muted)),
        );

    let filter_input = TextInput::new(&s.model_filter_edit)
        .placeholder("Filter models or providers…")
        .width(None)
        .autofocus()
        .on_edit(|st: &mut DesktopState| &mut st.model_filter_edit)
        .build(k);

    let mut controls = col()
        .w_full()
        .min_w(0.0)
        .px(16.0)
        .py(10.0)
        .gap(10.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(filter_input);

    if let (Some(spec), Some(model)) = (chosen, chosen_model)
        && model.reasoning
    {
        let current_level = spec
            .thinking_level
            .as_deref()
            .filter(|v| !v.is_empty())
            .unwrap_or("off");
        let levels: Vec<String> = if model.levels.is_empty() {
            DEFAULT_THINKING_LEVELS
                .iter()
                .map(|s| (*s).to_string())
                .collect()
        } else {
            model.levels.clone()
        };

        let mut thinking_row = row().w_full().gap(5.0).flex_wrap().items_center().child(
            text("Thinking")
                .font(k.ty.small_medium)
                .color(t.muted)
                .pr(4.0),
        );
        for lvl in levels {
            let active = current_level.eq_ignore_ascii_case(&lvl);
            let prov_cl = spec.provider.clone();
            let id_cl = spec.model_id.clone();
            let lvl_cl = lvl.clone();
            thinking_row = thinking_row.child(choice_pill(
                format!("settings-dm-think-{lvl}"),
                &lvl,
                active,
                k,
                t,
                move |st: &mut DesktopState| {
                    apply_default_model(st, prov_cl.clone(), id_cl.clone(), lvl_cl.clone());
                },
            ));
        }
        controls = controls.child(thinking_row);
    }

    let query = s.model_filter_edit.text.trim();
    let mut providers: Vec<String> = Vec::new();
    let mut favorite_matches: Vec<&ModelSummary> = Vec::new();
    let mut filtered_models: Vec<&ModelSummary> = Vec::new();
    for m in &s.app.models {
        if matches_model_query(m, query) {
            let fav_key = format!("{}/{}", m.provider, m.id);
            if s.app.favorite_models.contains(&fav_key) {
                favorite_matches.push(m);
            }
            if !providers.iter().any(|p| p == &m.provider) {
                providers.push(m.provider.clone());
            }
            filtered_models.push(m);
        }
    }

    let mut list_inner = col().w_full().min_w(0.0).padding(12.0).gap(12.0);
    if filtered_models.is_empty() {
        let empty_msg = if s.app.models.is_empty() {
            "No models are available. Add a provider first.".to_string()
        } else {
            format!("No model matches “{query}”.")
        };
        list_inner = list_inner.child(
            col().w_full().min_w(0.0).py(24.0).center().child(
                text(empty_msg)
                    .font(k.ty.small)
                    .color(t.muted)
                    .flow(),
            ),
        );
    } else {
        if !favorite_matches.is_empty() {
            let mut fav_group = col().w_full().min_w(0.0).gap(4.0).child(
                row()
                    .w_full()
                    .min_w(0.0)
                    .items_center()
                    .gap(5.0)
                    .px(6.0)
                    .child(icons::svg(&icons::STAR, 12.0, t.warn))
                    .child(
                        text(format!("FAVORITES ({})", favorite_matches.len()))
                            .font(k.ty.small_medium)
                            .color(t.warn)
                            .truncate(),
                    ),
            );
            for m in &favorite_matches {
                let is_current =
                    chosen.is_some_and(|c| c.provider == m.provider && c.model_id == m.id);
                fav_group = fav_group.child(render_default_model_row(
                    "fav",
                    m,
                    is_current,
                    &fallback_thinking,
                    k,
                    t,
                ));
            }
            list_inner = list_inner.child(fav_group);
        }

        for provider in providers {
            let mut group = col().w_full().min_w(0.0).gap(4.0).child(
                text(provider.to_uppercase())
                    .font(k.ty.small_medium)
                    .color(t.faint)
                    .px(6.0)
                    .truncate(),
            );
            for m in filtered_models.iter().filter(|m| m.provider == provider) {
                let is_current =
                    chosen.is_some_and(|c| c.provider == m.provider && c.model_id == m.id);
                group = group.child(render_default_model_row(
                    "all",
                    m,
                    is_current,
                    &fallback_thinking,
                    k,
                    t,
                ));
            }
            list_inner = list_inner.child(group);
        }
    }

    let footer_note = if chosen.is_some() {
        "Overrides project defaults for new sessions. Existing sessions are unchanged."
    } else {
        "No default set: falls back to project default, last picked, then Pi's global default."
    };
    let mut footer_actions = row().gap(8.0).items_center();
    if chosen.is_some() {
        footer_actions = footer_actions.child(danger_icon_btn(
            "settings-default-model-modal-clear",
            &icons::TRASH,
            13.0,
            "Clear default",
            k,
            t,
            clear_default_model,
        ));
    }
    footer_actions = footer_actions.child(primary_btn(
        "settings-default-model-done",
        "Done",
        k,
        t,
        close_default_model_picker,
    ));

    let footer = row()
        .w_full()
        .min_w(0.0)
        .px(16.0)
        .py(10.0)
        .gap(10.0)
        .items_center()
        .justify_between()
        .flex_wrap()
        .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .child(text(footer_note).font(k.ty.small).color(t.muted).flow()),
        )
        .child(footer_actions);

    let scroll_body = col()
        .key("settings-default-model-scroll")
        .w_full()
        .min_w(0.0)
        .h(360.0)
        .shrink()
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(list_inner)
        .scroll_bar(k);

    let card = col()
        .w_full()
        .min_w(0.0)
        .min_h(0.0)
        .child(header)
        .child(controls)
        .child(scroll_body)
        .child(footer);

    let panel = card
        .key("settings-default-model-modal-panel")
        .role("dialog")
        .w_full()
        .max_h(620.0)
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
        .modal(true, close_default_model_picker);

    let frame = col()
        .key("settings-default-model-modal-frame")
        .w(600.0)
        .max_w_frac(0.92)
        .max_h_frac(0.90)
        .min_h(0.0)
        .shrink()
        .child(panel);

    col()
        .key("settings-default-model-modal-backdrop")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .padding(24.0)
        .center()
        .fill(t.desk.alpha(0.62))
        .child(frame)
}

fn render_default_model_row(
    group_prefix: &str,
    m: &ModelSummary,
    is_current: bool,
    preferred_thinking: &str,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let prov_cl = m.provider.clone();
    let id_cl = m.id.clone();
    let thinking_cl = pick_thinking_level_for_model(m, Some(preferred_thinking));

    let mut badges = row().gap(5.0).items_center();
    if m.context_window > 0 {
        badges = badges.child(badge_pill(
            &format_tokens(m.context_window),
            t.muted,
            t.card,
            k,
            t,
        ));
    }
    if m.reasoning {
        badges = badges.child(badge_pill("Reasoning", t.spark, t.card, k, t));
    }
    if m.images {
        badges = badges.child(badge_pill("Images", t.link, t.card, k, t));
    }
    if is_current {
        badges = badges.child(icons::svg(&icons::CHECK, 14.0, t.brand));
    }

    let display_name = if m.name.trim().is_empty() {
        m.id.as_str()
    } else {
        m.name.as_str()
    };

    row()
        .key(format!(
            "settings-dm-row-{group_prefix}-{}-{}",
            m.provider, m.id
        ))
        .w_full()
        .min_w(0.0)
        .px(10.0)
        .py(7.0)
        .gap(10.0)
        .items_center()
        .radius(t.r_row)
        .fill(if is_current {
            t.brand_soft
        } else {
            Color::TRANSPARENT
        })
        .border(
            1.0,
            if is_current {
                t.brand.alpha(0.42)
            } else {
                Color::TRANSPARENT
            },
        )
        .hover_fill(if is_current { t.brand_soft } else { k.c.hover })
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(move |st: &mut DesktopState| {
            apply_default_model(st, prov_cl.clone(), id_cl.clone(), thinking_cl.clone());
        })
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(1.0)
                .child(
                    text(display_name)
                        .font(k.ty.ui_medium)
                        .color(if is_current { t.brand } else { t.text })
                        .truncate(),
                )
                .child(text(&m.id).font(k.ty.mono).color(t.faint).truncate()),
        )
        .child(badges)
}

#[cfg(test)]
mod b112d_tests {
    use pp_protocol::types::{DefaultModelSpec, GuardStatus, ModelSummary};
    use pp_state::{ActiveModal, AppAction};
    use rune::{Env, Runtime};
    use serde_json::{Value, json};
    use tokio::sync::mpsc;

    use crate::app_state::DesktopState;
    use crate::text_flow::check::{assert_no_horizontal_overflow, rect_of};
    use crate::worker::BackendCommand;

    const VIEW: (f32, f32) = (1280.0, 800.0);

    fn settings_state() -> (DesktopState, mpsc::UnboundedReceiver<BackendCommand>) {
        super::set_default_model_picker_open(false);
        let (tx, rx) = mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, false);
        st.app.active_modal = Some(ActiveModal::Settings);
        st.app.server_meta.default_model = None;
        st.app.models = vec![
            ModelSummary {
                provider: "anthropic".into(),
                id: "claude-opus".into(),
                name: "Claude Opus".into(),
                context_window: 200_000,
                reasoning: true,
                images: true,
                levels: vec![
                    "off".into(),
                    "low".into(),
                    "medium".into(),
                    "high".into(),
                ],
                scoped: Some(true),
                sign_in: None,
            },
            ModelSummary {
                provider: "openai".into(),
                id: "gpt-4o".into(),
                name: "GPT-4o".into(),
                context_window: 128_000,
                reasoning: false,
                images: true,
                levels: Vec::new(),
                scoped: Some(true),
                sign_in: None,
            },
        ];
        (st, rx)
    }

    fn run(st: DesktopState) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(st, crate::ui::render_root, VIEW, Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }
        rt
    }

    fn settle(rt: &mut Runtime<DesktopState>, from: f64) {
        for step in 1..=4 {
            rt.frame(from + step as f64 * 0.25);
        }
    }

    fn shows_text(rt: &Runtime<DesktopState>, needle: &str) -> bool {
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.text.as_deref() == Some(needle))
    }

    fn has_text_ci(rt: &Runtime<DesktopState>, needle: &str) -> bool {
        let lower = needle.to_ascii_lowercase();
        rt.elements().iter().any(|e| {
            !e.exiting
                && e.text
                    .as_deref()
                    .is_some_and(|t| t.to_ascii_lowercase().contains(&lower))
        })
    }

    fn has_key(rt: &Runtime<DesktopState>, key: &str) -> bool {
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.key.as_deref() == Some(key))
    }

    fn drain_cmds(rx: &mut mpsc::UnboundedReceiver<BackendCommand>) -> Vec<BackendCommand> {
        let mut out = Vec::new();
        while let Ok(cmd) = rx.try_recv() {
            out.push(cmd);
        }
        out
    }

    fn scroll_into_view(rt: &mut Runtime<DesktopState>, scroll_key: &str, target_key: &str) {
        let mut t = 2.0;
        for _ in 0..16 {
            let body = rect_of(rt, scroll_key);
            let target = rect_of(rt, target_key);
            if target[1] >= body[1] && target[1] + target[3] <= body[1] + body[3] {
                return;
            }
            let (cx, cy) = (body[0] + body[2] * 0.5, body[1] + body[3] * 0.5);
            rt.wheel(cx, cy, -160.0);
            t += 0.1;
            rt.frame(t);
        }
        settle(rt, t);
    }

    #[test]
    fn b112d_l023_guard_badge_states_match_web_and_status_line() {
        // {available: true, enabled: false} -> "Lancet Guard off"
        let (mut st, _rx) = settings_state();
        st.app.guard = GuardStatus {
            available: true,
            enabled: false,
            ready: false,
            ..GuardStatus::default()
        };
        let rt = run(st);
        assert!(
            shows_text(&rt, "Lancet Guard off"),
            "L-023: available && !enabled must show 'Lancet Guard off'"
        );
        assert!(
            !has_text_ci(&rt, "unknown"),
            "L-023: must never show 'unknown' guard text"
        );
        assert_no_horizontal_overflow(&rt, "settings-studio-panel", "Settings guard off");

        // {available: false, enabled: false} -> "Lancet Guard off" (SE-04: matches status line `guard off`)
        let (mut st, _rx) = settings_state();
        st.app.guard = GuardStatus {
            available: false,
            enabled: false,
            ready: false,
            ..GuardStatus::default()
        };
        let rt = run(st);
        assert!(
            !has_text_ci(&rt, "unknown"),
            "L-023: !available && !enabled must show no 'unknown' text"
        );
        assert!(
            shows_text(&rt, "Lancet Guard off"),
            "SE-04: !available && !enabled must show 'Lancet Guard off' to match status line"
        );

        // {available: true, enabled: true, ready: false} -> "Lancet Guard on"
        let (mut st, _rx) = settings_state();
        st.app.guard = GuardStatus {
            available: true,
            enabled: true,
            ready: false,
            ..GuardStatus::default()
        };
        let rt = run(st);
        assert!(
            shows_text(&rt, "Lancet Guard on"),
            "L-023: enabled && available must show 'Lancet Guard on'"
        );

        // {available: false, enabled: true, ready: false} -> "Lancet Guard warming up"
        let (mut st, _rx) = settings_state();
        st.app.guard = GuardStatus {
            available: false,
            enabled: true,
            ready: false,
            ..GuardStatus::default()
        };
        let rt = run(st);
        assert!(
            shows_text(&rt, "Lancet Guard warming up"),
            "L-023: enabled && !available && !ready must show 'Lancet Guard warming up'"
        );
    }

    #[test]
    fn b112d_p161_default_model_choose_sets_thinking_and_clears() {
        let (st, mut rx) = settings_state();
        let mut rt = run(st);

        assert!(
            shows_text(&rt, "project, last picked, then Pi global"),
            "P-161: fallback label must match web when no default model is set"
        );
        assert!(
            shows_text(&rt, "Choose…"),
            "P-161: Default model row must have a 'Choose…' button"
        );
        assert!(
            !has_key(&rt, "settings-default-model-clear"),
            "Clear button should be hidden when no default model is set"
        );

        // Scroll Default Model section into view and open the picker in "for default" mode
        scroll_into_view(&mut rt, "settings-modal-scroll", "settings-default-model-picker");
        rt.click("settings-default-model-picker");
        settle(&mut rt, 4.0);
        assert!(
            has_key(&rt, "settings-default-model-modal-panel"),
            "P-161: Choose… must open the default-model picker"
        );
        assert_no_horizontal_overflow(
            &rt,
            "settings-default-model-modal-panel",
            "Default model picker open",
        );

        // Pick Claude Opus -> dispatches UpdateServerSetting { key: "defaultModel", ... }
        rt.click("settings-dm-row-all-anthropic-claude-opus");
        settle(&mut rt, 6.0);
        let cmds = drain_cmds(&mut rx);
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::App(AppAction::UpdateServerSetting { key, value })
                    if key == "defaultModel"
                        && value == &json!({
                            "provider": "anthropic",
                            "modelId": "claude-opus",
                            "thinkingLevel": "off"
                        })
            )),
            "P-161: picking a model must send UpdateServerSetting defaultModel, got {cmds:?}"
        );
        assert_eq!(
            rt.state
                .app
                .server_meta
                .default_model
                .as_ref()
                .map(|m| (m.provider.as_str(), m.model_id.as_str())),
            Some(("anthropic", "claude-opus"))
        );

        // Picker stays open for thinking level; pick "high"
        assert!(
            has_key(&rt, "settings-dm-think-high"),
            "P-161: picker stays open and shows model thinking levels"
        );
        rt.click("settings-dm-think-high");
        settle(&mut rt, 8.0);
        let cmds = drain_cmds(&mut rx);
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::App(AppAction::UpdateServerSetting { key, value })
                    if key == "defaultModel"
                        && value == &json!({
                            "provider": "anthropic",
                            "modelId": "claude-opus",
                            "thinkingLevel": "high"
                        })
            )),
            "P-161: picking a thinking level must update defaultModel, got {cmds:?}"
        );

        // Close picker back to Server Settings (scroll position stays at Default Model)
        rt.click("settings-default-model-done");
        settle(&mut rt, 10.0);
        assert!(has_key(&rt, "settings-studio-panel"));
        assert!(!has_key(&rt, "settings-default-model-modal-panel"));
        assert!(
            shows_text(&rt, "Claude Opus · high"),
            "P-161: Server Settings row must display the chosen default model and thinking level"
        );
        assert!(has_key(&rt, "settings-default-model-clear"));

        // Clear default still sends Value::Null
        rt.click("settings-default-model-clear");
        settle(&mut rt, 12.0);
        let cmds = drain_cmds(&mut rx);
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::App(AppAction::UpdateServerSetting { key, value })
                    if key == "defaultModel" && value == &Value::Null
            )),
            "P-161: Clear must send UpdateServerSetting defaultModel=null, got {cmds:?}"
        );
        assert!(rt.state.app.server_meta.default_model.is_none());
        assert_eq!(
            rt.state.app.server_meta.default_model.as_ref().map(|d: &DefaultModelSpec| &d.model_id),
            None
        );
    }

    #[test]
    fn b112d_p161_default_model_picker_handles_long_names_without_overflow() {
        let (mut st, _rx) = settings_state();
        st.app.models.push(ModelSummary {
            provider: "custom-very-long-enterprise-provider-name-without-spaces".into(),
            id: "extremely-long-model-identifier-with-many-segments-for-overflow-check-v99".into(),
            name: "Extremely Long Enterprise Model Name That Must Truncate Cleanly Inside Its Box"
                .into(),
            context_window: 1_000_000,
            reasoning: true,
            images: true,
            levels: vec!["off".into(), "high".into()],
            scoped: Some(true),
            sign_in: Some(true),
        });
        let mut rt = run(st);
        scroll_into_view(&mut rt, "settings-modal-scroll", "settings-default-model-picker");
        rt.click("settings-default-model-picker");
        settle(&mut rt, 4.0);
        assert_no_horizontal_overflow(
            &rt,
            "settings-default-model-modal-panel",
            "Default model picker with long model names",
        );
        rt.click("settings-default-model-done");
        settle(&mut rt, 6.0);
    }

    #[test]
    fn t56_se04_guard_off_not_available_shows_pill_matching_status_line() {
        // PI_POCKET_GUARD=off: enabled == false, available == false, ready == false.
        let (mut st, _rx) = settings_state();
        st.app.guard = GuardStatus {
            available: false,
            enabled: false,
            ready: false,
            ..GuardStatus::default()
        };
        let rt = run(st);
        assert!(
            shows_text(&rt, "guard off"),
            "SE-04: status line must show 'guard off' when guard is disabled and unavailable"
        );
        assert!(
            shows_text(&rt, "Lancet Guard off"),
            "SE-04: Server Settings must show 'Lancet Guard off' pill whenever status line says 'guard off'"
        );
        assert!(
            !has_text_ci(&rt, "unknown"),
            "SE-04: must never show 'unknown' guard text"
        );
        assert_no_horizontal_overflow(
            &rt,
            "settings-studio-panel",
            "SE-04 Settings guard off (not available)",
        );
    }
}

