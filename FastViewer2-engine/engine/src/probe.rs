// What the trim bar needs to know about a file before it offers anything: how long, what picture, which sound
// tracks (Game / Mic), and where a cut costs nothing (key frames).
use crate::audio;
use crate::mp4;
use std::path::Path;

#[derive(Clone, Debug, Default)]
pub struct VideoFacts {
    /// The picture as shown (the file's own turn applied).
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    /// "avc1", "hvc1", ... ("" when the file isn't an MP4/MOV inside).
    pub codec: String,
    /// The file's own turn, clockwise.
    pub rotation: u32,
    /// Bits a second the picture takes.
    pub bitrate: f64,
    pub hdr: bool,
    /// Times (seconds) of the key frames: a clip that starts on one is copied without encoding anything.
    pub key_times: Vec<f64>,
    /// Pictures stored out of order (B-frames).
    pub reordered: bool,
}

#[derive(Clone, Debug, Default)]
pub struct SoundFacts {
    pub tracks: usize,
    /// The sources a user can set a volume for ("Game", "Mic", or "Track n"), in the order `Sound::Sources` takes.
    pub names: Vec<String>,
    /// The file has a ready mix of its sources (Medal).
    pub has_mix: bool,
    /// How loud each source is inside that mix.
    pub mix_gains: Vec<f64>,
    pub how: String,
}

#[derive(Clone, Debug, Default)]
pub struct Info {
    pub seconds: f64,
    pub bytes: u64,
    pub video: Option<VideoFacts>,
    pub sound: SoundFacts,
    /// Save clip can copy this file's pictures (MP4/MOV inside, not made of pieces).
    pub can_copy: bool,
    /// A clip may start anywhere without encoding everything (H.264); else only on `key_times`.
    pub cut_anywhere: bool,
    /// Already H.264 + AAC in an MP4: a compatible copy is a plain copy.
    pub compatible: bool,
    /// A song whose parts can stay what it is: "mp3", "flac" or "wav" (see `result_ext`).
    pub song: Option<&'static str>,
}

/// Reads the facts. `listen`: also work out what the sound tracks are (0.1-0.3 s for a clip with several).
pub fn probe(path: &Path, listen: bool) -> Result<Info, crate::Error> {
    inner(path, listen).map_err(crate::Error::from_text)
}

fn inner(path: &Path, listen: bool) -> Result<Info, String> {
    crate::mf::startup()?;
    let mut info = Info { bytes: std::fs::metadata(path).map_err(|e| crate::plain_io("The file can't be read", &e))?.len(), ..Default::default() };
    let movie = if mp4::looks_like_mp4(path) { mp4::open(path).ok() } else { None };
    match &movie {
        Some(m) if !m.fragmented => {
            info.seconds = m.seconds();
            if let Some(v) = m.video() {
                let rot = v.rotation();
                let (w, h) = if rot % 180 == 90 { (v.height as u32, v.width as u32) } else { (v.width as u32, v.height as u32) };
                let mut keys: Vec<f64> = v.samples.iter().enumerate().filter(|(_, s)| s.sync).map(|(i, _)| v.pts(i)).collect();
                keys.sort_by(|a, b| a.partial_cmp(b).unwrap());
                info.video = Some(VideoFacts { width: w, height: h, fps: v.fps(), codec: v.codec_str(), rotation: rot, bitrate: v.bytes() as f64 * 8.0 / v.span().max(0.1), hdr: v.transfer == 16 || v.transfer == 18, key_times: keys, reordered: v.reordered() });
                info.can_copy = v.entries.len() == 1;
                // (HEVC: the start is encoded anew as HEVC when this PC has an HEVC encoder; else everything as H.264)
                info.cut_anywhere = info.can_copy && (&v.codec == b"avc1" || &v.codec == b"avc3" || ((&v.codec == b"hvc1" || &v.codec == b"hev1") && crate::venc::has_hevc_encoder()));
            } else {
                info.can_copy = !m.sounds().is_empty();
                info.cut_anywhere = info.can_copy;
            }
            info.compatible = crate::clip::already_compatible(m);
        }
        _ => {
            // not an MP4 inside (MKV, WebM, MP3...) or made of pieces: what Windows says
            use windows::Win32::Media::MediaFoundation::*;
            use windows::core::HSTRING;
            unsafe {
                let r = MFCreateSourceReaderFromURL(&HSTRING::from(path.as_os_str()), None).map_err(|e| crate::mf::plain_open(&e, "The file can't be opened"))?;
                info.seconds = crate::mf::reader_duration(&r);
                if let Ok(t) = r.GetNativeMediaType(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32, 0) {
                    let size = t.GetUINT64(&MF_MT_FRAME_SIZE).unwrap_or(0);
                    let rate = t.GetUINT64(&MF_MT_FRAME_RATE).unwrap_or(0);
                    let rot = t.GetUINT32(&MF_MT_VIDEO_ROTATION).unwrap_or(0) % 360;
                    let (mut w, mut h) = ((size >> 32) as u32, size as u32);
                    if rot % 180 == 90 {
                        std::mem::swap(&mut w, &mut h);
                    }
                    let fps = if rate as u32 > 0 { (rate >> 32) as f64 / (rate as u32) as f64 } else { 0.0 };
                    info.video = Some(VideoFacts { width: w, height: h, fps, rotation: rot, bitrate: if info.seconds > 0.0 { info.bytes as f64 * 8.0 / info.seconds } else { 0.0 }, ..Default::default() });
                }
            }
            if info.video.is_none() {
                if let Some(k) = crate::song::kind(path) {
                    info.song = Some(k.ext());
                    info.can_copy = true;
                    info.cut_anywhere = true;
                    if k == crate::song::Kind::Flac {
                        // (Windows gives a FLAC's length in whole seconds: the file's own count is exact)
                        use std::io::Read;
                        let mut head = Vec::new();
                        if let Ok(f) = std::fs::File::open(path) {
                            let _ = f.take(1 << 20).read_to_end(&mut head);
                        }
                        if let Some(s) = crate::flac::length(&head) {
                            info.seconds = s;
                        }
                    }
                }
            }
        }
    }
    let usable = movie.as_ref().filter(|m| !m.fragmented);
    if listen {
        let s = audio::sound_info(path, usable);
        info.sound = SoundFacts { tracks: s.tracks, names: s.names.clone(), has_mix: s.mix.is_some(), mix_gains: s.mix_gains.clone(), how: s.how.clone() };
    } else if let Some(m) = usable {
        info.sound.tracks = m.sounds().len();
    }
    Ok(info)
}
