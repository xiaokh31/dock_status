# 用假的更新服务器测试自动更新：换上新版并重启；新版坏了就退回旧版
# Exe 编译时 UPDATE_URL 要设为 http://localhost:8899/releases.json；NewExe 是用来当“新版”的正常程序
param([Parameter(Mandatory)][string]$Exe, [Parameter(Mandatory)][string]$NewExe)
$ErrorActionPreference = 'Stop'
function Note($text) { Write-Host "::notice title=update::$text" }
function Assert($ok, $text) { if (-not $ok) { Get-Content $log, "$work\site\releases.json"; Write-Host "::error title=update::$text"; exit 1 } }
function Hash($path) { (Get-FileHash $path -Algorithm SHA256).Hash.ToLower() }
function Running { @(Get-Process BestarDock -ErrorAction SilentlyContinue) }
function Wait($seconds, [scriptblock]$until) {
  for ($i = 0; $i -lt $seconds; $i++) { if (& $until) { return $true }; Start-Sleep 1 }
  return $false
}

$key = 'HKCU:\Software\BestarDock'
$work = Join-Path ([IO.Path]::GetTempPath()) 'bestar-update'
New-Item -ItemType Directory -Force "$work\site", "$work\app" | Out-Null
$app = "$work\app\BestarDock.exe"
$log = "$work\server.log"
$server = Start-Process python -ArgumentList '-m', 'http.server', '8899', '--bind', '127.0.0.1', '--directory', "$work\site" -PassThru -WindowStyle Hidden -RedirectStandardError $log

function Publish($file, $version, $digest) {
  Copy-Item $file "$work\site\BestarDock.exe" -Force
  $asset = @{ name = 'BestarDock.exe'; browser_download_url = 'http://localhost:8899/BestarDock.exe'; digest = "sha256:$digest" }
  $release = @{ tag_name = "windows-v$version"; draft = $false; prerelease = $false; assets = @($asset) }
  ConvertTo-Json @($release) -Depth 5 | Set-Content "$work\site\releases.json"
}
function Launch {
  Copy-Item $Exe $app -Force
  New-Item -Force $key | Out-Null
  Start-Process $app -PassThru
}

try {
  $old = Hash $Exe

  # 校验值不对：不能换
  Publish $NewExe '99.0.0' ('0' * 64)
  $first = Launch
  Start-Sleep 45
  Assert ((Hash $app) -eq $old -and -not $first.HasExited) '校验值不对，却换了程序'
  # 确认真的下载过，而不是根本没有检查
  Assert ((Get-Content $log -Raw) -match 'GET /BestarDock.exe') '没有下载新版'
  $first.Kill(); $first.WaitForExit()

  # 正常更新
  Publish $NewExe '99.0.0' (Hash $NewExe)
  $first = Launch
  Assert (Wait 60 { (Hash $app) -eq (Hash $NewExe) }) '没有换成新版'
  Set-ItemProperty $key AutoUpdate '0' # 新版不要再去查真的 GitHub
  Assert (Wait 40 { $first.HasExited }) '旧版没有退出'
  $now = Running
  Assert ($now.Count -eq 1 -and $now[0].Path -eq $app) '新版没有运行'
  Note '更新后自动重启，新版正常运行'
  $now | Stop-Process -Force; Start-Sleep 2

  # 新版一启动就出错：退回旧版，并记下这一版不再自动装
  $broken = "$env:SystemRoot\System32\where.exe"
  Publish $broken '99.0.1' (Hash $broken)
  $first = Launch
  Assert (Wait 90 { $first.HasExited }) '旧版没有退出'
  Start-Sleep 3
  Assert ((Hash $app) -eq $old) '没有退回旧版'
  Assert ((Running).Count -eq 1) '退回后没有运行'
  Assert ((Get-ItemProperty $key).SkipVersion -eq '99.0.1') '没有记下坏的版本'
  Start-Sleep 45
  Assert ((Running).Count -eq 1 -and (Hash $app) -eq $old) '又装了一次坏的版本'
  Assert (-not (Test-Path "$app.old") -and -not (Test-Path "$app.new")) '留下了多余的文件'
  Note '坏的新版会自动退回'
} finally {
  Running | Stop-Process -Force
  $server | Stop-Process -Force
  Remove-Item $key -Recurse -Force -ErrorAction SilentlyContinue
}
