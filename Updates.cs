// FastViewer: checks GitHub for a newer version and updates itself.
//
// A new version is a "release" on github.com/<UpdateRepo> named like v1.8.0, with the file
// FastViewer-1.8.0.zip attached (the same zip that's shared with friends).
//
// 1.33.0, the bridge to FastViewer 2.0 (FastViewer2-system\HANDOFF.md, "Phase 5" and "Going back to 1.x"):
// - reads GitHub's release LIST (2.0.0 is published with "latest" unticked at first, so /releases/latest can't see it);
//   test versions (pre-releases, v2.0.0-beta.N) only on Shift + "Check now";
// - can install a native (Rust) FastViewer.exe: checks the zip's SHA-256 against GitHub's digest, the exe's version
//   information (ProductName "FastViewer", ProductVersion = the release), that it's made for this PC, and runs its
//   start-up self-check (--fv-selfcheck) before anything is changed;
// - before going to 2.0 it keeps a copy of itself in "FastViewer 1.x\FastViewer.exe" next to FastViewer.exe (with
//   "How to go back.txt"), starts 2.0 with the hand-over of FastViewer2-system (--fv-updated + a named event 2.0 sets
//   once its window is up) and puts everything back if 2.0 closes before that;
// - understands the line 2.0 writes when you go back (wentBackFrom=2.0.0): that 2.0 (or an older one) isn't offered
//   again by itself, only a newer one or on "Check now"; "Go to FastViewer 2.0 again" while 2.0's copy is kept;
// - answers --fv-selfcheck and the --fv-updated hand-over itself, so 2.0 can check it and start it when you go back.

using System;
using System.Collections;
using System.Collections.Generic;
using System.Diagnostics;
using System.Globalization;
using System.IO;
using System.IO.Compression;
using System.Linq;
using System.Net;
using System.Reflection;
using System.Security.Cryptography;
using System.Threading;
using System.Web.Script.Serialization;
using System.Windows;
using System.Windows.Input;
using System.Windows.Threading;

namespace FastViewer
{
    // A version like 1.33.0 or 2.0.0-beta.3, in semver order (a test version comes before its release; 1.x's four
    // numbers work too). Every 2.x is newer than every 1.x.
    class FvVersion : IComparable<FvVersion>
    {
        public readonly int[] Nums = new int[4];
        public string Pre; // null = a normal release; "beta.3" = a test version

        public int Major { get { return Nums[0]; } }

        public static FvVersion Parse(string s)
        {
            if (s == null) return null;
            s = s.Trim().TrimStart('v', 'V');
            int plus = s.IndexOf('+');
            if (plus >= 0) s = s.Substring(0, plus);
            var v = new FvVersion();
            int dash = s.IndexOf('-');
            if (dash >= 0)
            {
                v.Pre = s.Substring(dash + 1);
                s = s.Substring(0, dash);
                if (v.Pre.Length == 0) return null;
                foreach (char c in v.Pre) // as in semver: it also ends up in file names (FastViewer.exe.failed-<version>)
                    if (!(c == '.' || c == '-' || (c >= '0' && c <= '9') || (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z'))) return null;
            }
            var parts = s.Split('.');
            if (parts.Length < 2 || parts.Length > 4) return null;
            for (int i = 0; i < parts.Length; i++)
                if (!int.TryParse(parts[i], NumberStyles.None, CultureInfo.InvariantCulture, out v.Nums[i])) return null;
            return v;
        }

        public static FvVersion From(Version v)
        {
            var f = new FvVersion();
            f.Nums[0] = v.Major; f.Nums[1] = v.Minor; f.Nums[2] = Math.Max(0, v.Build); f.Nums[3] = Math.Max(0, v.Revision);
            return f;
        }

        public int CompareTo(FvVersion o)
        {
            for (int i = 0; i < 4; i++)
                if (Nums[i] != o.Nums[i]) return Nums[i].CompareTo(o.Nums[i]);
            if (Pre == null) return o.Pre == null ? 0 : 1;
            if (o.Pre == null) return -1;
            var a = Pre.Split('.'); var b = o.Pre.Split('.');
            for (int i = 0; i < Math.Min(a.Length, b.Length); i++)
            {
                int x, y;
                bool nx = int.TryParse(a[i], NumberStyles.None, CultureInfo.InvariantCulture, out x);
                bool ny = int.TryParse(b[i], NumberStyles.None, CultureInfo.InvariantCulture, out y);
                int c = nx && ny ? x.CompareTo(y) : nx ? -1 : ny ? 1 : string.CompareOrdinal(a[i], b[i]);
                if (c != 0) return c;
            }
            return a.Length.CompareTo(b.Length);
        }

        public override string ToString()
        {
            return Nums[0] + "." + Nums[1] + "." + Nums[2] + (Nums[3] != 0 ? "." + Nums[3] : "") + (Pre != null ? "-" + Pre : "");
        }
    }

    // Used by Main before any WPF code loads: keep this class free of window types.
    static class UpdateArgs
    {
        public const string SelfCheck = "--fv-selfcheck", Updated = "--fv-updated", UpdatedOld = "--fv-updated-old";
        static string readyToken; // set by --fv-updated <old pid>-<token>: the event to set once the window is up

        // "<exe> --fv-selfcheck <file>": write "FastViewer <version> ok <machine>" there and quit (the updater's check
        // that a downloaded or kept version starts at all). True = answered, Main returns.
        public static bool AnswerSelfCheck(string[] args)
        {
            int i = Array.IndexOf(args, SelfCheck);
            if (i < 0) return false;
            try
            {
                if (i + 1 < args.Length)
                    File.WriteAllText(args[i + 1], "FastViewer " + FvVersion.From(Assembly.GetExecutingAssembly().GetName().Version) +
                        " ok 0x" + (Environment.Is64BitProcess ? 0x8664 : 0x14c).ToString("x") + "\n");
            }
            catch { }
            return true;
        }

        // Started by FastViewer 2.0 going back (or by another updater speaking FastViewer2-system's hand-over): its
        // arguments are taken out (they'd look like a test option) and "--updated" goes in their place (a window of
        // its own, never handed to a FastViewer waiting in the background).
        public static string[] Take(string[] args)
        {
            var kept = new List<string>();
            bool any = false;
            for (int i = 0; i < args.Length; i++)
            {
                string a = args[i];
                if (a == Updated || a == UpdatedOld)
                {
                    any = true;
                    if (i + 1 < args.Length)
                    {
                        if (a == Updated) readyToken = args[i + 1]; // "<old pid>-<random>": the event is named after all of it
                        i++;
                    }
                }
                else if (a == "--from-2x" || a == "--from-1x") any = true;
                else kept.Add(a);
            }
            if (any && !kept.Contains("--updated")) kept.Add("--updated");
            return any ? kept.ToArray() : args;
        }

        // The first window is on screen: the FastViewer that started this one may close now.
        public static void SignalReady()
        {
            string t = readyToken;
            readyToken = null;
            if (t == null) return;
            try
            {
                using (var ev = EventWaitHandle.OpenExisting(EventName(t))) ev.Set();
            }
            catch { } // it's gone already
        }

        public static string EventName(string token) { return @"Local\FastViewer-update-" + token; }
    }

    partial class ViewerWindow
    {
        // The GitHub page updates come from ("owner/FastViewer"). Empty = updates not set up yet.
        const string UpdateRepo = "real4tk/FastViewer";

        bool autoUpdate = true;          // check when FastViewer starts, at most about once a day (Settings)
        DateTime lastUpdateCheck;
        string updateFeed;               // test runs: --update-feed <local .json, or a file saying "refused" to act like GitHub saying no>
        string updatePage;               // test runs: --update-page <local file holding where releases/latest leads>
        bool updateTestAccept;           // test runs: --update-test (accepts the update by itself)
        bool updateTestBetas;            // test runs: --update-betas (as Shift + Check now: test versions too)
        bool updateTestAgain;            // test runs: --update-again (as Settings > Updates > Go to 2.0, with --update-test)
        bool testRun;                    // started with any --option: never contacts GitHub (see Feed)
        DispatcherTimer updateRetry;
        bool closedHooked;
        bool installing; // an update is being downloaded, checked or started: no second one
        volatile bool closedWhileInstalling;

        // 1.33.0: settings lines about 2.0
        string wentBackFrom;             // wentBackFrom=2.0.0: written by 2.0 when you go back to 1.33
        string updateFailed;             // updateFailed=2.0.0: that version didn't start, so it isn't offered by itself again
        DateTime majorNotNow;            // majorNotNow=<ticks>: "Not now" on the 2.0 offer (asks again after 7 days)
        Release majorOffer;              // the 2.0 offer on screen (closing it = Not now)
        Action toastAction2;             // the message's second button (What's new)

        class Release
        {
            public FvVersion Version;
            public string ZipUrl;
            public string Sha256;        // GitHub's digest of the zip ("sha256:..." in the API), null when not known
            public long Size;            // the zip's size from GitHub, 0 when not known
            public string Page;          // the release's page (What's new)
            public bool Pre;             // a test version (pre-release)
            public string LocalExe;      // "Go to FastViewer 2.0 again": the kept copy instead of a download
        }

        // GitHub said no: too many questions from this internet connection for now (it allows 60 an hour).
        class RefusedException : Exception
        {
            public RefusedException() : base("GitHub is busy right now") { }
        }

        static Version CurrentVersion { get { return Assembly.GetExecutingAssembly().GetName().Version; } }
        static FvVersion CurrentFv { get { return FvVersion.From(CurrentVersion); } }

        const string DownloadPrefix = "https://github.com/" + UpdateRepo + "/releases/download/";
        const string PagePrefix = "https://github.com/" + UpdateRepo + "/releases/";
        const string OneXFolder = "FastViewer 1.x", TwoFolder = "FastViewer 2.0";

        string Feed
        {
            get
            {
                if (updateFeed != null) return updateFeed;
                if (testRun) return null; // tests only ever use a local feed, so they can't use up GitHub's limit
                // The list, not /releases/latest: 2.0.0 is first published without "latest" (see the top of this file).
                return UpdateRepo.Length == 0 ? null : "https://api.github.com/repos/" + UpdateRepo + "/releases?per_page=30";
            }
        }

        bool LoadUpdateOption(string key, string v)
        {
            switch (key)
            {
                case "wentBackFrom": wentBackFrom = v.Length == 0 ? null : v; return true;
                case "updateFailed": updateFailed = v.Length == 0 ? null : v; return true;
                case "majorNotNow":
                    long t;
                    if (long.TryParse(v, NumberStyles.Integer, CultureInfo.InvariantCulture, out t) && t >= DateTime.MinValue.Ticks && t <= DateTime.MaxValue.Ticks) majorNotNow = new DateTime(t);
                    return true;
            }
            return false;
        }

        IEnumerable<string> UpdateLines()
        {
            if (wentBackFrom != null) yield return "wentBackFrom=" + wentBackFrom;
            if (updateFailed != null) yield return "updateFailed=" + updateFailed;
            if (majorNotNow != default(DateTime)) yield return "majorNotNow=" + majorNotNow.Ticks.ToString(CultureInfo.InvariantCulture);
        }

        // Called once FastViewer has opened.
        void StartupUpdateCheck()
        {
            // Left over from the last update (the old program can't delete itself while running).
            string exe = Assembly.GetExecutingAssembly().Location;
            try
            {
                foreach (var old in Directory.GetFiles(Path.GetDirectoryName(exe), Path.GetFileName(exe) + ".old*")
                                     .Concat(Directory.GetFiles(Path.GetDirectoryName(exe), Path.GetFileName(exe) + ".failed-*"))
                                     .Concat(Directory.GetFiles(Path.GetDirectoryName(exe), Path.GetFileName(exe) + ".new")))
                    try { File.Delete(old); } catch { } // still in use by an older window: next time
            }
            catch { }
            // The 2.0 offer's close button means "Not now".
            F<System.Windows.Controls.Button>("ToastClose").Click += delegate
            {
                if (majorOffer == null) return;
                majorOffer = null;
                majorNotNow = DateTime.Now;
                SaveSettings();
                if (updateTestAccept) Log("2.0 offer closed: not now (asks again after 7 days)");
            };
            bool due = autoUpdate && (DateTime.Now - lastUpdateCheck).TotalHours >= 20;
            if (updateTestAccept) Log("startup: feed=" + Feed + ", due=" + due + ", wentBackFrom=" + (wentBackFrom ?? "-"));
            if (updateTestAgain) { After(3000, GoToTwoAgain); return; } // (test: Settings > Updates > Go to 2.0)
            if (Feed != null && (due || updateFeed != null)) After(3000, delegate { CheckForUpdates(false); });
        }

        void CheckForUpdates(bool manual) { CheckForUpdates(manual, false); }

        // betas: Shift + "Check now" also looks at test versions (pre-releases), this time only.
        void CheckForUpdates(bool manual, bool betas)
        {
            string feed = Feed;
            if (feed == null)
            {
                if (manual) ShowToast(testRun ? "Test run: updates are only checked with a local test feed." : "Updates aren't set up in this version yet.", null, null, 4, null);
                return;
            }
            if (installing)
            {
                if (manual) ShowToast("FastViewer is updating right now.", null, null, 4, "update");
                return;
            }
            betas |= updateTestBetas;
            if (updateRetry != null) updateRetry.Stop();
            if (manual) ShowToast(betas ? "Checking for updates, test versions included..." : "Checking for updates...", null, null, 0, "update");
            var thread = new Thread(delegate()
            {
                List<Release> found = null;
                string error = null;
                bool busy = false;
                try { found = FetchReleases(feed); }
                catch (Exception ex)
                {
                    // GitHub's API answers only 60 questions an hour per internet connection. The normal releases
                    // page has no such limit: ask that instead (it only knows the latest normal release).
                    busy = IsRefusal(ex);
                    try
                    {
                        var r = FetchFromReleasesPage();
                        found = r == null ? new List<Release>() : new List<Release> { r };
                        if (updateTestAccept) Log("API refused or failed (" + ex.Message + "), used the releases page");
                    }
                    catch (Exception ex2)
                    {
                        busy |= IsRefusal(ex2);
                        error = ex.Message;
                    }
                }
                Dispatcher.BeginInvoke(new Action(delegate
                {
                    Release latest = error != null ? null : Choose(found, manual, betas);
                    if (updateTestAccept) Log("checked: " + (error != null ? (busy ? "busy: " : "error: ") + error : latest == null ? "no usable release (" + found.Count + " listed)" : latest.Version + " at " + latest.ZipUrl + (latest.Sha256 != null ? " (sha256 known)" : "")));
                    if (error != null)
                    {
                        // Not counted as a check: FastViewer tries again by itself in a while (and when it next starts).
                        RetryUpdateCheckLater();
                        if (manual)
                            ShowToast(busy ? "GitHub is busy right now. FastViewer will try again later."
                                           : "Couldn't reach GitHub to check for updates. FastViewer will try again later.", null, null, 6, "update");
                        return;
                    }
                    lastUpdateCheck = DateTime.Now;
                    SaveSettings();
                    if (latest == null)
                    {
                        if (manual) ShowToast("You have the latest version (" + CurrentVersion.ToString(3) + ").", null, null, 4, "update");
                        else if (updateTestAccept) Log("update test: nothing newer");
                        return;
                    }
                    if (installing) return; // an update started meanwhile
                    OfferUpdate(latest);
                    if (updateTestAccept) InstallUpdate(latest);
                }));
            });
            thread.IsBackground = true;
            thread.Start();
        }

        // The newest release above this version. A check by itself skips: test versions (unless asked), a version
        // that didn't start here before, the 2.0 you went back from (or older), and 2.0 for 7 days after "Not now".
        Release Choose(List<Release> found, bool manual, bool betas)
        {
            var current = CurrentFv;
            var back = FvVersion.Parse(wentBackFrom);
            var failed = FvVersion.Parse(updateFailed);
            Release best = null;
            foreach (var r in found)
            {
                if (r.Version.CompareTo(current) <= 0) continue;
                if (r.Pre && !betas) continue;
                if (!manual)
                {
                    string why = null;
                    if (failed != null && r.Version.CompareTo(failed) == 0) why = "didn't start here before";
                    else if (back != null && r.Version.Major >= 2 && r.Version.CompareTo(back) <= 0) why = "went back from " + wentBackFrom;
                    else if (r.Version.Major > current.Major && (DateTime.Now - majorNotNow).TotalDays < 7) why = "not now (" + majorNotNow.ToString("d MMM HH:mm", CultureInfo.InvariantCulture) + ")";
                    if (why != null)
                    {
                        if (updateTestAccept) Log("skipped " + r.Version + ": " + why);
                        continue;
                    }
                }
                if (best == null || r.Version.CompareTo(best.Version) > 0) best = r;
            }
            return best;
        }

        void OfferUpdate(Release r)
        {
            majorOffer = null;
            if (r.Version.Major > CurrentFv.Major)
            {
                ShowToast(r.Pre ? "FastViewer " + r.Version + ", a test version of FastViewer 2.0, is available."
                                : "FastViewer 2.0 is here: rebuilt from the ground up, faster, with new looks.",
                          "Update now", delegate { majorOffer = null; InstallUpdate(r); }, 0, "update");
                if (r.Page != null && r.Page.StartsWith(PagePrefix, StringComparison.OrdinalIgnoreCase))
                    ShowToastSecond("What's new", delegate
                    {
                        if (testRun) Log("would open " + r.Page);
                        else try { Process.Start(r.Page); } catch { }
                    });
                majorOffer = r;
                if (updateTestAccept) Log("offered: '" + F<System.Windows.Controls.TextBlock>("ToastText").Text + "'");
            }
            else
                ShowToast("FastViewer " + r.Version + " is available.", "Update now", delegate { InstallUpdate(r); }, 0, "update");
        }

        void ShowToastSecond(string button, Action action)
        {
            var b = F<System.Windows.Controls.Button>("ToastBtn2");
            b.Content = button;
            b.Visibility = Visibility.Visible;
            toastAction2 = action;
        }

        // A quiet second try, half an hour later, while this window stays open.
        void RetryUpdateCheckLater()
        {
            if (updateRetry == null)
            {
                updateRetry = new DispatcherTimer { Interval = TimeSpan.FromMinutes(updateTestAccept ? 0.05 : 30) };
                updateRetry.Tick += delegate { updateRetry.Stop(); if (autoUpdate || updateTestAccept) CheckForUpdates(false); };
            }
            updateRetry.Stop();
            updateRetry.Start();
        }

        static bool IsRefusal(Exception ex)
        {
            if (ex is RefusedException) return true;
            var web = ex as WebException;
            var response = web == null ? null : web.Response as HttpWebResponse;
            return response != null && ((int)response.StatusCode == 403 || (int)response.StatusCode == 429);
        }

        // GitHub's release list (an older-style single release is read too: test feeds).
        List<Release> FetchReleases(string feed)
        {
            string json;
            if (File.Exists(feed)) json = File.ReadAllText(feed);
            else using (var web = NewWebClient()) { web.Encoding = System.Text.Encoding.UTF8; json = web.DownloadString(feed); }
            if (json.Trim() == "refused") throw new RefusedException(); // test runs: GitHub saying no

            var js = new JavaScriptSerializer { MaxJsonLength = 64 * 1024 * 1024 };
            object root = js.DeserializeObject(json);
            var items = root as object[] ?? (root is Dictionary<string, object> ? new[] { root } : new object[0]);
            var list = new List<Release>();
            foreach (var item in items)
            {
                var data = item as Dictionary<string, object>;
                if (data == null || Bool(data, "draft")) continue;
                var version = FvVersion.Parse(Text(data, "tag_name"));
                if (version == null) continue;
                var release = new Release { Version = version, Pre = version.Pre != null || Bool(data, "prerelease"), Page = Text(data, "html_url") };
                var assets = data.ContainsKey("assets") ? data["assets"] as IEnumerable : null;
                if (assets == null) continue;
                string wanted = "FastViewer-" + Text(data, "tag_name").Trim().TrimStart('v', 'V') + ".zip";
                foreach (var a in assets)
                {
                    var asset = a as Dictionary<string, object>;
                    if (asset == null) continue;
                    string name = Text(asset, "name"), url = Text(asset, "browser_download_url");
                    if (name == null || url == null) continue;
                    if (!name.StartsWith("FastViewer", StringComparison.OrdinalIgnoreCase) || !name.EndsWith(".zip", StringComparison.OrdinalIgnoreCase)) continue;
                    if (!Trusted(url)) continue;
                    bool exact = name.Equals(wanted, StringComparison.OrdinalIgnoreCase);
                    if (release.ZipUrl != null && !exact) continue; // FastViewer-<version>.zip first, else any FastViewer*.zip
                    release.ZipUrl = url;
                    string digest = Text(asset, "digest");
                    release.Sha256 = digest != null && digest.StartsWith("sha256:", StringComparison.OrdinalIgnoreCase) ? digest.Substring(7).Trim().ToLowerInvariant() : null;
                    object size;
                    release.Size = asset.TryGetValue("size", out size) && size != null ? Convert.ToInt64(size, CultureInfo.InvariantCulture) : 0;
                    if (exact) break;
                }
                if (release.ZipUrl != null) list.Add(release);
            }
            return list;
        }

        static string Text(Dictionary<string, object> d, string key)
        {
            object v;
            return d.TryGetValue(key, out v) ? v as string : null;
        }

        static bool Bool(Dictionary<string, object> d, string key)
        {
            object v;
            return d.TryGetValue(key, out v) && v is bool && (bool)v;
        }

        // Only download from this FastViewer's own GitHub page (or a local file in test runs).
        bool Trusted(string url)
        {
            bool github = url.StartsWith(DownloadPrefix, StringComparison.OrdinalIgnoreCase) && !url.Contains("..");
            return updateFeed != null ? File.Exists(url) || github : github;
        }

        // github.com/<repo>/releases/latest leads to .../releases/tag/v1.15.4; the zip of that release is always
        // FastViewer-1.15.4.zip (that's how releases are made), and it's only offered if it's really there.
        Release FetchFromReleasesPage()
        {
            string location;
            if (testRun)
            {
                if (updatePage == null) throw new Exception("no releases page in this test");
                location = File.ReadAllText(updatePage).Trim();
                if (location == "refused") throw new RefusedException();
            }
            else
            {
                var request = (HttpWebRequest)WebRequest.Create("https://github.com/" + UpdateRepo + "/releases/latest");
                ServicePointManager.SecurityProtocol |= SecurityProtocolType.Tls12;
                request.AllowAutoRedirect = false;
                request.Method = "HEAD";
                request.UserAgent = "FastViewer/" + CurrentVersion.ToString(3);
                request.Timeout = 15000;
                using (var response = (HttpWebResponse)request.GetResponse()) location = response.Headers["Location"] ?? "";
            }
            const string marker = "/releases/tag/";
            int at = location.IndexOf(marker, StringComparison.OrdinalIgnoreCase);
            if (at < 0) return null;
            string tag = Uri.UnescapeDataString(location.Substring(at + marker.Length).Trim('/'));
            var version = FvVersion.Parse(tag);
            if (version == null) return null;
            if (version.Major > CurrentFv.Major) return null; // 2.0 only through the release list: it has the size and checksum
            string zip = DownloadPrefix + Uri.EscapeDataString(tag) + "/FastViewer-" + version + ".zip";
            if (!testRun)
            {
                var check = (HttpWebRequest)WebRequest.Create(zip);
                check.Method = "HEAD";
                check.UserAgent = "FastViewer/" + CurrentVersion.ToString(3);
                check.Timeout = 15000;
                using (check.GetResponse()) { } // throws if the release has no such zip
            }
            return new Release { Version = version, ZipUrl = zip, Pre = version.Pre != null, Page = PagePrefix + "tag/" + Uri.EscapeDataString(tag) };
        }

        static Version Normalize(Version v) // 1.8.0 and 1.8.0.0 are the same version
        {
            return new Version(v.Major, v.Minor, Math.Max(0, v.Build), Math.Max(0, v.Revision));
        }

        static WebClient NewWebClient()
        {
            ServicePointManager.SecurityProtocol |= SecurityProtocolType.Tls12;
            var web = new GitHubOnlyWebClient();
            web.Headers[HttpRequestHeader.UserAgent] = "FastViewer/" + CurrentVersion.ToString(3);
            web.Headers[HttpRequestHeader.Accept] = "application/vnd.github+json";
            return web;
        }

        // Downloads and the release list only from GitHub over HTTPS, also after a redirect (as 2.0's own updater).
        class GitHubOnlyWebClient : WebClient
        {
            protected override WebResponse GetWebResponse(WebRequest request)
            {
                var response = base.GetWebResponse(request);
                Uri u = response.ResponseUri;
                string host = u == null ? "" : u.Host.ToLowerInvariant();
                if (u == null || u.Scheme != Uri.UriSchemeHttps ||
                    !(host == "github.com" || host == "api.github.com" || host.EndsWith(".githubusercontent.com")))
                {
                    response.Close();
                    throw new WebException("the download was sent to " + (u == null ? "?" : u.Host) + ", not GitHub");
                }
                return response;
            }
        }

        // Settings > Updates: while 2.0's copy is kept (you went back), "Go to FastViewer 2.0 again".
        string KeptTwo
        {
            get
            {
                try
                {
                    string f = Path.Combine(Path.GetDirectoryName(Assembly.GetExecutingAssembly().Location), TwoFolder, "FastViewer.exe");
                    return File.Exists(f) ? f : null;
                }
                catch { return null; }
            }
        }

        string KeptTwoVersion(string kept)
        {
            try
            {
                var v = FvVersion.Parse(FileVersionInfo.GetVersionInfo(kept).ProductVersion);
                return v == null ? null : v.ToString();
            }
            catch { return null; }
        }

        void GoToTwoAgain()
        {
            string kept = KeptTwo;
            var v = kept == null ? null : FvVersion.Parse(KeptTwoVersion(kept));
            if (v == null || v.Major < 2)
            {
                ShowToast("The kept copy of FastViewer 2.0 can't be used.", null, null, 6, "update");
                return;
            }
            InstallUpdate(new Release { Version = v, LocalExe = kept, Pre = v.Pre != null });
        }

        void InstallUpdate(Release release)
        {
            if (installing) return;
            installing = true;
            if (!closedHooked)
            {
                closedHooked = true;
                Closed += delegate { closedWhileInstalling = installing; };
            }
            bool again = release.LocalExe != null;
            ShowToast(again ? "Checking FastViewer " + release.Version + "..." : "Downloading FastViewer " + release.Version + "...", null, null, 0, "update");
            string exe = Assembly.GetExecutingAssembly().Location;
            var thread = new Thread(delegate()
            {
                string error = null;
                bool native = false;
                string old = exe + ".old", staged = exe + ".new";
                string temp = Path.Combine(Path.GetTempPath(), "FastViewer-update-" + Guid.NewGuid().ToString("N"));
                var sw = Stopwatch.StartNew();
                try
                {
                    StillThisVersion(exe);
                    Directory.CreateDirectory(temp);
                    string zip = Path.Combine(temp, "update.zip"), fresh = Path.Combine(temp, "FastViewer.exe");
                    if (again) File.Copy(release.LocalExe, fresh);
                    else
                    {
                        if (File.Exists(release.ZipUrl)) File.Copy(release.ZipUrl, zip);
                        else if (testRun) throw new Exception("test run: would download " + release.ZipUrl); // tests never download from GitHub
                        else using (var web = NewWebClient()) web.DownloadFile(release.ZipUrl, zip);
                        CheckZip(zip, release);
                        using (var archive = ZipFile.OpenRead(zip))
                        {
                            var entry = archive.Entries.FirstOrDefault(e => e.FullName.Equals("FastViewer.exe", StringComparison.OrdinalIgnoreCase))
                                     ?? archive.Entries.FirstOrDefault(e => e.FullName.Equals("FastViewer2.exe", StringComparison.OrdinalIgnoreCase));
                            if (entry == null) throw new Exception("the download doesn't contain FastViewer.exe");
                            entry.ExtractToFile(fresh);
                        }
                    }
                    native = CheckExe(fresh, release, temp);
                    if (updateTestAccept) Log("checked the new exe (" + (native ? "native" : ".NET") + ") in " + sw.ElapsedMilliseconds + " ms");

                    // Room for the new exe, the old one moved aside and 1.x's copy.
                    long need = new FileInfo(fresh).Length + (native ? new FileInfo(exe).Length : 0) + 4 * 1024 * 1024;
                    long free = FreeSpace(exe);
                    if (free >= 0 && free < need)
                        throw new Exception("there isn't enough free space on " + Path.GetPathRoot(exe).TrimEnd('\\') + " for the update (" +
                            Math.Max(0.1, (need - free) / 1048576.0).ToString("0.0", CultureInfo.InvariantCulture) + " MB more is needed). Free some space and try again");

                    // Nothing has changed yet: stop here if this window was closed meanwhile, or another one updated.
                    if (closedWhileInstalling) throw new Exception("the window was closed");
                    StillThisVersion(exe);

                    // 1.33.0: going to 2.0 keeps this version in "FastViewer 1.x" next to it, for "Go back to FastViewer 1.33".
                    // Copy, not move: if the copy fails nothing has changed yet.
                    if (native && release.Version.Major > CurrentFv.Major) KeepOneX(exe, release.Version);

                    // Swap: a running program's file can be renamed, so move this one aside and put the new one in its place.
                    // The new one is first copied next to it, so the swap itself is two renames (never a half-written exe).
                    File.Copy(fresh, staged, true);
                    if (new FileInfo(staged).Length != new FileInfo(fresh).Length) throw new IOException("the copy is incomplete");
                    if (File.Exists(old))
                    {
                        // Another FastViewer window (or the one waiting in the background) may still run from the last
                        // update's old file: it can't be deleted then, but it can be moved out of the way.
                        try { File.Delete(old); }
                        catch (UnauthorizedAccessException) { File.Move(old, exe + ".old-" + Guid.NewGuid().ToString("N").Substring(0, 8)); }
                        catch (IOException) { File.Move(old, exe + ".old-" + Guid.NewGuid().ToString("N").Substring(0, 8)); }
                    }
                    MoveRetry(exe, old);
                    try { MoveRetry(staged, exe); }
                    catch
                    {
                        MoveRetry(old, exe); // put things back as they were
                        throw;
                    }
                }
                catch (UnauthorizedAccessException) { error = "Windows doesn't allow changing files in FastViewer's folder. Download the new zip instead."; }
                catch (Exception ex) { error = ex.Message; }
                finally
                {
                    try { Directory.Delete(temp, true); } catch { }
                    try { if (File.Exists(staged)) File.Delete(staged); } catch { }
                }
                Dispatcher.BeginInvoke(new Action(delegate
                {
                    if (error != null)
                    {
                        installing = false;
                        ShowToast("Couldn't update: " + error, null, null, 8, "update");
                        Log("update failed: " + error);
                        return;
                    }
                    Log("updated to " + release.Version + " (swap done " + sw.ElapsedMilliseconds + " ms after the start)");
                    // Restart on the same file.
                    RememberPosition(shown);
                    SavePositions();
                    if (native)
                    {
                        wentBackFrom = null; // on 2.0 again: going back later writes a new line
                        updateFailed = null;
                        majorNotNow = default(DateTime);
                    }
                    SaveSettings(); // before 2.0 starts: nothing written over what 2.0 saves in its first seconds
                    PrepareRestart(); // the new version takes over receiving files
                    if (native) { StartNative(exe, old, release); return; }
                    if (testRun) Log("restart skipped (test run: no new window, the background copy is left alone)");
                    else if (!updateTestAccept)
                    {
                        // A FastViewer waiting in the background still runs the old version: it quits, and the new one
                        // opens in a window of its own (--updated: not handed to the old one on the way).
                        SingleInstance.AskBackgroundToQuit();
                        Process.Start(exe, (CurrentFile == null ? "" : "\"" + CurrentFile + "\" ") + "--updated");
                    }
                    Close();
                }));
            });
            thread.IsBackground = false; // closing the window doesn't cut the swap short
            thread.Start();
        }

        // Another FastViewer window may already have updated this file and runs from FastViewer.exe.old now: going on
        // would copy the new version over the kept 1.x copy.
        static void StillThisVersion(string exe)
        {
            bool same;
            try { same = Normalize(AssemblyName.GetAssemblyName(exe).Version) == Normalize(CurrentVersion); }
            catch { same = false; } // not a .NET program any more: 2.0
            if (!same) throw new Exception("FastViewer was already updated in another window. Close this window and open FastViewer again");
        }

        // A virus scanner may hold a brand-new exe for a moment.
        static void MoveRetry(string from, string to)
        {
            for (int i = 1; ; i++)
            {
                try { File.Move(from, to); return; }
                catch (Exception) { if (i >= 10) throw; Thread.Sleep(100); }
            }
        }

        // The downloaded zip: GitHub's size and SHA-256 (when GitHub gave them).
        static void CheckZip(string zip, Release release)
        {
            long length = new FileInfo(zip).Length;
            if (release.Size > 0 && length != release.Size) throw new Exception("the download is incomplete (" + length + " of " + release.Size + " bytes)");
            if (release.Sha256 == null) return;
            string hash;
            using (var sha = SHA256.Create())
            using (var f = File.OpenRead(zip))
                hash = BitConverter.ToString(sha.ComputeHash(f)).Replace("-", "").ToLowerInvariant();
            if (hash != release.Sha256) throw new Exception("the download is damaged (it doesn't match GitHub's checksum)");
        }

        // A FastViewer 1.x (.NET) exe: newer than this one. A native exe (2.0): version information says FastViewer and
        // the release's version, it's made for this PC, and its self-check run answers. True = native.
        bool CheckExe(string fresh, Release release, string temp)
        {
            try
            {
                var downloaded = Normalize(AssemblyName.GetAssemblyName(fresh).Version);
                if (downloaded <= CurrentVersion) throw new Exception("the download isn't newer than this version");
                return false;
            }
            catch (BadImageFormatException) { } // not a .NET program: FastViewer 2.0

            var info = FileVersionInfo.GetVersionInfo(fresh);
            if ((info.ProductName ?? "").Trim() != "FastViewer") throw new Exception("the download isn't FastViewer");
            var v = FvVersion.Parse(info.ProductVersion);
            if (v == null || v.CompareTo(release.Version) != 0)
                throw new Exception("the download is version " + (v == null ? "?" : v.ToString()) + ", not " + release.Version);
            if (v.CompareTo(CurrentFv) <= 0) throw new Exception("the download isn't newer than this version");
            int machine = PeMachine(fresh);
            bool arm = (Environment.GetEnvironmentVariable("PROCESSOR_ARCHITEW6432") ?? Environment.GetEnvironmentVariable("PROCESSOR_ARCHITECTURE") ?? "").ToUpperInvariant() == "ARM64";
            bool runs = machine == 0x14c || (machine == 0x8664 && Environment.Is64BitOperatingSystem) || (machine == 0xAA64 && arm);
            if (!runs) throw new Exception("the download isn't made for this PC");

            // The self-check: the new exe starts without a window, writes "FastViewer <version> ok ..." and quits.
            string answer = Path.Combine(temp, "selfcheck.txt");
            var psi = new ProcessStartInfo(fresh, UpdateArgs.SelfCheck + " \"" + answer + "\"") { UseShellExecute = false, CreateNoWindow = true, WorkingDirectory = temp };
            using (var p = Process.Start(psi))
            {
                if (!p.WaitForExit(testRun ? 8000 : 20000))
                {
                    try { p.Kill(); } catch { }
                    throw new Exception("FastViewer " + release.Version + " didn't answer its start-up check");
                }
            }
            string said = File.Exists(answer) ? File.ReadAllText(answer).Trim() : "";
            var words = said.Split(' ');
            var saidVersion = words.Length >= 3 && words[0] == "FastViewer" && words[2] == "ok" ? FvVersion.Parse(words[1]) : null;
            if (saidVersion == null || saidVersion.CompareTo(release.Version) != 0)
                throw new Exception("FastViewer " + release.Version + " failed its start-up check");
            return true;
        }

        static int PeMachine(string file)
        {
            using (var f = File.OpenRead(file))
            using (var r = new BinaryReader(f))
            {
                if (f.Length < 0x40 || r.ReadUInt16() != 0x5A4D) return 0;
                f.Position = 0x3C;
                int pe = r.ReadInt32();
                if (pe <= 0 || pe > f.Length - 6) return 0;
                f.Position = pe;
                if (r.ReadUInt32() != 0x4550) return 0;
                return r.ReadUInt16();
            }
        }

        static long FreeSpace(string file)
        {
            try { return new DriveInfo(Path.GetPathRoot(Path.GetFullPath(file))).AvailableFreeSpace; }
            catch { return -1; } // a network folder: not known
        }

        // "FastViewer 1.x\FastViewer.exe" next to FastViewer.exe, plus "How to go back.txt". An equal copy already there
        // is kept as it is.
        void KeepOneX(string exe, FvVersion to)
        {
            string dir = Path.Combine(Path.GetDirectoryName(exe), OneXFolder);
            string target = Path.Combine(dir, "FastViewer.exe");
            Directory.CreateDirectory(dir);
            bool same = File.Exists(target) && new FileInfo(target).Length == new FileInfo(exe).Length &&
                        FileVersionInfo.GetVersionInfo(target).FileVersion == FileVersionInfo.GetVersionInfo(exe).FileVersion;
            try
            {
                if (!same)
                {
                    string part = target + ".part";
                    File.Copy(exe, part, true);
                    if (new FileInfo(part).Length != new FileInfo(exe).Length) throw new IOException("the copy is incomplete");
                    if (File.Exists(target))
                    {
                        // An older copy (e.g. 1.33.0 before 1.33.1): replaced; if it's running it's moved aside instead.
                        try { File.Delete(target); }
                        catch { File.Move(target, target + ".old-" + Guid.NewGuid().ToString("N").Substring(0, 8)); }
                    }
                    File.Move(part, target);
                }
                string v = CurrentVersion.ToString(3);
                File.WriteAllText(Path.Combine(dir, "How to go back.txt"),
                    "How to go back to FastViewer " + v + "\r\n\r\n" +
                    "FastViewer 2.0 can take you back by itself: Settings > Updates > \"Go back to FastViewer 1.33\".\r\n\r\n" +
                    "If FastViewer 2.0 doesn't start at all, do it by hand:\r\n" +
                    "1. Quit FastViewer: if its icon is by the clock, right-click it and choose Quit.\r\n" +
                    "2. Copy FastViewer.exe from this folder over the FastViewer.exe in the folder above:\r\n" +
                    "   " + exe + "\r\n" +
                    "3. Open a photo or video as usual.\r\n\r\n" +
                    "Your settings, looks and recent files stay: both versions use the same ones.\r\n\r\n" +
                    "This copy of FastViewer " + v + " was kept on " + DateTime.Now.ToString("d MMMM yyyy", CultureInfo.InvariantCulture) +
                    " when FastViewer updated to " + to + ".\r\n");
            }
            catch (UnauthorizedAccessException) { throw; }
            catch (Exception ex)
            {
                throw new Exception("couldn't keep a copy of FastViewer " + CurrentVersion.ToString(3) + " (" + ex.Message.TrimEnd('.') + "), so nothing was changed");
            }
            if (updateTestAccept) Log("kept a copy of " + CurrentVersion.ToString(3) + " in " + OneXFolder + (same ? " (already there)" : ""));
        }

        // FastViewer 2.0 is in place: start it with FastViewer2-system's hand-over and close once it says its window is
        // up. If it closes before that, everything is put back and this version keeps running.
        void StartNative(string exe, string old, Release release)
        {
            if (!testRun) SingleInstance.AskBackgroundToQuit(); // the background copy runs 1.x: it makes way
            ShowToast("Starting FastViewer " + release.Version + "...", null, null, 0, "update");
            // FastViewer2-system's hand-over: --fv-updated <this pid>-<random>, event Local\FastViewer-update-<that whole value>
            string token = Process.GetCurrentProcess().Id + "-" + Guid.NewGuid().ToString("N").Substring(0, 16);
            var ready = new EventWaitHandle(false, EventResetMode.ManualReset, UpdateArgs.EventName(token));
            // The file first: an app that doesn't know --from-1x would take the next word as its value.
            string args = (CurrentFile == null ? "" : "\"" + CurrentFile + "\" ") +
                          UpdateArgs.Updated + " " + token + " " + UpdateArgs.UpdatedOld + " \"" + old + "\" --from-1x";
            Process p;
            try { p = Process.Start(new ProcessStartInfo(exe, args) { UseShellExecute = false, WorkingDirectory = Path.GetDirectoryName(exe) }); }
            catch (Exception ex)
            {
                ready.Dispose();
                NativeDidNotStart(release, ex.Message, PutBack(exe, old, release));
                return;
            }
            if (updateTestAccept) Log("started " + release.Version + " (pid " + p.Id + "): " + args);
            var sw = Stopwatch.StartNew();
            new Thread(delegate()
            {
                int which;
                using (var exited = new ManualResetEvent(false) { SafeWaitHandle = new Microsoft.Win32.SafeHandles.SafeWaitHandle(p.Handle, false) })
                    which = WaitHandle.WaitAny(new WaitHandle[] { ready, exited }, testRun ? 15000 : 30000);
                bool isReady = which == 0 || ready.WaitOne(0);
                ready.Dispose();
                bool up = isReady || which == WaitHandle.WaitTimeout;
                // Put back here, not on the window's thread: this runs on even if the window was closed meanwhile.
                string putBackError = up ? null : PutBack(exe, old, release);
                Dispatcher.BeginInvoke(new Action(delegate
                {
                    if (up)
                    {
                        Log(isReady ? "FastViewer " + release.Version + " is up after " + sw.ElapsedMilliseconds + " ms: closing"
                                    : "FastViewer " + release.Version + " still starting after " + sw.ElapsedMilliseconds + " ms: closing anyway");
                        Close();
                    }
                    else NativeDidNotStart(release, "it closed while starting (exit code " + SafeExitCode(p) + ")", putBackError);
                }));
            }) { IsBackground = false }.Start();
        }

        static string SafeExitCode(Process p)
        {
            try { return p.ExitCode.ToString(CultureInfo.InvariantCulture); } catch { return "?"; }
        }

        // 2.0 didn't start: its exe -> FastViewer.exe.failed-<version>, this one back as FastViewer.exe. Null = done.
        static string PutBack(string exe, string old, Release release)
        {
            try
            {
                string failed = exe + ".failed-" + release.Version;
                for (int n = 2; File.Exists(failed); n++) failed = exe + ".failed-" + release.Version + "-" + n;
                MoveRetry(exe, failed);
                try { MoveRetry(old, exe); }
                catch
                {
                    try { MoveRetry(failed, exe); } catch { } // never no FastViewer.exe at all
                    throw;
                }
                return null;
            }
            catch (Exception ex) { return ex.Message; }
        }

        void NativeDidNotStart(Release release, string why, string error)
        {
            installing = false;
            quitting = false; // keeps running: back to normal
            updateFailed = release.Version.ToString();
            SaveSettings();
            Log("FastViewer " + release.Version + " didn't start (" + why + "); " + (error == null ? "put back" : "PUT BACK FAILED: " + error));
            ShowToast(error == null
                ? "FastViewer " + release.Version + " didn't start, so you still have FastViewer " + CurrentVersion.ToString(3) + ". It won't be offered again by itself."
                : "FastViewer " + release.Version + " didn't start, and FastViewer " + CurrentVersion.ToString(3) + " couldn't be put back (" + error + "). Copy \"" + OneXFolder + "\\FastViewer.exe\" over FastViewer.exe.",
                null, null, 0, "error");
        }
    }
}
