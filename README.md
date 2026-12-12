# 卫戍 HUD（StrongholdProtocolHud）

《明日方舟》「卫戍协议」的独立悬浮记录板：贴在游戏旁边，实时显示**这一局**的回合、出怪、盟约、悬赏、记录。

从 [`arknights_actool`](../arknights_actool) 拆出来的独立项目（2026-11-29），
历史提交、窗口/引擎代码与共享领域层都随拆分保留。

## 它做什么

- **两条只读输入线**：本机 TCP 旁路解服务端下发的 `300`（开局常量）+ 只读游戏内存（排期/阶段/记录）；
  不写内存、不注入、不挂钩子。
- **两个记录板窗口**（ADR-0091 + ADR-0094）：**实况窗**（320 宽、高度跟内容、**整窗透明**、一直收鼠标）放游戏状态 / 盟约 / 悬赏；**信息窗**（普通置顶窗、可自由缩放）放敌人图鉴 / 棋子图鉴 / 对局记录 / 内存转储。
- **游戏画面路线覆盖层**：准备阶段点飞行怪卡片上的「路线」，把这只怪的入场路线画到**游戏画面**上（第三个窗口 `hud-overlay`，透明置顶、**点击穿透**，按实机底图标定投影；ADR-0071）。
- **对局历史**：记录块里点「查看历史记录」，回看 `matches\` 里已经落盘的每一局（时间 / 种子 / 战场 / 每人每回合的布阵与漏怪）；可定位文件、可删（两步确认）。
- **布阵 / 备战区分开**（ADR-0107）：每回合的干员按**站位**分两排 —— 上阵的最多 8 个（带「人事部文档 / 人事部记录」这类装备时 +1），其余在备战区；装备跟着人走（备战区那只身上的装备画在它自己的栏里），没装上的装备单独一排放在备战区上方。
- **自带（自选）棋子认得出是谁**（ADR-0115）：抓包 `300` 每人那份 squad 里带着「自选位 → 真实干员」，记录里直接显示干员与头像（名字查 `operators.json` 的 473 人全量花名册；头像靠 `pnpm data -AvatarsFrom …\dist\avatar` 补齐到 470 张）；确实没有头像时才写名字前两个字。
- **不抢焦点**：实况窗与覆盖层 `focusable: false`，点它不会把游戏挤到后台；只有信息窗可聚焦（它要能滚、能拖）。拖动走 `SetWindowPos`（不抢激活，游戏全屏时也拖得动）。
- **版本闸**（ADR-0183）：开扫前比对客户端构建指纹（`GameAssembly.dll` / `global-metadata.dat` 两个
  文件的大小）；不一致就不读内存（读错比读不到更糟），看板写「版本不符」，抓包那条线照旧可用。
- **两窗各自显隐**（ADR-0099）：应用栏 `hud` 切看板、`最小化` 收进托盘；`Ctrl+Alt+H` 只切信息窗；看板只在「游戏开着且在前台」时出现 —— 点信息窗不算离开游戏，切到别的程序才藏。
- **托盘**：左键切信息窗，右键菜单 `信息窗` / `hud` / `退出`；两个窗口都藏起来时它是唯一的入口。
- **生命值按万位缩写**（ADR-0103）：实况窗所有敌人卡上的生命都写 `2.32w` / `650w`（万位以下写原值），精确值在悬停末尾；信息窗的图鉴与详情卡仍是原值。
- **敌人四维只给预测值**（ADR-0101）：卡面是「图鉴白值 × 模式 × 回合」算出来的数；内存读数只用来对表，读数不成立或对不上时写一行 `[enemy-stat]` 进 `app.log`（`enemy-stats\` 里每局另落一份原始读数）。
- **单实例**：重复启动只会唤醒已在跑的那一个；`✕` = 退出进程。
- **自检**：标题栏右侧「ⓘ 自检」显示抓包 / 热键 / 数据包版本 / 窗口 / 前台 / 托盘；底部两颗按钮 —— 「导出诊断」（日志 + `summary.json` 落 `diagnostics\`，ADR-0184）与「打开数据目录」；点开是标题栏下沿的下拉，点面板外面就收起，不挡内容。

## 跑起来

```powershell
pnpm install
pnpm data -From ..\arknights_actool\dist-hud-data -AvatarsFrom ..\arknights_actool\dist\avatar        # 首次：导入静态数据包（≈40 MB，不入库）
pnpm dev                                             # 前端热更新（1430）
pnpm app                                             # 起 debug 版（需要 1430 的 Vite）

# 日常使用：release（已内嵌前端与数据）
src-tauri\target\release\stronghold-hud.exe
```

- **启动就要管理员**：清单是 `requireAdministrator`，双击会弹一次 UAC；拒绝 UAC 就不启动（ADR-0182）。
  没有它读不了游戏内存、建不了 raw socket、也加不上防火墙规则，所以不留半残状态；
- 抓包在进程内做（raw socket + `SIO_RCVALL`），启动时会给本 exe 加一条防火墙入站放行规则；被拦时自检会写「入站包被拦」；
- 数据与日志：`%APPDATA%\com.arknights.strongholdhud\`（`config.json` / `app.log` / `netsniff\` / `matches\` / `enemy-stats\`）。

## 开发命令

| 命令 | 作用 |
|---|---|
| `pnpm dev` / `pnpm build` / `pnpm type` | Vite / 构建 / 类型检查 |
| `pnpm app` `-Build` `-Restart` `-Cdp` | debug 实例（`-Cdp` 开 WebView2 调试口 9222） |
| `pnpm smoke` | 走 CDP 的冒烟：命令表 / 记录板可见 / 数据包可读 |
| `pnpm collect:enemy-stats` | （可选）dev 版 + CDP 现场盯拍；正常采集由 HUD 自动写 `enemy-stats\`（ADR-0058 §11） |
| `pnpm verify:enemy-scale` | 读 HUD 自动落盘的 `enemy-stats\` 对「模式 × 回合」加成表（银行家舍入） |
| `pnpm verify` | 结构验证（窗口、命令对齐、单实例、热键、自检、数据包、文档引用） |
| `pnpm data` / `pnpm data:check` | 导入 / 校验静态数据包 |
| `pnpm checksums` | 生成 `SHA256SUMS.txt`（发行件哈希，发布页随附；未签名发行件的核验手段） |
| `pnpm docs:index` / `docs:check` | 刷新 / 校对文档索引 |

发版不在这张表里：`.github/workflows/release.yml` 在 `v*` tag 上构建发行件（也支持 `workflow_dispatch` 干跑），
它自己下载数据包、逐文件对锁、出构建来源证明（ADR-0201）。

偏移契约（`scripts/il2cpp_contract.json`）是本仓的**只读输入**：重钉在维护者的私有取证仓完成，
本仓只接收钉好的版本。`include_str!` 把整份文件编进 exe，所以它必须留在能被编到的地方。

## 数据从哪来

`public/` 不入库，由 `arknights_actool` 的数据管线（解包 + 生成脚本）产出，再用
[`scripts/fetch_data.ps1`](scripts/fetch_data.ps1) 导入并校验 sha256。产物带 `manifest.json`
（游戏 Client / Data 版本 / 源 commit / 生成时间 / 每文件哈希），自检面板与 `pnpm data:check` 都读它。

## 结构

```
src/                 # 前端：HudApp.vue + 11 个纯内核 + api/configStore/types
src-tauri/src/       # Rust：hud（窗口/布局/热键）、memrounds（只读内存）、netsniff（抓包）、history（对局历史）、config/instance/win
packages/sph-kit/    # 与旧仓共享的领域层（数据加载 / 地图 / 盟约 / 敌人 / 富文本）
docs/                # 规格书：ADR / 操作手册（取证调研只在私有取证仓）/ 面向玩家
scripts/             # dev-app / fetch_data / dev_smoke / verify_hud / gen_docs_index
```

## 文档

改代码前先读 [`docs/README.md`](docs/README.md)：规格书按「ADR / 操作手册 / 面向玩家」分类，每篇开头一句「结论 / 决定」，正文是依据与边界。
代码注释里的 `docs/adr/00xx §N` 引用的就是这些文件。

**取证笔记不随本仓发布**：部分代码注释与 ADR 会引用 `docs/research/` 下的取证文档（内存偏移怎么摊开、
协议怎么拟合、地图怎么对上），那些只在维护者的私有取证仓 —— 在这里点不到是预期的，不是漏了。

**面向玩家**（发布页直接引用这几篇，不含实现细节）：

| 文档 | 内容 |
|---|---|
| [下载与安装](docs/player/01-下载与安装.md) | 两种形态、系统要求、装到哪、卸载 |
| [首次运行与权限](docs/player/02-首次运行与权限.md) | UAC、三块窗口、热键、托盘、数据目录 |
| [常见问题](docs/player/03-常见问题.md) | 对着自检那一页排查「看不到 / 没数据 / 报错」 |
| [反馈与问题报告](docs/player/04-反馈与问题报告.md) | 提问题要带什么、哪些是预期行为 |
| [更新日志](CHANGELOG.md) | 每个版本改了什么、已知问题 |

## 许可与声明

- **代码与文档**：[MIT](LICENSE)。可自由使用 / 修改 / 再分发 / 商用。
- **游戏素材与数据不在 MIT 范围内**：`public/` 里的静态表与美术由本机客户端解包得到，
  著作权归上海鹰角网络科技有限公司；本项目不主张权利，也不对其再分发授权。
  第三方依赖与素材的完整说明见 [NOTICE.md](NOTICE.md)。
- **非官方**：与鹰角无关联；「明日方舟」「Arknights」「卫戍协议」是其商标，本项目只做描述性使用。
- **只读**：不写内存、不注入、不挂钩子、不修改游戏文件、不收集遥测。
- **风险自担**：需要管理员权限、会读取游戏进程并监听回环网卡；这可能与游戏用户协议冲突，
  使用后果由使用者承担（详见 [NOTICE.md](NOTICE.md) §4）。

## 已知边界

- 游戏用**独占全屏**时 HUD 会被盖住（自检会提示）；窗口化/无边框不受影响；
- 抓包依赖管理员 + 防火墙放行；起不来时只有内存线，缺「开局常量」；
- 安装包是 `perMachine`（装到 `Program Files`）；卸载会删掉那条 `StrongholdHUD-NetTap` 防火墙规则，
  但**不删** `%APPDATA%\com.arknights.strongholdhud\` 里的对局记录与配置；
- 记忆里的内存偏移会随游戏版本变化，届时由 `arknights_actool` 那边重新取证后同步过来。

