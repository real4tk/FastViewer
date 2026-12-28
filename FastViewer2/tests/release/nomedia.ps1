# READINESS S13: Windows N without the Media Feature Pack. (1) the exe must not import mfplat.dll / mfreadwrite.dll
# directly (Windows would refuse to start it with its own "not found" box): they are delay-loaded; (2) with the media
# features missing (--pretend-no-media) FastViewer says so and ends with exit code 78; started by an updater
# (--fv-updated) it ends at once, so the updater puts the old version back. --no-media-old: the old way (must FAIL).
# Hidden and silent: test runs log the message instead of showing it.
#   .\tests\release\nomedia.ps1
$T = Split-Path $PSScriptRoot -Parent
$exe = Join-Path $T '..\app\target\release\FastViewer2.exe'
$imports = & py (Join-Path $PSScriptRoot 'imports.py') $exe
$direct = ($imports | Where-Object { $_ -like 'imports:*' }) -match 'mfplat|mfreadwrite'
"imports: $(if (-not $direct) { 'ok' } else { 'FAILED' }) ($(($imports | Where-Object { $_ -like 'delay:*' })))"
$out = Join-Path $T 'results\release\nomedia'
New-Item -ItemType Directory -Force $out | Out-Null
$photo = Join-Path $T 'photos\IMG_1001.jpg'
foreach ($case in @(@('plain', @(), 'told'), @('updater', @('--fv-updated', '1-abc'), 'exit 78 at once'), @('plain-old', @('--no-media-old'), 'told'))) {
  $log = Join-Path $out "$($case[0]).log"
  Remove-Item $log -ErrorAction SilentlyContinue
  $a = @('--test', 'ops', '--ops-file', "`"$(Join-Path $T 'ops\rel-recent.ops')`"", '--log', "`"$log`"", '--sandbox', '--no-beta-card', '--pretend-no-media') + $case[1] + @("`"$photo`"")
  $sw = [Diagnostics.Stopwatch]::StartNew()
  $p = Start-Process -FilePath $exe -ArgumentList $a -PassThru
  if (-not $p.WaitForExit(30000)) { Stop-Process -Id $p.Id -Force }
  $said = [bool](Select-String -Path $log -Pattern ([regex]::Escape($case[2])) -Quiet -ErrorAction SilentlyContinue)
  $ok = $p.ExitCode -eq 78 -and $said -and $sw.Elapsed.TotalSeconds -lt 5
  "$($case[0]): $(if ($ok) { 'ok' } else { 'FAILED' }) (exit $($p.ExitCode) after $([math]::Round($sw.Elapsed.TotalSeconds, 1)) s, said '$($case[2])': $said)"
}
