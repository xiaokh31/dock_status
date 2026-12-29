# 在真实的 Windows 桌面上运行 exe，确认看板在图标后面、画面正常、内存不高、退出后不留窗口
param([Parameter(Mandatory)][string]$Exe)
$ErrorActionPreference = 'Stop'

Add-Type -AssemblyName System.Drawing
Add-Type @'
using System;
using System.Runtime.InteropServices;
using System.Text;
public static class W {
  [StructLayout(LayoutKind.Sequential)] public struct R { public int L, T, Rt, B; }
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindowEx(IntPtr p, IntPtr a, string c, IntPtr t);
  [DllImport("user32.dll")] public static extern IntPtr GetWindow(IntPtr h, uint c);
  [DllImport("user32.dll")] public static extern IntPtr GetAncestor(IntPtr h, uint f);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out R r);
  [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr h, StringBuilder s, int n);
  public static string Class(IntPtr h) { var s = new StringBuilder(64); GetClassName(h, s, 64); return s.ToString(); }
  [DllImport("user32.dll")] static extern IntPtr GetDesktopWindow();
  delegate bool Each(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] static extern bool EnumChildWindows(IntPtr p, Each e, IntPtr l);
  public static IntPtr Child(string c) { IntPtr f = IntPtr.Zero; EnumChildWindows(GetDesktopWindow(), (h, l) => { if (Class(h) != c) return true; f = h; return false; }, IntPtr.Zero); return f; }
}
'@
[void][W]::SetProcessDPIAware()

function Note($text) { Write-Host "::notice title=smoke::$text" }
function Assert($ok, $text) { if (-not $ok) { Write-Host "::error title=smoke::$text"; exit 1 } }

$zero = [IntPtr]::Zero
Note "Windows $([Environment]::OSVersion.Version)"
if ([W]::FindWindowEx($zero, $zero, 'Progman', $zero) -eq $zero) { Start-Process explorer.exe; Start-Sleep 15 }
Assert ([W]::FindWindowEx($zero, $zero, 'Progman', $zero) -ne $zero) '没有桌面 (Progman)'

# 测试时不要自动更新
New-Item -Force 'HKCU:\Software\BestarDock' | Out-Null
Set-ItemProperty 'HKCU:\Software\BestarDock' AutoUpdate '0'
$app = Start-Process $Exe -PassThru
Start-Sleep 15
Assert (-not $app.HasExited) '程序已经退出'

$board = [W]::Child('BestarDockBoard')
Assert ($board -ne $zero) '没有找到看板窗口'
$parent = [W]::GetAncestor($board, 1)
$chain = @(); $h = [W]::GetWindow($board, 0)
while ($h -ne $zero) { $chain += [W]::Class($h); $h = [W]::GetWindow($h, 2) }
$r = New-Object W+R; [void][W]::GetWindowRect($board, [ref]$r)
Note "parent=$([W]::Class($parent)) order=$($chain -join '>') rect=$($r.L),$($r.T),$($r.Rt),$($r.B)"
Assert ([W]::Class($parent) -in 'WorkerW', 'Progman') '看板不在桌面层'
Assert ([W]::IsWindowVisible($board)) '看板不可见'
if ([W]::Class($parent) -eq 'Progman') {
  Assert ($chain.IndexOf('SHELLDLL_DefView') -lt $chain.IndexOf('BestarDockBoard')) '看板挡住了图标'
  if ($chain -contains 'WorkerW') { Assert ($chain.IndexOf('BestarDockBoard') -lt $chain.IndexOf('WorkerW')) '看板在壁纸后面' }
}

# 收起其他窗口，截屏看颜色
(New-Object -ComObject Shell.Application).MinimizeAll(); Start-Sleep 3
$bmp = New-Object Drawing.Bitmap ($r.Rt - $r.L), ($r.B - $r.T)
[Drawing.Graphics]::FromImage($bmp).CopyFromScreen($r.L, $r.T, 0, 0, $bmp.Size)
$bmp.Save("$PWD\screen.png")
$seen = @{}; $total = 0
for ($x = 0; $x -lt $bmp.Width; $x += 8) { for ($y = 0; $y -lt $bmp.Height; $y += 8) {
  $c = $bmp.GetPixel($x, $y).Name.Substring(2); $seen[$c] = 1 + $seen[$c]; $total++ } }
$share = { param($c) [int](100 * $seen[$c] / $total) }
$tiles = (& $share 'c92a2a') + (& $share 'f7be16') + (& $share '14733f')
Note "ink=$(& $share '14181d')% tiles=$tiles% (red=$(& $share 'c92a2a') yellow=$(& $share 'f7be16') green=$(& $share '14733f'))"
Assert ($tiles -gt 40) '屏幕上看不到在线的看板'

$cpu = $app.TotalProcessorTime; Start-Sleep 20; $app.Refresh()
$mb = { param($n) [math]::Round($n / 1MB, 1) }
Note "private=$(& $mb $app.PrivateMemorySize64)MB workingset=$(& $mb $app.WorkingSet64)MB cpu20s=$([int]($app.TotalProcessorTime - $cpu).TotalMilliseconds)ms"
Assert ($app.WorkingSet64 -lt 60MB) '占用内存太多'

# 资源管理器重启后，看板要自己回来
Stop-Process -Name explorer -Force; Start-Sleep 5
if (-not (Get-Process explorer -ErrorAction SilentlyContinue)) { Start-Process explorer.exe }
Start-Sleep 25
$board = [W]::Child('BestarDockBoard')
Assert ($board -ne $zero -and [W]::IsWindowVisible($board)) '资源管理器重启后看板没有回来'

[void][W]::PostMessage([W]::FindWindowEx($zero, $zero, 'BestarDockController', $zero), 0x10, $zero, $zero)
Assert ($app.WaitForExit(5000)) '不能正常退出'
Assert ([W]::Child('BestarDockBoard') -eq $zero) '退出后窗口还在'
Note 'all passed'
