# The public source of FastViewer 2 as a FRESH folder made from an allow-list (READINESS B8): only what is named here
# is copied, so nothing private can slip in, and the working folders keep their history. Pushes nothing.
#   .\tools\export-public.ps1 [-To <folder>]     default: <Desktop\claude>\FastViewer-public
# Never copied: HANDOFF / audit / plan notes, tests\user-shots, any test media (the export makes its own with
# tools\make-test-media.ps1), the libraries' tests (FastViewer2-migrate's use copies of real settings), settings,
# looks, tools\private-words.txt, tools\scrub-old-beta.py, app\.cargo\config.toml (a plain one is written instead).
# Then every text file is scanned for this PC's user name and profile path, an e-mail address, the private words and
# absolute user paths; any hit stops the export. EXPORT-MANIFEST.txt lists what is in it.
param([string]$To = '')
$ErrorActionPreference = 'Stop'
$F = Split-Path $PSScriptRoot -Parent          # ...\FastViewer2
$C = Split-Path $F -Parent                     # the folder holding FastViewer2 and its libraries
if (-not $To) { $To = Join-Path $C 'FastViewer-public' }
if (Test-Path $To) {
  # only a folder this script made (it has the manifest) is replaced
  if (-not (Test-Path (Join-Path $To 'EXPORT-MANIFEST.txt'))) { throw "$To exists and is not an earlier export: choose another -To" }
  Remove-Item -Recurse -Force $To
}
New-Item -ItemType Directory -Force $To | Out-Null
# (marks the folder as this script's from the start: a run stopped half-way can be run again)
'(export in progress)' | Set-Content (Join-Path $To 'EXPORT-MANIFEST.txt')
# (PowerShell names ignore case: the parameters must not be called $to / $f, which are the script's $To / $F)
function Copy-Allowed([string]$fromRel, [string]$toRel, [string[]]$include = @('*')) {
  $src = Join-Path $C $fromRel
  $dst = Join-Path $To $toRel
  if (-not [IO.Path]::IsPathRooted($dst)) { throw "not a full path: $dst" }
  if (-not (Test-Path $src)) { throw "missing: $src" }
  if ((Get-Item $src).PSIsContainer) {
    # (-Include filters only when it recurses; every allowed folder is copied with its sub-folders)
    $items = Get-ChildItem $src -File -Recurse -Include $include
    foreach ($i in $items) {
      $rel = $i.FullName.Substring($src.Length).TrimStart('\')
      $d = Join-Path $dst $rel
      New-Item -ItemType Directory -Force (Split-Path $d) | Out-Null
      Copy-Item $i.FullName $d
    }
  } else {
    New-Item -ItemType Directory -Force (Split-Path $dst) | Out-Null
    Copy-Item $src $dst
  }
}
# --- the app
foreach ($n in 'Cargo.toml', 'Cargo.lock', 'build.rs') { Copy-Allowed "FastViewer2\app\$n" "FastViewer2\app\$n" }
Copy-Allowed 'FastViewer2\app\src' 'FastViewer2\app\src' @('*.rs')
Copy-Allowed 'FastViewer2\app\fonts' 'FastViewer2\app\fonts' @('*.ttf', '*.txt')
Copy-Allowed 'FastViewer2\app\res\FastViewer2.ico' 'FastViewer2\app\res\FastViewer2.ico'
Copy-Allowed 'FastViewer2\app\res\licences' 'FastViewer2\app\res\licences' @('*.txt')
New-Item -ItemType Directory -Force (Join-Path $To 'FastViewer2\app\.cargo') | Out-Null
@"
[target.x86_64-pc-windows-msvc]
# A static C runtime: FastViewer.exe needs no Visual C++ redistributable.
# Releases also pass --remap-path-prefix=<your folders>=src so the builder's paths don't end up in the exe
# (tools\check-exe.ps1 checks for the builder's user name).
rustflags = ["-C", "target-feature=+crt-static"]
"@ | Set-Content -Encoding utf8 (Join-Path $To 'FastViewer2\app\.cargo\config.toml')
# --- the six libraries (each crate's own folder only: Cargo.toml, src, the language catalog)
foreach ($lib in 'FastViewer2-engine\engine', 'FastViewer2-captions\captions', 'FastViewer2-system\system', 'FastViewer2-languages\lang', 'FastViewer2-health\health', 'FastViewer2-migrate\migrate') {
  Copy-Allowed "$lib\Cargo.toml" "$lib\Cargo.toml"
  Copy-Allowed "$lib\src" "$lib\src" @('*.rs')
}
# (word practice, 24 Dec 2026: the lib only. Its tests\ and pictures\ hold a clip of an episode: never copied)
Copy-Allowed 'FastViewer2-practice\practice\Cargo.toml' 'FastViewer2-practice\practice\Cargo.toml'
Copy-Allowed 'FastViewer2-practice\practice\src' 'FastViewer2-practice\practice\src' @('*.rs', 'glosses.txt')
Copy-Allowed 'FastViewer2-languages\lang\catalog' 'FastViewer2-languages\lang\catalog' @('*.txt')
# fvsys (FastViewer2-system's command-line tool) makes "Third-party licences.txt"; a workspace of its own here
Copy-Allowed 'FastViewer2-system\tool\Cargo.toml' 'FastViewer2-system\tool\Cargo.toml'
Copy-Allowed 'FastViewer2-system\tool\src' 'FastViewer2-system\tool\src' @('*.rs')
Copy-Allowed 'FastViewer2-system\Cargo.lock' 'FastViewer2-system\Cargo.lock'
"[workspace]`r`nmembers = [""system"", ""tool""]`r`nresolver = ""3""`r`n" | Set-Content -Encoding utf8 (Join-Path $To 'FastViewer2-system\Cargo.toml')
# --- tools and tests (made-up media only)
foreach ($t in 'release.ps1', 'check-exe.ps1', 'make-licences.ps1', 'make-test-media.ps1', 'export-public.ps1') { Copy-Allowed "FastViewer2\tools\$t" "FastViewer2\tools\$t" }
Copy-Allowed 'FastViewer2\tests\ops\run-ops.ps1' 'FastViewer2\tests\ops\run-ops.ps1'
Copy-Allowed 'FastViewer2\tests\run3.ps1' 'FastViewer2\tests\run3.ps1'
Copy-Allowed 'FastViewer2\tests\ops' 'FastViewer2\tests\ops' @('rel-*.ops')
Copy-Allowed 'FastViewer2\tests\release' 'FastViewer2\tests\release' @('*.ps1', '*.py')
# the tests' Custom look: a made-up one (a black accent on Halo, the case the code handles specially)
New-Item -ItemType Directory -Force (Join-Path $To 'FastViewer2\tests\looks') | Out-Null
"FastViewer look`r`nname=Sample`r`nbase=Halo`r`nDark.Accent=#000000`r`nDark.AccentText=#FFFFFF`r`nroundness=12`r`n" | Set-Content -Encoding utf8 -NoNewline (Join-Path $To 'FastViewer2\tests\looks\sample.fvlook')
foreach ($s in 'FastViewer2\tests\ops\run-ops.ps1', 'FastViewer2\tests\run3.ps1') {
  $p = Join-Path $To $s
  $t = [IO.File]::ReadAllText($p)
  $t = [regex]::Replace($t, "looks\\[A-Za-z0-9-]+\.fvlook", 'looks\sample.fvlook')
  $t = [regex]::Replace($t, "\[string\]\`$Look = '[^']*'", "[string]`$Look = 'sample'")
  $t = [regex]::Replace($t, "(?m)^# The Custom look is .*\r?\n(# .*\r?\n)?", "# The Custom look is tests\looks\sample.fvlook (made up: a black accent on Halo).`r`n")
  [IO.File]::WriteAllText($p, $t, (New-Object Text.UTF8Encoding $false))
}
& (Join-Path $PSScriptRoot 'make-test-media.ps1') -Tests (Join-Path $To 'FastViewer2\tests')
# --- texts
Copy-Allowed 'FastViewer2\FEATURES.md' 'FastViewer2\FEATURES.md'
Copy-Allowed "FastViewer2\release-texts" 'FastViewer2\release-texts' @('*.txt')
Copy-Allowed 'FastViewer2\app\res\licences\LICENSE.txt' 'LICENSE.txt'
Copy-Allowed 'FastViewer2\tools\README-public.md' 'README.md'
@"
# build output and local files
target/
target-*/
*.pdb
tests/results/
releases/
"@ | Set-Content -Encoding utf8 (Join-Path $To '.gitignore')

# --- the scan: any hit stops the export
$words = @($env:USERNAME, $env:USERPROFILE, $env:COMPUTERNAME) + @(Get-Content (Join-Path $PSScriptRoot 'private-words.txt') -ErrorAction SilentlyContinue | Where-Object { $_ -and -not $_.StartsWith('#') })
$fso = New-Object -ComObject Scripting.FileSystemObject
$words += Split-Path $fso.GetFolder($env:USERPROFILE).ShortPath -Leaf
$hits = @()
foreach ($file in Get-ChildItem $To -File -Recurse) {
  if ($file.Extension -in '.jpg', '.mp4', '.gif', '.ttf', '.ico', '.lock') { continue }
  $t = [IO.File]::ReadAllText($file.FullName)
  $rel = $file.FullName.Substring($To.Length + 1)
  foreach ($w in $words | Where-Object { $_ } | Select-Object -Unique) {
    if ([regex]::IsMatch($t, "(?<![A-Za-z0-9])$([regex]::Escape($w))(?![A-Za-z0-9])", 'IgnoreCase')) { $hits += "$rel : a private word or this PC's name" }
  }
  foreach ($m in [regex]::Matches($t, '[A-Za-z0-9._%+-]+@[A-Za-z0-9-]+\.[A-Za-z]{2,}')) {
    if ($m.Value -notmatch '@(example\.|noreply|evil\.com)' ) { $hits += "$rel : an e-mail address-like text '$($m.Value)'" }
  }
  foreach ($m in [regex]::Matches($t, '(?i)[A-Z]:\\Users\\([^\\"''\s]+)')) {
    # (made-up names in comments and tests)
    if ($m.Groups[1].Value -notmatch '^(x|Someone|Bob Smith|Bob|ABCDEF~1|Abc|Public|[^\x00-\x7F])') { $hits += "$rel : a user path '$($m.Value)'" }
  }
}
# licence texts quote their authors' addresses: those are public and stay
$hits = @($hits | Where-Object { $_ -notmatch '^(FastViewer2\\app\\res\\licences\\|FastViewer2\\app\\fonts\\)' -or $_ -notmatch 'e-mail' })
if ($hits.Count) {
  'EXPORT STOPPED: private text found'
  $hits | Select-Object -Unique | ForEach-Object { "  $_" }
  exit 1
}
$list = Get-ChildItem $To -File -Recurse | Sort-Object FullName | ForEach-Object { '{0,10}  {1}' -f $_.Length, $_.FullName.Substring($To.Length + 1) }
$head = "FastViewer public export, made $(Get-Date -Format 'yyyy-MM-dd HH:mm') by tools\export-public.ps1 (allow-list; not pushed anywhere)`r`n$($list.Count) files`r`n"
[IO.File]::WriteAllText((Join-Path $To 'EXPORT-MANIFEST.txt'), $head + ($list -join "`r`n") + "`r`n", (New-Object Text.UTF8Encoding $false))
"exported to $To : $($list.Count) files, scan clean"
