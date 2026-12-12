# =============================================================================
#  发行版冒烟：对**装出来/打出来的那个 exe** 跑一次与 dev 同一套 CDP 冒烟（ADR-0189）
#
#  用法：
#    pnpm smoke:release          # 用 src-tauri\target\release\stronghold-hud.exe
#    pnpm smoke:release -Exe <path>   # 指到安装目录里那份（装完之后验同一件事）
#
#  它验的是 dev 冒烟验不到的那一层：debug exe 与发行 exe 不是同一个东西 ——
#  前端是内嵌的（`cargo build --release` 出的 12 MB 空壳在这一步会直接白窗）、
#  代码走的是 release 分支、安装器还额外打过标。所以发版前必须对**发行 exe** 再跑一次。
#
#  需要管理员：HUD 清单是 requireAdministrator（ADR-0182），脚本会自己请求 UAC。
#  CDP 端口用 9223（与 dev 的 9222 错开，两个可以同时开）。
# =============================================================================
[CmdletBinding()]
param(
    [string]$Exe = "",
    [int]$Port = 9223
)

$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent $PSScriptRoot
Set-Location $Root

# 不是管理员就带着参数重开自己（与 scripts\dev-app.ps1 同一套）
$principal = New-Object Security.Principal.WindowsPrincipal([Security.Principal.WindowsIdentity]::GetCurrent())
if (-not $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    $fwd = @('-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', "`"$PSCommandPath`"", '-Port', "$Port")
    if ($Exe) { $fwd += @('-Exe', "`"$Exe`"") }
    Write-Host "==> 当前终端不是管理员；HUD 需要提权，正在请求 UAC..." -ForegroundColor Cyan
    $child = Start-Process powershell -Verb RunAs -ArgumentList $fwd -PassThru
    $child.WaitForExit()
    exit $child.ExitCode
}

if (-not $Exe) { $Exe = Join-Path $Root "src-tauri\target\release\stronghold-hud.exe" }
if (-not (Test-Path $Exe)) {
    Write-Host "找不到发行 exe：$Exe" -ForegroundColor Red
    Write-Host "先打包：pnpm tauri build" -ForegroundColor Yellow
    exit 1
}
$Exe = (Resolve-Path $Exe).Path

# 1) 体积闸：内嵌前端的发行 exe 约 71 MB；`cargo build --release` 出的空壳只有 12 MB，
#    它跑起来会去连 1430 的 Vite —— 装到别人机器上就是白窗，这里先拦住。
$mb = [math]::Round((Get-Item $Exe).Length / 1MB, 2)
Write-Host ("==> 发行 exe：{0}（{1} MB）" -f $Exe, $mb) -ForegroundColor Cyan
if ($mb -lt 50) {
    Write-Host "==> 体积不对：< 50 MB 说明前端没内嵌（用 pnpm tauri build，别用 cargo build --release）" -ForegroundColor Red
    exit 1
}

# 2) 起一个干净的实例（先收掉正在跑的 HUD，否则单实例判定会把新进程当成唤醒）
Get-Process stronghold-hud -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
Start-Sleep -Seconds 2

$env:SPH_WEBVIEW_DEBUG_PORT = "$Port"
# 只认**这一次运行**写进 app.log 的行：日志是跨会话追加的，早先实验留下的
# 「启动失败 / panic」不该算到这次头上（2026-12-12：WebView2 闸的实验行让冒烟误红过一次）。
$startMs = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()
$app = Start-Process -FilePath $Exe -PassThru
Write-Host ("==> 已启动 pid={0}，等 CDP :{1} ..." -f $app.Id, $Port) -ForegroundColor Cyan

$cdp = $false
for ($i = 0; $i -lt 30; $i++) {
    Start-Sleep -Seconds 1
    # 用 curl.exe 而不是 Invoke-WebRequest：5.1 的 IWR **走系统代理**，而本机（或某些网络环境）
    # 给 127.0.0.1 也套了代理，于是回环请求拿到 502 Bad Gateway —— 冒烟会误报「CDP 没起来」。
    # curl 加 `--noproxy *` 直接连回环，与 node 的那条（dev_smoke 用 fetch）一致。
    $code = (& curl.exe --noproxy "*" -s -o NUL -w "%{http_code}" "http://127.0.0.1:$Port/json/list" 2>$null)
    if ("$code".Trim() -eq "200") { $cdp = $true; break }
    if ($app.HasExited) { break }
}
if (-not $cdp) {
    Write-Host "==> CDP 没起来（进程退出了吗：$($app.HasExited)，端口 $Port）" -ForegroundColor Red
    Stop-Process -Id $app.Id -Force -ErrorAction SilentlyContinue
    exit 1
}

# 3) 跑与 dev 同一套冒烟（命令表 / 窗口 / 历史 / 配置 / 数据包）
$code = 0
try {
    node scripts\dev_smoke.mjs --port $Port
    $code = $LASTEXITCODE
} finally {
    Stop-Process -Id $app.Id -Force -ErrorAction SilentlyContinue
}

# 4) 启动日志里不该出现致命行（WebView2 缺失 / 建窗失败 / panic）——只扫这一次运行写下的行
$applog = Join-Path $env:APPDATA "com.arknights.strongholdhud\app.log"
if (Test-Path $applog) {
    $bad = Get-Content $applog -Encoding UTF8 | Where-Object {
        if ($_ -notmatch '^\[(\d+)\]') { return $false }
        ([int64]$Matches[1] -ge $startMs) -and ($_ -match "启动失败|panic|建不出窗口")
    }
    if ($bad) {
        Write-Host "==> 启动日志里有致命行：" -ForegroundColor Red
        $bad | Select-Object -Last 3 | ForEach-Object { Write-Host "    $_" -ForegroundColor Red }
        $code = 1
    }
}

if ($code -eq 0) { Write-Host "==> 发行版冒烟通过" -ForegroundColor Green }
else { Write-Host "==> 发行版冒烟失败（exit=$code）" -ForegroundColor Red }
exit $code
