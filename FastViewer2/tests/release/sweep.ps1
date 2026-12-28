# READINESS S6: what an editor job left beside the user's files. In a scratch folder: a half-made trim two days old
# (deleted), a kept original whose file is missing (put back), a kept original whose file is there (left alone).
# Hidden and silent. Runs the fix, then --sweep-old (must FAIL).
#   .\tests\release\sweep.ps1
$T = Split-Path $PSScriptRoot -Parent
$runops = Join-Path $T 'ops\run-ops.ps1'
foreach ($case in @(@('sweep', @()), @('sweep-old', @('--sweep-old')))) {
  $d = Join-Path $env:TEMP "fv2-$($case[0])"
  if (Test-Path $d) { Remove-Item -Recurse -Force $d }
  New-Item -ItemType Directory -Force $d | Out-Null
  $photo = Join-Path $T 'photos\IMG_1001.jpg'
  Copy-Item $photo (Join-Path $d 'a.jpg')
  Copy-Item $photo (Join-Path $d 'b.jpg.fvtrim.tmp')
  (Get-Item (Join-Path $d 'b.jpg.fvtrim.tmp')).LastWriteTime = (Get-Date).AddDays(-2)
  Copy-Item $photo (Join-Path $d 'c.jpg.fvturn.old')       # c.jpg is missing: the job died between its moves
  Copy-Item $photo (Join-Path $d 'd.jpg')
  Copy-Item $photo (Join-Path $d 'd.jpg.fvkeep')           # d.jpg is there: never deleted
  $kel = "e.jpg.fv$([char]0x212A)eep"                     # not ours (a Kelvin sign, not a K): left as it is
  Copy-Item $photo (Join-Path $d $kel)
  $line = & $runops -Ops 'rel-recent' -Out "rel-$($case[0])" -File (Join-Path $d 'a.jpg') -More (@('--sandbox', '--no-beta-card') + $case[1]) -Timeout 40
  $names = (Get-ChildItem $d | ForEach-Object Name) -join ', '
  $ok = -not (Test-Path (Join-Path $d 'b.jpg.fvtrim.tmp')) -and (Test-Path (Join-Path $d 'c.jpg')) -and -not (Test-Path (Join-Path $d 'c.jpg.fvturn.old')) -and (Test-Path (Join-Path $d 'd.jpg.fvkeep')) -and (Test-Path -LiteralPath (Join-Path $d $kel)) -and ((Get-ChildItem $d).Count -eq 5)
  "$($case[0]): $(if ($ok) { 'ok' } else { 'FAILED' }) (left: $names) | $line"
}
