// FastViewer 1.32.1: "Replace original" in the trim bar. The part between the handles takes the original's place:
// same name, same created and modified dates (so it keeps its place in a folder sorted by date), the original in
// the Recycle Bin. Nothing about the original changes until the new clip is written and checked, and when anything
// fails on the way, the original is left (or put back) exactly as it was.
//
// How the swap stays safe (SwapReplace): a second name (an NTFS hard link, "<file>.fvkeep") is made for the
// original first. Then the original goes to the Recycle Bin under its own name (only from its own path does the bin
// remember the right name and folder), and the clip is renamed into its place. If that last step fails, the
// second name is renamed back: the original is back, byte for byte, with its dates. Whether Windows really put it in
// the bin (and didn't delete it for good, which it does on drives without a bin) is told by the link count: still
// two names = one of them is in the bin. Only then is the extra name removed (the original's data stays in the bin).

using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Runtime.InteropServices;
using System.Security.Cryptography;
using System.Threading;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;
using System.Windows.Media;
using System.Windows.Media.Imaging;

namespace FastViewer
{
    partial class ViewerWindow
    {
        // The new clip is an MP4; these names hold one as they are (Windows reads them all with the same MP4 reader).
        static readonly string[] ReplaceTypes = { ".mp4", ".m4v", ".mov", ".3gp", ".3g2" };
        internal string replaceFailAt;     // tests: "convert" (halfway through saving), "check", "move" (after the original went to the bin)
        internal string lastReplaceResult; // tests: "ok ..." / "failed: ..." / "cancelled"
        string replacingFile;              // FolderWatch: this file counts as there while it is being swapped

        // Why this file can't be replaced (null: it can). Asked before anything is saved.
        static string CantReplace(string file)
        {
            if (file == null) return "There's no file to replace.";
            if (!ReplaceTypes.Contains(Path.GetExtension(file).ToLowerInvariant()))
                return "Replace original works for MP4 and MOV videos. Use Save clip to keep this part as a new video.";
            try
            {
                if ((File.GetAttributes(file) & FileAttributes.ReadOnly) != 0)
                    return "This video is read-only, so it can't be replaced. Use Save clip to keep the part as a new video.";
                string root = Path.GetPathRoot(Path.GetFullPath(file));
                if (root == null || root.StartsWith(@"\\")) return "Videos on a network folder can't be replaced (there's no Recycle Bin for them). Use Save clip.";
                var drive = new DriveInfo(root);
                if (drive.DriveType != DriveType.Fixed) return "This drive has no Recycle Bin, so the original can't be kept safe. Use Save clip to keep the part as a new video.";
                if (!string.Equals(drive.DriveFormat, "NTFS", StringComparison.OrdinalIgnoreCase))
                    return "This drive can't keep the original safe while it's replaced. Use Save clip to keep the part as a new video.";
            }
            catch (Exception) { return "This video can't be replaced from here. Use Save clip to keep the part as a new video."; }
            return null;
        }

        // The trim bar's "Replace original" button: a menu above it that says what will happen, and the one item that
        // does it. Two deliberate clicks, never a key: replacing can't happen by accident. (Enter stays Save clip.)
        void ReplaceClicked()
        {
            var s = shown;
            if (!trimming || s == null || !loopA.HasValue || !loopB.HasValue) return;
            string why = CantReplace(s.File), name = Path.GetFileName(s.File);
            var items = new List<Control>();
            if (OtherSpeed)
            {
                items.Add(SwitchRow("Keep speed (" + SpeedText(speed) + ")", "", () => keepSpeed, v => keepSpeed = v,
                    "Saves it as fast as you are watching it now, sound included (the pitch changes with the speed, as it does here)."));
                items.Add(new Separator());
            }
            if (why != null) items.Add(NoteRow(why));
            else
            {
                items.Add(NoteRow("The clip takes the original's name and dates, so it stays in the same place in the folder, and keeps every sound track as it is. The original goes to the Recycle Bin."));
                var item = Item("Replace " + name, "", ReplaceOriginal);
                item.Header = new TextBlock { Text = "Replace " + name, TextTrimming = TextTrimming.CharacterEllipsis, MaxWidth = 300 };
                item.ToolTip = "Replace " + name + " with the part between the handles";
                System.Windows.Automation.AutomationProperties.SetName(item, "Replace " + name + " with the clip");
                items.Add(item);
            }
            ShowMenu("TrimReplaceBtn", PlacementMode.Top, items.ToArray());
        }

        // A line of explanation in a menu (the heading style: dim, small, not clickable), wrapped.
        static MenuItem NoteRow(string text)
        {
            var t = new TextBlock { Text = text, TextWrapping = TextWrapping.Wrap, MaxWidth = 300, FontSize = 12 };
            t.SetResourceReference(TextBlock.ForegroundProperty, "TextDim"); // (quieter than the item it explains)
            return new MenuItem { Header = t, Style = (Style)Application.Current.Resources["MenuHeading"] };
        }

        void ReplaceOriginal()
        {
            var s = shown;
            if (s == null || !trimming || !loopA.HasValue || !loopB.HasValue) return;
            if (converting) { ShowToast("Already saving a video, one moment...", null, null, 3, null); return; }
            string file = s.File, why = CantReplace(file);
            if (why != null) { ShowToast(why, null, null, 6, "error"); return; }
            if (playing) TogglePlay();
            double keep = ExportSpeed;
            var from = loopA.Value;
            var to = loopB.Value;
            int turn;
            rotations.TryGetValue(file, out turn); // saved the way it's shown
            double want = (to - from).TotalSeconds / keep;
            EndTrim();
            string name = Path.GetFileName(file), temp = file + ".fvtrim.tmp", link = file + ".fvkeep";
            var held = new List<Tuple<Slot, bool>>();
            string fail = replaceFailAt;
            bool swapped = false;
            lastReplaceResult = null;
            RunJob(keep == 1 ? "Replacing " + name : "Replacing " + name + " at " + SpeedText(keep), delegate(Action<string, double> progress, CancelFlag cancel)
            {
                if (File.Exists(link)) throw new IOException("a file named " + Path.GetFileName(link) + " is in the way, so nothing was changed.");
                if (File.Exists(temp)) File.Delete(temp); // (ours, from a save that never finished)
                int tracks = VideoConverter.SoundTracks(file); // every one of them is kept, as it is (user, 1.32.1: replacing must never lose tracks)
                VideoConverter.Convert(file, temp, from, to, turn, delegate(double p)
                {
                    progress(null, p);
                    if (fail == "convert" && p >= 0.5) throw new IOException("(test) saving stopped halfway.");
                }, cancel, new ConvertOptions { Speed = keep, KeepTracks = true }); // (Save clip follows the Sound setting; this never mixes)
                if (cancel.Cancelled) return;
                // Checked before anything happens to the original: Windows reads it, the length is right, the sound is there.
                int w, h;
                double seconds;
                if (!VideoConverter.Probe(temp, out w, out h, out seconds) || w <= 0 || Math.Abs(seconds - want) > Math.Max(0.3, want * 0.03)
                    || VideoConverter.SoundTracks(temp) != tracks || fail == "check")
                    throw new IOException("the new clip didn't check out (" + w + " x " + h + ", " + seconds.ToString("0.0") + " s, " + VideoConverter.SoundTracks(temp) + " of " + tracks + " sound tracks), so the original was left as it is.");
                // "Media created" (the date inside the file, which File Explorer can sort by too) as the original's.
                ulong created, modified;
                if (VideoInfo.MovieTimes(file, out created, out modified)) VideoInfo.WriteMovieTimes(temp, created, modified);
                if (cancel.Cancelled) return;
                Dispatcher.Invoke(new Action(delegate // stop playing it: every player lets go of the file
                {
                    replacingFile = file;
                    foreach (var slot in slots)
                    {
                        if (slot == null || !string.Equals(slot.File, file, StringComparison.OrdinalIgnoreCase)) continue;
                        held.Add(Tuple.Create(slot, slot == shown));
                        slot.Video.Stop();
                        slot.Video.Source = null;
                    }
                    if (shown != null && string.Equals(shown.File, file, StringComparison.OrdinalIgnoreCase)) EndOwnSound();
                }));
                Thread.CurrentThread.IsBackground = false; // never quit halfway through the swap
                try { SwapReplace(file, temp, link, fail); swapped = true; }
                finally { Thread.CurrentThread.IsBackground = true; }
            }, delegate(string error, bool cancelled)
            {
                replacingFile = null;
                try { if (File.Exists(temp)) File.Delete(temp); } catch { } // (only ever the unfinished new clip)
                bool ok = swapped && error == null;
                if (ok)
                {
                    // Everything remembered about the old file goes: it's another video now.
                    rotations.Remove(file); // the turn is in the saved pictures
                    TurnMemory.Set(file, null);
                    ForgetPosition(file);
                    frameRates.Remove(file);
                    filmKey = null;
                    zoomKey = null;
                    zoomFrames.Clear();
                }
                foreach (var hld in held) // the players take it back: the new clip from its start, or the untouched original
                {
                    var slot = hld.Item1;
                    if (!string.Equals(slot.File, file, StringComparison.OrdinalIgnoreCase)) continue;
                    if (ok)
                    {
                        slot.Rotation.BeginAnimation(RotateTransform.AngleProperty, null);
                        slot.Rotation.Angle = 0;
                    }
                    ++slot.Token;
                    slot.Ready = false;
                    slot.SeekOnOpen = TimeSpan.Zero;
                    slot.Video.IsMuted = true;
                    slot.Video.Source = new Uri(file);
                    slot.Video.Pause();
                }
                if (held.Count == 0 && ok && shown != null && string.Equals(shown.File, file, StringComparison.OrdinalIgnoreCase)) ShowIndex(index, 0);
                UpdateFacts();
                if (!ok)
                {
                    lastReplaceResult = cancelled ? "cancelled" : "failed: " + error;
                    ShowToast(cancelled ? "Cancelled. " + name + " wasn't changed." : "Couldn't replace " + name + ": " + error, null, null, cancelled ? 4 : 10, cancelled ? null : "error");
                    return;
                }
                lastReplaceResult = "ok";
                Thumbs.RebuildCachedThumbnails(file, delegate { Dispatcher.BeginInvoke(new Action(delegate { RefreshThumbnail(file); })); });
                ShowToast("Replaced " + name + " with the clip (" + LengthText(TimeSpan.FromSeconds(want)) + "). The original is in the Recycle Bin.", "Show in folder", delegate
                {
                    Process.Start("explorer.exe", "/select,\"" + file + "\"");
                    HideToast(null);
                }, 8, "done");
                if (snapDir != null) testLog.Add("replaced " + file);
            });
        }

        [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
        static extern bool CreateHardLink(string newName, string existing, IntPtr security);

        [StructLayout(LayoutKind.Sequential)]
        struct FileFacts
        {
            public uint Attributes;
            public System.Runtime.InteropServices.ComTypes.FILETIME Created, Accessed, Written;
            public uint Volume, SizeHigh, SizeLow, Links, IndexHigh, IndexLow;
        }

        [DllImport("kernel32.dll", SetLastError = true)]
        static extern bool GetFileInformationByHandle(Microsoft.Win32.SafeHandles.SafeFileHandle handle, out FileFacts facts);

        // How many names (hard links) the file's data has; 0 when it can't be told.
        static int LinkCount(string file)
        {
            try
            {
                using (var fs = new FileStream(file, FileMode.Open, FileAccess.Read, FileShare.ReadWrite | FileShare.Delete))
                {
                    FileFacts f;
                    return GetFileInformationByHandle(fs.SafeFileHandle, out f) ? (int)f.Links : 0;
                }
            }
            catch { return 0; }
        }

        // Puts the checked new clip (temp) in the original's place; see the top of this file. Throws with a message for
        // the user; whatever it throws, the original is where it was, as it was.
        static void SwapReplace(string file, string temp, string link, string fail)
        {
            var created = File.GetCreationTimeUtc(file);
            var modified = File.GetLastWriteTimeUtc(file);
            var attributes = File.GetAttributes(file);
            if (!CreateHardLink(link, file, IntPtr.Zero) || LinkCount(link) < 2)
            {
                int code = Marshal.GetLastWin32Error();
                try { if (File.Exists(link) && File.Exists(file)) File.Delete(link); } catch { }
                if (code == 32 || code == 33) throw new IOException("the original is in use by another program, so nothing was changed.");
                throw new IOException("the original couldn't be kept safe while it's replaced (error " + code + "), so nothing was changed.");
            }
            try
            {
                for (int attempt = 0; ; attempt++) // (a player may need a moment to let go of the file)
                {
                    try { Recycle(file); break; }
                    catch (IOException)
                    {
                        if (attempt >= 50) throw new IOException("the original is in use by another program, so nothing was changed.");
                        Thread.Sleep(100);
                    }
                }
            }
            catch (Exception ex)
            {
                // Still in its place: only the extra name goes (the original's own name keeps its data).
                if (File.Exists(file)) { try { File.Delete(link); } catch { } }
                else try { File.Move(link, file); } catch { }
                if (ex is InvalidOperationException) throw new IOException("the original can't go to the Recycle Bin from here, so nothing was changed.");
                throw;
            }
            // The original's own name is gone from the folder. Two names left = one is in the Recycle Bin. One = Windows
            // deleted it for good (no bin there, or too big for it): it's put back and stays.
            if (LinkCount(link) < 2)
            {
                PutBack(link, file, created, modified, attributes);
                throw new IOException("Windows couldn't put the original in the Recycle Bin, so it was kept as it is. Use Save clip to keep the part as a new video.");
            }
            try
            {
                if (fail == "move") throw new IOException("(test) the clip couldn't be moved.");
                for (int n = 0; ; n++)
                {
                    try { File.Move(temp, file); break; }
                    catch (Exception) { if (n >= 30) throw; Thread.Sleep(100); }
                }
            }
            catch (Exception)
            {
                PutBack(link, file, created, modified, attributes);
                throw new IOException("the clip couldn't take the original's place, so the original was put back as it was. (A copy of it is also in the Recycle Bin now; you don't need that one.)");
            }
            // The clip has the original's exact dates: the same place in a folder sorted by date.
            for (int n = 0; n < 3; n++)
            {
                try
                {
                    File.SetCreationTimeUtc(file, created);
                    File.SetLastWriteTimeUtc(file, modified);
                    File.SetAttributes(file, attributes);
                    if (File.GetCreationTimeUtc(file) == created && File.GetLastWriteTimeUtc(file) == modified) break;
                }
                catch { }
                Thread.Sleep(100);
            }
            // The extra name goes only while the bin still holds the original's data under its own.
            if (LinkCount(link) >= 2) try { File.Delete(link); } catch { }
        }

        static void PutBack(string link, string file, DateTime created, DateTime modified, FileAttributes attributes)
        {
            for (int n = 0; ; n++)
            {
                try { File.Move(link, file); break; }
                catch (Exception) { if (n >= 30) throw new IOException("the original is kept as " + Path.GetFileName(link) + " next to it: rename it back to " + Path.GetFileName(file) + "."); Thread.Sleep(100); }
            }
            try { File.SetCreationTimeUtc(file, created); File.SetLastWriteTimeUtc(file, modified); File.SetAttributes(file, attributes); } catch { }
        }

        // ---------------------------------------------------------------- test (--case replace)

        // --hunt <out> --case replace [--pattern realbin] (scratch folder! start file: any file in it). Folder: gen.mp4
        // (8 s: red, then blue for the last 2 s; a sound track), medal.mp4 (two sound tracks), tiktok.mp4 (sound track
        // stored first), iphone.mov (H.264, turned), iphonehevc.mov (HEVC), other.mkv, and other files with dates between
        // them. gen.mp4 first fails on purpose in five ways (halfway through saving, the check, file in use, the move
        // after the original went to the bin, Cancel): each must leave it byte for byte with its dates. Then every video
        // is replaced for real and checked: name, both dates, "Media created", place in the folder (name / date / the
        // window's own list), the Recycle Bin copy (= the original's bytes, its own name), the viewer showing the clip,
        // nothing left behind. --pattern realbin: only gen.mp4, through the real Recycle Bin (check it there afterwards).
        void HuntReplace()
        {
            muted = true;
            int bad = 0;
            Action<string, bool> check = (what, ok) => { if (!ok) bad++; HuntLog(what + (ok ? "" : " FAIL")); };
            string dir = Path.GetDirectoryName(files[0]);
            bool realBin = huntPattern == "realbin";
            Func<string, string> hash = f =>
            {
                using (var sha = SHA256.Create())
                using (var fs = new FileStream(f, FileMode.Open, FileAccess.Read, FileShare.ReadWrite | FileShare.Delete))
                    return BitConverter.ToString(sha.ComputeHash(fs)).Replace("-", "").Substring(0, 16);
            };
            Func<string> leftovers = () => string.Join(", ", Directory.GetFiles(dir).Select(Path.GetFileName).Where(n => n.Contains(".fv")).DefaultIfEmpty("none"));
            Func<string, int> byDate = f => Directory.GetFiles(dir).OrderByDescending(File.GetLastWriteTimeUtc).ThenBy(x => x).ToList().FindIndex(x => x.Equals(f, StringComparison.OrdinalIgnoreCase));
            Func<string, int> byCreated = f => Directory.GetFiles(dir).OrderByDescending(File.GetCreationTimeUtc).ThenBy(x => x).ToList().FindIndex(x => x.Equals(f, StringComparison.OrdinalIgnoreCase));
            Func<string, int> byName = f => Directory.GetFiles(dir).OrderBy(x => Path.GetFileName(x), Comparer<string>.Create((a, b) => Ui.StrCmpLogicalW(a, b))).ToList().FindIndex(x => x.Equals(f, StringComparison.OrdinalIgnoreCase));
            Func<string, string> media = f => { ulong c, m; return VideoInfo.MovieTimes(f, out c, out m) ? c + "/" + m : "none"; };
            Func<string, string> facts = f => hash(f) + " " + new FileInfo(f).Length + " B, created " + File.GetCreationTimeUtc(f).Ticks + ", modified " + File.GetLastWriteTimeUtc(f).Ticks + ", " + File.GetAttributes(f) + ", media " + media(f);
            Func<string, int> binCount = n => TestBin == null || !Directory.Exists(TestBin) ? 0 : Directory.GetFiles(TestBin).Count(x => Path.GetFileName(x).EndsWith(n, StringComparison.OrdinalIgnoreCase));
            var steps = new List<Action<Action>>();

            // The menu says what happens; it has no Replace item where replacing can't be done safely.
            steps.Add(next => HuntOpen("gen.mp4", () =>
            {
                StartTrim();
                string text = null;
                var hook = huntMenuHook;
                huntMenuHook = (m, b) => { text = DescribeMenuItems(m); };
                ReplaceClicked();
                huntMenuHook = hook;
                HuntLog("menu: " + text);
                check("menu: says where the original goes, one item that replaces", text != null && text.Contains("Recycle Bin") && text.Contains("[Replace gen.mp4]"));
                check("button there and enabled", F<Button>("TrimReplaceBtn").IsVisible);
                EndTrim();
                check("other.mkv: can't be replaced (it says why)", CantReplace(Path.Combine(dir, "other.mkv")) != null);
                HuntLog("  " + CantReplace(Path.Combine(dir, "other.mkv")));
                next();
            }));

            // One replace: fail = the failure forced ("in use" holds the file open; "cancel" presses Cancel), null = for real.
            Action<string, string, double, double, double, Action> run = null;
            run = (name, fail, a, b, at, next) => HuntOpen(name, () =>
            {
                string file = shown.File;
                string before = facts(file), beforeHash = hash(file);
                int listAt = files.FindIndex(x => x.Equals(file, StringComparison.OrdinalIgnoreCase)), dateAt = byDate(file), createdAt = byCreated(file), nameAt = byName(file);
                double oldLength = shown.Video.NaturalDuration.TimeSpan.TotalSeconds;
                int inBin = binCount(name), oldTracks = VideoConverter.SoundTracks(file);
                HuntLog("== " + name + (fail != null ? " (forced: " + fail + ")" : "") + " " + a + "-" + b + " s at " + at + "x; before: " + before + "; list #" + listAt + ", date #" + dateAt + ", created #" + createdAt + ", name #" + nameAt + ", " + oldLength.ToString("0.00") + " s");
                if (at != 1) { SetSpeed(at); keepSpeed = true; }
                StartTrim();
                loopA = TimeSpan.FromSeconds(a);
                loopB = TimeSpan.FromSeconds(Math.Min(b, oldLength));
                double want = (loopB.Value - loopA.Value).TotalSeconds / ExportSpeed;
                FileStream holder = fail == "in use" ? new FileStream(file, FileMode.Open, FileAccess.Read, FileShare.Read) : null;
                replaceFailAt = fail;
                var started = DateTime.UtcNow;
                ReplaceOriginal();
                replaceFailAt = null;
                if (fail == "cancel" && toastAction != null) toastAction(); // (the message's Cancel, at once)
                Until(() => !converting && lastReplaceResult != null, 180000, () =>
                {
                    if (holder != null) holder.Dispose();
                    double took = (DateTime.UtcNow - started).TotalSeconds;
                    if (at != 1) { SetSpeed(1); keepSpeed = false; }
                    HuntLog("  result after " + took.ToString("0.0") + " s: " + lastReplaceResult + " | message: " + F<TextBlock>("ToastText").Text);
                    check("  nothing left behind: " + leftovers(), leftovers() == "none");
                    if (fail != null)
                    {
                        string after = facts(file);
                        check("  original untouched: " + after, after == before);
                        check("  result says it failed, message clear", lastReplaceResult != null && lastReplaceResult != "ok" && F<TextBlock>("ToastText").Text.Contains(name));
                        int nowInBin = binCount(name);
                        if (fail == "move") check("  (the move failure leaves one extra copy in the bin: " + (nowInBin - inBin) + ")", nowInBin - inBin == 1);
                        else check("  nothing went to the bin", nowInBin == inBin);
                        Until(() => shown != null && shown.Ready && shown.File == file && shown.Video.NaturalDuration.HasTimeSpan, 15000, () =>
                        {
                            check("  the original is on screen again (" + shown.Video.NaturalDuration.TimeSpan.TotalSeconds.ToString("0.00") + " s)", Math.Abs(shown.Video.NaturalDuration.TimeSpan.TotalSeconds - oldLength) < 0.1);
                            After(300, next);
                        });
                        return;
                    }
                    check("  replaced", lastReplaceResult == "ok");
                    check("  same name still there", File.Exists(file));
                    check("  created exactly as before: " + File.GetCreationTimeUtc(file).ToString("o"), before.Contains("created " + File.GetCreationTimeUtc(file).Ticks + ","));
                    check("  modified exactly as before: " + File.GetLastWriteTimeUtc(file).ToString("o"), before.Contains("modified " + File.GetLastWriteTimeUtc(file).Ticks + ","));
                    check("  media created as before: " + media(file), before.EndsWith("media " + media(file)) || before.EndsWith("media none"));
                    check("  place by date #" + byDate(file) + ", by created #" + byCreated(file) + ", by name #" + byName(file), byDate(file) == dateAt && byCreated(file) == createdAt && byName(file) == nameAt);
                    if (!realBin)
                    {
                        string binned = Directory.GetFiles(TestBin).Where(x => Path.GetFileName(x).EndsWith(name, StringComparison.OrdinalIgnoreCase)).OrderBy(File.GetLastAccessTimeUtc).LastOrDefault();
                        check("  the original in the bin under its own name, same bytes: " + (binned == null ? "none" : Path.GetFileName(binned) + " " + hash(binned)), binned != null && hash(binned) == beforeHash && binCount(name) == inBin + 1);
                        if (binned != null) check("  its dates kept in the bin copy", File.GetLastWriteTimeUtc(binned) == File.GetLastWriteTimeUtc(file));
                    }
                    int w, h;
                    double sec;
                    VideoConverter.Probe(file, out w, out h, out sec);
                    HuntLog("  new file: " + facts(file) + ", " + w + " x " + h + ", " + sec.ToString("0.00") + " s, " + VideoConverter.SoundTracks(file) + " sound track(s)");
                    check("  length " + sec.ToString("0.00") + " s (wanted " + want.ToString("0.00") + ")", Math.Abs(sec - want) < Math.Max(0.3, want * 0.03));
                    check("  sound tracks kept: " + VideoConverter.SoundTracks(file) + " of " + oldTracks, VideoConverter.SoundTracks(file) == oldTracks);
                    Until(() => shown != null && shown.Ready && shown.File == file && shown.Video.NaturalDuration.HasTimeSpan && Math.Abs(shown.Video.NaturalDuration.TimeSpan.TotalSeconds - sec) < 0.2, 15000, () =>
                    {
                        double shownAfter = (DateTime.UtcNow - started).TotalSeconds - took;
                        check("  the viewer shows the clip (" + shown.Video.NaturalDuration.TimeSpan.TotalSeconds.ToString("0.00") + " s, at " + VideoAt(shown).TotalSeconds.ToString("0.00") + " s, " + shownAfter.ToString("0.0") + " s after saving)", VideoAt(shown).TotalSeconds < 0.5);
                        After(1500, () =>
                        {
                            int nowAt = files.FindIndex(x => x.Equals(file, StringComparison.OrdinalIgnoreCase));
                            check("  same place in the window's list: #" + nowAt + " of " + files.Count, nowAt == listAt && shown.File == file);
                            if (name == "gen.mp4")
                            {
                                // Windows' thumbnail: the clip is all blue, the original mostly red (rebuilt in the background: wait for it).
                                BitmapSource t = null;
                                var waited = DateTime.UtcNow;
                                while (t == null && (DateTime.UtcNow - waited).TotalSeconds < 8) { t = Thumbs.FromCache(file, 96); if (t == null) { Settle(); Thread.Sleep(250); } }
                                string colour = "none";
                                if (t != null)
                                {
                                    var c = new FormatConvertedBitmap(t, PixelFormats.Bgra32, null, 0);
                                    var px = new byte[c.PixelWidth * c.PixelHeight * 4];
                                    c.CopyPixels(px, c.PixelWidth * 4, 0);
                                    double r = 0, bl = 0;
                                    for (int i = 0; i < px.Length; i += 4) { bl += px[i]; r += px[i + 2]; }
                                    colour = r > bl ? "red" : "blue";
                                }
                                check("  Windows' thumbnail is of the clip: " + colour, colour == "blue");
                            }
                            next();
                        });
                    });
                });
            });

            if (!realBin)
            {
                foreach (var f in new[] { "convert", "check", "in use", "move", "cancel" })
                {
                    string fail = f;
                    steps.Add(next => run("gen.mp4", fail, 2, 7.6, 1, next));
                }
            }
            steps.Add(next => run("gen.mp4", null, 6, 8, 1, next));
            if (!realBin)
            {
                steps.Add(next => run("medal.mp4", null, 3, 9, 1, next));
                steps.Add(next => run("medal3.mp4", null, 2, 8, 1, next)); // (three sound tracks: mix, game, mic)
                steps.Add(next => run("tiktok.mp4", null, 5, 15, 1.25, next));
                steps.Add(next => run("iphone.mov", null, 0.5, 3.5, 1, next));
                steps.Add(next => run("iphonehevc.mov", null, 1, 4, 1, next));
            }
            if (!realBin) // Save clip is unchanged: with the Sound setting on "mix" (the default) it still makes one track
                steps.Add(next =>
                {
                    string src = Path.Combine(dir, "medal3.mp4"), clip = Path.Combine(snapDir, "medal3 (clip).mp4");
                    int had = VideoConverter.SoundTracks(src);
                    RunConversion(src, clip, TimeSpan.FromSeconds(1), TimeSpan.FromSeconds(4), "Saving clip", new ConvertOptions { Speed = 1 });
                    Until(() => !converting, 120000, () =>
                    {
                        int got = File.Exists(clip) ? VideoConverter.SoundTracks(clip) : -1;
                        check("Save clip of medal3.mp4 (" + had + " tracks) still mixes: " + got + " track(s)", had >= 2 && got == 1);
                        next();
                    });
                });
            RunSteps(steps, () => { HuntLog("left behind: " + leftovers()); HuntLog("replace: " + (bad == 0 ? "all ok" : bad + " FAIL")); HuntDone(); });
        }

        // --hunt <out> --case replacebar (--settings with the look; start file: a video with two sound tracks, so the
        // Sound button is there too): the trim bar at eight window widths, each checked that the buttons fit beside the
        // title, plus the Replace original menu drawn into the window. Pictures bar_<look>_<width>.png, menu_<look>.png.
        void HuntReplaceBar()
        {
            int bad = 0;
            Action<string, bool> check = (what, ok) => { if (!ok) bad++; HuntLog(what + (ok ? "" : " FAIL")); };
            string look = Looks.Current.Id + (Application.Current.Resources["Look.SeeThrough"] is bool && (bool)Application.Current.Resources["Look.SeeThrough"] ? "-clear" : "");
            var widths = new[] { 1700, 1300, 1100, 960, 820, 700, 560, 440, 360 };
            After(1500, delegate
            {
                if (playing) TogglePlay();
                StartTrim();
                int i = 0;
                Action next = null;
                next = delegate
                {
                    if (i >= widths.Length)
                    {
                        Width = 1000; Height = 700;
                        After(600, delegate
                        {
                            SetSpeed(1.5);
                            ContextMenu menu = null;
                            var hook = huntMenuHook;
                            huntMenuHook = (m, b) => menu = m;
                            ReplaceClicked();
                            huntMenuHook = hook;
                            var items = menu.Items.Cast<object>().ToList();
                            HuntLog("menu at 1.5x: " + DescribeMenuItems(menu));
                            menu.Items.Clear();
                            var template = (ControlTemplate)System.Windows.Markup.XamlReader.Parse(
                                "<ControlTemplate TargetType='Menu' xmlns='http://schemas.microsoft.com/winfx/2006/xaml/presentation'>" +
                                "<Border Background='{DynamicResource MenuBg}' BorderBrush='{DynamicResource MenuEdge}' BorderThickness='1' " +
                                "CornerRadius='{DynamicResource Radius.Float}' Padding='4' MinWidth='200'><StackPanel IsItemsHost='True'/></Border></ControlTemplate>");
                            var copy = new Menu { Template = template, FontSize = 14 };
                            copy.SetResourceReference(Control.ForegroundProperty, "TextMain");
                            copy.SetResourceReference(Control.FontFamilyProperty, "Font.Ui");
                            foreach (var it in items) copy.Items.Add(it);
                            var btn = F<FrameworkElement>("TrimReplaceBtn");
                            var at = btn.TranslatePoint(new Point(0, 0), this);
                            var host = new Border { HorizontalAlignment = HorizontalAlignment.Left, VerticalAlignment = VerticalAlignment.Top, Child = copy };
                            var root = (Grid)Content;
                            Grid.SetRowSpan(host, 9); Grid.SetColumnSpan(host, 9); Panel.SetZIndex(host, 100);
                            root.Children.Add(host);
                            host.UpdateLayout();
                            host.Margin = new Thickness(Math.Max(0, at.X + btn.ActualWidth - host.ActualWidth), Math.Max(0, at.Y - host.ActualHeight - 4), 0, 0);
                            host.UpdateLayout(); Settle();
                            Snap("menu_" + look);
                            root.Children.Remove(host);
                            SetSpeed(1);
                            HuntLog("replacebar " + look + ": " + (bad == 0 ? "all ok" : bad + " FAIL"));
                            After(300, HuntDone);
                        });
                        return;
                    }
                    int w = widths[i++];
                    Width = w; Height = 640;
                    After(500, delegate
                    {
                        var bar = F<FrameworkElement>("TrimBar");
                        var right = (StackPanel)F<FrameworkElement>("TrimSaveBtn").Parent;
                        var dock = (FrameworkElement)right.Parent;
                        var text = F<FrameworkElement>("TrimText");
                        right.Measure(new Size(double.PositiveInfinity, double.PositiveInfinity));
                        double need = right.DesiredSize.Width, room = dock.ActualWidth;
                        var shownButtons = right.Children.OfType<FrameworkElement>().Where(c => c.Visibility == Visibility.Visible).Select(c => ((FrameworkElement)c).Name.Replace("Trim", "").Replace("Btn", "") + " " + (int)((FrameworkElement)c).ActualWidth);
                        var save = F<FrameworkElement>("TrimSaveBtn");
                        var p = save.TranslatePoint(new Point(save.ActualWidth, 0), bar);
                        check(w + " px window: bar " + (int)bar.ActualWidth + ", buttons need " + (int)need + " of " + (int)room + ", title " + (text.Visibility == Visibility.Visible ? (int)text.ActualWidth + " px" : "hidden") +
                            ", hint " + F<FrameworkElement>("TrimHint").Visibility + ", Save clip ends at " + (int)p.X + " | " + string.Join(", ", shownButtons),
                            need <= room + 0.5 && p.X <= bar.ActualWidth - 14 + 0.5 && (text.Visibility != Visibility.Visible || text.ActualWidth >= 24));
                        Snap("bar_" + look + "_" + w);
                        next();
                    });
                };
                After(800, next);
            });
        }

        static string DescribeMenuItems(ContextMenu m)
        {
            return string.Join(" | ", m.Items.OfType<Control>().Select(c =>
            {
                var mi = c as MenuItem;
                if (mi == null) return "---";
                object h = mi.Header;
                var tb = h as TextBlock;
                string text = tb != null ? tb.Text : h is string ? (string)h : h != null ? h.GetType().Name : "";
                return mi.Style == Application.Current.Resources["MenuHeading"] ? "(" + text + ")" : "[" + text + "]";
            }));
        }
    }

    static partial class VideoInfo
    {
        // The times inside an MP4/MOV (mvhd: seconds since 1904; File Explorer's "Media created").
        public static bool MovieTimes(string file, out ulong created, out ulong modified)
        {
            created = modified = 0;
            try
            {
                using (var fs = new FileStream(file, FileMode.Open, FileAccess.Read, FileShare.ReadWrite | FileShare.Delete))
                {
                    long moov, moovEnd, mvhd, mvhdEnd;
                    if (!FindChild(fs, 0, fs.Length, "moov", out moov, out moovEnd) || !FindChild(fs, moov, moovEnd, "mvhd", out mvhd, out mvhdEnd)) return false;
                    return ReadTimes(fs, mvhd, out created, out modified);
                }
            }
            catch { return false; }
        }

        static bool ReadTimes(Stream fs, long box, out ulong created, out ulong modified)
        {
            created = modified = 0;
            fs.Position = box;
            int version = fs.ReadByte();
            var b = new byte[16];
            fs.Position = box + 4;
            int n = version == 1 ? 8 : 4;
            if (fs.Read(b, 0, 2 * n) != 2 * n) return false;
            for (int i = 0; i < n; i++) { created = created << 8 | b[i]; modified = modified << 8 | b[n + i]; }
            return true;
        }

        static void WriteTimes(Stream fs, long box, ulong created, ulong modified)
        {
            fs.Position = box;
            int version = fs.ReadByte();
            int n = version == 1 ? 8 : 4;
            if (n == 4 && (created > uint.MaxValue || modified > uint.MaxValue)) return;
            var b = new byte[16];
            for (int i = 0; i < n; i++) { b[n - 1 - i] = (byte)(created >> (8 * i)); b[2 * n - 1 - i] = (byte)(modified >> (8 * i)); }
            fs.Position = box + 4;
            fs.Write(b, 0, 2 * n);
        }

        // Writes those times into a new file's movie, track and media headers, in place (fixed-size fields).
        public static void WriteMovieTimes(string file, ulong created, ulong modified)
        {
            using (var fs = new FileStream(file, FileMode.Open, FileAccess.ReadWrite, FileShare.None))
            {
                long moov, moovEnd, box, boxEnd;
                if (!FindChild(fs, 0, fs.Length, "moov", out moov, out moovEnd)) return;
                if (FindChild(fs, moov, moovEnd, "mvhd", out box, out boxEnd)) WriteTimes(fs, box, created, modified);
                long pos = moov, size, header;
                string type;
                while (ReadHeader(fs, pos, moovEnd, out size, out type, out header))
                {
                    long trak = pos + header, trakEnd = pos + size;
                    pos += size;
                    if (type != "trak") continue;
                    if (FindChild(fs, trak, trakEnd, "tkhd", out box, out boxEnd)) WriteTimes(fs, box, created, modified);
                    long mdia, mdiaEnd;
                    if (FindChild(fs, trak, trakEnd, "mdia", out mdia, out mdiaEnd) && FindChild(fs, mdia, mdiaEnd, "mdhd", out box, out boxEnd)) WriteTimes(fs, box, created, modified);
                }
                fs.Flush(true);
            }
        }
    }
}
