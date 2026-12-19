mod activity;
mod groups;
#[cfg(test)]
mod own1_tests;
mod row;
mod search;
mod select_bar;
mod sessions_page;
mod tools_page;


use pp_protocol::types::{ConversationId, SessionListItem};
use pp_state::family::LocalDateBucket;
use pp_state::RailDestination;
use rune::{Color, Cursor, El, TextStyle, col, el, row, text};
use rune_kit::Kit;

use crate::app_state::DesktopState;
use crate::theme_kit::PocketTokens;
use crate::ui::account::render_account_page;
use crate::ui::icons;
use crate::ui::sheets_settings::widgets::sheet_button;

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

/// The head of the Priority "Working" group: the working square before its title (OWN-1c,
/// `ui/working_mark.rs`), so the group says "at work" with the same mark as its rows.
pub(super) fn render_working_section_header(
    key: String,
    title: &str,
    count: usize,
    t: &PocketTokens,
    k: &Kit,
) -> El {
    let mark = crate::ui::working_mark::working_mark(
        crate::ui::working_mark::WorkingKind::Quadrant,
        8.0,
        t.brand,
        &format!("head-working-{key}"),
        t,
    );
    section_header(key, title, count, t.brand, Some(mark), t, k)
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

pub(super) fn render_date_bucket_header(
    bucket: LocalDateBucket,
    count: usize,
    is_open: bool,
    t: &PocketTokens,
) -> El {
    let id = bucket.id();
    let label = bucket.heading();
    let collapse_key = format!("sb-bucket:{id}");
    let chevron_icon = if is_open {
        &icons::CHEVRON_DOWN
    } else {
        &icons::CHEVRON_RIGHT
    };

    row()
        .key(format!("sec-date-{id}"))
        .w_full()
        .px(6.0)
        .pt(8.0)
        .pb(3.0)
        .gap(5.0)
        .items_center()
        .radius(t.r_row)
        .hover_fill(t.card)
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(move |s: &mut DesktopState| {
            if !s.app.expanded_groups.remove(&collapse_key) {
                s.app.expanded_groups.insert(collapse_key.clone());
            }
            s.app.sessions_rev = s.app.sessions_rev.wrapping_add(1);
        })
        .child(icons::svg(chevron_icon, 12.0, t.faint))
        .child(
            text(label)
                .font(TextStyle::new(10.5, 620.0).lh(13.0).tracking(0.55))
                .color(t.muted),
        )
        .child(
            text(count.to_string())
                .font(TextStyle::new(10.5, 500.0).mono().lh(13.0))
                .color(t.faint),
        )
}

pub(super) fn render_show_more_btn(
    key: &'static str,
    remaining: usize,
    t: &PocketTokens,
    k: &Kit,
) -> El {
    let label = format!("Show more ({remaining} remaining)");
    let visual = row()
        .key(key)
        .w_full()
        .h(28.0)
        .px(10.0)
        .center()
        .radius(t.r_row)
        .fill(t.card)
        .border(1.0, t.hair)
        .hover_fill(t.card_raised)
        .child(
            text(label.clone())
                .font(k.ty.small_medium)
                .color(t.muted),
        );
    sheet_button(visual, label, false, k, |s: &mut DesktopState| {
        s.sidebar_limit = s.sidebar_limit.saturating_add(40);
    })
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
}
