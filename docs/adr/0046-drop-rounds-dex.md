# ADR-0046：删掉「回合计数」组件，「敌人信息」改成「敌人图鉴」

> **决定**：记录板上不再有回合计数（手记账本），出怪计数只认内存排期。「敌人信息」扩成「敌人图鉴」：chip 列数据里全部特训类型 + 一枚首领 chip，点开是平铺头像网格，点格开详情。

## 1. 背景

- 出怪排期已能从游戏内存整局读出（ADR-0042），准备阶段的本局配置也能读（ADR-0045）：这一回合出哪一类、出几只，内存里有权威数据。
- 手记账本是 HUD 唯一的手填入口；内存能读之后，它退化成「读不到时的第二份账」，会与内存打架。
- 「敌人信息」只列本局抽中的 3 类，没有「这一类都有谁」的全景。需要的是图鉴：全部特训类型 + 首领都在。
- 记录板布局、窗口与组件台账见 ADR-0039。

## 2. 决定

### 2.1 回合计数下线，计数只认内存

- 记录板四块：游戏状态 / 盟约 / 敌人图鉴 / 悬赏候选（对局记录见 ADR-0047）。
- `HUD_COMPONENTS` 与 `PaneKind` 各少一项，`ALL` / `PANE_LAST_H` / `PANE_POS_TX` 跟着；`hud-rounds` 从 `tauri.conf.json`、能力声明、`rootLoaders`、`browserPreview.WINDOWS` 一并删除（四处各钉一条，漏一处就是白页：`verify_launch` / `verify_panel` / `verify_assets` / `verify_web_preview`）。
- 旧配置里的 `roundMarks` 明确丢掉：载入 `config.hudRun` 与浮窗的 Rust 快照都走内核 `normalizeHudRun(raw)`，否则旧键会跟着下一次 `persist()` 写回去。
- 游戏状态那一行计数就是内存排期：`autoMarksOf` 里属于这一类的回合数；`doneOf(type)` 只数回合号 ≤ 当前回合（`countRound = liveRound ?? run.round`），分母是整局这一类的回合数。

### 2.2 敌人图鉴：列全部类型 + 首领

- 标题、窗口标题（`卫戍协议 HUD · 敌人图鉴`）、台账 `title`、`hint` 统一为这一套。
- chip 来源是 `v-for="t in dexTypes"` = `allOptions`：特异 + 数据里全部 `involveRandom` 的类型（这一季 9 类 = 特异 + 8 个随机类型）。不写死数量，跟着数据走。
- 最右边一枚**「首领」chip**（图标用客户端那只首领标记，隐藏版换青色）：点开列数据里全部首领（这一季 16 只 = 10 最终领袖 + 6 隐秘核心，按 `bossInfoDict`，分「最终领袖 / 隐秘核心 · 最终领袖」两组、各自一片平铺网格，与助手「敌人」页的首领分组同口径）；本局抽到的两只（`run.bossId` / `SceneGameData.hiddenBossId`）描金边 + 右下角挂「本局」。点其中一个开详情卡。与「展开某一类」互斥：一次只看一摊。
- **展开 = 平铺头像网格**：成员 = `enemyInfoDict[类型]`（与助手「敌人」页「特训敌人」分组同一份数据、同一套图鉴编号），按 `index` 排成 flex-wrap 网格；格子只有 **52px 头像 + 左上角编号**，点一下开详情卡。
- 详情卡按**入口**决定画不画路线：`detailFrom: "card" | "dex"`、`openDetail(id, 'dex')`。出怪卡片 / 悬赏卡 / 游戏状态那两枚首领卡照旧画（ADR-0037 §6）；图鉴的平铺格与首领格不画。
- 不再画「一行一条随机组 + `×N` + 有效战力」的面板；`special-rule` / `special-type*` / `row-sep` / `enemy-count*` / `enemy-power` 这些样式一并删除。内核 `rosterOf` 保留，只给详情卡判「这一颗是特训 / 普通 / 精英」（`expandedRoster` → `detailCell`），那决定它替换哪类模板槽位、进而决定路线号。
- 图鉴不画 `×N`；状态块出怪卡片的只数是公式（ADR-0044 §2.4）。
- 游戏状态的计数行只数本局 3 类（`counterTypes`）：那是「这一局」的账，与图鉴列全部是两件事。

### 2.3 标题栏

- 左侧只有一个标题 **`卫戍协议HUD`**（14px 粗体 + 实心小金三角）。`gotoRound` / `modeIcon` 与 `.nav` / `.mode` 的样式不存在 —— 当前回合完全由内存里的实机回合驱动（ADR-0043），HUD 没有「翻回合」的按钮。
- 右侧依次 组件 / 内存筹码（`内存 15/15` / `内存·准备阶段`，点一下重扫）/ 识别 / ✕。筹码紧挨「识别」左边 —— 两个按钮说的都是「这一局认到哪一步」。
- 头线下沿那段金线从 46px 放宽到 86px（跟着标题长度）。

## 3. 后果

1. **HUD 里没有任何手填入口**。内存读不到（没提权 / 游戏没开）时，计数行与图鉴只能是空的 —— 宁可空着，也不给一个会和内存打架的第二份账本（ADR-0037 §14）。
2. **`roundMarks` 不迁移**：旧配置里那一份手记不会变成别的东西，只是被忽略。
3. **图鉴 chip 不体现「本局有没有这一类」**：9 类全在，本局抽中哪 3 类看状态块的计数行。
4. **浮窗少一个**：`hudPanePos.rounds` 留在配置里没人读，无害。

## 4. 验证

- `scripts/verify_hud.mjs` 钉住：手记那一族整体下线（负向断言：内核里 mark* / clear* / `roundRows` / 槽位函数一个不剩，HUD 里没有 picker / 撤销 / 跳过）、`roundMarks` 只允许出现在解释「旧键会被丢掉」的注释里、`normalizeHudRun` 丢掉旧 `roundMarks` 而其余字段照收、计数只认内存（`doneOf` 走 `autoMarks`、`statusRoundType` 走 `autoMarks`）、图鉴列全部类型（`dexTypes` / `allOptions`）+ 首领 chip + `bossDex` + 点开详情、展开是平铺头像网格（`dexEnemies` ← `enemyInfoDict` / `dex-grid` / `dex-tile` / 左上角编号）、四块台账（status / bonds / enemies / bounty，对局记录见 ADR-0047）与自上而下的顺序（游戏状态 → 盟约 → 敌人图鉴 → 悬赏）、HUD 里不再有 `badgeOf` / `predictedOf`（只数公式留给地图页）。
- `verify_launch` / `verify_panel` / `verify_assets` / `verify_web_preview` 全绿；`npx vue-tsc --noEmit` + `npx vite build` 干净；Rust 侧 `cargo check` 通过。
