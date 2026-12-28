// The updater: asks github.com/real4tk/FastViewer for a newer release, downloads its zip only from that repo's
// release downloads, checks it four ways (size, SHA-256 from GitHub, the zip's own checksums, the exe's version and
// a self-check run), swaps the running exe (the old file is kept as <exe>.old until the new one has started), starts
// the new version and waits for it to say it is up; if it closes instead, everything is put back.
//
// Flow in the app (all on a worker thread, the UI only shows messages):
//   let up = Updater::new(VERSION);                 // or Updater::with_source(..) in tests
//   match up.check(None)? { Check::Available(rel) => offer "Update now", Check::UpToDate{..} => .. }
//   let d = up.download(&rel, &mut |p| progress(p), Some(&cancel))?;   // leaves <exe>.new, verified
//   // save settings / positions, stop the pipe server (the new version takes over receiving files)
//   let inst = up.install(d)?;                       // <exe> -> <exe>.old, <exe>.new -> <exe>
//   match inst.launch(&[current_file], &LaunchOptions::default()) {
//       Ok(_) => exit the process,                   // the new FastViewer is up (or still starting)
//       Err(e) => show e.plain(), keep running       // rolled back: the old exe is back in place
//   }
// And in the NEW version, first thing in main():
//   if update::answer_selfcheck(VERSION) { return }  // the self-check run: answers and quits at once
//   let arrival = update::arrival();                 // Some(..) when started by an update
//   ... once the first window is on screen: arrival.ready(); arrival.finish();  // old exe deleted when free

use crate::error::{SysError, drive_of};
use crate::ffi::*;
use crate::json::{self, Json};
use crate::net::{Client, Head, Timeouts, Url};
use crate::pe;
use crate::sha256::{self, Sha256};
use crate::util;
use crate::version::Version;
use crate::zip::Zip;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

pub const REPO: &str = "real4tk/FastViewer";
/// `FastViewer.exe --fv-selfcheck <answer file>`: write "FastViewer <version> ok <machine>" there and quit.
pub const SELFCHECK_FLAG: &str = "--fv-selfcheck";
/// `--fv-updated <old pid>-<token>`: started by an update; signal the event when the window is up.
pub const UPDATED_FLAG: &str = "--fv-updated";
/// `--fv-updated-old <path>`: the previous version's file, to delete once that process has closed.
pub const UPDATED_OLD_FLAG: &str = "--fv-updated-old";
/// Hours between automatic checks (1.x: 20, "about once a day").
pub const CHECK_EVERY_HOURS: u64 = 20;
/// Quiet retry after a failed automatic check (1.x: 30 minutes).
pub const RETRY_AFTER_MINUTES: u64 = 30;

// ---------------------------------------------------------------- where releases come from

#[derive(Debug, Clone)]
pub struct Source {
    /// "https://api.github.com"
    pub api_base: String,
    /// "https://github.com"
    pub web_base: String,
    /// "real4tk/FastViewer"
    pub repo: String,
    /// Hosts a download may be redirected to (the exact host, or a suffix starting with '.').
    pub redirect_hosts: Vec<String>,
    local_test: bool,
}

impl Source {
    /// The real one: github.com/real4tk/FastViewer.
    pub fn github() -> Source {
        Source {
            api_base: "https://api.github.com".into(),
            web_base: "https://github.com".into(),
            repo: REPO.into(),
            redirect_hosts: vec!["github.com".into(), ".githubusercontent.com".into()],
            local_test: false,
        }
    }

    /// Tests: a server on this PC (tests\server.py) that plays GitHub. Only 127.0.0.1 can be used.
    pub fn local_test(port: u16) -> Source {
        Source {
            api_base: format!("http://127.0.0.1:{port}/api"),
            web_base: format!("http://127.0.0.1:{port}/web"),
            repo: REPO.into(),
            redirect_hosts: vec!["127.0.0.1".into()],
            local_test: true,
        }
    }

    pub fn is_local_test(&self) -> bool {
        self.local_test
    }

    /// Downloads must start with this: "https://github.com/real4tk/FastViewer/releases/download/".
    pub fn download_prefix(&self) -> String {
        format!("{}/{}/releases/download/", self.web_base, self.repo)
    }

    /// The zip's first address must be one of this repo's release downloads (case-insensitive, no "..").
    pub fn trusted(&self, url: &str) -> bool {
        let p = self.download_prefix();
        url.len() > p.len() && url[..p.len()].eq_ignore_ascii_case(&p) && !url.contains("..") && !url[p.len()..].contains("://")
    }

    /// Every redirect hop: HTTPS (plain HTTP only for the local test server) to an allowed host.
    pub fn redirect_ok(&self, u: &Url) -> bool {
        if self.local_test {
            return u.host == "127.0.0.1";
        }
        u.secure && self.redirect_hosts.iter().any(|h| if h.starts_with('.') { u.host.ends_with(h.as_str()) } else { &u.host == h })
    }
}

// ---------------------------------------------------------------- what was found

/// Stable builds are offered stable releases only; a build that is itself a pre-release (2.0.0-beta.1, -dev.1)
/// is also offered newer pre-releases (GitHub's "pre-release" tick, or a tag with a '-').
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Channel {
    Stable,
    Beta,
}

impl Channel {
    pub fn for_version(v: &Version) -> Channel {
        if v.is_prerelease() { Channel::Beta } else { Channel::Stable }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Via {
    /// GitHub's API (api.github.com, 60 questions an hour per internet connection).
    Api,
    /// The normal releases page (when the API refuses).
    Page,
}

#[derive(Debug, Clone)]
pub struct Release {
    pub version: Version,
    pub tag: String,
    pub prerelease: bool,
    pub zip_name: String,
    pub zip_url: String,
    /// From the API (the page doesn't say).
    pub size: Option<u64>,
    /// Lowercase hex SHA-256 from GitHub ("digest": "sha256:..." on the API, shown on the release page too).
    pub sha256: Option<String>,
    /// The release's text (API only), for a "What's new" line.
    pub notes: String,
    pub page_url: String,
    pub via: Via,
    /// This version was installed before and didn't start: don't offer it by itself again (offer on "Check now").
    pub failed_before: bool,
}

#[derive(Debug, Clone)]
pub enum Check {
    UpToDate { current: Version, newest: Option<Version>, via: Via },
    Available(Release),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Stage {
    Downloading,
    Checking,
    Installing,
}

#[derive(Debug, Clone, Copy)]
pub struct Progress {
    pub stage: Stage,
    pub done: u64,
    pub total: Option<u64>,
}

/// Test runs only: pretend the disk is fuller than it is, so the full-disk paths can be checked without filling a
/// real disk.
#[derive(Debug, Clone, Default)]
pub struct Faults {
    /// Free space to report for every folder.
    pub free_space: Option<u64>,
    /// Writing the download fails with "disk full" after this many bytes.
    pub disk_full_after: Option<u64>,
}

pub struct Updater {
    pub source: Source,
    pub current: Version,
    pub channel: Channel,
    /// The exe to replace (the running one).
    pub exe: PathBuf,
    /// Where the zip is downloaded to (a fresh folder inside it, removed afterwards).
    pub temp_dir: PathBuf,
    /// Remembers a version that didn't start (`failed=` line); None = don't remember.
    pub state_file: Option<PathBuf>,
    pub timeouts: Timeouts,
    pub faults: Faults,
    /// How long the self-check run of the new exe may take.
    pub selfcheck_ms: u32,
    pub user_agent: String,
}

/// A verified new exe, next to the running one as <exe>.new.
#[derive(Debug)]
pub struct Downloaded {
    pub new_exe: PathBuf,
    pub version: Version,
    pub sha256: String,
    /// "sha256 from GitHub", "zip checksums", "exe version", "self-check": what was verified.
    pub checks: Vec<String>,
}

/// The new exe is in place; the old one is at `old`.
#[derive(Debug)]
pub struct Installed {
    pub exe: PathBuf,
    pub old: PathBuf,
    pub version: Version,
    pub previous: Version,
    state_file: Option<PathBuf>,
}

pub struct LaunchOptions {
    /// How long to wait for the new version to say it is up (its first window on screen).
    pub wait_ms: u32,
    /// Tests: start console test programs without a console window.
    pub no_window: bool,
}

impl Default for LaunchOptions {
    fn default() -> Self {
        LaunchOptions { wait_ms: 30_000, no_window: false }
    }
}

#[derive(Debug, PartialEq)]
pub enum Started {
    /// The new version said it is up.
    Ready,
    /// Still starting after `wait_ms` (a slow PC): it runs; the old file stays until it says it is up.
    Slow,
}

impl Updater {
    /// For the app: GitHub, this exe, %TEMP%, %LOCALAPPDATA%\FastViewer2\update.txt.
    pub fn new(current: &str) -> Updater {
        let v = Version::parse(current).unwrap_or(Version { nums: [0; 4], pre: "unknown".into() });
        Updater {
            source: Source::github(),
            channel: Channel::for_version(&v),
            current: v,
            exe: pe::own_exe(),
            temp_dir: std::env::temp_dir(),
            state_file: Some(util::local_app_data().join("FastViewer2").join("update.txt")),
            timeouts: Timeouts::default(),
            faults: Faults::default(),
            selfcheck_ms: 20_000,
            user_agent: format!("FastViewer/{current}"),
        }
    }

    fn client(&self) -> Result<Client, SysError> {
        Client::new(&self.user_agent, &self.timeouts)
    }

    // ------------------------------------------------------------ check

    /// Asks GitHub (the API, then the releases page if the API refuses or fails) for the newest release this
    /// build may take. Errors: Offline, Timeout, GitHubBusy (both refused), Server, Secure.
    pub fn check(&self, cancel: Option<&AtomicBool>) -> Result<Check, SysError> {
        let client = self.client()?;
        let api = self.check_api(&client, cancel);
        let (found, via) = match api {
            Ok(list) => (list, Via::Api),
            Err(SysError::Cancelled) => return Err(SysError::Cancelled),
            Err(api_err) => match self.check_page(&client, cancel) {
                Ok(list) => (list, Via::Page),
                Err(SysError::Cancelled) => return Err(SysError::Cancelled),
                Err(page_err) => {
                    return Err(if api_err == SysError::GitHubBusy || page_err == SysError::GitHubBusy { SysError::GitHubBusy } else { api_err });
                }
            },
        };
        let failed = self.failed_versions();
        let best = found.into_iter().max_by(|a, b| a.version.cmp(&b.version));
        match best {
            Some(mut r) if r.version > self.current => {
                r.failed_before = failed.iter().any(|f| f == &r.version.short());
                Ok(Check::Available(r))
            }
            other => Ok(Check::UpToDate { current: self.current.clone(), newest: other.map(|r| r.version), via }),
        }
    }

    fn eligible(&self, v: &Version, prerelease: bool) -> bool {
        self.channel == Channel::Beta || !(prerelease || v.is_prerelease())
    }

    /// The zip asset of a release: "FastViewer-<version>.zip" preferred, else any FastViewer*.zip (1.x's rule).
    fn pick_zip<'a>(&self, v: &Version, names: impl Iterator<Item = (&'a str, &'a str)>) -> Option<(String, String)> {
        let want = format!("FastViewer-{}.zip", v.short());
        let mut any = None;
        for (name, url) in names {
            let lower = name.to_ascii_lowercase();
            if !lower.starts_with("fastviewer") || !lower.ends_with(".zip") || !self.source.trusted(url) {
                continue;
            }
            if name.eq_ignore_ascii_case(&want) {
                return Some((name.to_string(), url.to_string()));
            }
            any.get_or_insert((name.to_string(), url.to_string()));
        }
        any
    }

    fn check_api(&self, client: &Client, cancel: Option<&AtomicBool>) -> Result<Vec<Release>, SysError> {
        let url = Url::parse(&format!("{}/repos/{}/releases?per_page=30", self.source.api_base, self.source.repo))
            .ok_or_else(|| SysError::Other("bad API address".into()))?;
        let (head, text) = client.get_text(&url, Some("application/vnd.github+json"), 8 << 20, cancel)?;
        match head.status {
            200 => {}
            403 | 429 => return Err(SysError::GitHubBusy),
            s => return Err(SysError::Server(s)),
        }
        let list = json::parse(&text).map_err(|e| SysError::Other(format!("GitHub's answer: {e}")))?;
        let mut out = Vec::new();
        for r in list.arr() {
            if r.bool("draft").unwrap_or(false) {
                continue;
            }
            let Some(tag) = r.str("tag_name") else { continue };
            let Some(version) = Version::parse(tag) else { continue };
            let prerelease = r.bool("prerelease").unwrap_or(false) || version.is_prerelease();
            if !self.eligible(&version, prerelease) {
                continue;
            }
            let assets: Vec<(&str, &str, &Json)> = r
                .get("assets")
                .map(|a| a.arr())
                .unwrap_or(&[])
                .iter()
                .filter_map(|a| Some((a.str("name")?, a.str("browser_download_url")?, a)))
                .collect();
            let Some((zip_name, zip_url)) = self.pick_zip(&version, assets.iter().map(|(n, u, _)| (*n, *u))) else { continue };
            let asset = assets.iter().find(|(n, _, _)| *n == zip_name).map(|(_, _, a)| *a);
            let sha = asset.and_then(|a| a.str("digest")).and_then(|d| d.strip_prefix("sha256:")).map(|h| h.to_ascii_lowercase());
            out.push(Release {
                version,
                tag: tag.to_string(),
                prerelease,
                zip_name,
                zip_url,
                size: asset.and_then(|a| a.u64("size")),
                sha256: sha.filter(|h| h.len() == 64 && h.bytes().all(|c| c.is_ascii_hexdigit())),
                notes: r.str("body").unwrap_or("").to_string(),
                page_url: r.str("html_url").unwrap_or("").to_string(),
                via: Via::Api,
                failed_before: false,
            });
        }
        Ok(out)
    }

    /// The releases page (no 60-an-hour limit): tags from the list, then the newest eligible tag's assets
    /// ("expanded_assets": the zip's link and its sha256).
    fn check_page(&self, client: &Client, cancel: Option<&AtomicBool>) -> Result<Vec<Release>, SysError> {
        let base = format!("{}/{}", self.source.web_base, self.source.repo);
        let url = Url::parse(&format!("{base}/releases")).ok_or_else(|| SysError::Other("bad page address".into()))?;
        let (head, html) = client.get_text(&url, Some("text/html"), 16 << 20, cancel)?;
        match head.status {
            200 => {}
            403 | 429 => return Err(SysError::GitHubBusy),
            s => return Err(SysError::Server(s)),
        }
        let mut tags = page_tags(&html, &self.source.repo);
        tags.retain(|(_, v, pre)| self.eligible(v, *pre));
        tags.sort_by(|a, b| b.1.cmp(&a.1));
        for (tag, version, prerelease) in tags.into_iter().take(3) {
            let u = Url::parse(&format!("{base}/releases/expanded_assets/{}", url_escape(&tag)))
                .ok_or_else(|| SysError::Other("bad page address".into()))?;
            let (head, assets) = client.get_text(&u, Some("text/html"), 4 << 20, cancel)?;
            match head.status {
                200 => {}
                403 | 429 => return Err(SysError::GitHubBusy),
                _ => continue,
            }
            let found = page_assets(&assets, &self.source);
            let Some((zip_name, zip_url)) = self.pick_zip(&version, found.iter().map(|(n, u, _)| (n.as_str(), u.as_str()))) else { continue };
            let sha = found.iter().find(|(n, _, _)| *n == zip_name).and_then(|(_, _, s)| s.clone());
            return Ok(vec![Release {
                page_url: format!("{base}/releases/tag/{}", url_escape(&tag)),
                version,
                tag,
                prerelease,
                zip_name,
                zip_url,
                size: None,
                sha256: sha,
                notes: String::new(),
                via: Via::Page,
                failed_before: false,
            }]);
        }
        Ok(Vec::new())
    }

    // ------------------------------------------------------------ download + verify

    fn free(&self, dir: &Path) -> Option<u64> {
        self.faults.free_space.or_else(|| util::free_space(dir))
    }

    fn need_space(&self, dir: &Path, needed: u64) -> Result<(), SysError> {
        if let Some(free) = self.free(dir) {
            if free < needed {
                return Err(SysError::DiskFull { place: drive_of(dir), needed, free });
            }
        }
        Ok(())
    }

    /// Downloads the release's zip into a temporary folder, verifies it and puts the new exe next to the running
    /// one as <exe>.new (verified by a self-check run). Nothing of the running FastViewer is touched yet.
    pub fn download(&self, rel: &Release, progress: &mut dyn FnMut(Progress), cancel: Option<&AtomicBool>) -> Result<Downloaded, SysError> {
        if !self.source.trusted(&rel.zip_url) {
            return Err(SysError::Untrusted(format!("{} isn't one of {}'s release downloads", rel.zip_url, self.source.repo)));
        }
        let exe_dir = self.exe.parent().ok_or_else(|| SysError::Other("no folder for the exe".into()))?.to_path_buf();
        let zip_size = rel.size.unwrap_or(4 << 20);
        self.need_space(&self.temp_dir, zip_size + (4 << 20))?;
        self.need_space(&exe_dir, zip_size * 3 + (4 << 20))?;

        let work = TempDir::new(&self.temp_dir)?;
        let zip_path = work.0.join("update.zip");
        let mut checks = Vec::new();
        let got_sha = self.fetch(&rel.zip_url, &zip_path, rel.size, progress, cancel)?;
        checks.push(format!("received {} bytes", std::fs::metadata(&zip_path).map(|m| m.len()).unwrap_or(0)));
        progress(Progress { stage: Stage::Checking, done: 0, total: None });
        match &rel.sha256 {
            Some(want) if *want != got_sha => {
                return Err(SysError::BrokenDownload(format!("SHA-256 is {got_sha}, GitHub says {want}")));
            }
            Some(_) => checks.push("SHA-256 matches GitHub's".into()),
            None => checks.push("GitHub gave no SHA-256 (older release): the zip's own checksums and the exe checks decide".into()),
        }

        // The exe inside: the running exe's own name first, then 2.0's release name, then the beta's.
        let f = std::fs::File::open(&zip_path).map_err(|e| SysError::from_io("opening the download", &e, &zip_path))?;
        let mut zip = Zip::open(std::io::BufReader::new(f)).map_err(|e| SysError::BrokenDownload(format!("zip: {e}")))?;
        let own_name = self.exe.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let idx = [own_name.as_str(), "FastViewer.exe", "FastViewer2.exe"]
            .iter()
            .filter(|n| !n.is_empty())
            .find_map(|n| zip.find(n))
            .ok_or_else(|| SysError::BrokenDownload("the zip holds no FastViewer.exe".into()))?;
        let bytes = zip.read(idx).map_err(|e| SysError::BrokenDownload(format!("zip: {e}")))?;
        checks.push(format!("zip checksum of {} ok", zip.entries[idx].name));
        let (machine, _) = pe::header(&bytes).map_err(SysError::BrokenDownload)?;
        if machine != pe::own_machine() {
            return Err(SysError::BrokenDownload(format!("the new exe is for another kind of processor ({machine:#x})")));
        }

        let new_exe = sibling(&self.exe, ".new");
        let _ = std::fs::remove_file(&new_exe);
        self.need_space(&exe_dir, bytes.len() as u64 + (1 << 20))?;
        write_file(&new_exe, &bytes).inspect_err(|_| {
            let _ = std::fs::remove_file(&new_exe);
        })?;
        let guard = RemoveOnDrop(Some(new_exe.clone()));

        let info = pe::read(&new_exe).map_err(SysError::BrokenDownload)?;
        let name = info.product_name.clone().unwrap_or_default();
        if !name.to_ascii_lowercase().contains("fastviewer") {
            return Err(SysError::BrokenDownload(format!("the exe calls itself \"{name}\", not FastViewer")));
        }
        let said = info.product_version.as_deref().and_then(Version::parse);
        match &said {
            Some(v) if *v == rel.version => checks.push(format!("exe says it is {v}")),
            Some(v) => return Err(SysError::BrokenDownload(format!("the exe says it is {v}, the release is {}", rel.version))),
            None => return Err(SysError::BrokenDownload("the exe has no version".into())),
        }

        let answer = work.0.join("selfcheck.txt");
        let expect = format!("FastViewer {} ok", rel.version.short());
        match run_selfcheck(&new_exe, &answer, self.selfcheck_ms) {
            Ok(text) if text.starts_with(&expect) => checks.push(format!("self-check: {}", text.trim())),
            Ok(text) => return Err(SysError::WontRun(format!("self-check answered \"{}\"", text.trim()), self.current.short())),
            Err(e) => return Err(SysError::WontRun(e, self.current.short())),
        }
        // (Cancel while it was being checked: second code review, A2)
        if cancel.is_some_and(|c| c.load(std::sync::atomic::Ordering::Relaxed)) {
            return Err(SysError::Cancelled);
        }
        progress(Progress { stage: Stage::Checking, done: 1, total: Some(1) });
        std::mem::forget(guard);
        Ok(Downloaded { new_exe, version: rel.version.clone(), sha256: got_sha, checks })
    }

    /// Streams `url` into `dest` following at most 5 redirects, every hop checked. Returns the SHA-256 (hex).
    fn fetch(&self, url: &str, dest: &Path, expect: Option<u64>, progress: &mut dyn FnMut(Progress), cancel: Option<&AtomicBool>) -> Result<String, SysError> {
        let client = self.client()?;
        let mut u = Url::parse(url).ok_or_else(|| SysError::Untrusted(url.to_string()))?;
        for _hop in 0..6 {
            let mut file = std::fs::File::create(dest).map_err(|e| SysError::from_io("saving the download", &e, dest))?;
            let mut sha = Sha256::new();
            let mut written = 0u64;
            let total: Option<u64> = expect;
            let place = drive_of(dest);
            let faults = &self.faults;
            let want = |h: &Head| h.status == 200;
            let (head, got) = client.exchange("GET", &u, Some("application/octet-stream"), cancel, &want, &mut |b| {
                if let Some(limit) = faults.disk_full_after {
                    if written + b.len() as u64 > limit {
                        return Err(SysError::DiskFull { place: place.clone(), needed: total.unwrap_or(written + b.len() as u64), free: limit });
                    }
                }
                file.write_all(b).map_err(|e| match SysError::from_io("saving the download", &e, dest) {
                    SysError::DiskFull { place, .. } => SysError::DiskFull { place, needed: total.unwrap_or(written + b.len() as u64), free: written },
                    other => other,
                })?;
                sha.update(b);
                written += b.len() as u64;
                progress(Progress { stage: Stage::Downloading, done: written, total });
                Ok(())
            })?;
            match head.status {
                200 => {
                    file.flush().map_err(|e| SysError::from_io("saving the download", &e, dest))?;
                    drop(file);
                    if let Some(l) = head.length {
                        if got != l {
                            return Err(SysError::BrokenDownload(format!("got {got} of {l} bytes")));
                        }
                    }
                    if let Some(e) = expect {
                        if got != e {
                            return Err(SysError::BrokenDownload(format!("got {got} bytes, GitHub says the file has {e}")));
                        }
                    }
                    return Ok(sha256::hex(&sha.finish()));
                }
                301 | 302 | 303 | 307 | 308 => {
                    let loc = head.location.unwrap_or_default();
                    let next = u.join(&loc).ok_or_else(|| SysError::Untrusted(format!("a redirect to \"{loc}\"")))?;
                    if !self.source.redirect_ok(&next) {
                        return Err(SysError::Untrusted(format!("a redirect to {}", next.origin())));
                    }
                    u = next;
                }
                403 | 429 => return Err(SysError::GitHubBusy),
                404 | 410 => return Err(SysError::BrokenDownload(format!("the file isn't there (HTTP {})", head.status))),
                s => return Err(SysError::Server(s)),
            }
        }
        Err(SysError::Untrusted("too many redirects".into()))
    }

    // ------------------------------------------------------------ swap

    /// Puts the verified exe in place: <exe> -> <exe>.old (a running exe can be renamed), <exe>.new -> <exe>.
    /// Any failure puts the old one back. A leftover <exe>.old still running elsewhere is moved aside.
    pub fn install(&self, d: Downloaded) -> Result<Installed, SysError> {
        self.install_at(&self.exe, d)
    }

    /// The beta take-over (READINESS B6): a FastViewer2.exe beta that found the final release puts it at `target`
    /// (1.x's FastViewer.exe, or FastViewer.exe beside the beta when no 1.x is known) instead of over itself. The new
    /// exe is copied next to `target` first (it may be on another drive), then swapped in as by `install`; with
    /// nothing at `target` it is simply put there (a roll-back then only removes it).
    pub fn install_to(&self, d: Downloaded, target: &Path) -> Result<Installed, SysError> {
        let staged = sibling(target, ".new");
        let d = if staged != d.new_exe {
            let _ = std::fs::remove_file(&staged);
            if let Err(e) = std::fs::copy(&d.new_exe, &staged) {
                let _ = std::fs::remove_file(&d.new_exe);
                let _ = std::fs::remove_file(&staged);
                return Err(SysError::from_io("copying the new FastViewer into place", &e, &staged));
            }
            let _ = std::fs::remove_file(&d.new_exe);
            Downloaded { new_exe: staged, ..d }
        } else {
            d
        };
        if !target.exists() {
            // (a ".old" left there by something earlier is not this install's old version: a roll-back would have
            // put it in FastViewer.exe's place. 20 Dec)
            let stale = sibling(target, ".old");
            if stale.exists() && std::fs::remove_file(&stale).is_err() {
                let _ = util::move_file(&stale, &sibling(target, &format!(".old-{}", util::random_hex())), false);
            }
            flush(&d.new_exe);
            if let Err(c) = move_tries(&d.new_exe, target) {
                let _ = std::fs::remove_file(&d.new_exe);
                return Err(util::move_error("putting the new FastViewer in place", c));
            }
            return Ok(Installed { exe: target.to_path_buf(), old: sibling(target, ".old"), version: d.version, previous: self.current.clone(), state_file: self.state_file.clone() });
        }
        self.install_at(target, d)
    }

    fn install_at(&self, exe: &Path, d: Downloaded) -> Result<Installed, SysError> {
        flush(&d.new_exe);
        let old = sibling(exe, ".old");
        // (an earlier update that failed twice over left no exe, only .old: that one is put back first, it was moved away
        // or deleted here: second code review, A7)
        if !exe.exists() && old.exists() {
            let _ = move_tries(&old, exe);
        }
        if old.exists() && std::fs::remove_file(&old).is_err() {
            let aside = sibling(exe, &format!(".old-{}", util::random_hex()));
            util::move_file(&old, &aside, false).map_err(|c| util::move_error("moving the last update's old file aside", c))?;
        }
        move_tries(exe, &old).map_err(|c| {
            let _ = std::fs::remove_file(&d.new_exe);
            util::move_error("moving the running FastViewer aside", c)
        })?;
        if let Err(c) = move_tries(&d.new_exe, exe) {
            let back = move_tries(&old, exe);
            let _ = std::fs::remove_file(&d.new_exe);
            let mut e = util::move_error("putting the new FastViewer in place", c);
            if back.is_err() {
                e = SysError::Io(format!("{} - and the old file couldn't be put back: it is at {}", e.detail(), old.display()));
            }
            return Err(e);
        }
        Ok(Installed { exe: exe.to_path_buf(), old, version: d.version, previous: self.current.clone(), state_file: self.state_file.clone() })
    }

    // ------------------------------------------------------------ memory of versions that didn't start

    pub fn failed_versions(&self) -> Vec<String> {
        read_failed(self.state_file.as_deref())
    }

    /// Forget a version that didn't start ("Check now" + "Update now" on it again does this).
    pub fn forget_failed(&self, v: &Version) {
        let Some(f) = &self.state_file else { return };
        let keep: Vec<String> = read_failed(Some(f)).into_iter().filter(|x| *x != v.short()).collect();
        let _ = write_failed(f, &keep);
    }
}

/// A move tried for two seconds: a virus scanner looks into every new exe and holds it for a moment (A7).
fn move_tries(from: &Path, to: &Path) -> Result<(), u32> {
    let mut r = util::move_file(from, to, false);
    for _ in 0..if ROLL_BACK_ONCE.load(std::sync::atomic::Ordering::Relaxed) { 0 } else { 10 } {
        if r.is_ok() || !from.exists() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
        r = util::move_file(from, to, false);
    }
    r
}

/// Written to the disk itself: after a power cut a copy could be a file of the right size full of zeros (A8).
fn flush(p: &Path) {
    if let Ok(f) = std::fs::OpenOptions::new().write(true).open(p) {
        let _ = f.sync_all();
    }
}

impl Installed {
    /// Starts the new version (`args` = what it should open, e.g. the current file) and waits until it says it is up.
    /// If it closes before that (or can't start), the old version is put back and the error says so; the caller then
    /// keeps running. On Ok the caller exits (the old exe is deleted by the new process once this one has closed).
    pub fn launch(self, args: &[String], opt: &LaunchOptions) -> Result<Started, SysError> {
        let token = format!("{}-{}", unsafe { GetCurrentProcessId() }, util::random_hex());
        let ev_name = wide(&event_name(&token));
        let ev = unsafe { CreateEventW(std::ptr::null(), 1, 0, ev_name.as_ptr()) };
        if ev.is_null() {
            return Err(self.roll_back_with(SysError::Other("couldn't make the start signal".into())));
        }
        let _ev = OwnedHandle(ev);
        let mut cmd = format!(
            "{} {} {} {} {}",
            util::quote_arg(&self.exe.to_string_lossy()),
            UPDATED_FLAG,
            token,
            UPDATED_OLD_FLAG,
            util::quote_arg(&self.old.to_string_lossy())
        );
        for a in args {
            cmd.push(' ');
            cmd.push_str(&util::quote_arg(a));
        }
        let proc = match spawn(&self.exe, &cmd, opt.no_window) {
            Ok(p) => p,
            Err(code) => return Err(self.roll_back_with(SysError::WontRun(format!("Windows didn't start it (error {code})"), self.previous.short()))),
        };
        let handles = [ev, proc.0];
        let r = unsafe { WaitForMultipleObjects(2, handles.as_ptr(), 0, opt.wait_ms) };
        match r {
            0 => Ok(Started::Ready),
            1 => {
                let mut code = 0u32;
                unsafe { GetExitCodeProcess(proc.0, &mut code) };
                // It may have said "ready" in the same moment it closed.
                if unsafe { WaitForSingleObject(ev, 0) } == WAIT_OBJECT_0 {
                    return Ok(Started::Ready);
                }
                Err(self.roll_back_with(SysError::WontRun(format!("it closed at once (exit code {code:#x})"), self.previous.short())))
            }
            WAIT_TIMEOUT => Ok(Started::Slow),
            _ => Ok(Started::Slow),
        }
    }

    /// Puts the old version back (the new one's file is moved to <exe>.failed-<version>-<n> and deleted if it can be).
    pub fn roll_back(&self) -> Result<(), SysError> {
        let failed = sibling(&self.exe, &format!(".failed-{}-{}", self.version.short(), util::random_hex()));
        // (a virus scanner may have taken the new one away: nothing to move then; the old one was never put back and no
        // FastViewer.exe was left: second code review, NEW-1)
        if self.exe.exists() {
            move_tries(&self.exe, &failed).map_err(|c| util::move_error("moving the new version aside", c))?;
        }
        // (install_to with nothing at the target: there is no old version to put back)
        if self.old.exists() {
            // (20 Dec 2026: one failed move here (a virus scanner holding the old file) left NO FastViewer.exe at
            // all. Now: a few tries, then a copy, and if the old file can't be had in any way the new one goes
            // back to its place, so a FastViewer.exe is always there; the old one stays beside it as .old.)
            let mut back = util::move_file(&self.old, &self.exe, false);
            for _ in 0..if ROLL_BACK_ONCE.load(std::sync::atomic::Ordering::Relaxed) { 0 } else { 10 } {
                if back.is_ok() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(200));
                back = util::move_file(&self.old, &self.exe, false);
            }
            if let Err(c) = back {
                if ROLL_BACK_ONCE.load(std::sync::atomic::Ordering::Relaxed) {
                    return Err(util::move_error("putting the old version back", c));
                }
                if std::fs::copy(&self.old, &self.exe).is_err() {
                    let _ = std::fs::remove_file(&self.exe);
                    let _ = util::move_file(&failed, &self.exe, false);
                    return Err(SysError::Io(format!("{} - the old version is at {}", util::move_error("putting the old version back", c).detail(), self.old.display())));
                }
            }
        }
        let _ = std::fs::remove_file(&failed); // a crashed process's file can go at once; else clean_leftovers
        if let Some(f) = &self.state_file {
            let mut list = read_failed(Some(f));
            if !list.contains(&self.version.short()) {
                list.push(self.version.short());
            }
            let _ = write_failed(f, &list);
        }
        Ok(())
    }

    fn roll_back_with(&self, e: SysError) -> SysError {
        match self.roll_back() {
            Ok(()) => e,
            Err(r) => SysError::Io(format!("{}; putting the old version back failed too: {}", e.detail(), r.detail())),
        }
    }
}

// ---------------------------------------------------------------- the new version's side

/// (`std::env::args` ends the program over a file name with half a letter in it, which Windows allows: A5)
fn own_args() -> Vec<String> {
    std::env::args_os().map(|a| a.to_string_lossy().into_owned()).collect()
}

/// Called first thing in main(): if this is the updater's self-check run, write the answer and return true (the app
/// must then quit at once: no window, no pipe, no settings).
pub fn answer_selfcheck(version: &str) -> bool {
    let args = own_args();
    let Some(i) = args.iter().position(|a| a == SELFCHECK_FLAG) else { return false };
    if let Some(file) = args.get(i + 1) {
        let _ = std::fs::write(file, format!("FastViewer {version} ok {:#x}\n", pe::own_machine()));
    }
    true
}

/// Present when this process was started by an update.
#[derive(Debug, Clone)]
pub struct Arrival {
    pub token: String,
    pub old_pid: u32,
    pub old_exe: Option<PathBuf>,
}

/// Reads --fv-updated / --fv-updated-old from this process's arguments.
pub fn arrival() -> Option<Arrival> {
    arrival_from(&own_args())
}

pub fn arrival_from(args: &[String]) -> Option<Arrival> {
    let i = args.iter().position(|a| a == UPDATED_FLAG)?;
    let token = args.get(i + 1)?.clone();
    let old_pid = token.split('-').next()?.parse().ok()?;
    let old_exe = args.iter().position(|a| a == UPDATED_OLD_FLAG).and_then(|j| args.get(j + 1)).map(PathBuf::from);
    Some(Arrival { token, old_pid, old_exe })
}

/// The arguments without the updater's own (so the app's argument reader never sees them).
pub fn strip_update_args(args: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < args.len() {
        if args[i] == UPDATED_FLAG || args[i] == UPDATED_OLD_FLAG || args[i] == SELFCHECK_FLAG {
            i += 2;
            continue;
        }
        out.push(args[i].clone());
        i += 1;
    }
    out
}

impl Arrival {
    /// "I am up": the old process may close now. Call once the first window is on screen.
    pub fn ready(&self) -> bool {
        let name = wide(&event_name(&self.token));
        unsafe {
            let ev = OpenEventW(EVENT_MODIFY_STATE, 0, name.as_ptr());
            if ev.is_null() {
                return false; // the old process is gone already
            }
            let ok = SetEvent(ev) != 0;
            CloseHandle(ev);
            ok
        }
    }

    /// After ready(): waits (on its own thread) until the old process has closed, then deletes the old exe and other
    /// leftovers. Returns what it did, for the log.
    pub fn finish(self, exe: PathBuf, temp_dir: PathBuf) -> std::thread::JoinHandle<Vec<String>> {
        std::thread::spawn(move || {
            let mut log = Vec::new();
            unsafe {
                let h = OpenProcess(SYNCHRONIZE, 0, self.old_pid);
                if !h.is_null() {
                    let r = WaitForSingleObject(h, 120_000);
                    log.push(if r == WAIT_OBJECT_0 { "old process closed".to_string() } else { "old process still running after 2 minutes".to_string() });
                    CloseHandle(h);
                } else {
                    log.push("old process already closed".into());
                }
            }
            if let Some(old) = &self.old_exe {
                let mut done = !old.exists();
                for _ in 0..40 {
                    if done {
                        break;
                    }
                    if std::fs::remove_file(old).is_ok() || !old.exists() {
                        done = true;
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(250));
                }
                log.push(if done { format!("deleted {}", file_name(old)) } else { format!("{} still in use: left for next time", file_name(old)) });
            }
            for p in clean_leftovers(&exe, &temp_dir) {
                log.push(format!("deleted leftover {}", file_name(&p)));
            }
            log
        })
    }
}

/// Deletes what earlier updates left behind and can go now: <exe>.old, <exe>.old-*, <exe>.new, <exe>.failed-*, and
/// download folders in %TEMP% older than a day. Call after the window is up (every start, like 1.x).
pub fn clean_leftovers(exe: &Path, temp_dir: &Path) -> Vec<PathBuf> {
    let mut gone = Vec::new();
    let (Some(dir), Some(name)) = (exe.parent(), exe.file_name()) else { return gone };
    let name = name.to_string_lossy().to_ascii_lowercase();
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().to_ascii_lowercase();
            let Some(rest) = n.strip_prefix(&name) else { continue };
            if (rest == ".old" || rest.starts_with(".old-") || rest == ".new" || rest.starts_with(".failed-")) && std::fs::remove_file(e.path()).is_ok() {
                gone.push(e.path());
            }
        }
    }
    if let Ok(rd) = std::fs::read_dir(temp_dir) {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            if !n.starts_with("FastViewer2-update-") {
                continue;
            }
            let old = e.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).map(|d| d.as_secs() > 86_400).unwrap_or(false);
            if old && std::fs::remove_dir_all(e.path()).is_ok() {
                gone.push(e.path());
            }
        }
    }
    gone
}

/// .NET ticks (100 ns since 0001-01-01) at 1970-01-01.
const TICKS_1970: i64 = 621_355_968_000_000_000;

/// The local clock's offset from UTC in seconds (from Windows' local time now).
fn local_offset() -> i64 {
    util::stamp_seconds(&util::local_stamp()).unwrap_or(0) - util::now_unix() as i64
}

/// 1.x's settings line `lastUpdateCheck=<ticks>` (DateTime.Now.Ticks: LOCAL time) -> seconds since 1970 (UTC).
/// 0 (never checked) -> None.
pub fn ticks_to_unix(ticks: i64) -> Option<u64> {
    if ticks <= TICKS_1970 {
        return None;
    }
    let local = (ticks - TICKS_1970) / 10_000_000;
    u64::try_from(local - local_offset()).ok()
}

/// Seconds since 1970 (UTC) -> the ticks 1.x writes, so `lastUpdateCheck=` stays readable by 1.x.
pub fn unix_to_ticks(unix: u64) -> i64 {
    (unix as i64 + local_offset()) * 10_000_000 + TICKS_1970
}

/// Is an automatic check due? (`last` = seconds since 1970 of the last successful check.)
pub fn is_due(auto: bool, last: Option<u64>, now: u64) -> bool {
    auto && last.map(|l| now.saturating_sub(l) >= CHECK_EVERY_HOURS * 3600 || l > now).unwrap_or(true)
}

// ---------------------------------------------------------------- page reading

/// (tag, version, pre-release) for every release on the releases page. A release counts as a pre-release when its
/// tag has a '-' or its part of the page carries GitHub's "Pre-release" label.
pub fn page_tags(html: &str, repo: &str) -> Vec<(String, Version, bool)> {
    let marker = format!("/{repo}/releases/tag/");
    let mut spots: Vec<(usize, String)> = Vec::new();
    let mut from = 0;
    while let Some(i) = html[from..].find(&marker) {
        let s = from + i + marker.len();
        let end = html[s..].find(['"', '\'', '?', '#', '<', ' ']).map(|e| s + e).unwrap_or(html.len());
        let tag = url_unescape(&html[s..end]);
        if !spots.iter().any(|(_, t)| *t == tag) {
            spots.push((from + i, tag));
        }
        from = end;
    }
    let mut out = Vec::new();
    for (k, (at, tag)) in spots.iter().enumerate() {
        let Some(v) = Version::parse(tag) else { continue };
        let end = spots.get(k + 1).map(|(a, _)| *a).unwrap_or(html.len());
        let part = &html[*at..end];
        let pre = v.is_prerelease() || part.contains(">Pre-release<");
        out.push((tag.clone(), v, pre));
    }
    out
}

/// (name, full URL, sha256) of every release download listed on an expanded_assets page.
pub fn page_assets(html: &str, src: &Source) -> Vec<(String, String, Option<String>)> {
    let marker = format!("href=\"/{}/releases/download/", src.repo);
    let mut out: Vec<(String, String, Option<String>)> = Vec::new();
    let mut from = 0;
    while let Some(i) = html[from..].find(&marker) {
        let s = from + i + "href=\"".len();
        let Some(e) = html[s..].find('"') else { break };
        let href = html[s..s + e].replace("&amp;", "&");
        let next = html[s + e..].find(&marker).map(|n| s + e + n).unwrap_or(html.len());
        let part = &html[s + e..next];
        let sha = part.find("sha256:").and_then(|p| {
            let h = part.get(p + 7..p + 7 + 64)?;
            h.bytes().all(|c| c.is_ascii_hexdigit()).then(|| h.to_ascii_lowercase())
        });
        let name = url_unescape(href.rsplit('/').next().unwrap_or(""));
        if !out.iter().any(|(_, u, _)| u.ends_with(&href)) {
            out.push((name, format!("{}{href}", src.web_base), sha));
        }
        from = next;
    }
    out
}

fn url_escape(s: &str) -> String {
    s.bytes()
        .map(|b| if b.is_ascii_alphanumeric() || b"-._~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") })
        .collect()
}

fn url_unescape(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Some(v) = s.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

// ---------------------------------------------------------------- helpers

fn event_name(token: &str) -> String {
    format!("Local\\FastViewer-update-{token}")
}

/// <exe> + suffix in the same folder ("FastViewer2.exe.old").
pub fn sibling(exe: &Path, suffix: &str) -> PathBuf {
    let mut s = exe.as_os_str().to_os_string();
    s.push(suffix);
    PathBuf::from(s)
}

fn file_name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

fn write_file(path: &Path, bytes: &[u8]) -> Result<(), SysError> {
    let mut f = std::fs::File::create(path).map_err(|e| SysError::from_io("writing the new FastViewer", &e, path))?;
    f.write_all(bytes).map_err(|e| SysError::from_io("writing the new FastViewer", &e, path))?;
    f.sync_all().map_err(|e| SysError::from_io("writing the new FastViewer", &e, path))?;
    Ok(())
}

fn read_failed(f: Option<&Path>) -> Vec<String> {
    let Some(f) = f else { return Vec::new() };
    std::fs::read_to_string(f)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| l.trim().strip_prefix("failed="))
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

fn write_failed(f: &Path, list: &[String]) -> std::io::Result<()> {
    if let Some(d) = f.parent() {
        std::fs::create_dir_all(d)?;
    }
    let text: String = list.iter().map(|v| format!("failed={v}\r\n")).collect();
    std::fs::write(f, text)
}

struct TempDir(PathBuf);
impl TempDir {
    fn new(base: &Path) -> Result<TempDir, SysError> {
        let d = base.join(format!("FastViewer2-update-{}", util::random_hex()));
        std::fs::create_dir_all(&d).map_err(|e| SysError::from_io("making a download folder", &e, &d))?;
        Ok(TempDir(d))
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct RemoveOnDrop(Option<PathBuf>);
impl Drop for RemoveOnDrop {
    fn drop(&mut self) {
        if let Some(p) = self.0.take() {
            let _ = std::fs::remove_file(p);
        }
    }
}

struct OwnedHandle(HANDLE);
impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { CloseHandle(self.0) };
        }
    }
}

/// Starts a program; Err = Windows' error code.
fn spawn(exe: &Path, cmd: &str, no_window: bool) -> Result<OwnedHandle, u32> {
    let app = wide_os(exe.as_os_str());
    let mut cmdline = wide(cmd);
    let dir = exe.parent().map(|d| wide_os(d.as_os_str()));
    unsafe {
        let mut si: STARTUPINFOW = std::mem::zeroed();
        si.cb = std::mem::size_of::<STARTUPINFOW>() as u32;
        let mut pi: PROCESS_INFORMATION = std::mem::zeroed();
        let flags = CREATE_UNICODE_ENVIRONMENT | if no_window { CREATE_NO_WINDOW } else { 0 };
        let ok = CreateProcessW(
            app.as_ptr(),
            cmdline.as_mut_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            0,
            flags,
            std::ptr::null(),
            dir.as_ref().map(|d| d.as_ptr()).unwrap_or(std::ptr::null()),
            &si,
            &mut pi,
        );
        if ok == 0 {
            return Err(GetLastError());
        }
        CloseHandle(pi.hThread);
        Ok(OwnedHandle(pi.hProcess))
    }
}

/// The self-check run of any FastViewer exe (2.0's "Go back to FastViewer 1.33" checks the kept 1.x copy with it):
/// what it answered ("FastViewer 1.33.0 ok 0x8664"), or why not.
pub fn selfcheck(exe: &Path, ms: u32) -> Result<String, String> {
    let answer = std::env::temp_dir().join(format!("FastViewer2-selfcheck-{}.txt", util::random_hex()));
    let r = run_selfcheck(exe, &answer, ms);
    let _ = std::fs::remove_file(&answer);
    r
}

/// Starts `exe` with the update hand-over (`--fv-updated <pid>-<token> --fv-updated-old <old> <args>`) and waits like
/// `Installed::launch` until it says it is up. Nothing is put back here: the caller does that on Err (2.0's "Go back
/// to FastViewer 1.33" keeps its own files). 1.33 answers this hand-over and never deletes `old`.
pub fn start_handover(exe: &Path, old: &Path, args: &[String], opt: &LaunchOptions) -> Result<Started, String> {
    let token = format!("{}-{}", unsafe { GetCurrentProcessId() }, util::random_hex());
    let ev_name = wide(&event_name(&token));
    let ev = unsafe { CreateEventW(std::ptr::null(), 1, 0, ev_name.as_ptr()) };
    if ev.is_null() {
        return Err("couldn't make the start signal".into());
    }
    let _ev = OwnedHandle(ev);
    let mut cmd = format!("{} {} {} {} {}", util::quote_arg(&exe.to_string_lossy()), UPDATED_FLAG, token, UPDATED_OLD_FLAG, util::quote_arg(&old.to_string_lossy()));
    for a in args {
        cmd.push(' ');
        cmd.push_str(&util::quote_arg(a));
    }
    let proc = spawn(exe, &cmd, opt.no_window).map_err(|c| format!("Windows didn't start it (error {c})"))?;
    let handles = [ev, proc.0];
    match unsafe { WaitForMultipleObjects(2, handles.as_ptr(), 0, opt.wait_ms) } {
        0 => Ok(Started::Ready),
        1 => {
            if unsafe { WaitForSingleObject(ev, 0) } == WAIT_OBJECT_0 {
                return Ok(Started::Ready);
            }
            let mut code = 0u32;
            unsafe { GetExitCodeProcess(proc.0, &mut code) };
            Err(format!("it closed at once (exit code {code:#x})"))
        }
        _ => Ok(Started::Slow),
    }
}

/// Runs `<new exe> --fv-selfcheck <answer>` without a window and returns what it wrote.
fn run_selfcheck(exe: &Path, answer: &Path, ms: u32) -> Result<String, String> {
    let _ = std::fs::remove_file(answer);
    let cmd = format!("{} {} {}", util::quote_arg(&exe.to_string_lossy()), SELFCHECK_FLAG, util::quote_arg(&answer.to_string_lossy()));
    let p = spawn(exe, &cmd, true).map_err(|c| format!("Windows didn't start it (error {c})"))?;
    let r = unsafe { WaitForSingleObject(p.0, ms) };
    if r != WAIT_OBJECT_0 {
        unsafe { TerminateProcess(p.0, 1) };
        return Err(format!("the self-check didn't finish in {} s", ms / 1000));
    }
    let mut code = 0u32;
    unsafe { GetExitCodeProcess(p.0, &mut code) };
    match std::fs::read_to_string(answer) {
        Ok(t) => Ok(t),
        Err(_) => Err(format!("the self-check closed without answering (exit code {code:#x})")),
    }
}

/// Tests' control: the roll-back as it was (one move, nothing after it).
pub static ROLL_BACK_ONCE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[cfg(test)]
mod tests {
    use super::*;

    fn installed(dir: &Path) -> Installed {
        std::fs::create_dir_all(dir).unwrap();
        let exe = dir.join("FastViewer.exe");
        std::fs::write(&exe, b"new").unwrap();
        std::fs::write(sibling(&exe, ".old"), b"old").unwrap();
        Installed { old: sibling(&exe, ".old"), exe, version: Version::parse("2.0.1").unwrap(), previous: Version::parse("2.0.0").unwrap(), state_file: None }
    }

    /// The old file held by another program while the roll-back runs: a FastViewer.exe must be there afterwards.
    #[test]
    fn roll_back_always_leaves_an_exe() {
        use std::os::windows::fs::OpenOptionsExt;
        let base = std::env::temp_dir().join(format!("fvsys-rollback-{}", util::random_hex()));
        // readable but not movable (share read only): the old version is copied back
        let i = installed(&base.join("a"));
        let hold = std::fs::OpenOptions::new().read(true).share_mode(1).open(&i.old).unwrap();
        assert!(i.roll_back().is_ok());
        assert_eq!(std::fs::read(&i.exe).unwrap(), b"old");
        drop(hold);
        // not even readable (no sharing): the new version goes back to its place, and the error says where the old is
        let i = installed(&base.join("b"));
        let hold = std::fs::OpenOptions::new().read(true).share_mode(0).open(&i.old).unwrap();
        let r = i.roll_back();
        assert!(r.is_err());
        assert_eq!(std::fs::read(&i.exe).unwrap(), b"new");
        drop(hold);
        assert_eq!(std::fs::read(&i.old).unwrap(), b"old");
        // the control: as it was, no FastViewer.exe is left
        let i = installed(&base.join("c"));
        let hold = std::fs::OpenOptions::new().read(true).share_mode(0).open(&i.old).unwrap();
        ROLL_BACK_ONCE.store(true, std::sync::atomic::Ordering::Relaxed);
        let r = i.roll_back();
        ROLL_BACK_ONCE.store(false, std::sync::atomic::Ordering::Relaxed);
        assert!(r.is_err() && !i.exe.exists(), "the control must leave no exe");
        drop(hold);
        // nothing in the way: the plain case still works
        let i = installed(&base.join("d"));
        assert!(i.roll_back().is_ok());
        assert_eq!(std::fs::read(&i.exe).unwrap(), b"old");
        assert!(!i.old.exists());
        let _ = std::fs::remove_dir_all(&base);
    }
    #[test]
    fn trust() {
        let s = Source::github();
        assert!(s.trusted("https://github.com/real4tk/FastViewer/releases/download/v2.0.0/FastViewer-2.0.0.zip"));
        assert!(s.trusted("https://GitHub.com/real4tk/FastViewer/releases/download/v2.0.0/FastViewer-2.0.0.zip"));
        assert!(!s.trusted("https://github.com/other/FastViewer/releases/download/v2.0.0/FastViewer-2.0.0.zip"));
        assert!(!s.trusted("https://github.com/real4tk/FastViewer/releases/download/../../x.zip"));
        assert!(!s.trusted("http://github.com/real4tk/FastViewer/releases/download/v2/x.zip"));
        assert!(!s.trusted("https://github.com.evil.com/real4tk/FastViewer/releases/download/v2/x.zip"));
        assert!(s.redirect_ok(&Url::parse("https://release-assets.githubusercontent.com/x").unwrap()));
        assert!(!s.redirect_ok(&Url::parse("http://release-assets.githubusercontent.com/x").unwrap()));
        assert!(!s.redirect_ok(&Url::parse("https://evilgithubusercontent.com/x").unwrap()));
        assert!(!s.redirect_ok(&Url::parse("https://githubusercontent.com.evil.org/x").unwrap()));
    }
    #[test]
    fn due() {
        assert!(is_due(true, None, 1000));
        assert!(!is_due(false, None, 1000));
        assert!(!is_due(true, Some(1000), 1000 + 19 * 3600));
        assert!(is_due(true, Some(1000), 1000 + 20 * 3600));
        assert!(is_due(true, Some(5000), 1000)); // clock went back
        let now = util::now_unix();
        assert_eq!(ticks_to_unix(unix_to_ticks(now)), Some(now));
        assert_eq!(ticks_to_unix(0), None);
    }
    #[test]
    fn args() {
        let a: Vec<String> = ["x.exe", "--fv-updated", "123-abc", "--fv-updated-old", "C:\\a\\x.exe.old", "C:\\v.mp4"].iter().map(|s| s.to_string()).collect();
        let r = arrival_from(&a).unwrap();
        assert_eq!(r.old_pid, 123);
        assert_eq!(r.old_exe.unwrap().to_string_lossy(), "C:\\a\\x.exe.old");
        assert_eq!(strip_update_args(&a), vec!["x.exe".to_string(), "C:\\v.mp4".to_string()]);
    }
    #[test]
    fn unescape() {
        assert_eq!(url_unescape("v2.0.0%2Bx"), "v2.0.0+x");
        assert_eq!(url_unescape("a%"), "a%");
        assert_eq!(url_escape("v2.0.0-beta.1"), "v2.0.0-beta.1");
    }
}

// ======================== Tests from the second code review (27 Dec 2026) ========================
// ============================================================================================================
#[cfg(test)]
mod s1_updater {
    use super::*;
    use std::os::windows::fs::OpenOptionsExt;
    use std::sync::atomic::Ordering;

    fn folder(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join("fv-review2").join(format!("s1-{name}-{}", util::random_hex()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn new_one(exe: &Path) -> Downloaded {
        Downloaded { new_exe: sibling(exe, ".new"), version: Version::parse("2.0.1").unwrap(), sha256: String::new(), checks: Vec::new() }
    }

    fn updater_for(exe: &Path) -> Updater {
        let mut up = Updater::new("2.0.0");
        up.exe = exe.to_path_buf();
        up.state_file = None;
        up
    }

    /// NEW-1: the new FastViewer.exe is gone when it should be rolled back (a virus scanner took it away after the swap).
    /// Should: the old version is put back. Now: roll_back stops at its first move, and there is no FastViewer.exe.
    #[test]
    fn s1_new1_roll_back_when_the_new_exe_was_taken_away() {
        let d = folder("new1");
        let exe = d.join("FastViewer.exe");
        let old = sibling(&exe, ".old");
        std::fs::write(&old, b"good").unwrap();
        let i = Installed { exe: exe.clone(), old, version: Version::parse("2.0.1").unwrap(), previous: Version::parse("2.0.0").unwrap(), state_file: None };
        let r = i.roll_back();
        println!("roll_back: {r:?}; FastViewer.exe there: {}", exe.exists());
        assert!(exe.exists(), "no FastViewer.exe after the roll-back");
        assert_eq!(std::fs::read(&exe).unwrap(), b"good");
    }

    /// A7 (first half): the .new is held for half a second (a virus scanner). Should: the update waits and succeeds
    /// (1.33 tries 10 times). Now: Err(InUse) at once.
    #[test]
    fn s1_a7_new_exe_held_for_a_moment() {
        let d = folder("a7a");
        let exe = d.join("FastViewer.exe");
        std::fs::write(&exe, b"old").unwrap();
        std::fs::write(sibling(&exe, ".new"), b"new").unwrap();
        let hold = std::fs::OpenOptions::new().read(true).share_mode(1).open(sibling(&exe, ".new")).unwrap();
        let t = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(500));
            drop(hold);
        });
        let r = updater_for(&exe).install(new_one(&exe));
        t.join().unwrap();
        println!("install: {r:?}");
        assert!(r.is_ok(), "a file held for half a second fails the update");
        assert_eq!(std::fs::read(&exe).unwrap(), b"new");
    }

    /// A7 (second half): "Try again" after a put-back that failed: no FastViewer.exe, only .old. Should: whatever the
    /// second try gives, a FastViewer.exe is there afterwards. Now: none (and .old is deleted or moved further away).
    #[test]
    fn s1_a7_try_again_without_an_exe() {
        let d = folder("a7b");
        let exe = d.join("FastViewer.exe");
        std::fs::write(sibling(&exe, ".old"), b"good").unwrap();
        std::fs::write(sibling(&exe, ".new"), b"new").unwrap();
        let r = updater_for(&exe).install(new_one(&exe));
        let left: Vec<String> = std::fs::read_dir(&d).unwrap().flatten().map(|e| file_name(&e.path())).collect();
        println!("install: {r:?}; in the folder: {left:?}");
        assert!(exe.exists(), "no FastViewer.exe after trying again; left: {left:?}");
    }

    /// One file, stored, as a zip.
    fn zip_of(name: &str, data: &[u8]) -> Vec<u8> {
        let (crc, n) = (crate::zip::crc32(data), data.len() as u32);
        let mut z: Vec<u8> = Vec::new();
        let w16 = |z: &mut Vec<u8>, v: u16| z.extend_from_slice(&v.to_le_bytes());
        let w32 = |z: &mut Vec<u8>, v: u32| z.extend_from_slice(&v.to_le_bytes());
        w32(&mut z, 0x0403_4b50);
        for v in [20u16, 0, 0, 0, 0] {
            w16(&mut z, v); // version, flags, method (stored), time, date
        }
        for v in [crc, n, n] {
            w32(&mut z, v);
        }
        w16(&mut z, name.len() as u16);
        w16(&mut z, 0);
        z.extend_from_slice(name.as_bytes());
        z.extend_from_slice(data);
        let cd = z.len() as u32;
        w32(&mut z, 0x0201_4b50);
        for v in [20u16, 20, 0, 0, 0, 0] {
            w16(&mut z, v); // made by, needs, flags, method, time, date
        }
        for v in [crc, n, n] {
            w32(&mut z, v);
        }
        for v in [name.len() as u16, 0, 0, 0, 0] {
            w16(&mut z, v); // name, extra, comment, disk, internal attributes
        }
        w32(&mut z, 0); // external attributes
        w32(&mut z, 0); // offset of the local header
        z.extend_from_slice(name.as_bytes());
        let cd_size = z.len() as u32 - cd;
        w32(&mut z, 0x0605_4b50);
        for v in [0u16, 0, 1, 1] {
            w16(&mut z, v);
        }
        w32(&mut z, cd_size);
        w32(&mut z, cd);
        w16(&mut z, 0);
        z
    }

    /// Serves `body` once on 127.0.0.1; returns the port.
    fn serve_once(body: Vec<u8>) -> u16 {
        use std::io::Read;
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let (mut got, mut b) = (Vec::new(), [0u8; 2048]);
            while !got.windows(4).any(|w| w == b"\r\n\r\n") {
                let n = s.read(&mut b).unwrap();
                if n == 0 {
                    return;
                }
                got.extend_from_slice(&b[..n]);
            }
            let head = format!("HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
            s.write_all(head.as_bytes()).unwrap();
            s.write_all(&body).unwrap();
        });
        port
    }

    /// A2 (needs FV_EXE): Cancel clicked while the downloaded zip is being checked. Should: Err(Cancelled), no .new
    /// left. Now: Ok, and system.rs goes on to install it.
    #[test]
    fn s1_a2_cancel_while_checking() {
        let Some(app) = std::env::var_os("FV_EXE").map(PathBuf::from) else {
            println!("SKIPPED: set FV_EXE to a built FastViewer2.exe");
            return;
        };
        let version = Version::parse(&pe::read(&app).unwrap().product_version.expect("an exe with a version")).unwrap();
        let zip = zip_of("FastViewer.exe", &std::fs::read(&app).unwrap());
        let size = zip.len() as u64;
        let port = serve_once(zip);
        let d = folder("a2");
        let exe = d.join("FastViewer.exe");
        let mut up = updater_for(&exe);
        up.source = Source::local_test(port);
        up.temp_dir = d.join("temp");
        std::fs::create_dir_all(&up.temp_dir).unwrap();
        let v = version.short();
        let rel = Release {
            tag: format!("v{v}"),
            prerelease: false,
            zip_name: format!("FastViewer-{v}.zip"),
            zip_url: format!("{}v{v}/FastViewer-{v}.zip", up.source.download_prefix()),
            size: Some(size),
            sha256: None,
            notes: String::new(),
            page_url: String::new(),
            via: Via::Api,
            failed_before: false,
            version,
        };
        let cancel = AtomicBool::new(false);
        let r = up.download(
            &rel,
            &mut |p: Progress| {
                if p.stage == Stage::Checking {
                    cancel.store(true, Ordering::Relaxed); // the user clicks Cancel now
                }
            },
            Some(&cancel),
        );
        println!("download: {:?}", r.as_ref().map(|d| d.checks.clone()));
        assert!(matches!(r, Err(SysError::Cancelled)), "Cancel was ignored");
        assert!(!sibling(&exe, ".new").exists(), "the .new is still there");
    }

    /// A5 (needs FV_EXE): the app started with half a surrogate pair on its command line, as Explorer's "%1" gives it for
    /// such a file name (both go through CreateProcessW's UTF-16 text). In self-check mode, so no window either way.
    /// Should: the self-check answers. Now: exit code 0xC0000409, no answer. RUN ALONE (Windows may take a few seconds
    /// to write its crash report).
    #[test]
    fn s1_a5_half_a_surrogate_pair() {
        use std::os::windows::ffi::OsStringExt;
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn SetErrorMode(mode: u32) -> u32;
        }
        let Some(app) = std::env::var_os("FV_EXE").map(PathBuf::from) else {
            println!("SKIPPED: set FV_EXE to a built FastViewer2.exe");
            return;
        };
        unsafe { SetErrorMode(0x0001 | 0x0002) }; // (the started program takes it over: no Windows error box)
        let d = folder("a5");
        let name = std::ffi::OsString::from_wide(&[0x61, 0xD83D, 0x2E, 0x6A, 0x70, 0x67]); // "a<half>.jpg"
        // Windows and NTFS take the name as it is:
        std::fs::write(d.join(&name), b"x").unwrap();
        assert!(d.join(&name).is_file());
        let run = |with: bool| {
            let answer = d.join(format!("answer-{with}.txt"));
            let mut c = std::process::Command::new(&app);
            c.arg(SELFCHECK_FLAG).arg(&answer);
            if with {
                c.arg(d.join(&name));
            }
            let s = c.status().unwrap();
            println!("odd name {with}: exit {:#x}, answered {}", s.code().unwrap_or(0), answer.is_file());
            answer.is_file()
        };
        assert!(run(false), "the control: without the odd name it answers");
        assert!(run(true), "with the odd name FastViewer closed at once");
    }
}

// ============================================================================================================
