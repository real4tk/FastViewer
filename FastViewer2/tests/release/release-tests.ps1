# The release-blocker round's tests (READINESS.md, 19 Dec 2026): every fix's ops test on the new build, then again with
# its --x-old flag, which must FAIL (or crash / time out). Hidden and silent like every ops run.
#   .\tests\release\release-tests.ps1 [-Only rel-gif,rel-warp]   -> one line per run; results in tests\results\ops\<name>
param([string]$Only = '')
$T = Split-Path $PSScriptRoot -Parent
$R = $PSScriptRoot
$photos = Join-Path $T 'photos'
$runs = @(
  # name, start file, settings lines, old flag(s), extra args, timeout s, [fresh = no settings file at all]
  @('rel-resizefail', "$photos\IMG_1001.jpg", '', '--resize-fail-old', '', 60),
  @('rel-warp', "$photos\IMG_1001.jpg", '', '--no-warp-old', '--no-hw-gpu', 40),
  @('rel-gif', "$R\gif\b_header_12000.gif", '', '--gif-header-old', '', 60),
  @('rel-newuser', "$photos\IMG_1001.jpg", '', '--new-user-old', '--no-beta-card', 40, 'fresh'),
  @('rel-olduser', "$photos\IMG_1001.jpg", '', '', '--no-beta-card', 40),
  # S3: a step waiting for its crossfade, then a file opened by path in the same moment: the opened file stays
  @('rel-stepopen', "$photos\IMG_1001.jpg", 'fileTransition=Crossfade', '--pending-go-old', '--no-beta-card', 40)
)
$want = if ($Only) { $Only -split ',' } else { @() }
$runops = Join-Path $T 'ops\run-ops.ps1'
# 'fresh': an empty folder of its own per run (a brand-new user: no 1.x, 2.0 or beta settings)
function Get-Ini($r) {
  if ($r.Count -gt 6 -and $r[6] -eq 'fresh') {
    $d = Join-Path $env:TEMP ('fv2-fresh-' + [guid]::NewGuid().ToString('N').Substring(0, 8))
    New-Item -ItemType Directory -Force $d | Out-Null
    return (Join-Path $d 'settings.ini')
  }
  return ''
}
foreach ($r in $runs) {
  if ($want.Count -and -not ($want -contains $r[0])) { continue }
  $more = @('--sandbox') + $(if ($r[4]) { $r[4] -split ' ' } else { @() })
  & $runops -Ops $r[0] -File $r[1] -Set $r[2] -More $more -Timeout $r[5] -Ini (Get-Ini $r)
  if ($r[3]) { & $runops -Ops $r[0] -Out "$($r[0])-old" -File $r[1] -Set $r[2] -More ($more + ($r[3] -split ' ')) -Timeout $r[5] -Ini (Get-Ini $r) }
}
