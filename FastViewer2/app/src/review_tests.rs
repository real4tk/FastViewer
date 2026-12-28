// Tests for ..\..\..\FastViewer2-review\REVIEW.md (code review of 2.0.0, 21 Dec 2026), brought over with its fixes. Each says what
// should happen and failed before its fix. Only generated files (tests\review\make_media.py) in a scratch folder.
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join("fv-review").join(format!("{name}-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}
fn media(n: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(r"..\tests\review\media").join(n)
}
fn copy(n: &str, d: &Path) -> PathBuf {
    let to = d.join(n);
    std::fs::copy(media(n), &to).unwrap();
    to
}
fn com() {
    unsafe { let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED); }
}
/// A file here by this PC's own network address (None: not reachable that way).
fn network(p: &Path) -> Option<PathBuf> {
    let s = p.to_string_lossy().to_string();
    let net = PathBuf::from(format!(r"\\localhost\{}${}", &s[..1], &s[2..]));
    if net.exists() { Some(net) } else { println!("no way to reach {net:?}: nothing tested"); None }
}
/// (pages, format of page 0)
fn pages(p: &Path) -> (u32, windows::core::GUID) {
    use windows::Win32::{Foundation::GENERIC_READ, Graphics::Imaging::*, System::Com::*};
    unsafe {
        let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).unwrap();
        let d = wic.CreateDecoderFromFilename(&windows::core::HSTRING::from(p.as_os_str()), None, GENERIC_READ, WICDecodeMetadataCacheOnLoad).unwrap();
        (d.GetFrameCount().unwrap(), d.GetFrame(0).unwrap().GetPixelFormat().unwrap())
    }
}
/// Runs `f` on a thread; None = not back within `secs`.
fn within<T: Send + 'static>(secs: u64, f: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || { let _ = tx.send(f()); });
    rx.recv_timeout(Duration::from_secs(secs)).ok()
}

#[test]
fn review_turn_keeps_all_tiff_pages() {
    com();
    let p = copy("three-pages.tif", &dir("tiff"));
    assert_eq!(pages(&p).0, 3, "the test file");
    let r = crate::rotations::resave_turned(&p, 90);
    println!("{r:?}");
    assert_eq!(pages(&p).0, 3, "pages after saving a turn into the file");
}
#[test]
fn review_turn_keeps_png_animation() {
    com();
    let p = copy("animated.png", &dir("apng"));
    let has = |p: &Path| std::fs::read(p).unwrap().windows(4).any(|w| w == b"acTL");
    assert!(has(&p), "the test file");
    let r = crate::rotations::resave_turned(&p, 90);
    assert!(r.is_err() || has(&p), "the animation is gone after saving a turn");
}
#[test]
fn review_turn_keeps_16_bit() {
    com();
    // (through this PC's own network address: no Recycle Bin there, so the user's stays as it is)
    let Some(p) = network(&copy("deep16.png", &dir("deep"))) else { return };
    let a = pages(&p).1;
    crate::rotations::resave_turned(&p, 90).unwrap();
    assert_eq!(pages(&p).1, a, "pixel format after saving a turn");
}

fn wrap_box_file(d: &Path) -> PathBuf {
    // ftyp (16 bytes), then a box with a 64-bit size so big that place + size wraps round to 16 - 16 = 0
    let p = d.join("damaged.mp4");
    let mut b = Vec::new();
    b.extend_from_slice(&16u32.to_be_bytes());
    b.extend_from_slice(b"ftypisom\0\0\0\0");
    b.extend_from_slice(&1u32.to_be_bytes());
    b.extend_from_slice(b"free");
    b.extend_from_slice(&(u64::MAX - 15).to_be_bytes()); // 16 + size = 0 after the wrap
    b.extend_from_slice(&[0u8; 64]);
    std::fs::write(&p, &b).unwrap();
    p
}
#[test]
fn review_damaged_mp4_replace_times() {
    let p = wrap_box_file(&dir("wrap1"));
    assert!(within(5, move || crate::replace::movie_times(&p)).is_some(), "movie_times never came back");
}
#[test]
fn review_damaged_mp4_engine_open() {
    let p = wrap_box_file(&dir("wrap2"));
    assert!(within(5, move || fvengine::mp4::open(&p).is_ok()).is_some(), "engine mp4::open never came back");
}
#[test]
fn review_damaged_mp4_captions_open() {
    let p = wrap_box_file(&dir("wrap4"));
    assert!(within(5, move || fvcaptions::mp4::open(&p).is_ok()).is_some(), "captions mp4::open never came back");
}
#[test]
fn review_damaged_mp4_read_turn() {
    let p = wrap_box_file(&dir("wrap3"));
    assert!(within(5, move || fvengine::turn::read_turn(&p)).is_some(), "read_turn never came back");
}
#[test]
fn review_damaged_moov_child() {
    // a child box in memory whose 64-bit size wraps
    let mut b = vec![0u8; 8];
    b[3] = 8;
    b[4..8].copy_from_slice(b"free");
    b.extend_from_slice(&1u32.to_be_bytes());
    b.extend_from_slice(b"mvhd");
    b.extend_from_slice(&(u64::MAX - 3).to_be_bytes());
    b.extend_from_slice(&[0u8; 32]);
    let r = within(5, move || std::panic::catch_unwind(|| fvengine::mp4::boxes(&b).len()).is_ok());
    assert_eq!(r, Some(true), "boxes(): None = never came back, Some(false) = panic (closes FastViewer)");
}

#[test]
fn review_name_order_is_total() {
    // Windows' "natural" compare over awkward names: Rust's sort may panic when the order contradicts itself
    let parts = ["", "0", "00", "01", "1", "10", "2", "-", "_", " ", ".", "a", "A", "\u{e4}", "\u{df}", "ss", "'", "(", "\u{301}", "\u{430}", "\u{200b}", "\u{ff11}", "\u{661}", "\u{b2}", "e\u{301}", "\u{e9}", "\u{ad}", "\u{4e00}", "x"];
    let mut names = Vec::new();
    for a in parts { for b in parts { for c in ["", "1", "-", "b"] { names.push(format!("{a}{b}{c}.jpg")); } } }
    names.sort(); names.dedup();
    let c = |a: &str, b: &str| crate::files::natural(a, b);
    use std::cmp::Ordering::*;
    let mut seed = 12345u64;
    let mut rnd = |n: usize| { seed ^= seed << 13; seed ^= seed >> 7; seed ^= seed << 17; (seed % n as u64) as usize };
    let mut bad = Vec::new();
    for _ in 0..6_000_000 {
        let (a, b, d) = (&names[rnd(names.len())], &names[rnd(names.len())], &names[rnd(names.len())]);
        let (ab, bd, ad) = (c(a, b), c(b, d), c(a, d));
        if (ab == Less && bd == Less && ad != Less) || (ab == Equal && bd == Equal && ad != Equal) || c(b, a) != ab.reverse() {
            bad.push(format!("{a:?} {b:?} {d:?}: {ab:?} {bd:?} {ad:?}"));
            if bad.len() > 5 { break; }
        }
    }
    println!("{} names; contradictions: {bad:#?}", names.len());
    let mut panics = 0;
    std::panic::set_hook(Box::new(|_| {}));
    for _ in 0..3000 {
        let mut v: Vec<&String> = (0..60 + rnd(400)).map(|_| &names[rnd(names.len())]).collect();
        if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| v.sort_by(|a, b| c(a, b)))).is_err() { panics += 1; }
    }
    let _ = std::panic::take_hook();
    println!("sorts that panicked: {panics} of 3000");
    assert!(panics == 0, "sort panicked {panics} times");
}

#[test]
fn review_watch_drop_is_quick() {
    let w = crate::files::watch(Path::new(r"\\198.51.100.7\share\x"), false, || {});
    std::thread::sleep(Duration::from_millis(100));
    let t = Instant::now();
    drop(w);
    let ms = t.elapsed().as_millis();
    println!("dropping a watch on a dead share: {ms} ms");
    assert!(ms < 1000, "leaving a folder on a dead share held the window {ms} ms");
}
#[test]
fn review_exists_on_dead_share() {
    let p = Path::new(r"\\192.0.2.1\share\x.jpg");
    let t = Instant::now();
    assert!(crate::files::there(p, 0), "counts as there until it is known");
    assert!(!crate::files::there_within(p, 300), "no answer in time: gone");
    let ms = t.elapsed().as_millis();
    println!("asking for a file on a dead share: {ms} ms");
    assert!(ms < 1000, "{ms} ms");
    while crate::files::there(p, 0) && t.elapsed().as_secs() < 60 {
        std::thread::sleep(Duration::from_millis(200));
    }
    println!("known to be gone after {:.1} s", t.elapsed().as_secs_f64());
    assert!(!crate::files::there(p, 0));
}

/// Which everyday kinds of names contradict each other (the sort of a folder with them can panic).
#[test]
fn review_name_order_everyday() {
    use std::cmp::Ordering::*;
    let c = |a: &str, b: &str| crate::files::natural(a, b);
    let sets: [(&str, &[&str]); 7] = [
        ("digits, letters, space, dash, underscore, dot, brackets", &["", "0", "01", "1", "10", "2", "-", "_", " ", ".", "a", "A", "b", "(", ")", "IMG"]),
        ("with apostrophe", &["", "0", "1", "10", "2", "-", "'", " ", "a", "A", "b", "s"]),
        ("with accents and sharp s", &["", "1", "10", "2", "-", "e", "\u{e9}", "\u{e4}", "\u{df}", "ss", "a", "o"]),
        ("Russian with digits", &["", "1", "10", "2", "-", "\u{430}", "\u{451}", "\u{439}", "a", " ", "_"]),
        ("with superscript 2", &["", "1", "10", "2", "3", "m", "\u{b2}", "m\u{b2}", " ", "a"]),
        ("with one half and circled digits", &["", "1", "10", "2", "\u{bd}", "\u{2460}", "\u{2461}", " ", "a"]),
        ("full-width digits (Japanese)", &["", "1", "10", "2", "\u{ff11}", "\u{ff12}", "\u{30a2}", "a"]),
    ];
    let mut total = 0;
    for (what, parts) in sets {
        let mut names = Vec::new();
        for a in parts { for b in parts { for d in parts { names.push(format!("{a}{b}{d}.jpg")); } } }
        names.sort(); names.dedup();
        let mut seed = 99u64;
        let mut rnd = |n: usize| { seed ^= seed << 13; seed ^= seed >> 7; seed ^= seed << 17; (seed % n as u64) as usize };
        let mut bad = Vec::new();
        for _ in 0..700_000 {
            let (a, b, d) = (&names[rnd(names.len())], &names[rnd(names.len())], &names[rnd(names.len())]);
            if c(a, b) == Less && c(b, d) == Less && c(a, d) != Less { bad.push(format!("{a:?} < {b:?} < {d:?} but not {a:?} < {d:?}")); }
        }
        std::panic::set_hook(Box::new(|_| {}));
        let mut panics = 0;
        for _ in 0..500 {
            let mut v: Vec<&String> = (0..200).map(|_| &names[rnd(names.len())]).collect();
            if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| v.sort_by(|a, b| c(a, b)))).is_err() { panics += 1; }
        }
        let _ = std::panic::take_hook();
        println!("{what}: {} contradictions, {panics} of 500 sorts of 200 files panicked; {:?}", bad.len(), bad.iter().take(2).collect::<Vec<_>>());
        total += bad.len();
    }
    assert!(total == 0);
}

fn hold(p: &Path, ms: u64) -> std::thread::JoinHandle<()> {
    // another program (a virus scanner, a backup) has the file open for itself for a moment
    use std::os::windows::fs::OpenOptionsExt;
    let f = std::fs::OpenOptions::new().read(true).share_mode(0).open(p).unwrap();
    std::thread::spawn(move || { std::thread::sleep(Duration::from_millis(ms)); drop(f); })
}
#[test]
fn review_lists_survive_a_short_lock() {
    let d = dir("lists");
    let (a, b, r) = (d.join("positions.txt"), d.join("rotations.txt"), d.join("recent.txt"));
    use fvmigrate::lists::*;
    for i in 0..200 {
        positions::set(&a, &format!(r"C:\v\{i}.mp4"), Some(100.0 + i as f64)).unwrap();
        rotations::set_sized(&b, &format!(r"C:\p\{i}.jpg"), Some(90), 1000).unwrap();
    }
    for i in 0..20 { recent::remember(&r, &format!(r"C:\p\{i}.jpg")).unwrap(); }
    let n = || (positions::read(&a).len(), rotations::read(&b).len(), recent::read(&r).len());
    let before = n();
    let h = hold(&a, 150); let x = positions::set(&a, r"C:\v\new.mp4", Some(500.0)); h.join().unwrap();
    let h = hold(&b, 150); let y = rotations::set_sized(&b, r"C:\p\new.jpg", Some(90), 1000); h.join().unwrap();
    let h = hold(&r, 150); let z = recent::remember(&r, r"C:\p\new.jpg"); h.join().unwrap();
    let after = n();
    println!("resume places, turns, recent files: before {before:?}, after a 150 ms lock {after:?} ({x:?} {y:?} {z:?})");
    assert!(after.0 >= before.0 && after.1 >= before.1 && after.2 >= 20, "{before:?} -> {after:?}");
}

#[test]
fn review_subtitle_text_with_angle_brackets() {
    for t in ["I <3 you", "a < b > c", "press <Enter> now", "Tom &lt;b&gt; Jerry"] {
        let c = fvcaptions::subs::parse("1\r\n00:00:01,000 --> 00:00:02,000\r\nx\r\n");
        let mut c = c[0].clone();
        c.text = t.to_string();
        let back = fvcaptions::subs::parse(&fvcaptions::subs::to_srt(&[c.clone()]));
        println!("typed {t:?}, after Save and opening again {:?}", back.first().map(|c| c.text.clone()));
    }
    let mut c = fvcaptions::subs::parse("1\r\n00:00:01,000 --> 00:00:02,000\r\nx\r\n")[0].clone();
    c.text = "press <Enter> now".into();
    let back = fvcaptions::subs::parse(&fvcaptions::subs::to_srt(&[c.clone()]));
    assert_eq!(back[0].text, c.text);
}

#[test]
fn review_cancelled_photo_job_leaves_existing_file() {
    // what the engine does when Cancel comes while a photo is being saved over an existing file
    let d = dir("cancel");
    let src = copy("deep16.png", &d);
    let dst = d.join("old photo.png");
    std::fs::write(&dst, b"MY OLD PHOTO").unwrap();
    let h = fvengine::start(fvengine::Job::Photo(fvengine::photo::PhotoJob { src, dst: dst.clone(), crop: None, turn: 0, on_white: false }), |_| {});
    h.cancel();
    let r = h.wait();
    println!("result {:?}; the old file is still there: {}", r.as_ref().map(|_| "made"), std::fs::read(&dst).unwrap() == b"MY OLD PHOTO");
    assert_eq!(std::fs::read(&dst).unwrap(), b"MY OLD PHOTO");
}

#[test]
fn review_sound_kept_in_saves() {
    com();
    let d = dir("sound");
    let mut lost = Vec::new();
    for n in ["snd-aac.mp4", "snd-mp3.mp4", "snd-ac3.mp4", "snd-eac3.mp4", "snd-opus.mp4", "snd-flac.mp4", "snd-alac.mp4", "snd-vorbis.mp4", "snd-dts.mp4", "snd-pcm16.mov", "snd-pcm24.mov", "snd-pcmf32.mov", "snd-ulaw.mov", "snd-adpcm.mov", "snd-opus.mkv", "snd-flac.mkv", "snd-vorbis.mkv", "snd-dts.mkv"] {
        for (goal, name) in [(fvengine::Goal::KeepQuality, "Save clip"), (fvengine::Goal::Compatible, "Works everywhere")] {
            let dst = d.join(format!("{n}-{name}.{}", if n.ends_with("mov") { "mov" } else { "mp4" }));
            let mut j = fvengine::VideoJob::new(media(n), &dst, goal);
            j.from = Some(1.0);
            j.to = Some(4.0);
            let r = fvengine::run_video(&j, &std::sync::atomic::AtomicBool::new(false), &mut |_| {});
            let (made, note) = match &r { Ok(o) => (Some(o.path.clone()), format!("{o:?}")), Err(e) => (None, format!("refused: {e:?}")) };
            let sounds = made.as_ref().and_then(|p| fvengine::mp4::open(p).ok()).map(|m| m.sounds().len());
            println!("{n} | {name} | sound tracks in the result: {sounds:?} | {}", note.chars().take(260).collect::<String>());
            if sounds == Some(0) { lost.push(format!("{n} ({name})")); }
        }
    }
    assert!(lost.is_empty(), "saved without its sound: {lost:?}");
}

/// A video whose picture size changes half-way: the player makes its pictures (the pool) once, at the first size.
#[test]
fn review_size_change_mid_video() {
    com();
    let d = crate::mf::dev().expect("video device");
    for n in ["size-up.webm", "size-down.webm", "size-up-h264.ts", "size-down-h264.ts", "size-up-v8.webm", "size-down-v8.webm", "size-up-m4.avi", "size-down-m4.avi"] {
        unsafe {
            let mut r = match crate::mf::VideoReader::open(&media(n), d) { Ok(r) => r, Err(e) => { println!("{n}: can't be opened ({e:?})"); continue; } };
            let first = (r.fmt.tex_w, r.fmt.tex_h);
            let mut last = (0, 0, 0, 0, 0);
            let mut i = 0;
            while let Ok(Some((t, s))) = r.read() {
                let b = s.GetBufferByIndex(0).unwrap();
                use windows::core::Interface;
                let gpu = b.cast::<windows::Win32::Media::MediaFoundation::IMFDXGIBuffer>().is_ok();
                let len = b.GetCurrentLength().unwrap();
                let now = (r.fmt.tex_w, r.fmt.tex_h, r.fmt.crop.right, len, gpu as u32);
                if now != last {
                    let need = if gpu { 0 } else { first.0 * first.1 * 3 / 2 };
                    println!("{n}: picture {i} at {t:.2} s: reader says {}x{}, bytes {len}, on the graphics card {gpu}; the player's pictures are {}x{}{}", now.0, now.1, first.0, first.1, if !gpu && len < need { format!(" -> reads {} bytes past the end", need - len) } else { String::new() });
                    last = now;
                }
                i += 1;
            }
            println!("{n}: {i} pictures");
        }
    }
}

/// The same, seen: the picture the player would show after the change next to the right one (mean difference 0..255).
#[test]
fn review_size_change_shows_the_whole_picture() {
    com();
    let d = crate::mf::dev().expect("video device");
    use windows::Win32::{Foundation::RECT, Graphics::Direct3D11::*, Graphics::Dxgi::Common::*};
    let mut bad = Vec::new();
    for n in ["size-up.webm", "size-down.webm", "size-up-h264.ts", "size-down-h264.ts", "size-up-v8.webm", "size-down-v8.webm"] {
        unsafe {
            let mut r = crate::mf::VideoReader::open(&media(n), d).unwrap();
            let f0 = r.fmt.clone();
            let mut pool = std::sync::Arc::new(vec![(crate::mf::make_pool_texture(d, &f0).unwrap(), std::sync::Arc::new(f0.clone()))]);
            let look = |f: &crate::mf::Format, pool: &ID3D11Texture2D| -> Vec<u8> {
                let desc = D3D11_TEXTURE2D_DESC { Width: 160, Height: 90, MipLevels: 1, ArraySize: 1, Format: DXGI_FORMAT_B8G8R8A8_UNORM, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, Usage: D3D11_USAGE_DEFAULT, BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32, ..Default::default() };
                let mut t = None;
                d.d3d.CreateTexture2D(&desc, None, Some(&mut t)).unwrap();
                let t = t.unwrap();
                let mut vp = crate::mf::Processor::new(d, f, 160, 90).unwrap();
                vp.blt(d, pool, f.crop, &t, 160, 90, RECT { left: 0, top: 0, right: 160, bottom: 90 }, 0).unwrap();
                let b = crate::mf::read_back(d, &t, 160, 90).unwrap();
                let mut px = vec![0u8; 160 * 90 * 4];
                b.CopyPixels(std::ptr::null(), 640, &mut px).unwrap();
                px
            };
            let mut i = 0;
            while let Ok(Some((_, s))) = r.read() {
                crate::player::put_picture(d, &s, &mut pool, 0, &r.fmt).unwrap(); // as the player's decode thread does
                if i == 60 || i == 120 {
                    let right = crate::mf::make_pool_texture(d, &r.fmt).unwrap();
                    crate::mf::copy_sample(d, &s, &right, &r.fmt).unwrap();
                    let (a, b) = (look(&pool[0].1, &pool[0].0), look(&r.fmt, &right));
                    let diff = a.iter().zip(&b).map(|(x, y)| x.abs_diff(*y) as f64).sum::<f64>() / a.len() as f64;
                    println!("{n}: picture {i}: difference {diff:.1}");
                    if diff > 5.0 { bad.push(format!("{n} picture {i}: {diff:.0}")); }
                }
                i += 1;
            }
        }
    }
    assert!(bad.is_empty(), "wrong picture: {bad:?}");
}

/// How often an everyday folder with "m²" in some names closes FastViewer (the sort panics); writes one such folder's
/// names to proof\names.txt for run-app.ps1 -Only names2.
#[test]
fn review_names_everyday_m2() {
    let mut seed = 4242u64;
    let mut rnd = |n: usize| { seed ^= seed << 13; seed ^= seed >> 7; seed ^= seed << 17; (seed % n as u64) as usize };
    let rooms = ["kitchen", "hall", "bath", "floor plan", "garden", "plot"];
    std::panic::set_hook(Box::new(|_| {}));
    let mut table = Vec::new();
    let mut best: Option<Vec<String>> = None;
    for (style, n) in [(0, 60), (0, 300), (1, 60), (1, 300), (2, 60), (2, 300)] {
        let mut bad = 0;
        for _ in 0..400 {
            let mut v: Vec<String> = (0..n).map(|_| {
                let a = 1 + rnd(120);
                match style {
                    0 => match rnd(3) { 0 => format!("{a} m\u{b2}.jpg"), 1 => format!("{a}.jpg"), _ => format!("{} {a} m\u{b2}.jpg", rooms[rnd(6)]) },
                    1 => match rnd(3) { 0 => format!("x\u{b2}.jpg"), 1 => format!("x{a}.jpg"), _ => format!("x\u{b2} + {a}.jpg") },
                    _ => match rnd(4) { 0 => format!("{a}\u{b2}.jpg"), 1 => format!("{a}.jpg"), 2 => format!("{}\u{bd}.jpg", 1 + rnd(20)), _ => format!("{} {a}.jpg", 1 + rnd(20)) },
                }
            }).collect();
            v.sort_by_key(|s| s.to_uppercase()); // the order Windows lists a folder in
            v.dedup();
            let mut w = v.clone();
            if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| w.sort_by(|a, b| crate::files::natural(a, b)))).is_err() {
                bad += 1;
                if best.as_ref().is_none_or(|b| v.len() < b.len()) { best = Some(v); }
            }
        }
        table.push(format!("{} ({n} files): {bad} of 400 folders", ["\"12 m2\" names", "\"x2\" (squared) names", "\"5 squared\", \"3 1/2\" names"][style]));
    }
    let _ = std::panic::take_hook();
    println!("{table:#?}");
    if let Some(b) = &best {
        println!("smallest: {} files", b.len());
        std::fs::write(Path::new(env!("CARGO_MANIFEST_DIR")).join(r"..\tests\review\names-new.txt"), b.join("\r\n")).unwrap();
    }
    assert!(best.is_none());
}

/// Deleting where Windows has no Recycle Bin (a network folder; USB sticks are the same): recycle() must not say Ok
/// after the file was destroyed. Uses a file made here, reached through this PC's own network address, so the real
/// Recycle Bin is never touched.
#[test]
fn review_delete_without_a_recycle_bin() {
    unsafe { let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED); }
    let local = std::env::temp_dir().join("fv-review").join("nobin.txt");
    std::fs::create_dir_all(local.parent().unwrap()).unwrap();
    std::fs::write(&local, "made by the review").unwrap();
    let s = local.to_string_lossy().to_string();
    let net = PathBuf::from(format!(r"\\localhost\{}${}", &s[..1], &s[2..]));
    if !net.exists() { println!("no way to reach {net:?}: nothing tested"); return; }
    let r = crate::shell::recycle(&net, windows::Win32::Foundation::HWND::default());
    println!("recycle said {r:?}; file still there: {}", local.exists());
    assert!(r.is_err() || local.exists(), "deleted for good, and told as \"in the Recycle Bin\"");
}

/// Save as over an existing file when the copy breaks off half-way (disk full, network gone; here: a part of the
/// original that another program has locked). shell::save_as copies straight onto the chosen file.
#[test]
fn review_save_as_failing_half_way_keeps_the_old_file() {
    use std::os::windows::io::AsRawHandle;
    let d = std::env::temp_dir().join("fv-review").join("saveas");
    std::fs::create_dir_all(&d).unwrap();
    let (from, to) = (d.join("new.mp4"), d.join("my old clip.mp4"));
    std::fs::write(&from, vec![7u8; 40 << 20]).unwrap();
    std::fs::write(&to, "MY OLD CLIP").unwrap();
    let f = std::fs::File::open(&from).unwrap();
    unsafe { windows::Win32::Storage::FileSystem::LockFile(windows::Win32::Foundation::HANDLE(f.as_raw_handle()), 30 << 20, 0, 1 << 20, 0).unwrap(); }
    let r = crate::shell::copy_beside(&from, &to, &Default::default(), &Default::default());
    println!("copy said {r:?}; the old file now: {:?}", std::fs::metadata(&to).map(|m| m.len()));
    assert_eq!(std::fs::read(&to).unwrap_or_default(), b"MY OLD CLIP");
}

/// H.264 4:2:2 / 4:4:4 in any kind of file is refused at once (Windows' decoder never answers), and so is its picture
/// for All files.
#[test]
fn review_h264_kinds_windows_cant_decode() {
    for n in ["h264-yuv422p.mkv", "h264-yuv422p.ts", "h264-yuv422p.avi", "h264-yuv444p.mkv", "h264-yuv444p.ts", "h264-yuv444p.avi"] {
        let r = within(8, move || {
            com();
            let d = crate::mf::dev().expect("video device");
            crate::mf::VideoReader::open(&media(n), d).err().map(|e| e.message().to_string())
        });
        println!("{n}: {r:?}");
        assert!(matches!(&r, Some(Some(e)) if e.contains(crate::mf::NOT_DECODABLE)), "{n}: {r:?}");
        let t = Instant::now();
        let r = within(8, move || crate::thumbs::t_fetch(&media(n)));
        println!("{n}: thumbnail {r:?} after {} ms", t.elapsed().as_millis());
        assert!(r.is_some(), "{n}: the thumbnail never came");
    }
    // the ordinary ones still open
    com();
    let d = crate::mf::dev().unwrap();
    for n in ["long.mp4", "snd-aac.mp4", "size-up-h264.ts", "mjpeg.avi", "size-up.webm"] {
        let r = crate::mf::VideoReader::open(&media(n), d).map(|r| r.fmt.tex_w);
        println!("{n}: {r:?}");
        assert!(r.is_ok(), "{n}");
    }
}

/// Which mp4a is AAC (DTS, MP3 and Vorbis use the same box).
#[test]
fn review_what_is_aac() {
    for (n, want) in [("snd-aac.mp4", true), ("snd-dts.mp4", false), ("snd-vorbis.mp4", false), ("snd-mp3.mp4", false)] {
        let m = fvengine::mp4::open(&media(n)).unwrap();
        let t = m.sounds()[0].entries[0].clone();
        println!("{n}: {}", String::from_utf8_lossy(&t[4..8]));
        assert_eq!(fvengine::mp4::entry_is_aac(&t), want, "{n}");
    }
}

/// A stressed vowel in the built-in Inter: the mark belongs to its own letter, so the word is drawn in Segoe UI
/// (Inter put it over the next letter: found while making practice mode, 21 Dec 2026).
#[test]
fn stress_mark_font() {
    use windows::Win32::Graphics::DirectWrite::*;
    com();
    let mut t = crate::text::TextSys::new().expect("text");
    let fam = |l: &IDWriteTextLayout, at: u32| unsafe {
        let mut n = [0u16; 64];
        l.GetFontFamilyName(at, &mut n, None).unwrap();
        String::from_utf16_lossy(&n).trim_end_matches('\0').to_string()
    };
    let st = crate::text::TextStyle { font: crate::text::Font::Inter, size: 15.0, weight: 400, align: 0, wrap: false, ellipsis: false, tnum: false, spacing: 0.0 };
    let l = t.layout("\u{43c}\u{43d}\u{435}\u{301}\u{43d}\u{438}\u{435} plain", st, f32::INFINITY);
    println!("{} | {}", fam(&l.layout.0, 0), fam(&l.layout.0, 9));
    assert!(fam(&l.layout.0, 0).starts_with("Segoe UI"));
    assert!(fam(&l.layout.0, 9).starts_with("Inter"));
}

/// The sort keys really are File Explorer's order, not the plain letters it falls back on (review of 22 Dec 2026).
#[test]
fn name_keys_count_numbers() {
    let mut v = vec!["10.jpg", "1.jpg", "2.jpg", "IMG 100.jpg", "img 20.jpg", "\u{424}\u{43e}\u{442}\u{43e} 10.jpg", "\u{444}\u{43e}\u{442}\u{43e} 9.jpg"];
    v.sort_by_key(|n| crate::files::name_key(n));
    assert_eq!(v, ["1.jpg", "2.jpg", "10.jpg", "img 20.jpg", "IMG 100.jpg", "\u{444}\u{43e}\u{442}\u{43e} 9.jpg", "\u{424}\u{43e}\u{442}\u{43e} 10.jpg"]);
    for n in ["a", "2.jpg", "S02E01 - It's Alive.mp4", "x\u{b2}.jpg"] {
        assert_ne!(crate::files::name_key(n), n.to_lowercase().into_bytes(), "the fallback was used for {n}");
        // the same two names in Windows' own compare
        for m in ["b", "10.jpg", "S02E10.mp4"] {
            let w = unsafe { windows::Win32::UI::Shell::StrCmpLogicalW(&windows::core::HSTRING::from(n), &windows::core::HSTRING::from(m)) }.cmp(&0);
            assert_eq!(crate::files::name_key(n).cmp(&crate::files::name_key(m)), w, "{n} / {m}");
        }
    }
}

/// Save as to a very long path and to a name with no room for the ending (review of 22 Dec 2026).
#[test]
fn copy_beside_long_names() {
    use std::sync::atomic::{AtomicBool, AtomicU64};
    let root = std::env::temp_dir().join(format!("fv-long-{}", std::process::id()));
    let deep = root.join("d".repeat(120)).join("e".repeat(110));
    std::fs::create_dir_all(&deep).unwrap();
    let from = root.join("a.txt");
    std::fs::write(&from, b"new").unwrap();
    for to in [deep.join("b.txt"), deep.join(format!("{}.txt", "f".repeat(60))), root.join(format!("{}.txt", "g".repeat(248)))] {
        crate::shell::copy_beside(&from, &to, &AtomicU64::new(0), &AtomicBool::new(false)).unwrap();
        assert_eq!(std::fs::read(&to).unwrap(), b"new");
        assert_eq!(std::fs::read_dir(to.parent().unwrap()).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().contains("fvcopy")).count(), 0);
    }
    std::fs::remove_dir_all(&root).unwrap();
}

// ======================== Tests from the second code review (27 Dec 2026) ========================
// What rebuild_welcome does for each recent row on the window's thread: `there` (viewer.rs:1071), then `is_dir` (:989).
// About 25 s; the app itself: S10-misc.py q2.
#[test]
fn q2_a_recent_row_does_not_wait_for_a_dead_share() {
    let p = Path::new(r"\\192.0.2.1\share\q2.jpg"); // (TEST-NET-1: nobody has this address)
    let t = Instant::now();
    if crate::files::there(p, 0) {
        let _ = crate::files::is_folder(p);
    }
    let ms = t.elapsed().as_millis();
    println!("one recent row on a dead share: {ms} ms");
    assert!(ms < 1000, "the welcome screen waits {ms} ms");
}

// S3-readers, findings N4 C1(engine) C6 C10: tests that need the app's own modules or the editor engine.
// WHERE: paste at the END of FastViewer2\app\src\review_tests.rs (module crate::review_tests; it uses that file's `within`, `com`, and its
// `use std::path::{Path, PathBuf}; use std::time::{Duration, Instant};`).
// RUN:   proof/build.sh FastViewer2/app s3_<name> -- --nocapture --test-threads=1

fn s3_dir() -> PathBuf {
    let d = std::env::temp_dir().join("fv-review2");
    std::fs::create_dir_all(&d).unwrap();
    d
}
fn s3_box(t: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut v = (body.len() as u32 + 8).to_be_bytes().to_vec();
    v.extend(t);
    v.extend(body);
    v
}
fn s3_words(v: &[u32]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_be_bytes()).collect()
}
fn s3_mp4(name: &str, stbl: &[u8]) -> PathBuf {
    let t = s3_box(b"trak", &s3_box(b"mdia", &s3_box(b"minf", &s3_box(b"stbl", stbl))));
    let mut f = s3_box(b"ftyp", b"isom\0\0\0\0");
    f.extend(s3_box(b"moov", &[s3_box(b"mvhd", &[0; 20]), t].concat()));
    let p = s3_dir().join(format!("{}-{name}.mp4", std::process::id()));
    std::fs::write(&p, f).unwrap();
    p
}

/// N4, RUN ALONE: the engine's thread goes on at full speed until the test program ends (a few seconds later).
/// (Not the proof the finding suggests, stsc with 0 samples a chunk: a release build may drop that empty loop.)
#[test]
fn s3_n4_engine_table_counts() {
    let t = |n: u32| [s3_box(b"stsz", &s3_words(&[0, 0, 1, 1])), s3_box(b"stsc", &s3_words(&[0, n])), s3_box(b"stts", &s3_words(&[0, n])), s3_box(b"ctts", &s3_words(&[0, n])), s3_box(b"stss", &s3_words(&[0, n]))].concat();
    let good = s3_mp4("n4-good", &t(0));
    assert!(within(2, move || fvengine::mp4::open(&good).is_ok()).is_some(), "the control");
    let bad = s3_mp4("n4-bad", &t(u32::MAX));
    assert!(within(2, move || fvengine::mp4::open(&bad).is_ok()).is_some(), "engine mp4::open is still busy with a file of 200 bytes");
}

/// N4 / C1 in the engine: 3.84 GB committed (not touched) for a moment.
#[test]
fn s3_n4_engine_reserve() {
    let p = s3_mp4("n4-one", &s3_box(b"stsz", &s3_words(&[0, 1, 80_000_000])));
    let m = fvengine::mp4::open(&p).unwrap();
    let _ = std::fs::remove_file(&p);
    let c = m.tracks[0].samples.capacity();
    assert!(c < 1_000_000, "room for {c} samples made on the word of a 100-byte file");
}

/// C6. Needs the generated file ..\FastViewer2\tests\review\media\size-up-m2v.ts (6 s; only read).
#[test]
fn s3_c6_ts_that_grew() {
    com();
    assert!(crate::mf::startup());
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join(r"..\tests\review\media\size-up-m2v.ts");
    let b = std::fs::read(&src).expect("the test file");
    let half = b.len() / 2 / 188 * 188;
    let (p, fresh) = (s3_dir().join(format!("{}-grows.ts", std::process::id())), s3_dir().join(format!("{}-whole.ts", std::process::id())));
    std::fs::write(&fresh, &b).unwrap();
    let whole = crate::mpeg::info(&fresh).expect("the whole file can be read").len;
    std::fs::write(&p, &b[..half]).unwrap();
    let first = crate::mpeg::info(&p).expect("half the file can be read").len;
    assert!(whole > first + 0.5, "the test files: {first} s and {whole} s");
    std::fs::write(&p, &b).unwrap();
    let again = crate::mpeg::info(&p).unwrap().len;
    println!("half {first:.2} s, whole {whole:.2} s, the same path after it grew {again:.2} s");
    let _ = std::fs::remove_file(&p);
    let _ = std::fs::remove_file(&fresh);
    assert!((again - whole).abs() < 0.05, "the file is {whole:.2} s long now, FastViewer says {again:.2} s");
}

/// C10: how long DirectWrite takes for one line of 64 KB / 1 MB / 4 MB (the window's thread does this in subs_measure and for a menu row).
#[test]
#[ignore = "left: only a made-up subtitle line of thousands of words"]
fn s3_c10_long_line_layout() {
    let mut ts = crate::text::TextSys::new().unwrap();
    let mut wrapped = crate::text::TextStyle::ui(24.0, 600);
    wrapped.wrap = true;
    wrapped.ellipsis = false;
    let row = crate::text::TextStyle::ui(14.0, 400);
    let mut worst = 0.0f64;
    for (name, bytes) in [("64 KB", 64 << 10), ("1 MB", 1 << 20), ("4 MB", 4 << 20)] {
        let s = "word ".repeat(bytes / 5);
        for (what, st, w) in [("a subtitle line", wrapped, 1000.0), ("a menu row", row, f32::INFINITY)] {
            let t = Instant::now();
            let l = ts.layout(&s, st, w);
            let ms = t.elapsed().as_secs_f64() * 1e3;
            println!("{name} as {what}: {ms:.0} ms ({:.0} x {:.0})", l.w, l.h);
            worst = worst.max(ms);
        }
    }
    assert!(worst < 200.0, "one text held the window for {worst:.0} ms");
}

// S8-ui: proofs for L1, NEW-1 (side-menu row), L2, L4, L6 (= K3-free), K6, P7, P8.
// WHERE: append this whole file to the end of FastViewer2\app\src\review_tests.rs (it is `crate::review_tests`, already cfg(test);
// everything used is reachable from there). The P4 test is in S8-ui-lang.rs (another crate).
// RUN: proof/build.sh FastViewer2/app s8_        (all fail now, none aborts: a test build unwinds)
// No window is shown: s8_l1_real_adapter makes one message-only window. No sound, no files.

mod s8_ui {
    use crate::anim::Anim;
    use crate::textbox::TextBox;
    use crate::ui::*;
    use windows::Win32::UI::Input::KeyboardAndMouse::*;

    fn new_ui() -> Ui {
        let s = crate::settings::Settings::parse("");
        let mut u = Ui::new(crate::looks::from_settings(&s), crate::text::TextSys::new().unwrap());
        u.resize(800.0, 600.0, 1.0);
        u
    }
    fn button(u: &mut Ui, name: &str) -> Id {
        let root = u.root;
        let b = u.add(root, Kind::Button { label: name.into(), icon: None, look: BtnLook::Standard, toggle: None, on: Anim::new(0.0) }, Style::leaf().w(Size::Px(90.0)).h(Size::Px(32.0)));
        u.set_name(b, name, "");
        b
    }
    fn boxed(u: &mut Ui, text: &str) -> Id {
        let root = u.root;
        let mut tb = TextBox::new("");
        tb.set_fresh(text);
        u.add(root, Kind::TextBox(Box::new(tb)), Style::leaf().w(Size::Px(200.0)).h(Size::Px(32.0)))
    }
    fn text(u: &Ui, id: Id) -> String {
        match &u.n(id).kind {
            Kind::TextBox(tb) => tb.text.clone(),
            _ => String::new(),
        }
    }
    /// What accesskit_consumer checks (and panics about) after every update.
    fn focus_is_listed(u: &Ui) -> bool {
        let t = crate::a11y::build(u, "x");
        t.nodes.iter().any(|n| n.0 == t.focus)
    }

    /// L1: a focused button that is hidden (All files, crop, trim, Settings' bars).
    #[test]
    fn s8_l1_hidden_button_with_the_focus() {
        let mut u = new_ui();
        let b = button(&mut u, "All files");
        u.set_focus(Some(b));
        assert!(focus_is_listed(&u), "while it is shown");
        u.show(b, false);
        assert!(focus_is_listed(&u), "hidden: the focus sent is not among the nodes");
    }

    /// L1: a focused button inside a part that is fading away (All files closed with its own Back button).
    #[test]
    fn s8_l1_focus_in_a_closing_page() {
        let mut u = new_ui();
        let root = u.root;
        let page = u.add(root, Kind::Panel { fill: Fill::None, radius: 0.0, edge: false, shadow: false }, Style::col());
        u.set_name(page, "All files", "");
        u.make_layer(page, 0.0);
        let b = u.add(page, Kind::Button { label: "Back".into(), icon: None, look: BtnLook::Standard, toggle: None, on: Anim::new(0.0) }, Style::leaf());
        u.set_focus(Some(b));
        u.layer(page).closing = true;
        assert!(focus_is_listed(&u));
    }

    /// NEW-1: right-click menu, the highlight on a row that opens a side menu ("File", "View", "Video").
    #[test]
    fn s8_new1_menu_highlight_on_a_side_menu_row() {
        let mut u = new_ui();
        u.layout();
        let root = u.root;
        let items = vec![MenuItem::item(1, None, "Copy", ""), MenuItem::sub(None, "File", vec![MenuItem::item(2, None, "Delete", "")]), MenuItem::pair('\u{E700}', "Make smoother", &[(3, "2x"), (4, "4x")])];
        u.open_context(root, 100.0, 100.0, items, true); // (from the keyboard: the first row is lit)
        assert!(focus_is_listed(&u), "on Copy");
        u.key_down(VK_DOWN.0, false, false);
        assert!(focus_is_listed(&u), "on File, which has a side menu");
        u.key_down(VK_DOWN.0, false, false);
        assert!(focus_is_listed(&u), "on Make smoother [2x] [4x]");
    }

    /// L1 with the real accesskit_windows adapter, made active the way Narrator and others do (WM_GETOBJECT):
    /// panics now with "Focused ID ... is not in the node list" (in the app: panic = abort).
    #[test]
    fn s8_l1_real_adapter() {
        use windows::Win32::Foundation::{LPARAM, WPARAM};
        use windows::Win32::UI::WindowsAndMessaging::*;
        let mut u = new_ui();
        let b = button(&mut u, "All files");
        u.set_focus(Some(b));
        let hwnd = unsafe { CreateWindowExW(WINDOW_EX_STYLE(0), windows::core::w!("STATIC"), windows::core::w!(""), WINDOW_STYLE(0), 0, 0, 0, 0, Some(HWND_MESSAGE), None, None, None) }.unwrap();
        let mut a = crate::a11y::A11y::new(hwnd);
        // nobody has asked yet: nothing is built, nothing can panic
        assert!(a.adapter.update_if_active(|| panic!("built while nobody asked")).is_none());
        {
            let mut act = crate::a11y::Activation(&u, "x");
            assert!(a.adapter.handle_wm_getobject(WPARAM(0), LPARAM(-4), &mut act).is_some()); // OBJID_CLIENT
        }
        u.show(b, false);
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _ = a.adapter.update_if_active(|| crate::a11y::build(&u, "x"));
        }));
        assert!(r.is_ok(), "the app would have closed here");
    }

    /// L2: AltGr+A on US-International ("á"): Windows says Ctrl+Alt down, WM_KEYDOWN 'A', then WM_CHAR 'á'.
    /// (Passes once the fix is in Ui::key_down's text box branch, which can ask GetKeyState(VK_MENU). With a fix in window.rs
    /// instead, call that function here to make the `ctrl` passed on.)
    #[test]
    fn s8_l2_altgr_letter_keeps_the_text() {
        let mut u = new_ui();
        let id = boxed(&mut u, "hello");
        u.layout();
        u.set_focus(Some(id));
        let mut keys = [0u8; 256];
        for k in [VK_CONTROL, VK_LCONTROL, VK_MENU, VK_RMENU] {
            keys[k.0 as usize] = 0x80;
        }
        unsafe { SetKeyboardState(&keys) }.unwrap(); // (this thread's own state only)
        let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0;
        assert!(ctrl && unsafe { GetKeyState(VK_MENU.0 as i32) } < 0, "the test's own set-up");
        u.key_down(b'A' as u16, false, ctrl);
        u.char_in('\u{E1}');
        unsafe { SetKeyboardState(&[0u8; 256]) }.unwrap();
        assert_eq!(text(&u, id), "hello\u{E1}");
    }

    /// L4: Ctrl+Backspace (Windows sends WM_CHAR 0x7F after it).
    #[test]
    fn s8_l4_ctrl_backspace() {
        let mut u = new_ui();
        let id = boxed(&mut u, "one two");
        u.layout();
        u.set_focus(Some(id));
        u.key_down(VK_BACK.0, false, true);
        u.char_in('\u{7F}');
        assert_eq!(text(&u, id), "one ");
    }
    /// L4: Tab to the next box (WM_CHAR 9 comes after the focus has moved).
    #[test]
    fn s8_l4_tab() {
        let mut u = new_ui();
        let a = boxed(&mut u, "a");
        let b = boxed(&mut u, "b");
        u.layout();
        u.set_focus(Some(a));
        u.key_down(VK_TAB.0, false, false);
        u.char_in('\t');
        assert_eq!(u.focus, Some(b));
        assert_eq!((text(&u, a), text(&u, b)), ("a".to_string(), "b".to_string()));
    }

    /// L6: scrolled to the end, then the view gets higher.
    #[test]
    fn s8_l6_scroll_stays_inside() {
        let mut u = new_ui();
        let root = u.root;
        u.resize(400.0, 100.0, 1.0);
        let sc = u.add(root, Kind::Scroll(Scroller::new()), Style::col().fill());
        u.add(sc, Kind::Spacer, Style::leaf().w(Size::Fill(1.0)).h(Size::Px(300.0)));
        u.layout();
        let get = |u: &Ui| if let Kind::Scroll(s) = &u.n(sc).kind { (s.offset.target(), s.max) } else { (0.0, 0.0) };
        assert_eq!(get(&u).1, 200.0, "the test's own set-up");
        if let Kind::Scroll(s) = &mut u.nm(sc).kind {
            s.offset.set(200.0);
        }
        u.resize(400.0, 250.0, 1.0);
        u.layout();
        let (off, max) = get(&u);
        assert!(off <= max, "offset {off}, but the end is at {max}");
    }

    /// K6: a key the user gave to an action in 1.x, which 2.0 uses for an action of its own.
    #[test]
    fn s8_k6_own_key_wins_over_a_new_default() {
        use crate::keys::{KeyMap, parse};
        for (line, key, id) in [("key.rotate=W\r\n", "W", "rotate"), ("key.fullscreen=Z\r\n", "Z", "fullscreen"), ("key.delete=Ctrl+Right\r\n", "Ctrl+Right", "delete")] {
            let m = KeyMap::from_settings(&crate::settings::Settings::parse(line));
            assert_eq!(m.lookup(parse(key).unwrap()), Some(id), "{line}");
        }
        // without such a line the defaults stay
        assert_eq!(KeyMap::from_settings(&crate::settings::Settings::parse("")).lookup(parse("W").unwrap()), Some("words"));
    }

    /// P7: every text key written out in the app's sources is in the catalog (now: only "dlg.typeFiles" is not).
    #[test]
    fn s8_p7_every_written_key_has_a_text() {
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut bad = Vec::new();
        for f in std::fs::read_dir(src).unwrap().flatten() {
            let name = f.file_name().to_string_lossy().into_owned();
            if !name.ends_with(".rs") || name.starts_with("vtest") || matches!(name.as_str(), "demo.rs" | "review_tests.rs") {
                continue;
            }
            let t = std::fs::read_to_string(f.path()).unwrap();
            for start in ["fvlang::t(\"", "fvlang::tf(\""] {
                for part in t.split(start).skip(1) {
                    let key = part.split('"').next().unwrap_or("");
                    if key.contains('.') && fvlang::t(key) == key {
                        bad.push(format!("{name}: {key}"));
                    }
                }
            }
        }
        assert!(bad.is_empty(), "{bad:?}");
    }

    /// P8: the words for "all" and "none" on the Default app page come from the catalog.
    #[test]
    fn s8_p8_share_words_are_translated() {
        let t = include_str!("viewer_settings.rs");
        assert!(!t.contains("Share::All => \"all\"") && !t.contains("Share::None => \"none\""), "English words in every language");
    }
}
