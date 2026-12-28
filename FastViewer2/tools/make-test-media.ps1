# Makes the test media the public tests use, from nothing (ffmpeg's test patterns and tones; no real photos or clips):
#   tests\photos\IMG_1001.jpg ... IMG_1005.jpg   12 MP test patterns
#   tests\subs\b_clip.mp4 + b_clip.vtt            a 7 s clip (pattern + quiet tone) with two WebVTT lines
#   tests\release\gifok\a_64.gif                  a small animated GIF
#   tests\release\gif\b_header_12000.gif          the same GIF whose header claims a 12000 x 12000 canvas (READINESS B1)
#   .\tools\make-test-media.ps1 [-Tests <tests folder>]   (needs ffmpeg on PATH)
param([string]$Tests = '')
$ErrorActionPreference = 'Stop'
if (-not $Tests) { $Tests = Join-Path (Split-Path $PSScriptRoot -Parent) 'tests' }
$ff = (Get-Command ffmpeg -ErrorAction SilentlyContinue).Source
if (-not $ff) { throw 'ffmpeg is not on PATH (winget install Gyan.FFmpeg)' }
function Invoke-FF { & $ff -hide_banner -loglevel error -y @args; if ($LASTEXITCODE) { throw "ffmpeg failed: $args" } }
foreach ($d in 'photos', 'subs', 'release\gif', 'release\gifok') { New-Item -ItemType Directory -Force (Join-Path $Tests $d) | Out-Null }
$patterns = @('testsrc2', 'smptehdbars', 'rgbtestsrc', 'mandelbrot', 'testsrc')
for ($i = 0; $i -lt $patterns.Count; $i++) {
  $f = Join-Path $Tests ("photos\IMG_{0}.jpg" -f (1001 + $i))
  Invoke-FF -f lavfi -i "$($patterns[$i])=size=4032x3024:rate=1" '-frames:v' 1 '-q:v' 3 $f
}
$clip = Join-Path $Tests 'subs\b_clip.mp4'
Invoke-FF -f lavfi -i 'testsrc2=size=1280x720:rate=30:duration=7' -f lavfi -i 'sine=frequency=440:duration=7:sample_rate=48000' '-filter:a' 'volume=0.1' '-c:v' libx264 -pix_fmt yuv420p '-c:a' aac -shortest $clip
$vtt = "WEBVTT`r`n`r`n00:00.500 --> 00:02.000`r`nHello there`r`n`r`n00:04.000 --> 00:06.000`r`n<i>Second</i> line`r`n"
[IO.File]::WriteAllText((Join-Path $Tests 'subs\b_clip.vtt'), $vtt, (New-Object Text.UTF8Encoding $false))
$gif = Join-Path $Tests 'release\gifok\a_64.gif'
Invoke-FF -f lavfi -i 'testsrc=size=64x64:rate=10:duration=2' $gif
# the logical screen size (bytes 6-9, little endian) says 12000 x 12000; the frames stay 64 x 64
$b = [IO.File]::ReadAllBytes($gif)
$b[6] = 0xE0; $b[7] = 0x2E; $b[8] = 0xE0; $b[9] = 0x2E
[IO.File]::WriteAllBytes((Join-Path $Tests 'release\gif\b_header_12000.gif'), $b)
"test media made in $Tests"
