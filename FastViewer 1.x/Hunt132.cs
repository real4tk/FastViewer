// FastViewer 1.32.0 tests: the right-click menu (--case rightmenu), the zooming trim bar (--case trimzoom) and save
// windows opening next to the file (--case savefolder). All hidden; no real menu or dialog ever shows on the screen.

using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Media;
using System.Windows.Media.Imaging;

namespace FastViewer
{
    partial class ViewerWindow
    {
        // ---- --case rightmenu (folder: photo.jpg, clip.mp4, song.mp3; use --settings <scratch>)
        void HuntRightMenu()
        {
            muted = true;
            int bad = 0;
            Action<string, bool> check = (what, ok) => { if (!ok) bad++; HuntLog(what + (ok ? "" : " FAIL")); };
            Func<bool> rightClick = () =>
            {
                lastStageMenu = null;
                string seen = null;
                var hook = huntMenuHook;
                huntMenuHook = (m, b) => { seen = lastStageMenu; };
                stage.RaiseEvent(new MouseButtonEventArgs(Mouse.PrimaryDevice, Environment.TickCount, MouseButton.Right) { RoutedEvent = UIElement.MouseRightButtonDownEvent, Source = stage });
                var up = new MouseButtonEventArgs(Mouse.PrimaryDevice, Environment.TickCount, MouseButton.Right) { RoutedEvent = UIElement.MouseRightButtonUpEvent, Source = stage };
                stage.RaiseEvent(up);
                huntMenuHook = hook;
                return seen != null && seen.Length > 0;
            };
            var setCount = typeof(MouseButtonEventArgs).GetProperty("ClickCount").GetSetMethod(true);
            Action<bool> left = down =>
            {
                var a = new MouseButtonEventArgs(Mouse.PrimaryDevice, Environment.TickCount, MouseButton.Left) { RoutedEvent = down ? UIElement.MouseLeftButtonDownEvent : UIElement.MouseLeftButtonUpEvent, Source = stage };
                setCount.Invoke(a, new object[] { 1 });
                holdTestPressed = down;
                stage.RaiseEvent(a);
            };
            var steps = new List<Action<Action>>();
            steps.Add(next => HuntOpen("photo.jpg", () =>
            {
                check("photo: right-click opens a menu", rightClick());
                string expected = DescribeMenu(ChosenItems(false, TopMenuItem).Concat(HiddenButtonItems(false)));
                HuntLog("  photo menu: " + lastStageMenu);
                check("photo: same items and order as the top \"...\" menu, then Settings", lastStageMenu.StartsWith(expected) && lastStageMenu.EndsWith("Settings"));
                // Your own order and hidden items.
                var savedOrder = topMenuOrder.ToList();
                topMenuOrder.Remove("info"); topMenuOrder.Insert(0, "info"); topMenuHidden.Add("delete");
                rightClick();
                HuntLog("  with File info moved first and Delete off: " + lastStageMenu);
                check("photo: follows the order from Settings > Buttons", lastStageMenu.StartsWith("File info") || lastStageMenu.Contains("View | File info"));
                check("photo: hidden item left out", !lastStageMenu.Contains("Delete"));
                topMenuOrder = savedOrder; topMenuHidden.Clear();
                // Zoomed in and panning: the press belongs to the pan.
                SetZoom(3, StageCenter());
                After(400, () =>
                {
                    check("photo zoomed in: right-click still opens it", rightClick());
                    left(true);
                    check("photo zoomed in, panning with the left button: no menu", !rightClick() && panning);
                    left(false);
                    check("photo after letting go: menu again", rightClick());
                    SetZoom(1, StageCenter());
                    // A press that started elsewhere and was let go over the photo.
                    lastStageMenu = null;
                    stage.RaiseEvent(new MouseButtonEventArgs(Mouse.PrimaryDevice, Environment.TickCount, MouseButton.Right) { RoutedEvent = UIElement.MouseRightButtonUpEvent, Source = stage });
                    check("photo: a release without a press here opens nothing", string.IsNullOrEmpty(lastStageMenu));
                    next();
                });
            }));
            steps.Add(next => HuntOpen("clip.mp4", () =>
            {
                if (!playing) TogglePlay();
                check("video: right-click opens a menu", rightClick());
                HuntLog("  video menu: " + lastStageMenu);
                string videoPart = DescribeMenu(ChosenItems(true, VideoMenuItem));
                check("video: starts with the video \"...\" menu in its order", lastStageMenu.StartsWith(videoPart));
                check("video: File and View beside it", lastStageMenu.Contains("File > [") && lastStageMenu.Contains("View > ["));
                int crops = lastStageMenu.Split(new[] { "Crop..." }, StringSplitOptions.None).Length - 1;
                check("video: Crop only once (it's in both menus), found " + crops, crops == 1);
                check("video: still playing after the right-click", playing);
                videoMenuHidden.Add("trim"); videoMenuOrder.Remove("repeat"); videoMenuOrder.Insert(0, "repeat");
                rightClick();
                HuntLog("  with Trim off and Repeat first: " + lastStageMenu);
                check("video: follows the video menu's order and hidden items", lastStageMenu.StartsWith("Repeat") && !lastStageMenu.Contains("Trim..."));
                videoMenuHidden.Clear(); videoMenuOrder = VideoChoices.Select(c => c.Id).ToList();
                // Hold for 2x: pressed, then held, then let go.
                left(true);
                check("video, left button pressed (may become a hold): no menu", !rightClick());
                After(600, () =>
                {
                    check("video, holding for 2x: holding " + holding + ", speed " + speed, holding && Math.Abs(speed - 2) < 0.01);
                    check("video, right-click during the hold: no menu", !rightClick());
                    check("video, the hold goes on after it: holding " + holding + ", speed " + speed, holding && Math.Abs(speed - 2) < 0.01);
                    left(false);
                    After(300, () =>
                    {
                        check("video, let go: back to " + speed + "x, playing " + playing, !holding && Math.Abs(speed - 1) < 0.01 && playing);
                        check("video after the hold: menu again", rightClick());
                        StartTrim();
                        After(300, () =>
                        {
                            check("trimming: no menu (the trim bar has its own)", !rightClick());
                            EndTrim();
                            After(300, next);
                        });
                    });
                });
            }));
            steps.Add(next => HuntOpen("song.mp3", () =>
            {
                check("music: right-click opens a menu", rightClick());
                HuntLog("  music menu: " + lastStageMenu);
                check("music: Change cover in it", lastStageMenu.Contains("Change cover"));
                check("music: no picture items (Trim, Crop, frames)", !lastStageMenu.Contains("Trim...") && !lastStageMenu.Contains("Crop...") && !lastStageMenu.Contains("Copy frame"));
                next();
            }));
            steps.Add(next =>
            {
                OpenGrid();
                After(400, () => { check("grid open: no menu from the photo underneath", !rightClick()); CloseGrid(); After(300, next); });
            });
            RunSteps(steps, () => { HuntLog("rightmenu: " + (bad == 0 ? "all ok" : bad + " FAIL")); HuntDone(); });
        }

        void RunSteps(List<Action<Action>> steps, Action done)
        {
            int i = 0;
            Action go = null;
            go = () => { if (i >= steps.Count) { done(); return; } steps[i++](() => Dispatcher.BeginInvoke(go)); };
            After(300, go);
        }

        // ---- --case trimzoom (folder: frames.mp4, each frame's number in its colour: see the test notes; long.mp4 optional)
        // Drags a handle the way a hand would (simulated mouse moves on a timer): holding still zooms in step by step to
        // single frames; checks that the handle doesn't jump at a step, that a filmstrip picture is one frame wide and shows
        // the frame the viewer shows, that moving one picture moves one frame, that a fast move zooms out, that the bar
        // scrolls at its ends, and that letting go goes back to the whole video.
        void HuntTrimZoom()
        {
            muted = true;
            string name = huntPattern != null && huntPattern != "mixed" ? huntPattern : "frames.mp4";
            int bad = 0;
            Action<string, bool> check = (what, ok) => { if (!ok) bad++; HuntLog(what + (ok ? "" : " FAIL")); };
            HuntOpen(name, () =>
            {
                if (playing) TogglePlay();
                StartTrim();
                var track = F<FrameworkElement>("TrimTrack");
                double fs = TrimFrameSeconds, length = TrimLength;
                HuntLog(name + ": " + length.ToString("0.000") + " s, frame " + (fs * 1000).ToString("0.00") + " ms, bar " + track.ActualWidth.ToString("0") + " px, " +
                    F<System.Windows.Controls.Primitives.UniformGrid>("TrimFrames").Columns + " pictures, finest span " + ZoomFinestSpan.ToString("0.000") + " s, steps " + ZoomMaxLevel);
                After(1500, () =>
                {
                    // Take hold of the start handle, near the middle of the video.
                    SetTrimEnd('A', length * 0.4, true);
                    double x = TrimX(loopA.Value.TotalSeconds) + 4;
                    trimDrag = 'A'; trimActive = 'A'; trimGrab = 4;
                    TrimZoomBegin(x);
                    double startX = TrimX(loopA.Value.TotalSeconds);
                    var levels = new List<string>();
                    double worstJump = 0;
                    var watch = System.Diagnostics.Stopwatch.StartNew();
                    // Hold still (with a tiny tremble, as a hand does) for up to 3 s, watching every step.
                    var timer = new System.Windows.Threading.DispatcherTimer { Interval = TimeSpan.FromMilliseconds(16) };
                    int lastLevel = 0;
                    int n = 0;
                    timer.Tick += delegate
                    {
                        n++;
                        double tremble = (n % 20 < 10 ? 0.4 : -0.4);
                        TrimZoomMoved(x + tremble);
                        TrimDragTo(x + tremble);
                        double hx = TrimX(loopA.Value.TotalSeconds);
                        if (!TrimSingleFrames) worstJump = Math.Max(worstJump, Math.Abs(hx - startX)); // (at single frames the handle snaps to the frame edge)
                        if (trimZoomLevel != lastLevel) { levels.Add(trimZoomLevel + " at " + watch.ElapsedMilliseconds + " ms"); lastLevel = trimZoomLevel; }
                        if (trimZoomLevel < ZoomMaxLevel && watch.ElapsedMilliseconds < 4000) return;
                        timer.Stop();
                        After(700, () =>
                        {
                            HuntLog("held still: steps " + string.Join(", ", levels) + "; bar shows " + TrimViewSpan.ToString("0.000") + " s from " + TrimViewStart.ToString("0.000") +
                                "; handle moved at most " + worstJump.ToString("0.0") + " px on screen while zooming");
                            check("held still: reached single frames (step " + trimZoomLevel + " of " + ZoomMaxLevel + ")", trimZoomLevel == ZoomMaxLevel && ZoomMaxLevel > 0);
                            check("the handle stayed under the mouse through the zoom (" + worstJump.ToString("0.0") + " px)", worstJump < 3);
                            check("each picture is one frame (" + zoomTileFrames + ")", zoomTileFrames == 1);
                            check("hint says single frames: '" + F<TextBlock>("TrimHint").Text + "'", F<TextBlock>("TrimHint").Text.StartsWith("Single frames"));
                            check("map line shows: opacity " + F<FrameworkElement>("TrimZoomMap").Opacity.ToString("0.00"), F<FrameworkElement>("TrimZoomMap").Opacity > 0.5);
                            HuntLog("frames read: " + lastZoomRead + ", " + zoomFrames.Count + " kept");
                            double tileW = TrimTileWidth * (TrimViewSpan / ZoomFinestSpan);
                            // Move one picture to the right, three times: one frame each.
                            var frameNos = new List<long>();
                            Action afterMoves = null;
                            frameNos.Add(FirstKept(fs));
                            int moves = 0;
                            Action stepRight = null;
                            stepRight = () =>
                            {
                                // One picture to the right in ~300 ms (about 290 pixels a second: a hand moving on carefully).
                                double from = x, to = x + TrimTileWidth;
                                int ticks = 0;
                                var mover = new System.Windows.Threading.DispatcherTimer { Interval = TimeSpan.FromMilliseconds(16) };
                                mover.Tick += delegate
                                {
                                    ticks++;
                                    x = from + (to - from) * Math.Min(1, ticks / 19.0);
                                    TrimZoomMoved(x); TrimDragTo(x);
                                    if (ticks < 19) return;
                                    mover.Stop();
                                    frameNos.Add(FirstKept(fs));
                                    if (++moves < 3) { After(150, stepRight); return; }
                                    afterMoves();
                                };
                                mover.Start();
                            };
                            afterMoves = () =>
                            {
                                var diffs = frameNos.Zip(frameNos.Skip(1), (p, q) => q - p).ToList();
                                check("moving one picture moves one frame: first kept frames " + string.Join(" -> ", frameNos) + ", still at step " + trimZoomLevel, diffs.All(d => d == 1) && trimZoomLevel == ZoomMaxLevel);
                                After(900, () => CheckTileMatchesViewer(fs, check, () =>
                                {
                                    // Near the right end: the bar scrolls on.
                                    double before = TrimViewStart;
                                    x = track.ActualWidth - TrimHandle - 6;
                                    TrimZoomMoved(x); TrimDragTo(x);
                                    After(600, () =>
                                    {
                                        check("held near the right end: the bar scrolled on " + (TrimViewStart - before).ToString("0.000") + " s, handle at " + loopA.Value.TotalSeconds.ToString("0.000") + " s", TrimViewStart > before + fs);
                                        // A fast move: one step out.
                                        int was = trimZoomLevel;
                                        for (int k = 0; k < 8; k++) { System.Threading.Thread.Sleep(8); TrimZoomMoved(x - k * 20); }
                                        x -= 140; TrimDragTo(x);
                                        After(120, () =>
                                        {
                                            check("a fast move zooms out: step " + was + " -> " + trimZoomLevel, trimZoomLevel < was);
                                            // Let go.
                                            char h = trimDrag; trimDrag = '\0';
                                            TrimSeek(trimHeadAt, true);
                                            PlaceTrim();
                                            TrimZoomEnd(h);
                                            After(800, () =>
                                            {
                                                check("let go: whole video again (step " + trimZoomLevel + ", zoomed " + TrimZoomed + "), strip " + F<FrameworkElement>("TrimZoomFrames").Visibility + ", hint '" + F<TextBlock>("TrimHint").Text + "'",
                                                    trimZoomLevel == 0 && !TrimZoomed && F<FrameworkElement>("TrimZoomFrames").Visibility == Visibility.Collapsed && F<TextBlock>("TrimHint").Text == TrimHintText);
                                                double ax = TrimX(loopA.Value.TotalSeconds);
                                                check("the handle is drawn where its time is: " + ax.ToString("0.0") + " px", ax >= TrimHandle - 0.5 && ax <= track.ActualWidth - TrimHandle + 0.5);
                                                HuntLog("trim zoom steps taken: " + trimZoomSteps);
                                                SnapTrim("trimzoom_end");
                                                EndTrim();
                                                HuntLog("trimzoom: " + (bad == 0 ? "all ok" : bad + " FAIL"));
                                                HuntDone();
                                            });
                                        });
                                    });
                                }));
                            };
                            SnapTrim("trimzoom_frames");
                            After(150, stepRight);
                        });
                    };
                    timer.Start();
                });
            });
        }

        // The picture under the handle shows the frame the viewer shows there (frames.mp4 codes each frame's number in its colour).
        void CheckTileMatchesViewer(double fs, Action<string, bool> check, Action then)
        {
            double t = loopA.Value.TotalSeconds;
            long expect = FirstKept(fs);
            TrimSeek(t, true);
            After(500, () =>
            {
                long viewer = -1, tile = -1;
                try { viewer = FrameNumberIn(FrameAsShown(shown)); } catch (Exception ex) { HuntLog("viewer frame: " + ex.Message); }
                BitmapSource pic;
                if (zoomFrames.TryGetValue(expect, out pic)) tile = FrameNumberIn(pic);
                bool coded = viewer >= 0 && tile >= 0;
                HuntLog("start handle at " + t.ToString("0.0000") + " s (player at " + VideoAt(shown).TotalSeconds.ToString("0.0000") + ", playing " + playing + "): first kept frame " + expect + "; the viewer shows frame " + viewer + ", the strip's picture right of the handle shows frame " + tile);
                if (coded) check("strip picture = viewer frame = first kept frame", viewer == expect && tile == expect);
                else HuntLog("(no frame numbers in this file's colours: not checked)");
                // Save frames expect .. expect+19 (end handle snapped after frame expect+19): check them with ffmpeg afterwards.
                double endT = SnapToFrameEdge('B', (expect + 20) * fs);
                string clip = Path.Combine(snapDir, "clip.mp4");
                RunConversion(shown.File, clip, loopA.Value, TimeSpan.FromSeconds(endT), "test");
                Until(() => !converting, 30000, () =>
                {
                    HuntLog("saved clip.mp4 from the start handle to the end handle snapped after frame " + (expect + 19) + ": expect frames " + expect + " to " + (expect + 19) + " (" + (File.Exists(clip) ? new FileInfo(clip).Length + " bytes" : "missing") + ")");
                    then();
                });
            });
        }

        long FirstKept(double fs) { return (long)Math.Round((loopA.Value.TotalSeconds + 0.0004) / fs); } // (the start handle sits just before it)

        // frames.mp4: red = (n % 16) * 16 + 8, green = (n / 16 % 16) * 16 + 8, blue 128 (the middle pixel).
        static long FrameNumberIn(BitmapSource b)
        {
            var c = new FormatConvertedBitmap(b, PixelFormats.Bgra32, null, 0);
            int w = c.PixelWidth, h = c.PixelHeight;
            var px = new byte[4];
            c.CopyPixels(new Int32Rect(w / 2, h / 2, 1, 1), px, 4, 0);
            int r = px[2], g = px[1], bl = px[0];
            if (Math.Abs(bl - 128) > 24) return -1;
            int lo = (int)Math.Round((r - 8) / 16.0), hi = (int)Math.Round((g - 8) / 16.0);
            if (lo < 0 || lo > 15 || hi < 0 || hi > 15) return -1;
            return hi * 16 + lo;
        }

        void SnapTrim(string name) { Settle(); Snap(name); } // (the window as drawn, PrintWindow)

        // ---- --case framemap (frames.mp4): which frame the strip reader and the viewer give for the middle of frame n.
        void HuntFrameMap()
        {
            muted = true;
            HuntOpen("frames.mp4", () =>
            {
                if (playing) TogglePlay();
                double fs = shown.FrameSeconds;
                var ns = new long[] { 0, 1, 2, 3, 4, 104, 105, 106, 107 };
                var got = new List<string>();
                VideoConverter.FramesTrace = line => got.Add(line);
                var nums = new long[ns.Length];
                VideoConverter.FramesAt(shown.File, l => ns.Select(n => (n + 0.5) * fs).ToArray(), fs, 48, 0, (i, w, h, px) =>
                {
                    var bmp = BitmapSource.Create(w, h, 96, 96, PixelFormats.Bgr32, null, px, w * 4);
                    nums[i] = FrameNumberIn(bmp);
                }, new CancelFlag());
                VideoConverter.FramesTrace = null;
                foreach (var g in got) HuntLog("  reader: " + g);
                for (int i = 0; i < ns.Length; i++) HuntLog("strip reader, middle of frame " + ns[i] + ": shows frame " + nums[i]);
                int k = 0;
                Action next = null;
                next = () =>
                {
                    if (k == ns.Length)
                    {
                        // Seeks while paused, as a dragged trim handle makes them: small steps, then a hair before a frame edge.
                        k++;
                        var plan = new List<Tuple<string, double>>();
                        plan.Add(Tuple.Create("far jump to just before frame 99", 99 * fs - 0.0004));
                        for (int j = 0; j < 8; j++) plan.Add(Tuple.Create("step", (95 + j * 0.5) * fs));
                        plan.Add(Tuple.Create("steps, then just before frame 99", 99 * fs - 0.0004));
                        plan.Add(Tuple.Create("a little back, just before frame 98", 98 * fs - 0.0004));
                        plan.Add(Tuple.Create("forward, just before frame 101", 101 * fs - 0.0004));
                        plan.Add(Tuple.Create("just before frame 102 (end-handle style: frame 101 shown)", 102 * fs - 0.001));
                        VideoConverter.FrameReader.Tracing = true;
                        int q = 0;
                        Action seekNext = null;
                        seekNext = () =>
                        {
                            if (q >= plan.Count) { next(); return; }
                            var p = plan[q++];
                            shown.Video.Position = TimeSpan.FromTicks((long)Math.Round(p.Item2 * 1e7));
                            After(p.Item1 == "step" ? 40 : 700, () =>
                            {
                                if (p.Item1 == "step") HuntLog("  step to " + p.Item2.ToString("0.0000") + ": " + shown.Video.Debug());
                            }); After(p.Item1 == "step" ? 41 : 701, () =>
                            {
                                if (p.Item1 != "step")
                                {
                                    long v = -1;
                                    try { v = FrameNumberIn(FrameAsShown(shown)); } catch { }
                                    HuntLog("paused seek, " + p.Item1 + " (" + p.Item2.ToString("0.0000") + " s): shows frame " + v + "  [" + shown.Video.Debug() + "]");
                                }
                                seekNext();
                            });
                        };
                        seekNext();
                        return;
                    }
                    if (k > ns.Length)
                    {
                        // A clip saved from the middle of frame 106 to the middle of frame 130 (check its first frame with ffmpeg).
                        string clip = Path.Combine(snapDir, "clip from 106.mp4");
                        RunConversion(shown.File, clip, TimeSpan.FromSeconds(106.5 * fs), TimeSpan.FromSeconds(130.5 * fs), "test");
                        Until(() => !converting, 30000, () => { HuntLog("saved " + clip + " (" + (File.Exists(clip) ? new FileInfo(clip).Length + " bytes" : "missing") + ")"); HuntDone(); });
                        return;
                    }
                    long n = ns[k++];
                    SeekTo((n + 0.5) * fs);
                    After(600, () =>
                    {
                        long v = -1;
                        try { v = FrameNumberIn(FrameAsShown(shown)); } catch { }
                        HuntLog("viewer at the middle of frame " + n + " (" + ((n + 0.5) * fs).ToString("0.0000") + " s, position " + VideoAt(shown).TotalSeconds.ToString("0.0000") + "): shows frame " + v);
                        next();
                    });
                };
                next();
            });
        }

        // ---- --case savefolder: the save window opens in the folder asked for, whatever Windows remembers.
        // The dialogs open on a desktop of the test's own (made here, never switched to), so nothing shows on the screen.
        [System.Runtime.InteropServices.DllImport("user32.dll", CharSet = System.Runtime.InteropServices.CharSet.Unicode)]
        static extern IntPtr CreateDesktop(string name, IntPtr device, IntPtr mode, int flags, uint access, IntPtr security);
        [System.Runtime.InteropServices.DllImport("user32.dll")] static extern bool SetThreadDesktop(IntPtr desktop);
        delegate bool EnumWin132(IntPtr h, IntPtr l);
        [System.Runtime.InteropServices.DllImport("user32.dll")] static extern bool EnumThreadWindows(uint thread, EnumWin132 f, IntPtr l);
        [System.Runtime.InteropServices.DllImport("user32.dll")] static extern bool EnumChildWindows(IntPtr parent, EnumWin132 f, IntPtr l);
        [System.Runtime.InteropServices.DllImport("user32.dll", CharSet = System.Runtime.InteropServices.CharSet.Unicode)] static extern int GetClassName(IntPtr h, System.Text.StringBuilder s, int n);
        [System.Runtime.InteropServices.DllImport("user32.dll", CharSet = System.Runtime.InteropServices.CharSet.Unicode)] static extern IntPtr SendMessage(IntPtr h, int m, IntPtr w, System.Text.StringBuilder l);
        [System.Runtime.InteropServices.DllImport("user32.dll")] static extern bool PostMessage(IntPtr h, int m, IntPtr w, IntPtr l);
        [System.Runtime.InteropServices.DllImport("kernel32.dll", EntryPoint = "GetCurrentThreadId")] static extern uint GetCurrentThreadId132();

        void HuntSaveFolder()
        {
            string a = Path.Combine(snapDir, "folder A"), b = Path.Combine(snapDir, "folder B"), c = Path.Combine(snapDir, "folder C with ü");
            foreach (var d in new[] { a, b, c }) Directory.CreateDirectory(d);
            Action<string> log = text => Dispatcher.Invoke(new Action(delegate { HuntLog(text); }));
            var thread = new System.Threading.Thread(delegate()
            {
                IntPtr desk = CreateDesktop("FastViewerTest" + System.Diagnostics.Process.GetCurrentProcess().Id, IntPtr.Zero, IntPtr.Zero, 0, 0x10000000, IntPtr.Zero);
                if (desk == IntPtr.Zero || !SetThreadDesktop(desk)) { log("no desktop of its own (" + System.Runtime.InteropServices.Marshal.GetLastWin32Error() + "): not run FAIL"); Dispatcher.BeginInvoke(new Action(HuntDone)); return; }
                log("desktop: " + FileDialogs.DesktopDescription() + ", hidden " + FileDialogs.TestDesktopHidden());
                int bad = 0;
                string seen = null;
                FileDialogs.TestFolderShown = p => seen = p;
                try
                {
                    foreach (var pair in new[] { Tuple.Create(true, a), Tuple.Create(true, b), Tuple.Create(true, a), Tuple.Create(false, c), Tuple.Create(true, c), Tuple.Create(false, b) })
                    {
                        seen = null;
                        string got = pair.Item1 ? FileDialogs.Save(null, "Save video", pair.Item2, "clip (clip).mp4", ".mp4", "MP4 video|*.mp4")
                                                : FileDialogs.Open(null, "Choose subtitles", pair.Item2, "Subtitles (*.srt, *.vtt)|*.srt;*.vtt|All files|*.*");
                        bool ok = seen != null && string.Equals(Path.GetFullPath(seen).TrimEnd('\\'), Path.GetFullPath(pair.Item2).TrimEnd('\\'), StringComparison.OrdinalIgnoreCase) && got == null && FileDialogs.LastWay == "own";
                        if (!ok) bad++;
                        log((pair.Item1 ? "save" : "open") + " window asked for " + Path.GetFileName(pair.Item2) + ": opened in " + (seen ?? "(never reported)") + ", way " + FileDialogs.LastWay + (ok ? "" : " FAIL"));
                    }
                }
                catch (Exception ex) { bad++; log("error: " + ex.Message + " FAIL"); }
                finally { FileDialogs.TestFolderShown = null; }
                log("savefolder: " + (bad == 0 ? "all ok" : bad + " FAIL"));
                Dispatcher.BeginInvoke(new Action(HuntDone));
            });
            thread.SetApartmentState(System.Threading.ApartmentState.STA);
            thread.IsBackground = true;
            thread.Start();
        }
    }
}
