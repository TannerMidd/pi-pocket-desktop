use pp_protocol::types::ExtensionSettingsSchema;
use rune::{Cursor, El, ScrollSpec, Tx, col, el, row, text};
use rune_kit::{Kit, TextInput, headless};

use crate::app_state::{
    AGY_CUSTOM, AGY_SETTINGS_SLUG, AgyInvalidField, DesktopState, agy_has_baked_effort,
    agy_model_groups,
};
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketScrollBar, PocketTokens};
use crate::ui::motion;
use crate::ui::sheets_settings::widgets::{kit_focus_ring, sheet_button, sheet_toggle};

const AGY_EFFORTS: &[(&str, &str)] = &[
    ("default", "Antigravity's default"),
    ("low", "low"),
    ("medium", "medium"),
    ("high", "high"),
    ("xhigh", "xhigh"),
    ("max", "max"),
];

const AGY_MODES: &[(&str, &str, &str)] = &[
    ("plan", "Plan", "Read and plan without changing files."),
    (
        "accept-edits",
        "Accept edits",
        "Change files without asking.",
    ),
    ("auto", "Auto", "Antigravity decides what to allow."),
    (
        "skip-permissions",
        "Skip permissions (dangerous)",
        "Skip all permission prompts.",
    ),
];

fn agy_chip_button(
    key: &str,
    label: &str,
    primary: bool,
    disabled: bool,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let mut body = row()
        .key(key.to_string())
        .px(16.0)
        .py(8.0)
        .min_w(38.0)
        .min_h(38.0)
        .items_center()
        .radius(t.r_control)
        .fill(if disabled {
            t.well
        } else if primary {
            t.brand_fill
        } else {
            t.card
        })
        .border(
            1.0,
            if disabled {
                t.hair
            } else if primary {
                t.brand_fill
            } else {
                t.hair_strong
            },
        )
        .child(text(label).font(k.ty.ui_medium).color(if disabled {
            t.faint
        } else if primary {
            t.brand_fill_ink
        } else {
            t.text
        }));
    if !disabled {
        body = body
            .motion(motion::control())
            .hover_fill(if primary {
                t.brand_fill_hover
            } else {
                k.c.hover
            })
            .press_fill(if primary {
                t.brand_fill_pressed
            } else {
                k.c.pressed
            });
    }
    sheet_button(body, label, disabled, k, on_press)
}

fn agy_pill(
    key: String,
    label: &str,
    active: bool,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let body = row()
        .key(key)
        .min_w(34.0)
        .min_h(34.0)
        .px(13.0)
        .py(6.0)
        .items_center()
        .radius(t.r_pill)
        .fill(if active { t.brand_soft } else { t.well })
        .border(
            1.0,
            if active {
                t.brand.alpha(0.5)
            } else {
                t.hair
            },
        )
        .hover_fill(if active { t.brand_soft } else { k.c.hover })
        .fluid()
        .child(
            text(label)
                .font(k.ty.small_medium)
                .color(if active { t.brand } else { t.text })
                .truncate(),
        );
    sheet_toggle(body, label, None, active, k, on_press)
}

fn agy_switch(
    key: String,
    label: &str,
    description: Option<&str>,
    on: bool,
    k: &Kit,
    t: &PocketTokens,
    on_toggle: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let track = row()
        .w(34.0)
        .h(18.0)
        .px(2.0)
        .items_center()
        .justify_start()
        .radius(t.r_round)
        .fill(if on { t.brand_fill } else { t.card })
        .border(1.0, if on { t.brand_fill } else { t.hair_strong })
        .a11y_hidden()
        .child(if on { el().grow(1.0) } else { el() })
        .child(
            el().size(12.0, 12.0)
                .radius(t.r_round)
                .fill(if on { t.brand_fill_ink } else { t.muted }),
        );
    let visual = row()
        .key(key)
        .min_w(36.0)
        .min_h(36.0)
        .px(12.0)
        .py(6.0)
        .gap(8.0)
        .items_center()
        .radius(t.r_control)
        .fill(if on { t.brand_soft } else { t.well })
        .border(
            1.0,
            if on {
                t.brand.alpha(0.5)
            } else {
                t.hair_strong
            },
        )
        .hover_fill(if on { t.brand_soft } else { k.c.hover })
        .cursor(Cursor::Pointer)
        .hit()
        .child(track)
        .child(
            text(if on { "On" } else { "Off" })
                .font(k.ty.small_medium)
                .color(if on { t.brand } else { t.muted })
                .a11y_hidden(),
        );
    let mut sw = headless::Switch::new(on, kit_focus_ring(visual, k))
        .label(label)
        .press_on_return(true)
        .on_toggle(on_toggle);
    if let Some(desc) = description {
        sw = sw.description(desc);
    }
    sw.build()
}

fn section_title(title: &str, k: &Kit, t: &PocketTokens) -> El {
    text(title)
        .font(k.ty.ui_medium)
        .color(t.text)
}

fn field_label(label: &str, hint: Option<&str>, k: &Kit, t: &PocketTokens) -> El {
    let mut out = col()
        .w_full()
        .gap(2.0)
        .child(
            text(label)
                .font(k.ty.small_medium)
                .color(t.text)
                .wrap(),
        );
    if let Some(hint) = hint {
        out = out.child(
            text(hint)
                .font(k.ty.small)
                .color(t.muted)
                .wrap(),
        );
    }
    out
}

fn field_error(field: AgyInvalidField, s: &DesktopState, k: &Kit, t: &PocketTokens) -> Option<El> {
    let (invalid_field, message) = s.agy_defaults.invalid.as_ref()?;
    if *invalid_field != field {
        return None;
    }
    Some(
        text(message.clone())
            .key(format!("agy-invalid-{field:?}"))
            .role("alert")
            .font(k.ty.small)
            .color(t.err)
            .wrap(),
    )
}

fn error_box(content: impl Into<String>, k: &Kit, t: &PocketTokens) -> El {
    col()
        .w_full()
        .min_w(0.0)
        .px(10.0)
        .py(8.0)
        .radius(t.r_control)
        .fill(t.warn_soft)
        .border(1.0, t.warn.alpha(0.45))
        .child(
            text(content.into())
                .font(k.ty.small)
                .color(t.text)
                .wrap(),
        )
}

pub fn render_agy_defaults_sheet(s: &DesktopState, k: &Kit) -> El {
    let t = k.ext::<PocketTokens>();
    let st = &s.agy_defaults;

    if !st.loaded {
        return col()
            .key("agy-defaults-loading")
            .w_full()
            .py(38.0)
            .center()
            .child(
                text("Loading Antigravity defaults…")
                    .font(k.ty.small)
                    .color(t.muted),
            );
    }
    let fallback_schema;
    let schema = match s
        .app
        .extension_settings
        .get(AGY_SETTINGS_SLUG)
        .or_else(|| s.app.extension_settings.get("pocket-antigravity"))
    {
        Some(schema) => schema,
        None => {
            fallback_schema = ExtensionSettingsSchema::default();
            &fallback_schema
        }
    };

    let dirty = st.is_dirty(schema);
    let model = st.effective_model();
    let baked = agy_has_baked_effort(&model, &st.models);
    let groups = agy_model_groups(&st.models);
    let active_group = st.active_group();
    let selected_agent = st.selected_agent();
    let saving = st.saving;

    let mut body = col().w_full().min_w(0.0).gap(18.0);

    body = body.child(
        text("New runs in all local chats use these settings and your agy CLI sign-in. Antigravity is an agent, not a model in Providers.")
            .font(k.ty.ui)
            .color(t.muted)
            .wrap(),
    );

    if !st.background_enabled {
        body = body.child(error_box(
            "Turn on Background tasks in Extensions to start new Antigravity runs.",
            k,
            &t,
        ));
    }

    // ── Model and agent ────────────────────────────────────────────────
    let refresh_label = if st.loading { "Refreshing…" } else { "Refresh" };
    // The button's accessible name stays "Refresh models and agents" like the web sheet.
    let refresh_btn = sheet_button(
        row()
            .key("agy-refresh")
            .px(14.0)
            .py(7.0)
            .min_w(36.0)
            .min_h(36.0)
            .items_center()
            .radius(t.r_control)
            .fill(if st.loading || saving { t.well } else { t.card })
            .border(1.0, t.hair_strong)
            .motion(motion::control())
            .hover_fill(k.c.hover)
            .press_fill(k.c.pressed)
            .child(
                text(refresh_label)
                    .font(k.ty.ui_medium)
                    .color(if st.loading || saving {
                        t.faint
                    } else {
                        t.text
                    }),
            ),
        "Refresh models and agents",
        st.loading || saving,
        k,
        |st| st.reload_agy_catalogs(true),
    );
    let mut model_section = col()
        .key("agy-defaults-model-section")
        .w_full()
        .min_w(0.0)
        .gap(14.0)
        .padding(20.0)
        .radius(t.r_card)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .child(
            row()
                .w_full()
                .items_center()
                .justify_between()
                .child(section_title("Model and agent", k, &t))
                .child(refresh_btn),
        );

    // Model family pills
    let mut family_row = row()
        .w_full()
        .min_w(0.0)
        .gap(6.0)
        .items_center()
        .flex_wrap();
    let default_active = st.model_family.is_empty();
    family_row = family_row.child(agy_pill(
        "agy-model-family-default".into(),
        "Antigravity's default",
        default_active,
        k,
        &t,
        |st| {
            if !st.agy_defaults.saving {
                st.select_agy_model_family("");
            }
        },
    ));
    for (idx, group) in groups.iter().enumerate() {
        let active = st.model_family == group.family;
        let family = group.family.clone();
        let family_label = family.clone();
        family_row = family_row.child(agy_pill(
            format!("agy-model-family-{idx}"),
            &family_label,
            active,
            k,
            &t,
            move |st| {
                if !st.agy_defaults.saving {
                    st.select_agy_model_family(&family);
                }
            },
        ));
    }
    family_row = family_row.child(agy_pill(
        "agy-model-family-custom".into(),
        "Custom model slug…",
        st.model_family == AGY_CUSTOM,
        k,
        &t,
        |st| {
            if !st.agy_defaults.saving {
                st.select_agy_model_family(AGY_CUSTOM);
            }
        },
    ));
    model_section = model_section
        .child(field_label("Model", None, k, &t))
        .child(family_row);

    if !st.model_family.is_empty()
        && st.model_family != AGY_CUSTOM
        && let Some(group) = &active_group
    {
        if group.family.chars().count() > 32 {
            model_section = model_section.child(
                text(&group.family)
                    .font(k.ty.small)
                    .color(t.muted)
                    .wrap(),
            );
        }
        if group.models.len() > 1 {
            let variant_label = if group.orchestrator {
                "Planner variant"
            } else {
                "Thinking level"
            };
            let mut variant_row = row()
                .w_full()
                .min_w(0.0)
                .gap(6.0)
                .items_center()
                .flex_wrap();
            for (idx, item) in group.models.iter().enumerate() {
                let label = if !item.variant.is_empty() {
                    item.variant.as_str()
                } else if !item.label.is_empty() {
                    item.label.as_str()
                } else {
                    item.id.as_str()
                };
                let active = st.model_variant == item.id;
                let id = item.id.clone();
                variant_row = variant_row.child(agy_pill(
                    format!("agy-model-variant-{idx}"),
                    label,
                    active,
                    k,
                    &t,
                    move |st| {
                        if !st.agy_defaults.saving {
                            st.agy_defaults.model_variant = id.clone();
                            st.agy_defaults.saved = false;
                        }
                    },
                ));
            }
            model_section = model_section
                .child(field_label(variant_label, None, k, &t))
                .child(variant_row);
        }
    }

    if st.model_family == AGY_CUSTOM {
        model_section = model_section
            .child(field_label("Custom model slug", None, k, &t))
            .child(
                TextInput::new(&st.custom_model_edit)
                    .placeholder("e.g. gemini-4-neon-high")
                    .width(None)
                    .on_edit(|st: &mut DesktopState| &mut st.agy_defaults.custom_model_edit)
                    .on_change(|st: &mut DesktopState, _tx: &mut Tx| {
                        st.agy_defaults.saved = false;
                    })
                    .build(k),
            );
    }

    if !baked {
        let mut effort_row = row()
            .w_full()
            .min_w(0.0)
            .gap(6.0)
            .items_center()
            .flex_wrap();
        for (idx, (value, label)) in AGY_EFFORTS.iter().enumerate() {
            let active = st.effort == *value;
            let value = value.to_string();
            effort_row = effort_row.child(agy_pill(
                format!("agy-effort-{idx}"),
                label,
                active,
                k,
                &t,
                move |st| {
                    if !st.agy_defaults.saving {
                        st.agy_defaults.effort = value.clone();
                        st.agy_defaults.saved = false;
                    }
                },
            ));
        }
        model_section = model_section
            .child(field_label("Reasoning effort", None, k, &t))
            .child(effort_row);
    }

    if let Some(err) = st.models_error.as_deref().filter(|e| !e.trim().is_empty()) {
        model_section = model_section.child(error_box(
            format!("Could not load models from agy: {err}"),
            k,
            &t,
        ));
    }

    // Agent picker
    let mut agent_row = row()
        .w_full()
        .min_w(0.0)
        .gap(6.0)
        .items_center()
        .flex_wrap();
    agent_row = agent_row.child(agy_pill(
        "agy-agent-default".into(),
        "Use default agent",
        st.agent_choice.is_empty(),
        k,
        &t,
        |st| {
            if !st.agy_defaults.saving {
                st.select_agy_agent_choice("");
            }
        },
    ));
    for (idx, agent) in st.agents.iter().enumerate() {
        let active = st.agent_choice == agent.id;
        let id = agent.id.clone();
        let id_label = id.clone();
        agent_row = agent_row.child(agy_pill(
            format!("agy-agent-{idx}"),
            &id_label,
            active,
            k,
            &t,
            move |st| {
                if !st.agy_defaults.saving {
                    st.select_agy_agent_choice(&id);
                }
            },
        ));
    }
    agent_row = agent_row.child(agy_pill(
        "agy-agent-custom".into(),
        "Custom agent name…",
        st.agent_choice == AGY_CUSTOM,
        k,
        &t,
        |st| {
            if !st.agy_defaults.saving {
                st.select_agy_agent_choice(AGY_CUSTOM);
            }
        },
    ));
    model_section = model_section
        .child(field_label("Custom agent", None, k, &t))
        .child(agent_row);

    if let Some(agent) = &selected_agent {
        if agent.id.chars().count() > 32 {
            model_section = model_section.child(
                text(&agent.id)
                    .font(k.ty.mono)
                    .color(t.muted)
                    .wrap(),
            );
        }
        if !agent.description.trim().is_empty() {
            model_section = model_section.child(
                text(&agent.description)
                    .font(k.ty.small)
                    .color(t.muted)
                    .wrap(),
            );
        }
    }

    if st.agent_choice == AGY_CUSTOM {
        model_section = model_section
            .child(field_label("Agent name", None, k, &t))
            .child(
                TextInput::new(&st.custom_agent_edit)
                    .placeholder("Agent name")
                    .width(None)
                    .on_edit(|st: &mut DesktopState| &mut st.agy_defaults.custom_agent_edit)
                    .on_change(|st: &mut DesktopState, _tx: &mut Tx| {
                        st.agy_defaults.saved = false;
                    })
                    .build(k),
            );
    }

    if let Some(err) = st.agents_error.as_deref().filter(|e| !e.trim().is_empty()) {
        model_section = model_section.child(error_box(
            format!("Could not load agents from agy: {err}"),
            k,
            &t,
        ));
    }

    let worker = st.worker;
    model_section = model_section.child(
        row()
            .w_full()
            .min_w(0.0)
            .gap(10.0)
            .items_center()
            .justify_between()
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(2.0)
                    .child(
                        text("Pi's worker agent")
                            .font(k.ty.small_medium)
                            .color(t.text),
                    )
                    .child(
                        text("Use pi-worker for live steering and structured reports when no custom agent is set.")
                            .font(k.ty.small)
                            .color(t.muted)
                            .wrap(),
                    ),
            )
            .child(agy_switch(
                "agy-worker-toggle".into(),
                "Pi's worker agent",
                None,
                worker,
                k,
                &t,
                |st| {
                    if !st.agy_defaults.saving {
                        st.agy_defaults.worker = !st.agy_defaults.worker;
                        st.agy_defaults.saved = false;
                    }
                },
            )),
    );
    body = body.child(model_section);

    // ── Guardrails ─────────────────────────────────────────────────────
    let mut guardrails = col()
        .key("agy-defaults-guardrails")
        .w_full()
        .min_w(0.0)
        .gap(14.0)
        .padding(20.0)
        .radius(t.r_card)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .child(section_title("Guardrails", k, &t));

    let mut mode_row = row()
        .w_full()
        .min_w(0.0)
        .gap(6.0)
        .items_center()
        .flex_wrap();
    for (value, label, _) in AGY_MODES {
        let active = st.mode == *value;
        let value = value.to_string();
        mode_row = mode_row.child(agy_pill(
            format!("agy-mode-{value}"),
            label,
            active,
            k,
            &t,
            move |st| {
                if !st.agy_defaults.saving {
                    st.agy_defaults.mode = value.clone();
                    st.agy_defaults.saved = false;
                }
            },
        ));
    }
    guardrails = guardrails
        .child(field_label("Permission mode", None, k, &t))
        .child(mode_row);
    if let Some((_, _, detail)) = AGY_MODES.iter().find(|(v, _, _)| *v == st.mode) {
        guardrails = guardrails.child(
            text(*detail)
                .font(k.ty.small)
                .color(t.muted)
                .wrap(),
        );
    }

    let sandbox = st.sandbox;
    guardrails = guardrails.child(
        row()
            .w_full()
            .min_w(0.0)
            .gap(10.0)
            .items_center()
            .justify_between()
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(2.0)
                    .child(
                        text("Antigravity's sandbox")
                            .font(k.ty.small_medium)
                            .color(t.text),
                    )
                    .child(
                        text("Restricts terminal access during a run.")
                            .font(k.ty.small)
                            .color(t.muted)
                            .wrap(),
                    ),
            )
            .child(agy_switch(
                "agy-sandbox-toggle".into(),
                "Antigravity's sandbox",
                None,
                sandbox,
                k,
                &t,
                |st| {
                    if !st.agy_defaults.saving {
                        st.agy_defaults.sandbox = !st.agy_defaults.sandbox;
                        st.agy_defaults.saved = false;
                    }
                },
            )),
    );

    let approve = st.approve;
    guardrails = guardrails.child(
        row()
            .w_full()
            .min_w(0.0)
            .gap(10.0)
            .items_center()
            .justify_between()
            .child(
                text("Ask before each run")
                    .font(k.ty.small_medium)
                    .color(t.text),
            )
            .child(agy_switch(
                "agy-approve-toggle".into(),
                "Ask before each run",
                None,
                approve,
                k,
                &t,
                |st| {
                    if !st.agy_defaults.saving {
                        st.agy_defaults.approve = !st.agy_defaults.approve;
                        st.agy_defaults.saved = false;
                    }
                },
            )),
    );

    guardrails = guardrails.child(field_label(
        "Time limit (minutes)",
        Some("Use 0 for no limit."),
        k,
        &t,
    ));
    guardrails = guardrails.child(
        col().w(200.0).child(
            TextInput::new(&st.time_limit_edit)
                .placeholder("30")
                .width(None)
                .on_edit(|st: &mut DesktopState| &mut st.agy_defaults.time_limit_edit)
                .on_change(|st: &mut DesktopState, _tx: &mut Tx| {
                    st.agy_defaults.saved = false;
                    if matches!(
                        st.agy_defaults.invalid,
                        Some((AgyInvalidField::Limit, _))
                    ) {
                        st.agy_defaults.invalid = None;
                    }
                })
                .build(k),
        ),
    );
    if let Some(err) = field_error(AgyInvalidField::Limit, s, k, &t) {
        guardrails = guardrails.child(err);
    }
    body = body.child(guardrails);

    // ── CLI & context options ──────────────────────────────────────────
    let mut advanced = col()
        .key("agy-defaults-advanced")
        .w_full()
        .min_w(0.0)
        .gap(14.0)
        .padding(20.0)
        .radius(t.r_card)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .child(section_title("CLI & context options", k, &t));

    advanced = advanced
        .child(field_label(
            "Auto-compact threshold",
            Some("Use at least 100K tokens or 20–100%. Leave blank for the agy default."),
            k,
            &t,
        ))
        .child(
            TextInput::new(&st.auto_compact_edit)
                .placeholder("e.g. 250K or 40%")
                .width(None)
                .on_edit(|st: &mut DesktopState| &mut st.agy_defaults.auto_compact_edit)
                .on_change(|st: &mut DesktopState, _tx: &mut Tx| {
                    st.agy_defaults.saved = false;
                    if matches!(
                        st.agy_defaults.invalid,
                        Some((AgyInvalidField::Compact, _))
                    ) {
                        st.agy_defaults.invalid = None;
                    }
                })
                .build(k),
        );
    if let Some(err) = field_error(AgyInvalidField::Compact, s, k, &t) {
        advanced = advanced.child(err);
    }

    advanced = advanced
        .child(field_label(
            "Path to agy",
            Some("Use an absolute path or leave blank to use PATH."),
            k,
            &t,
        ))
        .child(
            TextInput::new(&st.binary_edit)
                .placeholder("Uses PATH")
                .width(None)
                .on_edit(|st: &mut DesktopState| &mut st.agy_defaults.binary_edit)
                .on_change(|st: &mut DesktopState, _tx: &mut Tx| {
                    st.agy_defaults.saved = false;
                    if matches!(
                        st.agy_defaults.invalid,
                        Some((AgyInvalidField::Binary, _))
                    ) {
                        st.agy_defaults.invalid = None;
                    }
                })
                .build(k),
        );
    if let Some(err) = field_error(AgyInvalidField::Binary, s, k, &t) {
        advanced = advanced.child(err);
    }
    body = body.child(advanced);

    // ── Footer ─────────────────────────────────────────────────────────
    let status_text = if let Some(error) = st.error.as_deref() {
        error.to_string()
    } else if dirty {
        "Unsaved changes".to_string()
    } else if st.saved {
        "Saved.".to_string()
    } else {
        String::new()
    };
    let status_color = if st.error.is_some() { t.err } else { t.muted };
    let save_label = if saving { "Saving…" } else { "Save defaults" };
    let save_btn = agy_chip_button(
        "agy-defaults-save",
        save_label,
        true,
        saving || !dirty,
        k,
        &t,
        |st| st.save_agy_defaults(),
    );
    let footer = row()
        .key("agy-defaults-footer")
        .w_full()
        .gap(12.0)
        .items_center()
        .justify_between()
        .px(28.0)
        .py(16.0)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
        .child(
            text(status_text)
                .key("agy-defaults-status")
                .font(k.ty.caption())
                .color(status_color)
                .flow(),
        )
        .child(save_btn);

    col()
        .key("agy-defaults-card")
        .w_full()
        .min_h(0.0)
        .child(
            col()
                .key("agy-defaults-scroll")
                .w_full()
                .min_w(0.0)
                .shrink()
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .px(28.0)
                .py(24.0)
                .child(body)
                .pocket_scroll_bar(k),
        )
        .child(footer)
}

#[cfg(test)]
mod tests {
    use pp_protocol::types::{
        AgyAgent, AgyAgentsResponse, AgyModel, AgyModelsResponse, ExtensionSettingsSchema,
        ServerEvent,
    };
    use pp_state::AppAction;
    use rune::{Env, Runtime};
    use serde_json::json;
    use tokio::sync::mpsc;

    use crate::app_state::{AGY_SETTINGS_SLUG, DesktopState, Overlay};
    use crate::worker::{BackendCommand, BackendEvent};

    fn schema() -> ExtensionSettingsSchema {
        ExtensionSettingsSchema {
            fields: Vec::new(),
            values: serde_json::from_value(json!({
                "model": "gemini-4-neon-high",
                "effort": "high",
                "agent": "custom-agent",
                "worker": false,
                "mode": "plan",
                "sandbox": true,
                "approve": true,
                "timeLimitMinutes": 30,
                "autoCompact": "",
                "binary": ""
            }))
            .unwrap_or_default(),
            set: Vec::new(),
        }
    }

    fn sheet_state(
        background_enabled: bool,
    ) -> (DesktopState, mpsc::UnboundedReceiver<BackendCommand>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let mut st = DesktopState::new(Some(tx), None);
        st.app.user.id = "u-owner".into();
        st.app.user.role = "owner".into();
        st.app
            .extension_settings
            .insert(AGY_SETTINGS_SLUG.into(), schema());
        st.open_overlay(Overlay::AgyDefaults);
        st.apply_backend_event(BackendEvent::Server(ServerEvent::ExtensionSettingsLoaded {
            slug: AGY_SETTINGS_SLUG.into(),
            schema: schema(),
        }));
        st.apply_backend_event(BackendEvent::AgyCatalogsLoaded {
            models: AgyModelsResponse {
                models: vec![
                    AgyModel {
                        id: "gemini-4-neon-high".into(),
                        label: "High".into(),
                        family: "Gemini 4 Neon".into(),
                        variant: "high".into(),
                        orchestrator: false,
                        baked_effort: false,
                    },
                    AgyModel {
                        id: "gemini-4-neon-low".into(),
                        label: "Low".into(),
                        family: "Gemini 4 Neon".into(),
                        variant: "low".into(),
                        orchestrator: false,
                        baked_effort: false,
                    },
                ],
                binary: "/usr/bin/agy".into(),
                fetched_at: 1,
                background_enabled,
                error: None,
            },
            agents: AgyAgentsResponse {
                agents: vec![AgyAgent {
                    id: "custom-agent".into(),
                    description: "Runs custom tasks".into(),
                }],
                binary: "/usr/bin/agy".into(),
                fetched_at: 1,
                background_enabled,
                error: None,
            },
        });
        (st, rx)
    }

    fn run(st: DesktopState) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(st, crate::ui::render_root, (1280.0, 900.0), Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.016);
        }
        rt
    }

    fn has_key(rt: &Runtime<DesktopState>, key: &str) -> bool {
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.key.as_deref() == Some(key))
    }

    fn element_text_inside(rt: &Runtime<DesktopState>, key: &str) -> String {
        let all = rt.elements();
        let Some(root_idx) = all
            .iter()
            .position(|e| !e.exiting && e.key.as_deref() == Some(key))
        else {
            return String::new();
        };
        let mut parts = Vec::new();
        for (idx, e) in all.iter().enumerate() {
            if e.exiting {
                continue;
            }
            let mut cur = Some(idx);
            let mut inside = false;
            while let Some(i) = cur {
                if i == root_idx {
                    inside = true;
                    break;
                }
                cur = all[i].parent;
            }
            if inside && let Some(txt) = &e.text {
                parts.push(txt.as_str());
            }
        }
        parts.join(" ")
    }

    #[test]
    fn p229_sheet_shows_model_agent_catalog_and_refresh() {
        let (st, mut rx) = sheet_state(true);
        let cmds: Vec<_> = std::iter::from_fn(|| rx.try_recv().ok()).collect();
        assert!(cmds.iter().any(|c| matches!(
            c,
            BackendCommand::LoadAgyCatalogs { refresh: false }
        )));

        let rt = run(st);
        assert!(has_key(&rt, "agy-model-family-default"));
        assert!(has_key(&rt, "agy-model-family-0"));
        assert!(has_key(&rt, "agy-model-variant-0"));
        assert!(has_key(&rt, "agy-model-variant-1"));
        assert!(has_key(&rt, "agy-agent-0"));
        assert!(has_key(&rt, "agy-refresh"));
        assert!(has_key(&rt, "agy-defaults-save"));
        let model_section = element_text_inside(&rt, "agy-defaults-model-section");
        assert!(
            model_section.contains("Gemini 4 Neon"),
            "model section={model_section:?}"
        );
        assert!(
            model_section.contains("Runs custom tasks"),
            "agent description missing: {model_section:?}"
        );
    }

    #[test]
    fn p229_sheet_shows_errors_and_background_warning() {
        let (mut st, _rx) = sheet_state(false);
        st.agy_catalogs_failed("agy not found".into());
        let rt = run(st);
        let card = element_text_inside(&rt, "agy-defaults-card");
        assert!(
            card.contains("Turn on Background tasks in Extensions to start new Antigravity runs."),
            "background warning missing: {card:?}"
        );
        assert!(
            card.contains("Could not load models from agy: agy not found"),
            "models error missing: {card:?}"
        );
        assert!(
            card.contains("Could not load agents from agy: agy not found"),
            "agents error missing: {card:?}"
        );
    }

    #[test]
    fn p229_named_action_opens_sheet() {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut st = DesktopState::new(Some(tx), None);
        st.app.user.role = "owner".into();
        st.run_named_action("agy-defaults");
        assert_eq!(st.overlay, Some(Overlay::AgyDefaults));
        let cmds: Vec<_> = std::iter::from_fn(|| rx.try_recv().ok()).collect();
        assert!(cmds.iter().any(|c| matches!(
            c,
            BackendCommand::App(AppAction::LoadExtensionSettings(slug)) if slug == AGY_SETTINGS_SLUG
        )));
    }
}
