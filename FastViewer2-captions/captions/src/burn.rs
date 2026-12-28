// Captions drawn into the pictures of a copy (1.x's Burn.cs CaptionPainter): white text on a #C0000000 box with the
// look's corner radius, SemiBold, at most 4 lines and 88% of the width, the English under it (#E6E6E6, regular,
// 0.88 size, at most 3 lines); size = the Subtitle size setting x min(height, 1.1 x width), so an upright phone
// video gets text sized for its width; 4.5% above the bottom (or below the top for a line marked "top"). Each line
// is drawn once (Direct2D + DirectWrite into a bitmap, on the processor) and blended into every picture it covers.
// New: the file's italic / bold / underline / colour runs are drawn, overlapping lines pick the newest one on.
//
// Phase 4c hooks it into the engine's picture path (`video::Sink` there): either `paint` on BGRA pictures in memory,
// or `picture_at` and composite the premultiplied bitmap on the graphics card.
use crate::clock::CueTrack;
use crate::subs::Cue;
use windows::{
    Win32::{
        Foundation::*,
        Graphics::{Direct2D::Common::*, Direct2D::*, DirectWrite::*, Dxgi::Common::*, Imaging::*},
        System::Com::*,
    },
    core::*,
};

/// How burned captions look (what the app's subtitles look like now).
#[derive(Clone, Debug)]
pub struct BurnStyle {
    /// Of the picture's height: 0.027 / 0.035 / 0.046 for Small / Medium / Large (1.x's SubSizes).
    pub size: f64,
    /// Font family (the look's UI font; must be installed or in `collection`).
    pub family: String,
    /// The look's control corner radius (1.x: Radius.Control, scaled by size / 22).
    pub radius: f64,
    /// Show the original / the English (one of them at least).
    pub original: bool,
    pub english: bool,
    /// Where `family` is when it isn't installed (the app's built-in Inter); None: Windows' own fonts.
    pub collection: Option<IDWriteFontCollection>,
}

impl Default for BurnStyle {
    fn default() -> BurnStyle {
        BurnStyle { size: 0.035, family: "Segoe UI".into(), radius: 4.0, original: true, english: true, collection: None }
    }
}

/// One drawn line: premultiplied BGRA, `w` x `h`, to be put at (x, y) of the picture.
#[derive(Clone, Debug)]
pub struct Painted {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
    pub bgra: Vec<u8>,
}

pub struct Burner {
    track: CueTrack,
    start: f64,
    style: BurnStyle,
    any_english: bool,
    current: Option<(usize, u32, u32)>,
    picture: Option<Painted>,
    d2d: ID2D1Factory,
    dw: IDWriteFactory,
    wic: IWICImagingFactory,
    /// Pictures that got text; different lines drawn (tests).
    pub painted: usize,
    pub lines: usize,
}

impl Burner {
    /// `start` = where in the video the copy begins (seconds): picture times given to `paint` count from there.
    pub fn new(cues: &[Cue], start: f64, style: BurnStyle) -> std::result::Result<Burner, String> {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let d2d: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_MULTI_THREADED, None).map_err(|e| format!("Direct2D [{e:?}]"))?;
            let dw: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).map_err(|e| format!("DirectWrite [{e:?}]"))?;
            let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).map_err(|e| format!("WIC [{e:?}]"))?;
            Ok(Burner {
                any_english: cues.iter().any(|c| c.en.as_ref().is_some_and(|e| !e.is_empty())),
                track: CueTrack::new(cues.to_vec()),
                start,
                style,
                current: None,
                picture: None,
                d2d,
                dw,
                wic,
                painted: 0,
                lines: 0,
            })
        }
    }

    /// The drawn line for a picture `t` seconds into the copy (None: no line then).
    pub fn picture_at(&mut self, t: f64, w: u32, h: u32) -> Option<&Painted> {
        let at = self.start + t;
        let line = self.track.at(at).line();
        let key = line.map(|i| (i, w, h));
        if key != self.current {
            self.current = key;
            self.picture = None;
            if let Some(i) = line {
                let c = self.track.cues()[i].clone();
                let en = if self.style.english { c.en.clone().filter(|e| !e.is_empty()) } else { None };
                let show_orig = self.style.original || en.is_none();
                // only English wanted, and this line has none yet: nothing
                if !(!self.style.original && en.is_none() && self.any_english) {
                    self.picture = self.draw(if show_orig { Some(&c) } else { None }, en.as_deref(), c.top, w, h).ok().flatten();
                    if self.picture.is_some() {
                        self.lines += 1;
                    }
                }
            }
        }
        self.picture.as_ref()
    }

    /// Blends the line for picture time `t` into a BGRA picture in memory (`stride` bytes a row).
    pub fn paint(&mut self, px: &mut [u8], w: u32, h: u32, stride: usize, t: f64) {
        let Some(p) = self.picture_at(t, w, h) else { return };
        let p = p.clone();
        blend(px, w, h, stride, &p);
        self.painted += 1;
    }

    fn layout(&self, text: &str, bold: bool, size: f32, room: f32, lines: u32, cue: Option<&Cue>) -> std::result::Result<(IDWriteTextLayout, f32, f32), String> {
        unsafe {
            let family = HSTRING::from(self.style.family.as_str());
            let fmt = self
                .dw
                .CreateTextFormat(&family, self.style.collection.as_ref(), if bold { DWRITE_FONT_WEIGHT_SEMI_BOLD } else { DWRITE_FONT_WEIGHT_NORMAL }, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size, w!(""))
                .map_err(|e| e.to_string())?;
            fmt.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER).ok();
            fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP).ok();
            let wide: Vec<u16> = text.encode_utf16().collect();
            // one line's height, for "at most n lines"
            let probe = self.dw.CreateTextLayout(&[b'A' as u16], &fmt, room, 10000.0).map_err(|e| e.to_string())?;
            let mut m = DWRITE_TEXT_METRICS::default();
            probe.GetMetrics(&mut m).ok();
            let line_h = m.height.max(1.0);
            let lay = self.dw.CreateTextLayout(&wide, &fmt, room, line_h * lines as f32 + 0.5).map_err(|e| e.to_string())?;
            let sign = self.dw.CreateEllipsisTrimmingSign(&fmt).ok();
            let trim = DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_WORD, delimiter: 0, delimiterCount: 0 };
            lay.SetTrimming(&trim, sign.as_ref()).ok();
            if let Some(c) = cue {
                for s in &c.styles {
                    let r = DWRITE_TEXT_RANGE { startPosition: s.start, length: s.len };
                    if s.italic {
                        lay.SetFontStyle(DWRITE_FONT_STYLE_ITALIC, r).ok();
                    }
                    if s.bold {
                        lay.SetFontWeight(DWRITE_FONT_WEIGHT_BOLD, r).ok();
                    }
                    if s.underline {
                        lay.SetUnderline(true, r).ok();
                    }
                }
            }
            let mut m = DWRITE_TEXT_METRICS::default();
            lay.GetMetrics(&mut m).ok();
            Ok((lay, m.width, m.height.min(line_h * lines as f32)))
        }
    }

    fn draw(&self, cue: Option<&Cue>, en: Option<&str>, top: bool, w: u32, h: u32) -> std::result::Result<Option<Painted>, String> {
        let f = (self.style.size * (h as f64).min(w as f64 * 1.1)).max(12.0) as f32;
        let (pad_x, pad_top, pad_bottom) = (f * 0.42, f * 0.14, f * 0.22);
        let room = (w as f32 * 0.88 - 2.0 * pad_x).max(40.0);
        let ft = match cue {
            Some(c) => Some(self.layout(&c.text, true, f, room, 4, Some(c))?),
            None => None,
        };
        let fe = match en {
            Some(e) => Some(self.layout(e, false, f * 0.88, room, 3, None)?),
            None => None,
        };
        let gap = if ft.is_some() && fe.is_some() { f * 0.1 } else { 0.0 };
        let text_w = ft.as_ref().map(|x| x.1).unwrap_or(0.0).max(fe.as_ref().map(|x| x.1).unwrap_or(0.0));
        let text_h = ft.as_ref().map(|x| x.2).unwrap_or(0.0) + gap + fe.as_ref().map(|x| x.2).unwrap_or(0.0);
        let bw = w.min((text_w + 2.0 * pad_x).ceil() as u32);
        let bh = h.min((text_h + pad_top + pad_bottom).ceil() as u32);
        if bw < 2 || bh < 2 {
            return Ok(None);
        }
        unsafe {
            let bmp = self.wic.CreateBitmap(bw, bh, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad).map_err(|e| e.to_string())?;
            let props = D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                dpiX: 96.0,
                dpiY: 96.0,
                ..Default::default()
            };
            let rt = self.d2d.CreateWicBitmapRenderTarget(&bmp, &props).map_err(|e| e.to_string())?;
            rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let back = rt.CreateSolidColorBrush(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0xC0 as f32 / 255.0 }, None).map_err(|e| e.to_string())?;
            let white = rt.CreateSolidColorBrush(&D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 1.0 }, None).map_err(|e| e.to_string())?;
            let light = rt.CreateSolidColorBrush(&D2D1_COLOR_F { r: 0xE6 as f32 / 255.0, g: 0xE6 as f32 / 255.0, b: 0xE6 as f32 / 255.0, a: 1.0 }, None).map_err(|e| e.to_string())?;
            // colour runs: a brush per colour as the run's drawing effect
            if let (Some(c), Some((lay, _, _))) = (cue, ft.as_ref()) {
                for s in c.styles.iter().filter(|s| s.color.is_some()) {
                    let v = s.color.unwrap();
                    let col = D2D1_COLOR_F { r: ((v >> 16) & 255) as f32 / 255.0, g: ((v >> 8) & 255) as f32 / 255.0, b: (v & 255) as f32 / 255.0, a: 1.0 };
                    if let Ok(b) = rt.CreateSolidColorBrush(&col, None) {
                        let _ = lay.SetDrawingEffect(&b, DWRITE_TEXT_RANGE { startPosition: s.start, length: s.len });
                    }
                }
            }
            rt.BeginDraw();
            rt.Clear(Some(&D2D1_COLOR_F::default()));
            let r = ((bw.min(bh) as f64 / 2.0).min(self.style.radius * f as f64 / 22.0)) as f32;
            rt.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: D2D_RECT_F { left: 0.0, top: 0.0, right: bw as f32, bottom: bh as f32 }, radiusX: r, radiusY: r }, &back);
            let x = (bw as f32 - room) / 2.0;
            let mut y = pad_top;
            if let Some((lay, _, th)) = &ft {
                rt.DrawTextLayout(windows_numerics::Vector2 { X: x, Y: y }, lay, &white, D2D1_DRAW_TEXT_OPTIONS_NONE);
                y += th + gap;
            }
            if let Some((lay, _, _)) = &fe {
                rt.DrawTextLayout(windows_numerics::Vector2 { X: x, Y: y }, lay, &light, D2D1_DRAW_TEXT_OPTIONS_NONE);
            }
            rt.EndDraw(None, None).map_err(|e| e.to_string())?;
            let mut bgra = vec![0u8; (bw * bh * 4) as usize];
            bmp.CopyPixels(std::ptr::null(), bw * 4, &mut bgra).map_err(|e| e.to_string())?;
            let margin = 4u32.max((h as f64 * 0.045) as u32);
            let px = (w.saturating_sub(bw)) / 2;
            let py = if top { margin.min(h - bh) } else { h.saturating_sub(bh + margin) };
            Ok(Some(Painted { x: px, y: py, w: bw, h: bh, bgra }))
        }
    }
}

/// Premultiplied "over" of `p` onto a BGRA picture.
pub fn blend(px: &mut [u8], w: u32, h: u32, stride: usize, p: &Painted) {
    let cols = p.w.min(w.saturating_sub(p.x)) as usize;
    let rows = p.h.min(h.saturating_sub(p.y)) as usize;
    for y in 0..rows {
        let src = &p.bgra[y * p.w as usize * 4..];
        let d0 = (p.y as usize + y) * stride + p.x as usize * 4;
        let dst = &mut px[d0..d0 + cols * 4];
        for x in 0..cols {
            let a = src[x * 4 + 3] as u32;
            if a == 0 {
                continue;
            }
            let rest = 255 - a;
            for k in 0..3 {
                let v = src[x * 4 + k] as u32 + (dst[x * 4 + k] as u32 * rest + 127) / 255;
                dst[x * 4 + k] = v.min(255) as u8;
            }
            dst[x * 4 + 3] = 255;
        }
    }
}

/// Writes a BGRA picture as PNG (tests).
pub fn save_png(path: &std::path::Path, px: &[u8], w: u32, h: u32) -> std::result::Result<(), String> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).map_err(|e| e.to_string())?;
        let stream = wic.CreateStream().map_err(|e| e.to_string())?;
        stream.InitializeFromFilename(&HSTRING::from(path.as_os_str()), GENERIC_WRITE.0).map_err(|e| e.to_string())?;
        let enc = wic.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null()).map_err(|e| e.to_string())?;
        enc.Initialize(&stream, WICBitmapEncoderNoCache).map_err(|e| e.to_string())?;
        let mut frame = None;
        enc.CreateNewFrame(&mut frame, std::ptr::null_mut()).map_err(|e| e.to_string())?;
        let frame = frame.ok_or("no frame")?;
        frame.Initialize(None).map_err(|e| e.to_string())?;
        frame.SetSize(w, h).map_err(|e| e.to_string())?;
        let mut fmt = GUID_WICPixelFormat32bppBGRA;
        frame.SetPixelFormat(&mut fmt).map_err(|e| e.to_string())?;
        frame.WritePixels(h, w * 4, px).map_err(|e| e.to_string())?;
        frame.Commit().map_err(|e| e.to_string())?;
        enc.Commit().map_err(|e| e.to_string())?;
        Ok(())
    }
}
