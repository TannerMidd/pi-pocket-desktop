
use rune::{
    El, ScrollSpec, col,
    el, row, text,
};
use rune_kit::{Kit, ScrollBar};
use serde_json::Value;

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;
use crate::ui::markdown::reply_md;
use crate::worker::BackendCommand;

use crate::ui::overlays::{
    badge_pill, push_modal,
    secondary_button,
};

use super::widgets::{empty_state_box, parity_modal_header_with_actions, icon_primary_button, icon_secondary_button};
use super::close_parity_overlay;

// ===========================================================================
// 10. Overlay::Updates (Update Pi Pocket)
// ===========================================================================

pub(super) fn push_updates(overlays: &mut Vec<El>, s: &DesktopState, k: &Kit, t: &PocketTokens) {
    let status = s.app.updates_status.as_ref();

    let subtitle = status
        .map(|st| {
            if st.version.is_empty() {
                "Server version status".to_string()
            } else {
                format!("Current v{}", st.version)
            }
        })
        .unwrap_or_else(|| "Checking server update status…".to_string());

    let header = parity_modal_header_with_actions(
        &icons::RELOAD,
        t.brand,
        "Update Pi Pocket",
        Some(&subtitle),
        vec![icon_secondary_button(&icons::RELOAD, "Check now", k, t, |st| {
            st.send_command(BackendCommand::CheckUpdates);
        })],
        t,
    );

    let mut body = col().w_full().padding(16.0).gap(12.0);
    if let Some(st) = status {
        // Current installation summary
        let commit_short = st
            .commit
            .as_deref()
            .map(|c| c.chars().take(8).collect::<String>())
            .unwrap_or_else(|| "—".to_string());
        let branch = st.branch.as_deref().unwrap_or("—");

        body = body.child(
            col()
                .w_full()
                .padding(12.0)
                .gap(6.0)
                .radius(t.r_card)
                .fill(t.card)
                .border(1.0, t.hair)
                .child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .items_center()
                        .justify_between()
                        .child(
                            text(format!("Pi Pocket v{}", st.version))
                                .font(k.ty.ui_medium)
                                .color(t.text),
                        )
                        .child(
                            row()
                                .gap(6.0)
                                .child(if !st.install_kind.is_empty() {
                                    badge_pill(&st.install_kind, t.muted, t.well, k, t)
                                } else {
                                    el()
                                })
                                .child(if st.available {
                                    badge_pill("Update available", t.ok, t.ok_soft, k, t)
                                } else {
                                    badge_pill("Up to date", t.muted, t.well, k, t)
                                }),
                        ),
                )
                .child(
                    text(format!("branch: {branch} · commit: {commit_short}"))
                        .font(k.ty.mono)
                        .color(t.muted),
                ),
        );

        if st.busy > 0 || st.step.is_some() {
            let step_msg = st
                .step
                .as_deref()
                .unwrap_or("Update in progress…");
            body = body.child(
                row()
                    .w_full()
                    .padding(10.0)
                    .gap(8.0)
                    .items_center()
                    .radius(t.r_card)
                    .fill(t.brand_soft)
                    .border(1.0, t.brand.alpha(0.45))
                    .child(text(step_msg).font(k.ty.small_medium).color(t.brand).flow()),
            );
        }

        if let Some(err) = st.error.as_deref().filter(|e| !e.is_empty()) {
            body = body.child(
                col()
                    .w_full()
                    .min_w(0.0)
                    .padding(10.0)
                    .radius(t.r_card)
                    .fill(t.err_soft)
                    .border(1.0, t.err.alpha(0.45))
                    .child(text(err).font(k.ty.small).color(t.err).wrap()),
            );
        }

        // Latest release notes
        if let Some(latest) = st.latest.as_ref() {
            let title = latest
                .get("title")
                .or_else(|| latest.get("name"))
                .or_else(|| latest.get("version"))
                .and_then(Value::as_str)
                .unwrap_or("Latest Release");
            let notes = latest
                .get("notes")
                .or_else(|| latest.get("body"))
                .or_else(|| latest.get("changelog"))
                .and_then(Value::as_str)
                .unwrap_or("");

            let mut rel_box = col()
                .w_full()
                .min_w(0.0)
                .padding(12.0)
                .gap(8.0)
                .radius(t.r_card)
                .fill(t.well)
                .border(1.0, t.hair)
                .child(text(title).font(k.ty.ui_medium).color(t.text));

            if !notes.trim().is_empty() {
                let md = reply_md(notes, s, None, k)
                    .key("updates-release-notes")
                    .selectable(true)
                    .wrap_anywhere(true)
                    .build(k);
                rel_box = rel_box.child(col().w_full().min_w(0.0).child(md));
            }
            body = body.child(rel_box);
        }

        if !st.blockers.is_empty() {
            let mut blk = col()
                .w_full()
                .min_w(0.0)
                .padding(10.0)
                .gap(5.0)
                .radius(t.r_card)
                .fill(t.err_soft)
                .border(1.0, t.err.alpha(0.45))
                .child(
                    row()
                        .gap(5.5)
                        .items_center()
                        .child(icons::svg(&icons::ALERT, 13.0, t.err))
                        .child(text("BLOCKERS").font(k.ty.small_medium).color(t.err)),
                );
            for b in &st.blockers {
                blk = blk.child(
                    row()
                        .w_full()
                        .gap(7.0)
                        .items_start()
                        .child(
                            el().mt(6.0)
                                .size(4.5, 4.5)
                                .radius(t.r_pill)
                                .fill(t.err),
                        )
                        .child(
                            col()
                                .grow(1.0)
                                .min_w(0.0)
                                .child(text(b).font(k.ty.small).color(t.text).wrap()),
                        ),
                );
            }
            body = body.child(blk);
        }

        if !st.cautions.is_empty() {
            let mut caut = col()
                .w_full()
                .min_w(0.0)
                .padding(10.0)
                .gap(5.0)
                .radius(t.r_card)
                .fill(t.warn_soft)
                .border(1.0, t.warn.alpha(0.45))
                .child(
                    row()
                        .gap(5.5)
                        .items_center()
                        .child(icons::svg(&icons::ALERT, 13.0, t.warn))
                        .child(text("CAUTIONS").font(k.ty.small_medium).color(t.warn)),
                );
            for c in &st.cautions {
                caut = caut.child(
                    row()
                        .w_full()
                        .gap(7.0)
                        .items_start()
                        .child(
                            el().mt(6.0)
                                .size(4.5, 4.5)
                                .radius(t.r_pill)
                                .fill(t.warn),
                        )
                        .child(
                            col()
                                .grow(1.0)
                                .min_w(0.0)
                                .child(text(c).font(k.ty.small).color(t.text).wrap()),
                        ),
                );
            }
            body = body.child(caut);
        }
    } else {
        body = body.child(empty_state_box(
            "Loading update status…",
            "Click \"Check now\" to query the latest Pi Pocket release.",
            k,
            t,
        ));
    }

    let can_apply = status.is_some_and(|st| st.available && st.blockers.is_empty() && st.busy == 0);
    let footer = row()
        .w_full()
        .px(16.0)
        .py(10.0)
        .justify_between()
        .items_center()
        .fill(t.card)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
        .child(secondary_button("Close", k, t, close_parity_overlay))
        .child(if can_apply {
            icon_primary_button(&icons::RELOAD, "Update & Restart", k, t, |st| {
                st.send_command(BackendCommand::ApplyUpdates {
                    confirm_warning: true,
                });
            })
        } else {
            row()
                .px(12.0)
                .py(6.0)
                .gap(5.5)
                .items_center()
                .radius(t.r_control)
                .fill(t.well)
                .border(1.0, t.hair)
                .child(icons::svg(&icons::RELOAD, 12.5, t.faint))
                .child(
                    text("Update & Restart")
                        .font(k.ty.small_medium)
                        .color(t.faint),
                )
        });

    let card = col()
        .w_full()
        .child(header)
        .child(
            col()
                .key("updates-scroll")
                .w_full()
                .h(420.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(body)
                .scroll_bar(k),
        )
        .child(footer);

    push_modal(
        overlays,
        "updates-modal",
        620.0,
        580.0,
        false,
        t,
        card,
        close_parity_overlay,
    );
}

