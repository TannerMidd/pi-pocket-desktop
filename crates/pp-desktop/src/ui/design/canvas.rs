use pp_protocol::types::{ConversationId, DesignArtifactSummary};
use pp_state::format_bytes;
use rune::{Align, Cursor, El, ScrollSpec, SurfaceFit, TextStyle, Tx, col, el, row, text};
use rune_kit::{Kit, TextInput, headless};

use crate::app_state::{
    DesignBackdrop, DesignCanvasDock, DesignSlot, DesignTab, DesignViewport, DesignZoom,
    DesktopState, design_preview_cache_key,
};
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketScrollBar, PocketTokens, color_u32};
use crate::ui::icons;
use crate::ui::motion::loaded;
use crate::ui::sheets_settings::widgets::{
    kit_focus_ring, sheet_button, sheet_button_tx, sheet_toggle,
};
use crate::worker::BackendCommand;

use super::docks;
use super::format_variation_for_pi;
use super::widgets::{seg_btn, small_action_btn};

// Session grants permit editing, not publishing artifact links.
fn can_share(s: &DesktopState) -> bool {
    let role = s.app.user.role.trim();
    !role.is_empty() && !role.eq_ignore_ascii_case("viewer") && s.app.user.sessions.is_none()
}

/// Single preview and both comparison panes use the same zoom control. Each pane owns its scroll.
pub(super) fn preview_image(
    frame: El,
    img: &rune::Image,
    zoom: DesignZoom,
    scroll_key: &str,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let picture = el()
        .radius(t.r_row)
        .border(1.0, t.hair_strong)
        .pixels_fit(img.pixels(), SurfaceFit::Fit);
    match zoom {
        DesignZoom::Fit => frame.child(picture.w_full().h_full()),
        DesignZoom::Scale(scale) => {
            let [iw, ih] = img.size().unwrap_or([800, 600]);
            let width = (iw as f32 * scale).clamp(160.0, 4096.0);
            let height = (ih as f32 * scale).clamp(120.0, 4096.0);
            frame
                .key(scroll_key.to_owned())
                .scroll_xy()
                .child(
                    picture
                        .key(format!("{scroll_key}-image"))
                        .size(width, height),
                )
                .pocket_scroll_bar(k)
        }
    }
}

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

    // 1. Canvas toolbar: Viewport switcher + Swap + Zoom, Backdrop toggle, Docks, Export
    let is_deck = selected_art.is_some_and(DesignArtifactSummary::is_deck);
    let mut vp_list = vec![
        DesignViewport::Desktop,
        DesignViewport::Tablet,
        DesignViewport::Mobile,
    ];
    if is_deck || s.design.viewport == DesignViewport::Slide {
        vp_list.push(DesignViewport::Slide);
    }
    vp_list.push(DesignViewport::Custom);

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
    for vp in vp_list {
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
                        st.design.viewport_swapped = false;
                    }
                },
            )
            .help(format!("{} ({})", vp.label(), vp.dimensions_label())),
        );
    }

    let swap_btn = sheet_button(
        el().key("design-vp-swap")
            .min_w(24.0)
            .h(24.0)
            .px(7.0)
            .center()
            .radius(t.r_control)
            .fill(if s.design.viewport_swapped {
                t.brand_soft
            } else {
                t.card
            })
            .border(
                1.0,
                if s.design.viewport_swapped {
                    t.brand.alpha(0.45)
                } else {
                    t.hair_strong
                },
            )
            .hover_fill(t.card_raised)
            .help("Swap width and height")
            .child(
                text("⇄")
                    .font(k.ty.small_medium)
                    .color(if s.design.viewport_swapped {
                        t.brand
                    } else {
                        t.text
                    }),
            ),
        "Swap width and height",
        false,
        k,
        |st: &mut DesktopState| {
            st.swap_design_viewport();
        },
    );

    let zoom_label = s.design.zoom.label();
    let zoom_group = row()
        .key("design-zoom-group")
        .role("group")
        .label("Zoom")
        .min_w(0.0)
        .gap(2.0)
        .padding(2.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.well)
        .border(1.0, t.hair)
        .child(sheet_button(
            el().key("design-zoom-out")
                .size(24.0, 24.0)
                .center()
                .radius(t.r_control)
                .fill(t.card)
                .hover_fill(t.card_raised)
                .help("Zoom out")
                .child(text("−").font(k.ty.small_medium).color(t.text)),
            "Zoom out",
            false,
            k,
            |st: &mut DesktopState| {
                st.design.zoom = st.design.zoom.step_out();
            },
        ))
        .child(sheet_button(
            el().key("design-zoom-fit")
                .min_w(38.0)
                .h(24.0)
                .px(6.0)
                .center()
                .radius(t.r_control)
                .fill(t.card)
                .hover_fill(t.card_raised)
                .help("Toggle fit and 100% zoom")
                .child(
                    text(&zoom_label)
                        .font(TextStyle::new(10.5, 600.0).mono().lh(13.0))
                        .color(t.text),
                ),
            format!("{zoom_label}, toggle fit and 100% zoom"),
            false,
            k,
            |st: &mut DesktopState| {
                st.design.zoom = st.design.zoom.toggle_fit_100();
            },
        ))
        .child(sheet_button(
            el().key("design-zoom-in")
                .size(24.0, 24.0)
                .center()
                .radius(t.r_control)
                .fill(t.card)
                .hover_fill(t.card_raised)
                .help("Zoom in")
                .child(text("+").font(k.ty.small_medium).color(t.text)),
            "Zoom in",
            false,
            k,
            |st: &mut DesktopState| {
                st.design.zoom = st.design.zoom.step_in();
            },
        ));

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
        .child(swap_btn)
        .child(zoom_group)
        .child(bd_group);

    if let Some(art) = selected_art {
        let aid = art.id.clone();
        let ver = active_version.unwrap_or_else(|| art.latest_version());
        let vp_str = s.design.effective_viewport_api_str();
        let slide = art.is_deck().then_some(s.design.deck_slide.max(1));
        let tweaks = s.design.active_tweaks_value(conv_id, &art.id);
        // Compare toggle when multiple versions exist (P-221)
        if art.versions.len() > 1 {
            let cmp_on = s.design.compare.active;
            let latest = art.latest_version();
            let before = art
                .versions
                .iter()
                .map(|v| v.version)
                .filter(|&v| v != latest)
                .max()
                .unwrap_or(1);
            let cmp_body = row()
                .key("design-compare-toggle")
                .min_w(24.0)
                .h(26.0)
                .px(8.5)
                .gap(5.0)
                .items_center()
                .fluid()
                .radius(t.r_control)
                .fill(if cmp_on { t.brand_soft } else { t.card })
                .border(
                    1.0,
                    if cmp_on {
                        t.brand.alpha(0.5)
                    } else {
                        t.hair_strong
                    },
                )
                .hover_fill(if cmp_on { t.brand_soft } else { t.card_raised })
                .child(
                    icons::svg(&icons::SPLIT, 12.5, if cmp_on { t.brand } else { t.muted })
                        .a11y_hidden(),
                )
                .child(text("Compare").font(k.ty.small_medium).color(if cmp_on {
                    t.brand
                } else {
                    t.text
                }));
            toolbar = toolbar.child(sheet_toggle(
                cmp_body,
                "Compare versions",
                None,
                cmp_on,
                k,
                move |st: &mut DesktopState| {
                    if st.design.compare.active {
                        st.close_design_compare();
                    } else {
                        st.open_design_compare(before, latest);
                    }
                },
            ));
        }

        // Tweaks & Text edits dock toggles (P-225, P-224)
        let tweaks_on = s.design.canvas_dock == DesignCanvasDock::Tweaks;
        let edits_on = s.design.canvas_dock == DesignCanvasDock::Edits;
        let edits_count = s
            .design
            .text_edits_by_key
            .get(&(conv_id, art.id.clone(), ver))
            .map_or(0, Vec::len);
        let edits_label = if edits_count > 0 {
            format!("Text edits ({edits_count})")
        } else {
            "Text edits".to_string()
        };
        toolbar = toolbar
            .child(seg_btn(
                "design-dock-tweaks",
                "Tweaks",
                tweaks_on,
                k,
                t,
                |st: &mut DesktopState| {
                    st.design.canvas_dock = if st.design.canvas_dock == DesignCanvasDock::Tweaks {
                        DesignCanvasDock::None
                    } else {
                        DesignCanvasDock::Tweaks
                    };
                },
            ))
            .child(seg_btn(
                "design-dock-edits",
                &edits_label,
                edits_on,
                k,
                t,
                |st: &mut DesktopState| {
                    st.design.canvas_dock = if st.design.canvas_dock == DesignCanvasDock::Edits {
                        DesignCanvasDock::None
                    } else {
                        DesignCanvasDock::Edits
                    };
                },
            ));

        // Export quick actions
        let mut export_row = row()
            .key("design-export-bar")
            .w_full()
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
        if s.design_system_can_edit() {
            export_row = export_row.child(
                text("Export to session (replaces existing files):")
                    .font(k.ty.small)
                    .color(t.muted)
                    .flow(),
            );
            for &(fmt, label) in formats {
                let aid_exp = aid.clone();
                let vp_exp = vp_str.clone();
                let fmt_owned = fmt.to_string();
                let tw_exp = tweaks.clone();
                export_row = export_row.child(small_action_btn(
                    format!("design-exp-{fmt}"),
                    &icons::EXTERNAL,
                    label,
                    false,
                    k,
                    t,
                    move |st: &mut DesktopState| {
                        if !st.design_system_can_edit() || st.app.active_session != Some(conv_id) {
                            return;
                        }
                        st.send_command(BackendCommand::ExportDesign {
                            conv_id,
                            artifact_id: aid_exp.clone(),
                            version: Some(ver),
                            format: fmt_owned.clone(),
                            viewport: Some(vp_exp.clone()),
                            tweaks: tw_exp.clone(),
                            slide: slide.filter(|_| fmt == "png"),
                        });
                    },
                ));
            }
            if can_share(s) {
                let title = art.title.clone();
                let latest = art.latest_version();
                export_row = export_row.child(small_action_btn(
                    "design-share",
                    &icons::EXTERNAL,
                    "Share a link…",
                    false,
                    k,
                    t,
                    move |st| {
                        if !can_share(st) || !st.design_selection_matches(conv_id, &aid, ver) {
                            return;
                        }
                        crate::ui::overlays_parity::open_artifact_in_viewer(
                            st,
                            conv_id,
                            aid.clone(),
                            title.clone(),
                            "html".into(),
                            ver,
                            latest,
                        );
                        if let Some(viewer) = st.artifact_viewer.as_mut() {
                            viewer.share_open = true;
                            viewer.share_follow_newest = false;
                            st.send_command(BackendCommand::LoadShares { conv_id });
                        }
                    },
                ));
            }
            toolbar = toolbar.child(export_row);
        }
    }

    inner = inner.child(toolbar);

    // Custom W×H inputs row when Custom viewport is active (P-220)
    if s.design.viewport == DesignViewport::Custom {
        let w_input = TextInput::new(&s.design.custom_width_edit)
            .label("Custom viewport width")
            .placeholder("Width (320–2560)")
            .width(Some(84.0))
            .on_edit(|st: &mut DesktopState| &mut st.design.custom_width_edit)
            .on_submit(|st: &mut DesktopState, _tx: &mut Tx| {
                st.apply_custom_design_viewport();
            })
            .build(k);
        let h_input = TextInput::new(&s.design.custom_height_edit)
            .label("Custom viewport height")
            .placeholder("Height (240–2560)")
            .width(Some(84.0))
            .on_edit(|st: &mut DesktopState| &mut st.design.custom_height_edit)
            .on_submit(|st: &mut DesktopState, _tx: &mut Tx| {
                st.apply_custom_design_viewport();
            })
            .build(k);
        inner = inner.child(
            row()
                .key("design-vp-custom-bar")
                .w_full()
                .min_w(0.0)
                .px(8.0)
                .py(6.0)
                .gap(6.0)
                .flex_wrap()
                .items_center()
                .radius(t.r_row)
                .fill(t.card)
                .border(1.0, t.hair)
                .child(text("W").font(k.ty.small_medium).color(t.muted))
                .child(w_input)
                .child(text("× H").font(k.ty.small_medium).color(t.muted))
                .child(h_input)
                .child(text("px").font(k.ty.small).color(t.muted))
                .child(small_action_btn(
                    "design-vp-custom-apply",
                    &icons::CHECK,
                    "Apply size",
                    false,
                    k,
                    t,
                    |st: &mut DesktopState| {
                        st.apply_custom_design_viewport();
                    },
                )),
        );
    }

    // Last export notice banner
    if let Some((cid, id, version, exp)) = s.design.last_export.as_ref()
        && *cid == conv_id
        && selected_art.is_some_and(|a| a.id == *id)
        && *version == active_version
    {
        let relative = exp.relative.clone();
        let name = exp.name.clone();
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
                .child(sheet_button_tx(
                    el().key("design-save-locally")
                        .min_h(26.0)
                        .px(8.0)
                        .center()
                        .radius(t.r_control)
                        .fill(t.card)
                        .border(1.0, t.hair_strong)
                        .hover_fill(t.card_raised)
                        .child(text("Save locally").font(k.ty.small_medium).color(t.text)),
                    "Save locally",
                    relative.trim().is_empty(),
                    k,
                    move |st: &mut DesktopState, tx: &mut Tx| {
                        crate::ui::inspector::save_session_file(
                            st,
                            tx,
                            conv_id,
                            relative.clone(),
                            &name,
                        );
                    },
                ))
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
        let vp_api = s.design.effective_viewport_api_str();
        let dims_label = s.design.effective_dimensions_label();
        let slide = art.is_deck().then_some(s.design.deck_slide.max(1));
        let tweaks = s.design.active_tweaks_value(conv_id, &art.id);
        let expected_key =
            design_preview_cache_key(conv_id, &art.id, ver, &vp_api, slide, tweaks.as_ref());

        if s.design.compare.active && art.versions.len() > 1 {
            inner = inner.child(docks::render_compare_view(
                s, conv_id, art, canvas_bg, canvas_fg, k, t,
            ));
        } else {
            let spec = s.design_artifact_spec(conv_id, art, ver, DesignSlot::Canvas);
            let frame = s.design.render.frame(&spec);
            let live = super::live::stage(s, &spec, k, t);
            let img_opt = s.decoded_images.get(&expected_key);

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
                        .child(
                            el().size(7.0, 7.0)
                                .radius(t.r_round)
                                .fill(t.err.alpha(0.65)),
                        )
                        .child(
                            el().size(7.0, 7.0)
                                .radius(t.r_round)
                                .fill(t.warn.alpha(0.65)),
                        )
                        .child(el().size(7.0, 7.0).radius(t.r_round).fill(t.ok.alpha(0.65))),
                )
                .child(
                    text(format!(
                        "{} · v{ver} · {} ({}) · {}",
                        if art.title.is_empty() {
                            &art.id
                        } else {
                            &art.title
                        },
                        vp.label(),
                        dims_label,
                        s.design.zoom.label(),
                    ))
                    .font(TextStyle::new(10.5, 520.0).mono().lh(13.0))
                    .color(t.muted)
                    .truncate()
                    .grow(1.0)
                    .fluid(),
                );

            let frame_h = match vp {
                DesignViewport::Desktop | DesignViewport::Slide => 420.0,
                DesignViewport::Tablet | DesignViewport::Custom => 460.0,
                DesignViewport::Mobile => 480.0,
            };

            let placeholder = |key: &'static str| {
                col()
                    .key(key)
                    .w_full()
                    .min_w(0.0)
                    .h(frame_h)
                    .padding(20.0)
                    .center()
                    .gap(8.0)
                    .fill(canvas_bg)
            };
            let viewport_content = if let Some(stage) = live {
                col()
                    .w_full()
                    .min_w(0.0)
                    .h(frame_h)
                    .fill(canvas_bg)
                    .child(stage)
            } else if let Some(frame) = frame {
                col()
                    .w_full()
                    .min_w(0.0)
                    .h(frame_h)
                    .fill(canvas_bg)
                    .child(super::preview::picture(s, &spec, frame, k, t))
            } else if s.design_render_available()
                && (img_opt.is_none() || s.design.render.error(&spec).is_none())
            {
                col()
                    .w_full()
                    .min_w(0.0)
                    .h(frame_h)
                    .fill(t.well)
                    .child(super::preview::waiting(s, spec.clone(), k, t))
            } else if let Some(img) = img_opt {
                let preview_box = preview_image(
                    el().w_full().h(frame_h).padding(10.0).fill(canvas_bg),
                    img,
                    s.design.zoom,
                    "design-preview-zoom-scroll",
                    k,
                    t,
                );
                loaded(
                    col()
                        .key(format!("design-preview-img-{expected_key}"))
                        .w_full()
                        .min_w(0.0)
                        .child(preview_box),
                )
            } else {
                placeholder("design-preview-idle")
                    .child(icons::svg(&icons::EYE, 22.0, canvas_fg))
                    .child(
                        text("Live preview unavailable")
                            .font(k.ty.ui_medium)
                            .color(t.ink_on(canvas_bg))
                            .w_full()
                            .align(Align::Center)
                            .flow(),
                    )
                    .child(
                        text("Open in Browser to view this version without exporting a file.")
                            .font(k.ty.small)
                            .color(canvas_fg)
                            .w_full()
                            .align(Align::Center)
                            .flow(),
                    )
            };

            if art.is_deck() {
                inner = inner.child(docks::render_deck_bar(s, conv_id, art, ver, k, t));
            }
            if s.design.render.live.is_some() {
                inner = inner.child(super::live::controls(s, &spec, k, t));
            } else if let Some(frame) = frame {
                inner = inner.child(super::preview::toolbar(s, frame, k, t));
            }

            inner = inner.child(
                col()
                    .key("design-device-bezel")
                    .w_full()
                    .min_w(0.0)
                    .radius(t.r_card)
                    .border(1.0, t.hair_strong)
                    .clip_rounded(t.r_card)
                    .child(bezel_chrome)
                    .child(viewport_content)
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
                                text(if s.design.render.live.is_some() {
                                    "Live preview. Stop discards text overrides. The page can save your personal state."
                                } else if let Some(frame) = frame {
                                    if s.design.render.picking(frame.serial) {
                                        "Finding element…"
                                    } else {
                                        if s.design_system_can_edit() { "Select an element or choose Run to interact with the page." } else { "Select an element in the preview. Open in Browser to run the page." }
                                    }
                                } else if s.design_render_available() && img_opt.is_none() {
                                    "Preview does not write to the session. Open in Browser to run the page."
                                } else if img_opt.is_some() {
                                    "Static picture. Open in Browser to scroll, click and run it."
                                } else {
                                    "This canvas only shows previously exported PNGs."
                                })
                                .font(k.ty.small)
                                .color(t.muted)
                                .w_full()
                                .flow(),
                            ),
                    ),
            );
        }

        // Auxiliary Canvas docks: Tweaks (P-225) or Text edits (P-224)
        match s.design.canvas_dock {
            DesignCanvasDock::Tweaks => {
                inner = inner.child(docks::render_tweaks_dock(s, conv_id, art, ver, k, t));
            }
            DesignCanvasDock::Edits => {
                inner = inner.child(docks::render_text_edits_dock(s, conv_id, art, ver, k, t));
            }
            DesignCanvasDock::None => {}
        }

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
                    let preview_id = sib_id.clone();
                    let previewing = s.design.render.variation.as_ref() == Some(&sib.id);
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
                                    .child(seg_btn(
                                        format!("design-var-preview-{}", sib.id),
                                        "Preview",
                                        previewing,
                                        k,
                                        t,
                                        move |st| {
                                            st.design.render.variation =
                                                (!previewing).then(|| preview_id.clone());
                                        },
                                    ))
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
                            )
                            .children(previewing.then(|| {
                                super::preview::panel(
                                    s,
                                    s.design_artifact_spec(
                                        conv_id,
                                        sib,
                                        sib.latest_version(),
                                        DesignSlot::Variation,
                                    ),
                                    160.0,
                                    k,
                                    t,
                                )
                            })),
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

        inner = inner.child(loaded(starter_card));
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
