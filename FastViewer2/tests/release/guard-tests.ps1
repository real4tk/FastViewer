# Tries the check and the guard of visible-batch.ps1 themselves (28 Dec 2026), at the first free moment. "The user" is an input
# marked as theirs (probe --touch; only a guard started with --test-theirs takes it as such).
#   .\tests\release\guard-tests.ps1 [-Only wait,none,small,move,key,drag]
param([string]$Only = 'wait,none,small,move,key,drag', [string]$ExePath = '')
$T = Split-Path $PSScriptRoot -Parent; $probe = Join-Path $T 'probe\target\release\probe.exe'; $vb = Join-Path $PSScriptRoot 'visible-batch.ps1'
$res = Join-Path $T 'results\release\visible'; $sum = Join-Path $res 'guard-tests.txt'; "guard tests $(Get-Date -Format 'yyyy-MM-dd HH:mm')" | Set-Content $sum
function Say([string]$s) { Write-Host $s; $s | Add-Content $sum }
Add-Type 'using System; using System.Runtime.InteropServices; public static class G { [StructLayout(LayoutKind.Sequential)] public struct P { public int X, Y; } [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow(); [DllImport("user32.dll")] public static extern bool GetCursorPos(out P p); [DllImport("user32.dll")] public static extern short GetAsyncKeyState(int k); public static string At() { P p; GetCursorPos(out p); return p.X + "," + p.Y; } }'
function Inner([string]$only, [string]$more = '') {
  Remove-Item (Join-Path $res 'guard-try.txt') -ErrorAction Ignore
  $e = if ($ExePath) { $ExePath } else { (Resolve-Path (Join-Path $T '..\app\target\release\FastViewer2-vis.exe')).Path }
  $p = Start-Process powershell.exe -WindowStyle Hidden -PassThru -ArgumentList "-ExecutionPolicy Bypass -File `"$vb`" -Inner -TestTheirs -Name guard-try -Only $only -ExePath `"$e`" $more"; $null = $p.Handle; $p
}
function Text { "$(Get-Content (Join-Path $res 'guard-try.txt') -Raw -ErrorAction Ignore)" }
function Wait-For([string]$what, $p) { while ((Text) -notmatch $what) { if ($p.HasExited) { return $false }; Start-Sleep -Milliseconds 40 }; $true }
foreach ($w in ($Only -split ',')) {
  if ($w -eq 'wait') {
    # a hidden, silent FastViewer of our own that plays muted for 25 s: the check must wait for its end; then one paused: it must not
    foreach ($c in @(@('idleplay', 'volume=0;muted=1;loop=1;autoplay=1', $true), @('idlepause', 'autoplay=0', $false))) {
      & $probe --free --still 31 | Out-Null
      $p = & (Join-Path $T 'ops\run-ops.ps1') -Ops $c[0] -Out $c[0] -File 'two\pace\p24.mp4' -Set $c[1] -NoWait; Start-Sleep 3
      $l = @(& $probe --free --still 14); $on = -not $p.HasExited; [void]$p.WaitForExit(40000)
      $good = if ($c[2]) { -not $on -and "$l" -match 'playing' } else { $on -and "$l" -notmatch 'a FastViewer is playing' }
      Say "$(if ($good) { 'ok    ' } else { 'FAILED' }) $($c[0]): $($l -join ' / ')"
    }
    continue
  }
  for ($k = 0; $k -lt 6; $k++) {
    $p = if ($w -eq 'drag') { Inner 'pull' '-Screens 2 -Kind photo -Pull "none;slow;slow;slow;slow"' } else { Inner 'check' }
    if (-not (Wait-For 'free: ' $p)) { Say "FAILED ${w}: the piece ended by itself: $(Text)"; break }
    $front = [G]::GetForegroundWindow(); $at = [G]::At()
    if ($w -eq 'drag') { $n = 0; while (-not $p.HasExited -and $n -lt 2000 -and -not ([G]::GetAsyncKeyState(1) -band 0x8000)) { Start-Sleep -Milliseconds 10; $n++ }; $down = $n -lt 2000 -and -not $p.HasExited; Start-Sleep -Milliseconds 700 } else { Start-Sleep 2 }
    $t = [Diagnostics.Stopwatch]::StartNew()
    if ($w -ne 'none') { & $probe --touch $(if ($w -eq 'drag') { 'move' } else { $w }) }
    $p.WaitForExit(); $ms = $t.ElapsedMilliseconds; Start-Sleep -Milliseconds 500; $s = Text
    # (a real hand in between: not this test's touch)
    if ($w -in 'none', 'small' -and $p.ExitCode -eq 77) { Say "  ${w}: the user came by: again"; continue }
    $left = @(Get-Process FastViewer2-vis -ErrorAction Ignore).Count; $btn = [bool]([G]::GetAsyncKeyState(1) -band 0x8000)
    $same = [G]::GetForegroundWindow() -eq $front; $back = [G]::At() -eq $at
    $good = $same -and $back -and -not $left -and -not $btn -and $(if ($w -in 'none', 'small') { $s -match 'ran to its end' } else { $p.ExitCode -eq 77 -and $s -match 'STOPPED' -and ($w -ne 'drag' -or $down) })
    Say "$(if ($good) { 'ok    ' } else { 'FAILED' }) ${w}: exit $($p.ExitCode) $ms ms after the touch (with starting the probe); front as before $same, pointer as before $back, button down $btn, test windows left $left; $(($s -split "`r?`n" | Where-Object { $_ -match 'STOPPED|end' }) -join ' ')"
    break
  }
}
Say "guard tests done $(Get-Date -Format 'HH:mm')"
