# READINESS S1: a video that can't be played has its index read on a worker: the window is never held up. A slow
# drive is made with --probe-delay 3000; the op after the failure must run on time (lag < 0.5 s) and the card is made
# again with the worker's answer ("probe: ... read" in the log). Then --probe-sync-old (must FAIL). Hidden, silent.
#   .\tests\release\probe.ps1
$T = Split-Path $PSScriptRoot -Parent
$runops = Join-Path $T 'ops\run-ops.ps1'
foreach ($case in @(@('probe', @()), @('probe-old', @('--probe-sync-old')))) {
  $line = & $runops -Ops 'rel-probe' -Out "rel-$($case[0])" -File (Join-Path $T 'oddv\b_text.mp4') -More (@('--sandbox', '--no-beta-card', '--probe-delay', '3000') + $case[1]) -Timeout 40 -Test opsnow
  $log = Join-Path $T "results\ops\rel-$($case[0])\opsnow.log"
  $failed = [bool](Select-String -Path $log -Pattern 'player failed|decode failed' -Quiet)
  "$($case[0]): $line (the file failed: $failed)"
}
