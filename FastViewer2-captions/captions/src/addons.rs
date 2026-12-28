// 1.x's add-on folders, used exactly as 1.x left them (%LOCALAPPDATA%\FastViewer\<Id>; "installed.txt" marks one
// whole, Addons.cs). Nothing here downloads or changes them: phase 4c's Settings cards do the downloading.
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AddonId {
    /// whisper.cpp b5454 (whisper-cli.exe + dlls) + ggml-small-q5_1.bin, 190 MB.
    Whisper,
    /// ggml-large-v3-turbo-q5_0.bin next to the small one, 547 MB; used instead of the small one when there.
    WhisperLarge,
    /// transcribe.cpp v0.4.2 (transcribe.dll + ggml) + Parakeet TDT 0.6B v3 Q8_0, 758 MB.
    Parakeet,
    /// llama.cpp b12418 (llama-server.exe) + Hy-MT2-1.8B Q4_K_M, 1.17 GB.
    Translate,
    /// 1.x's "Smooth": RIFE (rife-ncnn-vulkan 20221029, model 4.6) + ffmpeg.exe, ~48 MB; four files fetched out of
    /// RIFE's 431 MB release zip (phase 5). 2.0 uses only RIFE; ffmpeg.exe is fetched too so 1.x counts it as there.
    Smooth,
    /// 1.34's "Dictionary": fvdict.exe + dict.db (Wiktionary, Russian and English) for the clickable words, 50 MB.
    Dictionary,
}

impl AddonId {
    pub fn folder(self) -> &'static str {
        match self {
            AddonId::Whisper => "Whisper",
            AddonId::WhisperLarge => "WhisperLarge",
            AddonId::Parakeet => "Parakeet",
            AddonId::Translate => "Translate",
            AddonId::Smooth => "Smooth",
            AddonId::Dictionary => "Dictionary",
        }
    }
    /// The files that must be there (1.x's Addon.Needs).
    pub fn needs(self) -> &'static [&'static str] {
        match self {
            AddonId::Whisper => &["whisper-cli.exe", "model.bin"],
            AddonId::WhisperLarge => &["model.bin"],
            AddonId::Parakeet => &["transcribe.dll", "model.gguf"],
            AddonId::Translate => &["llama-server.exe", "model.gguf"],
            AddonId::Smooth => &["ffmpeg.exe", "rife\\rife-ncnn-vulkan.exe", "rife\\vcomp140.dll", "rife\\rife-v4.6\\flownet.bin", "rife\\rife-v4.6\\flownet.param"],
            AddonId::Dictionary => &["fvdict.exe", "dict.db"],
        }
    }
    /// What it's called in messages (1.x's card titles).
    pub fn title(self) -> &'static str {
        match self {
            AddonId::Whisper => "Automatic captions",
            AddonId::WhisperLarge => "Better quality captions",
            AddonId::Parakeet => "Faster captions (Parakeet)",
            AddonId::Translate => "English translation",
            AddonId::Smooth => "Smoother video",
            AddonId::Dictionary => "Word dictionary",
        }
    }
    /// An add-on whose data gets newer names its edition (1.34's Addon.Edition), a word its installed.txt holds (the
    /// zip's name is in the address it lists): an older copy counts as not installed, but `outdated`.
    pub fn edition(self) -> Option<&'static str> {
        match self {
            // (2: reads the sentence, marks the meaning that fits, trusted examples)
            AddonId::Dictionary => Some("fvdict-data-2"),
            _ => None,
        }
    }
    /// Size of 1.x's download, megabytes (for the "needs a download" message).
    pub fn megabytes(self) -> u32 {
        match self {
            AddonId::Whisper => 190,
            AddonId::WhisperLarge => 547,
            AddonId::Parakeet => 758,
            AddonId::Translate => 1170,
            AddonId::Smooth => 47,
            AddonId::Dictionary => 50,
        }
    }
}

/// Where the add-ons live.
#[derive(Clone, Debug)]
pub struct Addons {
    pub root: PathBuf,
}

impl Default for Addons {
    fn default() -> Addons {
        let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
        Addons { root: local.join("FastViewer") }
    }
}

impl Addons {
    pub fn at(root: &Path) -> Addons {
        Addons { root: root.to_path_buf() }
    }
    pub fn dir(&self, a: AddonId) -> PathBuf {
        self.root.join(a.folder())
    }
    pub fn file(&self, a: AddonId, name: &str) -> PathBuf {
        self.dir(a).join(name)
    }
    pub fn installed(&self, a: AddonId) -> bool {
        self.file(a, "installed.txt").is_file() && a.needs().iter().all(|n| self.file(a, n).is_file()) && self.edition_ok(a)
    }
    fn edition_ok(&self, a: AddonId) -> bool {
        a.edition().is_none_or(|e| std::fs::read(self.file(a, "installed.txt")).is_ok_and(|b| String::from_utf8_lossy(&b).contains(e)))
    }
    /// An older edition is there: an update is offered instead of a download.
    pub fn outdated(&self, a: AddonId) -> bool {
        a.edition().is_some() && self.file(a, "installed.txt").is_file() && !self.installed(a)
    }
    /// The Whisper model in use: the large one when it's there (1.x's Whisper.UsesLarge).
    pub fn whisper_model(&self) -> PathBuf {
        if self.installed(AddonId::WhisperLarge) { self.file(AddonId::WhisperLarge, "model.bin") } else { self.file(AddonId::Whisper, "model.bin") }
    }
    pub fn uses_large(&self) -> bool {
        self.installed(AddonId::WhisperLarge)
    }
    /// One line per add-on: installed or what's missing (the morning report, the error report).
    pub fn report(&self) -> Vec<String> {
        [AddonId::Whisper, AddonId::WhisperLarge, AddonId::Parakeet, AddonId::Translate, AddonId::Dictionary]
            .iter()
            .map(|&a| {
                if self.installed(a) {
                    format!("{}: installed in {}", a.folder(), self.dir(a).display())
                } else {
                    let missing: Vec<&str> = std::iter::once("installed.txt").chain(a.needs().iter().copied()).filter(|n| !self.file(a, n).is_file()).collect();
                    format!("{}: NOT installed (missing {})", a.folder(), missing.join(", "))
                }
            })
            .collect()
    }
}

/// The graphics card verdict of 1.x's Tools.cs GpuVerdict (registry: display adapters and their memory, Vulkan
/// present): 2 fine, 1 slow (built-in graphics, 2-3.5 GB), 0 too weak / none / no Vulkan. Translation runs on the
/// graphics card at level 2.
#[derive(Clone, Debug, Default)]
pub struct Gpu {
    pub name: String,
    pub megabytes: u64,
    pub level: u8,
}

pub fn gpu() -> Gpu {
    use windows::Win32::System::Registry::*;
    use windows::core::*;
    let mut v = Gpu::default();
    let sys = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("C:\\Windows"));
    let vulkan = sys.join("System32").join("vulkan-1.dll").is_file();
    let skip = regex::Regex::new(r"(?i)Microsoft Basic|Remote|Virtual|Parsec|Mirror|IddCx|Meta |Citrix").unwrap();
    let builtin = |n: &str| regex::Regex::new(r"(?i)Intel.*(HD|UHD|Iris)|Radeon\(TM\) Graphics|Radeon Graphics|Vega \d").unwrap().is_match(n);
    let score = |n: &str, mb: u64| if builtin(n) { mb / 16 } else { mb + 1 };
    unsafe {
        let mut cls = HKEY::default();
        if RegOpenKeyExW(HKEY_LOCAL_MACHINE, w!("SYSTEM\\CurrentControlSet\\Control\\Class\\{4d36e968-e325-11ce-bfc1-08002be10318}"), None, KEY_READ, &mut cls).is_ok() {
            for i in 0..32u32 {
                let mut name = [0u16; 64];
                let mut len = name.len() as u32;
                if RegEnumKeyExW(cls, i, Some(PWSTR(name.as_mut_ptr())), &mut len, None, None, None, None).is_err() {
                    break;
                }
                if len != 4 {
                    continue;
                }
                let sub = HSTRING::from_wide(&name[..len as usize]);
                let mut k = HKEY::default();
                if RegOpenKeyExW(cls, &sub, None, KEY_READ, &mut k).is_err() {
                    continue;
                }
                let desc = reg_string(k, w!("DriverDesc"));
                let mut bytes = reg_u64(k, w!("HardwareInformation.qwMemorySize"));
                if bytes == 0 {
                    bytes = reg_u64(k, w!("HardwareInformation.MemorySize"));
                }
                let _ = RegCloseKey(k);
                let Some(desc) = desc else { continue };
                if desc.is_empty() || skip.is_match(&desc) {
                    continue;
                }
                let mb = bytes >> 20;
                if v.name.is_empty() || score(&desc, mb) > score(&v.name, v.megabytes) {
                    v.name = desc;
                    v.megabytes = mb;
                }
            }
            let _ = RegCloseKey(cls);
        }
    }
    v.level = if v.name.is_empty() || !vulkan {
        0
    } else if builtin(&v.name) || (1800..3600).contains(&v.megabytes) {
        1
    } else if v.megabytes < 1800 {
        0
    } else {
        2
    };
    v
}

unsafe fn reg_string(k: windows::Win32::System::Registry::HKEY, name: windows::core::PCWSTR) -> Option<String> {
    use windows::Win32::System::Registry::*;
    let mut buf = [0u16; 256];
    let mut size = (buf.len() * 2) as u32;
    let mut kind = REG_VALUE_TYPE::default();
    unsafe { RegQueryValueExW(k, name, None, Some(&mut kind), Some(buf.as_mut_ptr() as *mut u8), Some(&mut size)) }.ok().ok()?;
    let n = (size as usize / 2).min(buf.len());
    Some(String::from_utf16_lossy(&buf[..n]).trim_end_matches('\0').to_string())
}

unsafe fn reg_u64(k: windows::Win32::System::Registry::HKEY, name: windows::core::PCWSTR) -> u64 {
    use windows::Win32::System::Registry::*;
    let mut buf = [0u8; 16];
    let mut size = buf.len() as u32;
    let mut kind = REG_VALUE_TYPE::default();
    if unsafe { RegQueryValueExW(k, name, None, Some(&mut kind), Some(buf.as_mut_ptr()), Some(&mut size)) }.is_err() {
        return 0;
    }
    match size {
        8.. => u64::from_le_bytes(buf[..8].try_into().unwrap()),
        4..=7 => u32::from_le_bytes(buf[..4].try_into().unwrap()) as u64,
        _ => 0,
    }
}
