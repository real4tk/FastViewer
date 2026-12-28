# READINESS B6a (a pipe per exe name) and B9 (the licence files beside the exe). Hidden and silent ops runs on COPIES
# of the build in a scratch folder (%TEMP%\fv2-systests), never the real exe's folder.
#   .\tests\release\sys-tests.ps1
$T = Split-Path $PSScriptRoot -Parent
$F = Split-Path $T -Parent
$runops = Join-Path $T 'ops\run-ops.ps1'
$build = Join-Path $F 'app\target\release\FastViewer2.exe'
$base = Join-Path $env:TEMP 'fv2-systests'
# (only this script's own scratch folder)
if (Test-Path $base) { Remove-Item -Recurse -Force $base }
foreach ($n in 'beta', 'final') { New-Item -ItemType Directory -Force (Join-Path $base $n) | Out-Null }
$beta = Join-Path $base 'beta\FastViewer2.exe'
$final = Join-Path $base 'final\FastViewer.exe'
Copy-Item $build $beta
Copy-Item $build $final
function Get-Pipe($exe, $out, $more) {
  $null = & $runops -Ops 'rel-crash' -Out $out -ExePath $exe -More (@('--sandbox', '--no-beta-card') + $more) -Timeout 40
  $log = Join-Path $T "results\ops\$out\ops.log"
  $l = Select-String -Path $log -Pattern 'pipe name: (.*)$' | Select-Object -First 1
  if ($l) { $l.Matches[0].Groups[1].Value } else { '(none)' }
}
foreach ($case in @(@('pipes', @(), $true), @('pipes-old', @('--pipe-old'), $true))) {
  $pb = Get-Pipe $beta "rel-$($case[0])-beta" $case[1]
  $pf = Get-Pipe $final "rel-$($case[0])-final" $case[1]
  $ok = ($pb -ne $pf) -and ($pb -match 'FastViewer2-\d+$') -and ($pb -ne '(none)')
  "$($case[0]): $(if ($ok) { 'ok' } else { 'FAILED' }) (beta $pb, FastViewer.exe $pf)"
}
# B9: both licence texts appear in --licence-dir, byte for byte the ones in app\res\licences
foreach ($case in @(@('licences', @()), @('licences-old', @('--licence-old')))) {
  $d = Join-Path $base $case[0]
  New-Item -ItemType Directory -Force $d | Out-Null
  $line = & $runops -Ops 'rel-crash' -Out "rel-$($case[0])" -More (@('--sandbox', '--no-beta-card', '--licence-dir', "`"$d`"") + $case[1]) -Timeout 40
  Start-Sleep -Milliseconds 500
  $same = $true
  foreach ($n in 'LICENSE.txt', 'Third-party licences.txt') {
    $a = Join-Path $d $n
    $b = Join-Path $F "app\res\licences\$n"
    if (-not (Test-Path $a) -or (Get-FileHash $a).Hash -ne (Get-FileHash $b).Hash) { $same = $false }
  }
  "$($case[0]): $(if ($same) { 'ok' } else { 'FAILED' }) (files: $((Get-ChildItem $d | ForEach-Object Name) -join ', ')) | $line"
}
# Review 19 Dec: a folder with someone else's LICENSE.txt (left alone) and FastViewer's own older third-party text
# (brought up to date). --licence-any-old writes over both (must FAIL).
foreach ($case in @(@('licences-other', @()), @('licences-other-old', @('--licence-any-old')))) {
  $d = Join-Path $base $case[0]
  if (Test-Path $d) { Remove-Item -Recurse -Force $d }
  New-Item -ItemType Directory -Force $d | Out-Null
  $theirs = "Some other project`r`nCopyright (c) someone else`r`n"
  Set-Content -LiteralPath (Join-Path $d 'LICENSE.txt') $theirs -NoNewline
  Set-Content -LiteralPath (Join-Path $d 'Third-party licences.txt') "Third-party licences`r`n`r`nFastViewer is MIT licensed (an older list).`r`n" -NoNewline
  $line = & $runops -Ops 'rel-crash' -Out "rel-$($case[0])" -More (@('--sandbox', '--no-beta-card', '--licence-dir', "`"$d`"") + $case[1]) -Timeout 40
  Start-Sleep -Milliseconds 500
  $kept = (Get-Content -Raw -LiteralPath (Join-Path $d 'LICENSE.txt')) -eq $theirs
  $updated = (Get-FileHash -LiteralPath (Join-Path $d 'Third-party licences.txt')).Hash -eq (Get-FileHash -LiteralPath (Join-Path $F 'app\res\licences\Third-party licences.txt')).Hash
  "$($case[0]): $(if ($kept -and $updated) { 'ok' } else { 'FAILED' }) (their LICENSE.txt kept: $kept, FastViewer's list updated: $updated) | $line"
}
