// A small JSON reader and writer: fvdict's questions and answers (one object a line), the saved words
// (words.jsonl, shared with 1.34) and Yandex Translate's answer. Objects keep their order.

#[derive(Clone, Debug, PartialEq, Default)]
pub enum J {
    #[default]
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<J>),
    Obj(Vec<(String, J)>),
}

/// Nested deeper than this is refused (nothing we read is; a made-up file must not overflow the stack).
const DEEPEST: u32 = 64;

impl J {
    pub fn parse(s: &str) -> Option<J> {
        let mut p = P { b: s.as_bytes(), i: 0 };
        p.space();
        let v = p.value(0)?;
        p.space();
        (p.i == p.b.len()).then_some(v)
    }
    pub fn get(&self, key: &str) -> Option<&J> {
        match self {
            J::Obj(v) => v.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }
    pub fn has(&self, key: &str) -> bool {
        self.get(key).is_some()
    }
    /// A text (a number or true / false as text too, as 1.34 reads them); None when missing or null.
    pub fn str(&self, key: &str) -> Option<String> {
        match self.get(key)? {
            J::Str(s) => Some(s.clone()),
            J::Num(n) => Some(num(*n)),
            J::Bool(b) => Some(b.to_string()),
            _ => None,
        }
    }
    /// The same, "" counting as missing.
    pub fn text(&self, key: &str) -> Option<String> {
        self.str(key).filter(|s| !s.is_empty())
    }
    pub fn bool(&self, key: &str) -> bool {
        matches!(self.get(key), Some(J::Bool(true)))
    }
    pub fn num(&self, key: &str) -> Option<f64> {
        match self.get(key)? {
            J::Num(n) => Some(*n),
            J::Str(s) => s.trim().parse().ok(),
            _ => None,
        }
    }
    pub fn list(&self, key: &str) -> &[J] {
        match self.get(key) {
            Some(J::Arr(v)) => v,
            _ => &[],
        }
    }
    pub fn strings(&self, key: &str) -> Vec<String> {
        self.list(key).iter().filter_map(|x| if let J::Str(s) = x { Some(s.clone()) } else { None }).collect()
    }
    pub fn set(&mut self, key: &str, v: J) {
        if let J::Obj(o) = self {
            match o.iter_mut().find(|(k, _)| k == key) {
                Some(x) => x.1 = v,
                None => o.push((key.into(), v)),
            }
        }
    }
    pub fn write(&self) -> String {
        let mut s = String::new();
        self.put(&mut s);
        s
    }
    fn put(&self, o: &mut String) {
        match self {
            J::Null => o.push_str("null"),
            J::Bool(b) => o.push_str(if *b { "true" } else { "false" }),
            J::Num(n) => o.push_str(&num(*n)),
            J::Str(s) => put_str(o, s),
            J::Arr(v) => {
                o.push('[');
                for (i, x) in v.iter().enumerate() {
                    if i > 0 {
                        o.push(',');
                    }
                    x.put(o);
                }
                o.push(']');
            }
            J::Obj(v) => {
                o.push('{');
                for (i, (k, x)) in v.iter().enumerate() {
                    if i > 0 {
                        o.push(',');
                    }
                    put_str(o, k);
                    o.push(':');
                    x.put(o);
                }
                o.push('}');
            }
        }
    }
}

impl From<&str> for J {
    fn from(s: &str) -> J {
        J::Str(s.into())
    }
}
impl From<String> for J {
    fn from(s: String) -> J {
        J::Str(s)
    }
}
/// A missing text is written as null (as 1.34 does).
impl From<Option<String>> for J {
    fn from(s: Option<String>) -> J {
        s.map(J::Str).unwrap_or(J::Null)
    }
}

pub fn obj(v: Vec<(&str, J)>) -> J {
    J::Obj(v.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
}

fn num(n: f64) -> String {
    if !n.is_finite() {
        "0".into()
    } else if n == n.trunc() && n.abs() < 1e15 {
        format!("{}", n as i64)
    } else {
        format!("{n}")
    }
}

fn put_str(o: &mut String, s: &str) {
    o.push('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            // (U+2028 / U+2029 and U+0085 count as line ends for some readers: one word must stay one line)
            c if (c as u32) < 0x20 || matches!(c as u32, 0x85 | 0x2028 | 0x2029) => {
                o.push('\\');
                o.push_str(&format!("u{:04x}", c as u32));
            }
            c => o.push(c),
        }
    }
    o.push('"');
}

struct P<'a> {
    b: &'a [u8],
    i: usize,
}

impl P<'_> {
    fn space(&mut self) {
        while self.b.get(self.i).is_some_and(|c| matches!(c, b' ' | b'\t' | b'\r' | b'\n')) {
            self.i += 1;
        }
    }
    fn eat(&mut self, w: &str) -> Option<()> {
        if self.b[self.i..].starts_with(w.as_bytes()) {
            self.i += w.len();
            Some(())
        } else {
            None
        }
    }
    fn value(&mut self, deep: u32) -> Option<J> {
        if deep > DEEPEST {
            return None;
        }
        match self.b.get(self.i)? {
            b'n' => self.eat("null").map(|_| J::Null),
            b't' => self.eat("true").map(|_| J::Bool(true)),
            b'f' => self.eat("false").map(|_| J::Bool(false)),
            b'"' => self.string().map(J::Str),
            b'[' => {
                self.i += 1;
                let mut v = Vec::new();
                self.space();
                if self.b.get(self.i) == Some(&b']') {
                    self.i += 1;
                    return Some(J::Arr(v));
                }
                loop {
                    self.space();
                    v.push(self.value(deep + 1)?);
                    self.space();
                    match self.b.get(self.i)? {
                        b',' => self.i += 1,
                        b']' => {
                            self.i += 1;
                            return Some(J::Arr(v));
                        }
                        _ => return None,
                    }
                }
            }
            b'{' => {
                self.i += 1;
                let mut v = Vec::new();
                self.space();
                if self.b.get(self.i) == Some(&b'}') {
                    self.i += 1;
                    return Some(J::Obj(v));
                }
                loop {
                    self.space();
                    let k = self.string()?;
                    self.space();
                    self.eat(":")?;
                    self.space();
                    v.push((k, self.value(deep + 1)?));
                    self.space();
                    match self.b.get(self.i)? {
                        b',' => self.i += 1,
                        b'}' => {
                            self.i += 1;
                            return Some(J::Obj(v));
                        }
                        _ => return None,
                    }
                }
            }
            _ => {
                let s = self.i;
                while self.b.get(self.i).is_some_and(|c| c.is_ascii_digit() || matches!(c, b'-' | b'+' | b'.' | b'e' | b'E')) {
                    self.i += 1;
                }
                std::str::from_utf8(&self.b[s..self.i]).ok()?.parse().ok().map(J::Num)
            }
        }
    }
    fn hex4(&mut self) -> Option<u32> {
        let h = std::str::from_utf8(self.b.get(self.i..self.i + 4)?).ok()?;
        self.i += 4;
        u32::from_str_radix(h, 16).ok()
    }
    fn string(&mut self) -> Option<String> {
        if self.b.get(self.i) != Some(&b'"') {
            return None;
        }
        self.i += 1;
        let mut out: Vec<u8> = Vec::new();
        loop {
            let c = *self.b.get(self.i)?;
            self.i += 1;
            match c {
                b'"' => return String::from_utf8(out).ok(),
                b'\\' => {
                    let e = *self.b.get(self.i)?;
                    self.i += 1;
                    let ch = match e {
                        b'n' => '\n',
                        b'r' => '\r',
                        b't' => '\t',
                        b'b' => '\u{8}',
                        b'f' => '\u{c}',
                        b'u' => {
                            let mut v = self.hex4()?;
                            if (0xD800..0xDC00).contains(&v) && self.b.get(self.i) == Some(&b'\\') && self.b.get(self.i + 1) == Some(&b'u') {
                                self.i += 2;
                                let lo = self.hex4()?;
                                v = if (0xDC00..0xE000).contains(&lo) { 0x10000 + ((v - 0xD800) << 10) + (lo - 0xDC00) } else { 0xFFFD };
                            }
                            char::from_u32(v).unwrap_or('\u{FFFD}')
                        }
                        e => e as char,
                    };
                    let mut b = [0u8; 4];
                    out.extend_from_slice(ch.encode_utf8(&mut b).as_bytes());
                }
                c => out.push(c),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_and_writes() {
        let s = r#"{"word":"смотре\u0301ть","at":12.345,"n":3,"x":null,"forms":["a","b"],"ok":true,"q":"\"\\\n\u0027\uD83D\uDE00"}"#;
        let j = J::parse(s).unwrap();
        assert_eq!(j.str("word").unwrap(), "смотре\u{301}ть");
        assert_eq!(j.num("at"), Some(12.345));
        assert_eq!(j.str("n").unwrap(), "3");
        assert_eq!(j.str("x"), None);
        assert_eq!(j.strings("forms"), ["a", "b"]);
        assert!(j.bool("ok"));
        assert_eq!(j.str("q").unwrap(), "\"\\\n'\u{1F600}");
        assert_eq!(J::parse(&j.write()).unwrap(), j);
        assert!(!J::from("a\u{2028}b").write().contains('\u{2028}'));
    }

    #[test]
    fn broken_is_none() {
        for s in ["", "{", "{\"a\":}", "[1,]", "{\"a\":1} x", "nul", "\"abc", "{\"a\" 1}", "\"\\u12\""] {
            assert!(J::parse(s).is_none(), "{s}");
        }
        assert!(J::parse(&"[".repeat(100_000)).is_none());
    }
}
