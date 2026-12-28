use super::{ActiveModal, BackendCommand, DesktopState};
use crate::worker::WidgetError;
use pp_protocol::client::widgets::{Detail, Grant, Person, Reply, Request, Share, State, Thing};
use rune::{TextEdit, Tx, WakeKey};
use uuid::Uuid;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) enum Page {
    #[default]
    Library,
    Create,
    View,
    History,
    Edit,
    Share,
    Send,
    Delete,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Expiry {
    #[default]
    Day,
    Week,
    Month,
    Never,
}

impl Expiry {
    pub(crate) fn hours(self) -> Option<u16> {
        match self {
            Self::Day => Some(24),
            Self::Week => Some(168),
            Self::Month => Some(720),
            Self::Never => None,
        }
    }
}

#[derive(Default)]
pub(crate) struct WidgetLibrary {
    pub page: Page,
    pub items: Vec<Thing>,
    pub query: TextEdit,
    pub detail: Option<Box<Detail>>,
    pub pinned: Option<u64>,
    pub version: u64,
    pub title: TextEdit,
    pub description: TextEdit,
    pub follow_latest: bool,
    pub expiry: Expiry,
    pub choosing_scope: bool,
    pub html: TextEdit,
    pub state: Option<State>,
    pub people: Vec<Person>,
    pub grants: Vec<Grant>,
    pub scope: String,
    pub scope_session: Option<u64>,
    pub share_revision: Option<u64>,
    pub access_ready: bool,
    pub shares: Vec<Share>,
    pub session: Option<u64>,
    pub message: TextEdit,
    pub error: Option<String>,
    pub pending: Option<Uuid>,
    retry: Option<(String, Uuid)>,
    poll: Option<Uuid>,
    due: f64,
    active: bool,
    reconnect: bool,
}

impl WidgetLibrary {
    fn has_share_edits(&self) -> bool {
        self.share_revision.is_some()
            && self.detail.as_ref().is_some_and(|d| {
                self.share_revision != Some(d.thing.revision)
                    || self.title.text != d.thing.name
                    || self.description.text != d.thing.description.as_deref().unwrap_or_default()
                    || self.scope != d.thing.scope
                    || self.scope_session != d.thing.conversation_id
            })
    }

    pub fn reset_share_edits(&mut self) {
        self.error = None;
        self.load_share_settings();
    }

    fn load_share_settings(&mut self) {
        if let Some(d) = &self.detail {
            self.title = TextEdit::new(&d.thing.name);
            self.description = TextEdit::new(d.thing.description.as_deref().unwrap_or_default());
            self.choosing_scope = false;
            self.scope = d.thing.scope.clone();
            self.scope_session = d.thing.conversation_id;
            self.share_revision = Some(d.thing.revision);
        }
    }
}

impl DesktopState {
    pub(crate) fn widgets_online(&self) -> bool {
        self.app.connection.is_connected()
            && !self.app.demo_mode
            && self.cmd_tx.as_ref().is_some_and(|tx| !tx.is_closed())
            && self.widget_scope.as_ref().is_some_and(|scope| {
                !scope.person.is_empty()
                    && !scope.connection.is_empty()
                    && scope.person == self.app.user.id
                    && Some(&scope.connection) == self.app.connection_id.as_ref()
                    && scope.server == pp_state::normalize_server_url(&self.app.server_url)
            })
    }

    /// Panes can still post bridge messages between Connected and Hello. Fail by
    /// ticket locally, rather than queuing them for whichever account signs in.
    pub(super) fn send_widget_command(&mut self, ticket: Uuid, request: Request) {
        if self.widgets_online() && let Some(scope) = self.widget_scope.clone() {
            self.send_command(BackendCommand::Widget {
                scope,
                ticket,
                request: Box::new(request),
            });
        } else {
            self.widget_result(ticket, Err("Reconnect to use Widgets.".into()));
        }
    }

    /// A reconnect can complete within one frame, without an offline tick.
    pub(super) fn disconnect_widgets(&mut self) -> bool {
        self.widget_index.disconnect();
        let w = &mut self.widgets;
        w.poll = None;
        w.people.clear();
        w.reconnect = true;
        if w.pending.take().is_some() {
            w.error = Some("Connection lost. Check saved changes before retrying.".into());
            return true;
        }
        false
    }

    #[cfg(test)]
    pub(crate) fn confirm_widget_connection(&mut self, connection: &str) {
        self.app.connection = pp_state::ConnectionStatus::Connected {
            url: self.app.server_url.clone(),
        };
        self.app.connection_id = Some(connection.into());
        self.widget_scope = Some(std::sync::Arc::new(crate::worker::WidgetScope {
            server: pp_state::normalize_server_url(&self.app.server_url),
            person: self.app.user.id.clone(),
            connection: connection.into(),
        }));
    }

    pub(crate) fn open_widgets(&mut self) {
        let query = std::mem::take(&mut self.widgets.query);
        *self.widgets = WidgetLibrary {
            query,
            active: true,
            ..Default::default()
        };
        self.app.active_modal = Some(ActiveModal::Widgets);
        self.widgets.pending = self.load_widget_index(true);
    }

    pub(crate) fn open_widget(&mut self, id: String, version: Option<u64>) {
        let query = std::mem::take(&mut self.widgets.query);
        *self.widgets = WidgetLibrary {
            active: true,
            query,
            pinned: version,
            page: Page::View,
            ..Default::default()
        };
        self.app.active_modal = Some(ActiveModal::Widgets);
        self.request_widget(Request::Open { id, version });
    }

    /// Runs the widget that is open: in the app, or in the system browser where the app has no web view.
    pub(crate) fn run_widget(&mut self, id: &str) {
        if crate::webview::AVAILABLE {
            self.open_pane(id.to_owned(), self.widgets.pinned);
            self.app.active_modal = None;
            return;
        }
        self.run_widget_in_browser(id);
    }

    pub(crate) fn run_widget_in_browser(&mut self, id: &str) {
        self.note_widget_open(id);
        let path = widget_path(id, self.widgets.pinned, self.app.active_session);
        crate::ext_ui::open_web_path(self, path);
    }

    /// Only an explicit Run click can start a page from the transcript.
    pub(crate) fn run_chat_widget(&mut self, id: &str, version: Option<u64>) {
        if !self.widgets_online() || !pp_state::is_widget_id(id) {
            self.app.push_notice("error", "Reconnect to run this widget.");
        } else if crate::webview::AVAILABLE {
            self.open_pane(id.into(), version);
        } else if widgets_run_from(&self.app.server_url) {
            self.note_widget_open(id);
            crate::ext_ui::open_web_path(self, widget_path(id, version, self.app.active_session));
        } else {
            self.app.push_notice("error", "Use HTTPS or a server on this computer to run a widget in the browser.");
        }
    }

    pub(crate) fn request_widget(&mut self, request: Request) {
        if !self.widgets_online()
            || self.app.active_modal != Some(ActiveModal::Widgets)
            || self.widgets.pending.is_some()
        {
            return;
        }
        let w = &mut self.widgets;
        let ticket = Uuid::new_v4();
        if matches!(request, Request::Poll { .. }) {
            w.poll = Some(ticket);
        } else {
            w.poll = None;
            w.pending = Some(ticket);
            w.error = None;
        }
        self.send_widget_command(ticket, request);
    }

    pub(crate) fn widget_page(&mut self, page: Page) {
        let w = &mut self.widgets;
        w.poll = None;
        w.error = None;
        w.page = page;
        if page == Page::Create {
            w.title = TextEdit::default();
            w.html = TextEdit::default();
        } else if page == Page::Send {
            w.session = self.app.active_session;
            w.message = TextEdit::default();
            w.retry = None;
        } else if page == Page::Share
            && let Some(d) = &w.detail
        {
            let id = d.thing.id.clone();
            w.access_ready = false;
            w.grants.clear();
            w.shares.clear();
            self.request_widget(Request::Access { id });
        }
    }

    pub(crate) fn cancel_widget(&mut self) {
        if let Some(d) = &self.widgets.detail {
            self.open_widget(d.thing.id.clone(), self.widgets.pinned);
        } else {
            self.open_widgets();
        }
    }

    pub(crate) fn save_widget(&mut self) {
        let w = &mut self.widgets;
        let name = w.title.text.trim();
        if w.html.text.trim().is_empty() || w.html.text.len() > 2 * 1024 * 1024 {
            w.error = Some("Enter HTML up to 2 MiB.".into());
            return;
        }
        let request = match (&w.page, &w.detail) {
            (Page::Create, _) if !name.is_empty() && name.encode_utf16().count() <= 80 => {
                Request::Create {
                    name: name.into(),
                    html: w.html.text.clone(),
                }
            }
            (Page::Create, _) => {
                w.error = Some("Enter a name of 1 to 80 characters.".into());
                return;
            }
            (Page::Edit, Some(d)) if d.access.capabilities.write => Request::Write {
                id: d.thing.id.clone(),
                html: w.html.text.clone(),
                expected: d.thing.newest_version,
            },
            _ => return,
        };
        self.request_widget(request);
    }

    pub(crate) fn send_widget(&mut self) {
        let w = &mut self.widgets;
        let (Some(d), Some(session)) = (&w.detail, w.session) else {
            return;
        };
        if self.app.active_session != Some(session) {
            w.error = Some("Session changed. Reopen the widget to choose a session.".into());
            return;
        }
        let json = w.message.text.trim();
        if serde_json::from_str::<serde_json::Value>(json).is_err() {
            w.error = Some("Enter a JSON value, for example {\"answer\":42}.".into());
            return;
        }
        let key = w
            .retry
            .as_ref()
            .filter(|(old, _)| old == json)
            .map(|(_, id)| *id)
            .unwrap_or_else(Uuid::new_v4);
        w.retry = Some((json.into(), key));
        let request = Request::Send {
            id: d.thing.id.clone(),
            version: w.version,
            session,
            key: key.to_string(),
            json: json.into(),
        };
        self.request_widget(request);
    }

    pub(super) fn widget_result(&mut self, ticket: Uuid, result: Result<Box<Reply>, WidgetError>) {
        let Some(result) = self.pane_result(ticket, result) else {
            return;
        };
        self.widget_index_result(ticket, result.as_deref().ok());
        if self.app.active_modal != Some(ActiveModal::Widgets) {
            return;
        }
        let w = &mut self.widgets;
        let poll = w.poll == Some(ticket);
        if poll {
            w.poll = None;
            w.due = self.now_secs + 6.;
        } else if w.pending == Some(ticket) {
            w.pending = None;
        } else {
            return;
        }
        let result = match result {
            Ok(r) => *r,
            Err(error) => {
                if w.page == Page::Share
                    && w.access_ready
                    && matches!(error.status, Some(404 | 409))
                {
                    // A mutation can miss a link, person or session. Check widget access first.
                    self.widget_page(Page::Share);
                } else if poll
                    || (w.page == Page::Share && matches!(error.status, Some(401 | 403 | 404)))
                {
                    **w = WidgetLibrary {
                        active: true,
                        ..Default::default()
                    };
                }
                self.widgets.error = Some(error.message);
                return;
            }
        };
        match result {
            Reply::List(items) => w.items = items,
            Reply::Open {
                detail,
                version,
                html,
            } => {
                let id = detail.thing.id.clone();
                w.detail = Some(detail);
                w.version = version;
                w.html = TextEdit::new(html);
                self.note_widget_open(&id);
                self.request_widget(Request::Poll { id });
            }
            Reply::Poll {
                detail,
                state,
                people,
            } => {
                if w.pinned.is_none() && detail.thing.newest_version != w.version {
                    self.open_widget(detail.thing.id.clone(), None);
                } else {
                    w.detail = Some(detail);
                    w.state = Some(state);
                    w.people = people;
                }
            }
            Reply::Access {
                grants,
                shares,
                detail,
            } => {
                // Compare against the previous detail. Never rebase a draft onto a newer revision.
                let keep_edits = w.has_share_edits();
                w.grants = grants;
                w.shares = shares;
                let thing = detail.thing.clone();
                w.detail = Some(detail);
                w.access_ready = true;
                if !keep_edits {
                    w.load_share_settings();
                }
                self.update_widget_shortcut(&thing);
            }
            Reply::Saved(id) => {
                self.widget_index.disconnect();
                self.open_widget(id, None);
            }
            Reply::SettingsUpdated => {
                self.widget_index.disconnect();
                w.share_revision = None;
                self.widget_page(Page::Share);
            }
            Reply::AccessUpdated => self.widget_page(Page::Share),
            Reply::Sent => {
                self.app.active_modal = None;
                self.app.push_notice("info", "Widget sent to this session.");
            }
            Reply::Deleted => {
                if let Some(d) = w.detail.take() {
                    self.forget_widget_shortcut(&d.thing.id);
                }
                self.open_widgets();
            }
            // Only a running widget asks for these.
            Reply::Frame { .. } | Reply::Watch { .. } | Reply::Changed(_) | Reply::Acknowledged => {}
        }
    }

    pub(crate) fn tick_widgets(&mut self, now: f64, tx: &mut Tx) -> bool {
        const WAKE: WakeKey = WakeKey::new(0x5749_4447_4554);
        tx.cancel_wake(WAKE);
        if !self.widgets_online() {
            self.widget_index.disconnect();
        }
        if self.app.active_modal != Some(ActiveModal::Widgets) {
            if self.widgets.active {
                *self.widgets = WidgetLibrary::default();
            }
            return false;
        }
        if !self.widgets_online() {
            return self.disconnect_widgets();
        }
        if std::mem::take(&mut self.widgets.reconnect) {
            // Never replay a mutation. Retain unsent drafts for explicit review.
            match self.widgets.page {
                Page::Create | Page::Edit | Page::Send => return true,
                Page::Share => self.widget_page(Page::Share),
                _ => self.cancel_widget(),
            }
            return true;
        }
        let w = &self.widgets;
        if w.page == Page::View
            && w.pending.is_none()
            && w.poll.is_none()
            && let Some(d) = &w.detail
        {
            if now >= w.due {
                self.request_widget(Request::Poll {
                    id: d.thing.id.clone(),
                });
            } else {
                tx.wake_at_key(WAKE, w.due);
            }
        }
        false
    }
}

fn widget_origin(server: &str) -> Option<url::Url> {
    let mut url = crate::links::safe_web_url(server).filter(|u| u.scheme() == "https")?;
    url.set_path("/");
    url.set_query(None);
    url.set_fragment(None);
    Some(url)
}

pub(crate) fn signed_widget_url(server: &str, id: &str, version: Option<u64>) -> Option<String> {
    let origin = widget_origin(server)?;
    Some(origin.join(&widget_path(id, version, None)).ok()?.into())
}

pub(crate) fn share_url(server: &str, token: &str) -> Option<String> {
    if token.len() != 32 || !token.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut url = widget_origin(server)?;
    url.set_path(&crate::ext_ui::get_page(format!("/widget/share/{token}")));
    Some(url.into())
}

/// Whether a widget can run from this server: over HTTPS, or from this computer.
pub(crate) fn widgets_run_from(server: &str) -> bool {
    widget_origin(server).is_some()
        || crate::links::safe_web_url(server).is_some_and(|url| match url.host() {
            Some(url::Host::Domain(name)) => name == "localhost",
            Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
            Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
            None => false,
        })
}

fn widget_path(id: &str, version: Option<u64>, session: Option<u64>) -> String {
    let mut query = url::form_urlencoded::Serializer::new(String::new());
    query.append_pair("widget", id);
    if let Some(v) = version {
        query.append_pair("version", &v.to_string());
    }
    if let Some(s) = session {
        query.append_pair("session", &s.to_string());
    }
    format!("/?{}", query.finish())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn widgets_run_over_https_or_from_this_computer() {
        for server in [
            "https://pocket.example:123/path?token=never#private",
            "http://127.0.0.1:8787",
            "http://localhost:8787/",
            "http://[::1]:8787",
        ] {
            assert!(widgets_run_from(server), "{server}");
        }
        for server in [
            "http://pocket.example",
            "http://192.168.1.4:8787",
            "http://localhost.example",
            "https://name:key@pocket.example",
            "file:///tmp/page",
            "javascript:alert(1)",
        ] {
            assert!(!widgets_run_from(server), "{server}");
        }
        assert_eq!(
            widget_path("a&b", Some(2), Some(3)),
            "/?widget=a%26b&version=2&session=3"
        );
        assert_eq!(widget_path("a", None, None), "/?widget=a");
    }

    #[test]
    fn a_local_widget_opens_with_a_one_time_link() {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, false);
        st.app.user.role = "owner".into();
        st.widgets.pinned = Some(2);
        st.run_widget_in_browser("notes");
        let sent = std::iter::from_fn(|| rx.try_recv().ok()).find_map(|cmd| match cmd {
            BackendCommand::OpenInWebApp { target, owner } => Some((target, owner)),
            _ => None,
        });
        assert_eq!(sent, Some(("/?widget=notes&version=2".into(), true)));
        let url = crate::ext_ui::open_in_web_url(
            "http://127.0.0.1:8787",
            "/?widget=notes&version=2",
            Some("/login?once=abc"),
        );
        assert_eq!(
            url.as_deref(),
            Some("http://127.0.0.1:8787/login?once=abc&next=/%3Fwidget%3Dnotes%26version%3D2")
        );
        for base in ["http://127.0.0.1:8787/?token=never", "http://127.0.0.1:8787#never"] {
            let clean = crate::ext_ui::open_in_web_url(base, "/?widget=notes", None);
            assert_eq!(
                clean.as_deref(),
                Some("http://127.0.0.1:8787/?widget=notes"),
                "{base}"
            );
        }
    }

    #[test]
    fn a_public_link_is_for_https_only() {
        let token = "deadbeefdeadbeefdeadbeefdeadbeef";
        assert_eq!(
            share_url("https://pocket.example:123/path?token=never#private", token),
            Some(format!("https://pocket.example:123/widget/share/{token}"))
        );
        assert!(share_url("https://pocket.example", "abc").is_none());
        assert!(share_url("https://pocket.example", &"/".repeat(32)).is_none());
        for bad in ["http://pocket.example", "http://127.0.0.1:8787"] {
            assert!(share_url(bad, token).is_none());
        }
    }
}
