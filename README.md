# FastViewer 2

A fast photo, video and music viewer for Windows 10 and 11. FastViewer 2.0 is a rewrite in Rust of FastViewer 1.x
(C#/WPF): one small exe, no installer, files switch instantly.

What it does and how it is built: [FastViewer2/FEATURES.md](FastViewer2/FEATURES.md).

## Download

Get **FastViewer-2.0.0.zip** from the [2.0.0 release](https://github.com/real4tk/FastViewer/releases/tag/v2.0.0), unzip it, put
`FastViewer.exe` in a folder where it can stay, and run it. No install needed. Windows may say "Windows protected your PC" the
first time because the app isn't signed: click **More info**, then **Run anyway**. FastViewer 1.33 offers the update by itself.

The source of FastViewer 1.x is in the folder [FastViewer 1.x](FastViewer%201.x/).

## Building

Needs Windows 10 or 11 (x64), Rust (stable, edition 2024) and the Windows 10/11 SDK (its `rc.exe` puts the icon and
version into the exe; a release build stops without it).

```
cd FastViewer2\app
cargo build --release
```

The exe is `FastViewer2\app\target\release\FastViewer2.exe`. Released copies are named `FastViewer.exe`.

`tools\release.ps1` builds a release the way the published ones are made: it remakes "Third-party licences.txt",
builds, checks the exe (version resource, icon, no builder's user name inside) and makes the zip. It publishes nothing.

## Layout

| Folder | What |
|---|---|
| `FastViewer2\app` | the app (window, drawing, viewer, editor, settings) |
| `FastViewer2-engine\engine` | `fvengine`: Save clip, compatible copy, crop, GIF, saved turns (Media Foundation) |
| `FastViewer2-captions\captions` | `fvcaptions`: .srt / .vtt, automatic captions, translation, smoother video |
| `FastViewer2-system\system` | `fvsystem`: updater, default app, error report, credits |
| `FastViewer2-languages\lang` | `fvlang`: the text catalog (English, Dutch, Russian), plurals, numbers, dates |
| `FastViewer2-health\health` | `fvhealth`: the health log and stats, kept only on the PC |
| `FastViewer2-migrate\migrate` | `fvmigrate`: reads and writes FastViewer 1.x's settings files in place |
| `FastViewer2-practice\practice` | `fvpractice`: word practice: cards, when a word comes back (FSRS-6), the progress file |

The libraries sit beside `FastViewer2` because `app\Cargo.toml` refers to them by relative path.

## Tests

The app has hidden test modes (`--test <name>`, `--test ops --ops-file <script>`): windows are cloaked and sound goes
nowhere. `tools\make-test-media.ps1` makes the test media from ffmpeg's test patterns (no real photos or videos are
in this repository). Examples:

```
.\FastViewer2\tools\make-test-media.ps1
.\FastViewer2\tests\release\release-tests.ps1
```

Every fix's test has an `--...-old` switch that brings the old behaviour back; the test must fail with it.

## Licence

FastViewer is MIT licensed ([LICENSE.txt](LICENSE.txt)). The libraries it contains and the add-ons it can download
are listed with their licences in `FastViewer2\app\res\licences\Third-party licences.txt`.
