// Media Foundation and the video device (phase 2).
//
// One Direct3D 11 device for all video work in the process ("video device", separate from the render thread's UI
// device): Media Foundation decodes into it (hardware, through a DXGI device manager), the GPU video processor turns
// the decoded NV12/P010 pictures into BGRA at the size they are shown, straight into each player's swap chain. The
// swap chains are composition swap chains: the render thread puts them into the window's DirectComposition tree, so
// video and controls are one surface (no second window, no gaps while resizing).
//
// Readers: `VideoReader` (pictures) and the sound reader in sound.rs are separate source readers on the same file.
// `first_frame` makes a preloaded video's first picture (at screen size, through the same video processor, so it is
// exactly what playing shows) for the decode pool: switching to a preloaded video shows it in the same frame.
use crate::util;
use std::sync::{Mutex, OnceLock};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::{
            Direct3D::*,
            Direct3D11::*,
            Dxgi::{Common::*, *},
            Imaging::*,
        },
        Media::MediaFoundation::*,
        System::Com::{StructuredStorage::PROPVARIANT, *},
    },
    core::*,
};

static STARTED: Mutex<bool> = Mutex::new(false);

/// Media Foundation for this process (once). Every user calls this first; `shutdown` at exit.
pub fn startup() -> bool {
    let mut g = STARTED.lock().unwrap();
    if !*g {
        if let Err(e) = unsafe { MFStartup(MF_VERSION, MFSTARTUP_FULL) } {
            util::log(&format!("mf: MFStartup failed {e:?}"));
            return false;
        }
        *g = true;
    }
    true
}

/// Before the process ends: players are gone; Media Foundation lets go (a process with live readers can hang).
pub fn shutdown() {
    let mut g = STARTED.lock().unwrap();
    if *g {
        unsafe {
            let _ = MFShutdown();
        }
        *g = false;
    }
}

/// The video device and what hangs off it. Direct3D 11 devices are free-threaded; the immediate context is
/// protected (ID3D11Multithread), and multi-step work takes `lock()`.
pub struct VDev {
    pub d3d: ID3D11Device,
    pub ctx: ID3D11DeviceContext,
    pub vdev: ID3D11VideoDevice,
    pub vctx: ID3D11VideoContext1,
    pub mgr: IMFDXGIDeviceManager,
    pub dxgi: IDXGIDevice,
    pub factory: IDXGIFactory2,
    mt: ID3D11Multithread,
}
unsafe impl Send for VDev {}
unsafe impl Sync for VDev {}

pub struct DevLock<'a>(&'a ID3D11Multithread);
impl Drop for DevLock<'_> {
    fn drop(&mut self) {
        unsafe { self.0.Leave() }
    }
}

impl VDev {
    /// Holds the immediate context for a sequence of calls (re-entrant).
    pub fn lock(&self) -> DevLock<'_> {
        unsafe { self.mt.Enter() };
        DevLock(&self.mt)
    }
}

/// The video device: made once (None for good if that failed); after the graphics card was lost, a new one
/// (`reset_device`). Each is kept for the life of the process (a few hundred bytes: a player still on an old one
/// only fails, and is replaced).
static DEV: Mutex<(bool, Option<&'static VDev>)> = Mutex::new((false, None));

/// The video device (made on first use, ~20-40 ms; `warm` makes it in the background at start).
pub fn dev() -> Option<&'static VDev> {
    let mut g = DEV.lock().unwrap();
    if g.0 {
        return g.1;
    }
    g.0 = true;
    g.1 = make_first().map(|d| &*Box::leak(Box::new(d)));
    g.1
}

/// The graphics card was lost and the window's device made again: the video gets its side of the new one.
/// False if it couldn't be made (the next `dev()` tries again; the renderer tries the whole recovery again).
pub fn reset_device(d3d: &ID3D11Device) -> bool {
    share_device(d3d);
    if !DEV.lock().unwrap().0 {
        return true; // no video yet: the first one is made from the new device anyway
    }
    match unsafe { make_dev_from(d3d.clone()) } {
        Ok(d) => {
            util::log("mf: the video device made again on the new card");
            *DEV.lock().unwrap() = (true, Some(Box::leak(Box::new(d))));
            true
        }
        Err(e) => {
            util::log(&format!("mf: the video device not made again {e:?}"));
            *DEV.lock().unwrap() = (false, None);
            false
        }
    }
}

fn make_first() -> Option<VDev> {
    {
        if !startup() {
            return None;
        }
        let t0 = std::time::Instant::now();
        // one device for the window and the video (memory: a second D3D device cost ~8 MB of driver memory and its
        // making slowed the window's own at a cold start); our own only if the window's never comes (or tests ask)
        let shared = if util::flag("--own-video-device") { None } else { shared_device(5000) };
        let made = match shared {
            Some(d) => unsafe { make_dev_from(d.0) },
            None => unsafe { make_dev() },
        };
        match made {
            Ok(d) => {
                util::log(&format!("mf: video device ready in {:.1} ms", t0.elapsed().as_secs_f64() * 1000.0));
                util::mark("video_device");
                Some(d)
            }
            Err(e) => {
                util::log(&format!("mf: video device failed {e:?}"));
                None
            }
        }
    }
}

/// Makes Media Foundation and the video device off the start-up path (a video then opens without that wait).
pub fn warm() {
    let _ = std::thread::Builder::new().name("mf-warm".into()).spawn(|| {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        let _ = dev();
    });
}

struct SharedDev(ID3D11Device);
unsafe impl Send for SharedDev {}
static SHARED: Mutex<Option<SharedDev>> = Mutex::new(None);
static SHARED_CV: std::sync::Condvar = std::sync::Condvar::new();

/// The window's D3D device (made with video support and thread protection): the video uses it too.
pub fn share_device(d: &ID3D11Device) {
    *SHARED.lock().unwrap() = Some(SharedDev(d.clone()));
    SHARED_CV.notify_all();
}

fn shared_device(wait_ms: u64) -> Option<SharedDev> {
    let g = SHARED.lock().unwrap();
    let (g, _) = SHARED_CV.wait_timeout_while(g, std::time::Duration::from_millis(wait_ms), |s| s.is_none()).unwrap();
    g.as_ref().map(|d| SharedDev(d.0.clone()))
}

/// The video side of an existing device (the window's).
unsafe fn make_dev_from(d3d: ID3D11Device) -> Result<VDev> {
    unsafe {
        let ctx = d3d.GetImmediateContext()?;
        let mt: ID3D11Multithread = d3d.cast()?;
        mt.SetMultithreadProtected(true);
        let vdev: ID3D11VideoDevice = d3d.cast()?;
        let vctx: ID3D11VideoContext1 = ctx.cast()?;
        let mut token = 0u32;
        let mut mgr = None;
        MFCreateDXGIDeviceManager(&mut token, &mut mgr)?;
        let mgr = mgr.unwrap();
        mgr.ResetDevice(&d3d, token)?;
        let dxgi: IDXGIDevice = d3d.cast()?;
        let factory: IDXGIFactory2 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0))?;
        Ok(VDev { d3d, ctx, vdev, vctx, mgr, dxgi, factory, mt })
    }
}

unsafe fn make_dev() -> Result<VDev> {
    unsafe {
        let mut d3d = None;
        let mut ctx = None;
        if crate::gfx::no_hw_gpu() {
            return Err(windows::core::Error::from(windows::Win32::Graphics::Dxgi::DXGI_ERROR_UNSUPPORTED));
        }
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
            Some(&[D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0]),
            D3D11_SDK_VERSION,
            Some(&mut d3d),
            None,
            Some(&mut ctx),
        )?;
        let d3d: ID3D11Device = d3d.unwrap();
        let ctx: ID3D11DeviceContext = ctx.unwrap();
        let mt: ID3D11Multithread = d3d.cast()?;
        mt.SetMultithreadProtected(true);
        let vdev: ID3D11VideoDevice = d3d.cast()?;
        let vctx: ID3D11VideoContext1 = ctx.cast()?;
        let mut token = 0u32;
        let mut mgr = None;
        MFCreateDXGIDeviceManager(&mut token, &mut mgr)?;
        let mgr = mgr.unwrap();
        mgr.ResetDevice(&d3d, token)?;
        let dxgi: IDXGIDevice = d3d.cast()?;
        let factory: IDXGIFactory2 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0))?;
        Ok(VDev { d3d, ctx, vdev, vctx, mgr, dxgi, factory, mt })
    }
}

/// What the decoder hands out.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sub {
    Nv12,
    P010,
    Bgra,
}

impl Sub {
    pub fn dxgi(self) -> DXGI_FORMAT {
        match self {
            Sub::Nv12 => DXGI_FORMAT_NV12,
            Sub::P010 => DXGI_FORMAT_P010,
            Sub::Bgra => DXGI_FORMAT_B8G8R8A8_UNORM,
        }
    }
}

/// A video stream's pictures as decoded.
#[derive(Clone, Debug)]
pub struct Format {
    pub sub: Sub,
    /// Decoded texture size (may be larger than the picture: 1920x1088).
    pub tex_w: u32,
    pub tex_h: u32,
    /// The picture inside it (display aperture).
    pub crop: RECT,
    /// Pixel aspect ratio (anamorphic files: wider than their pixels).
    pub par: (u32, u32),
    /// The file's own turn (phone videos), degrees clockwise.
    pub rotation: u32,
    pub fps: f64,
    pub color: DXGI_COLOR_SPACE_TYPE,
    pub hdr: bool,
    /// HDR: the colour space the file really has (PQ or HLG, BT.2020): used when the driver can turn it into SDR.
    pub hdr_color: Option<DXGI_COLOR_SPACE_TYPE>,
    /// HDR10 light levels from the file (nits; 0 = not given): help the driver's tone mapping.
    pub max_cll: u32,
    pub max_fall: u32,
    pub max_master: u32,
    /// Seconds (0 = unknown).
    pub duration: f64,
}

impl Format {
    /// Size of the picture as it should look (pixel aspect applied, the file's turn applied).
    pub fn upright(&self) -> (u32, u32) {
        let w = (self.crop.right - self.crop.left).max(1) as f64;
        let h = (self.crop.bottom - self.crop.top).max(1) as f64;
        let w = if self.par.0 > 0 && self.par.1 > 0 && self.par.0 != self.par.1 { w * self.par.0 as f64 / self.par.1 as f64 } else { w };
        let (w, h) = (w.round() as u32, h.round() as u32);
        if self.rotation % 180 == 90 { (h, w) } else { (w, h) }
    }
}

/// The error text of a video whose pictures are MPEG-1 / MPEG-2 when Windows can't decode them (the viewer's card
/// offers Microsoft's free extension).
/// H.264 4:2:2 / 4:4:4 (screen recorders, ffmpeg from screen colours): Windows' H.264 decoder takes the file and
/// then never gives a picture (reading waited for ever: a black or frozen picture with the sound running, and the
/// loading ahead of neighbours never finished; audit item 5). Refused before any reading.
pub const NOT_DECODABLE: &str = "H.264 4:4:4 or 4:2:2 pictures: Windows' video decoder can't play them";
pub const NEEDS_MPEG2: &str = "MPEG-2 pictures: Windows needs its MPEG-2 Video Extension";

/// The H.264 profile of a stream, in any kind of file (100 = High, 122 = 4:2:2, 244 = 4:4:4, 44 = CAVLC 4:4:4): from the
/// sequence header Windows passes on (MKV, TS, AVI; as start codes or as an avcC record), else its own profile field.
/// 0 = not H.264, or not said. (Until 22 Dec 2026 only MP4 and MOV were looked at, by mp4.rs.)
fn h264_profile(t: &IMFMediaType, path: &std::path::Path) -> u32 {
    // the sequence header (type 7) after a start code: its first byte is the profile
    let header = |b: &[u8]| b.windows(4).position(|w| w[0] == 0 && w[1] == 0 && w[2] == 1 && w[3] & 0x9F == 7).and_then(|i| b.get(i + 4).copied()).map(|x| x as u32);
    unsafe {
        let sub = t.GetGUID(&MF_MT_SUBTYPE).unwrap_or_default();
        if ![MFVideoFormat_H264, MFVideoFormat_H264_ES, GUID { data1: 0x31637661, ..MFVideoFormat_H264 }].contains(&sub) {
            return 0;
        }
        if let Ok(n) = t.GetBlobSize(&MF_MT_MPEG_SEQUENCE_HEADER) {
            let mut b = vec![0u8; n as usize];
            if t.GetBlob(&MF_MT_MPEG_SEQUENCE_HEADER, &mut b, None).is_ok() {
                if let Some(x) = header(&b) {
                    return x;
                }
                if b.first() == Some(&1) && b.len() > 6 {
                    return b[1] as u32;
                }
            }
        }
        if let Some(x) = t.GetUINT32(&MF_MT_MPEG2_PROFILE).ok().filter(|x| *x != 0) {
            return x;
        }
        // (an AVI says nothing, or 0: the header stands before its first picture, near the file's start)
        let mut b = Vec::new();
        use std::io::Read;
        let read = std::fs::File::open(path).and_then(|f| f.take(512 * 1024).read_to_end(&mut b));
        if read.is_ok() && b.starts_with(b"RIFF") { header(&b).unwrap_or(0) } else { 0 }
    }
}

/// MPEG-1 / MPEG-2 pictures (.mpg, DVD, TV recordings): Windows' own decoder for them works only with Microsoft's
/// MPEG-2 Video Extension (without it, creating it fails with 0xC004F011: licence missing).
fn is_mpeg2(r: &IMFSourceReader) -> bool {
    let sub = unsafe { r.GetNativeMediaType(VIDEO, 0).ok().and_then(|t| t.GetGUID(&MF_MT_SUBTYPE).ok()) };
    sub == Some(MFVideoFormat_MPEG2) || sub == Some(MFVideoFormat_MPG1)
}

pub struct VideoReader {
    pub reader: IMFSourceReader,
    pub fmt: Format,
    /// Seconds taken off Media Foundation's times (the MP4 edit list it ignores; an MPEG stream's start).
    pub shift: f64,
    /// MPEG streams (.ts .mts .m2ts): finds where a jump must start (see mpeg.rs).
    scout: Option<crate::mpeg::Scout>,
    /// After such a jump: pictures stamped before this (Windows' time) are broken and left out.
    drop_before: Option<f64>,
}
unsafe impl Send for VideoReader {}

const VIDEO: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;

fn guid_u64(t: &IMFMediaType, g: &GUID) -> Option<(u32, u32)> {
    unsafe { t.GetUINT64(g).ok().map(|v| ((v >> 32) as u32, v as u32)) }
}

/// Seconds of the whole file (0 when unknown).
pub fn reader_duration(r: &IMFSourceReader) -> f64 {
    unsafe {
        r.GetPresentationAttribute(MF_SOURCE_READER_MEDIASOURCE.0 as u32, &MF_PD_DURATION)
            .ok()
            .and_then(|v| u64::try_from(&v).ok())
            .map(|v| v as f64 / 1e7)
            .unwrap_or(0.0)
    }
}

impl VideoReader {
    /// Opens the file's first video stream decoding into the video device. Tries NV12, then P010 (10-bit), then
    /// lets Media Foundation's own processing make BGRA (decoders that give neither).
    pub fn open(path: &std::path::Path, dev: &VDev) -> Result<VideoReader> {
        unsafe {
            let url = HSTRING::from(path.as_os_str());
            if crate::mp4::tracks(path).iter().any(|t| t.is_video() && t.nth == 0 && matches!(t.avc_profile, 44 | 122 | 244)) {
                return Err(Error::new(MF_E_UNSUPPORTED_FORMAT, NOT_DECODABLE));
            }
            // HDR (the file's colr box says PQ or HLG): 10-bit first, so the tone mapping keeps the steps fine
            let hdr = crate::mp4::tracks(path).iter().any(|t| &t.kind == b"vide" && (t.transfer == 16 || t.transfer == 18));
            let order = if hdr { [(Sub::P010, false), (Sub::Nv12, false), (Sub::Bgra, true)] } else { [(Sub::Nv12, false), (Sub::P010, false), (Sub::Bgra, true)] };
            for (sub, advanced) in order {
                let mut attrs = None;
                MFCreateAttributes(&mut attrs, 4)?;
                let attrs = attrs.unwrap();
                attrs.SetUnknown(&MF_SOURCE_READER_D3D_MANAGER, &dev.mgr)?;
                attrs.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1)?;
                if advanced {
                    attrs.SetUINT32(&MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, 1)?;
                }
                let reader = MFCreateSourceReaderFromURL(&url, &attrs)?;
                reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
                if reader.SetStreamSelection(VIDEO, true).is_err() {
                    return Err(Error::new(MF_E_INVALIDSTREAMNUMBER, "no picture in this file"));
                }
                let native = reader.GetNativeMediaType(VIDEO, 0)?;
                if matches!(h264_profile(&native, path), 44 | 122 | 244) && !util::flag("--h444-old") {
                    return Err(Error::new(MF_E_UNSUPPORTED_FORMAT, NOT_DECODABLE));
                }
                let mt = MFCreateMediaType()?;
                mt.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
                mt.SetGUID(&MF_MT_SUBTYPE, &match sub {
                    Sub::Nv12 => MFVideoFormat_NV12,
                    Sub::P010 => MFVideoFormat_P010,
                    Sub::Bgra => MFVideoFormat_ARGB32,
                })?;
                if reader.SetCurrentMediaType(VIDEO, None, &mt).is_err() {
                    if sub == Sub::Bgra {
                        mt.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
                        if let Err(e) = reader.SetCurrentMediaType(VIDEO, None, &mt) {
                            return Err(if is_mpeg2(&reader) { Error::new(MF_E_INVALIDMEDIATYPE, NEEDS_MPEG2) } else { e });
                        }
                    } else {
                        continue;
                    }
                }
                let cur = reader.GetCurrentMediaType(VIDEO)?;
                let mut fmt = describe(&cur, &native, sub, play_span(path, reader_duration(&reader)));
                let tr = first_video_index(&reader).and_then(|i| track_of(path, &reader, i));
                if let Some(f) = tr.as_ref().map(|t| t.fps).filter(|f| *f > 1.0) {
                    fmt.fps = f;
                }
                if crate::util::flag("--video-debug") {
                    crate::util::log(&format!("video debug: stream ids {:?}, first video index {:?}, tracks {:?}", stream_ids(&reader), first_video_index(&reader), crate::mp4::tracks(path).iter().map(|t| (t.id, String::from_utf8_lossy(&t.kind).to_string(), t.edit_start, t.edit_dur, t.edit_delay, t.media_dur)).collect::<Vec<_>>()));
                }
                // HDR the MP4 source didn't report (HLG): from the file's own colr box
                if let Some(t) = tr.as_ref().filter(|_| !fmt.hdr && fmt.sub != Sub::Bgra) {
                    match t.transfer {
                        18 => (fmt.hdr, fmt.hdr_color) = (true, Some(DXGI_COLOR_SPACE_YCBCR_STUDIO_GHLG_TOPLEFT_P2020)),
                        16 => (fmt.hdr, fmt.hdr_color) = (true, Some(DXGI_COLOR_SPACE_YCBCR_STUDIO_G2084_LEFT_P2020)),
                        _ => {}
                    }
                }
                let shift = tr.map(|t| t.shift()).unwrap_or_else(|| base_shift(path));
                let scout = if util::flag("--no-scout") { None } else { crate::mpeg::Scout::new(path) };
                return Ok(VideoReader { reader, fmt, shift, scout, drop_before: None });
            }
            Err(Error::new(MF_E_INVALIDMEDIATYPE, "no decoder for this picture"))
        }
    }

    /// How many sound streams the file has.
    pub fn sound_streams(&self) -> usize {
        let mut n = 0;
        unsafe {
            for i in 0..64u32 {
                let Ok(t) = self.reader.GetNativeMediaType(i, 0) else { break };
                if t.GetGUID(&MF_MT_MAJOR_TYPE).ok() == Some(MFMediaType_Audio) {
                    n += 1;
                }
            }
        }
        n
    }

    /// The format again after the decoder said it changed (size changes mid-file).
    pub fn refresh(&mut self) {
        unsafe {
            if let (Ok(cur), Ok(native)) = (self.reader.GetCurrentMediaType(VIDEO), self.reader.GetNativeMediaType(VIDEO, 0)) {
                let d = self.fmt.duration;
                self.fmt = describe(&cur, &native, self.fmt.sub, d);
            }
        }
    }

    /// Jumps (the decoder then starts at the key frame before `secs`).
    pub fn seek(&mut self, secs: f64) -> Result<()> {
        unsafe {
            if let Some(sc) = self.scout.as_mut() {
                // an MPEG stream: start where the key frame before the place is read; what comes before it is broken
                let plan = sc.plan(secs + self.shift);
                if util::flag("--video-debug") {
                    util::log(&format!("video debug: jump to {secs:.3}: from {:.3}, key frame {:.3}", plan.from - self.shift, plan.key - self.shift));
                }
                self.drop_before = Some(plan.key - 0.0005);
                let pv = PROPVARIANT::from((plan.from * 1e7) as i64);
                return self.reader.SetCurrentPosition(&GUID::zeroed(), &pv);
            }
            // a little early: the decoder then has the pictures before the place (the caller drops them)
            let pv = PROPVARIANT::from(((secs + self.shift - 0.1).max(0.0) * 1e7) as i64);
            self.reader.SetCurrentPosition(&GUID::zeroed(), &pv)
        }
    }

    /// The next picture: (time in seconds, sample) or None at the end.
    pub fn read(&mut self) -> Result<Option<(f64, IMFSample)>> {
        unsafe {
            loop {
                let mut flags = 0u32;
                let mut ts = 0i64;
                let mut sample = None;
                self.reader.ReadSample(VIDEO, 0, None, Some(&mut flags), Some(&mut ts), Some(&mut sample))?;
                if flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32 != 0 {
                    self.refresh();
                }
                if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                    return Ok(None);
                }
                if let Some(s) = sample {
                    if self.drop_before.is_some_and(|k| (ts as f64 / 1e7) < k) {
                        continue;
                    }
                    return Ok(Some((ts as f64 / 1e7 - self.shift, s)));
                }
                // a stream tick (gap) or nothing yet: read on
            }
        }
    }
}

fn describe(cur: &IMFMediaType, native: &IMFMediaType, sub: Sub, duration: f64) -> Format {
    unsafe {
        let (tw, th) = guid_u64(cur, &MF_MT_FRAME_SIZE).unwrap_or((0, 0));
        let mut crop = RECT { left: 0, top: 0, right: tw as i32, bottom: th as i32 };
        for g in [&MF_MT_MINIMUM_DISPLAY_APERTURE, &MF_MT_GEOMETRIC_APERTURE] {
            let mut a = MFVideoArea::default();
            let buf = std::slice::from_raw_parts_mut(&mut a as *mut MFVideoArea as *mut u8, std::mem::size_of::<MFVideoArea>());
            if cur.GetBlob(g, buf, None).is_ok() || native.GetBlob(g, buf, None).is_ok() {
                let (x, y) = (a.OffsetX.value as i32, a.OffsetY.value as i32);
                let (w, h) = (a.Area.cx, a.Area.cy);
                if w > 0 && h > 0 && x + w <= tw as i32 && y + h <= th as i32 {
                    crop = RECT { left: x, top: y, right: x + w, bottom: y + h };
                    break;
                }
            }
        }
        let par = guid_u64(native, &MF_MT_PIXEL_ASPECT_RATIO).unwrap_or((1, 1));
        let rotation = cur.GetUINT32(&MF_MT_VIDEO_ROTATION).or_else(|_| native.GetUINT32(&MF_MT_VIDEO_ROTATION)).unwrap_or(0) % 360;
        // advanced processing already turned the picture
        let rotation = if sub == Sub::Bgra { 0 } else { rotation };
        let fps = guid_u64(native, &MF_MT_FRAME_RATE).filter(|f| f.1 > 0).map(|f| f.0 as f64 / f.1 as f64).unwrap_or(0.0);
        let matrix = native.GetUINT32(&MF_MT_YUV_MATRIX).unwrap_or(0);
        let range = native.GetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE).unwrap_or(0);
        let tf = native.GetUINT32(&MF_MT_TRANSFER_FUNCTION).unwrap_or(0);
        let full = range == MFNominalRange_0_255.0 as u32;
        let h = (crop.bottom - crop.top) as u32;
        let is601 = if matrix == MFVideoTransferMatrix_BT601.0 as u32 { true } else if matrix == MFVideoTransferMatrix_BT709.0 as u32 { false } else { h < 720 };
        let color = match (sub, full, is601) {
            (Sub::Bgra, _, _) => DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709,
            (_, true, true) => DXGI_COLOR_SPACE_YCBCR_FULL_G22_NONE_P709_X601,
            (_, true, false) => DXGI_COLOR_SPACE_YCBCR_FULL_G22_LEFT_P709,
            (_, false, true) => DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P601,
            (_, false, false) => DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P709,
        };
        if util::flag("--video-debug") {
            util::log(&format!("video debug: matrix {matrix} range {range} transfer {tf} (HLG = {}, PQ = {}) primaries {:?}", MFVideoTransFunc_HLG.0, MFVideoTransFunc_2084.0, native.GetUINT32(&MF_MT_VIDEO_PRIMARIES).ok()));
        }
        let hdr = tf == MFVideoTransFunc_2084.0 as u32 || tf == MFVideoTransFunc_HLG.0 as u32;
        let wide = native.GetUINT32(&MF_MT_VIDEO_PRIMARIES).ok() == Some(MFVideoPrimaries_BT2020.0 as u32)
            || matrix == MFVideoTransferMatrix_BT2020_10.0 as u32
            || matrix == MFVideoTransferMatrix_BT2020_12.0 as u32;
        let hdr_color = match sub {
            Sub::Bgra => None,
            _ if tf == MFVideoTransFunc_2084.0 as u32 => Some(DXGI_COLOR_SPACE_YCBCR_STUDIO_G2084_LEFT_P2020),
            _ if tf == MFVideoTransFunc_HLG.0 as u32 => Some(DXGI_COLOR_SPACE_YCBCR_STUDIO_GHLG_TOPLEFT_P2020),
            // 10-bit SDR in BT.2020 (rare): its own colours too
            _ if wide => Some(DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P2020),
            _ => None,
        };
        let lum = |g: &GUID| native.GetUINT32(g).or_else(|_| cur.GetUINT32(g)).unwrap_or(0);
        let (max_cll, max_fall, max_master) = (lum(&MF_MT_MAX_LUMINANCE_LEVEL), lum(&MF_MT_MAX_FRAME_AVERAGE_LUMINANCE_LEVEL), lum(&MF_MT_MAX_MASTERING_LUMINANCE));
        Format { sub, tex_w: tw, tex_h: th, crop, par, rotation, fps, color, hdr, hdr_color, max_cll, max_fall, max_master, duration }
    }
}

/// A texture in the video device holding one decoded picture (the decoder's own surfaces go back at once).
pub unsafe fn make_pool_texture(d: &VDev, f: &Format) -> Result<ID3D11Texture2D> {
    unsafe {
        let mut last = Error::empty();
        // HDR: the planes are read by the tone-mapping shader too
        let hdr_binds = [(D3D11_BIND_DECODER.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32, D3D11_BIND_SHADER_RESOURCE.0 as u32, D3D11_BIND_DECODER.0 as u32, 0];
        let sdr_binds = [D3D11_BIND_DECODER.0 as u32, D3D11_BIND_SHADER_RESOURCE.0 as u32, 0, 0];
        for bind in if f.hdr && f.sub != Sub::Bgra { hdr_binds } else { sdr_binds } {
            let desc = D3D11_TEXTURE2D_DESC {
                Width: f.tex_w,
                Height: f.tex_h,
                MipLevels: 1,
                ArraySize: 1,
                Format: f.sub.dxgi(),
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: bind | if f.sub == Sub::Bgra { D3D11_BIND_RENDER_TARGET.0 as u32 } else { 0 },
                ..Default::default()
            };
            let mut t = None;
            match d.d3d.CreateTexture2D(&desc, None, Some(&mut t)) {
                Ok(()) => return Ok(t.unwrap()),
                Err(e) => last = e,
            }
        }
        Err(last)
    }
}

/// Copies a decoded sample into `dst` (a pool texture of the same format and size). Software decoders hand out
/// memory: it is uploaded.
pub unsafe fn copy_sample(d: &VDev, s: &IMFSample, dst: &ID3D11Texture2D, f: &Format) -> Result<()> {
    unsafe {
        let buf = s.GetBufferByIndex(0)?;
        if let Ok(db) = buf.cast::<IMFDXGIBuffer>() {
            let mut p: *mut core::ffi::c_void = std::ptr::null_mut();
            db.GetResource(&ID3D11Texture2D::IID, &mut p)?;
            let src = ID3D11Texture2D::from_raw(p);
            let sub = db.GetSubresourceIndex()?;
            let mut sd = D3D11_TEXTURE2D_DESC::default();
            src.GetDesc(&mut sd);
            let _g = d.lock();
            if sd.Width == f.tex_w && sd.Height == f.tex_h {
                d.ctx.CopySubresourceRegion(dst, 0, 0, 0, 0, &src, sub, None);
            } else {
                // decoder surfaces a little larger than the picture (alignment): copy the part we have
                let b = D3D11_BOX { left: 0, top: 0, front: 0, right: f.tex_w.min(sd.Width), bottom: f.tex_h.min(sd.Height), back: 1 };
                d.ctx.CopySubresourceRegion(dst, 0, 0, 0, 0, &src, sub, Some(&b));
            }
            return Ok(());
        }
        // memory (software decoder)
        let b2: IMF2DBuffer = buf.cast()?;
        let mut p0 = std::ptr::null_mut();
        let mut pitch = 0i32;
        b2.Lock2D(&mut p0, &mut pitch)?;
        {
            let _g = d.lock();
            d.ctx.UpdateSubresource(dst, 0, None, p0 as _, pitch as u32, 0);
        }
        let _ = b2.Unlock2D();
        Ok(())
    }
}

/// The GPU video processor for one stream format: converts (and scales, turns) a decoded picture into BGRA.
pub struct Processor {
    pub en: ID3D11VideoProcessorEnumerator,
    pub vp: ID3D11VideoProcessor,
    views_in: Vec<(usize, ID3D11VideoProcessorInputView)>,
    views_out: Vec<(usize, ID3D11VideoProcessorOutputView)>,
    pub color: DXGI_COLOR_SPACE_TYPE,
    /// HDR the driver can't turn into SDR: our own shader does it first (tonemap.rs)
    tone: Option<crate::tonemap::Tone>,
    tex: (u32, u32),
}
unsafe impl Send for Processor {}

impl Processor {
    pub fn new(d: &VDev, f: &Format, out_w: u32, out_h: u32) -> Result<Processor> {
        unsafe {
            let fps = if f.fps > 0.0 { (f.fps * 1000.0).round() as u32 } else { 30000 };
            let desc = D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
                InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
                InputFrameRate: DXGI_RATIONAL { Numerator: fps, Denominator: 1000 },
                InputWidth: f.tex_w.max(1),
                InputHeight: f.tex_h.max(1),
                OutputFrameRate: DXGI_RATIONAL { Numerator: fps, Denominator: 1000 },
                OutputWidth: out_w.max(1),
                OutputHeight: out_h.max(1),
                Usage: D3D11_VIDEO_USAGE_OPTIMAL_QUALITY,
            };
            let en = d.vdev.CreateVideoProcessorEnumerator(&desc)?;
            let vp = d.vdev.CreateVideoProcessor(&en, 0)?;
            // HDR (PQ / HLG) and BT.2020: the file's own colour space when the driver can turn it into SDR (it then
            // tone-maps); else the old way (BT.709: an HDR picture looks flat and pale, but plays)
            let mut color = f.color;
            let mut tone = None;
            if let Some(hc) = f.hdr_color {
                let in_fmt = if f.sub == Sub::P010 { DXGI_FORMAT_P010 } else { DXGI_FORMAT_NV12 };
                let ok = en.cast::<ID3D11VideoProcessorEnumerator1>().ok().and_then(|e1| e1.CheckVideoProcessorFormatConversion(in_fmt, hc, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709).ok()).map(|b| b.as_bool()).unwrap_or(false);
                static TOLD: Mutex<Vec<i32>> = Mutex::new(Vec::new());
                if !TOLD.lock().map(|mut v| if v.contains(&hc.0) { true } else { v.push(hc.0); false }).unwrap_or(true) {
                    util::log(&format!("mf: HDR/BT.2020 picture ({:?}): the driver {} turn it into SDR", hc, if ok { "can" } else { "cannot" }));
                }
                if !ok && f.hdr {
                    let hlg = hc == DXGI_COLOR_SPACE_YCBCR_STUDIO_GHLG_TOPLEFT_P2020;
                    tone = crate::tonemap::Tone::new(d, f, hlg);
                    if tone.is_some() {
                        color = DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709; // the shader's SDR picture goes in
                    }
                }
                if ok {
                    color = hc;
                    if f.hdr {
                        if let Ok(c2) = d.vctx.cast::<ID3D11VideoContext2>() {
                            // HDR10 light levels (BT.2020 primaries and D65 in 0.00002 units, luminance in 0.0001 nits)
                            let md = DXGI_HDR_METADATA_HDR10 {
                                RedPrimary: [35400, 14600],
                                GreenPrimary: [8500, 39850],
                                BluePrimary: [6550, 2300],
                                WhitePoint: [15635, 16450],
                                MaxMasteringLuminance: if f.max_master > 0 { f.max_master } else { 1000 } * 10000,
                                MinMasteringLuminance: 50,
                                MaxContentLightLevel: if f.max_cll > 0 { f.max_cll as u16 } else { 1000 },
                                MaxFrameAverageLightLevel: if f.max_fall > 0 { f.max_fall as u16 } else { 400 },
                            };
                            c2.VideoProcessorSetStreamHDRMetaData(&vp, 0, DXGI_HDR_METADATA_TYPE_HDR10, std::mem::size_of::<DXGI_HDR_METADATA_HDR10>() as u32, Some(&md as *const _ as *const core::ffi::c_void));
                        }
                    }
                }
            }
            d.vctx.VideoProcessorSetStreamColorSpace1(&vp, 0, color);
            d.vctx.VideoProcessorSetOutputColorSpace1(&vp, DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709);
            d.vctx.VideoProcessorSetStreamFrameFormat(&vp, 0, D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE);
            // no driver "enhancements" (edge sharpening, colour boosts): the picture as it is
            d.vctx.VideoProcessorSetStreamAutoProcessingMode(&vp, 0, false);
            let black = D3D11_VIDEO_COLOR { Anonymous: D3D11_VIDEO_COLOR_0 { RGBA: D3D11_VIDEO_COLOR_RGBA { R: 0.0, G: 0.0, B: 0.0, A: 1.0 } } };
            d.vctx.VideoProcessorSetOutputBackgroundColor(&vp, false, &black);
            Ok(Processor { en, vp, views_in: Vec::new(), views_out: Vec::new(), color, tone, tex: (f.tex_w, f.tex_h) })
        }
    }

    fn view_in(&mut self, d: &VDev, t: &ID3D11Texture2D) -> Result<ID3D11VideoProcessorInputView> {
        let key = t.as_raw() as usize;
        if let Some((_, v)) = self.views_in.iter().find(|(k, _)| *k == key) {
            return Ok(v.clone());
        }
        unsafe {
            let desc = D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC { FourCC: 0, ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D, Anonymous: D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0 { Texture2D: D3D11_TEX2D_VPIV { MipSlice: 0, ArraySlice: 0 } } };
            let mut v = None;
            d.vdev.CreateVideoProcessorInputView(t, &self.en, &desc, Some(&mut v))?;
            let v = v.unwrap();
            if self.views_in.len() > 16 {
                self.views_in.remove(0);
            }
            self.views_in.push((key, v.clone()));
            Ok(v)
        }
    }

    fn view_out(&mut self, d: &VDev, t: &ID3D11Texture2D) -> Result<ID3D11VideoProcessorOutputView> {
        let key = t.as_raw() as usize;
        if let Some((_, v)) = self.views_out.iter().find(|(k, _)| *k == key) {
            return Ok(v.clone());
        }
        unsafe {
            let desc = D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC { ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2D, Anonymous: D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0 { Texture2D: D3D11_TEX2D_VPOV { MipSlice: 0 } } };
            let mut v = None;
            d.vdev.CreateVideoProcessorOutputView(t, &self.en, &desc, Some(&mut v))?;
            let v = v.unwrap();
            if self.views_out.len() > 6 {
                self.views_out.remove(0);
            }
            self.views_out.push((key, v.clone()));
            Ok(v)
        }
    }

    /// Made for pictures of this size and kind?
    pub fn is_for(&self, f: &Format) -> bool {
        self.tex == (f.tex_w, f.tex_h)
    }

    /// Output views go when their textures go (swap chain resized).
    pub fn forget_outputs(&mut self) {
        self.views_out.clear();
    }

    /// Draws `src` (the part `src_rect` of a pool texture) into `dst` at `dst_rect`, turned `rot` degrees
    /// clockwise (0/90/180/270). The rest of the target (out_w x out_h) is black.
    pub fn blt(&mut self, d: &VDev, src: &ID3D11Texture2D, src_rect: RECT, dst: &ID3D11Texture2D, out_w: u32, out_h: u32, dst_rect: RECT, rot: u32) -> Result<()> {
        unsafe {
            let (tw, th) = self.tex;
            let toned = match self.tone.as_mut() { Some(t) => if t.run(d, src, tw, th) { Some(t.out.clone()) } else { None }, None => None };
            let vin = self.view_in(d, toned.as_ref().unwrap_or(src))?;
            let vout = self.view_out(d, dst)?;
            let _g = d.lock();
            let target = RECT { left: 0, top: 0, right: out_w as i32, bottom: out_h as i32 };
            d.vctx.VideoProcessorSetOutputTargetRect(&self.vp, true, Some(&target));
            d.vctx.VideoProcessorSetStreamSourceRect(&self.vp, 0, true, Some(&src_rect));
            d.vctx.VideoProcessorSetStreamDestRect(&self.vp, 0, true, Some(&dst_rect));
            let r = match rot % 360 {
                90 => D3D11_VIDEO_PROCESSOR_ROTATION_90,
                180 => D3D11_VIDEO_PROCESSOR_ROTATION_180,
                270 => D3D11_VIDEO_PROCESSOR_ROTATION_270,
                _ => D3D11_VIDEO_PROCESSOR_ROTATION_IDENTITY,
            };
            d.vctx.VideoProcessorSetStreamRotation(&self.vp, 0, r != D3D11_VIDEO_PROCESSOR_ROTATION_IDENTITY, r);
            let stream = D3D11_VIDEO_PROCESSOR_STREAM { Enable: true.into(), pInputSurface: std::mem::ManuallyDrop::new(Some(vin)), ..Default::default() };
            let streams = [stream];
            let r = d.vctx.VideoProcessorBlt(&self.vp, &vout, 0, &streams);
            let [mut s] = streams;
            std::mem::ManuallyDrop::drop(&mut s.pInputSurface);
            r
        }
    }
}

/// Where the picture lands when the whole frame (`crop`, turned `rot`) is fitted to w x h exactly.
pub fn full_rect(w: u32, h: u32) -> RECT {
    RECT { left: 0, top: 0, right: w as i32, bottom: h as i32 }
}

/// A preloaded video's first picture, at most `max` (upright, pixels), as a WIC bitmap for the render thread
/// (exactly what the player shows: same decoder, same video processor). Also returns the upright size, the length
/// in seconds and the frame rate.
pub fn first_frame(path: &std::path::Path, max: (u32, u32)) -> Result<(IWICBitmap, u32, u32, f64, f64)> {
    let r = first_frame_inner(path, max);
    // the poster's reader, decoder and textures are gone now: let D3D really free them (see `flush_dev`)
    flush_dev();
    r
}

/// D3D11 frees released objects (a hardware decoder's ~20-40 MB of driver memory among them) only at the device's
/// next flush. The video device has no screen of its own to flush it, so after a poster or a player nothing was
/// freed until some later video happened to flush it: a photo next to one video kept ~40 MB for good. Flushed here.
pub fn flush_dev() {
    let made = DEV.lock().unwrap().1;
    if let Some(d) = made {
        let _g = d.lock();
        unsafe {
            d.ctx.Flush();
            // and the driver's own caches of what was just freed (decoder buffers it would keep ~5 s)
            if let Ok(d3) = d.dxgi.cast::<IDXGIDevice3>() {
                d3.Trim();
            }
        }
    }
}

fn first_frame_inner(path: &std::path::Path, max: (u32, u32)) -> Result<(IWICBitmap, u32, u32, f64, f64)> {
    let tm = |w: &str| if util::flag("--video-debug") || util::flag("--mem-marks") { util::log(&format!("poster {w} at {:.1} ms, {:.1} MB", util::since_start_ms(), util::private_ws_mb())) };
    tm("asked");
    // cold start only: one poster at a time until the first is out. The file on screen asks first (its neighbours'
    // posters ask ~40 ms later), so it is not slowed by three others decoding on the same chip the moment the device
    // is ready (4 at once took ~2x as long). Later posters run side by side (taking turns slowed fast switching).
    static ONE: Mutex<()> = Mutex::new(());
    static FIRST_OUT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    let _one = if FIRST_OUT.load(std::sync::atomic::Ordering::SeqCst) { None } else {
        // (at most 3 s: a first poster whose decoder never answers held every other one back for ever)
        let since = std::time::Instant::now();
        loop {
            match ONE.try_lock() {
                Ok(g) => break Some(g),
                Err(std::sync::TryLockError::Poisoned(e)) => break Some(e.into_inner()),
                Err(_) if FIRST_OUT.load(std::sync::atomic::Ordering::SeqCst) || since.elapsed().as_secs() >= 3 => break None,
                Err(_) => std::thread::sleep(std::time::Duration::from_millis(1)),
            }
        }
    };
    let _out = Out(&FIRST_OUT);
    struct Out(&'static std::sync::atomic::AtomicBool);
    impl Drop for Out {
        fn drop(&mut self) {
            self.0.store(true, std::sync::atomic::Ordering::SeqCst);
        }
    }
    let d = dev().ok_or_else(|| Error::new(E_FAIL, "no video device"))?;
    tm("device");
    unsafe {
        let mut r = VideoReader::open(path, d)?;
        tm("reader");
        let f0 = r.fmt.clone();
        let (uw, uh) = f0.upright();
        let (_, s) = match r.read()? {
            Some(x) => x,
            None => return Err(Error::new(MF_E_END_OF_STREAM, "no picture in this file")),
        };
        tm("decoded");
        let f = r.fmt.clone();
        let pool = make_pool_texture(d, &f)?;
        copy_sample(d, &s, &pool, &f)?;
        drop(s);
        let k = (max.0 as f64 / uw as f64).min(max.1 as f64 / uh as f64).min(1.0);
        let (ow, oh) = (((uw as f64 * k).round() as u32).max(1), ((uh as f64 * k).round() as u32).max(1));
        let mut vp = Processor::new(d, &f, ow, oh)?;
        let desc = D3D11_TEXTURE2D_DESC {
            Width: ow,
            Height: oh,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
            ..Default::default()
        };
        let mut out = None;
        d.d3d.CreateTexture2D(&desc, None, Some(&mut out))?;
        let out = out.unwrap();
        vp.blt(d, &pool, f.crop, &out, ow, oh, full_rect(ow, oh), f.rotation)?;
        let bmp = read_back(d, &out, ow, oh)?;
        tm("read back");
        Ok((bmp, uw, uh, f.duration, f.fps))
    }
}

/// Copies a BGRA texture of the video device into a WIC bitmap (opaque: alpha set to 255).
pub unsafe fn read_back(d: &VDev, tex: &ID3D11Texture2D, w: u32, h: u32) -> Result<IWICBitmap> {
    unsafe {
        let desc = D3D11_TEXTURE2D_DESC {
            Width: w,
            Height: h,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_STAGING,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            ..Default::default()
        };
        let mut st = None;
        d.d3d.CreateTexture2D(&desc, None, Some(&mut st))?;
        let st = st.unwrap();
        // straight from the mapped copy into the bitmap's own memory (no second full-size buffer on the way)
        let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let bmp = wic.CreateBitmap(w, h, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad)?;
        {
            let lock = bmp.Lock(&WICRect { X: 0, Y: 0, Width: w as i32, Height: h as i32 }, (WICBitmapLockWrite.0) as u32)?;
            let stride = lock.GetStride()? as usize;
            let mut size = 0u32;
            let mut dst: *mut u8 = std::ptr::null_mut();
            lock.GetDataPointer(&mut size, &mut dst)?;
            let _g = d.lock();
            d.ctx.CopyResource(&st, tex);
            let mut m = D3D11_MAPPED_SUBRESOURCE::default();
            d.ctx.Map(&st, 0, D3D11_MAP_READ, 0, Some(&mut m))?;
            for y in 0..h as usize {
                let src = std::slice::from_raw_parts((m.pData as *const u8).add(y * m.RowPitch as usize), (w * 4) as usize);
                let row = std::slice::from_raw_parts_mut(dst.add(y * stride), (w * 4) as usize);
                row.copy_from_slice(src);
                for a in row.iter_mut().skip(3).step_by(4) {
                    *a = 255;
                }
            }
            d.ctx.Unmap(&st, 0);
        }
        Ok(bmp)
    }
}

/// Media Foundation's stream index -> the file's own stream identifier (for MP4: the track id), in index order.
pub fn stream_ids(reader: &IMFSourceReader) -> Vec<u32> {
    unsafe {
        let mut p: *mut core::ffi::c_void = std::ptr::null_mut();
        if reader.GetServiceForStream(MF_SOURCE_READER_MEDIASOURCE.0 as u32, &GUID::zeroed(), &IMFMediaSource::IID, &mut p).is_err() || p.is_null() {
            return Vec::new();
        }
        let src = IMFMediaSource::from_raw(p);
        let Ok(pd) = src.CreatePresentationDescriptor() else { return Vec::new() };
        let n = pd.GetStreamDescriptorCount().unwrap_or(0);
        let mut out = Vec::new();
        for i in 0..n {
            let mut sel = BOOL(0);
            let mut sd = None;
            if pd.GetStreamDescriptorByIndex(i, &mut sel, &mut sd).is_ok() {
                out.push(sd.and_then(|s| s.GetStreamIdentifier().ok()).unwrap_or(u32::MAX));
            } else {
                out.push(u32::MAX);
            }
        }
        out
    }
}

/// The MP4 track behind Media Foundation stream `idx` of `reader` (None: not an MP4/MOV, or no match). Media
/// Foundation's stream order and identifiers don't always follow the file (Windows 10: the reader's index 0 can be the
/// sound of a file whose first track is the picture), so a track is matched by kind first: the only track of that kind,
/// else the same place among the streams of that kind.
pub fn track_of(path: &std::path::Path, reader: &IMFSourceReader, idx: u32) -> Option<crate::mp4::Track> {
    let tracks = crate::mp4::tracks(path);
    let kind_of = |i: u32| -> Option<GUID> { unsafe { reader.GetNativeMediaType(i, 0).ok().and_then(|t| t.GetGUID(&MF_MT_MAJOR_TYPE).ok()) } };
    let k = kind_of(idx)?;
    let want: &[u8; 4] = if k == MFMediaType_Video { b"vide" } else if k == MFMediaType_Audio { b"soun" } else { return None };
    let same: Vec<&crate::mp4::Track> = tracks.iter().filter(|t| &t.kind == want).collect();
    if same.len() == 1 {
        return Some(same[0].clone());
    }
    let ids = stream_ids(reader);
    if let Some(t) = ids.get(idx as usize).and_then(|id| same.iter().find(|t| t.id == *id)) {
        return Some((*t).clone());
    }
    let nth = (0..idx).filter(|&i| kind_of(i) == Some(k)).count();
    same.get(nth).map(|t| (*t).clone())
}

/// Seconds taken off Windows' time stamps of a file that isn't an MP4/MOV: an MPEG stream's start (0 for the rest).
pub fn base_shift(path: &std::path::Path) -> f64 {
    crate::mpeg::info(path).map(|i| i.base).unwrap_or(0.0)
}

/// The first video stream's index.
pub fn first_video_index(reader: &IMFSourceReader) -> Option<u32> {
    unsafe {
        for i in 0..64u32 {
            let Ok(t) = reader.GetNativeMediaType(i, 0) else { break };
            if t.GetGUID(&MF_MT_MAJOR_TYPE).ok() == Some(MFMediaType_Video) {
                return Some(i);
            }
        }
        None
    }
}

/// How long the file plays (s): its sound's edit (a loop of the sound has every sample), else its picture's, else
/// what Media Foundation says.
pub fn play_span(path: &std::path::Path, mf_dur: f64) -> f64 {
    // MPEG streams: from their own time stamps (Windows' length can be a second short)
    if let Some(i) = crate::mpeg::info(path) {
        return i.len;
    }
    let t = crate::mp4::tracks(path);
    let snd = t.iter().filter(|t| t.is_sound()).filter_map(|t| t.span()).fold(0.0f64, f64::max);
    let vid = t.iter().filter(|t| t.is_video()).filter_map(|t| t.span()).fold(0.0f64, f64::max);
    // the sound's length (loops then hold every sample: a picture track is often a frame longer), unless the pictures
    // go on clearly longer (a recording whose microphone stopped early): then theirs, or the end of the video could
    // never be reached (audit item 7)
    if snd > 0.0 && vid <= snd + 0.25 {
        return snd;
    }
    if vid > 0.0 { vid } else if snd > 0.0 { snd } else { mf_dur }
}

/// Diagnostic (`--probe-frames <file> [from]`): every picture's time and the brightness of its top-left corner (the
/// test clips flash a white square there exactly at 0, 2, 4... s), to check which picture a time stamp is.
pub fn probe_frames(path: &std::path::Path, from: f64, count: usize) -> Vec<(f64, f32)> {
    let mut out = Vec::new();
    let Some(d) = dev() else { return out };
    unsafe {
        let Ok(mut r) = VideoReader::open(path, d) else { return out };
        if from > 0.0 {
            let _ = r.seek(from);
        }
        let f = r.fmt.clone();
        let Ok(pool) = make_pool_texture(d, &f) else { return out };
        let Ok(mut vp) = Processor::new(d, &f, 64, 64) else { return out };
        let desc = D3D11_TEXTURE2D_DESC { Width: 64, Height: 64, MipLevels: 1, ArraySize: 1, Format: DXGI_FORMAT_B8G8R8A8_UNORM, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, Usage: D3D11_USAGE_DEFAULT, BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32, ..Default::default() };
        let mut tex = None;
        if d.d3d.CreateTexture2D(&desc, None, Some(&mut tex)).is_err() {
            return out;
        }
        let tex = tex.unwrap();
        for _ in 0..count {
            let Ok(Some((t, s))) = r.read() else { break };
            if copy_sample(d, &s, &pool, &f).is_err() {
                break;
            }
            // the top-left 1/8 x 1/8 of the picture
            let cw = f.crop.right - f.crop.left;
            let ch = f.crop.bottom - f.crop.top;
            let src = RECT { left: f.crop.left, top: f.crop.top, right: f.crop.left + cw / 12, bottom: f.crop.top + ch / 8 };
            if vp.blt(d, &pool, src, &tex, 64, 64, full_rect(64, 64), 0).is_err() {
                break;
            }
            let Ok(b) = read_back(d, &tex, 64, 64) else { break };
            let mut px = vec![0u8; 64 * 64 * 4];
            let _ = b.CopyPixels(std::ptr::null(), 256, &mut px);
            let luma: f32 = px.chunks(4).map(|p| (p[0] as f32 + p[1] as f32 + p[2] as f32) / 3.0).sum::<f32>() / 4096.0;
            out.push((t, luma));
        }
    }
    out
}

/// The first picture stream's coding by name (the Info pane's "Video format" for files that aren't MP4/MOV inside:
/// MKV, WebM, AVI, WMV, MPEG...). Opens its own reader: call it off the window's thread.
pub fn video_format(path: &std::path::Path) -> Option<String> {
    unsafe {
        let mut attrs = None;
        MFCreateAttributes(&mut attrs, 1).ok()?;
        let r = MFCreateSourceReaderFromURL(&HSTRING::from(path.as_os_str()), attrs.as_ref()).ok()?;
        for i in 0..64u32 {
            let Ok(t) = r.GetNativeMediaType(i, 0) else { break };
            if t.GetGUID(&MF_MT_MAJOR_TYPE).ok() != Some(MFMediaType_Video) {
                continue;
            }
            let sub = t.GetGUID(&MF_MT_SUBTYPE).ok()?;
            let named = [
                (MFVideoFormat_H264, "H.264"),
                (MFVideoFormat_H264_ES, "H.264"),
                (MFVideoFormat_HEVC, "HEVC"),
                (MFVideoFormat_HEVC_ES, "HEVC"),
                (MFVideoFormat_VP90, "VP9"),
                (MFVideoFormat_VP80, "VP8"),
                (MFVideoFormat_AV1, "AV1"),
                (MFVideoFormat_MPEG2, "MPEG-2"),
                (MFVideoFormat_MPG1, "MPEG-1"),
                (MFVideoFormat_MP4V, "MPEG-4"),
                (MFVideoFormat_M4S2, "MPEG-4"),
                (MFVideoFormat_MP43, "MPEG-4"),
                (MFVideoFormat_WMV1, "Windows Media Video"),
                (MFVideoFormat_WMV2, "Windows Media Video"),
                (MFVideoFormat_WMV3, "Windows Media Video"),
                (MFVideoFormat_WVC1, "VC-1"),
                (MFVideoFormat_MJPG, "Motion JPEG"),
            ];
            if let Some((_, n)) = named.iter().find(|(g, _)| *g == sub) {
                return Some((*n).to_string());
            }
            // anything else: its four-letter code (the subtype GUID's first four bytes)
            let cc: String = sub.data1.to_le_bytes().iter().map(|&b| if b.is_ascii_graphic() { b as char } else { ' ' }).collect();
            return Some(cc.trim().to_string()).filter(|s| !s.is_empty());
        }
        None
    }
}

/// The sound streams' indexes of a file (Media Foundation's order).
pub fn sound_stream_indexes(path: &std::path::Path) -> Vec<u32> {
    let mut out = Vec::new();
    unsafe {
        let mut attrs = None;
        if MFCreateAttributes(&mut attrs, 1).is_err() {
            return out;
        }
        let Ok(r) = MFCreateSourceReaderFromURL(&HSTRING::from(path.as_os_str()), attrs.as_ref()) else { return out };
        for i in 0..64u32 {
            let Ok(t) = r.GetNativeMediaType(i, 0) else { break };
            if t.GetGUID(&MF_MT_MAJOR_TYPE).ok() == Some(MFMediaType_Audio) {
                out.push(i);
            }
        }
    }
    out
}

/// Windows has an HEVC decoder (Microsoft's HEVC Video Extensions or a graphics driver's): asked once, then cached.
/// The "Can't play" card names the extension only when there is none (1.x's HEVC note; phase 5).
pub fn hevc_decoder() -> bool {
    static HAS: OnceLock<bool> = OnceLock::new();
    *HAS.get_or_init(|| unsafe {
        let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
        startup();
        let input = MFT_REGISTER_TYPE_INFO { guidMajorType: MFMediaType_Video, guidSubtype: MFVideoFormat_HEVC };
        let mut list: *mut Option<IMFActivate> = std::ptr::null_mut();
        let mut n = 0u32;
        let ok = MFTEnumEx(MFT_CATEGORY_VIDEO_DECODER, MFT_ENUM_FLAG_SYNCMFT | MFT_ENUM_FLAG_ASYNCMFT | MFT_ENUM_FLAG_HARDWARE | MFT_ENUM_FLAG_LOCALMFT | MFT_ENUM_FLAG_SORTANDFILTER, Some(&input), None, &mut list, &mut n).is_ok();
        if !list.is_null() {
            for i in 0..n as usize {
                drop(std::ptr::read(list.add(i)));
            }
            windows::Win32::System::Com::CoTaskMemFree(Some(list as *const _));
        }
        util::log(&format!("mf: HEVC decoders: {n}"));
        ok && n > 0
    })
}
