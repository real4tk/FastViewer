# READINESS S9: a photo's turn is saved into the file on a worker; the window is never held up. A scratch copy of a
# test photo, "Also save turns into the file" on, a slow drive made with --turn-save-delay 3000: the op after the
# save started must run on time (lag < 0.5 s), and the turn ends up saved (rot 0). Then --turn-sync-old (must FAIL).
#   .\tests\release\turnsave.ps1
$T = Split-Path $PSScriptRoot -Parent
$runops = Join-Path $T 'ops\run-ops.ps1'
foreach ($case in @(@('turnsave', @()), @('turnsave-old', @('--turn-sync-old')))) {
  $d = Join-Path $env:TEMP "fv2-$($case[0])"
  if (Test-Path $d) { Remove-Item -Recurse -Force $d }
  New-Item -ItemType Directory -Force $d | Out-Null
  $f = Join-Path $d 'turn.jpg'
  Copy-Item (Join-Path $T 'photos\IMG_1001.jpg') $f
  $before = (Get-FileHash $f).Hash
  & $runops -Ops 'rel-turnsave' -Out "rel-$($case[0])" -File $f -Set 'saveRotation=1' -More (@('--sandbox', '--no-beta-card', '--turn-save-delay', '3000') + $case[1]) -Timeout 40
  "  file changed: $((Get-FileHash $f).Hash -ne $before)"
}
