// The files of the open folder: which ones (Show filter, no hidden files, no subfolders), their order (like File
// Explorer, name, newest first, oldest first) and watching the folder for new, renamed and deleted files.
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use windows::Win32::{
    Foundation::*,
    Storage::FileSystem::*,
    Storage::EnhancedStorage::*,
    System::{Com::{StructuredStorage::*, *}, IO::*, Threading::*, Variant::*},
    UI::Shell::*,
};
use windows::core::*;

pub const PHOTO_EXTS: &[&str] = &["jpg", "jpeg", "jfif", "jpe", "png", "bmp", "gif", "tif", "tiff", "ico", "webp", "heic", "heif", "jxr", "wdp", "dng", "avif"];
pub const VIDEO_EXTS: &[&str] = &["mp4", "m4v", "mov", "wmv", "avi", "mkv", "3gp", "3g2", "mts", "m2ts", "ts", "mpg", "mpeg", "asf", "webm"];
pub const MUSIC_EXTS: &[&str] = &["mp3", "m4a", "aac", "wav", "flac", "wma"];

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Media {
    Photo,
    Video,
    Music,
}

/// Video files found to hold only sound (an .mp4 with no picture: voice memos, music downloads, a renamed .m4a):
/// shown and played as songs (audit item 6; it said "Can't play this file" while it played).
static SOUND_ONLY: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());
static ANY_SOUND_ONLY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// A video file turned out to hold no picture, only sound (from then on it counts as a song).
pub fn mark_sound_only(p: &Path) {
    let mut g = SOUND_ONLY.lock().unwrap();
    if !g.iter().any(|q| q == p) {
        if g.len() > 256 {
            g.remove(0);
        }
        g.push(p.to_path_buf());
    }
    ANY_SOUND_ONLY.store(true, std::sync::atomic::Ordering::Relaxed);
}

pub fn media_of(p: &Path) -> Option<Media> {
    let e = p.extension()?.to_string_lossy().to_ascii_lowercase();
    if PHOTO_EXTS.contains(&e.as_str()) {
        Some(Media::Photo)
    } else if VIDEO_EXTS.contains(&e.as_str()) {
        if ANY_SOUND_ONLY.load(std::sync::atomic::Ordering::Relaxed) && SOUND_ONLY.lock().unwrap().iter().any(|q| q == p) {
            return Some(Media::Music);
        }
        Some(Media::Video)
    } else if MUSIC_EXTS.contains(&e.as_str()) {
        Some(Media::Music)
    } else {
        None
    }
}

/// What an editor job left beside the user's files after a crash or power cut (READINESS S6), once per folder per
/// run, on a worker a moment after the folder opened:
/// - a half-made result (`.fvpart`, `.fvtrim.tmp`, `.fvturn.tmp`, `.fvcover.tmp`, `.fvsubs.tmp`, `.fvfix.tmp`,
///   `.fvcrop.tmp`, `.fvpng.tmp`, `.fvcopy.tmp`) older than a day is deleted: it is never the only copy of anything;
/// - an original kept while its file was being replaced (`.fvkeep`, `.fvturn.old`, `.fvcover.old`) is NEVER deleted:
///   when its file is missing it is put back under the file's name (the job died between its two moves).
/// `--sweep-old`: nothing is done (the test's control).
pub fn sweep_leftovers(dir: PathBuf) {
    if crate::util::flag("--sweep-old") {
        return;
    }
    static DONE: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());
    {
        let mut d = DONE.lock().unwrap();
        if d.contains(&dir) {
            return;
        }
        d.push(dir.clone());
    }
    let _ = std::thread::Builder::new().name("leftovers".into()).spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(if crate::util::arg("--test").is_some() { 300 } else { 5000 }));
        const HALF_MADE: &[&str] = &[".fvpart", ".fvtrim.tmp", ".fvturn.tmp", ".fvcover.tmp", ".fvsubs.tmp", ".fvfix.tmp", ".fvcrop.tmp", ".fvpng.tmp", ".fvcopy.tmp"];
        let Ok(rd) = std::fs::read_dir(&dir) else { return };
        for e in rd.flatten() {
            // (a name that isn't valid Unicode is left alone; the lower-case form is ASCII-only, so every byte keeps
            // its place: a letter like the Kelvin sign would otherwise shift the cut. Review 19 Dec.)
            let Some(name) = e.file_name().to_str().map(str::to_string) else { continue };
            let low = name.to_ascii_lowercase();
            let p = e.path();
            if HALF_MADE.iter().any(|s| low.ends_with(s)) {
                let old = e.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|a| a.as_secs() > 86_400);
                if old && std::fs::remove_file(&p).is_ok() {
                    crate::util::log(&format!("leftovers: deleted the half-made {name}"));
                }
                continue;
            }
            // "<file>.fvkeep", "<file>.fvkeep7", "<file>.fvturn.old", "<file>.fvcover.old"
            let base_len = if low.ends_with(".fvturn.old") || low.ends_with(".fvcover.old") {
                Some(name.len() - if low.ends_with(".fvturn.old") { 11 } else { 12 })
            } else {
                low.rfind(".fvkeep").filter(|&i| low[i + 7..].chars().all(|c| c.is_ascii_digit()))
            };
            let Some(n) = base_len.filter(|&n| n > 0) else { continue };
            let base = dir.join(&name[..n]);
            if base.exists() {
                continue;
            }
            // (no overwrite: if the file appeared meanwhile, nothing moves)
            match fvsystem::util::move_file(&p, &base, false) {
                Ok(()) => crate::util::log(&format!("leftovers: put {name} back as {}", &name[..n])),
                Err(code) => crate::util::log(&format!("leftovers: couldn't put {name} back (error {code})")),
            }
        }
    });
}

/// Settings > Viewing > Show: 0 everything, 1 photos and videos, 2 only photos, 3 only videos, 4 only music.
pub fn passes(p: &Path, show: u32) -> bool {
    // the editor's half-made files (phase 4b: "<name>.fvcrop.jpg" before it takes the file's place) are never listed
    let n = p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    if [".fvcrop.", ".fvtrim.", ".fvturn.", ".fvpart", ".fvkeep", ".fvpng."].iter().any(|t| n.contains(t)) {
        return false;
    }
    match (media_of(p), show) {
        (None, _) => false,
        (Some(_), 0) => true,
        (Some(m), 1) => m != Media::Music,
        (Some(m), 2) => m == Media::Photo,
        (Some(m), 3) => m == Media::Video,
        (Some(m), 4) => m == Media::Music,
        _ => true,
    }
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub path: PathBuf,
    pub modified: SystemTime,
    pub created: SystemTime,
    pub size: u64,
}

/// The catalog's words for `list`'s answer (its own are for the log).
pub fn order_key(used: &str) -> &'static str {
    match used {
        "newest first" => "order.newest",
        "oldest first" => "order.oldest",
        u if u.starts_with("File Explorer's own") => "order.explorerNewest",
        u if u.starts_with("File Explorer") => "order.explorer",
        _ => "order.name",
    }
}

/// Lists a folder (this folder only, no hidden or system files) through the Show filter, in the chosen order.
/// Returns the files and the order actually used ("Same as File Explorer" falls back to name if no Explorer window
/// shows this folder).
pub fn list(folder: &Path, show: u32, order: u32) -> (Vec<Entry>, &'static str) {
    let t0 = std::time::Instant::now();
    let mut v = Vec::new();
    if let Ok(rd) = std::fs::read_dir(folder) {
        for e in rd.flatten() {
            let Ok(m) = e.metadata() else { continue };
            let a = m.file_attributes();
            if m.is_dir() || a & (FILE_ATTRIBUTE_HIDDEN.0 | FILE_ATTRIBUTE_SYSTEM.0) != 0 {
                continue;
            }
            let path = e.path();
            if !passes(&path, show) {
                continue;
            }
            v.push(Entry { path, modified: m.modified().unwrap_or(SystemTime::UNIX_EPOCH), created: m.created().unwrap_or(SystemTime::UNIX_EPOCH), size: m.len() });
        }
    }
    // name order first (also the tie-break for every other order, like 1.x)
    v.sort_by_cached_key(|e| name_key(&name(&e.path)));
    let used = match order {
        2 => {
            v.sort_by(|a, b| b.modified.cmp(&a.modified));
            "newest first"
        }
        3 => {
            v.sort_by(|a, b| a.modified.cmp(&b.modified));
            "oldest first"
        }
        // "Like File Explorer": the order of an Explorer window on this folder; with none open (the welcome screen, a
        // recent file, a shortcut), the order Explorer last showed it in (13 Dec 2026, the user: a recent video from
        // the welcome screen came in name order, which in Downloads looks shuffled, instead of newest first); a
        // folder never seen open: Downloads as Explorer shows it at first (newest first), others by name (like 1.x)
        0 => match explorer_sort_now(folder) {
            Some(spec) => {
                remember_order(folder, &spec);
                apply_explorer(&mut v, &spec);
                "File Explorer"
            }
            None => match recall_order(folder) {
                Some(spec) => {
                    apply_explorer(&mut v, &spec);
                    "File Explorer, as it last showed this folder (no window on it now)"
                }
                None if is_downloads(folder) => {
                    apply_explorer(&mut v, &ExplorerSpec { sort: vec![(PKEY_DateModified, true)], group: None });
                    "File Explorer's own order for Downloads (newest first; no window on it now)"
                }
                None => "name (no File Explorer window on this folder)",
            },
        },
        _ => "name",
    };
    crate::util::log(&format!("files: {} in {} ({:.1} ms, order {used})", v.len(), folder.display(), t0.elapsed().as_secs_f64() * 1000.0));
    (v, used)
}

pub fn name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// A name of at most `max` characters, cut in the middle ("IMG_2026112...0001.jpg"): its start and its end
/// (number, extension) stay readable, and so does a message around it.
pub fn short_name(n: &str, max: usize) -> String {
    let c: Vec<char> = n.chars().collect();
    if c.len() <= max {
        return n.to_string();
    }
    let tail = (max - 1) * 2 / 5;
    let head = max - 1 - tail;
    let mut s: String = c[..head].iter().collect();
    s.push('\u{2026}');
    s.extend(&c[c.len() - tail..]);
    s
}

/// A name that may wrap anywhere it has to: a zero-width space after _ . - ) ] and inside unbroken runs (every 6
/// characters) (text wraps at whole words only; a SnapInsta name is one long word).
pub fn breakable(n: &str) -> String {
    let mut s = String::with_capacity(n.len() + 16);
    for (i, word) in n.split(' ').enumerate() {
        if i > 0 {
            s.push(' ');
        }
        // words up to 16 characters stay whole
        if word.chars().count() <= 16 {
            s.push_str(word);
            continue;
        }
        let mut run = 0;
        for ch in word.chars() {
            s.push(ch);
            if matches!(ch, '_' | '.' | '-' | ')' | ']' | '\\' | '/' | ',') {
                s.push('\u{200B}');
                run = 0;
            } else {
                run += 1;
                if run >= 6 {
                    s.push('\u{200B}');
                    run = 0;
                }
            }
        }
    }
    s
}

/// A name's place in File Explorer's name order ("2.jpg" before "10.jpg"), as bytes to compare. Windows' own compare
/// (StrCmpLogicalW) contradicts itself over names such as "12 m²" and "x²3", and a sort that notices stops the app
/// (code review, 21 Dec 2026); keys can't, and give the same order (the same on 60,000 pairs of the user's names).
pub fn name_key(s: &str) -> Vec<u8> {
    use windows::Win32::Globalization::{LCMAP_SORTKEY, LCMapStringEx, NORM_IGNORECASE, SORT_DIGITSASNUMBERS};
    let w: Vec<u16> = s.encode_utf16().collect();
    if w.is_empty() {
        return Vec::new();
    }
    let flags = LCMAP_SORTKEY | NORM_IGNORECASE.0 | SORT_DIGITSASNUMBERS.0;
    unsafe {
        // (for a sort key the sizes are bytes, but this wrapper passes the slice's own length: so one u16 for each byte)
        let n = LCMapStringEx(windows::core::PCWSTR::null(), flags, &w, None, None, None, LPARAM(0));
        let mut b = vec![0u16; n.max(0) as usize];
        if n <= 0 || LCMapStringEx(windows::core::PCWSTR::null(), flags, &w, Some(&mut b), None, None, LPARAM(0)) <= 0 {
            return s.to_lowercase().into_bytes();
        }
        let mut k: Vec<u8> = b.iter().flat_map(|x| x.to_le_bytes()).collect();
        k.truncate(n as usize);
        k
    }
}
/// File Explorer's name order for two names (`name_key`).
#[cfg(test)]
pub fn natural(a: &str, b: &str) -> std::cmp::Ordering {
    if crate::util::flag("--natural-old") || std::env::var_os("FV_NATURAL_OLD").is_some() {
        let (wa, wb) = (HSTRING::from(a), HSTRING::from(b));
        return unsafe { StrCmpLogicalW(&wa, &wb) }.cmp(&0);
    }
    name_key(a).cmp(&name_key(b))
}

/// A stable sort that takes any compare: one that contradicts itself (Windows' own, over the values of an Explorer
/// column) gives some order, where Rust's sort may stop the app.
fn sort_any(v: &mut Vec<usize>, cmp: &dyn Fn(usize, usize) -> std::cmp::Ordering) {
    if v.len() < 2 {
        return;
    }
    let mut b = v.split_off(v.len() / 2);
    sort_any(v, cmp);
    sort_any(&mut b, cmp);
    let a = std::mem::take(v);
    let (mut i, mut j) = (0, 0);
    while i < a.len() || j < b.len() {
        if j == b.len() || i < a.len() && cmp(a[i], b[j]) != std::cmp::Ordering::Greater {
            v.push(a[i]);
            i += 1;
        } else {
            v.push(b[j]);
            j += 1;
        }
    }
}

/// How an open File Explorer window shows a folder: sort columns (property, descending) and the group-by column.
#[derive(Debug, Clone)]
pub struct ExplorerSpec {
    pub sort: Vec<(PROPERTYKEY, bool)>,
    pub group: Option<(PROPERTYKEY, bool)>,
}

/// Explorer's answer for this folder now. Tests: `--explorer-sort none` (no window) or a spec as `remember_order`
/// writes it (an Explorer window sorted that way), never the user's real windows.
fn explorer_sort_now(folder: &Path) -> Option<ExplorerSpec> {
    match crate::util::arg("--explorer-sort") {
        Some(s) => spec_from(&s),
        None if crate::util::arg("--test").is_some() => None,
        None => explorer_sort(folder),
    }
}

/// Where the orders Explorer last showed are kept: next to the settings (a test's own file), never the user's for a
/// test without `--settings` (memory only then).
fn orders_path() -> Option<PathBuf> {
    if crate::util::arg("--test").is_some() && crate::util::arg("--settings").is_none() {
        return None;
    }
    crate::settings::path().parent().map(|d| d.join("orders.txt"))
}
static ORDERS_MEM: std::sync::Mutex<Vec<(String, String)>> = std::sync::Mutex::new(Vec::new());
const ORDERS_MAX: usize = 200;

fn spec_text(s: &ExplorerSpec) -> String {
    let k = |(p, d): &(PROPERTYKEY, bool)| format!("{:032x}/{}/{}", p.fmtid.to_u128(), p.pid, if *d { 1 } else { 0 });
    format!("{}|{}", s.group.as_ref().map(k).unwrap_or_default(), s.sort.iter().map(k).collect::<Vec<_>>().join(";"))
}
fn spec_from(t: &str) -> Option<ExplorerSpec> {
    let key = |x: &str| -> Option<(PROPERTYKEY, bool)> {
        let mut it = x.split('/');
        let g = u128::from_str_radix(it.next()?, 16).ok()?;
        let pid = it.next()?.parse::<u32>().ok()?;
        let d = it.next()? == "1";
        Some((PROPERTYKEY { fmtid: GUID::from_u128(g), pid }, d))
    };
    let (g, s) = t.split_once('|')?;
    let group = if g.is_empty() { None } else { Some(key(g)?) };
    let sort: Vec<(PROPERTYKEY, bool)> = s.split(';').filter(|x| !x.is_empty()).filter_map(key).collect();
    if sort.is_empty() && group.is_none() {
        return None;
    }
    Some(ExplorerSpec { sort, group })
}
fn orders_read() -> Option<Vec<(String, String)>> {
    let mut m = ORDERS_MEM.lock().unwrap();
    if m.is_empty() {
        // (held by another program for a moment is not empty: every remembered order went: code review, Q5)
        // (None: it can't be read now, so nothing may be written over it either)
        let b = match orders_path().map(|p| fvmigrate::lists::read_whole(&p)) {
            Some(Ok(b)) => b.unwrap_or_default(),
            Some(Err(_)) => return None,
            None => Vec::new(),
        };
        *m = String::from_utf8_lossy(&b).lines().filter_map(|l| l.split_once('\t')).map(|(a, b)| (a.to_string(), b.to_string())).collect();
    }
    Some(m.clone())
}
fn remember_order(folder: &Path, spec: &ExplorerSpec) {
    let key = folder.to_string_lossy().trim_end_matches('\\').to_lowercase();
    let text = spec_text(spec);
    let Some(mut l) = orders_read() else { return };
    if l.first().map(|(k, t)| *k == key && *t == text).unwrap_or(false) {
        return;
    }
    l.retain(|(k, _)| *k != key);
    l.insert(0, (key, text));
    l.truncate(ORDERS_MAX);
    *ORDERS_MEM.lock().unwrap() = l.clone();
    if let Some(p) = orders_path() {
        let body: String = l.iter().map(|(k, t)| format!("{k}\t{t}\n")).collect();
        let tmp = p.with_extension("txt.part");
        if std::fs::write(&tmp, body).is_ok() {
            let _ = std::fs::rename(&tmp, &p);
        }
    }
}
fn recall_order(folder: &Path) -> Option<ExplorerSpec> {
    let key = folder.to_string_lossy().trim_end_matches('\\').to_lowercase();
    orders_read()?.into_iter().find(|(k, _)| *k == key).and_then(|(_, t)| spec_from(&t))
}
/// The user's Downloads folder (tests: `--downloads <folder>`).
fn is_downloads(folder: &Path) -> bool {
    let d = match crate::util::arg("--downloads") {
        Some(d) => PathBuf::from(d),
        None if crate::util::arg("--test").is_some() => return false,
        None => unsafe {
            match SHGetKnownFolderPath(&FOLDERID_Downloads, KNOWN_FOLDER_FLAG(0), None) {
                Ok(p) => {
                    let s = p.to_string().unwrap_or_default();
                    windows::Win32::System::Com::CoTaskMemFree(Some(p.0 as _));
                    PathBuf::from(s)
                }
                Err(_) => return false,
            }
        },
    };
    let a = folder.to_string_lossy().trim_end_matches('\\').to_lowercase();
    let b = d.to_string_lossy().trim_end_matches('\\').to_lowercase();
    !b.is_empty() && a == b
}

/// Asks the File Explorer windows how this folder is sorted and grouped (None: no window shows it).
pub fn explorer_sort(folder: &Path) -> Option<ExplorerSpec> {
    unsafe {
        let wins: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_ALL).ok()?;
        let n = wins.Count().ok()?;
        let want = folder.to_string_lossy().trim_end_matches('\\').to_lowercase();
        for i in 0..n {
            let idx = VARIANT::from(i);
            let Ok(disp) = wins.Item(&idx) else { continue };
            let Ok(sp) = disp.cast::<windows::Win32::System::Com::IServiceProvider>() else { continue };
            let Ok(browser) = sp.QueryService::<IShellBrowser>(&SID_STopLevelBrowser) else { continue };
            let Ok(view) = browser.QueryActiveShellView() else { continue };
            let Ok(fv) = view.cast::<IFolderView2>() else { continue };
            let Ok(pf) = fv.GetFolder::<IPersistFolder2>() else { continue };
            let Ok(pidl) = pf.GetCurFolder() else { continue };
            let mut buf = [0u16; 260];
            let ok = SHGetPathFromIDListW(pidl, &mut buf).as_bool();
            CoTaskMemFree(Some(pidl as _));
            if !ok {
                continue;
            }
            let p = String::from_utf16_lossy(&buf[..buf.iter().position(|&c| c == 0).unwrap_or(0)]);
            if p.trim_end_matches('\\').to_lowercase() != want {
                continue;
            }
            let cnt = fv.GetSortColumnCount().unwrap_or(0).max(0) as usize;
            let mut cols = vec![SORTCOLUMN::default(); cnt];
            if cnt > 0 && fv.GetSortColumns(&mut cols).is_err() {
                cols.clear();
            }
            let sort: Vec<(PROPERTYKEY, bool)> = cols.iter().map(|c| (c.propkey, c.direction == SORT_DESCENDING)).collect();
            let mut gk = PROPERTYKEY::default();
            let mut asc = BOOL(1);
            let group = if fv.GetGroupBy(&mut gk, Some(&mut asc)).is_ok() && gk.fmtid != GUID::zeroed() {
                // Explorer orders the groups like the column it is sorted by, when that is the same property
                let desc = sort.first().filter(|s| s.0 == gk).map(|s| s.1).unwrap_or(!asc.as_bool());
                Some((gk, desc))
            } else {
                None
            };
            if sort.is_empty() && group.is_none() {
                return None;
            }
            return Some(ExplorerSpec { sort, group });
        }
        None
    }
}

/// Sorts by Explorer's columns. Name, date modified, date created, size and type come from the file system (fast);
/// any other column (date taken, rating, ...) is read through the shell for each file.
fn apply_explorer(v: &mut [Entry], spec: &ExplorerSpec) {
    let mut keys: Vec<(PROPERTYKEY, bool)> = Vec::new();
    if let Some(g) = spec.group {
        keys.push(g);
    }
    keys.extend(spec.sort.iter().copied());
    // values per file and key
    let vals: Vec<Vec<Val>> = v.iter().map(|e| keys.iter().map(|(k, _)| value(e, k)).collect()).collect();
    let mut idx: Vec<usize> = (0..v.len()).collect();
    sort_any(&mut idx, &|a, b| {
        for (j, (_, desc)) in keys.iter().enumerate() {
            let c = cmp_val(&vals[a][j], &vals[b][j]);
            let c = if *desc { c.reverse() } else { c };
            if c != std::cmp::Ordering::Equal {
                return c;
            }
        }
        a.cmp(&b)
    });
    let sorted: Vec<Entry> = idx.iter().map(|&i| v[i].clone()).collect();
    v.clone_from_slice(&sorted);
}

enum Val {
    /// `name_key` of the text.
    Text(Vec<u8>),
    Num(f64),
    Prop(PROPVARIANT),
    None,
}

fn secs(t: SystemTime) -> f64 {
    t.duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

fn value(e: &Entry, k: &PROPERTYKEY) -> Val {
    if *k == PKEY_ItemNameDisplay || *k == PKEY_FileName || *k == PKEY_ItemNameDisplayWithoutExtension {
        Val::Text(name_key(&name(&e.path)))
    } else if *k == PKEY_DateModified {
        Val::Num(secs(e.modified))
    } else if *k == PKEY_DateCreated {
        Val::Num(secs(e.created))
    } else if *k == PKEY_Size {
        Val::Num(e.size as f64)
    } else if *k == PKEY_ItemTypeText || *k == PKEY_ItemType {
        Val::Text(name_key(&e.path.extension().map(|x| x.to_string_lossy().to_lowercase()).unwrap_or_default()))
    } else {
        unsafe {
            let p = HSTRING::from(e.path.as_os_str());
            match SHCreateItemFromParsingName::<_, _, IShellItem2>(&p, None) {
                Ok(it) => match it.GetProperty(k) {
                    Ok(pv) => Val::Prop(pv),
                    Err(_) => Val::None,
                },
                Err(_) => Val::None,
            }
        }
    }
}

fn cmp_val(a: &Val, b: &Val) -> std::cmp::Ordering {
    use std::cmp::Ordering::*;
    match (a, b) {
        (Val::Text(x), Val::Text(y)) => x.cmp(y),
        (Val::Num(x), Val::Num(y)) => x.partial_cmp(y).unwrap_or(Equal),
        (Val::Prop(x), Val::Prop(y)) => unsafe { PropVariantCompareEx(x as *const _, y as *const _, PVCU_DEFAULT, PVCF_DEFAULT).cmp(&0) },
        (Val::None, Val::None) => Equal,
        // empty values last (like Explorer)
        (Val::None, _) => Greater,
        (_, Val::None) => Less,
        _ => Equal,
    }
}

/// Watches a folder (not its subfolders) for files added, removed or renamed; calls `changed` (debounced by the
/// caller) from its own thread. Dropping the handle stops it.
pub struct Watch {
    stop: HANDLE,
    deaf: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl Watch {
    /// It ended by itself (the folder was away): nothing is heard any more.
    pub fn is_deaf(&self) -> bool {
        self.deaf.load(std::sync::atomic::Ordering::Relaxed)
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        // (its thread ends by itself and closes the event: waiting for it held the window for as long as Windows
        // tried to reach a network folder that is gone; code review, 21 Dec 2026)
        unsafe {
            let _ = SetEvent(self.stop);
        }
    }
}

/// `names_only`: a big folder (1.x: 5000+ files) is watched for names only (files arriving, renamed, deleted),
/// not for every write (GAPS B23).
pub fn watch(folder: &Path, names_only: bool, changed: impl Fn() + Send + 'static) -> Option<Watch> {
    unsafe {
        let stop = CreateEventW(None, true, false, None).ok()?;
        let stop_raw = stop.0 as isize;
        let path = HSTRING::from(folder.as_os_str());
        let deaf = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let deaf2 = deaf.clone();
        let thread = std::thread::Builder::new()
            .name("watch".into())
            .spawn(move || {
                let stop = HANDLE(stop_raw as _);
                let Ok(dir) = CreateFileW(&path, FILE_LIST_DIRECTORY.0, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, None, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED, None) else {
                    // (kept until the handle is dropped: `Watch` still signals this event)
                    deaf.store(true, std::sync::atomic::Ordering::Relaxed);
                    WaitForSingleObject(stop, INFINITE);
                    let _ = CloseHandle(stop);
                    return;
                };
                let ev = CreateEventW(None, true, false, None).unwrap_or_default();
                let mut buf = vec![0u8; 16 * 1024];
                loop {
                    let mut ov = OVERLAPPED { hEvent: ev, ..Default::default() };
                    let ok = ReadDirectoryChangesW(
                        dir,
                        buf.as_mut_ptr() as _,
                        buf.len() as u32,
                        false,
                        if names_only { FILE_NOTIFY_CHANGE_FILE_NAME } else { FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_LAST_WRITE | FILE_NOTIFY_CHANGE_ATTRIBUTES },
                        None,
                        Some(&mut ov),
                        None,
                    );
                    if ok.is_err() {
                        deaf.store(true, std::sync::atomic::Ordering::Relaxed);
                        WaitForSingleObject(stop, INFINITE);
                        break;
                    }
                    let r = WaitForMultipleObjects(&[ev, stop], false, INFINITE);
                    if r != WAIT_OBJECT_0 {
                        let _ = CancelIoEx(dir, Some(&ov));
                        let mut n = 0;
                        let _ = GetOverlappedResult(dir, &ov, &mut n, true);
                        break;
                    }
                    let _ = ResetEvent(ev);
                    if WaitForSingleObject(stop, 0) == WAIT_OBJECT_0 {
                        break; // (left while this change came in: the window is told about its new folder only)
                    }
                    changed();
                }
                let _ = CloseHandle(ev);
                let _ = CloseHandle(dir);
                let _ = CloseHandle(stop);
            });
        if thread.is_err() {
            let _ = CloseHandle(stop);
            return None;
        }
        Some(Watch { stop, deaf: deaf2 })
    }
}

// ---------------------------------------------------------------- is it still there, without waiting

/// WM_APP_VIDEO code: a file on the network turned out to be there or gone (`there`): the recent list again.
pub const MSG_RECENT: usize = 23;

/// On a drive Windows answers about at once (a disk in this PC; not a network folder, which may be switched off and
/// then takes Windows ~25 s to give up on).
fn answers_at_once(p: &Path) -> bool {
    let s = p.to_string_lossy();
    let b = s.as_bytes();
    // (DRIVE_REMOTE = 4)
    b.len() >= 2 && b[1] == b':' && unsafe { windows::Win32::Storage::FileSystem::GetDriveTypeW(&HSTRING::from(format!("{}:\\", b[0] as char))) } != 4
}
/// What is known of files on the network: there or not (None = being asked), and since when.
type Asked = std::collections::HashMap<PathBuf, (Option<bool>, std::time::Instant)>;
static ASKED: std::sync::Mutex<Option<Asked>> = std::sync::Mutex::new(None);

/// Folders on the network, as far as known.
static FOLDERS: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());

/// Is it a folder? Asks only a disk of this PC; on the network it is what the thread of `there` found, till then a guess (a
/// name without an extension): the welcome screen waited ~25 s for a network folder that is switched off (code review, Q2).
pub fn is_folder(p: &Path) -> bool {
    if answers_at_once(p) {
        return p.is_dir();
    }
    match ASKED.lock().unwrap().as_ref().and_then(|m| m.get(p)).and_then(|a| a.0) {
        Some(true) => FOLDERS.lock().unwrap().iter().any(|f| f == p),
        _ => p.extension().is_none(),
    }
}

/// Asks on a thread of its own; the answer goes into `ASKED`, and to the window when it changed something.
fn ask_there(p: &Path, hwnd: isize) {
    let p = p.to_path_buf();
    let _ = std::thread::Builder::new().name("there".into()).spawn(move || {
        let guess = is_folder(&p);
        let what = p.metadata();
        let yes = what.is_ok();
        let folder = what.is_ok_and(|m| m.is_dir());
        {
            let mut l = FOLDERS.lock().unwrap();
            l.retain(|f| *f != p);
            if folder {
                l.push(p.clone());
            }
        }
        let was = ASKED.lock().unwrap().get_or_insert_default().insert(p, (Some(yes), std::time::Instant::now()));
        if hwnd != 0 && yes && guess != folder || hwnd != 0 && !yes && was.is_none_or(|w| w.0 != Some(false)) || hwnd != 0 && yes && was.is_some_and(|w| w.0 == Some(false)) {
            unsafe {
                let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(Some(HWND(hwnd as _)), crate::player::WM_APP_VIDEO, WPARAM(MSG_RECENT), LPARAM(0));
            }
        }
    });
}

/// Is the file or folder still there? Never waits for a network folder: it counts as there until a thread found it
/// gone; then the window hears MSG_RECENT. Asked again after 20 s (the last answer counts meanwhile).
pub fn there(p: &Path, hwnd: isize) -> bool {
    if answers_at_once(p) || crate::util::flag("--there-old") {
        return p.exists();
    }
    let mut g = ASKED.lock().unwrap();
    let m = g.get_or_insert_default();
    match m.get(p) {
        Some((None, _)) => true,
        Some((Some(x), t)) if t.elapsed().as_secs() < 20 => *x,
        old => {
            // (the old answer stays while it is asked again)
            let x = old.and_then(|o| o.0);
            m.insert(p.to_path_buf(), (x, std::time::Instant::now()));
            drop(g);
            ask_there(p, hwnd);
            x.unwrap_or(true)
        }
    }
}

/// The same with an answer: a network folder gets `ms` to give it, else the file counts as gone.
pub fn there_within(p: &Path, ms: u64) -> bool {
    if answers_at_once(p) {
        return p.exists();
    }
    let (tx, rx) = std::sync::mpsc::channel();
    let q = p.to_path_buf();
    let _ = std::thread::Builder::new().name("there".into()).spawn(move || tx.send(q.exists()));
    rx.recv_timeout(std::time::Duration::from_millis(ms)).unwrap_or(false)
}

// ---------------------------------------------------------------- recent files (1.x's recent.txt format)
/// A path as Windows' own "canonical" form gives it, back in the everyday form: `\\?\C:\a` -> `C:\a`, and a
/// network path `\\?\UNC\server\share\a` -> `\\server\share\a` (until 30 Nov 2026 only `\\?\` was cut off, which
/// left `UNC\server\share\a`: files on a network share did not open).
pub fn plain_path(p: &Path) -> PathBuf {
    let s = p.to_string_lossy();
    if let Some(r) = s.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{r}"))
    } else if let Some(r) = s.strip_prefix(r"\\?\") {
        PathBuf::from(r)
    } else {
        p.to_path_buf()
    }
}

/// The file as it is really written (capitals, long names), but by the way it was opened: on a mapped drive it stays
/// `Z:\..`, not Windows' final `\\server\share\..`: under that name neither the places and turns 1.x wrote nor File
/// Explorer's own order were found (second code review, J8). The same for a folder that is a link.
pub fn own_path(asked: &Path) -> PathBuf {
    let Ok(real) = std::fs::canonicalize(asked).map(|p| plain_path(&p)) else { return asked.to_path_buf() };
    let Ok(abs) = std::path::absolute(asked) else { return real };
    let mut buf = vec![0u16; 32768];
    let n = unsafe { windows::Win32::Storage::FileSystem::GetLongPathNameW(&HSTRING::from(abs.as_os_str()), Some(&mut buf)) } as usize;
    let long = if n > 0 && n < buf.len() { PathBuf::from(plain_path(Path::new(&String::from_utf16_lossy(&buf[..n])))) } else { return real };
    let same = |a: &std::ffi::OsStr, b: &std::ffi::OsStr| a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase();
    if same(long.as_os_str(), real.as_os_str()) {
        return real;
    }
    // (the folder's list gives the name with its own capitals)
    match (long.parent(), long.file_name(), real.file_name()) {
        // (a link to one file: the file itself, as before; a turn or a crop would put a file in the link's place)
        (Some(d), Some(a), Some(b)) if same(a, b) && !long.is_symlink() => d.join(b),
        _ => real,
    }
}

// One path per line, newest first, UTF-8 without BOM. Phase 5: 1.x's own %APPDATA%\FastViewer\recent.txt in place;
// `--recent <file>` for tests, other test runs keep the list in memory only.

static RECENT_MEM: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

fn recent_path() -> Option<PathBuf> {
    if let Some(p) = crate::util::arg("--recent") {
        return Some(PathBuf::from(p));
    }
    if crate::util::arg("--test").is_some() {
        return None;
    }
    Some(fvmigrate::lists::recent::file())
}

pub fn recent() -> Vec<String> {
    match recent_path() {
        Some(p) => std::fs::read(p).map(|b| recent_lines(&b)).unwrap_or_default(),
        None => RECENT_MEM.lock().unwrap().clone(),
    }
}

/// One change of the list at a time (in this window; the file is read again for each).
static RECENT_GATE: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Changes the list: read, changed, written back. A file that can't be read now (another program holds it) is never
/// taken for an empty list: after half a second nothing is written.
fn change_recent(f: impl FnOnce(&mut Vec<String>)) {
    let _g = RECENT_GATE.lock().unwrap();
    let mut l = match recent_path() {
        Some(p) => match fvmigrate::lists::read_whole(&p) {
            Ok(b) => recent_lines(&b.unwrap_or_default()),
            Err(e) => return crate::util::log(&format!("recent: couldn't read {}: {e}; left as it is", p.display())),
        },
        None => RECENT_MEM.lock().unwrap().clone(),
    };
    f(&mut l);
    write_recent(l);
}

/// recent.txt's lines, each read on its own (READINESS S8): a line that isn't UTF-8 (written in Windows' ANSI code
/// page, an "é" as one byte) is read in that code page instead of costing the whole list. `--recent-old`: the old
/// way (any bad byte = an empty list; the test's control).
fn recent_lines(b: &[u8]) -> Vec<String> {
    if crate::util::flag("--recent-old") {
        return std::str::from_utf8(b).map(|t| t.trim_start_matches('\u{feff}').lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect()).unwrap_or_default();
    }
    let b = b.strip_prefix(&[0xEF, 0xBB, 0xBF][..]).unwrap_or(b);
    b.split(|&c| c == b'\n')
        .map(|l| match std::str::from_utf8(l) {
            Ok(s) => s.trim().to_string(),
            Err(_) => ansi(l).trim().to_string(),
        })
        .filter(|l| !l.is_empty())
        .collect()
}

/// Bytes in Windows' ANSI code page (CP_ACP) as text.
fn ansi(b: &[u8]) -> String {
    use windows::Win32::Globalization::{CP_ACP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS, MultiByteToWideChar};
    unsafe {
        let n = MultiByteToWideChar(CP_ACP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), b, None);
        if n <= 0 {
            return String::from_utf8_lossy(b).into_owned();
        }
        let mut w = vec![0u16; n as usize];
        let got = MultiByteToWideChar(CP_ACP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), b, Some(&mut w));
        w.truncate(got.max(0) as usize);
        String::from_utf16_lossy(&w)
    }
}

fn write_recent(list: Vec<String>) {
    match recent_path() {
        Some(p) => {
            // (1.x keeps 20; through a temporary file, no BOM)
            let list: Vec<String> = list.into_iter().take(fvmigrate::lists::RECENT_KEPT).collect();
            if let Err(e) = fvmigrate::lists::recent::write_list(&p, &list) {
                crate::util::log(&format!("recent: couldn't write {}: {e}", p.display()));
            }
        }
        None => *RECENT_MEM.lock().unwrap() = list,
    }
}

/// A file or folder you opened goes to the top (written on a worker thread: opening is never slowed down).
pub fn remember_recent(p: &Path) {
    let s = p.to_string_lossy().into_owned();
    let _ = std::thread::Builder::new().name("recent".into()).spawn(move || {
        change_recent(|l| {
            l.retain(|x| !x.eq_ignore_ascii_case(&s));
            l.insert(0, s);
            l.truncate(30);
        });
    });
}

/// The welcome screen's "Clear recent".
pub fn clear_recent() {
    let _g = RECENT_GATE.lock().unwrap();
    write_recent(Vec::new());
}

/// The welcome screen's "Remove from Recent".
pub fn forget_recent(p: &Path) {
    let s = p.to_string_lossy().into_owned();
    change_recent(|l| l.retain(|x| !x.eq_ignore_ascii_case(&s)));
}

// ======================== Tests from the second code review (27 Dec 2026) ========================
#[cfg(test)]
mod s2_lists {
    use super::*;

    /// Q5
    #[test]
    fn q5_orders_survive_a_short_lock() {
        use std::os::windows::fs::OpenOptionsExt;
        let d = crate::settings::s2_lists::use_folder("q5");
        let f = d.join("orders.txt");
        let spec = format!("|{:032x}/10/0", 1u128);
        std::fs::write(&f, format!("c:\\a\t{spec}\nc:\\b\t{spec}\nc:\\c\t{spec}\n")).unwrap();
        ORDERS_MEM.lock().unwrap().clear();
        let s = spec_from(&spec).unwrap();
        let held = std::fs::OpenOptions::new().read(true).share_mode(0).open(&f).unwrap();
        remember_order(Path::new(r"C:\new1"), &s);
        drop(held);
        remember_order(Path::new(r"C:\new2"), &s);
        let t = std::fs::read_to_string(&f).unwrap();
        assert!(t.contains("c:\\a\t") && t.contains("c:\\c\t"), "{t}");
    }
}

