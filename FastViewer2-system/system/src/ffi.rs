// The few Windows functions this crate calls, declared by hand (no `windows` crate: fewer features to keep in step
// with the app, and every signature is right here to read). All of them exist on Windows 10 1809 and later.
#![allow(non_snake_case, non_camel_case_types, clippy::upper_case_acronyms, dead_code)]

use std::ffi::c_void;

pub type BOOL = i32;
pub type HANDLE = *mut c_void;
pub type HKEY = isize;
pub type PCWSTR = *const u16;
pub type PWSTR = *mut u16;

pub const HKEY_CURRENT_USER: HKEY = 0x8000_0001u32 as i32 as isize;
pub const HKEY_LOCAL_MACHINE: HKEY = 0x8000_0002u32 as i32 as isize;

// ---------------------------------------------------------------- kernel32
pub const INFINITE: u32 = 0xFFFF_FFFF;
pub const WAIT_OBJECT_0: u32 = 0;
pub const WAIT_TIMEOUT: u32 = 258;
pub const STILL_ACTIVE: u32 = 259;
pub const SYNCHRONIZE: u32 = 0x0010_0000;
pub const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
pub const PROCESS_TERMINATE: u32 = 0x0001;
pub const EVENT_MODIFY_STATE: u32 = 0x0002;
pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;
pub const CREATE_UNICODE_ENVIRONMENT: u32 = 0x0000_0400;
pub const MOVEFILE_REPLACE_EXISTING: u32 = 0x1;
pub const MOVEFILE_WRITE_THROUGH: u32 = 0x8;
pub const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;
pub const FILE_ATTRIBUTE_NORMAL: u32 = 0x80;
pub const GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS: u32 = 0x4;
pub const GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT: u32 = 0x2;

#[repr(C)]
#[derive(Default, Clone, Copy)]
pub struct SYSTEMTIME {
    pub wYear: u16,
    pub wMonth: u16,
    pub wDayOfWeek: u16,
    pub wDay: u16,
    pub wHour: u16,
    pub wMinute: u16,
    pub wSecond: u16,
    pub wMilliseconds: u16,
}

#[repr(C)]
pub struct STARTUPINFOW {
    pub cb: u32,
    pub lpReserved: PWSTR,
    pub lpDesktop: PWSTR,
    pub lpTitle: PWSTR,
    pub dwX: u32,
    pub dwY: u32,
    pub dwXSize: u32,
    pub dwYSize: u32,
    pub dwXCountChars: u32,
    pub dwYCountChars: u32,
    pub dwFillAttribute: u32,
    pub dwFlags: u32,
    pub wShowWindow: u16,
    pub cbReserved2: u16,
    pub lpReserved2: *mut u8,
    pub hStdInput: HANDLE,
    pub hStdOutput: HANDLE,
    pub hStdError: HANDLE,
}

#[repr(C)]
pub struct PROCESS_INFORMATION {
    pub hProcess: HANDLE,
    pub hThread: HANDLE,
    pub dwProcessId: u32,
    pub dwThreadId: u32,
}

#[repr(C)]
pub struct EXCEPTION_RECORD {
    pub ExceptionCode: u32,
    pub ExceptionFlags: u32,
    pub ExceptionRecord: *mut EXCEPTION_RECORD,
    pub ExceptionAddress: *mut c_void,
    pub NumberParameters: u32,
    pub ExceptionInformation: [usize; 15],
}

#[repr(C)]
pub struct EXCEPTION_POINTERS {
    pub ExceptionRecord: *mut EXCEPTION_RECORD,
    pub ContextRecord: *mut c_void,
}

pub type TOP_LEVEL_EXCEPTION_FILTER = Option<unsafe extern "system" fn(*const EXCEPTION_POINTERS) -> i32>;

#[link(name = "kernel32")]
unsafe extern "system" {
    pub fn GetLastError() -> u32;
    pub fn CloseHandle(h: HANDLE) -> BOOL;
    pub fn CreateEventW(attrs: *const c_void, manual_reset: BOOL, initial: BOOL, name: PCWSTR) -> HANDLE;
    pub fn OpenEventW(access: u32, inherit: BOOL, name: PCWSTR) -> HANDLE;
    pub fn SetEvent(h: HANDLE) -> BOOL;
    pub fn WaitForSingleObject(h: HANDLE, ms: u32) -> u32;
    pub fn WaitForMultipleObjects(count: u32, handles: *const HANDLE, wait_all: BOOL, ms: u32) -> u32;
    pub fn CreateProcessW(
        app: PCWSTR,
        cmd: PWSTR,
        pattrs: *const c_void,
        tattrs: *const c_void,
        inherit: BOOL,
        flags: u32,
        env: *const c_void,
        cwd: PCWSTR,
        si: *const STARTUPINFOW,
        pi: *mut PROCESS_INFORMATION,
    ) -> BOOL;
    pub fn GetExitCodeProcess(h: HANDLE, code: *mut u32) -> BOOL;
    pub fn TerminateProcess(h: HANDLE, code: u32) -> BOOL;
    pub fn OpenProcess(access: u32, inherit: BOOL, pid: u32) -> HANDLE;
    pub fn GetCurrentProcessId() -> u32;
    pub fn MoveFileExW(from: PCWSTR, to: PCWSTR, flags: u32) -> BOOL;
    pub fn GetDiskFreeSpaceExW(dir: PCWSTR, avail: *mut u64, total: *mut u64, free: *mut u64) -> BOOL;
    pub fn GetLocalTime(st: *mut SYSTEMTIME);
    pub fn GetModuleHandleExW(flags: u32, name: PCWSTR, module: *mut HANDLE) -> BOOL;
    pub fn GetModuleFileNameW(module: HANDLE, buf: PWSTR, size: u32) -> u32;
    pub fn RtlCaptureStackBackTrace(skip: u32, count: u32, frames: *mut *mut c_void, hash: *mut u32) -> u16;
    pub fn SetUnhandledExceptionFilter(f: TOP_LEVEL_EXCEPTION_FILTER) -> TOP_LEVEL_EXCEPTION_FILTER;
    pub fn GetLongPathNameW(short: PCWSTR, long: PWSTR, size: u32) -> u32;
    pub fn SetFileAttributesW(name: PCWSTR, attrs: u32) -> BOOL;
    pub fn QueryPerformanceCounter(v: *mut i64) -> BOOL;
    pub fn GetComputerNameW(buf: PWSTR, size: *mut u32) -> BOOL;
}

// ---------------------------------------------------------------- advapi32 (registry, user name)
pub const KEY_READ: u32 = 0x20019;
pub const KEY_WRITE: u32 = 0x20006;
pub const KEY_ALL_ACCESS: u32 = 0xF003F;
pub const KEY_WOW64_64KEY: u32 = 0x0100;
pub const REG_SZ: u32 = 1;
pub const REG_EXPAND_SZ: u32 = 2;
pub const REG_DWORD: u32 = 4;
pub const REG_CREATED_NEW_KEY: u32 = 1;
pub const ERROR_SUCCESS: u32 = 0;
pub const ERROR_FILE_NOT_FOUND: u32 = 2;
pub const ERROR_ACCESS_DENIED: u32 = 5;
pub const ERROR_SHARING_VIOLATION: u32 = 32;
pub const ERROR_HANDLE_DISK_FULL: u32 = 39;
pub const ERROR_DISK_FULL: u32 = 112;
pub const ERROR_NO_MORE_ITEMS: u32 = 259;
pub const ERROR_MORE_DATA: u32 = 234;

#[link(name = "advapi32")]
unsafe extern "system" {
    pub fn RegCreateKeyExW(
        key: HKEY,
        sub: PCWSTR,
        reserved: u32,
        class: PCWSTR,
        options: u32,
        sam: u32,
        attrs: *const c_void,
        result: *mut HKEY,
        disposition: *mut u32,
    ) -> u32;
    pub fn RegOpenKeyExW(key: HKEY, sub: PCWSTR, options: u32, sam: u32, result: *mut HKEY) -> u32;
    pub fn RegCloseKey(key: HKEY) -> u32;
    pub fn RegSetValueExW(key: HKEY, name: PCWSTR, reserved: u32, kind: u32, data: *const u8, len: u32) -> u32;
    pub fn RegQueryValueExW(key: HKEY, name: PCWSTR, reserved: *mut u32, kind: *mut u32, data: *mut u8, len: *mut u32) -> u32;
    pub fn RegDeleteValueW(key: HKEY, name: PCWSTR) -> u32;
    pub fn RegDeleteTreeW(key: HKEY, sub: PCWSTR) -> u32;
    pub fn RegDeleteKeyW(key: HKEY, sub: PCWSTR) -> u32;
    pub fn RegEnumValueW(
        key: HKEY,
        index: u32,
        name: PWSTR,
        name_len: *mut u32,
        reserved: *mut u32,
        kind: *mut u32,
        data: *mut u8,
        data_len: *mut u32,
    ) -> u32;
    pub fn RegEnumKeyExW(
        key: HKEY,
        index: u32,
        name: PWSTR,
        name_len: *mut u32,
        reserved: *mut u32,
        class: PWSTR,
        class_len: *mut u32,
        time: *mut u64,
    ) -> u32;
    pub fn GetUserNameW(buf: PWSTR, size: *mut u32) -> BOOL;
}

// ---------------------------------------------------------------- shell32 / shlwapi
pub const SHCNE_ASSOCCHANGED: i32 = 0x0800_0000;
pub const SHCNF_IDLIST: u32 = 0;
pub const ASSOCF_NONE: u32 = 0;
pub const ASSOCF_INIT_IGNOREUNKNOWN: u32 = 0x400;
pub const ASSOCSTR_COMMAND: i32 = 1;
pub const ASSOCSTR_EXECUTABLE: i32 = 2;
pub const ASSOCSTR_FRIENDLYAPPNAME: i32 = 4;
pub const ASSOCSTR_PROGID: i32 = 20;
pub const SW_SHOWNORMAL: i32 = 1;

#[link(name = "shell32")]
unsafe extern "system" {
    pub fn SHChangeNotify(event: i32, flags: u32, item1: *const c_void, item2: *const c_void);
    pub fn ShellExecuteW(hwnd: HANDLE, op: PCWSTR, file: PCWSTR, params: PCWSTR, dir: PCWSTR, show: i32) -> HANDLE;
}

#[link(name = "shlwapi")]
unsafe extern "system" {
    pub fn AssocQueryStringW(flags: u32, what: i32, assoc: PCWSTR, extra: PCWSTR, out: PWSTR, out_len: *mut u32) -> i32;
}

// ---------------------------------------------------------------- version.dll
#[repr(C)]
#[derive(Default, Clone, Copy)]
pub struct VS_FIXEDFILEINFO {
    pub dwSignature: u32,
    pub dwStrucVersion: u32,
    pub dwFileVersionMS: u32,
    pub dwFileVersionLS: u32,
    pub dwProductVersionMS: u32,
    pub dwProductVersionLS: u32,
    pub dwFileFlagsMask: u32,
    pub dwFileFlags: u32,
    pub dwFileOS: u32,
    pub dwFileType: u32,
    pub dwFileSubtype: u32,
    pub dwFileDateMS: u32,
    pub dwFileDateLS: u32,
}

#[link(name = "version")]
unsafe extern "system" {
    pub fn GetFileVersionInfoSizeW(file: PCWSTR, handle: *mut u32) -> u32;
    pub fn GetFileVersionInfoW(file: PCWSTR, handle: u32, len: u32, data: *mut c_void) -> BOOL;
    pub fn VerQueryValueW(block: *const c_void, sub: PCWSTR, buf: *mut *mut c_void, len: *mut u32) -> BOOL;
}

// ---------------------------------------------------------------- user32 (screens, for the error report)
pub const DISPLAY_DEVICE_ATTACHED_TO_DESKTOP: u32 = 0x1;
pub const DISPLAY_DEVICE_PRIMARY_DEVICE: u32 = 0x4;
pub const ENUM_CURRENT_SETTINGS: u32 = 0xFFFF_FFFF;

#[repr(C)]
pub struct DISPLAY_DEVICEW {
    pub cb: u32,
    pub DeviceName: [u16; 32],
    pub DeviceString: [u16; 128],
    pub StateFlags: u32,
    pub DeviceID: [u16; 128],
    pub DeviceKey: [u16; 128],
}

/// DEVMODEW, display half of the union (220 bytes).
#[repr(C)]
pub struct DEVMODEW {
    pub dmDeviceName: [u16; 32],
    pub dmSpecVersion: u16,
    pub dmDriverVersion: u16,
    pub dmSize: u16,
    pub dmDriverExtra: u16,
    pub dmFields: u32,
    pub dmPositionX: i32,
    pub dmPositionY: i32,
    pub dmDisplayOrientation: u32,
    pub dmDisplayFixedOutput: u32,
    pub dmColor: i16,
    pub dmDuplex: i16,
    pub dmYResolution: i16,
    pub dmTTOption: i16,
    pub dmCollate: i16,
    pub dmFormName: [u16; 32],
    pub dmLogPixels: u16,
    pub dmBitsPerPel: u32,
    pub dmPelsWidth: u32,
    pub dmPelsHeight: u32,
    pub dmDisplayFlags: u32,
    pub dmDisplayFrequency: u32,
    pub dmICMMethod: u32,
    pub dmICMIntent: u32,
    pub dmMediaType: u32,
    pub dmDitherType: u32,
    pub dmReserved1: u32,
    pub dmReserved2: u32,
    pub dmPanningWidth: u32,
    pub dmPanningHeight: u32,
}

#[link(name = "user32")]
unsafe extern "system" {
    pub fn EnumDisplayDevicesW(device: PCWSTR, index: u32, dd: *mut DISPLAY_DEVICEW, flags: u32) -> BOOL;
    pub fn EnumDisplaySettingsW(device: PCWSTR, mode: u32, dm: *mut DEVMODEW) -> BOOL;
}

// ---------------------------------------------------------------- winhttp
pub const WINHTTP_ACCESS_TYPE_DEFAULT_PROXY: u32 = 0;
pub const WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY: u32 = 4;
pub const WINHTTP_FLAG_SECURE: u32 = 0x0080_0000;
pub const WINHTTP_FLAG_REFRESH: u32 = 0x0000_0100;
pub const WINHTTP_QUERY_CONTENT_LENGTH: u32 = 5;
pub const WINHTTP_QUERY_STATUS_CODE: u32 = 19;
pub const WINHTTP_QUERY_LOCATION: u32 = 33;
pub const WINHTTP_QUERY_FLAG_NUMBER: u32 = 0x2000_0000;
pub const WINHTTP_QUERY_FLAG_NUMBER64: u32 = 0x0800_0000;
pub const WINHTTP_OPTION_SECURE_PROTOCOLS: u32 = 84;
pub const WINHTTP_OPTION_REDIRECT_POLICY: u32 = 88;
pub const WINHTTP_OPTION_DISABLE_FEATURE: u32 = 63;
pub const WINHTTP_DISABLE_COOKIES: u32 = 0x1;
pub const WINHTTP_DISABLE_REDIRECTS: u32 = 0x2;
pub const WINHTTP_OPTION_REDIRECT_POLICY_NEVER: u32 = 0;
pub const WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2: u32 = 0x800;
pub const WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_3: u32 = 0x2000;
pub const WINHTTP_ADDREQ_FLAG_ADD: u32 = 0x2000_0000;

#[link(name = "winhttp")]
unsafe extern "system" {
    pub fn WinHttpOpen(agent: PCWSTR, access: u32, proxy: PCWSTR, bypass: PCWSTR, flags: u32) -> HANDLE;
    pub fn WinHttpConnect(session: HANDLE, server: PCWSTR, port: u16, reserved: u32) -> HANDLE;
    pub fn WinHttpOpenRequest(
        connect: HANDLE,
        verb: PCWSTR,
        object: PCWSTR,
        version: PCWSTR,
        referrer: PCWSTR,
        accept: *const PCWSTR,
        flags: u32,
    ) -> HANDLE;
    pub fn WinHttpSetTimeouts(h: HANDLE, resolve: i32, connect: i32, send: i32, receive: i32) -> BOOL;
    pub fn WinHttpSetOption(h: HANDLE, option: u32, buf: *const c_void, len: u32) -> BOOL;
    pub fn WinHttpAddRequestHeaders(h: HANDLE, headers: PCWSTR, len: u32, modifiers: u32) -> BOOL;
    pub fn WinHttpSendRequest(h: HANDLE, headers: PCWSTR, hlen: u32, optional: *const c_void, olen: u32, total: u32, ctx: usize) -> BOOL;
    pub fn WinHttpReceiveResponse(h: HANDLE, reserved: *mut c_void) -> BOOL;
    pub fn WinHttpQueryHeaders(h: HANDLE, level: u32, name: PCWSTR, buf: *mut c_void, len: *mut u32, index: *mut u32) -> BOOL;
    pub fn WinHttpQueryDataAvailable(h: HANDLE, avail: *mut u32) -> BOOL;
    pub fn WinHttpReadData(h: HANDLE, buf: *mut c_void, len: u32, read: *mut u32) -> BOOL;
    pub fn WinHttpCloseHandle(h: HANDLE) -> BOOL;
}

// ---------------------------------------------------------------- helpers
/// A NUL-terminated UTF-16 copy of `s`.
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn wide_os(s: &std::ffi::OsStr) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    s.encode_wide().chain(std::iter::once(0)).collect()
}

/// UTF-16 up to the first NUL.
pub fn from_wide(buf: &[u16]) -> String {
    let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..n])
}
