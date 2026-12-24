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
use pp_state::RailDestination;
use rune::{Color, Cursor, El, TextStyle, col, el, row, text};
use rune_kit::{Kit, headless};

use crate::app_state::DesktopState;
use crate::theme_kit::PocketTokens;
use crate::ui::account::render_account_page;
use crate::ui::icons;
use crate::ui::sheets_settings::widgets::{kit_focus_ring, sheet_button};

pub(crate) use self::activity::{
    activity_boards_memo_key, activity_jobs_changed, capture_activity_jobs_before,
    is_activity_page_open,
};
use self::activity::render_activity_page;
pub(crate) use self::row::state_mark_shape;
#[cfg(test)]
pub(super) use self::row::{accent_text, open_row_fill, open_row_muted};
pub(crate) use self::groups::{clear_undo_mark_read, has_undo_mark_read, undo_mark_all_read};
use self::sessions_page::render_sessions_page;
use self::tools_page::render_tools_page;
pub(super) use self::tools_page::{
    ToolTrailing, render_sidebar_section_label, render_tool_row, sidebar_action_row,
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

pub(super) fn toggle_sidebar_group(s: &mut DesktopState, collapse_key: &str) {
    if !s.app.expanded_groups.remove(collapse_key) {
        s.app.expanded_groups.insert(collapse_key.to_string());
    }
    s.app.sessions_rev = s.app.sessions_rev.wrapping_add(1);
}

const GROUP_LABEL: TextStyle = TextStyle::new(11.0, 650.0).lh(15.0).tracking(0.7);
const FOLDER_LABEL: TextStyle = TextStyle::new(13.0, 650.0).lh(18.0);
const GROUP_COUNT: TextStyle = TextStyle::new(12.0, 450.0).lh(15.0);

/// The line of a group's head (web `group-head`): its name in capitals, then its count.
pub(super) fn render_group_head(
    key: String,
    title: &str,
    count: usize,
    color: Color,
    t: &PocketTokens,
) -> El {
    let name = text(title.to_uppercase()).font(GROUP_LABEL).color(color);
    head_line(key, Some(count), t, name, None)
}

fn head_line(
    key: String,
    count: Option<usize>,
    t: &PocketTokens,
    name: El,
    open: Option<bool>,
) -> El {
    let count_key = format!("badge-{key}");
    row()
        .key(key)
        .w_full()
        .min_h(32.0)
        .px(6.0)
        .pt(8.0)
        .pb(4.0)
        .gap(7.0)
        .items_center()
        .children(open.map(|open| {
            let chevron = if open {
                &icons::CHEVRON_DOWN
            } else {
                &icons::CHEVRON_RIGHT
            };
            icons::svg(chevron, 14.0, t.muted).a11y_hidden()
        }))
        .child(name.truncate().shrink().min_w(0.0))
        .children(count.map(|count| {
            text(count.to_string())
                .key(count_key)
                .font(GROUP_COUNT)
                .color(t.muted)
        }))
}

/// A group's head that folds the group: a keyboard disclosure button (web `group-head`,
/// `aria-expanded`) with the kit focus ring, and Return and Space.
pub(super) fn render_fold_head(
    key: String,
    title: &str,
    count: usize,
    open: bool,
    t: &PocketTokens,
    k: &Kit,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let name = text(title.to_uppercase()).font(GROUP_LABEL).color(t.body);
    let line = head_line(key, Some(count), t, name, Some(open));
    fold_button(line, format!("{title} {count}"), open, t, k, on_press)
}

/// The head of a folder's group: its path as it is written.
pub(super) fn render_folder_head(
    key: String,
    title: &str,
    count: usize,
    open: bool,
    t: &PocketTokens,
    k: &Kit,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let name = text(title).font(FOLDER_LABEL).color(t.text);
    let line = head_line(key, Some(count), t, name, Some(open));
    fold_button(line, format!("{title} {count}"), open, t, k, on_press)
}

/// The head of a workspace's group: its mark and name, and the way to show only it. `trouble` says
/// what a folded group hides: a session that waits, or one that failed.
#[allow(clippy::too_many_arguments)]
pub(super) fn render_workspace_head(
    key: String,
    item: &pp_state::Workspace,
    mark: El,
    folders: String,
    open: bool,
    trouble: Option<(&'static str, Color)>,
    t: &PocketTokens,
    k: &Kit,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let title = &item.name;
    let name = row()
        .gap(8.0)
        .items_center()
        .child(mark)
        .child(
            text(title)
                .font(FOLDER_LABEL)
                .color(t.text)
                .truncate()
                .shrink()
                .min_w(0.0),
        )
        .children(trouble.map(|(_, color)| t.status_dot(7.0, color).a11y_hidden()));
    let label = match trouble {
        Some((words, _)) => format!("{title}. {words}"),
        None => title.clone(),
    };
    let line = head_line(key.clone(), None, t, name, Some(open)).help(folders);
    let head = fold_button(line, label, open, t, k, on_press);
    let id = item.id.clone();
    let only = format!("Show only {title}");

    row()
        .key(format!("bar-{key}"))
        .w_full()
        .items_center()
        .child(head.grow(1.0).shrink().min_w(0.0))
        .child(sheet_button(
            el().key(format!("only-{key}"))
                .size(28.0, 28.0)
                .center()
                .radius(t.r_row)
                .hover_fill(crate::ui::row_hover(t))
                .help(only.clone())
                .child(icons::svg(&icons::CHEVRON_RIGHT, 13.0, t.muted).a11y_hidden()),
            only,
            false,
            k,
            move |st: &mut DesktopState| st.app.show_workspace(Some(id.clone())),
        ))
}

fn fold_button(
    line: El,
    label: String,
    open: bool,
    t: &PocketTokens,
    k: &Kit,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let line = line
        .radius(t.r_row)
        .hover_fill(crate::ui::row_hover(t))
        .cursor(Cursor::Pointer)
        .hit();
    headless::Button::new(kit_focus_ring(line, k))
        .label(label)
        .expanded(open)
        .press_on_return(true)
        .on_press(on_press)
        .build()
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
        .hover_fill(crate::ui::row_hover(t))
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
pub fn render_sidebar(s: &DesktopState, k: &Kit, width: f32) -> El {
    let t = k.ext::<PocketTokens>();

    let content = match s.app.rail_dest {
        RailDestination::Sessions => render_sessions_page(s, &t, k, width),
        RailDestination::Activity => render_activity_page(s, &t, k),
        RailDestination::Tools => render_tools_page(s, &t, k),
        RailDestination::Account => render_account_page(s, &t, k),
    };

    col()
        .key("sidebar-panel")
        .w_full()
        .h_full()
        .min_h(0.0)
        .fill(super::sidebar_surface(&t))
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
            .child(super::render_fold_head(
                "sec-date-today".to_string(),
                pp_state::family::LocalDateBucket::Today.heading(),
                2,
                is_open,
                &t,
                &k,
                |st| super::toggle_sidebar_group(st, "sb-bucket:today"),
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
