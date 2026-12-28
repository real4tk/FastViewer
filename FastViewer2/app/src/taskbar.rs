// Taskbar thumbnail buttons (1.20's Taskbar.cs): Previous, Play/Pause, Next under the taskbar preview. Play/Pause only
// for a video or song; icons are Segoe glyphs drawn at 32 px, white on a dark taskbar, black on a light one. The
// preview itself is Windows' own: video and controls are one surface, so it shows the video as it plays.
use std::sync::OnceLock;
use windows::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    System::{Com::*, Registry::*},
    UI::{Shell::*, WindowsAndMessaging::*},
};
use windows::core::*;

pub const ID_PREV: u32 = 41;
pub const ID_PLAY: u32 = 42;
pub const ID_NEXT: u32 = 43;

/// The message Windows sends once a window's taskbar button exists (buttons can be added from then on).
pub fn created_msg() -> u32 {
    static M: OnceLock<u32> = OnceLock::new();
    *M.get_or_init(|| unsafe { RegisterWindowMessageW(w!("TaskbarButtonCreated")) })
}

fn light_taskbar() -> bool {
    unsafe {
        let mut v = 0u32;
        let mut n = 4u32;
        RegGetValueW(HKEY_CURRENT_USER, w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"), w!("SystemUsesLightTheme"), RRF_RT_REG_DWORD, None, Some(&mut v as *mut u32 as _), Some(&mut n)).is_ok() && v == 1
    }
}

/// A 32 px icon of a Segoe glyph (white or black, anti-aliased edges in the alpha).
fn glyph_icon(g: char, light: bool) -> HICON {
    unsafe {
        let s = 32;
        let bi = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: 40, biWidth: s, biHeight: -s, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
        let dc = CreateCompatibleDC(None);
        let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
        let Ok(bmp) = CreateDIBSection(Some(dc), &bi, DIB_RGB_COLORS, &mut bits, None, 0) else {
            let _ = DeleteDC(dc);
            return HICON::default();
        };
        let old = SelectObject(dc, bmp.into());
        let fname = if fonts_has_fluent() { w!("Segoe Fluent Icons") } else { w!("Segoe MDL2 Assets") };
        let font = CreateFontW(-22, 0, 0, 0, 400, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, ANTIALIASED_QUALITY, 0, fname);
        let of = SelectObject(dc, font.into());
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, COLORREF(0x00FFFFFF));
        let mut r = RECT { left: 0, top: 0, right: s, bottom: s };
        let mut t: Vec<u16> = g.to_string().encode_utf16().collect();
        DrawTextW(dc, &mut t, &mut r, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
        let _ = GdiFlush();
        let px = std::slice::from_raw_parts_mut(bits as *mut u8, (s * s * 4) as usize);
        for p in px.chunks_mut(4) {
            let a = p[0].max(p[1]).max(p[2]);
            let c = if light { 0 } else { a };
            p[0] = c;
            p[1] = c;
            p[2] = c;
            p[3] = a;
        }
        SelectObject(dc, of);
        let _ = DeleteObject(font.into());
        SelectObject(dc, old);
        let mask = CreateBitmap(s, s, 1, 1, None);
        let ii = ICONINFO { fIcon: TRUE, xHotspot: 0, yHotspot: 0, hbmMask: mask, hbmColor: bmp };
        let icon = CreateIconIndirect(&ii).unwrap_or_default();
        let _ = DeleteObject(mask.into());
        let _ = DeleteObject(bmp.into());
        let _ = DeleteDC(dc);
        icon
    }
}

fn fonts_has_fluent() -> bool {
    static F: OnceLock<bool> = OnceLock::new();
    *F.get_or_init(|| std::path::Path::new(r"C:\Windows\Fonts\SegoeIcons.ttf").exists())
}

pub struct Buttons {
    list: ITaskbarList3,
    icons: [HICON; 4],
    added: bool,
    state: (bool, bool, bool),
    /// The tips must be set again (the language changed).
    stale: bool,
}

impl Buttons {
    pub fn new() -> Option<Buttons> {
        unsafe {
            let list: ITaskbarList3 = CoCreateInstance(&TaskbarList, None, CLSCTX_INPROC_SERVER).ok()?;
            let _ = list.HrInit();
            let l = light_taskbar();
            Some(Buttons { list, icons: [glyph_icon('\u{E892}', l), glyph_icon('\u{E768}', l), glyph_icon('\u{E769}', l), glyph_icon('\u{E893}', l)], added: false, state: (false, false, false), stale: false })
        }
    }

    fn make(&self, av: bool, playing: bool, several: bool) -> [THUMBBUTTON; 3] {
        let tip = |s: &str| {
            let mut a = [0u16; 260];
            for (i, c) in s.encode_utf16().take(259).enumerate() {
                a[i] = c;
            }
            a
        };
        let mask = THB_ICON | THB_TOOLTIP | THB_FLAGS;
        let fl = |on: bool| if on { THBF_ENABLED } else { THBF_DISABLED };
        [
            THUMBBUTTON { dwMask: mask, iId: ID_PREV, iBitmap: 0, hIcon: self.icons[0], szTip: tip(fvlang::t("bar.previous")), dwFlags: fl(several) },
            THUMBBUTTON { dwMask: mask, iId: ID_PLAY, iBitmap: 0, hIcon: if playing { self.icons[2] } else { self.icons[1] }, szTip: tip(if playing { fvlang::t("menu.pause") } else { fvlang::t("menu.play") }), dwFlags: if av { THBF_ENABLED } else { THBF_HIDDEN } },
            THUMBBUTTON { dwMask: mask, iId: ID_NEXT, iBitmap: 0, hIcon: self.icons[3], szTip: tip(fvlang::t("bar.next")), dwFlags: fl(several) },
        ]
    }

    /// The language changed: the next `update` sets the tips again.
    pub fn texts_changed(&mut self) {
        self.stale = true;
    }

    /// Adds (once the taskbar button exists) or updates the buttons; only when something changed.
    pub fn update(&mut self, hwnd: HWND, av: bool, playing: bool, several: bool, force_add: bool) {
        if !self.added && !force_add {
            return;
        }
        // (told that the taskbar button is there: a new one, after Explorer was started again, has none of ours: G6)
        let again = force_add && std::mem::take(&mut self.added);
        let st = (av, playing, several);
        if self.added && st == self.state && !self.stale {
            return;
        }
        self.stale = false;
        let b = self.make(av, playing, several);
        unsafe {
            let r = if self.added { self.list.ThumbBarUpdateButtons(hwnd, &b) } else { self.list.ThumbBarAddButtons(hwnd, &b) };
            // (the same button after all, e.g. hidden and shown: it has them already)
            let r = if again && r.is_err() { self.list.ThumbBarUpdateButtons(hwnd, &b) } else { r };
            if r.is_ok() || again {
                self.added = true;
                self.state = st;
            }
        }
    }
}

impl Drop for Buttons {
    fn drop(&mut self) {
        for i in self.icons {
            if !i.is_invalid() {
                unsafe {
                    let _ = DestroyIcon(i);
                }
            }
        }
    }
}

// ======================== Tests from the second code review (27 Dec 2026) ========================
// PASTE AT THE END OF app\src\taskbar.rs.  A pretend taskbar counts the calls; the real one is not touched.
#[cfg(test)]
mod s5_taskbar {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU32, Ordering};
    use windows::Win32::UI::Controls::HIMAGELIST;

    #[implement(ITaskbarList3)]
    struct Fake {
        adds: Arc<AtomicU32>,
        updates: Arc<AtomicU32>,
    }
    impl ITaskbarList_Impl for Fake_Impl {
        fn HrInit(&self) -> Result<()> { Ok(()) }
        fn AddTab(&self, _: HWND) -> Result<()> { Ok(()) }
        fn DeleteTab(&self, _: HWND) -> Result<()> { Ok(()) }
        fn ActivateTab(&self, _: HWND) -> Result<()> { Ok(()) }
        fn SetActiveAlt(&self, _: HWND) -> Result<()> { Ok(()) }
    }
    impl ITaskbarList2_Impl for Fake_Impl {
        fn MarkFullscreenWindow(&self, _: HWND, _: BOOL) -> Result<()> { Ok(()) }
    }
    impl ITaskbarList3_Impl for Fake_Impl {
        fn SetProgressValue(&self, _: HWND, _: u64, _: u64) -> Result<()> { Ok(()) }
        fn SetProgressState(&self, _: HWND, _: TBPFLAG) -> Result<()> { Ok(()) }
        fn RegisterTab(&self, _: HWND, _: HWND) -> Result<()> { Ok(()) }
        fn UnregisterTab(&self, _: HWND) -> Result<()> { Ok(()) }
        fn SetTabOrder(&self, _: HWND, _: HWND) -> Result<()> { Ok(()) }
        fn SetTabActive(&self, _: HWND, _: HWND, _: u32) -> Result<()> { Ok(()) }
        fn ThumbBarAddButtons(&self, _: HWND, _: u32, _: *const THUMBBUTTON) -> Result<()> {
            self.adds.fetch_add(1, Ordering::Relaxed);
            Ok(())
        }
        fn ThumbBarUpdateButtons(&self, _: HWND, _: u32, _: *const THUMBBUTTON) -> Result<()> {
            self.updates.fetch_add(1, Ordering::Relaxed);
            Ok(())
        }
        fn ThumbBarSetImageList(&self, _: HWND, _: HIMAGELIST) -> Result<()> { Ok(()) }
        fn SetOverlayIcon(&self, _: HWND, _: HICON, _: &PCWSTR) -> Result<()> { Ok(()) }
        fn SetThumbnailTooltip(&self, _: HWND, _: &PCWSTR) -> Result<()> { Ok(()) }
        fn SetThumbnailClip(&self, _: HWND, _: *const RECT) -> Result<()> { Ok(()) }
    }

    #[test]
    fn s5_g6_a_new_taskbar_button_gets_its_buttons_added_again() {
        let (adds, updates) = (Arc::new(AtomicU32::new(0)), Arc::new(AtomicU32::new(0)));
        let list: ITaskbarList3 = Fake { adds: adds.clone(), updates: updates.clone() }.into();
        let mut b = Buttons { list, icons: [HICON::default(); 4], added: false, state: (false, false, false), stale: false };
        let h = HWND::default();
        // "TaskbarButtonCreated" for the first time
        b.update(h, true, false, true, true);
        assert_eq!(adds.load(Ordering::Relaxed), 1, "PRECONDITION: added the first time");
        // Explorer was restarted: "TaskbarButtonCreated" again, nothing else changed
        b.update(h, true, false, true, true);
        assert_eq!((adds.load(Ordering::Relaxed), updates.load(Ordering::Relaxed)), (2, 0), "(added, updated): a new taskbar button has none of ours yet");
    }
}

