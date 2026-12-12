# =============================================================================
#  开发快循环：Vite（1430）+ HUD 的 debug 实例
#
#  用法：
#    pnpm app            # 确保 1430 的 Vite 在跑；起 debug 实例
#    pnpm app:restart    # 杀掉已在跑的 HUD 再起
#    pnpm app:build      # 先 cargo build（改了 Rust 才需要）
#    pnpm app:cdp        # 开 WebView2 调试口 9222（配 pnpm smoke / 实机体检脚本）
#
#  ⚠️ debug 版**必须有 1430 的 Vite**（脚本会自己拉起来），直接双击 debug exe 会是空白窗口。
#     日常用请跑 release：src-tauri\target\release\stronghold-hud.exe（已内嵌 frontendDist）。
# =============================================================================
[CmdletBinding()]
param(
    [switch]$Restart,
    [switch]$Build,
    # 开 WebView2 远程调试口（9222）：供 scripts/dev_smoke.mjs 与实机体检用
    [switch]$Cdp
)

$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent $PSScriptRoot
Set-Location $Root

# HUD **必须提权**（要读游戏内存）：不是管理员时用 UAC 重新拉起自己（保留 -Restart / -Build / -Cdp），
# 否则 Stop-Process 旧 HUD、读内存都会 Access denied —— 2026-12-02 用户就是在这里报错的。
$principal = New-Object Security.Principal.WindowsPrincipal([Security.Principal.WindowsIdentity]::GetCurrent())
if (-not $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    $fwd = @('-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', "`"$PSCommandPath`"")
    if ($Restart) { $fwd += '-Restart' }
    if ($Build) { $fwd += '-Build' }
    if ($Cdp) { $fwd += '-Cdp' }
    Write-Host "==> 当前终端不是管理员；HUD 需要提权，正在请求 UAC..." -ForegroundColor Cyan
    try {
        $child = Start-Process powershell -Verb RunAs -ArgumentList $fwd -PassThru
    } catch {
        Write-Host "UAC 被取消：HUD 读不了游戏内存，这次不启动了。" -ForegroundColor Red
        exit 1
    }
    $child.WaitForExit()
    exit $child.ExitCode
}

$Exe = Join-Path $Root "src-tauri\target\debug\stronghold-hud.exe"
$DevDir = Join-Path $Root ".dev"
$ViteLog = Join-Path $DevDir "vite.log"

function Test-HudVite {
    [bool](Get-NetTCPConnection -LocalPort 1430 -State Listen -ErrorAction SilentlyContinue)
}

# exe 还被占用吗。运行中的进程会把镜像文件锁成不可写，`cargo build` 到链接那一步就是
# `failed to remove file ... 拒绝访问 (os error 5)` —— 提前问一句，比让 cargo 抛这种错好懂。
function Test-ExeLocked([string]$path) {
    if (-not (Test-Path $path)) { return $false }
    try {
        $fs = [System.IO.File]::Open($path, [System.IO.FileMode]::Open, [System.IO.FileAccess]::ReadWrite, [System.IO.FileShare]::None)
        $fs.Close()
        return $false
    } catch {
        return $true
    }
}

if (-not (Test-HudVite)) {
    Write-Host "==> 1430 没有 Vite，后台起一个（日志 .dev/vite.log）..." -ForegroundColor Cyan
    New-Item -ItemType Directory -Force -Path $DevDir | Out-Null
    Start-Process -FilePath "cmd.exe" -ArgumentList "/c", "pnpm dev" -WorkingDirectory $Root `
        -WindowStyle Hidden -RedirectStandardOutput $ViteLog -RedirectStandardError "$ViteLog.err" | Out-Null
    $sw = [Diagnostics.Stopwatch]::StartNew()
    while (-not (Test-HudVite)) {
        if ($sw.Elapsed.TotalSeconds -gt 60) { throw "Vite 60s 内没起来，看 .dev/vite.log" }
        Start-Sleep -Milliseconds 100
    }
    Write-Host ("    Vite 就绪（{0:N1}s，端口 1430）" -f $sw.Elapsed.TotalSeconds) -ForegroundColor Green
}

$running = Get-Process -Name "stronghold-hud" -ErrorAction SilentlyContinue
if ($running -and $Restart) {
    Write-Host "==> 结束已在跑的 HUD（PID $($running.Id -join ','))" -ForegroundColor Yellow
    try {
        $running | Stop-Process -Force -ErrorAction Stop
    } catch {
        Write-Host "==> 关不掉已在跑的 HUD（PID $($running.Id -join ',')）：当前终端没有管理员权限，而 HUD 是提权进程。" -ForegroundColor Red
        Write-Host "    先手动点 HUD 的 ✕，或用「以管理员身份运行」的终端再跑 pnpm app:restart。" -ForegroundColor Yellow
        exit 1
    }
    Start-Sleep -Milliseconds 400
    # **等它真的退出、并且 exe 真的解锁**，再往下走。
    #
    # 以前只 `sleep 400 ms` 就 `cargo build`：`Stop-Process` 只是发终止信号，进程对象可能还在，
    # exe 也还锁着 —— 于是链接阶段报 `拒绝访问 (os error 5)`，整个 `pnpm app:restart` 就失败了
    # （用户 2026-12-04 23:0x 撞的就是这个）。现在两步各等最多 15 s，失败也给出人话。
    $deadline = (Get-Date).AddSeconds(15)
    do {
        Start-Sleep -Milliseconds 200
        $alive = Get-Process -Name "stronghold-hud" -ErrorAction SilentlyContinue
    } while ($alive -and (Get-Date) -lt $deadline)
    if ($alive) {
        Write-Host "==> 15 s 内没退出（PID $($alive.Id -join ',')）" -ForegroundColor Red
        Write-Host "    记录板可能还停在关窗确认上；手动点掉 ✕ 再重跑。" -ForegroundColor Yellow
        exit 1
    }
    $deadline = (Get-Date).AddSeconds(15)
    do {
        $locked = Test-ExeLocked $Exe
        if ($locked) { Start-Sleep -Milliseconds 200 }
    } while ($locked -and (Get-Date) -lt $deadline)
    if ($locked) {
        Write-Host "==> 进程已经没了，但 exe 仍被占用：$Exe" -ForegroundColor Red
        Write-Host "    多半是杀毒软件在扫，或另一个实例没走单实例判定。稍等几秒重跑；" -ForegroundColor Yellow
        Write-Host "    若一直占用，用「以管理员身份运行」的终端再跑一次 pnpm app:restart。" -ForegroundColor Yellow
        exit 1
    }
} elseif ($running) {
    Write-Host "==> HUD 已在跑（PID $($running.Id -join ',')）；这次启动会唤醒它（单实例）" -ForegroundColor Green
}

if ($Cdp) {
    $Restart = $true   # 调试口是进程级参数，必须重起才生效
    $env:SPH_WEBVIEW_DEBUG_PORT = "9222"
    Write-Host "==> 已请 HUD 把 WebView2 远程调试口开到 9222（SPH_WEBVIEW_DEBUG_PORT）" -ForegroundColor Cyan
}

# **改了 Rust 却只跑 `app:restart`** 时，旧 exe 会继续跑：前端从 Vite 拿新的、后端还是旧的，
# 表现成「代码明明改了却没生效」（2026-12-02 盟约层数就这么白测一局）。
# 所以先把「源码 vs exe」比一次，两种情况都要说清楚：
#   · -Restart     → 旧 exe 反正要重建，源码新就补一次 cargo build
#   · 不带 -Restart → 只会唤醒已有实例，**不会重建**；源码新的话必须明确提示，别让人以为改动生效了
$exeAt = $null
$newest = $null
if (Test-Path $Exe) {
    $exeAt = (Get-Item $Exe).LastWriteTimeUtc
    $srcNewest = Get-ChildItem (Join-Path $Root "src-tauri\src") -Filter *.rs -Recurse |
        Measure-Object -Property LastWriteTimeUtc -Maximum
    $tomlAt = (Get-Item (Join-Path $Root "src-tauri\Cargo.toml")).LastWriteTimeUtc
    $newest = @($srcNewest.Maximum, $tomlAt) | Where-Object { $_ } | Sort-Object | Select-Object -Last 1
}
$stale = ($newest -and $exeAt -and $newest -gt $exeAt)
if ($stale -and $Restart -and -not $Build) {
    Write-Host "==> Rust 源码比 exe 新，自动 cargo build（debug）..." -ForegroundColor Yellow
    $Build = $true
}
if ($stale -and -not $Restart) {
    Write-Host "==> Rust 源码比 exe 新，但这次只是唤醒已有实例、不会重建 —— 要生效请跑 pnpm app:restart" -ForegroundColor Yellow
}

if ($Build -or -not (Test-Path $Exe)) {
    Write-Host "==> cargo build（debug）..." -ForegroundColor Cyan
    Push-Location (Join-Path $Root "src-tauri")
    $built = $true
    try { cargo build; $built = ($LASTEXITCODE -eq 0) } finally { Pop-Location }
    if (-not $built) {
        Write-Host "==> cargo build 失败（exit $LASTEXITCODE）" -ForegroundColor Red
        if (Test-ExeLocked $Exe) {
            Write-Host "    看起来是 exe 被占用：先完全退出记录板（点 ✕，不是 Ctrl+Alt+H）再重跑。" -ForegroundColor Yellow
            Write-Host "    关不掉就用「以管理员身份运行」的终端跑 pnpm app:restart。" -ForegroundColor Yellow
        } else {
            Write-Host "    不是占用问题，往上翻 cargo 的报错。" -ForegroundColor Yellow
        }
        exit 1
    }
    if ($stale) { $stale = $false }   # 刚重建过，别再提示「源码比 exe 新」
}

Write-Host "==> 启动 HUD（页面由 1430 的 Vite 提供）..." -ForegroundColor Cyan
Start-Process -FilePath $Exe -WorkingDirectory $Root
Write-Host ("    二进制：{0}（改动时间 {1}）" -f $Exe, (Get-Item $Exe).LastWriteTime.ToString('MM-dd HH:mm:ss')) -ForegroundColor Green
Write-Host "    日志：%APPDATA%\com.arknights.strongholdhud\app.log" -ForegroundColor Green
