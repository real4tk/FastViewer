// File actions through Windows' shell: delete to the Recycle Bin, copy the file, show in folder, Open with,
// Save as, the Open dialog, desktop background.
use std::path::{Path, PathBuf};
use windows::Win32::{
    Foundation::*,
    System::{
        Com::*,
        DataExchange::*,
        Memory::*,
        Ole::CF_HDROP,
    },
    UI::{
        Shell::{Common::*, *},
        WindowsAndMessaging::*,
    },
};
use windows::core::*;

// ------------------------------------------------------------------ sandbox (agent users round, 18 Dec 2026)
/// `--sandbox` (hidden test runs driven like a person): nothing leaves the test window. No clipboard, no File
/// Explorer, no Open with, no links, no file windows: a save goes into `--save-to`, an Open window takes the file of
/// the `pick` op (or is cancelled). Each one is logged as "sandbox: ...".
pub fn sandbox() -> bool {
    crate::util::flag("--sandbox")
}
/// The file the next Open window "chooses" (the ops `pick <path>`).
pub static PICK: std::sync::Mutex<Option<PathBuf>> = std::sync::Mutex::new(None);
fn sandbox_note(what: &str) {
    crate::util::log(&format!("sandbox: {what} (a test: not done)"));
}
fn sandbox_pick(what: &str) -> Option<PathBuf> {
    let p = PICK.lock().unwrap().take();
    crate::util::log(&format!("sandbox: the {what} window would open here; the person chose {p:?}"));
    p
}
fn sandbox_save(name: &str) -> Option<PathBuf> {
    let d = crate::util::arg("--save-to")?;
    let p = Path::new(&d).join(name);
    crate::util::log(&format!("sandbox: a Save window would open here; saved as {}", p.display()));
    Some(p)
}

/// `recycle`'s answer when Windows would have deleted the file for good instead (it did not: the file is still there).
pub const NO_BIN: HRESULT = HRESULT(0xA004_4642u32 as i32);

/// Is there a Recycle Bin for this file? None on network folders, USB sticks and memory cards (Windows deletes there
/// for good; code review, 21 Dec 2026). Looks at the path and the kind of drive only: nothing waits for a slow disk.
/// (A bin that is switched off, or too small for the file, shows only when Windows is asked: `NO_BIN`.)
pub fn has_bin(p: &Path) -> bool {
    if crate::util::flag("--nobin-old") {
        return true;
    }
    if crate::util::flag("--no-bin") {
        return false; // tests
    }
    let s = p.to_string_lossy();
    let s = s.strip_prefix(r"\\?\").unwrap_or(&s);
    let b = s.as_bytes();
    if b.len() < 3 || !b[0].is_ascii_alphabetic() || b[1] != b':' {
        return false;
    }
    // DRIVE_FIXED = 3 (as replace.rs cant_swap)
    unsafe { windows::Win32::Storage::FileSystem::GetDriveTypeW(&HSTRING::from(format!("{}:\\", b[0] as char))) == 3 }
}

/// Stops a delete that Windows would not send to the Recycle Bin (over the bin's size, the bin switched off, a drive
/// without one): PreDeleteItem's flags then lack "recycle if possible".
#[implement(IFileOperationProgressSink)]
struct BinOnly(std::sync::Arc<std::sync::atomic::AtomicBool>);

#[allow(non_snake_case)]
impl IFileOperationProgressSink_Impl for BinOnly_Impl {
    fn StartOperations(&self) -> Result<()> {
        Ok(())
    }
    fn FinishOperations(&self, _: HRESULT) -> Result<()> {
        Ok(())
    }
    fn PreRenameItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn PostRenameItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR, _: HRESULT, _: Ref<IShellItem>) -> Result<()> {
        Ok(())
    }
    fn PreMoveItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn PostMoveItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR, _: HRESULT, _: Ref<IShellItem>) -> Result<()> {
        Ok(())
    }
    fn PreCopyItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn PostCopyItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR, _: HRESULT, _: Ref<IShellItem>) -> Result<()> {
        Ok(())
    }
    fn PreDeleteItem(&self, flags: u32, _: Ref<IShellItem>) -> Result<()> {
        if flags & TSF_DELETE_RECYCLE_IF_POSSIBLE.0 as u32 == 0 {
            self.0.store(true, std::sync::atomic::Ordering::SeqCst);
            return Err(E_ABORT.into());
        }
        Ok(())
    }
    fn PostDeleteItem(&self, _: u32, _: Ref<IShellItem>, _: HRESULT, _: Ref<IShellItem>) -> Result<()> {
        Ok(())
    }
    fn PreNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn PostNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR, _: &PCWSTR, _: u32, _: HRESULT, _: Ref<IShellItem>) -> Result<()> {
        Ok(())
    }
    fn UpdateProgress(&self, _: u32, _: u32) -> Result<()> {
        Ok(())
    }
    fn ResetTimer(&self) -> Result<()> {
        Ok(())
    }
    fn PauseTimer(&self) -> Result<()> {
        Ok(())
    }
    fn ResumeTimer(&self) -> Result<()> {
        Ok(())
    }
}

/// Deletes a file for good (only after "Delete for good?"): where there is no Recycle Bin.
pub fn delete_for_good(p: &Path) -> std::result::Result<(), String> {
    let r = std::fs::remove_file(p);
    // (a read-only file: Delete to the bin takes it too)
    if let (Err(_), Ok(md)) = (&r, std::fs::metadata(p)) {
        let mut pm = md.permissions();
        if pm.readonly() {
            let was = pm.clone();
            #[allow(clippy::permissions_set_readonly_false)]
            pm.set_readonly(false);
            if std::fs::set_permissions(p, pm).is_ok() {
                return std::fs::remove_file(p).map_err(|e| {
                    let _ = std::fs::set_permissions(p, was);
                    e.to_string()
                });
            }
        }
    }
    r.map_err(|e| e.to_string())
}

/// Moves a file to the Recycle Bin (no Windows confirmation: FastViewer asks itself if the user wants that). Never
/// deletes for good: where Windows would, the file stays and the answer is `NO_BIN`.
pub fn recycle(p: &Path, owner: HWND) -> Result<()> {
    if (crate::util::flag("--no-bin") || crate::util::flag("--no-bin-late")) && !crate::util::flag("--nobin-old") {
        return Err(Error::new(NO_BIN, "no Recycle Bin")); // tests
    }
    // tests: `--test-bin <folder>` stands in for the Recycle Bin (the file is moved there; the real bin is never used)
    if let Some(bin) = crate::util::arg("--test-bin") {
        let to = std::path::Path::new(&bin).join(p.file_name().unwrap_or_default());
        let _ = std::fs::create_dir_all(&bin);
        return std::fs::rename(p, &to).map_err(|e| Error::new(E_FAIL, e.to_string()));
    }
    unsafe {
        let op: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
        op.SetOwnerWindow(owner)?;
        op.SetOperationFlags(FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI | FOFX_RECYCLEONDELETE)?;
        let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(p.as_os_str()), None)?;
        let no_bin = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let sink: Option<IFileOperationProgressSink> = (!crate::util::flag("--nobin-old")).then(|| BinOnly(no_bin.clone()).into());
        op.DeleteItem(&item, sink.as_ref())?;
        let r = op.PerformOperations();
        if no_bin.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(Error::new(NO_BIN, "no Recycle Bin"));
        }
        r?;
        if op.GetAnyOperationsAborted()?.as_bool() {
            return Err(Error::new(E_ABORT, "cancelled"));
        }
        if p.exists() {
            return Err(Error::new(E_FAIL, "another app may be using the file"));
        }
        Ok(())
    }
}

/// Brings a file just moved to the Recycle Bin back to where it was (Undo after Delete). Windows keeps each recycled
/// file as `<drive>:\$Recycle.Bin\<user>\$R<id>.<ext>` with its original path in `$I<id>.<ext>` beside it; the newest
/// one that came from `p` is moved back (what Explorer's Restore does), its `$I` goes.
/// Now as Windows writes it into a Recycle Bin entry (100 ns since 1601).
pub fn filetime_now() -> u64 {
    let d = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    (d.as_nanos() / 100) as u64 + 116_444_736_000_000_000
}

/// The file deleted at `since` (`filetime_now` just before it went) back from the Recycle Bin. Only an entry made then
/// counts: an older file of the same name, still in the bin, is never put in its place (if Windows deleted this one
/// for good: over the bin's size, a drive without one).
pub fn restore(p: &Path, since: u64) -> std::result::Result<(), String> {
    if p.exists() {
        return Err(fvlang::t("restore.nameTaken").into());
    }
    // tests: the stand-in bin
    if let Some(bin) = crate::util::arg("--test-bin") {
        let from = std::path::Path::new(&bin).join(p.file_name().unwrap_or_default());
        return std::fs::rename(&from, p).map_err(|e| e.to_string());
    }
    let root = match p.components().next() {
        Some(std::path::Component::Prefix(pre)) => PathBuf::from(format!("{}\\$Recycle.Bin", pre.as_os_str().to_string_lossy())),
        _ => return Err("no drive".into()),
    };
    let want = p.to_string_lossy().to_lowercase();
    let mut best: Option<(u64, PathBuf)> = None;
    for user in std::fs::read_dir(&root).map_err(|e| e.to_string())?.flatten() {
        let Ok(items) = std::fs::read_dir(user.path()) else { continue };
        for it in items.flatten() {
            let name = it.file_name().to_string_lossy().to_string();
            if !name.starts_with("$I") {
                continue;
            }
            let Ok(b) = std::fs::read(it.path()) else { continue };
            if let Some((when, from)) = recycled_info(&b) {
                if from.to_lowercase() == want && when + 20_000_000 >= since && best.as_ref().map(|x| when > x.0).unwrap_or(true) {
                    best = Some((when, it.path()));
                }
            }
        }
    }
    let Some((_, info)) = best else { return Err(fvlang::t("restore.notInBin").into()) };
    let r = info.with_file_name(format!("$R{}", &info.file_name().unwrap_or_default().to_string_lossy()[2..]));
    std::fs::rename(&r, p).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(&info);
    unsafe {
        let w: Vec<u16> = p.as_os_str().encode_wide_z();
        windows::Win32::UI::Shell::SHChangeNotify(windows::Win32::UI::Shell::SHCNE_CREATE, windows::Win32::UI::Shell::SHCNF_PATHW, Some(w.as_ptr() as _), None);
    }
    Ok(())
}

/// A `$I` file: (when it was deleted, the original path). Version 1 (Vista - 8.1): the path in 520 bytes after a
/// 24-byte head; version 2 (Windows 10): a 4-byte length (characters, with the closing zero) first.
fn recycled_info(b: &[u8]) -> Option<(u64, String)> {
    let u64at = |i: usize| b.get(i..i + 8).map(|s| u64::from_le_bytes(s.try_into().unwrap()));
    let ver = u64at(0)?;
    let when = u64at(16)?;
    let (start, chars) = match ver {
        1 => (24usize, 260usize),
        2 => (28usize, u32::from_le_bytes(b.get(24..28)?.try_into().ok()?) as usize),
        _ => return None,
    };
    let raw = b.get(start..(start + chars * 2).min(b.len()))?;
    let w: Vec<u16> = raw.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&c| c != 0).collect();
    Some((when, String::from_utf16_lossy(&w)))
}

/// Puts the file itself on the clipboard (paste in File Explorer copies it), like Ctrl+C in Explorer.
pub fn copy_file(p: &Path, owner: HWND) -> bool {
    if sandbox() {
        sandbox_note(&format!("copy file {} to the clipboard", p.display()));
        return true;
    }
    unsafe {
        let wide: Vec<u16> = p.as_os_str().encode_wide_z();
        // DROPFILES header + path + double zero
        let head = std::mem::size_of::<DROPFILES>();
        let bytes = head + wide.len() * 2 + 2;
        let Ok(h) = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, bytes) else { return false };
        let ptr = GlobalLock(h) as *mut u8;
        if ptr.is_null() {
            return false;
        }
        let df = ptr as *mut DROPFILES;
        (*df).pFiles = head as u32;
        (*df).fWide = TRUE;
        std::ptr::copy_nonoverlapping(wide.as_ptr() as *const u8, ptr.add(head), wide.len() * 2);
        let _ = GlobalUnlock(h);
        if OpenClipboard(Some(owner)).is_err() {
            return false;
        }
        let _ = EmptyClipboard();
        let ok = SetClipboardData(CF_HDROP.0 as u32, Some(HANDLE(h.0))).is_ok();
        // "Preferred DropEffect" = copy (not move)
        let fmt = RegisterClipboardFormatW(w!("Preferred DropEffect"));
        if let Ok(h2) = GlobalAlloc(GMEM_MOVEABLE, 4) {
            let p2 = GlobalLock(h2) as *mut u32;
            if !p2.is_null() {
                *p2 = 1; // DROPEFFECT_COPY
                let _ = GlobalUnlock(h2);
                let _ = SetClipboardData(fmt, Some(HANDLE(h2.0)));
            }
        }
        let _ = CloseClipboard();
        ok
    }
}

trait WideZ {
    fn encode_wide_z(&self) -> Vec<u16>;
}
impl WideZ for std::ffi::OsStr {
    fn encode_wide_z(&self) -> Vec<u16> {
        use std::os::windows::ffi::OsStrExt;
        self.encode_wide().chain(std::iter::once(0)).collect()
    }
}

/// Opens File Explorer on the folder with the file selected.
pub fn show_in_folder(p: &Path) {
    if sandbox() {
        return sandbox_note(&format!("show {} in File Explorer", p.display()));
    }
    unsafe {
        let mut pidl: *mut Common::ITEMIDLIST = std::ptr::null_mut();
        if SHParseDisplayName(&HSTRING::from(p.as_os_str()), None, &mut pidl, 0, None).is_ok() && !pidl.is_null() {
            let _ = SHOpenFolderAndSelectItems(pidl, None, 0);
            CoTaskMemFree(Some(pidl as _));
        }
    }
}

/// Windows' "Open with" chooser.
pub fn open_with(p: &Path, owner: HWND) {
    if sandbox() {
        return sandbox_note(&format!("Windows' Open with for {}", p.display()));
    }
    unsafe {
        let f = HSTRING::from(p.as_os_str());
        let info = OPENASINFO { pcszFile: PCWSTR(f.as_ptr()), pcszClass: PCWSTR::null(), oaifInFlags: OAIF_EXEC | OAIF_ALLOW_REGISTRATION };
        let _ = SHOpenWithDialog(Some(owner), &info);
    }
}

/// Opens a link (a web page, the Microsoft Store) in its own app.
pub fn open_link(url: &str) {
    if sandbox() {
        return sandbox_note(&format!("open the link {url}"));
    }
    unsafe {
        let _ = windows::Win32::UI::Shell::ShellExecuteW(None, w!("open"), &HSTRING::from(url), None, None, windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL);
    }
}

/// Copies `from` to `to` so that a file already there is only replaced by a whole copy: written to a temporary name
/// beside it, then the names are swapped. Broken off (disk full, network gone, `stop`): the old file is as it was.
/// `done` counts the bytes. (Save as; worker thread.)
pub fn copy_beside(from: &Path, to: &Path, done: &std::sync::atomic::AtomicU64, stop: &std::sync::atomic::AtomicBool) -> std::result::Result<(), String> {
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use windows::Win32::Storage::FileSystem::{COPYPROGRESSROUTINE_PROGRESS, CopyFileExW, LPPROGRESS_ROUTINE_CALLBACK_REASON};
    if let Some(f) = crate::util::arg("--fail-copy") {
        return Err(f);
    }
    struct Seen<'a>(&'a AtomicU64, &'a AtomicBool);
    unsafe extern "system" fn step(_total: i64, copied: i64, _: i64, _: i64, _: u32, _: LPPROGRESS_ROUTINE_CALLBACK_REASON, _: HANDLE, _: HANDLE, data: *const core::ffi::c_void) -> COPYPROGRESSROUTINE_PROGRESS {
        let s = unsafe { &*(data as *const Seen) };
        s.0.store(copied.max(0) as u64, Ordering::Relaxed);
        if let Some(ms) = crate::util::arg("--slow-copy").and_then(|s| s.parse::<u64>().ok()) {
            std::thread::sleep(std::time::Duration::from_millis(ms)); // tests: a slow drive
        }
        COPYPROGRESSROUTINE_PROGRESS(s.1.load(Ordering::SeqCst) as u32) // PROGRESS_CONTINUE = 0, PROGRESS_CANCEL = 1
    }
    // (a very long path, or a name with no room for the ending: both worked with a plain copy)
    let long = |p: &Path| {
        let s = p.as_os_str().to_string_lossy();
        if s.len() < 240 || s.starts_with(r"\\?\") {
            HSTRING::from(p.as_os_str())
        } else if let Some(net) = s.strip_prefix(r"\\") {
            HSTRING::from(format!(r"\\?\UNC\{net}"))
        } else {
            HSTRING::from(format!(r"\\?\{s}"))
        }
    };
    let to_name = to.file_name().map(|n| std::os::windows::ffi::OsStrExt::encode_wide(n).count()).unwrap_or(0);
    let tmp = (1..100)
        .map(|n| if to_name > 240 { to.with_file_name(format!("{n}.fvcopy.tmp")) } else { PathBuf::from(if n == 1 { format!("{}.fvcopy.tmp", to.display()) } else { format!("{}{n}.fvcopy.tmp", to.display()) }) })
        .find(|p| !p.exists())
        .ok_or_else(|| fvlang::t("replace.tooManyCopies").to_string())?;
    let seen = Seen(done, stop);
    let r = unsafe { CopyFileExW(&long(from), &long(&tmp), Some(step), Some(&seen as *const Seen as _), None, windows::Win32::Storage::FileSystem::COPYFILE_FLAGS(0)) };
    if let Err(e) = r {
        let _ = delete_for_good(&tmp);
        return Err(e.message().to_string());
    }
    if stop.load(Ordering::SeqCst) {
        let _ = delete_for_good(&tmp);
        return Err("cancelled".into());
    }
    fvengine::put_in_place(&tmp, to, "The new file can't be saved under that name").map_err(|e| e.rfind(" [").map(|i| e[..i].to_string()).unwrap_or(e))
}

/// A save window's answer that is not one of `kinds` (the video's own name typed there, and "replace?" answered with
/// yes, put text or a picture over the video): the right ending goes after it, never over a file that is there.
/// (`--save-over-old`: as typed.)
pub fn own_type(p: PathBuf, kinds: &[&str]) -> PathBuf {
    let ok = p.extension().is_some_and(|e| kinds.iter().any(|k| e.eq_ignore_ascii_case(k)));
    if ok || kinds.is_empty() || crate::util::flag("--save-over-old") {
        return p;
    }
    let at = |n: u32| PathBuf::from(if n == 1 { format!("{}.{}", p.display(), kinds[0]) } else { format!("{} ({n}).{}", p.display(), kinds[0]) });
    (1..1000).map(at).find(|x| !x.exists()).unwrap_or_else(|| at(1000))
}

/// The endings a save of kind `ext` may have (own_type).
fn kinds_like(ext: &str) -> Vec<&str> {
    match ext {
        "mp4" | "mov" => vec![ext, "mp4", "m4v", "mov"],
        "jpg" | "jpeg" | "jfif" | "jpe" | "png" | "bmp" | "tif" | "tiff" => vec![ext, "jpg", "jpeg", "jfif", "jpe", "png", "bmp", "tif", "tiff"],
        "srt" => vec!["srt", "vtt"],
        _ => vec![ext],
    }
}

/// The Save as window: where to.
pub fn save_as_ask(p: &Path, owner: HWND) -> Option<PathBuf> {
    if let Some(t) = crate::util::arg("--save-as-to") {
        return Some(PathBuf::from(t));
    }
    if sandbox() {
        return sandbox_save(&p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
    }
    unsafe {
        let d: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_ALL).ok()?;
        let ext = p.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
        let spec_name = HSTRING::from(fvlang::tf("dialog.typeFile", &[("ext", &ext.to_uppercase())]));
        let spec_pat = HSTRING::from(format!("*.{ext}"));
        let spec = [COMDLG_FILTERSPEC { pszName: PCWSTR(spec_name.as_ptr()), pszSpec: PCWSTR(spec_pat.as_ptr()) }];
        let _ = d.SetFileTypes(&spec);
        let _ = d.SetDefaultExtension(&HSTRING::from(ext.as_str()));
        if let Some(n) = p.file_name() {
            let _ = d.SetFileName(&HSTRING::from(n));
        }
        if let Some(dir) = p.parent() {
            if let Ok(it) = SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(dir.as_os_str()), None) {
                let _ = d.SetFolder(&it);
            }
        }
        d.Show(Some(owner)).ok()?;
        let r = d.GetResult().ok()?;
        let s = r.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let out = PathBuf::from(s.to_string().ok()?);
        CoTaskMemFree(Some(s.0 as _));
        Some(out)
    }
}

/// Tests: `--save-to <folder>` with `--save-name <name>`: the person typed or picked that name in the save window.
pub fn typed_name(dir: &Path, ext: &str) -> Option<PathBuf> {
    crate::util::arg("--save-name").map(|n| own_type(dir.join(n), &kinds_like(ext)))
}

/// Asks where to save a small text file (`name` suggested, one file type), then writes `text` there.
pub fn save_text(owner: HWND, name: &str, ext: &str, kind: &str, text: &str) -> Option<PathBuf> {
    if sandbox() {
        let out = sandbox_save(&if name.to_lowercase().ends_with(&format!(".{ext}")) { name.to_string() } else { format!("{name}.{ext}") })?;
        std::fs::write(&out, text).ok()?;
        return Some(out);
    }
    unsafe {
        let d: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_ALL).ok()?;
        let (n1, p1) = (HSTRING::from(fvlang::tr(kind)), HSTRING::from(format!("*.{ext}")));
        let spec = [COMDLG_FILTERSPEC { pszName: PCWSTR(n1.as_ptr()), pszSpec: PCWSTR(p1.as_ptr()) }];
        let _ = d.SetFileTypes(&spec);
        let _ = d.SetDefaultExtension(&HSTRING::from(ext));
        let _ = d.SetFileName(&HSTRING::from(name));
        d.Show(Some(owner)).ok()?;
        let r = d.GetResult().ok()?;
        let s = r.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let out = PathBuf::from(s.to_string().ok()?);
        CoTaskMemFree(Some(s.0 as _));
        let out = own_type(out, &[ext]);
        std::fs::write(&out, text).ok()?;
        Some(out)
    }
}

/// Asks for one file of a type (e.g. a FastViewer look).
pub fn open_one(owner: HWND, ext: &str, kind: &str) -> Option<PathBuf> {
    if sandbox() {
        return sandbox_pick("Open");
    }
    unsafe {
        let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_ALL).ok()?;
        let (n1, p1) = (HSTRING::from(fvlang::tr(kind)), HSTRING::from(format!("*.{ext}")));
        let (n2, p2) = (HSTRING::from(fvlang::t("grid.title")), HSTRING::from("*.*"));
        let spec = [COMDLG_FILTERSPEC { pszName: PCWSTR(n1.as_ptr()), pszSpec: PCWSTR(p1.as_ptr()) }, COMDLG_FILTERSPEC { pszName: PCWSTR(n2.as_ptr()), pszSpec: PCWSTR(p2.as_ptr()) }];
        let _ = d.SetFileTypes(&spec);
        d.Show(Some(owner)).ok()?;
        let r = d.GetResult().ok()?;
        let s = r.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let out = PathBuf::from(s.to_string().ok()?);
        CoTaskMemFree(Some(s.0 as _));
        Some(out)
    }
}

/// The Open dialog (photos, videos, music; or every file).
pub fn open_dialog(owner: HWND, start: Option<&Path>) -> Option<PathBuf> {
    if sandbox() {
        return sandbox_pick("Open");
    }
    unsafe {
        let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_ALL).ok()?;
        let pats: Vec<String> = crate::files::PHOTO_EXTS.iter().chain(crate::files::VIDEO_EXTS).chain(crate::files::MUSIC_EXTS).map(|e| format!("*.{e}")).collect();
        let (n1, p1) = (HSTRING::from(fvlang::t("dialog.media")), HSTRING::from(pats.join(";")));
        let (n2, p2) = (HSTRING::from(fvlang::t("grid.title")), HSTRING::from("*.*"));
        let spec = [COMDLG_FILTERSPEC { pszName: PCWSTR(n1.as_ptr()), pszSpec: PCWSTR(p1.as_ptr()) }, COMDLG_FILTERSPEC { pszName: PCWSTR(n2.as_ptr()), pszSpec: PCWSTR(p2.as_ptr()) }];
        let _ = d.SetFileTypes(&spec);
        if let Some(dir) = start.and_then(|s| s.parent()) {
            if let Ok(it) = SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(dir.as_os_str()), None) {
                let _ = d.SetFolder(&it);
            }
        }
        d.Show(Some(owner)).ok()?;
        let r = d.GetResult().ok()?;
        let s = r.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let out = PathBuf::from(s.to_string().ok()?);
        CoTaskMemFree(Some(s.0 as _));
        Some(out)
    }
}

/// Sets the picture as the desktop background.
pub fn set_wallpaper(p: &Path) -> bool {
    unsafe {
        let w: Vec<u16> = p.as_os_str().encode_wide_z();
        SystemParametersInfoW(SPI_SETDESKWALLPAPER, 0, Some(w.as_ptr() as _), SPIF_UPDATEINIFILE | SPIF_SENDCHANGE).is_ok()
    }
}

/// Puts a picture on the clipboard twice: as a bitmap (CF_DIB, every app) and as PNG (keeps it exact). Copy frame.
/// The bitmap turned clockwise by `turn` degrees (0, 90, 180, 270); None = it couldn't be.
pub fn turned_bitmap(bmp: windows::Win32::Graphics::Imaging::IWICBitmap, turn: i32) -> Option<windows::Win32::Graphics::Imaging::IWICBitmap> {
    use windows::Win32::Graphics::Imaging::*;
    let tf = match turn.rem_euclid(360) {
        90 => WICBitmapTransformRotate90,
        180 => WICBitmapTransformRotate180,
        270 => WICBitmapTransformRotate270,
        _ => return Some(bmp),
    };
    unsafe {
        let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let fr = wic.CreateBitmapFlipRotator().ok()?;
        fr.Initialize(&bmp, tf).ok()?;
        wic.CreateBitmapFromSource(&fr, WICBitmapCacheOnLoad).ok()
    }
}

/// The size of the last picture a test "copied" (tests never touch the user's clipboard).
pub static LAST_COPY: std::sync::Mutex<(u32, u32)> = std::sync::Mutex::new((0, 0));

pub fn copy_bitmap(bmp: &windows::Win32::Graphics::Imaging::IWICBitmap, owner: HWND) -> bool {
    use windows::Win32::Graphics::Imaging::*;
    unsafe {
        let (mut w, mut h) = (0u32, 0u32);
        if bmp.GetSize(&mut w, &mut h).is_err() || w == 0 || h == 0 {
            return false;
        }
        // tests: the user's clipboard is theirs (only its size is noted)
        if crate::util::arg("--test").is_some() && !crate::util::flag("--real-clipboard") {
            *LAST_COPY.lock().unwrap() = (w, h);
            crate::util::log(&format!("copy frame: {w}x{h} (a test: not put on the clipboard)"));
            return true;
        }
        let stride = w * 4;
        let mut px = vec![0u8; (stride * h) as usize];
        if bmp.CopyPixels(std::ptr::null(), stride, &mut px).is_err() {
            return false;
        }
        // DIB: header + bottom-up rows
        let head = 40usize;
        let Ok(hd) = GlobalAlloc(GMEM_MOVEABLE, head + px.len()) else { return false };
        let p = GlobalLock(hd) as *mut u8;
        if p.is_null() {
            return false;
        }
        let bi = windows::Win32::Graphics::Gdi::BITMAPINFOHEADER { biSize: 40, biWidth: w as i32, biHeight: h as i32, biPlanes: 1, biBitCount: 32, biCompression: 0, biSizeImage: px.len() as u32, ..Default::default() };
        std::ptr::copy_nonoverlapping(&bi as *const _ as *const u8, p, head);
        for y in 0..h as usize {
            let src = &px[y * stride as usize..(y + 1) * stride as usize];
            std::ptr::copy_nonoverlapping(src.as_ptr(), p.add(head + (h as usize - 1 - y) * stride as usize), stride as usize);
        }
        let _ = GlobalUnlock(hd);
        // PNG
        let png = (|| -> Result<Vec<u8>> {
            let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let stream = windows::Win32::UI::Shell::SHCreateMemStream(None).ok_or_else(|| Error::from(E_FAIL))?;
            let enc = wic.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
            enc.Initialize(&stream, WICBitmapEncoderNoCache)?;
            let mut fr = None;
            enc.CreateNewFrame(&mut fr, std::ptr::null_mut())?;
            let fr = fr.unwrap();
            fr.Initialize(None)?;
            fr.SetSize(w, h)?;
            let mut fmt = GUID_WICPixelFormat32bppBGRA;
            fr.SetPixelFormat(&mut fmt)?;
            fr.WritePixels(h, stride, &px)?;
            fr.Commit()?;
            enc.Commit()?;
            let mut st = windows::Win32::System::Com::STATSTG::default();
            stream.Stat(&mut st, STATFLAG_NONAME)?;
            let n = st.cbSize as usize;
            stream.Seek(0, STREAM_SEEK_SET, None)?;
            let mut out = vec![0u8; n];
            let mut got = 0u32;
            let _ = stream.Read(out.as_mut_ptr() as _, n as u32, Some(&mut got));
            out.truncate(got as usize);
            Ok(out)
        })()
        .unwrap_or_default();
        if OpenClipboard(Some(owner)).is_err() {
            return false;
        }
        let _ = EmptyClipboard();
        let ok = SetClipboardData(8 /* CF_DIB */, Some(HANDLE(hd.0))).is_ok();
        if !png.is_empty() {
            if let Ok(hp) = GlobalAlloc(GMEM_MOVEABLE, png.len()) {
                let q = GlobalLock(hp) as *mut u8;
                if !q.is_null() {
                    std::ptr::copy_nonoverlapping(png.as_ptr(), q, png.len());
                    let _ = GlobalUnlock(hp);
                    let _ = SetClipboardData(RegisterClipboardFormatW(w!("PNG")), Some(HANDLE(hp.0)));
                }
            }
        }
        let _ = CloseClipboard();
        ok
    }
}

/// A song's title and artist from Windows' property system (empty when the file has none).
pub fn music_tags(p: &Path) -> (String, String) {
    use windows::Win32::System::Com::StructuredStorage::PropVariantToStringAlloc;
    use windows::Win32::UI::Shell::PropertiesSystem::*;
    unsafe {
        let r: Result<IPropertyStore> = SHGetPropertyStoreFromParsingName(&HSTRING::from(p.as_os_str()), None, GPS_DEFAULT);
        let Ok(store) = r else { return (String::new(), String::new()) };
        let get = |k: &PROPERTYKEY| -> String {
            match store.GetValue(k) {
                Ok(v) => PropVariantToStringAlloc(&v).ok().map(|s| {
                    let r = s.to_string().unwrap_or_default();
                    windows::Win32::System::Com::CoTaskMemFree(Some(s.0 as _));
                    r
                }).unwrap_or_default(),
                Err(_) => String::new(),
            }
        };
        let title = get(&windows::Win32::Storage::EnhancedStorage::PKEY_Title);
        let artist = get(&windows::Win32::Storage::EnhancedStorage::PKEY_Music_Artist);
        (title, artist.replace(';', ","))
    }
}

/// A save window that opens in `dir` (always: IFileSaveDialog::SetFolder, 1.32.0's rule) with `name` suggested,
/// one file type, its own "replace it?" question. None = cancelled.
/// The user's Documents folder.
pub fn documents() -> PathBuf {
    use windows::Win32::UI::Shell::{FOLDERID_Documents, KNOWN_FOLDER_FLAG, SHGetKnownFolderPath};
    known(unsafe { SHGetKnownFolderPath(&FOLDERID_Documents, KNOWN_FOLDER_FLAG(0), None) })
}
/// The user's Downloads folder.
pub fn downloads() -> PathBuf {
    use windows::Win32::UI::Shell::{FOLDERID_Downloads, KNOWN_FOLDER_FLAG, SHGetKnownFolderPath};
    known(unsafe { SHGetKnownFolderPath(&FOLDERID_Downloads, KNOWN_FOLDER_FLAG(0), None) })
}
fn known(r: windows::core::Result<windows::core::PWSTR>) -> PathBuf {
    let Ok(p) = r else { return PathBuf::new() };
    unsafe {
        let s = p.to_string().unwrap_or_default();
        windows::Win32::System::Com::CoTaskMemFree(Some(p.0 as _));
        PathBuf::from(s)
    }
}

pub fn save_dialog(owner: HWND, dir: &Path, name: &str, ext: &str, kind: &str) -> Option<PathBuf> {
    if sandbox() {
        let _ = (dir, ext, kind);
        return sandbox_save(name);
    }
    unsafe {
        let d: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_ALL).ok()?;
        let spec_name = HSTRING::from(fvlang::tr(kind));
        let spec_pat = HSTRING::from(format!("*.{ext}"));
        let spec = [COMDLG_FILTERSPEC { pszName: PCWSTR(spec_name.as_ptr()), pszSpec: PCWSTR(spec_pat.as_ptr()) }];
        let _ = d.SetFileTypes(&spec);
        let _ = d.SetDefaultExtension(&HSTRING::from(ext));
        let _ = d.SetFileName(&HSTRING::from(name));
        if let Ok(it) = SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(dir.as_os_str()), None) {
            let _ = d.SetFolder(&it);
        }
        if let Ok(o) = d.GetOptions() {
            let _ = d.SetOptions(o | FOS_OVERWRITEPROMPT | FOS_FORCEFILESYSTEM);
        }
        d.Show(Some(owner)).ok()?;
        let r = d.GetResult().ok()?;
        let s = r.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let out = PathBuf::from(s.to_string().ok()?);
        CoTaskMemFree(Some(s.0 as _));
        Some(own_type(out, &kinds_like(ext)))
    }
}

/// Writes a picture as a PNG (through "<file>.fvpng.tmp", renamed when whole).
pub fn write_png(bmp: &windows::Win32::Graphics::Imaging::IWICBitmap, dst: &Path) -> std::result::Result<(), String> {
    use windows::Win32::Graphics::Imaging::*;
    let tmp = PathBuf::from(format!("{}.fvpng.tmp", dst.display()));
    let r = (|| -> Result<()> {
        unsafe {
            let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let st = wic.CreateStream()?;
            st.InitializeFromFilename(&HSTRING::from(tmp.as_os_str()), 0x4000_0000)?;
            let enc = wic.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
            enc.Initialize(&st, WICBitmapEncoderNoCache)?;
            let mut fr = None;
            enc.CreateNewFrame(&mut fr, std::ptr::null_mut())?;
            let fr = fr.ok_or_else(|| Error::from(E_FAIL))?;
            fr.Initialize(None)?;
            let (mut w, mut h) = (0, 0);
            bmp.GetSize(&mut w, &mut h)?;
            fr.SetSize(w, h)?;
            let mut fmt = GUID_WICPixelFormat24bppBGR;
            fr.SetPixelFormat(&mut fmt)?;
            let conv = wic.CreateFormatConverter()?;
            conv.Initialize(bmp, &fmt, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
            fr.WriteSource(&conv, std::ptr::null())?;
            fr.Commit()?;
            enc.Commit()?;
        }
        Ok(())
    })();
    match r {
        Ok(()) => std::fs::rename(&tmp, dst).map_err(|e| fvengine::plain_io("Couldn't write the picture", &e)),
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            Err(format!("Windows couldn't write the PNG ({e})"))
        }
    }
}

/// "Choose subtitles for <video>": .srt / .vtt, opening in the video's folder every time (1.32.0's rule).
pub fn open_subtitles(owner: HWND, video: &Path) -> Option<PathBuf> {
    if sandbox() {
        return sandbox_pick("Open");
    }
    unsafe {
        let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_ALL).ok()?;
        let (n1, p1) = (HSTRING::from(fvlang::t("cap.dlgType")), HSTRING::from("*.srt;*.vtt"));
        let (n2, p2) = (HSTRING::from(fvlang::t("grid.title")), HSTRING::from("*.*"));
        let spec = [COMDLG_FILTERSPEC { pszName: PCWSTR(n1.as_ptr()), pszSpec: PCWSTR(p1.as_ptr()) }, COMDLG_FILTERSPEC { pszName: PCWSTR(n2.as_ptr()), pszSpec: PCWSTR(p2.as_ptr()) }];
        let _ = d.SetFileTypes(&spec);
        let title = fvlang::tf("cap.dlgTitle", &[("name", &(video.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()).to_string())]);
        let _ = d.SetTitle(&HSTRING::from(title));
        if let Some(dir) = video.parent() {
            if let Ok(it) = SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(dir.as_os_str()), None) {
                let _ = d.SetFolder(&it);
            }
        }
        d.Show(Some(owner)).ok()?;
        let r = d.GetResult().ok()?;
        let s = r.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let out = PathBuf::from(s.to_string().ok()?);
        CoTaskMemFree(Some(s.0 as _));
        Some(out)
    }
}

/// Change cover: the Open dialog for a picture (1.x: "Pick a picture for the cover", Pictures | All files).
pub fn open_picture(owner: HWND) -> Option<PathBuf> {
    if sandbox() {
        return sandbox_pick("Open");
    }
    unsafe {
        let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_ALL).ok()?;
        let pats: Vec<String> = crate::files::PHOTO_EXTS.iter().map(|e| format!("*.{e}")).collect();
        let (n1, p1) = (HSTRING::from(fvlang::t("cover.dlgType")), HSTRING::from(pats.join(";")));
        let (n2, p2) = (HSTRING::from(fvlang::t("grid.title")), HSTRING::from("*.*"));
        let spec = [COMDLG_FILTERSPEC { pszName: PCWSTR(n1.as_ptr()), pszSpec: PCWSTR(p1.as_ptr()) }, COMDLG_FILTERSPEC { pszName: PCWSTR(n2.as_ptr()), pszSpec: PCWSTR(p2.as_ptr()) }];
        let _ = d.SetFileTypes(&spec);
        let _ = d.SetTitle(&HSTRING::from(fvlang::t("cover.dlgTitle")));
        d.Show(Some(owner)).ok()?;
        let r = d.GetResult().ok()?;
        let s = r.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let out = PathBuf::from(s.to_string().ok()?);
        CoTaskMemFree(Some(s.0 as _));
        Some(out)
    }
}
