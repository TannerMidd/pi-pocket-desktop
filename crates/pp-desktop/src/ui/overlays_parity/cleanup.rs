
use pp_protocol::types::ConversationId;
use pp_state::format_bytes;
use rune::{
    El, ScrollSpec, col,
    el, row, text,
};
use rune_kit::{Kit, ScrollBar};
use serde_json::Value;

use crate::app_state::DesktopState;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;
use crate::worker::BackendCommand;

use crate::ui::overlays::{
    badge_pill, push_modal,
    secondary_button,
};

use super::widgets::{empty_state_box, parity_modal_header, icon_secondary_button, icon_danger_button, pill_choice, summary_stat_tile};
use super::close_parity_overlay;

// ===========================================================================
// 11. Overlay::SessionCleanup (Clean up Archived Sessions)
// ===========================================================================

fn extract_cleanup_ids(sessions: &[Value]) -> Vec<ConversationId> {
    sessions
        .iter()
        .filter_map(|v| {
            v.get("id")
                .and_then(|id| {
                    id.as_u64()
                        .or_else(|| id.as_str().and_then(|s| s.parse::<u64>().ok()))
                })
        })
        .collect()
}

pub(super) fn push_session_cleanup(overlays: &mut Vec<El>, s: &DesktopState, k: &Kit, t: &PocketTokens) {
    let header = parity_modal_header(
        &icons::TRASH,
        t.err,
        "Clean up Archived Sessions",
        Some("Reclaim disk space and remove stale git worktrees."),
        t,
    );

    let age_days = s.cleanup_age_days;
    let age_options: &[(&str, u32)] = &[("Any", 0), ("7d", 7), ("30d", 30), ("90d", 90)];
    let mut age_row = row()
        .w_full()
        .px(16.0)
        .py(10.0)
        .gap(6.0)
        .items_center()
        .fill(t.card)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(text("Older than").font(k.ty.small_medium).color(t.muted));

    for &(lbl, days) in age_options {
        age_row = age_row.child(pill_choice(
            &format!("cleanup-age-{days}"),
            lbl,
            age_days == days,
            k,
            t,
            move |st| {
                st.cleanup_age_days = days;
                st.send_command(BackendCommand::CleanupPlan {
                    ids: None,
                    older_than_days: (days > 0).then_some(days),
                });
            },
        ));
    }

    let mut body = col().w_full().padding(16.0).gap(12.0);
    let mut planned_ids: Vec<ConversationId> = Vec::new();

    if let Some(plan) = s.cleanup_plan.as_ref() {
        planned_ids = extract_cleanup_ids(&plan.sessions);
        let sess_count = plan.sessions.len();
        let wt_count = plan
            .sessions
            .iter()
            .filter(|v| v.get("worktree").is_some_and(|w| !w.is_null()))
            .count();
        let total_bytes = plan
            .storage
            .get("totalBytes")
            .or_else(|| plan.storage.get("bytes"))
            .or_else(|| plan.storage.get("reclaimableBytes"))
            .and_then(Value::as_u64)
            .unwrap_or_else(|| {
                plan.sessions
                    .iter()
                    .filter_map(|v| v.get("bytes").and_then(Value::as_u64))
                    .sum()
            });

        // Summary metrics row
        body = body.child(
            row()
                .w_full()
                .gap(8.0)
                .child(summary_stat_tile("Sessions", &sess_count.to_string(), t.text, k, t))
                .child(summary_stat_tile("Worktrees", &wt_count.to_string(), t.link, k, t))
                .child(summary_stat_tile(
                    "Storage",
                    &format_bytes(total_bytes as f64),
                    t.warn,
                    k,
                    t,
                )),
        );

        if plan.sessions.is_empty() {
            body = body.child(empty_state_box(
                "Nothing to clean up",
                "No archived sessions match this age filter.",
                k,
                t,
            ));
        } else {
            let mut list = col().w_full().gap(5.0);
            for (idx, sess) in plan.sessions.iter().enumerate() {
                let sid = sess
                    .get("id")
                    .and_then(Value::as_u64)
                    .map(|n| format!("#{n}"))
                    .unwrap_or_default();
                let title = sess
                    .get("title")
                    .and_then(Value::as_str)
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or("New session");
                let bytes = sess.get("bytes").and_then(Value::as_u64).unwrap_or(0);
                let has_wt = sess.get("worktree").is_some_and(|w| !w.is_null());

                list = list.child(
                    row()
                        .key(format!("cleanup-sess-{idx}-{sid}"))
                        .w_full()
                        .px(10.0)
                        .py(7.0)
                        .gap(8.0)
                        .items_center()
                        .radius(t.r_row)
                        .fill(t.card)
                        .border(1.0, t.hair)
                        .child(text(sid).font(k.ty.mono).color(t.faint))
                        .child(
                            text(title)
                                .font(k.ty.small_medium)
                                .color(t.text)
                                .grow(1.0)
                                .min_w(0.0)
                                .truncate(),
                        )
                        .child(if has_wt {
                            badge_pill("worktree", t.link, t.well, k, t)
                        } else {
                            el()
                        })
                        .child(if bytes > 0 {
                            text(format_bytes(bytes as f64))
                                .font(k.ty.mono)
                                .color(t.muted)
                        } else {
                            el()
                        }),
                );
            }
            body = body.child(list);
        }
    } else {
        body = body.child(empty_state_box(
            "Loading cleanup plan…",
            "Scanning archived sessions and worktrees.",
            k,
            t,
        ));
    }

    // Live job progress bar
    if let Some(job) = s.cleanup_job.as_ref() {
        let state_str = job
            .get("status")
            .or_else(|| job.get("state"))
            .and_then(Value::as_str)
            .unwrap_or("running");
        let done = job.get("done").and_then(Value::as_u64).unwrap_or(0);
        let total = job.get("total").and_then(Value::as_u64).unwrap_or(0);
        let frac = if total > 0 {
            (done as f32 / total as f32).clamp(0.0, 1.0)
        } else if state_str.eq_ignore_ascii_case("done") {
            1.0
        } else {
            0.0
        };
        let progress_track = if frac <= 0.0 {
            el().w_full().h(6.0).radius(t.r_pill).fill(t.well)
        } else if frac >= 1.0 {
            el().w_full()
                .h(6.0)
                .radius(t.r_pill)
                .fill(t.ok)
        } else {
            row()
                .w_full()
                .h(6.0)
                .radius(t.r_pill)
                .fill(t.well)
                .clip_rounded(t.r_pill)
                .child(el().h_full().grow(frac).fill(t.brand))
                .child(el().h_full().grow(1.0 - frac))
        };

        body = body.child(
            col()
                .w_full()
                .padding(11.0)
                .gap(8.0)
                .radius(t.r_card)
                .fill(t.card)
                .border(1.0, t.brand.alpha(0.4))
                .child(
                    row()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .child(
                            text(format!("Cleanup job: {state_str} ({done}/{total})"))
                                .font(k.ty.small_medium)
                                .color(t.text),
                        )
                        .child(icon_secondary_button(
                            &icons::RELOAD,
                            "Refresh job",
                            k,
                            t,
                            |st| {
                                st.send_command(BackendCommand::CleanupJob);
                            },
                        )),
                )
                .child(progress_track),
        );
    }

    let ids_wt = planned_ids.clone();
    let ids_rm = planned_ids.clone();
    let has_targets = !planned_ids.is_empty();

    let footer = row()
        .w_full()
        .px(16.0)
        .py(10.0)
        .gap(8.0)
        .items_center()
        .justify_end()
        .fill(t.card)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
        .child(secondary_button("Close", k, t, close_parity_overlay))
        .child(if has_targets {
            icon_secondary_button(
                &icons::BRANCH,
                "Remove clean worktrees",
                k,
                t,
                move |st| {
                    st.send_command(BackendCommand::CleanupWorktrees {
                        ids: ids_wt.clone(),
                    });
                },
            )
        } else {
            el()
        })
        .child(if has_targets {
            icon_danger_button(
                &icons::TRASH,
                "Remove & clean up",
                k,
                t,
                move |st| {
                    st.send_command(BackendCommand::CleanupRemove {
                        ids: ids_rm.clone(),
                    });
                },
            )
        } else {
            el()
        });

    let card = col()
        .w_full()
        .child(header)
        .child(age_row)
        .child(
            col()
                .key("cleanup-scroll")
                .w_full()
                .h(380.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(body)
                .scroll_bar(k),
        )
        .child(footer);

    push_modal(
        overlays,
        "session-cleanup",
        620.0,
        590.0,
        false,
        t,
        card,
        close_parity_overlay,
    );
}

#[cfg(test)]
mod tests {
    use pp_protocol::types::CleanupPlanResponse;
    use rune::{Env, Runtime};
    use serde_json::json;

    use crate::app_state::{DesktopState, Overlay};

    #[test]
    fn t56_sd04_cleanup_untitled_session_shows_new_session() {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.cleanup_plan = Some(CleanupPlanResponse {
            sessions: vec![json!({
                "id": 42,
                "title": "",
                "bytes": 1024,
            })],
            storage: json!({ "totalBytes": 1024 }),
            job: None,
            auto_cleanup: None,
        });
        st.open_overlay(Overlay::SessionCleanup);

        let mut rt = Runtime::new(
            st,
            crate::ui::render_root,
            (1280.0, 800.0),
            Env::new(true, 1.0),
        );
        for step in 0..4 {
            rt.frame(f64::from(step) * 0.5);
        }
        let texts: Vec<String> = rt
            .elements()
            .into_iter()
            .filter(|e| !e.exiting)
            .filter_map(|e| e.text)
            .collect();
        assert!(
            texts.iter().any(|t| t == "New session"),
            "SD-04: cleanup list must show 'New session' for empty title, got {texts:?}"
        );
        assert!(
            !texts.iter().any(|t| t == "Untitled session"),
            "SD-04: cleanup list must not show 'Untitled session'"
        );
    }
}

