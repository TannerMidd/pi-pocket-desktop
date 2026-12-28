//! Widget pages outlive a connection. Never give an old page the next client's credentials.

use super::{BackendEvent, ConnectionScope, Emit, PocketClient, ServerEvent, order};
use crate::worker::{WidgetError, WidgetScope, user_facing_error};
use pp_protocol::client::widgets::Request;
use std::sync::Arc;
use uuid::Uuid;

#[cfg(test)]
mod tests;

/// Protected by the same lock that orders stream events and replies across client changes.
#[derive(Default)]
pub(super) struct ActiveConnection {
    pub number: u64,
    link: pp_protocol::sse::SseLink,
    polling: bool,
    server: Option<String>,
    widgets: Option<Arc<WidgetScope>>,
}

impl ActiveConnection {
    pub fn new(link: pp_protocol::sse::SseLink) -> Self {
        Self {
            link,
            ..Default::default()
        }
    }

    pub fn end(&mut self) {
        self.server = None;
        self.widgets = None;
    }

    pub fn observe(&mut self, event: BackendEvent) -> Option<BackendEvent> {
        match event {
            BackendEvent::Server(ServerEvent::Hello(hello)) => {
                let server = self.server.as_ref()?;
                if self.widgets.as_ref().is_none_or(|scope| {
                    scope.person != hello.user.id || scope.connection != hello.connection
                }) {
                    self.widgets = Some(Arc::new(WidgetScope {
                        server: server.clone(),
                        person: hello.user.id.clone(),
                        connection: hello.connection.clone(),
                    }));
                }
                Some(BackendEvent::SessionHello {
                    hello,
                    scope: self.widgets.clone()?,
                })
            }
            BackendEvent::Server(ServerEvent::Widget(_)) if self.widgets.is_none() => None,
            ev => {
                match &ev {
                    BackendEvent::Server(ServerEvent::Connected { url }) => {
                        // SSE resync can reconnect without Reconnecting. Long polling, however,
                        // sends Connected on every batch and resumes the same session on retry.
                        let server = pp_state::normalize_server_url(url);
                        let polling = self.link.prefer_poll();
                        if !polling || !self.polling || self.server.as_ref() != Some(&server) {
                            self.widgets = None;
                        }
                        self.polling = polling;
                        self.server = Some(server);
                    }
                    BackendEvent::Server(ServerEvent::Reconnecting { .. }) if !self.polling => {
                        self.end()
                    }
                    BackendEvent::Server(
                        ServerEvent::Closing | ServerEvent::Disconnected { .. },
                    ) => {
                        self.end();
                    }
                    _ => {}
                }
                Some(ev)
            }
        }
    }

    fn accepts(&self, scope: &Arc<WidgetScope>) -> bool {
        self.widgets
            .as_ref()
            .is_some_and(|now| Arc::ptr_eq(now, scope))
    }
}

fn reject(emit: &Emit, ticket: Uuid) {
    emit(BackendEvent::Widget {
        ticket,
        result: Err("Connection changed. Check the widget before trying again.".into()),
    });
}

impl ConnectionScope {
    pub(super) fn end_widgets(&self) {
        self.current.lock().unwrap_or_else(|e| e.into_inner()).end();
    }

    pub(super) fn run_widget(
        &self,
        ordered: &mut order::OrderedQueues,
        client: Option<PocketClient>,
        scope: Arc<WidgetScope>,
        ticket: Uuid,
        request: Box<Request>,
    ) {
        let Some(client) = client.filter(|c| {
            !scope.person.is_empty()
                && !scope.connection.is_empty()
                && scope.server == pp_state::normalize_server_url(c.base_url())
                && self
                    .current
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .accepts(&scope)
        }) else {
            return reject(&self.base, ticket);
        };
        let current = self.current.clone();
        let emit = self.base.clone();
        let lane = (!request.is_read()).then_some(order::Lane::Global);
        ordered.run(lane, async move {
            // A write might have waited behind another command, even in an old queue.
            if !current
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .accepts(&scope)
            {
                return reject(&emit, ticket);
            }
            let result = client.widget(*request).await.map(Box::new).map_err(|err| {
                let status = match &err {
                    pp_protocol::ProtocolError::Api { status, .. } => Some(*status),
                    _ => None,
                };
                let message = match status {
                    Some(404) => "Widget not found or this server does not support Widgets.".into(),
                    Some(401 | 403) => "You do not have permission for this widget action.".into(),
                    _ => user_facing_error(&err),
                };
                WidgetError { status, message }
            });
            // Hold the lock through delivery. After a switch only a local ticket failure
            // may pass, never the old server's result (including error text).
            let active = current.lock().unwrap_or_else(|e| e.into_inner());
            if active.accepts(&scope) {
                emit(BackendEvent::Widget { ticket, result });
            } else {
                reject(&emit, ticket);
            }
        });
    }
}
