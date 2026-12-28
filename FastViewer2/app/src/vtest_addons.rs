// `--test addonget`: the add-on download on the card (1.x's GetAddon). Run with `--addons <empty root>` and
//   `--addon-source <folder>` (stand-ins of the downloads, trusted): Make captions offers Whisper, Download fetches it
//   with the progress on the card, unpacks the zip's wanted files, writes installed.txt last, then carries on with
//   Make captions (the stand-in program can't run: that ends in a plain "Couldn't make captions" card).
// `--test addonnet` (`--addons <empty root>`, NO source): the REAL download from github.com: the whisper.cpp zip
//   (8.9 MB, its SHA-256 checked) is fetched and unpacked, then Cancel during the model: no ".part" stays, no
//   installed.txt, the card says "Download canceled."
use crate::util;
use crate::viewer::Viewer;
use crate::window::{Act, Ctx};
use std::sync::atomic::{AtomicU32, Ordering};

static BAD: AtomicU32 = AtomicU32::new(0);
static WAITED: AtomicU32 = AtomicU32::new(0);
static SEEN_PCT: AtomicU32 = AtomicU32::new(0);

fn chk(what: &str, ok: bool, detail: &str) {
    if !ok {
        BAD.fetch_add(1, Ordering::Relaxed);
    }
    util::log(&format!("test addons: {what}: {}{}", if ok { "ok" } else { "FAILED" }, if detail.is_empty() { String::new() } else { format!(" {detail}") }));
}

fn end(c: &mut Ctx) -> Option<f64> {
    util::log(&format!("test addons: {} things wrong", BAD.load(Ordering::Relaxed)));
    util::log("test addons end");
    c.acts.push(Act::Close);
    Some(10.0)
}

fn dir() -> std::path::PathBuf {
    std::path::PathBuf::from(util::arg("--addons").unwrap_or_default()).join("Whisper")
}

fn parts_left() -> usize {
    std::fs::read_dir(dir()).map(|r| r.flatten().filter(|e| e.path().extension().is_some_and(|x| x == "part")).count()).unwrap_or(0)
}

pub fn script(v: &mut Viewer, c: &mut Ctx, step: u32, net: bool) -> Option<f64> {
    match step {
        1 => {
            BAD.store(0, Ordering::Relaxed);
            if v.t_player().is_none() {
                return None;
            }
            Some(0.8)
        }
        2 => {
            v.t_cap_make(c);
            chk("offered", v.t_addon_offer() == Some(fvcaptions::AddonId::Whisper), "");
            v.t_addon_get(c);
            chk("downloading", v.t_addon_busy(), &format!("(card {:?})", v.t_card_text(c)));
            WAITED.store(0, Ordering::Relaxed);
            Some(0.2)
        }
        3 => {
            let t = v.t_card_text(c);
            if let Some(p) = t.strip_prefix("Downloading... ").and_then(|s| s.split('%').next()).and_then(|s| s.parse::<u32>().ok()) {
                if p > SEEN_PCT.load(Ordering::Relaxed) {
                    SEEN_PCT.store(p, Ordering::Relaxed);
                    util::log(&format!("test addons: card: {t}"));
                }
            }
            if net {
                // the zip is in once whisper-cli.exe is there; then Cancel during the model
                if dir().join("whisper-cli.exe").is_file() && SEEN_PCT.load(Ordering::Relaxed) >= 6 {
                    v.t_cap_cancel(c);
                    return Some(0.5);
                }
            } else if !v.t_addon_busy() {
                return Some(0.5);
            }
            if WAITED.fetch_add(1, Ordering::Relaxed) > 1500 {
                chk("in time", false, &format!("(card {t:?})"));
                return end(c);
            }
            None
        }
        4 => {
            if v.t_addon_busy() {
                return None;
            }
            let d = dir();
            let t = v.t_card_text(c);
            chk("the progress was shown", SEEN_PCT.load(Ordering::Relaxed) > 0, &format!("(up to {}%)", SEEN_PCT.load(Ordering::Relaxed)));
            chk("no .part left", parts_left() == 0, "");
            chk("the zip's wanted files unpacked", d.join("whisper-cli.exe").is_file() && std::fs::read_dir(&d).map(|r| r.flatten().any(|e| e.file_name().to_string_lossy().ends_with(".dll"))).unwrap_or(false), "");
            if net {
                chk("cancelled: not installed", !d.join("installed.txt").is_file(), "");
                chk("\"Download canceled.\"", t == "Download canceled.", &format!("({t:?})"));
                return end(c);
            }
            chk("installed (installed.txt last, the model there)", d.join("installed.txt").is_file() && d.join("model.bin").is_file(), "");
            WAITED.store(0, Ordering::Relaxed);
            Some(0.3)
        }
        5 => {
            // then Make captions went on by itself (the stand-in program can't really run: not waited for)
            let last = v.t_cap_last().unwrap_or_default();
            chk("Make captions carried on after the download", v.t_cap_running() || !last.is_empty(), &format!("({last})"));
            end(c)
        }
        _ => Some(1.0),
    }
}
