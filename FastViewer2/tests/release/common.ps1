# Shared by visible-batch.ps1 and aside-batch.ps1 (28 Dec 2026).
# The load: how busy the processor is, all programs together. A smoothness result from a busy PC is no fault of the app:
# it is noted beside every result, and such a test is run again when the PC is quiet.
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class Load {
  [DllImport("kernel32.dll")] static extern bool GetSystemTimes(out long idle, out long kernel, out long user);
  static long i0, t0;
  static void Now(out long i, out long t) { long k, u; GetSystemTimes(out i, out k, out u); t = k + u; }
  public static void Start() { Now(out i0, out t0); }
  // % since Start, or since the last call
  public static int Look() { long i, t; Now(out i, out t); double d = Math.Max(1, t - t0); int r = (int)Math.Round(100 * (1 - (i - i0) / d)); i0 = i; t0 = t; return r; }
}
'@ -ErrorAction Stop
# the load without a test of ours, over two seconds
function Get-Load { [Load]::Start(); Start-Sleep 2; [Load]::Look() }
# One visible test at a time, whichever batch it is of. (A program that ends lets it go by itself.)
$script:turn = New-Object System.Threading.Mutex($false, 'Local\FastViewer2-visible-test')
function Take-Turn([int]$ms = 0) { try { $script:turn.WaitOne($ms) } catch [System.Threading.AbandonedMutexException] { $true } }
function Give-Turn { try { $script:turn.ReleaseMutex() } catch { } }
