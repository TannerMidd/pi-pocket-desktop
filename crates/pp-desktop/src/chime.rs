//! The app's short sound for a widget's alert: 2 soft notes, the same as in the web app.

const RATE: u32 = 44_100;

/// The sound as a WAV file with 1 channel.
fn wav() -> Vec<u8> {
    let samples = (RATE as f32 * 1.2) as u32;
    let note = |pitch: f32, at: f32| {
        // Up in 15 ms, then down to nothing in 0.9 s.
        let volume = match at {
            _ if !(0.0..1.0).contains(&at) => 0.0,
            _ if at < 0.015 => 0.09 * at / 0.015,
            _ => 0.09 * (0.0001_f32 / 0.09).powf(((at - 0.015) / 0.885).min(1.0)),
        };
        volume * (std::f32::consts::TAU * pitch * at).sin()
    };
    let size = samples * 2;
    let mut out = Vec::with_capacity(44 + size as usize);
    out.extend(b"RIFF");
    out.extend((36 + size).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16_u32.to_le_bytes());
    out.extend([1_u16, 1].iter().flat_map(|n| n.to_le_bytes()));
    out.extend([RATE, RATE * 2].iter().flat_map(|n| n.to_le_bytes()));
    out.extend([2_u16, 16].iter().flat_map(|n| n.to_le_bytes()));
    out.extend(b"data");
    out.extend(size.to_le_bytes());
    for i in 0..samples {
        let at = i as f32 / RATE as f32;
        let level = note(659.0, at) + note(988.0, at - 0.14);
        out.extend(((level * f32::from(i16::MAX)) as i16).to_le_bytes());
    }
    out
}

/// Plays it 1 time. Tests are silent.
pub(crate) fn play() {
    if !cfg!(test) {
        play_now(&wav());
    }
}

#[cfg(target_os = "macos")]
fn play_now(sound: &[u8]) {
    use objc2::AnyThread;
    use objc2_app_kit::NSSound;
    use objc2_foundation::NSData;
    thread_local!(static LAST: std::cell::RefCell<Option<objc2::rc::Retained<NSSound>>> = const { std::cell::RefCell::new(None) });
    let sound = NSSound::initWithData(NSSound::alloc(), &NSData::with_bytes(sound));
    if let Some(sound) = sound {
        sound.play();
        // It ends when the last owner lets it go.
        LAST.set(Some(sound));
    }
}

/// Widgets do not run in the app on this system yet.
#[cfg(not(target_os = "macos"))]
fn play_now(_: &[u8]) {}

#[cfg(test)]
mod tests {
    #[test]
    fn the_sound_is_short_soft_and_a_real_file() {
        let wav = super::wav();
        assert_eq!((&wav[..4], &wav[8..12], &wav[36..40]), (&b"RIFF"[..], &b"WAVE"[..], &b"data"[..]));
        assert_eq!(wav.len(), 44 + 2 * 52_920);
        let loudest = wav[44..].chunks(2).map(|b| i16::from_le_bytes([b[0], b[1]]).unsigned_abs()).max().unwrap_or(0);
        assert!((1500..6000).contains(&loudest), "{loudest}");
        assert_eq!(&wav[wav.len() - 2..], &[0, 0]);
    }
}
