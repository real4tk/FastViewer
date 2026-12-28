// A part of a song that stays the kind of file it was: MP3 stays MP3 (its frames copied, nothing encoded: mp3.rs),
// FLAC stays FLAC (frames copied, the two at the cut written anew, lossless: flac.rs), WAV stays WAV (its samples
// copied). At another speed or volume a WAV is written as a new 16-bit WAV; an MP3 or FLAC then can't keep its
// format (the caller saves an .m4a instead: `kept_as` says which name the result needs).
use crate::audio::{self, Chain};
use crate::{Outcome, Progress, Sound, VideoJob};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Wav,
    Flac,
    Mp3,
}

impl Kind {
    pub fn ext(&self) -> &'static str {
        match self {
            Kind::Wav => "wav",
            Kind::Flac => "flac",
            Kind::Mp3 => "mp3",
        }
    }
}

fn ext_of(p: &Path) -> String {
    p.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default()
}

/// What kind of song file this is, by what is inside it (None: something else).
pub fn kind(src: &Path) -> Option<Kind> {
    let mut f = std::fs::File::open(src).ok()?;
    let mut head = vec![0u8; 16];
    let n = f.read(&mut head).ok()?;
    head.truncate(n);
    if head.len() >= 12 && &head[0..4] == b"RIFF" && &head[8..12] == b"WAVE" {
        return Some(Kind::Wav);
    }
    let id3 = head.len() >= 3 && &head[0..3] == b"ID3";
    if (head.len() >= 4 && &head[0..4] == b"fLaC") || id3 {
        // (a tag in front: look behind it)
        let mut more = vec![0u8; 4];
        let skip = if id3 && head.len() >= 10 { crate::flac::id3_len(&head[..10]) } else { 0 };
        if f.seek(SeekFrom::Start(skip as u64)).is_ok() && f.read_exact(&mut more).is_ok() && &more == b"fLaC" {
            return Some(Kind::Flac);
        }
    }
    let sync = head.len() >= 2 && head[0] == 0xFF && head[1] & 0xE0 == 0xE0;
    if id3 || sync || ext_of(src) == "mp3" {
        // the start of the file is enough to know
        let mut b = Vec::new();
        f.seek(SeekFrom::Start(0)).ok()?;
        let skip = if id3 && head.len() >= 10 { crate::flac::id3_len(&head[..10]) } else { 0 };
        f.take(skip as u64 + 512 * 1024).read_to_end(&mut b).ok()?;
        if crate::mp3::looks_like(&b) {
            return Some(Kind::Mp3);
        }
    }
    None
}

/// Nothing about the sound is changed: the one track as it is, at its own speed and volume.
pub fn untouched(job: &VideoJob) -> bool {
    let speed = if job.speed > 0.0 { job.speed } else { 1.0 };
    let level = if job.level > 0.0 { job.level } else { 1.0 };
    let whole_volume = match &job.sound {
        Sound::Auto | Sound::Separate => true,
        Sound::Sources(g) => g.first().map(|x| (*x - 1.0).abs() < 0.001).unwrap_or(true),
        Sound::Mute => false,
    };
    (speed - 1.0).abs() < 0.001 && (level - 1.0).abs() < 0.001 && whole_volume
}

/// The kind of file a song's part can be saved as without losing anything ("mp3", "flac", "wav"); None: an .m4a.
pub fn kept_as(job: &VideoJob) -> Option<&'static str> {
    if !matches!(job.goal, crate::Goal::KeepQuality | crate::Goal::Smaller) || matches!(job.sound, Sound::Mute) {
        return None;
    }
    match kind(&job.src)? {
        Kind::Wav => wav_open(&job.src).ok().map(|_| "wav"),
        Kind::Mp3 if untouched(job) => {
            // (an MP3 with a damaged stretch can't be cut on its frames: Windows' decoder and the frame count part ways)
            let b = std::fs::read(&job.src).ok()?;
            crate::mp3::open(&b).ok().filter(|m| !m.damaged).map(|_| "mp3")
        }
        Kind::Flac if untouched(job) => Some("flac"),
        _ => None,
    }
}

fn check(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Relaxed) { Err(crate::CANCELLED.into()) } else { Ok(()) }
}

fn part_of(dst: &Path) -> PathBuf {
    PathBuf::from(format!("{}.fvpart", dst.display()))
}

/// Puts a finished "<dst>.fvpart" in place.
pub fn put_in_place(part: &Path, dst: &Path) -> Result<(), String> {
    crate::put_in_place(part, dst, "The new file can't be saved under that name")
}

fn write_all(dst: &Path, bytes: &[u8]) -> Result<u64, String> {
    let part = part_of(dst);
    std::fs::write(&part, bytes).map_err(|e| {
        let _ = std::fs::remove_file(&part);
        crate::plain_io("The new file can't be written", &e)
    })?;
    put_in_place(&part, dst)?;
    Ok(bytes.len() as u64)
}

/// Saves the part [from, to) of a song in its own format when the job's target is named that way. Ok(None): not a
/// case for this (the caller goes on and encodes an .m4a).
pub fn try_cut(job: &VideoJob, from: f64, to: f64, cancel: &AtomicBool, progress: &mut dyn FnMut(Progress)) -> Result<Option<Outcome>, String> {
    if !matches!(job.goal, crate::Goal::KeepQuality | crate::Goal::Smaller) {
        return Ok(None);
    }
    let want = ext_of(&job.dst);
    if !matches!(want.as_str(), "mp3" | "flac" | "wav") {
        return Ok(None);
    }
    let Some(k) = kind(&job.src) else {
        return Err(format!("Only a part of a .{want} file can be saved as .{want}: name the new file .m4a"));
    };
    if k.ext() != want {
        return Err(format!("The original is {} inside: its part can be saved as .{} or as .m4a, not as .{want}", k.ext().to_uppercase(), k.ext()));
    }
    if matches!(job.sound, Sound::Mute) {
        return Err("There is nothing to save: the sound is switched off".into());
    }
    let started = std::time::Instant::now();
    let step = |f: f64| Progress { fraction: f, step: "Saving the part of the song".into() };
    progress(step(0.0));
    let mut out = Outcome { path: job.dst.clone(), sound_tracks: 1, copied: true, sound_copied: true, ..Default::default() };
    match k {
        Kind::Wav => {
            if untouched(job) {
                let w = wav_open(&job.src).map_err(|e| format!("{e}: name the new file .m4a"))?;
                let (bytes, secs) = wav_copy(&job.src, &w, &job.dst, from, to, cancel, &mut |f| progress(step(f)))?;
                out.bytes = bytes;
                out.seconds = secs;
                out.how = "sound: the WAV's own samples, copied as they are".into();
            } else {
                let (bytes, secs) = wav_new(job, from, to, cancel)?;
                out.bytes = bytes;
                out.seconds = secs;
                out.sound_copied = false;
                out.copied = false;
                out.how = "sound: written anew as a 16-bit WAV (another speed or volume)".into();
            }
        }
        Kind::Flac | Kind::Mp3 => {
            if !untouched(job) {
                return Err(format!("At another speed or volume the song can't stay {}: name the new file .m4a", k.ext().to_uppercase()));
            }
            let b = std::fs::read(&job.src).map_err(|e| crate::plain_io("The original can't be read", &e))?;
            check(cancel)?;
            if k == Kind::Flac {
                let fl = crate::flac::open(&b).map_err(|e| format!("This FLAC file can't be cut as it is ({e}): name the new file .m4a"))?;
                let rate = fl.info.rate as f64;
                let a = (from.max(0.0) * rate).round() as u64;
                let e = if to.is_finite() { (to.max(0.0) * rate).round() as u64 } else { u64::MAX };
                let e = if fl.info.total > 0 { e.min(fl.info.total) } else { e };
                if e <= a {
                    return Err("There is no sound in this part of the song".into());
                }
                let (bytes, st) = crate::flac::cut(&b, a, e, cancel, &mut |f| progress(step(f))).map_err(|e| if e == crate::CANCELLED || e.starts_with("There is") { e } else { format!("This FLAC file can't be cut as it is ({e}): name the new file .m4a") })?;
                check(cancel)?;
                out.bytes = write_all(&job.dst, &bytes)?;
                out.seconds = st.samples as f64 / rate;
                out.how = format!("sound: {} FLAC frames copied as they are, {} at the cut written anew (lossless, on the sample)", st.frames_copied, st.frames_new);
            } else {
                let (bytes, st) = crate::mp3::cut(&b, from, to).map_err(|e| match e.strip_prefix("needs encoding: ") {
                    Some(why) => format!("This MP3 can't be cut as it is ({why}): name the new file .m4a"),
                    None => e,
                })?;
                check(cancel)?;
                out.bytes = write_all(&job.dst, &bytes)?;
                out.seconds = st.seconds;
                out.how = format!("sound: {} MP3 frames copied as they are, nothing encoded (exact in players that play MP3s gaplessly; others start {} frame(s) early)", st.frames, st.lead_frames);
            }
        }
    }
    progress(step(1.0));
    out.took = started.elapsed().as_secs_f64();
    Ok(Some(out))
}

// ------------------------------------------------------------------------------------------------- WAV

pub struct Wav {
    /// The chunks before the samples, as they are (without "fact", which is written anew).
    before: Vec<u8>,
    has_fact: bool,
    data_at: u64,
    data_len: u64,
    /// What follows the samples (tags), as it is.
    after_at: u64,
    after_len: u64,
    pub rate: u32,
    pub block: u32,
}

/// Reads a WAV's layout. Err: not plain samples (a compressed WAV, a file over 4 GB, a damaged one).
pub fn wav_open(src: &Path) -> Result<Wav, String> {
    let mut f = std::fs::File::open(src).map_err(|e| crate::plain_io("The original can't be read", &e))?;
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    let mut head = [0u8; 12];
    f.read_exact(&mut head).map_err(|_| "This WAV file is cut short".to_string())?;
    if &head[0..4] != b"RIFF" || &head[8..12] != b"WAVE" {
        return Err("This isn't a plain WAV file".into());
    }
    let mut w = Wav { before: Vec::new(), has_fact: false, data_at: 0, data_len: 0, after_at: 0, after_len: 0, rate: 0, block: 0 };
    let mut at = 12u64;
    let mut plain = false;
    loop {
        let mut h = [0u8; 8];
        if at + 8 > len || f.seek(SeekFrom::Start(at)).is_err() || f.read_exact(&mut h).is_err() {
            return Err("This WAV file has no samples".into());
        }
        let size = u32::from_le_bytes(h[4..8].try_into().unwrap()) as u64;
        if &h[0..4] == b"data" {
            w.data_at = at + 8;
            w.data_len = size.min(len - (at + 8));
            let end = w.data_at + w.data_len + (w.data_len & 1);
            w.after_at = end.min(len);
            w.after_len = len - w.after_at;
            break;
        }
        if size > 64 * 1024 * 1024 || at + 8 + size > len {
            return Err("This WAV file's layout can't be read".into());
        }
        let mut body = vec![0u8; size as usize];
        f.read_exact(&mut body).map_err(|_| "This WAV file is cut short".to_string())?;
        if &h[0..4] == b"fmt " && body.len() >= 16 {
            let tag = u16::from_le_bytes([body[0], body[1]]);
            w.rate = u32::from_le_bytes(body[4..8].try_into().unwrap());
            w.block = u16::from_le_bytes([body[12], body[13]]) as u32;
            // plain samples: PCM, floats, or the "extensible" form of either
            let sub = if tag == 0xFFFE && body.len() >= 26 { u16::from_le_bytes([body[24], body[25]]) } else { tag };
            plain = sub == 1 || sub == 3;
        }
        if &h[0..4] == b"fact" {
            w.has_fact = true;
        } else {
            w.before.extend_from_slice(&h);
            w.before.extend_from_slice(&body);
            if size & 1 == 1 {
                w.before.push(0);
            }
        }
        at += 8 + size + (size & 1);
    }
    if !plain || w.rate == 0 || w.block == 0 {
        return Err("This WAV file doesn't hold plain samples".into());
    }
    if w.after_len > 256 * 1024 * 1024 {
        return Err("This WAV file's layout can't be read".into());
    }
    Ok(w)
}

fn wav_copy(src: &Path, w: &Wav, dst: &Path, from: f64, to: f64, cancel: &AtomicBool, progress: &mut dyn FnMut(f64)) -> Result<(u64, f64), String> {
    let frames = w.data_len / w.block as u64;
    let a = ((from.max(0.0) * w.rate as f64).round() as u64).min(frames);
    let b = if to.is_finite() { ((to.max(0.0) * w.rate as f64).round() as u64).min(frames) } else { frames };
    if b <= a {
        return Err("There is no sound in this part of the song".into());
    }
    let bytes = (b - a) * w.block as u64;
    let fact = if w.has_fact { 12 } else { 0 };
    let total = 4 + w.before.len() as u64 + fact + 8 + bytes + (bytes & 1) + w.after_len;
    if total > u32::MAX as u64 {
        return Err("This part is over 4 GB: too big for a WAV file".into());
    }
    let part = part_of(dst);
    let r = (|| -> std::io::Result<()> {
        let mut f = std::fs::File::open(src)?;
        let mut o = std::io::BufWriter::with_capacity(1 << 20, std::fs::File::create(&part)?);
        o.write_all(b"RIFF")?;
        o.write_all(&(total as u32).to_le_bytes())?;
        o.write_all(b"WAVE")?;
        o.write_all(&w.before)?;
        if w.has_fact {
            o.write_all(b"fact")?;
            o.write_all(&4u32.to_le_bytes())?;
            o.write_all(&((b - a) as u32).to_le_bytes())?;
        }
        o.write_all(b"data")?;
        o.write_all(&(bytes as u32).to_le_bytes())?;
        f.seek(SeekFrom::Start(w.data_at + a * w.block as u64))?;
        let mut buf = vec![0u8; 1 << 20];
        let mut left = bytes;
        while left > 0 {
            if cancel.load(Ordering::Relaxed) {
                return Err(std::io::Error::other(crate::CANCELLED));
            }
            let n = (left as usize).min(buf.len());
            f.read_exact(&mut buf[..n])?;
            o.write_all(&buf[..n])?;
            left -= n as u64;
            progress(1.0 - left as f64 / bytes as f64);
        }
        if bytes & 1 == 1 {
            o.write_all(&[0])?;
        }
        if w.after_len > 0 {
            f.seek(SeekFrom::Start(w.after_at))?;
            let mut rest = Vec::new();
            f.read_to_end(&mut rest)?;
            o.write_all(&rest)?;
        }
        o.flush()
    })();
    if let Err(e) = r {
        let _ = std::fs::remove_file(&part);
        return Err(if e.to_string() == crate::CANCELLED { crate::CANCELLED.into() } else { crate::plain_io("The new file can't be written", &e) });
    }
    put_in_place(&part, dst)?;
    Ok((total + 8, (b - a) as f64 / w.rate as f64))
}

/// A WAV at another speed or volume: decoded, changed, written as 16-bit 48 kHz stereo.
fn wav_new(job: &VideoJob, from: f64, to: f64, cancel: &AtomicBool) -> Result<(u64, f64), String> {
    let src = job.src.as_path();
    let info = audio::sound_info(src, None);
    let (picks, _) = crate::clip::sound_plan(&info, &job.sound, job.level);
    if picks.is_empty() {
        return Err("There is nothing to save: the sound is switched off".into());
    }
    let speed = if job.speed > 0.0 { job.speed } else { 1.0 };
    let limit = picks.len() > 1 || picks.iter().any(|p| p.gain > 1.0);
    let mut chain = Chain::new(speed, job.keep_pitch, limit);
    let mut pcm: Vec<u8> = Vec::new();
    let mut put = |f: &[f32]| -> Result<(), String> {
        if pcm.len() as u64 + f.len() as u64 * 2 > 0xFFFF_0000 {
            return Err("This part is over 4 GB: too big for a WAV file".into());
        }
        for v in f {
            pcm.extend_from_slice(&((v.clamp(-1.0, 1.0) * 32767.0).round() as i16).to_le_bytes());
        }
        Ok(())
    };
    let handed = {
        let mut each = |f: &[f32]| -> Result<(), String> { chain.push(f, &mut put) };
        audio::mix_range(src, &info, &picks, from.max(0.0), to, cancel, &mut each)?
    };
    if handed == 0 {
        return Err("There is no sound in this part of the song".into());
    }
    chain.finish((handed as f64 / speed).round() as u64, &mut put)?;
    check(cancel)?;
    let mut out = Vec::with_capacity(pcm.len() + 44);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + pcm.len() as u32).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&audio::RATE.to_le_bytes());
    out.extend_from_slice(&(audio::RATE * 4).to_le_bytes());
    out.extend_from_slice(&4u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(pcm.len() as u32).to_le_bytes());
    let secs = (pcm.len() / 4) as f64 / audio::RATE as f64;
    out.extend_from_slice(&pcm);
    Ok((write_all(&job.dst, &out)?, secs))
}
