# =============================================================================
#  导入/校验静态数据包（public/）
#
#  数据仍然由 arknights_actool 的数据管线产出（解包 + 生成脚本在那边），
#  这里只负责把「HUD 需要的那一份」搬过来并校验：
#    pnpm data -From ..\arknights_actool\apps\hud\public
#    pnpm data -From ..\hud-data-20261129.zip
#    pnpm data:check    # 校验：manifest 逐文件 hash + 整包锁定（scripts\data-package.lock.json）
#    pnpm data:pin      # 有意换包之后重新生成锁（进 git，供别人复现与核对）
#
#  为什么要整包锁定（ADR-0188）：`manifest.json` 只记 777 个文件，而实际导入的是 1500+
#  （技能图标 / 策略图标 / 全量干员头像 / 四张全量数值表都不在 manifest 里）。只校 manifest 等于
#  漏掉近一半体积，换了个包也看不出来。锁覆盖**目录里的每一个文件**，所以「同一个包」是可判定的。
#
#  产物要求：目录里必须有 data/ enemy/ avatar/ stage-act3/ ui/autochess/ 与 manifest.json
#  （manifest 由 arknights_actool 的 scripts/export_hud_data.ps1 生成）。
#
#  `-AvatarsFrom <…\dist\avatar>`（可选）：再补一份**全量干员头像**（470 张）。
#  数据包里那 158 张只覆盖本模式的棋子池，自选 / 自带干员的头像不在里面（ADR-0115）；
#  **只补缺的**，已有的一律不覆盖 —— 覆盖会改掉 manifest 里的 hash。
#  不传时按 `..\dist\avatar` / `<From>\avatar-all` 两个常见位置猜，猜不到就只提示一句。
# =============================================================================
[CmdletBinding()]
param(
    [string]$From = "",
    [string]$Out = "public",
    [string]$AvatarsFrom = "",
    [switch]$Check,
    [switch]$Pin,
    [switch]$Force
)

$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent $PSScriptRoot
Set-Location $Root
$outAbs = if ([System.IO.Path]::IsPathRooted($Out)) { $Out } else { Join-Path $Root $Out }

function Get-Sha256([string]$path) {
    $sha = [System.Security.Cryptography.SHA256]::Create()
    try {
        return ([System.BitConverter]::ToString($sha.ComputeHash([System.IO.File]::ReadAllBytes($path))) -replace "-", "").ToLower()
    } finally { $sha.Dispose() }
}

function Test-Manifest([string]$dir) {
    $manifestPath = Join-Path $dir "manifest.json"
    if (-not (Test-Path $manifestPath)) {
        Write-Host "没有 manifest.json —— 先从一个带 manifest 的数据包导入（pnpm data -From ...）" -ForegroundColor Red
        return $false
    }
    $m = Get-Content $manifestPath -Raw -Encoding UTF8 | ConvertFrom-Json
    $bad = 0; $n = 0
    foreach ($prop in $m.files.PSObject.Properties) {
        $rel = $prop.Name
        $file = Join-Path $dir ($rel -replace "/", "\")
        $n++
        if (-not (Test-Path $file)) { Write-Host "  缺文件：$rel" -ForegroundColor Red; $bad++; continue }
        if ((Get-Sha256 $file) -ne $prop.Value) { Write-Host "  hash 不符：$rel" -ForegroundColor Red; $bad++ }
    }
    if ($bad -gt 0) {
        Write-Host "==> 校验失败：$bad / $n 个文件不符（源 $($m.sourceCommit)）" -ForegroundColor Red
        return $false
    }
    Write-Host "==> 校验通过：$n 个文件（源 $($m.sourceCommit)，生成于 $($m.generatedAt)）" -ForegroundColor Green
    return $true
}

# ---- 整包锁定（ADR-0188）----
#
# `manifest.json` 只覆盖导出脚本知道的那 777 个文件；实际目录里还有技能图标 / 策略图标 /
# 全量干员头像 / 四张全量数值表（合计 732 个、35 MB），manifest 里根本没有它们。
# 只校 manifest = 换掉一半体积也不报错，所以这里另存一份**整目录**的 hash 表：
#   scripts\data-package.lock.json（进 git，评审可见）
# 它同时钉住上游那一版（sourceRepo / sourceCommit / 客户端与数据版本），换包就得显式 re-pin。
$LockPath = Join-Path $Root "scripts\data-package.lock.json"
# 根上那份 manifest.json **不进锁**：它带 `generatedAt`，同一份内容重新导出也会变；
# 版本口径由下面这几个字段单独比，内容由逐文件 hash 比。
$LockSkip = "manifest.json"

function Get-RelPath([string]$dir, [string]$full) {
    return $full.Substring($dir.TrimEnd("\").Length + 1).Replace("\", "/")
}

<# 目录里每个文件（除根上的 manifest.json）→ { rel, hash, bytes }，按路径**序数**排序 #>
function Get-PackageRows([string]$dir) {
    $rootManifest = (Join-Path $dir $LockSkip)
    $rows = @()
    foreach ($f in Get-ChildItem $dir -Recurse -File) {
        if ($f.FullName -eq $rootManifest) { continue }
        $rows += [pscustomobject]@{
            rel   = Get-RelPath $dir $f.FullName
            hash  = Get-Sha256 $f.FullName
            bytes = $f.Length
        }
    }
    # `Sort-Object` 在中文 locale 下不是序数序：用 [Array]::Sort 对路径做序数排序，digest 才稳定
    $paths = [string[]]($rows | ForEach-Object { $_.rel })
    [Array]::Sort($paths, [System.StringComparer]::Ordinal)
    $byPath = @{}
    foreach ($r in $rows) { $byPath[$r.rel] = $r }
    $out = @()
    foreach ($p in $paths) { $out += $byPath[$p] }
    return $out
}

<# 整包 digest：`path\0hash\n`（按路径序数序）的 UTF-8 字节的 sha256 #>
function Get-PackageDigest([object[]]$rows) {    $sb = [System.Text.StringBuilder]::new()
    foreach ($r in $rows) {
        [void]$sb.Append($r.rel).Append([char]0).Append($r.hash).Append("`n")
    }
    $bytes = [System.Text.Encoding]::UTF8.GetBytes($sb.ToString())
    $sha = [System.Security.Cryptography.SHA256]::Create()
    try {
        return ([System.BitConverter]::ToString($sha.ComputeHash($bytes)) -replace "-", "").ToLower()
    } finally { $sha.Dispose() }
}

<# 比一次锁：上游身份 + 逐文件 hash（缺 / 多 / 变）。返回 $true 表示整包与锁一致 #>
function Test-Lock([string]$dir) {
    if (-not (Test-Path $LockPath)) {
        Write-Host "没有 scripts\data-package.lock.json —— 先 pnpm data:pin 生成一份（要进 git）" -ForegroundColor Red
        return $false
    }
    $lock = Get-Content $LockPath -Raw -Encoding UTF8 | ConvertFrom-Json
    $m = Get-Content (Join-Path $dir "manifest.json") -Raw -Encoding UTF8 | ConvertFrom-Json
    $drift = 0
    foreach ($k in @("sourceRepo", "sourceCommit", "sourceClientVersion", "sourceDataVersion")) {
        if ("$($m.$k)" -ne "$($lock.$k)") {
            Write-Host "  上游口径不符：$k 锁里是 $($lock.$k)，这个包是 $($m.$k)" -ForegroundColor Red
            $drift++
        }
    }
    $rows = Get-PackageRows $dir
    $seen = @{}
    $changed = 0; $missing = 0; $added = 0
    foreach ($r in $rows) {
        $seen[$r.rel] = $true
        $want = $lock.files.PSObject.Properties[$r.rel]
        if (-not $want) {
            if ($added -lt 10) { Write-Host "  多出文件：$($r.rel)" -ForegroundColor Red }
            $added++
        } elseif ($want.Value -ne $r.hash) {
            if ($changed -lt 10) { Write-Host "  内容变了：$($r.rel)" -ForegroundColor Red }
            $changed++
        }
    }
    foreach ($p in $lock.files.PSObject.Properties) {
        if (-not $seen.ContainsKey($p.Name)) {
            if ($missing -lt 10) { Write-Host "  缺文件：$($p.Name)" -ForegroundColor Red }
            $missing++
        }
    }
    if ($added -gt 10) { Write-Host "  … 另有 $($added - 10) 个多出的文件" -ForegroundColor Red }
    if ($changed -gt 10) { Write-Host "  … 另有 $($changed - 10) 个内容变了的文件" -ForegroundColor Red }
    if ($missing -gt 10) { Write-Host "  … 另有 $($missing - 10) 个缺失的文件" -ForegroundColor Red }
    if ($drift -or $added -or $changed -or $missing) {
        Write-Host ("==> 整包与锁不一致：多出 {0} / 变了 {1} / 缺失 {2}（锁是 {3} @ {4}）" -f `
            $added, $changed, $missing, $lock.sourceRepo, $lock.sourceCommit) -ForegroundColor Red
        Write-Host "    确认这是有意的换包之后跑：pnpm data:pin" -ForegroundColor Yellow
        return $false
    }
    $digest = Get-PackageDigest $rows
    $bytes = ($rows | Measure-Object -Property bytes -Sum).Sum
    if ($digest -ne $lock.digest) {
        Write-Host "  digest 不符：锁里是 $($lock.digest)，这个包是 $digest" -ForegroundColor Red
        return $false
    }
    Write-Host ("==> 整包与锁一致：{0} 个文件 / {1:N1} MB / digest {2}" -f `
        $rows.Count, ($bytes / 1MB), $digest.Substring(0, 16)) -ForegroundColor Green
    return $true
}

<# 写锁（只在 `-Pin` 时）：先把 manifest 与整包读完，再落 scripts\data-package.lock.json #>
function Write-Lock([string]$dir) {
    $m = Get-Content (Join-Path $dir "manifest.json") -Raw -Encoding UTF8 | ConvertFrom-Json
    $rows = Get-PackageRows $dir
    $files = [ordered]@{}
    foreach ($r in $rows) { $files[$r.rel] = $r.hash }
    $lock = [ordered]@{
        _comment          = "数据包锁定（ADR-0188）：整目录逐文件 sha256，由 pnpm data:pin 生成。换包才改这一份。"
        kind              = "sph-hud-data-lock"
        sourceRepo        = $m.sourceRepo
        sourceCommit      = $m.sourceCommit
        sourceClientVersion = $m.sourceClientVersion
        sourceDataVersion = $m.sourceDataVersion
        manifestGeneratedAt = $m.generatedAt
        manifestFileCount = $m.files.PSObject.Properties.Name.Count
        fileCount         = $rows.Count
        bytes             = ($rows | Measure-Object -Property bytes -Sum).Sum
        digest            = (Get-PackageDigest $rows)
        files             = $files
    }
    $json = $lock | ConvertTo-Json -Depth 4
    [System.IO.File]::WriteAllText($LockPath, $json + "`n", [System.Text.UTF8Encoding]::new($false))
    Write-Host ("==> 已写 {0}：{1} 个文件 / {2:N1} MB / digest {3}" -f `
        $LockPath, $rows.Count, ($lock.bytes / 1MB), $lock.digest.Substring(0, 16)) -ForegroundColor Green
}

if ($Check) {
    if (-not (Test-Manifest $outAbs)) { exit 1 }
    if (-not (Test-Lock $outAbs)) { exit 1 }
    exit 0
}

if ($Pin) {
    if (-not (Test-Manifest $outAbs)) { exit 1 }
    Write-Lock $outAbs
    exit 0
}

if (-not $From) {
    Write-Host "用法：pnpm data -From <arknights_actool 的 apps/hud/public 目录，或 hud-data.zip>" -ForegroundColor Yellow
    Write-Host "      （数据由旧仓的 scripts/export_hud_data.ps1 生成，见 docs/guides/数据包复现.md）" -ForegroundColor Yellow
    exit 1
}

if ($Force -and (Test-Path $outAbs)) { Remove-Item -Recurse -Force $outAbs }
New-Item -ItemType Directory -Force -Path $outAbs | Out-Null

if (Test-Path $From -PathType Container) {
    Write-Host "==> 从目录复制：$From" -ForegroundColor Cyan
    Copy-Item (Join-Path $From "*") $outAbs -Recurse -Force
} elseif (Test-Path $From -PathType Leaf) {
    Write-Host "==> 解包：$From" -ForegroundColor Cyan
    # 不用 `Expand-Archive -Force`：它在 Windows PowerShell 5.1 上会走
    # `ZipFile.ExtractToDirectory(path, dst, overwrite)` 这个三重载，而那个只有 .NET Core 以后才有 ——
    # CI（windows-latest 的 powershell.exe）上就是
    # `Cannot find an overload for "ExtractToDirectory" and the argument count: "3"`；
    # 本机 Win11 的 Archive 模块恰好走了另一条分支，所以本地复现不出来。
    # 这里直接用 .NET Framework 4.5+ 与 .NET 6+ 都有的 ZipArchive，两个版本的行为一致。
    if ($PSVersionTable.PSVersion.Major -lt 6) { Add-Type -AssemblyName System.IO.Compression.FileSystem }
    $zip = [System.IO.Compression.ZipFile]::OpenRead((Resolve-Path $From).Path)
    try {
        $n = 0
        foreach ($e in $zip.Entries) {
            if (-not $e.Name) { continue }   # 目录项：文件路径会把它建出来
            $dest = Join-Path $outAbs ($e.FullName.Replace('/', '\'))
            $dir = Split-Path $dest -Parent
            if (-not (Test-Path $dir)) { New-Item -ItemType Directory -Force -Path $dir | Out-Null }
            [System.IO.Compression.ZipFileExtensions]::ExtractToFile($e, $dest, $true)
            $n++
        }
        Write-Host ("    解出 {0} 个文件" -f $n) -ForegroundColor DarkGray
    } finally {
        $zip.Dispose()
    }
} else {
    throw "找不到来源：$From"
}

if (-not (Test-Manifest $outAbs)) { exit 1 }

# ---- 全量干员头像（ADR-0115）----
# 数据包里的 `avatar\` 只覆盖本模式棋子池（158 张）；自选 / 自带干员的干员可能不在池子里，
# 头像要从老仓的 `dist\avatar`（470 张，全部干员）补进来。只补缺的：已有文件一律不覆盖。
$avSrc = $AvatarsFrom
if (-not $avSrc) {
    # `-From` 可能只是个文件名（CI 里就是 `hud-data.zip`）：那时 `Split-Path -Parent` 返回空串，
    # 直接喂给 Join-Path 会报 `Cannot bind argument to parameter 'Path' because it is an empty string`
    $fromDir = Split-Path -Parent $From
    $cands = @()
    if ($fromDir) { $cands += (Join-Path $fromDir "dist\avatar") }
    $cands += (Join-Path $From "avatar-all")
    foreach ($cand in $cands) {
        if (Test-Path $cand -PathType Container) { $avSrc = $cand; break }
    }
}
if ($avSrc) {
    if (-not (Test-Path $avSrc -PathType Container)) { throw "找不到头像目录：$avSrc" }
    $avDst = Join-Path $outAbs "avatar"
    New-Item -ItemType Directory -Force -Path $avDst | Out-Null
    $before = (Get-ChildItem $avDst -Filter *.png | Measure-Object).Count
    $added = 0
    foreach ($f in Get-ChildItem (Join-Path $avSrc "*.png")) {
        $target = Join-Path $avDst $f.Name
        if (Test-Path $target) { continue }
        Copy-Item $f.FullName $target
        $added++
    }
    $after = (Get-ChildItem $avDst -Filter *.png | Measure-Object).Count
    Write-Host ("==> 干员头像：补 {0} 张（{1} → {2} 张，源 {3}）" -f $added, $before, $after, $avSrc) -ForegroundColor Green
    if ($added -eq 0) {
        Write-Host "    已经是全量（或该目录里的头像都已在包内）" -ForegroundColor Yellow
    }
} else {
    Write-Host "==> 干员头像只有数据包里那一份（自选 / 自带干员的头像可能缺）" -ForegroundColor Yellow
    Write-Host "    要补齐：pnpm data -From <包> -AvatarsFrom <arknights_actool>\dist\avatar" -ForegroundColor Yellow
}

$size = (Get-ChildItem $outAbs -Recurse -File | Measure-Object Length -Sum).Sum
Write-Host ("==> 完成：{0:N1} MB 在 {1}" -f ($size / 1MB), $outAbs) -ForegroundColor Green

# 导入完了顺手对一次锁（ADR-0188）：**不中断导入**（换季时本来就要换包），
# 但要把「这个包和锁不是同一个」说出来 —— 不然新包会被当成旧包用一整天。
Write-Host "==> 与 scripts\data-package.lock.json 比对：" -ForegroundColor Cyan
if (-not (Test-Lock $outAbs)) {
    Write-Host "    导入已完成，但锁没更新；确认这是有意的换包之后跑：pnpm data:pin" -ForegroundColor Yellow
}
