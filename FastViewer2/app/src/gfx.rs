// Drawing. The render thread owns Direct3D/Direct2D, the window's composition swap chain (the "base": picture and
// every control that is not on a layer) and one DirectComposition surface per layer (menus, bars, toasts, tooltips).
// The UI thread sends finished display lists (`Frame`); the render thread draws only what changed and presents.
// Layer opacity / offset / scale are DirectComposition properties: fades and slides are run by the compositor, so
// neither thread draws while they play.
//
// Start-up: the render thread creates the graphics device (the slow part, ~170 ms cold) while the UI thread creates
// the window and lays out text and the decode thread reads the first picture.
use crate::util::{self, Color, Rect, SendPtr};
use std::{
    collections::HashMap,
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicIsize, AtomicU32, AtomicU64, Ordering},
        mpsc::{Receiver, Sender, channel},
    },
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::{
            Direct2D::{Common::*, *},
            Direct3D::*,
            Direct3D11::*,
            DirectComposition::*,
            DirectWrite::*,
            Dwm::DwmFlush,
            Dxgi::{Common::*, *},
            Gdi::{HMONITOR, MONITOR_DEFAULTTONEAREST, MonitorFromWindow},
            Imaging::*,
        },
        System::Threading::*,
    },
    core::*,
};
use windows_numerics::{Matrix3x2, Vector2};

pub type TextRef = SendPtr<IDWriteTextLayout>;
/// Posted to the window when frosted-glass copies are ready (glass surfaces redraw).
pub const WM_APP_BLURRED: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 3;
/// The graphics card was lost and its devices made again: every window draws everything again, its pictures are
/// read again and its video gets a new player (`Viewer::device_reset`).
pub const WM_APP_DEVICE_RESET: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 61;

/// Tests (`devicelost` op): the device counts as lost (every frame fails, as a removed card's do) until the
/// renderer has made its devices again. D3D11 can't remove itself; this goes down the same road from the first
/// failed frame on.
/// How long a lost card may stay away before the window goes over to software drawing.
const CARD_WAIT: std::time::Duration = std::time::Duration::from_secs(20);
/// Tests (`devicelost nocard <s>`): no card until this moment (ms since the start, as f64 bits).
pub static FAKE_NO_CARD: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
pub static FAKE_LOST: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Tests (`devicelost slow`): the first try to make the devices again fails (the card not back yet).
pub static FAKE_SLOW: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Tests (`resizefail` op, `resizefail off`): swap chain resizes fail after the old back buffer was let go (READINESS B3:
/// a window going back to its earlier size then drew with no back buffer and the app closed at once).
pub static FAKE_RESIZE_FAIL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Tests (`--no-hw-gpu`): the hardware device "can't be made", as on a PC without a working graphics driver.
pub fn no_hw_gpu() -> bool {
    util::flag("--no-hw-gpu")
}
/// The window draws with Windows' software device (WARP): no hardware device could be made.
pub static WARP: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// One drawing command, in DIPs, window coordinates.
/// The see-through margin around a blurred copy (pixels of the quarter-size copy: 3 x the blur's spread).
pub const BLUR_PAD: u32 = 18;

pub enum Cmd {
    Rect { r: Rect, radius: f32, fill: Color },
    Stroke { r: Rect, radius: f32, color: Color, width: f32 },
    Ellipse { cx: f32, cy: f32, rx: f32, ry: f32, fill: Color },
    Line { x0: f32, y0: f32, x1: f32, y1: f32, color: Color, width: f32 },
    /// A filled triangle (the play badge on a video's tile, small arrows).
    Tri { a: (f32, f32), b: (f32, f32), c: (f32, f32), color: Color },
    Text { layout: TextRef, x: f32, y: f32, color: Color },
    /// `sharp`: every picture pixel a hard square (zoomed in a lot), else smooth.
    Image { id: u32, dst: Rect, opacity: f32, sharp: bool },
    /// A small picture in a rounded box (grid and strip tiles): `cover` = cropped to fill `dst`, else stretched
    /// over it (the caller passes the fitted box).
    Thumb { id: u32, dst: Rect, radius: f32, cover: bool, opacity: f32 },
    /// Frosted glass: the blurred image `image` (drawn at `image_dst`) seen through a rounded rect, then a tint.
    /// `frost` = how strongly the blurred picture is drawn (the Glass slider), under the tint.
    Glass { r: Rect, radius: f32, image: u32, image_dst: Rect, tint: Color, frost: f32 },
    /// Soft shadow under a rounded rect.
    Shadow { r: Rect, radius: f32, size: f32, color: Color },
    /// Soft light all around a rounded rect (a centred shadow): Halo's glows on the track, switch, look ring.
    Glow { r: Rect, radius: f32, size: f32, color: Color },
    /// A circle filled with a radial gradient whose centre sits `oy` (fraction of r) above the middle: the halo
    /// button's body (stops at 0..1 of the radius) and round glows.
    Radial { cx: f32, cy: f32, r: f32, oy: f32, stops: [(f32, Color); 3] },
    /// A line icon (icons.rs) centred at (cx, cy), `size` DIPs for its 24-unit grid.
    Icon { idx: u16, cx: f32, cy: f32, size: f32, color: Color },
    /// A rect filled with a vertical gradient (stops at 0..1 of its height): Ink's scrims over the picture.
    VGradient { r: Rect, stops: [(f32, Color); 3] },
    /// Glass's bright 1 px top line: the rounded rect's outline, `color` at the top fading out by `fade` DIPs down.
    TopLight { r: Rect, radius: f32, color: Color, fade: f32 },
    Clip(Rect),
    /// A clip whose top / bottom edges fade out over that many DIPs (scrolled lists under a header); ends with Unopacity.
    FadeClip { r: Rect, top: f32, bottom: f32 },
    /// The same along x: what is drawn fades out over `left` / `right` DIPs at the box's ends (the thumbnail strip).
    /// Ended by `Unopacity`.
    FadeClipX { r: Rect, left: f32, right: f32 },
    /// Draw nothing inside these rounded rects (open menus above this layer: what lies under a menu is covered, also
    /// under a see-through Clear menu, where only the picture / video should show); ends with Unopacity.
    Holes { bounds: Rect, holes: Vec<(Rect, f32)> },
    /// Draw only inside this rounded rect (look cards); ends with Unopacity.
    ClipRound { r: Rect, radius: f32 },
    Unclip,
    /// Multiply onto the current transform: [m11, m12, m21, m22, dx, dy].
    Transform([f32; 6]),
    Untransform,
    Opacity(f32),
    Unopacity,
}

/// A layer property: a value, or a compositor-run animation (applied only when `ver` changes).
#[derive(Clone, Debug, Default)]
pub struct Prop {
    pub ver: u32,
    pub value: f32,
    /// (cubic segments (begin s, [c0..c3]), duration s, end value)
    pub anim: Option<(Vec<(f64, [f32; 4])>, f64, f32)>,
}

pub struct LayerMsg {
    pub id: u64,
    /// Bounds in physical pixels: x, y, w, h.
    pub px: (i32, i32, u32, u32),
    pub content: Option<Vec<Cmd>>,
    /// Redraw only this part (physical pixels, window coordinates) of the surface; None = all of it.
    pub update: Option<(i32, i32, u32, u32)>,
    /// Parts from skipped older frames (drawn first, in order), so no redrawn area is lost.
    pub earlier: Vec<(Option<(i32, i32, u32, u32)>, Vec<Cmd>)>,
    pub opacity: Prop,
    /// Offsets in DIPs.
    pub dx: Prop,
    pub dy: Prop,
    pub scale: Prop,
    /// Scale centre, layer-local physical pixels.
    pub origin: (f32, f32),
}

/// A hover highlight run by the compositor: a rounded rect (straight-alpha colour) in a child visual of its layer
/// (`layer` 0 = under every layer, over the base), faded by `opacity` without app-drawn frames.
#[derive(Clone, Debug)]
pub struct HoverMsg {
    pub slot: u64,
    pub layer: u64,
    /// Layer-local physical pixels.
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
    pub radius: f32,
    pub color: Color,
    /// Optional outline drawn inside the shape: (colour, width in physical pixels).
    pub edge: Option<(Color, f32)>,
    pub opacity: Prop,
    /// Extra horizontal offset in physical pixels (a switch knob's travel).
    pub dx: Prop,
}

pub struct Frame {
    pub w: u32,
    pub h: u32,
    /// Where the frame goes in the window (pixels; the mini player's picture inside its square window).
    pub origin: (i32, i32),
    /// The frame is a box in the window (the mini player's square window), not all of it.
    pub boxed: bool,
    pub scale: f32,
    pub base: Option<Vec<Cmd>>,
    /// Every live layer, bottom to top. Layers left out are removed.
    pub layers: Vec<LayerMsg>,
    /// Live compositor hover highlights (left out = removed).
    pub hovers: Vec<HoverMsg>,
    pub done: Option<Arc<Done>>,
    /// Also save this frame (everything, layers at their resting values) as a PNG (hidden visual tests).
    pub shot: Option<String>,
    /// The playing video's swap chain: where it goes (or that it goes away).
    pub video: VideoCmd,
    /// The compositor's blur on the video (standard deviation, DIPs; 0 = none): frosted Settings over a playing
    /// video, live at full speed. Some = changed.
    pub video_blur: Option<f32>,
    /// Draw everything, but hand nothing over yet: `Msg::Flush` does (a window about to take a new shape: its new
    /// picture and its new size must reach the screen in the same refresh).
    pub hold: bool,
    /// Fade through (GAPS A12, 1.x: full screen and the mini player fade through): the window's colour over
    /// everything, fading out over these ms (the new shape fades in from it).
    pub cover: Option<(f32, Color)>,
    /// Rounded window corners: the radius in pixels (0 = square; window.rs `ROUND` cuts the window's region).
    pub round: f32,
}

thread_local! { static RLOG: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) }; }

/// The video in the window's tree: kept as it is, shown at a place, or taken out.
pub enum VideoCmd {
    Keep,
    Hide,
    Show(Arc<crate::player::PShared>, crate::player::Place),
}

#[derive(Default)]
pub struct Done(Mutex<bool>, Condvar);
impl Done {
    pub fn signal(&self) {
        *self.0.lock().unwrap() = true;
        self.1.notify_all();
    }
    /// Wait up to `ms`; true if signalled.
    pub fn wait(&self, ms: u64) -> bool {
        let g = self.0.lock().unwrap();
        let (g, _) = self.1.wait_timeout_while(g, std::time::Duration::from_millis(ms), |d| !*d).unwrap();
        *g
    }
}

pub enum Msg {
    Init(isize),
    /// A window's frame (window handle first: one render thread draws every window).
    Frame(isize, Frame),
    /// Hand over what a held frame drew (see `Frame::hold`); the number is the picture's sync interval (0 = at once,
    /// 1 = with the next screen refresh).
    Flush(isize, u32),
    /// A window closed: free its visuals, then signal.
    Close(isize, Arc<Done>),
    /// A picture no window needs any more.
    DropImage(u32),
    /// Make the frosted-glass copy of a picture after all (a window with glass now shows it).
    Blur(u32),
    /// A decoded picture; `blur` also makes its frosted-glass copy.
    Image { id: u32, bmp: SendPtr<IWICBitmapSource>, blur: bool },
    Quit(Arc<Done>),
    /// Back from sleep (or told of a display change): is the device still there? (made again if not)
    Check,
}

/// Counters the UI thread reads (tests, Settings > About).
#[derive(Default)]
pub struct Stats {
    pub presents: AtomicU64,
    /// Frames handed to the screen with nothing on the stage: no picture drawn in the base and no video in the
    /// window (`--test switchflash`: must not happen while a file is shown).
    pub stage_empty: AtomicU64,
    pub stage_img: std::sync::atomic::AtomicBool,
    pub layer_draws: AtomicU64,
    pub base_draws: AtomicU64,
    pub draw_us: AtomicU64,
    pub render_cycles: AtomicU64,
    /// Microseconds spent in BeginDraw, drawing, EndDraw and Commit (where a frame's time goes).
    pub prof: [AtomicU64; 4],
    /// Fade-through covers made (GAPS A12; tests).
    pub covers: AtomicU64,
    /// Times the graphics card was lost and the devices made again; the last frame failed (tests, health).
    pub recoveries: AtomicU64,
    pub failing: std::sync::atomic::AtomicBool,
}

/// A handle to the process's one render thread (every window holds a clone).
#[derive(Clone)]
pub struct Gfx {
    pub tx: Sender<Msg>,
    pub stats: Arc<Stats>,
}

static RENDER_THREAD: Mutex<Option<std::thread::JoinHandle<()>>> = Mutex::new(None);

impl Gfx {
    /// Starts the render thread, which begins creating the graphics device at once.
    pub fn start() -> Gfx {
        let (tx, rx) = channel();
        let stats = Arc::new(Stats::default());
        let st = stats.clone();
        let thread = std::thread::Builder::new().name("render".into()).spawn(move || render_thread(rx, st)).unwrap();
        *RENDER_THREAD.lock().unwrap() = Some(thread);
        Gfx { tx, stats }
    }
    pub fn send(&self, m: Msg) {
        let _ = self.tx.send(m);
    }
    /// One window closed: its GPU part goes (waits briefly so nothing draws into a destroyed window).
    pub fn close_window(&self, hwnd: isize) {
        let d = Arc::new(Done::default());
        self.send(Msg::Close(hwnd, d.clone()));
        d.wait(500);
    }
    /// The process ends: the render thread lets go of the device.
    pub fn quit(&self) {
        let d = Arc::new(Done::default());
        self.send(Msg::Quit(d.clone()));
        d.wait(500);
        if let Some(t) = RENDER_THREAD.lock().unwrap().take() {
            let _ = t.join();
        }
    }
}

/// Direct2D brush and clear colours are straight (not premultiplied) alpha.
thread_local! { static ICON_UNSNAPPED: bool = crate::util::flag("--icon-unsnapped"); }

fn c(col: Color) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r: col.r, g: col.g, b: col.b, a: col.a }
}
fn rf(r: &Rect) -> D2D_RECT_F {
    D2D_RECT_F { left: r.x, top: r.y, right: r.r(), bottom: r.b() }
}
fn rr(r: &Rect, rad: f32) -> D2D1_ROUNDED_RECT {
    let rad = rad.min(r.w / 2.0).min(r.h / 2.0).max(0.0);
    D2D1_ROUNDED_RECT { rect: rf(r), radiusX: rad, radiusY: rad }
}
fn mul(a: &Matrix3x2, b: &Matrix3x2) -> Matrix3x2 {
    // a then b
    Matrix3x2 {
        M11: a.M11 * b.M11 + a.M12 * b.M21,
        M12: a.M11 * b.M12 + a.M12 * b.M22,
        M21: a.M21 * b.M11 + a.M22 * b.M21,
        M22: a.M21 * b.M12 + a.M22 * b.M22,
        M31: a.M31 * b.M11 + a.M32 * b.M21 + b.M31,
        M32: a.M31 * b.M12 + a.M32 * b.M22 + b.M32,
    }
}
/// The video visual's transform: the swap chain at its place in the window, turned about the picture's centre.
fn video_matrix(place: &crate::player::Place) -> Matrix3x2 {
    let (w, h) = (place.w as f32, place.h as f32);
    if place.delta.abs() > 0.01 {
        let (sn, cs) = place.delta.to_radians().sin_cos();
        let (ox, oy) = (place.x + w / 2.0, place.y + h / 2.0);
        let a = translate(-w / 2.0, -h / 2.0);
        let r = Matrix3x2 { M11: cs, M12: sn, M21: -sn, M22: cs, M31: 0.0, M32: 0.0 };
        mul(&mul(&a, &r), &translate(ox, oy))
    } else {
        translate(place.x, place.y)
    }
}

/// Can this compositor blur a visual (needed for live glass over a video)?
fn self_test_live_glass(dcomp: &IDCompositionDesktopDevice) -> bool {
    unsafe { dcomp.cast::<IDCompositionDevice3>().and_then(|d3| d3.CreateGaussianBlurEffect()).is_ok() }
}

fn translate(x: f32, y: f32) -> Matrix3x2 {
    Matrix3x2 { M11: 1.0, M12: 0.0, M21: 0.0, M22: 1.0, M31: x, M32: y }
}

struct Img {
    bmp: ID2D1Bitmap1,
    blurred: Option<ID2D1Bitmap1>,
    w: f32,
    h: f32,
}

struct LayerGpu {
    id: u64,
    /// The layer: opacity, offset, scale. Its children, bottom to top: live glass over the video (`vglass`), `cv`
    /// (the layer's drawn surface), hover highlights.
    visual: IDCompositionVisual2,
    cv: IDCompositionVisual2,
    vglass: Vec<VGlass>,
    v3: IDCompositionVisual3,
    scale_tf: IDCompositionScaleTransform,
    surface: Option<IDCompositionSurface>,
    size: (u32, u32),
    /// The surface's real size: bigger than `size` in the mini player's square window, where surfaces only grow
    /// (a new shape on every switch made a new surface every time, 13 Dec 2026).
    alloc: (u32, u32),
    pos: (i32, i32),
    gens: [u32; 4],
    origin: (f32, f32),
    started: bool,
}

/// Live frosted glass over a playing video (1 Dec 2026; before, the bars showed a blurred snapshot taken 4 times a
/// second, which lagged behind the video): a glass shape the layer drew with `VIDEO_GLASS` gets a child visual
/// under the layer's surface that shows the video's own swap chain, blurred by the compositor and cut to the
/// shape's rounded rect. Every video frame is blurred as it is shown; nothing runs in the app per frame.
struct VGlass {
    /// Window pixels: x, y, w, h, corner radius; the brush opacity (the Glass slider).
    r: (f32, f32, f32, f32, f32),
    frost: f32,
    vis: Option<(IDCompositionVisual2, IDCompositionVisual2, IDCompositionRectangleClip)>,
    /// What the visuals were last set for: (video id, its place, the layer's position, frost).
    sig: Option<(u64, crate::player::Place, (i32, i32), u32)>,
}

/// `Cmd::Glass { image: VIDEO_GLASS }`: the glass over the playing video (drawn live by the compositor); the layer
/// draws only the tint.
pub const VIDEO_GLASS: u32 = u32::MAX;
/// The live glass's blur (DIPs; backdrop.rs).
const BACKDROP_BLUR: f32 = 30.0;

/// The compositor can blur a visual (Windows 10's IDCompositionDevice3): live glass over videos works.
pub static LIVE_GLASS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

struct HoverGpu {
    slot: u64,
    layer: u64,
    visual: IDCompositionVisual2,
    v3: IDCompositionVisual3,
    surface: Option<IDCompositionSurface>,
    look: (u32, u32, u32, [u32; 4], [u32; 5]),
    pos: (i32, i32),
    ver: u32,
    dxver: u32,
}

struct Renderer {
    d3d: ID3D11Device,
    dxgi: IDXGIDevice,
    factory: IDXGIFactory2,
    dc: ID2D1DeviceContext,
    dcomp: IDCompositionDesktopDevice,
    brush: ID2D1SolidColorBrush,
    blur: ID2D1Effect,
    /// Pictures of every window (ids are process-wide, `new_image_id`).
    images: HashMap<u32, Img>,
    /// Line icon shapes, built on first use; the round-cap stroke style for them.
    icon_geo: std::cell::RefCell<HashMap<u16, Vec<(ID2D1Geometry, bool)>>>,
    icon_stroke: std::cell::RefCell<Option<ID2D1StrokeStyle>>,
    stats: Arc<Stats>,
    pending_blur: Vec<u32>,
    /// Windows whose visuals went with a lost device and wait for a recovery that works (`recover`).
    lost_hwnds: Vec<isize>,
    /// Since when the card has been away (a driver being updated): software drawing only after `CARD_WAIT` of it.
    lost_since: Option<std::time::Instant>,
    /// The window being drawn; the others wait in `others` (swapped in by window handle: one device, many windows).
    w: WinGpu,
    others: HashMap<isize, WinGpu>,
}

/// One window's part of the renderer: its composition target, swap chain ("base") and layer visuals.
#[derive(Default)]
struct WinGpu {
    target: Option<IDCompositionTarget>,
    root: Option<IDCompositionVisual2>,
    swap: Option<IDXGISwapChain1>,
    back: Option<ID2D1Bitmap1>,
    layers: Vec<LayerGpu>,
    hovers: Vec<HoverGpu>,
    /// Parent of the base's hover visuals: the first child of the root, below every layer.
    base_hov: Option<IDCompositionVisual2>,
    size: (u32, u32),
    scale: f32,
    first: bool,
    /// A held frame waits to be handed over: (the layers changed, the base was drawn).
    held: (bool, bool),
    /// Test runs: every layer drawn again from its partial updates only, to check them against a full redraw.
    mirrors: Option<Vec<(u64, ID2D1Bitmap1, (i32, i32, u32, u32))>>,
    hwnd: isize,
    /// A crossfade in progress: the old frame as a picture on top, fading out (removed after `end`).
    fade: Option<(IDCompositionVisual2, std::time::Instant)>,
    /// The video: a clip visual (the stage) holding the swap chain's visual; (player id, attached to the root).
    video: Option<VideoVis>,
    /// The blur wanted on the video (DIPs), and what its visual has.
    video_blur: f32,
    video_blur_set: f32,
    /// The root's rounded clip as set: (radius px, window size).
    round_set: (f32, (u32, u32), (i32, i32)),
    /// The root's offset now (the frame's `origin`).
    origin_set: (i32, i32),
    /// The box last published for the tests (`window::publish_box`).
    box_set: (bool, (i32, i32), u32, u32),
    /// The frame is a box in the window (the mini player's square window): the swap chain and the layers' surfaces
    /// only grow, and the root is clipped to the box (`alloc` = the swap chain's real size; `clip_set` = the clip).
    boxed: bool,
    alloc: (u32, u32),
    clip_set: Option<(u32, u32)>,
    /// The target's root: holds the live glass (`backdrop`, at the bottom) and `root` (the window's own visuals).
    outer: Option<IDCompositionVisual2>,
    /// The live glass behind a see-through window (backdrop.rs): its capture and its blurred visual.
    backdrop: Option<(crate::backdrop::Capture, IDCompositionVisual2)>,
}

struct VideoVis {
    clip: IDCompositionVisual2,
    vis: IDCompositionVisual2,
    swap: Option<IDXGISwapChain1>,
    id: u64,
    attached: bool,
    place: Option<crate::player::Place>,
}

/// Process-wide picture ids (every window shares the render thread's picture table).
static NEXT_IMAGE: AtomicU32 = AtomicU32::new(16);
pub fn new_image_id() -> u32 {
    NEXT_IMAGE.fetch_add(1, Ordering::Relaxed)
}

/// Is part `u` of a layer drawn over completely by the newer part `by`? (None = the whole layer: always kept, a
/// surface may be bigger than the layer.)
fn covered(u: Option<(i32, i32, u32, u32)>, by: Option<(i32, i32, u32, u32)>) -> bool {
    let (Some(u), Some(b)) = (u, by) else { return false };
    u.0 >= b.0 && u.1 >= b.1 && u.0 + u.2 as i32 <= b.0 + b.2 as i32 && u.1 + u.3 as i32 <= b.1 + b.3 as i32
}

fn render_thread(rx: Receiver<Msg>, stats: Arc<Stats>) {
    unsafe {
        let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
    }
    let mut r = match unsafe { Renderer::new(stats, false) } {
        Ok(r) => r,
        Err(e) => {
            util::log(&format!("render: device failed {e:?}"));
            return;
        }
    };
    util::mark("gpu_ready");
    let mut pending: Vec<Msg> = Vec::new();
    // pictures let go (switching): 0.6 s after the last one, the driver's caches of freed memory go back too
    let mut trim_at: Option<std::time::Instant> = None;
    // the devices could not be made again yet (the card still away: a driver update): tried again then
    let mut retry_at: Option<std::time::Instant> = None;
    loop {
        if retry_at.is_some_and(|t| std::time::Instant::now() >= t) {
            retry_at = r.try_recover();
        }
        let m = match pending.pop() {
            Some(m) => m,
            None => {
                let wait = match (trim_at, retry_at) {
                    (Some(a), Some(b)) => Some(a.min(b)),
                    (a, b) => a.or(b),
                };
                let got = match wait {
                    Some(t) => rx.recv_timeout(t.saturating_duration_since(std::time::Instant::now())),
                    None => rx.recv().map_err(|_| std::sync::mpsc::RecvTimeoutError::Disconnected),
                };
                match got {
                    Ok(m) => m,
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) if retry_at.is_some_and(|t| std::time::Instant::now() >= t) => continue,
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                        trim_at = None;
                        unsafe {
                            if let Ok(ctx) = r.d3d.GetImmediateContext() {
                                ctx.Flush();
                            }
                            if let Ok(d3) = r.d3d.cast::<IDXGIDevice3>() {
                                d3.Trim();
                            }
                        }
                        continue;
                    }
                    Err(_) => return,
                }
            }
        };
        match m {
            Msg::Init(hwnd) => {
                if let Err(e) = unsafe { r.init(HWND(hwnd as _)) } {
                    util::log(&format!("render: init failed {e:?}"));
                }
            }
            Msg::Image { id, bmp, blur } => {
                if let Err(e) = unsafe { r.upload(id, &bmp.0, blur) } {
                    util::log(&format!("render: image failed {e:?}"));
                    if r.lost(&e) {
                        retry_at = r.try_recover();
                    }
                }
            }
            Msg::Check => {
                let e = windows::core::Error::from(windows::Win32::Foundation::E_FAIL);
                if r.lost(&e) {
                    util::log("render: the device was lost meanwhile (back from sleep?)");
                    retry_at = r.try_recover();
                }
            }
            Msg::Quit(d) => {
                drop(r);
                d.signal();
                return;
            }
            Msg::Close(hwnd, d) => {
                r.lost_hwnds.retain(|&h| h != hwnd);
                r.close_window(hwnd);
                d.signal();
            }
            Msg::Flush(hwnd, sync) => {
                if r.switch_to(hwnd) {
                    unsafe { r.flush_held(sync) };
                }
            }
            Msg::DropImage(id) => {
                r.images.remove(&id);
                trim_at = Some(std::time::Instant::now() + std::time::Duration::from_millis(600));
            }
            Msg::Blur(id) => {
                if r.images.get(&id).map(|i| i.blurred.is_none()).unwrap_or(false) {
                    r.pending_blur.push(id);
                }
            }
            Msg::Frame(hwnd, mut f) => {
                if !r.switch_to(hwnd) {
                    if let Some(d) = f.done.take() {
                        d.signal(); // (a window waiting for the card to come back)
                    }
                    continue;
                }
                // Draw only the newest frame, but keep content from frames it replaces.
                let mut dones: Vec<Arc<Done>> = f.done.take().into_iter().collect();
                // a crossfade's picture must be the old frame itself: nothing newer may replace it
                let keep_alone = f.shot.as_deref().map(|s| s.starts_with("crossfade:")).unwrap_or(false);
                while let Some(n) = if keep_alone { None } else { rx.try_recv().ok() } {
                    match n {
                        Msg::Frame(h2, mut g) if h2 == hwnd => {
                            dones.extend(g.done.take());
                            if g.base.is_none() {
                                g.base = f.base.take();
                            }
                            for l in g.layers.iter_mut() {
                                let Some(old) = f.layers.iter_mut().find(|o| o.id == l.id && o.px == l.px) else { continue };
                                if l.content.is_none() {
                                    l.content = old.content.take();
                                    l.update = old.update;
                                    l.earlier = std::mem::take(&mut old.earlier);
                                } else if l.update.is_some() {
                                    // the newer frame redraws only a part: the older parts must still be drawn
                                    let mut e = std::mem::take(&mut old.earlier);
                                    if let Some(c) = old.content.take() {
                                        e.push((old.update, c));
                                    }
                                    e.append(&mut l.earlier);
                                    // (28 Dec 2026: a part the newest one covers is not drawn: scrolling Settings drew
                                    // every waiting picture of the page, up to 5 in one frame. `--parts-old` = before)
                                    if !util::flag("--parts-old") {
                                        let newest = l.update;
                                        e.retain(|(u, _)| !covered(*u, newest));
                                    }
                                    l.earlier = e;
                                }
                            }
                            if g.shot.is_none() {
                                g.shot = f.shot.take();
                            }
                            if matches!(g.video, VideoCmd::Keep) {
                                g.video = std::mem::replace(&mut f.video, VideoCmd::Keep);
                            }
                            if g.video_blur.is_none() {
                                g.video_blur = f.video_blur;
                            }
                            g.hold = g.hold || f.hold;
                            f = g;
                        }
                        other => {
                            pending.insert(0, other);
                            break;
                        }
                    }
                }
                let t0 = std::time::Instant::now();
                let hwnd_now = r.w.hwnd;
                match unsafe { r.frame(f) } {
                    Err(e) => {
                        util::log(&format!("render: frame failed {e:?}"));
                        r.stats.failing.store(true, Ordering::Relaxed);
                        if r.lost(&e) {
                            retry_at = r.try_recover();
                        }
                    }
                    Ok(()) if r.w.hwnd == hwnd_now => r.stats.failing.store(false, Ordering::Relaxed),
                    Ok(()) => {}
                }
                r.stats.draw_us.fetch_add(t0.elapsed().as_micros() as u64, Ordering::Relaxed);
                r.stats.render_cycles.store(util::thread_cycles(), Ordering::Relaxed);
                for d in dones {
                    d.signal();
                }
                if !r.pending_blur.is_empty() && !r.w.first {
                    for id in std::mem::take(&mut r.pending_blur) {
                        if let Err(e) = unsafe { r.make_blur(id) } {
                            util::log(&format!("render: blur failed {e:?}"));
                        }
                    }
                    unsafe {
                        // every window: any of them may show these pictures
                        for h in std::iter::once(r.w.hwnd).chain(r.others.keys().copied()) {
                            let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(Some(HWND(h as _)), WM_APP_BLURRED, WPARAM(0), LPARAM(0));
                        }
                    }
                }
            }
        }
    }
}

impl Renderer {
    /// `wait`: without a card this fails (the caller tries again) instead of going over to software drawing.
    unsafe fn new(stats: Arc<Stats>, wait: bool) -> Result<Renderer> {
        unsafe {
            let mut d3d = None;
            let hw = if no_hw_gpu() || util::since_start_ms() < f64::from_bits(FAKE_NO_CARD.load(Ordering::Relaxed)) {
                Err(windows::core::Error::from(windows::Win32::Graphics::Dxgi::DXGI_ERROR_UNSUPPORTED))
            } else {
                D3D11CreateDevice(
                    None,
                    D3D_DRIVER_TYPE_HARDWARE,
                    HMODULE::default(),
                    D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
                    None,
                    D3D11_SDK_VERSION,
                    Some(&mut d3d),
                    None,
                    None,
                )
            };
            if let Err(e) = hw {
                // no working graphics driver (some virtual machines, a broken driver): Windows' own software
                // drawing, so the window still shows photos (videos then say they can't play). Before, the drawing
                // thread ended and the window stayed empty. READINESS B3, 19 Dec 2026.
                if util::flag("--no-warp-old") || wait {
                    return Err(e);
                }
                util::log(&format!("render: no hardware device ({e:?}): Windows' software drawing (WARP)"));
                D3D11CreateDevice(
                    None,
                    windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_WARP,
                    HMODULE::default(),
                    D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                    None,
                    D3D11_SDK_VERSION,
                    Some(&mut d3d),
                    None,
                    None,
                )?;
                WARP.store(true, Ordering::Relaxed);
            } else {
                WARP.store(false, Ordering::Relaxed);
            }
            let Some(d3d) = d3d else { return Err(windows::core::Error::from(E_FAIL)) };
            let d3d: ID3D11Device = d3d;
            util::mark("d3d_device");
            d3d.cast::<ID3D11Multithread>()?.SetMultithreadProtected(true);
            // the video decodes on this device too (mf::dev)
            crate::mf::share_device(&d3d);
            let dxgi: IDXGIDevice = d3d.cast()?;
            let factory: IDXGIFactory2 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0))?;
            let d2f: ID2D1Factory1 = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let d2dev = d2f.CreateDevice(&dxgi)?;
            let dc = d2dev.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            dc.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            // Device3 when Windows has it (Windows 10): the same desktop device, plus effects (the video's blur behind
            // frosted Settings); else as before
            let dcomp: IDCompositionDesktopDevice = match DCompositionCreateDevice3(&d2dev) {
                Ok(d) => d,
                Err(e) => {
                    util::log(&format!("render: DCompositionCreateDevice3 failed ({e:?}): no effects"));
                    DCompositionCreateDevice2(&d2dev)?
                }
            };
            if self_test_live_glass(&dcomp) && !util::flag("--snapshot-glass") {
                LIVE_GLASS.store(true, Ordering::Relaxed);
            }
            let brush = dc.CreateSolidColorBrush(&c(Color::grey(1.0, 1.0)), None)?;
            let blur = dc.CreateEffect(&CLSID_D2D1GaussianBlur)?;
            blur.SetValue(D2D1_GAUSSIANBLUR_PROP_STANDARD_DEVIATION.0 as u32, D2D1_PROPERTY_TYPE_FLOAT, &6.0f32.to_le_bytes())?;
            blur.SetValue(D2D1_GAUSSIANBLUR_PROP_BORDER_MODE.0 as u32, D2D1_PROPERTY_TYPE_ENUM, &(D2D1_BORDER_MODE_HARD.0 as u32).to_le_bytes())?;
            Ok(Renderer {
                lost_hwnds: Vec::new(),
                lost_since: None,
                d3d,
                dxgi,
                factory,
                dc,
                dcomp,
                brush,
                blur,
                images: HashMap::new(),
                icon_geo: Default::default(),
                icon_stroke: Default::default(),
                stats,
                pending_blur: Vec::new(),
                w: WinGpu::default(),
                others: HashMap::new(),
            })
        }
    }

    /// Was that error the graphics card going away (a driver update or crash, a TDR, sleep)? Then the device says
    /// so too (or the test's stand-in does).
    fn lost(&self, e: &windows::core::Error) -> bool {
        let gone = [DXGI_ERROR_DEVICE_REMOVED, DXGI_ERROR_DEVICE_RESET, DXGI_ERROR_DEVICE_HUNG, D2DERR_RECREATE_TARGET].contains(&e.code());
        let removed = unsafe { self.d3d.GetDeviceRemovedReason() }.is_err() || FAKE_LOST.load(Ordering::Relaxed);
        gone || removed
    }

    /// The device is lost: everything on it is made again (1.x's WPF does this by itself; 2.0 had no way back: every
    /// frame failed and every video said "no room on the graphics card" until it was closed; agent round, 19 Dec
    /// 2026). Returns when to try again if the card isn't back yet.
    fn try_recover(&mut self) -> Option<std::time::Instant> {
        if util::flag("--device-lost-old") {
            return None;
        }
        match unsafe { self.recover() } {
            Ok(()) => None,
            Err(e) => {
                util::log(&format!("render: devices not made again yet ({e:?}): again in a second"));
                Some(std::time::Instant::now() + std::time::Duration::from_secs(1))
            }
        }
    }

    unsafe fn recover(&mut self) -> Result<()> {
        unsafe {
            let why = self.d3d.GetDeviceRemovedReason();
            let t0 = std::time::Instant::now();
            // (windows from an attempt that failed are kept: the card wasn't back yet)
            let mut hwnds = std::mem::take(&mut self.lost_hwnds);
            for h in std::iter::once(self.w.hwnd).chain(self.others.keys().copied()) {
                if h != 0 && !hwnds.contains(&h) {
                    hwnds.push(h);
                }
            }
            self.lost_hwnds = hwnds.clone();
            util::log(&format!("render: the graphics card was lost ({why:?}): making the devices again for {} window(s)", hwnds.len()));
            // every window's visuals, targets and swap chains go first (a window has one composition target at a
            // time), and every picture on the old card
            self.w = WinGpu::default();
            self.others.clear();
            self.images.clear();
            self.pending_blur.clear();
            self.icon_geo.borrow_mut().clear();
            *self.icon_stroke.borrow_mut() = None;
            let _ = self.dcomp.Commit();
            if FAKE_SLOW.swap(false, Ordering::Relaxed) {
                return Err(windows::core::Error::from(DXGI_ERROR_DEVICE_REMOVED));
            }
            // a driver update takes the card away for some seconds: going over to software drawing at the first try kept
            // the window slow and videos dead until FastViewer was closed (code review, 21 Dec 2026)
            let away = self.lost_since.get_or_insert(t0).elapsed();
            let fresh = Renderer::new(self.stats.clone(), away < CARD_WAIT && !WARP.load(Ordering::Relaxed) && !util::flag("--warp-soon-old"))?;
            *self = fresh;
            FAKE_LOST.store(false, Ordering::Relaxed);
            // the video's side of the device (players made from now on use the new card)
            let video_ok = crate::mf::reset_device(&self.d3d);
            // every picture made so far was on the old card: forgotten once for all windows, before any asks again
            crate::images::forget_all();
            crate::strip::forget_all();
            for &h in &hwnds {
                if let Err(e) = self.init(HWND(h as _)) {
                    util::log(&format!("render: window {h:#x} not set up again {e:?}"));
                }
            }
            self.stats.recoveries.fetch_add(1, Ordering::Relaxed);
            util::log(&format!("render: devices made again in {:.0} ms", t0.elapsed().as_secs_f64() * 1000.0));
            for &h in &hwnds {
                let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(Some(HWND(h as _)), WM_APP_DEVICE_RESET, WPARAM(0), LPARAM(0));
            }
            // (software drawing has no video device at all: trying again every second made every device anew: I3)
            if !video_ok && !WARP.load(Ordering::Relaxed) {
                return Err(windows::core::Error::from(E_FAIL)); // the video's device: tried again in a second
            }
            Ok(())
        }
    }

    /// Makes `hwnd`'s state the current one (`w`), parking the previous window's.
    fn switch_to(&mut self, hwnd: isize) -> bool {
        if self.w.hwnd == hwnd {
            return true;
        }
        let Some(next) = self.others.remove(&hwnd) else { return false };
        let prev = std::mem::replace(&mut self.w, next);
        if prev.hwnd != 0 {
            self.others.insert(prev.hwnd, prev);
        }
        true
    }

    /// A window closed: its visuals and swap chain go (the device and pictures stay for the other windows).
    fn close_window(&mut self, hwnd: isize) {
        if self.switch_to(hwnd) {
            self.w = WinGpu::default();
            unsafe {
                let _ = self.dcomp.Commit();
            }
        }
    }

    unsafe fn init(&mut self, hwnd: HWND) -> Result<()> {
        unsafe {
            let prev = std::mem::take(&mut self.w);
            if prev.hwnd != 0 {
                self.others.insert(prev.hwnd, prev);
            }
            self.w.first = true;
            self.w.scale = 1.0;
            self.w.mirrors = if util::arg("--test").is_some() { Some(Vec::new()) } else { None };
            let target = self.dcomp.CreateTargetForHwnd(hwnd, true)?;
            let outer = self.dcomp.CreateVisual()?;
            let root = self.dcomp.CreateVisual()?;
            outer.AddVisual(&root, true, None::<&IDCompositionVisual>)?;
            target.SetRoot(&outer)?;
            self.w.outer = Some(outer);
            let bh = self.dcomp.CreateVisual()?;
            root.AddVisual(&bh, true, None::<&IDCompositionVisual>)?;
            self.w.base_hov = Some(bh);
            self.w.target = Some(target);
            self.w.root = Some(root);
            self.w.hwnd = hwnd.0 as isize;
            let _ = &self.d3d;
            Ok(())
        }
    }

    unsafe fn upload(&mut self, id: u32, src: &IWICBitmapSource, blur: bool) -> Result<()> {
        unsafe {
            let bmp = self.dc.CreateBitmapFromWicBitmap(src, None)?;
            let s = bmp.GetPixelSize();
            let (w, h) = (s.width as f32, s.height as f32);
            self.images.insert(id, Img { bmp, blurred: None, w, h });
            util::mark(&format!("image{id}_on_gpu"));
            if blur {
                self.pending_blur.push(id);
            }
            Ok(())
        }
    }

    /// Makes the frosted-glass copy of a picture (after the first frame is on screen: not on the start-up path).
    unsafe fn make_blur(&mut self, id: u32) -> Result<()> {
        unsafe {
            let Some(img) = self.images.get(&id) else { return Ok(()) };
            let (bmp, w, h) = (img.bmp.clone(), img.w, img.h);
            {
                // A quarter-size blurred copy, made once: drawing it later costs nothing extra. It has a see-through
                // margin (BLUR_PAD): the blur fades out into it, and outside the picture the glass shows what really
                // lies behind it. (Until 1 Dec 2026 the copy ended at the picture's edge and the glass brush stretched
                // the edge's colours over everything beyond: strong colour bands over a plain black background.)
                let (iw, ih) = (((w / 4.0) as u32).max(1), ((h / 4.0) as u32).max(1));
                let (bw, bh) = (iw + 2 * BLUR_PAD, ih + 2 * BLUR_PAD);
                let props = D2D1_BITMAP_PROPERTIES1 {
                    pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                    dpiX: 96.0,
                    dpiY: 96.0,
                    bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET,
                    ..Default::default()
                };
                let small = self.dc.CreateBitmap(D2D_SIZE_U { width: bw, height: bh }, None, 0, &props)?;
                let old = self.dc.GetTarget().ok();
                self.dc.SetTarget(&small);
                self.dc.SetDpi(96.0, 96.0);
                self.dc.BeginDraw();
                self.dc.Clear(Some(&c(Color::grey(0.0, 0.0))));
                self.dc.SetTransform(&Matrix3x2 { M11: iw as f32 / w, M12: 0.0, M21: 0.0, M22: ih as f32 / h, M31: BLUR_PAD as f32, M32: BLUR_PAD as f32 });
                self.dc.DrawBitmap(&bmp, None, 1.0, D2D1_INTERPOLATION_MODE_LINEAR, None, None);
                self.dc.SetTransform(&translate(0.0, 0.0));
                self.dc.EndDraw(None, None)?;
                // blur the small copy into a second one
                let out = self.dc.CreateBitmap(D2D_SIZE_U { width: bw, height: bh }, None, 0, &props)?;
                self.blur.SetInput(0, &small, true);
                self.dc.SetTarget(&out);
                self.dc.BeginDraw();
                self.dc.Clear(Some(&c(Color::grey(0.0, 0.0))));
                self.dc.DrawImage(&self.blur.GetOutput()?, None, None, D2D1_INTERPOLATION_MODE_LINEAR, D2D1_COMPOSITE_MODE_SOURCE_OVER);
                self.dc.EndDraw(None, None)?;
                self.blur.SetInput(0, None::<&ID2D1Image>, true);
                self.dc.SetTarget(old.as_ref());
                if let Some(i) = self.images.get_mut(&id) {
                    i.blurred = Some(out);
                }
            }
            util::mark(&format!("image{id}_blurred"));
            Ok(())
        }
    }

    unsafe fn ensure_swap(&mut self, w: u32, h: u32) -> Result<()> {
        unsafe {
            // (the back buffer too: a resize that failed half way let it go and left the old size standing; going
            // back to that size then drew into nothing and closed the app. READINESS B3, 19 Dec 2026)
            let back_ok = self.w.back.is_some() || util::flag("--resize-fail-old");
            if self.w.swap.is_some() && back_ok && self.w.size == (w, h) && (self.w.boxed || self.w.alloc == (w, h)) {
                return Ok(());
            }
            // the square window: the buffers big enough already are kept (the root's clip hides the rest)
            if self.w.boxed && self.w.swap.is_some() && self.w.back.is_some() && self.w.alloc.0 >= w && self.w.alloc.1 >= h {
                self.w.size = (w, h);
                return Ok(());
            }
            let (w, h, lw, lh) = if self.w.boxed { (w.max(self.w.alloc.0), h.max(self.w.alloc.1), w, h) } else { (w, h, w, h) };
            self.dc.SetTarget(None::<&ID2D1Image>);
            self.w.back = None;
            if self.w.swap.is_some() && FAKE_RESIZE_FAIL.load(Ordering::Relaxed) {
                util::log("render: (test) the swap chain resize fails");
                return Err(windows::core::Error::from(E_FAIL));
            }
            if let Some(s) = &self.w.swap {
                s.ResizeBuffers(2, w, h, DXGI_FORMAT_UNKNOWN, DXGI_SWAP_CHAIN_FLAG(0))?;
            } else {
                let desc = DXGI_SWAP_CHAIN_DESC1 {
                    Width: w,
                    Height: h,
                    Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                    BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                    BufferCount: 2,
                    Scaling: DXGI_SCALING_STRETCH,
                    SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                    AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
                    ..Default::default()
                };
                let swap = self.factory.CreateSwapChainForComposition(&self.dxgi, &desc, None)?;
                if let Some(root) = &self.w.root {
                    root.SetContent(&swap)?;
                }
                self.w.swap = Some(swap);
            }
            let surf: IDXGISurface = self.w.swap.as_ref().unwrap().GetBuffer(0)?;
            let props = D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                dpiX: 96.0,
                dpiY: 96.0,
                bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
                ..Default::default()
            };
            self.w.back = Some(self.dc.CreateBitmapFromDxgiSurface(&surf, Some(&props))?);
            self.w.alloc = (w, h);
            self.w.size = (lw, lh);
            Ok(())
        }
    }

    /// Hands over what a held frame drew: the layers and the video's place (one commit), then the picture.
    unsafe fn flush_held(&mut self, sync: u32) {
        unsafe {
            let (changed, presented) = std::mem::take(&mut self.w.held);
            if changed {
                let _ = self.dcomp.Commit();
            }
            if presented {
                if let Some(sw) = self.w.swap.as_ref() {
                    let _ = sw.Present(sync, DXGI_PRESENT(0));
                }
            }
        }
    }

    unsafe fn frame(&mut self, f: Frame) -> Result<()> {
        unsafe {
            if FAKE_LOST.load(Ordering::Relaxed) {
                return Err(windows::core::Error::from(DXGI_ERROR_DEVICE_REMOVED));
            }
            if self.w.root.is_none() || f.w == 0 || f.h == 0 {
                return Ok(());
            }
            let hold = f.hold;
            self.w.scale = f.scale;
            self.w.boxed = f.boxed;
            let resized = self.w.size != (f.w, f.h) || self.w.swap.is_none();
            let tf0 = std::time::Instant::now();
            self.ensure_swap(f.w, f.h)?;
            let t_swap = tf0.elapsed().as_secs_f64() * 1000.0;
            let mut presented = false;
            if let Some(cmds) = &f.base {
                let dc = self.dc.clone();
                let Some(back) = self.w.back.clone() else {
                    return Err(windows::core::Error::from(E_FAIL)); // (never: ensure_swap made it; no unwrap here)
                };
                dc.SetTarget(&back);
                dc.SetDpi(96.0 * f.scale, 96.0 * f.scale);
                dc.BeginDraw();
                dc.Clear(Some(&c(Color::grey(0.0, 0.0))));
                self.stats.stage_img.store(cmds.iter().any(|x| matches!(x, Cmd::Image { opacity, .. } if *opacity > 0.5)), Ordering::Relaxed);
                self.exec(&dc, cmds, translate(0.0, 0.0));
                dc.EndDraw(None, None)?;
                dc.SetTarget(None::<&ID2D1Image>);
                // (handed over at the end of this frame, together with the video layer and the bars: handed over
                // here, the picture was on the screen 10-30 ms before them whenever the bars had to be redrawn too;
                // in a mini player that takes a new shape that showed the old video in the new window)
                presented = true;
                self.stats.base_draws.fetch_add(1, Ordering::Relaxed);
            } else if resized {
                util::log("render: resized without base content");
            }
            if f.shot.as_deref() == Some("verify") {
                if let Err(e) = self.verify(&f.layers) {
                    util::log(&format!("verify failed {e:?}"));
                }
            }
            if let Some(b) = f.video_blur {
                self.w.video_blur = b;
            }
            let t_base = tf0.elapsed().as_secs_f64() * 1000.0;
            let vchanged = self.apply_video(&f.video)? | self.apply_video_blur()?;
            let t_video = tf0.elapsed().as_secs_f64() * 1000.0;
            let changed = self.apply_layers(&f.layers)? | self.apply_hovers(&f.hovers)? | vchanged;
            let t_layers = tf0.elapsed().as_secs_f64() * 1000.0;
            // (`--render-log`: where a slow frame's time went; 13 Dec 2026, the mini player's video switches)
            let rl = RLOG.with(|r| std::mem::take(&mut *r.borrow_mut()));
            if crate::util::flag("--render-log") && t_layers > 4.0 {
                util::log(&format!("render: slow frame {t_layers:.1} ms: swap resize {t_swap:.1} (resized {resized}), base to {t_base:.1}, video to {t_video:.1}, layers to {t_layers:.1}; {}x{};{rl}", f.w, f.h));
            }
            let changed = changed | (LIVE_GLASS.load(Ordering::Relaxed) && self.sync_vglass()?);
            let changed = changed | self.apply_round(f.round, f.origin)? | self.sync_backdrop()?;
            // the UI's place in the window: in the same commit as its new picture (the mini player's new shape)
            let changed = changed
                | match self.w.root.as_ref() {
                    Some(root) if self.w.origin_set != f.origin => {
                        root.SetOffsetX2(f.origin.0 as f32)?;
                        root.SetOffsetY2(f.origin.1 as f32)?;
                        self.w.origin_set = f.origin;
                        true
                    }
                    _ => false,
                };
            // the box's clip (its buffers may be bigger than the box), in the same commit
            let want_clip = f.boxed.then_some((f.w, f.h));
            let changed = changed
                | match self.w.root.clone() {
                    Some(root) if self.w.clip_set != want_clip => {
                        match want_clip {
                            Some((cw, ch)) => {
                                let clip = self.dcomp.CreateRectangleClip()?;
                                clip.SetLeft2(0.0)?;
                                clip.SetTop2(0.0)?;
                                clip.SetRight2(cw as f32)?;
                                clip.SetBottom2(ch as f32)?;
                                root.SetClip(&clip)?;
                            }
                            None => root.SetClip(None::<&IDCompositionClip>)?,
                        }
                        self.w.clip_set = want_clip;
                        true
                    }
                    _ => false,
                };
            let changed = changed
                | match f.cover {
                    Some((ms, col)) => match self.cover(ms, col) {
                        Ok(()) => true,
                        Err(e) => {
                            util::log(&format!("cover failed {e:?}"));
                            false
                        }
                    },
                    None => false,
                };
            if let Some(ms) = f.shot.as_deref().and_then(|p| p.strip_prefix("crossfade:")).and_then(|m| m.parse::<f64>().ok()) {
                if let Err(e) = self.crossfade(&f, ms) {
                    util::log(&format!("crossfade failed {e:?}"));
                }
            } else if let Some(p) = f.shot.as_ref().filter(|p| p.as_str() != "verify") {
                match self.save_shot(&f, p) {
                    Ok(()) => util::log(&format!("shot saved {p}")),
                    Err(e) => util::log(&format!("shot failed {p}: {e:?}")),
                }
            }
            if self.w.fade.as_ref().map(|x| std::time::Instant::now() >= x.1).unwrap_or(false) {
                if let (Some((v, _)), Some(root)) = (self.w.fade.take(), self.w.root.as_ref()) {
                    root.RemoveVisual(&v)?;
                }
            }
            // (a held frame before this one that nobody handed over yet goes with this one)
            let (changed, presented) = (changed || self.w.held.0, presented || self.w.held.1);
            self.w.held = (false, false);
            if hold && !self.w.first {
                self.w.held = (changed, presented);
                return Ok(());
            }
            if changed || self.w.first {
                let tc = std::time::Instant::now();
                self.dcomp.Commit()?;
                // (the tests' grabs take this box: what the compositor shows from now on)
                let bx = (f.boxed, f.origin, f.w, f.h);
                if self.w.box_set != bx {
                    self.w.box_set = bx;
                    let r = f.boxed.then(|| RECT { left: f.origin.0, top: f.origin.1, right: f.origin.0 + f.w as i32, bottom: f.origin.1 + f.h as i32 });
                    crate::window::publish_box(self.w.hwnd, r);
                }
                self.stats.prof[3].fetch_add(tc.elapsed().as_micros() as u64, Ordering::Relaxed);
            }
            if presented {
                let hr = self.w.swap.as_ref().unwrap().Present(1, DXGI_PRESENT(0));
                if hr.is_err() && self.w.first {
                    util::log(&format!("present {hr:?}"));
                }
            }
            if presented || changed {
                self.stats.presents.fetch_add(1, Ordering::Relaxed);
                if !self.stats.stage_img.load(Ordering::Relaxed) && !self.w.video.as_ref().map(|v| v.attached).unwrap_or(false) {
                    self.stats.stage_empty.fetch_add(1, Ordering::Relaxed);
                }
            }
            if self.w.first && presented {
                self.w.first = false;
                util::mark("first_present");
            }
            Ok(())
        }
    }

    /// Draws `cmds` into a layer-sized bitmap (covering `px`), only inside `u` (window pixels), keeping the rest.
    unsafe fn draw_into(&self, target: &ID2D1Bitmap1, px: (i32, i32, u32, u32), u: (i32, i32, u32, u32), cmds: &[Cmd]) -> Result<()> {
        unsafe {
            let s = self.w.scale;
            let dc = self.dc.clone();
            let old_aa = dc.GetTextAntialiasMode();
            dc.SetTarget(target);
            dc.SetDpi(96.0 * s, 96.0 * s);
            dc.BeginDraw();
            dc.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let base = translate(-px.0 as f32 / s, -px.1 as f32 / s);
            dc.SetTransform(&base);
            let area = Rect::new(u.0 as f32 / s, u.1 as f32 / s, u.2 as f32 / s, u.3 as f32 / s);
            dc.PushAxisAlignedClip(&rf(&area), D2D1_ANTIALIAS_MODE_ALIASED);
            dc.Clear(Some(&c(Color::grey(0.0, 0.0))));
            self.exec(&dc, cmds, base);
            dc.PopAxisAlignedClip();
            dc.EndDraw(None, None)?;
            dc.SetTransform(&translate(0.0, 0.0));
            dc.SetTextAntialiasMode(old_aa);
            dc.SetTarget(None::<&ID2D1Image>);
            Ok(())
        }
    }

    unsafe fn target_bitmap(&self, w: u32, h: u32) -> Result<ID2D1Bitmap1> {
        unsafe {
            let s = self.w.scale;
            let props = D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                dpiX: 96.0 * s,
                dpiY: 96.0 * s,
                bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET,
                ..Default::default()
            };
            self.dc.CreateBitmap(D2D_SIZE_U { width: w, height: h }, None, 0, &props)
        }
    }

    unsafe fn read_px(&self, b: &ID2D1Bitmap1, w: u32, h: u32) -> Result<Vec<u8>> {
        unsafe {
            let props = D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                dpiX: 96.0,
                dpiY: 96.0,
                bitmapOptions: D2D1_BITMAP_OPTIONS_CPU_READ | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
                ..Default::default()
            };
            let cpu = self.dc.CreateBitmap(D2D_SIZE_U { width: w, height: h }, None, 0, &props)?;
            cpu.CopyFromBitmap(None, b, None)?;
            let map = cpu.Map(D2D1_MAP_OPTIONS_READ)?;
            let mut v = Vec::with_capacity((w * h * 4) as usize);
            for y in 0..h {
                let row = std::slice::from_raw_parts(map.bits.add((y * map.pitch) as usize), (w * 4) as usize);
                v.extend_from_slice(row);
            }
            cpu.Unmap()?;
            Ok(v)
        }
    }

    /// Test runs: the same part drawn into the layer's mirror (built from partial updates only).
    unsafe fn mirror_draw(&mut self, id: u64, px: (i32, i32, u32, u32), u: (i32, i32, u32, u32), cmds: &[Cmd]) -> Result<()> {
        unsafe {
            let Some(mut list) = self.w.mirrors.take() else { return Ok(()) };
            let (w, h) = (px.2.max(1), px.3.max(1));
            let pos = list.iter().position(|m| m.0 == id);
            if pos.map(|p| (list[p].2 .2.max(1), list[p].2 .3.max(1)) != (w, h)).unwrap_or(true) {
                if let Some(p) = pos {
                    list.remove(p);
                }
                list.push((id, self.target_bitmap(w, h)?, px));
            }
            let i = list.iter().position(|m| m.0 == id).unwrap();
            list[i].2 = px;
            let r = self.draw_into(&list[i].1, px, u, cmds);
            self.w.mirrors = Some(list);
            r
        }
    }

    /// Test runs: each layer's mirror (partial updates only) against a full redraw of the same frame.
    unsafe fn verify(&mut self, msgs: &[LayerMsg]) -> Result<()> {
        unsafe {
            let Some(list) = self.w.mirrors.take() else { return Ok(()) };
            let (mut checked, mut bad, mut worst) = (0, 0, 0u32);
            for m in msgs {
                let Some(cmds) = &m.content else { continue };
                if m.update.is_some() {
                    continue;
                }
                let Some((_, mb, mpx)) = list.iter().find(|x| x.0 == m.id) else { continue };
                if *mpx != m.px {
                    continue;
                }
                let (w, h) = (m.px.2.max(1), m.px.3.max(1));
                let full = self.target_bitmap(w, h)?;
                self.draw_into(&full, m.px, (m.px.0, m.px.1, w, h), cmds)?;
                let a = self.read_px(mb, w, h)?;
                let b = self.read_px(&full, w, h)?;
                let (mut n, mut mx) = (0usize, 0u32);
                for (x, y) in a.iter().zip(b.iter()) {
                    let d = (*x as i32 - *y as i32).unsigned_abs();
                    if d > 2 {
                        n += 1;
                    }
                    mx = mx.max(d);
                }
                checked += 1;
                if n > 0 {
                    bad += 1;
                    util::log(&format!("verify layer {}: {} bytes differ, max {}", m.id, n, mx));
                }
                worst = worst.max(mx);
            }
            util::log(&format!("verify: {checked} layers checked, {bad} differ from a full redraw (max channel difference {worst})"));
            self.w.mirrors = Some(list);
            Ok(())
        }
    }

    /// Draws a whole frame (base + every layer at its current property values) into a bitmap and saves it as PNG.
    /// The whole frame (base, hovers, layers at their resting values) drawn into one bitmap.
    unsafe fn compose(&mut self, f: &Frame) -> Result<ID2D1Bitmap1> {
        unsafe {
            let (w, h, s) = (f.w, f.h, f.scale);
            let props = D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                dpiX: 96.0 * s,
                dpiY: 96.0 * s,
                bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET,
                ..Default::default()
            };
            let tgt = self.dc.CreateBitmap(D2D_SIZE_U { width: w, height: h }, None, 0, &props)?;
            let dc = self.dc.clone();
            dc.SetTarget(&tgt);
            dc.SetDpi(96.0 * s, 96.0 * s);
            dc.BeginDraw();
            dc.Clear(Some(&c(Color::grey(0.0, 1.0))));
            if let Some(b) = &f.base {
                self.exec(&dc, b, translate(0.0, 0.0));
            }
            self.shot_hovers(&dc, f, 0, (0, 0));
            for l in &f.layers {
                let Some(cmds) = &l.content else { continue };
                let (ox, oy) = ((l.px.0 as f32 + l.origin.0) / s, (l.px.1 as f32 + l.origin.1) / s);
                let k = l.scale.value;
                let m = Matrix3x2 { M11: k, M12: 0.0, M21: 0.0, M22: k, M31: ox * (1.0 - k) + l.dx.value, M32: oy * (1.0 - k) + l.dy.value };
                let p = D2D1_LAYER_PARAMETERS1 {
                    contentBounds: D2D_RECT_F { left: -1e7, top: -1e7, right: 1e7, bottom: 1e7 },
                    geometricMask: std::mem::ManuallyDrop::new(None),
                    maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                    maskTransform: translate(0.0, 0.0),
                    opacity: l.opacity.value.clamp(0.0, 1.0),
                    opacityBrush: std::mem::ManuallyDrop::new(None),
                    layerOptions: D2D1_LAYER_OPTIONS1_NONE,
                };
                dc.PushLayer(&p, None::<&ID2D1Layer>);
                dc.SetTransform(&m);
                // same bounds as the layer's surface on screen
                let area = Rect::new(l.px.0 as f32 / s, l.px.1 as f32 / s, l.px.2 as f32 / s, l.px.3 as f32 / s);
                dc.PushAxisAlignedClip(&rf(&area), D2D1_ANTIALIAS_MODE_ALIASED);
                self.exec(&dc, cmds, m);
                self.shot_hovers(&dc, f, l.id, (l.px.0, l.px.1));
                dc.PopAxisAlignedClip();
                dc.PopLayer();
                dc.SetTransform(&translate(0.0, 0.0));
            }
            dc.EndDraw(None, None)?;
            dc.SetTarget(None::<&ID2D1Image>);
            Ok(tgt)
        }
    }

    /// Crossfade (a look changed): this frame as a picture in a visual on top of everything, faded out by the
    /// compositor over `ms`, while the next frames (the new look) draw underneath. Removed when done.
    unsafe fn crossfade(&mut self, f: &Frame, ms: f64) -> Result<()> {
        unsafe {
            let Some(root) = self.w.root.clone() else { return Ok(()) };
            if let Some((v, _)) = self.w.fade.take() {
                root.RemoveVisual(&v)?;
            }
            let tgt = self.compose(f)?;
            let surf = self.dcomp.CreateSurface(f.w, f.h, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_ALPHA_MODE_PREMULTIPLIED)?;
            let mut off = POINT::default();
            let dc: ID2D1DeviceContext = surf.BeginDraw(None, &mut off)?;
            dc.SetDpi(96.0, 96.0);
            dc.SetTransform(&translate(0.0, 0.0));
            let dst = D2D_RECT_F { left: off.x as f32, top: off.y as f32, right: (off.x + f.w as i32) as f32, bottom: (off.y + f.h as i32) as f32 };
            dc.DrawBitmap(&tgt, Some(&dst), 1.0, D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR, None, None);
            surf.EndDraw()?;
            let visual = self.dcomp.CreateVisual()?;
            visual.SetContent(&surf)?;
            let v3: IDCompositionVisual3 = visual.cast()?;
            let secs = (ms / 1000.0).max(0.01);
            let a = self.dcomp.CreateAnimation()?;
            // ease-out: quick at first, settling (opacity 1 -> 0)
            a.AddCubic(0.0, 1.0, (-3.0 / secs) as f32, (3.0 / (secs * secs)) as f32, (-1.0 / (secs * secs * secs)) as f32)?;
            a.End(secs, 0.0)?;
            v3.SetOpacity(&a)?;
            root.AddVisual(&visual, false, None::<&IDCompositionVisual>)?;
            self.w.fade = Some((visual, std::time::Instant::now() + std::time::Duration::from_secs_f64(secs + 0.05)));
            Ok(())
        }
    }

    /// A plain colour over the whole window, fading out (a 1x1 picture stretched far past any window's size, so the
    /// window may still change its size under it). Shares `fade` with the crossfade (one at a time).
    unsafe fn cover(&mut self, ms: f32, col: Color) -> Result<()> {
        unsafe {
            let Some(root) = self.w.root.clone() else { return Ok(()) };
            if let Some((v, _)) = self.w.fade.take() {
                root.RemoveVisual(&v)?;
            }
            let surf = self.dcomp.CreateSurface(1, 1, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_ALPHA_MODE_PREMULTIPLIED)?;
            let mut off = POINT::default();
            let dc: ID2D1DeviceContext = surf.BeginDraw(None, &mut off)?;
            dc.SetTransform(&translate(0.0, 0.0));
            dc.Clear(Some(&c(Color { a: 1.0, ..col })));
            surf.EndDraw()?;
            let visual = self.dcomp.CreateVisual()?;
            visual.SetContent(&surf)?;
            visual.SetBitmapInterpolationMode(DCOMPOSITION_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR)?;
            visual.SetTransform2(&Matrix3x2 { M11: 16384.0, M12: 0.0, M21: 0.0, M22: 16384.0, M31: 0.0, M32: 0.0 })?;
            let v3: IDCompositionVisual3 = visual.cast()?;
            let secs = (ms as f64 / 1000.0).max(0.01);
            let a = self.dcomp.CreateAnimation()?;
            a.AddCubic(0.0, 1.0, (-3.0 / secs) as f32, (3.0 / (secs * secs)) as f32, (-1.0 / (secs * secs * secs)) as f32)?;
            a.End(secs, 0.0)?;
            v3.SetOpacity(&a)?;
            root.AddVisual(&visual, false, None::<&IDCompositionVisual>)?;
            self.w.fade = Some((visual, std::time::Instant::now() + std::time::Duration::from_secs_f64(secs + 0.05)));
            self.stats.covers.fetch_add(1, Ordering::Relaxed);
            Ok(())
        }
    }

    unsafe fn save_shot(&mut self, f: &Frame, path: &str) -> Result<()> {
        unsafe {
            let (w, h) = (f.w, f.h);
            let tgt = self.compose(f)?;
            let props = D2D1_BITMAP_PROPERTIES1 { pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED }, dpiX: 96.0, dpiY: 96.0, ..Default::default() };
            let cpu_props = D2D1_BITMAP_PROPERTIES1 { bitmapOptions: D2D1_BITMAP_OPTIONS_CPU_READ | D2D1_BITMAP_OPTIONS_CANNOT_DRAW, ..props };
            let cpu = self.dc.CreateBitmap(D2D_SIZE_U { width: w, height: h }, None, 0, &cpu_props)?;
            cpu.CopyFromBitmap(None, &tgt, None)?;
            let map = cpu.Map(D2D1_MAP_OPTIONS_READ)?;
            let data = std::slice::from_raw_parts(map.bits, (map.pitch * h) as usize);
            let wic: IWICImagingFactory = windows::Win32::System::Com::CoCreateInstance(&CLSID_WICImagingFactory, None, windows::Win32::System::Com::CLSCTX_INPROC_SERVER)?;
            let stream = wic.CreateStream()?;
            stream.InitializeFromFilename(&HSTRING::from(path), GENERIC_WRITE.0)?;
            let enc = wic.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
            enc.Initialize(&stream, WICBitmapEncoderNoCache)?;
            let mut fr = None;
            enc.CreateNewFrame(&mut fr, std::ptr::null_mut())?;
            let fr = fr.unwrap();
            fr.Initialize(None)?;
            fr.SetSize(w, h)?;
            let mut fmt = GUID_WICPixelFormat32bppBGRA;
            fr.SetPixelFormat(&mut fmt)?;
            fr.WritePixels(h, map.pitch, data)?;
            fr.Commit()?;
            enc.Commit()?;
            cpu.Unmap()?;
            Ok(())
        }
    }

    /// Puts the playing video's swap chain where the picture is (above the base, below every layer), or takes it out.
    /// The player draws its picture at the new place before this returns, so the window's frame and the video's land
    /// together (resizing, zooming, turning). Returns true if the tree changed (needs a Commit).
    unsafe fn apply_video(&mut self, cmd: &VideoCmd) -> Result<bool> {
        unsafe {
            let Some(root) = self.w.root.clone() else { return Ok(false) };
            if util::flag("--video-debug") {
                match cmd {
                    VideoCmd::Keep => {}
                    VideoCmd::Hide => util::log(&format!("vcmd hide (attached {:?}) win {:?}", self.w.video.as_ref().map(|v| (v.id, v.attached)), self.w.size)),
                    VideoCmd::Show(sh, p) => util::log(&format!("vcmd show {} at {},{} {}x{} shown {} (attached {:?}) win {:?}", sh.id, p.x, p.y, p.w, p.h, sh.is_shown(), self.w.video.as_ref().map(|v| (v.id, v.attached)), self.w.size)),
                }
            }
            match cmd {
                VideoCmd::Keep => Ok(false),
                VideoCmd::Hide => {
                    if let Some(v) = self.w.video.as_mut() {
                        if v.attached {
                            root.RemoveVisual(&v.clip)?;
                            v.attached = false;
                            v.place = None;
                            return Ok(true);
                        }
                    }
                    Ok(false)
                }
                VideoCmd::Show(sh, place) => {
                    let swap = crate::player::set_place(sh, *place);
                    let Some(swap) = swap else {
                        // no picture yet: the poster under it shows meanwhile (another file's video goes now)
                        if let Some(v) = self.w.video.as_mut() {
                            if v.attached && v.id != sh.id {
                                root.RemoveVisual(&v.clip)?;
                                v.attached = false;
                                v.place = None;
                                return Ok(true);
                            }
                        }
                        return Ok(false);
                    };
                    if self.w.video.is_none() {
                        let clip = self.dcomp.CreateVisual()?;
                        let vis = self.dcomp.CreateVisual()?;
                        clip.AddVisual(&vis, false, None::<&IDCompositionVisual>)?;
                        vis.SetBitmapInterpolationMode(DCOMPOSITION_BITMAP_INTERPOLATION_MODE_LINEAR)?;
                        self.w.video = Some(VideoVis { clip, vis, swap: None, id: 0, attached: false, place: None });
                        self.w.video_blur_set = 0.0;
                    }
                    let v = self.w.video.as_mut().unwrap();
                    let mut changed = false;
                    if v.id != sh.id {
                        v.vis.SetContent(&swap)?;
                        v.id = sh.id;
                        changed = true;
                    }
                    v.swap = Some(swap);
                    if v.place != Some(*place) {
                        let (cx, cy, cw, ch) = place.clip;
                        v.clip.SetClip2(&D2D_RECT_F { left: cx as f32, top: cy as f32, right: (cx + cw) as f32, bottom: (cy + ch) as f32 })?;
                        v.vis.SetTransform2(&video_matrix(place))?;
                        v.place = Some(*place);
                        changed = true;
                    }
                    if !v.attached {
                        // at the bottom of the root's children: above the base (root content), under the layers
                        root.AddVisual(&v.clip, true, None::<&IDCompositionVisual>)?;
                        v.attached = true;
                        changed = true;
                    }
                    Ok(changed)
                }
            }
        }
    }

    /// The compositor's Gaussian blur on the video visual (frosted Settings over a playing video): every frame of the
    /// video is blurred as it is shown, no snapshots. True if it changed.
    unsafe fn apply_video_blur(&mut self) -> Result<bool> {
        unsafe {
            let want = self.w.video_blur;
            let Some(v) = self.w.video.as_ref() else { return Ok(false) };
            if (want - self.w.video_blur_set).abs() < 0.01 {
                return Ok(false);
            }
            // (a blur Windows can't do never fails the frame: the video then stays sharp under the dark layer)
            let r: Result<()> = if want > 0.0 {
                (|| {
                    let step = |s: &str, e: Error| { util::log(&format!("render: video blur step {s}: {e:?}")); e };
                    let d3: IDCompositionDevice3 = self.dcomp.cast().map_err(|e| step("device3", e))?;
                    let e = d3.CreateGaussianBlurEffect().map_err(|e| step("create", e))?;
                    e.SetStandardDeviation2(want * self.w.scale.max(0.5)).map_err(|e| step("deviation", e))?;
                    e.SetBorderMode(D2D1_BORDER_MODE_HARD).map_err(|e| step("border", e))?;
                    // (passed as is: it is an IDCompositionEffect by inheritance; asking for that interface fails)
                    v.vis.SetEffect(&e).map_err(|e| step("set", e))
                })()
            } else {
                v.vis.SetEffect(None::<&IDCompositionEffect>)
            };
            if let Err(e) = r {
                util::log(&format!("render: video blur not possible ({e:?})"));
            }
            self.w.video_blur_set = want;
            Ok(true)
        }
    }

    /// Updates, adds and removes layer visuals. Returns true if anything changed (needs a Commit).
    unsafe fn apply_layers(&mut self, msgs: &[LayerMsg]) -> Result<bool> {
        unsafe {
            let root = self.w.root.clone().unwrap();
            let mut changed = false;
            // remove layers that are gone
            let keep: Vec<u64> = msgs.iter().map(|m| m.id).collect();
            let before = self.w.layers.len();
            for l in self.w.layers.iter().filter(|l| !keep.contains(&l.id)) {
                root.RemoveVisual(&l.visual)?;
            }
            self.w.layers.retain(|l| keep.contains(&l.id));
            changed |= before != self.w.layers.len();
            let mut order_ok = true;
            for (i, m) in msgs.iter().enumerate() {
                if self.w.layers.get(i).map(|l| l.id) != Some(m.id) {
                    order_ok = false;
                }
            }
            if !order_ok {
                // new layers or a new order: rebuild the visual list (rare). AddVisual(v, FALSE, NULL) puts v on
                // top of its siblings (TRUE + NULL = at the bottom: that stacked every layer upside down until 1b,
                // so dialogs sat under their dim layer and the pane's drop-down menus under the pane).
                root.RemoveAllVisuals()?;
                if let Some(v) = self.w.video.as_ref().filter(|v| v.attached) {
                    root.AddVisual(&v.clip, false, None::<&IDCompositionVisual>)?;
                }
                if let Some(bh) = &self.w.base_hov {
                    root.AddVisual(bh, false, None::<&IDCompositionVisual>)?;
                }
                let mut old = std::mem::take(&mut self.w.layers);
                for m in msgs {
                    let l = match old.iter().position(|l| l.id == m.id) {
                        Some(p) => old.swap_remove(p),
                        None => {
                            let visual = self.dcomp.CreateVisual()?;
                            let v3: IDCompositionVisual3 = visual.cast()?;
                            let scale_tf = self.dcomp.CreateScaleTransform()?;
                            (*visual).SetTransform(&scale_tf)?;
                            let cv = self.dcomp.CreateVisual()?;
                            visual.AddVisual(&cv, false, None::<&IDCompositionVisual>)?;
                            LayerGpu { id: m.id, visual, cv, vglass: Vec::new(), v3, scale_tf, surface: None, size: (0, 0), alloc: (0, 0), pos: (i32::MIN, 0), gens: [u32::MAX; 4], origin: (f32::NAN, 0.0), started: false }
                        }
                    };
                    root.AddVisual(&l.visual, false, None::<&IDCompositionVisual>)?;
                    self.w.layers.push(l);
                }
                if let Some((v, _)) = &self.w.fade {
                    root.AddVisual(v, false, None::<&IDCompositionVisual>)?;
                }
                changed = true;
            }
            let s = self.w.scale;
            let rl = crate::util::flag("--render-log");
            let mut rlog = String::new();
            for (i, m) in msgs.iter().enumerate() {
                let tl0 = std::time::Instant::now();
                let (w, h) = (m.px.2.max(1), m.px.3.max(1));
                let mut fresh = false;
                let boxed = self.w.boxed;
                let al = self.w.layers[i].alloc;
                let reuse = boxed && self.w.layers[i].surface.is_some() && al.0 >= w && al.1 >= h;
                if reuse && self.w.layers[i].size != (w, h) {
                    // (the square window: the bigger surface stays; drawn whole, so nothing of before is left)
                    fresh = true;
                    self.w.layers[i].size = (w, h);
                    changed = true;
                } else if !reuse && (self.w.layers[i].size != (w, h) || al != (w, h) || self.w.layers[i].surface.is_none()) {
                    fresh = true;
                    let (aw, ah) = if boxed { (w.max(al.0), h.max(al.1)) } else { (w, h) };
                    self.w.layers[i].alloc = (aw, ah);
                    let surf = self.dcomp.CreateSurface(aw, ah, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_ALPHA_MODE_PREMULTIPLIED)?;
                    if rl {
                        rlog += &format!(" [layer {} new surface {w}x{h}]", m.id);
                    }
                    self.w.layers[i].cv.SetContent(&surf)?;
                    self.w.layers[i].surface = Some(surf);
                    self.w.layers[i].size = (w, h);
                    changed = true;
                }
                let parts = m.earlier.iter().map(|(u, c)| (*u, c)).chain(m.content.as_ref().map(|c| (m.update, c)));
                for (update, cmds) in parts {
                    let surf = self.w.layers[i].surface.clone().unwrap();
                    let mut off = POINT::default();
                    // a part only: DirectComposition keeps the rest of the surface as it was
                    let al = self.w.layers[i].alloc;
                    let (ux, uy, uw, uh) = match update {
                        Some(u) if !fresh => u,
                        _ => (m.px.0, m.px.1, al.0.max(w), al.1.max(h)),
                    };
                    let ur = RECT { left: ux - m.px.0, top: uy - m.px.1, right: ux - m.px.0 + uw as i32, bottom: uy - m.px.1 + uh as i32 };
                    let tb = std::time::Instant::now();
                    let dc: ID2D1DeviceContext = surf.BeginDraw(Some(&ur), &mut off)?;
                    self.stats.prof[0].fetch_add(tb.elapsed().as_micros() as u64, Ordering::Relaxed);
                    let tx = std::time::Instant::now();
                    dc.SetDpi(96.0 * s, 96.0 * s);
                    dc.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
                    let base = translate((off.x - ux) as f32 / s, (off.y - uy) as f32 / s);
                    dc.SetTransform(&base);
                    let area = Rect::new(ux as f32 / s, uy as f32 / s, uw as f32 / s, uh as f32 / s);
                    if update.is_some() && fresh {
                        util::log("render: partial update on a new surface (drawn as far as it goes)");
                    }
                    dc.PushAxisAlignedClip(&rf(&area), D2D1_ANTIALIAS_MODE_ALIASED);
                    dc.Clear(Some(&c(Color::grey(0.0, 0.0))));
                    self.exec(&dc, cmds, base);
                    dc.PopAxisAlignedClip();
                    self.stats.prof[1].fetch_add(tx.elapsed().as_micros() as u64, Ordering::Relaxed);
                    let te = std::time::Instant::now();
                    surf.EndDraw()?;
                    self.stats.prof[2].fetch_add(te.elapsed().as_micros() as u64, Ordering::Relaxed);
                    if self.w.mirrors.is_some() {
                        self.mirror_draw(m.id, m.px, (ux, uy, uw, uh), cmds)?;
                    }
                    self.stats.layer_draws.fetch_add(1, Ordering::Relaxed);
                    let tg = std::time::Instant::now();
                    if LIVE_GLASS.load(Ordering::Relaxed) {
                        let whole = update.is_none() || uw >= w && uh >= h;
                        self.note_vglass(i, if whole { None } else { Some((ux, uy, uw, uh)) }, cmds, s);
                    }
                    if rl {
                        rlog += &format!(" [layer {} {uw}x{uh}: begin {:.1} draw {:.1} end {:.1} glass {:.1}]", m.id, tx.duration_since(tb).as_secs_f64() * 1000.0, te.duration_since(tx).as_secs_f64() * 1000.0, tg.duration_since(te).as_secs_f64() * 1000.0, tg.elapsed().as_secs_f64() * 1000.0);
                    }
                    changed = true;
                    // only the first part goes onto the new surface as a whole: a later part of the same (merged)
                    // frame is a real partial update again. (Until phase 4a it was drawn as a full one: it cleared
                    // the surface and drew only its own part, so a page lost its header when its first frame and a
                    // partial one after it were merged on a busy PC: seen in Halo's Settings in the audit.)
                    fresh = false;
                }
                let l = &mut self.w.layers[i];
                let pos_changed = l.pos != (m.px.0, m.px.1);
                if pos_changed || l.gens[1] != m.dx.ver {
                    changed |= self.set_prop(i, 1, &m.dx, s, m.px.0 as f32)?;
                }
                let l = &mut self.w.layers[i];
                if pos_changed || l.gens[2] != m.dy.ver {
                    changed |= self.set_prop(i, 2, &m.dy, s, m.px.1 as f32)?;
                }
                self.w.layers[i].pos = (m.px.0, m.px.1);
                if self.w.layers[i].gens[0] != m.opacity.ver {
                    changed |= self.set_prop(i, 0, &m.opacity, 1.0, 0.0)?;
                }
                let l = &mut self.w.layers[i];
                if l.origin != m.origin {
                    l.scale_tf.SetCenterX2(m.origin.0)?;
                    l.scale_tf.SetCenterY2(m.origin.1)?;
                    l.origin = m.origin;
                    changed = true;
                }
                if self.w.layers[i].gens[3] != m.scale.ver {
                    changed |= self.set_prop(i, 3, &m.scale, 1.0, 0.0)?;
                }
                self.w.layers[i].started = true;
                if rl && tl0.elapsed().as_secs_f64() > 0.002 {
                    rlog += &format!(" (layer {} total {:.1} ms)", m.id, tl0.elapsed().as_secs_f64() * 1000.0);
                }
            }
            if rl && !rlog.is_empty() {
                RLOG.with(|r| *r.borrow_mut() = rlog);
            }
            Ok(changed)
        }
    }

    /// Test shots: the hover highlights of one layer at their resting opacity, in the current transform.
    unsafe fn shot_hovers(&self, dc: &ID2D1DeviceContext, f: &Frame, layer: u64, org: (i32, i32)) {
        unsafe {
            let s = self.w.scale;
            for h in f.hovers.iter().filter(|h| h.layer == layer) {
                let r = Rect::new((org.0 as f32 + h.x as f32 + h.dx.value) / s, (org.1 + h.y) as f32 / s, h.w as f32 / s, h.h as f32 / s);
                self.brush.SetColor(&c(h.color.alpha(h.opacity.value.clamp(0.0, 1.0))));
                if h.radius > 0.0 { dc.FillRoundedRectangle(&rr(&r, h.radius / s), &self.brush) } else { dc.FillRectangle(&rf(&r), &self.brush) }
                if let Some((ec, ew)) = h.edge {
                    self.brush.SetColor(&c(ec.alpha(h.opacity.value.clamp(0.0, 1.0))));
                    let r = r.inset(ew / s / 2.0);
                    dc.DrawRoundedRectangle(&rr(&r, (h.radius / s - ew / s / 2.0).max(0.0)), &self.brush, ew / s, None);
                }
            }
        }
    }

    /// Adds, moves, redraws and removes the compositor hover highlights. Returns true if anything changed.
    /// The window's rounded corners: a smooth rounded clip on the root visual (inside the window's rounded region).
    unsafe fn apply_round(&mut self, r: f32, origin: (i32, i32)) -> Result<bool> {
        unsafe {
            let want = (r, self.w.size, origin);
            if self.w.round_set == want {
                return Ok(false);
            }
            let Some(root) = self.w.outer.clone().or_else(|| self.w.root.clone()) else { return Ok(false) };
            if r > 0.0 {
                let clip = self.dcomp.CreateRectangleClip()?;
                // (on the outer visual: the box's place in the square window counts)
                let (w, h) = (self.w.size.0 as f32, self.w.size.1 as f32);
                let (ox, oy) = (origin.0 as f32, origin.1 as f32);
                clip.SetLeft2(ox)?;
                clip.SetTop2(oy)?;
                clip.SetRight2(ox + w)?;
                clip.SetBottom2(oy + h)?;
                for set in [IDCompositionRectangleClip::SetTopLeftRadiusX2, IDCompositionRectangleClip::SetTopLeftRadiusY2, IDCompositionRectangleClip::SetTopRightRadiusX2, IDCompositionRectangleClip::SetTopRightRadiusY2, IDCompositionRectangleClip::SetBottomLeftRadiusX2, IDCompositionRectangleClip::SetBottomLeftRadiusY2, IDCompositionRectangleClip::SetBottomRightRadiusX2, IDCompositionRectangleClip::SetBottomRightRadiusY2] {
                    set(&clip, r)?;
                }
                root.SetClip(&clip)?;
            } else {
                root.SetClip(None::<&IDCompositionClip>)?;
            }
            self.w.round_set = want;
            Ok(true)
        }
    }

    /// The live glass behind a see-through window (backdrop.rs): started when the window wants it, removed when not.
    unsafe fn sync_backdrop(&mut self) -> Result<bool> {
        unsafe {
            let want = crate::backdrop::wanted(self.w.hwnd);
            let Some(outer) = self.w.outer.clone() else { return Ok(false) };
            if want && self.w.backdrop.is_none() {
                match crate::backdrop::start(&self.d3d, &self.factory, self.w.hwnd) {
                    Ok(cap) => {
                        let vis = self.dcomp.CreateVisual()?;
                        vis.SetContent(&cap.swap)?;
                        vis.SetBitmapInterpolationMode(DCOMPOSITION_BITMAP_INTERPOLATION_MODE_LINEAR)?;
                        if let Ok(d3) = self.dcomp.cast::<IDCompositionDevice3>() {
                            let e = d3.CreateGaussianBlurEffect()?;
                            // about Windows' own blur behind a window
                            e.SetStandardDeviation2(BACKDROP_BLUR * self.w.scale.max(0.5))?;
                            e.SetBorderMode(D2D1_BORDER_MODE_HARD)?;
                            vis.SetEffect(&e)?;
                        }
                        outer.AddVisual(&vis, true, None::<&IDCompositionVisual>)?;
                        self.w.backdrop = Some((cap, vis));
                        return Ok(true);
                    }
                    Err(e) => {
                        util::log(&format!("backdrop: live glass not possible ({e:?})"));
                        crate::backdrop::set_wanted(self.w.hwnd, false);
                    }
                }
            } else if !want {
                if let Some((cap, vis)) = self.w.backdrop.take() {
                    outer.RemoveVisual(&vis)?;
                    drop(cap);
                    return Ok(true);
                }
            }
            Ok(false)
        }
    }

    /// After a layer part was drawn: the live glass shapes it holds now. A shape outside the redrawn area stays; one
    /// inside it is kept (with its visuals) only if the new drawing has it again.
    unsafe fn note_vglass(&mut self, i: usize, area: Option<(i32, i32, u32, u32)>, cmds: &[Cmd], s: f32) {
        unsafe {
            let l = &mut self.w.layers[i];
            let hits = |g: &VGlass| match area {
                None => true,
                Some((x, y, w, h)) => {
                    let (gx, gy, gw, gh, _) = g.r;
                    gx < (x + w as i32) as f32 && gx + gw > x as f32 && gy < (y + h as i32) as f32 && gy + gh > y as f32
                }
            };
            let (mut cand, kept): (Vec<VGlass>, Vec<VGlass>) = std::mem::take(&mut l.vglass).into_iter().partition(|g| hits(g));
            l.vglass = kept;
            let same = |a: &(f32, f32, f32, f32, f32), b: &(f32, f32, f32, f32, f32)| {
                (a.0 - b.0).abs() < 0.5 && (a.1 - b.1).abs() < 0.5 && (a.2 - b.2).abs() < 0.5 && (a.3 - b.3).abs() < 0.5 && (a.4 - b.4).abs() < 0.5
            };
            for cmd in cmds {
                if let Cmd::Glass { r, radius, image: VIDEO_GLASS, frost, .. } = cmd {
                    let px = (r.x * s, r.y * s, r.w * s, r.h * s, radius * s);
                    if px.2 < 1.0 || px.3 < 1.0 || l.vglass.iter().any(|g| same(&g.r, &px)) {
                        continue;
                    }
                    match cand.iter().position(|g| same(&g.r, &px)) {
                        Some(k) => {
                            let mut g = cand.swap_remove(k);
                            g.frost = *frost;
                            l.vglass.push(g);
                        }
                        None => l.vglass.push(VGlass { r: px, frost: *frost, vis: None, sig: None }),
                    }
                }
            }
            for g in cand {
                if let Some((cv, _, _)) = g.vis {
                    let _ = l.visual.RemoveVisual(&cv);
                }
            }
        }
    }

    /// Puts every live glass shape's visuals in step with the video (its swap chain, place) and its layer's place.
    /// Touches nothing that is already right. True if anything changed.
    unsafe fn sync_vglass(&mut self) -> Result<bool> {
        unsafe {
            let mut changed = false;
            let video = self.w.video.as_ref().filter(|v| v.attached).and_then(|v| Some((v.id, v.place?, v.swap.clone()?)));
            let s = self.w.scale;
            for l in self.w.layers.iter_mut() {
                for g in l.vglass.iter_mut() {
                    let Some((id, place, swap)) = video.as_ref() else {
                        if let Some((cv, _, _)) = g.vis.take() {
                            l.visual.RemoveVisual(&cv)?;
                            changed = true;
                        }
                        g.sig = None;
                        continue;
                    };
                    let sig = (*id, *place, l.pos, g.frost.to_bits());
                    if g.sig == Some(sig) {
                        continue;
                    }
                    if g.vis.is_none() {
                        let cv = self.dcomp.CreateVisual()?;
                        let vis = self.dcomp.CreateVisual()?;
                        let clip = self.dcomp.CreateRectangleClip()?;
                        cv.SetClip(&clip)?;
                        cv.AddVisual(&vis, false, None::<&IDCompositionVisual>)?;
                        vis.SetBitmapInterpolationMode(DCOMPOSITION_BITMAP_INTERPOLATION_MODE_LINEAR)?;
                        let d3: IDCompositionDevice3 = self.dcomp.cast()?;
                        let e = d3.CreateGaussianBlurEffect()?;
                        // the photos' glass: a quarter-size copy blurred by 6 = about 24 screen pixels
                        e.SetStandardDeviation2(24.0)?;
                        e.SetBorderMode(D2D1_BORDER_MODE_HARD)?;
                        vis.SetEffect(&e)?;
                        // at the bottom of the layer's children: under its drawn surface (the tint, the icons)
                        l.visual.AddVisual(&cv, true, None::<&IDCompositionVisual>)?;
                        g.vis = Some((cv, vis, clip));
                    }
                    let (cv, vis, clip) = g.vis.as_ref().unwrap();
                    if g.sig.map(|o| o.0 != *id).unwrap_or(true) {
                        vis.SetContent(swap)?;
                    }
                    let (x, y, w, h, rad) = g.r;
                    let (lx, ly) = (x - l.pos.0 as f32, y - l.pos.1 as f32);
                    clip.SetLeft2(lx)?;
                    clip.SetTop2(ly)?;
                    clip.SetRight2(lx + w)?;
                    clip.SetBottom2(ly + h)?;
                    for set in [IDCompositionRectangleClip::SetTopLeftRadiusX2, IDCompositionRectangleClip::SetTopLeftRadiusY2, IDCompositionRectangleClip::SetTopRightRadiusX2, IDCompositionRectangleClip::SetTopRightRadiusY2, IDCompositionRectangleClip::SetBottomLeftRadiusX2, IDCompositionRectangleClip::SetBottomLeftRadiusY2, IDCompositionRectangleClip::SetBottomRightRadiusX2, IDCompositionRectangleClip::SetBottomRightRadiusY2] {
                        set(clip, rad)?;
                    }
                    vis.SetTransform2(&mul(&video_matrix(place), &translate(-(l.pos.0 as f32), -(l.pos.1 as f32))))?;
                    let c3: IDCompositionVisual3 = cv.cast()?;
                    c3.SetOpacity2(g.frost.clamp(0.0, 1.0))?;
                    g.sig = Some(sig);
                    changed = true;
                }
            }
            Ok(changed)
        }
    }

    unsafe fn apply_hovers(&mut self, msgs: &[HoverMsg]) -> Result<bool> {
        unsafe {
            let mut changed = false;
            let parent = |s: &Self, layer: u64| -> Option<IDCompositionVisual2> {
                if layer == 0 { s.w.base_hov.clone() } else { s.w.layers.iter().find(|l| l.id == layer).map(|l| l.visual.clone()) }
            };
            // gone (or moved to another layer): remove; a removed layer took its children with it
            let old = std::mem::take(&mut self.w.hovers);
            for h in old {
                if msgs.iter().any(|m| m.slot == h.slot && m.layer == h.layer) {
                    self.w.hovers.push(h);
                } else {
                    if let Some(p) = parent(self, h.layer) {
                        let _ = p.RemoveVisual(&h.visual);
                    }
                    changed = true;
                }
            }
            for m in msgs {
                let Some(p) = parent(self, m.layer) else { continue };
                let i = match self.w.hovers.iter().position(|h| h.slot == m.slot) {
                    Some(i) => i,
                    None => {
                        let visual = self.dcomp.CreateVisual()?;
                        let v3: IDCompositionVisual3 = visual.cast()?;
                        p.AddVisual(&visual, false, None::<&IDCompositionVisual>)?; // on top of its siblings (FALSE + NULL): a switch's knob over its track
                        self.w.hovers.push(HoverGpu { slot: m.slot, layer: m.layer, visual, v3, surface: None, look: (0, 0, 0, [0; 4], [0; 5]), pos: (i32::MIN, 0), ver: u32::MAX, dxver: u32::MAX });
                        changed = true;
                        self.w.hovers.len() - 1
                    }
                };
                let (w, h) = (m.w.max(1), m.h.max(1));
                let cb = [m.color.r.to_bits(), m.color.g.to_bits(), m.color.b.to_bits(), m.color.a.to_bits()];
                let eb = m.edge.map(|(e, w)| [e.r.to_bits(), e.g.to_bits(), e.b.to_bits(), e.a.to_bits(), w.to_bits()]).unwrap_or([0; 5]);
                let look = (w, h, m.radius.to_bits(), cb, eb);
                let hv = &mut self.w.hovers[i];
                if hv.look != look {
                    if hv.surface.is_none() || (hv.look.0, hv.look.1) != (w, h) {
                        let surf = self.dcomp.CreateSurface(w, h, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_ALPHA_MODE_PREMULTIPLIED)?;
                        hv.visual.SetContent(&surf)?;
                        hv.surface = Some(surf);
                    }
                    hv.look = look;
                    let surf = hv.surface.clone().unwrap();
                    let mut off = POINT::default();
                    let dc: ID2D1DeviceContext = surf.BeginDraw(None, &mut off)?;
                    dc.SetDpi(96.0, 96.0);
                    dc.SetTransform(&translate(off.x as f32, off.y as f32));
                    dc.Clear(Some(&c(Color::grey(0.0, 0.0))));
                    self.brush.SetColor(&c(m.color));
                    let r = Rect::new(0.0, 0.0, w as f32, h as f32);
                    if m.radius > 0.0 {
                        dc.FillRoundedRectangle(&rr(&r, m.radius), &self.brush);
                    } else {
                        dc.FillRectangle(&rf(&r), &self.brush);
                    }
                    if let Some((ec, ew)) = m.edge {
                        self.brush.SetColor(&c(ec));
                        let r = r.inset(ew / 2.0);
                        dc.DrawRoundedRectangle(&rr(&r, (m.radius - ew / 2.0).max(0.0)), &self.brush, ew, None);
                    }
                    surf.EndDraw()?;
                    changed = true;
                }
                let hv = &mut self.w.hovers[i];
                if hv.pos != (m.x, m.y) || hv.dxver != m.dx.ver {
                    match &m.dx.anim {
                        Some((segs, dur, end)) => {
                            let a = self.dcomp.CreateAnimation()?;
                            for (begin, cs) in segs {
                                a.AddCubic(*begin, cs[0] + m.x as f32, cs[1], cs[2], cs[3])?;
                            }
                            a.End(*dur, end + m.x as f32)?;
                            hv.visual.SetOffsetX(&a)?;
                        }
                        None => hv.visual.SetOffsetX2(m.x as f32 + m.dx.value.round())?,
                    }
                    hv.visual.SetOffsetY2(m.y as f32)?;
                    hv.pos = (m.x, m.y);
                    hv.dxver = m.dx.ver;
                    changed = true;
                }
                if hv.ver != m.opacity.ver {
                    hv.ver = m.opacity.ver;
                    match &m.opacity.anim {
                        Some((segs, dur, end)) => {
                            let a = self.dcomp.CreateAnimation()?;
                            for (begin, cs) in segs {
                                a.AddCubic(*begin, cs[0], cs[1], cs[2], cs[3])?;
                            }
                            a.End(*dur, *end)?;
                            self.w.hovers[i].v3.SetOpacity(&a)?;
                        }
                        None => self.w.hovers[i].v3.SetOpacity2(m.opacity.value)?,
                    }
                    changed = true;
                }
            }
            Ok(changed)
        }
    }

    /// Applies one layer property (0 opacity, 1 x, 2 y, 3 scale) as value * k + add, or as a compositor animation.
    unsafe fn set_prop(&mut self, i: usize, which: usize, p: &Prop, k: f32, add: f32) -> Result<bool> {
        unsafe {
            let l = &mut self.w.layers[i];
            l.gens[which] = p.ver;
            let anim = match &p.anim {
                Some((segs, dur, end)) => {
                    let a = self.dcomp.CreateAnimation()?;
                    for (begin, cs) in segs {
                        a.AddCubic(*begin, cs[0] * k + add, cs[1] * k, cs[2] * k, cs[3] * k)?;
                    }
                    a.End(*dur, end * k + add)?;
                    Some(a)
                }
                None => None,
            };
            let v = p.value * k + add;
            match (which, anim) {
                (0, Some(a)) => l.v3.SetOpacity(&a)?,
                (0, None) => l.v3.SetOpacity2(v)?,
                (1, Some(a)) => l.visual.SetOffsetX(&a)?,
                (1, None) => l.visual.SetOffsetX2(v.round())?,
                (2, Some(a)) => l.visual.SetOffsetY(&a)?,
                (2, None) => l.visual.SetOffsetY2(v.round())?,
                (_, Some(a)) => {
                    l.scale_tf.SetScaleX(&a)?;
                    l.scale_tf.SetScaleY(&a)?;
                }
                (_, None) => {
                    l.scale_tf.SetScaleX2(v)?;
                    l.scale_tf.SetScaleY2(v)?;
                }
            }
            Ok(true)
        }
    }

    unsafe fn exec(&self, dc: &ID2D1DeviceContext, cmds: &[Cmd], base: Matrix3x2) {
        unsafe {
            let b = &self.brush;
            let mut tstack: Vec<Matrix3x2> = vec![base];
            for cmd in cmds {
                match cmd {
                    Cmd::Rect { r, radius, fill } => {
                        b.SetColor(&c(*fill));
                        if *radius > 0.0 {
                            dc.FillRoundedRectangle(&rr(r, *radius), b);
                        } else {
                            dc.FillRectangle(&rf(r), b);
                        }
                    }
                    Cmd::Stroke { r, radius, color, width } => {
                        b.SetColor(&c(*color));
                        let r = r.inset(width / 2.0);
                        dc.DrawRoundedRectangle(&rr(&r, (*radius - width / 2.0).max(0.0)), b, *width, None);
                    }
                    Cmd::Ellipse { cx, cy, rx, ry, fill } => {
                        b.SetColor(&c(*fill));
                        dc.FillEllipse(&D2D1_ELLIPSE { point: Vector2 { X: *cx, Y: *cy }, radiusX: *rx, radiusY: *ry }, b);
                    }
                    Cmd::Line { x0, y0, x1, y1, color, width } => {
                        b.SetColor(&c(*color));
                        dc.DrawLine(Vector2 { X: *x0, Y: *y0 }, Vector2 { X: *x1, Y: *y1 }, b, *width, None);
                    }
                    Cmd::Tri { a, b: pb, c: pc, color } => {
                        if let Ok(f) = dc.GetFactory() {
                            if let Ok(geo) = f.CreatePathGeometry() {
                                if let Ok(sink) = geo.Open() {
                                    sink.BeginFigure(Vector2 { X: a.0, Y: a.1 }, D2D1_FIGURE_BEGIN_FILLED);
                                    sink.AddLine(Vector2 { X: pb.0, Y: pb.1 });
                                    sink.AddLine(Vector2 { X: pc.0, Y: pc.1 });
                                    sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                                    let _ = sink.Close();
                                    b.SetColor(&c(*color));
                                    dc.FillGeometry(&geo, b, None);
                                }
                            }
                        }
                    }
                    Cmd::Text { layout, x, y, color } => {
                        b.SetColor(&c(*color));
                        dc.DrawTextLayout(Vector2 { X: *x, Y: *y }, &layout.0, b, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT);
                    }
                    Cmd::Image { id, dst, opacity, sharp } => {
                        if let Some(img) = self.images.get(id) {
                            let mode = if *sharp { D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR } else { D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC };
                            dc.DrawBitmap(&img.bmp, Some(&rf(dst)), *opacity, mode, None, None);
                        }
                    }
                    Cmd::Thumb { id, dst, radius, cover, opacity } => {
                        if let Some(img) = self.images.get(id) {
                            let ps = img.bmp.GetPixelSize();
                            let (bw, bh) = (ps.width.max(1) as f32, ps.height.max(1) as f32);
                            // the part of the bitmap that is shown (pixels): all of it, or the middle that fills dst
                            let (sx, sy, sw, sh) = if *cover {
                                let s = (dst.w / bw).max(dst.h / bh).max(0.0001);
                                let (vw, vh) = (dst.w / s, dst.h / s);
                                ((bw - vw) / 2.0, (bh - vh) / 2.0, vw, vh)
                            } else {
                                (0.0, 0.0, bw, bh)
                            };
                            let props = D2D1_BITMAP_BRUSH_PROPERTIES1 { extendModeX: D2D1_EXTEND_MODE_CLAMP, extendModeY: D2D1_EXTEND_MODE_CLAMP, interpolationMode: D2D1_INTERPOLATION_MODE_LINEAR };
                            if let Ok(tb) = dc.CreateBitmapBrush(&img.bmp, Some(&props), None) {
                                let (kx, ky) = (dst.w / sw.max(0.0001), dst.h / sh.max(0.0001));
                                tb.SetTransform(&Matrix3x2 { M11: kx, M12: 0.0, M21: 0.0, M22: ky, M31: dst.x - sx * kx, M32: dst.y - sy * ky });
                                tb.SetOpacity(*opacity);
                                dc.FillRoundedRectangle(&rr(dst, *radius), &tb);
                            }
                        }
                    }
                    Cmd::Glass { r, radius, image, image_dst, tint, frost } => {
                        if let Some(Img { blurred: Some(bl), w, h, .. }) = self.images.get(image).filter(|_| *frost > 0.002) {
                            let bs = bl.GetPixelSize();
                            let _ = (w, h);
                            let props = D2D1_BITMAP_BRUSH_PROPERTIES1 {
                                extendModeX: D2D1_EXTEND_MODE_CLAMP,
                                extendModeY: D2D1_EXTEND_MODE_CLAMP,
                                interpolationMode: D2D1_INTERPOLATION_MODE_LINEAR,
                            };
                            if let Ok(gb) = dc.CreateBitmapBrush(bl, Some(&props), None) {
                                // the bitmap has 96 dpi: 1 pixel = 1 DIP before this transform; its picture part (inside
                                // the see-through margin) lies on the picture's place
                                let (pw, ph) = ((bs.width - 2 * BLUR_PAD).max(1) as f32, (bs.height - 2 * BLUR_PAD).max(1) as f32);
                                let (sx, sy) = (image_dst.w / pw, image_dst.h / ph);
                                gb.SetTransform(&Matrix3x2 { M11: sx, M12: 0.0, M21: 0.0, M22: sy, M31: image_dst.x - BLUR_PAD as f32 * sx, M32: image_dst.y - BLUR_PAD as f32 * sy });
                                gb.SetOpacity(frost.min(1.0));
                                dc.FillRoundedRectangle(&rr(r, *radius), &gb);
                            }
                        }
                        b.SetColor(&c(*tint));
                        dc.FillRoundedRectangle(&rr(r, *radius), b);
                    }
                    Cmd::Shadow { r, radius, size, color } => {
                        let n = 8;
                        for i in 0..n {
                            let t = (i as f32 + 0.5) / n as f32;
                            let grow = size * (1.0 - t);
                            let a = color.a * 2.2 / n as f32 * t * t;
                            b.SetColor(&c(color.alpha(a / color.a.max(0.001))));
                            let rr2 = Rect::new(r.x - grow, r.y - grow + size * 0.35, r.w + 2.0 * grow, r.h + 2.0 * grow);
                            dc.FillRoundedRectangle(&rr(&rr2, radius + grow), b);
                        }
                    }
                    Cmd::Icon { idx, cx, cy, size, color } => {
                        let f = dc.GetFactory().ok();
                        if let Some(f) = f {
                            let mut geo = self.icon_geo.borrow_mut();
                            let shapes = geo.entry(*idx).or_insert_with(|| crate::icons::build(&f, *idx));
                            let mut st = self.icon_stroke.borrow_mut();
                            if st.is_none() {
                                let p = D2D1_STROKE_STYLE_PROPERTIES {
                                    startCap: D2D1_CAP_STYLE_ROUND,
                                    endCap: D2D1_CAP_STYLE_ROUND,
                                    dashCap: D2D1_CAP_STYLE_ROUND,
                                    lineJoin: D2D1_LINE_JOIN_ROUND,
                                    miterLimit: 4.0,
                                    dashStyle: D2D1_DASH_STYLE_SOLID,
                                    dashOffset: 0.0,
                                };
                                *st = f.CreateStrokeStyle(&p, None).ok();
                            }
                            let k = size / 24.0;
                            let top = *tstack.last().unwrap();
                            b.SetColor(&c(*color));
                            // Icons sit on whole screen pixels (30 Nov 2026, from the real screen: the pause sign's
                            // right bar was thinner than its left one, with a grey edge: the icon's middle fell on a
                            // part of a pixel, so one bar's edges were sharp and the other's were not).
                            // S = screen pixels per unit of this drawing, with every scaling on the way in it (the
                            // window's scale, a pressed button's squish).
                            let s = self.w.scale;
                            // (`--icon-unsnapped`: as it was, to show that `--test iconpx` sees the difference)
                            let straight = top.M12 == 0.0 && top.M21 == 0.0 && top.M11 > 0.0 && top.M22 > 0.0 && !ICON_UNSNAPPED.with(|f| *f);
                            let (sx, sy) = (top.M11 * s, top.M22 * s);
                            let (pcx, pcy) = ((cx * top.M11 + top.M31) * s, (cy * top.M22 + top.M32) * s);
                            let px = Matrix3x2 { M11: 1.0 / s, M12: 0.0, M21: 0.0, M22: 1.0 / s, M31: 0.0, M32: 0.0 };
                            if straight && crate::icons::is_pause(*idx) {
                                // the pause sign: two bars made of whole pixels, the same width, the same gap on
                                // both sides of the middle (24-grid: bars 4 wide and 14 high, 3 apart)
                                let w = (4.0 * k * sx).round().max(2.0);
                                let gap = (3.0 * k * sx).round().max(1.0);
                                let h = (14.0 * k * sy).round().max(4.0);
                                let x0 = (pcx - (2.0 * w + gap) / 2.0).round();
                                let y0 = (pcy - h / 2.0).round();
                                let rad = (1.3 * k * sx).min(w * 0.34);
                                dc.SetTransform(&px);
                                for x in [x0, x0 + w + gap] {
                                    dc.FillRoundedRectangle(&rr(&Rect::new(x, y0, w, h), rad), b);
                                }
                                dc.SetTransform(&top);
                                continue;
                            }
                            // every other icon: its 24-unit box starts on a whole pixel (the play sign: its upright
                            // left edge, 8 units in, is the line that lands on one)
                            let edge = if crate::icons::is_play(*idx) { 8.0 } else { 0.0 };
                            let (mut ox, mut oy) = (cx - 12.0 * k, cy - 12.0 * k);
                            if straight {
                                let ex = (ox + edge * k) * top.M11 + top.M31;
                                ox += ((ex * s).round() / s - ex) / top.M11;
                                // (up and down: the middle of the box on a whole pixel or between two, whichever
                                // is nearer, so signs that mirror top to bottom stay even)
                                let ey = cy * top.M22 + top.M32;
                                oy += ((ey * s * 2.0).round() / (2.0 * s) - ey) / top.M22;
                            }
                            let _ = (pcx, pcy, sy);
                            let m = Matrix3x2 { M11: k, M12: 0.0, M21: 0.0, M22: k, M31: ox, M32: oy };
                            dc.SetTransform(&mul(&m, &top));
                            for (g, filled) in shapes.iter() {
                                if *filled {
                                    dc.FillGeometry(g, b, None);
                                } else {
                                    dc.DrawGeometry(g, b, 1.6, st.as_ref());
                                }
                            }
                            dc.SetTransform(tstack.last().unwrap());
                        }
                    }
                    Cmd::Glow { r, radius, size, color } => {
                        let n = 10;
                        for i in 0..n {
                            let t = (i as f32 + 0.5) / n as f32;
                            let grow = size * (1.0 - t);
                            b.SetColor(&c(color.alpha(1.6 / n as f32 * t * t)));
                            let g = r.inset(-grow);
                            dc.FillRoundedRectangle(&rr(&g, radius + grow), b);
                        }
                    }
                    Cmd::Radial { cx, cy, r, oy, stops } => {
                        let st: Vec<D2D1_GRADIENT_STOP> = stops.iter().map(|(p, col)| D2D1_GRADIENT_STOP { position: *p, color: c(*col) }).collect();
                        if let Ok(coll) = { let rt: &ID2D1RenderTarget = dc; rt.CreateGradientStopCollection(&st, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) } {
                            let props = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                                center: Vector2 { X: *cx, Y: *cy },
                                gradientOriginOffset: Vector2 { X: 0.0, Y: -oy * r },
                                radiusX: *r,
                                radiusY: *r,
                            };
                            if let Ok(rb) = dc.CreateRadialGradientBrush(&props, None, &coll) {
                                dc.FillEllipse(&D2D1_ELLIPSE { point: Vector2 { X: *cx, Y: *cy }, radiusX: *r, radiusY: *r }, &rb);
                            }
                        }
                    }
                    Cmd::VGradient { r, stops } => {
                        let st: Vec<D2D1_GRADIENT_STOP> = stops.iter().map(|(p, col)| D2D1_GRADIENT_STOP { position: *p, color: c(*col) }).collect();
                        if let Ok(coll) = { let rt: &ID2D1RenderTarget = dc; rt.CreateGradientStopCollection(&st, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) } {
                            let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: Vector2 { X: r.x, Y: r.y }, endPoint: Vector2 { X: r.x, Y: r.b() } };
                            if let Ok(lb) = dc.CreateLinearGradientBrush(&props, None, &coll) {
                                dc.FillRectangle(&rf(r), &lb);
                            }
                        }
                    }
                    Cmd::TopLight { r, radius, color, fade } => {
                        let st = [D2D1_GRADIENT_STOP { position: 0.0, color: c(*color) }, D2D1_GRADIENT_STOP { position: 1.0, color: c(color.alpha(0.0)) }];
                        if let Ok(coll) = { let rt: &ID2D1RenderTarget = dc; rt.CreateGradientStopCollection(&st, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) } {
                            let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: Vector2 { X: r.x, Y: r.y }, endPoint: Vector2 { X: r.x, Y: r.y + fade.max(1.0) } };
                            if let Ok(lb) = dc.CreateLinearGradientBrush(&props, None, &coll) {
                                let q = r.inset(0.5);
                                dc.DrawRoundedRectangle(&rr(&q, (radius - 0.5).max(0.0)), &lb, 1.0, None);
                            }
                        }
                    }
                    Cmd::Clip(r) => dc.PushAxisAlignedClip(&rf(r), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE),
                    Cmd::Unclip => dc.PopAxisAlignedClip(),
                    Cmd::Transform(m) => {
                        let mm = Matrix3x2 { M11: m[0], M12: m[1], M21: m[2], M22: m[3], M31: m[4], M32: m[5] };
                        let t = mul(&mm, tstack.last().unwrap());
                        dc.SetTransform(&t);
                        tstack.push(t);
                    }
                    Cmd::Untransform => {
                        if tstack.len() > 1 {
                            tstack.pop();
                        }
                        dc.SetTransform(tstack.last().unwrap());
                    }
                    Cmd::Opacity(o) => {
                        let p = D2D1_LAYER_PARAMETERS1 {
                            contentBounds: D2D_RECT_F { left: -1e7, top: -1e7, right: 1e7, bottom: 1e7 },
                            geometricMask: std::mem::ManuallyDrop::new(None),
                            maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                            maskTransform: translate(0.0, 0.0),
                            opacity: *o,
                            opacityBrush: std::mem::ManuallyDrop::new(None),
                            layerOptions: D2D1_LAYER_OPTIONS1_NONE,
                        };
                        dc.PushLayer(&p, None::<&ID2D1Layer>);
                    }
                    Cmd::Unopacity => dc.PopLayer(),
                    Cmd::ClipRound { r, radius } => {
                        let mask: Option<ID2D1Geometry> = dc.GetFactory().ok().and_then(|f: ID2D1Factory| f.CreateRoundedRectangleGeometry(&rr(r, *radius)).ok()).and_then(|g| g.cast().ok());
                        let p = D2D1_LAYER_PARAMETERS1 {
                            contentBounds: rf(r),
                            geometricMask: std::mem::ManuallyDrop::new(mask),
                            maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                            maskTransform: translate(0.0, 0.0),
                            opacity: 1.0,
                            opacityBrush: std::mem::ManuallyDrop::new(None),
                            layerOptions: D2D1_LAYER_OPTIONS1_NONE,
                        };
                        dc.PushLayer(&p, None::<&ID2D1Layer>);
                        // the layer holds its own reference: ours goes (ManuallyDrop never releases by itself;
                        // this leaked a geometry per look card per frame until phase 4a)
                        drop(std::mem::ManuallyDrop::into_inner(p.geometricMask));
                    }
                    Cmd::Holes { bounds, holes } => {
                        let mask: Option<ID2D1Geometry> = (|| -> Option<ID2D1Geometry> {
                            let f: ID2D1Factory = dc.GetFactory().ok()?;
                            let mut parts: Vec<Option<ID2D1Geometry>> = vec![Some(f.CreateRectangleGeometry(&rf(bounds)).ok()?.cast().ok()?)];
                            for (h, rad) in holes {
                                parts.push(Some(f.CreateRoundedRectangleGeometry(&rr(h, *rad)).ok()?.cast().ok()?));
                            }
                            // alternate fill: the bounds minus each hole
                            f.CreateGeometryGroup(D2D1_FILL_MODE_ALTERNATE, &parts).ok()?.cast().ok()
                        })();
                        let p = D2D1_LAYER_PARAMETERS1 {
                            contentBounds: D2D_RECT_F { left: -1e7, top: -1e7, right: 1e7, bottom: 1e7 },
                            geometricMask: std::mem::ManuallyDrop::new(mask),
                            maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                            maskTransform: translate(0.0, 0.0),
                            opacity: 1.0,
                            opacityBrush: std::mem::ManuallyDrop::new(None),
                            layerOptions: D2D1_LAYER_OPTIONS1_NONE,
                        };
                        dc.PushLayer(&p, None::<&ID2D1Layer>);
                        drop(std::mem::ManuallyDrop::into_inner(p.geometricMask));
                    }
                    Cmd::FadeClip { r, top, bottom } => {
                        let h = r.h.max(1.0);
                        let (a, b) = ((top / h).clamp(0.0, 0.5), (1.0 - bottom / h).clamp(0.5, 1.0));
                        let on = c(Color::grey(0.0, 1.0));
                        let off = c(Color::grey(0.0, 0.0));
                        let st = [
                            D2D1_GRADIENT_STOP { position: 0.0, color: if *top > 0.0 { off } else { on } },
                            D2D1_GRADIENT_STOP { position: a, color: on },
                            D2D1_GRADIENT_STOP { position: b, color: on },
                            D2D1_GRADIENT_STOP { position: 1.0, color: if *bottom > 0.0 { off } else { on } },
                        ];
                        let brush = { let rt: &ID2D1RenderTarget = dc; rt.CreateGradientStopCollection(&st, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) }.ok().and_then(|coll| {
                            let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: Vector2 { X: r.x, Y: r.y }, endPoint: Vector2 { X: r.x, Y: r.b() } };
                            dc.CreateLinearGradientBrush(&props, None, &coll).ok()
                        });
                        let p = D2D1_LAYER_PARAMETERS1 {
                            contentBounds: rf(r),
                            geometricMask: std::mem::ManuallyDrop::new(None),
                            maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                            maskTransform: translate(0.0, 0.0),
                            opacity: 1.0,
                            opacityBrush: std::mem::ManuallyDrop::new(brush.map(|b| b.cast::<ID2D1Brush>().unwrap())),
                            layerOptions: D2D1_LAYER_OPTIONS1_NONE,
                        };
                        dc.PushLayer(&p, None::<&ID2D1Layer>);
                        // ours goes (found in phase 4a: a gradient brush and its stops leaked on every frame of
                        // every scrolling list, ~37 KB a frame; the grid's scrolling made it show)
                        drop(std::mem::ManuallyDrop::into_inner(p.opacityBrush));
                    }
                    Cmd::FadeClipX { r, left, right } => {
                        let h = r.w.max(1.0);
                        let (a, b) = ((left / h).clamp(0.0, 0.5), (1.0 - right / h).clamp(0.5, 1.0));
                        let on = c(Color::grey(0.0, 1.0));
                        let off = c(Color::grey(0.0, 0.0));
                        let st = [
                            D2D1_GRADIENT_STOP { position: 0.0, color: if *left > 0.0 { off } else { on } },
                            D2D1_GRADIENT_STOP { position: a, color: on },
                            D2D1_GRADIENT_STOP { position: b, color: on },
                            D2D1_GRADIENT_STOP { position: 1.0, color: if *right > 0.0 { off } else { on } },
                        ];
                        let brush = { let rt: &ID2D1RenderTarget = dc; rt.CreateGradientStopCollection(&st, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) }.ok().and_then(|coll| {
                            let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: Vector2 { X: r.x, Y: r.y }, endPoint: Vector2 { X: r.r(), Y: r.y } };
                            dc.CreateLinearGradientBrush(&props, None, &coll).ok()
                        });
                        let p = D2D1_LAYER_PARAMETERS1 {
                            contentBounds: rf(r),
                            geometricMask: std::mem::ManuallyDrop::new(None),
                            maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                            maskTransform: translate(0.0, 0.0),
                            opacity: 1.0,
                            opacityBrush: std::mem::ManuallyDrop::new(brush.map(|b| b.cast::<ID2D1Brush>().unwrap())),
                            layerOptions: D2D1_LAYER_OPTIONS1_NONE,
                        };
                        dc.PushLayer(&p, None::<&ID2D1Layer>);
                        // ours goes (found in phase 4a: a gradient brush and its stops leaked on every frame of
                        // every scrolling list, ~37 KB a frame; the grid's scrolling made it show)
                        drop(std::mem::ManuallyDrop::into_inner(p.opacityBrush));
                    }
                }
            }
            dc.SetTransform(&base);
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Screen pacing. The user's driver ignores vsync for DirectX, so FastViewer paces itself: a small thread waits for
// the screen's vertical blank (on the monitor the window is on) and signals an event. It runs only while something
// is animating; otherwise it sleeps and costs nothing.

pub struct Pacer {
    inner: Arc<PacerInner>,
    pub event: HANDLE,
}

struct PacerInner {
    want: Mutex<bool>,
    cv: Condvar,
    event: AtomicIsize,
    monitor: AtomicIsize,
    /// Last vertical blank, on the anim clock, as f64 bits.
    last: AtomicU64,
    /// Measured refresh interval in microseconds.
    period_us: AtomicU32,
    /// The window closed: the thread ends.
    stop: std::sync::atomic::AtomicBool,
}

impl Drop for Pacer {
    fn drop(&mut self) {
        self.inner.stop.store(true, Ordering::Relaxed);
        let _g = self.inner.want.lock().unwrap();
        self.inner.cv.notify_all();
    }
}

impl Pacer {
    pub fn start() -> Pacer {
        let ev = unsafe { CreateEventW(None, false, false, None).unwrap() };
        let inner = Arc::new(PacerInner {
            want: Mutex::new(false),
            cv: Condvar::new(),
            event: AtomicIsize::new(ev.0 as isize),
            monitor: AtomicIsize::new(0),
            last: AtomicU64::new(0),
            period_us: AtomicU32::new(16_667),
            stop: std::sync::atomic::AtomicBool::new(false),
        });
        let i2 = inner.clone();
        std::thread::Builder::new().name("pacer".into()).spawn(move || pacer_thread(i2)).unwrap();
        Pacer { inner, event: ev }
    }
    pub fn want(&self, on: bool) {
        let mut w = self.inner.want.lock().unwrap();
        if *w != on {
            *w = on;
            self.inner.cv.notify_all();
        }
    }
    pub fn set_window(&self, hwnd: HWND) {
        let m = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
        self.inner.monitor.store(m.0 as isize, Ordering::Relaxed);
    }
    pub fn last_vblank(&self) -> f64 {
        f64::from_bits(self.inner.last.load(Ordering::Relaxed))
    }
    pub fn period(&self) -> f64 {
        self.inner.period_us.load(Ordering::Relaxed) as f64 / 1e6
    }
}

pub static PACER_CYCLES: AtomicU64 = AtomicU64::new(0);

fn pacer_thread(p: Arc<PacerInner>) {
    let mut blank = Blank::new();
    let mut prev = 0.0f64;
    let mut iv: Vec<f64> = Vec::new();
    loop {
        {
            let mut w = p.want.lock().unwrap();
            while !*w {
                if p.stop.load(Ordering::Relaxed) {
                    return;
                }
                w = p.cv.wait(w).unwrap();
                prev = 0.0;
            }
            if p.stop.load(Ordering::Relaxed) {
                return;
            }
        }
        let mon = p.monitor.load(Ordering::Relaxed);
        let (ok, new) = blank.wait(mon);
        if new {
            // (another screen: the time between its refreshes is measured anew)
            prev = 0.0;
            iv.clear();
        }
        if !ok {
            unsafe {
                if DwmFlush().is_err() {
                    std::thread::sleep(std::time::Duration::from_millis(7));
                }
            }
        }
        PACER_CYCLES.store(util::thread_cycles(), Ordering::Relaxed);
        let t = crate::anim::clock();
        if prev > 0.0 {
            iv.push(t - prev);
            if iv.len() >= 30 {
                iv.sort_by(|a, b| a.partial_cmp(b).unwrap());
                p.period_us.store((iv[iv.len() / 2] * 1e6) as u32, Ordering::Relaxed);
                iv.clear();
            }
        }
        prev = t;
        p.last.store(t.to_bits(), Ordering::Relaxed);
        unsafe {
            let _ = SetEvent(HANDLE(p.event.load(Ordering::Relaxed) as _));
        }
    }
}

/// Waits for a screen's vertical blank. It keeps up with screens that come, go or change (an old DXGI factory doesn't
/// know the new ones), and a screen that is off, whose wait comes back at once, never makes a loop run wild.
pub struct Blank {
    factory: Option<IDXGIFactory1>,
    out: Option<(isize, IDXGIOutput)>,
    retry: f64,
}
impl Blank {
    pub fn new() -> Blank {
        Blank { factory: unsafe { CreateDXGIFactory1().ok() }, out: None, retry: 0.0 }
    }
    /// The screen `mon`'s next blank. False: that screen can't be waited for (the caller waits another way).
    /// `new`: another screen than the last time.
    pub fn wait(&mut self, mon: isize) -> (bool, bool) {
        let mut new = false;
        let t0 = crate::anim::clock();
        if self.out.as_ref().map(|o| o.0) != Some(mon) && t0 >= self.retry {
            new = true;
            self.out = None;
            for again in 0..2 {
                if again == 1 || !self.factory.as_ref().is_some_and(|f| unsafe { f.IsCurrent().as_bool() }) {
                    self.factory = unsafe { CreateDXGIFactory1().ok() };
                }
                self.out = self.factory.as_ref().and_then(|f| find_output(f, HMONITOR(mon as _))).map(|o| (mon, o));
                if self.out.is_some() {
                    break;
                }
            }
            if self.out.is_none() {
                self.retry = t0 + 0.5;
            }
        }
        let ok = match &self.out {
            Some((m, o)) if *m == mon => unsafe { o.WaitForVBlank().is_ok() },
            _ => false,
        };
        if !ok {
            if self.out.take().is_some() {
                self.retry = crate::anim::clock() + 0.5;
            }
            return (false, new);
        }
        // (no screen shows more than ~1000 pictures a second)
        if crate::anim::clock() - t0 < 0.0002 {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        (true, new)
    }
}

fn find_output(f: &IDXGIFactory1, mon: HMONITOR) -> Option<IDXGIOutput> {
    unsafe {
        let mut a = 0;
        while let Ok(ad) = f.EnumAdapters1(a) {
            let mut o = 0;
            while let Ok(out) = ad.EnumOutputs(o) {
                if let Ok(d) = out.GetDesc() {
                    if d.Monitor == mon {
                        return Some(out);
                    }
                }
                o += 1;
            }
            a += 1;
        }
        None
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Picture decoding on its own thread (WIC). Phase 1b replaces this with the real slot loader.

pub fn decode_async(path: String, id: u32, gfx: Sender<Msg>, blur: bool, done: impl FnOnce(u32, u32, u32) + Send + 'static) {
    std::thread::Builder::new()
        .name("decode".into())
        .spawn(move || unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
            let r = (|| -> Result<(IWICBitmapSource, u32, u32)> {
                let wic: IWICImagingFactory = windows::Win32::System::Com::CoCreateInstance(
                    &CLSID_WICImagingFactory,
                    None,
                    windows::Win32::System::Com::CLSCTX_INPROC_SERVER,
                )?;
                let dec = wic.CreateDecoderFromFilename(&HSTRING::from(path.as_str()), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)?;
                let f = dec.GetFrame(0)?;
                let conv = wic.CreateFormatConverter()?;
                conv.Initialize(&f, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
                let bmp = wic.CreateBitmapFromSource(&conv, WICBitmapCacheOnLoad)?;
                let (mut w, mut h) = (0, 0);
                bmp.GetSize(&mut w, &mut h)?;
                Ok((bmp.cast()?, w, h))
            })();
            match r {
                Ok((b, w, h)) => {
                    util::mark(&format!("image{id}_decoded"));
                    let _ = gfx.send(Msg::Image { id, bmp: SendPtr(b), blur });
                    done(id, w, h);
                }
                Err(e) => util::log(&format!("decode failed {path}: {e:?}")),
            }
        })
        .unwrap();
}

#[cfg(test)]
mod covered_tests {
    use super::covered;
    /// 28 Dec 2026: only a part the newest one draws over completely may be left out.
    #[test]
    fn only_whole_covers_count() {
        let r = |x, y, w, h| Some((x, y, w, h));
        assert!(covered(r(10, 10, 20, 20), r(10, 10, 20, 20)));
        assert!(covered(r(12, 12, 5, 5), r(10, 10, 20, 20)));
        assert!(!covered(r(9, 10, 20, 20), r(10, 10, 20, 20)), "sticks out on the left");
        assert!(!covered(r(10, 10, 20, 21), r(10, 10, 20, 20)), "sticks out below");
        assert!(!covered(None, r(0, 0, 9999, 9999)), "a whole layer is always drawn");
        assert!(!covered(r(0, 0, 1, 1), None));
    }
}
