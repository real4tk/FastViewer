// FastViewer: the mini player (just the video, window shaped like it, always on top) and "Keep on top".

using System;
using System.Runtime.InteropServices;
using System.Windows;
using System.Windows.Media;
using System.Collections.Generic;

namespace FastViewer
{
    partial class ViewerWindow
    {
        const double NormalMinWidth = 380, NormalMinHeight = 260;
        bool mini, pinned, fittingMini;
        bool miniVolume;     // Settings > Buttons: a volume button in the mini player (off by default)
        double miniLong = 480;                                // longest side of the mini player
        double miniLeft = double.NaN, miniTop = double.NaN;   // where you last left it
        double miniAspect;
        Rect boundsBeforeMini;
        WindowState stateBeforeMini;
        OwnVideo.Spot spotBeforeMini; // 1.33.0: where the video sat before the mini player (put back there in the same step)
        bool infoBeforeMini;
        static readonly bool MiniHoleOld = System.Linq.Enumerable.Contains(Environment.GetCommandLineArgs(), "--mini-hole-old"); // (tests: the 1.33.0 test build without it)

        [DllImport("user32.dll")]
        static extern IntPtr MonitorFromPoint(NativePoint pt, uint flags);

        void TogglePin()
        {
            pinned = !pinned;
            Topmost = pinned || mini;
            SaveSettings();
            ShowToast(pinned ? "Keep on top: on" : "Keep on top: off", null, null, 1.5, "pin");
        }

        // Mini player: no bars, always on top, window shaped like the video. Controls appear on hover;
        // drag the video to move it, drag the edges to resize (the shape is kept).
        void ToggleMini()
        {
            bool entering = !mini;
            if (!mini)
            {
                if (shown == null || shown.Failed || shown.IsAudio) return;
                T("enter: start");

                if (trimming) EndTrim(); // the trim bar needs the full window
                if (cropping) EndCrop();
                if (fullscreen) ToggleFullscreen();
                if (settingsOpen) CloseSettings();
                stateBeforeMini = WindowState;
                spotBeforeMini = shown.IsVideo && shown.Video.IsOwn ? shown.Video.CurrentSpot() : null;
                infoBeforeMini = infoOpen;
                boundsBeforeMini = WindowState == WindowState.Normal ? new Rect(Left, Top, Width, Height) : RestoreBounds;
                mini = true;
                CloseSubEditor(true);
                infoCol.Width = new GridLength(0);
                T("before caption");
                if (CaptionOld) chrome.CaptionHeight = 0; // 1.33.0: kept at 48, see MiniHitTest
                T("caption 0 done");
                stage.SetResourceReference(System.Windows.Controls.Panel.BackgroundProperty, "FullBg");
                cover.SetResourceReference(System.Windows.Controls.Border.BackgroundProperty, "FullBg");
                // 1.33.0: the new backgrounds keep the video's hole at once. (The changes below make Windows ask for a picture
                // at once, before the mini player's size; drawn without the hole, that picture showed the stage's plain
                // background where the video is: a frame of dark grey, seen with --case miniflash --front --dump-frames.)
                if (!MiniHoleOld && videoHoles.Count > 0) ApplyVideoHoles(videoHoles);
                T("holes done");
                MinWidth = 120;
                MinHeight = 68;
                T("min size done");
                Topmost = true;
                T("topmost done");
                F<FrameworkElement>("MiniBar").Visibility = Visibility.Visible;
                RoundCorners(); // (the chrome changes above clear the window's region)
                T("round corners done");
                FitMiniWindow(true); // (also from a maximized window: one step, see MoveAtOnce)
                EnterMovedMs = enterWatch.Elapsed.TotalMilliseconds;
                T("moved");
                PlaceVideoAtOnce();
                T("placed");
            }
            else
            {
                mini = false;
                F<FrameworkElement>("MiniBar").Visibility = Visibility.Collapsed;
                if (CaptionOld) chrome.CaptionHeight = 48;
                infoCol.Width = new GridLength(infoOpen ? 320 : 0);
                stage.SetResourceReference(System.Windows.Controls.Panel.BackgroundProperty, "StageBg");
                cover.SetResourceReference(System.Windows.Controls.Border.BackgroundProperty, "CoverBg");
                if (!MiniHoleOld && videoHoles.Count > 0) ApplyVideoHoles(videoHoles); // (as when entering)
                Topmost = pinned;
                // 1.33.0: back to the old place, size and state in ONE step (before: Left, Top, Width, Height and the state
                // one after the other, 3-5 sizes over ~45 ms, each shown before the video was placed for it: a frame of
                // background on the real screen). The minimum size goes back after it, so it can't make a step of its own.
                RoundCorners(); // (WPF's window chrome clears the window's region on the caption and top-most changes above)
                // (The same video: back exactly where it was. Another one, chosen in the mini player: fitted into the same stage.)
                // (Turned or the info pane switched in the mini player: not known ahead, placed as before.)
                var spot = spotBeforeMini == null || shown == null || !shown.IsVideo || !shown.Video.IsOwn || infoOpen != infoBeforeMini ? null
                         : shown.File != spotBeforeMini.File ? shown.Video.FitSpot(spotBeforeMini.Clip, Dpi())
                         : shown.Video.Turn == spotBeforeMini.Turn ? spotBeforeMini : null;
                if (MiniSync == "flush") { try { DwmFlush(); } catch { } } // (as when entering: the move and the picture on one screen frame)
                MoveAtOnce(boundsBeforeMini, stateBeforeMini == WindowState.Maximized, spot);
                PlaceVideoAtOnce();
                MinWidth = NormalMinWidth;
                MinHeight = NormalMinHeight;
            }
            SetVolumeSlider(false);
            PlaceBars();
            ApplyWindowLook(); // the mini player is only see-through around a photo with see-through parts
            UpdateMiniUi();
            UpdateControls();
            UpdateResponsive();
            ShowOverlay();
            PlaceVideoAtOnce(); // 1.33.0: the video placed for the new size before anything is drawn (see MoveAtOnce)
            // 1.33.0: the new size's picture drawn now, not at WPF's next frame. Windows keeps showing the window's old
            // picture until the program draws one of the new size, while the video window already has the new one: in
            // between the screen showed the big window with an empty stage going in, and the mini window with a black
            // corner of the big video coming out (--case miniflash --front --dump-frames).
            T("ui done");
            if (MiniSync != "none") DrawNow();
            T("drawn");
            if (entering) EnterDrawnMs = enterWatch.Elapsed.TotalMilliseconds;
        }

        readonly System.Diagnostics.Stopwatch enterWatch = new System.Diagnostics.Stopwatch();
        internal static double EnterMovedMs, EnterDrawnMs; // (tests)

        static readonly bool CaptionOld = System.Linq.Enumerable.Contains(Environment.GetCommandLineArgs(), "--mini-caption-old"); // (tests: as before 1.33.0)
        internal static System.Diagnostics.Stopwatch TraceClock; internal static List<string> Trace; // (tests: --case miniflash)
        static void T(string what) { if (TraceClock != null && Trace != null) Trace.Add(TraceClock.Elapsed.TotalMilliseconds.ToString("0.0") + " " + what); }

        void DrawNow()
        {
            var h = new System.Windows.Interop.WindowInteropHelper(this).Handle;
            if (h == IntPtr.Zero) return;
            UpdateLayout();
            RedrawWindow(h, IntPtr.Zero, IntPtr.Zero, 0x1 | 0x100 | 0x80); // RDW_INVALIDATE | RDW_UPDATENOW | RDW_ALLCHILDREN: WPF draws in WM_PAINT
        }

        // 1.33.0: the mini player keeps the window chrome's caption height (48): changing it made WPF's chrome redo the
        // window's frame and draw at once, and that picture lost the video's see-through hole: a dark frame going in and
        // coming out (--case miniflash --front --dump-frames). Instead the caption strip is answered here as ordinary
        // window inside (no title-bar drag or double-click maximize; the mini player drags itself); the edges still resize.
        IntPtr MiniHitTest(IntPtr hwnd, IntPtr lParam, ref bool handled)
        {
            PlaceRect r;
            if (!WindowRectOf(hwnd, out r)) return IntPtr.Zero;
            int x = (short)(lParam.ToInt64() & 0xFFFF), y = (short)((lParam.ToInt64() >> 16) & 0xFFFF);
            int edge = (int)Math.Ceiling(chrome.ResizeBorderThickness.Left * Dpi());
            if (x < r.Left || x >= r.Right || y < r.Top || y >= r.Bottom) return IntPtr.Zero;
            if (x < r.Left + edge || x >= r.Right - edge || y < r.Top + edge || y >= r.Bottom - edge) return IntPtr.Zero; // (the chrome: resize edges)
            handled = true;
            return (IntPtr)1; // HTCLIENT
        }

        [DllImport("user32.dll")] static extern bool RedrawWindow(IntPtr h, IntPtr rect, IntPtr rgn, int flags);
        [DllImport("dwmapi.dll")] static extern int DwmFlush();
        static readonly string MiniSync = MiniSyncArg();
        static string MiniSyncArg()
        {
            foreach (var a in Environment.GetCommandLineArgs()) if (a.StartsWith("--mini-sync=")) return a.Substring(12);
            return "flush";
        }

        [DllImport("user32.dll")] static extern bool GetWindowPlacement(IntPtr h, ref WindowPlacement p);
        [DllImport("user32.dll", EntryPoint = "ShowWindow")] static extern bool ShowMaximized(IntPtr h, int cmd);
        [DllImport("user32.dll")] static extern bool SetWindowPlacement(IntPtr h, ref WindowPlacement p);
        [DllImport("user32.dll", EntryPoint = "GetWindowRect")] static extern bool WindowRectOf(IntPtr h, out PlaceRect r);
        [DllImport("user32.dll", EntryPoint = "SetWindowPos")] static extern bool MoveWindowTo(IntPtr h, IntPtr after, int x, int y, int cx, int cy, int flags);
        [StructLayout(LayoutKind.Sequential)] struct PlaceRect { public int Left, Top, Right, Bottom; }
        [StructLayout(LayoutKind.Sequential)] struct WindowPlacement { public int Length, Flags, ShowCmd; public NativePoint Min, Max; public PlaceRect Normal; }

        // 1.33.0: the window's new place and size (WPF units; with maximize: its size when restored) in one step: one
        // SetWindowPos, or one SetWindowPlacement when it becomes or stops being maximized. WPF follows the window by itself.
        void MoveAtOnce(Rect r, bool maximize, OwnVideo.Spot spot)
        {
            var back = VideoBack.For(this);
            var video = spot != null && shown != null && shown.IsVideo ? shown.Video : null;
            back.PendingPlace = video == null ? null : (Action)delegate { video.PrePlace(spot); }; // (VideoBack: with the video window's new size)
            try { MoveAtOnceCore(r, maximize); T("move: window pos done"); }
            finally { back.PendingPlace = null; }
        }

        void MoveAtOnceCore(Rect r, bool maximize)
        {
            var hwnd = new System.Windows.Interop.WindowInteropHelper(this).Handle;
            bool isMax = WindowState == WindowState.Maximized;
            if (hwnd == IntPtr.Zero || WindowState == WindowState.Minimized)
            {
                Left = r.Left; Top = r.Top; Width = r.Width; Height = r.Height; // (while minimized or maximized: its restored place)
                WindowState = maximize ? WindowState.Maximized : WindowState.Normal;
                return;
            }
            double d = Dpi();
            int x = (int)Math.Round(r.Left * d), y = (int)Math.Round(r.Top * d), w = (int)Math.Round(r.Width * d), h = (int)Math.Round(r.Height * d);
            if (!maximize && !isMax)
            {
                MoveWindowTo(hwnd, IntPtr.Zero, x, y, w, h, 0x4 | 0x10); // SWP_NOZORDER | SWP_NOACTIVATE
                return;
            }
            var wp = new WindowPlacement { Length = Marshal.SizeOf(typeof(WindowPlacement)) };
            PlaceRect now;
            if (!GetWindowPlacement(hwnd, ref wp) || !WindowRectOf(hwnd, out now))
            {
                Left = r.Left; Top = r.Top; Width = r.Width; Height = r.Height; // (while minimized or maximized: its restored place)
                WindowState = maximize ? WindowState.Maximized : WindowState.Normal;
                return;
            }
            // (The restored place is in "workspace" coordinates, off from the screen's by the taskbar when it sits left or
            // on top: the offset is read from where the window is now, or from WPF's RestoreBounds while maximized.)
            int ox, oy;
            if (!isMax) { ox = wp.Normal.Left - now.Left; oy = wp.Normal.Top - now.Top; }
            else { var rb = RestoreBounds; ox = wp.Normal.Left - (int)Math.Round(rb.Left * d); oy = wp.Normal.Top - (int)Math.Round(rb.Top * d); }
            var normal = new PlaceRect { Left = x + ox, Top = y + oy, Right = x + ox + w, Bottom = y + oy + h };
            if (maximize && !isMax)
            {
                // (SetWindowPlacement from a normal window to maximized sizes it twice: first to the restored place, then
                // maximized, the video placed ahead only for the first (seen with --case miniflash --front: 8-11 ms late).
                // So: maximized first, in one step from where it is, then its restored place, which doesn't move it.)
                ShowMaximized(hwnd, 3); // SW_SHOWMAXIMIZED
                wp = new WindowPlacement { Length = Marshal.SizeOf(typeof(WindowPlacement)) };
                if (!GetWindowPlacement(hwnd, ref wp)) return;
            }
            wp.Normal = normal;
            wp.ShowCmd = maximize ? 3 : 1; // SW_SHOWMAXIMIZED / SW_SHOWNORMAL
            wp.Flags = 0;
            SetWindowPlacement(hwnd, ref wp);
        }

        // Lays the window out now and places the video for it (the video window moved with the window already), so the
        // next frame on the screen has both: no frame of the window at its new size with the video still at the old place.
        void PlaceVideoAtOnce()
        {
            try
            {
                UpdateLayout();
                if (shown != null && shown.IsVideo && shown.Video.IsOwn) shown.Video.PlaceRightNow();
            }
            catch { }
            RoundCorners(); // (a size or state change can make WPF's chrome clear the window's region)
        }

        // Sizes the mini player to the current video's shape (sideways if rotated).
        void FitMiniWindow(bool entering)
        {
            int w, h;
            DisplaySize(shown, out w, out h);
            if (w <= 0 || h <= 0) return;
            miniAspect = (double)w / h;
            double nw = w >= h ? miniLong : miniLong * miniAspect;
            double nh = w >= h ? miniLong / miniAspect : miniLong;

            double left, top;
            Rect area;
            if (entering && !double.IsNaN(miniLeft))
            {
                left = miniLeft; // where you left it last time
                top = miniTop;
                area = WorkAreaAt(left + nw / 2, top + nh / 2);
            }
            else
            {
                area = WorkAreaAt(Left + Width / 2, Top + Height / 2);
                if (entering)
                {
                    left = area.Right - nw - 16; // first time: bottom-right corner, like picture-in-picture
                    top = area.Bottom - nh - 16;
                }
                else
                {
                    // New shape: keep the corner nearest the screen edge in place and grow away from it.
                    bool right = Left + Width / 2 > area.Left + area.Width / 2;
                    bool bottom = Top + Height / 2 > area.Top + area.Height / 2;
                    left = right ? Left + Width - nw : Left;
                    top = bottom ? Top + Height - nh : Top;
                }
            }
            left = Math.Max(area.Left, Math.Min(left, area.Right - nw));
            top = Math.Max(area.Top, Math.Min(top, area.Bottom - nh));

            fittingMini = true;
            double dd = Dpi();
            var fill = shown != null && shown.IsVideo && shown.Video.IsOwn ? shown.Video.FillSpot((int)Math.Round(nw * dd), (int)Math.Round(nh * dd), dd) : null;
            // 1.33.0, going in: the move right after the screen was drawn, so it is all on the next one.
            if (entering && MiniSync == "flush") { try { DwmFlush(); } catch { } T("flushed"); }
            enterWatch.Restart();
            MoveAtOnce(new Rect(left, top, nw, nh), false, fill); // 1.33.0: one step (from a maximized window too), the video placed in it
            T("fit: window moved");
            if (!entering) PlaceVideoAtOnce(); // (entering: ToggleMini does it once everything is set)
            else UpdateLayout(); // (its size events while fitting)
            T("fit: laid out");
            fittingMini = false;
            miniLeft = left;
            miniTop = top;
        }

        // Work area (screen minus taskbar) of the monitor at a point, in WPF units.
        Rect WorkAreaAt(double x, double y)
        {
            double d = Dpi();
            var mi = new MonitorInfo { Size = Marshal.SizeOf(typeof(MonitorInfo)) };
            var p = new NativePoint { X = (int)(x * d), Y = (int)(y * d) };
            if (!GetMonitorInfo(MonitorFromPoint(p, 2), ref mi)) return SystemParameters.WorkArea;
            return new Rect(mi.Work.Left / d, mi.Work.Top / d, (mi.Work.Right - mi.Work.Left) / d, (mi.Work.Bottom - mi.Work.Top) / d);
        }

        void OnMiniResized()
        {
            UpdateMiniUi();
            if (mini && !fittingMini && IsLoaded) miniLong = Math.Max(ActualWidth, ActualHeight); // remember your size
        }

        void OnMiniMoved()
        {
            if (mini && !fittingMini && IsLoaded)
            {
                miniLeft = Left;
                miniTop = Top;
            }
        }

        // A small window or mini player gets a smaller play button (a small mini player also no control bar, see UpdateControls).
        void UpdateMiniUi()
        {
            if (centerPlayBtn == null) return;
            double k = stage.ActualWidth < 520 || stage.ActualHeight < 340 ? 0.6 : 1; // small windows and the mini player
            centerPlayBtn.LayoutTransform = new ScaleTransform(k, k);
            if (shown != null) UpdateControls();
        }

        // Keeps the mini player's shape while you drag its edges (WM_SIZING).
        IntPtr WndProc(IntPtr hwnd, int msg, IntPtr wParam, IntPtr lParam, ref bool handled)
        {
            if (msg == 0x84 && mini && !CaptionOld) return MiniHitTest(hwnd, lParam, ref handled); // WM_NCHITTEST
            const int WM_SIZING = 0x0214;
            if (msg != WM_SIZING || !mini || miniAspect <= 0) return IntPtr.Zero;
            var r = (NativeRect)Marshal.PtrToStructure(lParam, typeof(NativeRect));
            int edge = wParam.ToInt32(); // 1 left, 2 right, 3 top, 4 top-left, 5 top-right, 6 bottom, 7 bottom-left, 8 bottom-right
            int w = r.Right - r.Left, h = r.Bottom - r.Top;
            if (edge == 3 || edge == 6)
                r.Right = r.Left + (int)Math.Round(h * miniAspect);  // dragging top/bottom: width follows
            else
            {
                h = (int)Math.Round(w / miniAspect);                // otherwise: height follows
                if (edge == 3 || edge == 4 || edge == 5) r.Top = r.Bottom - h;
                else r.Bottom = r.Top + h;
            }
            Marshal.StructureToPtr(r, lParam, false);
            handled = true;
            return new IntPtr(1);
        }
    }
}
