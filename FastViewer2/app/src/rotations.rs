// Remembered turns (1.x's rotations.txt format: "degrees|size in bytes|path", most recent last, 1000 kept) and
// saving a photo's turn into the file itself ("Also save it to the file").
//
// Phase 5: 1.x's own %APPDATA%\FastViewer\rotations.txt in place (fvmigrate::lists::rotations). `--rotations <file>`
// for tests; other test runs keep turns in memory only. Shared by every window (re-read when the file changed).
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const KEEP: usize = 1000;

struct Memory {
    path: Option<PathBuf>,
    known: HashMap<String, (i32, u64)>,
    read_at: Option<std::time::SystemTime>,
}

static MEM: Mutex<Option<Memory>> = Mutex::new(None);

fn key(p: &Path) -> String {
    p.to_string_lossy().to_lowercase()
}

fn size_of(p: &Path) -> u64 {
    std::fs::metadata(p).map(|m| m.len()).unwrap_or(u64::MAX)
}

/// 1.x's lines as 1.x reads them (a size of -1 = a file 1.x couldn't read: it never matches). None: the file can't be
/// read now (another program holds it).
fn read_lines(f: &Path) -> Option<Vec<(i32, u64, String)>> {
    let l = fvmigrate::lists::rotations::try_read(f).ok()?;
    Some(l.into_iter().map(|(d, s, p)| (d, if s < 0 { u64::MAX - 1 } else { s as u64 }, p)).collect())
}

fn with<R>(f: impl FnOnce(&mut Memory) -> R) -> R {
    let mut g = MEM.lock().unwrap();
    let m = g.get_or_insert_with(|| {
        let path = match crate::util::arg("--rotations") {
            Some(p) => Some(PathBuf::from(p)),
            None if crate::util::arg("--test").is_some() => None,
            None => {
                Some(fvmigrate::lists::rotations::file())
            }
        };
        Memory { path, known: HashMap::new(), read_at: None }
    });
    // another window may have changed the file
    if let Some(p) = m.path.clone() {
        let t = std::fs::metadata(&p).and_then(|x| x.modified()).ok();
        if t.is_some() && t != m.read_at {
            // (not readable now: what is known stays, the next look tries again)
            if let Some(l) = read_lines(&p) {
                m.read_at = t;
                m.known = l.into_iter().map(|(d, s, f)| (f.to_lowercase(), (d, s))).collect();
            }
        }
    }
    f(m)
}

/// The turn remembered for this file (clockwise degrees), if the file is still the same size.
pub fn get(p: &Path) -> Option<i32> {
    let k = key(p);
    let s = size_of(p);
    with(|m| m.known.get(&k).filter(|v| v.1 == s).map(|v| v.0))
}

/// Remembers a turn (None or 0 = forget it).
pub fn set(p: &Path, deg: Option<i32>) {
    let deg = deg.map(|d| d.rem_euclid(360)).filter(|d| *d != 0);
    let k = key(p);
    let size = size_of(p);
    with(|m| {
        match deg {
            Some(d) => m.known.insert(k.clone(), (d, size)),
            None => m.known.remove(&k),
        };
        let Some(f) = m.path.clone() else { return };
        let _ = KEEP; // (fvmigrate keeps 1.x's 1000, its lines as 1.x wrote them)
        let sz = if size == u64::MAX { -1 } else { size as i64 };
        if let Err(e) = fvmigrate::lists::rotations::set_sized(&f, &p.to_string_lossy(), deg, sz) {
            crate::util::log(&format!("rotations: couldn't write {}: {e}", f.display()));
        }
        m.read_at = std::fs::metadata(&f).and_then(|x| x.modified()).ok();
    });
}

/// Why a turn is only remembered while another program holds the photo.
pub fn in_use() -> String {
    fvlang::t("eng.why.inUse").to_string()
}

/// Writes a turn into a JPEG's EXIF orientation tag without touching the picture (lossless, in place).
/// Then moves the file's date by 10 ms (it keeps its place by date, but Windows' thumbnails refresh) and tells
/// File Explorer. Err = not possible this way (no room for the tag, a mirrored orientation, not a JPEG).
pub fn save_into_file(p: &Path, turn: i32) -> Result<(), String> {
    use windows::Win32::{
        Foundation::{GENERIC_READ, GENERIC_WRITE},
        Graphics::Imaging::*,
        System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, StructuredStorage::PROPVARIANT},
    };
    let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    if !["jpg", "jpeg", "jfif", "jpe"].contains(&ext.as_str()) {
        return Err("this type of photo can't be saved rotated yet".into());
    }
    let modified = std::fs::metadata(p).and_then(|m| m.modified()).ok();
    unsafe {
        let r = (|| -> windows::core::Result<Result<(), String>> {
            let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            // (something reads the photo just now, often Windows making its thumbnail: some seconds more; it was saved again at
            // quality 95 instead: second code review, M1)
            let mut tries = 0;
            let dec = loop {
                match wic.CreateDecoderFromFilename(&windows::core::HSTRING::from(p.as_os_str()), None, GENERIC_READ | GENERIC_WRITE, WICDecodeMetadataCacheOnDemand) {
                    Err(e) if matches!(e.code().0 as u32, 0x8007_0020 | 0x8007_0021) => {
                        tries += 1;
                        if tries > 25 {
                            return Ok(Err(in_use()));
                        }
                        std::thread::sleep(std::time::Duration::from_millis(200));
                    }
                    r => break r?,
                }
            };
            let f = dec.GetFrame(0)?;
            // what the file says now
            let mut cur = 1u16;
            if let Ok(q) = f.GetMetadataQueryReader() {
                let mut v = PROPVARIANT::default();
                if q.GetMetadataByName(windows::core::w!("/app1/ifd/{ushort=274}"), &mut v).is_ok() {
                    cur = u16::try_from(&v).unwrap_or(1);
                }
            }
            let deg_of = |o: u16| match o {
                1 => Some(0),
                6 => Some(90),
                3 => Some(180),
                8 => Some(270),
                _ => None,
            };
            let Some(now) = deg_of(cur) else { return Ok(Err("the photo is stored mirrored".into())) };
            let want = (now + turn).rem_euclid(360);
            let tag: u16 = match want {
                90 => 6,
                180 => 3,
                270 => 8,
                _ => 1,
            };
            let fme = wic.CreateFastMetadataEncoderFromFrameDecode(&f)?;
            let qw = fme.GetMetadataQueryWriter()?;
            let v = PROPVARIANT::from(tag);
            if qw.SetMetadataByName(windows::core::w!("/app1/ifd/{ushort=274}"), &v).is_err() {
                return Ok(Err("no room for the orientation tag".into()));
            }
            if fme.Commit().is_err() {
                return Ok(Err("no room for the orientation tag".into()));
            }
            Ok(Ok(()))
        })();
        match r {
            Ok(Ok(())) => {}
            Ok(Err(e)) => return Err(e),
            Err(e) => return Err(e.message().to_string()),
        }
    }
    // the same place by date, a fresh thumbnail (Windows caches thumbnails by date)
    if let Some(t) = modified {
        if let Ok(f) = std::fs::OpenOptions::new().write(true).open(p) {
            let _ = f.set_modified(t + std::time::Duration::from_millis(10));
        }
    }
    rebuild_thumbnails(p);
    Ok(())
}

/// PNG, BMP, TIFF: the picture is saved again, turned (these formats are lossless, so nothing is lost). A JPEG whose
/// turn can't go into its orientation tag (no EXIF room, a mirrored orientation) is saved again too, turned as shown
/// (its own orientation applied, the tag set back to 1), at quality 95, its other metadata kept (1.x; until 1 Dec 2026
/// 2.0 only said "remembered in FastViewer"). Written to
/// `<file>.fvturn.tmp`, checked (it decodes, with the turned size), then swapped in by two renames (original ->
/// `.fvturn.old`, copy -> original; put back if the second fails); creation time and attributes are kept, the date
/// moves by 10 ms.
///
/// The original goes to the Recycle Bin, as after a crop (`replace::swap`); where that isn't possible (no bin, not NTFS)
/// the copy takes its place as before. A TIFF with more than one page and an animated PNG are never saved: only their
/// first picture would be left (code review, 21 Dec 2026).
pub fn resave_turned(p: &Path, turn: i32) -> Result<(), String> {
    if turn.rem_euclid(360) != 0 && !crate::util::flag("--turn-pages-old") {
        only_one_picture(p)?;
    }
    use windows::Win32::{
        Foundation::{GENERIC_READ, GENERIC_WRITE},
        Graphics::Imaging::*,
        System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
    };
    let turn = turn.rem_euclid(360);
    let tf = match turn {
        90 => WICBitmapTransformRotate90,
        180 => WICBitmapTransformRotate180,
        270 => WICBitmapTransformRotate270,
        _ => return Ok(()),
    };
    let tmp = PathBuf::from(format!("{}.fvturn.tmp", p.display()));
    let old = PathBuf::from(format!("{}.fvturn.old", p.display()));
    let meta = std::fs::metadata(p).map_err(|e| e.to_string())?;
    let (created, modified) = (meta.created().ok(), meta.modified().ok());
    let attrs = { use std::os::windows::fs::MetadataExt; meta.file_attributes() };
    if attrs & 1 != 0 {
        return Err("the file is read-only".into());
    }
    use windows::core::Interface;
    let r = unsafe {
        (|| -> windows::core::Result<(u32, u32)> {
            let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let dec = wic.CreateDecoderFromFilename(&windows::core::HSTRING::from(p.as_os_str()), None, GENERIC_READ, WICDecodeMetadataCacheOnLoad)?;
            let container = dec.GetContainerFormat()?;
            let jpeg = container == GUID_ContainerFormatJpeg;
            let f = dec.GetFrame(0)?;
            // read everything now: the file is replaced below
            let src = wic.CreateBitmapFromSource(&f, WICBitmapCacheOnLoad)?;
            // a JPEG: its own orientation first (as it is shown), mirrored ones too
            let mut orient = 1u16;
            if !jpeg && !crate::util::flag("--turn-pages-old") {
                // (a TIFF or PNG with one is shown by it too: images.rs)
                orient = crate::images::read_orientation(&f);
            } else if jpeg {
                if let Ok(q) = f.GetMetadataQueryReader() {
                    let mut v = windows::Win32::System::Com::StructuredStorage::PROPVARIANT::default();
                    if q.GetMetadataByName(windows::core::w!("/app1/ifd/{ushort=274}"), &mut v).is_ok() {
                        orient = u16::try_from(&v).unwrap_or(1);
                    }
                }
            }
            // (orientation: a turn, then a mirror; each its own step: the order inside one WIC transform is not
            // documented)
            let (o_rot, o_flip) = match orient {
                2 => (WICBitmapTransformRotate0, Some(WICBitmapTransformFlipHorizontal)),
                3 => (WICBitmapTransformRotate180, None),
                4 => (WICBitmapTransformRotate0, Some(WICBitmapTransformFlipVertical)),
                5 => (WICBitmapTransformRotate90, Some(WICBitmapTransformFlipHorizontal)),
                6 => (WICBitmapTransformRotate90, None),
                7 => (WICBitmapTransformRotate270, Some(WICBitmapTransformFlipHorizontal)),
                8 => (WICBitmapTransformRotate270, None),
                _ => (WICBitmapTransformRotate0, None),
            };
            let s1 = wic.CreateBitmapFlipRotator()?;
            s1.Initialize(&src, o_rot)?;
            let s2: IWICBitmapSource = match o_flip {
                Some(fl) => {
                    let x = wic.CreateBitmapFlipRotator()?;
                    x.Initialize(&s1, fl)?;
                    x.cast()?
                }
                None => s1.cast()?,
            };
            let fr = wic.CreateBitmapFlipRotator()?;
            fr.Initialize(&s2, tf)?;
            let (mut w, mut h) = (0, 0);
            fr.GetSize(&mut w, &mut h)?;
            let mut fmt = f.GetPixelFormat()?;
            let st = wic.CreateStream()?;
            st.InitializeFromFilename(&windows::core::HSTRING::from(tmp.as_os_str()), GENERIC_WRITE.0)?;
            let enc = wic.CreateEncoder(&container, std::ptr::null())?;
            enc.Initialize(&st, WICBitmapEncoderNoCache)?;
            let mut fe = None;
            let mut bag = None;
            enc.CreateNewFrame(&mut fe, &mut bag)?;
            let fe = fe.unwrap();
            if jpeg {
                // quality 95 (1.x)
                if let Some(b) = bag.as_ref() {
                    let name = windows::core::w!("ImageQuality");
                    let opt = windows::Win32::System::Com::StructuredStorage::PROPBAG2 { pstrName: windows::core::PWSTR(name.as_ptr() as *mut u16), ..Default::default() };
                    let val = windows::Win32::System::Variant::VARIANT::from(0.95f32);
                    let _ = b.Write(1, &opt, &val);
                }
            }
            fe.Initialize(bag.as_ref())?;
            fe.SetSize(w, h)?;
            fe.SetPixelFormat(&mut fmt)?;
            // the colour profile, where the type can hold it (without it the colours changed)
            let mut n = 0u32;
            if f.GetColorContexts(&mut [], &mut n).is_ok() && n > 0 {
                let mut ctxs: Vec<Option<IWICColorContext>> = (0..n).map(|_| wic.CreateColorContext().ok()).collect();
                let mut got = 0u32;
                if f.GetColorContexts(&mut ctxs, &mut got).is_ok() && got > 0 {
                    let _ = fe.SetColorContexts(&ctxs[..(got as usize).min(ctxs.len())]);
                }
            }
            if container == GUID_ContainerFormatTiff {
                fvengine::photo::keep_tiff_notes(&f, &fe, (turn % 180 != 0) != (5..=8).contains(&orient));
            }
            // a PNG's texts and other notes
            if container == GUID_ContainerFormatPng && orient == 1 {
                if let (Ok(bw), Ok(br)) = (fe.cast::<IWICMetadataBlockWriter>(), f.cast::<IWICMetadataBlockReader>()) {
                    let _ = bw.InitializeFromBlockReader(&br);
                }
            }
            if jpeg {
                // the photo's other metadata (camera, dates) kept; its orientation is now in the pixels
                if let (Ok(bw), Ok(br)) = (fe.cast::<IWICMetadataBlockWriter>(), f.cast::<IWICMetadataBlockReader>()) {
                    let _ = bw.InitializeFromBlockReader(&br);
                }
                if let Ok(qw) = fe.GetMetadataQueryWriter() {
                    let v = windows::Win32::System::Com::StructuredStorage::PROPVARIANT::from(1u16);
                    let _ = qw.SetMetadataByName(windows::core::w!("/app1/ifd/{ushort=274}"), &v);
                }
            }
            if let Ok(conv) = wic.CreateFormatConverter() {
                // the encoder may want another pixel format than the file had
                if conv.Initialize(&fr, &fmt, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeMedianCut).is_ok() {
                    fe.WriteSource(&conv, std::ptr::null())?;
                } else {
                    fe.WriteSource(&fr, std::ptr::null())?;
                }
            }
            fe.Commit()?;
            enc.Commit()?;
            Ok((w, h))
        })()
    };
    let (w, h) = match r {
        Ok(x) => x,
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            return Err(e.message().to_string());
        }
    };
    // check the copy before it replaces anything
    let ok = unsafe {
        (|| -> windows::core::Result<bool> {
            let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let d = wic.CreateDecoderFromFilename(&windows::core::HSTRING::from(tmp.as_os_str()), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)?;
            let (mut cw, mut ch) = (0, 0);
            d.GetFrame(0)?.GetSize(&mut cw, &mut ch)?;
            Ok((cw, ch) == (w, h))
        })()
        .unwrap_or(false)
    };
    if !ok {
        let _ = std::fs::remove_file(&tmp);
        return Err("the rotated copy wasn't saved correctly".into());
    }
    let by_names = || -> Result<(), String> {
        std::fs::rename(p, &old).map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            e.to_string()
        })?;
        if let Err(e) = std::fs::rename(&tmp, p) {
            let _ = std::fs::rename(&old, p); // put the original back
            let _ = std::fs::remove_file(&tmp);
            return Err(e.to_string());
        }
        let _ = std::fs::remove_file(&old);
        Ok(())
    };
    if !crate::util::flag("--turn-pages-old") && crate::replace::cant_swap(p, "picture", "").is_none() {
        // (the bin wants a thread of its own kind: this one may be a worker without it)
        let r = std::thread::scope(|s| {
            s.spawn(|| {
                unsafe {
                    let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
                }
                crate::replace::swap(p, &tmp, 0)
            })
            .join()
            .unwrap_or_else(|_| Err("the swap stopped".into()))
        });
        match r {
            Ok(()) => {}
            // (the bin is switched off for this drive: without it, as on a drive that has none)
            Err(e) if e == fvlang::t("replace.binFailed") => by_names()?,
            Err(e) => {
                let _ = std::fs::remove_file(&tmp);
                return Err(e);
            }
        }
    } else {
        by_names()?;
    }
    if let Ok(f) = std::fs::OpenOptions::new().write(true).open(p) {
        use std::os::windows::fs::FileTimesExt;
        let mut t = std::fs::FileTimes::new();
        if let Some(m) = modified {
            t = t.set_modified(m + std::time::Duration::from_millis(10));
        }
        if let Some(c) = created {
            t = t.set_created(c);
        }
        let _ = f.set_times(t);
    }
    unsafe {
        use windows::Win32::Storage::FileSystem::{FILE_FLAGS_AND_ATTRIBUTES, SetFileAttributesW};
        let _ = SetFileAttributesW(&windows::core::HSTRING::from(p.as_os_str()), FILE_FLAGS_AND_ATTRIBUTES(attrs));
    }
    rebuild_thumbnails(p);
    Ok(())
}

/// Err: the file holds more than the one picture a turn could be saved for (pages of a TIFF, frames of an animated PNG).
fn only_one_picture(p: &Path) -> Result<(), String> {
    use windows::Win32::{
        Foundation::GENERIC_READ,
        Graphics::Imaging::*,
        System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
    };
    let n = unsafe {
        (|| -> windows::core::Result<u32> {
            let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            wic.CreateDecoderFromFilename(&windows::core::HSTRING::from(p.as_os_str()), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)?.GetFrameCount()
        })()
    }
    .map_err(|e| e.message().to_string())?;
    if n > 1 {
        return Err("the file has more than one page".into());
    }
    if png_is_animated(p).map_err(|e| e.to_string())? {
        return Err("the picture is animated".into());
    }
    Ok(())
}

/// A PNG with an animation: its `acTL` part stands before the picture data (Windows shows only the first picture).
fn png_is_animated(p: &Path) -> std::io::Result<bool> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = std::io::BufReader::new(std::fs::File::open(p)?);
    let mut head = [0u8; 8];
    if f.read_exact(&mut head).is_err() || head != *b"\x89PNG\r\n\x1a\n" {
        return Ok(false);
    }
    let mut b = [0u8; 8];
    while f.read_exact(&mut b).is_ok() {
        match &b[4..8] {
            b"acTL" => return Ok(true),
            b"IDAT" | b"IEND" => return Ok(false),
            _ => {}
        }
        let n = u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as i64;
        f.seek(SeekFrom::Current(n + 4))?;
    }
    Ok(false)
}

/// Windows keeps thumbnails by file date; after a turn is saved the old (unturned) ones would stay in File Explorer,
/// the strip and other apps. Asks the thumbnail cache for every usual size with "extract again", on a background STA
/// thread (like 1.x), then tells File Explorer the file changed.
pub fn rebuild_thumbnails(p: &Path) {
    let p = p.to_path_buf();
    let _ = std::thread::Builder::new().name("thumbs".into()).spawn(move || rebuild_thumbnails_now(&p));
}

/// `rebuild_thumbnails` on this thread (Change cover: the song is shown again only once Windows has the new cover).
pub fn rebuild_thumbnails_now(p: &Path) {
    let p = p.to_path_buf();
    unsafe {
        use windows::Win32::System::Com::*;
        use windows::Win32::UI::Shell::*;
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let t0 = std::time::Instant::now();
        let mut made = 0;
        if let Ok(cache) = CoCreateInstance::<_, IThumbnailCache>(&LocalThumbnailCache, None, CLSCTX_INPROC_SERVER) {
            if let Ok(item) = SHCreateItemFromParsingName::<_, _, IShellItem>(&windows::core::HSTRING::from(p.as_os_str()), None) {
                for size in [16u32, 32, 48, 96, 256, 768, 1280] {
                    let mut bmp: Option<ISharedBitmap> = None;
                    if cache.GetThumbnail(&item, size, WTS_FORCEEXTRACTION, Some(&mut bmp), None, None).is_ok() {
                        made += 1;
                    }
                }
            }
        }
        let w = windows::core::HSTRING::from(p.as_os_str());
        SHChangeNotify(SHCNE_UPDATEITEM, SHCNF_PATHW, Some(w.as_ptr() as _), None);
        crate::util::log(&format!("thumbnails of {} made again: {made} sizes in {:.0} ms", p.display(), t0.elapsed().as_secs_f64() * 1000.0));
        CoUninitialize();
    }
}

// ======================== Tests from the second code review (27 Dec 2026) ========================
// ./build.sh FastViewer2/app s9_
// The files go by \\localhost\<drive>$ where that works, so nothing goes to the real Recycle Bin; where it doesn't, one
// small test file of each test goes there.
#[cfg(test)]
mod s9_turns {
    use super::*;
    use windows::Win32::{Foundation::GENERIC_READ, Graphics::Imaging::*, System::Com::*};

    fn dir(name: &str) -> PathBuf {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        let d = std::env::temp_dir().join("fv-review2").join(format!("s9-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let s = d.to_string_lossy().to_string();
        let net = PathBuf::from(format!(r"\\localhost\{}${}", &s[..1], &s[2..]));
        if net.exists() { net } else { d }
    }
    /// A JPEG whose EXIF has an orientation tag (1), so a turn fits into it.
    fn jpeg(p: &Path) {
        let r = std::process::Command::new("ffmpeg").args(["-y", "-v", "error", "-f", "lavfi", "-i", "testsrc2=s=640x480", "-frames:v", "1", "-q:v", "3"]).arg(p).status().expect("needs ffmpeg");
        assert!(r.success());
        let b = std::fs::read(p).unwrap();
        let mut exif = b"Exif\0\0II*\0\x08\0\0\0\x01\0".to_vec();
        exif.extend([0x12, 0x01, 3, 0, 1, 0, 0, 0, 1, 0, 0, 0]); // 274, SHORT, one, 1
        exif.extend([0, 0, 0, 0]);
        let mut o = vec![0xFF, 0xD8, 0xFF, 0xE1];
        o.extend(((exif.len() + 2) as u16).to_be_bytes());
        o.extend(exif);
        o.extend(&b[2..]);
        std::fs::write(p, o).unwrap();
    }
    /// The coded picture: everything from the start-of-scan mark.
    fn picture(p: &Path) -> Vec<u8> {
        let b = std::fs::read(p).unwrap();
        let at = b.windows(2).rposition(|w| w == [0xFF, 0xDA]).unwrap();
        b[at..].to_vec()
    }
    /// viewer.rs save_turn's own chain for a JPEG.
    fn save(p: &Path) -> Result<(), String> {
        save_into_file(p, 90).or_else(|why| {
            println!("the tag can't be used: {why}");
            resave_turned(p, 90)
        })
    }

    /// Something reads the photo for 1.5 s (reading and deleting shared, writing not). Now: saved again at 95.
    #[test]
    fn s9_m1_locked_jpeg_is_not_saved_again() {
        use std::os::windows::fs::OpenOptionsExt;
        let d = dir("m1");
        let free = d.join("free.jpg");
        jpeg(&free);
        let was = picture(&free);
        save(&free).unwrap();
        assert!(picture(&free) == was, "control: with nobody reading, only the tag changes");
        let p = d.join("held.jpg");
        jpeg(&p);
        let was = picture(&p);
        let f = std::fs::OpenOptions::new().read(true).share_mode(1 | 4).open(&p).unwrap();
        let t = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(1500));
            drop(f);
        });
        let r = save(&p);
        t.join().unwrap();
        println!("saved: {r:?}");
        // (a turn that is only remembered is fine; a photo coded again isn't)
        assert!(picture(&p) == was, "the photo was saved again at quality 95");
    }

    /// (dpi, the date note) of a TIFF
    fn notes(p: &Path) -> ((f64, f64), bool) {
        unsafe {
            let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).unwrap();
            let f = wic.CreateDecoderFromFilename(&windows::core::HSTRING::from(p.as_os_str()), None, GENERIC_READ, WICDecodeMetadataCacheOnLoad).unwrap().GetFrame(0).unwrap();
            let (mut x, mut y) = (0f64, 0f64);
            f.GetResolution(&mut x, &mut y).unwrap();
            let mut v = StructuredStorage::PROPVARIANT::default();
            let date = f.GetMetadataQueryReader().and_then(|q| q.GetMetadataByName(windows::core::w!("/ifd/{ushort=306}"), &mut v)).is_ok();
            ((x, y), date)
        }
    }
    /// Now: 96 dpi and no date.
    #[test]
    fn s9_m5_turn_keeps_tiff_notes() {
        let p = dir("m5").join("scan.tif");
        let (w, h) = (60u32, 40u32);
        let mut b = b"II*\0\0\0\0\0".to_vec();
        b.extend(vec![200u8; (w * h * 3) as usize]);
        let mut put = |x: &[u8]| {
            let at = b.len() as u32;
            b.extend_from_slice(x);
            if b.len() % 2 == 1 {
                b.push(0);
            }
            at
        };
        let bits = put(&[8, 0, 8, 0, 8, 0]);
        let dpi = put(&[300u32.to_le_bytes(), 1u32.to_le_bytes()].concat());
        let date = put(b"2001:02:03 04:05:06\0");
        let tags: [(u16, u16, u32, u32); 13] = [(256, 4, 1, w), (257, 4, 1, h), (258, 3, 3, bits), (259, 3, 1, 1), (262, 3, 1, 2), (273, 4, 1, 8), (277, 3, 1, 3), (278, 4, 1, h), (279, 4, 1, w * h * 3), (282, 5, 1, dpi), (283, 5, 1, dpi), (296, 3, 1, 2), (306, 2, 20, date)];
        let mut ifd = (tags.len() as u16).to_le_bytes().to_vec();
        for (t, k, n, v) in tags {
            ifd.extend(t.to_le_bytes());
            ifd.extend(k.to_le_bytes());
            ifd.extend(n.to_le_bytes());
            ifd.extend(v.to_le_bytes());
        }
        ifd.extend([0u8; 4]);
        let at = put(&ifd);
        b[4..8].copy_from_slice(&at.to_le_bytes());
        std::fs::write(&p, &b).unwrap();
        let (was, had) = notes(&p);
        assert!((was.0 - 300.0).abs() < 1.0 && had, "the test file is wrong: {was:?} {had}");
        resave_turned(&p, 90).unwrap();
        let (now, has) = notes(&p);
        println!("dpi {was:?} -> {now:?}, date kept: {has}");
        assert!((now.0 - 300.0).abs() < 1.0 && has, "dpi {now:?}, date kept: {has}");
    }
}

