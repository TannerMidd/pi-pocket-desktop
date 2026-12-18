use std::collections::HashMap;

use pp_protocol::types::{ArtifactOverviewEntry, ConversationId, SessionListItem};
use pp_state::{AppAction, folder_color_hex, format_bytes, paths::short_path};
use rune::{Cursor, El, ScrollSpec, col, el, row, text};
use rune_kit::Kit;

use crate::app_state::{ArtifactViewerState, DesktopState, Overlay};
use crate::theme_kit::{PocketScrollBar, PocketTokens, color_u32};
use crate::ui::icons;
use crate::worker::BackendCommand;

use super::widgets::{badge_pill, danger_icon_button, modal_header, secondary_icon_button};

// ---------------------------------------------------------------------------
// 4. All Artifacts Modal
// ---------------------------------------------------------------------------

/// One session's artifacts in the overview, ordered by first appearance (X-23).
#[derive(Debug)]
struct ArtifactSessionGroup<'a> {
    session: ConversationId,
    title: String,
    cwd: Option<&'a str>,
    entries: Vec<&'a ArtifactOverviewEntry>,
}

/// Groups artifact overview entries by session in first-seen order, matching web
/// `bySession` (`pi-pocket/web/sheets/all-artifacts.js`).
fn group_artifacts_by_session<'a>(
    entries: &'a [ArtifactOverviewEntry],
    sessions: &'a [SessionListItem],
) -> Vec<ArtifactSessionGroup<'a>> {
    let mut index_by_session: HashMap<ConversationId, usize> = HashMap::new();
    let mut groups: Vec<ArtifactSessionGroup<'a>> = Vec::new();

    for entry in entries {
        if let Some(&idx) = index_by_session.get(&entry.session) {
            if groups[idx].title == format!("Session {}", entry.session) {
                let candidate = entry.session_title.trim();
                if !candidate.is_empty() {
                    groups[idx].title = candidate.to_string();
                }
            }
            groups[idx].entries.push(entry);
            continue;
        }

        let session_item = sessions.iter().find(|s| s.id == entry.session);
        let title = {
            let from_entry = entry.session_title.trim();
            if !from_entry.is_empty() {
                from_entry.to_string()
            } else if let Some(from_session) = session_item
                .and_then(|s| s.title.as_deref())
                .map(str::trim)
                .filter(|t| !t.is_empty())
            {
                from_session.to_string()
            } else {
                format!("Session {}", entry.session)
            }
        };
        let cwd = session_item
            .map(|s| s.cwd.as_str())
            .filter(|p| !p.trim().is_empty());

        let idx = groups.len();
        index_by_session.insert(entry.session, idx);
        groups.push(ArtifactSessionGroup {
            session: entry.session,
            title,
            cwd,
            entries: vec![entry],
        });
    }

    groups
}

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

    let mut list_inner = col()
        .key("art-list-inner")
        .w_full()
        .padding(14.0)
        .gap(12.0);
    if s.app.artifacts.is_empty() {
        list_inner = list_inner.child(
            col()
                .key("art-list-empty")
                .w_full()
                .py(40.0)
                .center()
                .child(
                    text("No artifacts found across sessions yet.")
                        .font(k.ty.small)
                        .color(t.muted),
                ),
        );
    } else {
        let home = s.app.server_meta.home.as_deref();
        let can_delete = crate::ui::server_compat::server_feature_available(
            s,
            crate::ui::server_compat::ServerFeature::ArtifactDelete,
        );
        let groups = group_artifacts_by_session(&s.app.artifacts, &s.app.sessions);
        for group in groups {
            list_inner = list_inner.child(render_session_group(&group, home, can_delete, k, &t));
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
        .pocket_scroll_bar(k);

    col()
        .key("artifacts-modal-card")
        .w_full()
        .min_h(0.0)
        .child(header)
        .child(toolbar)
        .child(scroll_list)
}

fn render_session_group(
    group: &ArtifactSessionGroup<'_>,
    home: Option<&str>,
    can_delete: bool,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let dot_color = group
        .cwd
        .map(|cwd| color_u32(folder_color_hex(cwd)))
        .unwrap_or(t.faint);
    let folder_display = group
        .cwd
        .map(|cwd| short_path(cwd, home))
        .filter(|p| !p.trim().is_empty());

    let mut head_meta = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(1.0)
        .child(
            text(&group.title)
                .font(k.ty.small_medium)
                .color(t.text)
                .truncate(),
        );
    if let Some(folder) = folder_display {
        head_meta = head_meta.child(
            text(folder)
                .font(k.ty.small)
                .color(t.muted)
                .truncate(),
        );
    }

    let count_text = group.entries.len().to_string();
    let group_header = row()
        .key(format!("art-group-head-{}", group.session))
        .w_full()
        .px(12.0)
        .py(8.0)
        .gap(8.0)
        .items_center()
        .fill(t.well)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(el().size(7.5, 7.5).radius(t.r_pill).fill(dot_color))
        .child(head_meta)
        .child(
            text(count_text)
                .key(format!("art-group-count-{}", group.session))
                .font(k.ty.small_medium)
                .color(t.muted),
        );

    let mut rows_col = col()
        .key(format!("art-group-rows-{}", group.session))
        .w_full()
        .padding(8.0)
        .gap(6.0);
    for (idx, art) in group.entries.iter().enumerate() {
        rows_col = rows_col.child(render_artifact_row(idx, art, can_delete, k, t));
    }

    col()
        .key(format!("art-group-{}", group.session))
        .w_full()
        .radius(10.0)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .clip_rounded(10.0)
        .child(group_header)
        .child(rows_col)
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

fn render_artifact_row(
    idx: usize,
    art: &ArtifactOverviewEntry,
    can_delete: bool,
    k: &Kit,
    t: &PocketTokens,
) -> El {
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
    let ver_current = art.current.max(1);
    let ver_total = art.versions.max(ver_current);
    let version_size = if ver_total > 1 {
        format!(
            "v{ver_current} / {ver_total} · {}",
            format_bytes(art.size as f64)
        )
    } else {
        format!("v{ver_current} · {}", format_bytes(art.size as f64))
    };

    let art_for_row = art.clone();
    let art_for_view = art.clone();
    let view_btn = row()
        .key(format!("art-view-{sess_id}-{idx}-{}", art.id))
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
        &format!("art-open-{sess_id}-{idx}-{}", art.id),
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
        &format!("art-del-{sess_id}-{idx}-{}", art.id),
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
        .key(format!("art-row-{sess_id}-{idx}-{}", art.id))
        .w_full()
        .px(10.0)
        .py(8.0)
        .gap(10.0)
        .items_center()
        .radius(8.0)
        .fill(t.well.alpha(0.45))
        .border(1.0, t.hair)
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
                    text(version_size)
                        .font(k.ty.mono)
                        .color(t.faint)
                        .truncate(),
                ),
        )
        .child(
            row()
                .gap(6.0)
                .items_center()
                .child(view_btn)
                .child(open_btn)
                .children(can_delete.then_some(del_btn)),
        )
}
