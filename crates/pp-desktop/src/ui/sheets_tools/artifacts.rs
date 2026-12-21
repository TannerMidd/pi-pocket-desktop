use std::collections::HashMap;

use pp_protocol::types::{ArtifactOverviewEntry, ConversationId, SessionListItem};
use pp_state::{AppAction, folder_color_hex, format_bytes, paths::short_path};
use rune::{El, ScrollSpec, col, el, row, text};
use rune_kit::Kit;

use crate::app_state::{ArtifactConfirmation, ArtifactMutation, DesktopState, Overlay};
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketScrollBar, PocketTokens, color_u32};
use crate::ui::icons;
use crate::ui::sheets_settings::widgets::sheet_button;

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
        .px(28.0)
        .py(14.0)
        .gap(12.0)
        .items_center()
        .justify_between()
        .fill(t.card)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(
            text("Generated HTML, Markdown, and SVG artifacts")
                .font(k.ty.small)
                .color(t.muted)
                .grow(1.0)
                .min_w(0.0)
                .flow(),
        )
        .child(sheet_button(
            row()
                .key("art-refresh-btn")
                .min_h(38.0)
                .px(14.0)
                .py(5.0)
                .gap(5.0)
                .items_center()
                .radius(t.r_control)
                .fill(t.card)
                .border(1.0, t.hair_strong)
                .hover_fill(k.c.hover)
                .child(icons::svg(&icons::RELOAD, 13.5, t.muted).a11y_hidden())
                .child(text("Refresh").font(k.ty.small_medium).color(t.text)),
            "Refresh",
            false,
            k,
            |st| {
                st.dispatch(AppAction::LoadArtifacts);
            },
        ));

    let mut list_inner = col().key("art-list-inner").w_full().padding(28.0).gap(18.0);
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
        let groups = group_artifacts_by_session(&s.app.artifacts, &s.app.sessions);
        for group in groups {
            let can_delete = crate::ui::overlays_parity::can_delete_artifact(s, group.session);
            list_inner = list_inner.child(render_session_group(&group, home, can_delete, k, &t));
        }
    }

    let scroll_list = col()
        .key("art-list-scroll")
        .w_full()
        .h(540.0)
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
        .px(16.0)
        .py(12.0)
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

    let design = k.ext::<pp_design::DesignTokens>();
    let mut rows_col = col()
        .key(format!("art-group-rows-{}", group.session))
        .w_full()
        .px(design.space.sx(12.0))
        .py(design.space.sy(12.0))
        .gap(design.space.sy(12.0));
    for (idx, art) in group.entries.iter().enumerate() {
        rows_col = rows_col.child(render_artifact_row(idx, art, can_delete, k, t));
    }

    pp_design::Card::new()
        .key(format!("art-group-{}", group.session))
        .flush()
        .build(pp_design::Ds::new(k, &design), group_header)
        .clip_rounded(design.radius.card)
        .child(rows_col)
}

fn open_artifact_overview_in_viewer(st: &mut DesktopState, art: &ArtifactOverviewEntry) {
    crate::ui::overlays_parity::open_artifact_in_viewer(
        st,
        art.session,
        art.id.clone(),
        art.title.clone(),
        art.kind_type.clone(),
        art.current,
        art.versions,
    );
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
    let view_btn = sheet_button(
        row()
            .key(format!("art-view-{sess_id}-{idx}-{}", art.id))
            .min_w(24.0)
            .min_h(38.0)
            .px(11.0)
            .py(5.0)
            .gap(5.0)
            .items_center()
            .justify_center()
            .radius(t.r_control)
            .fill(t.brand_fill)
            .hover_fill(t.brand_fill_hover)
            .child(text("View").font(k.ty.small_medium).color(t.brand_fill_ink))
            .child(icons::svg(&icons::ARROW_UP_RIGHT, 13.0, t.brand_fill_ink).a11y_hidden()),
        "View",
        false,
        k,
        move |st: &mut DesktopState| {
            open_artifact_overview_in_viewer(st, &art_for_view);
        },
    );

    let open_btn = secondary_icon_button(
        format!("art-open-{sess_id}-{idx}-{}", art.id),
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

    let target = ArtifactConfirmation {
        conv_id: sess_id,
        artifact_id: art.id.clone(),
        title: title.to_owned(),
        mutation: ArtifactMutation::Delete {
            versions: ver_total,
            from_list: true,
        },
    };
    let del_btn = danger_icon_button(
        format!("art-del-{sess_id}-{idx}-{}", art.id),
        &icons::TRASH,
        13.0,
        "Delete",
        k,
        t,
        move |st| {
            st.open_overlay(Overlay::ArtifactConfirm(target.clone()));
        },
    );

    let row_body_desc = format!("{kind_label} · {version_size}");
    let row_body = sheet_button(
        col()
            .key(format!("art-body-{sess_id}-{idx}-{}", art.id))
            .grow(1.0)
            .min_w(0.0)
            .min_h(42.0)
            .gap(4.0)
            .radius(t.r_row)
            .child(
                row()
                    .w_full()
                    .gap(6.0)
                    .items_center()
                    .child(badge_pill(kind_label, kind_fg, kind_bg, k, t).a11y_hidden())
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
                    .truncate()
                    .a11y_hidden(),
            ),
        title,
        false,
        k,
        move |st: &mut DesktopState| {
            open_artifact_overview_in_viewer(st, &art_for_row);
        },
    )
    .description(row_body_desc);

    let design = k.ext::<pp_design::DesignTokens>();
    row()
        .key(format!("art-row-{sess_id}-{idx}-{}", art.id))
        .w_full()
        .px(design.space.sx(14.0))
        .py(design.space.sy(12.0))
        .gap(design.space.sx(10.0))
        .items_center()
        .radius(design.radius.card)
        .motion(design.motion.control_spring())
        .fill(t.well.alpha(0.45))
        .border(1.0, t.hair)
        .hover_fill(t.card_raised)
        .child(row_body)
        .child(
            row()
                .gap(6.0)
                .items_center()
                .child(view_btn)
                .child(open_btn)
                .children(can_delete.then_some(del_btn)),
        )
}

#[cfg(test)]
mod a11y19_tests {
    use pp_state::{ActiveModal, AppAction, ConnectionStatus, InspectorTab};
    use rune::{A11yAuditRule, Color, Env, Key, KeyEvent, Mods, PaintCommand, Runtime};
    use tokio::sync::mpsc::unbounded_channel;

    use crate::app_state::DesktopState;
    use crate::theme_kit::build_kit_cached_for_state;
    use crate::worker::BackendCommand;

    const VIEW: (f32, f32) = (1280.0, 800.0);

    fn base_state() -> (
        DesktopState,
        tokio::sync::mpsc::UnboundedReceiver<BackendCommand>,
    ) {
        let (tx, rx) = unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.app.server_url = "https://pocket.example.test".into();
        st.app.connection = ConnectionStatus::Connected {
            url: st.app.server_url.clone(),
        };
        st.app.user.id = "u-me".into();
        st.app.user.role = "owner".into();
        (st, rx)
    }

    fn settle(rt: &mut Runtime<DesktopState>, clock: &mut f64) {
        for _ in 0..4 {
            *clock += 0.25;
            rt.frame(*clock);
        }
    }

    fn press_key(rt: &mut Runtime<DesktopState>, key: Key, clock: &mut f64) {
        rt.key(KeyEvent {
            key,
            mods: Mods::NONE,
        });
        *clock += 0.25;
        rt.frame(*clock);
    }

    fn color_close(a: Color, b: Color) -> bool {
        (a.r - b.r).abs() < 0.02
            && (a.g - b.g).abs() < 0.02
            && (a.b - b.b).abs() < 0.02
            && (a.a - b.a).abs() < 0.02
    }

    fn has_kit_focus_ring(rt: &mut Runtime<DesktopState>, clock: f64, ring_color: Color) -> bool {
        let snap = rt.frame_snapshot(clock);
        snap.snapshot.commands.iter().any(|cmd| {
            matches!(
                cmd,
                PaintCommand::Outline {
                    width,
                    offset,
                    color,
                    ..
                } if (*width - 2.0).abs() < 0.05
                    && (*offset - 2.0).abs() < 0.05
                    && color_close(*color, ring_color)
            )
        })
    }

    fn tab_to(rt: &mut Runtime<DesktopState>, target: &str, clock: &mut f64, ring_color: Color) {
        let mut reached = false;
        for _ in 0..64 {
            press_key(rt, Key::Tab, clock);
            if rt.presented_focus_key() == Some(target) {
                reached = true;
                break;
            }
        }
        assert!(
            reached,
            "X-308: Tab must reach `{target}`; last focused = {:?}",
            rt.presented_focus_key()
        );
        *clock += 0.25;
        assert!(
            has_kit_focus_ring(rt, *clock, ring_color),
            "X-308: focused `{target}` must paint the kit focus ring"
        );
    }

    fn assert_button_24pt(rt: &Runtime<DesktopState>, key: &str, expected_prefix: &str) {
        let el = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("X-308: missing live element `{key}`"));
        assert_eq!(el.role, "button", "X-308: `{key}` must expose role button");
        assert!(el.focusable, "X-308: `{key}` must be a Tab stop");
        assert!(
            el.target[2] >= 24.0 && el.target[3] >= 24.0,
            "X-308: `{key}` hit target must be >= 24x24 pt, got {}x{}",
            el.target[2],
            el.target[3]
        );
        let name = el.accessible_name.or(el.label).unwrap_or_default();
        assert!(
            name.starts_with(expected_prefix),
            "X-308: `{key}` name {name:?} must start with {expected_prefix:?}"
        );
        let bad: Vec<String> = rt
            .a11y_audit()
            .into_iter()
            .filter(|i| {
                i.key.as_deref() == Some(key)
                    && matches!(
                        i.rule,
                        A11yAuditRule::UnnamedControl
                            | A11yAuditRule::LabelInNameMismatch
                            | A11yAuditRule::SmallTarget
                            | A11yAuditRule::FocusRoleMismatch
                    )
            })
            .map(|i| format!("{i:?}"))
            .collect();
        assert!(
            bad.is_empty(),
            "X-308: `{key}` must have zero a11y audit issues, got {bad:#?}"
        );
    }

    #[inline(never)]
    fn check_new_session_fav_dirs() {
        let (mut st, _rx) = base_state();
        st.app.active_modal = Some(ActiveModal::NewSession);
        let mut rt = Runtime::new(st, crate::ui::render_root, VIEW, Env::new(true, 1.0));
        let mut clock = 0.0;
        settle(&mut rt, &mut clock);

        let favs = rt.state.app.folder_favorites.clone();
        assert!(!favs.is_empty(), "X-308: demo NewSession must have folder_favorites");
        for fav in &favs {
            let pick_key = format!("fav-dir-pick-{fav}");
            let rm_key = format!("fav-dir-rm-{fav}");
            for key in [&pick_key, &rm_key] {
                let el = rt
                    .elements()
                    .into_iter()
                    .find(|e| !e.exiting && e.key.as_deref() == Some(key.as_str()))
                    .unwrap_or_else(|| panic!("X-308: missing `{key}`"));
                assert_eq!(el.role, "button", "X-308: `{key}` must be a button");
                assert!(el.focusable, "X-308: `{key}` must be focusable");
                assert!(
                    el.target[2] >= 24.0 && el.target[3] >= 24.0,
                    "X-308: `{key}` hit target must be >= 24x24 pt, got {}x{}",
                    el.target[2],
                    el.target[3]
                );
                let bad: Vec<String> = rt
                    .a11y_audit()
                    .into_iter()
                    .filter(|i| i.key.as_deref() == Some(key.as_str()))
                    .map(|i| format!("{i:?}"))
                    .collect();
                assert!(
                    bad.is_empty(),
                    "X-308: `{key}` must have zero a11y audit issues, got {bad:#?}"
                );
            }
        }
    }

    #[inline(never)]
    fn check_inspector_files_dirs() {
        let (mut st, _rx) = base_state();
        st.open_inspector(InspectorTab::Files);
        let mut rt = Runtime::new(st, crate::ui::render_root, VIEW, Env::new(true, 1.0));
        let mut clock = 0.0;
        settle(&mut rt, &mut clock);

        let dirs: Vec<_> = rt
            .elements()
            .into_iter()
            .filter(|e| {
                !e.exiting
                    && e.key
                        .as_deref()
                        .is_some_and(|k| k.starts_with("files-dir-") && !k.starts_with("files-dir-dot-"))
            })
            .collect();
        assert!(!dirs.is_empty(), "X-308: InspectorFiles must render at least one `files-dir-*`");
        for dir in &dirs {
            let key = dir.key.as_deref().unwrap_or("");
            assert!(
                dir.target[2] >= 24.0 && dir.target[3] >= 24.0,
                "X-308: `{key}` hit target must be >= 24x24 pt, got {}x{}",
                dir.target[2],
                dir.target[3]
            );
            let bad: Vec<String> = rt
                .a11y_audit()
                .into_iter()
                .filter(|i| i.key.as_deref() == Some(key))
                .map(|i| format!("{i:?}"))
                .collect();
            assert!(
                bad.is_empty(),
                "X-308: `{key}` must have zero a11y audit issues, got {bad:#?}"
            );
        }
    }

    #[inline(never)]
    fn check_artifacts_refresh_btn() {
        let (mut st, mut rx) = base_state();
        let ring_color = build_kit_cached_for_state(&st).c.border_focus;
        st.app.active_modal = Some(ActiveModal::Artifacts);
        let mut rt = Runtime::new(st, crate::ui::render_root, VIEW, Env::new(true, 1.0));
        let mut clock = 0.0;
        settle(&mut rt, &mut clock);
        while rx.try_recv().is_ok() {}

        assert_button_24pt(&rt, "art-refresh-btn", "Refresh");
        tab_to(&mut rt, "art-refresh-btn", &mut clock, ring_color);
        press_key(&mut rt, Key::Enter, &mut clock);
        assert!(
            matches!(rx.try_recv(), Ok(BackendCommand::App(AppAction::LoadArtifacts))),
            "X-308: Return on `art-refresh-btn` must dispatch LoadArtifacts"
        );
        press_key(&mut rt, Key::Text(" ".into()), &mut clock);
        assert!(
            matches!(rx.try_recv(), Ok(BackendCommand::App(AppAction::LoadArtifacts))),
            "X-308: Space on `art-refresh-btn` must dispatch LoadArtifacts"
        );
    }

    #[inline(never)]
    fn check_pi_sessions_search_btn() {
        let (mut st, mut rx) = base_state();
        let ring_color = build_kit_cached_for_state(&st).c.border_focus;
        st.app.active_modal = Some(ActiveModal::PiSessions);
        let mut rt = Runtime::new(st, crate::ui::render_root, VIEW, Env::new(true, 1.0));
        let mut clock = 0.0;
        settle(&mut rt, &mut clock);
        while rx.try_recv().is_ok() {}

        assert_button_24pt(&rt, "pi-sess-search-btn", "Search");
        tab_to(&mut rt, "pi-sess-search-btn", &mut clock, ring_color);
        press_key(&mut rt, Key::Enter, &mut clock);
        assert!(
            matches!(rx.try_recv(), Ok(BackendCommand::App(AppAction::LoadPiSessions(_)))),
            "X-308: Return on `pi-sess-search-btn` must dispatch LoadPiSessions"
        );
        press_key(&mut rt, Key::Text(" ".into()), &mut clock);
        assert!(
            matches!(rx.try_recv(), Ok(BackendCommand::App(AppAction::LoadPiSessions(_)))),
            "X-308: Space on `pi-sess-search-btn` must dispatch LoadPiSessions"
        );
    }

    #[test]
    fn a11y19_x308_folder_files_artifacts_pi_cli_controls() {
        check_new_session_fav_dirs();
        check_inspector_files_dirs();
        check_artifacts_refresh_btn();
        check_pi_sessions_search_btn();
    }
}

#[cfg(test)]
mod a11y22_tests {
    use pp_protocol::types::{ArtifactOverviewEntry, PiCliSessionItem};
    use pp_state::{ActiveModal, AppAction, ConnectionStatus, InspectorTab};
    use rune::{A11yAuditRule, Color, Env, Key, KeyEvent, Mods, PaintCommand, Runtime};
    use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};

    use crate::app_state::{DesktopState, Overlay};
    use crate::text_flow::check::assert_no_horizontal_overflow;
    use crate::theme_kit::build_kit_cached_for_state;
    use crate::worker::BackendCommand;

    const VIEW: (f32, f32) = (1280.0, 800.0);

    fn base_state() -> (DesktopState, UnboundedReceiver<BackendCommand>) {
        let (tx, rx) = unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.app.server_url = "https://pocket.example.test".into();
        st.app.connection = ConnectionStatus::Connected {
            url: st.app.server_url.clone(),
        };
        st.app.server_meta.pocket_version = Some("0.30.0".into());
        st.app.user.id = "u-me".into();
        st.app.user.role = "owner".into();
        (st, rx)
    }

    fn settle(rt: &mut Runtime<DesktopState>, clock: &mut f64) {
        for _ in 0..4 {
            *clock += 0.25;
            rt.frame(*clock);
        }
    }

    fn press_key(rt: &mut Runtime<DesktopState>, key: Key, clock: &mut f64) {
        rt.key(KeyEvent {
            key,
            mods: Mods::NONE,
        });
        *clock += 0.25;
        rt.frame(*clock);
    }

    fn color_close(a: Color, b: Color) -> bool {
        (a.r - b.r).abs() < 0.02
            && (a.g - b.g).abs() < 0.02
            && (a.b - b.b).abs() < 0.02
            && (a.a - b.a).abs() < 0.02
    }

    fn has_kit_focus_ring(rt: &mut Runtime<DesktopState>, clock: f64, ring_color: Color) -> bool {
        let snap = rt.frame_snapshot(clock);
        snap.snapshot.commands.iter().any(|cmd| {
            matches!(
                cmd,
                PaintCommand::Outline {
                    width,
                    offset,
                    color,
                    ..
                } if (*width - 2.0).abs() < 0.05
                    && (*offset - 2.0).abs() < 0.05
                    && color_close(*color, ring_color)
            )
        })
    }

    fn tab_to(rt: &mut Runtime<DesktopState>, target: &str, clock: &mut f64, ring_color: Color) {
        let mut reached = false;
        for _ in 0..96 {
            press_key(rt, Key::Tab, clock);
            if rt.presented_focus_key() == Some(target) {
                reached = true;
                break;
            }
        }
        assert!(
            reached,
            "X-316: Tab must reach `{target}`; last focused = {:?}",
            rt.presented_focus_key()
        );
        *clock += 0.25;
        assert!(
            has_kit_focus_ring(rt, *clock, ring_color),
            "X-316: focused `{target}` must paint the kit focus ring"
        );
    }

    fn assert_button_24pt(rt: &Runtime<DesktopState>, key: &str, expected_prefix: &str) {
        let el = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("X-316: missing live element `{key}`"));
        assert_eq!(el.role, "button", "X-316: `{key}` must expose role button");
        assert!(el.focusable, "X-316: `{key}` must be a Tab stop");
        assert!(
            el.target[2] >= 24.0 && el.target[3] >= 24.0,
            "X-316: `{key}` hit target must be >= 24x24 pt, got {}x{}",
            el.target[2],
            el.target[3]
        );
        let name = el.accessible_name.or(el.label).unwrap_or_default();
        assert!(
            name.starts_with(expected_prefix),
            "X-316: `{key}` name {name:?} must start with {expected_prefix:?}"
        );
        let bad: Vec<String> = rt
            .a11y_audit()
            .into_iter()
            .filter(|i| {
                i.key.as_deref() == Some(key)
                    && matches!(
                        i.rule,
                        A11yAuditRule::UnnamedControl
                            | A11yAuditRule::LabelInNameMismatch
                            | A11yAuditRule::SmallTarget
                            | A11yAuditRule::FocusRoleMismatch
                    )
            })
            .map(|i| format!("{i:?}"))
            .collect();
        assert!(
            bad.is_empty(),
            "X-316: `{key}` must have zero a11y audit issues, got {bad:#?}"
        );
    }

    fn sample_artifact(cid: u64) -> ArtifactOverviewEntry {
        ArtifactOverviewEntry {
            session: cid,
            session_title: "Demo session".into(),
            id: "art1".into(),
            title: "Architecture Diagram".into(),
            kind_type: "html".into(),
            current: 2,
            versions: 2,
            size: 2048,
            updated_at: 1_765_970_000_000,
        }
    }

    #[inline(never)]
    fn check_artifact_row_buttons_and_delete() {
        let (mut st, mut rx) = base_state();
        let cid = st.app.sessions.first().map_or(101, |s| s.id);
        st.app.artifacts = vec![sample_artifact(cid)];
        st.app.active_modal = Some(ActiveModal::Artifacts);
        let ring_color = build_kit_cached_for_state(&st).c.border_focus;

        let mut rt = Runtime::new(st, crate::ui::render_root, VIEW, Env::new(true, 1.0));
        let mut clock = 0.0;
        settle(&mut rt, &mut clock);
        while rx.try_recv().is_ok() {}

        let body_key = format!("art-body-{cid}-0-art1");
        let view_key = format!("art-view-{cid}-0-art1");
        let open_key = format!("art-open-{cid}-0-art1");
        let del_key = format!("art-del-{cid}-0-art1");
        let row_key = format!("art-row-{cid}-0-art1");

        assert_button_24pt(&rt, &body_key, "Architecture Diagram");
        assert_button_24pt(&rt, &view_key, "View");
        assert_button_24pt(&rt, &open_key, "Session");
        assert_button_24pt(&rt, &del_key, "Delete");

        // No raw non-focusable buttons inside the artifact row.
        let all = rt.elements();
        let row_idx = all
            .iter()
            .position(|e| !e.exiting && e.key.as_deref() == Some(row_key.as_str()))
            .expect("artifact row rendered");
        let raw_in_row: Vec<_> = all
            .iter()
            .enumerate()
            .filter(|(idx, e)| {
                if e.exiting || e.disabled || e.inert || e.focusable || e.role != "button" {
                    return false;
                }
                let mut cur = Some(*idx);
                while let Some(i) = cur {
                    if i == row_idx {
                        return true;
                    }
                    cur = all[i].parent;
                }
                false
            })
            .map(|(_, e)| (e.key.clone(), e.path.clone()))
            .collect();
        assert!(
            raw_in_row.is_empty(),
            "X-316: artifact row must have no raw non-focusable buttons, got {raw_in_row:?}"
        );

        assert_no_horizontal_overflow(&rt, "art-", "A11Y-22 artifacts modal");

        tab_to(&mut rt, &del_key, &mut clock, ring_color);
        press_key(&mut rt, Key::Enter, &mut clock);
        settle(&mut rt, &mut clock);
        assert!(matches!(
            rt.state.overlay,
            Some(Overlay::ArtifactConfirm(_))
        ));
        while let Ok(cmd) = rx.try_recv() {
            assert!(!matches!(
                cmd,
                BackendCommand::App(AppAction::DeleteArtifact { .. })
            ));
        }
        assert_button_24pt(&rt, "artifact-cancel", "Cancel");
        assert_button_24pt(&rt, "artifact-confirm", "Delete");
        tab_to(&mut rt, "artifact-confirm", &mut clock, ring_color);
        press_key(&mut rt, Key::Enter, &mut clock);
        let mut saw_delete = false;
        while let Ok(cmd) = rx.try_recv() {
            if matches!(
                cmd,
                BackendCommand::App(AppAction::DeleteArtifact { id, ref artifact_id })
                    if id == cid && artifact_id == "art1"
            ) {
                saw_delete = true;
            }
        }
        assert!(
            saw_delete,
            "X-316: Return on the confirmation must dispatch DeleteArtifact"
        );
    }

    #[inline(never)]
    fn check_artifact_body_and_view_activate() {
        let (mut st, _rx) = base_state();
        let cid = st.app.sessions.first().map_or(101, |s| s.id);
        st.app.artifacts = vec![sample_artifact(cid)];
        st.app.active_modal = Some(ActiveModal::Artifacts);
        let ring_color = build_kit_cached_for_state(&st).c.border_focus;

        let mut rt = Runtime::new(st, crate::ui::render_root, VIEW, Env::new(true, 1.0));
        let mut clock = 0.0;
        settle(&mut rt, &mut clock);

        let body_key = format!("art-body-{cid}-0-art1");
        tab_to(&mut rt, &body_key, &mut clock, ring_color);
        press_key(&mut rt, Key::Enter, &mut clock);
        assert_eq!(
            rt.state.overlay,
            Some(Overlay::ArtifactViewer),
            "X-316: Return on `{body_key}` must open ArtifactViewer"
        );
        assert!(rt.state.artifact_viewer.is_some());

        // Re-open Artifacts modal and verify View opens via Space.
        rt.update(|s, _| {
            s.overlay = None;
            s.artifact_viewer = None;
            s.app.active_modal = Some(ActiveModal::Artifacts);
        });
        settle(&mut rt, &mut clock);

        let view_key = format!("art-view-{cid}-0-art1");
        tab_to(&mut rt, &view_key, &mut clock, ring_color);
        press_key(&mut rt, Key::Text(" ".into()), &mut clock);
        assert_eq!(
            rt.state.overlay,
            Some(Overlay::ArtifactViewer),
            "X-316: Space on `{view_key}` must open ArtifactViewer"
        );

        // Re-open Artifacts modal and verify Session button closes modal and selects session.
        rt.update(|s, _| {
            s.overlay = None;
            s.artifact_viewer = None;
            s.app.active_session = None;
            s.app.active_modal = Some(ActiveModal::Artifacts);
        });
        settle(&mut rt, &mut clock);

        let open_key = format!("art-open-{cid}-0-art1");
        tab_to(&mut rt, &open_key, &mut clock, ring_color);
        press_key(&mut rt, Key::Enter, &mut clock);
        assert!(
            rt.state.app.active_modal.is_none(),
            "X-316: Return on `{open_key}` must close Artifacts modal"
        );
        assert_eq!(
            rt.state.app.active_session,
            Some(cid),
            "X-316: Return on `{open_key}` must select session {cid}"
        );
    }

    #[inline(never)]
    fn check_pi_cli_import_row_keyboard() {
        let (mut st, mut rx) = base_state();
        st.app.pi_sessions = vec![PiCliSessionItem {
            path: "/tmp/pi-sessions/demo.jsonl".into(),
            title: "Refactor parser".into(),
            cwd: "/tmp/repo".into(),
            modified: 1_765_970_000_000,
            messages: 14,
        }];
        st.app.active_modal = Some(ActiveModal::PiSessions);
        let ring_color = build_kit_cached_for_state(&st).c.border_focus;

        let mut rt = Runtime::new(st, crate::ui::render_root, VIEW, Env::new(true, 1.0));
        let mut clock = 0.0;
        settle(&mut rt, &mut clock);
        while rx.try_recv().is_ok() {}

        assert_button_24pt(&rt, "pi-sess-import-0", "Import & Continue");
        assert_no_horizontal_overflow(&rt, "pi-sess-", "A11Y-22 pi sessions modal");

        tab_to(&mut rt, "pi-sess-import-0", &mut clock, ring_color);
        press_key(&mut rt, Key::Enter, &mut clock);
        assert!(
            rt.state.app.active_modal.is_none(),
            "X-316: Return on `pi-sess-import-0` must close the Pi Sessions modal"
        );
        let mut saw_import = false;
        while let Ok(cmd) = rx.try_recv() {
            if matches!(
                cmd,
                BackendCommand::App(AppAction::ContinuePiSession(ref path))
                    if path == "/tmp/pi-sessions/demo.jsonl"
            ) {
                saw_import = true;
            }
        }
        assert!(
            saw_import,
            "X-316: Return on `pi-sess-import-0` must dispatch ContinuePiSession"
        );
    }

    #[inline(never)]
    fn check_browser_sheet_buttons_keyboard() {
        let (mut st, mut rx) = base_state();
        let cid = st.app.sessions.first().map_or(101, |s| s.id);
        st.open_inspector(InspectorTab::Browser);
        let ring_color = build_kit_cached_for_state(&st).c.border_focus;

        let mut rt = Runtime::new(st, crate::ui::render_root, VIEW, Env::new(true, 1.0));
        let mut clock = 0.0;
        settle(&mut rt, &mut clock);
        while rx.try_recv().is_ok() {}

        assert_button_24pt(&rt, "browser-sync", "Sync");
        assert_button_24pt(&rt, "browser-go-btn", "Go");
        assert_button_24pt(&rt, "browser-key-enter", "Enter");

        tab_to(&mut rt, "browser-sync", &mut clock, ring_color);
        press_key(&mut rt, Key::Enter, &mut clock);
        let mut saw_load = false;
        while let Ok(cmd) = rx.try_recv() {
            if matches!(cmd, BackendCommand::App(AppAction::LoadBrowser(id)) if id == cid) {
                saw_load = true;
            }
        }
        assert!(
            saw_load,
            "X-316: Return on `browser-sync` must dispatch LoadBrowser"
        );
    }

    #[test]
    fn a11y22_x316_tool_sheet_buttons_are_named_tab_stops() {
        check_artifact_row_buttons_and_delete();
        check_artifact_body_and_view_activate();
        check_pi_cli_import_row_keyboard();
        check_browser_sheet_buttons_keyboard();
    }
}
