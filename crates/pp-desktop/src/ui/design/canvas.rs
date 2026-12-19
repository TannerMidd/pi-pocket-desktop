use pp_protocol::types::{ConversationId, DesignArtifactSummary};
use pp_state::format_bytes;
use rune::{Align, Cursor, El, ScrollSpec, SurfaceFit, TextStyle, Tx, col, el, row, text};
use rune_kit::{Kit, headless};

use crate::app_state::{DesignBackdrop, DesignTab, DesignViewport, DesktopState};
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketScrollBar, PocketTokens, color_u32};
use crate::ui::icons;
use crate::ui::sheets_settings::widgets::kit_focus_ring;
use crate::worker::BackendCommand;

use super::format_variation_for_pi;
use super::widgets::{seg_btn, small_action_btn};

pub(super) fn render_canvas_tab(
    s: &DesktopState,
    conv_id: ConversationId,
    artifacts: &[DesignArtifactSummary],
    selected_art: Option<&DesignArtifactSummary>,
    active_version: Option<u32>,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let mut inner = col().w_full().min_w(0.0).padding(12.0).gap(10.0);

    // 1. Canvas toolbar: Viewport switcher, Backdrop toggle, Render Preview, Export actions
    let mut vp_group = row()
        .key("design-vp-group")
        .role("group")
        .label("Viewport")
        .min_w(0.0)
        .gap(2.0)
        .padding(2.0)
        .flex_wrap()
        .radius(t.r_control)
        .fill(t.well)
        .border(1.0, t.hair);
    for vp in [
        DesignViewport::Desktop,
        DesignViewport::Tablet,
        DesignViewport::Mobile,
    ] {
        let active = s.design.viewport == vp;
        vp_group = vp_group.child(
            seg_btn(
                format!("design-vp-{vp:?}"),
                vp.label(),
                active,
                k,
                t,
                move |st: &mut DesktopState| {
                    if st.design.viewport != vp {
                        st.design.viewport = vp;
                        st.render_active_design_preview();
                    }
                },
            )
            .help(format!("{} ({})", vp.label(), vp.dimensions_label())),
        );
    }

    let mut bd_group = row()
        .key("design-backdrop-group")
        .role("group")
        .label("Backdrop")
        .min_w(0.0)
        .gap(2.0)
        .padding(2.0)
        .flex_wrap()
        .radius(t.r_control)
        .fill(t.well)
        .border(1.0, t.hair);
    for bd in [
        DesignBackdrop::Auto,
        DesignBackdrop::Light,
        DesignBackdrop::Dark,
    ] {
        let active = s.design.backdrop == bd;
        bd_group = bd_group.child(seg_btn(
            format!("design-bd-{bd:?}"),
            bd.label(),
            active,
            k,
            t,
            move |st: &mut DesktopState| {
                st.design.backdrop = bd;
            },
        ));
    }

    let mut toolbar = row()
        .key("design-canvas-toolbar")
        .w_full()
        .min_w(0.0)
        .gap(6.0)
        .flex_wrap()
        .items_center()
        .child(vp_group)
        .child(bd_group);

    if let Some(art) = selected_art {
        let aid = art.id.clone();
        let ver = active_version.unwrap_or_else(|| art.latest_version());
        let vp_str = s.design.viewport.as_api_str().to_string();

        let aid_render = aid.clone();
        let vp_render = vp_str.clone();
        toolbar = toolbar.child(
            small_action_btn(
                "design-render-btn",
                &icons::EYE,
                if s.design.preview_loading {
                    "Rendering…"
                } else {
                    "Render"
                },
                true,
                k,
                t,
                move |st: &mut DesktopState| {
                    let key = format!("design:{conv_id}:{aid_render}:{ver}:{vp_render}");
                    st.decoded_images.remove(&key);
                    st.design.preview_loading = true;
                    st.design.preview_error = None;
                    st.send_command(BackendCommand::RenderDesignPreview {
                        conv_id,
                        artifact_id: aid_render.clone(),
                        version: Some(ver),
                        viewport: vp_render.clone(),
                    });
                },
            )
            .help("Render Chromium preview on server"),
        );

        // Export quick actions
        let mut export_row = row()
            .key("design-export-bar")
            .min_w(0.0)
            .gap(4.0)
            .flex_wrap()
            .items_center();
        let formats: &[(&str, &str)] = if art.is_deck() {
            &[
                ("png", "PNG"),
                ("pdf", "PDF"),
                ("pptx", "PPTX"),
                ("html", "HTML Zip"),
            ]
        } else {
            &[("png", "PNG"), ("pdf", "PDF"), ("html", "HTML Zip")]
        };
        for &(fmt, label) in formats {
            let aid_exp = aid.clone();
            let vp_exp = vp_str.clone();
            let fmt_owned = fmt.to_string();
            export_row = export_row.child(small_action_btn(
                format!("design-exp-{fmt}"),
                &icons::EXTERNAL,
                label,
                false,
                k,
                t,
                move |st: &mut DesktopState| {
                    st.send_command(BackendCommand::ExportDesign {
                        conv_id,
                        artifact_id: aid_exp.clone(),
                        version: Some(ver),
                        format: fmt_owned.clone(),
                        viewport: Some(vp_exp.clone()),
                    });
                },
            ));
        }
        toolbar = toolbar.child(export_row);
    }

    inner = inner.child(toolbar);

    // Last export notice banner
    if let Some(exp) = s.design.last_export.as_ref() {
        let exp_path = exp.path.clone();
        inner = inner.child(
            row()
                .key("design-last-export")
                .w_full()
                .min_w(0.0)
                .px(10.0)
                .py(7.0)
                .gap(8.0)
                .flex_wrap()
                .items_center()
                .radius(t.r_row)
                .fill(t.ok_soft)
                .border(1.0, t.ok.alpha(0.38))
                .child(icons::svg(&icons::CHECK, 13.5, t.ok))
                .child(
                    col()
                        .grow(1.0)
                        .fluid()
                        .gap(1.0)
                        .child(
                            text(format!(
                                "Saved {} ({})",
                                exp.name,
                                format_bytes(exp.size as f64)
                            ))
                            .font(k.ty.small_medium)
                            .color(t.text)
                            .flow(),
                        )
                        .child(
                            text(&exp.path)
                                .font(TextStyle::new(10.0, 480.0).mono().lh(13.0))
                                .color(t.muted)
                                .truncate()
                                .fluid(),
                        ),
                )
                .child({
                    let copy_body = row()
                        .key("design-copy-export-path")
                        .min_w(24.0)
                        .min_h(24.0)
                        .px(7.0)
                        .py(3.5)
                        .gap(4.0)
                        .items_center()
                        .justify_center()
                        .fluid()
                        .radius(t.r_control)
                        .fill(t.card)
                        .border(1.0, t.hair_strong)
                        .hover_fill(t.card_raised)
                        .cursor(Cursor::Pointer)
                        .hit()
                        .child(icons::svg(&icons::COPY, 12.0, t.muted).a11y_hidden())
                        .child(text("Copy path").font(k.ty.small).color(t.text));
                    headless::Button::new(kit_focus_ring(copy_body, k))
                        .label("Copy path")
                        .press_on_return(true)
                        .on_press(move |st: &mut DesktopState, tx: &mut Tx| {
                            tx.copy(exp_path.clone());
                            st.app.push_notice("info", "Copied export path");
                        })
                        .build()
                }),
        );
    }

    // 2. Canvas viewport area
    let canvas_bg = match s.design.backdrop {
        DesignBackdrop::Auto => t.well,
        DesignBackdrop::Light => color_u32(0xF4F5F7),
        DesignBackdrop::Dark => color_u32(0x111318),
    };
    let canvas_fg = match s.design.backdrop {
        DesignBackdrop::Auto => t.muted,
        DesignBackdrop::Light => color_u32(0x475569),
        DesignBackdrop::Dark => color_u32(0x94A3B8),
    };

    if let Some(art) = selected_art {
        let ver = active_version.unwrap_or_else(|| art.latest_version());
        let vp = s.design.viewport;
        let expected_key = format!("design:{conv_id}:{}:{ver}:{}", art.id, vp.as_api_str());
        let img_opt = s
            .decoded_images
            .get(&expected_key)
            .or_else(|| {
                s.design
                    .preview_key
                    .as_deref()
                    .and_then(|pk| s.decoded_images.get(pk))
            });

        let bezel_chrome = row()
            .w_full()
            .min_w(0.0)
            .px(10.0)
            .py(6.0)
            .gap(8.0)
            .items_center()
            .fill(t.card)
            .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
            .child(
                row()
                    .gap(4.0)
                    .items_center()
                    .child(el().size(7.0, 7.0).radius(t.r_pill).fill(t.err.alpha(0.65)))
                    .child(el().size(7.0, 7.0).radius(t.r_pill).fill(t.warn.alpha(0.65)))
                    .child(el().size(7.0, 7.0).radius(t.r_pill).fill(t.ok.alpha(0.65))),
            )
            .child(
                text(format!(
                    "{} · v{ver} · {} ({})",
                    if art.title.is_empty() {
                        &art.id
                    } else {
                        &art.title
                    },
                    vp.label(),
                    vp.dimensions_label()
                ))
                .font(TextStyle::new(10.5, 520.0).mono().lh(13.0))
                .color(t.muted)
                .truncate()
                .grow(1.0)
                .fluid(),
            );

        let frame_h = match vp {
            DesignViewport::Desktop => 420.0,
            DesignViewport::Tablet => 460.0,
            DesignViewport::Mobile => 480.0,
        };

        let viewport_content = if let Some(img) = img_opt {
            col()
                .key(format!("design-preview-img-{expected_key}"))
                .w_full()
                .min_w(0.0)
                .child(
                    el().w_full()
                        .h(frame_h)
                        .padding(10.0)
                        .fill(canvas_bg)
                        .child(
                            el().w_full()
                                .h_full()
                                .radius(t.r_row)
                                .border(1.0, t.hair_strong)
                                .pixels_fit(img.pixels(), SurfaceFit::Fit),
                        ),
                )
                .child(
                    col()
                        .key("design-preview-caption")
                        .w_full()
                        .min_w(0.0)
                        .px(10.0)
                        .py(6.0)
                        .fill(t.card)
                        .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
                        .child(
                            text("Static picture. Open in Browser to scroll, click and run it.")
                                .font(k.ty.small)
                                .color(t.muted)
                                .w_full()
                                .flow(),
                        ),
                )
        } else if s.design.preview_loading {
            col()
                .key("design-preview-loading")
                .w_full()
                .min_w(0.0)
                .h(340.0)
                .padding(20.0)
                .center()
                .gap(8.0)
                .fill(canvas_bg)
                .child(icons::svg(&icons::SPARKLE, 24.0, t.brand))
                .child(
                    text("Rendering Chromium preview…")
                        .font(k.ty.ui_medium)
                        .color(t.text)
                        .w_full()
                        .align(Align::Center)
                        .flow(),
                )
                .child(
                    text(format!(
                        "Capturing {} ({}) screenshot on Pi Pocket server",
                        vp.label(),
                        vp.dimensions_label()
                    ))
                    .font(k.ty.small)
                    .color(canvas_fg)
                    .w_full()
                    .align(Align::Center)
                    .flow(),
                )
        } else if let Some(err) = s.design.preview_error.as_deref() {
            let aid_retry = art.id.clone();
            let vp_retry = vp.as_api_str().to_string();
            col()
                .key("design-preview-error")
                .w_full()
                .min_w(0.0)
                .h(300.0)
                .padding(20.0)
                .center()
                .gap(8.0)
                .fill(canvas_bg)
                .child(icons::svg(&icons::ALERT, 22.0, t.warn))
                .child(
                    text("Preview unavailable")
                        .font(k.ty.ui_medium)
                        .color(t.text)
                        .w_full()
                        .align(Align::Center)
                        .flow(),
                )
                .child(
                    text(err)
                        .font(k.ty.small)
                        .color(canvas_fg)
                        .w_full()
                        .align(Align::Center)
                        .flow(),
                )
                .child(small_action_btn(
                    "design-preview-retry",
                    &icons::RELOAD,
                    "Retry preview",
                    true,
                    k,
                    t,
                    move |st: &mut DesktopState| {
                        st.design.preview_loading = true;
                        st.design.preview_error = None;
                        st.send_command(BackendCommand::RenderDesignPreview {
                            conv_id,
                            artifact_id: aid_retry.clone(),
                            version: Some(ver),
                            viewport: vp_retry.clone(),
                        });
                    },
                ))
        } else {
            let aid_go = art.id.clone();
            let vp_go = vp.as_api_str().to_string();
            col()
                .key("design-preview-idle")
                .w_full()
                .min_w(0.0)
                .h(300.0)
                .padding(20.0)
                .center()
                .gap(8.0)
                .fill(canvas_bg)
                .child(icons::svg(&icons::EYE, 22.0, t.muted))
                .child(
                    text("Ready to capture preview")
                        .font(k.ty.ui_medium)
                        .color(t.text)
                        .w_full()
                        .align(Align::Center)
                        .flow(),
                )
                .child(small_action_btn(
                    "design-preview-capture",
                    &icons::EYE,
                    "Render Preview",
                    true,
                    k,
                    t,
                    move |st: &mut DesktopState| {
                        st.design.preview_loading = true;
                        st.design.preview_error = None;
                        st.send_command(BackendCommand::RenderDesignPreview {
                            conv_id,
                            artifact_id: aid_go.clone(),
                            version: Some(ver),
                            viewport: vp_go.clone(),
                        });
                    },
                ))
        };

        inner = inner.child(
            col()
                .key("design-device-bezel")
                .w_full()
                .min_w(0.0)
                .radius(t.r_card)
                .border(1.0, t.hair_strong)
                .clip_rounded(t.r_card)
                .child(bezel_chrome)
                .child(viewport_content),
        );

        // 3. Variation Group strip (when artifacts share a group)
        if let Some(group) = art.group.as_deref().filter(|g| !g.trim().is_empty()) {
            let siblings: Vec<&DesignArtifactSummary> = artifacts
                .iter()
                .filter(|a| a.group.as_deref() == Some(group))
                .collect();
            if siblings.len() > 1 {
                let mut strip = row()
                    .key("design-variation-cards")
                    .w_full()
                    .min_w(0.0)
                    .gap(8.0)
                    .flex_wrap();
                for sib in &siblings {
                    let is_current = sib.id == art.id;
                    let sib_id = sib.id.clone();
                    let sib_title = if sib.title.is_empty() {
                        sib.id.clone()
                    } else {
                        sib.title.clone()
                    };
                    let other_ids: Vec<String> = siblings
                        .iter()
                        .filter(|o| o.id != sib.id)
                        .map(|o| o.id.clone())
                        .collect();
                    let grp_owned = group.to_string();
                    let sib_id_choose = sib_id.clone();
                    let sib_title_choose = sib_title.clone();

                    strip = strip.child(
                        col()
                            .key(format!("design-var-{}", sib.id))
                            .flex_basis(175.0)
                            .grow(1.0)
                            .fluid()
                            .padding(10.0)
                            .gap(6.0)
                            .radius(t.r_card)
                            .fill(if is_current { t.brand_soft } else { t.card })
                            .border(
                                1.0,
                                if is_current {
                                    t.brand.alpha(0.55)
                                } else {
                                    t.hair
                                },
                            )
                            .child(
                                row()
                                    .w_full()
                                    .min_w(0.0)
                                    .gap(6.0)
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        text(&sib_title)
                                            .font(k.ty.small_medium)
                                            .color(t.text)
                                            .truncate()
                                            .fluid(),
                                    )
                                    .child(
                                        text(format!("v{}", sib.latest_version()))
                                            .font(k.ty.mono)
                                            .color(t.faint),
                                    ),
                            )
                            .child(
                                row()
                                    .w_full()
                                    .min_w(0.0)
                                    .gap(6.0)
                                    .flex_wrap()
                                    .child(small_action_btn(
                                        format!("design-var-sel-{}", sib.id),
                                        &icons::EYE,
                                        "Select",
                                        false,
                                        k,
                                        t,
                                        move |st: &mut DesktopState| {
                                            st.select_design_artifact(sib_id.clone(), None);
                                        },
                                    ))
                                    .child(small_action_btn(
                                        format!("design-var-use-{}", sib.id),
                                        &icons::CHECK,
                                        "Use this one",
                                        is_current,
                                        k,
                                        t,
                                        move |st: &mut DesktopState| {
                                            let refs: Vec<&str> =
                                                other_ids.iter().map(String::as_str).collect();
                                            let msg = format_variation_for_pi(
                                                &sib_title_choose,
                                                &sib_id_choose,
                                                &grp_owned,
                                                &refs,
                                            );
                                            st.insert_into_composer(msg);
                                            st.app.push_notice(
                                                "info",
                                                "Inserted variation choice into composer",
                                            );
                                        },
                                    )),
                            ),
                    );
                }

                inner = inner.child(
                    col()
                        .key("design-variations-section")
                        .w_full()
                        .min_w(0.0)
                        .gap(6.0)
                        .child(
                            text(format!(
                                "Variation group · {group} ({} options)",
                                siblings.len()
                            ))
                            .font(k.ty.small_medium)
                            .color(t.muted)
                            .w_full()
                            .flow(),
                        )
                        .child(strip),
                );
            }
        }
    } else {
        // Empty state with 1-click starter prompts
        let starter_card = col()
            .key("design-canvas-empty")
            .w_full()
            .min_w(0.0)
            .padding(24.0)
            .gap(12.0)
            .center()
            .radius(t.r_card)
            .fill(t.well)
            .border(1.0, t.hair)
            .child(icons::svg(&icons::SPARKLE, 28.0, t.brand))
            .child(
                text("No HTML designs in this session yet")
                    .font(TextStyle::new(14.0, 620.0).lh(18.0))
                    .color(t.text)
                    .w_full()
                    .align(Align::Center)
                    .flow(),
            )
            .child(
                text("Ask Pi to design a page, prototype, or slide deck — or pick an HTML artifact above.")
                    .font(k.ty.small)
                    .color(t.muted)
                    .w_full()
                    .align(Align::Center)
                    .flow(),
            )
            .child(
                row()
                    .w_full()
                    .min_w(0.0)
                    .gap(8.0)
                    .flex_wrap()
                    .center()
                    .child(small_action_btn(
                        "design-starter-page",
                        &icons::SPARKLE,
                        "Design a landing page",
                        true,
                        k,
                        t,
                        |st: &mut DesktopState| {
                            st.insert_into_composer(
                                "Design a crisp interactive HTML landing page artifact for this project with light and dark styling, clear hierarchy, and responsive layout.".into(),
                            );
                            st.app.push_notice("info", "Added design prompt to composer");
                        },
                    ))
                    .child(small_action_btn(
                        "design-starter-deck",
                        &icons::LAYERS,
                        "Design a slide deck",
                        false,
                        k,
                        t,
                        |st: &mut DesktopState| {
                            st.insert_into_composer(
                                "Create a 5-slide HTML presentation deck artifact summarizing our architecture and roadmap, with clean typography and visual diagrams.".into(),
                            );
                            st.app.push_notice("info", "Added slide deck prompt to composer");
                        },
                    ))
                    .child(small_action_btn(
                        "design-starter-system",
                        &icons::PALETTE,
                        "Build Design System",
                        false,
                        k,
                        t,
                        |st: &mut DesktopState| {
                            st.design.tab = DesignTab::System;
                        },
                    )),
            );

        inner = inner.child(starter_card);
    }

    col()
        .key("design-canvas-scroll")
        .w_full()
        .min_w(0.0)
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(inner)
        .pocket_scroll_bar(k)
}
