//! Server version warning (X-01): a banner at the top of the main pane when the connected Pi Pocket
//! server reports a version outside `pp_protocol::compat::SUPPORTED_SERVER_RANGE`.

use pp_protocol::compat::{ServerCompat, check_server_version};
use pp_state::ConnectionStatus;
use rune::{Cursor, El, row, text};
use rune_kit::Kit;

use super::icons;
use crate::app_state::DesktopState;
use crate::theme_kit::PocketTokens;

/// The compatibility of the connected server, or `None` before the server's `hello` arrives, while
/// the connection is down, and in demo mode.
pub fn connected_server_compat(s: &DesktopState) -> Option<ServerCompat> {
    if s.app.demo_mode
        || s.app.connection_id.is_none()
        || !matches!(s.app.connection, ConnectionStatus::Connected { .. })
    {
        return None;
    }
    Some(check_server_version(
        s.app.server_meta.pocket_version.as_deref(),
    ))
}

/// The key that a dismissal is stored under: the version the server reports (empty when none).
fn dismiss_key(s: &DesktopState) -> String {
    s.app
        .server_meta
        .pocket_version
        .as_deref()
        .map(str::trim)
        .unwrap_or_default()
        .to_string()
}

/// The banner text, or `None` when the server is supported or the user dismissed the warning for
/// this server version.
pub fn server_compat_banner_text(s: &DesktopState) -> Option<String> {
    let warning = connected_server_compat(s)?.warning()?;
    if s.server_compat_dismissed.as_deref() == Some(dismiss_key(s).as_str()) {
        return None;
    }
    Some(warning)
}

/// The warning banner, or `None` when there is nothing to show.
pub fn render_server_compat_banner(s: &DesktopState, k: &Kit) -> Option<El> {
    let message = server_compat_banner_text(s)?;
    let t = k.ext::<PocketTokens>().into_owned();

    let dismiss = row()
        .key("server-compat-dismiss")
        .role("button")
        .label("Dismiss the server version warning")
        .help("Hide until the server version changes")
        .cursor(Cursor::Pointer)
        .hit()
        .size(24.0, 24.0)
        .center()
        .radius(t.r_control)
        .hover_fill(k.c.hover)
        .on_press(|s: &mut DesktopState| {
            s.server_compat_dismissed = Some(dismiss_key(s));
        })
        .child(icons::svg(&icons::CLOSE, 13.0, t.muted));

    Some(
        row()
            .key("server-compat-banner")
            .role("status")
            .label(message.clone())
            .w_full()
            .items_center()
            .gap(8.0)
            .px(12.0)
            .py(6.0)
            .fill(t.warn_soft)
            .border_sides([0.0, 0.0, 1.0, 0.0], t.warn.alpha(0.5))
            .child(icons::svg(&icons::ALERT, 15.0, t.warn))
            .child(
                text(message)
                    .font(k.ty.small)
                    .color(t.text)
                    .wrap()
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0),
            )
            .child(dismiss),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use pp_protocol::compat::TESTED_SERVER_VERSION;

    fn connected(version: Option<&str>) -> DesktopState {
        let mut s = DesktopState::default();
        s.app.demo_mode = false;
        s.app.connection_id = Some("conn-1".into());
        s.app.connection = ConnectionStatus::Connected {
            url: "http://127.0.0.1:8787".into(),
        };
        s.app.server_meta.pocket_version = version.map(str::to_string);
        s
    }

    #[test]
    fn no_banner_for_a_supported_server() {
        let s = connected(Some(TESTED_SERVER_VERSION));
        assert!(connected_server_compat(&s).is_some_and(|c| c.is_supported()));
        assert_eq!(server_compat_banner_text(&s), None);
    }

    #[test]
    fn banner_for_newer_older_and_unknown_servers() {
        let newer = server_compat_banner_text(&connected(Some("9.0.0"))).unwrap();
        assert!(
            newer.contains("9.0.0") && newer.contains("newer"),
            "{newer}"
        );

        let old = connected(Some("0.1.0"));
        let older = server_compat_banner_text(&old).unwrap();
        assert!(
            older.contains("0.1.0") && older.contains("older"),
            "{older}"
        );
        assert!(matches!(
            connected_server_compat(&old),
            Some(ServerCompat::Older { .. })
        ));

        assert!(server_compat_banner_text(&connected(None)).is_some());
    }

    #[test]
    fn no_banner_before_hello_offline_or_in_demo() {
        let mut s = connected(Some("9.0.0"));
        s.app.connection_id = None;
        assert_eq!(server_compat_banner_text(&s), None);

        let mut s = connected(Some("9.0.0"));
        s.app.connection = ConnectionStatus::Disconnected;
        assert_eq!(server_compat_banner_text(&s), None);

        let mut s = connected(Some("9.0.0"));
        s.app.demo_mode = true;
        assert_eq!(server_compat_banner_text(&s), None);
    }

    #[test]
    fn dismissal_lasts_until_the_version_changes() {
        let mut s = connected(Some("9.0.0"));
        s.server_compat_dismissed = Some("9.0.0".into());
        assert_eq!(server_compat_banner_text(&s), None);
        s.app.server_meta.pocket_version = Some("9.1.0".into());
        assert!(server_compat_banner_text(&s).is_some());
    }
}
