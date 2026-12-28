// The picture pipeline: decode on the graphics card -> video processor (the visible part, a crop, a turn, a smaller
// size, colours) -> the H.264 encoder (encode_range) or pixels in memory (pixel_frames, for GIFs).
use crate::mf::{self, Format, Processor, ReadBack, Sub, VDev, VideoReader};
use crate::mp4::{Movie, Track};
use crate::venc::{EncSpec, Encoder};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use windows::Win32::{
    Foundation::RECT,
    Graphics::{Direct3D11::*, Dxgi::Common::*},
    Media::MediaFoundation::*,
};

/// How a decoded picture becomes the picture that is saved.
#[derive(Clone, Copy, Debug)]
pub struct Geo {
    /// The part of the decoded texture that is used.
    pub src: RECT,
    /// Clockwise turn applied (the file's own plus the viewer's).
    pub rot: u32,
    pub out_w: u32,
    pub out_h: u32,
    /// The picture as shown, before cropping and shrinking.
    pub shown_w: u32,
    pub shown_h: u32,
    /// Nothing changes: the stored picture goes through as it is.
    pub plain: bool,
}

/// `file_rot`: the file's own turn (clockwise); `turn`: the viewer's turn on top; `crop`: x, y, width, height as
/// 0..1 of the picture as shown; `max_short` / `max_long`: shrink until the sides are at most this (0 = keep).
/// `even`: H.264 wants even sizes.
/// The pixels a crop (fractions x, y, w, h of the picture as shown, `tw` x `th`) takes: x, y, w, h. Round 6 (6 Dec
/// 2026 report: a crop left thin lines of the dark bands at the edges): each side is rounded INTO the frame, so a frame
/// drawn on a dark band's edge never takes in part of a row or column outside it (round 5 rounded the start and the
/// size apart, which could put the far side a pixel further out); within a quarter of a pixel counts as on it. Even
/// sizes (H.264) give up the last row / column, again inside the frame.
pub fn crop_pixels(c: [f64; 4], tw: u32, th: u32, even: bool) -> (u32, u32, u32, u32) {
    const ON: f64 = 0.25;
    let side = |a: f64, b: f64, n: u32| -> (u32, u32) {
        let lo = ((a * n as f64 - ON).ceil().max(0.0) as u32).min(n.saturating_sub(2));
        let hi = ((((a + b) * n as f64) + ON).floor().max(0.0) as u32).min(n).max(lo + 2);
        let hi = hi.min(n);
        let mut w = hi.saturating_sub(lo).max(2);
        if even {
            w &= !1;
        }
        (lo, w.max(2).min(n - lo))
    };
    let (cx, cw) = side(c[0], c[2], tw);
    let (cy, ch) = side(c[1], c[3], th);
    (cx, cy, cw, ch)
}

pub fn geometry(f: &Format, file_rot: u32, turn: u32, crop: Option<[f64; 4]>, max_short: u32, max_long: u32, even: bool) -> Geo {
    let rot = (file_rot + turn) % 360;
    let (sw, sh) = f.stored();
    let sideways = rot == 90 || rot == 270;
    let (tw, th) = if sideways { (sh, sw) } else { (sw, sh) };
    let (mut cx, mut cy, mut cw, mut ch) = (0u32, 0u32, tw, th);
    if let Some(c) = crop {
        (cx, cy, cw, ch) = crop_pixels(c, tw, th, even);
    }
    if even {
        cw &= !1;
        ch &= !1;
    }
    let (cw, ch) = (cw.max(2), ch.max(2));
    // the same part in the stored picture (before the turn)
    let (sx, sy, pw, ph) = match rot {
        90 => (cy, sh.saturating_sub(cx + cw), ch, cw),
        180 => (sw.saturating_sub(cx + cw), sh.saturating_sub(cy + ch), cw, ch),
        270 => (sw.saturating_sub(cy + ch), cx, ch, cw),
        _ => (cx, cy, cw, ch),
    };
    let src = RECT { left: f.crop.left + sx as i32, top: f.crop.top + sy as i32, right: f.crop.left + (sx + pw) as i32, bottom: f.crop.top + (sy + ph) as i32 };
    // pixels that aren't square (old camcorder files): made square in the copy
    let par = if f.par.0 > 0 && f.par.1 > 0 && f.par.0 != f.par.1 { f.par.0 as f64 / f.par.1 as f64 } else { 1.0 };
    let (mut ow, mut oh) = if sideways { (cw as f64, ch as f64 * par) } else { (cw as f64 * par, ch as f64) };
    let mut shrink = 1.0f64;
    if max_short > 0 {
        shrink = shrink.min(max_short as f64 / ow.min(oh));
    }
    if max_long > 0 {
        shrink = shrink.min(max_long as f64 / ow.max(oh));
    }
    if shrink < 1.0 {
        ow *= shrink;
        oh *= shrink;
    }
    let fix = |v: f64| -> u32 {
        let v = v.round().max(2.0) as u32;
        if even { v & !1 } else { v }
    };
    let (out_w, out_h) = (fix(ow).max(2), fix(oh).max(2));
    let plain = rot == 0 && crop.is_none() && out_w == sw && out_h == sh && par == 1.0;
    Geo { src, rot, out_w, out_h, shown_w: tw, shown_h: th, plain }
}

/// Which pictures of a stretch are kept, and when each is shown in the copy.
#[derive(Clone, Copy, Debug)]
pub struct Pace {
    /// Leave pictures out evenly, down to about this many a second (0 = keep all).
    pub max_fps: f64,
    /// This many times as fast (1 = as it is).
    pub speed: f64,
}

/// One kept picture: when it is shown in the copy and for how long (seconds), and its time in the original.
#[derive(Clone, Copy, Debug)]
pub struct Kept {
    pub at: f64,
    pub dur: f64,
    pub src_time: f64,
}

pub struct FrameJob<'a> {
    pub src: &'a Path,
    pub track: Option<&'a Track>,
    /// Pictures from `from` on (true time, seconds), up to and including `to`, or up to but not including `to`.
    pub from: f64,
    pub to: f64,
    pub to_inclusive: bool,
    pub turn: u32,
    /// The pictures as they are stored, the file's own turn NOT applied (a part joined to copied pictures: the
    /// track's turn tag turns them all alike).
    pub as_stored: bool,
    pub crop: Option<[f64; 4]>,
    pub max_short: u32,
    pub max_long: u32,
    pub pace: Pace,
    /// The exact picture times expected (a cut joined to a copied part): any other set of pictures is an error.
    pub expect: Option<&'a [f64]>,
    pub cancel: &'a AtomicBool,
}

pub struct Pumped {
    pub kept: Vec<Kept>,
    pub geo: Geo,
    pub fmt: Format,
    pub out_fps: f64,
    pub toned: &'static str,
    pub hardware_decode: bool,
}

const EPS: f64 = 0.0005;

/// What each kept picture is drawn into, and where it goes after.
pub trait Sink {
    fn begin(&mut self, d: &VDev, fmt: &Format, geo: &Geo, fps: (u32, u32)) -> Result<(), String>;
    /// A texture to draw the next picture into (with the sample that owns it, if any).
    fn target(&mut self, d: &VDev) -> Result<(Option<IMFSample>, ID3D11Texture2D), String>;
    /// The picture is drawn: out time and length in seconds.
    fn emit(&mut self, d: &VDev, sample: Option<IMFSample>, tex: &ID3D11Texture2D, at: f64, dur: f64) -> Result<(), String>;
    /// The colour space and format the video processor writes.
    fn colour(&self, fmt: &Format) -> (DXGI_COLOR_SPACE_TYPE, DXGI_FORMAT);
    fn even(&self) -> bool {
        true
    }
    /// A picture shown several steps of a slowed copy's rate is written once per step (a file's frame rate is its
    /// pictures a second: an encoded copy keeps the original's). Pictures for the screen (GIF, tests) keep one.
    fn repeats(&self) -> bool {
        false
    }
    /// The original's time of the picture `emit` gets next (burned-in captions go by it).
    fn src_time(&mut self, _t: f64) {}
}

/// Hands one kept picture to the sink, shown `dur` seconds. In a slowed copy (`step` > 0) for a sink that repeats:
/// once per step of the copy's rate, the same picture again from the pool (the next one isn't copied in yet), each
/// standing for its own part of the original's time.
#[allow(clippy::too_many_arguments)]
fn emit_kept(d: &VDev, sink: &mut dyn Sink, vp: &mut Processor, pool: &ID3D11Texture2D, geo: &Geo, kept: &mut Vec<Kept>, held: (Option<IMFSample>, ID3D11Texture2D, f64, f64), dur: f64, step: f64, speed: f64) -> Result<(), String> {
    let io = |e: windows::core::Error, what: &str| format!("{what} [0x{:08X} {}]", e.code().0 as u32, e.message());
    let (hs, htex, hat, hsrc) = held;
    let k = if step > 0.0 && sink.repeats() { (dur / step).round().max(1.0) as u32 } else { 1 };
    sink.src_time(hsrc);
    if k <= 1 {
        sink.emit(d, hs, &htex, hat, dur)?;
        kept.push(Kept { at: hat, dur, src_time: hsrc });
        return Ok(());
    }
    sink.emit(d, hs, &htex, hat, step)?;
    kept.push(Kept { at: hat, dur: step, src_time: hsrc });
    for j in 1..k {
        let (ts, tex) = sink.target(d)?;
        vp.blt(d, pool, geo.src, &tex, geo.out_w, geo.out_h, geo.rot).map_err(|e| io(e, "Processing a picture on the graphics card failed"))?;
        let at = hat + j as f64 * step;
        sink.src_time(hsrc + j as f64 * step * speed);
        sink.emit(d, ts, &tex, at, step)?;
        kept.push(Kept { at, dur: step, src_time: hsrc + j as f64 * step * speed });
    }
    Ok(())
}

/// The frame rate of a copy at `speed` (not 1) of a `fps` video. Round 6 (6 Dec 2026 report: a saved clip came out
/// at 30 fps from a 24 fps original; every save must keep the original frame rate): the original's rate.
/// Faster leaves pictures out evenly, slower shows each picture longer: no picture is made up. Before (and 1.32.1):
/// fps x speed up to 60, every picture kept (a 24 fps video at 1.25x became 30 fps). `FV_SPEED_FPS_OLD=1`: before.
pub fn sped_fps(fps: f64, speed: f64) -> f64 {
    if std::env::var_os("FV_SPEED_FPS_OLD").is_some() {
        (fps * speed).min(fps.max(60.0))
    } else {
        fps
    }
}

fn frame_rate(fmt: &Format, fps: f64) -> (u32, u32) {
    // the file's own exact rate when it is that one, else to a thousandth
    let own = fmt.fps_ratio.0 as f64 / fmt.fps_ratio.1.max(1) as f64;
    if (own - fps).abs() < 0.01 && fmt.fps_ratio.0 < 1_000_000 {
        return fmt.fps_ratio;
    }
    let near = fps.round();
    if (fps - near).abs() < 0.005 {
        return (near.max(1.0) as u32, 1);
    }
    for (n, d) in [(24000u32, 1001u32), (30000, 1001), (60000, 1001), (120000, 1001)] {
        if (fps - n as f64 / d as f64).abs() < 0.005 {
            return (n, d);
        }
    }
    ((fps * 1000.0).round().max(1.0) as u32, 1000)
}

/// Decodes the stretch and hands every kept picture to the sink. `progress` gets 0..1.
pub fn pump(job: &FrameJob, sink: &mut dyn Sink, progress: &mut dyn FnMut(f64)) -> Result<Pumped, String> {
    let d = mf::dev().ok_or("This PC's graphics card can't be used for video (no Direct3D 11 video device)")?;
    let mut r = VideoReader::open(job.src, d, job.track)?;
    let io = |e: windows::core::Error, what: &str| format!("{what} [0x{:08X} {}]", e.code().0 as u32, e.message());
    if job.from > 0.0005 {
        // the decoder starts at the key frame before (the pictures before `from` are dropped). With the file's own
        // table: the last key frame SHOWN at or before `from`. (Windows picks by storage order: a picture shown just
        // before a key frame but stored after it, HEVC's "leading" pictures, would be skipped with the key frame
        // after it as the starting point.)
        let key = job.track.and_then(|t| (0..t.samples.len()).filter(|&i| t.samples[i].sync && t.pts(i) <= job.from + EPS).map(|i| t.pts(i)).fold(None, |m: Option<f64>, x| Some(m.map_or(x, |y| y.max(x)))));
        let to = match key {
            Some(k) => k,
            None => job.from - 0.02,
        };
        if to > 0.0005 {
            r.seek(to.max(0.0)).map_err(|e| io(e, "Jumping to the start of the part failed"))?;
        }
    }
    // the first picture tells the real decoded size (1920x1088 for a 1080p file): everything is set up after it
    let mut first = r.read().map_err(|e| io(e, "The video couldn't be read. The file may be damaged"))?;
    if first.is_none() {
        return Err("No frames could be read from this part of the video".into());
    }
    let mut fmt = r.fmt.clone();
    let file_rot = job.track.map(|t| t.rotation()).unwrap_or(fmt.rotation);
    // (advanced processing, the fallback for odd formats, has turned the picture already)
    let file_rot = if fmt.sub == Sub::Bgra || job.as_stored { 0 } else { file_rot };
    let mut geo = geometry(&fmt, file_rot, job.turn, job.crop, job.max_short, job.max_long, sink.even());
    let fps = if fmt.fps > 0.0 { fmt.fps } else { 30.0 };
    let speed = if job.pace.speed > 0.0 && (job.pace.speed - 1.0).abs() > 0.001 { job.pace.speed } else { 1.0 };
    let sped = speed != 1.0;
    let mut every = if !sped && job.pace.max_fps > 0.0 && fps > job.pace.max_fps * 1.2 { (fps / job.pace.max_fps).round().max(1.0) as u64 } else { 1 };
    let mut out_fps = fps / every as f64;
    let mut tick = 0.0f64;
    if sped {
        every = 1;
        out_fps = sped_fps(fps, speed);
        if job.pace.max_fps > 0.0 && out_fps > job.pace.max_fps * 1.2 {
            out_fps /= (out_fps / job.pace.max_fps).round().max(1.0);
        }
        tick = 1.0 / out_fps;
    }
    let rate = frame_rate(&fmt, out_fps);
    // (round 6) a slowed copy keeps the rate too: its pictures repeated on the rate's beat
    let slow_repeats = std::env::var_os("FV_SPEED_FPS_OLD").is_none();
    sink.begin(d, &fmt, &geo, rate)?;
    let (out_cs, out_fmt) = sink.colour(&fmt);
    let mut vp = Processor::new(d, &fmt, geo.out_w, geo.out_h, out_cs, out_fmt).map_err(|e| io(e, "The graphics card can't process this video"))?;
    let mut pool = unsafe { mf::make_pool_texture(d, &fmt) }.map_err(|e| io(e, "The graphics card doesn't have enough memory for this video"))?;
    let span = (job.to.min(if fmt.duration > 0.0 { fmt.duration + 1.0 } else { f64::MAX }) - job.from).max(0.001);
    let half = (0.5 / fps).max(0.002);
    let mut kept: Vec<Kept> = Vec::new();
    // one picture is held back until the next one's time says how long it is shown
    let mut held: Option<(Option<IMFSample>, ID3D11Texture2D, f64, f64)> = None; // sample, texture, out time, source time
    let mut origin: Option<f64> = None;
    let mut index = 0u64;
    let mut last_slot = -1i64;
    let mut seen = 0usize; // pictures inside the window, kept or not
    let mut last_dur = 1.0 / fps;
    let mut guard = 0u64;
    loop {
        if job.cancel.load(Ordering::Relaxed) {
            return Err(crate::CANCELLED.into());
        }
        let next = match first.take() {
            Some(x) => Some(x),
            None => r.read().map_err(|e| io(e, "The video couldn't be read. The file may be damaged"))?,
        };
        let Some((t, sd, s)) = next else { break };
        guard += 1;
        if r.fmt.tex_w != fmt.tex_w || r.fmt.tex_h != fmt.tex_h || r.fmt.crop != fmt.crop {
            // the decoder's frame changed partway. The same picture inside another frame is fine (a clip whose start
            // was encoded anew by another encoder: 1080 lines stored as 1080 by one and as 1088 by the other)
            let g2 = geometry(&r.fmt, file_rot, job.turn, job.crop, job.max_short, job.max_long, sink.even());
            if (g2.out_w, g2.out_h) != (geo.out_w, geo.out_h) || r.fmt.sub != fmt.sub {
                return Err("The picture size changes partway through this video, so it can't be saved".into());
            }
            fmt = r.fmt.clone();
            geo = g2;
            vp = Processor::new(d, &fmt, geo.out_w, geo.out_h, out_cs, out_fmt).map_err(|e| io(e, "The graphics card can't process this video"))?;
            pool = unsafe { mf::make_pool_texture(d, &fmt) }.map_err(|e| io(e, "The graphics card doesn't have enough memory for this video"))?;
        }
        if t < job.from - EPS {
            if guard > 100_000 {
                return Err("Reading the video failed (it never reached the part to save)".into());
            }
            continue;
        }
        if (job.to_inclusive && t > job.to + EPS) || (!job.to_inclusive && t >= job.to - EPS) {
            break;
        }
        if let Some(exp) = job.expect {
            match exp.get(seen) {
                Some(e) if (e - t).abs() <= half => {}
                other => return Err(format!("the decoder's picture times don't match the file's (picture {seen}: {t:.4} s, expected {other:?})")),
            }
        }
        seen += 1;
        if sd > 0.0 {
            last_dur = sd;
        }
        let o = *origin.get_or_insert(t);
        let mut at = t - o;
        if sped {
            at /= speed;
            let slot = ((at + tick / 2.0) / tick).floor() as i64;
            if slot <= last_slot {
                continue;
            }
            last_slot = slot;
            // (round 6) shown on the copy's own beat: every picture lasts a whole number of the rate's steps
            if std::env::var_os("FV_SPEED_FPS_OLD").is_none() {
                at = slot as f64 * tick;
            }
        } else {
            let k = index;
            index += 1;
            if k % every != 0 {
                continue;
            }
        }
        // the one held back now has its length
        if let Some(h) = held.take() {
            let dur = (at - h.2).max(0.0001);
            emit_kept(d, sink, &mut vp, &pool, &geo, &mut kept, h, dur, if sped && slow_repeats { tick } else { 0.0 }, speed)?;
        }
        unsafe { mf::copy_sample(d, &s, &pool, &fmt) }.map_err(|e| io(e, "Copying a picture on the graphics card failed"))?;
        drop(s);
        let (ts, tex) = sink.target(d)?;
        vp.blt(d, &pool, geo.src, &tex, geo.out_w, geo.out_h, geo.rot).map_err(|e| io(e, "Processing a picture on the graphics card failed"))?;
        held = Some((ts, tex, at, t));
        progress(((t - job.from) / span).clamp(0.0, 1.0));
    }
    if let Some(h) = held.take() {
        // (a slowed copy's last picture is shown as long as the others: its own length, slowed, in whole steps)
        let dur = if sped { if slow_repeats { ((last_dur / speed) / tick).round().max(1.0) * tick } else { tick } } else { last_dur * every as f64 };
        emit_kept(d, sink, &mut vp, &pool, &geo, &mut kept, h, dur, if sped && slow_repeats { tick } else { 0.0 }, speed)?;
    }
    if let Some(exp) = job.expect {
        if seen != exp.len() {
            return Err(format!("the decoder handed out {seen} pictures where the file has {}", exp.len()));
        }
    }
    if kept.is_empty() {
        return Err("No frames could be read from this part of the video".into());
    }
    let hardware_decode = r.hardware;
    Ok(Pumped { kept, geo, fmt, out_fps, toned: vp.toned, hardware_decode })
}

/// The sink that encodes: H.264 into a temporary picture-only .mp4.
pub struct EncSink {
    pub temp: PathBuf,
    pub bitrate: u32,
    pub baseline: bool,
    pub hevc: bool,
    pub hardware: bool,
    pub gop: u32,
    /// Keep the pictures' own colours (a part joined to copied pictures); else BT.709 as every player expects.
    pub keep_colour: bool,
    pub enc: Option<Encoder>,
    pub name: String,
    /// Burned-in captions (phase 4c): drawn into each picture that has a line, on the processor (only the
    /// pictures with a line are read back and written again).
    pub burn: Option<crate::Burn>,
    pub src_t: f64,
    pub out: (u32, u32),
    staging: Option<(ID3D11Texture2D, u32, u32)>,
    /// Pictures that got captions (tests).
    pub burned: u64,
}

impl EncSink {
    /// Blends a premultiplied BGRA overlay into an NV12 picture (BT.709, studio range: what this sink writes) through
    /// a staging copy: read back, blend the overlay's rows (luma per pixel, chroma per 2 x 2), write back.
    fn burn_into(&mut self, d: &VDev, tex: &ID3D11Texture2D, ov: &crate::Overlay) -> windows::core::Result<()> {
        unsafe {
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            tex.GetDesc(&mut desc);
            if self.staging.as_ref().map(|s| (s.1, s.2) != (desc.Width, desc.Height)).unwrap_or(true) {
                let sd = D3D11_TEXTURE2D_DESC { Width: desc.Width, Height: desc.Height, MipLevels: 1, ArraySize: 1, Format: desc.Format, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, Usage: D3D11_USAGE_STAGING, BindFlags: 0, CPUAccessFlags: (D3D11_CPU_ACCESS_READ.0 | D3D11_CPU_ACCESS_WRITE.0) as u32, MiscFlags: 0 };
                let mut st = None;
                d.d3d.CreateTexture2D(&sd, None, Some(&mut st))?;
                self.staging = Some((st.unwrap(), desc.Width, desc.Height));
            }
            let st = self.staging.as_ref().unwrap().0.clone();
            let _g = d.lock();
            d.ctx.CopySubresourceRegion(&st, 0, 0, 0, 0, tex, 0, None);
            let mut m = D3D11_MAPPED_SUBRESOURCE::default();
            d.ctx.Map(&st, 0, D3D11_MAP_READ_WRITE, 0, Some(&mut m))?;
            let pitch = m.RowPitch as usize;
            let base = m.pData as *mut u8;
            let (ow, oh) = (self.out.0.min(desc.Width) as usize, self.out.1.min(desc.Height) as usize);
            let px = |x: usize, y: usize| -> (f32, f32, f32, f32) {
                let i = (y * ov.w as usize + x) * 4;
                let b = &ov.bgra[i..i + 4];
                (b[2] as f32, b[1] as f32, b[0] as f32, b[3] as f32 / 255.0)
            };
            let (x0, y0) = (ov.x as usize, ov.y as usize);
            let (x1, y1) = ((x0 + ov.w as usize).min(ow), (y0 + ov.h as usize).min(oh));
            // luma
            for y in y0..y1 {
                let row = base.add(y * pitch);
                for x in x0..x1 {
                    let (r, g, b, a) = px(x - x0, y - y0);
                    if a <= 0.0 {
                        continue;
                    }
                    let yv = *row.add(x) as f32;
                    let add = 16.0 * a + (0.2126 * r + 0.7152 * g + 0.0722 * b) * (219.0 / 255.0);
                    *row.add(x) = (yv * (1.0 - a) + add).round().clamp(0.0, 255.0) as u8;
                }
            }
            // chroma: one pair per 2 x 2 pixels, from the overlay's average there
            let uv = base.add(pitch * desc.Height as usize);
            for cy in (y0 / 2)..y1.div_ceil(2) {
                let row = uv.add(cy * pitch);
                for cx in (x0 / 2)..x1.div_ceil(2) {
                    let (mut sr, mut sg, mut sb, mut sa, mut n) = (0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32);
                    for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                        let (x, y) = (cx * 2 + dx, cy * 2 + dy);
                        n += 1.0;
                        if x >= x0 && x < x1 && y >= y0 && y < y1 {
                            let (r, g, b, a) = px(x - x0, y - y0);
                            sr += r;
                            sg += g;
                            sb += b;
                            sa += a;
                        }
                    }
                    let (r, g, b, a) = (sr / n, sg / n, sb / n, sa / n);
                    if a <= 0.0 {
                        continue;
                    }
                    let u = *row.add(cx * 2) as f32;
                    let v = *row.add(cx * 2 + 1) as f32;
                    let cb = 128.0 * a + (-0.1146 * r - 0.3854 * g + 0.5 * b) * (224.0 / 255.0);
                    let cr = 128.0 * a + (0.5 * r - 0.4542 * g - 0.0458 * b) * (224.0 / 255.0);
                    *row.add(cx * 2) = (u * (1.0 - a) + cb).round().clamp(0.0, 255.0) as u8;
                    *row.add(cx * 2 + 1) = (v * (1.0 - a) + cr).round().clamp(0.0, 255.0) as u8;
                }
            }
            d.ctx.Unmap(&st, 0);
            d.ctx.CopySubresourceRegion(tex, 0, 0, 0, 0, &st, 0, None);
            Ok(())
        }
    }
}

impl Sink for EncSink {
    fn repeats(&self) -> bool {
        true
    }
    fn begin(&mut self, d: &VDev, fmt: &Format, geo: &Geo, fps: (u32, u32)) -> Result<(), String> {
        self.out = (geo.out_w, geo.out_h);
        let (primaries, transfer, matrix, range) = if self.keep_colour {
            // (Windows doesn't say "HLG" or "PQ" for every file that is: the colour space found for it does)
            let transfer = match fmt.hdr_color {
                Some(c) if c == DXGI_COLOR_SPACE_YCBCR_STUDIO_GHLG_TOPLEFT_P2020 || c == DXGI_COLOR_SPACE_YCBCR_FULL_GHLG_TOPLEFT_P2020 => 16, // MFVideoTransFunc_HLG
                Some(c) if c == DXGI_COLOR_SPACE_YCBCR_STUDIO_G2084_LEFT_P2020 || c == DXGI_COLOR_SPACE_YCBCR_STUDIO_G2084_TOPLEFT_P2020 => 15, // MFVideoTransFunc_2084
                _ => fmt.transfer,
            };
            (fmt.primaries, transfer, fmt.matrix, fmt.range)
        } else {
            (MFVideoPrimaries_BT709.0 as u32, MFVideoTransFunc_709.0 as u32, MFVideoTransferMatrix_BT709.0 as u32, MFNominalRange_16_235.0 as u32)
        };
        let spec = EncSpec { w: geo.out_w, h: geo.out_h, fps, bitrate: self.bitrate, baseline: self.baseline, hevc: self.hevc, ten: self.hevc && self.keep_colour && fmt.sub == Sub::P010, hardware: self.hardware, gop: self.gop, primaries, transfer, matrix, range };
        let enc = Encoder::new(d, &self.temp, &spec)?;
        self.name = enc.name();
        self.enc = Some(enc);
        Ok(())
    }
    fn target(&mut self, _d: &VDev) -> Result<(Option<IMFSample>, ID3D11Texture2D), String> {
        let (s, t) = self.enc.as_mut().unwrap().target()?;
        Ok((Some(s), t))
    }
    fn src_time(&mut self, t: f64) {
        self.src_t = t;
    }
    fn emit(&mut self, d: &VDev, sample: Option<IMFSample>, tex: &ID3D11Texture2D, at: f64, dur: f64) -> Result<(), String> {
        if let Some(b) = self.burn.clone() {
            if let Some(ov) = (b.0)(self.src_t, self.out.0, self.out.1) {
                self.burn_into(d, tex, &ov).map_err(|e| format!("Drawing the captions into a picture failed [0x{:08X}]", e.code().0 as u32))?;
                self.burned += 1;
            }
        }
        let s = sample.ok_or("no sample")?;
        self.enc.as_mut().unwrap().write(&s, (at * 1e7).round() as i64, (dur * 1e7).round() as i64)
    }
    fn colour(&self, fmt: &Format) -> (DXGI_COLOR_SPACE_TYPE, DXGI_FORMAT) {
        if self.keep_colour && self.hevc && fmt.sub == Sub::P010 {
            // 10-bit pictures stay 10-bit, in their own (HDR) colours
            (fmt.hdr_color.unwrap_or(fmt.color), DXGI_FORMAT_P010)
        } else if self.keep_colour && fmt.sub == Sub::Nv12 && !fmt.hdr {
            (fmt.color, DXGI_FORMAT_NV12)
        } else {
            (DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P709, DXGI_FORMAT_NV12)
        }
    }
}

pub struct Encoded {
    pub temp: PathBuf,
    /// The temporary file's picture track (samples, sample entry).
    pub movie: Movie,
    pub pumped: Pumped,
    pub encoder: String,
    pub hardware: bool,
}

impl Encoded {
    pub fn track(&self) -> &Track {
        self.movie.video().unwrap()
    }
}

impl Drop for Encoded {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.temp);
    }
}

pub struct EncodeOpts {
    pub bitrate: u32,
    pub baseline: bool,
    /// HEVC (joined to a copied HEVC part) instead of H.264.
    pub hevc: bool,
    pub gop: u32,
    pub keep_colour: bool,
    /// false: Windows' own (processor) encoder only.
    pub hardware: bool,
    /// Burned-in captions (phase 4c).
    pub burn: Option<crate::Burn>,
}

/// Encodes a stretch of the video into `temp`. Tries the graphics card's encoder first and Windows' own if that
/// fails (unless `hardware` is false).
pub fn encode_range(job: &FrameJob, temp: &Path, o: &EncodeOpts, progress: &mut dyn FnMut(f64)) -> Result<Encoded, String> {
    let mut tries: Vec<bool> = if o.hardware { vec![true, false] } else { vec![false] };
    let mut last = String::new();
    while !tries.is_empty() {
        let hw = tries.remove(0);
        let mut sink = EncSink { temp: temp.to_path_buf(), bitrate: o.bitrate, baseline: o.baseline, hevc: o.hevc, hardware: hw, gop: o.gop, keep_colour: o.keep_colour, enc: None, name: String::new(), burn: o.burn.clone(), src_t: 0.0, out: (0, 0), staging: None, burned: 0 };
        let r = pump(job, &mut sink, progress).and_then(|p| {
            let enc = sink.enc.take().ok_or("the encoder never started")?;
            let n = enc.frames;
            enc.finish()?;
            let movie = crate::mp4::open(temp).map_err(|e| format!("the encoder's file can't be read back: {e}"))?;
            let got = movie.video().map(|t| t.samples.len()).unwrap_or(0);
            if got as u64 != n || got != p.kept.len() {
                return Err(format!("the encoder wrote {got} pictures of {n}"));
            }
            Ok((p, movie))
        });
        match r {
            Ok((pumped, movie)) => {
                let name = sink.name.clone();
                return Ok(Encoded { temp: temp.to_path_buf(), movie, pumped, encoder: name, hardware: hw });
            }
            Err(e) => {
                if let Some(enc) = sink.enc.take() {
                    enc.abandon();
                }
                let _ = std::fs::remove_file(temp);
                if e == crate::CANCELLED || job.cancel.load(Ordering::Relaxed) {
                    return Err(crate::CANCELLED.into());
                }
                // (what the graphics card's encoder said is the telling part; a second failure is added to it)
                last = if last.is_empty() { e } else { format!("{last}; and without the graphics card: {e}") };
            }
        }
    }
    Err(last)
}

/// The sink that hands pixels over (GIF): BGRA at the output size, rows top first.
pub struct PixelSink<'a> {
    pub each: &'a mut dyn FnMut(&[u32], u32, u32, f64) -> Result<(), String>,
    tex: Option<ID3D11Texture2D>,
    rb: Option<ReadBack>,
    buf: Vec<u32>,
    size: (u32, u32),
}

impl<'a> PixelSink<'a> {
    pub fn new(each: &'a mut dyn FnMut(&[u32], u32, u32, f64) -> Result<(), String>) -> PixelSink<'a> {
        PixelSink { each, tex: None, rb: None, buf: Vec::new(), size: (0, 0) }
    }
}

impl Sink for PixelSink<'_> {
    fn begin(&mut self, d: &VDev, _fmt: &Format, geo: &Geo, _fps: (u32, u32)) -> Result<(), String> {
        let e = |e: windows::core::Error| format!("The graphics card doesn't have enough memory for the frames [0x{:08X}]", e.code().0 as u32);
        self.tex = Some(unsafe { mf::make_texture(d, geo.out_w, geo.out_h, DXGI_FORMAT_B8G8R8A8_UNORM, D3D11_BIND_RENDER_TARGET.0 as u32) }.map_err(e)?);
        self.rb = Some(ReadBack::new(d, geo.out_w, geo.out_h).map_err(e)?);
        self.size = (geo.out_w, geo.out_h);
        Ok(())
    }
    fn target(&mut self, _d: &VDev) -> Result<(Option<IMFSample>, ID3D11Texture2D), String> {
        Ok((None, self.tex.clone().unwrap()))
    }
    fn emit(&mut self, d: &VDev, _s: Option<IMFSample>, tex: &ID3D11Texture2D, at: f64, _dur: f64) -> Result<(), String> {
        self.rb.as_ref().unwrap().read(d, tex, &mut self.buf).map_err(|e| format!("Reading a picture back from the graphics card failed [0x{:08X}]", e.code().0 as u32))?;
        (self.each)(&self.buf, self.size.0, self.size.1, at)
    }
    fn colour(&self, _fmt: &Format) -> (DXGI_COLOR_SPACE_TYPE, DXGI_FORMAT) {
        (DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709, DXGI_FORMAT_B8G8R8A8_UNORM)
    }
    fn even(&self) -> bool {
        false
    }
}

// ======================== Tests from the second code review (27 Dec 2026) ========================
// Needs an HEVC clip whose decoded frame changes partway (1088 -> 1080 stored lines), its path in FV_JOINED: a joined
// clip of the engine's own tests (HANDOFF of the engine, lines 165 and 396). Skips with a message without one.
#[cfg(test)]
mod s10_o3 {
    use super::*;
    struct Twice<'a>(PixelSink<'a>);
    impl Sink for Twice<'_> {
        fn begin(&mut self, d: &VDev, fmt: &Format, geo: &Geo, fps: (u32, u32)) -> Result<(), String> {
            self.0.begin(d, fmt, geo, fps)
        }
        fn target(&mut self, d: &VDev) -> Result<(Option<IMFSample>, ID3D11Texture2D), String> {
            self.0.target(d)
        }
        fn emit(&mut self, d: &VDev, s: Option<IMFSample>, tex: &ID3D11Texture2D, at: f64, dur: f64) -> Result<(), String> {
            self.0.emit(d, s, tex, at, dur)
        }
        fn colour(&self, fmt: &Format) -> (DXGI_COLOR_SPACE_TYPE, DXGI_FORMAT) {
            self.0.colour(fmt)
        }
        fn even(&self) -> bool {
            false
        }
        fn repeats(&self) -> bool {
            true
        }
    }
    #[test]
    fn o3_a_repeated_picture_is_the_same_picture() {
        let Some(p) = std::env::var_os("FV_JOINED").map(PathBuf::from) else {
            println!("SKIPPED: no FV_JOINED");
            return;
        };
        mf::startup().unwrap();
        let mut r = VideoReader::open(&p, mf::dev().unwrap(), None).unwrap();
        let mut sizes: Vec<(u32, u32)> = Vec::new();
        while let Some(_) = r.read().unwrap() {
            if sizes.last() != Some(&(r.fmt.tex_w, r.fmt.tex_h)) {
                sizes.push((r.fmt.tex_w, r.fmt.tex_h));
            }
        }
        drop(r);
        assert!(sizes.len() > 1, "the wrong clip: its frame never changes ({sizes:?})");
        let mut pics: Vec<Vec<u32>> = Vec::new();
        let mut each = |px: &[u32], _: u32, _: u32, _: f64| -> Result<(), String> {
            pics.push(px.iter().step_by(997).copied().collect());
            Ok(())
        };
        let mut sink = Twice(PixelSink::new(&mut each));
        let cancel = AtomicBool::new(false);
        let job = FrameJob { src: &p, track: None, from: 0.0, to: 1e9, to_inclusive: true, turn: 0, as_stored: false, crop: None, max_short: 0, max_long: 0, pace: Pace { max_fps: 0.0, speed: 0.5 }, expect: None, cancel: &cancel };
        let out = pump(&job, &mut sink, &mut |_| {}).unwrap();
        drop(sink);
        let mut bad = Vec::new();
        assert_eq!(out.kept.len(), pics.len());
        // (at half speed every picture comes twice: 0 and 1, 2 and 3, ...)
        for i in (0..pics.len() - 1).step_by(2) {
            let (a, b) = (&pics[i], &pics[i + 1]);
            let off = a.iter().zip(b).filter(|(x, y)| (0..3).any(|k| ((**x >> (8 * k)) as u8).abs_diff((**y >> (8 * k)) as u8) > 8)).count();
            if off * 20 > a.len() {
                bad.push((i + 1, off, a.len()));
            }
        }
        println!("{} pictures, frames {sizes:?}, repeats that differ: {bad:?}", pics.len());
        assert!(bad.is_empty(), "a repeated picture isn't the picture it repeats: {bad:?}");
    }
}

