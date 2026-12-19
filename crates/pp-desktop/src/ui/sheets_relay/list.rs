//! Relay sheet list view: connector cards, status, on/off toggle, and inline delete confirm
//! (`pi-pocket/src/server/extensions/pocket-relay/index.js:18-31, 196-342, 689-696`).

use std::time::{SystemTime, UNIX_EPOCH};

use pp_protocol::types::{
    RelayConnectorInput, RelayConnectorStatus, RelayConnectorView, RelayConnectorsResponse,
};
use rune::{Color, El, ScrollSpec, col, el, row, text};
use rune_kit::{Kit, headless};

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketScrollBar, PocketTokens};
use crate::ui::icons;
use crate::ui::sheets_settings::widgets::{
    compact_btn, compact_icon_btn, danger_compact_icon_btn, modal_header, primary_icon_btn,
    sheet_button, sheet_toggle,
};
use crate::worker::BackendCommand;

use super::RELAY_ICON;

pub(super) fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn format_age_ms(timestamp_ms: u64, now_ms: u64) -> String {
    let diff = now_ms.saturating_sub(timestamp_ms);
    const MINUTE: u64 = 60 * 1000;
    const HOUR: u64 = 60 * MINUTE;
    const DAY: u64 = 24 * HOUR;
    if diff < MINUTE {
        "just now".to_string()
    } else if diff < HOUR {
        format!("{}m ago", diff / MINUTE)
    } else if diff < DAY {
        format!("{}h ago", diff / HOUR)
    } else {
        format!("{}d ago", diff / DAY)
    }
}

/// Builds a `PUT` body from an existing connector view with `enabled` flipped (`pocket-relay/index.js:41-53`).
/// Secrets are left empty so existing secrets stay untouched on the server.
fn input_with_enabled(connector: &RelayConnectorView, enabled: bool) -> RelayConnectorInput {
    RelayConnectorInput {
        name: connector.name.clone(),
        kind: connector.kind.clone(),
        enabled,
        target: connector.target,
        instructions: connector.instructions.clone(),
        owner_ids: connector.owner_ids.clone(),
        mention_only: connector.mention_only,
        per_hour: connector.per_hour,
        per_author: connector.per_author,
        values: connector.values.clone(),
        secrets: Default::default(),
    }
}

/// Human label and colors for a connector status state (`pocket-relay/index.js:18-26`).
fn state_style<'a>(state: &'a str, t: &PocketTokens) -> (&'a str, Color, Color, Color) {
    match state {
        "off" => ("Off", t.muted, t.well, t.hair_strong),
        "starting" => ("Starting", t.brand, t.brand_soft, t.brand.alpha(0.45)),
        "running" => ("Running", t.ok, t.ok_soft, t.ok.alpha(0.45)),
        "waiting" => ("Waiting", t.warn, t.warn_soft, t.warn.alpha(0.45)),
        "failed" => ("Failed", t.err, t.err_soft, t.err.alpha(0.45)),
        "stopped" => ("Stopped", t.err, t.err_soft, t.err.alpha(0.45)),
        "no-connector" => ("Not available", t.err, t.err_soft, t.err.alpha(0.45)),
        other => (
            if other.is_empty() { "Off" } else { other },
            t.muted,
            t.well,
            t.hair_strong,
        ),
    }
}

/// Extra explanation for states that need owner action (`pocket-relay/index.js:28-31`).
fn state_means(state: &str) -> Option<&'static str> {
    match state {
        "stopped" => {
            Some("It stopped on an error, such as a wrong token. Edit it to start it again.")
        }
        "no-connector" => Some("The part of Pi Pocket for this kind is not loaded."),
        _ => None,
    }
}

fn kind_label<'a>(resp: &'a RelayConnectorsResponse, kind: &'a str) -> &'a str {
    resp.kinds
        .iter()
        .find(|k| k.kind == kind)
        .map(|k| k.label.as_str())
        .filter(|l| !l.trim().is_empty())
        .unwrap_or(kind)
}

pub(super) fn session_label(resp: &RelayConnectorsResponse, target: u64) -> String {
    match resp.sessions.iter().find(|s| s.id == target) {
        Some(session) if session.archived => format!("{} (archived)", session.title),
        Some(session) => session.title.clone(),
        None => format!("Session {target} (gone)"),
    }
}

fn render_status_chip(id: &str, status: &RelayConnectorStatus, k: &Kit, t: &PocketTokens) -> El {
    let (label, fg, bg, border) = state_style(&status.state, t);
    row()
        .key(format!("relay-status-chip-{id}"))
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

pub(super) fn render_switch(
    key: String,
    name: &str,
    on: bool,
    disabled: bool,
    k: &Kit,
    t: &PocketTokens,
    on_toggle: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let track = row()
        .w(36.0)
        .h(20.0)
        .px(2.5)
        .items_center()
        .justify_start()
        .radius(t.r_pill)
        .fill(if on { t.brand_fill } else { t.well })
        .border(1.0, if on { t.brand_fill } else { t.hair_strong })
        .child(if on { el().grow(1.0) } else { el() })
        .child(
            el().size(13.0, 13.0)
                .radius(t.r_pill)
                .fill(if on { t.brand_fill_ink } else { t.muted }),
        );

    let body = row()
        .key(key)
        .px(6.0)
        .py(3.0)
        .gap(6.0)
        .items_center()
        .radius(t.r_control)
        .hover_fill(if disabled {
            Color::TRANSPARENT
        } else {
            k.c.hover
        })
        .child(
            text(if on { "On" } else { "Off" })
                .font(k.ty.small_medium)
                .color(if on { t.brand } else { t.muted }),
        )
        .child(track);

    let a11y_label = format!("Toggle {name}");
    if disabled {
        headless::Button::new(k.disabled_dim(body, true))
            .label(a11y_label)
            .disabled(true)
            .build()
    } else {
        sheet_toggle(body, a11y_label, None, on, k, on_toggle)
    }
}

pub(super) fn render_error_box(key: String, message: &str, k: &Kit, t: &PocketTokens) -> El {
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

pub(super) fn render_status_block(
    connector: &RelayConnectorView,
    now_ms: u64,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let status = &connector.status;
    let mut status_line = row()
        .key(format!("relay-status-line-{}", connector.id))
        .w_full()
        .min_w(0.0)
        .gap(8.0)
        .flex_wrap()
        .items_center()
        .child(render_status_chip(&connector.id, status, k, t));

    if let Some(status_text) = status
        .text
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        status_line = status_line.child(
            text(status_text)
                .key(format!("relay-status-text-{}", connector.id))
                .font(k.ty.small)
                .color(t.muted)
                .flow(),
        );
    }

    let mut block = col()
        .key(format!("relay-status-{}", connector.id))
        .w_full()
        .min_w(0.0)
        .gap(6.0)
        .child(status_line);

    if let Some(means) = state_means(&status.state) {
        block = block.child(
            text(means)
                .key(format!("relay-status-means-{}", connector.id))
                .font(k.ty.small)
                .color(t.muted)
                .flow(),
        );
    }

    if let Some(last_err) = status
        .last_error
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let mut err_col = col()
            .key(format!("relay-last-error-{}", connector.id))
            .w_full()
            .min_w(0.0)
            .px(10.0)
            .py(7.0)
            .gap(2.0)
            .radius(6.0)
            .fill(t.err_soft)
            .border_sides([0.0, 0.0, 0.0, 2.0], t.err)
            .child(text(last_err).font(k.ty.small).color(t.err).flow());

        if let Some(at) = status.last_error_at.filter(|&v| v > 0) {
            err_col = err_col.child(
                text(format!("Last error, {}", format_age_ms(at, now_ms)))
                    .font(k.ty.small)
                    .color(t.muted)
                    .flow(),
            );
        }
        block = block.child(err_col);
    }

    let mut counts = format!(
        "{} delivered · {} dropped · {} pending",
        status.delivered, status.dropped, status.pending
    );
    if let Some(at) = status.last_event_at.filter(|&v| v > 0) {
        counts.push_str(&format!(" · last message {}", format_age_ms(at, now_ms)));
    }

    block.child(
        text(counts)
            .key(format!("relay-counts-{}", connector.id))
            .font(k.ty.small)
            .color(t.muted)
            .flow(),
    )
}

fn render_connector_card(
    idx: usize,
    connector: &RelayConnectorView,
    resp: &RelayConnectorsResponse,
    s: &DesktopState,
    now_ms: u64,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let cid = connector.id.clone();
    let is_busy = s.relay_ui.busy_ids.contains(&cid);
    let confirm_delete = s.relay_ui.confirm_delete_id.as_deref() == Some(cid.as_str());
    let meta_text = format!(
        "{} → {}",
        kind_label(resp, &connector.kind),
        session_label(resp, connector.target)
    );

    let toggle_input = input_with_enabled(connector, !connector.enabled);
    let cid_toggle = cid.clone();
    let switch_ctrl = render_switch(
        format!("relay-toggle-{cid}"),
        &connector.name,
        connector.enabled,
        is_busy,
        k,
        t,
        move |st: &mut DesktopState| {
            st.relay_ui.busy_ids.insert(cid_toggle.clone());
            st.relay_ui.row_errors.remove(&cid_toggle);
            st.send_command(BackendCommand::ToggleRelayConnector {
                id: cid_toggle.clone(),
                input: Box::new(toggle_input.clone()),
            });
        },
    );

    let cid_edit = cid.clone();
    let edit_a11y = format!("Edit {}", connector.name);
    let edit_body = row()
        .key(format!("relay-edit-{cid}"))
        .px(9.0)
        .py(4.0)
        .gap(5.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .hover_fill(if is_busy { Color::TRANSPARENT } else { k.c.hover })
        .child(icons::svg(&icons::EDIT, 12.0, t.muted).a11y_hidden())
        .child(text("Edit").font(k.ty.small_medium).color(t.text));
    let edit_btn = sheet_button(
        edit_body,
        edit_a11y,
        is_busy,
        k,
        move |st: &mut DesktopState| {
            let Some((conn, kind)) = st.relay_ui.data.as_ref().and_then(|resp| {
                let c = resp.connectors.iter().find(|c| c.id == cid_edit)?.clone();
                let k = resp.kinds.iter().find(|k| k.kind == c.kind).cloned();
                Some((c, k))
            }) else {
                return;
            };
            st.relay_ui.open_edit_form(&conn, kind.as_ref());
        },
    );

    let cid_ask = cid.clone();
    let delete_btn = if is_busy {
        crate::ui::sheets_settings::widgets::compact_icon_btn_disabled(
            format!("relay-delete-{cid}"),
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
            format!("relay-delete-{cid}"),
            &icons::TRASH,
            12.0,
            "Delete",
            k,
            t,
            move |st: &mut DesktopState| {
                if st.relay_ui.confirm_delete_id.as_deref() == Some(cid_ask.as_str()) {
                    st.relay_ui.confirm_delete_id = None;
                } else {
                    st.relay_ui.confirm_delete_id = Some(cid_ask.clone());
                }
            },
        )
    };

    let head = row()
        .key(format!("relay-head-{idx}-{cid}"))
        .w_full()
        .min_w(0.0)
        .gap(10.0)
        .flex_wrap()
        .items_center()
        .child(
            col()
                .grow(1.0)
                .fluid()
                .gap(2.0)
                .child(
                    text(&connector.name)
                        .key(format!("relay-name-{cid}"))
                        .font(k.ty.ui_medium)
                        .color(t.text)
                        .flow(),
                )
                .child(
                    text(meta_text)
                        .key(format!("relay-meta-{cid}"))
                        .font(k.ty.small)
                        .color(t.muted)
                        .flow(),
                ),
        )
        .child(
            row()
                .key(format!("relay-actions-{cid}"))
                .gap(6.0)
                .items_center()
                .child(switch_ctrl)
                .child(edit_btn)
                .child(delete_btn),
        );

    let mut card = col()
        .key(format!("relay-card-{idx}-{cid}"))
        .w_full()
        .min_w(0.0)
        .padding(12.0)
        .gap(8.0)
        .radius(t.r_card)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .child(head)
        .child(render_status_block(connector, now_ms, k, t));

    if let Some(row_err) = s.relay_ui.row_errors.get(&cid) {
        card = card.child(render_error_box(
            format!("relay-row-error-{cid}"),
            row_err,
            k,
            t,
        ));
    }

    if confirm_delete {
        let msg = format!(
            "Remove {}? Its messages stop. This cannot be undone.",
            connector.name
        );
        let cid_go = cid.clone();
        card = card.child(
            col()
                .key(format!("relay-delete-confirm-box-{cid}"))
                .w_full()
                .min_w(0.0)
                .padding(10.0)
                .gap(8.0)
                .radius(8.0)
                .fill(t.err_soft)
                .border(1.0, t.err.alpha(0.42))
                .child(text(msg).font(k.ty.small).color(t.text).flow())
                .child(
                    row()
                        .w_full()
                        .min_w(0.0)
                        .gap(6.0)
                        .justify_end()
                        .items_center()
                        .child(compact_btn(
                            format!("relay-delete-cancel-{cid}"),
                            "Cancel",
                            k,
                            t,
                            |st: &mut DesktopState| {
                                st.relay_ui.confirm_delete_id = None;
                            },
                        ))
                        .child(danger_compact_icon_btn(
                            format!("relay-delete-confirm-{cid}"),
                            &icons::TRASH,
                            12.0,
                            "Confirm delete",
                            k,
                            t,
                            move |st: &mut DesktopState| {
                                st.relay_ui.confirm_delete_id = None;
                                st.relay_ui.busy_ids.insert(cid_go.clone());
                                st.relay_ui.row_errors.remove(&cid_go);
                                st.send_command(BackendCommand::DeleteRelayConnector {
                                    id: cid_go.clone(),
                                });
                            },
                        )),
                ),
        );
    }

    card
}

/// Renders the Relay sheet list view modal card (`RelaySheetView::List`).
pub(super) fn render_relay_list_modal(s: &DesktopState, k: &Kit) -> El {
    let t = k.ext::<PocketTokens>();
    let refresh_btn = compact_icon_btn(
        "relay-refresh-btn",
        &icons::RELOAD,
        12.5,
        "Refresh",
        k,
        &t,
        |st: &mut DesktopState| {
            st.relay_ui.loading = true;
            st.relay_ui.load_error = None;
            st.send_command(BackendCommand::LoadRelayConnectors);
        },
    );

    let subtitle = s
        .relay_ui
        .menu_hint()
        .map(|h| h.label)
        .unwrap_or_else(|| {
            "Bring messages from Discord, Telegram, Slack, and more into a session".to_string()
        });

    let header = modal_header(
        "relay",
        &RELAY_ICON,
        "Relay",
        Some(&subtitle),
        Some(refresh_btn),
        k,
        &t,
    );

    let mut body_inner = col()
        .key("relay-body-inner")
        .w_full()
        .min_w(0.0)
        .padding(14.0)
        .gap(12.0);

    match s.relay_ui.data.as_ref() {
        None => {
            if let Some(err) = s.relay_ui.load_error.as_deref() {
                body_inner = body_inner
                    .child(render_error_box("relay-load-error".into(), err, k, &t))
                    .child(
                        row()
                            .key("relay-load-error-actions")
                            .w_full()
                            .min_w(0.0)
                            .justify_end()
                            .child(compact_icon_btn(
                                "relay-try-again",
                                &icons::RELOAD,
                                12.5,
                                "Try again",
                                k,
                                &t,
                                |st: &mut DesktopState| {
                                    st.relay_ui.loading = true;
                                    st.relay_ui.load_error = None;
                                    st.send_command(BackendCommand::LoadRelayConnectors);
                                },
                            )),
                    );
            } else {
                body_inner = body_inner.child(
                    col()
                        .key("relay-loading")
                        .w_full()
                        .min_w(0.0)
                        .padding(16.0)
                        .radius(t.r_card)
                        .fill(t.card)
                        .border(1.0, t.hair)
                        .child(
                            text("Reading the connectors…")
                                .font(k.ty.small)
                                .color(t.muted)
                                .flow(),
                        ),
                );
            }
        }
        Some(resp) => {
            if let Some(err) = s.relay_ui.load_error.as_deref() {
                body_inner = body_inner.child(render_error_box(
                    "relay-reload-error".into(),
                    &format!("Could not read the list again: {err}"),
                    k,
                    &t,
                ));
            }

            if resp.connectors.is_empty() {
                body_inner = body_inner.child(
                    col()
                        .key("relay-empty")
                        .w_full()
                        .min_w(0.0)
                        .padding(16.0)
                        .gap(6.0)
                        .radius(t.r_card)
                        .fill(t.card)
                        .border(1.0, t.hair)
                        .child(
                            text("No connectors yet")
                                .font(k.ty.ui_medium)
                                .color(t.text)
                                .flow(),
                        )
                        .child(
                            text("Connect Discord, Telegram, Slack, Matrix, RSS, or HTTP to a session.")
                                .font(k.ty.small)
                                .color(t.muted)
                                .flow(),
                        )
                        .child(
                            row()
                                .key("relay-empty-actions")
                                .w_full()
                                .min_w(0.0)
                                .pt(6.0)
                                .child(primary_icon_btn(
                                    "relay-add-btn",
                                    &icons::PLUS,
                                    12.5,
                                    "Add connector",
                                    k,
                                    &t,
                                    |st: &mut DesktopState| st.relay_ui.open_kind_picker(),
                                )),
                        ),
                );
            } else {
                let now = now_ms();
                let mut list_col = col()
                    .key("relay-list")
                    .w_full()
                    .min_w(0.0)
                    .gap(10.0);
                for (idx, connector) in resp.connectors.iter().enumerate() {
                    list_col = list_col.child(render_connector_card(
                        idx, connector, resp, s, now, k, &t,
                    ));
                }
                body_inner = body_inner.child(list_col).child(
                    row()
                        .key("relay-list-footer")
                        .w_full()
                        .min_w(0.0)
                        .justify_end()
                        .child(primary_icon_btn(
                            "relay-add-btn",
                            &icons::PLUS,
                            12.5,
                            "Add connector",
                            k,
                            &t,
                            |st: &mut DesktopState| st.relay_ui.open_kind_picker(),
                        )),
                );
            }
        }
    }

    col()
        .key("relay-modal-card")
        .w_full()
        .min_w(0.0)
        .min_h(0.0)
        .child(header)
        .child(
            col()
                .key("relay-scroll")
                .w_full()
                .h(500.0)
                .shrink()
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(body_inner)
                .pocket_scroll_bar(k),
        )
}

#[cfg(test)]
mod tests {
    use pp_protocol::types::{
        ExtensionUiModuleInfo, RelayConnectorKind, RelayConnectorStatus, RelayConnectorView,
        RelayConnectorsResponse, RelaySessionRef,
    };
    use pp_state::ActiveModal;
    use rune::{Env, Key, KeyEvent, Mods, Runtime};
    use tokio::sync::mpsc;

    use crate::app_state::DesktopState;
    use crate::text_flow::check::{assert_no_horizontal_overflow, rect_of};
    use crate::ui::sheets_relay::RelayMenuHint;
    use crate::worker::BackendCommand;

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

    fn click_key(rt: &mut Runtime<DesktopState>, key: &str, clock: &mut f64) {
        let _ = rect_of(rt, key);
        rt.click(key);
        *clock += 0.1;
        rt.frame(*clock);
        settle(rt, *clock);
        *clock += 1.0;
    }

    fn mock_relay_response() -> RelayConnectorsResponse {
        RelayConnectorsResponse {
            kinds: vec![
                RelayConnectorKind {
                    kind: "discord".into(),
                    label: "Discord".into(),
                    ..Default::default()
                },
                RelayConnectorKind {
                    kind: "telegram".into(),
                    label: "Telegram".into(),
                    ..Default::default()
                },
                RelayConnectorKind {
                    kind: "rss".into(),
                    label: "RSS".into(),
                    ..Default::default()
                },
            ],
            connectors: vec![
                RelayConnectorView {
                    id: "c-discord".into(),
                    name: "Team Discord".into(),
                    kind: "discord".into(),
                    enabled: true,
                    target: 7,
                    per_hour: 30,
                    per_author: 10,
                    status: RelayConnectorStatus {
                        state: "running".into(),
                        text: Some("Connected as @pi-bot".into()),
                        delivered: 12,
                        dropped: 1,
                        pending: 0,
                        ..Default::default()
                    },
                    ..Default::default()
                },
                RelayConnectorView {
                    id: "c-telegram".into(),
                    name: "Alerts Telegram".into(),
                    kind: "telegram".into(),
                    enabled: true,
                    target: 8,
                    per_hour: 30,
                    per_author: 10,
                    status: RelayConnectorStatus {
                        state: "failed".into(),
                        last_error: Some("401 Unauthorized: invalid bot token".into()),
                        delivered: 2,
                        dropped: 0,
                        pending: 3,
                        ..Default::default()
                    },
                    ..Default::default()
                },
                RelayConnectorView {
                    id: "c-rss".into(),
                    name: "Release Feed".into(),
                    kind: "rss".into(),
                    enabled: false,
                    target: 99,
                    per_hour: 30,
                    per_author: 10,
                    status: RelayConnectorStatus {
                        state: "off".into(),
                        delivered: 0,
                        dropped: 0,
                        pending: 0,
                        ..Default::default()
                    },
                    ..Default::default()
                },
            ],
            sessions: vec![
                RelaySessionRef {
                    id: 7,
                    title: "Ops Inbox".into(),
                    archived: false,
                },
                RelaySessionRef {
                    id: 8,
                    title: "Old Alerts".into(),
                    archived: true,
                },
            ],
        }
    }

    fn relay_state(
        data: Option<RelayConnectorsResponse>,
    ) -> (DesktopState, mpsc::UnboundedReceiver<BackendCommand>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, false);
        st.app.user.role = "owner".into();
        st.app.server_meta.ui.push(ExtensionUiModuleInfo {
            module: "pocket-relay".into(),
            title: "Relay".into(),
            url: "/x/pocket-relay/1/index.js".into(),
            tools: Vec::new(),
        });
        st.relay_ui.data = data;
        st.app.active_modal = Some(ActiveModal::Relay);
        (st, rx)
    }

    fn all_texts(rt: &Runtime<DesktopState>) -> Vec<String> {
        rt.elements()
            .into_iter()
            .filter(|e| !e.exiting)
            .filter_map(|e| e.text)
            .collect()
    }

    #[test]
    fn b332a_p230_relay_sheet_lists_connectors() {
        let (st, _rx) = relay_state(Some(mock_relay_response()));
        let rt = run(st, VIEW);

        let texts = all_texts(&rt);
        let joined = texts.join("\n");

        // All 3 connectors appear with name, kind → session, status, and error.
        assert!(joined.contains("Team Discord"), "missing Discord name:\n{joined}");
        assert!(joined.contains("Discord → Ops Inbox"), "missing Discord kind/session:\n{joined}");
        assert!(joined.contains("Running"), "missing Running chip:\n{joined}");

        assert!(joined.contains("Alerts Telegram"), "missing Telegram name:\n{joined}");
        assert!(joined.contains("Telegram → Old Alerts (archived)"), "missing archived session:\n{joined}");
        assert!(joined.contains("Failed"), "missing Failed chip:\n{joined}");
        assert!(
            joined.contains("401 Unauthorized: invalid bot token"),
            "missing last error:\n{joined}"
        );

        assert!(joined.contains("Release Feed"), "missing RSS name:\n{joined}");
        assert!(joined.contains("RSS → Session 99 (gone)"), "missing gone session:\n{joined}");
        assert!(joined.contains("Off"), "missing Off chip:\n{joined}");

        // Verify all 3 cards and error box exist by key, with no horizontal overflow.
        let _ = rect_of(&rt, "relay-card-0-c-discord");
        let _ = rect_of(&rt, "relay-card-1-c-telegram");
        let _ = rect_of(&rt, "relay-card-2-c-rss");
        let _ = rect_of(&rt, "relay-last-error-c-telegram");
        assert_no_horizontal_overflow(&rt, "relay", "Relay sheet with 3 connectors");
    }

    #[test]
    fn b332a_p230_delete_asks_then_calls_delete() {
        let (st, mut rx) = relay_state(Some(mock_relay_response()));
        let mut rt = run(st, VIEW);
        while rx.try_recv().is_ok() {}
        let mut clock = 2.0;

        // First click on Delete opens inline confirmation without sending DeleteRelayConnector.
        click_key(&mut rt, "relay-delete-c-telegram", &mut clock);

        assert_eq!(
            rt.state.relay_ui.confirm_delete_id.as_deref(),
            Some("c-telegram")
        );
        let _ = rect_of(&rt, "relay-delete-confirm-box-c-telegram");
        assert!(
            rx.try_recv().is_err(),
            "pressing Delete must ask for confirmation before sending DeleteRelayConnector"
        );

        // Clicking Cancel closes confirmation without deleting.
        click_key(&mut rt, "relay-delete-cancel-c-telegram", &mut clock);
        assert_eq!(rt.state.relay_ui.confirm_delete_id, None);
        assert!(rx.try_recv().is_err());

        // Clicking Delete again, then Confirm delete sends DeleteRelayConnector { id: "c-telegram" }.
        click_key(&mut rt, "relay-delete-c-telegram", &mut clock);
        click_key(&mut rt, "relay-delete-confirm-c-telegram", &mut clock);

        assert_eq!(rt.state.relay_ui.confirm_delete_id, None);
        assert!(rt.state.relay_ui.busy_ids.contains("c-telegram"));
        let mut sent_delete = false;
        while let Ok(cmd) = rx.try_recv() {
            if matches!(cmd, BackendCommand::DeleteRelayConnector { ref id } if id == "c-telegram") {
                sent_delete = true;
            }
        }
        assert!(sent_delete, "expected DeleteRelayConnector for c-telegram");
    }

    #[test]
    fn b332a_p230_toggle_sends_update_and_menu_hint_prefers_failed_over_on() {
        let (st, mut rx) = relay_state(Some(mock_relay_response()));
        // 1 failed + 2 enabled -> menu hint reports "1 failed".
        assert_eq!(
            st.relay_ui.menu_hint(),
            Some(RelayMenuHint {
                label: "1 failed".into(),
                is_error: true,
            })
        );

        let mut rt = run(st, VIEW);
        while rx.try_recv().is_ok() {}
        let mut clock = 2.0;

        click_key(&mut rt, "relay-toggle-c-discord", &mut clock);
        let mut sent_toggle = false;
        while let Ok(cmd) = rx.try_recv() {
            if let BackendCommand::ToggleRelayConnector { id, input } = cmd
                && id == "c-discord"
                && !input.enabled
                && input.secrets.is_empty()
            {
                sent_toggle = true;
            }
        }
        assert!(sent_toggle, "expected ToggleRelayConnector with enabled=false and empty secrets");

        // Drop the failed connector -> menu hint switches to "1 on" (c-telegram gone, c-discord still enabled in cached state).
        rt.state.relay_ui.drop_connector("c-telegram");
        assert_eq!(
            rt.state.relay_ui.menu_hint(),
            Some(RelayMenuHint {
                label: "1 on".into(),
                is_error: false,
            })
        );

        // Drop remaining enabled connector -> hint disappears.
        rt.state.relay_ui.drop_connector("c-discord");
        assert_eq!(rt.state.relay_ui.menu_hint(), None);
    }

    #[test]
    fn b332a_p230_empty_state_and_menu_entry_point_and_keyboard_a11y() {
        let (mut st, mut rx) = relay_state(Some(RelayConnectorsResponse::default()));
        st.app.active_modal = Some(ActiveModal::SessionMenu);
        let mut rt = run(st, VIEW);
        while rx.try_recv().is_ok() {}
        let mut clock = 2.0;

        // Scroll Relay row into the session-menu viewport, then click it to open the Relay sheet.
        for _ in 0..8 {
            let scroller = rect_of(&rt, "session-menu-scroll");
            let target = rect_of(&rt, "smenu-act-relay");
            if target[1] + target[3] <= scroller[1] + scroller[3] - 4.0
                && target[1] >= scroller[1] + 4.0
            {
                break;
            }
            let delta = (target[1] + target[3]) - (scroller[1] + scroller[3] - 32.0);
            rt.wheel(
                scroller[0] + scroller[2] * 0.5,
                scroller[1] + scroller[3] * 0.5,
                -delta.max(120.0),
            );
            clock += 0.1;
            rt.frame(clock);
            clock += 0.4;
            rt.frame(clock);
        }
        assert_no_horizontal_overflow(&rt, "session-menu-panel", "session menu with Relay row");
        click_key(&mut rt, "smenu-act-relay", &mut clock);
        assert_eq!(rt.state.app.active_modal, Some(ActiveModal::Relay));

        let mut sent_load = false;
        while let Ok(cmd) = rx.try_recv() {
            if matches!(cmd, BackendCommand::LoadRelayConnectors) {
                sent_load = true;
            }
        }
        assert!(sent_load, "opening Relay from menu must request LoadRelayConnectors");

        let joined = all_texts(&rt).join("\n");
        assert!(
            joined.contains("Connect Discord, Telegram, Slack, Matrix, RSS, or HTTP to a session."),
            "empty state copy missing:\n{joined}"
        );
        assert_no_horizontal_overflow(&rt, "relay", "Relay sheet empty state");

        // Tabbing through controls works and moves focus onto T-46 controls.
        let mut reached_refresh = false;
        for _ in 0..20 {
            rt.key(KeyEvent {
                key: Key::Tab,
                mods: Mods::NONE,
            });
            clock += 0.05;
            rt.frame(clock);
            if rt.presented_focus_key() == Some("relay-refresh-btn") {
                reached_refresh = true;
                break;
            }
        }
        assert!(
            reached_refresh,
            "Tab inside Relay sheet must reach relay-refresh-btn; focus = {:?}",
            rt.presented_focus_key()
        );
    }

    #[test]
    fn b332a_p230_long_server_text_does_not_overflow_relay_sheet() {
        let long = "VeryLongUnbreakableRelayConnectorIdentifierWithoutAnySpacesAtAll_0123456789_abcdefghij";
        let resp = RelayConnectorsResponse {
            kinds: vec![RelayConnectorKind {
                kind: "discord".into(),
                label: long.into(),
                ..Default::default()
            }],
            connectors: vec![RelayConnectorView {
                id: "c-long".into(),
                name: long.into(),
                kind: "discord".into(),
                enabled: true,
                target: 1,
                status: RelayConnectorStatus {
                    state: "stopped".into(),
                    text: Some(long.into()),
                    last_error: Some(long.into()),
                    ..Default::default()
                },
                ..Default::default()
            }],
            sessions: vec![RelaySessionRef {
                id: 1,
                title: long.into(),
                archived: false,
            }],
        };
        let (st, _rx) = relay_state(Some(resp));
        let rt = run(st, (720.0, 640.0));
        assert_no_horizontal_overflow(&rt, "relay", "Relay sheet with long unbreakable server text");
    }

    #[test]
    fn b332a_p230_menu_hint_badge_and_ext_sse_events() {
        let (mut st, mut rx) = relay_state(Some(mock_relay_response()));
        st.app.active_modal = Some(ActiveModal::SessionMenu);
        let mut rt = run(st, VIEW);
        while rx.try_recv().is_ok() {}

        let _ = rect_of(&rt, "smenu-relay-hint");
        let joined = all_texts(&rt).join("\n");
        assert!(joined.contains("1 failed"), "menu hint should show 1 failed:\n{joined}");
        assert_no_horizontal_overflow(&rt, "session-menu-panel", "session menu with Relay hint");

        // SSE status event flips Telegram from failed -> running, changing hint to "2 on".
        rt.state.apply_backend_event(crate::worker::BackendEvent::Server(
            pp_protocol::ServerEvent::ExtEvent(pp_protocol::types::ExtSseEvent {
                module: "pocket-relay".into(),
                event: "status".into(),
                data: serde_json::json!({
                    "id": "c-telegram",
                    "status": { "state": "running", "delivered": 3, "dropped": 0, "pending": 0 }
                }),
            }),
        ));
        assert_eq!(
            rt.state.relay_ui.menu_hint(),
            Some(RelayMenuHint {
                label: "2 on".into(),
                is_error: false,
            })
        );

        // SSE changed event requests a reload.
        rt.state.apply_backend_event(crate::worker::BackendEvent::Server(
            pp_protocol::ServerEvent::ExtEvent(pp_protocol::types::ExtSseEvent {
                module: "pocket-relay".into(),
                event: "changed".into(),
                data: serde_json::Value::Null,
            }),
        ));
        let mut reloaded = false;
        while let Ok(cmd) = rx.try_recv() {
            if matches!(cmd, BackendCommand::LoadRelayConnectors) {
                reloaded = true;
            }
        }
        assert!(reloaded, "pocket-relay changed SSE event must trigger LoadRelayConnectors");

        // Non-owner does not see Relay.
        rt.state.app.user.role = "editor".into();
        assert!(!crate::ui::sheets_relay::relay_available(&rt.state));
    }
}
