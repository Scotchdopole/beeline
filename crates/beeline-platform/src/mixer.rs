//! The volume of the PC and of each app that plays sound: the same numbers as in Windows'
//! own volume mixer. Windows knows processes, not apps, so the processes of one app are
//! joined here. Nothing runs while no [`Mixer`] exists.

use std::collections::HashMap;
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{ERROR_SUCCESS, HANDLE, PROPERTYKEY};
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{
    AudioSessionStateActive, AudioSessionStateExpired, DEVICE_STATE_ACTIVE, IAudioSessionControl2,
    IAudioSessionManager2, IMMDevice, IMMDeviceEnumerator, ISimpleAudioVolume, MMDeviceEnumerator, eRender,
};
use windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::Shell::{IShellItem, SHCreateItemFromParsingName, SIGDN_NORMALDISPLAY};
use windows_core::{GUID, HSTRING, Interface, Owned, PWSTR};

use crate::apps::{ComApartment, IconPixels, PKEY_LINK_TARGET, item_icon, string_property, take_string};
use crate::speakers::{Volume, percent, speakers};

/// Apps come and go, and other programs turn the volume too.
const LOOK_EVERY: Duration = Duration::from_millis(500);

/// `System.FileDescription`: the name a program gives itself.
const PKEY_FILE_DESCRIPTION: PROPERTYKEY =
    PROPERTYKEY { fmtid: GUID::from_u128(0x0cef7d53_fa64_11d1_a203_0000f81fedee), pid: 3 };

/// Whose volume.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Channel {
    /// The whole PC.
    Speakers,
    /// An app, by [`MixerApp::id`].
    App(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MixerApp {
    pub id: String,
    pub name: String,
    pub icon: Option<Arc<IconPixels>>,
    pub volume: Volume,
    /// It is the player of the song asked about.
    pub plays_song: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MixerLevels {
    /// `None` without a sound device.
    pub speakers: Option<Volume>,
    /// Always in the same order; new apps come last.
    pub apps: Vec<MixerApp>,
    /// How many changes by [`Mixer::set`] these levels include.
    pub changes: u64,
}

/// Reads the levels on its own thread until dropped.
pub struct Mixer {
    changes: mpsc::Sender<(Channel, Volume)>,
}

impl Mixer {
    /// `song_app`: the player of the current song, as the media controls name it. `icon_size`
    /// is in physical pixels. `changed` runs on the mixer's thread.
    pub fn start(
        song_app: Option<String>,
        icon_size: u32,
        changed: impl Fn(MixerLevels) + Send + 'static,
    ) -> Option<Self> {
        let (changes, queue) = mpsc::channel();
        std::thread::Builder::new()
            .name("beeline-mixer".into())
            .spawn(move || run(&queue, song_app.as_deref(), icon_size, &changed))
            .ok()?;
        Some(Self { changes })
    }

    pub fn set(&self, channel: Channel, volume: Volume) {
        let _ = self.changes.send((channel, volume));
    }
}

/// What an app is called and looks like: looked up once.
#[derive(Clone)]
struct Face {
    name: String,
    icon: Option<Arc<IconPixels>>,
    plays_song: bool,
}

/// An app with everything of it that plays sound.
struct Playing {
    id: String,
    active: bool,
    sessions: Vec<ISimpleAudioVolume>,
}

fn run(
    queue: &mpsc::Receiver<(Channel, Volume)>,
    song_app: Option<&str>,
    icon_size: u32,
    changed: &dyn Fn(MixerLevels),
) {
    let Ok(com) = ComApartment::new() else { return };
    let mut faces: HashMap<String, Face> = HashMap::new();
    let mut order: Vec<String> = Vec::new();
    let mut last: Option<MixerLevels> = None;
    let mut changes = 0;
    loop {
        let mut playing = sessions(&com);
        for app in &playing {
            if !faces.contains_key(&app.id) {
                faces.insert(app.id.clone(), face(&com, &app.id, song_app, icon_size));
            }
        }
        let name = |id: &str| faces.get(id).map(|face| face.name.to_lowercase()).unwrap_or_default();
        playing.sort_by_key(|app| (!app.active, name(&app.id)));
        order = arranged(order, playing.iter().map(|app| app.id.as_str()));
        playing.sort_by_key(|app| order.iter().position(|id| *id == app.id));

        let levels = MixerLevels {
            speakers: speakers_volume(&com),
            apps: playing
                .iter()
                .filter_map(|app| {
                    let face = faces.get(&app.id)?.clone();
                    Some(MixerApp {
                        id: app.id.clone(),
                        name: face.name,
                        icon: face.icon,
                        volume: app_volume(&com, &app.sessions)?,
                        plays_song: face.plays_song,
                    })
                })
                .collect(),
            changes,
        };
        if last.as_ref() != Some(&levels) {
            changed(levels.clone());
            last = Some(levels);
        }

        // Until it is time to look again, only what the user turns.
        let looked = Instant::now();
        while let Some(wait) = LOOK_EVERY.checked_sub(looked.elapsed()) {
            let first = match queue.recv_timeout(wait) {
                Ok(first) => first,
                Err(mpsc::RecvTimeoutError::Timeout) => break,
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
            };
            // Dragging sends many: only the newest of each counts.
            let mut newest = HashMap::new();
            for (channel, volume) in std::iter::once(first).chain(queue.try_iter()) {
                changes += 1;
                newest.insert(channel, volume);
            }
            for (channel, volume) in newest {
                // Refused or gone: the next look shows the real level again.
                let _ = match channel {
                    Channel::Speakers => set_speakers(&com, volume),
                    Channel::App(id) => playing
                        .iter()
                        .find(|app| app.id == id)
                        .map_or(Ok(()), |app| set_sessions(&com, &app.sessions, volume)),
                };
            }
        }
    }
}

/// Apps keep their place while the mixer is open; new ones go to the end.
fn arranged<'a>(mut order: Vec<String>, playing: impl Iterator<Item = &'a str>) -> Vec<String> {
    for id in playing {
        if !order.iter().any(|known| known == id) {
            order.push(id.to_owned());
        }
    }
    order
}

/// Whether the media controls mean this app by `song_app`. Store apps go by their id, others
/// by the name of their program ("Spotify.exe", "Chrome", "Chrome.UserData.Profile1") or by
/// an id of their own, whose Start menu entry leads to the program (`target`).
fn is_player(song_app: &str, id: &str, target: impl FnOnce() -> Option<String>) -> bool {
    let song_app = song_app.to_lowercase();
    if song_app.is_empty() {
        return false;
    }
    let id = id.to_lowercase();
    if id == song_app {
        return true;
    }
    let Some((_, file)) = id.rsplit_once('\\') else { return false };
    let stem = file.strip_suffix(".exe").unwrap_or(file);
    file == song_app
        || stem == song_app
        || song_app.strip_prefix(stem).is_some_and(|rest| rest.starts_with('.'))
        || target().is_some_and(|target| target.to_lowercase() == id)
}

fn shell_item(_com: &ComApartment, path: &str) -> Option<IShellItem> {
    // SAFETY: a documented shell call with a NUL-terminated string; COM is initialised (`_com`).
    unsafe { SHCreateItemFromParsingName(&HSTRING::from(path), None) }.ok()
}

/// `id`: a Store app's id, or the path of a program.
fn face(com: &ComApartment, id: &str, song_app: Option<&str>, icon_size: u32) -> Face {
    let file = id.rsplit_once('\\').map(|(_, file)| file);
    let item = match file {
        Some(_) => shell_item(com, id),
        None => shell_item(com, &format!("shell:AppsFolder\\{id}")),
    };
    let name = item.as_ref().and_then(|item| match file {
        Some(_) => string_property(item, &PKEY_FILE_DESCRIPTION),
        // SAFETY: a live item; `take_string` frees the returned buffer.
        None => unsafe { item.GetDisplayName(SIGDN_NORMALDISPLAY) }.ok().and_then(take_string),
    });
    let name = name.filter(|name| !name.trim().is_empty()).unwrap_or_else(|| {
        let file = file.unwrap_or(id);
        file.strip_suffix(".exe").unwrap_or(file).to_owned()
    });
    let start_menu_target = |song_app: &str| {
        let item = shell_item(com, &format!("shell:AppsFolder\\{song_app}"))?;
        string_property(&item, &PKEY_LINK_TARGET)
    };
    Face {
        name,
        icon: item.and_then(|item| item_icon(com, &item, icon_size)).map(Arc::new),
        plays_song: song_app.is_some_and(|app| is_player(app, id, || start_menu_target(app))),
    }
}

/// Every device that can play: a call often goes to the headset, music to the speakers.
fn devices(_com: &ComApartment) -> windows_core::Result<Vec<IMMDevice>> {
    // SAFETY: documented Core Audio calls; COM is initialised on this thread (`_com`).
    unsafe {
        let all: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let devices = all.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
        Ok((0..devices.GetCount()?).filter_map(|index| devices.Item(index).ok()).collect())
    }
}

fn sessions(com: &ComApartment) -> Vec<Playing> {
    let mut apps: Vec<Playing> = Vec::new();
    for device in devices(com).unwrap_or_default() {
        let _ = sessions_of(com, &device, &mut apps);
    }
    apps
}

fn sessions_of(_com: &ComApartment, device: &IMMDevice, apps: &mut Vec<Playing>) -> windows_core::Result<()> {
    // SAFETY: documented Core Audio calls on interfaces used only on this thread, where COM is
    // initialised (`_com`). No activation parameters are needed.
    unsafe {
        let manager: IAudioSessionManager2 = device.Activate(CLSCTX_ALL, None)?;
        let sessions = manager.GetSessionEnumerator()?;
        for index in 0..sessions.GetCount()? {
            let Ok(session) = sessions.GetSession(index).and_then(|session| session.cast::<IAudioSessionControl2>())
            else {
                continue;
            };
            let state = session.GetState()?;
            // S_OK: the beeps of Windows itself, which belong to no app.
            if state == AudioSessionStateExpired || session.IsSystemSoundsSession().0 == 0 {
                continue;
            }
            // Beeline's own alarm isn't something to turn down by accident.
            let process = session.GetProcessId().unwrap_or(0);
            if process == 0 || process == std::process::id() {
                continue;
            }
            let (Some(id), Ok(volume)) = (app_of(process), session.cast::<ISimpleAudioVolume>()) else { continue };
            let active = state == AudioSessionStateActive;
            match apps.iter_mut().find(|app| app.id == id) {
                Some(app) => {
                    app.active |= active;
                    app.sessions.push(volume);
                }
                None => apps.push(Playing { id, active, sessions: vec![volume] }),
            }
        }
    }
    Ok(())
}

/// The Store app a process belongs to, or else the path of its program.
fn app_of(process: u32) -> Option<String> {
    // SAFETY: the handle is closed by `Owned`; the buffers are passed with their lengths and
    // read only as far as Windows says it wrote.
    unsafe {
        let process: Owned<HANDLE> = Owned::new(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process).ok()?);
        let mut id = [0_u16; 256];
        let mut length = id.len() as u32;
        if GetApplicationUserModelId(*process, &raw mut length, Some(PWSTR(id.as_mut_ptr()))) == ERROR_SUCCESS {
            // The length counts the closing NUL.
            return Some(String::from_utf16_lossy(id.get(..length.saturating_sub(1) as usize)?));
        }
        let mut path = vec![0_u16; 1024];
        let mut length = path.len() as u32;
        QueryFullProcessImageNameW(*process, PROCESS_NAME_WIN32, PWSTR(path.as_mut_ptr()), &raw mut length).ok()?;
        Some(String::from_utf16_lossy(path.get(..length as usize)?))
    }
}

/// The loudest of an app's sessions; muted if they all are.
fn app_volume(_com: &ComApartment, sessions: &[ISimpleAudioVolume]) -> Option<Volume> {
    sessions
        .iter()
        .filter_map(|session| {
            // SAFETY: the interface was created on this thread, where COM is initialised (`_com`).
            unsafe {
                Some(Volume { percent: percent(session.GetMasterVolume().ok()?), muted: session.GetMute().ok()?.as_bool() })
            }
        })
        .reduce(|a, b| Volume { percent: a.percent.max(b.percent), muted: a.muted && b.muted })
}

fn set_sessions(_com: &ComApartment, sessions: &[ISimpleAudioVolume], volume: Volume) -> windows_core::Result<()> {
    for session in sessions {
        // SAFETY: as in `app_volume`; the event context may be null.
        unsafe {
            session.SetMasterVolume(f32::from(volume.percent) / 100.0, std::ptr::null())?;
            session.SetMute(volume.muted, std::ptr::null())?;
        }
    }
    Ok(())
}

/// The volume the PC's volume keys change.
fn endpoint(com: &ComApartment) -> windows_core::Result<IAudioEndpointVolume> {
    let speakers = speakers(com)?;
    // SAFETY: a documented Core Audio call; COM is initialised on this thread (`com`).
    unsafe { speakers.Activate(CLSCTX_ALL, None) }
}

fn speakers_volume(com: &ComApartment) -> Option<Volume> {
    let endpoint = endpoint(com).ok()?;
    // SAFETY: the interface was created on this thread, where COM is initialised (`com`).
    unsafe {
        Some(Volume {
            percent: percent(endpoint.GetMasterVolumeLevelScalar().ok()?),
            muted: endpoint.GetMute().ok()?.as_bool(),
        })
    }
}

fn set_speakers(com: &ComApartment, volume: Volume) -> windows_core::Result<()> {
    let endpoint = endpoint(com)?;
    // SAFETY: as in `speakers_volume`; the event context may be null.
    unsafe {
        endpoint.SetMasterVolumeLevelScalar(f32::from(volume.percent) / 100.0, std::ptr::null())?;
        endpoint.SetMute(volume.muted, std::ptr::null())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_player_is_found_by_any_of_its_names() {
        let none = || None;
        let spotify = r"C:\Users\someone\AppData\Roaming\Spotify\Spotify.exe";
        assert!(is_player("Spotify.exe", spotify, none));
        assert!(is_player("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify", "SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify", none));
        assert!(!is_player("Spotify.exe", "SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify", none));
        let chrome = r"C:\Program Files\Google\Chrome\Application\chrome.exe";
        assert!(is_player("Chrome", chrome, none));
        assert!(is_player("Chrome.UserData.Profile1", chrome, none));
        assert!(!is_player("ChromeCanary", chrome, none));
        assert!(!is_player("MSEdge", chrome, none));
        assert!(!is_player("", chrome, || Some(chrome.to_owned())));
        // Firefox: a number of its own, but the Start menu knows its program.
        let firefox = r"C:\Program Files\Mozilla Firefox\firefox.exe";
        assert!(is_player("308046B0AF4A39CB", firefox, || Some(firefox.to_uppercase())));
        assert!(!is_player("308046B0AF4A39CB", chrome, || Some(firefox.to_owned())));
    }

    #[test]
    fn apps_keep_their_place() {
        let order = arranged(Vec::new(), ["music", "browser"].into_iter());
        assert_eq!(order, ["music", "browser"]);
        // The music closed, a game came, and the music opened again.
        let order = arranged(order, ["game", "browser"].into_iter());
        assert_eq!(arranged(order, ["game", "music", "browser"].into_iter()), ["music", "browser", "game"]);
    }
}
