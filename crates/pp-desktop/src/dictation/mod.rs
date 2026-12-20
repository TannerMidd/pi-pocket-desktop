//! Native dictation engine: microphone capture -> 16 kHz mono i16 resampler -> bounded chunker ->
//! serialized `POST /api/x/hush/listen` streaming.

pub mod capture;
pub mod chunker;
mod meter;
pub mod resampler;

pub use meter::Waveform;

use std::sync::Arc;
use std::time::{Duration, Instant};

use pp_protocol::{PocketClient, ProtocolError};
use tokio::sync::mpsc as tokio_mpsc;

use crate::worker::BackendEvent;

use self::capture::{AudioCaptureBackend, AudioCaptureHandle, CaptureState, SampleCallback};
use self::chunker::PcmChunker;
use self::resampler::{PcmResampler, encode_pcm_i16_base64};

/// Commands sent from the worker loop to an active dictation session task.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DictationControl {
    /// Stop listening cleanly: release the microphone now, flush remaining samples with `end: true`,
    /// and deliver the final transcript before ending.
    Stop,
    /// Abort immediately: release the microphone now, drop any further results, and close the
    /// server stream best-effort if one was already opened.
    Abort,
}

/// Formats a Hush HTTP/transport error into the plain notice sentence shown in the UI.
pub fn format_hush_error(err: &ProtocolError) -> String {
    match err {
        ProtocolError::Api {
            status: 409,
            message,
        } => message.trim().to_string(),
        ProtocolError::Api { message, .. } if !message.trim().is_empty() => {
            let trimmed = message.trim();
            if trimmed.starts_with("Hush:") {
                trimmed.to_string()
            } else {
                format!("Hush: {trimmed}")
            }
        }
        ProtocolError::Api { status, .. } => format!("Hush: request failed (HTTP {status})."),
        ProtocolError::Http(req_err) if req_err.is_connect() => {
            "Hush: cannot reach the server.".to_string()
        }
        ProtocolError::Http(req_err) if req_err.is_timeout() => {
            "Hush: request timed out.".to_string()
        }
        _ => format!("Hush: {err}"),
    }
}

/// Runs one native dictation session to completion on the Tokio worker.
///
/// Guarantees:
/// - Opens the microphone only when invoked and releases it immediately on stop, abort, error,
///   device loss, or task drop.
/// - Sends at most one `/api/x/hush/listen` HTTP request at a time, carrying the returned `stream`
///   ID in strict order and marking the final chunk with `end: true`.
pub async fn run_dictation_session(
    session_id: u64,
    client: PocketClient,
    backend: Arc<dyn AudioCaptureBackend>,
    mut control_rx: tokio_mpsc::UnboundedReceiver<DictationControl>,
    emit: Arc<dyn Fn(BackendEvent) + Send + Sync>,
) {
    let (sample_tx, mut sample_rx) = tokio_mpsc::unbounded_channel::<Vec<f32>>();
    let on_samples: SampleCallback = Arc::new(move |samples: &[f32]| {
        if !samples.is_empty() {
            let _ = sample_tx.send(samples.to_vec());
        }
    });

    // Opening the microphone (and waiting for the macOS permission prompt on first use) runs on a
    // blocking thread while still honoring Stop/Abort immediately.
    let open_task = tokio::task::spawn_blocking(move || backend.open(on_samples));
    tokio::pin!(open_task);

    let mut early_control: Option<DictationControl> = None;
    let opened = loop {
        tokio::select! {
            biased;
            ctrl = control_rx.recv(), if early_control.is_none() => {
                match ctrl {
                    Some(c) => {
                        early_control = Some(c);
                        if c == DictationControl::Abort {
                            emit(BackendEvent::DictationEnded { session_id });
                            return;
                        }
                    }
                    None => {
                        emit(BackendEvent::DictationEnded { session_id });
                        return;
                    }
                }
            }
            res = &mut open_task => break res,
        }
    };

    let capture: Box<dyn AudioCaptureHandle> = match opened {
        Ok(Ok(handle)) => handle,
        Ok(Err(err)) => {
            if early_control != Some(DictationControl::Abort) {
                emit(BackendEvent::DictationError {
                    session_id,
                    message: err.user_message(),
                });
            }
            emit(BackendEvent::DictationEnded { session_id });
            return;
        }
        Err(_) => {
            emit(BackendEvent::DictationError {
                session_id,
                message: "The microphone did not start.".to_string(),
            });
            emit(BackendEvent::DictationEnded { session_id });
            return;
        }
    };

    if early_control.is_some() {
        capture.stop();
        drop(capture);
        emit(BackendEvent::DictationEnded { session_id });
        return;
    }

    let spec = capture.spec();
    let mut resampler = PcmResampler::new(spec.sample_rate, spec.channels);
    let mut chunker = PcmChunker::new();
    let mut scratch_i16 = Vec::new();
    let mut capture_slot: Option<Box<dyn AudioCaptureHandle>> = Some(capture);
    let mut stream_id: Option<String> = None;
    let mut final_segments: Vec<String> = Vec::new();
    let mut flushed = false;
    let mut aborted = false;

    let mut health_tick = tokio::time::interval(Duration::from_millis(200));
    health_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

    let stop_capture = |slot: &mut Option<Box<dyn AudioCaptureHandle>>| {
        if let Some(handle) = slot.take() {
            handle.stop();
            drop(handle);
        }
    };

    let mut meter = meter::InputMeter::new(Instant::now());
    let mut ingest = |raw: &[f32], chunker: &mut PcmChunker, listening: bool| {
        scratch_i16.clear();
        resampler.push_interleaved(raw, &mut scratch_i16);
        chunker.push(&scratch_i16);
        if listening && let Some(waveform) = meter.push(&scratch_i16, Instant::now()) {
            emit(BackendEvent::DictationWaveform {
                session_id,
                waveform,
            });
        }
    };

    loop {
        // 1. Drain any ready audio samples and send chunks strictly one HTTP request at a time.
        while let Ok(raw) = sample_rx.try_recv() {
            ingest(&raw, &mut chunker, capture_slot.is_some());
        }

        while !aborted {
            let Some(chunk) = chunker.take_chunk(flushed) else {
                break;
            };

            // Stopped before any audio went out: nothing to close on the server (`hush/index.js:268`).
            if chunk.end && stream_id.is_none() && chunk.samples.is_empty() {
                stop_capture(&mut capture_slot);
                emit(BackendEvent::DictationEnded { session_id });
                return;
            }

            let pcm_b64 = encode_pcm_i16_base64(&chunk.samples);
            let answer = {
                let req = client.hush_listen(stream_id.as_deref(), &pcm_b64, chunk.end);
                tokio::pin!(req);

                loop {
                    tokio::select! {
                        biased;
                        ctrl = control_rx.recv(), if !aborted && (!flushed || !chunk.end) => {
                            match ctrl {
                                Some(DictationControl::Stop) => {
                                    stop_capture(&mut capture_slot);
                                    flushed = true;
                                }
                                Some(DictationControl::Abort) | None => {
                                    stop_capture(&mut capture_slot);
                                    aborted = true;
                                    break None;
                                }
                            }
                        }
                        res = &mut req => break Some(res),
                        // Keep the meter live even while Hush is processing the previous chunk.
                        Some(raw) = sample_rx.recv(), if !flushed => {
                            ingest(&raw, &mut chunker, true);
                        }
                    }
                }
            };

            if aborted {
                break;
            }

            match answer {
                Some(Ok(resp)) => {
                    if !resp.stream.is_empty() {
                        stream_id = Some(resp.stream);
                    }
                    final_segments.extend(resp.final_text);
                    emit(BackendEvent::DictationResult {
                        session_id,
                        final_text: final_segments.clone(),
                        partial: resp.partial,
                    });
                    if chunk.end {
                        stop_capture(&mut capture_slot);
                        emit(BackendEvent::DictationEnded { session_id });
                        return;
                    }
                }
                Some(Err(err)) => {
                    stop_capture(&mut capture_slot);
                    emit(BackendEvent::DictationError {
                        session_id,
                        message: format_hush_error(&err),
                    });
                    emit(BackendEvent::DictationEnded { session_id });
                    return;
                }
                None => break,
            }

            // Pick up any samples that arrived while the HTTP request was in flight.
            while let Ok(raw) = sample_rx.try_recv() {
                ingest(&raw, &mut chunker, capture_slot.is_some());
            }
        }

        if aborted {
            stop_capture(&mut capture_slot);
            // Best-effort close on the server so a stream slot isn't held for 30 s.
            if let Some(id) = stream_id.as_deref() {
                let _ = tokio::time::timeout(
                    Duration::from_secs(2),
                    client.hush_listen(Some(id), "", true),
                )
                .await;
            }
            emit(BackendEvent::DictationEnded { session_id });
            return;
        }

        if flushed {
            // `take_chunk(true)` always yields `end: true` once buffer drains, so we won't reach
            // here except if the loop exited early; guard against spinning.
            stop_capture(&mut capture_slot);
            emit(BackendEvent::DictationEnded { session_id });
            return;
        }

        // 2. Wait for new audio samples, a Stop/Abort control command, or a device-health check.
        tokio::select! {
            biased;
            ctrl = control_rx.recv() => {
                match ctrl {
                    Some(DictationControl::Stop) => {
                        stop_capture(&mut capture_slot);
                        flushed = true;
                    }
                    Some(DictationControl::Abort) | None => {
                        stop_capture(&mut capture_slot);
                        aborted = true;
                    }
                }
            }
            maybe_raw = sample_rx.recv() => {
                match maybe_raw {
                    Some(raw) => ingest(&raw, &mut chunker, true),
                    None => {
                        let lost = capture_slot.as_ref().and_then(|h| match h.state() {
                            CaptureState::DeviceLost(reason) => Some(reason),
                            _ => None,
                        });
                        stop_capture(&mut capture_slot);
                        if let Some(reason) = lost {
                            let msg = if reason.trim().is_empty() {
                                "The microphone was disconnected.".to_string()
                            } else {
                                format!("The microphone stopped working: {reason}")
                            };
                            emit(BackendEvent::DictationError {
                                session_id,
                                message: msg,
                            });
                            emit(BackendEvent::DictationEnded { session_id });
                            return;
                        }
                        flushed = true;
                    }
                }
            }
            _ = health_tick.tick() => {
                if let Some(handle) = capture_slot.as_ref()
                    && let CaptureState::DeviceLost(reason) = handle.state()
                {
                    stop_capture(&mut capture_slot);
                    let msg = if reason.trim().is_empty() {
                        "The microphone was disconnected.".to_string()
                    } else {
                        format!("The microphone stopped working: {reason}")
                    };
                    emit(BackendEvent::DictationError {
                        session_id,
                        message: msg,
                    });
                    emit(BackendEvent::DictationEnded { session_id });
                    return;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use serde_json::{Value, json};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    use super::capture::{CaptureError, CaptureSpec, FakeAudioCapture};
    use super::*;

    async fn spawn_hush_mock(
        responses: Vec<(&'static str, String)>,
    ) -> (PocketClient, tokio::task::JoinHandle<Vec<Value>>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = tokio::spawn(async move {
            let mut bodies = Vec::new();
            for (status, resp_body) in responses {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut buf = Vec::new();
                let mut tmp = [0u8; 8192];
                let header_end = loop {
                    let n = stream.read(&mut tmp).await.unwrap();
                    assert!(n > 0);
                    buf.extend_from_slice(&tmp[..n]);
                    if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        break pos + 4;
                    }
                };
                let head = String::from_utf8_lossy(&buf[..header_end]).to_string();
                let content_len: usize = head
                    .lines()
                    .find_map(|line| {
                        let (k, v) = line.split_once(':')?;
                        k.eq_ignore_ascii_case("content-length")
                            .then(|| v.trim().parse().ok())
                            .flatten()
                    })
                    .unwrap_or(0);
                while buf.len() < header_end + content_len {
                    let n = stream.read(&mut tmp).await.unwrap();
                    if n == 0 {
                        break;
                    }
                    buf.extend_from_slice(&tmp[..n]);
                }
                let json_body: Value = serde_json::from_slice(&buf[header_end..]).unwrap();
                bodies.push(json_body);
                let resp = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    resp_body.len(),
                    resp_body
                );
                stream.write_all(resp.as_bytes()).await.unwrap();
                let _ = stream.shutdown().await;
            }
            bodies
        });
        let client = PocketClient::new(format!("http://{addr}"), "tok").unwrap();
        (client, handle)
    }

    fn generated_tone_48khz_stereo(duration_ms: usize) -> Vec<f32> {
        let frames = 48 * duration_ms;
        let mut out = Vec::with_capacity(frames * 2);
        for i in 0..frames {
            let phase = 2.0 * std::f32::consts::PI * 300.0 * (i as f32) / 48_000.0;
            let s = 0.25 * phase.sin();
            out.push(s);
            out.push(s);
        }
        out
    }

    #[tokio::test]
    async fn dictation_session_streams_resampled_chunks_carries_stream_id_and_stops_cleanly() {
        let (client, server) = spawn_hush_mock(vec![
            (
                "200 OK",
                json!({ "stream": "st-1", "final": [], "partial": "hello" }).to_string(),
            ),
            (
                "200 OK",
                json!({ "stream": "st-1", "final": ["hello world"], "partial": "" }).to_string(),
            ),
        ])
        .await;

        let (ctrl_tx, ctrl_rx) = tokio_mpsc::unbounded_channel();
        let ctrl_for_hook = ctrl_tx.clone();
        let backend = Arc::new(FakeAudioCapture::new(
            CaptureSpec {
                sample_rate: 48_000,
                channels: 2,
            },
            move |mic| {
                // Feed 300 ms (> SEND_SAMPLES 250 ms) then 100 ms and request Stop.
                let first = generated_tone_48khz_stereo(300);
                let tail = generated_tone_48khz_stereo(100);
                let ctrl_tx = ctrl_for_hook.clone();
                std::thread::spawn(move || {
                    assert!(mic.push_samples(&first));
                    std::thread::sleep(Duration::from_millis(40));
                    assert!(mic.push_samples(&tail));
                    let _ = ctrl_tx.send(DictationControl::Stop);
                });
            },
        ));

        let events: Arc<Mutex<Vec<BackendEvent>>> = Arc::new(Mutex::new(Vec::new()));
        let emit_events = Arc::clone(&events);
        let emit: Arc<dyn Fn(BackendEvent) + Send + Sync> = Arc::new(move |ev| {
            emit_events.lock().unwrap().push(ev);
        });

        run_dictation_session(7, client, backend.clone(), ctrl_rx, emit).await;

        let reqs = server.await.unwrap();
        assert_eq!(reqs.len(), 2);
        assert!(
            reqs[0].get("stream").is_none(),
            "first request omits stream"
        );
        assert_eq!(reqs[0]["end"], json!(false));
        assert!(!reqs[0]["pcm"].as_str().unwrap().is_empty());

        assert_eq!(
            reqs[1]["stream"],
            json!("st-1"),
            "second request carries stream id"
        );
        assert_eq!(reqs[1]["end"], json!(true), "final request sets end: true");

        assert!(
            backend.last_control().unwrap().is_stopped(),
            "microphone must be released on stop"
        );

        let mut evs = events.lock().unwrap();
        evs.retain(|event| !matches!(event, BackendEvent::DictationWaveform { .. }));
        assert!(matches!(
            &evs[0],
            BackendEvent::DictationResult { session_id: 7, final_text, partial }
                if final_text.is_empty() && partial == "hello"
        ));
        assert!(matches!(
            &evs[1],
            BackendEvent::DictationResult { session_id: 7, final_text, partial }
                if final_text == &vec!["hello world".to_string()] && partial.is_empty()
        ));
        assert!(matches!(
            evs.last(),
            Some(BackendEvent::DictationEnded { session_id: 7 })
        ));
    }

    #[tokio::test]
    async fn meter_follows_capture_while_hush_request_is_pending() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let client =
            PocketClient::new(format!("http://{}", listener.local_addr().unwrap()), "tok").unwrap();
        let backend = Arc::new(FakeAudioCapture::new(
            CaptureSpec {
                sample_rate: 16_000,
                channels: 1,
            },
            |mic| assert!(mic.push_samples(&[0.0; 4000])),
        ));
        let (ctrl_tx, ctrl_rx) = tokio_mpsc::unbounded_channel();
        let (tx, mut events) = tokio_mpsc::unbounded_channel();
        let session = tokio::spawn(run_dictation_session(
            17,
            client,
            backend.clone(),
            ctrl_rx,
            Arc::new(move |event| tx.send(event).unwrap()),
        ));
        tokio::time::timeout(Duration::from_secs(5), async {
            let (mut stream, _) = listener.accept().await.unwrap();
            stream.read_exact(&mut [0; 1]).await.unwrap();
            let mic = backend.last_control().unwrap();
            tokio::time::sleep(Duration::from_millis(45)).await;
            assert!(mic.push_samples(&[0.2; 720]));
            assert!(matches!(
                events.recv().await,
                Some(BackendEvent::DictationWaveform { session_id: 17, waveform }) if waveform.0[27] > 0
            ));
            ctrl_tx.send(DictationControl::Abort).unwrap();
            session.await.unwrap();
            assert!(!mic.push_samples(&[0.2; 720]));
            assert!(matches!(events.recv().await, Some(BackendEvent::DictationEnded { session_id: 17 })));
            assert!(events.recv().await.is_none());
        }).await.unwrap();
    }

    #[tokio::test]
    async fn dictation_session_surfaces_409_verbatim_and_releases_mic() {
        let msg = "Hush is not set up. The owner sets it up in Menu → Pocket Models.";
        let (client, server) =
            spawn_hush_mock(vec![("409 Conflict", json!({ "error": msg }).to_string())]).await;

        let (_ctrl_tx, ctrl_rx) = tokio_mpsc::unbounded_channel();
        let backend = Arc::new(FakeAudioCapture::new(
            CaptureSpec {
                sample_rate: 16_000,
                channels: 1,
            },
            |mic| {
                let pcm = vec![0.1f32; 4_000];
                std::thread::spawn(move || {
                    let _ = mic.push_samples(&pcm);
                });
            },
        ));

        let events: Arc<Mutex<Vec<BackendEvent>>> = Arc::new(Mutex::new(Vec::new()));
        let emit_events = Arc::clone(&events);
        let emit: Arc<dyn Fn(BackendEvent) + Send + Sync> = Arc::new(move |ev| {
            emit_events.lock().unwrap().push(ev);
        });

        run_dictation_session(9, client, backend.clone(), ctrl_rx, emit).await;
        let _ = server.await.unwrap();

        assert!(
            backend.last_control().unwrap().is_stopped(),
            "microphone must be released on error"
        );
        let evs = events.lock().unwrap();
        assert!(matches!(
            &evs[0],
            BackendEvent::DictationError { session_id: 9, message } if message == msg
        ));
        assert!(matches!(
            evs.last(),
            Some(BackendEvent::DictationEnded { session_id: 9 })
        ));
    }

    #[tokio::test]
    async fn dictation_session_permission_denied_emits_plain_notice_and_ends() {
        let client = PocketClient::new("http://127.0.0.1:1", "tok").unwrap();
        let (_ctrl_tx, ctrl_rx) = tokio_mpsc::unbounded_channel();
        let backend = Arc::new(FakeAudioCapture::failing(CaptureError::PermissionDenied(
            "denied".into(),
        )));

        let events: Arc<Mutex<Vec<BackendEvent>>> = Arc::new(Mutex::new(Vec::new()));
        let emit_events = Arc::clone(&events);
        let emit: Arc<dyn Fn(BackendEvent) + Send + Sync> = Arc::new(move |ev| {
            emit_events.lock().unwrap().push(ev);
        });

        run_dictation_session(11, client, backend, ctrl_rx, emit).await;

        let evs = events.lock().unwrap();
        assert_eq!(evs.len(), 2);
        assert!(matches!(
            &evs[0],
            BackendEvent::DictationError { session_id: 11, message }
                if message.contains("microphone is blocked")
        ));
        assert!(matches!(
            &evs[1],
            BackendEvent::DictationEnded { session_id: 11 }
        ));
    }

    #[tokio::test]
    async fn dictation_session_abort_releases_mic_immediately() {
        let client = PocketClient::new("http://127.0.0.1:1", "tok").unwrap();
        let (ctrl_tx, ctrl_rx) = tokio_mpsc::unbounded_channel();
        let ctrl_for_hook = ctrl_tx.clone();
        let backend = Arc::new(FakeAudioCapture::new(
            CaptureSpec {
                sample_rate: 48_000,
                channels: 1,
            },
            move |_mic| {
                let ctrl_tx = ctrl_for_hook.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(20));
                    let _ = ctrl_tx.send(DictationControl::Abort);
                });
            },
        ));

        let events: Arc<Mutex<Vec<BackendEvent>>> = Arc::new(Mutex::new(Vec::new()));
        let emit_events = Arc::clone(&events);
        let emit: Arc<dyn Fn(BackendEvent) + Send + Sync> = Arc::new(move |ev| {
            emit_events.lock().unwrap().push(ev);
        });

        run_dictation_session(13, client, backend.clone(), ctrl_rx, emit).await;
        assert!(backend.last_control().unwrap().is_stopped());

        let evs = events.lock().unwrap();
        assert_eq!(evs.len(), 1);
        assert!(matches!(
            &evs[0],
            BackendEvent::DictationEnded { session_id: 13 }
        ));
    }

    #[tokio::test]
    async fn dictation_session_device_lost_emits_error_and_ends() {
        let client = PocketClient::new("http://127.0.0.1:1", "tok").unwrap();
        let (_ctrl_tx, ctrl_rx) = tokio_mpsc::unbounded_channel();
        let backend = Arc::new(FakeAudioCapture::new(
            CaptureSpec {
                sample_rate: 48_000,
                channels: 1,
            },
            |mic| {
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(30));
                    mic.lose_device("unplugged");
                });
            },
        ));

        let events: Arc<Mutex<Vec<BackendEvent>>> = Arc::new(Mutex::new(Vec::new()));
        let emit_events = Arc::clone(&events);
        let emit: Arc<dyn Fn(BackendEvent) + Send + Sync> = Arc::new(move |ev| {
            emit_events.lock().unwrap().push(ev);
        });

        run_dictation_session(15, client, backend.clone(), ctrl_rx, emit).await;
        assert!(backend.last_control().unwrap().is_stopped());

        let evs = events.lock().unwrap();
        assert_eq!(evs.len(), 2);
        assert!(matches!(
            &evs[0],
            BackendEvent::DictationError { session_id: 15, message }
                if message.contains("unplugged")
        ));
        assert!(matches!(
            &evs[1],
            BackendEvent::DictationEnded { session_id: 15 }
        ));
    }
}
