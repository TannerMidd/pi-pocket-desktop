use rune::El;
use rune_kit::Kit;

use crate::app_state::DesktopState;
use crate::theme_kit::PocketTokens;
use crate::ui::controls::Action;
use crate::ui::modal;
pub(crate) use crate::ui::sheets_settings::widgets::badge_pill;

use super::KEY_NEW_FOLDER;

// ---------------------------------------------------------------------------
// Shared Modal Shell
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
pub(crate) fn push_modal<F>(
    overlays: &mut Vec<El>,
    key: &str,
    width: f32,
    max_h: f32,
    top_aligned: bool,
    t: &PocketTokens,
    card: El,
    on_dismiss: F,
) where
    F: Fn(&mut DesktopState) + 'static,
{
    overlays.push(modal::shell(
        key,
        width,
        max_h,
        top_aligned,
        t,
        card,
        on_dismiss,
    ));
}

pub(crate) fn modal_header_with_icon(
    icon: &'static rune::Icon,
    title: &str,
    subtitle: Option<&str>,
    k: &Kit,
    t: &PocketTokens,
    on_close: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let close = modal::close_button(format!("modal-close-{title}"), "Close", k, on_close);
    modal::header(icon, t.brand, title, subtitle, [], close, k)
}

pub(crate) fn close_active_modal(st: &mut DesktopState) {
    st.reset_settings_workspace_if_open();
    st.app.active_modal = None;
    st.app.preview_palette_id = None;
    st.surface_text_edits.remove(KEY_NEW_FOLDER);
}

// ---------------------------------------------------------------------------
// Shared Primitives & Formatters
// ---------------------------------------------------------------------------

pub(crate) fn checkbox_box(checked: bool, k: &Kit, _t: &PocketTokens) -> El {
    pp_design::Checkbox::indicator_visual(&k.ext::<pp_design::DesignTokens>(), checked, false)
}

pub(crate) fn primary_button(
    label: &str,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    Action::primary(label).build(k, t, on_press)
}

pub(crate) fn secondary_icon_button(
    icon: &'static rune::Icon,
    label: &str,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    Action::secondary(label)
        .icon(icon, 15.0)
        .build(k, t, on_press)
}

pub(crate) fn secondary_button(
    label: &str,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    Action::secondary(label).build(k, t, on_press)
}

pub(crate) fn path_basename(path: &str) -> &str {
    path.trim_end_matches('/')
        .rsplit('/')
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or(path)
}

pub(crate) fn format_context_window(tokens: u64) -> String {
    if tokens >= 1_000_000 {
        if tokens.is_multiple_of(1_000_000) {
            format!("{}M", tokens / 1_000_000)
        } else {
            format!("{:.1}M", tokens as f64 / 1_000_000.0)
        }
    } else if tokens >= 1_000 {
        format!("{}k", tokens / 1_000)
    } else {
        tokens.to_string()
    }
}
