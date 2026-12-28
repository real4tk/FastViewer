// Puts the icon (resource id 1: the window, the taskbar, Alt+Tab, the tray and Explorer use it) and the version
// resource into the exe. The updater refuses an exe without VERSIONINFO (ProductName "FastViewer", ProductVersion =
// the release's version), so 1.33's and 2.0's updaters can check a download before trusting it.
// rc.exe comes from the Windows 10/11 SDK that the MSVC build tools bring; no rc.exe = a build without either.
use std::path::PathBuf;

/// VERSIONINFO for FastViewer (copied from FastViewer2-system\fakeapp\build.rs). `version` = "2.0.0-beta.1"
/// (ProductVersion keeps the whole text; the numeric FILEVERSION gets the numbers only).
fn version_rc(version: &str, file_name: &str, comments: &str) -> String {
    let nums: Vec<u32> = version.split(['-', '+']).next().unwrap_or("0").split('.').map(|n| n.parse().unwrap_or(0)).chain(std::iter::repeat(0)).take(4).collect();
    let n = format!("{},{},{},{}", nums[0], nums[1], nums[2], nums[3]);
    format!(
        r#"1 VERSIONINFO
FILEVERSION {n}
PRODUCTVERSION {n}
FILEFLAGSMASK 0x3fL
FILEFLAGS 0x0L
FILEOS 0x40004L
FILETYPE 0x1L
FILESUBTYPE 0x0L
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904b0"
    BEGIN
      VALUE "CompanyName", "real4tk"
      VALUE "FileDescription", "FastViewer"
      VALUE "FileVersion", "{version}"
      VALUE "InternalName", "FastViewer"
      VALUE "LegalCopyright", "MIT License"
      VALUE "OriginalFilename", "{file_name}"
      VALUE "ProductName", "FastViewer"
      VALUE "ProductVersion", "{version}"
      VALUE "Comments", "{comments}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#
    )
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=res/app.rc");
    println!("cargo:rerun-if-changed=res/FastViewer2.ico");
    // Windows N without the Media Feature Pack has no mfplat.dll / mfreadwrite.dll: loaded when first used instead
    // of at start, so FastViewer can start and say so (system::media_check, READINESS S13)
    for dll in ["mfplat.dll", "mfreadwrite.dll"] {
        println!("cargo:rustc-link-arg-bins=/DELAYLOAD:{dll}");
    }
    println!("cargo:rustc-link-arg-bins=delayimp.lib");
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    // a release build without the version resource can't be updated to (both updaters refuse such an exe) and has no
    // icon: it fails here instead of only warning (READINESS S12). FV_ALLOW_NO_RC=1 builds one anyway.
    let release = std::env::var("PROFILE").as_deref() == Ok("release") && std::env::var_os("FV_ALLOW_NO_RC").is_none();
    println!("cargo:rerun-if-env-changed=FV_VERSION");
    println!("cargo:rerun-if-env-changed=FV_ALLOW_NO_RC");
    let Some(rc) = find_rc() else {
        if release {
            panic!("rc.exe not found (Windows SDK): a release exe needs its icon and version resource");
        }
        println!("cargo:warning=rc.exe not found: no icon or version in the exe");
        return;
    };
    // one .rc: the icon (absolute path) + the version
    let ico = std::env::current_dir().unwrap().join("res").join("FastViewer2.ico");
    // FV_VERSION: a test build that says another version (the beta take-over test's fake 2.0.0)
    let version = std::env::var("FV_VERSION").unwrap_or_else(|_| std::env::var("CARGO_PKG_VERSION").unwrap());
    let text = format!("1 ICON \"{}\"\n{}", ico.display().to_string().replace('\\', "\\\\"), version_rc(&version, "FastViewer.exe", ""));
    let rc_file = out_dir.join("app.rc");
    std::fs::write(&rc_file, text).unwrap();
    let out = out_dir.join("app.res");
    let ok = std::process::Command::new(rc).args(["/nologo", "/fo"]).arg(&out).arg(&rc_file).status().map(|s| s.success()).unwrap_or(false);
    if ok {
        println!("cargo:rustc-link-arg-bins={}", out.display());
    } else if release {
        panic!("rc.exe failed: a release exe needs its icon and version resource");
    } else {
        println!("cargo:warning=rc.exe failed: no icon or version in the exe");
    }
}

fn find_rc() -> Option<PathBuf> {
    let base = PathBuf::from(r"C:\Program Files (x86)\Windows Kits\10\bin");
    let mut vers: Vec<PathBuf> = std::fs::read_dir(&base).ok()?.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.join("x64").join("rc.exe").exists()).collect();
    vers.sort();
    vers.pop().map(|p| p.join("x64").join("rc.exe"))
}
