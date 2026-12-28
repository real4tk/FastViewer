# READINESS S2: a video whose facts never come (a dead network share, made with --vinfo-hang) must not hold up the
# Info pane's "Video format" for the next video. Two copies of a test video in a scratch folder; the first hangs.
# Then --vinfo-old (must FAIL). Hidden and silent.
#   .\tests\release\vinfo.ps1
$T = Split-Path $PSScriptRoot -Parent
$runops = Join-Path $T 'ops\run-ops.ps1'
$d = Join-Path $env:TEMP 'fv2-vinfo'
if (Test-Path $d) { Remove-Item -Recurse -Force $d }
New-Item -ItemType Directory -Force $d | Out-Null
Copy-Item (Join-Path $T 'oddv\a_good.mp4') (Join-Path $d 'v1_hang.mp4')
Copy-Item (Join-Path $T 'oddv\a_good.mp4') (Join-Path $d 'v2_fine.mp4')
foreach ($case in @(@('vinfo', @()), @('vinfo-old', @('--vinfo-old')))) {
  $line = & $runops -Ops 'rel-vinfo' -Out "rel-$($case[0])" -File (Join-Path $d 'v1_hang.mp4') -More (@('--sandbox', '--no-beta-card', '--vinfo-hang', 'v1_hang') + $case[1]) -Timeout 60
  $log = Join-Path $T "results\ops\rel-$($case[0])\ops.log"
  $rows = (Select-String -Path $log -Pattern 'inforows=' | Select-Object -Last 1).Line
  $fmt = if ($rows -match 'H\.264') { 'shown' } else { 'missing' }
  $ok = $rows -and ($rows -match 'v2_fine') -and $fmt -eq 'shown'
  "$($case[0]): $(if ($ok) { 'ok' } else { 'FAILED' }) (v2 video format $fmt) | $line"
}
