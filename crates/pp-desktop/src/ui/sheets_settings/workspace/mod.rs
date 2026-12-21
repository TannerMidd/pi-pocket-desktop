//! Unified Settings workspace: one modal-style workspace for `Settings`, `Appearance`, and
//! `Notifications`, with a category rail, live search, and fixed header/footer around a
//! scrollable pane.

mod search;
#[cfg(test)]
mod tests;

use std::rc::Rc;

use pp_protocol::types::GuardDisplayState;
use pp_state::{ActiveModal, AppAction};
use rune::{
    Color, El, Key, KeyEvent, Mods, Orientation, ScrollSpec, TextStyle, Tx, col, el, row, text,
};
use rune_kit::{Kit, TextInput};

use crate::app_state::{DesktopState, SettingsSection, is_workspace_modal, section_for_modal};
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketScrollBar, PocketTokens};
use crate::ui::icons;
use crate::ui::modal;
use crate::ui::overlays::OverlayGeometry;
use crate::ui::sheets_settings::widgets::{secondary_btn, sheet_button, sheet_button_tx};

use self::search::{filter_entries, render_search_results};

const WORKSPACE_KEY: &str = "settings-workspace";
pub(super) const SCROLL_KEY: &str = "settings-workspace-scroll";
const SIDEBAR_TITLE: TextStyle = pp_design::TypeScale::chrome().title;
const PANE_TITLE: TextStyle = TextStyle::new(21.0, 650.0).lh(27.0);

pub(crate) fn render_settings_workspace(
    s: &DesktopState,
    k: &Kit,
    geometry: OverlayGeometry,
    modal_variant: ActiveModal,
) -> El {
    let t = k.ext::<PocketTokens>();
    let section = section_for_modal(s, modal_variant);
    let query = s.settings_ws.search_query().to_string();
    let searching = !query.is_empty();

    let theme = crate::theme_kit::PocketTheme::from_state(s);
    let chrome = (s.fixed_chrome_key(&theme), crate::ui::motion::reduced());
    let summaries = SettingsSection::ALL.map(|section| section_summary(s, section));
    let session = session_anchor_text(s);
    // Fixed rail metrics do not depend on the reading density. Include the full
    // editor state so selection, composition and focus remain live on cache hits.
    let sidebar = rune::memo(
        "settings-workspace-sidebar",
        (
            chrome,
            section,
            &summaries,
            &session,
            &s.settings_ws.search_edit,
            &s.app.server_meta.pocket_version,
        ),
        || render_sidebar(s, k, &t, section, &query, &summaries, &session),
    );
    let card = row()
        .key("settings-workspace-card")
        .w_full()
        .h_full()
        .min_w(0.0)
        .min_h(0.0)
        .child(sidebar)
        .child(render_main(s, k, &t, section, &query, searching));
    // Staged Escape for the workspace modal layer: inner disclosure, then search, then close.
    // Not attached when another overlay/launcher owns the top layer.
    let card = if !s.app.launcher_open && s.overlay.is_none() {
        card.on_escape(|st: &mut DesktopState, tx: &mut Tx| {
            if handle_settings_workspace_escape(st, tx) {
                return;
            }
            close_settings_workspace(st);
        })
    } else {
        card
    };

    modal::workspace_shell(
        WORKSPACE_KEY,
        geometry.window,
        geometry.top_inset,
        &t,
        card,
        close_settings_workspace,
    )
}

fn close_settings_workspace(st: &mut DesktopState) {
    st.reset_settings_workspace_after_close();
    st.app.active_modal = None;
}

/// Resets workspace transients when the modal closes through the global Escape handler.
pub(crate) fn reset_settings_workspace_state(st: &mut DesktopState) {
    st.reset_settings_workspace_after_close();
}

/// Esc unwind inside the workspace: inline disclosure, then search filter, then let the caller
/// close the workspace.
pub(crate) fn handle_settings_workspace_escape(st: &mut DesktopState, tx: &mut Tx) -> bool {
    if st.app.launcher_open || st.overlay.is_some() {
        return false;
    }
    let Some(modal_variant) = st.app.active_modal else {
        return false;
    };
    if !is_workspace_modal(modal_variant) {
        return false;
    }
    let section = section_for_modal(st, modal_variant);
    if section == SettingsSection::Assistant && st.settings_ws.recording_assistant_shortcut {
        st.settings_ws.recording_assistant_shortcut = false;
        st.settings_ws.shortcut_status = None;
        tx.focus("settings-assistant-shortcut", true);
        return true;
    }
    if section == SettingsSection::Models && st.settings_ws.default_model_open {
        st.settings_ws.default_model_open = false;
        st.settings_ws.default_model_filter.clear();
        tx.focus("settings-default-model-picker", true);
        tx.scroll_into_view_in(SCROLL_KEY, "settings-default-model-picker");
        return true;
    }
    if !st.settings_ws.search_query().is_empty() {
        st.settings_ws.search_edit.clear();
        tx.focus("settings-search-input", true);
        return true;
    }
    false
}

/// Global key hook for the workspace: `/` outside text edits focuses the Settings filter.
pub(crate) fn handle_settings_workspace_key(
    st: &mut DesktopState,
    ev: &KeyEvent,
    tx: &mut Tx,
) -> bool {
    if st.app.launcher_open || st.overlay.is_some() {
        return false;
    }
    let Some(modal_variant) = st.app.active_modal else {
        return false;
    };
    if !is_workspace_modal(modal_variant) || tx.text_focused() {
        return false;
    }
    let is_slash = matches!(&ev.key, Key::Text(t) if t == "/");
    if is_slash && ev.mods == Mods::NONE {
        tx.focus("settings-search-input", true);
        return true;
    }
    false
}

fn select_section(st: &mut DesktopState, section: SettingsSection) {
    let previous_modal = st.app.active_modal;
    let previous_section = previous_modal
        .filter(|modal| is_workspace_modal(*modal))
        .map(|modal| section_for_modal(st, modal));
    let was_normalized = previous_modal == Some(ActiveModal::Settings);
    st.settings_ws.section = section;
    // Direct Appearance/Notifications entries pin the category through their variant. Once the
    // person picks a category, the workspace owns it via the Settings variant.
    st.app.active_modal = Some(ActiveModal::Settings);
    st.settings_ws.search_edit.clear();
    st.settings_ws.pending_focus = None;
    if section != SettingsSection::Models {
        st.settings_ws.default_model_open = false;
        st.settings_ws.default_model_filter.clear();
    }
    if section != SettingsSection::Assistant {
        st.settings_ws.recording_assistant_shortcut = false;
        st.settings_ws.shortcut_status = None;
    }
    let server_section = matches!(section, SettingsSection::Models | SettingsSection::Runtime);
    let previous_server = previous_section.is_some_and(|previous| {
        matches!(previous, SettingsSection::Models | SettingsSection::Runtime)
    });
    if server_section && (!was_normalized || !previous_server) {
        st.sync_auto_compact_edit();
        st.dispatch(AppAction::LoadProviders);
    }
}

/// Navigates to a search result without mutating any setting: reveals the category pane,
/// focuses the matching control, and scrolls it into view.
pub(super) fn navigate_to_entry(
    st: &mut DesktopState,
    tx: &mut Tx,
    section: SettingsSection,
    target: &str,
) {
    select_section(st, section);
    tx.focus(target.to_string(), true);
    tx.scroll_into_view_in(SCROLL_KEY, target.to_string());
}

fn notifications_summary(s: &DesktopState) -> String {
    let p = s.app.notify_prefs;
    let kinds_on = [p.done, p.approval, p.limit, p.stalled, p.mention, p.chat]
        .into_iter()
        .filter(|on| *on)
        .count();
    let os_text = if p.enabled {
        if kinds_on == 6 {
            "OS on".to_string()
        } else {
            format!("OS {kinds_on}/6")
        }
    } else {
        "OS off".to_string()
    };
    let pop_text = if p.in_app_completions {
        "Pop-ups on"
    } else {
        "Pop-ups off"
    };
    format!("{os_text} · {pop_text}")
}

fn models_summary(s: &DesktopState) -> String {
    let active_key = s
        .app
        .active_room()
        .and_then(|r| r.agent.model.as_ref())
        .map(|m| format!("{}/{}", m.provider, m.model_id));
    if let Some(key) = active_key.as_deref()
        && let Some(tokens) = s.app.server_meta.model_auto_compact_at.get(key)
    {
        return format!("Auto-compact {}", pp_state::format_token_count(*tokens));
    }
    if let Some(spec) = s.app.server_meta.default_model.as_ref() {
        if let Some(model) = s
            .app
            .models
            .iter()
            .find(|m| m.provider == spec.provider && m.id == spec.model_id)
        {
            if !model.name.trim().is_empty() {
                return model.name.clone();
            }
            return model.id.clone();
        }
        return spec.model_id.clone();
    }
    "Model default".to_string()
}

fn runtime_summary(s: &DesktopState) -> String {
    let wait = if s.app.server_meta.limit_wait_hours == 0 {
        "Wait off".to_string()
    } else {
        format!("Wait {}h", s.app.server_meta.limit_wait_hours)
    };
    let guard = match s.app.guard.display_state() {
        GuardDisplayState::Active => "Guard on",
        GuardDisplayState::Failed => "Guard failed",
        GuardDisplayState::Off => "Guard off",
    };
    format!("{wait} · {guard}")
}

fn assistant_summary(s: &DesktopState) -> String {
    if !crate::app_state::pip_available(s) {
        return "Needs PiP".to_string();
    }
    if !s.app.assistant_mode {
        return "Off".to_string();
    }
    let platform = crate::assistant_shortcut::host_key_platform();
    let sc = crate::assistant_shortcut::shortcut_text(
        &s.resolved_assistant_shortcut(platform),
        platform,
    );
    if s.app.assistant_speak && s.assistant.pippen_ready() {
        format!("{sc} · Spoken on")
    } else {
        sc
    }
}

fn section_summary(s: &DesktopState, section: SettingsSection) -> String {
    match section {
        SettingsSection::Notifications => notifications_summary(s),
        SettingsSection::Appearance => {
            format!("{} · {}px", s.active_look_label(), s.app.font_size)
        }
        SettingsSection::Assistant => assistant_summary(s),
        SettingsSection::Models => models_summary(s),
        SettingsSection::Runtime => runtime_summary(s),
    }
}

fn section_icon(section: SettingsSection) -> &'static rune::Icon {
    match section {
        SettingsSection::Notifications => &icons::PULSE,
        SettingsSection::Appearance => &icons::PALETTE,
        SettingsSection::Assistant => &icons::MIC,
        SettingsSection::Models => &icons::SLIDERS,
        SettingsSection::Runtime => &icons::SHIELD,
    }
}

fn nav_arrow_target(ev: &KeyEvent, index: usize, len: usize) -> Option<usize> {
    if ev.mods != Mods::NONE || len <= 1 {
        return None;
    }
    match ev.key {
        Key::Down => Some((index + 1) % len),
        Key::Up => Some((index + len - 1) % len),
        Key::Home => Some(0),
        Key::End => Some(len - 1),
        _ => None,
    }
}

fn render_sidebar(
    s: &DesktopState,
    k: &Kit,
    t: &PocketTokens,
    active_section: SettingsSection,
    query: &str,
    summaries: &[String],
    session: &(String, String),
) -> El {
    let version = s
        .app
        .server_meta
        .pocket_version
        .as_deref()
        .map(|v| format!("v{v}"))
        .unwrap_or_default();

    let search_input = TextInput::new(&s.settings_ws.search_edit)
        .placeholder("Filter settings…")
        .label("Filter settings")
        .leading_icon(k.glyph.search)
        .width(None)
        .height(36.0)
        .text_style(crate::ui::controls::editor_style(
            pp_design::TypeScale::chrome().ui,
        ))
        .on_edit(|st: &mut DesktopState| &mut st.settings_ws.search_edit)
        .on_change(|_: &mut DesktopState, tx: &mut Tx| {
            tx.scroll_to_instant(SCROLL_KEY, 0.0, 0.0);
        })
        .on_key_preview(|st: &mut DesktopState, ev: &KeyEvent, tx: &mut Tx| {
            if ev.mods != Mods::NONE {
                return false;
            }
            match &ev.key {
                Key::Escape => {
                    if st.app.launcher_open || st.overlay.is_some() {
                        return false;
                    }
                    if handle_settings_workspace_escape(st, tx) {
                        return true;
                    }
                    close_settings_workspace(st);
                    true
                }
                Key::Enter => {
                    if st.settings_ws.search_query().is_empty() {
                        return false;
                    }
                    let entries = filter_entries(st, st.settings_ws.search_query());
                    if let Some(entry) = entries.first() {
                        navigate_to_entry(st, tx, entry.section, &entry.target);
                    }
                    true
                }
                Key::Down => {
                    let entries = filter_entries(st, st.settings_ws.search_query());
                    if entries.is_empty() {
                        false
                    } else {
                        tx.focus("settings-search-result-0", true);
                        true
                    }
                }
                _ => false,
            }
        });

    let search_trailing = if query.trim().is_empty() {
        let design = k.ext::<pp_design::DesignTokens>();
        pp_design::Keycap::new("/")
            .build(pp_design::Ds::new(k, &design))
            .key("settings-search-hint")
            .a11y_hidden()
    } else {
        row()
            .key("settings-search-clear")
            .size(24.0, 24.0)
            .center()
            .radius(t.r_row)
            .hover_fill(k.c.hover)
            .press_fill(k.c.pressed)
            .help("Clear filter")
            .child(icons::svg(&icons::CLOSE, 11.5, t.muted).a11y_hidden())
    };
    let search_input = if query.trim().is_empty() {
        search_input.trailing(search_trailing).build(k)
    } else {
        let clear_btn = sheet_button_tx(
            search_trailing,
            "Clear filter",
            false,
            k,
            |st: &mut DesktopState, tx: &mut Tx| {
                st.settings_ws.search_edit.clear();
                tx.focus("settings-search-input", true);
                tx.scroll_to_instant(SCROLL_KEY, 0.0, 0.0);
            },
        );
        search_input.trailing(clear_btn).build(k)
    };

    let search_field = el()
        .key("settings-search-input")
        .w_full()
        .min_w(0.0)
        .child(search_input);

    let sidebar_header = col()
        .key("settings-workspace-sidebar-header")
        .w_full()
        .min_w(0.0)
        .px(16.0)
        .pt(16.0)
        .pb(10.0)
        .gap(10.0)
        .child(
            row()
                .key("settings-sidebar-title-row")
                .w_full()
                .min_w(0.0)
                .items_center()
                .justify_between()
                .gap(8.0)
                .child(
                    text("Settings")
                        .font(k.text(SIDEBAR_TITLE))
                        .color(t.text)
                        .truncate(),
                )
                .child(text(version).font(k.ty.small.mono()).color(t.muted)),
        )
        .child(search_field);

    let nav_keys: Rc<[String]> = SettingsSection::ALL
        .iter()
        .map(|section| section.nav_key())
        .collect();
    let mut tabs: Vec<El> = Vec::with_capacity(SettingsSection::ALL.len());
    for (idx, &section) in SettingsSection::ALL.iter().enumerate() {
        let active = section == active_section;
        let summary = &summaries[idx];
        let tab_body = row()
            .key(section.nav_key())
            .w_full()
            .min_w(0.0)
            .min_h(48.0)
            .px(8.0)
            .py(8.0)
            .gap(9.0)
            .items_center()
            .radius(t.r_row)
            .fill(if active {
                t.card_raised
            } else {
                Color::TRANSPARENT
            })
            .hover_fill(if active { t.card_raised } else { k.c.hover })
            .press_fill(k.c.pressed)
            .child(
                el().w(3.0)
                    .h(28.0)
                    .radius(t.r_pill)
                    .fill(if active { t.brand } else { Color::TRANSPARENT })
                    .a11y_hidden(),
            )
            .child(
                icons::svg(
                    section_icon(section),
                    14.0,
                    if active { t.brand } else { t.muted },
                )
                .a11y_hidden(),
            )
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(1.0)
                    .child(
                        text(section.title())
                            .font(k.ty.ui_medium)
                            .color(if active { t.text } else { t.body })
                            .truncate(),
                    )
                    .child(
                        text(summary)
                            .font(k.ty.small)
                            .color(if active { t.body } else { t.muted })
                            .truncate()
                            .a11y_hidden(),
                    ),
            );
        let keys = Rc::clone(&nav_keys);
        let tab = sheet_button_tx(
            tab_body,
            section.title(),
            false,
            k,
            move |st: &mut DesktopState, tx: &mut Tx| {
                select_section(st, section);
                tx.scroll_to_instant(SCROLL_KEY, 0.0, 0.0);
            },
        )
        .description(summary.as_str())
        .role("tab")
        .checked(active)
        .position_in_set(idx + 1, SettingsSection::ALL.len())
        .controls(format!("settings-panel-{}", section.id()))
        .on_key(move |st: &mut DesktopState, ev: &KeyEvent, tx: &mut Tx| {
            let Some(target_idx) = nav_arrow_target(ev, idx, keys.len()) else {
                return false;
            };
            let target_key = keys[target_idx].clone();
            let target_section = SettingsSection::ALL[target_idx];
            select_section(st, target_section);
            tx.focus(target_key, true);
            tx.scroll_to_instant(SCROLL_KEY, 0.0, 0.0);
            true
        });
        tabs.push(tab);
    }

    let nav = col()
        .key("settings-workspace-nav-scroll")
        .w_full()
        .min_w(0.0)
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(
            col()
                .key("settings-workspace-nav")
                .w_full()
                .min_w(0.0)
                .px(10.0)
                .py(4.0)
                .gap(14.0)
                .child(
                    col()
                        .key("settings-nav-device")
                        .w_full()
                        .min_w(0.0)
                        .gap(2.0)
                        .child(
                            text("THIS DEVICE")
                                .font(k.ty.small_medium)
                                .color(t.muted)
                                .px(8.0)
                                .py(4.0),
                        )
                        .child(tabs.remove(0))
                        .child(tabs.remove(0))
                        .child(tabs.remove(0)),
                )
                .child(
                    col()
                        .key("settings-nav-server")
                        .w_full()
                        .min_w(0.0)
                        .gap(2.0)
                        .child(
                            text("SERVER")
                                .font(k.ty.small_medium)
                                .color(t.muted)
                                .px(8.0)
                                .py(4.0),
                        )
                        .child(tabs.remove(0))
                        .child(tabs.remove(0)),
                ),
        )
        .pocket_scroll_bar(k);
    let nav = col()
        .key("settings-nav-tablist")
        .w_full()
        .min_w(0.0)
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .role("tablist")
        .label("Settings categories")
        .orientation(Orientation::Vertical)
        .child(nav);

    let session_anchor = render_session_anchor(&session.0, &session.1, k, t);

    col()
        .key("settings-workspace-sidebar")
        .w(240.0)
        .h_full()
        .min_h(0.0)
        .shrink()
        .fill(t.card)
        .border_sides([0.0, 1.0, 0.0, 0.0], t.hair)
        .child(sidebar_header)
        .child(nav)
        .child(session_anchor)
}

fn session_anchor_text(s: &DesktopState) -> (String, String) {
    let room = s.app.active_room();
    let title = room
        .map(|r| r.header.title.trim().to_string())
        .filter(|title| !title.is_empty())
        .unwrap_or_else(|| "No active session".to_string());
    let model_line = room
        .map(|room| {
            let name = room
                .agent
                .model_name
                .as_deref()
                .map(str::trim)
                .filter(|n| !n.is_empty())
                .map(str::to_string)
                .or_else(|| room.agent.model.as_ref().map(|m| m.model_id.clone()))
                .unwrap_or_else(|| "No model".to_string());
            let level = room.agent.thinking_level.trim();
            if level.is_empty() || !room.agent.reasoning.unwrap_or(false) {
                name
            } else {
                format!("{name} · {level}")
            }
        })
        .unwrap_or_else(|| "No model".to_string());

    (title, model_line)
}

fn render_session_anchor(title: &str, model_line: &str, k: &Kit, t: &PocketTokens) -> El {
    col()
        .key("settings-workspace-session")
        .w_full()
        .min_w(0.0)
        .px(16.0)
        .py(12.0)
        .gap(2.0)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
        .child(
            text("ACTIVE SESSION")
                .font(k.ty.small_medium)
                .color(t.muted),
        )
        .child(
            text(title)
                .key("settings-session-title")
                .font(k.ty.ui_medium)
                .color(t.text)
                .truncate(),
        )
        .child(
            text(model_line)
                .key("settings-session-model")
                .font(k.ty.small.mono())
                .color(t.muted)
                .truncate(),
        )
}

fn render_main(
    s: &DesktopState,
    k: &Kit,
    t: &PocketTokens,
    section: SettingsSection,
    query: &str,
    searching: bool,
) -> El {
    let header = render_pane_header(s, k, t, section, query, searching);
    let body = if searching {
        render_search_results(s, k, t, query)
    } else {
        match section {
            SettingsSection::Notifications => {
                crate::ui::sheets_tools::render_notifications_pane(s, k, t)
            }
            SettingsSection::Appearance => {
                crate::ui::overlays::appearance::render_appearance_pane(s, k, t)
            }
            SettingsSection::Assistant => super::settings::render_assistant_pane(s, k, t),
            SettingsSection::Models => super::settings::render_models_pane(s, k, t),
            SettingsSection::Runtime => super::settings::render_runtime_pane(s, k, t),
        }
    };
    let scroll = col()
        .key(SCROLL_KEY)
        .w_full()
        .min_w(0.0)
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(body)
        .pocket_scroll_bar(k);
    let footer = render_footer(s, k, t, section, searching);
    col()
        .key(format!("settings-panel-{}", section.id()))
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .min_h(0.0)
        .fill(t.panel)
        .child(header)
        .child(scroll)
        .child(footer)
}

fn render_pane_header(
    s: &DesktopState,
    k: &Kit,
    t: &PocketTokens,
    section: SettingsSection,
    query: &str,
    searching: bool,
) -> El {
    let version_line = s
        .app
        .server_meta
        .pocket_version
        .as_deref()
        .map(|v| format!("Server · v{v}"))
        .unwrap_or_else(|| "Server".to_string());
    let scope_line = if matches!(
        section,
        SettingsSection::Notifications | SettingsSection::Appearance | SettingsSection::Assistant
    ) {
        "This device".to_string()
    } else {
        version_line
    };
    let crumb = if searching {
        format!("Search / “{}”", query.trim())
    } else {
        format!("{scope_line} / {}", section.title())
    };
    let title = if searching {
        "Matching settings"
    } else {
        section.title()
    };
    let subtitle = if searching {
        "Jump directly to a control across device and server settings."
    } else {
        section.subtitle()
    };

    let back_body = row()
        .key("settings-workspace-back")
        .min_h(36.0)
        .px(12.0)
        .py(6.0)
        .gap(8.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .hover_fill(k.c.hover)
        .press_fill(k.c.pressed)
        .motion(crate::ui::motion::control())
        .help("Close Settings and return to chat (Esc)")
        .child(icons::svg(&icons::ARROW_LEFT, 14.0, t.muted).a11y_hidden())
        .child(text("Back to chat").font(k.ty.ui_medium).color(t.text))
        .child(
            el().px(5.0)
                .py(1.0)
                .radius(t.r_row)
                .fill(t.well)
                .border(1.0, t.hair)
                .a11y_hidden()
                .child(text("Esc").font(k.ty.small.mono()).color(t.muted)),
        );
    let back_btn = sheet_button(
        back_body,
        "Back to chat",
        false,
        k,
        close_settings_workspace,
    );

    row()
        .key("settings-workspace-header")
        .w_full()
        .min_w(0.0)
        .shrink()
        .px(24.0)
        .py(14.0)
        .gap(14.0)
        .items_center()
        .justify_between()
        .flex_wrap()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(
            col()
                .key("settings-pane-heading")
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(
                    text(crumb)
                        .key("settings-pane-crumb")
                        .font(k.ty.small)
                        .color(t.muted)
                        .truncate(),
                )
                .child(
                    text(title)
                        .key("settings-pane-title")
                        .font(k.text(PANE_TITLE))
                        .color(t.text)
                        .flow(),
                )
                .child(
                    text(subtitle)
                        .key("settings-pane-subtitle")
                        .font(k.ty.small)
                        .color(t.muted)
                        .flow(),
                ),
        )
        .child(back_btn)
}

fn render_footer(
    s: &DesktopState,
    k: &Kit,
    t: &PocketTokens,
    section: SettingsSection,
    searching: bool,
) -> El {
    let note = section.footer_note();
    let show_test = !searching && section == SettingsSection::Notifications;
    let actions = if show_test {
        crate::ui::sheets_tools::render_notifications_test_button(s, k, t)
    } else {
        secondary_btn(
            "settings-workspace-done",
            "Done",
            k,
            t,
            close_settings_workspace,
        )
    };
    row()
        .key("settings-workspace-footer")
        .w_full()
        .min_w(0.0)
        .shrink()
        .px(24.0)
        .py(12.0)
        .gap(12.0)
        .items_center()
        .justify_between()
        .flex_wrap()
        .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
        .child(
            text(note)
                .key("settings-workspace-footer-note")
                .font(k.ty.small)
                .color(t.muted)
                .flow(),
        )
        .child(actions)
}
