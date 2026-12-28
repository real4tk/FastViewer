# Builds a FastViewer 2 release and its zip, and checks everything a script can check (READINESS B7, B13, S12).
# It publishes nothing: the GitHub steps at the end are for a person.
#   .\tools\release.ps1 [-NoBuild] [-Exe <built elsewhere: the user's copy is open>] [-WhatsNew <file>] [-HowTo <file>] [-Out <folder>]
# The version is app\Cargo.toml's. A version without "-" (2.0.0) is the final shape: FastViewer-<v>.zip with
# FastViewer.exe at its root. A beta (2.0.0-beta.4): FastViewer2-<v>.zip with FastViewer2.exe, as the betas were.
# Stops at the first problem (exit 1).
param([switch]$NoBuild, [string]$Exe = '', [string]$WhatsNew = '', [string]$HowTo = '', [string]$Out = '')
$ErrorActionPreference = 'Stop'
$F = Split-Path $PSScriptRoot -Parent
function Stop-Release($why) { Write-Host "RELEASE STOPPED: $why" -ForegroundColor Red; exit 1 }
$v = (Select-String -Path (Join-Path $F 'app\Cargo.toml') -Pattern '^version\s*=\s*"(.+)"' | Select-Object -First 1).Matches[0].Groups[1].Value
$final = -not $v.Contains('-')
if ($env:FV_VERSION) { Stop-Release "FV_VERSION is set ($env:FV_VERSION): that makes test builds only" }
"FastViewer $v ($(if ($final) { 'final' } else { 'beta' }))"

# 1. the licence file built into the exe (and written beside it after an update)
& (Join-Path $PSScriptRoot 'make-licences.ps1')
if ($LASTEXITCODE) { Stop-Release 'make-licences failed' }

# 2. build (path remapping in app\.cargo\config.toml; build.rs fails without rc.exe)
if ($Exe) { $exe = (Resolve-Path $Exe).Path; $NoBuild = $true } else { $exe = Join-Path $F 'app\target\release\FastViewer2.exe' }
if (-not $NoBuild) {
  Push-Location (Join-Path $F 'app')
  cargo build --release --offline
  $code = $LASTEXITCODE
  Pop-Location
  if ($code) { Stop-Release 'the build failed' }
}

# 3. the exe: no user name / private path / private word, version resource = $v, icon
& (Join-Path $PSScriptRoot 'check-exe.ps1') $exe -Version $v
if ($LASTEXITCODE) { Stop-Release 'check-exe found a problem (see above)' }

# 4. keep exe + pdb locally (error reports point into them)
$keep = Join-Path $F "releases\$v"
New-Item -ItemType Directory -Force $keep | Out-Null
Copy-Item $exe $keep -Force
Copy-Item ([IO.Path]::ChangeExtension($exe, '.pdb')) $keep -Force

# 5. the zip
$exeName = if ($final) { 'FastViewer.exe' } else { 'FastViewer2.exe' }
$zipName = if ($final) { "FastViewer-$v.zip" } else { "FastViewer2-$v.zip" }
if (-not $Out) { $Out = if ($final) { Join-Path $F "releases\$v\zip" } else { Join-Path $F "..\FastViewer2-beta\beta.$($v.Split('.')[-1])" } }
if (-not $WhatsNew) { $WhatsNew = if ($final) { Join-Path $F "release-texts\What's new.txt" } else { Join-Path $Out "What's new.txt" } }
if (-not $HowTo) { $HowTo = Join-Path $F 'release-texts\How to use FastViewer.txt' }
foreach ($t in $WhatsNew, $HowTo) { if (-not (Test-Path -LiteralPath $t)) { Stop-Release "missing text: $t" } }
if (-not (Select-String -LiteralPath $WhatsNew -SimpleMatch $v -Quiet)) { Stop-Release "What's new doesn't mention $v ($WhatsNew)" }
New-Item -ItemType Directory -Force $Out | Out-Null
$zip = Join-Path $Out $zipName
if (Test-Path $zip) { Remove-Item $zip }
Add-Type -AssemblyName System.IO.Compression, System.IO.Compression.FileSystem
$files = [ordered]@{
  $exeName = $exe
  "What's new.txt" = $WhatsNew
  'How to use FastViewer.txt' = $HowTo
  'Third-party licences.txt' = (Join-Path $F 'app\res\licences\Third-party licences.txt')
  'LICENSE.txt' = (Join-Path $F 'app\res\licences\LICENSE.txt')
}
$z = [IO.Compression.ZipFile]::Open($zip, 'Create')
try {
  foreach ($k in $files.Keys) { [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile($z, $files[$k], $k, 'Optimal') }
} finally { $z.Dispose() }

# 6. the zip as the updaters read it: the exe at the root by its full name, no second FastViewer*.zip beside it,
#    no FastViewer2.exe in a final zip (a beta would take that one and the download doubles), no private text inside
$z = [IO.Compression.ZipFile]::OpenRead($zip)
$names = $z.Entries | ForEach-Object FullName
$z.Dispose()
if ($names -notcontains $exeName) { Stop-Release "$exeName is not at the zip's root" }
if ($final -and ($names -contains 'FastViewer2.exe')) { Stop-Release 'a final zip must not hold FastViewer2.exe' }
$others = @(Get-ChildItem $Out -Filter 'FastViewer*.zip' | Where-Object Name -ne $zipName)
if ($others.Count) { Stop-Release "another FastViewer*.zip in $Out ($($others.Name -join ', ')): only one may go on the release" }
$words = @($env:USERNAME, $env:USERPROFILE) + @(Get-Content (Join-Path $PSScriptRoot 'private-words.txt') -ErrorAction SilentlyContinue | Where-Object { $_ -and -not $_.StartsWith('#') })
foreach ($k in $files.Keys) {
  if ($k -like '*.exe') { continue }
  $text = [IO.File]::ReadAllText($files[$k])
  foreach ($w in $words) {
    if ($w -and [regex]::IsMatch($text, "(?<![A-Za-z0-9])$([regex]::Escape($w))(?![A-Za-z0-9])", 'IgnoreCase')) { Stop-Release "$k holds a private text" }
  }
}
$sha = (Get-FileHash $zip -Algorithm SHA256).Hash.ToLower()
""
"zip: $zip"
"     $((Get-Item $zip).Length) bytes, SHA-256 $sha"
"     $($names -join ', ')"
"kept: $keep (exe + pdb)"
""
"Still to do by hand (nothing here was published):"
if ($final) {
  "  - GitHub: tag v$v, a NORMAL release (not pre-release: 1.33 skips those), 'Set as latest' OFF"
  "    (1.33 reads the whole list; 1.32.1 and older read 'latest' and so still get 1.33.0 first)."
  "  - Upload only $zipName (no second FastViewer*.zip). Release text = What's new's $v part."
  "  - Bring tests\path133.py's NEW up to $v and run it once against this zip on a local stand-in."
} else {
  "  - GitHub: tag v$v, PRE-RELEASE; upload $zipName (no second FastViewer*.zip)$(if (Test-Path (Join-Path $Out 'fvdict-data-2.zip')) { ' and fvdict-data-2.zip, the word dictionary (addon_dl.rs downloads it from this release)' })."
}
