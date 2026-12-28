# Checks a FastViewer exe before it is published (READINESS B7, S12, B13). Exit code 0 = fine, 1 = a problem.
#   .\tools\check-exe.ps1 <exe> [-Version 2.0.0-beta.4]
# - no Windows user name in it (this PC's, read from the environment: never written in this file), as text or UTF-16,
#   also not in its short 8.3 form, and no path of the user's profile
# - no private look name (the names in tools\private-words.txt, one per line; that file is private: the public export
#   leaves it out, and the check then only does the rest)
# - the version resource: ProductName "FastViewer", ProductVersion = -Version (when given), and an icon
param([Parameter(Mandatory)][string]$Exe, [string]$Version = '')
$ErrorActionPreference = 'Stop'
$bytes = [IO.File]::ReadAllBytes((Resolve-Path $Exe))
$latin = [Text.Encoding]::GetEncoding(28591).GetString($bytes)   # one char per byte
$utf16 = [Text.Encoding]::Unicode.GetString($bytes)
$utf16b = [Text.Encoding]::Unicode.GetString($bytes, 1, $bytes.Length - 1)  # odd offsets too
$bad = @()
function Find-Text([string]$what, [string]$label) {
  if (-not $what) { return }
  foreach ($t in @($latin, $utf16, $utf16b)) {
    $n = ([regex]::Matches($t, [regex]::Escape($what), 'IgnoreCase')).Count
    if ($n) { $script:bad += "$label found $n times"; return }
  }
}
$user = $env:USERNAME
Find-Text $user 'the Windows user name'
Find-Text $env:USERPROFILE 'the user profile path'
# the 8.3 short form of the profile folder (C:\Users\ABCDEF~1)
$fso = New-Object -ComObject Scripting.FileSystemObject
$short = $fso.GetFolder($env:USERPROFILE).ShortPath
if ($short -ne $env:USERPROFILE) { Find-Text (Split-Path $short -Leaf) 'the short user folder name' }
$words = Join-Path $PSScriptRoot 'private-words.txt'
if (Test-Path $words) {
  foreach ($w in Get-Content $words) {
    $w = $w.Trim()
    if (-not $w -or $w.StartsWith('#')) { continue }
    # a private word as a word of its own (the GitHub account name real4tk is public and allowed)
    foreach ($t in @($latin, $utf16, $utf16b)) {
      # (only inside a run of text: a short word can also be spelled by chance by machine code, e.g. the bytes of a
      # call instruction "ff 15 34 74 6b 00"; real text sits among at least 3 more printable characters)
      $n = @([regex]::Matches($t, "[\x20-\x7E]*(?<![A-Za-z0-9])$([regex]::Escape($w))(?![A-Za-z0-9])[\x20-\x7E]*", 'IgnoreCase') | Where-Object { $_.Length -ge $w.Length + 3 }).Count
      if ($n) { $bad += "a private word ($($w.Length) letters, line of private-words.txt) found $n times"; break }
    }
  }
}
$vi = (Get-Item $Exe).VersionInfo
if ($vi.ProductName -ne 'FastViewer') { $bad += "ProductName is '$($vi.ProductName)', not FastViewer (no version resource: rc.exe missing?)" }
if ($Version -and $vi.ProductVersion -ne $Version) { $bad += "ProductVersion is '$($vi.ProductVersion)', not $Version" }
# the icon: a group icon resource (RT_GROUP_ICON = 14) named 1, read with the exe loaded as data only
Add-Type -Namespace FvCheck -Name Res -MemberDefinition @'
[DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)] public static extern IntPtr LoadLibraryExW(string f, IntPtr h, uint flags);
[DllImport("kernel32.dll", SetLastError = true)] public static extern IntPtr FindResourceW(IntPtr m, IntPtr name, IntPtr type);
[DllImport("kernel32.dll")] public static extern bool FreeLibrary(IntPtr m);
'@
$m = [FvCheck.Res]::LoadLibraryExW((Resolve-Path $Exe).Path, [IntPtr]::Zero, 0x22)   # AS_DATAFILE | AS_IMAGE_RESOURCE
if ($m -eq [IntPtr]::Zero) { $bad += 'could not read its resources' }
else {
  if ([FvCheck.Res]::FindResourceW($m, [IntPtr]1, [IntPtr]14) -eq [IntPtr]::Zero) { $bad += 'no icon (group icon 1)' }
  [void][FvCheck.Res]::FreeLibrary($m)
}
$size = (Get-Item $Exe).Length
if ($bad.Count) {
  "check-exe: $Exe ($size bytes): PROBLEMS"
  $bad | ForEach-Object { "  - $_" }
  exit 1
}
"check-exe: $Exe ($size bytes, $($vi.ProductName) $($vi.ProductVersion)): ok (no user name, profile path, short name or private word; version resource and icon there)"
exit 0
