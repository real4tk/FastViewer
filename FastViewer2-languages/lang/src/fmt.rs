//! Numbers, sizes, durations, dates and times, each language's own way:
//!
//! | | English (US) | Dutch | Russian |
//! |---|---|---|---|
//! | number | 1,234.5 | 1.234,5 | 1 234,5 (no-break space) |
//! | size | 4.1 MB, 512 KB, 12 bytes | 4,1 MB, 512 KB, 12 bytes | 4,1 МБ, 512 КБ, 12 байт |
//! | seconds | 4.0 s | 4,0 s | 4,0 с |
//! | percent | 45% | 45% | 45 % |
//! | date | Dec 4, 2026 / 12/4/2026 | 4 dec. 2026 / 4-12-2026 | 4 дек. 2026 г. / 04.12.2026 |
//! | time | 14:05 | 14:05 | 14:05 |
//!
//! Unit words, month names and the date patterns are in the catalog (`catalog\language.txt`) so they are reviewed
//! with everything else. Every function has an `_in(lang, ...)` form; the plain one uses the language in use.
//! The English results are exactly what 2.0 writes today where 2.0 already writes that thing (sizes, seconds,
//! speeds), so connecting changes nothing in English but dates (see `date_time`).
use crate::{Lang, fill, lang, t_in, tn_in};

fn seps(l: Lang) -> (&'static str, &'static str) {
    match l {
        Lang::En => (",", "."),
        Lang::Nl => (".", ","),
        Lang::Ru => ("\u{00A0}", ","),
    }
}

/// A whole number with the language's thousands separator.
pub fn int(n: i64) -> String {
    int_in(lang(), n)
}
pub fn int_in(l: Lang, n: i64) -> String {
    let mut out = String::new();
    if n < 0 {
        out.push('-');
    }
    out += &grouped(l, &n.unsigned_abs().to_string());
    out
}

/// Digits with the language's thousands sign every three.
fn grouped(l: Lang, digits: &str) -> String {
    let (group, _) = seps(l);
    let mut out = String::new();
    let len = digits.len();
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (len - i) % 3 == 0 {
            out.push_str(group);
        }
        out.push(ch);
    }
    out
}

/// A number with `decimals` places (rounded like Rust's `{:.N}`), grouped and with the language's decimal sign.
pub fn dec(x: f64, decimals: usize) -> String {
    dec_in(lang(), x, decimals)
}
pub fn dec_in(l: Lang, x: f64, decimals: usize) -> String {
    let s = format!("{:.*}", decimals, x.abs());
    let (whole, frac) = match s.split_once('.') {
        Some((w, f)) => (w, Some(f)),
        None => (s.as_str(), None),
    };
    let neg = x < 0.0 && s.chars().any(|c| c.is_ascii_digit() && c != '0');
    let mut out = String::new();
    if neg {
        out.push('-');
    }
    out += &grouped(l, whole);
    if let Some(f) = frac {
        out += seps(l).1;
        out += f;
    }
    out
}

/// A size's number: the language's decimal sign, never grouped (2.0 writes "1000 KB" just under a megabyte and
/// "1234.5 GB"; Windows' own sizes aren't grouped below 10 000 either).
fn plain_dec(l: Lang, x: f64, decimals: usize) -> String {
    format!("{:.*}", decimals, x).replace('.', seps(l).1)
}

/// A file size as 2.0's Info pane and messages write it (1000-based like today's `human_size`): "4.1 GB",
/// "4.1 MB", "512 KB", "12 bytes".
pub fn size(bytes: u64) -> String {
    size_in(lang(), bytes)
}
pub fn size_in(l: Lang, bytes: u64) -> String {
    let b = bytes as f64;
    // the unit is chosen after rounding: 999,999,999 bytes is "1.0 GB", not "1000.0 MB" (2.0's human_size writes
    // the latter today; only these few values differ)
    if b >= 999_950_000.0 {
        unit(l, "unit.gb", &plain_dec(l, b / 1e9, 1))
    } else if b >= 999_500.0 {
        unit(l, "unit.mb", &plain_dec(l, b / 1e6, 1))
    } else if b >= 1e3 {
        unit(l, "unit.kb", &plain_dec(l, b / 1e3, 0))
    } else {
        tn_in(l, "unit.bytes", bytes as i64, &[])
    }
}

/// Megabytes as the editor writes them (`mb_text`): one decimal under 10 MB, none above.
pub fn mb(mb: f64) -> String {
    mb_in(lang(), mb)
}
pub fn mb_in(l: Lang, mb: f64) -> String {
    // (9.96 would round to "10.0": from 9.95 on it is whole, "10 MB")
    unit(l, "unit.mb", &plain_dec(l, mb, if mb < 9.95 { 1 } else { 0 }))
}

/// A size as the updater's messages write it (1024-based, `fvsystem::error::size_words`).
pub fn size_1024(bytes: u64) -> String {
    size_1024_in(lang(), bytes)
}
pub fn size_1024_in(l: Lang, bytes: u64) -> String {
    const MB: u64 = 1024 * 1024;
    if bytes >= 10 * MB {
        unit(l, "unit.mb", &bytes.div_ceil(MB).to_string())
    } else if bytes >= MB {
        unit(l, "unit.mb", &plain_dec(l, bytes as f64 / MB as f64, 1))
    } else {
        unit(l, "unit.kb", &bytes.div_ceil(1024).max(1).to_string())
    }
}

/// Seconds with one decimal: "4.0 s" (the editor's `secs_text`).
pub fn secs(s: f64) -> String {
    secs_in(lang(), s)
}
pub fn secs_in(l: Lang, s: f64) -> String {
    unit(l, "unit.s", &dec_in(l, s, 1))
}

/// Whole seconds: "2 s" (the slideshow speeds).
pub fn secs_whole_in(l: Lang, s: i64) -> String {
    unit(l, "unit.s", &int_in(l, s))
}

/// A percentage: "45%" (Russian "45 %").
pub fn percent(p: f64) -> String {
    percent_in(lang(), p)
}
pub fn percent_in(l: Lang, p: f64) -> String {
    let n = dec_in(l, p, 0);
    match l {
        Lang::Ru => format!("{n}\u{00A0}%"),
        _ => format!("{n}%"),
    }
}

/// A playing speed: "1.5×" (the video's `speed_label`: "2×", "0.25×").
pub fn speed(x: f64) -> String {
    speed_in(lang(), x)
}
pub fn speed_in(l: Lang, x: f64) -> String {
    let t = format!("{x}");
    let t = t.trim_end_matches(".0");
    format!("{}×", t.replace('.', seps(l).1))
}

/// A picture's size: "1920 × 1080" (digits never grouped: it reads as a size, not an amount).
pub fn pixels(w: u32, h: u32) -> String {
    format!("{w} × {h}")
}

/// Frames a second with no decimals: "60 fps" / "60 кадр/с".
pub fn fps_in(l: Lang, f: f64) -> String {
    unit(l, "unit.fps", &dec_in(l, f, 0))
}
pub fn fps(f: f64) -> String {
    fps_in(lang(), f)
}

/// A video time: "1:05" / "1:02:05", the same in every language.
pub fn clock(s: f64) -> String {
    let s = s.max(0.0).floor() as u64;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

pub(crate) fn unit(l: Lang, key: &str, number: &str) -> String {
    fill(t_in(l, key), &[("n", number)]).into_owned()
}

/// A local date and time (what Windows' SYSTEMTIME holds).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Civil {
    pub y: u16,
    pub m: u8,
    pub d: u8,
    pub h: u8,
    pub mi: u8,
}

impl Civil {
    pub fn new(y: u16, m: u8, d: u8, h: u8, mi: u8) -> Civil {
        Civil { y, m: m.clamp(1, 12), d, h, mi }
    }
    /// A file time (SystemTime) in this PC's time zone.
    pub fn local(t: std::time::SystemTime) -> Option<Civil> {
        crate::windows::local_civil(t)
    }
}

fn month(l: Lang, m: u8) -> &'static str {
    t_in(l, &format!("month.{}", m.clamp(1, 12)))
}

/// "Dec 4, 2026" / "4 dec. 2026" / "4 дек. 2026 г."
pub fn date(c: Civil) -> String {
    date_in(lang(), c)
}
pub fn date_in(l: Lang, c: Civil) -> String {
    let (d, y) = (c.d.to_string(), c.y.to_string());
    fill(t_in(l, "fmt.date"), &[("d", &d), ("mon", month(l, c.m)), ("y", &y)]).into_owned()
}

/// Windows' short date for the language: "12/4/2026" / "4-12-2026" / "04.12.2026".
pub fn date_short_in(l: Lang, c: Civil) -> String {
    let (d, m, y) = (c.d.to_string(), c.m.to_string(), c.y.to_string());
    let (dd, mm) = (format!("{:02}", c.d), format!("{:02}", c.m));
    fill(t_in(l, "fmt.dateShort"), &[("d", &d), ("m", &m), ("dd", &dd), ("mm", &mm), ("y", &y)]).into_owned()
}
pub fn date_short(c: Civil) -> String {
    date_short_in(lang(), c)
}

/// "14:05" in every language (24-hour: the user, 4 Dec 2026).
pub fn time(c: Civil) -> String {
    time_in(lang(), c)
}
pub fn time_in(l: Lang, c: Civil) -> String {
    let c = Civil { h: c.h.min(23), mi: c.mi.min(59), ..c };
    match l {
        // 24-hour time in every language (the user, 4 Dec 2026)
        _ => format!("{}:{:02}", c.h, c.mi),
    }
}

/// The Info pane's Modified / Created: "Dec 4, 2026, 14:05" / "4 dec. 2026 14:05" / "4 дек. 2026 г., 14:05".
/// (2.0 writes "2026-12-04 14:05" today; this is the language's own way.)
pub fn date_time(c: Civil) -> String {
    date_time_in(lang(), c)
}
pub fn date_time_in(l: Lang, c: Civil) -> String {
    fill(t_in(l, "fmt.dateTime"), &[("date", &date_in(l, c)), ("time", &time_in(l, c))]).into_owned()
}

/// A day this year with its time, for "the last on ...": "Nov 30 at 14:05" / "30 nov. om 14:05" /
/// "30 нояб. в 14:05".
pub fn day_time(c: Civil) -> String {
    day_time_in(lang(), c)
}
pub fn day_time_in(l: Lang, c: Civil) -> String {
    let d = c.d.to_string();
    fill(t_in(l, "fmt.dayTime"), &[("d", &d), ("mon", month(l, c.m)), ("time", &time_in(l, c))]).into_owned()
}
