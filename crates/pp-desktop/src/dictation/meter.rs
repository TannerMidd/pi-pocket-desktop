use std::time::{Duration, Instant};

const PERIOD: Duration = Duration::from_millis(40);

/// Oldest to newest, with each bar scaled to 0..=255.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Waveform(pub [u8; 28]);

/// Driven only by incoming mono PCM, never by a timer or the audio callback thread.
pub(super) struct InputMeter {
    last: Instant,
    energy: f64,
    count: usize,
    envelope: f32,
    waveform: Waveform,
}

impl InputMeter {
    pub(super) fn new(now: Instant) -> Self {
        Self {
            last: now,
            energy: 0.0,
            count: 0,
            envelope: 0.0,
            waveform: Waveform::default(),
        }
    }

    pub(super) fn push(&mut self, pcm: &[i16], now: Instant) -> Option<Waveform> {
        if pcm.is_empty() {
            return None;
        }
        for &sample in pcm {
            self.energy += f64::from(sample) * f64::from(sample);
        }
        self.count += pcm.len();
        let elapsed = now.duration_since(self.last);
        if elapsed < PERIOD {
            return None;
        }
        self.last = now;
        let rms = (self.energy / self.count as f64).sqrt() as f32 / 32768.0;
        self.energy = 0.0;
        self.count = 0;

        // Map -54..-9 dBFS to the bar range. Rise quickly, release more slowly between syllables.
        let target = ((20.0 * rms.log10() + 54.0) / 45.0).clamp(0.0, 1.0);
        let tau = if target > self.envelope { 0.025 } else { 0.105 };
        self.envelope += (target - self.envelope) * (1.0 - (-elapsed.as_secs_f32() / tau).exp());
        let previous = self.waveform;
        self.waveform.0.rotate_left(1);
        *self.waveform.0.last_mut().unwrap() = (self.envelope * 255.0).round() as u8;
        (previous != self.waveform).then_some(self.waveform)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn integrates_short_buffers_and_does_not_burst_after_a_stall() {
        let start = Instant::now();
        let mut meter = InputMeter::new(start);
        for ms in 1..40 {
            assert_eq!(
                meter.push(&[4096; 16], start + Duration::from_millis(ms)),
                None
            );
        }
        let first = meter.push(&[0; 16], start + PERIOD).unwrap();
        assert!((140..180).contains(first.0.last().unwrap()));
        let later = start + PERIOD * 8;
        let next = meter.push(&[i16::MIN; 640], later).unwrap();
        assert_eq!(next.0[26], first.0[27]);
        assert_eq!(next.0[27], 255);
        assert_eq!(meter.push(&[0; 640], later), None);
    }

    #[test]
    fn speech_attack_release_and_silence_settle_without_updates() {
        let mut now = Instant::now();
        let mut meter = InputMeter::new(now);
        let mut tick = |sample| {
            now += PERIOD;
            meter.push(&[sample; 640], now)
        };
        assert_eq!(tick(0), None);
        assert_eq!(tick(30), None);
        let first = tick(16000).unwrap().0[27];
        let second = tick(-16000).unwrap().0[27];
        assert!(first > 180 && first < second && second < 255);
        let release = tick(0).unwrap().0[27];
        assert!(release < second && release > second / 2);
        let mut last = None;
        for _ in 0..50 {
            if let Some(wave) = tick(0) {
                last = Some(wave);
            }
        }
        assert_eq!(last, Some(Waveform::default()));
        assert_eq!(tick(0), None);
        assert_eq!(meter.push(&[], now + PERIOD), None);
    }
}
