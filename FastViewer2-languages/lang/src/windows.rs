// What Windows says: its display language (for "Like Windows") and local time (for dates). Declared here so the
// library needs no crate.
use crate::Lang;

#[repr(C)]
#[derive(Default)]
struct FileTime {
    low: u32,
    high: u32,
}

#[repr(C)]
#[derive(Default)]
struct SystemTime {
    year: u16,
    month: u16,
    day_of_week: u16,
    day: u16,
    hour: u16,
    minute: u16,
    second: u16,
    ms: u16,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetUserDefaultUILanguage() -> u16;
    /// With the rules of that very date (today's hour was added to a summer file in winter: second code review, P4).
    fn SystemTimeToTzSpecificLocalTimeEx(zone: *const std::ffi::c_void, utc: *const SystemTime, local: *mut SystemTime) -> i32;
    fn FileTimeToSystemTime(ft: *const FileTime, st: *mut SystemTime) -> i32;
}

/// The language Windows shows its own menus in, for "Like Windows": Dutch (any country) -> Dutch, Russian -> Russian,
/// everything else -> American English. `FV_LANG_WINDOWS=nl|ru|en` pretends another Windows (tests only).
pub fn display_language() -> Lang {
    if let Ok(v) = std::env::var("FV_LANG_WINDOWS") {
        if let Some(l) = Lang::from_code(&v) {
            return l;
        }
    }
    let id = unsafe { GetUserDefaultUILanguage() };
    from_langid(id)
}

/// A Windows LANGID's primary language (the low 10 bits): 0x13 Dutch, 0x19 Russian.
pub fn from_langid(id: u16) -> Lang {
    match id & 0x3FF {
        0x13 => Lang::Nl,
        0x19 => Lang::Ru,
        _ => Lang::En,
    }
}

pub fn local_civil(t: std::time::SystemTime) -> Option<crate::fmt::Civil> {
    let d = t.duration_since(std::time::UNIX_EPOCH).ok()?;
    let v = (d.as_nanos() / 100) as u64 + 116_444_736_000_000_000;
    let ft = FileTime { low: v as u32, high: (v >> 32) as u32 };
    let mut utc = SystemTime::default();
    let mut st = SystemTime::default();
    unsafe {
        if FileTimeToSystemTime(&ft, &mut utc) == 0 || SystemTimeToTzSpecificLocalTimeEx(std::ptr::null(), &utc, &mut st) == 0 {
            return None;
        }
    }
    Some(crate::fmt::Civil::new(st.year, st.month as u8, st.day as u8, st.hour as u8, st.minute as u8))
}
