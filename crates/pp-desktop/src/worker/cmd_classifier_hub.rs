use std::sync::Arc;

use pp_protocol::PocketClient;

use super::{BackendCommand, BackendEvent, user_facing_error};

/// Runs the Classifier Hub read command (`GET /api/x/classifier-hub/activity`, P-271).
pub(super) async fn handle(
    client: PocketClient,
    emit: &Arc<dyn Fn(BackendEvent) + Send + Sync>,
    cmd: BackendCommand,
) -> Result<(), pp_protocol::ProtocolError> {
    match cmd {
        BackendCommand::LoadClassifierActivity => match client.classifier_activity().await {
            Ok(activity) => {
                emit(BackendEvent::ClassifierActivityLoaded(Box::new(activity)));
            }
            Err(err) => {
                emit(BackendEvent::ClassifierActivityFailed {
                    error: user_facing_error(&err),
                });
                return Err(err);
            }
        },
        _ => unreachable!("cmd_classifier_hub called with unexpected command"),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    use super::*;

    async fn mock_server(status: &'static str, body: &'static str) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        tokio::spawn(async move {
            if let Ok((mut sock, _)) = listener.accept().await {
                let mut buf = [0u8; 2048];
                let _ = sock.read(&mut buf).await;
                let resp = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = sock.write_all(resp.as_bytes()).await;
            }
        });
        format!("http://{addr}")
    }

    #[tokio::test]
    async fn p271_worker_loads_classifier_activity_and_reports_errors() {
        let url = mock_server(
            "200 OK",
            r#"{"startedAt":1765000000000,"totals":[{"source":"run-outcomes","answered":3,"failed":0,"timedOut":1}],"recent":[],"classifierModel":null}"#,
        )
        .await;
        let client = PocketClient::new(&url, "tok").expect("client");
        let events: Arc<Mutex<Vec<BackendEvent>>> = Arc::new(Mutex::new(Vec::new()));
        let events_cb = events.clone();
        let emit: Arc<dyn Fn(BackendEvent) + Send + Sync> = Arc::new(move |ev| {
            events_cb.lock().expect("lock").push(ev);
        });

        handle(client, &emit, BackendCommand::LoadClassifierActivity)
            .await
            .expect("ok");
        {
            let got = events.lock().expect("lock");
            assert!(matches!(
                got.as_slice(),
                [BackendEvent::ClassifierActivityLoaded(act)]
                    if act.started_at == 1_765_000_000_000 && act.totals.len() == 1
            ));
        }

        let err_url = mock_server("500 Internal Server Error", r#"{"error":"hub down"}"#).await;
        let err_client = PocketClient::new(&err_url, "tok").expect("client");
        let err_events: Arc<Mutex<Vec<BackendEvent>>> = Arc::new(Mutex::new(Vec::new()));
        let err_cb = err_events.clone();
        let emit_err: Arc<dyn Fn(BackendEvent) + Send + Sync> = Arc::new(move |ev| {
            err_cb.lock().expect("lock").push(ev);
        });
        assert!(
            handle(
                err_client,
                &emit_err,
                BackendCommand::LoadClassifierActivity
            )
            .await
            .is_err()
        );
        let got_err = err_events.lock().expect("lock");
        assert!(matches!(
            got_err.as_slice(),
            [BackendEvent::ClassifierActivityFailed { error }] if error.contains("hub down")
        ));
    }
}
