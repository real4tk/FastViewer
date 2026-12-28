// What an exe says about itself without running it: that it is a Windows program for this PC's processor, and the
// name and version in its version resource (VERSIONINFO: ProductName "FastViewer", ProductVersion "2.0.1").

use crate::ffi::*;
use std::ffi::c_void;
use std::path::Path;

#[derive(Debug, Clone, Default)]
pub struct ExeInfo {
    /// IMAGE_FILE_MACHINE_*: 0x8664 x64, 0xAA64 ARM64, 0x14c x86.
    pub machine: u16,
    /// 2 = a window program, 3 = a console program.
    pub subsystem: u16,
    pub product_name: Option<String>,
    pub product_version: Option<String>,
    pub file_description: Option<String>,
    pub comments: Option<String>,
}

/// Reads the PE header from bytes (a whole exe, or at least its first few KB).
pub fn header(b: &[u8]) -> Result<(u16, u16), String> {
    if b.len() < 0x40 || &b[..2] != b"MZ" {
        return Err("not a Windows program".into());
    }
    let pe = u32::from_le_bytes([b[0x3c], b[0x3d], b[0x3e], b[0x3f]]) as usize;
    if pe + 24 + 70 > b.len() || &b[pe..pe + 4] != b"PE\0\0" {
        return Err("not a Windows program (no PE header)".into());
    }
    let machine = u16::from_le_bytes([b[pe + 4], b[pe + 5]]);
    let opt = pe + 24;
    let subsystem = u16::from_le_bytes([b[opt + 68], b[opt + 69]]);
    Ok((machine, subsystem))
}

/// The processor this FastViewer was built for (an update must match it).
pub fn own_machine() -> u16 {
    if cfg!(target_arch = "x86_64") {
        0x8664
    } else if cfg!(target_arch = "aarch64") {
        0xAA64
    } else {
        0x14c
    }
}

/// Header + version resource of an exe on disk.
pub fn read(path: &Path) -> Result<ExeInfo, String> {
    let mut f = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut b = vec![0u8; 4096];
    use std::io::Read;
    let n = f.read(&mut b).map_err(|e| e.to_string())?;
    b.truncate(n);
    let (machine, subsystem) = header(&b)?;
    let mut info = ExeInfo { machine, subsystem, ..Default::default() };
    let w = wide_os(path.as_os_str());
    unsafe {
        let mut dummy = 0u32;
        let size = GetFileVersionInfoSizeW(w.as_ptr(), &mut dummy);
        if size == 0 {
            return Ok(info); // no version resource
        }
        let mut block = vec![0u8; size as usize];
        if GetFileVersionInfoW(w.as_ptr(), 0, size, block.as_mut_ptr() as *mut c_void) == 0 {
            return Ok(info);
        }
        // The first language/code page pair the resource lists, then the usual English/Unicode one.
        let mut pairs: Vec<String> = Vec::new();
        let mut p: *mut c_void = std::ptr::null_mut();
        let mut len = 0u32;
        let tr = wide("\\VarFileInfo\\Translation");
        if VerQueryValueW(block.as_ptr() as *const c_void, tr.as_ptr(), &mut p, &mut len) != 0 && len >= 4 {
            let words = std::slice::from_raw_parts(p as *const u16, (len / 2) as usize);
            for pair in words.chunks(2) {
                if pair.len() == 2 {
                    pairs.push(format!("{:04x}{:04x}", pair[0], pair[1]));
                }
            }
        }
        pairs.push("040904b0".into());
        pairs.push("040904e4".into());
        let q = |pair: &str, key: &str| -> Option<String> {
            let sub = wide(&format!("\\StringFileInfo\\{pair}\\{key}"));
            let mut p: *mut c_void = std::ptr::null_mut();
            let mut len = 0u32;
            if VerQueryValueW(block.as_ptr() as *const c_void, sub.as_ptr(), &mut p, &mut len) != 0 && len > 0 {
                let s = std::slice::from_raw_parts(p as *const u16, len as usize);
                let v = from_wide(s).trim().to_string();
                if !v.is_empty() {
                    return Some(v);
                }
            }
            None
        };
        for pair in &pairs {
            if info.product_name.is_none() {
                info.product_name = q(pair, "ProductName");
            }
            if info.product_version.is_none() {
                info.product_version = q(pair, "ProductVersion");
            }
            if info.file_description.is_none() {
                info.file_description = q(pair, "FileDescription");
            }
            if info.comments.is_none() {
                info.comments = q(pair, "Comments");
            }
        }
    }
    Ok(info)
}

/// The running exe's own path.
pub fn own_exe() -> std::path::PathBuf {
    std::env::current_exe().unwrap_or_default()
}
