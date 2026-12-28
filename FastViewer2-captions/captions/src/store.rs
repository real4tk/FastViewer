// Where captions and English translations are kept, named exactly as 1.x names them (Captions.cs CaptionsFile,
// Translate.cs FileFor), so 2.0 finds every caption 1.x made and 1.x keeps finding them too.
//   automatic captions of a video:  <first 10 bytes of SHA1(lower(full path) | size | last write ticks UTC)>.srt
//   their English:                   the same name, .en.srt
//   English of a subtitle file:      <SHA1("subs|" + lower(full path of the .srt))>.en.srt
// SHARED with 1.x (the user's choice, 30 Nov 2026): written into 1.x's folder (%LOCALAPPDATA%\FastViewer\Captions),
// so 1.x and 2.0 see each other's captions and English. 2.0's own folder (%LOCALAPPDATA%\FastViewer2\Captions,
// where 2.0 wrote before) is still read, and `move_own_into_shared` moves what's there over (call it at start-up).
// When a name is in both folders, the newer file counts. Tests give their own folders.
use crate::subs::{self, Cue};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub struct Store {
    /// Written here.
    pub write: PathBuf,
    /// Looked for here, in order (`write` is always first).
    pub read: Vec<PathBuf>,
}

impl Default for Store {
    fn default() -> Store {
        let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
        let shared = local.join("FastViewer").join("Captions");
        Store { write: shared.clone(), read: vec![shared, local.join("FastViewer2").join("Captions")] }
    }
}

/// What `move_own_into_shared` did.
#[derive(Clone, Debug, Default)]
pub struct Moved {
    /// Files moved into the shared folder.
    pub moved: usize,
    /// Names in both folders where the shared one was newer: 2.0's older copy stays where it is (renamed
    /// "<name>.older", never read again, nothing deleted).
    pub kept_shared: usize,
    /// Names in both folders where 2.0's copy was newer: it took the place; the shared folder's older copy was
    /// moved into 2.0's folder as "<name>.older" (nothing deleted).
    pub replaced: usize,
    pub failed: Vec<String>,
}

/// Where a subtitle line list came from (1.x's cuesFrom).
#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    /// Automatic captions (made by Whisper / Parakeet).
    Auto,
    /// A subtitle file (beside the video, or chosen).
    File(PathBuf),
    /// A text track inside the video (`inside.rs`): its id there (beta.7).
    Inside(u64),
    /// Written in the subtitle editor, not saved anywhere yet.
    New,
}

impl Store {
    pub fn in_folder(dir: &Path) -> Store {
        Store { write: dir.to_path_buf(), read: vec![dir.to_path_buf()] }
    }

    fn dirs(&self) -> Vec<&PathBuf> {
        let mut v = vec![&self.write];
        v.extend(self.read.iter().filter(|d| **d != self.write));
        v
    }

    /// The name (no folder) of a video's automatic captions, as 1.x names it; None when the file can't be read.
    pub fn captions_name(video: &Path) -> Option<String> {
        Some(hex10(&sha1(Self::captions_key(video)?.as_bytes())) + ".srt")
    }

    /// What 1.x hashes: lower(FileInfo.FullName) | Length | LastWriteTimeUtc.Ticks.
    pub fn captions_key(video: &Path) -> Option<String> {
        let full = long_path(&std::path::absolute(video).ok()?);
        let m = std::fs::metadata(&full).ok()?;
        let ticks = m.modified().ok().map(dotnet_ticks).unwrap_or(0);
        Some(format!("{}|{}|{}", lower(&full.to_string_lossy()), m.len(), ticks))
    }

    /// The newest file of this name in the folders read (the shared one first when equally new).
    fn newest(&self, name: &str) -> Option<PathBuf> {
        let mut best: Option<(PathBuf, std::time::SystemTime)> = None;
        for d in self.dirs() {
            let p = d.join(name);
            let Some(t) = std::fs::metadata(&p).ok().filter(|m| m.is_file()).and_then(|m| m.modified().ok()) else { continue };
            if best.as_ref().is_none_or(|b| t > b.1) {
                best = Some((p, t));
            }
        }
        best.map(|b| b.0)
    }

    /// The automatic captions made before for this video, if any. Those of 1.x and of earlier betas are tidied (as 1.x
    /// does when it loads them); what `keep_captions` wrote was tidied when it was made and is exactly what the user
    /// saved: tidied again, a line the user corrected moved, a chorus written twice became one, and English fell off
    /// (second code review, D6).
    pub fn find_captions(&self, video: &Path) -> Option<(PathBuf, Vec<Cue>)> {
        let p = self.newest(&Self::captions_name(video)?)?;
        let l = subs::load(&p).ok()?;
        let done = std::fs::read_to_string(tidy_mark(&p)).ok().and_then(|t| t.trim().parse::<u64>().ok());
        if done.is_some() && done == std::fs::metadata(&p).ok().map(|m| m.len()) {
            return Some((p, l.cues));
        }
        Some((p, crate::tidy::tidy(&l.cues, None)))
    }

    /// The names under which this video's captions and their English (its own tracks' too) are kept now: taken before
    /// the file is changed without changing what is said in it (a saved turn, a crop, a cover), for `carry`.
    pub fn names_now(video: &Path) -> Vec<(Source, String)> {
        let mut v = Vec::new();
        v.extend(Self::captions_name(video).map(|n| (Source::New, n))); // (the captions themselves)
        v.extend([Source::Auto].into_iter().chain((0..64).map(Source::Inside)).filter_map(|s| Self::english_name(video, &s).map(|n| (s, n))));
        v
    }

    /// The file has changed: what was kept under its `old` names is copied to its names now (the date and size are part
    /// of them; captions that took minutes were gone after a saved turn: second code review, D1). Returns how many.
    pub fn carry(&self, video: &Path, old: &[(Source, String)]) -> usize {
        let mut n = 0;
        for (s, name) in old {
            let new = if *s == Source::New { Self::captions_name(video) } else { Self::english_name(video, s) };
            let (Some(from), Some(new)) = (self.newest(name), new) else { continue };
            let to = self.write.join(&new);
            if new == *name || self.newest(&new).is_some() || std::fs::create_dir_all(&self.write).is_err() || std::fs::copy(&from, &to).is_err() {
                continue;
            }
            let _ = std::fs::copy(tidy_mark(&from), tidy_mark(&to));
            n += 1;
        }
        n
    }

    /// Moves every caption / English file from the other folders read (2.0's own) into the shared one. Never
    /// deletes: when a name is in both, the newer file ends up in the shared folder and the older one is kept as
    /// "<name>.older" in the other folder. Call off the UI thread at start-up; quick when there's nothing to do.
    pub fn move_own_into_shared(&self) -> Moved {
        let mut r = Moved::default();
        for d in self.read.iter().filter(|d| **d != self.write) {
            let Ok(rd) = std::fs::read_dir(d) else { continue };
            let names: Vec<String> = rd.flatten().map(|e| e.file_name().to_string_lossy().to_string()).filter(|n| n.ends_with(".srt")).collect();
            if names.is_empty() {
                continue;
            }
            let _ = std::fs::create_dir_all(&self.write);
            for n in names {
                let from = d.join(&n);
                let to = self.write.join(&n);
                let res = if !to.exists() {
                    std::fs::rename(&from, &to).map(|_| {
                        let _ = std::fs::rename(tidy_mark(&from), tidy_mark(&to));
                        r.moved += 1
                    })
                } else {
                    let tf = std::fs::metadata(&from).and_then(|m| m.modified()).ok();
                    let tt = std::fs::metadata(&to).and_then(|m| m.modified()).ok();
                    let older = d.join(format!("{n}.older"));
                    if tf > tt {
                        // 2.0's copy is newer: the shared one steps aside into 2.0's folder, 2.0's takes its place
                        std::fs::rename(&to, &older).and_then(|_| std::fs::rename(&from, &to)).map(|_| {
                            let _ = std::fs::rename(tidy_mark(&from), tidy_mark(&to));
                            r.replaced += 1
                        })
                    } else {
                        std::fs::rename(&from, &older).map(|_| r.kept_shared += 1)
                    }
                };
                if let Err(e) = res {
                    r.failed.push(format!("{n}: {e}"));
                }
            }
        }
        r
    }

    /// Keeps a video's automatic captions (1.x's Whisper.Keep).
    pub fn keep_captions(&self, video: &Path, cues: &[Cue]) -> Result<PathBuf, String> {
        let name = Self::captions_name(video).ok_or("The video couldn't be read, so its captions weren't saved.")?;
        let p = self.write.join(name);
        subs::write_srt(&p, cues)?;
        // (its length: a file 1.x writes over it later is not taken for this one)
        let _ = std::fs::write(tidy_mark(&p), std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0).to_string());
        Ok(p)
    }

    /// `keep_captions` only while the video is still the one they were made from (READINESS S7): `key_at_start` is
    /// `captions_key` when the job began. A video replaced or edited meanwhile would get captions of other sound.
    pub fn keep_captions_for(&self, video: &Path, key_at_start: Option<&str>, cues: &[Cue]) -> Result<PathBuf, String> {
        if Self::captions_key(video).as_deref() != key_at_start || key_at_start.is_none() {
            return Err("The video changed while its captions were made: they are not kept for it.".into());
        }
        self.keep_captions(video, cues)
    }

    /// The name of the English file for lines from `source` of `video`.
    pub fn english_name(video: &Path, source: &Source) -> Option<String> {
        match source {
            Source::Auto => Some(Self::captions_name(video)?.replace(".srt", ".en.srt")),
            Source::New => None,
            Source::Inside(id) => {
                // (named after the video's own key: another file at this place has other lines)
                Some(hex10(&sha1(format!("inside|{id}|{}", Self::captions_key(video)?).as_bytes())) + ".en.srt")
            }
            Source::File(f) => {
                let full = long_path(&std::path::absolute(f).ok()?);
                Some(hex10(&sha1(format!("subs|{}", lower(&full.to_string_lossy())).as_bytes())) + ".en.srt")
            }
        }
    }

    /// Puts the English made before beside the lines with the same timing (within 0.05 s, 1.x's Attach). Returns how many.
    pub fn attach_english(&self, video: &Path, source: &Source, cues: &mut [Cue]) -> usize {
        let Some(name) = Self::english_name(video, source) else { return 0 };
        let Some(path) = self.newest(&name) else { return 0 };
        let Ok(en) = subs::load(&path) else { return 0 };
        let en = en.cues;
        let mut j = 0;
        let mut n = 0;
        for c in cues.iter_mut() {
            while j < en.len() && en[j].from < c.from - 0.05 {
                j += 1;
            }
            if j < en.len() && (en[j].from - c.from).abs() <= 0.05 && (en[j].to - c.to).abs() <= 0.05 {
                c.en = Some(en[j].text.clone());
                n += 1;
            }
        }
        n
    }

    /// Writes the lines that have English (also when only some do: the rest is translated next time). With none,
    /// the file goes (1.x's Translator.Keep).
    pub fn keep_english(&self, video: &Path, source: &Source, cues: &[Cue]) -> Result<Option<PathBuf>, String> {
        let Some(name) = Self::english_name(video, source) else { return Ok(None) };
        let p = self.write.join(name);
        if !cues.iter().any(|c| c.en.as_ref().is_some_and(|e| !e.is_empty())) {
            let _ = std::fs::remove_file(&p);
            return Ok(None);
        }
        subs::write_text(&p, &subs::english_srt(cues))?;
        Ok(Some(p))
    }
}

/// "<name>.srt.tidy" beside captions 2.0 wrote: they are as they should be (1.x doesn't look at it).
fn tidy_mark(srt: &Path) -> PathBuf {
    PathBuf::from(format!("{}.tidy", srt.display()))
}

/// Subtitles for a video the way 1.x's FindSubtitles looks: a chosen file, else one beside the video, else automatic
/// captions made before; with the English made before attached. Reads files: call it off the UI thread.
pub fn find_subtitles(store: &Store, video: &Path, chosen: Option<&Path>) -> Option<(Source, Vec<Cue>)> {
    let file = chosen.filter(|c| c.is_file()).map(|c| c.to_path_buf()).or_else(|| subs::beside(video).into_iter().next());
    let (source, mut cues) = match file {
        Some(f) => {
            let l = subs::load(&f).ok()?;
            (Source::File(f), l.cues)
        }
        None => {
            let (_, c) = store.find_captions(video)?;
            (Source::Auto, c)
        }
    };
    if cues.is_empty() {
        return None;
    }
    store.attach_english(video, &source, &mut cues);
    Some((source, cues))
}

/// .NET Framework's FullName expands 8.3 short names ("ABCDEF~1"): so must we, or the names differ.
fn long_path(p: &Path) -> PathBuf {
    use windows::Win32::Storage::FileSystem::GetLongPathNameW;
    use windows::core::HSTRING;
    if !p.to_string_lossy().contains('~') {
        return p.to_path_buf();
    }
    let h = HSTRING::from(p.as_os_str());
    let mut buf = vec![0u16; 1024];
    let n = unsafe { GetLongPathNameW(&h, Some(&mut buf)) } as usize;
    if n == 0 || n > buf.len() {
        return p.to_path_buf();
    }
    PathBuf::from(String::from_utf16_lossy(&buf[..n]))
}

/// .NET's ToLowerInvariant, char by char (no context rules).
fn lower(s: &str) -> String {
    s.chars()
        .map(|c| {
            let mut l = c.to_lowercase();
            match (l.next(), l.next()) {
                (Some(a), None) => a,
                _ => c, // .NET keeps characters whose lower case is two characters (İ)
            }
        })
        .collect()
}

/// DateTime.Ticks of a moment (100 ns since 1 January 0001).
fn dotnet_ticks(t: std::time::SystemTime) -> i64 {
    const UNIX: i64 = 621_355_968_000_000_000;
    match t.duration_since(std::time::UNIX_EPOCH) {
        Ok(d) => UNIX + (d.as_secs() as i64) * 10_000_000 + (d.subsec_nanos() / 100) as i64,
        Err(e) => {
            let d = e.duration();
            UNIX - (d.as_secs() as i64) * 10_000_000 - (d.subsec_nanos() / 100) as i64
        }
    }
}

fn hex10(h: &[u8; 20]) -> String {
    h[..10].iter().map(|b| format!("{b:02x}")).collect()
}

/// SHA-1 (only for file names, as 1.x).
pub fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0];
    let mut msg = data.to_vec();
    let bits = (data.len() as u64) * 8;
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bits.to_be_bytes());
    for block in msg.chunks(64) {
        let mut w = [0u32; 80];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([block[4 * i], block[4 * i + 1], block[4 * i + 2], block[4 * i + 3]]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let (mut a, mut b, mut c, mut d, mut e) = (h[0], h[1], h[2], h[3], h[4]);
        for (i, wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | (!b & d), 0x5A827999),
                20..=39 => (b ^ c ^ d, 0x6ED9EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDC),
                _ => (b ^ c ^ d, 0xCA62C1D6),
            };
            let t = a.rotate_left(5).wrapping_add(f).wrapping_add(e).wrapping_add(k).wrapping_add(*wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = t;
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
    }
    let mut out = [0u8; 20];
    for i in 0..5 {
        out[4 * i..4 * i + 4].copy_from_slice(&h[i].to_be_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    #[test]
    fn move_into_shared() {
        use std::time::{Duration, SystemTime};
        let root = std::env::temp_dir().join(format!("fvcaptions-store-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (shared, own) = (root.join("FastViewer").join("Captions"), root.join("FastViewer2").join("Captions"));
        std::fs::create_dir_all(&shared).unwrap();
        std::fs::create_dir_all(&own).unwrap();
        let put = |p: &Path, text: &str, age: u64| {
            std::fs::write(p, text).unwrap();
            let f = std::fs::File::options().write(true).open(p).unwrap();
            f.set_modified(SystemTime::now() - Duration::from_secs(age)).unwrap();
        };
        put(&own.join("a.srt"), "own a", 10); // only in 2.0's folder: moved
        put(&own.join("b.srt"), "own b newer", 10); // in both, 2.0's newer: replaces
        put(&shared.join("b.srt"), "shared b older", 100);
        put(&own.join("c.en.srt"), "own c older", 100); // in both, shared newer: stays
        put(&shared.join("c.en.srt"), "shared c newer", 10);
        let st = super::Store { write: shared.clone(), read: vec![shared.clone(), own.clone()] };
        let m = st.move_own_into_shared();
        assert_eq!((m.moved, m.replaced, m.kept_shared, m.failed.len()), (1, 1, 1, 0));
        assert_eq!(std::fs::read_to_string(shared.join("a.srt")).unwrap(), "own a");
        assert_eq!(std::fs::read_to_string(shared.join("b.srt")).unwrap(), "own b newer");
        assert_eq!(std::fs::read_to_string(own.join("b.srt.older")).unwrap(), "shared b older");
        assert_eq!(std::fs::read_to_string(shared.join("c.en.srt")).unwrap(), "shared c newer");
        assert_eq!(std::fs::read_to_string(own.join("c.en.srt.older")).unwrap(), "own c older");
        // nothing left to move; the newest of a name wins when reading
        assert_eq!(st.move_own_into_shared().moved, 0);
        put(&own.join("d.srt"), "own d newest", 1);
        put(&shared.join("d.srt"), "shared d", 50);
        assert_eq!(st.newest("d.srt").unwrap(), own.join("d.srt"));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// READINESS S7: a video replaced while its captions were made must not get them under its new key.
    #[test]
    fn captions_not_kept_for_a_changed_video() {
        let root = std::env::temp_dir().join(format!("fvcaptions-key-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let v = root.join("clip.mp4");
        std::fs::write(&v, b"the first video").unwrap();
        let key = super::Store::captions_key(&v);
        std::fs::write(&v, b"another video, replaced while the captions were being made").unwrap();
        let st = super::Store::in_folder(&root.join("Captions"));
        std::fs::create_dir_all(&st.write).unwrap();
        let cues = vec![crate::Cue { from: 0.0, to: 1.0, text: "Hello".into(), ..Default::default() }];
        // the old way (keep_captions with the key read at the end): kept under the replaced video's key
        let old = st.keep_captions(&v, &cues);
        assert!(old.is_ok() && st.find_captions(&v).is_some(), "the old way is expected to keep them (the bug)");
        let _ = std::fs::remove_file(old.unwrap());
        // the fix: refused, nothing kept
        assert!(st.keep_captions_for(&v, key.as_deref(), &cues).is_err());
        assert!(st.find_captions(&v).is_none());
        // unchanged video: kept
        let key2 = super::Store::captions_key(&v);
        assert!(st.keep_captions_for(&v, key2.as_deref(), &cues).is_ok());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn sha1_abc() {
        let h = super::sha1(b"abc");
        assert_eq!(super::hex10(&h), "a9993e364706816aba3e");
    }
}

// ======================== Tests from the second code review (27 Dec 2026) ========================
#[cfg(test)]
mod proof_s4 {
    use super::*;
    use std::time::Duration;

    fn place(name: &str) -> (PathBuf, PathBuf, Store) {
        let root = std::env::temp_dir().join("fv-review2").join(format!("s4-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("Captions")).unwrap();
        let v = root.join("clip.mp4");
        std::fs::write(&v, b"a video").unwrap();
        let st = Store::in_folder(&root.join("Captions"));
        (root, v, st)
    }
    fn cue(from: f64, to: f64, text: &str, en: &str) -> Cue {
        Cue { from, to, text: text.into(), en: (!en.is_empty()).then(|| en.to_string()), ..Default::default() }
    }
    /// The editor's Save for automatic captions (viewer_subedit.rs:864), then the video opened again.
    fn save_and_open(v: &Path, st: &Store, cues: &[Cue]) -> Vec<Cue> {
        st.keep_captions(v, cues).unwrap();
        st.keep_english(v, &Source::Auto, cues).unwrap();
        find_subtitles(st, v, None).map(|x| x.1).unwrap_or_default()
    }

    /// D1: what a saved turn does to the file's date (engine turn.rs swap_in: + 10 ms). The unit can only show that the
    /// captions are not found any more; the app itself is shown by `d1turn` in S4-captions.ops.txt.
    #[test]
    fn d1_captions_after_a_saved_turn() {
        let (root, v, st) = place("turn");
        st.keep_captions(&v, &[cue(1.0, 2.0, "Hello", "")]).unwrap();
        assert!(st.find_captions(&v).is_some());
        let m = std::fs::metadata(&v).unwrap().modified().unwrap();
        let old = Store::names_now(&v);
        std::fs::File::options().write(true).open(&v).unwrap().set_modified(m + Duration::from_millis(10)).unwrap();
        assert!(st.find_captions(&v).is_none());
        assert_eq!(st.carry(&v, &old), 1);
        let found = st.find_captions(&v).is_some();
        let _ = std::fs::remove_dir_all(&root);
        assert!(found, "the captions are gone after the date moved by 10 ms");
    }

    /// D6: ONE letter taken out of a line that is as long as its reading time (tidy makes every long line that long).
    #[test]
    fn d6_one_letter_corrected_keeps_its_english() {
        let (root, v, st) = place("letter");
        let old = "Hello there, my frriend";
        let to = 10.0 + crate::subs::reading_time(old);
        let back = save_and_open(&v, &st, &[cue(10.0, to, "Hello there, my friend", "Hallo daar, vriend")]);
        let _ = std::fs::remove_dir_all(&root);
        assert_eq!(back.len(), 1);
        assert!(back[0].en.is_some(), "the English is gone; the line starts at {} instead of 10", back[0].from);
    }

    /// D6: a line the user made longer.
    #[test]
    fn d6_a_longer_line_stays() {
        let (root, v, st) = place("longer");
        let back = save_and_open(&v, &st, &[cue(10.0, 14.0, "Yes.", "Da.")]);
        let _ = std::fs::remove_dir_all(&root);
        assert!((back[0].from - 10.0).abs() < 0.01, "starts at {} instead of 10", back[0].from);
        assert!(back[0].en.is_some(), "the English is gone");
    }

    /// D6: a chorus the user wrote twice.
    #[test]
    fn d6_a_chorus_written_twice_stays() {
        let (root, v, st) = place("chorus");
        let back = save_and_open(&v, &st, &[cue(10.0, 12.0, "Row the boat", ""), cue(12.5, 14.5, "Down the stream", ""), cue(15.0, 17.0, "Row the boat", ""), cue(17.5, 19.5, "Down the stream", "")]);
        let _ = std::fs::remove_dir_all(&root);
        assert_eq!(back.len(), 4, "lines the user wrote are gone");
    }

    /// D6: nothing edited: captions just made (tidied once, lib.rs:499), translated, opened again.
    #[test]
    fn d6_fresh_captions_keep_all_english() {
        let (root, v, st) = place("fresh");
        let mut made = crate::tidy::tidy(&[cue(10.0, 10.5, "Hello there", ""), cue(10.6, 30.0, "Short", "")], None);
        for c in made.iter_mut() {
            c.en = Some("English".into());
        }
        let back = save_and_open(&v, &st, &made);
        let _ = std::fs::remove_dir_all(&root);
        assert_eq!(back.iter().filter(|c| c.en.is_some()).count(), made.len(), "a line lost its English: {back:?}");
    }

    #[test]
    fn control_an_ordinary_line_comes_back_as_it_was() {
        let (root, v, st) = place("control");
        let back = save_and_open(&v, &st, &[cue(10.0, 11.5, "Yes.", "Da.")]);
        let _ = std::fs::remove_dir_all(&root);
        assert_eq!(back, vec![cue(10.0, 11.5, "Yes.", "Da.")]);
    }
}

