// FastViewer 1.33.0 test: no frame of background when leaving (or entering) the mini player (--case miniflash).
//
// --hunt <out> --case miniflash [--front] (--settings with the look; start file: a video): 8 times into the mini player
// and back, first from a normal window, then from a maximized one, playing and paused. A thread watches the window at
// 1 ms the whole time and logs every change of: FastViewer's client size, its window region (none = Windows paints its
// frame colour behind the see-through video hole), the video window's size and whether it is shown, and where the last
// picture was placed. Per change of mode it reports how long the window showed a size the video wasn't placed for yet,
// how long the region was missing while the video was up, and whether the video window was hidden.
// With --front the screen is recorded as in --case switchflash (SwitchRecorder): one frame of one colour fails it.

using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Runtime.InteropServices;
using System.Threading;
using System.Windows;
using System.Windows.Interop;

namespace FastViewer
{
    partial class ViewerWindow
    {
        [DllImport("user32.dll", EntryPoint = "GetClientRect")] static extern bool MfClientRect(IntPtr h, out MfRect r);
        [DllImport("user32.dll", EntryPoint = "GetWindowRect")] static extern bool MfWindowRect(IntPtr h, out MfRect r);
        [DllImport("user32.dll", EntryPoint = "SendMessageW")] static extern IntPtr MfSend(IntPtr h, int msg, IntPtr wp, IntPtr lp);
        static IntPtr MfPoint(int x, int y) { return (IntPtr)(((y & 0xFFFF) << 16) | (x & 0xFFFF)); }
        [DllImport("user32.dll", EntryPoint = "IsWindowVisible")] static extern bool MfVisible(IntPtr h);
        [DllImport("user32.dll", EntryPoint = "GetWindowRgnBox")] static extern int MfRegion(IntPtr h, out MfRect r);
        [DllImport("user32.dll", EntryPoint = "GetForegroundWindow")] static extern IntPtr MfForeground();
        [DllImport("winmm.dll", EntryPoint = "timeBeginPeriod")] static extern int MfTimerOn(int ms);
        [DllImport("winmm.dll", EntryPoint = "timeEndPeriod")] static extern int MfTimerOff(int ms);
        [StructLayout(LayoutKind.Sequential)] struct MfRect { public int Left, Top, Right, Bottom; }

        // One look at the window (from the watching thread).
        struct MfState
        {
            public int CW, CH, Region, VW, VH; public bool VUp; public long PlacedAt, Now; public string Text;
        }

        void HuntMiniFlash()
        {
            int bad = 0;
            Action<string, bool> check = (what, ok) => { if (!ok) bad++; HuntLog(what + (ok ? "" : " FAIL")); };
            IntPtr hwnd = new WindowInteropHelper(this).Handle;
            var back = VideoBack.For(this);
            SwitchRecorder rec = null;

            HuntLog("window " + WindowState + " " + ActualWidth + "x" + ActualHeight + "; look " + Looks.Current.Id + ", see-through " + seeThrough + (testInFront ? ", recording the screen" : ", hidden"));

            // The watching thread: every change, with the time in ms.
            var clock = Stopwatch.StartNew();
            TraceClock = clock; Trace = new List<string>();
            if (testInFront)
            {
                rec = new SwitchRecorder(hwnd, snapDir) { Follow = true, Clock = clock, JudgeFrom = 1500 }; // (the first change comes at ~2.2 s)
                if (Environment.GetCommandLineArgs().Contains("--dump-frames"))
                {
                    // The window's whole area and 40 px around it, every frame around each change (diagnosis).
                    MfRect wr; MfWindowRect(hwnd, out wr);
                    rec.HasDumpArea = true; rec.DumpL = wr.Left - 40; rec.DumpT = wr.Top - 40; rec.DumpR = wr.Right + 40; rec.DumpB = wr.Bottom + 40;
                }
                rec.Start();
            }
            var events = new List<KeyValuePair<double, MfState>>();
            bool stop = false, activeSeen = false;
            var watch = new Thread(delegate()
            {
                MfTimerOn(1);
                string last = null;
                while (!stop)
                {
                    var st = new MfState();
                    MfRect c, v, g;
                    MfClientRect(hwnd, out c); st.CW = c.Right; st.CH = c.Bottom;
                    int kind = MfRegion(hwnd, out g); // 0 error = no region, 2 simple, 3 complex
                    st.Region = kind == 0 ? 0 : kind == 1 ? 4 : g.Right >= 32767 ? 1 : kind == 2 ? 2 : 3; // (1 = an empty region: nothing of the window shows)
                    IntPtr vh = back.VideoHandle;
                    st.VUp = vh != IntPtr.Zero && MfVisible(vh);
                    if (vh != IntPtr.Zero) { MfWindowRect(vh, out v); st.VW = v.Right - v.Left; st.VH = v.Bottom - v.Top; }
                    st.PlacedAt = OwnVideo.PlacedAt; st.Now = Stopwatch.GetTimestamp();
                    if (!testInFront && MfForeground() == hwnd) activeSeen = true;
                    st.Text = st.CW + "x" + st.CH + " region " + new[] { "none", "big", "rect", "shaped", "EMPTY" }[st.Region] + (st.Region >= 2 ? " (" + g.Left + "," + g.Top + "," + g.Right + "," + g.Bottom + ")" : "") + " video " + (st.VUp ? st.VW + "x" + st.VH : "hidden") + " placed " + st.PlacedAt;
                    if (st.Text != last) { last = st.Text; lock (events) events.Add(new KeyValuePair<double, MfState>(clock.Elapsed.TotalMilliseconds, st)); }
                    Thread.Sleep(1);
                }
                MfTimerOff(1);
            }) { IsBackground = true, Name = "mini watch" };
            watch.Start();

            var steps = new List<string>();
            // (Maximizing activates the window: only with --front, never in a hidden run on the user's desktop.)
            foreach (var max in testInFront ? new[] { false, true } : new[] { false })
                foreach (var play in new[] { true, false })
                    for (int i = 0; i < 2; i++) { steps.Add((max ? "max" : "normal") + (play ? " playing" : " paused") + " in"); steps.Add("out"); }
            steps.Add("normal playing in"); steps.Add("next"); steps.Add("out"); // (another video chosen in the mini player)
            int at = 0;
            var marks = new List<KeyValuePair<double, string>>();
            int pre0 = OwnVideo.PrePlaced;
            int hitBad = 0;
            string startedOn = null;
            var steps2 = new List<double>(); VideoBack.StepMs = -1;
            Action next = null;
            next = delegate
            {
                if (at >= steps.Count)
                {
                    stop = true;
                    watch.Join(500);
                    if (rec != null) rec.Stop();
                    Report(events, marks, check);
                    if (rec != null)
                    {
                        HuntLog("screen: " + rec.Summary);
                        check("  no frame of one colour on the screen", rec.Ran && rec.Flat == 0);
                        // ("Mostly one colour" also counts whatever is behind the window where it is going: a dark desktop. Only a hint;
                        // with --dump-frames the dumps are judged strictly below.)
                        if (rec.HasDumpArea)
                        {
                            double wi, wo; string notes; int mixed;
                            int odd = SwitchRecorder.NewPixelFrames(rec.OutDir, 0.10, out wi, out wo, out notes, out mixed);
                            HuntLog("  (pixels that are neither the picture before nor after: worst going in " + (wi * 100).ToString("0.0") + "%, coming out " + (wo * 100).ToString("0.0") + "%" + (notes.Length > 0 ? ": " + notes : "") + ")");
                            check("  no dark or empty frame going in or coming out (no saved frame over 10% new pixels; 1.32.1: 78-90%)", odd == 0);
                            check("  no frame half old, half new, e.g. the window grown with the stage still showing what was behind (" + mixed + "; 1.32.1 coming out: 7-8)", mixed == 0);
                        }
                        check("  the recording saw the window (frames " + rec.Frames + ", covered " + rec.Covered + ")", rec.Frames > 100 && rec.Covered < rec.Frames / 5);
                    }
                    if (!testInFront) check("  the hidden test window never became the active window (ACTIVE " + activeSeen + ")", !activeSeen);
                    HuntLog("picture placed right before the video window's resize, placing took: " + string.Join(", ", steps2.Where(x => x != -2).Select(x => x < 0 ? "-" : x.ToString("0.00") + " ms")));
                    check("  every change: the picture placed in the resize step itself, in under 0.5 ms (the very first, with its warm-up, under 2 ms)",
                        steps2.Where(x => x != -2).Select((x, i) => x >= 0 && x < (i == 0 ? 2 : 0.5)).All(ok => ok));
                    check("  in the mini player the caption strip is window inside and the corners resize (" + hitBad + " wrong)", hitBad == 0);
                    HuntLog("placed in the same step as the window: " + (OwnVideo.PrePlaced - pre0) + " times for " + marks.Count + " changes (more than one when Windows sizes in steps)");
                    HuntLog("miniflash: " + (bad == 0 ? "all ok" : bad + " FAIL"));
                    HuntDone();
                    return;
                }
                string s = steps[at++];
                if (s.EndsWith(" in"))
                {
                    if (shown != null) startedOn = shown.File;
                    bool max = s.StartsWith("max"), play = s.Contains("playing");
                    if (max != (WindowState == WindowState.Maximized)) WindowState = max ? WindowState.Maximized : WindowState.Normal;
                    if (play != playing) TogglePlay();
                    HuntLog("(getting ready for " + s + " at " + clock.Elapsed.TotalMilliseconds.ToString("0") + " ms)");
                    After(700, delegate
                    {
                        marks.Add(new KeyValuePair<double, string>(clock.Elapsed.TotalMilliseconds, "into the mini player (" + s.Substring(0, s.Length - 3) + ")"));
                        if (rec != null) rec.Dump(marks.Count.ToString("00") + "in");
                        ToggleMini();
                        steps2.Add(VideoBack.StepMs); VideoBack.StepMs = -1;
                        {
                            // The caption strip in the mini player: window inside (1), the top-left corner: a resize edge (13).
                            MfRect w; MfWindowRect(hwnd, out w);
                            int top = (int)MfSend(hwnd, 0x84, IntPtr.Zero, MfPoint((w.Left + w.Right) / 2, w.Top + 20)).ToInt64();
                            int corner = (int)MfSend(hwnd, 0x84, IntPtr.Zero, MfPoint(w.Left + 1, w.Top + 1)).ToInt64();
                            if (top != 1 || corner != 13) hitBad++;
                            HuntLog("  (mini player: the caption strip answers " + top + ", the top-left corner " + corner + ")");
                        }
                        HuntLog("  (entering: moved " + EnterMovedMs.ToString("0.0") + " ms and drawn " + EnterDrawnMs.ToString("0.0") + " ms after the screen was drawn)");
                        foreach (var t in Trace) HuntLog("    " + t);
                        Trace.Clear();
                        After(1200, next);
                    });
                }
                else if (s == "next")
                {
                    marks.Add(new KeyValuePair<double, string>(clock.Elapsed.TotalMilliseconds, "next video in the mini player"));
                    Go(1);
                    steps2.Add(-2);
                    After(1500, next);
                }
                else
                {
                    marks.Add(new KeyValuePair<double, string>(clock.Elapsed.TotalMilliseconds, "out of the mini player" + (shown != null && shown.File != startedOn ? " (another video)" : "")));
                    if (rec != null) rec.Dump(marks.Count.ToString("00") + "out");
                    Trace.Clear();
                    ToggleMini();
                    steps2.Add(VideoBack.StepMs); VideoBack.StepMs = -1;
                    After(1200, next);
                }
            };
            After(1500, next);
        }

        // Per change of mode: the window's steps until the video sat right again.
        void Report(List<KeyValuePair<double, MfState>> events, List<KeyValuePair<double, string>> marks, Action<string, bool> check)
        {
            int stale = 0, noRegion = 0, hidden = 0;
            for (int m = 0; m < marks.Count; m++)
            {
                double from = marks[m].Key, to = m + 1 < marks.Count ? marks[m + 1].Key : double.MaxValue;
                var seen = events.Where(e => e.Key >= from - 1 && e.Key < Math.Min(to, from + 600)).ToList();
                var before = events.LastOrDefault(e => e.Key < from - 1);
                HuntLog(marks[m].Value + ": (at " + marks[m].Key.ToString("0") + " ms)");
                if (before.Value.Text != null) HuntLog(string.Format("  {0,7:0.0} ms  (before) {1}", 0.0, before.Value.Text));
                foreach (var e in seen) HuntLog(string.Format("  {0,7:0.0} ms  {1}", e.Key - from, e.Value.Text));
                // A size the picture wasn't placed for yet: the video window's size changed and no placement came with or after it (while the
                // video is up); a region missing while the video is up; the video window hidden.
                double staleMs = 0, noRegionMs = 0; bool wasHidden = false;
                var all = new List<KeyValuePair<double, MfState>>();
                if (before.Value.Text != null) all.Add(new KeyValuePair<double, MfState>(from, before.Value));
                all.AddRange(seen);
                long placedBefore = before.Value.Text != null ? before.Value.PlacedAt : 0;
                double sizeAt = -1; int lastW = before.Value.VW, lastH = before.Value.VH;
                for (int i = 0; i < all.Count; i++)
                {
                    var e = all[i];
                    double end = i + 1 < all.Count ? all[i + 1].Key : e.Key;
                    // (The video window's size: it takes FastViewer's next size first, in FastViewer's WM_WINDOWPOSCHANGING.)
                    if (e.Value.VW != lastW || e.Value.VH != lastH)
                    {
                        sizeAt = e.Key; lastW = e.Value.VW; lastH = e.Value.VH;
                        // (a placement up to 3 ms before the new size is seen counts: it is made right before the resize)
                        placedBefore = e.Value.Now - e.Value.PlacedAt < Stopwatch.Frequency * 3 / 1000 ? -1 : e.Value.PlacedAt;
                    }
                    bool unplaced = sizeAt >= 0 && e.Value.PlacedAt == placedBefore;
                    if (e.Value.VUp && unplaced) staleMs += end - e.Key;
                    if (e.Value.VUp && (e.Value.Region == 0 || e.Value.Region == 4)) noRegionMs += end - e.Key;
                    if (!e.Value.VUp && i > 0) wasHidden = true;
                }
                HuntLog(string.Format("  => size not placed yet {0:0.0} ms, no region {1:0.0} ms, video window hidden {2}", staleMs, noRegionMs, wasHidden));
                if (staleMs > 0) stale++;
                if (noRegionMs > 1) noRegion++;
                if (wasHidden) hidden++;
            }
            check("  every change: (polled at ~1.5 ms) the picture placed when the video window's size is seen (" + stale + " of " + marks.Count + " late)", stale == 0);
            check("  every change: the window region never missing or empty while the video is up (" + noRegion + " of " + marks.Count + ")", noRegion == 0);
            check("  every change: the video window never hidden (" + hidden + " of " + marks.Count + ")", hidden == 0);
        }

        // --case taskicon (1.33.0; FV_TASKBAR=1, --front, start on a video in a folder of videos): every window state the
        // taskbar button has to keep FastViewer's icon in, a step every 1.5 s, logged with the clock time so a watcher
        // reading the taskbar from outside (scratch TaskbarWatch.exe) lines up: normal, maximized, restored, into the mini
        // player and back (from normal and from maximized), minimized and back, and hidden and shown again the way "ready in
        // the background" does it (LetGoOfFiles + Hide, then OpenFromOutside). Also logs the icons the window gives Windows.
        void HuntTaskIcon()
        {
            var hwnd = new System.Windows.Interop.WindowInteropHelper(this).Handle;
            Func<string> icons = () =>
            {
                IntPtr r1, r2;
                TiSend(hwnd, 0x7F, (IntPtr)1, IntPtr.Zero, 2, 500, out r1);
                TiSend(hwnd, 0x7F, (IntPtr)2, IntPtr.Zero, 2, 500, out r2);
                return "icons big " + (r1 != IntPtr.Zero ? "set" : "NONE") + ", small " + (r2 != IntPtr.Zero ? "set" : "NONE") + ", class " + (TiClassLong(hwnd, -14) != IntPtr.Zero ? "set" : "none") + "/" + (TiClassLong(hwnd, -34) != IntPtr.Zero ? "set" : "none") + ", visible " + IsVisible + ", state " + WindowState + ", mini " + mini +
                    ", owner " + ((long)TiGetLong(hwnd, -8)).ToString("X") + ", ex " + ((long)TiGetLong(hwnd, -20)).ToString("X");
            };
            string file = null;
            var steps = new List<KeyValuePair<string, Action>>
            {
                new KeyValuePair<string, Action>("normal", () => { }),
                new KeyValuePair<string, Action>("maximized", () => WindowState = WindowState.Maximized),
                new KeyValuePair<string, Action>("restored", () => WindowState = WindowState.Normal),
                new KeyValuePair<string, Action>("mini player (from normal)", () => ToggleMini()),
                new KeyValuePair<string, Action>("left the mini player (normal)", () => ToggleMini()),
                new KeyValuePair<string, Action>("maximized again", () => WindowState = WindowState.Maximized),
                new KeyValuePair<string, Action>("mini player (from maximized)", () => ToggleMini()),
                new KeyValuePair<string, Action>("left the mini player (maximized)", () => ToggleMini()),
                new KeyValuePair<string, Action>("restored again", () => WindowState = WindowState.Normal),
                new KeyValuePair<string, Action>("minimized", () => WindowState = WindowState.Minimized),
                new KeyValuePair<string, Action>("back from minimized", () => WindowState = WindowState.Normal),
                new KeyValuePair<string, Action>("hidden (as going to the background)", () => { file = shown != null ? shown.File : file; LetGoOfFiles(); Hide(); }),
                new KeyValuePair<string, Action>("shown again with the file (as from the background)", () => OpenFromOutside(file)),
                new KeyValuePair<string, Action>("mini player after showing again", () => ToggleMini()),
                new KeyValuePair<string, Action>("left the mini player after showing again", () => ToggleMini()),
                new KeyValuePair<string, Action>("hidden again from the mini player", () => { ToggleMini(); file = shown != null ? shown.File : file; LetGoOfFiles(); Hide(); }),
                new KeyValuePair<string, Action>("shown again (2)", () => OpenFromOutside(file)),
                new KeyValuePair<string, Action>("hidden again", () => { file = shown != null ? shown.File : file; LetGoOfFiles(); Hide(); }),
                new KeyValuePair<string, Action>("shown again while busy for 3 s (a slow open)", () => { OpenFromOutside(file); Thread.Sleep(3000); }),
                new KeyValuePair<string, Action>("hidden again (busy test 2)", () => { file = shown != null ? shown.File : file; LetGoOfFiles(); Hide(); }),
                new KeyValuePair<string, Action>("shown, busy for 3 s before it shows (a slow open)", () => { Thread.Sleep(10); Show(); Thread.Sleep(3000); OpenPath(file); }),
            };
            int at = 0;
            Action next = null;
            next = () =>
            {
                if (at >= steps.Count) { After(1500, () => { HuntLog(DateTime.Now.ToString("HH:mm:ss.fff") + " end: " + icons()); HuntDone(); }); return; }
                var st = steps[at++];
                HuntLog(DateTime.Now.ToString("HH:mm:ss.fff") + " " + st.Key);
                st.Value();
                After(300, () => HuntLog(DateTime.Now.ToString("HH:mm:ss.fff") + "   " + icons()));
                After(1500, next);
            };
            Until(() => shown != null && shown.Ready, 15000, () => { if (!playing) TogglePlay(); After(1500, next); });
        }
        [DllImport("user32.dll", EntryPoint = "SendMessageTimeoutW")] static extern IntPtr TiSend(IntPtr h, int m, IntPtr w, IntPtr l, int f, int t, out IntPtr r);
        [DllImport("user32.dll", EntryPoint = "GetWindowLongPtrW")] static extern IntPtr TiGetLong(IntPtr h, int i);
        [DllImport("user32.dll", EntryPoint = "GetClassLongPtrW")] static extern IntPtr TiClassLong(IntPtr h, int i);
    }
}
