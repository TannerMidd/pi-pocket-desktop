//! Each live Design stage owns one bounded command channel. Dropping the stage closes the session.
use super::{BackendEvent, cmd_design::decode_snapshot, user_facing_error};
use futures_util::StreamExt;
use pp_protocol::{
    ConversationId, PocketClient,
    types::{DesignRenderRequest, DesignSessionFrame, DesignSnapshot},
};
use serde_json::{Value, json};
use std::sync::Arc;
use tokio::sync::mpsc;

#[derive(Clone, Debug)]
pub enum DesignLiveUpdate {
    Frame {
        input: Option<mpsc::Sender<Value>>,
        image: rune::Image,
        snapshot: Box<DesignSnapshot>,
        seq: u64,
        action: String,
        result: Value,
    },
    FollowUp(String),
    StateSaved,
    Error(String),
    Closed(Option<String>),
}

type Notify = Arc<dyn Fn(BackendEvent) + Send + Sync>;

#[cfg(test)]
mod design;

pub(super) async fn start(
    client: PocketClient,
    emit: Notify,
    conv_id: ConversationId,
    serial: u64,
    request: DesignRenderRequest,
    present: bool,
) {
    let notify = move |update| {
        emit(BackendEvent::DesignLive {
            conv_id,
            serial,
            update: Box::new(update),
        })
    };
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
    tokio::spawn(async move {
        let result = if first.capabilities != if present { "present" } else { "edit" }
            || first.snapshot.artifact.as_ref().is_none_or(|a| {
                a["id"].as_str() != request.id.as_deref()
                    || a["version"].as_u64() != request.version.map(u64::from)
            }) {
            Err("Live preview returned a different design or permission level.".into())
        } else {
            run(&client, conv_id, &id, first, &notify).await
        };
        let _ = client.stop_design_session(conv_id, &id).await;
        notify(DesignLiveUpdate::Closed(result.err()));
    });
}

async fn decode(
    frame: DesignSessionFrame,
    input: Option<mpsc::Sender<Value>>,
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
    let (tx, mut rx) = mpsc::channel::<Value>(32);
    let mut seq = first.seq;
    let mut revision = first.snapshot.revision.clone();
    let initial = decode(first, Some(tx), String::new()).await?;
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
        let mut command = if let Some(command) = next.take() {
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
                && let Ok(mut more) = rx.try_recv()
            {
                if more["type"] != "input" {
                    next = Some(more);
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
                notify(decode(frame, None, action).await?);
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
                notify(DesignLiveUpdate::Error(error));
            }
        }
    }
}
