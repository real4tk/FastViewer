# FastViewer 2.0: complete feature list (version 2.0.1)

FastViewer is a fast photo, video and music viewer for Windows 10 and 11. Version 2.0 is a rewrite from the ground up:
the 1.x line was C# / WPF, 2.0 is Rust with its own window, drawing, player and editor. Its main point is still that
switching between files is instant: the next and previous files are loaded ahead, so a switch only changes which
picture is drawn. In the built-in switch test the median switch takes about 0.03 ms, and a cold start shows a photo
in about 0.46 s (1.31.1 on the same PC: about 0.74 s).

FastViewer 2.0 replaces 1.x in place: same exe name (FastViewer.exe), same folder, same settings files, so "Open
with", default apps, pins and shortcuts keep working, and going back to 1.33 is one click.
Public on GitHub: github.com/real4tk/FastViewer (MIT licence).

## How it's built

- **Rust** (edition 2024), Windows only (x86-64). Everything goes through Windows' own parts via the `windows` crate
  0.62: Direct3D 11, Direct2D, DirectWrite and DirectComposition for drawing, Media Foundation for video and sound
  decoding and encoding, WIC for photos, WASAPI for sound output, WinHTTP for updates. No ffmpeg, no .NET, no web
  view. Screen readers through AccessKit (`accesskit` 0.25, `accesskit_windows` 0.35); `miniz_oxide` unpacks zips.
- **One portable FastViewer.exe** (about 11.5 MB; the Inter font is embedded). The C runtime is linked statically
  (`+crt-static` in `app\.cargo\config.toml`), so nothing has to be installed. `app\build.rs` puts the icon and a
  version resource (ProductName "FastViewer", ProductVersion = the release's version) into the exe with rc.exe from
  the Windows SDK; both updaters (1.33's and 2.0's) refuse an exe without it. Release builds: `cargo build --release`
  in `app\` (LTO, one codegen unit, `panic = "abort"`); a .pdb is made next to the exe and kept with each release
  (never shipped) so an error report's addresses can be turned back into source lines. The release exe is built
  with path remapping, so it holds no folder names of the build PC.
- **Release zip** `FastViewer-<version>.zip`: FastViewer.exe at the zip's root plus the text files ("What's new.txt",
  "How to use FastViewer.txt", "Third-party licences.txt").
- **Seven crates.** The app plus six libraries, each in a folder of its own beside it (the app's Cargo.toml takes them
  by relative path):

| Crate | Folder | What it holds |
|---|---|---|
| `fastviewer2` (the exe) | `FastViewer2\app` | the window, UI layer, viewer, player, settings screens; uses the six below |
| `fvengine` | `FastViewer2-engine\engine` | the editor engine: Save clip, Smaller file, compatible copy, Send to Discord, GIF, crop, Convert, saving a video's turn, cutting songs; MP4 reader and writer, H.264 / HEVC exact cuts, hardware H.264 encoder with Microsoft's software encoder as fallback, AAC encoder, MP3 / FLAC / WAV cutting |
| `fvcaptions` | `FastViewer2-captions\captions` | .srt / .vtt reading and writing, Whisper and Parakeet captions, tidying, English translation (Hy-MT2 through llama.cpp), burned-in captions, smoother video (RIFE), where captions are kept, helper processes |
| `fvsystem` | `FastViewer2-system\system` | updater (GitHub releases, checks, exe swap), default app registration, error log and report, credits, version handling, a small JSON reader, SHA-256, zip reader |
| `fvlang` | `FastViewer2-languages\lang` | every text the app shows in American English, Dutch and Russian (`catalog\*.txt`), plurals, numbers, sizes, dates |
| `fvhealth` | `FastViewer2-health\health` | the health log (real-use measurements, only on this PC), Your stats, Copy diagnostics |
| `fvmigrate` | `FastViewer2-migrate\migrate` | reads and writes 1.x's own files in place and in 1.x's exact format (settings.ini, Custom look, .fvlook, positions, rotations, recent, loudness), so 1.x and 2.0 share them |

  Each library folder also has a small command-line tool used by its tests (`fvtool`, `fvcap`, `fvsys`, `fvlang`,
  `fvhealth`, `fvmig`). The libraries have no UI: the app calls them from worker threads.

- **Main source files** (`app\src`):
  - Start and windows: `main.rs` (start-up: graphics device, first decode and window made at the same time),
    `app.rs` (one process for every window, the pipe a second start hands its file through, the tray),
    `window.rs` (own title bar with Windows' snapping and resizing, DPI, frame pacing on the screen's refresh,
    full screen and mini player shapes).
  - UI layer: `ui.rs` (retained node tree, flexbox-like layout, hit-testing, focus, menus, toasts, tooltips),
    `paint.rs` (drawing each kind of control), `text.rs` (cached DirectWrite layouts), `textbox.rs` (text box with
    selection, undo, clipboard and IME), `anim.rs` (the one animation system: tweens and springs, interruptible,
    the same path at any refresh rate), `a11y.rs` (screen readers), `icons.rs` (line icons), `gfx.rs` (the render
    thread: Direct3D / Direct2D / DirectComposition, layers, recovery after the graphics card is lost),
    `backdrop.rs` (live glass behind see-through windows), `theme.rs` and `looks.rs` (one token set for every look).
  - Viewer: `viewer.rs` (the viewer screen, instant switching, zoom, turn, delete, Undo), `files.rs` (the folder's
    files, order, Show filter, folder watching, recent.txt), `images.rs` (decode pool, screen-size decoding, EXIF
    orientation, GIF), `viewer_bars.rs` (bars built from lists), `viewer_baredit.rs` and `viewer_edit.rs` (the bar
    editor and the edit mode over the picture), `viewer_menus.rs` (the "..." menus and right-click menu),
    `viewer_keys.rs` and `keys.rs` (actions, two keys each), `viewer_grid.rs`, `grid.rs`, `thumbs.rs` (All files
    and the thumbnail strip, from Windows' thumbnail cache), `viewer_settings.rs` (Settings, search, look picker,
    Custom look editor), `viewer_about.rs` (About: stats, error report, health log), `shell.rs` (Recycle Bin and
    restoring from it, copy, Open with, file dialogs, desktop background), `taskbar.rs`, `droptarget.rs`,
    `rotations.rs`, `positions.rs`, `settings.rs`.
  - Player: `player.rs` (decode thread per file, pictures on the graphics card, one present thread on the screen's
    vertical blank), `mf.rs` (Media Foundation and the separate video device), `sound.rs` (own sound output, mixing,
    the clock), `stretch.rs` (same pitch at any speed, WSOLA), `loudness.rs` (Even out volume), `tracks.rs` (which
    sound tracks are heard), `mp4.rs` and `mpeg.rs` (what Media Foundation leaves out of MP4 / MOV and MPEG streams),
    `tonemap.rs` (HDR to normal colours), `vinfo.rs` (frame rate and video format for Info), `soundfix.rs` and
    `viewer_fix.rs` (Make a playable copy), `viewer_video.rs` (video bar, play, skips, speed, A-B loop, resume).
  - Editor and captions: `viewer_trim.rs`, `strip.rs` (trim bar and its filmstrip), `viewer_crop.rs`,
    `viewer_editor.rs` (editor jobs and their card), `replace.rs` (Replace original's safe swap), `viewer_captions.rs`,
    `viewer_capjob.rs`, `viewer_subedit.rs` (subtitles, caption jobs, subtitle editor), `viewer_smooth.rs`,
    `viewer_cover.rs` and `cover.rs` (Change cover), `addon_dl.rs` and `viewer_addons.rs` (add-on downloads).
  - System: `system.rs` and `viewer_system.rs` (updates, Go back, default app, error log), `health_hooks.rs`,
    `viewer_beta.rs` (the one-time card for settings from a 2.0 beta).
  - Tests: `vtest*.rs` (hidden scripted tests and the ops driver), `demo.rs` (the UI layer's demo window).
- Fonts: `app\fonts\Inter-Regular.ttf`, `Inter-SemiBold.ttf` (SIL Open Font License); icon and resources in `app\res`.

## File types

- Photos: .jpg .jpeg .jfif .jpe .png .bmp .gif .tif .tiff .ico .webp .heic .heif .jxr .wdp .dng .avif (read with
  Windows' imaging codecs; HEIC and AVIF need Microsoft's extensions from the Store, as in 1.x).
- Videos: .mp4 .m4v .mov .wmv .avi .mkv .3gp .3g2 .mts .m2ts .ts .mpg .mpeg .asf .webm (decoded by Media Foundation
  on the graphics card). MPEG transport and program streams (.ts .mts .m2ts .mpg .mpeg) get their own time handling
  (`mpeg.rs`), so they play at full rate and jump correctly. MPEG-2 pictures need Microsoft's free MPEG-2 Video
  Extension and HEVC needs the HEVC Video Extensions: the "Can't play" card says so and has a button to the Store page.
- Music: .mp3 .m4a .aac .wav .flac .wma, shown as a card with the album cover (or a note), title and artist; the cover
  shrinks in a small window so title and artist stay readable.
- Animated GIFs play. Photos with see-through parts are drawn on the look's background.
- HDR videos (PQ / HLG) are shown in normal colours: by Windows' video processor, or by FastViewer's own shader on
  drivers that would clip them.
- Files that can't be shown get a plain reason (empty file, gone, in use by another app, no permission, no decoder,
  damaged or incomplete, H.264 in full colour 4:4:4 / 4:2:2 that Windows can't decode) and "Open with another app".

## Instant switching (the core)

- The file on screen and 1, 2 or 3 files each way (Settings > Speed > Load ahead, default 2; Off saves memory) are
  decoded ahead into "slots" on the graphics card. Next / previous only changes which picture is drawn.
- Photos are decoded at screen size (a 12 MP photo takes a few MB, not 48); zooming in past that loads the full photo
  by itself. Decoding runs on a small pool of threads; the file on screen goes first, then its neighbours.
- Videos and songs nearby get their first picture ("poster") ready ahead, made by the same decoder and processor as
  the player, so the poster is exactly the first picture played. The player starts behind it.
- A file that is not ready yet keeps the old picture on screen until its own is decoded (no black flash between files,
  also when clicking many times a second), and its decode jumps the queue.
- Fade between files (Settings > Viewing, off by default): the photo you leave fades out over the next one; quick
  clicks still switch at once.
- Minimized windows let go of their pictures (Settings > Speed, on) and get them back when they return.

## Opening files

- Double-click in File Explorer (after Settings > Default app), drag and drop a file or folder onto the window (an
  outline shows it will open there), the Open button or Ctrl+O, a folder on the command line.
- One FastViewer process serves every window: a second start (a double-click in Explorer while FastViewer runs) hands
  its file through a private pipe and quits, and the file opens in a new window within a few milliseconds.
  Ctrl+N opens a new window.
- Only that folder (no subfolders), skipping hidden files. Order (Settings > Viewing): Same as File Explorer (asks the
  open Explorer window how the folder is sorted), Name, Date modified newest first, Date modified oldest first.
  Show: Everything, Photos and videos, Only photos, Only videos, Only music. "Go back to the start after the last
  file" (on by default). Shuffle (X).
- Folder watching: new, renamed and deleted files appear and disappear by themselves. A folder that can't be read for a moment (a USB
  stick, a network folder) keeps its list and is looked at again every 5 seconds.
- Started without a file: the welcome screen ("Open a photo, video or song", Open a file, the Recent list, "Make
  FastViewer my default viewer"). Right-click a recent file: Remove from Recent / Clear recent.
- Keep running in the background (Settings > Speed, on by default): closing the last window keeps FastViewer waiting by
  the clock, so the next file opens at once. Double-click the tray icon for a window, right-click it to quit.

## The viewer screen and bars

- Every look has its own bars, built from lists (`viewer_bars.rs`). Halo: floating islands (file buttons top left,
  file name top middle, window buttons top right, a photo bar or video bar at the bottom); Ink: a top bar and a disc
  plus capsule at the bottom; Photos, Clean and Midnight: 1.x's top bar with labels and a bottom bar across the
  window; Neutral: a top bar and a floating bottom bar. Side arrows for previous / next in every look.
- Buttons step aside in narrow windows and show under "Hidden to make room" in the "..." menu. The mini player button never does (27 Dec 2026): the file name shortens first, then words on buttons, then other buttons go. Not in "All files", and gone when switched off in Settings; every look has it, Neutral too.
- Controls fade after you stop moving the mouse (Settings > Viewing > Hide controls after: 1.5, 2.5 (default) or 5
  seconds, or Never) and when the pointer leaves the window. The mouse pointer goes with them, over photos and in the
  slideshow too. A shake of 2 pixels or less counts as lying still.
- Dragging the picture (at Fit) or the video moves the window; in full screen it doesn't. Dragging the TOP BAR in full screen
  takes the window out of it, at its normal size, under the mouse (not while cropping, trimming or in the editor). Holding still is 2x speed.
- File info pane (I): name, folder, type, size, dimensions, modified, created, position in the folder; for videos and
  songs also length, frame rate ("about 59 fps (up to 60)" for uneven phone videos) and video format. Take hold of it
  anywhere and slide it out to the right: it follows the hand; let go half-way or further it closes, before that it
  slides back. It has no other place. A click on a value copies it, on the folder shows the file in Explorer (the whole path is its tip).
- Show tips when pointing at a button (name and the key you set; the next button's tip comes at once; Settings > Buttons). Menus taller than the window scroll and show a
  small arrow at the cut edge. Greyed menu rows can say why when pointed at.
- Messages (toasts) and cards at the top: done / error / progress with Cancel / Resume / update; they keep clear of
  the All files search box.
- **Bar editor.** Settings > Buttons > "Buttons on the bars": choose and order each bar's buttons, switch a whole bar
  off, presets All buttons / Essentials / Minimal. "Arrange the bars" opens the edit mode over the live picture:
  drag a bar anywhere (it snaps to guides), drag buttons in or out, right-click for more, undo / redo, "Reset all bars". A button taken off a bar keeps working on its key and in "..." under Hidden buttons. Kept per kind
  of look, not in look files.
- Taskbar thumbnail buttons: Previous, Play / Pause (videos and songs), Next. The taskbar and Alt+Tab previews show
  the video as it plays (video and controls are one surface).

## Menus

- Top "..." menu: Save as, Copy, Copy file path, Show in folder, Delete, Convert to JPG / PNG, Set as desktop
  background, Rotate right, Rotate left, Save rotation to file, Crop, Mini player, Keep on top, Slideshow, Shuffle,
  All files in folder, File info, New window; Settings always last.
- Video "..." menu: Repeat, Same pitch at any speed, Play the next file at the end, Start over, Copy frame, Save
  frame, Previous frame, Next frame, Loop from here (A), Loop until here (B), Sound (clips with several tracks), Change
  cover (music), Subtitles and captions, Trim, Crop, Make compatible copy, Make smoother.
- Right-click menu: short, with what is used most first. A video or song: Play / Pause, Full screen, Copy frame; Repeat,
  Subtitles, Trim, Crop; then Video (or Song), File and View as side menus, and Settings. A photo: Full screen, Copy;
  Rotate right, Crop, Delete; File, View, Settings. Everything else of both "..." menus is in the side menus; it is never
  taller than a normal window.
- Settings > Buttons > The "..." menus: switch items off and change their order (the right-click menu follows). The
  menus are kept in 1.x's own settings lines, so 1.x and 2.0 show the same choice.

## Photos

- Zoom: Ctrl + mouse wheel, + / - (both stop at 100% on the way), the zoom slider and percentage (Fit, 100%, 200%, 400%), Fit (0), Actual size;
  from Fit up to 20x Fit or 8 screen pixels per photo pixel, whichever is more. Drag to pan. "Show small photos at
  actual size" (Settings > Viewing).
- Rotate right (Ctrl+R) / left (Ctrl+Shift+R); the top bar's Rotate turns the way chosen in Settings > Viewing ("The
  rotate button turns"), a right-click on it the other way. Turns are remembered (rotations.txt, shared with 1.x).
- Save rotation to file (menu; offered for JPEG photos and MP4 / MOV videos) and Settings > Viewing > "Also save
  rotation to the file": JPEG gets the lossless orientation tag (or is saved again at quality 95 when the tag can't be used;
  the original then goes to the Recycle Bin; a photo another program is reading only has its turn remembered, never coded again); a TIFF keeps its
  date, camera, author and dots per inch; a file with several pages or a moving picture only has its turn remembered;
  MP4 / M4V / MOV / 3GP / 3G2 get the turn written into their track headers in a checked copy.
- Convert to JPG / PNG: a copy next to the original. Set as desktop background. Copy (Ctrl+C) puts the file on the
  clipboard for File Explorer or a chat; Copy file path; Save as (Ctrl+S: copied beside the target first, so a file with
  that name stays whole until the copy is done; a card with Cancel shows when it takes a moment); Show in folder; Open with.
- Delete (Delete key) asks first (Settings > Viewing > Ask before deleting) and moves the file to the Recycle Bin. The
  message after it has **Undo**, which brings the file back from the Recycle Bin into its place. A playing video is
  paused while the question is open and plays on after No. Where there is no Recycle Bin (USB sticks, network folders, a
  bin that is switched off) it always asks "Delete for good?", also with asking off, and there is no Undo. Holding the key
  deletes one file.

## Videos

- FastViewer's own player: Media Foundation decodes on the graphics card (a video device separate from the window's,
  so a video driver problem can't take the window down), one present thread shows each picture for the screen refresh
  it belongs to. The picture follows the sound that is actually heard, so pause, speed changes, holds and loops never
  move picture and sound apart. Repeat loops without a gap.
- Video bar: play / pause (the icon changes with a short animation), skip back / forward (Settings > Videos and songs:
  5, 10, 15, 30 or 60 seconds; default 10 back, 30 forward; J / L), mute and volume, time, the time bar with scrubbing,
  length, Repeat, the subtitles (CC) button when the file has subtitles, the Sound tracks button for clips with
  several tracks, the speed chip, the video "..." menu and Full screen. Compact on purpose; from a window 1300
  wide (and in full screen) it grows, to 1120 at most. Pointing at the time bar thickens it and shows the time there,
  and after a moment a small picture of that place (made while you point, kept only for the open video; crossing the
  bar makes none, and while the bar is held the video itself follows). Chapters inside an MP4 or MKV cut the bar in
  parts, and their name stands behind the time. A click on the
  length shows the time left (kept: `timeLeft`). Quick skips add up ("+90"). Esc while dragging the time bar goes back;
  "Undo the last jump" (Settings > Keyboard, no key at first) does it afterwards. With the big play button in the
  middle, the bar's own is a quiet one.
- Media keys, headset buttons and Windows' media popup (`media_popup.rs`): play, pause, next, previous for the video or
  song, with a song's title, artist and cover. Only from the first time something plays until a photo or nothing is
  open; a video that never started leaves the keys to the music app.
- The screen stays on while a video plays (songs only keep the PC awake); paused it may sleep.
- The sound device that was playing goes away (headphones out): the video pauses and says so.
- A press never starts or stops the video by itself: a drag or a double-click leaves it playing.
- Speed 0.25x to 5x (0.25, 0.5, 0.75, 1, 1.25, 1.5, 1.75, 2, 2.5, 3, 4, 5): the speed chip on the video bar opens a
  slider, its number goes back to 1x; the wheel over the chip steps the speed. The speed carries on to the next file.
  Same pitch at any speed (on by default; off = faster is higher, like a tape).
- Hold the left mouse button on a playing video or song: 2x while held, with a "2x" pill; let go for the speed you
  had (Settings > Mouse > Click a video).
- Frame steps (, and .), Shift+Left / Shift+Right 5 seconds, A-B loop ([ ] and \), Start over, Copy frame
  (Ctrl+Shift+C; a message says so) and Save frame (a PNG next to the video at once).
- Continue where you left off: videos over a minute and songs over ten minutes, with a small "Resumed at ..." card and
  Start over (positions.txt, shared with 1.x).
- Settings > Videos and songs: Play videos and songs automatically, Repeat, Same pitch, Continue where you left off, Even
  out volume, Volume button in the mini player, Play button in the middle (Show / Only when paused / Hide), Dim video
  while controls are showing, Hide controls on a paused video too, When a video ends (Stop / Play the next file),
  skip lengths, subtitles and the add-ons.
- Playback stats (Ctrl+Shift+P): frames shown, skipped and late.
- A video that gets stuck (Windows' decoder stops answering) is reopened at the same second by itself.
- Make compatible copy: an H.264 / AAC MP4 copy for players and apps that can't play the original.
- Make a playable copy: a video or song whose AAC sound lost its short description (some downloaders leave it out)
  can't be played by Windows; the card says why and makes a fixed copy next to it, picture and sound copied as they
  are, the original untouched.

## Sound

- Own sound output through WASAPI (48 kHz), volume 0 to 200% (Up / Down: 5% a step; the wheel over the speaker or the
  slider), through a peak limiter; mute (M).
- Even out volume (on by default): each file's loudness is measured (ITU BS.1770) from the sound being played and it
  plays turned to a common level, so quiet and loud files sound about equally loud; the volume works on top of it.
  Measurements are kept in 1.x's loudness.txt, so neither version measures a file twice.
- Clips with several sound tracks (Medal: a ready mix, the game and the microphone) are recognised by listening; you
  hear the right mix, and the Sound tracks button next to the speaker picks which tracks you hear.

## Subtitles and captions

- A .srt or .vtt with the video's name in its folder is used by itself (also name.<language>.srt; .srt before .vtt),
  read in more text encodings than 1.x. Text subtitles inside an MKV or MP4 (srt, ass / ssa without its styling, mov_text,
  WebVTT) are read too, without ffmpeg (`inside.rs` in the captions library): the language of the app or the last one picked first
  (`subLang`), all tracks in the Subtitles menu; a file next to the video goes first. The CC button and S switch them on and off; video "..." > Subtitles and
  captions > Choose subtitles... picks any other file, or drop one on the video. Subtitle size: Small / Medium / Large. Subtitles move aside for
  the File info pane and rise above the Resume card. They go up for the controls only when they would touch one of them,
  and then stay up until the controls go; the same in full screen, the mini player and windows of every size.
- While watching: Ctrl+Left / Ctrl+Right go to the previous / next subtitle line, Z and Shift+Z show the subtitles 0.1 s
  earlier or later (also Earlier and Later in the Subtitles menu, which stays open; remembered per file in
  subtitle-timing.txt; the subtitle editor opens with the moved times). Drag the subtitles up or down (`subPlace`, for
  every video; they stop at the ends and stay where let go, at the very bottom = their own place). A word's card opens when the button is let go, since a press can be
  a drag.
- Make captions automatically (video or song): Whisper (a one-time 190 MB download) writes them on this PC, nothing is
  uploaded. Better quality captions: the larger Whisper model (547 MB). Faster captions (Parakeet, 758 MB): about 6
  times faster than the large Whisper model, for 25 European languages, on the processor. Caption engine: Automatic
  (Parakeet for the languages it knows, Whisper for the others) / Parakeet / Whisper. Language spoken in your videos:
  Detect automatically, or a language. Captions are tidied (repeated blocks, sound labels, reading time) and kept in
  %LOCALAPPDATA%\FastViewer\Captions under 1.x's names, so both versions find them. Make captions again; Save
  captions as a file.
- Translate to English (Hy-MT2 run by llama.cpp, about 1.2 GB once): line by line, starting at the line you're
  watching, the English under the original. Show original / Show English; Subtitles in two languages (Settings);
  Save English as a file.
- Subtitle editor (Ctrl+E, or Edit subtitles... / Write subtitles...): click a line to go there, edit its text, start
  and end earlier or later by 0.1 s (Shift: 0.5 s), Now, Shift all, Add line here, Merge with next, Delete. Save as...
  makes a new .srt; Save over the original asks first. A save never writes over a video or picture. While captions are still being made for
  the video, the editor opens when they are done.
- Burned-in captions: Save a copy with subtitles..., and "Burn in subtitles" in Send to Discord (when the video has
  subtitles): the text is drawn into the pictures.

## Learning words and practice (Russian and English)

- Pointing at the subtitles pauses the video and makes every word clickable; moving away plays on. A click opens a card:
  base form with stress, meaning, grammar in this line, other forms, examples (the dictionary: `dict.db`, a one-time
  50 MB download), the whole line translated (the other subtitle line, this PC, or Yandex with the user's own key).
- Save keeps the word with its line and moment (`words.jsonl`, one format with 1.34); saved words are underlined in the
  subtitles. My words (W): watch the moment again, take out with Undo, export for Anki.
- **Practice** (button in My words; `viewer_practice.rs`, lib `..\FastViewer2-practice\practice`): Russian words only. The
  word's scene plays, then: what does it mean? Think and look (Space), or pick from four (P); later the word is missing
  from its line and is filled in. Up to 10 words a time, the due ones first; when each returns follows FSRS-6. Answers
  go into `practice.jsonl` at once, one line each. No reminders, no counters of days.

## Editor: trim, crop, Save clip, Replace original, Send to Discord, GIF

- One job at a time, on the engine's own thread; a card at the top shows the step, a filling line and Cancel, and the
  window keeps switching instantly meanwhile. Save windows open in the folder of the file being watched.
- **Trim** (Ctrl+T or video "..." > Trim; videos): the video bar becomes a filmstrip with a handle at each end; the
  video shows the frame under a dragged handle. Hold a handle still and the strip zooms in to single frames. Left /
  Right move a handle one frame (Shift: one second), [ and ] put a handle at the current moment, Tab picks the other
  handle, Space plays the selection, Enter saves, Esc cancels. Buttons: Play selection, Sound (clips with several
  tracks: each track's volume), Make GIF, Cancel, Replace original, Save clip, and More ways to save.
- **Save clip** keeps quality: the pictures from the first key frame on are copied untouched, only the few before it
  are encoded anew (H.264 and HEVC; HEVC stays HEVC), and the sound is copied to the exact sample. More ways to save:
  Smaller file, Compatible copy of the selection, Save without sound, Replace original without sound. Watching at another
  speed: "Keep speed" saves the clip at that speed, sound included.
- **Replace original** (shown once the selection changed; MP4 and MOV): asks first, saves and checks the clip, then the
  original goes to the Recycle Bin and the clip takes its exact name and dates (also the "Media created" date inside the
  file), so it keeps its place in a folder sorted by date or name; every sound track and the subtitles inside the
  file stay (chapters and data tracks don't). If anything goes
  wrong the original stays as it was. Refused, with the reason, for read-only files, network folders and drives
  without a Recycle Bin.
- **Send to Discord**: 20 MB (without Nitro), 50 MB (Nitro Basic), 500 MB (Nitro): a copy that fits, copied so Ctrl+V
  pastes it into a chat. In the trim bar (More) for the selected part, and in the video "..." and right-click menus for
  the whole video. A file that already fits and plays in Discord is copied as it is. In the menus a size that the video
  is too long for (under 360 lines or too few bits to look good) is dim: "Too long for 20 MB. Trim a part first."
- **Make GIF**: 320, 480 or 640 pixels, at most a minute long.
- **Crop** (C or "..." > Crop; photos and videos): a frame over the picture, the rest dimmed; drag corners, sides or
  the inside; Shape: Any shape, Original, Square, 16:9, 9:16, 4:3, 3:4; Reset. Save a copy (Enter) makes a new file;
  Save crops the file itself and moves the original to the Recycle Bin. 16-bit pictures keep their 16 bits.
- Encoding uses the graphics card's H.264 encoder (NVENC / AMF / Quick Sync through Media Foundation) with Microsoft's
  software encoder as the fallback.
- **Change cover** (MP3): right-click the song or video "..." > Change cover...: the picture becomes a JPEG of at most
  1000 px in the ID3 tag, every other tag frame kept; the song keeps playing with the new cover.
- **Make smoother** (video "..." > Make smoother, 2x or 4x the frames): RIFE on the graphics card makes a smoother copy
  next to the original; HDR videos are turned into normal colours first. One-time download (Smooth add-on, about 47 MB;
  1.x uses the same copy).

## All files (grid) and thumbnail strip

- G (or the grid button): every file of the folder as thumbnails from Windows' own thumbnail cache, drawn as one
  control that only handles the tiles on screen, so a folder of thousands opens as fast as one of ten. Search by name
  (Ctrl+F), Sort (Folder order, Name, Newest, Oldest, Largest, Smallest, Longest, Shortest), Names, Thumbnail size
  (Small / Medium / Large, Ctrl + mouse wheel), length badges on videos. Click or arrows + Enter opens, Esc goes back;
  a video that was playing plays on.
- Thumbnail strip (Settings > Viewing): small pictures of the files before and after this one, above the controls;
  click one to jump to it. They load after you stop switching, so switching stays as fast.

## Full screen, mini player, slideshow, keep on top

- Full screen: F or F11, or double-click the picture (Settings > Mouse > Double-click the picture). The bars float and
  fade; only Close in the corner. Esc leaves. The button, its tip and the menus then say Exit full screen, with the
  arrows pointing inwards.
  The Info pane opens, closes and slides away there too. Beside the picture it is solid, also in a see-through look. The change is one step on the screen (window.rs `Unseen`).
- Mini player (Ctrl+M or the Mini player button): the same window, small, always on top, shaped like the picture.
  Drag to move, drag the edges to resize, double-click or Esc to go back. It
  stays exactly where it is let go. Its place and size are remembered. Settings
  > Videos and songs > Volume button in the mini player adds a speaker.
  On Windows 10 its window is a square with the picture in it, so a file of another shape changes picture and shape in the same frame. On
  Windows 11 (build 22000 and newer, `util::win11`) the window is exactly the picture and takes a new shape about 0.2 s after switching stops,
  because Windows 11 draws its border and shadow around the whole window (2.0.1).
- No Windows 11 border or rounded corners in full screen and the mini player (window.rs `bare`; 2.0.1). The normal window has both.
- Slideshow (F5; waits while a menu, a crop or a trim is open): goes full screen, every 2, 4 (default) or 8 seconds (Settings > Viewing > Slideshow speed); videos
  play to their end; Esc stops it. While the window is minimized it waits: no step to the next file (a playing video goes on to its end); back again,
  the same file gets its full time (1.x goes on). A window that is only behind another one goes on.
- Keep on top: "..." menu or Settings > Viewing.
- Several screens (`screens.rs`): the window and the mini player keep their size (in DIPs) and stay sharp on a screen with
  another scaling; full screen fills the screen the window is on; FastViewer opens on the screen where it was closed; when that
  screen is switched off, the window, full screen or mini player comes to the nearest one.

## Looks

- Built-in looks: **Halo** (FastViewer's own: dark floating islands and a glowing main button; the look new users get),
  **Ink** (bold and solid, big type, a corner counter and a position line), **Liquid Glass** (light frosted glass
  floating over the picture, springy motion), **Neutral** (plain Windows 11 in greys), and 1.x's **Photos**, **Clean**
  and **Midnight**, rebuilt from 1.x's own colours. Every look is one set of tokens (`theme.rs`, `looks.rs`): colours by
  part (1.x's 58 part names and a few new ones), font, corners, icons, motion.
- Settings > Appearance: Look (every look shown on your own picture), Dark or light (Like Windows / Dark / Light),
  Language, Glow around the main button (Halo), **Glass** (one slider from fully clear to fully frosted: how blurred the
  picture is behind the bars, menus and Settings; the bars show it live while dragging), Dark shade behind the controls (Ink and a look made from
  it: off = no shade at all on photos, videos and the mini player, and a stronger soft shadow on the icons and text),
  Time and photo counter and
  Position line at the bottom (Ink), Animations (Auto follows Windows / Full / Reduced / Off), Fade in new windows.
- Settings is see-through in every look: the current picture stays behind it (solid when Windows' transparency
  effects are off). In Halo it is a panel as wide as its content, in the middle.
- **Custom look** (Settings > Custom look): start from any look and change its colors (dark and light separately, by
  group or every part that the look draws; Bars colors the floating bars and the File info pane too, with a highlight of what each changes, a color picker with an eyedropper, ready palettes),
  font, page title weight, corner roundness, floating or edge bars, see-through window, icons (Windows' or line
  icons), motion style (Smooth, Subtle, Springy, Calm, Snappy) and animation speed. Every change shows at once, with
  undo / redo. A readability warning appears under 4.5:1. Export saves a small .fvlook file; Import (or dropping a
  .fvlook on the window) shows a preview, then uses it with one-click Undo. Custom looks and .fvlook files are 1.x's
  format, so they carry over both ways.
- No brand logos anywhere: buttons use generic icons for what they do.

## Languages

- American English, Dutch and Russian (Settings > Appearance > Language; "Like Windows" follows Windows' display
  language). The change shows at once. Every text lives in the `fvlang` catalog with plurals, numbers, sizes and dates
  in each language's own way; Settings search finds words in the language in use and in English.

## Settings pages

Settings ("..." > Settings, Ctrl+,) has a search box over every setting (Ctrl+F), a list of pages (a drop-down in
narrow windows), and Done / Esc. A grey line stands only where the title can't say it (a limit, a surprise), with
"More" for the rest; rows that belong together share one card.

- **Appearance**: look, dark or light, language, glow, Glass, Ink's counter, line and dark shade, animations, window fade.
- **Custom look**: make your own look, import, share.
- **Buttons**: buttons on the bars (and Arrange the bars), tips, the "..." menus.
- **Viewing**: order, show, wrap, slideshow speed, hide controls after, ask before deleting, thumbnail strip, small
  photos at actual size, fade between files, keep on top, the rotate button turns, also save rotation to the file.
- **Videos and songs**: playing, sound, skips and the subtitle and add-on rows (Automatic captions, Better quality
  captions, Faster captions, Caption engine, Language spoken, English translation, Smoother video, Subtitles in two
  languages), each add-on with Download / Remove and its size.
- **Keyboard**: every action with two keys; click a box and press the new key; a key does one thing at a time; Reset
  all. Esc always goes back and can't be changed.
- **Mouse**: Mouse wheel (next or previous file / zoom; Ctrl + wheel always zooms), Back button, Forward button,
  Middle button, Double-click the picture, Click a video (Play / pause or Nothing).
- **Speed**: Load ahead, Keep running in the background, Free up memory when minimized.
- **Default app**, **Updates**, **About**: see below.

## Updates and going back to 1.33

- Settings > Updates: Check for updates automatically (at most once a day, when FastViewer starts) and Check now. The
  update card says "FastViewer X is available." with Update now, What's new and Not now. Nothing installs without a
  click.
- The updater asks github.com/real4tk/FastViewer for its releases (the API, or the releases page when the API
  refuses; "GitHub is busy" means a quiet retry later), downloads only from that repository's release downloads, and
  checks the download four ways: size, SHA-256 from GitHub, the zip's own checksums, and the exe's version resource.
  The new exe must start and answer before it takes the old one's place; it then opens on the same file. If it
  closes instead, everything is put back. A release build is offered releases only; a test build (2.0.0-beta.N) is also offered newer
  test versions.
- Coming from 1.x: 1.33 offers 2.0, checks it the same way, keeps a copy of itself in a "FastViewer 1.x" folder next to
  FastViewer.exe (with "How to go back.txt"), puts 2.0 in its place and opens it on the same file.
- **Go back to FastViewer 1.33** (Settings > Updates, shown while the "FastViewer 1.x" copy is there): the kept 1.33
  must start first; then 2.0 moves into a "FastViewer 2.0" folder, 1.33 takes FastViewer.exe's place and opens on the
  same file, and 1.33 remembers not to offer that same 2.0 again by itself. If 1.33 doesn't start, everything is put
  back. Settings stay, because both versions use the same files.
- **Two unexpected closes in a row** (crashguard.rs): every normal start leaves a marker in %LOCALAPPDATA%\FastViewer2
  that a clean end removes (also when Windows shuts down or signs out). Markers of processes that are gone count as
  unexpected closes; after two in a row, and only where a "FastViewer 1.x" copy is kept, FastViewer asks before it
  opens anything: "Go back to FastViewer 1.33?". Yes = Go back; No = try again (asked again after two more).
- **A test copy (FastViewer2.exe) and the release**: a test copy that finds a released version (no "-beta") puts it
  where 1.x's FastViewer.exe is (found by 1.x's own "Open with" registration), keeping 1.x in "FastViewer 1.x" as
  1.33 does, or as FastViewer.exe beside itself when there is no 1.x. The new FastViewer.exe then removes the test copy
  and moves its "Open with" entry to itself: one FastViewer is left.
- Each exe name has its own pipe for handing files to a running FastViewer, so a test copy that is still running
  never takes the files meant for FastViewer.exe.
- **Licences**: FastViewer.exe carries LICENSE.txt (MIT) and "Third-party licences.txt" (every library in it, the
  font, the icons and the add-ons it can download, FFmpeg among them) and writes them next to itself when they are
  missing or older, so an update that brings only the exe brings them too.

## Health log, Your stats, error report

- Health log (Settings > About > Keep a health log, on): how fast FastViewer switches, starts and plays on this PC, in
  %LOCALAPPDATA%\FastViewer2\health.txt, summed up per day and month so it stays small. It stays on the PC and is never
  sent.
- Your stats (About): files opened, time watched and listened, photos / videos / songs, switches (and how many were
  faster than a blink), streaks, busiest day and hour, clips and GIFs saved, space saved with Smaller file.
- Copy diagnostics: a short summary of how FastViewer ran this week (speed, memory, problems; no file names) for a bug
  report.
- Errors go to %LOCALAPPDATA%\FastViewer2\errors.txt (at most 30 a minute; a crash is written with where it happened).
  "FastViewer closed unexpectedly last time." is offered once. About > Error report > Copy error report copies the last
  30 days' errors with Windows, processor, graphics card and screens, the Windows user name, the PC's name and file paths
  taken out, short enough for one chat message. Nothing is sent by itself.
- About also shows the version, the look in use, the settings file, Screen (the refresh rate and how smoothly the last
  animation ran) and Credits.

## Default app

- Settings > Default app: Show FastViewer in Open with (Add / Remove: registers FastViewer for photos, videos and songs
  in Open with and Windows' Default apps, current user only, without the badge on Explorer's thumbnails), Make
  FastViewer the default (Open Default apps), and Opens with FastViewer (how many kinds of file already do).
- FastViewer.exe registers under 1.x's names, so a 1.x user's "Open with" and default choices carry on.

## Add-ons (downloaded on request)

- Nothing is downloaded until asked for (a Download button on the card or in Settings > Videos and songs). Each add-on
  comes from its makers' own release pages, every part is checked against a SHA-256 fingerprint built into FastViewer,
  and it is kept in 1.x's folder %LOCALAPPDATA%\FastViewer\<add-on>, so 1.x and 2.0 share it.
- Automatic captions: whisper.cpp + a small Whisper model (190 MB). Better quality captions: the large Whisper model
  (547 MB). Faster captions: transcribe.cpp + Parakeet TDT 0.6B v3 (758 MB). English translation: llama.cpp + Hy-MT2
  (about 1.2 GB). Smoother video: rife-ncnn-vulkan (about 47 MB; ffmpeg.exe is fetched with it so 1.x counts the add-on
  as there; 2.0 itself uses only RIFE).
- Helper programs run out of sight, at below-normal priority where asked, tied to FastViewer so they end with it.
- Credits for all of these are in Settings > About > Credits and in "Third-party licences.txt".

## Reliability

- Graphics card loss (a driver update or crash, sometimes waking from sleep): FastViewer makes
  its graphics devices and pictures again by itself, and a video plays on at the same second. It is checked again after
  sleep and when the display changes; if the card isn't back yet, it waits for it (20 seconds, then
  it draws without it and keeps trying every second).
- A stuck video (Windows' decoder stops answering) is reopened at the same second by itself.
- A video whose picture size changes half-way keeps filling its frame; sound that can't be read from some point on is
  left out and the video plays to its end; speakers plugged in later are used at once.
- A file opened at the moment FastViewer closes still opens. Recent files in a network folder that is away don't hold up
  the window.
- Settings files are written atomically and never lose lines FastViewer doesn't know (1.x's, or newer ones).
- Closing FastViewer ends every helper program it started.
- Test runs never touch the real settings, health log or error log and never contact GitHub.

## What 1.x had that 2.0 does not have yet

- The mini player being see-through for photos with see-through parts (2.0 keeps the look's background around them).
- Touch gestures (touching the screen only works like mouse clicks).
- "Save rotation to file" in the menu for PNG, BMP and TIFF (it is offered for JPEG photos and videos).
- Make smoother telling you first whether your graphics card is up to it.
- Playing a file in Windows' own player instead (1.x's "FastViewer's own video player" switch): 2.0 always uses its
  own player.
- A fallback sound output for PCs where WASAPI can't open (rare): such a PC plays without sound.
- Planned, not in 1.x either: Slovak and German.

## Known issues

- Picture subtitles (PGS, VobSub) inside an MKV aren't shown, and .ass subtitles show without their colours and places.
- Burned-in captions always stand at the bottom, also when the subtitles were dragged elsewhere.

- MPEG-2 videos (.mpg / .mpeg / DVD) need Microsoft's free MPEG-2 Video Extension; HEIC, HEVC and AVIF need Microsoft's
  extensions, as in 1.x.
- Windows "N" editions (without Media Player) need Microsoft's Media Feature Pack, or FastViewer 2.0 can't start.
- H.264 videos in full colour (4:4:4 or 4:2:2) can't be played: Windows' decoder can't, and FastViewer says so.

## Built-in test modes (for development)

- `--test <name>`: hidden, scripted tests (`vtest*.rs`): switching speed, every look's pictures, zoom, sleep / wake,
  every file type, playback, the editor, captions, menus and more. `--test ops --ops-file <file>`: a small script
  language that drives the app like a person (keys, clicks, wheel, drags, typing) and checks its state line by line.
- Test windows are cloaked (drawn, never seen, never the active window), test runs are silent (zeros to the
  speakers), use scratch settings (`--settings <file>`, `--log <file>`), never contact GitHub, and with `--sandbox` never
  touch the clipboard, Explorer, file dialogs or downloads. Visible runs (`--show --real-pointer`) use the real mouse
  and keyboard and are run as a batch.
- Every bug fix keeps a control flag (`--<name>-old`) that brings the old behaviour back, so its test can show that it
  fails without the fix. The libraries have their own `cargo test` suites.

## Where settings and files live

- %APPDATA%\FastViewer\settings.ini: 1.x's settings file, shared. 2.0 reads it in place and writes only lines changed
  in 2.0, in 1.x's format, keeping every other byte as it is.
- %APPDATA%\FastViewer\settings-2.0.ini: what 1.x can't hold (Halo and the other new looks, Glass, the bar editor's
  bars...). If 1.x changed a value since, the newer choice wins and 2.0's older one moves to settings-2.0.older.ini.
- %APPDATA%\FastViewer\positions.txt (resume places), rotations.txt (remembered turns), recent.txt (Recent list):
  1.x's files in 1.x's format.
- %APPDATA%\FastViewer\subtitle-timing.txt (2.0 only): how far each video's subtitles were moved in time.
- %LOCALAPPDATA%\FastViewer\: loudness.txt, Captions\, and the add-on folders, shared with 1.x.
- %LOCALAPPDATA%\FastViewer2\: health.txt and errors.txt (2.0 only).
- Someone who used a 2.0 test version: its %APPDATA%\FastViewer2\settings.ini is read once; settings that differ from
  1.x's are listed on a one-time card to keep or leave.
