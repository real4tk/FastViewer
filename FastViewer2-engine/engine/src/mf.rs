// Media Foundation and the video device (adapted from FastViewer 2.0's player, app\src\mf.rs and tonemap.rs).
//
// One Direct3D 11 device: Media Foundation decodes into it (hardware, through a DXGI device manager), the GPU video
// processor crops, scales, turns and converts each decoded picture (NV12 for the encoder, BGRA for GIF frames), and
// the hardware H.264 encoder reads the result straight from the card. Nothing is shown and no sound device is
// opened anywhere in this crate.
use std::path::Path;
use std::sync::{Mutex, OnceLock};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::{
            Direct3D::{Fxc::*, *},
            Direct3D11::*,
            Dxgi::{Common::*, *},
        },
        Media::MediaFoundation::*,
        System::Com::{StructuredStorage::PROPVARIANT, *},
    },
    core::*,
};

static STARTED: Mutex<bool> = Mutex::new(false);

/// Media Foundation (and COM on this thread) for this process. Every entry point calls it; cheap after the first.
pub fn startup() -> std::result::Result<(), String> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    let mut g = STARTED.lock().unwrap_or_else(|e| e.into_inner());
    if !*g {
        unsafe { MFStartup(MF_VERSION, MFSTARTUP_FULL) }.map_err(|e| format!("Windows' video tools (Media Foundation) couldn't start [{e:?}]"))?;
        *g = true;
    }
    Ok(())
}

/// Before the process ends (after every job is done): Media Foundation lets go.
pub fn shutdown() {
    let mut g = STARTED.lock().unwrap_or_else(|e| e.into_inner());
    if *g {
        unsafe {
            let _ = MFShutdown();
        }
        *g = false;
    }
}

pub struct VDev {
    pub d3d: ID3D11Device,
    pub ctx: ID3D11DeviceContext,
    pub vdev: ID3D11VideoDevice,
    pub vctx: ID3D11VideoContext1,
    pub mgr: IMFDXGIDeviceManager,
    pub dxgi: IDXGIDevice,
    mt: ID3D11Multithread,
    /// The HDR shaders made on this device (another device can't use them).
    hdr: OnceLock<Option<Shaders>>,
    pub name: String,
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
    pub fn lock(&self) -> DevLock<'_> {
        unsafe { self.mt.Enter() };
        DevLock(&self.mt)
    }
    /// D3D frees released objects only at the next flush (a hardware decoder or encoder is tens of MB of driver
    /// memory): after a job.
    pub fn flush(&self) {
        let _g = self.lock();
        unsafe {
            self.ctx.Flush();
            if let Ok(d3) = self.dxgi.cast::<IDXGIDevice3>() {
                d3.Trim();
            }
        }
    }
}

/// The device jobs use now. After the graphics card was lost (a driver update or crash) the next job gets a new one; each
/// is kept for the life of the process (a job still running on an old one only fails). Until 28 Dec 2026 the first one
/// was kept for good, and every later job failed until FastViewer was started again (second code review, O1).
static DEV: Mutex<Option<&'static VDev>> = Mutex::new(None);
struct Shared(ID3D11Device);
unsafe impl Send for Shared {}
static SHARED: Mutex<Option<Shared>> = Mutex::new(None);

/// The app's own Direct3D device (made with video support) can be used instead of a second one: call before a job (again
/// when the app made a new one). Optional.
pub fn share_device(d: &ID3D11Device) {
    *SHARED.lock().unwrap() = Some(Shared(d.clone()));
}

/// The video device; None when this PC has no graphics card path for video (then the jobs that need pictures fail
/// with a plain message).
pub fn dev() -> Option<&'static VDev> {
    let works = |d: &ID3D11Device| unsafe { d.GetDeviceRemovedReason().is_ok() };
    let shared = SHARED.lock().unwrap().as_ref().map(|s| s.0.clone()).filter(|d| works(d));
    let mut g = DEV.lock().unwrap();
    if let Some(d) = *g {
        if works(&d.d3d) && shared.as_ref().is_none_or(|s| s.as_raw() == d.d3d.as_raw()) {
            return Some(d);
        }
    }
    if startup().is_err() {
        return None;
    }
    let made = unsafe {
        match shared {
            Some(s) => finish_dev(s).or_else(|_| make_dev()),
            None => make_dev(),
        }
    };
    *g = made.ok().map(|d| &*Box::leak(Box::new(d)));
    *g
}

unsafe fn make_dev() -> Result<VDev> {
    unsafe {
        let mut d3d = None;
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
            Some(&[D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0]),
            D3D11_SDK_VERSION,
            Some(&mut d3d),
            None,
            None,
        )?;
        finish_dev(d3d.unwrap())
    }
}

unsafe fn finish_dev(d3d: ID3D11Device) -> Result<VDev> {
    unsafe {
        let ctx = d3d.GetImmediateContext()?;
        let mt: ID3D11Multithread = d3d.cast()?;
        let _ = mt.SetMultithreadProtected(true);
        let vdev: ID3D11VideoDevice = d3d.cast()?;
        let vctx: ID3D11VideoContext1 = ctx.cast()?;
        let mut token = 0u32;
        let mut mgr = None;
        MFCreateDXGIDeviceManager(&mut token, &mut mgr)?;
        let mgr = mgr.unwrap();
        mgr.ResetDevice(&d3d, token)?;
        let dxgi: IDXGIDevice = d3d.cast()?;
        let name = dxgi
            .GetAdapter()
            .ok()
            .and_then(|a| a.GetDesc().ok())
            .map(|d| String::from_utf16_lossy(&d.Description).trim_end_matches('\0').to_string())
            .unwrap_or_default();
        Ok(VDev { d3d, ctx, vdev, vctx, mgr, dxgi, mt, name, hdr: OnceLock::new() })
    }
}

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
    /// The picture inside it.
    pub crop: RECT,
    pub par: (u32, u32),
    /// The file's own turn, degrees clockwise.
    pub rotation: u32,
    pub fps: f64,
    pub fps_ratio: (u32, u32),
    pub color: DXGI_COLOR_SPACE_TYPE,
    pub hdr: bool,
    pub hdr_color: Option<DXGI_COLOR_SPACE_TYPE>,
    pub max_cll: u32,
    pub max_fall: u32,
    pub max_master: u32,
    pub duration: f64,
    /// As the file states them (0 = not said): MF's own numbers.
    pub matrix: u32,
    pub range: u32,
    pub primaries: u32,
    pub transfer: u32,
    /// H.264, HEVC, ... as Media Foundation names the stream.
    pub codec: GUID,
}

impl Format {
    /// The picture's size as stored (the visible part).
    pub fn stored(&self) -> (u32, u32) {
        ((self.crop.right - self.crop.left).max(1) as u32, (self.crop.bottom - self.crop.top).max(1) as u32)
    }
    /// The picture as it should look: pixel shape applied, the file's own turn applied.
    pub fn upright(&self) -> (u32, u32) {
        let (w, h) = self.stored();
        let w = if self.par.0 > 0 && self.par.1 > 0 && self.par.0 != self.par.1 { (w as f64 * self.par.0 as f64 / self.par.1 as f64).round() as u32 } else { w };
        if self.rotation % 180 == 90 { (h, w) } else { (w, h) }
    }
}

pub struct VideoReader {
    pub reader: IMFSourceReader,
    pub fmt: Format,
    /// Seconds taken off Media Foundation's times (the MP4 edit list it gets wrong).
    pub shift: f64,
    pub hardware: bool,
}
unsafe impl Send for VideoReader {}

const VIDEO: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;

fn ratio(t: &IMFMediaType, g: &GUID) -> Option<(u32, u32)> {
    unsafe { t.GetUINT64(g).ok().map(|v| ((v >> 32) as u32, v as u32)) }
}

pub fn reader_duration(r: &IMFSourceReader) -> f64 {
    unsafe {
        r.GetPresentationAttribute(MF_SOURCE_READER_MEDIASOURCE.0 as u32, &MF_PD_DURATION)
            .ok()
            .and_then(|v| u64::try_from(&v).ok())
            .map(|v| v as f64 / 1e7)
            .unwrap_or(0.0)
    }
}

/// H.264 4:4:4 and 4:2:2 (profiles 44, 122, 244): Windows' decoder takes them and never gives a picture nor an error; the
/// job waited for ever and the window couldn't close (second code review, Q1). The player has the same check.
const NOT_DECODABLE: HRESULT = MF_E_TOPO_CODEC_NOT_FOUND;

/// The H.264 profile of a stream (0 = not H.264, or not said): the MP4's own avcC, else the sequence header Windows passes
/// on (MKV, TS, AVI), else its profile field. As the player's own (mf.rs `h264_profile`).
fn h264_profile(t: &IMFMediaType, path: &Path, track: Option<&crate::mp4::Track>) -> u32 {
    if let Some(a) = track.and_then(|t| t.entries.first()).and_then(|e| crate::mp4::entry_child(e, b"vide", b"avcC")) {
        return a.get(1).copied().unwrap_or(0) as u32;
    }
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

/// Why a file wouldn't open, in plain words.
pub fn plain_open(e: &Error, what: &str) -> String {
    let c = e.code().0 as u32;
    let why = match c {
        0xC00D36C4 => "Windows can't read this kind of file".to_string(), // MF_E_UNSUPPORTED_BYTESTREAM_TYPE
        0xC00D5212 => "Windows has no decoder for it (for HEVC videos, install \"HEVC Video Extensions\" from the Microsoft Store)".to_string(), // MF_E_TOPO_CODEC_NOT_FOUND
        0xC00D36B4 => "Windows has no decoder for it (for HEVC videos, install \"HEVC Video Extensions\" from the Microsoft Store)".to_string(), // MF_E_INVALIDMEDIATYPE
        0x80070002 | 0x80070003 => "the file isn't there anymore".to_string(),
        0x80070020 => "another app is using the file".to_string(),
        0x80070005 => "Windows won't allow reading it".to_string(),
        0xC00D36E6 | 0xC00D3E85 => "the file is damaged or incomplete".to_string(),
        _ => "Windows couldn't read it".to_string(),
    };
    format!("{what}: {why} [0x{c:08X} {}]", e.message())
}

impl VideoReader {
    /// Opens the file's first video stream. With `dev`: decoding on the graphics card into NV12 (or 10-bit P010 for
    /// HDR). `track` is the picture's track when the file is an MP4/MOV (its edit list and colour description).
    pub fn open(path: &Path, dev: &VDev, track: Option<&crate::mp4::Track>) -> std::result::Result<VideoReader, String> {
        unsafe {
            let url = HSTRING::from(path.as_os_str());
            let hdr = track.map(|t| t.transfer == 16 || t.transfer == 18).unwrap_or(false);
            let order = if hdr { [(Sub::P010, false), (Sub::Nv12, false), (Sub::Bgra, true)] } else { [(Sub::Nv12, false), (Sub::P010, false), (Sub::Bgra, true)] };
            let mut last = String::from("no decoder for this picture");
            for (sub, advanced) in order {
                let made: Result<VideoReader> = (|| {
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
                    reader.SetStreamSelection(VIDEO, true)?;
                    let native = reader.GetNativeMediaType(VIDEO, 0)?;
                    if matches!(h264_profile(&native, path, track), 44 | 122 | 244) {
                        return Err(Error::from(NOT_DECODABLE));
                    }
                    let mt = MFCreateMediaType()?;
                    mt.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
                    mt.SetGUID(&MF_MT_SUBTYPE, &match sub {
                        Sub::Nv12 => MFVideoFormat_NV12,
                        Sub::P010 => MFVideoFormat_P010,
                        Sub::Bgra => MFVideoFormat_ARGB32,
                    })?;
                    if let Err(e) = reader.SetCurrentMediaType(VIDEO, None, &mt) {
                        if sub != Sub::Bgra {
                            return Err(e);
                        }
                        mt.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
                        reader.SetCurrentMediaType(VIDEO, None, &mt)?;
                    }
                    let cur = reader.GetCurrentMediaType(VIDEO)?;
                    let mut fmt = describe(&cur, &native, sub, reader_duration(&reader));
                    if let Some(t) = track {
                        let f = t.fps();
                        if f > 1.0 {
                            fmt.fps = f;
                        }
                        if !fmt.hdr && fmt.sub != Sub::Bgra {
                            match t.transfer {
                                18 => (fmt.hdr, fmt.hdr_color) = (true, Some(DXGI_COLOR_SPACE_YCBCR_STUDIO_GHLG_TOPLEFT_P2020)),
                                16 => (fmt.hdr, fmt.hdr_color) = (true, Some(DXGI_COLOR_SPACE_YCBCR_STUDIO_G2084_LEFT_P2020)),
                                _ => {}
                            }
                        }
                    }
                    let shift = track.map(|t| t.mf_shift()).unwrap_or(0.0);
                    Ok(VideoReader { reader, fmt, shift, hardware: !advanced })
                })();
                match made {
                    Ok(r) => return Ok(r),
                    Err(e) => {
                        last = plain_open(&e, "The video can't be opened");
                        // no picture at all, or the file itself can't be read: no point in trying other formats
                        let c = e.code().0 as u32;
                        if c == 0xC00D36B3 || c == 0xC00D36C4 || c == 0x80070002 || c == 0x80070020 || e.code() == NOT_DECODABLE {
                            if c == 0xC00D36B3 {
                                last = "This file has no picture (it is sound only)".into();
                            }
                            break;
                        }
                    }
                }
            }
            Err(last)
        }
    }

    pub fn refresh(&mut self) {
        unsafe {
            if let (Ok(cur), Ok(native)) = (self.reader.GetCurrentMediaType(VIDEO), self.reader.GetNativeMediaType(VIDEO, 0)) {
                let keep = self.fmt.clone();
                self.fmt = describe(&cur, &native, keep.sub, keep.duration);
                self.fmt.fps = keep.fps;
                if keep.hdr {
                    self.fmt.hdr = true;
                    self.fmt.hdr_color = keep.hdr_color;
                }
            }
        }
    }

    /// Jumps: the decoder starts at the key frame at or before `secs` (true time).
    pub fn seek(&self, secs: f64) -> Result<()> {
        unsafe {
            let pv = PROPVARIANT::from(((secs + self.shift).max(0.0) * 1e7) as i64);
            self.reader.SetCurrentPosition(&GUID::zeroed(), &pv)
        }
    }

    /// The next picture: (true time in seconds, length in seconds or 0, sample); None at the end.
    pub fn read(&mut self) -> Result<Option<(f64, f64, IMFSample)>> {
        unsafe {
            loop {
                let mut flags = 0u32;
                let mut ts = 0i64;
                let mut sample = None;
                self.reader.ReadSample(VIDEO, 0, None, Some(&mut flags), Some(&mut ts), Some(&mut sample))?;
                if flags & MF_SOURCE_READERF_ERROR.0 as u32 != 0 {
                    return Err(Error::new(E_FAIL, "the reader reported an error"));
                }
                if flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32 != 0 {
                    self.refresh();
                }
                if let Some(s) = sample {
                    let d = s.GetSampleDuration().unwrap_or(0);
                    return Ok(Some((ts as f64 / 1e7 - self.shift, d as f64 / 1e7, s)));
                }
                if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                    return Ok(None);
                }
            }
        }
    }
}

fn describe(cur: &IMFMediaType, native: &IMFMediaType, sub: Sub, duration: f64) -> Format {
    unsafe {
        let (tw, th) = ratio(cur, &MF_MT_FRAME_SIZE).unwrap_or((0, 0));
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
        let par = ratio(native, &MF_MT_PIXEL_ASPECT_RATIO).unwrap_or((1, 1));
        let rotation = cur.GetUINT32(&MF_MT_VIDEO_ROTATION).or_else(|_| native.GetUINT32(&MF_MT_VIDEO_ROTATION)).unwrap_or(0) % 360;
        let rotation = if sub == Sub::Bgra { 0 } else { rotation }; // (advanced processing already turned the picture)
        let fps_ratio = ratio(native, &MF_MT_FRAME_RATE).filter(|f| f.1 > 0 && f.0 > 0).unwrap_or((30, 1));
        let fps = fps_ratio.0 as f64 / fps_ratio.1 as f64;
        let matrix = native.GetUINT32(&MF_MT_YUV_MATRIX).unwrap_or(0);
        let range = native.GetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE).unwrap_or(0);
        let tf = native.GetUINT32(&MF_MT_TRANSFER_FUNCTION).unwrap_or(0);
        let primaries = native.GetUINT32(&MF_MT_VIDEO_PRIMARIES).unwrap_or(0);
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
        let hdr = tf == MFVideoTransFunc_2084.0 as u32 || tf == MFVideoTransFunc_HLG.0 as u32;
        let wide = primaries == MFVideoPrimaries_BT2020.0 as u32 || matrix == MFVideoTransferMatrix_BT2020_10.0 as u32 || matrix == MFVideoTransferMatrix_BT2020_12.0 as u32;
        let hdr_color = match sub {
            Sub::Bgra => None,
            _ if tf == MFVideoTransFunc_2084.0 as u32 => Some(DXGI_COLOR_SPACE_YCBCR_STUDIO_G2084_LEFT_P2020),
            _ if tf == MFVideoTransFunc_HLG.0 as u32 => Some(DXGI_COLOR_SPACE_YCBCR_STUDIO_GHLG_TOPLEFT_P2020),
            _ if wide => Some(DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P2020),
            _ => None,
        };
        let lum = |g: &GUID| native.GetUINT32(g).or_else(|_| cur.GetUINT32(g)).unwrap_or(0);
        let (max_cll, max_fall, max_master) = (lum(&MF_MT_MAX_LUMINANCE_LEVEL), lum(&MF_MT_MAX_FRAME_AVERAGE_LUMINANCE_LEVEL), lum(&MF_MT_MAX_MASTERING_LUMINANCE));
        let codec = native.GetGUID(&MF_MT_SUBTYPE).unwrap_or_default();
        Format { sub, tex_w: tw, tex_h: th, crop, par, rotation, fps, fps_ratio, color, hdr, hdr_color, max_cll, max_fall, max_master, duration, matrix, range, primaries, transfer: tf, codec }
    }
}

pub unsafe fn make_texture(d: &VDev, w: u32, h: u32, fmt: DXGI_FORMAT, bind: u32) -> Result<ID3D11Texture2D> {
    unsafe {
        let desc = D3D11_TEXTURE2D_DESC { Width: w, Height: h, MipLevels: 1, ArraySize: 1, Format: fmt, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, Usage: D3D11_USAGE_DEFAULT, BindFlags: bind, ..Default::default() };
        let mut t = None;
        d.d3d.CreateTexture2D(&desc, None, Some(&mut t))?;
        Ok(t.unwrap())
    }
}

/// A texture of our own holding one decoded picture (the decoder's surfaces are array slices and go back at once).
pub unsafe fn make_pool_texture(d: &VDev, f: &Format) -> Result<ID3D11Texture2D> {
    unsafe {
        let mut last = Error::empty();
        let hdr_binds = [(D3D11_BIND_DECODER.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32, D3D11_BIND_SHADER_RESOURCE.0 as u32, D3D11_BIND_DECODER.0 as u32, 0];
        let sdr_binds = [D3D11_BIND_DECODER.0 as u32, D3D11_BIND_SHADER_RESOURCE.0 as u32, 0, 0];
        for bind in if f.hdr && f.sub != Sub::Bgra { hdr_binds } else { sdr_binds } {
            match make_texture(d, f.tex_w, f.tex_h, f.sub.dxgi(), bind | if f.sub == Sub::Bgra { D3D11_BIND_RENDER_TARGET.0 as u32 } else { 0 }) {
                Ok(t) => return Ok(t),
                Err(e) => last = e,
            }
        }
        Err(last)
    }
}

/// The texture (and array slice) behind a sample, when it lives on the card.
pub unsafe fn sample_texture(s: &IMFSample) -> Option<(ID3D11Texture2D, u32)> {
    unsafe {
        let buf = s.GetBufferByIndex(0).ok()?;
        let db = buf.cast::<IMFDXGIBuffer>().ok()?;
        let mut p: *mut core::ffi::c_void = std::ptr::null_mut();
        db.GetResource(&ID3D11Texture2D::IID, &mut p).ok()?;
        if p.is_null() {
            return None;
        }
        Some((ID3D11Texture2D::from_raw(p), db.GetSubresourceIndex().ok()?))
    }
}

/// Copies a decoded sample into `dst` (a pool texture). Software decoders hand out memory: it is uploaded.
pub unsafe fn copy_sample(d: &VDev, s: &IMFSample, dst: &ID3D11Texture2D, f: &Format) -> Result<()> {
    unsafe {
        if let Some((src, sub)) = sample_texture(s) {
            let mut sd = D3D11_TEXTURE2D_DESC::default();
            src.GetDesc(&mut sd);
            let _g = d.lock();
            if sd.Width == f.tex_w && sd.Height == f.tex_h {
                d.ctx.CopySubresourceRegion(dst, 0, 0, 0, 0, &src, sub, None);
            } else {
                let b = D3D11_BOX { left: 0, top: 0, front: 0, right: f.tex_w.min(sd.Width), bottom: f.tex_h.min(sd.Height), back: 1 };
                d.ctx.CopySubresourceRegion(dst, 0, 0, 0, 0, &src, sub, Some(&b));
            }
            return Ok(());
        }
        let buf = s.GetBufferByIndex(0)?;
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

/// The GPU video processor for one stream format: crops, scales, turns and converts a decoded picture.
pub struct Processor {
    pub en: ID3D11VideoProcessorEnumerator,
    pub vp: ID3D11VideoProcessor,
    views_in: Vec<(usize, ID3D11VideoProcessorInputView)>,
    views_out: Vec<(usize, ID3D11VideoProcessorOutputView)>,
    tone: Option<Tone>,
    tex: (u32, u32),
    /// The HDR picture was turned into SDR ("driver" or "shader"), or wasn't HDR ("").
    pub toned: &'static str,
}
unsafe impl Send for Processor {}

impl Processor {
    /// `out`: the colour space written (BT.709 studio-range YCbCr for the encoder, full-range RGB for GIF frames, or
    /// the stream's own to pass the picture through unchanged).
    pub fn new(d: &VDev, f: &Format, out_w: u32, out_h: u32, out: DXGI_COLOR_SPACE_TYPE, out_fmt: DXGI_FORMAT) -> Result<Processor> {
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
            let mut color = f.color;
            let mut tone = None;
            let mut toned = "";
            if f.hdr_color == Some(out) {
                // the picture goes through in its own (HDR) colours: nothing to turn into anything
                color = out;
            } else if let Some(hc) = f.hdr_color {
                let in_fmt = if f.sub == Sub::P010 { DXGI_FORMAT_P010 } else { DXGI_FORMAT_NV12 };
                let ok = en.cast::<ID3D11VideoProcessorEnumerator1>().ok().and_then(|e1| e1.CheckVideoProcessorFormatConversion(in_fmt, hc, out_fmt, out).ok()).map(|b| b.as_bool()).unwrap_or(false);
                if !ok && f.hdr {
                    let hlg = hc == DXGI_COLOR_SPACE_YCBCR_STUDIO_GHLG_TOPLEFT_P2020;
                    tone = Tone::new(d, f, hlg);
                    if tone.is_some() {
                        color = DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709;
                        toned = "shader";
                    }
                }
                if ok {
                    color = hc;
                    if f.hdr {
                        toned = "driver";
                        if let Ok(c2) = d.vctx.cast::<ID3D11VideoContext2>() {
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
            d.vctx.VideoProcessorSetOutputColorSpace1(&vp, out);
            d.vctx.VideoProcessorSetStreamFrameFormat(&vp, 0, D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE);
            d.vctx.VideoProcessorSetStreamAutoProcessingMode(&vp, 0, false);
            let black = D3D11_VIDEO_COLOR { Anonymous: D3D11_VIDEO_COLOR_0 { RGBA: D3D11_VIDEO_COLOR_RGBA { R: 0.0, G: 0.0, B: 0.0, A: 1.0 } } };
            d.vctx.VideoProcessorSetOutputBackgroundColor(&vp, false, &black);
            Ok(Processor { en, vp, views_in: Vec::new(), views_out: Vec::new(), tone, tex: (f.tex_w, f.tex_h), toned })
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
            if self.views_out.len() > 40 {
                self.views_out.remove(0);
            }
            self.views_out.push((key, v.clone()));
            Ok(v)
        }
    }

    /// Draws the part `src_rect` of `src` into the whole of `dst` (out_w x out_h), turned `rot` degrees clockwise.
    pub fn blt(&mut self, d: &VDev, src: &ID3D11Texture2D, src_rect: RECT, dst: &ID3D11Texture2D, out_w: u32, out_h: u32, rot: u32) -> Result<()> {
        unsafe {
            let (tw, th) = self.tex;
            let toned = match self.tone.as_mut() {
                Some(t) => {
                    if t.run(d, src, tw, th) {
                        Some(t.out.clone())
                    } else {
                        None
                    }
                }
                None => None,
            };
            let vin = self.view_in(d, toned.as_ref().unwrap_or(src))?;
            let vout = self.view_out(d, dst)?;
            let _g = d.lock();
            let target = RECT { left: 0, top: 0, right: out_w as i32, bottom: out_h as i32 };
            d.vctx.VideoProcessorSetOutputTargetRect(&self.vp, true, Some(&target));
            d.vctx.VideoProcessorSetStreamSourceRect(&self.vp, 0, true, Some(&src_rect));
            d.vctx.VideoProcessorSetStreamDestRect(&self.vp, 0, true, Some(&target));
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

/// Reads a BGRA texture back as pixels (0xAARRGGBB little-endian = B, G, R, A bytes), rows top first, alpha 255.
pub struct ReadBack {
    st: ID3D11Texture2D,
    w: u32,
    h: u32,
}

impl ReadBack {
    pub fn new(d: &VDev, w: u32, h: u32) -> Result<ReadBack> {
        unsafe {
            let desc = D3D11_TEXTURE2D_DESC { Width: w, Height: h, MipLevels: 1, ArraySize: 1, Format: DXGI_FORMAT_B8G8R8A8_UNORM, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, Usage: D3D11_USAGE_STAGING, CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32, ..Default::default() };
            let mut st = None;
            d.d3d.CreateTexture2D(&desc, None, Some(&mut st))?;
            Ok(ReadBack { st: st.unwrap(), w, h })
        }
    }
    pub fn read(&self, d: &VDev, tex: &ID3D11Texture2D, out: &mut Vec<u32>) -> Result<()> {
        unsafe {
            out.resize((self.w * self.h) as usize, 0);
            let _g = d.lock();
            d.ctx.CopyResource(&self.st, tex);
            let mut m = D3D11_MAPPED_SUBRESOURCE::default();
            d.ctx.Map(&self.st, 0, D3D11_MAP_READ, 0, Some(&mut m))?;
            for y in 0..self.h as usize {
                let src = std::slice::from_raw_parts((m.pData as *const u8).add(y * m.RowPitch as usize) as *const u32, self.w as usize);
                let row = &mut out[y * self.w as usize..(y + 1) * self.w as usize];
                for (o, s) in row.iter_mut().zip(src) {
                    *o = *s | 0xFF00_0000;
                }
            }
            d.ctx.Unmap(&self.st, 0);
            Ok(())
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// HDR to SDR on the video device, for drivers whose video processor can't do it (FastViewer 2.0's tonemap.rs): a
// shader reads the decoded 10-bit picture's planes, turns BT.2020 YCbCr into light (PQ: absolute nits; HLG through a
// 1000-nit display's OOTF), maps BT.2020 colours to BT.709, keeps everything up to 0.75 of SDR white (203 nits) as
// it is with a smooth roll-off above (to the file's MaxCLL), and writes sRGB BGRA.
const HLSL: &str = r#"
Texture2D<float> Y : register(t0);
Texture2D<float2> UV : register(t1);
SamplerState S : register(s0);
cbuffer C : register(b0) { float hlg; float peak; float bits8; float pad; };
struct V { float4 p : SV_Position; float2 t : TEXCOORD; };
V vs(uint id : SV_VertexID) {
    V o;
    float2 t = float2((id << 1) & 2, id & 2);
    o.t = t;
    o.p = float4(t * float2(2, -2) + float2(-1, 1), 0, 1);
    return o;
}
float3 pq_nits(float3 e) {
    const float m1 = 0.1593017578125, m2 = 78.84375, c1 = 0.8359375, c2 = 18.8515625, c3 = 18.6875;
    float3 p = pow(max(e, 0), 1.0 / m2);
    return 10000.0 * pow(max(p - c1, 0) / (c2 - c3 * p), 1.0 / m1);
}
float3 hlg_nits(float3 e) {
    const float a = 0.17883277, b = 0.28466892, c = 0.55991073;
    float3 l = e <= 0.5 ? e * e / 3.0 : (exp((e - c) / a) + b) / 12.0;
    float ys = dot(l, float3(0.2627, 0.6780, 0.0593));
    return 1000.0 * l * pow(max(ys, 1e-6), 0.2);
}
float roll(float L, float W) {
    const float k = 0.75, m = 1.0 - k;
    if (L <= k) return L;
    float t = (L - k) / m;
    float T = max((W - k) / m, 1e-3);
    return k + m * min(t * (1.0 + t / (T * T)) / (1.0 + t), 1.0);
}
float4 ps(V i) : SV_Target {
    float y = Y.Sample(S, i.t);
    float2 uv = UV.Sample(S, i.t);
    float s = bits8 > 0.5 ? 1.0 : 65535.0 / 65472.0;
    y = (y * s - 16.0 / 255.0) * (255.0 / 219.0);
    uv = (uv * s - 128.0 / 255.0) * (255.0 / 224.0);
    float3 e = saturate(float3(y + 1.4746 * uv.y, y - 0.16455 * uv.x - 0.57135 * uv.y, y + 1.8814 * uv.x));
    float3 n = hlg > 0.5 ? hlg_nits(e) : pq_nits(e);
    float3x3 M = { 1.6605, -0.5876, -0.0728, -0.1246, 1.1329, -0.0083, -0.0182, -0.1006, 1.1187 };
    float3 x = max(mul(M, n) / 203.0, 0);
    float L = dot(x, float3(0.2126, 0.7152, 0.0722));
    if (L > 0) x *= roll(L, max(peak / 203.0, 1.0)) / L;
    x = saturate(x);
    float3 o = x <= 0.0031308 ? 12.92 * x : 1.055 * pow(x, 1.0 / 2.4) - 0.055;
    return float4(o, 1);
}
"#;

fn compile(entry: &str, target: &str) -> Option<Vec<u8>> {
    unsafe {
        let mut code = None;
        let e = std::ffi::CString::new(entry).ok()?;
        let t = std::ffi::CString::new(target).ok()?;
        D3DCompile(HLSL.as_ptr() as *const _, HLSL.len(), PCSTR::null(), None, None, PCSTR(e.as_ptr() as *const u8), PCSTR(t.as_ptr() as *const u8), D3DCOMPILE_OPTIMIZATION_LEVEL3, 0, &mut code, None).ok()?;
        let b = code?;
        Some(std::slice::from_raw_parts(b.GetBufferPointer() as *const u8, b.GetBufferSize()).to_vec())
    }
}

struct Shaders {
    vs: ID3D11VertexShader,
    ps: ID3D11PixelShader,
    samp: ID3D11SamplerState,
}
unsafe impl Send for Shaders {}
unsafe impl Sync for Shaders {}

fn shaders(d: &VDev) -> Option<&Shaders> {
    d.hdr.get_or_init(|| unsafe {
        let (v, p) = (compile("vs", "vs_4_0")?, compile("ps", "ps_4_0")?);
        let mut vs = None;
        let mut ps = None;
        d.d3d.CreateVertexShader(&v, None, Some(&mut vs)).ok()?;
        d.d3d.CreatePixelShader(&p, None, Some(&mut ps)).ok()?;
        let sd = D3D11_SAMPLER_DESC { Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR, AddressU: D3D11_TEXTURE_ADDRESS_CLAMP, AddressV: D3D11_TEXTURE_ADDRESS_CLAMP, AddressW: D3D11_TEXTURE_ADDRESS_CLAMP, MaxLOD: f32::MAX, ..Default::default() };
        let mut samp = None;
        d.d3d.CreateSamplerState(&sd, Some(&mut samp)).ok()?;
        Some(Shaders { vs: vs?, ps: ps?, samp: samp? })
    })
    .as_ref()
}

pub struct Tone {
    own: ID3DDeviceContextState,
    pub out: ID3D11Texture2D,
    rtv: ID3D11RenderTargetView,
    cb: ID3D11Buffer,
    views: Vec<(usize, ID3D11ShaderResourceView, ID3D11ShaderResourceView)>,
    bits8: bool,
}
unsafe impl Send for Tone {}

/// A drawing state of its own for `Tone::run`. The window draws with the same device on another thread: a clip it left
/// set cut parts out of the picture, and what is set here would reach its drawing (found with the crop panel's shader,
/// 27 Dec 2026).
fn own_state(d: &VDev) -> Option<ID3DDeviceContextState> {
    unsafe {
        let d1: ID3D11Device1 = d.d3d.cast().ok()?;
        let mut st = None;
        d1.CreateDeviceContextState(0, &[d.d3d.GetFeatureLevel()], D3D11_SDK_VERSION, &ID3D11Device::IID, None, Some(&mut st)).ok()?;
        st
    }
}

impl Tone {
    pub fn new(d: &VDev, f: &Format, hlg: bool) -> Option<Tone> {
        if f.sub == Sub::Bgra {
            return None;
        }
        shaders(d)?;
        unsafe {
            let out = make_texture(d, f.tex_w, f.tex_h, DXGI_FORMAT_B8G8R8A8_UNORM, (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32).ok()?;
            let mut rtv = None;
            d.d3d.CreateRenderTargetView(&out, None, Some(&mut rtv)).ok()?;
            let peak = if f.max_cll > 0 { f.max_cll as f32 } else { 1000.0 };
            let data: [f32; 4] = [if hlg { 1.0 } else { 0.0 }, peak, if f.sub == Sub::Nv12 { 1.0 } else { 0.0 }, 0.0];
            let bd = D3D11_BUFFER_DESC { ByteWidth: 16, Usage: D3D11_USAGE_IMMUTABLE, BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32, ..Default::default() };
            let init = D3D11_SUBRESOURCE_DATA { pSysMem: data.as_ptr() as *const _, ..Default::default() };
            let mut cb = None;
            d.d3d.CreateBuffer(&bd, Some(&init), Some(&mut cb)).ok()?;
            Some(Tone { own: own_state(d)?, out, rtv: rtv?, cb: cb?, views: Vec::new(), bits8: f.sub == Sub::Nv12 })
        }
    }

    fn views(&mut self, d: &VDev, src: &ID3D11Texture2D) -> Option<(ID3D11ShaderResourceView, ID3D11ShaderResourceView)> {
        let key = src.as_raw() as usize;
        if let Some((_, a, b)) = self.views.iter().find(|(k, ..)| *k == key) {
            return Some((a.clone(), b.clone()));
        }
        unsafe {
            let (fy, fuv) = if self.bits8 { (DXGI_FORMAT_R8_UNORM, DXGI_FORMAT_R8G8_UNORM) } else { (DXGI_FORMAT_R16_UNORM, DXGI_FORMAT_R16G16_UNORM) };
            let mk = |fmt: DXGI_FORMAT| -> Option<ID3D11ShaderResourceView> {
                let sd = D3D11_SHADER_RESOURCE_VIEW_DESC { Format: fmt, ViewDimension: D3D_SRV_DIMENSION_TEXTURE2D, Anonymous: D3D11_SHADER_RESOURCE_VIEW_DESC_0 { Texture2D: D3D11_TEX2D_SRV { MostDetailedMip: 0, MipLevels: 1 } } };
                let mut v = None;
                d.d3d.CreateShaderResourceView(src, Some(&sd), Some(&mut v)).ok()?;
                v
            };
            let (a, b) = (mk(fy)?, mk(fuv)?);
            self.views.push((key, a.clone(), b.clone()));
            Some((a, b))
        }
    }

    pub fn run(&mut self, d: &VDev, src: &ID3D11Texture2D, w: u32, h: u32) -> bool {
        let Some(sh) = shaders(d) else { return false };
        let Some((vy, vuv)) = self.views(d, src) else { return false };
        unsafe {
            let _g = d.lock();
            let c = &d.ctx;
            let Ok(c1) = c.cast::<ID3D11DeviceContext1>() else { return false };
            let mut theirs = None;
            c1.SwapDeviceContextState(&self.own, Some(&mut theirs));
            c.OMSetRenderTargets(Some(&[Some(self.rtv.clone())]), None);
            c.RSSetViewports(Some(&[D3D11_VIEWPORT { TopLeftX: 0.0, TopLeftY: 0.0, Width: w as f32, Height: h as f32, MinDepth: 0.0, MaxDepth: 1.0 }]));
            c.IASetInputLayout(None);
            c.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            c.VSSetShader(&sh.vs, None);
            c.PSSetShader(&sh.ps, None);
            c.PSSetShaderResources(0, Some(&[Some(vy), Some(vuv)]));
            c.PSSetSamplers(0, Some(&[Some(sh.samp.clone())]));
            c.PSSetConstantBuffers(0, Some(&[Some(self.cb.clone())]));
            c.Draw(3, 0);
            c.PSSetShaderResources(0, Some(&[None, None]));
            c.OMSetRenderTargets(None, None);
            c1.SwapDeviceContextState(theirs.as_ref(), None);
        }
        true
    }
}

#[cfg(test)]
mod own_state_tests {
    use super::*;

    /// The window's clip must not cut the toned picture, and its own drawing state must be as it was after.
    #[test]
    fn hdr_step_leaves_the_windows_drawing_state_alone() {
        let Some(d) = dev() else { println!("no graphics card: nothing tested"); return };
        let (w, h) = (64u32, 48u32);
        unsafe {
            let mk = |fmt: DXGI_FORMAT, bind: u32, px: Option<&[u8]>, pitch: u32| {
                let desc = D3D11_TEXTURE2D_DESC { Width: w, Height: h, MipLevels: 1, ArraySize: 1, Format: fmt, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, Usage: D3D11_USAGE_DEFAULT, BindFlags: bind, ..Default::default() };
                let init = px.map(|p| D3D11_SUBRESOURCE_DATA { pSysMem: p.as_ptr() as *const _, SysMemPitch: pitch, SysMemSlicePitch: 0 });
                let mut t = None;
                d.d3d.CreateTexture2D(&desc, init.as_ref().map(|i| i as *const _), Some(&mut t)).unwrap();
                t.unwrap()
            };
            // a grey 8-bit picture: luma 126, no colour
            let nv = vec![126u8; (w * h) as usize].into_iter().chain(vec![128u8; (w * h / 2) as usize]).collect::<Vec<u8>>();
            let src = mk(DXGI_FORMAT_NV12, D3D11_BIND_SHADER_RESOURCE.0 as u32, Some(&nv), w);
            let other = mk(DXGI_FORMAT_B8G8R8A8_UNORM, D3D11_BIND_RENDER_TARGET.0 as u32, None, 0);
            let f = Format { sub: Sub::Nv12, tex_w: w, tex_h: h, crop: RECT { left: 0, top: 0, right: w as i32, bottom: h as i32 }, par: (1, 1), rotation: 0, fps: 30.0, fps_ratio: (30, 1), color: DXGI_COLOR_SPACE_TYPE(0), hdr: true, hdr_color: None, max_cll: 0, max_fall: 0, max_master: 0, duration: 1.0, matrix: 0, range: 0, primaries: 0, transfer: 0, codec: GUID::zeroed() };
            let mut tone = Tone::new(d, &f, false).unwrap();
            d.ctx.ClearRenderTargetView(&tone.rtv, &[0.0, 0.0, 1.0, 1.0]);
            let mut rt = None;
            d.d3d.CreateRenderTargetView(&other, None, Some(&mut rt)).unwrap();
            let rt = rt.unwrap();
            // the window's state: a clip of 10 x 10
            let mut rs = None;
            d.d3d.CreateRasterizerState(&D3D11_RASTERIZER_DESC { FillMode: D3D11_FILL_SOLID, CullMode: D3D11_CULL_NONE, ScissorEnable: true.into(), DepthClipEnable: true.into(), ..Default::default() }, Some(&mut rs)).unwrap();
            d.ctx.RSSetState(rs.as_ref());
            d.ctx.RSSetScissorRects(Some(&[RECT { left: 0, top: 0, right: 10, bottom: 10 }]));
            d.ctx.OMSetRenderTargets(Some(&[Some(rt.clone())]), None);
            assert!(tone.run(d, &src, w, h));
            let desc = D3D11_TEXTURE2D_DESC { Width: w, Height: h, MipLevels: 1, ArraySize: 1, Format: DXGI_FORMAT_B8G8R8A8_UNORM, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, Usage: D3D11_USAGE_STAGING, CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32, ..Default::default() };
            let mut st = None;
            d.d3d.CreateTexture2D(&desc, None, Some(&mut st)).unwrap();
            let st = st.unwrap();
            d.ctx.CopyResource(&st, &tone.out);
            let mut m = D3D11_MAPPED_SUBRESOURCE::default();
            d.ctx.Map(&st, 0, D3D11_MAP_READ, 0, Some(&mut m)).unwrap();
            let mut missing = 0;
            for y in 0..h as usize {
                let row = std::slice::from_raw_parts((m.pData as *const u8).add(y * m.RowPitch as usize) as *const u32, w as usize);
                missing += row.iter().filter(|&&p| p & 0xFF_FFFF == 0x0000FF).count();
            }
            d.ctx.Unmap(&st, 0);
            assert_eq!(missing, 0, "pixels the shader never reached");
            let mut now = [None];
            d.ctx.OMGetRenderTargets(Some(&mut now), None);
            assert_eq!(now[0].as_ref().map(|v| v.as_raw()), Some(rt.as_raw()), "the window's target is no longer set");
            let mut vs = None;
            d.ctx.VSGetShader(&mut vs, None, None);
            assert!(vs.is_none(), "the step's shader is still set for the window's drawing");
        }
    }
}

// ======================== Tests from the second code review (27 Dec 2026) ========================
// RUN ALONE (the device is one per process): build.sh FastViewer2-engine -p fvengine o1_
// Needs the graphics card. Now: the second assert fails (the first device is kept for good).
#[cfg(test)]
mod s10_o1 {
    use super::*;
    #[test]
    fn o1_a_new_device_replaces_the_lost_one() {
        startup().unwrap();
        let a = unsafe { make_dev() }.expect("needs a graphics card");
        let b = unsafe { make_dev() }.expect("needs a graphics card");
        assert_ne!(a.d3d.as_raw(), b.d3d.as_raw());
        share_device(&a.d3d);
        assert_eq!(dev().unwrap().d3d.as_raw(), a.d3d.as_raw(), "the shared one is used");
        // the card was lost, the app made `b` and hands it over
        share_device(&b.d3d);
        assert_eq!(dev().unwrap().d3d.as_raw(), b.d3d.as_raw(), "jobs still go to the lost device");
    }
}

