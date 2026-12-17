use pp_state::{AppAction, ConnectionStatus};
use rune::{Color, Cursor, El, ScrollSpec, TextStyle, col, el, row, text};
use rune_kit::{Kit, ScrollBar};

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;
use crate::ui::sidebar::{ToolTrailing, render_sidebar_section_label, render_tool_row};

pub(super) fn render_account_page(s: &DesktopState, t: &PocketTokens, k: &Kit) -> El {
    let header = row()
        .key("sidebar-account-header")
        .w_full()
        .px(12.0)
        .pt(12.0)
        .pb(10.0)
        .items_center()
        .child(
            text("Account")
                .font(TextStyle::new(15.5, 650.0).lh(20.0).tracking(-0.15))
                .color(t.text),
        );

    let user_name = if s.app.user.name.trim().is_empty() {
        "Local Operator"
    } else {
        s.app.user.name.as_str()
    };
    let user_role = if s.app.user.role.trim().is_empty() {
        "member"
    } else {
        s.app.user.role.as_str()
    };

    let (conn_color, conn_bg) = match &s.app.connection {
        ConnectionStatus::Connected { .. } => (t.ok, t.ok_soft),
        ConnectionStatus::Discovering
        | ConnectionStatus::Connecting { .. }
        | ConnectionStatus::Reconnecting { .. } => (t.warn, t.warn_soft),
        ConnectionStatus::Disconnected | ConnectionStatus::Error { .. } => (t.err, t.err_soft),
    };

    let server_url = if s.app.server_url.is_empty() {
        "Not connected"
    } else {
        s.app.server_url.as_str()
    };

    let guard_status = if s.app.guard.enabled {
        let mode = s.app.guard.mode.as_deref().unwrap_or("active");
        if s.app.guard.ready {
            format!("Ready · {mode}")
        } else {
            format!("Enabled · {mode}")
        }
    } else {
        "Disabled".to_string()
    };
    let guard_color = if s.app.guard.enabled && s.app.guard.ready {
        t.ok
    } else if s.app.guard.enabled {
        t.warn
    } else {
        t.muted
    };

    let profile_section = col()
        .w_full()
        .px(10.0)
        .py(8.0)
        .gap(5.0)
        .child(
            row()
                .w_full()
                .gap(8.0)
                .items_center()
                .child(
                    text(user_name)
                        .font(TextStyle::new(13.5, 600.0).lh(18.0))
                        .color(t.text)
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .truncate(),
                )
                .child(
                    el().px(6.5)
                        .py(1.5)
                        .radius(t.r_pill)
                        .fill(t.brand_soft)
                        .fluid()
                        .child(text(user_role).font(k.ty.small_medium).color(t.brand).truncate()),
                ),
        )
        .child(
            text(format!(
                "{} team members · {} models",
                s.app.users.len(),
                s.app.models.len()
            ))
            .font(k.ty.small)
            .color(t.muted),
        );

    let connection_section = col()
        .w_full()
        .px(10.0)
        .py(6.0)
        .gap(6.0)
        .child(
            row()
                .w_full()
                .items_center()
                .justify_between()
                .child(text("Status").font(k.ty.small).color(t.muted))
                .child(
                    row()
                        .px(7.0)
                        .py(2.0)
                        .gap(5.0)
                        .items_center()
                        .radius(t.r_pill)
                        .fill(conn_bg)
                        .child(el().size(6.0, 6.0).radius(t.r_pill).fill(conn_color))
                        .child(
                            text(s.app.connection.label())
                                .font(k.ty.small_medium)
                                .color(conn_color),
                        ),
                ),
        )
        .child(
            row()
                .w_full()
                .items_center()
                .justify_between()
                .gap(8.0)
                .child(text("Endpoint").font(k.ty.small).color(t.muted))
                .child(
                    text(server_url)
                        .font(k.ty.mono)
                        .color(t.text)
                        .truncate()
                        .shrink()
                        .min_w(0.0),
                ),
        )
        .child(
            row()
                .w_full()
                .items_center()
                .justify_between()
                .child(text("Guard").font(k.ty.small).color(t.muted))
                .child(
                    text(guard_status)
                        .font(k.ty.small_medium)
                        .color(guard_color),
                ),
        );

    let mut body_inner = col()
        .w_full()
        .px(6.0)
        .py(6.0)
        .gap(2.0)
        .child(render_sidebar_section_label("OPERATOR", false, t))
        .child(profile_section)
        .child(el().w_full().h(1.0).fill(t.hair))
        .child(render_sidebar_section_label("SERVER", true, t))
        .child(connection_section);

    if let Some(usage) = &s.app.usage_summary {
        body_inner = body_inner.child(
            row()
                .w_full()
                .px(10.0)
                .py(4.0)
                .items_center()
                .justify_between()
                .gap(8.0)
                .child(text("Usage").font(k.ty.small).color(t.muted))
                .child(
                    text(usage)
                        .font(k.ty.mono)
                        .color(t.body)
                        .truncate()
                        .shrink()
                        .min_w(0.0),
                ),
        );
    }

    body_inner = body_inner
        .child(el().w_full().h(1.0).fill(t.hair))
        .child(render_sidebar_section_label("ACTIONS", true, t))
        .child(render_tool_row(
            "account-connect-server",
            &icons::GLOBE,
            "Connect / Switch Server",
            "Choose local or remote Pi Pocket server",
            ToolTrailing::None,
            t,
            |st: &mut DesktopState| st.run_named_action("connect"),
        ))
        .child(
            row()
                .key("account-restart-server")
                .w_full()
                .px(10.0)
                .py(7.0)
                .gap(10.0)
                .items_center()
                .radius(8.0)
                .fill(Color::TRANSPARENT)
                .hover_fill(t.err_soft)
                .cursor(Cursor::Pointer)
                .hit()
                .on_press(|st: &mut DesktopState| st.dispatch(AppAction::RestartServer))
                .child(
                    el().w(18.0)
                        .center()
                        .child(icons::svg(&icons::RELOAD, 15.0, t.err)),
                )
                .child(
                    col()
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .gap(1.5)
                        .child(
                            text("Restart Server")
                                .font(TextStyle::new(12.5, 540.0).lh(16.0))
                                .color(t.err)
                                .truncate(),
                        )
                        .child(
                            text("Gracefully restart the Pi Pocket daemon")
                                .font(TextStyle::new(11.0, 420.0).lh(14.5))
                                .color(t.muted)
                                .truncate(),
                        ),
                ),
        );

    let body = col()
        .key("sidebar-account-scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(body_inner)
        .scroll_bar(k);

    col()
        .key("sidebar-account-page")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(header)
        .child(el().w_full().h(1.0).fill(t.hair))
        .child(body)
}
