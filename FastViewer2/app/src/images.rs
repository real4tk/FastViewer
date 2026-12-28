// Picture decoding for every window of the process: a small pool of decode threads takes the most urgent job first
// (the file on screen, then its neighbours), decodes at screen size (a 12 MP photo becomes a few MB, not 48),
// turns it upright (EXIF orientation), hands the bitmap to the render thread and tells the window.
// Videos and songs get Windows' own thumbnail (a frame / the cover) until the player arrives in phase 2.
use crate::files::Media;
use crate::gfx::Msg;
use crate::util::{self, SendPtr};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Condvar, Mutex, mpsc::Sender};
use windows::Win32::{
    Foundation::*,
    Graphics::{Gdi::DeleteObject, Imaging::*},
    System::Com::{StructuredStorage::PROPVARIANT, *},
    UI::{Shell::*, WindowsAndMessaging::PostMessageW},
};
use windows::core::*;

pub const WM_APP_DECODED: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 5;

pub struct Job {
    pub path: PathBuf,
    pub media: Media,
    pub id: u32,
    /// Largest size wanted (pixels, before turning); (0, 0) = full size.
    pub max: (u32, u32),
    /// Lower = sooner (0 = the file on screen).
    pub prio: i32,
    pub hwnd: isize,
    pub gfx: Sender<Msg>,
    /// Also make the frosted-glass copy (the file on screen).
    pub blur: bool,
    /// Every frame of an animated GIF, composed (delivered straight to the window, not shared).
    pub anim: bool,
}

#[derive(Clone, Debug)]
pub struct Decoded {
    pub id: u32,
    pub path: PathBuf,
    pub ok: bool,
    /// Size of the bitmap made (upright).
    pub w: u32,
    pub h: u32,
    /// The picture's real size (upright), for zoom percentages; posters: the bitmap's size.
    pub full_w: u32,
    pub full_h: u32,
    pub ms: f32,
    pub error: String,
    /// True when `max` was (0, 0) or the picture fit anyway: zooming in needs nothing more.
    pub complete: bool,
    /// Frames in the file (> 1: an animated GIF).
    pub frame_count: u32,
    /// An animation job's frames: (picture id, how long it shows in ms).
    pub frames: Vec<(u32, u32)>,
    /// Videos: length in seconds and pictures a second (0 = not a video / unknown).
    pub secs: f64,
    pub fps: f64,
}

struct Pool {
    jobs: Vec<Job>,
    busy: usize,
    /// Videos and thumbnails being opened now: (number, since). A decoder that never answers would keep its thread for
    /// good, and after a few of those no picture came any more (code review, 21 Dec 2026).
    open: Vec<(u64, std::time::Instant)>,
    /// Those that got another thread in their place: they end when their decoder does answer.
    replaced: Vec<u64>,
    count: u64,
}

static POOL: Mutex<Pool> = Mutex::new(Pool { jobs: Vec::new(), busy: 0, open: Vec::new(), replaced: Vec::new(), count: 0 });
/// Woken when a video starts opening.
static OPENING: Condvar = Condvar::new();
/// Seconds without an answer before another thread takes a stuck one's place (slow disks do take a few).
const STUCK_SECS: u64 = 6;
/// Threads put in place of stuck ones, at most (each stuck decoder keeps its memory).
const STUCK_MAX: usize = 24;

/// Looks after the decode threads: a stuck one gets a replacement. Sleeps while nothing is being opened.
fn watch_pool() {
    let mut p = POOL.lock().unwrap();
    loop {
        if p.open.is_empty() {
            p = OPENING.wait(p).unwrap();
            continue;
        }
        p = OPENING.wait_timeout(p, std::time::Duration::from_secs(1)).unwrap().0;
        let stuck: Vec<u64> = p.open.iter().filter(|(n, t)| t.elapsed().as_secs() >= STUCK_SECS && !p.replaced.contains(n)).map(|(n, _)| *n).collect();
        for n in stuck {
            if p.replaced.len() < STUCK_MAX && std::thread::Builder::new().name("decode+".into()).spawn(worker).is_ok() {
                p.replaced.push(n);
                util::log("images: a decoder gives no answer: another thread takes its place");
            }
        }
    }
}
static WAKE: Condvar = Condvar::new();
static RESULTS: Mutex<Option<HashMap<isize, Vec<Decoded>>>> = Mutex::new(None);
static STARTED: std::sync::Once = std::sync::Once::new();
/// Decode threads: half the cores, 2 to 4 (more pictures ready while someone holds the arrow key).
fn threads() -> usize {
    if let Some(n) = crate::util::arg("--decode-threads").and_then(|v| v.parse::<usize>().ok()) {
        return n.clamp(1, 8);
    }
    std::thread::available_parallelism().map(|n| n.get() / 2).unwrap_or(2).clamp(2, 4)
}

/// Queues a job (replacing a queued job for the same picture id).
pub fn request(j: Job) {
    STARTED.call_once(|| {
        for i in 0..threads() {
            let _ = std::thread::Builder::new().name(format!("decode{i}")).spawn(worker);
        }
        if !util::flag("--stuck-old") {
            let _ = std::thread::Builder::new().name("decodewatch".into()).spawn(watch_pool);
        }
    });
    let mut p = POOL.lock().unwrap();
    p.jobs.retain(|o| o.id != j.id);
    p.jobs.push(j);
    WAKE.notify_one();
}

/// Changes the urgency of queued jobs (the file on screen changed): `f` gives a picture's new urgency, if any.
pub fn reprioritize(f: impl Fn(u32) -> Option<i32>) {
    let mut p = POOL.lock().unwrap();
    for j in p.jobs.iter_mut() {
        if let Some(pr) = f(j.id) {
            j.prio = pr;
        }
    }
}

/// Jobs still queued or running (tests wait for zero; a stuck one that got a replacement doesn't count).
pub fn pending() -> usize {
    let p = POOL.lock().unwrap();
    p.jobs.len() + p.busy.saturating_sub(p.replaced.len())
}

/// The window's finished jobs since the last call.
pub fn take_results(hwnd: isize) -> Vec<Decoded> {
    RESULTS.lock().unwrap().as_mut().and_then(|m| m.remove(&hwnd)).unwrap_or_default()
}

fn worker() {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    let wic: IWICImagingFactory = match unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) } {
        Ok(w) => w,
        Err(e) => {
            util::log(&format!("decode: WIC failed {e:?}"));
            return;
        }
    };
    loop {
        let (job, number) = {
            let mut p = POOL.lock().unwrap();
            loop {
                if let Some(i) = (0..p.jobs.len()).min_by_key(|&i| p.jobs[i].prio) {
                    p.busy += 1;
                    let j = p.jobs.swap_remove(i);
                    p.count += 1;
                    let n = p.count;
                    if j.media != Media::Photo {
                        p.open.push((n, std::time::Instant::now()));
                        if p.open.len() == 1 {
                            OPENING.notify_one();
                        }
                    }
                    break (j, n);
                }
                p = WAKE.wait(p).unwrap();
            }
        };
        let t0 = std::time::Instant::now();
        if job.anim {
            let t0 = std::time::Instant::now();
            let d = match unsafe { decode_gif(&wic, &job) } {
                Ok((frames, w, h)) => {
                    let mut ids = Vec::new();
                    for (bmp, delay) in frames {
                        let id = crate::gfx::new_image_id();
                        let _ = job.gfx.send(Msg::Image { id, bmp: SendPtr(bmp), blur: false });
                        ids.push((id, delay));
                    }
                    Decoded { id: job.id, path: job.path.clone(), ok: true, w, h, full_w: w, full_h: h, ms: t0.elapsed().as_secs_f32() * 1000.0, error: String::new(), complete: true, frame_count: ids.len() as u32, frames: ids, secs: 0.0, fps: 0.0 }
                }
                Err(e) => Decoded { id: job.id, path: job.path.clone(), ok: false, w: 0, h: 0, full_w: 0, full_h: 0, ms: 0.0, error: e.message().to_string(), complete: true, frame_count: 0, frames: Vec::new(), secs: 0.0, fps: 0.0 },
            };
            POOL.lock().unwrap().busy -= 1;
            deliver(job.hwnd, d);
            if unsafe { !windows::Win32::UI::WindowsAndMessaging::IsWindow(Some(HWND(job.hwnd as _))).as_bool() } {
                forget_window(job.hwnd, &job.gfx);
            }
            continue;
        }
        let mut vinfo = (0.0, 0.0);
        let r = unsafe {
            match job.media {
                Media::Photo => decode_photo(&wic, &job),
                Media::Video => match {
                    // memory: a poster is never bigger than the screen (the player draws the real pictures at once;
                    // a 4K poster at full size was 33 MB for ~50 ms). (Neighbours' posters one at a time saved ~10 MB
                    // but made fast switching slower: not done.)
                    let screen = screen_px();
                    let max = if job.max.0 == 0 { screen } else { (job.max.0.min(screen.0.max(1)), job.max.1.min(screen.1.max(1))) };
                    crate::mf::first_frame(&job.path, max)
                } {
                    // the first picture through the player's own decoder (exactly what playing shows)
                    Ok((bmp, uw, uh, secs, fps)) => {
                        vinfo = (secs, fps);
                        let (mut bw, mut bh) = (0, 0);
                        let _ = bmp.GetSize(&mut bw, &mut bh);
                        bmp.cast().map(|b| (b, bw, bh, uw, uh, true))
                    }
                    Err(e) if e.code() == windows::Win32::Media::MediaFoundation::MF_E_INVALIDSTREAMNUMBER && !crate::mp4::tracks(&job.path).iter().all(|t| !t.is_sound()) => {
                        // no picture, only sound: a song (its cover if Windows has one, else the music note)
                        util::log(&format!("video poster: no picture, only sound ({}): shown as a song", job.path.display()));
                        crate::files::mark_sound_only(&job.path);
                        poster_as(&wic, &job, Media::Music)
                    }
                    Err(e) => {
                        util::log(&format!("video poster: {} ({}), Windows' thumbnail instead", e.message(), job.path.display()));
                        // (an MPEG-2 video's card needs its reason even when the thumbnail fails too)
                        let mpeg2 = e.message().contains(crate::mf::NEEDS_MPEG2);
                        if e.message().contains(crate::mf::NOT_DECODABLE) {
                            // (Windows' own thumbnail would wait on the same decoder for ever)
                            Err(e)
                        } else {
                            poster(&wic, &job).map_err(|t| if mpeg2 { e.clone() } else { t })
                        }
                    }
                },
                _ => poster(&wic, &job),
            }
        };
        let ms = t0.elapsed().as_secs_f32() * 1000.0;
        let d = match r {
            Ok((bmp, w, h, fw, fh, complete)) => {
                // the render thread gets the bitmap before the window hears of it (same channel order as frames)
                let _ = job.gfx.send(Msg::Image { id: job.id, bmp: SendPtr(bmp), blur: job.blur });
                Decoded { id: job.id, path: job.path.clone(), ok: true, w, h, full_w: fw, full_h: fh, ms, error: String::new(), complete, frame_count: gif_frame_count(&wic, &job.path), frames: Vec::new(), secs: vinfo.0, fps: vinfo.1 }
            }
            Err(e) => Decoded { id: job.id, path: job.path.clone(), ok: false, w: 0, h: 0, full_w: 0, full_h: 0, ms, error: e.message().to_string(), complete: true, frame_count: 0, frames: Vec::new(), secs: 0.0, fps: 0.0 },
        };
        let over = {
            let mut p = POOL.lock().unwrap();
            p.busy -= 1;
            p.open.retain(|o| o.0 != number);
            let was = p.replaced.len();
            p.replaced.retain(|n| *n != number);
            p.replaced.len() != was
        };
        finished(d, &job.gfx);
        if over {
            return; // (another thread took this one's place meanwhile)
        }
    }
}

/// EXIF orientation 1..8 -> WIC flip/rotate and whether width and height swap.
fn orientation(o: u16) -> (WICBitmapTransformOptions, bool) {
    match o {
        2 => (WICBitmapTransformFlipHorizontal, false),
        3 => (WICBitmapTransformRotate180, false),
        4 => (WICBitmapTransformFlipVertical, false),
        5 => (WICBitmapTransformOptions(WICBitmapTransformRotate90.0 | WICBitmapTransformFlipHorizontal.0), true),
        6 => (WICBitmapTransformRotate90, true),
        7 => (WICBitmapTransformOptions(WICBitmapTransformRotate270.0 | WICBitmapTransformFlipHorizontal.0), true),
        8 => (WICBitmapTransformRotate270, true),
        _ => (WICBitmapTransformRotate0, false),
    }
}

pub(crate) unsafe fn read_orientation(f: &IWICBitmapFrameDecode) -> u16 {
    unsafe {
        let Ok(q) = f.GetMetadataQueryReader() else { return 1 };
        let mut v = PROPVARIANT::default();
        if q.GetMetadataByName(w!("System.Photo.Orientation"), &mut v).is_ok() {
            if let Ok(x) = u16::try_from(&v) {
                return x;
            }
            if let Ok(x) = u32::try_from(&v) {
                return x as u16;
            }
        }
        1
    }
}

type Out = (IWICBitmapSource, u32, u32, u32, u32, bool);

unsafe fn decode_photo(wic: &IWICImagingFactory, j: &Job) -> Result<Out> {
    unsafe {
        let dec = wic.CreateDecoderFromFilename(&HSTRING::from(j.path.as_os_str()), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)?;
        let f = dec.GetFrame(0)?;
        let (mut w, mut h) = (0, 0);
        f.GetSize(&mut w, &mut h)?;
        let (tf, swap) = orientation(read_orientation(&f));
        let (uw, uh) = if swap { (h, w) } else { (w, h) };
        // fit into the wanted box (upright), never larger than the picture
        let (mw, mh) = j.max;
        let k = if mw == 0 || mh == 0 { 1.0 } else { (mw as f64 / uw as f64).min(mh as f64 / uh as f64).min(1.0) };
        let complete = k >= 1.0;
        let mut src: IWICBitmapSource = f.cast()?;
        if !complete {
            let (sw, sh) = (((w as f64 * k).round() as u32).max(1), ((h as f64 * k).round() as u32).max(1));
            // JPEG (and some other decoders) can decode straight at 1/2, 1/4 or 1/8 size: far less work than
            // decoding all 12 MP and scaling. Take the smallest native size still at least as big as wanted.
            if let Some(b) = native_scaled(wic, &f, w, h, sw, sh) {
                src = b;
            }
            let sc = wic.CreateBitmapScaler()?;
            sc.Initialize(&src, sw, sh, WICBitmapInterpolationModeHighQualityCubic)?;
            src = sc.cast()?;
        }
        if tf != WICBitmapTransformRotate0 {
            // Turning reads its source column by column: straight from the scaler that re-decodes the JPEG for
            // every strip (minutes for a 12 MP photo). Scale into memory first, then turn.
            src = wic.CreateBitmapFromSource(&src, WICBitmapCacheOnLoad)?.cast()?;
            let fr = wic.CreateBitmapFlipRotator()?;
            fr.Initialize(&src, tf)?;
            src = fr.cast()?;
        }
        let conv = wic.CreateFormatConverter()?;
        conv.Initialize(&src, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
        let bmp = wic.CreateBitmapFromSource(&conv, WICBitmapCacheOnLoad)?;
        let (mut bw, mut bh) = (0, 0);
        bmp.GetSize(&mut bw, &mut bh)?;
        Ok((bmp.cast()?, bw, bh, uw, uh, complete))
    }
}

/// Windows' own thumbnail (a video frame, an album cover, else the file's icon), at most 1024 px.
unsafe fn poster(wic: &IWICImagingFactory, j: &Job) -> Result<Out> {
    unsafe { poster_as(wic, j, j.media) }
}

unsafe fn poster_as(wic: &IWICImagingFactory, j: &Job, media: Media) -> Result<Out> {
    unsafe {
        let item: IShellItemImageFactory = SHCreateItemFromParsingName(&HSTRING::from(j.path.as_os_str()), None)?;
        let side = j.max.0.max(j.max.1).clamp(256, 1024) as i32;
        // songs: only a real cover (no file icon); none = a 2x2 stand-in with size 0 (the viewer draws a music note)
        // videos too (30 Nov 2026): a file icon stood on the stage like a picture, square, and the card that says
        // the file can't be opened never came
        let flags = SIIGBF_BIGGERSIZEOK | SIIGBF_THUMBNAILONLY;
        let hbm = match item.GetImage(SIZE { cx: side, cy: side }, flags) {
            Ok(h) => h,
            Err(_) if media == Media::Music => {
                let b = wic.CreateBitmap(2, 2, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad)?;
                return Ok((b.cast()?, 2, 2, 0, 0, true));
            }
            Err(e) => return Err(e),
        };
        let r = wic.CreateBitmapFromHBITMAP(hbm, windows::Win32::Graphics::Gdi::HPALETTE::default(), WICBitmapUsePremultipliedAlpha);
        let _ = DeleteObject(hbm.into());
        let b = r?;
        let conv = wic.CreateFormatConverter()?;
        conv.Initialize(&b, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
        let bmp = wic.CreateBitmapFromSource(&conv, WICBitmapCacheOnLoad)?;
        let (mut bw, mut bh) = (0, 0);
        bmp.GetSize(&mut bw, &mut bh)?;
        Ok((bmp.cast()?, bw, bh, bw, bh, true))
    }
}

// ---------------------------------------------------------------- shared pictures
// Windows that show the same file at the same size share one decoded picture (one GPU bitmap): several windows on
// one folder overlap their preloaded files. `acquire` returns the picture's id (decoding it if nobody has it yet);
// every window holding it gets the result; `release` lets go, and the last one out frees the bitmap.

struct Shared {
    path: PathBuf,
    max: (u32, u32),
    refs: usize,
    done: Option<Decoded>,
    waiters: Vec<isize>,
    blur: bool,
}

static SHARED: Mutex<Option<HashMap<u32, Shared>>> = Mutex::new(None);

fn deliver(hwnd: isize, d: Decoded) {
    RESULTS.lock().unwrap().get_or_insert_with(HashMap::new).entry(hwnd).or_default().push(d);
    unsafe {
        let _ = PostMessageW(Some(HWND(hwnd as _)), WM_APP_DECODED, WPARAM(0), LPARAM(0));
    }
}

/// The window is gone: what was still on its way to it goes, a GIF's pictures with it (they stayed on the graphics card
/// until FastViewer closed, a few hundred MB at worst: second code review, I1).
pub fn forget_window(hwnd: isize, gfx: &Sender<Msg>) {
    let left = RESULTS.lock().unwrap().as_mut().and_then(|m| m.remove(&hwnd)).unwrap_or_default();
    for (id, _) in left.iter().flat_map(|d| d.frames.iter()) {
        let _ = gfx.send(Msg::DropImage(*id));
    }
}

/// The picture of `path` at most `max` big (0, 0 = full size): its id. The window hears of it through
/// `take_results` (at once if another window already has it decoded).
pub fn acquire(path: &std::path::Path, media: Media, max: (u32, u32), prio: i32, hwnd: isize, gfx: &Sender<Msg>, blur: bool) -> u32 {
    let mut g = SHARED.lock().unwrap();
    let m = g.get_or_insert_with(HashMap::new);
    if let Some((&id, s)) = m.iter_mut().find(|(_, s)| s.path == path && s.max == max) {
        s.refs += 1;
        if blur && !s.blur {
            s.blur = true;
            let _ = gfx.send(Msg::Blur(id));
        }
        match &s.done {
            Some(d) => {
                let d = d.clone();
                drop(g);
                deliver(hwnd, d);
            }
            None => {
                s.waiters.push(hwnd);
                drop(g);
                // the newcomer may be in a hurry (the file on its screen)
                let mut p = POOL.lock().unwrap();
                if let Some(j) = p.jobs.iter_mut().find(|j| j.id == id) {
                    j.prio = j.prio.min(prio);
                }
            }
        }
        return id;
    }
    let id = crate::gfx::new_image_id();
    m.insert(id, Shared { path: path.to_path_buf(), max, refs: 1, done: None, waiters: vec![hwnd], blur });
    drop(g);
    request(Job { path: path.to_path_buf(), media, id, max, prio, hwnd, gfx: gfx.clone(), blur, anim: false });
    id
}

/// A window lets go of a picture; the last one frees it (and a queued decode nobody wants any more).
pub fn release(id: u32, hwnd: isize, gfx: &Sender<Msg>) {
    let mut g = SHARED.lock().unwrap();
    let Some(m) = g.as_mut() else { return };
    let Some(s) = m.get_mut(&id) else { return };
    s.refs = s.refs.saturating_sub(1);
    s.waiters.retain(|&w| w != hwnd);
    if s.refs > 0 {
        return;
    }
    let decoded = s.done.is_some();
    m.remove(&id);
    drop(g);
    POOL.lock().unwrap().jobs.retain(|j| j.id != id);
    if decoded {
        let _ = gfx.send(Msg::DropImage(id));
    }
    // still decoding: the worker drops it when it finds nobody waiting
}

/// The graphics card was lost: no picture made so far exists on the new one. Every window asks again
/// (`Viewer::device_reset`); jobs still running deliver to nobody and are dropped.
pub fn forget_all() {
    *SHARED.lock().unwrap() = None;
    POOL.lock().unwrap().jobs.clear();
}

/// Pictures held now (tests).
#[allow(dead_code)]
pub fn shared_count() -> usize {
    SHARED.lock().unwrap().as_ref().map(|m| m.len()).unwrap_or(0)
}

/// A worker finished a picture: every window waiting for it hears of it; nobody waiting = it goes.
fn finished(d: Decoded, gfx: &Sender<Msg>) {
    let mut g = SHARED.lock().unwrap();
    let Some(s) = g.as_mut().and_then(|m| m.get_mut(&d.id)) else {
        drop(g);
        if d.ok {
            let _ = gfx.send(Msg::DropImage(d.id));
        }
        return;
    };
    s.done = Some(d.clone());
    let waiters = std::mem::take(&mut s.waiters);
    drop(g);
    for w in waiters {
        deliver(w, d.clone());
    }
}

/// Decodes at the decoder's own smaller size (JPEG: 1/2, 1/4, 1/8) when that is still >= (sw, sh). None = not
/// supported or no smaller size fits (the caller scales the full decode).
unsafe fn native_scaled(wic: &IWICImagingFactory, f: &IWICBitmapFrameDecode, w: u32, h: u32, sw: u32, sh: u32) -> Option<IWICBitmapSource> {
    unsafe {
        let t: IWICBitmapSourceTransform = f.cast().ok()?;
        for d in [8u32, 4, 2] {
            let (mut tw, mut th) = (w.div_ceil(d), h.div_ceil(d));
            if tw < sw || th < sh {
                continue;
            }
            if t.GetClosestSize(&mut tw, &mut th).is_err() || tw < sw || th < sh || tw >= w {
                continue;
            }
            let mut fmt = GUID_WICPixelFormat32bppBGRA;
            let _ = t.GetClosestPixelFormat(&mut fmt);
            let bpp = if fmt == GUID_WICPixelFormat24bppBGR { 3 } else if fmt == GUID_WICPixelFormat8bppGray { 1 } else { 4 };
            if bpp == 4 && fmt != GUID_WICPixelFormat32bppBGRA && fmt != GUID_WICPixelFormat32bppBGR && fmt != GUID_WICPixelFormat32bppPBGRA {
                return None;
            }
            let stride = (tw * bpp).div_ceil(4) * 4;
            let mut buf = vec![0u8; (stride * th) as usize];
            if t.CopyPixels(std::ptr::null(), tw, th, &mut fmt, WICBitmapTransformRotate0, stride, &mut buf).is_err() {
                return None;
            }
            let b = wic.CreateBitmapFromMemory(tw, th, &fmt, stride, &buf).ok()?;
            return b.cast().ok();
        }
        None
    }
}

/// The file changed (its turn was saved into it): pictures of it already decoded are not handed out again.
pub fn invalidate(path: &std::path::Path) {
    let mut g = SHARED.lock().unwrap();
    if let Some(m) = g.as_mut() {
        for s in m.values_mut() {
            if s.path == path {
                s.max = (u32::MAX, u32::MAX); // matches no later request; freed when its holders let go
            }
        }
    }
}

// ---------------------------------------------------------------- animated GIFs

/// Frames in a GIF (other files: 1; checked only for .gif, it reads the whole file's frame table).
fn gif_frame_count(wic: &IWICImagingFactory, p: &std::path::Path) -> u32 {
    let gif = p.extension().map(|e| e.eq_ignore_ascii_case("gif")).unwrap_or(false);
    if !gif {
        return 1;
    }
    unsafe {
        wic.CreateDecoderFromFilename(&HSTRING::from(p.as_os_str()), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)
            .and_then(|d| d.GetFrameCount())
            .unwrap_or(1)
    }
}

/// Asks for every frame of an animated GIF (only the window showing it holds them; it drops them when it leaves).
pub fn request_anim(path: &std::path::Path, max: (u32, u32), hwnd: isize, gfx: &Sender<Msg>) -> u32 {
    let id = crate::gfx::new_image_id();
    request(Job { path: path.to_path_buf(), media: Media::Photo, id, max, prio: 1, hwnd, gfx: gfx.clone(), blur: false, anim: true });
    id
}

unsafe fn meta_u16(q: &IWICMetadataQueryReader, name: &str) -> Option<u16> {
    unsafe {
        let mut v = PROPVARIANT::default();
        q.GetMetadataByName(&HSTRING::from(name), &mut v).ok()?;
        u16::try_from(&v).ok() // PropVariantToUInt16 also takes the 1-byte values (Disposal)
    }
}

/// Composes every frame of a GIF on its full canvas (disposal: keep / clear to transparent / restore previous),
/// scaled to fit `max` and so that all frames together stay under ~256 MB. (frames with their times in ms, w, h)
unsafe fn decode_gif(wic: &IWICImagingFactory, j: &Job) -> Result<(Vec<(IWICBitmapSource, u32)>, u32, u32)> {
    unsafe {
        let dec = wic.CreateDecoderFromFilename(&HSTRING::from(j.path.as_os_str()), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)?;
        let n = dec.GetFrameCount()?.min(1000);
        let gq = dec.GetMetadataQueryReader()?;
        let (cw, ch) = match (meta_u16(&gq, "/logscrdesc/Width"), meta_u16(&gq, "/logscrdesc/Height")) {
            (Some(w), Some(h)) if w > 0 && h > 0 => (w as u32, h as u32),
            _ => {
                let f = dec.GetFrame(0)?;
                let (mut w, mut h) = (0, 0);
                f.GetSize(&mut w, &mut h)?;
                (w, h)
            }
        };
        // A header can claim any screen (a 7 KB file said 12000 x 12000: 550 MB of canvas, peak 1.2 GB; 65535 x 65535
        // would ask for 17 GB and close the app; READINESS B1, 19 Dec 2026). A big claim is checked against what the
        // frames really cover (only then: a normal GIF's opening costs nothing more), and nothing over 16384 px a
        // side or 64 M pixels is drawn at all.
        const SIDE: u32 = 16384;
        const PIXELS: u64 = 64 * 1024 * 1024;
        let (mut cw, mut ch) = (cw, ch);
        if (cw as u64 * ch as u64) > 16 * 1024 * 1024 && !crate::util::flag("--gif-header-old") {
            let (mut rw, mut rh) = (1u32, 1u32);
            for i in 0..n {
                let f = dec.GetFrame(i)?;
                let q = f.GetMetadataQueryReader()?;
                let left = meta_u16(&q, "/imgdesc/Left").unwrap_or(0) as u32;
                let top = meta_u16(&q, "/imgdesc/Top").unwrap_or(0) as u32;
                let (mut fw, mut fh) = (0, 0);
                f.GetSize(&mut fw, &mut fh)?;
                rw = rw.max(left.saturating_add(fw));
                rh = rh.max(top.saturating_add(fh));
            }
            crate::util::log(&format!("gif: the header says {cw}x{ch}, the frames reach {rw}x{rh}"));
            cw = cw.min(rw);
            ch = ch.min(rh);
        }
        if !crate::util::flag("--gif-header-old") && (cw > SIDE || ch > SIDE || cw as u64 * ch as u64 > PIXELS) {
            return Err(windows::core::Error::new(E_FAIL, format!("GIF too large to play ({cw}x{ch})")));
        }
        // output size: fit the screen box, and keep all frames together under the budget
        let budget = 256.0 * 1024.0 * 1024.0;
        let mut k = (j.max.0 as f64 / cw as f64).min(j.max.1 as f64 / ch as f64).min(1.0);
        let per = (cw as f64 * k) * (ch as f64 * k) * 4.0 * n as f64;
        if per > budget {
            k *= (budget / per).sqrt();
        }
        let (ow, oh) = (((cw as f64 * k).round() as u32).max(1), ((ch as f64 * k).round() as u32).max(1));
        let stride = cw as usize * 4;
        let mut canvas = vec![0u8; stride * ch as usize];
        let mut out = Vec::new();
        for i in 0..n {
          // one picture of it that can't be read is left out; the others play (the whole GIF stood still: code review,
          // 21 Dec 2026)
          let one = (|| -> Result<(usize, usize, u32, u16, u32, u32, Vec<u8>)> {
            let f = dec.GetFrame(i)?;
            let q = f.GetMetadataQueryReader()?;
            let left = meta_u16(&q, "/imgdesc/Left").unwrap_or(0) as usize;
            let top = meta_u16(&q, "/imgdesc/Top").unwrap_or(0) as usize;
            let delay = meta_u16(&q, "/grctlext/Delay").unwrap_or(10) as u32;
            let disposal = meta_u16(&q, "/grctlext/Disposal").unwrap_or(0);
            let (mut fw, mut fh) = (0, 0);
            f.GetSize(&mut fw, &mut fh)?;
            if fw as u64 * fh as u64 > PIXELS && !crate::util::flag("--gif-header-old") {
                return Err(windows::core::Error::new(E_FAIL, format!("GIF frame too large ({fw}x{fh})")));
            }
            let conv = wic.CreateFormatConverter()?;
            conv.Initialize(&f, &GUID_WICPixelFormat32bppBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
            let mut px = vec![0u8; fw as usize * fh as usize * 4];
            conv.CopyPixels(std::ptr::null(), fw * 4, &mut px)?;
            Ok((left, top, delay, disposal, fw, fh, px))
          })();
            let (left, top, delay, disposal, fw, fh, px) = match one {
                Ok(o) => o,
                Err(e) if crate::util::flag("--gif-damaged-old") || (i + 1 == n && out.is_empty()) => return Err(e),
                Err(e) => {
                    crate::util::log(&format!("gif: picture {} of {n} can't be read ({e:?}): left out", i + 1));
                    continue;
                }
            };
            let before = if disposal == 3 { Some(canvas.clone()) } else { None };
            // GIF transparency is all or nothing: copy the opaque pixels of the frame onto the canvas
            for y in 0..fh as usize {
                let cy = top + y;
                if cy >= ch as usize {
                    break;
                }
                for x in 0..fw as usize {
                    let cx = left + x;
                    if cx >= cw as usize {
                        break;
                    }
                    let s = (y * fw as usize + x) * 4;
                    if px[s + 3] != 0 {
                        let d = cy * stride + cx * 4;
                        canvas[d..d + 4].copy_from_slice(&px[s..s + 4]);
                    }
                }
            }
            let bmp = wic.CreateBitmapFromMemory(cw, ch, &GUID_WICPixelFormat32bppPBGRA, stride as u32, &canvas)?;
            let src: IWICBitmapSource = if (ow, oh) != (cw, ch) {
                let sc = wic.CreateBitmapScaler()?;
                sc.Initialize(&bmp, ow, oh, WICBitmapInterpolationModeFant)?;
                wic.CreateBitmapFromSource(&sc, WICBitmapCacheOnLoad)?.cast()?
            } else {
                bmp.cast()?
            };
            // like browsers: 0-10 ms means "as fast as the GIF's author forgot to set" = 100 ms
            out.push((src, if delay <= 1 { 100 } else { delay * 10 }));
            match disposal {
                2 => {
                    for y in 0..fh as usize {
                        let cy = top + y;
                        if cy >= ch as usize {
                            break;
                        }
                        let a = cy * stride + left.min(cw as usize) * 4;
                        let b = (cy * stride + (left + fw as usize).min(cw as usize) * 4).max(a);
                        canvas[a..b].fill(0);
                    }
                }
                3 => {
                    if let Some(b) = before {
                        canvas = b;
                    }
                }
                _ => {}
            }
        }
        Ok((out, ow, oh))
    }
}

/// The largest screen's size in pixels (posters are never bigger).
fn screen_px() -> (u32, u32) {
    // (27 Dec 2026: this was the size of all screens together: with two of them every poster was made 4480 wide)
    crate::screens::largest()
}

/// A picture's stored size as Windows reads it (any thread; None = unreadable). The editor's check of a cropped copy.
pub fn read_size(p: &std::path::Path) -> Option<(u32, u32)> {
    use windows::Win32::System::Com::*;
    unsafe {
        let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let d = wic.CreateDecoderFromFilename(&HSTRING::from(p.as_os_str()), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand).ok()?;
        let f = d.GetFrame(0).ok()?;
        let (mut w, mut h) = (0, 0);
        f.GetSize(&mut w, &mut h).ok()?;
        Some((w, h))
    }
}
