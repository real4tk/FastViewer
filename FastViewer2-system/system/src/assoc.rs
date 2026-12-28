// Default app: puts FastViewer under "Open with" and in Windows' Default apps for photos, videos and music, tells
// which file types already open with it, opens Windows' Default apps on the right page, and undoes all of it cleanly.
// Current user only (HKCU), like 1.x's Settings > Default app and the welcome screen's "Make FastViewer my default
// viewer". Windows 10/11 never let a program make itself the default: the user picks it in Windows' Settings.
//
// What register() writes (everything under HKCU\Software):
//   Classes\Applications\<exe name>      FriendlyAppName, TypeOverlay "" (no badge on thumbnails), DefaultIcon,
//                                        shell\open\command, SupportedTypes\<ext>       (the "Open with" entry)
//   Classes\<ProgId>                     name, TypeOverlay "", DefaultIcon, shell\open\command  (the file type)
//   Classes\<ext>\OpenWithProgids        value <ProgId>                                   (one per type)
//   <RegName>\Capabilities               ApplicationName/Description/Icon, FileAssociations\<ext> = <ProgId>
//   RegisteredApplications               <RegName> = Software\<RegName>\Capabilities     (Default apps lists it)
//   <RegName>\Registration               what was written (types, keys made new), so unregister() removes exactly it
// unregister() removes all of that (and 1.x's old Classes\<ext>\OpenWithList\<exe name> keys for the same exe name),
// deleting a Classes\<ext> key only when register() made it and nothing else is in it now.

use crate::error::SysError;
use crate::ffi::*;
use crate::reg::{self, Key};
use std::path::{Path, PathBuf};

/// The names FastViewer registers under.
#[derive(Debug, Clone)]
pub struct Identity {
    /// Shown in "Open with" and Default apps: "FastViewer" (2.0 released as FastViewer.exe) or "FastViewer 2.0".
    pub display_name: String,
    /// The exe the commands open.
    pub exe: PathBuf,
    /// Classes\Applications\<exe_key>: Windows keys "Open with" entries by the exe's file name.
    pub exe_key: String,
    /// "FastViewer.File" (1.x's, kept when 2.0 replaces FastViewer.exe) or "FastViewer2.File".
    pub prog_id: String,
    /// The RegisteredApplications name and Software\<reg_name>.
    pub reg_name: String,
    pub description: String,
}

impl Identity {
    /// FastViewer.exe (2.0 released in 1.x's place) keeps 1.x's names, so the user's existing choices ("Always use
    /// this app", Default apps) keep working with no visit to Windows' Settings. Any other name (FastViewer2.exe
    /// during the beta) gets its own names, so 1.x's registration is never touched.
    pub fn for_exe(exe: &Path) -> Identity {
        let exe_key = exe.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "FastViewer2.exe".into());
        if exe_key.eq_ignore_ascii_case("FastViewer.exe") {
            Identity {
                display_name: "FastViewer".into(),
                exe: exe.to_path_buf(),
                exe_key,
                prog_id: "FastViewer.File".into(),
                reg_name: "FastViewer".into(),
                description: "A fast photo, video and music viewer".into(),
            }
        } else {
            Identity {
                display_name: "FastViewer 2.0".into(),
                exe: exe.to_path_buf(),
                exe_key,
                prog_id: "FastViewer2.File".into(),
                reg_name: "FastViewer2".into(),
                description: "A fast photo, video and music viewer".into(),
            }
        }
    }

    /// Tests only: made-up names that nothing else uses.
    pub fn test(exe: &Path) -> Identity {
        Identity {
            display_name: "FastViewer2 system test".into(),
            exe: exe.to_path_buf(),
            exe_key: exe.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
            prog_id: "FastViewer2SysTest.File".into(),
            reg_name: "FastViewer2SysTest".into(),
            description: "Test registration (made by fvsys; safe to delete)".into(),
        }
    }

    fn command(&self) -> String {
        format!("\"{}\" \"%1\"", self.exe.display())
    }
    fn icon(&self) -> String {
        format!("\"{}\",0", self.exe.display())
    }
    fn caps_path(&self) -> String {
        format!(r"Software\{}\Capabilities", self.reg_name)
    }
    fn book_path(&self) -> String {
        format!(r"Software\{}\Registration", self.reg_name)
    }
    fn app_path(&self) -> String {
        format!(r"Software\Classes\Applications\{}", self.exe_key)
    }
    fn prog_path(&self) -> String {
        format!(r"Software\Classes\{}", self.prog_id)
    }
}

/// FastViewer 2.0's file types (the same lists as FastViewer2\app\src\files.rs: 1.x's plus .avif).
#[derive(Debug, Clone)]
pub struct FileTypes {
    pub photos: Vec<String>,
    pub videos: Vec<String>,
    pub music: Vec<String>,
}

impl FileTypes {
    pub fn fastviewer() -> FileTypes {
        let dot = |l: &[&str]| l.iter().map(|e| format!(".{e}")).collect::<Vec<_>>();
        FileTypes {
            photos: dot(&["jpg", "jpeg", "jfif", "jpe", "png", "bmp", "gif", "tif", "tiff", "ico", "webp", "heic", "heif", "jxr", "wdp", "dng", "avif"]),
            videos: dot(&["mp4", "m4v", "mov", "wmv", "avi", "mkv", "3gp", "3g2", "mts", "m2ts", "ts", "mpg", "mpeg", "asf", "webm"]),
            music: dot(&["mp3", "m4a", "aac", "wav", "flac", "wma"]),
        }
    }
    pub fn all(&self) -> Vec<String> {
        self.photos.iter().chain(&self.videos).chain(&self.music).cloned().collect()
    }
}

#[derive(Debug, Clone, Default)]
pub struct RegisterReport {
    pub types: usize,
    /// Classes\<ext> keys that didn't exist before (only made-up types in practice).
    pub new_type_keys: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct UnregisterReport {
    pub removed: Vec<String>,
    /// Types whose default (the user's own choice in Windows) still names FastViewer: Windows will ask which app to
    /// use the next time such a file is opened. (A program may not change that choice; only the user can.)
    pub still_chosen: Vec<String>,
}

impl UnregisterReport {
    /// What to tell the user after "Remove from Open with".
    pub fn plain(&self, name: &str) -> String {
        if self.still_chosen.is_empty() {
            format!("{name} was removed from Open with and Default apps.")
        } else {
            format!(
                "{name} was removed from Open with and Default apps. Windows will ask which app to use the next time you open {} files.",
                list_words(&self.still_chosen)
            )
        }
    }
}

/// How many of a kind's types open with FastViewer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Share {
    All,
    Some(usize, usize),
    None,
}

#[derive(Debug, Clone)]
pub struct Status {
    /// Listed in Default apps (Capabilities + RegisteredApplications) under this identity.
    pub registered: bool,
    /// The exe our "open" command names (None when not registered).
    pub registered_exe: Option<PathBuf>,
    /// The registration names this very exe.
    pub points_here: bool,
    pub photos: Share,
    pub videos: Share,
    pub music: Share,
    /// Every type and the exe Windows opens it with (None: nothing / not an exe).
    pub per_type: Vec<(String, Option<PathBuf>)>,
    /// 1.x's test: .jpg, .png and .mp4 open with this exe. The welcome screen's offer shows while this is false.
    pub is_default_viewer: bool,
}

/// Adds FastViewer to "Open with" and Default apps for `types`. Safe to call again (it refreshes the paths).
pub fn register(id: &Identity, types: &FileTypes) -> Result<RegisterReport, SysError> {
    let all = types.all();
    let mut report = RegisterReport { types: all.len(), ..Default::default() };
    // What a previous registration made new stays recorded as made new.
    let mut made: Vec<String> = Key::open(HKEY_CURRENT_USER, &id.book_path(), false)
        .and_then(|k| k.get("NewTypeKeys"))
        .map(|s| s.split(';').filter(|x| !x.is_empty()).map(String::from).collect())
        .unwrap_or_default();

    let (app, _) = Key::create(HKEY_CURRENT_USER, &id.app_path())?;
    app.set("FriendlyAppName", &id.display_name)?;
    app.set("TypeOverlay", "")?;
    Key::create(HKEY_CURRENT_USER, &format!(r"{}\DefaultIcon", id.app_path()))?.0.set("", &id.icon())?;
    Key::create(HKEY_CURRENT_USER, &format!(r"{}\shell\open\command", id.app_path()))?.0.set("", &id.command())?;
    let (st, _) = Key::create(HKEY_CURRENT_USER, &format!(r"{}\SupportedTypes", id.app_path()))?;
    for e in &all {
        st.set(e, "")?;
    }

    let (prog, _) = Key::create(HKEY_CURRENT_USER, &id.prog_path())?;
    prog.set("", &id.display_name)?;
    prog.set("TypeOverlay", "")?;
    Key::create(HKEY_CURRENT_USER, &format!(r"{}\DefaultIcon", id.prog_path()))?.0.set("", &id.icon())?;
    Key::create(HKEY_CURRENT_USER, &format!(r"{}\shell\open\command", id.prog_path()))?.0.set("", &id.command())?;

    for e in &all {
        let ext_path = format!(r"Software\Classes\{e}");
        let existed = Key::exists(HKEY_CURRENT_USER, &ext_path);
        let (k, _) = Key::create(HKEY_CURRENT_USER, &format!(r"{ext_path}\OpenWithProgids"))?;
        k.set(&id.prog_id, "")?;
        if !existed && !made.contains(e) {
            made.push(e.clone());
            report.new_type_keys.push(e.clone());
        }
    }

    let (caps, _) = Key::create(HKEY_CURRENT_USER, &id.caps_path())?;
    caps.set("ApplicationName", &id.display_name)?;
    caps.set("ApplicationDescription", &id.description)?;
    caps.set("ApplicationIcon", &id.icon())?;
    let (fa, _) = Key::create(HKEY_CURRENT_USER, &format!(r"{}\FileAssociations", id.caps_path()))?;
    for e in &all {
        fa.set(e, &id.prog_id)?;
    }
    let (ra, _) = Key::create(HKEY_CURRENT_USER, r"Software\RegisteredApplications")?;
    ra.set(&id.reg_name, &id.caps_path())?;

    let (book, _) = Key::create(HKEY_CURRENT_USER, &id.book_path())?;
    book.set("Types", &all.join(";"))?;
    book.set("NewTypeKeys", &made.join(";"))?;
    book.set("Exe", &id.exe.to_string_lossy())?;
    book.set("When", &crate::util::local_stamp())?;
    notify();
    Ok(report)
}

/// Removes everything register() wrote for this identity (also 1.x-style OpenWithList entries for the same exe name).
pub fn unregister(id: &Identity, types: &FileTypes) -> Result<UnregisterReport, SysError> {
    let mut rep = UnregisterReport::default();
    let book = Key::open(HKEY_CURRENT_USER, &id.book_path(), false);
    let mut list: Vec<String> = book.as_ref().and_then(|k| k.get("Types")).map(|s| s.split(';').filter(|x| !x.is_empty()).map(String::from).collect()).unwrap_or_default();
    let made: Vec<String> = book.as_ref().and_then(|k| k.get("NewTypeKeys")).map(|s| s.split(';').filter(|x| !x.is_empty()).map(String::from).collect()).unwrap_or_default();
    drop(book);
    for e in types.all() {
        if !list.contains(&e) {
            list.push(e);
        }
    }

    for e in &list {
        if user_choice(e).is_some_and(|c| c.eq_ignore_ascii_case(&id.prog_id) || c.eq_ignore_ascii_case(&format!("Applications\\{}", id.exe_key))) {
            rep.still_chosen.push(e.clone());
        }
        let ext_path = format!(r"Software\Classes\{e}");
        if let Some(k) = Key::open(HKEY_CURRENT_USER, &format!(r"{ext_path}\OpenWithProgids"), true) {
            if k.has_value(&id.prog_id) {
                k.delete_value(&id.prog_id)?;
                rep.removed.push(format!(r"{e}\OpenWithProgids\{}", id.prog_id));
            }
        }
        let owl = format!(r"{ext_path}\OpenWithList\{}", id.exe_key);
        if Key::exists(HKEY_CURRENT_USER, &owl) {
            reg::delete_tree(HKEY_CURRENT_USER, &owl)?;
            rep.removed.push(format!(r"{e}\OpenWithList\{}", id.exe_key));
        }
        // Explorer's own memory of this type: our ProgId under OpenWithProgids, our exe in the "Open with" history
        // (OpenWithList: values a, b, c... = exe names, MRUList = their order). Only our entries go.
        let fe = format!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\{e}");
        if let Some(k) = Key::open(HKEY_CURRENT_USER, &format!(r"{fe}\OpenWithProgids"), true) {
            if k.has_value(&id.prog_id) {
                k.delete_value(&id.prog_id)?;
                rep.removed.push(format!(r"FileExts\{e}\OpenWithProgids\{}", id.prog_id));
            }
        }
        if let Some(k) = Key::open(HKEY_CURRENT_USER, &format!(r"{fe}\OpenWithList"), true) {
            let mut order = k.get("MRUList").unwrap_or_default();
            for n in k.value_names() {
                if n != "MRUList" && n.chars().count() == 1 && k.get(&n).is_some_and(|v| v.eq_ignore_ascii_case(&id.exe_key)) {
                    k.delete_value(&n)?;
                    order = order.replace(n.as_str(), "");
                    rep.removed.push(format!(r"FileExts\{e}\OpenWithList {n}={}", id.exe_key));
                    if k.has_value("MRUList") {
                        k.set("MRUList", &order)?;
                    }
                }
            }
        }
        if made.contains(e) {
            // Made by register(): remove what's left if nothing else lives there now (Windows makes empty
            // FileExts keys for a type as soon as it is asked about it).
            reg::delete_if_empty(HKEY_CURRENT_USER, &format!(r"{ext_path}\OpenWithProgids"));
            reg::delete_if_empty(HKEY_CURRENT_USER, &format!(r"{ext_path}\OpenWithList"));
            if reg::delete_if_empty(HKEY_CURRENT_USER, &ext_path) {
                rep.removed.push(ext_path.clone());
            }
            for sub in ["OpenWithProgids", "OpenWithList"] {
                reg::delete_if_empty(HKEY_CURRENT_USER, &format!(r"{fe}\{sub}"));
            }
            if reg::delete_if_empty(HKEY_CURRENT_USER, &fe) {
                rep.removed.push(format!(r"FileExts\{e}"));
            }
        }
    }
    for p in [id.app_path(), id.prog_path(), id.caps_path(), id.book_path()] {
        if Key::exists(HKEY_CURRENT_USER, &p) {
            reg::delete_tree(HKEY_CURRENT_USER, &p)?;
            rep.removed.push(p);
        }
    }
    if let Some(ra) = Key::open(HKEY_CURRENT_USER, r"Software\RegisteredApplications", true) {
        if ra.has_value(&id.reg_name) {
            ra.delete_value(&id.reg_name)?;
            rep.removed.push(format!(r"RegisteredApplications\{}", id.reg_name));
        }
    }
    if reg::delete_if_empty(HKEY_CURRENT_USER, &format!(r"Software\{}", id.reg_name)) {
        rep.removed.push(format!(r"Software\{}", id.reg_name));
    }
    notify();
    Ok(rep)
}

/// Where things stand (reads only).
pub fn status(id: &Identity, types: &FileTypes) -> Status {
    let registered = Key::exists(HKEY_CURRENT_USER, &id.caps_path())
        && Key::open(HKEY_CURRENT_USER, r"Software\RegisteredApplications", false).is_some_and(|k| k.has_value(&id.reg_name));
    let registered_exe = Key::open(HKEY_CURRENT_USER, &format!(r"{}\shell\open\command", id.prog_path()), false)
        .and_then(|k| k.get(""))
        .and_then(|c| exe_of_command(&c));
    let points_here = registered_exe.as_ref().is_some_and(|p| same_file(p, &id.exe));
    let mut per_type = Vec::new();
    let mut share = |list: &[String]| {
        let mut n = 0;
        for e in list {
            let opener = opens_with(e);
            if opener.as_ref().is_some_and(|p| same_file(p, &id.exe)) {
                n += 1;
            }
            per_type.push((e.clone(), opener));
        }
        if n == list.len() && n > 0 {
            Share::All
        } else if n == 0 {
            Share::None
        } else {
            Share::Some(n, list.len())
        }
    };
    let photos = share(&types.photos);
    let videos = share(&types.videos);
    let music = share(&types.music);
    let is_default_viewer = [".jpg", ".png", ".mp4"].iter().all(|e| opens_with(e).is_some_and(|p| same_file(&p, &id.exe)));
    Status { registered, registered_exe, points_here, photos, videos, music, per_type, is_default_viewer }
}

/// Start-up upkeep (cheap, call on a worker thread): if our registration names an exe that no longer exists (the
/// user moved FastViewer's folder), point it at this exe; give Windows' own "Open with > Always" entry for this exe
/// name TypeOverlay "" (1.x's HideThumbnailBadge). Returns what it changed.
pub fn repair(id: &Identity, types: &FileTypes) -> Result<Vec<String>, SysError> {
    let mut changed = Vec::new();
    let st = status(id, types);
    if st.registered {
        if let Some(old) = &st.registered_exe {
            if !same_file(old, &id.exe) && !old.exists() {
                register(id, types)?;
                changed.push(format!("moved: {} -> {}", old.display(), id.exe.display()));
            }
        }
    }
    if let Some(app) = Key::open(HKEY_CURRENT_USER, &id.app_path(), true) {
        let cmd = Key::open(HKEY_CURRENT_USER, &format!(r"{}\shell\open\command", id.app_path()), false).and_then(|k| k.get("")).and_then(|c| exe_of_command(&c));
        if cmd.is_some_and(|p| same_file(&p, &id.exe)) && !app.has_value("TypeOverlay") {
            app.set("TypeOverlay", "")?;
            notify();
            changed.push("TypeOverlay added".into());
        }
    }
    Ok(changed)
}

/// Which Windows page opens for "Make FastViewer my default viewer": on Windows 11 FastViewer's own page in
/// Default apps, on Windows 10 Default apps itself (it has no per-app link).
pub fn default_apps_link(id: &Identity) -> String {
    if windows_build() >= 22000 {
        format!("ms-settings:defaultapps?registeredAppUser={}", id.reg_name)
    } else {
        "ms-settings:defaultapps".into()
    }
}

/// The sentence shown with it.
pub fn default_apps_hint(id: &Identity) -> String {
    if windows_build() >= 22000 {
        format!("In Windows' Settings, set {} as the default for the file types you want.", id.display_name)
    } else {
        format!("In Windows' Default apps, click Photo viewer, Video player and Music player and pick {}.", id.display_name)
    }
}

/// Opens Windows' Default apps (see default_apps_link). The app calls register() first.
pub fn open_default_apps(id: &Identity) -> Result<(), SysError> {
    let op = wide("open");
    let link = wide(&default_apps_link(id));
    let r = unsafe { ShellExecuteW(std::ptr::null_mut(), op.as_ptr(), link.as_ptr(), std::ptr::null(), std::ptr::null(), SW_SHOWNORMAL) } as isize;
    if r > 32 { Ok(()) } else { Err(SysError::Other(format!("Windows didn't open Default apps ({r})"))) }
}

/// Tests only: makes a MADE-UP type (".fv2systest...") open with the test identity, the way a user's choice would,
/// so status() can be checked. Refuses any real type.
pub fn test_claim_type(id: &Identity, ext: &str) -> Result<(), SysError> {
    if !ext.starts_with(".fv2systest") || !id.reg_name.ends_with("SysTest") {
        return Err(SysError::Other("only made-up test types with the test identity".into()));
    }
    let (k, _) = Key::create(HKEY_CURRENT_USER, &format!(r"Software\Classes\{ext}"))?;
    k.set("", &id.prog_id)?;
    notify();
    Ok(())
}

/// Tests only: undoes test_claim_type (removes the default value it set).
pub fn test_unclaim_type(id: &Identity, ext: &str) -> Result<(), SysError> {
    if !ext.starts_with(".fv2systest") {
        return Err(SysError::Other("only made-up test types".into()));
    }
    if let Some(k) = Key::open(HKEY_CURRENT_USER, &format!(r"Software\Classes\{ext}"), true) {
        if k.get("").is_some_and(|v| v == id.prog_id) {
            k.delete_value("")?;
        }
    }
    Ok(())
}

// ---------------------------------------------------------------- reading what Windows does

/// The exe Windows opens a type with ("open" verb), None if none / not an exe.
pub fn opens_with(ext: &str) -> Option<PathBuf> {
    let e = wide(ext);
    let verb = wide("open");
    let mut buf = vec![0u16; 1024];
    let mut len = buf.len() as u32;
    let r = unsafe { AssocQueryStringW(ASSOCF_INIT_IGNOREUNKNOWN, ASSOCSTR_EXECUTABLE, e.as_ptr(), verb.as_ptr(), buf.as_mut_ptr(), &mut len) };
    if r != 0 {
        return None;
    }
    let s = from_wide(&buf);
    if s.is_empty() { None } else { Some(PathBuf::from(s)) }
}

/// The ProgId the user chose for a type in Windows (FileExts\<ext>\UserChoice), read only.
pub fn user_choice(ext: &str) -> Option<String> {
    Key::open(HKEY_CURRENT_USER, &format!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\{ext}\UserChoice"), false).and_then(|k| k.get("ProgId"))
}

/// Where 1.x's FastViewer.exe is, as its own "Open with" registration names it (1.x writes
/// Classes\Applications\FastViewer.exe and Classes\FastViewer.File with its full path; read only). None when 1.x was
/// never added to Open with, or the file is gone. (A 2.0 that already took 1.x's place has the same names.)
pub fn registered_fastviewer_exe() -> Option<PathBuf> {
    for k in [r"Software\Classes\Applications\FastViewer.exe\shell\open\command", r"Software\Classes\FastViewer.File\shell\open\command"] {
        if let Some(p) = Key::open(HKEY_CURRENT_USER, k, false).and_then(|k| k.get("")).and_then(|c| exe_of_command(&c)) {
            if p.is_file() && p.file_name().is_some_and(|n| n.eq_ignore_ascii_case("FastViewer.exe")) {
                return Some(p);
            }
        }
    }
    None
}

/// Every FastViewer.exe Windows itself remembers having opened files with (the shell's own list of app names,
/// MuiCache; read only), that is still there. For a 1.x that was never added to "Open with": it has no registration
/// of its own. (20 Dec 2026)
pub fn shell_known_fastviewer_exes() -> Vec<PathBuf> {
    let Some(k) = Key::open(HKEY_CURRENT_USER, r"Software\Classes\Local Settings\Software\Microsoft\Windows\Shell\MuiCache", false) else { return Vec::new() };
    let mut out: Vec<PathBuf> = Vec::new();
    for n in k.value_names() {
        if let Some(p) = n.strip_suffix(".FriendlyAppName") {
            let p = PathBuf::from(p);
            if p.file_name().is_some_and(|f| f.eq_ignore_ascii_case("FastViewer.exe")) && p.is_file() && !out.iter().any(|o| same_file(o, &p)) {
                out.push(p);
            }
        }
    }
    out
}

/// The exe in an open command: "\"C:\x\FastViewer.exe\" \"%1\"" -> C:\x\FastViewer.exe.
pub fn exe_of_command(c: &str) -> Option<PathBuf> {
    let c = c.trim();
    let p = if let Some(rest) = c.strip_prefix('"') { rest.split('"').next()? } else { c.split(' ').next()? };
    if p.is_empty() { None } else { Some(PathBuf::from(p)) }
}

pub fn same_file(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| crate::util::long_path(p).to_string_lossy().trim_end_matches('\\').to_ascii_lowercase();
    norm(a) == norm(b)
}

fn notify() {
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, std::ptr::null(), std::ptr::null()) };
}

/// Windows' build number (22000 and up = Windows 11), from the registry.
pub fn windows_build() -> u32 {
    Key::open(HKEY_LOCAL_MACHINE, r"SOFTWARE\Microsoft\Windows NT\CurrentVersion", false)
        .and_then(|k| k.get("CurrentBuildNumber"))
        .and_then(|b| b.trim().parse().ok())
        .unwrap_or(0)
}

/// ".jpg, .png and .mp4"
pub fn list_words(v: &[String]) -> String {
    match v.len() {
        0 => String::new(),
        1 => v[0].clone(),
        n if n <= 6 => format!("{} and {}", v[..n - 1].join(", "), v[n - 1]),
        n => format!("{} and {} more", v[..4].join(", "), n - 4),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn commands() {
        assert_eq!(exe_of_command("\"C:\\a b\\FastViewer.exe\" \"%1\"").unwrap(), PathBuf::from("C:\\a b\\FastViewer.exe"));
        assert_eq!(exe_of_command("C:\\x.exe %1").unwrap(), PathBuf::from("C:\\x.exe"));
    }
    #[test]
    fn names() {
        let a = Identity::for_exe(Path::new("C:\\x\\FastViewer.exe"));
        assert_eq!((a.prog_id.as_str(), a.reg_name.as_str()), ("FastViewer.File", "FastViewer"));
        let b = Identity::for_exe(Path::new("C:\\x\\FastViewer2.exe"));
        assert_eq!((b.prog_id.as_str(), b.reg_name.as_str(), b.display_name.as_str()), ("FastViewer2.File", "FastViewer2", "FastViewer 2.0"));
        assert_eq!(list_words(&[".jpg".into(), ".png".into(), ".mp4".into()]), ".jpg, .png and .mp4");
    }
}
