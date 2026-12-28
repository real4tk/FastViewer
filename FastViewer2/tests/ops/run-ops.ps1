# Runs one op script hidden and silent (from the audit copy; results in tests\results\ops\<name>).
#   .\run-ops.ps1 -Ops vol -File oddv\a_good.mp4 [-Set "k=v;k=v"] [-Out name] [-More @('--w','560')] [-Test opsnow]
# -ExePath <exe>: another build (the audit copy's build = the app before the 4d chat 2 fixes:
#   ..\..\..\FastViewer2-audit\app\target\release\FastViewer2.exe).
# Prints "<name>: exit <code> ... ok <n> FAILED <m>"; an exit code other than 0 is a crash.
param([string]$Ops, [string]$File = 'photos\IMG_1001.jpg', [string]$Set = '', [string]$Out = '', [int]$Timeout = 300,
      [string[]]$More = @(), [string]$Test = 'ops', [switch]$NoWait, [string]$Exe = 'FastViewer2.exe', [string]$Ini = '', [string]$ExePath = '')
$root = Split-Path $PSScriptRoot -Parent
$exe = if ($ExePath) { $ExePath } else { Join-Path $root "..\app\target\release\$Exe" }
if (-not $Out) { $Out = $Ops }
$out = Join-Path $root "results\ops\$Out"
New-Item -ItemType Directory -Force $out | Out-Null
$log = Join-Path $out "$Test.log"
Remove-Item $log -ErrorAction SilentlyContinue
# (PowerShell names ignore case: $ini WAS $Ini, so the file below was never written and -Set did nothing; fixed 12 Dec)
$given = [bool]$Ini
$iniPath = if ($given) { $Ini } else { Join-Path $out 'settings.ini' }
if (-not $given) {
  Set-Content $iniPath "autoplay=0`r`nvolume=0.8`r`nloop=1`r`n"
  # phase 5: 2.0's own lines live next to it (settings-2.0.ini): a fresh settings.ini starts without them
  Get-ChildItem (Split-Path $iniPath) -Filter 'settings-2.0*.ini' -ErrorAction SilentlyContinue | Remove-Item -ErrorAction SilentlyContinue
  if ($Set) { Add-Content $iniPath (($Set -split ";") -join "`r`n") }
}
$look = Join-Path $root 'looks\sample.fvlook'
$save = Join-Path $out 'saved'
New-Item -ItemType Directory -Force $save | Out-Null
$f = if ([System.IO.Path]::IsPathRooted($File)) { $File } else { Join-Path $root $File }
$fa = if ($File -eq 'none') { @() } else { @("`"$f`"") }
$a = @('--test', $Test, '--log', "`"$log`"", '--settings', "`"$iniPath`"", '--out', "`"$out`"", '--fvlook', "`"$look`"", '--save-to', "`"$save`"")
if ($Ops) { $a += @('--ops-file', "`"$(Join-Path $PSScriptRoot "$Ops.ops")`"") }
$a += $More
$a += $fa
$p = Start-Process -FilePath $exe -ArgumentList $a -PassThru
if ($NoWait) { return $p }
$t = Get-Date
$to = $false
if (-not $p.WaitForExit($Timeout * 1000)) { Stop-Process -Id $p.Id -Force; $to = $true }
$lines = Get-Content $log -ErrorAction SilentlyContinue
$ok = ($lines | Select-String 'expect ok').Count
$bad = ($lines | Select-String 'expect FAILED|ACTIVE window|test ops: .*NO SPOT').Count
$silent = [bool]($lines | Select-String 'test silence')
$end = [bool]($lines | Select-String 'test ops end')
$verdict = if ($to) { 'TIMEOUT' } elseif ($p.ExitCode -ne 0) { "CRASH (exit 0x$('{0:X}' -f $p.ExitCode))" } elseif (-not $end) { 'NO END' } elseif ($bad) { 'FAILED' } else { 'ok' }
"${Out}: $verdict after $([int]((Get-Date)-$t).TotalSeconds) s, expect ok $ok, FAILED $bad"
