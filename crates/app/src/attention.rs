//! Getting your attention when a run off screen needs you or finishes:
//! sounds of the app's own, made here rather than shipped as files, and
//! system notifications.

use std::sync::OnceLock;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sound {
    /// Two plucked notes, rising: a run needs you.
    NeedsYou,
    /// One softer note: a run finished.
    Done,
}

const RATE: u32 = 48_000;

/// How long the sound device stays open after the last sound ends, so a
/// burst of sounds opens it once.
const LINGER: Duration = Duration::from_secs(2);

/// Plays a sound, without waiting for it. A thread of its own opens the
/// sound device for it and closes it again once sounds have stopped, so
/// the speakers can sleep between them; with no device, sounds are lost.
pub fn play(sound: Sound) {
    static PLAYER: OnceLock<Sender<Sound>> = OnceLock::new();
    let player = PLAYER.get_or_init(|| {
        let (send, receive) = channel::<Sound>();
        std::thread::spawn(move || {
            let mut warned = false;
            serve(
                receive,
                LINGER,
                || match rodio::DeviceSinkBuilder::open_default_sink() {
                    Ok(mut sink) => {
                        sink.log_on_drop(false);
                        Some(sink)
                    }
                    Err(e) => {
                        if !std::mem::replace(&mut warned, true) {
                            eprintln!("no sound device: {e}");
                        }
                        None
                    }
                },
                |sink, sound| {
                    let samples = samples(sound);
                    let length = Duration::from_secs_f64(samples.len() as f64 / RATE as f64);
                    sink.mixer().add(rodio::buffer::SamplesBuffer::new(
                        std::num::NonZero::new(1).unwrap(),
                        std::num::NonZero::new(RATE).unwrap(),
                        samples,
                    ));
                    length
                },
            );
        });
        send
    });
    let _ = player.send(sound);
}

/// Plays each sound that arrives on a device opened for it, which is
/// dropped once `linger` has passed since the last sound ended. `start`
/// starts a sound and says how long it lasts.
fn serve<D>(
    sounds: Receiver<Sound>,
    linger: Duration,
    mut open: impl FnMut() -> Option<D>,
    mut start: impl FnMut(&D, Sound) -> Duration,
) {
    while let Ok(first) = sounds.recv() {
        let Some(device) = open() else { continue };
        let mut ends = Instant::now() + start(&device, first);
        loop {
            let wait = (ends + linger).saturating_duration_since(Instant::now());
            match sounds.recv_timeout(wait) {
                Ok(sound) => ends = ends.max(Instant::now() + start(&device, sound)),
                Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }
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

    /// A device that says when it's opened and dropped.
    struct Device(Sender<&'static str>);

    impl Drop for Device {
        fn drop(&mut self) {
            let _ = self.0.send("closed");
        }
    }

    #[test]
    fn the_device_is_held_only_while_sounds_play() {
        let (send, receive) = channel();
        let (events, log) = channel();
        let started = events.clone();
        let server = std::thread::spawn(move || {
            serve(
                receive,
                Duration::from_millis(50),
                || {
                    events.send("opened").unwrap();
                    Some(Device(events.clone()))
                },
                |_, _| {
                    started.send("sound").unwrap();
                    Duration::from_millis(20)
                },
            )
        });
        // A burst shares one opening.
        send.send(Sound::NeedsYou).unwrap();
        send.send(Sound::Done).unwrap();
        let next = || log.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(
            [next(), next(), next(), next()],
            ["opened", "sound", "sound", "closed"]
        );
        // A later sound opens it again.
        send.send(Sound::Done).unwrap();
        assert_eq!([next(), next(), next()], ["opened", "sound", "closed"]);
        drop(send);
        server.join().unwrap();
    }

    #[test]
    fn with_no_device_sounds_are_lost() {
        let (send, receive) = channel();
        send.send(Sound::Done).unwrap();
        drop(send);
        let mut opens = 0;
        serve(
            receive,
            Duration::ZERO,
            || {
                opens += 1;
                None::<()>
            },
            |_, _| unreachable!(),
        );
        assert_eq!(opens, 1);
    }
}
