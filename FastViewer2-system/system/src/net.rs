// HTTPS with Windows' own WinHTTP (system proxy settings, Windows' certificate store, TLS 1.2/1.3). Redirects are
// NOT followed by WinHTTP: the updater follows them itself so it can check every hop (see update.rs).

use crate::error::SysError;
use crate::ffi::*;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};

pub struct Client {
    session: HANDLE,
}

unsafe impl Send for Client {}
unsafe impl Sync for Client {}

impl Drop for Client {
    fn drop(&mut self) {
        unsafe { WinHttpCloseHandle(self.session) };
    }
}

/// A URL split into its parts (http/https only).
#[derive(Debug, Clone, PartialEq)]
pub struct Url {
    pub secure: bool,
    pub host: String,
    pub port: u16,
    /// Path and query, starting with '/'.
    pub path: String,
}

impl Url {
    pub fn parse(s: &str) -> Option<Url> {
        let (secure, rest) = if let Some(r) = s.strip_prefix("https://") {
            (true, r)
        } else if let Some(r) = s.strip_prefix("http://") {
            (false, r)
        } else {
            return None;
        };
        let cut = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        let (hostport, path) = rest.split_at(cut);
        let path = path.split('#').next().unwrap_or("");
        if hostport.is_empty() || hostport.contains('@') || hostport.contains(' ') {
            return None; // no user:password@ tricks
        }
        let default = if secure { 443 } else { 80 };
        let (host, port) = match hostport.rsplit_once(':') {
            // "host:port" or "[v6]:port"; a bare "[v6]" has colons only inside the brackets
            Some((h, p)) if !h.is_empty() && (!h.contains(':') || h.ends_with(']')) => (h.to_string(), p.parse::<u16>().ok()?),
            _ => (hostport.to_string(), default),
        };
        let path = if path.is_empty() { "/".to_string() } else if path.starts_with('?') { format!("/{path}") } else { path.to_string() };
        Some(Url { secure, host: host.to_ascii_lowercase(), port, path })
    }

    pub fn origin(&self) -> String {
        let scheme = if self.secure { "https" } else { "http" };
        let default = if self.secure { 443 } else { 80 };
        if self.port == default { format!("{scheme}://{}", self.host) } else { format!("{scheme}://{}:{}", self.host, self.port) }
    }

    /// Resolves a Location header against this URL ("/x", "https://host/x").
    pub fn join(&self, location: &str) -> Option<Url> {
        if location.starts_with("http://") || location.starts_with("https://") {
            Url::parse(location)
        } else if location.starts_with("//") {
            Url::parse(&format!("{}:{location}", if self.secure { "https" } else { "http" }))
        } else if location.starts_with('/') {
            Url::parse(&format!("{}{location}", self.origin()))
        } else {
            None
        }
    }
}

impl std::fmt::Display for Url {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}{}", self.origin(), self.path)
    }
}

/// What came back before the body.
#[derive(Debug, Clone, Default)]
pub struct Head {
    pub status: u32,
    pub length: Option<u64>,
    pub location: Option<String>,
}

pub struct Timeouts {
    pub resolve_ms: i32,
    pub connect_ms: i32,
    pub send_ms: i32,
    pub receive_ms: i32,
}

impl Default for Timeouts {
    fn default() -> Self {
        Timeouts { resolve_ms: 15_000, connect_ms: 15_000, send_ms: 20_000, receive_ms: 30_000 }
    }
}

struct H(HANDLE);
impl Drop for H {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { WinHttpCloseHandle(self.0) };
        }
    }
}

/// A WinHTTP error code in plain categories.
pub fn map_winhttp(code: u32, what: &str) -> SysError {
    match code {
        12002 => SysError::Timeout,
        12007 => SysError::Offline(format!("{what}: the name didn't resolve (no internet?)")),
        12029 => SysError::Offline(format!("{what}: couldn't connect")),
        12030 => SysError::Offline(format!("{what}: the connection dropped")),
        12017 => SysError::Cancelled,
        12175 | 12157 | 12037 | 12038 | 12045 | 12044 | 12169 | 12179 => SysError::Secure(format!("{what}: WinHTTP {code}")),
        12152 => SysError::Other(format!("{what}: the server's answer made no sense")),
        _ => SysError::Offline(format!("{what}: network error {code}")),
    }
}

fn last(what: &str) -> SysError {
    map_winhttp(unsafe { GetLastError() }, what)
}

impl Client {
    pub fn new(user_agent: &str, t: &Timeouts) -> Result<Client, SysError> {
        let ua = wide(user_agent);
        unsafe {
            let mut s = WinHttpOpen(ua.as_ptr(), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, std::ptr::null(), std::ptr::null(), 0);
            if s.is_null() {
                // Before Windows 8.1 there was no automatic proxy type (not FastViewer's target, but harmless).
                s = WinHttpOpen(ua.as_ptr(), WINHTTP_ACCESS_TYPE_DEFAULT_PROXY, std::ptr::null(), std::ptr::null(), 0);
            }
            if s.is_null() {
                return Err(SysError::Other(format!("WinHttpOpen failed ({})", GetLastError())));
            }
            let protocols: u32 = WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2 | WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_3;
            if WinHttpSetOption(s, WINHTTP_OPTION_SECURE_PROTOCOLS, &protocols as *const u32 as *const c_void, 4) == 0 {
                let p12: u32 = WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2; // Windows 10 before 1903 doesn't know TLS 1.3 here
                WinHttpSetOption(s, WINHTTP_OPTION_SECURE_PROTOCOLS, &p12 as *const u32 as *const c_void, 4);
            }
            WinHttpSetTimeouts(s, t.resolve_ms, t.connect_ms, t.send_ms, t.receive_ms);
            Ok(Client { session: s })
        }
    }

    /// One request, no redirects followed. `body` gets the answer's bytes as they arrive; it isn't called when
    /// `want_body(&head)` says no (a redirect, an error). Returns the head and the number of body bytes.
    pub fn exchange(
        &self,
        verb: &str,
        url: &Url,
        accept: Option<&str>,
        cancel: Option<&AtomicBool>,
        want_body: &dyn Fn(&Head) -> bool,
        body: &mut dyn FnMut(&[u8]) -> Result<(), SysError>,
    ) -> Result<(Head, u64), SysError> {
        let what = format!("{verb} {}", url.origin());
        unsafe {
            let host = wide(&url.host);
            let c = H(WinHttpConnect(self.session, host.as_ptr(), url.port, 0));
            if c.0.is_null() {
                return Err(last(&what));
            }
            let v = wide(verb);
            let p = wide(&url.path);
            let flags = if url.secure { WINHTTP_FLAG_SECURE } else { 0 } | WINHTTP_FLAG_REFRESH;
            let r = H(WinHttpOpenRequest(c.0, v.as_ptr(), p.as_ptr(), std::ptr::null(), std::ptr::null(), std::ptr::null(), flags));
            if r.0.is_null() {
                return Err(last(&what));
            }
            let never: u32 = WINHTTP_OPTION_REDIRECT_POLICY_NEVER;
            WinHttpSetOption(r.0, WINHTTP_OPTION_REDIRECT_POLICY, &never as *const u32 as *const c_void, 4);
            let nocookies: u32 = WINHTTP_DISABLE_COOKIES;
            WinHttpSetOption(r.0, WINHTTP_OPTION_DISABLE_FEATURE, &nocookies as *const u32 as *const c_void, 4);
            if let Some(a) = accept {
                let hdr: Vec<u16> = format!("Accept: {a}").encode_utf16().collect();
                WinHttpAddRequestHeaders(r.0, hdr.as_ptr(), hdr.len() as u32, WINHTTP_ADDREQ_FLAG_ADD);
            }
            if cancelled(cancel) {
                return Err(SysError::Cancelled);
            }
            if WinHttpSendRequest(r.0, std::ptr::null(), 0, std::ptr::null(), 0, 0, 0) == 0 {
                return Err(last(&what));
            }
            if WinHttpReceiveResponse(r.0, std::ptr::null_mut()) == 0 {
                return Err(last(&what));
            }
            let mut head = Head::default();
            let mut status: u32 = 0;
            let mut len = 4u32;
            if WinHttpQueryHeaders(
                r.0,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                std::ptr::null(),
                &mut status as *mut u32 as *mut c_void,
                &mut len,
                std::ptr::null_mut(),
            ) == 0
            {
                return Err(SysError::Other(format!("{what}: no status")));
            }
            head.status = status;
            let mut cl: u64 = 0;
            let mut len = 8u32;
            if WinHttpQueryHeaders(
                r.0,
                WINHTTP_QUERY_CONTENT_LENGTH | WINHTTP_QUERY_FLAG_NUMBER64,
                std::ptr::null(),
                &mut cl as *mut u64 as *mut c_void,
                &mut len,
                std::ptr::null_mut(),
            ) != 0
            {
                head.length = Some(cl);
            }
            let mut buf = vec![0u16; 4096];
            let mut blen = (buf.len() * 2) as u32;
            if WinHttpQueryHeaders(r.0, WINHTTP_QUERY_LOCATION, std::ptr::null(), buf.as_mut_ptr() as *mut c_void, &mut blen, std::ptr::null_mut()) != 0 {
                head.location = Some(String::from_utf16_lossy(&buf[..(blen as usize / 2)]));
            }
            let mut got = 0u64;
            if verb == "HEAD" || !want_body(&head) {
                return Ok((head, 0));
            }
            let mut chunk = vec![0u8; 64 * 1024];
            loop {
                if cancelled(cancel) {
                    return Err(SysError::Cancelled);
                }
                let mut n = 0u32;
                if WinHttpReadData(r.0, chunk.as_mut_ptr() as *mut c_void, chunk.len() as u32, &mut n) == 0 {
                    let code = GetLastError();
                    let e = map_winhttp(code, &what);
                    return Err(match e {
                        SysError::Cancelled | SysError::Secure(_) => e,
                        _ => SysError::BrokenDownload(format!(
                            "the connection dropped after {got}{} bytes (WinHTTP {code})",
                            head.length.map(|l| format!(" of {l}")).unwrap_or_default()
                        )),
                    });
                }
                if n == 0 {
                    break;
                }
                got += n as u64;
                body(&chunk[..n as usize])?;
            }
            Ok((head, got))
        }
    }

    /// A small text answer (an API list, a page), at most `max` bytes. No redirects followed.
    pub fn get_text(&self, url: &Url, accept: Option<&str>, max: usize, cancel: Option<&AtomicBool>) -> Result<(Head, String), SysError> {
        let mut out = Vec::new();
        let (head, _) = self
            .exchange("GET", url, accept, cancel, &|h| h.status == 200, &mut |b| {
                if out.len() + b.len() > max {
                    return Err(SysError::Other("answer too large".into()));
                }
                out.extend_from_slice(b);
                Ok(())
            })
            .map_err(|e| match e {
                SysError::BrokenDownload(d) => SysError::Offline(d),
                e => e,
            })?;
        Ok((head, String::from_utf8_lossy(&out).into_owned()))
    }
}

fn cancelled(c: Option<&AtomicBool>) -> bool {
    c.map(|c| c.load(Ordering::Relaxed)).unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn urls() {
        let u = Url::parse("https://github.com/real4tk/FastViewer/releases/download/v1.0.0/FastViewer-1.0.0.zip").unwrap();
        assert_eq!((u.secure, u.host.as_str(), u.port), (true, "github.com", 443));
        assert_eq!(u.path, "/real4tk/FastViewer/releases/download/v1.0.0/FastViewer-1.0.0.zip");
        let l = Url::parse("http://127.0.0.1:8123/x?y=1").unwrap();
        assert_eq!((l.port, l.path.as_str()), (8123, "/x?y=1"));
        assert_eq!(u.join("/a").unwrap().to_string(), "https://github.com/a");
        assert!(Url::parse("https://user@evil.com/").is_none());
        assert!(Url::parse("file:///c:/x").is_none());
        assert_eq!(Url::parse("https://GitHub.com").unwrap().to_string(), "https://github.com/");
    }
}
