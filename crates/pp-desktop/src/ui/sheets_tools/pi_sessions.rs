use pp_protocol::types::PiCliSessionItem;
use pp_state::AppAction;
use rune::{
    El, ScrollSpec, Tx, col,
    el, row, text,
};
use rune_kit::{Kit, TextInput};

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketScrollBar, PocketTokens};
use crate::ui::icons;
use crate::ui::sheets_settings::widgets::sheet_button;

use super::widgets::{modal_header, badge_pill, primary_icon_button};

// ---------------------------------------------------------------------------
// 6. Import Pi CLI Sessions Modal
// ---------------------------------------------------------------------------

pub fn render_pi_sessions_modal(s: &DesktopState, k: &Kit) -> El {
    let t = k.ext::<PocketTokens>();
    let subtitle = format!("{} sessions found on disk", s.app.pi_sessions.len());
    let header = modal_header(
        &icons::TERMINAL,
        "Import Pi CLI Session",
        Some(&subtitle),
        k,
        &t,
    );

    let search_input = TextInput::new(&s.pi_sessions_search_edit)
        .text_style(crate::ui::controls::editor_style(k.ty.ui_compact))
        .placeholder("Search terminal sessions by title or folder…")
        .width(None)
        .height(40.0)
        .autofocus()
        .on_edit(|st: &mut DesktopState| &mut st.pi_sessions_search_edit)
        .on_submit(|st: &mut DesktopState, _tx: &mut Tx| {
            run_pi_sessions_search(st);
        })
        .build(k);

    let search_btn = sheet_button(
        row()
            .key("pi-sess-search-btn")
            .min_h(40.0)
            .px(16.0)
            .py(6.0)
            .gap(5.0)
            .items_center()
            .radius(t.r_control)
            .fill(t.brand_fill)
            .hover_fill(t.brand_fill_hover)
            .child(icons::svg(&icons::SEARCH, 13.0, t.brand_fill_ink).a11y_hidden())
            .child(text("Search").font(k.ty.ui_medium).color(t.brand_fill_ink)),
        "Search",
        false,
        k,
        |st| {
            run_pi_sessions_search(st);
        },
    );

    let toolbar = row()
        .key("pi-sess-toolbar")
        .w_full()
        .px(28.0)
        .py(16.0)
        .gap(12.0)
        .items_center()
        .fill(t.card)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(
            el().key("pi-sess-search-slot")
                .grow(1.0)
                .min_w(0.0)
                .child(search_input),
        )
        .child(search_btn);

    let mut list_inner = col().w_full().padding(28.0).gap(12.0);
    if s.app.pi_sessions.is_empty() {
        list_inner = list_inner.child(
            col().w_full().py(38.0).center().child(
                text("No matching Pi CLI sessions found.")
                    .font(k.ty.small)
                    .color(t.muted),
            ),
        );
    } else {
        for (idx, item) in s.app.pi_sessions.iter().enumerate() {
            let selected = s.pi_sessions_ui.selected == item.path;
            let mut entry = col()
                .key(format!("pi-sess-entry-{idx}"))
                .w_full()
                .min_w(0.0)
                .gap(6.0)
                .child(render_pi_session_row(idx, item, selected, k, &t));
            if selected
                && (s.pi_sessions_ui.loading
                    || s.pi_sessions_ui.error.is_some()
                    || s.pi_sessions_ui.preview.is_some())
            {
                entry = entry.child(
                    col()
                        .w_full()
                        .min_w(0.0)
                        .pl(14.0)
                        .child(render_pi_session_preview(&s.pi_sessions_ui, k, &t)),
                );
            }
            list_inner = list_inner.child(entry);
        }
    }

    let scroll_list = col()
        .key("pi-sess-scroll")
        .w_full()
        .h(520.0)
        .shrink()
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(list_inner)
        .pocket_scroll_bar(k);

    col()
        .key("pi-sessions-modal-card")
        .w_full()
        .min_h(0.0)
        .child(header)
        .child(toolbar)
        .child(scroll_list)
}

fn run_pi_sessions_search(st: &mut DesktopState) {
    let q = st.pi_sessions_search_edit.text.trim().to_string();
    st.dispatch(AppAction::LoadPiSessions((!q.is_empty()).then_some(q)));
}

fn render_pi_session_row(
    idx: usize,
    item: &PiCliSessionItem,
    selected: bool,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let title = if item.title.trim().is_empty() {
        item.path
            .rsplit('/')
            .next()
            .filter(|s| !s.is_empty())
            .unwrap_or(&item.path)
    } else {
        item.title.as_str()
    };

    let path_import = item.path.clone();
    let import_btn = primary_icon_button(
        format!("pi-sess-import-{idx}"),
        &icons::ARROW_UP_RIGHT,
        13.0,
        "Import & Continue",
        k,
        t,
        move |st| {
            st.app.active_modal = None;
            st.dispatch(AppAction::ContinuePiSession(path_import.clone()));
        },
    );

    let path_pick = item.path.clone();
    let pick_desc = format!("{} · {} msgs", item.cwd, item.messages);
    let pick_btn = sheet_button(
        col()
            .key(format!("pi-sess-pick-{idx}"))
            .grow(1.0)
            .min_w(0.0)
            .gap(4.0)
            .child(text(title).font(k.ty.ui_medium).color(t.text).truncate())
            .child(
                row()
                    .w_full()
                    .gap(8.0)
                    .items_center()
                    .a11y_hidden()
                    .child(
                        text(&item.cwd)
                            .font(k.ty.mono)
                            .color(t.muted)
                            .grow(1.0)
                            .min_w(0.0)
                            .truncate(),
                    )
                    .child(badge_pill(
                        &format!("{} msgs", item.messages),
                        t.link,
                        t.card_raised,
                        k,
                        t,
                    )),
            ),
        title,
        false,
        k,
        move |st| {
            st.select_pi_session_preview(&path_pick);
        },
    )
    .description(pick_desc);

    row()
        .key(format!("pi-sess-row-{idx}"))
        .w_full()
        .min_w(0.0)
        .px(16.0)
        .py(14.0)
        .gap(12.0)
        .items_center()
        .radius(k.ext::<pp_design::DesignTokens>().radius.card)
        .fill(if selected { t.card_raised } else { t.card })
        .border(1.0, if selected { t.brand.alpha(0.4) } else { t.hair_strong })
        .child(pick_btn)
        .child(import_btn)
}

/// One Pi CLI session before it is continued (`web/sheets/pi-sessions.js` `PiPreview`): its
/// folder, model and message count, its last messages, and where it was continued here.
fn render_pi_session_preview(
    ui: &crate::app_state::PiSessionsUiState,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let panel = col()
        .key("pi-sess-preview")
        .w_full()
        .min_w(0.0)
        .padding(16.0)
        .gap(10.0)
        .radius(k.ext::<pp_design::DesignTokens>().radius.card)
        .fill(t.card_raised)
        .border(1.0, t.hair_strong);

    if ui.loading {
        return panel.child(
            text("Reading the session…")
                .font(k.ty.small)
                .color(t.muted),
        );
    }
    if let Some(error) = &ui.error {
        return panel.child(
            text(error)
                .font(k.ty.small)
                .color(t.err)
                .flow(),
        );
    }
    let Some(preview) = &ui.preview else {
        return panel;
    };

    let mut body = panel;
    if !preview.title.trim().is_empty() {
        body = body.child(
            text(&preview.title)
                .font(k.ty.ui_medium)
                .color(t.text)
                .flow(),
        );
    }

    let model_text = match &preview.model {
        Some(model) if preview.model_here => model.clone(),
        Some(model) => format!("{model} · not signed in here"),
        None => "—".to_string(),
    };
    let facts = col()
        .w_full()
        .min_w(0.0)
        .gap(3.0)
        .child(preview_fact("Folder", &preview.cwd, true, k, t))
        .child(preview_fact("Model", &model_text, true, k, t))
        .child(preview_fact(
            "Messages",
            &preview.messages.to_string(),
            false,
            k,
            t,
        ));
    body = body.child(facts);

    if !preview.cwd_exists {
        body = body.child(
            text("Folder no longer exists; cannot continue here.")
                .font(k.ty.small)
                .color(t.err)
                .flow(),
        );
    }
    if preview.model.is_some() && !preview.model_here {
        body = body.child(
            text("Will continue with the default model.")
                .font(k.ty.small)
                .color(t.muted)
                .flow(),
        );
    }

    if let Some(pocket) = &preview.pocket {
        let pocket_id = pocket.id;
        let note = if pocket.behind {
            "Continued here before Pi went on in the terminal."
        } else {
            "Already continued here."
        };
        body = body.child(
            row()
                .w_full()
                .min_w(0.0)
                .gap(8.0)
                .items_center()
                .justify_between()
                .child(
                    text(note)
                        .font(k.ty.small)
                        .color(t.muted)
                        .grow(1.0)
                        .min_w(0.0)
                        .flow(),
                )
                .child(sheet_button(
                    row()
                        .key("pi-sess-open-pocket")
                        .px(8.0)
                        .py(3.0)
                        .min_h(24.0)
                        .items_center()
                        .radius(t.r_control)
                        .fill(t.card)
                        .border(1.0, t.hair_strong)
                        .child(
                            text("Open it")
                                .font(k.ty.small_medium)
                                .color(t.link),
                        ),
                    "Open it",
                    false,
                    k,
                    move |st| {
                        st.app.active_modal = None;
                        st.switch_to_session(pocket_id);
                    },
                )),
        );
    }

    if !preview.last.is_empty() {
        body = body.child(
            text("Its last messages")
                .font(k.ty.small)
                .color(t.faint),
        );
        for line in &preview.last {
            if line.role == "user" {
                body = body.child(
                    col()
                        .w_full()
                        .min_w(0.0)
                        .px(9.0)
                        .py(6.0)
                        .radius(t.r_control)
                        .fill(t.well)
                        .child(
                            text(&line.text)
                                .font(k.ty.small)
                                .color(t.text)
                                .flow(),
                        ),
                );
            } else {
                body = body.child(
                    text(&line.text)
                        .font(k.ty.small)
                        .color(t.body)
                        .flow(),
                );
            }
        }
    }

    body
}

fn preview_fact(label: &str, value: &str, mono: bool, k: &Kit, t: &PocketTokens) -> El {
    let mut style = k.ty.small;
    if mono {
        style = style.mono();
    }
    row()
        .w_full()
        .min_w(0.0)
        .gap(8.0)
        .items_start()
        .child(
            el().w(70.0).shrink().child(
                text(label)
                    .font(k.ty.small)
                    .color(t.muted),
            ),
        )
        .child(
            text(value)
                .font(style)
                .color(t.text)
                .grow(1.0)
                .min_w(0.0)
                .flow(),
        )
}

#[cfg(test)]
mod tests {
    use pp_protocol::types::{
        PiCliSessionItem, PiSessionContinued, PiSessionPreview, PiTailMessage, ServerEvent,
    };
    use pp_state::ActiveModal;
    use rune::{Env, Runtime};
    use tokio::sync::mpsc;

    use crate::app_state::DesktopState;
    use crate::worker::{BackendCommand, BackendEvent};

    fn session(path: &str, title: &str) -> PiCliSessionItem {
        PiCliSessionItem {
            path: path.into(),
            title: title.into(),
            cwd: "/tmp/repo".into(),
            modified: 1_765_970_000_000,
            messages: 12,
        }
    }

    fn element_text_inside(rt: &Runtime<DesktopState>, key: &str) -> String {
        let all = rt.elements();
        let Some(root_idx) = all
            .iter()
            .position(|e| !e.exiting && e.key.as_deref() == Some(key))
        else {
            return String::new();
        };
        let mut parts = Vec::new();
        for (idx, e) in all.iter().enumerate() {
            if e.exiting {
                continue;
            }
            let mut cur = Some(idx);
            let mut inside = false;
            while let Some(i) = cur {
                if i == root_idx {
                    inside = true;
                    break;
                }
                cur = all[i].parent;
            }
            if inside && let Some(txt) = &e.text {
                parts.push(txt.as_str());
            }
        }
        parts.join(" ")
    }

    #[test]
    fn p027_selecting_a_session_requests_and_shows_its_preview() {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut st = DesktopState::new(Some(tx), None);
        st.app.active_modal = Some(ActiveModal::PiSessions);
        st.app.pi_sessions = vec![
            session("/tmp/pi-sessions/a.jsonl", "Refactor parser"),
            session("/tmp/pi-sessions/b.jsonl", "Fix CI"),
        ];
        st.select_pi_session_preview("/tmp/pi-sessions/a.jsonl");
        assert!(st.pi_sessions_ui.loading);
        assert!(matches!(
            rx.try_recv(),
            Ok(BackendCommand::LoadPiSessionPreview { ref path })
                if path == "/tmp/pi-sessions/a.jsonl"
        ));

        let mut rt = Runtime::new(st, crate::ui::render_root, (1280.0, 900.0), Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.016);
        }
        assert!(
            element_text_inside(&rt, "pi-sess-preview").contains("Reading the session…")
        );

        rt.update(|s, _tx| {
            s.apply_backend_event(BackendEvent::PiSessionPreviewLoaded {
                path: "/tmp/pi-sessions/a.jsonl".into(),
                preview: Box::new(PiSessionPreview {
                    path: "/tmp/pi-sessions/a.jsonl".into(),
                    title: "Refactor parser".into(),
                    cwd: "/tmp/repo".into(),
                    cwd_exists: true,
                    messages: 12,
                    model: Some("anthropic/claude".into()),
                    model_here: false,
                    last: vec![
                        PiTailMessage {
                            role: "user".into(),
                            text: "why did CI fail?".into(),
                        },
                        PiTailMessage {
                            role: "assistant".into(),
                            text: "Because the cache was stale.".into(),
                        },
                    ],
                    pocket: Some(PiSessionContinued {
                        id: 31,
                        behind: false,
                    }),
                }),
            });
        });
        for step in 4..8 {
            rt.frame(step as f64 * 0.016);
        }
        let preview = element_text_inside(&rt, "pi-sess-preview");
        assert!(preview.contains("Refactor parser"), "preview={preview:?}");
        assert!(preview.contains("/tmp/repo"), "preview={preview:?}");
        assert!(preview.contains("anthropic/claude"), "preview={preview:?}");
        assert!(preview.contains("not signed in here"), "preview={preview:?}");
        assert!(preview.contains("Will continue with the default model."), "preview={preview:?}");
        assert!(preview.contains("12"), "preview={preview:?}");
        assert!(preview.contains("Its last messages"), "preview={preview:?}");
        assert!(preview.contains("why did CI fail?"), "preview={preview:?}");
        assert!(preview.contains("Because the cache was stale."), "preview={preview:?}");
        assert!(preview.contains("Already continued here."), "preview={preview:?}");
        assert!(preview.contains("Open it"), "preview={preview:?}");

        // A late preview for another session is ignored after a new selection.
        rt.update(|s, _tx| {
            s.select_pi_session_preview("/tmp/pi-sessions/b.jsonl");
            s.apply_backend_event(BackendEvent::PiSessionPreviewLoaded {
                path: "/tmp/pi-sessions/a.jsonl".into(),
                preview: Box::new(PiSessionPreview::default()),
            });
        });
        assert_eq!(rt.state.pi_sessions_ui.selected, "/tmp/pi-sessions/b.jsonl");
        assert!(rt.state.pi_sessions_ui.preview.is_none());
        assert!(rt.state.pi_sessions_ui.loading);
    }

    #[test]
    fn p027_loading_the_list_selects_the_first_session() {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut st = DesktopState::new(Some(tx), None);
        st.app.active_modal = Some(ActiveModal::PiSessions);
        while rx.try_recv().is_ok() {}
        st.apply_backend_event(BackendEvent::Server(ServerEvent::PiSessionsLoaded(vec![
            session("/tmp/pi-sessions/b.jsonl", "Fix CI"),
        ])));
        assert_eq!(st.pi_sessions_ui.selected, "/tmp/pi-sessions/b.jsonl");
        assert!(matches!(
            rx.try_recv(),
            Ok(BackendCommand::LoadPiSessionPreview { ref path })
                if path == "/tmp/pi-sessions/b.jsonl"
        ));
    }

    #[test]
    fn p027_preview_failure_is_shown_in_the_panel() {
        let (tx, _rx) = mpsc::unbounded_channel();
        let mut st = DesktopState::new(Some(tx), None);
        st.app.active_modal = Some(ActiveModal::PiSessions);
        st.app.pi_sessions = vec![session("/tmp/pi-sessions/a.jsonl", "Refactor parser")];
        st.select_pi_session_preview("/tmp/pi-sessions/a.jsonl");
        st.apply_backend_event(BackendEvent::PiSessionPreviewFailed {
            path: "/tmp/pi-sessions/a.jsonl".into(),
            error: "Session file is gone".into(),
        });
        let mut rt = Runtime::new(st, crate::ui::render_root, (1280.0, 900.0), Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.016);
        }
        assert!(
            element_text_inside(&rt, "pi-sess-preview").contains("Session file is gone")
        );
    }
}
