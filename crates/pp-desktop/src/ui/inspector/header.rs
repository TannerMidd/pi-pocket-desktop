use pp_protocol::types::{
    ConversationId, SessionArtifact,
};
use pp_state::{InspectorTab, RoomState};
use rune::{
    Color, Cursor, El, Icon, ScrollFade, TextStyle, col, el, row, text,
};
use rune_kit::Kit;

use crate::app_state::{ArtifactViewerState, DesktopState, Overlay};
use crate::theme_kit::PocketTokens;
use crate::ui::icons;
use crate::worker::BackendCommand;

use super::InspectorFrame;

/// The counts that the tabs of the header show.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct HeaderCounts {
    pub changes: usize,
    pub online: usize,
    pub artifacts: usize,
    pub running: usize,
}

impl HeaderCounts {
    pub(super) fn of(s: &DesktopState, room: Option<&RoomState>) -> Self {
        let running = room.map_or(0, |r| {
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
        Self {
            changes: room.map_or(0, RoomState::changed_files_count),
            online: room.map_or(0, online_presence_count),
            artifacts: room.map_or(0, |r| r.artifacts.len()),
            running,
        }
    }
}

/// The tabs of the header, in order: the tab, its icon, its label, and its count.
fn tab_specs(c: &HeaderCounts) -> [(InspectorTab, &'static Icon, &'static str, Option<usize>); 8] {
    [
        (InspectorTab::Files, &icons::FILE, "Files", None),
        (InspectorTab::Changes, &icons::DIFF, "Diff", Some(c.changes)),
        (InspectorTab::People, &icons::USERS, "People", Some(c.online)),
        (InspectorTab::Peeks, &icons::GRID, "Peeks", None),
        (InspectorTab::Subagents, &icons::CPU, "Agents", Some(c.running)),
        (InspectorTab::Browser, &icons::GLOBE, "Web", None),
        (InspectorTab::Pip, &icons::PIP, "PiP", None),
        (InspectorTab::Design, &icons::PALETTE, "Design", None),
    ]
}

fn tab_is_active(open: InspectorTab, tab: InspectorTab) -> bool {
    if tab == InspectorTab::Subagents {
        matches!(open, InspectorTab::Subagents | InspectorTab::Running)
    } else {
        open == tab
    }
}

const TAB_PAD_X: f32 = 5.5;
/// Side padding of a tab that shows its icon only.
const ICON_TAB_PAD_X: f32 = 4.0;
const TAB_GAP: f32 = 3.0;
const TAB_ICON: f32 = 12.0;
const STRIP_GAP: f32 = 2.0;
const HEADER_PAD_X: f32 = 6.0;
const HEADER_GAP: f32 = 3.0;
const CLOSE_SIZE: f32 = 24.0;

fn label_style(active: bool) -> TextStyle {
    TextStyle::new(10.5, if active { 600.0 } else { 500.0 }).lh(13.0)
}

fn art_style() -> TextStyle {
    TextStyle::new(10.5, 540.0).lh(13.0)
}

fn badge_style() -> TextStyle {
    TextStyle::new(9.0, 620.0).mono().lh(10.5)
}

fn text_width(s: &str, style: TextStyle) -> f32 {
    rune::text::measure(s, &[], style, None).0
}

/// The width of one tab pill: padding, border, icon, and the label and count it shows.
fn tab_width(label: &str, style: TextStyle, badge: Option<usize>) -> f32 {
    let mut w = 2.0 * TAB_PAD_X + 2.0 + TAB_ICON + TAB_GAP + text_width(label, style);
    if let Some(n) = badge.filter(|&n| n > 0) {
        w += TAB_GAP + 7.0 + text_width(&n.to_string(), badge_style());
    }
    w
}

/// Whether every tab fits with its label in an inspector window `frame.width` wide. When
/// they do not fit, the tabs that are not open show their icon only (their name and count stay
/// in the tooltip and the accessible name), so no tab is cut at the edge of the strip (L-026):
/// all eight then fit from the narrowest inspector (280 pt) up.
pub(super) fn tabs_fit(open: InspectorTab, c: &HeaderCounts, frame: InspectorFrame) -> bool {
    let border = if frame.overlay { 1.0 } else { 2.0 };
    let strip = frame.width - border - 2.0 * HEADER_PAD_X - HEADER_GAP - CLOSE_SIZE;
    let specs = tab_specs(c);
    let mut need: f32 = specs
        .iter()
        .map(|(tab, _, label, badge)| {
            tab_width(label, label_style(tab_is_active(open, *tab)), *badge)
        })
        .sum();
    need += STRIP_GAP * (specs.len() as f32 - 1.0);
    if c.artifacts > 0 {
        need += STRIP_GAP + tab_width("Art", art_style(), Some(c.artifacts));
    }
    need <= strip.floor()
}

pub(super) fn render_inspector_header(
    s: &DesktopState,
    room: Option<&RoomState>,
    k: &Kit,
    t: &PocketTokens,
    counts: &HeaderCounts,
    full_labels: bool,
) -> El {
    let artifacts_count = counts.artifacts;

    let tab_pill = |tab: InspectorTab,
                    icon: &'static Icon,
                    label: &str,
                    badge: Option<usize>,
                    active: bool|
     -> El {
        let show_label = full_labels || active;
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
        let mut pill = row()
            .key(format!("insp-tab-{label}"))
            .px(if show_label { TAB_PAD_X } else { ICON_TAB_PAD_X })
            .py(4.0)
            .gap(TAB_GAP)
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
            .child(icons::svg(icon, TAB_ICON, icon_color));
        if show_label {
            pill = pill.child(text(label).font(label_style(active)).color(fg));
        } else {
            let name = match badge.filter(|&n| n > 0) {
                Some(n) => format!("{label} ({n})"),
                None => label.to_string(),
            };
            pill = pill.label(name.clone()).help(name);
        }

        // An icon-only tab keeps its count in its name and tooltip, not on the strip.
        if let Some(n) = badge.filter(|&n| n > 0 && show_label) {
            pill = pill.child(
                el().px(3.5)
                    .py(0.5)
                    .radius(t.r_pill)
                    .fill(if active { t.brand_soft } else { t.well })
                    .child(
                        text(n.to_string())
                            .font(badge_style())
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
        .size(CLOSE_SIZE, CLOSE_SIZE)
        .center()
        .radius(t.r_control)
        .hover_fill(k.c.hover)
        .cursor(Cursor::Pointer)
        .hit()
        .help("Close inspector")
        .on_press(|st: &mut DesktopState| {
            // The common close path ends what the tab subscribed to (PiP, subagents, peeks, browser).
            let open = st.app.inspector;
            if open != InspectorTab::None {
                st.open_inspector(open);
            }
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
        // A strip that is still too narrow (the smallest window, with artifacts) fades the
        // tab under its edge rather than cutting a glyph in two.
        .scroll_fade(ScrollFade::strength(18.0))
        .gap(STRIP_GAP)
        .items_center();
    for (tab, icon, label, badge) in tab_specs(counts) {
        if tab == InspectorTab::Pip
            && !crate::ui::server_compat::server_feature_available(
                s,
                crate::ui::server_compat::ServerFeature::AssistantMode,
            )
        {
            continue;
        }
        if tab == InspectorTab::Design
            && !crate::ui::server_compat::server_feature_available(
                s,
                crate::ui::server_compat::ServerFeature::DesignStudio,
            )
        {
            continue;
        }
        tabs_row = tabs_row.child(tab_pill(
            tab,
            icon,
            label,
            badge,
            tab_is_active(s.app.inspector, tab),
        ));
    }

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
                        .px(TAB_PAD_X)
                        .py(4.0)
                        .gap(TAB_GAP)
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
                        .child(icons::svg(&icons::ARTIFACT, TAB_ICON, t.link))
                        .children(
                            full_labels
                                .then(|| text("Art").font(art_style()).color(t.link)),
                        )
                        .label(format!("Artifacts ({artifacts_count})"))
                        .child(
                            el().px(3.5)
                                .py(0.5)
                                .radius(t.r_pill)
                                .fill(t.well)
                                .child(
                                    text(artifacts_count.to_string())
                                        .font(badge_style())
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
        .px(HEADER_PAD_X)
        .pt(6.0)
        .pb(3.0)
        .gap(HEADER_GAP)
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

