// fvsys: command-line test tool for fvsystem. Hidden and silent: no window, no sound device.
//   fvsys check --server <port> --current <v> [--state <file>]   release check against the local test server
//   fvsys check --github --current <v>                           the same against real GitHub (reads only)
//   fvsys assoc-test --exe <scratch exe>                         register / status / Open with / repair / undo,
//                                                                made-up types and test names only
//   fvsys assoc-status --exe <exe>                               what Windows opens FastViewer's types with (reads)
//   fvsys snapshot <out.txt>                                     1.x's registration + the main types' choices (reads)
//   fvsys report-check --errors <file> --out <report.txt> --version <v>
//   fvsys sysinfo | credits | licences <Cargo.lock> <out.txt>
//   fvsys symbolize <exe> <offset> ...                           FastViewer2.exe+0x... -> function, file:line (.pdb)

use fvsystem::assoc::{self, FileTypes, Identity, Share};
use fvsystem::ffi::*;
use fvsystem::reg::Key;
use fvsystem::report::{self, ErrorLog, SysInfo};
use fvsystem::update::{Check, Source, Updater};
use fvsystem::{credits, update};
use std::ffi::c_void;
use std::path::{Path, PathBuf};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let arg = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    let flag = |name: &str| args.iter().any(|a| a == name);
    let cmd = args.get(1).map(String::as_str).unwrap_or("");
    let code = match cmd {
        "check" => check(arg("--server"), flag("--github"), &arg("--current").unwrap_or_else(|| "2.0.0".into()), arg("--state"), flag("--force-page")),
        "assoc-test" => assoc_test(Path::new(&arg("--exe").expect("--exe <scratch exe>"))),
        "assoc-status" => assoc_status(Path::new(&arg("--exe").expect("--exe"))),
        "snapshot" => {
            let s = snapshot();
            std::fs::write(args.get(2).expect("out file"), &s).unwrap();
            println!("{} lines", s.lines().count());
            0
        }
        "report-check" => report_check(&arg("--errors").expect("--errors"), &arg("--out").expect("--out"), &arg("--version").unwrap_or_else(|| "2.0.0-test".into())),
        "sysinfo" => {
            let i = SysInfo::gather();
            println!("{}\nProcessor: {}\nGraphics: {:?}\nScreens: {:?}", i.windows, i.processor, i.graphics, i.screens);
            0
        }
        "credits" => {
            println!("{}", credits::text());
            0
        }
        "licences" => {
            // fvsys licences <Cargo.lock> [<Cargo.lock> ...] <out.txt>; the out file must not be a Cargo.lock
            let out = Path::new(args.last().expect("out"));
            if args.len() < 4 || out.file_name().is_some_and(|n| n.eq_ignore_ascii_case("Cargo.lock")) {
                eprintln!("fvsys licences <Cargo.lock> [<Cargo.lock> ...] <out.txt>");
                2
            } else {
                licences(&args[2..args.len() - 1].iter().map(PathBuf::from).collect::<Vec<_>>(), out)
            }
        }
        "symbolize" => symbolize(Path::new(args.get(2).expect("exe")), &args[3..]),
        _ => {
            eprintln!("commands: check, assoc-test, assoc-status, snapshot, report-check, sysinfo, credits, licences, symbolize");
            2
        }
    };
    std::process::exit(code);
}

// ---------------------------------------------------------------- release check

fn check(server: Option<String>, github: bool, current: &str, state: Option<String>, force_page: bool) -> i32 {
    let mut up = Updater::new(current);
    up.state_file = state.map(PathBuf::from);
    if let Some(p) = server {
        up.source = Source::local_test(p.parse().expect("port"));
    } else if !github {
        eprintln!("--server <port> or --github");
        return 2;
    }
    if force_page {
        up.source.api_base = "http://127.0.0.1:1".into(); // nothing listens there: straight to the releases page
    }
    let t = std::time::Instant::now();
    match up.check(None) {
        Ok(Check::Available(r)) => {
            println!(
                "AVAILABLE {} (tag {}, pre {}, via {:?}) zip {} url {} size {:?} sha256 {} notes {} chars, {} ms",
                r.version,
                r.tag,
                r.prerelease,
                r.via,
                r.zip_name,
                r.zip_url,
                r.size,
                r.sha256.as_deref().unwrap_or("none"),
                r.notes.len(),
                t.elapsed().as_millis()
            );
            0
        }
        Ok(Check::UpToDate { current, newest, via }) => {
            println!("UPTODATE current {current} newest {:?} via {:?}, {} ms", newest.map(|v| v.short()), via, t.elapsed().as_millis());
            0
        }
        Err(e) => {
            println!("ERROR {}: {} | {}", e.kind(), e.plain(), e.detail());
            1
        }
    }
}

// ---------------------------------------------------------------- default app

fn test_types() -> FileTypes {
    FileTypes {
        photos: vec![".fv2systest-p1".into(), ".fv2systest-p2".into()],
        videos: vec![".fv2systest-v1".into()],
        music: vec![".fv2systest-m1".into()],
    }
}

struct T {
    fails: u32,
}
impl T {
    fn ok(&mut self, cond: bool, what: &str) {
        println!("{} {what}", if cond { "ok  " } else { "FAIL" });
        if !cond {
            self.fails += 1;
        }
    }
}

fn reg_get(path: &str, name: &str) -> Option<String> {
    Key::open(HKEY_CURRENT_USER, path, false).and_then(|k| k.get(name))
}

fn assoc_test(exe: &Path) -> i32 {
    let mut t = T { fails: 0 };
    let id = Identity::test(exe);
    let types = test_types();
    let before = snapshot();
    // A run that stopped halfway may have left test entries: clear them first (test names only).
    for e in types.all() {
        let _ = assoc::test_unclaim_type(&id, &e);
    }
    let _ = fvsystem::reg::delete_tree(HKEY_CURRENT_USER, r"Software\Classes\FastViewer2SysTest.Other");
    if let Some(k) = Key::open(HKEY_CURRENT_USER, r"Software\Classes\.fv2systest-p2", true) {
        let _ = k.delete_value("");
    }
    let _ = assoc::unregister(&id, &types);

    let st = assoc::status(&id, &types);
    t.ok(!st.registered && st.registered_exe.is_none(), "not registered at the start");

    let r = assoc::register(&id, &types).expect("register");
    t.ok(r.types == 4 && r.new_type_keys.len() == 4, &format!("registered 4 made-up types, {} type keys made new", r.new_type_keys.len()));
    let cmd = format!("\"{}\" \"%1\"", exe.display());
    t.ok(reg_get(&format!(r"Software\Classes\Applications\{}\shell\open\command", id.exe_key), "").as_deref() == Some(cmd.as_str()), "Open with entry: command");
    t.ok(reg_get(&format!(r"Software\Classes\Applications\{}", id.exe_key), "TypeOverlay").as_deref() == Some(""), "Open with entry: TypeOverlay \"\" (no badge)");
    t.ok(reg_get(&format!(r"Software\Classes\Applications\{}", id.exe_key), "FriendlyAppName").as_deref() == Some(id.display_name.as_str()), "Open with entry: name");
    t.ok(reg_get(&format!(r"Software\Classes\{}\shell\open\command", id.prog_id), "").as_deref() == Some(cmd.as_str()), "ProgId command");
    t.ok(Key::open(HKEY_CURRENT_USER, r"Software\Classes\.fv2systest-v1\OpenWithProgids", false).is_some_and(|k| k.has_value(&id.prog_id)), "OpenWithProgids value");
    t.ok(reg_get(&format!(r"Software\{}\Capabilities\FileAssociations", id.reg_name), ".fv2systest-m1").as_deref() == Some(id.prog_id.as_str()), "Capabilities FileAssociations");
    t.ok(reg_get(r"Software\RegisteredApplications", &id.reg_name).as_deref() == Some(format!(r"Software\{}\Capabilities", id.reg_name).as_str()), "RegisteredApplications value");

    let st = assoc::status(&id, &types);
    t.ok(st.registered && st.points_here, "status: registered, points at this exe");
    // A type with no other app at all: Windows opens it with the only app registered for it (so made-up types are
    // "ours" at once; real types keep the user's choice: see the snapshot check at the end).
    t.ok(st.photos == Share::All && !st.is_default_viewer, &format!("status: made-up types have only this app: photos {:?}; jpg/png/mp4 not ours", st.photos));

    // Windows' own Open with list (the same list Explorer shows).
    let handlers = open_with_list(".fv2systest-v1");
    let listed = handlers.iter().any(|(path, name)| assoc::same_file(Path::new(path), exe) || name == &id.display_name);
    t.ok(listed, &format!("Windows lists it under Open with for .fv2systest-v1 ({} handlers: {:?})", handlers.len(), handlers.iter().map(|h| &h.1).collect::<Vec<_>>()));

    // Another app (Notepad, under a test name) for one made-up type: status says "1 of 2".
    let other = r"Software\Classes\FastViewer2SysTest.Other";
    Key::create(HKEY_CURRENT_USER, &format!(r"{other}\shell\open\command")).unwrap().0.set("", "\"C:\\Windows\\notepad.exe\" \"%1\"").unwrap();
    Key::create(HKEY_CURRENT_USER, r"Software\Classes\.fv2systest-p2").unwrap().0.set("", "FastViewer2SysTest.Other").unwrap();
    let st = assoc::status(&id, &types);
    t.ok(st.photos == Share::Some(1, 2), &format!("one of two photo types opens with it: {:?} (.fv2systest-p2 -> {:?})", st.photos, assoc::opens_with(".fv2systest-p2")));
    Key::open(HKEY_CURRENT_USER, r"Software\Classes\.fv2systest-p2", true).unwrap().delete_value("").unwrap();
    fvsystem::reg::delete_tree(HKEY_CURRENT_USER, other).unwrap();

    // A made-up type set to it explicitly, the way a user's choice would.
    assoc::test_claim_type(&id, ".fv2systest-p1").unwrap();
    let opener = assoc::opens_with(".fv2systest-p1");
    t.ok(opener.as_ref().is_some_and(|p| assoc::same_file(p, exe)), &format!("Windows (AssocQueryString) opens .fv2systest-p1 with {:?}", opener));
    assoc::test_claim_type(&id, ".fv2systest-p2").unwrap();
    t.ok(assoc::status(&id, &types).photos == Share::All, "both photo types: All");
    t.ok(assoc::test_claim_type(&id, ".jpg").is_err(), "test_claim_type refuses a real type (.jpg)");

    // The exe moved: repair points the registration at the new place.
    let gone = exe.with_file_name("moved-away").join(exe.file_name().unwrap());
    let fake_cmd = format!("\"{}\" \"%1\"", gone.display());
    Key::open(HKEY_CURRENT_USER, &format!(r"Software\Classes\{}\shell\open\command", id.prog_id), true).unwrap().set("", &fake_cmd).unwrap();
    Key::open(HKEY_CURRENT_USER, &format!(r"Software\Classes\Applications\{}", id.exe_key), true).unwrap().delete_value("TypeOverlay").unwrap();
    let st = assoc::status(&id, &types);
    t.ok(!st.points_here, "after a pretend move: registration names the old place");
    let changed = assoc::repair(&id, &types).unwrap();
    let st = assoc::status(&id, &types);
    t.ok(st.points_here && reg_get(&format!(r"Software\Classes\Applications\{}", id.exe_key), "TypeOverlay").is_some(), &format!("repair: {:?}", changed));
    t.ok(assoc::repair(&id, &types).unwrap().is_empty(), "repair again: nothing to do");

    // Undo.
    for e in types.all() {
        assoc::test_unclaim_type(&id, &e).unwrap();
    }
    let u = assoc::unregister(&id, &types).unwrap();
    println!("     removed: {}", u.removed.join(" | "));
    println!("     message: {}", u.plain(&id.display_name));
    let st = assoc::status(&id, &types);
    t.ok(!st.registered && st.registered_exe.is_none(), "after undo: not registered");
    let left: Vec<String> = types.all().into_iter().filter(|e| Key::exists(HKEY_CURRENT_USER, &format!(r"Software\Classes\{e}"))).collect();
    t.ok(left.is_empty(), &format!("after undo: made-up type keys gone {:?}", left));
    let fe: Vec<String> = types.all().into_iter().filter(|e| Key::exists(HKEY_CURRENT_USER, &format!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\{e}"))).collect();
    t.ok(fe.is_empty(), &format!("after undo: Explorer's cache keys for the made-up types gone {:?}", fe));
    for p in [
        format!(r"Software\Classes\Applications\{}", id.exe_key),
        format!(r"Software\Classes\{}", id.prog_id),
        format!(r"Software\{}", id.reg_name),
    ] {
        t.ok(!Key::exists(HKEY_CURRENT_USER, &p), &format!("after undo: {p} gone"));
    }
    t.ok(reg_get(r"Software\RegisteredApplications", &id.reg_name).is_none(), "after undo: RegisteredApplications value gone");
    t.ok(!open_with_list(".fv2systest-v1").iter().any(|(_, n)| n == &id.display_name), "after undo: not in Windows' Open with list");
    // Asking Windows about a type makes it keep an empty FileExts key for it: remove the made-up ones' again.
    for e in types.all() {
        let fe = format!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\{e}");
        for sub in ["OpenWithProgids", "OpenWithList"] {
            fvsystem::reg::delete_if_empty(HKEY_CURRENT_USER, &format!(r"{fe}\{sub}"));
        }
        fvsystem::reg::delete_if_empty(HKEY_CURRENT_USER, &fe);
    }
    let fe: Vec<String> = types.all().into_iter().filter(|e| Key::exists(HKEY_CURRENT_USER, &format!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\{e}"))).collect();
    t.ok(fe.is_empty(), &format!("at the end: no test keys left in Explorer's cache {:?}", fe));
    let after = snapshot();
    t.ok(before == after, "1.x's registration and the main types' choices exactly as before");
    if before != after {
        for (a, b) in before.lines().zip(after.lines()) {
            if a != b {
                println!("     before: {a}\n     after:  {b}");
            }
        }
    }
    println!("{}", if t.fails == 0 { "ASSOC PASS".to_string() } else { format!("ASSOC FAIL ({})", t.fails) });
    if t.fails == 0 { 0 } else { 1 }
}

fn share(s: Share) -> String {
    match s {
        Share::All => "all".into(),
        Share::None => "none".into(),
        Share::Some(a, b) => format!("{a} of {b}"),
    }
}

fn assoc_status(exe: &Path) -> i32 {
    let id = Identity::for_exe(exe);
    let st = assoc::status(&id, &FileTypes::fastviewer());
    println!("identity {} / {} / {}", id.display_name, id.prog_id, id.reg_name);
    println!("registered {} ({:?}), points here {}", st.registered, st.registered_exe, st.points_here);
    println!("photos {}, videos {}, music {}, default viewer (jpg+png+mp4) {}", share(st.photos), share(st.videos), share(st.music), st.is_default_viewer);
    for (e, p) in &st.per_type {
        println!("  {e:7} {}", p.as_ref().map(|p| p.display().to_string()).unwrap_or_else(|| "-".into()));
    }
    println!("Default apps link: {}\nhint: {}", assoc::default_apps_link(&id), assoc::default_apps_hint(&id));
    0
}

/// 1.x's registration and the user's choices for the main types, as text (read only), to compare before/after tests.
fn snapshot() -> String {
    let mut out = String::new();
    for p in [
        r"Software\Classes\Applications\FastViewer.exe",
        r"Software\Classes\FastViewer.File",
        r"Software\FastViewer",
        r"Software\Classes\Applications\FastViewer2.exe",
        r"Software\Classes\FastViewer2.File",
        r"Software\FastViewer2",
    ] {
        dump(p, &mut out, 0);
    }
    if let Some(k) = Key::open(HKEY_CURRENT_USER, r"Software\RegisteredApplications", false) {
        let mut names = k.value_names();
        names.sort();
        for n in names {
            out += &format!("RegisteredApplications\\{n} = {}\n", k.get(&n).unwrap_or_default());
        }
    }
    for e in FileTypes::fastviewer().all() {
        for sub in ["OpenWithProgids", "OpenWithList"] {
            let p = format!(r"Software\Classes\{e}\{sub}");
            if let Some(k) = Key::open(HKEY_CURRENT_USER, &p, false) {
                let mut v = k.value_names();
                v.sort();
                let mut s = k.subkey_names();
                s.sort();
                out += &format!("{p}: values {v:?} keys {s:?}\n");
            }
        }
        out += &format!("{e} UserChoice {:?} opens with {:?}\n", assoc::user_choice(&e), assoc::opens_with(&e));
    }
    out
}

fn dump(path: &str, out: &mut String, depth: usize) {
    let Some(k) = Key::open(HKEY_CURRENT_USER, path, false) else {
        if depth == 0 {
            *out += &format!("{path}: (none)\n");
        }
        return;
    };
    let mut v = k.value_names();
    v.sort();
    *out += &format!("{path}\n");
    for n in v {
        *out += &format!("  {} = {}\n", if n.is_empty() { "(default)" } else { &n }, k.get(&n).unwrap_or_default());
    }
    let mut s = k.subkey_names();
    s.sort();
    for sub in s {
        dump(&format!(r"{path}\{sub}"), out, depth + 1);
    }
}

// Windows' "Open with" handlers for a type (SHAssocEnumHandlers): (exe path, shown name).
#[link(name = "shell32")]
unsafe extern "system" {
    fn SHAssocEnumHandlers(ext: PCWSTR, filter: i32, out: *mut *mut c_void) -> i32;
}
#[link(name = "ole32")]
unsafe extern "system" {
    fn CoInitializeEx(r: *mut c_void, coinit: u32) -> i32;
    fn CoTaskMemFree(p: *mut c_void);
}
#[repr(C)]
struct EnumVtbl {
    qi: usize,
    add_ref: usize,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
    next: unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void, *mut u32) -> i32,
}
#[repr(C)]
struct HandlerVtbl {
    qi: usize,
    add_ref: usize,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
    get_name: unsafe extern "system" fn(*mut c_void, *mut PWSTR) -> i32,
    get_ui_name: unsafe extern "system" fn(*mut c_void, *mut PWSTR) -> i32,
}

fn open_with_list(ext: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    unsafe {
        CoInitializeEx(std::ptr::null_mut(), 0x2); // apartment
        let e = wide(ext);
        let mut en: *mut c_void = std::ptr::null_mut();
        if SHAssocEnumHandlers(e.as_ptr(), 0 /* ASSOC_FILTER_NONE */, &mut en) != 0 || en.is_null() {
            return out;
        }
        let ev = &**(en as *mut *const EnumVtbl);
        loop {
            let mut h: *mut c_void = std::ptr::null_mut();
            let mut got = 0u32;
            if (ev.next)(en, 1, &mut h, &mut got) != 0 || got == 0 || h.is_null() {
                break;
            }
            let hv = &**(h as *mut *const HandlerVtbl);
            let take = |f: unsafe extern "system" fn(*mut c_void, *mut PWSTR) -> i32| {
                let mut p: PWSTR = std::ptr::null_mut();
                if f(h, &mut p) == 0 && !p.is_null() {
                    let mut n = 0;
                    while *p.add(n) != 0 {
                        n += 1;
                    }
                    let s = String::from_utf16_lossy(std::slice::from_raw_parts(p, n));
                    CoTaskMemFree(p as *mut c_void);
                    s
                } else {
                    String::new()
                }
            };
            out.push((take(hv.get_name), take(hv.get_ui_name)));
            (hv.release)(h);
        }
        (ev.release)(en);
    }
    out
}

// ---------------------------------------------------------------- error report

fn report_check(errors: &str, out: &str, version: &str) -> i32 {
    let mut t = T { fails: 0 };
    let log = ErrorLog::at(PathBuf::from(errors), version);
    let entries = log.read();
    println!("     {} entries in the log ({} closed)", entries.len(), entries.iter().filter(|e| e.closed).count());
    let r = log.report(&SysInfo::gather());
    std::fs::write(out, &r).unwrap();
    let (user, pc) = fvsystem::util::user_and_pc();
    let profile = std::env::var("USERPROFILE").unwrap_or_default();
    let mut leaks = Vec::new();
    for bad in [user.as_str(), pc.as_str(), profile.as_str(), "C:\\", "holiday", "secret", "Bob Smith"] {
        if !bad.is_empty() && r.to_lowercase().contains(&bad.to_lowercase()) {
            leaks.push(bad.to_string());
        }
    }
    t.ok(leaks.is_empty(), &format!("no user name, PC name or outside path in the report (leaks: {leaks:?})"));
    t.ok(r.chars().count() <= report::MOST_CHARS, &format!("fits one Discord message: {} characters", r.chars().count()));
    t.ok(r.contains(&format!("FastViewer {version}")) && r.contains("Windows"), "names the version and Windows");
    t.ok(r.starts_with("```") && r.ends_with("```"), "inside ``` for Discord");
    println!("     summary: {}", log.summary());
    let first = log.closed_last_time();
    let second = log.closed_last_time();
    t.ok(second.is_none(), &format!("'closed unexpectedly last time': first {}, second {}", first.is_some(), second.is_some()));
    println!("{}", if t.fails == 0 { "REPORT PASS".to_string() } else { format!("REPORT FAIL ({})", t.fails) });
    if t.fails == 0 { 0 } else { 1 }
}

// ---------------------------------------------------------------- licences file for the release zip

fn licences(locks: &[PathBuf], out: &Path) -> i32 {
    // Crates that only run while building (macros) never end up in the exe.
    const BUILD_ONLY: &[&str] = &["proc-macro2", "quote", "syn", "unicode-ident", "windows-implement", "windows-interface"];
    let text: String = locks.iter().map(|l| std::fs::read_to_string(l).expect("Cargo.lock")).collect::<Vec<_>>().join("\n");
    let mut pkgs: Vec<(String, String)> = Vec::new();
    let mut name = None;
    for l in text.lines() {
        if let Some(n) = l.strip_prefix("name = ") {
            name = Some(n.trim_matches('"').to_string());
        } else if let (Some(v), Some(n)) = (l.strip_prefix("version = "), name.take()) {
            pkgs.push((n, v.trim_matches('"').to_string()));
        } else if l.starts_with("source = \"registry") {
            // (packages from the registry: keep; local crates are FastViewer's own, removed below)
        }
    }
    let home = std::env::var("USERPROFILE").unwrap_or_default();
    let src_root = Path::new(&home).join(".cargo").join("registry").join("src");
    let roots: Vec<PathBuf> = std::fs::read_dir(&src_root).map(|r| r.flatten().map(|e| e.path()).collect()).unwrap_or_default();
    let mut doc = String::from("Third-party licences\r\n\r\nFastViewer is MIT licensed (github.com/real4tk/FastViewer). It contains these libraries, under these licences:\r\n");
    let mut missing = Vec::new();
    let mut seen: Vec<(String, String)> = Vec::new();
    let mut count = 0;
    pkgs.sort();
    pkgs.dedup();
    for (n, v) in &pkgs {
        if BUILD_ONLY.contains(&n.as_str()) {
            continue;
        }
        let Some(dir) = roots.iter().map(|r| r.join(format!("{n}-{v}"))).find(|d| d.is_dir()) else {
            continue; // not from the registry: FastViewer's own crates
        };
        let mut files: Vec<PathBuf> = std::fs::read_dir(&dir).map(|r| r.flatten().map(|e| e.path()).collect()).unwrap_or_default();
        files.retain(|f| f.file_name().map(|x| x.to_string_lossy().to_ascii_uppercase()).is_some_and(|x| x.starts_with("LICENSE") || x.starts_with("LICENCE") || x.starts_with("COPYING")));
        files.sort();
        let licence = std::fs::read_to_string(dir.join("Cargo.toml")).ok().and_then(|t| t.lines().find(|l| l.starts_with("license =")).map(|l| l[9..].trim().trim_matches('"').to_string())).unwrap_or_default();
        doc += &format!("\r\n==================================================================\r\n{n} {v} ({licence})\r\n==================================================================\r\n");
        if files.is_empty() {
            missing.push(format!("{n} {v}"));
            let authors = std::fs::read_to_string(dir.join("Cargo.toml")).ok().and_then(|t| t.lines().find(|l| l.starts_with("authors")).map(|l| l.to_string())).unwrap_or_default();
            doc += &format!("\r\n(The package has no licence file. Licensed {licence}; the standard MIT and Apache-2.0 texts are under the windows crate in this file. {authors})\r\n");
        }
        for f in files {
            let body = std::fs::read_to_string(&f).unwrap_or_default().replace("\r\n", "\n");
            let key: String = body.split_whitespace().collect::<Vec<_>>().join(" ");
            doc += &format!("\r\n--- {} ---\r\n", f.file_name().unwrap().to_string_lossy());
            match seen.iter().find(|(k, _)| *k == key) {
                // The same text word for word (the Apache-2.0 licence, an MIT text with the same names): once.
                Some((_, first)) => doc += &format!("(Word for word the same text as {first}'s {} in this file.)\r\n", f.file_name().unwrap().to_string_lossy()),
                None => {
                    doc += &body.replace('\n', "\r\n");
                    seen.push((key, format!("{n} {v}")));
                }
            }
        }
        count += 1;
    }
    std::fs::write(out, doc).unwrap();
    println!("{count} libraries written to {}{}", out.display(), if missing.is_empty() { String::new() } else { format!("; no licence file in: {}", missing.join(", ")) });
    0
}

// ---------------------------------------------------------------- symbolize (needs the build's .pdb beside the exe)

#[repr(C)]
struct SymbolInfoW {
    size_of_struct: u32,
    type_index: u32,
    reserved: [u64; 2],
    index: u32,
    size: u32,
    mod_base: u64,
    flags: u32,
    value: u64,
    address: u64,
    register: u32,
    scope: u32,
    tag: u32,
    name_len: u32,
    max_name_len: u32,
    name: [u16; 512],
}
#[repr(C)]
struct LineW64 {
    size_of_struct: u32,
    key: *mut c_void,
    line_number: u32,
    file_name: PWSTR,
    address: u64,
}
#[link(name = "dbghelp")]
unsafe extern "system" {
    fn SymInitializeW(process: HANDLE, path: PCWSTR, invade: BOOL) -> BOOL;
    fn SymSetOptions(o: u32) -> u32;
    fn SymLoadModuleExW(process: HANDLE, file: HANDLE, image: PCWSTR, module: PCWSTR, base: u64, size: u32, data: *const c_void, flags: u32) -> u64;
    fn SymFromAddrW(process: HANDLE, addr: u64, disp: *mut u64, info: *mut SymbolInfoW) -> BOOL;
    fn SymGetLineFromAddrW64(process: HANDLE, addr: u64, disp: *mut u32, line: *mut LineW64) -> BOOL;
}

fn symbolize(exe: &Path, offsets: &[String]) -> i32 {
    unsafe {
        let me = 1usize as HANDLE; // any unique value works as the "process" key
        SymSetOptions(0x2 | 0x10); // UNDNAME | LOAD_LINES
        let dir = wide_os(exe.parent().unwrap().as_os_str());
        SymInitializeW(me, dir.as_ptr(), 0);
        let img = wide_os(exe.as_os_str());
        let base = SymLoadModuleExW(me, std::ptr::null_mut(), img.as_ptr(), std::ptr::null(), 0x1000_0000, 0, std::ptr::null(), 0);
        if base == 0 {
            println!("couldn't load symbols for {}", exe.display());
            return 1;
        }
        for o in offsets {
            let hex = o.rsplit('+').next().unwrap_or(o).trim_start_matches("0x");
            let Ok(off) = u64::from_str_radix(hex, 16) else { continue };
            let addr = base + off;
            let mut si: SymbolInfoW = std::mem::zeroed();
            si.size_of_struct = 88; // sizeof(SYMBOL_INFOW) with its one-character name
            si.max_name_len = 511;
            let mut disp = 0u64;
            let name = if SymFromAddrW(me, addr, &mut disp, &mut si) != 0 { String::from_utf16_lossy(&si.name[..si.name_len as usize]) } else { "?".into() };
            let mut line: LineW64 = std::mem::zeroed();
            line.size_of_struct = std::mem::size_of::<LineW64>() as u32;
            let mut d32 = 0u32;
            let place = if SymGetLineFromAddrW64(me, addr, &mut d32, &mut line) != 0 {
                let mut n = 0;
                while *line.file_name.add(n) != 0 {
                    n += 1;
                }
                format!("{}:{}", String::from_utf16_lossy(std::slice::from_raw_parts(line.file_name, n)), line.line_number)
            } else {
                String::new()
            };
            println!("{o} = {name} {place}");
        }
    }
    let _ = update::REPO;
    0
}
