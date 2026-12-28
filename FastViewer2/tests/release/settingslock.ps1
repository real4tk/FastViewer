# READINESS S10: a settings.ini that can't be read or written (held open by another program, made here by opening the
# scratch copy with no sharing) must not hold the start up for 11 s, and a save that fails is said once.
# Fix: shown in under 3 s and "told that they couldn't be saved"; --settings-wait-old --settings-quiet-old must FAIL.
# Hidden and silent; the settings file is a scratch copy (-Ini), never the user's.
#   .\tests\release\settingslock.ps1
$T = Split-Path $PSScriptRoot -Parent
$runops = Join-Path $T 'ops\run-ops.ps1'
foreach ($case in @(@('settingslock', @()), @('settingslock-old', @('--settings-wait-old', '--settings-quiet-old')))) {
  $d = Join-Path $env:TEMP "fv2-$($case[0])"
  if (Test-Path $d) { Remove-Item -Recurse -Force $d }
  New-Item -ItemType Directory -Force $d | Out-Null
  $ini = Join-Path $d 'settings.ini'
  [IO.File]::WriteAllText($ini, "autoplay=0`r`nvolume=0.8`r`nlook=Halo`r`n")
  $lock = [IO.File]::Open($ini, 'Open', 'ReadWrite', 'None')
  try {
    $line = & $runops -Ops 'rel-settingslock' -Out "rel-$($case[0])" -Ini $ini -More (@('--sandbox', '--no-beta-card') + $case[1]) -Timeout 60 -Test opsnow
  } finally { $lock.Close() }
  $log = Join-Path $T "results\ops\rel-$($case[0])\opsnow.log"
  $shown = [double](((Select-String -Path $log -Pattern 'window shown at ([0-9.]+) ms' | Select-Object -First 1).Matches.Groups[1].Value))
  $told = [bool](Select-String -Path $log -Pattern 'told that they couldn' -Quiet)
  $ok = $shown -gt 0 -and $shown -lt 3000 -and $told
  "$($case[0]): $(if ($ok) { 'ok' } else { 'FAILED' }) (window shown at $shown ms, told $told) | $line"
}
