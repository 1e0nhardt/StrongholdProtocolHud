# ADR-0189：发版冒烟打在发行 exe 上；CI 只跑不需要游戏的那一半

> **决定**：把 WebView2 远程调试口从「只在 debug 构建里编译」改成「**默认关，设了
> `SPH_WEBVIEW_DEBUG_PORT` 才开**」，于是 `pnpm smoke:release` 能对**打出来的那个 exe**
> 跑与 dev 同一套 CDP 冒烟；另加一条 Windows CI，跑类型 / 结构断言 / 文档索引 / Rust 单测
> —— 发行包与冒烟留在本地发版清单里，因为数据包 76 MB 不入库。

> **注（2026-12-15，ADR-0215）**：CI 步骤不变；`verify_hud` 的纯内核行为改为 fixture 直接
> import，Rust Snapshot / 排期行为由本条已列的 `cargo test --lib` 守。

## 1. 为什么

现状有三个洞：

1. **发行 exe 从来没有被测过**。`pnpm smoke` 跑的是 debug 构建（`pnpm app:cdp` 起的那个），
   而 debug 与发行不是同一个东西：发行版内嵌前端、走 release 分支、安装器还额外打过标。
   2026-12-12 就撞到一次：`cargo build --release` 出的 exe 只有 **12 MB**（前端没内嵌，
   运行时去连 1430 的 Vite）—— 这种包装到用户机器上就是白窗，而当时没有任何一步会拦住它。
2. **没有任何自动化在别人改动之后跑一遍**：仓里没有 CI，`pnpm verify` / `cargo test` 全靠人记得跑。
3. 但 CI 又**不可能**跑完整发版：`public/` 是 76 MB 的不入库产物，`pnpm tauri build` 要把它内嵌进 exe。

## 2. 调试口：默认关，显式开

`inject_devtools_port` 原来是 `#[cfg(debug_assertions)]`，release 里是个空函数。现在去掉这个
cfg，保留**环境变量闸**：

- 不设 `SPH_WEBVIEW_DEBUG_PORT` → 什么都不做（与原发行版行为一致，端口不会开）；
- 设了 → 给每个窗口注入 `--remote-debugging-port=<port>` 与既有的 wry 默认参数，并往
  `app.log` 写一行 `已给 N 个窗口注入 WebView2 远程调试口 :<port>`；
- 监听在**本机回环**，且进程要管理员（ADR-0182），不是对外服务。

代价：发行版多带一段能开调试口的代码。取舍是「能被自动化测到」比「代码里没有这个入口」更值 ——
没有它，发行 exe 的验证只能靠人肉点窗口。

## 3. `pnpm smoke:release`

`scripts/smoke_release.ps1`（自提权，与 `dev-app.ps1` 同一套）：

| 步 | 做什么 | 为什么 |
|---|---|---|
| 1 | 卡体积：`< 50 MB` 直接失败，并提示用 `pnpm tauri build` | 内嵌前端的 exe 约 71 MB；12 MB 空壳就是白窗 |
| 2 | 收掉正在跑的 HUD 再起 | 否则单实例判定把新进程当成「唤醒」 |
| 3 | 起 exe（CDP 端口 **9223**，与 dev 的 9222 错开），等 `/json/list` 200 | 与 dev 冒烟同一套入口 |
| 4 | 跑 `node scripts/dev_smoke.mjs --port 9223` | 命令表 / 两窗 / 历史 / 配置 / 数据包 manifest，一次 24 项 |
| 5 | 扫 `app.log` 最近的致命行（`启动失败` / `panic` / `建不出窗口`） | 进程活着但窗口没建出来的情况也能红 |
| 6 | 关掉进程，退出码 = 冒烟的退出码 | 可直接挂进发版脚本 |

`-Exe <path>` 指到**安装之后**那份（`C:\Program Files\...`），装完再验一遍同一个东西。

## 4. CI 的范围

`.github/workflows/ci.yml`（Windows runner）：

```
checkout → pnpm install → pnpm build（生成 dist/）→ pnpm verify → pnpm docs:check
         → cargo test --lib
```

- **必须有 `pnpm build`**：`tauri.conf.json` 的 `frontendDist` 指向 `dist/`，`generate_context!`
  在编译期要它存在 —— 干净检出上没有 `dist/`，不先构建连 lib 都编不过；
- **`SPH_ALLOW_NO_DATA=1`**：干净检出上没有 `public/`，这一档只跳过「数据包那组」断言
  （约 10 条），其余 250+ 条照旧。本地跑 `pnpm verify` **不加**这个变量，缺数据包仍然是失败；
- CI 里**不**打安装器、不跑 `smoke:release`（要 76 MB 数据包）。这两步在
  `docs/guides/游戏版本更新清单.md` §8 的收口命令里，属于发版人做的事；
- runner 本身是管理员，所以清单里的 `requireAdministrator` 不影响 `cargo test`。

## 5. 边界

- CI 不跑 UI 截图 / 真实对局：那需要游戏、数据包与交互式桌面，属于本机发版清单里的
  `pnpm smoke` / `pnpm smoke:release`（`docs/guides/游戏版本更新清单.md` §8）；
- 发行版冒烟依赖 CDP：如果哪天 WebView2 不再支持调试口，这条冒烟要换成别的手段
  （例如 `--self-test` 子命令）；届时 ADR 另开；
- 冒烟只证明「命令面与两窗都起得来」，不证明数值正确 —— 数值由 Rust 单测与实机对表管；
- **探活用 `curl.exe --noproxy "*"`，不要用 `Invoke-WebRequest`**：5.1 的 IWR 走系统代理，
  回环请求会被代理回一句 `502 Bad Gateway`，冒烟因此误报「CDP 没起来」（2026-12-12 实测过）；
- **致命行只扫本次运行写下的**：`app.log` 是跨会话追加的，早先实验留下的
  `启动失败…` 会让下一次冒烟直接红（同一天实测过），所以比时间戳（`[<unix ms>]`）过滤。

## 6. 验收

- `pnpm verify`：钉住调试口的环境变量闸（且 release 里不再有空函数）、`smoke:release` 的体积闸
  与环节、CI 的步骤与「CI 里没有 tauri build」；
- `pnpm smoke:release`（需管理员，2026-12-12 实机，exe 71.33 MB）：
  CDP :9223 通、**24 项冒烟全过**、`app.log` 本次运行无致命行、退出码 0；
- 体积闸：拿 `C:\Windows\System32\notepad.exe`（0.34 MB）冒充，第 1 步就红并提示用
  `pnpm tauri build`，退出码 1 —— 12 MB 空壳走同一条路被拦住；
- `SPH_WEBVIEW_DEBUG_PORT` 不设时端口不会开（发行版默认行为与以前一致）。
