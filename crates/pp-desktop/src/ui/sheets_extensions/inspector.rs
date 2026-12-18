use pp_protocol::types::{
    ExtensionModuleRow, ExtensionsResponse, GuardDisplayState, GuardStatus,
};
use pp_state::AppAction;
use rune::{Color, Cursor, El, ScrollSpec, col, el, row, text};
use rune_kit::Kit;
use serde_json::json;

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketScrollBar, PocketTokens};
use crate::ui::icons;

use super::widgets::{is_drop_in, resolve_selected_file, wrapped_text, badge_pill, badge_pill_icon, primary_button, secondary_button, secondary_icon_button};
use super::capabilities::render_capabilities_card;
use super::settings_form::render_extension_settings_card;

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
        col().w_full().py(48.0).center().child(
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
        .px(14.0)
        .py(10.0)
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
                        .child(
                            text(&m.file)
                                .font(k.ty.mono)
                                .color(t.muted)
                                .truncate(),
                        ),
                )
                .child(header_badges),
        );

    if let Some(path) = m.path.as_deref().filter(|p| !p.trim().is_empty()) {
        header_col = header_col.child(
            text(path)
                .font(k.ty.mono)
                .color(t.faint)
                .truncate(),
        );
    }

    if !m.summary.trim().is_empty() {
        header_col = header_col.child(wrapped_text(&m.summary, k.ty.small, t.body));
    }

    let mut body = col()
        .key(format!("ext-inspector-body-{}", m.file))
        .w_full()
        .pb(16.0)
        .gap(12.0)
        .child(header_col);

    // Error callout
    if let Some(err) = m.error.as_deref().filter(|e| !e.trim().is_empty()) {
        body = body.child(
            col()
                .key(format!("ext-err-callout-{}", m.file))
                .w_full()
                .min_w(0.0)
                .padding(11.0)
                .gap(5.0)
                .radius(10.0)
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
    let confirm_reason = toggle_confirm_reason(m, next_enabled);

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
        row()
            .key(format!("ext-toggle-{}", m.file))
            .px(12.0)
            .py(6.0)
            .gap(7.0)
            .items_center()
            .radius(t.r_control)
            .fill(if is_on { t.card } else { t.brand_fill })
            .border(1.0, if is_on { t.hair_strong } else { t.brand_fill })
            .hover_fill(if is_on { k.c.hover } else { t.brand_fill_hover })
            .cursor(Cursor::Pointer)
            .hit()
            .on_press(move |st: &mut DesktopState| {
                if let Some(reason) = confirm_reason {
                    st.ext_confirm_toggle =
                        Some((file_cl.clone(), next_enabled, reason.to_string()));
                } else {
                    st.ext_confirm_toggle = None;
                    st.dispatch(AppAction::SetExtensionEnabled {
                        file: file_cl.clone(),
                        enabled: next_enabled,
                    });
                }
            })
            .child(if is_on {
                el().size(7.0, 7.0).radius(t.r_pill).fill(t.ok)
            } else {
                icons::svg(&icons::CHECK, 12.5, t.brand_fill_ink)
            })
            .child(
                text(label)
                    .font(k.ty.small_medium)
                    .color(if is_on { t.text } else { t.brand_fill_ink }),
            )
    };

    let mut controls_bar = row()
        .key(format!("ext-controls-{}", m.file))
        .w_full()
        .gap(8.0)
        .items_center()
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

    body = body.child(controls_bar);

    // Browser UI status: modules in ServerMeta::ui without a native desktop port
    if crate::ext_ui::unsupported_module_for(&s.app.server_meta.ui, m.slug()).is_some() {
        let open_btn = row()
            .key(format!("ext-inspector-open-web-{}", m.file))
            .min_h(26.0)
            .px(12.0)
            .py(5.0)
            .gap(6.0)
            .items_center()
            .radius(t.r_control)
            .fill(t.brand_fill)
            .cursor(Cursor::Pointer)
            .hit()
            .role("button")
            .focusable(true)
            .press_on_return()
            .label(crate::ext_ui::OPEN_IN_WEB_LABEL)
            .help("Open Pi Pocket in your browser to use this extension's screens")
            .on_press(|st: &mut DesktopState| {
                crate::ext_ui::open_in_web_app(st);
            })
            .child(icons::svg(&icons::EXTERNAL, 13.0, t.brand_fill_ink))
            .child(
                text(crate::ext_ui::OPEN_IN_WEB_LABEL)
                    .font(k.ty.small_medium)
                    .color(t.brand_fill_ink),
            );

        body = body.child(
            col()
                .key(format!("ext-web-only-card-{}", m.file))
                .w_full()
                .min_w(0.0)
                .padding(12.0)
                .gap(8.0)
                .radius(10.0)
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
        body = body.child(
            row()
                .key(format!("ext-native-port-{}", m.file))
                .w_full()
                .min_w(0.0)
                .px(10.0)
                .py(7.0)
                .gap(6.0)
                .items_center()
                .radius(t.r_row)
                .fill(t.card)
                .border(1.0, t.hair)
                .child(icons::svg(&icons::CHECK, 12.5, t.ok))
                .child(
                    text(format!("Desktop screen: {}", port.place))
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
        body = body.child(
            col()
                .key("ext-confirm-card")
                .w_full()
                .min_w(0.0)
                .padding(12.0)
                .gap(8.0)
                .radius(10.0)
                .fill(t.warn_soft)
                .border(1.0, t.warn.alpha(0.55))
                .child(
                    row()
                        .gap(6.0)
                        .items_center()
                        .child(icons::svg(&icons::ALERT, 14.0, t.warn))
                        .child(text(heading).font(k.ty.small_medium).color(t.warn).flow()),
                )
                .child(wrapped_text(reason, k.ty.small, t.text))
                .child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .items_center()
                        .child(
                            row()
                                .key("ext-confirm-yes")
                                .px(12.0)
                                .py(6.0)
                                .radius(t.r_control)
                                .fill(t.warn)
                                .cursor(Cursor::Pointer)
                                .hit()
                                .on_press(move |st: &mut DesktopState| {
                                    st.ext_confirm_toggle = None;
                                    st.dispatch(AppAction::SetExtensionEnabled {
                                        file: pf.clone(),
                                        enabled: pe,
                                    });
                                })
                                .child(
                                    text(if pe {
                                        "Confirm & Enable"
                                    } else {
                                        "Confirm & Disable"
                                    })
                                    .font(k.ty.small_medium)
                                    .color(t.ink_on(t.warn)),
                                ),
                        )
                        .child(secondary_button(
                            "ext-confirm-no",
                            "Cancel",
                            k,
                            t,
                            |st| {
                                st.ext_confirm_toggle = None;
                            },
                        )),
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

fn toggle_confirm_reason(m: &ExtensionModuleRow, next_enabled: bool) -> Option<&'static str> {
    if m.file == "guard.ts" && !next_enabled {
        return Some(
            "Turning off Lancet Guard stops automatic safety classification of shell commands and risky tool calls.",
        );
    }
    if m.file == "anthropic-subscription.ts" && next_enabled {
        return Some(
            "Turning on Anthropic Subscription routes Claude requests through your personal subscription session rather than an API key.",
        );
    }
    if is_drop_in(m) && next_enabled {
        return Some(
            "Drop-in extensions run directly inside your Pi Pocket server process with access to your workspace and environment.",
        );
    }
    None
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

fn render_guard_card(
    s: &DesktopState,
    ext: &ExtensionsResponse,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let guard = &ext.guard;
    let is_active = guard.display_state() == GuardDisplayState::Active;
    let is_installed = guard.available || guard.ready;
    let (status_label, status_fg, status_bg) = guard_card_status(guard, t);

    let model_state = guard
        .model
        .as_ref()
        .and_then(|v| v.get("state").and_then(|x| x.as_str()).or_else(|| v.as_str()));
    let model_detail = guard
        .model
        .as_ref()
        .and_then(|v| v.get("detail").and_then(|x| x.as_str()));

    let status_pill = if is_active {
        badge_pill_icon(&icons::CHECK, 12.5, status_label, status_fg, status_bg, k, t)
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
        status_badges = status_badges.child(
            badge_pill(mode, t.link, t.well, k, t).key("ext-guard-badge-mode"),
        );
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
        .radius(10.0)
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
                                .radius(6.0)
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

    // approvalRule segmented toggle ("anyone" vs "others")
    let cur_rule = s
        .app
        .server_meta
        .approval_rule
        .as_deref()
        .unwrap_or("anyone");
    let is_others = cur_rule.eq_ignore_ascii_case("others");

    let rule_pill = |key: &'static str, label: &'static str, value: &'static str, active: bool| -> El {
        row()
            .key(key)
            .px(10.0)
            .py(5.0)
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
            .cursor(Cursor::Pointer)
            .hit()
            .on_press(move |st: &mut DesktopState| {
                st.app.server_meta.approval_rule = Some(value.to_string());
                st.dispatch(AppAction::UpdateServerSetting {
                    key: "approvalRule".to_string(),
                    value: json!(value),
                });
            })
            .child(
                text(label)
                    .font(k.ty.small_medium)
                    .color(if active { t.brand } else { t.muted }),
            )
    };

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
            .child(
                row()
                    .items_center()
                    .child(
                        row()
                            .padding(2.0)
                            .gap(2.0)
                            .items_center()
                            .radius(t.r_control)
                            .fill(t.well)
                            .border(1.0, t.hair)
                            .child(rule_pill(
                                "ext-guard-approval-anyone",
                                "Anyone",
                                "anyone",
                                !is_others,
                            ))
                            .child(rule_pill(
                                "ext-guard-approval-others",
                                "Requires someone else",
                                "others",
                                is_others,
                            )),
                    ),
            ),
    );

    card
}

fn render_pip_card(s: &DesktopState, k: &Kit, t: &PocketTokens) -> El {
    let cur = s.app.server_meta.pip_compact_at;

    let mut seg = row()
        .padding(2.0)
        .gap(2.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.well)
        .border(1.0, t.hair);
    for &(tokens, label) in PIP_COMPACT_OPTIONS {
        let active = cur == tokens;
        seg = seg.child(
            row()
                .key(format!("ext-pip-compact-{tokens}"))
                .px(10.0)
                .py(5.0)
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
                .cursor(Cursor::Pointer)
                .hit()
                .on_press(move |st: &mut DesktopState| {
                    st.app.server_meta.pip_compact_at = tokens;
                    st.dispatch(AppAction::UpdateServerSetting {
                        key: "pipCompactAt".to_string(),
                        value: json!(tokens),
                    });
                })
                .child(
                    text(label)
                        .font(k.ty.small_medium)
                        .color(if active { t.brand } else { t.muted }),
                ),
        );
    }

    col()
        .key("ext-pip-card")
        .w_full()
        .min_w(0.0)
        .padding(13.0)
        .gap(8.0)
        .radius(10.0)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .child(
            row()
                .gap(7.0)
                .items_center()
                .child(
                    el().size(22.0, 22.0)
                        .center()
                        .radius(6.0)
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
        let mut st = DesktopState::new_with_demo(None, None, false);
        st.app.extensions = Some(ExtensionsResponse {
            modules: Vec::new(),
            guard: GuardStatus {
                enabled,
                available,
                ready: false,
                ..GuardStatus::default()
            },
            drop_ins: None,
        });
        let mut rt = Runtime::new(st, t141_guard_card_only, (640.0, 480.0), Env::new(true, 1.0));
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
            !off_texts
                .iter()
                .any(|t| t == "Active"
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
            !missing_texts
                .iter()
                .any(|t| t == "Off"
                    || t == "Active"
                    || t == "Unavailable"
                    || t.to_ascii_lowercase().contains("failed")),
            "T-141: not-installed guard card must be distinct from off/active/failed; got {missing_texts:?}"
        );

        t141_assert_guard_card_colors();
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
                detail: Some("Lancet Guard is off (PI_POCKET_GUARD=off); tools run unguarded.".into()),
                model: None,
                ..GuardStatus::default()
            },
            drop_ins: None,
        });

        let mut rt = Runtime::new(st, t141_guard_card_only, (640.0, 480.0), Env::new(true, 1.0));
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
                    detail: Some("Lancet Guard is off (PI_POCKET_GUARD=off); tools run unguarded.".into()),
                    model: None,
                    ..GuardStatus::default()
                };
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
        for child in all.iter().filter(|e| !e.exiting && e.parent == Some(card_idx)) {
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
}

