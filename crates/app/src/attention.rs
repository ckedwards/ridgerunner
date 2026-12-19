//! Getting your attention when a run off screen needs you or finishes:
//! sounds of the app's own, made here rather than shipped as files, and
//! system notifications.

use std::sync::OnceLock;
use std::sync::mpsc::{Sender, channel};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sound {
    /// Two plucked notes, rising: a run needs you.
    NeedsYou,
    /// One softer note: a run finished.
    Done,
}

const RATE: u32 = 48_000;

/// Plays a sound, without waiting for it. The sound device is opened on a
/// thread of its own the first time, and kept; with none, sounds are lost.
pub fn play(sound: Sound) {
    static PLAYER: OnceLock<Sender<Sound>> = OnceLock::new();
    let player = PLAYER.get_or_init(|| {
        let (send, receive) = channel::<Sound>();
        std::thread::spawn(move || {
            let mut sink = match rodio::DeviceSinkBuilder::open_default_sink() {
                Ok(sink) => sink,
                Err(e) => {
                    eprintln!("no sound device: {e}");
                    return;
                }
            };
            sink.log_on_drop(false);
            for sound in receive {
                let samples = samples(sound);
                sink.mixer().add(rodio::buffer::SamplesBuffer::new(
                    std::num::NonZero::new(1).unwrap(),
                    std::num::NonZero::new(RATE).unwrap(),
                    samples,
                ));
            }
        });
        send
    });
    let _ = player.send(sound);
}

/// The sound, as mono samples at [`RATE`].
fn samples(sound: Sound) -> Vec<f32> {
    // E5 then A5, a fourth up; and a single G4 for done.
    let notes: &[(f32, f32, f32)] = match sound {
        Sound::NeedsYou => &[(659.26, 0.0, 0.32), (880.0, 0.11, 0.32)],
        Sound::Done => &[(392.0, 0.0, 0.2)],
    };
    let length = 0.6;
    let mut out = vec![0.0f32; (length * RATE as f32) as usize];
    for &(pitch, start, volume) in notes {
        let from = (start * RATE as f32) as usize;
        for (i, sample) in out[from..].iter_mut().enumerate() {
            let t = i as f32 / RATE as f32;
            // A plucked string: a quick attack, a decay, and overtones
            // that die away sooner than the note.
            let attack = (t / 0.004).min(1.0);
            let tone = (1..=4)
                .map(|n| {
                    let n = n as f32;
                    (std::f32::consts::TAU * pitch * n * t).sin() / (n * n)
                        * (-t * (5.0 + 4.0 * n)).exp()
                })
                .sum::<f32>();
            *sample += volume * attack * tone;
        }
    }
    // Faded out at the end, so it doesn't click.
    let fade = (0.05 * RATE as f32) as usize;
    let n = out.len();
    for (i, sample) in out[n - fade..].iter_mut().enumerate() {
        *sample *= 1.0 - (i + 1) as f32 / fade as f32;
    }
    out
}

/// Shows a system notification, without waiting for it.
pub fn notify(summary: String, body: String) {
    std::thread::spawn(move || {
        let shown = notify_rust::Notification::new()
            .appname("Ridgerunner")
            .summary(&summary)
            .body(&body)
            .show();
        if let Err(e) = shown {
            eprintln!("notification: {e}");
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sounds_stay_in_range_and_end_quietly() {
        for sound in [Sound::NeedsYou, Sound::Done] {
            let s = samples(sound);
            assert!(s.iter().all(|x| x.abs() < 1.0), "{sound:?} clips");
            assert!(s.iter().any(|x| x.abs() > 0.1), "{sound:?} is silent");
            assert_eq!(*s.last().unwrap(), 0.0);
        }
    }
}
