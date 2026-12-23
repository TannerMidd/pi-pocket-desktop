use pp_protocol::types::{ExtensionModuleRow, ExtensionsResponse, GuardDisplayState, GuardStatus};
use pp_state::AppAction;
use rune::{
    Color, Cursor, El, Key, KeyEvent, Mods, Orientation, ScrollSpec, Tx, col, el, row, text,
};
use rune_kit::{Kit, headless};
use serde_json::json;

use crate::app_state::setup::switch_question;
use crate::app_state::{DesktopState, Overlay};
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketScrollBar, PocketTokens};
use crate::ui::sheets_settings::widgets::kit_focus_ring;
use crate::ui::{icons, motion};
use crate::worker::BackendCommand;

use super::capabilities::render_capabilities_card;
use super::discover::request_gallery_review;
use super::settings_form::render_extension_settings_card;
use super::widgets::{
    badge_pill, badge_pill_icon, is_drop_in, primary_button, resolve_selected_file,
    secondary_button, secondary_icon_button, secondary_icon_button_disabled, wrapped_text,
};

const PIP_COMPACT_OPTIONS: &[(u64, &str)] = &[
    (0, "As sessions do"),
    (40_000, "40k"),
    (60_000, "60k"),
    (100_000, "100k"),
];

// ---------------------------------------------------------------------------
// Tab 0 Right Column: Extension Inspector
// ---------------------------------------------------------------------------

pub(super) fn render_inspector_pane(
    s: &DesktopState,
    ext: &ExtensionsResponse,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let selected_file = resolve_selected_file(s, ext);
    let selected_module = selected_file.and_then(|sf| ext.modules.iter().find(|m| m.file == sf));

    let content = if let Some(m) = selected_module {
        render_module_inspector(s, ext, m, k, t)
    } else {
        col().w_full().px(14.0).py(48.0).center().child(
            text("Select an extension from the list to inspect its settings and capabilities.")
                .font(k.ty.small)
                .color(t.muted),
        )
    };

    col()
        .key("ext-inspector-pane")
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .min_h(0.0)
        .child(
            col()
                .key("ext-inspector-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(content)
                .pocket_scroll_bar(k),
        )
}

fn render_module_inspector(
    s: &DesktopState,
    ext: &ExtensionsResponse,
    m: &ExtensionModuleRow,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let display_title = if m.title.trim().is_empty() {
        m.slug()
    } else {
        m.title.as_str()
    };
    let drop_in = is_drop_in(m);
    let source_label = if drop_in { "drop-in" } else { "built-in" };

    // Header section
    let status_pill = if m.required {
        badge_pill_icon(&icons::CHECK, 12.5, "Required", t.ok, t.ok_soft, k, t)
    } else if m.enabled {
        badge_pill_icon(&icons::CHECK, 12.5, "Enabled", t.ok, t.ok_soft, k, t)
    } else {
        badge_pill("Disabled", t.muted, t.card, k, t)
    };

    let mut header_badges = row()
        .gap(6.0)
        .items_center()
        .flex_wrap()
        .child(badge_pill(
            source_label,
            if drop_in { t.spark } else { t.link },
            t.card,
            k,
            t,
        ))
        .child(status_pill);

    if m.pip == Some(true) {
        header_badges = header_badges.child(badge_pill("PiP", t.brand, t.brand_soft, k, t));
    }

    let mut header_col = col()
        .key(format!("ext-header-{}", m.file))
        .w_full()
        .gap(6.0)
        .child(
            row()
                .w_full()
                .gap(8.0)
                .items_center()
                .justify_between()
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(2.0)
                        .child(
                            text(display_title)
                                .font(k.ty.body_medium)
                                .color(t.text)
                                .truncate(),
                        )
                        .child(text(&m.file).font(k.ty.mono).color(t.muted).truncate()),
                )
                .child(header_badges),
        );

    if let Some(path) = m.path.as_deref().filter(|p| !p.trim().is_empty()) {
        header_col = header_col.child(text(path).font(k.ty.mono).color(t.faint).truncate());
    }

    if !m.summary.trim().is_empty() {
        header_col = header_col.child(wrapped_text(&m.summary, k.ty.small, t.body));
    }

    let mut body = col()
        .key(format!("ext-inspector-body-{}", m.file))
        .w_full()
        .min_w(0.0)
        .px(28.0)
        .py(24.0)
        .gap(18.0)
        .child(header_col);

    // Error callout
    if let Some(err) = m.error.as_deref().filter(|e| !e.trim().is_empty()) {
        body = body.child(
            col()
                .key(format!("ext-err-callout-{}", m.file))
                .w_full()
                .min_w(0.0)
                .padding(16.0)
                .gap(8.0)
                .radius(t.r_card)
                .fill(t.err_soft)
                .border(1.0, t.err.alpha(0.45))
                .child(
                    row()
                        .gap(6.0)
                        .items_center()
                        .child(icons::svg(&icons::ALERT, 14.0, t.err))
                        .child(
                            text("Extension load error")
                                .font(k.ty.small_medium)
                                .color(t.err),
                        ),
                )
                .child(wrapped_text(err, k.ty.mono, t.err)),
        );
    }

    // Controls bar (Enable/Disable + Reload)
    let file_cl = m.file.clone();
    let next_enabled = !m.enabled;
    let confirm_reason = switch_question(m).map(|[reason, ..]| reason);

    let toggle_ctrl = if m.required {
        row()
            .key(format!("ext-toggle-req-{}", m.file))
            .px(11.0)
            .py(6.0)
            .gap(6.0)
            .items_center()
            .radius(t.r_control)
            .fill(t.card)
            .border(1.0, t.hair_strong)
            .child(icons::svg(&icons::CHECK, 12.5, t.ok))
            .child(
                text("Always enabled (required)")
                    .font(k.ty.small_medium)
                    .color(t.muted),
            )
    } else {
        let label = if m.enabled { "Disable" } else { "Enable" };
        let is_on = m.enabled;
        let indicator = if is_on {
            el().size(7.0, 7.0)
                .radius(t.r_round)
                .fill(t.ok)
                .a11y_hidden()
        } else {
            icons::svg(&icons::CHECK, 12.5, t.brand_fill_ink).a11y_hidden()
        };
        let visual = row()
            .key(format!("ext-toggle-{}", m.file))
            .min_h(38.0)
            .px(16.0)
            .py(8.0)
            .gap(8.0)
            .items_center()
            .radius(t.r_control)
            .fill(if is_on { t.card } else { t.brand_fill })
            .border(1.0, if is_on { t.hair_strong } else { t.brand_fill })
            .motion(motion::control())
            .hover_fill(if is_on { k.c.hover } else { t.brand_fill_hover })
            .press_fill(if is_on {
                k.c.pressed
            } else {
                t.brand_fill_pressed
            })
            .child(indicator)
            .child(text(label).font(k.ty.ui_medium).color(if is_on {
                t.text
            } else {
                t.brand_fill_ink
            }));
        headless::Button::new(kit_focus_ring(visual.cursor(Cursor::Pointer).hit(), k))
            .label(label)
            .press_on_return(true)
            .on_press(move |st: &mut DesktopState, tx: &mut Tx| {
                if let Some(reason) = confirm_reason {
                    st.ext_confirm_toggle =
                        Some((file_cl.clone(), next_enabled, reason.to_string()));
                    tx.focus("ext-confirm-no", true);
                } else {
                    st.ext_confirm_toggle = None;
                    st.dispatch(AppAction::SetExtensionEnabled {
                        file: file_cl.clone(),
                        enabled: next_enabled,
                    });
                }
            })
            .build()
    };

    let mut controls_bar = row()
        .key(format!("ext-controls-{}", m.file))
        .w_full()
        .gap(8.0)
        .items_center()
        .flex_wrap()
        .child(toggle_ctrl);

    if m.enabled {
        let reload_file = m.file.clone();
        controls_bar = controls_bar.child(secondary_icon_button(
            format!("ext-reload-{}", m.file),
            &icons::RELOAD,
            13.5,
            "Reload",
            k,
            t,
            move |st| {
                st.dispatch(AppAction::ReloadExtension(reload_file.clone()));
            },
        ));
    }

    if let Some(gal_name) = gallery_installed_name(s, m) {
        let name_src = gal_name.clone();
        let name_rev = gal_name.clone();
        let review_this = s.gallery_ui.review_busy.as_deref() == Some(gal_name.as_str());
        let review_any = s.gallery_ui.review_busy.is_some();
        controls_bar = controls_bar
            .child(secondary_icon_button(
                format!("ext-inspector-source-{}", m.file),
                &icons::EYE,
                13.0,
                "View source",
                k,
                t,
                move |st| {
                    st.gallery_ui.open_source(name_src.clone());
                    st.send_command(BackendCommand::LoadGallerySource {
                        name: name_src.clone(),
                    });
                },
            ))
            .child(secondary_icon_button_disabled(
                format!("ext-inspector-review-{}", m.file),
                &icons::SPARKLE,
                13.0,
                if review_this {
                    "Starting review…"
                } else {
                    "Ask Pi to review"
                },
                review_any,
                k,
                t,
                move |st| {
                    request_gallery_review(st, name_rev.clone());
                },
            ));
    } else if is_shareable_drop_in(s, ext, m) {
        let share_file = m.file.clone();
        controls_bar = controls_bar.child(secondary_icon_button(
            format!("ext-share-{}", m.file),
            &icons::EXTERNAL,
            13.0,
            "Share…",
            k,
            t,
            move |st| {
                st.gallery_ui.open_share(share_file.clone());
                st.send_command(BackendCommand::LoadGalleryShare {
                    file: share_file.clone(),
                });
            },
        ));
    }

    body = body.child(controls_bar);

    // P-232: "Open …" entry points & slash commands for enabled modules
    if m.enabled
        && let Some(entry_bar) = render_module_entry_points(s, m, k, t)
    {
        body = body.child(entry_bar);
    }

    // Browser UI status: modules in ServerMeta::ui without a native desktop port
    if crate::ext_ui::unsupported_module_for(&s.app.server_meta.ui, m.slug()).is_some() {
        let open_visual = row()
            .key(format!("ext-inspector-open-web-{}", m.file))
            .min_h(38.0)
            .px(16.0)
            .py(8.0)
            .gap(7.0)
            .items_center()
            .radius(t.r_control)
            .fill(t.brand_fill)
            .motion(motion::control())
            .hover_fill(t.brand_fill_hover)
            .press_fill(t.brand_fill_pressed)
            .help("Open Pi Pocket in your browser to use this extension's screens")
            .child(icons::svg(&icons::EXTERNAL, 13.5, t.brand_fill_ink).a11y_hidden())
            .child(
                text(crate::ext_ui::OPEN_IN_WEB_LABEL)
                    .font(k.ty.ui_medium)
                    .color(t.brand_fill_ink),
            );
        let open_btn =
            headless::Button::new(kit_focus_ring(open_visual.cursor(Cursor::Pointer).hit(), k))
                .label(crate::ext_ui::OPEN_IN_WEB_LABEL)
                .press_on_return(true)
                .on_press(|st: &mut DesktopState| {
                    crate::ext_ui::open_in_web_app(st);
                })
                .build();

        body = body.child(
            col()
                .key(format!("ext-web-only-card-{}", m.file))
                .w_full()
                .min_w(0.0)
                .padding(18.0)
                .gap(10.0)
                .radius(t.r_card)
                .fill(t.warn_soft)
                .border(1.0, t.warn.alpha(0.45))
                .child(
                    row()
                        .w_full()
                        .min_w(0.0)
                        .gap(6.0)
                        .items_center()
                        .child(icons::svg(&icons::EXTERNAL, 14.0, t.warn))
                        .child(
                            text(crate::ext_ui::BROWSER_PART_LINE)
                                .font(k.ty.small_medium)
                                .color(t.warn)
                                .grow(1.0)
                                .flow(),
                        ),
                )
                .child(
                    col()
                        .w_full()
                        .min_w(0.0)
                        .child(
                            text(crate::ext_ui::MODULE_LINE)
                                .font(k.ty.small)
                                .color(t.text)
                                .flow(),
                        ),
                )
                .child(wrapped_text(
                    "No direct web address for this extension's screen yet; opening the web app goes to your current session or home.",
                    k.ty.small,
                    t.muted,
                ))
                .children(
                    crate::ui::server_compat::server_feature_available(
                        s,
                        crate::ui::server_compat::ServerFeature::SignInLink,
                    )
                    .then(|| {
                        row()
                            .w_full()
                            .min_w(0.0)
                            .items_center()
                            .flex_wrap()
                            .child(open_btn)
                    }),
                ),
        );
    } else if let Some(port) = crate::ext_ui::native_port_for(&s.app.server_meta.ui, m.slug()) {
        let mut native_row = row()
            .key(format!("ext-native-port-{}", m.file))
            .w_full()
            .min_w(0.0)
            .px(16.0)
            .py(12.0)
            .gap(10.0)
            .items_center()
            .radius(t.r_control)
            .fill(t.card)
            .border(1.0, t.hair)
            .child(icons::svg(&icons::CHECK, 12.5, t.ok))
            .child(
                text(format!("Desktop screen: {}", port.place))
                    .font(k.ty.small)
                    .color(t.muted)
                    .grow(1.0)
                    .flow(),
            );
        if port.module == "hush" || port.module == "pippen-voice" {
            let btn_label = if port.module == "hush" {
                "Open Hush"
            } else {
                "Open Pocket Models"
            };
            native_row = native_row.child(primary_button(
                format!("ext-open-native-{}", m.file),
                btn_label,
                k,
                t,
                |st| {
                    crate::ui::sheets_extensions::open_hush_sheet(st);
                },
            ));
        }
        body = body.child(native_row);
    } else if m.enabled
        && m.web
            .as_ref()
            .and_then(|w| w.client.as_deref())
            .is_some_and(|c| !c.trim().is_empty())
        && !crate::ext_ui::has_native_port(m.slug())
    {
        body = body.child(
            row()
                .key(format!("ext-no-address-card-{}", m.file))
                .w_full()
                .min_w(0.0)
                .px(10.0)
                .py(7.0)
                .gap(6.0)
                .items_center()
                .radius(t.r_row)
                .fill(t.card)
                .border(1.0, t.hair)
                .child(icons::svg(&icons::EXTERNAL, 13.0, t.muted))
                .child(
                    text("No web address is available for this extension's screen.")
                        .font(k.ty.small)
                        .color(t.muted)
                        .grow(1.0)
                        .flow(),
                ),
        );
    }

    // Inline amber confirmation card if pending for this module
    if let Some((pending_file, pending_enabled, reason)) = s.ext_confirm_toggle.as_ref()
        && pending_file == &m.file
    {
        let pf = pending_file.clone();
        let pe = *pending_enabled;
        let heading = if pe {
            format!("Confirm enabling {}", m.file)
        } else {
            format!("Confirm disabling {}", m.file)
        };
        let confirm_label = if pe {
            "Confirm & Enable"
        } else {
            "Confirm & Disable"
        };
        let toggle_key_esc = format!("ext-toggle-{}", m.file);
        let toggle_key_no = toggle_key_esc.clone();
        let toggle_key_yes = toggle_key_esc.clone();

        let confirm_no = secondary_button("ext-confirm-no", "Cancel", k, t, |st| {
            st.ext_confirm_toggle = None;
        })
        .chain_on_press(move |_: &mut DesktopState, tx: &mut Tx| {
            tx.focus(toggle_key_no.clone(), true);
        });

        let confirm_yes_body = row()
            .key("ext-confirm-yes")
            .min_h(24.0)
            .px(12.0)
            .py(6.0)
            .items_center()
            .radius(t.r_control)
            .fill(t.warn)
            .child(
                text(confirm_label)
                    .font(k.ty.small_medium)
                    .color(t.ink_on(t.warn)),
            );
        let confirm_yes = headless::Button::new(kit_focus_ring(
            confirm_yes_body.cursor(Cursor::Pointer).hit(),
            k,
        ))
        .label(confirm_label)
        .press_on_return(true)
        .on_press(move |st: &mut DesktopState, tx: &mut Tx| {
            st.ext_confirm_toggle = None;
            st.dispatch(AppAction::SetExtensionEnabled {
                file: pf.clone(),
                enabled: pe,
            });
            tx.focus(toggle_key_yes.clone(), true);
        })
        .build();

        body = body.child(
            col()
                .key("ext-confirm-card")
                .w_full()
                .min_w(0.0)
                .padding(12.0)
                .gap(8.0)
                .radius(t.r_card)
                .fill(t.warn_soft)
                .border(1.0, t.warn.alpha(0.55))
                .on_key(move |st: &mut DesktopState, ev: &KeyEvent, tx: &mut Tx| {
                    if ev.key == Key::Escape && ev.mods == Mods::NONE {
                        st.ext_confirm_toggle = None;
                        tx.focus(toggle_key_esc.clone(), true);
                        return true;
                    }
                    false
                })
                .child(
                    row()
                        .gap(6.0)
                        .items_center()
                        .child(icons::svg(&icons::ALERT, 14.0, t.warn).a11y_hidden())
                        .child(text(heading).font(k.ty.small_medium).color(t.warn).flow()),
                )
                .child(wrapped_text(reason, k.ty.small, t.text))
                .child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .items_center()
                        .child(confirm_no)
                        .child(confirm_yes),
                ),
        );
    }

    // Special built-in cards
    if m.file == "guard.ts" {
        body = body.child(render_guard_card(s, ext, k, t));
    } else if m.file == "pip.ts" {
        body = body.child(render_pip_card(s, k, t));
    }

    // Dynamic Extension Settings Form
    if m.has_settings() {
        body = body.child(render_extension_settings_card(s, m, k, t));
    }

    // Capabilities summary
    body = body.child(render_capabilities_card(m, k, t));

    body
}

// ---------------------------------------------------------------------------
// Gallery Share Eligibility & Module Entry Points (P-233, P-232)
// ---------------------------------------------------------------------------

/// Returns the gallery entry name if `m` is an extension installed from the gallery.
fn gallery_installed_name(s: &DesktopState, m: &ExtensionModuleRow) -> Option<String> {
    if !is_drop_in(m) {
        return None;
    }
    let index = s.app.gallery_index.as_ref()?;
    index
        .installed
        .iter()
        .find(|item| {
            !item.kind.eq_ignore_ascii_case("theme")
                && (item.file.as_deref() == Some(m.file.as_str()) || item.name == m.slug())
        })
        .map(|item| item.name.clone())
}

/// True when `m` is an owner's local drop-in (not installed from the gallery) and the gallery
/// extension is available (`web/sheets/extension-inspector.js:743-747`).
fn is_shareable_drop_in(
    s: &DesktopState,
    ext: &ExtensionsResponse,
    m: &ExtensionModuleRow,
) -> bool {
    let role = s.app.user.role.trim();
    let owner = role.is_empty() || role.eq_ignore_ascii_case("owner");
    if !owner || !is_drop_in(m) || m.source.eq_ignore_ascii_case("gallery") {
        return false;
    }
    if gallery_installed_name(s, m).is_some() {
        return false;
    }
    s.app.gallery_index.is_some()
        || ext
            .modules
            .iter()
            .any(|row| row.file == "gallery.ts" && row.enabled)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NativeEntryTarget {
    Gallery,
    AgyRuns,
    AskSomeone,
    ClassifierHub,
    Design,
    NamedModal(&'static str),
    NamedOverlay(&'static str),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct NativeEntryPoint {
    label: &'static str,
    target: NativeEntryTarget,
}

fn native_entry_point(s: &DesktopState, slug: &str) -> Option<NativeEntryPoint> {
    match slug {
        "antigravity" => Some(NativeEntryPoint {
            label: "Antigravity",
            target: NativeEntryTarget::AgyRuns,
        }),
        "ask-someone" => Some(NativeEntryPoint {
            label: "Questions for others",
            target: NativeEntryTarget::AskSomeone,
        }),
        "classifier-hub" if crate::ui::overlays::is_owner(s) => Some(NativeEntryPoint {
            label: "Classifier Hub",
            target: NativeEntryTarget::ClassifierHub,
        }),
        "design" => Some(NativeEntryPoint {
            label: "Design Studio",
            target: NativeEntryTarget::Design,
        }),
        "gallery" => Some(NativeEntryPoint {
            label: "Gallery",
            target: NativeEntryTarget::Gallery,
        }),
        "gondolin" => Some(NativeEntryPoint {
            label: "Sandbox",
            target: NativeEntryTarget::NamedModal("gondolin"),
        }),
        "pocket-relay" => Some(NativeEntryPoint {
            label: "Relay",
            target: NativeEntryTarget::NamedModal("relay"),
        }),
        "session-cleanup" => Some(NativeEntryPoint {
            label: "Clean up",
            target: NativeEntryTarget::NamedOverlay("cleanup"),
        }),
        "updates" => Some(NativeEntryPoint {
            label: "Update Pi Pocket",
            target: NativeEntryTarget::NamedOverlay("updates"),
        }),
        _ => None,
    }
}

fn passive_native_location(slug: &str) -> Option<&'static str> {
    match slug {
        "agent-teams" => Some("Team bar"),
        "diagrams" => Some("replies"),
        "session-tags" => Some("sidebar"),
        _ => None,
    }
}

fn activate_native_entry(st: &mut DesktopState, target: NativeEntryTarget) {
    match target {
        NativeEntryTarget::Gallery => {
            st.gallery_ui.close_subview();
            st.ext_tab = 1;
        }
        NativeEntryTarget::AgyRuns => {
            st.gallery_ui.close_subview();
            st.app.active_modal = None;
            st.open_overlay(Overlay::AgyRuns);
            if let Some(conv_id) = st.app.active_session {
                st.send_command(BackendCommand::LoadAgyRuns { conv_id });
            }
        }
        NativeEntryTarget::AskSomeone => {
            if let Some(conv_id) = st.app.active_session {
                st.gallery_ui.close_subview();
                st.app.active_modal = None;
                st.open_overlay(Overlay::AskSomeone);
                st.send_command(BackendCommand::LoadAskSomeone { conv_id });
            } else {
                st.app
                    .push_notice("info", "Open a session to view Questions for others.");
            }
        }
        NativeEntryTarget::ClassifierHub => {
            if crate::ui::overlays::is_owner(st) {
                st.gallery_ui.close_subview();
                st.app.active_modal = None;
                crate::ext_ui::classifier_hub::open_classifier_hub(st);
            }
        }
        NativeEntryTarget::Design => {
            if st.app.active_session.is_some() {
                st.gallery_ui.close_subview();
                st.app.active_modal = None;
                st.run_named_action("open-design");
            } else {
                st.app
                    .push_notice("info", "Open a session to open Design Studio.");
            }
        }
        NativeEntryTarget::NamedModal(action) => {
            st.gallery_ui.close_subview();
            st.run_named_action(action);
        }
        NativeEntryTarget::NamedOverlay(action) => {
            st.gallery_ui.close_subview();
            st.app.active_modal = None;
            st.run_named_action(action);
        }
    }
}

fn render_module_entry_points(
    s: &DesktopState,
    m: &ExtensionModuleRow,
    k: &Kit,
    t: &PocketTokens,
) -> Option<El> {
    let openable = native_entry_point(s, m.slug());
    let location = passive_native_location(m.slug());
    let commands: Vec<String> = m
        .web
        .as_ref()
        .map(|w| {
            w.commands
                .iter()
                .map(|c| {
                    if c.starts_with('/') {
                        c.clone()
                    } else {
                        format!("/{c}")
                    }
                })
                .collect()
        })
        .unwrap_or_default();

    if openable.is_none() && location.is_none() && commands.is_empty() {
        return None;
    }

    let mut bar = row()
        .key(format!("ext-entry-points-{}", m.file))
        .w_full()
        .min_w(0.0)
        .gap(8.0)
        .items_center()
        .flex_wrap();

    if let Some(point) = openable {
        let label = format!("Open {}", point.label);
        let target = point.target;
        bar = bar.child(secondary_button(
            format!("ext-open-entry-{}", m.file),
            &label,
            k,
            t,
            move |st| {
                activate_native_entry(st, target);
            },
        ));
    }

    if let Some(where_label) = location {
        bar = bar.child(
            text(format!("Available in {where_label}"))
                .font(k.ty.small)
                .color(t.muted),
        );
    }

    if !commands.is_empty() {
        bar = bar.child(
            text(format!("Slash commands: {}", commands.join(", ")))
                .font(k.ty.small)
                .color(t.muted),
        );
    }

    Some(bar)
}

// ---------------------------------------------------------------------------
// Built-in Special Cards: Lancet Guard & PiP
// ---------------------------------------------------------------------------

fn guard_card_status(guard: &GuardStatus, t: &PocketTokens) -> (&'static str, Color, Color) {
    match guard.display_state() {
        GuardDisplayState::Active => ("Active", t.ok, t.ok_soft),
        GuardDisplayState::Failed => ("Failed to load", t.err, t.err_soft),
        GuardDisplayState::Off if guard.available || guard.ready => ("Off", t.warn, t.warn_soft),
        GuardDisplayState::Off => ("Not installed", t.muted, t.well),
    }
}

fn render_guard_card(s: &DesktopState, ext: &ExtensionsResponse, k: &Kit, t: &PocketTokens) -> El {
    // `hello` says what applies here. `ext.guard` is Pi's own setting: only its model is the same.
    let guard = &GuardStatus {
        model: ext.guard.model.clone(),
        ..s.app.guard.clone()
    };
    let is_active = guard.display_state() == GuardDisplayState::Active;
    let is_installed = guard.available || guard.ready;
    let (status_label, status_fg, status_bg) = guard_card_status(guard, t);

    let model_state = guard.model.as_ref().and_then(|v| {
        v.get("state")
            .and_then(|x| x.as_str())
            .or_else(|| v.as_str())
    });
    let model_detail = guard
        .model
        .as_ref()
        .and_then(|v| v.get("detail").and_then(|x| x.as_str()));

    let status_pill = if is_active {
        badge_pill_icon(
            &icons::CHECK,
            12.5,
            status_label,
            status_fg,
            status_bg,
            k,
            t,
        )
    } else {
        badge_pill(status_label, status_fg, status_bg, k, t)
    };

    let mut status_badges = row()
        .key("ext-guard-badges")
        .gap(6.0)
        .items_center()
        .flex_wrap()
        .child(status_pill.key("ext-guard-badge-status"));
    if let Some(mode) = guard.mode.as_deref().filter(|v| !v.is_empty()) {
        status_badges =
            status_badges.child(badge_pill(mode, t.link, t.well, k, t).key("ext-guard-badge-mode"));
    }
    if let Some(ms) = model_state.filter(|v| !v.is_empty()) {
        let ms_fg = if ms.eq_ignore_ascii_case("ready") || ms.eq_ignore_ascii_case("installed") {
            t.ok
        } else if ms.eq_ignore_ascii_case("failed") || ms.eq_ignore_ascii_case("error") {
            t.err
        } else if ms.eq_ignore_ascii_case("missing") {
            t.warn
        } else {
            t.link
        };
        status_badges = status_badges.child(
            badge_pill(&format!("Model: {ms}"), ms_fg, t.well, k, t).key("ext-guard-badge-model"),
        );
    }

    let mut card = col()
        .key("ext-guard-card")
        .w_full()
        .min_w(0.0)
        .padding(13.0)
        .gap(10.0)
        .radius(t.r_card)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .child(
            row()
                .key("ext-guard-hdr")
                .w_full()
                .items_center()
                .justify_between()
                .gap(8.0)
                .child(
                    row()
                        .gap(7.0)
                        .items_center()
                        .child(
                            el().size(22.0, 22.0)
                                .center()
                                .radius(t.r_control)
                                .fill(t.brand_soft)
                                .child(icons::svg(&icons::SHIELD, 14.0, t.brand)),
                        )
                        .child(
                            text("Lancet Guard Model & Policy")
                                .font(k.ty.ui_medium)
                                .color(t.text),
                        ),
                )
                .child(status_badges),
        );

    if let Some(detail) = guard.detail.as_deref().filter(|d| !d.trim().is_empty()) {
        card = card.child(wrapped_text(detail, k.ty.small, t.muted).key("ext-guard-detail"));
    }
    if let Some(md) = model_detail.filter(|d| !d.trim().is_empty()) {
        card = card.child(
            col()
                .key("ext-guard-model-detail")
                .w_full()
                .padding(8.0)
                .radius(t.r_row)
                .fill(t.well)
                .border(1.0, t.hair)
                .child(wrapped_text(md, k.ty.mono, t.body)),
        );
    }

    let model_ready = match model_state {
        Some(ms) => ms.eq_ignore_ascii_case("ready") || ms.eq_ignore_ascii_case("installed"),
        None => is_installed,
    };
    let install_label = if model_ready {
        "Re-verify / Update LANCET Model"
    } else {
        "Set up / Download LANCET Model"
    };
    card = card.child(
        row()
            .key("ext-guard-actions")
            .w_full()
            .gap(8.0)
            .items_center()
            .child(primary_button(
                "ext-guard-install-model",
                install_label,
                k,
                t,
                |st| {
                    st.dispatch(AppAction::InstallGuardModel);
                },
            )),
    );

    // approvalRule segmented radio group ("anyone" vs "others")
    let cur_rule = s
        .app
        .server_meta
        .approval_rule
        .as_deref()
        .unwrap_or("anyone");
    let is_others = cur_rule.eq_ignore_ascii_case("others");

    let rule_pill = |key: &'static str,
                     label: &'static str,
                     value: &'static str,
                     active: bool|
     -> headless::RadioItem {
        let visual = row()
            .key(key)
            .min_w(24.0)
            .min_h(24.0)
            .px(10.0)
            .py(5.0)
            .items_center()
            .radius(t.r_row)
            .fill(if active {
                t.brand_soft
            } else {
                Color::TRANSPARENT
            })
            .border(
                1.0,
                if active {
                    t.brand.alpha(0.5)
                } else {
                    Color::TRANSPARENT
                },
            )
            .hover_fill(if active { t.brand_soft } else { k.c.hover })
            .child(text(label).font(k.ty.small_medium).color(if active {
                t.brand
            } else {
                t.muted
            }));
        headless::RadioItem::new(value, label)
            .checked(active)
            .visual(kit_focus_ring(visual.cursor(Cursor::Pointer).hit(), k))
    };

    let approval_group = headless::RadioGroup::new("ext-guard-approval-group")
        .label("Approval rule")
        .orientation(Orientation::Horizontal)
        .axis(headless::RovingAxis::Horizontal)
        .container(
            row()
                .key("ext-guard-approval-group")
                .padding(2.0)
                .gap(2.0)
                .items_center()
                .radius(t.r_control)
                .fill(t.well)
                .border(1.0, t.hair),
        )
        .item(rule_pill(
            "ext-guard-approval-anyone",
            "Anyone",
            "anyone",
            !is_others,
        ))
        .item(rule_pill(
            "ext-guard-approval-others",
            "Requires someone else",
            "others",
            is_others,
        ))
        .on_select(|st: &mut DesktopState, _idx, value| {
            st.app.server_meta.approval_rule = Some(value.to_string());
            st.dispatch(AppAction::UpdateServerSetting {
                key: "approvalRule".to_string(),
                value: json!(value),
            });
        })
        .build();

    card = card.child(
        col()
            .key("ext-guard-approval-rule")
            .w_full()
            .min_w(0.0)
            .pt(6.0)
            .gap(6.0)
            .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
            .child(
                text("Approval rule")
                    .font(k.ty.small_medium)
                    .color(t.text),
            )
            .child(wrapped_text(
                "Choose whether any signed-in teammate can approve a guarded action, or whether someone other than the requester must approve.",
                k.ty.small,
                t.muted,
            ))
            .child(row().items_center().child(approval_group)),
    );

    card
}

fn render_pip_card(s: &DesktopState, k: &Kit, t: &PocketTokens) -> El {
    let cur = s.app.server_meta.pip_compact_at;

    let mut group = headless::RadioGroup::new("ext-pip-compact-group")
        .label("Compact PiP's context")
        .orientation(Orientation::Horizontal)
        .axis(headless::RovingAxis::Horizontal)
        .container(
            row()
                .key("ext-pip-compact-group")
                .padding(2.0)
                .gap(2.0)
                .items_center()
                .radius(t.r_control)
                .fill(t.well)
                .border(1.0, t.hair),
        );
    for &(tokens, label) in PIP_COMPACT_OPTIONS {
        let active = cur == tokens;
        let visual = row()
            .key(format!("ext-pip-compact-{tokens}"))
            .min_w(24.0)
            .min_h(24.0)
            .px(10.0)
            .py(5.0)
            .items_center()
            .radius(t.r_row)
            .fill(if active {
                t.brand_soft
            } else {
                Color::TRANSPARENT
            })
            .border(
                1.0,
                if active {
                    t.brand.alpha(0.5)
                } else {
                    Color::TRANSPARENT
                },
            )
            .hover_fill(if active { t.brand_soft } else { k.c.hover })
            .child(text(label).font(k.ty.small_medium).color(if active {
                t.brand
            } else {
                t.muted
            }));
        group = group.item(
            headless::RadioItem::new(tokens.to_string(), label)
                .checked(active)
                .visual(kit_focus_ring(visual.cursor(Cursor::Pointer).hit(), k)),
        );
    }
    let seg = group
        .on_select(|st: &mut DesktopState, idx, _id| {
            if let Some(&(tokens, _)) = PIP_COMPACT_OPTIONS.get(idx) {
                st.app.server_meta.pip_compact_at = tokens;
                st.dispatch(AppAction::UpdateServerSetting {
                    key: "pipCompactAt".to_string(),
                    value: json!(tokens),
                });
            }
        })
        .build();

    col()
        .key("ext-pip-card")
        .w_full()
        .min_w(0.0)
        .padding(13.0)
        .gap(8.0)
        .radius(t.r_card)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .child(
            row()
                .gap(7.0)
                .items_center()
                .child(
                    el().size(22.0, 22.0)
                        .center()
                        .radius(t.r_control)
                        .fill(t.brand_soft)
                        .child(icons::svg(&icons::PIP, 14.0, t.brand)),
                )
                .child(
                    text("Compact PiP's context")
                        .font(k.ty.ui_medium)
                        .color(t.text),
                ),
        )
        .child(wrapped_text(
            "Automatically compact the Picture-in-Picture assistant once its idle context exceeds this token threshold.",
            k.ty.small,
            t.muted,
        ))
        .child(row().items_center().flex_wrap().child(seg))
}

#[cfg(test)]
mod tests {
    use super::*;
    use pp_protocol::types::GuardStatus;
    use rune::{Cx, Env, Runtime};

    use crate::text_flow::check::assert_no_horizontal_overflow;
    use crate::theme_kit::build_kit_cached_for_state;

    fn t141_guard_card_only(s: &DesktopState, _: &mut Cx<DesktopState>) -> El {
        let k = build_kit_cached_for_state(s);
        let t = *k.ext::<PocketTokens>();
        let ext = s
            .app
            .extensions
            .as_ref()
            .expect("test must populate extensions");
        col()
            .w(560.0)
            .padding(12.0)
            .child(render_guard_card(s, ext, &k, &t))
    }

    #[inline(never)]
    fn t141_guard_card_texts(enabled: bool, available: bool, label: &str) -> Vec<String> {
        let guard = GuardStatus {
            enabled,
            available,
            ..GuardStatus::default()
        };
        guard_card_texts(guard.clone(), guard, label)
    }

    /// The card for Pi's own status (`global`) and the one that applies here (`here`).
    #[inline(never)]
    fn guard_card_texts(global: GuardStatus, here: GuardStatus, label: &str) -> Vec<String> {
        let mut st = DesktopState::new_with_demo(None, None, false);
        st.app.guard = here;
        st.app.extensions = Some(ExtensionsResponse {
            modules: Vec::new(),
            guard: global,
            drop_ins: None,
        });
        let mut rt = Runtime::new(
            st,
            t141_guard_card_only,
            (640.0, 480.0),
            Env::new(true, 1.0),
        );
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }
        assert_no_horizontal_overflow(&rt, "ext-guard-card", label);
        rt.elements()
            .into_iter()
            .filter(|e| !e.exiting)
            .filter_map(|e| e.text)
            .collect()
    }

    #[inline(never)]
    fn t141_assert_guard_card_colors() {
        let st = DesktopState::new_with_demo(None, None, false);
        let k = build_kit_cached_for_state(&st);
        let t = k.ext::<PocketTokens>();
        let mk = |enabled, available| GuardStatus {
            enabled,
            available,
            ready: false,
            ..GuardStatus::default()
        };
        assert_eq!(
            guard_card_status(&mk(true, true), &t),
            ("Active", t.ok, t.ok_soft)
        );
        assert_eq!(
            guard_card_status(&mk(true, false), &t),
            ("Failed to load", t.err, t.err_soft)
        );
        assert_eq!(
            guard_card_status(&mk(false, true), &t),
            ("Off", t.warn, t.warn_soft)
        );
        assert_eq!(
            guard_card_status(&mk(false, false), &t),
            ("Not installed", t.muted, t.well)
        );
    }

    #[test]
    fn t141_extensions_guard_card_tells_active_from_failed() {
        // Active: enabled = true, available = true, ready = false (as server sends it).
        let active_texts = t141_guard_card_texts(true, true, "t141 guard card active");
        assert!(
            active_texts.iter().any(|t| t == "Active"),
            "T-141: active guard card must show 'Active'; got {active_texts:?}"
        );
        assert!(
            !active_texts.iter().any(|t| t.contains("Needs setup")),
            "T-141: active guard card must not say 'Needs setup'; got {active_texts:?}"
        );
        assert!(
            !active_texts
                .iter()
                .any(|t| t.to_ascii_lowercase().contains("failed")),
            "T-141: active guard card must not say failed; got {active_texts:?}"
        );
        assert!(
            active_texts
                .iter()
                .any(|t| t == "Re-verify / Update LANCET Model"),
            "T-141: active guard card must show update/re-verify button label; got {active_texts:?}"
        );

        // Failed: enabled = true, available = false, ready = false.
        let failed_texts = t141_guard_card_texts(true, false, "t141 guard card failed");
        assert!(
            failed_texts.iter().any(|t| t == "Failed to load"),
            "T-141: failed guard card must show 'Failed to load'; got {failed_texts:?}"
        );
        assert!(
            !failed_texts
                .iter()
                .any(|t| t == "Active" || t.contains("Needs setup")),
            "T-141: failed guard card must not say 'Active' or 'Needs setup'; got {failed_texts:?}"
        );
        assert!(
            failed_texts
                .iter()
                .any(|t| t == "Set up / Download LANCET Model"),
            "T-141: failed guard card without ready model must show setup button label; got {failed_texts:?}"
        );

        // Installed but off: enabled = false, available = true, ready = false.
        let off_texts = t141_guard_card_texts(false, true, "t141 guard card off");
        assert!(
            off_texts.iter().any(|t| t == "Off"),
            "T-141: installed-but-off guard card must show 'Off'; got {off_texts:?}"
        );
        assert!(
            !off_texts.iter().any(|t| t == "Active"
                || t.contains("Needs setup")
                || t.to_ascii_lowercase().contains("failed")),
            "T-141: off guard card must not say active, needs setup, or failed; got {off_texts:?}"
        );

        // Not installed: enabled = false, available = false, ready = false.
        let missing_texts = t141_guard_card_texts(false, false, "t141 guard card not installed");
        assert!(
            missing_texts.iter().any(|t| t == "Not installed"),
            "T-141: not-installed guard card must show 'Not installed'; got {missing_texts:?}"
        );
        assert!(
            !missing_texts.iter().any(|t| t == "Off"
                || t == "Active"
                || t == "Unavailable"
                || t.to_ascii_lowercase().contains("failed")),
            "T-141: not-installed guard card must be distinct from off/active/failed; got {missing_texts:?}"
        );

        t141_assert_guard_card_colors();
    }

    #[test]
    fn the_guard_card_says_what_applies_here() {
        // The texts of the server (`lancet.ts`, `owner-settings.ts`).
        const CHECKS: &str = "Lancet Guard checks bash, background, write, and edit calls.";
        const OFF_IN_PI: &str = "Lancet Guard is off in /home/ann/.pi/lancet-guard.json.";
        const OFF_HERE: &str = "Lancet Guard is off in Pi Pocket: bash, background, write, and edit \
                                calls run unchecked here.";
        let status = |enabled, detail: &str| GuardStatus {
            enabled,
            available: true,
            detail: Some(detail.into()),
            ..GuardStatus::default()
        };
        for (on_in_pi, on_here, label, detail) in [
            (true, true, "Active", CHECKS),
            (true, false, "Off", OFF_HERE),
            (false, true, "Off", OFF_IN_PI),
            (false, false, "Off", OFF_HERE),
        ] {
            let global = status(on_in_pi, if on_in_pi { CHECKS } else { OFF_IN_PI });
            let here = if on_here { global.clone() } else { status(false, OFF_HERE) };
            let texts = guard_card_texts(global, here, "guard card, all settings");
            for text in ["Active", "Off", CHECKS, OFF_HERE, OFF_IN_PI] {
                assert_eq!(
                    texts.iter().any(|t| t == text),
                    text == label || text == detail,
                    "in Pi {on_in_pi}, here {on_here}: {text:?} in {texts:?}"
                );
            }
        }
    }

    #[inline(never)]
    fn check_sm09_guard_card_transitions() {
        let mut st = DesktopState::new_with_demo(None, None, false);
        st.app.extensions = Some(ExtensionsResponse {
            modules: Vec::new(),
            guard: GuardStatus {
                enabled: false,
                available: false,
                ready: false,
                mode: None,
                detail: Some(
                    "Lancet Guard is off (PI_POCKET_GUARD=off); tools run unguarded.".into(),
                ),
                model: None,
                ..GuardStatus::default()
            },
            drop_ins: None,
        });
        st.app.guard = st.app.extensions.as_ref().unwrap().guard.clone();

        let mut rt = Runtime::new(
            st,
            t141_guard_card_only,
            (640.0, 480.0),
            Env::new(true, 1.0),
        );
        rt.enable_key_warnings();
        rt.frame(0.0);
        rt.frame(0.25);

        let mut all_warnings: Vec<String> = Vec::new();
        if let Some(ws) = rt.key_warnings() {
            all_warnings.extend(ws.iter().cloned());
        }

        // Transition 1: guard response gains `model` (with `state` + `detail`) and `mode`.
        rt.update(|st, _| {
            if let Some(ext) = st.app.extensions.as_mut() {
                ext.guard = GuardStatus {
                    enabled: false,
                    available: false,
                    ready: false,
                    mode: Some("observe".into()),
                    detail: Some("Lancet Guard is not installed.".into()),
                    model: Some(json!({
                        "state": "missing",
                        "detail": "Model file not found at ~/.pi-pocket/lancet.onnx"
                    })),
                    ..GuardStatus::default()
                };
                st.app.guard = ext.guard.clone();
            }
        });
        rt.frame(0.5);
        if let Some(ws) = rt.key_warnings() {
            all_warnings.extend(ws.iter().cloned());
        }

        // Transition 2: guard becomes Active (drops `detail`, keeps `model`).
        rt.update(|st, _| {
            if let Some(ext) = st.app.extensions.as_mut() {
                ext.guard = GuardStatus {
                    enabled: true,
                    available: true,
                    ready: true,
                    mode: Some("enforce".into()),
                    detail: None,
                    model: Some(json!({
                        "state": "ready",
                        "detail": "The LANCET model is installed."
                    })),
                    ..GuardStatus::default()
                };
                st.app.guard = ext.guard.clone();
            }
        });
        rt.frame(0.75);
        if let Some(ws) = rt.key_warnings() {
            all_warnings.extend(ws.iter().cloned());
        }

        // Transition 3: guard loses `model` and regains `detail`.
        rt.update(|st, _| {
            if let Some(ext) = st.app.extensions.as_mut() {
                ext.guard = GuardStatus {
                    enabled: false,
                    available: false,
                    ready: false,
                    mode: None,
                    detail: Some(
                        "Lancet Guard is off (PI_POCKET_GUARD=off); tools run unguarded.".into(),
                    ),
                    model: None,
                    ..GuardStatus::default()
                };
                st.app.guard = ext.guard.clone();
            }
        });
        rt.frame(1.0);
        if let Some(ws) = rt.key_warnings() {
            all_warnings.extend(ws.iter().cloned());
        }

        assert!(
            all_warnings.is_empty(),
            "SM-09: ext-guard-card state changes must emit zero unkeyed sibling shift warnings, got:\n{}",
            all_warnings.join("\n")
        );

        let all = rt.elements();
        let card_idx = all
            .iter()
            .position(|e| !e.exiting && e.key.as_deref() == Some("ext-guard-card"))
            .expect("SM-09: ext-guard-card must render");
        for child in all
            .iter()
            .filter(|e| !e.exiting && e.parent == Some(card_idx))
        {
            assert!(
                child.key.is_some(),
                "SM-09: every direct child of ext-guard-card must have a .key(..); found unkeyed child at {}",
                child.path
            );
        }
    }

    #[test]
    fn swfix1_sm09_guard_card_state_change_has_no_unkeyed_shift() {
        check_sm09_guard_card_transitions();
    }

    // -----------------------------------------------------------------------
    // SWFIX-4 (SN-03): Extensions inspector keyboard access & visible focus rings
    // -----------------------------------------------------------------------

    const SWFIX4_VIEW: (f32, f32) = (1280.0, 800.0);

    fn swfix4_module_row(
        file: &str,
        title: &str,
        source: &str,
        enabled: bool,
    ) -> ExtensionModuleRow {
        ExtensionModuleRow {
            file: file.to_string(),
            title: title.to_string(),
            source: source.to_string(),
            path: None,
            summary: format!("{title} extension summary"),
            enabled,
            required: false,
            pip: None,
            extensions: Vec::new(),
            web: None,
            error: None,
        }
    }

    fn swfix4_loaded_state(
        selected_file: &str,
        schedules_enabled: bool,
        guard_enabled: bool,
        guard_with_model: bool,
    ) -> (
        DesktopState,
        tokio::sync::mpsc::UnboundedReceiver<crate::worker::BackendCommand>,
    ) {
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.app.server_url = "https://pocket.example.test".into();
        st.app.connection = pp_state::ConnectionStatus::Connected {
            url: st.app.server_url.clone(),
        };
        st.app.user.id = "u-me".into();
        st.app.user.role = "owner".into();
        st.app.active_modal = Some(pp_state::ActiveModal::Extensions);
        st.ext_tab = 0;
        st.app.selected_extension_file = Some(selected_file.to_string());
        st.app.server_meta.approval_rule = Some("anyone".to_string());
        st.app.server_meta.pip_compact_at = 0;

        let guard_status = if guard_with_model {
            GuardStatus {
                enabled: guard_enabled,
                available: guard_enabled,
                ready: guard_enabled,
                mode: Some("observe".into()),
                detail: Some("Lancet Guard checks risky tool calls.".into()),
                model: Some(json!({
                    "state": if guard_enabled { "ready" } else { "missing" },
                    "detail": "Model status detail for SWFIX-4."
                })),
                ..GuardStatus::default()
            }
        } else {
            GuardStatus {
                enabled: false,
                available: false,
                ready: false,
                mode: None,
                detail: Some("Lancet Guard is off (PI_POCKET_GUARD=off).".into()),
                model: None,
                ..GuardStatus::default()
            }
        };

        st.app.guard = guard_status.clone();
        st.app.extensions = Some(ExtensionsResponse {
            modules: vec![
                swfix4_module_row(
                    "schedules.ts",
                    "Scheduled messages",
                    "built-in",
                    schedules_enabled,
                ),
                swfix4_module_row(
                    "anthropic-subscription.ts",
                    "Anthropic Subscription",
                    "built-in",
                    false,
                ),
                swfix4_module_row("guard.ts", "Lancet Guard", "built-in", guard_enabled),
                swfix4_module_row("pip.ts", "Picture-in-Picture", "built-in", true),
            ],
            guard: guard_status,
            drop_ins: None,
        });
        (st, rx)
    }

    #[test]
    fn shell_classifier_hub_checks_owner_on_render_and_activation() {
        let (mut st, mut rx) = swfix4_loaded_state("classifier-hub.ts", false, false, false);
        let entry = native_entry_point(&st, "classifier-hub").unwrap();
        assert_eq!(entry.label, "Classifier Hub");
        for role in ["viewer", "steerer", ""] {
            st.app.user.role = role.into();
            assert!(native_entry_point(&st, "classifier-hub").is_none());
            activate_native_entry(&mut st, entry.target);
            assert_eq!(st.app.active_modal, Some(pp_state::ActiveModal::Extensions));
            assert!(!st.classifier_hub.loading);
        }
        st.app.user.role = "owner".into();
        activate_native_entry(&mut st, entry.target);
        assert_eq!(st.app.active_modal, None);
        assert_eq!(st.overlay, Some(Overlay::ClassifierHub));
        assert!(
            std::iter::from_fn(|| rx.try_recv().ok())
                .any(|cmd| matches!(cmd, BackendCommand::LoadClassifierActivity))
        );
    }

    fn swfix4_settle(rt: &mut Runtime<DesktopState>, clock: &mut f64) {
        for _ in 0..4 {
            *clock += 0.25;
            rt.frame(*clock);
        }
    }

    fn swfix4_press(
        rt: &mut Runtime<DesktopState>,
        key: rune::Key,
        mods: rune::Mods,
        clock: &mut f64,
    ) {
        rt.key(rune::KeyEvent { key, mods });
        *clock += 0.25;
        rt.frame(*clock);
    }

    fn swfix4_color_close(a: Color, b: Color) -> bool {
        (a.r - b.r).abs() < 0.02
            && (a.g - b.g).abs() < 0.02
            && (a.b - b.b).abs() < 0.02
            && (a.a - b.a).abs() < 0.02
    }

    fn swfix4_find_live(rt: &Runtime<DesktopState>, key: &str) -> rune::ElementInfo {
        rt.elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("SWFIX-4: expected live element `{key}`"))
    }

    /// Walks the semantic paint list with active clip + transform + opacity stacks and proves that
    /// `target_key` paints the kit focus ring with ALL 4 sides visible inside every active clip.
    fn swfix4_assert_visible_unclipped_focus_ring(
        rt: &mut Runtime<DesktopState>,
        target_key: &str,
        clock: f64,
        ring_color: Color,
    ) {
        let elements = rt.elements();
        let target_idx = elements
            .iter()
            .position(|e| !e.exiting && e.key.as_deref() == Some(target_key))
            .unwrap_or_else(|| {
                panic!("SWFIX-4: missing live element `{target_key}` for ring check")
            });

        let snap = rt.frame_snapshot(clock);
        let vp = snap.snapshot.viewport;

        enum StackEntry {
            Transform([f32; 6]),
            Clip([f32; 4]),
            Opacity(f32),
        }

        let mul_affine = |a: [f32; 6], b: [f32; 6]| -> [f32; 6] {
            [
                a[0] * b[0] + a[1] * b[2],
                a[0] * b[1] + a[1] * b[3],
                a[2] * b[0] + a[3] * b[2],
                a[2] * b[1] + a[3] * b[3],
                a[0] * b[4] + a[1] * b[5] + a[4],
                a[2] * b[4] + a[3] * b[5] + a[5],
            ]
        };
        let xform_rect = |m: [f32; 6], r: [f32; 4]| -> [f32; 4] {
            let x0 = m[0] * r[0] + m[1] * r[1] + m[4];
            let y0 = m[2] * r[0] + m[3] * r[1] + m[5];
            let x1 = m[0] * (r[0] + r[2]) + m[1] * (r[1] + r[3]) + m[4];
            let y1 = m[2] * (r[0] + r[2]) + m[3] * (r[1] + r[3]) + m[5];
            [x0.min(x1), y0.min(y1), (x1 - x0).abs(), (y1 - y0).abs()]
        };
        let intersect = |a: [f32; 4], b: [f32; 4]| -> [f32; 4] {
            let x0 = a[0].max(b[0]);
            let y0 = a[1].max(b[1]);
            let x1 = (a[0] + a[2]).min(b[0] + b[2]);
            let y1 = (a[1] + a[3]).min(b[1] + b[3]);
            [x0, y0, (x1 - x0).max(0.0), (y1 - y0).max(0.0)]
        };

        let mut stack: Vec<StackEntry> = Vec::new();
        let mut xf = [1.0f32, 0.0, 0.0, 1.0, 0.0, 0.0];
        let mut clip = [0.0f32, 0.0, vp[0], vp[1]];
        let mut opacity = 1.0f32;

        let mut matched_outline: Option<([f32; 4], [f32; 4], f32)> = None;

        for cmd in &snap.snapshot.commands {
            match cmd {
                rune::PaintCommand::PushTransform(m) => {
                    stack.push(StackEntry::Transform(xf));
                    xf = mul_affine(xf, *m);
                }
                rune::PaintCommand::PushClip(rb) => {
                    stack.push(StackEntry::Clip(clip));
                    clip = intersect(clip, xform_rect(xf, rb.rect));
                }
                rune::PaintCommand::PushOpacityGroup(a) => {
                    stack.push(StackEntry::Opacity(opacity));
                    opacity *= *a;
                }
                rune::PaintCommand::Pop => {
                    if let Some(prev) = stack.pop() {
                        match prev {
                            StackEntry::Transform(m) => xf = m,
                            StackEntry::Clip(c) => clip = c,
                            StackEntry::Opacity(a) => opacity = a,
                        }
                    }
                }
                rune::PaintCommand::Outline {
                    element_index,
                    shape,
                    width,
                    offset,
                    color,
                    ..
                } if *element_index == Some(target_idx)
                    && (*width - 2.0).abs() < 0.05
                    && swfix4_color_close(*color, ring_color) =>
                {
                    let expand = (*offset + *width).max(0.0);
                    let local_ring = [
                        shape.rect[0] - expand,
                        shape.rect[1] - expand,
                        shape.rect[2] + 2.0 * expand,
                        shape.rect[3] + 2.0 * expand,
                    ];
                    let world_ring = xform_rect(xf, local_ring);
                    matched_outline = Some((world_ring, clip, opacity));
                }
                _ => {}
            }
        }

        let (ring_rect, active_clip, eff_opacity) = matched_outline.unwrap_or_else(|| {
            panic!(
                "SWFIX-4: focused `{target_key}` (index {target_idx}) must emit a kit PaintCommand::Outline"
            )
        });
        assert!(
            eff_opacity > 0.5,
            "SWFIX-4: focus ring on `{target_key}` must be opaque, got opacity={eff_opacity}"
        );
        let tol = 0.5;
        let rx0 = ring_rect[0];
        let ry0 = ring_rect[1];
        let rx1 = ring_rect[0] + ring_rect[2];
        let ry1 = ring_rect[1] + ring_rect[3];
        let cx0 = active_clip[0];
        let cy0 = active_clip[1];
        let cx1 = active_clip[0] + active_clip[2];
        let cy1 = active_clip[1] + active_clip[3];
        assert!(
            rx0 >= cx0 - tol && ry0 >= cy0 - tol && rx1 <= cx1 + tol && ry1 <= cy1 + tol,
            "SWFIX-4: focus ring on `{target_key}` is clipped by an ancestor! ring={ring_rect:?} (x:{rx0:.1}..{rx1:.1}, y:{ry0:.1}..{ry1:.1}), clip={active_clip:?} (x:{cx0:.1}..{cx1:.1}, y:{cy0:.1}..{cy1:.1})"
        );
    }

    fn swfix4_tab_to(
        rt: &mut Runtime<DesktopState>,
        target_key: &str,
        clock: &mut f64,
        ring_color: Color,
    ) {
        let mut reached = false;
        let mut trace: Vec<String> = Vec::new();
        for _ in 0..80 {
            swfix4_press(rt, rune::Key::Tab, rune::Mods::NONE, clock);
            if let Some(k) = rt.presented_focus_key() {
                trace.push(k.to_string());
                if k == target_key {
                    reached = true;
                    break;
                }
            }
        }
        assert!(
            reached,
            "SWFIX-4: Tab must reach `{target_key}`; visited = {trace:?}"
        );
        *clock += 0.25;
        swfix4_assert_visible_unclipped_focus_ring(rt, target_key, *clock, ring_color);
    }

    fn swfix4_assert_control(
        rt: &Runtime<DesktopState>,
        key: &str,
        expected_role: &str,
        expected_name_prefix: &str,
    ) {
        let info = swfix4_find_live(rt, key);
        assert_eq!(
            info.role, expected_role,
            "SWFIX-4: `{key}` must have role `{expected_role}`, got {:?}",
            info.role
        );
        assert!(info.focusable, "SWFIX-4: `{key}` must be focusable");
        assert!(
            info.target[2] >= 24.0 && info.target[3] >= 24.0,
            "SWFIX-4: `{key}` hit target must be >= 24x24 pt, got {}x{}",
            info.target[2],
            info.target[3]
        );
        let name = info.accessible_name.or(info.label).unwrap_or_default();
        assert!(
            name.starts_with(expected_name_prefix),
            "SWFIX-4: `{key}` accessible name {name:?} must start with {expected_name_prefix:?}"
        );
        let bad: Vec<String> = rt
            .a11y_audit()
            .into_iter()
            .filter(|i| {
                i.key.as_deref() == Some(key)
                    && matches!(
                        i.rule,
                        rune::A11yAuditRule::UnnamedControl
                            | rune::A11yAuditRule::LabelInNameMismatch
                            | rune::A11yAuditRule::SmallTarget
                            | rune::A11yAuditRule::FocusRoleMismatch
                    )
            })
            .map(|i| format!("{i:?}"))
            .collect();
        assert!(
            bad.is_empty(),
            "SWFIX-4: `{key}` must have zero a11y audit issues, got: {bad:#?}"
        );
    }

    fn swfix4_find_a11y<'a>(
        v: &'a rune::rune_json::Value,
        key: &str,
    ) -> Option<&'a rune::rune_json::Value> {
        if v["key"] == key {
            return Some(v);
        }
        v["children"]
            .as_array()?
            .iter()
            .find_map(|c| swfix4_find_a11y(c, key))
    }

    fn swfix4_has_state(node: &rune::rune_json::Value, state: &str) -> bool {
        node["states"]
            .as_array()
            .is_some_and(|arr| arr.iter().any(|s| s == state))
    }

    fn swfix4_collect_tab_order(
        rt: &mut Runtime<DesktopState>,
        clock: &mut f64,
    ) -> Vec<(String, String)> {
        let mut seen: Vec<(String, String)> = Vec::new();
        for _ in 0..48 {
            swfix4_press(rt, rune::Key::Tab, rune::Mods::NONE, clock);
            let Some(key) = rt.presented_focus_key().map(str::to_string) else {
                continue;
            };
            let name = rt
                .elements()
                .into_iter()
                .find(|e| !e.exiting && !e.inert && e.key.as_deref() == Some(key.as_str()))
                .and_then(|e| e.accessible_name.or(e.label))
                .unwrap_or_default();
            if seen.first().is_some_and(|(k, _)| k == &key) {
                break;
            }
            if !seen.iter().any(|(k, _)| k == &key) {
                seen.push((key, name));
            }
        }
        seen
    }

    fn swfix4_count_ext_raw_and_small(rt: &Runtime<DesktopState>) -> (Vec<String>, Vec<String>) {
        let interactive = ["button", "link", "checkbox", "switch", "combobox"];
        let raw: Vec<String> = rt
            .elements()
            .into_iter()
            .filter(|e| {
                !e.exiting
                    && !e.disabled
                    && !e.inert
                    && interactive.contains(&e.role)
                    && !e.focusable
            })
            .filter_map(|e| e.key)
            .filter(|k| k.starts_with("ext-"))
            .collect();
        let small: Vec<String> = rt
            .a11y_audit()
            .into_iter()
            .filter(|i| {
                i.rule == rune::A11yAuditRule::SmallTarget
                    && i.key.as_deref().is_some_and(|k| k.starts_with("ext-"))
            })
            .filter_map(|i| i.key)
            .collect();
        (raw, small)
    }

    #[inline(never)]
    fn check_sn03_enable_disable(initial_enabled: bool, activate: rune::Key) {
        let (st, mut rx) = swfix4_loaded_state("schedules.ts", initial_enabled, true, true);
        let ring_color = build_kit_cached_for_state(&st).c.border_focus;
        let mut rt = Runtime::new(st, crate::ui::render_root, SWFIX4_VIEW, Env::new(true, 1.0));
        let mut clock = 0.0;
        swfix4_settle(&mut rt, &mut clock);
        while rx.try_recv().is_ok() {}

        let expected_label = if initial_enabled { "Disable" } else { "Enable" };
        swfix4_assert_control(&rt, "ext-toggle-schedules.ts", "button", expected_label);

        let (raw, small) = swfix4_count_ext_raw_and_small(&rt);
        assert!(
            raw.is_empty() && small.is_empty(),
            "SWFIX-4: schedules inspector must have 0 Raw/Small ext-* controls; raw={raw:?}, small={small:?}"
        );

        swfix4_tab_to(&mut rt, "ext-toggle-schedules.ts", &mut clock, ring_color);
        swfix4_press(&mut rt, activate.clone(), rune::Mods::NONE, &mut clock);

        let mut sent = false;
        while let Ok(cmd) = rx.try_recv() {
            if matches!(
                cmd,
                crate::worker::BackendCommand::App(AppAction::SetExtensionEnabled {
                    ref file,
                    enabled,
                }) if file == "schedules.ts" && enabled == !initial_enabled
            ) {
                sent = true;
            }
        }
        assert!(
            sent,
            "SWFIX-4: activating `ext-toggle-schedules.ts` via {activate:?} must dispatch SetExtensionEnabled(enabled={})",
            !initial_enabled
        );
    }

    #[test]
    fn swfix4_sn03_enable_disable_is_keyboard_button() {
        check_sn03_enable_disable(true, rune::Key::Enter);
        check_sn03_enable_disable(false, rune::Key::Text(" ".into()));
    }

    #[inline(never)]
    fn check_sn03_confirm_flow(
        file: &str,
        initial_enabled: bool,
        expected_toggle_label: &str,
        expected_confirm_label: &str,
    ) {
        let (st, mut rx) = swfix4_loaded_state(file, true, true, true);
        let ring_color = build_kit_cached_for_state(&st).c.border_focus;
        let mut rt = Runtime::new(st, crate::ui::render_root, SWFIX4_VIEW, Env::new(true, 1.0));
        rt.enable_key_warnings();
        let mut clock = 0.0;
        swfix4_settle(&mut rt, &mut clock);
        while rx.try_recv().is_ok() {}

        let toggle_key = format!("ext-toggle-{file}");
        swfix4_assert_control(&rt, &toggle_key, "button", expected_toggle_label);
        swfix4_tab_to(&mut rt, &toggle_key, &mut clock, ring_color);

        // Return on Enable/Disable opens the confirm card without sending SetExtensionEnabled.
        swfix4_press(&mut rt, rune::Key::Enter, rune::Mods::NONE, &mut clock);
        assert!(
            rt.state.ext_confirm_toggle.is_some(),
            "SWFIX-4: Return on `{toggle_key}` must open ext-confirm-card"
        );
        assert!(
            rx.try_recv().is_err(),
            "SWFIX-4: opening confirm card must not send SetExtensionEnabled yet"
        );

        swfix4_assert_control(&rt, "ext-confirm-no", "button", "Cancel");
        swfix4_assert_control(&rt, "ext-confirm-yes", "button", expected_confirm_label);

        // Focus moves to Cancel (`ext-confirm-no`), matching web (`cancel.current?.focus()`),
        // with a visible unclipped focus ring.
        assert_eq!(
            rt.presented_focus_key(),
            Some("ext-confirm-no"),
            "SWFIX-4: opening confirm card must move focus to `ext-confirm-no` (Cancel)"
        );
        clock += 0.25;
        swfix4_assert_visible_unclipped_focus_ring(&mut rt, "ext-confirm-no", clock, ring_color);

        // Escape inside ext-confirm-card closes only the confirm card (modal stays open) and
        // returns focus to the toggle button.
        swfix4_press(&mut rt, rune::Key::Escape, rune::Mods::NONE, &mut clock);
        assert!(
            rt.state.ext_confirm_toggle.is_none(),
            "SWFIX-4: Escape on confirm card must close ext-confirm-card"
        );
        assert_eq!(
            rt.state.app.active_modal,
            Some(pp_state::ActiveModal::Extensions),
            "SWFIX-4: Escape on confirm card must keep Extensions modal open"
        );
        assert_eq!(
            rt.presented_focus_key(),
            Some(toggle_key.as_str()),
            "SWFIX-4: Escape on confirm card must return focus to `{toggle_key}`"
        );

        // Re-open confirm and press Return on Cancel -> dismisses confirm and returns focus.
        swfix4_press(&mut rt, rune::Key::Enter, rune::Mods::NONE, &mut clock);
        assert_eq!(rt.presented_focus_key(), Some("ext-confirm-no"));
        swfix4_press(&mut rt, rune::Key::Enter, rune::Mods::NONE, &mut clock);
        assert!(
            rt.state.ext_confirm_toggle.is_none(),
            "SWFIX-4: Return on Cancel must close ext-confirm-card"
        );
        assert!(
            rx.try_recv().is_err(),
            "SWFIX-4: Cancel must not dispatch SetExtensionEnabled"
        );
        assert_eq!(
            rt.presented_focus_key(),
            Some(toggle_key.as_str()),
            "SWFIX-4: Cancel must return focus to `{toggle_key}`"
        );

        // Re-open confirm with Return on toggle, Tab once to `ext-confirm-yes`, press Return.
        swfix4_press(&mut rt, rune::Key::Enter, rune::Mods::NONE, &mut clock);
        assert_eq!(rt.presented_focus_key(), Some("ext-confirm-no"));
        swfix4_press(&mut rt, rune::Key::Tab, rune::Mods::NONE, &mut clock);
        assert_eq!(
            rt.presented_focus_key(),
            Some("ext-confirm-yes"),
            "SWFIX-4: Tab from Cancel must land directly on `ext-confirm-yes`"
        );
        clock += 0.25;
        swfix4_assert_visible_unclipped_focus_ring(&mut rt, "ext-confirm-yes", clock, ring_color);

        swfix4_press(&mut rt, rune::Key::Enter, rune::Mods::NONE, &mut clock);
        assert!(
            rt.state.ext_confirm_toggle.is_none(),
            "SWFIX-4: Return on Confirm must close ext-confirm-card"
        );
        assert_eq!(
            rt.presented_focus_key(),
            Some(toggle_key.as_str()),
            "SWFIX-4: Confirm must return focus to `{toggle_key}`"
        );
        let mut sent = false;
        while let Ok(cmd) = rx.try_recv() {
            if matches!(
                cmd,
                crate::worker::BackendCommand::App(AppAction::SetExtensionEnabled {
                    file: ref f,
                    enabled,
                }) if f == file && enabled == !initial_enabled
            ) {
                sent = true;
            }
        }
        assert!(
            sent,
            "SWFIX-4: Return on `ext-confirm-yes` must dispatch SetExtensionEnabled(file={file}, enabled={})",
            !initial_enabled
        );
        let key_warnings = rt
            .key_warnings()
            .map(<[String]>::to_vec)
            .unwrap_or_default();
        assert!(
            key_warnings.is_empty(),
            "SWFIX-4: opening/closing ext-confirm-card must emit 0 key warnings, got {key_warnings:?}"
        );
    }

    #[test]
    fn swfix4_sn03_confirm_by_keyboard() {
        check_sn03_confirm_flow(
            "anthropic-subscription.ts",
            false,
            "Enable",
            "Confirm & Enable",
        );
        check_sn03_confirm_flow("guard.ts", true, "Disable", "Confirm & Disable");
    }

    #[inline(never)]
    fn check_sn03_guard_approval_rule(with_model: bool) {
        let (st, mut rx) = swfix4_loaded_state("guard.ts", true, with_model, with_model);
        let ring_color = build_kit_cached_for_state(&st).c.border_focus;
        let mut rt = Runtime::new(st, crate::ui::render_root, SWFIX4_VIEW, Env::new(true, 1.0));
        let mut clock = 0.0;
        swfix4_settle(&mut rt, &mut clock);
        while rx.try_recv().is_ok() {}

        assert_no_horizontal_overflow(
            &rt,
            "extensions-modal-card",
            if with_model {
                "swfix4 guard with-model 1280x800"
            } else {
                "swfix4 guard no-model 1280x800"
            },
        );

        let (raw, small) = swfix4_count_ext_raw_and_small(&rt);
        assert!(
            raw.is_empty() && small.is_empty(),
            "SWFIX-4: guard inspector (with_model={with_model}) must have 0 Raw/Small ext-* controls; raw={raw:?}, small={small:?}"
        );
        let all_audit = rt.a11y_audit();
        assert_eq!(
            all_audit.len(),
            1,
            "SWFIX-4: loaded guard inspector (with_model={with_model}) should only retain kit `input` SmallTarget (1 issue), got: {all_audit:#?}"
        );

        let group = swfix4_find_live(&rt, "ext-guard-approval-group");
        assert_eq!(
            group.role, "radiogroup",
            "SWFIX-4: approval rule container must have role radiogroup"
        );
        swfix4_assert_control(&rt, "ext-guard-approval-anyone", "radio", "Anyone");
        swfix4_assert_control(
            &rt,
            "ext-guard-approval-others",
            "radio",
            "Requires someone else",
        );
        let tree_before = rt.accessibility_json();
        let r_anyone = swfix4_find_a11y(&tree_before, "ext-guard-approval-anyone")
            .expect("a11y node ext-guard-approval-anyone");
        let r_others = swfix4_find_a11y(&tree_before, "ext-guard-approval-others")
            .expect("a11y node ext-guard-approval-others");
        assert!(swfix4_has_state(r_anyone, "checked"));
        assert!(!swfix4_has_state(r_others, "checked"));

        // Tab reaches the checked radio item (`ext-guard-approval-anyone`) with visible focus ring.
        swfix4_tab_to(&mut rt, "ext-guard-approval-anyone", &mut clock, ring_color);

        // Right arrow moves focus to `ext-guard-approval-others`, updates state, and sends setting.
        swfix4_press(&mut rt, rune::Key::Right, rune::Mods::NONE, &mut clock);
        assert_eq!(
            rt.presented_focus_key(),
            Some("ext-guard-approval-others"),
            "SWFIX-4: Right arrow must move focus to `ext-guard-approval-others`"
        );
        let tree_after = rt.accessibility_json();
        let r_anyone_after = swfix4_find_a11y(&tree_after, "ext-guard-approval-anyone")
            .expect("a11y node ext-guard-approval-anyone after Right");
        let r_others_after = swfix4_find_a11y(&tree_after, "ext-guard-approval-others")
            .expect("a11y node ext-guard-approval-others after Right");
        assert!(!swfix4_has_state(r_anyone_after, "checked"));
        assert!(swfix4_has_state(r_others_after, "checked"));
        clock += 0.25;
        swfix4_assert_visible_unclipped_focus_ring(
            &mut rt,
            "ext-guard-approval-others",
            clock,
            ring_color,
        );
        assert_eq!(
            rt.state.app.server_meta.approval_rule.as_deref(),
            Some("others")
        );
        let mut saw_others = false;
        while let Ok(cmd) = rx.try_recv() {
            if matches!(
                cmd,
                crate::worker::BackendCommand::App(AppAction::UpdateServerSetting {
                    ref key,
                    ref value,
                }) if key == "approvalRule" && value == &json!("others")
            ) {
                saw_others = true;
            }
        }
        assert!(
            saw_others,
            "SWFIX-4: Right arrow on approval rule must dispatch UpdateServerSetting(approvalRule=\"others\")"
        );

        // Left arrow moves back to `ext-guard-approval-anyone` and sends `"anyone"`.
        swfix4_press(&mut rt, rune::Key::Left, rune::Mods::NONE, &mut clock);
        assert_eq!(rt.presented_focus_key(), Some("ext-guard-approval-anyone"));
        assert_eq!(
            rt.state.app.server_meta.approval_rule.as_deref(),
            Some("anyone")
        );
        let mut saw_anyone = false;
        while let Ok(cmd) = rx.try_recv() {
            if matches!(
                cmd,
                crate::worker::BackendCommand::App(AppAction::UpdateServerSetting {
                    ref key,
                    ref value,
                }) if key == "approvalRule" && value == &json!("anyone")
            ) {
                saw_anyone = true;
            }
        }
        assert!(
            saw_anyone,
            "SWFIX-4: Left arrow on approval rule must dispatch UpdateServerSetting(approvalRule=\"anyone\")"
        );

        // Return on focused radio item sends the setting too.
        swfix4_press(&mut rt, rune::Key::Enter, rune::Mods::NONE, &mut clock);
        let mut saw_return = false;
        while let Ok(cmd) = rx.try_recv() {
            if matches!(
                cmd,
                crate::worker::BackendCommand::App(AppAction::UpdateServerSetting {
                    ref key,
                    ref value,
                }) if key == "approvalRule" && value == &json!("anyone")
            ) {
                saw_return = true;
            }
        }
        assert!(
            saw_return,
            "SWFIX-4: Return on focused approval radio must dispatch UpdateServerSetting"
        );

        // Tab leaves the radio group (single Tab stop for the checked item).
        swfix4_press(&mut rt, rune::Key::Tab, rune::Mods::NONE, &mut clock);
        assert_ne!(
            rt.presented_focus_key(),
            Some("ext-guard-approval-others"),
            "SWFIX-4: unchecked radio must not be a separate Tab stop"
        );
        if with_model {
            let stops = swfix4_collect_tab_order(&mut rt, &mut clock);
            eprintln!(
                "SWFIX-4 TAB ORDER [guard with-model] ({}): {stops:?}",
                stops.len()
            );
        }
    }

    #[test]
    fn swfix4_sn03_guard_approval_rule_by_keyboard() {
        check_sn03_guard_approval_rule(false);
        check_sn03_guard_approval_rule(true);
    }

    #[inline(never)]
    fn check_sn03_pip_compact() {
        let (st, mut rx) = swfix4_loaded_state("pip.ts", true, true, true);
        let ring_color = build_kit_cached_for_state(&st).c.border_focus;
        let mut rt = Runtime::new(st, crate::ui::render_root, SWFIX4_VIEW, Env::new(true, 1.0));
        let mut clock = 0.0;
        swfix4_settle(&mut rt, &mut clock);
        while rx.try_recv().is_ok() {}

        assert_no_horizontal_overflow(&rt, "extensions-modal-card", "swfix4 pip 1280x800");

        let (raw, small) = swfix4_count_ext_raw_and_small(&rt);
        assert!(
            raw.is_empty() && small.is_empty(),
            "SWFIX-4: PiP inspector must have 0 Raw/Small ext-* controls; raw={raw:?}, small={small:?}"
        );
        let all_audit = rt.a11y_audit();
        assert_eq!(
            all_audit.len(),
            1,
            "SWFIX-4: loaded PiP inspector should only retain kit `input` SmallTarget (1 issue), got: {all_audit:#?}"
        );

        let group = swfix4_find_live(&rt, "ext-pip-compact-group");
        assert_eq!(
            group.role, "radiogroup",
            "SWFIX-4: PiP compact container must have role radiogroup"
        );
        for &(tokens, label) in PIP_COMPACT_OPTIONS {
            swfix4_assert_control(&rt, &format!("ext-pip-compact-{tokens}"), "radio", label);
        }
        let tree_before = rt.accessibility_json();
        let r0 = swfix4_find_a11y(&tree_before, "ext-pip-compact-0")
            .expect("a11y node ext-pip-compact-0");
        assert!(swfix4_has_state(r0, "checked"));

        // Tab reaches the checked option (`ext-pip-compact-0`) with visible unclipped focus ring.
        swfix4_tab_to(&mut rt, "ext-pip-compact-0", &mut clock, ring_color);

        // Right arrow steps through 40k, 60k, 100k.
        for (expected_tokens, expected_key) in [
            (40_000u64, "ext-pip-compact-40000"),
            (60_000u64, "ext-pip-compact-60000"),
            (100_000u64, "ext-pip-compact-100000"),
        ] {
            swfix4_press(&mut rt, rune::Key::Right, rune::Mods::NONE, &mut clock);
            assert_eq!(
                rt.presented_focus_key(),
                Some(expected_key),
                "SWFIX-4: Right arrow must move focus to `{expected_key}`"
            );
            clock += 0.25;
            swfix4_assert_visible_unclipped_focus_ring(&mut rt, expected_key, clock, ring_color);
            assert_eq!(rt.state.app.server_meta.pip_compact_at, expected_tokens);
            let mut saw = false;
            while let Ok(cmd) = rx.try_recv() {
                if matches!(
                    cmd,
                    crate::worker::BackendCommand::App(AppAction::UpdateServerSetting {
                        ref key,
                        ref value,
                    }) if key == "pipCompactAt" && value == &json!(expected_tokens)
                ) {
                    saw = true;
                }
            }
            assert!(
                saw,
                "SWFIX-4: Right arrow must dispatch UpdateServerSetting(pipCompactAt={expected_tokens})"
            );
        }

        // Left arrow steps back to 60k; Home jumps to 0.
        swfix4_press(&mut rt, rune::Key::Left, rune::Mods::NONE, &mut clock);
        assert_eq!(rt.presented_focus_key(), Some("ext-pip-compact-60000"));
        assert_eq!(rt.state.app.server_meta.pip_compact_at, 60_000);
        while rx.try_recv().is_ok() {}

        swfix4_press(&mut rt, rune::Key::Home, rune::Mods::NONE, &mut clock);
        assert_eq!(rt.presented_focus_key(), Some("ext-pip-compact-0"));
        assert_eq!(rt.state.app.server_meta.pip_compact_at, 0);
        let mut saw_home = false;
        while let Ok(cmd) = rx.try_recv() {
            if matches!(
                cmd,
                crate::worker::BackendCommand::App(AppAction::UpdateServerSetting {
                    ref key,
                    ref value,
                }) if key == "pipCompactAt" && value == &json!(0u64)
            ) {
                saw_home = true;
            }
        }
        assert!(
            saw_home,
            "SWFIX-4: Home key must dispatch UpdateServerSetting(pipCompactAt=0)"
        );

        // Tab leaves the radio group (checked option is the single Tab stop).
        swfix4_press(&mut rt, rune::Key::Tab, rune::Mods::NONE, &mut clock);
        assert_ne!(
            rt.presented_focus_key(),
            Some("ext-pip-compact-40000"),
            "SWFIX-4: unchecked PiP compact radio must not be a separate Tab stop"
        );
        let stops = swfix4_collect_tab_order(&mut rt, &mut clock);
        eprintln!("SWFIX-4 TAB ORDER [pip] ({}): {stops:?}", stops.len());
    }

    #[test]
    fn swfix4_sn03_pip_compact_by_keyboard() {
        check_sn03_pip_compact();
    }

    #[inline(never)]
    fn check_x341_open_web_has_focus_ring() {
        let (mut st, mut rx) = swfix4_loaded_state("change-atlas.ts", true, true, true);
        st.app.active_session = Some(101);
        if let Some(ext) = st.app.extensions.as_mut() {
            ext.modules.push(swfix4_module_row(
                "change-atlas.ts",
                "Change Atlas",
                "drop-in",
                true,
            ));
        }
        st.app
            .server_meta
            .ui
            .push(pp_protocol::types::ExtensionUiModuleInfo {
                module: "change-atlas".into(),
                title: "Change Atlas".into(),
                url: "/x/change-atlas/1/index.js".into(),
                tools: Vec::new(),
            });
        let ring_color = build_kit_cached_for_state(&st).c.border_focus;
        let mut rt = Runtime::new(st, crate::ui::render_root, SWFIX4_VIEW, Env::new(true, 1.0));
        let mut clock = 0.0;
        swfix4_settle(&mut rt, &mut clock);
        while rx.try_recv().is_ok() {}

        let btn_key = "ext-inspector-open-web-change-atlas.ts";
        swfix4_assert_control(&rt, btn_key, "button", crate::ext_ui::OPEN_IN_WEB_LABEL);

        // Decorative external-link icon must be hidden from the accessibility tree.
        let a11y = rt.accessibility_json();
        let btn_node = swfix4_find_a11y(&a11y, btn_key)
            .unwrap_or_else(|| panic!("X-341: missing a11y node `{btn_key}`"));
        let non_text_children: Vec<_> = btn_node["children"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|c| {
                c["role"].as_str() != Some("text") && c["role"].as_str() != Some("staticText")
            })
            .collect();
        eprintln!("X-341 a11y node `{btn_key}`: {btn_node}");
        assert!(
            non_text_children.is_empty(),
            "X-341: decorative icons::EXTERNAL inside `{btn_key}` must be a11y_hidden, \
             found non-text children: {non_text_children:?}"
        );

        // Tab reaches Open in web app and paints an unclipped kit focus ring.
        swfix4_tab_to(&mut rt, btn_key, &mut clock, ring_color);

        // Space and Return both activate Open in web app.
        for activate in [rune::Key::Text(" ".into()), rune::Key::Enter] {
            swfix4_press(&mut rt, activate.clone(), rune::Mods::NONE, &mut clock);
            let mut opened = false;
            while let Ok(cmd) = rx.try_recv() {
                if matches!(cmd, crate::worker::BackendCommand::OpenInWebApp { .. }) {
                    opened = true;
                }
            }
            assert!(
                opened,
                "X-341: activating `{btn_key}` via {activate:?} must dispatch OpenInWebApp"
            );
        }
    }

    #[test]
    fn a11y28_x341_open_web_has_focus_ring() {
        check_x341_open_web_has_focus_ring();
    }
}
