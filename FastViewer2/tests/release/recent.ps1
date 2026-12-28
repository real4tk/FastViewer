# READINESS S8: a recent.txt with one line that isn't UTF-8 (an ANSI "é", as one byte) must keep every line.
# Hidden and silent; the file is a scratch copy (--recent), never the user's. Runs the fix, then --recent-old (FAILS).
#   .\tests\release\recent.ps1
$T = Split-Path $PSScriptRoot -Parent
$runops = Join-Path $T 'ops\run-ops.ps1'
$utf8 = New-Object Text.UTF8Encoding $false
foreach ($case in @(@('recent', @()), @('recent-old', @('--recent-old')))) {
  $d = Join-Path $env:TEMP "fv2-$($case[0])"
  if (Test-Path $d) { Remove-Item -Recurse -Force $d }
  New-Item -ItemType Directory -Force $d | Out-Null
  $r = Join-Path $d 'recent.txt'
  $b = New-Object System.Collections.Generic.List[byte]
  foreach ($n in 'IMG_1002.jpg', 'IMG_1003.jpg') { $b.AddRange($utf8.GetBytes((Join-Path $T "photos\$n") + "`r`n")) }
  $b.AddRange($utf8.GetBytes('C:\made-up\caf')); $b.Add(0xE9); $b.AddRange($utf8.GetBytes(".jpg`r`n"))
  $b.AddRange($utf8.GetBytes((Join-Path $T 'photos\IMG_1004.jpg') + "`r`n"))
  [IO.File]::WriteAllBytes($r, $b.ToArray())
  $line = & $runops -Ops 'rel-recent' -Out "rel-$($case[0])" -More (@('--sandbox', '--no-beta-card', '--recent', "`"$r`"") + $case[1]) -Timeout 40
  Start-Sleep -Milliseconds 800
  $after = [IO.File]::ReadAllLines($r, $utf8)
  $ok = ($after.Count -eq 5) -and ($after -contains ('C:\made-up\caf' + [char]0xE9 + '.jpg'))
  "$($case[0]): $(if ($ok) { 'ok' } else { 'FAILED' }) ($($after.Count) lines: $(($after | ForEach-Object { Split-Path $_ -Leaf }) -join ', ')) | $line"
}
