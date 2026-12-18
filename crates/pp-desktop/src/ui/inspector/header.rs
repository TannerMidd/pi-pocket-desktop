use pp_protocol::types::{
    ConversationId, SessionArtifact,
};
use pp_state::{InspectorTab, RoomState};
use rune::{
    Color, El, Icon, ScrollFade, TextStyle, col, el, row, text,
};
use rune_kit::{FocusRingMetrics, Kit};

use crate::app_state::{ArtifactViewerState, DesktopState, Overlay};
use crate::theme_kit::PocketTokens;
use crate::ui::icons;
use crate::ui::server_compat::{ServerFeature, server_feature_available};
use crate::ui::sheets_settings::widgets::sheet_button;
use crate::ui::tab_list::{TabNav, tab_list};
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
/// Gap between items when all 8 tabs and the artifacts trigger show icon only at narrow widths
/// (9 * 24 + 8 * 1 = 224 pt, leaving 17 pt inside the 241 pt strip at 280 pt inspector width).
const COMPACT_STRIP_GAP: f32 = 1.0;
/// Right-edge margin kept inside the strip when choosing a layout with text, so small font-metric
/// differences across Linux, macOS, and Windows never clip a tab or the artifacts trigger (CP-01).
const STRIP_FIT_MARGIN: f32 = 12.0;
const HEADER_PAD_X: f32 = 6.0;
const HEADER_GAP: f32 = 3.0;
const CLOSE_SIZE: f32 = 24.0;
/// The smallest side of a tab: the 24 pt hit area of AY-06.
const TAB_MIN: f32 = 24.0;
const TABS_STRIP: &str = "inspector-tabs-strip";

/// Progressive density of the inspector header tab strip (L-026, CP-01).
///
/// Widest first: keeps every tab's label when they fit, falls back to active-tab label plus
/// icon-only inactive tabs (the default 460 pt look), then icon-only tabs while keeping the
/// artifacts count badge, and finally all icon-only 24x24 pt targets with a 1 pt gap so every
/// tab and the artifacts trigger stay whole from the 280 pt minimum inspector width up.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum HeaderLayout {
    FullLabels,
    ActiveLabel,
    IconTabsArtCount,
    AllIcons,
}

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
    w.max(TAB_MIN)
}

/// The width of the artifacts trigger when it shows its icon and count badge (no "Art" text).
fn art_count_width(count: usize) -> f32 {
    let w = 2.0 * TAB_PAD_X
        + 2.0
        + TAB_ICON
        + TAB_GAP
        + 7.0
        + text_width(&count.to_string(), badge_style());
    w.max(TAB_MIN)
}

/// Picks the widest header layout that fits inside `frame.width` with at least
/// [`STRIP_FIT_MARGIN`] pt to spare (L-026, CP-01). When text labels do not fit, tabs drop to
/// icon-only (keeping their full name and count in their accessible name and tooltip), and at the
/// narrowest inspector width with session artifacts present the trigger also becomes icon-only so
/// all 8 tabs and the artifacts trigger stay reachable without clipping.
pub(super) fn header_layout(
    open: InspectorTab,
    c: &HeaderCounts,
    frame: InspectorFrame,
) -> HeaderLayout {
    let border = if frame.overlay { 1.0 } else { 2.0 };
    let strip = frame.width - border - 2.0 * HEADER_PAD_X - HEADER_GAP - CLOSE_SIZE;
    let budget = strip.floor() - STRIP_FIT_MARGIN;
    let specs = tab_specs(c);
    let gaps = STRIP_GAP * (specs.len() as f32 - 1.0);

    let mut full_need: f32 = specs
        .iter()
        .map(|(tab, _, label, badge)| {
            tab_width(label, label_style(tab_is_active(open, *tab)), *badge)
        })
        .sum();
    full_need += gaps;
    if c.artifacts > 0 {
        full_need += STRIP_GAP + tab_width("Art", art_style(), Some(c.artifacts));
    }
    if full_need <= budget {
        return HeaderLayout::FullLabels;
    }

    let mut active_need: f32 = specs
        .iter()
        .map(|(tab, _, label, badge)| {
            if tab_is_active(open, *tab) {
                tab_width(label, label_style(true), *badge)
            } else {
                TAB_MIN
            }
        })
        .sum();
    active_need += gaps;
    if c.artifacts > 0 {
        active_need += STRIP_GAP + art_count_width(c.artifacts);
    }
    if active_need <= budget {
        return HeaderLayout::ActiveLabel;
    }

    let mut icon_tabs_need = TAB_MIN * (specs.len() as f32) + gaps;
    if c.artifacts > 0 {
        icon_tabs_need += STRIP_GAP + art_count_width(c.artifacts);
    }
    if icon_tabs_need <= budget {
        return HeaderLayout::IconTabsArtCount;
    }

    HeaderLayout::AllIcons
}

pub(super) fn render_inspector_header(
    s: &DesktopState,
    room: Option<&RoomState>,
    k: &Kit,
    t: &PocketTokens,
    counts: &HeaderCounts,
    layout: HeaderLayout,
) -> El {
    let artifacts_count = counts.artifacts;
    let full_labels = layout == HeaderLayout::FullLabels;
    let active_label = layout == HeaderLayout::ActiveLabel;

    let tab_pill = |nav: &TabNav,
                    index: usize,
                    tab: InspectorTab,
                    icon: &'static Icon,
                    label: &str,
                    badge: Option<usize>,
                    active: bool|
     -> El {
        let show_label = full_labels || (active_label && active);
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
            .min_w(TAB_MIN)
            .min_h(TAB_MIN)
            .gap(TAB_GAP)
            .items_center()
            .justify_center()
            .radius(t.r_control)
            .fill(bg)
            .border(1.0, border)
            .hover_fill(if active { t.card_raised } else { k.c.hover })
            .child(icons::svg(icon, TAB_ICON, icon_color).a11y_hidden());
        let count = badge.filter(|&n| n > 0);
        // The name starts with the visible text: "Diff 3" with the label, "Diff (3)" as an icon.
        let name = if show_label {
            pill = pill.child(text(label).font(label_style(active)).color(fg));
            match count {
                Some(n) => format!("{label} {n}"),
                None => label.to_string(),
            }
        } else {
            let name = match count {
                Some(n) => format!("{label} ({n})"),
                None => label.to_string(),
            };
            pill = pill.help(name.clone());
            name
        };

        // An icon-only tab keeps its count in its name and tooltip, not on the strip.
        if let Some(n) = count.filter(|_| show_label) {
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
        let pill = nav.tab(index, pill, name, active, k, move |st: &mut DesktopState| {
            if st.app.inspector != tab {
                st.open_inspector(tab);
            }
        });

        let underline = if active {
            el().w(16.0).h(2.0).radius(t.r_pill).fill(t.brand)
        } else {
            el().w(16.0).h(2.0)
        };
        col()
            .key(format!("insp-tab-wrap-{label}"))
            .items_center()
            .gap(2.0)
            .child(pill)
            .child(underline.a11y_hidden())
    };

    let close_btn = sheet_button(
        row()
            .key("insp-close")
            .size(CLOSE_SIZE, CLOSE_SIZE)
            .center()
            .radius(t.r_control)
            .hover_fill(k.c.hover)
            .help("Close inspector")
            .child(icons::svg(&icons::CLOSE, 13.0, t.muted).a11y_hidden()),
        "Close inspector",
        false,
        k,
        |st: &mut DesktopState| {
            // The common close path ends what the tab subscribed to (PiP, subagents, peeks, browser).
            let open = st.app.inspector;
            if open != InspectorTab::None {
                st.open_inspector(open);
            }
        },
    );

    let strip_gap = if layout == HeaderLayout::AllIcons {
        COMPACT_STRIP_GAP
    } else {
        STRIP_GAP
    };
    let mut tabs_row = row()
        .key(TABS_STRIP)
        .w_full()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .clip_x()
        .scroll_x()
        // Fallback fade if an even narrower synthetic viewport ever clips the strip.
        .scroll_fade(ScrollFade::strength(18.0))
        .gap(strip_gap)
        .items_center();
    tabs_row = tab_list(tabs_row, "Inspector");
    let shown: Vec<_> = tab_specs(counts)
        .into_iter()
        .filter(|(tab, ..)| match tab {
            InspectorTab::Pip => server_feature_available(s, ServerFeature::AssistantMode),
            InspectorTab::Design => server_feature_available(s, ServerFeature::DesignStudio),
            _ => true,
        })
        .collect();
    let nav = TabNav::new(shown.iter().map(|(_, _, label, _)| format!("insp-tab-{label}")))
        .scroll_in(TABS_STRIP)
        .inset_ring();
    for (index, (tab, icon, label, badge)) in shown.into_iter().enumerate() {
        tabs_row = tabs_row.child(tab_pill(
            &nav,
            index,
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
        let show_art_count = layout != HeaderLayout::AllIcons;
        let art_name = if full_labels {
            format!("Art {artifacts_count}, session artifacts")
        } else {
            format!("{artifacts_count} session artifacts")
        };
        let art_help = if show_art_count {
            "Open session artifacts".to_string()
        } else {
            format!("Open session artifacts ({artifacts_count})")
        };
        let art_body = row()
            .key("insp-artifacts-trigger")
            .min_w(TAB_MIN)
            .min_h(TAB_MIN)
            .px(if show_art_count { TAB_PAD_X } else { ICON_TAB_PAD_X })
            .py(4.0)
            .gap(TAB_GAP)
            .items_center()
            .justify_center()
            .radius(t.r_control)
            .fill(t.card)
            .border(1.0, t.hair)
            .hover_fill(t.card_raised)
            .help(art_help)
            .child(icons::svg(&icons::ARTIFACT, TAB_ICON, t.link).a11y_hidden())
            .children(full_labels.then(|| text("Art").font(art_style()).color(t.link)))
            .children(show_art_count.then(|| {
                el().px(3.5)
                    .py(0.5)
                    .radius(t.r_pill)
                    .fill(t.well)
                    .child(
                        text(artifacts_count.to_string())
                            .font(badge_style())
                            .color(t.link),
                    )
            }));
        let ring_w = k
            .metrics
            .focus_ring
            .unwrap_or_else(|| FocusRingMetrics::kit(k))
            .width;
        let art_trigger = sheet_button(art_body, art_name, false, k, move |st: &mut DesktopState| {
            if artifacts_count == 1
                && let Some((cid, ref art)) = first_art
            {
                open_session_artifact_viewer(st, cid, art);
            } else {
                st.run_named_action("artifacts");
            }
        })
        .focus_ring(ring_w, -ring_w, k.c.border_focus);
        tabs_row = tabs_row.child(
            col()
                .key("insp-artifacts-wrap")
                .items_center()
                .gap(2.0)
                .child(art_trigger)
                .child(el().w(16.0).h(2.0).a11y_hidden()),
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

#[cfg(test)]
mod a11y6_tests {
    use pp_state::InspectorTab;
    use rune::{ElementInfo, Env, Key, KeyEvent, Mods, Runtime};
    use serde_json::Value;

    use crate::app_state::DesktopState;
    use crate::ui::a11y_budget_tests::{View, measure_prefixes};

    const VIEW: (f32, f32) = (1280.0, 800.0);

    /// The 8 tabs in order: key, the tab it opens, and the name that its accessible name
    /// starts with.
    const TABS: [(&str, InspectorTab, &str); 8] = [
        ("insp-tab-Files", InspectorTab::Files, "Files"),
        ("insp-tab-Diff", InspectorTab::Changes, "Diff"),
        ("insp-tab-People", InspectorTab::People, "People"),
        ("insp-tab-Peeks", InspectorTab::Peeks, "Peeks"),
        ("insp-tab-Agents", InspectorTab::Subagents, "Agents"),
        ("insp-tab-Web", InspectorTab::Browser, "Web"),
        ("insp-tab-PiP", InspectorTab::Pip, "PiP"),
        ("insp-tab-Design", InspectorTab::Design, "Design"),
    ];

    struct Rig {
        rt: Runtime<DesktopState>,
        clock: f64,
    }

    impl Rig {
        fn new(st: DesktopState, size: (f32, f32)) -> Self {
            let rt = Runtime::new(st, crate::ui::render_root, size, Env::new(true, 1.0));
            let mut rig = Rig { rt, clock: 0.0 };
            rig.frames(4);
            rig
        }

        fn frames(&mut self, n: usize) {
            for _ in 0..n {
                self.clock += 0.25;
                self.rt.frame(self.clock);
            }
        }

        fn key(&mut self, key: Key) {
            self.rt.key(KeyEvent {
                key,
                mods: Mods::NONE,
            });
            self.frames(3);
        }

        fn focus(&self) -> Option<String> {
            self.rt.presented_focus_key().map(str::to_owned)
        }

        fn live(&self, key: &str) -> ElementInfo {
            self.rt
                .elements()
                .into_iter()
                .find(|e| !e.exiting && e.key.as_deref() == Some(key))
                .unwrap_or_else(|| panic!("no live element `{key}`"))
        }

        /// Presses Tab until the focus is on `key`; fails after `max` presses.
        fn tab_to(&mut self, key: &str, max: usize) {
            let mut seen = Vec::new();
            for _ in 0..max {
                self.key(Key::Tab);
                let now = self.focus();
                if now.as_deref() == Some(key) {
                    return;
                }
                seen.push(now.unwrap_or_else(|| "<none>".into()));
            }
            panic!(
                "AY-06: {max} Tab presses never reach `{key}`; the focus went to: {}",
                seen.join(", ")
            );
        }

        /// The node of `key` in the accessibility tree.
        fn node(&self, key: &str) -> Value {
            fn find(node: &Value, key: &str) -> Option<Value> {
                if node.get("key").and_then(Value::as_str) == Some(key) {
                    return Some(node.clone());
                }
                node.get("children")
                    .and_then(Value::as_array)
                    .and_then(|kids| kids.iter().find_map(|c| find(c, key)))
            }
            let tree: Value = serde_json::from_str(&self.rt.accessibility_json().to_string())
                .expect("valid accessibility json");
            find(&tree, key).unwrap_or_else(|| panic!("`{key}` is not in the a11y tree"))
        }

        fn has_state(&self, key: &str, state: &str) -> bool {
            self.node(key)
                .get("states")
                .and_then(Value::as_array)
                .is_some_and(|s| s.iter().any(|v| v.as_str() == Some(state)))
        }
    }

    /// The demo session with the inspector open on `tab` (all 8 tabs show in demo mode).
    fn inspector_state(tab: InspectorTab) -> DesktopState {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.open_inspector(tab);
        st.app.inspector = tab;
        st
    }

    #[inline(never)]
    fn rig_on(tab: InspectorTab, size: (f32, f32)) -> Rig {
        Rig::new(inspector_state(tab), size)
    }

    /// AY-06: Tab reaches each of the 8 tabs in order; Return and Space change the tab; the
    /// focus stays on the tab; the open tab has the selected state; the arrow keys move along
    /// the list.
    #[test]
    fn a11y6_inspector_tabs_change_by_keyboard() {
        let mut rig = rig_on(InspectorTab::Files, VIEW);
        rig.tab_to(TABS[0].0, 400);
        for (i, &(key, tab, name)) in TABS.iter().enumerate() {
            if i > 0 {
                rig.key(Key::Tab);
            }
            assert_eq!(rig.focus().as_deref(), Some(key), "AY-06: Tab stop {} must be `{key}`", i + 1);
            let el = rig.live(key);
            assert_eq!(el.role, "tab", "AY-06: `{key}` must have role tab");
            let acc = el.accessible_name.clone().unwrap_or_default();
            assert!(acc.starts_with(name), "AY-06: `{key}` name {acc:?} must start with {name:?}");
            assert!(
                el.target[2] >= 24.0 && el.target[3] >= 24.0,
                "AY-06: `{key}` hit area {:?} must be at least 24x24 pt",
                el.target
            );
            rig.key(if i % 2 == 0 { Key::Enter } else { Key::Text(" ".into()) });
            assert_eq!(rig.rt.state.app.inspector, tab, "AY-06: `{key}` by keyboard must open {tab:?}");
            assert_eq!(
                rig.focus().as_deref(),
                Some(key),
                "AY-06: the focus must stay on `{key}` after it opens its tab"
            );
            assert!(rig.has_state(key, "selected"), "AY-06: the open tab `{key}` must be selected");
            let other = TABS[(i + 1) % TABS.len()].0;
            assert!(
                rig.has_state(other, "unselected"),
                "AY-06: the closed tab `{other}` must be unselected"
            );
        }
        // Arrow keys: from Design, Right wraps to Files, End goes to Design, Home to Files,
        // Left wraps to Design.
        for (key, want) in [
            (Key::Right, TABS[0].0),
            (Key::End, TABS[7].0),
            (Key::Home, TABS[0].0),
            (Key::Left, TABS[7].0),
            (Key::Left, TABS[6].0),
        ] {
            rig.key(key.clone());
            assert_eq!(rig.focus().as_deref(), Some(want), "AY-06: {key:?} must move the focus to `{want}`");
        }
        let list = rig.node("inspector-tabs-strip");
        assert_eq!(list["role"], "tab-list", "AY-06: the strip must be a tab list");
    }

    #[inline(never)]
    fn close_by(close_key: Key) {
        let mut rig = rig_on(InspectorTab::Pip, VIEW);
        rig.tab_to("insp-close", 400);
        let el = rig.live("insp-close");
        assert_eq!(el.role, "button", "AY-06: `insp-close` must have role button");
        let acc = el.accessible_name.clone().unwrap_or_default();
        assert!(
            acc.starts_with("Close inspector"),
            "AY-06: `insp-close` name {acc:?} must be \"Close inspector\""
        );
        assert!(
            el.target[2] >= 24.0 && el.target[3] >= 24.0,
            "AY-06: `insp-close` hit area {:?} must be at least 24x24 pt",
            el.target
        );
        rig.key(close_key.clone());
        assert_eq!(
            rig.rt.state.app.inspector,
            InspectorTab::None,
            "AY-06: {close_key:?} on `insp-close` must close the inspector"
        );
    }

    /// AY-06: Close is a Tab stop right after the last tab; Return and Space close the inspector.
    #[test]
    fn a11y6_inspector_close_is_tab_stop() {
        let mut rig = rig_on(InspectorTab::Files, VIEW);
        rig.tab_to(TABS[7].0, 400);
        rig.key(Key::Tab);
        assert_eq!(
            rig.focus().as_deref(),
            Some("insp-close"),
            "AY-06: the Tab stop after the last tab must be `insp-close`"
        );
        drop(rig);
        close_by(Key::Enter);
        close_by(Key::Text(" ".into()));
    }

    /// AY-06: in a narrow inspector the closed tabs show their icon only; each one is still a
    /// named tab of at least 24x24 pt, and no tab is cut by the strip.
    #[test]
    fn a11y6_icon_only_tabs_keep_name_and_size() {
        let mut st = inspector_state(InspectorTab::Changes);
        st.inspector_pane.set_width(280.0);
        let rig = Rig::new(st, (1440.0, 900.0));
        let strip = rig.live("inspector-tabs-strip").rect;
        for &(key, _, name) in &TABS {
            let el = rig.live(key);
            assert_eq!(el.role, "tab", "AY-06: `{key}` must have role tab");
            assert!(el.focusable, "AY-06: `{key}` must take focus");
            let acc = el.accessible_name.clone().unwrap_or_default();
            assert!(acc.starts_with(name), "AY-06: `{key}` name {acc:?} must start with {name:?}");
            assert!(
                el.target[2] >= 24.0 && el.target[3] >= 24.0,
                "AY-06: `{key}` hit area {:?} must be at least 24x24 pt",
                el.target
            );
            assert!(
                el.rect[0] >= strip[0] - 0.5 && el.rect[0] + el.rect[2] <= strip[0] + strip[2] + 0.5,
                "AY-06: `{key}` {:?} is cut by the strip {strip:?}",
                el.rect
            );
        }
    }

    /// AY-06: the budget prefixes of A11Y-6 have no audit issue and no control that Tab
    /// cannot reach, in each inspector view.
    #[test]
    fn a11y6_inspector_header_has_no_a11y_issue() {
        for view in [View::InspectorFiles, View::InspectorChanges, View::InspectorDesign] {
            let got = measure_prefixes(view, VIEW, &["insp-tab-", "insp-close"]);
            assert_eq!(
                got,
                Default::default(),
                "AY-06: the inspector header of {view:?} must have no a11y issue"
            );
        }
    }

    fn demo_artifact(id: &str, title: &str) -> pp_protocol::types::SessionArtifact {
        pp_protocol::types::SessionArtifact {
            id: id.into(),
            title: title.into(),
            r#type: "html".into(),
            kind: None,
            group: None,
            current: 1,
            versions: 1,
            version_list: Vec::new(),
            size: 128,
            updated_at: 1,
        }
    }

    #[inline(never)]
    fn a11y19_check_artifacts_trigger_narrow() {
        let mut st = inspector_state(InspectorTab::Files);
        let cid = st.app.active_session.expect("active session");
        st.app
            .rooms
            .get_mut(&cid)
            .unwrap()
            .artifacts
            .push(demo_artifact("art-1", "Chart"));
        st.app
            .rooms
            .get_mut(&cid)
            .unwrap()
            .artifacts
            .push(demo_artifact("art-2", "Notes"));
        st.inspector_pane.set_width(280.0);
        let rig = Rig::new(st, (1440.0, 900.0));
        let el = rig.live("insp-artifacts-trigger");
        assert_eq!(el.role, "button", "X-303: narrow `insp-artifacts-trigger` must be a button");
        assert!(el.focusable, "X-303: narrow `insp-artifacts-trigger` must be focusable");
        assert!(
            el.target[2] >= 24.0 && el.target[3] >= 24.0,
            "X-303: narrow `insp-artifacts-trigger` hit area {:?} must be >= 24x24 pt",
            el.target
        );
        let bad: Vec<String> = rig
            .rt
            .a11y_audit()
            .into_iter()
            .filter(|i| i.key.as_deref() == Some("insp-artifacts-trigger"))
            .map(|i| format!("{i:?}"))
            .collect();
        assert!(
            bad.is_empty(),
            "X-303: narrow `insp-artifacts-trigger` must have zero a11y audit issues, got {bad:#?}"
        );
    }

    #[inline(never)]
    fn a11y19_check_artifacts_trigger_activate(activate: Key) {
        let mut st = inspector_state(InspectorTab::Files);
        let cid = st.app.active_session.expect("active session");
        st.app.rooms.get_mut(&cid).unwrap().artifacts = vec![
            demo_artifact("art-1", "Chart"),
            demo_artifact("art-2", "Notes"),
        ];
        // Wide inspector so full labels ("Art 2") show.
        st.inspector_pane.set_width(720.0);
        let mut rig = Rig::new(st, (1680.0, 900.0));

        let el = rig.live("insp-artifacts-trigger");
        assert_eq!(el.role, "button", "X-303: `insp-artifacts-trigger` must have role button");
        assert!(el.focusable, "X-303: `insp-artifacts-trigger` must be a Tab stop");
        assert!(
            el.target[2] >= 24.0 && el.target[3] >= 24.0,
            "X-303: `insp-artifacts-trigger` hit area {:?} must be >= 24x24 pt",
            el.target
        );
        let acc = el.accessible_name.clone().unwrap_or_default();
        assert_eq!(
            acc, "Art 2, session artifacts",
            "X-303: `insp-artifacts-trigger` name must be \"Art 2, session artifacts\""
        );
        let bad: Vec<String> = rig
            .rt
            .a11y_audit()
            .into_iter()
            .filter(|i| i.key.as_deref() == Some("insp-artifacts-trigger"))
            .map(|i| format!("{i:?}"))
            .collect();
        assert!(
            bad.is_empty(),
            "X-303: `insp-artifacts-trigger` must have zero a11y audit issues, got {bad:#?}"
        );

        rig.tab_to(TABS[7].0, 400);
        rig.key(Key::Tab);
        assert_eq!(
            rig.focus().as_deref(),
            Some("insp-artifacts-trigger"),
            "X-303: Tab after the last inspector tab must land on `insp-artifacts-trigger`"
        );
        rig.key(activate.clone());
        assert_eq!(
            rig.rt.state.app.active_modal,
            Some(pp_state::ActiveModal::Artifacts),
            "X-303: {activate:?} on `insp-artifacts-trigger` with 2 artifacts must open Artifacts modal"
        );
    }

    #[test]
    fn a11y19_x303_artifacts_trigger_named_and_tab_stop() {
        a11y19_check_artifacts_trigger_activate(Key::Enter);
        a11y19_check_artifacts_trigger_activate(Key::Text(" ".into()));
        a11y19_check_artifacts_trigger_narrow();
    }
}
