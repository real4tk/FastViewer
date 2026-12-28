// The viewer screen (phase 1b): one window showing the files of a folder, with instant switching.
//
// Switching: the file on screen and `preload` files each way are decoded ahead (images.rs, at screen size) into
// "slots" (GPU bitmaps on the render thread). Next/previous only changes which bitmap the picture draws, so a
// preloaded file shows in the same frame. A file that is not ready yet keeps the old picture on screen until its
// own is decoded (no black flash), and its decode jumps the queue.
//
// The chrome (bars, buttons, counter) is built per look: Neutral (Windows 11 Photos-like), Halo (islands, glowing
// main button) and Ink (no boxes, big corner counter, disc + capsule, edge progress line). See design\DIRECTION.md.
use crate::anim::{self, Anim, Curve};
use crate::util::ClampOk;
use crate::files::{self, Entry, Media};
use crate::gfx::Msg;
use crate::images;
use crate::settings::{self, Settings};
use crate::shell;
use crate::theme::{Layout, LookId, MainBtn, MotionMode, Theme};
use crate::ui::*;
use crate::util;
use crate::window::{Act, App, Ctx};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use windows::Win32::{
    Foundation::*,
    Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow},
    UI::{Input::KeyboardAndMouse::*, Shell::*, WindowsAndMessaging::*},
};

#[path = "viewer_video.rs"]
mod video;
use video::*;
pub use video::SPEEDS as SPEEDS_T;
pub use video::skip_target;
#[path = "viewer_bars.rs"]
mod bars;
#[path = "viewer_settings.rs"]
mod settings_ui;

/// Tests: how often Settings was rebuilt so far.
pub fn settings_builds() -> u32 {
    settings_ui::SETTINGS_BUILDS.load(std::sync::atomic::Ordering::Relaxed)
}
use settings_ui::SetState;
#[path = "viewer_grid.rs"]
mod grid_ui;
#[path = "viewer_practice.rs"]
mod practice_ui;
use grid_ui::GridUi;
#[path = "viewer_keys.rs"]
mod keys_ui;
#[path = "viewer_menus.rs"]
pub mod menus;
#[path = "viewer_baredit.rs"]
mod baredit;
#[path = "viewer_edit.rs"]
mod edit;
#[path = "viewer_editor.rs"]
mod editor;
#[path = "viewer_trim.rs"]
mod trim_ui;
#[path = "viewer_crop.rs"]
mod crop_ui;
#[path = "viewer_captions.rs"]
mod captions;
#[path = "viewer_capjob.rs"]
mod capjob;
#[path = "viewer_addons.rs"]
mod addons;
#[path = "viewer_subedit.rs"]
mod subedit;
#[path = "viewer_words.rs"]
mod words_ui;
#[path = "viewer_smooth.rs"]
mod smooth;
#[path = "viewer_system.rs"]
mod system_ui;
#[path = "viewer_cover.rs"]
mod cover_save;
#[path = "viewer_fix.rs"]
mod fix_ui;
#[path = "viewer_copy.rs"]
mod save_copy;
#[path = "viewer_beta.rs"]
mod beta;
#[path = "viewer_feel.rs"]
mod feel;
#[path = "viewer_inside.rs"]
mod inside_file;
#[path = "viewer_subplay.rs"]
mod subplay;
#[path = "viewer_peek.rs"]
mod peek;

/// A pill as it was built: its root (a layer), each group's parent and its buttons' nodes (the edit mode).
pub(crate) struct PillNodes {
    pub id: &'static str,
    pub kind: bars::PillKind,
    pub root: Id,
    pub parents: Vec<Id>,
    pub items: Vec<(Id, bars::Item)>,
    /// Where the look itself puts it (a pill the user placed is shown there when its own place has no free room).
    pub home: Option<Abs>,
}

pub const M_TRACK_BASE: u32 = video::M_TRACK;
pub const WM_APP_FOLDER: u32 = WM_APP + 6;
pub const WM_APP_LISTED: u32 = WM_APP + 7;

// Segoe glyphs (line icons stand in for them in Halo and Ink, icons.rs)
/// A wheel step this soon after the last one that went to the volume / speed / time bar stays with it (a scroll still
/// going on when the pointer slides off; round 4). A spinning wheel sends steps 10-60 ms apart; a new scroll after
/// moving the mouse comes later than this.
const WHEEL_GAP: f64 = 0.25;
const I_OPEN: char = '\u{E8E5}';
const I_DELETE: char = '\u{E74D}';
const I_COPY: char = '\u{E8C8}';
const I_ROTATE: char = '\u{E7AD}';
const I_ROTATE_LEFT: char = '\u{F1A0}';
const I_MORE: char = '\u{E712}';
const I_INFO: char = '\u{E946}';
const I_MIN: char = '\u{E921}';
const I_MAX: char = '\u{E922}';
const I_RESTORE: char = '\u{E923}';
const I_CLOSE: char = '\u{E8BB}';
const I_PLAY: char = '\u{E768}';
const I_FULL: char = '\u{E740}';
/// In full screen (1.x: the same button's icon there).
const I_LEAVE_FULL: char = '\u{E73F}';
const I_SAVE: char = '\u{E74E}';
const I_SETTINGS: char = '\u{E713}';
/// Copy file path: a link (Copy has the two sheets).
const I_LINK: char = '\u{E71B}';
const I_SLIDESHOW: char = '\u{E786}';
const I_DONE: char = '\u{E73E}';
/// How far the right arrow moves left while the Info pane (300 wide, 14 from the edge) is open.
const INFO_SHIFT: f32 = 314.0;
/// The Info pane's rows, as places in the list they are made from: Name, Size, Dimensions, Length, Modified, Created,
/// Frame rate, Video format, Type, Position, Folder.
const INFO_ORDER: [usize; 11] = [0, 3, 4, 5, 8, 9, 6, 7, 2, 10, 1];
const I_MINI: char = '\u{E944}';
const I_GRID: char = '\u{E8A9}';
const I_PREV: char = '\u{E76B}';
const I_NEXT: char = '\u{E76C}';
const I_ZIN: char = '\u{E8A3}';
const I_ZOUT: char = '\u{E71F}';
const I_FIT: char = '\u{E9A6}';
const I_OPENWITH: char = '\u{E8A7}';
const I_FOLDER: char = '\u{E838}';
const I_VIDEO: char = '\u{E714}';
const I_PIN: char = '\u{E718}';
const I_PICTURE: char = '\u{E7F9}';
const I_DOWN: char = '\u{E70D}';

/// Everything a button, key or menu item can do.
#[derive(Clone, Copy, PartialEq, Debug)]
enum A {
    Open = 1,
    Delete,
    Copy,
    CopyPath,
    Rotate,
    RotateLeft,
    More,
    Info,
    Min,
    Max,
    Close,
    OpenWith,
    Mini,
    ShowFolder,
    Grid,
    Slideshow,
    ZoomOut,
    ZoomIn,
    Fit,
    Actual,
    Full,
    Prev,
    Next,
    Play,
    SaveAs,
    Wallpaper,
    KeepOnTop,
    Settings,
    NewWindow,
    ZoomMenu,
    Zoom200,
    Zoom400,
    SkipBack,
    SkipFwd,
    Mute,
    Repeat,
    SpeedMenu,
    VideoMore,
    Tracks,
    Subs,
    /// The welcome screen's "Make FastViewer my default viewer" (phase 4d).
    MakeDefault,
}
const ALL: [A; 41] = [
    A::Open, A::Delete, A::Copy, A::CopyPath, A::Rotate, A::RotateLeft, A::More, A::Info, A::Min, A::Max, A::Close, A::OpenWith, A::Mini, A::ShowFolder, A::Grid, A::Slideshow, A::ZoomOut,
    A::ZoomIn, A::Fit, A::Actual, A::Full, A::Prev, A::Next, A::Play, A::SaveAs, A::Wallpaper, A::KeepOnTop, A::Settings, A::NewWindow, A::ZoomMenu, A::Zoom200, A::Zoom400, A::SkipBack, A::SkipFwd, A::Mute, A::Repeat, A::SpeedMenu, A::VideoMore, A::Tracks, A::Subs, A::MakeDefault,
];
fn a_from(v: u32) -> Option<A> {
    ALL.iter().copied().find(|a| *a as u32 == v)
}

struct Slot {
    id: u32,
    media: Media,
    ready: bool,
    failed: Option<String>,
    /// Bitmap size and the picture's real (upright) size.
    w: u32,
    full: (u32, u32),
    complete: bool,
    /// A full-size decode on its way (zoomed in past the screen-size bitmap).
    full_id: Option<u32>,
    /// A quarter-size picture decoded first when the file was asked for before it was ready (fast switching).
    quick: Option<u32>,
    /// The remembered turn (looked up when the file is preloaded, not when it is shown).
    turn: Option<i32>,
    /// Frames in the file (> 1 = an animated GIF: its frames are asked for when it is on screen).
    frame_count: u32,
    /// Videos: seconds and pictures a second (from the first-picture decode).
    secs: f64,
    fps: f64,
    asked: f64,
    ms: f32,
}

/// The ids of the look's chrome (rebuilt when the look changes).
#[derive(Default)]
struct Chrome {
    roots: Vec<Id>,
    /// Layers that fade out after the idle time.
    fade: Vec<Id>,
    /// Layers that only make sense with a file (hidden on the welcome screen).
    file_only: Vec<Id>,
    /// The right side arrow (it steps left of the Info pane while that is open).
    next_arrow: Option<Id>,
    prev_arrow: Option<Id>,
    /// Halo's file-name pill: it stays over Settings (the window's name), not on the welcome screen (no file).
    name_pill: Option<Id>,
    /// Halo's window pill (the name pill keeps clear of it and of the file pill).
    win_pill: Option<Id>,
    /// The "2x while held" pill (shown while held and in the edit mode: `sync_hold_pill`).
    hold_pill: Option<Id>,
    /// Shown only when the window is at least this wide (DIPs): narrow windows drop the less important pieces.
    narrow: Vec<(Id, f32)>,
    /// The bottom bars' buttons put away because their bar was too full (`fit_low`), and what that was worked out for.
    low_put: Vec<Id>,
    low_sig: (bool, bool),
    /// Every pill built, with its buttons (the bar editor and the edit mode work on these).
    pills: Vec<PillNodes>,
    /// Buttons that lose their label below a width: (id, label, icon with label, icon alone, width).
    labels: Vec<(Id, String, char, char, f32)>,
    /// Ink's counter (hidden when it would run under the capsule).
    counter_row: Option<Id>,
    top: Id,
    bottom: Id,
    title: Id,
    facts: Option<Id>,
    info_btn: Id,
    max: Id,
    zoom_pct: Option<Id>,
    zoom_slider: Option<Id>,
    counter: Option<(Id, Id)>,
    progress: Option<Id>,
    play: Option<Id>,
    /// The play / pause button in the middle of a video (1.x's CenterPlayBtn; Settings > Videos).
    mid_play: Option<Id>,
    /// Built for a small viewing area (1.x: under 560 x 330, or the mini player): smaller arrows and play button.
    small: bool,
    /// The track button beside the speaker (a video with 2+ sources).
    vtracks: Option<Id>,
    /// The subtitles (CC) button beside Repeat (1.x SubBtn): only while the file on screen has subtitles.
    vsubs: Option<Id>,
    acts: HashMap<Id, A>,
    // the video bar (videos and songs)
    vbar: Option<Id>,
    vtime: Option<Id>,
    vdur: Option<Id>,
    vseek: Option<Id>,
    vvol: Option<Id>,
    vvol_slider: Option<Id>,
    vrepeat: Option<Id>,
    vspeed: Option<Id>,
    /// The skip buttons (the wheel over one changes its seconds).
    vskipb: Option<Id>,
    vskipf: Option<Id>,
}

/// Settings page controls -> what they change.
#[derive(Clone, Copy, PartialEq, Debug)]
enum SetKey {
    Look,
    Glow,
    Counter,
    Shade,
    OpenFade,
    Order,
    Show,
    Wrap,
    Preload,
    Sleep,
    HealthLog,
    ConfirmDelete,
    WheelZooms,
    ActualSize,
    SaveRotation,
    /// Settings > Viewing (4d): Keep on top; which way the top bar's Rotate turns (1.x's rotateLeft=).
    Pinned,
    RotateLeft,
    /// Settings > Viewing (phase 5): Fade between files (1.x's fileTransition=).
    Crossfade,
    KeepReady,
    EdgeLine,
    Motion,
    Autoplay,
    RepeatVideos,
    SamePitch,
    Resume,
    AtEnd,
    SkipBackLen,
    SkipFwdLen,
    DoubleClick,
    MiddleButton,
    EvenVolume,
    MiniVolume,
    HideDelay,
    SlideSeconds,
    BarGlass,
    LookMode,
    Language,
    Strip,
    Tips,
    WheelMode,
    CenterPlay,
    Dim,
    FadePaused,
    Subs,
    SubSize,
    SubLangs,
    CapEngine,
    CapLang,
    /// Learning words (1.34's learnWords=, learnPause=, learnTo=, learnEnTo=, lineEngine=).
    LearnWords,
    LearnPause,
    LearnTo,
    LearnEnTo,
    LineEngine,
}

pub struct Viewer {
    hwnd: isize,
    pub s: Settings,
    s_time: Option<std::time::SystemTime>,
    folder: Option<PathBuf>,
    files: Vec<Entry>,
    cur: Option<PathBuf>,
    /// The file whose picture is on screen (may lag `cur` while its decode runs).
    shown: Option<PathBuf>,
    slots: HashMap<PathBuf, Slot>,
    rotations: HashMap<PathBuf, i32>,
    listed: Arc<Mutex<Option<(PathBuf, Vec<Entry>, &'static str)>>>,
    listing: bool,
    /// The folder the first listing was last asked for: a slower, older listing of another folder is dropped.
    list_want: Option<PathBuf>,
    watch: Option<files::Watch>,
    watch_due: Option<f64>,
    /// The file on screen was deleted before its folder was listed: the list's first file comes next.
    next_when_listed: bool,
    /// The folder listed again on its own thread (folder, list, the listing thread's id).
    relisted: Arc<Mutex<Option<(PathBuf, Vec<Entry>, u32)>>>,
    /// Tests: (listing thread, window thread) of the last listing after a change.
    pub t_relist_threads: Option<(u32, u32)>,
    max_px: (u32, u32),
    stage: Id,
    drag_strip: Id,
    ch: Chrome,
    info_pane: Id,
    info_scroll: Id,
    info_rows: Vec<Id>,
    info_boxes: Vec<Id>,
    /// The folder's row (a click shows the file there), and the small things of beta.6 (viewer_feel.rs).
    info_folder_row: usize,
    feel: feel::Feel,
    drop_ring: Option<Id>,
    info_open: bool,
    welcome: Option<Id>,
    /// Phase 5: the first-start card for a 2.0 beta's settings (viewer_beta.rs).
    beta_card: Option<beta::BetaCard>,
    /// "Can't show this file" (the file on screen failed to decode).
    failed_card: Option<Id>,
    /// Its file name and reason lines (`fit_failed`).
    failed_texts: Option<(Id, Id)>,
    failed_btn: Option<Id>,
    /// "Get the extension" on the card of an MPEG-2 video (phase 4c)
    failed_store: Option<Id>,
    /// The store button is for HEVC Video Extensions (else the MPEG-2 one).
    failed_store_hevc: bool,
    recent_btns: Vec<(Id, PathBuf)>,
    /// The welcome screen's thumbnails asked for: (picture id, the picture's node).
    recent_thumbs: Vec<(u32, Id)>,
    /// The welcome screen's "Clear recent" button, and the row a right-click menu is open for.
    recent_clear: Option<Id>,
    /// The welcome screen was fitted to a small window (rows left out, narrower rows): a resize builds it again.
    welcome_tight: bool,
    welcome_h: f32,
    welcome_for: (f32, f32),
    welcome_need_w: f32,
    welcome_list: Vec<PathBuf>,
    recent_menu_for: Option<PathBuf>,
    /// A folder with nothing to show is open: the empty screen says so (1.x: "No photos or videos in this folder").
    empty_folder: Option<PathBuf>,
    /// The Glass slider was moved: saved then (not on every step of a drag).
    glass_save_due: Option<f64>,
    settings_page: Option<(Id, Id, Vec<(Id, SetKey)>)>,
    /// The Settings list (its scroll place survives a rebuild) and whether its rows were built stacked (narrow).
    settings_scroll: Option<Id>,
    settings_was_stacked: bool,
    /// Delete's question: its card, the file, "for good" (no Recycle Bin there).
    dialog: Option<(Id, PathBuf, bool)>,
    /// The file Delete just sent to the Recycle Bin and its place in the order (Undo brings it back).
    undo_del: Option<(files::Entry, usize, u64)>,
    /// The video was playing when the Delete question came up (it waits paused behind it; Cancel plays on).
    del_paused: bool,
    bars_shown: bool,
    last_activity: f64,
    /// The bar's own wheel control that took the last wheel step (1 volume, 2 speed, 3 time bar) and when: a scroll
    /// still going on stays with it when the pointer slides off (WHEEL_GAP); see `wheel`.
    wheel_own: Option<(u8, f64)>,
    /// The wheel over a skip button: part of a notch still to come (touchpads), and when.
    skip_acc: (f32, f64),
    /// When to hand idle memory back to Windows (6 s after the last activity, file change or start).
    pub(super) trim_at: Option<f64>,
    /// When to note the memory after the idle trim in the health log (a second after it).
    mem_at: Option<f64>,
    slide: Option<f64>,
    /// The window is minimized (WM_SIZE): a slideshow waits (`slide_rests`).
    minimized: bool,
    /// The slideshow went to full screen itself (it leaves it again when it stops).
    slide_full: bool,
    fullscreen: bool,
    pan_from: Option<(f32, f32, f32, f32)>,
    /// Recent pointer positions while panning (x, y, time): the speed at release throws the picture on.
    pan_trail: Vec<(f32, f32, f64)>,
    /// Tests: how far the last throw went, in seconds of the hand's speed.
    t_throw: f32,
    /// When the current file was asked for (switch timing for tests and the log).
    asked_at: f64,
    pub switch_ms: Vec<f64>,
    asleep: bool,
    /// Since when the window is not the active one (30 s: it lets go of its preloaded neighbours).
    inactive_since: Option<f64>,
    /// Neighbours let go (inactive): only the file on screen is held until the window is active again.
    trimmed: bool,
    /// While asleep: a quarter-size copy of the picture that was showing (shown at once when the window comes back).
    sleep_thumb: Option<u32>,
    wake_at: Option<f64>,
    /// A turn to save into the file soon ("Also save it to the file"): (file, when).
    turn_save: Option<(PathBuf, f64)>,
    /// This window told the updater of a running job; it said that the update waits for one.
    job_noted: bool,
    /// Which of `welcome_list` are folders.
    welcome_dirs: Vec<bool>,
    /// A video ended (slideshow, "play the next file"): the next one comes at this time, once no menu is open.
    pub(super) step_due: Option<f64>,
    pub(super) job_wait_said: bool,
    /// a photo's turn being saved into its file on the "pturn" worker: (file, turn saved, its answer) (READINESS S9)
    /// A file that can't be played: its index read on the "probe" worker (READINESS S1; up to 64/256 MB on a slow
    /// or network drive). (file, why, answer: HEVC inside, the sound's trouble); `probed` = the last answer.
    pub(super) failed_probe: Option<(PathBuf, String, std::sync::Arc<std::sync::Mutex<Option<(bool, Option<crate::soundfix::Trouble>)>>>)>,
    pub(super) probed: Option<(PathBuf, bool, Option<crate::soundfix::Trouble>)>,
    /// A video that plays without sound: why, read on a worker (same reason)
    pub(super) sound_probe: Option<(PathBuf, std::sync::Arc<std::sync::Mutex<Option<Option<crate::soundfix::Trouble>>>>)>,
    /// A settings save failed: 1 = to be told (a toast, once per run), 2 = told (READINESS S10)
    pub(super) settings_not_saved: u8,
    /// photos whose turn waits for the running save (one each, in order: review 19 Dec, a single slot lost one)
    pub(super) turn_waiting: Vec<PathBuf>,
    /// save_turn on this thread (closing, updating, Go back: the window goes before a worker could answer)
    pub(super) turn_now: bool,
    pub(super) photo_turn: Option<(PathBuf, i32, std::sync::Arc<std::sync::Mutex<Option<Result<(), String>>>>)>,
    /// The file whose turn was just saved into it: its new upright picture is on the way (id).
    turn_reload: Option<(PathBuf, u32)>,
    /// A look / glow / counter change waiting for its crossfade picture to go out first.
    pending: Option<(SetKey, usize, bool)>,
    /// When the crossfade has ended (one more frame then removes its picture).
    fade_done: Option<f64>,
    /// A deleted photo fades away (GAPS B18): the file to show once the crossfade's picture of it is taken
    /// (None inside = nothing left: the welcome screen).
    pending_go: Option<Option<usize>>,
    /// Fade between files (phase 5): the running crossfade ends then (a click during it switches at once, under it).
    xfade_until: f64,
    /// The animated GIF on screen: (file, job id, frames (id, ms), frame shown, when the next one is due).
    gif: Option<(PathBuf, u32, Vec<(u32, u32)>, usize, f64)>,
    /// The player of the video or song on screen (viewer_video.rs).
    vid: Vid,
    /// Settings' pages, search, look editor and colour picker (viewer_settings.rs).
    set: SetState,
    /// "All files" (the grid) and the thumbnail strip (viewer_grid.rs).
    grid: GridUi,
    /// Practising the saved words (viewer_practice.rs).
    prac: Option<practice_ui::Practice>,
    /// Which keys each action has (keys.rs; Settings > Keyboard).
    keys: crate::keys::KeyMap,
    /// Shuffle is on: the folder's own order (`files` is then the shuffled one).
    sorted: Option<Vec<Entry>>,
    /// The right button went down on the picture (the right-click menu opens only then).
    rdown_on_stage: bool,
    /// The edit mode over the picture (viewer_edit.rs): bars are dragged, buttons moved in and out.
    edit: Option<edit::EditMode>,
    edit_hist: edit::EditHistory,
    /// The look a new Custom look starts from (Settings > Custom look).
    new_base: LookId,
    /// The editor (phase 4b, viewer_editor.rs): the save job running, its card, the trim bar, crop.
    ed: editor::Ed,
    /// Subtitles and captions (phase 4c, viewer_captions.rs).
    cap: captions::Caps,
    subplay: subplay::SubPlay,
    peek: peek::Peek,
    media: crate::media_popup::Popup,
    /// The subtitle editor's pane while it is open (phase 4c, viewer_subedit.rs).
    sub_ed: Option<subedit::SubEdit>,
    /// Clickable words in the subtitles, the word card and My words (viewer_words.rs).
    words: words_ui::WordsUi,
    /// A file being swapped for its edited copy (Replace original / crop Save): the folder is not listed again
    /// until it is done.
    replacing: Option<PathBuf>,
    /// Change cover (MP3): the song's copy being made / swapped in; how the last one ended (tests).
    cover: Option<cover_save::CoverSave>,
    /// "Make a playable copy" running; how the last one ended (tests); the card's button.
    fix: Option<fix_ui::FixJob>,
    fix_last: Option<String>,
    failed_fix: Option<Id>,
    cover_last: Option<String>,
    pub test: Option<crate::vtest::VTest>,
}

fn monitor_px(hwnd: HWND) -> (u32, u32) {
    let r = crate::screens::of_window(hwnd).full;
    (((r.right - r.left).max(640)) as u32, ((r.bottom - r.top).max(480)) as u32)
}

/// A kept place as the text that `boundsAt` / `miniAt` belong to: they count only while the place 1.x also reads
/// still says the same.
pub fn place_key(b: (f64, f64, f64, f64)) -> String {
    format!("{:.0} {:.0} {:.0} {:.0}", b.0, b.1, b.2, b.3)
}

fn human_size(b: u64) -> String {
    fvlang::fmt::size(b)
}

/// A file's date and time, the language's own way ("Dec 4, 2026, 2:05 PM"; until 4d "2026-12-04 14:05").
fn date_text(t: std::time::SystemTime) -> String {
    let s = fvlang::fmt::Civil::local(t).map(fvlang::fmt::date_time).unwrap_or_default();
    // (where it takes two lines the time goes to the second, nothing else: Russian's "г., 0:06" stood there)
    match s.rsplit_once(' ') {
        Some((day, time)) => format!("{} {time}", day.replace(' ', "\u{A0}")),
        None => s,
    }
}

impl Viewer {
    pub fn new(ui: &mut Ui, hwnd: HWND, s: Settings, s_time: Option<std::time::SystemTime>) -> Viewer {
        let root = ui.root;
        let stage = ui.add(
            root,
            Kind::Image { id: 0, w: 0.0, h: 0.0, opacity: Anim::new(1.0), zoom: Anim::new(1.0), px: Anim::new(0.0), py: Anim::new(0.0), rot: Anim::new(0.0), max_fit: f32::INFINITY },
            Style::leaf().fill(),
        );
        ui.set_name(stage, fvlang::t("name.picture"), "");
        ui.stage = Some(stage);
        // the empty top edge drags the window (the bars float over it)
        let drag_strip = ui.add(root, Kind::Panel { fill: Fill::None, radius: 0.0, edge: false, shadow: false }, Style::leaf().h(Size::Px(56.0)).abs(Align::Stretch, Align::Start, 0.0, 0.0));
        ui.nm(drag_strip).drag = true;
        let mut v = Viewer {
            hwnd: hwnd.0 as isize,
            s,
            s_time,
            folder: None,
            files: Vec::new(),
            cur: None,
            shown: None,
            slots: HashMap::new(),
            rotations: HashMap::new(),
            listed: Arc::new(Mutex::new(None)),
            listing: false,
            list_want: None,
            watch: None,
            watch_due: None,
            next_when_listed: false,
            relisted: Arc::new(Mutex::new(None)),
            t_relist_threads: None,
            max_px: monitor_px(hwnd),
            stage,
            drag_strip,
            ch: Chrome::default(),
            info_pane: 0,
            info_scroll: 0,
            info_rows: Vec::new(),
            info_boxes: Vec::new(),
            info_folder_row: usize::MAX,
            feel: Default::default(),
            drop_ring: None,
            info_open: false,
            welcome: None,
            beta_card: None,
            failed_card: None,
            failed_texts: None,
            failed_btn: None,
            failed_store: None,
            failed_store_hevc: false,
            recent_btns: Vec::new(),
            recent_thumbs: Vec::new(),
            recent_clear: None,
            welcome_tight: false,
            welcome_h: 0.0,
            welcome_for: (0.0, 0.0),
            welcome_need_w: 392.0,
            welcome_list: Vec::new(),
            recent_menu_for: None,
            empty_folder: None,
            glass_save_due: None,
            settings_page: None,
            settings_scroll: None,
            settings_was_stacked: false,
            dialog: None,
            undo_del: None,
            del_paused: false,
            bars_shown: true,
            last_activity: anim::now(),
            wheel_own: None,
            skip_acc: (0.0, 0.0),
            trim_at: Some(anim::now() + 8.0),
            mem_at: None,
            slide: None,
            minimized: false,
            slide_full: false,
            fullscreen: false,
            pan_from: None,
            pan_trail: Vec::new(),
            t_throw: 0.0,
            asked_at: 0.0,
            switch_ms: Vec::new(),
            asleep: false,
            inactive_since: None,
            trimmed: false,
            sleep_thumb: None,
            wake_at: None,
            turn_save: None,
            job_noted: false,
            welcome_dirs: Vec::new(),
            step_due: None,
            job_wait_said: false,
            photo_turn: None,
            turn_waiting: Vec::new(),
            turn_now: false,
            settings_not_saved: 0,
            failed_probe: None,
            probed: None,
            sound_probe: None,
            turn_reload: None,
            pending: None,
            fade_done: None,
            pending_go: None,
            xfade_until: 0.0,
            gif: None,
            vid: Vid { speed: 1.0, ..Default::default() },
            set: SetState::default(),
            grid: GridUi::default(),
            prac: None,
            keys: crate::keys::KeyMap { keys: Vec::new() },
            sorted: None,
            rdown_on_stage: false,
            edit: None,
            edit_hist: Default::default(),
            new_base: LookId::Halo,
            ed: Default::default(),
            subplay: Default::default(),
            peek: Default::default(),
            media: Default::default(),
            cap: Default::default(),
            sub_ed: None,
            words: Default::default(),
            replacing: None,
            cover: None,
            fix: None,
            fix_last: None,
            failed_fix: None,
            cover_last: None,
            test: None,
        };
        v.load_keys();
        ui.tips_on = v.s.tips;
        v.build_chrome(ui);
        v.build_info(ui);
        // an OLE drop target (the outline while a file is dragged over); the old way if OLE says no
        if !crate::droptarget::register(hwnd) {
            unsafe {
                DragAcceptFiles(hwnd, true);
            }
        }
        v
    }

    // ------------------------------------------------------------------ chrome

    fn reg(&mut self, id: Id, a: A) -> Id {
        self.ch.acts.insert(id, a);
        id
    }
    fn ibtn(&mut self, ui: &mut Ui, parent: Id, icon: char, name: &str, tip: &str, a: A) -> Id {
        let b = ui.add(parent, Kind::Button { label: String::new(), icon: Some(icon), look: BtnLook::Subtle, toggle: None, on: Anim::new(0.0) }, Style::leaf());
        ui.set_name(b, name, tip);
        self.reg(b, a)
    }
    fn sized(&mut self, ui: &mut Ui, parent: Id, icon: char, name: &str, tip: &str, a: A, d: f32) -> Id {
        let b = self.ibtn(ui, parent, icon, name, tip, a);
        ui.nm(b).style = Style::leaf().w(Size::Px(d)).h(Size::Px(d));
        b
    }
    fn caption(&mut self, ui: &mut Ui, parent: Id, icon: char, name: &str, close: bool, a: A, w: f32) -> Id {
        let look = if close { BtnLook::CaptionClose } else { BtnLook::Caption };
        let b = ui.add(parent, Kind::Button { label: String::new(), icon: Some(icon), look, toggle: None, on: Anim::new(0.0) }, Style::leaf().h(Size::Fill(1.0)).w(Size::Px(w)));
        ui.set_name(b, name, name);
        self.reg(b, a)
    }
    fn divider(ui: &mut Ui, parent: Id, h: f32) -> Id {
        ui.add(parent, Kind::Panel { fill: Fill::Divider, radius: 0.0, edge: false, shadow: false }, Style::leaf().w(Size::Px(1.0)).h(Size::Px(h)).pad(0.0, 0.0, 0.0, 0.0))
    }
    fn spacer(ui: &mut Ui, parent: Id) -> Id {
        let s = ui.add(parent, Kind::Spacer, Style::leaf().w(Size::Fill(1.0)).h(Size::Fill(1.0)));
        ui.nm(s).drag = true;
        s
    }
    fn label(ui: &mut Ui, parent: Id, text: &str, role: TextRole) -> Id {
        ui.add(parent, Kind::Label { text: text.into(), role, wrap: false }, Style::leaf())
    }
    fn layer(&mut self, ui: &mut Ui, id: Id, margin: f32, fades: bool) {
        ui.make_layer(id, margin);
        self.ch.roots.push(id);
        if fades {
            self.ch.fade.push(id);
        }
    }
    fn is_video(&self) -> bool {
        self.cur.as_ref().and_then(|p| files::media_of(p)).map(|m| m != Media::Photo).unwrap_or(false)
    }

    /// GAPS E9 (1.x Custom look "docked or floating bars"; Photos and Midnight dock theirs): with docked bars the
    /// picture lies BETWEEN the top bar and a photo's bottom bar, as in Windows' Photos app; floating bars (and full
    /// screen, the mini player) lie over a picture that fills the window.
    fn dock_stage(&mut self, ui: &mut Ui) {
        let docked = ui.theme.photo_bar_full && !ui.theme.bars_float && !self.fullscreen && !self.vid.mini;
        let bottom = docked && !self.is_av() && ui.alive(self.ch.bottom) && self.ch.bottom != ui.root;
        // the subtitle editor's pane: the picture moves left beside it (1.x: nothing is covered)
        let right = self.subed_inset();
        let st = if docked || right > 0.0 { Style::leaf().abs_edges(Align::Stretch, Align::Stretch, 0.0, if docked { 48.0 } else { 0.0 }, right, if bottom { 48.0 } else { 0.0 }) } else { Style::leaf().fill() };
        ui.nm(self.stage).style = st;
        ui.layout_dirty = true;
    }

    /// Builds the bars and buttons of the current look.
    fn build_chrome(&mut self, ui: &mut Ui) {
        ui.full = self.fullscreen;
        if self.ed.trim.is_some() || self.ed.crop.is_some() {
            self.ed.refit = true;
        }
        // the thumbnail strip's tiles and pictures move into the new bars (no flicker when a photo follows a video)
        self.strip_stash(ui);
        for id in std::mem::take(&mut self.ch.roots) {
            ui.remove(id);
        }
        self.pops_close(ui);
        self.ch = Chrome::default();
        self.vid.shown_text = Default::default();
        // every bar and pill from its list (viewer_bars.rs; phase 4a's bar editor changes the lists)
        self.build_bars(ui);
        self.subs_over_shade(ui);
        self.dock_stage(ui);
        // menus opening upward (the video bar's) stop under the top bar
        ui.no_toasts = self.vid.mini;
        ui.menu_top = if self.vid.mini { 8.0 } else { match ui.theme.layout { Layout::Islands => 62.0, Layout::Ink => 60.0, _ => 52.0 } };
        ui.wheel_skip = self.ch.vseek;
        self.sync_hidden(ui);
        self.update_texts(ui);
        self.video_update(ui, true);
        self.ab_band(ui);
        self.chapter_marks(ui);
        self.slide_buttons(ui);
        self.sync_video_ui(ui);
        self.sync_failed(ui);
        if !self.bars_shown {
            for &l in &self.ch.fade.clone() {
                ui.layer(l).opacity.set(0.0);
            }
        }
        if let (true, Some(a)) = (self.info_open, self.ch.next_arrow) {
            let sh = Self::arrow_shift(ui.w);
            ui.layer(a).dx.set(sh);
        }
        self.time_clicks(ui);
        self.fit_placed(ui);
    }

    fn build_info(&mut self, ui: &mut Ui) {
        let pane = ui.add(ui.root, Kind::Panel { fill: Fill::Pane, radius: ui.theme.r_card, edge: true, shadow: true }, Style::col().w(Size::Px(300.0)).pad(18.0, 16.0, 18.0, 16.0).gap(4.0).abs(Align::End, Align::Start, 14.0, 70.0));
        ui.set_name(pane, fvlang::t("info.title"), "");
        ui.make_layer(pane, 32.0);
        {
            let l = ui.layer(pane);
            l.opacity.set(0.0);
            l.dx.set(330.0);
        }
        Self::label(ui, pane, fvlang::t("info.title"), TextRole::Subtitle);
        ui.add(pane, Kind::Spacer, Style::leaf().h(Size::Px(8.0)));
        // the rows scroll when the window is too short for them (fit_info)
        let sc = ui.add(pane, Kind::Scroll(crate::ui::Scroller::new()), Style::col().w(Size::Fill(1.0)).gap(4.0));
        // label and value side by side: each pair reads as one row, and the pane stays short enough for small windows
        let mut rows = Vec::new();
        let mut boxes = Vec::new();
        // 2.0.0 (final check): the names' column is as wide as its longest name (86 fits English; Russian's
        // "Дата изменения", "Частота кадров"... ended in "..." at every window size), at most 132 of the pane's 264
        // (`--info-col-old` = before)
        // 23 Dec 2026: what people open it for comes first (the folder took the second place and up to four lines)
        let mut names = [fvlang::t("info.name"), fvlang::t("info.folder"), fvlang::t("info.type"), fvlang::t("info.size"), fvlang::t("info.dimensions"), fvlang::t("info.length"), fvlang::t("info.frameRate"), fvlang::t("info.videoFormat"), fvlang::t("info.modified"), fvlang::t("info.created"), fvlang::t("info.position")];
        self.info_folder_row = usize::MAX;
        if !util::flag("--info-move-old") {
            names = INFO_ORDER.map(|i| names[i]);
            self.info_folder_row = INFO_ORDER.iter().position(|&i| i == 1).unwrap_or(usize::MAX);
        }
        let mut name_w: f32 = 86.0;
        if !util::flag("--info-col-old") {
            let st = crate::ui::role_style(&ui.theme, TextRole::Secondary);
            for t in names {
                name_w = name_w.max(ui.text.layout(t, st, f32::INFINITY).w.ceil() + 8.0);
            }
            name_w = name_w.min(132.0);
        }
        // (Length, Frame rate and Video format only show for the files they are about: phase 5, 1.x 1.28's rows)
        for (n, what) in names.into_iter().enumerate() {
            let r = ui.add(sc, Kind::Spacer, Style::row().w(Size::Fill(1.0)).gap(10.0).align(Align::Start).pad(0.0, 0.0, 0.0, 8.0));
            boxes.push(r);
            ui.add(r, Kind::Label { text: what.into(), role: TextRole::Secondary, wrap: name_w >= 132.0 }, Style::leaf().w(Size::Px(name_w)));
            let v = ui.add(r, Kind::Label { text: "-".into(), role: TextRole::Body, wrap: n != self.info_folder_row }, Style::leaf().w(Size::Fill(1.0)));
            ui.set_name(v, what, if util::flag("--info-move-old") { "" } else { fvlang::t("info.clickCopies") });
            rows.push(v);
        }
        self.info_pane = pane;
        self.info_scroll = sc;
        self.info_rows = rows;
        self.info_boxes = boxes;
    }

    /// The Info pane never runs under the bottom bar, a floating video bar or the "Resumed at" card: when the window
    /// is too short for it, it stops 12 above them and its rows scroll.
    pub(super) fn fit_info(&mut self, ui: &mut Ui) {
        self.subed_fit(ui);
        let (pane, sc) = (self.info_pane, self.info_scroll);
        if pane == 0 || sc == 0 || !ui.alive(pane) || !ui.alive(sc) {
            return;
        }
        let bottom = self.info_bottom(ui);
        let room = (bottom - 12.0 - 70.0).max(180.0);
        let was = ui.n(pane).style.h;
        ui.nm(pane).style.h = Size::Auto;
        ui.nm(sc).style.h = Size::Auto;
        let (_, nh) = ui.measure(pane, 300.0, f32::INFINITY);
        let (ph, sh) = if nh > room { (Size::Px(room.floor()), Size::Fill(1.0)) } else { (Size::Auto, Size::Auto) };
        ui.nm(pane).style.h = ph;
        ui.nm(sc).style.h = sh;
        if was != ph {
            ui.layout_dirty = true;
            ui.changed(pane);
        }
    }

    fn toggle_info(&mut self, ui: &mut Ui, open: bool) {
        if self.info_open == open {
            return;
        }
        self.info_open = open;
        let mo = ui.theme.motion.clone();
        let l = ui.layer(self.info_pane);
        if open {
            l.opacity.to_comp(1.0, mo.ms(mo.normal), Curve::Out3);
            l.dx.to_comp(0.0, if mo.moves() { mo.slow } else { 0.0 }, Curve::Out3);
        } else {
            l.opacity.to_comp(0.0, mo.ms(mo.fast), Curve::Out3);
            l.dx.to_comp(330.0, if mo.moves() { mo.normal } else { 0.0 }, Curve::Out3);
        }
        if open {
            self.fit_info(ui);
            // (a video's frame rate and format are worked out once the pane is open: asked for now)
            self.update_texts(ui);
        }
        // the right arrow steps aside to the pane's left (it showed through the pane), and back
        if let Some(a) = self.ch.next_arrow.filter(|&a| ui.alive(a)) {
            let sh = Self::arrow_shift(ui.w);
            ui.layer(a).dx.to_comp(if open { sh } else { 0.0 }, if mo.moves() { mo.normal } else { 0.0 }, Curve::Out3);
        }
        // the subtitles step aside of the pane (and back)
        if self.has_subs() {
            if ui.layout_dirty {
                ui.layout();
            }
            self.subs_draw(ui);
        }
        let b = self.ch.info_btn;
        if let Kind::Button { toggle, on, .. } = &mut ui.nm(b).kind {
            *toggle = Some(open);
            on.to(if open { 1.0 } else { 0.0 }, mo.ms(mo.fast), Curve::Out3);
        }
        ui.changed(b);
        ui.a11y_dirty = true;
    }

    /// The welcome screen (1.x 1.27.0, Welcome.cs): "Open a photo, video or song", "Drag a file or folder here, or
    /// press <the Open key>.", "Open a file" with Settings beside it, and up to 5 recent files and folders (a 40 px
    /// thumbnail from Windows' cache or a type icon, the name, the folder), "Clear recent" beside the heading; a
    /// right-click on a row: Remove from Recent / Clear recent; refilled when the window becomes active.
    /// (Until 1 Dec 2026: other text, no Settings button, 8 recents with a generic icon, no clear / remove.)
    /// "Make FastViewer my default viewer" comes with phase 4d's default-app registration.
    fn show_welcome(&mut self, c: &mut Ctx, on: bool) {
        if on == self.welcome.is_some() {
            return;
        }
        let empty_folder = self.empty_folder.clone();
        let ui = &mut *c.ui;
        if let Some(w) = self.welcome.take() {
            ui.remove(w);
            self.ch.acts.retain(|id, _| ui.alive(*id));
            self.recent_btns.clear();
            self.recent_clear = None;
            for (id, _) in std::mem::take(&mut self.recent_thumbs) {
                crate::thumbs::release(id, &c.gfx.tx);
            }
            self.sync_hidden(ui);
            return;
        }
        // 2.0.0 (final check): the welcome screen fits a small window: nothing wider than the window (the words take
        // two lines, the rows get narrower) and only as many recent rows as its height holds (in a 400 x 300 window
        // the rows ran out of it above and below, and Russian's words were cut). `--welcome-fit-old` = before.
        let fit = !util::flag("--welcome-fit-old");
        let mut any_wide = false;
        let mut need_w = 392.0f32;
        let cw = if fit { (ui.w - 32.0).clamp(200.0, 360.0) } else { 360.0 };
        let card = ui.add(ui.root, Kind::Panel { fill: Fill::None, radius: 0.0, edge: false, shadow: false }, Style::col().gap(10.0).align(Align::Center).max_w(if fit { (ui.w - 16.0).max(200.0) } else { f32::INFINITY }).abs(Align::Center, Align::Center, 0.0, 0.0));
        ui.set_name(card, fvlang::t("welcome.name"), "");
        ui.make_layer(card, 0.0);
        let key = self.keyt("open");
        if let Some(f) = &empty_folder {
            ui.add(card, Kind::Label { text: I_FOLDER.to_string(), role: TextRole::BigIcon, wrap: false }, Style::leaf());
            Self::label(ui, card, fvlang::t("welcome.empty"), TextRole::Title);
            Self::label(ui, card, &short_folder(&f.display().to_string(), 70), TextRole::Secondary);
        } else {
            let how = if key.is_empty() { fvlang::t("welcome.hint").to_string() } else { fvlang::tf("welcome.hintKey", &[("key", &key.to_string())]) };
            for (text, role) in [(fvlang::t("welcome.title").to_string(), TextRole::Title), (how, TextRole::Secondary)] {
                // (two lines only when one doesn't fit: a wrapped label is as wide as its room)
                let st = crate::ui::role_style(&ui.theme, role);
                let tw = ui.text.layout(&text, st, f32::INFINITY).w;
                need_w = need_w.max(tw + 24.0);
                let wide = fit && tw > ui.w - 24.0;
                any_wide |= wide;
                let l = ui.add(card, Kind::Label { text, role, wrap: wide }, Style::leaf());
                if wide {
                    ui.nm(l).style.w = Size::Px((ui.w - 24.0).max(200.0));
                }
            }
        }
        ui.add(card, Kind::Spacer, Style::leaf().h(Size::Px(8.0)));
        let row = ui.add(card, Kind::Spacer, Style::row().gap(8.0).align(Align::Center));
        let b = ui.add(row, Kind::Button { label: fvlang::t("welcome.openFile").into(), icon: None, look: BtnLook::Accent, toggle: None, on: Anim::new(0.0) }, Style::leaf().w(Size::Px(160.0)).h(Size::Px(36.0)));
        ui.set_name(b, fvlang::t("welcome.openFile"), &self.tipk(fvlang::t("welcome.openFile"), "open"));
        self.reg(b, A::Open);
        let sb = ui.add(row, Kind::Button { label: fvlang::t("set.title").into(), icon: Some(I_SETTINGS), look: BtnLook::Standard, toggle: None, on: Anim::new(0.0) }, Style::leaf().h(Size::Px(36.0)));
        ui.set_name(sb, fvlang::t("set.title"), &self.tipk(fvlang::t("set.title"), "settings"));
        self.reg(sb, A::Settings);
        // 1.x: "Make FastViewer my default viewer" while it isn't (known from a look on a worker thread)
        if empty_folder.is_none() && self.offer_default() {
            let db = ui.add(card, Kind::Button { label: fvlang::t("def.makeDefault").into(), icon: Some('\u{E8A7}'), look: BtnLook::Subtle, toggle: None, on: Anim::new(0.0) }, Style::leaf().h(Size::Px(32.0)));
            ui.set_name(db, fvlang::t("def.makeDefault"), fvlang::t("def.makeDefaultTip"));
            self.reg(db, A::MakeDefault);
            // (too long for the window with its icon: without it)
            if fit && ui.measure(db, f32::INFINITY, 32.0).0 > ui.w - 16.0 {
                if let Kind::Button { icon, .. } = &mut ui.nm(db).kind {
                    *icon = None;
                }
            }
        }
        // recent files and folders (1.x's recent.txt list), the ones that still exist
        self.recent_btns.clear();
        let list = if empty_folder.is_some() { Vec::new() } else { Self::recent_list(self.hwnd) };
        self.welcome_list = list.clone();
        self.welcome_dirs = list.iter().map(|p| files::is_folder(p)).collect();
        self.recent_clear = None;
        let mut head_parts = None;
        if !list.is_empty() {
            ui.add(card, Kind::Spacer, Style::leaf().h(Size::Px(4.0)));
            let gap = ui.add(card, Kind::Spacer, Style::leaf().h(Size::Px(0.0)));
            let head = ui.add(card, Kind::Spacer, Style::row().w(Size::Px(cw)).align(Align::Center));
            head_parts = Some((gap, head));
            let h = Self::label(ui, head, fvlang::t("welcome.recent"), TextRole::Strong);
            ui.nm(h).style.w = Size::Fill(1.0);
            let cb = ui.add(head, Kind::Button { label: fvlang::t("menu.clearRecent").into(), icon: None, look: BtnLook::Subtle, toggle: None, on: Anim::new(0.0) }, Style::leaf().h(Size::Px(28.0)));
            ui.set_name(cb, fvlang::t("menu.clearRecent"), "");
            self.recent_clear = Some(cb);
            for p in list {
                let folder = files::is_folder(&p);
                let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.display().to_string());
                // the folder: its end is what tells it apart, so a long one loses its start ("...\tests\mixed")
                let place = p.parent().map(|d| short_folder(&d.display().to_string(), 34)).unwrap_or_default();
                let rb = ui.add(card, Kind::Button { label: String::new(), icon: None, look: BtnLook::Subtle, toggle: None, on: Anim::new(0.0) }, Style::row().w(Size::Px(cw)).h(Size::Px(52.0)).pad(6.0, 6.0, 10.0, 6.0).gap(12.0).align(Align::Center));
                ui.set_name(rb, &name, &p.display().to_string());
                // the thumbnail: a type icon on a tile until Windows' thumbnail is there
                let tile = ui.add(rb, Kind::Panel { fill: Fill::Surface, radius: 6.0, edge: false, shadow: false }, Style::stack().w(Size::Px(40.0)).h(Size::Px(40.0)).align(Align::Center).justify(Align::Center));
                let icon = if folder { I_FOLDER } else { match files::media_of(&p) { Some(Media::Video) => '\u{E714}', Some(Media::Music) => '\u{E8D6}', _ => I_PICTURE } };
                ui.add(tile, Kind::Label { text: icon.to_string(), role: TextRole::RowIcon, wrap: false }, Style::leaf());
                let img = ui.add(tile, Kind::Image { id: 0, w: 0.0, h: 0.0, opacity: Anim::new(1.0), zoom: Anim::new(1.0), px: Anim::new(0.0), py: Anim::new(0.0), rot: Anim::new(0.0), max_fit: f32::INFINITY }, Style::leaf().w(Size::Px(40.0)).h(Size::Px(40.0)).abs(Align::Start, Align::Start, 0.0, 0.0));
                if self.test.is_none() || util::flag("--welcome-thumbs") {
                    let id = crate::thumbs::request(&p, 80, 0, self.hwnd, &c.gfx.tx);
                    self.recent_thumbs.push((id, img));
                }
                let col = ui.add(rb, Kind::Spacer, Style::col().w(Size::Fill(1.0)).gap(1.0));
                let n = ui.add(col, Kind::Label { text: name.clone(), role: TextRole::Body, wrap: false }, Style::leaf().w(Size::Fill(1.0)));
                let _ = n;
                ui.add(col, Kind::Label { text: place, role: TextRole::Caption2, wrap: false }, Style::leaf().w(Size::Fill(1.0)));
                self.recent_btns.push((rb, p));
            }
        }
        // only as many recent rows as the window's height holds (the heading goes with the last of them)
        let room = ui.h - 2.0 * ui.menu_top.max(40.0);
        let full = ui.measure(card, ui.w, f32::INFINITY).1;
        let mut dropped = false;
        while fit && !self.recent_btns.is_empty() && ui.measure(card, ui.w, f32::INFINITY).1 > room {
            let (rb, _) = self.recent_btns.pop().unwrap();
            ui.remove(rb);
            dropped = true;
            if self.recent_btns.is_empty() {
                if let Some((g, h)) = head_parts.take() {
                    ui.remove(g);
                    ui.remove(h);
                    self.recent_clear = None;
                }
            }
        }
        if dropped {
            let gone: Vec<u32> = self.recent_thumbs.iter().filter(|(_, img)| !ui.alive(*img)).map(|(id, _)| *id).collect();
            self.recent_thumbs.retain(|(_, img)| ui.alive(*img));
            for id in gone {
                crate::thumbs::release(id, &c.gfx.tx);
            }
        }
        self.welcome_tight = fit && (dropped || cw < 360.0 || any_wide);
        self.welcome_need_w = need_w;
        self.welcome_h = full;
        self.welcome_for = (ui.w, ui.h);
        self.welcome = Some(card);
        self.sync_hidden(ui);
    }

    pub fn t_recent_rows(&self) -> Vec<String> {
        self.recent_btns.iter().map(|(_, p)| p.display().to_string()).collect()
    }
    pub fn t_recent_thumbs(&self, ui: &Ui) -> usize {
        self.recent_thumbs.iter().filter(|(_, img)| ui.alive(*img) && matches!(ui.n(*img).kind, Kind::Image { id, .. } if id != 0)).count()
    }
    pub fn t_recent_context(&mut self, c: &mut Ctx, row: usize) -> String {
        let Some(&(id, _)) = self.recent_btns.get(row) else { return String::new() };
        let r = c.ui.n(id).rect;
        self.recent_context(c, id, r.cx(), r.cy());
        self.t_open_menu_rows(c.ui).join(" | ")
    }
    pub fn t_menu_pick(&mut self, c: &mut Ctx, item: u32) {
        c.ui.close_menu();
        self.recent_pick(c, item);
    }
    pub fn t_recent_clear(&mut self, c: &mut Ctx) {
        self.recent_pick(c, menus::M_RECENT_CLEAR);
    }

    /// A folder with nothing to show: the empty screen with its message (its folder stays watched).
    fn show_empty_folder(&mut self, c: &mut Ctx, folder: PathBuf) {
        self.empty(c);
        self.empty_folder = Some(folder);
        self.rebuild_welcome(c);
    }

    /// Up to 5 recent files and folders that still exist (1.x: 5).
    fn recent_list(hwnd: isize) -> Vec<PathBuf> {
        files::recent().into_iter().map(PathBuf::from).filter(|p| files::there(p, hwnd)).take(5).collect()
    }

    /// The window became active: the welcome screen's list again, if it changed (1.x: re-filled on Activated).
    pub(super) fn refill_welcome(&mut self, c: &mut Ctx) {
        if self.welcome.is_none() {
            return;
        }
        let now = Self::recent_list(self.hwnd);
        // (against the list the card was made from: in a small window not every row is shown, and comparing with
        // the shown rows built the card again every time the window became active)
        if now != self.welcome_list || now.iter().map(|p| files::is_folder(p)).ne(self.welcome_dirs.iter().copied()) {
            self.rebuild_welcome(c);
        }
    }

    /// The welcome screen made again (another list, Clear recent, an emptied folder): the new card is built while
    /// the old one is still there, then the old one goes. (Removed first and added in the same frame, the new card
    /// took the old one's place in the drawing and went with it: the screen was empty after Clear recent.)
    /// The welcome screen is fitted to a small window: built again when the window's size changed since (not
    /// under an open Settings: when that closes).
    pub(super) fn welcome_refit(&mut self, c: &mut Ctx) {
        if self.welcome.is_none() || self.settings_page.is_some() || util::flag("--welcome-fit-old") || self.welcome_for == (c.ui.w, c.ui.h) {
            return;
        }
        if self.welcome_tight || c.ui.w < self.welcome_need_w || c.ui.h < self.welcome_h + 2.0 * c.ui.menu_top.max(40.0) {
            self.rebuild_welcome(c);
        }
        self.welcome_for = (c.ui.w, c.ui.h);
    }

    fn rebuild_welcome(&mut self, c: &mut Ctx) {
        let old = self.welcome.take();
        let old_thumbs = std::mem::take(&mut self.recent_thumbs);
        if (self.files.is_empty() && self.cur.is_none()) || self.empty_folder.is_some() {
            self.show_welcome(c, true);
        }
        if let Some(w) = old {
            c.ui.remove(w);
            // 2.0.0 (final check): its buttons' actions go with it. They stayed listed under their node numbers;
            // the next thing built (Settings) got those numbers, and its Done button was then treated as the old
            // welcome screen's button (hidden: Settings could not be closed with the mouse).
            let ui = &*c.ui;
            self.ch.acts.retain(|id, _| ui.alive(*id));
        }
        for (id, _) in old_thumbs {
            crate::thumbs::release(id, &c.gfx.tx);
        }
        self.sync_hidden(c.ui);
    }

    /// A welcome screen thumbnail arrived: true if it was one.
    pub(super) fn recent_thumb(&mut self, ui: &mut Ui, d: &crate::thumbs::Done) -> bool {
        let Some(&(_, img)) = self.recent_thumbs.iter().find(|(id, _)| *id == d.id) else { return false };
        if d.ok && ui.alive(img) {
            if let Kind::Image { id, w, h, .. } = &mut ui.nm(img).kind {
                *id = d.id;
                *w = d.w as f32;
                *h = d.h as f32;
            }
            ui.changed(img);
        }
        true
    }

    /// Right-click on a recent row: Remove from Recent / Clear recent. True if it was one.
    fn recent_context(&mut self, c: &mut Ctx, id: Id, x: f32, y: f32) -> bool {
        let Some((_, p)) = self.recent_btns.iter().find(|(b, _)| *b == id).cloned() else { return false };
        self.recent_menu_for = Some(p);
        let items = vec![MenuItem::item(menus::M_RECENT_REMOVE, Some('\u{E738}'), fvlang::t("menu.removeRecent"), ""), MenuItem::item(menus::M_RECENT_CLEAR, Some('\u{E74D}'), fvlang::t("menu.clearRecent"), "")];
        c.ui.open_context(id, x, y, items, false);
        true
    }

    fn recent_pick(&mut self, c: &mut Ctx, item: u32) -> bool {
        match item {
            menus::M_RECENT_REMOVE => {
                if let Some(p) = self.recent_menu_for.take() {
                    files::forget_recent(&p);
                }
            }
            menus::M_RECENT_CLEAR => files::clear_recent(),
            _ => return false,
        }
        self.rebuild_welcome(c);
        true
    }

    // ------------------------------------------------------------------ texts

    fn cur_index(&self) -> Option<usize> {
        let c = self.cur.as_ref()?;
        self.files.iter().position(|e| &e.path == c)
    }

    fn facts_text(&self) -> String {
        let Some(p) = &self.cur else { return String::new() };
        let ext = p.extension().map(|e| e.to_string_lossy().to_uppercase()).unwrap_or_default();
        let size = self.files.iter().find(|e| &e.path == p).map(|e| human_size(e.size)).unwrap_or_default();
        match self.slots.get(p) {
            Some(s) if s.ready && s.media == Media::Photo => fvlang::tf("info.detailsPhoto", &[("type", &ext.to_string()), ("w", &s.full.0.to_string()), ("h", &s.full.1.to_string()), ("size", &size.to_string())]),
            Some(s) if s.ready && s.media == Media::Video && s.fps > 0.0 => fvlang::tf("info.detailsVideo", &[("ext", &ext.to_string()), ("w", &s.full.0.to_string()), ("h", &s.full.1.to_string()), ("fps", &crate::vinfo::rate_short(crate::vinfo::get(p).as_ref(), s.fps, util::flag("--fps-line-old"))), ("size", &size.to_string())]),
            Some(s) if s.media != Media::Photo => fvlang::tf("info.detailsOther", &[("type", &ext.to_string()), ("size", &size.to_string())]),
            _ => fvlang::tf("info.detailsOther", &[("type", &ext.to_string()), ("size", &size.to_string())]),
        }
    }

    /// Title, facts, counter, progress, zoom label and the info pane for the current file.
    fn update_texts(&mut self, ui: &mut Ui) {
        let name = self.cur.as_ref().map(|p| files::name(p)).unwrap_or_default();
        ui.set_text(self.ch.title, &name);
        // (its whole name as a tip when it is cut short: ui.rs label_cut)
        if ui.alive(self.ch.title) && matches!(ui.n(self.ch.title).kind, Kind::Label { .. }) {
            ui.nm(self.ch.title).tip = name.clone();
        }
        let facts = self.facts_text();
        if let Some(f) = self.ch.facts {
            ui.set_text(f, &facts);
        }
        let n = self.files.len();
        let i = self.cur_index();
        let av = self.is_av();
        if let Some((num, rest)) = self.ch.counter.filter(|_| !av) {
            match i {
                Some(i) if n > 0 => {
                    ui.set_text(num, &format!("{}", i + 1));
                    ui.set_text(rest, &fvlang::tf("video.timeCounter", &[("length", &n.to_string())]));
                }
                _ => {
                    ui.set_text(num, "");
                    ui.set_text(rest, "");
                }
            }
        }
        if let Some(pr) = self.ch.progress.filter(|_| !av) {
            if let Kind::Progress { segments, .. } = &mut ui.nm(pr).kind {
                *segments = n.max(1) as u32;
            }
            ui.set_progress(pr, Some(i.unwrap_or(0) as f32));
            ui.show(pr, n > 1 && !self.chrome_hidden());
            ui.set_name(pr, &fvlang::tf("info.fileOf", &[("i", &(i.map(|i| i + 1).unwrap_or(0)).to_string()), ("n", &n.to_string())]), "");
        }
        self.update_zoom_label(ui);
        // info pane
        if let Some(p) = self.cur.clone() {
            let e = self.files.iter().find(|e| e.path == p).cloned();
            let slot = self.slots.get(&p).filter(|s| s.ready);
            let media = files::media_of(&p);
            let dims = slot.filter(|s| s.media != Media::Music && s.full.0 > 0).map(|s| fvlang::tf("info.dims", &[("w", &s.full.0.to_string()), ("h", &s.full.1.to_string())]).to_string());
            // the length of a video or a song (a song's from its player: songs have no picture slot facts)
            let secs = slot.map(|s| s.secs).filter(|&x| x > 0.0).or_else(|| {
                (matches!(media, Some(Media::Video) | Some(Media::Music)) && self.vid.file.as_ref() == Some(&p)).then(|| self.vid.player.as_ref().map(|pl| pl.duration())).flatten().filter(|&d| d > 0.0)
            });
            let (mut rate, mut format) = (None, None);
            if media == Some(Media::Video) && self.info_open {
                let facts = crate::vinfo::get(&p);
                if facts.is_none() {
                    crate::vinfo::ask(&p, self.hwnd as isize);
                }
                rate = crate::vinfo::rate_text(facts.as_ref(), slot.map(|s| s.fps).unwrap_or(0.0));
                format = facts.map(|f| f.format).filter(|f| !f.is_empty());
            }
            let vals: [Option<String>; 11] = [
                Some(files::breakable(&name)),
                // a line may break after each "\" (zero-width space): a long folder never runs out of the pane
                Some(p.parent().map(|d| d.display().to_string().replace('\\', "\\\u{200B}")).unwrap_or_default()),
                Some(p.extension().map(|e| e.to_string_lossy().to_uppercase()).unwrap_or_default()),
                Some(e.as_ref().map(|e| if e.size < 1000 { human_size(e.size) } else { fvlang::tf("info.sizeAndBytes", &[("size", &(human_size(e.size)).to_string()), ("bytes", &fvlang::tn("unit.bytes", e.size as i64, &[]))]) }).unwrap_or("-".into())),
                // a song has no picture size: the row goes (it said "-")
                if media == Some(Media::Music) { None } else { Some(dims.unwrap_or("-".into())) },
                secs.map(|s| video::clock_text(s).to_string()),
                rate,
                format,
                Some(e.as_ref().map(|e| date_text(e.modified)).unwrap_or("-".into())),
                Some(e.as_ref().filter(|e| e.created > std::time::UNIX_EPOCH).map(|e| date_text(e.created)).unwrap_or("-".into())),
                Some(i.map(|i| fvlang::tf("info.of", &[("i", &(i + 1).to_string()), ("n", &n.to_string())])).unwrap_or("-".into())),
            ];
            let mut vals: Vec<Option<String>> = vals.into();
            if self.info_folder_row != usize::MAX {
                vals = INFO_ORDER.iter().map(|&i| vals[i].clone()).collect();
                // the folder on one line, whole names from its end (its tip says all of it)
                let whole = p.parent().map(|d| d.display().to_string()).unwrap_or_default();
                if let Some(&v) = self.info_rows.get(self.info_folder_row) {
                    let st = crate::ui::role_style(&ui.theme, TextRole::Body);
                    let w = 264.0 - 10.0 - ui.n(self.info_boxes[self.info_folder_row]).children.first().map(|&l| if let Size::Px(w) = ui.n(l).style.w { w } else { 86.0 }).unwrap_or(86.0);
                    let mut max = 40;
                    let mut s = short_folder(&whole, max);
                    while max > 8 && ui.text.layout(&s, st, f32::INFINITY).w > w {
                        max -= 2;
                        s = short_folder(&whole, max);
                    }
                    vals[self.info_folder_row] = Some(s);
                    let tip = format!("{whole}  \u{2022}  {}", fvlang::t("info.clickShows"));
                    if ui.n(v).tip != tip {
                        ui.set_name(v, fvlang::t("info.folder"), &tip);
                    }
                }
            }
            for ((id, bx), v) in self.info_rows.clone().into_iter().zip(self.info_boxes.clone()).zip(vals) {
                let want = v.is_some();
                if ui.alive(bx) && ui.n(bx).shown != want {
                    ui.show(bx, want);
                    ui.layout_dirty = true;
                }
                ui.set_text(id, &v.unwrap_or_default());
            }
            self.fit_info(ui);
        }
    }

    fn fit_scale(&self, ui: &Ui) -> f32 {
        if let Kind::Image { w, h, rot, max_fit, .. } = &ui.n(self.stage).kind {
            if *w > 0.0 {
                return crate::paint::image_scale(ui.n(self.stage).rect, *w, *h, rot.target(), *max_fit).0;
            }
        }
        1.0
    }

    fn zoom(&self, ui: &Ui) -> f32 {
        if let Kind::Image { zoom, .. } = &ui.n(self.stage).kind { zoom.target() } else { 1.0 }
    }

    fn update_zoom_label(&mut self, ui: &mut Ui) {
        let pct = self.fit_scale(ui) * self.zoom(ui) * ui.scale * 100.0;
        if let Some(l) = self.ch.zoom_pct.filter(|&l| ui.alive(l)) {
            // (a file that can't be shown has no zoom: the box is empty)
            ui.set_text(l, &if self.failed_card.is_some() { String::new() } else { fvlang::fmt::percent(pct.round() as f64) });
        }
        if let Some(sl) = self.ch.zoom_slider {
            // slider: log scale from fit (0) to 20x fit (100)
            let v = (self.zoom(ui).ln() / 20f32.ln() * 100.0).clamp(0.0, 100.0);
            ui.set_value(sl, v, false);
        }
    }

    // ------------------------------------------------------------------ opening and switching

    /// No file: the welcome screen.
    pub fn open_none(&mut self, c: &mut Ctx) {
        self.empty(c);
    }

    /// Opens a file (its folder is listed in the background) or a folder (its first file).
    pub fn open(&mut self, c: &mut Ctx, path: &Path) {
        // (practising stops for a file opened from outside or dropped here; its answers are saved)
        if self.practice_open() {
            self.close_practice(c);
        }
        // a switch waiting for its crossfade picture is dropped: this file was asked for after it (READINESS S3)
        if !util::flag("--pending-go-old") {
            self.pending_go = None;
        }
        if path.extension().map(|e| e.eq_ignore_ascii_case("fvlook")).unwrap_or(false) {
            return self.import_look(c, path);
        }
        let path = files::own_path(path);
        if path.exists() {
            files::remember_recent(&path);
            if let Some(d) = if path.is_dir() { Some(path.clone()) } else { path.parent().map(Path::to_path_buf) } {
                files::sweep_leftovers(d);
            }
        }
        if path.is_dir() {
            // (a list still being made of the folder before is not this one's: second code review, J9)
            self.list_want = Some(path.clone());
            self.listing = false;
            self.next_when_listed = false;
            let (list, used) = files::list(&path, self.s.show, self.s.order);
            util::log(&format!("open folder {} ({} files, {used})", path.display(), list.len()));
            self.set_folder(c, path.clone(), list);
            if let Some(f) = self.files.first().map(|e| e.path.clone()) {
                self.go_path(c, f);
            } else {
                // nothing to show here: the old picture goes and the window says so (until 1 Dec 2026 the old
                // picture stayed); the folder is watched, a file that arrives is shown
                self.show_empty_folder(c, path.clone());
            }
            return;
        }
        let folder = path.parent().map(|p| p.to_path_buf());
        let meta = std::fs::metadata(&path).ok();
        // the file first (decode starts now), the folder's listing follows
        self.files = vec![Entry {
            path: path.clone(),
            modified: meta.as_ref().and_then(|m| m.modified().ok()).unwrap_or(std::time::UNIX_EPOCH),
            created: std::time::UNIX_EPOCH,
            size: meta.map(|m| m.len()).unwrap_or(0),
        }];
        self.go_path(c, path.clone());
        if let Some(f) = folder {
            self.list_async(c, f);
        }
    }

    fn list_async(&mut self, c: &mut Ctx, folder: PathBuf) {
        self.listing = true;
        self.list_want = Some(folder.clone());
        let out = self.listed.clone();
        let (show, order) = (self.s.show, self.s.order);
        let hwnd = c.hwnd.0 as isize;
        std::thread::Builder::new()
            .name("list".into())
            .spawn(move || {
                unsafe {
                    let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
                }
                let (v, used) = files::list(&folder, show, order);
                *out.lock().unwrap() = Some((folder, v, used));
                unsafe {
                    let _ = PostMessageW(Some(HWND(hwnd as _)), WM_APP_LISTED, WPARAM(0), LPARAM(0));
                }
            })
            .ok();
    }

    fn set_folder(&mut self, c: &mut Ctx, folder: PathBuf, mut list: Vec<Entry>) {
        fvhealth::folder(&folder, list.len());
        // the open file stays even if the Show filter leaves it out (like 1.x)
        if let Some(cur) = &self.cur {
            if cur.parent() == Some(folder.as_path()) && !list.iter().any(|e| &e.path == cur) && cur.exists() {
                if let Some(e) = self.files.iter().find(|e| &e.path == cur).cloned() {
                    list.insert(0, e);
                }
            }
        }
        let other = self.folder.as_ref() != Some(&folder);
        if other {
            self.sorted = None; // another folder: shuffle starts over (off)
        }
        // (the folder was away for a moment, a network that dropped: its watch had ended for good: second code review, J4)
        if other || self.watch.as_ref().is_some_and(|w| w.is_deaf()) {
            let hwnd = c.hwnd.0 as isize;
            let big = list.len() > 1000 || util::flag("--watch-names");
            self.watch = files::watch(&folder, big, move || unsafe {
                let _ = PostMessageW(Some(HWND(hwnd as _)), WM_APP_FOLDER, WPARAM(0), LPARAM(0));
            });
        }
        self.folder = Some(folder);
        self.files = self.shuffle_merge(list);
        self.plan(c);
        self.update_texts(c.ui);
        self.grid_files_changed(c);
    }

    fn go_path(&mut self, c: &mut Ctx, p: PathBuf) {
        // trimming / cropping belong to the file they started on
        if self.cur.as_ref() != Some(&p) {
            self.editor_leave(c);
            // (a C / Ctrl+T still waiting for the last video's player is not for this file: review, 19 Dec)
            self.ed.wish = None;
        }
        if self.turn_save.as_ref().map(|t| t.0 != p).unwrap_or(false) {
            self.save_turn(c); // switching away: the turn goes into the file now
        }
        let was_video = self.is_av();
        self.cur = Some(p.clone());
        self.empty_folder = None;
        self.asked_at = anim::clock();
        self.show_welcome(c, false);
        // a file that failed before is tried again (another app may have let go of it, a download may have finished)
        if let Some(s) = self.slots.get(&p).filter(|s| s.failed.is_some()).map(|s| (s.id, s.quick)) {
            self.slots.remove(&p);
            images::release(s.0, self.hwnd, &c.gfx.tx);
            if let Some(q) = s.1 {
                images::release(q, self.hwnd, &c.gfx.tx);
            }
        }
        self.plan(c);
        if self.slots.get(&p).map(|s| s.ready).unwrap_or(false) {
            self.show(c, &p);
        } else if let Some(s) = self.slots.get_mut(&p).filter(|s| s.media == Media::Photo && s.quick.is_none() && s.failed.is_none() && self.shown.is_some()) {
            // not ready: a quarter-size picture first (JPEG scales while decoding: a few ms), the real one replaces it
            let q = images::acquire(&p, Media::Photo, ((self.max_px.0 / 4).max(1), (self.max_px.1 / 4).max(1)), -1, self.hwnd, &c.gfx.tx, false);
            s.quick = Some(q);
        }
        // videos and songs have their own bar (every look)
        if was_video != self.is_av() {
            self.build_chrome(c.ui);
            self.edit_new_bars(c.ui);
        }
        self.video_follow(c);
        self.update_texts(c.ui);
        self.strip_follow(c);
        c.acts.push(Act::SetTitle(fvlang::tf("title.file", &[("name", &files::name(&p))])));
        self.sync_video_ui(c.ui);
        self.sync_failed(c.ui);
    }

    fn step(&mut self, c: &mut Ctx, d: i32) {
        let n = self.files.len();
        // (the delete question is open: the file it asks about stays; a slideshow or "play the next file" waits;
        // the subtitle editor is open: 1.x kept to the video being edited)
        self.step_due = None;
        // (nor away from what is being cropped or trimmed: the back button of the mouse threw it away: second code review, K3)
        if n == 0 || self.dialog.is_some() || self.sub_ed.is_some() || self.trimming() || self.ed.crop.is_some() {
            return;
        }
        // (a switch already waiting for its crossfade picture counts as made: fast clicks are never lost)
        let i = match self.pending_go {
            Some(Some(k)) => k,
            _ => self.cur_index().unwrap_or(0),
        } as i64;
        let mut j = i + d as i64;
        if j < 0 || j >= n as i64 {
            if !self.s.wrap {
                return;
            }
            j = j.rem_euclid(n as i64);
        }
        if let Some(Some(_)) = self.pending_go {
            self.pending_go = Some(Some(j as usize));
            return;
        }
        // Fade between files (1.x's fileTransition=Crossfade, off by default): the frame on screen goes out as a
        // picture on top that the compositor fades, the new file comes in under it on the next tick. Only from a
        // photo or song (a video's picture isn't in that frame), and not while a fade runs: a click then switches at
        // once under the fading picture, so fast clicking keeps up.
        let now = anim::now();
        let from_video = self.vid.player.as_ref().map(|p| !p.audio_only()).unwrap_or(false);
        if self.s.crossfade && c.ui.theme.motion.mode != MotionMode::Off && c.ui.shot.is_none() && !from_video && self.shown.is_some() && now >= self.xfade_until {
            let ms = c.ui.theme.motion.ms(c.ui.theme.motion.normal).max(120.0);
            c.ui.shot = Some(format!("crossfade:{ms}"));
            self.xfade_until = now + ms as f64 / 1000.0;
            util::log(&format!("crossfade between files ({ms:.0} ms)"));
            self.pending_go = Some(Some(j as usize));
            return;
        }
        let p = self.files[j as usize].path.clone();
        self.go_path(c, p);
    }

    fn go_index(&mut self, c: &mut Ctx, i: usize) {
        if let Some(p) = self.files.get(i).map(|e| e.path.clone()) {
            self.go_path(c, p);
        }
    }

    /// Which files to hold: the current one and `preload` each way; decodes start in that order, the rest goes.
    fn plan(&mut self, c: &mut Ctx) {
        if self.asleep {
            return;
        }
        let mut keep: Vec<(PathBuf, i32)> = Vec::new();
        if let Some(p) = &self.cur {
            keep.push((p.clone(), 0));
        }
        let n = self.files.len();
        if let Some(i) = self.cur_index() {
            let ahead = if self.trimmed { 0 } else { self.s.preload as i64 };
            for k in 1..=ahead {
                for (dir, pr) in [(1i64, 2 * k - 1), (-1, 2 * k)] {
                    let mut j = i as i64 + dir * k;
                    if j < 0 || j >= n as i64 {
                        if !self.s.wrap {
                            continue;
                        }
                        j = j.rem_euclid(n as i64);
                    }
                    let p = self.files[j as usize].path.clone();
                    if !keep.iter().any(|(q, _)| *q == p) {
                        keep.push((p, pr as i32));
                    }
                }
            }
        }
        // let go of the rest (the picture on screen stays until another replaces it)
        let gone: Vec<PathBuf> = self.slots.keys().filter(|p| !keep.iter().any(|(q, _)| q == *p) && Some(*p) != self.shown.as_ref()).cloned().collect();
        for p in gone {
            if let Some(s) = self.slots.remove(&p) {
                images::release(s.id, self.hwnd, &c.gfx.tx);
                if let Some(q) = s.quick {
                    images::release(q, self.hwnd, &c.gfx.tx);
                }
                if let Some(f) = s.full_id {
                    images::release(f, self.hwnd, &c.gfx.tx);
                }
            }
        }
        let ids: HashMap<u32, i32> = keep.iter().filter_map(|(p, pr)| self.slots.get(p).map(|s| (s.id, *pr))).collect();
        let hwnd = self.hwnd;
        images::reprioritize(|id| ids.get(&id).copied());
        let blur = c.ui.theme.glass != crate::theme::Glass::Solid;
        for (p, pr) in keep {
            if self.slots.contains_key(&p) {
                continue;
            }
            let media = files::media_of(&p).unwrap_or(Media::Photo);
            let id = images::acquire(&p, media, self.max_px, pr, hwnd, &c.gfx.tx, blur);
            self.slots.insert(p.clone(), Slot { id, media, ready: false, failed: None, w: 0, full: (0, 0), complete: false, full_id: None, quick: None, turn: None, frame_count: 1, secs: 0.0, fps: 0.0, asked: anim::clock(), ms: 0.0 });
        }
    }

    fn decoded(&mut self, c: &mut Ctx) {
        for d in images::take_results(self.hwnd) {
            if self.gif_arrived(c, &d) {
                continue;
            }
            if self.turn_reloaded(c, &d) {
                continue;
            }
            if self.sleep_thumb == Some(d.id) {
                // the small stand-in: drawn until the real picture is back
                if d.ok && self.shown.is_none() {
                    if let Kind::Image { id, .. } = &mut c.ui.nm(self.stage).kind {
                        *id = d.id;
                    }
                    c.ui.base_dirty = true;
                }
                continue;
            }
            if let Some((p, s)) = self.slots.iter().find(|(_, s)| s.quick == Some(d.id)) {
                let p = p.clone();
                if d.ok && !s.ready && self.cur.as_ref() == Some(&p) {
                    self.put(c, &p, d.id, d.full_w as f32, d.full_h as f32, true);
                }
                continue;
            }
            let Some((p, s)) = self.slots.iter_mut().find(|(_, s)| s.id == d.id || s.full_id == Some(d.id)) else {
                // a picture this window let go of meanwhile (images.rs frees it when nobody holds it)
                continue;
            };
            let p = p.clone();
            if s.full_id == Some(d.id) {
                // the full-size picture replaces the screen-size one
                s.full_id = None;
                if d.ok {
                    let old = s.id;
                    s.id = d.id;
                    s.w = d.w;
                    s.complete = true;
                    if self.shown.as_ref() == Some(&p) {
                        if let Kind::Image { id, .. } = &mut c.ui.nm(self.stage).kind {
                            *id = d.id;
                        }
                        c.ui.base_dirty = true;
                    }
                    images::release(old, self.hwnd, &c.gfx.tx);
                }
                continue;
            }
            s.ms = d.ms;
            if d.ok {
                s.ready = true;
                s.turn = Some(crate::rotations::get(&p).unwrap_or(0));
                s.frame_count = d.frame_count;
                s.secs = d.secs;
                s.fps = d.fps;
                s.w = d.w;
                s.full = (d.full_w, d.full_h);
                s.complete = d.complete;
            } else {
                s.failed = Some(d.error.clone());
                fvhealth::decode_failed(&p);
                util::log(&format!("decode failed {}: {}", p.display(), d.error));
            }
            if self.cur.as_ref() == Some(&p) {
                if d.ok {
                    self.show(c, &p);
                } else {
                    let why = d.error.clone();
                    self.show_failed(c, &p, &why);
                }
            }
        }
    }

    /// Puts a ready slot's picture on screen (and lets go of its quick stand-in).
    fn show(&mut self, c: &mut Ctx, p: &Path) {
        let Some(s) = self.slots.get(p) else { return };
        let (id, fw, fh) = (s.id, s.full.0 as f32, s.full.1 as f32);
        if s.media == Media::Music {
            // a song: an empty stage and its card (cover or note, title, artist)
            let cover = s.full.0 > 0;
            self.put(c, p, id, 0.0, 0.0, false);
            self.music_card(c.ui, Some((p, id, cover)));
        } else {
            self.music_card(c.ui, None);
            self.put(c, p, id, fw, fh, false);
        }
        self.gif_for(c, p);
        if let Some(q) = self.slots.get_mut(p).and_then(|s| s.quick.take()) {
            images::release(q, self.hwnd, &c.gfx.tx);
        }
    }

    /// Draws picture `id` (of the file `p`, real size fw x fh) on the stage.
    fn put(&mut self, c: &mut Ctx, p: &Path, id: u32, fw: f32, fh: f32, quick: bool) {
        self.hide_failed(c.ui);
        let same = self.shown.as_deref() == Some(p);
        let dms = self.slots.get(p).map(|s| s.ms).unwrap_or(0.0);
        let rot = match self.rotations.get(p) {
            Some(r) => *r,
            None => {
                let r = self.slots.get(p).and_then(|s| s.turn).unwrap_or_else(|| crate::rotations::get(p).unwrap_or(0));
                self.rotations.insert(p.to_path_buf(), r);
                r
            }
        } as f32;
        let max_fit = if self.s.actual_size { 1.0 / c.ui.scale } else { f32::INFINITY };
        if let Kind::Image { id: i, w, h, zoom, px, py, rot: r, max_fit: mf, .. } = &mut c.ui.nm(self.stage).kind {
            *i = id;
            *w = fw;
            *h = fh;
            *mf = max_fit;
            if !same {
                zoom.set(1.0);
                px.set(0.0);
                py.set(0.0);
                r.set(rot);
            }
        }
        let old = self.shown.replace(p.to_path_buf());
        if let Some(t) = self.sleep_thumb.take() {
            images::release(t, self.hwnd, &c.gfx.tx);
        }
        let ms = (anim::clock() - self.asked_at) * 1000.0;
        if !same {
            self.switch_ms.push(ms);
            crate::health_hooks::shown(self.slots.get(p).map(|s| s.media), ms);
            util::log(&format!("shown {} {:.1} ms after asked ({})", files::name(p), ms, if quick { "quick quarter-size picture".to_string() } else { format!("decode {dms:.0} ms") }));
        }
        if let Some(w0) = self.wake_at.take() {
            util::log(&format!("wake: picture back on screen {:.1} ms after the window came back", (anim::clock() - w0) * 1000.0));
        }
        // the picture that was showing may now be outside the preload range
        if let Some(o) = old.filter(|o| o != p) {
            let keep = self.cur.as_ref() == Some(&o);
            if !keep {
                self.plan(c);
            }
        }
        c.ui.base_dirty = true;
        for &l in &self.ch.fade.clone() {
            c.ui.touch(l); // glass shows the new picture
        }
        self.update_texts(c.ui);
        // the mini player takes this file's shape once switching stops
        self.mini_fit_soon(c);
        // the neighbours' sound tracks and loudness, once switching stops
        self.vid.ahead_due = Some(anim::now() + 0.6);
        crate::app::photo_shown();
    }

    // ------------------------------------------------------------------ zoom, pan, turn

    fn view(&self, ui: &Ui) -> (f32, f32, f32) {
        if let Kind::Image { zoom, px, py, .. } = &ui.n(self.stage).kind { (zoom.target(), px.target(), py.target()) } else { (1.0, 0.0, 0.0) }
    }

    /// Zooms to `z` x fit, keeping the point `at` (window DIPs) still.
    fn zoom_to(&mut self, c: &mut Ctx, z: f32, at: Option<(f32, f32)>, animate: bool) {
        // from Fit (or the picture's own pixels when Fit blows a small picture up: "Actual size" did nothing on a
        // 640x480 photo shown at 146%) up to 20x Fit or 8 screen pixels a picture pixel, whichever is more (a
        // 108-megapixel photo stopped at 156%). Audit item 10.
        let (lo, hi) = self.zoom_limits(c.ui);
        let z = z.clamp_ok(lo, hi);
        let (z0, px0, py0) = self.view(c.ui);
        if z0 <= 1.0 + 1e-3 && z > 1.0 + 1e-3 {
            fvhealth::count(fvhealth::Fun::Zoom);
        }
        let r = c.ui.n(self.stage).rect;
        let (mx, my) = at.unwrap_or((r.cx(), r.cy()));
        let (ox, oy) = (mx - r.cx(), my - r.cy());
        let k = z / z0;
        let (npx, npy) = self.clamp_pan(c.ui, z, (px0 - ox) * k + ox, (py0 - oy) * k + oy);
        let ms = if animate && c.ui.theme.motion.moves() { c.ui.theme.motion.ms(c.ui.theme.motion.fast) } else { 0.0 };
        if let Kind::Image { zoom, px, py, .. } = &mut c.ui.nm(self.stage).kind {
            zoom.to(z, ms, Curve::Out3);
            px.to(npx, ms, Curve::Out3);
            py.to(npy, ms, Curve::Out3);
        }
        c.ui.base_dirty = true;
        self.update_zoom_label(c.ui);
        self.need_full(c);
    }

    /// The zoom (x Fit) at which one picture pixel is one screen pixel ("Actual size", 100%).
    fn actual_z(&self, ui: &Ui) -> f32 {
        1.0 / (self.fit_scale(ui) * ui.scale).max(1e-6)
    }

    /// The smallest and largest zoom (x Fit).
    fn zoom_limits(&self, ui: &Ui) -> (f32, f32) {
        let a = self.actual_z(ui);
        (1.0f32.min(a), 20.0f32.max(8.0 * a))
    }

    /// The next zoom step in or out from `z` (1.25x), stopping at Actual size on the way (both ladders pass 100%).
    fn zoom_step(&self, ui: &Ui, z: f32, zin: bool) -> f32 {
        let a = self.actual_z(ui);
        let n = if zin { z * 1.25 } else { z / 1.25 };
        if zin && z < a * 0.999 && n > a * 1.001 {
            return a;
        }
        if !zin && z > a * 1.001 && n < a * 0.999 {
            return a;
        }
        n
    }

    fn clamp_pan(&self, ui: &Ui, z: f32, x: f32, y: f32) -> (f32, f32) {
        let r = ui.n(self.stage).rect;
        if let Kind::Image { w, h, rot, .. } = &ui.n(self.stage).kind {
            let s = self.fit_scale(ui) * z;
            let odd = ((rot.target() / 90.0).round() as i32).rem_euclid(2) == 1;
            let (dw, dh) = if odd { (h * s, w * s) } else { (w * s, h * s) };
            let mx = ((dw - r.w) / 2.0).max(0.0);
            let my = ((dh - r.h) / 2.0).max(0.0);
            return (x.clamp_ok(-mx, mx), y.clamp_ok(-my, my));
        }
        (0.0, 0.0)
    }

    /// The window moved or changed its size: on a bigger screen than it was made on, photos are decoded at that
    /// screen's size from now on (the neighbours again, the one on screen in full); a bigger window: the picture on
    /// screen in full if its bitmap is now too small. (1.x: "decoded at screen size"; until 1 Dec 2026 the size was
    /// taken once, when the window was made: on a bigger second screen the fitted picture stayed soft.)
    fn screen_changed(&mut self, c: &mut Ctx, m: (u32, u32)) {
        if m.0 > self.max_px.0 || m.1 > self.max_px.1 {
            util::log(&format!("screen: pictures are decoded at {}x{} now (were {}x{})", m.0, m.1, self.max_px.0, self.max_px.1));
            self.max_px = (m.0.max(self.max_px.0), m.1.max(self.max_px.1));
            // the neighbours decoded too small go and come back at the new size (the one on screen stays meanwhile)
            let small: Vec<PathBuf> = self.slots.iter().filter(|(p, s)| Some(*p) != self.shown.as_ref() && s.media == Media::Photo && !s.complete).map(|(p, _)| p.clone()).collect();
            for p in small {
                if let Some(s) = self.slots.remove(&p) {
                    images::release(s.id, self.hwnd, &c.gfx.tx);
                    if let Some(f) = s.full_id {
                        images::release(f, self.hwnd, &c.gfx.tx); // (20 Dec: the full-size decode was never let go here)
                    }
                    if let Some(q) = s.quick {
                        images::release(q, self.hwnd, &c.gfx.tx);
                    }
                }
            }
            self.plan(c);
        }
        self.need_full(c);
    }

    pub fn t_screen_changed(&mut self, c: &mut Ctx, m: (u32, u32)) {
        self.screen_changed(c, m);
    }
    /// How wide the shown photo is drawn now (screen pixels).
    pub fn t_fit_px(&self, c: &Ctx) -> f32 {
        let full = self.shown.as_ref().and_then(|p| self.slots.get(p)).map(|s| s.full.0).unwrap_or(0) as f32;
        self.fit_scale(c.ui) * self.zoom(c.ui) * c.ui.scale * full
    }
    pub fn t_set_max_px(&mut self, m: (u32, u32)) {
        self.max_px = m;
    }
    /// The shown photo's bitmap: (its width, the photo's full width, a full decode on its way).
    pub fn t_shown_bitmap(&self) -> Option<(u32, u32, bool)> {
        self.shown.as_ref().and_then(|p| self.slots.get(p)).map(|s| (s.w, s.full.0, s.full_id.is_some() || s.complete))
    }

    /// Zoomed past the screen-size bitmap: decode the whole picture (once).
    fn need_full(&mut self, c: &mut Ctx) {
        let Some(p) = self.shown.clone() else { return };
        let shown_px = self.fit_scale(c.ui) * self.zoom(c.ui) * c.ui.scale;
        let Some(s) = self.slots.get_mut(&p) else { return };
        if s.complete || s.full_id.is_some() || s.media != Media::Photo || s.full.0 == 0 {
            return;
        }
        let have = s.w as f32 / s.full.0 as f32;
        if shown_px > have * 1.05 {
            let id = images::acquire(&p, Media::Photo, (16384, 16384), 0, self.hwnd, &c.gfx.tx, false); // the GPU's largest bitmap
            s.full_id = Some(id);
            util::log(&format!("zoom: loading the full picture of {}", files::name(&p)));
        }
    }

    fn rotate(&mut self, c: &mut Ctx, left: bool) {
        let Some(p) = self.shown.clone() else { return };
        fvhealth::count(fvhealth::Fun::Rotate);
        // (trimming / cropping work on the turn they started with)
        if self.trimming() || self.ed.crop.is_some() {
            return;
        }
        // (1.x: Rotate is off for music; a turn was written into rotations.txt for a song)
        if files::media_of(&p) == Some(Media::Music) {
            return;
        }
        let r = self.rotations.entry(p.clone()).or_insert(0);
        *r += if left { -90 } else { 90 };
        let target = *r as f32;
        let deg = *r;
        crate::rotations::set(&p, Some(deg));
        if self.s.save_rotation && matches!(files::media_of(&p), Some(Media::Photo) | Some(Media::Video)) {
            // written a moment after the last turn (four quick turns = one save), or at once when switching away
            self.turn_save = Some((p.clone(), anim::now() + 1.0));
        }
        let mo = c.ui.theme.motion.clone();
        // (Reduced animations: nothing turns or glides, the picture is simply the other way up)
        let ms = if mo.moves() { mo.ms(mo.normal) } else { 0.0 };
        if let Kind::Image { rot, zoom, px, py, .. } = &mut c.ui.nm(self.stage).kind {
            rot.to(target, ms, Curve::Out3);
            zoom.to(1.0, ms, Curve::Out3);
            px.to(0.0, ms, Curve::Out3);
            py.to(0.0, ms, Curve::Out3);
        }
        c.ui.base_dirty = true;
        // the zoom is back at "fit": its number and slider say so (they kept the old zoom)
        self.update_zoom_label(c.ui);
        // (the mini player turns with it)
        self.mini_fit(c);
    }

    // ------------------------------------------------------------------ actions

    fn act(&mut self, c: &mut Ctx, a: A) {
        // tests (`allbuttons`): which action a click asked for, nothing done
        if crate::vtest_ops::each_running() {
            crate::vtest_ops::note_act(&format!("{a:?}"));
            return;
        }
        // while Settings is open only the window's buttons (and Settings itself) act: nothing on the file behind it
        if self.settings_page.is_some() && !(Self::window_act(&a) || a == A::Settings) {
            return;
        }
        // arranging the bars: only the window's own buttons act
        if self.editing() && !Self::window_act(&a) {
            return;
        }
        // trimming / cropping: the picture keeps its fit above the bar (no zoom from keys, menus or mouse buttons)
        if (self.ed.trim.is_some() || self.ed.crop.is_some()) && matches!(a, A::ZoomIn | A::ZoomOut | A::Fit | A::Actual | A::ZoomMenu | A::Zoom200 | A::Zoom400) {
            util::log(&format!("editor: {:?} ignored while trimming / cropping", a));
            return;
        }
        // practising: only the window's own buttons act
        if self.practice_open() && !Self::window_act(&a) {
            return;
        }
        // the grid: the window's buttons, and the grid's own (it closes itself)
        if self.grid_open() && !(Self::window_act(&a) || a == A::Grid) {
            return;
        }
        // the delete question: nothing happens behind it (1.x: "nothing moves on while it's open")
        if self.dialog.is_some() && !Self::window_act(&a) {
            return;
        }
        let owner = HWND(self.hwnd as _);
        let cur = self.cur.clone();
        match a {
            A::Open => {
                c.acts.push(Act::Call(Box::new(move |hwnd| {
                    if let Some(p) = shell::open_dialog(hwnd, cur.as_deref()) {
                        crate::app::post_open(hwnd, &p);
                    }
                })));
            }
            A::Delete => self.ask_delete(c),
            A::Copy => {
                if let Some(p) = cur {
                    if shell::copy_file(&p, owner) {
                        c.ui.toast(fvlang::t("toast.copied"), I_DONE);
                    }
                }
            }
            A::CopyPath => {
                if let Some(p) = cur {
                    if crate::textbox::clipboard_set(&p.display().to_string()) {
                        c.ui.toast(fvlang::t("toast.pathCopied"), I_DONE);
                    }
                }
            }
            A::Rotate => self.rotate(c, false),
            A::RotateLeft => self.rotate(c, true),
            A::More => self.open_more(c, c.ui.focus_visible),
            A::Info => {
                let o = !self.info_open;
                if o {
                    self.subed_close(c, true); // (they share the right side; 1.x: one closes the other)
                    self.words_close_pane(c);
                }
                if self.test.is_some() {
                    util::log(&format!("act Info: open -> {o} (mini {}, hot {:?}, focus {:?})", self.vid.mini, c.ui.hot, c.ui.focus));
                }
                self.toggle_info(c.ui, o);
            }
            A::Min => c.acts.push(Act::Minimize),
            A::Max => c.acts.push(Act::MaxRestore),
            A::Close => c.acts.push(Act::Close),
            A::OpenWith => {
                // (a test never opens Windows' real chooser: it would wait on the user's screen)
                if self.test.is_some() {
                    util::log(&format!("open with: {:?} (test: no chooser)", cur));
                    return;
                }
                if let Some(p) = cur {
                    c.acts.push(Act::Call(Box::new(move |h| shell::open_with(&p, h))));
                }
            }
            A::ShowFolder => {
                if let Some(p) = cur {
                    shell::show_in_folder(&p);
                }
            }
            A::Play => self.toggle_play(c),
            A::Mini => self.toggle_mini(c),
            A::SkipBack => self.skip(c, -(self.s.skip_back as f64)),
            A::SkipFwd => self.skip(c, self.s.skip_forward as f64),
            A::Mute => self.toggle_mute(c),
            A::Repeat => self.toggle_repeat(c),
            A::SpeedMenu => self.speed_pop(c),
            A::Tracks => self.tracks_menu(c),
            A::Subs => self.subs_toggle(c),
            A::VideoMore => self.video_menu(c),
            A::Grid => {
                if self.grid_open() { self.close_grid(c) } else { self.open_grid(c) }
            }
            A::Slideshow => self.toggle_slideshow(c),
            A::ZoomIn => {
                let z = self.zoom_step(c.ui, self.zoom(c.ui), true);
                self.zoom_to(c, z, None, true)
            }
            A::ZoomOut => {
                let z = self.zoom_step(c.ui, self.zoom(c.ui), false);
                self.zoom_to(c, z, None, true)
            }
            A::Fit => self.zoom_to(c, 1.0, None, true),
            A::Actual => {
                let z = self.actual_z(c.ui);
                self.zoom_to(c, z, None, true)
            }
            A::Full => {
                // the bars are rebuilt for full screen: trimming / cropping end first (their bars would be covered)
                self.editor_leave(c);
                // (1.x: F in the mini player goes back to the normal window first)
                if self.vid.mini {
                    self.toggle_mini(c);
                }
                self.fullscreen = !self.fullscreen;
                if self.fullscreen {
                    fvhealth::count(fvhealth::Fun::FullScreen);
                }
                self.fade_through(c);
                c.acts.push(Act::FullScreen(self.fullscreen));
                // (1.x: in full screen only Close shows in the corner; Minimize and Maximize are the window's)
                self.build_chrome(c.ui);
                self.edit_new_bars(c.ui);
            }
            A::Prev => self.step(c, -1),
            A::Next => self.step(c, 1),
            A::SaveAs => {
                if let Some(p) = cur {
                    self.save_as(c, p);
                }
            }
            A::Wallpaper => {
                if let Some(p) = cur {
                    let ok = shell::set_wallpaper(&p);
                    c.ui.toast(if ok { fvlang::t("toast.wallpaperSet") } else { fvlang::t("toast.wallpaperRefused") }, I_PICTURE);
                }
            }
            A::KeepOnTop => {
                self.s.pinned = !self.s.pinned;
                c.acts.push(Act::Topmost(self.s.pinned));
                self.save();
            }
            A::Settings => {
                // (the user, 13 Dec: not squeezed into the mini player: Settings opens in the normal window, and the
                // mini player comes back when Settings closes; see `after_input`)
                if self.vid.mini && self.settings_page.is_none() {
                    self.toggle_mini(c);
                    self.set.back_to_mini = !self.vid.mini;
                }
                self.open_settings(c.ui)
            }
            A::MakeDefault => self.make_default(),
            A::ZoomMenu => {
                let owner = self.ch.zoom_pct.unwrap_or(c.ui.root);
                let items = vec![
                    MenuItem::item(A::Fit as u32, Some(I_FIT), fvlang::t("menu.fit"), &self.keyt("fit")),
                    MenuItem::item(A::Actual as u32, None, fvlang::t("action.actualSize"), &self.keyt("actualSize")),
                    MenuItem::item(A::Zoom200 as u32, None, &fvlang::fmt::percent(200.0), ""),
                    MenuItem::item(A::Zoom400 as u32, None, &fvlang::fmt::percent(400.0), ""),
                ];
                c.ui.open_menu(owner, items, c.ui.focus_visible);
            }
            A::Zoom200 | A::Zoom400 => {
                let k = if a == A::Zoom200 { 2.0 } else { 4.0 };
                let z = k / (self.fit_scale(c.ui) * c.ui.scale);
                self.zoom_to(c, z, None, true);
            }
            A::NewWindow => {
                let p = cur.clone();
                crate::app::open_window(p, None);
            }
        }
    }

    /// Buttons a narrow window put away, as menu items at the top of the "..." menu (nothing becomes unreachable).
    fn hidden_items(&self, ui: &Ui) -> Vec<MenuItem> {
        let mut out = Vec::new();
        let mut seen = Vec::new();
        for (id, _) in &self.ch.narrow {
            if !ui.alive(*id) || ui.n(*id).shown {
                continue;
            }
            let Some(a) = self.ch.acts.get(id).copied() else { continue };
            if seen.contains(&a) {
                continue;
            }
            let (icon, label, action) = match a {
                A::Grid => (I_GRID, fvlang::t("menu.allFiles"), "grid"),
                A::Mini => (I_MINI, fvlang::t("action.mini"), "mini"),
                A::ZoomIn => (I_ZIN, fvlang::t("action.zoomIn"), "zoomIn"),
                A::ZoomOut => (I_ZOUT, fvlang::t("action.zoomOut"), "zoomOut"),
                A::Fit => (I_FIT, fvlang::t("action.fit"), "fit"),
                A::Copy => (I_COPY, fvlang::t("action.copy"), "copy"),
                A::Delete => (I_DELETE, fvlang::t("btn.delete"), "delete"),
                A::Rotate => (I_ROTATE, fvlang::t("action.rotate"), "rotate"),
                A::Slideshow => (I_SLIDESHOW, fvlang::t("action.slideshow"), "slideshow"),
                A::OpenWith => (I_OPENWITH, fvlang::t("bar.openWith"), "openWith"),
                A::ShowFolder => (I_FOLDER, fvlang::t("card.showInFolder"), "showInFolder"),
                A::Info => (I_INFO, fvlang::t("action.info"), "info"),
                A::Open => (I_OPEN, fvlang::t("bar.open"), "open"),
                A::RotateLeft => ('\u{F1A0}', fvlang::t("action.rotateLeft"), "rotateLeft"),
                A::Full => (self.full_icon(), self.full_name(), "fullscreen"),
                _ => continue,
            };
            // a greyed button (Mini player / Rotate on a song, a file that failed) is not put away into the menu: the
            // menu's own rows leave those out too (agent round pass 2, 19 Dec 2026)
            if !ui.n(*id).enabled && !util::flag("--song-btn-old") {
                continue;
            }
            seen.push(a);
            out.push(MenuItem::item(a as u32, Some(icon), label, &self.keyt(action)));
        }
        if !out.is_empty() {
            out.insert(0, MenuItem::heading(fvlang::t("menu.hiddenToMakeRoom")));
            out.push(MenuItem::sep());
        }
        out
    }

    fn ask_delete(&mut self, c: &mut Ctx) {
        let Some(p) = self.cur.clone() else { return };
        let forever = !shell::has_bin(&p);
        if !self.s.confirm_delete && !forever {
            self.delete(c, &p, false);
            return;
        }
        self.delete_question(c, p, forever);
    }

    /// "Delete ...?", or "Delete ... for good?" where there is no Recycle Bin: that one always comes, "Ask before
    /// deleting" on or off (the user, 22 Dec 2026), and its Enter is Cancel.
    fn delete_question(&mut self, c: &mut Ctx, p: PathBuf, forever: bool) {
        let name = files::name(&p).to_string();
        let d = if forever {
            c.ui.dialog(&fvlang::tf("delete.goodTitle", &[("name", &name)]), fvlang::t("delete.goodBody"), &[(fvlang::t("btn.deleteForGood"), BtnLook::Standard), (fvlang::t("btn.cancel"), BtnLook::Accent)])
        } else {
            c.ui.dialog(&fvlang::tf("delete.title", &[("name", &name)]), fvlang::t("delete.body"), &[(fvlang::t("btn.delete"), BtnLook::Accent), (fvlang::t("btn.cancel"), BtnLook::Standard)])
        };
        self.dialog = Some((d, p, forever));
        // the video waits behind the question (it played on under it; agent round, 19 Dec 2026)
        self.del_paused = false;
        if !util::flag("--del-pause-old") && self.vid.player.as_ref().is_some_and(|pl| pl.playing()) {
            self.toggle_play(c);
            self.del_paused = true;
        }
    }

    /// Undo after Delete: the file back from the Recycle Bin, into its place in the order, on screen.
    pub(super) fn undo_delete(&mut self, c: &mut Ctx) {
        self.card_close(c.ui);
        let Some((e, i, since)) = self.undo_del.take() else { return };
        let name = files::short_name(&files::name(&e.path), 30);
        // (only into the folder it came from)
        let here = self.folder.as_ref().map(|f| e.path.parent() == Some(f.as_path())).unwrap_or(self.files.is_empty());
        match if here { shell::restore(&e.path, since) } else { Err(fvlang::t("restore.notInBin").into()) } {
            Ok(()) => {
                util::log(&format!("undo: {} is back from the Recycle Bin", e.path.display()));
                let at = i.min(self.files.len());
                let p = e.path.clone();
                if !self.files.iter().any(|f| f.path == p) {
                    self.files.insert(at, e);
                }
                let at = self.files.iter().position(|f| f.path == p).unwrap_or(at);
                self.go_index(c, at);
                c.ui.toast(&fvlang::tf("toast.restored", &[("name", &name)]), I_DONE);
            }
            Err(why) => {
                util::log(&format!("undo: {} not brought back: {why}", e.path.display()));
                c.ui.toast(&fvlang::tf("toast.cantRestore", &[("name", &name), ("why", &why)]), I_INFO);
            }
        }
    }

    /// Recycle Bin (`forever`: deleted for good, after "Delete for good?"), then the next file of the order (the
    /// previous one at the end).
    fn delete(&mut self, c: &mut Ctx, p: &Path, forever: bool) {
        let i = self.files.iter().position(|e| e.path == p);
        // The video or song on screen: its player lets go of the file first, and a file just closed can stay locked
        // for a moment, so a few more tries follow (1.x: players closed, up to 10 tries). Until 30 Nov 2026 the
        // file was recycled while the player still held it.
        let was_av = self.vid.file.as_deref() == Some(p);
        if was_av {
            self.video_let_go(c);
        }
        // a turn on its way into this file: one still waiting is left (the file goes with its turn remembered), one
        // being written finishes first (it put the photo back after it was deleted: code review, 21 Dec 2026)
        let mut turned = false;
        if !util::flag("--turn-delete-old") {
            if self.turn_save.as_ref().is_some_and(|t| t.0 == p) {
                self.turn_save = None;
            }
            if let Some(ans) = self.photo_turn.as_ref().filter(|t| t.0 == p).map(|t| t.2.clone()) {
                let t0 = std::time::Instant::now();
                while ans.lock().unwrap().is_none() && t0.elapsed().as_secs() < 30 {
                    std::thread::sleep(std::time::Duration::from_millis(15));
                }
                // (not shown again: a picture being read would hold the file)
                if matches!(self.photo_turn.take().and_then(|t| t.2.lock().unwrap().take()), Some(Ok(()))) {
                    crate::rotations::set(p, None);
                    self.rotations.remove(p);
                }
                turned = true;
            }
            self.turn_waiting.retain(|x| x != p);
            // (this one's end would have started the next)
            if self.turn_save.is_none() && self.photo_turn.is_none() && !self.turn_waiting.is_empty() {
                let n = self.turn_waiting.remove(0);
                self.turn_save = Some((n, anim::now()));
            }
        }
        // (gone already, deleted somewhere else meanwhile: that counts as deleted)
        let gone = !p.exists();
        let deleted_at = shell::filetime_now();
        let hwnd = self.hwnd;
        let send = || {
            if forever { shell::delete_for_good(p).map_err(|e| windows::core::Error::new(windows::Win32::Foundation::E_FAIL, e)) } else { shell::recycle(p, HWND(hwnd as _)) }
        };
        let mut res = if gone { Ok(()) } else { send() };
        let mut tries = 0;
        // (a turn just written: its thumbnails may still be made from it, 3 s at most)
        while (was_av && tries < 10 || turned && tries < 50) && p.exists() && res.as_ref().err().map(|e| e.code() != windows::Win32::Foundation::E_ABORT && e.code() != shell::NO_BIN).unwrap_or(false) {
            std::thread::sleep(std::time::Duration::from_millis(60));
            res = send();
            tries += 1;
        }
        if tries > 0 {
            util::log(&format!("delete: {tries} more tries until the player had let go ({})", if res.is_ok() { "done" } else { "still not" }));
        }
        match res {
            Ok(()) => {
                if !gone {
                    fvhealth::count(fvhealth::Fun::Deleted);
                }
                let name = files::short_name(&files::name(p), 30);
                // "<name> is in the Recycle Bin" with Undo for a few seconds (agent round, 19 Dec 2026)
                let entry = i.and_then(|i| self.files.get(i).cloned().map(|e| (e, i, deleted_at)));
                if forever && !gone {
                    // (no Undo there, not an earlier file's either: it would look like this one's)
                    self.undo_del = None;
                    if self.ed.card.as_ref().is_some_and(|k| k.btns.iter().any(|b| b.1 == editor::CardAct::UndoDelete)) {
                        self.card_close(c.ui);
                    }
                    c.ui.toast(&fvlang::tf("toast.deleted", &[("name", &name)]), I_DELETE);
                } else if !gone && entry.is_some() && !util::flag("--undo-old") {
                    self.undo_del = entry;
                    self.card_show(c.ui, &fvlang::tf("toast.inBin", &[("name", &name)]), None, &[(fvlang::t("card.undoDelete"), editor::CardAct::UndoDelete)], anim::now() + 6.0);
                } else {
                    c.ui.toast(&if gone { fvlang::tf("toast.goneAlready", &[("name", &name)]) } else { fvlang::tf("toast.inBin", &[("name", &name)]) }, I_DELETE);
                }
                self.files.retain(|e| e.path != p);
                // (the order kept for when shuffle ends, too: X right after a delete brought the deleted file back)
                if let Some(s) = &mut self.sorted {
                    s.retain(|e| e.path != p);
                }
                // the picture on screen stays until the next one replaces it (plan() lets go of it then)
                if self.shown.as_deref() != Some(p) {
                    if let Some(s) = self.slots.remove(p) {
                        images::release(s.id, self.hwnd, &c.gfx.tx);
                        if let Some(f) = s.full_id {
                            images::release(f, self.hwnd, &c.gfx.tx); // (20 Dec: the full-size decode was never let go here)
                        }
                        if let Some(q) = s.quick {
                            images::release(q, self.hwnd, &c.gfx.tx);
                        }
                    }
                }
                // (the question was about another file than the one on screen now, one dropped on the window meanwhile: that one
                // stays: second code review, J7)
                if self.cur.as_deref().is_some_and(|q| q != p) {
                    self.plan(c);
                    self.update_texts(c.ui);
                    self.grid_files_changed(c);
                    return;
                }
                // (its folder isn't listed yet: what comes next is known then)
                if self.files.is_empty() && self.listing {
                    self.cur = None;
                    self.next_when_listed = true;
                    return;
                }
                let next = match i {
                    Some(i) if !self.files.is_empty() => Some(i.min(self.files.len() - 1)),
                    _ => None,
                };
                // 1.x (Animations): a deleted photo fades away: the frame with it goes out as the crossfade's
                // picture, the next file comes under it (tick)
                if !was_av && c.ui.theme.motion.mode != MotionMode::Off && c.ui.shot.is_none() {
                    let ms = c.ui.theme.motion.ms(c.ui.theme.motion.normal).max(120.0);
                    c.ui.shot = Some(format!("crossfade:{ms}"));
                    self.pending_go = Some(next);
                    return;
                }
                match next {
                    Some(n) => self.go_index(c, n),
                    None => self.empty(c),
                }
            }
            Err(e) => {
                let no_bin = e.code() == shell::NO_BIN;
                if !no_bin {
                    c.ui.toast(&fvlang::tf("toast.cantDelete", &[("why", &util::why(&e.message()))]), I_INFO);
                }
                // (the file stays: its player comes back)
                if was_av {
                    self.video_follow(c);
                    self.sync_video_ui(c.ui);
                }
                // Windows would have deleted it for good (too big for the bin, or the bin is off): ask
                if no_bin {
                    self.delete_question(c, p.to_path_buf(), true);
                }
            }
        }
    }

    /// No file left: the welcome screen.
    fn empty(&mut self, c: &mut Ctx) {
        self.editor_leave(c);
        self.gif_stop(c); // (it went on ticking behind the welcome screen: J6)
        self.video_let_go(c);
        self.cur = None;
        self.shown = None;
        if let Kind::Image { id, w, .. } = &mut c.ui.nm(self.stage).kind {
            *id = 0;
            *w = 0.0;
        }
        for (_, s) in self.slots.drain() {
            images::release(s.id, self.hwnd, &c.gfx.tx);
            if let Some(f) = s.full_id {
                images::release(f, self.hwnd, &c.gfx.tx); // (20 Dec: the full-size decode was never let go here)
            }
            if let Some(q) = s.quick {
                images::release(q, self.hwnd, &c.gfx.tx);
            }
        }
        c.ui.base_dirty = true;
        // (no file: no details of the one that was there)
        self.toggle_info(c.ui, false);
        self.show_welcome(c, true);
        self.update_texts(c.ui);
        c.acts.push(Act::SetTitle("FastViewer".into()));
    }

    /// A slideshow waits while the window is minimized: no step to the next file (a video plays to its end, as without a show).
    /// The user's choice, 28 Dec 2026; 1.x goes on. `--slide-min-old` = as 1.x.
    pub(super) fn slide_rests(&self) -> bool {
        self.minimized && self.slide.is_some() && !util::flag("--slide-min-old")
    }

    fn toggle_slideshow(&mut self, c: &mut Ctx) {
        if self.slide.take().is_some() {
            c.ui.toast(fvlang::t("toast.slideshowStopped"), I_SLIDESHOW);
            if std::mem::take(&mut self.slide_full) && self.fullscreen {
                self.act(c, A::Full);
            }
            self.apply_loop();
        } else if self.files.len() > 1 {
            self.slide = Some(anim::now() + self.s.slide_seconds as f64);
            fvhealth::count(fvhealth::Fun::Slideshow);
            c.ui.toast(&fvlang::tn("slide.every", (self.s.slide_seconds) as i64, &[]), I_SLIDESHOW);
            // 1.x: a slideshow is full screen (it leaves it again when it stops, if it went there for the show)
            if self.vid.mini {
                self.toggle_mini(c);
            }
            if !self.fullscreen {
                self.slide_full = true;
                self.act(c, A::Full);
            }
            // videos play to their end, once: no repeat while the show runs, and they start by themselves
            self.apply_loop();
            if self.vid.player.as_ref().map(|p| !p.playing()).unwrap_or(false) {
                self.toggle_play(c);
            }
            self.show_bars(c.ui, false);
        }
        self.slide_buttons(c.ui);
    }

    /// Cropping or trimming begins: a running slideshow stops, as in 1.x (it went on to the next file: second code review, K3).
    /// Full screen stays: the picture under the frame doesn't change its size now.
    pub(super) fn slide_ends(&mut self, c: &mut Ctx) {
        if self.slide.take().is_some() {
            self.slide_full = false;
            self.apply_loop();
            self.slide_buttons(c.ui);
        }
    }

    /// The window's place and what the settings still have to save.
    fn save_on_close(&mut self, c: &mut Ctx) {
        // remember the window's place (restored size even if maximized)
        // In the mini player or full screen the window's own place is the one it had before (closing there
        // saved the mini player's small box, or the whole screen, as the next window's place), and the mini
        // player's own place is remembered as on leaving it.
        if self.vid.mini {
            self.mini_remember();
        }
        let (r, zoomed, on) = crate::window::normal_place(c.hwnd);
        // (the scale of the screen that place is on, not of the one the window is on now)
        let s = crate::screens::drawn(&on) as f64;
        self.s.bounds = Some((r.left as f64 / s, r.top as f64 / s, (r.right - r.left) as f64 / s, (r.bottom - r.top) as f64 / s));
        self.s.maximized = zoomed;
        let at = crate::screens::exact_text(&r, &on, &place_key(self.s.bounds.unwrap()));
        self.s.set_line("boundsAt", &at);
        if let Some(e) = *crate::vtest_mixed::EXPECT_CLOSE.lock().unwrap() {
            let got = (r.left, r.top, r.right - r.left, r.bottom - r.top);
            let mini_ok = self.s.mini_left.is_some() && self.s.mini_long > 100.0;
            util::log(&format!("test gaps1: closing in the mini player keeps the normal window's place: {} (saved {got:?}, the window was {e:?}; mini place {:?}, long side {:.0})", if got == e && mini_ok { "ok" } else { "FAILED" }, self.s.mini_left.zip(self.s.mini_top), self.s.mini_long));
        }
        if self.test.is_some() {
            util::log(&format!("test close: bounds {:?} maximized {} mini place {:?} {:?} long {:.0}", self.s.bounds.map(|b| (b.0.round(), b.1.round(), b.2.round(), b.3.round())), if self.s.maximized { "yes" } else { "no" }, self.s.mini_left.map(|v| v.round()), self.s.mini_top.map(|v| v.round()), self.s.mini_long));
        }
        if self.test.is_none() || util::flag("--close-saves") {
            // a slider's change still waiting to be written (0.4 s; closing sooner lost it: code review, 21 Dec)
            if self.glass_save_due.take().is_some() && !util::flag("--slider-close-old") {
                self.save();
            }
            // keep what other windows saved meanwhile, add this window's place
            // (`--close-saves`: a test window saves on closing like a real one, phase 5's migration tests)
            // (a file that can't be read now: this window's own settings, never the defaults)
            let mut fresh = settings::try_load().unwrap_or_else(|| self.s.clone());
            fresh.bounds = self.s.bounds;
            fresh.maximized = self.s.maximized;
            fresh.set_line("boundsAt", &at);
            if self.vid.mini {
                (fresh.mini_left, fresh.mini_top, fresh.mini_long) = (self.s.mini_left, self.s.mini_top, self.s.mini_long);
                if let Some(m) = self.s.line("miniAt").map(|m| m.to_string()) {
                    fresh.set_line("miniAt", &m);
                }
            }
            self.s = fresh;
            self.save();
        }
    }

    /// The slideshow buttons say what a click does now: "Slideshow" or, while it runs, "Stop slideshow" with a stop
    /// sign (1.x; until 1 Dec 2026 they stayed "Slideshow").
    pub(super) fn slide_buttons(&self, ui: &mut Ui) {
        let on = self.slide.is_some();
        let ids: Vec<Id> = self.ch.acts.iter().filter(|(_, a)| **a == A::Slideshow).map(|(i, _)| *i).collect();
        let tip = self.tipk(fvlang::t("action.slideshow"), "slideshow");
        for b in ids {
            if ui.alive(b) {
                ui.set_icon(b, if on { '\u{E71A}' } else { I_SLIDESHOW });
                ui.set_name(b, if on { fvlang::t("menu.stopSlideshow") } else { fvlang::t("action.slideshow") }, if on { fvlang::t("bar.stopSlideshowTip") } else { &tip });
            }
        }
    }

    fn show_bars(&mut self, ui: &mut Ui, on: bool) {
        if self.bars_shown == on {
            return;
        }
        self.bars_shown = on;
        if on {
            self.video_update(ui, true); // the time bar was resting with the bars: where the video is now
        }
        let hide = !on && self.pointer_goes();
        self.pointer_hidden(ui, hide);
        let mo = ui.theme.motion.clone();
        for &id in &self.ch.fade {
            if !ui.alive(id) {
                continue;
            }
            let l = ui.layer(id);
            l.opacity.to_comp(if on { 1.0 } else { 0.0 }, mo.ms(if on { mo.fast } else { mo.slow }), Curve::Out3);
        }
        // the bottom bar glides up a little as it comes; the mini player's controls only fade, all as one (its top
        // layer is the bottom one too: sliding moved Ink's gradient edge down and back)
        if mo.moves() && ui.alive(self.ch.bottom) && !self.vid.mini {
            let l = ui.layer(self.ch.bottom);
            l.dy.to_comp(if on { 0.0 } else { mo.travel(12.0) }, if on { mo.fast } else { mo.slow }, mo.curve);
        }
    }

    // ------------------------------------------------------------------ settings

    fn save(&mut self) {
        if self.test.is_some() && util::arg("--settings").is_none() {
            return; // tests never write the real settings file
        }
        self.s_time = settings::save(&self.s);
        if settings::last_save_failed() && self.settings_not_saved == 0 && !util::flag("--settings-quiet-old") {
            self.settings_not_saved = 1; // told on the next tick (no Ctx here)
        } else if !settings::last_save_failed() && self.settings_not_saved == 2 {
            self.settings_not_saved = 0; // saved again: a later failure is told again (review 19 Dec)
        }
    }

    /// Another window saved: take its settings (look, order...).
    fn sync(&mut self, c: &mut Ctx) {
        // (phase 5: both settings files count: 1.x's settings.ini and settings-2.0.ini)
        let t = settings::stamp();
        if t.is_none() || t == self.s_time {
            return;
        }
        let (ns, nt) = settings::load_now();
        if nt == Some(std::time::UNIX_EPOCH) {
            return; // (still can't be read: keep what this window has)
        }
        settings::taken_over();
        if ns == self.s {
            self.s_time = nt;
            return;
        }
        let old = std::mem::replace(&mut self.s, ns);
        self.s_time = nt;
        util::log("settings: taken over from another window");
        self.apply_settings(c, &old);
        // an open Settings page shows the new values (1.x: "a change in one reaches the others when you switch to them")
        if self.settings_page.is_some() {
            self.rebuild_settings(c.ui);
        }
    }

    fn apply_settings(&mut self, c: &mut Ctx, old: &Settings) {
        if old.language != self.s.language {
            self.language_changed(c);
        }
        self.load_keys();
        crate::tracks::set_gains(&self.s.sound_vol);
        c.ui.tips_on = self.s.tips;
        // anything the token set depends on (look, dark/light, Halo's glow and glass, the Custom look's lines): the whole
        // token set is made again, then the bars (their layout may differ) and Settings
        if look_sig(old) != look_sig(&self.s) {
            let layout_before = (c.ui.theme.layout, c.ui.theme.photo_bar_full, c.ui.theme.main_btn);
            set_theme(c, &self.s);
            self.sync_round(c);
            if layout_before != (c.ui.theme.layout, c.ui.theme.photo_bar_full, c.ui.theme.main_btn) || old.look != self.s.look {
                self.build_chrome(c.ui);
                self.edit_new_bars(c.ui);
            }
            self.rebuild_settings(c.ui);
            self.settings_blur(c.ui);
        }
        // the bars are made again for: Ink's counter and line, the bar editor's lines (bar.<look>.<pill>=), the mini
        // player's speaker, the skip buttons' seconds (their icons), the thumbnail strip
        let bar_lines = |s: &Settings| s.lines_with_prefix("bar.").map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>();
        let mut rebuild = (old.counter != self.s.counter || old.edge_line != self.s.edge_line) && c.ui.theme.layout == Layout::Ink;
        rebuild |= bar_lines(old) != bar_lines(&self.s) && !self.editing();
        rebuild |= old.line("rotateLeft") != self.s.line("rotateLeft") && !self.editing();
        rebuild |= old.mini_volume != self.s.mini_volume && self.vid.mini;
        rebuild |= (old.skip_back, old.skip_forward, old.center_play, old.dim) != (self.s.skip_back, self.s.skip_forward, self.s.center_play, self.s.dim) && self.is_av();
        let strip = old.strip != self.s.strip;
        if strip {
            self.strip_drop(c);
        }
        if rebuild || strip {
            self.build_chrome(c.ui);
            self.edit_new_bars(c.ui);
        }
        if strip {
            self.strip_fill(c);
        }
        // subtitles: on / off, size, languages (and the CC button's light)
        self.subs_draw(c.ui);
        self.sync_video_ui(c.ui);
        // the file that is playing: Repeat, pitch, volume, mute, Even out volume
        if old.repeat != self.s.repeat {
            self.apply_loop();
        }
        if old.even_volume != self.s.even_volume {
            if let Some(f) = self.vid.file.clone() {
                self.level_restart(&f);
            }
        }
        if (old.keep_pitch, old.volume, old.muted, old.even_volume) != (self.s.keep_pitch, self.s.volume, self.s.muted, self.s.even_volume) {
            self.apply_sound();
            if let Some(sl) = self.ch.vvol_slider.filter(|&i| c.ui.alive(i)) {
                c.ui.set_value(sl, self.s.volume * 100.0, false);
            }
        }
        if (old.repeat, old.volume, old.muted) != (self.s.repeat, self.s.volume, self.s.muted) {
            // (the Repeat button, the speaker's icon)
            self.sync_video_ui(c.ui);
        }
        if (old.show, old.order) != (self.s.show, self.s.order) {
            if let Some(f) = self.folder.clone() {
                let (list, used) = files::list(&f, self.s.show, self.s.order);
                c.ui.toast(&fvlang::tf("toast.order", &[("used", fvlang::t(files::order_key(used)))]), I_DONE);
                self.set_folder(c, f, list);
            }
        }
        if old.preload != self.s.preload || old.wrap != self.s.wrap {
            self.plan(c);
        }
        if old.actual_size != self.s.actual_size {
            if let Some(p) = self.shown.clone() {
                self.shown = None;
                self.show(c, &p);
            }
        }
        if old.animations != self.s.animations {
            c.ui.theme.motion.mode = motion_of(&self.s.animations);
        }
        if old.pinned != self.s.pinned {
            c.acts.push(Act::Topmost(self.s.pinned));
        }
    }

    fn setting_changed(&mut self, c: &mut Ctx, k: SetKey, v: usize, on: bool) {
        // looks, glow, counter: the old appearance crossfades into the new (the old frame first, then the change)
        let visual = matches!(k, SetKey::Look | SetKey::Glow | SetKey::Counter | SetKey::Shade | SetKey::EdgeLine | SetKey::BarGlass | SetKey::LookMode);
        if visual && c.ui.theme.motion.mode != MotionMode::Off {
            // a second click while the first still waits for its crossfade: the newest choice wins (a pending change
            // of another setting is made at once)
            if let Some((pk, pv, pon)) = self.pending.take() {
                if pk != k {
                    self.setting_changed_now(c, pk, pv, pon);
                }
            }
            if c.ui.shot.is_none() {
                let ms = c.ui.theme.motion.ms(c.ui.theme.motion.slow).max(120.0);
                c.ui.shot = Some(format!("crossfade:{ms}"));
                self.fade_done = Some(anim::now() + ms as f64 / 1000.0 + 0.1);
            }
            self.pending = Some((k, v, on));
            return;
        }
        self.setting_changed_now(c, k, v, on);
    }

    /// The language changed (Settings > Appearance > Language here, or in another window): every text is made again
    /// at once, no restart. Menus close; Settings stays on its page.
    fn language_changed(&mut self, c: &mut Ctx) {
        let l = fvlang::set(fvlang::Choice::parse(&self.s.language));
        util::log(&format!("language: now {} ({})", l.code(), self.s.language));
        c.ui.close_menu();
        self.build_chrome(c.ui);
        self.edit_new_bars(c.ui);
        self.rebuild_settings(c.ui);
        self.update_texts(c.ui);
        c.acts.push(Act::SetTitle(self.title()));
        if let Some(tb) = self.vid.tb.as_mut() {
            tb.texts_changed();
        }
        self.sync_video_ui(c.ui);
        // (the trim and crop bars follow build_chrome's refit)
        self.grid_language(c);
        self.prac_resized(c);
    }

    fn setting_changed_now(&mut self, c: &mut Ctx, k: SetKey, v: usize, on: bool) {
        let old = self.s.clone();
        match k {
            SetKey::Look => self.s.look = LookId::ALL[v.min(LookId::ALL.len() - 1)].id().into(),
            SetKey::Glow => self.s.glow = v.min(2) as u32,
            SetKey::Counter => self.s.counter = v.min(2) as u32,
            SetKey::Shade => self.s.shade = on,
            SetKey::Motion => self.s.animations = ["Auto", "Full", "Reduced", "Off"][v.min(3)].into(),
            SetKey::OpenFade => self.s.open_fade = on,
            SetKey::Order => self.s.order = v.min(3) as u32,
            SetKey::Show => self.s.show = v.min(4) as u32,
            SetKey::Wrap => self.s.wrap = on,
            SetKey::Pinned => self.s.pinned = on,
            SetKey::Crossfade => self.s.crossfade = on,
            SetKey::RotateLeft => {
                if v == 1 {
                    self.s.set_line("rotateLeft", "1");
                } else {
                    self.s.remove_line("rotateLeft");
                }
            }
            SetKey::Preload => self.s.preload = v.min(3) as u32,
            SetKey::Sleep => self.s.sleep = on,
            SetKey::HealthLog => {
                self.s.health_log = on;
                crate::health_hooks::set_enabled(on);
            }
            SetKey::ConfirmDelete => self.s.confirm_delete = on,
            SetKey::WheelZooms => self.s.wheel_zooms = on,
            SetKey::ActualSize => self.s.actual_size = on,
            SetKey::SaveRotation => self.s.save_rotation = on,
            SetKey::KeepReady => self.s.keep_ready = on,
            SetKey::EdgeLine => self.s.edge_line = v.min(2) as u32,
            SetKey::Autoplay => self.s.autoplay = on,
            SetKey::RepeatVideos => self.s.repeat = on,
            SetKey::SamePitch => self.s.keep_pitch = on,
            SetKey::Resume => self.s.resume = on,
            SetKey::BarGlass => self.s.clear_glass = v == 0,
            SetKey::LookMode => self.s.look_mode = v.min(2) as u32,
            SetKey::Language => self.s.language = fvlang::Choice::from_index(v).value().into(),
            SetKey::EvenVolume => self.s.even_volume = on,
            SetKey::AtEnd => self.s.play_next = v == 1,
            SetKey::HideDelay => self.s.hide_delay = [1.5, 2.5, 5.0, 0.0][v.min(3)],
            SetKey::SlideSeconds => self.s.slide_seconds = [2, 4, 8][v.min(2)],
            SetKey::MiniVolume => self.s.mini_volume = on,
            SetKey::SkipBackLen | SetKey::SkipFwdLen => {
                let secs = [5, 10, 15, 30, 60][v.min(4)];
                if k == SetKey::SkipBackLen { self.s.skip_back = secs } else { self.s.skip_forward = secs }
            }
            SetKey::Strip => self.s.strip = on,
            SetKey::Tips => self.s.tips = on,
            SetKey::CenterPlay => self.s.center_play = v.min(2) as u32,
            SetKey::Dim => self.s.dim = on,
            SetKey::FadePaused => self.s.fade_paused = on,
            SetKey::Subs => self.s.set_line("subs", if on { "1" } else { "0" }),
            SetKey::SubSize => self.s.set_line("subSize", &v.min(2).to_string()),
            SetKey::CapEngine => self.s.set_line("captionEngine", &v.min(2).to_string()),
            SetKey::CapLang => self.s.set_line("captionLang", fvcaptions::whisper::LANGUAGE_CODES[v.min(fvcaptions::whisper::LANGUAGE_CODES.len() - 1)]),
            SetKey::SubLangs => {
                self.s.set_line("subsOrig", if v != 2 { "1" } else { "0" });
                self.s.set_line("subsEn", if v != 1 { "1" } else { "0" });
            }
            SetKey::LearnWords => self.s.set_line("learnWords", if on { "1" } else { "0" }),
            SetKey::LearnPause => self.s.set_line("learnPause", if on { "1" } else { "0" }),
            SetKey::LearnTo => self.s.set_line("learnTo", if v == 1 { "1" } else { "0" }),
            SetKey::LearnEnTo => self.s.set_line("learnEnTo", if v == 1 { "1" } else { "0" }),
            SetKey::LineEngine => self.s.set_line("lineEngine", &v.min(2).to_string()),
            SetKey::WheelMode => self.s.wheel_zooms = v == 1,
            SetKey::DoubleClick => self.set_mouse("double", if v == 0 { "fullscreen" } else { "none" }),
            SetKey::MiddleButton => self.set_mouse("middle", ["none", "mute", "play", "fullscreen", "next"][v.min(4)]),
        }
        self.apply_settings(c, &old);
        self.save();
        if matches!(k, SetKey::LearnWords | SetKey::LearnPause | SetKey::LearnTo | SetKey::LearnEnTo | SetKey::LineEngine) {
            self.words_setting(c);
        }
        // (the Yandex key's row is there only while Yandex is chosen)
        if k == SetKey::LineEngine && self.settings_page.is_some() {
            self.words.key_note.clear();
            self.rebuild_settings(c.ui);
        }
    }

    // ------------------------------------------------------------------ sleeping

    /// Minimized / hidden: let go of every picture (memory back to Windows); `wake` loads them again.
    fn sleep(&mut self, c: &mut Ctx) {
        // (practising: the scene stops, nothing is let go)
        if self.practice_open() {
            return self.prac_pause();
        }
        if self.asleep || !self.s.sleep || self.test.as_ref().map(|t| t.keep_awake()).unwrap_or(false) {
            return;
        }
        if self.vid.player.as_ref().map(|p| p.playing()).unwrap_or(false) {
            return; // a playing video or song goes on (its sound is heard)
        }
        // a paused video or song: its player goes (memory), and `wake` brings it back at this very place, paused.
        // (Until 30 Nov 2026 nothing brought it back: after minimizing, the window showed the first picture, the
        // time bar stood still and a click on the video did nothing until Play was pressed, because a click
        // on the picture is only a video's when there is a player.)
        self.vid.asleep_at = self.vid.player.as_ref().zip(self.vid.file.clone()).map(|(p, f)| (f, p.position()));
        self.video_let_go(c);
        self.asleep = true;
        self.gif_stop(c);
        let n = self.slots.len();
        // keep a small copy to show the moment the window is back (decoded now, while nobody looks)
        if let Some(p) = self.shown.clone() {
            let media = files::media_of(&p).unwrap_or(Media::Photo);
            let id = images::acquire(&p, media, ((self.max_px.0 / 4).max(1), (self.max_px.1 / 4).max(1)), 20, self.hwnd, &c.gfx.tx, false);
            self.sleep_thumb = Some(id);
        }
        for (_, s) in self.slots.drain() {
            images::release(s.id, self.hwnd, &c.gfx.tx);
            if let Some(q) = s.quick {
                images::release(q, self.hwnd, &c.gfx.tx);
            }
            if let Some(f) = s.full_id {
                images::release(f, self.hwnd, &c.gfx.tx);
            }
        }
        self.shown = None;
        util::log(&format!("sleep: let go of {n} pictures"));
    }

    fn wake(&mut self, c: &mut Ctx) {
        if !self.asleep {
            return;
        }
        self.asleep = false;
        let stand_in = matches!(c.ui.n(self.stage).kind, Kind::Image { id, .. } if Some(id) == self.sleep_thumb);
        util::log(&format!("wake: small copy on screen at once: {stand_in}"));
        self.wake_at = Some(anim::clock());
        self.asked_at = anim::clock();
        self.plan(c);
        // the file on screen gets its player back (a video or a song), where it was, paused
        self.video_follow(c);
        self.sync_video_ui(c.ui);
    }
}

pub fn glow_k(g: u32) -> f32 {
    [0.0, 0.5, 1.0][g.min(2) as usize]
}

pub fn motion_of(a: &str) -> MotionMode {
    match a {
        "Reduced" => MotionMode::Reduced,
        "Off" => MotionMode::Off,
        "Full" | "On" => MotionMode::Full,
        _ => {
            if crate::theme::windows_animations_on() {
                MotionMode::Full
            } else {
                MotionMode::Reduced
            }
        }
    }
}

impl Viewer {
    fn relist_async(&mut self, c: &mut Ctx, folder: PathBuf) {
        let out = self.relisted.clone();
        let (show, order) = (self.s.show, self.s.order);
        let hwnd = c.hwnd.0 as isize;
        std::thread::Builder::new()
            .name("relist".into())
            .spawn(move || {
                unsafe {
                    let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
                }
                let (v, _) = files::list(&folder, show, order);
                *out.lock().unwrap() = Some((folder, v, util::thread_id()));
                unsafe {
                    let _ = PostMessageW(Some(HWND(hwnd as _)), WM_APP_LISTED, WPARAM(1), LPARAM(0));
                }
            })
            .ok();
    }

    /// The folder listed again after a change (GAPS B23): the new list, the file on screen gone or a file arriving.
    fn relisted(&mut self, c: &mut Ctx) {
        let Some((f, list, tid)) = self.relisted.lock().unwrap().take() else { return };
        util::log(&format!("folder listed again: {} files (on thread {tid}, the window's is {})", list.len(), util::thread_id()));
        self.t_relist_threads = Some((tid, util::thread_id()));
        if self.folder.as_ref() != Some(&f) {
            return; // another folder meanwhile
        }
        // the folder can't be read (a network or a stick that is away): that is no empty folder; what is on screen stays, and it is
        // looked at again every 5 s until it is back (second code review, J4)
        if list.is_empty() && !self.files.is_empty() && !files::there_within(&f, 300) {
            util::log("folder listed again: it can't be read now, the list stays");
            self.watch_due = Some(anim::now() + 5.0);
            return;
        }
        {
            {
                {
                    let gone = self.cur.as_ref().map(|p| !p.exists()).unwrap_or(false);
                    let i = self.cur_index();
                    let old: Vec<PathBuf> = self.files.iter().map(|e| e.path.clone()).collect();
                    let was_empty = self.cur.is_none();
                    self.set_folder(c, f.clone(), list);
                    if gone {
                        // 1.x: several gone at once: the next one that is still there (then the one before)
                        let next = i.and_then(|i| old.iter().skip(i + 1).chain(old.iter().take(i).rev()).find(|p| self.files.iter().any(|e| &e.path == *p)).cloned());
                        match next {
                            Some(p) => self.go_path(c, p),
                            None if !self.files.is_empty() => self.go_index(c, i.unwrap_or(0).min(self.files.len() - 1)),
                            None => self.show_empty_folder(c, f),
                        }
                    } else if was_empty && self.empty_folder.is_some() {
                        // the folder was empty and a file arrived: it is shown (until 1 Dec 2026 the window stayed empty)
                        if let Some(p) = self.files.first().map(|e| e.path.clone()) {
                            self.go_path(c, p);
                        }
                    }
                }
            }
        }
    }

    /// Window corners (GAPS E8; 1.x rounded a see-through window). Since 5 Dec 2026 square: see inside.
    /// `--round-always` rounds any look's window with the old region (tests).
    /// GAPS A12 (1.x Animations: "full screen and the mini player fade through"): the window takes its new shape at
    /// once and fades in from its own colour (never slower to get there; nothing with Animations off).
    pub(super) fn fade_through(&mut self, c: &mut Ctx) {
        if c.ui.theme.motion.mode == MotionMode::Off {
            return;
        }
        let ms = c.ui.theme.motion.ms(c.ui.theme.motion.normal).max(120.0);
        let col = if self.vid.player.is_some() || self.fullscreen { crate::util::Color::grey(0.0, 1.0) } else { c.ui.theme.window };
        c.ui.cover_next = Some((ms, col));
    }

    pub(super) fn sync_round(&mut self, c: &mut Ctx) {
        let t = &c.ui.theme;
        let zoomed = unsafe { windows::Win32::UI::WindowsAndMessaging::IsZoomed(windows::Win32::Foundation::HWND(self.hwnd as _)).as_bool() };
        // SQUARE corners (5 Dec 2026 report: the curve was a jagged staircase with a grey triangle outside
        // it; if Windows 10 can't do smooth corners with the glass, square ones instead). It can't: a smooth curve needs
        // per-pixel alpha at the edge AND a backdrop that stops at the curve, but Windows 10 draws its blur / acrylic
        // over the window's rectangle or its 1-bit region (SetWindowRgn: no anti-aliasing = the staircase; acrylic
        // ignores even that at the corners = the triangle). Only FastViewer's own live glass (`--backdrop 5`) could do
        // both, and it hides the window from screenshots and screen sharing (turned down). Windows 11 rounds every
        // window smoothly itself (DWMWA_WINDOW_CORNER_PREFERENCE, set when the window is made), so the own region is
        // never needed there either. `--round-always` keeps the old region for tests.
        let see = util::flag("--round-always");
        let on = see && t.r_window > 0.0 && !self.fullscreen && !self.vid.mini && !zoomed;
        let r = if on { (t.r_window * c.ui.scale).round() } else { 0.0 };
        if r != c.ui.window_round {
            c.ui.window_round = r;
            let ri = r as i32;
            c.acts.push(Act::Call(Box::new(move |h| crate::window::set_round(h, ri))));
        }
    }
}

pub(super) fn touch_all(ui: &mut Ui) {
    for n in ui.nodes.iter_mut() {
        if let Some(l) = n.layer.as_mut() {
            l.dirty = true;
        }
    }
    ui.base_dirty = true;
}

/// Everything the token set is made from (a change means a new token set).
pub(crate) fn look_sig(s: &Settings) -> String {
    let mut k = format!("{}|{}|{}|{}|{}", s.look, s.look_mode, s.glow, (s.glass * 100.0).round() as i32, s.shade);
    if s.look == "Custom" {
        for (a, b) in s.lines_with_prefix("custom") {
            k += &format!("|{a}={b}");
        }
    }
    k
}

/// Makes the look's token set again from the settings, keeping the motion level.
fn set_theme(c: &mut Ctx, s: &Settings) {
    let mode = c.ui.theme.motion.mode;
    let t: Theme = crate::looks::from_settings(s);
    let dark = t.dark;
    c.ui.theme = t;
    c.ui.theme.motion.mode = mode;
    c.ui.layout_dirty = true;
    touch_all(c.ui);
    c.acts.push(Act::SetDark(dark));
    let (see, blur) = (c.ui.theme.window.a < 0.999, c.ui.theme.blur_behind);
    c.acts.push(Act::Call(Box::new(move |h| crate::window::set_see_through(h, see, blur))));
}

impl Viewer {
    /// The graphics card was lost and the renderer made its devices again (gfx.rs `recover`): the pictures go
    /// again (as after sleep), the thumbnails and the timeline's pictures too, and a video or song gets a new player
    /// at the same second, playing if it was (the way a jammed player is repaired).
    fn device_reset_now(&mut self, c: &mut Ctx) {
        let av = self.vid.player.as_ref().zip(self.vid.file.clone()).map(|(p, f)| (f, p.position(), p.playing()));
        crate::system::kept_running("the graphics card was lost; its devices were made again");
        util::log(&format!("device reset: {} pictures again{}", self.slots.len(), av.as_ref().map(|(f, t, pl)| format!("; {} at {t:.2} s {}", files::name(f), if *pl { "playing" } else { "paused" })).unwrap_or_default()));
        if let Some(old) = self.vid.player.take() {
            c.ui.video_live = None;
            old.let_go();
        }
        self.gif_stop(c); // (its frames were on the lost card: the stage stayed empty: second code review, I2)
        // (the renderer forgot every picture once; ids asked for since then are this window's own: let go)
        for s in std::mem::take(&mut self.slots).into_values() {
            for id in [Some(s.id), s.quick, s.full_id].into_iter().flatten() {
                images::release(id, self.hwnd, &c.gfx.tx);
            }
        }
        if let Some(t) = self.sleep_thumb.take() {
            images::release(t, self.hwnd, &c.gfx.tx);
        }
        self.shown = None;
        self.grid_device_reset(c);
        if !self.asleep {
            self.asked_at = anim::clock();
            self.plan(c);
        }
        if let Some((f, pos, playing)) = av {
            if self.cur.as_ref() == Some(&f) && !self.asleep {
                self.vid.asleep_at = Some((f.clone(), pos));
                self.vid.file = Some(f.clone());
                self.video_make(c, &f);
                if let Some(np) = self.vid.player.as_ref() {
                    np.set_playing(playing);
                }
            } else {
                self.vid.file = None;
                self.vid.asleep_at = Some((f, pos));
            }
        }
        self.sync_video_ui(c.ui);
        touch_all(c.ui);
    }
}

/// Photos whose turn went into the file (for the other windows: MSG_TURNED with the place in this list).
static TURNED: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());
const MSG_TURNED: usize = 24;
fn turned_tell(p: &Path, me: isize) {
    let n = {
        let mut l = TURNED.lock().unwrap();
        l.push(p.to_path_buf());
        l.len() - 1
    };
    for h in crate::app::windows_open().into_iter().filter(|h| *h != me) {
        unsafe {
            let _ = PostMessageW(Some(HWND(h as _)), crate::player::WM_APP_VIDEO, WPARAM(MSG_TURNED), LPARAM(n as isize));
        }
    }
}

impl App for Viewer {
    fn device_reset(&mut self, c: &mut Ctx) {
        self.device_reset_now(c);
        self.prac_device_reset(c);
    }

    fn title(&self) -> String {
        self.cur.as_ref().map(|p| fvlang::tf("title.file", &[("name", &files::name(p))])).unwrap_or("FastViewer".into())
    }

    fn as_viewer(&mut self) -> Option<&mut Viewer> {
        Some(self)
    }

    fn ready(&self) -> bool {
        self.shown.is_some() || self.cur.as_ref().map(|p| self.slots.get(p).map(|s| s.failed.is_some()).unwrap_or(false)).unwrap_or(true)
    }

    fn event(&mut self, c: &mut Ctx, ev: Ev) {
        if self.edit_event(c, &ev) {
            return;
        }
        if self.words_event(c, &ev) || self.subed_event(c, &ev) || self.card_event(c, &ev) || self.trim_event(c, &ev) || self.crop_event(c, &ev) {
            return;
        }
        if self.grid_event(c, &ev) || self.prac_event(c, &ev) {
            return;
        }
        if self.settings_event(c, &ev) {
            return;
        }
        if let (Some((_, b, _)), Ev::Click(id)) = (self.set.notice, &ev) {
            if *id == b {
                return self.notice_undo(c);
            }
        }
        if self.pop_event(c, &ev) || self.time_label_click(c, &ev) {
            return;
        }
        self.pop_left(c.ui, &ev);
        if let Ev::Click(id) = &ev {
            if Some(*id) == self.failed_btn && self.failed_card.map(|f| c.ui.alive(f) && c.ui.inside(*id, f)).unwrap_or(false) {
                return self.act(c, A::OpenWith);
            }
            if Some(*id) == self.failed_fix && self.failed_card.map(|f| c.ui.alive(f) && c.ui.inside(*id, f)).unwrap_or(false) {
                return self.make_playable(c);
            }
            if Some(*id) == self.failed_store && self.failed_card.map(|f| c.ui.alive(f) && c.ui.inside(*id, f)).unwrap_or(false) {
                // Microsoft's MPEG-2 Video Extension (free) or HEVC Video Extensions
                shell::open_link(if self.failed_store_hevc { "ms-windows-store://pdp/?ProductId=9NMZLZ57R3T7" } else { "ms-windows-store://pdp/?ProductId=9N95Q1ZZPMH4" });
                return;
            }
            if let Some((_, p)) = self.recent_btns.iter().find(|(b, _)| b == id).cloned() {
                return self.open(c, &p);
            }
            if Some(*id) == self.recent_clear {
                self.recent_pick(c, menus::M_RECENT_CLEAR);
                return;
            }
        }
        match ev {
            Ev::Click(id) | Ev::Toggle(id, _) if self.ch.acts.contains_key(&id) => {
                let a = self.ch.acts[&id];
                self.act(c, a);
            }
            Ev::Menu(_, item) if self.recent_pick(c, item) => {}
            Ev::Menu(_, item) if self.menu_action(c, item) => {}
            Ev::Menu(_, item) if self.video_menu_item(c, item) => {}
            Ev::Menu(_, item) if self.subs_menu_item(c, item) => {}
            Ev::Value(id, v) if Some(id) == self.ch.vseek => self.video_seek_value(c, v),
            Ev::Value(id, v) if Some(id) == self.ch.vvol_slider => self.set_volume(c, v / 100.0, true),
            Ev::Menu(_, item) => {
                if let Some(a) = a_from(item) {
                    self.act(c, a);
                }
            }
            Ev::Dialog(d, b) if self.import_answer(c, d, b) => {}
            Ev::Dialog(d, b) if self.beta_card_answer(c, d, b) => {}
            Ev::Dialog(d, b) if self.dialog.as_ref().map(|x| x.0) == Some(d) => {
                let (_, p, forever) = self.dialog.take().unwrap();
                if b == 0 {
                    // (first: `delete` may ask its own question)
                    self.del_paused = false;
                    self.delete(c, &p, forever);
                    return;
                } else if std::mem::take(&mut self.del_paused) && self.vid.file.as_deref() == Some(p.as_path()) && self.vid.player.as_ref().is_some_and(|pl| !pl.playing()) {
                    self.toggle_play(c);
                }
                self.del_paused = false;
            }
            // right-click on Rotate turns the other way (like 1.x)
            Ev::Context(id, _, _) if !self.chrome_hidden() && matches!(self.ch.acts.get(&id), Some(A::Rotate) | Some(A::RotateLeft)) => {
                let a = if self.ch.acts.get(&id) == Some(&A::Rotate) { A::RotateLeft } else { A::Rotate };
                self.act(c, a);
            }
            Ev::Context(id, x, y) if self.recent_context(c, id, x, y) => {}
            Ev::Context(id, x, y) => self.context_menu(c, id, x, y),
            Ev::Value(id, v) if Some(id) == self.ch.zoom_slider => {
                let z = 20f32.powf(v / 100.0);
                self.zoom_to(c, z, None, false);
            }
            _ => {}
        }
    }

    fn key(&mut self, c: &mut Ctx, vk: u16, shift: bool, ctrl: bool) -> bool {
        self.activity(c);
        let k = VIRTUAL_KEY(vk);
        // Esc: the time bar in the hand goes back to where the video was; else the open speed popup closes
        if k == VK_ESCAPE {
            if self.scrub_held(c.ui) {
                self.scrub_undo(c);
                return true;
            }
            if !util::flag("--pop-close-old") && self.speed_pop_shut(c.ui) {
                return true;
            }
        }
        if self.set.eyedrop && k == VK_ESCAPE {
            self.eyedrop_pick(c, -1.0, -1.0);
            return true;
        }
        if self.editing() {
            // arranging the bars: Esc leaves, Ctrl+Z / Ctrl+Y undo and redo; Enter / Space / Tab stay with the
            // card's own buttons; nothing else acts
            self.edit_key(c, vk, shift, ctrl);
            return true;
        }
        if self.grid_open() {
            return self.grid_key(c, vk, shift, ctrl);
        }
        if self.practice_open() {
            return self.prac_key(c, vk, shift, ctrl);
        }
        // the delete question is open: no key reaches the file behind it (Esc, Enter and Tab are the question's own
        // and never come here). Until 30 Nov 2026 the arrows switched files and Ctrl+R turned the picture under it.
        if self.dialog.is_some() {
            return true;
        }
        // the word card and My words: Esc, Delete
        if self.words_key(c, vk) {
            return true;
        }
        // the subtitle editor: Esc, Ctrl+Z, Delete on its list; next / previous file are off
        if self.subed_key(c, vk, shift, ctrl) {
            return true;
        }
        // trimming / cropping: their own keys; the keys that would change the file are off
        if self.trim_key(c, vk, shift, ctrl) || self.crop_key(c, vk, shift, ctrl) {
            return true;
        }
        // undo / redo of look changes (Settings, or right after an import)
        let in_text = c.ui.focus.map(|f| matches!(c.ui.n(f).kind, Kind::TextBox(_))).unwrap_or(false);
        if ctrl && !in_text && (self.settings_page.is_some() || self.set.notice.is_some()) && (k == VK_Z || k == VK_Y) {
            if (k == VK_Z) != shift { self.look_undo(c) } else { self.look_redo(c) }
            if self.settings_page.is_some() { self.rebuild_settings(c.ui); }
            return true;
        }
        if self.settings_page.is_some() {
            if k == VK_ESCAPE {
                if self.set.picker.is_some() {
                    self.picker_close(c.ui);
                } else if !self.set.query.is_empty() {
                    self.set.query.clear();
                    self.rebuild_settings(c.ui);
                } else {
                    self.close_settings(c.ui);
                }
                return true;
            }
            if ctrl && k == VK_F {
                c.ui.set_focus(self.set.search);
                return true;
            }
            // its own key closes it again (a key pressed again undoes itself)
            if !in_text && self.key_is(vk, shift, ctrl, "settings") {
                self.close_settings(c.ui);
                return true;
            }
            return false;
        }
        self.key_action(c, vk, shift, ctrl, false)
    }

    fn key_alt(&mut self, c: &mut Ctx, vk: u16, shift: bool, ctrl: bool) -> bool {
        if self.grid_open() || self.practice_open() || self.settings_page.is_some() || self.set.eyedrop || self.editing() {
            return false;
        }
        self.activity(c);
        self.key_action(c, vk, shift, ctrl, true)
    }

    fn wheel(&mut self, c: &mut Ctx, notches: f32) {
        // practising: the card has scrolled if it could; over the scene it is the volume, nothing reaches the file
        // behind it
        if self.practice_open() {
            return self.prac_wheel(c, notches);
        }
        // The mini player's speaker by its PLACE, not by "the button the pointer is on": right after a switch the
        // new file's buttons are not laid out yet, and buttons that have faded out take no pointer. (30 Nov 2026,
        // from the real screen: now and then the wheel on the speaker switched the video; and with the buttons
        // faded out and the volume number of the turn before still showing, a turn of the wheel was thrown away.)
        if self.vid.mini && c.ui.layout_dirty {
            c.ui.layout();
        }
        let (mx, my) = c.ui.mouse;
        let on_speaker = self.vid.mini && self.ch.vvol.filter(|&b| c.ui.alive(b) && c.ui.shown_all(b) && c.ui.n(b).rect.w > 0.0 && c.ui.n(b).rect.inset(-3.0).contains(mx, my)).is_some();
        // Which of the bar's own wheel controls this step is for (round 4, 6 Dec 2026: as soon as the
        // mouse has left the volume control, the wheel must switch videos straight away; only a scroll that's still
        // going on while the pointer slides off may stay on the volume): the one under the pointer (the number pill
        // over the speaker / the speed chip counts as it), else the one the last step went to if that was under
        // WHEEL_GAP ago (a scroll
        // still going on), else none. (Until 13:50 the volume number blocked the wheel everywhere for 1.1 s + its fade.)
        let now = anim::now();
        let hot = c.ui.hot.filter(|&h| c.ui.alive(h));
        let in_pop = |p: &Option<Pop>| p.as_ref().zip(hot).map(|(p, h)| c.ui.alive(p.id) && inside(c.ui, h, p.id)).unwrap_or(false);
        let under = if on_speaker || hot.is_some() && hot == self.ch.vvol || in_pop(&self.vid.vol_pop) {
            Some(1u8)
        } else if hot.is_some() && hot == self.ch.vspeed || in_pop(&self.vid.spd_pop) {
            Some(2)
        } else if hot.is_some() && hot == self.ch.vseek && util::flag("--seek-wheel") {
            // (13 Dec 2026: over the time bar the wheel must switch videos like anywhere else on the
            // picture; only the volume control and the skip buttons themselves (where they're visible) use the
            // wheel for something else. The 5 s a notch came from the 1.x list, never asked for; `--seek-wheel`
            // = before, the test's control)
            Some(3)
        } else if hot.is_some() && (hot == self.ch.vskipb || hot == self.ch.vskipf) && !util::flag("--no-skip-wheel") {
            // (`--no-skip-wheel`: before, the wheel over a skip button switched files)
            Some(if hot == self.ch.vskipb { 4 } else { 5 })
        } else {
            None
        };
        let gap = if util::flag("--wheel-gap-old") { 1.6 } else { WHEEL_GAP };
        let mut going = self.wheel_own.filter(|&(_, t)| now - t < gap).map(|(k, _)| k);
        // (the volume slider takes the wheel in the UI itself: its last step counts as the volume's)
        if going.is_none() && c.ui.wheel_slider.map(|(s, t)| Some(s) == self.ch.vvol_slider && now - t < gap).unwrap_or(false) {
            going = Some(1);
        }
        // Round 5 (once the pointer leaves the volume, the ongoing scroll should do nothing at all (no volume,
        // no switching) until a pause, then the next scroll switches videos; the video also looked a bit glitchy): a
        // scroll belongs to the control it started on. Off it, every step of that scroll is swallowed, also on
        // another control: the time bar lies right above the volume, and a scroll sliding up off the volume jumped
        // the video 5 s a step there (round 4). It stays "going on" (kind 0) until a pause of WHEEL_GAP.
        // `--wheel-cont-old`: round 4 (the control under the pointer, else the one the scroll was on).
        let own = if util::flag("--wheel-cont-old") || util::flag("--wheel-gap-old") {
            under.or(going.filter(|&k| k != 0))
        } else {
            match going {
                Some(k) if under != Some(k) => {
                    self.wheel_own = Some((0, now));
                    if self.test.is_some() && util::flag("--wheel-debug") {
                        util::log(&format!("wheel {notches:+}: at {mx:.0},{my:.0} hot {:?}: off the control the scroll began on, still going on -> nothing", hot.map(|h| c.ui.n(h).name.clone())));
                    }
                    return;
                }
                _ => under,
            }
        };
        self.wheel_own = own.map(|k| (k, now));
        if self.test.is_some() && util::flag("--wheel-debug") {
            util::log(&format!("wheel {notches:+}: at {mx:.0},{my:.0} hot {:?} -> {}", hot.map(|h| c.ui.n(h).name.clone()), match own { Some(1) => "volume", Some(2) => "speed", Some(3) => "time bar", Some(4) => "skip back", Some(5) => "skip forward", _ => "the viewer" }));
        }
        let on_own = own.is_some();
        // the grid owns the wheel (it scrolled already if it could): Ctrl + wheel changes the tile size, nothing
        // ever reaches the file behind it
        if self.grid_open() {
            let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) < 0 };
            if ctrl && c.ui.open_menu.is_none() && c.ui.modal.is_none() {
                let s = self.s.grid_size as i32 + if notches > 0.0 { 1 } else { -1 };
                self.grid_set_size(c, s);
            }
            return;
        }
        if self.wheel_blocked(c.ui, on_own) {
            return;
        }
        // trimming / cropping: the wheel never changes the file (their bars have no use for it)
        if (self.trimming() || self.ed.crop.is_some()) && !on_own {
            return;
        }
        // a skip button: its seconds go up / down (an idea from 6 Dec 2026: the wheel over a skip button only
        // changes the amount, never switches files)
        if own == Some(4) || own == Some(5) {
            self.skip_wheel(c, own == Some(4), notches);
            return;
        }
        // The mini player: the wheel over its buttons never changes the file (1.x), whether they show or not.
        if self.vid.mini {
            if self.test.is_some() && util::flag("--wheel-debug") {
                let vr = self.ch.vvol.map(|b| (c.ui.alive(b), c.ui.shown_all(b), c.ui.n(b).rect));
                util::log(&format!("wheel in mini: at {mx:.0},{my:.0} speaker {on_speaker} ({vr:?}) button {:?} bars {} vol {}", self.mini_button_at(c.ui, mx, my).map(|b| c.ui.n(b).name.clone()), self.bars_shown, self.s.volume));
            }
            if own == Some(1) || self.mini_button_at(c.ui, mx, my).is_some() {
                self.show_bars(c.ui, true);
                if own == Some(1) {
                    let v = self.s.volume + 0.05 * notches;
                    self.set_volume(c, v, false);
                }
                return;
            }
        }
        if own == Some(1) {
            let v = self.s.volume + 0.05 * notches;
            self.set_volume(c, v, false);
            if let Some(sl) = self.ch.vvol_slider {
                c.ui.set_value(sl, self.s.volume * 100.0, true);
            }
            return;
        }
        if own == Some(2) {
            self.speed_wheel(c, notches);
            return;
        }
        // over the time bar: 5 seconds a notch (only with `--seek-wheel`, before 13 Dec 2026)
        if own == Some(3) {
            self.skip(c, if notches > 0.0 { 5.0 } else { -5.0 });
            return;
        }
        let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) < 0 };
        // (1.x: the wheel zooms if it is set to, Ctrl + wheel always; a zoomed-in picture does not change that)
        if self.s.wheel_zooms || ctrl {
            let z0 = self.zoom(c.ui);
            let mut z = z0 * 1.2f32.powf(notches);
            // the wheel stops at 100% (actual size) on the way, like the keys (the user, 20 Dec 2026; it stepped
            // over it: 99% -> 118%. `--wheel-zoom-old` = before)
            let a = self.actual_z(c.ui);
            if !util::flag("--wheel-zoom-old") && ((z0 < a * 0.999 && z > a * 1.001) || (z0 > a * 1.001 && z < a * 0.999)) {
                z = a;
            }
            let m = c.ui.mouse;
            self.zoom_to(c, z, Some(m), true);
        } else {
            self.step(c, if notches > 0.0 { -1 } else { 1 });
        }
    }

    fn activity(&mut self, c: &mut Ctx) {
        self.last_activity = anim::now();
        self.prac_pointer(c, true);
        // (the window's size changed under an open Settings: the welcome screen is fitted once that is closed)
        if self.welcome.is_some() {
            self.welcome_refit(c);
        }
        if self.settings_page.is_some() {
            self.settings_tick(c);
        }
        self.trim_at = Some(self.last_activity + 6.0);
        self.words_move(c);
        if (self.test.is_none() || util::flag("--real-pointer")) && self.slide.is_none() {
            self.show_bars(c.ui, true);
        }
        self.slide_pointer(c.ui);
    }

    /// Like 1.x: the controls fade as soon as the pointer leaves the window (not with "Never", an open menu,
    /// Settings, a dialog or a press held outside).
    fn pointer_left(&mut self, c: &mut Ctx) {
        self.words_move(c);
        if self.test.is_none() || util::flag("--real-pointer") {
            self.prac_pointer(c, false);
            self.bars_leave(c);
        }
    }

    fn before_frame(&mut self, c: &mut Ctx) {
        self.subs_place_now(c.ui);
    }

    fn after_input(&mut self, c: &mut Ctx) {
        self.feel_sync(c);
        // Settings opened from the mini player has closed: back to the mini player (not when Settings gave way to
        // the bar editor, the grid or the subtitle editor, or the window is in another state that has no mini player)
        if self.set.back_to_mini && self.settings_page.is_none() {
            self.set.back_to_mini = false;
            if !self.vid.mini && !self.editing() && !self.grid_open() && !self.subed_open() && !self.fullscreen && self.vid.player.is_some() {
                util::log("mini player: back after Settings");
                self.toggle_mini(c);
            }
        }
    }

    fn timers(&mut self, c: &mut Ctx) {
        let now = anim::now();
        self.words_undo_late(c);
        let busy = self.card_busy();
        if busy != self.job_noted {
            self.job_noted = busy;
            crate::system::job_note(self.hwnd, busy);
        }
        if self.set.notice.is_some() {
            self.settings_tick(c);
        }
        // things are quiet: memory touched only while starting or switching goes back to Windows (Task Manager counts
        // what is in RAM; playing touches ~20-25 MB; the rest was set-up). Pages needed again come back from RAM's
        // standby list, not from disk. Measured: no slower switching, no skipped pictures.
        if self.trim_at.map(|t| now >= t - 0.01).unwrap_or(false) {
            self.trim_at = None;
            if !util::flag("--no-idle-trim") {
                unsafe {
                    let _ = windows::Win32::System::Threading::SetProcessWorkingSetSize(windows::Win32::System::Threading::GetCurrentProcess(), usize::MAX, usize::MAX);
                }
                self.mem_at = Some(now + 1.0);
            }
        }
        if self.mem_at.map(|t| now >= t - 0.01).unwrap_or(false) {
            self.mem_at = None;
            fvhealth::memory_after_idle(util::private_ws_mb());
        }
        let delay = if self.s.hide_delay > 0.0 { self.s.hide_delay as f64 } else { f64::INFINITY };
        if (self.test.is_none() || util::flag("--real-pointer") || util::flag("--fade-by-time")) && self.bars_shown && now >= self.last_activity + delay - 0.01 {
            let over = c.ui.hot.map(|h| self.ch.fade.iter().any(|&l| inside(c.ui, h, l))).unwrap_or(false);
            // (1.x: the controls stay while a video is paused, unless "Hide controls on a paused video too")
            let paused_stays = !self.s.fade_paused && self.vid.player.as_ref().map(|p| !p.playing() && !p.audio_only()).unwrap_or(false) && self.vid.file.as_ref().and_then(|f| files::media_of(f)) == Some(Media::Video);
            if c.ui.open_menu.is_none() && !over && !paused_stays && c.ui.captured.is_none() && self.settings_page.is_none() && !self.grid_open() && !self.practice_open() && !self.editing() && c.ui.modal.is_none() && self.shown.is_some() {
                self.show_bars(c.ui, false);
            } else {
                self.last_activity = now;
            }
        }
        self.feel_timers(c);
        self.words_timer(c);
        self.gif_tick(c, now);
        self.grid_timers(c, now);
        self.jobs_tick(c);
        self.caps_tick(c);
        if self.ed.trim.as_ref().map(|t| now >= t.due() - 0.01).unwrap_or(false) {
            self.trim_tick(c);
        }
        if self.vid.mini_due.map(|t| now >= t - 0.01).unwrap_or(false) {
            self.mini_fit(c);
        }
        if self.glass_save_due.map(|t| now >= t - 0.01).unwrap_or(false) {
            self.glass_save_due = None;
            self.save();
        }
        if self.set.glass_drop_at.map(|t| now >= t - 0.01).unwrap_or(false) {
            self.glass_drop_due(c.ui);
        }
        if self.vid.ahead_due.map(|t| now >= t - 0.01).unwrap_or(false) {
            self.vid.ahead_due = None;
            self.learn_ahead();
        }
        if self.inactive_since.map(|t| now >= t + 30.0 - 0.01).unwrap_or(false) && !self.trimmed && !self.asleep {
            self.trim(c);
        }
        if self.fade_done.map(|t| now >= t - 0.01).unwrap_or(false) {
            self.fade_done = None;
            c.ui.base_dirty = true;
        }
        if self.slide.is_some() && self.vid.player.as_ref().map(|p| p.playing()).unwrap_or(false) {
            self.slide = Some(now + self.s.slide_seconds as f64); // videos play to their end (then the next file)
        }
        // (a right-click menu is open: the file it is about stays; Delete took the next one: second code review, L3)
        if let Some(t) = self.step_due {
            if self.slide_rests() {
                self.step_due = None;
            } else if now >= t - 0.01 {
                if c.ui.open_menu.is_some() {
                    self.step_due = Some(now + 0.3);
                } else if self.vid.player.as_ref().is_some_and(|p| p.ended()) {
                    self.step(c, 1);
                } else {
                    self.step_due = None;
                }
            }
        }
        if let Some(t) = self.vid.place_due {
            if now >= t - 0.01 {
                self.vid.place_due = self.vid.player.as_ref().is_some_and(|p| p.playing() && !p.ended()).then_some(now + 30.0);
                if self.vid.scrub.is_none() {
                    self.remember_place();
                }
            }
        }
        if self.slide.is_some_and(|t| now >= t - 0.01) && c.ui.open_menu.is_some() {
            self.slide = Some(now + 1.0);
        }
        if let Some(t) = self.slide.filter(|_| !self.slide_rests()) {
            if now >= t - 0.01 {
                self.step(c, 1);
                self.slide = Some(now + self.s.slide_seconds as f64);
            }
        }
        if self.turn_save.as_ref().map(|t| now >= t.1 - 0.01).unwrap_or(false) {
            self.save_turn(c);
        }
        if self.settings_not_saved == 1 {
            self.settings_not_saved = 2;
            util::log("settings: told that they couldn't be saved");
            c.ui.toast(fvlang::t("toast.settingsNotSaved"), I_INFO);
        }
        if let Some(t) = self.watch_due {
            if now >= t - 0.01 {
                self.watch_due = None;
                if self.replacing.is_some() || self.ed.turning.is_some() || self.photo_turn.is_some() {
                    // a file is being swapped for its edited copy: listed once that is done (no flicker of a missing file)
                    self.watch_due = Some(now + 0.5);
                } else if let Some(f) = self.folder.clone() {
                    // GAPS B23 (1.x): listed again (and File Explorer's order asked) on a thread of its own, not on the
                    // window's: a big folder or a slow Explorer answer never holds the window up
                    self.relist_async(c, f);
                }
            }
        }
        crate::vtest::timer(self, c);
    }

    fn next_timer(&self) -> f64 {
        let mut t = if self.bars_shown && self.test.is_none() && self.s.hide_delay > 0.0 { self.last_activity + self.s.hide_delay as f64 } else { f64::INFINITY };
        if let Some((_, _, u)) = self.set.notice {
            t = t.min(u);
        }
        t = t.min(self.feel_due());
        if let Some(tr) = self.trim_at {
            t = t.min(tr);
        }
        if let Some(m) = self.mem_at {
            t = t.min(m);
        }
        if let Some(s) = self.slide.filter(|_| !self.slide_rests()) {
            t = t.min(s);
        }
        if let Some(g) = &self.gif {
            if !g.2.is_empty() {
                t = t.min(g.4);
            }
        }
        if let Some(f) = self.fade_done {
            t = t.min(f);
        }
        if let Some(i) = self.inactive_since.filter(|_| !self.trimmed && !self.asleep) {
            t = t.min(i + 30.0);
        }
        if let Some((_, at)) = &self.turn_save {
            t = t.min(*at);
        }
        if self.settings_not_saved == 1 {
            t = t.min(anim::now());
        }
        if let Some(w) = self.watch_due {
            t = t.min(w);
        }
        for d in [self.step_due, self.vid.place_due, self.words_undo_due()].into_iter().flatten() {
            t = t.min(d);
        }
        if let Some(d) = self.vid.due {
            t = t.min(d);
        }
        if let Some(d) = self.vid.mini_due {
            t = t.min(d);
        }
        if let Some(d) = self.vid.ahead_due {
            t = t.min(d);
        }
        if let Some(d) = self.glass_save_due {
            t = t.min(d);
        }
        if let Some(d) = self.set.glass_drop_at {
            t = t.min(d);
        }
        t = t.min(self.grid_next_timer());
        t = t.min(self.editor_due());
        t = t.min(self.words_due());
        t = t.min(self.caps_due());
        if let Some(x) = &self.test {
            t = t.min(x.next);
        }
        t
    }

    fn msg(&mut self, c: &mut Ctx, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
        if msg == util::WM_APP_EYEDROP {
            let (sx, sy) = ((lp.0 & 0xFFFF) as u16 as i16 as i32, ((lp.0 >> 16) & 0xFFFF) as u16 as i16 as i32);
            self.eyedrop_screen(c, wp.0 == 1, sx, sy);
            return Some(LRESULT(0));
        }
        // GAPS B24 (1.x BackFromAway): the pointer moving over the window or a key brings the neighbours back after
        // the 30 s trim, not only activation
        if self.trimmed && (msg == WM_MOUSEMOVE || msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN) {
            self.trimmed = false;
            // (still not the active window: the 30 s count starts again from now)
            if self.inactive_since.is_some() {
                self.inactive_since = Some(anim::now());
            }
            util::log("pointer or key: loading the neighbours again");
            self.plan(c);
        }
        if let Some(r) = self.taskbar_msg(c, msg, wp) {
            return Some(r);
        }
        if let Some(r) = self.mini_msg(c, msg, wp, lp) {
            return Some(r);
        }
        // moved to another screen, or made bigger (maximized, dragged bigger)
        if matches!(msg, WM_EXITSIZEMOVE | WM_DPICHANGED | WM_DISPLAYCHANGE) || (msg == WM_SIZE && wp.0 as u32 == SIZE_MAXIMIZED) {
            let m = monitor_px(HWND(self.hwnd as _));
            self.screen_changed(c, m);
        }
        if msg == crate::player::WM_APP_VIDEO && wp.0 == 6 {
            self.glass_msg(c, msg, wp, lp);
            return Some(LRESULT(0));
        }
        if msg == crate::gfx::WM_APP_BLURRED {
            self.glass_msg(c, msg, wp, lp);
        }
        match msg {
            crate::strip::WM_APP_STRIP => {
                self.trim_picture(c);
                self.time_peek(c);
                return Some(LRESULT(0));
            }
            crate::system::WM_APP_SYSTEM => {
                self.system_msg(c, wp.0);
                return Some(LRESULT(0));
            }
            settings_ui::about::WM_APP_HEALTH => {
                self.health_msg(c, wp.0);
                return Some(LRESULT(0));
            }
            crate::app::WM_APP_NOTE => {
                for (t, failed) in crate::app::take_notes(HWND(self.hwnd as _)) {
                    c.ui.toast(&t, if failed { I_INFO } else { I_DONE });
                }
                return Some(LRESULT(0));
            }
            crate::player::WM_APP_VIDEO => {
                if self.prac_msg(c, wp.0) {
                    return Some(LRESULT(0));
                }
                // a player's own news (first picture, failed, the end) from one that is no longer here: a broken video
                // just stepped past made the next one say "can't play" (code review, 21 Dec 2026)
                let from = lp.0 as u64;
                if (1..=3).contains(&wp.0) && from != 0 && self.vid.player.as_ref().map(|p| p.sh.id) != Some(from) && !util::flag("--late-news-old") {
                    util::log(&format!("video: news {} of an earlier player ({from}) left out", wp.0));
                    return Some(LRESULT(0));
                }
                if wp.0 == crate::media_popup::MSG_MEDIA {
                    self.media_key(c, lp.0);
                    return Some(LRESULT(0));
                }
                if wp.0 == MSG_TURNED {
                    self.turned_elsewhere(c, lp.0 as usize);
                    return Some(LRESULT(0));
                }
                if wp.0 == files::MSG_RECENT {
                    self.refill_welcome(c);
                    return Some(LRESULT(0));
                }
                self.video_msg(c, wp.0);
                Some(LRESULT(0))
            }
            WM_MBUTTONUP => {
                if !self.grid_open() && !self.practice_open() && self.settings_page.is_none() && c.ui.modal.is_none() && self.dialog.is_none() && !self.editing() {
                    self.mouse_action(c, "middle");
                }
                Some(LRESULT(0))
            }
            WM_RBUTTONDOWN => {
                // the right-click menu opens only when the button also went DOWN on the picture (1.32.0)
                let (x, y) = ((lp.0 & 0xFFFF) as u16 as i16 as f32 / c.ui.scale, ((lp.0 >> 16) & 0xFFFF) as u16 as i16 as f32 / c.ui.scale);
                self.rdown_on_stage = c.ui.open_menu.is_none() && c.ui.hit(x, y).map(|h| h == self.stage || h == c.ui.root || Some(h) == self.failed_card).unwrap_or(true);
                None
            }
            images::WM_APP_DECODED => {
                self.decoded(c);
                Some(LRESULT(0))
            }
            crate::thumbs::WM_APP_THUMB => {
                self.thumb_msg(c, wp.0);
                Some(LRESULT(0))
            }
            WM_APP_LISTED if wp.0 == 1 => {
                self.relisted(c);
                Some(LRESULT(0))
            }
            WM_APP_LISTED => {
                let got = self.listed.lock().unwrap().take();
                // (a slow folder's listing that ends after a newer one's was taken as the folder: Next went into
                // the old folder. 20 Dec)
                let stale = got.as_ref().is_some_and(|g| self.list_want.as_ref().is_some_and(|w| *w != g.0)) && !util::flag("--list-late-old");
                if stale {
                    util::log("listed: an older folder's list, dropped");
                    return Some(LRESULT(0));
                }
                self.listing = false;
                if let Some((folder, list, used)) = got {
                    util::log(&format!("listed {} files ({used})", list.len()));
                    self.set_folder(c, folder, list);
                    // (the file was deleted before its folder was listed: the first of the others: J7)
                    if std::mem::take(&mut self.next_when_listed) && self.cur.is_none() {
                        if self.files.is_empty() { self.empty(c) } else { self.go_index(c, 0) }
                    }
                }
                Some(LRESULT(0))
            }
            WM_APP_FOLDER => {
                // many changes come at once (a copy of 100 files): look again 300 ms after the last one
                self.watch_due = Some(anim::now() + 0.3);
                Some(LRESULT(0))
            }
            crate::app::WM_APP_OPEN => {
                if let Some(p) = crate::app::take_open(c.hwnd) {
                    crate::health_hooks::opened_from_outside();
                    self.open(c, &p);
                }
                Some(LRESULT(0))
            }
            crate::droptarget::WM_APP_DROP => {
                self.drop_says(c.ui, wp.0);
                Some(LRESULT(0))
            }
            WM_DROPFILES => {
                self.drop_ring(c.ui, false);
                self.dropped(c, HDROP(wp.0 as _));
                Some(LRESULT(0))
            }
            WM_SIZE => {
                let min = wp.0 as u32 == SIZE_MINIMIZED;
                let rested = self.slide_rests();
                self.minimized = min;
                if rested && !min {
                    // back: still the same file, for its full time
                    self.slide = Some(anim::now() + self.s.slide_seconds as f64);
                    util::log("slideshow: goes on");
                } else if self.slide_rests() && !rested {
                    util::log("slideshow: waits, the window is minimized");
                }
                if min {
                    self.sleep(c);
                } else if self.asleep {
                    self.wake(c);
                }
                None
            }
            WM_SHOWWINDOW => {
                if wp.0 == 0 {
                    self.sleep(c);
                } else {
                    self.wake(c);
                }
                None
            }
            WM_ACTIVATE => {
                if (wp.0 & 0xffff) != 0 {
                    self.sync(c);
                    self.words_sync();
                    self.refill_welcome(c);
                    self.inactive_since = None;
                    if std::mem::take(&mut self.trimmed) {
                        util::log("active again: loading the neighbours again");
                        self.plan(c);
                    }
                } else {
                    self.inactive_since = Some(anim::now());
                }
                None
            }
            WM_XBUTTONUP => {
                let b = (wp.0 >> 16) & 0xffff;
                // in the grid and in Settings the back button always goes back (1.x); forward does nothing there
                if self.grid_open() || self.settings_page.is_some() {
                    if b == 1 && c.ui.modal.is_none() {
                        if self.grid_open() { self.close_grid(c) } else { self.close_settings(c.ui) }
                    }
                } else if self.practice_open() {
                    if b == 1 && c.ui.modal.is_none() {
                        self.close_practice(c);
                    }
                } else if self.editing() {
                    if b == 1 {
                        self.edit_end(c);
                    }
                } else if c.ui.modal.is_none() && self.dialog.is_none() {
                    self.mouse_action(c, if b == 1 { "back" } else { "forward" });
                }
                Some(LRESULT(1))
            }
            // Windows restarts, shuts down or signs out: no WM_CLOSE comes, and a few seconds later the process is ended. First what
            // is quick (where the film was, the window's place, a practice answer), then the jobs (second code review, G1)
            WM_ENDSESSION if wp.0 != 0 => {
                self.remember_place();
                if self.practice_open() {
                    self.close_practice(c);
                }
                self.save_on_close(c);
                self.jobs_close();
                None
            }
            WM_CLOSE => {
                // a save still running is stopped (its part file removed); a swap already started finishes
                self.jobs_close();
                crate::system::job_note(self.hwnd, false);
                self.caps_close();
                // a turn still waiting to be written into its file (closing within a second of Ctrl+R lost it)
                self.finish_turn_saves(c);
                if self.practice_open() {
                    self.close_practice(c);
                }
                self.video_let_go(c);
                if self.grid_open() {
                    self.close_grid(c);
                }
                self.strip_drop(c);
                crate::thumbs::forget_window(self.hwnd);
                self.save_on_close(c);
                // (these three stayed on the graphics card while another window or the tray kept FastViewer open: second
                // code review, I1)
                self.gif_stop(c);
                if let Some(t) = self.sleep_thumb.take() {
                    images::release(t, self.hwnd, &c.gfx.tx);
                }
                for (id, _) in std::mem::take(&mut self.recent_thumbs) {
                    crate::thumbs::release(id, &c.gfx.tx);
                }
                for (_, s) in self.slots.drain() {
                    images::release(s.id, self.hwnd, &c.gfx.tx);
                    if let Some(f) = s.full_id {
                        images::release(f, self.hwnd, &c.gfx.tx); // (20 Dec: the full-size decode was never let go here)
                    }
                    if let Some(q) = s.quick {
                        images::release(q, self.hwnd, &c.gfx.tx);
                    }
                }
                None
            }
            _ => None,
        }
    }

    fn drag_begin(&mut self, c: &mut Ctx, x: f32, y: f32, clicks: u32) -> bool {
        if self.practice_open() {
            return self.prac_press(c, x, y);
        }
        if self.editing() {
            return self.edit_press(c, x, y);
        }
        // a press beside the open speed popup only closes it
        if self.pop_takes(c.ui, x, y) {
            self.speed_pop_shut(c.ui);
            return true;
        }
        if self.info_press(c, x, y) {
            return true;
        }
        if self.trimming() && self.trim_press(c, x, y) {
            return true;
        }
        if self.words_press(c, x, y, clicks) {
            return true;
        }
        self.subs_grab(c.ui, x, y, clicks, false);
        // 5 Dec 2026: while trimming, a double-click must not open the mini player (nor anything else:
        // a double-click on the picture is two clicks, play / pause)
        if self.trimming() && clicks == 2 {
            return true;
        }
        if self.ed.crop.is_some() {
            return self.crop_press(c, x, y);
        }
        if self.set.eyedrop {
            return self.eyedrop_pick(c, x, y);
        }
        if self.vid.mini {
            // mini player: double-click = back to the window, a drag moves it, a click plays/pauses
            if clicks == 2 {
                self.vid.press = None;
                self.click_undo(c);
                self.toggle_mini(c);
                return true;
            }
            self.vid.mini_drag = Some((x, y));
            if self.vid.player.is_some() {
                self.video_press(c, x, y, 1);
            }
            return true;
        }
        if self.shown.is_none() {
            return false;
        }
        if self.vid.player.is_some() {
            // a video or song: click = play/pause, hold = 2x, double-click = its action; dragging pans when zoomed
            let took = self.video_press(c, x, y, clicks);
            let (z, px, py) = self.view(c.ui);
            if z > 1.001 && clicks == 1 {
                self.pan_trail.clear();
                self.pan_from = Some((x, y, px, py));
            }
            self.win_drag_begin(c, x, y, clicks);
            return took;
        }
        if clicks == 2 {
            // 1.x: the double-click action of Settings > Mouse (usually Full screen), on a photo as on a video.
            // (Until 30 Nov 2026 a photo zoomed to actual size instead and the setting was only for videos.)
            let dbl = self.s.mouse.iter().find(|(b, _)| b == "double").map(|(_, a)| a.clone()).unwrap_or_default();
            if !dbl.is_empty() && dbl != "none" {
                self.mouse_action(c, "double");
                return true;
            }
        }
        // catch a picture that is still gliding where it is now
        if let Kind::Image { px, py, .. } = &mut c.ui.nm(self.stage).kind {
            let (a, b) = (px.peek(), py.peek());
            px.set(a);
            py.set(b);
        }
        let (z, px, py) = self.view(c.ui);
        if z <= 1.001 {
            return self.win_drag_begin(c, x, y, clicks);
        }
        self.pan_trail.clear();
        self.pan_from = Some((x, y, px, py));
        true
    }

    fn drag_move(&mut self, c: &mut Ctx, x: f32, y: f32) {
        if self.practice_open() {
            return;
        }
        if self.editing() {
            return self.edit_move(c, x, y);
        }
        if self.info_drag(c, x, y) {
            return;
        }
        if self.ed.trim.as_ref().map(|t| t.drag.is_some()).unwrap_or(false) {
            return self.trim_drag(c, x);
        }
        if self.ed.crop.is_some() {
            return self.crop_drag(c, x, y);
        }
        if self.subs_drag(c, y) {
            return;
        }
        if let Some((x0, y0)) = self.vid.mini_drag {
            // holding at 2x: the mini player stays put (1.x: no drag while holding)
            if self.vid.press.map(|p| p.4).unwrap_or(false) {
                return;
            }
            if ((x - x0).powi(2) + (y - y0).powi(2)).sqrt() > 4.0 {
                self.vid.mini_drag = None;
                self.video_press_cancel(c);
                // (hidden tests: no real mouse to end Windows' own move with)
                if self.test.is_none() || util::flag("--real-pointer") {
                    c.acts.push(Act::Call(Box::new(|h| crate::window::start_move(h))));
                }
            }
            return;
        }
        self.win_drag_move(c, x, y);
        self.video_drag(c, x, y);
        let Some((x0, y0, px0, py0)) = self.pan_from else { return };
        let z = self.zoom(c.ui);
        let now = anim::clock();
        self.pan_trail.push((x, y, now));
        self.pan_trail.retain(|p| now - p.2 < 0.1);
        let (nx, ny) = self.clamp_pan(c.ui, z, px0 + x - x0, py0 + y - y0);
        if let Kind::Image { px, py, .. } = &mut c.ui.nm(self.stage).kind {
            px.set(nx);
            py.set(ny);
        }
        c.ui.base_dirty = true;
    }

    fn drag_end(&mut self, c: &mut Ctx, x: f32, y: f32) {
        if self.practice_open() {
            return;
        }
        if self.editing() {
            return self.edit_release(c);
        }
        if self.info_release(c) {
            return;
        }
        if self.ed.trim.as_ref().map(|t| t.drag.is_some()).unwrap_or(false) {
            return self.trim_release(c);
        }
        if self.ed.crop.is_some() {
            return self.crop_release(c);
        }
        if self.subs_drop(c, x, y) {
            return;
        }
        self.vid.mini_drag = None;
        self.win_drag_end();
        self.video_release(c);
        if self.pan_from.take().is_none() {
            return;
        }
        // momentum: the pointer's speed over the last ~0.1 s carries the picture on, slowing to a stop
        let now = anim::clock();
        let trail = std::mem::take(&mut self.pan_trail);
        let Some(first) = trail.first().copied() else { return };
        let dt = (now - first.2).max(0.016) as f32;
        let (vx, vy) = ((x - first.0) / dt, (y - first.1) / dt);
        let mo = c.ui.theme.motion.clone();
        if (vx * vx + vy * vy).sqrt() < 150.0 || !mo.moves() {
            return;
        }
        let (z, px0, py0) = self.view(c.ui);
        // (0.15: a curve that starts at 3 x way / 450 ms leaves the hand at exactly its speed; with 0.22 the picture
        // shot off half as fast again. `--throw-old`)
        let far = if util::flag("--throw-old") { 0.22 } else { 0.15 };
        self.t_throw = far;
        let (tx, ty) = self.clamp_pan(c.ui, z, px0 + vx * far, py0 + vy * far);
        if let Kind::Image { px, py, .. } = &mut c.ui.nm(self.stage).kind {
            px.to(tx, 450.0, Curve::Out3);
            py.to(ty, 450.0, Curve::Out3);
        }
        c.ui.base_dirty = true;
    }

    /// (not while something is being cut or arranged: leaving full screen ends that)
    fn pull_out(&mut self, c: &mut Ctx) -> bool {
        if !self.fullscreen || self.trimming() || self.ed.crop.is_some() || self.editing() {
            return false;
        }
        self.act(c, A::Full);
        !self.fullscreen
    }

    fn captures_pointer(&self) -> bool {
        self.set.eyedrop || self.edit.is_some()
    }

    fn takes_key(&self, ui: &Ui, vk: u16) -> bool {
        // while trimming Space only plays / pauses the selection (menus, dialogs and Settings keep their own keys)
        let free = ui.open_menu.is_none() && ui.modal.is_none() && self.settings_page.is_none() && self.dialog.is_none();
        if !util::flag("--no-key-fix") && self.trimming() && vk == VK_SPACE.0 && free {
            return true;
        }
        if vk == VK_ESCAPE.0 && (self.scrub_held(ui) || free && self.vid.speed_pop.is_some() && !util::flag("--pop-close-old")) {
            return true;
        }
        // a bar button clicked with the mouse keeps the focus (no ring): Space still plays / pauses, like 1.x (its
        // buttons never took the focus; agent round 19 Dec 2026: after "..." + Esc, Space opened the menu again).
        // Reached with Tab (the ring shows), Space presses the button.
        vk == VK_SPACE.0 && free && !ui.focus_visible && self.grid.page.is_none() && self.prac.is_none() && !util::flag("--space-old")
            && ui.focus.is_some_and(|f| self.ch.acts.contains_key(&f) || self.words_has(ui, f))
    }

    fn takes_press(&self, ui: &Ui, x: f32, y: f32) -> bool {
        // (--no-takes-press: the bug of 6 Dec back, for a control run)
        !self.practice_open() && !self.editing() && (self.info_takes(ui, x, y) || self.pop_takes(ui, x, y)) || !util::flag("--no-takes-press") && (self.trim_takes(ui, x, y) || self.words_takes(ui, x, y)) || self.prac_takes(ui, x, y)
    }

    fn capture_cursor(&self) -> u8 {
        if self.set.eyedrop { 0 } else { self.edit_cursor() }
    }

    fn cursor_at(&self, ui: &Ui, x: f32, y: f32) -> u8 {
        match self.crop_cursor(ui, x, y) {
            0 if self.subs_dragging() => 6,
            0 => self.words_cursor(ui, x, y).max(self.info_cursor(ui, x, y)),
            k => k,
        }
    }

    fn wants_ticks(&self) -> bool {
        self.prac_wants_ticks() || self.feel_ticks() || self.set.flash.is_some() || self.vid.due.is_some() || self.vid.player.as_ref().map(|p| p.playing()).unwrap_or(false) || self.ed.trim.as_ref().map(|t| t.drag.is_some() || t.glide.is_some()).unwrap_or(false)
    }

    fn tick(&mut self, c: &mut Ctx) -> bool {
        // the frame with the old look went out with the crossfade picture: now the change itself
        if c.ui.shot.is_none() {
            if let Some((k, v, on)) = self.pending.take() {
                self.setting_changed_now(c, k, v, on);
            }
            match self.pending_go.take() {
                Some(Some(n)) => self.go_index(c, n),
                Some(None) => self.empty(c),
                None => {}
            }
        }
        if self.set.flash.is_some() {
            self.settings_tick(c);
        }
        let v = self.video_tick(c);
        self.feel_tick(c);
        self.feel_sync(c);
        self.prac_tick(c);
        if self.sub_ed.is_some() {
            self.subed_follow(c);
        }
        self.words_tick(c);
        if std::mem::take(&mut self.ed.refit) {
            if self.trimming() {
                util::log("trim: bars rebuilt, laid out again");
                self.trim_layout(c);
            } else if self.ed.crop.is_some() {
                util::log("crop: bars rebuilt, fitted again");
                self.crop_refit(c);
            }
        }
        self.trim_frame(c);
        if self.ed.crop.is_some() {
            self.crop_follow(c);
        }
        if self.ed.trim.as_ref().map(|t| t.drag.is_some() || t.glide.is_some()).unwrap_or(false) {
            self.trim_tick(c);
        }
        self.grid_feed(c);
        crate::vtest::tick(self, c) || self.pending.is_some() || self.pending_go.is_some() || v || self.prac_wants_ticks()
    }

    fn maximized_changed(&mut self, c: &mut Ctx, maxed: bool) {
        let m = self.ch.max;
        c.ui.set_icon(m, if maxed { I_RESTORE } else { I_MAX });
        c.ui.set_name(m, if maxed { fvlang::t("bar.restore") } else { fvlang::t("bar.maximize") }, if maxed { fvlang::t("bar.restore") } else { fvlang::t("bar.maximize") });
    }

    fn resized(&mut self, c: &mut Ctx) {
        self.sync_round(c);
        // GAPS A7: crossing 560 x 330 rebuilds the bars (arrows and the middle play button 0.7 as big)
        if self.cur.is_some() && self.ch.small != (self.vid.mini || c.ui.w < 560.0 || c.ui.h < 330.0) && self.settings_page.is_none() && !self.grid_open() && !self.editing() && !self.trimming() && self.ed.crop.is_none() {
            self.build_chrome(c.ui);
        }
        // the welcome screen is fitted to a small window: again when the size changes there
        self.welcome_refit(c);
        self.apply_width(c.ui);
        self.video_bar_width(c.ui);
        self.music_card_fit(c.ui);
        if self.trimming() {
            self.trim_layout(c);
        }
        if self.ed.crop.is_some() {
            // (round 6) the picture fits the band above the crop bar again at once, the frame on it
            self.crop_resized(c);
        }
        if self.settings_page.is_some() && self.settings_layout_changed(c.ui.w) {
            self.rebuild_settings(c.ui);
        }
        self.settings_place(c.ui);
        self.grid_resized(c);
        self.strip_resized(c);
        self.prac_resized(c);
        self.fit_placed(c.ui);
        if self.editing() {
            self.edit_build(c.ui);
        }
        // keep the pan inside the picture, the zoom label right (from the new size's layout: the label said "30%",
        // the mini player's zoom, after going back to the window)
        if c.ui.layout_dirty {
            c.ui.layout();
        }
        // (not while trimming or cropping: they place the picture themselves, above the bar / in the frame. Round 3,
        // 6 Dec 2026: this set the pan back to 0 after trim_layout's glide, so after a resize the picture lay behind the
        // trim bar)
        if !self.trimming() && self.ed.crop.is_none() {
            let (z, px, py) = self.view(c.ui);
            let (nx, ny) = self.clamp_pan(c.ui, z, px, py);
            if let Kind::Image { px, py, .. } = &mut c.ui.nm(self.stage).kind {
                px.set(nx);
                py.set(ny);
            }
        }
        self.update_zoom_label(c.ui);
    }
}

fn inside(ui: &Ui, id: Id, anc: Id) -> bool {
    let mut cur = Some(id);
    while let Some(c) = cur {
        if c == anc {
            return true;
        }
        cur = ui.n(c).parent;
    }
    false
}

// test access
impl Viewer {
    /// `--test wheelmap`: what the wheel may do at (x, y) by the user's rule (13 Dec 2026): "volume" over the volume
    /// control, "speed" over the speed chip (round 2, 29 Nov), "skip" over a skip button, "nothing" over the mini
    /// player's other buttons (1.x), else "file". Also the node under the point, and whether the point is within
    /// 4 DIPs of one of those controls' edges (left out: the app counts 3 px around the speaker and the mini buttons).
    pub fn t_wheel_rule(&self, ui: &Ui, x: f32, y: f32) -> (&'static str, String, bool) {
        let shown = |b: Option<Id>| b.filter(|&b| ui.alive(b) && ui.shown_all(b) && ui.n(b).rect.w > 0.0);
        let mut owners: Vec<(Id, &'static str)> = Vec::new();
        for (b, k) in [(self.ch.vvol, "volume"), (self.ch.vvol_slider, "volume"), (self.ch.vspeed, "speed"), (self.ch.vskipb, "skip"), (self.ch.vskipf, "skip")] {
            if let Some(b) = shown(b) {
                owners.push((b, k));
            }
        }
        if self.vid.mini {
            for i in 0..ui.nodes.len() {
                if ui.alive(i) && Some(i) != self.ch.mid_play && matches!(ui.nodes[i].kind, Kind::Button { .. }) && ui.shown_all(i) && ui.nodes[i].rect.w > 0.0 && !owners.iter().any(|o| o.0 == i) {
                    owners.push((i, "nothing"));
                }
            }
        }
        let name = ui.hit(x, y).map(|h| ui.n(h).name.clone()).unwrap_or_default();
        let edge = owners.iter().any(|&(b, _)| {
            let r = ui.n(b).rect;
            r.inset(-4.0).contains(x, y) && !r.inset(4.0).contains(x, y)
        });
        let hot = ui.hit(x, y);
        let rule = owners
            .iter()
            .find(|&&(b, _)| hot.map(|h| self.is_inside_node(ui, h, b)).unwrap_or(false) || ui.n(b).rect.contains(x, y))
            .map(|o| o.1)
            .unwrap_or("file");
        (rule, name, edge)
    }
    fn is_inside_node(&self, ui: &Ui, h: Id, anc: Id) -> bool {
        ui.within(h, anc)
    }
    pub fn t_open(&mut self, c: &mut Ctx, p: &Path) {
        self.open(c, p);
    }

    pub fn t_step(&mut self, c: &mut Ctx, d: i32) {
        self.step(c, d)
    }
    pub fn t_files(&self) -> usize {
        self.files.len()
    }
    pub fn t_listing(&self) -> bool {
        self.listing
    }
    pub fn t_shown_is_cur(&self) -> bool {
        self.shown.is_some() && self.shown == self.cur
    }
    pub fn t_slots(&self) -> (usize, usize) {
        (self.slots.len(), self.slots.values().filter(|s| s.ready).count())
    }
    pub fn t_set_preload(&mut self, c: &mut Ctx, n: u32) {
        self.s.preload = n;
        self.plan(c);
    }
    /// Tests (4d): the language chosen as in Settings > Appearance > Language (auto / en / nl / ru).
    pub fn t_set_language(&mut self, c: &mut Ctx, v: &str) {
        self.setting_changed(c, SetKey::Language, fvlang::Choice::parse(v).index(), false);
    }

    pub fn t_look(&self) -> String {
        self.s.look.clone()
    }
    pub fn t_set_look(&mut self, c: &mut Ctx, look: &str) {
        // Custom in tests: the --fvlook file (a copy of the user's look), imported like a dropped file
        if look == "Custom" {
            if let Some(p) = util::arg("--fvlook") {
                return self.import_look(c, &PathBuf::from(p));
            }
        }
        let old = self.s.clone();
        self.s.look = look.into();
        self.apply_settings(c, &old);
        // (saved like a pick on Settings > Appearance; phase 5's migration test reads the files)
        self.save();
    }
    /// The File info pane: (open, its layer's opacity, its layer's shift to the right).
    pub fn t_info(&self, ui: &Ui) -> (bool, f32, f32) {
        let l = if self.info_pane != 0 && ui.alive(self.info_pane) { ui.n(self.info_pane).layer.as_ref().map(|l| (l.opacity.peek(), l.dx.peek())) } else { None };
        let (o, dx) = l.unwrap_or((0.0, 0.0));
        (self.info_open, o, dx)
    }
    pub fn t_dialog_open(&self) -> bool {
        self.dialog.is_some()
    }
    /// The open dialog's words: its labels and buttons in order ("title | body | [Button] [Button]").
    pub fn t_dialog_text(&self, ui: &Ui) -> String {
        let Some(m) = ui.modal.as_ref() else { return "no dialog".into() };
        let mut out = Vec::new();
        let mut stack = vec![m.card];
        while let Some(n) = stack.pop() {
            if !ui.alive(n) {
                continue;
            }
            match &ui.n(n).kind {
                Kind::Label { text, .. } => out.push(text.clone()),
                Kind::Button { label, .. } => out.push(format!("[{label}]")),
                _ => {}
            }
            for &k in ui.n(n).children.iter().rev() {
                stack.push(k);
            }
        }
        out.join(" | ")
    }
    pub fn t_slide(&self) -> bool {
        self.slide.is_some()
    }
    pub fn t_toggle_slideshow(&mut self, c: &mut Ctx) {
        self.toggle_slideshow(c);
    }
    /// The turn (degrees) remembered for the file on screen.
    pub fn t_rotation(&self) -> i32 {
        self.cur.as_ref().and_then(|p| self.rotations.get(p).copied()).unwrap_or(0)
    }
    pub fn t_set_repeat(&mut self, c: &mut Ctx, on: bool) {
        self.setting_changed_now(c, SetKey::RepeatVideos, 0, on);
    }
    pub fn t_set_mouse(&mut self, button: &str, action: &str) {
        self.set_mouse(button, action);
    }
    pub fn t_settings_cur(&self) -> usize {
        settings_ui::Page::ALL.iter().position(|p| *p == self.set.cur).unwrap_or(0)
    }
    pub fn t_settings_pages(&self) -> Vec<&'static str> {
        settings_ui::Page::ALL.iter().map(|p| p.name()).collect()
    }
    pub fn t_settings_page(&mut self, c: &mut Ctx, page: usize) {
        self.set.cur = settings_ui::Page::ALL[page.min(settings_ui::Page::ALL.len() - 1)];
        self.rebuild_settings(c.ui);
    }
    pub fn t_search(&mut self, c: &mut Ctx, q: &str) {
        self.set.query = q.into();
        self.rebuild_settings(c.ui);
    }
    pub fn t_set_counter(&mut self, c: &mut Ctx, v: u32) {
        let old = self.s.clone();
        self.s.counter = v;
        self.apply_settings(c, &old);
    }
    pub fn t_set_glow(&mut self, c: &mut Ctx, v: u32) {
        let old = self.s.clone();
        self.s.glow = v;
        self.apply_settings(c, &old);
    }
    /// The shown "..." buttons (the file's More, the video bar's More): their boxes (DIPs).
    pub fn t_more_buttons(&self, ui: &Ui) -> Vec<(String, crate::util::Rect)> {
        self.ch.acts.iter().filter(|(id, a)| matches!(a, A::More | A::VideoMore) && ui.alive(**id) && ui.shown_all(**id) && ui.n(**id).rect.w > 0.0).map(|(id, a)| (format!("{a:?}"), ui.n(*id).rect)).collect()
    }
    pub fn t_act(&mut self, c: &mut Ctx, what: &str) {
        let a = match what {
            "info" => A::Info,
            "more" => A::More,
            "settings" => A::Settings,
            "delete" => A::Delete,
            "rotate" => A::Rotate,
            "zoomin" => A::ZoomIn,
            "fit" => A::Fit,
            "actual" => A::Actual,
            "zoommenu" => A::ZoomMenu,
            "mini" => A::Mini,
            "full" => A::Full,
            "videomore" => A::VideoMore,
            "speed" => A::SpeedMenu,
            "grid" => A::Grid,
            "saveas" => A::SaveAs,
            _ => return,
        };
        self.act(c, a);
    }
    /// Tests: close the Delete dialog the way its Cancel does (the viewer forgets it too).
    pub fn t_close_dialog(&mut self, c: &mut Ctx) {
        c.ui.close_dialog();
        self.dialog = None;
    }
    pub fn t_resume(&mut self, c: &mut Ctx, at: f64) {
        self.resume_card(c.ui, at);
    }
    pub fn t_close_settings(&mut self, c: &mut Ctx) {
        self.close_settings(c.ui);
    }
    pub fn t_sleep(&mut self, c: &mut Ctx, on: bool) {
        if on { self.sleep(c) } else { self.wake(c) }
    }
    pub fn t_mute_rect(&self, c: &Ctx) -> Option<crate::util::Rect> {
        let id = self.ch.vvol?;
        (c.ui.alive(id) && c.ui.shown_all(id) && c.ui.n(id).rect.w > 0.0).then(|| c.ui.n(id).rect)
    }
    pub fn vid_mini(&self) -> bool {
        self.vid.mini
    }
    pub fn t_cur_name(&self) -> String {
        self.cur.as_ref().map(|p| files::name(p)).unwrap_or_default()
    }
    pub fn t_zoom_text(&self, ui: &Ui) -> String {
        self.ch.zoom_pct.map(|l| match &ui.n(l).kind { Kind::Label { text, .. } => text.clone(), Kind::Button { label, .. } => label.clone(), _ => String::new() }).unwrap_or_default()
    }
    /// Tests (`allbuttons`): every control button a click can reach now: id, shown name, its own action, and the
    /// middle of its part inside the window (a button cut off at the edge is clicked on what is left of it).
    pub fn t_act_buttons(&self, ui: &Ui) -> Vec<(Id, String, String, f32, f32)> {
        let mut v: Vec<(Id, String, String, f32, f32)> = Vec::new();
        for (&id, a) in &self.ch.acts {
            if !ui.alive(id) || !ui.shown_all(id) {
                continue;
            }
            let r = ui.n(id).rect;
            let (l, t, rr, b) = (r.x.max(0.0), r.y.max(0.0), (r.x + r.w).min(ui.w), (r.y + r.h).min(ui.h));
            if rr - l < 4.0 || b - t < 4.0 {
                continue;
            }
            let (x, y) = ((l + rr) / 2.0, (t + b) / 2.0);
            // only what the pointer would really meet there (not a button under another one)
            if !ui.hit(x, y).map(|h| h == id || ui.inside(h, id)).unwrap_or(false) {
                continue;
            }
            v.push((id, ui.n(id).name.clone(), format!("{a:?}"), x, y));
        }
        v.sort_by(|a, b| (a.4 as i32, a.3 as i32).cmp(&(b.4 as i32, b.3 as i32)));
        v
    }
    pub fn t_bars(&mut self, ui: &mut Ui, on: bool) {
        self.show_bars(ui, on);
    }
    /// The wheel as Windows sends it (window.rs WM_MOUSEWHEEL): the pointer moves there, the UI takes it or the viewer.
    pub fn t_wheel(&mut self, c: &mut Ctx, x: f32, y: f32, notches: f32) {
        c.ui.mouse_move(x, y);
        if !c.ui.wheel(x, y, notches) {
            let n = c.ui.wheel_whole(notches);
            if n != 0.0 {
                self.wheel(c, n);
            }
        }
    }
    /// What the wheel could change behind an overlay: the file, volume, zoom, speed.
    pub fn t_welcome_ids(&self) -> String {
        format!("welcome {:?} clear {:?} btns {:?} thumbs {:?}", self.welcome, self.recent_clear, self.recent_btns.iter().map(|b| b.0).collect::<Vec<_>>(), self.recent_thumbs.iter().map(|b| b.1).collect::<Vec<_>>())
    }
    pub fn t_wheel_state(&self, c: &Ctx) -> String {
        format!("{} vol={:.3} zoom={:.4} speed={:.2}", self.t_cur_name(), self.s.volume, self.zoom(c.ui), self.vid.speed)
    }
    /// Rects to point the wheel at: the Info pane, the "Resumed at" card (if shown).
    pub fn t_card_rect(&self, c: &Ctx, what: &str) -> Option<crate::util::Rect> {
        let id = match what {
            "info" => Some(self.info_pane).filter(|&i| i != 0),
            "resume" => self.vid.resume_pop.as_ref().map(|p| p.id),
            _ => None,
        }?;
        c.ui.alive(id).then(|| c.ui.n(id).rect)
    }
    pub fn t_context(&mut self, c: &mut Ctx) {
        let st = self.stage;
        let r = c.ui.n(st).rect;
        self.context_menu(c, st, r.cx(), r.cy());
    }
}

impl Viewer {
    /// The Settings page's Order drop-down (visible tests open it).
    pub fn t_order_dropdown(&self) -> Option<Id> {
        self.settings_page.as_ref().and_then(|(_, _, m)| m.iter().find(|(_, k)| *k == SetKey::Order).map(|(id, _)| *id))
    }
}

impl Viewer {
    /// The folder's files in the order shown (tests).
    pub fn t_names(&self, n: usize) -> Vec<String> {
        self.files.iter().take(n).map(|e| files::name(&e.path)).collect()
    }
}

impl Viewer {
    /// Saves the pending turn into the file (JPEG: lossless orientation tag); the upright picture then replaces
    /// the turned one in the same frame.
    fn save_turn(&mut self, c: &mut Ctx) {
        let Some((p, _)) = self.turn_save.take() else { return };
        let turn = self.rotations.get(&p).copied().unwrap_or(0);
        if turn.rem_euclid(360) == 0 {
            return;
        }
        let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        if files::media_of(&p) == Some(Media::Video) {
            // a video: the track headers in a checked copy made on its own thread (1.21.0; .mp4 .m4v .mov .3gp .3g2)
            if ["mp4", "m4v", "mov", "3gp", "3g2"].contains(&ext.as_str()) {
                self.save_video_turn(c, &p, turn);
            } else {
                c.ui.toast(fvlang::t("toast.turnRemembered"), I_ROTATE);
            }
            return;
        }
        // a large JPEG or a slow drive: written on a worker, the window keeps going (READINESS S9; `--turn-sync-old`
        // on the window's thread as before, the test's control). One save at a time: the next waits for this one.
        // (a crop of it is being saved: the turn waits, as a video's does; the uncropped photo came back over it: second code
        // review, M2)
        if !self.turn_now && (self.ed.job.is_some() || self.replacing.as_deref() == Some(p.as_path())) {
            self.turn_save = Some((p, anim::now() + 0.5));
            return;
        }
        if self.photo_turn.is_some() && util::flag("--turn-queue-old") {
            self.turn_save = Some((p, anim::now() + 0.3));
            return;
        }
        if self.photo_turn.is_some() {
            if !self.turn_waiting.contains(&p) {
                self.turn_waiting.push(p);
            }
            return;
        }
        let work = move |p: &Path| -> Result<(), String> {
            if let Some(ms) = util::arg("--turn-save-delay").and_then(|s| s.parse::<u64>().ok()) {
                std::thread::sleep(std::time::Duration::from_millis(ms)); // tests: a slow drive
            }
            if ["png", "bmp", "tif", "tiff"].contains(&ext.as_str()) {
                crate::rotations::resave_turned(p, turn)
            } else {
                // a JPEG: the lossless tag when it can be; else saved again at quality 95 (1.x)
                crate::rotations::save_into_file(p, turn).or_else(|why| {
                    if why == crate::rotations::in_use() {
                        return Err(why); // (remembered: never coded again for that)
                    }
                    util::log(&format!("turn: the tag can't be used for {} ({why}): saved again at quality 95", files::name(p)));
                    if ["jpg", "jpeg", "jfif", "jpe"].contains(&ext.as_str()) { crate::rotations::resave_turned(p, turn) } else { Err(why) }
                })
            }
        };
        let ans = std::sync::Arc::new(std::sync::Mutex::new(None));
        if util::flag("--turn-sync-old") || self.turn_now {
            *ans.lock().unwrap() = Some(work(&p));
        } else {
            let (a2, p2) = (ans.clone(), p.clone());
            let started = std::thread::Builder::new().name("pturn".into()).spawn(move || {
                unsafe {
                    let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
                }
                let r = work(&p2);
                *a2.lock().unwrap() = Some(r);
            });
            if started.is_err() {
                *ans.lock().unwrap() = Some(Err("couldn't start a thread".into()));
            }
        }
        util::log(&format!("turn: saving into {} ({turn} degrees)", files::name(&p)));
        self.photo_turn = Some((p, turn, ans));
        self.photo_turn_done(c);
    }

    /// A photo's turn save finished (from the editor's 0.1 s tick): the picture is shown upright, or the turn stays
    /// remembered. A turn made while it saved is the difference, saved next.
    pub(super) fn photo_turn_done(&mut self, c: &mut Ctx) {
        let Some(r) = self.photo_turn.as_ref().and_then(|t| t.2.lock().unwrap().take()) else { return };
        let (p, turn, _) = self.photo_turn.take().unwrap();
        match r {
            Ok(()) => {
                util::log(&format!("turn saved into {} ({turn} degrees)", files::name(&p)));
                fvhealth::saved(fvhealth::Saved::Turn, 0, 0);
                let left = self.rotations.get(&p).copied().unwrap_or(turn) - turn;
                crate::rotations::set(&p, if left.rem_euclid(360) == 0 { None } else { Some(left) });
                self.rotations.insert(p.clone(), left);
                if left.rem_euclid(360) != 0 && !self.turn_waiting.contains(&p) {
                    self.turn_waiting.push(p.clone());
                }
                images::invalidate(&p);
                turned_tell(&p, self.hwnd);
                self.turned_reload(c, &p);
                c.ui.toast(fvlang::t("toast.turnSaved"), I_ROTATE);
            }
            Err(e) => {
                util::log(&format!("turn not saved into {}: {e}", files::name(&p)));
                c.ui.toast(&fvlang::tf("toast.turnRememberedWhy", &[("why", &fvlang::lower_first(&fvlang::message(&e)))]), I_ROTATE);
            }
        }
        // the next photo waiting for its save (unless one is already due)
        if self.turn_save.is_none() && !self.turn_waiting.is_empty() {
            let n = self.turn_waiting.remove(0);
            self.turn_save = Some((n, anim::now()));
        }
    }

    /// The photo is upright in its file now: read again, here and in every other window that has it.
    fn turned_reload(&mut self, c: &mut Ctx, p: &PathBuf) {
        if self.shown.as_ref() == Some(p) {
            let id = images::acquire(p, Media::Photo, self.max_px, 0, self.hwnd, &c.gfx.tx, c.ui.theme.glass != crate::theme::Glass::Solid);
            self.turn_reload = Some((p.clone(), id));
        } else if let Some(s) = self.slots.remove(p) {
            images::release(s.id, self.hwnd, &c.gfx.tx);
            if let Some(f) = s.full_id {
                images::release(f, self.hwnd, &c.gfx.tx); // (20 Dec: the full-size decode was never let go here)
            }
            self.plan(c);
        }
    }

    /// Another window saved a turn into `TURNED[n]`: the turn this one still had for it would come on top (second code review, M4).
    fn turned_elsewhere(&mut self, c: &mut Ctx, n: usize) {
        let Some(p) = TURNED.lock().unwrap().get(n).cloned() else { return };
        if self.photo_turn.as_ref().is_some_and(|t| t.0 == p) {
            return;
        }
        if self.turn_save.as_ref().is_some_and(|t| t.0 == p) {
            self.turn_save = None;
        }
        self.turn_waiting.retain(|x| *x != p);
        if self.rotations.remove(&p).is_some() || self.slots.contains_key(&p) {
            util::log(&format!("turn: {} was saved upright by another window", files::name(&p)));
            self.turned_reload(c, &p);
        }
    }

    /// Every turn still to go into its file goes in now, on this thread (closing, updating, Go back: review 19 Dec,
    /// a save left to a worker never finished and the remembered turn stayed, turning the photo twice next time).
    pub(super) fn finish_turn_saves(&mut self, c: &mut Ctx) {
        if util::flag("--turn-close-old") {
            self.save_turn(c);
            return;
        }
        for _ in 0..1000 {
            if let Some(ans) = self.photo_turn.as_ref().map(|t| t.2.clone()) {
                let t0 = std::time::Instant::now();
                while ans.lock().unwrap().is_none() && t0.elapsed().as_secs() < 30 {
                    std::thread::sleep(std::time::Duration::from_millis(15));
                }
                if ans.lock().unwrap().is_none() {
                    util::log("turn: the save didn't finish in 30 s");
                    return;
                }
                self.photo_turn_done(c);
            }
            if self.turn_save.is_none() {
                match self.turn_waiting.first().cloned() {
                    Some(n) => {
                        self.turn_waiting.remove(0);
                        self.turn_save = Some((n, anim::now()));
                    }
                    None => return,
                }
            }
            self.turn_now = true;
            self.save_turn(c);
            self.turn_now = false;
        }
    }

    /// The upright picture after saving a turn: swap it in and drop the turn in the same frame.
    fn turn_reloaded(&mut self, c: &mut Ctx, d: &images::Decoded) -> bool {
        let Some((p, id)) = self.turn_reload.clone() else { return false };
        if id != d.id {
            return false;
        }
        self.turn_reload = None;
        let Some(s) = self.slots.get_mut(&p) else {
            images::release(id, self.hwnd, &c.gfx.tx);
            return true;
        };
        if !d.ok {
            images::release(id, self.hwnd, &c.gfx.tx);
            return true;
        }
        let old = s.id;
        s.id = id;
        s.w = d.w;
        s.full = (d.full_w, d.full_h);
        s.complete = d.complete;
        images::release(old, self.hwnd, &c.gfx.tx);
        // (a full-size decode of the picture as it was before the turn was saved, still on its way, replaced the
        // upright one when it arrived: the photo stood as before the turn until the next switch. 20 Dec)
        if let Some(f) = s.full_id.take() {
            images::release(f, self.hwnd, &c.gfx.tx);
        }
        if self.shown.as_ref() == Some(&p) {
            if let Kind::Image { id: i, w, h, rot, .. } = &mut c.ui.nm(self.stage).kind {
                *i = id;
                *w = d.full_w as f32;
                *h = d.full_h as f32;
                // (a turn made while the save ran stays on screen: it is the one still to save)
                rot.set(self.rotations.get(&p).copied().unwrap_or(0) as f32);
            }
            c.ui.base_dirty = true;
            self.update_texts(c.ui);
            if self.vid.mini_due.is_none() {
                self.mini_fit(c);
            }
        }
        true
    }
}

impl Viewer {
    fn narrow_by_act(&mut self, list: &[(A, f32)]) {
        for (a, w) in list {
            let ids: Vec<Id> = self.ch.acts.iter().filter(|(_, x)| *x == a).map(|(id, _)| *id).collect();
            for id in ids {
                self.ch.narrow.push((id, *w));
            }
        }
    }

    /// Where the right arrow goes while the Info pane is open: just left of the pane, or (a narrow window, where it
    /// would land on the left arrow) out past the right edge.
    fn arrow_shift(w: f32) -> f32 {
        if w - INFO_SHIFT < 200.0 { 90.0 } else { -INFO_SHIFT }
    }

    /// Where the lower bars' buttons begin (the window's bottom when there are none): what a card or pane in the
    /// middle must stay above, in every look (floating pills, docked bars, a scrim).
    pub(super) fn bar_buttons_top(&self, ui: &Ui) -> f32 {
        let mut y = ui.h;
        for &id in self.ch.acts.keys() {
            if ui.alive(id) && Some(id) != self.ch.mid_play && ui.n(id).rect.h > 0.0 && ui.n(id).rect.y > ui.h * 0.5 && ui.n(id).rect.y < ui.h {
                y = y.min(ui.n(id).rect.y - 6.0);
            }
        }
        y
    }

    /// The "Can't show this file" card stands between the top bar and the bottom bar's buttons, never over them
    /// (20 Dec 2026: in a 400 x 300 window it lay over the bottom bar's buttons). When the room is too low for
    /// all of it, it gives up, in this order: the file name's second and third line, its padding, the reason.
    /// `--cover300-old` = before.
    fn fit_failed(&mut self, ui: &mut Ui) {
        let (Some(card), Some((name_l, reason_l))) = (self.failed_card.filter(|&c| ui.alive(c)), self.failed_texts) else { return };
        if util::flag("--cover300-old") || !ui.alive(name_l) || !ui.alive(reason_l) {
            return;
        }
        if ui.layout_dirty {
            ui.layout();
        }
        let top = 48.0;
        let bottom = self.bar_buttons_top(ui);
        let band = (bottom - top - 8.0).max(60.0);
        let pad = if ui.w < 480.0 { 16.0 } else { 24.0 };
        let set = |ui: &mut Ui, wrap: bool, pad: f32, reason: bool| {
            if let Kind::Label { wrap: w, .. } = &mut ui.nm(name_l).kind {
                *w = wrap;
            }
            ui.nm(card).style.pad = [pad; 4];
            ui.show(reason_l, reason);
            ui.touch(name_l);
            ui.layout_dirty = true;
            ui.layout();
            ui.n(card).rect.h
        };
        let mut h = set(ui, true, pad, true);
        for (wrap, p, reason) in [(false, pad, true), (false, 10.0, true), (false, 10.0, false)] {
            if h <= band {
                break;
            }
            h = set(ui, wrap, p, reason);
        }
        let dy = ((top + bottom) / 2.0 - ui.h / 2.0).round();
        if let Some(a) = ui.nm(card).style.abs.as_mut() {
            if a.y != dy {
                a.y = dy;
                a.y2 = dy;
                ui.layout_dirty = true;
            }
        }
        ui.changed(card);
    }

    /// Shows / hides the pieces that need room, for the window's width now.
    pub(super) fn apply_width(&mut self, ui: &mut Ui) {
        let w = ui.w;
        // (a long file name gives up room in its row by itself: ui.rs arrange)
        if let (true, Some(a)) = (self.info_open, self.ch.next_arrow.filter(|&a| ui.alive(a))) {
            let want = Self::arrow_shift(w);
            if ui.layer(a).dx.target() != want {
                ui.layer(a).dx.set(want);
            }
        }
        if let Some(card) = self.failed_card.filter(|&c| ui.alive(c)) {
            // clear of the side arrows
            let m = (w - 2.0 * 72.0).max(220.0);
            if ui.n(card).style.max_w != m {
                ui.nm(card).style.max_w = m;
                ui.layout_dirty = true;
            }
        }
        self.fit_failed(ui);
        self.fit_info(ui);
        let (plain, mut put) = self.fit_top(ui);
        self.video_bar_width(ui);
        self.ch.low_put = self.fit_low(ui);
        put.extend(self.ch.low_put.iter().copied());
        for (id, min) in self.ch.narrow.clone() {
            if Some(id) == self.ch.name_pill {
                continue;
            }
            let filey = self.ch.file_only.contains(&id) || self.ch.acts.get(&id).map(|a| !Self::window_act(a)).unwrap_or(false);
            let mut on = w >= min && !put.contains(&id) && !(self.chrome_off() && filey) && !(self.bars_previewed() && Some(id) == self.ch.counter_row);
            // the hold's "2x" pill shows only while held (`sync_hold_pill`): a resize showed it on a paused song (agent
            // round, 19 Dec 2026)
            if Some(id) == self.ch.hold_pill && !util::flag("--pill-old") {
                on = on && (self.vid.hold_from.is_some() || self.edit.is_some());
            }
            if ui.alive(id) && ui.n(id).shown != on {
                ui.show(id, on);
                ui.layout_dirty = true;
            }
        }
        for (id, label, wide, alone, min) in self.ch.labels.clone() {
            let wide_now = w >= min && !plain;
            ui.set_text(id, if wide_now { &label } else { "" });
            ui.set_icon(id, if wide_now { wide } else { alone });
        }
        self.fit_name(ui);
    }

    /// Halo's centred name pill: as wide as the room between the file and window pills (12 clear of each), its
    /// name ending in "..."; hidden when that room is too small to say anything. Not on the welcome screen.
    fn fit_name(&mut self, ui: &mut Ui) {
        let Some(np) = self.ch.name_pill else { return };
        if !ui.alive(np) {
            return;
        }
        let (w, h) = (ui.w, ui.h);
        let mut side = 0.0f32;
        for id in [Some(self.ch.top), self.ch.win_pill].into_iter().flatten() {
            if id != np && ui.alive(id) && ui.n(id).shown && Self::has_visible_content(ui, id) {
                side = side.max(14.0 + ui.measure(id, w, h).0);
            }
        }
        let room = (w - 2.0 * (side + 12.0)).max(0.0).floor();
        if ui.n(np).style.max_w != room {
            ui.nm(np).style.max_w = room;
            ui.layout_dirty = true;
        }
        // (not while trimming / cropping: nothing over the editor bars, and the picture fits above them)
        let on = room >= 140.0 && self.welcome.is_none() && self.ed.trim.is_none() && self.ed.crop.is_none();
        if ui.n(np).shown != on {
            ui.show(np, on);
            ui.layout_dirty = true;
        }
    }
}

impl Viewer {
    pub fn t_failed(&self) -> bool {
        self.failed_card.is_some()
    }
    /// Tests: an id kept for the "Can't play" card's buttons after the card went (13 Dec: a new control got the id
    /// back and its click ran Open with).
    pub fn t_failed_stale(&self) -> bool {
        self.failed_card.is_none() && (self.failed_btn.is_some() || self.failed_store.is_some())
    }
    pub fn t_failed_mpeg2(&self) -> bool {
        self.failed_store.is_some()
    }
    pub fn t_cur_path(&self) -> PathBuf {
        self.cur.clone().unwrap_or_default()
    }
}

impl Viewer {
    /// The file on screen can't be shown: an empty stage and a plain message (never the previous file's picture).
    pub(super) fn show_failed(&mut self, c: &mut Ctx, p: &Path, why: &str) {
        if let Kind::Image { id, w, .. } = &mut c.ui.nm(self.stage).kind {
            *id = 0;
            *w = 0.0;
        }
        self.shown = None;
        self.hide_failed(c.ui);
        // nothing of the file before stays: a song's cover card and title stood behind the message (30 Nov 2026,
        // seen by a reviewer: a broken photo after a song read as that song)
        self.music_card(c.ui, None);
        let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        let needs_codec = ["heic", "heif", "avif", "webp", "jxr", "wdp", "dng"].contains(&ext.as_str());
        let mpeg2 = why.contains(crate::mf::NEEDS_MPEG2);
        // 1.x's note: an HEVC video (phones record these) needs Microsoft's HEVC Video Extensions
        let maybe_hevc = files::media_of(p) == Some(Media::Video) && ["mp4", "m4v", "mov", "3gp", "3g2"].contains(&ext.as_str());
        // the sound can stop Windows from playing a file whose picture is fine (1.x SoundFix.cs): named, and an AAC
        // track without its short description gets "Make a playable copy"
        let maybe_sound = matches!(files::media_of(p), Some(Media::Video) | Some(Media::Music)) && ["mp4", "m4v", "mov", "m4a", "3gp", "3g2"].contains(&ext.as_str());
        // Both read the file's index: on the "probe" worker (READINESS S1); the card is shown now with the plain
        // reason and made again with the right one when the answer comes. `--probe-sync-old`: read here (control).
        let probe = move |p: &Path| -> (bool, Option<crate::soundfix::Trouble>) {
            if let Some(ms) = util::arg("--probe-delay").and_then(|s| s.parse::<u64>().ok()) {
                std::thread::sleep(std::time::Duration::from_millis(ms)); // tests: a slow drive
            }
            let hevc = maybe_hevc && crate::mp4::tracks(p).iter().any(|t| &t.codec == b"hvc1" || &t.codec == b"hev1") && !crate::mf::hevc_decoder();
            (hevc, if maybe_sound { crate::soundfix::problem(p) } else { None })
        };
        let (hevc, trouble) = if !(maybe_hevc || maybe_sound) {
            (false, None)
        } else if let Some((_, h, t)) = self.probed.as_ref().filter(|q| q.0 == p) {
            (*h, t.clone())
        } else if util::flag("--probe-sync-old") {
            probe(p)
        } else {
            let ans = std::sync::Arc::new(std::sync::Mutex::new(None));
            let (a2, p2) = (ans.clone(), p.to_path_buf());
            let a3 = ans.clone();
            if std::thread::Builder::new().name("probe".into()).spawn(move || {
                unsafe {
                    let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
                }
                let r = probe(&p2);
                *a2.lock().unwrap() = Some(r);
            }).is_err() {
                *a3.lock().unwrap() = Some((false, None)); // (no thread: the plain reason stays)
            }
            self.failed_probe = Some((p.to_path_buf(), why.to_string(), ans));
            (false, None)
        };
        let reason = if let Some(t) = &trouble {
            match &t.cause {
                crate::soundfix::Cause::MissingConfig => fvlang::t("fix.missing").to_string(),
                crate::soundfix::Cause::Damaged => fvlang::t("fix.damaged").to_string(),
                crate::soundfix::Cause::RareAac(n) => fvlang::tf("fix.rare", &[("kind", n)]),
                crate::soundfix::Cause::Other(n) => fvlang::tf("fix.other", &[("kind", n)]),
            }
        } else if why.contains(crate::mf::NOT_DECODABLE) {
            fvlang::t("fail.yuv444").to_string()
        } else if mpeg2 {
            fvlang::t("fail.mpeg2").to_string()
        } else if needs_codec && (why.contains("component cannot be found") || why.contains("0x88982F50")) {
            fvlang::t("fail.noDecoder").to_string()
        } else if why.contains("cannot find the file") {
            fvlang::t("fail.gone").to_string()
        } else if std::fs::metadata(p).map(|m| m.len() == 0).unwrap_or(false) {
            fvlang::t("fail.empty").to_string()
        } else if why.contains("being used by another process") || why.contains("used by another") || why.contains("sharing violation") {
            fvlang::t("fail.inUse").to_string()
        } else if why.contains("Access is denied") {
            fvlang::t("fail.noPermission").to_string()
        } else if hevc {
            fvlang::t("fail.hevc").to_string()
        } else if files::media_of(p) == Some(Media::Video) {
            fvlang::t("fail.video").to_string()
        } else if files::media_of(p) == Some(Media::Music) {
            fvlang::t("fail.song").to_string()
        } else {
            fvlang::t("fail.picture").to_string()
        };
        let title = if matches!(files::media_of(p), Some(Media::Video) | Some(Media::Music)) { fvlang::t("fail.cantPlay") } else { fvlang::t("fail.cantShow") };
        let ui = &mut *c.ui;
        let card = ui.add(ui.root, Kind::Panel { fill: Fill::Flyout, radius: ui.theme.r_card.max(8.0), edge: true, shadow: true }, Style::col().w(Size::Px(380.0)).max_w((ui.w - if ui.w < 480.0 { 96.0 } else { 144.0 }).max(220.0)).pad_all(if ui.w < 480.0 { 16.0 } else { 24.0 }).gap(6.0).abs(Align::Center, Align::Center, 0.0, 0.0));
        ui.set_name(card, title, "");
        ui.make_layer(card, 24.0);
        // (the title on two lines when the card is narrow: Russian's ended in "..." in the smallest window)
        ui.add(card, Kind::Label { text: title.into(), role: TextRole::Subtitle, wrap: true }, Style::leaf().w(Size::Fill(1.0)));
        let name_l = ui.add(card, Kind::Label { text: files::breakable(&files::name(p)), role: TextRole::Body, wrap: true }, Style::leaf().w(Size::Fill(1.0)));
        let reason_l = ui.add(card, Kind::Label { text: reason, role: TextRole::Secondary, wrap: true }, Style::leaf().w(Size::Fill(1.0)));
        self.failed_texts = Some((name_l, reason_l));
        ui.add(card, Kind::Spacer, Style::leaf().h(Size::Px(8.0)));
        self.failed_fix = None;
        if trouble.as_ref().is_some_and(|t| t.fixable) {
            let fx = ui.add(card, Kind::Button { label: fvlang::t("fix.make").into(), icon: None, look: BtnLook::Accent, toggle: None, on: Anim::new(0.0) }, Style::leaf().h(Size::Px(34.0)));
            ui.set_name(fx, fvlang::t("fix.make"), fvlang::t("fix.makeTip"));
            self.failed_fix = Some(fx);
        }
        let ow = ui.add(card, Kind::Button { label: fvlang::t("fail.openWithOther").into(), icon: None, look: BtnLook::Standard, toggle: None, on: Anim::new(0.0) }, Style::leaf().h(Size::Px(34.0)));
        ui.set_name(ow, fvlang::t("fail.openWithOther"), "");
        self.failed_btn = Some(ow);
        self.failed_store = None;
        self.failed_store_hevc = false;
        if mpeg2 || (hevc && trouble.is_none()) {
            let st = ui.add(card, Kind::Button { label: fvlang::t("fail.getExt").into(), icon: None, look: BtnLook::Standard, toggle: None, on: Anim::new(0.0) }, Style::leaf().h(Size::Px(34.0)));
            ui.set_name(st, fvlang::t(if mpeg2 { "fail.getExtName" } else { "fail.getHevcName" }), fvlang::t("fail.getExtTip"));
            self.failed_store = Some(st);
            self.failed_store_hevc = !mpeg2;
        }
        self.failed_card = Some(card);
        self.sync_failed(c.ui);
        self.fit_failed(c.ui);
        c.ui.base_dirty = true;
        for &l in &self.ch.fade.clone() {
            c.ui.touch(l); // glass stops showing the previous picture
        }
        self.update_texts(c.ui);
        self.plan(c);
    }

    /// The outline while a file is dragged over the window (1.x's drop outline): a ring inside the window's edge in
    /// the look's ring colour, fading in and out (167 ms; reduced motion: the look's own short fade).
    pub(super) fn drop_ring(&mut self, ui: &mut Ui, on: bool) {
        let mo = ui.theme.motion.clone();
        if on {
            if self.drop_ring.is_some_and(|r| ui.alive(r)) {
                return;
            }
            let r = ui.add(ui.root, Kind::Panel { fill: Fill::DropRing, radius: ui.theme.r_card.max(8.0), edge: false, shadow: false }, Style::stack().abs(Align::Stretch, Align::Stretch, 8.0, 8.0));
            ui.make_layer(r, 0.0);
            let l = ui.layer(r);
            l.opacity.set(0.0);
            l.opacity.to_comp(1.0, mo.ms(mo.fast), Curve::Out3);
            self.drop_ring = Some(r);
        } else if let Some(r) = self.drop_ring.take().filter(|&r| ui.alive(r)) {
            let l = ui.layer(r);
            l.closing = true;
            l.opacity.to_comp(0.0, mo.ms(mo.fast), Curve::Out3);
        }
        ui.layout_dirty = true;
    }
    /// Tests: the ring's box, its layer's opacity (now / heading to) and its place among the root's children.
    pub fn t_ring_info(&self, ui: &Ui) -> String {
        let Some(r) = self.drop_ring.filter(|&r| ui.alive(r)) else { return "none".into() };
        let n = ui.n(r);
        let kids = &ui.n(ui.root).children;
        let at = kids.iter().position(|&k| k == r);
        let layered: Vec<usize> = kids.iter().enumerate().filter(|(_, k)| ui.n(**k).layer.is_some()).map(|(i, _)| i).collect();
        match &n.layer {
            Some(l) => format!("rect={:?} shown={} op={:.2} dirty={} at={at:?} of {} layered={layered:?}", n.rect, n.shown, l.opacity.peek(), l.dirty, kids.len()),
            None => format!("rect={:?} no layer", n.rect),
        }
    }
    pub fn t_drop_ring(&self, ui: &Ui) -> bool {
        self.drop_ring.is_some_and(|r| ui.alive(r))
    }

    pub(super) fn hide_failed(&mut self, ui: &mut Ui) {
        // both buttons' ids go with the card: a kept id came back to a new control (the ids are reused) and its click
        // ran the card's action (13 Dec report: skip forward opened Windows' "Open with" chooser)
        self.failed_btn = None;
        self.failed_store = None;
        self.failed_fix = None;
        if let Some(f) = self.failed_card.take() {
            ui.remove(f);
            self.sync_failed(ui);
        }
    }

    /// A file that can't be shown or played: the controls that could only act on its picture or sound are off, and
    /// the zoom box is empty (1.x). On again with the next file. (Until 30 Nov 2026 a broken video kept a bright
    /// Play button and a broken photo its zoom slider and "100%".)
    pub(super) fn sync_failed(&mut self, ui: &mut Ui) {
        let dead = self.failed_card.is_some();
        // the round play button in the middle: never behind the card (it showed faintly through it)
        if let Some(b) = self.ch.mid_play.filter(|&b| ui.alive(b)) {
            let playing = self.vid.player.as_ref().map(|p| p.playing()).unwrap_or(false);
            // (`--show-mid-play-on-fail`: the old way, for the test's control)
            let want = if dead { util::flag("--show-mid-play-on-fail") } else { !(self.s.center_play == 1 && playing) && !self.mid_squeezed(ui) };
            if ui.n(b).shown != want {
                ui.show(b, want);
                ui.layout_dirty = true;
            }
        }
        let ids: Vec<Id> = self.ch.acts.iter().filter(|(_, a)| matches!(a, A::ZoomIn | A::ZoomOut | A::Fit | A::Actual | A::ZoomMenu | A::Zoom200 | A::Zoom400 | A::Rotate | A::RotateLeft | A::Copy | A::Play | A::SkipBack | A::SkipFwd | A::Mute | A::Repeat | A::SpeedMenu | A::Mini | A::Slideshow)).map(|(id, _)| *id).collect();
        // a song: no mini player and nothing to turn (1.x greyed both; agent round 19 Dec 2026: the button only said
        // "for photos and videos")
        let song = self.is_song() && !self.vid.mini && !util::flag("--song-btn-old");
        for id in ids.into_iter().chain([self.ch.zoom_slider, self.ch.vseek, self.ch.vvol_slider].into_iter().flatten()) {
            let off = dead || (song && matches!(self.ch.acts.get(&id), Some(A::Mini | A::Rotate | A::RotateLeft)));
            if ui.alive(id) && ui.n(id).enabled == off {
                ui.nm(id).enabled = !off;
                ui.changed(id);
            }
        }
        self.update_zoom_label(ui);
    }
}

impl Viewer {
    /// The file on screen is an animated GIF: ask for its frames (once); another file: let go of the last GIF's.
    fn gif_for(&mut self, c: &mut Ctx, p: &Path) {
        if self.gif.as_ref().map(|g| g.0 != p).unwrap_or(false) {
            self.gif_stop(c);
        }
        let many = self.slots.get(p).map(|s| s.frame_count > 1).unwrap_or(false);
        if many && self.gif.is_none() {
            let job = images::request_anim(p, self.max_px, self.hwnd, &c.gfx.tx);
            self.gif = Some((p.to_path_buf(), job, Vec::new(), 0, 0.0));
        }
    }

    fn gif_stop(&mut self, c: &mut Ctx) {
        if let Some((_, _, frames, _, _)) = self.gif.take() {
            // the stage shows the file's still picture again first (a frame id is about to go)
            if let Some(s) = self.shown.as_ref().and_then(|p| self.slots.get(p)) {
                let id = s.id;
                if let Kind::Image { id: i, .. } = &mut c.ui.nm(self.stage).kind {
                    if frames.iter().any(|f| f.0 == *i) {
                        *i = id;
                        c.ui.base_dirty = true;
                    }
                }
            }
            for (id, _) in frames {
                c.gfx.send(Msg::DropImage(id));
            }
        }
    }

    /// An animation job finished: start it if its GIF is still on screen, else drop the frames.
    fn gif_arrived(&mut self, c: &mut Ctx, d: &images::Decoded) -> bool {
        if d.frames.is_empty() && !self.gif.as_ref().map(|g| g.1 == d.id).unwrap_or(false) {
            return false;
        }
        match self.gif.as_mut() {
            Some(g) if g.1 == d.id && d.ok && self.shown.as_ref() == Some(&g.0) => {
                util::log(&format!("gif: {} frames of {} ready ({:.0} ms)", d.frames.len(), files::name(&g.0), d.ms));
                g.2 = d.frames.clone();
                g.3 = 0;
                g.4 = anim::now() + g.2.first().map(|f| f.1 as f64 / 1000.0).unwrap_or(0.1);
            }
            _ => {
                for (id, _) in &d.frames {
                    c.gfx.send(Msg::DropImage(*id));
                }
            }
        }
        true
    }

    fn gif_tick(&mut self, c: &mut Ctx, now: f64) {
        let Some(g) = self.gif.as_mut() else { return };
        if g.2.len() < 2 || now < g.4 - 0.002 {
            return;
        }
        g.3 = (g.3 + 1) % g.2.len();
        let (id, ms) = g.2[g.3];
        g.4 = if g.4 < now - 0.5 { now } else { g.4 } + ms as f64 / 1000.0;
        if let Kind::Image { id: i, .. } = &mut c.ui.nm(self.stage).kind {
            *i = id;
        }
        c.ui.base_dirty = true;
    }
}

impl Viewer {
    pub fn t_stage_id(&self, ui: &Ui) -> u32 {
        if let Kind::Image { id, .. } = &ui.n(self.stage).kind { *id } else { 0 }
    }
    pub fn t_gif_frames(&self) -> usize {
        self.gif.as_ref().map(|g| g.2.len()).unwrap_or(0)
    }
}

impl Viewer {
    /// The zoom percentage: a button that opens the zoom menu (Fit, 100%, 200%, 400%).
    fn pct_button(&mut self, ui: &mut Ui, parent: Id) -> Id {
        // as wide as the widest zoom it can show in the look's font, so it never ends in "..." (a 40 px picture
        // fits the window at 3600 % and can be zoomed 20 times that: "2307..." stood there for a tiny photo)
        let tw = ui.text.layout("00000%", ui.theme.body, f32::INFINITY).w;
        let w = (tw + 22.0).ceil().max(58.0);
        let b = ui.add(parent, Kind::Button { label: fvlang::fmt::percent(100.0), icon: None, look: BtnLook::Subtle, toggle: None, on: Anim::new(0.0) }, Style::leaf().w(Size::Px(w)));
        ui.set_name(b, fvlang::t("bar.zoom"), fvlang::t("bar.zoomTip"));
        self.reg(b, A::ZoomMenu)
    }
}

impl Viewer {
    /// Tests: change the look the way a click in Settings does (with the crossfade).
    pub fn t_change_look(&mut self, c: &mut Ctx, idx: usize) {
        self.setting_changed(c, SetKey::Look, idx, false);
    }
}

impl Viewer {
    /// The photo-only chrome (arrows, bottom bar, Ink's counter and line, Halo's name pill) is hidden on the welcome
    /// screen and while Settings is open; the window's own top bar stays.
    fn chrome_hidden(&self) -> bool {
        self.welcome.is_some() || self.settings_page.is_some() || self.grid.page.is_some() || self.prac.is_some()
    }

    /// Settings > Buttons: the real bars stay on screen behind the page, so every change shows at once.
    pub(super) fn bars_previewed(&self) -> bool {
        self.settings_page.is_some() && ((self.set.cur == settings_ui::Page::Buttons && self.set.query.is_empty()) || self.set.glass_preview) && self.welcome.is_none()
    }
    /// The file's own controls step aside (Settings, the grid, the welcome screen), except behind the Buttons page.
    fn chrome_off(&self) -> bool {
        self.chrome_hidden() && !self.bars_previewed()
    }

    fn sync_hidden(&mut self, ui: &mut Ui) {
        let hide = self.chrome_off();
        // 2.0.0 (final release check): Settings opened with no file lay UNDER the welcome screen: both were drawn,
        // one through the other, and the welcome screen's rows took the clicks meant for Settings. The welcome
        // screen steps aside while Settings is open. (`--welcome-over-old`: as before)
        if let Some(w) = self.welcome {
            let on = self.settings_page.is_none() && self.prac.is_none() || util::flag("--welcome-over-old");
            if ui.alive(w) && ui.n(w).shown != on {
                ui.show(w, on);
            }
        }
        let preview = self.bars_previewed();
        // Ink's bottom gradient would dim the page's lower rows: plain while the bars are shown behind Buttons
        for p in &self.ch.pills {
            if p.kind == bars::PillKind::InkBottom && ui.alive(p.root) {
                let want = if preview { Fill::None } else { Fill::ScrimBottom };
                if let Kind::Panel { fill, .. } = &mut ui.nm(p.root).kind {
                    if *fill != want {
                        *fill = want;
                        ui.changed(p.root);
                    }
                }
            }
        }
        // Ink's top gradient would dim Settings' first rows: plain while Settings is open
        let top = self.ch.top;
        if ui.theme.layout == Layout::Ink && ui.alive(top) {
            let want = if self.settings_page.is_some() || self.grid.page.is_some() || self.prac.is_some() { Fill::None } else { Fill::ScrimTop };
            if let Kind::Panel { fill, .. } = &mut ui.nm(top).kind {
                if *fill != want {
                    *fill = want;
                    ui.changed(top);
                }
            }
        }
        for id in self.ch.file_only.clone() {
            // (the name pill: fit_name)
            if ui.alive(id) && Some(id) != self.ch.name_pill {
                // behind the Buttons page the side arrows show only where they are clear of the page's column
                let arrow = self.ch.pills.iter().any(|p| p.root == id && matches!(p.kind, bars::PillKind::Arrow(_)));
                // 2.0.0 (final check): the round Play button in the middle steps aside too: it sat on top of the
                // page's rows at every window size (`--mid-play-preview-old` = before)
                let mid = preview && self.ch.mid_play.is_some_and(|b| ui.alive(b) && ui.n(b).parent == Some(id)) && !util::flag("--mid-play-preview-old");
                ui.show(id, !hide && !(preview && arrow && ui.w < 1180.0) && !mid);
            }
        }
        // Settings / the welcome screen: only the window's name and its own buttons stay in the top bars; every file
        // button steps aside, and so do dividers and pills left with nothing in them (apply_width re-shows by width)
        // (the welcome screen's own buttons stay: "Open a file", Settings)
        let welcome = self.welcome;
        let in_welcome = |ui: &Ui, mut id: Id| -> bool {
            while let Some(p) = ui.n(id).parent {
                if Some(p) == welcome {
                    return true;
                }
                id = p;
            }
            false
        };
        let own: [Option<Id>; 3] = [self.ch.vtracks, self.ch.mid_play, self.ch.vsubs];
        let items: Vec<Id> = self.ch.acts.iter().filter(|(i, a)| !Self::window_act(a) && !(ui.alive(**i) && in_welcome(ui, **i)) && !own.contains(&Some(**i))).map(|(i, _)| *i).collect();
        for id in items {
            if ui.alive(id) && ui.n(id).shown == hide && !self.ch.narrow.iter().any(|(n, _)| *n == id) {
                ui.show(id, !hide);
                ui.layout_dirty = true;
            }
        }
        for root in self.ch.roots.clone() {
            if !ui.alive(root) || self.ch.file_only.contains(&root) {
                continue;
            }
            let mut stack = vec![root];
            let mut dividers = Vec::new();
            while let Some(n) = stack.pop() {
                for &k in &ui.n(n).children {
                    if matches!(ui.n(k).kind, Kind::Panel { fill: Fill::Divider, .. }) {
                        dividers.push(k);
                    }
                    stack.push(k);
                }
            }
            for d in dividers {
                if ui.n(d).shown == hide {
                    ui.show(d, !hide);
                }
            }
        }
        self.apply_width(ui);
        for root in self.ch.roots.clone() {
            if !ui.alive(root) || self.ch.file_only.contains(&root) {
                continue;
            }
            let want = !hide || Self::has_visible_content(ui, root);
            if ui.n(root).shown != want {
                ui.show(root, want);
            }
        }
        self.fit_name(ui);
        self.editor_bars_hide(ui);
        // (the bars' roots all came back above: the hold's "2x" pill too; it shows only while held)
        if !util::flag("--pill-old") {
            self.sync_hold_pill(ui);
        }
    }

    /// The window's own buttons (they stay while Settings or the welcome screen is open).
    fn window_act(a: &A) -> bool {
        matches!(a, A::Min | A::Max | A::Close)
    }

    fn has_visible_content(ui: &Ui, id: Id) -> bool {
        ui.n(id).children.iter().any(|&k| {
            let n = ui.n(k);
            n.shown && (matches!(n.kind, Kind::Button { .. } | Kind::Label { .. } | Kind::Slider { .. }) || Self::has_visible_content(ui, k))
        })
    }
}

impl Viewer {
    pub fn t_set_edge(&mut self, c: &mut Ctx, v: u32) {
        let old = self.s.clone();
        self.s.edge_line = v;
        self.apply_settings(c, &old);
    }
}

impl Viewer {
    /// Inactive for 30 s: keep only the file on screen (the neighbours come back when the window is active again).
    fn trim(&mut self, c: &mut Ctx) {
        self.trimmed = true;
        let before = self.slots.len();
        self.plan(c);
        util::log(&format!("inactive 30 s: {before} -> {} pictures held", self.slots.len()));
    }

    pub fn t_inactive(&mut self, c: &mut Ctx, on: bool) {
        if on {
            self.inactive_since = Some(anim::now() - 31.0);
            self.trim(c);
        } else {
            self.trimmed = false;
            self.inactive_since = None;
            self.plan(c);
        }
    }
}

impl Viewer {
    pub fn t_pan(&self, ui: &Ui) -> (f32, f32) {
        if let Kind::Image { px, py, .. } = &ui.n(self.stage).kind { (px.peek(), py.peek()) } else { (0.0, 0.0) }
    }
}

impl Viewer {
    /// Tests: the Settings page's switches and segmented choices: (id, name, is a switch).
    pub fn t_settings_controls(&self, ui: &Ui) -> Vec<(Id, String, bool)> {
        let Some((_, _, map)) = &self.settings_page else { return Vec::new() };
        map.iter()
            .filter_map(|(id, k)| match &ui.n(*id).kind {
                Kind::Switch { label, .. } => Some((*id, label.clone(), true)),
                Kind::Segmented { .. } => Some((*id, format!("{k:?}"), false)),
                _ => None,
            })
            .collect()
    }
}

impl Viewer {
    pub fn t_change_glow(&mut self, c: &mut Ctx, v: usize) {
        self.setting_changed(c, SetKey::Glow, v, false);
    }
}

impl Viewer {
    pub fn t_set_clear(&mut self, c: &mut Ctx, on: bool) {
        self.setting_changed_now(c, SetKey::BarGlass, (!on) as usize, on);
    }
}

impl Viewer {
    pub(super) fn bars_leave(&mut self, c: &mut Ctx) {
        if self.bars_shown && self.s.hide_delay > 0.0 && c.ui.open_menu.is_none() && c.ui.captured.is_none() && self.settings_page.is_none() && !self.grid_open() && !self.practice_open() && !self.editing() && c.ui.modal.is_none() && self.shown.is_some() && self.slide.is_none() {
            self.show_bars(c.ui, false);
        }
    }
    pub fn t_pointer_left(&mut self, c: &mut Ctx) {
        self.bars_leave(c);
    }
}

impl Viewer {
    /// Tests: the window's Close button, and its centre in screen pixels (written to <out>\close.txt).
    pub fn t_close_id(&self) -> Option<Id> {
        self.ch.acts.iter().find(|(_, a)| **a == A::Close).map(|(i, _)| *i)
    }
    pub fn t_close_screen(&self, ui: &Ui) -> Option<(i32, i32)> {
        let r = ui.n(self.t_close_id()?).rect;
        let mut p = POINT { x: (r.cx() * ui.scale) as i32, y: (r.cy() * ui.scale) as i32 };
        unsafe {
            let _ = windows::Win32::Graphics::Gdi::ClientToScreen(HWND(self.hwnd as _), &mut p);
        }
        Some((p.x, p.y))
    }
}

impl Viewer {
    /// Tests: the skip buttons' area (both), in window pixels.
    pub fn t_skip_px(&self, ui: &Ui) -> Option<(i32, i32, i32, i32)> {
        let rs: Vec<crate::util::Rect> = self.ch.acts.iter().filter(|(_, a)| matches!(a, A::SkipBack | A::SkipFwd)).map(|(i, _)| ui.n(*i).rect).filter(|r| r.w > 0.0).collect();
        let u = rs.iter().skip(1).fold(*rs.first()?, |a, b| a.union(b));
        let s = ui.scale;
        Some(((u.x * s) as i32 - 4, (u.y * s) as i32 - 4, (u.w * s) as i32 + 8, (u.h * s) as i32 + 8))
    }
}

impl Viewer {
    /// An overlay owns the wheel: Settings (every page, the picker, search), a dialog, an open menu, the volume / speed
    /// popup, or the pointer on the Info pane or the "Resumed at" card. The wheel then never reaches the viewer behind it (no switching files, zoom,
    /// volume or speed), also when the overlay has nothing to scroll or is at its end (the user, 29 Nov).
    /// The mini player's button at this place, whether or not the buttons show right now.
    pub(super) fn mini_button_at(&self, ui: &Ui, x: f32, y: f32) -> Option<Id> {
        // (the play button in the middle is not one of them: the wheel over the middle of the mini player switches
        // files, as it always did)
        (0..ui.nodes.len()).find(|&i| ui.alive(i) && Some(i) != self.ch.mid_play && matches!(ui.nodes[i].kind, Kind::Button { .. }) && ui.shown_all(i) && ui.nodes[i].rect.w > 0.0 && ui.nodes[i].rect.inset(-3.0).contains(x, y))
    }

    fn wheel_blocked(&self, ui: &Ui, on_own: bool) -> bool {
        if self.settings_page.is_some() || self.grid.page.is_some() || self.edit.is_some() || self.dialog.is_some() || ui.modal.is_some() || ui.open_menu.is_some() {
            return true;
        }
        // the speed popup (its slider) is like a menu: while it is open the wheel is for it, wherever the pointer is.
        // (The volume / speed NUMBERS are not: they only show the value; 1.32.1 never blocked the wheel for them. With
        // `--wheel-gap-old` they block again, the test control.)
        if !on_own && self.vid.speed_pop.as_ref().map(|p| ui.alive(p.id)).unwrap_or(false) {
            return true;
        }
        if !on_own && util::flag("--wheel-gap-old") && [&self.vid.vol_pop, &self.vid.spd_pop].into_iter().flatten().any(|p| ui.alive(p.id)) {
            return true;
        }
        let Some(h) = ui.hot.filter(|&h| ui.alive(h)) else { return false };
        let mut cards = Vec::new();
        if self.info_open {
            cards.push(self.info_pane);
        }
        for p in [&self.vid.resume_pop].into_iter().flatten() {
            cards.push(p.id);
        }
        cards.into_iter().any(|o| o != 0 && ui.alive(o) && inside(ui, h, o))
    }
}


/// A folder path at most `max` characters long: whole folder names are dropped from its start ("...\\b\\c").
pub(crate) fn short_folder(p: &str, max: usize) -> String {
    if p.chars().count() <= max {
        return p.to_string();
    }
    let parts: Vec<&str> = p.split('\\').collect();
    let mut out = String::new();
    for k in (0..parts.len()).rev() {
        let next = if out.is_empty() { parts[k].to_string() } else { format!("{}\\{out}", parts[k]) };
        if next.chars().count() + 2 > max && !out.is_empty() {
            break;
        }
        out = next;
    }
    format!("\u{2026}\\{out}")
}

impl Viewer {
    /// Tests (gaps2): built small, the side arrow's width, the middle play button's width.
    pub fn t_small(&self, ui: &Ui) -> (bool, f32, Option<f32>) {
        let arrow = self.ch.next_arrow.filter(|&a| ui.alive(a)).map(|a| ui.n(a).rect.w).unwrap_or(0.0);
        let arrow = (0..ui.nodes.len()).filter(|&i| ui.alive(i) && ui.nodes[i].shown && ui.nodes[i].name == "Next").map(|i| ui.nodes[i].rect.w).next().unwrap_or(arrow);
        (self.ch.small, arrow, self.ch.mid_play.filter(|&b| ui.alive(b)).map(|b| ui.n(b).rect.w))
    }
    pub fn t_stage_rect(&self, ui: &Ui) -> crate::util::Rect {
        ui.n(self.stage).rect
    }
    pub fn t_pending_go(&self) -> bool {
        self.pending_go.is_some()
    }
}

// ======================== Tests from the second code review (27 Dec 2026) ========================
#[cfg(test)]
mod s7_tests {
    use super::*;
    use std::sync::mpsc::Receiver;

    struct Rig {
        ui: Ui,
        acts: Vec<Act>,
        gfx: crate::gfx::Gfx,
        hwnd: HWND,
        rx: Receiver<Msg>,
        v: Viewer,
    }
    macro_rules! cx {
        ($r:expr) => {
            Ctx { ui: &mut $r.ui, acts: &mut $r.acts, maxed: false, gfx: &$r.gfx, hwnd: $r.hwnd }
        };
    }

    fn rig() -> Rig {
        unsafe { std::env::set_var("FASTVIEWER2_TEST_ARGS", "--test|unit") };
        assert!(util::arg("--test").is_some(), "run the s7_ tests alone: without --test the user's own lists would be used");
        anim::set_now(anim::clock());
        let hwnd = unsafe {
            CreateWindowExW(WINDOW_EX_STYLE(0), windows::core::w!("STATIC"), windows::core::w!("s7"), WS_POPUP, 0, 0, 800, 600, None, None, None, None).unwrap()
        };
        let s = Settings::default();
        let mut ui = Ui::new(crate::looks::from_settings(&s), crate::text::TextSys::new().expect("text"));
        let (tx, rx) = std::sync::mpsc::channel();
        let gfx = crate::gfx::Gfx { tx, stats: Default::default() }; // (no render thread: the messages are read here)
        let v = Viewer::new(&mut ui, hwnd, s, None);
        ui.layout();
        Rig { ui, acts: Vec::new(), gfx, hwnd, rx, v }
    }
    /// A fresh folder with these (junk) files; its path as Windows spells it.
    fn folder(name: &str, files: &[&str]) -> PathBuf {
        let d = std::env::temp_dir().join("fv-review2").join(format!("s7-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let d = files::plain_path(&std::fs::canonicalize(&d).unwrap());
        for f in files {
            std::fs::write(d.join(f), b"junk").unwrap();
        }
        d
    }
    fn entry(p: PathBuf) -> Entry {
        Entry { path: p, modified: std::time::UNIX_EPOCH, created: std::time::UNIX_EPOCH, size: 4 }
    }
    fn dropped(rx: &Receiver<Msg>) -> Vec<u32> {
        rx.try_iter().filter_map(|m| if let Msg::DropImage(id) = m { Some(id) } else { None }).collect()
    }
    fn playing_gif(p: &Path) -> Option<(PathBuf, u32, Vec<(u32, u32)>, usize, f64)> {
        Some((p.to_path_buf(), 900_000, vec![(900_001, 100), (900_002, 100), (900_003, 100)], 0, anim::now() + 0.1))
    }

    /// I1 = J5 = R1: closing the window lets go of the moving GIF's frames.
    #[test]
    fn s7_i1_close_drops_gif_frames() {
        let mut r = rig();
        r.v.test = Some(crate::vtest::VTest::new("unit")); // (closing then writes no settings)
        r.v.gif = playing_gif(Path::new(r"C:\none\a.gif"));
        let _ = r.v.msg(&mut cx!(r), WM_CLOSE, WPARAM(0), LPARAM(0));
        let d = dropped(&r.rx);
        assert!([900_001, 900_002, 900_003].iter().all(|i| d.contains(i)), "frames left on the graphics card; dropped only {d:?}");
    }

    /// I1, the small ones: the quarter-size picture of a minimized window.
    #[test]
    fn s7_i1_close_drops_sleep_thumb() {
        let dir = folder("thumb", &["a.jpg"]);
        let mut r = rig();
        r.v.test = Some(crate::vtest::VTest::new("unit"));
        let before = images::shared_count();
        r.v.sleep_thumb = Some(images::acquire(&dir.join("a.jpg"), Media::Photo, (333, 222), 20, r.v.hwnd, &r.gfx.tx, false));
        let _ = r.v.msg(&mut cx!(r), WM_CLOSE, WPARAM(0), LPARAM(0));
        assert_eq!(images::shared_count(), before, "the small copy is still counted as held");
    }

    /// I2 = J6b: after the graphics card was lost the old frames' ids mean nothing.
    #[test]
    fn s7_i2_device_reset_forgets_gif() {
        let mut r = rig();
        r.v.gif = playing_gif(Path::new(r"C:\none\a.gif"));
        r.v.device_reset_now(&mut cx!(r));
        assert!(r.v.gif.is_none(), "the GIF goes on with pictures the renderer no longer has");
    }

    /// J6a: no file on screen, no GIF ticking behind the welcome screen.
    #[test]
    fn s7_j6_empty_stops_gif() {
        let mut r = rig();
        r.v.gif = playing_gif(Path::new(r"C:\none\a.gif"));
        r.v.empty(&mut cx!(r));
        assert!(r.v.gif.is_none(), "the GIF still ticks (and is drawn again) with no file open");
    }

    /// J2: a window minimized before its 30 s trim sets no timer for a moment in the past.
    #[test]
    fn s7_j2_minimized_timer_rests() {
        let mut r = rig();
        r.v.bars_shown = false;
        r.v.asleep = true;
        r.v.trimmed = false;
        r.v.inactive_since = Some(anim::now() - 31.0);
        r.v.timers(&mut cx!(r));
        let left = r.v.next_timer() - anim::now();
        assert!(left > 0.0, "the timer is due {left:.1} s from now, again after every tick");
    }

    /// J3: 5,000 files, shuffled, one arrives. Prints 1,250 / 2,500 / 5,000 (times 4 each step = quadratic; 50,000 = 100 x the last).
    #[test]
    fn s7_j3_shuffle_merge_is_quick() {
        let mut r = rig();
        let mut last = 0.0;
        for n in [1250usize, 2500, 5000] {
            let mut list: Vec<Entry> = (0..n).map(|i| entry(PathBuf::from(format!(r"C:\Users\someone\Pictures\Holiday 2026\IMG_{i:06}.jpg")))).collect();
            r.v.sorted = Some(list.clone());
            r.v.files = list.iter().rev().cloned().collect();
            r.v.cur = Some(list[n / 2].path.clone());
            list.push(entry(PathBuf::from(r"C:\Users\someone\Pictures\Holiday 2026\new.jpg")));
            let t = std::time::Instant::now();
            let out = r.v.shuffle_merge(list);
            last = t.elapsed().as_secs_f64();
            println!("shuffle_merge, {n} files and one new: {last:.3} s");
            assert_eq!(out.len(), n + 1);
        }
        assert!(last < 0.2, "the window stood still for {last:.2} s with 5,000 files");
    }

    /// J4: the folder can't be read for a moment (here: renamed away); the list is kept.
    /// (If the fix makes files::list return an error, hand that error over here instead of the empty list.)
    #[test]
    fn s7_j4_unreadable_folder_keeps_list() {
        let dir = folder("away", &["a.jpg", "b.jpg"]);
        let mut r = rig();
        r.v.folder = Some(dir.clone());
        r.v.files = files::list(&dir, 0, 1).0;
        assert_eq!(r.v.files.len(), 2, "set-up");
        r.v.cur = Some(dir.join("a.jpg"));
        let gone = dir.with_extension("gone");
        let _ = std::fs::remove_dir_all(&gone);
        std::fs::rename(&dir, &gone).unwrap();
        let l = files::list(&dir, 0, 1).0;
        *r.v.relisted.lock().unwrap() = Some((dir.clone(), l, 0));
        r.v.relisted(&mut cx!(r));
        let (n, card) = (r.v.files.len(), r.v.empty_folder.is_some());
        let _ = std::fs::rename(&gone, &dir);
        assert!(n == 2 && !card, "{n} files left, 'No photos or videos' shown: {card}");
    }

    /// J4, second half: the folder is back and even opened again: is it watched? (`set_folder` makes a new watch only for ANOTHER folder.)
    #[test]
    fn s7_j4_folder_back_is_watched() {
        let dir = folder("back", &["a.jpg"]);
        let mut r = rig();
        let heard = |h: HWND, ms: u64| {
            let t = std::time::Instant::now();
            let mut m = MSG::default();
            let mut n = 0;
            while t.elapsed().as_millis() < ms as u128 {
                while unsafe { PeekMessageW(&mut m, Some(h), WM_APP_FOLDER, WM_APP_FOLDER, PM_REMOVE) }.as_bool() {
                    n += 1;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            n
        };
        r.v.set_folder(&mut cx!(r), dir.clone(), files::list(&dir, 0, 1).0);
        heard(r.hwnd, 500);
        std::fs::write(dir.join("b.jpg"), b"junk").unwrap();
        assert!(heard(r.hwnd, 1000) > 0, "set-up: the watch works at first");
        std::fs::remove_dir_all(&dir).unwrap();
        heard(r.hwnd, 500);
        let t = std::time::Instant::now();
        while std::fs::create_dir(&dir).is_err() {
            assert!(t.elapsed().as_secs() < 5, "set-up: the folder's name isn't free again (nothing learnt)");
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        std::fs::write(dir.join("a.jpg"), b"junk").unwrap();
        r.v.set_folder(&mut cx!(r), dir.clone(), files::list(&dir, 0, 1).0); // (opened again)
        heard(r.hwnd, 500);
        std::fs::write(dir.join("c.jpg"), b"junk").unwrap();
        assert!(heard(r.hwnd, 1000) > 0, "a new file in the folder that came back is never noticed");
    }

    /// J7a: "Delete A?" is answered after B was dropped on the window: B stays.
    #[test]
    fn s7_j7_delete_keeps_other_file() {
        let (d1, d2) = (folder("del1", &["a.jpg", "a2.jpg"]), folder("del2", &["b.jpg"]));
        let mut r = rig();
        let (a, b) = (d1.join("a.jpg"), d2.join("b.jpg"));
        std::fs::remove_file(&a).unwrap(); // (gone already = counts as deleted; keeps the real Recycle Bin out of it)
        r.v.open(&mut cx!(r), &b);
        assert_eq!(r.v.cur.as_deref(), Some(b.as_path()), "set-up");
        r.v.delete(&mut cx!(r), &a, false); // what Enter on the open question runs (viewer.rs Ev::Dialog)
        assert!(r.v.pending_go.is_none() && r.v.cur.as_deref() == Some(b.as_path()), "the window leaves b.jpg: pending {:?}, now {:?}", r.v.pending_go, r.v.cur);
    }

    /// J7b: deleted before the folder was listed: not the welcome screen.
    #[test]
    fn s7_j7_delete_before_listing() {
        let d = folder("del3", &["a.jpg", "b.jpg"]);
        let mut r = rig();
        let a = d.join("a.jpg");
        r.v.files = vec![entry(a.clone())];
        r.v.cur = Some(a.clone());
        r.v.listing = true; // (open() just asked for the list)
        std::fs::remove_file(&a).unwrap();
        r.v.delete(&mut cx!(r), &a, false);
        assert!(r.v.pending_go != Some(None) && r.v.welcome.is_none(), "goes to the welcome screen although b.jpg is there");
    }

    /// J8: the path the user opened is kept. A junction needs no rights and goes down the same road as a mapped drive
    /// (canonicalize = Windows' final path). If the fix is only a second look-up in positions / turns, this one stays red.
    #[test]
    fn s7_j8_opened_path_is_kept() {
        let d = folder("real", &["a.jpg"]);
        let j = d.with_extension("junction");
        let _ = std::fs::remove_dir(&j);
        let ok = std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(&j).arg(&d).output().unwrap().status.success();
        assert!(ok, "set-up: no junction");
        let mut r = rig();
        r.v.open(&mut cx!(r), &j.join("a.jpg"));
        let got = r.v.cur.clone();
        let _ = std::fs::remove_dir(&j); // (the junction only)
        assert_eq!(got, Some(j.join("a.jpg")), "opened by one name, kept under another");
    }

    /// J9: the late list of the folder before doesn't replace the folder opened after it.
    #[test]
    fn s7_j9_late_list_is_dropped() {
        let (a, b) = (folder("slow", &["a.jpg"]), folder("next", &["b.jpg"]));
        let mut r = rig();
        r.v.listing = true;
        r.v.list_want = Some(a.clone()); // (a file of A was opened: list_async(A) is still running)
        r.v.open(&mut cx!(r), &b); // folder B dropped on the window
        assert_eq!(r.v.folder.as_ref(), Some(&b), "set-up");
        *r.v.listed.lock().unwrap() = Some((a.clone(), files::list(&a, 0, 1).0, "name"));
        let _ = r.v.msg(&mut cx!(r), WM_APP_LISTED, WPARAM(0), LPARAM(0));
        assert_eq!(r.v.folder.as_ref(), Some(&b), "A's list took over while {:?} is on screen", r.v.cur);
    }

    /// J10: a slideshow rests while the window is minimized (the user's choice, 28 Dec 2026; 1.x goes on).
    #[test]
    fn s7_j10_slideshow_rests_minimized() {
        let d = folder("show", &["a.jpg", "b.jpg"]);
        let mut r = rig();
        r.v.files = files::list(&d, 0, 1).0;
        r.v.cur = Some(d.join("a.jpg"));
        r.v.slide = Some(anim::now() - 1.0);
        let _ = r.v.msg(&mut cx!(r), WM_SIZE, WPARAM(SIZE_MINIMIZED as usize), LPARAM(0));
        r.v.timers(&mut cx!(r));
        assert!(r.v.next_timer() > anim::now() + 0.5, "a timer for a moment in the past: the window would spin");
        assert_eq!(r.v.cur, Some(d.join("a.jpg")), "the show went on in a minimized window (a video would now play aloud)");
    }
}

