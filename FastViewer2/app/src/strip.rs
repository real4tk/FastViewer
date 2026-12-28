// The trim bar's filmstrip (phase 4b): small pictures of a video at the times asked for, made by ONE below-normal
// thread of its own with the player's own decoder and video processor (the same colours and turn as the viewer).
// Read in time order: the next asked time less than a second ahead is read on without seeking (1.32.0's FramesAt).
// A newer ask replaces what is still waiting (the trim zoom asks again as it glides). Pictures are kept on the
// graphics card by (file, picture number, height) so the same video trimmed again shows its filmstrip at once.
use crate::gfx::Msg;
use crate::mf;
use crate::util::{self, SendPtr};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::sync::{Condvar, Mutex};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

/// A picture is on the graphics card: wParam = its id.
pub const WM_APP_STRIP: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 23;

struct Ask {
    path: PathBuf,
    /// (picture number, time) in time order.
    want: Vec<(i64, f64)>,
    fl: f64,
    h: u32,
    turn: u32,
    hwnd: isize,
    gfx: Sender<Msg>,
}

#[derive(Default)]
struct State {
    ask: Option<Ask>,
    /// (file, picture number, height, turn) -> image id on the graphics card (0 = being made).
    cache: HashMap<(PathBuf, i64, u32, u32), u32>,
    order: Vec<(PathBuf, i64, u32, u32)>,
    started: bool,
    /// Files no time bar picture can be made of (not asked again).
    bad: Vec<PathBuf>,
    /// Tests: pictures made and the time they took.
    made: u64,
    made_ms: f64,
}

static S: Mutex<Option<State>> = Mutex::new(None);
static WAKE: Condvar = Condvar::new();
const KEEP: usize = 900;
/// Pictures for the time bar have numbers from here on (their own grid), and only this many are kept.
pub const QUICK: i64 = 1 << 40;
const KEEP_QUICK: usize = 80;
/// Longest a time bar picture reads on from the key frame before it (milliseconds): then the nearest so far will do.
const QUICK_MS: u128 = 130;

fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    let mut g = S.lock().unwrap();
    f(g.get_or_insert_with(State::default))
}

/// The image id of a picture already made (or being made: Some(0)), if any.
pub fn cached(path: &Path, n: i64, h: u32, turn: u32) -> Option<u32> {
    with(|s| s.cache.get(&(path.to_path_buf(), n, h, turn)).copied())
}

/// Asks for these pictures (numbers on the `fl` grid), replacing what is still waiting. Already made ones are not
/// read again.
pub fn request(path: &Path, nums: &[i64], fl: f64, h: u32, turn: u32, hwnd: isize, gfx: &Sender<Msg>) {
    let mut want: Vec<(i64, f64)> = nums.iter().map(|&n| (n, n as f64 * fl)).collect();
    want.sort_by(|a, b| a.0.cmp(&b.0));
    want.dedup_by_key(|x| x.0);
    with(|s| {
        want.retain(|(n, _)| !s.cache.contains_key(&(path.to_path_buf(), *n, h, turn)));
        s.ask = if want.is_empty() { None } else { Some(Ask { path: path.to_path_buf(), want, fl, h, turn, hwnd, gfx: gfx.clone() }) };
        if !s.started {
            s.started = true;
            let _ = std::thread::Builder::new().name("strip".into()).spawn(worker);
        }
    });
    WAKE.notify_one();
}

/// One picture for the time bar, number `n` at time `t`: the newest ask counts.
pub fn request_quick(path: &Path, n: i64, t: f64, h: u32, turn: u32, hwnd: isize, gfx: &Sender<Msg>) {
    with(|s| {
        if s.bad.iter().any(|b| b == path) || s.cache.contains_key(&(path.to_path_buf(), QUICK + n, h, turn)) {
            s.ask = None;
            return;
        }
        s.ask = Some(Ask { path: path.to_path_buf(), want: vec![(QUICK + n, t)], fl: 0.04, h, turn, hwnd, gfx: gfx.clone() });
        if !s.started {
            s.started = true;
            let _ = std::thread::Builder::new().name("strip".into()).spawn(worker);
        }
    });
    WAKE.notify_one();
}
/// Another file: the time bar's pictures go.
pub fn forget_quick(gfx: &Sender<Msg>) {
    with(|s| {
        if !s.started {
            return;
        }
        let State { cache, order, bad, .. } = s;
        bad.clear();
        order.retain(|k| {
            let keep = k.1 < QUICK;
            if let Some(id) = if keep { None } else { cache.remove(k) } {
                let _ = gfx.send(Msg::DropImage(id));
            }
            keep
        });
    });
}

/// Lets go of every picture of this file (it was replaced).
pub fn forget(path: &Path, gfx: &Sender<Msg>) {
    with(|s| {
        let gone: Vec<_> = s.cache.keys().filter(|k| k.0 == path).cloned().collect();
        for k in gone {
            if let Some(id) = s.cache.remove(&k) {
                if id != 0 {
                    let _ = gfx.send(Msg::DropImage(id));
                }
            }
        }
        s.order.retain(|k| k.0 != path);
        if s.ask.as_ref().map(|a| a.path == path).unwrap_or(false) {
            s.ask = None;
        }
    });
}

static GEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// The graphics card was lost: the timeline's pictures are made again when asked for.
pub fn forget_all() {
    GEN.fetch_add(1, std::sync::atomic::Ordering::Relaxed); // (the reader on the old card goes too)
    with(|s| {
        s.cache.clear();
        s.order.clear();
        s.ask = None;
    });
}

/// Nothing more is wanted (trimming ended): the reader lets go of the file after its quiet second.
pub fn cancel() {
    with(|s| s.ask = None);
}

pub fn stats() -> (u64, f64) {
    with(|s| (s.made, s.made_ms))
}

pub fn waiting() -> usize {
    with(|s| s.ask.as_ref().map(|a| a.want.len()).unwrap_or(0))
}

struct Open {
    path: PathBuf,
    r: mf::VideoReader,
    /// The time of the last picture read (reading on is cheaper than a seek when the next is close).
    at: f64,
}

fn worker() {
    unsafe {
        let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
        let _ = windows::Win32::System::Threading::SetThreadPriority(windows::Win32::System::Threading::GetCurrentThread(), windows::Win32::System::Threading::THREAD_PRIORITY_BELOW_NORMAL);
    }
    let mut open: Option<Open> = None;
    let mut seen_gen = GEN.load(std::sync::atomic::Ordering::Relaxed);
    loop {
        // the first wanted picture (and the ask's settings)
        let job = {
            let mut g = S.lock().unwrap();
            loop {
                let s = g.get_or_insert_with(State::default);
                if let Some(a) = s.ask.as_mut() {
                    if a.want.is_empty() {
                        s.ask = None;
                        continue;
                    }
                    let (n, t) = a.want.remove(0);
                    let key = (a.path.clone(), n, a.h, a.turn);
                    if s.cache.contains_key(&key) {
                        continue;
                    }
                    s.cache.insert(key.clone(), 0);
                    break (key, t, a.fl, a.hwnd, a.gfx.clone());
                }
                if open.is_some() {
                    // nothing waits: let the decoder go (its memory) after a quiet second
                    let (g2, to) = WAKE.wait_timeout(g, std::time::Duration::from_millis(1500)).unwrap();
                    g = g2;
                    if to.timed_out() && g.as_ref().map(|s| s.ask.is_none()).unwrap_or(true) {
                        open = None;
                        mf::flush_dev();
                    }
                    continue;
                }
                g = WAKE.wait(g).unwrap();
            }
        };
        let (key, t, fl, hwnd, gfx) = job;
        let now_gen = GEN.load(std::sync::atomic::Ordering::Relaxed);
        if now_gen != seen_gen {
            seen_gen = now_gen;
            open = None; // the graphics card was lost: the reader was made on the old one
        }
        let t0 = std::time::Instant::now();
        let made = unsafe { picture(&mut open, &key.0, t, fl, key.2, key.3, key.1 >= QUICK) };
        let ms = t0.elapsed().as_secs_f64() * 1000.0;
        let id = match made {
            Ok(bmp) => {
                let id = crate::gfx::new_image_id();
                let _ = gfx.send(Msg::Image { id, bmp: SendPtr(bmp.into()), blur: false });
                id
            }
            Err(e) => {
                util::log(&format!("strip: picture {} of {} failed: {e:?}", key.1, key.0.display()));
                open = None;
                if key.1 >= QUICK {
                    with(|s| s.bad.push(key.0.clone()));
                }
                0
            }
        };
        let posted = with(|s| {
            s.made += 1;
            s.made_ms += ms;
            if id == 0 {
                s.cache.remove(&key);
                return false;
            }
            s.cache.insert(key.clone(), id);
            s.order.push(key.clone());
            if key.1 >= QUICK && s.order.iter().filter(|k| k.1 >= QUICK).count() > KEEP_QUICK {
                let i = s.order.iter().position(|k| k.1 >= QUICK).unwrap();
                let old = s.order.remove(i);
                if let Some(o) = s.cache.remove(&old).filter(|o| *o != 0) {
                    let _ = gfx.send(Msg::DropImage(o));
                }
            }
            while s.order.len() > KEEP {
                let old = s.order.remove(0);
                if let Some(o) = s.cache.remove(&old) {
                    if o != 0 {
                        let _ = gfx.send(Msg::DropImage(o));
                    }
                }
            }
            true
        });
        if posted {
            unsafe {
                let _ = PostMessageW(Some(HWND(hwnd as _)), WM_APP_STRIP, WPARAM(id as usize), LPARAM(key.1 as isize));
            }
        }
    }
}

/// One picture at time `t`, `h` pixels high, upright and turned by `turn` more.
unsafe fn picture(open: &mut Option<Open>, path: &Path, t: f64, fl: f64, h: u32, turn: u32, quick: bool) -> windows::core::Result<windows::Win32::Graphics::Imaging::IWICBitmap> {
    let t0 = std::time::Instant::now();
    unsafe {
        let d = mf::dev().ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_FAIL))?;
        if open.as_ref().map(|o| o.path != path).unwrap_or(true) {
            *open = Some(Open { path: path.to_path_buf(), r: mf::VideoReader::open(path, d)?, at: f64::NEG_INFINITY });
        }
        let o = open.as_mut().unwrap();
        // read on when the picture is a little ahead; else seek (half a picture early)
        let ahead = t - o.at;
        if !(ahead > 0.0 && ahead < 1.0) {
            o.r.seek((t - fl * 0.5).max(0.0))?;
        }
        let mut got = None;
        let mut reseeks = 0;
        loop {
            let Some((ts, s)) = o.r.read()? else { break };
            o.at = ts;
            if ts < t - fl * 0.45 {
                got = Some(s); // (the last one before: used if the file ends)
                if quick && t0.elapsed().as_millis() > QUICK_MS {
                    break;
                }
                continue;
            }
            if got.is_none() && ts > t + fl * 1.5 && reseeks < 2 && t > 0.0 {
                // the reader started past the place (a key frame picked by decode time): from earlier
                reseeks += 1;
                o.r.seek((t - 0.5 * reseeks as f64).max(0.0))?;
                continue;
            }
            got = Some(s);
            break;
        }
        let s = got.ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_FAIL))?;
        let f = o.r.fmt.clone();
        let pool = mf::make_pool_texture(d, &f)?;
        mf::copy_sample(d, &s, &pool, &f)?;
        drop(s);
        let rot = (f.rotation + turn) % 360;
        let (uw, uh) = f.upright();
        let (uw, uh) = if turn % 180 == 90 { (uh, uw) } else { (uw, uh) };
        let oh = h.min(uh).max(8);
        let ow = ((uw as f64 * oh as f64 / uh.max(1) as f64).round() as u32).max(8);
        let mut vp = mf::Processor::new(d, &f, ow, oh)?;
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
        vp.blt(d, &pool, f.crop, &out, ow, oh, mf::full_rect(ow, oh), rot)?;
        mf::read_back(d, &out, ow, oh)
    }
}
