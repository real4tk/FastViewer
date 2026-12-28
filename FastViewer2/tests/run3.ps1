# Phase 3 hidden tests: .\run3.ps1 -Test flash [-Out audit] [-Extra "--look ink"] [-File photos\IMG_1001.jpg] [-Set "k=v;k=v"]
# Hidden (PowerShell-started processes land on an invisible desktop), silent (test runs hand zeros to the speakers).
# The Custom look is tests\looks\sample.fvlook (made up: a black accent on Halo).
param([string]$Test = 'flash', [string]$File = 'photos\IMG_1001.jpg', [string]$Extra = '', [int]$Timeout = 90, [string]$Set = '', [string]$Out = '', [string]$Look = 'sample', [string]$Exe = 'FastViewer2.exe', [switch]$Keep)
# -Exe: another build in app\target\release (an older copy), to compare speed under the same load
$root = $PSScriptRoot
$exe = if ($env:FV_TEST_EXE -and $Exe -eq "FastViewer2.exe") { $env:FV_TEST_EXE } else { Join-Path $root "..\app\target\release\$Exe" }
$out = Join-Path $root ('results\3\' + $(if ($Out) { $Out } else { $Test }))
New-Item -ItemType Directory -Force $out | Out-Null
$log = Join-Path $out "$Test.log"
Remove-Item $log -ErrorAction SilentlyContinue
$ini = Join-Path $out 'settings.ini'
# -Keep: the settings file an earlier run left in this folder is used as it is (a restart)
if (-not ($Keep -and (Test-Path $ini))) {
  Set-Content $ini "autoplay=0`r`nvolume=0.8`r`nloop=1`r`n"
  # phase 5: 2.0's own lines live next to it (settings-2.0.ini): a fresh settings.ini starts without them
  Get-ChildItem (Split-Path $ini) -Filter 'settings-2.0*.ini' -ErrorAction SilentlyContinue | Remove-Item -ErrorAction SilentlyContinue
  # 2.0's own lines (and its own looks) go to settings-2.0.ini, as 2.0 itself keeps them since phase 5; the rest to
  # 1.x's file. No look given: Halo, the look these tests were written in (a 1.x file without look= means Photos: 1x.look=v:Photos is the shadow 2.0 writes for that).
  $own = @(); $v1 = @()
  foreach ($kv in ($Set -split ";" | Where-Object { $_ })) {
    $k = ($kv -split '=', 2)[0]
    if ($k -match '^(glass|glow|look2|haloFrosted|barGlass|openFade|counter|edgeLine|sleep|gifSize|editCard|editCardSmall|language|preloadOff|bar\..*|custom\.barShade)$' -or $kv -match '^look=(Halo|Ink|Neutral)$') { $own += $kv; if ($kv -match '^look=') { $own += '1x.look=v:Photos' } } else { $v1 += $kv }
  }
  if (-not ($Set -match '(^|;)look=')) { $own += 'look=Halo'; $own += '1x.look=v:Photos' }
  if ($v1.Count) { Add-Content $ini ($v1 -join "`r`n") }
  Set-Content (Join-Path $out 'settings-2.0.ini') (($own -join "`r`n") + "`r`n")
}
$look = Join-Path $root "looks\$Look.fvlook"
$f = if ([System.IO.Path]::IsPathRooted($File)) { $File } else { Join-Path $root $File }
# -File none: started with no file (the welcome screen)
$fa = if ($File -eq 'none') { @() } else { @("`"$f`"") }
$a = @('--test', $Test, '--log', "`"$log`"", '--settings', "`"$ini`"", '--out', "`"$out`"", '--fvlook', "`"$look`"") + $fa + ($Extra -split ' ' | Where-Object { $_ })
$p = Start-Process -FilePath $exe -ArgumentList $a -PassThru
if (-not $p.WaitForExit($Timeout * 1000)) { Stop-Process $p -Force; "TIMEOUT" }
if (Test-Path $log) { Get-Content $log | Where-Object { $_ -match 'test |failed|panic' } }
