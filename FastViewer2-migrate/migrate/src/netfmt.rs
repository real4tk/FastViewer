// Numbers the way FastViewer 1.x (.NET Framework 4.8, CultureInfo.InvariantCulture) reads and writes them, so a value
// 2.0 writes into 1.x's files reads back in 1.x exactly as 1.x itself would have written it.

/// `double.ToString(CultureInfo.InvariantCulture)` on .NET Framework: "G" = 15 significant digits, trailing zeros
/// dropped, scientific ("1E-05", "1.5E+15") when the exponent is -5 or lower, or 15 and up; "NaN", "Infinity".
pub fn fmt_double(x: f64) -> String {
    if x.is_nan() {
        return "NaN".into();
    }
    if x.is_infinite() {
        return if x > 0.0 { "Infinity".into() } else { "-Infinity".into() };
    }
    if x == 0.0 {
        return "0".into();
    }
    let s = format!("{:.14e}", x); // d.dddddddddddddde<exp>
    let (mant, exp) = s.split_once('e').unwrap();
    let mut exp: i32 = exp.parse().unwrap();
    let neg = mant.starts_with('-');
    let mut digits: String = mant.chars().filter(|c| c.is_ascii_digit()).collect();
    // (rounding to 15 digits can carry into a 16th: 9.99999999999999e5 stays 15 digits in Rust's output)
    while digits.len() > 1 && digits.ends_with('0') {
        digits.pop();
    }
    if digits.is_empty() {
        digits.push('0');
        exp = 0;
    }
    let sign = if neg { "-" } else { "" };
    if exp >= 15 || exp < -4 {
        let (first, rest) = digits.split_at(1);
        let e = if exp < 0 { format!("E-{:02}", -exp) } else { format!("E+{:02}", exp) };
        return if rest.is_empty() { format!("{sign}{first}{e}") } else { format!("{sign}{first}.{rest}{e}") };
    }
    if exp < 0 {
        let zeros = "0".repeat((-exp - 1) as usize);
        return format!("{sign}0.{zeros}{digits}");
    }
    let int_len = exp as usize + 1;
    if digits.len() <= int_len {
        format!("{sign}{digits}{}", "0".repeat(int_len - digits.len()))
    } else {
        format!("{sign}{}.{}", &digits[..int_len], &digits[int_len..])
    }
}

/// `double.Parse(v, NumberStyles.Float, CultureInfo.InvariantCulture)`: None where .NET throws.
pub fn parse_double(v: &str) -> Option<f64> {
    let t = v.trim();
    match t {
        "NaN" => return Some(f64::NAN),
        "Infinity" | "+Infinity" => return Some(f64::INFINITY),
        "-Infinity" => return Some(f64::NEG_INFINITY),
        _ => {}
    }
    let b = t.as_bytes();
    let mut i = 0;
    if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
        i += 1;
    }
    let mut digits = 0;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
        digits += 1;
    }
    if i < b.len() && b[i] == b'.' {
        i += 1;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
            digits += 1;
        }
    }
    if digits == 0 {
        return None;
    }
    if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
        i += 1;
        if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
            i += 1;
        }
        let s = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        if i == s {
            return None;
        }
    }
    if i != b.len() {
        return None;
    }
    let x: f64 = t.parse().ok()?;
    if x.is_infinite() { None } else { Some(x) } // (.NET Framework throws OverflowException)
}

/// `int.Parse(v, CultureInfo.InvariantCulture)` (NumberStyles.Integer): None where .NET throws.
pub fn parse_int(v: &str) -> Option<i32> {
    let t = v.trim();
    let b = t.as_bytes();
    let s = if !b.is_empty() && (b[0] == b'+' || b[0] == b'-') { 1 } else { 0 };
    if b.len() == s || !b[s..].iter().all(|c| c.is_ascii_digit()) {
        return None;
    }
    t.trim_start_matches('+').parse::<i32>().ok()
}

/// `long.Parse` (Integer style).
pub fn parse_long(v: &str) -> Option<i64> {
    let t = v.trim();
    let b = t.as_bytes();
    let s = if !b.is_empty() && (b[0] == b'+' || b[0] == b'-') { 1 } else { 0 };
    if b.len() == s || !b[s..].iter().all(|c| c.is_ascii_digit()) {
        return None;
    }
    t.trim_start_matches('+').parse::<i64>().ok()
}

/// `int.TryParse(..)` as used by soundVol (same rules as Parse).
pub fn try_int(v: &str) -> Option<i32> {
    parse_int(v)
}

/// 1.x's `Clamp(value, min, max, fallback)`: NaN or infinity -> the fallback.
pub fn clamp(x: f64, lo: f64, hi: f64, fallback: f64) -> f64 {
    if x.is_nan() || x.is_infinite() { fallback } else { x.max(lo).min(hi) }
}

/// `x.ToString("0.0", Invariant)` etc. on .NET Framework: the number is first taken to 15 significant digits, then
/// rounded ONCE, half away from zero, at the last decimal shown ("-0.0" comes out as "0.0").
pub fn fmt_fixed(x: f64, decimals: usize) -> String {
    if !x.is_finite() {
        return fmt_double(x);
    }
    let s = format!("{:.14e}", x.abs());
    let (mant, exp) = s.split_once('e').unwrap();
    let exp: i32 = exp.parse().unwrap();
    let sig: Vec<u8> = mant.bytes().filter(|c| c.is_ascii_digit()).map(|c| c - b'0').collect();
    let point = exp + 1; // the decimal point sits after this many of the significant digits
    let int_len = point.max(1) as usize;
    // integer digits, the decimals shown, and one more to round on
    let mut digits = vec![0u8; int_len + decimals + 1];
    for (i, d) in sig.iter().enumerate() {
        let idx = int_len as i64 - point as i64 + i as i64;
        if idx >= 0 && (idx as usize) < digits.len() {
            digits[idx as usize] = *d;
        }
    }
    let up = digits.pop().map(|d| d >= 5).unwrap_or(false);
    if up {
        let mut i = digits.len();
        loop {
            if i == 0 {
                digits.insert(0, 1);
                break;
            }
            i -= 1;
            if digits[i] == 9 {
                digits[i] = 0;
            } else {
                digits[i] += 1;
                break;
            }
        }
    }
    let int_len = digits.len() - decimals;
    let ip: String = digits[..int_len].iter().map(|d| (d + b'0') as char).collect();
    let fp: String = digits[int_len..].iter().map(|d| (d + b'0') as char).collect();
    let zero = digits.iter().all(|d| *d == 0);
    let sign = if x < 0.0 && !zero { "-" } else { "" };
    if decimals == 0 { format!("{sign}{ip}") } else { format!("{sign}{ip}.{fp}") }
}

/// `x.ToString("0.##")`-style: up to `decimals` decimals, trailing zeros (and the point) dropped.
pub fn fmt_upto(x: f64, decimals: usize) -> String {
    let s = fmt_fixed(x, decimals);
    if !s.contains('.') {
        return s;
    }
    let s = s.trim_end_matches('0').trim_end_matches('.').to_string();
    if s == "-0" { "0".into() } else { s }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn doubles_like_net_framework() {
        let cases: &[(f64, &str)] = &[
            (0.8, "0.8"),
            (2.5, "2.5"),
            (480.0, "480"),
            (0.1 + 0.2, "0.3"),
            (1200.0 / 3.0 * 2.0, "800"),
            (1.0 / 3.0, "0.333333333333333"),
            (1200.666666666666, "1200.66666666667"),
            (0.00001, "1E-05"),
            (0.0001, "0.0001"),
            (1e15, "1E+15"),
            (123456789012345.0, "123456789012345"),
            (-0.06, "-0.06"),
            (1.7f32 as f64, "1.70000004768372"),
            (f64::NAN, "NaN"),
        ];
        for (x, want) in cases {
            assert_eq!(fmt_double(*x), *want, "{x}");
        }
    }
    #[test]
    fn parsing_like_net() {
        assert_eq!(parse_double(" 2.5 "), Some(2.5));
        assert_eq!(parse_double("1e3"), Some(1000.0));
        assert_eq!(parse_double(".5"), Some(0.5));
        assert!(parse_double("NaN").unwrap().is_nan());
        assert_eq!(parse_double("abc"), None);
        assert_eq!(parse_double("1,5"), None);
        assert_eq!(parse_double("inf"), None);
        assert_eq!(parse_int("2"), Some(2));
        assert_eq!(parse_int("2.0"), None);
        assert_eq!(parse_int(" -3 "), Some(-3));
        assert_eq!(fmt_fixed(12.25, 1), "12.3");
        assert_eq!(fmt_fixed(0.04, 1), "0.0");
        // rounded once (double rounding gave 12.1 / -14.71)
        assert_eq!(fmt_fixed(12.04996, 1), "12.0");
        assert_eq!(fmt_upto(-14.704996, 2), "-14.7");
        assert_eq!(fmt_fixed(0.05, 1), "0.1");
        assert_eq!(fmt_fixed(9.96, 1), "10.0");
        assert_eq!(fmt_fixed(-0.04, 1), "0.0");
        assert_eq!(fmt_fixed(1234.5678, 0), "1235");
        assert_eq!(fmt_fixed(0.00049, 4), "0.0005");
        assert_eq!(fmt_upto(-23.104, 2), "-23.1");
        assert_eq!(fmt_upto(-23.0, 2), "-23");
    }
}
