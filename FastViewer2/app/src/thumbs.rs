// Small pictures for the grid and the thumbnail strip (phase 4a), from Windows' own thumbnail cache: the same pictures
// File Explorer shows, already made for most files, so a screenful arrives in a few milliseconds each.
//
// Two below-normal threads of their own (never the decode pool: a thumbnail Windows still has to make can take half
// a second, and switching files must not wait behind it). The most urgent job first (lowest `prio`: the viewer
// passes the distance from the middle of what is on screen). A thumbnail is scaled to the size asked for before it
// goes to the graphics card, so a screenful stays a few MB. The same threads read video and song lengths for the
// grid's badges and its sort by length (Windows' property system), when no thumbnail is waiting.
use crate::gfx::Msg;
use crate::util::{self, SendPtr};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex, mpsc::Sender};
use windows::Win32::{
    Foundation::*,
    Graphics::{Gdi::DeleteObject, Imaging::*},
    System::Com::*,
    UI::{Shell::*, WindowsAndMessaging::PostMessageW},
};
use windows::core::*;

/// A thumbnail or some lengths are ready for this window (`take`, `take_lengths`).
pub const WM_APP_THUMB: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 21;

#[derive(Clone, Debug)]
pub struct Done {
    pub id: u32,
    pub ok: bool,
    pub w: u32,
    pub h: u32,
    pub ms: f32,
}

struct Job {
    id: u32,
    path: PathBuf,
    px: u32,
    prio: i32,
    hwnd: isize,
    gfx: Sender<Msg>,
}

#[derive(Default)]
struct Queue {
    jobs: Vec<Job>,
    /// Thumbnails somebody still wants (a job whose id left this set is dropped when it finishes).
    live: HashSet<u32>,
    /// Thumbnails already handed to the graphics card (letting go of one frees it there).
    sent: HashSet<u32>,
    /// Files whose length is wanted: (file, window), newest request last (taken first).
    lengths: Vec<(PathBuf, isize)>,
    busy: usize,
    started: bool,
    done: HashMap<isize, Vec<Done>>,
    len_done: HashMap<isize, Vec<(PathBuf, f64)>>,
    /// Lengths read so far, by file and size (seconds; 0 = none).
    len_cache: HashMap<PathBuf, (u64, f64)>,
    /// Thumbnails made since the start and the time they took together (tests).
    made: u64,
    made_ms: f64,
}

static Q: Mutex<Option<Queue>> = Mutex::new(None);
static WAKE: Condvar = Condvar::new();

fn with<R>(f: impl FnOnce(&mut Queue) -> R) -> R {
    let mut g = Q.lock().unwrap();
    f(g.get_or_insert_with(Queue::default))
}

fn start(q: &mut Queue) {
    if q.started {
        return;
    }
    q.started = true;
    for i in 0..2 {
        let _ = std::thread::Builder::new().name(format!("thumbs{i}")).spawn(worker);
    }
}

/// Asks for the thumbnail of `path`, `px` pixels on its longest side at most. Returns its picture id; the window
/// hears through WM_APP_THUMB + `take` when it is on the graphics card (or could not be made).
pub fn request(path: &Path, px: u32, prio: i32, hwnd: isize, gfx: &Sender<Msg>) -> u32 {
    let id = crate::gfx::new_image_id();
    with(|q| {
        start(q);
        q.live.insert(id);
        q.jobs.push(Job { id, path: path.to_path_buf(), px: px.clamp(16, 1024), prio, hwnd, gfx: gfx.clone() });
    });
    WAKE.notify_one();
    id
}

/// New urgencies for waiting jobs (the view scrolled): `f` gives a thumbnail's new urgency, if it has one.
pub fn reprioritize(f: impl Fn(u32) -> Option<i32>) {
    with(|q| {
        for j in q.jobs.iter_mut() {
            if let Some(p) = f(j.id) {
                j.prio = p;
            }
        }
    });
}

/// Lets go of a thumbnail: not made if it still waits, freed on the graphics card if it was made.
pub fn release(id: u32, gfx: &Sender<Msg>) {
    let drop_it = with(|q| {
        q.live.remove(&id);
        q.jobs.retain(|j| j.id != id);
        q.sent.remove(&id)
    });
    if drop_it {
        let _ = gfx.send(Msg::DropImage(id));
    }
}

/// The window's finished thumbnails since the last call.
pub fn take(hwnd: isize) -> Vec<Done> {
    with(|q| q.done.remove(&hwnd).unwrap_or_default())
}

/// Thumbnails waiting or being made (tests wait for zero).
pub fn pending() -> usize {
    with(|q| q.jobs.len() + q.busy)
}

/// Thumbnails held on the graphics card, made since the start, and their mean time in ms (tests).
pub fn stats() -> (usize, u64, f64) {
    with(|q| (q.sent.len(), q.made, if q.made > 0 { q.made_ms / q.made as f64 } else { 0.0 }))
}

/// The length already read for a file (seconds; Some(0) = it has none), if it was read.
pub fn length(path: &Path, size: u64) -> Option<f64> {
    with(|q| q.len_cache.get(path).filter(|(s, _)| *s == size).map(|(_, l)| *l))
}

/// The length last read for a file, whatever its size was then (a recording still being written).
pub fn length_then(path: &Path) -> Option<f64> {
    with(|q| q.len_cache.get(path).map(|(_, l)| *l))
}

/// Asks for the lengths of these files (the most wanted last). The window hears through WM_APP_THUMB +
/// `take_lengths`. Files asked for again move to the front; `only` = forget every other waiting file of the window.
pub fn request_lengths(paths: &[PathBuf], hwnd: isize, only: bool) {
    if paths.is_empty() && !only {
        return;
    }
    with(|q| {
        start(q);
        if only {
            q.lengths.retain(|(_, h)| *h != hwnd);
        } else {
            let set: HashSet<&PathBuf> = paths.iter().collect();
            q.lengths.retain(|(p, h)| *h != hwnd || !set.contains(p));
        }
        q.lengths.extend(paths.iter().map(|p| (p.clone(), hwnd)));
    });
    WAKE.notify_all();
}

pub fn take_lengths(hwnd: isize) -> Vec<(PathBuf, f64)> {
    with(|q| q.len_done.remove(&hwnd).unwrap_or_default())
}

/// Lengths still waiting for this window.
pub fn lengths_waiting(hwnd: isize) -> usize {
    with(|q| q.lengths.iter().filter(|(_, h)| *h == hwnd).count())
}

/// A window closed: nothing of it stays queued.
pub fn forget_window(hwnd: isize) {
    with(|q| {
        q.lengths.retain(|(_, h)| *h != hwnd);
        q.done.remove(&hwnd);
        q.len_done.remove(&hwnd);
    });
}

enum Work {
    Thumb(Job),
    Length(PathBuf, isize),
}

fn worker() {
    unsafe {
        // shell thumbnail handlers want a single-threaded apartment
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let _ = windows::Win32::System::Threading::SetThreadPriority(windows::Win32::System::Threading::GetCurrentThread(), windows::Win32::System::Threading::THREAD_PRIORITY_BELOW_NORMAL);
    }
    let wic: IWICImagingFactory = match unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) } {
        Ok(w) => w,
        Err(e) => {
            util::log(&format!("thumbs: WIC failed {e:?}"));
            return;
        }
    };
    loop {
        let work = {
            let mut g = Q.lock().unwrap();
            loop {
                let q = g.get_or_insert_with(Queue::default);
                if let Some(i) = (0..q.jobs.len()).min_by_key(|&i| q.jobs[i].prio) {
                    q.busy += 1;
                    break Work::Thumb(q.jobs.swap_remove(i));
                }
                if let Some((p, h)) = q.lengths.pop() {
                    break Work::Length(p, h);
                }
                g = WAKE.wait(g).unwrap();
            }
        };
        match work {
            Work::Thumb(job) => {
                let t0 = std::time::Instant::now();
                let r = unsafe { fetch(&wic, &job.path, job.px, true) };
                let ms = t0.elapsed().as_secs_f32() * 1000.0;
                let mut g = Q.lock().unwrap();
                let q = g.get_or_insert_with(Queue::default);
                q.busy -= 1;
                if !q.live.contains(&job.id) {
                    continue; // nobody wants it any more
                }
                let d = match r {
                    Ok((bmp, w, h)) => {
                        // under the lock: `release` then knows it is on the graphics card
                        let _ = job.gfx.send(Msg::Image { id: job.id, bmp: SendPtr(bmp), blur: false });
                        q.sent.insert(job.id);
                        q.made += 1;
                        q.made_ms += ms as f64;
                        Done { id: job.id, ok: true, w, h, ms }
                    }
                    Err(_) => Done { id: job.id, ok: false, w: 0, h: 0, ms },
                };
                q.done.entry(job.hwnd).or_default().push(d);
                drop(g);
                unsafe {
                    let _ = PostMessageW(Some(HWND(job.hwnd as _)), WM_APP_THUMB, WPARAM(0), LPARAM(0));
                }
            }
            Work::Length(path, hwnd) => {
                let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
                let known = with(|q| q.len_cache.get(&path).filter(|(s, _)| *s == size).map(|(_, l)| *l));
                let secs = known.unwrap_or_else(|| unsafe { read_length(&path) });
                let (first, left) = with(|q| {
                    q.len_cache.insert(path.clone(), (size, secs));
                    let v = q.len_done.entry(hwnd).or_default();
                    v.push((path, secs));
                    (v.len() == 1, q.lengths.iter().filter(|(_, h)| *h == hwnd).count())
                });
                // one message per batch: the first result, and the last
                if first || left == 0 {
                    unsafe {
                        let _ = PostMessageW(Some(HWND(hwnd as _)), WM_APP_THUMB, WPARAM(1), LPARAM(0));
                    }
                }
            }
        }
    }
}

#[cfg(test)]
pub fn t_fetch(path: &Path) -> bool {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).unwrap();
        fetch(&wic, path, 160, true).is_ok()
    }
}

/// Windows' thumbnail of a file (no file-type icon when it has none), scaled to fit `px`.
unsafe fn fetch(wic: &IWICImagingFactory, path: &Path, px: u32, square: bool) -> Result<(IWICBitmapSource, u32, u32)> {
    unsafe {
        let item: IShellItemImageFactory = SHCreateItemFromParsingName(&HSTRING::from(path.as_os_str()), None)?;
        // a bigger cached size is fine (no second copy made by the shell): it is scaled here
        let hbm = item.GetImage(SIZE { cx: px as i32, cy: px as i32 }, SIIGBF_THUMBNAILONLY | SIIGBF_BIGGERSIZEOK | if square { SIIGBF_CROPTOSQUARE } else { SIIGBF(0) })?;
        let made = wic.CreateBitmapFromHBITMAP(hbm, windows::Win32::Graphics::Gdi::HPALETTE::default(), WICBitmapUsePremultipliedAlpha);
        let mut b: IWICBitmapSource = match made {
            Ok(b) => b.cast()?,
            Err(e) => {
                let _ = DeleteObject(hbm.into());
                return Err(e);
            }
        };
        let (mut w, mut h) = (0u32, 0u32);
        b.GetSize(&mut w, &mut h)?;
        if w == 0 || h == 0 {
            let _ = DeleteObject(hbm.into());
            return Err(Error::from(E_FAIL));
        }
        // a thumbnail without see-through information has alpha 0 everywhere: then every pixel is solid
        if w * h <= 1024 * 1024 {
            let mut px4 = vec![0u8; (w * h * 4) as usize];
            if b.CopyPixels(std::ptr::null(), w * 4, &mut px4).is_ok() && px4.chunks_exact(4).all(|p| p[3] == 0) {
                if let Ok(o) = wic.CreateBitmapFromHBITMAP(hbm, windows::Win32::Graphics::Gdi::HPALETTE::default(), WICBitmapIgnoreAlpha) {
                    b = o.cast()?;
                }
            }
        }
        let _ = DeleteObject(hbm.into());
        let k = (px as f64 / w as f64).min(px as f64 / h as f64);
        if k < 0.999 {
            let (sw, sh) = (((w as f64 * k).round() as u32).max(1), ((h as f64 * k).round() as u32).max(1));
            let sc = wic.CreateBitmapScaler()?;
            sc.Initialize(&b, sw, sh, WICBitmapInterpolationModeFant)?;
            b = sc.cast()?;
        }
        let conv = wic.CreateFormatConverter()?;
        conv.Initialize(&b, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
        let bmp = wic.CreateBitmapFromSource(&conv, WICBitmapCacheOnLoad)?;
        let (mut bw, mut bh) = (0, 0);
        bmp.GetSize(&mut bw, &mut bh)?;
        Ok((bmp.cast()?, bw, bh))
    }
}

/// A video's or song's length in seconds from Windows' property system (0 = none).
unsafe fn read_length(path: &Path) -> f64 {
    unsafe {
        let item: Result<IShellItem2> = SHCreateItemFromParsingName(&HSTRING::from(path.as_os_str()), None);
        let Ok(item) = item else { return 0.0 };
        match item.GetUInt64(&windows::Win32::Storage::EnhancedStorage::PKEY_Media_Duration) {
            Ok(v) => v as f64 / 1e7,
            Err(_) => 0.0,
        }
    }
}

// ======================== Tests from the second code review (27 Dec 2026) ========================
// RUN ALONE (threads may never end): ./build.sh FastViewer2/app s9_q3
#[cfg(test)]
mod s9_thumbs {
    /// Fresh files, so no stored thumbnail answers. Passes = Windows gives up by itself and Q3 is refuted.
    #[test]
    fn s9_q3_thumbnails_of_undecodable_videos_answer() {
        let d = std::env::temp_dir().join("fv-review2").join(format!("s9-q3-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let mut none = Vec::new();
        for fmt in ["yuv444p", "yuv422p"] {
            for ext in ["mkv", "ts", "avi"] {
                let p = d.join(format!("h264-{fmt}.{ext}"));
                let r = std::process::Command::new("ffmpeg").args(["-y", "-v", "error", "-f", "lavfi", "-i", "testsrc2=s=640x360:r=30:d=3", "-c:v", "libx264", "-pix_fmt", fmt]).arg(&p).status().expect("needs ffmpeg");
                assert!(r.success());
                let (tx, rx) = std::sync::mpsc::channel();
                let (t, p2) = (std::time::Instant::now(), p.clone());
                std::thread::spawn(move || {
                    let _ = tx.send(super::t_fetch(&p2));
                });
                let a = rx.recv_timeout(std::time::Duration::from_secs(20)).ok();
                println!("{fmt}.{ext}: {a:?} after {} ms", t.elapsed().as_millis());
                if a.is_none() {
                    none.push(format!("{fmt}.{ext}"));
                }
            }
        }
        assert!(none.is_empty(), "no answer in 20 s: {none:?}");
    }
}
