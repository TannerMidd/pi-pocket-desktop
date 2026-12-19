//! Audio capture abstraction: real `rune-media-av` microphone capture plus a deterministic
//! fake capture for tests (tests never open a real OS microphone).

use std::sync::Arc;
#[cfg(test)]
use std::sync::Mutex;
#[cfg(test)]
use std::sync::atomic::{AtomicBool, Ordering};

use rune_media_av::{
    AudioInputConfig, AudioInputError, AudioInputState, AudioInputStream, list_audio_input_devices,
};
#[cfg(target_os = "macos")]
use rune_media_av::{MicPermission, Recorder};

/// Format of captured interleaved `f32` PCM frames.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CaptureSpec {
    pub sample_rate: u32,
    pub channels: u16,
}

/// Lifecycle state of an active capture handle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CaptureState {
    Running,
    Stopped,
    DeviceLost(String),
}

/// Failure when requesting microphone permission or opening capture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CaptureError {
    PermissionDenied(String),
    NoDevice,
    Unsupported,
    OpenFailed(String),
}

impl CaptureError {
    /// Plain, web-style error sentence suitable for a user-facing notice.
    pub fn user_message(&self) -> String {
        match self {
            Self::PermissionDenied(detail) => {
                if detail.contains("NSMicrophoneUsageDescription") {
                    "The microphone is blocked. This app build lacks microphone permission metadata."
                        .to_string()
                } else {
                    "The microphone is blocked. Allow microphone access in your system settings."
                        .to_string()
                }
            }
            Self::NoDevice => "No microphone found.".to_string(),
            Self::Unsupported => {
                "Microphone capture is not supported on this platform.".to_string()
            }
            Self::OpenFailed(detail) => format!("The microphone did not start: {detail}"),
        }
    }
}

/// Active microphone capture handle. Dropping it MUST release the capture device.
pub trait AudioCaptureHandle: Send + 'static {
    fn spec(&self) -> CaptureSpec;
    fn state(&self) -> CaptureState;
    fn stop(&self);
}

/// Callback invoked with live interleaved `f32` PCM frames.
pub type SampleCallback = Arc<dyn Fn(&[f32]) + Send + Sync>;

/// Factory that opens an audio capture stream only when the user initiates dictation.
pub trait AudioCaptureBackend: Send + Sync + 'static {
    fn open(&self, on_samples: SampleCallback)
    -> Result<Box<dyn AudioCaptureHandle>, CaptureError>;
}

/// Real OS microphone backend powered by `rune-media-av` (`AudioInputStream`).
#[derive(Debug, Default, Clone, Copy)]
pub struct RuneAudioCapture;

struct RuneCaptureHandle {
    stream: AudioInputStream,
}

impl AudioCaptureHandle for RuneCaptureHandle {
    fn spec(&self) -> CaptureSpec {
        CaptureSpec {
            sample_rate: self.stream.sample_rate(),
            channels: self.stream.channels(),
        }
    }

    fn state(&self) -> CaptureState {
        match self.stream.state() {
            AudioInputState::Running => CaptureState::Running,
            AudioInputState::Stopped => CaptureState::Stopped,
            AudioInputState::DeviceLost(reason) => CaptureState::DeviceLost(reason),
            _ => CaptureState::Stopped,
        }
    }

    fn stop(&self) {
        self.stream.set_callback(None);
        self.stream.stop();
    }
}

impl Drop for RuneCaptureHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

fn map_audio_input_error(err: AudioInputError) -> CaptureError {
    match err {
        AudioInputError::PermissionDenied(msg) => CaptureError::PermissionDenied(msg),
        AudioInputError::DeviceNotFound(_) => CaptureError::NoDevice,
        AudioInputError::Unsupported => CaptureError::Unsupported,
        AudioInputError::InvalidConfig(msg) | AudioInputError::OpenFailed(msg) => {
            CaptureError::OpenFailed(msg)
        }
        other => CaptureError::OpenFailed(other.to_string()),
    }
}

/// Checks and (when undetermined) requests macOS microphone permission via `rune-media-av`
/// before opening CoreAudio capture. Refusal returns `CaptureError::PermissionDenied` without
/// crashing even if the app bundle lacks `NSMicrophoneUsageDescription`.
#[cfg(target_os = "macos")]
fn ensure_macos_mic_permission() -> Result<(), CaptureError> {
    match Recorder::permission() {
        MicPermission::Granted => Ok(()),
        MicPermission::Denied => Err(CaptureError::PermissionDenied(
            "microphone permission denied".to_string(),
        )),
        MicPermission::Restricted => Err(CaptureError::PermissionDenied(
            "microphone access is restricted".to_string(),
        )),
        MicPermission::Undetermined => {
            let (tx, rx) = std::sync::mpsc::channel();
            Recorder::request_permission(move |perm| {
                let _ = tx.send(perm);
            });
            match rx.recv_timeout(std::time::Duration::from_secs(60)) {
                Ok(MicPermission::Granted) => Ok(()),
                Ok(MicPermission::Denied | MicPermission::Restricted) => Err(
                    CaptureError::PermissionDenied("microphone permission denied".to_string()),
                ),
                Ok(MicPermission::Undetermined) | Err(_) => Err(CaptureError::PermissionDenied(
                    "microphone permission was not granted".to_string(),
                )),
            }
        }
    }
}

fn preferred_capture_spec() -> CaptureSpec {
    let devices = list_audio_input_devices();
    let chosen = devices
        .iter()
        .find(|d| d.is_default)
        .or_else(|| devices.first());
    if let Some(dev) = chosen {
        let rate = dev.sample_rate.clamp(8_000, 192_000);
        let channels = dev.channels.clamp(1, 2);
        CaptureSpec {
            sample_rate: rate,
            channels,
        }
    } else {
        CaptureSpec {
            sample_rate: 48_000,
            channels: 1,
        }
    }
}

impl AudioCaptureBackend for RuneAudioCapture {
    fn open(
        &self,
        on_samples: SampleCallback,
    ) -> Result<Box<dyn AudioCaptureHandle>, CaptureError> {
        #[cfg(target_os = "macos")]
        ensure_macos_mic_permission()?;

        let preferred = preferred_capture_spec();
        let candidates = [
            preferred,
            CaptureSpec {
                sample_rate: 48_000,
                channels: 1,
            },
            CaptureSpec {
                sample_rate: 16_000,
                channels: 1,
            },
        ];

        let mut last_err = None;
        for spec in candidates {
            let cb = Arc::clone(&on_samples);
            let cfg = AudioInputConfig::new(spec.sample_rate, spec.channels)
                .on_samples(move |samples| cb(samples));
            match AudioInputStream::open(cfg) {
                Ok(stream) => return Ok(Box::new(RuneCaptureHandle { stream })),
                Err(err @ AudioInputError::PermissionDenied(_))
                | Err(err @ AudioInputError::DeviceNotFound(_))
                | Err(err @ AudioInputError::Unsupported) => {
                    return Err(map_audio_input_error(err));
                }
                Err(err) => {
                    last_err = Some(err);
                }
            }
        }

        Err(last_err.map_or_else(
            || CaptureError::OpenFailed("no supported audio input format".to_string()),
            map_audio_input_error,
        ))
    }
}

// ── Deterministic fake capture for unit and integration tests ───────────────────────────────

#[cfg(test)]
type SampleCallbackSlot = Arc<Mutex<Option<SampleCallback>>>;

#[cfg(test)]
pub struct FakeCaptureControl {
    stopped: Arc<AtomicBool>,
    state: Arc<Mutex<CaptureState>>,
    callback: SampleCallbackSlot,
}

#[cfg(test)]
impl FakeCaptureControl {
    /// Pushes interleaved `f32` samples if the fake handle is still running.
    pub fn push_samples(&self, samples: &[f32]) -> bool {
        if self.stopped.load(Ordering::Acquire) {
            return false;
        }
        let cb = self.callback.lock().ok().and_then(|g| g.clone());
        if let Some(cb) = cb {
            cb(samples);
            true
        } else {
            false
        }
    }

    /// Simulates a microphone disconnect mid-dictation.
    pub fn lose_device(&self, reason: impl Into<String>) {
        self.stopped.store(true, Ordering::Release);
        if let Ok(mut st) = self.state.lock() {
            *st = CaptureState::DeviceLost(reason.into());
        }
        if let Ok(mut cb) = self.callback.lock() {
            *cb = None;
        }
    }

    pub fn is_stopped(&self) -> bool {
        self.stopped.load(Ordering::Acquire)
    }
}

#[cfg(test)]
struct FakeCaptureHandle {
    spec: CaptureSpec,
    stopped: Arc<AtomicBool>,
    state: Arc<Mutex<CaptureState>>,
    callback: SampleCallbackSlot,
}

#[cfg(test)]
impl AudioCaptureHandle for FakeCaptureHandle {
    fn spec(&self) -> CaptureSpec {
        self.spec
    }

    fn state(&self) -> CaptureState {
        self.state
            .lock()
            .map(|g| g.clone())
            .unwrap_or(CaptureState::Stopped)
    }

    fn stop(&self) {
        self.stopped.store(true, Ordering::Release);
        if let Ok(mut st) = self.state.lock()
            && *st == CaptureState::Running
        {
            *st = CaptureState::Stopped;
        }
        if let Ok(mut cb) = self.callback.lock() {
            *cb = None;
        }
    }
}

#[cfg(test)]
impl Drop for FakeCaptureHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Test backend that never opens real OS audio hardware.
#[cfg(test)]
pub struct FakeAudioCapture {
    spec: CaptureSpec,
    fail_with: Option<CaptureError>,
    last_control: Mutex<Option<Arc<FakeCaptureControl>>>,
    on_open: Option<Arc<dyn Fn(Arc<FakeCaptureControl>) + Send + Sync>>,
}

#[cfg(test)]
impl FakeAudioCapture {
    pub fn new(
        spec: CaptureSpec,
        on_open: impl Fn(Arc<FakeCaptureControl>) + Send + Sync + 'static,
    ) -> Self {
        Self {
            spec,
            fail_with: None,
            last_control: Mutex::new(None),
            on_open: Some(Arc::new(on_open)),
        }
    }

    pub fn failing(err: CaptureError) -> Self {
        Self {
            spec: CaptureSpec {
                sample_rate: 48_000,
                channels: 1,
            },
            fail_with: Some(err),
            last_control: Mutex::new(None),
            on_open: None,
        }
    }

    pub fn last_control(&self) -> Option<Arc<FakeCaptureControl>> {
        self.last_control.lock().ok().and_then(|g| g.clone())
    }
}

#[cfg(test)]
impl AudioCaptureBackend for FakeAudioCapture {
    fn open(
        &self,
        on_samples: SampleCallback,
    ) -> Result<Box<dyn AudioCaptureHandle>, CaptureError> {
        if let Some(err) = &self.fail_with {
            return Err(err.clone());
        }
        let stopped = Arc::new(AtomicBool::new(false));
        let state = Arc::new(Mutex::new(CaptureState::Running));
        let callback = Arc::new(Mutex::new(Some(on_samples)));
        let control = Arc::new(FakeCaptureControl {
            stopped: Arc::clone(&stopped),
            state: Arc::clone(&state),
            callback: Arc::clone(&callback),
        });
        if let Ok(mut slot) = self.last_control.lock() {
            *slot = Some(Arc::clone(&control));
        }
        if let Some(hook) = &self.on_open {
            hook(control);
        }
        Ok(Box::new(FakeCaptureHandle {
            spec: self.spec,
            stopped,
            state,
            callback,
        }))
    }
}
