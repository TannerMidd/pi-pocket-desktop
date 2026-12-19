//! Readable connection text (SB-04, SC-02).
//!
//! The worker reports why a connection failed with the raw text of the transport (`reqwest`),
//! which holds the internal URL and its query string. A person must never see it. This module
//! maps that text to the words that T-09 (`user_facing_error`, TR-17) uses for the same errors,
//! and builds the error that the Connect dialog shows for a first connection that failed.

use pp_protocol::sse::AUTH_REFUSED_REASON;

/// No server answers at the address (no route, unreachable). Same words as T-09.
pub const CANNOT_REACH_SERVER: &str = "Cannot reach the server";
/// The host refused the TCP connection (X-135).
pub const CONNECTION_REFUSED: &str = "Connection refused";
/// Host name lookup failed (X-135).
pub const NO_SUCH_HOST: &str = "No such host";
/// The request took too long. Same words as T-09.
pub const REQUEST_TIMED_OUT: &str = "Request timed out";
/// Any other transport failure. Same words as T-09.
pub const CONNECTION_FAILED: &str = "Connection to the server failed";
/// The address is not an `http` or `https` URL with a host.
pub const INVALID_SERVER_ADDRESS: &str = "This is not a valid server address";
/// The server ended the event stream.
pub const SERVER_CLOSED_CONNECTION: &str = "The server closed the connection";
/// The event stream got no ping from the server in time.
pub const SERVER_STOPPED_ANSWERING: &str = "The server stopped answering";
/// The event stream broke while it was open.
pub const CONNECTION_DROPPED: &str = "The connection to the server dropped";

/// Maps the reason of a failed or dropped connection to text for a person.
///
/// Text that is readable already (a launcher message, `AUTH_REFUSED_REASON`) stays as it is.
/// The result never holds a URL, a query string, or `reqwest` words. The map is idempotent.
pub fn readable_connection_error(raw: &str) -> String {
    let text = raw.trim();
    if text.is_empty() {
        return String::new();
    }
    if text == AUTH_REFUSED_REASON {
        return text.to_string();
    }
    let lower = text.to_ascii_lowercase();
    if lower.starts_with("invalid server url")
        || lower.starts_with("invalid url")
        || lower.contains("relative url without a base")
        || lower.contains("unsupported url scheme")
        || lower.contains("missing host in url")
        || lower.contains("builder error")
    {
        return INVALID_SERVER_ADDRESS.to_string();
    }
    if lower.starts_with("stream closed by server") {
        return SERVER_CLOSED_CONNECTION.to_string();
    }
    if lower.starts_with("stream timed out") {
        return SERVER_STOPPED_ANSWERING.to_string();
    }
    if lower.starts_with("stream error") {
        return CONNECTION_DROPPED.to_string();
    }
    if let Some(status) = http_status(text) {
        return if status == 401 || status == 403 {
            AUTH_REFUSED_REASON.to_string()
        } else {
            format!("Request failed (HTTP {status})")
        };
    }
    if lower.contains("timed out") || lower.contains("timeout") {
        return REQUEST_TIMED_OUT.to_string();
    }
    if lower.contains("connection refused") {
        return CONNECTION_REFUSED.to_string();
    }
    if lower.contains("no such host")
        || lower.contains("dns error")
        || lower.contains("failed to lookup")
        || lower.contains("name or service not known")
        || lower.contains("nodename nor servname")
        || lower.contains("temporary failure in name resolution")
    {
        return NO_SUCH_HOST.to_string();
    }
    if lower.contains("error sending request")
        || lower.contains("http request failed")
        || lower.contains("cannot reach the server")
        || lower.contains("tcp connect error")
        || lower.contains("no route to host")
        || lower.contains("network is unreachable")
    {
        return CANNOT_REACH_SERVER.to_string();
    }
    if lower == "connection failed"
        || lower.contains("://")
        || lower.contains("for url")
        || lower.contains("reqwest")
        || lower.contains("hyper")
    {
        return CONNECTION_FAILED.to_string();
    }
    text.to_string()
}

/// The HTTP status in `HTTP 502 Bad Gateway: …` (the event stream) or `… (HTTP 404) …` (the
/// API client and T-09).
fn http_status(text: &str) -> Option<u16> {
    let at = if text.starts_with("HTTP ") {
        0
    } else {
        text.find("(HTTP ")? + 1
    };
    let digits: String = text[at + 5..]
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    if digits.len() != 3 {
        return None;
    }
    digits.parse().ok().filter(|s| (100..600).contains(s))
}

/// The host (and port) of a server address, for text: no scheme, no user or key, no path.
pub fn server_host_label(url: &str) -> String {
    let url = url.trim();
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let authority = &rest[..rest.find(['/', '?', '#']).unwrap_or(rest.len())];
    let host = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    if host.is_empty() {
        url.to_string()
    } else {
        host.to_string()
    }
}

/// What the Connect dialog shows when the first connection to a submitted address fails.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectFailure {
    /// One line: what went wrong, with the host (`Cannot reach 127.0.0.2:9`).
    pub title: String,
    /// A short reason and what to do.
    pub detail: String,
}

const CHECK_AND_RETRY: &str = "Check the address and your connection and try again.";

/// Builds the Connect dialog error for `url` from a readable `reason`
/// ([`readable_connection_error`]). The words follow the web app (`NETWORK_ERROR_MESSAGE`:
/// "Cannot reach the server — check your connection and try again.").
pub fn connect_failure(url: &str, reason: &str) -> ConnectFailure {
    let reason = readable_connection_error(reason);
    let host = server_host_label(url);
    if reason == AUTH_REFUSED_REASON {
        return ConnectFailure {
            title: AUTH_REFUSED_REASON.to_string(),
            detail: format!(
                "{host} answered, but did not take this access key. Enter the access key for this server and connect again."
            ),
        };
    }
    if reason == INVALID_SERVER_ADDRESS {
        return ConnectFailure {
            title: INVALID_SERVER_ADDRESS.to_string(),
            detail:
                "Use an http:// or https:// address with a host, for example http://127.0.0.1:8787."
                    .to_string(),
        };
    }
    let detail = match reason.as_str() {
        CANNOT_REACH_SERVER | "" => format!("No server answers at this address. {CHECK_AND_RETRY}"),
        CONNECTION_REFUSED => format!("Connection refused at this address. {CHECK_AND_RETRY}"),
        NO_SUCH_HOST => format!("No such host was found. {CHECK_AND_RETRY}"),
        REQUEST_TIMED_OUT => format!("The server did not answer in time. {CHECK_AND_RETRY}"),
        other => format!("{}. {CHECK_AND_RETRY}", other.trim_end_matches('.')),
    };
    ConnectFailure {
        title: format!("Cannot reach {host}"),
        detail,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RAW: &str = "error sending request for url \
        (http://127.0.0.2:9/api/events?tab=196fe701&p=4&embedder=notify)";

    #[test]
    fn connfix_sc02_raw_transport_text_maps_to_t09_words() {
        assert_eq!(readable_connection_error(RAW), CANNOT_REACH_SERVER);
        assert_eq!(
            readable_connection_error(&format!("HTTP request failed: {RAW}")),
            CANNOT_REACH_SERVER
        );
        assert_eq!(
            readable_connection_error("stream error: request or response body error"),
            CONNECTION_DROPPED
        );
        assert_eq!(
            readable_connection_error("stream closed by server"),
            SERVER_CLOSED_CONNECTION
        );
        assert_eq!(
            readable_connection_error("stream timed out waiting for server ping"),
            SERVER_STOPPED_ANSWERING
        );
        assert_eq!(
            readable_connection_error("HTTP 502 Bad Gateway: <html>oops</html>"),
            "Request failed (HTTP 502)"
        );
        assert_eq!(
            readable_connection_error("API error (HTTP 404): Not found"),
            "Request failed (HTTP 404)"
        );
        assert_eq!(
            readable_connection_error("HTTP 401 Unauthorized"),
            AUTH_REFUSED_REASON
        );
        assert_eq!(
            readable_connection_error(
                "Invalid server URL: Invalid URL: 127.0.0.2:9: relative URL without a base"
            ),
            INVALID_SERVER_ADDRESS
        );
        assert_eq!(
            readable_connection_error("something odd at https://h/api/x?y=1"),
            CONNECTION_FAILED
        );
        // Readable text stays.
        for kept in [
            AUTH_REFUSED_REASON,
            "The local server stopped (exit 42)",
            "No running local Pi Pocket server found. Connect or start one.",
        ] {
            assert_eq!(readable_connection_error(kept), kept);
        }
        assert_eq!(readable_connection_error("  "), "");
    }

    #[test]
    fn connfix_sc02_readable_text_is_idempotent() {
        for raw in [
            RAW,
            "HTTP 503 Service Unavailable",
            "stream closed by server",
            "Invalid server URL: x",
            "operation timed out",
            "The local server stopped (signal 9)",
        ] {
            let once = readable_connection_error(raw);
            assert_eq!(readable_connection_error(&once), once, "{raw}");
        }
    }

    #[test]
    fn connfix_sb04_connect_failure_names_the_host_without_key_or_path() {
        let f = connect_failure("http://127.0.0.2:9", RAW);
        assert_eq!(f.title, "Cannot reach 127.0.0.2:9");
        assert!(f.detail.contains("try again"), "{}", f.detail);
        assert!(!f.detail.contains("://"));

        let f = connect_failure(
            "https://user:secret@Pocket.example:8443/base?x=1",
            "Request timed out",
        );
        assert_eq!(f.title, "Cannot reach Pocket.example:8443");
        assert!(!f.title.contains("secret") && !f.detail.contains("secret"));
        assert!(f.detail.starts_with("The server did not answer in time."));

        let f = connect_failure("http://127.0.0.1:8787", AUTH_REFUSED_REASON);
        assert_eq!(f.title, AUTH_REFUSED_REASON);

        let f = connect_failure(
            "127.0.0.2:9",
            "Invalid server URL: relative URL without a base",
        );
        assert_eq!(f.title, INVALID_SERVER_ADDRESS);
    }

    use crate::reducer::{apply_server_event, reset_server_scope};
    use crate::state::{ActiveModal, AppState, ConnectionStatus};
    use pp_protocol::types::{NoticeEvent, NoticeLink, ServerEvent};

    fn connected(url: &str) -> AppState {
        let mut st = AppState::default();
        apply_server_event(&mut st, ServerEvent::Connected { url: url.into() });
        st
    }

    #[test]
    fn connfix_sb04_reducer_failure_of_a_try_opens_the_dialog_and_success_closes_it() {
        let mut st = connected("http://127.0.0.1:4001");
        st.connect_trial = Some("http://127.0.0.2:9".into());
        st.server_url = "http://127.0.0.2:9".into();
        apply_server_event(
            &mut st,
            ServerEvent::Reconnecting {
                attempt: 1,
                reason: RAW.into(),
            },
        );
        assert_eq!(st.active_modal, Some(ActiveModal::Connect));
        assert_eq!(st.connect_error.as_deref(), Some(CANNOT_REACH_SERVER));
        let ConnectionStatus::Reconnecting { reason, .. } = &st.connection else {
            panic!("{:?}", st.connection);
        };
        assert_eq!(reason, CANNOT_REACH_SERVER);

        apply_server_event(
            &mut st,
            ServerEvent::Connected {
                url: "http://127.0.0.2:9/".into(),
            },
        );
        assert_eq!(st.active_modal, None);
        assert_eq!(st.connect_trial, None);
        assert_eq!(st.connect_error, None);
    }

    #[test]
    fn connfix_sb04_reducer_reconnect_without_a_try_opens_no_dialog() {
        let mut st = connected("http://127.0.0.1:4001");
        apply_server_event(
            &mut st,
            ServerEvent::Reconnecting {
                attempt: 2,
                reason: RAW.into(),
            },
        );
        assert_eq!(st.active_modal, None);
        assert_eq!(st.connect_error, None);
        apply_server_event(
            &mut st,
            ServerEvent::Disconnected {
                reason: format!("HTTP request failed: {RAW}"),
            },
        );
        assert_eq!(st.active_modal, None);
        assert_eq!(
            st.connection,
            ConnectionStatus::Error {
                message: CANNOT_REACH_SERVER.into()
            }
        );
    }

    #[test]
    fn connfix_sc01_reset_server_scope_keeps_only_connection_notices() {
        let mut st = connected("http://127.0.0.1:4001");
        st.push_server_notice("info", "Pi finished · Old work", None);
        st.push_server_notice(
            "info",
            "Ada mentioned you",
            Some(NoticeLink {
                conversation_id: 7,
                sheet: Some("chat".into()),
            }),
        );
        st.push_action_notice("info", "Archived 1 session", "Undo");
        st.push_notice("info", "Copied");
        st.push_connection_notice("error", "The local server stopped (exit 1)");

        reset_server_scope(&mut st);

        let left: Vec<&str> = st.notices.iter().map(|n| n.message.as_str()).collect();
        assert_eq!(left, vec!["The local server stopped (exit 1)"]);
    }

    #[test]
    fn connfix_sc01_worker_notice_without_a_stream_is_a_connection_notice() {
        let mut st = AppState {
            connection: ConnectionStatus::Discovering,
            ..Default::default()
        };
        apply_server_event(
            &mut st,
            ServerEvent::Notice(NoticeEvent {
                level: "info".into(),
                message: "Restarting Pi Pocket server in LAN mode…".into(),
                link: None,
                server_origin: None,
            }),
        );
        assert!(st.notices.last().is_some_and(|n| n.connection));

        let mut st = connected("http://127.0.0.1:4001");
        apply_server_event(
            &mut st,
            ServerEvent::Notice(NoticeEvent {
                level: "info".into(),
                message: "Saved".into(),
                link: None,
                server_origin: None,
            }),
        );
        assert!(st.notices.last().is_some_and(|n| !n.connection));
    }

    /// SF-01: while a try keeps the working connection, a reconnect of that connection does not
    /// confirm the key of the try, does not end the try, and its failures are not the try's error.
    #[test]
    fn connfix2_sf01_working_connection_events_do_not_touch_a_try() {
        let mut st = connected("http://127.0.0.1:4001");
        st.server_tokens
            .insert("http://127.0.0.1:4001".into(), "tok-a".into());
        st.server_token = "tok-a".into();
        st.active_modal = Some(ActiveModal::Connect);
        st.connect_trial = Some("http://127.0.0.1:4001".into());
        st.connect_keeps_current = true;
        st.pending_connect_token = Some(("http://127.0.0.1:4001".into(), "tok-new".into()));

        apply_server_event(
            &mut st,
            ServerEvent::Reconnecting {
                attempt: 1,
                reason: RAW.into(),
            },
        );
        assert_eq!(st.connect_error, None, "A's failure is not the try's error");
        apply_server_event(
            &mut st,
            ServerEvent::Connected {
                url: "http://127.0.0.1:4001".into(),
            },
        );
        assert_eq!(
            st.server_tokens
                .get("http://127.0.0.1:4001")
                .map(String::as_str),
            Some("tok-a"),
            "SF-01: the key of the try waits for its own answer"
        );
        assert_eq!(st.server_token, "tok-a");
        assert!(st.pending_connect_token.is_some());
        assert_eq!(st.connect_trial.as_deref(), Some("http://127.0.0.1:4001"));
        assert_eq!(st.active_modal, Some(ActiveModal::Connect));
    }

    /// SF-02: a found key that connects is kept for its origin and marked as found; a typed key
    /// for the same origin later clears the mark.
    #[test]
    fn connfix2_sf02_connected_keeps_a_found_key_and_marks_it() {
        let mut st = AppState {
            pending_connect_token: Some(("http://127.0.0.2:45903".into(), "disc-tok".into())),
            pending_token_found: true,
            ..Default::default()
        };
        apply_server_event(
            &mut st,
            ServerEvent::Connected {
                url: "http://127.0.0.2:45903".into(),
            },
        );
        assert_eq!(
            st.server_tokens
                .get("http://127.0.0.2:45903")
                .map(String::as_str),
            Some("disc-tok")
        );
        assert!(st.found_token_origins.contains("http://127.0.0.2:45903"));
        assert!(!st.pending_token_found);

        st.pending_connect_token = Some(("http://127.0.0.2:45903".into(), "typed".into()));
        apply_server_event(
            &mut st,
            ServerEvent::Connected {
                url: "http://127.0.0.2:45903/".into(),
            },
        );
        assert!(!st.found_token_origins.contains("http://127.0.0.2:45903"));
        assert_eq!(
            st.server_tokens
                .get("http://127.0.0.2:45903")
                .map(String::as_str),
            Some("typed")
        );
    }

    /// X-135: classified SSE reasons keep their specific words (connection refused, no such host,
    /// timed out) through `readable_connection_error` and `connect_failure`.
    #[test]
    fn t58_x135_readable_connection_error_words_refused_dns_and_timeout() {
        let refused = readable_connection_error("connection refused");
        assert!(
            refused.to_ascii_lowercase().contains("connection refused"),
            "X-135: refused must say connection refused, got {refused:?}"
        );
        assert_eq!(readable_connection_error(&refused), refused);

        let dns = readable_connection_error("no such host");
        assert!(
            dns.to_ascii_lowercase().contains("no such host"),
            "X-135: dns must say no such host, got {dns:?}"
        );
        assert_eq!(readable_connection_error(&dns), dns);
        assert_eq!(
            readable_connection_error("dns error: failed to lookup address information"),
            dns
        );

        let timed_out = readable_connection_error("timed out");
        assert!(
            timed_out.to_ascii_lowercase().contains("timed out"),
            "X-135: timeout must say timed out, got {timed_out:?}"
        );
        assert_eq!(readable_connection_error(&timed_out), timed_out);

        let f_refused = connect_failure("http://127.0.0.2:9", "connection refused");
        assert!(
            f_refused.detail.to_ascii_lowercase().contains("connection refused"),
            "X-135: dialog detail for refused: {:?}",
            f_refused.detail
        );
        let f_dns = connect_failure("http://nope.invalid:8787", "no such host");
        assert!(
            f_dns.detail.to_ascii_lowercase().contains("no such host"),
            "X-135: dialog detail for dns: {:?}",
            f_dns.detail
        );
    }

    /// X-162: a server-tagged notice is never promoted to a connection notice while reconnecting
    /// (so `reset_server_scope` drops it on switch), and a tagged notice for another server is
    /// dropped immediately even when not connected. Untagged connection notices keep the SC-01 rule.
    #[test]
    fn t68_x162_tagged_notice_drops_for_other_server_and_clears_on_switch() {
        let mut st = connected("http://127.0.0.1:4001");
        st.connection_id = Some("conn-a".into());

        // Server A reconnects; a tagged notice from A arrives while not Connected.
        apply_server_event(
            &mut st,
            ServerEvent::Reconnecting {
                attempt: 1,
                reason: "stream closed by server".into(),
            },
        );
        apply_server_event(
            &mut st,
            ServerEvent::Notice(NoticeEvent {
                level: "info".into(),
                message: "Saved artifact on A".into(),
                link: None,
                server_origin: Some("http://127.0.0.1:4001".into()),
            }),
        );
        assert!(
            st.notices
                .last()
                .is_some_and(|n| n.message == "Saved artifact on A" && !n.connection),
            "X-162: tagged notice of A while reconnecting must not be a connection notice: {:?}",
            st.notices
        );

        // An untagged connection notice while not Connected still counts as a connection notice.
        apply_server_event(
            &mut st,
            ServerEvent::Notice(NoticeEvent {
                level: "info".into(),
                message: "Starting Pi Pocket server…".into(),
                link: None,
                server_origin: None,
            }),
        );
        assert!(
            st.notices
                .last()
                .is_some_and(|n| n.message == "Starting Pi Pocket server…" && n.connection)
        );

        // Switch to server B: A's notice goes, the connection notice stays.
        apply_server_event(
            &mut st,
            ServerEvent::Connected {
                url: "http://127.0.0.1:4002".into(),
            },
        );
        let left: Vec<&str> = st.notices.iter().map(|n| n.message.as_str()).collect();
        assert_eq!(left, vec!["Starting Pi Pocket server…"]);

        // A late tagged notice of A arriving after switching to B is dropped (both Connected and
        // Reconnecting on B).
        apply_server_event(
            &mut st,
            ServerEvent::Notice(NoticeEvent {
                level: "info".into(),
                message: "Late notice from A while connected to B".into(),
                link: None,
                server_origin: Some("http://127.0.0.1:4001".into()),
            }),
        );
        apply_server_event(
            &mut st,
            ServerEvent::Reconnecting {
                attempt: 1,
                reason: "stream closed by server".into(),
            },
        );
        apply_server_event(
            &mut st,
            ServerEvent::Notice(NoticeEvent {
                level: "info".into(),
                message: "Late notice from A while B reconnects".into(),
                link: None,
                server_origin: Some("http://127.0.0.1:4001".into()),
            }),
        );
        let left: Vec<&str> = st.notices.iter().map(|n| n.message.as_str()).collect();
        assert_eq!(left, vec!["Starting Pi Pocket server…"]);

        // Origin matching normalizes default ports and trailing slashes.
        apply_server_event(
            &mut st,
            ServerEvent::Connected {
                url: "HTTP://Example.COM/".into(),
            },
        );
        apply_server_event(
            &mut st,
            ServerEvent::Notice(NoticeEvent {
                level: "info".into(),
                message: "Normalized origin match".into(),
                link: None,
                server_origin: Some("http://example.com:80".into()),
            }),
        );
        assert!(
            st.notices
                .iter()
                .any(|n| n.message == "Normalized origin match" && !n.connection),
            "{:?}",
            st.notices
        );
    }
}
