use pp_protocol::types::{
    ConversationId, DesignArtifactSummary, DesignCheckFinding, DesignCheckResponse,
};
use rune::{Align, El, ScrollSpec, TextStyle, col, el, row, text};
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
    check_resp: Option<&DesignCheckResponse>,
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
    let vp_str = s.design.check_viewport_api_str().to_string();
    let scheme_opt = s.design.backdrop.color_scheme_arg().map(str::to_string);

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
            if s.design.check_loading {
                "Checking…"
            } else {
                "Run Design Check"
            },
            true,
            k,
            t,
            |st: &mut DesktopState| {
                st.run_active_design_check();
            },
        ));

    if let Some(resp) = check_resp {
        let fixable_count = resp.report.findings.iter().filter(|f| f.fixable).count();
        if fixable_count > 0 {
            let aid_fix = art.id.clone();
            let vp_fix = vp_str.clone();
            let sc_fix = scheme_opt.clone();
            actions = actions.child(small_action_btn(
                "design-check-autofix",
                &icons::SPARKLE,
                &format!("Auto-fix {fixable_count} exact"),
                false,
                k,
                t,
                move |st: &mut DesktopState| {
                    st.send_command(BackendCommand::FixDesignExact {
                        conv_id,
                        artifact_id: aid_fix.clone(),
                        version: Some(ver),
                        viewport: vp_fix.clone(),
                        color_scheme: sc_fix.clone(),
                    });
                },
            ));
        }

        if !resp.report.findings.is_empty() {
            let findings_cloned = resp.report.findings.clone();
            let title_owned = if art.title.is_empty() {
                art.id.clone()
            } else {
                art.title.clone()
            };
            let aid_send = art.id.clone();
            let mode_label = resp
                .report
                .mode
                .clone()
                .unwrap_or_else(|| resp.report.color_scheme.clone());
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

    inner = inner.child(actions);

    if let Some(err) = s.design.check_error.as_deref() {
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

    if let Some(resp) = check_resp {
        let rep = &resp.report;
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

        let errors: Vec<&DesignCheckFinding> = rep
            .findings
            .iter()
            .filter(|f| f.level.eq_ignore_ascii_case("error"))
            .collect();
        let warnings: Vec<&DesignCheckFinding> = rep
            .findings
            .iter()
            .filter(|f| !f.level.eq_ignore_ascii_case("error"))
            .collect();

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
                for (i, f) in errors.iter().enumerate() {
                    inner = inner.child(render_finding_card(
                        conv_id,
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
                for (i, f) in warnings.iter().enumerate() {
                    inner = inner.child(render_finding_card(
                        conv_id,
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
                    conv_id,
                    &art.id,
                    f,
                    true,
                    format!("acc-{i}"),
                    k,
                    t,
                ));
            }
        }
    } else if !s.design.check_loading {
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
    conv_id: ConversationId,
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
    if !finding.selector.trim().is_empty() {
        head = head.child(
            text(finding.selector.trim())
                .font(TextStyle::new(10.0, 500.0).mono().lh(13.0))
                .color(t.faint)
                .truncate()
                .fluid()
                .max_w(180.0),
        );
    }

    head = head.child(el().grow(1.0));

    if let Some(fid) = finding.id.clone().filter(|s| !s.is_empty()) {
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

    if let Some(sug) = finding
        .suggestion
        .as_deref()
        .filter(|s| !s.trim().is_empty())
    {
        card = card.child(
            row()
                .w_full()
                .min_w(0.0)
                .gap(6.0)
                .flex_wrap()
                .items_center()
                .child(text("Suggestion:").font(k.ty.small_medium).color(t.muted))
                .child(pill_badge(
                    sug,
                    t.brand,
                    t.brand_soft,
                    t.brand.alpha(0.4),
                    k,
                    t,
                )),
        );
    }

    card
}
