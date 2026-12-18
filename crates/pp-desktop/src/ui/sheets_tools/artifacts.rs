use pp_protocol::types::ArtifactOverviewEntry;
use pp_state::{AppAction, format_bytes};
use rune::{
    Cursor, El, ScrollSpec, col, row, text,
};
use rune_kit::{Kit, ScrollBar};

use crate::app_state::{ArtifactViewerState, DesktopState, Overlay};
use crate::theme_kit::PocketTokens;
use crate::ui::icons;
use crate::worker::BackendCommand;

use super::widgets::{modal_header, badge_pill, secondary_icon_button, danger_icon_button};

// ---------------------------------------------------------------------------
// 4. All Artifacts Modal
// ---------------------------------------------------------------------------

pub fn render_artifacts_modal(s: &DesktopState, k: &Kit) -> El {
    let t = k.ext::<PocketTokens>();
    let subtitle = format!("{} artifacts across sessions", s.app.artifacts.len());
    let header = modal_header(&icons::ARTIFACT, "All Artifacts", Some(&subtitle), k, &t);

    let toolbar = row()
        .key("art-toolbar")
        .w_full()
        .px(16.0)
        .py(9.0)
        .items_center()
        .justify_between()
        .fill(t.card)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(
            text("Generated HTML, Markdown, and SVG artifacts")
                .font(k.ty.small)
                .color(t.muted),
        )
        .child(secondary_icon_button(
            "art-refresh-btn",
            &icons::RELOAD,
            13.5,
            "Refresh",
            k,
            &t,
            |st| {
                st.dispatch(AppAction::LoadArtifacts);
            },
        ));

    let mut list_inner = col().w_full().padding(14.0).gap(8.0);
    if s.app.artifacts.is_empty() {
        list_inner = list_inner.child(
            col().w_full().py(40.0).center().child(
                text("No artifacts found across sessions yet.")
                    .font(k.ty.small)
                    .color(t.muted),
            ),
        );
    } else {
        for (idx, art) in s.app.artifacts.iter().enumerate() {
            list_inner = list_inner.child(render_artifact_row(idx, art, k, &t));
        }
    }

    let scroll_list = col()
        .key("art-list-scroll")
        .w_full()
        .h(480.0)
        .shrink()
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(list_inner)
        .scroll_bar(k);

    col()
        .key("artifacts-modal-card")
        .w_full()
        .min_h(0.0)
        .child(header)
        .child(toolbar)
        .child(scroll_list)
}

fn open_artifact_overview_in_viewer(st: &mut DesktopState, art: &ArtifactOverviewEntry) {
    let cid = art.session;
    let ver = art.current.max(1);
    let ver_str = ver.to_string();
    let cache_key = format!("{cid}:{}:{ver_str}", art.id);
    let cached = st.artifact_contents.get(&cache_key).cloned();
    st.artifact_viewer = Some(ArtifactViewerState {
        conv_id: cid,
        artifact_id: art.id.clone(),
        title: if art.title.trim().is_empty() {
            art.id.clone()
        } else {
            art.title.clone()
        },
        artifact_type: art.kind_type.clone(),
        version: ver,
        versions: art.versions.max(ver),
        content: cached.clone(),
        loading: cached.is_none(),
        share_open: false,
        share_hours: Some(24),
        share_follow_newest: true,
    });
    st.send_command(BackendCommand::LoadArtifactContent {
        conv_id: cid,
        artifact_id: art.id.clone(),
        version: ver_str,
    });
    st.send_command(BackendCommand::LoadShares { conv_id: cid });
    st.app.active_modal = None;
    st.open_overlay(Overlay::ArtifactViewer);
}

fn render_artifact_row(idx: usize, art: &ArtifactOverviewEntry, k: &Kit, t: &PocketTokens) -> El {
    let title = if art.title.trim().is_empty() {
        art.id.as_str()
    } else {
        art.title.as_str()
    };
    let kind_label = if art.kind_type.is_empty() {
        "file"
    } else {
        art.kind_type.as_str()
    };
    let (kind_fg, kind_bg) = match kind_label {
        "html" => (t.brand, t.brand_soft),
        "markdown" | "md" => (t.link, t.card_raised),
        "svg" => (t.spark, t.card_raised),
        _ => (t.muted, t.card_raised),
    };

    let sess_id = art.session;
    let sess_label = if art.session_title.trim().is_empty() {
        format!("Session #{sess_id}")
    } else {
        art.session_title.clone()
    };
    let version_size = format!(
        "v{}/{} · {}",
        art.current.max(1),
        art.versions.max(1),
        format_bytes(art.size as f64)
    );

    let art_for_row = art.clone();
    let art_for_view = art.clone();
    let view_btn = row()
        .key(format!("art-view-{idx}-{}", art.id))
        .px(11.0)
        .py(5.0)
        .gap(5.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.brand_fill)
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(move |st: &mut DesktopState| {
            open_artifact_overview_in_viewer(st, &art_for_view);
        })
        .child(text("View").font(k.ty.small_medium).color(t.brand_fill_ink))
        .child(icons::svg(&icons::ARROW_UP_RIGHT, 13.0, t.brand_fill_ink));

    let open_btn = secondary_icon_button(
        &format!("art-open-{idx}-{}", art.id),
        &icons::CHAT,
        13.0,
        "Session",
        k,
        t,
        move |st| {
            st.app.active_modal = None;
            st.select_session(sess_id);
        },
    );

    let art_id_del = art.id.clone();
    let del_btn = danger_icon_button(
        &format!("art-del-{idx}-{}", art.id),
        &icons::TRASH,
        13.0,
        "Delete",
        k,
        t,
        move |st| {
            st.dispatch(AppAction::DeleteArtifact {
                id: sess_id,
                artifact_id: art_id_del.clone(),
            });
        },
    );

    row()
        .key(format!("art-row-{idx}-{}-{}", art.session, art.id))
        .w_full()
        .px(12.0)
        .py(10.0)
        .gap(10.0)
        .items_center()
        .radius(10.0)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .hover_fill(t.card_raised)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(4.0)
                .cursor(Cursor::Pointer)
                .hit()
                .on_press(move |st: &mut DesktopState| {
                    open_artifact_overview_in_viewer(st, &art_for_row);
                })
                .child(
                    row()
                        .w_full()
                        .gap(6.0)
                        .items_center()
                        .child(badge_pill(kind_label, kind_fg, kind_bg, k, t))
                        .child(
                            text(title)
                                .font(k.ty.ui_medium)
                                .color(t.text)
                                .grow(1.0)
                                .min_w(0.0)
                                .truncate(),
                        ),
                )
                .child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .items_center()
                        .child(text(sess_label).font(k.ty.small).color(t.muted).truncate())
                        .child(text("·").font(k.ty.small).color(t.faint))
                        .child(text(version_size).font(k.ty.mono).color(t.faint)),
                ),
        )
        .child(
            row()
                .gap(6.0)
                .items_center()
                .child(view_btn)
                .child(open_btn)
                .child(del_btn),
        )
}

