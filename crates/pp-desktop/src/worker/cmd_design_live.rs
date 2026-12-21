//! Each live Design stage owns one bounded command channel. Dropping the stage closes the session.
use super::{BackendEvent, cmd_design::decode_snapshot, user_facing_error};
use futures_util::StreamExt;
use pp_protocol::{
    ConversationId, PocketClient,
    types::{DesignRenderRequest, DesignSessionFrame, DesignSnapshot},
};
use serde_json::{Value, json};
use std::sync::Arc;
use tokio::sync::{Mutex, mpsc, watch};

// The client request id never goes on the server wire.
pub type LiveCommand = (u64, Value);

// A replacement stage cannot create until its predecessor's DELETE has succeeded.
#[derive(Clone, Debug, Default)]
pub struct LiveGate(Arc<Mutex<Option<(ConversationId, String)>>>);

#[derive(Clone, Debug)]
pub struct DesignLiveLease {
    gate: LiveGate,
    cancelled: watch::Receiver<()>,
}

impl LiveGate {
    pub fn lease(&self) -> (watch::Sender<()>, DesignLiveLease) {
        let (owner, cancelled) = watch::channel(());
        (
            owner,
            DesignLiveLease {
                gate: self.clone(),
                cancelled,
            },
        )
    }
}

async fn release(
    client: &PocketClient,
    active: &mut Option<(ConversationId, String)>,
) -> Result<(), String> {
    if let Some((room, id)) = active {
        match client.stop_design_session(*room, id).await {
            // A restart can erase both the session and its short-lived tombstone.
            Ok(())
            | Err(pp_protocol::ProtocolError::Api {
                status: 404 | 410, ..
            }) => *active = None,
            Err(e) => {
                return Err(format!(
                    "Could not close the previous live preview: {}",
                    user_facing_error(&e)
                ));
            }
        }
    }
    Ok(())
}

#[derive(Clone, Debug)]
pub enum DesignLiveUpdate {
    Frame {
        input: Option<mpsc::Sender<LiveCommand>>,
        request_id: u64,
        image: rune::Image,
        snapshot: Box<DesignSnapshot>,
        seq: u64,
        action: String,
        result: Value,
    },
    FollowUp(String),
    StateSaved,
    Error(String),
    Rejected {
        request_id: u64,
        reason: String,
    },
    Closed(Option<String>),
}

type Notify = Arc<dyn Fn(BackendEvent) + Send + Sync>;

#[cfg(test)]
const TEST_SESSIONS: &str = "/api/x/design/c/12/render/sessions";
#[cfg(test)]
mod design;

pub(super) async fn start(
    client: PocketClient,
    emit: Notify,
    conv_id: ConversationId,
    serial: u64,
    request: DesignRenderRequest,
    present: bool,
    mut lease: DesignLiveLease,
) {
    let notify = move |update| {
        emit(BackendEvent::DesignLive {
            conv_id,
            serial,
            update: Box::new(update),
        })
    };
    let mut active = lease.gate.0.lock_owned().await;
    if lease.cancelled.has_changed().is_err() {
        return;
    }
    if let Err(error) = release(&client, &mut active).await {
        notify(DesignLiveUpdate::Closed(Some(error)));
        return;
    }
    if lease.cancelled.has_changed().is_err() {
        return;
    }
    // Always collect the id of an in-flight create, even after the user leaves.
    let first = match client
        .create_design_session(conv_id, &request, present)
        .await
    {
        Ok(frame) => frame,
        Err(e) => {
            notify(DesignLiveUpdate::Closed(Some(user_facing_error(&e))));
            return;
        }
    };
    let id = first.session_id.clone();
    *active = Some((conv_id, id.clone()));
    tokio::spawn(async move {
        let result = if first.capabilities != if present { "present" } else { "edit" }
            || first.snapshot.artifact.as_ref().is_none_or(|a| {
                a["id"].as_str() != request.id.as_deref()
                    || a["version"].as_u64() != request.version.map(u64::from)
            }) {
            Err("Live preview returned a different design or permission level.".into())
        } else {
            tokio::select! {
                biased;
                _ = lease.cancelled.changed() => Ok(()),
                result = run(&client, conv_id, &id, first, &notify) => result,
            }
        };
        let cleanup = release(&client, &mut active).await;
        notify(DesignLiveUpdate::Closed(cleanup.and(result).err()));
    });
}

async fn decode(
    frame: DesignSessionFrame,
    input: Option<mpsc::Sender<LiveCommand>>,
    request_id: u64,
    action: String,
) -> Result<DesignLiveUpdate, String> {
    let (image, snapshot) = tokio::task::spawn_blocking(move || decode_snapshot(frame.snapshot))
        .await
        .map_err(|_| "Live preview decoder stopped")??;
    Ok(DesignLiveUpdate::Frame {
        image,
        snapshot,
        seq: frame.seq,
        input,
        request_id,
        action,
        result: frame.result,
    })
}

async fn run(
    client: &PocketClient,
    room: ConversationId,
    id: &str,
    first: DesignSessionFrame,
    notify: &(impl Fn(DesignLiveUpdate) + Sync),
) -> Result<(), String> {
    let (tx, mut rx) = mpsc::channel::<LiveCommand>(32);
    let mut seq = first.seq;
    let mut revision = first.snapshot.revision.clone();
    let initial = decode(first, Some(tx), 0, String::new()).await?;
    let stream = client
        .stream_design_session(room, id, Some(seq))
        .await
        .map_err(|e| user_facing_error(&e))?;
    futures_util::pin_mut!(stream);
    notify(initial);
    let mut last_event = seq;
    let mut next = None;
    loop {
        if rx.is_closed() {
            return Ok(());
        }
        let (request_id, mut command) = if let Some(command) = next.take() {
            command
        } else {
            tokio::select! {
                command=rx.recv()=>match command {Some(c)=>c,None=>return Ok(())},
                event=stream.next()=>{
                    let event=event.ok_or("Live preview stream ended.")?.map_err(|e|user_facing_error(&e))?;
                    if event.session_id!=id || event.seq<=last_event {continue;}
                    last_event=event.seq;
                    match event.kind.as_str() {
                        "closed"=>return Err(format!("Preview closed: {}.",event.payload["reason"].as_str().unwrap_or("expired"))),
                        "follow-up"=>if let Some(text)=event.payload["text"].as_str().filter(|s| !s.is_empty() && s.chars().count()<=2000){notify(DesignLiveUpdate::FollowUp(text.to_owned()));},
                        "state" if event.payload["op"]=="set"=>notify(DesignLiveUpdate::StateSaved),
                        "error"=>if let Some(reason)=event.payload["message"].as_str(){notify(DesignLiveUpdate::Error(reason.chars().take(300).collect()));},
                        _=>{}
                    }
                    continue;
                }
            }
        };
        let action = command["type"].as_str().unwrap_or_default().to_owned();
        if action == "input" {
            let mut events = vec![command["event"].take()];
            while events.len() < 16
                && let Ok((more_id, mut more)) = rx.try_recv()
            {
                if more["type"] != "input" {
                    next = Some((more_id, more));
                    break;
                }
                let event = more["event"].take();
                if event["kind"] == "move" && events.last().is_some_and(|e| e["kind"] == "move") {
                    events.pop();
                }
                events.push(event);
            }
            command = json!({"type":"input","events":events});
        }
        if rx.is_closed() {
            return Ok(());
        }
        match client
            .command_design_session(room, id, &command, &revision)
            .await
        {
            Ok(frame) => {
                if frame.seq <= seq
                    || frame.snapshot.revision.is_empty()
                    || frame.snapshot.render_key.is_empty()
                {
                    return Err("Live preview returned an outdated frame.".into());
                }
                seq = frame.seq;
                revision = frame.snapshot.revision.clone();
                notify(decode(frame, None, request_id, action).await?);
            }
            Err(e) => {
                let error = user_facing_error(&e);
                if !matches!(
                    e,
                    pp_protocol::ProtocolError::Api {
                        status: 400 | 404 | 413 | 429,
                        ..
                    }
                ) {
                    return Err(error);
                }
                notify(DesignLiveUpdate::Rejected {
                    request_id,
                    reason: error,
                });
            }
        }
    }
}
