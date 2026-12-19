//! PCM chunker for Hush streaming (`POST /api/x/hush/listen`).
//!
//! Mirrors `hush/index.js`: sends when at least `SEND_SAMPLES` (4,000 = 0.25 s) are queued,
//! caps each HTTP request at `MAX_SAMPLES` (48,000 = 3.0 s; server limit is 4.0 s), and marks
//! the final request with `end: true` once flushed.

use std::collections::VecDeque;

use super::resampler::TARGET_SAMPLE_RATE;

/// Minimum samples queued before sending an incremental request (0.25 s at 16 kHz).
pub const SEND_SAMPLES: usize = (TARGET_SAMPLE_RATE as usize) / 4;

/// Maximum samples sent in a single `/api/x/hush/listen` request (3.0 s at 16 kHz; server max is 4 s).
pub const MAX_SAMPLES: usize = (TARGET_SAMPLE_RATE as usize) * 3;

/// Bounded buffer cap (30 s of 16 kHz PCM) so a stalled server cannot grow memory without bound.
pub const MAX_BUFFERED_SAMPLES: usize = (TARGET_SAMPLE_RATE as usize) * 30;

/// One ready-to-send PCM slice for `/api/x/hush/listen`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PcmChunk {
    pub samples: Vec<i16>,
    pub end: bool,
}

/// Accumulates 16 kHz mono `i16` samples and yields bounded request chunks in FIFO order.
#[derive(Debug, Default)]
pub struct PcmChunker {
    buf: VecDeque<i16>,
    dropped: usize,
}

impl PcmChunker {
    pub fn new() -> Self {
        Self::default()
    }

    /// Number of queued 16 kHz samples waiting to be sent.
    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.buf.len()
    }

    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.buf.is_empty()
    }

    /// Total oldest samples dropped because the buffer exceeded [`MAX_BUFFERED_SAMPLES`].
    #[cfg(test)]
    pub fn dropped(&self) -> usize {
        self.dropped
    }

    /// Appends 16 kHz mono `i16` samples, dropping oldest samples if the bounded cap is exceeded.
    pub fn push(&mut self, samples: &[i16]) {
        if samples.is_empty() {
            return;
        }
        if samples.len() >= MAX_BUFFERED_SAMPLES {
            self.dropped = self
                .dropped
                .saturating_add(self.buf.len())
                .saturating_add(samples.len() - MAX_BUFFERED_SAMPLES);
            self.buf.clear();
            let start = samples.len() - MAX_BUFFERED_SAMPLES;
            self.buf.extend(&samples[start..]);
            return;
        }
        let overflow = (self.buf.len() + samples.len()).saturating_sub(MAX_BUFFERED_SAMPLES);
        if overflow > 0 {
            self.buf.drain(..overflow);
            self.dropped = self.dropped.saturating_add(overflow);
        }
        self.buf.extend(samples.iter().copied());
    }

    /// Takes the next chunk to send to `/api/x/hush/listen`, or `None` if more audio is needed.
    ///
    /// - When `flushed == false`: returns `None` until at least [`SEND_SAMPLES`] are queued;
    ///   otherwise drains up to [`MAX_SAMPLES`] with `end: false`.
    /// - When `flushed == true`: drains up to [`MAX_SAMPLES`]; sets `end: true` when no samples
    ///   remain afterwards (including an empty final chunk when called with an empty buffer).
    pub fn take_chunk(&mut self, flushed: bool) -> Option<PcmChunk> {
        if !flushed && self.buf.len() < SEND_SAMPLES {
            return None;
        }

        let count = self.buf.len().min(MAX_SAMPLES);
        let samples: Vec<i16> = self.buf.drain(..count).collect();
        let end = flushed && self.buf.is_empty();
        Some(PcmChunk { samples, end })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunker_waits_for_quarter_second_before_sending() {
        let mut c = PcmChunker::new();
        c.push(&vec![1; SEND_SAMPLES - 1]);
        assert!(c.take_chunk(false).is_none());
        assert_eq!(c.len(), SEND_SAMPLES - 1);

        c.push(&[2]);
        let chunk = c.take_chunk(false).expect("ready at SEND_SAMPLES");
        assert_eq!(chunk.samples.len(), SEND_SAMPLES);
        assert!(!chunk.end);
        assert!(c.is_empty());
    }

    #[test]
    fn chunker_caps_each_request_at_three_seconds_and_marks_only_last_end() {
        let mut c = PcmChunker::new();
        let total = MAX_SAMPLES + 12_000;
        let samples: Vec<i16> = (0..total).map(|i| (i % 1000) as i16).collect();
        c.push(&samples);

        let first = c.take_chunk(true).expect("first chunk");
        assert_eq!(first.samples.len(), MAX_SAMPLES);
        assert!(!first.end, "more samples remain, so end must be false");

        let second = c.take_chunk(true).expect("second chunk");
        assert_eq!(second.samples.len(), 12_000);
        assert!(second.end, "last chunk must carry end = true");
        assert!(c.is_empty());

        // Order preserved across split.
        let mut combined = first.samples;
        combined.extend(second.samples);
        assert_eq!(combined, samples);
    }

    #[test]
    fn chunker_flushed_empty_yields_empty_end_chunk() {
        let mut c = PcmChunker::new();
        let chunk = c.take_chunk(true).expect("flushed empty yields end chunk");
        assert!(chunk.samples.is_empty());
        assert!(chunk.end);
    }

    #[test]
    fn chunker_drops_oldest_when_exceeding_bound() {
        let mut c = PcmChunker::new();
        c.push(&vec![1; MAX_BUFFERED_SAMPLES]);
        c.push(&[42; 500]);
        assert_eq!(c.len(), MAX_BUFFERED_SAMPLES);
        assert_eq!(c.dropped(), 500);
        assert_eq!(c.buf.back().copied(), Some(42));
    }
}
