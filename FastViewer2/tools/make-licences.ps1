# Makes app\res\licences\Third-party licences.txt (built into the exe and written beside it, READINESS B9):
# every library in the exe with its licence text (fvsys licences, from the Cargo.lock files), then res\licences\tail.txt
# (Tabler Icons, Inter, the add-ons FastViewer downloads on request, FFmpeg among them).
#   .\tools\make-licences.ps1      (tools\release.ps1 runs it before building)
$ErrorActionPreference = 'Stop'
$F = Split-Path $PSScriptRoot -Parent
$sys = Join-Path $F '..\FastViewer2-system'
$fvsys = Join-Path $sys 'target\release\fvsys.exe'
if (-not (Test-Path $fvsys)) { Push-Location $sys; cargo build --release --offline -p fvsys; Pop-Location }
$out = Join-Path $F 'app\res\licences\Third-party licences.txt'
$tmp = "$out.crates"
& $fvsys licences (Join-Path $F 'app\Cargo.lock') (Join-Path $sys 'Cargo.lock') $tmp | Write-Host
$crates = [IO.File]::ReadAllText($tmp)
$tail = [IO.File]::ReadAllText((Join-Path $F 'app\res\licences\tail.txt'))
[IO.File]::WriteAllText($out, $crates.TrimEnd() + "`r`n`r`n" + $tail, (New-Object Text.UTF8Encoding $true))
Remove-Item $tmp
"written: $out ($((Get-Item $out).Length) bytes)"
