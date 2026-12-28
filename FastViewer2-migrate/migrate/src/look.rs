// The Custom look: one block of lines (customBase, customName, custom.<part>) in settings.ini, and .fvlook files.
use crate::v1;
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Custom {
    pub base: String,
    pub name: String,
    /// part -> value (Dark.Accent, font, barShade...), sorted like 1.x writes them (ordinal).
    pub parts: BTreeMap<String, String>,
}

pub fn in_block(key: &str) -> bool {
    key == "customBase" || key == "customName" || key.starts_with("custom.")
}

impl Custom {
    /// From lines (last one of a key wins). None when there is no line of the block at all.
    pub fn from_entries<'a>(entries: impl Iterator<Item = (&'a str, &'a str)>) -> Option<Custom> {
        let mut c = Custom { base: "Photos".into(), name: "My look".into(), parts: BTreeMap::new() };
        let mut any = false;
        for (k, v) in entries {
            match k {
                "customBase" => {
                    c.base = v.into();
                    any = true;
                }
                "customName" => {
                    c.name = v.into();
                    any = true;
                }
                _ => {
                    if let Some(p) = k.strip_prefix("custom.") {
                        c.parts.insert(p.into(), v.into());
                        any = true;
                    }
                }
            }
        }
        any.then_some(c)
    }

    /// The lines as 1.x writes them: customBase, customName, then custom.<part> in ordinal order.
    pub fn lines(&self) -> Vec<(String, String)> {
        let mut out = vec![("customBase".to_string(), self.base.clone()), ("customName".to_string(), self.name.replace(['\r', '\n'], " "))];
        for (k, v) in &self.parts {
            out.push((format!("custom.{k}"), v.clone()));
        }
        out
    }

    /// The part of the look 1.x can hold (only its parts), when it is built on a look 1.x has.
    pub fn for_v1(&self) -> Option<Custom> {
        if !v1::LOOKS.contains(&self.base.as_str()) {
            return None;
        }
        Some(Custom { base: self.base.clone(), name: self.name.clone(), parts: self.parts.iter().filter(|(k, _)| v1::is_custom_key(k)).map(|(k, v)| (k.clone(), v.clone())).collect() })
    }

    /// Same look for 1.x (as 1.x would load both).
    pub fn same_in_v1(&self, other: &Custom) -> bool {
        let a = crate::v1::V1::load(&lines_text(&self.lines()));
        let b = crate::v1::V1::load(&lines_text(&other.lines()));
        a.custom_base == b.custom_base && a.custom_name == b.custom_name && a.custom == b.custom
    }

    /// 2.0's .fvlook text (1.x's format: header, name, base, the parts in ordinal order; CRLF).
    pub fn fvlook(&self) -> String {
        let mut out = format!("{FVLOOK_HEADER}\r\nname={}\r\nbase={}\r\n", self.name, self.base);
        for (k, v) in &self.parts {
            out += &format!("{k}={v}\r\n");
        }
        out
    }
}

pub fn lines_text(lines: &[(String, String)]) -> String {
    lines.iter().map(|(k, v)| format!("{k}={v}\r\n")).collect()
}

pub const FVLOOK_HEADER: &str = "FastViewer look";

/// What 1.x's Import look (CustomLook.cs ImportLook) takes from a .fvlook file: (name, base, parts, lines left out).
/// None = "That isn't a FastViewer look file." `file_stem` is the name when the file has none.
pub fn import_1x(text: &str, file_stem: &str) -> Option<(String, String, BTreeMap<String, String>, usize)> {
    let doc = crate::ini::Doc::parse(text.as_bytes());
    let lines: Vec<&str> = doc.lines().take(500).collect();
    if lines.is_empty() || lines[0].trim() != FVLOOK_HEADER {
        return None;
    }
    let mut name = file_stem.to_string();
    let mut base = "Photos".to_string();
    let mut parts = BTreeMap::new();
    let mut skipped = 0;
    for l in &lines[1..] {
        let Some((k, v)) = crate::ini::kv(l) else { continue };
        match k {
            "name" => {
                if !v.is_empty() {
                    let u: Vec<u16> = v.encode_utf16().take(40).collect();
                    name = String::from_utf16_lossy(&u);
                }
            }
            "base" => {
                if v1::LOOKS.contains(&v) {
                    base = v.into();
                }
            }
            _ => {
                if v1::is_custom_key(k) && value_ok_1x(k, v) {
                    parts.insert(k.to_string(), v.to_string());
                } else {
                    skipped += 1;
                }
            }
        }
    }
    Some((name, base, parts, skipped))
}

/// 1.x's ApplyCustomValue doesn't throw for the value (CustomLook.cs): only colours (ParseColor: '#' optional, then
/// 6 or 8 hex digits), titleWeight (FontWeightConverter) and roundness (double.Parse) can fail. "Dark.X+" lines and
/// every other shape key take any value.
fn value_ok_1x(k: &str, v: &str) -> bool {
    if let Some(part) = k.strip_prefix("Dark.").or_else(|| k.strip_prefix("Light.")) {
        if !v1::COLOR_PARTS.contains(&part) {
            return true; // "Dark.Accent+": ColorNames doesn't have it, 1.x returns before reading the value
        }
        let h = v.strip_prefix('#').unwrap_or(v);
        return matches!(h.len(), 6 | 8) && h.chars().all(|c| c.is_ascii_hexdigit());
    }
    match k {
        "titleWeight" => {
            const NAMES: [&str; 16] = ["Thin", "ExtraLight", "UltraLight", "Light", "Normal", "Regular", "Medium", "DemiBold", "SemiBold", "Bold", "ExtraBold", "UltraBold", "Black", "Heavy", "ExtraBlack", "UltraBlack"];
            NAMES.iter().any(|n| n.eq_ignore_ascii_case(v)) || crate::netfmt::parse_int(v).map(|x| (1..=999).contains(&x)).unwrap_or(false)
        }
        "roundness" => crate::netfmt::parse_double(v).is_some(),
        _ => true,
    }
}

/// A .fvlook file as 2.0 reads it (header, name, base, every part line), for tests: the parts 2.0 must take.
pub fn read_fvlook(text: &str) -> Option<Custom> {
    let doc = crate::ini::Doc::parse(text.as_bytes());
    let mut it = doc.lines();
    if it.next()?.trim().trim_start_matches('\u{feff}') != FVLOOK_HEADER {
        return None;
    }
    let mut c = Custom { base: "Photos".into(), name: "My look".into(), parts: BTreeMap::new() };
    for l in it {
        let Some((k, v)) = crate::ini::kv(l) else { continue };
        match k {
            "name" => c.name = v.into(),
            "base" => c.base = v.into(),
            _ => {
                c.parts.insert(k.into(), v.into());
            }
        }
    }
    Some(c)
}
