use pp_protocol::types::{ConversationId, ShareView};
use rune::{Cursor, El, Icon, ScrollSpec, SurfaceFit, Tx, col, el, row, text};
use rune_kit::{Kit, headless};

use crate::app_state::{
    ArtifactConfirmation, ArtifactMutation, ArtifactViewerState, DesktopState, Overlay,
};
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketScrollBar, PocketTokens};
use crate::ui::icons;
use crate::ui::markdown::reply_md;
use crate::ui::sheets_settings::widgets::{kit_focus_ring, sheet_button, sheet_toggle};
use crate::worker::BackendCommand;

/// Lucide download icon (arrow into tray), local to the artifact viewer.
static DOWNLOAD_ICON: Icon = Icon {
    name: "download",
    view: 24.0,
    body: r#"<path d="M21 15v4a2 2 0 01-2 2H5a2 2 0 01-2-2v-4M7 10l5 5 5-5M12 15V3" fill="none" stroke="currentColor" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

use crate::ui::overlays::{
    badge_pill, push_modal,
};

use super::widgets::{empty_state_box, parity_modal_header, parity_modal_header_with_actions, icon_primary_button, icon_secondary_button, icon_danger_button};
use super::close_parity_overlay;

// ===========================================================================
// 5. Overlay::ArtifactViewer
// ===========================================================================

fn can_steer(s: &DesktopState) -> bool {
    let role = s.app.user.role.trim();
    !role.is_empty() && !role.eq_ignore_ascii_case("viewer")
}

fn can_share(s: &DesktopState) -> bool {
    can_steer(s) && s.app.user.sessions.is_none()
}

pub(crate) fn can_delete_artifact(s: &DesktopState, conv_id: ConversationId) -> bool {
    // Session grants cover the root and its subagents (`PocketApp.canSee`).
    let visible = s.app.user.sessions.as_ref().is_none_or(|ids| {
        let mut root = conv_id;
        for _ in 0..s.app.rooms.len() {
            let Some(parent) = s
                .app
                .rooms
                .get(&root)
                .and_then(|r| r.header.parent.as_ref())
            else {
                break;
            };
            root = parent.id;
        }
        ids.contains(&root)
    });
    visible
        && can_steer(s)
        && crate::ui::server_compat::server_feature_available(
            s,
            crate::ui::server_compat::ServerFeature::ArtifactDelete,
        )
}

fn finish_confirmation(st: &mut DesktopState, target: &ArtifactConfirmation, confirm: bool) {
    if !matches!(&st.overlay, Some(Overlay::ArtifactConfirm(current)) if current == target) {
        return;
    }
    close_parity_overlay(st);
    let conv_id = target.conv_id;
    match &target.mutation {
        ArtifactMutation::Delete { from_list, .. } => {
            if *from_list {
                st.app.active_modal = Some(pp_state::ActiveModal::Artifacts);
            } else if !confirm {
                st.open_overlay(Overlay::ArtifactViewer);
            }
            if confirm && can_delete_artifact(st, conv_id) {
                st.dispatch(pp_state::AppAction::DeleteArtifact {
                    id: conv_id,
                    artifact_id: target.artifact_id.clone(),
                });
            }
        }
        ArtifactMutation::Revoke { token, .. } => {
            st.open_overlay(Overlay::ArtifactViewer);
            if confirm && can_share(st) {
                st.send_command(BackendCommand::RevokeShare {
                    conv_id,
                    token: token.clone(),
                });
            }
        }
    }
}

pub(super) fn push_artifact_confirmation(
    overlays: &mut Vec<El>,
    target: &ArtifactConfirmation,
    k: &Kit,
    t: &PocketTokens,
) {
    let (heading, label, warning) = match &target.mutation {
        ArtifactMutation::Delete { versions, .. } => (
            "Delete artifact?",
            "Delete",
            format!(
                "This permanently deletes every version ({versions}). Links and cards in replies stop working. Pi’s original messages keep their text. You cannot undo this."
            ),
        ),
        ArtifactMutation::Revoke { token, version } => {
            let scope = version.map_or_else(|| "newest version".into(), |v| format!("v{v}"));
            let suffix = token
                .chars()
                .skip(token.chars().count().saturating_sub(6))
                .collect::<String>();
            (
                "Revoke link?",
                "Revoke",
                format!(
                    "Anyone with the link ending in …{suffix} ({scope}) will no longer be able to open it. The artifact and other links stay available."
                ),
            )
        }
    };
    let identity = format!(
        "Session #{} · {}\n“{}”",
        target.conv_id, target.artifact_id, target.title
    );
    let body = super::sections()
        .child(text(identity).font(k.ty.ui_medium).color(t.text).flow())
        .child(text(warning).font(k.ty.ui).color(t.body).flow());
    let cancel = target.clone();
    let confirm = target.clone();
    let footer = super::action_footer(t)
        .child(
            icon_secondary_button(&icons::CLOSE, "Cancel", k, t, move |st| {
                finish_confirmation(st, &cancel, false);
            })
            .key("artifact-cancel"),
        )
        .child(icon_danger_button(
            "artifact-confirm",
            &icons::TRASH,
            label,
            k,
            t,
            move |st| {
                finish_confirmation(st, &confirm, true);
            },
        ));
    let card = col()
        .w_full()
        .min_h(0.0)
        .child(parity_modal_header(&icons::TRASH, t.err, heading, None, k))
        .child(super::scroll_body("artifact-warning", 200.0, body, k))
        .child(footer);
    push_modal(
        overlays,
        "artifact-confirmation",
        520.0,
        420.0,
        false,
        t,
        card,
        close_parity_overlay,
    );
}

pub(crate) fn normalize_artifact_kind(raw: &str) -> &'static str {
    let lower = raw.to_ascii_lowercase();
    if lower.contains("markdown") || lower == "md" {
        "MARKDOWN"
    } else if lower.contains("svg") {
        "SVG"
    } else if lower.contains("html") {
        "HTML"
    } else {
        "TEXT"
    }
}

fn percent_encode_artifact_segment(segment: &str) -> String {
    let mut out = String::with_capacity(segment.len());
    for byte in segment.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// Builds the browser address for a specific artifact version, matching the viewer bar and
/// Pi Pocket Web's `/a/:conversationId/:id/:version` route.
pub(crate) fn artifact_browser_url(
    server_url: &str,
    conv_id: ConversationId,
    artifact_id: &str,
    version: u32,
) -> String {
    let server_base = server_url.trim_end_matches('/');
    let encoded_id = percent_encode_artifact_segment(artifact_id);
    let ver = version.max(1);
    format!("{server_base}/a/{conv_id}/{encoded_id}/{ver}")
}

/// Opens the native Artifact Viewer overlay for the given conversation, artifact id, and version,
/// reusing cached content when present and requesting fresh content from the server.
pub(crate) fn open_artifact_in_viewer(
    st: &mut DesktopState,
    conv_id: ConversationId,
    artifact_id: String,
    title: String,
    artifact_type: String,
    version: u32,
    versions: u32,
) {
    let ver = version.max(1);
    let ver_str = ver.to_string();
    let cache_key = format!("{conv_id}:{artifact_id}:{ver_str}");
    let cached = st.artifact_contents.get(&cache_key).cloned();
    let display_title = if title.trim().is_empty() {
        artifact_id.clone()
    } else {
        title
    };
    st.artifact_viewer = Some(ArtifactViewerState {
        conv_id,
        artifact_id: artifact_id.clone(),
        title: display_title,
        artifact_type,
        version: ver,
        versions: versions.max(ver),
        content: cached.clone(),
        loading: cached.is_none(),
        share_open: false,
        share_hours: Some(24),
        share_follow_newest: true,
    });
    st.send_command(BackendCommand::LoadArtifactContent {
        conv_id,
        artifact_id,
        version: ver_str,
    });
    st.app.active_modal = None;
    st.open_overlay(Overlay::ArtifactViewer);
}

pub(super) fn push_artifact_viewer(overlays: &mut Vec<El>, s: &DesktopState, k: &Kit, t: &PocketTokens) {
    let Some(viewer) = s.artifact_viewer.as_ref() else {
        let card = col()
            .w_full()
            .child(parity_modal_header(
                &icons::ARTIFACT,
                t.brand,
                "Artifact Viewer",
                None,
                k,
            ))
            .child(empty_state_box(
                "No artifact selected",
                "Select an artifact from the Artifacts drawer or transcript card.",
                k,
                t,
            ));
        push_modal(
            overlays,
            "artifact-viewer",
            860.0,
            520.0,
            false,
            t,
            card,
            close_parity_overlay,
        );
        return;
    };

    let conv_id = viewer.conv_id;
    let art_id = viewer.artifact_id.clone();
    let kind_badge = normalize_artifact_kind(&viewer.artifact_type);
    let version = viewer.version.max(1);
    let versions = viewer.versions.max(version);
    let share_open = can_share(s) && viewer.share_open;

    let cached_key = format!("{conv_id}:{art_id}:{version}");
    let content = viewer
        .content
        .as_deref()
        .or_else(|| s.artifact_contents.get(&cached_key).map(String::as_str));

    let art_id_download = art_id.clone();
    let art_type_download = viewer.artifact_type.clone();
    let download_btn = headless::Button::new(kit_focus_ring(
        row()
            .key("artifact-download-btn")
            .min_h(38.0)
            .px(14.0)
            .py(6.0)
            .gap(6.0)
            .items_center()
            .radius(t.r_control)
            .fill(t.card)
            .border(1.0, t.hair_strong)
            .hover_fill(t.card_raised)
            .cursor(Cursor::Pointer)
            .hit()
            .help(format!("Download v{version}"))
            .child(icons::svg(&DOWNLOAD_ICON, 13.0, t.muted).a11y_hidden())
            .child(text("Download").font(k.ty.ui_medium).color(t.text)),
        k,
    ))
    .label("Download")
    .press_on_return(true)
    .on_press(move |st: &mut DesktopState, _tx: &mut Tx| {
        st.send_command(BackendCommand::DownloadArtifact {
            conv_id,
            artifact_id: art_id_download.clone(),
            artifact_type: art_type_download.clone(),
            version: Some(version),
            dest_dir: None,
        });
    })
    .build();

    let art_id_reload = art_id.clone();
    let reload_btn = icon_secondary_button(&icons::RELOAD, "Reload", k, t, move |st| {
        if let Some(v) = st.artifact_viewer.as_mut() {
            v.loading = true;
        }
        st.send_command(BackendCommand::LoadArtifactContent {
            conv_id,
            artifact_id: art_id_reload.clone(),
            version: version.to_string(),
        });
    })
    .key("artifact-reload-btn");

    let share_label = if share_open { "Preview" } else { "Share" };
    let share_btn = sheet_button(
        row()
            .key("artifact-share-tab")
            .motion(crate::ui::motion::control())
            .min_h(38.0)
            .px(14.0)
            .py(6.0)
            .gap(6.0)
            .items_center()
            .radius(t.r_control)
            .fill(if share_open { t.brand_soft } else { t.card })
            .border(
                1.0,
                if share_open {
                    t.brand.alpha(0.5)
                } else {
                    t.hair_strong
                },
            )
            .hover_fill(if share_open { t.brand_soft } else { k.c.hover })
            .child(
                icons::svg(
                    if share_open {
                        &icons::EYE
                    } else {
                        &icons::EXTERNAL
                    },
                    13.0,
                    if share_open { t.brand } else { t.muted },
                )
                .a11y_hidden(),
            )
            .child(text(share_label).font(k.ty.ui_medium).color(if share_open {
                t.brand
            } else {
                t.text
            })),
        share_label,
        false,
        k,
        move |st: &mut DesktopState| {
            let opening = if let Some(v) = st.artifact_viewer.as_mut() {
                v.share_open = !v.share_open;
                v.share_open
            } else {
                false
            };
            if opening && can_share(st) {
                st.send_command(BackendCommand::LoadShares { conv_id });
            }
        },
    );

    let is_html_artifact = kind_badge == "HTML";

    let mut header_actions = vec![
        badge_pill(kind_badge, t.brand, t.brand_soft, k, t).key("artifact-kind-badge"),
    ];
    if is_html_artifact
        && crate::ui::server_compat::server_feature_available(
            s,
            crate::ui::server_compat::ServerFeature::DesignStudio,
        )
    {
        let art_id_design = art_id.clone();
        header_actions.push(
            icon_primary_button(
                &icons::SPARKLE,
                "Open in Design",
                k,
                t,
                move |st: &mut DesktopState| {
                    close_parity_overlay(st);
                    st.open_artifact_in_design(conv_id, art_id_design.clone(), version);
                },
            )
            .key("artifact-open-design"),
        );
    }
    if crate::ui::server_compat::server_feature_available(
        s,
        crate::ui::server_compat::ServerFeature::ArtifactDownload,
    ) {
        header_actions.push(download_btn);
    }
    header_actions.push(reload_btn);
    if can_share(s) {
        header_actions.push(share_btn);
    }

    // Keep the kind badge beside the title and Close. Wrap the buttons below on narrow panels.
    const PANEL_WIDTH: f32 = 900.0;
    let width = rune::memo::window_width().map_or(PANEL_WIDTH, |w| (w - 48.0).min(PANEL_WIDTH));
    let toolbar = (width < 760.0 * k.text_scale().max(1.0)).then(|| {
        row()
            .key("artifact-viewer-actions")
            .w_full()
            .px(crate::ui::modal::INSET)
            .py(12.0)
            .gap(8.0)
            .flex_wrap()
            .items_center()
            .children(header_actions.split_off(1))
    });
    let header = parity_modal_header_with_actions(
        &icons::ARTIFACT,
        t.brand,
        &viewer.title,
        Some(&format!("v{version} of {versions} · session #{conv_id}")),
        header_actions,
        k,
    )
    .key("artifact-viewer-header");

    const PILL_HEIGHT: f32 = 36.0;
    const GAP: f32 = 8.0;
    const INSET: f32 = 12.0;
    let mut ver_row = row()
        .key("artifact-viewer-versions")
        .w_full()
        .px(28.0)
        .py(INSET)
        .gap(GAP)
        .flex_wrap()
        .items_center();

    if can_delete_artifact(s, conv_id) {
        let target = ArtifactConfirmation {
            conv_id,
            artifact_id: art_id.clone(),
            title: viewer.title.clone(),
            mutation: ArtifactMutation::Delete {
                versions,
                from_list: false,
            },
        };
        ver_row = ver_row.child(icon_danger_button(
            "artifact-delete",
            &icons::TRASH,
            "Delete",
            k,
            t,
            move |st| {
                st.open_overlay(Overlay::ArtifactConfirm(target.clone()));
            },
        ));
    }

    ver_row = ver_row.child(
        text("Versions")
            .key("art-ver-label")
            .font(k.ty.ui_medium)
            .color(t.muted),
    );
    for vnum in 1..=versions {
        let active = vnum == version;
        let art_cl = art_id.clone();
        let ver_label = format!("v{vnum}");
        ver_row = ver_row.child(sheet_toggle(
            row()
                .key(format!("art-ver-{vnum}"))
                .min_h(PILL_HEIGHT)
                .px(12.0)
                .py(5.0)
                .items_center()
                .radius(t.r_pill)
                .fill(if active { t.brand_soft } else { t.well })
                .border(1.0, if active { t.brand.alpha(0.5) } else { t.hair })
                .hover_fill(if active { t.brand_soft } else { k.c.hover })
                .child(text(ver_label.clone()).font(k.ty.mono).color(if active {
                    t.brand
                } else {
                    t.muted
                })),
            ver_label,
            None,
            active,
            k,
            move |st: &mut DesktopState| {
                let cache_k = format!("{conv_id}:{art_cl}:{vnum}");
                let cached = st.artifact_contents.get(&cache_k).cloned();
                if let Some(v) = st.artifact_viewer.as_mut() {
                    v.version = vnum;
                    v.content = cached.clone();
                    v.loading = cached.is_none();
                }
                st.send_command(BackendCommand::LoadArtifactContent {
                    conv_id,
                    artifact_id: art_cl.clone(),
                    version: vnum.to_string(),
                });
            },
        ));
    }

    let browser_url = artifact_browser_url(&s.app.server_url, conv_id, &art_id, version);

    let body = if share_open {
        render_artifact_share_panel(s, viewer, conv_id, &art_id, version, k, t)
    } else {
        let mut inner = super::sections().key("artifact-content-inner");
        if viewer.loading && content.is_none() {
            inner = inner.child(
                empty_state_box(
                    "Loading artifact…",
                    "Fetching content from Pi Pocket server.",
                    k,
                    t,
                )
                .key("art-loading"),
            );
        } else if let Some(raw) = content {
            match kind_badge {
                "MARKDOWN" => {
                    let md = reply_md(raw, s, None, k)
                        .key(format!("art-md-{conv_id}-{art_id}-{version}"))
                        .selectable(true)
                        .wrap_anywhere(true)
                        .build(k);
                    inner = inner.child(
                        col()
                            .key("art-md-body")
                            .w_full()
                            .min_w(0.0)
                            .child(md),
                    );
                }
                "SVG" => {
                    let svg_img = s
                        .decoded_images
                        .get(&cached_key)
                        .or_else(|| s.decoded_images.get(&format!("artifact:{cached_key}")));
                    if let Some(img) = svg_img {
                        inner = inner.child(
                            el().key("art-svg-img")
                                .w_full()
                                .h(440.0)
                                .radius(t.r_card)
                                .fill(t.well)
                                .border(1.0, t.hair)
                                .padding(16.0)
                                .child(
                                    el().w_full()
                                        .h_full()
                                        .pixels_fit(img.pixels(), SurfaceFit::Fit),
                                ),
                        );
                    } else {
                        let fenced = format!("```xml\n{raw}\n```");
                        let md = reply_md(&fenced, s, None, k)
                            .key(format!("art-svg-src-{conv_id}-{art_id}-{version}"))
                            .selectable(true)
                            .wrap_anywhere(true)
                            .build(k);
                        inner = inner
                            .child(artifact_open_bar(&browser_url, raw, "SVG Source", k, t))
                            .child(
                                col()
                                    .key("art-svg-body")
                                    .w_full()
                                    .min_w(0.0)
                                    .child(md),
                            );
                    }
                }
                "HTML" => {
                    let fenced = format!("```html\n{raw}\n```");
                    let md = reply_md(&fenced, s, None, k)
                        .key(format!("art-html-src-{conv_id}-{art_id}-{version}"))
                        .selectable(true)
                        .wrap_anywhere(true)
                        .build(k);
                    inner = inner
                        .child(artifact_open_bar(
                            &browser_url,
                            raw,
                            "HTML Artifact — open in browser for interactive rendering",
                            k,
                            t,
                        ))
                        .child(
                            col()
                                .key("art-html-body")
                                .w_full()
                                .min_w(0.0)
                                .child(md),
                        );
                }
                _ => {
                    inner = inner
                        .child(artifact_open_bar(&browser_url, raw, "Artifact Content", k, t))
                        .child(
                            col()
                                .key("art-text-body")
                                .w_full()
                                .min_w(0.0)
                                .padding(16.0)
                                .radius(t.r_card)
                                .fill(t.well)
                                .border(1.0, t.hair)
                                .child(text(raw).font(k.ty.mono).color(t.body).flow()),
                        );
                }
            }
        } else {
            inner = inner.child(
                empty_state_box(
                    "No content loaded",
                    "Click Reload above to fetch this artifact version.",
                    k,
                    t,
                )
                .key("art-empty"),
            );
        }

        super::scroll_body("artifact-content-scroll", 620.0, inner, k)
    };

    let card = col()
        .w_full()
        .min_h(0.0)
        .child(header)
        .children(toolbar)
        .child(
            col()
                .key("artifact-versions-scroll")
                .w_full()
                .max_h(2.0 * PILL_HEIGHT + GAP + 2.0 * INSET)
                .fill(t.card)
                .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
                .scroll(ScrollSpec::default())
                .scroll_margin(INSET)
                .child(ver_row)
                .pocket_scroll_bar(k),
        )
        .child(body);

    push_modal(
        overlays,
        "artifact-viewer",
        PANEL_WIDTH,
        820.0,
        false,
        t,
        card,
        close_parity_overlay,
    );
}

fn artifact_open_bar(
    browser_url: &str,
    raw_content: &str,
    caption: &str,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let url_open = browser_url.to_string();
    let raw_copy = raw_content.to_string();
    row()
        .key("art-open-bar")
        .w_full()
        .flex_wrap()
        .px(16.0)
        .py(12.0)
        .gap(12.0)
        .items_center()
        .radius(t.r_card)
        .fill(t.card)
        .border(1.0, t.hair)
        .child(
            col()
                .grow(1.0)
                .min_w(160.0)
                .child(text(caption).font(k.ty.ui).color(t.muted).flow()),
        )
        .child(
            headless::Button::new(kit_focus_ring(
                row()
                    .key("art-copy-src")
                    .min_h(38.0)
                    .px(14.0)
                    .py(6.0)
                    .gap(6.0)
                    .items_center()
                    .radius(t.r_control)
                    .fill(t.well)
                    .border(1.0, t.hair_strong)
                    .hover_fill(k.c.hover)
                    .cursor(Cursor::Pointer)
                    .hit()
                    .child(icons::svg(&icons::COPY, 12.5, t.muted).a11y_hidden())
                    .child(text("Copy source").font(k.ty.ui_medium).color(t.text)),
                k,
            ))
            .label("Copy source")
            .press_on_return(true)
            .on_press(move |st: &mut DesktopState, tx: &mut Tx| {
                tx.copy(raw_copy.clone());
                st.app.push_notice("info", "Copied artifact source");
            })
            .build(),
        )
        .child(
            headless::Button::new(kit_focus_ring(
                row()
                    .key("art-open-browser")
                    .min_h(38.0)
                    .px(14.0)
                    .py(6.0)
                    .gap(6.0)
                    .items_center()
                    .radius(t.r_control)
                    .fill(t.brand_fill)
                    .hover_fill(t.brand_fill_hover)
                    .cursor(Cursor::Pointer)
                    .hit()
                    .child(icons::svg(&icons::EXTERNAL, 12.5, t.brand_fill_ink).a11y_hidden())
                    .child(
                        text("Open in browser")
                            .font(k.ty.ui_medium)
                            .color(t.brand_fill_ink),
                    ),
                k,
            ))
            .label("Open in browser")
            .press_on_return(true)
            .on_press(move |st: &mut DesktopState, tx: &mut Tx| {
                if let Err(err) = tx.open_url(&url_open) {
                    st.app
                        .push_notice("error", format!("Failed to open browser: {err:?}"));
                }
            })
            .build(),
        )
}

fn render_artifact_share_panel(
    s: &DesktopState,
    viewer: &crate::app_state::ArtifactViewerState,
    conv_id: ConversationId,
    art_id: &str,
    version: u32,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let follow_newest = viewer.share_follow_newest;
    let selected_hours = viewer.share_hours;

    let target_pill = |label: String, newest: bool| -> El {
        let active = follow_newest == newest;
        sheet_toggle(
            row()
                .key(format!("share-target-{newest}"))
                .min_h(38.0)
                .px(14.0)
                .py(6.0)
                .items_center()
                .radius(t.r_pill)
                .fill(if active { t.brand_soft } else { t.well })
                .border(1.0, if active { t.brand.alpha(0.5) } else { t.hair })
                .hover_fill(if active { t.brand_soft } else { k.c.hover })
                .child(text(label.clone()).font(k.ty.ui_medium).color(if active {
                    t.brand
                } else {
                    t.muted
                })),
            label,
            None,
            active,
            k,
            move |st: &mut DesktopState| {
                if let Some(v) = st.artifact_viewer.as_mut() {
                    v.share_follow_newest = newest;
                }
            },
        )
    };

    let dur_options: &[(&str, Option<u32>)] = &[
        ("Indefinite", None),
        ("24h", Some(24)),
        ("7d", Some(168)),
        ("30d", Some(720)),
    ];
    let mut dur_row = row().gap(8.0).flex_wrap().items_center();
    for &(label, hrs) in dur_options {
        let active = selected_hours == hrs;
        dur_row = dur_row.child(sheet_toggle(
            row()
                .key(format!("share-dur-{label}"))
                .min_h(38.0)
                .px(14.0)
                .py(6.0)
                .items_center()
                .radius(t.r_pill)
                .fill(if active { t.brand_soft } else { t.well })
                .border(1.0, if active { t.brand.alpha(0.5) } else { t.hair })
                .hover_fill(if active { t.brand_soft } else { k.c.hover })
                .child(text(label).font(k.ty.ui_medium).color(if active {
                    t.brand
                } else {
                    t.muted
                })),
            label,
            None,
            active,
            k,
            move |st: &mut DesktopState| {
                if let Some(v) = st.artifact_viewer.as_mut() {
                    v.share_hours = hrs;
                }
            },
        ));
    }

    let art_publish = art_id.to_string();
    let publish_box = col()
        .w_full()
        .padding(18.0)
        .gap(14.0)
        .radius(t.r_card)
        .fill(t.card)
        .border(1.0, t.hair)
        .child(
            text("PUBLISH SHAREABLE LINK")
                .font(k.ty.ui_medium)
                .color(t.muted),
        )
        .child(
            row()
                .w_full()
                .flex_wrap()
                .gap(10.0)
                .items_center()
                .child(text("Target").font(k.ty.ui).color(t.muted))
                .child(target_pill(format!("Version {version}"), false))
                .child(target_pill("Newest".to_string(), true)),
        )
        .child(
            row()
                .w_full()
                .flex_wrap()
                .gap(10.0)
                .items_center()
                .child(text("Duration").font(k.ty.ui).color(t.muted))
                .child(dur_row),
        )
        .child(row().w_full().justify_end().child(icon_primary_button(
            &icons::EXTERNAL,
            "Publish link",
            k,
            t,
            move |st| {
                if !can_share(st) {
                    return;
                }
                let (ver, hrs) = st
                    .artifact_viewer
                    .as_ref()
                    .map(|v| {
                        let ver = if v.share_follow_newest {
                            None
                        } else {
                            Some(v.version)
                        };
                        (ver, v.share_hours)
                    })
                    .unwrap_or((Some(version), None));
                st.send_command(BackendCommand::CreateShare {
                    conv_id,
                    artifact_id: art_publish.clone(),
                    version: ver,
                    hours: hrs,
                });
            },
        )));

    let shares_resp = s.app.shares.get(&conv_id);
    let base = shares_resp
        .and_then(|r| r.base.as_deref())
        .filter(|b| !b.is_empty())
        .unwrap_or(&s.app.server_url)
        .trim_end_matches('/');

    let mut shares_col = col().key("artifact-share-list").w_full().gap(12.0).child(
        row()
            .key("artifact-shares-hdr")
            .w_full()
            .items_center()
            .justify_between()
            .child(text("ACTIVE SHARES").font(k.ty.ui_medium).color(t.muted))
            .child(icon_secondary_button(
                &icons::RELOAD,
                "Refresh",
                k,
                t,
                move |st| {
                    if can_share(st) {
                        st.send_command(BackendCommand::LoadShares { conv_id });
                    }
                })),
        );

    let matching_shares: Vec<&ShareView> = shares_resp
        .map(|r| {
            r.shares
                .iter()
                .filter(|sh| sh.id == art_id && !sh.token.is_empty())
                .collect()
        })
        .unwrap_or_default();

    if matching_shares.is_empty() {
        shares_col = shares_col.child(
            empty_state_box(
                "No active shares",
                "Publish a link above to share this artifact outside your session.",
                k,
                t,
            )
            .key("artifact-shares-empty"),
        );
    } else {
        for sh in matching_shares {
            let full_url = if sh.path.starts_with("http://") || sh.path.starts_with("https://") {
                sh.path.clone()
            } else {
                format!("{base}{}", sh.path)
            };
            let url_copy = full_url.clone();
            let target = ArtifactConfirmation {
                conv_id,
                artifact_id: art_id.to_owned(),
                title: viewer.title.clone(),
                mutation: ArtifactMutation::Revoke {
                    token: sh.token.clone(),
                    version: sh.version,
                },
            };
            let ver_tag = match sh.version {
                Some(v) => format!("v{v}"),
                None => "Newest".to_string(),
            };
            shares_col = shares_col.child(
                row()
                    .key(format!("share-row-{}", sh.token))
                    .w_full()
                    .flex_wrap()
                    .padding(16.0)
                    .gap(12.0)
                    .items_center()
                    .radius(t.r_card)
                    .fill(t.card)
                    .border(1.0, t.hair)
                    .child(
                        col()
                            .grow(1.0)
                            .min_w(180.0)
                            .gap(4.0)
                            .child(
                                row()
                                    .gap(8.0)
                                    .items_center()
                                    .child(badge_pill(&ver_tag, t.brand, t.brand_soft, k, t))
                                    .child(
                                        text(if sh.expires_at.is_some() {
                                            "Expiring"
                                        } else {
                                            "Indefinite"
                                        })
                                        .font(k.ty.small)
                                        .color(t.muted),
                                    ),
                            )
                            .child(text(&full_url).font(k.ty.mono).color(t.body).truncate()),
                    )
                    .child(
                        headless::Button::new(kit_focus_ring(
                            row()
                                .key(format!("share-copy-{}", sh.token))
                                .min_h(38.0)
                                .px(14.0)
                                .py(6.0)
                                .gap(6.0)
                                .items_center()
                                .radius(t.r_control)
                                .fill(t.well)
                                .border(1.0, t.hair_strong)
                                .hover_fill(k.c.hover)
                                .cursor(Cursor::Pointer)
                                .hit()
                                .child(icons::svg(&icons::COPY, 12.5, t.muted).a11y_hidden())
                                .child(text("Copy URL").font(k.ty.ui_medium).color(t.text)),
                            k,
                        ))
                        .label("Copy URL")
                        .press_on_return(true)
                        .on_press(move |st: &mut DesktopState, tx: &mut Tx| {
                            tx.copy(url_copy.clone());
                            st.app.push_notice("info", "Copied share URL");
                        })
                        .build(),
                    )
                    .child(icon_danger_button(
                        format!("share-revoke-{}", sh.token),
                        &icons::TRASH,
                        "Revoke",
                        k,
                        t,
                        move |st| {
                            st.open_overlay(Overlay::ArtifactConfirm(target.clone()));
                        },
                    )),
            );
        }
    }

    let inner = super::sections()
        .key("artifact-share-inner")
        .child(publish_box.key("artifact-share-publish"))
        .child(shares_col);
    super::scroll_body("artifact-share-scroll", 620.0, inner, k)
}

#[test]
fn artifact_lifecycle_role_and_scope_keep_download_available() {
    use rune::{Env, Runtime};

    for (role, scope, delete, share) in [
        ("owner", None, true, true),
        ("guest", None, true, true),
        ("guest", Some(vec![101]), true, false),
        ("guest", Some(vec![102]), false, false),
        ("viewer", None, false, false),
        ("", None, false, false),
    ] {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.user.role = role.into();
        st.app.user.sessions = scope;
        open_artifact_in_viewer(&mut st, 101, "a".into(), "A".into(), "html".into(), 1, 1);
        st.artifact_viewer.as_mut().unwrap().share_open = true;
        let mut rt = Runtime::new(
            st,
            crate::ui::render_root,
            (1280.0, 800.0),
            Env::new(true, 1.0),
        );
        rt.frame(0.0);
        rt.frame(1.0);
        assert_eq!(rt.presented("artifact-delete").is_some(), delete);
        assert_eq!(rt.presented("artifact-share-tab").is_some(), share);
        assert_eq!(rt.presented("artifact-share-scroll").is_some(), share);
        assert!(rt.presented("artifact-download-btn").is_some());
    }
}

#[test]
fn artifact_lifecycle_revoke_requires_confirmation_and_rechecks_scope() {
    use rune::{Env, Runtime};

    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let mut st = DesktopState::new_with_demo(Some(tx), None, true);
    st.apply_scene("chat");
    st.app.demo_mode = false;
    st.app.user.role = "guest".into();
    st.app.user.sessions = None;
    st.app.server_meta.pocket_version = Some("0.36.7".into());
    open_artifact_in_viewer(&mut st, 102, "a".into(), "A".into(), "html".into(), 1, 2);
    st.artifact_viewer.as_mut().unwrap().share_open = true;
    st.app.shares.entry(102).or_default().shares = vec![ShareView {
        id: "a".into(),
        token: "sample-link".into(),
        version: Some(1),
        ..Default::default()
    }];
    let mut rt = Runtime::new(
        st,
        crate::ui::render_root,
        (1280.0, 1000.0),
        Env::new(true, 1.0),
    );
    for attempt in 0..3 {
        let start = f64::from(attempt) * 4.0;
        rt.frame(start);
        rt.frame(start + 1.0);
        rt.click("share-revoke-sample-link");
        rt.frame(start + 2.0);
        rt.frame(start + 3.0);
        assert!(matches!(
            rt.state.overlay,
            Some(Overlay::ArtifactConfirm(_))
        ));
        while let Ok(cmd) = rx.try_recv() {
            assert!(!matches!(cmd, BackendCommand::RevokeShare { .. }));
        }
        if attempt == 1 {
            rt.update(|st, _| st.app.user.sessions = Some(vec![102]));
        }
        rt.click(if attempt == 0 {
            "artifact-cancel"
        } else {
            "artifact-confirm"
        });
        assert_eq!(rt.state.overlay, Some(Overlay::ArtifactViewer));
        let mut revoked = Vec::new();
        while let Ok(cmd) = rx.try_recv() {
            if let BackendCommand::RevokeShare { conv_id, token } = cmd {
                revoked.push((conv_id, token));
            }
        }
        if attempt == 2 {
            assert_eq!(revoked, vec![(102, "sample-link".to_owned())]);
        } else {
            assert!(revoked.is_empty());
        }
        rt.update(|st, _| st.app.user.sessions = None);
    }
}

#[test]
fn html_viewer_header_actions_stay_visible_and_reachable() {
    use rune::{Env, Key, KeyEvent, Mods, Runtime};

    for size in [(390.0, 844.0), (1280.0, 800.0)] {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        open_artifact_in_viewer(&mut st, 101, "a".into(), "A".into(), "html".into(), 1, 1);
        let mut rt = Runtime::new(st, crate::ui::render_root, size, Env::new(true, 1.0));
        rt.frame(0.0);
        rt.frame(1.0);
        let [x, y, w, h] = rt.presented("artifact-viewer-panel").unwrap().0;
        assert!(rt.presented("artifact-content-scroll").unwrap().0[3] > 200.0);
        let mut pending = vec![
            "artifact-open-design",
            "artifact-download-btn",
            "artifact-reload-btn",
            "artifact-share-tab",
            "modal-close-A",
        ];
        for &key in &pending {
            let [left, top, width, height] = rt.presented(key).unwrap().0;
            assert!(width >= 24.0 && height >= 24.0, "{key} at {size:?}");
            assert!(
                left >= x && left + width <= x + w && top >= y && top + height <= y + h,
                "{key} at {size:?}"
            );
        }
        for _ in 0..12 {
            let focused = rt.presented_focus_key();
            pending.retain(|&key| Some(key) != focused);
            if pending.is_empty() {
                break;
            }
            rt.key(KeyEvent {
                key: Key::Tab,
                mods: Mods::NONE,
            });
            rt.frame(0.1);
        }
        assert!(pending.is_empty(), "Tab missed {pending:?} at {size:?}");
        rt.click("artifact-share-tab");
        assert!(rt.state.artifact_viewer.as_ref().unwrap().share_open);
        rt.click("modal-close-A");
        assert!(rt.state.overlay.is_none());
    }
}

#[test]
fn long_version_history_keeps_preview_and_share_reachable() {
    use rune::{Env, Runtime};

    let mut st = DesktopState::new_with_demo(None, None, true);
    st.apply_scene("chat");
    open_artifact_in_viewer(&mut st, 101, "a".into(), "A".into(), "text".into(), 1, 128);
    let size = (860.0, 560.0);
    let mut rt = Runtime::new(st, crate::ui::render_root, size, Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(1.0);
    assert!(rt.presented("artifact-content-scroll").unwrap().0[3] > 100.0);
    rt.update(|_, tx| tx.scroll_into_view_in("artifact-versions-scroll", "art-ver-128"));
    rt.frame(1.0);
    let strip = rt.presented("artifact-versions-scroll").unwrap().0;
    let last = rt.presented("art-ver-128").unwrap().0;
    assert!(last[1] >= strip[1] && last[1] + last[3] <= strip[1] + strip[3] + 0.5);
    rt.click("artifact-share-tab");
    rt.frame(0.0);
    rt.frame(1.0);
    assert!(rt.presented("artifact-share-scroll").unwrap().0[3] > 100.0);
}
