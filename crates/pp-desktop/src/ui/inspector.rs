use pp_protocol::types::{
    BranchStatus, ChangedFile, ClientBlock, ClientEntry, ConversationId, FileViewResponse,
    PinItem, PresencePerson, SessionArtifact, SessionListItem, SubagentBoardEntry, SubagentSummary,
};
use pp_state::{AppAction, InspectorTab, PeopleTab, RoomState};
use rune::{
    Color, Cursor, El, Icon, ScrollSpec, Span, SurfaceFit, TextStyle, Tx, col, el, rich, row, text,
};
use rune_kit::diff::DiffView;
use rune_kit::syntax::{Highlighter, SyntaxTheme, lang_for_path};
use rune_kit::{Kit, ScrollBar, TextArea, TextInput};

use crate::app_state::{ArtifactViewerState, DesktopState, Overlay, WorkspaceBoard};
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;
use crate::worker::BackendCommand;

/// Renders the docked right-hand inspector window (`Files`, `Changes`, `People`, `Peeks`,
/// `Subagents` / `Running`, `Browser`, `PiP`, `Design`).
pub fn render_inspector(s: &DesktopState, k: &Kit) -> El {
    let t = k.ext::<PocketTokens>();
    let room = s.app.active_room();
    let theme_key = s.theme_memo_key();

    let header_room_sig = room.map(|r| {
        let running_subagents = r
            .subagents
            .iter()
            .filter(|sub| matches!(sub.derived_state(), "working" | "waiting" | "running"))
            .count();
        (
            r.header.id,
            RoomState::changed_files_count(r),
            online_presence_count(r),
            r.artifacts.len(),
            running_subagents,
        )
    });
    let header_ver = (
        s.app.inspector as u8,
        s.app.sessions_rev,
        header_room_sig,
        theme_key,
    );
    let header = rune::memo("inspector-header-memo", header_ver, || {
        render_inspector_header(s, room, k, &t)
    });
    let body = match s.app.inspector {
        InspectorTab::Files => render_files_tab(s, room, k, &t),
        InspectorTab::Changes => render_changes_tab(s, room, k, &t),
        InspectorTab::People => render_people_tab(s, room, k, &t),
        InspectorTab::Peeks => render_peeks_tab(s, k, &t),
        InspectorTab::Subagents | InspectorTab::Running => render_subagents_tab(s, room, k, &t),
        InspectorTab::Browser => {
            if let Some(r) = room {
                crate::ui::sheets_tools::render_browser_inspector(s, r, k)
            } else {
                col()
                    .key("browser-no-room")
                    .grow(1.0)
                    .min_h(0.0)
                    .center()
                    .child(
                        text("Open a session to use Browser panel")
                            .font(k.ty.small)
                            .color(t.muted),
                    )
            }
        }
        InspectorTab::Pip => crate::ui::sheets_tools::render_pip_inspector(s, k),
        InspectorTab::Design => crate::ui::design::render_design_studio(s, k),
        InspectorTab::None => col().grow(1.0).min_h(0.0),
    };

    col()
        .key("inspector-window")
        .w_full()
        .h_full()
        .min_h(0.0)
        .fill(t.panel)
        .radius(t.r_window)
        .border(1.0, t.window_border)
        .clip_rounded(t.r_window)
        .child(header)
        .child(body)
}

fn render_inspector_header(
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

fn open_session_artifact_viewer(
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

fn online_presence_count(room: &RoomState) -> usize {
    if !room.presence.is_empty() {
        room.presence
            .iter()
            .filter(|p| !p.away.unwrap_or(false))
            .count()
    } else {
        room.viewers.len()
    }
}

fn is_image_path(path: &str) -> bool {
    let ext = path
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    matches!(
        ext.as_str(),
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "svg" | "bmp" | "ico" | "avif"
    )
}

fn insert_at_path_into_composer(st: &mut DesktopState, path: &str) {
    let mention = format!("@{path}");
    let cur = st.composer_edit.text.clone();
    let updated = if cur.is_empty() {
        format!("{mention} ")
    } else if cur.ends_with(char::is_whitespace) {
        format!("{cur}{mention} ")
    } else {
        format!("{cur} {mention} ")
    };
    st.composer_edit.replace_text(&updated);
    st.app
        .push_notice("info", format!("Attached {mention} to composer"));
}

// ---------------------------------------------------------------------------
// Files Tab
// ---------------------------------------------------------------------------

const MAX_SHOWN_FILES: usize = 50;
const FILE_PREVIEW_MAX_LINES: usize = 350;
const FILE_PREVIEW_MAX_BYTES: usize = 24 * 1024;

fn truncate_preview_code(code: &str) -> (&str, bool) {
    let mut byte_end = code.len();
    let mut truncated = false;

    if code.len() > FILE_PREVIEW_MAX_BYTES {
        let mut cut = FILE_PREVIEW_MAX_BYTES;
        while cut > 0 && !code.is_char_boundary(cut) {
            cut -= 1;
        }
        if let Some(nl) = code[..cut].rfind('\n') {
            byte_end = nl;
        } else {
            byte_end = cut;
        }
        truncated = true;
    }

    let slice = &code[..byte_end];
    let mut line_count = 0usize;
    for (idx, b) in slice.bytes().enumerate() {
        if b == b'\n' {
            line_count += 1;
            if line_count >= FILE_PREVIEW_MAX_LINES {
                if idx + 1 < code.len() {
                    return (&code[..idx], true);
                }
                break;
            }
        }
    }

    (slice, truncated)
}

fn render_files_tab(
    s: &DesktopState,
    room: Option<&RoomState>,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let Some(room) = room else {
        return empty_state(
            "No active session",
            "Select a session to browse workspace files.",
            k,
            t,
        );
    };
    let cid = room.header.id;
    let theme_key = s.theme_memo_key();

    let filter_input = TextInput::new(&s.file_filter_edit)
        .placeholder("Filter files…")
        .width(None)
        .on_edit(|st: &mut DesktopState| &mut st.file_filter_edit)
        .build(k);

    let refresh_btn =
        icon_small_button(&icons::RELOAD, "Refresh", k, t, move |st: &mut DesktopState| {
            st.dispatch(AppAction::LoadFiles(cid));
        });

    let toolbar = row()
        .key("files-toolbar")
        .w_full()
        .px(10.0)
        .py(8.0)
        .gap(8.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(el().grow(1.0).min_w(0.0).child(filter_input))
        .child(refresh_btn);

    let needle = s.file_filter_edit.text.trim().to_ascii_lowercase();
    let has_preview = room.selected_file_view.is_some();

    let list_inner = rune::memo(
        "files-list-memo",
        (
            cid,
            room.files.len(),
            room.files.first().map(String::as_str),
            room.files.last().map(String::as_str),
            room.selected_file_path.as_deref(),
            needle.as_str(),
            room.artifacts.len(),
            theme_key,
        ),
        || {
            let filtered: Vec<&String> = room
                .files
                .iter()
                .filter(|path| needle.is_empty() || path.to_ascii_lowercase().contains(&needle))
                .collect();

            let mut list_col = col().w_full().padding(6.0).gap(2.0);

            // Session Artifacts quick-open strip
            if !room.artifacts.is_empty() {
                let mut art_sec = col()
                    .key("files-session-artifacts")
                    .w_full()
                    .pb(6.0)
                    .gap(4.0)
                    .child(
                        row()
                            .w_full()
                            .px(6.0)
                            .py(2.0)
                            .items_center()
                            .justify_between()
                            .child(
                                row()
                                    .gap(5.0)
                                    .items_center()
                                    .child(icons::svg(&icons::ARTIFACT, 12.0, t.faint))
                                    .child(
                                        text(format!("SESSION ARTIFACTS ({})", room.artifacts.len()))
                                            .font(k.ty.small_medium)
                                            .color(t.faint),
                                    ),
                            )
                            .child(
                                row()
                                    .key("files-all-artifacts")
                                    .px(6.0)
                                    .py(2.0)
                                    .gap(3.0)
                                    .items_center()
                                    .radius(t.r_row)
                                    .hover_fill(k.c.hover)
                                    .cursor(Cursor::Pointer)
                                    .hit()
                                    .on_press(|st: &mut DesktopState| {
                                        st.run_named_action("artifacts");
                                    })
                                    .child(text("All").font(k.ty.small_medium).color(t.link))
                                    .child(icons::svg(&icons::ARROW_RIGHT, 11.5, t.link)),
                            ),
                    );

                for (idx, art) in room.artifacts.iter().enumerate() {
                    let art_clone = art.clone();
                    let title = if art.title.trim().is_empty() {
                        art.id.as_str()
                    } else {
                        art.title.as_str()
                    };
                    let kind_str = if art.r#type.is_empty() {
                        "artifact"
                    } else {
                        art.r#type.as_str()
                    };
                    art_sec = art_sec.child(
                        row()
                            .key(format!("file-tab-art-{idx}-{}", art.id))
                            .w_full()
                            .px(8.0)
                            .py(5.0)
                            .gap(6.0)
                            .items_center()
                            .radius(t.r_row)
                            .fill(t.card)
                            .border(1.0, t.hair)
                            .hover_fill(t.card_raised)
                            .cursor(Cursor::Pointer)
                            .hit()
                            .on_press(move |st: &mut DesktopState| {
                                open_session_artifact_viewer(st, cid, &art_clone);
                            })
                            .child(badge_pill(kind_str, t.spark, t.card_raised, k, t))
                            .child(
                                text(title)
                                    .font(k.ty.small_medium)
                                    .color(t.text)
                                    .grow(1.0)
                                    .min_w(0.0)
                                    .truncate(),
                            )
                            .child(
                                text(format!("v{}", art.current.max(1)))
                                    .font(k.ty.mono)
                                    .color(t.faint),
                            ),
                    );
                }
                list_col = list_col
                    .child(art_sec)
                    .child(el().w_full().h(1.0).fill(t.hair));
            }

            if filtered.is_empty() {
                list_col = list_col.child(
                    col().w_full().py(20.0).center().child(
                        text(if room.files.is_empty() {
                            "No workspace files loaded"
                        } else {
                            "No matching files"
                        })
                        .font(k.ty.small)
                        .color(t.muted),
                    ),
                );
            } else {
                let total_files = filtered.len();
                for path in filtered.into_iter().take(MAX_SHOWN_FILES) {
                    let selected = room.selected_file_path.as_deref() == Some(path.as_str());
                    let (dir, name) = split_path_parts(path);
                    let path_click = path.clone();

                    // Single truncated text run per row (filename emphasized + subtle dir)
                    // avoids two-sibling flex truncation thrash during resize.
                    let label_el = if dir.is_empty() {
                        text(name)
                            .font(if selected {
                                k.ty.small_medium
                            } else {
                                k.ty.ui_compact
                            })
                            .color(if selected { t.brand } else { t.text })
                            .grow(1.0)
                            .min_w(0.0)
                            .truncate()
                    } else {
                        let combined = format!("{name}  {dir}");
                        let name_end = name.len();
                        let dir_start = name_end + 2;
                        let spans = vec![
                            Span::new(0, name_end)
                                .weight(if selected { 600.0 } else { 540.0 })
                                .color(if selected { t.brand } else { t.text }),
                            Span::new(dir_start, combined.len())
                                .size(k.ty.small.size)
                                .color(t.faint),
                        ];
                        rich(combined, spans)
                            .font(k.ty.ui_compact)
                            .color(t.text)
                            .grow(1.0)
                            .min_w(0.0)
                            .truncate()
                    };

                    let row_el = row()
                        .key(format!("file-row-{path}"))
                        .w_full()
                        .px(8.0)
                        .py(5.0)
                        .gap(6.0)
                        .items_center()
                        .radius(t.r_row)
                        .fill(if selected {
                            t.brand_soft
                        } else {
                            Color::TRANSPARENT
                        })
                        .hover_fill(if selected { t.brand_soft } else { k.c.hover })
                        .cursor(Cursor::Pointer)
                        .hit()
                        .on_press(move |st: &mut DesktopState| {
                            if let Some(r) = st.app.rooms.get_mut(&cid) {
                                r.selected_file_path = Some(path_click.clone());
                            }
                            st.dispatch(AppAction::ViewFile {
                                id: cid,
                                path: path_click.clone(),
                            });
                            if is_image_path(&path_click) {
                                st.ensure_file_image(cid, &path_click);
                            }
                        })
                        .child(icons::svg(
                            &icons::FILE,
                            13.0,
                            if selected { t.brand } else { t.muted },
                        ))
                        .child(label_el);

                    list_col = list_col.child(row_el);
                }
                if total_files > MAX_SHOWN_FILES {
                    list_col = list_col.child(
                        el().w_full().py(6.0).center().child(
                            text(format!(
                                "Showing {MAX_SHOWN_FILES} of {total_files} files — type to filter"
                            ))
                            .font(k.ty.small)
                            .color(t.faint),
                        ),
                    );
                }
            }

            list_col
        },
    );

    let file_list = col()
        .key("files-list-scroll")
        .w_full()
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(list_inner);

    let file_list = if has_preview {
        file_list
            .h(184.0)
            .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
            .scroll_bar(k)
    } else {
        file_list.grow(1.0).scroll_bar(k)
    };

    let mut root = col()
        .key("files-tab")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(toolbar)
        .child(file_list);

    if let Some(view) = room.selected_file_view.as_ref() {
        root = root.child(render_file_viewer(s, cid, view, k, t));
    }

    root
}

fn render_file_viewer(
    s: &DesktopState,
    cid: ConversationId,
    view: &FileViewResponse,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let is_image = is_image_path(&view.path);
    let img_state = if is_image {
        let img_key = format!("file:{cid}:{}", view.path);
        (
            s.decoded_images.contains_key(&img_key),
            s.image_requests_inflight.contains(&img_key),
        )
    } else {
        (false, false)
    };
    let viewer_ver = (
        cid,
        view.path.as_str(),
        view.display.as_str(),
        view.size,
        view.truncated,
        view.text.as_ref().map(String::len),
        view.entries.as_ref().map(Vec::len),
        img_state,
        s.theme_memo_key(),
    );

    rune::memo("file-viewer-memo", viewer_ver, || {
        let display_path = if view.display.is_empty() {
            &view.path
        } else {
            &view.display
        };
        let lang = lang_for_path(&view.path);
        let path_for_attach = view.path.clone();
        let path_for_copy = view.path.clone();

        let mut viewer_header = row()
            .key("file-viewer-header")
            .w_full()
            .px(10.0)
            .py(7.0)
            .gap(6.0)
            .items_center()
            .fill(t.card)
            .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
            .child(icons::svg(&icons::FILE, 13.5, t.muted))
            .child(
                text(display_path)
                    .font(k.ty.small_medium)
                    .color(t.text)
                    .grow(1.0)
                    .min_w(0.0)
                    .truncate(),
            );

        if let Some(lang_name) = lang {
            viewer_header =
                viewer_header.child(badge_pill(lang_name, t.link, t.card_raised, k, t));
        }

        viewer_header = viewer_header
            .child(
                text(format_bytes(view.size))
                    .font(k.ty.small)
                    .color(t.muted),
            )
            .child(
                row()
                    .key("file-viewer-close")
                    .size(22.0, 22.0)
                    .center()
                    .radius(t.r_row)
                    .hover_fill(k.c.hover)
                    .cursor(Cursor::Pointer)
                    .hit()
                    .help("Close file preview")
                    .on_press(move |st: &mut DesktopState| {
                        if let Some(r) = st.app.rooms.get_mut(&cid) {
                            r.selected_file_view = None;
                        }
                    })
                    .child(icons::svg(&icons::CLOSE, 13.0, t.muted)),
            );

        let action_bar = row()
            .key("file-viewer-actions")
            .w_full()
            .px(10.0)
            .py(6.0)
            .gap(6.0)
            .items_center()
            .fill(t.panel)
            .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
            .child(icon_small_button(
                &icons::CLIP,
                "Attach to composer",
                k,
                t,
                move |st: &mut DesktopState| {
                    insert_at_path_into_composer(st, &path_for_attach);
                },
            ))
            .child(
                row()
                    .key("file-viewer-copy-path")
                    .px(9.0)
                    .py(4.0)
                    .gap(5.0)
                    .items_center()
                    .radius(t.r_control)
                    .fill(t.card)
                    .border(1.0, t.hair_strong)
                    .hover_fill(t.card_raised)
                    .cursor(Cursor::Pointer)
                    .hit()
                    .on_press(move |st: &mut DesktopState, tx: &mut Tx| {
                        tx.copy(path_for_copy.clone());
                        st.app
                            .push_notice("info", format!("Copied path: {path_for_copy}"));
                    })
                    .child(icons::svg(&icons::COPY, 12.5, t.muted))
                    .child(text("Copy path").font(k.ty.small_medium).color(t.text)),
            );

        let mut content_col = col().w_full().padding(12.0).gap(8.0);

        if is_image {
            let img_key = format!("file:{cid}:{}", view.path);
            let path_for_load = view.path.clone();
            let title_for_lb = display_path.to_string();

            if let Some(img) = s.decoded_images.get(&img_key) {
                let lb_key = img_key.clone();
                content_col = content_col
                    .child(
                        el().key(format!("file-img-preview-{img_key}"))
                            .w_full()
                            .h(260.0)
                            .radius(t.r_card)
                            .fill(t.card)
                            .border(1.0, t.hair)
                            .clip_rounded(t.r_card)
                            .pixels_fit(img.pixels(), SurfaceFit::Fit)
                            .cursor(Cursor::Pointer)
                            .hit()
                            .help("Click to open in lightbox")
                            .on_press(move |st: &mut DesktopState| {
                                st.lightbox_image_key = Some(lb_key.clone());
                                st.lightbox_title = title_for_lb.clone();
                                st.open_overlay(Overlay::ImageLightbox);
                            }),
                    )
                    .child(
                        text("Click preview to open full-size lightbox")
                            .font(k.ty.small)
                            .color(t.faint),
                    );
            } else {
                let loading = s.image_requests_inflight.contains(&img_key);
                content_col = content_col.child(
                    col()
                        .key("file-img-placeholder")
                        .w_full()
                        .padding(18.0)
                        .gap(10.0)
                        .items_center()
                        .radius(t.r_card)
                        .fill(t.card)
                        .border(1.0, t.hair)
                        .child(
                            text(if loading {
                                "Loading image preview…"
                            } else {
                                "Image file ready for preview"
                            })
                            .font(k.ty.small)
                            .color(t.muted),
                        )
                        .child(icon_primary_button(
                            &icons::EYE,
                            "Load preview",
                            k,
                            t,
                            move |st: &mut DesktopState| {
                                st.ensure_file_image(cid, &path_for_load);
                            },
                        )),
                );
            }
        } else if let Some(code) = view.text.as_deref() {
            let (preview_code, preview_truncated) = truncate_preview_code(code);
            let highlights = Highlighter::builtin().highlight(lang, preview_code);
            let syn_theme = SyntaxTheme::from_kit(k);
            let spans = syn_theme.spans(&highlights, 0);
            let code_el = rich(preview_code, spans)
                .font(k.ty.mono)
                .color(t.body)
                .nowrap()
                .selectable(true);
            content_col = content_col.child(code_el);
            if preview_truncated {
                content_col = content_col.child(badge_pill(
                    "File truncated at 350 lines for instant preview",
                    t.warn,
                    t.warn_soft,
                    k,
                    t,
                ));
            } else if view.truncated.unwrap_or(false) {
                content_col = content_col.child(badge_pill(
                    "Output truncated",
                    t.warn,
                    t.warn_soft,
                    k,
                    t,
                ));
            }
        } else if let Some(entries) = view.entries.as_ref() {
            for entry in entries {
                let next_path = if view.path.is_empty() || view.path == "." {
                    entry.name.clone()
                } else {
                    format!("{}/{}", view.path.trim_end_matches('/'), entry.name)
                };
                content_col = content_col.child(
                    row()
                        .w_full()
                        .px(7.0)
                        .py(4.0)
                        .gap(6.0)
                        .items_center()
                        .radius(t.r_row)
                        .hover_fill(k.c.hover)
                        .cursor(Cursor::Pointer)
                        .hit()
                        .on_press(move |st: &mut DesktopState| {
                            st.dispatch(AppAction::ViewFile {
                                id: cid,
                                path: next_path.clone(),
                            });
                        })
                        .child(icons::svg(
                            if entry.dir {
                                &icons::FOLDER
                            } else {
                                &icons::FILE
                            },
                            13.5,
                            if entry.dir { t.link } else { t.muted },
                        ))
                        .child(
                            text(&entry.name)
                                .font(k.ty.mono)
                                .color(if entry.dir { t.link } else { t.body })
                                .grow(1.0)
                                .min_w(0.0)
                                .truncate(),
                        ),
                );
            }
        } else {
            content_col = content_col.child(
                text("Binary or non-text file cannot be previewed.")
                    .font(k.ty.small)
                    .color(t.muted),
            );
        }

        col()
            .key("file-viewer-pane")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .child(viewer_header)
            .child(action_bar)
            .child(
                col()
                    .key("file-viewer-scroll")
                    .w_full()
                    .grow(1.0)
                    .min_h(0.0)
                    .fill(t.well)
                    .scroll_xy()
                    .child(content_col)
                    .scroll_bars_xy(k),
            )
    })
}

// ---------------------------------------------------------------------------
// Changes Tab
// ---------------------------------------------------------------------------

fn select_diff_file_at(st: &mut DesktopState, cid: ConversationId, idx: usize) {
    let target_path = st
        .app
        .rooms
        .get(&cid)
        .and_then(|r| r.changes.as_ref())
        .and_then(|c| c.files.get(idx))
        .map(|f| f.path.clone());

    if let Some(path) = target_path {
        st.diff_selected_idx = idx;
        if let Some(r) = st.app.rooms.get_mut(&cid) {
            r.selected_diff_path = Some(path.clone());
        }
        st.dispatch(AppAction::LoadDiff { id: cid, path });
        st.sync_diff_state();
        st.diff_state.set_wrap(st.diff_wrap);
    }
}

fn render_changes_tab(
    s: &DesktopState,
    room: Option<&RoomState>,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let Some(room) = room else {
        return empty_state(
            "No active session",
            "Select a session to inspect git changes.",
            k,
            t,
        );
    };
    let cid = room.header.id;

    let branch_label = room
        .changes
        .as_ref()
        .and_then(|c| c.repo.as_ref())
        .and_then(|r| r.branch.as_deref())
        .or_else(|| room.branch.as_ref().map(BranchStatus::label))
        .unwrap_or("HEAD");

    let changed_files: &[ChangedFile] = room
        .changes
        .as_ref()
        .map_or(&[], |c| c.files.as_slice());

    let total_files = changed_files.len();
    let viewed_count = changed_files
        .iter()
        .filter(|f| s.app.viewed_diffs.contains(&format!("{cid}:{}", f.path)))
        .count();

    let current_idx = room
        .selected_diff_path
        .as_deref()
        .and_then(|sel| changed_files.iter().position(|f| f.path == sel))
        .unwrap_or_else(|| s.diff_selected_idx.min(total_files.saturating_sub(1)));

    let can_prev = total_files > 1 && current_idx > 0;
    let can_next = total_files > 1 && current_idx + 1 < total_files;

    let prev_btn = {
        let fg = if can_prev { t.text } else { t.faint };
        let icon_fg = if can_prev { t.muted } else { t.faint };
        let mut btn = row()
            .key("changes-prev-file")
            .px(7.0)
            .py(4.0)
            .gap(3.5)
            .items_center()
            .radius(t.r_control)
            .fill(if can_prev { t.card } else { Color::TRANSPARENT })
            .border(1.0, if can_prev { t.hair_strong } else { t.hair })
            .child(icons::svg(&icons::BACK, 12.5, icon_fg))
            .child(text("Prev").font(k.ty.small_medium).color(fg));
        if can_prev {
            let target = current_idx - 1;
            btn = btn
                .hover_fill(t.card_raised)
                .cursor(Cursor::Pointer)
                .hit()
                .help("Previous changed file (k)")
                .on_press(move |st: &mut DesktopState| {
                    select_diff_file_at(st, cid, target);
                });
        }
        btn
    };

    let next_btn = {
        let fg = if can_next { t.text } else { t.faint };
        let icon_fg = if can_next { t.muted } else { t.faint };
        let mut btn = row()
            .key("changes-next-file")
            .px(7.0)
            .py(4.0)
            .gap(3.5)
            .items_center()
            .radius(t.r_control)
            .fill(if can_next { t.card } else { Color::TRANSPARENT })
            .border(1.0, if can_next { t.hair_strong } else { t.hair })
            .child(text("Next").font(k.ty.small_medium).color(fg))
            .child(icons::svg(&icons::CHEVRON_RIGHT, 12.5, icon_fg));
        if can_next {
            let target = current_idx + 1;
            btn = btn
                .hover_fill(t.card_raised)
                .cursor(Cursor::Pointer)
                .hit()
                .help("Next changed file (j)")
                .on_press(move |st: &mut DesktopState| {
                    select_diff_file_at(st, cid, target);
                });
        }
        btn
    };

    let wrap_toggle = row()
        .key("changes-wrap-toggle")
        .px(8.0)
        .py(4.0)
        .radius(t.r_control)
        .fill(if s.diff_wrap { t.brand_soft } else { t.card })
        .border(
            1.0,
            if s.diff_wrap {
                t.brand.alpha(0.45)
            } else {
                t.hair_strong
            },
        )
        .hover_fill(if s.diff_wrap {
            t.brand.alpha(0.22)
        } else {
            t.card_raised
        })
        .cursor(Cursor::Pointer)
        .hit()
        .help("Toggle soft line wrap (w)")
        .on_press(|st: &mut DesktopState| {
            st.diff_wrap = !st.diff_wrap;
            st.diff_state.set_wrap(st.diff_wrap);
        })
        .child(
            text("Wrap")
                .font(k.ty.small_medium)
                .color(if s.diff_wrap { t.brand } else { t.text }),
        );

    let mode_label = if s.app.diff_split { "Split" } else { "Unified" };
    let mode_icon = if s.app.diff_split {
        &icons::SPLIT
    } else {
        &icons::DIFF
    };
    let mode_toggle = row()
        .key("changes-mode-toggle")
        .px(8.0)
        .py(4.0)
        .gap(4.5)
        .items_center()
        .radius(t.r_control)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .hover_fill(t.card_raised)
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(|st: &mut DesktopState| {
            st.app.diff_split = !st.app.diff_split;
            st.sync_diff_state();
            st.diff_state.set_wrap(st.diff_wrap);
        })
        .child(icons::svg(mode_icon, 12.0, t.muted))
        .child(text(mode_label).font(k.ty.small_medium).color(t.text));

    let refresh_btn =
        icon_small_button(&icons::RELOAD, "Refresh", k, t, move |st: &mut DesktopState| {
            st.dispatch(AppAction::LoadChanges(cid));
        });

    let viewed_badge = if total_files > 0 {
        let all_done = viewed_count == total_files;
        Some(badge_pill(
            &format!("{viewed_count} / {total_files} viewed"),
            if all_done { t.ok } else { t.muted },
            if all_done { t.ok_soft } else { t.card_raised },
            k,
            t,
        ))
    } else {
        None
    };

    let branch_pill = row()
        .px(7.0)
        .py(2.0)
        .gap(4.0)
        .items_center()
        .radius(t.r_pill)
        .fill(t.card_raised)
        .fluid()
        .child(icons::svg(&icons::BRANCH, 11.5, t.link))
        .child(text(branch_label).font(k.ty.small_medium).color(t.link).truncate());

    let mut top_meta = row()
        .w_full()
        .gap(6.0)
        .items_center()
        .flex_wrap()
        .child(branch_pill)
        .child(
            text(format!(
                "{total_files} {}",
                if total_files == 1 { "file" } else { "files" }
            ))
            .font(k.ty.small)
            .color(t.muted),
        );

    if let Some(vb) = viewed_badge {
        top_meta = top_meta.child(vb);
    }

    let toolbar = col()
        .key("changes-toolbar")
        .w_full()
        .px(10.0)
        .py(8.0)
        .gap(6.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(top_meta)
        .child(
            row()
                .w_full()
                .gap(5.0)
                .items_center()
                .flex_wrap()
                .child(prev_btn)
                .child(next_btn)
                .child(el().grow(1.0))
                .child(wrap_toggle)
                .child(mode_toggle)
                .child(refresh_btn),
        );

    let strip_ver = (
        cid,
        changed_files.len(),
        changed_files.first().map(|f| f.path.as_str()),
        changed_files.last().map(|f| f.path.as_str()),
        room.selected_diff_path.as_deref(),
        viewed_count,
        s.app.viewed_diffs.len(),
        s.theme_memo_key(),
    );
    let strip_inner = rune::memo("changes-file-strip-memo", strip_ver, || {
        let mut strip_inner = col().w_full().padding(6.0).gap(3.0);
        if changed_files.is_empty() {
            strip_inner = strip_inner.child(
                col().w_full().py(14.0).center().child(
                    text("Working tree is clean")
                        .font(k.ty.small)
                        .color(t.muted),
                ),
            );
        } else {
            for (idx, file) in changed_files.iter().enumerate() {
                let viewed_key = format!("{cid}:{}", file.path);
                let is_viewed = s.app.viewed_diffs.contains(&viewed_key);
                strip_inner = strip_inner.child(render_changed_file_row(
                    cid,
                    idx,
                    file,
                    room.selected_diff_path.as_deref() == Some(file.path.as_str()),
                    is_viewed,
                    k,
                    t,
                ));
            }
        }
        strip_inner
    });

    let file_strip = col()
        .key("changes-file-strip")
        .w_full()
        .max_h(168.0)
        .min_h(0.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .scroll(ScrollSpec::default())
        .child(strip_inner)
        .scroll_bar(k);

    let diff_area = if !s.diff_state.files().is_empty() {
        col()
            .key("changes-diff-host")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .child(
                DiffView::new(
                    |st: &DesktopState| &st.diff_state,
                    |st: &mut DesktopState| &mut st.diff_state,
                )
                .key("inspector-diff")
                .scroll_bar(true)
                .build(s, k),
            )
    } else {
        empty_state(
            if changed_files.is_empty() {
                "No changes to review"
            } else {
                "Select a file to inspect its diff"
            },
            if changed_files.is_empty() {
                "Edits made by Pi or in your workspace will appear here."
            } else {
                "Click any modified file above to load its unified or split diff."
            },
            k,
            t,
        )
    };

    col()
        .key("changes-tab")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(toolbar)
        .child(file_strip)
        .child(diff_area)
}

#[allow(clippy::too_many_arguments)]
fn render_changed_file_row(
    cid: ConversationId,
    idx: usize,
    file: &ChangedFile,
    selected: bool,
    viewed: bool,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let (badge_ch, badge_fg, badge_bg) = change_kind_badge(&file.kind, t);
    let path_for_diff = file.path.clone();
    let path_for_revert = file.path.clone();
    let viewed_key = format!("{cid}:{}", file.path);

    let viewed_btn = row()
        .key(format!("chg-viewed-{}", file.path))
        .size(16.0, 16.0)
        .center()
        .radius(4.0)
        .fill(if viewed { t.ok_soft } else { t.well })
        .border(
            1.0,
            if viewed {
                t.ok.alpha(0.60)
            } else {
                t.hair_strong
            },
        )
        .hover_fill(if viewed { t.ok.alpha(0.24) } else { k.c.hover })
        .cursor(Cursor::Pointer)
        .hit()
        .help(if viewed {
            "Viewed — click to mark unviewed"
        } else {
            "Mark file as viewed"
        })
        .on_press(move |st: &mut DesktopState| {
            if !st.app.viewed_diffs.remove(&viewed_key) {
                st.app.viewed_diffs.insert(viewed_key.clone());
            }
            st.save_prefs();
        })
        .child(if viewed {
            icons::svg(&icons::CHECK, 11.0, t.ok)
        } else {
            el()
        });

    let mut select_part = row()
        .key(format!("chg-select-{}", file.path))
        .grow(1.0)
        .min_w(0.0)
        .gap(6.0)
        .items_center()
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(move |st: &mut DesktopState| {
            st.diff_selected_idx = idx;
            if let Some(r) = st.app.rooms.get_mut(&cid) {
                r.selected_diff_path = Some(path_for_diff.clone());
            }
            st.dispatch(AppAction::LoadDiff {
                id: cid,
                path: path_for_diff.clone(),
            });
            st.sync_diff_state();
            st.diff_state.set_wrap(st.diff_wrap);
        })
        .child(
            el().size(18.0, 18.0)
                .center()
                .radius(4.0)
                .fill(badge_bg)
                .child(text(badge_ch).font(k.ty.small_medium).color(badge_fg)),
        )
        .child(
            text(&file.path)
                .font(k.ty.small_medium)
                .color(if selected {
                    t.text
                } else if viewed {
                    t.muted
                } else {
                    t.body
                })
                .grow(1.0)
                .min_w(0.0)
                .truncate(),
        );

    if file.by_pi {
        select_part = select_part.child(badge_pill("Pi", t.brand, t.brand_soft, k, t));
    }

    let added_n = file.added.filter(|&n| n > 0);
    let removed_n = file.removed.filter(|&n| n > 0);
    if added_n.is_some() || removed_n.is_some() {
        let stat_style = TextStyle::new(11.0, 600.0).mono().lh(13.0);
        let mut stats = row()
            .px(5.0)
            .py(1.5)
            .gap(4.0)
            .items_center()
            .radius(t.r_pill)
            .fill(t.well);
        if let Some(added) = added_n {
            stats = stats.child(text(format!("+{added}")).font(stat_style).color(t.ok));
        }
        if let Some(removed) = removed_n {
            stats = stats.child(text(format!("−{removed}")).font(stat_style).color(t.err));
        }
        select_part = select_part.child(stats);
    }

    let revert_btn = row()
        .key(format!("revert-{}", file.path))
        .px(6.5)
        .py(3.0)
        .gap(3.5)
        .items_center()
        .radius(t.r_row)
        .fill(Color::TRANSPARENT)
        .border(1.0, t.hair)
        .hover_fill(t.err_soft)
        .hover_border(t.err.alpha(0.45))
        .cursor(Cursor::Pointer)
        .hit()
        .help("Revert changes to this file")
        .on_press(move |st: &mut DesktopState| {
            st.dispatch(AppAction::RevertChange {
                id: cid,
                path: path_for_revert.clone(),
            });
        })
        .child(icons::svg(&icons::HISTORY, 11.5, t.muted))
        .child(text("Revert").font(k.ty.small).color(t.muted));

    row()
        .key(format!("chg-{}", file.path))
        .w_full()
        .px(8.0)
        .py(5.0)
        .gap(6.0)
        .items_center()
        .radius(t.r_row)
        .fill(if selected {
            t.brand_soft
        } else {
            Color::TRANSPARENT
        })
        .border(
            1.0,
            if selected {
                t.brand.alpha(0.35)
            } else {
                Color::TRANSPARENT
            },
        )
        .hover_fill(if selected { t.brand_soft } else { k.c.hover })
        .child(viewed_btn)
        .child(select_part)
        .child(revert_btn)
}

fn change_kind_badge(kind: &str, t: &PocketTokens) -> (&'static str, Color, Color) {
    match kind.trim().to_ascii_lowercase().as_str() {
        "m" | "modified" => ("M", t.warn, t.warn_soft),
        "a" | "added" => ("A", t.ok, t.ok_soft),
        "d" | "deleted" | "removed" => ("D", t.err, t.err_soft),
        "r" | "renamed" => ("R", t.link, t.card_raised),
        "n" | "new" | "untracked" | "?" => ("N", t.ok, t.ok_soft),
        _ => ("M", t.warn, t.warn_soft),
    }
}

// ---------------------------------------------------------------------------
// People Tab (Presence + Chat / Notes / Pins)
// ---------------------------------------------------------------------------

fn render_people_tab(
    s: &DesktopState,
    room: Option<&RoomState>,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let Some(room) = room else {
        return empty_state(
            "No active session",
            "Join a session to collaborate via side chat, notes, and pins.",
            k,
            t,
        );
    };
    let cid = room.header.id;

    let action_bar = row()
        .key("people-action-bar")
        .w_full()
        .px(10.0)
        .py(7.0)
        .gap(6.0)
        .items_center()
        .justify_between()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(
            row()
                .gap(5.0)
                .items_center()
                .child(icons::svg(&icons::USERS, 13.0, t.muted))
                .child(
                    text(format!("{} team members", s.app.users.len()))
                        .font(k.ty.small)
                        .color(t.muted),
                ),
        )
        .child(
            row()
                .gap(6.0)
                .items_center()
                .child(icon_primary_button(
                    &icons::PLUS,
                    "Invite",
                    k,
                    t,
                    |st: &mut DesktopState| {
                        st.run_named_action("invite");
                    },
                ))
                .child(icon_small_button(
                    &icons::USERS,
                    "Manage",
                    k,
                    t,
                    |st: &mut DesktopState| {
                        st.run_named_action("people-manage");
                    },
                )),
        );

    let presence_row = render_presence_strip(room, k, t);
    let subtabs = render_people_subtabs(s, room, k, t);

    let sub_body = match s.app.people_tab {
        PeopleTab::Chat => render_people_chat(s, room, cid, k, t),
        PeopleTab::Notes => render_people_notes(s, room, cid, k, t),
        PeopleTab::Pins => render_people_pins(room, cid, k, t),
    };

    col()
        .key("people-tab")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(action_bar)
        .child(presence_row)
        .child(subtabs)
        .child(sub_body)
}

fn render_presence_strip(room: &RoomState, k: &Kit, t: &PocketTokens) -> El {
    let mut pills = row().w_full().gap(6.0).flex_wrap().items_center();

    if !room.presence.is_empty() {
        for person in &room.presence {
            pills = pills.child(presence_pill(person, k, t));
        }
    } else if !room.viewers.is_empty() {
        for viewer in &room.viewers {
            pills = pills.child(
                row()
                    .px(8.0)
                    .py(3.0)
                    .gap(5.0)
                    .items_center()
                    .radius(t.r_pill)
                    .fill(t.card)
                    .border(1.0, t.hair)
                    .fluid()
                    .child(el().size(7.0, 7.0).radius(t.r_pill).fill(t.ok))
                    .child(text(viewer).font(k.ty.small_medium).color(t.text).truncate()),
            );
        }
    } else {
        pills = pills.child(
            text("Only you in this room")
                .font(k.ty.small)
                .color(t.muted),
        );
    }

    let typing_names: Vec<&str> = room
        .presence
        .iter()
        .filter(|p| p.typing.as_deref().is_some_and(|s| !s.is_empty()))
        .map(|p| p.name.as_str())
        .collect();

    let mut strip = col()
        .key("people-presence")
        .w_full()
        .px(10.0)
        .py(8.0)
        .gap(5.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(pills);

    if !typing_names.is_empty() {
        let label = if typing_names.len() == 1 {
            format!("{} is typing…", typing_names[0])
        } else {
            format!("{} are typing…", typing_names.join(", "))
        };
        strip = strip.child(text(label).font(k.ty.small).color(t.link).flow());
    }

    strip
}

fn presence_pill(p: &PresencePerson, k: &Kit, t: &PocketTokens) -> El {
    let away = p.away.unwrap_or(false);
    let dot_color = if away { t.faint } else { t.ok };
    let mut pill = row()
        .key(format!("pres-{}", p.id))
        .px(8.0)
        .py(3.0)
        .gap(5.0)
        .items_center()
        .radius(t.r_pill)
        .fill(t.card)
        .border(1.0, t.hair)
        .fluid()
        .child(el().size(7.0, 7.0).radius(t.r_pill).fill(dot_color))
        .child(
            text(&p.name)
                .font(k.ty.small_medium)
                .color(if away { t.muted } else { t.text })
                .truncate(),
        );

    if away {
        pill = pill.child(text("away").font(k.ty.small).color(t.faint));
    }
    pill
}

fn render_people_subtabs(
    s: &DesktopState,
    room: &RoomState,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let mut bar = row()
        .key("people-subtabs")
        .w_full()
        .px(10.0)
        .py(6.0)
        .gap(6.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair);

    for &tab in PeopleTab::ALL {
        let active = s.app.people_tab == tab;
        let (tab_icon, count) = match tab {
            PeopleTab::Chat => (&icons::CHAT, room.chat.len()),
            PeopleTab::Notes => (&icons::EDIT, 0),
            PeopleTab::Pins => (&icons::PIN, room.pins.len()),
        };
        let mut sub_btn = row()
            .key(format!("people-sub-{}", tab.label()))
            .px(9.0)
            .py(4.5)
            .gap(5.0)
            .items_center()
            .radius(t.r_control)
            .fill(if active {
                t.card_raised
            } else {
                Color::TRANSPARENT
            })
            .border(
                1.0,
                if active {
                    t.hair_strong
                } else {
                    Color::TRANSPARENT
                },
            )
            .hover_fill(if active { t.card_raised } else { k.c.hover })
            .cursor(Cursor::Pointer)
            .hit()
            .on_press(move |st: &mut DesktopState| {
                st.app.people_tab = tab;
                if tab == PeopleTab::Notes {
                    st.sync_notes_editor();
                }
            })
            .child(icons::svg(
                tab_icon,
                12.5,
                if active { t.brand } else { t.muted },
            ))
            .child(
                text(tab.label())
                    .font(k.ty.small_medium)
                    .color(if active { t.text } else { t.muted }),
            );
        if count > 0 {
            sub_btn = sub_btn.child(
                el().px(4.5)
                    .py(0.5)
                    .radius(t.r_pill)
                    .fill(if active { t.brand_soft } else { t.well })
                    .child(
                        text(count.to_string())
                            .font(TextStyle::new(9.5, 620.0).mono().lh(11.0))
                            .color(if active { t.brand } else { t.muted }),
                    ),
            );
        }
        bar = bar.child(sub_btn);
    }

    bar
}

fn render_people_chat(
    s: &DesktopState,
    room: &RoomState,
    cid: ConversationId,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let subtitle = row()
        .w_full()
        .px(12.0)
        .py(6.0)
        .items_center()
        .justify_between()
        .child(
            text("Side chat · Hidden from Pi")
                .font(k.ty.small)
                .color(t.faint),
        );

    let mut messages = col().w_full().px(10.0).py(6.0).gap(8.0);
    if room.chat.is_empty() {
        messages = messages.child(
            col().w_full().py(24.0).center().child(
                text("No side-chat messages yet.")
                    .font(k.ty.small)
                    .color(t.muted),
            ),
        );
    } else {
        for msg in &room.chat {
            let is_me = !s.app.user.id.is_empty() && msg.user_id == s.app.user.id;
            let author_color = if is_me { t.brand } else { t.link };

            let mut bubble = col()
                .key(format!("chat-msg-{}", msg.id))
                .w_full()
                .padding(9.0)
                .gap(4.0)
                .radius(t.r_card)
                .fill(t.card)
                .border(1.0, t.hair)
                .child(
                    row()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .child(
                            text(if msg.name.is_empty() {
                                "Collaborator"
                            } else {
                                &msg.name
                            })
                            .font(k.ty.small_medium)
                            .color(author_color)
                            .truncate(),
                        ),
                );

            if let Some(q) = msg.quote.as_ref() {
                let quote_eid = q.entry_id;
                bubble = bubble.child(
                    col()
                        .key(format!("chat-quote-{}-{quote_eid}", msg.id))
                        .w_full()
                        .min_w(0.0)
                        .px(9.0)
                        .py(6.0)
                        .gap(3.0)
                        .radius(t.r_row)
                        .fill(t.well)
                        .hover_fill(t.card_raised)
                        .border(1.0, t.brand.alpha(0.28))
                        .hover_border(t.brand.alpha(0.55))
                        .cursor(Cursor::Pointer)
                        .hit()
                        .help("Jump to quoted transcript entry")
                        .on_press(move |st: &mut DesktopState| {
                            st.highlighted_entry_id = Some(quote_eid);
                            st.scroll_to_entry_id = Some(quote_eid);
                        })
                        .child(
                            row()
                                .w_full()
                                .gap(5.0)
                                .items_center()
                                .justify_between()
                                .child(
                                    text(format!("Entry #{quote_eid}"))
                                        .font(k.ty.small_medium)
                                        .color(t.brand),
                                )
                                .child(
                                    row()
                                        .gap(3.0)
                                        .items_center()
                                        .child(text("Jump").font(k.ty.small_medium).color(t.brand))
                                        .child(icons::svg(&icons::ARROW_RIGHT, 11.5, t.brand)),
                                ),
                        )
                        .child(
                            col()
                                .w_full()
                                .min_w(0.0)
                                .child(
                                    text(truncate_chars(&q.text, 120))
                                        .font(k.ty.small)
                                        .color(t.muted)
                                        .wrap(),
                                ),
                        ),
                );
            }

            bubble = bubble.child(
                col()
                    .w_full()
                    .min_w(0.0)
                    .child(
                        text(&msg.text)
                            .font(k.ty.ui)
                            .color(t.body)
                            .wrap()
                            .selectable(true),
                    ),
            );
            messages = messages.child(bubble);
        }
    }

    let chat_input = TextInput::new(&s.chat_edit)
        .placeholder("Message team (hidden from Pi)…")
        .width(None)
        .on_edit(|st: &mut DesktopState| &mut st.chat_edit)
        .on_submit(move |st: &mut DesktopState, _tx: &mut Tx| {
            send_chat_message(st, cid);
        })
        .build(k);

    let send_btn = row()
        .key("people-chat-send")
        .size(32.0, 32.0)
        .center()
        .radius(t.r_pill)
        .fill(t.brand)
        .hover_fill(t.brand.alpha(0.88))
        .cursor(Cursor::Pointer)
        .hit()
        .help("Send side-chat message")
        .on_press(move |st: &mut DesktopState| {
            send_chat_message(st, cid);
        })
        .child(icons::svg(&icons::SEND, 14.5, t.brand_ink));

    let input_bar = row()
        .key("people-chat-input")
        .w_full()
        .px(12.0)
        .py(10.0)
        .gap(8.0)
        .items_center()
        .fill(t.panel)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
        .child(el().grow(1.0).min_w(0.0).child(chat_input))
        .child(send_btn);

    col()
        .key("people-chat-body")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(subtitle)
        .child(
            col()
                .key("people-chat-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec { stick_bottom: true })
                .child(messages)
                .scroll_bar(k),
        )
        .child(input_bar)
}

fn send_chat_message(st: &mut DesktopState, cid: ConversationId) {
    let trimmed = st.chat_edit.text.trim().to_string();
    if trimmed.is_empty() {
        return;
    }
    st.chat_edit.clear();
    st.dispatch(AppAction::SendChat {
        id: cid,
        text: trimmed,
        quote_entry_id: None,
    });
}

fn render_people_notes(
    s: &DesktopState,
    room: &RoomState,
    cid: ConversationId,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let rev = room.notes.as_ref().map_or(0, |n| n.rev);
    let editor_by = room
        .notes
        .as_ref()
        .and_then(|n| n.by.as_deref())
        .filter(|b| !b.is_empty());

    let rev_text = match editor_by {
        Some(who) => format!("rev {rev} · last edited by {who}"),
        None => format!("rev {rev}"),
    };

    let save_btn = icon_primary_button(
        &icons::CHECK,
        "Save notes",
        k,
        t,
        move |st: &mut DesktopState| {
            let text = st.notes_edit.text.clone();
            st.dispatch(AppAction::SaveNotes { id: cid, text, rev });
        },
    );

    let top = row()
        .key("people-notes-bar")
        .w_full()
        .px(10.0)
        .py(8.0)
        .gap(8.0)
        .items_center()
        .justify_between()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(text(rev_text).font(k.ty.small).color(t.muted).truncate())
        .child(save_btn);

    let area = TextArea::new(&s.notes_edit)
        .placeholder("Shared room scratchpad (Markdown)…")
        .width(None)
        .rows(14)
        .return_inserts_newline(true)
        .on_edit(|st: &mut DesktopState| &mut st.notes_edit)
        .on_submit(move |st: &mut DesktopState, _tx: &mut Tx| {
            let text = st.notes_edit.text.clone();
            st.dispatch(AppAction::SaveNotes { id: cid, text, rev });
        })
        .build(k);

    col()
        .key("people-notes-body")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(top)
        .child(
            col()
                .key("people-notes-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .padding(10.0)
                .scroll(ScrollSpec::default())
                .child(area)
                .scroll_bar(k),
        )
}

fn render_people_pins(room: &RoomState, cid: ConversationId, k: &Kit, t: &PocketTokens) -> El {
    if room.pins.is_empty() {
        return empty_state(
            "No pinned messages",
            "Pin important transcript responses to keep them handy here.",
            k,
            t,
        );
    }

    let mut list = col().w_full().padding(10.0).gap(8.0);
    for (idx, pin) in room.pins.iter().enumerate() {
        list = list.child(render_pin_card(cid, idx, pin, room, k, t));
    }

    col()
        .key("people-pins-scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(list)
        .scroll_bar(k)
}

fn render_pin_card(
    cid: ConversationId,
    idx: usize,
    pin: &PinItem,
    room: &RoomState,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let (label, excerpt) = if let Some(entry_id) = pin.entry_id {
        let preview = room
            .entries
            .get(&entry_id)
            .map(entry_excerpt)
            .unwrap_or_else(|| format!("Entry #{entry_id}"));
        (format!("Entry #{entry_id}"), preview)
    } else if let Some(chat_id) = pin.chat_id.as_deref() {
        let preview = room
            .chat
            .iter()
            .find(|m| m.id == chat_id)
            .map(|m| truncate_chars(&m.text, 160))
            .unwrap_or_else(|| format!("Chat {chat_id}"));
        ("Side chat".to_string(), preview)
    } else {
        ("Pinned item".to_string(), String::new())
    };

    let by_label = pin
        .by
        .as_deref()
        .filter(|b| !b.is_empty())
        .map(|b| format!("Pinned by {b}"))
        .unwrap_or_else(|| "Pinned".to_string());

    let pin_badge = row()
        .px(7.0)
        .py(2.0)
        .gap(4.0)
        .items_center()
        .radius(t.r_pill)
        .fill(t.brand_soft)
        .fluid()
        .child(icons::svg(&icons::PIN, 11.0, t.brand))
        .child(text(&label).font(k.ty.small_medium).color(t.brand).truncate());

    let mut header = row()
        .w_full()
        .items_center()
        .gap(6.0)
        .child(pin_badge)
        .child(
            text(by_label)
                .font(k.ty.small)
                .color(t.muted)
                .grow(1.0)
                .min_w(0.0)
                .truncate(),
        );

    if let Some(entry_id) = pin.entry_id {
        header = header.child(icon_small_button(
            &icons::CLOSE,
            "Unpin",
            k,
            t,
            move |st: &mut DesktopState| {
                st.dispatch(AppAction::TogglePin { id: cid, entry_id });
            },
        ));
    }

    let mut body_box = col()
        .w_full()
        .min_w(0.0)
        .gap(5.0)
        .child(
            col()
                .w_full()
                .min_w(0.0)
                .child(text(excerpt).font(k.ty.ui).color(t.body).wrap()),
        );

    if let Some(entry_id) = pin.entry_id {
        body_box = body_box
            .child(
                row()
                    .gap(4.0)
                    .items_center()
                    .child(
                        text("Jump to message")
                            .font(k.ty.small_medium)
                            .color(t.link),
                    )
                    .child(icons::svg(&icons::ARROW_RIGHT, 12.0, t.link)),
            )
            .cursor(Cursor::Pointer)
            .hit()
            .on_press(move |st: &mut DesktopState| {
                st.highlighted_entry_id = Some(entry_id);
                st.scroll_to_entry_id = Some(entry_id);
            });
    }

    col()
        .key(format!("pin-card-{idx}"))
        .w_full()
        .padding(10.0)
        .gap(7.0)
        .radius(t.r_card)
        .fill(t.card)
        .border(1.0, t.hair)
        .hover_fill(t.card_raised)
        .hover_border(t.hair_strong)
        .child(header)
        .child(body_box)
}

// ---------------------------------------------------------------------------
// Peeks Tab
// ---------------------------------------------------------------------------

fn render_peeks_tab(s: &DesktopState, k: &Kit, t: &PocketTokens) -> El {
    let candidates: Vec<&SessionListItem> = s
        .app
        .sessions
        .iter()
        .filter(|sess| !sess.is_archived() && Some(sess.id) != s.app.active_session)
        .take(12)
        .collect();

    let peek_ids: Vec<ConversationId> = candidates.iter().map(|sess| sess.id).collect();
    let refresh_btn =
        icon_small_button(&icons::RELOAD, "Refresh", k, t, move |st: &mut DesktopState| {
            st.dispatch(AppAction::SubscribePeeks(peek_ids.clone()));
        });

    let header = row()
        .key("peeks-toolbar")
        .w_full()
        .px(10.0)
        .py(8.0)
        .items_center()
        .justify_between()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(
            row()
                .gap(5.5)
                .items_center()
                .child(icons::svg(&icons::GRID, 13.0, t.muted))
                .child(
                    text(format!("Live Peeks ({})", candidates.len()))
                        .font(k.ty.small_medium)
                        .color(t.muted),
                ),
        )
        .child(refresh_btn);

    if candidates.is_empty() {
        return col()
            .key("peeks-tab")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .child(header)
            .child(empty_state(
                "No other active sessions",
                "Open or create another session to glance at its live progress here.",
                k,
                t,
            ));
    }

    let mut list = col().w_full().padding(10.0).gap(8.0);
    for sess in candidates {
        list = list.child(render_peek_card(s, sess, k, t));
    }

    col()
        .key("peeks-tab")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(header)
        .child(
            col()
                .key("peeks-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(list)
                .scroll_bar(k),
        )
}

fn render_peek_card(
    s: &DesktopState,
    sess: &SessionListItem,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let sid = sess.id;
    let peek = s.app.peeks.get(&sid);
    let (dot_color, status_label) = session_status_visual(sess, t);

    let mut card = col()
        .key(format!("peek-card-{sid}"))
        .w_full()
        .padding(10.0)
        .gap(7.0)
        .radius(t.r_card)
        .fill(t.card)
        .border(
            1.0,
            if sess.approval.is_some() {
                t.warn.alpha(0.50)
            } else {
                t.hair
            },
        )
        .child(
            row()
                .w_full()
                .gap(6.0)
                .items_center()
                .child(el().size(8.0, 8.0).radius(t.r_pill).fill(dot_color))
                .child(
                    text(sess.display_title())
                        .font(k.ty.ui_medium)
                        .color(t.text)
                        .grow(1.0)
                        .min_w(0.0)
                        .truncate(),
                )
                .child(badge_pill(status_label, dot_color, t.card_raised, k, t)),
        );

    let mut meta = row().w_full().gap(6.0).items_center().child(
        text(sess.folder_basename())
            .font(k.ty.small)
            .color(t.muted)
            .truncate(),
    );
    if let Some(model) = sess.model.as_deref().filter(|m| !m.is_empty()) {
        meta = meta
            .child(text("·").font(k.ty.small).color(t.faint))
            .child(text(model).font(k.ty.small).color(t.faint).truncate());
    }
    card = card.child(meta);

    if let Some(step) = sess.step.as_ref().filter(|st| !st.text.trim().is_empty()) {
        let preview = strip_markdown_preview(&step.text);
        if !preview.is_empty() {
            card = card.child(
                col()
                    .w_full()
                    .min_w(0.0)
                    .child(
                        text(truncate_chars(&preview, 120))
                            .font(k.ty.small)
                            .color(t.body)
                            .wrap(),
                    ),
            );
        }
    } else if let Some(pk) = peek
        && let Some(line_preview) = pk.lines.last().and_then(extract_json_line_preview)
    {
        let preview = strip_markdown_preview(&line_preview);
        if !preview.is_empty() {
            card = card.child(
                col()
                    .w_full()
                    .min_w(0.0)
                    .child(
                        text(truncate_chars(&preview, 120))
                            .font(k.ty.small)
                            .color(t.muted)
                            .wrap(),
                    ),
            );
        }
    }

    // Inline approval prompt (from SessionListItem or PeekSummary)
    let approval = sess
        .approval
        .as_ref()
        .or_else(|| peek.and_then(|pk| pk.approvals.first()));
    if let Some(appr) = approval {
        let allow_id = appr.id.clone();
        let deny_id = appr.id.clone();
        let summary = if appr.subject.is_empty() {
            appr.tool.clone()
        } else {
            format!("{}: {}", appr.tool, appr.subject)
        };
        card = card.child(
            col()
                .w_full()
                .min_w(0.0)
                .padding(8.0)
                .gap(6.0)
                .radius(t.r_row)
                .fill(t.warn_soft)
                .border(1.0, t.warn.alpha(0.35))
                .child(
                    row()
                        .w_full()
                        .gap(5.0)
                        .items_start()
                        .child(icons::svg(&icons::ALERT, 13.0, t.warn))
                        .child(
                            col()
                                .grow(1.0)
                                .min_w(0.0)
                                .child(
                                    text(truncate_chars(&summary, 110))
                                        .font(k.ty.mono)
                                        .color(t.text)
                                        .wrap(),
                                ),
                        ),
                )
                .child(
                    row()
                        .gap(6.0)
                        .items_center()
                        .child(
                            row()
                                .key(format!("peek-allow-{sid}"))
                                .px(9.0)
                                .py(4.0)
                                .gap(4.0)
                                .items_center()
                                .radius(t.r_control)
                                .fill(t.ok)
                                .cursor(Cursor::Pointer)
                                .hit()
                                .on_press(move |st: &mut DesktopState| {
                                    st.dispatch(AppAction::RespondApproval {
                                        approval_id: allow_id.clone(),
                                        allow: true,
                                    });
                                })
                                .child(icons::svg(&icons::CHECK, 12.0, t.ink_on(t.ok)))
                                .child(
                                    text("Allow")
                                        .font(k.ty.small_medium)
                                        .color(t.ink_on(t.ok)),
                                ),
                        )
                        .child(
                            row()
                                .key(format!("peek-deny-{sid}"))
                                .px(9.0)
                                .py(4.0)
                                .gap(4.0)
                                .items_center()
                                .radius(t.r_control)
                                .fill(t.err_soft)
                                .border(1.0, t.err.alpha(0.45))
                                .cursor(Cursor::Pointer)
                                .hit()
                                .on_press(move |st: &mut DesktopState| {
                                    st.dispatch(AppAction::RespondApproval {
                                        approval_id: deny_id.clone(),
                                        allow: false,
                                    });
                                })
                                .child(icons::svg(&icons::CLOSE, 11.5, t.err))
                                .child(text("Deny").font(k.ty.small_medium).color(t.err)),
                        ),
                ),
        );
    }

    let is_split = s.app.split_session == Some(sid);
    let actions = row()
        .w_full()
        .gap(6.0)
        .items_center()
        .child(icon_small_button(
            &icons::ARROW_UP_RIGHT,
            "Open",
            k,
            t,
            move |st: &mut DesktopState| {
                st.select_session(sid);
            },
        ))
        .child(icon_small_button(
            &icons::SPLIT,
            if is_split { "Close Split" } else { "Split" },
            k,
            t,
            move |st: &mut DesktopState| {
                if st.app.split_session == Some(sid) {
                    st.app.split_session = None;
                } else {
                    st.app.split_session = Some(sid);
                }
            },
        ));

    card.child(actions)
}

// ---------------------------------------------------------------------------
// Subagents / Running Tab
// ---------------------------------------------------------------------------

fn render_subagents_tab(
    s: &DesktopState,
    room: Option<&RoomState>,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let is_running_mode = s.app.inspector == InspectorTab::Running;
    let room_subs: &[SubagentSummary] = room.map_or(&[], |r| r.subagents.as_slice());
    let board_subs: &[SubagentBoardEntry] = s.app.subagents_board.as_slice();
    let running_sessions: Vec<&SessionListItem> = s
        .app
        .sessions
        .iter()
        .filter(|sess| {
            !sess.is_archived() && (sess.busy || sess.waiting || sess.approval.is_some())
        })
        .collect();

    let primary_board = if is_running_mode {
        WorkspaceBoard::Running
    } else {
        WorkspaceBoard::Subagents
    };
    let secondary_board = if is_running_mode {
        WorkspaceBoard::Subagents
    } else {
        WorkspaceBoard::Running
    };
    let secondary_label = if is_running_mode {
        "Subagents"
    } else {
        "Running"
    };

    let board_bar = row()
        .key("subagents-board-bar")
        .w_full()
        .px(10.0)
        .py(8.0)
        .gap(6.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(trailing_icon_primary_button(
            "Open full board",
            &icons::ARROW_UP_RIGHT,
            k,
            t,
            move |st: &mut DesktopState| {
                st.open_workspace_board(primary_board.clone());
            },
        ))
        .child(trailing_icon_small_button(
            secondary_label,
            &icons::ARROW_UP_RIGHT,
            k,
            t,
            move |st: &mut DesktopState| {
                st.open_workspace_board(secondary_board.clone());
            },
        ));

    if room_subs.is_empty() && board_subs.is_empty() && running_sessions.is_empty() {
        return col()
            .key("subagents-tab-empty")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .child(board_bar)
            .child(empty_state(
                "No active subagents or runs",
                "Spawned subagents and active sessions across your workspace appear here.",
                k,
                t,
            ));
    }

    let mut content = col().w_full().padding(10.0).gap(12.0);

    if !room_subs.is_empty() {
        let mut group = col()
            .w_full()
            .radius(t.r_card)
            .fill(t.card)
            .border(1.0, t.hair)
            .clip_rounded(t.r_card);
        for (i, sub) in room_subs.iter().enumerate() {
            if i > 0 {
                group = group.child(el().w_full().h(1.0).fill(t.hair));
            }
            group = group.child(render_subagent_row(sub, k, t));
        }
        content = content.child(
            col()
                .w_full()
                .gap(6.0)
                .child(
                    row()
                        .gap(5.0)
                        .items_center()
                        .child(icons::svg(&icons::CPU, 12.0, t.faint))
                        .child(
                            text(format!("ROOM SUBAGENTS ({})", room_subs.len()))
                                .font(k.ty.small_medium)
                                .color(t.faint),
                        ),
                )
                .child(group),
        );
    }

    if !board_subs.is_empty() {
        let mut group = col()
            .w_full()
            .radius(t.r_card)
            .fill(t.card)
            .border(1.0, t.hair)
            .clip_rounded(t.r_card);
        for (i, sub) in board_subs.iter().take(24).enumerate() {
            if i > 0 {
                group = group.child(el().w_full().h(1.0).fill(t.hair));
            }
            group = group.child(render_board_subagent_row(sub, k, t));
        }
        content = content.child(
            col()
                .w_full()
                .gap(6.0)
                .child(
                    row()
                        .gap(5.0)
                        .items_center()
                        .child(icons::svg(&icons::LAYERS, 12.0, t.faint))
                        .child(
                            text(format!("WORKSPACE SUBAGENTS ({})", board_subs.len()))
                                .font(k.ty.small_medium)
                                .color(t.faint),
                        ),
                )
                .child(group),
        );
    }

    if !running_sessions.is_empty() {
        let mut group = col()
            .w_full()
            .radius(t.r_card)
            .fill(t.card)
            .border(1.0, t.hair)
            .clip_rounded(t.r_card);
        for (i, sess) in running_sessions.iter().enumerate() {
            if i > 0 {
                group = group.child(el().w_full().h(1.0).fill(t.hair));
            }
            group = group.child(render_running_session_row(sess, k, t));
        }
        content = content.child(
            col()
                .w_full()
                .gap(6.0)
                .child(
                    row()
                        .gap(5.0)
                        .items_center()
                        .child(icons::svg(&icons::PULSE, 12.0, t.faint))
                        .child(
                            text(format!("RUNNING SESSIONS ({})", running_sessions.len()))
                                .font(k.ty.small_medium)
                                .color(t.faint),
                        ),
                )
                .child(group),
        );
    }

    col()
        .key("subagents-tab")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(board_bar)
        .child(
            col()
                .key("subagents-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(content)
                .scroll_bar(k),
        )
}

fn state_icon_for_derived(state: &str, size: f32, t: &PocketTokens) -> El {
    match state.to_ascii_lowercase().as_str() {
        "waiting" | "approval" => icons::svg(&icons::ALERT, size, t.warn),
        "working" | "running" => el()
            .size(size, size)
            .center()
            .child(
                el().size((size * 0.92).max(12.0), (size * 0.92).max(12.0))
                    .radius(t.r_pill)
                    .fill(t.brand_soft)
                    .center()
                    .child(el().size(7.0, 7.0).radius(t.r_pill).fill(t.brand)),
            ),
        "queued" | "pending" => icons::svg(&icons::CLOCK, (size - 0.5).max(11.0), t.muted),
        "failed" | "error" => icons::svg(&icons::CLOSE, size, t.err),
        "stopped" | "aborted" => icons::svg(&icons::STOP, (size - 1.5).max(10.0), t.muted),
        _ => icons::svg(&icons::CHECK, size, t.ok),
    }
}

fn render_subagent_row(sub: &SubagentSummary, k: &Kit, t: &PocketTokens) -> El {
    let cid = sub.conversation_id;
    let derived = sub.derived_state();
    let is_active = matches!(derived, "working" | "waiting" | "running");
    let is_failed = matches!(derived, "failed" | "error") || sub.error.is_some();
    let is_waiting = matches!(derived, "waiting" | "approval");
    let can_dismiss = sub.is_unresolved_failure();
    let dismiss_at = sub.answered_at.or(sub.asked_at).unwrap_or(0);

    let name = if sub.name.is_empty() {
        format!("Subagent #{cid}")
    } else {
        sub.name.clone()
    };

    // Line 1: crisp state icon + bold name + optional model badge + right actions
    let mut title_click = row()
        .key(format!("subagent-open-title-{cid}"))
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(6.0)
        .items_center()
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(move |st: &mut DesktopState| {
            st.open_subagent(cid);
        })
        .child(
            el().size(16.0, 16.0)
                .center()
                .child(state_icon_for_derived(derived, 13.5, t)),
        )
        .child(
            text(name)
                .font(TextStyle::new(12.5, 600.0).lh(16.0))
                .color(t.text)
                .truncate()
                .shrink()
                .min_w(0.0),
        );

    if let Some(model) = sub.model.as_deref().filter(|m| !m.is_empty()) {
        title_click = title_click.child(badge_pill(model, t.muted, t.well, k, t));
    }

    let mut actions = row().gap(4.0).items_center();
    if is_active {
        actions = actions.child(compact_icon_action(
            format!("subagent-stop-{cid}"),
            &icons::STOP,
            t.err,
            t.err_soft,
            "Stop subagent",
            move |st: &mut DesktopState| {
                st.dispatch(AppAction::Abort(cid));
            },
        ));
    }
    if can_dismiss {
        actions = actions.child(compact_icon_action(
            format!("subagent-dismiss-{cid}"),
            &icons::CLOSE,
            t.muted,
            t.well,
            "Dismiss failure",
            move |st: &mut DesktopState| {
                st.send_command(BackendCommand::DismissSubagent {
                    conv_id: cid,
                    at: dismiss_at,
                });
            },
        ));
    }
    actions = actions.child(compact_icon_action(
        format!("subagent-open-{cid}"),
        &icons::ARROW_UP_RIGHT,
        t.muted,
        t.well,
        "Open subagent",
        move |st: &mut DesktopState| {
            st.open_subagent(cid);
        },
    ));

    let line_one = row()
        .w_full()
        .min_w(0.0)
        .gap(6.0)
        .items_center()
        .child(title_click)
        .child(actions);

    let raw_preview = sub
        .error
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| sub.task.as_deref().filter(|s| !s.trim().is_empty()))
        .unwrap_or("");
    let snippet = strip_markdown_preview(raw_preview);
    let snippet_color = if is_failed {
        t.err
    } else if is_waiting {
        t.warn
    } else {
        t.muted
    };

    let mut row_col = col()
        .key(format!("subagent-card-{cid}"))
        .w_full()
        .min_w(0.0)
        .px(10.0)
        .py(8.5)
        .gap(3.0)
        .hover_fill(t.card_raised)
        .child(line_one);

    if !snippet.is_empty() {
        row_col = row_col.child(
            col()
                .w_full()
                .min_w(0.0)
                .pl(22.0)
                .cursor(Cursor::Pointer)
                .hit()
                .on_press(move |st: &mut DesktopState| {
                    st.open_subagent(cid);
                })
                .child(
                    text(snippet)
                        .font(TextStyle::new(11.5, 420.0).lh(15.0))
                        .color(snippet_color)
                        .truncate()
                        .shrink()
                        .min_w(0.0),
                ),
        );
    }

    row_col
}

fn render_board_subagent_row(sub: &SubagentBoardEntry, _k: &Kit, t: &PocketTokens) -> El {
    let cid = if sub.conversation_id != 0 {
        sub.conversation_id
    } else {
        sub.id
    };
    let derived = sub.derived_state();
    let is_active = matches!(derived, "working" | "waiting");
    let is_failed = matches!(derived, "failed" | "error") || sub.error.is_some();
    let is_waiting = matches!(derived, "waiting" | "approval");
    let can_dismiss = sub.is_unresolved_failure();
    let dismiss_at = sub.answered_at.or(sub.asked_at).unwrap_or(0);

    let name = if sub.name.is_empty() {
        format!("Subagent #{cid}")
    } else {
        sub.name.clone()
    };

    let title_click = row()
        .key(format!("board-sub-title-{cid}"))
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(6.0)
        .items_center()
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(move |st: &mut DesktopState| {
            st.open_subagent(cid);
        })
        .child(
            el().size(16.0, 16.0)
                .center()
                .child(state_icon_for_derived(derived, 13.5, t)),
        )
        .child(
            text(name)
                .font(TextStyle::new(12.5, 600.0).lh(16.0))
                .color(t.text)
                .truncate()
                .shrink()
                .min_w(0.0),
        );

    let mut actions = row().gap(4.0).items_center();
    if is_active {
        actions = actions.child(compact_icon_action(
            format!("board-sub-stop-{cid}"),
            &icons::STOP,
            t.err,
            t.err_soft,
            "Stop subagent",
            move |st: &mut DesktopState| {
                st.dispatch(AppAction::Abort(cid));
            },
        ));
    }
    if can_dismiss {
        actions = actions.child(compact_icon_action(
            format!("board-sub-dismiss-{cid}"),
            &icons::CLOSE,
            t.muted,
            t.well,
            "Dismiss failure",
            move |st: &mut DesktopState| {
                st.send_command(BackendCommand::DismissSubagent {
                    conv_id: cid,
                    at: dismiss_at,
                });
            },
        ));
    }
    actions = actions.child(compact_icon_action(
        format!("board-sub-open-{cid}"),
        &icons::ARROW_UP_RIGHT,
        t.muted,
        t.well,
        "Open subagent",
        move |st: &mut DesktopState| {
            st.open_subagent(cid);
        },
    ));

    let line_one = row()
        .w_full()
        .min_w(0.0)
        .gap(6.0)
        .items_center()
        .child(title_click)
        .child(actions);

    let raw_preview = sub
        .error
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| sub.asked.as_deref().filter(|s| !s.trim().is_empty()))
        .unwrap_or("");
    let snippet = strip_markdown_preview(raw_preview);
    let snippet_color = if is_failed {
        t.err
    } else if is_waiting {
        t.warn
    } else {
        t.muted
    };

    let mut row_col = col()
        .key(format!("board-sub-card-{cid}"))
        .w_full()
        .min_w(0.0)
        .px(10.0)
        .py(8.5)
        .gap(3.0)
        .hover_fill(t.card_raised)
        .child(line_one);

    if !snippet.is_empty() {
        row_col = row_col.child(
            col()
                .w_full()
                .min_w(0.0)
                .pl(22.0)
                .cursor(Cursor::Pointer)
                .hit()
                .on_press(move |st: &mut DesktopState| {
                    st.open_subagent(cid);
                })
                .child(
                    text(snippet)
                        .font(TextStyle::new(11.5, 420.0).lh(15.0))
                        .color(snippet_color)
                        .truncate()
                        .shrink()
                        .min_w(0.0),
                ),
        );
    }

    row_col
}

fn render_running_session_row(sess: &SessionListItem, k: &Kit, t: &PocketTokens) -> El {
    let sid = sess.id;
    let derived = if sess.approval.is_some() {
        "approval"
    } else if sess.is_failed() {
        "failed"
    } else if sess.waiting {
        "waiting"
    } else if sess.busy {
        "working"
    } else {
        "done"
    };
    let is_waiting = sess.approval.is_some() || sess.waiting;

    let mut title_click = row()
        .key(format!("running-sess-title-{sid}"))
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(6.0)
        .items_center()
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(move |st: &mut DesktopState| {
            st.select_session(sid);
        })
        .child(
            el().size(16.0, 16.0)
                .center()
                .child(state_icon_for_derived(derived, 13.5, t)),
        )
        .child(
            text(sess.display_title())
                .font(TextStyle::new(12.5, 600.0).lh(16.0))
                .color(t.text)
                .truncate()
                .shrink()
                .min_w(0.0),
        );

    if let Some(model) = sess.model.as_deref().filter(|m| !m.is_empty()) {
        title_click = title_click.child(badge_pill(model, t.muted, t.well, k, t));
    }

    let mut actions = row().gap(4.0).items_center();
    if sess.busy || sess.waiting {
        actions = actions.child(compact_icon_action(
            format!("running-sess-stop-{sid}"),
            &icons::STOP,
            t.err,
            t.err_soft,
            "Stop session",
            move |st: &mut DesktopState| {
                st.dispatch(AppAction::Abort(sid));
            },
        ));
    }
    actions = actions.child(compact_icon_action(
        format!("running-sess-open-{sid}"),
        &icons::ARROW_UP_RIGHT,
        t.muted,
        t.well,
        "Open session",
        move |st: &mut DesktopState| {
            st.select_session(sid);
        },
    ));

    let line_one = row()
        .w_full()
        .min_w(0.0)
        .gap(6.0)
        .items_center()
        .child(title_click)
        .child(actions);

    let step_clean = sess
        .step
        .as_ref()
        .map(|st| strip_markdown_preview(&st.text))
        .filter(|s| !s.is_empty());
    let subtitle = match step_clean {
        Some(step_txt) => format!("{} · {step_txt}", sess.folder_basename()),
        None => sess.folder_basename().to_string(),
    };

    col()
        .key(format!("running-sess-{sid}"))
        .w_full()
        .min_w(0.0)
        .px(10.0)
        .py(8.5)
        .gap(3.0)
        .hover_fill(t.card_raised)
        .child(line_one)
        .child(
            col()
                .w_full()
                .min_w(0.0)
                .pl(22.0)
                .cursor(Cursor::Pointer)
                .hit()
                .on_press(move |st: &mut DesktopState| {
                    st.select_session(sid);
                })
                .child(
                    text(subtitle)
                        .font(TextStyle::new(11.5, 420.0).lh(15.0))
                        .color(if is_waiting { t.warn } else { t.muted })
                        .truncate()
                        .shrink()
                        .min_w(0.0),
                ),
        )
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn session_status_visual(sess: &SessionListItem, t: &PocketTokens) -> (Color, &'static str) {
    if sess.approval.is_some() {
        (t.warn, "Approval")
    } else if sess.is_failed() {
        (t.err, "Failed")
    } else if sess.waiting {
        (t.warn, "Waiting")
    } else if sess.busy {
        (t.ok, "Working")
    } else {
        (t.faint, "Idle")
    }
}

fn empty_state(title: &str, subtitle: &str, k: &Kit, t: &PocketTokens) -> El {
    col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .padding(24.0)
        .gap(6.0)
        .center()
        .child(text(title).font(k.ty.ui_medium).color(t.text))
        .child(
            col()
                .w_full()
                .min_w(0.0)
                .items_center()
                .child(text(subtitle).font(k.ty.small).color(t.muted).wrap()),
        )
}

fn badge_pill(label: &str, fg: Color, bg: Color, k: &Kit, t: &PocketTokens) -> El {
    el().px(6.0)
        .py(2.0)
        .radius(t.r_pill)
        .fill(bg)
        .fluid()
        .child(text(label).font(k.ty.small_medium).color(fg).truncate())
}

fn icon_small_button(
    icon: &'static Icon,
    label: &str,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    row()
        .px(8.5)
        .py(4.0)
        .gap(4.5)
        .items_center()
        .radius(t.r_control)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .hover_fill(t.card_raised)
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(on_press)
        .child(icons::svg(icon, 12.5, t.muted))
        .child(text(label).font(k.ty.small_medium).color(t.text))
}

fn trailing_icon_small_button(
    label: &str,
    icon: &'static Icon,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    row()
        .px(8.5)
        .py(4.0)
        .gap(4.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .hover_fill(t.card_raised)
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(on_press)
        .child(text(label).font(k.ty.small_medium).color(t.text))
        .child(icons::svg(icon, 12.0, t.muted))
}

fn icon_primary_button(
    icon: &'static Icon,
    label: &str,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    row()
        .px(10.0)
        .py(5.0)
        .gap(4.5)
        .items_center()
        .radius(t.r_control)
        .fill(t.brand)
        .hover_fill(t.brand.alpha(0.88))
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(on_press)
        .child(icons::svg(icon, 12.5, t.brand_ink))
        .child(text(label).font(k.ty.small_medium).color(t.brand_ink))
}

fn trailing_icon_primary_button(
    label: &str,
    icon: &'static Icon,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    row()
        .px(10.0)
        .py(5.0)
        .gap(4.5)
        .items_center()
        .radius(t.r_control)
        .fill(t.brand)
        .hover_fill(t.brand.alpha(0.88))
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(on_press)
        .child(text(label).font(k.ty.small_medium).color(t.brand_ink))
        .child(icons::svg(icon, 12.5, t.brand_ink))
}

fn compact_icon_action(
    key: String,
    icon: &'static Icon,
    fg: Color,
    hover_bg: Color,
    tooltip: &str,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    row()
        .key(key)
        .size(22.0, 22.0)
        .center()
        .radius(5.0)
        .hover_fill(hover_bg)
        .cursor(Cursor::Pointer)
        .hit()
        .help(tooltip)
        .on_press(on_press)
        .child(icons::svg(icon, 12.0, fg))
}

/// Strips raw markdown syntax and collapses whitespace into a calm single-line plain preview.
fn strip_markdown_preview(raw: &str) -> String {
    let mut cleaned = String::with_capacity(raw.len().min(256));
    let mut prev_space = true;

    for raw_line in raw.lines() {
        let mut line = raw_line.trim();
        if line.is_empty() || line.starts_with("```") {
            continue;
        }
        loop {
            let before = line;
            line = line.trim_start_matches('#').trim_start();
            line = line.trim_start_matches('>').trim_start();
            if let Some(rest) = line
                .strip_prefix("- ")
                .or_else(|| line.strip_prefix("* "))
                .or_else(|| line.strip_prefix("+ "))
            {
                line = rest.trim_start();
            }
            if line == before {
                break;
            }
        }
        if line.is_empty() {
            continue;
        }
        if !cleaned.is_empty() && !prev_space {
            cleaned.push(' ');
            prev_space = true;
        }
        let bytes = line.as_bytes();
        let mut i = 0usize;
        while i < bytes.len() {
            if bytes[i] == b'['
                && let Some(cb) = line[i + 1..].find(']')
            {
                let after = i + 1 + cb + 1;
                if bytes.get(after) == Some(&b'(')
                    && let Some(cp) = line[after + 1..].find(')')
                {
                    let label = &line[i + 1..i + 1 + cb];
                    for ch in label.chars() {
                        if matches!(ch, '*' | '_' | '`' | '~') {
                            continue;
                        }
                        if ch.is_whitespace() {
                            if !prev_space {
                                cleaned.push(' ');
                                prev_space = true;
                            }
                        } else {
                            cleaned.push(ch);
                            prev_space = false;
                        }
                    }
                    i = after + 1 + cp + 1;
                    continue;
                }
            }
            if line[i..].starts_with("```") {
                i += 3;
                continue;
            }
            if line[i..].starts_with("**")
                || line[i..].starts_with("__")
                || line[i..].starts_with("~~")
            {
                i += 2;
                continue;
            }
            if bytes[i] == b'`' {
                i += 1;
                continue;
            }
            let Some(ch) = line[i..].chars().next() else {
                break;
            };
            let ch_len = ch.len_utf8();
            if ch == '*' {
                let left_ws = i == 0 || bytes[i - 1].is_ascii_whitespace();
                let right_ws = i + ch_len >= bytes.len()
                    || bytes[i + ch_len].is_ascii_whitespace()
                    || matches!(bytes[i + ch_len], b'.' | b',' | b':' | b';' | b')');
                if left_ws || right_ws {
                    i += ch_len;
                    continue;
                }
            }
            if ch.is_whitespace() {
                if !prev_space {
                    cleaned.push(' ');
                    prev_space = true;
                }
            } else {
                cleaned.push(ch);
                prev_space = false;
            }
            i += ch_len;
        }
        if cleaned.len() >= 180 {
            break;
        }
    }

    cleaned.trim().to_string()
}

fn split_path_parts(path: &str) -> (&str, &str) {
    match path.rsplit_once('/') {
        Some((dir, name)) => (dir, name),
        None => ("", path),
    }
}

fn format_bytes(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    let trimmed = s.trim();
    if trimmed.chars().count() <= max_chars {
        return trimmed.to_string();
    }
    let mut out: String = trimmed.chars().take(max_chars.saturating_sub(1)).collect();
    out.push('…');
    out
}

fn entry_excerpt(entry: &ClientEntry) -> String {
    match entry {
        ClientEntry::User { text, .. } => truncate_chars(text, 160),
        ClientEntry::Assistant { blocks, .. } => {
            for block in blocks {
                if let ClientBlock::Text { text } = block
                    && !text.trim().is_empty()
                {
                    return truncate_chars(text, 160);
                }
            }
            "Assistant response".to_string()
        }
        ClientEntry::Shell { command, .. } | ClientEntry::Command { command, .. } => {
            truncate_chars(&format!("$ {command}"), 140)
        }
        ClientEntry::Note { text, .. } | ClientEntry::TurnNote { text, .. } => {
            truncate_chars(text, 160)
        }
        ClientEntry::Compaction { summary, .. } => truncate_chars(summary, 160),
        ClientEntry::ToolResult { name, text, .. } => {
            truncate_chars(&format!("{name}: {text}"), 160)
        }
        ClientEntry::FromPi { title, .. } => truncate_chars(title, 160),
        ClientEntry::Reset { text, .. } => text
            .as_deref()
            .map(|s| truncate_chars(s, 140))
            .unwrap_or_else(|| "Context reset".to_string()),
        ClientEntry::Other { entry_kind, .. } => entry_kind
            .clone()
            .unwrap_or_else(|| "Transcript entry".to_string()),
    }
}

fn extract_json_line_preview(val: &serde_json::Value) -> Option<String> {
    if let Some(s) = val.as_str() {
        let trimmed = s.trim();
        return (!trimmed.is_empty()).then(|| trimmed.to_string());
    }
    for key in ["text", "summary", "line", "message"] {
        if let Some(s) = val.get(key).and_then(|v| v.as_str()) {
            let trimmed = s.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truncate_preview_code_caps_lines_and_bytes_safely() {
        let small = "fn main() {\n    println!(\"hi\");\n}\n";
        let (out, trunc) = truncate_preview_code(small);
        assert!(!trunc);
        assert_eq!(out, small);

        // Over 350 lines
        let many_lines: String = (1..=400).map(|i| format!("let x_{i} = {i};\n")).collect();
        let (out, trunc) = truncate_preview_code(&many_lines);
        assert!(trunc);
        assert_eq!(out.lines().count(), FILE_PREVIEW_MAX_LINES);

        // Over 24 KB with multi-byte UTF-8 chars on a single line
        let big_utf8 = "🚀".repeat(FILE_PREVIEW_MAX_BYTES / 2);
        let (out, trunc) = truncate_preview_code(&big_utf8);
        assert!(trunc);
        assert!(out.len() <= FILE_PREVIEW_MAX_BYTES);
        assert!(out.is_char_boundary(out.len()));
    }
}
