# READINESS B2: Save in the subtitle editor keeps a .vtt WebVTT. On COPIES of tests\subs\b_clip.mp4 + b_clip.vtt in a
# fresh scratch folder (no .srt beside them). Runs the fixed build, then the same with --vtt-old (must FAIL).
#   .\tests\release\subeditvtt.ps1
$T = Split-Path $PSScriptRoot -Parent
foreach ($case in @(@('subeditvtt', ''), @('subeditvtt-old', '--vtt-old'))) {
  $d = Join-Path $env:TEMP "fv2-$($case[0])"
  if (Test-Path $d) { Remove-Item -Recurse -Force $d }
  New-Item -ItemType Directory -Force (Join-Path $d 'store') | Out-Null
  foreach ($f in 'b_clip.mp4', 'b_clip.vtt') { Copy-Item (Join-Path $T "subs\$f") $d }
  & (Join-Path $T 'run3.ps1') -Test subeditvtt -Out $case[0] -File (Join-Path $d 'b_clip.mp4') -Timeout 60 -Extra "--captions-store $d\store --sandbox $($case[1])"
  $log = Join-Path $T "results\3\$($case[0])\subeditvtt.log"
  "$($case[0]): " + ((Get-Content $log | Select-String 'test subeditvtt' | ForEach-Object { $_.Line -replace '^.*test subeditvtt: ', '' }) -join ' | ')
  "  first line of the file now: " + (Get-Content (Join-Path $d 'b_clip.vtt') -TotalCount 1)
}
