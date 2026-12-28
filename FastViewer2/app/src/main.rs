// FastViewer 2.0 (phase 1b: the photo viewer on the phase 1a UI layer).
//
// Start-up runs three things at once: the render thread creates the graphics device (the slow part), the decode pool
// reads the first picture, and a window thread creates the window and the UI. The window is shown when the first
// frame, with the picture, is on screen. A FastViewer 2 that is already running takes the file instead (pipe).
//
// FastViewer2.exe [file or folder]   options: --test <name> --log <file> --settings <file> --look halo|ink|neutral
//   --x --y --w --h (DIPs) --hidden --windows <n> --new-process --no-background --demo (the phase 1a demo window)
#![windows_subsystem = "windows"]

mod a11y;
mod screens;
mod crashguard;
mod health_hooks;
mod anim;
mod app;
mod backdrop;
mod demo;
mod dict;
mod droptarget;
mod files;
mod tonemap;
mod gfx;
mod grid;
mod icons;
mod images;
mod json;
mod keys;
mod loudness;
mod looks;
mod mf;
mod mp4;
mod mpeg;
mod addon_dl;
mod paint;
mod player;
mod positions;
mod replace;
mod rotations;
mod settings;
mod soundfix;
mod shell;
mod sound;
mod strip;
mod system;
mod stretch;
mod media_popup;
mod taskbar;
mod text;
mod textbox;
mod thumbs;
mod theme;
mod tracks;
mod ui;
mod util;
mod vinfo;
mod words;
mod viewer;
mod vtest;
mod vtest_4b;
mod vtest_ops;
mod vtest_captions;
mod vtest_words;
mod vtest_subedit;
mod vtest_burn;
mod vtest_smooth;
mod vtest_capmeasure;
mod vtest_capmake;
mod vtest_addons;
mod vtest_corners;
mod vtest_behind;
mod vtest_editor;
mod vtest_trim;
mod vtest_trimkeys;
mod vtest_discord;
mod vtest_nosound;
mod vtest_trimwidth;
mod vtest_holdpill;
mod vtest_wheelvol;
mod vtest_wheelmap;
mod vtest_edshots;
mod vtest_cropframe;
mod vtest_cropdrag;
mod vtest_cropshape;
mod vtest_winedges;
mod vtest_ratesaves;
mod vtest_bars;
mod vtest_edit;
mod vtest_flash;
mod vtest_pace;
mod vtest_two;
mod vtest_mixed;
mod vtest_seek;
mod vtest_framemap;
mod vtest_grid;
mod cover;
mod vtest_cover;
mod vtest_skipwheel;
mod vtest_4d;
mod vtest_keys;
mod vtest_watch;
#[cfg(test)]
mod review_tests;
mod window;

use std::path::PathBuf;
use std::sync::{
    Mutex,
    atomic::{AtomicBool, AtomicIsize, Ordering},
};
use windows::Win32::{
    Foundation::{HWND, LPARAM, WPARAM},
    System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx},
    UI::{HiDpi::*, WindowsAndMessaging::PostMessageW},
};

static HWND_MAIN: AtomicIsize = AtomicIsize::new(0);
static PHOTO: Mutex<Option<(u32, u32, u32)>> = Mutex::new(None);
static PHOTO_POSTED: AtomicBool = AtomicBool::new(false);

/// The command line's file or folder (the first argument that is not an option or an option's value).
fn positional() -> Option<String> {
    const FLAGS: &[&str] = &["--aside", "--parts-old", "--base-old", "--refused-sound-old", "--whole-sound-old", "--short", "--shadow-old", "--taskbar-old", "--seen", "--full-old", "--mini-btn-old", "--full-see-old", "--mini-too", "--pull-old", "--slide-min-old", "--really-sleeps", "--inside-old", "--slow-inside", "--chapters-old", "--subplay-old", "--peek-old", "--right-old", "--media-keys-old", "--media-test", "--disk-net-old", "--card-over-old", "--stress-old", "--pipe", "--warp-soon-old", "--sound-retry-old", "--no-speakers-old", "--pipe-end-old", "--relative-old", "--slider-close-old", "--turn-delete-old", "--hold-delete-old", "--cut-old", "--clip-busy", "--song-late-old", "--loop-empty-old", "--gif-damaged-old", "--count-sound-old", "--edit-bars-old", "--there-old", "--late-news-old", "--h444-old", "--stuck-old", "--size-change-old", "--grid-grow-old", "--grid-mark-old", "--subed-early-old", "--turn-place-old", "--save-as-old", "--save-over-old", "--turn-pages-old", "--cancel-old", "--nobin-old", "--no-bin", "--no-bin-late", "--front", "--no-cover", "--no-mini-line", "--wheel-debug", "--edit-break", "--mini-break", "--icon-unsnapped", "--hidden", "--show", "--old-squish", "--demo", "--new-process", "--app-hover", "--no-background", "--pretend-speakers", "--tap", "--sound-debug", "--video-debug", "--raw", "--mini", "--shown", "--real-pointer", "--mem-marks", "--compact", "--fine", "--mem-report", "--own-video-device", "--trim-test", "--trim-early", "--no-idle-trim", "--ask-import", "--grid-nofeed", "--wheel-direct", "--snapshot-glass", "--round-always", "--any-image-place", "--trim-shots", "--trim-debug", "--direct-pointer", "--real-keys", "--no-key-fix", "--no-loop-fix", "--no-takes-press", "--no-still-fix", "--wheel-gap-old", "--wheel-cont-old", "--crop-old-grips", "--crop-old-resize", "--crop-r6", "--real-mouse", "--crop-shape-old", "--edges-old", "--gif-both", "--replace-always", "--crop-all-buttons", "--sound-narrow", "--test-speaker-change", "--watch-names", "--no-captions", "--no-burn", "--smooth-as-hdr", "--no-hdr-step", "--no-skip-wheel", "--screen-shots", "--subed-no-block", "--subed-old-refill", "--from-1x", "--from-2x", "--ops-verbose", "--click-debug", "--no-press-layout", "--poster-unsnapped", "--render-log", "--mini-old", "--mini-settle", "--seek-wheel", "--no-beta-card", "--close-saves", "--no-own-rife", "--arrow-switch-old", "--sandbox", "--ops-live", "--dbl-old", "--scrim-old", "--crop-key-old", "--menu-twice-old", "--pill-old", "--song-btn-old", "--space-old", "--turn-menu-old", "--menu-scroll-old", "--menu-more-old", "--song-fit-old", "--subs-info-old", "--subs-card-old", "--toast-place-old", "--turn-tip-old", "--del-pause-old", "--undo-old", "--grid-resume-old", "--device-lost-old", "--resize-fail-old", "--no-hw-gpu", "--no-warp-old", "--gif-header-old", "--new-user-old", "--vtt-old", "--crash-guard-old", "--takeover-old", "--pipe-old", "--licence-old", "--recent-old", "--pending-go-old", "--sweep-old", "--turn-sync-old", "--vinfo-old", "--probe-sync-old", "--id3-old", "--settings-wait-old", "--settings-quiet-old", "--v1-quit-old", "--pretend-no-media", "--no-media-old", "--tell-no-media", "--eye-hook-old", "--licence-any-old", "--turn-close-old", "--turn-queue-old", "--turn-crop-old", "--lint-shots", "--lint", "--lint-only", "--buttons-word-old", "--welcome-over-old", "--crop-new-old", "--trim-bracket-old", "--vol-edges-old", "--menu-wide-old", "--subed-fit-old", "--btn-pad-old", "--mid-play-preview-old", "--trim-title-old", "--set-fit-old", "--info-col-old", "--crop-narrow-old", "--welcome-fit-old", "--notice-old", "--wheel-zoom-old", "--frame-ab-old", "--loop-last-old", "--vol-keystep-old", "--vol-catch-old", "--mini-fit-old", "--picker-fit-old", "--list-late-old", "--takeover-name-old", "--bar-switch-old", "--search-caret-old", "--go-back-nostart", "--beta-left-old", "--v1-find-old", "--cover300-old", "--fps-line-old", "--subs-scrim-old", "--rate-old", "--awake-old", "--time-tip-old", "--bar-grow-old", "--esc-seek-old", "--pop-close-old", "--info-move-old", "--win-drag-old", "--sub-drop-old", "--time-left-old", "--press-play-old", "--frame-say-old", "--skip-sum-old", "--sound-gone-old", "--throw-old", "--shake-old", "--tip-keys-old", "--glow-twice-old", "--tip-next-old", "--set-cards-old", "--addon-title-old", "--photo-cursor-old"];
    let args: Vec<String> = util::args().iter().skip(1).cloned().collect();
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if a.starts_with("--") {
            i += if FLAGS.contains(&a.as_str()) { 1 } else { 2 };
            continue;
        }
        return Some(a.clone());
    }
    None
}

#[global_allocator]
static ALLOC: util::Counting = util::Counting;

fn main() {
    // started as the captions engine's Parakeet helper (a child process of a caption job): that and nothing else
    if let Some(code) = fvcaptions::child_main_if_asked() {
        std::process::exit(code);
    }
    // the updater's self-check run answers and quits; then panics and crashes go to the error log
    if system::early() {
        return;
    }
    util::mark("main");
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    if util::flag("--demo") {
        demo_main();
        return;
    }
    if let Some(f) = util::arg("--probe-frames") {
        unsafe {
            let _ = CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
        }
        let from = util::arg("--from").and_then(|s| s.parse::<f64>().ok()).unwrap_or(0.0);
        let n = util::arg("--count").and_then(|s| s.parse::<usize>().ok()).unwrap_or(12);
        for (t, l) in mf::probe_frames(std::path::Path::new(&f), from, n) {
            util::log(&format!("frame at {t:.4} s: corner brightness {l:.0}"));
        }
        mf::shutdown();
        std::process::exit(0);
    }
    if let Some(f) = util::arg("--probe-sound") {
        unsafe {
            let _ = CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
        }
        for l in sound::probe_raw(std::path::Path::new(&f)) {
            util::log(&l);
        }
        mf::shutdown();
        std::process::exit(0);
    }
    let test = util::arg("--test");
    // (a path without its folder means this process's folder, not that of the FastViewer it may be handed to)
    let path = util::arg("--image").or_else(positional).map(PathBuf::from).map(|p| if util::flag("--relative-old") { p } else { std::path::absolute(&p).unwrap_or(p) });
    // (started by an update or by 1.33: a window of its own, never handed to the old version still running)
    if (test.is_none() || util::flag("--pipe")) && !util::flag("--new-process") && !system::arrived() && app::hand_over_or_first(path.as_deref()) {
        // a FastViewer 2 is running: it opens the file in a new window
        std::process::exit(0);
    }
    // Windows N without the Media Feature Pack: said, and ended (READINESS S13; after the hand-over, which needs no DLL)
    if !system::media_check() {
        std::process::exit(78);
    }
    // two unexpected closes in a row: ask about going back to 1.x before anything opens (READINESS B4)
    if crashguard::start(path.as_deref()) {
        std::process::exit(0);
    }
    // a video or song opened: its device starts now, next to the window's own (its poster waits for it)
    if path.as_deref().and_then(files::media_of).map(|m| m != files::Media::Photo).unwrap_or(false) {
        mf::warm();
    }
    if test.is_none() {
        // left-overs of caption jobs cut short; 2.0's own captions moved into the folder it shares with 1.x
        let _ = std::thread::Builder::new().name("captions tidy".into()).spawn(|| {
            std::thread::sleep(std::time::Duration::from_secs(3));
            let c = fvcaptions::Config::default();
            fvcaptions::clean_temp(&c);
            let _ = c.store.move_own_into_shared();
        });
    }
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    crate::health_hooks::start(test.is_some(), path.is_some());
    app::run(path, test);
    system::wait_for_start();
    // (the windows are closed: what follows is tidying up, a clean end for the crash guard)
    crashguard::clean_end();
    crate::health_hooks::stop();
    player::wait_all(1500);
    fvcaptions::shutdown();
    fvengine::shutdown();
    mf::shutdown();
    util::log("exit");
    std::process::exit(0);
}

// ---------------------------------------------------------------- the phase 1a demo (`--demo`, tests\run1a.ps1)

/// Tells the window a picture is decoded (once, whichever of the two threads gets there second).
fn post_photo() {
    let h = HWND_MAIN.load(Ordering::Acquire);
    let p = *PHOTO.lock().unwrap();
    if let (true, Some((id, w, hh))) = (h != 0, p) {
        if !PHOTO_POSTED.swap(true, Ordering::AcqRel) {
            unsafe {
                let _ = PostMessageW(Some(HWND(h as _)), window::WM_APP_IMAGE, WPARAM(id as usize), LPARAM(((w as isize) << 32) | hh as isize));
            }
        }
    }
}

fn default_image() -> String {
    let exe = std::env::current_exe().unwrap_or_default();
    let mut d = exe.parent().map(|p| p.to_path_buf()).unwrap_or_default();
    for _ in 0..4 {
        let c = d.join("tests").join("media").join("frame.png");
        if c.exists() {
            return c.to_string_lossy().into_owned();
        }
        if !d.pop() {
            break;
        }
    }
    "frame.png".into()
}

fn demo_main() {
    let gfx = gfx::Gfx::start();
    let image = util::arg("--image").unwrap_or_else(default_image);
    gfx::decode_async(image, 1, gfx.tx.clone(), true, |id, w, h| {
        *PHOTO.lock().unwrap() = Some((id, w, h));
        post_photo();
    });
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    let pacer = gfx::Pacer::start();
    let dark = util::arg("--theme").map(|t| t != "light").unwrap_or_else(theme::windows_dark);
    let look = theme::LookId::parse(&util::arg("--look").unwrap_or_default());
    let mut th = looks::theme(look, &looks::Opts::now(dark, 2, 1.0), None);
    if !theme::windows_animations_on() {
        th.motion.mode = theme::MotionMode::Reduced;
    }
    let text = match text::TextSys::new() {
        Ok(t) => t,
        Err(e) => {
            util::log(&format!("DirectWrite failed: {e:?}"));
            return;
        }
    };
    let hidden = util::flag("--hidden") || util::arg("--test").is_some();
    let num = |n: &str, d: i32| util::arg(n).and_then(|s| s.parse().ok()).unwrap_or(d);
    let opts = window::Options { x: num("--x", 160), y: num("--y", 120), w: num("--w", 1100), h: num("--h", 700), scale: None, hidden, open_fade: true };
    let hwnd = match window::create(&opts, dark) {
        Ok(h) => h,
        Err(e) => {
            util::log(&format!("window failed: {e:?}"));
            return;
        }
    };
    util::mark("window");
    HWND_MAIN.store(hwnd.0 as isize, Ordering::Release);
    post_photo();
    gfx.send(gfx::Msg::Init(hwnd.0 as isize));
    let mut ui = ui::Ui::new(th, text);
    let demo = demo::Demo::build(&mut ui, gfx.stats.clone());
    ui.layout();
    util::mark("ui_built");
    let g2 = gfx.clone();
    let win = window::new_win(hwnd, ui, gfx, pacer, Box::new(demo));
    window::run(win, hidden);
    g2.quit();
    util::log("exit");
    std::process::exit(0);
}
