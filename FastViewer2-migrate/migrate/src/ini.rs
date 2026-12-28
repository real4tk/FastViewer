// A settings file as lines, kept exactly as it is on disk (encoding, byte-order mark, line ends, order, comments,
// duplicates, lines 1.x skips), so 2.0 can change one value without touching a single other byte.
//
// Reading follows 1.x (FastViewer.cs LoadSettings): `File.ReadAllLines` (UTF-8 unless a byte-order mark says
// otherwise; "\r\n", "\n" and "\r" all end a line), each line split at its FIRST '=', key and value trimmed; a line
// without '=' is skipped; when a key comes twice the LAST one counts (every line is applied in order).

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Encoding {
    Utf8,
    Utf8Bom,
    Utf16Le,
    Utf16Be,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Doc {
    pub encoding: Encoding,
    /// The line end used when a line is added ("\r\n" unless the file uses another).
    pub newline: String,
    /// Each line's text and the end that followed it ("" for a last line without one).
    lines: Vec<(String, String)>,
    /// False when the bytes weren't valid text in their encoding (then `bytes()` would not give them back).
    pub lossless: bool,
}

impl Default for Doc {
    fn default() -> Doc {
        Doc { encoding: Encoding::Utf8, newline: "\r\n".into(), lines: Vec::new(), lossless: true }
    }
}

/// 1.x's split of one line: Some((key, value)) both trimmed, None when there is no '='.
pub fn kv(line: &str) -> Option<(&str, &str)> {
    let (k, v) = line.split_once('=')?;
    Some((k.trim_matches(is_net_space), v.trim_matches(is_net_space)))
}

/// .NET 4.x String.Trim() whitespace = Char.IsWhiteSpace = Unicode White_Space (also NEL and no-break space).
fn is_net_space(c: char) -> bool {
    c.is_whitespace()
}

impl Doc {
    pub fn parse(bytes: &[u8]) -> Doc {
        let (encoding, text, lossless) = decode(bytes);
        let mut lines = Vec::new();
        let mut cur = String::new();
        let mut it = text.chars().peekable();
        let mut crlf = 0;
        let mut lf = 0;
        let mut cr = 0;
        while let Some(c) = it.next() {
            match c {
                '\r' => {
                    if it.peek() == Some(&'\n') {
                        it.next();
                        lines.push((std::mem::take(&mut cur), "\r\n".to_string()));
                        crlf += 1;
                    } else {
                        lines.push((std::mem::take(&mut cur), "\r".to_string()));
                        cr += 1;
                    }
                }
                '\n' => {
                    lines.push((std::mem::take(&mut cur), "\n".to_string()));
                    lf += 1;
                }
                _ => cur.push(c),
            }
        }
        if !cur.is_empty() {
            lines.push((cur, String::new()));
        }
        let newline = if lf > crlf && lf >= cr { "\n" } else if cr > crlf && cr > lf { "\r" } else { "\r\n" };
        Doc { encoding, newline: newline.into(), lines, lossless }
    }

    pub fn read(path: &std::path::Path) -> std::io::Result<Doc> {
        Ok(Doc::parse(&std::fs::read(path)?))
    }

    pub fn bytes(&self) -> Vec<u8> {
        let mut text = String::new();
        for (l, end) in &self.lines {
            text += l;
            text += end;
        }
        encode(self.encoding, &text)
    }

    /// Every line's text (without its end).
    pub fn lines(&self) -> impl Iterator<Item = &str> {
        self.lines.iter().map(|(l, _)| l.as_str())
    }

    /// Every (key, value) in file order, as 1.x splits them (duplicates included).
    pub fn entries(&self) -> Vec<(String, String)> {
        self.lines().filter_map(kv).map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    /// The value 1.x ends up with for this key (the last line that has it).
    pub fn get(&self, key: &str) -> Option<String> {
        self.lines().filter_map(kv).filter(|(k, _)| *k == key).last().map(|(_, v)| v.to_string())
    }

    pub fn has(&self, key: &str) -> bool {
        self.lines().filter_map(kv).any(|(k, _)| k == key)
    }

    /// Sets `key=value`: the last line with that key gets the new text (the others stay as they are: 1.x reads
    /// the last one), else a line is added at the end. Returns false when nothing changed.
    pub fn set(&mut self, key: &str, value: &str) -> bool {
        let want = format!("{key}={value}");
        let idx = self.lines.iter().rposition(|(l, _)| kv(l).map(|(k, _)| k == key).unwrap_or(false));
        match idx {
            Some(i) => {
                if self.lines[i].0 == want {
                    return false;
                }
                self.lines[i].0 = want;
                // (a file edited by hand without a last line end: it gets one now, or every save waited 0.3 s for the
                // "rest" of it: second code review, B4)
                self.end_last();
            }
            None => {
                // the last line may have no line end yet
                if let Some(last) = self.lines.last_mut() {
                    if last.1.is_empty() {
                        last.1 = self.newline.clone();
                    }
                }
                self.lines.push((want, self.newline.clone()));
            }
        }
        true
    }

    fn end_last(&mut self) {
        if let Some(last) = self.lines.last_mut().filter(|l| l.1.is_empty()) {
            last.1 = self.newline.clone();
        }
    }

    /// Removes every line with this key. Returns false when there was none.
    pub fn remove(&mut self, key: &str) -> bool {
        let before = self.lines.len();
        self.lines.retain(|(l, _)| kv(l).map(|(k, _)| k != key).unwrap_or(true));
        before != self.lines.len()
    }

    /// Removes every line whose key matches.
    pub fn remove_where(&mut self, f: impl Fn(&str) -> bool) -> bool {
        let before = self.lines.len();
        self.lines.retain(|(l, _)| kv(l).map(|(k, _)| !f(k)).unwrap_or(true));
        before != self.lines.len()
    }

    /// Replaces the lines whose key matches by `new` lines: they go where the first matching line was (or at the
    /// end). Used for a block that belongs together (the Custom look). Returns false when the text is unchanged.
    pub fn replace_block(&mut self, f: impl Fn(&str) -> bool, new: &[(String, String)]) -> bool {
        let old: Vec<String> = self.lines.iter().filter(|(l, _)| kv(l).map(|(k, _)| f(k)).unwrap_or(false)).map(|(l, _)| l.clone()).collect();
        let want: Vec<String> = new.iter().map(|(k, v)| format!("{k}={v}")).collect();
        if old == want {
            return false;
        }
        let at = self.lines.iter().position(|(l, _)| kv(l).map(|(k, _)| f(k)).unwrap_or(false));
        self.lines.retain(|(l, _)| kv(l).map(|(k, _)| !f(k)).unwrap_or(true));
        let at = at.map(|a| a.min(self.lines.len())).unwrap_or(self.lines.len());
        if at == self.lines.len() {
            if let Some(last) = self.lines.last_mut() {
                if last.1.is_empty() {
                    last.1 = self.newline.clone();
                }
            }
        }
        for (i, w) in want.into_iter().enumerate() {
            self.lines.insert(at + i, (w, self.newline.clone()));
        }
        self.end_last();
        true
    }

    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }
}

fn decode(b: &[u8]) -> (Encoding, String, bool) {
    if b.starts_with(&[0xEF, 0xBB, 0xBF]) {
        let s = std::str::from_utf8(&b[3..]);
        return (Encoding::Utf8Bom, s.map(|x| x.to_string()).unwrap_or_else(|_| String::from_utf8_lossy(&b[3..]).into_owned()), s.is_ok());
    }
    if b.starts_with(&[0xFF, 0xFE]) || b.starts_with(&[0xFE, 0xFF]) {
        let le = b[0] == 0xFF;
        let body = &b[2..];
        let units: Vec<u16> = body.chunks(2).map(|c| if c.len() == 2 { if le { u16::from_le_bytes([c[0], c[1]]) } else { u16::from_be_bytes([c[0], c[1]]) } } else { 0xFFFD }).collect();
        let s = String::from_utf16(&units);
        let ok = s.is_ok() && body.len() % 2 == 0;
        return (if le { Encoding::Utf16Le } else { Encoding::Utf16Be }, s.unwrap_or_else(|_| String::from_utf16_lossy(&units)), ok);
    }
    let s = std::str::from_utf8(b);
    (Encoding::Utf8, s.map(|x| x.to_string()).unwrap_or_else(|_| String::from_utf8_lossy(b).into_owned()), s.is_ok())
}

fn encode(e: Encoding, text: &str) -> Vec<u8> {
    match e {
        Encoding::Utf8 => text.as_bytes().to_vec(),
        Encoding::Utf8Bom => [&[0xEF, 0xBB, 0xBF][..], text.as_bytes()].concat(),
        Encoding::Utf16Le => [0xFF, 0xFE].into_iter().chain(text.encode_utf16().flat_map(|u| u.to_le_bytes())).collect(),
        Encoding::Utf16Be => [0xFE, 0xFF].into_iter().chain(text.encode_utf16().flat_map(|u| u.to_be_bytes())).collect(),
    }
}

/// Writes a file through a temporary file next to it, so a crash never leaves half a file. The temporary name is
/// unique per process and call (two windows saving at once never share one), and the swap is retried for a moment
/// while another program (1.x reading or writing the file: it doesn't allow delete sharing) has the file open.
pub fn write_atomic(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::sync::atomic::{AtomicU32, Ordering};
    static N: AtomicU32 = AtomicU32::new(0);
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(format!(".fv2tmp{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    let tmp = std::path::PathBuf::from(tmp);
    // (a write that fails half-way, a full disk: the temporary file goes too, never left beside settings.ini)
    if let Err(e) = std::fs::write(&tmp, bytes) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    let mut tries = 0;
    loop {
        match std::fs::rename(&tmp, path) {
            Ok(()) => return Ok(()),
            Err(e) => {
                // ERROR_ACCESS_DENIED / ERROR_SHARING_VIOLATION while 1.x has the file open: wait a little (0.5 s)
                let busy = e.kind() == std::io::ErrorKind::PermissionDenied || e.raw_os_error() == Some(32);
                if busy && tries < 20 {
                    tries += 1;
                    std::thread::sleep(std::time::Duration::from_millis(25));
                    continue;
                }
                let _ = std::fs::remove_file(&tmp);
                return Err(e);
            }
        }
    }
}

/// Reads a file 1.x may be writing at this moment (File.WriteAllLines empties the file, then writes it): a missing
/// file is an empty document; a file that changes while it is read, or that doesn't end with a line end (cut off in
/// the middle of 1.x's write), is read again a few times; any other read error is an error (never "empty").
pub fn read_settled(path: &std::path::Path) -> std::io::Result<Doc> {
    let stamp = |p: &std::path::Path| std::fs::metadata(p).ok().and_then(|m| Some((m.modified().ok()?, m.len())));
    let mut last_err = None;
    for _ in 0..8 {
        let before = stamp(path);
        match std::fs::read(path) {
            Ok(b) => {
                let whole = b.is_empty() || b.ends_with(b"\n") || b.ends_with(b"\r") || b.ends_with(b"\n\0") || b.ends_with(b"\r\0") || b.ends_with(b"\0\n") || b.ends_with(b"\0\r");
                // (nobody has touched it for 2 seconds: nobody is in the middle of writing it, it was edited by hand)
                let quiet = || before.is_some_and(|(t, _)| t.elapsed().is_ok_and(|e| e.as_secs() >= 2));
                if stamp(path) == before && !b.is_empty() && (whole || quiet()) {
                    return Ok(Doc::parse(&b));
                }
                if stamp(path) == before && b.is_empty() {
                    // empty: maybe 1.x is about to write it; one more look after a moment
                    std::thread::sleep(std::time::Duration::from_millis(40));
                    if stamp(path) == before {
                        return Ok(Doc::parse(&b));
                    }
                    continue;
                }
                last_err = Some(std::io::Error::other("the file changed while it was read"));
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Doc::default()),
            Err(e) => last_err = Some(e),
        }
        std::thread::sleep(std::time::Duration::from_millis(40));
    }
    // a file without a final line end that stays that way is a file someone edited by hand: take it
    match std::fs::read(path) {
        Ok(b) if last_err.as_ref().map(|e| e.kind() == std::io::ErrorKind::Other).unwrap_or(false) => Ok(Doc::parse(&b)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Doc::default()),
        _ => Err(last_err.unwrap_or_else(|| std::io::Error::other("couldn't read"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bytes_come_back_exactly() {
        for src in [
            &b"a=1\r\nb=2\r\n"[..],
            b"a=1\nb=2",
            b"\xEF\xBB\xBFa=1\r\n\r\n# x\r\nb = 2 \r\n",
            b"a=1\rb=2\r",
            b"\xFF\xFEa\x00=\x001\x00\r\x00\n\x00",
            b"",
        ] {
            let d = Doc::parse(src);
            assert_eq!(d.bytes(), src);
            assert!(d.lossless);
        }
    }
    #[test]
    fn last_wins_and_set_in_place() {
        let mut d = Doc::parse(b"look=Photos\r\nx\r\nlook = Clean \r\nend=1");
        assert_eq!(d.get("look").as_deref(), Some("Clean"));
        assert!(d.set("look", "Midnight"));
        assert!(!d.set("look", "Midnight"));
        assert_eq!(d.bytes(), b"look=Photos\r\nx\r\nlook=Midnight\r\nend=1\r\n");
        assert!(d.set("new", "v"));
        assert_eq!(d.bytes(), b"look=Photos\r\nx\r\nlook=Midnight\r\nend=1\r\nnew=v\r\n");
        assert!(d.remove("look"));
        assert_eq!(d.bytes(), b"x\r\nend=1\r\nnew=v\r\n");
    }
    #[test]
    fn block_replace() {
        let mut d = Doc::parse(b"a=1\r\ncustomBase=Clean\r\ncustom.x=1\r\nb=2\r\ncustom.y=2\r\n");
        let f = |k: &str| k == "customBase" || k.starts_with("custom.");
        assert!(!d.replace_block(f, &[("customBase".into(), "Clean".into()), ("custom.x".into(), "1".into()), ("custom.y".into(), "2".into())]));
        assert!(d.replace_block(f, &[("customBase".into(), "Photos".into())]));
        assert_eq!(d.bytes(), b"a=1\r\ncustomBase=Photos\r\nb=2\r\n");
    }
}
