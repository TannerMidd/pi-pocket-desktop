use rune::{Color, El, Icon, ScrollSpec, TextStyle, col, el, row, text};
use rune_kit::Kit;

use super::sheets_settings::widgets::sheet_button;
use super::{icons, motion};
use crate::app_state::DesktopState;
use crate::theme_kit::{PocketScrollBar, PocketTokens};

pub(super) const INSET: f32 = 28.0;
pub(super) const ACTION_HEIGHT: f32 = 38.0;
const EDGE: f32 = 24.0;
const TITLE: TextStyle = TextStyle::new(17.0, 600.0).lh(24.0);

pub(super) fn shell(
    key: &str,
    width: f32,
    max_h: f32,
    top_aligned: bool,
    t: &PocketTokens,
    card: El,
    on_dismiss: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let panel = card
        .key(format!("{key}-panel"))
        .role("dialog")
        .w_full()
        .max_h(max_h)
        .min_h(0.0)
        .shrink()
        .fill(t.card_raised)
        .radius(t.r_window)
        .border(1.0, t.hair_strong)
        .shadow(
            18.0,
            48.0,
            Color::BLACK.alpha(if t.is_light { 0.16 } else { 0.52 }),
        )
        .clip_rounded(t.r_window)
        .modal(true, on_dismiss);
    let frame = col()
        .key(format!("{key}-frame"))
        .transition(rune::Transition::none())
        .w(width.clamp(560.0, 920.0))
        .max_w_frac(1.0)
        .max_h_frac(if top_aligned { 0.90 } else { 0.86 })
        .min_h(0.0)
        .shrink()
        .child(motion::panel(panel));
    let position = if top_aligned {
        col().pt(52.0).px(EDGE).items_center()
    } else {
        col().px(EDGE).center()
    };
    // The backdrop dims independently; the panel must be opaque from its first frame.
    let dim = t.desk.alpha(0.68);
    let scrim = motion::backdrop(
        el().key(format!("{key}-scrim"))
            .absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .enter_in_instant()
            .fill(dim)
            // Extend only the paint, not the hit box, as the layer contracts on exit.
            .outline(96.0, 0.0, dim)
            .a11y_hidden(),
    );
    motion::layer(
        col()
            .key(format!("{key}-layer"))
            .absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .child(scrim)
            .child(
                position
                    .w_full()
                    .h_full()
                    .transition(rune::Transition::none())
                    .child(frame),
            ),
    )
}

pub(super) const WORKSPACE_WIDTH: f32 = 1040.0;
pub(super) const WORKSPACE_MAX_HEIGHT: f32 = 820.0;

/// Opt-in wide workspace shell (`1040 x 820` max) used by the unified Settings workspace.
/// Existing modal callers keep [`shell`] unchanged.
pub(super) fn workspace_shell(
    key: &str,
    window: (f32, f32),
    top_inset: f32,
    t: &PocketTokens,
    card: El,
    on_dismiss: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let (window_w, window_h) = window;
    let avail_w = (window_w - 2.0 * EDGE).max(0.0);
    let width = WORKSPACE_WIDTH.min(avail_w);
    let safe_top = top_inset.max(0.0);
    let avail_h = (window_h - safe_top - 2.0 * EDGE).max(0.0);
    let height = WORKSPACE_MAX_HEIGHT.min(avail_h);

    let panel = card
        .key(format!("{key}-panel"))
        .role("dialog")
        .w_full()
        .h(height)
        .min_h(0.0)
        .shrink()
        .fill(t.panel)
        .radius(t.r_window)
        .border(1.0, t.hair_strong)
        .shadow(
            18.0,
            48.0,
            Color::BLACK.alpha(if t.is_light { 0.16 } else { 0.52 }),
        )
        .clip_rounded(t.r_window)
        .modal(true, on_dismiss);
    let frame = col()
        .key(format!("{key}-frame"))
        .transition(rune::Transition::none())
        .w(width)
        .h(height)
        .max_w_frac(1.0)
        .min_h(0.0)
        .shrink()
        .child(motion::panel(panel));
    let position = col()
        .pt(safe_top + EDGE)
        .px(EDGE)
        .pb(EDGE)
        .w_full()
        .h_full()
        .items_center()
        .justify_center()
        .transition(rune::Transition::none())
        .child(frame);
    let dim = t.desk.alpha(0.68);
    let scrim = motion::backdrop(
        el().key(format!("{key}-scrim"))
            .absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .enter_in_instant()
            .fill(dim)
            .outline(96.0, 0.0, dim)
            .a11y_hidden(),
    );
    motion::layer(
        col()
            .key(format!("{key}-layer"))
            .absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .child(scrim)
            .child(position),
    )
}

pub(super) fn body(key: &str) -> El {
    col().key(key).w_full().min_w(0.0).padding(INSET).gap(18.0)
}

pub(super) fn sheet(key: &str, header: El, body: El, footer: Option<El>, k: &Kit) -> El {
    col()
        .key(format!("{key}-modal-card"))
        .w_full()
        .min_w(0.0)
        .min_h(0.0)
        .child(header)
        .child(
            col()
                .key(format!("{key}-scroll"))
                .w_full()
                .min_w(0.0)
                .h(680.0)
                .shrink()
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(body)
                .pocket_scroll_bar(k),
        )
        .children(footer)
}

pub(super) fn footer(t: &PocketTokens) -> El {
    row()
        .w_full()
        .min_w(0.0)
        .px(INSET)
        .py(16.0)
        .gap(12.0)
        .items_center()
        .justify_end()
        .flex_wrap()
        .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
}

pub(super) fn close_button(
    key: impl Into<String>,
    label: impl Into<String>,
    k: &Kit,
    on_close: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let t = k.ext::<PocketTokens>();
    sheet_button(
        row()
            .key(key.into())
            .size(36.0, 36.0)
            .center()
            .radius(t.r_control)
            .hover_fill(k.c.hover)
            .press_fill(k.c.pressed)
            .motion(motion::control())
            .help("Close")
            .child(icons::svg(&icons::CLOSE, 17.0, t.muted).a11y_hidden()),
        label,
        false,
        k,
        on_close,
    )
}

pub(super) fn header(
    icon: &'static Icon,
    accent: Color,
    title: &str,
    subtitle: Option<&str>,
    actions: impl IntoIterator<Item = El>,
    close: El,
    k: &Kit,
) -> El {
    let t = k.ext::<PocketTokens>();
    let badge = el()
        .size(40.0, 40.0)
        .center()
        .radius(t.r_card)
        .fill(accent.alpha(0.12))
        .border(1.0, accent.alpha(0.28))
        .child(icons::svg(icon, 20.0, accent).a11y_hidden());
    let mut heading = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(4.0)
        .child(text(title).font(k.text(TITLE)).color(t.text).truncate());
    if let Some(sub) = subtitle {
        heading = heading.child(text(sub).font(k.ty.ui).color(t.muted).truncate());
    }
    row()
        .w_full()
        .min_w(0.0)
        .px(INSET)
        .py(18.0)
        .gap(14.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(badge)
        .child(heading)
        .children(actions)
        .child(close)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_state::Overlay;
    use crate::theme_kit::build_kit_cached_for_state;
    use crate::ui::sheets_settings::widgets::{close_modal, primary_btn};
    use pp_state::ActiveModal;
    use rune::{Env, Key, KeyEvent, Mods, Runtime};

    fn fixture(s: &DesktopState, cx: &mut rune::Cx<DesktopState>) -> El {
        let _motion = motion::follow(s, cx.system_reduced_motion());
        cx.reduced_motion(motion::reduced());
        let k = build_kit_cached_for_state(s);
        let t = k.ext::<PocketTokens>();
        let open = primary_btn("open", "Open", &k, &t, |s| {
            s.app.active_modal = Some(ActiveModal::Sandbox);
        });
        let root = col().w_full().h_full().child(open);
        let Some(active) = s.app.active_modal else {
            return root;
        };
        let header = header(
            &icons::KEY,
            t.brand,
            "Review changes",
            Some(&"Long description ".repeat(24)),
            [],
            close_button("close", "Close", &k, close_modal),
            &k,
        );
        let body = body("body").child(el().key("content").w_full().h(1200.0));
        let actions = footer(&t).child(primary_btn("save", "Save", &k, &t, close_modal));
        let card = sheet("review", header, body, Some(actions), &k);
        let large = active == ActiveModal::Sandbox;
        root.child(shell(
            "review",
            if large { 920.0 } else { 640.0 },
            780.0,
            !large,
            &t,
            card,
            close_modal,
        ))
    }

    #[test]
    fn sheet_clamps_to_viewport_and_scrolls_between_fixed_actions() {
        for (w, h) in [(860.0, 560.0), (1440.0, 900.0), (1920.0, 1080.0)] {
            for (modal, width) in [
                (ActiveModal::Sandbox, 920.0_f32),
                (ActiveModal::Connect, 640.0),
            ] {
                let mut state = DesktopState::default();
                state.app.active_modal = Some(modal);
                let mut rt = Runtime::new(state, fixture, (w, h), Env::new(true, 1.0));
                rt.frame(0.0);
                let [x, y, pw, ph] = rt.presented("review-panel").unwrap().0;
                let close = rt.presented("close").unwrap().0;
                let save = rt.presented("save").unwrap().0;
                let scroll = rt.presented("review-scroll").unwrap().0;
                let content = rt.presented("content").unwrap().0;
                assert_eq!(pw, width.min(w - 2.0 * EDGE), "{modal:?} {w}");
                assert!(x >= EDGE && y >= EDGE && y + ph <= h - EDGE);
                assert!(
                    (h * 0.80).min(780.0) - 1.0 <= ph && ph <= (h * 0.88).min(780.0) + 1.0,
                    "{modal:?} {h}: {ph}"
                );
                assert!(content[0] >= x + INSET && content[0] + content[2] <= x + pw - INSET);
                assert!(close[1] >= y && close[1] + close[3] < scroll[1]);
                assert!(save[1] > scroll[1] + scroll[3] && save[1] + save[3] < y + ph);
                assert!(save[3] >= ACTION_HEIGHT && save[0] + save[2] <= x + pw - INSET);
                assert_eq!(rt.scroll_max_f64("review-scroll").unwrap().0, 0.0);
                let warnings = rt.overflow_warnings();
                assert!(warnings.is_empty(), "{modal:?} {w}: {warnings:?}");
                rt.wheel(w / 2.0, h / 2.0, -160.0);
                rt.frame(0.1);
                assert!(rt.scroll_offset_f64("review-scroll").unwrap().1 > 0.0);
                assert_eq!(rt.presented("close").unwrap().0, close);
                assert_eq!(rt.presented("save").unwrap().0, save);
            }
        }
    }

    #[test]
    fn keyboard_and_backdrop_restore_focus_without_idle_wakes() {
        let mut rt = Runtime::new(
            DesktopState::default(),
            fixture,
            (860.0, 560.0),
            Env::new(true, 1.0),
        );
        let key = |key| KeyEvent {
            key,
            mods: Mods::NONE,
        };
        rt.frame(0.0);
        rt.key(key(Key::Tab));
        rt.frame(0.5);
        for escape in [true, false] {
            assert_eq!(rt.presented_focus_key(), Some("open"));
            rt.key(key(Key::Enter));
            rt.frame(0.0);
            rt.frame(0.6);
            assert_eq!(rt.presented_focus_key(), Some("close"));
            rt.key(key(Key::Tab));
            rt.frame(0.5);
            assert_eq!(rt.presented_focus_key(), Some("save"));
            rt.key(key(Key::Tab));
            rt.frame(0.5);
            assert_eq!(rt.presented_focus_key(), Some("close"));
            if escape {
                rt.key(key(Key::Escape));
            } else {
                rt.pointer_down(8.0, 8.0);
                rt.pointer_up(8.0, 8.0);
            }
            rt.frame(0.0);
            rt.frame(0.6);
            assert!(rt.state.app.active_modal.is_none());
            assert_eq!(rt.presented_focus_key(), Some("open"));
            assert!(!rt.animating());
            assert_eq!(rt.next_wake(), None);
        }
    }

    #[test]
    fn shared_headers_keep_their_close_actions_and_scaled_titles() {
        for (modal, key, title, close_key) in [
            (
                Some(ActiveModal::Connect),
                "connect",
                "Connect to Pi Pocket Server",
                "modal-close-Connect to Pi Pocket Server",
            ),
            (
                Some(ActiveModal::Artifacts),
                "artifacts",
                "All Artifacts",
                "modal-close-All Artifacts",
            ),
            (
                None,
                "history-search",
                "Prompt History",
                "modal-close-Prompt History",
            ),
        ] {
            let mut st = DesktopState::new_with_demo(None, None, true);
            st.apply_scene("chat");
            st.app.font_size = 20.0;
            st.app.active_modal = modal;
            if st.app.active_modal.is_none() {
                st.open_overlay(Overlay::HistorySearch);
            }
            let k = build_kit_cached_for_state(&st);
            let mut rt = Runtime::new(
                st,
                crate::ui::render_root,
                (1280.0, 900.0),
                Env::new(true, 1.0),
            );
            rt.frame(0.0);
            rt.frame(0.6);
            let elements = rt.elements();
            let by_key = |key: &str| {
                elements
                    .iter()
                    .find(|e| e.key.as_deref() == Some(key))
                    .unwrap()
            };
            let panel = by_key(&format!("{key}-panel"));
            assert_eq!(panel.radius, k.ext::<PocketTokens>().r_window, "{key}");
            assert_eq!(panel.role, "dialog");
            assert_eq!(panel.fill.a, 1.0);
            assert_eq!(
                by_key(&format!("{key}-scrim")).rect,
                [0.0, 0.0, 1280.0, 900.0],
                "{key}"
            );
            let close = by_key(close_key);
            assert_eq!(close.rect[2..], [36.0, 36.0]);
            assert!(close.focusable && close.role == "button");
            assert!(
                close
                    .accessible_name
                    .as_deref()
                    .or(close.label.as_deref())
                    .is_some_and(|name| name.starts_with("Close"))
            );
            assert!(
                elements.iter().any(|e| e.text.as_deref() == Some(title)
                    && e.text_style
                        .as_ref()
                        .is_some_and(|s| s.size == k.text(TITLE).size)),
                "{title}"
            );
            rt.click(close_key);
            rt.frame(0.3);
            assert!(
                rt.state.overlay.is_none() && rt.state.app.active_modal.is_none(),
                "{key}"
            );
        }
    }
}
