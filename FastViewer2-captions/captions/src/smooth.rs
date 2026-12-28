// Smoother video (1.x's Tools.cs Smooth.Make) WITHOUT ffmpeg: Windows' own decoder hands out every picture (at a
// constant usual rate, as 1.x), each becomes a JPEG, RIFE (rife-ncnn-vulkan, the user's FrameBoost copy or 1.x's
// "Smooth" add-on folder) makes the in-between pictures on the graphics card, and Windows' own H.264 encoder (the
// graphics card's when there is one) writes them back with the sound (AAC). Saved as <name>_<fps>fps.mp4 next to the
// original (", 2" when taken), through a temporary name; the original's dates minus 10 ms; the work folder always goes.
use crate::proc::{self, Ran};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use windows::{
    Win32::{
        Graphics::Imaging::*,
        Media::MediaFoundation::*,
        System::Com::{StructuredStorage::*, *},
        System::Variant::*,
    },
    core::*,
};

/// Where RIFE is: the user's FrameBoost tools (1.x looks there first), else 1.x's Smooth add-on.
pub fn rife_dir() -> Option<PathBuf> {
    let mut places = Vec::new();
    if let Some(home) = std::env::var_os("USERPROFILE") {
        places.push(PathBuf::from(home).join("Tools").join("FrameBoost").join("tools").join("rife"));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(d) = exe.parent() {
            places.push(d.join("FrameBoost").join("tools").join("rife"));
        }
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        places.push(PathBuf::from(local).join("FastViewer").join("Smooth").join("rife"));
    }
    places.into_iter().find(|p| p.join("rife-ncnn-vulkan.exe").is_file() && p.join("rife-v4.6").join("flownet.bin").is_file())
}

/// 1.x's StandardRates: a clean rate near the file's (phones record a slightly uneven one).
const RATES: [(u32, u32); 10] = [(24000, 1001), (24, 1), (25, 1), (30000, 1001), (30, 1), (50, 1), (60000, 1001), (60, 1), (120, 1), (240, 1)];

/// A step before the frames are read (the app's: an HDR video turned into normal colours by its engine, as 1.x's
/// ffmpeg tone mapping did): given a work folder (removed afterwards), the cancel flag and a progress callback
/// (0..1), it returns the file to smooth instead of `src`.
pub type Prepare = Box<dyn Fn(&Path, &AtomicBool, &mut dyn FnMut(f64)) -> std::result::Result<PathBuf, String> + Send + Sync>;

pub struct SmoothJob {
    pub src: PathBuf,
    /// 2 or 4.
    pub times: u32,
    /// Where the new file goes (None: next to the original, 1.x's way).
    pub folder: Option<PathBuf>,
    /// The file the new one is named and dated after (None: `src`).
    pub like: Option<PathBuf>,
    /// See `Prepare` (None: `src` is read as it is).
    pub prepare: Option<Prepare>,
    /// What `prepare` says while it works ("turning HDR into normal colours").
    pub prepare_step: String,
}

impl SmoothJob {
    pub fn new(src: &Path, times: u32) -> SmoothJob {
        SmoothJob { src: src.to_path_buf(), times, folder: None, like: None, prepare: None, prepare_step: String::new() }
    }
}

pub struct Smoothed {
    pub path: PathBuf,
    pub fps: f64,
    pub frames: u64,
    pub how: String,
}

struct Info {
    /// Seconds to take off Windows' stamps (picture, first sound track).
    vshift: f64,
    ashift: f64,
    w: u32,
    h: u32,
    rate: (u32, u32),
    seconds: f64,
    rotation: u32,
    sound: bool,
}

fn probe(src: &Path) -> std::result::Result<Info, String> {
    let r = crate::tracks::open_reader(src).map_err(|_| "Windows can't read this file.".to_string())?;
    unsafe {
        let mut video = None;
        let mut sound = false;
        for i in 0..16u32 {
            let Ok(t) = r.GetNativeMediaType(i, 0) else { break };
            let major = t.GetGUID(&MF_MT_MAJOR_TYPE).unwrap_or_default();
            if major == MFMediaType_Video && video.is_none() {
                let size = t.GetUINT64(&MF_MT_FRAME_SIZE).unwrap_or(0);
                let rate = t.GetUINT64(&MF_MT_FRAME_RATE).unwrap_or(0);
                let rot = t.GetUINT32(&MF_MT_VIDEO_ROTATION).unwrap_or(0);
                video = Some(((size >> 32) as u32, size as u32, ((rate >> 32) as u32, rate as u32), rot));
            }
            if major == MFMediaType_Audio {
                sound = true;
            }
        }
        let (w, h, (n, d), rotation) = video.ok_or("There is no picture in this file that Windows can read.")?;
        let fps = n as f64 / d.max(1) as f64;
        if w < 16 || h < 16 || fps <= 0.0 {
            return Err("The video's size or frame rate couldn't be read.".into());
        }
        let mut rate = *RATES.iter().min_by(|a, b| ((a.0 as f64 / a.1 as f64) - fps).abs().partial_cmp(&((b.0 as f64 / b.1 as f64) - fps).abs()).unwrap()).unwrap();
        if ((rate.0 as f64 / rate.1 as f64) - fps).abs() / fps > 0.02 {
            rate = ((fps * 1000.0).round() as u32, 1000);
        }
        let seconds = crate::media_seconds(src);
        let movie = if crate::mp4::looks_like_mp4(src) { crate::mp4::open(src).ok() } else { None };
        let vshift = movie.as_ref().and_then(|m| m.video().map(|v| v.mf_shift())).unwrap_or(0.0);
        let si = crate::tracks::sound_info(src, movie.as_ref());
        let first = si.streams.iter().enumerate().min_by_key(|(_, s)| **s).map(|(t, _)| t);
        let ashift = first.and_then(|t| si.shifts.get(t).copied()).unwrap_or(0.0);
        Ok(Info { vshift, ashift, w, h, rate, seconds, rotation, sound })
    }
}

fn wic() -> std::result::Result<IWICImagingFactory, String> {
    unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).map_err(|e| e.to_string()) }
}

fn save_jpg(f: &IWICImagingFactory, path: &Path, bgra: &[u8], w: u32, h: u32, stride: u32) -> std::result::Result<(), String> {
    unsafe {
        let stream = f.CreateStream().map_err(|e| e.to_string())?;
        stream.InitializeFromFilename(&HSTRING::from(path.as_os_str()), windows::Win32::Foundation::GENERIC_WRITE.0).map_err(|e| e.to_string())?;
        let enc = f.CreateEncoder(&GUID_ContainerFormatJpeg, std::ptr::null()).map_err(|e| e.to_string())?;
        enc.Initialize(&stream, WICBitmapEncoderNoCache).map_err(|e| e.to_string())?;
        let mut frame = None;
        let mut bag: Option<IPropertyBag2> = None;
        enc.CreateNewFrame(&mut frame, &mut bag).map_err(|e| e.to_string())?;
        let frame = frame.ok_or("no frame")?;
        if let Some(bag) = &bag {
            let name = HSTRING::from("ImageQuality");
            let opt = PROPBAG2 { pstrName: PWSTR(name.as_ptr() as *mut u16), ..Default::default() };
            let v = VARIANT::from(0.95f32);
            let _ = bag.Write(1, &opt, &v);
            // colour at full sharpness (Windows' default halves it: a second halving on top of the video's own)
            let name2 = HSTRING::from("JpegYCrCbSubsampling");
            let opt2 = PROPBAG2 { pstrName: PWSTR(name2.as_ptr() as *mut u16), ..Default::default() };
            let v2 = VARIANT::from(WICJpegYCrCbSubsampling444.0 as u8);
            let _ = bag.Write(1, &opt2, &v2);
        }
        frame.Initialize(bag.as_ref()).map_err(|e| e.to_string())?;
        frame.SetSize(w, h).map_err(|e| e.to_string())?;
        let mut fmt = GUID_WICPixelFormat32bppBGR;
        frame.SetPixelFormat(&mut fmt).map_err(|e| e.to_string())?;
        if fmt == GUID_WICPixelFormat32bppBGR {
            frame.WritePixels(h, stride, &bgra[..(stride * h) as usize]).map_err(|e| e.to_string())?;
        } else {
            // the JPEG encoder wants 24-bit: convert through a WIC bitmap
            let bmp = f.CreateBitmapFromMemory(w, h, &GUID_WICPixelFormat32bppBGR, stride, &bgra[..(stride * h) as usize]).map_err(|e| e.to_string())?;
            let conv = f.CreateFormatConverter().map_err(|e| e.to_string())?;
            conv.Initialize(&bmp, &fmt, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom).map_err(|e| e.to_string())?;
            frame.WriteSource(&conv, std::ptr::null()).map_err(|e| e.to_string())?;
        }
        frame.Commit().map_err(|e| e.to_string())?;
        enc.Commit().map_err(|e| e.to_string())?;
        Ok(())
    }
}

fn load_jpg(f: &IWICImagingFactory, path: &Path, w: u32, h: u32, out: &mut [u8]) -> std::result::Result<(), String> {
    unsafe {
        let dec = f.CreateDecoderFromFilename(&HSTRING::from(path.as_os_str()), None, windows::Win32::Foundation::GENERIC_READ, WICDecodeMetadataCacheOnDemand).map_err(|e| e.to_string())?;
        let fr = dec.GetFrame(0).map_err(|e| e.to_string())?;
        let conv = f.CreateFormatConverter().map_err(|e| e.to_string())?;
        conv.Initialize(&fr, &GUID_WICPixelFormat32bppBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom).map_err(|e| e.to_string())?;
        conv.CopyPixels(std::ptr::null(), w * 4, &mut out[..(w * h * 4) as usize]).map_err(|e| e.to_string())
    }
}

struct Work(PathBuf);
impl Drop for Work {
    fn drop(&mut self) {
        for _ in 0..10 {
            if std::fs::remove_dir_all(&self.0).is_ok() || !self.0.exists() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(300));
        }
    }
}

/// Runs the whole job; `progress(step, fraction)`.
pub fn run(job: &SmoothJob, temp_root: &Path, cancel: &AtomicBool, progress: &mut dyn FnMut(&str, f64)) -> std::result::Result<Smoothed, String> {
    crate::speech::mf_startup()?;
    let rife = rife_dir().ok_or("Smoother video needs a one-time download first.")?;
    if let Some(prep) = &job.prepare {
        // the first tenth of the way: the prepared copy, in its own work folder (always removed)
        let _ = std::fs::create_dir_all(temp_root);
        let work = Work(temp_root.join(format!("smooth-prep-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0))));
        std::fs::create_dir_all(&work.0).map_err(|e| e.to_string())?;
        let step = if job.prepare_step.is_empty() { "getting the video ready".to_string() } else { job.prepare_step.clone() };
        progress(&step, 0.0);
        let src = prep(&work.0, cancel, &mut |f| progress(&step, 0.1 * f.clamp(0.0, 1.0)))?;
        if cancel.load(Ordering::Relaxed) {
            return Err(crate::CANCELLED.into());
        }
        // (the source itself back: nothing needed preparing; the job runs as if there were no step)
        let prepared = src != job.src;
        let like = job.like.clone().unwrap_or_else(|| job.src.clone());
        let folder = job.folder.clone().or_else(|| like.parent().map(|p| p.to_path_buf()));
        let inner = SmoothJob { src, times: job.times, folder, like: Some(like), prepare: None, prepare_step: String::new() };
        let r = run(&inner, temp_root, cancel, &mut |s, f| progress(s, 0.1 + 0.9 * f));
        drop(work);
        return r.map(|mut d| {
            if prepared {
                d.how = format!("{step} first; {}", d.how);
            }
            d
        });
    }
    let info = probe(&job.src)?;
    let like = job.like.clone().unwrap_or_else(|| job.src.clone());
    let times = job.times.clamp(2, 4);
    let out_rate = (info.rate.0 * times, info.rate.1);
    let out_fps = out_rate.0 as f64 / out_rate.1 as f64;
    let expected = ((info.seconds * info.rate.0 as f64 / info.rate.1 as f64).ceil() as u64).max(2);
    let mut how = format!("{}x{} at {}/{} -> x{}, {:.1} s, sound {}", info.w, info.h, info.rate.0, info.rate.1, times, info.seconds, info.sound);
    // room: every picture as a file while it works (1.x's estimate)
    let need = (expected as f64 * (1 + times) as f64 * info.w as f64 * info.h as f64 * 0.3) as u64;
    if let Some(free) = free_space(temp_root) {
        if (free as f64) < need as f64 * 1.15 {
            return Err(format!("Making it smoother needs about {:.1} GB of free disk space, and only {:.1} GB is free. Free up some space or trim the video first.", need as f64 * 1.15 / 1073741824.0, free as f64 / 1073741824.0));
        }
    }
    let folder = job.folder.clone().unwrap_or_else(|| like.parent().map(|p| p.to_path_buf()).unwrap_or_default());
    let stem = like.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let name = format!("{}", out_fps.round() as u64);
    let mut target = folder.join(format!("{stem}_{name}fps.mp4"));
    let mut n = 2;
    while target.exists() {
        target = folder.join(format!("{stem}_{name}fps_{n}.mp4"));
        n += 1;
    }
    let part = PathBuf::from(format!("{}.fvsmooth.tmp.mp4", target.display()));
    let _ = std::fs::create_dir_all(temp_root);
    let work = Work(temp_root.join(format!("smooth-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0))));
    let (in_dir, out_dir) = (work.0.join("in"), work.0.join("out"));
    std::fs::create_dir_all(&in_dir).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&out_dir).map_err(|e| e.to_string())?;
    let result = (|| -> std::result::Result<Smoothed, String> {
        // 1. every picture at the constant rate
        progress("Reading the frames", 0.01);
        let count = extract(&job.src, &info, &in_dir, expected, cancel, &mut |p| progress("Reading the frames", 0.01 + 0.11 * p))?;
        if count < 2 {
            return Err("The frames couldn't be read.".into());
        }
        let made = count * times as u64;
        // 2. RIFE on the graphics card; progress = pictures made so far
        progress("Making the new frames", 0.12);
        let args: Vec<String> = vec!["-i".into(), in_dir.to_string_lossy().into(), "-o".into(), out_dir.to_string_lossy().into(), "-m".into(), rife.join("rife-v4.6").to_string_lossy().into(), "-n".into(), made.to_string(), "-f".into(), "%08d.jpg".into(), "-j".into(), "4:2:4".into()];
        let mut said = Vec::new();
        let clock = std::time::Instant::now();
        let ran = proc::run(&rife.join("rife-ncnn-vulkan.exe"), &args, true, cancel, &mut |t| said.push(t.to_string()), &mut || {
            let done = std::fs::read_dir(&out_dir).map(|r| r.count()).unwrap_or(0) as f64;
            let left = if done > 20.0 {
                let s = clock.elapsed().as_secs_f64() / done * (made as f64 - done);
                if s < 1.5 { ", almost done".to_string() } else if s >= 90.0 { format!(", about {} min left", (s / 60.0).round()) } else { format!(", about {} s left", s.round()) }
            } else {
                String::new()
            };
            progress(&format!("Making the new frames{left}"), 0.12 + 0.76 * (done / made as f64).min(1.0));
        })?;
        if let Ran::Cancelled = ran {
            return Err(crate::CANCELLED.into());
        }
        let out_count = std::fs::read_dir(&out_dir).map(|r| r.count()).unwrap_or(0) as u64;
        if !matches!(ran, Ran::Exit(0)) || out_count < made {
            let all = said.join(" ");
            return Err(if all.contains("vkAllocateMemory") || all.contains("out of memory") || all.contains("vkQueueSubmit") {
                "The graphics card ran out of memory for a video this size.".into()
            } else if all.contains("invalid gpu") || all.contains("no vulkan") || all.contains("vkCreateInstance") {
                "This PC's graphics card can't make the video smoother. Updating its driver may help.".into()
            } else {
                format!("The graphics card stopped after {out_count} of {made} frames. Updating its driver may help.")
            });
        }
        how += &format!(", {count} pictures read, {made} made in {:.1} s", clock.elapsed().as_secs_f64());
        // 3. back into a video with the sound
        progress("Saving the video", 0.88);
        let enc = encode(&job.src, &info, &out_dir, made, out_rate, &part, cancel, &mut |p| progress("Saving the video", 0.88 + 0.12 * p))?;
        how += &format!(", {enc}");
        std::fs::rename(&part, &target).map_err(|e| format!("Couldn't save the new video ({e})."))?;
        shift_dates(&like, &target);
        progress("Saving the video", 1.0);
        Ok(Smoothed { path: target.clone(), fps: out_fps, frames: made, how: how.clone() })
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    drop(work);
    result
}

fn free_space(p: &Path) -> Option<u64> {
    let mut free = 0u64;
    let probe = if p.exists() { p.to_path_buf() } else { std::env::temp_dir() };
    unsafe { windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(&HSTRING::from(probe.as_os_str()), Some(&mut free), None, None) }.ok()?;
    Some(free)
}

fn shift_dates(src: &Path, dst: &Path) {
    use windows::Win32::Foundation::FILETIME;
    use windows::Win32::Storage::FileSystem::*;
    unsafe {
        let open = |p: &Path, access: u32| CreateFileW(&HSTRING::from(p.as_os_str()), access, FILE_SHARE_READ | FILE_SHARE_WRITE, None, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS, None);
        let Ok(s) = open(src, windows::Win32::Foundation::GENERIC_READ.0) else { return };
        let (mut c, mut a, mut w) = (FILETIME::default(), FILETIME::default(), FILETIME::default());
        let ok = GetFileTime(s, Some(&mut c), Some(&mut a), Some(&mut w)).is_ok();
        let _ = windows::Win32::Foundation::CloseHandle(s);
        if !ok {
            return;
        }
        let minus = |f: FILETIME| {
            let v = ((f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64).saturating_sub(100_000); // 10 ms
            FILETIME { dwLowDateTime: v as u32, dwHighDateTime: (v >> 32) as u32 }
        };
        let Ok(d) = open(dst, FILE_WRITE_ATTRIBUTES.0) else { return };
        let _ = SetFileTime(d, Some(&minus(c)), None, Some(&minus(w)));
        let _ = windows::Win32::Foundation::CloseHandle(d);
    }
}

/// Every picture as BGRA from Windows' decoder (its own processing turns any format into RGB32), put on the constant
/// rate's grid: a slot gets the newest picture at or before its time (a picture repeats or drops when the file's
/// own timing is uneven, as ffmpeg's fps filter does). Returns the pictures written.
fn extract(src: &Path, info: &Info, dir: &Path, expected: u64, cancel: &AtomicBool, progress: &mut dyn FnMut(f64)) -> std::result::Result<u64, String> {
    let f = wic()?;
    unsafe {
        let attrs = {
            let mut a = None;
            MFCreateAttributes(&mut a, 2).map_err(|e| e.to_string())?;
            let a = a.unwrap();
            a.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1).ok();
            a
        };
        let r = MFCreateSourceReaderFromURL(&HSTRING::from(src.as_os_str()), &attrs).map_err(|e| e.to_string())?;
        r.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false).ok();
        r.SetStreamSelection(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32, true).ok();
        // The decoder's own NV12 (converted here: Windows' software RGB conversion was the slowest step), else RGB32
        // through Windows' processing (10-bit and other kinds).
        let t = MFCreateMediaType().map_err(|e| e.to_string())?;
        t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video).ok();
        t.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12).ok();
        let nv12 = r.SetCurrentMediaType(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32, None, &t).is_ok();
        if !nv12 {
            t.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32).ok();
            r.SetCurrentMediaType(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32, None, &t).map_err(|e| format!("Windows can't turn this video's pictures into RGB [{e:?}]"))?;
        }
        let mut cur = r.GetCurrentMediaType(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32).map_err(|e| e.to_string())?;
        let mut size = cur.GetUINT64(&MF_MT_FRAME_SIZE).unwrap_or(((info.w as u64) << 32) | info.h as u64);
        let (mut w, mut h) = ((size >> 32) as u32, size as u32);
        let mut stride = cur.GetUINT32(&MF_MT_DEFAULT_STRIDE).map(|s| s as i32).unwrap_or((w * 4) as i32);
        // the picture as shown (an NV12 frame may be stored 1088 high for 1080)
        let (vw, vh) = if nv12 { (info.w.min(w), info.h.min(h)) } else { (w, h) };
        let bt709 = cur.GetUINT32(&MF_MT_YUV_MATRIX).map(|m| m == MFVideoTransferMatrix_BT709.0 as u32).unwrap_or(vh >= 720);
        let full = cur.GetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE).map(|r| r == MFNominalRange_0_255.0 as u32).unwrap_or(false);
        let slot = info.rate.1 as f64 / info.rate.0 as f64;
        let mut held: Option<Vec<u8>> = None;
        let mut written = 0u64;
        let mut buf = vec![0u8; (vw * vh * 4) as usize];
        // the shown size of pictures that came out another size half-way (screen shares, joined TS files): made at
        // their own size, then fitted into the first one's (they were read as if they had the first size: past their
        // end, which could close the app; code review, 21 Dec 2026)
        let mut other: Option<(u32, u32)> = None;
        let mut own: Vec<u8> = Vec::new();
        let _ = &f;
        let writers = JpegWriters::new(dir, vw, vh);
        let write = |px: &[u8], k: u64| writers.send(px.to_vec(), k);
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err(crate::CANCELLED.into());
            }
            let mut flags = 0u32;
            let mut time = 0i64;
            let mut s = None;
            r.ReadSample(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32, 0, None, Some(&mut flags), Some(&mut time), Some(&mut s)).map_err(|e| e.to_string())?;
            let end = flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0;
            if flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32 != 0 {
                if let Ok(c) = r.GetCurrentMediaType(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32) {
                    cur = c;
                    size = cur.GetUINT64(&MF_MT_FRAME_SIZE).unwrap_or(size);
                    let was = (w, h);
                    w = (size >> 32) as u32;
                    h = size as u32;
                    stride = cur.GetUINT32(&MF_MT_DEFAULT_STRIDE).map(|s| s as i32).unwrap_or((w * 4) as i32);
                    if (w, h) != was || other.is_some() {
                        // (stored 1088 high for 1080: the part that is shown)
                        let mut a = [0u8; 16];
                        let seen = cur.GetBlob(&MF_MT_MINIMUM_DISPLAY_APERTURE, &mut a, None).ok().map(|_| (u32::from_le_bytes([a[8], a[9], a[10], a[11]]), u32::from_le_bytes([a[12], a[13], a[14], a[15]])));
                        // (nothing said about it, and just the room the file's own size takes: that size)
                        let own_size = nv12 && (w, h) == (info.w.next_multiple_of(16), info.h.next_multiple_of(16));
                        let (sw, sh) = seen.filter(|s| nv12 && s.0 > 0 && s.1 > 0).unwrap_or(if own_size { (info.w, info.h) } else { (w, h) });
                        let now = (sw.min(w), sh.min(h));
                        other = Some(now).filter(|n| *n != (vw, vh));
                    }
                }
            }
            if let Some(s) = s {
                let (pw, ph) = other.unwrap_or((vw, vh));
                let out: &mut Vec<u8> = if other.is_some() { &mut own } else { &mut buf };
                out.resize((pw * ph * 4) as usize, 0);
                let b = s.ConvertToContiguousBuffer().map_err(|e| e.to_string())?;
                if nv12 {
                    // pitch from the 2D lock when there is one
                    let mut pitch = w as i32;
                    let mut p: *mut u8 = std::ptr::null_mut();
                    let locked2d = if let Ok(b2) = b.cast::<IMF2DBuffer>() { b2.Lock2D(&mut p, &mut pitch).is_ok().then_some(b2) } else { None };
                    let mut len = 0u32;
                    if locked2d.is_none() {
                        b.Lock(&mut p, None, Some(&mut len)).map_err(|e| e.to_string())?;
                    }
                    let rows = if locked2d.is_some() { h as usize } else { (len as usize / pitch.max(1) as usize) * 2 / 3 };
                    nv12_to_bgra(p, pitch as usize, rows, (pw as usize).min(pitch.max(0) as usize), (ph as usize).min(rows), bt709, full, out);
                    match locked2d {
                        Some(b2) => {
                            let _ = b2.Unlock2D();
                        }
                        None => {
                            let _ = b.Unlock();
                        }
                    }
                } else {
                    let mut p = std::ptr::null_mut();
                    let mut len = 0u32;
                    b.Lock(&mut p, None, Some(&mut len)).map_err(|e| e.to_string())?;
                    let src_px = std::slice::from_raw_parts(p, len as usize);
                    // rows top-down (a negative stride means bottom-up)
                    for y in 0..(h as usize).min(src_px.len() / (w as usize * 4).max(1)) {
                        let sy = if stride < 0 { h as usize - 1 - y } else { y };
                        let row = &src_px[sy * (w as usize * 4)..(sy + 1) * (w as usize * 4)];
                        out[y * w as usize * 4..(y + 1) * w as usize * 4].copy_from_slice(row);
                    }
                    let _ = b.Unlock();
                }
                if other.is_some() {
                    fit_bgra(&own, pw as usize, ph as usize, vw as usize, vh as usize, &mut buf);
                }
                let t = time as f64 / 1e7 - info.vshift;
                // slots whose time has come before this picture take the one held
                while let Some(hp) = &held {
                    let slot_t = written as f64 * slot;
                    if slot_t + slot * 0.5 <= t {
                        write(hp, written)?;
                        written += 1;
                    } else {
                        break;
                    }
                }
                held = Some(buf.clone());
                if expected > 0 {
                    progress((written as f64 / expected as f64).min(1.0));
                }
            }
            if end {
                break;
            }
        }
        // the end: the last picture fills up to the length (at least once)
        if let Some(hp) = held {
            let target = ((info.seconds / slot).round() as u64).max(written + 1);
            while written < target {
                write(&hp, written)?;
                written += 1;
            }
        }
        writers.finish()?;
        Ok(written)
    }
}

/// A `w` x `h` picture (BGRA) fitted into `vw` x `vh`, black beside it.
fn fit_bgra(src: &[u8], w: usize, h: usize, vw: usize, vh: usize, out: &mut [u8]) {
    for p in out.chunks_exact_mut(4) {
        p.copy_from_slice(&[0, 0, 0, 255]);
    }
    if w == 0 || h == 0 || src.len() < w * h * 4 {
        return;
    }
    let k = (vw as f64 / w as f64).min(vh as f64 / h as f64);
    let (ow, oh) = (((w as f64 * k).round() as usize).clamp(1, vw), ((h as f64 * k).round() as usize).clamp(1, vh));
    let (x0, y0) = ((vw - ow) / 2, (vh - oh) / 2);
    // between the four nearest (in 1/256)
    let at = |i: usize, n: usize, out: usize| {
        let c = (((i as f64 + 0.5) * n as f64 / out as f64 - 0.5).max(0.0) * 256.0) as usize;
        ((c >> 8).min(n - 1), ((c >> 8) + 1).min(n - 1), c & 255)
    };
    let xs: Vec<_> = (0..ow).map(|x| at(x, w, ow)).collect();
    for y in 0..oh {
        let (ya, yb, fy) = at(y, h, oh);
        for (x, &(xa, xb, fx)) in xs.iter().enumerate() {
            let o = ((y0 + y) * vw + x0 + x) * 4;
            for c in 0..3 {
                let v = |x: usize, y: usize| src[(y * w + x) * 4 + c] as usize;
                let top = v(xa, ya) * (256 - fx) + v(xb, ya) * fx;
                let low = v(xa, yb) * (256 - fx) + v(xb, yb) * fx;
                out[o + c] = ((top * (256 - fy) + low * fy) >> 16) as u8;
            }
        }
    }
}

/// NV12 (Y plane `rows` high, then interleaved UV) to BGRA, the visible `vw` x `vh`.
#[allow(clippy::too_many_arguments)]
unsafe fn nv12_to_bgra(p: *const u8, pitch: usize, rows: usize, vw: usize, vh: usize, bt709: bool, full: bool, out: &mut [u8]) {
    // integer coefficients (x 1024)
    let (cr_r, cb_g, cr_g, cb_b) = if bt709 { (1613i32, 192, 479, 1900) } else { (1436, 352, 731, 1815) };
    let (yk, ck) = if full { (1024i32, 1024i32) } else { (1192, 1166) }; // 255/219, 255/224
    let y0 = if full { 0 } else { 16 };
    let uv = unsafe { p.add(pitch * rows) };
    for y in 0..vh {
        let yrow = unsafe { std::slice::from_raw_parts(p.add(y * pitch), vw) };
        let crow = unsafe { std::slice::from_raw_parts(uv.add((y / 2) * pitch), vw + 1) };
        let o = &mut out[y * vw * 4..(y + 1) * vw * 4];
        for x in 0..vw {
            let yy = (yrow[x] as i32 - y0) * yk;
            let cb = (crow[x & !1] as i32 - 128) * ck / 1024;
            let cr = (crow[(x & !1) + 1] as i32 - 128) * ck / 1024;
            let r = (yy + cr_r * cr) >> 10;
            let g = (yy - cb_g * cb - cr_g * cr) >> 10;
            let b = (yy + cb_b * cb) >> 10;
            o[x * 4] = b.clamp(0, 255) as u8;
            o[x * 4 + 1] = g.clamp(0, 255) as u8;
            o[x * 4 + 2] = r.clamp(0, 255) as u8;
            o[x * 4 + 3] = 255;
        }
    }
}

/// BGRA (`src_w` wide) to NV12 `w` x `h` (both even), BT.709 studio range; chroma = the mean of each 2x2.
fn bgra_to_nv12(px: &[u8], src_w: usize, w: usize, h: usize, out: &mut [u8]) {
    const KR: f32 = 0.2126;
    const KB: f32 = 0.0722;
    const KG: f32 = 1.0 - KR - KB;
    let (ys, cs) = (219.0 / 255.0, 224.0 / 255.0);
    let (yp, cp) = out.split_at_mut(w * h);
    for y in (0..h).step_by(2) {
        for x in (0..w).step_by(2) {
            let (mut sr, mut sg, mut sb) = (0f32, 0f32, 0f32);
            for (dy, dx) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
                let i = ((y + dy) * src_w + x + dx) * 4;
                let (b, g, r) = (px[i] as f32, px[i + 1] as f32, px[i + 2] as f32);
                let l = KR * r + KG * g + KB * b;
                yp[(y + dy) * w + x + dx] = (16.0 + ys * l + 0.5).clamp(0.0, 255.0) as u8;
                sr += r;
                sg += g;
                sb += b;
            }
            let (r, g, b) = (sr / 4.0, sg / 4.0, sb / 4.0);
            let l = KR * r + KG * g + KB * b;
            let ci = (y / 2) * w + x;
            cp[ci] = (128.0 + cs * (b - l) / (2.0 * (1.0 - KB)) + 0.5).clamp(0.0, 255.0) as u8;
            cp[ci + 1] = (128.0 + cs * (r - l) / (2.0 * (1.0 - KR)) + 0.5).clamp(0.0, 255.0) as u8;
        }
    }
}

const POOL: usize = 4;

/// JPEG writers on threads of their own (WIC's JPEG encoder is the slow part of reading the frames).
struct JpegWriters {
    tx: Vec<std::sync::mpsc::SyncSender<(Vec<u8>, u64)>>,
    threads: Vec<std::thread::JoinHandle<std::result::Result<(), String>>>,
}

impl JpegWriters {
    fn new(dir: &Path, w: u32, h: u32) -> JpegWriters {
        let mut tx = Vec::new();
        let mut threads = Vec::new();
        for _ in 0..POOL {
            let (t, r) = std::sync::mpsc::sync_channel::<(Vec<u8>, u64)>(2);
            let dir = dir.to_path_buf();
            tx.push(t);
            threads.push(std::thread::spawn(move || {
                unsafe {
                    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                }
                let f = wic()?;
                for (px, k) in r {
                    save_jpg(&f, &dir.join(format!("{:08}.jpg", k + 1)), &px, w, h, w * 4)?;
                }
                Ok(())
            }));
        }
        JpegWriters { tx, threads }
    }
    fn send(&self, px: Vec<u8>, k: u64) -> std::result::Result<(), String> {
        self.tx[(k % POOL as u64) as usize].send((px, k)).map_err(|_| "a picture couldn't be written".to_string())
    }
    fn finish(self) -> std::result::Result<(), String> {
        drop(self.tx);
        for t in self.threads {
            t.join().map_err(|_| "a picture writer stopped".to_string())??;
        }
        Ok(())
    }
}

/// JPEG readers ahead of the encoder, each picture k from reader k % POOL, handed out in order.
struct JpegReaders {
    rx: Vec<std::sync::mpsc::Receiver<std::result::Result<Vec<u8>, String>>>,
}

impl JpegReaders {
    /// Each picture read (w x h BGRA) and handed out as NV12 of `ew` x `eh` (even sizes).
    fn new(dir: &Path, w: u32, h: u32, ew: u32, eh: u32, frames: u64) -> JpegReaders {
        let mut rx = Vec::new();
        for j in 0..POOL as u64 {
            let (t, r) = std::sync::mpsc::sync_channel(2);
            let dir = dir.to_path_buf();
            rx.push(r);
            std::thread::spawn(move || {
                unsafe {
                    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                }
                let f = match wic() {
                    Ok(f) => f,
                    Err(e) => {
                        let _ = t.send(Err(e));
                        return;
                    }
                };
                let mut k = j;
                while k < frames {
                    let mut px = vec![0u8; (w * h * 4) as usize];
                    let r = load_jpg(&f, &dir.join(format!("{:08}.jpg", k + 1)), w, h, &mut px).map(|_| {
                        let mut nv = vec![0u8; (ew * eh * 3 / 2) as usize];
                        bgra_to_nv12(&px, w as usize, ew as usize, eh as usize, &mut nv);
                        nv
                    });
                    let bad = r.is_err();
                    if t.send(r).is_err() || bad {
                        return; // the encoder stopped (cancel, error)
                    }
                    k += POOL as u64;
                }
            });
        }
        JpegReaders { rx }
    }
    fn next(&self, k: u64) -> std::result::Result<Vec<u8>, String> {
        self.rx[(k % POOL as u64) as usize].recv().map_err(|_| "a made picture couldn't be read".to_string())?
    }
}

fn set_u64(t: &IMFMediaType, key: &GUID, hi: u32, lo: u32) {
    unsafe {
        let _ = t.SetUINT64(key, ((hi as u64) << 32) | lo as u64);
    }
}

/// The made pictures (JPEGs) + the original's sound into an .mp4 through Windows' sink writer.
#[allow(clippy::too_many_arguments)]
fn encode(src: &Path, info: &Info, dir: &Path, frames: u64, rate: (u32, u32), part: &Path, cancel: &AtomicBool, progress: &mut dyn FnMut(f64)) -> std::result::Result<String, String> {
    let f = wic()?;
    let (w, h) = (info.w & !1, info.h & !1);
    unsafe {
        let mut a = None;
        MFCreateAttributes(&mut a, 3).map_err(|e| e.to_string())?;
        let a = a.unwrap();
        a.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1).ok();
        a.SetUINT32(&MF_SINK_WRITER_DISABLE_THROTTLING, 1).ok();
        a.SetGUID(&MF_TRANSCODE_CONTAINERTYPE, &MFTranscodeContainerType_MPEG4).ok();
        let sw = MFCreateSinkWriterFromURL(&HSTRING::from(part.as_os_str()), None, &a).map_err(|e| format!("Couldn't start Windows' video encoder [{e:?}]"))?;
        // video: H.264 High, bits as 1.x's quality aim (about 0.15 bits a pixel a picture), BT.709
        let fps = rate.0 as f64 / rate.1 as f64;
        let bitrate = ((w as f64 * h as f64 * fps * 0.15) as u32).clamp(2_000_000, 120_000_000);
        let out = MFCreateMediaType().map_err(|e| e.to_string())?;
        out.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video).ok();
        out.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264).ok();
        out.SetUINT32(&MF_MT_AVG_BITRATE, bitrate).ok();
        out.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32).ok();
        out.SetUINT32(&MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_High.0 as u32).ok();
        out.SetUINT32(&MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT709.0 as u32).ok();
        out.SetUINT32(&MF_MT_VIDEO_PRIMARIES, MFVideoPrimaries_BT709.0 as u32).ok();
        out.SetUINT32(&MF_MT_TRANSFER_FUNCTION, MFVideoTransFunc_709.0 as u32).ok();
        out.SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0 as u32).ok();
        if info.rotation != 0 {
            out.SetUINT32(&MF_MT_VIDEO_ROTATION, info.rotation).ok();
        }
        set_u64(&out, &MF_MT_FRAME_SIZE, w, h);
        set_u64(&out, &MF_MT_FRAME_RATE, rate.0, rate.1);
        set_u64(&out, &MF_MT_PIXEL_ASPECT_RATIO, 1, 1);
        let vs = sw.AddStream(&out).map_err(|e| format!("Windows' H.264 encoder refused this size [{e:?}]"))?;
        let inp = MFCreateMediaType().map_err(|e| e.to_string())?;
        inp.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video).ok();
        // NV12 made here with BT.709 (studio range), as the file is marked: Windows' own RGB -> YUV step inside the
        // encoder used BT.601 whatever the marks said (colours off on playback: 23 dB against the original's)
        inp.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12).ok();
        inp.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32).ok();
        inp.SetUINT32(&MF_MT_DEFAULT_STRIDE, w).ok();
        inp.SetUINT32(&MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT709.0 as u32).ok();
        inp.SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0 as u32).ok();
        set_u64(&inp, &MF_MT_FRAME_SIZE, w, h);
        set_u64(&inp, &MF_MT_FRAME_RATE, rate.0, rate.1);
        set_u64(&inp, &MF_MT_PIXEL_ASPECT_RATIO, 1, 1);
        sw.SetInputMediaType(vs, &inp, None).map_err(|e| format!("Windows' encoder can't take the pictures [{e:?}]"))?;
        // sound: the original's, decoded and written as AAC 48 kHz stereo 192 kbit/s
        let mut audio = None;
        if info.sound {
            let r = crate::tracks::open_reader(src).map_err(|e| e.to_string())?;
            r.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false).ok();
            r.SetStreamSelection(MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32, true).ok();
            let pcm = MFCreateMediaType().map_err(|e| e.to_string())?;
            pcm.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio).ok();
            pcm.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM).ok();
            pcm.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16).ok();
            pcm.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2).ok();
            pcm.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, 48000).ok();
            pcm.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 4).ok();
            pcm.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, 192000).ok();
            if r.SetCurrentMediaType(MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32, None, &pcm).is_ok() {
                let aac = MFCreateMediaType().map_err(|e| e.to_string())?;
                aac.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio).ok();
                aac.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_AAC).ok();
                aac.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16).ok();
                aac.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2).ok();
                aac.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, 48000).ok();
                aac.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, 24000).ok();
                if let Ok(s) = sw.AddStream(&aac) {
                    if sw.SetInputMediaType(s, &pcm, None).is_ok() {
                        audio = Some((s, r));
                    }
                }
            }
        }
        sw.BeginWriting().map_err(|e| format!("Windows' encoder couldn't start [{e:?}]"))?;
        let dur = (1e7 * rate.1 as f64 / rate.0 as f64) as i64;
        let _ = &f;
        let readers = JpegReaders::new(dir, info.w, info.h, w, h, frames);
        let mut px: Vec<u8>;
        let mut sound_at = 0i64;
        let mut sound_done = audio.is_none();
        let clock = std::time::Instant::now();
        for k in 0..frames {
            if cancel.load(Ordering::Relaxed) {
                let _ = sw.Finalize();
                return Err(crate::CANCELLED.into());
            }
            px = readers.next(k)?;
            let size = w * h * 3 / 2;
            let buf = MFCreateMemoryBuffer(size).map_err(|e| e.to_string())?;
            let mut p = std::ptr::null_mut();
            buf.Lock(&mut p, None, None).map_err(|e| e.to_string())?;
            let dst = std::slice::from_raw_parts_mut(p, size as usize);
            dst.copy_from_slice(&px);
            buf.Unlock().ok();
            buf.SetCurrentLength(size).ok();
            let s = MFCreateSample().map_err(|e| e.to_string())?;
            s.AddBuffer(&buf).ok();
            let t = k as i64 * dur;
            s.SetSampleTime(t).ok();
            s.SetSampleDuration(dur).ok();
            sw.WriteSample(vs, &s).map_err(|e| format!("Windows' encoder stopped [{e:?}]"))?;
            // the sound alongside, up to the picture's time + half a second
            while !sound_done && sound_at <= t + 5_000_000 {
                let (si, r) = audio.as_ref().unwrap();
                let mut flags = 0u32;
                let mut time = 0i64;
                let mut smp = None;
                if r.ReadSample(MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32, 0, None, Some(&mut flags), Some(&mut time), Some(&mut smp)).is_err() {
                    sound_done = true;
                    break;
                }
                if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                    sound_done = true;
                }
                if let Some(smp) = smp {
                    let tt = time - (info.ashift * 1e7) as i64;
                    if tt >= 0 {
                        smp.SetSampleTime(tt).ok();
                        let _ = sw.WriteSample(*si, &smp);
                    }
                    sound_at = tt;
                }
            }
            progress((k + 1) as f64 / frames as f64);
        }
        while !sound_done {
            let (si, r) = audio.as_ref().unwrap();
            let mut flags = 0u32;
            let mut time = 0i64;
            let mut smp = None;
            if r.ReadSample(MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32, 0, None, Some(&mut flags), Some(&mut time), Some(&mut smp)).is_err() || flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                break;
            }
            if let Some(smp) = smp {
                let tt = time - (info.ashift * 1e7) as i64;
                if tt > frames as i64 * dur {
                    break;
                }
                if tt >= 0 {
                    smp.SetSampleTime(tt).ok();
                    let _ = sw.WriteSample(*si, &smp);
                }
            }
        }
        sw.Finalize().map_err(|e| format!("Windows' encoder couldn't finish the file [{e:?}]"))?;
        Ok(format!("encoded {} pictures at {:.0} Mbit/s in {:.1} s", frames, bitrate as f64 / 1e6, clock.elapsed().as_secs_f64()))
    }
}
