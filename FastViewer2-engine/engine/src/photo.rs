// Photos: crop (and Convert to JPG / PNG, which is a crop of the whole picture). Port of 1.x's Crop.cs CropPhoto with
// Windows' imaging codecs (WIC): the part is of the photo as shown (the file's own orientation and the viewer's turn
// applied), saved upright. JPEG quality 95; JPEG to JPEG keeps the details (date taken, camera, place) with the
// orientation set to upright and the small embedded preview dropped; the colour profile is kept where Windows can
// write it. See-through parts go on white when asked (a JPG has none).
use crate::Error;
use std::path::{Path, PathBuf};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Imaging::*,
        System::Com::{StructuredStorage::*, *},
        System::Variant::*,
    },
    core::*,
};

#[derive(Clone, Debug)]
pub struct PhotoJob {
    pub src: PathBuf,
    /// The type follows the name: .jpg .jpeg .jfif .jpe, .png, .bmp, .tif .tiff. Written through a temporary name.
    pub dst: PathBuf,
    /// x, y, width, height, each 0..1 of the photo as shown; None = the whole photo (convert).
    pub crop: Option<[f64; 4]>,
    /// The viewer's turn on top of the photo's own orientation (clockwise: 0, 90, 180, 270).
    pub turn: u32,
    /// See-through parts become white (for a JPG).
    pub on_white: bool,
}

#[derive(Clone, Debug, Default)]
pub struct PhotoOutcome {
    pub path: PathBuf,
    pub width: u32,
    pub height: u32,
    pub bytes: u64,
    /// The details (EXIF) were carried over.
    pub kept_details: bool,
}

/// The type Windows can write a cropped copy of this photo as: its own when that is one of them, else JPEG (PNG
/// for kinds that can have see-through parts). As 1.x's CropSaveType.
pub fn save_type(ext: &str) -> &'static str {
    match ext.trim_start_matches('.').to_ascii_lowercase().as_str() {
        "jpg" => ".jpg",
        "jpeg" => ".jpeg",
        "jfif" => ".jfif",
        "jpe" => ".jpe",
        "png" => ".png",
        "bmp" => ".bmp",
        "tif" => ".tif",
        "tiff" => ".tiff",
        "gif" | "webp" | "ico" => ".png",
        _ => ".jpg",
    }
}

fn container(ext: &str) -> Option<GUID> {
    match ext.to_ascii_lowercase().as_str() {
        "jpg" | "jpeg" | "jfif" | "jpe" => Some(GUID_ContainerFormatJpeg),
        "png" => Some(GUID_ContainerFormatPng),
        "bmp" => Some(GUID_ContainerFormatBmp),
        "tif" | "tiff" => Some(GUID_ContainerFormatTiff),
        _ => None,
    }
}

pub fn run_photo(job: &PhotoJob) -> std::result::Result<PhotoOutcome, Error> {
    run_photo_cancel(job, &std::sync::atomic::AtomicBool::new(false))
}

/// `run_photo` that looks at Cancel, up to the moment the finished photo would take its name: after that the job is
/// done (a file it replaced is gone then, so the new one must stay; code review, 21 Dec 2026).
pub fn run_photo_cancel(job: &PhotoJob, cancel: &std::sync::atomic::AtomicBool) -> std::result::Result<PhotoOutcome, Error> {
    let check = || if cancel.load(std::sync::atomic::Ordering::Relaxed) { Err(crate::CANCELLED.to_string()) } else { Ok(()) };
    let temp = PathBuf::from(format!("{}.fvcrop.tmp", job.dst.display()));
    let r = (|| -> std::result::Result<PhotoOutcome, String> {
        check()?;
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        let ext = job.dst.extension().map(|e| e.to_string_lossy().to_string()).unwrap_or_default();
        let fmt = container(&ext).ok_or("Windows can't save this file type (JPG, PNG, BMP and TIFF can be saved)")?;
        let same_type = job.src.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()) == Some(ext.to_ascii_lowercase()) || (fmt == GUID_ContainerFormatJpeg && matches!(job.src.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).as_deref(), Some("jpg" | "jpeg" | "jfif" | "jpe")));
        let details = same_type && fmt == GUID_ContainerFormatJpeg;
        let made = unsafe { write(job, &temp, &fmt, details) };
        let (w, h, kept) = match made {
            Ok(x) => x,
            Err(e) if details => {
                // details Windows can't write back: the picture matters more
                let _ = std::fs::remove_file(&temp);
                let _ = e;
                unsafe { write(job, &temp, &fmt, false) }.map_err(|e| plain(&e, "The photo couldn't be saved"))?
            }
            Err(e) => return Err(plain(&e, "The photo couldn't be saved")),
        };
        // read back to check it
        let (cw, ch) = unsafe { size_of(&temp) }.map_err(|e| plain(&e, "The new photo wasn't saved correctly"))?;
        if (cw, ch) != (w, h) {
            return Err("The new photo wasn't saved correctly".into());
        }
        check()?;
        crate::put_in_place(&temp, &job.dst, "The new photo can't be saved under that name")?;
        Ok(PhotoOutcome { path: job.dst.clone(), width: w, height: h, bytes: std::fs::metadata(&job.dst).map(|m| m.len()).unwrap_or(0), kept_details: kept })
    })();
    if r.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    r.map_err(Error::from_text)
}

fn plain(e: &windows::core::Error, what: &str) -> String {
    let c = e.code().0 as u32;
    let why = match c {
        0x88982F50 | 0x88982F07 => "Windows can't open this kind of photo",
        0x88982F60 | 0x88982F61 | 0x88982F72 => "the photo is damaged",
        0x80070005 => "Windows won't allow writing there",
        0x80070070 => "the disk is full",
        0x80070020 => "another app is using the file",
        0x80070002 | 0x80070003 => "the file isn't there",
        _ => "Windows' imaging tools reported an error",
    };
    format!("{what}: {why} [0x{c:08X} {}]", e.message())
}

unsafe fn frame_is_tiff(d: &IWICBitmapDecoder) -> bool {
    unsafe { d.GetContainerFormat() }.is_ok_and(|c| c == GUID_ContainerFormatTiff)
}

unsafe fn size_of(p: &Path) -> Result<(u32, u32)> {
    unsafe {
        let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let dec = wic.CreateDecoderFromFilename(&HSTRING::from(p.as_os_str()), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)?;
        let f = dec.GetFrame(0)?;
        let (mut w, mut h) = (0u32, 0u32);
        f.GetSize(&mut w, &mut h)?;
        Ok((w, h))
    }
}

/// The photo's own orientation (EXIF 1..8; 1 when it has none).
pub unsafe fn orientation(frame: &IWICBitmapFrameDecode) -> u16 {
    unsafe {
        let Ok(q) = frame.GetMetadataQueryReader() else { return 1 };
        for name in ["System.Photo.Orientation", "/app1/ifd/{ushort=274}", "/ifd/{ushort=274}"] {
            let mut v = PROPVARIANT::default();
            if q.GetMetadataByName(&HSTRING::from(name), &mut v).is_ok() {
                if let Ok(o) = u16::try_from(&v) {
                    if (1..=8).contains(&o) {
                        return o;
                    }
                }
                if let Ok(o) = u32::try_from(&v) {
                    if (1..=8).contains(&o) {
                        return o as u16;
                    }
                }
            }
        }
        1
    }
}

/// A JPEG whose colour is stored at half size (4:2:0 or 4:2:2), as cameras and phones write them.
unsafe fn source_halves_colour(frame: &IWICBitmapFrameDecode) -> bool {
    unsafe {
        let Ok(j) = frame.cast::<IWICJpegFrameDecode>() else { return false };
        let mut h = WICJpegFrameHeader::default();
        if j.GetFrameHeader(&mut h).is_err() {
            return false;
        }
        h.SampleFactors != WIC_JPEG_SAMPLE_FACTORS_THREE_444 && h.SampleFactors != WIC_JPEG_SAMPLE_FACTORS_ONE
    }
}

unsafe fn has_alpha(wic: &IWICImagingFactory, pf: &GUID) -> bool {
    unsafe {
        let Ok(info) = wic.CreateComponentInfo(pf) else { return false };
        let Ok(pi) = info.cast::<IWICPixelFormatInfo2>() else { return false };
        pi.SupportsTransparency().map(|b| b.as_bool()).unwrap_or(false)
    }
}

/// What a TIFF says about itself (dates, camera, author, dots per inch) into the new one: a turn or a crop dropped it all
/// (second code review, M5). The picture is stored upright, so its own orientation doesn't go along.
pub unsafe fn keep_tiff_notes(from: &IWICBitmapFrameDecode, to: &IWICBitmapFrameEncode, quarter: bool) {
    unsafe {
        let (mut x, mut y) = (0f64, 0f64);
        if from.GetResolution(&mut x, &mut y).is_ok() && x > 0.0 && y > 0.0 {
            let _ = if quarter { to.SetResolution(y, x) } else { to.SetResolution(x, y) };
        }
        let (Ok(r), Ok(w)) = (from.GetMetadataQueryReader(), to.GetMetadataQueryWriter()) else { return };
        // description, make, model, software, date, artist, copyright; then whole blocks: camera, place, texts
        for name in ["{ushort=270}", "{ushort=271}", "{ushort=272}", "{ushort=305}", "{ushort=306}", "{ushort=315}", "{ushort=33432}", "exif", "gps", "xmp", "iptc"] {
            let name = HSTRING::from(format!("/ifd/{name}"));
            let mut v = PROPVARIANT::default();
            if r.GetMetadataByName(&name, &mut v).is_ok() {
                let _ = w.SetMetadataByName(&name, &v);
            }
        }
    }
}

unsafe fn write(job: &PhotoJob, temp: &Path, fmt: &GUID, details: bool) -> Result<(u32, u32, bool)> {
    unsafe {
        let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let dec = wic.CreateDecoderFromFilename(&HSTRING::from(job.src.as_os_str()), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)?;
        let frame = dec.GetFrame(0)?;
        let orient = orientation(&frame);
        let mut pf = frame.GetPixelFormat()?;
        let alpha = has_alpha(&wic, &pf) || pf == GUID_WICPixelFormat8bppIndexed || pf == GUID_WICPixelFormat4bppIndexed || pf == GUID_WICPixelFormat1bppIndexed || pf == GUID_WICPixelFormat2bppIndexed;
        // decoded once into memory (a turn straight over a decoder decodes the file again for every strip)
        let mut source: IWICBitmapSource = frame.cast()?;
        let flatten = job.on_white && alpha;
        // (a see-through picture of 16 bits a colour keeps them in a PNG or TIFF; it became 8: code review, 21 Dec 2026)
        let deep = [GUID_WICPixelFormat64bppRGBA, GUID_WICPixelFormat64bppBGRA].contains(&pf) && [GUID_ContainerFormatPng, GUID_ContainerFormatTiff].contains(fmt);
        if flatten || alpha && pf != GUID_WICPixelFormat32bppBGRA && !deep {
            let conv = wic.CreateFormatConverter()?;
            let want = if flatten { GUID_WICPixelFormat32bppPBGRA } else { GUID_WICPixelFormat32bppBGRA };
            conv.Initialize(&source, &want, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
            source = conv.cast()?;
            pf = want;
        }
        let mem = wic.CreateBitmapFromSource(&source, WICBitmapCacheOnLoad)?;
        let mut source: IWICBitmapSource = mem.cast()?;
        if flatten {
            // colours stored times their see-through-ness: putting a pixel on white is adding what is missing
            let (mut w, mut h) = (0u32, 0u32);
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
            let conv = wic.CreateFormatConverter()?;
            conv.Initialize(&mem, &GUID_WICPixelFormat24bppBGR, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
            source = conv.cast()?;
            pf = GUID_WICPixelFormat24bppBGR;
        }
        // upright: the file's own orientation, then the viewer's turn (one step each: no mixed flags)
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
        let mut all: Vec<WICBitmapTransformOptions> = steps.to_vec();
        match job.turn % 360 {
            90 => all.push(WICBitmapTransformRotate90),
            180 => all.push(WICBitmapTransformRotate180),
            270 => all.push(WICBitmapTransformRotate270),
            _ => {}
        }
        let quarter = all.iter().filter(|t| **t == WICBitmapTransformRotate90 || **t == WICBitmapTransformRotate270).count() % 2 == 1;
        for t in all {
            let rot = wic.CreateBitmapFlipRotator()?;
            rot.Initialize(&source, t)?;
            source = rot.cast()?;
        }
        let (mut fw, mut fh) = (0u32, 0u32);
        source.GetSize(&mut fw, &mut fh)?;
        let (mut x, mut y, mut w, mut h) = (0u32, 0u32, fw, fh);
        if let Some(c) = job.crop {
            x = ((c[0] * fw as f64).round().max(0.0) as u32).min(fw - 1);
            y = ((c[1] * fh as f64).round().max(0.0) as u32).min(fh - 1);
            w = ((c[2] * fw as f64).round().max(1.0) as u32).min(fw - x);
            h = ((c[3] * fh as f64).round().max(1.0) as u32).min(fh - y);
            let clip = wic.CreateBitmapClipper()?;
            clip.Initialize(&source, &WICRect { X: x as i32, Y: y as i32, Width: w as i32, Height: h as i32 })?;
            source = clip.cast()?;
        }
        let _ = (x, y);

        let stream = wic.CreateStream()?;
        stream.InitializeFromFilename(&HSTRING::from(temp.as_os_str()), GENERIC_WRITE.0)?;
        let enc = wic.CreateEncoder(fmt, std::ptr::null())?;
        enc.Initialize(&stream, WICBitmapEncoderNoCache)?;
        let mut fe = None;
        let mut bag: Option<IPropertyBag2> = None;
        enc.CreateNewFrame(&mut fe, &mut bag)?;
        let fe = fe.unwrap();
        if *fmt == GUID_ContainerFormatJpeg {
            if let Some(bag) = &bag {
                let name: Vec<u16> = "ImageQuality\0".encode_utf16().collect();
                let opt = PROPBAG2 { pstrName: PWSTR(name.as_ptr() as *mut u16), ..Default::default() };
                let val = VARIANT::from(0.95f32);
                let _ = bag.Write(1, &opt, &val);
                // Colour stored at full sharpness unless the original itself stores it at half (phone photos do):
                // Windows' default halves it, which smears coloured edges of drawings, screenshots and text.
                if !source_halves_colour(&frame) {
                    let mut name: Vec<u16> = "JpegYCrCbSubsampling".encode_utf16().collect();
                    name.push(0);
                    let opt = PROPBAG2 { pstrName: PWSTR(name.as_ptr() as *mut u16), ..Default::default() };
                    let val = VARIANT::from(WICJpegYCrCbSubsampling444.0 as u8);
                    let _ = bag.Write(1, &opt, &val);
                }
            }
        }
        fe.Initialize(bag.as_ref())?;
        let mut kept = false;
        if details {
            // date taken, camera, place... stay; the picture is stored upright and the small preview inside the file
            // (still of the whole photo) goes
            let copied = (|| -> Result<()> {
                let reader: IWICMetadataBlockReader = frame.cast()?;
                let writer: IWICMetadataBlockWriter = fe.cast()?;
                writer.InitializeFromBlockReader(&reader)?;
                let q = fe.GetMetadataQueryWriter()?;
                let one = PROPVARIANT::from(1u16);
                let _ = q.SetMetadataByName(&HSTRING::from("/app1/ifd/{ushort=274}"), &one);
                let _ = q.RemoveMetadataByName(&HSTRING::from("/app1/thumb/"));
                Ok(())
            })();
            copied?;
            kept = true;
        }
        fe.SetSize(w, h)?;
        if *fmt == GUID_ContainerFormatTiff && frame_is_tiff(&dec) {
            keep_tiff_notes(&frame, &fe, quarter);
        }
        let mut want = pf;
        fe.SetPixelFormat(&mut want)?;
        // the colour profile, where Windows can write it
        let mut count = 0u32;
        if frame.GetColorContexts(&mut [], &mut count).is_ok() && count > 0 {
            let mut ctxs: Vec<Option<IWICColorContext>> = Vec::new();
            for _ in 0..count {
                ctxs.push(wic.CreateColorContext().ok());
            }
            let mut got = 0u32;
            if frame.GetColorContexts(&mut ctxs, &mut got).is_ok() && got > 0 {
                let _ = fe.SetColorContexts(&ctxs[..got as usize]);
            }
        }
        if want != pf {
            // the type can't hold this pixel format: converted to the one it took
            let conv = wic.CreateFormatConverter()?;
            conv.Initialize(&source, &want, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeMedianCut)?;
            source = conv.cast()?;
        }
        fe.WriteSource(&source, std::ptr::null())?;
        fe.Commit()?;
        enc.Commit()?;
        Ok((w, h, kept))
    }
}
