// FastViewer 1.32.1 test: no black frame between two videos (--case switchflash).
//
// --hunt <out> --case switchflash [--front] (--settings with the look; start file: a video in a folder of videos, a photo
// among them helps): 2 x 30 switches (next / previous, a switch every 700 ms; first with autoplay on, then off), checked at
// every switch from video to video: the video window was never hidden and never left without a picture
// (VideoBack.Hides / EmptyCommits), the next video was put on in the same step that took the last one off (Handovers).
// With --front the screen itself is recorded frame by frame (Windows' Desktop Duplication: every frame the screen showed),
// only inside the viewing area of this window and only while nothing covers it: any frame of one colour there (luminance
// spread under 4 of 255 = a black or background flash; real pictures never are) fails the test. Pictures of such a frame
// and the frames before and after it are saved as flat_*.png.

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
        void HuntSwitchFlash()
        {
            int bad = 0;
            Action<string, bool> check = (what, ok) => { if (!ok) bad++; HuntLog(what + (ok ? "" : " FAIL")); };
            SwitchRecorder rec = null;
            if (testInFront)
            {
                rec = new SwitchRecorder(new WindowInteropHelper(this).Handle, snapDir);
                rec.Start();
            }
            int videos = files.Count(f => IsVideoFile(f) && !IsAudioFile(f));
            HuntLog("folder: " + files.Count + " files, " + videos + " videos; look " + Looks.Current.Id + (testInFront ? ", recording the screen" : ", hidden"));
            var plan = new List<int>();
            for (int i = 0; i < 20; i++) plan.Add(1);
            for (int i = 0; i < 10; i++) plan.Add(-1);
            int step = 0, pass = 0;
            int hides0 = 0, empty0 = 0, hand0 = 0, flush0 = 0;
            int vv = 0, vvBad = 0;
            Action go = null;
            go = delegate
            {
                if (step >= plan.Count)
                {
                    HuntLog("pass " + (pass + 1) + " (" + (autoplay ? "playing" : "paused") + "): " + vv + " switches video to video, " + vvBad + " with the video window hidden or empty; handovers " + (VideoBack.Handovers - hand0) + ", flushes " + (VideoBack.Flushes - flush0));
                    check("  no video-to-video switch left the video window hidden or empty", vvBad == 0);
                    if (++pass < 2) { autoplay = false; if (playing) TogglePlay(); step = 0; vv = vvBad = 0; hand0 = VideoBack.Handovers; flush0 = VideoBack.Flushes; After(800, go); return; }
                    After(600, delegate { TailChecks(check, delegate
                    {
                        if (rec != null)
                        {
                            rec.Stop();
                            HuntLog("screen: " + rec.Summary);
                            check("  no frame of one colour on the screen while switching", rec.Ran && rec.Flat == 0);
                            check("  the recording saw the window (frames " + rec.Frames + ", covered " + rec.Covered + ")", rec.Frames > 100 && rec.Covered < rec.Frames / 10);
                        }
                        HuntLog("switchflash: " + (bad == 0 ? "all ok" : bad + " FAIL"));
                        HuntDone();
                    }); });
                    return;
                }
                var before = shown;
                bool fromVideo = before != null && before.IsVideo && !before.IsAudio && !before.Failed;
                hides0 = VideoBack.Hides; empty0 = VideoBack.EmptyCommits;
                Go(plan[step++]);
                var asked = DateTime.UtcNow;
                Until(() => shown != null && shown == wanted && shown.Ready && (!shown.IsVideo || shown.Video.hasPicture) || (DateTime.UtcNow - asked).TotalMilliseconds > 3000, 4000, delegate
                {
                    After(450, delegate
                    {
                        bool toVideo = shown != null && shown.IsVideo && !shown.IsAudio && !shown.Failed && shown.Video.IsOwn;
                        if (fromVideo && toVideo && before != shown)
                        {
                            vv++;
                            int h = VideoBack.Hides - hides0, e = VideoBack.EmptyCommits - empty0;
                            if (h > 0 || e > 0) { vvBad++; HuntLog("  " + System.IO.Path.GetFileName(before.File) + " -> " + System.IO.Path.GetFileName(shown.File) + ": video window hidden " + h + "x, left empty " + e + "x"); }
                        }
                        go();
                    });
                });
            };
            After(1500, go);
        }
    }

    partial class ViewerWindow
    {
        // After the switches: a video to a photo (the video window lets go within a moment, nothing stays behind) and
        // minimizing while a video shows (the video window goes at once, comes back on restore).
        void TailChecks(Action<string, bool> check, Action done)
        {
            var back = VideoBack.For(this);
            string photo = files.FirstOrDefault(f => !IsVideoFile(f) && !IsAudioFile(f)), video = files.FirstOrDefault(f => IsVideoFile(f) && !IsAudioFile(f));
            if (photo == null || video == null) { HuntLog("(no photo in the folder: video-to-photo and minimize checks skipped)"); done(); return; }
            HuntOpen(Path.GetFileName(video), delegate
            {
                bool upBefore = back.Up;
                HuntOpen(Path.GetFileName(photo), delegate
                {
                    check("video -> photo: the video window let go (was up " + upBefore + ", now up " + back.Up + ", leaving " + back.LeavingCount + ")", upBefore && !back.Up && back.LeavingCount == 0);
                    HuntOpen(Path.GetFileName(video), delegate
                    {
                        WindowState = WindowState.Minimized;
                        After(300, delegate
                        {
                            bool upMin = back.Up;
                            WindowState = WindowState.Normal;
                            After(800, delegate
                            {
                                check("minimized: the video window went (" + !upMin + "), back after restore (" + back.Up + "), leaving " + back.LeavingCount, !upMin && back.Up && back.LeavingCount == 0);
                                done();
                            });
                        });
                    });
                });
            });
        }
    }

    // Records what the screen really showed, frame by frame, inside a window's viewing area (Desktop Duplication).
    sealed class SwitchRecorder
    {
        [DllImport("d3d11.dll")] static extern int D3D11CreateDevice(IntPtr adapter, int driverType, IntPtr software, uint flags, IntPtr levels, uint numLevels, uint sdk, out IntPtr device, out int level, out IntPtr context);
        [DllImport("user32.dll")] static extern bool GetClientRect(IntPtr h, out RECT r);
        [DllImport("user32.dll")] static extern bool ClientToScreen(IntPtr h, ref POINT p);
        [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(POINT p);
        [DllImport("user32.dll")] static extern IntPtr GetAncestor(IntPtr h, int flags);
        [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
        [StructLayout(LayoutKind.Sequential)] struct RECT { public int Left, Top, Right, Bottom; }
        [StructLayout(LayoutKind.Sequential)] struct POINT { public int X, Y; }
        [StructLayout(LayoutKind.Sequential)] struct TexDesc { public uint Width, Height, MipLevels, ArraySize, Format, SampleCount, SampleQuality, Usage, BindFlags, CPUAccessFlags, MiscFlags; }
        [StructLayout(LayoutKind.Sequential)] struct Box { public uint Left, Top, Front, Right, Bottom, Back; }
        [StructLayout(LayoutKind.Sequential)] struct Mapped { public IntPtr Data; public uint RowPitch, DepthPitch; }
        [UnmanagedFunctionPointer(CallingConvention.StdCall)] delegate int QI(IntPtr self, ref Guid iid, out IntPtr obj);
        [UnmanagedFunctionPointer(CallingConvention.StdCall)] delegate int GetP(IntPtr self, out IntPtr p);
        [UnmanagedFunctionPointer(CallingConvention.StdCall)] delegate int EnumOut(IntPtr self, uint i, out IntPtr o);
        [UnmanagedFunctionPointer(CallingConvention.StdCall)] delegate int DupOut(IntPtr self, IntPtr device, out IntPtr dup);
        [UnmanagedFunctionPointer(CallingConvention.StdCall)] delegate int Acquire(IntPtr self, uint timeout, IntPtr info, out IntPtr res);
        [UnmanagedFunctionPointer(CallingConvention.StdCall)] delegate int Fn0(IntPtr self);
        [UnmanagedFunctionPointer(CallingConvention.StdCall)] delegate int CreateTex(IntPtr self, ref TexDesc d, IntPtr init, out IntPtr tex);
        [UnmanagedFunctionPointer(CallingConvention.StdCall)] delegate void CopyRegion(IntPtr self, IntPtr dst, uint dstSub, uint x, uint y, uint z, IntPtr src, uint srcSub, ref Box box);
        [UnmanagedFunctionPointer(CallingConvention.StdCall)] delegate int MapFn(IntPtr self, IntPtr res, uint sub, int type, uint flags, out Mapped m);
        [UnmanagedFunctionPointer(CallingConvention.StdCall)] delegate void UnmapFn(IntPtr self, IntPtr res, uint sub);
        [UnmanagedFunctionPointer(CallingConvention.StdCall)] delegate int OutDesc(IntPtr self, IntPtr desc);
        static T Fn<T>(IntPtr obj, int i) where T : class { return Marshal.GetDelegateForFunctionPointer(Marshal.ReadIntPtr(Marshal.ReadIntPtr(obj), i * IntPtr.Size), typeof(T)) as T; }
        static void Release(IntPtr p) { if (p != IntPtr.Zero) Marshal.Release(p); }

        readonly IntPtr hwnd;
        readonly string outDir;
        public string OutDir { get { return outDir; } }
        volatile bool stop;
        Thread thread;
        public int Frames, Flat, Covered, Saved;
        public Stopwatch Clock;                      // (1.33.0: the test's own clock, so frame times match its marks)
        public bool Follow;                          // (1.33.0, --case miniflash: the window's area looked up every frame, it changes size)
        public bool Ran;
        // (1.33.0 diagnosis: DumpArea = a fixed screen area (e.g. the big window and some room around it); each Dump() saves
        // that area at half size for the next DumpCount frames, plus the frame before, as d<step>_<ms>.png.)
        public bool HasDumpArea; public int DumpL, DumpT, DumpR, DumpB, DumpCount = 10;
        volatile int dumpLeft; volatile string dumpTag;
        public void Dump(string tag) { dumpTag = tag; dumpLeft = DumpCount; }
        public int Ambiguous;
        public long JudgeFrom;                       // (1.33.0) frames before this time (the window opening) aren't judged
        public int Mostly;                           // (1.33.0) frames where one colour covers over 60% of the area (a partial dark frame)
        readonly List<string> mostlyAt = new List<string>();                        // frames taken while the window changed size: not judged
        public string Trouble;
        readonly List<string> flatAt = new List<string>();
        byte[] lastDump; long lastDumpAt;

        public SwitchRecorder(IntPtr window, string folder) { hwnd = window; outDir = folder; }
        public void Start() { thread = new Thread(Run) { IsBackground = true, Name = "Screen recorder" }; thread.Start(); }
        public void Stop() { stop = true; if (thread != null) thread.Join(3000); }
        public string Summary
        {
            get
            {
                return Trouble != null ? "recorder failed: " + Trouble : Frames + " frames recorded, " + Flat + " of one colour, " + Covered + " covered, " + Ambiguous + " taken while the window changed size (not judged)" +
                    (flatAt.Count > 0 ? " (one-colour frames at " + string.Join(", ", flatAt.Take(20)) + ")" : "") +
                    "; " + Mostly + " mostly one colour" + (mostlyAt.Count > 0 ? " (at " + string.Join(", ", mostlyAt.Take(20)) + ")" : "");
            }
        }

        void Run()
        {
            IntPtr device = IntPtr.Zero, context = IntPtr.Zero, dxgiDevice = IntPtr.Zero, adapter = IntPtr.Zero, output = IntPtr.Zero, output1 = IntPtr.Zero, dup = IntPtr.Zero, staging = IntPtr.Zero;
            IntPtr info = Marshal.AllocHGlobal(64), desc = Marshal.AllocHGlobal(256);
            try
            {
                int level;
                if (D3D11CreateDevice(IntPtr.Zero, 1, IntPtr.Zero, 0x20, IntPtr.Zero, 0, 7, out device, out level, out context) < 0) throw new Exception("no graphics device");
                Guid iidDxgiDevice = new Guid("54ec77fa-1377-44e6-8c32-88fd5f44c84c"), iidOutput1 = new Guid("00cddea8-939b-4b83-a340-a685226666cc"), iidTex = new Guid("6f15aaf2-d208-4e89-9ab4-489535d34f9c");
                if (Fn<QI>(device, 0)(device, ref iidDxgiDevice, out dxgiDevice) < 0 || Fn<GetP>(dxgiDevice, 7)(dxgiDevice, out adapter) < 0 || Fn<EnumOut>(adapter, 7)(adapter, 0, out output) < 0) throw new Exception("no screen");
                Fn<OutDesc>(output, 7)(output, desc);
                int dl = Marshal.ReadInt32(desc, 64), dt = Marshal.ReadInt32(desc, 68), dr = Marshal.ReadInt32(desc, 72), db = Marshal.ReadInt32(desc, 76);
                if (Fn<QI>(output, 0)(output, ref iidOutput1, out output1) < 0) throw new Exception("no IDXGIOutput1");
                int hr = Fn<DupOut>(output1, 22)(output1, device, out dup);
                if (hr < 0) throw new Exception("duplication refused 0x" + hr.ToString("X8"));
                Ran = true;
                RECT area = new RECT(); var clock = Clock ?? Stopwatch.StartNew(); long areaAt = -1000; bool covered = false;
                uint stW = 0, stH = 0;
                byte[] prev = null; int prevW = 0, prevH = 0; string pending = null;
                while (!stop)
                {
                    if (Follow || clock.ElapsedMilliseconds - areaAt > 300)
                    {
                        areaAt = clock.ElapsedMilliseconds;
                        RECT c; GetClientRect(hwnd, out c);
                        var pt = new POINT(); ClientToScreen(hwnd, ref pt);
                        area = JudgeArea(pt.X, pt.Y, c.Right, c.Bottom, dl, dt, dr, db);
                        covered = !IsWindowVisible(hwnd);
                        foreach (var p in new[] { new POINT { X = (area.Left + area.Right) / 2, Y = (area.Top + area.Bottom) / 2 }, new POINT { X = area.Left + 5, Y = area.Top + 5 }, new POINT { X = area.Right - 5, Y = area.Bottom - 5 } })
                            if (GetAncestor(WindowFromPoint(p), 2) != hwnd) covered = true;
                    }
                    int w = area.Right - area.Left, h = area.Bottom - area.Top;
                    bool judge = w >= 40 && h >= 40; // (the mini player: too small to judge, but dumped)
                    if (!judge && !HasDumpArea) { Thread.Sleep(20); continue; }
                    IntPtr res;
                    hr = Fn<Acquire>(dup, 8)(dup, 100, info, out res);
                    if (hr == unchecked((int)0x887A0027)) continue;
                    if (hr < 0) { Trouble = "frame refused 0x" + hr.ToString("X8"); break; }
                    long present = Marshal.ReadInt64(info, 0);
                    try
                    {
                        if (present == 0) continue;
                        IntPtr tex;
                        if (Fn<QI>(res, 0)(res, ref iidTex, out tex) < 0) continue;
                        try
                        {
                            int fw = dr - dl, fh = db - dt;
                            if (staging == IntPtr.Zero || stW < fw || stH < fh)
                            {
                                Release(staging);
                                var d = new TexDesc { Width = (uint)fw, Height = (uint)fh, MipLevels = 1, ArraySize = 1, Format = 87, SampleCount = 1, Usage = 3, CPUAccessFlags = 0x20000 };
                                if (Fn<CreateTex>(device, 5)(device, ref d, IntPtr.Zero, out staging) < 0) throw new Exception("no staging texture");
                                stW = (uint)fw; stH = (uint)fh;
                            }
                            var box = new Box { Left = 0, Top = 0, Right = (uint)fw, Bottom = (uint)fh, Back = 1 }; // (the whole screen: the area is looked up again after the frame)
                            Fn<CopyRegion>(context, 46)(context, staging, 0, 0, 0, 0, tex, 0, ref box);
                        }
                        finally { Release(tex); }
                    }
                    finally { Release(res); Fn<Fn0>(dup, 14)(dup); }
                    if (present == 0) continue;
                    // The window's area now, after the frame: changed meanwhile = the frame may show either: not judged.
                    RECT a2;
                    {
                        RECT c2; GetClientRect(hwnd, out c2);
                        var pt2 = new POINT(); ClientToScreen(hwnd, ref pt2);
                        a2 = JudgeArea(pt2.X, pt2.Y, c2.Right, c2.Bottom, dl, dt, dr, db);
                    }
                    bool ambiguous = a2.Left != area.Left || a2.Top != area.Top || a2.Right != area.Right || a2.Bottom != area.Bottom;
                    Mapped m;
                    if (Fn<MapFn>(context, 14)(context, staging, 0, 1, 0, out m) < 0) continue;
                    if (HasDumpArea)
                    {
                        int L = Math.Max(dl, DumpL), T = Math.Max(dt, DumpT), R = Math.Min(dr, DumpR), B = Math.Min(db, DumpB);
                        int qw = (R - L) / 2, qh = (B - T) / 2;
                        var dp = new byte[qw * qh * 3];
                        var drow = new byte[(R - L) * 4];
                        for (int y = 0; y < qh; y++)
                        {
                            int sy = T - dt + y * 2;
                            Marshal.Copy(m.Data + (int)(sy * m.RowPitch) + (L - dl) * 4, drow, 0, drow.Length);
                            for (int x = 0; x < qw; x++) { int o = (y * qw + x) * 3, i = x * 8; dp[o] = drow[i]; dp[o + 1] = drow[i + 1]; dp[o + 2] = drow[i + 2]; }
                        }
                        string tag = dumpTag;
                        if (dumpLeft > 0 && tag != null)
                        {
                            if (dumpLeft == DumpCount && lastDump != null) SavePng(Path.Combine(outDir, "d" + tag + "_" + lastDumpAt + "_prev.png"), lastDump, qw, qh);
                            SavePng(Path.Combine(outDir, "d" + tag + "_" + clock.ElapsedMilliseconds + (ambiguous ? "_amb" : "") + ".png"), dp, qw, qh);
                            dumpLeft--;
                        }
                        lastDump = dp; lastDumpAt = clock.ElapsedMilliseconds;
                    }
                    if (!judge) { Fn<UnmapFn>(context, 15)(context, staging, 0); continue; }
                    double sum = 0, sum2 = 0; int n = 0, cx = w / 2, cy = h / 2, sw = w / 4, sh = h / 4;
                    var bins = new int[32];
                    int ox = area.Left - dl, oy = area.Top - dt;
                    var pic = new byte[sw * sh * 3];
                    var row = new byte[w * 4];
                    for (int y = 0; y < h; y += 2)
                    {
                        bool stat = y % 6 == 0, small = y % 4 == 0 && y / 4 < sh;
                        if (!stat && !small) continue;
                        Marshal.Copy(m.Data + (int)((y + oy) * m.RowPitch) + ox * 4, row, 0, w * 4);
                        if (small) for (int x = 0; x < sw; x++) { int o = (y / 4 * sw + x) * 3, i = x * 16; pic[o] = row[i]; pic[o + 1] = row[i + 1]; pic[o + 2] = row[i + 2]; }
                        if (stat)
                            for (int x = 0; x < w; x += 6)
                            {
                                if (Math.Abs(x - cx) < 70 && Math.Abs(y - cy) < 70) continue; // (the middle play button)
                                int i = x * 4;
                                double l = 0.114 * row[i] + 0.587 * row[i + 1] + 0.299 * row[i + 2];
                                sum += l; sum2 += l * l; n++;
                                bins[Math.Min(31, (int)(l / 8))]++;
                            }
                    }
                    Fn<UnmapFn>(context, 15)(context, staging, 0);
                    double mean = sum / n, spread = Math.Sqrt(Math.Max(0, sum2 / n - mean * mean));
                    Frames++;
                    if (clock.ElapsedMilliseconds < JudgeFrom) { prev = null; continue; }
                    if (covered) { Covered++; prev = null; continue; }
                    if (ambiguous) { Ambiguous++; continue; }
                    int top = 0; for (int b = 0; b < 32; b++) top = Math.Max(top, bins[b] + (b > 0 ? bins[b - 1] : 0)); // (two neighbouring bins: one colour ±8)
                    if (spread >= 4 && n > 0 && top > n * 0.6)
                    {
                        Mostly++;
                        mostlyAt.Add(clock.ElapsedMilliseconds + " ms (" + (100 * top / n) + "%)");
                        if (Saved < 20) { Saved++; SavePng(Path.Combine(outDir, "mostly" + Mostly.ToString("000") + "_" + clock.ElapsedMilliseconds + ".png"), pic, sw, sh); }
                    }
                    if (spread < 4)
                    {
                        Flat++;
                        flatAt.Add(clock.ElapsedMilliseconds + " ms (brightness " + mean.ToString("0") + ")");
                        if (Saved < 20)
                        {
                            Saved++;
                            pending = "flat" + Flat.ToString("000") + "_" + clock.ElapsedMilliseconds;
                            if (prev != null) SavePng(Path.Combine(outDir, pending + "_a_before.png"), prev, prevW, prevH);
                            SavePng(Path.Combine(outDir, pending + "_b_flat.png"), pic, sw, sh);
                        }
                    }
                    else if (pending != null) { SavePng(Path.Combine(outDir, pending + "_c_after.png"), pic, sw, sh); pending = null; }
                    prev = pic; prevW = sw; prevH = sh;
                }
            }
            catch (Exception e) { Trouble = e.Message; }
            finally
            {
                Release(staging); Release(dup); Release(output1); Release(output); Release(adapter); Release(dxgiDevice); Release(context); Release(device);
                Marshal.FreeHGlobal(info); Marshal.FreeHGlobal(desc);
            }
        }

        // The stage without the bars; with Follow, a small window (the mini player, no bars) whole but its edges.
        RECT JudgeArea(int x, int y, int cw, int ch, int dl, int dt, int dr, int db)
        {
            bool small = Follow && cw < 700;
            int il = small ? 4 : 70, it = small ? 4 : 60, ir = small ? 4 : 70, ib = small ? 4 : 120;
            return new RECT { Left = Math.Max(dl, x + il), Top = Math.Max(dt, y + it), Right = Math.Min(dr, x + cw - ir), Bottom = Math.Min(db, y + ch - ib) };
        }

        // 1.33.0: the strict judge of the dumps (Dump): for each change (d<NN><in|out>_<ms>.png; _prev = the frame before it,
        // the last = settled), the share of pixels that match NEITHER the picture before NOR the settled one. A mix of old
        // and new (one window already moved, the other a frame later) scores low, and so does whatever is behind the window
        // (the "mostly one colour" check above can't tell a dark desktop from a dark frame); a dark or empty frame scores high.
        // Measured 12 Dec 2026, --case miniflash --front: 1.32.1 going in 78-90%, 1.33 before the fix up to 27%, fixed <= 3%
        // (the moving line in the test video). Coming out, the big video a frame before its bars: up to ~8%.
        // mixed: frames with part of the picture already new and much of it still old (over 15% of the pixels that change
        // still old, over 5% already new): e.g. the window grown and its bars drawn, the stage still showing what was behind.
        // 1.32.1 coming out of the mini player: 7-8 a run (old ~80%, new ~6%); 1.33.0: 0 (100% old, then 93-99% new).
        public static int NewPixelFrames(string dir, double limit, out double worstIn, out double worstOut, out string notes, out int mixed)
        {
            worstIn = worstOut = 0; int bad = 0; mixed = 0; var list = new List<string>();
            var re = new System.Text.RegularExpressions.Regex(@"^d(\d\d)(in|out)_(\d+)(_prev|_amb)?\.png$");
            var groups = Directory.GetFiles(dir, "d*.png").Select(f => new { f, m = re.Match(Path.GetFileName(f)) }).Where(x => x.m.Success)
                .GroupBy(x => x.m.Groups[1].Value + x.m.Groups[2].Value).OrderBy(g => g.Key);
            foreach (var g in groups)
            {
                var prevF = g.FirstOrDefault(x => x.m.Groups[4].Value == "_prev");
                var frames = g.Where(x => x.m.Groups[4].Value != "_prev").OrderBy(x => long.Parse(x.m.Groups[3].Value)).ToList();
                if (prevF == null || frames.Count < 3) continue;
                int w, h, w2, h2;
                var before = LoadPng(prevF.f, out w, out h);
                var after = LoadPng(frames[frames.Count - 1].f, out w2, out h2);
                if (w != w2 || h != h2) continue;
                bool isIn = g.Key.EndsWith("in");
                foreach (var fr in frames.Take(frames.Count - 1))
                {
                    int fw, fh; var p = LoadPng(fr.f, out fw, out fh);
                    if (fw != w || fh != h) continue;
                    int n = 0, odd = 0, diff = 0, isOld = 0, isNew = 0;
                    for (int i = 0; i < p.Length; i += 6)
                    {
                        n++; bool nb = NearPx(p, before, i), na = NearPx(p, after, i);
                        if (!nb && !na) odd++;
                        if (!NearPx(before, after, i)) { diff++; if (nb && !na) isOld++; if (na && !nb) isNew++; }
                    }
                    if (diff > n / 50 && isOld > diff * 0.15 && isNew > diff * 0.05) { mixed++; list.Add(Path.GetFileName(fr.f) + " mixed (old " + (100 * isOld / diff) + "%, new " + (100 * isNew / diff) + "%)"); }
                    double share = (double)odd / Math.Max(1, n);
                    if (isIn) worstIn = Math.Max(worstIn, share); else worstOut = Math.Max(worstOut, share);
                    if (share > limit) { bad++; list.Add(Path.GetFileName(fr.f) + " " + (share * 100).ToString("0") + "%"); }
                }
            }
            notes = string.Join(", ", list.Take(10));
            return bad;
        }

        static bool NearPx(byte[] a, byte[] b, int i)
        {
            return Math.Abs(a[i] - b[i]) <= 30 && Math.Abs(a[i + 1] - b[i + 1]) <= 30 && Math.Abs(a[i + 2] - b[i + 2]) <= 30;
        }

        static byte[] LoadPng(string f, out int w, out int h)
        {
            using (var b = new System.Drawing.Bitmap(f))
            {
                w = b.Width; h = b.Height;
                var d = b.LockBits(new System.Drawing.Rectangle(0, 0, w, h), System.Drawing.Imaging.ImageLockMode.ReadOnly, System.Drawing.Imaging.PixelFormat.Format24bppRgb);
                var o = new byte[w * h * 3];
                for (int y = 0; y < h; y++) Marshal.Copy(d.Scan0 + y * d.Stride, o, y * w * 3, w * 3);
                b.UnlockBits(d);
                return o;
            }
        }

        static void SavePng(string file, byte[] pic, int w, int h)
        {
            using (var bmp = new System.Drawing.Bitmap(w, h, System.Drawing.Imaging.PixelFormat.Format24bppRgb))
            {
                var data = bmp.LockBits(new System.Drawing.Rectangle(0, 0, w, h), System.Drawing.Imaging.ImageLockMode.WriteOnly, System.Drawing.Imaging.PixelFormat.Format24bppRgb);
                for (int y = 0; y < h; y++) Marshal.Copy(pic, y * w * 3, data.Scan0 + y * data.Stride, w * 3);
                bmp.UnlockBits(data);
                bmp.Save(file, System.Drawing.Imaging.ImageFormat.Png);
            }
        }
    }
}
