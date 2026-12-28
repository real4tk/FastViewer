// What Whisper / Parakeet write, made fit to show: 1.x's filters (Captions.cs: Noise, Made, four repeats) and its
// Tidy (1.27.0: repeated blocks, sound labels, reading time), ported line for line so the same raw lines give the
// same captions. Measured in 1.x on a full film (FEATURES.md 1.27.0).
use crate::subs::{Cue, reading_time};
use regex::Regex;
use std::sync::LazyLock;

/// The longest a line may stay (seconds).
pub const MAX_SHOWN: f64 = 7.0;

// [Music], (applause), *sighs*, a lone note
static NOISE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[\[\(\*].*[\]\)\*]$|^[\s♪♫\-\.]*$").unwrap());

// With nothing it can make out, Whisper answers with what such sound had under it in the videos it learned from: the
// credits of whoever made the subtitles, or a description of the music. Never said in the video. (1.x's Made.)
static MADE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?i)DimaTorzok|^\W*Субтитры\b|Субтитры\s+(с?делал|создавал|подогнал)|Редактор субтитров|Корректор\s+\p{Lu}\.|Продолжение следует|Amara\.org|",
        r"subtitles\s+(made\s+)?by\b|(thanks|thank you) for watching|Untertitel\s+(der|von|im Auftrag)|Sous-titres\s+(réalisés|par)\b|",
        r"Ondertitel\w*\s+(door|gemaakt)|Subtítulos\s+(por|realizados)|Napisy stworzone|Titulky vytvořil|字幕\s*(由|by|志愿者|制作)|",
        r"^\W*((спокойная|весёлая|веселая|грустная|динамичная|торжественная|тревожная|лирическая|звучит)\s+)?музыка\W*$|^\W*(music|muziek|musik|musique|música|hudba)\W*$"
    ))
    .unwrap()
});

// ТЕЛЕФОННЫЙ ЗВОНОК, PHONE RINGS (no lower-case letter, at least three capitals)
static LABEL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[^\p{Ll}]*\p{Lu}[^\p{Ll}]*\p{Lu}[^\p{Ll}]*\p{Lu}[^\p{Ll}]*$").unwrap());

/// A line that is no speech: a sound label in brackets, a lone note, or words the model makes up for silence.
pub fn is_noise(text: &str) -> bool {
    NOISE.is_match(text) || MADE.is_match(text)
}

/// Lower case letters and digits only (how 1.x compares lines).
pub fn plain(text: &str) -> String {
    text.chars().filter(|c| c.is_alphanumeric()).flat_map(|c| c.to_lowercase()).collect()
}

/// The filter applied to each raw line as it is written (1.x Transcribe): Some(cue) to keep.
/// `kept` = the lines kept so far. A line repeated four times in a row is kept, a fifth is not (a chorus repeats;
/// the same words over and over without end is what the model does with silence or music).
pub fn accept(kept: &[Cue], c: &Cue) -> bool {
    if !(c.to > c.from) || is_noise(&c.text) {
        return false;
    }
    if kept.len() >= 4 && kept[kept.len() - 4..].iter().all(|x| x.text == c.text) {
        return false;
    }
    true
}

/// How a line is shown while the rest is still being written (1.x: no longer than its reading time).
pub fn live(c: &Cue) -> Cue {
    Cue { from: c.from.max(c.to - reading_time(&c.text)), ..c.clone() }
}

/// 1.x's Whisper.Tidy, on the finished list and on captions made before when they are loaded.
/// 1. a block of 2-10 lines written twice in a row keeps only the second copy (re-timed by reading time when its own
///    times are made-up whole-second steps); 2. the same sound label again within 5 s becomes one line; 3. a line
///    longer than its reading time keeps its END and starts later; every line ends when the next begins; one under
///    1.2 s gets up to 1.2 s when there's room.
pub fn tidy(raw: &[Cue], notes: Option<&mut Vec<String>>) -> Vec<Cue> {
    let mut notes = notes;
    let mut c: Vec<Cue> = raw.iter().filter(|x| x.to > x.from && !x.text.trim().is_empty()).cloned().collect();
    c.sort_by(|a, b| a.from.partial_cmp(&b.from).unwrap_or(std::cmp::Ordering::Equal));
    for x in c.iter_mut() {
        x.text = x.text.trim().to_string();
    }
    // 1. repeated blocks
    let mut i: isize = 0;
    while (i as usize) < c.len() {
        let iu = i as usize;
        let mut k = 10.min((c.len() - iu) / 2);
        while k >= 2 {
            let mut same = true;
            for j in 0..k {
                let a = plain(&c[iu + j].text);
                same = a == plain(&c[iu + k + j].text) && !a.is_empty();
                if !same {
                    break;
                }
            }
            if !same || c[iu + k].from - c[iu + k - 1].to > 30.0 {
                k -= 1;
                continue;
            }
            let first = c[iu].from;
            let mut kept: Vec<Cue> = c[iu + k..iu + 2 * k].to_vec();
            if let Some(n) = notes.as_deref_mut() {
                n.push(format!("block of {k} at {first:.1} s written twice, kept the copy at {:.1} s", kept[0].from));
            }
            c.drain(iu..iu + k);
            if made_up_steps(&kept) {
                let from = kept[0].from;
                let to = if iu + k < c.len() { c[iu + k].from } else { kept[k - 1].to };
                let want: f64 = kept.iter().map(|x| reading_time(&x.text)).sum();
                let scale = if to > from && want > to - from { (to - from) / want } else { 1.0 };
                let mut at = from;
                for x in kept.iter_mut() {
                    x.from = at;
                    x.to = at + reading_time(&x.text) * scale;
                    at = x.to;
                }
                c.splice(iu..iu + k, kept);
            }
            i = (i - 2).max(-1); // look again from a little before (blocks can come three times)
            break;
        }
        i += 1;
    }
    // 2. the same sound label again and again
    let mut i = c.len();
    while i > 1 {
        i -= 1;
        if LABEL.is_match(&c[i].text) && plain(&c[i].text) == plain(&c[i - 1].text) && c[i].from - c[i - 1].to < 5.0 {
            c[i - 1].to = c[i - 1].to.max(c[i].to);
            c.remove(i);
        }
    }
    // 3. how long each line stays
    for i in 0..c.len() {
        let next = if i + 1 < c.len() { c[i + 1].from } else { f64::MAX };
        let read = reading_time(&c[i].text);
        if c[i].to - c[i].from > read {
            c[i].from = c[i].to - read;
        }
        let mut to = c[i].to;
        if to - c[i].from < 1.2 {
            to = to.max((c[i].from + 1.2f64.min(read)).min(next));
        }
        c[i].to = to.min(next.max(c[i].from + 0.3));
    }
    c
}

/// Times Whisper falls back to when it lost its place: lines back to back in whole seconds.
fn made_up_steps(lines: &[Cue]) -> bool {
    let even = lines.iter().filter(|x| ((x.to - x.from) - (x.to - x.from).round()).abs() < 0.005).count();
    let touching = lines.windows(2).all(|w| (w[1].from - w[0].to).abs() < 0.005);
    touching && even * 2 >= lines.len()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn cue(a: f64, b: f64, t: &str) -> Cue {
        Cue { from: a, to: b, text: t.into(), ..Default::default() }
    }

    #[test]
    fn filters() {
        assert!(is_noise("[Music]"));
        assert!(is_noise("♪♪"));
        assert!(is_noise("Субтитры сделал DimaTorzok"));
        assert!(is_noise("Thanks for watching!"));
        assert!(is_noise("Музыка"));
        assert!(!is_noise("I like music a lot"));
    }

    #[test]
    fn block_twice() {
        let raw = vec![cue(0.0, 1.0, "a b"), cue(1.0, 2.0, "c d"), cue(10.0, 11.0, "a b"), cue(11.0, 12.0, "c d"), cue(20.0, 22.0, "e")];
        let t = tidy(&raw, None);
        assert_eq!(t.len(), 3);
        assert!(t[0].from >= 10.0);
    }

    #[test]
    fn long_line_keeps_end() {
        let t = tidy(&[cue(0.0, 30.0, "short")], None);
        assert!((t[0].from - (30.0 - reading_time("short"))).abs() < 1e-9);
    }
}
