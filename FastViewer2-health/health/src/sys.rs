// The few Windows functions this crate calls, declared by hand (no `windows` crate, like fvsystem): the local date,
// the process's memory (Task Manager's number), what kind of drive a folder is on, the writer thread's priority.
// None of them is ever called on a recording path: only the writer thread and the readers use them.
#![allow(non_snake_case, clippy::upper_case_acronyms, dead_code)]

use std::ffi::c_void;

type BOOL = i32;
type HANDLE = *mut c_void;

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct SYSTEMTIME {
    wYear: u16,
    wMonth: u16,
    wDayOfWeek: u16,
    wDay: u16,
    wHour: u16,
    wMinute: u16,
    wSecond: u16,
    wMilliseconds: u16,
}

#[repr(C)]
#[derive(Default)]
struct PROCESS_MEMORY_COUNTERS_EX2 {
    cb: u32,
    PageFaultCount: u32,
    PeakWorkingSetSize: usize,
    WorkingSetSize: usize,
    QuotaPeakPagedPoolUsage: usize,
    QuotaPagedPoolUsage: usize,
    QuotaPeakNonPagedPoolUsage: usize,
    QuotaNonPagedPoolUsage: usize,
    PagefileUsage: usize,
    PeakPagefileUsage: usize,
    PrivateUsage: usize,
    PrivateWorkingSetSize: usize,
    SharedCommitUsage: u64,
}

#[repr(C)]
struct STORAGE_PROPERTY_QUERY {
    PropertyId: u32,
    QueryType: u32,
    AdditionalParameters: [u8; 1],
}

#[repr(C)]
#[derive(Default)]
struct DEVICE_SEEK_PENALTY_DESCRIPTOR {
    Version: u32,
    Size: u32,
    IncursSeekPenalty: u8,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetLocalTime(st: *mut SYSTEMTIME);
    fn GetCurrentProcess() -> HANDLE;
    fn GetCurrentThread() -> HANDLE;
    fn K32GetProcessMemoryInfo(process: HANDLE, counters: *mut PROCESS_MEMORY_COUNTERS_EX2, cb: u32) -> BOOL;
    fn GetDriveTypeW(root: *const u16) -> u32;
    fn CreateFileW(name: *const u16, access: u32, share: u32, sa: *mut c_void, disposition: u32, flags: u32, template: HANDLE) -> HANDLE;
    fn DeviceIoControl(dev: HANDLE, code: u32, inb: *const c_void, insize: u32, outb: *mut c_void, outsize: u32, returned: *mut u32, ov: *mut c_void) -> BOOL;
    fn CloseHandle(h: HANDLE) -> BOOL;
    fn SetThreadPriority(thread: HANDLE, priority: i32) -> BOOL;
    fn SetThreadDescription(thread: HANDLE, name: *const u16) -> i32;
    fn QueryThreadCycleTime(thread: HANDLE, cycles: *mut u64) -> BOOL;
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// The local date and hour now.
pub fn local_now() -> (crate::date::Date, u8) {
    let mut st = SYSTEMTIME::default();
    unsafe { GetLocalTime(&mut st) };
    (crate::date::Date::new(st.wYear as i32, st.wMonth as u8, st.wDay as u8), st.wHour as u8)
}

/// Seconds since local midnight.
pub fn local_secs_of_day() -> u32 {
    let mut st = SYSTEMTIME::default();
    unsafe { GetLocalTime(&mut st) };
    st.wHour as u32 * 3600 + st.wMinute as u32 * 60 + st.wSecond as u32
}

/// This process's private working set in MB: the number Task Manager shows (2.0's util::private_ws_mb).
pub fn private_ws_mb() -> f64 {
    let mut c = PROCESS_MEMORY_COUNTERS_EX2 { cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32, ..Default::default() };
    if unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb) } != 0 {
        return c.PrivateWorkingSetSize as f64 / 1048576.0;
    }
    0.0
}

/// What kind of drive a folder is on: "ssd", "hdd", "local" (fixed, kind unknown), "usb", "network", "cd", "ram" or
/// "unknown". Asked once per drive by the writer thread (cached there), never while switching.
pub fn drive_kind(folder: &str) -> &'static str {
    let b = folder.as_bytes();
    if folder.starts_with("\\\\") {
        return "network";
    }
    if b.len() < 2 || b[1] != b':' {
        return "unknown";
    }
    let letter = b[0] as char;
    let root = wide(&format!("{letter}:\\"));
    match unsafe { GetDriveTypeW(root.as_ptr()) } {
        2 => "usb",
        3 => match seek_penalty(letter) {
            Some(true) => "hdd",
            Some(false) => "ssd",
            None => "local",
        },
        4 => "network",
        5 => "cd",
        6 => "ram",
        _ => "unknown",
    }
}

/// Whether the volume's disk "incurs a seek penalty" (a spinning disk). Works without administrator rights: the
/// volume is opened with no access rights, which is enough for this query.
fn seek_penalty(letter: char) -> Option<bool> {
    const OPEN_EXISTING: u32 = 3;
    const FILE_SHARE_READ_WRITE: u32 = 3;
    const IOCTL_STORAGE_QUERY_PROPERTY: u32 = 0x002D_1400;
    const STORAGE_DEVICE_SEEK_PENALTY_PROPERTY: u32 = 7;
    let name = wide(&format!("\\\\.\\{letter}:"));
    let h = unsafe { CreateFileW(name.as_ptr(), 0, FILE_SHARE_READ_WRITE, std::ptr::null_mut(), OPEN_EXISTING, 0, std::ptr::null_mut()) };
    if h.is_null() || h as isize == -1 {
        return None;
    }
    let q = STORAGE_PROPERTY_QUERY { PropertyId: STORAGE_DEVICE_SEEK_PENALTY_PROPERTY, QueryType: 0, AdditionalParameters: [0] };
    let mut d = DEVICE_SEEK_PENALTY_DESCRIPTOR::default();
    let mut got = 0u32;
    let ok = unsafe {
        DeviceIoControl(h, IOCTL_STORAGE_QUERY_PROPERTY, &q as *const _ as *const c_void, std::mem::size_of::<STORAGE_PROPERTY_QUERY>() as u32, &mut d as *mut _ as *mut c_void, std::mem::size_of::<DEVICE_SEEK_PENALTY_DESCRIPTOR>() as u32, &mut got, std::ptr::null_mut())
    };
    unsafe { CloseHandle(h) };
    if ok != 0 && got as usize >= std::mem::size_of::<DEVICE_SEEK_PENALTY_DESCRIPTOR>() - 3 { Some(d.IncursSeekPenalty != 0) } else { None }
}

/// The writer thread runs below normal priority and carries a name (shown by 2.0's thread lists and debuggers).
pub fn quiet_thread(name: &str) {
    const THREAD_PRIORITY_BELOW_NORMAL: i32 = -1;
    let n = wide(name);
    unsafe {
        SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
        SetThreadDescription(GetCurrentThread(), n.as_ptr());
    }
}

/// Normal priority for as long as this lives (the writer holds the threads' locks briefly while draining).
pub struct NormalPriority;
impl NormalPriority {
    pub fn new() -> NormalPriority {
        unsafe { SetThreadPriority(GetCurrentThread(), 0) };
        NormalPriority
    }
}
impl Drop for NormalPriority {
    fn drop(&mut self) {
        // back to below normal only on the writer thread (a reader's own thread keeps what it had: normal)
        if std::thread::current().name() == Some("health") {
            unsafe { SetThreadPriority(GetCurrentThread(), -1) };
        }
    }
}

/// CPU cycles this thread has used (for measuring the writer's own cost).
pub fn thread_cycles() -> u64 {
    let mut c = 0u64;
    unsafe { QueryThreadCycleTime(GetCurrentThread(), &mut c) };
    c
}
