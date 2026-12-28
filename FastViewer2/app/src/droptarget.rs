// Dragging a file over the window (phase 5; 1.x: "a drop outline shows when dragging a file over the window"): an
// OLE drop target tells the window when files come over it (WM_APP_DROP 1) and when they go or are dropped (0), so
// it can show the outline. The drop itself goes the way it always went: the files are handed to the window as a
// WM_DROPFILES with a copy of the HDROP (viewer.rs opens the first one), so nothing about opening changed.
// If OLE can't be set up on the window's thread, the old DragAcceptFiles keeps drops working without the outline.
use std::cell::Cell;
use windows::Win32::Foundation::{GlobalFree, HWND, LPARAM, POINTL, WPARAM};
use windows::Win32::System::Com::{DVASPECT_CONTENT, FORMATETC, IDataObject, TYMED_HGLOBAL};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Ole::{CF_HDROP, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_NONE, IDropTarget, IDropTarget_Impl, OleInitialize, RegisterDragDrop, ReleaseStgMedium, RevokeDragDrop};
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP, WM_DROPFILES};
use windows::core::{Ref, implement};

/// wParam 1: files are over the window; 2: one subtitle file; 0: they left or were dropped.
pub const WM_APP_DROP: u32 = WM_APP + 31;

#[implement(IDropTarget)]
struct Target {
    hwnd: isize,
    files: Cell<bool>,
}

fn hdrop_format() -> FORMATETC {
    FORMATETC { cfFormat: CF_HDROP.0, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: -1, tymed: TYMED_HGLOBAL.0 as u32 }
}

fn has_files(d: &IDataObject) -> bool {
    unsafe { d.QueryGetData(&hdrop_format()).is_ok() }
}

/// One file, and it is subtitles.
fn only_subs(d: &IDataObject) -> bool {
    use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};
    unsafe {
        let Ok(mut m) = d.GetData(&hdrop_format()) else { return false };
        let h = HDROP(m.u.hGlobal.0);
        let mut b = [0u16; 2048];
        let one = DragQueryFileW(h, u32::MAX, None) == 1;
        let n = if one { DragQueryFileW(h, 0, Some(&mut b)) as usize } else { 0 };
        ReleaseStgMedium(&mut m);
        let name = String::from_utf16_lossy(&b[..n]).to_lowercase();
        name.ends_with(".srt") || name.ends_with(".vtt")
    }
}

impl Target {
    fn tell(&self, what: usize) {
        unsafe {
            let _ = PostMessageW(Some(HWND(self.hwnd as _)), WM_APP_DROP, WPARAM(what), LPARAM(0));
        }
    }
}

impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(&self, data: Ref<IDataObject>, _keys: MODIFIERKEYS_FLAGS, _pt: &POINTL, effect: *mut DROPEFFECT) -> windows::core::Result<()> {
        let ok = data.as_ref().is_some_and(has_files);
        self.files.set(ok);
        unsafe {
            if !effect.is_null() {
                *effect = if ok { DROPEFFECT_COPY } else { DROPEFFECT_NONE };
            }
        }
        if ok {
            self.tell(if data.as_ref().is_some_and(only_subs) { 2 } else { 1 });
        }
        Ok(())
    }
    fn DragOver(&self, _keys: MODIFIERKEYS_FLAGS, _pt: &POINTL, effect: *mut DROPEFFECT) -> windows::core::Result<()> {
        unsafe {
            if !effect.is_null() {
                *effect = if self.files.get() { DROPEFFECT_COPY } else { DROPEFFECT_NONE };
            }
        }
        Ok(())
    }
    fn DragLeave(&self) -> windows::core::Result<()> {
        if self.files.replace(false) {
            self.tell(0);
        }
        Ok(())
    }
    fn Drop(&self, data: Ref<IDataObject>, _keys: MODIFIERKEYS_FLAGS, _pt: &POINTL, effect: *mut DROPEFFECT) -> windows::core::Result<()> {
        let was = self.files.replace(false);
        if was {
            self.tell(0);
        }
        let mut done = false;
        if let Some(d) = data.as_ref() {
            unsafe {
                if let Ok(mut m) = d.GetData(&hdrop_format()) {
                    // a copy the window owns (its WM_DROPFILES handler frees it with DragFinish)
                    let src = m.u.hGlobal;
                    let n = GlobalSize(src);
                    if n > 0 {
                        if let Ok(dst) = GlobalAlloc(GMEM_MOVEABLE, n) {
                            let (s, t) = (GlobalLock(src), GlobalLock(dst));
                            if !s.is_null() && !t.is_null() {
                                std::ptr::copy_nonoverlapping(s as *const u8, t as *mut u8, n);
                                done = true;
                            }
                            let _ = GlobalUnlock(src);
                            let _ = GlobalUnlock(dst);
                            if done {
                                done = PostMessageW(Some(HWND(self.hwnd as _)), WM_DROPFILES, WPARAM(dst.0 as usize), LPARAM(0)).is_ok();
                            }
                            // not handed to the window: ours to free (phase 5 review)
                            if !done {
                                let _ = GlobalFree(Some(dst));
                            }
                        }
                    }
                    ReleaseStgMedium(&mut m);
                }
            }
        }
        unsafe {
            if !effect.is_null() {
                *effect = if done { DROPEFFECT_COPY } else { DROPEFFECT_NONE };
            }
        }
        Ok(())
    }
}

thread_local! {
    /// This thread's window's drop target (tests drive it with a real shell data object).
    static TARGET: std::cell::RefCell<Option<IDropTarget>> = const { std::cell::RefCell::new(None) };
}

/// Makes the window a drop target (on its own thread). False: OLE refused; the caller keeps DragAcceptFiles.
pub fn register(hwnd: HWND) -> bool {
    unsafe {
        if OleInitialize(None).is_err() {
            return false;
        }
        let t: IDropTarget = Target { hwnd: hwnd.0 as isize, files: Cell::new(false) }.into();
        let ok = RegisterDragDrop(hwnd, &t).is_ok();
        if ok {
            TARGET.with(|x| *x.borrow_mut() = Some(t));
        }
        ok
    }
}

/// Tests: what Explorer does when a file is dragged over the window ("enter"), taken away ("leave") or dropped
/// ("drop": enter, then drop), with the file's real shell data object. Returns the effect the window answered.
pub fn t_drag(path: &std::path::Path, what: &str) -> String {
    use windows::Win32::UI::Shell::{BHID_DataObject, IShellItem, SHCreateItemFromParsingName};
    let Some(t) = TARGET.with(|x| x.borrow().clone()) else { return "no drop target".into() };
    let pt = POINTL { x: 200, y: 200 };
    unsafe {
        if what == "leave" {
            return format!("{:?}", t.DragLeave());
        }
        let item: IShellItem = match SHCreateItemFromParsingName(&windows::core::HSTRING::from(path.as_os_str()), None) {
            Ok(i) => i,
            Err(e) => return format!("no shell item: {e}"),
        };
        let data: IDataObject = match item.BindToHandler(None, &BHID_DataObject) {
            Ok(d) => d,
            Err(e) => return format!("no data object: {e}"),
        };
        let mut eff = DROPEFFECT_COPY;
        let _ = t.DragEnter(&data, MODIFIERKEYS_FLAGS(0), pt, &mut eff);
        let mut out = format!("enter effect {}", eff.0);
        if what == "drop" {
            let mut e2 = DROPEFFECT_COPY;
            let _ = t.Drop(&data, MODIFIERKEYS_FLAGS(0), pt, &mut e2);
            out += &format!(", drop effect {}", e2.0);
        }
        out
    }
}

pub fn revoke(hwnd: HWND) {
    unsafe {
        let _ = RevokeDragDrop(hwnd);
    }
}
