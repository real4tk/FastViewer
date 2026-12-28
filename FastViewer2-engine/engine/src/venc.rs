// The H.264 encoder: Media Foundation's sink writer with the graphics card's encoder (NVENC / AMF / Quick Sync
// through their Media Foundation transforms) and Microsoft's own software encoder as the fallback. Pictures arrive
// as NV12 textures on the video device (from the video processor) and never touch main memory with a hardware
// encoder. It writes a picture-only .mp4 into a temporary file; mux.rs then builds the real file from its samples
// (index first, the sound beside it, exact times, joined to copied parts).
use crate::mf::VDev;
use std::path::{Path, PathBuf};
use windows::{
    Win32::{Graphics::Direct3D11::*, Media::MediaFoundation::*},
    core::*,
};

#[derive(Clone, Debug)]
pub struct EncSpec {
    pub w: u32,
    pub h: u32,
    pub fps: (u32, u32),
    /// Bits a second (the mean).
    pub bitrate: u32,
    /// Baseline profile (CAVLC, no B-frames): for pictures that are joined to a copied part.
    pub baseline: bool,
    /// HEVC instead of H.264 (no B-frames): for pictures that are joined to a copied HEVC part. `ten`: 10-bit
    /// pictures (P010 textures, Main 10).
    pub hevc: bool,
    pub ten: bool,
    pub hardware: bool,
    /// Pictures between key frames (0 = two seconds).
    pub gop: u32,
    /// MF's colour numbers of the pictures handed in (0 = not said).
    pub primaries: u32,
    pub transfer: u32,
    pub matrix: u32,
    pub range: u32,
}

pub struct Encoder {
    writer: IMFSinkWriter,
    stream: u32,
    alloc: IMFVideoSampleAllocatorEx,
    pub path: PathBuf,
    pub frames: u64,
    pub spec: EncSpec,
}
unsafe impl Send for Encoder {}

fn pack(a: u32, b: u32) -> u64 {
    ((a as u64) << 32) | b as u64
}

fn plain(e: &Error, what: &str) -> String {
    let c = e.code().0 as u32;
    let why = match c {
        0x80070070 | 0x80070027 => "the disk is full",
        0x80070005 => "Windows won't allow writing there",
        0xC00D36B4 | 0xC00D5212 | 0xC00D6D60 | 0xC00D36B2 => "this PC's video encoder refuses this picture size or frame rate",
        0x887A0005 | 0x887A0006 | 0x887A0007 => "the graphics card stopped (driver restart?)",
        _ => "Windows' encoder failed",
    };
    format!("{what}: {why} [0x{c:08X} {}]", e.message())
}

/// Does this PC have an HEVC encoder (the graphics card's, or one installed in Windows)?
pub fn has_hevc_encoder() -> bool {
    static HAS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *HAS.get_or_init(|| unsafe {
        if crate::mf::startup().is_err() {
            return false;
        }
        let out = MFT_REGISTER_TYPE_INFO { guidMajorType: MFMediaType_Video, guidSubtype: MFVideoFormat_HEVC };
        let mut list: *mut Option<IMFActivate> = std::ptr::null_mut();
        let mut n = 0u32;
        let flags = MFT_ENUM_FLAG(MFT_ENUM_FLAG_HARDWARE.0 | MFT_ENUM_FLAG_SYNCMFT.0 | MFT_ENUM_FLAG_ASYNCMFT.0 | MFT_ENUM_FLAG_SORTANDFILTER.0);
        if MFTEnumEx(MFT_CATEGORY_VIDEO_ENCODER, flags, None, Some(&out), &mut list, &mut n).is_err() {
            return false;
        }
        for i in 0..n as usize {
            drop(std::ptr::read(list.add(i)));
        }
        if !list.is_null() {
            windows::Win32::System::Com::CoTaskMemFree(Some(list as *const core::ffi::c_void));
        }
        n > 0
    })
}

impl Encoder {
    pub fn new(dev: &VDev, path: &Path, spec: &EncSpec) -> std::result::Result<Encoder, String> {
        let made: Result<Encoder> = (|| unsafe {
            let mut attrs = None;
            MFCreateAttributes(&mut attrs, 6)?;
            let attrs = attrs.unwrap();
            attrs.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, spec.hardware as u32)?;
            attrs.SetUINT32(&MF_SINK_WRITER_DISABLE_THROTTLING, 1)?;
            attrs.SetUnknown(&MF_SINK_WRITER_D3D_MANAGER, &dev.mgr)?;
            attrs.SetGUID(&MF_TRANSCODE_CONTAINERTYPE, &MFTranscodeContainerType_MPEG4)?;
            let _ = std::fs::remove_file(path);
            let writer = MFCreateSinkWriterFromURL(&HSTRING::from(path.as_os_str()), None, &attrs)?;

            let out = MFCreateMediaType()?;
            out.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            out.SetGUID(&MF_MT_SUBTYPE, if spec.hevc { &MFVideoFormat_HEVC } else { &MFVideoFormat_H264 })?;
            out.SetUINT32(&MF_MT_AVG_BITRATE, spec.bitrate)?;
            out.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
            out.SetUINT64(&MF_MT_FRAME_SIZE, pack(spec.w, spec.h))?;
            out.SetUINT64(&MF_MT_FRAME_RATE, pack(spec.fps.0, spec.fps.1))?;
            out.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack(1, 1))?;
            // (HEVC: 1 = Main, 2 = Main 10)
            out.SetUINT32(&MF_MT_MPEG2_PROFILE, if spec.hevc { if spec.ten { 2 } else { 1 } } else if spec.baseline { eAVEncH264VProfile_Base.0 as u32 } else { eAVEncH264VProfile_High.0 as u32 })?;
            let colour = |t: &IMFMediaType| -> Result<()> {
                if spec.primaries != 0 {
                    t.SetUINT32(&MF_MT_VIDEO_PRIMARIES, spec.primaries)?;
                }
                if spec.transfer != 0 {
                    t.SetUINT32(&MF_MT_TRANSFER_FUNCTION, spec.transfer)?;
                }
                if spec.matrix != 0 {
                    t.SetUINT32(&MF_MT_YUV_MATRIX, spec.matrix)?;
                }
                if spec.range != 0 {
                    t.SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, spec.range)?;
                }
                Ok(())
            };
            colour(&out)?;
            let stream = writer.AddStream(&out)?;

            let inp = MFCreateMediaType()?;
            inp.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            inp.SetGUID(&MF_MT_SUBTYPE, if spec.ten { &MFVideoFormat_P010 } else { &MFVideoFormat_NV12 })?;
            inp.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
            inp.SetUINT64(&MF_MT_FRAME_SIZE, pack(spec.w, spec.h))?;
            inp.SetUINT64(&MF_MT_FRAME_RATE, pack(spec.fps.0, spec.fps.1))?;
            inp.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack(1, 1))?;
            inp.SetUINT32(&MF_MT_DEFAULT_STRIDE, if spec.ten { spec.w * 2 } else { spec.w })?;
            inp.SetUINT32(&MF_MT_ALL_SAMPLES_INDEPENDENT, 1)?;
            // (no colour description on the input: with one, the sink writer puts a converter in between that changes
            // the picture (measured: brightness shifted by 4 levels, 28 dB). The pictures are already what the output says.)

            // the encoder's own settings
            let mut ep = None;
            MFCreateAttributes(&mut ep, 8)?;
            let ep = ep.unwrap();
            let gop = if spec.gop > 0 { spec.gop } else { ((spec.fps.0 as f64 / spec.fps.1.max(1) as f64) * 2.0).round().max(1.0) as u32 };
            ep.SetUINT32(&CODECAPI_AVEncMPVGOPSize, gop)?;
            ep.SetUINT32(&CODECAPI_AVEncCommonMeanBitRate, spec.bitrate)?;
            if spec.hevc {
                ep.SetUINT32(&CODECAPI_AVEncMPVDefaultBPictureCount, 0)?;
                ep.SetUINT32(&CODECAPI_AVEncCommonRateControlMode, eAVEncCommonRateControlMode_CBR.0 as u32)?;
            } else if spec.baseline {
                ep.SetUINT32(&CODECAPI_AVEncMPVDefaultBPictureCount, 0)?;
                ep.SetUINT32(&CODECAPI_AVEncH264CABACEnable, 0)?;
                ep.SetUINT32(&CODECAPI_AVEncCommonRateControlMode, eAVEncCommonRateControlMode_CBR.0 as u32)?;
            } else {
                ep.SetUINT32(&CODECAPI_AVEncCommonRateControlMode, eAVEncCommonRateControlMode_PeakConstrainedVBR.0 as u32)?;
                ep.SetUINT32(&CODECAPI_AVEncCommonMaxBitRate, (spec.bitrate as u64 * 3 / 2).min(u32::MAX as u64) as u32)?;
                ep.SetUINT32(&CODECAPI_AVEncCommonQualityVsSpeed, 70)?;
            }
            writer.SetInputMediaType(stream, &inp, &ep)?;
            writer.BeginWriting()?;

            let mut raw: *mut core::ffi::c_void = std::ptr::null_mut();
            MFCreateVideoSampleAllocatorEx(&IMFVideoSampleAllocatorEx::IID, &mut raw)?;
            let alloc = IMFVideoSampleAllocatorEx::from_raw(raw);
            alloc.SetDirectXManager(&dev.mgr)?;
            let mut aa = None;
            MFCreateAttributes(&mut aa, 2)?;
            let aa = aa.unwrap();
            aa.SetUINT32(&MF_SA_D3D11_BINDFLAGS, (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32)?;
            aa.SetUINT32(&MF_SA_D3D11_USAGE, D3D11_USAGE_DEFAULT.0 as u32)?;
            alloc.InitializeSampleAllocatorEx(2, 32, &aa, &inp)?;
            Ok(Encoder { writer, stream, alloc, path: path.to_path_buf(), frames: 0, spec: spec.clone() })
        })();
        made.map_err(|e| plain(&e, "The video encoder couldn't start"))
    }

    /// The encoders in the chain, as Windows names them ("NVIDIA H.264 Encoder MFT", "H264 Encoder MFT"...).
    pub fn name(&self) -> String {
        unsafe {
            let Ok(ex) = self.writer.cast::<IMFSinkWriterEx>() else { return String::new() };
            for i in 0..8u32 {
                let mut cat = GUID::zeroed();
                let mut tr = None;
                if ex.GetTransformForStream(self.stream, i, Some(&mut cat), &mut tr).is_err() {
                    break;
                }
                if cat != MFT_CATEGORY_VIDEO_ENCODER {
                    continue;
                }
                let Some(tr) = tr else { continue };
                let hw = tr.GetAttributes().ok().map(|a| a.GetItemType(&MFT_ENUM_HARDWARE_URL_Attribute).is_ok() || a.GetUINT32(&MF_TRANSFORM_ASYNC).unwrap_or(0) == 1).unwrap_or(false);
                let mut name = String::new();
                if let Ok(a) = tr.GetAttributes() {
                    let mut buf = [0u16; 256];
                    let mut len = 0u32;
                    if a.GetString(&MFT_FRIENDLY_NAME_Attribute, &mut buf, Some(&mut len)).is_ok() {
                        name = String::from_utf16_lossy(&buf[..len as usize]);
                    }
                }
                if name.is_empty() {
                    name = if hw { "the graphics card's encoder".into() } else { "Windows' own encoder".into() };
                }
                return format!("{name}{}", if hw { " (graphics card)" } else { " (processor)" });
            }
            String::new()
        }
    }

    /// A free NV12 texture (inside a sample) to draw the next picture into. Waits while the encoder still holds
    /// them all.
    pub fn target(&mut self) -> std::result::Result<(IMFSample, ID3D11Texture2D), String> {
        unsafe {
            let t0 = std::time::Instant::now();
            loop {
                match self.alloc.AllocateSample() {
                    Ok(s) => {
                        let tex = crate::mf::sample_texture(&s).ok_or("the encoder's picture buffer isn't on the graphics card")?;
                        return Ok((s, tex.0));
                    }
                    Err(e) if e.code().0 as u32 == 0xC00D4A3E && t0.elapsed().as_secs() < 20 => std::thread::sleep(std::time::Duration::from_micros(300)),
                    Err(e) => return Err(plain(&e, "The video encoder ran out of picture buffers")),
                }
            }
        }
    }

    /// Hands a picture over: its time and length in 100 ns units.
    pub fn write(&mut self, s: &IMFSample, time: i64, dur: i64) -> std::result::Result<(), String> {
        unsafe {
            let r: Result<()> = (|| {
                // a buffer fresh from the allocator says it is empty: the picture drawn into it is its whole length
                if let Ok(b) = s.GetBufferByIndex(0) {
                    if b.GetCurrentLength().unwrap_or(0) == 0 {
                        if let Ok(len) = b.cast::<IMF2DBuffer>().and_then(|b2| b2.GetContiguousLength()) {
                            let _ = b.SetCurrentLength(len);
                        }
                    }
                }
                s.SetSampleTime(time)?;
                if dur > 0 {
                    s.SetSampleDuration(dur)?;
                }
                if self.frames == 0 {
                    s.SetUINT32(&MFSampleExtension_Discontinuity, 1)?;
                }
                self.writer.WriteSample(self.stream, s)
            })();
            self.frames += 1;
            r.map_err(|e| plain(&e, "Encoding the video failed"))
        }
    }

    pub fn finish(self) -> std::result::Result<PathBuf, String> {
        unsafe {
            let r = self.writer.Finalize();
            let _ = self.alloc.UninitializeSampleAllocator();
            r.map_err(|e| plain(&e, "Finishing the video failed"))?;
        }
        Ok(self.path.clone())
    }

    /// Gives up: the writer is let go and the temporary file removed.
    pub fn abandon(self) {
        let p = self.path.clone();
        unsafe {
            let _ = self.alloc.UninitializeSampleAllocator();
        }
        drop(self);
        let _ = std::fs::remove_file(p);
    }
}
