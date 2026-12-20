use rune::{Color, El, Icon, col, el, row, text};
use rune_kit::Kit;

use super::sheets_settings::widgets::sheet_button;
use super::{icons, motion};
use crate::app_state::DesktopState;
use crate::theme_kit::PocketTokens;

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
    let panel = if key == "launcher" {
        motion::launcher(panel)
    } else {
        motion::panel(panel)
    };
    let frame = col()
        .key(format!("{key}-frame"))
        .transition(rune::Transition::none())
        .w(width)
        .max_w_frac(0.92)
        .max_h_frac(0.90)
        .min_h(0.0)
        .shrink()
        .child(panel);
    let position = if top_aligned {
        col().pt(68.0).px(24.0).pb(24.0).items_center()
    } else {
        col().padding(24.0).center()
    };
    // Keep the backdrop and panel as siblings so their entrance fades do not multiply.
    let scrim = motion::backdrop(
        el().key(format!("{key}-scrim"))
            .absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .fill(t.desk.alpha(0.62))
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
            .size(28.0, 28.0)
            .center()
            .radius(t.r_control)
            .hover_fill(k.c.hover)
            .press_fill(k.c.pressed)
            .motion(motion::control())
            .help("Close")
            .child(icons::svg(&icons::CLOSE, 14.5, t.muted).a11y_hidden()),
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
        .size(28.0, 28.0)
        .center()
        .radius(t.r_card)
        .fill(accent.alpha(0.12))
        .border(1.0, accent.alpha(0.28))
        .child(icons::svg(icon, 14.5, accent).a11y_hidden());
    let mut heading = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(2.0)
        .child(text(title).font(k.ty.body_medium).color(t.text).truncate());
    if let Some(sub) = subtitle {
        heading = heading.child(text(sub).font(k.ty.small).color(t.muted).truncate());
    }
    row()
        .w_full()
        .px(16.0)
        .py(12.0)
        .gap(10.0)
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
    use pp_state::ActiveModal;
    use rune::{Env, Runtime};

    #[test]
    fn shared_headers_keep_their_close_actions_and_scaled_titles() {
        for (modal, key, title, close_key) in [
            (
                Some(ActiveModal::Settings),
                "settings-studio",
                "Server Settings",
                "settings-studio-close",
            ),
            (
                Some(ActiveModal::Appearance),
                "appearance",
                "Appearance & Layout",
                "modal-close-Appearance & Layout",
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
            assert_eq!(
                by_key(&format!("{key}-scrim")).rect,
                [0.0, 0.0, 1280.0, 900.0],
                "{key}"
            );
            let close = by_key(close_key);
            assert_eq!(close.rect[2..], [28.0, 28.0]);
            assert!(close.focusable && close.role == "button");
            assert!(
                elements.iter().any(|e| e.text.as_deref() == Some(title)
                    && e.text_style
                        .as_ref()
                        .is_some_and(|s| s.size == k.ty.body_medium.size)),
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
