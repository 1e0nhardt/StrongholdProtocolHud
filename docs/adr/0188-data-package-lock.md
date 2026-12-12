# ADR-0188：数据包整包锁定 —— `manifest.json` 只覆盖一半，换包要显式 re-pin

> **决定**：给 `public/` 再记一份**整目录**的 hash 表（`scripts/data-package.lock.json`，进 git）。
> `pnpm data:check` 变成两道：**manifest 逐文件 hash** + **整包与锁一致**；
> 有意换包（换季 / 换上游 commit）必须跑 `pnpm data:pin` 重写锁 —— 换包这件事因此变成评审可见的 diff。

## 1. 为什么

`public/manifest.json` 由上游导出脚本生成，它只记**导出脚本知道的那 777 个文件**。
实测（2026-12-12）：目录里其实有 **1509 个文件 / 76.4 MB**，另外 732 个（35.5 MB）
根本不在 manifest 里：

| 不在 manifest 里的 | 数量 | 体积 | 来源 |
|---|---|---|---|
| `skill/*` 技能图标 | 349 | 7.3 MB | 老仓 `fetch_art_assets.ps1` 的 `skill` 分组 |
| 全量干员头像（补进 `avatar/`） | 315 | 17.2 MB | `pnpm data -AvatarsFrom`（ADR-0115） |
| `ui/autochess/*` 策略 / 盟约 / 装备图标 | 63 | 3.9 MB | 老仓 `resources` 那条线 |
| `data/{operators,operator_stats,skills,modules}.json` | 4 | 7.0 MB | 干员数值（ADR-0089） |

后果很具体：**改掉一张技能图标、或者往目录里多塞一个文件，`pnpm data:check` 照样绿**
—— 校验的是那份不完整的 manifest，不是这个包。换季时上下游各导一次，谁也说不出
「发出去的这份」和「我能重建的那份」是不是同一个。

## 2. 锁的形状

`scripts/data-package.lock.json`（183 KB，进 git）：

| 字段 | 含义 |
|---|---|
| `sourceRepo` / `sourceCommit` / `sourceClientVersion` / `sourceDataVersion` | 钉住上游那一版（从 manifest 抄来，比对用） |
| `manifestGeneratedAt` / `manifestFileCount` | 留档（不参与判等：`generatedAt` 每次导出都会变） |
| `fileCount` / `bytes` / `digest` | 整包摘要，`digest` 是人读的那一格 |
| `files` | **每个文件 → sha256**（1508 条），逐文件比对与定位用 |

- **排除根上的 `manifest.json`**：它带 `generatedAt`，同一份内容重新导出也会变；
  版本口径由上面四个字段单独比；
- `digest` = 把 `path\0hash\n` 按**路径序数序**拼起来，取 UTF-8 字节的 sha256
  （`Sort-Object` 在中文 locale 下不是序数序，所以用 `[Array]::Sort(..., Ordinal)`）；
- 锁覆盖**整个目录**，包括 manifest 不认的那 732 个 —— 这正是它比 manifest 多出来的价值。

## 3. 两条命令

| 命令 | 做什么 | 什么时候跑 |
|---|---|---|
| `pnpm data:check` | manifest 逐文件 hash → 上游四个字段 → 整包逐文件（缺 / 多 / 变）→ digest | 发版前；怀疑包被动过时 |
| `pnpm data:pin` | 先跑 manifest 校验，再按当前目录重写锁 | **有意换包**之后（换季、换上游 commit、补头像） |

`pnpm data -From …` 导入完会顺手比一次锁：**不打断导入**（换季时本来就要换包），
但会把「这个包和锁不是同一个」打出来，并提示 `pnpm data:pin` —— 不然新包会被当成旧包用一整天。

## 4. 实测（2026-12-12）

| 改动 | `pnpm data:check` |
|---|---|
| 无 | `777 个文件校验通过` + `整包与锁一致：1508 个文件 / 76.3 MB / digest 5b02fef1…` |
| 给 `data/autochess_bands.json` 追加一个字节 | 第一道就红：`hash 不符：data/autochess_bands.json`（1 / 777） |
| 给 `skill/skill_icon_skchr_acrbot_1.png` 追加一个字节 + 多一个 `zzz-extra.txt` | 第一道**通过**（manifest 不认这两个文件），第二道红：`内容变了` / `多出文件` / `整包与锁不一致` |

第三行就是这条 ADR 要堵的洞：**manifest 绿、包已经变了**。

## 5. 边界

- 锁证明的是「这个包 = 我锁定那一刻的那个包」，**不证明包是对的**；
  「对不对」由上游管线与各 `verify_*.mjs` 管；
- 锁不解决「上游重建不出同一个包」：数据管线在老仓，本仓只能钉住 commit 与产物；
  等数据管线把源赛季也写进 `manifest.json`（ADR-0187 §6 留的口子），两边才能互校；
- 锁只覆盖 `public/`，不覆盖嵌入式资源与 `dist/`（后者由 `pnpm build` 重新生成，不入库）；
- **PowerShell 编码**：`fetch_data.ps1` 必须带 UTF-8 BOM（`powershell.exe` 5.1 默认按 ANSI 读，
  没有 BOM 会把中文与 `<` 解析成语法错误）；反过来，锁是**无 BOM 的 UTF-8 JSON**，
  读它必须显式 `-Encoding UTF8`（5.1 默认按 ANSI 读会得到非法 JSON）——
  这两条都实测踩到过，写在这里省下一次排查。

## 6. 验收

- `pnpm data:check`：两道都绿（上面的数字）；
- `pnpm data:pin`：重写锁后 `data:check` 仍绿（幂等）；
- 两个漂移实验（§4 第二、三行）按预期红；
- `pnpm verify` 钉住：锁文件存在且字段齐全、`data:pin` 脚本在 `package.json`、
  `fetch_data.ps1` 里有整包摘要与逐文件比对、指南文档存在。
