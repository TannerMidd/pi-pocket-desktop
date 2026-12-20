use pp_protocol::types::{ConversationId, DesignArtifactSummary};
use pp_state::InspectorTab;
use rune::{Color, Cursor, El, ScrollSpec, TextStyle, Tx, col, el, row, text};
use rune_kit::{FocusRingMetrics, Kit, headless};

use crate::app_state::{DesignTab, DesktopState};
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketScrollBar, PocketTokens, scroll_bar_style};
use crate::ui::icons;
use crate::ui::sheets_settings::widgets::{kit_focus_ring, sheet_button, sheet_toggle};
use crate::ui::tab_list::{TabNav, tab_list};
use crate::ui::working_mark::{WorkingKind, working_mark};
use crate::worker::BackendCommand;

use super::widgets::{pill_badge, small_action_btn};

/// Builds the safe `http(s)` address for opening the active design in the real browser
/// (`/a/<conv>/<id>/<ver>`), stripped of any query/fragment/userinfo so no token ever enters
/// the URL.
pub(super) fn design_browser_url(
    server_url: &str,
    conv_id: ConversationId,
    selected_art: Option<&DesignArtifactSummary>,
    active_version: Option<u32>,
) -> Option<String> {
    let mut parsed = crate::links::safe_web_url(server_url)?;
    parsed.set_query(None);
    parsed.set_fragment(None);
    let base_url = parsed.as_str().trim_end_matches('/');
    let raw = if let Some(art) = selected_art {
        let ver = active_version.unwrap_or_else(|| art.latest_version());
        crate::ui::overlays_parity::artifact_browser_url(base_url, conv_id, &art.id, ver)
    } else {
        format!("{base_url}/")
    };
    crate::links::safe_web_url(&raw).map(String::from)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_studio_header(
    s: &DesktopState,
    conv_id: ConversationId,
    artifacts: &[DesignArtifactSummary],
    selected_art: Option<&DesignArtifactSummary>,
    active_version: Option<u32>,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let browser_url = design_browser_url(&s.app.server_url, conv_id, selected_art, active_version);

    let error = s.design.artifacts_error.as_ref().filter(|_| !s.design.artifacts_loading);
    let retry = error.is_some();
    let refresh_btn = small_action_btn(
        "design-hdr-refresh",
        &icons::RELOAD,
        if retry { "Retry" } else { "Refresh" },
        false,
        k,
        t,
        move |st: &mut DesktopState| {
            st.design.artifacts_loading = true;
            st.design.artifacts_error = None;
            st.send_command(BackendCommand::LoadDesignArtifacts { conv_id });
            if retry {
                return;
            }
            if crate::ui::server_compat::server_feature_available(
                st,
                crate::ui::server_compat::ServerFeature::DesignSystem,
            ) {
                st.design.system_loading = true;
                st.send_command(BackendCommand::LoadDesignSystem {
                    conv_id,
                    revision: None,
                });
            }
            if let Some(aid) = st.design.selected_artifact.clone() {
                let ver_num = st.design.selected_version.unwrap_or(0);
                let vp = st.design.effective_viewport_api_str();
                let is_deck = st
                    .design_artifacts_for(conv_id)
                    .iter()
                    .find(|a| a.id == aid)
                    .is_some_and(DesignArtifactSummary::is_deck);
                let slide = is_deck.then_some(st.design.deck_slide.max(1));
                let tweaks = st.design.active_tweaks_value(conv_id, &aid);
                let key = crate::app_state::design_preview_cache_key(
                    conv_id,
                    &aid,
                    ver_num,
                    &vp,
                    slide,
                    tweaks.as_ref(),
                );
                st.decoded_images.remove(&key);
                st.send_command(BackendCommand::LoadDesignDetail {
                    conv_id,
                    artifact_id: aid.clone(),
                });
                if ver_num > 0 {
                    st.send_command(BackendCommand::LoadDesignSource {
                        conv_id,
                        artifact_id: aid,
                        version: ver_num,
                    });
                }
                st.refresh_active_design_previews();
            }
        },
    );

    let open_browser_body = row()
        .key("design-hdr-browser")
        .min_h(26.0)
        .px(8.5)
        .gap(5.0)
        .items_center()
        .fluid()
        .radius(t.r_control)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .hover_fill(t.card_raised)
        .cursor(Cursor::Pointer)
        .help("Open this design in your browser")
        .hit()
        .child(icons::svg(&icons::EXTERNAL, 12.5, t.muted).a11y_hidden())
        .child(
            text("Open in Browser")
                .font(k.ty.small_medium)
                .color(t.text)
                .truncate()
                .fluid(),
        );
    let open_browser_btn = headless::Button::new(kit_focus_ring(open_browser_body, k))
        .label("Open in Browser")
        .press_on_return(true)
        .on_press(move |st: &mut DesktopState, tx: &mut Tx| {
            let Some(url) = browser_url.as_deref() else {
                st.app
                    .push_notice("error", "No valid server address to open in browser.");
                return;
            };
            if let Err(err) = tx.open_url(url) {
                st.app
                    .push_notice("error", format!("Could not open browser: {err}"));
            }
        })
        .build();

    let close_btn = sheet_button(
        el().key("design-hdr-close")
            .size(26.0, 26.0)
            .center()
            .radius(t.r_control)
            .fill(Color::TRANSPARENT)
            .hover_fill(t.card_raised)
            .help("Close Design Studio")
            .child(icons::svg(&icons::CLOSE, 14.0, t.muted).a11y_hidden()),
        "Close Design Studio",
        false,
        k,
        |st: &mut DesktopState| {
            st.open_inspector(InspectorTab::Design);
        },
    );

    let title_group = row()
        .key("design-hdr-title")
        .gap(6.0)
        .items_center()
        .fluid()
        .child(icons::svg(&icons::SPARKLE, 15.0, t.brand))
        .child(
            text("Design Studio")
                .font(k.text(TextStyle::new(13.0, 640.0).lh(16.0)))
                .color(t.text)
                .truncate()
                .fluid(),
        )
        .child(if s.design.artifacts_loading {
            working_mark(WorkingKind::Spinner, 14.0, t.brand, "design-artifacts-spinner", t)
        } else if artifacts.is_empty() && (retry || !s.design.artifacts_by_room.contains_key(&conv_id)) {
            el()
        } else {
            pill_badge(artifacts.len().to_string(), t.muted, t.well, t.hair, k, t)
        });

    let mut actions_group = row()
        .key("design-hdr-actions")
        .gap(4.0)
        .items_center()
        .flex_wrap()
        .min_w(0.0)
        .child(refresh_btn)
        .child(open_browser_btn);
    if s.app.inspector != InspectorTab::Design {
        actions_group = actions_group.child(close_btn);
    }

    let title_row = row()
        .key("design-hdr-top")
        .w_full()
        .min_w(0.0)
        .gap(6.0)
        .flex_wrap()
        .items_center()
        .justify_between()
        .child(title_group)
        .child(actions_group);

    let mut header = col()
        .key("design-studio-header")
        .w_full()
        .min_w(0.0)
        .px(12.0)
        .py(9.0)
        .gap(7.0)
        .fill(t.pane)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(title_row);

    if let Some(error) = error {
        header = header.child(
            text(error)
                .key("design-artifacts-error")
                .font(k.ty.small)
                .color(t.err)
                .w_full()
                .truncate()
                .help(error.clone()),
        );
    }

    if !artifacts.is_empty() {
        const GAP: f32 = 5.0;
        let pill_h = (k.caption().line_height.ceil() + 9.0).max(25.0);
        let ring = k
            .metrics
            .focus_ring
            .unwrap_or_else(|| FocusRingMetrics::kit(k));
        // Tab reveals the pill's bounds, not the outer focus ring.
        let inset = ring.width + ring.offset.max(0.0);
        let mut picker = row()
            .w_full()
            .min_w(0.0)
            .padding(inset)
            .pr(inset + scroll_bar_style(k).strip())
            .gap(GAP)
            .flex_wrap()
            .items_center();

        for art in artifacts {
            let is_sel = selected_art.is_some_and(|a| a.id == art.id);
            let art_id = art.id.clone();
            let title = if art.title.trim().is_empty() {
                art.id.as_str()
            } else {
                art.title.as_str()
            };
            let latest = art.latest_version();
            let kind_label = if art.is_deck() { "deck" } else { "page" };
            let grp_opt = art.group.as_deref().filter(|g| !g.trim().is_empty());
            let mut accessible_name = format!("{title} {kind_label}");
            if let Some(grp) = grp_opt {
                accessible_name.push(' ');
                accessible_name.push_str(grp);
            }
            accessible_name.push_str(&format!(" v{latest}"));

            let mut pill = row()
                .key(format!("design-pick-{}", art.id))
                .min_w(24.0)
                .h(pill_h)
                .px(8.0)
                .gap(5.0)
                .items_center()
                .fluid()
                .radius(t.r_pill)
                .fill(if is_sel { t.brand_soft } else { t.card })
                .border(1.0, if is_sel { t.brand.alpha(0.55) } else { t.hair })
                .hover_fill(if is_sel { t.brand_soft } else { t.card_raised })
                .child(
                    text(title)
                        .font(if is_sel {
                            k.ty.small_medium
                        } else {
                            k.ty.small
                        })
                        .color(if is_sel { t.brand } else { t.text })
                        .truncate()
                        .fluid()
                        .max_w(160.0),
                )
                .child(pill_badge(
                    kind_label,
                    if art.is_deck() { t.spark } else { t.muted },
                    t.well,
                    t.hair,
                    k,
                    t,
                ));

            if let Some(grp) = grp_opt {
                pill = pill
                    .child(pill_badge(grp, t.link, t.well, t.link.alpha(0.35), k, t).max_w(96.0));
            }

            pill = pill.child(
                text(format!("v{latest}"))
                    .font(k.text(crate::theme_kit::BADGE.mono()))
                    .color(if is_sel { t.brand } else { t.muted }),
            );

            picker = picker.child(sheet_toggle(
                pill,
                accessible_name,
                None,
                is_sel,
                k,
                move |st: &mut DesktopState| {
                    st.select_design_artifact(art_id.clone(), None);
                },
            ));
        }

        header = header.child(
            col()
                .key("design-artifact-picker")
                .role("group")
                .label("Design artifacts")
                .w_full()
                .min_w(0.0)
                .max_h(2.0 * pill_h + GAP + 2.0 * inset)
                .scroll(ScrollSpec::default())
                .scroll_margin(inset)
                .child(picker)
                .pocket_scroll_bar(k),
        );
    }

    header
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_mode_tabs(
    active: DesignTab,
    version_count: usize,
    open_comments: usize,
    has_system: bool,
    design_system_available: bool,
    check_errors: u32,
    check_warnings: u32,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let check_badge = if check_errors > 0 {
        Some((format!("{check_errors}E"), t.err, t.err_soft))
    } else if check_warnings > 0 {
        Some((format!("{check_warnings}W"), t.warn, t.warn_soft))
    } else {
        None
    };

    type TabBadge = (String, Color, Color);
    let mut specs: Vec<(DesignTab, &'static str, Option<TabBadge>)> = vec![
        (DesignTab::Canvas, "Canvas", None),
        (
            DesignTab::Versions,
            "Versions",
            (version_count > 0).then(|| (version_count.to_string(), t.muted, t.card)),
        ),
        (
            DesignTab::Comments,
            "Comments",
            (open_comments > 0).then(|| (open_comments.to_string(), t.brand, t.brand_soft)),
        ),
    ];
    if design_system_available {
        specs.push((
            DesignTab::System,
            "System",
            has_system.then(|| ("DS".into(), t.ok, t.ok_soft)),
        ));
        specs.push((DesignTab::Check, "Check", check_badge));
    }

    let nav = TabNav::new(
        specs
            .iter()
            .map(|(tab, _, _)| format!("design-tab-{tab:?}")),
    );

    let mut strip = row()
        .key("design-mode-tabs")
        .w_full()
        .min_w(0.0)
        .px(12.0)
        .py(6.0)
        .gap(4.0)
        .flex_wrap()
        .items_center()
        .fill(t.well)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair);

    for (index, (tab, label, badge)) in specs.into_iter().enumerate() {
        let is_on = active == tab;
        let name = match &badge {
            Some((btxt, _, _)) => format!("{label} {btxt}"),
            None => label.to_string(),
        };
        let mut item = row()
            .key(format!("design-tab-{tab:?}"))
            .min_w(24.0)
            .min_h(26.0)
            .px(9.0)
            .gap(5.0)
            .items_center()
            .radius(t.r_control)
            .fill(if is_on {
                t.card_raised
            } else {
                Color::TRANSPARENT
            })
            .border(
                1.0,
                if is_on {
                    t.hair_strong
                } else {
                    Color::TRANSPARENT
                },
            )
            .hover_fill(if is_on { t.card_raised } else { t.card })
            .child(
                text(label)
                    .font(if is_on { k.ty.small_medium } else { k.ty.small })
                    .color(if is_on { t.text } else { t.muted }),
            );

        if let Some((btxt, bfg, bbg)) = badge {
            item = item.child(pill_badge(btxt, bfg, bbg, bfg.alpha(0.35), k, t));
        }

        strip = strip.child(
            nav.tab(index, item, name, is_on, k, move |st: &mut DesktopState| {
                st.design.tab = tab;
            }),
        );
    }

    tab_list(strip, "Design modes")
}
