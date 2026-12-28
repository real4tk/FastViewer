# READINESS S11: 2.0 asks a left-over 1.x background copy to quit (1.x's own "\0quit" through its pipe) and deletes
# 1.33's download folder after the update from 1.x. A stand-in 1.x: a mutex and a pipe server under a made-up name
# (--v1-id; never the real 1.x's names), and a scratch "temp" folder (--temp-dir). Then --v1-quit-old (must FAIL).
# Hidden and silent.
#   .\tests\release\v1quit.ps1
$T = Split-Path $PSScriptRoot -Parent
$runops = Join-Path $T 'ops\run-ops.ps1'
foreach ($case in @(@('v1quit', @()), @('v1quit-old', @('--v1-quit-old')))) {
  $id = 'fv2test-v1-' + [guid]::NewGuid().ToString('N').Substring(0, 8)
  $tmp = Join-Path $env:TEMP "fv2-$($case[0])"
  if (Test-Path $tmp) { Remove-Item -Recurse -Force $tmp }
  $dl = Join-Path $tmp ('FastViewer-update-' + [guid]::NewGuid().ToString('N'))
  New-Item -ItemType Directory -Force $dl | Out-Null
  Set-Content (Join-Path $dl 'update.zip') 'stand-in'
  $mutex = New-Object System.Threading.Mutex($true, "Local\$id")
  $pipe = New-Object System.IO.Pipes.NamedPipeServerStream("$id-open", 'In', 1, 'Byte', 'Asynchronous', 4096, 4096)  # (as 1.x's own pipe: a 4096-byte buffer)
  $wait = $pipe.WaitForConnectionAsync()
  try {
    $line = & $runops -Ops 'rel-v1quit' -Out "rel-$($case[0])" -More (@('--sandbox', '--no-beta-card', '--from-1x', '--v1-id', $id, '--temp-dir', "`"$tmp`"") + $case[1]) -Timeout 40
    $got = ''
    if ($wait.Wait(500)) {
      $buf = New-Object byte[] 16
      $n = $pipe.Read($buf, 0, 16)
      $got = [Text.Encoding]::UTF8.GetString($buf, 0, $n).Replace([string][char]0, '\0')
    }
  } finally { $pipe.Dispose(); $mutex.ReleaseMutex(); $mutex.Dispose() }
  $ok = ($got -eq '\0quit') -and -not (Test-Path $dl)
  "$($case[0]): $(if ($ok) { 'ok' } else { 'FAILED' }) (1.x got '$got', download folder left: $(Test-Path $dl)) | $line"
}
