// FastViewer: saves videos with Windows' own video tools (Media Foundation), for "Make compatible copy"
// and "Trim". The result is a standard .mp4 (H.264 video, AAC sound) that plays and gets thumbnails
// everywhere, stored upright and in normal (non-HDR) colours.

using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Text;
using System.Runtime.InteropServices;

namespace FastViewer
{
    class CancelFlag
    {
        public volatile bool Cancelled;
    }

    // Extras for Convert (all optional): a size limit, a part of the picture, fewer frames, or the finished
    // pictures handed over instead of written to a file (for making a GIF).
    class ConvertOptions
    {
        public int VideoBitrate;      // bits a second; 0 = plenty for the picture's size
        public int AudioBitrate;      // 96000, 128000, 160000 or 192000; 0 = 192000
        public int MaxShort, MaxLong; // shrink until the short / long side is at most this many pixels; 0 = keep
        public double MaxFps;         // leave frames out evenly, down to about this many a second; 0 = keep
        public double[] Crop;         // the part to keep: x, y, width, height, each 0..1 of the picture as shown; null = all
        public Action<int[], int, int, long> Frame; // instead of a file: each picture (pixels, width, height, time in 100 ns)
        public Action<int[], int, int, long> Paint; // draws on each finished picture before it's saved (burned-in captions): pixels, width, height, time in 100 ns
        public double Speed;          // play it this many times as fast (0 or 1: as it is); the sound changes pitch with it, as in the viewer
        public bool KeepTracks;       // every sound track saved as its own track, whatever the Sound setting says
        public double Level = 1;      // Even out volume (Loudness.cs): the sound this much louder or quieter (mixed into one track)
        public int OutSoundTracks;    // filled in: the sound tracks that were written
        public int OutWidth, OutHeight; // filled in: the size that was made
        public double OutFps;
    }

    static partial class VideoConverter
    {
        public static string LastInfo = "";
        // rotation: clockwise degrees to turn the picture (0/90/180/270). progress: 0..1.
        public static void Convert(string source, string target, TimeSpan? from, TimeSpan? to, int rotation,
                                   Action<double> progress, CancelFlag cancel, ConvertOptions o = null)
        {
            if (o == null) o = new ConvertOptions();
            Check(MFStartup(0x00020070, 0), "starting Windows' video tools");
            IMFSourceReader reader = null;
            IMFSinkWriter writer = null;
            try
            {
                // Reader: decodes the original. "Advanced video processing" converts to plain RGB pictures
                // and, where Windows supports it, HDR to normal colours.
                IMFAttributes ra;
                Check(MFCreateAttributes(out ra, 2), "setting up");
                ra.SetUINT32(ref G.MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, 1);
                Check(MFCreateSourceReaderFromURL(source, ra, out reader), "opening the video");
                reader.SetStreamSelection(ALL_STREAMS, false);
                Check(reader.SetStreamSelection(FIRST_VIDEO, true), "finding the picture in the video");

                IMFMediaType want;
                MFCreateMediaType(out want);
                want.SetGUID(ref G.MF_MT_MAJOR_TYPE, ref G.MFMediaType_Video);
                want.SetGUID(ref G.MF_MT_SUBTYPE, ref G.MFVideoFormat_RGB32);
                want.SetUINT32(ref G.MF_MT_VIDEO_PRIMARIES, 2);   // BT.709 colours
                want.SetUINT32(ref G.MF_MT_TRANSFER_FUNCTION, 7); // sRGB brightness curve
                Check(reader.SetCurrentMediaType(FIRST_VIDEO, IntPtr.Zero, want), "decoding the video (is its codec installed?)");
                IMFMediaType vin;
                Check(reader.GetCurrentMediaType(FIRST_VIDEO, out vin), "reading the video format");
                long packed;
                Check(vin.GetUINT64(ref G.MF_MT_FRAME_SIZE, out packed), "reading the video size");
                int w = (int)(packed >> 32), h = (int)(packed & 0xFFFFFFFF);
                long rate;
                if (vin.GetUINT64(ref G.MF_MT_FRAME_RATE, out rate) < 0 || (rate & 0xFFFFFFFF) == 0) rate = (30L << 32) | 1;
                double fps = (double)(rate >> 32) / (rate & 0xFFFFFFFF);
                int stride;
                if (vin.GetUINT32(ref G.MF_MT_DEFAULT_STRIDE, out stride) < 0) stride = w * 4;
                bool bottomUp = stride < 0;

                // Windows' decoder may already have turned the picture using the file's own rotation tag.
                IMFMediaType native;
                int nativeTurn = 0, outTurn = 0, nw = w, nh = h;
                int[] nativeArea = null;
                if (reader.GetNativeMediaType(FIRST_VIDEO, 0, out native) >= 0)
                {
                    native.GetUINT32(ref G.MF_MT_VIDEO_ROTATION, out nativeTurn);
                    long np;
                    if (native.GetUINT64(ref G.MF_MT_FRAME_SIZE, out np) >= 0) { nw = (int)(np >> 32); nh = (int)(np & 0xFFFFFFFF); }
                    nativeArea = ReadArea(native, nw, nh);
                    Marshal.ReleaseComObject(native);
                }
                vin.GetUINT32(ref G.MF_MT_VIDEO_ROTATION, out outTurn);
                LastInfo = "native " + nw + "x" + nh + " rot " + nativeTurn + ", decoded " + w + "x" + h + " rot " + outTurn + ", asked " + rotation;
                if (nativeTurn != 0 && outTurn == 0)
                    rotation = ((rotation - nativeTurn) % 360 + 360) % 360; // only add what's still missing

                // Only the visible part: videos are often stored a few pixels bigger (e.g. 1088 rows for 1080).
                int ax = 0, ay = 0, aw = w, ah = h;
                var visible = ReadArea(vin, w, h);
                if (visible == null && nativeArea != null && (nativeTurn == 0 || outTurn == 0))
                {
                    // The original says which part is visible (the rest is padding at its bottom/right);
                    // turn that area the same way Windows turned the picture.
                    int x = nativeArea[0], y = nativeArea[1], vw = nativeArea[2], vh = nativeArea[3];
                    switch (nativeTurn == 0 ? 0 : nativeTurn)
                    {
                        case 90: visible = new[] { nh - (y + vh), x, vh, vw }; break;
                        case 180: visible = new[] { nw - (x + vw), nh - (y + vh), vw, vh }; break;
                        case 270: visible = new[] { y, nw - (x + vw), vh, vw }; break;
                        default: visible = nativeArea; break;
                    }
                    if (visible[0] < 0 || visible[1] < 0 || visible[0] + visible[2] > w || visible[1] + visible[3] > h) visible = null;
                }
                if (visible != null) { ax = visible[0]; ay = visible[1]; aw = visible[2]; ah = visible[3]; }                LastInfo += ", visible " + aw + "x" + ah;

                bool sideways = rotation == 90 || rotation == 270;
                int tw = sideways ? ah : aw, th = sideways ? aw : ah; // the picture as it's shown
                // The part to keep (all of it unless asked), then how big it's saved. H.264 wants even sizes.
                int cx = 0, cy = 0, cw = tw, ch = th;
                if (o.Crop != null)
                {
                    cx = Math.Max(0, Math.Min(tw - 2, (int)Math.Round(o.Crop[0] * tw)));
                    cy = Math.Max(0, Math.Min(th - 2, (int)Math.Round(o.Crop[1] * th)));
                    cw = Math.Max(2, Math.Min(tw - cx, (int)Math.Round(o.Crop[2] * tw)));
                    ch = Math.Max(2, Math.Min(th - cy, (int)Math.Round(o.Crop[3] * th)));
                }
                cw &= ~1;
                ch &= ~1;
                int ow = cw, oh = ch;
                double shrink = 1;
                if (o.MaxShort > 0) shrink = Math.Min(shrink, (double)o.MaxShort / Math.Min(cw, ch));
                if (o.MaxLong > 0) shrink = Math.Min(shrink, (double)o.MaxLong / Math.Max(cw, ch));
                if (shrink < 1)
                {
                    ow = Math.Max(2, (int)Math.Round(cw * shrink) & ~1);
                    oh = Math.Max(2, (int)Math.Round(ch * shrink) & ~1);
                }
                // Fewer frames a second: every 2nd, 3rd... one is kept.
                int every = o.MaxFps > 0 && fps > o.MaxFps * 1.2 ? Math.Max(1, (int)Math.Round(fps / o.MaxFps)) : 1;
                long outRate = Pack((int)(rate >> 32), (int)(rate & 0xFFFFFFFF) * every);
                o.OutWidth = ow;
                o.OutHeight = oh;
                // Another speed (Keep speed): the pictures get earlier or later times and the sound is stretched to match, with
                // the pitch it has when played at that speed. Faster never means more pictures a second than the original
                // had (or 60): the extra ones are left out evenly.
                double speedBy = o.Speed > 0 && Math.Abs(o.Speed - 1) > 0.001 ? o.Speed : 1, outFps = fps / every;
                bool sped = speedBy != 1;
                long tick = 0, lastSlot = -1;
                if (sped)
                {
                    every = 1;
                    outFps = Math.Min(fps * speedBy, Math.Max(fps, 60));
                    if (o.MaxFps > 0 && outFps > o.MaxFps * 1.2) outFps /= Math.Max(1, Math.Round(outFps / o.MaxFps));
                    outRate = Pack((int)Math.Round(outFps * 1000), 1000);
                    tick = (long)(1e7 / outFps);
                }
                o.OutFps = outFps;

                // The sound: the first track, or all of them. The reader reports samples by the file's own stream number.
                var audioStreams = new System.Collections.Generic.List<int>();
                var audioIn = new System.Collections.Generic.List<IMFMediaType>();
                var audioShape = new System.Collections.Generic.List<int[]>(); // channels, samples a second
                var audioFound = new System.Collections.Generic.List<int>();
                int videoIndex = -1;
                for (int i = 0; i < 64; i++)
                {
                    IMFMediaType t;
                    if (reader.GetNativeMediaType(i, 0, out t) < 0) break;
                    Guid major;
                    t.GetGUID(ref G.MF_MT_MAJOR_TYPE, out major);
                    Marshal.ReleaseComObject(t);
                    bool selected;
                    reader.GetStreamSelection(i, out selected);
                    if (selected && major == G.MFMediaType_Video && videoIndex < 0) videoIndex = i;
                    if (major == G.MFMediaType_Audio && o.Frame == null) audioFound.Add(i);
                }
                // Every sound track is kept, in the file's own order (Windows hands an .mp4's tracks out last one first).
                var inOrder = FileOrder(source, audioFound, cancel);
                LastInfo += ", sound streams " + string.Join("/", audioFound) + (inOrder == null ? " (Windows' order)" : " -> the file's order " + string.Join("/", inOrder));
                if (inOrder != null) audioFound = inOrder;
                // Several tracks become one (Tracks.cs): each at its own volume, the left-out ones not even decoded.
                TrackMixer mixer = null;
                var mixGain = new System.Collections.Generic.Dictionary<int, double>();
                var mixSlot = new System.Collections.Generic.Dictionary<int, int>(); // the file's stream number -> the mixer's track
                double[] gains = null;
                if (gains == null && !o.KeepTracks && audioFound.Count >= 2) gains = SoundMixing.For(source, cancel);
                if (o.Level > 0 && Math.Abs(o.Level - 1) > 0.001 && !o.KeepTracks && o.Frame == null)
                {
                    if (gains == null && audioFound.Count == 1) gains = new[] { 1.0 };
                    if (gains != null) gains = gains.Select(g => g * o.Level).ToArray(); // (the mixer bends peaks over smoothly)
                }
                if (gains != null && audioFound.Count >= 1)
                {
                    var kept = new System.Collections.Generic.List<int>();
                    for (int k = 0; k < audioFound.Count; k++)
                        if (k < gains.Length && gains[k] > 0) { kept.Add(audioFound[k]); mixGain[audioFound[k]] = gains[k]; }
                    audioFound = kept;
                    if (kept.Count > 1 || (kept.Count == 1 && Math.Abs(gains.First(g => g > 0) - 1) > 0.001)) mixer = new TrackMixer();
                    LastInfo += ", mixed " + string.Join("/", gains.Select(g => (g * 100).ToString("0")));
                }
                // At another speed every track goes through a mixer (one each when they stay separate): that is where it is stretched.
                bool perTrack = sped && mixer == null && o.Frame == null;
                var mixers = new System.Collections.Generic.List<TrackMixer>();
                var mixOuts = new System.Collections.Generic.List<int>();   // the writer's stream of each mixer
                var stretch = new System.Collections.Generic.List<SoundStretch>();
                var mixOf = new System.Collections.Generic.Dictionary<int, int>(); // the file's stream number -> its mixer
                if (mixer != null) mixers.Add(mixer);
                if (sped) LastInfo += ", speed " + speedBy.ToString("0.##", System.Globalization.CultureInfo.InvariantCulture);
                foreach (int i in audioFound)
                {
                    if (reader.SetStreamSelection(i, true) < 0) continue;
                    IMFMediaType a, ain = null;
                    MFCreateMediaType(out a);
                    a.SetGUID(ref G.MF_MT_MAJOR_TYPE, ref G.MFMediaType_Audio);
                    a.SetGUID(ref G.MF_MT_SUBTYPE, ref G.MFAudioFormat_PCM);
                    a.SetUINT32(ref G.MF_MT_AUDIO_BITS_PER_SAMPLE, 16);
                    if (mixer != null || perTrack)
                    {
                        // Every track in the same shape, so they can be added up.
                        a.SetUINT32(ref G.MF_MT_AUDIO_NUM_CHANNELS, 2);
                        a.SetUINT32(ref G.MF_MT_AUDIO_SAMPLES_PER_SECOND, TrackMixer.Rate);
                        a.SetUINT32(ref G.MF_MT_AUDIO_BLOCK_ALIGNMENT, 4);
                        a.SetUINT32(ref G.MF_MT_AUDIO_AVG_BYTES_PER_SECOND, TrackMixer.Rate * 4);
                    }
                    bool ok = reader.SetCurrentMediaType(i, IntPtr.Zero, a) >= 0 && reader.GetCurrentMediaType(i, out ain) >= 0;
                    int channels = 0, sampleRate = 0;
                    if (ok && (mixer != null || perTrack))
                    {
                        ain.GetUINT32(ref G.MF_MT_AUDIO_NUM_CHANNELS, out channels);
                        ain.GetUINT32(ref G.MF_MT_AUDIO_SAMPLES_PER_SECOND, out sampleRate);
                        ok = channels == 2 && sampleRate == TrackMixer.Rate;
                        if (ok && perTrack) { mixers.Add(new TrackMixer()); mixOf[i] = mixers.Count - 1; mixSlot[i] = mixers[mixers.Count - 1].AddTrack(1); }
                        else if (ok) { mixOf[i] = 0; mixSlot[i] = mixer.AddTrack(mixGain[i]); }
                    }
                    else if (ok)
                    {
                        ain.GetUINT32(ref G.MF_MT_AUDIO_NUM_CHANNELS, out channels);
                        ain.GetUINT32(ref G.MF_MT_AUDIO_SAMPLES_PER_SECOND, out sampleRate);
                        if (channels > 2 || (sampleRate != 44100 && sampleRate != 48000))
                        {
                            // The AAC encoder takes 44.1/48 kHz, mono or stereo: let Windows convert.
                            channels = Math.Min(Math.Max(channels, 1), 2);
                            sampleRate = 48000;
                            a.SetUINT32(ref G.MF_MT_AUDIO_NUM_CHANNELS, channels);
                            a.SetUINT32(ref G.MF_MT_AUDIO_SAMPLES_PER_SECOND, sampleRate);
                            a.SetUINT32(ref G.MF_MT_AUDIO_BLOCK_ALIGNMENT, channels * 2);
                            a.SetUINT32(ref G.MF_MT_AUDIO_AVG_BYTES_PER_SECOND, channels * 2 * sampleRate);
                            ok = reader.SetCurrentMediaType(i, IntPtr.Zero, a) >= 0 && reader.GetCurrentMediaType(i, out ain) >= 0;
                        }
                    }
                    if (!ok) { reader.SetStreamSelection(i, false); continue; }
                    audioStreams.Add(i);
                    audioIn.Add(ain);
                    audioShape.Add(new[] { channels, sampleRate });
                }

                // Writer: H.264 + AAC in an .mp4 (whatever the file is called while it's being made).
                int vs = -1;
                var audioOut = new System.Collections.Generic.Dictionary<int, int>(); // the file's stream number -> the writer's
                if (o.Frame == null)
                {
                    IMFAttributes wa;
                    MFCreateAttributes(out wa, 2);
                    wa.SetUINT32(ref G.MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, Environment.GetEnvironmentVariable("FASTVIEWER_NOHW") == null ? 1 : 0);
                    wa.SetGUID(ref G.MF_TRANSCODE_CONTAINERTYPE, ref G.MFTranscodeContainerType_MPEG4);
                    if (File.Exists(target)) File.Delete(target);
                    Check(MFCreateSinkWriterFromURL(target, IntPtr.Zero, wa, out writer), "creating the new file");

                    IMFMediaType vo;
                    MFCreateMediaType(out vo);
                    vo.SetGUID(ref G.MF_MT_MAJOR_TYPE, ref G.MFMediaType_Video);
                    vo.SetGUID(ref G.MF_MT_SUBTYPE, ref G.MFVideoFormat_H264);
                    vo.SetUINT32(ref G.MF_MT_AVG_BITRATE, o.VideoBitrate > 0 ? o.VideoBitrate : (int)Math.Min(40e6, Math.Max(2e6, ow * (double)oh * outFps * 0.12)));
                    vo.SetUINT32(ref G.MF_MT_INTERLACE_MODE, 2); // progressive
                    vo.SetUINT64(ref G.MF_MT_FRAME_SIZE, Pack(ow, oh));
                    vo.SetUINT64(ref G.MF_MT_FRAME_RATE, outRate);
                    vo.SetUINT64(ref G.MF_MT_PIXEL_ASPECT_RATIO, Pack(1, 1));
                    vo.SetUINT32(ref G.MF_MT_MPEG2_PROFILE, 100); // H.264 High profile
                    Check(writer.AddStream(vo, out vs), "setting up the H.264 encoder");

                    IMFMediaType vi;
                    MFCreateMediaType(out vi);
                    vi.SetGUID(ref G.MF_MT_MAJOR_TYPE, ref G.MFMediaType_Video);
                    vi.SetGUID(ref G.MF_MT_SUBTYPE, ref G.MFVideoFormat_RGB32);
                    vi.SetUINT32(ref G.MF_MT_INTERLACE_MODE, 2);
                    vi.SetUINT64(ref G.MF_MT_FRAME_SIZE, Pack(ow, oh));
                    vi.SetUINT64(ref G.MF_MT_FRAME_RATE, outRate);
                    vi.SetUINT64(ref G.MF_MT_PIXEL_ASPECT_RATIO, Pack(1, 1));
                    vi.SetUINT32(ref G.MF_MT_DEFAULT_STRIDE, ow * 4); // we hand over pictures top row first
                    Check(writer.SetInputMediaType(vs, vi, IntPtr.Zero), "setting up the video encoder input");

                    for (int k = 0; k < (mixer != null ? Math.Min(1, audioStreams.Count) : audioStreams.Count); k++)
                    {
                        IMFMediaType ao;
                        MFCreateMediaType(out ao);
                        ao.SetGUID(ref G.MF_MT_MAJOR_TYPE, ref G.MFMediaType_Audio);
                        ao.SetGUID(ref G.MF_MT_SUBTYPE, ref G.MFAudioFormat_AAC);
                        ao.SetUINT32(ref G.MF_MT_AUDIO_BITS_PER_SAMPLE, 16);
                        ao.SetUINT32(ref G.MF_MT_AUDIO_SAMPLES_PER_SECOND, audioShape[k][1]);
                        ao.SetUINT32(ref G.MF_MT_AUDIO_NUM_CHANNELS, audioShape[k][0]);
                        ao.SetUINT32(ref G.MF_MT_AUDIO_AVG_BYTES_PER_SECOND, (o.AudioBitrate > 0 ? o.AudioBitrate : 192000) / 8);
                        int aus;
                        Check(writer.AddStream(ao, out aus), "setting up the AAC sound encoder");
                        Check(writer.SetInputMediaType(aus, audioIn[k], IntPtr.Zero), "setting up the sound encoder input");
                        if (mixer != null || perTrack) { mixOuts.Add(aus); stretch.Add(sped ? new SoundStretch { Speed = speedBy } : null); }
                        else audioOut[audioStreams[k]] = aus;
                    }
                    o.OutSoundTracks = mixer != null ? Math.Min(1, audioStreams.Count) : audioStreams.Count;
                    Check(writer.BeginWriting(), "starting to write");
                }

                long start = from.HasValue ? from.Value.Ticks : 0; // TimeSpan ticks are Media Foundation's 100 ns units
                long end = to.HasValue ? to.Value.Ticks : long.MaxValue;
                long duration = Duration(reader);
                long span = Math.Max(1, Math.Min(end, duration > 0 ? duration : end) - start);
                // Players skip the start of each track as the file says ("edit list": phone pre-roll, encoder
                // delay). Windows' reader doesn't: it delivers those samples, stamped that amount later.
                // So a sample's real time is its stamp minus twice the skip; anything before 0 is dropped.
                long firstVideo = (long)(2 * VideoInfo.EditStart(source, "vide") * 1e7);
                long firstAudio = (long)(2 * VideoInfo.EditStart(source, "soun") * 1e7);
                // Each sound track has its own skip (a clip cut in Medal's editor: 21 ms for the first, 243 ms for the others).
                var audioSkip = new System.Collections.Generic.Dictionary<int, long>();
                if (inOrder != null)
                    for (int k = 1; k < inOrder.Count; k++) audioSkip[inOrder[k]] = (long)(2 * VideoInfo.EditStart(source, "soun", k) * 1e7);
                LastInfo += ", skip video " + firstVideo / 20000 + " ms / sound " + firstAudio / 20000 + " ms";                if (start > 0) Seek(reader, start);

                bool videoDone = false;
                var audioDone = new System.Collections.Generic.HashSet<int>();
                int[] inPx = null, cutPx = null, outPx = null;
                var scaler = new Scaler();
                long frameNo = 0;
                while (!(videoDone && audioDone.Count >= audioStreams.Count))
                {
                    if (cancel.Cancelled) return;
                    int index, flags;
                    long time;
                    IMFSample sample;
                    Check(reader.ReadSample(ANY_STREAM, 0, out index, out flags, out time, out sample), "reading the video");
                    if ((flags & 1) != 0) throw new Exception("Windows couldn't read this video.");
                    bool isVideo = index == videoIndex;
                    if ((flags & 2) != 0) // end of this stream
                    {
                        if (isVideo) videoDone = true; else audioDone.Add(index);
                    }
                    if (mixers.Count > 0 && writer != null && mixOuts.Count > 0)
                    {
                        int track;
                        if ((flags & 0x20) != 0 && mixSlot.TryGetValue(index, out track))
                        {
                            // The decoder found out more about the sound once it started (some AAC has twice the samples its header says).
                            IMFMediaType now;
                            if (reader.GetCurrentMediaType(index, out now) >= 0)
                            {
                                int nowCh, nowHz;
                                now.GetUINT32(ref G.MF_MT_AUDIO_NUM_CHANNELS, out nowCh);
                                now.GetUINT32(ref G.MF_MT_AUDIO_SAMPLES_PER_SECOND, out nowHz);
                                mixers[mixOf[index]].Shape(track, nowCh, nowHz);
                                Marshal.ReleaseComObject(now);
                            }
                        }
                        foreach (int ended in audioDone) if (mixSlot.TryGetValue(ended, out track)) mixers[mixOf[ended]].End(track);
                        for (int k = 0; k < mixOuts.Count; k++) WriteMixed(writer, mixOuts[k], mixers[k], false, stretch[k]);
                    }
                    if (sample == null) continue;
                    try
                    {
                        long ownSkip;
                        time -= isVideo ? firstVideo : audioSkip.TryGetValue(index, out ownSkip) ? ownSkip : firstAudio; // every track starts at 0
                        if (time > end)
                        {
                            if (isVideo) videoDone = true; else audioDone.Add(index);
                            continue;
                        }
                        if (time < start) continue; // before the clip (the reader starts at the keyframe before it)
                        long newTime = time - start;
                        if (isVideo)
                        {
                            long outTime = newTime;
                            if (sped)
                            {
                                outTime = (long)(newTime / speedBy);
                                long slot = (outTime + tick / 2) / tick;
                                if (slot <= lastSlot) continue; // faster than the pictures a second it may have: left out
                                lastSlot = slot;
                            }
                            else if (frameNo++ % every != 0) continue; // left out for a lower frame rate
                            long d;
                            bool timed = sample.GetSampleDuration(out d) >= 0;
                            if (writer != null && o.Paint == null && rotation == 0 && !bottomUp && ow == w && oh == h && ax == 0 && ay == 0 && cx == 0 && cy == 0)
                            {
                                sample.SetSampleTime(outTime);
                                if (sped) sample.SetSampleDuration(tick);
                                else if (timed && every > 1) sample.SetSampleDuration(d * every);
                                Check(writer.WriteSample(vs, sample), "writing the video");
                            }
                            else
                            {
                                if (inPx == null)
                                {
                                    inPx = new int[w * h];
                                    cutPx = new int[cw * ch];
                                    outPx = ow == cw && oh == ch ? cutPx : new int[ow * oh];
                                }
                                Turn(sample, inPx, cutPx, w, h, ax, ay, aw, ah, cw, ch, cx, cy, rotation, bottomUp);
                                if (outPx != cutPx) scaler.Shrink(cutPx, cw, ch, outPx, ow, oh);
                                if (o.Paint != null) o.Paint(outPx, ow, oh, newTime);
                                if (o.Frame != null) o.Frame(outPx, ow, oh, outTime);
                                else
                                {
                                    var made = MakeSample(outPx, ow, oh);
                                    made.SetSampleTime(outTime);
                                    if (sped) made.SetSampleDuration(tick);
                                    else if (timed) made.SetSampleDuration(d * every);
                                    Check(writer.WriteSample(vs, made), "writing the video");
                                    Marshal.ReleaseComObject(made);
                                }
                            }
                            progress(Math.Min(1, Math.Max(0, (double)newTime / span)));
                        }
                        else
                        {
                            int aus;
                            if (mixers.Count > 0)
                            {
                                if (writer != null && mixOuts.Count > 0 && mixSlot.TryGetValue(index, out aus)) mixers[mixOf[index]].Add(aus, newTime, sample);
                                continue;
                            }
                            if (writer == null || !audioOut.TryGetValue(index, out aus)) continue;
                            sample.SetSampleTime(newTime);
                            Check(writer.WriteSample(aus, sample), "writing the sound");
                        }
                    }
                    finally { Marshal.ReleaseComObject(sample); }
                }
                if (writer != null) for (int k = 0; k < mixOuts.Count; k++) WriteMixed(writer, mixOuts[k], mixers[k], true, stretch[k]);
                if (writer != null) Check(writer.DoFinalize(), "finishing the file");
                progress(1);
            }
            finally
            {
                if (writer != null) Marshal.ReleaseComObject(writer);
                if (reader != null) Marshal.ReleaseComObject(reader);
                MFShutdown();
            }
        }

        // Copies one decoded picture into outPx, turned clockwise and stored top row first.
        // (ax, ay, aw, ah) is the visible part of the w x h decoded picture; of that picture once turned, the
        // ow x oh part starting at (cx, cy) is kept.
        static void Turn(IMFSample sample, int[] inPx, int[] outPx, int w, int h, int ax, int ay, int aw, int ah,
                         int ow, int oh, int cx, int cy, int rotation, bool bottomUp)
        {
            IMFMediaBuffer buffer;
            Check(sample.ConvertToContiguousBuffer(out buffer), "reading a picture");
            IntPtr data;
            int max, length;
            buffer.Lock(out data, out max, out length);
            Marshal.Copy(data, inPx, 0, Math.Min(inPx.Length, length / 4));
            buffer.Unlock();
            Marshal.ReleaseComObject(buffer);

            System.Threading.Tasks.Parallel.For(0, oh, delegate(int oy)
            {
                int o = oy * ow, ty = oy + cy;
                for (int ox = 0; ox < ow; ox++)
                {
                    int tx = ox + cx, sx, sy;
                    switch (rotation)
                    {
                        case 90: sx = ty; sy = ah - 1 - tx; break;
                        case 180: sx = aw - 1 - tx; sy = ah - 1 - ty; break;
                        case 270: sx = aw - 1 - ty; sy = tx; break;
                        default: sx = tx; sy = ty; break;
                    }
                    sx += ax;
                    sy += ay;
                    if (bottomUp) sy = h - 1 - sy;
                    outPx[o + ox] = inPx[sy * w + sx];
                }
            });
        }

        static IMFSample MakeSample(int[] outPx, int ow, int oh)
        {
            IntPtr data;
            int max, length;
            IMFMediaBuffer outBuffer;
            Check(MFCreateMemoryBuffer(ow * oh * 4, out outBuffer), "making a picture");
            outBuffer.Lock(out data, out max, out length);
            Marshal.Copy(outPx, 0, data, ow * oh);
            outBuffer.Unlock();
            outBuffer.SetCurrentLength(ow * oh * 4);
            IMFSample result;
            Check(MFCreateSample(out result), "making a picture");
            result.AddBuffer(outBuffer);
            Marshal.ReleaseComObject(outBuffer);
            return result;
        }

        // Small pictures from across a video, for the trim bar's filmstrip (in the background). For picture i of
        // `count`, it decodes the frame at the middle of that stretch of the video, shrinks it to `height` pixels
        // high, turns it like the viewer shows it (rotation, clockwise), and hands it over: frame(i, w, h, pixels).
        public static void Filmstrip(string source, int count, int height, int rotation, Action<int, int, int, int[]> frame, CancelFlag cancel)
        {
            FramesAt(source, length => Enumerable.Range(0, count).Select(i => length * (i + 0.5) / count).ToArray(), 0, height, rotation, frame, cancel);
        }

        // 1.32.0: small pictures at the given times (seconds, rising; times(length of the video) picks them). With
        // frameSeconds > 0 each is that exact frame (the zoomed trim bar: the frame the viewer shows at that time), read on
        // from the last one without seeking when it's less than a second further; else the frame near it (the filmstrip).
        // 1.32.0: how late Windows' reader stamps the pictures of a file whose video track starts with an edit list it
        // ignores (x264/ffmpeg B-frame files): twice the edit, measured frame by frame (--case framemap); once the edit when
        // the first picture comes that late only (the 1.30 rule); else not at all.
        internal static double EditShift(double firstPicture, double edit, double frameSeconds)
        {
            if (firstPicture >= 2 * edit - frameSeconds / 2) return 2 * edit;
            if (firstPicture >= edit - frameSeconds / 2) return edit;
            return 0;
        }

        internal static Action<string> FramesTrace; // tests
        public static void FramesAt(string source, Func<double, double[]> times, double frameSeconds, int height, int rotation, Action<int, int, int, int[]> frame, CancelFlag cancel)
        {
            Check(MFStartup(0x00020070, 0), "starting Windows' video tools");
            IMFSourceReader reader = null;
            try
            {
                IMFAttributes ra;
                Check(MFCreateAttributes(out ra, 1), "setting up");
                ra.SetUINT32(ref G.MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, 1);
                Check(MFCreateSourceReaderFromURL(source, ra, out reader), "opening the video");
                reader.SetStreamSelection(ALL_STREAMS, false);
                Check(reader.SetStreamSelection(FIRST_VIDEO, true), "finding the picture in the video");
                IMFMediaType want;
                MFCreateMediaType(out want);
                want.SetGUID(ref G.MF_MT_MAJOR_TYPE, ref G.MFMediaType_Video);
                want.SetGUID(ref G.MF_MT_SUBTYPE, ref G.MFVideoFormat_RGB32);
                Check(reader.SetCurrentMediaType(FIRST_VIDEO, IntPtr.Zero, want), "decoding the video");
                IMFMediaType vin;
                Check(reader.GetCurrentMediaType(FIRST_VIDEO, out vin), "reading the video format");
                long packed;
                Check(vin.GetUINT64(ref G.MF_MT_FRAME_SIZE, out packed), "reading the video size");
                int w = (int)(packed >> 32), h = (int)(packed & 0xFFFFFFFF), stride;
                if (vin.GetUINT32(ref G.MF_MT_DEFAULT_STRIDE, out stride) < 0) stride = w * 4;
                bool bottomUp = stride < 0;
                // As when saving: Windows' decoder may already have turned the picture by the file's own tag.
                IMFMediaType native;
                int nativeTurn = 0, outTurn = 0;
                if (reader.GetNativeMediaType(FIRST_VIDEO, 0, out native) >= 0)
                {
                    native.GetUINT32(ref G.MF_MT_VIDEO_ROTATION, out nativeTurn);
                    Marshal.ReleaseComObject(native);
                }
                vin.GetUINT32(ref G.MF_MT_VIDEO_ROTATION, out outTurn);
                if (nativeTurn != 0 && outTurn == 0) rotation = ((rotation - nativeTurn) % 360 + 360) % 360;
                bool sideways = rotation == 90 || rotation == 270;
                int th = Math.Max(8, height), tw = Math.Max(8, (int)Math.Round((double)th * (sideways ? h : w) / (sideways ? w : h)));
                int sw = sideways ? th : tw, sh = sideways ? tw : th; // the small picture before turning
                long duration = Duration(reader);
                int pitch = Math.Max(w, Math.Abs(stride) / 4); // pixels per stored row (rows may be padded)
                var px = new int[pitch * h];
                bool exact = frameSeconds > 0;
                double[] wantAt = times(duration / 1e7);
                long half = exact ? (long)(frameSeconds * 1e7 * 0.9) : 20000000 / 30, shift = 0; // (exact: the frame whose time span holds the time asked)
                if (exact)
                {
                    // B-frame files made by x264/ffmpeg: Windows' reader times their pictures late by the edit list (as in FramePath.cs, Shift).
                    double edit = VideoInfo.EditStart(source, "vide");
                    if (edit > 0.001 && edit < 1)
                    {
                        int ix, fl; long tm; IMFSample sm;
                        if (reader.ReadSample(FIRST_VIDEO, 0, out ix, out fl, out tm, out sm) >= 0 && sm != null)
                        {
                            Marshal.ReleaseComObject(sm);
                            shift = (long)(EditShift(tm / 1e7, edit, frameSeconds) * 1e7);
                            if (FramesTrace != null) FramesTrace("edit list " + edit.ToString("0.0000") + " s, first picture timed " + (tm / 1e7).ToString("0.0000"));
                        }
                    }
                }
                long readAt = long.MinValue, lastTime = long.MinValue; // the reader's clock: last picture read / last one handed over
                int[] lastPx = null;
                int lastW = 0, lastH = 0;
                bool mustSeek = true;
                for (int i = 0; i < wantAt.Length; i++)
                {
                    if (cancel.Cancelled) return;
                    long at = (long)(wantAt[i] * 1e7) + shift;
                    if (exact && lastPx != null && lastTime >= at - half && lastTime <= at) { frame(i, lastW, lastH, lastPx); continue; } // (the same frame again)
                    if (!exact || mustSeek || at <= readAt || at - readAt > 10000000) { try { Seek(reader, at); } catch { } }
                    mustSeek = false;
                    IMFSample sample = null;
                    long time = 0;
                    // The reader starts at the keyframe before `at`: decode on toward it (the filmstrip: at most ~a second).
                    for (int k = 0, most = exact ? 1500 : 40; k < most; k++)
                    {
                        int index, flags;
                        if (sample != null) Marshal.ReleaseComObject(sample);
                        sample = null;
                        if (reader.ReadSample(FIRST_VIDEO, 0, out index, out flags, out time, out sample) < 0 || (flags & 3) != 0) { mustSeek = true; break; }
                        if (sample != null) readAt = time;
                        if (sample != null && time >= at - half) break;
                        if (cancel.Cancelled) break;
                    }
                    if (sample == null) continue;
                    IMFMediaBuffer buffer;
                    if (sample.ConvertToContiguousBuffer(out buffer) >= 0)
                    {
                        IntPtr data;
                        int max, length;
                        buffer.Lock(out data, out max, out length);
                        Marshal.Copy(data, px, 0, Math.Min(px.Length, length / 4));
                        buffer.Unlock();
                        Marshal.ReleaseComObject(buffer);
                        // shrink (pick the nearest pixel; plenty for a 40-pixel picture), then turn
                        var small = new int[sw * sh];
                        for (int y = 0; y < sh; y++)
                        {
                            int sy = Math.Min(h - 1, (int)((y + 0.5) * h / sh));
                            if (bottomUp) sy = h - 1 - sy;
                            for (int x = 0; x < sw; x++) small[y * sw + x] = px[sy * pitch + Math.Min(w - 1, (int)((x + 0.5) * w / sw))] | unchecked((int)0xFF000000);
                        }
                        var turned = new int[tw * th];
                        for (int y = 0; y < sh; y++)
                            for (int x = 0; x < sw; x++)
                            {
                                int nx, ny;
                                switch (rotation)
                                {
                                    case 90: nx = sh - 1 - y; ny = x; break;
                                    case 180: nx = sw - 1 - x; ny = sh - 1 - y; break;
                                    case 270: nx = y; ny = sw - 1 - x; break;
                                    default: nx = x; ny = y; break;
                                }
                                turned[ny * tw + nx] = small[y * sw + x];
                            }
                        lastPx = turned; lastW = tw; lastH = th; lastTime = time;
                        if (FramesTrace != null) FramesTrace("asked " + (at / 1e7).ToString("0.0000") + " (shift " + (shift / 1e7).ToString("0.0000") + "), got the picture timed " + (time / 1e7).ToString("0.0000"));
                        frame(i, tw, th, turned);
                    }
                    Marshal.ReleaseComObject(sample);
                }
            }
            finally
            {
                if (reader != null) Marshal.ReleaseComObject(reader);
                MFShutdown();
            }
        }

        // 1.28.0, the Info pane for files that aren't MP4/MOV inside (MKV, WebM, AVI, a TS named .mp4): the frame rate the
        // file states and the video format, as Windows reads them. False when it can't.
        public static bool NativeVideo(string file, out double fps, out string format)
        {
            fps = 0;
            format = null;
            if (MFStartup(0x00020070, 0) < 0) return false;
            IMFSourceReader reader = null;
            try
            {
                if (MFCreateSourceReaderFromURL(file, null, out reader) < 0) return false;
                IMFMediaType native;
                if (reader.GetNativeMediaType(FIRST_VIDEO, 0, out native) < 0) return false;
                long rate;
                if (native.GetUINT64(ref G.MF_MT_FRAME_RATE, out rate) >= 0 && (rate & 0xFFFFFFFF) != 0) fps = (double)(rate >> 32) / (rate & 0xFFFFFFFF);
                Guid sub;
                if (native.GetGUID(ref G.MF_MT_SUBTYPE, out sub) >= 0)
                {
                    if (sub == new Guid("e06d8026-db46-11cf-b4d1-00805f6cbbea")) format = "MPEG-2";
                    else if (sub == new Guid("3f40f4f0-5622-4ff8-b6d8-a17a584bee5e")) format = "H.264 (AVC)"; // (H.264 as a stream, in TS files)
                    else
                    {
                        var b = sub.ToByteArray(); // the usual video formats are a four-letter code in the first 4 bytes
                        string code = Encoding.ASCII.GetString(b, 0, 4).ToUpperInvariant();
                        switch (code)
                        {
                            case "H264": case "AVC1": format = "H.264 (AVC)"; break;
                            case "HEVC": case "H265": case "HVC1": format = "HEVC (H.265)"; break;
                            case "AV01": format = "AV1"; break;
                            case "VP90": format = "VP9"; break;
                            case "VP80": format = "VP8"; break;
                            case "MP4V": case "XVID": case "DIVX": case "DX50": format = "MPEG-4 Part 2"; break;
                            case "MJPG": format = "Motion JPEG"; break;
                            case "WMV3": format = "WMV 9"; break;
                            case "WVC1": format = "VC-1"; break;
                            case "H263": format = "H.263"; break;
                            default: format = code.All(char.IsLetterOrDigit) ? code : null; break;
                        }
                    }
                }
                Marshal.ReleaseComObject(native);
                // The stated rate isn't always right (an MKV said half): the times of the first frames, as stored (no
                // decoding), tell the real one.
                try
                {
                    reader.SetStreamSelection(ALL_STREAMS, false);
                    reader.SetStreamSelection(FIRST_VIDEO, true);
                    var times = new List<long>();
                    for (int k = 0; k < 120; k++)
                    {
                        int index, flags; long time; IMFSample sample;
                        if (reader.ReadSample(FIRST_VIDEO, 0, out index, out flags, out time, out sample) < 0 || (flags & 3) != 0) break;
                        if (sample != null) { times.Add(time); Marshal.ReleaseComObject(sample); }
                    }
                    times = times.Distinct().OrderBy(t => t).ToList();
                    if (times.Count >= 10)
                    {
                        // the usual gap between frames (frames stored out of order at the edges would bend an average)
                        var gaps = times.Zip(times.Skip(1), (a, b) => b - a).OrderBy(g => g).ToList();
                        double median = gaps[gaps.Count / 2];
                        var usual = gaps.Where(g => g > median * 0.6 && g < median * 1.6).ToList(); // (WebM keeps whole milliseconds: 16, 17, 17...)
                        double measured = 1e7 / usual.Average();
                        double nearest = new[] { 23.976, 24, 25, 29.97, 30, 48, 50, 59.94, 60, 90, 100, 119.88, 120, 144, 165, 240 }.OrderBy(c => Math.Abs(measured - c)).First();
                        if (Math.Abs(measured - nearest) < nearest * 0.005) measured = nearest;
                        if (fps <= 0 || Math.Abs(fps - measured) > measured * 0.02) fps = measured; // the stated one when it agrees (23.976 stays exact)
                    }
                }
                catch { }
                return fps > 0 || format != null;
            }
            catch { return false; }
            finally
            {
                if (reader != null) Marshal.ReleaseComObject(reader);
                MFShutdown();
            }
        }

        // What Windows reads from a video file: the picture's stored size and the length in seconds (to check a
        // file that was just made). False when it can't be read.
        public static bool Probe(string file, out int width, out int height, out double seconds)
        {
            width = height = 0;
            seconds = 0;
            if (MFStartup(0x00020070, 0) < 0) return false;
            IMFSourceReader reader = null;
            try
            {
                if (MFCreateSourceReaderFromURL(file, null, out reader) < 0) return false;
                IMFMediaType native;
                if (reader.GetNativeMediaType(FIRST_VIDEO, 0, out native) < 0) return false;
                long packed;
                bool ok = native.GetUINT64(ref G.MF_MT_FRAME_SIZE, out packed) >= 0;
                var area = ok ? ReadArea(native, (int)(packed >> 32), (int)(packed & 0xFFFFFFFF)) : null;
                Marshal.ReleaseComObject(native);
                if (!ok) return false;
                width = area != null ? area[2] : (int)(packed >> 32);
                height = area != null ? area[3] : (int)(packed & 0xFFFFFFFF);
                seconds = Duration(reader) / 1e7;
                return true;
            }
            catch { return false; }
            finally
            {
                if (reader != null) Marshal.ReleaseComObject(reader);
                MFShutdown();
            }
        }

        // How many sound tracks Windows finds in a file (0 when it can't be read).
        public static int SoundTracks(string file)
        {
            if (MFStartup(0x00020070, 0) < 0) return 0;
            IMFSourceReader reader = null;
            try
            {
                if (MFCreateSourceReaderFromURL(file, null, out reader) < 0) return 0;
                int found = 0;
                for (int i = 0; i < 64; i++)
                {
                    IMFMediaType t;
                    if (reader.GetNativeMediaType(i, 0, out t) < 0) break;
                    Guid major;
                    t.GetGUID(ref G.MF_MT_MAJOR_TYPE, out major);
                    Marshal.ReleaseComObject(t);
                    if (major == G.MFMediaType_Audio) found++;
                }
                return found;
            }
            catch { return 0; }
            finally
            {
                if (reader != null) Marshal.ReleaseComObject(reader);
                MFShutdown();
            }
        }

        // Windows hands out a file's sound tracks in an order of its own (an .mp4's on Windows 10: the last one first)
        // and doesn't say which is which. So the packets of each stream are compared, by size, with the file's own
        // tracks until every stream fits exactly one. Returns the streams in the file's order; null when that can't
        // be told (one track, not an MP4/MOV, tracks alike from start to end): Windows' order is kept then.
        static System.Collections.Generic.List<int> FileOrder(string source, System.Collections.Generic.List<int> streams, CancelFlag cancel)
        {
            if (streams.Count < 2) return null;
            var tracks = VideoInfo.SoundPacketSizes(source);
            if (tracks == null || tracks.Count != streams.Count) return null;
            IMFSourceReader reader = null;
            try
            {
                if (MFCreateSourceReaderFromURL(source, null, out reader) < 0) return null;
                reader.SetStreamSelection(ALL_STREAMS, false);
                var fits = new System.Collections.Generic.Dictionary<int, System.Collections.Generic.List<int>>(); // stream -> the tracks it can still be
                var seen = new System.Collections.Generic.Dictionary<int, int>();
                foreach (int i in streams)
                {
                    if (reader.SetStreamSelection(i, true) < 0) return null;
                    fits[i] = new System.Collections.Generic.List<int>();
                    for (int t = 0; t < tracks.Count; t++) fits[i].Add(t);
                    seen[i] = 0;
                }
                int ended = 0;
                bool settled = false;
                while (!settled && ended < streams.Count)
                {
                    if (cancel != null && cancel.Cancelled) return null;
                    int index, flags, length;
                    long time;
                    IMFSample sample;
                    if (reader.ReadSample(ANY_STREAM, 0, out index, out flags, out time, out sample) < 0 || (flags & 1) != 0) return null;
                    if ((flags & 2) != 0) ended++;
                    if (sample == null) continue;
                    int hr = sample.GetTotalLength(out length);
                    Marshal.ReleaseComObject(sample);
                    System.Collections.Generic.List<int> mine;
                    if (hr < 0 || !fits.TryGetValue(index, out mine)) return null;
                    int at = seen[index]++;
                    if (mine.RemoveAll(t => at >= tracks[t].Length || tracks[t][at] != length) == 0) continue;
                    for (bool changed = true; changed; ) // a track that's taken can't be another stream's
                    {
                        changed = false;
                        foreach (var one in fits)
                            if (one.Value.Count == 1)
                                foreach (var other in fits)
                                    if (other.Key != one.Key && other.Value.Remove(one.Value[0])) changed = true;
                    }
                    settled = true;
                    foreach (var one in fits)
                    {
                        if (one.Value.Count == 0) return null;
                        if (one.Value.Count > 1) settled = false;
                    }
                }
                if (!settled) return null;
                var order = new System.Collections.Generic.List<int>(streams);
                order.Sort((p, q) => fits[p][0].CompareTo(fits[q][0]));
                return order;
            }
            catch { return null; }
            finally { if (reader != null) Marshal.ReleaseComObject(reader); }
        }

        static long Duration(IMFSourceReader reader)
        {
            IntPtr pv = Marshal.AllocHGlobal(32);
            try
            {
                for (int i = 0; i < 32; i++) Marshal.WriteByte(pv, i, 0);
                if (reader.GetPresentationAttribute(MEDIASOURCE, ref G.MF_PD_DURATION, pv) < 0) return 0;
                return Marshal.ReadInt64(pv, 8);
            }
            finally { Marshal.FreeHGlobal(pv); }
        }

        static void Seek(IMFSourceReader reader, long time)
        {
            IntPtr pv = Marshal.AllocHGlobal(32);
            try
            {
                for (int i = 0; i < 32; i++) Marshal.WriteByte(pv, i, 0);
                Marshal.WriteInt16(pv, 0, 20); // VT_I8
                Marshal.WriteInt64(pv, 8, time);
                Guid timeFormat = Guid.Empty;
                Check(reader.SetCurrentPosition(ref timeFormat, pv), "jumping to the start of the clip");
            }
            finally { Marshal.FreeHGlobal(pv); }
        }

        // The visible part of a picture (x, y, width, height), from MF_MT_MINIMUM_DISPLAY_APERTURE; null if not given.
        static int[] ReadArea(IMFMediaType type, int w, int h)
        {
            IntPtr area = Marshal.AllocHGlobal(16);
            try
            {
                if (type.GetBlob(ref G.MF_MT_MINIMUM_DISPLAY_APERTURE, area, 16, IntPtr.Zero) < 0) return null;
                int x = Marshal.ReadInt16(area, 2), y = Marshal.ReadInt16(area, 6);
                int cw = Marshal.ReadInt32(area, 8), ch = Marshal.ReadInt32(area, 12);
                if (x < 0 || y < 0 || cw <= 0 || ch <= 0 || x + cw > w || y + ch > h || (cw == w && ch == h)) return null;
                return new[] { x, y, cw, ch };
            }
            finally { Marshal.FreeHGlobal(area); }
        }

        static long Pack(int hi, int lo) { return ((long)hi << 32) | (uint)lo; }

        static void Check(int hr, string what)
        {
            if (hr < 0) throw new Exception("Windows failed while " + what + " (error 0x" + hr.ToString("X8") + ").");
        }

        const int ALL_STREAMS = unchecked((int)0xFFFFFFFE), ANY_STREAM = unchecked((int)0xFFFFFFFE);
        const int FIRST_VIDEO = unchecked((int)0xFFFFFFFC), FIRST_AUDIO = unchecked((int)0xFFFFFFFD);
        const int MEDIASOURCE = unchecked((int)0xFFFFFFFF);

        [DllImport("mfplat.dll")] static extern int MFStartup(int version, int flags);
        [DllImport("mfplat.dll")] static extern int MFShutdown();
        [DllImport("mfplat.dll")] static extern int MFCreateAttributes(out IMFAttributes attributes, int size);
        [DllImport("mfplat.dll")] static extern int MFCreateMediaType(out IMFMediaType type);
        [DllImport("mfplat.dll")] static extern int MFCreateSample(out IMFSample sample);
        [DllImport("mfplat.dll")] static extern int MFCreateMemoryBuffer(int maxLength, out IMFMediaBuffer buffer);
        [DllImport("mfreadwrite.dll", CharSet = CharSet.Unicode)]
        static extern int MFCreateSourceReaderFromURL(string url, IMFAttributes attributes, out IMFSourceReader reader);
        [DllImport("mfreadwrite.dll", CharSet = CharSet.Unicode)]
        static extern int MFCreateSinkWriterFromURL(string url, IntPtr byteStream, IMFAttributes attributes, out IMFSinkWriter writer);
    }

    // Makes a picture smaller: halved (each pixel the average of four) while it's more than twice too big,
    // then the rest by blending the four nearest pixels. Rows are shared out over the processor's cores.
    class Scaler
    {
        int[] halfA, halfB, xi;
        uint[] xw;

        public void Shrink(int[] src, int sw, int sh, int[] dst, int dw, int dh)
        {
            int[] cur = src;
            int n = 0;
            while (sw >= dw * 2 && sh >= dh * 2 && sw >= 4 && sh >= 4)
            {
                int nw = sw / 2, nh = sh / 2;
                int[] next;
                if (n++ % 2 == 0) { if (halfA == null || halfA.Length < nw * nh) halfA = new int[nw * nh]; next = halfA; }
                else { if (halfB == null || halfB.Length < nw * nh) halfB = new int[nw * nh]; next = halfB; }
                int[] from = cur;
                int fw = sw;
                System.Threading.Tasks.Parallel.For(0, nh, delegate(int y)
                {
                    int a = 2 * y * fw, b = a + fw, o = y * nw;
                    for (int x = 0; x < nw; x++, a += 2, b += 2)
                    {
                        int p = from[a], q = from[a + 1], r = from[b], s = from[b + 1];
                        int rb = ((p & 0xFF00FF) + (q & 0xFF00FF) + (r & 0xFF00FF) + (s & 0xFF00FF)) >> 2 & 0xFF00FF;
                        int g = ((p & 0x00FF00) + (q & 0x00FF00) + (r & 0x00FF00) + (s & 0x00FF00)) >> 2 & 0x00FF00;
                        next[o + x] = rb | g;
                    }
                });
                cur = next;
                sw = nw;
                sh = nh;
            }
            if (sw == dw && sh == dh) { Array.Copy(cur, dst, dw * dh); return; }
            if (xi == null || xi.Length < dw) { xi = new int[dw]; xw = new uint[dw]; }
            for (int x = 0; x < dw; x++)
            {
                double f = Math.Max(0, Math.Min(sw - 1, (x + 0.5) * sw / dw - 0.5));
                xi[x] = Math.Min(sw - 1, (int)f);
                xw[x] = (uint)((f - xi[x]) * 256);
            }
            int[] source = cur;
            int width = sw, height = sh;
            System.Threading.Tasks.Parallel.For(0, dh, delegate(int y)
            {
                double f = Math.Max(0, Math.Min(height - 1, (y + 0.5) * height / dh - 0.5));
                int y0 = Math.Min(height - 1, (int)f), y1 = Math.Min(height - 1, y0 + 1);
                uint wy = (uint)((f - y0) * 256), iy = 256 - wy;
                int r0 = y0 * width, r1 = y1 * width, o = y * dw;
                for (int x = 0; x < dw; x++)
                {
                    int x0 = xi[x], x1 = Math.Min(width - 1, x0 + 1);
                    uint wx = xw[x], ix = 256 - wx;
                    uint a = (uint)source[r0 + x0], b = (uint)source[r0 + x1], c = (uint)source[r1 + x0], d = (uint)source[r1 + x1];
                    uint topRB = (((a & 0xFF00FF) * ix + (b & 0xFF00FF) * wx) >> 8) & 0xFF00FF;
                    uint topG = (((a & 0x00FF00) * ix + (b & 0x00FF00) * wx) >> 8) & 0x00FF00;
                    uint lowRB = (((c & 0xFF00FF) * ix + (d & 0xFF00FF) * wx) >> 8) & 0xFF00FF;
                    uint lowG = (((c & 0x00FF00) * ix + (d & 0x00FF00) * wx) >> 8) & 0x00FF00;
                    dst[o + x] = (int)((((topRB * iy + lowRB * wy) >> 8) & 0xFF00FF) | (((topG * iy + lowG * wy) >> 8) & 0x00FF00));
                }
            });
        }
    }

    // Media Foundation identifiers.
    static class G
    {
        public static Guid MF_TRANSCODE_CONTAINERTYPE = new Guid("150ff23f-4abc-478b-ac4f-e1916fba1cca");
        public static Guid MFTranscodeContainerType_MPEG4 = new Guid("dc6cd05d-b9d0-40ef-bd35-fa622c1ab28a");
        public static Guid MF_MT_MAJOR_TYPE = new Guid("48eba18e-f8c9-4687-bf11-0a74c9f96a8f");
        public static Guid MF_MT_SUBTYPE = new Guid("f7e34c9a-42e8-4714-b74b-cb29d72c35e5");
        public static Guid MFMediaType_Video = new Guid("73646976-0000-0010-8000-00AA00389B71");
        public static Guid MFMediaType_Audio = new Guid("73647561-0000-0010-8000-00AA00389B71");
        public static Guid MFVideoFormat_RGB32 = new Guid("00000016-0000-0010-8000-00AA00389B71");
        public static Guid MFVideoFormat_H264 = new Guid("34363248-0000-0010-8000-00AA00389B71");
        public static Guid MFAudioFormat_PCM = new Guid("00000001-0000-0010-8000-00AA00389B71");
        public static Guid MFAudioFormat_AAC = new Guid("00001610-0000-0010-8000-00AA00389B71");
        public static Guid MF_MT_FRAME_SIZE = new Guid("1652c33d-d6b2-4012-b834-72030849a37d");
        public static Guid MF_MT_FRAME_RATE = new Guid("c459a2e8-3d2c-4e44-b132-fee5156c7bb0");
        public static Guid MF_MT_PIXEL_ASPECT_RATIO = new Guid("c6376a1e-8d0a-4027-be45-6d9a0ad39bb6");
        public static Guid MF_MT_INTERLACE_MODE = new Guid("e2724bb8-e676-4806-b4b2-a8d6efb44ccd");
        public static Guid MF_MT_AVG_BITRATE = new Guid("20332624-fb0d-4d9e-bd0d-cbf6786c102e");
        public static Guid MF_MT_DEFAULT_STRIDE = new Guid("644b4e48-1e02-4516-b0eb-c01ca9d49ac6");
        public static Guid MF_MT_MPEG2_PROFILE = new Guid("ad76a80b-2d5c-4e0b-b375-64e520137036");
        public static Guid MF_MT_VIDEO_PRIMARIES = new Guid("dbfbe4d7-0740-4ee0-8192-850ab0e21935");
        public static Guid MF_MT_TRANSFER_FUNCTION = new Guid("5fb0fce9-be5c-4935-a811-ec838f8eed93");
        public static Guid MF_MT_AUDIO_NUM_CHANNELS = new Guid("37e48bf5-645e-4c5b-89de-ada9e29b696a");
        public static Guid MF_MT_AUDIO_SAMPLES_PER_SECOND = new Guid("5faeeae7-0290-4c31-9e8a-c534f68d9dba");
        public static Guid MF_MT_AUDIO_BITS_PER_SAMPLE = new Guid("f2deb57f-40fa-4764-aa33-ed4f2d1ff669");
        public static Guid MF_MT_AUDIO_AVG_BYTES_PER_SECOND = new Guid("1aab75c8-cfef-451c-ab95-ac034b8e1731");
        public static Guid MF_MT_AUDIO_BLOCK_ALIGNMENT = new Guid("322de230-9eeb-43bd-ab7a-ff412251541d");
        public static Guid MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS = new Guid("a634a91c-822b-41b9-a494-4de4643612b0");
        public static Guid MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING = new Guid("0f81da2c-b537-4672-a8b2-a681b17307a3");
        public static Guid MF_MT_VIDEO_ROTATION = new Guid("c380465d-2271-428c-9b83-ecea3b4a85c1");
        public static Guid MF_MT_MINIMUM_DISPLAY_APERTURE = new Guid("d7388766-18fe-48c6-a177-ee894867c8c4");
        public static Guid MF_PD_DURATION = new Guid("6c990d33-bb8e-477a-8598-0d5d96fcd88a");
    }

    // ---- Media Foundation COM interfaces (only what's used; method order must match Windows) ----

    [ComImport, Guid("2cd2d921-c447-44a7-a13c-4adabfc247e3"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IMFAttributes
    {
        [PreserveSig] int GetItem(ref Guid key, IntPtr value);
        [PreserveSig] int GetItemType(ref Guid key, out int type);
        [PreserveSig] int CompareItem(ref Guid key, IntPtr value, [MarshalAs(UnmanagedType.Bool)] out bool result);
        [PreserveSig] int Compare(IntPtr theirs, int matchType, [MarshalAs(UnmanagedType.Bool)] out bool result);
        [PreserveSig] int GetUINT32(ref Guid key, out int value);
        [PreserveSig] int GetUINT64(ref Guid key, out long value);
        [PreserveSig] int GetDouble(ref Guid key, out double value);
        [PreserveSig] int GetGUID(ref Guid key, out Guid value);
        [PreserveSig] int GetStringLength(ref Guid key, out int length);
        [PreserveSig] int GetString(ref Guid key, IntPtr buffer, int size, IntPtr length);
        [PreserveSig] int GetAllocatedString(ref Guid key, out IntPtr value, out int length);
        [PreserveSig] int GetBlobSize(ref Guid key, out int size);
        [PreserveSig] int GetBlob(ref Guid key, IntPtr buffer, int size, IntPtr got);
        [PreserveSig] int GetAllocatedBlob(ref Guid key, out IntPtr buffer, out int size);
        [PreserveSig] int GetUnknown(ref Guid key, ref Guid iid, out IntPtr value);
        [PreserveSig] int SetItem(ref Guid key, IntPtr value);
        [PreserveSig] int DeleteItem(ref Guid key);
        [PreserveSig] int DeleteAllItems();
        [PreserveSig] int SetUINT32(ref Guid key, int value);
        [PreserveSig] int SetUINT64(ref Guid key, long value);
        [PreserveSig] int SetDouble(ref Guid key, double value);
        [PreserveSig] int SetGUID(ref Guid key, ref Guid value);
        [PreserveSig] int SetString(ref Guid key, [MarshalAs(UnmanagedType.LPWStr)] string value);
        [PreserveSig] int SetBlob(ref Guid key, IntPtr buffer, int size);
        [PreserveSig] int SetUnknown(ref Guid key, IntPtr value);
        [PreserveSig] int LockStore();
        [PreserveSig] int UnlockStore();
        [PreserveSig] int GetCount(out int count);
        [PreserveSig] int GetItemByIndex(int index, out Guid key, IntPtr value);
        [PreserveSig] int CopyAllItems(IntPtr destination);
    }

    // A media type starts with the same methods as IMFAttributes; only those are used here.
    [ComImport, Guid("44ae0fa8-ea31-4109-8d2e-4cae4997c555"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IMFMediaType
    {
        [PreserveSig] int GetItem(ref Guid key, IntPtr value);
        [PreserveSig] int GetItemType(ref Guid key, out int type);
        [PreserveSig] int CompareItem(ref Guid key, IntPtr value, [MarshalAs(UnmanagedType.Bool)] out bool result);
        [PreserveSig] int Compare(IntPtr theirs, int matchType, [MarshalAs(UnmanagedType.Bool)] out bool result);
        [PreserveSig] int GetUINT32(ref Guid key, out int value);
        [PreserveSig] int GetUINT64(ref Guid key, out long value);
        [PreserveSig] int GetDouble(ref Guid key, out double value);
        [PreserveSig] int GetGUID(ref Guid key, out Guid value);
        [PreserveSig] int GetStringLength(ref Guid key, out int length);
        [PreserveSig] int GetString(ref Guid key, IntPtr buffer, int size, IntPtr length);
        [PreserveSig] int GetAllocatedString(ref Guid key, out IntPtr value, out int length);
        [PreserveSig] int GetBlobSize(ref Guid key, out int size);
        [PreserveSig] int GetBlob(ref Guid key, IntPtr buffer, int size, IntPtr got);
        [PreserveSig] int GetAllocatedBlob(ref Guid key, out IntPtr buffer, out int size);
        [PreserveSig] int GetUnknown(ref Guid key, ref Guid iid, out IntPtr value);
        [PreserveSig] int SetItem(ref Guid key, IntPtr value);
        [PreserveSig] int DeleteItem(ref Guid key);
        [PreserveSig] int DeleteAllItems();
        [PreserveSig] int SetUINT32(ref Guid key, int value);
        [PreserveSig] int SetUINT64(ref Guid key, long value);
        [PreserveSig] int SetDouble(ref Guid key, double value);
        [PreserveSig] int SetGUID(ref Guid key, ref Guid value);
        [PreserveSig] int SetString(ref Guid key, [MarshalAs(UnmanagedType.LPWStr)] string value);
        [PreserveSig] int SetBlob(ref Guid key, IntPtr buffer, int size);
        [PreserveSig] int SetUnknown(ref Guid key, IntPtr value);
        [PreserveSig] int LockStore();
        [PreserveSig] int UnlockStore();
        [PreserveSig] int GetCount(out int count);
        [PreserveSig] int GetItemByIndex(int index, out Guid key, IntPtr value);
        [PreserveSig] int CopyAllItems(IntPtr destination);
    }

    [ComImport, Guid("c40a00f2-b93a-4d80-ae8c-5a1c634f58e4"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IMFSample
    {
        [PreserveSig] int GetItem(ref Guid key, IntPtr value);
        [PreserveSig] int GetItemType(ref Guid key, out int type);
        [PreserveSig] int CompareItem(ref Guid key, IntPtr value, [MarshalAs(UnmanagedType.Bool)] out bool result);
        [PreserveSig] int Compare(IntPtr theirs, int matchType, [MarshalAs(UnmanagedType.Bool)] out bool result);
        [PreserveSig] int GetUINT32(ref Guid key, out int value);
        [PreserveSig] int GetUINT64(ref Guid key, out long value);
        [PreserveSig] int GetDouble(ref Guid key, out double value);
        [PreserveSig] int GetGUID(ref Guid key, out Guid value);
        [PreserveSig] int GetStringLength(ref Guid key, out int length);
        [PreserveSig] int GetString(ref Guid key, IntPtr buffer, int size, IntPtr length);
        [PreserveSig] int GetAllocatedString(ref Guid key, out IntPtr value, out int length);
        [PreserveSig] int GetBlobSize(ref Guid key, out int size);
        [PreserveSig] int GetBlob(ref Guid key, IntPtr buffer, int size, IntPtr got);
        [PreserveSig] int GetAllocatedBlob(ref Guid key, out IntPtr buffer, out int size);
        [PreserveSig] int GetUnknown(ref Guid key, ref Guid iid, out IntPtr value);
        [PreserveSig] int SetItem(ref Guid key, IntPtr value);
        [PreserveSig] int DeleteItem(ref Guid key);
        [PreserveSig] int DeleteAllItems();
        [PreserveSig] int SetUINT32(ref Guid key, int value);
        [PreserveSig] int SetUINT64(ref Guid key, long value);
        [PreserveSig] int SetDouble(ref Guid key, double value);
        [PreserveSig] int SetGUID(ref Guid key, ref Guid value);
        [PreserveSig] int SetString(ref Guid key, [MarshalAs(UnmanagedType.LPWStr)] string value);
        [PreserveSig] int SetBlob(ref Guid key, IntPtr buffer, int size);
        [PreserveSig] int SetUnknown(ref Guid key, IntPtr value);
        [PreserveSig] int LockStore();
        [PreserveSig] int UnlockStore();
        [PreserveSig] int GetCount(out int count);
        [PreserveSig] int GetItemByIndex(int index, out Guid key, IntPtr value);
        [PreserveSig] int CopyAllItems(IntPtr destination);
        [PreserveSig] int GetSampleFlags(out int flags);
        [PreserveSig] int SetSampleFlags(int flags);
        [PreserveSig] int GetSampleTime(out long time);
        [PreserveSig] int SetSampleTime(long time);
        [PreserveSig] int GetSampleDuration(out long duration);
        [PreserveSig] int SetSampleDuration(long duration);
        [PreserveSig] int GetBufferCount(out int count);
        [PreserveSig] int GetBufferByIndex(int index, out IMFMediaBuffer buffer);
        [PreserveSig] int ConvertToContiguousBuffer(out IMFMediaBuffer buffer);
        [PreserveSig] int AddBuffer(IMFMediaBuffer buffer);
        [PreserveSig] int RemoveBufferByIndex(int index);
        [PreserveSig] int RemoveAllBuffers();
        [PreserveSig] int GetTotalLength(out int length);
        [PreserveSig] int CopyToBuffer(IMFMediaBuffer buffer);
    }

    [ComImport, Guid("045FA593-8799-42b8-BC8D-8968C6453507"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IMFMediaBuffer
    {
        [PreserveSig] int Lock(out IntPtr buffer, out int maxLength, out int currentLength);
        [PreserveSig] int Unlock();
        [PreserveSig] int GetCurrentLength(out int length);
        [PreserveSig] int SetCurrentLength(int length);
        [PreserveSig] int GetMaxLength(out int length);
    }

    [ComImport, Guid("70ae66f2-c809-4e4f-8915-bdcb406b7993"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IMFSourceReader
    {
        [PreserveSig] int GetStreamSelection(int stream, [MarshalAs(UnmanagedType.Bool)] out bool selected);
        [PreserveSig] int SetStreamSelection(int stream, [MarshalAs(UnmanagedType.Bool)] bool selected);
        [PreserveSig] int GetNativeMediaType(int stream, int typeIndex, out IMFMediaType type);
        [PreserveSig] int GetCurrentMediaType(int stream, out IMFMediaType type);
        [PreserveSig] int SetCurrentMediaType(int stream, IntPtr reserved, IMFMediaType type);
        [PreserveSig] int SetCurrentPosition(ref Guid timeFormat, IntPtr position);
        [PreserveSig] int ReadSample(int stream, int controlFlags, out int actualStream, out int streamFlags, out long timestamp, out IMFSample sample);
        [PreserveSig] int Flush(int stream);
        [PreserveSig] int GetServiceForStream(int stream, ref Guid service, ref Guid iid, out IntPtr value);
        [PreserveSig] int GetPresentationAttribute(int stream, ref Guid attribute, IntPtr value);
    }

    [ComImport, Guid("3137f1cd-fe5e-4805-a5d8-fb477448cb3d"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IMFSinkWriter
    {
        [PreserveSig] int AddStream(IMFMediaType targetType, out int stream);
        [PreserveSig] int SetInputMediaType(int stream, IMFMediaType inputType, IntPtr encodingParameters);
        [PreserveSig] int BeginWriting();
        [PreserveSig] int WriteSample(int stream, IMFSample sample);
        [PreserveSig] int SendStreamTick(int stream, long timestamp);
        [PreserveSig] int PlaceMarker(int stream, IntPtr context);
        [PreserveSig] int NotifyEndOfSegment(int stream);
        [PreserveSig] int Flush(int stream);
        [PreserveSig] int DoFinalize();
        [PreserveSig] int GetServiceForStream(int stream, ref Guid service, ref Guid iid, out IntPtr value);
        [PreserveSig] int GetStatistics(int stream, IntPtr stats);
    }
}
