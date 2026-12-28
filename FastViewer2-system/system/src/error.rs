// Every error this crate gives back, with the sentence the app shows (`plain()`) and the detail it logs (`detail()`).
// The plain sentences follow 1.x's wording where 1.x had one ("GitHub is busy right now. FastViewer will try again
// later.", "Windows doesn't allow changing files in FastViewer's folder. Download the new zip instead.").

use std::fmt;

#[derive(Debug, Clone, PartialEq)]
pub enum SysError {
    /// No connection at all: the name didn't resolve or nothing answered.
    Offline(String),
    /// GitHub (or the test server) took too long.
    Timeout,
    /// GitHub refused (403/429: its 60-an-hour limit for one internet connection), on the API and the page alike.
    GitHubBusy,
    /// An HTTP status other than 200 (and not a refusal).
    Server(u32),
    /// The secure connection couldn't be made (a clock far off, a proxy breaking HTTPS).
    Secure(String),
    /// The address isn't one of FastViewer's own release downloads (or a redirect went somewhere else).
    Untrusted(String),
    /// Nothing usable on the release list (no release with a FastViewer zip).
    NoRelease,
    /// The download is damaged: too short, wrong checksum, broken zip, no exe inside, wrong exe. Detail in the text.
    BrokenDownload(String),
    /// The new exe didn't run on this PC (the self-check before the swap, or the start after it). `.0` = detail,
    /// `.1` = the version FastViewer stays at.
    WontRun(String, String),
    /// Not enough room. `place` is a drive ("C:"), `needed` / `free` in bytes.
    DiskFull { place: String, needed: u64, free: u64 },
    /// Windows refused to change a file or registry key (Program Files, a read-only folder, a locked-down PC).
    NoPermission(String),
    /// A file FastViewer must replace is held by another program.
    InUse(String),
    /// The caller cancelled.
    Cancelled,
    /// Something in the registry failed (the operation and the Windows error code).
    Registry(String, u32),
    /// Any other file error (operation + detail).
    Io(String),
    /// Anything else.
    Other(String),
}

impl SysError {
    /// One or two sentences for a message in the app. No codes, no paths.
    pub fn plain(&self) -> String {
        match self {
            SysError::Offline(_) => "No internet connection. Check it and try again.".into(),
            SysError::Timeout => "GitHub didn't answer in time. Try again later.".into(),
            SysError::GitHubBusy => "GitHub is busy right now. Try again later.".into(),
            SysError::Server(code) => format!("GitHub had a problem (error {code}). Try again later."),
            SysError::Secure(_) => {
                "Couldn't make a secure connection to GitHub. Check that your PC's date and time are right.".into()
            }
            SysError::Untrusted(_) => {
                "The update didn't come from FastViewer's own GitHub page, so it wasn't downloaded.".into()
            }
            SysError::NoRelease => "No FastViewer update was found on GitHub.".into(),
            SysError::BrokenDownload(_) => {
                "The download was damaged, so nothing was changed. Try again.".into()
            }
            SysError::WontRun(_, stays) => {
                format!("The new version didn't start on this PC, so you still have version {stays}.")
            }
            SysError::DiskFull { place, needed, free } => {
                let more = needed.saturating_sub(*free);
                format!("The update needs {} more free space on {place}. Free up some space and try again.", size_words(more.max(1)))
            }
            SysError::NoPermission(_) => {
                "Windows doesn't allow changing files in FastViewer's folder. Download the new zip from GitHub instead.".into()
            }
            SysError::InUse(_) => "Another app is using FastViewer's file. Close it and try again.".into(),
            SysError::Cancelled => "Update canceled.".into(),
            SysError::Registry(_, code) if *code == crate::ffi::ERROR_ACCESS_DENIED => {
                "Windows didn't allow the change on this PC.".into()
            }
            SysError::Registry(..) => "Windows reported an error. Try again.".into(),
            SysError::Io(_) => "A file couldn't be written. Try again in a moment.".into(),
            SysError::Other(_) => "Something went wrong. Try again in a moment.".into(),
        }
    }

    /// The plain sentence plus whatever detail there is, for logs and test output.
    pub fn detail(&self) -> String {
        let extra = match self {
            SysError::Offline(d) | SysError::Secure(d) | SysError::Untrusted(d) | SysError::BrokenDownload(d) => d.clone(),
            SysError::WontRun(d, _) | SysError::NoPermission(d) | SysError::InUse(d) | SysError::Io(d) | SysError::Other(d) => d.clone(),
            SysError::Registry(op, code) => format!("{op} (Windows error {code})"),
            SysError::DiskFull { needed, free, .. } => format!("needed {needed} bytes, free {free}"),
            SysError::Server(code) => format!("HTTP {code}"),
            _ => String::new(),
        };
        if extra.is_empty() { self.kind().to_string() } else { format!("{}: {extra}", self.kind()) }
    }

    /// A short name for tests and logs ("BrokenDownload").
    pub fn kind(&self) -> &'static str {
        match self {
            SysError::Offline(_) => "Offline",
            SysError::Timeout => "Timeout",
            SysError::GitHubBusy => "GitHubBusy",
            SysError::Server(_) => "Server",
            SysError::Secure(_) => "Secure",
            SysError::Untrusted(_) => "Untrusted",
            SysError::NoRelease => "NoRelease",
            SysError::BrokenDownload(_) => "BrokenDownload",
            SysError::WontRun(..) => "WontRun",
            SysError::DiskFull { .. } => "DiskFull",
            SysError::NoPermission(_) => "NoPermission",
            SysError::InUse(_) => "InUse",
            SysError::Cancelled => "Cancelled",
            SysError::Registry(..) => "Registry",
            SysError::Io(_) => "Io",
            SysError::Other(_) => "Other",
        }
    }

    /// True when trying again later by itself makes sense (1.x's quiet retry after half an hour).
    pub fn retry_later(&self) -> bool {
        matches!(self, SysError::Offline(_) | SysError::Timeout | SysError::GitHubBusy | SysError::Server(_))
    }

    /// A file error in plain categories: full disk, no permission, in use, else Io.
    pub fn from_io(what: &str, e: &std::io::Error, place: &std::path::Path) -> SysError {
        let code = e.raw_os_error().unwrap_or(0) as u32;
        match code {
            crate::ffi::ERROR_DISK_FULL | crate::ffi::ERROR_HANDLE_DISK_FULL => {
                SysError::DiskFull { place: drive_of(place), needed: 1, free: 0 }
            }
            crate::ffi::ERROR_ACCESS_DENIED => SysError::NoPermission(format!("{what}: {e}")),
            crate::ffi::ERROR_SHARING_VIOLATION => SysError::InUse(format!("{what}: {e}")),
            _ => SysError::Io(format!("{what}: {e}")),
        }
    }
}

impl fmt::Display for SysError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.plain())
    }
}

impl std::error::Error for SysError {}

/// "C:" for C:\anything, else the path's first part.
pub fn drive_of(p: &std::path::Path) -> String {
    let s = p.to_string_lossy();
    let b = s.as_bytes();
    if b.len() >= 2 && b[1] == b':' { s[..2].to_uppercase() } else { s.split('\\').take(4).collect::<Vec<_>>().join("\\") }
}

/// "3 MB", "850 KB".
pub fn size_words(bytes: u64) -> String {
    if bytes >= 10 * 1024 * 1024 {
        format!("{} MB", bytes.div_ceil(1024 * 1024))
    } else if bytes >= 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else {
        format!("{} KB", bytes.div_ceil(1024).max(1))
    }
}
