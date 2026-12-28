// Live glass behind a see-through window, made by FastViewer itself (5 Dec 2026 report: stale glass). With
// Windows' "Transparency effects" OFF, Windows 10's blur behind a window (SetWindowCompositionAttribute accent 3) is
// not live: it keeps a picture of what was behind the window when it last moved (old blurred text after the window
// behind changed; dark bands at the edges). Here the screen behind the window is read every time it changes (DXGI
// Desktop Duplication of the window's monitor; the window itself is left out of that picture with
// WDA_EXCLUDEFROMCAPTURE, so it sees what is behind it, not itself), the window's part is copied into a swap chain and
// the compositor blurs that visual at the bottom of the window's tree (gfx `sync_backdrop`). Live whatever Windows'
// setting is. The cost of the exclusion: a window that uses it does not show in screenshots, recordings or screen
// sharing (Windows leaves it out of every capture).
//   `--backdrop N` (tests, 5 Dec): 0 = Windows' blur as before, 1 = the same without the extended frame, 2 = acrylic,
//   3 = sharp see-through (no blur), 4 = DwmEnableBlurBehindWindow, 5 = this live glass.
use crate::util;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{Interface, Result};

/// Which see-through way is used (see the top of this file).
pub fn mode() -> u32 {
    static M: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *M.get_or_init(|| util::arg("--backdrop").and_then(|v| v.parse().ok()).unwrap_or(0))
}

/// The windows that want the live glass now (set by the window side, read by the render thread).
static WANT: Mutex<Vec<isize>> = Mutex::new(Vec::new());

pub fn set_wanted(hwnd: isize, on: bool) {
    let mut w = WANT.lock().unwrap();
    w.retain(|h| *h != hwnd);
    if on {
        w.push(hwnd);
    }
}

pub fn wanted(hwnd: isize) -> bool {
    WANT.lock().unwrap().contains(&hwnd)
}

// Tests: one point of the window (client pixels) read back from every picture handed to the compositor, with the time.
static PROBE_X: AtomicI64 = AtomicI64::new(-1);
static PROBE_Y: AtomicI64 = AtomicI64::new(-1);
static PROBE_C: AtomicU32 = AtomicU32::new(0);
static PROBE_N: AtomicU32 = AtomicU32::new(0);

pub fn set_probe(x: i32, y: i32) {
    PROBE_X.store(x as i64, Ordering::Relaxed);
    PROBE_Y.store(y as i64, Ordering::Relaxed);
}

/// The probe's last colour (0x00BBGGRR like GetPixel) and how many pictures were handed over so far.
pub fn probe() -> (u32, u32) {
    (PROBE_C.load(Ordering::Relaxed), PROBE_N.load(Ordering::Relaxed))
}

struct Shared {
    d3d: ID3D11Device,
    swap: IDXGISwapChain1,
}
unsafe impl Send for Shared {}

/// One window's live glass: the swap chain the compositor shows (blurred) and the thread that fills it.
pub struct Capture {
    pub swap: IDXGISwapChain1,
    stop: Arc<AtomicBool>,
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn client_on_screen(h: HWND) -> Option<RECT> {
    unsafe {
        if IsIconic(h).as_bool() {
            return None;
        }
        let mut r = RECT::default();
        GetClientRect(h, &mut r).ok()?;
        let mut o = POINT::default();
        let _ = ClientToScreen(h, &mut o);
        Some(RECT { left: o.x, top: o.y, right: o.x + r.right, bottom: o.y + r.bottom })
    }
}

/// Starts the live glass for `hwnd` on the renderer's device.
pub unsafe fn start(d3d: &ID3D11Device, factory: &IDXGIFactory2, hwnd: isize) -> Result<Capture> {
    unsafe {
        let r = client_on_screen(HWND(hwnd as _)).unwrap_or(RECT { left: 0, top: 0, right: 64, bottom: 64 });
        let desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: (r.right - r.left).max(1) as u32,
            Height: (r.bottom - r.top).max(1) as u32,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 2,
            Scaling: DXGI_SCALING_STRETCH,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
            AlphaMode: DXGI_ALPHA_MODE_IGNORE,
            ..Default::default()
        };
        let dxgi: IDXGIDevice = d3d.cast()?;
        let swap = factory.CreateSwapChainForComposition(&dxgi, &desc, None)?;
        let stop = Arc::new(AtomicBool::new(false));
        let sh = Shared { d3d: d3d.clone(), swap: swap.clone() };
        let st = stop.clone();
        std::thread::Builder::new().name("backdrop".into()).spawn(move || {
            let sh = sh;
            if let Err(e) = run(&sh, hwnd, &st) {
                util::log(&format!("backdrop: stopped ({e:?})"));
            }
        }).ok();
        util::log(&format!("backdrop: live glass started ({}x{})", desc.Width, desc.Height));
        Ok(Capture { swap, stop })
    }
}

/// The duplication of the monitor the window is on, with that monitor's place on the desktop.
unsafe fn open(d3d: &ID3D11Device, h: HWND) -> Result<(IDXGIOutputDuplication, RECT, HMONITOR)> {
    unsafe {
        let mon = MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST);
        let dxgi: IDXGIDevice = d3d.cast()?;
        let adapter = dxgi.GetAdapter()?;
        let mut i = 0;
        while let Ok(out) = adapter.EnumOutputs(i) {
            let d = out.GetDesc()?;
            if d.Monitor == mon {
                let o1: IDXGIOutput1 = out.cast()?;
                let dup = o1.DuplicateOutput(d3d)?;
                return Ok((dup, d.DesktopCoordinates, mon));
            }
            i += 1;
        }
        Err(windows::core::Error::new(DXGI_ERROR_NOT_FOUND, "the window's monitor is not on this graphics card"))
    }
}

unsafe fn run(sh: &Shared, hwnd: isize, stop: &AtomicBool) -> Result<()> {
    unsafe {
        let h = HWND(hwnd as _);
        let ctx = sh.d3d.GetImmediateContext()?;
        let mut dup: Option<(IDXGIOutputDuplication, RECT, HMONITOR)> = None;
        // the whole monitor as last seen (Desktop Duplication only says when something changed)
        let mut desk: Option<ID3D11Texture2D> = None;
        let mut last_place = RECT::default();
        let mut size = (0i32, 0i32);
        let mut staging: Option<ID3D11Texture2D> = None;
        let mut fails = 0;
        while !stop.load(Ordering::Relaxed) && IsWindow(Some(h)).as_bool() {
            // the window moved to another monitor: duplicate that one
            if let Some((_, _, m)) = &dup {
                if *m != MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST) {
                    dup = None;
                    desk = None;
                }
            }
            if dup.is_none() {
                match open(&sh.d3d, h) {
                    Ok(d) => {
                        dup = Some(d);
                        fails = 0;
                    }
                    Err(e) => {
                        fails += 1;
                        if fails == 1 || fails % 20 == 0 {
                            util::log(&format!("backdrop: no duplication yet ({e:?})"));
                        }
                        std::thread::sleep(std::time::Duration::from_millis(250));
                        continue;
                    }
                }
            }
            let (d, mrect, _) = dup.as_ref().unwrap();
            let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
            let mut res: Option<IDXGIResource> = None;
            let mut fresh = false;
            match d.AcquireNextFrame(16, &mut info, &mut res) {
                Ok(()) => {
                    if info.LastPresentTime != 0 {
                        if let Some(tex) = res.as_ref().and_then(|r| r.cast::<ID3D11Texture2D>().ok()) {
                            if desk.is_none() {
                                let mut td = D3D11_TEXTURE2D_DESC::default();
                                tex.GetDesc(&mut td);
                                td.Usage = D3D11_USAGE_DEFAULT;
                                td.BindFlags = 0;
                                td.CPUAccessFlags = 0;
                                td.MiscFlags = 0;
                                let mut t = None;
                                sh.d3d.CreateTexture2D(&td, None, Some(&mut t))?;
                                desk = t;
                            }
                            if let Some(dk) = &desk {
                                ctx.CopyResource(dk, &tex);
                                fresh = true;
                            }
                        }
                    }
                    let _ = d.ReleaseFrame();
                }
                Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => {}
                Err(e) => {
                    // (a mode change, the secure desktop, a full-screen game: open it again)
                    util::log(&format!("backdrop: duplication lost ({e:?}); opening it again"));
                    dup = None;
                    desk = None;
                    std::thread::sleep(std::time::Duration::from_millis(100));
                    continue;
                }
            }
            let Some(place) = client_on_screen(h) else { continue };
            let (w, ht) = (place.right - place.left, place.bottom - place.top);
            if w <= 0 || ht <= 0 {
                continue;
            }
            if (w, ht) != size {
                // (no buffer of the swap chain is held here between rounds)
                sh.swap.ResizeBuffers(0, w as u32, ht as u32, DXGI_FORMAT_UNKNOWN, DXGI_SWAP_CHAIN_FLAG(0))?;
                size = (w, ht);
                fresh = true;
            }
            if !fresh && place == last_place {
                continue;
            }
            last_place = place;
            let Some(dk) = &desk else { continue };
            // the window's part of the monitor picture (monitor coordinates), cut to the monitor
            let (mx, my) = (mrect.left, mrect.top);
            let (mw, mh) = (mrect.right - mrect.left, mrect.bottom - mrect.top);
            let sx0 = (place.left - mx).clamp(0, mw);
            let sy0 = (place.top - my).clamp(0, mh);
            let sx1 = (place.right - mx).clamp(0, mw);
            let sy1 = (place.bottom - my).clamp(0, mh);
            if sx1 <= sx0 || sy1 <= sy0 {
                continue;
            }
            let back: ID3D11Texture2D = sh.swap.GetBuffer(0)?;
            let bx = D3D11_BOX { left: sx0 as u32, top: sy0 as u32, front: 0, right: sx1 as u32, bottom: sy1 as u32, back: 1 };
            let (dx, dy) = ((sx0 + mx - place.left) as u32, (sy0 + my - place.top) as u32);
            ctx.CopySubresourceRegion(&back, 0, dx, dy, 0, dk, 0, Some(&bx));
            // tests: the probe point's colour in what is handed over
            let (px, py) = (PROBE_X.load(Ordering::Relaxed), PROBE_Y.load(Ordering::Relaxed));
            if px >= 0 && (px as i32) < w && (py as i32) < ht {
                if staging.is_none() {
                    let td = D3D11_TEXTURE2D_DESC {
                        Width: 1,
                        Height: 1,
                        MipLevels: 1,
                        ArraySize: 1,
                        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                        Usage: D3D11_USAGE_STAGING,
                        BindFlags: 0,
                        CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                        MiscFlags: 0,
                    };
                    let mut t = None;
                    sh.d3d.CreateTexture2D(&td, None, Some(&mut t))?;
                    staging = t;
                }
                if let Some(sg) = &staging {
                    let pb = D3D11_BOX { left: px as u32, top: py as u32, front: 0, right: px as u32 + 1, bottom: py as u32 + 1, back: 1 };
                    ctx.CopySubresourceRegion(sg, 0, 0, 0, 0, &back, 0, Some(&pb));
                    let mut m = D3D11_MAPPED_SUBRESOURCE::default();
                    if ctx.Map(sg, 0, D3D11_MAP_READ, 0, Some(&mut m)).is_ok() {
                        let p = m.pData as *const u8;
                        let (b, g, r) = (*p as u32, *p.add(1) as u32, *p.add(2) as u32);
                        ctx.Unmap(sg, 0);
                        PROBE_C.store(r | g << 8 | b << 16, Ordering::Relaxed);
                    }
                }
            }
            drop(back);
            let _ = sh.swap.Present(0, DXGI_PRESENT(0));
            PROBE_N.fetch_add(1, Ordering::Relaxed);
        }
        Ok(())
    }
}
