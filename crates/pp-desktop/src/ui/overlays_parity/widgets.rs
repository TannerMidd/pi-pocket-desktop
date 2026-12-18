
use pp_protocol::types::WorktreePreview;
use rune::{
    Color, Cursor, El, Icon, TextStyle, col,
    el, row, text,
};
use rune_kit::{Kit, headless};

use crate::app_state::DesktopState;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;
use crate::ui::sheets_settings::widgets::{sheet_button, sheet_toggle};


use super::close_parity_overlay;

pub(super) fn overlay_edit_text<'a>(s: &'a DesktopState, key: &str, fallback: &'a str) -> &'a str {
    s.surface_text_edits
        .get(key)
        .map(|e| e.text.as_str())
        .unwrap_or(fallback)
}

pub(super) fn truncate_chars(input: &str, max_chars: usize) -> String {
    let trimmed = input.trim();
    let mut chars = trimmed.chars();
    let collected: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{collected}…")
    } else {
        collected
    }
}

pub(super) fn collapse_whitespace(input: &str) -> String {
    let mut out = String::with_capacity(input.len().min(256));
    let mut prev_space = false;
    for ch in input.chars() {
        if ch.is_whitespace() {
            if !prev_space && !out.is_empty() {
                out.push(' ');
                prev_space = true;
            }
        } else {
            out.push(ch);
            prev_space = false;
        }
    }
    out.trim().to_string()
}

pub(super) fn worktree_preview_banner(preview: &WorktreePreview, k: &Kit, t: &PocketTokens) -> El {
    let (accent, bg, label) = if preview.ok {
        (t.ok, t.ok_soft, "Worktree ready")
    } else {
        (t.warn, t.warn_soft, "Worktree unavailable")
    };
    let mut detail_parts: Vec<String> = Vec::new();
    if !preview.status.trim().is_empty() {
        detail_parts.push(preview.status.clone());
    }
    if let Some(branch) = preview.branch.as_deref().filter(|b| !b.is_empty()) {
        detail_parts.push(format!("branch: {branch}"));
    }
    if let Some(path) = preview.path.as_deref().filter(|p| !p.is_empty()) {
        detail_parts.push(path.to_string());
    }
    if let Some(reason) = preview.reason.as_deref().filter(|r| !r.is_empty()) {
        detail_parts.push(reason.to_string());
    }
    let detail = if detail_parts.is_empty() {
        label.to_string()
    } else {
        detail_parts.join(" · ")
    };

    row()
        .w_full()
        .px(10.0)
        .py(7.0)
        .gap(8.0)
        .items_center()
        .radius(t.r_row)
        .fill(bg)
        .border(1.0, accent.alpha(0.38))
        .child(el().size(7.0, 7.0).radius(t.r_pill).fill(accent))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .child(text(detail).font(k.ty.small).color(t.text).wrap()),
        )
}

pub(super) fn empty_state_box(title: &str, subtitle: &str, k: &Kit, t: &PocketTokens) -> El {
    col()
        .w_full()
        .py(34.0)
        .px(20.0)
        .gap(6.0)
        .center()
        .child(text(title).font(k.ty.ui_medium).color(t.text))
        .child(
            col()
                .w_full()
                .min_w(0.0)
                .items_center()
                .child(text(subtitle).font(k.ty.small).color(t.muted).wrap()),
        )
}


// ===========================================================================
// Shared Parity Primitives
// ===========================================================================

pub(super) fn header_icon_badge(icon: &'static Icon, color: Color, t: &PocketTokens) -> El {
    row()
        .size(28.0, 28.0)
        .center()
        .radius(t.r_control)
        .fill(t.well)
        .border(1.0, t.hair)
        .child(icons::svg(icon, 16.0, color))
}

pub(super) fn modal_close_button(key: &str, t: &PocketTokens) -> El {
    // X-200: named keyboard button with kit focus ring (Tab stop, Return and Space), matching
    // `sheet_button` (`ui/sheets_settings/widgets.rs`) without changing callers' `(key, t)` API.
    let content = row()
        .key(key)
        .size(28.0, 28.0)
        .center()
        .radius(t.r_control)
        .hover_fill(t.card_raised)
        .help("Close")
        .cursor(Cursor::Pointer)
        .hit()
        .focus_ring(2.0, 2.0, t.focus_ring)
        .child(icons::svg(&icons::CLOSE, 14.5, t.muted).a11y_hidden());
    headless::Button::new(content)
        .label("Close")
        .press_on_return(true)
        .on_press(close_parity_overlay)
        .build()
}

pub(super) fn parity_modal_header(
    icon: &'static Icon,
    icon_color: Color,
    title: &str,
    subtitle: Option<&str>,
    t: &PocketTokens,
) -> El {
    parity_modal_header_with_actions(icon, icon_color, title, subtitle, Vec::new(), t)
}

pub(super) fn parity_modal_header_with_actions(
    icon: &'static Icon,
    icon_color: Color,
    title: &str,
    subtitle: Option<&str>,
    actions: Vec<El>,
    t: &PocketTokens,
) -> El {
    let mut title_col = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(2.0)
        .child(
            text(title)
                .font(TextStyle::new(15.0, 620.0).lh(19.0))
                .color(t.text)
                .truncate(),
        );
    if let Some(sub) = subtitle {
        title_col = title_col.child(
            text(sub)
                .font(TextStyle::new(12.0, 420.0).lh(16.0))
                .color(t.muted)
                .truncate(),
        );
    }

    let mut hdr = row()
        .w_full()
        .px(18.0)
        .py(14.0)
        .gap(10.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(header_icon_badge(icon, icon_color, t))
        .child(title_col);

    for act in actions {
        hdr = hdr.child(act);
    }

    hdr.child(modal_close_button(&format!("modal-close-{title}"), t))
}

pub(super) fn icon_primary_button(
    icon: &'static Icon,
    label: &str,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let body = row()
        .px(11.0)
        .py(6.0)
        .gap(5.5)
        .items_center()
        .radius(t.r_control)
        .fill(t.brand_fill)
        .hover_fill(t.brand_fill_hover)
        .child(icons::svg(icon, 13.0, t.brand_fill_ink).a11y_hidden())
        .child(text(label).font(k.ty.small_medium).color(t.brand_fill_ink));
    sheet_button(body, label, false, k, on_press)
}

pub(super) fn trailing_icon_primary_button(
    label: &str,
    icon: &'static Icon,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let body = row()
        .px(11.0)
        .py(6.0)
        .gap(5.5)
        .items_center()
        .radius(t.r_control)
        .fill(t.brand_fill)
        .hover_fill(t.brand_fill_hover)
        .child(text(label).font(k.ty.small_medium).color(t.brand_fill_ink))
        .child(icons::svg(icon, 13.0, t.brand_fill_ink).a11y_hidden());
    sheet_button(body, label, false, k, on_press)
}

pub(super) fn icon_secondary_button(
    icon: &'static Icon,
    label: &str,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let body = row()
        .px(10.0)
        .py(5.5)
        .gap(5.5)
        .items_center()
        .radius(t.r_control)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .hover_fill(t.card_raised)
        .child(icons::svg(icon, 13.0, t.muted).a11y_hidden())
        .child(text(label).font(k.ty.small_medium).color(t.text));
    sheet_button(body, label, false, k, on_press)
}

pub(super) fn icon_danger_button(
    icon: &'static Icon,
    label: &str,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let body = row()
        .px(10.0)
        .py(5.5)
        .gap(5.5)
        .items_center()
        .radius(t.r_control)
        .fill(t.err_soft)
        .border(1.0, t.err.alpha(0.45))
        .hover_fill(t.err.alpha(0.22))
        .child(icons::svg(icon, 13.0, t.err).a11y_hidden())
        .child(text(label).font(k.ty.small_medium).color(t.err));
    sheet_button(body, label, false, k, on_press)
}

pub(super) fn kbd_hint(key_label: &str, desc: &str, k: &Kit, t: &PocketTokens) -> El {
    row()
        .gap(4.0)
        .items_center()
        .child(
            el().px(5.0)
                .py(1.5)
                .radius(4.0)
                .fill(t.well)
                .border(1.0, t.hair)
                .child(
                    text(key_label)
                        .font(TextStyle::new(10.0, 560.0).mono().lh(12.0))
                        .color(t.muted),
                ),
        )
        .child(text(desc).font(k.ty.small).color(t.faint))
}

#[allow(clippy::too_many_arguments)]
pub(super) fn sheet_action_row(
    key: &str,
    icon: &'static Icon,
    label: &str,
    hint: &str,
    danger: bool,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let fg = if danger { t.err } else { t.text };
    let icon_fg = if danger { t.err } else { t.muted };
    let hover = if danger { t.err_soft } else { t.card_raised };
    let body = row()
        .key(key)
        .w_full()
        .px(12.0)
        .py(8.0)
        .gap(10.0)
        .items_center()
        .radius(8.0)
        .hover_fill(hover)
        .child(icons::svg(icon, 15.0, icon_fg).a11y_hidden())
        .child(
            text(label)
                .font(k.ty.ui_medium)
                .color(fg)
                .grow(1.0)
                .min_w(0.0)
                .truncate(),
        )
        .child(
            text(hint)
                .font(k.ty.small)
                .color(t.muted)
                .truncate()
                .max_w(220.0)
                .a11y_hidden(),
        )
        .child(
            icons::svg(
                &icons::CHEVRON_RIGHT,
                13.0,
                if danger { t.err.alpha(0.75) } else { t.faint },
            )
            .a11y_hidden(),
        );
    let mut btn = sheet_button(body, label, false, k, on_press);
    if !hint.trim().is_empty() {
        btn = btn.description(hint);
    }
    btn
}

pub(super) fn pill_choice(
    key: &str,
    label: &str,
    active: bool,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let body = row()
        .key(key)
        .px(10.0)
        .py(5.0)
        .radius(t.r_pill)
        .fill(if active { t.brand_soft } else { t.well })
        .border(1.0, if active { t.brand.alpha(0.5) } else { t.hair })
        .hover_fill(if active { t.brand_soft } else { k.c.hover })
        .child(
            text(label)
                .font(k.ty.small_medium)
                .color(if active { t.brand } else { t.muted }),
        );
    sheet_toggle(body, label, None, active, k, on_press)
}

pub(super) fn summary_stat_tile(
    label: &str,
    value: &str,
    color: Color,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    col()
        .grow(1.0)
        .min_w(0.0)
        .padding(10.0)
        .gap(2.0)
        .radius(t.r_card)
        .fill(t.card)
        .border(1.0, t.hair)
        .child(text(label).font(k.ty.small).color(t.muted).truncate())
        .child(text(value).font(k.ty.ui_medium).color(color).truncate())
}

#[cfg(test)]
mod t105_tests {
    use std::cell::Cell;

    use pp_protocol::types::UserSummary;
    use rune::{A11yAuditRule, Color, Cx, El, Env, Key, KeyEvent, Mods, PaintCommand, Runtime, col};
    use tokio::sync::mpsc::unbounded_channel;

    use super::*;
    use crate::app_state::Overlay;
    use crate::theme_kit::{PocketTokens, build_kit_cached_for_state};

    const VIEW: (f32, f32) = (1280.0, 800.0);

    fn color_close(a: Color, b: Color) -> bool {
        (a.r - b.r).abs() < 0.02
            && (a.g - b.g).abs() < 0.02
            && (a.b - b.b).abs() < 0.02
            && (a.a - b.a).abs() < 0.02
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

    fn owner_chat_state() -> (
        DesktopState,
        tokio::sync::mpsc::UnboundedReceiver<crate::worker::BackendCommand>,
    ) {
        let (tx, rx) = unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.app.server_url = "https://pocket.example.test".into();
        st.app.connection = pp_state::ConnectionStatus::Connected {
            url: st.app.server_url.clone(),
        };
        st.app.user.id = "u-owner".into();
        st.app.user.role = "owner".into();
        (st, rx)
    }

    #[derive(Clone, Copy)]
    enum HelperCase {
        IconPrimary,
        TrailingIconPrimary,
        IconSecondary,
        IconDanger,
        SheetActionRow,
        PillChoice,
    }

    thread_local! {
        static ACTIVE_CASE: Cell<(HelperCase, &'static str, &'static str)> =
            const { Cell::new((HelperCase::IconPrimary, "", "")) };
        static ACTIVE_PRESSES: Cell<usize> = const { Cell::new(0) };
    }

    fn helper_case_view(s: &DesktopState, _: &mut Cx<DesktopState>) -> El {
        let k = build_kit_cached_for_state(s);
        let t = k.ext::<PocketTokens>();
        let (case, key, expected_name) = ACTIVE_CASE.get();
        let on_press = |_: &mut DesktopState| {
            ACTIVE_PRESSES.with(|c| c.set(c.get() + 1));
        };
        let btn = match case {
            HelperCase::IconPrimary => {
                icon_primary_button(&icons::CHECK, expected_name, &k, &t, on_press).key(key)
            }
            HelperCase::TrailingIconPrimary => {
                trailing_icon_primary_button(expected_name, &icons::ARROW_RIGHT, &k, &t, on_press)
                    .key(key)
            }
            HelperCase::IconSecondary => {
                icon_secondary_button(&icons::RELOAD, expected_name, &k, &t, on_press).key(key)
            }
            HelperCase::IconDanger => {
                icon_danger_button(&icons::TRASH, expected_name, &k, &t, on_press).key(key)
            }
            HelperCase::SheetActionRow => sheet_action_row(
                key,
                &icons::FORK,
                expected_name,
                "Branch conversation",
                false,
                &k,
                &t,
                on_press,
            ),
            HelperCase::PillChoice => pill_choice(key, expected_name, true, &k, &t, on_press),
        };
        col().w_full().padding(16.0).child(btn)
    }

    #[inline(never)]
    fn check_helper_case(case: HelperCase, key: &'static str, expected_name: &'static str) {
        ACTIVE_CASE.set((case, key, expected_name));
        ACTIVE_PRESSES.set(0);
        let st = DesktopState::new_with_demo(None, None, true);
        let ring_color = build_kit_cached_for_state(&st).c.border_focus;

        let mut rt = Runtime::new(st, helper_case_view, (480.0, 200.0), Env::new(true, 1.0));
        let mut clock = 0.0;
        for _ in 0..4 {
            clock += 0.25;
            rt.frame(clock);
        }

        let el = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("X-241: helper `{key}` must render"));
        assert_eq!(
            el.role, "button",
            "X-241: `{key}` must expose role button, got {:?}",
            el.role
        );
        assert!(el.focusable, "X-241: `{key}` must be a Tab stop");
        let name = el.accessible_name.or(el.label).unwrap_or_default();
        assert_eq!(
            name, expected_name,
            "X-241: `{key}` must expose accessible name {expected_name:?}, got {name:?}"
        );

        let bad: Vec<String> = rt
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
            .map(|i| format!("{i:?}"))
            .collect();
        assert!(
            bad.is_empty(),
            "X-241: `{key}` must have zero a11y audit issues, got: {bad:#?}"
        );

        rt.key(KeyEvent {
            key: Key::Tab,
            mods: Mods::NONE,
        });
        clock += 0.25;
        rt.frame(clock);
        assert_eq!(
            rt.presented_focus_key(),
            Some(key),
            "X-241: Tab must focus `{key}`"
        );
        clock += 0.25;
        assert!(
            has_kit_focus_ring(&mut rt, clock, ring_color),
            "X-241: focused `{key}` must paint the kit focus ring"
        );

        rt.key(KeyEvent {
            key: Key::Enter,
            mods: Mods::NONE,
        });
        clock += 0.25;
        rt.frame(clock);
        assert_eq!(
            ACTIVE_PRESSES.get(),
            1,
            "X-241: Return must activate `{key}`"
        );

        rt.key(KeyEvent {
            key: Key::Text(" ".into()),
            mods: Mods::NONE,
        });
        clock += 0.25;
        rt.frame(clock);
        assert_eq!(
            ACTIVE_PRESSES.get(),
            2,
            "X-241: Space must activate `{key}`"
        );
    }

    #[test]
    fn t105_x241_parity_helpers_are_buttons() {
        let cases = [
            (HelperCase::IconPrimary, "t105-icon-primary", "Save"),
            (HelperCase::TrailingIconPrimary, "t105-trailing-icon-primary", "Open"),
            (HelperCase::IconSecondary, "t105-icon-secondary", "Refresh"),
            (HelperCase::IconDanger, "t105-icon-danger", "Delete"),
            (HelperCase::SheetActionRow, "t105-sheet-action-row", "Fork session"),
            (HelperCase::PillChoice, "t105-pill-choice", "7d"),
        ];
        for (case, key, label) in cases {
            check_helper_case(case, key, label);
        }
    }

    #[inline(never)]
    fn audit_parity_sheet(name: &str, overlay: Overlay, with_guest_user: bool) {
        let (mut st, _rx) = owner_chat_state();
        if with_guest_user {
            st.app.users = vec![UserSummary {
                id: "u-guest".into(),
                name: "Alex".into(),
                role: "guest".into(),
                avatar: None,
                online: false,
                last_seen: None,
                sessions: None,
            }];
        }
        st.overlay = Some(overlay);
        let mut rt = Runtime::new(st, crate::ui::render_root, VIEW, Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.25);
        }
        let issues = rt.a11y_audit();
        let unnamed = issues
            .iter()
            .filter(|i| i.rule == A11yAuditRule::UnnamedControl)
            .count();
        let focus_role = issues
            .iter()
            .filter(|i| i.rule == A11yAuditRule::FocusRoleMismatch)
            .count();
        let label_in_name = issues
            .iter()
            .filter(|i| i.rule == A11yAuditRule::LabelInNameMismatch)
            .count();
        let small_target = issues
            .iter()
            .filter(|i| i.rule == A11yAuditRule::SmallTarget)
            .count();
        let buttons: Vec<_> = rt
            .elements()
            .into_iter()
            .filter(|e| !e.exiting && e.role == "button")
            .collect();
        let focusable_buttons = buttons.iter().filter(|e| e.focusable).count();
        let unnamed_buttons = buttons
            .iter()
            .filter(|e| {
                e.accessible_name
                    .as_deref()
                    .or(e.label.as_deref())
                    .is_none_or(|s| s.trim().is_empty())
            })
            .count();
        eprintln!(
            "T105-A11Y [{name}]: total_audit={} unnamed={} focus_role={} label_in_name={} small_target={} buttons={} focusable_buttons={} unnamed_buttons={}",
            issues.len(),
            unnamed,
            focus_role,
            label_in_name,
            small_target,
            buttons.len(),
            focusable_buttons,
            unnamed_buttons,
        );
        for i in &issues {
            if matches!(
                i.rule,
                A11yAuditRule::UnnamedControl
                    | A11yAuditRule::FocusRoleMismatch
                    | A11yAuditRule::LabelInNameMismatch
            ) {
                eprintln!("  T105-A11Y-ISSUE [{name}]: {i:?}");
            }
        }
    }

    #[test]
    fn t105_a11y_parity_sheets_audit() {
        audit_parity_sheet(
            "parity-session-actions",
            Overlay::SessionActions { session_id: 101 },
            false,
        );
        audit_parity_sheet("parity-invite", Overlay::Invite, false);
        audit_parity_sheet("parity-people", Overlay::People, true);
    }
}
