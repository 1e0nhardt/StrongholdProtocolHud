# 卫戍 HUD（StrongholdProtocolHud）

《明日方舟》「卫戍协议」的独立悬浮记录板：把**实时对局信息**放在游戏旁边，对局结束后自动留下一份详细记录。

这个程序的目的有三：

- **让新手更快适应** —— 每一回合的敌人信息点击即查，队伍里谁在输出，谁在摸鱼，一眼分辨。
- **让道中更有反馈** —— 不只盯着首领回合的播报，道中谁在漏、谁在兜，全都记下来。
- **让运营更可检验** —— 首领回合的总伤害与 DPS 统计，即使伤害没有上榜，也能看出这一局运营得怎么样。组出来的阵容是什么强度，也有了参照。

三块窗口，各有各的活：

| 窗口 | 标题 | 形态 | 放什么 |
|---|---|---|---|
| `hud` | 卫戍 HUD · 实况 | 320 宽、高度跟内容、整窗透明、一直收鼠标 | 回合计数 / 本回合出怪 / 盟约 / 悬赏 / 干员输出 |
| `hud-info` | 卫戍 HUD · 图鉴与记录 | 普通置顶窗，可缩放、可拖动 | 敌人与棋子图鉴、对局记录、详情卡、设置 |
| `hud-overlay` | 卫戍 HUD · 路线覆盖层 | 透明置顶、**点击穿透**、跟随游戏客户区 | 准备阶段把入场路线画在游戏画面上 |

**对游戏只读**：不写内存、不注入、不挂钩子、不修改游戏文件、不收集遥测。它只做两件事 ——
旁路只读复制本机网卡上游戏自己的回包（拿「开局常量」），和只读游戏进程的内存（拿排期 / 阶段 / 记录）；
抓包不发送、不注入、不拦截、不丢弃、不修改、不重排任何流量。

**不暴露额外信息**：内存里能读到的比界面展示的多，但界面只呈现当前回合与已经发生的信息，尊重游戏机制。
唯一已知的例外是悬赏阶段的选卡顺序：进入悬赏阶段后即可看到（开发时的副产物，对玩法影响不大，也有趣，保留了下来）。

## 它做什么

**实时对局信息** —— 贴在游戏旁边，跟着这一回合走：

- **出怪**：当前回合出哪些怪、出几只、四维多少。四维是「图鉴白值 × 关卡覆盖 × 回合倍率」算出来的
  **预测值**：卫戍在关卡层单独改过数值的那几只（`enemyDbRefs[].overwrittenData`）先把白值换成覆盖值，
  卡面挂一枚「覆盖」标（[ADR-0205](docs/adr/0205-enemy-stat-overrides.md)）；内存读数只用来对表，
  读数不成立或对不上时写一行进 `app.log`，不直接画上屏。只显示当前回合，不预告后续。
- **悬赏**：本回合悬赏额外怪、游戏给出的 6 张候选卡、谁选了哪张；选卡阶段结束自动收起。
- **飞行怪路线**：准备阶段点飞行怪卡片上的「路线」，按游戏相机位姿算出的投影把入场路线画进游戏画面。
- **回合计数**：特异与本局 3 类特训各自的「已出 / 总数」，按当前回合累计，本回合那一类高亮。
- **干员输出**：本回合我方每名干员的输出与合计；首领回合可切「总伤害 / DPS」，另有榜单前三与
  每位玩家对领袖的伤害；悬停看伤害类型构成与单次最高伤害。
- **本局首领与盟约**：本局首领（隐藏首领到第 15 回合才出现）、可用 / 禁用的核心与附加盟约。

<p align="center">
  <img src="docs/images/readme/live.png" width="320" alt="实况窗：本局首领、盟约、出现回合、本回合出怪与干员输出">
  <img src="docs/images/readme/bounty.png" width="320" alt="悬赏：游戏给出的 6 张候选卡、谁选了哪张，飞行怪卡片带路线入口">
</p>

**详细的对局记录** —— 每局落盘到 `%APPDATA%\com.arknights.strongholdhud\matches\`，历史里能回看每回合的
布阵（上阵 8 个 + 备战区，装备跟着人走）、漏怪与掉血、兜怪、盟约层数、商店等级、策略变化、出怪配置、
机变选择，以及这一局的结算称号、奖杯与结果。

<p align="center"><img src="docs/images/readme/records-detail.png" width="560" alt="对局记录详情：首领输出、结算称号与回合表"></p>

<p align="center"><img src="docs/images/readme/records-round.png" width="560" alt="对局记录回合表：布阵、备战区、漏怪与机变选择"></p>

**图鉴** —— 顺手做的：敌人图鉴与棋子图鉴（144 名干员，按等阶 / 盟约筛选，详情含基础面板、技能、
特性、天赋与模组）。

<p align="center"><img src="docs/images/readme/chess.png" width="560" alt="棋子图鉴：144 名干员，按等阶与盟约筛选"></p>

**窗口与交互** —— `Ctrl+Alt+H` 切信息窗、`Ctrl+Alt+S` 截图（两条都能在设置里改）；托盘左键切信息窗，
右键有 `信息窗 / hud / 退出`；实况窗与覆盖层不抢焦点，点它不会把游戏挤到后台。程序是**单实例**的：
重复启动只会把已在跑的那个叫到前面，信息窗应用栏的 `✕` 才是退出进程。

**OBS 浏览器源** —— 设置里启用后，OBS 的「浏览器源」打开 `http://127.0.0.1:17310/` 就能看到实况窗的
六张实时卡片，外加两项记录趣味数据：驮兽储蓄罐的平均金币收益与本局兜漏（其他玩家显示 `P#`，自己的
昵称不隐藏）。只监听本机、只读；怎么用见 [OBS 浏览器源](docs/guides/OBS浏览器源.md)。

**自检** —— 信息窗应用栏的「ⓘ 自检」一次回答「为什么没数据」：抓包、游戏版本、赛季、热键、窗口、前台、托盘、
数据包、运行时，外加构建号；有问题的那次会自动摊开，并能一键导出诊断包。

## 它不做什么

- **不写内存、不注入、不挂钩子**，不改游戏文件，也不伪造上行包；
- **不联网**：没有账号、没有遥测、没有云端，全部产物写在本地数据目录；OBS 浏览器源是默认关闭的
  本机只读 HTTP 源，只监听 `127.0.0.1`；
- **独占全屏会被盖住**：透明置顶窗贴不上独占全屏，游戏里用窗口化 / 无边框；
- **抓包要管理员 + 防火墙放行**：起不来时只剩内存线，缺「开局常量」；自检会写「入站包被拦」；
- **客户端一更新就不读内存**：内存读取按某一版客户端的布局做，版本指纹对不上时**不读内存**
  （读错比读不到更糟），看板写「版本不符」，抓包那条线照旧可用；
- **换季只写 id**：数据包还是旧赛季、这一局已是新赛季时，会重排的表（盟约 / 策略 / 机变 / 悬赏）
  只写 id —— 不给你看错的中文名；
- **没有自动更新**：新版到发布页下载、覆盖安装即可，配置与对局记录在 `%APPDATA%` 不受影响；
- 安装是 `perMachine`（装与卸都要管理员）；卸载会删程序、快捷方式、卸载项与 `StrongholdHUD-NetTap`
  防火墙规则，但**不删** `%APPDATA%\com.arknights.strongholdhud\`（里面有你的对局记录）。

## 下载

到 **[Releases](https://github.com/1e0nhardt/StrongholdProtocolHud/releases/latest)** 下，两个文件二选一：

| 形态 | 体积 | 说明 |
|---|---|---|
| `StrongholdProtocolHud_0.2.4_x64-setup.exe` | 约 62 MB | 安装器：装到 `C:\Program Files\StrongholdProtocolHud`，带开始菜单 / 桌面快捷方式 / 卸载项，缺 WebView2 时会自动补 |
| `stronghold-hud.exe` | 约 72 MB | 绿色单文件：放哪都能双击；没有卸载项，防火墙规则要自己删 |

发布页另附 `SHA256SUMS.txt`（两个发行件的 sha256）与构建来源证明。

**要求**：Windows 10 1809+ / Windows 11（x64）、Microsoft Edge WebView2 运行时、**管理员权限**
（清单是 `requireAdministrator`，每次启动弹一次 UAC，拒绝就不启动 —— 读内存、建 raw socket、
加防火墙规则都要它，所以不留半残状态）。

**这个 exe 没有代码签名**（长期决定，不是还没做）：首次下载会被 SmartScreen 拦一次，部分杀软也可能误报。
要确认拿到的是不是发布的那份，核对哈希；装完打开「ⓘ 自检」还能看到底部的 `构建 <sha7>`，
与发布 tag 的提交号对得上。逐步操作见 [下载与安装](docs/player/01-下载与安装.md)。


## 从源码构建

需要 Node 22 / pnpm 11、Rust stable（MSVC 工具链）。数据包 76 MB 不入库，构建前先导入：

```powershell
pnpm install --frozen-lockfile
pnpm data -From .\hud-data-261127.zip   # 数据包：发布页 data-<版本> 的资产（约 60 MB）
pnpm data:check                         # manifest 逐文件 + 整包锁两道
pnpm tauri build                        # 出发行 exe + 安装器
pnpm checksums                          # 生成 SHA256SUMS.txt
```

- **只能用 `pnpm tauri build`**：它自己跑 `pnpm build` 并把 `dist/` 内嵌进 exe。`cargo build --release`
  出的是 12 MB 空壳（前端没内嵌），装上去是白窗 —— 发行 exe 约 71 MB、安装器约 62 MB，体积也能认出来。
- 数据包的身份钉在 [`scripts/release-data.json`](scripts/release-data.json)：`tag` / `asset` / `sha256`
  三样，不写 URL；CI 按这三样下载、比对，不符就停。整包怎么校验、怎么从零重建见
  [数据包复现](docs/guides/数据包复现.md)。
- 改代码时用 debug 版（`pnpm dev` 起 1430 的 Vite，`pnpm app` 起 debug 实例），需要时再编 release。

## 验证

| 命令 | 管什么 |
|---|---|
| `pnpm type` | 前端类型 |
| `pnpm verify` | 结构断言：窗口 / 命令对齐 / 单实例 / 热键 / 自检 / 数据包 / 文档引用 / 契约 / 发版流水线 / Release 正文 |
| `pnpm docs:check` | 文档索引与文档树一致 |
| `pnpm data:check` | 数据包两道校验（manifest 逐文件 + 整包锁） |
| `pnpm smoke` | 走 CDP 的冒烟（debug 实例）：命令表、记录板、数据包、自检 |
| `pnpm smoke:release` | 对**打出来的那个 exe** 跑同一套冒烟（要管理员 / UAC，端口 9223） |

日常 CI（[`ci.yml`](.github/workflows/ci.yml)）跑的是「不需要游戏、不需要数据包」的那一半。

## 发版

发版不在本机做：[`release.yml`](.github/workflows/release.yml) 在 `v*` tag 上构建（`workflow_dispatch`
可干跑）—— 取数据包 → 逐文件对锁 → 带数据跑全量 `verify` → `pnpm tauri build` → `pnpm checksums` →
出构建来源证明 → 把安装器 / 绿色版 / `SHA256SUMS.txt` 挂到发布页。exe 会自报构建 commit（`build.rs`
注入，自检面板可见），所以「这个 exe 是哪次构建」不靠发布页也能核。

**没有代码签名**：信任靠发布页的 `SHA256SUMS.txt`、来源证明与如实声明，不靠证书。口径与取舍见
[发版流水线](docs/guides/发版流水线.md) 与 ADR-0201、ADR-0202。

## 仓库结构

```
src/                 前端：HudApp.vue + 10 个组件 + 领域内核（liveRounds / cameraProjection / hudModel /
                     matchHistory / autochessScale …）
src-tauri/src/       Rust：hud（窗口/布局/热键）、memrounds（只读内存）、netsniff（抓包）、history（对局历史）、
                     overlay / shot / tray / config / instance / win
packages/sph-kit/    领域层（数据加载 / 地图 / 盟约 / 敌人 / 富文本）
scripts/             fetch_data / verify_hud / dev_smoke / smoke_release / gen_docs_index / gen_checksums
docs/                规格书：ADR / 操作手册 / 面向玩家（索引见 docs/README.md）
```

## 文档

改代码之前先读 [`docs/README.md`](docs/README.md)：每篇开头一句「结论 / 决定」，正文是依据与边界；
代码注释里的 `docs/adr/00xx §N` 指向的就是这些文件。

**取证方法不随本仓发布**：反编译过程、定位脚本、字段表与实机取证数据只在维护者的私有取证仓，
部分 ADR 与代码注释会引用 `docs/research/` 下的笔记 —— 在这里点不到是预期的，不是漏了。
同理，字段偏移表不公开：本仓只留被 `include_str!` 编进 exe 的那份构建指纹
（[`scripts/il2cpp_contract.json`](scripts/il2cpp_contract.json)），重钉在私有仓完成，本仓只接收钉好的版本。

面向玩家（发布页直接引用）：

| 文档 | 内容 |
|---|---|
| [下载与安装](docs/player/01-下载与安装.md) | 两种形态、系统要求、装到哪、卸载 |
| [首次运行与权限](docs/player/02-首次运行与权限.md) | UAC、三块窗口、热键、托盘、数据目录 |
| [常见问题](docs/player/03-常见问题.md) | 对着自检那一页排查「看不到 / 没数据 / 报错」 |
| [反馈与问题报告](docs/player/04-反馈与问题报告.md) | 提问题要带什么、哪些是预期行为 |
| [更新日志](CHANGELOG.md) | 每个版本改了什么、已知问题 |

## 许可与声明

- **代码与文档**：[MIT](LICENSE)。可自由使用 / 修改 / 再分发 / 商用。
- **游戏素材与数据不在 MIT 范围内**：客户端解包得到的静态表与美术，著作权归上海鹰角网络科技有限公司；
  本项目不主张权利，也不对其再分发授权。第三方依赖与素材的完整说明见 [NOTICE.md](NOTICE.md)。
- **非官方**：与鹰角无关联；「明日方舟」「Arknights」「卫戍协议」是其商标，本项目只做描述性使用。
- **只读**：不写内存、不注入、不挂钩子、不修改游戏文件、不收集遥测。
- **风险自担**：需要管理员权限、会读取游戏进程并监听本机网卡，**可能与游戏用户协议冲突**，
  使用后果由使用者承担（详见 [NOTICE.md](NOTICE.md) §4）。
