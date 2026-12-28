// Add-on downloads (phase 4c): 1.x's Addons.cs in Rust. An add-on is fetched once from its makers' own release pages
// when asked for (Settings > Videos and songs, or the first time a feature needs it), each part checked against the
// SHA-256 fingerprint built in here (1.x's, the same files), kept in 1.x's folder %LOCALAPPDATA%\FastViewer\<Id>
// (shared: 1.x and 2.0 use the same copy), "installed.txt" written last (1.x's rule: only then it counts). A whole
// zip / .tar.gz is unpacked for the wanted names only (no folders: nothing can land outside). Cancel or a failure
// leaves no ".part" behind. Tests: `--addons <root>` (a scratch root), `--addon-source <folder>` (local copies of the
// downloads, read slowly so the progress can be seen; their fingerprints are trusted, as 1.x's tests did).
use fvcaptions::AddonId;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

pub struct Part {
    /// One file inside a big remote zip, fetched by byte ranges (1.x's AddonPart.Entry: RIFE's 431 MB release zip gives
    /// only its four files); `size` and `sha256` are then the file's, `save` its place (may have a subfolder).
    pub entry: &'static str,
    pub url: &'static str,
    /// Whole zip / .tar.gz: the file names to take out (one * allowed), into the add-on's folder.
    pub unpack: &'static [&'static str],
    /// Where it goes inside the add-on's folder (a plain file), or the archive's name while it is fetched.
    pub save: &'static str,
    pub sha256: &'static str,
    pub size: u64,
}

pub struct Def {
    pub id: AddonId,
    pub name: &'static str,
    pub parts: &'static [Part],
}

pub const WHISPER: Def = Def {
    id: AddonId::Whisper,
    name: "Automatic captions (Whisper)",
    parts: &[
        Part { entry: "", url: "https://github.com/ggml-org/whisper.cpp/releases/download/b5454/whisper-bin-x64.zip", unpack: &["whisper-cli.exe", "*.dll"], save: "whisper.zip", sha256: "6ba69e3482d7826214f90a6a9c84ca07782aec1e1d0c6a7c30c994fd5d816ccb", size: 8928640 },
        Part { entry: "", url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/ggml-small-q5_1.bin", unpack: &[], save: "model.bin", sha256: "ae85e4a935d7a567bd102fe55afc16bb595bdb618e11b2fc7591bc08120411bb", size: 190085487 },
    ],
};
pub const WHISPER_LARGE: Def = Def {
    id: AddonId::WhisperLarge,
    name: "Better quality captions (large Whisper model)",
    parts: &[Part { entry: "", url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/ggml-large-v3-turbo-q5_0.bin", unpack: &[], save: "model.bin", sha256: "394221709cd5ad1f40c46e6031ca61bce88931e6e088c188294c6d5a55ffa7e2", size: 574041195 }],
};
pub const PARAKEET: Def = Def {
    id: AddonId::Parakeet,
    name: "Faster captions (Parakeet)",
    parts: &[
        // transcribe.cpp v0.4.2, Windows x64 (only the processor parts are taken out)
        Part { entry: "", url: "https://github.com/handy-computer/transcribe.cpp/releases/download/v0.4.2/transcribe-native-0.4.2-windows-x86_64-cpu-vulkan.tar.gz", unpack: &["transcribe.dll", "ggml.dll", "ggml-base.dll", "ggml-cpu-*.dll"], save: "transcribe.tar.gz", sha256: "6094102cf57b404b050707ceb258b12ce647b92e801b5d46077214e5b030c8aa", size: 18052817 },
        Part { entry: "", url: "https://huggingface.co/handy-computer/parakeet-tdt-0.6b-v3-gguf/resolve/d8d8c32cb2017c57e5307767343e97870f8a7f53/parakeet-tdt-0.6b-v3-Q8_0.gguf", unpack: &[], save: "model.gguf", sha256: "5859f77944efcd8eafa23a6350731960b2b55b2203df51f319665c807d802cc7", size: 739508576 },
    ],
};
pub const TRANSLATE: Def = Def {
    id: AddonId::Translate,
    name: "English translation (Hy-MT2)",
    parts: &[
        // llama.cpp release b12418, Windows x64 with Vulkan (the processor code is in it too)
        Part { entry: "", url: "https://github.com/ggml-org/llama.cpp/releases/download/b12418/llama-b12418-bin-win-vulkan-x64.zip", unpack: &["llama-server.exe", "llama-server-impl.dll", "llama.dll", "llama-common.dll", "mtmd.dll", "ggml*.dll", "libomp.dll", "LICENSE-LLVM-OpenMP"], save: "llama.zip", sha256: "528df34cddc38f257793b496fab0a19ad31ae8c1075cbfa0f1f99c51f36034a4", size: 38214060 },
        Part { entry: "", url: "https://huggingface.co/tencent/Hy-MT2-1.8B-GGUF/resolve/a0c709d9fac510f2c807aa3af52872340dc37a4a/Hy-MT2-1.8B-Q4_K_M.gguf", unpack: &[], save: "model.gguf", sha256: "dc5f44fcf1fa496ee7ad725982c0c8c553a4de00259b53af84c4b89fb0c06699", size: 1133080448 },
        Part { entry: "", url: "https://huggingface.co/tencent/Hy-MT2-1.8B-GGUF/resolve/a0c709d9fac510f2c807aa3af52872340dc37a4a/LICENSE.txt", unpack: &[], save: "LICENSE.txt", sha256: "a1d52d448f81c584a47c583e19dfab2d3851c7c84431b07baee093c1113ed114", size: 11639 },
    ],
};

/// 1.x's Smooth add-on, the same files and fingerprints (Tools.cs Smooth.Addon).
const RIFE_ZIP: &str = "https://github.com/nihui/rife-ncnn-vulkan/releases/download/20221029/rife-ncnn-vulkan-20221029-windows.zip";
pub const SMOOTH: Def = Def {
    id: AddonId::Smooth,
    name: "Smoother video (RIFE and FFmpeg)",
    parts: &[
        // RIFE for Windows by nihui (the 431 MB release holds every model: only these four files are fetched)
        Part { entry: "rife-ncnn-vulkan.exe", url: RIFE_ZIP, unpack: &[], save: "rife\\rife-ncnn-vulkan.exe", sha256: "4b970319db2814c82b15fceed8193151560a676a9eb63f20d4877be77b98f44f", size: 2201831 },
        Part { entry: "vcomp140.dll", url: RIFE_ZIP, unpack: &[], save: "rife\\vcomp140.dll", sha256: "54fe6b087528b33c2969143d811eb62f1bd49071d37de9db0745fc079764d698", size: 91040 },
        Part { entry: "rife-v4.6/flownet.bin", url: RIFE_ZIP, unpack: &[], save: "rife\\rife-v4.6\\flownet.bin", sha256: "f334ed2260149ce0188a6dcf049844e8b0cdd912e01cbcfb63553157d2508958", size: 9891608 },
        Part { entry: "rife-v4.6/flownet.param", url: RIFE_ZIP, unpack: &[], save: "rife\\rife-v4.6\\flownet.param", sha256: "28df14d57a225725ee5386f52eba422488450d37c9f40800ed4f62e8ba846692", size: 2461 },
        // FFmpeg, the "essentials" build by Gyan (linked from ffmpeg.org): only ffmpeg.exe (1.x needs it; 2.0 doesn't)
        Part { entry: "bin/ffmpeg.exe", url: "https://github.com/GyanD/codexffmpeg/releases/download/9.0.2/ffmpeg-9.0.2-essentials_build.zip", unpack: &[], save: "ffmpeg.exe", sha256: "3256173f3f8bffd7df12227c68adf68025edb1832273a9530688a7bb1ed8edec", size: 37386196 },
    ],
};

/// 1.34's Dictionary (Learn.cs): fvdict 1.1.0 and its data (Wiktionary through kaikki.org, Tatoeba, word frequencies),
/// an asset of FastViewer's own release. The zip's name is its edition (`AddonId::edition`).
pub const DICTIONARY: Def = Def {
    id: AddonId::Dictionary,
    name: "Word dictionary (Wiktionary)",
    parts: &[Part { entry: "", url: "https://github.com/real4tk/FastViewer/releases/download/v2.0.0-beta.5/fvdict-data-2.zip", unpack: &["fvdict.exe", "dict.db", "SOURCES.txt", "LICENSE.txt"], save: "fvdict.zip", sha256: "a5d703d7fefd5fadbb7a5d53c59f5327af54afeffe489fc0dc5e2e8977cdfb9c", size: 52681985 }],
};

pub fn def(id: AddonId) -> &'static Def {
    match id {
        AddonId::Smooth => &SMOOTH,
        AddonId::Whisper => &WHISPER,
        AddonId::WhisperLarge => &WHISPER_LARGE,
        AddonId::Parakeet => &PARAKEET,
        AddonId::Translate => &TRANSLATE,
        AddonId::Dictionary => &DICTIONARY,
    }
}

impl Def {
    pub fn size(&self) -> u64 {
        self.parts.iter().map(|p| p.size).sum()
    }
}

/// "190 MB" (1.x's Megabytes: whole megabytes, at least 1).
pub fn megabytes(bytes: u64) -> String {
    format!("{:.0} MB", (bytes as f64 / 1048576.0).round().max(1.0))
}

/// A download running on its own thread.
pub struct Download {
    pub id: AddonId,
    pub loaded: Arc<AtomicU64>,
    pub total: u64,
    cancel: Arc<AtomicBool>,
    /// None while running; Some(Ok) installed; Some(Err(message)) failed (message for the user; "" = cancelled).
    pub result: Arc<Mutex<Option<Result<(), String>>>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Download {
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
    pub fn finished(&self) -> Option<Result<(), String>> {
        self.result.lock().unwrap().clone()
    }
    /// The window closes: stop and wait (no ".part" left).
    pub fn stop_and_wait(mut self) {
        self.cancel();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

const CANCELLED: &str = "";

/// Starts fetching add-on `id` into `addons`' folder.
pub fn start(id: AddonId, addons: fvcaptions::Addons, source: Option<PathBuf>) -> Download {
    let d = def(id);
    let (loaded, cancel, result) = (Arc::new(AtomicU64::new(0)), Arc::new(AtomicBool::new(false)), Arc::new(Mutex::new(None)));
    let (l2, c2, r2) = (loaded.clone(), cancel.clone(), result.clone());
    let thread = std::thread::Builder::new()
        .name("add-on download".into())
        .spawn(move || {
            let dir = addons.dir(id);
            // (another window is fetching the same one: this one waits for it, and has it then too: they wrote through each
            // other: second code review, E1)
            let mine = Fetching::wait(&dir, &c2);
            let r = if mine.as_ref().is_some_and(|m| m.waited) && addons.installed(id) { Ok(()) } else if mine.is_none() { Err(CANCELLED.into()) } else { install(d, &dir, source.as_deref(), &l2, &c2) };
            let r = match r {
                Ok(()) if addons.installed(id) => Ok(()),
                Ok(()) => Err(fvlang::t("addon.badFileMissing").to_string()),
                Err(e) => {
                    if mine.is_some() {
                        tidy(&dir);
                    }
                    Err(e)
                }
            };
            crate::util::log(&format!("add-on {}: {}", id.folder(), match &r {
                Ok(()) => "installed".to_string(),
                Err(e) if e == CANCELLED => "cancelled".to_string(),
                Err(e) => format!("failed: {e}"),
            }));
            *r2.lock().unwrap() = Some(r);
        })
        .expect("thread");
    Download { id, loaded, total: d.size(), cancel, result, thread: Some(thread) }
}

/// What is being fetched now, in any window: an add-on's folder, or one part's file.
static FETCHING: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
struct Fetching {
    path: PathBuf,
    /// Someone else was at it first.
    waited: bool,
}
impl Fetching {
    /// None = cancelled while waiting.
    fn wait(path: &Path, cancel: &AtomicBool) -> Option<Fetching> {
        let mut waited = false;
        loop {
            {
                let mut l = FETCHING.lock().unwrap();
                if !l.iter().any(|p| p == path) {
                    l.push(path.to_path_buf());
                    return Some(Fetching { path: path.to_path_buf(), waited });
                }
            }
            waited = true;
            if cancel.load(Ordering::Relaxed) {
                return None;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    }
}
impl Drop for Fetching {
    fn drop(&mut self) {
        FETCHING.lock().unwrap().retain(|p| *p != self.path);
    }
}

/// No ".part" stays after a cancel or a failure.
fn tidy(dir: &Path) {
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            if e.path().extension().is_some_and(|x| x == "part") {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
}

fn install(d: &Def, dir: &Path, source: Option<&Path>, loaded: &AtomicU64, cancel: &AtomicBool) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| fvlang::tf("addon.couldntDownload", &[("e", &e.to_string())]))?;
    let _ = std::fs::remove_file(dir.join("installed.txt"));
    let mut before = 0u64;
    for part in d.parts {
        let mut last = None;
        for attempt in 0..3 {
            match fetch(part, dir, source, &|n| loaded.store(before + n.min(part.size), Ordering::Relaxed), cancel) {
                Ok(()) => {
                    last = None;
                    break;
                }
                Err(Fail::Cancelled) => return Err(CANCELLED.into()),
                Err(Fail::Bad(why)) => return Err(fvlang::tf("addon.bad", &[("why", &why.to_string())])), // won't get better by asking again
                // the server answered: the internet is fine, and a file it doesn't have won't come by asking again
                Err(Fail::Server(code)) if matches!(code, 404 | 410) => {
                    let host = part.url.split('/').nth(2).unwrap_or("");
                    let (code, file) = (code.to_string(), part.url.rsplit('/').next().unwrap_or(part.save));
                    if !part.entry.is_empty() {
                        return Err(fvlang::tf("addon.gone", &[("host", host), ("code", &code)]));
                    }
                    let exe = std::env::current_exe().ok().and_then(|e| e.file_name().map(|n| n.to_string_lossy().into_owned())).unwrap_or_else(|| "FastViewer.exe".into());
                    return Err(fvlang::tf("addon.goneCopy", &[("host", host), ("code", &code), ("file", file), ("exe", &exe)]));
                }
                Err(Fail::Server(code)) => {
                    last = Some(fvlang::tf("addon.serverSaid", &[("code", &code.to_string())]));
                    if attempt < 2 {
                        std::thread::sleep(std::time::Duration::from_millis(800));
                    }
                }
                // (once more: another program may hold the file for a moment)
                Err(Fail::Disk(why)) => {
                    last = Some(fvlang::tf("toast.cantSave", &[("why", &why)]));
                    if attempt < 2 {
                        std::thread::sleep(std::time::Duration::from_millis(800));
                    }
                }
                Err(Fail::Net(why)) => {
                    last = Some(fvlang::tf("addon.noNet", &[("why", &why)]));
                    if attempt < 2 {
                        std::thread::sleep(std::time::Duration::from_millis(800));
                    }
                }
            }
        }
        if let Some(why) = last {
            return Err(why);
        }
        before += part.size;
        loaded.store(before, Ordering::Relaxed);
    }
    for n in d.id.needs() {
        if !dir.join(n).is_file() {
            return Err(fvlang::tf("addon.badFileMissingN", &[("n", &n.to_string())]));
        }
    }
    let now = crate::util::stamp()[..10].to_string();
    let mut txt = format!("{} for FastViewer, downloaded {now}\r\n", d.name);
    for p in d.parts {
        txt.push_str(p.url);
        txt.push_str("\r\n");
    }
    std::fs::write(dir.join("installed.txt"), txt).map_err(|e| fvlang::tf("addon.couldntDownload", &[("e", &e.to_string())]))
}

enum Fail {
    Cancelled,
    /// The wrong contents: not asked again.
    Bad(String),
    /// The network: asked up to 3 times.
    Net(String),
    /// Writing here failed (the disk is full, a folder that can't be written): the internet isn't to blame.
    Disk(String),
    /// The server's answer (not 200).
    Server(u32),
}

fn disk(e: std::io::Error) -> Fail {
    // (`--disk-net-old`: told as "check the internet connection"; 22 Dec 2026)
    if crate::util::flag("--disk-net-old") { Fail::Net(e.to_string()) } else { Fail::Disk(e.to_string()) }
}

/// A copy of the part someone already has (1.34's rule: fetched from the release page by hand, or a version not
/// published yet): next to FastViewer's exe, or in Downloads. Only a file with its name and exact size, and it is
/// checked against the fingerprint like a download. Tests: only `--downloads <folder>`.
fn local_copy(part: &Part) -> Option<PathBuf> {
    let name = part.url.rsplit('/').next()?;
    let test = crate::util::arg("--test").is_some() || crate::shell::sandbox();
    let places = match crate::util::arg("--downloads") {
        Some(d) => vec![PathBuf::from(d)],
        None if test => Vec::new(),
        None => vec![std::env::current_exe().ok()?.parent()?.to_path_buf(), crate::shell::downloads()],
    };
    places.into_iter().filter(|d| !d.as_os_str().is_empty()).map(|d| d.join(name)).find(|f| std::fs::metadata(f).is_ok_and(|m| m.is_file() && m.len() == part.size))
}

fn fetch(part: &Part, dir: &Path, source: Option<&Path>, progress: &dyn Fn(u64), cancel: &AtomicBool) -> Result<(), Fail> {
    let local = if source.is_none() && part.entry.is_empty() { local_copy(part) } else { None };
    // a sandboxed test downloads nothing (the user's add-on folder is theirs), but from a server on this PC
    let own_server = crate::util::arg("--addon-url").is_some_and(|u| u.starts_with("http://127.0.0.1:"));
    if crate::shell::sandbox() && source.is_none() && local.is_none() && !own_server {
        crate::util::log(&format!("sandbox: download {} (a test: not done)", part.url));
        return Err(Fail::Net("no downloads in this test".into()));
    }
    if !part.entry.is_empty() {
        return fetch_entry(part, dir, source, progress, cancel);
    }
    if let Some(f) = &local {
        crate::util::log(&format!("add-on part {}: using the copy at {}", part.save, f.display()));
        match fetch_whole(part, dir, Some(f), false, progress, cancel) {
            Err(Fail::Bad(e)) => crate::util::log(&format!("add-on part {}: that copy isn't the right file ({e}); downloading", part.save)),
            r => return r,
        }
    }
    match source {
        Some(src) => {
            let f = src.join(part.url.rsplit('/').next().unwrap_or(part.save));
            fetch_whole(part, dir, Some(&f), true, progress, cancel)
        }
        None => fetch_whole(part, dir, None, false, progress, cancel),
    }
}

/// A whole file, from `file` or (None) the internet. `test`: read slowly, its contents trusted.
fn fetch_whole(part: &Part, dir: &Path, file: Option<&Path>, test: bool, progress: &dyn Fn(u64), cancel: &AtomicBool) -> Result<(), Fail> {
    let target = dir.join(part.save);
    let temp = dir.join(format!("{}.part", part.save));
    let _mine = Fetching::wait(&temp, cancel).ok_or(Fail::Cancelled)?;
    let hash = {
        let mut out = std::fs::File::create(&temp).map_err(disk)?;
        let mut sha = Sha256::new().map_err(Fail::Net)?;
        let mut done = 0u64;
        let mut sink = |buf: &[u8]| -> Result<(), Fail> {
            if cancel.load(Ordering::Relaxed) {
                return Err(Fail::Cancelled);
            }
            sha.update(buf).map_err(Fail::Net)?;
            out.write_all(buf).map_err(disk)?;
            done += buf.len() as u64;
            progress(done);
            Ok(())
        };
        match file {
            Some(file) => {
                let mut f = std::fs::File::open(file).map_err(|e| Fail::Bad(format!("{}: {e}", file.display())))?;
                let mut buf = vec![0u8; 1 << 18];
                loop {
                    let n = f.read(&mut buf).map_err(|e| Fail::Net(e.to_string()))?;
                    if n == 0 {
                        break;
                    }
                    sink(&buf[..n])?;
                    // (tests) slowly enough for the progress to be seen moving (1.x's Slice)
                    if test {
                        std::thread::sleep(std::time::Duration::from_millis(40));
                    }
                }
            }
            None => http_get(&crate::util::arg("--addon-url").unwrap_or_else(|| part.url.into()), None, &mut sink, cancel)?,
        }
        drop(out);
        sha.finish().map_err(Fail::Net)?
    };
    crate::util::log(&format!("add-on part {}: sha256 {hash}", part.save));
    if !test && !hash.eq_ignore_ascii_case(part.sha256) {
        let _ = std::fs::remove_file(&temp);
        return Err(Fail::Bad(fvlang::t("addon.r.notExpected").into()));
    }
    if part.unpack.is_empty() {
        let _ = std::fs::remove_file(&target);
        return std::fs::rename(&temp, &target).map_err(disk);
    }
    let data = std::fs::read(&temp).map_err(|e| Fail::Net(e.to_string()))?;
    let r = if part.url.to_ascii_lowercase().ends_with(".tar.gz") { untar_gz(&data, dir, part.unpack) } else { unzip(&data, dir, part.unpack) };
    let _ = std::fs::remove_file(&temp);
    r
}

/// Bytes of the part's zip: `range` as in an HTTP Range header after "bytes=" ("a-b", or "-n" for the last n).
fn zip_bytes(part: &Part, source: Option<&Path>, range: &str, cancel: &AtomicBool, progress: &mut dyn FnMut(u64)) -> Result<Vec<u8>, Fail> {
    let mut out = Vec::new();
    match source {
        Some(src) => {
            use std::io::{Seek, SeekFrom};
            let name = part.url.rsplit('/').next().unwrap_or(part.save);
            let local = src.join(name);
            let mut f = std::fs::File::open(&local).map_err(|_| Fail::Bad(format!("test source missing: {}", local.display())))?;
            let len = f.metadata().map_err(|e| Fail::Net(e.to_string()))?.len();
            let (a, b) = match range.strip_prefix('-') {
                Some(n) => (len.saturating_sub(n.parse().unwrap_or(0)), len - 1),
                None => {
                    let (a, b) = range.split_once('-').unwrap_or(("0", "0"));
                    (a.parse().unwrap_or(0), b.parse::<u64>().unwrap_or(0).min(len.saturating_sub(1)))
                }
            };
            f.seek(SeekFrom::Start(a)).map_err(|e| Fail::Net(e.to_string()))?;
            let mut left = (b + 1).saturating_sub(a);
            let mut buf = vec![0u8; 1 << 18];
            while left > 0 {
                if cancel.load(Ordering::Relaxed) {
                    return Err(Fail::Cancelled);
                }
                let n = f.read(&mut buf[..left.min(1 << 18) as usize]).map_err(|e| Fail::Net(e.to_string()))?;
                if n == 0 {
                    break;
                }
                out.extend_from_slice(&buf[..n]);
                left -= n as u64;
                progress(out.len() as u64);
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
        }
        None => http_get(part.url, Some(range), &mut |b: &[u8]| {
            out.extend_from_slice(b);
            progress(out.len() as u64);
            Ok(())
        }, cancel)?,
    }
    Ok(out)
}

/// One file out of a remote zip, by byte ranges (1.x's Addons.FetchEntry): the zip's end record and list, the file's
/// local header, then only its packed bytes; unpacked, checked against its fingerprint, saved as `part.save`.
fn fetch_entry(part: &Part, dir: &Path, source: Option<&Path>, progress: &dyn Fn(u64), cancel: &AtomicBool) -> Result<(), Fail> {
    let bad = |s: &str| Fail::Bad(s.to_string());
    let mut none = |_: u64| {};
    let tail = zip_bytes(part, source, "-65557", cancel, &mut none)?;
    if tail.len() < 22 {
        return Err(bad(fvlang::t("addon.r.notZip")));
    }
    let end = (0..=tail.len() - 22).rev().find(|&i| tail[i..i + 4] == [0x50, 0x4B, 5, 6]).ok_or_else(|| bad(fvlang::t("addon.r.notZip")))?;
    let (list_size, list_at) = (u32le(&tail, end + 12) as u64, u32le(&tail, end + 16) as u64);
    // (an empty list, or one past a few MB, isn't the release zip we know: no range math on it; phase 5 review)
    if list_at == 0xFFFF_FFFF || list_size == 0 || list_size > 8 << 20 {
        return Err(bad(fvlang::t("addon.r.zipKind")));
    }
    // where the tail starts in the zip: the list ends where the end record begins
    let tail_at = (list_at + list_size).checked_sub(end as u64).ok_or_else(|| bad(fvlang::t("addon.r.zipKind")))?;
    let list = if list_at >= tail_at {
        tail[(list_at - tail_at) as usize..end].to_vec()
    } else {
        zip_bytes(part, source, &format!("{}-{}", list_at, list_at + list_size - 1), cancel, &mut none)?
    };
    let want = part.entry.to_ascii_lowercase();
    let mut p = 0usize;
    let mut found = None;
    while p + 46 <= list.len() && u32le(&list, p) == 0x0201_4B50 {
        let name_len = u16le(&list, p + 28);
        if p + 46 + name_len > list.len() {
            break;
        }
        let name = String::from_utf8_lossy(&list[p + 46..p + 46 + name_len]).replace('\\', "/").to_ascii_lowercase();
        if name == want || name.ends_with(&format!("/{want}")) {
            found = Some((u16le(&list, p + 10), u32le(&list, p + 20) as u64, u32le(&list, p + 24) as u64, u32le(&list, p + 42) as u64));
            break;
        }
        p += 46 + name_len + u16le(&list, p + 30) + u16le(&list, p + 32);
    }
    let Some((method, packed, plain_size, at)) = found else {
        return Err(bad(&fvlang::tf("addon.badFileMissingN", &[("n", &part.entry.to_string())])));
    };
    let head = zip_bytes(part, source, &format!("{}-{}", at, at + 29), cancel, &mut none)?;
    if head.len() < 30 || u32le(&head, 0) != 0x0403_4B50 {
        return Err(bad(fvlang::t("addon.r.damaged")));
    }
    let data_at = at + 30 + u16le(&head, 26) as u64 + u16le(&head, 28) as u64;
    let raw = if packed == 0 {
        Vec::new()
    } else {
        let scale = part.size as f64 / packed.max(1) as f64;
        zip_bytes(part, source, &format!("{}-{}", data_at, data_at + packed - 1), cancel, &mut |n| progress((n as f64 * scale) as u64))?
    };
    if raw.len() as u64 != packed {
        return Err(Fail::Net(fvlang::t("addon.r.cutOff").into()));
    }
    let plain = match method {
        0 => raw,
        8 => miniz_oxide::inflate::decompress_to_vec(&raw).map_err(|_| bad(fvlang::t("addon.r.damaged")))?,
        _ => return Err(bad(fvlang::t("addon.r.packed"))),
    };
    let mut sha = Sha256::new().map_err(Fail::Net)?;
    sha.update(&plain).map_err(Fail::Net)?;
    let hash = sha.finish().map_err(Fail::Net)?;
    crate::util::log(&format!("add-on part {}: {} bytes, sha256 {hash}", part.save, plain.len()));
    if source.is_none() && (!hash.eq_ignore_ascii_case(part.sha256) || plain.len() as u64 != plain_size) {
        return Err(bad(fvlang::t("addon.r.notExpected")));
    }
    let target = dir.join(part.save);
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent).map_err(disk)?;
    }
    let temp = target.with_extension("part");
    std::fs::write(&temp, &plain).map_err(disk)?;
    let _ = std::fs::remove_file(&target);
    std::fs::rename(&temp, &target).map_err(disk)?;
    progress(part.size);
    Ok(())
}

/// One * anywhere ("*.dll", "ggml*.dll"), any case (1.x's Like).
fn like(name: &str, pattern: &str) -> bool {
    let (n, p) = (name.to_ascii_lowercase(), pattern.to_ascii_lowercase());
    match p.find('*') {
        None => n == p,
        Some(s) => {
            let (head, tail) = (&p[..s], &p[s + 1..]);
            n.len() >= head.len() + tail.len() && n.starts_with(head) && n.ends_with(tail)
        }
    }
}

fn u16le(b: &[u8], i: usize) -> usize {
    u16::from_le_bytes([b[i], b[i + 1]]) as usize
}
fn u32le(b: &[u8], i: usize) -> usize {
    u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]) as usize
}

/// The wanted entries of a whole zip, by their own name (no folders), into `dir`.
fn unzip(z: &[u8], dir: &Path, wanted: &[&str]) -> Result<(), Fail> {
    let bad = |s: &str| Fail::Bad(s.to_string());
    if z.len() < 22 {
        return Err(bad(fvlang::t("addon.r.notZip")));
    }
    let end = (0..=z.len() - 22).rev().take(65557).find(|&i| z[i..i + 4] == [0x50, 0x4B, 5, 6]).ok_or_else(|| bad(fvlang::t("addon.r.notZip")))?;
    let (list_size, list_at) = (u32le(z, end + 12), u32le(z, end + 16));
    if list_at == 0xFFFF_FFFF || list_at + list_size > z.len() {
        return Err(bad(fvlang::t("addon.r.zipKind")));
    }
    let mut p = list_at;
    while p + 46 <= list_at + list_size && u32le(z, p) == 0x0201_4B50 {
        let method = u16le(z, p + 10);
        let packed = u32le(z, p + 20);
        let name_len = u16le(z, p + 28);
        let at = u32le(z, p + 42);
        let Some(raw) = z.get(p + 46..p + 46 + name_len) else { break };
        let name = String::from_utf8_lossy(raw).into_owned();
        p += 46 + name_len + u16le(z, p + 30) + u16le(z, p + 32);
        let file = name.replace('\\', "/").rsplit('/').next().unwrap_or("").to_string();
        if file.is_empty() || !wanted.iter().any(|w| like(&file, w)) {
            continue;
        }
        if at + 30 > z.len() {
            return Err(bad(fvlang::t("addon.r.cutOff")));
        }
        let data_at = at + 30 + u16le(z, at + 26) + u16le(z, at + 28);
        if data_at + packed > z.len() {
            return Err(bad(fvlang::t("addon.r.cutOff")));
        }
        let raw = &z[data_at..data_at + packed];
        let plain = match method {
            0 => raw.to_vec(),
            8 => miniz_oxide::inflate::decompress_to_vec(raw).map_err(|_| bad(fvlang::t("addon.r.damaged")))?,
            _ => return Err(bad(fvlang::t("addon.r.packed"))),
        };
        std::fs::write(dir.join(&file), plain).map_err(disk)?;
    }
    Ok(())
}

/// A .tar.gz: the regular files whose own name matches, into `dir` (1.x's UntarGz).
fn untar_gz(gz: &[u8], dir: &Path, wanted: &[&str]) -> Result<(), Fail> {
    let bad = |s: &str| Fail::Bad(s.to_string());
    // the gzip header (RFC 1952): 10 bytes, then the optional parts its flags say are there
    if gz.len() < 18 || gz[0] != 0x1F || gz[1] != 0x8B || gz[2] != 8 {
        return Err(bad(fvlang::t("addon.r.notTar")));
    }
    let flg = gz[3];
    let mut i = 10;
    if flg & 4 != 0 {
        i += 2 + u16le(gz, i);
    }
    for bit in [8u8, 16] {
        if flg & bit != 0 {
            while i < gz.len() && gz[i] != 0 {
                i += 1;
            }
            i += 1;
        }
    }
    if flg & 2 != 0 {
        i += 2;
    }
    if i >= gz.len() {
        return Err(bad(fvlang::t("addon.r.cutOff")));
    }
    let tar = miniz_oxide::inflate::decompress_to_vec(&gz[i..]).map_err(|_| bad(fvlang::t("addon.r.damaged")))?;
    let mut p = 0usize;
    while p + 512 <= tar.len() {
        let h = &tar[p..p + 512];
        if h.iter().all(|&b| b == 0) {
            break;
        }
        let cstr = |b: &[u8]| String::from_utf8_lossy(b.split(|&c| c == 0).next().unwrap_or(&[])).into_owned();
        let mut name = cstr(&h[0..100]);
        let prefix = cstr(&h[345..500]);
        if !prefix.is_empty() {
            name = format!("{prefix}/{name}");
        }
        let octal = cstr(&h[124..136]);
        let size = usize::from_str_radix(octal.trim(), 8).unwrap_or(0);
        let kind = h[156];
        let file = name.replace('\\', "/").rsplit('/').next().unwrap_or("").to_string();
        let data = p + 512;
        if data + size > tar.len() {
            return Err(bad(fvlang::t("addon.r.cutOff")));
        }
        if (kind == b'0' || kind == 0) && !file.is_empty() && wanted.iter().any(|w| like(&file, w)) {
            std::fs::write(dir.join(&file), &tar[data..data + size]).map_err(disk)?;
        }
        p = data + size.div_ceil(512) * 512;
    }
    Ok(())
}

// ------------------------------------------------------------------ SHA-256 (Windows' own, BCrypt)

struct Sha256 {
    h: windows::Win32::Security::Cryptography::BCRYPT_HASH_HANDLE,
}

impl Sha256 {
    fn new() -> Result<Sha256, String> {
        use windows::Win32::Security::Cryptography::*;
        unsafe {
            let mut h = BCRYPT_HASH_HANDLE::default();
            BCryptCreateHash(BCRYPT_SHA256_ALG_HANDLE, &mut h, None, None, 0).ok().map_err(|e| format!("SHA-256: {e}"))?;
            Ok(Sha256 { h })
        }
    }
    fn update(&mut self, b: &[u8]) -> Result<(), String> {
        unsafe { windows::Win32::Security::Cryptography::BCryptHashData(self.h, b, 0).ok().map_err(|e| format!("SHA-256: {e}")) }
    }
    fn finish(self) -> Result<String, String> {
        let mut out = [0u8; 32];
        unsafe { windows::Win32::Security::Cryptography::BCryptFinishHash(self.h, &mut out, 0).ok().map_err(|e| format!("SHA-256: {e}"))? };
        Ok(out.iter().map(|b| format!("{b:02x}")).collect())
    }
}

impl Drop for Sha256 {
    fn drop(&mut self) {
        unsafe {
            let _ = windows::Win32::Security::Cryptography::BCryptDestroyHash(self.h);
        }
    }
}

// ------------------------------------------------------------------ HTTPS (WinHTTP: Windows' proxy settings, redirects)

/// A WinHTTP handle, closed when it goes.
struct H(*mut core::ffi::c_void);
impl Drop for H {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let _ = windows::Win32::Networking::WinHttp::WinHttpCloseHandle(self.0);
            }
        }
    }
}

/// Sends one request and waits for the answer's first bytes: (the handles, its status). `ms`: how long to wait for the
/// connection and for the answer. Only https; plain http only to this PC itself (tests' own little server).
fn http_send(verb: &str, url: &str, headers: &str, body: &[u8], ms: (i32, i32)) -> Result<([H; 3], u32), String> {
    use windows::Win32::Networking::WinHttp::*;
    use windows::core::{HSTRING, PCWSTR};
    let (rest, secure) = match (url.strip_prefix("https://"), url.strip_prefix("http://127.0.0.1:")) {
        (Some(r), _) => (r, true),
        (_, Some(_)) => (&url[7..], false),
        _ => return Err("not https".into()),
    };
    let (host, path) = rest.split_once('/').map(|(h, p)| (h, format!("/{p}"))).unwrap_or((rest, "/".into()));
    let (name, port) = match host.split_once(':') {
        Some((n, p)) => (n, p.parse().unwrap_or(80)),
        None => (host, INTERNET_DEFAULT_HTTPS_PORT),
    };
    unsafe {
        let s = H(WinHttpOpen(&HSTRING::from("FastViewer"), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0));
        if s.0.is_null() {
            return Err(fvlang::t("addon.r.offline").into());
        }
        let _ = WinHttpSetTimeouts(s.0, ms.0, ms.0, ms.1, ms.1);
        let c = H(WinHttpConnect(s.0, &HSTRING::from(name), port, 0));
        if c.0.is_null() {
            return Err(fvlang::tf("addon.r.host", &[("host", host)]));
        }
        let r = H(WinHttpOpenRequest(c.0, &HSTRING::from(verb), &HSTRING::from(path.as_str()), PCWSTR::null(), PCWSTR::null(), std::ptr::null(), if secure { WINHTTP_FLAG_SECURE } else { Default::default() }));
        if r.0.is_null() {
            return Err(fvlang::t("addon.r.request").into());
        }
        let hdr: Vec<u16> = headers.encode_utf16().collect();
        let data = if body.is_empty() { None } else { Some(body.as_ptr() as *const core::ffi::c_void) };
        WinHttpSendRequest(r.0, if hdr.is_empty() { None } else { Some(&hdr) }, data, body.len() as u32, body.len() as u32, 0).map_err(|e| e.message())?;
        WinHttpReceiveResponse(r.0, std::ptr::null_mut()).map_err(|e| e.message())?;
        let mut code = 0u32;
        let mut len = 4u32;
        let _ = WinHttpQueryHeaders(r.0, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, PCWSTR::null(), Some(&mut code as *mut u32 as *mut _), &mut len, std::ptr::null_mut());
        // (closed in this order: the request, its connection, the session)
        Ok(([r, c, s], code))
    }
}

/// The next bytes of an answer (0 = its end).
fn http_read(h: &H, buf: &mut [u8]) -> Result<usize, String> {
    let mut got = 0u32;
    unsafe { windows::Win32::Networking::WinHttp::WinHttpReadData(h.0, buf.as_mut_ptr() as *mut _, buf.len() as u32, &mut got).map_err(|e| e.message())? };
    Ok(got as usize)
}

fn http_get(url: &str, range: Option<&str>, sink: &mut dyn FnMut(&[u8]) -> Result<(), Fail>, cancel: &AtomicBool) -> Result<(), Fail> {
    // a part of the file (Range): kept on GitHub's redirect to its storage (WinHTTP sends added headers again)
    let hdr = range.map(|r| format!("Range: bytes={r}")).unwrap_or_default();
    let (h, code) = http_send("GET", url, &hdr, &[], (20000, 30000)).map_err(Fail::Net)?;
    // (a server that ignores the range would send the whole 431 MB: refused)
    if code != if range.is_some() { 206 } else { 200 } {
        return Err(Fail::Server(code));
    }
    let mut buf = vec![0u8; 1 << 16];
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(Fail::Cancelled);
        }
        let got = http_read(&h[0], &mut buf).map_err(|e| Fail::Net(fvlang::tf("addon.r.stopped", &[("why", &e)])))?;
        if got == 0 {
            return Ok(());
        }
        sink(&buf[..got])?;
    }
}

/// Posts a small body and gives the answer's status and bytes (at most 1 MB). `ms`: the longest wait.
pub fn http_post(url: &str, headers: &[(&str, &str)], body: &[u8], ms: i32) -> Result<(u32, Vec<u8>), String> {
    // (a line break in a header's value would start a header of its own)
    let hdr: Vec<String> = headers.iter().map(|(k, v)| format!("{k}: {}", v.replace(['\r', '\n'], ""))).collect();
    let (h, code) = http_send("POST", url, &hdr.join("\r\n"), body, (ms, ms))?;
    let (mut out, mut buf) = (Vec::new(), vec![0u8; 1 << 14]);
    while out.len() < 1 << 20 {
        let got = http_read(&h[0], &mut buf)?;
        if got == 0 {
            break;
        }
        out.extend_from_slice(&buf[..got]);
    }
    Ok((code, out))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn like_patterns() {
        assert!(like("ggml-cpu-haswell.dll", "ggml-cpu-*.dll"));
        assert!(like("WHISPER-CLI.EXE", "whisper-cli.exe"));
        assert!(!like("ggml.dll", "ggml-cpu-*.dll"));
        assert!(like("x.dll", "*.dll"));
    }
}

#[cfg(test)]
mod disk_tests {
    use super::*;

    /// A download that can't be written says so; it blamed the internet (22 Dec 2026).
    #[test]
    fn a_disk_that_cant_be_written_isnt_the_internet() {
        let dir = std::env::temp_dir().join(format!("fv-disk-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("a.bin.part")).unwrap(); // a folder where the file must come
        let src = dir.join("src.bin");
        std::fs::write(&src, b"x").unwrap();
        let part = Part { entry: "", url: "https://localhost/src.bin", unpack: &[], save: "a.bin", sha256: "", size: 1 };
        let r = fetch_whole(&part, &dir, Some(&src), true, &|_| {}, &AtomicBool::new(false));
        assert!(matches!(r, Err(Fail::Disk(_))));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

// ======================== Tests from the second code review (27 Dec 2026) ========================
#[cfg(test)]
mod s2_lists {
    use super::*;

    /// E1
    #[test]
    fn e1_two_downloads_of_one_part() {
        let dir = std::env::temp_dir().join("fv-review2").join(format!("e1-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("src.bin");
        std::fs::write(&src, vec![7u8; 48 << 18]).unwrap(); // 48 pieces, about 2 s
        let part = || Part { entry: "", url: "https://localhost/src.bin", unpack: &[], save: "m.bin", sha256: "", size: 48 << 18 };
        let stop = AtomicBool::new(false);
        std::thread::scope(|s| {
            let a = s.spawn(|| fetch_whole(&part(), &dir, Some(&src), true, &|_| {}, &AtomicBool::new(false)).is_ok());
            std::thread::sleep(std::time::Duration::from_millis(1500)); // window A is past the middle
            let b = s.spawn(|| fetch_whole(&part(), &dir, Some(&src), true, &|_| {}, &stop).is_ok());
            assert!(a.join().unwrap(), "A says: installed");
            stop.store(true, Ordering::Relaxed); // the user cancels in window B
            let _ = b.join();
        });
        let got = std::fs::read(dir.join("m.bin")).unwrap();
        let zeros = got.iter().filter(|b| **b == 0).count();
        assert!(got.len() == 48 << 18 && zeros == 0, "{} bytes, {zeros} of them zeros", got.len());
    }
}

