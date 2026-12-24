//! The volume of the PC, the one its volume keys change, and how loud it is right now.
//! The loudness is a single number from Windows: no sound is captured.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use windows::Win32::Media::Audio::Endpoints::{IAudioEndpointVolume, IAudioMeterInformation};
use windows::Win32::Media::Audio::{IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator, eMultimedia, eRender};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};

use crate::apps::ComApartment;

/// Percent per step, as with the volume keys.
const STEP: i32 = 2;
/// How often the loudness is read while listening.
const LISTEN_EVERY: Duration = Duration::from_millis(33);
/// The user can switch to another device: it is looked up again this often.
const SAME_DEVICE: Duration = Duration::from_secs(2);
/// Quieter than this is silence.
const SILENCE: f32 = 0.001;
/// How fast a loud moment is forgotten, in seconds.
const FORGET: f32 = 8.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Volume {
    pub percent: u8,
    pub muted: bool,
}

impl Volume {
    /// Louder by so many steps, or quieter if negative. Louder also ends a mute.
    #[must_use]
    pub fn turned(self, steps: i32) -> Self {
        Self { percent: stepped(self.percent, steps), muted: self.muted && steps <= 0 }
    }
}

enum Job {
    Turn(i32),
    Listen(bool),
}

/// Works on its own thread, which sleeps while there is nothing to do.
pub struct Speakers {
    jobs: mpsc::Sender<Job>,
    /// The bits of an `f32`.
    loudness: Arc<AtomicU32>,
}

impl Speakers {
    /// `turned` runs on the speakers' thread, with the new volume.
    pub fn start(turned: impl Fn(Volume) + Send + 'static) -> Option<Self> {
        let (jobs, queue) = mpsc::channel();
        let loudness = Arc::new(AtomicU32::new(0));
        let shared = loudness.clone();
        std::thread::Builder::new()
            .name("beeline-speakers".into())
            .spawn(move || run(&queue, &shared, turned))
            .ok()?;
        Some(Self { jobs, loudness })
    }

    /// Louder by so many steps, or quieter if negative.
    pub fn turn(&self, steps: i32) {
        let _ = self.jobs.send(Job::Turn(steps));
    }

    /// Starts or stops reading the loudness.
    pub fn listen(&self, on: bool) {
        let _ = self.jobs.send(Job::Listen(on));
    }

    /// How loud it is right now, compared with the last few seconds: 0 to 1.
    pub fn loudness(&self) -> f32 {
        f32::from_bits(self.loudness.load(Ordering::Relaxed))
    }
}

fn run(queue: &mpsc::Receiver<Job>, loudness: &AtomicU32, turned: impl Fn(Volume)) {
    let Ok(com) = ComApartment::new() else { return };
    let mut listening = false;
    let mut meter: Option<(IAudioMeterInformation, Instant)> = None;
    let mut scale = Scale::default();
    loop {
        let first = if listening {
            match queue.recv_timeout(LISTEN_EVERY) {
                Ok(job) => Some(job),
                Err(mpsc::RecvTimeoutError::Timeout) => None,
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
            }
        } else {
            match queue.recv() {
                Ok(job) => Some(job),
                Err(mpsc::RecvError) => return,
            }
        };
        // A fast scroll sends many steps: take them together.
        let mut steps = 0_i32;
        for job in first.into_iter().chain(queue.try_iter()) {
            match job {
                Job::Turn(more) => steps = steps.saturating_add(more),
                Job::Listen(on) => listening = on,
            }
        }
        // Without a sound device there is nothing to turn.
        if steps != 0
            && let Ok(volume) = turn(&com, steps)
        {
            turned(volume);
        }
        if !listening {
            meter = None;
            loudness.store(0, Ordering::Relaxed);
            continue;
        }
        if meter.as_ref().is_none_or(|(_, since)| since.elapsed() > SAME_DEVICE) {
            meter = find_meter(&com).ok().map(|meter| (meter, Instant::now()));
        }
        let peak = meter.as_ref().and_then(|(meter, _)| peak(&com, meter).ok());
        if peak.is_none() {
            meter = None;
        }
        loudness.store(scale.relative(peak.unwrap_or(0.0), LISTEN_EVERY.as_secs_f32()).to_bits(), Ordering::Relaxed);
    }
}

/// Music at a low volume moves as much as at full volume: each moment is compared with the
/// loudest one of the last few seconds.
#[derive(Default)]
struct Scale {
    loudest: f32,
}

impl Scale {
    fn relative(&mut self, peak: f32, seconds: f32) -> f32 {
        self.loudest = (self.loudest * (-seconds / FORGET).exp()).max(peak).max(SILENCE);
        if peak < SILENCE {
            return 0.0;
        }
        // Music rarely falls below a third of its peaks: use the whole range above.
        ((peak / self.loudest - 0.3) / 0.7).clamp(0.0, 1.0)
    }
}

/// The device that plays sound.
pub(crate) fn speakers(_com: &ComApartment) -> windows_core::Result<IMMDevice> {
    // SAFETY: documented Core Audio calls; COM is initialised on this thread (`_com`).
    unsafe {
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        devices.GetDefaultAudioEndpoint(eRender, eMultimedia)
    }
}

fn find_meter(com: &ComApartment) -> windows_core::Result<IAudioMeterInformation> {
    let speakers = speakers(com)?;
    // SAFETY: as in `speakers`; no activation parameters are needed.
    unsafe { speakers.Activate(CLSCTX_ALL, None) }
}

fn peak(_com: &ComApartment, meter: &IAudioMeterInformation) -> windows_core::Result<f32> {
    // SAFETY: the interface was created on this thread, where COM is initialised (`_com`).
    unsafe { meter.GetPeakValue() }
}

fn turn(com: &ComApartment, steps: i32) -> windows_core::Result<Volume> {
    let speakers = speakers(com)?;
    // SAFETY: documented Core Audio calls on interfaces used only on this thread, where COM
    // is initialised (`com`). The event context may be null.
    unsafe {
        let volume: IAudioEndpointVolume = speakers.Activate(CLSCTX_ALL, None)?;
        let before = percent(volume.GetMasterVolumeLevelScalar()?);
        let after = stepped(before, steps);
        if after != before {
            volume.SetMasterVolumeLevelScalar(f32::from(after) / 100.0, std::ptr::null())?;
        }
        let mut muted = volume.GetMute()?.as_bool();
        if muted && steps > 0 {
            volume.SetMute(false, std::ptr::null())?;
            muted = false;
        }
        Ok(Volume { percent: after, muted })
    }
}

pub(crate) fn percent(level: f32) -> u8 {
    (level.clamp(0.0, 1.0) * 100.0).round() as u8
}

fn stepped(percent: u8, steps: i32) -> u8 {
    i32::from(percent).saturating_add(steps.saturating_mul(STEP)).clamp(0, 100) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_stay_between_silent_and_full() {
        assert_eq!(stepped(46, 1), 48);
        assert_eq!(stepped(46, -3), 40);
        assert_eq!(stepped(99, 1), 100);
        assert_eq!(stepped(1, -1), 0);
        assert_eq!(stepped(50, i32::MAX), 100);
        assert_eq!(stepped(50, i32::MIN), 0);
        let muted = Volume { percent: 40, muted: true };
        assert_eq!(muted.turned(1), Volume { percent: 42, muted: false });
        assert_eq!(muted.turned(-1), Volume { percent: 38, muted: true });
        assert_eq!(percent(0.456), 46);
        assert_eq!(percent(1.5), 100);
    }

    #[test]
    fn quiet_music_moves_as_much_as_loud_music() {
        let beat = [1.0, 0.8, 0.5, 0.3, 0.9];
        let follow = |volume: f32| {
            let mut scale = Scale::default();
            beat.map(|peak| (scale.relative(peak * volume, 0.033) * 100.0).round())
        };
        assert_eq!(follow(1.0), follow(0.02));
        assert_eq!(follow(0.02)[0], 100.0);
        assert!(follow(0.02)[3] < 5.0);
        let mut scale = Scale::default();
        assert_eq!(scale.relative(0.0, 0.033), 0.0);
        assert_eq!(scale.relative(0.0005, 0.033), 0.0, "noise isn't music");
    }
}
