# The release round's whole hidden batch (19 Dec 2026), one after another on the build in app\target\release:
# every fix's test and its control, the regression suites, the update paths with fake local releases, the library
# tests, and the switching bench against beta.3. Hidden and silent; never reaches GitHub.
#   .\tests\release\run-all.ps1 [-Beta3Zip <zip>] [-Beta4Zip <zip>]   -> tests\results\release\run-all.txt
# -Final (20 Dec, the build IS 2.0.0): the take-over runs with the published beta.4 exe and this build (no fake
# build), the fix tests of the final check run too, and the bench compares beta.4 with this build.
param([string]$Beta3Zip = '', [string]$Beta4Zip = '', [switch]$Final)
$R = $PSScriptRoot; $T = Split-Path $R -Parent; $F = Split-Path $T -Parent
$beta = Join-Path (Split-Path $F -Parent) 'FastViewer2-beta'
if (-not $Beta3Zip) { $Beta3Zip = Join-Path $beta 'beta.3\FastViewer2-2.0.0-beta.3.zip' }
if (-not $Beta4Zip) { $Beta4Zip = Join-Path $beta 'beta.4\FastViewer2-2.0.0-beta.4.zip' }
$out = Join-Path $T 'results\release'; New-Item -ItemType Directory -Force $out | Out-Null
$sum = Join-Path $out 'run-all.txt'
$Started = Get-Date
"run-all started $(Get-Date -Format 'yyyy-MM-dd HH:mm')" | Set-Content $sum
function Step([string]$name, [scriptblock]$b) {
  $sw = [Diagnostics.Stopwatch]::StartNew()
  "=== $name" | Add-Content $sum
  try { & $b 2>&1 | ForEach-Object { "$_" } | Add-Content $sum } catch { "  ERROR: $_" | Add-Content $sum }
  "  ($([math]::Round($sw.Elapsed.TotalMinutes, 1)) min)" | Add-Content $sum
}
Step 'fix tests' {
  & "$R\release-tests.ps1"; & "$R\recent.ps1"; & "$R\sweep.ps1"; & "$R\turnsave.ps1"; & "$R\turnfix.ps1"; & "$R\vinfo.ps1"; & "$R\probe.ps1"
  & "$R\settingslock.ps1"; & "$R\v1quit.ps1"; & "$R\nomedia.ps1"; & "$R\subeditvtt.ps1"; & "$R\crashguard.ps1"; & "$R\sys-tests.ps1"
}
Step 'ACTIVE check' { $a = @(Get-ChildItem "$T\results\ops\rel-*\*.log", "$T\results\3\*\*.log" -ErrorAction SilentlyContinue | Where-Object { $_.LastWriteTime -ge $Started } | Select-String -Pattern 'ACTIVE window'); "ACTIVE lines: $($a.Count)"; $a | Select-Object -First 5 | ForEach-Object { $_.Line } }
if ($Final) {
  Step 'final check fix tests' { & "$T\sweep\fix-tests.ps1" }
  Step 'takeover: real beta.4 -> this 2.0.0' {
    $env:FV_BETA_EXE = "$F\releases\2.0.0-beta.4\FastViewer2.exe"; $env:FV_FINAL_EXE = "$F\app\target\release\FastViewer2.exe"
    & py -I "$R\takeover.py"
    Remove-Item Env:FV_BETA_EXE, Env:FV_FINAL_EXE
  }
} else {
Step 'fake 2.0.0 build + takeover' {
  Push-Location "$F\app"; $env:FV_VERSION = '2.0.0'
  cargo build --release --offline --target-dir target-fake200 2>&1 | Select-String 'Finished|^error'
  Remove-Item Env:FV_VERSION; Pop-Location
  & py -I "$R\takeover.py"
}
}
Step 'regress5' { & "$T\regress5.ps1" | Select-Object -Last 50 }
Step 'p5parity' { & "$T\p5parity.ps1" | Select-Object -Last 12 }
Step 'migrate' { & "$T\migrate.ps1" | Out-Null; Get-Content "$T\results\migrate\result.txt" }
Step 'update beta.3 -> beta.4' { $env:FV_OLD = '2.0.0-beta.3'; $env:FV_NEW = '2.0.0-beta.4'; & py -I "$T\update-beta.py" $Beta3Zip $Beta4Zip | Out-Null; Get-Content "$T\results\3\update-beta\result.txt" | Select-String '^(update-beta|ok|FAILED)'; Remove-Item Env:FV_OLD, Env:FV_NEW }
Step 'path133' { & py -I "$T\path133.py" | Select-Object -Last 8 }
Step 'update4d' { & "$T\update4d.ps1" | Select-Object -Last 8 }
Step 'update4d: a final copy under another name' { & "$T\update4d.ps1" -Name 'FastViewer (1).exe' -Out update4d-name | Select-Object -Last 4; & "$T\update4d.ps1" -Name 'FastViewer (1).exe' -Out update4d-name-old -Old | Select-Object -Last 2 | ForEach-Object { "(control, must fail) $_" } }
Step 'library tests' {
  foreach ($d in 'FastViewer2-system\system', 'FastViewer2-migrate\migrate', 'FastViewer2-captions\captions', 'FastViewer2-languages\lang', 'FastViewer2-health\health') {
    Push-Location (Join-Path (Split-Path $F -Parent) $d); "$d : " + ((cargo test --offline 2>&1 | Select-String 'test result:') -join ' | '); Pop-Location
  }
  Push-Location "$F\app"; "app unit tests: " + ((cargo test --offline --bin FastViewer2 2>&1 | Select-String 'test result:') -join ' | '); Pop-Location
}
if ($Final) {
  Step 'switchbench beta.4 vs 2.0.0' {
    Copy-Item "$F\releases\2.0.0-beta.4\FastViewer2.exe" "$F\app\target\release\FastViewer2-beta4.exe" -Force
    foreach ($r in 1, 2) {
      & "$T\switchbench.ps1" -Exe FastViewer2-beta4.exe -Tag "b4_$r" -Rounds 3 | Out-Null
      & "$T\switchbench.ps1" -Exe FastViewer2.exe -Tag "final_$r" -Rounds 3 | Out-Null
    }
    foreach ($r in 1, 2) { "beta.4 ($r):"; Get-Content "$T\results\3\bench_b4_$r.txt"; "2.0.0 ($r):"; Get-Content "$T\results\3\bench_final_$r.txt" }
  }
} else {
Step 'switchbench beta.3 vs beta.4' {
  $b3 = "$F\app\target\release\FastViewer2-beta3.exe"
  Add-Type -AssemblyName System.IO.Compression.FileSystem
  $z = [IO.Compression.ZipFile]::OpenRead($Beta3Zip); try { [IO.Compression.ZipFileExtensions]::ExtractToFile(($z.Entries | Where-Object Name -eq 'FastViewer2.exe'), $b3, $true) } finally { $z.Dispose() }
  & "$T\switchbench.ps1" -Exe FastViewer2-beta3.exe -Tag beta3 -Rounds 3 | Out-Null
  & "$T\switchbench.ps1" -Exe FastViewer2.exe -Tag beta4 -Rounds 3 | Out-Null
  "beta.3:"; Get-Content "$T\results\3\bench_beta3.txt"; "beta.4:"; Get-Content "$T\results\3\bench_beta4.txt"
}
}
"run-all done $(Get-Date -Format 'yyyy-MM-dd HH:mm')" | Add-Content $sum
