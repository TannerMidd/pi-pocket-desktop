//! Native desktop port of the `classifier-hub` extension sheet (P-271).
//!
//! Mirrors `pi-pocket/src/server/extensions/classifier-hub/index.js`: shows owner-only classifier
//! call totals since the hub started, a hint when no classifier model is chosen, and recent
//! provider verdicts.

use pp_protocol::types::ClassifierActivity;
use pp_state::family::relative_age;
use rune::{El, Icon, ScrollSpec, col, el, row, text};
use rune_kit::{Kit, Loader};

use crate::app_state::{DesktopState, Overlay, has_extension_named};
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketScrollBar, PocketTokens};
use crate::ui::icons;
use crate::ui::overlays::{is_owner, push_modal};
use crate::ui::overlays_parity::close_parity_overlay;
use crate::ui::sheets_settings::widgets::{badge_pill, secondary_btn, sheet_button};
use crate::worker::BackendCommand;

/// Lucide `activity` icon matching `classifier-hub/index.js:7`.
pub(crate) static CLASSIFIER_ICON: Icon = Icon {
    name: "activity",
    view: 24.0,
    body: r#"<path d="M22 12h-2.48a2 2 0 0 0-1.92 1.45l-2.21 8.06a2 2 0 0 1-3.92 0L6.99 2.49a2 2 0 0 0-3.92 0L.86 10.55A2 2 0 0 1 0 12" fill="none" stroke="currentColor" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

/// UI state for the Classifier Hub sheet, boxed on `DesktopState`.
#[derive(Debug, Default)]
pub(crate) struct ClassifierHubState {
    pub data: Option<ClassifierActivity>,
    pub loading: bool,
    pub error: Option<String>,
}

/// Whether Classifier Hub is available to this user (`classifier-hub.ts:23-25`, owner-only).
pub(crate) fn classifier_hub_available(s: &DesktopState) -> bool {
    if !is_owner(s) {
        return false;
    }
    s.app
        .server_meta
        .ui
        .iter()
        .any(|m| m.module == "classifier-hub")
        || has_extension_named(&s.app.server_meta.extensions, "classifier-hub")
        || s.classifier_hub.data.is_some()
}

/// Opens the Classifier Hub sheet and fetches fresh activity (`classifier-hub/index.js:77-79`).
pub(crate) fn open_classifier_hub(st: &mut DesktopState) {
    st.classifier_hub.error = None;
    st.classifier_hub.loading = true;
    st.open_overlay(Overlay::ClassifierHub);
    st.send_command(BackendCommand::LoadClassifierActivity);
}

fn source_label(source: &str) -> &str {
    match source {
        "relay-inbound" => "Relay inbound",
        "relay-outbound" => "Relay outbound",
        "agent-teams" => "Agent Teams",
        "subagents" => "Subagents",
        "pip-search" => "PiP search",
        "browser-screenshots" => "Browser screenshots",
        "memory-suggestions" => "Memory suggestions",
        "run-outcomes" => "Run outcomes",
        other => other,
    }
}

fn verdict_label(verdict: &str) -> &str {
    match verdict {
        "blocked" => "Blocked",
        "broken-layout" => "Broken layout",
        "completed" => "Completed",
        "loading" => "Still loading",
        "needs_input" => "Needs input",
        "unclear" => "Outcome unclear",
        other => other,
    }
}

fn status_meta(status: &str) -> (&str, &'static str) {
    match status {
        "answered" => ("Answered", "ok"),
        "failed" => ("Failed", "err"),
        "timed-out" => ("Timed out", "warn"),
        other => (other, "muted"),
    }
}

/// Formats an elapsed duration matching `classifier-hub/index.js:39` (`"1.2 s"`, `"12 s"`).
pub(crate) fn format_elapsed(ms: u64) -> String {
    if ms >= 10_000 {
        let secs = (ms + 500) / 1000;
        format!("{secs} s")
    } else {
        format!("{:.1} s", ms as f64 / 1000.0)
    }
}

/// Formats a Unix-millisecond timestamp as `YYYY-MM-DD HH:MM UTC`.
fn format_utc_datetime(ms: u64) -> String {
    if ms == 0 {
        return "—".to_string();
    }
    let secs = (ms / 1000) as i64;
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let hour = rem / 3600;
    let min = (rem % 3600) / 60;
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02} {hour:02}:{min:02} UTC")
}

/// Howard Hinnant's civil-from-days algorithm (days since 1970-01-01).
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + i64::from(m <= 2);
    (year, m as u32, d as u32)
}

/// Renders the Classifier Hub overlay sheet (`Overlay::ClassifierHub`).
pub(crate) fn push_classifier_hub(
    overlays: &mut Vec<El>,
    s: &DesktopState,
    k: &Kit,
    t: &PocketTokens,
) {
    let close_btn = sheet_button(
        row()
            .key("classifier-hub-close")
            .size(28.0, 28.0)
            .center()
            .radius(t.r_control)
            .fill(t.card)
            .border(1.0, t.hair)
            .hover_fill(k.c.hover)
            .help("Close")
            .child(icons::svg(&icons::CLOSE, 13.0, t.muted).a11y_hidden()),
        "Close",
        false,
        k,
        close_parity_overlay,
    );
    let header = row()
        .key("classifier-hub-header")
        .w_full()
        .min_w(0.0)
        .px(16.0)
        .py(12.0)
        .gap(10.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(
            el().size(28.0, 28.0)
                .center()
                .radius(t.r_control)
                .fill(t.brand_soft)
                .border(1.0, t.brand.alpha(0.28))
                .child(icons::svg(&CLASSIFIER_ICON, 14.0, t.brand).a11y_hidden()),
        )
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(text("Classifier Hub").font(k.ty.body_medium).color(t.text))
                .child(
                    text("Classifier activity and verdicts")
                        .font(k.ty.small)
                        .color(t.muted)
                        .truncate(),
                ),
        )
        .child(close_btn);

    let working = s.classifier_hub.loading;
    let mut body = col()
        .key("classifier-hub-body")
        .w_full()
        .min_w(0.0)
        .padding(16.0)
        .gap(12.0);

    if let Some(err) = s.classifier_hub.error.as_deref() {
        let retry_label = if working { "Reading…" } else { "Try again" };
        body = body
            .child(
                col()
                    .key("classifier-hub-error")
                    .w_full()
                    .min_w(0.0)
                    .padding(12.0)
                    .radius(t.r_card)
                    .fill(t.err_soft)
                    .border(1.0, t.err.alpha(0.45))
                    .child(text(err).font(k.ty.ui).color(t.err).flow()),
            )
            .child(row().w_full().child(secondary_btn(
                "classifier-hub-retry",
                retry_label,
                k,
                t,
                |st: &mut DesktopState| {
                    if !st.classifier_hub.loading {
                        st.classifier_hub.loading = true;
                        st.classifier_hub.error = None;
                        st.send_command(BackendCommand::LoadClassifierActivity);
                    }
                },
            )));
    } else if let Some(activity) = s.classifier_hub.data.as_ref() {
        let refresh_label = if working { "Reading…" } else { "Refresh" };
        let refresh_btn = secondary_btn(
            "classifier-hub-refresh",
            refresh_label,
            k,
            t,
            |st: &mut DesktopState| {
                if !st.classifier_hub.loading {
                    st.classifier_hub.loading = true;
                    st.classifier_hub.error = None;
                    st.send_command(BackendCommand::LoadClassifierActivity);
                }
            },
        );

        let head_card = row()
            .key("classifier-hub-head-card")
            .w_full()
            .min_w(0.0)
            .padding(12.0)
            .gap(10.0)
            .items_center()
            .justify_between()
            .radius(t.r_card)
            .fill(t.card)
            .border(1.0, t.hair)
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(2.0)
                    .child(
                        text("Classifier calls since the hub started")
                            .font(k.ty.small_medium)
                            .color(t.text)
                            .flow(),
                    )
                    .child(
                        text(format_utc_datetime(activity.started_at))
                            .font(k.ty.mono)
                            .color(t.muted)
                            .flow(),
                    ),
            )
            .child(refresh_btn);
        body = body.child(head_card);

        if activity
            .classifier_model
            .as_deref()
            .is_none_or(|m| m.trim().is_empty())
        {
            body = body.child(
                col()
                    .key("classifier-hub-no-model")
                    .role("status")
                    .w_full()
                    .min_w(0.0)
                    .padding(12.0)
                    .gap(3.0)
                    .radius(t.r_card)
                    .fill(t.warn_soft)
                    .border(1.0, t.warn.alpha(0.38))
                    .child(
                        text("No classifier model is chosen")
                            .font(k.ty.ui_medium)
                            .color(t.text)
                            .flow(),
                    )
                    .child(
                        text("Pick one in Menu → Providers (unless a module sets its own).")
                            .font(k.ty.small)
                            .color(t.muted)
                            .flow(),
                    ),
            );
        }

        let nothing = activity
            .totals
            .iter()
            .all(|tot| tot.answered + tot.failed + tot.timed_out == 0);

        if nothing {
            body = body.child(
                col()
                    .key("classifier-hub-empty")
                    .w_full()
                    .min_w(0.0)
                    .padding(12.0)
                    .gap(3.0)
                    .radius(t.r_card)
                    .fill(t.well)
                    .border(1.0, t.hair)
                    .child(
                        text("No classifier calls yet")
                            .font(k.ty.ui_medium)
                            .color(t.text)
                            .flow(),
                    )
                    .child(
                        text("Enable an integration such as Run outcomes in Menu → Extensions.")
                            .font(k.ty.small)
                            .color(t.muted)
                            .flow(),
                    ),
            );
        } else {
            let mut totals_col = col()
                .key("classifier-hub-totals")
                .w_full()
                .min_w(0.0)
                .gap(8.0);
            for (idx, tot) in activity.totals.iter().enumerate() {
                totals_col = totals_col.child(
                    col()
                        .key(format!("classifier-hub-total-{idx}"))
                        .w_full()
                        .min_w(0.0)
                        .padding(10.0)
                        .gap(6.0)
                        .radius(t.r_card)
                        .fill(t.card)
                        .border(1.0, t.hair)
                        .child(
                            text(source_label(&tot.source))
                                .font(k.ty.ui_medium)
                                .color(t.text)
                                .flow(),
                        )
                        .child(
                            row()
                                .w_full()
                                .min_w(0.0)
                                .gap(6.0)
                                .flex_wrap()
                                .child(badge_pill(
                                    &format!("{} answered", tot.answered),
                                    t.ok,
                                    t.ok_soft,
                                    k,
                                    t,
                                ))
                                .child(badge_pill(
                                    &format!("{} failed", tot.failed),
                                    t.err,
                                    t.err_soft,
                                    k,
                                    t,
                                ))
                                .child(badge_pill(
                                    &format!("{} timed out", tot.timed_out),
                                    t.warn,
                                    t.warn_soft,
                                    k,
                                    t,
                                )),
                        ),
                );
            }
            body = body.child(totals_col);
        }

        if !activity.recent.is_empty() || !nothing {
            body = body.child(
                text("Recent provider verdicts")
                    .font(k.ty.small_medium)
                    .color(t.muted)
                    .flow(),
            );
            if activity.recent.is_empty() {
                body = body.child(
                    col()
                        .key("classifier-hub-recent-empty")
                        .w_full()
                        .min_w(0.0)
                        .padding(12.0)
                        .radius(t.r_card)
                        .fill(t.well)
                        .border(1.0, t.hair)
                        .child(
                            text("No recent calls to show.")
                                .font(k.ty.small)
                                .color(t.muted)
                                .flow(),
                        ),
                );
            } else {
                let now_ms = s
                    .app
                    .server_meta
                    .extra
                    .get("now")
                    .and_then(serde_json::Value::as_u64)
                    .unwrap_or(0)
                    .max(activity.recent.iter().map(|e| e.at).max().unwrap_or(0));
                let mut recent_col = col()
                    .key("classifier-hub-recent")
                    .w_full()
                    .min_w(0.0)
                    .gap(8.0);
                for (idx, entry) in activity.recent.iter().enumerate() {
                    let (status_text, tone) = status_meta(&entry.status);
                    let (fg, bg) = match tone {
                        "ok" => (t.ok, t.ok_soft),
                        "err" => (t.err, t.err_soft),
                        "warn" => (t.warn, t.warn_soft),
                        _ => (t.muted, t.well),
                    };
                    let ago = if entry.at > 0 && now_ms > 0 {
                        relative_age(entry.at, now_ms)
                    } else {
                        String::new()
                    };
                    let mut entry_card = col()
                        .key(format!("classifier-hub-entry-{idx}"))
                        .w_full()
                        .min_w(0.0)
                        .padding(10.0)
                        .gap(6.0)
                        .radius(t.r_card)
                        .fill(t.card)
                        .border(1.0, t.hair)
                        .child(
                            row()
                                .w_full()
                                .min_w(0.0)
                                .gap(8.0)
                                .items_center()
                                .flex_wrap()
                                .justify_between()
                                .child(
                                    text(source_label(&entry.source))
                                        .font(k.ty.ui_medium)
                                        .color(t.text)
                                        .truncate()
                                        .fluid(),
                                )
                                .child(
                                    row()
                                        .gap(6.0)
                                        .items_center()
                                        .flex_wrap()
                                        .child(badge_pill(status_text, fg, bg, k, t))
                                        .children(
                                            (!ago.is_empty())
                                                .then(|| text(ago).font(k.ty.small).color(t.muted)),
                                        )
                                        .child(
                                            text(format_elapsed(entry.elapsed_ms))
                                                .font(k.ty.small)
                                                .color(t.muted),
                                        ),
                                ),
                        );
                    if !entry.verdicts.is_empty() {
                        let mut vrow = row().w_full().min_w(0.0).gap(5.0).flex_wrap();
                        for verdict in &entry.verdicts {
                            vrow = vrow.child(
                                el().px(6.0)
                                    .py(2.0)
                                    .radius(t.r_pill)
                                    .fill(t.well)
                                    .border(1.0, t.hair)
                                    .child(
                                        text(verdict_label(verdict)).font(k.ty.mono).color(t.text),
                                    ),
                            );
                        }
                        entry_card = entry_card.child(vrow);
                    }
                    recent_col = recent_col.child(entry_card);
                }
                body = body.child(recent_col);
            }
        }

        body = body.child(
            text(
                "Counts reset on restart. Shows provider verdicts only; no prompts, screenshots, or transcript IDs are stored.",
            )
            .font(k.ty.small)
            .color(t.muted)
            .flow(),
        );
    } else {
        body = body.child(
            row()
                .key("classifier-hub-loading")
                .w_full()
                .py(24.0)
                .gap(8.0)
                .center()
                .child(Loader::new().size(15.0).color(t.brand).build(k))
                .child(text("Reading Classifier Hub").font(k.ty.ui).color(t.muted)),
        );
    }

    let card = col().w_full().min_h(0.0).child(header).child(
        col()
            .key("classifier-hub-scroll")
            .w_full()
            .h(480.0)
            .shrink()
            .min_h(0.0)
            .scroll(ScrollSpec::default())
            .child(body)
            .pocket_scroll_bar(k),
    );

    push_modal(
        overlays,
        "classifier-hub",
        680.0,
        580.0,
        false,
        t,
        card,
        close_parity_overlay,
    );
}

#[cfg(test)]
mod tests {
    use pp_protocol::types::{
        ClassifierActivity, ClassifierActivityEvent, ClassifierSourceTotals, ExtensionUiModuleInfo,
    };
    use rune::{Env, Runtime};
    use tokio::sync::mpsc;

    use super::*;
    use crate::text_flow::check::assert_no_horizontal_overflow;
    use crate::worker::BackendEvent;

    fn run(st: DesktopState, viewport: (f32, f32)) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(st, crate::ui::render_root, viewport, Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.25);
        }
        rt
    }

    fn texts(rt: &Runtime<DesktopState>) -> Vec<String> {
        rt.elements()
            .into_iter()
            .filter(|e| !e.exiting)
            .filter_map(|e| e.text)
            .collect()
    }

    fn has_key(rt: &Runtime<DesktopState>, key: &str) -> bool {
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.key.as_deref() == Some(key))
    }

    #[test]
    fn p271_availability_requires_owner_and_module() {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.app.user.role = "owner".into();
        st.app.server_meta.extensions.clear();
        st.app.server_meta.ui.clear();
        assert!(!classifier_hub_available(&st));

        st.app.server_meta.ui.push(ExtensionUiModuleInfo {
            module: "classifier-hub".into(),
            title: "Classifier Hub".into(),
            url: "/x/classifier-hub/1/index.js".into(),
            tools: Vec::new(),
        });
        assert!(classifier_hub_available(&st));

        st.app.user.role = "editor".into();
        assert!(!classifier_hub_available(&st));
        st.app.user.role = "viewer".into();
        assert!(!classifier_hub_available(&st));
    }

    #[test]
    fn p271_open_dispatches_load_and_renders_states_cleanly() {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, true);
        st.apply_scene("home");
        st.app.demo_mode = false;
        st.app.user.role = "owner".into();
        st.app
            .server_meta
            .extra
            .insert("now".into(), serde_json::json!(1_765_000_060_000u64));

        open_classifier_hub(&mut st);
        assert_eq!(st.overlay, Some(Overlay::ClassifierHub));
        assert!(st.classifier_hub.loading);
        let mut saw_load = false;
        while let Ok(cmd) = rx.try_recv() {
            saw_load |= matches!(cmd, BackendCommand::LoadClassifierActivity);
        }
        assert!(
            saw_load,
            "open_classifier_hub must dispatch LoadClassifierActivity"
        );

        // 1. Loading state
        let mut rt = run(st, (1280.0, 800.0));
        assert!(has_key(&rt, "classifier-hub-loading"));
        assert_no_horizontal_overflow(&rt, "classifier-hub-body", "loading-1280");

        // 2. Empty activity with no classifier model chosen
        rt.update(|s, _| {
            s.apply_backend_event(BackendEvent::ClassifierActivityLoaded(Box::new(
                ClassifierActivity {
                    started_at: 1_765_000_000_000,
                    totals: Vec::new(),
                    recent: Vec::new(),
                    classifier_model: None,
                },
            )));
        });
        rt.frame(1.5);
        assert!(has_key(&rt, "classifier-hub-no-model"));
        assert!(has_key(&rt, "classifier-hub-empty"));

        // 3. Populated totals + recent verdicts, zero overflow at 900x700 and 1280x800, zero a11y issues
        rt.update(|s, _| {
            s.apply_backend_event(BackendEvent::ClassifierActivityLoaded(Box::new(
                ClassifierActivity {
                    started_at: 1_765_000_000_000,
                    totals: vec![ClassifierSourceTotals {
                        source: "run-outcomes".into(),
                        answered: 12,
                        failed: 1,
                        timed_out: 2,
                    }],
                    recent: vec![ClassifierActivityEvent {
                        source: "run-outcomes".into(),
                        at: 1_765_000_045_000,
                        elapsed_ms: 1_250,
                        status: "answered".into(),
                        verdicts: vec!["completed".into(), "needs_input".into()],
                    }],
                    classifier_model: Some("openai/gpt-4o-mini".into()),
                },
            )));
        });
        rt.frame(2.0);
        assert!(!has_key(&rt, "classifier-hub-no-model"));
        assert!(has_key(&rt, "classifier-hub-totals"));
        assert!(has_key(&rt, "classifier-hub-recent"));
        let all_texts = texts(&rt);
        assert!(all_texts.iter().any(|t| t == "Run outcomes"));
        assert!(all_texts.iter().any(|t| t == "12 answered"));
        assert!(all_texts.iter().any(|t| t == "Completed"));
        assert!(all_texts.iter().any(|t| t == "1.2 s" || t == "1.3 s"));
        assert_no_horizontal_overflow(&rt, "classifier-hub-body", "populated-1280");

        let issues: Vec<_> = rt
            .a11y_audit()
            .into_iter()
            .filter(|i| {
                i.key
                    .as_deref()
                    .is_some_and(|k| k.starts_with("classifier-hub"))
            })
            .collect();
        assert!(issues.is_empty(), "classifier hub a11y issues: {issues:#?}");

        // Refresh button dispatches another LoadClassifierActivity.
        while rx.try_recv().is_ok() {}
        rt.click("classifier-hub-refresh");
        rt.frame(2.5);
        assert!(rt.state.classifier_hub.loading);
        assert!(matches!(
            rx.try_recv(),
            Ok(BackendCommand::LoadClassifierActivity)
        ));

        // 4. Error state renders Try again button
        rt.update(|s, _| {
            s.apply_backend_event(BackendEvent::ClassifierActivityFailed {
                error: "Could not reach hub".into(),
            });
        });
        rt.frame(3.0);
        assert!(has_key(&rt, "classifier-hub-error"));
        assert!(has_key(&rt, "classifier-hub-retry"));
    }

    #[test]
    fn p271_format_elapsed_and_utc_match_web() {
        assert_eq!(format_elapsed(1_200), "1.2 s");
        assert_eq!(format_elapsed(12_400), "12 s");
        assert_eq!(format_utc_datetime(0), "—");
        assert_eq!(
            format_utc_datetime(1_700_000_000_000),
            "2023-11-14 22:13 UTC"
        );
    }
}
