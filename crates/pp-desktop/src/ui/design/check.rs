use pp_protocol::types::{ConversationId, DesignArtifactSummary, DesignCheckFinding};
use rune::{Align, El, ScrollSpec, col, el, row, text};
use rune_kit::Kit;

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketScrollBar, PocketTokens};
use crate::ui::icons;
use crate::worker::BackendCommand;

use super::format_findings_for_pi;
use super::widgets::{pill_badge, small_action_btn};

pub(super) fn render_check_tab(
    s: &DesktopState,
    conv_id: ConversationId,
    selected_art: Option<&DesignArtifactSummary>,
    active_version: Option<u32>,
    check: Option<&crate::app_state::DesignCheck>,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let mut inner = col().w_full().min_w(0.0).padding(12.0).gap(10.0);

    let Some(art) = selected_art else {
        inner = inner.child(
            col()
                .w_full()
                .min_w(0.0)
                .px(16.0)
                .py(36.0)
                .center()
                .gap(6.0)
                .child(
                    text("No design selected")
                        .font(k.ty.ui_medium)
                        .color(t.text)
                        .w_full()
                        .align(Align::Center)
                        .flow(),
                )
                .child(
                    text("Select an HTML design artifact to run accessibility, contrast, and token checks.")
                        .font(k.ty.small)
                        .color(t.muted)
                        .w_full()
                        .align(Align::Center)
                        .flow(),
                ),
        );
        return col()
            .key("design-check-empty-scroll")
            .w_full()
            .min_w(0.0)
            .grow(1.0)
            .min_h(0.0)
            .scroll(ScrollSpec::default())
            .child(inner)
            .pocket_scroll_bar(k);
    };

    let ver = active_version.unwrap_or_else(|| art.latest_version());
    let read_only = !s.design_system_can_edit();
    let spec = s.design_artifact_spec(conv_id, art, ver, crate::app_state::DesignSlot::Check);
    let snapshot = s
        .design
        .render
        .frame(&spec)
        .and_then(|frame| frame.snapshot.check.as_ref());
    let target = s.design_check_target(conv_id, &art.id, ver);
    let show_preview = s.design_render_available();
    let use_preview = show_preview && s.design.render.error(&spec).is_none();
    let vp_str = if use_preview || read_only {
        spec.request.viewport.clone()
    } else {
        target.viewport.clone()
    };
    let result = check
        .filter(|_| !use_preview && !read_only)
        .and_then(|c| c.result.as_ref());
    let loading = if use_preview {
        snapshot.is_none()
    } else {
        check.is_some_and(|c| c.result.is_none())
    };
    let report = if use_preview {
        snapshot
    } else {
        result.and_then(|r| r.as_ref().ok()).map(|r| &r.report)
    };
    let mode = target.mode.as_ref().unwrap_or(&target.color_scheme);
    let mut options = row()
        .w_full()
        .min_w(0.0)
        .gap(4.0)
        .items_center()
        .flex_wrap()
        .child(
            text(format!("Check v{ver} · {vp_str} · {mode}"))
                .font(k.ty.small_medium)
                .color(t.muted)
                .flow(),
        );
    if let Some(sys) = s.design_system_of(conv_id)
        && sys.modes.len() > 1
    {
        for name in &sys.modes {
            let selected = name.clone();
            options = options.child(super::widgets::seg_btn(
                format!("design-check-mode-{name}"),
                name,
                name == mode,
                k,
                t,
                move |st: &mut DesktopState| {
                    st.design.check_mode = Some(selected.clone());
                },
            ));
        }
        if s.design.check_mode.is_some() {
            options = options.child(super::widgets::seg_btn(
                "design-check-follow",
                "Follow backdrop",
                false,
                k,
                t,
                |st: &mut DesktopState| st.design.check_mode = None,
            ));
        }
    }
    inner = inner.child(options);

    let mut actions = row()
        .key("design-check-actions")
        .w_full()
        .min_w(0.0)
        .gap(6.0)
        .flex_wrap()
        .items_center()
        .child(small_action_btn(
            "design-run-check",
            &icons::SHIELD,
            if loading {
                "Checking…"
            } else {
                "Run Design Check"
            },
            true,
            k,
            t,
            move |st: &mut DesktopState| {
                if !st.design_system_can_edit() || st.app.active_session != Some(conv_id) || loading
                {
                    return;
                }
                if use_preview {
                    st.design.render.invalidate_check();
                } else {
                    st.run_active_design_check();
                }
            },
        ));

    if let Some(rep) = report {
        let fixable_count = rep.findings.iter().filter(|f| f.fixable).count();
        // The write route only supports preset viewports and cannot select a slide.
        if fixable_count > 0 && (!use_preview || (target.viewport == vp_str && !art.is_deck())) {
            let aid_fix = art.id.clone();
            let vp_fix = vp_str.clone();
            let sc_fix = Some(target.color_scheme.clone());
            actions = actions.child(small_action_btn(
                "design-check-autofix",
                &icons::SPARKLE,
                &format!("Auto-fix {fixable_count} exact"),
                false,
                k,
                t,
                move |st: &mut DesktopState| {
                    if !st.design_system_can_edit()
                        || st.app.active_session != Some(conv_id)
                        || st.design_check_target(conv_id, &aid_fix, ver) != target
                    {
                        return;
                    }
                    st.send_command(BackendCommand::FixDesignExact {
                        conv_id,
                        artifact_id: aid_fix.clone(),
                        version: Some(ver),
                        viewport: vp_fix.clone(),
                        color_scheme: sc_fix.clone(),
                        mode: target.mode.clone(),
                    });
                },
            ));
        }

        if !rep.findings.is_empty() {
            let findings_cloned = rep.findings.clone();
            let title_owned = if art.title.is_empty() {
                art.id.clone()
            } else {
                art.title.clone()
            };
            let aid_send = art.id.clone();
            let mode_label = rep.mode.clone().unwrap_or_else(|| rep.color_scheme.clone());
            let vp_send = vp_str.clone();
            actions = actions.child(small_action_btn(
                "design-send-findings-pi",
                &icons::SEND,
                &format!("Send findings to Pi ({})", findings_cloned.len()),
                false,
                k,
                t,
                move |st: &mut DesktopState| {
                    let refs: Vec<&DesignCheckFinding> = findings_cloned.iter().collect();
                    let msg = format_findings_for_pi(
                        &title_owned,
                        &aid_send,
                        ver,
                        &vp_send,
                        &mode_label,
                        &refs,
                    );
                    st.insert_into_composer(msg);
                    st.app.push_notice(
                        "info",
                        format!(
                            "Placed {} design findings in composer",
                            findings_cloned.len()
                        ),
                    );
                },
            ));
        }
    }

    if !read_only {
        inner = inner.child(actions);
    } else {
        inner = inner.child(
            text("Read-only preview check")
                .font(k.ty.small)
                .color(t.muted),
        );
    }

    if let Some(Err(err)) = result {
        inner = inner.child(
            row()
                .w_full()
                .min_w(0.0)
                .padding(10.0)
                .gap(8.0)
                .items_center()
                .radius(t.r_row)
                .fill(t.err_soft)
                .border(1.0, t.err.alpha(0.38))
                .child(icons::svg(&icons::ALERT, 14.0, t.err))
                .child(text(err).font(k.ty.small).color(t.text).flow()),
        );
    }

    if read_only || show_preview {
        inner = inner.child(super::preview::panel(s, spec, 300.0, k, t));
    }
    if let Some(rep) = report {
        // Summary metrics strip
        let mut summary_row = row()
            .key("design-check-summary")
            .w_full()
            .min_w(0.0)
            .padding(10.0)
            .gap(8.0)
            .flex_wrap()
            .items_center()
            .radius(t.r_card)
            .fill(t.card)
            .border(1.0, t.hair)
            .child(pill_badge(
                format!("{} errors", rep.summary.errors),
                if rep.summary.errors > 0 { t.err } else { t.ok },
                if rep.summary.errors > 0 {
                    t.err_soft
                } else {
                    t.ok_soft
                },
                if rep.summary.errors > 0 {
                    t.err.alpha(0.38)
                } else {
                    t.ok.alpha(0.38)
                },
                k,
                t,
            ))
            .child(pill_badge(
                format!("{} warnings", rep.summary.warnings),
                if rep.summary.warnings > 0 {
                    t.warn
                } else {
                    t.muted
                },
                if rep.summary.warnings > 0 {
                    t.warn_soft
                } else {
                    t.well
                },
                t.hair,
                k,
                t,
            ))
            .child(pill_badge(
                format!("{} elements", rep.summary.elements),
                t.muted,
                t.well,
                t.hair,
                k,
                t,
            ));
        if rep.without_system {
            summary_row = summary_row.child(pill_badge(
                "No design system",
                t.muted,
                t.well,
                t.hair,
                k,
                t,
            ));
        }
        inner = inner.child(summary_row);
        let (errors, warnings): (Vec<_>, Vec<_>) = rep
            .findings
            .iter()
            .enumerate()
            .partition(|(_, f)| f.level.eq_ignore_ascii_case("error"));

        if errors.is_empty() && warnings.is_empty() {
            inner = inner.child(
                col()
                    .w_full()
                    .min_w(0.0)
                    .padding(22.0)
                    .center()
                    .gap(6.0)
                    .radius(t.r_card)
                    .fill(t.ok_soft)
                    .border(1.0, t.ok.alpha(0.35))
                    .child(icons::svg(&icons::CHECK, 22.0, t.ok))
                    .child(
                        text("All design checks passed!")
                            .font(k.ty.ui_medium)
                            .color(t.text)
                            .w_full()
                            .align(Align::Center)
                            .flow(),
                    ),
            );
        } else {
            if !errors.is_empty() {
                inner = inner.child(
                    text(format!("Errors ({})", errors.len()))
                        .font(k.ty.small_medium)
                        .color(t.err),
                );
                for (i, (index, f)) in errors.into_iter().enumerate() {
                    if snapshot.is_some() {
                        inner = inner.child(
                            text(format!("Finding {}", index + 1))
                                .key(format!("design-finding-label-{index}"))
                                .font(k.ty.small_medium)
                                .color(t.muted),
                        );
                    }
                    inner = inner.child(render_finding_card(
                        (!read_only).then_some(conv_id),
                        &art.id,
                        f,
                        false,
                        format!("err-{i}"),
                        k,
                        t,
                    ));
                }
            }
            if !warnings.is_empty() {
                inner = inner.child(
                    text(format!("Warnings ({})", warnings.len()))
                        .font(k.ty.small_medium)
                        .color(t.warn),
                );
                for (i, (index, f)) in warnings.into_iter().enumerate() {
                    if snapshot.is_some() {
                        inner = inner.child(
                            text(format!("Finding {}", index + 1))
                                .key(format!("design-finding-label-{index}"))
                                .font(k.ty.small_medium)
                                .color(t.muted),
                        );
                    }
                    inner = inner.child(render_finding_card(
                        (!read_only).then_some(conv_id),
                        &art.id,
                        f,
                        false,
                        format!("warn-{i}"),
                        k,
                        t,
                    ));
                }
            }
        }

        if !rep.accepted.is_empty() {
            inner = inner.child(
                text(format!("Accepted ({})", rep.accepted.len()))
                    .font(k.ty.small_medium)
                    .color(t.faint),
            );
            for (i, f) in rep.accepted.iter().enumerate() {
                inner = inner.child(render_finding_card(
                    (!read_only).then_some(conv_id),
                    &art.id,
                    f,
                    true,
                    format!("acc-{i}"),
                    k,
                    t,
                ));
            }
        }
    } else if !loading && !read_only {
        inner = inner.child(
            col()
                .key("design-check-empty")
                .w_full()
                .min_w(0.0)
                .padding(24.0)
                .center()
                .gap(6.0)
                .radius(t.r_card)
                .fill(t.well)
                .border(1.0, t.hair)
                .child(icons::svg(&icons::SHIELD, 24.0, t.muted))
                .child(
                    text("Run a Design Check")
                        .font(k.ty.ui_medium)
                        .color(t.text)
                        .w_full()
                        .align(Align::Center)
                        .flow(),
                )
                .child(
                    text("Audits contrast ratios, tap targets, heading order, overflow, and design-system token compliance.")
                        .font(k.ty.small)
                        .color(t.muted)
                        .w_full()
                        .align(Align::Center)
                        .flow(),
                ),
        );
    }

    col()
        .key("design-check-scroll")
        .w_full()
        .min_w(0.0)
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(inner)
        .pocket_scroll_bar(k)
}

fn render_finding_card(
    origin: Option<ConversationId>,
    art_id: &str,
    finding: &DesignCheckFinding,
    is_accepted: bool,
    key_suffix: String,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let is_err = finding.level.eq_ignore_ascii_case("error");
    let (accent, soft) = if is_accepted {
        (t.muted, t.well)
    } else if is_err {
        (t.err, t.err_soft)
    } else {
        (t.warn, t.warn_soft)
    };

    let mut head = row()
        .w_full()
        .min_w(0.0)
        .gap(6.0)
        .items_center()
        .flex_wrap()
        .child(pill_badge(
            &finding.rule,
            accent,
            soft,
            accent.alpha(0.38),
            k,
            t,
        ));

    if finding.fixable && !is_accepted {
        head = head.child(pill_badge(
            "fixable",
            t.ok,
            t.ok_soft,
            t.ok.alpha(0.38),
            k,
            t,
        ));
    }
    head = head.child(el().grow(1.0));

    if let Some(conv_id) = origin
        && let Some(fid) = finding.id.clone().filter(|s| !s.is_empty())
    {
        let aid = art_id.to_string();
        let rule = finding.rule.clone();
        let msg = finding.message.clone();
        head = head.child(small_action_btn(
            format!("design-finding-acc-{key_suffix}"),
            &icons::CHECK,
            if is_accepted { "Undo" } else { "Accept" },
            false,
            k,
            t,
            move |st: &mut DesktopState| {
                if !st.design_system_can_edit() || st.app.active_session != Some(conv_id) {
                    return;
                }
                if is_accepted {
                    st.send_command(BackendCommand::UnacceptDesignFinding {
                        conv_id,
                        artifact_id: aid.clone(),
                        finding_id: fid.clone(),
                    });
                } else {
                    st.send_command(BackendCommand::AcceptDesignFinding {
                        conv_id,
                        artifact_id: aid.clone(),
                        finding_id: fid.clone(),
                        rule: rule.clone(),
                        message: msg.clone(),
                    });
                }
            },
        ));
    }

    let mut card = col()
        .key(format!("design-finding-{key_suffix}"))
        .w_full()
        .min_w(0.0)
        .padding(10.0)
        .gap(5.0)
        .radius(t.r_card)
        .fill(if is_accepted { t.well } else { t.card })
        .border(
            1.0,
            if is_accepted {
                t.hair
            } else {
                accent.alpha(0.32)
            },
        )
        .child(head)
        .child(
            text(&finding.message)
                .font(k.ty.small)
                .color(if is_accepted { t.muted } else { t.body })
                .w_full()
                .flow(),
        );

    for (label, value) in [
        ("Selector", Some(finding.selector.as_str())),
        ("data-pid", finding.pid.as_deref()),
        ("Value", finding.value.as_deref()),
        ("Suggestion", finding.suggestion.as_deref()),
    ] {
        if let Some(value) = value.filter(|v| !v.trim().is_empty()) {
            card = card.child(
                text(format!("{label}: {value}"))
                    .font(k.ty.small.mono())
                    .color(t.body)
                    .w_full()
                    .flow()
                    .selectable(true),
            );
        }
    }

    card
}
