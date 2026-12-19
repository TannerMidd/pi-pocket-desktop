//! Pure streaming resampler to 16 kHz mono 16-bit PCM (`i16`) and RFC 4648 base64 PCM encoder.

/// Sample rate expected by Pi Pocket's Hush extension (`hush/capture.js`, `hush.ts`).
pub const TARGET_SAMPLE_RATE: u32 = 16_000;

/// Streaming resampler that downmixes interleaved `f32` frames to mono and converts to 16 kHz
/// signed 16-bit PCM (`i16`).
///
/// Mirrors `hush/capture.js` when downsampling (box-filter averaging with an exact integer phase
/// accumulator `phase_num / input_rate` so 44.1 kHz and 48 kHz never drift), and linearly
/// interpolates when upsampling from rates below 16 kHz.
#[derive(Debug, Clone)]
pub struct PcmResampler {
    input_rate: u64,
    channels: usize,
    phase_num: u64,
    sum: f64,
    count: u32,
    prev_sample: Option<f32>,
}

impl PcmResampler {
    /// Creates a resampler for interleaved `f32` audio at `input_rate` Hz and `channels` channels.
    /// Zero rates or channel counts are clamped to 1 so division by zero cannot happen.
    pub fn new(input_rate: u32, channels: u16) -> Self {
        let rate = u64::from(input_rate.max(1));
        let ch = usize::from(channels.max(1));
        Self {
            input_rate: rate,
            channels: ch,
            phase_num: 0,
            sum: 0.0,
            count: 0,
            prev_sample: None,
        }
    }

    /// Feeds interleaved `f32` samples (extra trailing samples shorter than one frame are ignored)
    /// and appends resampled 16 kHz mono `i16` samples to `out`.
    pub fn push_interleaved(&mut self, samples: &[f32], out: &mut Vec<i16>) {
        let ch = self.channels;
        let frames = samples.len() / ch;
        if frames == 0 {
            return;
        }
        let target_rate = u64::from(TARGET_SAMPLE_RATE);

        if self.input_rate == target_rate {
            out.reserve(frames);
            for frame in samples.chunks_exact(ch) {
                let mono = downmix_frame(frame);
                out.push(f32_to_i16(mono));
            }
            return;
        }

        if self.input_rate > target_rate {
            let estimated =
                ((frames as u64).saturating_mul(target_rate) / self.input_rate) as usize + 1;
            out.reserve(estimated);
            for frame in samples.chunks_exact(ch) {
                let mono = f64::from(downmix_frame(frame));
                self.sum += mono;
                self.count += 1;
                self.phase_num += target_rate;

                if self.phase_num >= self.input_rate {
                    let avg = (self.sum / f64::from(self.count)) as f32;
                    out.push(f32_to_i16(avg));
                    self.phase_num -= self.input_rate;
                    self.sum = 0.0;
                    self.count = 0;
                }
            }
            return;
        }

        // Upsampling path (`input_rate < 16_000`): exact integer phase linear interpolation.
        let estimated =
            ((frames as u64).saturating_mul(target_rate) / self.input_rate) as usize + 2;
        out.reserve(estimated);
        for frame in samples.chunks_exact(ch) {
            let cur = downmix_frame(frame);
            let prev = self.prev_sample.unwrap_or(cur);
            while self.phase_num < target_rate {
                let t = (self.phase_num as f32) / (target_rate as f32);
                let sample = prev + (cur - prev) * t;
                out.push(f32_to_i16(sample));
                self.phase_num += self.input_rate;
            }
            self.phase_num -= target_rate;
            self.prev_sample = Some(cur);
        }
    }
}

#[inline]
fn downmix_frame(frame: &[f32]) -> f32 {
    if frame.len() == 1 {
        let s = frame[0];
        return if s.is_finite() { s } else { 0.0 };
    }
    let mut sum = 0.0f32;
    for &sample in frame {
        if sample.is_finite() {
            sum += sample;
        }
    }
    sum / (frame.len() as f32)
}

#[inline]
pub(crate) fn f32_to_i16(sample: f32) -> i16 {
    let clamped = if sample.is_finite() {
        sample.clamp(-1.0, 1.0)
    } else {
        0.0
    };
    if clamped < 0.0 {
        (clamped * 32_768.0).round().clamp(-32_768.0, 32_767.0) as i16
    } else {
        (clamped * 32_767.0).round().clamp(-32_768.0, 32_767.0) as i16
    }
}

/// Encodes signed 16-bit little-endian PCM samples as standard base64 (RFC 4648), matching
/// `hush/index.js` (`base64(Int16Array)`).
pub fn encode_pcm_i16_base64(samples: &[i16]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

    let total_bytes = samples.len().saturating_mul(2);
    if total_bytes == 0 {
        return String::new();
    }

    let mut bytes = Vec::with_capacity(total_bytes);
    for &sample in samples {
        bytes.extend_from_slice(&sample.to_le_bytes());
    }

    let mut out = String::with_capacity(total_bytes.div_ceil(3) * 4);
    let (chunks, remainder) = bytes.as_chunks::<3>();
    for chunk in chunks {
        let n = (u32::from(chunk[0]) << 16) | (u32::from(chunk[1]) << 8) | u32::from(chunk[2]);
        out.push(TABLE[((n >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3f) as usize] as char);
        out.push(TABLE[((n >> 6) & 0x3f) as usize] as char);
        out.push(TABLE[(n & 0x3f) as usize] as char);
    }

    match remainder {
        [a] => {
            let n = u32::from(*a) << 16;
            out.push(TABLE[((n >> 18) & 0x3f) as usize] as char);
            out.push(TABLE[((n >> 12) & 0x3f) as usize] as char);
            out.push('=');
            out.push('=');
        }
        [a, b] => {
            let n = (u32::from(*a) << 16) | (u32::from(*b) << 8);
            out.push(TABLE[((n >> 18) & 0x3f) as usize] as char);
            out.push(TABLE[((n >> 12) & 0x3f) as usize] as char);
            out.push(TABLE[((n >> 6) & 0x3f) as usize] as char);
            out.push('=');
        }
        _ => {}
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resampler_48khz_mono_produces_exact_16khz_count_and_dc_value() {
        let mut r = PcmResampler::new(48_000, 1);
        let input = vec![0.5f32; 48_000];
        let mut out = Vec::new();
        r.push_interleaved(&input, &mut out);
        assert_eq!(out.len(), 16_000);
        assert!(out.iter().all(|&s| (s - 16_384).abs() <= 1));
    }

    #[test]
    fn resampler_44100hz_mono_matches_16khz_across_chunks() {
        let mut r = PcmResampler::new(44_100, 1);
        let input = vec![-0.25f32; 44_100];
        let mut out = Vec::new();
        // Feed in irregular chunk sizes to ensure fractional phase carries across boundaries.
        for chunk in input.chunks(513) {
            r.push_interleaved(chunk, &mut out);
        }
        assert_eq!(out.len(), 16_000);
        assert!(out.iter().all(|&s| (s - (-8_192)).abs() <= 1));
    }

    #[test]
    fn resampler_48khz_stereo_downmixes_and_preserves_tone_frequency() {
        let mut r = PcmResampler::new(48_000, 2);
        let freq_hz = 400.0f32;
        let mut interleaved = Vec::with_capacity(48_000 * 2);
        for i in 0..48_000 {
            let phase = 2.0 * std::f32::consts::PI * freq_hz * (i as f32) / 48_000.0;
            let s = 0.8 * phase.sin();
            // Left has signal, right has 0 -> mono downmix should be 0.4 * sin.
            interleaved.push(s);
            interleaved.push(0.0);
        }
        let mut out = Vec::new();
        r.push_interleaved(&interleaved, &mut out);
        assert_eq!(out.len(), 16_000);

        // Count rising zero-crossings over 1 second -> should equal ~400 Hz.
        let crossings = out.windows(2).filter(|w| w[0] <= 0 && w[1] > 0).count();
        assert!(
            (398..=402).contains(&crossings),
            "expected ~400 Hz tone after resample, got {crossings} crossings"
        );
        let peak = out.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0);
        assert!(
            (12_000..=13_500).contains(&peak),
            "expected downmixed peak ~0.4 * 32767 = 13107, got {peak}"
        );
    }

    #[test]
    fn resampler_16khz_passthrough_and_clamping() {
        let mut r = PcmResampler::new(16_000, 1);
        let mut out = Vec::new();
        r.push_interleaved(&[-2.0, -1.0, 0.0, 1.0, 2.0, f32::NAN], &mut out);
        assert_eq!(out, vec![i16::MIN, i16::MIN, 0, i16::MAX, i16::MAX, 0]);
    }

    #[test]
    fn resampler_8khz_upsamples_to_16khz() {
        let mut r = PcmResampler::new(8_000, 1);
        let input = vec![0.5f32; 8_000];
        let mut out = Vec::new();
        r.push_interleaved(&input, &mut out);
        assert_eq!(out.len(), 16_000);
        assert!(out.iter().all(|&s| (s - 16_384).abs() <= 1));
    }

    #[test]
    fn base64_pcm_matches_rfc4648_and_little_endian_layout() {
        assert_eq!(encode_pcm_i16_base64(&[]), "");
        // [0x01, 0x00] -> "AQA="
        assert_eq!(encode_pcm_i16_base64(&[1]), "AQA=");
        // [0x01, 0x00, 0x02, 0x00] -> "AQACAA=="
        assert_eq!(encode_pcm_i16_base64(&[1, 2]), "AQACAA==");
        // [0x01, 0x00, 0x02, 0x00, 0x03, 0x00] -> 6 bytes -> "AQACAAMA"
        assert_eq!(encode_pcm_i16_base64(&[1, 2, 3]), "AQACAAMA");
        // [0x00, 0x80] (-32768) -> "AIA="
        assert_eq!(encode_pcm_i16_base64(&[i16::MIN]), "AIA=");
    }
}
