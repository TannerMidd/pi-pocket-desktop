use pp_protocol::types::{
    ConversationId, SessionArtifact,
};
use pp_state::{InspectorTab, RoomState};
use rune::{
    Color, Cursor, El, Icon, TextStyle, col, el, row, text,
};
use rune_kit::Kit;

use crate::app_state::{ArtifactViewerState, DesktopState, Overlay};
use crate::theme_kit::PocketTokens;
use crate::ui::icons;
use crate::worker::BackendCommand;


pub(super) fn render_inspector_header(
    s: &DesktopState,
    room: Option<&RoomState>,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let changes_count = room.map_or(0, RoomState::changed_files_count);
    let online_count = room.map_or(0, online_presence_count);
    let artifacts_count = room.map_or(0, |r| r.artifacts.len());
    let running_count = room.map_or(0, |r| {
        r.subagents
            .iter()
            .filter(|sub| matches!(sub.derived_state(), "working" | "waiting" | "running"))
            .count()
    }) + s
        .app
        .sessions
        .iter()
        .filter(|sess| !sess.is_archived() && (sess.busy || sess.waiting))
        .count();

    let tab_pill = |tab: InspectorTab,
                    icon: &'static Icon,
                    label: &str,
                    badge: Option<usize>,
                    active: bool|
     -> El {
        let bg = if active {
            t.card_raised
        } else {
            Color::TRANSPARENT
        };
        let fg = if active { t.text } else { t.muted };
        let icon_color = if active { t.brand } else { t.muted };
        let border = if active {
            t.hair_strong
        } else {
            Color::TRANSPARENT
        };
        let label_style = TextStyle::new(10.5, if active { 600.0 } else { 500.0 }).lh(13.0);

        let mut pill = row()
            .key(format!("insp-tab-{label}"))
            .px(5.5)
            .py(4.0)
            .gap(3.0)
            .items_center()
            .radius(t.r_control)
            .fill(bg)
            .border(1.0, border)
            .hover_fill(if active { t.card_raised } else { k.c.hover })
            .cursor(Cursor::Pointer)
            .hit()
            .on_press(move |st: &mut DesktopState| {
                if st.app.inspector != tab {
                    st.open_inspector(tab);
                }
            })
            .child(icons::svg(icon, 12.0, icon_color))
            .child(text(label).font(label_style).color(fg));

        if let Some(n) = badge.filter(|&n| n > 0) {
            pill = pill.child(
                el().px(3.5)
                    .py(0.5)
                    .radius(t.r_pill)
                    .fill(if active { t.brand_soft } else { t.well })
                    .child(
                        text(n.to_string())
                            .font(TextStyle::new(9.0, 620.0).mono().lh(10.5))
                            .color(if active { t.brand } else { t.muted }),
                    ),
            );
        }

        if active {
            col()
                .key(format!("insp-tab-wrap-{label}"))
                .items_center()
                .gap(2.0)
                .child(pill)
                .child(
                    el().w(16.0)
                        .h(2.0)
                        .radius(t.r_pill)
                        .fill(t.brand),
                )
        } else {
            col()
                .key(format!("insp-tab-wrap-{label}"))
                .items_center()
                .gap(2.0)
                .child(pill)
                .child(el().w(16.0).h(2.0))
        }
    };

    let close_btn = row()
        .key("insp-close")
        .size(24.0, 24.0)
        .center()
        .radius(t.r_control)
        .hover_fill(k.c.hover)
        .cursor(Cursor::Pointer)
        .hit()
        .help("Close inspector")
        .on_press(|st: &mut DesktopState| {
            st.app.inspector = InspectorTab::None;
        })
        .child(icons::svg(&icons::CLOSE, 13.0, t.muted));

    let mut tabs_row = row()
        .key("inspector-tabs-strip")
        .w_full()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .clip_x()
        .scroll_x()
        .gap(2.0)
        .items_center()
        .child(tab_pill(
            InspectorTab::Files,
            &icons::FILE,
            "Files",
            None,
            s.app.inspector == InspectorTab::Files,
        ))
        .child(tab_pill(
            InspectorTab::Changes,
            &icons::DIFF,
            "Diff",
            Some(changes_count),
            s.app.inspector == InspectorTab::Changes,
        ))
        .child(tab_pill(
            InspectorTab::People,
            &icons::USERS,
            "People",
            Some(online_count),
            s.app.inspector == InspectorTab::People,
        ))
        .child(tab_pill(
            InspectorTab::Peeks,
            &icons::GRID,
            "Peeks",
            None,
            s.app.inspector == InspectorTab::Peeks,
        ))
        .child(tab_pill(
            InspectorTab::Subagents,
            &icons::CPU,
            "Agents",
            Some(running_count),
            matches!(
                s.app.inspector,
                InspectorTab::Subagents | InspectorTab::Running
            ),
        ))
        .child(tab_pill(
            InspectorTab::Browser,
            &icons::GLOBE,
            "Web",
            None,
            s.app.inspector == InspectorTab::Browser,
        ))
        .child(tab_pill(
            InspectorTab::Pip,
            &icons::PIP,
            "PiP",
            None,
            s.app.inspector == InspectorTab::Pip,
        ))
        .child(tab_pill(
            InspectorTab::Design,
            &icons::PALETTE,
            "Design",
            None,
            s.app.inspector == InspectorTab::Design,
        ));

    if artifacts_count > 0 {
        let first_art = room.and_then(|r| {
            r.artifacts
                .first()
                .map(|a| (r.header.id, a.clone()))
        });
        tabs_row = tabs_row.child(
            col()
                .key("insp-artifacts-wrap")
                .items_center()
                .gap(2.0)
                .child(
                    row()
                        .key("insp-artifacts-trigger")
                        .px(5.5)
                        .py(4.0)
                        .gap(3.0)
                        .items_center()
                        .radius(t.r_control)
                        .fill(t.card)
                        .border(1.0, t.hair)
                        .hover_fill(t.card_raised)
                        .cursor(Cursor::Pointer)
                        .hit()
                        .help("Open session artifacts")
                        .on_press(move |st: &mut DesktopState| {
                            if artifacts_count == 1
                                && let Some((cid, ref art)) = first_art
                            {
                                open_session_artifact_viewer(st, cid, art);
                            } else {
                                st.run_named_action("artifacts");
                            }
                        })
                        .child(icons::svg(&icons::ARTIFACT, 12.0, t.link))
                        .child(
                            text("Art")
                                .font(TextStyle::new(10.5, 540.0).lh(13.0))
                                .color(t.link),
                        )
                        .child(
                            el().px(3.5)
                                .py(0.5)
                                .radius(t.r_pill)
                                .fill(t.well)
                                .child(
                                    text(artifacts_count.to_string())
                                        .font(TextStyle::new(9.0, 620.0).mono().lh(10.5))
                                        .color(t.link),
                                ),
                        ),
                )
                .child(el().w(16.0).h(2.0)),
        );
    }

    row()
        .key("inspector-header")
        .w_full()
        .px(6.0)
        .pt(6.0)
        .pb(3.0)
        .gap(3.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(tabs_row)
        .child(close_btn)
}

pub(super) fn open_session_artifact_viewer(
    st: &mut DesktopState,
    cid: ConversationId,
    art: &SessionArtifact,
) {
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
        artifact_type: art.r#type.clone(),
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
    st.open_overlay(Overlay::ArtifactViewer);
}

pub(super) fn online_presence_count(room: &RoomState) -> usize {
    if !room.presence.is_empty() {
        room.presence
            .iter()
            .filter(|p| !p.away.unwrap_or(false))
            .count()
    } else {
        room.viewers.len()
    }
}

