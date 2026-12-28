// The keyboard's and a headset's media keys, and Windows' media popup (beta.7): play, pause, next and previous, with
// the file's name, or a song's title, artist and cover. Only from the moment a video or song here has played until
// another kind of file (or nothing) is open: a photo, or a video that hasn't been started, never takes the keys from
// a music app. All of it runs on its own thread; the window only tells it what changed. `--media-keys-old` = without.
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use windows::Foundation::TypedEventHandler;
use windows::Media::{MediaPlaybackStatus, MediaPlaybackType, SystemMediaTransportControls, SystemMediaTransportControlsButton as B, SystemMediaTransportControlsButtonPressedEventArgs};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::Win32::System::WinRT::ISystemMediaTransportControlsInterop;
use windows::core::{HSTRING, Ref, Result, factory};

/// WM_APP_VIDEO code: a media key (lparam: 1 play, 2 pause, 3 next, 4 previous).
pub const MSG_MEDIA: usize = 50;

#[derive(Clone, PartialEq, Debug)]
pub struct Now {
    pub file: PathBuf,
    pub song: bool,
    pub playing: bool,
    pub several: bool,
}

#[derive(Default)]
pub struct Popup {
    to: Option<Sender<Option<Now>>>,
    last: Option<Now>,
}

impl Popup {
    /// What is open now (None: no video or song). Costs a comparison unless something changed.
    pub fn sync(&mut self, hwnd: isize, now: Option<Now>) {
        // (nothing has played yet: Windows hears nothing of us)
        if self.last == now || self.last.is_none() && !now.as_ref().is_some_and(|n| n.playing) {
            return;
        }
        self.last = now.clone();
        let tx = self.to.get_or_insert_with(|| {
            let (tx, rx) = channel();
            let _ = std::thread::Builder::new().name("media popup".into()).spawn(move || {
                if let Err(e) = run(hwnd, rx) {
                    crate::util::log(&format!("media popup: not available ({e})"));
                }
            });
            tx
        });
        let _ = tx.send(now);
    }
}

fn run(hwnd: isize, rx: Receiver<Option<Now>>) -> Result<()> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    let t0 = std::time::Instant::now();
    let interop = factory::<SystemMediaTransportControls, ISystemMediaTransportControlsInterop>()?;
    let s: SystemMediaTransportControls = unsafe { interop.GetForWindow(HWND(hwnd as _))? };
    s.SetIsEnabled(false)?;
    s.ButtonPressed(&TypedEventHandler::new(move |_: Ref<SystemMediaTransportControls>, a: Ref<SystemMediaTransportControlsButtonPressedEventArgs>| {
        let what = match a.ok()?.Button()? {
            B::Play => 1,
            B::Pause | B::Stop => 2,
            B::Next => 3,
            B::Previous => 4,
            _ => return Ok(()),
        };
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(Some(HWND(hwnd as _)), crate::player::WM_APP_VIDEO, WPARAM(MSG_MEDIA), LPARAM(what));
        }
        Ok(())
    }))?;
    crate::util::log(&format!("media popup: ready in {:.1} ms", t0.elapsed().as_secs_f64() * 1000.0));
    let mut shown: Option<PathBuf> = None;
    while let Ok(mut now) = rx.recv() {
        // (stepping through files: only the last one counts)
        while let Ok(n) = rx.try_recv() {
            now = n;
        }
        if let Err(e) = tell(&s, now.as_ref(), &mut shown) {
            crate::util::log(&format!("media popup: {e}"));
        }
    }
    let _ = s.SetIsEnabled(false);
    Ok(())
}

fn tell(s: &SystemMediaTransportControls, now: Option<&Now>, shown: &mut Option<PathBuf>) -> Result<()> {
    let Some(n) = now else {
        *shown = None;
        s.SetPlaybackStatus(MediaPlaybackStatus::Closed)?;
        s.DisplayUpdater()?.ClearAll()?;
        s.DisplayUpdater()?.Update()?;
        s.SetIsEnabled(false)?;
        crate::util::log("media popup: off");
        return Ok(());
    };
    if shown.as_ref() != Some(&n.file) {
        *shown = Some(n.file.clone());
        let name = HSTRING::from(n.file.file_stem().map(|x| x.to_string_lossy().into_owned()).unwrap_or_default());
        let d = s.DisplayUpdater()?;
        d.ClearAll()?;
        if n.song {
            // Windows reads the title, the artist and the cover itself; a song without a title has its file's name
            let own = windows::Storage::StorageFile::GetFileFromPathAsync(&HSTRING::from(n.file.as_os_str())).and_then(|o| o.join()).and_then(|f| d.CopyFromFileAsync(MediaPlaybackType::Music, &f)).and_then(|o| o.join());
            d.SetType(MediaPlaybackType::Music)?;
            if own.is_err() || d.MusicProperties()?.Title()?.is_empty() {
                d.MusicProperties()?.SetTitle(&name)?;
            }
        } else {
            d.SetType(MediaPlaybackType::Video)?;
            d.VideoProperties()?.SetTitle(&name)?;
        }
        d.Update()?;
    }
    s.SetIsPlayEnabled(true)?;
    s.SetIsPauseEnabled(true)?;
    s.SetIsStopEnabled(true)?;
    s.SetIsNextEnabled(n.several)?;
    s.SetIsPreviousEnabled(n.several)?;
    s.SetPlaybackStatus(if n.playing { MediaPlaybackStatus::Playing } else { MediaPlaybackStatus::Paused })?;
    s.SetIsEnabled(true)?;
    crate::util::log(&format!("media popup: {} {}", if n.playing { "playing" } else { "paused" }, n.file.file_name().unwrap_or_default().to_string_lossy()));
    Ok(())
}
