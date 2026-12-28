# Visible tests on the second screen while the user works on the main one (the user's wish, 27 Dec 2026): only what needs
# no real mouse, no keyboard and no main screen. The windows never become the active one (`--aside`; each run checks it
# 100 times a second), the pointer is never moved, nothing opens on the main screen.
# May run at any time, also while the user works on the main screen (28 Dec 2026: "btw you can always test on my second
# monitor i dont mind that when im using my pc"): no quiet moment is waited for. It waits only while: the active window or
# something full screen is on that screen, the pointer is on it (and moved in the last 20 s), a game or another program is
# full screen on any screen, a FastViewer plays ("just make sure it doesnt pop up when i watch dexter", 27 Dec), or another
# visible test runs. -WaitMinutes 0 = no limit. A run itself stops when another window comes over it or the pointer comes to it.
# The processor's load is noted with every result; -MaxLoad 30 waits until the PC is no busier than that.
#   .\tests\release\aside-batch.ps1 [-Only proof,full,glass,pace,ops] [-ExePath ..] [-Screen 2]
param([string]$Only = 'proof,full,glass,ops,pace', [int]$WaitMinutes = 0, [string]$ExePath = '', [int]$Screen = 2, [string]$Tag = '', [string]$More = '', [int]$MaxLoad = 100)
$Here = $PSScriptRoot; $T = Split-Path $Here -Parent; $want = $Only -split ','; $extra = $More
$runops = Join-Path $T 'ops\run-ops.ps1'
$out = Join-Path $T 'results\release\visible'; New-Item -ItemType Directory -Force $out | Out-Null
$sum = Join-Path $out "aside$Tag.txt"
"aside batch $(Get-Date -Format 'yyyy-MM-dd HH:mm')" | Set-Content $sum
function Say([string]$s) { Write-Host $s; $s | Add-Content $sum }
. (Join-Path $Here 'common.ps1')
Add-Type @'
using System; using System.Text; using System.Runtime.InteropServices;
public static class Asd {
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
  [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X, Y; }
  [DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(IntPtr c);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(POINT p);
  [DllImport("user32.dll")] static extern IntPtr GetAncestor(IntPtr h, uint f);
  [DllImport("user32.dll")] static extern bool GetCursorPos(out POINT p);
  [DllImport("user32.dll")] static extern bool IsZoomed(IntPtr h);
  [DllImport("user32.dll")] static extern int GetClassName(IntPtr h, StringBuilder s, int n);
  delegate bool MonProc(IntPtr m, IntPtr dc, ref RECT r, IntPtr l);
  [DllImport("user32.dll")] static extern bool EnumDisplayMonitors(IntPtr dc, IntPtr clip, MonProc p, IntPtr l);
  // the nth screen (1 = the main one, at 0,0)
  public static int[] Mon(int n) {
    var all = new System.Collections.Generic.List<RECT>();
    EnumDisplayMonitors(IntPtr.Zero, IntPtr.Zero, delegate(IntPtr m, IntPtr dc, ref RECT r, IntPtr l) { if (r.L == 0 && r.T == 0) all.Insert(0, r); else all.Add(r); return true; }, IntPtr.Zero);
    if (n > all.Count) return null; var q = all[n - 1]; return new[] { q.L, q.T, q.R, q.B };
  }
  static string Cls(IntPtr h) { var c = new StringBuilder(64); GetClassName(h, c, 64); return c.ToString(); }
  static bool Shell(string n) { return n == "Progman" || n == "WorkerW" || n.StartsWith("Shell_"); }
  delegate bool WinProc(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] static extern bool EnumWindows(WinProc p, IntPtr l);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] static extern bool IsIconic(IntPtr h);
  [DllImport("user32.dll")] static extern int GetWindowLong(IntPtr h, int i);
  [DllImport("dwmapi.dll")] static extern int DwmGetWindowAttribute(IntPtr h, int a, out int v, int s);
  // a window that always stays on top (a mini player): the user is watching it, and it would lie over the test
  static string OnTop(int[] s) {
    string found = "";
    EnumWindows(delegate(IntPtr h, IntPtr l) {
      int c = 0; RECT w; if (!IsWindowVisible(h) || IsIconic(h) || (GetWindowLong(h, -20) & 8) == 0 || Shell(Cls(h))) return true;
      DwmGetWindowAttribute(h, 14, out c, 4); if (c != 0 || !GetWindowRect(h, out w) || w.R - w.L < 40 || w.B - w.T < 40) return true;
      if (w.L < s[2] && w.R > s[0] && w.T < s[3] && w.B > s[1]) { uint p; GetWindowThreadProcessId(h, out p); found = "a window that stays on top (process " + p + ") is on it"; return false; }
      return true;
    }, IntPtr.Zero);
    return found;
  }
  // why the screen can't be used now ("" = free), and where the pointer is
  public static string Busy(int[] s) {
    IntPtr f = GetForegroundWindow(); RECT w;
    if (f != IntPtr.Zero && !Shell(Cls(f)) && GetWindowRect(f, out w)) {
      int cx = (w.L + w.R) / 2, cy = (w.T + w.B) / 2;
      if (cx >= s[0] && cx < s[2] && cy >= s[1] && cy < s[3]) { uint p; GetWindowThreadProcessId(f, out p); return "the active window (process " + p + ") is on it"; }
    }
    var q = new POINT(); q.X = (s[0] + s[2]) / 2; q.Y = (s[1] + s[3]) / 2;
    IntPtr h = GetAncestor(WindowFromPoint(q), 2);
    if (h != IntPtr.Zero && !IsZoomed(h) && !Shell(Cls(h)) && GetWindowRect(h, out w) && w.L <= s[0] && w.T <= s[1] && w.R >= s[2] && w.B >= s[3]) return "something is full screen on it";
    return OnTop(s);
  }
  // a program full screen on the main screen (a game). FastViewer and the desktop don't count.
  public static string Game() {
    var s = Mon(1); RECT w; var q = new POINT(); q.X = (s[0] + s[2]) / 2; q.Y = (s[1] + s[3]) / 2;
    foreach (IntPtr h in new[] { GetAncestor(WindowFromPoint(q), 2), GetForegroundWindow() }) {
      if (h == IntPtr.Zero || IsZoomed(h) || Shell(Cls(h)) || !GetWindowRect(h, out w)) continue;
      if (w.L > s[0] || w.T > s[1] || w.R < s[2] || w.B < s[3]) continue;
      uint p; GetWindowThreadProcessId(h, out p); string n = ""; try { n = System.Diagnostics.Process.GetProcessById((int)p).ProcessName; } catch { }
      if (n != "explorer" && !n.StartsWith("FastViewer")) return n + " is full screen";
    }
    return "";
  }
  public static bool Shown(IntPtr h) { return h != IntPtr.Zero && IsWindowVisible(h) && !IsIconic(h); }
  public static bool Pointer(int[] s, out string at) { POINT p; GetCursorPos(out p); at = p.X + "," + p.Y; return p.X >= s[0] && p.X < s[2] && p.Y >= s[1] && p.Y < s[3]; }
}
'@ -ErrorAction Stop
[void][Asd]::SetProcessDpiAwarenessContext([IntPtr]-4)
$scr = [Asd]::Mon($Screen); if (-not $scr) { Say "screen $Screen isn't there: nothing runs"; exit 3 }
Say "screen ${Screen}: $($scr -join ',')"
function Wait-Aside([string]$what) {
  $t0 = Get-Date; $since = Get-Date; $prev = ''; $told = ''
  while (-not $WaitMinutes -or ((Get-Date) - $t0).TotalMinutes -lt $WaitMinutes) {
    $at = ''; $here = [Asd]::Pointer($scr, [ref]$at); $why = [Asd]::Busy($scr)
    if (-not $why) { $why = [Asd]::Game() }
    if ($at -ne $prev) { $prev = $at; $since = Get-Date }
    if (-not $why -and $here -and ((Get-Date) - $since).TotalSeconds -lt 20) { $why = 'the pointer is on it' }
    # (nothing comes up on any screen while a FastViewer plays, muted too; an open one that is paused is no reason to wait: 28 Dec 2026)
    if (-not $why) { & (Join-Path $T 'probe\target\release\probe.exe') --playing | Out-Null; if ($LASTEXITCODE) { $why = 'a FastViewer is playing' } }
    if (-not $why -and $MaxLoad -lt 100 -and (Get-Load) -gt $MaxLoad) { $why = "the PC is busier than $MaxLoad %" }
    if (-not $why -and -not (Take-Turn)) { $why = 'another visible test runs' }
    if (-not $why) { Say "  screen $Screen free before $what $(Get-Date -Format 'HH:mm:ss')"; return }
    if ($why -ne $told) { Say "  waiting before ${what}: $why"; $told = $why }
    Start-Sleep -Milliseconds 700
  }
  Say "  STOPPED before ${what}: screen $Screen stayed busy"; exit 2
}
$place = @('--show', '--aside', '--x', "$($scr[0] + 200)", '--y', "$($scr[1] + 80)", '--w', '1000', '--h', '700')
function Run-One([string]$name, [string]$test, [string]$file, [string]$look, [string[]]$more, [string]$ops = '', [int]$timeout = 150, [string]$set = '') {
  for ($try = 1; $try -le 3; $try++) {
    Wait-Aside $name
    $l0 = Get-Load; [Load]::Start()
    & $runops -Ops $ops -Test $test -Out $name -File $file -Set "look=$look$set" -More ($place + $more + $(if ($extra) { $extra -split ' ' } else { @() })) -Timeout $timeout -ExePath $ExePath | ForEach-Object { if ($ops) { Say "  $_" } }
    $l1 = [Load]::Look(); Give-Turn; Say "  the PC's load: $l0 % before it, $l1 % during it"
    $log = Join-Path $T "results\ops\$name\$test.log"
    $l = @(Get-Content $log -ErrorAction Ignore | Select-String $(if ($ops) { 'ACTIVE window|expect FAILED' } else { "test ${test}: |window change|ACTIVE window" }) | ForEach-Object { $_.Line -replace '^.*?test [a-z]+: ', '' })
    if (-not ($l -match 'STOPPED:')) { break }
    Say "  $name was broken off ($(($l -match 'STOPPED:')[0])): again"
  }
  $l
}
foreach ($w in $want) {
  switch ($w) {
    # (29 Dec 2026: 12 starts, each with full screen right away; the first change of a start is now and then slow)
    'firstf' { foreach ($i in 1..12) { $f = @('two\smooth60.mp4', 'two\b_wide.png')[$i % 2]; [void](Run-One 'aside-firstf' 'ops' (Join-Path $T $f) @('Halo', 'Glass')[[int]($i / 2) % 2] @() 'vis-firstf' 40); Say "firstf $i ${f}:"; Get-Content (Join-Path $T 'results\ops\aside-firstf\ops.log') | Select-String '^marks:|^window change' | ForEach-Object { Say "    $_" } } }
    'shadow' { $l = Run-One 'aside-shadow' 'ops' (Join-Path $T 'two\tall.mp4') 'Glass' @('--seen') 'vis-shadow' 60; Get-Content (Join-Path $T 'results\ops\aside-shadow\ops.log') | Select-String 'shadow \[' | ForEach-Object { Say ($_.Line -replace ' awake=.*', '') } }
    'proof' {   # one short window: does it really leave the keyboard and the pointer alone?
      $l = Run-One 'aside-proof' 'pace' (Join-Path $T 'two\pace\p24.mp4') 'Halo' @('--on-screen', "$Screen", '--clips', 'p24.mp4', '--short')
      $l | ForEach-Object { Say "    $_" }
      if (-not ($l -match ' 0 times ours')) { Say 'the test window took the keyboard, or did not run: nothing more runs'; exit 4 }
    }
    { $_ -in 'full', 'glass' } {
      $look = if ($w -eq 'glass') { 'Glass' } else { 'Halo' }
      $name = "aside-full-$look$Tag"
      $fold = Join-Path $T "results\ops\$name-files"; New-Item -ItemType Directory -Force $fold | Out-Null
      Copy-Item (Join-Path $T 'two\tall.mp4'), (Join-Path $T 'two\b_wide.png') $fold -Force
      Get-ChildItem (Join-Path $T "results\ops\$name") -Filter 'wrong_*.png' -ErrorAction Ignore | Remove-Item   # (made by the last run)
      $l = Run-One $name 'fullflash' (Join-Path $fold 'tall.mp4') $look @('--on-screen', "$Screen", '--mini-too')
      $l | Where-Object { $_ -notmatch 'window change' } | Select-Object -Last 14 | ForEach-Object { Say "    $_" }
      $ms = @($l | ForEach-Object { if ($_ -match 'done after (\d+) ms') { [int]$Matches[1] } } | Sort-Object)
      if ($ms.Count) { Say "    a change took $($ms[[int]($ms.Count / 2)]) ms in the middle, $($ms[-1]) at most ($($ms.Count) changes)" }
    }
    'pace' { Run-One "aside-pace$Tag" 'pace' (Join-Path $T 'two\pace\p24.mp4') 'Halo' @('--on-screen', "$Screen") | ForEach-Object { Say "    $_" } }
    'ops' {
      foreach ($o in 'vis-sides', 'vis-info', 'vis-minibtn') {
        $f = if ($o -eq 'vis-info') { 'two\smooth60.mp4' } else { 'two\tall.mp4' }
        foreach ($look in 'Halo', 'Glass') {
          $l = Run-One "aside-$o-$look" 'ops' (Join-Path $T $f) $look @('--seen') $o 90 ';autoplay=1;loop=1'
          $l | ForEach-Object { Say "    $($_.Substring(0, [math]::Min(260, $_.Length)))" }
        }
      }
    }
  }
}
Say "aside batch done $(Get-Date -Format 'HH:mm')"
