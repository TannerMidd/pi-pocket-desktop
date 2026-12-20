//! Streaming PCM16LE audio playback for Pippen voice (`POST /api/x/pippen-voice/speak`).
//!
//! Streams raw 24 kHz mono PCM16LE chunks directly from the server into `rune-media-av::AudioOutput`,
//! computes live RMS output levels (~30 Hz) to animate Assistant mode's voice line, supports
//! pre-fetching the next utterance behind an active one (`queue: true`), and cuts off playback and
//! HTTP synthesis immediately on cancel/stop.

use std::sync::Arc;
use std::time::{Duration, Instant};

use pp_protocol::{PippenSpeechStream, PocketClient, ProtocolError};
use rune_media_av::{AudioOutput, AudioOutputError, AudioOutputSpec, AudioPushError, SampleFormat};
use tokio::sync::{mpsc as tokio_mpsc, watch};

use crate::worker::BackendEvent;

/// How often live RMS output level updates emit (~30 Hz, matching `pippen-voice/index.js`).
const LEVEL_INTERVAL: Duration = Duration::from_millis(33);
/// With no audio from the server for this long, fail rather than hanging in `speaking`.
const FIRST_AUDIO_TIMEOUT: Duration = Duration::from_secs(20);
/// Once audio starts, a stream that sends nothing more for this long ends and drains what arrived.
const STALL_TIMEOUT: Duration = Duration::from_secs(8);
/// Safety margin after `finish()` so playback never hangs if a device never reports idle.
const DRAIN_MARGIN: Duration = Duration::from_secs(3);

/// Errors opening or playing spoken audio.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlaybackError {
    OpenFailed(String),
}

impl std::fmt::Display for PlaybackError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::OpenFailed(msg) => f.write_str(msg),
        }
    }
}

/// Active streaming PCM16LE audio sink. Dropping it releases audio resources.
pub trait AudioPlaybackSink: Send + 'static {
    fn push_pcm16_bytes(&self, bytes: &[u8]) -> Result<usize, AudioPushError>;
    fn play(&self);
    fn finish(&self);
    fn flush(&self);
    fn is_playing(&self) -> bool;
}

/// Factory opening a PCM16LE output stream for Pippen voice.
pub trait AudioPlaybackBackend: Send + Sync + 'static {
    fn open(
        &self,
        sample_rate: u32,
        channels: u16,
    ) -> Result<Box<dyn AudioPlaybackSink>, PlaybackError>;
}

/// Real OS audio output powered by `rune-media-av::AudioOutput` (automatically uses silent
/// virtual output in headless/test runs).
#[derive(Debug, Default, Clone, Copy)]
pub struct RuneAudioPlayback;

struct RunePlaybackSink {
    output: AudioOutput,
}

impl AudioPlaybackSink for RunePlaybackSink {
    fn push_pcm16_bytes(&self, bytes: &[u8]) -> Result<usize, AudioPushError> {
        self.output.push_bytes(bytes)
    }

    fn play(&self) {
        self.output.play();
    }

    fn finish(&self) {
        self.output.finish();
    }

    fn flush(&self) {
        self.output.flush();
    }

    fn is_playing(&self) -> bool {
        self.output.is_playing()
    }
}

impl Drop for RunePlaybackSink {
    fn drop(&mut self) {
        self.output.flush();
    }
}

fn map_output_error(err: AudioOutputError) -> PlaybackError {
    PlaybackError::OpenFailed(format!("Audio output failed: {err}"))
}

impl AudioPlaybackBackend for RuneAudioPlayback {
    fn open(
        &self,
        sample_rate: u32,
        channels: u16,
    ) -> Result<Box<dyn AudioPlaybackSink>, PlaybackError> {
        let spec = AudioOutputSpec::new(
            SampleFormat::I16,
            sample_rate.clamp(8_000, 192_000),
            channels.clamp(1, 2),
        )
        .buffer_duration(Duration::from_secs(4))
        .app_name("Pi Pocket")
        .stream_name("Pippen voice");
        let output = AudioOutput::open(spec).map_err(map_output_error)?;
        Ok(Box::new(RunePlaybackSink { output }))
    }
}

/// Commands processed by the worker's [`SpeechCoordinator`].
#[derive(Debug, Clone)]
pub enum SpeechCommand {
    /// Warm up the server's Pippen voice engine (`POST /api/x/pippen-voice/prepare`).
    Prepare,
    /// Pre-fetch a follow-up utterance (`queue: true`) while an earlier part plays.
    Prefetch { text: String },
    /// Synthesize and play one utterance; cancels any currently playing utterance first.
    Speak {
        turn_seq: u64,
        utterance_id: u64,
        text: String,
        queue: bool,
    },
}

/// Buffered prefetch stream running ahead of playback.
struct PrefetchEntry {
    text: String,
    cancel_tx: watch::Sender<bool>,
    rx: tokio_mpsc::UnboundedReceiver<PrefetchEvent>,
}

enum PrefetchEvent {
    Meta { sample_rate: u32, channels: u16 },
    Chunk(Vec<u8>),
    Done,
    Error(String),
}

impl PrefetchEntry {
    fn abort(self) {
        let _ = self.cancel_tx.send(true);
    }
}

/// Single-owner coordinator on the Tokio worker managing Pippen voice synthesis and playback.
pub struct SpeechCoordinator {
    backend: Arc<dyn AudioPlaybackBackend>,
    active_cancel: Option<watch::Sender<bool>>,
    prefetch: Option<PrefetchEntry>,
}

impl SpeechCoordinator {
    pub fn new(backend: Arc<dyn AudioPlaybackBackend>) -> Self {
        Self {
            backend,
            active_cancel: None,
            prefetch: None,
        }
    }

    pub fn stop(&mut self) {
        if let Some(tx) = self.active_cancel.take() {
            let _ = tx.send(true);
        }
        if let Some(pre) = self.prefetch.take() {
            pre.abort();
        }
    }

    pub fn handle(
        &mut self,
        client: PocketClient,
        emit: Arc<dyn Fn(BackendEvent) + Send + Sync>,
        cmd: SpeechCommand,
    ) {
        match cmd {
            SpeechCommand::Prepare => {
                tokio::spawn(async move {
                    let _ = client.pippen_voice_prepare().await;
                });
            }
            SpeechCommand::Prefetch { text } => {
                let trimmed = text.trim().to_string();
                if trimmed.is_empty() {
                    return;
                }
                if let Some(old) = self.prefetch.take() {
                    old.abort();
                }
                let (cancel_tx, mut cancel_rx) = watch::channel(false);
                let (tx, rx) = tokio_mpsc::unbounded_channel();
                let text_for_task = trimmed.clone();
                tokio::spawn(async move {
                    let stream = tokio::select! {
                        biased;
                        _ = wait_cancelled(&mut cancel_rx) => return,
                        res = client.pippen_voice_speak_stream(&text_for_task, true) => res,
                    };
                    let mut stream = match stream {
                        Ok(s) => s,
                        Err(err) => {
                            let _ = tx.send(PrefetchEvent::Error(format_speech_error(&err)));
                            return;
                        }
                    };
                    let _ = tx.send(PrefetchEvent::Meta {
                        sample_rate: stream.sample_rate,
                        channels: stream.channels,
                    });
                    loop {
                        let next = tokio::select! {
                            biased;
                            _ = wait_cancelled(&mut cancel_rx) => return,
                            chunk = stream.next_chunk() => chunk,
                        };
                        match next {
                            Ok(Some(bytes)) => {
                                if !bytes.is_empty()
                                    && tx.send(PrefetchEvent::Chunk(bytes)).is_err()
                                {
                                    return;
                                }
                            }
                            Ok(None) => {
                                let _ = tx.send(PrefetchEvent::Done);
                                return;
                            }
                            Err(err) => {
                                let _ = tx.send(PrefetchEvent::Error(format_speech_error(&err)));
                                return;
                            }
                        }
                    }
                });
                self.prefetch = Some(PrefetchEntry {
                    text: trimmed,
                    cancel_tx,
                    rx,
                });
            }
            SpeechCommand::Speak {
                turn_seq,
                utterance_id,
                text,
                queue,
            } => {
                if let Some(tx) = self.active_cancel.take() {
                    let _ = tx.send(true);
                }
                let trimmed = text.trim().to_string();
                if trimmed.is_empty() {
                    emit(BackendEvent::AssistantSpeechEnded {
                        turn_seq,
                        utterance_id,
                    });
                    return;
                }
                let matched_prefetch = match self.prefetch.take() {
                    Some(pre) if pre.text == trimmed => Some(pre),
                    Some(other) => {
                        other.abort();
                        None
                    }
                    None => None,
                };
                let (cancel_tx, cancel_rx) = watch::channel(false);
                self.active_cancel = Some(cancel_tx);
                let backend = Arc::clone(&self.backend);
                tokio::spawn(async move {
                    run_utterance(
                        turn_seq,
                        utterance_id,
                        trimmed,
                        queue,
                        client,
                        backend,
                        matched_prefetch,
                        cancel_rx,
                        emit,
                    )
                    .await;
                });
            }
        }
    }
}

async fn wait_cancelled(rx: &mut watch::Receiver<bool>) {
    if *rx.borrow() {
        return;
    }
    while rx.changed().await.is_ok() {
        if *rx.borrow() {
            return;
        }
    }
}

fn format_speech_error(err: &ProtocolError) -> String {
    match err {
        ProtocolError::Api { message, .. } if !message.trim().is_empty() => {
            message.trim().to_string()
        }
        ProtocolError::Api { status, .. } => format!("HTTP {status}"),
        ProtocolError::Http(e) if e.is_connect() => "Cannot reach the server.".to_string(),
        ProtocolError::Http(e) if e.is_timeout() => "The voice request timed out.".to_string(),
        other => other.to_string(),
    }
}

/// Computes normalized RMS speech level (`0.0..=1.0`) from signed 16-bit little-endian PCM bytes.
pub(crate) fn pcm16le_rms_level(bytes: &[u8]) -> f32 {
    let samples = bytes.len() / 2;
    if samples == 0 {
        return 0.0;
    }
    let mut sum_sq = 0.0_f64;
    let (chunks, _) = bytes.as_chunks::<2>();
    for &[lo, hi] in chunks {
        let s = i16::from_le_bytes([lo, hi]) as f64 / 32768.0;
        sum_sq += s * s;
    }
    let rms = (sum_sq / samples as f64).sqrt() as f32;
    (rms * 4.0).clamp(0.0, 1.0)
}

enum SourceStream {
    Direct(PippenSpeechStream),
    Prefetched(PrefetchEntry),
}

#[allow(clippy::too_many_arguments)]
async fn run_utterance(
    turn_seq: u64,
    utterance_id: u64,
    text: String,
    queue: bool,
    client: PocketClient,
    backend: Arc<dyn AudioPlaybackBackend>,
    prefetch: Option<PrefetchEntry>,
    mut cancel_rx: watch::Receiver<bool>,
    emit: Arc<dyn Fn(BackendEvent) + Send + Sync>,
) {
    let (mut source, sample_rate, channels) = if let Some(mut pre) = prefetch {
        let meta = tokio::select! {
            biased;
            _ = wait_cancelled(&mut cancel_rx) => {
                pre.abort();
                emit(BackendEvent::AssistantSpeechLevel { turn_seq, level: 0.0 });
                return;
            }
            _ = tokio::time::sleep(FIRST_AUDIO_TIMEOUT) => {
                pre.abort();
                emit(BackendEvent::AssistantSpeechFailed {
                    turn_seq,
                    utterance_id,
                    error: "The voice sent no audio".to_string(),
                });
                return;
            }
            ev = pre.rx.recv() => ev,
        };
        match meta {
            Some(PrefetchEvent::Meta {
                sample_rate,
                channels,
            }) => (SourceStream::Prefetched(pre), sample_rate, channels),
            Some(PrefetchEvent::Error(error)) => {
                emit(BackendEvent::AssistantSpeechFailed {
                    turn_seq,
                    utterance_id,
                    error,
                });
                return;
            }
            _ => {
                emit(BackendEvent::AssistantSpeechEnded {
                    turn_seq,
                    utterance_id,
                });
                return;
            }
        }
    } else {
        let res = tokio::select! {
            biased;
            _ = wait_cancelled(&mut cancel_rx) => {
                emit(BackendEvent::AssistantSpeechLevel { turn_seq, level: 0.0 });
                return;
            }
            _ = tokio::time::sleep(FIRST_AUDIO_TIMEOUT) => {
                emit(BackendEvent::AssistantSpeechFailed {
                    turn_seq,
                    utterance_id,
                    error: "The voice sent no audio".to_string(),
                });
                return;
            }
            res = client.pippen_voice_speak_stream(&text, queue) => res,
        };
        match res {
            Ok(stream) => {
                let sr = stream.sample_rate;
                let ch = stream.channels;
                (SourceStream::Direct(stream), sr, ch)
            }
            Err(err) => {
                emit(BackendEvent::AssistantSpeechFailed {
                    turn_seq,
                    utterance_id,
                    error: format_speech_error(&err),
                });
                return;
            }
        }
    };

    let sink = match backend.open(sample_rate, channels) {
        Ok(sink) => sink,
        Err(err) => {
            if let SourceStream::Prefetched(pre) = source {
                pre.abort();
            }
            emit(BackendEvent::AssistantSpeechFailed {
                turn_seq,
                utterance_id,
                error: err.to_string(),
            });
            return;
        }
    };

    let mut started = false;
    let mut carry: Option<u8> = None;
    let mut total_bytes_pushed: usize = 0;
    let mut last_level_at = Instant::now() - LEVEL_INTERVAL;
    let mut stream_err: Option<String> = None;
    let mut cancelled = false;

    loop {
        let timeout = if started {
            STALL_TIMEOUT
        } else {
            FIRST_AUDIO_TIMEOUT
        };

        let next_chunk: Option<Result<Option<Vec<u8>>, String>> = tokio::select! {
            biased;
            _ = wait_cancelled(&mut cancel_rx) => {
                cancelled = true;
                None
            }
            _ = tokio::time::sleep(timeout) => {
                if started {
                    // Stall after audio began: finish and drain what arrived.
                    Some(Ok(None))
                } else {
                    Some(Err("The voice sent no audio".to_string()))
                }
            }
            item = read_next_chunk(&mut source) => Some(item),
        };

        if cancelled {
            break;
        }

        let Some(chunk_res) = next_chunk else {
            break;
        };

        match chunk_res {
            Ok(Some(bytes)) => {
                if bytes.is_empty() {
                    continue;
                }
                let mut combined = Vec::with_capacity(bytes.len() + usize::from(carry.is_some()));
                if let Some(b) = carry.take() {
                    combined.push(b);
                }
                combined.extend_from_slice(&bytes);
                if combined.len() % 2 == 1 {
                    carry = combined.pop();
                }
                if combined.is_empty() {
                    continue;
                }

                if !started {
                    sink.play();
                    started = true;
                }

                let now = Instant::now();
                if now.duration_since(last_level_at) >= LEVEL_INTERVAL {
                    last_level_at = now;
                    emit(BackendEvent::AssistantSpeechLevel {
                        turn_seq,
                        level: pcm16le_rms_level(&combined),
                    });
                }

                let mut offset = 0;
                while offset < combined.len() {
                    match sink.push_pcm16_bytes(&combined[offset..]) {
                        Ok(n) if n > 0 => {
                            offset += n;
                            total_bytes_pushed += n;
                        }
                        Ok(_) | Err(AudioPushError::Full) => {
                            tokio::select! {
                                biased;
                                _ = wait_cancelled(&mut cancel_rx) => {
                                    cancelled = true;
                                    break;
                                }
                                _ = tokio::time::sleep(Duration::from_millis(10)) => {}
                            }
                        }
                        Err(err) => {
                            stream_err = Some(format!("Audio playback failed: {err}"));
                            break;
                        }
                    }
                }
                if cancelled || stream_err.is_some() {
                    break;
                }
            }
            Ok(None) => break,
            Err(err) => {
                stream_err = Some(err);
                break;
            }
        }
    }

    if let SourceStream::Prefetched(pre) = source {
        pre.abort();
    }

    if cancelled {
        sink.flush();
        emit(BackendEvent::AssistantSpeechLevel {
            turn_seq,
            level: 0.0,
        });
        return;
    }

    if let Some(error) = stream_err {
        sink.flush();
        emit(BackendEvent::AssistantSpeechLevel {
            turn_seq,
            level: 0.0,
        });
        emit(BackendEvent::AssistantSpeechFailed {
            turn_seq,
            utterance_id,
            error,
        });
        return;
    }

    if started {
        sink.finish();
        let bytes_per_sec = (sample_rate as usize * usize::from(channels) * 2).max(1);
        let max_drain = Duration::from_secs_f64(
            (total_bytes_pushed as f64 / bytes_per_sec as f64) + DRAIN_MARGIN.as_secs_f64(),
        );
        let deadline = Instant::now() + max_drain;
        while sink.is_playing() && Instant::now() < deadline {
            tokio::select! {
                biased;
                _ = wait_cancelled(&mut cancel_rx) => {
                    sink.flush();
                    emit(BackendEvent::AssistantSpeechLevel { turn_seq, level: 0.0 });
                    return;
                }
                _ = tokio::time::sleep(Duration::from_millis(20)) => {}
            }
        }
    }

    emit(BackendEvent::AssistantSpeechLevel {
        turn_seq,
        level: 0.0,
    });
    emit(BackendEvent::AssistantSpeechEnded {
        turn_seq,
        utterance_id,
    });
}

async fn read_next_chunk(source: &mut SourceStream) -> Result<Option<Vec<u8>>, String> {
    match source {
        SourceStream::Direct(stream) => stream
            .next_chunk()
            .await
            .map_err(|e| format_speech_error(&e)),
        SourceStream::Prefetched(pre) => match pre.rx.recv().await {
            Some(PrefetchEvent::Chunk(bytes)) => Ok(Some(bytes)),
            Some(PrefetchEvent::Done) | None => Ok(None),
            Some(PrefetchEvent::Error(err)) => Err(err),
            Some(PrefetchEvent::Meta { .. }) => Ok(Some(Vec::new())),
        },
    }
}

#[cfg(test)]
pub mod fake {
    use super::*;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, Ordering};

    #[derive(Debug, Default)]
    pub struct FakePlaybackState {
        pub opened: Vec<(u32, u16)>,
        pub pushed_bytes: Vec<u8>,
        pub played: usize,
        pub finished: usize,
        pub flushed: usize,
    }

    pub struct FakeSpeechAudioBackend {
        pub state: Arc<Mutex<FakePlaybackState>>,
        playing: Arc<AtomicBool>,
    }

    impl FakeSpeechAudioBackend {
        pub fn new() -> Self {
            Self {
                state: Arc::new(Mutex::new(FakePlaybackState::default())),
                playing: Arc::new(AtomicBool::new(false)),
            }
        }
    }

    struct FakeSink {
        state: Arc<Mutex<FakePlaybackState>>,
        playing: Arc<AtomicBool>,
    }

    impl AudioPlaybackSink for FakeSink {
        fn push_pcm16_bytes(&self, bytes: &[u8]) -> Result<usize, AudioPushError> {
            self.state
                .lock()
                .unwrap()
                .pushed_bytes
                .extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn play(&self) {
            self.playing.store(true, Ordering::Release);
            self.state.lock().unwrap().played += 1;
        }

        fn finish(&self) {
            self.playing.store(false, Ordering::Release);
            self.state.lock().unwrap().finished += 1;
        }

        fn flush(&self) {
            self.playing.store(false, Ordering::Release);
            self.state.lock().unwrap().flushed += 1;
        }

        fn is_playing(&self) -> bool {
            self.playing.load(Ordering::Acquire)
        }
    }

    impl AudioPlaybackBackend for FakeSpeechAudioBackend {
        fn open(
            &self,
            sample_rate: u32,
            channels: u16,
        ) -> Result<Box<dyn AudioPlaybackSink>, PlaybackError> {
            self.state
                .lock()
                .unwrap()
                .opened
                .push((sample_rate, channels));
            Ok(Box::new(FakeSink {
                state: Arc::clone(&self.state),
                playing: Arc::clone(&self.playing),
            }))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rms_level_scales_speech_and_clamps() {
        assert_eq!(pcm16le_rms_level(&[]), 0.0);
        let silence = vec![0u8; 40];
        assert_eq!(pcm16le_rms_level(&silence), 0.0);
        let mut mid = Vec::new();
        for _ in 0..20 {
            mid.extend_from_slice(&(4096_i16).to_le_bytes()); // 0.125 amplitude -> 0.5 scaled
        }
        let lvl = pcm16le_rms_level(&mid);
        assert!((lvl - 0.5).abs() < 0.01, "expected ~0.5, got {lvl}");
        let mut loud = Vec::new();
        for _ in 0..20 {
            loud.extend_from_slice(&i16::MAX.to_le_bytes());
        }
        assert_eq!(pcm16le_rms_level(&loud), 1.0);
    }

    #[tokio::test]
    async fn speech_coordinator_streams_pcm_with_odd_byte_carry_and_reuses_prefetch() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let hits = Arc::new(AtomicUsize::new(0));
        let hits_srv = Arc::clone(&hits);

        let server = tokio::spawn(async move {
            for _ in 0..2 {
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                hits_srv.fetch_add(1, Ordering::SeqCst);
                let mut buf = [0u8; 2048];
                let _ = socket.read(&mut buf).await;

                // 6 PCM16LE samples (12 bytes), split across odd-byte chunks (5 + 7 bytes)
                let mut pcm = Vec::new();
                for _ in 0..6 {
                    pcm.extend_from_slice(&(6000_i16).to_le_bytes());
                }
                let head = "HTTP/1.1 200 OK\r\n\
                     Content-Type: application/octet-stream\r\n\
                     X-Sample-Rate: 24000\r\n\
                     X-Channels: 1\r\n\
                     X-Sample-Format: pcm_s16le\r\n\
                     Transfer-Encoding: chunked\r\n\
                     Connection: close\r\n\r\n";
                let _ = socket.write_all(head.as_bytes()).await;
                let chunk1 = format!("{:x}\r\n", 5);
                let _ = socket.write_all(chunk1.as_bytes()).await;
                let _ = socket.write_all(&pcm[..5]).await;
                let _ = socket.write_all(b"\r\n").await;
                let _ = socket.flush().await;
                tokio::time::sleep(Duration::from_millis(15)).await;
                let chunk2 = format!("{:x}\r\n", 7);
                let _ = socket.write_all(chunk2.as_bytes()).await;
                let _ = socket.write_all(&pcm[5..]).await;
                let _ = socket.write_all(b"\r\n0\r\n\r\n").await;
                let _ = socket.flush().await;
            }
        });

        let client = PocketClient::new(format!("http://{addr}"), "").unwrap();
        let backend = Arc::new(fake::FakeSpeechAudioBackend::new());
        let mut coord =
            SpeechCoordinator::new(Arc::clone(&backend) as Arc<dyn AudioPlaybackBackend>);
        let (ev_tx, mut ev_rx) = tokio::sync::mpsc::unbounded_channel();
        let emit: Arc<dyn Fn(BackendEvent) + Send + Sync> = Arc::new(move |ev| {
            let _ = ev_tx.send(ev);
        });

        // 1. Direct streaming speak
        coord.handle(
            client.clone(),
            Arc::clone(&emit),
            SpeechCommand::Speak {
                turn_seq: 1,
                utterance_id: 10,
                text: "Hello world.".into(),
                queue: false,
            },
        );

        let mut saw_level = false;
        let mut saw_ended = false;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        while !saw_ended && tokio::time::Instant::now() < deadline {
            if let Ok(Some(ev)) = tokio::time::timeout(Duration::from_secs(2), ev_rx.recv()).await {
                match ev {
                    BackendEvent::AssistantSpeechLevel { turn_seq: 1, level } if level > 0.0 => {
                        saw_level = true
                    }
                    BackendEvent::AssistantSpeechEnded {
                        turn_seq: 1,
                        utterance_id: 10,
                    } => saw_ended = true,
                    _ => {}
                }
            }
        }
        assert!(saw_level, "must emit non-zero AssistantSpeechLevel");
        assert!(saw_ended, "must emit AssistantSpeechEnded");
        {
            let st = backend.state.lock().unwrap();
            assert_eq!(st.opened, vec![(24_000, 1)]);
            assert_eq!(
                st.pushed_bytes.len(),
                12,
                "odd-byte carry must preserve all 12 bytes"
            );
            assert_eq!(st.played, 1);
            assert_eq!(st.finished, 1);
        }

        // 2. Prefetch followed by matching Speak reuses the single HTTP request
        coord.handle(
            client.clone(),
            Arc::clone(&emit),
            SpeechCommand::Prefetch {
                text: "Second part.".into(),
            },
        );
        tokio::time::sleep(Duration::from_millis(60)).await;
        coord.handle(
            client,
            emit,
            SpeechCommand::Speak {
                turn_seq: 1,
                utterance_id: 11,
                text: "Second part.".into(),
                queue: true,
            },
        );
        let mut saw_second_ended = false;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        while !saw_second_ended && tokio::time::Instant::now() < deadline {
            if let Ok(Some(BackendEvent::AssistantSpeechEnded {
                turn_seq: 1,
                utterance_id: 11,
            })) = tokio::time::timeout(Duration::from_secs(2), ev_rx.recv()).await
            {
                saw_second_ended = true;
            }
        }
        assert!(saw_second_ended, "prefetched utterance must finish cleanly");
        assert_eq!(
            hits.load(Ordering::SeqCst),
            2,
            "prefetch + speak must share one HTTP hit"
        );
        server.abort();
    }

    #[tokio::test]
    async fn speech_coordinator_stop_immediately_flushes_active_sink() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        let server = tokio::spawn(async move {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            let mut buf = [0u8; 2048];
            let _ = socket.read(&mut buf).await;
            let head = "HTTP/1.1 200 OK\r\n\
                        Content-Type: application/octet-stream\r\n\
                        X-Sample-Rate: 24000\r\n\
                        X-Channels: 1\r\n\
                        X-Sample-Format: pcm_s16le\r\n\
                        Transfer-Encoding: chunked\r\n\r\n";
            let _ = socket.write_all(head.as_bytes()).await;
            let mut pcm = Vec::new();
            for _ in 0..8 {
                pcm.extend_from_slice(&(5000_i16).to_le_bytes());
            }
            let chunk = format!("{:x}\r\n", pcm.len());
            let _ = socket.write_all(chunk.as_bytes()).await;
            let _ = socket.write_all(&pcm).await;
            let _ = socket.write_all(b"\r\n").await;
            let _ = socket.flush().await;
            // Hold stream open until client cancels.
            tokio::time::sleep(Duration::from_secs(10)).await;
        });

        let client = PocketClient::new(format!("http://{addr}"), "").unwrap();
        let backend = Arc::new(fake::FakeSpeechAudioBackend::new());
        let mut coord =
            SpeechCoordinator::new(Arc::clone(&backend) as Arc<dyn AudioPlaybackBackend>);
        let (ev_tx, mut ev_rx) = tokio::sync::mpsc::unbounded_channel();
        let emit: Arc<dyn Fn(BackendEvent) + Send + Sync> = Arc::new(move |ev| {
            let _ = ev_tx.send(ev);
        });

        coord.handle(
            client,
            emit,
            SpeechCommand::Speak {
                turn_seq: 2,
                utterance_id: 20,
                text: "Long spoken answer.".into(),
                queue: false,
            },
        );

        // Wait for playback to receive first PCM chunk and emit a non-zero RMS level.
        let started = tokio::time::timeout(Duration::from_secs(3), async {
            while let Some(ev) = ev_rx.recv().await {
                if matches!(
                    ev,
                    BackendEvent::AssistantSpeechLevel { turn_seq: 2, level } if level > 0.0
                ) {
                    return true;
                }
            }
            false
        })
        .await
        .unwrap_or(false);
        assert!(started, "stream must start before stopping");

        coord.stop();
        tokio::time::sleep(Duration::from_millis(80)).await;
        assert!(
            backend.state.lock().unwrap().flushed >= 1,
            "stop() must flush the active playback sink immediately"
        );
        server.abort();
    }
}
