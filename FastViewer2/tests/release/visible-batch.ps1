# The release round's real-screen batch (READINESS "Not covered", 19 Dec 2026; the user's go-ahead in the prompt).
# When it may run, and how it stops: the user's rule of 28 Dec 2026: "only till no mouse or keyboard input has been sent for
# over 30 seconds and no fastviewer windows have been playing a video if they are paused and im not doing anything you can run
# tests i like when the tests instantly stop when i touch my mouse". Both are the probe's work (tests\probe\src\guard.rs):
#   before a piece  `probe --free`: nothing touched for 31 s, no FastViewer (1.x or 2.0) playing, muted ones too, and no
#                   other program full screen. A paused video or a photo, full screen too, is no reason to wait.
#   during it       `probe --guard`: the first real move, click or key ends the test within a moment (ours are marked as sent by
#                   a program), lets go of what it held, closes its windows and puts the front window and the pointer back.
# Every piece runs in a PowerShell of its own (-Inner). One that was stopped counts as not run and is run again at the next
# free moment. -WaitMinutes 0 (the usual) = no limit. -MaxLoad 30: waits also until the processor is no busier than that
# (for smoothness: a video being rendered makes every program uneven).
#   .\tests\release\visible-batch.ps1 [-Only eye,corner,gpu,takeover,cold,wheel,words,feel,mini,full,pace,two,pull]   -> tests\results\release\visible\
#   -Only cmd -Cmd "bash visible-mini.sh pass"    any other visible test, under the same check and guard
param([string]$Only = '', [int]$WaitMinutes = 0, [string]$ExePath = '', [string]$Look = 'Halo', [string]$Strip = "FastViewer", [string]$Screens = "2,1", [string]$Kind = "photo", [string]$Pull = "none;slow;fast;quick;back;long;slow:f;slow:esc;across",
      [string]$Cmd = '', [string]$Name = 'visible', [int]$MaxLoad = 100, [switch]$Inner, [switch]$TestTheirs)
$Here = $PSScriptRoot; $T = Split-Path $Here -Parent
$out = Join-Path $T 'results\release\visible'; New-Item -ItemType Directory -Force $out | Out-Null
$sum = Join-Path $out "$Name.txt"
if (-not $Inner) { "visible batch $(Get-Date -Format 'yyyy-MM-dd HH:mm')" | Set-Content $sum }
# (Write-Host, not output: inside a function, output becomes part of its return value. On 19 Dec the "busy" lines
# made Wait-Free's answer a non-empty array, always true, and every run went ahead while the user was in a game.)
function Say([string]$s) { Write-Host $s; $s | Add-Content $sum }
. (Join-Path $Here 'common.ps1')
$want = if ($Only) { $Only -split ',' } else { @() }
function On([string]$n) { (-not $want.Count) -or ($want -contains $n) }
$guardExe = Join-Path $T 'probe\target\release\probe.exe'
if (-not (Test-Path $guardExe)) { Say 'visible batch: the probe (the screen check) is not built: nothing runs'; exit 3 }
if (-not $ExePath) { $ExePath = (Resolve-Path (Join-Path $T '..\app\target\release\FastViewer2.exe')).Path }
if (-not $Inner) {
  # one piece at a time, each until it has run
  $left = @(); foreach ($w in $(if ($want.Count) { $want } else { 'eye', 'corner', 'gpu', 'takeover', 'cold', 'wheel', 'words', 'feel', 'mini' })) { if ($w -in 'pull', 'full') { foreach ($n in ($Screens -split ',')) { $left += , @($w, $n) } } else { $left += , @($w, $Screens) } }
  $t0 = Get-Date; $bad = 0
  foreach ($c in $left) {
    for ($k = 0; ; $k++) {
      if ($WaitMinutes -and ((Get-Date) - $t0).TotalMinutes -ge $WaitMinutes) { Say "$($c[0]) (screen $($c[1])): NOT RUN: no free moment in $WaitMinutes minutes"; break }
      $n0 = @(Get-Content $sum).Count
      $a = @('-ExecutionPolicy', 'Bypass', '-File', "`"$PSCommandPath`"", '-Inner', '-Only', $c[0], '-Screens', "`"$($c[1])`"", '-ExePath', "`"$ExePath`"", '-Look', $Look, '-Strip', "`"$Strip`"", '-Kind', $Kind, '-Pull', "`"$Pull`"", '-Name', $Name, '-MaxLoad', "$MaxLoad")
      if ($Cmd) { $a += @('-Cmd', "`"$Cmd`"") }; if ($TestTheirs) { $a += '-TestTheirs' }
      if ($WaitMinutes) { $a += @('-WaitMinutes', "$([math]::Max(1, [int]($WaitMinutes - ((Get-Date) - $t0).TotalMinutes)))") }
      $p = Start-Process powershell.exe -WindowStyle Hidden -PassThru -ArgumentList $a; $null = $p.Handle; $p.WaitForExit(); Start-Sleep -Milliseconds 400
      $new = @(Get-Content $sum | Select-Object -Skip $n0)
      if ($p.ExitCode -eq 77) { Say "$($c[0]) (screen $($c[1])): stopped by the user, not run: again at the next free moment"; continue }
      if ($p.ExitCode -eq 2 -and $new -match 'STOPPED') { if (++$bad -lt 4) { Say "$($c[0]): something came over it, not run: again"; continue }; Say "$($c[0]): NOT RUN: something came over it four times" }
      elseif ($p.ExitCode) { Say "$($c[0]) (screen $($c[1])): NOT RUN: exit $($p.ExitCode)" }
      break
    }
  }
  Say "visible batch done $(Get-Date -Format 'HH:mm')"; exit 0
}
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class Scr {
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
  [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X, Y; }
  [StructLayout(LayoutKind.Sequential)] public struct LII { public uint cb; public uint t; }
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern bool GetLastInputInfo(ref LII l);
  [DllImport("user32.dll")] public static extern IntPtr WindowFromPoint(POINT p);
  [DllImport("user32.dll")] public static extern IntPtr GetAncestor(IntPtr h, uint f);
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int c);
  [DllImport("user32.dll")] public static extern void keybd_event(byte vk, byte scan, uint flags, UIntPtr extra);
  [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr hdc, uint flags);

  public static uint FrontPid() { uint p; GetWindowThreadProcessId(GetForegroundWindow(), out p); return p; }
  [DllImport("user32.dll")] public static extern bool GetCursorPos(out POINT p);
  public static string Cursor() { POINT p; GetCursorPos(out p); return p.X + "," + p.Y; }
  public static double Idle() { var l = new LII(); l.cb = 8; GetLastInputInfo(ref l); return ((uint)Environment.TickCount - l.t) / 1000.0; }
  public delegate bool MonProc(IntPtr m, IntPtr dc, ref RECT r, IntPtr l);
  [DllImport("user32.dll")] public static extern bool EnumDisplayMonitors(IntPtr dc, IntPtr clip, MonProc p, IntPtr l);
  [DllImport("user32.dll")] public static extern bool IsZoomed(IntPtr h);
  [DllImport("user32.dll")] public static extern int GetClassName(IntPtr h, System.Text.StringBuilder s, int n);
  // an app that fills a whole screen, on any of them (27 Dec: the user has two). Its process id, 0 = none.
  public static uint FullAnywhere() {
    uint found = 0;
    EnumDisplayMonitors(IntPtr.Zero, IntPtr.Zero, delegate(IntPtr m, IntPtr dc, ref RECT r, IntPtr l) {
      var p = new POINT(); p.X = (r.L + r.R) / 2; p.Y = (r.T + r.B) / 2;
      IntPtr h = GetAncestor(WindowFromPoint(p), 2); if (h == IntPtr.Zero || IsZoomed(h)) return true;
      var c = new System.Text.StringBuilder(64); GetClassName(h, c, 64); var n = c.ToString();
      if (n == "Progman" || n == "WorkerW") return true;
      RECT w; GetWindowRect(h, out w);
      if (w.L <= r.L && w.T <= r.T && w.R >= r.R && w.B >= r.B) GetWindowThreadProcessId(h, out found);
      return true;
    }, IntPtr.Zero);
    return found;
  }
  [DllImport("user32.dll")] static extern short GetAsyncKeyState(int k);
  // a key or mouse button is down, or was pressed since the last look
  public static bool Pressed() { bool b = false; for (int k = 1; k < 255; k++) if (GetAsyncKeyState(k) != 0) b = true; return b; }
  [ComImport, Guid("BCDE0395-E52F-467C-8E3D-C4579291692E")] class DevEnum { }
  [ComImport, Guid("A95664D2-9614-4F35-A746-DE8DB63617E6"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)] interface IDevEnum { [PreserveSig] int EnumAudioEndpoints(int f, int s, out IntPtr c); [PreserveSig] int GetDefaultAudioEndpoint(int f, int r, out IDev d); }
  [ComImport, Guid("D666063F-1587-4E43-81F1-B948E807363F"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)] interface IDev { [PreserveSig] int Activate(ref Guid i, int c, IntPtr p, [MarshalAs(UnmanagedType.IUnknown)] out object o); }
  [ComImport, Guid("C02216F6-8C67-4B5B-9D00-D008E73E0064"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)] interface IMeter { [PreserveSig] int GetPeakValue(out float f); }
  // how loud the speakers are now (0 = silent; no sound device = 0)
  public static float Sound() {
    float most = 0; var e = (IDevEnum)new DevEnum();
    foreach (int role in new[] { 0, 2 }) {
      IDev d; if (e.GetDefaultAudioEndpoint(0, role, out d) != 0) continue;
      var g = new Guid("C02216F6-8C67-4B5B-9D00-D008E73E0064"); object o; if (d.Activate(ref g, 23, IntPtr.Zero, out o) != 0) continue;
      float f; if (((IMeter)o).GetPeakValue(out f) == 0 && f > most) most = f;
    }
    return most;
  }
  public delegate bool WinProc(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] static extern bool EnumWindows(WinProc p, IntPtr l);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] static extern bool IsIconic(IntPtr h);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr h, System.Text.StringBuilder s, int n);
  // the titles of these programs' windows that are on the screen (not minimized), in full screen and as mini player too
  public static string[] Titles(uint[] pids) {
    var t = new System.Collections.Generic.List<string>();
    EnumWindows(delegate(IntPtr h, IntPtr l) {
      uint p; GetWindowThreadProcessId(h, out p); if (Array.IndexOf(pids, p) < 0 || !IsWindowVisible(h) || IsIconic(h)) return true;
      RECT r; GetWindowRect(h, out r); if (r.R - r.L < 100 || r.B - r.T < 60) return true;
      var s = new System.Text.StringBuilder(400); GetWindowText(h, s, 400); t.Add(s.ToString()); return true;
    }, IntPtr.Zero);
    return t.ToArray();
  }
  public static bool Ours(IntPtr h, int x, int y) { var p = new POINT(); p.X = x; p.Y = y; return GetAncestor(WindowFromPoint(p), 2) == h; }
}
'@ -ErrorAction Stop
# (no helper, no batch: on 19 Dec it didn't compile and the screen check silently checked nothing)
if (-not ('Scr' -as [type])) { Write-Host 'visible batch: the screen check could not be set up: nothing runs'; exit 3 }
# the test window's own content only (PW_RENDERFULLCONTENT), never the screen
function Save-Window([IntPtr]$h, [int]$w, [int]$ht, [string]$path) {
  $b = New-Object System.Drawing.Bitmap $w, $ht, ([System.Drawing.Imaging.PixelFormat]::Format24bppRgb)
  $g = [System.Drawing.Graphics]::FromImage($b); $dc = $g.GetHdc(); [void][Scr]::PrintWindow($h, $dc, 2); $g.ReleaseHdc($dc); $g.Dispose()
  $b.Save($path); $b.Dispose()
}
# What the screen itself shows of the test window (both kinds of picture without alpha: GDI+ takes the colour 13,11,12 for "nothing drawn" and made a see-through line of it, 22 Dec): only when
# nothing else is over any of it (a grid of points), so nothing of the user's is ever in the picture.
function Save-Screen([IntPtr]$h, $r, [string]$path) {
  $w = $r.R - $r.L; $ht = $r.B - $r.T
  foreach ($i in 1..19) { foreach ($k in 1..19) { if (-not [Scr]::Ours($h, $r.L + [int]($w * $i / 20), $r.T + [int]($ht * $k / 20))) { return $false } } }
  $b = New-Object System.Drawing.Bitmap $w, $ht, ([System.Drawing.Imaging.PixelFormat]::Format24bppRgb)
  $g = [System.Drawing.Graphics]::FromImage($b); $g.CopyFromScreen($r.L, $r.T, 0, 0, $b.Size); $g.Dispose()
  $b.Save($path); $b.Dispose(); $true
}
function Get-Front {
  # (an [int] passed as [ref] to the uint out parameter stayed 0: every app was reported as "Idle"; 19 Dec)
  $h = [Scr]::GetForegroundWindow(); $p = [Scr]::FrontPid()
  $name = (Get-Process -Id $p -ErrorAction SilentlyContinue).ProcessName
  $r = New-Object Scr+RECT; [void][Scr]::GetWindowRect($h, [ref]$r)
  $s = [System.Windows.Forms.Screen]::FromHandle($h).Bounds
  $full = ($r.L -le $s.Left -and $r.T -le $s.Top -and $r.R -ge $s.Right -and $r.B -ge $s.Bottom)
  # (also one on the other screen, whatever is in front)
  $o = [Scr]::FullAnywhere()
  if (-not $full -and $o) { $full = $true; $name = (Get-Process -Id $o -ErrorAction SilentlyContinue).ProcessName }
  [pscustomobject]@{ Name = $name; Full = $full }
}
# (the guard runs = nobody has touched anything since the check; it is gone = nothing of ours may go on)
$script:guard = $null
$script:lastCursor = $null
# the pointer isn't where the last step left it (3 pixels of a trembling mouse don't count)
# waits for our own test programs; the mouse moved = they are closed at once
function Watch-Ours($ps) {
  $t0 = Get-Date
  while (@($ps | Where-Object { -not $_.HasExited }).Count -and ((Get-Date) - $t0).TotalSeconds -lt 40) {
    if (Moved) { $ps | Where-Object { -not $_.HasExited } | ForEach-Object { Stop-Process -Id $_.Id -Force -ErrorAction Ignore }; return }
    Start-Sleep -Milliseconds 60
  }
}
function Moved { -not $script:guard -or $script:guard.HasExited }
# waits for a free moment, then starts the guard beside this piece. Later parts of it: the guard is still there = go on.
function Wait-Free([string]$what, [int]$Still = 31) {
  if ($script:guard) { if (Moved) { Say "  STOPPED before ${what}: the guard is gone"; exit 3 }; $script:lastCursor = [Scr]::Cursor(); return $true }
  while ($true) {
  $at = ''
  # (to a file, not a pipe: it may wait for hours, and each reason must be readable at once)
  $fo = Join-Path $out "free-$PID.txt"
  $f = Start-Process $guardExe -WindowStyle Hidden -PassThru -RedirectStandardOutput $fo -ArgumentList "--free --still $Still --minutes $WaitMinutes"; $null = $f.Handle
  $seen = 0
  while ($true) {
    $end = $f.HasExited; $l = @(Get-Content $fo -ErrorAction Ignore)
    while ($seen -lt $l.Count) { Say "  $(Get-Date -Format 'HH:mm:ss') before ${what}: $($l[$seen])"; if ($l[$seen] -match 'pointer (-?\d+,-?\d+)') { $at = $Matches[1] }; $seen++ }
    if ($end) { break }; Start-Sleep -Milliseconds 100
  }
  Remove-Item $fo -ErrorAction Ignore
  if ($f.ExitCode -ne 0 -or -not $at) { exit 4 }
  if (Take-Turn) {
    $load = Get-Load
    if ($load -le $MaxLoad) { break }
    Give-Turn; if (-not $script:toldLoad) { Say "  $(Get-Date -Format 'HH:mm:ss') before ${what}: waiting: the PC is busy ($load %)"; $script:toldLoad = $true }
    Start-Sleep 20; continue
  }
  Say "  $(Get-Date -Format 'HH:mm:ss') before ${what}: a test runs on the other screen"; [void](Take-Turn -1); Give-Turn
  }
  Say "  the PC's load before it, without the test: $load %"
  $rd = Join-Path $out "guard-$PID.txt"; Remove-Item $rd -ErrorAction Ignore
  $script:guard = Start-Process $guardExe -WindowStyle Hidden -PassThru -ArgumentList "--guard --batch $PID --say `"$sum`" --ready `"$rd`" --at $at --exe `"$ExePath`" $(if ($TestTheirs) { '--test-theirs' })"
  $t0 = Get-Date; while (-not (Test-Path $rd)) { if ($script:guard.HasExited -or ((Get-Date) - $t0).TotalSeconds -gt 5) { Say '  the guard did not start: nothing runs'; exit 3 }; Start-Sleep -Milliseconds 20 }
  Remove-Item $rd -ErrorAction Ignore; $script:lastCursor = [Scr]::Cursor()
  [Load]::Start(); $true
}
$runops = Join-Path $T 'ops\run-ops.ps1'

# 0. -Only check: the check and the guard alone, for 6 s (shows nothing). -Only cmd: another visible test
if ($want -contains 'check') { [void](Wait-Free 'check'); Start-Sleep 6; Say 'check: ran to its end' }
if ($want -contains 'cmd') { [void](Wait-Free $Cmd); & cmd.exe /c $Cmd 2>&1 | ForEach-Object { Say "    $_" } }

# 1. S16: the eyedropper's mouse hook goes when the window closes during a pick (and the control keeps it)
if (On 'eye') {
  foreach ($c in @(@('vis-eyeclose', '--show', $true), @('vis-eyeclose-old', '--show --eye-hook-old', $false))) {
    if (-not (Wait-Free $c[0])) { continue }
    & (Join-Path $T 'run3.ps1') -Test eyeclose -Out $c[0] -Extra $c[1] -Timeout 60 | Out-Null
    $log = Join-Path $T "results\3\$($c[0])\eyeclose.log"
    $let = [bool](Select-String -Path $log -Pattern 'hook let go' -Quiet)
    $waited = [bool](Select-String -Path $log -Pattern 'waiting=true' -Quiet)
    $ok = $waited -and ($let -eq $c[2])
    Say "$($c[0]): $(if ($ok) { 'ok' } else { 'FAILED' }) (the eyedropper waited: $waited, hook let go: $let; expected $($c[2]))"
  }
}

# 2. Liquid Glass: the corners right after minimize -> restore (plans 4 Dec: a band for about 1 s, fixed 5 Dec, to check)
if ((On 'corner') -and (Wait-Free 'corner')) {
  $p = & $runops -Ops 'vis-corner' -Out 'vis-corner' -Set 'look=Glass;pinned=1' -More @('--show') -NoWait -Timeout 40
  Start-Sleep 3
  $proc = Get-Process -Id $p.Id -ErrorAction SilentlyContinue
  if (-not $proc) { Say 'corner: FAILED (no test window)' } else {
    $h = $proc.MainWindowHandle
    # (minimized and restored without taking the keyboard: SW_SHOWMINNOACTIVE, then SW_SHOWNOACTIVATE)
    [void][Scr]::ShowWindow($h, 7); Start-Sleep -Milliseconds 900; [void][Scr]::ShowWindow($h, 4)
    $t0 = [Diagnostics.Stopwatch]::StartNew(); $shots = 0
    foreach ($ms in 60, 200, 400, 700, 1100, 1600, 2500) {
      while ($t0.ElapsedMilliseconds -lt $ms) { Start-Sleep -Milliseconds 5 }
      $r = New-Object Scr+RECT; [void][Scr]::GetWindowRect($h, [ref]$r)
      Save-Window $h ($r.R - $r.L) ($r.B - $r.T) (Join-Path $out ("corner-{0:D4}ms.png" -f $ms)); $shots++
    }
    Say "corner: $shots pictures after the restore in $out (corner-*.png): to look at"
    $proc.WaitForExit(30000) | Out-Null
  }
}

# 3. B3: a real graphics driver reset (Windows' own Win+Ctrl+Shift+B) while a video plays: it must play on
if ((On 'gpu') -and (Wait-Free 'gpu')) {
  & $runops -Ops 'vis-gpu' -Out 'vis-gpu' -File (Join-Path $T 'mixed\b_video_wide_16x9.mp4') -Set 'pinned=1' -More @('--show') -NoWait -Timeout 60 | Out-Null
  Start-Sleep 4
  if (Wait-Free 'gpu reset keys' 0) {
    foreach ($k in 0x5B, 0x11, 0x10, 0x42) { [Scr]::keybd_event($k, 0, 0, [UIntPtr]::Zero) }
    foreach ($k in 0x42, 0x10, 0x11, 0x5B) { [Scr]::keybd_event($k, 0, 2, [UIntPtr]::Zero) }
    Say '  Win+Ctrl+Shift+B sent (Windows resets the graphics driver: the screen blinks once)'
  }
  Start-Sleep 14
  $log = Join-Path $T 'results\ops\vis-gpu\ops.log'
  $exp = @(Select-String -Path $log -Pattern 'expect (ok|FAILED)' | ForEach-Object { if ($_.Line -match 'expect (ok|FAILED) : (\S+)') { "$($Matches[2]) $($Matches[1])" } })
  $gpu = (Select-String -Path $log -Pattern 'gpu=(\S+)' | Select-Object -Last 1).Matches.Groups[1].Value
  $lost = @(Select-String -Path $log -Pattern 'device (lost|removed)|recover' | Select-Object -First 3 | ForEach-Object { $_.Line.Substring(0, [math]::Min(140, $_.Line.Length)) })
  Say "gpu: checks: $($exp -join ', '); gpu=$gpu (recoveries/state); log: $($lost -join ' || ')"
}

# 4. B6: the beta take-over on the real screen (fake local releases only), the with-1.x case
if ((On 'takeover') -and (Wait-Free 'takeover')) {
  $env:FV_SHOW = '1'; $env:FV_ONLY = 'with1x'
  # (final check: the published beta.4 and the real 2.0.0 build, when the build is 2.0.0)
  $F2 = Split-Path $T -Parent
  if ((Get-Item "$F2\app\target\release\FastViewer2.exe").VersionInfo.ProductVersion -eq '2.0.0') { $env:FV_BETA_EXE = "$F2\releases\2.0.0-beta.4\FastViewer2.exe"; $env:FV_FINAL_EXE = "$F2\app\target\release\FastViewer2.exe" }
  & py -I (Join-Path $Here 'takeover.py') | ForEach-Object { Say "takeover: $_" }
  Remove-Item Env:FV_SHOW, Env:FV_ONLY, Env:FV_BETA_EXE, Env:FV_FINAL_EXE -ErrorAction SilentlyContinue
}

# 5. (final check, 20 Dec) start-up on the real screen: 2.0.0, the published beta.4 and 1.32.1, 5 rounds in turn on
#    the same photo (probe --cold: time to a visible window and to the photo's centre colour on screen). 1.32.1 is a
#    copy from its zip in a scratch folder, started with scratch --settings etc. (= a silent test run of 1.x).
if (On 'cold') {
  $F = Split-Path $T -Parent
  $probe = Join-Path $T 'probe\target\release\probe.exe'
  $cold = Join-Path $out 'cold'; New-Item -ItemType Directory -Force $cold | Out-Null
  Copy-Item (Join-Path $T 'cold\photo.jpg') $cold -Force
  $photo = Join-Path $cold 'photo.jpg'
  $v1 = Join-Path $cold 'v1321'; New-Item -ItemType Directory -Force $v1 | Out-Null
  Add-Type -AssemblyName System.IO.Compression.FileSystem
  $z = [IO.Compression.ZipFile]::OpenRead((Join-Path (Split-Path $F -Parent) 'FastViewer-1.32.1.zip'))
  try { [IO.Compression.ZipFileExtensions]::ExtractToFile(($z.Entries | Where-Object Name -eq 'FastViewer.exe' | Select-Object -First 1), (Join-Path $v1 'FastViewer.exe'), $true) } finally { $z.Dispose() }
  [IO.File]::WriteAllText((Join-Path $cold 'fv2.ini'), "look2=Halo`r`n")
  $b4 = Join-Path $cold 'FastViewer2-beta4.exe'; Copy-Item (Join-Path $F 'releases\2.0.0-beta.4\FastViewer2.exe') $b4 -Force
  $two = @('--new-process', '--no-background', '--settings', (Join-Path $cold 'fv2.ini'), '--x', '360', '--y', '160', '--w', '1200', '--h', '760', $photo)
  $one = @('--settings', (Join-Path $cold 's.ini'), '--positions', (Join-Path $cold 'pos.txt'), '--recent', (Join-Path $cold 'recent.txt'), '--rotations', (Join-Path $cold 'rot.txt'), '--tracks', (Join-Path $cold 'tracks.txt'), $photo)
  foreach ($i in 1..5) {
    foreach ($c in @(@('2.0.0', (Join-Path $F 'app\target\release\FastViewer2.exe'), $two), @('beta.4', $b4, $two), @('1.32.1', (Join-Path $v1 'FastViewer.exe'), $one))) {
      if (-not (Wait-Free "cold $($c[0]) $i" 20)) { continue }
      $r = & $probe --cold $c[1] --front --args @($c[2]) 2>&1 | Out-String
      Say "cold $($c[0]) round ${i}: $($r.Trim() -replace '\s+', ' ')"
      Start-Sleep -Milliseconds 1200
    }
  }
}

# 6. (final check) the real mouse wheel over the window and the mini player (tests\visible-wheel.sh: not one turn may
#    reach what lies behind; the pointer is moved)
if ((On 'wheel') -and (Wait-Free 'wheel')) {
  $bash = 'C:\Program Files\Git\bin\bash.exe'
  & $bash (Join-Path $T 'visible-wheel.sh') 2>&1 | ForEach-Object { Say "wheel: $_" }
}
# 7. (beta.5, 22 Dec) the clickable words with the real mouse, in the user's own look and in Ink: pointing pauses, a
#    click opens the card, Save saves, moving away closes the card and plays on. Pictures: words-<look>-*.png.
if (On 'words') {
  $probe = Join-Path $T 'probe\target\release\probe.exe'
  # (stopped because the user came back: that look again at the next free moment, 5 times at most)
  $todo = [Collections.Generic.List[string]]@('Custom', 'Ink'); $tries = 0
  while ($todo.Count -and $tries -lt 10) {
    $look = $todo[0]; $todo.RemoveAt(0); $tries++
    if (-not (Wait-Free "words $look")) { continue }
    $w = Start-Process pwsh -ArgumentList '-NoProfile', '-File', "`"$T\words.ps1`"", '-Real', '-Name', "real_$look", '-Set', "`"look=$look;autoplay=1;pinned=1`"" -WindowStyle Hidden -PassThru
    $proc = $null; $t0 = Get-Date
    while (-not $proc -and ((Get-Date) - $t0).TotalSeconds -lt 25) {
      Start-Sleep -Milliseconds 200
      $c = Get-CimInstance Win32_Process -Filter "Name='FastViewer2.exe'" | Where-Object { $_.CommandLine -match "wordsreal.real_$look" } | Select-Object -First 1
      if ($c) { $proc = Get-Process -Id $c.ProcessId -ErrorAction SilentlyContinue }
    }
    if (-not $proc) { Say "words ${look}: FAILED (no test window)"; continue }
    # (the second subtitle line shows from 5 s to 19.5 s)
    Start-Sleep -Milliseconds 7000
    $steps = @(@('point', 'at:0.3,0.4;glide:0.615,0.686,400;wait:900'), @('card', 'down;wait:60;up;wait:1300'),
      @('saved', 'glide:0.727,0.059,500;wait:300;down;wait:60;up;wait:900'), @('left', 'glide:0.2,0.4,400;wait:1300'))
    $log = Join-Path $T "results\3\wordsreal\real_$look\watch.log"
    $ran = $true; $n = @{}
    foreach ($s in $steps) {
      $f = Get-Front
      if ($f.Full -and $f.Name -notmatch '^(explorer|FastViewer2)$') { Say "words ${look}: stopped before '$($s[0])': '$($f.Name)' is full screen"; $ran = $false; break }
      # (the pointer isn't where the last step left it: the user is back)
      if (Moved) { Say "words ${look}: stopped before '$($s[0])': the mouse was moved"; $ran = $false; break }
      $said = @(& $probe --script $s[1] --pid $proc.Id --front 2>&1); $said | ForEach-Object { Say "    $_" }
      $script:lastCursor = [Scr]::Cursor()
      # (behind another window: no press is sent there, and the rest would test nothing)
      if ($said -match 'ours=false|REFUSED') { Say "words ${look}: stopped at '$($s[0])': another window is over the test window"; $ran = $false; break }
      $h = $proc.MainWindowHandle; if ($h -eq [IntPtr]::Zero) { $proc.Refresh(); $h = $proc.MainWindowHandle }
      $r = New-Object Scr+RECT; [void][Scr]::GetWindowRect($h, [ref]$r)
      if ($r.R -gt $r.L) { Save-Window $h ($r.R - $r.L) ($r.B - $r.T) (Join-Path $out "words-$look-$($s[0]).png") }
      if ($r.R -gt $r.L -and -not (Save-Screen $h $r (Join-Path $out "words-$look-$($s[0])-screen.png"))) { Say "words ${look}: no screen picture of '$($s[0])' (something is over the window)" }
      $txt = @(Get-Content $log -ErrorAction SilentlyContinue)
      $n[$s[0]] = [pscustomobject]@{ playing = ($txt | Select-String 'playing (true|false)' | Select-Object -Last 1).Matches.Groups[1].Value; card = @($txt -match 'word card:').Count; saved = @($txt -match 'my words: saved one').Count }
    }
    if ($ran) {
      $ok = $n.point.playing -eq 'false' -and $n.card.card -ge 1 -and $n.saved.saved -eq 1 -and $n.saved.playing -eq 'false' -and $n.left.playing -eq 'true'
      Say "words ${look}: $(if ($ok) { 'ok' } else { 'FAILED' }) (pointing: playing $($n.point.playing); click: $($n.card.card) card; Save: $($n.saved.saved) saved, playing $($n.saved.playing); away: playing $($n.left.playing))"
    }
    if (-not $ran) { $todo.Add($look) }
    if (-not $w.WaitForExit(40000)) { Say "words ${look}: the test window didn't close by itself" }
  }
}
# 8. (beta.6, 24 Dec) the feel things with the real mouse: the window dragged by the picture while the video plays (Windows'
#    own move loop, which no hidden test goes through), the Info pane moved, then thrown out to the right.
if (On 'feel') {
  $probe = Join-Path $T 'probe\target\release\probe.exe'
  foreach ($look in 'Custom', 'Halo') {
    if (-not (Wait-Free "feel $look")) { continue }
    $p = & $runops -Ops 'vis-feel' -Out "vis-feel-$look" -File (Join-Path $T 'subs\a_clip.mp4') -Set "look=$look;autoplay=1;pinned=1" -More @('--show', '--real-pointer') -NoWait -Timeout 60
    $log = Join-Path $T "results\ops\vis-feel-$look\ops.log"
    # waits until the test window has written so many checks; the last one's line
    function Wait-Checks([int]$n) { $t0 = Get-Date; while (((Get-Date) - $t0).TotalSeconds -lt 25) { $e = @(Get-Content $log -ErrorAction Ignore | Select-String "expect (ok|FAILED)"); if ($e.Count -ge $n) { return $e[$n - 1].Line }; Start-Sleep -Milliseconds 60 }; '' }
    function Send-Mouse([string]$script) {
      if (Moved) { Say "feel ${look}: stopped: the mouse was moved"; return $false }
      $said = @(& $probe --script $script --pid $p.Id --front 2>&1); $said | ForEach-Object { Say "    $_" }
      $script:lastCursor = [Scr]::Cursor()
      if ($said -match 'ours=false|REFUSED') { Say "feel ${look}: stopped: another window is over the test window"; return $false }
      $true
    }
    if (-not (Wait-Checks 1)) { Say "feel ${look}: FAILED (no test window)"; continue }
    $proc = Get-Process -Id $p.Id; $h = $proc.MainWindowHandle; $a = New-Object Scr+RECT; [void][Scr]::GetWindowRect($h, [ref]$a)
    $ran = Send-Mouse 'at:0.45,0.4;wait:200;down;glide:0.52,0.47,500;wait:100;up;wait:100'
    $b = New-Object Scr+RECT; [void][Scr]::GetWindowRect($h, [ref]$b)
    $went = "$($b.L - $a.L),$($b.T - $a.T)"
    if ($ran) {
      $l = Wait-Checks 4; $m = [regex]::Match($l, 'infoat=(-?\d+),(-?\d+)')
      $sc = ([regex]::Match($l, '\bscale=([\d.]+)').Groups[1].Value -as [double]); if (-not $sc) { $sc = 1 }
      $W = $b.R - $b.L; $Ht = $b.B - $b.T
      if ($m.Success) {
        $gx = ([int]$m.Groups[1].Value + 150) * $sc / $W; $gy = ([int]$m.Groups[2].Value + 14) * $sc / $Ht
        $f = { param($v) $v.ToString('0.0000', [cultureinfo]::InvariantCulture) }
        $px = $sc / $W   # (one DIP as a share of the window)
        $ran = Send-Mouse "at:$(& $f ($gx - 100 * $px)),$(& $f $gy);wait:150;down;glide:$(& $f $gx),$(& $f ($gy + 0.1)),70;up;wait:200"
        if ($ran -and (Wait-Checks 6)) { $ran = Send-Mouse "at:$(& $f ($gx - 100 * $px)),$(& $f $gy);wait:150;down;glide:$(& $f ($gx + 90 * $px)),$(& $f ($gy + 0.05)),700;wait:200;up;wait:200" }
      } else { Say "feel ${look}: no Info pane found in the log"; $ran = $false }
    }
    if (-not $proc.WaitForExit(30000)) { Say "feel ${look}: the test window didn't close by itself" }
    $e = @(Select-String -Path $log -Pattern 'expect (ok|FAILED) : (\S+)' | ForEach-Object { "$($_.Matches.Groups[2].Value) $($_.Matches.Groups[1].Value)" })
    if ($ran) { Say "feel ${look}: $(if ($e.Count -ge 7 -and -not ($e -match 'FAILED') -and $went -ne '0,0') { 'ok' } else { 'FAILED' }) (window went $went; $($e -join ', '))" }
  }
}
# 9. (beta.7, 24 Dec) the picture above the time bar with the real pointer on it, then the mini player flicked with
#    the real mouse (Windows' own move loop): it stays exactly where it was let go (the throw was taken out, 25 Dec).
if (On 'mini') {
  $probe = Join-Path $T 'probe\target\release\probe.exe'
  foreach ($look in 'Custom', 'Halo') {
    if (-not (Wait-Free "mini $look")) { continue }
    $p = & $runops -Ops 'vis-mini' -Out "vis-mini-$look" -File (Join-Path $T 'inside\chapters.mp4') -Set "look=$look;autoplay=1;pinned=1" -More @('--show', '--real-pointer') -NoWait -Timeout 60
    $log = Join-Path $T "results\ops\vis-mini-$look\ops.log"
    function Wait-Log([string]$what, [int]$n) { $t0 = Get-Date; while (((Get-Date) - $t0).TotalSeconds -lt 25) { $e = @(Get-Content $log -ErrorAction Ignore | Select-String $what); if ($e.Count -ge $n) { return $e[$n - 1].Line }; Start-Sleep -Milliseconds 80 }; return $null }
    function Send-Mouse([string]$script) {
      if (Moved) { Say "mini ${look}: stopped: the mouse was moved"; return $false }
      $said = @(& $probe --script $script --pid $p.Id --front 2>&1); $said | ForEach-Object { Say "    $_" }
      $script:lastCursor = [Scr]::Cursor()
      if ($said -match 'ours=false|REFUSED') { Say "mini ${look}: stopped: another window is over the test window"; return $false }
      $true
    }
    $f = { param($v) $v.ToString('0.0000', [cultureinfo]::InvariantCulture) }
    $l = Wait-Log 'point at \d' 1
    if (-not $l) { Say "mini ${look}: FAILED (no test window)"; continue }
    $proc = Get-Process -Id $p.Id; $h = $proc.MainWindowHandle; $a = New-Object Scr+RECT; [void][Scr]::GetWindowRect($h, [ref]$a)
    $m = [regex]::Match($l, 'point at (\d+),(\d+)')
    $x = [int]$m.Groups[1].Value / ($a.R - $a.L); $y = [int]$m.Groups[2].Value / ($a.B - $a.T)
    $ran = Send-Mouse "at:$(& $f ($x - 0.05)),$(& $f $y);wait:60;glide:$(& $f $x),$(& $f $y),200;wait:100"
    # where the mini player's picture is, in its square window
    function Mini-Mid {
      # (29 Dec: from the app's own log, in real pixels: this PowerShell may count in scaled ones)
      $l = @(Get-Content $log | Select-String ' wrect=\d.* pic=\d' | Select-Object -Last 1)[0].Line
      $w = @([regex]::Match($l, ' wrect=(-?\d+),(-?\d+),(\d+),(\d+)').Groups[1..4].Value | ForEach-Object { [double]$_ })
      $c = @([regex]::Match($l, ' pic=(-?\d+),(-?\d+),(\d+),(\d+)').Groups[1..4].Value | ForEach-Object { [double]$_ })
      # (beside the round Pause button in the middle: a press on that is the button's)
      return @((($c[0] + $c[2] / 2 - $w[0]) / $w[2] - 0.23), (($c[1] + $c[3] / 2 - $w[1]) / $w[3] + 0.08))
    }
    $still = $false; $way = ''
    if ($ran -and (Wait-Log 'expect (ok|FAILED)' 2)) {
      $c = Mini-Mid; $q = New-Object Scr+RECT; [void][Scr]::GetWindowRect($h, [ref]$q)
      $ran = Send-Mouse "at:$(& $f $c[0]),$(& $f $c[1]);wait:150;down;glide:$(& $f ($c[0] - 0.4)),$(& $f ($c[1] - 0.4)),150;up;wait:100"
      # (the picture's own place, from the log: its square window may seat itself around it again)
      if ($ran -and (Wait-Log 'expect (ok|FAILED)' 4)) {
        $pl = @(Get-Content $log | Select-String 'expect (ok|FAILED) : mini' | ForEach-Object { , @([regex]::Match($_.Line, ' edges=(-?\d+),(-?\d+)').Groups[1, 2].Value | ForEach-Object { [int]$_ }) })
        $sq = @([regex]::Match(@(Get-Content $log | Select-String " wrect=\d.* pic=\d" | Select-Object -Last 1)[0].Line, " wrect=-?\d+,-?\d+,(\d+),(\d+)").Groups[1..2].Value | ForEach-Object { [double]$_ }); $hx = [int](-0.4 * $sq[0]); $hy = [int](-0.4 * $sq[1])
        $mx = $pl[1][0] - $pl[0][0]; $my = $pl[1][1] - $pl[0][1]; $lx = $pl[2][0] - $pl[1][0]; $ly = $pl[2][1] - $pl[1][1]
        $way = "the hand went $hx,$hy, the picture $mx,$my, and after that $lx,$ly"
        # (the first mouse step only tells a drag from a click, about 11 in a flick this fast, as in beta.6: never past the hand)
        $still = $lx -eq 0 -and $ly -eq 0 -and ($mx - $hx) -ge -1 -and ($mx - $hx) -le 16 -and ($my - $hy) -ge -1 -and ($my - $hy) -le 16
      }
    }
    if (-not $proc.WaitForExit(30000)) { Say "mini ${look}: the test window didn't close by itself" }
    $e = @(Select-String -Path $log -Pattern 'expect (ok|FAILED) : (\S+)' | ForEach-Object { "$($_.Matches.Groups[2].Value) $($_.Matches.Groups[1].Value)" })
    if ($ran) { Say "mini ${look}: $(if ($still -and $e.Count -ge 4 -and -not ($e -match 'FAILED')) { 'ok' } else { 'FAILED' }) ($($e -join ', ')); $way" }
  }
}
# 10. (27 Dec) full screen (and the mini player) recorded frame by frame on each screen: no wrong frame. `full-old`: the
#    build of 25 Dec's way (`--full-old`), which must show wrong frames (the recorder is worth something).
if ($want -contains 'full1' -or $want -contains 'full' -or $want -contains 'fullold') {
  $runs = @(); if ($want -contains 'fullold') { $runs += , @('old', 1); $runs += , @('old', 2) }; if ($want -contains 'full') { foreach ($n in ($Screens -split ',')) { $runs += , @('new', [int]$n) } }; if ($want -contains 'full1') { $runs += , @('new', 1) }
  foreach ($r in $runs) {
    $name = "vis-full-$($r[0])-$($r[1])-$Look"
    if (-not (Wait-Free $name)) { continue }
    $fold = Join-Path $T "results\ops\$name-files"; New-Item -ItemType Directory -Force $fold | Out-Null
    Copy-Item (Join-Path $T 'two\tall.mp4'), (Join-Path $T 'two\b_wide.png') $fold -Force
    $more = @('--show', '--front', '--on-screen', "$($r[1])"); $more += if ($r[0] -eq 'old') { '--full-old' } else { '--mini-too' }
    Get-ChildItem (Join-Path $T "results\ops\$name") -Filter 'wrong_*.png' -ErrorAction Ignore | Remove-Item   # (made by the last run)
    & $runops -Test fullflash -Out $name -File (Join-Path $fold 'tall.mp4') -Set "look=$Look" -More $more -Timeout 120 -ExePath $ExePath | Out-Null
    $l = @(Get-Content (Join-Path $T "results\ops\$name\fullflash.log") | Select-String 'test fullflash:|window change' | ForEach-Object { $_.Line -replace '^.*?test fullflash: ', '' })
    $l | Where-Object { $_ -notmatch 'window change' } | Select-Object -Last 14 | ForEach-Object { Say "    $_" }
    if ($l -match 'STOPPED:') { Say '  the user is back, or something popped up: the batch stops'; exit 2 }
    $ms = @($l | ForEach-Object { if ($_ -match 'done after (\d+) ms') { [int]$Matches[1] } } | Sort-Object)
    if ($ms.Count) { Say "    a change took $($ms[[int]($ms.Count / 2)]) ms in the middle, $($ms[-1]) at most ($($ms.Count) changes)" }
  }
}
# 12. (27 Dec) the main screen fed at its own rate (240 Hz): the window comes from the second screen (144 Hz)
if (($want -contains 'pace') -and (Wait-Free 'pace')) {
  & $runops -Test pace -Out 'vis-pace' -File (Join-Path $T 'two\pace\p24.mp4') -Set "look=$Look" -More @('--show', '--front', '--on-screen', '1', '--x', '2760', '--y', '300', '--w', '1000', '--h', '700') -Timeout 120 -ExePath $ExePath | Out-Null
  $l = @(Get-Content (Join-Path $T 'results\ops\vis-pace\pace.log') | Select-String 'test pace:' | ForEach-Object { $_.Line -replace '^.*?test pace: ', '' })
  $l | Where-Object { $_ -notmatch '^ready' } | ForEach-Object { Say "    $_" }
  if ($l -match 'STOPPED:') { Say '  the user is back, or something popped up: the batch stops'; exit 2 }
}
# 13. (27 Dec) full screen on the second screen, then another window, on the main one, becomes the active one: the taskbar stays away
if (($want -contains 'strip') -and (Wait-Free 'strip')) {
  $f = Join-Path $T 'two\b_wide.png'; $w = Join-Path $T 'two\taskbar-watch.ps1'
  # (a plain full-screen window for comparison: what Windows does by itself)
  foreach ($k in ($Strip -split ',')) {
  # (before every part, not only the first: on 27 Dec the user came back during it and lost the keyboard to it three times)
  if ($k -ne ($Strip -split ',')[0]) { if (Moved) { Say '  strip: stopped: the mouse was moved'; break }; if (-not (Wait-Free "strip $k")) { break } }
  $wo = Join-Path $T "results\taskbar-$k.txt"
  Start-Process powershell.exe -WindowStyle Hidden -ArgumentList "-ExecutionPolicy Bypass -File `"$w`" -Out `"$wo`" -Seconds 22"
  $b = & $runops -Ops 'vis-other' -Out 'vis-other' -File $f -Set "look=$Look" -More @('--show', '--front', '--x', '500', '--y', '300', '--w', '900', '--h', '600') -NoWait -ExePath $ExePath
  Start-Sleep -Milliseconds 900
  if ($k -eq 'reference') {
    $a = Start-Process powershell.exe -WindowStyle Hidden -PassThru -ArgumentList "-ExecutionPolicy Bypass -File `"$w`" -Reference -Seconds 16"
    Watch-Ours @($a, $b)
    Start-Sleep 2; Say '    a plain full-screen window:'; Get-Content $wo | ForEach-Object { Say "      $_" }
    continue
  }
  $a = & $runops -Ops 'vis-strip' -Out 'vis-strip' -File $f -Set "look=$Look" -More @('--show', '--front', '--x', '2760', '--y', '300', '--w', '900', '--h', '600', $(if ($k -eq 'old') { '--taskbar-old' } else { '--front' })) -NoWait -ExePath $ExePath
  $log = Join-Path $T 'results\ops\vis-strip\ops.log'
  Watch-Ours @($a, $b)
  Get-Content $log | Select-String 'strip|expect FAILED|front:' | ForEach-Object { Say ('    ' + ($_.Line -replace ' awake=.*', '')) }
  Start-Sleep 2; Say "    ${k}:"; Get-Content $wo | ForEach-Object { Say "      $_" }
  }
}
# 11. (27 Dec) two screens with the real mouse: the window and the mini player dragged to the second one and back
if (($want -contains 'two') -and (Wait-Free 'two')) {
  $probe = Join-Path $T 'probe\target\release\probe.exe'
  $p = & $runops -Ops 'vis-two' -Out 'vis-two' -File (Join-Path $T 'two\smooth60.mp4') -Set "look=$Look;autoplay=1;loop=1" -More @('--show', '--front', '--real-pointer', '--w', '1100', '--h', '640', '--x', '500', '--y', '300') -NoWait -ExePath $ExePath
  $log = Join-Path $T 'results\ops\vis-two\ops.log'
  function Wait-N([int]$n) { $t0 = Get-Date; while (((Get-Date) - $t0).TotalSeconds -lt 30) { $e = @(Get-Content $log -ErrorAction Ignore | Select-String 'expect (ok|FAILED)'); if ($e.Count -ge $n) { return $e[$n - 1].Line }; Start-Sleep -Milliseconds 60 }; '' }
  # the picture is taken a little beside its middle and goes to a point of the desktop (true pixels, from the log)
  function Drag([string]$line, [int]$x, [int]$y) {
    if (Moved) { Say 'two: stopped: the mouse was moved'; return $false }
    $f = { param($v) $v.ToString('0.0000', [cultureinfo]::InvariantCulture) }
    $q = [regex]::Match($line, 'wrect=(-?\d+),(-?\d+),(\d+),(\d+) pic=(-?\d+),(-?\d+),(\d+),(\d+)').Groups[1..8].Value | ForEach-Object { [int]$_ }
    $gx = $q[4] + $q[6] * 0.3; $gy = $q[5] + $q[7] * 0.4
    $s = "at:$(& $f (($gx - $q[0]) / $q[2])),$(& $f (($gy - $q[1]) / $q[3]));wait:200;down;glide:$(& $f (($x - $q[0]) / $q[2])),$(& $f (($y - $q[1]) / $q[3])),1500;wait:200;up;wait:100"
    $said = @(& $probe --script $s --pid $p.Id --front 2>&1); $said | ForEach-Object { Say "    $_" }
    $script:lastCursor = [Scr]::Cursor()
    -not ($said -match 'ours=false|REFUSED')
  }
  $l = Wait-N 2; $ran = $l -and (Drag $l 3300 600)
  if ($ran) { $l = Wait-N 9; $ran = $l -and (Drag $l 1400 600) }
  if ($ran) { $l = Wait-N 13; $ran = $l -and (Drag $l 900 600) }
  if (-not $p.WaitForExit(60000)) { Say 'two: the test window did not close by itself' }
  Get-Content $log | Select-String 'expect FAILED|vcount (one|two)' | ForEach-Object { Say ('    ' + $_.Line.Substring(0, [math]::Min(170, $_.Line.Length))) }
  $e = @(Select-String -Path $log -Pattern 'expect (ok|FAILED)'); $bad = @($e | Where-Object { $_.Line -match 'expect FAILED' }).Count
  Say "two: $(if ($ran -and $e.Count -ge 16 -and -not $bad) { 'ok' } else { 'FAILED' }) ($($e.Count) checks, $bad failed)"
}
# 14. (28 Dec) the window pulled out of full screen by its top bar with the real mouse, and the taskbar meanwhile (probe\src\pull.rs).
#   -Screens 2,1  -File photo|playing|paused  -Pull "slow;fast;long;..."  ; every screen waits until the PC is free again
if ($want -contains 'pull') {
  $probe = Join-Path $T 'probe\target\release\probe.exe'
  foreach ($n in ($Screens -split ',')) {
    if (-not (Wait-Free "pull on screen $n")) { continue }
    $f = if ($Kind -eq 'photo') { 'two\b_wide.png' } else { 'two\smooth60.mp4' }
    $x = if ($n -eq '2') { @('--x', '2860', '--y', '400') } else { @('--x', '700', '--y', '400') }
    $p = & $runops -Ops 'vis-pull' -Out 'vis-pull' -File (Join-Path $T $f) -Set "look=$Look;autoplay=$([int]($Kind -eq 'playing'));loop=1" -More (@('--show', '--front', '--real-pointer', '--w', '1100', '--h', '640') + $x) -NoWait -ExePath $ExePath
    Start-Sleep -Milliseconds 1500
    if (Moved) { Stop-Process -Id $p.Id -Force -ErrorAction Ignore; Say "pull: STOPPED: the mouse was moved"; exit 2 }
    $said = @(& $probe --pull $Pull --pid $p.Id --screen $n 2>&1)
    $script:lastCursor = [Scr]::Cursor()
    Say "  pull $Kind $Look screen ${n}:"; $said | ForEach-Object { Say "    $_" }
    if (-not $p.WaitForExit(5000)) { Stop-Process -Id $p.Id -Force -ErrorAction Ignore }
    Copy-Item (Join-Path $T 'results\ops\vis-pull\ops.log') (Join-Path $out "$Name-screen$n.log") -ErrorAction Ignore
    if ($said -match 'STOPPED') { exit 2 }
  }
}
if ($script:guard) { Say "  the PC's load during it, with the test: $([Load]::Look()) %" }
