# ADR-0044：HUD 的第五块组件「游戏状态」

> **决定**：记录板加第五块组件「游戏状态」（窗口 label `hud-status`）。标题栏就是难度 / 回合 / 阶段 / 倒计时四段；正文是本局各类敌人的出现计数行 + 本回合出怪卡片（特训与首领为大卡；**2026-12-11 起不再分大小，一律两列，见 ADR-0169**）。数字全部来自内存，没有实测就给空态，不手填。

## 1. 背景

- 「现在打到哪、这一回合场上有什么」原散在三处：头部状态行、回合计数表下面的计数行、敌人信息里按类型展开的面板。需要收成一块能一眼看完的看板，且不要手点。
- 组件形态沿用 ADR-0039 §L2：停靠显示 / 浮出独立窗口 / 不显示；浮窗预建藏好、不抢焦点。
- 口径已就位：出怪排期从内存整局读（ADR-0042），实机状态 15 个枚举（ADR-0043）。

## 2. 决定

### 2.1 第五块组件（`status` / `hud-status`）

- 按 ADR-0039 的台账加一块：`HUD_COMPONENTS` 第一行（游戏状态在记录板最上；现行顺序：游戏状态 → 盟约 → 敌人图鉴 → 悬赏候选 → 对局记录）。
- 窗口 label `hud-status`，浮窗标题 `卫戍协议 HUD · 游戏状态`；与另外四块同一套「显示 / 浮动」开关、同一套预建藏好 / 不抢焦点的建窗参数。
- Rust 的 `PaneKind` 加 `Status`；`ALL`（现为 6 项：五块组件 + 内存转储调试块，ADR-0049）与静态数组 `PANE_LAST_H` / `PANE_POS_TX` 各扩一项。

### 2.2 标题栏四段：难度 / 回合 / 阶段 / 倒计时

| 段 | 来源 | 没数据时 |
|---|---|---|
| 难度 | `modeLabel`（活动表的模式名；兜底 `mode_multi_abyss`） | 总有 |
| 回合 | `LiveStatus.round`（1–15） | 「—」（越界也算没有） |
| 阶段 | `phaseLabelOf(state)`（ADR-0043 的 15 个枚举 → 备战 / 作战 / 结算…） | 「—」 |
| 倒计时 | `forceEndTs − now`（Unix 秒） | 「—」（服务端没给截止时刻） |

- 口径收在内核 `src/hudStatus.ts::statusHeadOf`，`verify_hud` 直接对拍（含「空数据全是 —」）。
- 标题栏只有这四段，不写「游戏状态」四个字：这一块在记录板上靠内容自解释，名字只出现在「组件」面板与浮窗窗口标题里。

### 2.3 计数行

- 内容是 `特异 3/6 · 飞行 1/3 …`，来源 `counters` + `doneOf` / `leftOf`；同一套算术、同一套颜色，不复制第二份逻辑。回合计数表已由 ADR-0046 删除，这一行不依赖它。
- 口径：`doneOf(type)` 只数 **回合号 ≤ 当前回合** 的（`countRound = liveRound ?? run.round`）；分母是整局这一类有几个回合。
- **本回合那一类描高亮边框**（用户 2026-12-02：「回合计数那里，把当回合的出怪类型加个高亮边框」）：四个数字都是累计值，光看数字分不出这一回合在打哪一类。`nowType = autoMarks[countRound]`（内存排期给出的「每回合属于哪一类」，与 `doneOf` 同一个来源），匹配到的那一格加 `.count-item.now`：暗金边 `rgba(196,158,84,.85)` + 极淡金底，悬停写「本回合（R12）出的是这一类：特训敌人·飞行」。**首领回合 14/15 一样有类型**：那两回合的波次是 Boss + Boss 特色单位 + 特训敌人，特训那一批照样带类型（实机取证：ADR-0056 §6 那一局 `R14 = 频次、R15 = 飞行`，R1~R15 每回合只有一个类型），所以照常描边（用户 2026-12-02：「首领回合有类型啊」）。只有「内存还没读到这一回合」或「整回合只认得出特异」时 `nowType` 为 null —— 那时一格都不描，不拿上一回合的类型凑。四格都留 1px 透明边 + 1px 内边（`.count-item` 的基线样式），换回合时只换颜色 —— 不会因为只有一格有边而让整排数字跳一下。
- 布局：**2 × 2 网格**，`grid-template-columns: repeat(2, max-content)` + `justify-content: start`（「紧凑」= 挨在一起，不是缩字号）；图标 **24px**；每一项 = 图标 + 右侧一列文字（`名称在上 10px、计数在下 11.5px`，`.count-text` / `.count-name` / `.count-num`）。
- 首领卡挂在计数右侧（`.st-bosses`，`flex: 1 1 0` 一行两枚，平分剩下的宽度）；每枚 = **首领标记图标 26px**（普通橙 `boss` / 隐藏青 `hidden`）+ 一块「文字 / 图片」：
  - 没数据：普通写 `Boss`，隐藏写 `？？？`（空态不写「未选首领」）；
  - 有数据：文字换成那一只首领的**图鉴头像**（`EnemyAvatar` + `bossEnemyMap[].enemyId`），`height: 100%`、`max-height: 48px`、`object-fit: contain`，名字只留在悬停（`bossLabel`）与详情卡；
  - 卡片高度 = 左边那摞计数的高度：`.st-counters` 用 `align-items: stretch`，卡片自己不写死高度。
- **隐藏首领取值只认内存**：`SceneGameData.hiddenBossId`（服务端这一局随机定的「回合 15 那枚隐秘核心」，准备阶段就在）。**不按「普通版 + 7」推** —— 实机一局是 `boss_4`（盐风主教昆图斯）配 `boss_14`（假想敌：械，隐秘核心），推出来必然错。
- 图标：客户端 `round_info_boss_icon_sp`（青色 `_sp`）→ `public/ui/autochess/boss/hidden.png`，进 `gen_autochess_ui_icons.py` 的 `FIXED` 与台账（**48 → 49 张**）；普通首领仍是 `round_info_boss_icon`。本局首领抽到隐藏版（`runBossHidden`）时那枚也换青色图。

### 2.4 卡片：本回合出怪 + 形态 + 数值

- **有哪些、形态**：`compositionOf(live, round)` —— 内存实测（ADR-0042），同一回合多条 action 按敌人合并；没有实测就是空，给一行空态，不拿公式预测冒充实测。
- **只数**：`mapModel.predictedRoundCount`（同机动模板槽位战力预算 ÷ 该敌有效战力，逐槽夹取后求和）—— 卡片只数 = 公式（`src = formula`）；公式给不出正数（缺关卡 / 机动未知 / 缺属性）才退回内存实测（`src = live`，数字压暗一档）。内存那份留在 `liveCount`，与公式不一致时卡片挂橘色 `≠`，悬停写「公式 ×5；内存读到 ×4（不一致，按公式显示）」。图鉴里不画 `×N`（ADR-0046）。
- **形态（特训 / 精英 / 普通）**：取当前回合那一类的「特训敌人」面板（`rosterOf`），把每个敌人在随机组里的身份收成一张表（`cardKindsOf`，同一只出现在多条里时取最强身份）；首领单独判（`bossEnemyMap` 里出现过的敌人 id）。
- **排序**：特训 → 首领 → 精英 → 普通 → 其他；同类多的在前（`roundCardsOf`）。
- **大小**：~~特训与首领 `big = true`，占满整行、头像 40px；其余两列网格、头像 26px。~~
  **已由 ADR-0169 取代**（2026-12-11）：不分大小，一律两列、同尺寸（头像 28px、四维 2×2）。
- **数值**：战斗力 = `enemyEffectivePower`（与地图页 / 悬赏卡同一套）；四维 = `scaledStats`（**加成后**，PRTS 估算，ADR-0041）；首领生命取**本局生命**（`bossInfoDict[].bloodDataDict[mode]`），不乘 PRTS 系数。
- **点击**：走既有详情卡 `openDetail(id)`。飞行敌人的入场路线本来就在详情卡里（ADR-0037 §6）；`detailKindOf(id)` 先看展开着的那一类面板，再兜到**本回合那一类**的全量面板（`roundKinds`），所以从卡片点开也能画路线。

## 3. 后果

1. **没有内存数据时卡片区是空的**（宁缺勿假）：没提权 / 还没进对局时这块只有标题与计数行。
2. **准备阶段标题只有难度**：阶段 / 回合 / 倒计时来自 `LiveStatus`，准备阶段服务端还没推状态（`sceneStateData` 是 `state=0 round=0`）。
3. **这一块只覆盖本回合**：跨回合总览不在这一块（回合计数表已删，ADR-0046），也不做「整局敌人清单」。
4. **计数行只数本局 3 类**特训敌人（`counterTypes`）；图鉴列全部类型是另一件事。

## 4. 验证

- `scripts/verify_hud.mjs` 钉住：标题四段（含空数据全是 —）、四段顺序与「不写游戏状态」、卡片排序与大小、0 只不出现、计数 2 × 2（`max-content` + 负向断言：不许回到 `1fr 1fr`）、**计数行本回合高亮**（`nowType = autoMarks[countRound]` + `.count-item.now` + 四格预留 1px 透明边）、首领卡一行两枚 + 图标 26 + `Boss` / 图鉴头像切换 + 不猜隐藏首领、组件接线（`showsHere('status')` / `.st-card.big` / 点击开详情）、台账五行与 `componentOfLabel('hud-status')`、`boss:hidden` 图标与台账、`hud-status` 三处对齐（conf / 能力 / `rootLoaders`）。
- **预览**：`?window=hud-status`（以及 `?window=hud&demo=status`）默认喂真实留档 `scripts/fixtures/rounds_live_2026-11-23.json`（第 4 回合 = 飞行类、3 种敌人 10/5/1 只；阶段 / 倒计时 / 4 位玩家是编的）。指纹写进 demo 的 `battleSig`，`verify_hud` 会重算留档指纹与常量对拍。演示还带 `scene`（`boss_4` / 隐藏 `boss_14`），否则隐藏首领那枚永远是 `？？？`。
- `?window=hud-status` 在浏览器预览（`html[data-preview]`）下挂载即读，不等 Rust 的 `hud-pane-shown`。
- `npx vue-tsc --noEmit`、`npx vite build` 干净；Rust 侧 `cargo check` 通过。

## 7. 补充口径

### 7.1 计数口径

`doneOf(type)` 只数**回合号 ≤ 当前回合**的（`countRound = liveRound ?? run.round`），分母仍是「整局这一类有几个回合」—— 第 N 回合看到的是「到目前已经出了几次」，与当前进度一致。

### 7.2 首领跟着内存走

`SceneGameData.bossId` 并进 `HudRun`，与禁用盟约同一口径（内存优先）；识别写进 `HudRun.bossId` 的那一份只在内存读不到时用。隐藏首领一直读 `SceneGameData.hiddenBossId`。

### 7.3 禁用盟约未读到时

块顶写一行「本局禁用盟约还没读到：进对局后会自动读（`300` 的 `bannedBonds`）」，整块压暗；内存 / 识别 / 抓包任意一份到了才算「知道这局禁了什么」。

### 7.4 出怪卡片的只数：两个来源

| 来源 | 何时用 | 界面 |
|---|---|---|
| `mapModel.predictedRoundCount`（战力公式） | 能算出正数 | 主数字，`src = formula` |
| 内存实测（`compositionOf` 的只数） | 公式给不出正数（缺关卡 / 机动未知 / 缺属性） | 数字压暗一档，`src = live` |

公式与内存不一致时卡片挂橘色 `≠`，悬停写「公式 ×5；内存读到 ×4（不一致，按公式显示）」；内存那份留在 `liveCount`，不丢。图鉴里不画 `×N`（ADR-0046）。

## 8. 模式读内存、战场一行

1. **模式（难度）不写死**：`modeId = netScene?.modeId || live.scene?.modeId || FALLBACK_MODE_ID`（`mode_multi_abyss`）。四件跟着它走：标题栏模式名、`levelForRound` 取哪张关卡、四维加成（`enemyScaleOf` / `dataScaleOf`）、首领血量（`bloodDataDict[modeId]`）。数据侧齐：`battleData` 里 26 个模式都有出场表，`scaleTierOf` 认 `mode_multi_*` 与 `mode_single_1..20`。
2. **本局战场进游戏状态块**：一行 `战场 01`（`HudRun.battlefieldNo` → 关卡图清单的 `label`，悬停写地形 id）。这个字段只能靠识别（`确认本局信息` 页右上角那张 16:9 图走 NCC，ADR-0038 §3b）；认不出来写「—」并把这一行压暗，不猜。
3. **被禁盟约的「禁用」那一侧不做**：盟约块只列可用的，「禁用 N 条」不上屏。
4. `verify_hud` 钉住：`st-field` / `battlefieldLabel` / `—` 兜底 / 除 `FALLBACK_MODE_ID` 外不出现裸 `MODE_ID`。

## 9. 战场 id 的核实

### 9.1 走不通的：协议里的 `stageId`

dump 里有三个 `stageId`：

| 类 | 偏移 |
|---|---|
| `AutoChessServiceBattleInfo` | `stageId@0x18` / `sceneId@0x20` / `modeId@0x28` / `battleSceneData@0x30` |
| `AutoChessQueryMatchResponse` | `stageId@0x8` |
| `PlayerAutoChessV1Activity.AutoChessGame` | `stageId@0x78` |

实机探针（`probe_scene`，`.data/scene_probe.log`）唯一一次抓到 `AutoChessServiceBattleInfo` 时：

```
started=0 stageId=None sceneId=Some("82kade7241ni13") modeId=Some("mode_multi_abyss") battleSceneData=0x3D0722580
```

`stageId` 是 **None**；`sceneId` 是这一局的随机 id，不是战场；`modeId` 从 `SceneGameData` 就能拿到。这条路没有证据，全项目没有一处拿 `stageId` 当战场。

### 9.2 正确的答案：`AutoChessBattleDataModel.levelData.levelId`

`AutoChessDataCenter.battleData` 指向 `AutoChessBattleDataModel`，它挂着 `LevelData`，`levelId` 直接是 `Activities/ACT3AUTOCHESS/level_act3autochess_m03` 这种 —— 就是本局那张地形板。

找法（`.data/trace_level2.py`，在堆转储上按**类名**收口；`Il2CppClass.name@klass+0x10` 是 UTF-8 C 串，离线也能读）：拿 `mode_multi_abyss` 字符串对象反查指针 → 减 `0x50` 得 `AutoChessDataCenter` 候选 → 验类名 → 读 `+0xE8` 得 `AutoChessBattleDataModel` → 把它的 `0x10..0xA0` 每个字都打出类名，`+0x60` 是 `LevelData`。

**偏移（实机核过，dump 都不一样）**：

| 字段 | dump | 实机 |
|---|---|---|
| `AutoChessDataCenter.battleData` | `0xD8` | **`0xE8`**（+0x10） |
| `AutoChessBattleDataModel.<levelData>` | `0x48` | **`0x60`**（+0x18） |
| `LevelData.levelId` / `mapId` | `0x18` / `0x20` | 同（`mapId` 是 null，用 `levelId`） |

同一份堆里还有一条**假的 `LevelData`**（`+0x90`，`levelId` 是 `Activities/ACT3AUTOCHESS/level_autochess_enemy_data`，敌人数据关）—— 读的时候要按 `levelId` 内容把带 `enemy_data` 的排掉。

两份堆转储交叉验证：

| 堆转储 | `LevelData.levelId` | 解析成战场 |
|---|---|---|
| `heapdump_r3a`（R3） | `Activities/ACT3AUTOCHESS/level_act3autochess_m03` | **03** |
| `heapdump_r6`（另一局） | `Activities/ACT3AUTOCHESS/level_act3autochess_m11` | **11** |

最后只留 `levelId` 这一条。识别那份保留为最后兜底（`battleData` 还没建出来时）。

`read_battle_level` 的实现：两个 `battleData` 偏移都试（`0xE8` → `0xD8`）、两个 `levelData` 偏移都试（`0x60` → `0x48`），**每一步都用类名收口**（`AutoChessBattleDataModel` / `LevelData`），`levelId` 里带 `enemy_data` 的直接丢；`battlefield_of_ids` 在 `mapId` / `levelId` 整串里找 `_mNN` 或 `/mNN`，只认 `01`~`12`。读它一局一次就够（战场整局不变），实际每拍读也只是 4 次指针 + 2 次字符串。

### 9.3 不采用的数堆计数

数堆里 `level_act3autochess_mNN` 的出现次数（当前那张在增长、上一局的残留只减不增）能在 dump 上得出结果，但不采用：

| | 数堆计数 | `LevelData.levelId` |
|---|---|---|
| 开销 | 全堆一遍 ~1.5 s | 4 次指针 + 2 次字符串 |
| 判据 | 经验闸（≥100 次、≥3× 亚军） | 就是那个字段 |
| 失败方式 | 一局刚开、对象还少时会翻车 | 只有 `battleData` 还没建时读不到 |

`terrain_census` / `pick_battlefield` / `census_for` 已整段删除，`verify_hud` 留了一条「一个都不许留」的断言，防止再被加回来。

### 9.4 内存转储区显示战场图

- 图 = **常规场地**（`battlefields[].fields[].index === 1`，即「确认本局信息」页右上角那块「本局地图」，`public/stage-act3/mNN-1.webp`）；没有战场就整块不画，不拿别的战场顶替。
- 图下面一行：`战场03` + 来源（`内存·关卡` / `本局页识别`）+ 两份编号不一致时 `识别 #04`；来源那段的悬停写「内存 = `LevelData.levelId`（服务端下发的关卡数据）」。
- 文本里也留一行（要能整段复制出去贴问题）：`▌本局战场  战场03  内存（关卡）  ·  识别 #04（不一致）`。
- 文案压到 ~52 列以内（380px 等宽区）。
- `?window=hud-debug` 的预览演示数据钉成 `battlefield: "03"`。

### 9.5 验证

`verify_hud` 钉住三条：`read_battle_level`（两个偏移 + 类名收口 + 排掉 `enemy_data`）、数堆那条已删干净、转储区画本局战场底图。

`dump_live_check` 第 ⑧ 段打 `DataCenter+0xE8 / +0xD8`（类名）→ `LevelData`（`0x60 / 0x48 / 0x90`）的 `levelId` / `mapId` / `randomSeed` 和解析结果。进一局跑一次 `node .data/live_check.mjs`，⑧ 里 `levelId` 解析出的战场应与 HUD 上那个数一致。

### 9.6 实机取证（2026-11-25）

1. `LevelData.levelId` 链成立：实机读到 `Activities/ACT3AUTOCHESS/level_act3autochess_m12` → 战场 12；棋盘截图与 `public/stage-act3/m12-1.webp` 逐特征一致。服务端下发的对象里有战场。
2. `plausible_id` 不接受 `/`：实机 `levelId` 带 `/` 被判无效，`Snapshot.battlefield` 一直是 `null`。实现上新增 `looks_like_level_id`（非空、≤96 字节、全可打印 ASCII，允许 `/`）专给关卡 id 用；`plausible_id` 保持原样（它服务敌人 / 棋子 id）。
3. 「确认本局信息 / 选择策略」两屏内存里没有 `AutoChessDataCenter`（`dump_data_center` 各扫一次：12214 区段 / 93760 候选槽，回报「没有」），HUD 全程 `phase=idle`。这两屏的数据在别的对象上，候选是 `PlayerActAutoChessActivity`（`scene@0x48`）与 `PlayerAutoChessV1Activity.AutoChessGame`（`seed@0x18` / `roundId@0x70` / `stageId@0x78`，见 ADR-0055）。
4. 这一局 `AutoChessDataCenter.stageRandomSeed@0x98 = 2000053589` 等于 `SceneGameData.stageSeed`；但它 `forceEndTime@0x70` 在倒计时（≠ 0），`find_data_center(require_fresh)` 判成 `fresh=false`。有 `scene` 可比 seed 时，「seed 相等」比「forceEndTime == 0」强得多：有场景就比 seed，没场景才退回 `forceEndTime == 0`（ADR-0055 §7）。
