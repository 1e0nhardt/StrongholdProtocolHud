# ADR-0047：对局记录组件（每位玩家的策略 / 每回合布阵与盟约层数 / 漏怪明细）

> **决定**：记录板加一块「对局记录」（窗口 `hud-records`），每位玩家一块可折叠卡片，自己第一、默认展开。记录在 Rust 侧 `RECORD_BOOK` 里按回合攒：策略与指令变化点、每回合布阵与**盟约层数**（服务端 `stackCnt`；客户端那份只有人数，只进悬停）、漏怪明细、悬赏归属与选卡。进结算（或确认中途退出）落一份 JSON 到 `%APPDATA%\com.arknights.strongholdhud\matches\`，一局一份。

状态：**§3.3 的「布阵 / 备战区」判据已由 ADR-0107 扩展** —— 干员本身现在也按站位分（`pos >= 0` 上阵），不再只按「装备装没装上」。记录本、落盘、盟约层数、漏怪明细继续有效。

## 1. 背景

- HUD 原只有自己的视角：状态行知道「联防漏了 2 只」，但不知道是谁漏的、漏的是什么；盟约块只显示本局可用 / 禁用，不知道场上每人手上各条盟约各挂了几个成员；布阵只有敌人图鉴能看，没有「这一局每一回合大家都是怎么摆的」。
- 这些数据服务端都在推，但一条都没上屏。
- 需求：每位玩家一个可折叠组件，玩家自己的放首位、默认展开，其他玩家默认折叠。

## 2. 数据来源

`dump.cs` 2.7.91 里，`AutoChessBattleSceneStatus` 只带**这一拍**的战场状态，而且 `helpBattleInfo@0x58` 里是服务端那份**数字 id** 的布阵（`chessIdentifier` int），前端拿它查不到名字 / 头像。真正好用的是客户端的镜像对象（`Torappu.Battle.AutoChess` 那一族，字段全是**字符串 id**）：

```text
AutoChessBattleSceneData
  sceneGameData@0x10      → SceneGameData
                              modeId / bossId / hiddenBossId / selfIndex / stageSeed / bannedBonds
  playerStaticData@0x18   → ScenePlayerStaticData.data@0x10
                              → Dictionary<int, StaticScenePlayerData>
                                  index@0x10 uid@0x18 bandId@0x20 squadSlots@0x28 playerCard@0x30
                                  （`bandId` = 策略；`playerCard.nickName@0x10` = 昵称）
  playerRunTimeData@0x30  → +0x18 ScenePlayerRunTimeData
                              data@0x10 → Dictionary<int, RunTimeScenePlayerData>
                                  10-23 构建：playerStatus@0x20 → RunTimeScenePlayerStatus
                                      index@0x10 hp@0x14 gameFinish@0x18 shopLv@0x1C
                                      gameState@0x30 connectStateType@0x34
                                  09-24 及更早：hp@0x14 gameFinish@0x18 shopLv@0x1C
                                      gameState@0x28 connectStateType@0x2C
                                  playerBattleData@0x28（两版都在这一格；dump 写的是 +0x30）
                                  skillStatus@0x50（10-23 构建）→ PlayerSkillStatus.skillId@0x10
```

`playerBattleData`（`PlayerBattleData`）才是布阵，这一层与 `dump.cs` 一致，已实机确认：

```text
charChesses@0x10   List<CharChess>   instId@0x10 equipSlots@0x18 chessId@0x20（字符串！）
equipChesses@0x18  List<EquipChess>  instId@0x10 chessId@0x18
magicChesses@0x20  List<EquipChess>
chessPositionInfos@0x28 List<ChessPositionInfo> instId@0x10 position@0x14 chessType@0x18 dir@0x1C
playerBondStatus@0x30   List<GarrisonBond> bondId@0x10 人数@0x18 人数达标@0x1C isActive@0x20
```

漏怪明细在服务端那份里最全（`AutoChessBattleSceneStatus.helpBattleInfo@0x58` → `escapedEnemies@0x10` → `AutoChessBattleEscapedEnemyInfo`）：`ownerPlayerIndex@0x10 · enemyId@0x18 · enemyInstId@0x20 · isToken@0x24` —— 正好回答「谁漏的 / 漏的哪只 / 是不是召唤物」。

字典布局（实机）：`dict +0x10` → 数组（`_size@+0x18`）；条目从 `+0x20` 起、**每 0x10 一对** `[键 @+0, 值 @+8]`；键 = 玩家序号（1..=4）。实机裸字（`playerStaticData.data`）：`arr.len=4`，`data[0..6] = 1, 0x2D8937460, 2, 0x2D89373C0, 3, ...` —— 没有 .NET 那套 `Entry{hashCode,next,key,value}`，键值直接交错。

抓包补充：`300.staticPlayers` 的 `uid / nick / bandId` 整局都在；`302.specialPreparation` 带 `round` 与槽位号（`slotId`）。

## 3. 决定

### 3.1 读数路径与锚点

- 正式链路走 ADR-0054 的指针链（`AutoChessBattleSceneData` 为根，往下挂各 module）：一拍十几个点读，不扫堆。`AutoChessBattleSceneData` 只能**从 `SceneGameData` 往上爬两级**拿到（`AutoChessSceneGameData.data@0x18` → `AutoChessBattleSceneData.sceneGameData@0x10`，`find_battle_scene`）。
- 扫堆锚点只在链断时兜底。新加一个锚点 = 多扫一遍 5 GB，不能接受，所以复用 ADR-0045 的做法：
  - **策略 / 昵称**（`StaticScenePlayerData`）：`strings_in` 多比一个 `band_` 前缀，于是「指向 `band_*` 字符串的槽」出现在 `hits` 里；槽 = `bandId` 字段（`+0x20`）→ 对象 = 槽 − 0x20；再用类名 `StaticScenePlayerData` + `index 1..=4` + `bandId` 真的以 `band_` 开头验一遍（`find_static_players`）。
  - **布阵 / 盟约 / 金币**（`RunTimeScenePlayerData`）：这类对象没有可当锚点的字符串，按**形状**在已有缓冲区里扫（和 `status_in` 同一个套路）：`monitor == 0` · `index 1..=4` · `hp 0..=99` · **`gameFinish`(bool) 与 `shopLv`(int) 挤在同一个 u64 里**（低 4 字节 ≤ 1、高 4 字节 0..=12）· `coin 0..=999` · `cap 1..=30` · `gameState 0..=12` · `connect 0/1` · `playerBattleData` 是指针。候选按类指针分组、解类名，要求 `RunTimeScenePlayerData` 且序号互不相同 1..=4（`pick_runtime_players`）。
  - 元数据邻域锚点：有出怪表时用 `best_class`（ADR-0043），准备阶段没有出怪表时用 `scene_class`（`SceneGameData` 的类指针）—— 两者都在同一片元数据里。

### 3.2 记录本放在 Rust，不放在前端

HUD 是**多窗口**（记录板 + 浮窗），每个窗口一份独立 JS 上下文；浮窗还只在第一次显示时才订阅事件。攒在前端，「先开记录板再浮出记录块」与反过来会得到**不同的历史**，收起 HUD 再打开就直接清空。所以历史由推点读循环的那一侧攒。

`RecBook`（内存结构，活在点读循环里；换局整个丢掉重建）：

| 字段 | 类型 | 含义 |
|---|---|---|
| `key` | `u64` | 这一局的状态对象 + 场景对象地址（场景重建时只更新它，不判换局） |
| `seed` | `i32` | `SceneGameData.stage_seed`；0 = 还没读到 |
| `rounds` | `BTreeMap<(i32, i32), (Vec<RecChess>, Vec<RecBond>)>` | (回合, 玩家) → 那一回合最后一拍 |
| `bands` | `BTreeMap<(i32, i32), (Option<String>, Option<String>)>` | (回合, 玩家) → (策略, 指令) |
| `escapes` | `BTreeSet<(i32, i32, String, bool, i32)>` | (回合, 归属, 敌人, 是否召唤, 实例 id) |
| `bounties` | `BTreeMap<(i32, i32, String), i32>` | (回合, 归属, 敌人) → 只数 |
| `picks` | `BTreeMap<(i32, i32), (String, i32)>` | (回合, 玩家) → (卡 id, 槽位) |
| `players` | `BTreeMap<i32, RecBoard>` | 每位玩家最新一拍 |
| `names` | `BTreeMap<i32, (Option<String>, Option<String>)>` | 昵称 / 策略 |
| `net_bands` | `BTreeMap<i32, String>` | 抓包给的开局策略 |
| `max_round` | `i32` | 见过的最大回合 |
| `started_at` / `ended_at` | `i64` | 会话起止（Unix 秒；0 = 没读到） |
| `last_scene` | `Option<LiveScene>` | 最后读到的场景（落盘兜底） |
| `saved_path` | `Option<String>` | 结算 JSON 路径（一局只写一次） |

- **换局只认 seed**：两边都读到、且不同才算换局；`SceneGameData` 地址变了只更新 `b.key`，历史不动（地址不是这一局的身份，中途会被重建）。
- **没有身份对象**（`key = None`，R15 首领战 / 结算那几拍场景对象消失）时**沿用现有记录本**：缺对象 ≠ 换局。
- **回合倒退**（`round > 0 && round < max_round`）才整本重置；`round == 0` 是「这一拍没读到」，不是「倒退回 R0」。
- **最后拍为准**：同一 (回合, 玩家) 后到的拍覆盖前面的 —— 一回合结束时留下的就是「这一回合实际怎么摆的」。空布阵不进历史（准备阶段开头的空壳会把上一回合的有效记录盖掉）。
- 记录本放**全局** `RECORD_BOOK`：收起 HUD（线程退出）、重扫堆都不该清历史。
- 每一拍只读 4 位玩家 × 十几个点读（`read_player_battle` 里列表长度都有上限），比扫堆便宜得多。

### 3.3 界面：一位玩家一块可折叠卡片

- 新组件 **`records`**（台账第五块，`hud-records` 浮窗）：`HUD_COMPONENTS` 加一项，`PaneKind` 加 `Records`，`ALL` / `PANE_LAST_H` / `PANE_POS_TX` 各加一条；`tauri.conf.json` / 能力声明 / `rootLoaders` / `browserPreview.WINDOWS` 各加一条（**四处漏一处就是白页**）。
- 排序与默认开合**写在内核** `src/hudRecords.ts`：`playerViewsOf` 把自己（`selfIndex`）排第一，`collapsedOf` 给出「自己展开、别人折叠」。组件只存手动点过的那几个键，**新出现的玩家**才补默认；换局清空折叠状态。
- 标题行：`对局记录` + 开始 / 结束时间（`开始 18:27 · 结束 19:02`；`endedAt = 0` 的段不画，都没读到整段不画）+ 本局种子（`种子 1721012844`）+ 一行摘要（`4 人 · 3 回合 · 漏 2`）。
- 一块卡片 = **标题条**（折展箭头 + 昵称 + 「我」+ 初始策略名 + `最终血量/开局血量` + 漏几只）+ **内容**：
  - **每回合三行**（用户 2026-11-29「每回合的信息改为分行显示」）：
    - 第 1 行：`R7` + 这一回合换了的策略（`⇄ 华法琳`）+ **激活的盟约**（字形 + **层数**，**画所有有成员的**（客户端表已滤掉 0 人），不再只画 `active`；服务端 `stackCnt`，见 §3.3；**激活的排在未激活的前面**；层数没读到时写 `?`，不拿人数冒充；**人数未达标的层数用灰白**）+ 商店等级（`商店 5`；老存档没有这一格就不画）；
    - 第 2 行：**布阵**（干员 + 装在他身上的道具，一格里 20×20 头像 / 图标 + 右下角阶数；**现在只画上阵的**，判据见 ADR-0107）；
    - 第 3 行：**备战区**（`pos < 0` 的干员 + 他们身上的道具 + 没装上的道具；没有就不画这一行；ADR-0107）；
  - **精锐干员描金框**（棋子数据 `isGolden`，集齐 3 名同名干员合成的那一态）—— 用户 2026-11-29；
  - **漏怪明细**：回合 + 头像 + 名字 + 「召唤」标记；
  - **悬赏**：回合 + 头像 + 卡名（或敌人名）。
- 查表：头像走 `/avatar/<charId>.png`（与棋子页同源）；棋子 id → 干员 / 阶数 / 精锐查 `autochess_chesses.json`（`isGolden`）；盟约 id → 名字 / 字形查 `autochess_bonds.json`；策略 `band_*` → 名字 / 总生命 / 效果查 `autochess_bands.json`（61 条）。
- **缺数据就说缺**：策略没读到写「策略未读到」，棋子查不到就写 id，漏怪名字退回 id；一条记录都没有时画一行空态，**不画一排 0 的假卡片**。

### 3.4 策略 / 指令：按变化点记

昵称与初始策略是整局常量，策略本体与「指令」会变：

| 东西 | 变不变 | 记法 |
|---|---|---|
| 昵称（`PlayerCard.nickName`） | 整局不变 | 一份（`names` 的 `.0`） |
| 初始策略（`StaticScenePlayerData.bandId` / `300.staticPlayers.bandId`） | 开局定，但有道具能换 | 时间线**第一项**，不每回合重复；第一回合就已经被换掉的（追随者们）另记一条变化点 |
| 当前指令（`PlayerSkillStatus.skillId@0x10`） | 追随者们（`band_random`）每进一次休整期换一条 | 按回合记，只记**变了**的回合 |

- `skillId` 就是策略效果 id（`aceffect_band_*`）：普通玩家这一格通常一直指向自己那条策略；`band_random` 换的正是另一条策略的效果。
- 判据按**生效策略**（`hudRecords.ts::bandPointsOf`）：生效策略 = `skillId` 查 `bandByEffect` —— 效果表里 `bandId` 直接给出策略的用它；`bandId` 为空的**等级变体**按效果名对回策略本体（见下表）；没有 `skillId` 时退回 `band`。只有生效策略换了才记一个变化点，同一策略下的 `skillId` 合并成一条。
- **时间线第一项固定是开局策略本体**（`RecPlayer.band`），生效策略的变化点从它开始比 —— 这样第一回合就复制成别人的追随者们也不会把 R1 吞掉：R1 是一条**变化点**（`⇄ 夕`），时间线读作 `“追随者们” → R1 夕 → R2 华法琳 → …`，而不是从「夕」开始。
- **策略名 ↔ 技能名**：`autochess_bands.json` 里 61 条策略的 `bandName`（发起人，如「妮芙」）与 `effectName`（技能名，如「溃心领域」）就是对照。另有 **13 条效果是这些技能的等级变体**，`autochess_band_effects.json` 里 `bandId` 为空 —— 它们不是独立技能，按 `effectName` 对回策略本体（61 条基础效果名互不重复；撞名就不猜）：

| effectId | 技能名 | 策略 |
|---|---|---|
| `aceffect_band_32` / `_33` | 重点监护（2/3 级） | 华法琳（`band_takecare`） |
| `aceffect_band_38` | 药枚实验（2 级） | 桑葚（`band_shield`） |
| `aceffect_band_54` / `_55` | 最佳品味（1/2 级） | 琳琅诗怀雅（`band_rich`） |
| `aceffect_band_68` | 猎人战法 | 歌蕾蒂娅（`band_egir`） |
| `aceffect_band_85` | 出航时刻 | 引星棘刺（`band_iberia`） |
| `aceffect_band_89` | 条文修正 | 但书（`band_jenga`） |
| `aceffect_band_94` | 献身护卫 | 信仰搅拌机（`band_protect`） |
| `aceffect_band_108` / `_109` / `_110` | 溃心领域（2/3/4 级） | 妮芙（`band_dance`） |
| `aceffect_band_112` | 不稳定要素 | 昆图斯（`band_mess`） |

- 由此推出：`skillId` 落在等级变体上**不代表换了策略**（例如「昆图斯」抽到 `_112` 仍是自己那条）；查表侧把它对回本体之后，`bandPointsOf` 比的是**策略 id**，这类回合自然不记变化点。
- 界面上的「回合号旁边」与「策略时间线」一律写**策略名**；技能名只留在悬停里（`效果【溃心领域】`）。效果表里真的没有的 id 才照实写 id。
- 读空（`None`）不算变化，否则两拍之间抖一下就会写出「策略变成空」；导出时 `band_points_of` 压成 `RecBandPoint{round, band, skill}`。
- 界面：**卡头永远是初始策略**（`RecPlayer.band`；追随者们就是「追随者们」本身）—— 局中换成的策略不用来替换卡头，只记在回合号旁边的 `⇄` 里（用户 2026-11-29：「标题栏始终显示初始策略，对局中策略变化就用 ⇄ xx策略 标注一下」）。`rec-meta` 只在变过时画 `策略 “追随者们” → R1 夕 → R2 华法琳`（`bandTrailOf`）；每回合行在变化那回合加 `⇄ 夕` / `⇄ 陈`（`bandAtRoundOf`，一回合有本体与变化两个点时取变化那个）；悬停给整条时间线与初始策略正文。
- 抓包优先：昵称与初始策略取 `300.staticPlayers`（整局都在），内存 `StaticScenePlayerData` 只**补非空**；`apply_net_players` 只在抓包这一份变了才覆盖策略，否则内存读到的「被道具换掉」会被开局值每拍盖回去。
- **结算 / 结束那几拍不记策略**（`in_match` 为 false 时只记布阵与漏怪）：客户端会重建 / 复用对象，`skillStatus.skillId` 可能指到别人的那条。

数据侧：`autochess_band_effects.json`（74 条，`extract_autochess.py --kind band_effects`，带 `effectName` / `effectDesc` / `bandId`，独立技能 `bandId = null`）。`activity_table.json` 的 `effectInfoDataDict` 里 `aceffect_band*` 共 74 条 = 61 条策略效果 + 13 条独立 `BAND_SKILL`（`effectType = BAND_SKILL`，`bandDataListDict` 里没有对应策略）：`_112`「不稳定要素」、`_108/109/110`「溃心领域」、`_32/_33`「重点监护」、`_38`「药枚实验」、`_54/_55`「最佳品味」、`_68`「猎人战法」、`_85`「出航时刻」、`_89`「条文修正」、`_94`「献身护卫」。

### 3.5 悬赏归属与选卡

- **反推归属**（`Records.bounties`）：`preparationStatus` 是每人一条的 `List<AutoChessBattlePreparationStatus>`，每条 `effectEnemies@0x60` 给出**这一位**因悬赏额外加来的怪（`{effectInstId, enemyId, count}`）；悬赏卡载荷里带 `enemyId`（`autochess_bounties.json` 的 `entries[].enemyId`）。两边一对 = 「谁选了哪张卡」。Rust：`prep_entries_of_status`（逐人）/ `bounty_players_of_status`（只留真有额外怪的），`RecBook::absorb_bounty` 按 (回合, 归属, 敌人) 攒，`snapshot` 导出 → 落盘 JSON 里也有；同一人同一回合以最新一拍为准（先删旧组再写）。前端 `hudRecords.bountiesOfOwner()` 按人过滤，卡名用 `autochess_bounties.json` 的 `enemyId → title`，对不上就只写敌人名。
- **直接答案**（`Records.picks`）：机变阶段 `specialPreparation@0x38.playersQueue`（服务端）或 `spPrepareStateData` 的 `NChooseOneStateData.playerQueue`（客户端副本），两者都是 `{uidIndex@0x10, choice@0x14}`，`choice` 是候选列表下标；`LiveSpPick` 另带卡 id 与槽位号。`absorb_sp_picks` 只在悬赏决策阶段（`state = 2`）按当前回合写；不在该阶段时只补「还没有选卡记录的人」，不按当前回合重复写。
- **边界**：只覆盖**真的往场上加了怪**的悬赏。纯增益类（加钱 / 加属性 / 加击杀收益）不会出现在 `bounties` 里，「某人这回合没有悬赏记录」≠「他没选悬赏」。`specialEffects`（`aceffect_enemy_*`）是敌方全局增益且客户端数据里查不到名字，不当归属证据。
- **代号翻成人话**（ADR-0068，2026-12-02）：R11 那类混合档的 6 项里，不是悬赏的那些以前在记录板上只写 `allybuff_select_1` 这种代号。现在 `picksOfOwner` 的每一条多两个字段：`reward`（`RecPickReward`：棋子 / 策略奖励 / 档位，带名字、卡面正文、图标键与阶数）与 `label`（**敌人名 > 奖励名 > 悬赏卡标题 > 原始 id**）。装备 / 法术棋子（`chess_item_*`）查 `autochess_chesses.json` 的 `trapChesses`，画客户端图标 + 名字 + `N 阶`；`allybuff_select_*` 查 `autochess_choice_effects.json` 的 `effects[]`，写卡名（「列装」），悬停给卡面正文。

## 4. 判据为什么这么写

1. `RunTimeScenePlayerData` 的「`gameFinish` + `shopLv` 挤一个 u64」是这一族**最省读数的强判据**：bool 后面 3 字节 padding 必为 0，而 `shopLv` 恰好落在 `+0x1C`。只看形状会撞到别的类，所以最后一定要**核类名**（`pick_runtime_players`）。
2. 这一版运行的 `Dictionary` 字段顺序是 `buckets · count · version · freeList · freeCount · comparer · keys · values · entries`（实机裸字：`+0x10 buckets · +0x18 = 0x0000_0004_0000_0004`（count=4 / version=4）`· +0x28 comparer · +0x40 entries`），和 `il2cpp.h` 里 `Dictionary<int,T>` 那套（`_entries@0x18 · _count@0x20`）**不一样**。探针 `dict_ref_entries` 按候选布局逐个试、逐条验（count 合理、键 0..=64、值是指针）：① `count@0x18 · entries@0x40` 步长 0x18 ② `count@0x20 · entries@0x18` 步长 0x28 ③ `count@0x18 · entries@0x28` 步长 0x18。正式读法用实机确认的 `dict_pairs`（键值交错那一套），不依赖 .NET 布局。
3. 服务端那份 `helpBattleInfo.players[].deployment`（数字 id）**不用来画布阵**，只在 `escapedEnemies` 上用它的明细 —— 名字 / 头像那一半只有客户端镜像有。

实机结果（4 人对局，`mode_multi_abyss`）：

| 项 | 结果 |
|---|---|
| 策略（`bandId`） | 4 份 `StaticScenePlayerData` 全有：`band_mech` / `band_gain` / `band_dance` / `band_bonus` |
| 布阵 + 盟约 | 走字典：4 位玩家各 13 / 13 / 10 / 9 条 `CharChess`，盟约整表 26 条（只留 `stack > 0` 的） |
| 昵称 | `playerCard@0x30` 是 null（4 份都是）→ 界面写「玩家 N」 |
| 金币 / 上场上限 | 这版布局没认出来（`+0x20` 起是指针）→ 字段不进界面，不画假 0 |
| 无字典时按形状扫 | 一份都认不出来（只在「字典临时没了」时当兜底） |

## 5. 边界

1. **漏怪明细是「整场联防」的累计列表**，不是「这一回合独立发生」：`escapedEnemies` 一路往后加，同一只怪在后面每一拍都会被重新读到，所以去重键是**`(归属, enemyInstId, 是否召唤, 敌人 id)`、键里不带回合**，回合取「第一次看到它的那一拍」—— 带回合就会同一只怪按回合各记一条、把数算大（用户 2026-11-30：「漏怪数记录不对」）。漏怪数是**整局累计**；掉多少血取决于联防那一场有没有把漏掉的清完（「漏 82 只 / 还有 10 血」不是 bug），界面的悬停按这个口径写，不拿 `lifePointReduce` 去反推血量。
2. **漏怪有两份来源，两份都读**：服务端 `status+0x58 → helpBattleInfo.escapedEnemies`（有归属 / 敌人 id / 召唤标记，但**要先扫到状态对象**），客户端链上 `sd+0x50 → HelpBattleData.escapedEnemyInfos`（元素同构、一直在）。只读服务端那份时，`status=false` 的整段（2026-11-30 00:08 那局从 R3 到 R15）会静默记 0 只 —— 两份合在一起按 `enemyInstId` 去重，新记到的每只写一行 `[leaks]` 日志，下次实机对着游戏核数就够。
3. **布阵是「最后一拍」**：一回合内换阵 / 召唤物变化都会覆盖；要「开战那一刻」的快照得等 `AutoChessBattleBoardStatus` 那条同步消息（没接）。
4. **别人在准备阶段不一定有布阵**：`RunTimeScenePlayerData` 靠服务端同步填，队友还没同步到时那一块就是「还没有布阵记录」，不拿上一回合的凑。
5. **昵称可能读不到**：`playerCard` 为 null 时写「玩家 N」，不猜。
6. **`selfIndex` 双保险**：`Records.selfIndex` 读不到时退 `SceneGameData.selfIndex`，两个都没有就按序号排（排不出「本人」，但仍能看）。
7. **`skillId` 可能为空**：R1~R4 常常读到空（某一局从 R5 才有值），追随者们的前几回合换成了谁只能从有值的回合起如实显示，不猜。
8. **「自战漏」与「联防漏」是两笔账**（用户 2026-11-30：「我要的是自己漏的怪的」）：`players[].selfLeaks[{round, count}]` 来自客户端 `SelfBattleRoundStatus.enemyEscapedCnt@0x34`（每回合取最大值，只有本机玩家有 —— 别人的场次本机不模拟），卡片上「自战漏 R7 7 只」；`escaped[]` / `helpBattleInfo.escapedEnemies` 只覆盖联防那场，是另一份。自己那张卡的「漏 N」优先用自战总数，读不到才退回联防流水。
9. **盟约层数探针靠的是服务端状态对象**：`AutoChessBattlePreparationStatus.bonds@0x48` 只有扫到 `AutoChessBattleSceneStatus` 时才读得到；2026-11-30 那局 `status=false` 挂了十几分钟，探针只拿到 R1–R3 —— 层数落盘之前先看 `[prep-bonds]` 有没有覆盖到要的回合。没覆盖到的回合，`bondLayers` 里就没有那一条，界面写 `?`（**不拿人数顶替**）。2026-12-02 04:30 那局 R1 的 `scan` 一直 `status=false`（链上状态是有的），直到 R2「回合停滞 12 s」才重扫出 `status=true`，R1 层数于是没记到 —— 现在「链上状态在、服务端状态对象没扫到」连续 15 s 也会重扫一次（外核心跳 + 60 s 节流），尽量在 R1 内把它扫出来。2026-12-02 05:37 那局 R1/R2 又是全 0：堆里有多个 `AutoChessBattleSceneStatus`，按 `forceEndTs` 最大挑时，当前 R1 的 `forceEndTs` 还没写（0），上一局那个（已经过去的时刻）反而赢，读到的 `bonds` 整张 0 —— 现在 `forceEndTs` 已经过去 5 s 以上的对象判为 stale，有当前对象就不选它（真的只剩 stale 的结算 / 结束那几拍才按老规则取最大）。

## 6. 验证

- `scripts/verify_hud.mjs` 钉住：内核（自己第一 / `collapsedOf` 默认开合 / 回合升序 / 漏怪条数 / 摘要文案 / `selfIndex` 回退 / `bandPointsOf` 变化点）、组件（`showsHere('records')`、`recToggle` + `v-show`、策略悬停、头像串、盟约字形、漏怪与悬赏段、空态、排在悬赏之后详情卡之前）、数据（`autochess_bands.json` 61 条、`autochess_band_effects.json` 74 条、缺数据退回 id）、窗口三处对齐 + 台账第五行、Rust（`BAND_NEEDLE` / `find_static_players` / `runtime_players_in` 判据 / `read_player_battle` / `read_escapes` 归属 / `dict_ref_entries` 候选布局 / `dict_pairs` 键值交错）、累积（`RECORD_BOOK` 全局 / `record_book(key, seed)` / 按 (回合, 玩家) 存 / 回合倒退清空 / 漏怪按实例去重 / `records` 进 `sig`）、道具棋子（116 枚、`item` 标记、`chessKindLabel` 三个取值、`rec-item-n`）。
- `cargo test --lib` 钉策略变化点四条：策略不变只留一条 / 道具换策略记一个变化点 / 指令每回合换就每回合记一条 / 读空不算变化；另有一条钉 `RecRound.shopLv` 的落盘键名（前端按 `shopLv` 读）、一条钉 `PrepBondProbe` 与 `RecBondLayer` 的 camelCase 键名、一条钉 `[prep-bonds]` 日志行（层数/人数/激活 + 临时层 `+N`）、一条钉层数表「取末拍 / 末拍空退回首发 / 跳过 0/0 槽」。
- `verify_launch` / `verify_panel` / `verify_assets` / `verify_web_preview` 全绿；`cargo check` + `npx vue-tsc --noEmit` + `npx vite build` 干净；无头 Edge 截图对过 `?window=hud-records` 与记录板全貌。

## 7. 道具棋子（`chess_item_*`）

- `autochess_chesses.json → trapChesses`，这一季 **116 枚**，全部 `itemType = EQUIP`、`tier 1..6`，`charId` 是 `trap_*`（装置 / 法术载体）。
- 内存位置：`PlayerBattleData` 的装备槽（`equipChesses@0x18`，`kind = 1`）与法术槽（`magicChesses@0x20`，`kind = 2`）；干员槽（`charChesses@0x10`，`kind = 0`）里没有。
- 查表：`recLook.chess` 同时索引 `charChesses` 与 `trapChesses`，并带 `item: true`；`RecChessView.item` 先看查表结果，再兜内存槽位（`kind === 1 || kind === 2`）—— `trapChesses` 全是 EQUIP，光看 `itemType` 分不出法术，`kind` 才准。
- 图标：`assets/art/autochess-ui/` 的 `trap_<id>_<key>.png`（164×164 原色小插画）文件名等于 `trapChesses[].charId`；116 枚共用 **70 个 `charId`**（同名不同阶一张图），该目录现有 92 张 `trap_*`，70 个 charId 一个不缺。`scripts/gen_autochess_ui_icons.py` 多收一类 `item`（`kind: "item"`，`key = charId`，原色不抠掩码），写进台账 `public/ui/autochess/_manifest.json` → 产物 119 张 / 514 KB（其中 70 张道具，363 KB）。前端照台账取图（`<HudIcon kind="item" :name="c.charId" :size="13" />`），**不硬编码路径**；缺图时 `HudIcon` 什么都不渲染，小片退回「只有名字」，不会 404 刷屏。
- 显示形态（与干员同一格）：

| | 干员 | 道具 |
|---|---|---|
| 格子 | 20×20 | 20×20 |
| 内容 | 头像铺满 | 解包图标 `HudIcon kind="item"`，18×18 居中 |
| 阶数 | `.rec-tier` 绝对定位右下 | **同一套 `.rec-tier`**，右下 |
| 名字 | 只在悬停 | **只在悬停**（`recChessFaceTip`） |
| 边框 | 细线 | 金色细线；**备战区 = 虚线** |

- 装备归属：`CharChess.equipSlots@0x18`（`List<int>`，元素是**装备实例的 `instId`**）是唯一的载体关系；`EquipChess` 没有 owner 字段。`instId` 出现在某只干员的 `equipSlots` 里 = 装上，否则 = 备战区。Rust 先读干员的 `equipSlots`（裸 int32、步长 4 —— 8 字节读法会读出垃圾，用 `list_i32`），建「装备实例 → (干员实例, 干员 chessId)」表，再给每件装备填 `carrier` / `carrierId`。前端 `orderChess` 重排：**干员 → 紧跟它装的道具 → 其余（备战区）落在行尾**，边框实线 / 虚线分开；载体实例不在台上时按备战区处理。
- 图标完整：干员头像的 `.rec-face img { object-fit: cover; object-position: center top }` 会连道具图一起裁（竖条 `trap_1125_acarm126` 94×146 底部 20% 被裁，横条 `trap_1063_acarm063` 154×88 裁两侧）。两处实现：`.rec-face.item img { object-fit: contain; object-position: center }`（特异性 0-2-1，稳压那条 0-1-1）；`normalize_item()` 裁内容包围盒 → 缩到画布 92% → 贴 **64×64 透明方图**（保留原色），产物 363.6 KB → **346 KB**。
- 实机例子：`chess_item_3_04_e_b` 迅捷作战粮 Ⅲ `trap_1051_acarm051`；`chess_item_4_09_e_b` 莱塔尼亚小鼓 Ⅳ `trap_1134_acarm134`；`chess_item_6_03_e_a` 变形同构体 Ⅵ `trap_1073_acarm073`；`chess_item_1_05_e_a` 源石溶剂 Ⅰ `trap_1125_acarm125`。`dump_live_check` ② 段：玩家1 干员 4 / 装备 1（装上 1），`chess_item_1_06_e_a inst=143 kind=1 carrier=141 carrierId=chess_char_1_01_a` —— `equipSlots` 存的是实例 id，不是槽位号；记录板截图里道具格紧跟那只干员、金色实线，阶数在右下，格子里没有名字。

## 8. 落盘：文件名、字段、目录、容量

**目录**：`%APPDATA%\com.arknights.strongholdhud\matches\`（`<appdata>/matches`）。

**文件名**：`match-<本地时间>_<seed>-<场景地址>.json`。本地时间是 `YYYY-MM-DD HH:MM:SS`，落进文件名时空格换 `_`、冒号换 `-`；地址去掉 `0x` 前缀。例：`match-2026-11-28_23-13-53-1721012844-3DDA14EA0.json`。

- 地址兜底：当前场景 `addr` → 本局场景对象地址（`addr_fallback`）→ `0x0`（写进文件名时去掉 `0x`，即 `0`）；
- seed 兜底：`scene.stage_seed` → 记录本里的 `seed_fallback`（0 时）。

**触发**：进结算（`state = 7`；直接到 `8 结束` 也算）写一次。中途退出（队友全退 / 自己退，客户端不走 `state = 7`）由 `finalize_abandoned` 写一份，`endReason = "abandoned"`；正常结算是 `"settle"`。abandoned 的条件：采集端 `ended.json` 有值、6101 心跳已停（`game_alive_within(30) == false`）、内存不再明确停在「对局中」（`phase == "live"` 且 `state ∈ {2,3,4,5,6,100~103}` 时不动）、`started_at > 0`、未落过盘、`ended.json` 不早于开局、记录本里有玩家或漏怪。

**JSON 字段表**：

| 字段 | 内容 |
|---|---|
| `savedAt` | 落盘时刻（Unix 秒） |
| `startedAt` / `endedAt` | 会话起止（Unix 秒；`endedAt` 用采集端那一刻） |
| `endReason` | `settle` / `abandoned` |
| `stageSeed` | 本局 `stageSeed`（单独放一份：场景对象中段消失也不丢） |
| `phase` | `session_phase_of(status)`（准备阶段 / 备战 / 作战 / 结算 / 结束…） |
| `scene` | 最后读到的 `LiveScene`（`modeId` / `bossId` / `hiddenBossId` / `selfIndex` / `stageSeed` / `bannedBonds` / `addr`） |
| `netScene` | `300` 的抓包原值（`netsniff::snapshot()`）；整局不变的常量只写这一次，不参与每拍运算 |
| `status` | 结算那一拍的 `LiveStatus` |
| `hudRun` | `config.json` 里的本局配置（首领 / 抽中的 3 类 / 禁用盟约 / 战场）；从配置读，不在 Rust 再存一份 |
| `records` | `Records`（下表） |

**`records` 字段表**：

| 字段 | 内容 |
|---|---|
| `selfIndex` | 自己是 4 人里的哪一个（0 = 还没读到） |
| `players[]` | `index` / `name` / `band` / `hp` / `shopLv` / `chess[]` / `bonds[]` / `rounds[{round, chess, bonds, shopLv}]` / `bands[{round, band, skill}]` / `escaped[{round, owner, enemy, token}]` |
| `escapes[]` | 整局漏怪流水；`inst`（`enemyInstId`）只用于去重，不落盘（`#[serde(skip)]`），`players[].escaped[]` 同理 |
| `bounties[]` | `{round, owner, enemyId, count}` |
| `picks[]` | `{round, owner, unitId, slot}` |
| `bondLayers[]` | `{round, owner, ident, layer, tmp, chars, active}`；**每回合每人的盟约层数**（服务端那份，`ident` 是 1..=26 的数字 id，前端查 `autochess_bonds.json` 的 `identifier`）。老存档没有这一格 |

`RecChess` 的落盘字段：`id` / `pos`（站位，没读到 -1）/ `kind`（0 干员 / 1 装备 / 2 法术 / 3 装置）/ `inst` / `carrier` / `carrierId`。`RecBond`：`id` / `stack` / `chars` / `active`。`RecRound.shopLv` 是**逐回合**的商店等级（老存档没有这一格；精锐态不落盘，读侧按棋子 id 查 `isGolden`）。

**`RecBond.stack` 装的是「在场人数」，不是层数**（2026-11-29，4 份存档 1578 条核过）。客户端 `GarrisonBond` 只有四个字段（`bondId / stackCnt / charCnt / isActive`），实机那四个槽是：

| 槽 | 实义 | 判据 |
|---|---|---|
| `0x10` | `bondId` | 字符串，`<势力>Ship` |
| `0x18`（键名 `stack`） | **在场人数** | 只取 1..=8，随买卖干员逐回合涨落；调和激活时核心盟约 +1 |
| `0x1C`（键名 `chars`） | **人数是否达到 `activeCount`** | 26 条盟约逐条是「`0x18 ≥ activeCount`」的阶跃，最高不达标 / 最低达标正好卡在阈值上（叙拉古 / 谢拉格 / 炎 3、精准 / 远见 2、调和 / 独行 1） |
| `0x20`（键名 `active`） | 客户端一个布尔，**不是「人数达标」** | 与 `0x1C` 各自独立：最近 6 局 2330 条里 **602 条不符**，典型是「聚合（要 2 人）只有 1 人时仍为 1」「独行 1 人却为 0」。语义未定，**界面不用**它判激活 / 排序（见下） |

真正的**层数**不在这份数据里，在服务端那份 `AutoChessBattlePreparationStatus.bonds`（`AutoChessBattleChessBondInfo`；备战期每回合重建），或抓包 `306 PreparationStatusDn` 的 `ChessBondInfo.stackPersistCnt`。内存这份是**五个槽**（2026-12-02 用一局 240 帧 × 26 条实机日志核过）：

| 槽 | 字段 | 实义 | 判据 |
|---|---|---|---|
| `0x10` | `bondIdentifier` | 盟约 id | 1..=26，26 条不重复 |
| `0x14` | `stackCnt` | **持久层数** | 0..=999，整局只增不减；R15 实测有过 `炎 783 / 聚合 548` |
| `0x18` | `stackTmpCnt` | 本场临时层 | 备战期恒为 0；战斗里才会涨，**不进层数记录** |
| `0x1C` | `charCnt` | **在场人数** | 0..=8，与客户端 `GarrisonBond.stackCnt` 对得上 |
| `0x20` | `isActive` | 服务端激活 | 0/1；**100% 等于「`charCnt ≥ activeCount`」**（全部存档 1100+ 条逐条核过，含 `count_threshold_downward` 的独行 = 恰好 1 人） |

> **2026-12-02 修掉的读法错误**：以前只认四个槽，把 `0x18` 当人数、`0x1C` 当激活 —— 实际 `0x18` 是 `stackTmpCnt`，`0x1C` 才是人数、`0x20` 是另一个客户端布尔。后果有两个：①「人数」恒为 0、「另一个布尔」恒为 1；②某个盟约人数涨到 ≥2 后 `active ∈ {0,1}` 校验失败，整张表认不出来（实机日志从 R7 起全部「读不到 bonds」）。把 `0x18` 计入后才对得上：`绝技` 层数恒 0 / 人数 7、`协防干员` 1 人未激活、`投资人` 22 层 2 人未激活（要 3 人）都是实机数据。

**层数进记录**（2026-12-02）：`Records.bondLayers` 每 `(回合, 玩家, bondIdentifier)` 一条，取探针的**末拍**（离开这一回合前最后一眼；战斗里加的那几层也算进来了），末拍空时退回首拍。前端 `hudRecords.ts` 把 `identifier` 翻成 `bondId` 后挂到那一回合的盟约 chip 上；chip 上是**层数**，悬停才写 `N 人`，没读到就写 `?` —— **不拿人数冒充层数**。现在**画所有有成员的盟约**（`r.bonds` 已滤掉 0 人）。

**「激活」= 在场人数达标**（2026-12-02 用户报「R2 聚合没达标却金色」后定）：判据取客户端 `0x1C`（`RecBond.chars`，游戏自己算的达标布尔），`bondView` 里 `active = chars > 0`。**不能用客户端 `0x20`**：那个布尔在 2330 条样本里 602 条与达标不符（聚合 1 人却 `1`），拿它上色就是「没激活也金色」。服务端 `isActive`（`bondLayers[].active`）与 `chars` 100% 一致、可互相印证，但老存档 / 没扫到状态对象时没有，所以统一用 `chars`。

**排列与配色**：`orderBonds` 把 `active=true` 的全排前面、未激活的排后面（两组内部保持后端下发顺序，不按层数 / 人数重排 —— 层数每回合在变，拿它排会整排乱跳）；每个回合行与「现在」那一拍都走同一个 `bondViewsOf`。激活的整条金色（`.rec-bond.on`），未激活的**文字 + 层数一起灰白**（`.rec-bond.unmet`，与 `on` 互补）。

**悬停写「谁撑起来的」**（2026-12-02）：`membersByBond` 用 `CharChess.bondIds` 把这一行棋子按盟约分组，悬停写成 `独行：0 层 · 在场 1 人（艾丝黛尔） · 已激活`。独行（`soloShip`）这类 `noStack` 盟约**永远 0 层**（层数不加）却可以激活（只要 1 人、2 人失效），只画一个数字看不出凭什么 —— 用户 2026-12-02 就据此问「R2 根本没有独行干员，怎么激活了」，那一局是 1★ 艾丝黛尔撑的。数据没加载到（`bondsOfChess` 没给）时只写人数，不编名字。

> 游戏里那个「查看核心 / 附加盟约结果」面板显示的就是 `stackPersistCnt`（`stackTmpCnt` 另算），和这里同一个数；**不需要截图 / OCR**，服务端对象本来就是那份数据的源。

**探针 `prep_bonds_probe`**（`src-tauri/src/memrounds.rs` `capture_prep_bonds`）：每拍从 4 位玩家的 prep 条目里认出 `bonds` 那张表（偏移不写死，按「条数 20..=26 + 五槽全自洽 + id 不重复」认），按 (回合, 玩家) 留**首拍**与**末拍**；**只有回合倒退（新一局从 R1 起）才清空** —— 场景对象在一局中途会被重建、R15 首领战还会短暂消失，按地址清空会把整局层数丢掉（与 `record_book` 同一口径）。界面入口在「内存转储」块头那颗「盟约层数」，点一下把结果摊成 `R7 P1 … 首 … 末 …`，`bondIdentifier` 用 `autochess_bonds.json` 的 `identifier` 翻成名字。判读口径：首拍 = 这一回合备战刚开始（上一回合结算后的层数），末拍 = 离开这一回合前最后一拍；两者一致才说明「回合末层数」稳定可采信。

**同一份捕获自动写进 `app.log`**（用户 2026-11-29：「你需要的东西记录到日志里去，尽量别让我配合」）—— 不用点按钮、不用开内存转储块，打完一局 `%APPDATA%\com.arknights.strongholdhud\app.log` 里就有：

| 行 | 时机 | 含义 |
|---|---|---|
| `[prep-bonds] R7 P1 首 +48 1:12/4/1 25:48/2/1 …` | 这一回合第一次读到 | 层数/人数/激活（`bondIdentifier:stack/chars/active`；临时层非 0 时写 `12+2`） |
| `[prep-bonds] R7 P1 末 +48（同首）…` | 回合往前走 / 进结算 / 落盘 | 末拍；与首拍相同就标 `（同首）` |
| `[prep-bonds] 槽位普查 P1 … 槽：+0x28=n7 [1,2,3,4,5]; …` | 一局摊一次（认出来了也摊） | 每张表的 size 与首元素前 5 个 int，用来确认认的是不是 `bonds` 那张 / 认不出时定位偏移 |

**一局一份**：`matches/saved-seeds.tsv`，一行 `seed<TAB>路径`，只追加、整份读。落盘前 `saved_seed_lookup(dir, seed)`：这个 seed 已经落过 → **直接返回那份路径**，不写第二份；写成功后 `saved_seed_remember`。App 重启后 `saved-seeds.tsv` 仍在，所以「同一局又点启动」不会重复写。

**容量 / 清理**：

| 项 | 策略 |
|---|---|
| 自动删除 | 无：`matches/` 不设份数上限、不轮转 |
| 一局一份 | 靠 `saved-seeds.tsv` 按 seed 去重 |
| `seed == 0` | 不参与去重（拿不到身份时宁可多写一份，也不要张冠李戴） |
| 索引重建 | 删掉 `saved-seeds.tsv` 即可，下一次落盘重新记；旧重复文件不会被自动删 |
| 单份体积 | 随回合数增长：整局实例 174974 B，半局 42461 B |

**写失败**不影响 HUD（返回 `None`，下一拍重试；一局只成功写一次）。落盘之后清运行时状态：只留 `session`（提示里要用它的路径），`rounds` / `status` / `scene` / `bounty` / `battlefield` / `records` / `enemy_stats` 清空。历史回看见 ADR-0065（记录块里切到「对局历史」，只读 `matches/`，不改这份落盘格式）。

### 8.1 每回合生命首末 + 掉血（2026-12-01）

`players[].rounds[]` 多了 `hpStart` / `hpEnd` / `hpLost`。**4 位玩家**的生命每拍都在 `status.players`
（`AutoChessBattleSceneStatus.runtimePlayers`，ADR-0043 已核），记录本按 `(回合, 玩家)`
把「这一回合第一次读到的生命」记成 `hpStart`，之后每拍刷 `hpEnd`。

**掉血 = 生命首末相减**，跨回合边界那笔**回补到上一回合**（新回合第一拍读到更低就补上一回合的
`hpEnd`）。2026-12-01 用户核对：R6 `29→28` = −1、R8 `28→22` = −6 / `27→17` = −10，正是他们在游戏里
看到的掉血回合与数值。

⚠️ 服务端 `status+0x68` 的 `[uid, cost]` 表**晚一拍**：我们在 R7 读到的是 R6 的掉血、R9 读到的是
R8 的掉血（用户：「我的记录扣血在 R7/R9，实际是在 R6/R8 漏的怪」）。按它记会整体错一回合，
所以**不用它做显示**（不删代码里的口径说明，表不再参与 `hpLost`）。

⚠️ **生命会被技能交换，涨不是 bug**（2026-12-01 用户说明）：「信仰搅拌机」的技能效果会把两位玩家的
当前生命**对调** —— 那一局 R5 P1 `20→27`、P3 `27→20`，正是交换，不是读错、也不是回血。
所以：① `hpEnd > hpStart` 是正常数据，**不要当成 uid 串了去查**；② 交换出来的那一侧显示的
`❤ −N` 是「生命变少了 N」这个事实，跟「漏怪掉血」不是一回事，别拿它反推漏怪。
这一局真正的掉血只有 R3（P1 −1、P2 −2），与联防流水无关 —— 扣血看的是**自战**那场的结果。

前端每回合头信息行**只画 `❤ −N`**（用户 2026-12-01：「`29→22` 和 `−7` 语义重复了，只留 `-#` 即可」），
不再画生命首末；老存档没有这一格 → 不画。
自战漏的**明细**也挂在同一张卡上：`players[].selfLeaks[]` 从 `{round, count}` 扩成
`{round, count, escapes[{enemy, inst, token}]}`，见 ADR-0048 §13。

### 8.2 掉线标记（2026-12-01）

用户 2026-12-01：「第 9 回合 P2 退了，P4 是一开始就退了。」掉线的玩家在内存里往往**还留着一条**
旧条目，光看数据分不出死活 —— 这一局就是：uid 4 从 R1 起「在字典里、但无布阵 + 生命 0」，
uid 2 到 R15 一直有数据，跟「P2 第 9 回合退了」在数据上对不上。

**实测（用户问「掉线后生命还在变吗？」）**：**不再变**。P2 第 9 回合退，之后生命一直是 15、
无掉血；布阵 R9~R15 是同一份（16 枚，签名相同）；商店等级冻结在 5。P4 开局就退，生命全程 0、
布阵 0 枚。内存里留下的是**冻结的旧条目**，不是托管在打。

所以：

- `RecBoard` / `RecPlayer` 多一格 `connect`（`RunTimeScenePlayerData.connectStateType`，`1 = ONLINE`）：
  第一次读到离线就记下那一回合（`offlineAt`），重连清掉；卡头标 `R9 离线` / `离线`，整卡压暗。
- **掉线后不再把这份冻结数据写进新回合**：只保留掉线那一回合的最后一份（`absorb` 里
  `frozen = round > first_offline_round` 直接跳过回合格与生命首末）。不挡的话看板上
  「退了的人每回合还满编」—— 这一局 P2 的 R10~R15 就是这么来的。前端再兜一层：
  离线卡只画到 `offlineAt` 且跳过空布阵行（P4 那种开局就退的，只剩「离线」标记）。
- 漏怪 / 掉血照记（真实发生过的才算；P2 只有 R9 那 9 只）。
- **判定依据**：`RunTimeScenePlayerData.connectStateType`（新布局 `playerStatus+0x34`，
  旧布局 `+0x2C`），**只有 `== 1` 才算在线**。读不到（`connect: None`）**不判离线**，
  但**已经判过离线的人**这一拍读不到时仍然冻结（否则会给退了的人写出一条空的新回合行 ——
  2026-12-01 23:37 那局 P2 开局就退、`R1` 已标离线，后面某一拍读不到就又写出条 `R15` 空行）。
  原始值 `connect_raw` 留着，每次变化写一行
  `[records] connect @R9：P1=1 P2=0 P3=1 P4=-1`（`-1` = 没读到）。
  ✅ **实机已核**（2026-12-01 23:37 那局）：开局就退的 P2 读到 `connect=3`，日志
  `[records] connect @R1：P1=1 P2=3（离线） P3=1 P4=1`，卡上标了离线、记录只留 R1 —— 判据成立。
- `poll` 另写 `[records] 玩家集合变化：…`，「哪张卡什么时候停了」直接从 app.log 看。

### 8.3 漏怪数按掉血补足（2026-12-01）

用户 2026-12-01：「这局 R12 所有人都漏了，但因为**每回合漏怪扣血最多 10 点**，所以我们都 −10，
实际漏怪可能更多 —— 但这种情况拿不到实际漏怪明细，漏怪统计没有计算，补上
（例如某个玩家目前漏怪数是 4、R12 扣 10 血，应该显示 `14+`；自己的漏怪目前是对的）。」

规则：**漏一只扣 1 点生命，每回合最多扣 10 点**。所以：

- 某回合掉血 `lost`、记录到的漏怪 `rec` 比它少 → 还有 `lost - rec` 只没记到（明细拿不到），
  数量按掉血补到 `lost`；
- `lost >= 10` 且 `rec <= lost` 的回合是**封顶**回合，真实只数不确定 → 整个数标成**下界**，界面写 `N+`。

口径：**自己看抓包 `337` 的自战漏，别人看联防流水**（卡片上「漏 N」本来就是这两个来源，只是没补足）。

实机对拍（2026-12-01 23:37 那局，全员 R12 掉 10 血）：

| 玩家 | 记录到的漏怪 | 掉血 | 显示 |
|---|---|---|---|
| P1 | 联防流水 4 只（R12 一条都没有） | R12 −10 | `14+` |
| P4 | 联防流水 40 只 | R12 −10 | `50+` |
| 自己（P3） | 自战漏 R4 1 + R12 14 | R4 −1、R12 −10 | `15`（R12 记到 14 > 10，不是下界） |

实现：视图层 `leakCountOf(recByRound, lostByRound)`（`hudRecords.ts`）→ `leakShown` / `leakTop`；
卡片写 `漏 {{leakShown}}{{leakTop ? '+' : ''}}`，悬停说明「封顶那几回合超过 10 只的明细拿不到」；
局摘要（`recordsSummaryOf`）同样用补足后的数。

**「联防漏怪 ≥ 掉血」是正常的**（用户 2026-12-02 补充）：联防时漏掉的怪可以被队友击杀，**击杀就不扣血**。
所以某回合「联防流水记到的只数 > 掉血」不是数据错 —— 差额就是被清掉的那些；掉血只反映
「漏了且没清掉」的只数。补足公式因此仍是 `max(记录数, 掉血)`：记录多就按记录（那是真的漏了），
记录少才按掉血补（没记到但确实扣了血）。

## 9. 未定

- `RunTimeScenePlayerData` 的金币 / 上场上限在现行布局里没有定位到（`+0x20` 起是指针），这两个字段不进界面。
