use std::collections::{HashMap, HashSet};

use pp_protocol::ConversationId;
use pp_protocol::types::{
    SpendPersonRow, SpendSessionRow, SpendSummary, SpendTeamRow, UsageProvider, UsageWindow,
};
use pp_state::AppAction;
use rune::{El, ScrollSpec, TextEdit, Tx, col, el, row, text};
use rune_kit::{Kit, TextInput};

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketScrollBar, PocketTokens};
use crate::ui::icons;
use crate::worker::BackendCommand;

use super::widgets::{
    badge_pill, compact_icon_btn, modal_header, modal_shell, progress_bar, section_card,
    sheet_button, sheet_toggle,
};

// ---------------------------------------------------------------------------
// 4. Usage & Spend Modal
// ---------------------------------------------------------------------------

/// Which person or session budget row is currently open for inline editing (P-172, X-16).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpendEditTarget {
    Person(String),
    Session(ConversationId),
}

/// UI state for the Spend & Budgets section (inline limit editor and expanded team cards).
#[derive(Debug, Default)]
pub struct UsageSpendUiState {
    pub editing: Option<SpendEditTarget>,
    pub saving: bool,
    pub error: Option<String>,
    pub expanded_teams: HashSet<ConversationId>,
}

impl UsageSpendUiState {
    pub fn begin_edit(
        &mut self,
        target: SpendEditTarget,
        current_budget: Option<f64>,
        edit: &mut TextEdit,
    ) {
        self.editing = Some(target);
        self.saving = false;
        self.error = None;
        *edit = match current_budget {
            Some(b) if b.is_finite() && b > 0.0 => TextEdit::new(format!("{b}")),
            _ => TextEdit::default(),
        };
    }

    pub fn cancel_edit(&mut self, edit: &mut TextEdit) {
        self.editing = None;
        self.saving = false;
        self.error = None;
        edit.clear();
    }

    pub fn on_save_succeeded(&mut self) {
        self.editing = None;
        self.saving = false;
        self.error = None;
    }

    pub fn on_save_failed(&mut self, error: String) {
        self.saving = false;
        self.error = Some(error);
    }

    pub fn toggle_team(&mut self, lead: ConversationId) {
        if !self.expanded_teams.remove(&lead) {
            self.expanded_teams.insert(lead);
        }
    }
}

fn parse_budget_draft(raw: &str) -> Result<f64, Option<&'static str>> {
    let trimmed = raw.trim().trim_start_matches('$').trim();
    if trimmed.is_empty() {
        return Err(None);
    }
    match trimmed.parse::<f64>() {
        Ok(val) if val.is_finite() && val > 0.0 && val <= 1_000_000.0 => {
            Ok((val * 100.0).round() / 100.0)
        }
        Ok(val) if val.is_finite() && val > 1_000_000.0 => Err(Some("At most $1,000,000")),
        _ => Err(Some("More than $0")),
    }
}

fn submit_spend_budget(st: &mut DesktopState, target: SpendEditTarget, budget: Option<f64>) {
    if st.usage_spend_ui.saving {
        return;
    }
    st.usage_spend_ui.error = None;
    let has_worker = !st.app.demo_mode && st.cmd_tx.is_some();
    if has_worker {
        st.usage_spend_ui.saving = true;
    } else {
        st.usage_spend_ui.editing = None;
        st.budget_edit.clear();
    }
    match target {
        SpendEditTarget::Person(person) => {
            st.send_command(BackendCommand::SetPersonBudget { person, budget });
        }
        SpendEditTarget::Session(session) => {
            st.dispatch(AppAction::SetSessionBudget { session, budget });
        }
    }
}

fn spend_limit_label_and_color(
    spent: f64,
    budget: Option<f64>,
    t: &PocketTokens,
) -> (String, rune::Color) {
    match budget {
        Some(b) if b > 0.0 => {
            let color = if spent >= b {
                t.err
            } else if spent >= b * 0.8 {
                t.warn
            } else {
                t.muted
            };
            (format!("limit ${b:.2}"), color)
        }
        _ => ("no limit".to_string(), t.muted),
    }
}

fn spend_amount_color(spent: f64, budget: Option<f64>, t: &PocketTokens) -> rune::Color {
    match budget {
        Some(b) if b > 0.0 && spent >= b => t.err,
        Some(b) if b > 0.0 && spent >= b * 0.8 => t.warn,
        _ => t.text,
    }
}

fn spend_usage_bar(spent: f64, budget: Option<f64>, group_max: f64, t: &PocketTokens) -> El {
    let denom = budget
        .filter(|b| *b > 0.0)
        .unwrap_or_else(|| group_max.max(1.0));
    let frac = (spent / denom).clamp(0.0, 1.0) as f32;
    let color = match budget {
        Some(b) if b > 0.0 && spent >= b => t.err,
        Some(b) if b > 0.0 && spent >= b * 0.8 => t.warn,
        Some(_) => t.ok,
        None => t.brand,
    };
    progress_bar(frac, 4.0, color, t)
}

fn edit_limit_btn(
    key: String,
    a11y_label: String,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let body = row()
        .key(key)
        .px(9.0)
        .py(4.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .hover_fill(k.c.hover)
        .child(text("Edit").font(k.ty.small_medium).color(t.text));
    sheet_button(body, a11y_label, false, k, on_press)
}

fn inline_primary_btn(
    key: String,
    label: &str,
    disabled: bool,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let body = row()
        .key(key)
        .px(10.0)
        .py(4.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.brand_fill)
        .child(text(label).font(k.ty.small_medium).color(t.brand_fill_ink));
    sheet_button(body, label, disabled, k, on_press)
}

fn inline_danger_btn(
    key: String,
    label: &str,
    disabled: bool,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let mut body = row()
        .key(key)
        .px(9.0)
        .py(4.0)
        .gap(5.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.err_soft)
        .border(1.0, t.err.alpha(0.42))
        .child(icons::svg(&icons::TRASH, 12.5, t.err).a11y_hidden())
        .child(text(label).font(k.ty.small_medium).color(t.err));
    if !disabled {
        body = body.hover_fill(t.err.alpha(0.22));
    }
    sheet_button(body, label, disabled, k, on_press)
}

fn inline_secondary_btn(
    key: String,
    label: &str,
    disabled: bool,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let mut body = row()
        .key(key)
        .px(9.0)
        .py(4.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .child(text(label).font(k.ty.small_medium).color(t.text));
    if !disabled {
        body = body.hover_fill(k.c.hover);
    }
    sheet_button(body, label, disabled, k, on_press)
}

fn render_spend_limit_editor(
    s: &DesktopState,
    key_suffix: &str,
    target: SpendEditTarget,
    current_budget: Option<f64>,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let parsed = parse_budget_draft(&s.budget_edit.text);
    let saving = s.usage_spend_ui.saving;
    let save_disabled = saving || parsed.is_err();

    let submit_target = target.clone();
    let save_target = target.clone();
    let clear_target = target;

    let input_wrap = el()
        .key(format!("spend-limit-input-{key_suffix}"))
        .w(108.0)
        .child(
            TextInput::new(&s.budget_edit)
                .placeholder("0.00")
                .width(None)
                .autofocus()
                .on_edit(|st: &mut DesktopState| &mut st.budget_edit)
                .on_submit(move |st: &mut DesktopState, _tx: &mut Tx| {
                    if let Ok(val) = parse_budget_draft(&st.budget_edit.text) {
                        submit_spend_budget(st, submit_target.clone(), Some(val));
                    }
                })
                .build(k),
        );

    let save_btn = inline_primary_btn(
        format!("spend-limit-save-{key_suffix}"),
        if saving { "Saving…" } else { "Save" },
        save_disabled,
        k,
        t,
        move |st: &mut DesktopState| {
            if let Ok(val) = parse_budget_draft(&st.budget_edit.text) {
                submit_spend_budget(st, save_target.clone(), Some(val));
            }
        },
    );

    let mut controls = row()
        .key("controls")
        .w_full()
        .min_w(0.0)
        .gap(6.0)
        .items_center()
        .flex_wrap()
        .child(text("$").key("dollar").font(k.ty.small_medium).color(t.muted))
        .child(input_wrap)
        .child(save_btn);

    if current_budget.is_some() {
        controls = controls.child(inline_danger_btn(
            format!("spend-limit-clear-{key_suffix}"),
            "Clear",
            saving,
            k,
            t,
            move |st: &mut DesktopState| {
                submit_spend_budget(st, clear_target.clone(), None);
            },
        ));
    }

    controls = controls.child(inline_secondary_btn(
        format!("spend-limit-cancel-{key_suffix}"),
        "Cancel",
        saving,
        k,
        t,
        |st: &mut DesktopState| {
            st.usage_spend_ui.cancel_edit(&mut st.budget_edit);
        },
    ));

    let mut box_col = col()
        .key(format!("spend-limit-editor-{key_suffix}"))
        .w_full()
        .min_w(0.0)
        .pt(6.0)
        .gap(4.0)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
        .child(controls);

    if let Err(Some(validation_msg)) = parsed {
        box_col = box_col.child(
            text(validation_msg)
                .key("validation")
                .font(k.ty.small)
                .color(t.warn)
                .wrap(),
        );
    }

    if let Some(err) = &s.usage_spend_ui.error {
        box_col = box_col.child(
            text(err)
                .key("error")
                .font(k.ty.small)
                .color(t.err)
                .wrap(),
        );
    }

    box_col
}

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
        render_spend_section(s, spend, k, &t)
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
        "Track session, team, and collaborator API costs and enforce spend limits.",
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

fn render_spend_section(s: &DesktopState, spend: &SpendSummary, k: &Kit, t: &PocketTokens) -> El {
    let is_owner = s.app.user.role.eq_ignore_ascii_case("owner");

    let mut counts = row().gap(6.0).items_center().flex_wrap();
    if !spend.teams.is_empty() {
        counts = counts.child(badge_pill(
            &format!(
                "{} {}",
                spend.teams.len(),
                if spend.teams.len() == 1 {
                    "team"
                } else {
                    "teams"
                }
            ),
            t.muted,
            t.card,
            k,
            t,
        ));
    }
    counts = counts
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
            t,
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
            t,
        ));

    let mut stack = col().key("spend-section-stack").w_full().min_w(0.0).gap(12.0);

    if let Some(total_spent) = spend.total {
        let total_banner = row()
            .key("spend-summary-banner")
            .w_full()
            .min_w(0.0)
            .px(12.0)
            .py(10.0)
            .gap(12.0)
            .items_center()
            .justify_between()
            .flex_wrap()
            .radius(t.r_row)
            .fill(t.well)
            .border(1.0, t.hair_strong)
            .child(
                col()
                    .min_w(0.0)
                    .gap(2.0)
                    .child(
                        text("Total Recorded Spend")
                            .font(k.ty.small_medium)
                            .color(t.muted),
                    )
                    .child(
                        text(format!("${total_spent:.2}"))
                            .font(k.ty.body_medium)
                            .color(t.text),
                    ),
            )
            .child(counts);
        stack = stack.child(total_banner);
    } else {
        stack = stack.child(counts.key("spend-summary-banner"));
    }

    stack = stack.child(
        text(
            "Billed to whoever requested the work. Past a limit, active runs stop, new messages are refused, and reports wait until the limit is raised.",
        )
        .key("spend-policy-note")
        .font(k.ty.small)
        .color(t.muted)
        .wrap(),
    );

    // 1. People (matches web/sheets/spend.js:284-301)
    let people_max = spend
        .people
        .iter()
        .map(|p| p.spent)
        .fold(1.0_f64, f64::max);
    let mut people_col = col()
        .key("spend-people-group")
        .w_full()
        .min_w(0.0)
        .gap(6.0)
        .child(text("People").key("heading").font(k.ty.small_medium).color(t.muted));
    if spend.people.is_empty() {
        people_col = people_col.child(
            text("No per-person spend breakdown available.")
                .key("empty")
                .font(k.ty.small)
                .color(t.faint),
        );
    } else {
        for person in &spend.people {
            people_col = people_col.child(render_person_spend_row(
                s, person, people_max, is_owner, k, t,
            ));
        }
    }
    stack = stack.child(people_col);

    // 2. Teams & Other sessions (matches web/sheets/spend.js:192-241)
    let member_ids: HashSet<ConversationId> = spend
        .teams
        .iter()
        .flat_map(|team| team.members.iter().map(|m| m.id))
        .collect();
    let budgets: HashMap<ConversationId, f64> = spend
        .sessions
        .iter()
        .filter_map(|sess| sess.budget.map(|b| (sess.id, b)))
        .collect();
    let single: Vec<&SpendSessionRow> = spend
        .sessions
        .iter()
        .filter(|sess| !member_ids.contains(&sess.id))
        .collect();
    let session_max = spend
        .sessions
        .iter()
        .map(|sess| sess.spent)
        .chain(spend.teams.iter().map(|team| team.spent))
        .fold(1.0_f64, f64::max);

    if !spend.teams.is_empty() {
        let mut teams_col = col()
            .key("spend-teams-group")
            .w_full()
            .min_w(0.0)
            .gap(6.0)
            .child(text("Teams").key("heading").font(k.ty.small_medium).color(t.muted))
            .child(
                text("Includes visible subagents. The lead's limit applies to the whole team.")
                    .key("sub")
                    .font(k.ty.small)
                    .color(t.faint)
                    .wrap(),
            );
        for team in &spend.teams {
            teams_col = teams_col.child(render_team_spend_card(
                s,
                spend,
                team,
                &budgets,
                session_max,
                is_owner,
                k,
                t,
            ));
        }
        stack = stack.child(teams_col);
    }

    if !single.is_empty() || spend.teams.is_empty() {
        let heading = if spend.teams.is_empty() {
            "Sessions"
        } else {
            "Other sessions"
        };
        let mut sessions_col = col()
            .key("spend-sessions-group")
            .w_full()
            .min_w(0.0)
            .gap(6.0)
            .child(text(heading).key("heading").font(k.ty.small_medium).color(t.muted));
        if single.is_empty() {
            sessions_col = sessions_col.child(
                text("No sessions yet.")
                    .key("empty")
                    .font(k.ty.small)
                    .color(t.faint),
            );
        } else {
            for sess in single {
                sessions_col = sessions_col.child(render_session_spend_row(
                    s,
                    sess.id,
                    &sess.title,
                    sess.spent,
                    sess.budget,
                    session_max,
                    false,
                    is_owner,
                    format!("spend-sess-row-{}", sess.id),
                    k,
                    t,
                ));
            }
        }
        stack = stack.child(sessions_col);
    }

    stack
}

fn render_person_spend_row(
    s: &DesktopState,
    person: &SpendPersonRow,
    people_max: f64,
    is_owner: bool,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let display_name = if person.name.trim().is_empty() {
        person.id.as_str()
    } else {
        person.name.as_str()
    };
    let can_edit = is_owner && person.id != s.app.user.id;
    let target = SpendEditTarget::Person(person.id.clone());
    let is_editing = can_edit && s.usage_spend_ui.editing.as_ref() == Some(&target);
    let (limit_label, limit_color) = spend_limit_label_and_color(person.spent, person.budget, t);
    let amount_color = spend_amount_color(person.spent, person.budget, t);

    let mut top_row = row()
        .key("header")
        .w_full()
        .min_w(0.0)
        .gap(8.0)
        .items_center()
        .child(
            text(display_name)
                .key("name")
                .font(k.ty.ui_compact)
                .color(t.text)
                .grow(1.0)
                .min_w(0.0)
                .truncate(),
        )
        .child(
            text(format!("${:.2}", person.spent))
                .key("amount")
                .font(k.ty.mono)
                .color(amount_color),
        );

    if !is_editing {
        top_row = top_row.child(
            text(limit_label)
                .key("limit")
                .font(k.ty.small)
                .color(limit_color),
        );
        if can_edit {
            let pid = person.id.clone();
            let current = person.budget;
            top_row = top_row.child(edit_limit_btn(
                format!("spend-person-edit-{}", person.id),
                format!("Edit limit for {display_name}"),
                k,
                t,
                move |st: &mut DesktopState| {
                    st.usage_spend_ui.begin_edit(
                        SpendEditTarget::Person(pid.clone()),
                        current,
                        &mut st.budget_edit,
                    );
                },
            ));
        }
    }

    let mut card = col()
        .key(format!("spend-person-row-{}", person.id))
        .w_full()
        .min_w(0.0)
        .px(10.0)
        .py(8.0)
        .gap(5.0)
        .radius(t.r_row)
        .fill(t.well)
        .border(1.0, t.hair)
        .child(top_row)
        .child(spend_usage_bar(person.spent, person.budget, people_max, t).key("bar"));

    if is_editing {
        card = card.child(render_spend_limit_editor(
            s,
            &format!("person-{}", person.id),
            target,
            person.budget,
            k,
            t,
        ));
    }

    card
}

#[allow(clippy::too_many_arguments)]
fn render_team_spend_card(
    s: &DesktopState,
    spend: &SpendSummary,
    team: &SpendTeamRow,
    budgets: &HashMap<ConversationId, f64>,
    session_max: f64,
    is_owner: bool,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let lead_id = team.lead;
    let team_title = team
        .members
        .first()
        .map(|m| m.title.as_str())
        .filter(|title| !title.trim().is_empty())
        .or_else(|| {
            spend
                .sessions
                .iter()
                .find(|sess| sess.id == lead_id)
                .map(|sess| sess.title.as_str())
                .filter(|title| !title.trim().is_empty())
        })
        .map(str::to_string)
        .unwrap_or_else(|| format!("Session #{lead_id}"));
    let count_label = format!(
        "{} {}",
        team.members.len(),
        if team.members.len() == 1 {
            "session"
        } else {
            "sessions"
        }
    );
    let team_budget = budgets.get(&lead_id).copied();
    let is_open = s.usage_spend_ui.expanded_teams.contains(&lead_id);
    let target = SpendEditTarget::Session(lead_id);
    let is_editing = is_owner && s.usage_spend_ui.editing.as_ref() == Some(&target);
    let (limit_label, limit_color) = spend_limit_label_and_color(team.spent, team_budget, t);
    let amount_color = spend_amount_color(team.spent, team_budget, t);

    let toggle_label = format!("Team total · {team_title} ({count_label})");
    let toggle_body = row()
        .key(format!("spend-team-toggle-{lead_id}"))
        .w_full()
        .min_w(0.0)
        .gap(6.0)
        .py(2.0)
        .px(4.0)
        .items_center()
        .radius(t.r_row)
        .hover_fill(k.c.hover)
        .child(
            icons::svg(
                if is_open {
                    &icons::CHEVRON_DOWN
                } else {
                    &icons::CHEVRON_RIGHT
                },
                13.0,
                t.muted,
            )
            .a11y_hidden(),
        )
        .child(
            text(format!("Team total · {team_title}"))
                .font(k.ty.ui_compact)
                .color(t.text)
                .grow(1.0)
                .min_w(0.0)
                .truncate(),
        )
        .child(
            text(&count_label)
                .font(k.ty.small)
                .color(t.muted)
                .a11y_hidden(),
        );
    let toggle_btn = el().key("toggle-wrap").grow(1.0).min_w(0.0).child(sheet_toggle(
        toggle_body,
        toggle_label,
        None,
        is_open,
        k,
        move |st: &mut DesktopState| {
            st.usage_spend_ui.toggle_team(lead_id);
        },
    ));

    let mut header_row = row()
        .key("header")
        .w_full()
        .min_w(0.0)
        .gap(8.0)
        .items_center()
        .child(toggle_btn)
        .child(
            text(format!("${:.2}", team.spent))
                .key("amount")
                .font(k.ty.mono)
                .color(amount_color),
        );

    if !is_editing {
        header_row = header_row.child(
            text(limit_label)
                .key("limit")
                .font(k.ty.small)
                .color(limit_color),
        );
        if is_owner {
            header_row = header_row.child(edit_limit_btn(
                format!("spend-team-edit-{lead_id}"),
                format!("Edit team limit for {team_title}"),
                k,
                t,
                move |st: &mut DesktopState| {
                    st.usage_spend_ui.begin_edit(
                        SpendEditTarget::Session(lead_id),
                        team_budget,
                        &mut st.budget_edit,
                    );
                },
            ));
        }
    }

    let mut card = col()
        .key(format!("spend-team-card-{lead_id}"))
        .w_full()
        .min_w(0.0)
        .px(10.0)
        .py(8.0)
        .gap(5.0)
        .radius(t.r_row)
        .fill(t.well)
        .border(1.0, t.hair)
        .child(header_row)
        .child(spend_usage_bar(team.spent, team_budget, session_max, t).key("bar"));

    if is_editing {
        card = card.child(render_spend_limit_editor(
            s,
            &format!("sess-{lead_id}"),
            target,
            team_budget,
            k,
            t,
        ));
    }

    if is_open {
        let mut members_col = col()
            .key(format!("spend-team-members-{lead_id}"))
            .w_full()
            .min_w(0.0)
            .pt(6.0)
            .pl(14.0)
            .gap(5.0)
            .border_sides([1.0, 0.0, 0.0, 0.0], t.hair);
        for member in &team.members {
            let is_lead = member.id == lead_id;
            let member_budget = if is_lead {
                None
            } else {
                budgets.get(&member.id).copied()
            };
            members_col = members_col.child(render_session_spend_row(
                s,
                member.id,
                &member.title,
                member.spent,
                member_budget,
                session_max,
                is_lead,
                is_owner,
                format!("spend-team-member-{lead_id}-{}", member.id),
                k,
                t,
            ));
        }
        card = card.child(members_col);
    }

    card
}

#[allow(clippy::too_many_arguments)]
fn render_session_spend_row(
    s: &DesktopState,
    sid: ConversationId,
    raw_title: &str,
    spent: f64,
    budget: Option<f64>,
    session_max: f64,
    is_team_lead: bool,
    is_owner: bool,
    row_key: String,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let title = if raw_title.trim().is_empty() {
        format!("Session #{sid}")
    } else {
        raw_title.to_string()
    };
    let can_edit = is_owner && !is_team_lead;
    let target = SpendEditTarget::Session(sid);
    let is_editing = can_edit && s.usage_spend_ui.editing.as_ref() == Some(&target);
    let (limit_label, limit_color) = spend_limit_label_and_color(spent, budget, t);
    let amount_color = spend_amount_color(spent, budget, t);

    let mut top_row = row()
        .key("header")
        .w_full()
        .min_w(0.0)
        .gap(8.0)
        .items_center()
        .child(
            text(&title)
                .key("title")
                .font(k.ty.ui_compact)
                .color(t.text)
                .grow(1.0)
                .min_w(0.0)
                .truncate(),
        )
        .child(
            text(format!("${spent:.2}"))
                .key("amount")
                .font(k.ty.mono)
                .color(amount_color),
        );

    if is_team_lead {
        top_row = top_row.child(text("Team lead").key("lead-tag").font(k.ty.small).color(t.muted));
    } else if !is_editing {
        top_row = top_row.child(
            text(limit_label)
                .key("limit")
                .font(k.ty.small)
                .color(limit_color),
        );
        if can_edit {
            top_row = top_row.child(edit_limit_btn(
                format!("spend-sess-edit-{sid}"),
                format!("Edit limit for {title}"),
                k,
                t,
                move |st: &mut DesktopState| {
                    st.usage_spend_ui.begin_edit(
                        SpendEditTarget::Session(sid),
                        budget,
                        &mut st.budget_edit,
                    );
                },
            ));
        }
    }

    let mut card = col()
        .key(row_key)
        .w_full()
        .min_w(0.0)
        .px(10.0)
        .py(7.0)
        .gap(5.0)
        .radius(t.r_row)
        .fill(if is_team_lead { t.card } else { t.well })
        .border(1.0, t.hair)
        .child(top_row)
        .child(spend_usage_bar(spent, budget, session_max, t).key("bar"));

    if is_editing {
        card = card.child(render_spend_limit_editor(
            s,
            &format!("sess-{sid}"),
            target,
            budget,
            k,
            t,
        ));
    }

    card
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
        .child(
            text(&prov.name)
                .font(k.ty.ui_medium)
                .color(t.text)
                .fluid()
                .truncate(),
        );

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
        .min_w(0.0)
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

    let right_text = match (
        win.left,
        win.detail.as_deref().filter(|d| !d.trim().is_empty()),
    ) {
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
        .child(
            text(title)
                .font(k.ty.small_medium)
                .color(t.body)
                .fluid()
                .truncate(),
        );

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
                .min_w(0.0)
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

#[cfg(test)]
mod b212e_tests {
    use pp_protocol::types::{ServerEvent, SpendSummary};
    use pp_state::ActiveModal;
    use rune::{A11yAuditRule, Color, Env, Key, KeyEvent, Mods, PaintCommand, Runtime};
    use serde_json::json;
    use tokio::sync::mpsc;

    use super::*;
    use crate::app_state::DesktopState;
    use crate::text_flow::check::assert_no_horizontal_overflow;
    use crate::theme_kit::build_kit_cached_for_state;
    use crate::worker::{BackendCommand, BackendEvent};

    fn collect_texts(rt: &Runtime<DesktopState>) -> Vec<String> {
        rt.elements()
            .into_iter()
            .filter(|e| !e.exiting)
            .filter_map(|e| e.text)
            .collect()
    }

    fn find_el(rt: &Runtime<DesktopState>, key: &str) -> rune::ElementInfo {
        rt.elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("expected element with key `{key}`"))
    }

    fn scroll_into_view(rt: &mut Runtime<DesktopState>, key: &str, clock: &mut f64) {
        let viewport = find_el(rt, "usage-spend-scroll").rect;
        let (cx, cy) = (viewport[0] + viewport[2] * 0.5, viewport[1] + viewport[3] * 0.5);
        for _ in 0..20 {
            let r = find_el(rt, key).rect;
            if r[1] >= viewport[1] + 4.0 && r[1] + r[3] <= viewport[1] + viewport[3] - 4.0 {
                break;
            }
            let delta = if r[1] + r[3] > viewport[1] + viewport[3] - 4.0 {
                -180.0
            } else {
                180.0
            };
            rt.wheel(cx, cy, delta);
            *clock += 0.1;
            rt.frame(*clock);
        }
        for _ in 0..3 {
            *clock += 0.1;
            rt.frame(*clock);
        }
    }

    fn click_key(rt: &mut Runtime<DesktopState>, key: &str, clock: &mut f64) {
        scroll_into_view(rt, key, clock);
        rt.click(key);
        *clock += 0.1;
        rt.frame(*clock);
        *clock += 0.1;
        rt.frame(*clock);
    }

    fn key_press(rt: &mut Runtime<DesktopState>, key: Key, clock: &mut f64) {
        rt.key(KeyEvent {
            key,
            mods: Mods::NONE,
        });
        *clock += 0.05;
        rt.frame(*clock);
    }

    fn color_close(a: Color, b: Color) -> bool {
        (a.r - b.r).abs() < 1e-3
            && (a.g - b.g).abs() < 1e-3
            && (a.b - b.b).abs() < 1e-3
            && (a.a - b.a).abs() < 1e-3
    }

    fn has_kit_focus_ring(
        rt: &mut Runtime<DesktopState>,
        clock: f64,
        ring_color: Color,
    ) -> bool {
        let snap = rt.frame_snapshot(clock);
        snap.snapshot.commands.iter().any(|cmd| {
            matches!(
                cmd,
                PaintCommand::Outline {
                    width,
                    offset,
                    color,
                    ..
                } if (*width - 2.0).abs() < 0.05
                    && (*offset - 2.0).abs() < 0.05
                    && color_close(*color, ring_color)
            )
        })
    }

    fn seeded_spend_summary() -> SpendSummary {
        serde_json::from_value(json!({
            "total": 0.77,
            "sessions": [
                {
                    "id": 1,
                    "title": "Pi Pocket Polish Audit & Layout Stress",
                    "spent": 0.59,
                    "budget": 5.0
                },
                {
                    "id": 2,
                    "title": "Linked: Security Header Audit",
                    "spent": 0.0
                },
                {
                    "id": 3,
                    "title": "Rune Text Wrapping Investigation",
                    "spent": 0.14
                },
                {
                    "id": 4,
                    "title": "Billing Webhook Retry Worker",
                    "spent": 0.04,
                    "budget": 2.5
                }
            ],
            "teams": [
                {
                    "lead": 1,
                    "spent": 0.59,
                    "members": [
                        {
                            "id": 1,
                            "title": "Pi Pocket Polish Audit & Layout Stress",
                            "spent": 0.59
                        },
                        {
                            "id": 2,
                            "title": "Linked: Security Header Audit",
                            "spent": 0.0
                        }
                    ]
                }
            ],
            "people": [
                { "id": "u-owner", "name": "Owner", "spent": 0.77 },
                { "id": "u-alex", "name": "Alex Rivera", "spent": 0.12, "budget": 12.0 },
                { "id": "u-sam", "name": "Sam Patel", "spent": 0.0 }
            ]
        }))
        .expect("seeded SpendSummary JSON")
    }

    fn run_usage(
        role: &str,
        user_id: &str,
        size: (f32, f32),
    ) -> (Runtime<DesktopState>, mpsc::UnboundedReceiver<BackendCommand>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, false);
        st.app.user.id = user_id.to_string();
        st.app.user.role = role.to_string();
        st.app.spend_summary = Some(seeded_spend_summary());
        st.app.active_modal = Some(ActiveModal::UsageSpend);
        let mut rt = Runtime::new(st, crate::ui::render_root, size, Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.25);
        }
        (rt, rx)
    }

    #[test]
    fn b212e_p172_owner_sees_edit_on_person_rows_and_viewer_does_not() {
        let (owner_rt, _rx) = run_usage("owner", "u-owner", (1280.0, 800.0));
        let owner_texts = collect_texts(&owner_rt);
        assert!(
            owner_texts.iter().any(|t| t == "no limit"),
            "P-172: expected 'no limit' on person rows without a budget; got {owner_texts:?}"
        );
        assert!(
            owner_texts.iter().any(|t| t == "limit $12.00"),
            "P-172: expected 'limit $12.00' on person row with budget; got {owner_texts:?}"
        );
        assert!(
            owner_rt
                .elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("spend-person-edit-u-alex")),
            "P-172: owner must see Edit button on non-owner person row"
        );
        assert!(
            owner_rt
                .elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("spend-person-edit-u-sam")),
            "P-172: owner must see Edit button on viewer person row"
        );
        assert!(
            !owner_rt
                .elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("spend-person-edit-u-owner")),
            "P-172: owner must not see Edit button on their own row"
        );

        let (viewer_rt, _rx2) = run_usage("viewer", "u-sam", (1280.0, 800.0));
        assert!(
            !viewer_rt.elements().iter().any(|e| {
                !e.exiting
                    && e.key.as_deref().is_some_and(|k| {
                        k.starts_with("spend-person-edit-")
                            || k.starts_with("spend-sess-edit-")
                            || k.starts_with("spend-team-edit-")
                    })
            }),
            "P-172: viewer must not see Edit buttons on person, team, or session rows"
        );
    }

    #[test]
    fn b212e_p172_person_edit_save_clear_and_cancel_dispatch_commands() {
        let (mut rt, mut rx) = run_usage("owner", "u-owner", (1280.0, 800.0));
        while rx.try_recv().is_ok() {}
        let mut clock = 1.0;

        // Open editor for Alex Rivera (existing budget 12.0 -> prefilled "12")
        click_key(&mut rt, "spend-person-edit-u-alex", &mut clock);
        assert_eq!(rt.state.budget_edit.text, "12");
        assert!(
            rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("spend-limit-save-person-u-alex")),
            "P-172: Save button must appear when editing person limit"
        );
        assert!(
            rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("spend-limit-clear-person-u-alex")),
            "P-172: Clear button must appear when editing a person who has a budget"
        );

        // Invalid input disables Save and shows "More than $0"
        rt.update(|st, _| *st.budget_edit = TextEdit::new("0"));
        clock += 0.1;
        rt.frame(clock);
        assert!(
            collect_texts(&rt).iter().any(|t| t == "More than $0"),
            "P-172: non-positive budget should show 'More than $0'"
        );
        click_key(&mut rt, "spend-limit-save-person-u-alex", &mut clock);
        assert!(
            rx.try_recv().is_err(),
            "P-172: disabled Save must not dispatch a command"
        );

        // Valid input dispatches SetPersonBudget { person: "u-alex", budget: Some(25.5) }
        rt.update(|st, _| *st.budget_edit = TextEdit::new("25.50"));
        clock += 0.1;
        rt.frame(clock);
        click_key(&mut rt, "spend-limit-save-person-u-alex", &mut clock);
        match rx.try_recv().expect("expected SetPersonBudget command") {
            BackendCommand::SetPersonBudget { person, budget } => {
                assert_eq!(person, "u-alex");
                assert_eq!(budget, Some(25.5));
            }
            other => panic!("expected SetPersonBudget, got {other:?}"),
        }

        // Simulate failure -> inline error shown, editor stays open
        rt.update(|st, _| {
            st.apply_backend_event(BackendEvent::SpendBudgetFailed {
                error: "Only the owner can do that".to_string(),
            });
        });
        clock += 0.1;
        rt.frame(clock);
        assert!(!rt.state.usage_spend_ui.saving);
        assert!(
            collect_texts(&rt)
                .iter()
                .any(|t| t == "Only the owner can do that"),
            "P-172: save failure must display user-facing error inline"
        );

        // Clear dispatches SetPersonBudget { person: "u-alex", budget: None }
        click_key(&mut rt, "spend-limit-clear-person-u-alex", &mut clock);
        match rx.try_recv().expect("expected Clear SetPersonBudget command") {
            BackendCommand::SetPersonBudget { person, budget } => {
                assert_eq!(person, "u-alex");
                assert_eq!(budget, None);
            }
            other => panic!("expected SetPersonBudget(None), got {other:?}"),
        }

        // Simulate success -> editor closes and updated summary applies
        let updated: SpendSummary = serde_json::from_value(json!({
            "total": 0.77,
            "sessions": [],
            "teams": [],
            "people": [
                { "id": "u-owner", "name": "Owner", "spent": 0.77 },
                { "id": "u-alex", "name": "Alex Rivera", "spent": 0.12 }
            ]
        }))
        .unwrap();
        rt.update(|st, _| {
            st.apply_backend_event(BackendEvent::Server(ServerEvent::SpendLoaded(updated)));
            st.apply_backend_event(BackendEvent::SpendBudgetSaved);
        });
        clock += 0.1;
        rt.frame(clock);
        assert!(rt.state.usage_spend_ui.editing.is_none());
        assert!(
            !rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("spend-limit-save-person-u-alex")),
            "P-172: editor must close after SpendBudgetSaved"
        );
    }

    #[test]
    fn b212e_x16_spend_groups_team_sessions_like_web() {
        let (mut rt, mut rx) = run_usage("owner", "u-owner", (1280.0, 800.0));
        while rx.try_recv().is_ok() {}
        let mut clock = 1.0;

        // Collapsed by default: Teams section, Team total row, and Other sessions;
        // team members (id 1 and id 2) are NOT duplicated in Other sessions.
        let texts = collect_texts(&rt);
        assert!(
            texts.iter().any(|t| t == "Teams"),
            "X-16: expected Teams section for linked sessions; got {texts:?}"
        );
        assert!(
            texts
                .iter()
                .any(|t| t == "Team total · Pi Pocket Polish Audit & Layout Stress"),
            "X-16: expected Team total row for lead session; got {texts:?}"
        );
        assert!(
            texts.iter().any(|t| t == "Other sessions"),
            "X-16: expected 'Other sessions' heading when teams are present; got {texts:?}"
        );
        assert!(
            !rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("spend-sess-row-1")),
            "X-16: team lead session 1 must not appear in Other sessions"
        );
        assert!(
            !rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("spend-sess-row-2")),
            "X-16: linked team member session 2 must not appear in Other sessions"
        );
        assert!(
            rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("spend-sess-row-3")),
            "X-16: standalone session 3 must appear in Other sessions"
        );
        assert!(
            !rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("spend-team-members-1")),
            "X-16: team members must start collapsed (matching web default)"
        );

        // Expanding the team reveals its members: lead shows "Team lead" (no Edit),
        // non-lead member shows "no limit" and Edit.
        click_key(&mut rt, "spend-team-toggle-1", &mut clock);
        assert!(
            rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("spend-team-members-1")),
            "X-16: clicking team toggle must expand members"
        );
        let open_texts = collect_texts(&rt);
        assert!(
            open_texts.iter().any(|t| t == "Team lead"),
            "X-16: lead member row must show 'Team lead'; got {open_texts:?}"
        );
        assert!(
            !rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("spend-sess-edit-1")),
            "X-16: lead member row inside team must not have its own Edit button"
        );
        assert!(
            rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("spend-sess-edit-2")),
            "X-16: non-lead team member must have an Edit button for the owner"
        );

        // Editing the team total limit targets the lead session (id 1) with current budget 5.0
        click_key(&mut rt, "spend-team-edit-1", &mut clock);
        assert_eq!(rt.state.budget_edit.text, "5");
        rt.update(|st, _| *st.budget_edit = TextEdit::new("9.5"));
        clock += 0.1;
        rt.frame(clock);
        click_key(&mut rt, "spend-limit-save-sess-1", &mut clock);
        match rx.try_recv().expect("expected team lead SetSessionBudget") {
            BackendCommand::App(AppAction::SetSessionBudget { session, budget }) => {
                assert_eq!(session, 1);
                assert_eq!(budget, Some(9.5));
            }
            other => panic!("expected App(SetSessionBudget), got {other:?}"),
        }

        // Without teams, heading is "Sessions" (no "Teams" section)
        let (no_team_rt, _rx2) = {
            let mut st = DesktopState::new_with_demo(None, None, false);
            st.app.user.role = "owner".to_string();
            st.app.spend_summary = Some(
                serde_json::from_value(json!({
                    "total": 0.14,
                    "sessions": [
                        { "id": 3, "title": "Standalone Session", "spent": 0.14 }
                    ],
                    "teams": [],
                    "people": []
                }))
                .unwrap(),
            );
            st.app.active_modal = Some(ActiveModal::UsageSpend);
            let mut rt = Runtime::new(
                st,
                crate::ui::render_root,
                (1280.0, 800.0),
                Env::new(true, 1.0),
            );
            for step in 0..4 {
                rt.frame(step as f64 * 0.25);
            }
            (rt, ())
        };
        let no_team_texts = collect_texts(&no_team_rt);
        assert!(
            !no_team_texts.iter().any(|t| t == "Teams"),
            "X-16: no Teams heading when teams is empty"
        );
        assert!(
            no_team_texts.iter().any(|t| t == "Sessions"),
            "X-16: heading must be 'Sessions' when teams is empty"
        );
    }

    #[test]
    fn b212e_a11y_keyboard_and_layout_overflow_check() {
        for size in [(1280.0, 800.0), (900.0, 700.0)] {
            let (mut rt, _rx) = run_usage("owner", "u-owner", size);
            let ring_color = build_kit_cached_for_state(&rt.state).c.border_focus;
            let mut clock = 1.0;

            // Expand team and open person editor to check every new control at once
            click_key(&mut rt, "spend-team-toggle-1", &mut clock);
            click_key(&mut rt, "spend-person-edit-u-alex", &mut clock);

            assert_no_horizontal_overflow(
                &rt,
                "usage-spend-panel",
                &format!("UsageSpend {}x{}", size.0, size.1),
            );

            for key in [
                "spend-person-edit-u-sam",
                "spend-limit-save-person-u-alex",
                "spend-limit-clear-person-u-alex",
                "spend-limit-cancel-person-u-alex",
                "spend-team-toggle-1",
                "spend-team-edit-1",
                "spend-sess-edit-2",
                "spend-sess-edit-3",
            ] {
                let info = find_el(&rt, key);
                assert_eq!(
                    info.role, "button",
                    "control `{key}` must have button role"
                );
                assert!(
                    info.focusable,
                    "control `{key}` must be keyboard focusable"
                );
                let name = info
                    .accessible_name
                    .clone()
                    .or(info.label.clone())
                    .unwrap_or_default();
                assert!(
                    !name.trim().is_empty(),
                    "control `{key}` must have a non-empty accessible name"
                );
            }

            let bad_a11y: Vec<_> = rt
                .a11y_audit()
                .into_iter()
                .filter(|i| {
                    matches!(
                        i.rule,
                        A11yAuditRule::UnnamedControl
                            | A11yAuditRule::FocusRoleMismatch
                            | A11yAuditRule::LabelInNameMismatch
                    )
                })
                .filter(|i| {
                    i.key.as_deref().is_some_and(|k| {
                        k.starts_with("spend-") || k.starts_with("usage-")
                    })
                })
                .collect();
            assert!(
                bad_a11y.is_empty(),
                "B2-12e: Usage & Spend controls must have zero a11y issues: {bad_a11y:#?}"
            );

            // Tab reaches spend-team-toggle-1 with the kit focus ring, and Space toggles it
            let mut reached = false;
            for _ in 0..40 {
                key_press(&mut rt, Key::Tab, &mut clock);
                if rt.presented_focus_key() == Some("spend-team-toggle-1") {
                    reached = true;
                    break;
                }
            }
            assert!(
                reached,
                "X-16: Tab must reach `spend-team-toggle-1`; final focus = {:?}",
                rt.presented_focus_key()
            );
            assert!(
                has_kit_focus_ring(&mut rt, clock, ring_color),
                "X-16: Tab-focused `spend-team-toggle-1` must paint the kit focus ring"
            );
            let before_open = rt.state.usage_spend_ui.expanded_teams.contains(&1);
            key_press(&mut rt, Key::Text(" ".into()), &mut clock);
            assert_ne!(
                rt.state.usage_spend_ui.expanded_teams.contains(&1),
                before_open,
                "X-16: Space must toggle focused team expand button"
            );
            // Return also toggles it back
            key_press(&mut rt, Key::Enter, &mut clock);
            assert_eq!(
                rt.state.usage_spend_ui.expanded_teams.contains(&1),
                before_open,
                "X-16: Return must toggle focused team expand button"
            );
        }
    }

    #[test]
    fn b212e_long_server_text_no_overflow() {
        let long_name = "VeryLongCollaboratorNameWithoutSpaces_".repeat(5);
        let long_title = "VeryLongTeamLeadSessionTitleWithoutBreaks_".repeat(5);
        let mut st = DesktopState::new_with_demo(None, None, false);
        st.app.user.id = "u-owner".into();
        st.app.user.role = "owner".into();
        st.app.spend_summary = Some(
            serde_json::from_value(json!({
                "total": 1234.56,
                "sessions": [
                    { "id": 10, "title": long_title, "spent": 900.0, "budget": 1000.0 },
                    { "id": 11, "title": format!("Child_{long_title}"), "spent": 100.0 },
                    { "id": 12, "title": format!("Single_{long_title}"), "spent": 50.0, "budget": 75.0 }
                ],
                "teams": [
                    {
                        "lead": 10,
                        "spent": 1000.0,
                        "members": [
                            { "id": 10, "title": long_title, "spent": 900.0 },
                            { "id": 11, "title": format!("Child_{long_title}"), "spent": 100.0 }
                        ]
                    }
                ],
                "people": [
                    { "id": "u-owner", "name": "Owner", "spent": 1000.0 },
                    { "id": "u-long", "name": long_name, "spent": 234.56, "budget": 500.0 }
                ]
            }))
            .unwrap(),
        );
        st.usage_spend_ui.expanded_teams.insert(10);
        st.app.active_modal = Some(ActiveModal::UsageSpend);
        let mut rt = Runtime::new(
            st,
            crate::ui::render_root,
            (900.0, 700.0),
            Env::new(true, 1.0),
        );
        for step in 0..4 {
            rt.frame(step as f64 * 0.25);
        }
        assert_no_horizontal_overflow(&rt, "usage-spend-panel", "UsageSpend long server text 900x700");
    }
}
