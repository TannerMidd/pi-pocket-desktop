use pp_protocol::types::{UsageProvider, UsageWindow};
use pp_state::AppAction;
use rune::{El, ScrollSpec, col, el, row, text};
use rune_kit::{Kit, TextInput};

use crate::app_state::DesktopState;
use crate::theme_kit::{PocketScrollBar, PocketTokens};
use crate::ui::icons;

use super::widgets::{modal_shell, modal_header, section_card, progress_bar, badge_pill, compact_btn, compact_icon_btn, danger_compact_icon_btn};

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
        .pocket_scroll_bar(k);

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

