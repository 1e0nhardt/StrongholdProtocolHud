# ADR-0201：发版流水线 —— 分仓 + 数据包作发布资产 + CI 构建与来源证明

> **决定**：仓拆成「公开程序仓 + 私有取证仓」，公开仓从**新历史**开始；发行包不再由本机构建，
> 改由 GitHub Actions 在 `v*` tag 上构建：数据包打成 zip 挂在公开仓的 `data-<版本>` 发布上，
> 仓库只钉 `tag / asset / sha256`（`scripts/release-data.json`），CI 下载 → `pnpm data:check`
> 逐文件对锁 → `pnpm tauri build` → `pnpm checksums` → 出构建来源证明（attestation）→ 连同
> `SHA256SUMS.txt` 挂到发布页。exe 自报构建 commit（ADR-0202）。
> **不做**：逐字节可复现、代码签名（ADR-0196）、把 `public/` 入库、把 `smoke:release` 塞进 CI。

## 1. 要证明的命题

不是「源码里没有恶意代码」，而是：

> **「你发出去的那个 exe，就是用这个 commit、配这份数据包、在公开 CI 上编出来的。」**

改之前有三处断链：

| 缺口 | 改之前 | 现在由什么补上 |
|---|---|---|
| 构建用的是哪份**数据包** | `public/` 不入库，只能本地从私有管线导入 | 包挂发布资产，仓库钉 sha256，CI 下载后跑 `data:check`（777 + 1508 两道） |
| 构建用的是哪个 **commit** | exe 不自报家门，只能信发布页的说法 | tag 上构建 + 来源证明绑定 commit；exe 里也有指纹 |
| 发布的 exe 是不是那次**构建** | 发行包在本机编（ADR-0189） | attestation 只覆盖发行件，配 `SHA256SUMS.txt` |

来源证明证明的是「这次构建由这条 workflow 在 GitHub 的 runner 上跑出来」，**不证明**源码善意 ——
善意只能由可读的代码、只读边界与 ADR 自己承担。

## 2. 分仓：公开程序仓 + 私有取证仓

**2026-12-13 拍板：分。** 公开仓承载程序、ADR、玩家文档与构建所需输入，是唯一主线；
私有取证仓承载取证工具、方法与原始取证资料，不公开、不参与程序演进。
公开仓尽量少发布反编译细节（见 `AGENTS.md` 的「公开仓的信息边界」）。

| | 公开仓 | 私有取证仓 |
|---|---|---|
| 内容 | 程序、ADR、玩家文档、`verify_hud.mjs`、已钉的构建指纹 | 取证工具、方法与原始取证数据 |
| CI | `ci.yml` + `release.yml` | 无 |
| 许可 | MIT（ADR-0190）、`NOTICE.md` | 不适用 |

**公开仓用新历史**（不用 `git filter-repo`）：现行工作树去掉私有文件后重建一次，第一次提交就是公开快照；
旧仓原地变成私有取证仓、历史全留。理由：`filter-repo` 把「不能漏一个 blob」的赌注压在**手写路径清单**上，
漏一篇取证文档就补不回来；而新历史这边，私有文件根本没进过公开仓，风险为零。

### 2.1 五处硬耦合与处置

| 依赖 | 处置 |
|---|---|
| 契约被编译进二进制 | `build` 那份留在公开仓（`include_str!` 的输入），字段表只在私有仓 |
| 契约格式断言 | 公开仓只校 `build`（构建指纹）；字段表的自洽断言留在私有仓 |
| dumper / 探针 / 方法表断言 | 随取证工具一起离开公开仓 |
| research 文档被断言引用 | 改成断言公开代码 / 契约；取证文档缺失时跳过 |

公开仓因此少了取证工具相关的断言与脚本；文档索引也随之收缩（私有仓保留完整取证文档）。

### 2.2 公开仓的已知断链

代码与 ADR 里仍有约 30 处 `docs/research/xxx.md` 引用 —— 那些笔记不随公开仓发布。README 写明了
这条，读者不会把断链当缺失。**不**为了「链接全绿」去删引用：引用指向的是取证现场，删了等于把
「这个偏移凭什么成立」这条线索一起删掉。

## 3. 数据包：发布资产 + 仓库里只钉身份

- 挂**公开仓**的 `data-<版本>` 发布（如 `data-261127`），asset 名 `hud-data-261127.zip`，匿名可下载 ——
  CI 里不引入任何 secret；
- tag 与代码 tag 解耦（`data-261127` vs `v0.1.0`）：换包不发版、发版不换包；
- 不选「单独建 data 仓库」（多一份权限与叙事成本，CI 还要跨仓拉）也不选第三方网盘（URL 不稳、无法匿名复现）。

`scripts/release-data.json` 只钉三样，**不写 URL**（URL 由工作流用 `${{ github.repository }}` 拼，
免得留下 `OWNER/REPO` 占位符）：

```json
{ "tag": "data-261127", "asset": "hud-data-261127.zip", "sha256": "<64 位小写十六进制>" }
```

为什么不塞进 `data-package.lock.json`：那份由 `fetch_data.ps1 -Pin` 生成，改 schema 等于动上游脚本；
新增一个小文件是纯读的，评审也看得清。

## 4. 工作流

`.github/workflows/release.yml`，两个入口：`push: tags: ["v*"]`（正式发版）与 `workflow_dispatch`
（干跑：只构建、不建发布）。

顺序：版本一致性断言（tag 与 `tauri.conf.json` 的 `version`）→ 取数据包（缓存优先，key 用锁文件哈希）→
sha256 比对 → `pnpm data -From` 解包 → `pnpm data:check` → `pnpm install --frozen-lockfile` →
`pnpm verify`（**有数据包，所以不带 `SPH_ALLOW_NO_DATA`**）→ `pnpm docs:check` → `pnpm tauri build`
（`SPH_BUILD_COMMIT=${{ github.sha }}`）→ `pnpm checksums` → `attest-build-provenance`（只覆盖安装器与绿色版）→
上传 artifact → `if: startsWith(github.ref, 'refs/tags/')` 时建发布挂三件资产。

四条不能动的：

1. **只用 `pnpm tauri build`**，不用 `cargo build --release` —— 后者是 12 MB 空壳，前端 `dist/` 没内嵌（ADR-0189）；
2. `pnpm checksums` 必须在 `tauri build` 之后（找不到发行件会直接失败，不生成半份清单）；
3. 缓存命中也要跑 `pnpm data:check`（缓存可能被污染，这几秒最值）；
4. 数据包不进 attestation：它由 sha256 + `data:check` 自证，两套机制各管一件事。

`ci.yml` 保留「不需要游戏、不需要数据包」的那一半（verify 带 `SPH_ALLOW_NO_DATA=1`、`docs:check`、
`cargo test --lib`），注释改成指向 `release.yml`：**日常 CI 不产发行包，发版也不靠日常 CI**。

## 5. 契约二分

`il2cpp_contract.json` 曾被整份 `include_str!` 编进 exe，而运行时只反序列化 `build` 一栏 ——
其中大部分是开发期字段清单，公开仓不应再发布一份整理好的偏移表。拆成两份：

| 文件 | 内容 | 去哪 |
|---|---|---|
| `scripts/il2cpp_contract.json` | `_comment` + `build`（构建指纹） | 公开仓，`include_str!` 的输入 |
| 字段表 | 开发期字段清单 | 私有取证仓 |

`memrounds.rs` **零改动**（只读 `build`，`include_str!` 路径不变）。重钉在私有仓完成，
`actId` / `dataVersion` 是数据包口径，重钉时沿用上一份。公开仓不再发布整理好的偏移表；
运行必需的读取逻辑仍在代码里。

## 6. 边界

- **不把 `public/` 提交进 git**：76 MB × 每版会永久留在历史里，素材再分发也最显眼；与 ADR-0188「字节不入库、只入库指纹」一致；
- **不承诺逐字节可复现**：PE 时间戳、路径、NSIS 安装器都不保证；来源证明解决的是「排除了本地私编」，够了；
- **不做代码签名**（ADR-0196）；
- **`smoke:release` 留在本地**：自提权、要交互式桌面与 WebView2 调试口，托管 runner 不可靠（ADR-0189）；
- **不动数据加载架构**：数据外置是另一个产品改造，与发版无关。

## 7. 验收

发版后按**审计者视角**走一遍：

```powershell
gh attestation verify .\StrongholdProtocolHud_0.1.0_x64-setup.exe --repo <OWNER>/<REPO>
Get-FileHash .\StrongholdProtocolHud_0.1.0_x64-setup.exe -Algorithm SHA256   # 对发布页 SHA256SUMS.txt
pnpm data -From .\hud-data-261127.zip; pnpm data:check                     # 777 + 1508 / digest 一致
```

目视一条：装完打开「ⓘ 自检」，底部 `构建 <sha7>` 应等于 `git rev-list -n1 v0.1.0` 的前 7 位 ——
这一条不依赖任何外部服务，用户自己就能核。

干净检出（模拟对方从零开始）：`git clone` → `pnpm data -From <zip>` → `pnpm data:check` → `pnpm install
--frozen-lockfile` → `pnpm tauri build` → `pnpm checksums`；产物体积应与发布页接近（不要求哈希一致）。

## 8. 这次落地的改动

- 契约拆两份（构建指纹公开、字段表留在私有仓）；重钉在私有仓完成；
- `verify_hud.mjs` 按 §2.1 收敛，新增契约三分与发版流水线断言；
- 新增 `scripts/release-data.json`、`.github/workflows/release.yml`；
- `ci.yml` 注释改写；`游戏版本更新清单.md` §8 与玩家 FAQ 补「从 tag 到发布页」这条；
- README 贡献说明：偏移契约是只读输入，重钉在私有取证仓完成。

## 9. 参考

- 口令与验收细节：`docs/guides/发版流水线.md`
- 数据包口径：`docs/guides/数据包复现.md`（ADR-0188 整包锁）
- 发行 exe 只能由 `tauri build` 产出：ADR-0189
- 不做签名：ADR-0196
- 构建指纹：ADR-0202
