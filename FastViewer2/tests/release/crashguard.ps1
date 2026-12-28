# READINESS B4: the crash-loop guard. Hidden and silent (an ops run), never the user's %LOCALAPPDATA%: --crash-dir.
#   case 2dead: two markers of processes that are gone + a kept 1.x copy -> "crash guard: asked" (answered no by the
#               test), afterwards no marker left and the count back to 0
#   case 1dead: one marker -> not asked, count 1 -> after the clean end 0
#   case nokept: two markers, no kept 1.x copy -> not asked (a beta never offers going back)
#   control:    case 2dead with --crash-guard-old -> not asked = FAILED (proves the test sees the fix)
$T = Split-Path $PSScriptRoot -Parent
$runops = Join-Path $T 'ops\run-ops.ps1'
$base = Join-Path $env:TEMP 'fv2-crashguard'
# (only this script's own scratch folder)
if (Test-Path $base) { Remove-Item -Recurse -Force $base }
$kept = Join-Path $base 'kept'
New-Item -ItemType Directory -Force (Join-Path $kept 'FastViewer 1.x') | Out-Null
# a stand-in for the kept 1.x copy: any exe with a version resource (it is only looked at, never started: answer no)
Copy-Item "$env:WINDIR\System32\notepad.exe" (Join-Path $kept 'FastViewer 1.x\FastViewer.exe')
function Test-Case($name, $dead, $withKept, $more, $wantAsked) {
  $d = Join-Path $base $name
  New-Item -ItemType Directory -Force $d | Out-Null
  # pids that can't be running (not a multiple of 4) with a made-up start time
  $pids = @(99999901, 99999903, 99999905)
  for ($i = 0; $i -lt $dead; $i++) { Set-Content (Join-Path $d "run-$($pids[$i]).txt") '132000000000000000' -NoNewline }
  $args2 = @('--sandbox', '--no-beta-card', '--crash-dir', "`"$d`"", '--crash-answer', 'no')
  if ($withKept) { $args2 += @('--kept-dir', "`"$kept`"") }
  $line = & $runops -Ops 'rel-crash' -Out "rel-crash-$name" -More ($args2 + $more) -Timeout 40
  $log = Join-Path $T "results\ops\rel-crash-$name\ops.log"
  $asked = [bool](Select-String -Path $log -Pattern 'crash guard: asked' -Quiet)
  $left = @(Get-ChildItem $d -Filter 'run-*.txt').Count
  $count = if (Test-Path (Join-Path $d 'unclean.txt')) { (Get-Content (Join-Path $d 'unclean.txt') -Raw).Trim() } else { '-' }
  $ok = ($asked -eq $wantAsked) -and ($left -eq 0) -and ($line -match ': ok ')
  $v = if ($ok) { 'ok' } else { 'FAILED' }
  "crashguard ${name}: $v (asked $asked, want $wantAsked; markers left $left; count $count) | $line"
}
Test-Case '2dead' 2 $true @() $true
Test-Case '1dead' 1 $true @() $false
Test-Case 'nokept' 2 $false @() $false
Test-Case '2dead-old' 2 $true @('--crash-guard-old') $true
