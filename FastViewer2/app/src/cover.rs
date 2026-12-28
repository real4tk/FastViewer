// Change cover (MP3), phase 4c chat 2: 1.x's Audio.cs ChangeCoverTo / WriteMp3Cover / ReadId3, without ffmpeg.
// The picture becomes a JPEG of at most 1000 x 1000 (see-through parts on white, upright by its own orientation) in
// an APIC front-cover frame. The song's ID3v2 tag (2.3 / 2.4) keeps every other frame as it is; an untagged song gets
// a 2.3 tag; 2.2, whole-tag unsynchronisation and extended headers are refused (1.x's words). The sound after the tag
// is copied byte for byte into `<song>.fvcover.tmp`, which is checked (new cover there, sound the same length) before
// the viewer swaps it in (fvengine::turn::swap_in: two renames, rolled back on failure, creation time kept, date + 10 ms).
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

/// The picture as the cover's JPEG bytes (at most 1000 px a side, on white).
pub fn cover_jpeg(picture: &Path) -> Result<Vec<u8>, String> {
    use windows::Win32::Graphics::Imaging::*;
    use windows::Win32::System::Com::*;
    use windows::core::{Interface, HSTRING, PWSTR};
    use windows::Win32::Foundation::GENERIC_READ;
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).map_err(|e| e.message().to_string())?;
        let dec = wic
            .CreateDecoderFromFilename(&HSTRING::from(picture.as_os_str()), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)
            .map_err(|_| "it isn't a picture Windows can open".to_string())?;
        let frame = dec.GetFrame(0).map_err(|e| e.message().to_string())?;
        let orient = fvengine::photo::orientation(&frame);
        let go = || -> windows::core::Result<Vec<u8>> {
            // premultiplied: putting a pixel on white is adding what is missing
            let conv = wic.CreateFormatConverter()?;
            conv.Initialize(&frame, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
            let (mut w, mut h) = (0u32, 0u32);
            conv.GetSize(&mut w, &mut h)?;
            let mut source: IWICBitmapSource = conv.cast()?;
            let big = w.max(h);
            if big > 1000 {
                let k = 1000.0 / big as f64;
                let (nw, nh) = (((w as f64 * k).round() as u32).max(1), ((h as f64 * k).round() as u32).max(1));
                let sc = wic.CreateBitmapScaler()?;
                sc.Initialize(&source, nw, nh, WICBitmapInterpolationModeHighQualityCubic)?;
                source = sc.cast()?;
            }
            let mem = wic.CreateBitmapFromSource(&source, WICBitmapCacheOnLoad)?;
            mem.GetSize(&mut w, &mut h)?;
            {
                let lock = mem.Lock(&WICRect { X: 0, Y: 0, Width: w as i32, Height: h as i32 }, (WICBitmapLockRead.0 | WICBitmapLockWrite.0) as u32)?;
                let stride = lock.GetStride()? as usize;
                let mut size = 0u32;
                let mut p: *mut u8 = std::ptr::null_mut();
                lock.GetDataPointer(&mut size, &mut p)?;
                for y in 0..h as usize {
                    let row = std::slice::from_raw_parts_mut(p.add(y * stride), w as usize * 4);
                    for px in row.chunks_exact_mut(4) {
                        let rest = 255 - px[3] as u16;
                        if rest != 0 {
                            px[0] = (px[0] as u16 + rest).min(255) as u8;
                            px[1] = (px[1] as u16 + rest).min(255) as u8;
                            px[2] = (px[2] as u16 + rest).min(255) as u8;
                            px[3] = 255;
                        }
                    }
                }
            }
            let c24 = wic.CreateFormatConverter()?;
            c24.Initialize(&mem, &GUID_WICPixelFormat24bppBGR, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
            let mut source: IWICBitmapSource = c24.cast()?;
            let steps: &[WICBitmapTransformOptions] = match orient {
                2 => &[WICBitmapTransformFlipHorizontal],
                3 => &[WICBitmapTransformRotate180],
                4 => &[WICBitmapTransformFlipVertical],
                5 => &[WICBitmapTransformRotate90, WICBitmapTransformFlipHorizontal],
                6 => &[WICBitmapTransformRotate90],
                7 => &[WICBitmapTransformRotate270, WICBitmapTransformFlipHorizontal],
                8 => &[WICBitmapTransformRotate270],
                _ => &[],
            };
            for t in steps {
                let rot = wic.CreateBitmapFlipRotator()?;
                rot.Initialize(&source, *t)?;
                source = rot.cast()?;
            }
            // through a temporary file (no memory-stream plumbing): read back and removed
            let tmp = std::env::temp_dir().join(format!("fv2-cover-{}-{}.jpg", std::process::id(), crate::anim::now().to_bits()));
            {
                let stream = wic.CreateStream()?;
                stream.InitializeFromFilename(&HSTRING::from(tmp.as_os_str()), windows::Win32::Foundation::GENERIC_WRITE.0)?;
                let enc = wic.CreateEncoder(&GUID_ContainerFormatJpeg, std::ptr::null())?;
                enc.Initialize(&stream, WICBitmapEncoderNoCache)?;
                let mut fe = None;
                let mut bag: Option<windows::Win32::System::Com::StructuredStorage::IPropertyBag2> = None;
                enc.CreateNewFrame(&mut fe, &mut bag)?;
                let fe = fe.unwrap();
                if let Some(bag) = &bag {
                    let name: Vec<u16> = "ImageQuality\0".encode_utf16().collect();
                    let opt = windows::Win32::System::Com::StructuredStorage::PROPBAG2 { pstrName: PWSTR(name.as_ptr() as *mut u16), ..Default::default() };
                    let val = windows::Win32::System::Variant::VARIANT::from(0.92f32); // 1.x: QualityLevel 92
                    let _ = bag.Write(1, &opt, &val);
                }
                fe.Initialize(bag.as_ref())?;
                let (mut fw, mut fh) = (0u32, 0u32);
                source.GetSize(&mut fw, &mut fh)?;
                fe.SetSize(fw, fh)?;
                let mut pf = GUID_WICPixelFormat24bppBGR;
                fe.SetPixelFormat(&mut pf)?;
                fe.WriteSource(&source, std::ptr::null())?;
                fe.Commit()?;
                enc.Commit()?;
            }
            let bytes = std::fs::read(&tmp).unwrap_or_default();
            let _ = std::fs::remove_file(&tmp);
            Ok(bytes)
        };
        let b = go().map_err(|e| e.message().to_string())?;
        if b.is_empty() {
            return Err(fvlang::t("cover.r.noJpeg").into());
        }
        Ok(b)
    }
}

fn sync_safe(n: u32) -> [u8; 4] {
    [(n >> 21 & 0x7F) as u8, (n >> 14 & 0x7F) as u8, (n >> 7 & 0x7F) as u8, (n & 0x7F) as u8]
}
fn from_sync_safe(b: &[u8]) -> u32 {
    (b[0] as u32 & 0x7F) << 21 | (b[1] as u32 & 0x7F) << 14 | (b[2] as u32 & 0x7F) << 7 | (b[3] as u32 & 0x7F)
}

/// An ID3v2 tag's frames: (id, the whole frame with its header, its body). version 0 = no tag; `audio_start` = where
/// the sound begins.
pub struct Id3 {
    pub version: u8,
    pub audio_start: u64,
    pub frames: Vec<(String, Vec<u8>, Vec<u8>)>,
}

/// Another kind of file under the name .mp3 (an ID3 tag put in front of it broke it: second code review, I4).
fn other_container(f: &mut std::fs::File, at: u64) -> bool {
    let mut h = [0u8; 12];
    if f.seek(SeekFrom::Start(at)).is_err() || f.read_exact(&mut h).is_err() {
        return false;
    }
    &h[4..8] == b"ftyp" || &h[..4] == b"RIFF" || &h[..4] == b"fLaC" || &h[..4] == b"OggS" || h[..4] == [0x30, 0x26, 0xB2, 0x75] || h[..4] == [0x1A, 0x45, 0xDF, 0xA3] || &h[..4] == b"FORM"
}

pub fn read_id3(f: &mut std::fs::File) -> Result<Id3, String> {
    let mut out = Id3 { version: 0, audio_start: 0, frames: Vec::new() };
    f.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
    let mut head = [0u8; 10];
    if f.read_exact(&mut head).is_err() || &head[0..3] != b"ID3" {
        return Ok(out);
    }
    let version = head[3];
    let flags = head[5];
    let size = from_sync_safe(&head[6..10]) as usize;
    if !(3..=4).contains(&version) {
        return Err(fvlang::tf("cover.r.oldTag", &[("version", &version.to_string())]));
    }
    if flags & 0xC0 != 0 {
        return Err(fvlang::t("cover.r.oddTag").into());
    }
    out.version = version;
    out.audio_start = 10 + size as u64 + if flags & 0x10 != 0 { 10 } else { 0 };
    let mut tag = vec![0u8; size];
    f.read_exact(&mut tag).map_err(|_| "the tag is cut off".to_string())?;
    let mut pos = 0usize;
    // a frame ends where the next one starts (an ID of A-Z / 0-9), the padding starts (only zeros up to the tag's end:
    // a single 0 can sit inside a frame, review 19 Dec), or the tag ends
    let old = crate::util::flag("--id3-old");
    let lands = |at: usize| {
        at == size
            || (at + 4 <= size && tag[at..at + 4].iter().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit()))
            || (at < size && tag[at] == 0 && (old || tag[at..].iter().all(|b| *b == 0)))
    };
    while pos + 10 <= size && tag[pos] != 0 {
        let id = String::from_utf8_lossy(&tag[pos..pos + 4]).to_string();
        let plain = u32::from_be_bytes([tag[pos + 4], tag[pos + 5], tag[pos + 6], tag[pos + 7]]) as usize;
        // ID3v2.4 sizes are sync-safe, but some programs (iTunes among them) wrote plain ones there: READINESS S4.
        // Whichever lands on the next frame is the right one (as other tag readers do).
        let fsize = if version != 4 {
            plain
        } else {
            let safe = from_sync_safe(&tag[pos + 4..pos + 8]) as usize;
            if safe != plain && !lands(pos + 10 + safe) && lands(pos + 10 + plain) && !crate::util::flag("--id3-old") { plain } else { safe }
        };
        if pos + 10 + fsize > size {
            break;
        }
        out.frames.push((id, tag[pos..pos + 10 + fsize].to_vec(), tag[pos + 10..pos + 10 + fsize].to_vec()));
        pos += 10 + fsize;
    }
    // frames that can't be walked to the end: refused, never cut short (the rest would be lost from the new tag)
    // (a walk that stopped on a 0 with more than zeros after it stopped inside a frame: refused too)
    let stopped_inside = pos < size && tag[pos] == 0 && !tag[pos..].iter().all(|b| *b == 0);
    if ((pos + 10 <= size && tag[pos] != 0) || stopped_inside) && !crate::util::flag("--id3-old") {
        return Err(fvlang::t("cover.r.oddTag").into());
    }
    Ok(out)
}

/// Writes `<song>.fvcover.tmp` (every frame but the old pictures, the new front cover, 2048 bytes of room, the sound
/// byte for byte) and checks it. Returns the copy's path (the caller swaps it in, or removes it).
pub fn write_mp3_cover(file: &Path, jpeg: &[u8]) -> Result<PathBuf, String> {
    let temp = PathBuf::from(format!("{}.fvcover.tmp", file.display()));
    let r = (|| -> Result<(), String> {
        let mut fs = std::fs::File::open(file).map_err(|e| fvengine::plain_io(fvlang::t("cover.r.cantRead"), &e))?;
        let length = fs.metadata().map_err(|e| e.to_string())?.len();
        let tag = read_id3(&mut fs)?;
        if other_container(&mut fs, 0) || other_container(&mut fs, tag.audio_start) {
            return Err(fvlang::t("cover.r.notMp3").into());
        }
        let version = if tag.version == 0 { 3 } else { tag.version };
        let mut kept: Vec<u8> = Vec::new();
        for (id, whole, _) in &tag.frames {
            if id != "APIC" {
                kept.extend_from_slice(whole);
            }
        }
        let mut body: Vec<u8> = vec![0]; // text encoding: Latin-1
        body.extend_from_slice(b"image/jpeg\0");
        body.push(3); // front cover
        body.push(0); // no description
        body.extend_from_slice(jpeg);
        const PADDING: usize = 2048; // room for later tag edits by other apps
        let tag_size = kept.len() + 10 + body.len() + PADDING;
        if tag_size >= 1 << 28 {
            return Err(fvlang::t("cover.r.tooBig").into());
        }
        {
            let mut out = std::io::BufWriter::new(std::fs::File::create(&temp).map_err(|e| fvengine::plain_io(fvlang::t("cover.r.cantWrite"), &e))?);
            let w = |o: &mut std::io::BufWriter<std::fs::File>, b: &[u8]| o.write_all(b).map_err(|e| e.to_string());
            w(&mut out, &[b'I', b'D', b'3', version, 0, 0])?;
            w(&mut out, &sync_safe(tag_size as u32))?;
            w(&mut out, &kept)?;
            w(&mut out, b"APIC")?;
            w(&mut out, &if version == 4 { sync_safe(body.len() as u32) } else { (body.len() as u32).to_be_bytes() })?;
            w(&mut out, &[0, 0])?;
            w(&mut out, &body)?;
            w(&mut out, &vec![0u8; PADDING])?;
            fs.seek(SeekFrom::Start(tag.audio_start)).map_err(|e| e.to_string())?;
            std::io::copy(&mut fs, &mut out).map_err(|e| e.to_string())?; // the sound, byte for byte
            let f = out.into_inner().map_err(|e| e.to_string())?;
            f.sync_all().map_err(|e| e.to_string())?;
        }
        // the copy before it replaces anything: the new cover is there and the sound is all there
        let mut check = std::fs::File::open(&temp).map_err(|e| e.to_string())?;
        let t2 = read_id3(&mut check)?;
        let clen = check.metadata().map_err(|e| e.to_string())?.len();
        let found = t2.frames.iter().find(|f| f.0 == "APIC").map(|f| f.2.ends_with(jpeg)).unwrap_or(false);
        // every other frame is there, byte for byte
        let others = |t: &Id3| t.frames.iter().filter(|f| f.0 != "APIC").map(|f| f.1.clone()).collect::<Vec<_>>();
        if !found || others(&t2) != others(&tag) || clen - t2.audio_start != length - tag.audio_start {
            return Err(fvlang::t("cover.r.badNew").into());
        }
        Ok(())
    })();
    match r {
        Ok(()) => Ok(temp),
        Err(e) => {
            let _ = std::fs::remove_file(&temp);
            Err(e)
        }
    }
}

/// The front cover's JPEG / PNG bytes in an MP3's tag (tests).
pub fn read_cover(file: &Path) -> Option<Vec<u8>> {
    let mut f = std::fs::File::open(file).ok()?;
    let tag = read_id3(&mut f).ok()?;
    let (_, _, body) = tag.frames.into_iter().find(|f| f.0 == "APIC")?;
    // encoding, mime\0, type, description\0 (Latin-1 / UTF-8; UTF-16 descriptions end in \0\0)
    let enc = *body.first()?;
    let mime_end = body[1..].iter().position(|&b| b == 0)? + 1;
    let mut p = mime_end + 2;
    if enc == 1 || enc == 2 {
        while p + 1 < body.len() && !(body[p] == 0 && body[p + 1] == 0) {
            p += 2;
        }
        p += 2;
    } else {
        while p < body.len() && body[p] != 0 {
            p += 1;
        }
        p += 1;
    }
    body.get(p..).map(|b| b.to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(id: &[u8; 4], body: &[u8], plain_size: bool) -> Vec<u8> {
        let mut f = id.to_vec();
        f.extend_from_slice(&if plain_size { (body.len() as u32).to_be_bytes() } else { sync_safe(body.len() as u32) });
        f.extend_from_slice(&[0, 0]);
        f.extend_from_slice(body);
        f
    }

    /// READINESS S4: an ID3v2.4 tag whose frame sizes were written as plain numbers (some programs did, iTunes among
    /// them), with a frame over 127 bytes: Change cover must keep every frame (or refuse), never drop the ones after it.
    #[test]
    fn v24_plain_sizes_keep_every_frame() {
        let mut long = vec![3u8]; // UTF-8
        long.extend_from_slice(b"eng\0");
        long.extend(std::iter::repeat(b'x').take(300));
        let frames: Vec<Vec<u8>> = vec![frame(b"TIT2", b"\x03Song", true), frame(b"COMM", &long, true), frame(b"TPE1", b"\x03Artist", true), frame(b"TALB", b"\x03Album", true)];
        let body: Vec<u8> = frames.concat();
        let size = body.len() + 64;
        let mut file = b"ID3\x04\x00\x00".to_vec();
        file.extend_from_slice(&sync_safe(size as u32));
        file.extend_from_slice(&body);
        file.extend(std::iter::repeat(0u8).take(64));
        let audio: Vec<u8> = (0..5000u32).map(|i| (i * 7 % 251) as u8 | 0x01).collect();
        file.extend_from_slice(&audio);
        let dir = std::env::temp_dir().join(format!("fv2-id3-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let song = dir.join("plain.mp3");
        std::fs::write(&song, &file).unwrap();
        let r = write_mp3_cover(&song, b"\xFF\xD8fake jpeg\xFF\xD9");
        match r {
            Ok(tmp) => {
                let mut f = std::fs::File::open(&tmp).unwrap();
                let t = read_id3(&mut f).unwrap();
                let ids: Vec<String> = t.frames.iter().map(|f| f.0.clone()).collect();
                let _ = std::fs::remove_dir_all(&dir);
                for want in ["TIT2", "COMM", "TPE1", "TALB", "APIC"] {
                    assert!(ids.iter().any(|i| i == want), "{want} lost: {ids:?}");
                }
            }
            Err(e) => {
                let _ = std::fs::remove_dir_all(&dir);
                // refusing is fine: the original is untouched
                assert!(!e.is_empty());
            }
        }
    }
    /// Review 19 Dec: the same plain-size tag where the sync-safe reading of the long frame's size lands on a 0 byte
    /// inside that frame. That 0 isn't padding (frames follow): every frame must still be kept (or the tag refused).
    #[test]
    fn v24_plain_sizes_zero_inside_a_frame_is_not_padding() {
        let mut long = vec![3u8];
        long.extend_from_slice(b"eng\0");
        long.extend(std::iter::repeat(b'x').take(296));
        // the plain size read as sync-safe (301 bytes = 00 00 01 2D -> 173): a 0 exactly there
        let at = from_sync_safe(&(long.len() as u32).to_be_bytes()) as usize;
        long[at] = 0;
        let frames: Vec<Vec<u8>> = vec![frame(b"TIT2", b"\x03Song", true), frame(b"COMM", &long, true), frame(b"TPE1", b"\x03Artist", true), frame(b"TALB", b"\x03Album", true)];
        let body: Vec<u8> = frames.concat();
        let size = body.len() + 64;
        let mut file = b"ID3\x04\x00\x00".to_vec();
        file.extend_from_slice(&sync_safe(size as u32));
        file.extend_from_slice(&body);
        file.extend(std::iter::repeat(0u8).take(64));
        file.extend((0..5000u32).map(|i| (i * 7 % 251) as u8 | 0x01));
        let dir = std::env::temp_dir().join(format!("fv2-id3z-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let song = dir.join("plainzero.mp3");
        std::fs::write(&song, &file).unwrap();
        let r = write_mp3_cover(&song, b"\xFF\xD8fake jpeg\xFF\xD9");
        let ids: Option<Vec<String>> = r.ok().map(|tmp| {
            let mut f = std::fs::File::open(&tmp).unwrap();
            read_id3(&mut f).unwrap().frames.iter().map(|f| f.0.clone()).collect()
        });
        let _ = std::fs::remove_dir_all(&dir);
        if let Some(ids) = ids {
            for want in ["TIT2", "COMM", "TPE1", "TALB", "APIC"] {
                assert!(ids.iter().any(|i| i == want), "{want} lost: {ids:?}");
            }
        }
    }
}

// ======================== Tests from the second code review (27 Dec 2026) ========================
#[cfg(test)]
mod s7_block_b {
use super::*;
    /// I4: an MP4 / WAV / FLAC / Ogg / WMA named .mp3 is refused; a real MP3 without a tag still gets its cover.
    #[test]
    fn s7_i4_cover_refuses_other_containers() {
        let dir = std::env::temp_dir().join("fv-review2").join(format!("s7-cover-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let jpeg = b"\xFF\xD8\xFF\xE0junk\xFF\xD9";
        let write = |name: &str, head: &[u8]| {
            let p = dir.join(name);
            let mut b = head.to_vec();
            b.extend(std::iter::repeat(0x55u8).take(5000));
            std::fs::write(&p, b).unwrap();
            p
        };
        let real = write("real.mp3", b"\xFF\xFB\x90\x64");
        let made = write_mp3_cover(&real, jpeg);
        assert!(made.is_ok(), "control: a real MP3 is refused: {made:?}");
        let heads: [(&str, &[u8]); 5] = [
            ("mp4.mp3", b"\0\0\0\x20ftypM4A \0\0\0\0"),
            ("wav.mp3", b"RIFF\x24\x10\0\0WAVEfmt "),
            ("flac.mp3", b"fLaC\0\0\0\x22"),
            ("ogg.mp3", b"OggS\0\x02\0\0"),
            ("wma.mp3", b"\x30\x26\xB2\x75\x8E\x66\xCF\x11\xA6\xD9\0\xAA\0\x62\xCE\x6C"),
        ];
        let taken: Vec<&str> = heads.iter().filter(|(n, h)| write_mp3_cover(&write(n, h), jpeg).is_ok()).map(|(n, _)| *n).collect();
        assert!(taken.is_empty(), "an ID3 tag was put in front of {taken:?}");
    }

}
