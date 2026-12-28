// A thin, safe wrapper over the registry calls FastViewer needs (current user only, 64-bit view).

use crate::error::SysError;
use crate::ffi::*;

pub struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        unsafe { RegCloseKey(self.0) };
    }
}

fn err(op: &str, path: &str, code: u32) -> SysError {
    SysError::Registry(format!("{op} {path}"), code)
}

impl Key {
    /// Opens or creates HKCU\<path> for writing. Returns (key, created now).
    pub fn create(root: HKEY, path: &str) -> Result<(Key, bool), SysError> {
        let w = wide(path);
        let mut k: HKEY = 0;
        let mut disp = 0u32;
        let r = unsafe { RegCreateKeyExW(root, w.as_ptr(), 0, std::ptr::null(), 0, KEY_READ | KEY_WRITE | KEY_WOW64_64KEY, std::ptr::null(), &mut k, &mut disp) };
        if r != ERROR_SUCCESS {
            return Err(err("creating", path, r));
        }
        Ok((Key(k), disp == REG_CREATED_NEW_KEY))
    }

    /// Opens an existing key (None when it isn't there).
    pub fn open(root: HKEY, path: &str, write: bool) -> Option<Key> {
        let w = wide(path);
        let mut k: HKEY = 0;
        let sam = KEY_READ | KEY_WOW64_64KEY | if write { KEY_WRITE } else { 0 };
        let r = unsafe { RegOpenKeyExW(root, w.as_ptr(), 0, sam, &mut k) };
        if r == ERROR_SUCCESS { Some(Key(k)) } else { None }
    }

    pub fn exists(root: HKEY, path: &str) -> bool {
        Key::open(root, path, false).is_some()
    }

    /// Sets a string value ("" = the key's default value).
    pub fn set(&self, name: &str, value: &str) -> Result<(), SysError> {
        let n = wide(name);
        let v = wide(value);
        let r = unsafe { RegSetValueExW(self.0, if name.is_empty() { std::ptr::null() } else { n.as_ptr() }, 0, REG_SZ, v.as_ptr() as *const u8, (v.len() * 2) as u32) };
        if r != ERROR_SUCCESS { Err(err("writing", name, r)) } else { Ok(()) }
    }

    /// A string value (REG_SZ / REG_EXPAND_SZ, not expanded), None when missing.
    pub fn get(&self, name: &str) -> Option<String> {
        let n = wide(name);
        let np = if name.is_empty() { std::ptr::null() } else { n.as_ptr() };
        let mut kind = 0u32;
        let mut len = 0u32;
        unsafe {
            if RegQueryValueExW(self.0, np, std::ptr::null_mut(), &mut kind, std::ptr::null_mut(), &mut len) != ERROR_SUCCESS {
                return None;
            }
            if kind != REG_SZ && kind != REG_EXPAND_SZ {
                return Some(String::new());
            }
            let mut buf = vec![0u16; (len as usize).div_ceil(2) + 1];
            let mut blen = (buf.len() * 2) as u32;
            if RegQueryValueExW(self.0, np, std::ptr::null_mut(), &mut kind, buf.as_mut_ptr() as *mut u8, &mut blen) != ERROR_SUCCESS {
                return None;
            }
            Some(from_wide(&buf))
        }
    }

    /// A REG_DWORD value.
    pub fn get_dword(&self, name: &str) -> Option<u32> {
        let n = wide(name);
        let mut v = 0u32;
        let mut len = 4u32;
        let mut kind = 0u32;
        let r = unsafe { RegQueryValueExW(self.0, n.as_ptr(), std::ptr::null_mut(), &mut kind, &mut v as *mut u32 as *mut u8, &mut len) };
        (r == ERROR_SUCCESS && kind == REG_DWORD).then_some(v)
    }

    pub fn has_value(&self, name: &str) -> bool {
        let n = wide(name);
        let np = if name.is_empty() { std::ptr::null() } else { n.as_ptr() };
        let mut len = 0u32;
        unsafe { RegQueryValueExW(self.0, np, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(), &mut len) == ERROR_SUCCESS }
    }

    /// Deletes a value; missing is fine.
    pub fn delete_value(&self, name: &str) -> Result<(), SysError> {
        let n = wide(name);
        let r = unsafe { RegDeleteValueW(self.0, n.as_ptr()) };
        if r == ERROR_SUCCESS || r == ERROR_FILE_NOT_FOUND { Ok(()) } else { Err(err("deleting value", name, r)) }
    }

    pub fn value_names(&self) -> Vec<String> {
        let mut out = Vec::new();
        let mut i = 0u32;
        loop {
            let mut buf = vec![0u16; 16384];
            let mut len = buf.len() as u32;
            let r = unsafe { RegEnumValueW(self.0, i, buf.as_mut_ptr(), &mut len, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut()) };
            if r != ERROR_SUCCESS {
                break;
            }
            out.push(String::from_utf16_lossy(&buf[..len as usize]));
            i += 1;
        }
        out
    }

    pub fn subkey_names(&self) -> Vec<String> {
        let mut out = Vec::new();
        let mut i = 0u32;
        loop {
            let mut buf = vec![0u16; 512];
            let mut len = buf.len() as u32;
            let r = unsafe { RegEnumKeyExW(self.0, i, buf.as_mut_ptr(), &mut len, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut()) };
            if r != ERROR_SUCCESS {
                break;
            }
            out.push(String::from_utf16_lossy(&buf[..len as usize]));
            i += 1;
        }
        out
    }
}

/// Deletes HKCU\<path> with everything under it; missing is fine.
pub fn delete_tree(root: HKEY, path: &str) -> Result<(), SysError> {
    let w = wide(path);
    let r = unsafe { RegDeleteTreeW(root, w.as_ptr()) };
    if r != ERROR_SUCCESS && r != ERROR_FILE_NOT_FOUND {
        return Err(err("deleting", path, r));
    }
    let r = unsafe { RegDeleteKeyW(root, w.as_ptr()) };
    if r == ERROR_SUCCESS || r == ERROR_FILE_NOT_FOUND { Ok(()) } else { Err(err("deleting", path, r)) }
}

/// Deletes HKCU\<path> only if it has no values and no subkeys left. Returns true if it was deleted.
pub fn delete_if_empty(root: HKEY, path: &str) -> bool {
    let Some(k) = Key::open(root, path, false) else { return false };
    let empty = k.value_names().is_empty() && k.subkey_names().is_empty();
    drop(k);
    if !empty {
        return false;
    }
    let w = wide(path);
    unsafe { RegDeleteKeyW(root, w.as_ptr()) == ERROR_SUCCESS }
}
