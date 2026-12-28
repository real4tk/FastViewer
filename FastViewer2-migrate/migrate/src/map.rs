// From a 2.0 value to what goes into 1.x's settings.ini.
use crate::netfmt::{fmt_double, parse_double};
use crate::v1::{self, norm};

#[derive(Clone, Debug, PartialEq)]
pub enum ToV1 {
    /// 1.x holds exactly this (the line gets this text, unless 1.x's line already means the same).
    Same(String),
    /// 1.x gets this nearest value; 2.0 keeps its own in its file.
    Nearest(String),
    /// 1.x's line stays as it is; 2.0 keeps its own in its file.
    Keep,
    /// 1.x's line goes (absent = 1.x's usual value: the menus).
    Remove,
    /// 1.x's line goes (its usual value is the nearest), 2.0 keeps its own in its file.
    RemoveNearest,
}

/// 2.0's f32 settings (hideDelay) come back as e.g. 1.7000000476837158: 7 significant digits are what 2.0 meant.
fn clean_f32(v: &str) -> String {
    match parse_double(v) {
        Some(x) if x.is_finite() => fmt_double(format!("{:.6e}", x).parse::<f64>().unwrap()),
        _ => v.to_string(),
    }
}

fn filter_list(v: &str, known: &[&str], strip_dash: bool) -> (String, bool) {
    let mut out = Vec::new();
    let mut dropped = false;
    for raw in v.split(',').filter(|x| !x.trim().is_empty()) {
        let t = raw.trim();
        let id = if strip_dash { t.trim_start_matches('-') } else { t };
        if known.contains(&id) {
            out.push(t.to_string());
        } else {
            dropped = true;
        }
    }
    (out.join(","), dropped)
}

/// A single (not Custom look) line 2.0 wants to hold `v2`.
pub fn to_v1(key: &str, v2: &str) -> ToV1 {
    match key {
        "look" => {
            if v1::LOOKS.contains(&v2) || v2 == "Custom" {
                ToV1::Same(v2.into())
            } else {
                ToV1::Keep
            }
        }
        "animations" => match v2 {
            "On" => ToV1::Nearest("Full".into()),
            _ if v1::ANIMATIONS.contains(&v2) => ToV1::Same(v2.into()),
            _ => ToV1::Keep,
        },
        "discordMb" => match v2 {
            "20" | "50" | "500" => ToV1::Same(v2.into()),
            _ if parse_double(v2).is_some() => ToV1::Nearest("20".into()),
            _ => ToV1::Keep,
        },
        "captionLang" => {
            if v1::LANGUAGES.contains(&v2) {
                ToV1::Same(v2.into())
            } else {
                ToV1::Keep
            }
        }
        "topMenu" | "videoMenu" => {
            let known: &[&str] = if key == "topMenu" { &v1::TOP_MENU } else { &v1::VIDEO_MENU };
            let (line, dropped) = filter_list(v2, known, true);
            let n = norm(key, &line).unwrap_or_default();
            match (n.is_empty(), dropped) {
                (true, false) => ToV1::Remove,
                (true, true) => ToV1::RemoveNearest,
                (false, false) => ToV1::Same(n),
                (false, true) => ToV1::Nearest(n),
            }
        }
        // 1.x keeps button ids it doesn't know in hide= (it only ignores them; checked with the real 1.x): 2.0's
        // own ids go into 1.x's line as they are
        "hide" => ToV1::Same(norm("hide", v2).unwrap_or_default()),
        _ if key.starts_with("mouse.") => {
            let bt = &key[6..];
            let ok = if bt == "click" { v2 == "play" || v2 == "none" } else { v1::MOUSE_CHOICES.contains(&v2) };
            if ok { ToV1::Same(v2.into()) } else { ToV1::Keep }
        }
        _ if key.starts_with("key.") => {
            // 1.x's own action: its keys must be names 1.x can read (else 1.x would keep a dead key)
            let keys: Vec<&str> = v2.split('|').filter(|x| !x.is_empty()).collect();
            if keys.len() <= 2 && keys.iter().all(|k| v1::key_code(k) != 0) {
                ToV1::Same(keys.join("|"))
            } else {
                ToV1::Keep
            }
        }
        "preload" => match crate::netfmt::parse_int(v2) {
            Some(x) if (1..=3).contains(&x) => ToV1::Same(x.to_string()),
            Some(_) => ToV1::Nearest(norm("preload", v2).unwrap_or("1".into())),
            None => ToV1::Keep,
        },
        _ => {
            let v = if key == "hideDelay" { clean_f32(v2) } else { v2.to_string() };
            match norm(key, &v) {
                None => ToV1::Keep, // 1.x would skip the line: leave 1.x's own
                Some(n) => {
                    if n == v || same_number(&n, &v) || (key == "bounds" && same_for_2("bounds", &n, &v)) {
                        ToV1::Same(n)
                    } else if is_bool_key(key) {
                        ToV1::Same(n) // 2.0 wrote its own spelling of on/off
                    } else {
                        ToV1::Nearest(n)
                    }
                }
            }
        }
    }
}

fn is_bool_key(k: &str) -> bool {
    v1::OPTIONS.iter().any(|(o, d)| *o == k && (*d == "0" || *d == "1") && !matches!(k, "show" | "order" | "centerPlay" | "soundChoice" | "captionEngine" | "gridSort" | "lastUpdateCheck" | "learnTo" | "learnEnTo" | "lineEngine"))
        || matches!(k, "muted" | "loop" | "maximized")
}

fn same_number(a: &str, b: &str) -> bool {
    match (parse_double(a), parse_double(b)) {
        (Some(x), Some(y)) => x == y || (x - y).abs() <= 1e-9 * x.abs().max(1.0) || (x.is_nan() && y.is_nan()),
        _ => false,
    }
}

/// Does a 2.0 value differ from another only in the way 2.0 formats it (so it isn't a change the user made)?
/// volume: 2.0 keeps two decimals; hideDelay: an f32; miniLong/Left/Top: rounded to whole DIPs.
pub fn same_for_2(key: &str, a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    let tol = match key {
        "volume" => 0.005 + 1e-9,
        "miniLong" | "miniLeft" | "miniTop" => 0.5 + 1e-9,
        "hideDelay" => 1e-5,
        _ => 1e-9,
    };
    if key == "bounds" {
        let p: Vec<Option<f64>> = a.split(',').map(parse_double).collect();
        let q: Vec<Option<f64>> = b.split(',').map(parse_double).collect();
        return p.len() == 4 && q.len() == 4 && p.iter().zip(&q).all(|(x, y)| matches!((x, y), (Some(x), Some(y)) if (x - y).abs() <= 1e-6));
    }
    if key == "soundVol" {
        let p: Vec<&str> = a.split(',').map(|x| x.trim()).filter(|x| !x.is_empty()).collect();
        let q: Vec<&str> = b.split(',').map(|x| x.trim()).filter(|x| !x.is_empty()).collect();
        return p == q;
    }
    match (parse_double(a), parse_double(b)) {
        (Some(x), Some(y)) => (x.is_nan() && y.is_nan()) || (x - y).abs() <= tol * if key == "hideDelay" { x.abs().max(1.0) } else { 1.0 },
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mappings() {
        assert_eq!(to_v1("look", "Halo"), ToV1::Keep);
        assert_eq!(to_v1("look", "Custom"), ToV1::Same("Custom".into()));
        assert_eq!(to_v1("discordMb", "10"), ToV1::Nearest("20".into()));
        assert_eq!(to_v1("animations", "On"), ToV1::Nearest("Full".into()));
        assert_eq!(to_v1("hideDelay", "1.7000000476837158"), ToV1::Same("1.7".into()));
        assert_eq!(to_v1("volume", "0.06"), ToV1::Same("0.06".into()));
        assert_eq!(to_v1("preload", "0"), ToV1::Nearest("1".into()));
        assert_eq!(to_v1("topMenu", "saveAs,copy,copyPath,showInFolder,delete,-convert,-rotate,rotateLeft,-saveRotation,crop,-mini,pin,-slideshow,shuffle,grid,info,wallpaper,newWindow"),
            ToV1::Nearest("saveAs,copy,copyPath,showInFolder,delete,-convert,-rotate,rotateLeft,-saveRotation,crop,-mini,pin,-slideshow,shuffle,grid,info".into()));
        assert_eq!(to_v1("topMenu", &v1::TOP_MENU.join(",")), ToV1::Remove);
        assert_eq!(to_v1("hide", "OpenBtn,Arrows"), ToV1::Same("OpenBtn,Arrows".into()));
        assert_eq!(to_v1("hide", "OpenBtn,HaloPill,OpenBtn"), ToV1::Same("OpenBtn,HaloPill".into()));
        assert_eq!(to_v1("mouse.double", "mini"), ToV1::Same("mini".into()));
        assert_eq!(to_v1("mouse.double", "wallpaper"), ToV1::Keep);
        assert_eq!(to_v1("key.saveFrame", "F2"), ToV1::Same("F2".into()));
        assert_eq!(to_v1("muted", "0"), ToV1::Same("0".into()));
        assert_eq!(to_v1("gridSort", "9"), ToV1::Nearest("7".into()));
        // a window place in fractions of a DIP (150% scaling) is one 1.x holds
        assert!(matches!(to_v1("bounds", "853.3333333333334,0,1200,800.5"), ToV1::Same(_)));
        assert!(same_for_2("volume", "0.753", "0.75"));
        assert!(!same_for_2("volume", "0.8", "0.06"));
        assert!(same_for_2("hideDelay", "1.7", "1.7000000476837158"));
        assert!(same_for_2("miniLeft", "NaN", "NaN"));
    }
}
