//! Sandbox sheet view: host readiness & setup progress, create sandboxed session form, and
//! sandbox list with Open, Stop, Reset (confirm), and Delete (confirm)
//! (`pi-pocket/src/server/extensions/gondolin/index.js:393-844`).

use pp_protocol::types::{
    GondolinCheckLine, GondolinCreateSandbox, GondolinSandbox, GondolinStatus,
};
use rune::{Color, El, ScrollSpec, Tx, col, el, row, text};
use rune_kit::{Kit, TextInput};

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketScrollBar, PocketTokens};
use crate::ui::icons;
use crate::ui::sheets_settings::widgets::{
    badge_pill, compact_btn, compact_icon_btn, compact_icon_btn_disabled, danger_compact_icon_btn,
    modal_header, segment_item, segmented_container, sheet_button, sheet_toggle, toggle_row,
};
use crate::worker::BackendCommand;

use super::{
    SANDBOX_ICON, SandboxConfirm, SandboxConfirmKind, SandboxNetworkMode, SandboxRowAction,
    SandboxSourceKind, current_cwd_in,
};

fn folder_name(path: &str) -> &str {
    let trimmed = path.trim_end_matches(['/', '\\']);
    trimmed
        .rsplit(['/', '\\'])
        .next()
        .filter(|part| !part.is_empty())
        .unwrap_or(path)
}

fn sandbox_state_style<'a>(state: &'a str, t: &PocketTokens) -> (&'a str, Color, Color, Color) {
    match state {
        "running" => ("Running", t.ok, t.ok_soft, t.ok.alpha(0.45)),
        "starting" => ("Starting", t.brand, t.brand_soft, t.brand.alpha(0.45)),
        "stopped" => ("Stopped", t.muted, t.well, t.hair_strong),
        other => (
            if other.is_empty() { "Unknown" } else { other },
            t.muted,
            t.well,
            t.hair_strong,
        ),
    }
}

fn source_summary(sb: &GondolinSandbox) -> String {
    match sb.source.kind.as_str() {
        "repo" => match sb.source.source_path.as_deref().filter(|s| !s.is_empty()) {
            Some(path) => format!("Snapshot: {path}"),
            None => "Snapshot from local folder".to_string(),
        },
        "git" => match sb.source.repo_url.as_deref().filter(|s| !s.is_empty()) {
            Some(url) => format!("Git: {url}"),
            None => "Cloned git repo".to_string(),
        },
        "empty" | "" => "Empty workspace".to_string(),
        other => format!("Source: {other}"),
    }
}

fn render_error_box(key: String, message: &str, k: &Kit, t: &PocketTokens) -> El {
    col()
        .key(key)
        .w_full()
        .min_w(0.0)
        .padding(10.0)
        .radius(8.0)
        .fill(t.err_soft)
        .border(1.0, t.err.alpha(0.45))
        .child(text(message).font(k.ty.small).color(t.err).flow())
}

fn primary_action_btn(
    key: impl Into<String>,
    label: &str,
    disabled: bool,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let body = row()
        .key(key.into())
        .px(12.0)
        .py(6.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.brand_fill)
        .child(text(label).font(k.ty.small_medium).color(t.brand_fill_ink));
    sheet_button(body, label, disabled, k, on_press)
}

fn folder_chip(
    key: String,
    label: &str,
    full_path: &str,
    active: bool,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let body = row()
        .key(key)
        .px(9.0)
        .py(4.0)
        .radius(t.r_pill)
        .fluid()
        .fill(if active { t.brand_soft } else { t.well })
        .border(
            1.0,
            if active {
                t.brand.alpha(0.45)
            } else {
                t.hair
            },
        )
        .hover_fill(if active { t.brand_soft } else { k.c.hover })
        .help(full_path)
        .child(
            text(label)
                .font(k.ty.small_medium)
                .color(if active { t.brand } else { t.body })
                .truncate(),
        );
    sheet_toggle(body, label, Some(full_path), active, k, on_press)
}

fn render_check_line(idx: usize, line: &GondolinCheckLine, k: &Kit, t: &PocketTokens) -> El {
    let (icon, color) = if line.ok {
        (&icons::CHECK, t.ok)
    } else if line.optional {
        (&icons::ALERT, t.muted)
    } else {
        (&icons::ALERT, t.err)
    };
    let summary = format!("{}: {}", line.name, line.detail);

    row()
        .key(format!("sandbox-check-{idx}"))
        .w_full()
        .min_w(0.0)
        .gap(7.0)
        .items_center()
        .child(icons::svg(icon, 13.0, color).a11y_hidden())
        .child(
            text(summary)
                .font(k.ty.small)
                .color(if line.ok { t.text } else { color })
                .flow(),
        )
}

fn render_host_readiness(
    data: &GondolinStatus,
    s: &DesktopState,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let ready = data.check.ok;
    let setup_busy = s.sandbox_ui.setting_up || data.setup.running;

    let (badge_label, badge_fg, badge_bg) = if setup_busy {
        ("Setting up…", t.brand, t.brand_soft)
    } else if ready {
        ("Ready", t.ok, t.ok_soft)
    } else {
        ("Setup required", t.warn, t.warn_soft)
    };

    let setup_label = if setup_busy {
        "Setting up…"
    } else if ready {
        "Re-check / Update"
    } else {
        "Set up Gondolin"
    };

    let setup_btn = compact_icon_btn_disabled(
        "sandbox-setup-btn",
        &icons::RELOAD,
        12.5,
        setup_label,
        setup_busy,
        k,
        t,
        |st: &mut DesktopState| {
            let already_running = st.sandbox_ui.setting_up
                || st
                    .sandbox_ui
                    .data
                    .as_ref()
                    .is_some_and(|d| d.setup.running);
            if already_running {
                return;
            }
            st.sandbox_ui.setting_up = true;
            st.sandbox_ui.setup_error = None;
            st.send_command(BackendCommand::StartSandboxSetup);
        },
    );

    let head = row()
        .key("sandbox-readiness-head")
        .w_full()
        .min_w(0.0)
        .gap(8.0)
        .flex_wrap()
        .items_center()
        .child(
            row()
                .grow(1.0)
                .fluid()
                .gap(8.0)
                .flex_wrap()
                .items_center()
                .child(text("Host readiness").font(k.ty.ui_medium).color(t.text))
                .child(badge_pill(badge_label, badge_fg, badge_bg, k, t)),
        )
        .child(setup_btn);

    let mut sec = col()
        .key("sandbox-section-readiness")
        .w_full()
        .min_w(0.0)
        .padding(12.0)
        .gap(8.0)
        .radius(t.r_card)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .child(head);

    if let Some(backend) = data
        .check
        .backend
        .as_deref()
        .map(str::trim)
        .filter(|b| !b.is_empty())
    {
        sec = sec.child(
            text(format!("Backend: {backend}"))
                .key("sandbox-backend-label")
                .font(k.ty.small)
                .color(t.muted)
                .flow(),
        );
    }

    if !data.check.lines.is_empty() {
        let mut checks_col = col()
            .key("sandbox-check-lines")
            .w_full()
            .min_w(0.0)
            .gap(4.0);
        for (idx, line) in data.check.lines.iter().enumerate() {
            checks_col = checks_col.child(render_check_line(idx, line, k, t));
        }
        sec = sec.child(checks_col);
    }

    if let Some(err) = s.sandbox_ui.setup_error.as_deref() {
        sec = sec.child(render_error_box(
            "sandbox-setup-error".into(),
            err,
            k,
            t,
        ));
    }

    if let Some(err) = data
        .setup
        .error
        .as_deref()
        .map(str::trim)
        .filter(|e| !e.is_empty())
    {
        sec = sec.child(render_error_box(
            "sandbox-setup-state-error".into(),
            err,
            k,
            t,
        ));
    }

    if !data.setup.lines.is_empty() {
        let log_text = data.setup.lines.join("\n");
        sec = sec.child(
            col()
                .key("sandbox-setup-log")
                .w_full()
                .min_w(0.0)
                .padding(10.0)
                .gap(4.0)
                .radius(8.0)
                .fill(t.well)
                .border(1.0, t.hair)
                .child(
                    text(if data.setup.running {
                        "Setup progress"
                    } else {
                        "Last setup log"
                    })
                    .font(k.ty.small_medium)
                    .color(t.muted),
                )
                .child(
                    col()
                        .key("sandbox-setup-log-scroll")
                        .w_full()
                        .min_w(0.0)
                        .max_h(180.0)
                        .shrink()
                        .min_h(0.0)
                        .scroll(ScrollSpec::default())
                        .child(text(log_text).font(k.ty.mono).color(t.text).flow())
                        .pocket_scroll_bar(k),
                ),
        );
    }

    sec
}

fn submit_create_sandbox(st: &mut DesktopState) {
    let ready = st
        .sandbox_ui
        .data
        .as_ref()
        .is_some_and(|d| d.check.ok);
    if st.sandbox_ui.creating || !ready {
        return;
    }

    let source_kind = st.sandbox_ui.source_kind;
    let title = st.sandbox_ui.title_edit.text.trim().to_string();
    let source_path = st.sandbox_ui.source_path_edit.text.trim().to_string();
    let repo_url = st.sandbox_ui.repo_url_edit.text.trim().to_string();

    if source_kind == SandboxSourceKind::Repo && source_path.is_empty() {
        st.sandbox_ui.create_error =
            Some("Enter a local project folder path to seed from.".to_string());
        return;
    }
    if source_kind == SandboxSourceKind::Git && repo_url.is_empty() {
        st.sandbox_ui.create_error =
            Some("Enter an https:// git repository URL to clone.".to_string());
        return;
    }

    let req = GondolinCreateSandbox {
        title: (!title.is_empty()).then_some(title),
        source: source_kind.as_wire().to_string(),
        source_path: (source_kind == SandboxSourceKind::Repo).then_some(source_path),
        include_uncommitted: source_kind == SandboxSourceKind::Repo
            && st.sandbox_ui.include_uncommitted,
        repo_url: (source_kind == SandboxSourceKind::Git).then_some(repo_url),
        network_mode: Some(st.sandbox_ui.network_mode.as_wire().to_string()),
        allowed_hosts: None,
    };

    st.sandbox_ui.creating = true;
    st.sandbox_ui.create_error = None;
    st.send_command(BackendCommand::CreateSandbox {
        request: Box::new(req),
    });
}

fn render_create_section(
    data: &GondolinStatus,
    s: &DesktopState,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let ready = data.check.ok;
    let creating = s.sandbox_ui.creating;
    let source_kind = s.sandbox_ui.source_kind;
    let net_mode = s.sandbox_ui.network_mode;
    let current_cwd = current_cwd_in(data, s.app.active_session);

    let mut quick_folders: Vec<String> = Vec::new();
    if let Some(cwd) = current_cwd {
        quick_folders.push(cwd.to_string());
    }
    for folder in &data.folders {
        if current_cwd != Some(folder.as_str()) && !quick_folders.iter().any(|f| f == folder) {
            quick_folders.push(folder.clone());
        }
    }
    let first_quick_folder = quick_folders.first().cloned();

    let title_input = TextInput::new(&s.sandbox_ui.title_edit)
        .placeholder("Isolated experiment")
        .width(None)
        .on_edit(|st: &mut DesktopState| &mut st.sandbox_ui.title_edit)
        .build(k);

    let source_selector = row()
        .key("sandbox-source-selector")
        .w_full()
        .min_w(0.0)
        .flex_wrap()
        .items_center()
        .child(
            segmented_container(t)
                .child(segment_item(
                    "sandbox-source-repo",
                    "Local repo",
                    source_kind == SandboxSourceKind::Repo,
                    k,
                    t,
                    move |st: &mut DesktopState| {
                        st.sandbox_ui.touched_source = true;
                        st.sandbox_ui.source_kind = SandboxSourceKind::Repo;
                        if st.sandbox_ui.source_path_edit.text.trim().is_empty()
                            && let Some(folder) = first_quick_folder.as_deref()
                        {
                            st.sandbox_ui.source_path_edit.replace_text(folder);
                        }
                    },
                ))
                .child(segment_item(
                    "sandbox-source-empty",
                    "Empty",
                    source_kind == SandboxSourceKind::Empty,
                    k,
                    t,
                    |st: &mut DesktopState| {
                        st.sandbox_ui.touched_source = true;
                        st.sandbox_ui.source_kind = SandboxSourceKind::Empty;
                    },
                ))
                .child(segment_item(
                    "sandbox-source-git",
                    "Git URL",
                    source_kind == SandboxSourceKind::Git,
                    k,
                    t,
                    |st: &mut DesktopState| {
                        st.sandbox_ui.touched_source = true;
                        st.sandbox_ui.source_kind = SandboxSourceKind::Git;
                    },
                )),
        );

    let source_caption = match source_kind {
        SandboxSourceKind::Repo => "One-way snapshot from local repo/folder",
        SandboxSourceKind::Empty => "Empty workspace",
        SandboxSourceKind::Git => "Clone HTTPS git URL inside VM",
    };

    let mut form = col()
        .key("sandbox-section-create")
        .w_full()
        .min_w(0.0)
        .padding(12.0)
        .gap(10.0)
        .radius(t.r_card)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .child(text("New sandboxed session").font(k.ty.ui_medium).color(t.text))
        .child(
            col()
                .key("sandbox-form-title")
                .w_full()
                .min_w(0.0)
                .gap(4.0)
                .child(
                    text("Session title (optional)")
                        .font(k.ty.small_medium)
                        .color(t.muted),
                )
                .child(el().key("sandbox-title-slot").w_full().min_w(0.0).child(title_input)),
        )
        .child(
            col()
                .key("sandbox-form-source")
                .w_full()
                .min_w(0.0)
                .gap(4.0)
                .child(text("Workspace source").font(k.ty.small_medium).color(t.muted))
                .child(source_selector)
                .child(text(source_caption).font(k.ty.small).color(t.muted).flow()),
        );

    if source_kind == SandboxSourceKind::Repo {
        let mut repo_col = col()
            .key("sandbox-form-repo-fields")
            .w_full()
            .min_w(0.0)
            .gap(8.0);

        if !quick_folders.is_empty() {
            let mut chips = row()
                .key("sandbox-folder-chips")
                .w_full()
                .min_w(0.0)
                .gap(6.0)
                .flex_wrap()
                .items_center();
            let current_val = s.sandbox_ui.source_path_edit.text.trim();
            for (idx, folder) in quick_folders.iter().enumerate() {
                let chip_label = if current_cwd == Some(folder.as_str()) {
                    format!("Current: {}", folder_name(folder))
                } else {
                    folder_name(folder).to_string()
                };
                let active = current_val == folder.as_str();
                let folder_pick = folder.clone();
                chips = chips.child(folder_chip(
                    format!("sandbox-folder-chip-{idx}"),
                    &chip_label,
                    folder,
                    active,
                    k,
                    t,
                    move |st: &mut DesktopState| {
                        st.sandbox_ui.touched_source = true;
                        st.sandbox_ui.source_path_edit.replace_text(&folder_pick);
                    },
                ));
            }
            repo_col = repo_col.child(chips);
        }

        let path_input = TextInput::new(&s.sandbox_ui.source_path_edit)
            .placeholder("/path/to/project")
            .width(None)
            .on_edit(|st: &mut DesktopState| {
                st.sandbox_ui.touched_source = true;
                &mut st.sandbox_ui.source_path_edit
            })
            .on_submit(|st: &mut DesktopState, _tx: &mut Tx| {
                submit_create_sandbox(st);
            })
            .build(k);

        repo_col = repo_col
            .child(
                col()
                    .key("sandbox-form-source-path")
                    .w_full()
                    .min_w(0.0)
                    .gap(4.0)
                    .child(
                        text("Local folder path (copied one-way)")
                            .font(k.ty.small_medium)
                            .color(t.muted),
                    )
                    .child(
                        el().key("sandbox-source-path-slot")
                            .w_full()
                            .min_w(0.0)
                            .child(path_input),
                    ),
            )
            .child(toggle_row(
                "sandbox-include-uncommitted",
                "Include uncommitted tracked changes",
                "Copy local tracked edits into the one-way workspace snapshot.",
                s.sandbox_ui.include_uncommitted,
                k,
                t,
                |st: &mut DesktopState| {
                    st.sandbox_ui.include_uncommitted = !st.sandbox_ui.include_uncommitted;
                },
            ));

        form = form.child(repo_col);
    } else if source_kind == SandboxSourceKind::Git {
        let url_input = TextInput::new(&s.sandbox_ui.repo_url_edit)
            .placeholder("https://github.com/owner/repo.git")
            .width(None)
            .on_edit(|st: &mut DesktopState| &mut st.sandbox_ui.repo_url_edit)
            .on_submit(|st: &mut DesktopState, _tx: &mut Tx| {
                submit_create_sandbox(st);
            })
            .build(k);

        form = form.child(
            col()
                .key("sandbox-form-repo-url")
                .w_full()
                .min_w(0.0)
                .gap(4.0)
                .child(
                    text("HTTPS repository URL")
                        .font(k.ty.small_medium)
                        .color(t.muted),
                )
                .child(el().key("sandbox-repo-url-slot").w_full().min_w(0.0).child(url_input)),
        );
    }

    let net_caption = match net_mode {
        SandboxNetworkMode::Allowlist => "Allow-list only (recommended)",
        SandboxNetworkMode::Off => "Off (air-gapped)",
        SandboxNetworkMode::Open => "Open internet (no localhost/LAN)",
    };

    form = form.child(
        col()
            .key("sandbox-form-network")
            .w_full()
            .min_w(0.0)
            .gap(4.0)
            .child(text("Network egress").font(k.ty.small_medium).color(t.muted))
            .child(
                row().w_full().min_w(0.0).flex_wrap().items_center().child(
                    segmented_container(t)
                        .child(segment_item(
                            "sandbox-net-allowlist",
                            "Allow-list",
                            net_mode == SandboxNetworkMode::Allowlist,
                            k,
                            t,
                            |st: &mut DesktopState| {
                                st.sandbox_ui.network_mode = SandboxNetworkMode::Allowlist;
                            },
                        ))
                        .child(segment_item(
                            "sandbox-net-off",
                            "Off",
                            net_mode == SandboxNetworkMode::Off,
                            k,
                            t,
                            |st: &mut DesktopState| {
                                st.sandbox_ui.network_mode = SandboxNetworkMode::Off;
                            },
                        ))
                        .child(segment_item(
                            "sandbox-net-open",
                            "Open",
                            net_mode == SandboxNetworkMode::Open,
                            k,
                            t,
                            |st: &mut DesktopState| {
                                st.sandbox_ui.network_mode = SandboxNetworkMode::Open;
                            },
                        )),
                ),
            )
            .child(text(net_caption).font(k.ty.small).color(t.muted).flow()),
    );

    if let Some(err) = s.sandbox_ui.create_error.as_deref() {
        form = form.child(render_error_box(
            "sandbox-create-error".into(),
            err,
            k,
            t,
        ));
    }

    let create_label = if creating {
        "Creating…"
    } else {
        "Create sandboxed session"
    };
    form = form.child(
        row()
            .key("sandbox-create-actions")
            .w_full()
            .min_w(0.0)
            .flex_wrap()
            .gap(8.0)
            .items_center()
            .child(primary_action_btn(
                "sandbox-create-btn",
                create_label,
                creating || !ready,
                k,
                t,
                submit_create_sandbox,
            )),
    );

    if !ready {
        form = form.child(
            text("Finish setup in Host readiness above before creating a sandboxed session.")
                .key("sandbox-not-ready-hint")
                .font(k.ty.small)
                .color(t.muted)
                .flow(),
        );
    }

    form
}

fn render_sandbox_state_chip(id: &str, state: &str, k: &Kit, t: &PocketTokens) -> El {
    let (label, fg, bg, border) = sandbox_state_style(state, t);
    row()
        .key(format!("sandbox-state-chip-{id}"))
        .px(8.0)
        .py(2.0)
        .gap(6.0)
        .items_center()
        .radius(t.r_pill)
        .fill(bg)
        .border(1.0, border)
        .fluid()
        .child(el().size(7.0, 7.0).radius(t.r_pill).fill(fg))
        .child(text(label).font(k.ty.small_medium).color(fg).truncate())
}

fn render_sandbox_card(
    idx: usize,
    sb: &GondolinSandbox,
    data: &GondolinStatus,
    s: &DesktopState,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let sid = sb.id.clone();
    let busy_kind = s.sandbox_ui.row_busy.get(&sid).copied();
    let is_row_busy = busy_kind.is_some();
    let confirm_kind = s
        .sandbox_ui
        .confirming
        .as_ref()
        .filter(|c| c.id == sid)
        .map(|c| c.kind);

    let meta_text = format!("{} · net: {}", sb.id, sb.network_mode);
    let source_text = source_summary(sb);

    let mut actions = row()
        .key(format!("sandbox-actions-{sid}"))
        .gap(6.0)
        .flex_wrap()
        .items_center();

    if let Some(conv_ref) = data.conversation_by_sandbox.get(&sid) {
        let conv_id = conv_ref.id;
        actions = actions.child(compact_icon_btn_disabled(
            format!("sandbox-open-{sid}"),
            &icons::ARROW_UP_RIGHT,
            12.0,
            "Open",
            is_row_busy,
            k,
            t,
            move |st: &mut DesktopState| {
                st.app.active_modal = None;
                st.select_session(conv_id);
            },
        ));
    }

    let sid_diff = sid.clone();
    actions = actions.child(compact_icon_btn_disabled(
        format!("sandbox-diff-{sid}"),
        &icons::DIFF,
        12.0,
        "Diff",
        is_row_busy,
        k,
        t,
        move |st: &mut DesktopState| {
            super::open_sandbox_diff(st, sid_diff.clone());
        },
    ));

    if sb.state != "stopped" {
        let sid_stop = sid.clone();
        let stop_label = if busy_kind == Some(SandboxRowAction::Stop) {
            "Stopping…"
        } else {
            "Stop"
        };
        actions = actions.child(compact_icon_btn_disabled(
            format!("sandbox-stop-{sid}"),
            &icons::STOP,
            12.0,
            stop_label,
            is_row_busy,
            k,
            t,
            move |st: &mut DesktopState| {
                if st.sandbox_ui.row_busy.contains_key(&sid_stop) {
                    return;
                }
                st.sandbox_ui
                    .row_busy
                    .insert(sid_stop.clone(), SandboxRowAction::Stop);
                st.sandbox_ui.row_errors.remove(&sid_stop);
                st.send_command(BackendCommand::StopSandbox {
                    id: sid_stop.clone(),
                });
            },
        ));
    }

    let sid_reset_ask = sid.clone();
    actions = actions.child(compact_icon_btn_disabled(
        format!("sandbox-reset-{sid}"),
        &icons::RELOAD,
        12.0,
        "Reset",
        is_row_busy,
        k,
        t,
        move |st: &mut DesktopState| {
            let already = st.sandbox_ui.confirming.as_ref().is_some_and(|c| {
                c.id == sid_reset_ask && c.kind == SandboxConfirmKind::Reset
            });
            st.sandbox_ui.confirming = if already {
                None
            } else {
                Some(SandboxConfirm {
                    id: sid_reset_ask.clone(),
                    kind: SandboxConfirmKind::Reset,
                })
            };
        },
    ));

    let sid_del_ask = sid.clone();
    let delete_btn = if is_row_busy {
        compact_icon_btn_disabled(
            format!("sandbox-delete-{sid}"),
            &icons::TRASH,
            12.0,
            "Delete",
            true,
            k,
            t,
            |_| {},
        )
    } else {
        danger_compact_icon_btn(
            format!("sandbox-delete-{sid}"),
            &icons::TRASH,
            12.0,
            "Delete",
            k,
            t,
            move |st: &mut DesktopState| {
                let already = st.sandbox_ui.confirming.as_ref().is_some_and(|c| {
                    c.id == sid_del_ask && c.kind == SandboxConfirmKind::Delete
                });
                st.sandbox_ui.confirming = if already {
                    None
                } else {
                    Some(SandboxConfirm {
                        id: sid_del_ask.clone(),
                        kind: SandboxConfirmKind::Delete,
                    })
                };
            },
        )
    };
    actions = actions.child(delete_btn);

    let head = row()
        .key(format!("sandbox-head-{idx}-{sid}"))
        .w_full()
        .min_w(0.0)
        .gap(10.0)
        .flex_wrap()
        .items_center()
        .child(
            col()
                .grow(1.0)
                .fluid()
                .gap(4.0)
                .child(
                    row()
                        .w_full()
                        .min_w(0.0)
                        .gap(8.0)
                        .flex_wrap()
                        .items_center()
                        .child(
                            text(&sb.name)
                                .key(format!("sandbox-name-{sid}"))
                                .font(k.ty.ui_medium)
                                .color(t.text)
                                .flow(),
                        )
                        .child(render_sandbox_state_chip(&sid, &sb.state, k, t)),
                )
                .child(
                    text(meta_text)
                        .key(format!("sandbox-meta-{sid}"))
                        .font(k.ty.small)
                        .color(t.muted)
                        .flow(),
                )
                .child(
                    text(source_text)
                        .key(format!("sandbox-source-{sid}"))
                        .font(k.ty.small)
                        .color(t.muted)
                        .flow(),
                ),
        )
        .child(actions);

    let mut card = col()
        .key(format!("sandbox-card-{idx}-{sid}"))
        .w_full()
        .min_w(0.0)
        .padding(12.0)
        .gap(8.0)
        .radius(t.r_card)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .child(head);

    if let Some(kind) = confirm_kind {
        let prompt = match kind {
            SandboxConfirmKind::Reset => "Erase /workspace and re-seed?",
            SandboxConfirmKind::Delete => "Delete sandbox and archive its session?",
        };
        let confirm_label = match (kind, busy_kind) {
            (SandboxConfirmKind::Reset, Some(SandboxRowAction::Reset)) => "Resetting…",
            (SandboxConfirmKind::Delete, Some(SandboxRowAction::Delete)) => "Deleting…",
            (SandboxConfirmKind::Reset, _) => "Reset",
            (SandboxConfirmKind::Delete, _) => "Delete",
        };
        let sid_go = sid.clone();
        let confirm_btn = if is_row_busy {
            compact_icon_btn_disabled(
                format!("sandbox-confirm-go-{sid}"),
                &icons::TRASH,
                12.0,
                confirm_label,
                true,
                k,
                t,
                |_| {},
            )
        } else {
            danger_compact_icon_btn(
                format!("sandbox-confirm-go-{sid}"),
                if kind == SandboxConfirmKind::Reset {
                    &icons::RELOAD
                } else {
                    &icons::TRASH
                },
                12.0,
                confirm_label,
                k,
                t,
                move |st: &mut DesktopState| {
                    if st.sandbox_ui.row_busy.contains_key(&sid_go) {
                        return;
                    }
                    st.sandbox_ui.confirming = None;
                    st.sandbox_ui.row_errors.remove(&sid_go);
                    match kind {
                        SandboxConfirmKind::Reset => {
                            st.sandbox_ui
                                .row_busy
                                .insert(sid_go.clone(), SandboxRowAction::Reset);
                            st.send_command(BackendCommand::ResetSandbox {
                                id: sid_go.clone(),
                            });
                        }
                        SandboxConfirmKind::Delete => {
                            st.sandbox_ui
                                .row_busy
                                .insert(sid_go.clone(), SandboxRowAction::Delete);
                            st.send_command(BackendCommand::DeleteSandbox {
                                id: sid_go.clone(),
                            });
                        }
                    }
                },
            )
        };

        card = card.child(
            col()
                .key(format!("sandbox-confirm-box-{sid}"))
                .w_full()
                .min_w(0.0)
                .padding(10.0)
                .gap(8.0)
                .radius(8.0)
                .fill(t.err_soft)
                .border(1.0, t.err.alpha(0.42))
                .child(text(prompt).font(k.ty.small).color(t.text).flow())
                .child(
                    row()
                        .w_full()
                        .min_w(0.0)
                        .gap(6.0)
                        .justify_end()
                        .items_center()
                        .child(compact_btn(
                            format!("sandbox-confirm-keep-{sid}"),
                            "Keep",
                            k,
                            t,
                            |st: &mut DesktopState| {
                                st.sandbox_ui.confirming = None;
                            },
                        ))
                        .child(confirm_btn),
                ),
        );
    }

    if let Some(row_err) = s.sandbox_ui.row_errors.get(&sid) {
        card = card.child(render_error_box(
            format!("sandbox-row-error-{sid}"),
            row_err,
            k,
            t,
        ));
    }

    card
}

/// Renders the Sandbox (Gondolin) sheet modal card (`ActiveModal::Sandbox`).
pub fn render_sandbox_modal(s: &DesktopState, k: &Kit) -> El {
    let t = k.ext::<PocketTokens>();
    let refresh_btn = compact_icon_btn(
        "sandbox-refresh-btn",
        &icons::RELOAD,
        12.5,
        "Refresh",
        k,
        &t,
        |st: &mut DesktopState| {
            st.sandbox_ui.loading = true;
            st.sandbox_ui.load_error = None;
            st.send_command(BackendCommand::LoadSandboxStatus);
        },
    );

    let subtitle = match s.sandbox_ui.data.as_ref() {
        Some(data) if data.setup.running || s.sandbox_ui.setting_up => {
            "Isolated micro-VMs · Setting up…".to_string()
        }
        Some(data) if data.check.ok => {
            let n = data.sandboxes.len();
            format!(
                "Isolated micro-VMs · Ready · {n} sandbox{}",
                if n == 1 { "" } else { "es" }
            )
        }
        Some(_) => "Isolated micro-VMs · Setup required".to_string(),
        None => {
            "Isolated micro-VMs with no access to host files, browser, or credentials".to_string()
        }
    };

    let header = modal_header(
        "sandbox",
        &SANDBOX_ICON,
        "Sandbox (Gondolin)",
        Some(&subtitle),
        Some(refresh_btn),
        k,
        &t,
    );

    let mut body_inner = col()
        .key("sandbox-body-inner")
        .w_full()
        .min_w(0.0)
        .padding(14.0)
        .gap(12.0);

    match s.sandbox_ui.data.as_ref() {
        None => {
            if let Some(err) = s.sandbox_ui.load_error.as_deref() {
                body_inner = body_inner
                    .child(render_error_box("sandbox-load-error".into(), err, k, &t))
                    .child(
                        row()
                            .key("sandbox-load-error-actions")
                            .w_full()
                            .min_w(0.0)
                            .justify_end()
                            .child(compact_icon_btn(
                                "sandbox-try-again",
                                &icons::RELOAD,
                                12.5,
                                "Try again",
                                k,
                                &t,
                                |st: &mut DesktopState| {
                                    st.sandbox_ui.loading = true;
                                    st.sandbox_ui.load_error = None;
                                    st.send_command(BackendCommand::LoadSandboxStatus);
                                },
                            )),
                    );
            } else {
                body_inner = body_inner.child(
                    col()
                        .key("sandbox-loading")
                        .w_full()
                        .min_w(0.0)
                        .padding(16.0)
                        .radius(t.r_card)
                        .fill(t.card)
                        .border(1.0, t.hair)
                        .child(
                            text("Checking sandboxes…")
                                .font(k.ty.small)
                                .color(t.muted)
                                .flow(),
                        ),
                );
            }
        }
        Some(data) => {
            body_inner = body_inner.child(
                text("Isolated micro-VMs with no access to host files, browser, or credentials. Export changes as patches.")
                    .key("sandbox-lead")
                    .font(k.ty.small)
                    .color(t.muted)
                    .flow(),
            );

            if let Some(err) = s.sandbox_ui.load_error.as_deref() {
                body_inner = body_inner.child(render_error_box(
                    "sandbox-reload-error".into(),
                    &format!("Could not refresh sandbox status: {err}"),
                    k,
                    &t,
                ));
            }

            body_inner = body_inner
                .child(render_host_readiness(data, s, k, &t))
                .child(render_create_section(data, s, k, &t));

            let mut list_section = col()
                .key("sandbox-section-list")
                .w_full()
                .min_w(0.0)
                .gap(8.0)
                .child(
                    text(format!("Sandboxes ({})", data.sandboxes.len()))
                        .key("sandbox-list-title")
                        .font(k.ty.ui_medium)
                        .color(t.text),
                );

            if data.sandboxes.is_empty() {
                list_section = list_section.child(
                    col()
                        .key("sandbox-empty")
                        .w_full()
                        .min_w(0.0)
                        .padding(14.0)
                        .radius(t.r_card)
                        .fill(t.card)
                        .border(1.0, t.hair)
                        .child(
                            text("No sandboxes created yet.")
                                .font(k.ty.small)
                                .color(t.muted)
                                .flow(),
                        ),
                );
            } else {
                let mut list_col = col()
                    .key("sandbox-list")
                    .w_full()
                    .min_w(0.0)
                    .gap(10.0);
                for (idx, sb) in data.sandboxes.iter().enumerate() {
                    list_col = list_col.child(render_sandbox_card(idx, sb, data, s, k, &t));
                }
                list_section = list_section.child(list_col);
            }

            body_inner = body_inner.child(list_section);
        }
    }

    col()
        .key("sandbox-modal-card")
        .w_full()
        .min_w(0.0)
        .min_h(0.0)
        .child(header)
        .child(
            col()
                .key("sandbox-scroll")
                .w_full()
                .min_w(0.0)
                .h(540.0)
                .shrink()
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(body_inner)
                .pocket_scroll_bar(k),
        )
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use pp_protocol::types::{
        ExtensionUiModuleInfo, GondolinCheckLine, GondolinConversationRef,
        GondolinCreateSandboxResponse, GondolinHostCheck, GondolinSandbox, GondolinSandboxSource,
        GondolinSettings, GondolinSetupState, GondolinStatus,
    };
    use pp_state::{ActiveModal, AppAction};
    use rune::{Env, Key, KeyEvent, Mods, Runtime};
    use tokio::sync::mpsc;

    use crate::app_state::DesktopState;
    use crate::text_flow::check::{assert_no_horizontal_overflow, rect_of};
    use crate::ui::sheets_sandbox::{
        SandboxConfirmKind, SandboxNetworkMode, SandboxRowAction, SandboxSourceKind,
    };
    use crate::worker::{BackendCommand, BackendEvent};

    const VIEW: (f32, f32) = (1280.0, 800.0);

    fn run(st: DesktopState, size: (f32, f32)) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(st, crate::ui::render_root, size, Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.25);
        }
        rt
    }

    fn settle(rt: &mut Runtime<DesktopState>, from: f64) {
        for step in 1..=4 {
            rt.frame(from + step as f64 * 0.25);
        }
    }

    fn scroll_into_view(
        rt: &mut Runtime<DesktopState>,
        scroller_key: &str,
        target_key: &str,
        clock: &mut f64,
    ) {
        let mut trace = Vec::new();
        for iter in 0..16 {
            let scroller = rect_of(rt, scroller_key);
            let target = rect_of(rt, target_key);
            let off = rt.scroll_offset_f64(scroller_key);
            let max = rt.scroll_max_f64(scroller_key);
            trace.push(format!(
                "iter={iter} scroller={scroller:?} target={target:?} off={off:?} max={max:?}"
            ));
            if target[1] + target[3] <= scroller[1] + scroller[3] - 4.0
                && target[1] >= scroller[1] + 4.0
            {
                return;
            }
            let delta = if target[1] + target[3] > scroller[1] + scroller[3] - 4.0 {
                -((target[1] + target[3]) - (scroller[1] + scroller[3] - 32.0)).max(120.0)
            } else {
                (scroller[1] + 32.0 - target[1]).max(120.0)
            };
            rt.wheel(
                scroller[0] + 8.0,
                scroller[1] + 8.0,
                delta,
            );
            *clock += 0.1;
            settle(rt, *clock);
            *clock += 1.25;
        }
        panic!(
            "scroll_into_view({scroller_key}, {target_key}) failed:\n{}",
            trace.join("\n")
        );
    }

    fn click_key(rt: &mut Runtime<DesktopState>, key: &str, clock: &mut f64) {
        let _ = rect_of(rt, key);
        rt.click(key);
        *clock += 0.1;
        rt.frame(*clock);
        settle(rt, *clock);
        *clock += 1.25;
    }

    fn all_texts(rt: &Runtime<DesktopState>) -> Vec<String> {
        rt.elements()
            .into_iter()
            .filter(|e| !e.exiting)
            .filter_map(|e| e.text)
            .collect()
    }

    fn mock_sandbox_status() -> GondolinStatus {
        let mut conversation_by_sandbox = HashMap::new();
        conversation_by_sandbox.insert(
            "sb-alpha".into(),
            GondolinConversationRef {
                id: 42,
                archived: false,
            },
        );
        let mut cwd_by_conversation = HashMap::new();
        cwd_by_conversation.insert("1".into(), "/src/my-app".into());

        GondolinStatus {
            installed: true,
            check: GondolinHostCheck {
                ok: true,
                lines: vec![
                    GondolinCheckLine {
                        name: "kvm".into(),
                        ok: true,
                        optional: false,
                        detail: "/dev/kvm available".into(),
                    },
                    GondolinCheckLine {
                        name: "image".into(),
                        ok: true,
                        optional: false,
                        detail: "alpine-base:latest cached".into(),
                    },
                ],
                backend: Some("krun".into()),
                images: Vec::new(),
            },
            settings: GondolinSettings {
                backend: "auto".into(),
                image: "alpine-base:latest".into(),
                network_mode: "allowlist".into(),
                allowed_hosts: vec!["github.com".into()],
                memory_mb: 1024,
                cpus: 2,
                disk_mb: 4096,
                idle_minutes: 30,
            },
            sandboxes: vec![
                GondolinSandbox {
                    id: "sb-alpha".into(),
                    cwd: "gondolin://sb-alpha/workspace".into(),
                    name: "Alpha experiment".into(),
                    created_at: 1_765_000_000_000,
                    source: GondolinSandboxSource {
                        kind: "repo".into(),
                        source_path: Some("/src/my-app".into()),
                        ..Default::default()
                    },
                    network_mode: "allowlist".into(),
                    allowed_hosts: vec!["github.com".into()],
                    state: "running".into(),
                    has_snapshot: true,
                },
                GondolinSandbox {
                    id: "sb-beta".into(),
                    cwd: "gondolin://sb-beta/workspace".into(),
                    name: "Air-gapped audit".into(),
                    created_at: 1_765_000_001_000,
                    source: GondolinSandboxSource {
                        kind: "empty".into(),
                        ..Default::default()
                    },
                    network_mode: "off".into(),
                    allowed_hosts: Vec::new(),
                    state: "stopped".into(),
                    has_snapshot: false,
                },
            ],
            sandbox_by_conversation: HashMap::from([("42".into(), "sb-alpha".into())]),
            conversation_by_sandbox,
            cwd_by_conversation,
            folders: vec!["/src/my-app".into(), "/src/tools".into()],
            setup: GondolinSetupState {
                running: false,
                lines: vec!["Verified libkrun backend".into()],
                error: None,
            },
        }
    }

    fn sandbox_state(
        data: Option<GondolinStatus>,
    ) -> (DesktopState, mpsc::UnboundedReceiver<BackendCommand>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, false);
        st.app.user.role = "owner".into();
        st.app.server_meta.ui.push(ExtensionUiModuleInfo {
            module: "gondolin".into(),
            title: "Sandbox (Gondolin)".into(),
            url: "/x/gondolin/1/index.js".into(),
            tools: Vec::new(),
        });
        st.sandbox_ui.data = data;
        st.sandbox_ui.init_form_defaults(st.app.active_session);
        st.app.active_modal = Some(ActiveModal::Sandbox);
        (st, rx)
    }

    #[test]
    fn b333a_p231_sheet_lists_sandboxes() {
        let (st, _rx) = sandbox_state(Some(mock_sandbox_status()));
        let rt = run(st, VIEW);

        let joined = all_texts(&rt).join("\n");

        // Host readiness check lines and setup log render.
        assert!(joined.contains("Host readiness"), "missing Host readiness:\n{joined}");
        assert!(joined.contains("kvm: /dev/kvm available"), "missing kvm check:\n{joined}");
        assert!(
            joined.contains("Verified libkrun backend"),
            "missing setup log line:\n{joined}"
        );
        assert!(joined.contains("Sandboxes (2)"), "missing count heading:\n{joined}");

        // Both sandboxes render with names, ids, states, and network modes.
        assert!(joined.contains("Alpha experiment"), "missing sb-alpha name:\n{joined}");
        assert!(joined.contains("sb-alpha · net: allowlist"), "missing sb-alpha meta:\n{joined}");
        assert!(joined.contains("Running"), "missing Running chip:\n{joined}");

        assert!(joined.contains("Air-gapped audit"), "missing sb-beta name:\n{joined}");
        assert!(joined.contains("sb-beta · net: off"), "missing sb-beta meta:\n{joined}");
        assert!(joined.contains("Stopped"), "missing Stopped chip:\n{joined}");

        // Cards and action controls exist by key; Stop only shows for non-stopped sandboxes.
        let _ = rect_of(&rt, "sandbox-card-0-sb-alpha");
        let _ = rect_of(&rt, "sandbox-card-1-sb-beta");
        let _ = rect_of(&rt, "sandbox-open-sb-alpha");
        let _ = rect_of(&rt, "sandbox-stop-sb-alpha");
        let _ = rect_of(&rt, "sandbox-reset-sb-alpha");
        let _ = rect_of(&rt, "sandbox-delete-sb-alpha");
        let _ = rect_of(&rt, "sandbox-reset-sb-beta");
        let _ = rect_of(&rt, "sandbox-delete-sb-beta");
        assert!(
            !rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("sandbox-stop-sb-beta")),
            "stopped sandbox must not render a Stop button"
        );
        assert_no_horizontal_overflow(&rt, "sandbox", "Sandbox sheet with 2 sandboxes");
    }

    #[test]
    fn b333a_p231_delete_asks_first() {
        let (st, mut rx) = sandbox_state(Some(mock_sandbox_status()));
        let mut rt = run(st, VIEW);
        while rx.try_recv().is_ok() {}
        let mut clock = 2.0;

        scroll_into_view(&mut rt, "sandbox-scroll", "sandbox-delete-sb-beta", &mut clock);

        // First click on Delete opens inline confirmation without sending DeleteSandbox.
        click_key(&mut rt, "sandbox-delete-sb-beta", &mut clock);

        assert_eq!(
            rt.state
                .sandbox_ui
                .confirming
                .as_ref()
                .map(|c| (c.id.as_str(), c.kind)),
            Some(("sb-beta", SandboxConfirmKind::Delete))
        );
        scroll_into_view(&mut rt, "sandbox-scroll", "sandbox-confirm-box-sb-beta", &mut clock);
        let _ = rect_of(&rt, "sandbox-confirm-box-sb-beta");
        let joined = all_texts(&rt).join("\n");
        assert!(
            joined.contains("Delete sandbox and archive its session?"),
            "missing delete confirmation copy:\n{joined}"
        );
        assert!(
            rx.try_recv().is_err(),
            "pressing Delete must ask first before sending DeleteSandbox"
        );

        // Clicking Keep dismisses confirmation without deleting.
        scroll_into_view(&mut rt, "sandbox-scroll", "sandbox-confirm-keep-sb-beta", &mut clock);
        click_key(&mut rt, "sandbox-confirm-keep-sb-beta", &mut clock);
        assert_eq!(rt.state.sandbox_ui.confirming, None);
        assert!(rx.try_recv().is_err());

        // Clicking Delete again, then confirming sends DeleteSandbox { id: "sb-beta" }.
        scroll_into_view(&mut rt, "sandbox-scroll", "sandbox-delete-sb-beta", &mut clock);
        click_key(&mut rt, "sandbox-delete-sb-beta", &mut clock);
        scroll_into_view(&mut rt, "sandbox-scroll", "sandbox-confirm-go-sb-beta", &mut clock);
        click_key(&mut rt, "sandbox-confirm-go-sb-beta", &mut clock);

        assert_eq!(rt.state.sandbox_ui.confirming, None);
        assert_eq!(
            rt.state.sandbox_ui.row_busy.get("sb-beta").copied(),
            Some(SandboxRowAction::Delete)
        );
        let mut sent_delete = false;
        while let Ok(cmd) = rx.try_recv() {
            if matches!(cmd, BackendCommand::DeleteSandbox { ref id } if id == "sb-beta") {
                sent_delete = true;
            }
        }
        assert!(sent_delete, "expected DeleteSandbox for sb-beta");
    }

    #[test]
    fn b333a_p231_setup_stop_reset_create_and_sse_events() {
        let (st, mut rx) = sandbox_state(Some(mock_sandbox_status()));
        let mut rt = run(st, VIEW);
        while rx.try_recv().is_ok() {}
        let mut clock = 2.0;

        // Clicking Re-check / Update triggers StartSandboxSetup.
        click_key(&mut rt, "sandbox-setup-btn", &mut clock);
        assert!(rt.state.sandbox_ui.setting_up);
        let mut sent_setup = false;
        while let Ok(cmd) = rx.try_recv() {
            if matches!(cmd, BackendCommand::StartSandboxSetup) {
                sent_setup = true;
            }
        }
        assert!(sent_setup, "expected StartSandboxSetup");

        // SSE setup event appends lines and caps at 40; SSE changed triggers LoadSandboxStatus.
        rt.update(|s, _| {
            for i in 0..45 {
                s.apply_backend_event(BackendEvent::Server(
                    pp_protocol::ServerEvent::ExtEvent(pp_protocol::types::ExtSseEvent {
                        module: "gondolin".into(),
                        event: "setup".into(),
                        data: serde_json::json!({ "line": format!("step-{i}") }),
                    }),
                ));
            }
        });
        let setup_lines = &rt.state.sandbox_ui.data.as_ref().unwrap().setup.lines;
        assert_eq!(setup_lines.len(), 40);
        assert_eq!(setup_lines.last().map(String::as_str), Some("step-44"));
        assert!(rt.state.sandbox_ui.data.as_ref().unwrap().setup.running);

        rt.update(|s, _| {
            s.apply_backend_event(BackendEvent::Server(
                pp_protocol::ServerEvent::ExtEvent(pp_protocol::types::ExtSseEvent {
                    module: "gondolin".into(),
                    event: "changed".into(),
                    data: serde_json::Value::Null,
                }),
            ));
        });
        let mut reloaded = false;
        while let Ok(cmd) = rx.try_recv() {
            if matches!(cmd, BackendCommand::LoadSandboxStatus) {
                reloaded = true;
            }
        }
        assert!(reloaded, "gondolin changed SSE event must trigger LoadSandboxStatus");

        // Create form: choose Empty + Off, set title, and submit.
        rt.update(|s, _| {
            s.sandbox_ui.title_edit.replace_text("Clean room");
            s.sandbox_ui.source_kind = SandboxSourceKind::Empty;
            s.sandbox_ui.network_mode = SandboxNetworkMode::Off;
        });
        clock += 0.1;
        rt.frame(clock);
        scroll_into_view(&mut rt, "sandbox-scroll", "sandbox-create-btn", &mut clock);
        click_key(&mut rt, "sandbox-create-btn", &mut clock);
        let mut sent_create = false;
        while let Ok(cmd) = rx.try_recv() {
            if let BackendCommand::CreateSandbox { request } = cmd
                && request.title.as_deref() == Some("Clean room")
                && request.source == "empty"
                && request.network_mode.as_deref() == Some("off")
            {
                sent_create = true;
            }
        }
        assert!(sent_create, "expected CreateSandbox with title/source/network_mode");

        // SandboxCreated closes modal, refreshes status, and switches to the new session.
        rt.update(|s, _| {
            s.apply_backend_event(BackendEvent::SandboxCreated(Box::new(
                GondolinCreateSandboxResponse {
                    sandbox: None,
                    conversation_id: 99,
                },
            )));
        });
        assert_eq!(rt.state.app.active_modal, None);
        let mut saw_switch = false;
        let mut saw_refresh = false;
        while let Ok(cmd) = rx.try_recv() {
            match cmd {
                BackendCommand::App(AppAction::SwitchSession(Some(99))) => saw_switch = true,
                BackendCommand::LoadSandboxStatus => saw_refresh = true,
                _ => {}
            }
        }
        assert!(saw_switch, "SandboxCreated must switch to conversation 99");
        assert!(saw_refresh, "SandboxCreated must refresh sandbox status");

        // Re-open modal and test Stop + Reset confirmation on sb-alpha.
        rt.update(|s, _| {
            s.app.active_modal = Some(ActiveModal::Sandbox);
        });
        clock += 0.1;
        rt.frame(clock);
        scroll_into_view(&mut rt, "sandbox-scroll", "sandbox-stop-sb-alpha", &mut clock);
        click_key(&mut rt, "sandbox-stop-sb-alpha", &mut clock);
        let mut sent_stop = false;
        while let Ok(cmd) = rx.try_recv() {
            if matches!(cmd, BackendCommand::StopSandbox { ref id } if id == "sb-alpha") {
                sent_stop = true;
            }
        }
        assert!(sent_stop, "expected StopSandbox for sb-alpha");

        rt.update(|s, _| {
            s.apply_backend_event(BackendEvent::SandboxStopped {
                id: "sb-alpha".into(),
            });
        });
        while rx.try_recv().is_ok() {}
        clock += 0.1;
        rt.frame(clock);

        scroll_into_view(&mut rt, "sandbox-scroll", "sandbox-reset-sb-alpha", &mut clock);
        click_key(&mut rt, "sandbox-reset-sb-alpha", &mut clock);
        assert!(rx.try_recv().is_err(), "Reset must ask for confirmation first");
        scroll_into_view(&mut rt, "sandbox-scroll", "sandbox-confirm-go-sb-alpha", &mut clock);
        click_key(&mut rt, "sandbox-confirm-go-sb-alpha", &mut clock);
        let mut sent_reset = false;
        while let Ok(cmd) = rx.try_recv() {
            if matches!(cmd, BackendCommand::ResetSandbox { ref id } if id == "sb-alpha") {
                sent_reset = true;
            }
        }
        assert!(sent_reset, "expected ResetSandbox for sb-alpha after confirm");

        // Non-owner does not see Sandbox.
        rt.state.app.user.role = "editor".into();
        assert!(!crate::ui::sheets_sandbox::sandbox_available(&rt.state));
    }

    #[test]
    fn b333a_p231_menu_entry_point_and_keyboard_a11y() {
        let (mut st, mut rx) = sandbox_state(Some(GondolinStatus::default()));
        st.app.active_modal = Some(ActiveModal::SessionMenu);
        let mut rt = run(st, VIEW);
        while rx.try_recv().is_ok() {}
        let mut clock = 2.0;

        scroll_into_view(&mut rt, "session-menu-scroll", "smenu-act-sandbox", &mut clock);
        assert_no_horizontal_overflow(&rt, "session-menu-panel", "session menu with Sandbox row");
        click_key(&mut rt, "smenu-act-sandbox", &mut clock);
        assert_eq!(rt.state.app.active_modal, Some(ActiveModal::Sandbox));

        let mut sent_load = false;
        while let Ok(cmd) = rx.try_recv() {
            if matches!(cmd, BackendCommand::LoadSandboxStatus) {
                sent_load = true;
            }
        }
        assert!(sent_load, "opening Sandbox from menu must request LoadSandboxStatus");

        let joined = all_texts(&rt).join("\n");
        assert!(
            joined.contains("No sandboxes created yet."),
            "empty state copy missing:\n{joined}"
        );
        assert_no_horizontal_overflow(&rt, "sandbox", "Sandbox sheet empty state");

        // Tab reaches T-46 keyboard buttons inside the Sandbox sheet.
        let mut reached_refresh = false;
        for _ in 0..20 {
            rt.key(KeyEvent {
                key: Key::Tab,
                mods: Mods::NONE,
            });
            clock += 0.05;
            rt.frame(clock);
            if rt.presented_focus_key() == Some("sandbox-refresh-btn") {
                reached_refresh = true;
                break;
            }
        }
        assert!(
            reached_refresh,
            "Tab inside Sandbox sheet must reach sandbox-refresh-btn; focus = {:?}",
            rt.presented_focus_key()
        );
    }

    #[test]
    fn b333a_p231_long_server_text_does_not_overflow_sandbox_sheet() {
        let long = "VeryLongUnbreakableGondolinSandboxIdentifierWithoutAnySpacesAtAll_0123456789_abcdefghij";
        let mut status = mock_sandbox_status();
        status.check.lines = vec![GondolinCheckLine {
            name: long.into(),
            ok: false,
            optional: false,
            detail: long.into(),
        }];
        status.setup.lines = vec![long.into()];
        status.folders = vec![format!("/very/deep/path/{long}")];
        status.sandboxes = vec![GondolinSandbox {
            id: long.into(),
            cwd: format!("gondolin://{long}/workspace"),
            name: long.into(),
            source: GondolinSandboxSource {
                kind: "repo".into(),
                source_path: Some(format!("/src/{long}")),
                ..Default::default()
            },
            network_mode: long.into(),
            state: "running".into(),
            ..Default::default()
        }];
        let (mut st, _rx) = sandbox_state(Some(status));
        st.sandbox_ui.source_kind = SandboxSourceKind::Repo;
        st.sandbox_ui.row_errors.insert(long.into(), long.into());
        let rt = run(st, (720.0, 640.0));
        assert_no_horizontal_overflow(
            &rt,
            "sandbox",
            "Sandbox sheet with long unbreakable server text",
        );
    }
}
