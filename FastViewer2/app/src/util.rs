// Small shared things: geometry, colours, start-up marks, logging, CPU cycles, command-line arguments.
use std::{fs::File, io::Write, sync::Mutex, sync::OnceLock};
use windows::Win32::{
    Foundation::FILETIME,
    System::{SystemInformation::GetSystemTimePreciseAsFileTime, Threading::*},
};

#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }
    pub fn r(&self) -> f32 {
        self.x + self.w
    }
    pub fn b(&self) -> f32 {
        self.y + self.h
    }
    pub fn cx(&self) -> f32 {
        self.x + self.w / 2.0
    }
    pub fn cy(&self) -> f32 {
        self.y + self.h / 2.0
    }
    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && y >= self.y && x < self.r() && y < self.b()
    }
    pub fn inset(&self, d: f32) -> Rect {
        Rect::new(self.x + d, self.y + d, (self.w - 2.0 * d).max(0.0), (self.h - 2.0 * d).max(0.0))
    }
    pub fn offset(&self, dx: f32, dy: f32) -> Rect {
        Rect::new(self.x + dx, self.y + dy, self.w, self.h)
    }
    pub fn intersect(&self, o: &Rect) -> Rect {
        let (x, y) = (self.x.max(o.x), self.y.max(o.y));
        Rect::new(x, y, (self.r().min(o.r()) - x).max(0.0), (self.b().min(o.b()) - y).max(0.0))
    }
    pub fn union(&self, o: &Rect) -> Rect {
        let (x, y) = (self.x.min(o.x), self.y.min(o.y));
        Rect::new(x, y, self.r().max(o.r()) - x, self.b().max(o.b()) - y)
    }
}

/// Straight (not premultiplied) colour, 0..1.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Color {
    pub const fn rgba(r: f32, g: f32, b: f32, a: f32) -> Color {
        Color { r, g, b, a }
    }
    /// 0xRRGGBB
    pub fn hex(v: u32) -> Color {
        Color::rgba(((v >> 16) & 255) as f32 / 255.0, ((v >> 8) & 255) as f32 / 255.0, (v & 255) as f32 / 255.0, 1.0)
    }
    pub fn grey(v: f32, a: f32) -> Color {
        Color::rgba(v, v, v, a)
    }
    pub fn alpha(self, a: f32) -> Color {
        Color { a: self.a * a, ..self }
    }
    pub fn mix(self, o: Color, t: f32) -> Color {
        let m = |a: f32, b: f32| a + (b - a) * t;
        Color::rgba(m(self.r, o.r), m(self.g, o.g), m(self.b, o.b), m(self.a, o.a))
    }
    pub fn luminance(&self) -> f32 {
        let l = |c: f32| if c <= 0.03928 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) };
        0.2126 * l(self.r) + 0.7152 * l(self.g) + 0.0722 * l(self.b)
    }
}

/// Lets a COM pointer cross to another thread. Only for objects that are free-threaded (DirectWrite layouts, WIC
/// bitmaps made with cache-on-load) or handed over without shared use.
pub struct SendPtr<T>(pub T);
unsafe impl<T> Send for SendPtr<T> {}
unsafe impl<T> Sync for SendPtr<T> {}
impl<T: Clone> Clone for SendPtr<T> {
    fn clone(&self) -> Self {
        SendPtr(self.0.clone())
    }
}

fn ft_ms(ft: FILETIME) -> f64 {
    (((ft.dwHighDateTime as u64) << 32) | ft.dwLowDateTime as u64) as f64 / 10000.0
}

/// Milliseconds since this process was created (start-up measurements).
pub fn since_start_ms() -> f64 {
    unsafe {
        let (mut c, mut e, mut k, mut u) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
        let _ = GetProcessTimes(GetCurrentProcess(), &mut c, &mut e, &mut k, &mut u);
        ft_ms(GetSystemTimePreciseAsFileTime()) - ft_ms(c)
    }
}

static MARKS: Mutex<String> = Mutex::new(String::new());
pub fn mark(what: &str) {
    let t = since_start_ms();
    if let Ok(mut m) = MARKS.lock() {
        if flag("--mem-marks") {
            m.push_str(&format!("{}={:.1}@{:.0}MB ", what, t, private_ws_mb()));
        } else {
            m.push_str(&format!("{}={:.1} ", what, t));
        }
    }
}
pub fn marks() -> String {
    MARKS.lock().map(|m| m.clone()).unwrap_or_default()
}

static LOG: OnceLock<Mutex<Option<File>>> = OnceLock::new();
pub fn log(line: &str) {
    let l = LOG.get_or_init(|| {
        Mutex::new(arg("--log").and_then(|p| std::fs::OpenOptions::new().create(true).append(true).open(p).ok()))
    });
    if let Ok(mut f) = l.lock() {
        if let Some(f) = f.as_mut() {
            let _ = writeln!(f, "{}", line);
        }
    }
}

/// Exact CPU cycles used by the whole process (Task Manager-style tick counting under-counts paced threads).
/// CPU cycles used by the calling thread.
pub fn thread_cycles() -> u64 {
    let mut c = 0u64;
    unsafe {
        let _ = windows::Win32::System::WindowsProgramming::QueryThreadCycleTime(GetCurrentThread(), &mut c);
    }
    c
}

pub fn cycles() -> u64 {
    let mut c = 0u64;
    unsafe {
        let _ = windows::Win32::System::WindowsProgramming::QueryProcessCycleTime(GetCurrentProcess(), &mut c);
    }
    c
}

/// The command line. Tests only: when another program starts this one (1.33's updater handing over to 2.0, which
/// passes no options of ours), the '|'-separated words of FASTVIEWER2_TEST_ARGS are added, and only if they hold
/// `--test`, so the started copy is a hidden test on scratch files too (phase 5's 1.33 -> 2.0 path test).
pub fn args() -> &'static [String] {
    static A: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
    A.get_or_init(|| {
        let mut a: Vec<String> = std::env::args_os().map(|a| a.to_string_lossy().into_owned()).collect();
        if let Ok(e) = std::env::var("FASTVIEWER2_TEST_ARGS") {
            let extra: Vec<String> = e.split('|').filter(|s| !s.is_empty()).map(String::from).collect();
            if extra.iter().any(|x| x == "--test") {
                a.extend(extra);
            }
        }
        a
    })
}
pub fn arg(name: &str) -> Option<String> {
    let a = args();
    a.iter().position(|x| x == name).and_then(|i| a.get(i + 1).cloned())
}
pub fn flag(name: &str) -> bool {
    args().iter().any(|x| x == name)
}

/// Windows 11 (build 22000 and newer): it draws its own border, corners and shadow around every window with a frame.
/// `--win-build 22631`: behaves as on that build (tests; Windows 10 itself still draws none of it).
pub fn win11() -> bool {
    static A: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *A.get_or_init(|| arg("--win-build").and_then(|v| v.parse().ok()).unwrap_or_else(fvsystem::assoc::windows_build) >= 22000)
}

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

/// This process's memory in MB: (private bytes = commit, working set).
pub fn proc_mem() -> (f64, f64) {
    use windows::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX};
    unsafe {
        let mut c = PROCESS_MEMORY_COUNTERS_EX { cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32, ..Default::default() };
        if K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c as *mut _ as *mut PROCESS_MEMORY_COUNTERS, c.cb).as_bool() {
            return (c.PrivateUsage as f64 / 1048576.0, c.WorkingSetSize as f64 / 1048576.0);
        }
    }
    (0.0, 0.0)
}

/// Every thread of this process: (thread id, name, cycles so far). For finding what wakes up when nothing moves.
pub fn all_thread_cycles() -> Vec<(u32, String, u64)> {
    use windows::Win32::System::Diagnostics::ToolHelp::*;
    let mut out = Vec::new();
    unsafe {
        let pid = GetCurrentProcessId();
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) else { return out };
        let mut te = THREADENTRY32 { dwSize: std::mem::size_of::<THREADENTRY32>() as u32, ..Default::default() };
        let mut ok = Thread32First(snap, &mut te).is_ok();
        while ok {
            if te.th32OwnerProcessID == pid {
                if let Ok(h) = OpenThread(THREAD_QUERY_LIMITED_INFORMATION, false, te.th32ThreadID) {
                    let mut c = 0u64;
                    let _ = windows::Win32::System::WindowsProgramming::QueryThreadCycleTime(h, &mut c);
                    let name = GetThreadDescription(h).ok().and_then(|p| p.to_string().ok()).unwrap_or_default();
                    out.push((te.th32ThreadID, name, c));
                    let _ = windows::Win32::Foundation::CloseHandle(h);
                }
            }
            ok = Thread32Next(snap, &mut te).is_ok();
        }
        let _ = windows::Win32::Foundation::CloseHandle(snap);
    }
    out
}

/// Saves what the screen shows inside the window (DWM's composed picture, as the user sees it) as a PNG.
/// The eyedropper outside the window: a low-level mouse hook, only while the eyedropper waits, takes the next left
/// click anywhere on the screen (it never reaches the app under it) and posts its screen point to our window; a
/// right click cancels. Clicks on our own window pass through (they pick from our own picture).
pub const WM_APP_EYEDROP: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 20;
static EYE_HWND: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);
static EYE_HOOK: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);
static EYE_SWALLOW_UP: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The window is going (READINESS S16): its eyedropper hook goes with it. A window closed in the middle of a pick
/// left the hook in a process that stays (Stay ready in the background): the next click anywhere was swallowed.
/// `--eye-hook-old`: kept (the test's control).
pub fn eyedrop_release(hwnd: windows::Win32::Foundation::HWND) {
    use std::sync::atomic::Ordering::SeqCst;
    if EYE_HOOK.load(SeqCst) != 0 && EYE_HWND.load(SeqCst) == hwnd.0 as isize && !flag("--eye-hook-old") {
        eyedrop_hook(hwnd, false);
        log("eyedropper: the window closed during a pick: hook let go");
    }
}

pub fn eyedrop_hook(hwnd: windows::Win32::Foundation::HWND, on: bool) {
    use std::sync::atomic::Ordering::SeqCst;
    use windows::Win32::UI::WindowsAndMessaging::*;
    unsafe {
        let old = EYE_HOOK.swap(0, SeqCst);
        if old != 0 {
            let _ = UnhookWindowsHookEx(HHOOK(old as _));
        }
        if on {
            EYE_HWND.store(hwnd.0 as isize, SeqCst);
            EYE_SWALLOW_UP.store(false, SeqCst);
            if let Ok(h) = SetWindowsHookExW(WH_MOUSE_LL, Some(eye_proc), None, 0) {
                EYE_HOOK.store(h.0 as isize, SeqCst);
            }
        }
    }
}

unsafe extern "system" fn eye_proc(code: i32, wp: windows::Win32::Foundation::WPARAM, lp: windows::Win32::Foundation::LPARAM) -> windows::Win32::Foundation::LRESULT {
    use std::sync::atomic::Ordering::SeqCst;
    use windows::Win32::Foundation::*;
    use windows::Win32::UI::WindowsAndMessaging::*;
    unsafe {
        if code >= 0 {
            let info = &*(lp.0 as *const MSLLHOOKSTRUCT);
            let target = HWND(EYE_HWND.load(SeqCst) as _);
            // (its window is gone: the hook lets itself go and the click goes where it was meant to)
            if !IsWindow(Some(target)).as_bool() && !flag("--eye-hook-old") {
                let h = EYE_HOOK.swap(0, SeqCst);
                if h != 0 {
                    let _ = UnhookWindowsHookEx(HHOOK(h as _));
                }
                return CallNextHookEx(None, code, wp, lp);
            }
            let m = wp.0 as u32;
            let ours = GetAncestor(WindowFromPoint(info.pt), GA_ROOT) == target;
            let pack = LPARAM(((info.pt.x as u16 as u32) | ((info.pt.y as u16 as u32) << 16)) as isize);
            match m {
                WM_LBUTTONDOWN | WM_RBUTTONDOWN if !ours => {
                    let _ = PostMessageW(Some(target), WM_APP_EYEDROP, WPARAM(if m == WM_LBUTTONDOWN { 1 } else { 0 }), pack);
                    EYE_SWALLOW_UP.store(true, SeqCst);
                    return LRESULT(1);
                }
                WM_LBUTTONUP | WM_RBUTTONUP if EYE_SWALLOW_UP.swap(false, SeqCst) => return LRESULT(1),
                _ => {}
            }
        }
        CallNextHookEx(None, code, wp, lp)
    }
}

/// One pixel of the screen at a screen point (the eyedropper's click outside the window): nothing else is read.
pub fn screen_pixel_at(sx: i32, sy: i32) -> Option<Color> {
    use windows::Win32::Graphics::Gdi::*;
    unsafe {
        let p = windows::Win32::Foundation::POINT { x: sx, y: sy };
        let dc = GetDC(None);
        let c = GetPixel(dc, p.x, p.y);
        ReleaseDC(None, dc);
        if c.0 == 0xFFFF_FFFF {
            return None;
        }
        let v = c.0;
        Some(Color::rgba((v & 0xFF) as f32 / 255.0, ((v >> 8) & 0xFF) as f32 / 255.0, ((v >> 16) & 0xFF) as f32 / 255.0, 1.0))
    }
}

pub fn grab_window(hwnd: windows::Win32::Foundation::HWND, path: &str) -> bool {
    use windows::Win32::Graphics::{Gdi::*, Imaging::*};
    use windows::Win32::UI::WindowsAndMessaging::GetWindowRect;
    unsafe {
        // Windows renders this window's own composed content (DirectComposition included) into the bitmap: what the
        // user would see, even when other windows cover it, and never anything else on the screen
        let _ = GetWindowRect;
        let mut r = windows::Win32::Foundation::RECT::default();
        if windows::Win32::UI::WindowsAndMessaging::GetClientRect(hwnd, &mut r).is_err() {
            return false;
        }
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        let sdc = GetDC(None);
        let mdc = CreateCompatibleDC(Some(sdc));
        let bmp = CreateCompatibleBitmap(sdc, w, h);
        let old = SelectObject(mdc, bmp.into());
        let _ = windows::Win32::Storage::Xps::PrintWindow(hwnd, mdc, windows::Win32::Storage::Xps::PRINT_WINDOW_FLAGS(3)); // client only + full content
        SelectObject(mdc, old);
        // the mini player's square window: only its picture
        let bmp = match crate::window::mini_box_of(hwnd).filter(|b| b.right > b.left && b.bottom > b.top) {
            Some(b) => {
                let (bw, bh) = (b.right - b.left, b.bottom - b.top);
                let part = CreateCompatibleBitmap(sdc, bw, bh);
                let pdc = CreateCompatibleDC(Some(sdc));
                let o1 = SelectObject(mdc, bmp.into());
                let o2 = SelectObject(pdc, part.into());
                let _ = BitBlt(pdc, 0, 0, bw, bh, Some(mdc), b.left, b.top, SRCCOPY);
                SelectObject(pdc, o2);
                SelectObject(mdc, o1);
                let _ = DeleteDC(pdc);
                let _ = DeleteObject(bmp.into());
                part
            }
            None => bmp,
        };
        let ok = (|| -> windows::core::Result<()> {
            let wic: IWICImagingFactory = windows::Win32::System::Com::CoCreateInstance(&CLSID_WICImagingFactory, None, windows::Win32::System::Com::CLSCTX_INPROC_SERVER)?;
            let src = wic.CreateBitmapFromHBITMAP(bmp, HPALETTE::default(), WICBitmapIgnoreAlpha)?;
            let st = wic.CreateStream()?;
            st.InitializeFromFilename(&windows::core::HSTRING::from(path), windows::Win32::Foundation::GENERIC_WRITE.0)?;
            let enc = wic.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
            enc.Initialize(&st, WICBitmapEncoderNoCache)?;
            let mut fr = None;
            enc.CreateNewFrame(&mut fr, std::ptr::null_mut())?;
            let fr = fr.unwrap();
            fr.Initialize(None)?;
            fr.WriteSource(&src, std::ptr::null())?;
            fr.Commit()?;
            enc.Commit()?;
            Ok(())
        })()
        .is_ok();
        let _ = DeleteObject(bmp.into());
        let _ = DeleteDC(mdc);
        ReleaseDC(None, sdc);
        ok
    }
}

/// This window's own composed client area as BGRA pixels (top-down), via PrintWindow (never other windows).
pub fn grab_pixels(hwnd: windows::Win32::Foundation::HWND) -> Option<(Vec<u8>, i32, i32)> {
    use windows::Win32::Graphics::Gdi::*;
    unsafe {
        let mut r = windows::Win32::Foundation::RECT::default();
        windows::Win32::UI::WindowsAndMessaging::GetClientRect(hwnd, &mut r).ok()?;
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        let sdc = GetDC(None);
        let mdc = CreateCompatibleDC(Some(sdc));
        let bmp = CreateCompatibleBitmap(sdc, w, h);
        let old = SelectObject(mdc, bmp.into());
        let _ = windows::Win32::Storage::Xps::PrintWindow(hwnd, mdc, windows::Win32::Storage::Xps::PRINT_WINDOW_FLAGS(3));
        SelectObject(mdc, old);
        let mut bi = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
        let mut px = vec![0u8; (w * h * 4) as usize];
        let n = GetDIBits(mdc, bmp, 0, h as u32, Some(px.as_mut_ptr() as _), &mut bi, DIB_RGB_COLORS);
        let _ = DeleteObject(bmp.into());
        let _ = DeleteDC(mdc);
        ReleaseDC(None, sdc);
        if n == 0 {
            return None;
        }
        // the mini player's square window: only its picture
        if let Some(b) = crate::window::mini_box_of(hwnd).filter(|b| b.left >= 0 && b.top >= 0 && b.right <= w && b.bottom <= h && b.right > b.left && b.bottom > b.top) {
            let (bw, bh) = (b.right - b.left, b.bottom - b.top);
            let mut out = vec![0u8; (bw * bh * 4) as usize];
            for y in 0..bh {
                let s0 = (((b.top + y) * w + b.left) * 4) as usize;
                out[(y * bw * 4) as usize..((y + 1) * bw * 4) as usize].copy_from_slice(&px[s0..s0 + (bw * 4) as usize]);
            }
            return Some((out, bw, bh));
        }
        Some((px, w, h))
    }
}

/// Task Manager's "Memory" column: this process's private working set, MB.
pub fn private_ws_mb() -> f64 {
    use windows::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX2};
    unsafe {
        let mut c = PROCESS_MEMORY_COUNTERS_EX2 { cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32, ..Default::default() };
        if K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c as *mut _ as *mut PROCESS_MEMORY_COUNTERS, c.cb).as_bool() {
            return c.PrivateWorkingSetSize as f64 / 1048576.0;
        }
    }
    0.0
}

/// The highest private memory this process has had (MB): tests of a burst that is over by the time they look.
pub fn peak_private_mb() -> f64 {
    use windows::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    unsafe {
        let mut c = PROCESS_MEMORY_COUNTERS { cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32, ..Default::default() };
        if K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb).as_bool() {
            return c.PeakPagefileUsage as f64 / 1048576.0;
        }
    }
    0.0
}

/// Hands memory freed after a burst (decoders, posters, readers) back to Windows: every heap of the process is
/// compacted (free blocks merged, large free ranges decommitted). Returns the MB it gave back (private working set).
pub fn compact_heaps() -> f64 {
    use windows::Win32::System::Memory::{GetProcessHeaps, HeapCompact, HEAP_FLAGS};
    let before = private_ws_mb();
    unsafe {
        let mut hs = vec![windows::Win32::Foundation::HANDLE::default(); 256];
        let n = GetProcessHeaps(&mut hs) as usize;
        for h in hs.iter().take(n.min(256)) {
            let _ = HeapCompact(*h, HEAP_FLAGS(0));
        }
    }
    before - private_ws_mb()
}

/// Where this process's private working set (Task Manager's number) is: every private resident page, sorted by what
/// owns it: the process heap (FastViewer's own Rust allocations), other heaps (DLLs, drivers), each DLL's own data,
/// and other private memory (driver allocations, thread stacks, Media Foundation buffers). Tests (`--mem-report`).
pub fn mem_report() -> String {
    use std::collections::HashMap;
    use windows::Win32::System::Memory::*;
    use windows::Win32::System::ProcessStatus::{K32GetModuleFileNameExW, K32QueryWorkingSet};
    unsafe {
        let me = GetCurrentProcess();
        // the pages in the working set (private ones: "shared" bit clear)
        let mut buf: Vec<usize> = vec![0; 1 << 20];
        if !K32QueryWorkingSet(me, buf.as_mut_ptr() as _, (buf.len() * 8) as u32).as_bool() {
            return "working set query failed".into();
        }
        let n = buf[0].min(buf.len() - 1);
        let mut pages: Vec<usize> = buf[1..=n].iter().filter(|e| (*e >> 8) & 1 == 0).map(|e| e & !0xFFF).collect();
        pages.sort_unstable();
        // heap regions: which heap owns which address range
        let mut heaps = vec![windows::Win32::Foundation::HANDLE::default(); 256];
        let hn = (GetProcessHeaps(&mut heaps) as usize).min(256);
        let main_heap = GetProcessHeap().unwrap_or_default();
        let mut ranges: Vec<(usize, usize, usize)> = Vec::new(); // (start, end, heap index)
        let mut big_blocks: Vec<usize> = Vec::new(); // the process heap's biggest busy blocks
        let mut classes = [0usize; 6]; // busy bytes in blocks of <1K, <16K, <64K, <256K, <1M, >=1M
        for (i, h) in heaps.iter().take(hn).enumerate() {
            if !HeapLock(*h).is_ok() {
                continue;
            }
            let mut e = PROCESS_HEAP_ENTRY::default();
            while HeapWalk(*h, &mut e).is_ok() {
                if e.wFlags & 0x0001 != 0 {
                    // a region: its committed part
                    let r = e.Anonymous.Region;
                    let start = e.lpData as usize;
                    ranges.push((start, start + r.dwCommittedSize as usize, i));
                }
                if e.wFlags & 0x0004 != 0 && heaps[i] == main_heap {
                    let sz = e.cbData as usize;
                    big_blocks.push(sz);
                    let c = if sz < 1024 { 0 } else if sz < 16384 { 1 } else if sz < 65536 { 2 } else if sz < 262144 { 3 } else if sz < 1 << 20 { 4 } else { 5 };
                    classes[c] += sz;
                }
                if e.wFlags & 0x0001 != 0 {
                } else if e.wFlags & 0x0004 != 0 && e.cbData as usize >= 1 << 20 {
                    // a big block (allocated straight from Windows)
                    let start = e.lpData as usize;
                    ranges.push((start, start + e.cbData as usize, i));
                }
            }
            let _ = HeapUnlock(*h);
        }
        ranges.sort_unstable();
        let mut groups: HashMap<String, usize> = HashMap::new();
        let mut last_base = 0usize;
        let mut last_name = String::new();
        let mut last_end = 0usize;
        for p in pages {
            let name = if p >= last_base && p < last_end {
                last_name.clone()
            } else {
                let mut mbi = MEMORY_BASIC_INFORMATION::default();
                VirtualQuery(Some(p as *const _), &mut mbi, std::mem::size_of::<MEMORY_BASIC_INFORMATION>());
                let heap = ranges.iter().find(|(s, e, _)| p >= *s && p < *e).map(|r| r.2);
                let n = if let Some(i) = heap {
                    if heaps[i] == main_heap { "heap: FastViewer's own (process heap)".to_string() } else { format!("heap: other #{i}") }
                } else if mbi.Type == MEM_IMAGE {
                    let mut name = vec![0u16; 260];
                    let l = K32GetModuleFileNameExW(Some(me), Some(windows::Win32::Foundation::HMODULE(mbi.AllocationBase)), &mut name) as usize;
                    let s = String::from_utf16_lossy(&name[..l]);
                    format!("dll data: {}", s.rsplit(char::from(92u8)).next().unwrap_or(&s).to_lowercase())
                } else if mbi.Type == MEM_MAPPED {
                    "mapped".to_string()
                } else {
                    "private (driver, stacks, MF buffers)".to_string()
                };
                // cache by region (heap pages may span; only cache non-heap regions)
                if heap.is_none() {
                    last_base = mbi.BaseAddress as usize;
                    last_end = last_base + mbi.RegionSize;
                    last_name = n.clone();
                } else {
                    last_end = 0;
                }
                n
            };
            *groups.entry(name).or_default() += 4096;
        }
        let mut v: Vec<(String, usize)> = groups.into_iter().collect();
        v.sort_by(|a, b| b.1.cmp(&a.1));
        let total: usize = v.iter().map(|x| x.1).sum();
        let mut out = format!("private working set {:.1} MB ({} threads); FastViewer's own allocations {:.1} MB (8 MB of it is this report's buffer):", total as f64 / 1048576.0, all_thread_cycles().len(), ours_mb());
        let mut other = 0usize;
        for (k, b) in v {
            if b >= 300 * 1024 {
                out += &format!("\n  {:6.1} MB  {k}", b as f64 / 1048576.0);
            } else {
                other += b;
            }
        }
        out += &format!("\n  {:6.1} MB  (smaller items)", other as f64 / 1048576.0);
        let mut names: HashMap<String, usize> = HashMap::new();
        for (_, n, _) in all_thread_cycles() {
            *names.entry(if n.is_empty() { "(unnamed)".into() } else { n }).or_default() += 1;
        }
        let mut nv: Vec<(String, usize)> = names.into_iter().collect();
        nv.sort_by(|a, b| b.1.cmp(&a.1));
        out += &format!("\n  threads: {}", nv.iter().map(|(n, c)| format!("{n} x{c}")).collect::<Vec<_>>().join(", "));
        big_blocks.sort_unstable_by(|a, b| b.cmp(a));
        out += &format!("\n  process heap in use by block size: <1K {:.1} MB, <16K {:.1}, <64K {:.1}, <256K {:.1}, <1M {:.1}, >=1M {:.1}; biggest: {:?} KB", classes[0] as f64 / 1048576.0, classes[1] as f64 / 1048576.0, classes[2] as f64 / 1048576.0, classes[3] as f64 / 1048576.0, classes[4] as f64 / 1048576.0, classes[5] as f64 / 1048576.0, big_blocks.iter().take(10).map(|b| b / 1024).collect::<Vec<_>>());
        out
    }
}

/// FastViewer's own allocations (Rust), counted: how much of the process heap is ours (the rest of it is Windows',
/// Media Foundation's, DirectWrite's...). An atomic add per allocation.
pub struct Counting;
pub static OURS: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);
unsafe impl std::alloc::GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: std::alloc::Layout) -> *mut u8 {
        OURS.fetch_add(l.size() as isize, std::sync::atomic::Ordering::Relaxed);
        unsafe { std::alloc::System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: std::alloc::Layout) {
        OURS.fetch_sub(l.size() as isize, std::sync::atomic::Ordering::Relaxed);
        unsafe { std::alloc::System.dealloc(p, l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: std::alloc::Layout, n: usize) -> *mut u8 {
        OURS.fetch_add(n as isize - l.size() as isize, std::sync::atomic::Ordering::Relaxed);
        unsafe { std::alloc::System.realloc(p, l, n) }
    }
}
pub fn ours_mb() -> f64 {
    OURS.load(std::sync::atomic::Ordering::Relaxed) as f64 / 1048576.0
}

/// The local time now as "2026-12-01 22:41:07" (log lines meant for people).
pub fn stamp() -> String {
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond)
}

/// The calling thread's Windows id (tests: which thread did the work).
pub fn thread_id() -> u32 {
    unsafe { windows::Win32::System::Threading::GetCurrentThreadId() }
}

/// The refresh rate of the screen a window is on (Hz; 0 = unknown): Settings > About > Screen.
pub fn screen_hz(hwnd: isize) -> u32 {
    use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONEAREST, MonitorFromWindow};
    monitor_hz(unsafe { MonitorFromWindow(windows::Win32::Foundation::HWND(hwnd as _), MONITOR_DEFAULTTONEAREST).0 as isize })
}
pub fn monitor_hz(mon: isize) -> u32 {
    use windows::Win32::Graphics::Gdi::{DEVMODEW, ENUM_CURRENT_SETTINGS, EnumDisplaySettingsW, GetMonitorInfoW, HMONITOR, MONITORINFOEXW};
    unsafe {
        let m = HMONITOR(mon as _);
        let mut mi = MONITORINFOEXW::default();
        mi.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
        if !GetMonitorInfoW(m, &mut mi.monitorInfo as *mut _ as *mut _).as_bool() {
            return 0;
        }
        let mut dm = DEVMODEW { dmSize: std::mem::size_of::<DEVMODEW>() as u16, ..Default::default() };
        if !EnumDisplaySettingsW(windows::core::PCWSTR(mi.szDevice.as_ptr()), ENUM_CURRENT_SETTINGS, &mut dm).as_bool() {
            return 0;
        }
        dm.dmDisplayFrequency
    }
}

/// `clamp` that can't close the app: the standard one panics when the lower limit is above the upper one (a release
/// build ends at once), and limits worked out from a layout can cross in a squeezed window or on an odd picture
/// (Crop on a tall thin picture did, until 2.0.0). With crossed limits the lower one wins.
pub trait ClampOk: Sized {
    fn clamp_ok(self, lo: Self, hi: Self) -> Self;
}
impl ClampOk for f32 {
    fn clamp_ok(self, lo: f32, hi: f32) -> f32 {
        if lo <= hi { self.max(lo).min(hi) } else { lo }
    }
}
impl ClampOk for f64 {
    fn clamp_ok(self, lo: f64, hi: f64) -> f64 {
        if lo <= hi { self.max(lo).min(hi) } else { lo }
    }
}
impl ClampOk for i32 {
    fn clamp_ok(self, lo: i32, hi: i32) -> i32 {
        if lo <= hi { self.max(lo).min(hi) } else { lo }
    }
}

/// A failure's reason as the user reads it, in the language in use: without the "[detail]" the engine's `plain_io`
/// puts behind it and Windows' "(os error 5)" / "(0x80070005)" (both belong in the log). Starts a sentence; `fvlang::lower_first`
/// for one inside brackets.
pub fn why(e: &str) -> String {
    let mut s = match e.rfind(" [") {
        Some(i) if e.ends_with(']') => e[..i].to_string(),
        _ => e.to_string(),
    };
    for code in [" (os error ", " (0x"] {
        if let Some(i) = s.find(code) {
            if let Some(n) = s[i + 1..].find(')') {
                s.replace_range(i..i + n + 2, "");
            }
        }
    }
    let s = fvlang::message(&s);
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

#[cfg(test)]
mod why_tests {
    /// 28 Dec 2026 (CODE-PROBLEMS 14): no brackets, no codes, a capital at the start.
    #[test]
    fn a_reason_has_no_codes() {
        for (e, want) in [
            ("The new file can't be saved under that name: Windows won't allow it [Access is denied. (os error 5)]", "The new file can't be saved under that name: Windows won't allow it"),
            ("The file couldn't be written (Access is denied. (os error 5)).", "The file couldn't be written (Access is denied.)."),
            ("Windows couldn't write the PNG (The path isn't there. (0x80070003)).", "Windows couldn't write the PNG (The path isn't there.)."),
            ("another app may be using the file", "Another app may be using the file"),
            ("Couldn't read clip [1080p].mp4 now", "Couldn't read clip [1080p].mp4 now"),
            ("", ""),
        ] {
            assert_eq!(super::why(e), want);
        }
    }
}
