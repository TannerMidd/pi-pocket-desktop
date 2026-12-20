//! Native spoken-reply pipeline for Pippen voice (`POST /api/x/pippen-voice/speak` and `prepare`):
//! - [`text`]: Markdown-to-speech text normalization matching `web/speech.js`.
//! - [`player`]: Real-time streaming PCM16LE audio playback via `rune-media-av::AudioOutput` with
//!   prefetching, live RMS level reporting (~30 Hz), and immediate cancellation.

pub mod player;
pub mod text;

pub use player::{RuneAudioPlayback, SpeechCommand, SpeechCoordinator};
pub use text::{SPEECH_MAX_CHARS, speech_text};
