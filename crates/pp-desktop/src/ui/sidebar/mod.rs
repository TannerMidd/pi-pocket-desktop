mod activity;
mod groups;
#[cfg(test)]
mod own1_tests;
mod row;
pub(super) use self::groups::GroupState;
pub(crate) use self::row::SelectionTrack;
mod search;
mod select_bar;
mod sessions_page;
mod tools_page;


use pp_protocol::types::{ConversationId, SessionListItem};
use pp_state::family::LocalDateBucket;
use pp_state::RailDestination;
use rune::{Color, Cursor, El, TextStyle, col, el, row, text};
use rune_kit::{Kit, headless};

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;
use crate::ui::account::render_account_page;
use crate::ui::icons;
use crate::ui::sheets_settings::widgets::kit_focus_ring;

pub(crate) use self::activity::{
    activity_boards_memo_key, activity_jobs_changed, capture_activity_jobs_before,
    is_activity_page_open,
};
use self::activity::render_activity_page;
#[allow(unused_imports)]
pub(crate) use self::groups::{clear_undo_mark_read, has_undo_mark_read, undo_mark_all_read};
use self::sessions_page::render_sessions_page;
use self::tools_page::render_tools_page;
pub(super) use self::tools_page::{
    ToolTrailing, render_sidebar_section_label, render_tool_row,
};

pub(super) fn matches_tag_filter(s: &DesktopState, sess: &SessionListItem) -> bool {
    if s.app.tag_filter.is_empty() {
        return true;
    }
    let Some(tags) = s.app.session_tags.get(&sess.id) else {
        return false;
    };
    s.app
        .tag_filter
        .iter()
        .all(|req| tags.iter().any(|t| t.eq_ignore_ascii_case(req)))
}

pub(super) fn toggle_multi_select(s: &mut DesktopState, id: ConversationId) {
    if !s.app.multi_selected.remove(&id) {
        s.app.multi_selected.insert(id);
    }
    s.app.sessions_rev = s.app.sessions_rev.wrapping_add(1);
}

pub(super) fn add_tag_to_filter(s: &mut DesktopState, tag: &str) {
    if let Some(pos) = s
        .app
        .tag_filter
        .iter()
        .position(|existing| existing.eq_ignore_ascii_case(tag))
    {
        s.app.tag_filter.remove(pos);
    } else {
        s.app.tag_filter.push(tag.to_string());
    }
    s.app.sessions_rev = s.app.sessions_rev.wrapping_add(1);
    s.save_prefs();
}

/// A group head as a keyboard disclosure button (web `group-head`, `aria-expanded`): the role,
/// `label` as its name, a Tab stop with the kit focus ring, and Return and Space. `content`
/// carries its own `on_press`.
pub(super) fn group_head_button(content: El, label: String, expanded: bool, k: &Kit) -> El {
    headless::Button::new(kit_focus_ring(content.cursor(Cursor::Pointer).hit(), k))
        .label(label)
        .expanded(expanded)
        .press_on_return(true)
        .build()
}

pub(super) fn toggle_sidebar_group(s: &mut DesktopState, collapse_key: &str) {
    if !s.app.expanded_groups.remove(collapse_key) {
        s.app.expanded_groups.insert(collapse_key.to_string());
    }
    s.app.sessions_rev = s.app.sessions_rev.wrapping_add(1);
}

pub(super) fn render_section_header(
    key: String,
    title: &str,
    count: usize,
    accent: Color,
    dot_color: Option<Color>,
    t: &PocketTokens,
    k: &Kit,
) -> El {
    let dot = dot_color.map(|dot| el().size(7.0, 7.0).radius(t.r_pill).fill(dot));
    section_header(key, title, count, accent, dot, t, k)
}

/// The mark of the Priority "Working" group head: the working square before its title (OWN-1c,
/// `ui/working_mark.rs`), so the group says "at work" with the same mark as its rows.
pub(super) fn working_head_mark(key: &str, t: &PocketTokens) -> El {
    crate::ui::working_mark::working_mark(
        crate::ui::working_mark::WorkingKind::Quadrant,
        8.0,
        t.brand,
        &format!("head-working-{key}"),
        t,
    )
}

fn section_header(
    key: String,
    title: &str,
    count: usize,
    accent: Color,
    lead: Option<El>,
    t: &PocketTokens,
    k: &Kit,
) -> El {
    let count_key = format!("badge-{key}");
    let mut hdr = row()
        .key(key)
        .w_full()
        .px(6.0)
        .pt(6.0)
        .pb(2.0)
        .gap(6.0)
        .items_center();

    if let Some(lead) = lead {
        hdr = hdr.child(lead);
    }

    hdr.child(
        text(title)
            .font(k.ty.small_medium)
            .color(accent)
            .truncate()
            .shrink()
            .min_w(0.0),
    )
    .child(
        el().px(5.0)
            .py(1.0)
            .radius(t.r_pill)
            .fill(t.well)
            .child(
                text(count.to_string())
                    .key(count_key)
                    .font(TextStyle::new(10.0, 520.0).mono().lh(12.0))
                    .color(t.muted),
            ),
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_foldable_section_header(
    key: String,
    collapse_key: String,
    title: &str,
    count: usize,
    is_open: bool,
    accent: Color,
    lead: Option<El>,
    t: &PocketTokens,
    k: &Kit,
) -> El {
    let chevron_icon = if is_open {
        &icons::CHEVRON_DOWN
    } else {
        &icons::CHEVRON_RIGHT
    };
    let count_key = format!("badge-{key}");

    let mut hdr = row()
        .key(key)
        .w_full()
        .min_h(24.0)
        .px(6.0)
        .pt(6.0)
        .pb(2.0)
        .gap(5.0)
        .items_center()
        .radius(t.r_row)
        .hover_fill(t.card)
        .on_press(move |s: &mut DesktopState| {
            toggle_sidebar_group(s, &collapse_key);
        })
        .child(icons::svg(chevron_icon, 12.0, t.faint).a11y_hidden());

    if let Some(lead) = lead {
        hdr = hdr.child(lead);
    }

    let hdr = hdr
        .child(
            text(title)
                .font(k.ty.small_medium)
                .color(accent)
                .truncate()
                .fluid(),
        )
        .child(
            el().px(5.0)
                .py(1.0)
                .radius(t.r_pill)
                .fill(t.well)
                .child(
                    text(count.to_string())
                        .key(count_key)
                        .font(TextStyle::new(10.0, 520.0).mono().lh(12.0))
                        .color(t.muted),
                ),
        );

    group_head_button(hdr, format!("{title} {count}"), is_open, k)
}

pub(super) fn render_date_bucket_header(
    bucket: LocalDateBucket,
    count: usize,
    is_open: bool,
    t: &PocketTokens,
    k: &Kit,
) -> El {
    let id = bucket.id();
    let label = bucket.heading();
    let collapse_key = format!("sb-bucket:{id}");
    let chevron_icon = if is_open {
        &icons::CHEVRON_DOWN
    } else {
        &icons::CHEVRON_RIGHT
    };

    group_head_button(
        row()
            .key(format!("sec-date-{id}"))
            .w_full()
            .min_h(24.0)
            .px(6.0)
            .pt(8.0)
            .pb(3.0)
            .gap(5.0)
            .items_center()
            .radius(t.r_row)
            .hover_fill(t.card)
            .on_press(move |s: &mut DesktopState| {
                toggle_sidebar_group(s, &collapse_key);
            })
            .child(icons::svg(chevron_icon, 12.0, t.faint).a11y_hidden())
            .child(
                text(label)
                    .font(TextStyle::new(10.5, 620.0).lh(13.0).tracking(0.55))
                    .color(t.muted),
            )
            .child(
                text(count.to_string())
                    .font(TextStyle::new(10.5, 500.0).mono().lh(13.0))
                    .color(t.faint),
            ),
        format!("{label} {count}"),
        is_open,
        k,
    )
}

pub(super) fn render_show_more_btn(
    key: &'static str,
    remaining: usize,
    t: &PocketTokens,
    k: &Kit,
) -> El {
    let label = format!("Show more ({remaining} remaining)");
    let design = k.ext::<pp_design::DesignTokens>();
    pp_design::Button::new(key, label)
        .variant(pp_design::ButtonVariant::Secondary)
        .size(pp_design::ControlSize::Sm)
        .build(pp_design::Ds::new(k, &design), |s: &mut DesktopState| {
            s.sidebar_limit = s.sidebar_limit.saturating_add(40);
        })
        .w_full()
        .h(28.0)
        .px(10.0)
        .py(0.0)
        .radius(t.r_row)
        .fill(t.card)
        .border(1.0, t.hair)
        .hover_fill(t.card_raised)
}

pub(super) fn render_empty_list(message: &str, t: &PocketTokens, k: &Kit) -> El {
    col()
        .key("sidebar-empty-state")
        .w_full()
        .padding(16.0)
        .gap(6.0)
        .items_center()
        .radius(t.r_card)
        .fill(t.card)
        .border(1.0, t.hair)
        .child(text(message).font(k.ty.ui).color(t.muted))
}

/// Renders the flush sidebar panel inside the unified Rail+Sidebar window.
pub fn render_sidebar(s: &DesktopState, k: &Kit) -> El {
    let t = k.ext::<PocketTokens>();

    let content = match s.app.rail_dest {
        RailDestination::Sessions => render_sessions_page(s, &t, k),
        RailDestination::Activity => render_activity_page(s, &t, k),
        RailDestination::Tools => render_tools_page(s, &t, k),
        RailDestination::Account => render_account_page(s, &t, k),
    };

    col()
        .key("sidebar-panel")
        .w_full()
        .h_full()
        .min_h(0.0)
        .fill(t.panel)
        .child(content)
}

#[cfg(test)]
mod tests {
    use pp_state::SidebarTab;
    use rune::{Color, Env, Key, KeyEvent, Mods, PaintCommand, Runtime};

    use crate::app_state::DesktopState;
    use crate::theme_kit::build_kit_cached_for_state;

    fn color_close(a: Color, b: Color) -> bool {
        (a.r - b.r).abs() < 0.02
            && (a.g - b.g).abs() < 0.02
            && (a.b - b.b).abs() < 0.02
            && (a.a - b.a).abs() < 0.02
    }

    fn has_kit_focus_ring(rt: &mut Runtime<DesktopState>, clock: f64, ring_color: Color) -> bool {
        let snap = rt.frame_snapshot(clock);
        snap.snapshot.commands.iter().any(|cmd| {
            matches!(
                cmd,
                PaintCommand::Outline {
                    width,
                    color,
                    ..
                } if *width > 0.0 && color_close(*color, ring_color)
            )
        })
    }

    fn tab_until_key(rt: &mut Runtime<DesktopState>, target_key: &str, clock: &mut f64) -> bool {
        for _ in 0..120 {
            rt.key(KeyEvent {
                key: Key::Tab,
                mods: Mods::NONE,
            });
            *clock += 0.05;
            rt.frame(*clock);
            if rt.presented_focus_key() == Some(target_key) {
                return true;
            }
        }
        false
    }

    #[inline(never)]
    fn check_show_more_activation(trigger: Key, trigger_name: &str) -> Vec<String> {
        let mut failures = Vec::new();
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.sidebar_tab = SidebarTab::Recent;
        st.sidebar_limit = 2;
        let ring_color = build_kit_cached_for_state(&st).c.border_focus;

        let mut rt = Runtime::new(st, crate::ui::render_root, (1280.0, 800.0), Env::new(true, 1.0));
        let mut clock = 0.0;
        for _ in 0..4 {
            rt.frame(clock);
            clock += 0.25;
        }

        let Some(btn) = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some("more-recent"))
        else {
            return vec!["X-298: `more-recent` Show more button did not render".into()];
        };

        if btn.role != "button" {
            failures.push(format!(
                "X-298: `more-recent` role must be `button`, got {:?}",
                btn.role
            ));
        }
        if !btn.focusable {
            failures.push("X-298: `more-recent` must be focusable (Tab stop)".into());
        }
        let name = btn.accessible_name.or(btn.label).unwrap_or_default();
        if !name.starts_with("Show more") {
            failures.push(format!(
                "X-298: `more-recent` name must start with `Show more`, got {name:?}"
            ));
        }
        if btn.rect[2] < 24.0 || btn.rect[3] < 24.0 {
            failures.push(format!(
                "X-298: `more-recent` rect {:.1}x{:.1} is smaller than 24x24 pt",
                btn.rect[2], btn.rect[3]
            ));
        }
        for issue in rt.a11y_audit() {
            if issue.key.as_deref() == Some("more-recent") {
                failures.push(format!(
                    "X-298: `more-recent` a11y audit issue {:?}: {}",
                    issue.rule, issue.detail
                ));
            }
        }

        let limit_before = rt.state.sidebar_limit;
        if !tab_until_key(&mut rt, "more-recent", &mut clock) {
            failures.push("X-298: Tab did not reach `more-recent`".into());
        } else {
            if !has_kit_focus_ring(&mut rt, clock, ring_color) {
                failures.push("X-298: focused `more-recent` must paint kit focus ring".into());
            }
            rt.key(KeyEvent {
                key: trigger,
                mods: Mods::NONE,
            });
            clock += 0.1;
            rt.frame(clock);
            if rt.state.sidebar_limit <= limit_before {
                failures.push(format!(
                    "X-298: {trigger_name} on `more-recent` must increase sidebar_limit (still {})",
                    rt.state.sidebar_limit
                ));
            }
        }

        failures
    }

    #[test]
    fn a11y20_x298_show_more_is_tab_stop() {
        let mut failures = Vec::new();
        failures.extend(check_show_more_activation(Key::Enter, "Return"));
        failures.extend(check_show_more_activation(Key::Text(" ".into()), "Space"));
        assert!(
            failures.is_empty(),
            "A11Y-20 X-298 Show more failures ({}):\n- {}",
            failures.len(),
            failures.join("\n- ")
        );
    }

    fn a11y21_tab_until_key(
        rt: &mut Runtime<DesktopState>,
        target_key: &str,
        clock: &mut f64,
    ) -> Option<usize> {
        for step in 1..=400 {
            rt.key(KeyEvent {
                key: Key::Tab,
                mods: Mods::NONE,
            });
            *clock += 0.05;
            rt.frame(*clock);
            if rt.presented_focus_key() == Some(target_key) {
                eprintln!("A11Y-21 tab_until({target_key}): reached in {step} steps");
                return Some(step);
            }
        }
        eprintln!("A11Y-21 tab_until({target_key}): not reached in 400 steps");
        None
    }

    fn render_date_head_standalone(s: &DesktopState, cx: &mut rune::Cx<DesktopState>) -> rune::El {
        let k = build_kit_cached_for_state(s);
        crate::theme_kit::apply_view_defaults(cx, &k);
        let t = k.ext::<crate::theme_kit::PocketTokens>().into_owned();
        let is_open = !s.app.expanded_groups.contains("sb-bucket:today");
        rune::col()
            .w_full()
            .h_full()
            .padding(12.0)
            .child(super::render_date_bucket_header(
                pp_state::family::LocalDateBucket::Today,
                2,
                is_open,
                &t,
                &k,
            ))
    }

    #[inline(never)]
    fn check_date_head_standalone_role() -> Vec<String> {
        let mut failures = Vec::new();
        let st = DesktopState::new_with_demo(None, None, true);
        let ring_color = build_kit_cached_for_state(&st).c.border_focus;

        let mut rt = Runtime::new(
            st,
            render_date_head_standalone,
            (400.0, 120.0),
            Env::new(true, 1.0),
        );
        let mut clock = 0.0;
        for _ in 0..4 {
            rt.frame(clock);
            clock += 0.25;
        }

        let Some(head) = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some("sec-date-today"))
        else {
            return vec!["X-300: `sec-date-today` did not render standalone".into()];
        };

        if head.role != "button" {
            failures.push(format!(
                "X-300: `render_date_bucket_header` must own role `button`, got {:?}",
                head.role
            ));
        }
        if !head.focusable {
            failures.push("X-300: `render_date_bucket_header` must be focusable (Tab stop)".into());
        }
        let name = head.accessible_name.or(head.label).unwrap_or_default();
        if name != "TODAY 2" {
            failures.push(format!(
                "X-300: `render_date_bucket_header` name must be `TODAY 2`, got {name:?}"
            ));
        }
        if head.expanded != Some(true) {
            failures.push(format!(
                "X-300: `render_date_bucket_header` expanded must be Some(true), got {:?}",
                head.expanded
            ));
        }
        if head.rect[2] < 23.9 || head.rect[3] < 23.9 {
            failures.push(format!(
                "X-300: `sec-date-today` rect {:.1}x{:.1} is smaller than 24x24 pt",
                head.rect[2], head.rect[3]
            ));
        }
        for issue in rt.a11y_audit() {
            if issue.key.as_deref() == Some("sec-date-today") {
                failures.push(format!(
                    "X-300: `sec-date-today` a11y audit issue {:?}: {}",
                    issue.rule, issue.detail
                ));
            }
        }

        if a11y21_tab_until_key(&mut rt, "sec-date-today", &mut clock).is_none() {
            failures.push("X-300: Tab did not reach standalone `sec-date-today`".into());
        } else {
            if !has_kit_focus_ring(&mut rt, clock, ring_color) {
                failures.push(
                    "X-300: focused standalone `sec-date-today` must paint kit focus ring".into(),
                );
            }
            rt.key(KeyEvent {
                key: Key::Enter,
                mods: Mods::NONE,
            });
            clock += 0.05;
            rt.frame(clock);
            if !rt.state.app.expanded_groups.contains("sb-bucket:today") {
                failures.push("X-300: Return on standalone `sec-date-today` must fold it".into());
            }
            let folded = rt
                .elements()
                .into_iter()
                .find(|e| !e.exiting && e.key.as_deref() == Some("sec-date-today"));
            if folded.as_ref().and_then(|e| e.expanded) != Some(false) {
                failures.push(format!(
                    "X-300: folded standalone `sec-date-today` expanded must be Some(false), got {:?}",
                    folded.as_ref().and_then(|e| e.expanded)
                ));
            }
            rt.key(KeyEvent {
                key: Key::Text(" ".into()),
                mods: Mods::NONE,
            });
            clock += 0.05;
            rt.frame(clock);
            if rt.state.app.expanded_groups.contains("sb-bucket:today") {
                failures.push("X-300: Space on folded standalone `sec-date-today` must open it".into());
            }
            let opened = rt
                .elements()
                .into_iter()
                .find(|e| !e.exiting && e.key.as_deref() == Some("sec-date-today"));
            if opened.as_ref().and_then(|e| e.expanded) != Some(true) {
                failures.push(format!(
                    "X-300: reopened standalone `sec-date-today` expanded must be Some(true), got {:?}",
                    opened.as_ref().and_then(|e| e.expanded)
                ));
            }
        }

        failures
    }

    /// X-300: `render_date_bucket_header` owns its button role, name ("TODAY 2"), `expanded`,
    /// Tab stop, and `kit_focus_ring` directly without an external wrapper.
    #[test]
    fn a11y21_x300_date_head_owns_button_role() {
        let failures = check_date_head_standalone_role();
        assert!(
            failures.is_empty(),
            "A11Y-21 X-300 date head failures ({}):\n- {}",
            failures.len(),
            failures.join("\n- ")
        );
    }
}
