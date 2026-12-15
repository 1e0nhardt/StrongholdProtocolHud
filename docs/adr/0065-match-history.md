# ADR-0065：对局历史（回看 `matches/` 里已经落盘的每一局）

> **决定**：在「对局记录」块里加**第三段视图**——列表（扫 `matches\` 的每一份记录）+ 详情（同一段玩家卡片，数据换成落盘那份）。不新增窗口、不新增组件、不改落盘格式：读取由 Rust 新增的四条命令（`history_list` / `history_get` / `history_delete` / `history_reveal`）完成，摘要按 `mtime + size` 缓存；删除同时摘掉 `saved-seeds.tsv` 的那一行。
>
> **2026-12-15（ADR-0214）**：摘要与详情里的结算 / 奖杯派生改由 `settlement` 的
> `settle_of_json` / `trophy_of_json` 提供；摘要字段、详情输出与落盘格式不变。
>
> **2026-12-06（ADR-0108）**：§2.4 的两处单份「定位」（列表行 / 详情头）已删，只留列表底部的「在文件夹中显示」；详情标题行新增「‹ 返回列表」。三段视图、四条命令与落盘格式不变。
>
> **2026-12-06（ADR-0109）**：「本局 / 历史」分段整套删除（进历史只走本局底部入口，回退是工具栏两级返回键）；历史列表行与详情头重做成「时间 / 我的策略 / 首领 / 隐藏首领 / 特训」图标 facts 卡，`detailHeadOf` 退役。三段视图、四条命令与落盘格式仍不变。
>
> **2026-12-06（ADR-0112）**：§2.4 的「列表在 `max-height` 容器里滚」已废 —— 记录块搬进信息窗后，滚动只走 `.ia-body`，`.hist-list` 不再自设固定高度与内层滚动条。

- 相关：ADR-0047（对局记录） · ADR-0050（对局会话与结算落盘） · ADR-0039（组件模型） · ADR-0051（浮窗收起） · ADR-0063（界面文案口径）

## 1. 背景

落盘这一侧早就完成了：进结算（或确认中途退出）写一份

```
%APPDATA%\com.arknights.strongholdhud\matches\match-<本地时间>_<seed>-<场景地址>.json
```

顶层字段是 `savedAt / startedAt / endedAt / endReason / stageSeed / phase / scene / netScene / status / hudRun / records`，一局一份、靠 `saved-seeds.tsv` 按 seed 去重。缺的只是**读回来**：ADR-0047 §8 当时写的是「HUD 不回读历史记录，历史只留在 `matches/` 里」。

本机现有的 4 份样本（3 份 `settle` + 1 份 `abandoned`，共 1.04 MB，单份 84 ~ 345 KB）暴露了三条必须在读侧吃下的边界：

| 样本 | 事实 | 读侧要做的 |
|---|---|---|
| 中途退出那份 | **没有 `status`**，`phase = 准备阶段`，`hudRun.enemyTypes` 为空 | 回合数退回 `records.players[].rounds[].round` 的最大值；特训留空 |
| 03:48 那份 | `records.escapes` 流水 254 条，`status.escaped` 只有 83 | 「漏 N」只能是**流水累计**（与记录板同口径），不并排两个数 |
| 全部 | `hudRun.battlefieldNo` 是两位字符串（`"02"` / `"09"`），缺了还能从 `netScene.stageId` 的 `_mNN` 解 | 编号按字符串原样带；中文战场名由前端查 `autochess_levels.json` |

## 2. 决定

### 2.1 形态：记录块里的三段视图，不是第八个窗口

`recView` 三个取值，共用同一个 `section`、同一段卡片标记：

| 视图 | 数据源 | 内容 |
|---|---|---|
| `live` | `rounds-update` 推来的 `Records`（内存记录本） | 现在这块（本局每位玩家的卡片） |
| `list` | `history_list`（磁盘摘要） | 按天分组的行：时间 / 回合数 / 人数 / 漏怪 / 结束方式 / 种子 / 战场 / 四位玩家 |
| `detail` | `history_get`（整份 JSON） | 详情头（时间·结果·时长 / 种子·战场·首领 / 特训 / 规模）+ **同一段玩家卡片** |

为什么不是新组件窗（`hud-history`）：

1. 一个新组件要对齐六处（台账 / `PaneKind` 与四个定长数组 / `tauri.conf.json` / capabilities / `rootLoaders` / 预览），还要**常驻一个 WebView2 渲染进程**——历史回看是低频动作，不值得；
2. 记录块本来就是「看每一局」的地方，切一下比再记一个窗口位置更符合直觉；
3. 卡片不必抽组件：详情与列表在同一个窗口里互斥渲染，数据源换掉就行，`HudApp.vue` 不复制那 150 行标记。

入口在**本局卡片的最后一行**（`查看历史记录 ›`），不放标题行——那行已经排了开始/结束时间、种子与摘要，380 宽塞不下第四样东西。

### 2.2 数据层：`src-tauri/src/history.rs`

| 命令 | 作用 | 要点 |
|---|---|---|
| `history_list` | 扫 `matches\`，每份一条摘要 | 按 `startedAt` 倒序；摘要按 `mtime + size` 缓存 |
| `history_get` | 读整份原样返回（`serde_json::Value`） | 结构不定义成 Rust 类型：前端只挑要用的格，字段演进不牵连读侧 |
| `history_delete` | 删文件 + 摘 `saved-seeds.tsv` 那一行 | 文件先删；索引写不进去不谎报失败 |
| `history_reveal` | `explorer /select,` 定位；不给文件就打开目录 | 只支持 Windows |

五条硬约束：

1. **认文件、不认路径**：前端只传文件名，`is_match_file` 白名单（`match-` 前缀、`.json` 后缀、只允许字母数字与 `-_.`、拒绝分隔符 / 冒号 / `..`），`match_path` 再验一次父目录就是 `matches\`。IPC 面不给任意读盘口子。
2. **一条摘要不许因一格缺失而失败**：`summary_of` 逐格取，`netScene → scene → hudRun` 回退；整份解析失败也返回一行（`parseError` 非空，仍可删）。
3. **不占主线程**：四条命令都是 `async` + `tauri::async_runtime::spawn_blocking`；列表首次解析 4 份约 10 ms，几百份也只付第一次。
4. **只读红线**：除 `history_delete` 的删文件与索引重写，没有任何写操作；不碰游戏进程。
5. **一局一份的账要跟着走**：`saved-seeds.tsv` 里那一行代表「这一 seed 已经落过盘」。删了文件留着账，同一局以后就不会再写出来——所以删除必须同步摘行（纯函数 `index_without`，单测覆盖）。

### 2.3 前端内核：`src/matchHistory.ts`

纯函数，不碰 fetch / DOM（与 `hudRecords.ts` 同一分层）：

| 函数 | 产出 |
|---|---|
| `stampOf` / `clockOf` / `dayKeyOf` / `dayLabelOf` | `11-29 21:04`、`21:04`、`2026-11-29`、`今天 / 昨天 / 11-29` |
| `durationOf` | `50 分钟` / `2 小时 05 分` |
| `resultOf` | `结算` / `中途退出 · 第 8 回合` / `结束原因未标注` / `解析失败` |
| `lineOf` / `playersLineOf` / `playersTipOf` | `15R · 4 人 · 漏 109`、`1e0nhardt(我)❤19 · 太易❤28 …` |
| `groupByDay` / `sortMatches` | 按 `startedAt` 的倒序与分天（跨零点算开局那天） |
| `leaksOf` / `maxRoundOf` | 流水漏怪、打过几回合（`status.round` → 记录回合号） |
| `matchSourceOf` | 落盘 JSON → `{ records, session, seed, selfIndex }`，卡片直接吃 |
| `detailHeadOf` / `fileTipOf` | 详情头第一行（时间 / 结果 / 时长）、文件悬停。`detailHeadOf` 已由 ADR-0109 删除（详情头改成图标 facts 卡） |

详情第二行（种子 / 战场 / 首领 / 模式）不放在内核里：首领名与模式名要查数据表（`bossName` / `modeLabelOf`），内核不碰表，界面也不该把 `boss_11` / `mode_multi_abyss` 这种 id 印给玩家（ADR-0063）。

`matchSourceOf` 的 `session` 与实时那份**同名同形**（`startedAt` / `endedAt` / `phase`），所以 `sessionTextOf` / `sessionTipOf` 不用改就能画历史。`saved` 恒为 `null`：路径只有 Rust 有，界面上不重复写。

### 2.4 交互

- **列表**：滚动交给信息窗的 `.ia-body`（ADR-0112；原来那套 `max-height: 440px` 的内层滚动已删）；每行三层的点击目标只有整行、`定位`、`删除`（单份「定位」已由 ADR-0108 删掉，可点的只剩整行与 `删除`；打开整个 `matches\` 的入口留在列表底部）。首领写名字（`bossName`），不把 `boss_11` 这种 id 印给玩家。
- **详情**：卡片容器在详情里有 `max-height: 520px` 的上限并内部滚动 —— 一局 15 回合、每人十几枚棋子，展开自己那块就有一两千像素高，不设上限会被窗口夹到屏幕外、下半截看不见。本局（live）**不加**这个上限，高度保持用户看惯的样子。
- **删除**：两次点击（第一次变「确认删」，3 秒不复位），没有弹窗——窗口 `focusable: false`，弹不出也接不住对话框。
- **两种失败分开**：读整份失败 = 致命（详情里只写原因，没有卡片）；删 / 定位失败 = 非致命（卡片照常看，只在详情头下面补一句红字）—— 不能因为一次删除失败把还能看的内容一起藏掉。
- **没有输入框**：同一原因，不做搜索、不做筛选框；按天分组 + 倒序已经够找一局。
- **自动刷新**：`live.session.saved` 变了（这一局刚落盘）就 +1 个计数，列表挂着就重扫一遍，打完一局立刻多一行。
- **折叠状态**：与本局同一套（自己展开、别人折叠），换局 / 换文件才清。「换文件」也走同一个 `recResetKey`，不再为历史写第二支 watch。
- 列表 / 详情状态**不落盘**，各窗口各记各的——与 ADR-0051 的「收起」同口径。

## 3. 边界

1. **`records` 之外的东西只当摘要**：`netScene` 的每人禁用干员、`status.players[].connect` 这类不进列表与详情（详情只看卡片 + 时间 / 种子 / 战场 / 首领 / 特训）。
2. **漏怪口径只有一种**：整局流水累计（与记录板上看到的「漏 N」一致）。`status.escaped` 是结算那一拍的联防漏怪数，不参与展示。
3. **同名文件不合并**：同一 seed 历史上可能真有两份（ADR-0050 §8 记过一对）。列表按文件如实列出，不按 seed 去重、不自动删。
4. **解析失败仍可见**：标红一行、不可打开、可删；不让一份坏文件把整个列表变成空态。
5. **`mine` 判断在 Rust**：摘要里每位玩家带 `me`（`index == selfIndex`），前端不重新推。
6. **当前正在打的那一局不在列表里**：它还没落盘。列表只回答「已经存下来的」。
7. **容量不设限**：`matches/` 继续不轮转（ADR-0047 §8 的口径）；删除是唯一的清理手段，用户自己决定。

## 4. 验证

- `cargo test --lib` 钉住九条：正常结算那份的摘要（种子 / 战场 / 首领 / 特训 / 自己 / 漏怪 / 回合）、中途退出那份没有 `status` 也能给摘要、缺 `hudRun` 时战场从 `stageId` 解、文件名白名单挡越界与陌生文件、列表倒序、删一份摘掉索引里那一行、解析失败也给一行、摘要序列化是 camelCase（前端字段名）、目录层整条链路（扫 → 读 → 删 + `saved-seeds.tsv` 同步，临时目录跑，不依赖 AppHandle）。另有一条 `#[ignore]` 的真机探针（本机有 `matches\` 才跑），把真实几份的摘要打出来核对。
- `scripts/verify_hud.mjs` 钉住：四条命令都在命令表、白名单与父目录校验、`spawn_blocking` 与缓存、`index_without` 同步索引、内核函数齐全且写明漏怪口径、列表组件只用三条命令且**行内没有输入框**、记录块的三段视图与 `rec-detail-head` / `rec-hist-entry`。
- `pnpm smoke` 覆盖命令面：`history_list` 能调通、摘要字段是 camelCase 且按开始时间倒序、`history_get` 能读出整份（`records.players` 是数组）；**不删、不定位**（那两条会动用户的盘）。
- 手工：真 app 里记录块底部「查看历史记录 ›」→ 列表 → 点开 08-14 那份 `abandoned`（无 `status`）→ 返回本局；删一份后列表少一行、`saved-seeds.tsv` 同步少一行；把某份 JSON 改坏后列表标「解析失败」且可删；详情卡片在 520 高的容器里滚得动。
