# 卫戍协议 HUD：界面逻辑 / 中间产物 / 依赖关系

> **结论**：HUD = **实况窗** `hud`（游戏状态 / 盟约 / 悬赏，固定 320 宽、高度跟内容、**整窗透明、一直收鼠标**，ADR-0094）+ **信息窗** `hud-info`（敌人图鉴 / 棋子图鉴 / 对局记录 / 内存转储，普通置顶窗、可自由缩放）+ 游戏画面上的路线覆盖层 `hud-overlay`（ADR-0071，仍点击穿透）。两个记录板家族窗口共用一份 `HudApp.vue`，按窗口 label 分成 `live` / `info` 两组画。数据来自两条互不依赖的输入线（**网络旁路** / **只读内存**）加一份构建期静态数据；OCR 那条线已从 HUD 下线。本局状态收敛到 `config.hudRun`（`HudRun`），窗口位置 / 尺寸收敛到 `hudPos` / `hudInfoPos` / `hudInfoSize`。本篇是结构索引：哪一层在哪、数据从哪到哪、改一处牵动哪几处。

相关 ADR：0037 / 0038 / 0041–0044 / 0046 / 0047 / 0049–0050 / 0053–0055 / 0057–0062 / 0063 / 0065 / 0068 / 0069 / 0071–0091（标题见 `docs/adr/`）。

## 0. 一句话结构与四条边界

```
   静态数据（构建期，public/data/*.json） ── dataApi（fetch + 内存缓存）
                                                 │
   ① 网络旁路 ─┐                                ▼
   ② 只读内存 ─┼──→ HudApp.vue（3 个 webview：纯内核 → 视图 → 模板）──→ 画面
               │        │ resize_hud（实况窗） / 窗口自身缩放（信息窗）
               │        ▼
               │   config.json（hudRun / hudPos / hudInfoPos / hudInfoSize /
               │                act3StageCalibrations / act3OverlayHomography / chessBonus）
               │        │ 结算那一拍（Rust 侧）
               │        ▼
               └──  matches/match-*.json.gz（旧 .json 仍可读）+ saved-seeds.tsv
```

| # | 边界 | 事实 |
|---|---|---|
| 1 | **HUD 不做设置** | 没有设置态，无手填首领 / 3 类 / 禁用盟约 / 战场入口（ADR-0037 §14、ADR-0046）；改本局身份只能经那两条输入线。也没有「组件开关」——七块常显（ADR-0091 §3）。 |
| 2 | **HUD 不是面板** | 面板是 1100×760 不透明大窗；HUD 是透明置顶窗（实况窗 320 宽、信息窗用户拖），不进任务栏，独占全屏会被盖住（ADR-0012）。 |
| 3 | **窗口位置 / 尺寸只经 Rust 落盘** | 拖动 / 缩放停手 400 ms 后由 Rust 写 `hudPos` / `hudInfoPos` / `hudInfoSize`；前端只报实况窗的内容高度（`resize_hud`）。 |
| 4 | **多窗口同步只走整份替换广播** | `hud-run` / `rounds-update` 都是整份，不做增量补丁（补丁没有版本号，乱序会拼错）；布局 / 浮窗那套广播（`hud-layout` / `hud-pane-shown`）已随 ADR-0091 删除。 |

## 1. 界面逻辑

### 1.1 窗口清单（3 个）

三个窗口都是**预建 + 隐藏**，显示由 Rust 逐窗决定（ADR-0099）：**信息窗**按 `Ctrl+Alt+H` / 托盘左键 / 应用栏「最小化」；**实况窗**按「`hud` 意图 && 游戏开着 && 前台是游戏或本 HUD」（点信息窗不算离开游戏，切到别的程序才自动藏）。共同参数：透明 / 置顶 / 无边框 / 无阴影 / 不进任务栏 / `focus:false`。

| label | 角色 | 尺寸 | 焦点 |
|---|---|---|---|
| `hud` | **实况窗**：游戏状态 / 盟约 / 悬赏；**整窗透明、一直收鼠标**（ADR-0094） | 宽固定 **320**，高 = 内容（`resize_hud`，夹在 `[220, 屏高−48]`；首次落在右上角） | `focusable:false`（点了不把游戏挤下去） |
| `hud-info` | **信息窗**：敌人图鉴 / 棋子图鉴 / 对局记录 / 内存转储（四个分段 Tab，转储只在开发构建） | 用户拖（默认 560 × 820，最小 320 × 240），存 `config.hudInfoSize`；首次落在实况窗左边 | `focusable:true`（要能滚、能拖、能用下拉） |
| `hud-overlay` | 游戏画面上的路线覆盖层（ADR-0071）：点击穿透、跟随游戏客户区、不参与布局 | 910 × 512 起（按客户区物理像素重摆） | `focusable:false` |

`tauri.conf.json` 的初始高度只是「前端还没量出内容高度」时的第一帧（实况窗 556）。

**两窗各自的显隐（ADR-0099）**：信息窗 = 自己的 bool（`Ctrl+Alt+H` / 托盘左键 / 应用栏「最小化」）；实况窗 = `hud` 意图 && 游戏开着 && 前台是游戏**或本 HUD 自己的窗口**（前台轮询 400 ms，ToolHelp 认 `Arknights.exe`；藏要等 700 ms，显示立刻）。两者都藏起来时，**托盘图标**是唯一的可见锚点（左键切信息窗，右键菜单有 `hud` 与退出）。

### 1.2 块台账：七块、两组、常显

台账只有一份：`src/hudSections.ts` 的 `HUD_SECTIONS`（7 条）。每组画哪几块、`HudApp.vue` 的渲染顺序、`verify_hud` 的分组断言全从它派生。

| 块 id | 名字 | 归哪个窗口 | 说明 |
|---|---|---|---|
| `status` | 游戏状态 | 实况窗 `hud` | 计数行（特异 + 本局 3 类）+ 本局首领（R15 起加隐藏首领）+ 本回合出怪卡片 |
| `bonds` | 盟约 | 实况窗 `hud` | 本局可用的主要 / 附加盟约 |
| `bounty` | 悬赏 | 实况窗 `hud` | 本回合额外怪 + 6 张候选卡 |
| `enemies` | 敌人图鉴 | 信息窗 `hud-info` | 7 类特训 + 首领，点开是头像网格 |
| `chess` | 棋子图鉴 | 信息窗 `hud-info` | 一格一名干员，点开看这一枚 |
| `records` | 对局记录 | 信息窗 `hud-info` | 三段视图：本局 / 历史列表 / 某一局详情（ADR-0065） |
| `debug` | 内存转储（临时） | 信息窗 `hud-info` | 每拍内存读数摊成等宽文本（ADR-0049，**现在常显**） |

没有「显示 / 浮动」两个开关，也不再有「浮出 / 收回 / 收起」——一块要么属于实况窗，要么属于信息窗，且总是画着（ADR-0091 §3）。`records` 内部的三段视图是同一个 `section` 里的 `recView`，**不是新块**。

实况窗的 `bounty` 块还有一条门控：两段都空、又不在悬赏档时**整块不画**（不让实况窗凭空空一截）；其余六块无条件渲染。

### 1.3 两个窗口的版面

```
实况窗 hud（宽 320，高 = 内容；整窗透明、一直收鼠标；ADR-0093 之后**没有标题栏**）
  [主体]  ⓪ 本局首领（一张薄卡；R15 起多一枚隐藏首领）      ← **整条块头是拖动柄**（ADR-0098 / ADR-0100），折叠走右侧箭头
          → ① 盟约（一张薄卡，读到禁用集才铺图标；块头可折叠）
          → ② 游戏状态（出现回合计数 / 本回合出怪 + 四维；两张薄卡，各自可折叠）
          → ③ 悬赏（只在该档出现；块头可折叠；卡与②的出怪卡同一套，ADR-0102）
  [遮罩]  详情卡（fixed）：从出怪卡片 / 首领卡点开的，带「回合 N」页签与飞行路线
  （难度 / 回合 / 阶段 / 倒计时那一行与战场行都不在看板上，见转储的「看板头」与「本局战场」）

信息窗 hud-info（尺寸由用户拖，正文滚动；ADR-0092 的「信息应用」壳）
  [44] 应用栏   卫戍 HUD · 状态标 · 自检 · hud · 最小化 · 退出（常驻按钮）   ← sticky，整条是拖动柄
  [44] 分段 Tab 敌人图鉴 | 棋子图鉴 | 对局记录 | 转储（开发构建才有）
  [48] 工具栏   左：计数与说明；右：筛选（等阶 / 视图 / 本局·历史）
  [40+] 筛选条  敌人 = 类型 chips；棋子 = 等阶 / 核心 / 附加盟约三枚胶囊（展开铺 chips，换行、不横滚）
  [主体]       敌人（sticky 类型筛选条 + 网格/列表）/ 棋子（网格/列表）/ 记录（玩家卡 + 15 回合表）/ 转储
  [详情]       一页（从应用栏下沿开始，不盖应用栏）：敌人图鉴卡 / 棋子详情，同一套头部 + `‹ 敌人图鉴 / ‹ 棋子图鉴`
```

| 头部部件 | 口径 |
|---|---|
| 标题 | 实况窗**没有标题栏**（ADR-0093）；信息窗 `卫戍 HUD`（无回合箭头、无模式徽章，ADR-0046 §2.3） |
| 状态标 | 不可点的 `<span>` / `.ia-stat`（ADR-0060）：`等待进局 / 扫描中 / 已连上 / 已就绪 / 未提权 / 读不了`，颜色分档，悬停给原因；**只在信息窗**（实况窗的标题栏已删） |
| 搜索 | **没有**（2026-12-06 去掉）：图鉴页只靠筛选条，信息窗不设输入框 |
| 穿透 | **没有**（ADR-0094 删除）：实况窗一直收鼠标，应用栏那枚开关与 `Ctrl+Alt+L` 一起下线；路线覆盖层 `hud-overlay` 仍是穿透的（它不该吃鼠标） |
| 自检 | **只在信息窗**：应用栏里的胶囊（ADR-0062），点开是下沿下拉 |
| 退出 | **信息窗应用栏最右**：退出进程（`close_hud` = `app.exit(0)`），不是隐藏 |

### 1.4 七块内容各自的逻辑

| 块 | 输入 | 显示与口径 | 交互 / 空态 |
|---|---|---|---|
| ⓪ 游戏状态 `status`（ADR-0044 / 0095） | `LiveStatus` + `LiveScene` + `HudRun` + 关卡数据 | 三张薄卡（块头 = 2px 金线 + 9px 大写字距）：出现回合 / 本局首领 / 本回合出怪。计数：图标 24 在左、名称右上、计数右下，四项挨着排（不铺满整行），本回合那一类用 inset 金边 + 8% 金底；`doneOf` 只数 `回合号 ≤ 当前回合`，分母 = 整局该类回合数（REQ-HUD-027）。首领卡两枚（本局首领永远有；**隐藏首领第 15 回合起才出现**，ADR-0093 §5），头像 38 + 名字 + 「最终领袖 / 隐秘核心」+ **下排四维**。出怪卡片 `roundCardsOf`：`compositionOf` 定成员，只数优先 `mapModel.predictedRoundCount`，给不出正数退内存实测（`src:"live"`，压暗一档），不一致挂橘色 `≠`；排序 特训 → 首领 → 精英 → 普通，一律两列（ADR-0169 起不再有占整行的大卡）；每张卡 = 头像 + 名字 + 类别·攻击性（`远程(1.7) 法术`，ADR-0170；不再写战力） + `×N` + **2×2 四维**（数字按实况窗口径收，万位以上写 `1.17w`，悬停补原值，ADR-0103；白值被关卡覆盖时写「覆盖 生命 24000（关卡 h07_08）」并挂一枚「覆盖」标，ADR-0205）。难度 / 回合 / 阶段 / 倒计时那一行与战场行**都不在看板上**（ADR-0093 §3，转储里仍有）；**悬赏选卡屏（R3 / R9 / R11 的 `state=2/103`）整块不画**，选完立刻恢复（ADR-0195） | 点卡片 → 详情卡；空态「本回合还没有出怪数据」 |
| ① 盟约 `bonds` | `autochess_bonds.json` + `HudRun.bannedBonds` | 只列**可用**，分核心 / 附加两组（附加组含 5 个特殊盟约）；一张薄卡，**组内沿用原来的排版**：30px 圆盘 + 9 列网格、名字在盘下面、组标题带旗 / 星字形（ADR-0095 §6）；字形走 `HudIcon kind="bond"` 台账。禁用集没读到（`bondsReady=false`）→ **只留一行提示，图标行整块不画**；读到才铺（ADR-0093 §4，不许把全部盟约假装成可用，REQ-HUD-027） | 无（HUD 无手点禁用） |
| ② 敌人图鉴 `enemies`（ADR-0046） | `autochess_enemies.json`（`specialEnemyInfoDict` / `bossInfoDict`）+ `enemies.json` | 类型是**筛选条件**（内容区顶部 sticky chips：全部 / 特异 + 8 类 / 首领，**窗口窄了换行、不做横滚**），网格默认、列表可切；点「首领」→ 数据里全部 16 只，本局那两只挂「本局」 | 点敌人 → 详情卡（图鉴入口开的卡：不画路线，只有级别页签 / 图鉴原值） |
| ③ 棋子图鉴 `chess`（ADR-0089） | `autochess_chesses.json`（`charChesses`）+ `autochess_garrisons.json` + `public/avatar/` | 按干员一格（144 名），筛选条里是**三枚胶囊**：`等阶 · 全部`（单选 全部 / Ⅰ–Ⅵ）、`核心盟约`（10 项 + `无核心`）、`附加盟约`（15 项，附加里的绝技本季 0 名干员不参与）；点开在下方铺该组 chips，**组内多选取交集**（要同时具备），选中后胶囊上写着条件（`核心 · 炎` / `核心 · 2`），工具栏只留计数与视图切换；**默认网格、列表作切换**（ADR-0092）；两页都**不显示「初始 / 精锐」**——那是详情页的态切换。详情的模式内数据 = 等阶 / 态 / 练度 / 盟约 / 卫戍特质 + 基础面板（右上「养成」下拉：无加成 / 精一1级 / 精二1级 / 精二60级，默认精二60级、每名干员独立记在 `config.chessBonus`；精锐态左侧再加「模组」下拉（选模组类型；证章即无模组，不设「无」项；等级固定取棋子 `equipLevel`）/ 技能图标栏（actool 的图标 + 技力角标）/ 特性 / 天赋（后四项按棋子练度算，含模组；四份干员数据约 7.3 MB，第一次点开详情才读）。自选（DIY）与装置 / 法术棋子不列（没有干员 / 头像 / 面板） | 点格子 → 棋子详情（压在看板上）；空态「还没读到棋子数据」/「这一档没有棋子」 |
| ④ 悬赏 `bounty`（ADR-0040 + 0057） | `LiveBounty` + `bountyModel` + `302` 的候选段 | 门控：`本回合有额外悬赏怪 \|\| 有候选卡 \|\| 处于悬赏档回合` 任一成立才画（不再有「浮窗态永远画」）。**时效**（ADR-0057 §2b / ADR-0087）：选卡阶段一过（`2 特训备战` → `3 备战`）选项就整组收，不等回合翻页；过了这一档最后一场（R3 → R4、R9 / R11 本回合）选卡与额外怪一起收，`bountyKeys` 清空；读不到当前回合时改按 `302` 的 `finTs`（选择截止 + 30 s）兜底。**「已选」那张卡**（§2c）在候选收起后继续挂到这一档收尾。`bountyNow`（内存）：`LiveBounty.extra` = 本回合额外加的怪，四维按该回合 `scaleAtRound`，`×N` 只在 `>1` 挂；悬赏选卡屏里不画（ADR-0195）。`bountyPicks`：`playersQueue[].choice` 的「谁选了第几张」。`bountyOffer`（抓包）：`302` 下发的 6 张卡（ADR-0061），`unitId` 查 `autochess_bounties.json`；一个悬赏都查不到的非悬赏档（R11 的装备 / 策略奖励）改由 `bountyOtherSlots` 画（ADR-0068）。**四段卡都用出怪卡那张卡**（`.st-*`，ADR-0102）：头像 28 + 名字 + 第二行小字（`本回合额外` / `已选 · 接下来两场` / 几场 / `装备 · 3 阶`）+ 右侧 `×N` + 2×2 四维；两列网格，描边区分「马上要打 / 自己选的 / 点不开」 | 点卡 → 详情卡（飞行路线在那儿）；收尾时清候选与这一档的状态 |
| ⑤ 对局记录 `records`（ADR-0047） | `Records`（`RecBook`）+ `LiveSession` + `autochess_chesses` / `autochess_bands` | 标题行 开始 / 结束时间 + 种子 + 摘要；`lobbyPlayers` 单独画匹配阶段，不参与身份判定。每人一张可折叠卡（`playerViewsOf` / `collapsedOf`，自己第一且默认展开）：卡头 = **初始策略** + `最终血量/开局血量` + 漏怪；正文是**15 回合表**（回合 / 盟约 / 商店 / 漏 / 掉血），点一行展开布阵与备战区 —— `R#` + 换了的策略（`⇄`）+ 有成员的盟约（字形 + **层数**，服务端层数；人数没读到时写 `?`；**激活的始终在前**，两段内按层数降序，ADR-0105）+ 未激活整条压暗到 40%（激活用正文白 + 强调色层数）+ 商店等级 ②布阵（**上阵的干员块**：头像 32 + 下方 2 个装备栏，空栏也画；「大丑」6 个，ADR-0106；上阵与否按站位 `pos > 0` 分（`0` = 没摆放、负数 = 整备区槽位，都算备战区），ADR-0107）③未装备（没装上的道具单独一排，在备战区干员上方）④备战区（`pos <= 0` 的干员，同一套块，身上的装备画在自己的栏里，ADR-0107）；**精锐干员金框**；另有悬赏归属 + 选卡流水。策略按 (回合, 玩家) 记 `band / skill`，导出压成变化点，只在变过时标 `⇄`；**自己那张卡的漏怪明细下方**另有「一次性道具」一行（本机上行 323 的装备使用，只列 `trapDuration = 0` 的消耗型，ADR-0225），其后是「商店」流水（每次刷新的整版货物 + 成功买入 + 卖出干员，ADR-0232，只记本机） | 点卡头折叠 / 展开；列表 / 详情两段视图（ADR-0065）；无记录画空态 |
| ⑥ 内存转储 `debug`（ADR-0049） | `hudDebug.dumpOf({...})` | 战场底图（常规场地）+ 等宽文本（会话 / 状态 / 场景 / 4 人布阵与盟约 / 回合历史 / 漏怪 / 悬赏 / 出怪卡片 / 排期 / 旁路计数） | 块头「复制」+「盟约层数」探针（ADR-0047 §3.3）+「棋盘格」路线测试（ADR-0080）+ 机位档位（ADR-0083）；**常显在信息窗**（ADR-0091 §5） |

详情卡 = 图鉴卡（`EnemySheet.vue`，从 actool 搬来、去掉登场 / 模型）：顶部信息框 / 能力 / 级别页签 + 12 项数值 / 天赋 · 技能原始参数（默认折叠） / 相关敌人。在信息窗里它和棋子详情是**同一种页**（ADR-0092 §9）：从应用栏下沿开始、铺满正文，头部 44 头像 + 名字 + 11px 副标题 + 右上 `‹ 敌人图鉴`；实况窗里是同一张卡的居中遮罩版（`inset: 0`）：**样式与图鉴页一致**（同一个 `EnemySheet`，头部 44 头像 / 11px 副标题 / 24px chip），只多一层深色底板（圆角 6、发丝边，去掉原来的通栏金线）；配色不追图鉴的浅色壳（ADR-0104）。`级别 N` 是图鉴原值；从当回合敌人 / 首领卡进来时页签末位多一个 `回合 N`（生命 / 攻击乘当回合加成，首领生命走 `bossInfoDict[].bloodDataDict[mode]`），默认停在这一页（这一页的白值先吃关卡覆盖，被覆盖的格子标 `*`、表下写明来源，ADR-0205）；图鉴入口没有这一页（ADR-0088）。路线块 `detailRouteVisible`：图鉴入口的不画；本局首领永远有；悬赏怪只有飞行那只走 `bountyHostRoute`；其余只有 `needsRouteMap(motion) === "FLY"` 才出现。一条一行一色，有战场且标定过 → 叠在 910×512 底图（单应变换），否则网格；首领关 14/15 的地图跟本局首领走。

### 1.5 尺寸、位置与焦点

- **实况窗**：宽固定 320（`hud.rs::HUD_WIDTH` 唯一来源，`tauri.conf.json` 与 `style.css` 的预览宽度都跟着它，`verify_hud` 对拍）；高 = 内容：`ResizeObserver` → `resize_hud(h)`，2px 死区，夹在 `[220, 屏高−48]`。
- **信息窗**：`resizable: true`，尺寸由用户拖（默认 560 × 820；缩放在窗口边上拖 —— 原生 `resizable`，界面里不再画手感指示器）；`Resized` → 防抖 400 ms → `config.hudInfoSize`（逻辑像素）。根元素自己只负责铺满（`overflow:hidden`），滚动在正文 `.ia-body` 里（应用栏 / Tab / 工具栏是固定行；`scrollbar-gutter: stable` 让切 Tab 时壳层不横跳）；配色走 `--ia-*`（把 `--ak-*` 整体重定向到中性色），实况窗的方舟金黑不受影响。默认网格、列表作切换；图鉴页不显示「初始 / 精锐」（那是详情页的态切换）。
- **位置记忆**：`Moved` → 安静 400 ms → `config.hudPos`（实况窗）/ `config.hudInfoPos`（信息窗），每屏夹取回屏内。
- **首次摆放**：实况窗右上角；信息窗贴在实况窗左边（左边放不下贴右边，都放不下落左上角）——两窗不叠。
- **不抢焦点**：实况窗 `focusable:false`，打开 / 点击都不激活窗口（独占全屏仍会盖住，ADR-0012）；信息窗 `focusable:true`，它是唯一能点、能滚、能拖的那一面。
- **不穿透**：实况窗从 ADR-0094 起**一直收鼠标**（不再 `set_ignore_cursor_events`），`Ctrl+Alt+L` 与信息窗那枚开关一起删；拖动走**首卡块头**（前端 `pointerdown` → Rust `SetWindowPos`，不要求窗口激活，ADR-0100），窗口顶上不再有透明带。`focusable:false` 保证点击不抢焦点。

## 2. 数据流：两条输入线 + 一份静态数据

### 2.1 网络旁路（ADR-0059；app 启动就开，不等 HUD）

```
netsniff::start()                        （lib.rs setup，一次）
  └─ 进程内一条采集线程（ADR-0171：raw socket 直接在 Rust 里，不再拉 python 子进程）
       ├─ raw socket + SIO_RCVALL（要管理员）收本机 TCP
       ├─ 断帧 [u32 体长][u32 消息号][体]，认 6100 / 6101
       ├─ 300 AllStateSyncDn  → 解码 → scene.json（+ 300-<unix>.json 存档）
       ├─ 802（匹配）        → 早一步写 scene.json（seed=0，不触发自动开扫）
       └─ 对局连接断开 / 长时间无包 → 删 scene.json、写 ended.json
  └─ 落盘的这几份给自己（含下一进程）读：snapshot() / stats() / ended_at()
       └─ net_state 命令 → HudApp.net（每 2s 轮询）→ netScene
```

- **`300` = 开局常量**：模式 / 战场 `stageId` / 首领 / 隐秘核心 / 种子 / 10 条禁用盟约 / 4 名玩家（昵称 + 策略 + 每人禁用干员）/ 本局 3 类特训；进局第一帧就有，比进对局早约 60 秒。
- **并入 `HudRun`**：`netScene` 是 computed，`watch([live, acEnemies, netScene])` 写 `enemyTypes`（正好 3 个）、`bossId`、`bannedBonds`（非空）、`battlefieldNo`（`stageId` 的 `_mNN`）；`modeId` 优先取它。
- **结束信号**：`net.endedAt` 变化 → 清 `HudRun` 本局字段。启动兜底：`lib.rs` 见 `ended.json` 在而 `scene.json` 不在，直接清 `config.hudRun`。

### 2.2 只读内存（ADR-0042/0043/0054/0060；自动开关）

```
netsniff::spawn_auto（每 1.5s 一拍，Rust 一条线程）
  ├─ 看到 scene.json 的 seed ≠ AUTO_SEED  → memrounds::start(force = true)
  └─ 看到 ended.json + 宽限 15s         → 复核内存阶段 → memrounds::stop()
        （内存还在 2/3/4/5/6/100~103 → 判为误判，IgnoreEnded，继续扫）

memrounds::start(force)
  ├─ force=false：上一轮对象还活着 → 只确认身份，不扫堆（快路）
  ├─ force=true ：按锚点扫一次 → 按对象身份分组 → 选一组 → Cache
  └─ 0.5s 一拍 poll：
        沿本局对象链读取（根对象 → 各模块数据）；链失效才退回扫堆（对象头校验 + 身份闸门）
        写 Snapshot（整份）→ 变了才 emit("rounds-update")
```

- **同一拍读全**：`rounds`（15 回合排期）/ `status`（阶段 / 回合 / 倒计时 / 4 人 / 漏怪 / 自战）/ `scene`（禁用盟约 / 首领 / 自位 / 种子）/ `bounty`（应出 / 悬赏额外 / 机变候选 / 选卡）/ `battlefield`（`LevelData.levelId` 的 `_mNN`）/ `records` / `session`。
- **结算**：`state ∈ {7,8}` 第一拍 → `RecBook` 落 `matches/match-*.json.gz`（ADR-0234 紧凑 gzip；旧 `.json` 兼容读）；写成功 → `Poll::Done` → worker 返回 `Done(Settled)` → 线程外层 `snapshot::finished`（`phase = done` + `endedSeq += 1` + **清空运行时**，只留 `session`）；中途退出 / 扫到已落盘局走同一个 `finished`，只差 `note` 与 `scannedMs`；同一 `seed` 只收一次工（`DONE_SEED` + `saved-seeds.tsv`）。落盘决定 / 文件名 / JSON 模型在 `settlement.rs`（ADR-0214）：`RecBook` 锁内只做 `observe`，同步读称号和写文件在锁外，保存认领防重复写。
- **退化路径**：抓包起不来（`stats().last_error` 非空）时 `show_hud` 退回「打开 HUD 就开扫」。**四维采样**：仅在 debug 构建里由 `lib.rs` setup 自动起（ADR-0243），每 ~2.5 s 采一次敌方四维、带 `enemyStatsRound`、写 `enemy-stats/*.jsonl`；读数**不上屏**，只在对不上「图鉴 / 覆盖值 × 加成」时写一行 `[enemy-stat]` 进 `app.log`（ADR-0101 / 0205）。

### 2.3 识别（OCR）——已下线

本局常量走 `300`、悬赏候选走 `302`，都不需要抓帧。Rust 侧已无抓帧 / OCR 命令；`src/textMatch.ts` 提供字符串工具（`cleanName` / `similarity`），被 `src/bountyModel.ts` 复用。

### 2.4 静态数据（构建期产物，运行期只读）

| 文件 | 大小量级 | 用途（消费者） |
|---|---|---|
| `autochess_enemies.json` | 72 KB | 类型 / 特训随机组 / 首领 / 加成表（`hudModel` / `autochessScale`） |
| `autochess_levels.json` | 6.2 MB | 关卡棋盘 / 出怪槽位 / 路线 / 首领关（`mapModel`） |
| `autochess_bonds.json` | 97 KB | 盟约名 / 分组 / 图标 id（`hudModel.usableBonds`） |
| `autochess_bounties.json` | 57 KB | 悬赏 135 条载荷，卡面整句 → 卡 id（`bountyModel`） |
| `autochess_choice_effects.json` | 35 KB | 机变档 95 条档名 + 31 条非悬赏奖励卡（ADR-0068） |
| `autochess_chesses.json` | 371 KB | 棋子 id → 干员名 / 阶数 / 道具（`hudRecords`） |
| `autochess_bands.json` | 88 KB | 策略 id → 名字 / 开局生命 / 描述（`hudRecords`） |
| `autochess_enemy_motion.json` | 26 KB | 敌人机动：画不画路线 / 用哪类槽位（`mapModel`） |
| `autochess_stage_images.json` | 5.7 KB | 战场清单，每张 3 个场地 910×512（`hudModel`） |
| `autochess_stage_signatures.json` | 41 KB | 每张战场常规场地的 32×18 签名（OCR 内核，HUD 不用） |
| `enemies.json` | 3 MB | 图鉴号 / 名字 / 四维 / 能力 / 描述（`enemyModel` / 详情卡） |
| `game_constants.json` | 40 KB | 富文本术语表，能力条目上色（`RichText`） |
| `assets/art/autochess-ui/_manifest.json` | — | 图标台账：类型 / 盟约字形 / 首领 / 动作 / 道具（`autochessUiIcons` / `HudIcon`） |

由 `scripts/extract_*.py`（解包）+ `scripts/gen_*.py/mjs`（图标 / 签名 / 战场图清单）生成，经 `pnpm data` 导入 `public/`；HUD 运行期**不生成**静态数据。

### 2.5 持久化与结算

| 产物 | 位置 | 谁写 | 谁读 |
|---|---|---|---|
| `config.json` | `%APPDATA%\com.arknights.strongholdhud\` | `save_config` / `save_hud_run` / `save_stage_calibrations` / `save_chess_bonus` / 位置与尺寸落盘线程 | 所有窗口启动时 |
| `matches/match-<本地时间>-<seed>-<addr>.json.gz` | 同上 `/matches/` | `settlement::observe` 判定 + `write_match_plan`（结算第一拍，一局一次；ADR-0214 / 0234） | 对局历史（ADR-0065） |
| `matches/saved-seeds.tsv` | 同上 | 落盘后追加 `seed<TAB>路径` | 下一局判「是否已落过盘」 |
| `netsniff/scene.json` | 同上 `/netsniff/` | 采集端（收到 300/802 写，结束时删） | `snapshot()`、自动编排 |
| `netsniff/ended.json` | 同上 | 采集端（判结束时写，新局删） | 自动编排、前端清场、`lib.rs` 启动清理 |
| `netsniff/stats.json` | 同上 | 采集端每 10s | `net_state`、`game_alive_within` |
| `netsniff/bounty.json` | 同上 | 采集端（`302` 的候选段 有候选时写、`332` 增量改；新 `300` / 结束时删） | `net_state` 的 `bounty` |
| `netsniff/300-<unix>.json` / `300-raw-*.bin` / `802-last.bin` / `match-recent.json` / `events.log` | 同上 | 采集端 | 人工取证 |
| `app.log` | app data 根 | `log_line` / `log_boot` | 人工取证 |

### 2.6 同一事实的多个来源：谁优先

| 事实 | ① 抓包 `300` / `302` | ② 内存 | 单一来源 |
|---|---|---|---|
| 本局 3 类特训 | `enemyTypes` | 从 15 回合排期凑（要齐 3 个） | — |
| 首领 / 隐秘核心 | `bossId` / `hiddenBossId` | 本局场景对象 | — |
| 禁用盟约 | `bannedBonds`（10 条） | 本局场景对象里的禁用盟约 | — |
| 本局战场 | `stageId` 的 `_mNN` | `LevelData.levelId` 的 `_mNN` | — |
| 模式 | `modeId` | 本局场景对象里的模式 | — |
| 悬赏 6 张候选卡 | `302` 的候选段（6 项）（ADR-0061） | —（本季客户端镜像 `options` 是空壳） | 抓包 |
| R11 的装备 / 策略奖励 | `302` 的候选段（`allybuff_select_*` / `hardbuff_select_*`） | — | 抓包 |
| 禁用干员 | `players[].bannedUnits` | 没有直接字段 | 抓包 |
| 排期 / 阶段 / 记录 / 悬赏归属 | — | — | 内存 |

- `boss` / `bannedBonds` / `enemyTypes` / `battlefieldNo` 由 `watch([live, acEnemies, netScene])` 写入 `HudRun`，顺序 **net → memory**；显示用的 `battlefieldNo` computed 是 `net ?? live ?? run`。悬赏候选 `bountyKeys` 只从 `netBounty`（`302`）来，认得的键才写，换局按 `stageSeed` 清空。
- **读到才写、读不到不猜**：`bannedBonds` 要非空、`enemyTypes` 要正好 3 个、战场要看出 `_mNN`；都没有就写「还没读到」（战场在转储的「本局战场」块里写 `—`），不许拿空数组覆盖已有值。

## 3. 中间产物

三层：**原始读数（Rust）→ 内核产物（纯函数）→ 视图产物（computed）**。中间那层不吃时间、不读配置，`verify_hud` 直接 import 对拍；最上层才带 DOM / 窗口。

### 3.1 进程内中间产物（Rust）

| 产物 | 形状 | 产生 → 消费 | 生命周期 |
|---|---|---|---|
| `Snapshot` | phase / running / elevated / pid / classAddr / scannedMs / rounds / status / scene / bounty / battlefield / records / session / lobbyPlayers / enemyStats* / endedSeq / error / note | `memrounds::poll` 整份替换 → `rounds_state`、`rounds-update`、自动编排；生命周期转换 / 排期冻结在 `snapshot.rs`（ADR-0213） | 全局单例，进程级 |
| `WorkerEnd` / `DoneKind` | `Stopped` / `Done(Settled \| Abandoned \| AlreadySaved)` | `memrounds::worker` 返回 → 线程外层唯一一次 `snapshot::finished` | 每局一次 |
| `Cache` | 对象地址 + 类指针 + 静态玩家 + 区段提示 | `scan` → `poll` | 跨拍；换局重扫时替换 |
| `RecBook` | 每 (回合, 玩家) 最后一拍 + 漏怪流水 + 悬赏归属 + 选卡 + 本机一次性道具使用（323）+ 商店流水（306/354/302 扫描/内存兜底 + 317/325，ADR-0232）+ `LiveSession` + `saved_path` + `save_claim` + `seed` | `poll` 每拍 `absorb` → `Records` / `session` / 落盘 | 活过收起 HUD；换局重置 |
| `SaveDraft` / `MatchDocument` | 结算判定要写之后的核心数据 / 一局 JSON 的强类型模型 | `settlement::observe` → `SaveDraft::plan`（时钟 + 环境）→ `write_match_plan`（ADR-0214） | 每局一次 |
| `NetScene` / `NetStats` / `ended_at` | 见 `liveRounds.ts` | 采集线程写文件、Rust 读 → `net_state`、自动编排、debug | 一局 |
| `HudState` | visible / hotkeyToggle | `hud_state` → 自检 | 实时 |
| `LAST_CONTENT_H` / `INFO_W` / `INFO_H` | 三个 `AtomicU64`（`f64` 位模式） | `resize_hud` / `Resized` → `plan_hud` / `plan_info` | 进程级 |
| `DONE_SEED` / `AUTO_SEED` / `AUTO_ENDED_AT` | 原子量 | 结算 / 自动编排 → 去重与宽限 | 进程级 |

### 3.2 事件线上的中间产物（Rust → 前端）

| 事件 | 载荷 | 发出点 | 收件人 |
|---|---|---|---|
| `rounds-update` | 整份 `Snapshot` | `memrounds::publish`（变了才发） | 两个记录板窗口 |
| `hud-run` | 整份 `HudRun` | `save_hud_run` 落盘后 | 两个记录板窗口 |
| `hud-opened` | `()` | `show_hud` | 两个记录板窗口 |
| `hud-click-through` | `boolean` | `set_click_through` / 打开时复位 | 两个记录板窗口 |
| `chess-bonus` | `Record<string, number>` | `save_chess_bonus` | 两个记录板窗口 |
| `route-overlay` | `RouteOverlayPayload`（底图像素 + `fit`） | `show_route_overlay`（ADR-0071） | `hud-overlay` |

### 3.3 前端派生（视图产物，computed）

内核函数直接给出：`statusHead` / `statusCards` / `counters` + `doneOf` / `bondGroups` + `bondsReady` / `dexTypes` + `bossDexGroups` / `bountyNow` + `bountyPicks` + `bountyOffer` / `recViews` 系列 / `debugText` / `detail` 系列。

输出投影走 `hudOutput.ts`（ADR-0210）：`createOutputProjection()` 的 `record()` / `live()` 两个入口给出首领段、记录页「我方输出」与实况输出卡的行；`HudApp` 的 `bossRoundViews` / `bossOutputByRound` / `liveOutputRows` 等只是薄 computed。投影器每个窗口各持一个（跨拍的 `outputGuard` 基线在实例里），棋子解析与 `recordOutputTotal` 由调用方传入。实况输出卡只留自己的干员（队友行过滤，ADR-0216）；本拍 `status.bossHits` 为空时按显示回合用 `records.bossHits` 回退，备战 / 结算仍守住上一场首领的「对领袖」。

棋子身份走 `chessIdentity.ts`（ADR-0211）：`createChessResolver({ charChesses, trapChesses, operators, players })` 的 `chessById` / `chessByIdent` / `charName`；`playerViewsOf`、`hudOutput` 的投影器与 `hudDebug` 都收这个 resolver，`RecLook` 只剩盟约 / 策略 / 敌人。DIY 的 `_a` / `_b` 归一与名字回退都在内核里。

分组由 `hudSections.ts` 的 `groupOfLabel(label)` / `showsIn(group, id)` 给出：`hud` → `live`，其余 → `info`（认不出时按 `info`，那是不穿透、至少点得到的一面）。

### 3.4 落盘产物（持久）

见 §2.5，语义四条：`hudRun` 是「这一局的记录板」，**重启不丢、换局才清**（换局信号：`battleSig` 变 / `endedSeq` +1 / `net.endedAt`）；`hudPos` / `hudInfoPos` / `hudInfoSize` 是「用户的窗口位置与尺寸」，不跟对局走；`matches/*.json.gz`（旧 `.json` 仍可读）是「这一局的存档」；`netsniff/*` 是「输入线的中转」，随时可删。

### 3.5 静态数据产物（构建期）

见 §2.4。属「数据管线」而不属「HUD 运行时」；`scripts/verify_hud.mjs` 拿真实数据跑内核断言（回合槽恒等式、9 类类型 / 8 类随机池、93 条特训随机组、16 只首领、26 个盟约等）。

## 4. 依赖关系

### 4.1 前端模块依赖（箭头 = import）

```
src/main.ts ──按 window label 挂载──→ components/HudApp.vue（两个记录板窗口共用）
                       └─ components/HudSelfCheck.vue（只有信息窗渲染，独立 Vue 实例）

HudApp.vue ─→ api.ts / configStore.ts（@tauri-apps/api + config）、browserPreview.ts、
              hudSections.ts（块台账 + 两组划分）、hudModel.ts（HudRun 内核）、
              liveRounds.ts（内存快照解释）、hudStatus.ts（状态块）、hudRecords.ts（记录块）、
              hudOutput.ts（输出投影，ADR-0210）、chessIdentity.ts（棋子身份，ADR-0211）、
              hudDebug.ts（转储文本）、bountyModel.ts（悬赏文案）、autochessScale.ts（四维加成）、enemyOverrides.ts（关卡覆盖值）、
              autochessUiIcons.ts、textMatch.ts、components/HudIcon.vue
packages/sph-kit/src/ ──→ @kit/*：data / dataTypes / mapModel / bondModel / enemyModel /
              homography / utils / components{EnemyAvatar, RichText}.vue
```

**纪律**：`hudModel` / `hudStatus` / `hudRecords` / `hudOutput` / `chessIdentity` / `hudDebug` / `hudSections` / `liveRounds` 都是**纯内核**（不 import DOM、不 import Tauri、不读写配置），`HudApp.vue` 只接线 + 画模板；所以 `verify_hud.mjs` 能直接 import 内核跑 fixture，不用起浏览器。`liveRounds` / `hudStatus` 链上的 `@kit/*` 与无扩展名相对导入由 `scripts/verify_ts_loader.mjs` 解析（ADR-0215）；Rust 内核的行为由 `cargo test --lib` 守。

### 4.2 Rust 模块依赖

```
lib.rs（setup / commands / events；`log_line` / `win_of` 在这里）
  ├─ hud.rs ────────→ config.rs（hudPos / hudInfoPos / hudInfoSize / 标定）、
  │                   netsniff（stats().last_error：决定退化路径）、memrounds（snapshot_now().running）
  ├─ memrounds.rs ──→ snapshot.rs（Snapshot 生命周期转换 / 排期冻结，ADR-0213）、
  │                   settlement.rs（结算决定 / 对局文件，ADR-0214）、
  │                   win.rs（提权 / 进程与读写句柄）、config.rs（落盘时读 hud_run）、
  │                   netsniff.rs（game_alive_within：判「对局连接还活着」）、
  │                   memread.rs（List / Dictionary 读取；字节源 seam，ADR-0212）
  ├─ snapshot.rs ───→ memrounds.rs（Snapshot 类型与排期展示归一函数；ADR-0213）
  ├─ settlement.rs ─→ memrounds.rs（Records / 场景 / 状态类型）、netsniff.rs（NetScene）
  ├─ history.rs ────→ settlement.rs（settle_of_json / trophy_of_json；ADR-0214）；
  │                   外部：%APPDATA%/matches/*.json.gz（旧 .json 兼容）
  ├─ netsniff.rs ───→ memrounds.rs（start / stop / live_state / snapshot_now）；
  │                   外部：%APPDATA%/netsniff/*.json（采集线程写、下一进程接着读）
  ├─ overlay.rs ────→ 游戏窗口几何 + `hud-overlay`（ADR-0071）
  ├─ instance.rs ───→ 单实例心跳（instance.<mode>.json）与唤醒
  └─ config.rs / win.rs / main.rs
```

`memrounds ↔ netsniff` 是**双向**的（Rust 模块内允许）：编排线程要看内存阶段，内存循环要看「对局连接还活不活」；两边只交换「一个数」或「一个动作」，不共享状态结构。

`memrounds ↔ snapshot` 也允许双向：`Snapshot` 类型与排期展示归一函数留在 `memrounds`，生命周期转换与冻结逻辑在 `snapshot.rs`；调用点只经 `snapshot` 的转换函数改字段，清空策略只学一次。

`memrounds ↔ settlement` 同样双向：`settlement` 复用 `memrounds` 的 `Records` / `LiveScene` / `LiveStatus` 类型，`memrounds` 只调它的 `observe` / `plan`；文件、锁、时钟、称号与探针仍在 `memrounds`。`history` 只依赖 `settlement` 的结算 / 奖杯 JSON 派生。

### 4.3 命令契约（前端 → Rust）

| 类别 | 命令 | 说明 |
|---|---|---|
| 窗口 | `open_hud` / `resize_hud` / `hud_state` | `resize_hud` 只收**实况窗**的高度；信息窗尺寸走窗口自身缩放 + `Resized` 事件；穿透那套命令已删（ADR-0094） |
| 记录板数据 | `save_hud_run` / `hud_run_snapshot` / `save_stage_calibrations` / `save_chess_bonus` | **补丁命令**，只写一个字段 |
| 对局历史 | `history_list` / `history_get` / `history_delete` / `history_reveal` | 只读 `matches\`（`delete` 是唯一的写）；前端只传文件名，Rust 侧白名单校验 |
| 内存 | `rounds_start(force)` / `rounds_stop` / `rounds_state` | 正常运行不调（自动编排在 Rust），留作排查 |
| 网络 | `net_start` / `net_stop` / `net_state` | 幂等；每个窗口挂载 / 打开时都会调 `net_start` |
| debug | `enemy_stats_start` / `enemy_stats_stop` / `dump_*` / `prep_bonds_probe` | 只在 DEV / 排查用 |
| 通用 | `get_config` / `save_config` / `close_hud` / `is_elevated` … | 共用；`close_hud` = 退出进程 |

**为什么有「补丁命令」**：各窗口各持一份内存配置副本，一保存整份 `save_config` 就会把 HUD 刚记的一整局抹掉；所以 `save_config` 在 Rust 侧保留 `hud_run` / `hud_pos` / `hud_info_pos` / `hud_info_size` / `act3_stage_calibrations` / `chess_bonus` 的服务端现值。

### 4.4 加 / 删一块必须对齐的三处

| # | 位置 | 内容 |
|---|---|---|
| 1 | `src/hudSections.ts::HUD_SECTIONS` | id / title / hint / **group**（唯一台账） |
| 2 | `src/components/HudApp.vue` | 一个 `showsHere('id')` 的 `<section>` + 需要的 computed（内核） |
| 3 | `scripts/verify_hud.mjs` | 七块 id 与分组断言、该块自己的口径断言 |

Rust 侧不用动：`hud.rs` 只认窗口，不认块。窗口数量也不动（两个），所以 `tauri.conf.json` / `capabilities` / `main.ts` / `browserPreview` 只在**加窗口**时才改 —— 那是另一件事。

### 4.5 依赖方向的三条纪律

1. **窗口只经 Rust 改**：显示 / 隐藏 / 实况窗的高度都由 Rust 算（`plan_hud` / `plan_info`），前端只报「内容多高」；前端直接 `set_size` 会跟夹取 / DPI 打架。信息窗例外：它的尺寸是用户拖动，Rust 只负责夹取落盘。
2. **多窗口只经广播同步**：`hud-run` / `rounds-update` 整份替换，不做本地增量合并。
3. **纯内核不碰副作用**：判定全在内核，组件只剩绑定；新增一块 = 内核函数 + `HUD_SECTIONS` 一行 + `HudApp` 一个 `section`。

## 5. 现状与边界

### 5.1 在用的机制

两条输入线都在用：`300` → `scene.json` → `HudRun`（`802` 早一步给模式 / 首领 / 3 类 / 10 条禁用盟约，`seed=0` 不触发开扫）；自动编排抓 `300` 开扫、`ended.json` 后宽限 15s 再停并按 `seed` 去重。

### 5.2 未定

- 悬赏 `effectId` ↔ `autochess_bounties.json` key 的映射（REQ-HUD-042），要一次 R3 实机。
- `clean_round_types` / 排期混表的 R1 复核（REQ-HUD-040）。
- 自战「应出」与漏怪在结算前是否稳定（REQ-HUD-041）。
- 一局「自动停」的两条路（结算落盘 / 采集端判结束）都要在完整一局里复核。

### 5.3 边界与结构性约束

- 抓包依赖 **管理员**（raw socket + `SIO_RCVALL`，ADR-0171）；起不来时内存那条仍在（退化路径），但开局常量会是空的。独占全屏游戏会盖住 HUD（Windows 呈现链），窗口化 / 无边框才可见。
- 三个窗口都挂 Vue：任何「挂载就干活」的逻辑都会 ×3（抓包 / 扫描开关都在 Rust 且幂等）；新增此类逻辑前先问「两个窗口同时跑会怎样」。`hud-overlay` 挂 `StageOverlay`，它只收 `route-overlay` 事件、不读静态数据包。
- `HudApp.vue` 约 10,400 行，视图与接线在一个文件里，再加一块之前先看能不能落成内核函数；输出投影抽在 `hudOutput.ts`（ADR-0210）、棋子身份抽在 `chessIdentity.ts`（ADR-0211），新口径优先往内核加，不要把规则写回 computed。
- 验证分工（ADR-0215）：JS 纯内核（输出 / 身份 / 记录 / 快照状态）由 `verify_hud` 直接 import 跑 fixture；Rust Snapshot / settlement / memrounds 的行为由 `cargo test --lib` 守；`verify_hud` 的源码正则只留接线、窗口、配置 / 类型、模板 / CSS 与 Rust 取数偏移。enemyModel / bondModel 仍依赖数据包：有数据跑行为，无数据保留源码 / 接线兜底。
- 内存快照的清场 / 收尾维护一份字段表，排期冻结与当前回合权威行覆盖只在 `snapshot.rs`（ADR-0213）；新增对局字段时先归到那张表，再改 `memrounds` 的读取点。
- 结算要写什么、文件名和 `matches` JSON 的键只在 `settlement.rs`（ADR-0214）；`memrounds` 的 adapter 只提供记录 / 场景 / 状态、时钟、称号、文件和探针，`history` 的摘要 / 详情复用同一份结算与奖杯派生。


