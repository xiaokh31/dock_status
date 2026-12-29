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
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint f, int x, int y, uint d, IntPtr e);
  [DllImport("user32.dll")] public static extern void keybd_event(byte k, byte s, uint f, IntPtr e);
  [StructLayout(LayoutKind.Sequential)] public struct P { public int X, Y; }
  [DllImport("user32.dll")] public static extern IntPtr WindowFromPoint(P p);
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

# 仓库老板：会走动、能拖动、边上偷看、右键菜单、不挡别的窗口、显示桌面时还在
$boss = [W]::FindWindowEx($zero, $zero, 'BestarDockBoss', $zero)
function Where-Boss { $b = New-Object W+R; [void][W]::GetWindowRect($boss, [ref]$b); $b }
function On-Top { $b = Where-Boss; $p = New-Object W+P; $p.X = ($b.L + $b.Rt) / 2; $p.Y = ($b.T + $b.B) / 2; [W]::WindowFromPoint($p) -eq $boss }
function Save-Screen($name) {
  $shot = New-Object Drawing.Bitmap ($r.Rt - $r.L), ($r.B - $r.T)
  [Drawing.Graphics]::FromImage($shot).CopyFromScreen($r.L, $r.T, 0, 0, $shot.Size); $shot.Save("$PWD\$name.png") }
function Drag-Boss($x, $y) {
  $b = Where-Boss
  [void][W]::SetCursorPos(($b.L + $b.Rt) / 2, ($b.T + $b.B) / 2); Start-Sleep -Milliseconds 100
  [W]::mouse_event(2, 0, 0, 0, $zero); Start-Sleep -Milliseconds 200
  foreach ($i in 1..5) { [void][W]::SetCursorPos($x + 10 * (5 - $i), $y); [W]::mouse_event(1, 0, 0, 0, $zero); Start-Sleep -Milliseconds 60 } }
Assert ($boss -ne $zero -and [W]::IsWindowVisible($boss)) '没有找到仓库老板'
Assert (On-Top) '老板收不到鼠标'
$from = Where-Boss; $walked = $false
foreach ($i in 1..80) { Start-Sleep -Milliseconds 500; $b = Where-Boss; if ([math]::Abs($b.L - $from.L) + [math]::Abs($b.T - $from.T) -gt 40) { $walked = $true; break } }
Assert $walked '老板不走动'
Save-Screen 'screen-walk'

Drag-Boss 500 300; $b = Where-Boss; Save-Screen 'screen-drag'
Assert ($b.L -lt 500 -and $b.Rt -gt 500 -and $b.T -lt 300 -and $b.B -gt 300) "拖不动老板 $($b.L),$($b.T)"
[W]::mouse_event(4, 0, 0, 0, $zero); Start-Sleep 1; Save-Screen 'screen-say'
Drag-Boss 1 300; [W]::mouse_event(4, 0, 0, 0, $zero); Start-Sleep 4
$b = Where-Boss; Save-Screen 'screen-peek'
Note "peek rect=$($b.L),$($b.T),$($b.Rt),$($b.B)"
Assert ([W]::IsWindowVisible($boss) -and $b.L -eq $r.L -and ($b.Rt - $b.L) -lt ($b.B - $b.T)) '老板没有躲到左边偷看'

[void][W]::SetCursorPos(($b.L + $b.Rt) / 2, ($b.T + $b.B) / 2)
[W]::mouse_event(8, 0, 0, 0, $zero); [W]::mouse_event(16, 0, 0, 0, $zero); Start-Sleep 1
Save-Screen 'screen-menu'
$popup = [W]::FindWindowEx($zero, $zero, '#32768', $zero)
Assert ($popup -ne $zero -and [W]::IsWindowVisible($popup)) '右键没有打开菜单'
# 按两次向上键选中倒数第二项“关于”
foreach ($key in 0x26, 0x26, 0x0D) { [W]::keybd_event($key, 0, 0, $zero); [W]::keybd_event($key, 0, 2, $zero); Start-Sleep -Milliseconds 200 }
Start-Sleep 1; Save-Screen 'screen-about'
$about = [W]::FindWindowEx($zero, $zero, '#32770', [Runtime.InteropServices.Marshal]::StringToHGlobalUni('关于 About'))
Assert ($about -ne $zero) '没有打开“关于”'
[void][W]::PostMessage($about, 0x10, $zero, $zero); Start-Sleep 1

$pad = Start-Process notepad -WindowStyle Maximized -PassThru; Start-Sleep 4
Assert (-not (On-Top)) '老板挡住了别的窗口'
$shell = New-Object -ComObject Shell.Application
$shell.ToggleDesktop(); Start-Sleep 3
Save-Screen 'screen-desktop'
Assert (On-Top) '显示桌面后看不到老板'
$shell.ToggleDesktop(); Start-Sleep 3
Assert (-not (On-Top)) '恢复窗口后老板挡住了窗口'
Stop-Process -Id $pad.Id -Force -ErrorAction SilentlyContinue; Get-Process notepad -ErrorAction SilentlyContinue | Stop-Process -Force
Note "boss ok private=$(& $mb $app.PrivateMemorySize64)MB"

# 资源管理器重启后，看板要自己回来
Stop-Process -Name explorer -Force; Start-Sleep 5
if (-not (Get-Process explorer -ErrorAction SilentlyContinue)) { Start-Process explorer.exe }
Start-Sleep 25
$board = [W]::Child('BestarDockBoard')
Assert ($board -ne $zero -and [W]::IsWindowVisible($board)) '资源管理器重启后看板没有回来'

[void][W]::PostMessage([W]::FindWindowEx($zero, $zero, 'BestarDockController', $zero), 0x10, $zero, $zero)
Assert ($app.WaitForExit(5000)) '不能正常退出'
Assert ([W]::Child('BestarDockBoard') -eq $zero -and [W]::Child('BestarDockBoss') -eq $zero) '退出后窗口还在'
Note 'all passed'
