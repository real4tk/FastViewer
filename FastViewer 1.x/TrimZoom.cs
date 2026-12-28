// FastViewer 1.32.0: trim precision like Apple's. While a trim handle is dragged, holding still (or moving slowly)
// zooms the bar in, one step every 0.3 s, until the filmstrip shows single frames; moving fast zooms out a step; letting
// go zooms back out to the whole video. The handle stays where it is through every zoom (the zoom is centred on it):
// what changes is how far a pixel of mouse movement moves it. At the finest step one frame is one filmstrip picture wide,
// so any frame can be picked with the mouse alone. Near the bar's ends a zoomed bar scrolls on by itself.
// A thin line above the strip shows which part of the video the zoomed bar shows.

using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Linq;
using System.Threading;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;
using System.Windows.Media.Imaging;

namespace FastViewer
{
    partial class ViewerWindow
    {
        const double ZoomStillSpeed = 90;  // pixels a second: slower than this counts as holding still
        const double ZoomFastSpeed = 900;  // faster than this zooms out a step
        const double ZoomDwell = 0.3;      // seconds held still for each step in
        const double TrimZoomFactor = 5;         // each step shows a fifth of the time
        const double ZoomEdge = 24;        // pixels from the bar's ends where a zoomed bar scrolls on

        double trimViewStart, trimViewSpan;  // the part of the video the bar shows now (span 0 = all of it)
        double zoomFromStart, zoomFromSpan, zoomToStart, zoomToSpan, zoomAnchorFrom, zoomAnchorTo, zoomT = 1, zoomMs;
        internal int trimZoomLevel;          // 0 = the whole video
        double trimSpeed, trimStill, trimSinceStep, trimPointerX, trimLastMoveX;
        readonly Stopwatch trimMoveClock = new Stopwatch();
        bool trimMovedThisFrame;
        internal int trimZoomSteps;          // tests: how many steps were taken
        CancelFlag zoomCancel;
        string zoomKey;                      // file + turn of the frames below
        readonly Dictionary<long, BitmapSource> zoomFrames = new Dictionary<long, BitmapSource>(); // exact frames, by frame number
        readonly HashSet<long> zoomAsked = new HashSet<long>();
        readonly List<Image> zoomTiles = new List<Image>();
        long zoomFirstTile = long.MinValue, zoomLastTile = long.MinValue;
        int zoomTileFrames;                  // frames per picture at the current step
        DateTime zoomAskedAt;

        double TrimViewStart { get { return trimViewSpan > 0 ? trimViewStart : 0; } }
        double TrimViewSpan { get { return trimViewSpan > 0 ? trimViewSpan : Math.Max(0.001, TrimLength); } }
        bool TrimZoomed { get { return trimViewSpan > 0 && trimViewSpan < TrimLength - 1e-6; } }

        double TrimUsable { get { return Math.Max(1, F<FrameworkElement>("TrimTrack").ActualWidth - 2 * TrimHandle); } }

        // One filmstrip picture's width (as the whole-video strip has them).
        double TrimTileWidth
        {
            get
            {
                var box = F<System.Windows.Controls.Primitives.UniformGrid>("TrimFrames");
                return TrimUsable / Math.Max(1, box.Columns);
            }
        }

        double TrimFrameSeconds { get { return shown != null ? Math.Max(0.005, shown.FrameSeconds) : 1 / 30.0; } }

        // The finest step: one frame per filmstrip picture.
        double ZoomFinestSpan { get { return TrimFrameSeconds * TrimUsable / Math.Max(8, TrimTileWidth); } }

        int ZoomMaxLevel
        {
            get
            {
                double length = TrimLength, finest = ZoomFinestSpan;
                if (length <= finest * 1.5) return 0; // already frame by frame
                return Math.Max(1, (int)Math.Ceiling(Math.Log(length / finest) / Math.Log(TrimZoomFactor) - 1e-9));
            }
        }

        double ZoomSpanOf(int level)
        {
            if (level <= 0) return TrimLength;
            return Math.Max(ZoomFinestSpan, TrimLength / Math.Pow(TrimZoomFactor, level));
        }

        // At the finest step each picture is one frame and the handles snap to the edges between them: the start handle
        // sits just before the first frame kept, the end handle just after the last one. The times are put a hair inside
        // so the viewer shows exactly that frame (start: the first kept, end: the last kept) and saving keeps exactly
        // those frames (it keeps the frames that start at or after the start and before the end).
        bool TrimSingleFrames { get { return trimZoomLevel > 0 && trimZoomLevel == ZoomMaxLevel && zoomTileFrames == 1 && zoomT >= 1; } }

        double SnapToFrameEdge(char handle, double t)
        {
            double fs = TrimFrameSeconds;
            long k = (long)Math.Round(t / fs);
            return handle == 'A' ? Math.Max(0, k * fs - 0.0004) : Math.Min(TrimLength, k * fs - 0.001);
        }

        // ---------------------------------------------------------------- following the mouse

        void TrimZoomBegin(double x)
        {
            trimPointerX = trimLastMoveX = x;
            trimSpeed = 0;
            trimStill = 0;
            trimSinceStep = 1;
            trimMoveClock.Restart();
            Motion.Run("trimZoom", TrimZoomFrame);
        }

        // Each mouse move while dragging a handle: how fast the mouse goes (smoothed over ~60 ms).
        void TrimZoomMoved(double x)
        {
            double dt = Math.Max(0.001, trimMoveClock.Elapsed.TotalSeconds);
            trimMoveClock.Restart();
            double now = Math.Abs(x - trimLastMoveX) / dt, k = 1 - Math.Exp(-dt / 0.06);
            trimSpeed += (now - trimSpeed) * k;
            trimLastMoveX = trimPointerX = x;
            trimMovedThisFrame = true;
        }

        // Let go (or the mouse was taken away): back to the whole video.
        void TrimZoomEnd(char handle)
        {
            if (trimZoomLevel != 0 || TrimZoomed) ZoomToLevel(0, handle == 'B' ? 'B' : 'A', true);
        }

        // Once a screen frame while a handle is held, and while a zoom moves.
        bool TrimZoomFrame(double dt)
        {
            if (!trimming) { ResetTrimZoom(); return false; }
            bool dragging = trimDrag == 'A' || trimDrag == 'B';
            if (dragging)
            {
                if (!trimMovedThisFrame && trimMoveClock.Elapsed.TotalSeconds > 0.04) trimSpeed *= Math.Exp(-dt / 0.08); // standing still
                trimMovedThisFrame = false;
                trimSinceStep += dt;
                trimStill = trimSpeed < ZoomStillSpeed ? trimStill + dt : 0;
                if (trimStill >= ZoomDwell && trimZoomLevel < ZoomMaxLevel) { trimStill = 0; trimSinceStep = 0; ZoomToLevel(trimZoomLevel + 1, trimDrag, false); }
                else if (trimSpeed > ZoomFastSpeed && trimZoomLevel > 0 && trimSinceStep > 0.2) { trimSinceStep = 0; trimStill = 0; ZoomToLevel(trimZoomLevel - 1, trimDrag, false); }
                // Zoomed in, the mouse near an end of the bar: the bar scrolls on (faster the further out), the handle with it.
                if (trimZoomLevel > 0 && zoomT >= 1)
                {
                    double width = F<FrameworkElement>("TrimTrack").ActualWidth, over = 0;
                    if (trimPointerX < TrimHandle + ZoomEdge) over = trimPointerX - (TrimHandle + ZoomEdge);
                    else if (trimPointerX > width - TrimHandle - ZoomEdge) over = trimPointerX - (width - TrimHandle - ZoomEdge);
                    if (over != 0)
                    {
                        double span = TrimViewSpan, move = Math.Sign(over) * span * (0.5 + Math.Min(3, Math.Abs(over) / 30)) * dt;
                        double start = Math.Max(0, Math.Min(TrimLength - span, trimViewStart + move));
                        if (start != trimViewStart)
                        {
                            trimViewStart = start;
                            TrimDragTo(trimPointerX); // the handle follows the scrolling bar
                        }
                    }
                }
            }
            if (zoomT < 1) StepZoom(dt);
            PlaceZoomStrip();
            return dragging || zoomT < 1 || TrimZoomed;
        }

        // Starts a smooth zoom to `level`, centred on the handle (it stays where it is, unless the bar can't go further).
        void ZoomToLevel(int level, char handle, bool letGo)
        {
            if (!loopA.HasValue || !loopB.HasValue) return;
            level = Math.Max(0, Math.Min(ZoomMaxLevel, level));
            double t = (handle == 'B' ? loopB.Value : loopA.Value).TotalSeconds, length = TrimLength;
            double span = level == 0 ? length : ZoomSpanOf(level), usable = TrimUsable;
            double x = (TrimX(t) - TrimHandle) / usable; // where the handle is now, 0..1 along the bar
            x = Math.Max(0, Math.Min(1, x));
            double start = Math.Max(0, Math.Min(length - span, t - x * span));
            zoomFromStart = TrimViewStart; zoomFromSpan = TrimViewSpan;
            zoomToStart = start; zoomToSpan = span;
            zoomAnchorFrom = x; zoomAnchorTo = (t - start) / span;
            zoomAnchorTime = t;
            zoomT = 0;
            zoomMs = Motion.Ms(Motion.Normal);
            if (level != trimZoomLevel) trimZoomSteps++;
            trimZoomLevel = level;
            F<TextBlock>("TrimHint").Text = level == 0 ? TrimHintText
                : level == ZoomMaxLevel ? "Single frames. Let go to zoom out"
                : "Zoomed in. Hold still for single frames";
            if (letGo) Log("trim zoom: back to the whole video");
            else Log("trim zoom: step " + level + " of " + ZoomMaxLevel + ", " + span.ToString("0.###") + " s across the bar");
            if (zoomMs <= 0) StepZoom(1);
            if (!Motion.Running("trimZoom")) Motion.Run("trimZoom", TrimZoomFrame);
        }

        double zoomAnchorTime;

        void StepZoom(double dt)
        {
            zoomT = zoomMs <= 0 ? 1 : Math.Min(1, zoomT + dt * 1000 / zoomMs);
            double e = 1 - Math.Pow(1 - zoomT, 3); // decelerating
            // The span changes evenly in steps of zoom (a 5x step feels as quick as the next); the handle glides from
            // where it was to where it ends up.
            double span = zoomFromSpan * Math.Pow(zoomToSpan / zoomFromSpan, e);
            double anchor = zoomAnchorFrom + (zoomAnchorTo - zoomAnchorFrom) * e;
            double start = Math.Max(0, Math.Min(TrimLength - span, zoomAnchorTime - anchor * span));
            if (zoomT >= 1) { span = zoomToSpan; start = zoomToStart; }
            trimViewSpan = span >= TrimLength - 1e-6 ? 0 : span;
            trimViewStart = trimViewSpan > 0 ? start : 0;
            // The mouse keeps hold of the handle at its new place.
            char h = trimDrag == 'A' || trimDrag == 'B' ? trimDrag : '\0';
            if (h != '\0') trimGrab = trimPointerX - TrimX((h == 'A' ? loopA.Value : loopB.Value).TotalSeconds);
            PlaceTrim();
        }

        void ResetTrimZoom()
        {
            Motion.Stop("trimZoom");
            trimViewStart = trimViewSpan = 0;
            trimZoomLevel = 0;
            zoomT = 1;
            if (zoomCancel != null) zoomCancel.Cancelled = true;
            zoomCancel = null;
            var layer = F<Canvas>("TrimZoomFrames");
            layer.Visibility = Visibility.Collapsed;
            F<FrameworkElement>("TrimZoomMap").Opacity = 0;
        }

        // ---------------------------------------------------------------- the zoomed strip

        // Lays out the zoomed-in pictures (and the line that shows where they are). Each picture stands for a run of
        // frames that fits its width at this step (one frame at the finest); it shows its own frame once read, until
        // then the closest one there is.
        void PlaceZoomStrip()
        {
            var layer = F<Canvas>("TrimZoomFrames");
            var map = F<FrameworkElement>("TrimZoomMap");
            var s = shown;
            if (!trimming || s == null || !TrimZoomed)
            {
                if (layer.Visibility != Visibility.Collapsed) layer.Visibility = Visibility.Collapsed;
                if (map.Opacity != 0) map.Opacity = 0;
                return;
            }
            double length = TrimLength, usable = TrimUsable, fs = TrimFrameSeconds, start = TrimViewStart, span = TrimViewSpan;
            // The map line above the strip.
            map.Width = usable;
            Canvas.SetLeft(map, TrimHandle);
            map.Opacity = Math.Min(1, (1 - span / length) * 4);
            var win = F<FrameworkElement>("TrimZoomWin");
            win.Width = Math.Max(3, usable * span / length);
            win.Margin = new Thickness(Math.Min(usable - win.Width, usable * start / length), 0, 0, 0);

            // Pictures: sized for the step zoomed to (they stretch while the zoom moves), so they don't jump about.
            double stepSpan = zoomToSpan > 0 && zoomToSpan < length ? zoomToSpan : span;
            int per = Math.Max(1, (int)Math.Round(stepSpan * TrimTileWidth / usable / fs));
            if (per != zoomTileFrames) { zoomTileFrames = per; zoomFirstTile = long.MinValue; }
            double tileSec = per * fs, tileW = tileSec * usable / span;
            long first = (long)Math.Floor(start / tileSec), last = (long)Math.Floor(Math.Min(length - 1e-6, start + span) / tileSec);
            int count = (int)Math.Max(0, Math.Min(400, last - first + 1));
            while (zoomTiles.Count < count)
            {
                var img = new Image { Stretch = Stretch.UniformToFill, Height = 48, ClipToBounds = true };
                zoomTiles.Add(img);
                layer.Children.Add(img);
            }
            for (int i = 0; i < zoomTiles.Count; i++)
            {
                var img = zoomTiles[i];
                if (i >= count) { if (img.Visibility != Visibility.Collapsed) img.Visibility = Visibility.Collapsed; continue; }
                long tile = first + i;
                img.Visibility = Visibility.Visible;
                Canvas.SetLeft(img, (tile * tileSec - start) * usable / span);
                img.Width = Math.Max(1, tileW - (tileW > 12 ? 1 : 0)); // (a hairline between single frames)
                long frameNo = tile * per + per / 2;
                var pic = ZoomPicture(frameNo, per);
                if (img.Source != pic) img.Source = pic;
            }
            if (layer.Visibility != Visibility.Visible) layer.Visibility = Visibility.Visible;
            // Ask for the frames on show (not while a zoom is moving: the step it ends on is what counts).
            if (zoomT >= 1 && (first != zoomFirstTile || last != zoomLastTile) && (DateTime.UtcNow - zoomAskedAt).TotalMilliseconds > 60)
            {
                zoomFirstTile = first; zoomLastTile = last;
                AskZoomFrames(s, first, last, per);
            }
        }

        // The best picture there is for frame `frameNo`: its own, else a read frame within the same picture's run, else the
        // whole-video strip's closest picture.
        BitmapSource ZoomPicture(long frameNo, int per)
        {
            BitmapSource pic;
            if (zoomFrames.TryGetValue(frameNo, out pic)) return pic;
            for (long d = 1; d <= per / 2 + 1; d++)
            {
                if (zoomFrames.TryGetValue(frameNo - d, out pic)) return pic;
                if (zoomFrames.TryGetValue(frameNo + d, out pic)) return pic;
            }
            var all = filmFrames;
            if (all == null || all.Length == 0) return null;
            int at = (int)Math.Max(0, Math.Min(all.Length - 1, Math.Floor((frameNo + 0.5) * TrimFrameSeconds / Math.Max(0.001, TrimLength) * all.Length)));
            for (int d = 0; d < all.Length; d++)
            {
                if (at - d >= 0 && all[at - d] != null) return all[at - d];
                if (at + d < all.Length && all[at + d] != null) return all[at + d];
            }
            return null;
        }

        // Reads the frames for tiles first..last in the background (one reader, in time order; an older ask is dropped).
        void AskZoomFrames(Slot s, long first, long last, int per)
        {
            int turn;
            rotations.TryGetValue(s.File, out turn);
            string key = s.File + "|" + turn;
            if (key != zoomKey) { zoomFrames.Clear(); zoomAsked.Clear(); zoomKey = key; }
            if (zoomFrames.Count > 1500) { zoomFrames.Clear(); zoomAsked.Clear(); } // (~25 MB at most)
            if (zoomCancel != null) { zoomCancel.Cancelled = true; zoomCancel = null; zoomAsked.Clear(); } // (an older ask: what it didn't get to is asked again here if still on show)
            var wanted = new List<long>();
            for (long tile = first - 2; tile <= last + 2; tile++)
            {
                long n = tile * per + per / 2;
                if (n < 0 || n * TrimFrameSeconds >= TrimLength) continue;
                if (!zoomFrames.ContainsKey(n) && !zoomAsked.Contains(n)) wanted.Add(n);
            }
            if (wanted.Count == 0) return;
            var cancel = zoomCancel = new CancelFlag();
            foreach (var n in wanted) zoomAsked.Add(n);
            zoomAskedAt = DateTime.UtcNow;
            double fs = TrimFrameSeconds;
            var times = wanted.Select(n => (n + 0.5) * fs).ToArray(); // the middle of each frame: surely that frame
            var numbers = wanted.ToArray();
            int pixels = (int)Math.Ceiling(48 * Dpi());
            string file = s.File;
            var watch = Stopwatch.StartNew();
            var thread = new Thread(delegate()
            {
                int got = 0;
                try
                {
                    VideoConverter.FramesAt(file, length => times, fs, pixels, turn, delegate(int i, int w, int h, int[] px)
                    {
                        var bmp = BitmapSource.Create(w, h, 96, 96, PixelFormats.Bgr32, null, px, w * 4);
                        bmp.Freeze();
                        got++;
                        long n = numbers[i];
                        Dispatcher.BeginInvoke(new Action(delegate
                        {
                            if (zoomKey != key) return;
                            zoomFrames[n] = bmp;
                            if (trimming) PlaceZoomStrip();
                        }));
                    }, cancel);
                }
                catch { }
                long ms = watch.ElapsedMilliseconds;
                Dispatcher.BeginInvoke(new Action(delegate
                {
                    if (cancel == zoomCancel) zoomCancel = null;
                    if (cancel.Cancelled) foreach (var n in numbers) if (!zoomFrames.ContainsKey(n)) zoomAsked.Remove(n);
                    lastZoomRead = got + " of " + numbers.Length + " frames in " + ms + " ms";
                    Log("trim zoom: read " + lastZoomRead + (cancel.Cancelled ? " (dropped: the bar moved on)" : ""));
                }));
            }) { IsBackground = true, Priority = ThreadPriority.BelowNormal, Name = "Trim zoom frames" };
            thread.Start();
        }

        internal string lastZoomRead; // tests
    }
}
