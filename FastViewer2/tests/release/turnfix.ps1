# Review 19 Dec: the photo-turn save on its worker (S9) and what happens meanwhile. Scratch copies of a test photo,
# "Also save turns into the file" on, a slow drive (--turn-save-delay 3000). Hidden and silent. Each case, then its
# control flag (must FAIL):
#   close: closing during the save waits for it: the file is turned and the remembered turn is gone (--turn-close-old)
#   queue: three photos turned while the first one's save runs: all three get saved (--turn-queue-old)
#   crop:  Crop waits ("One moment") until the turn is in the file (--turn-crop-old)
#   .\tests\release\turnfix.ps1
$T = Split-Path $PSScriptRoot -Parent
$runops = Join-Path $T 'ops\run-ops.ps1'
$photo = Join-Path $T 'photos\IMG_1001.jpg'
function New-Scratch([string]$n, [string[]]$files) {
  $d = Join-Path $env:TEMP "fv2-$n"
  if (Test-Path $d) { Remove-Item -Recurse -Force $d }
  New-Item -ItemType Directory -Force $d | Out-Null
  foreach ($f in $files) { Copy-Item $photo (Join-Path $d $f) }
  $d
}
$before = (Get-FileHash $photo).Hash
$common = @('--sandbox', '--no-beta-card', '--turn-save-delay', '3000')
foreach ($case in @(@('turnclose', @()), @('turnclose-old', @('--turn-close-old')))) {
  $d = New-Scratch $case[0] @('a.jpg')
  $rot = Join-Path $d 'rotations.txt'
  $line = & $runops -Ops 'rel-turnclose' -Out "rel-$($case[0])" -File (Join-Path $d 'a.jpg') -Set 'saveRotation=1' -More ($common + @('--rotations', "`"$rot`"") + $case[1]) -Timeout 40
  $turned = (Get-FileHash (Join-Path $d 'a.jpg')).Hash -ne $before
  $left = @(Get-Content $rot -ErrorAction SilentlyContinue | Where-Object { $_ -match 'a\.jpg$' -and $_ -notmatch '^0\|' })
  $ok = $turned -and $left.Count -eq 0
  "$($case[0]): $(if ($ok) { 'ok' } else { 'FAILED' }) (file turned: $turned, remembered turns left: $($left.Count)) | $line"
}
foreach ($case in @(@('turnqueue', @()), @('turnqueue-old', @('--turn-queue-old')))) {
  $d = New-Scratch $case[0] @('a.jpg', 'b.jpg', 'c.jpg')
  $line = & $runops -Ops 'rel-turnqueue' -Out "rel-$($case[0])" -File (Join-Path $d 'a.jpg') -Set 'saveRotation=1' -More ($common + $case[1]) -Timeout 60
  $changed = @('a.jpg', 'b.jpg', 'c.jpg' | Where-Object { (Get-FileHash (Join-Path $d $_)).Hash -ne $before })
  "$($case[0]): $(if ($changed.Count -eq 3) { 'ok' } else { 'FAILED' }) (saved: $($changed -join ', ')) | $line"
}
foreach ($case in @(@('turncrop', @()), @('turncrop-old', @('--turn-crop-old')))) {
  $d = New-Scratch $case[0] @('a.jpg')
  $line = & $runops -Ops 'rel-turncrop' -Out "rel-$($case[0])" -File (Join-Path $d 'a.jpg') -Set 'saveRotation=1' -More ($common + $case[1]) -Timeout 40
  "$($case[0]): $line"
}
