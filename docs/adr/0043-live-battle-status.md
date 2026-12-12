# ADR-0043 实机状态 —— 阶段 / 回合 / 倒计时 / 生命 / 漏怪

> **决定**：阶段 / 回合 / 阶段倒计时 / 每个玩家的生命与商店等级 / 联防漏怪数全部从内存读：首选指针链 `AutoChessBattleSceneData`（ADR-0054），链不可用时退回扫堆找 `AutoChessBattleSceneStatus`；与出怪排期共用同一条 0.5 s 点读循环。

- 相关：ADR-0042（出怪识别，同一条只读通道）· ADR-0037（HUD 记录板）· ADR-0038（OCR 识别）· ADR-0049（记录板状态行的去处）· ADR-0054（指针链）· ADR-0059（抓包来源）

## 0. 一句话

服务端每拍下发的 `AutoChessBattleSceneStatus` 就是「这一局现在是什么状态」的整份快照 —— 一条只读链路拿到阶段 / 第几回合 / 阶段倒计时 / 每个玩家的生命与商店等级 / 联防漏怪数，和出怪排期（ADR-0042）走同一个 0.5 s 点读循环。

## 1. 为什么是它

四个问题里只有「出怪排期」能用 `SceneRoundEnemyData` 回答；阶段、回合、倒计时、玩家状态全在另一份结构里。客户端为了驱动整张战斗界面必须整份持有它，所以读到的一定是「游戏自己认的那个数」，不是从画面上认出来的。

实测（两局）：

| 场景 | state | round | forceEndTs | 玩家 | 漏怪 |
|---|---|---|---|---|---|
| 备战 | 3 `PREPARE` | 3 | 1795433318 | 4 人 hp 23/23/21/23 · shopLv 2 | — |
| 联防作战 | 5 `HELP_BATTLE` | 3 | 1795433441 | 同上（hp 未变） | 2 |
| 首领战 | 6 `BOSS_BATTLE` | 14 | 1795435738 | 4 人 hp 9/11/17/21 · shopLv 4~5 | 0 |

同一个对象在 2 分钟内自己从 3 变到 5 —— 它是活的，不是进场时的快照。

## 2. 字段（`Torappu.UI.AutoChess.Server.AutoChessBattleSceneStatus`）

| 偏移 | 字段 | 说明 |
|---|---|---|
| `+0x10` | `obUidIndex` | 观战对象 |
| `+0x14` | `state` | `AutoChessGameStateType`：见 §3 |
| `+0x18` | `round` | 第几回合（1~15） |
| `+0x20` | `forceEndTs` | 这一阶段的截止时刻（Unix 秒）→ 倒计时 = `− now` |
| `+0x28` | `runtimePlayers` | `List<AutoChessBattlePlayerRuntimeInfo>`（见下） |
| `+0x30` | `roundEnemies` | `List<AutoChessBattleRoundEnemyInfo>` = ADR-0042 读的那张表 |
| `+0x38` / `+0x40` | `specialPreparation` / `preparationStatus` | 特训备战 / 备战 |
| `+0x48` | `bossRoundDetail` | 首领关细节 |
| `+0x50` / `+0x58` | `selfBattleInfo` / `helpBattleInfo` | 自战在场敌人 / 联防漏怪 |
| `+0x60` | `bossBattleInfo` | |
| `+0x68` / `+0x70` | `specialEffects` / `lastBattleResult` | |
| `+0x78` | `settleBattleResult` | 结算 |

玩家（`AutoChessBattlePlayerRuntimeInfo`）：`uidIndex@0x10` · `gameFinish@0x14` · `connectState@0x18` · `shopLv@0x1C` · `hp@0x20` · `state@0x24`。

服务端给的玩家顺序不保证（实测会从 uid 2 开始），Rust 里按 `uidIndex` 排过再推给前端。

## 3. 阶段枚举（`AutoChessGameStateType`）

`0 NONE · 1 LOADING · 2 SP_PREPARE · 3 PREPARE · 4 BATTLE · 5 HELP_BATTLE · 6 BOSS_BATTLE · 7 SETTLE · 8 END · 9 PAUSE · 100 BATTLE_WAITING · 101 BOSS_PREPARE_WAITING · 102 PREPARE_RESTART · 103 SP_PREPARE_RESTART · 104 BOSS_BATTLE_RESTART`

界面文案在 `src/liveRounds.ts::PHASE_LABELS`（「备战 / 作战 / 联防作战 / 首领战 / 结算…」）；颜色按 `phaseKindOf` 归成 `battle` / `prepare` / `other` 三类，不逐个枚举配颜色。

## 4. 定位：链优先，扫堆兜底

链上（ADR-0054）：`sd +0x28` = `sceneStateData`（module，`data@0x18`）→ `state@0x10` / `round@0x14` / `forceEndTime@0x18`。链上没有状态对象、或链上 players 读不出时，退回服务端那份 `AutoChessBattleSceneStatus`（players / escaped 以它为准）。

扫堆时的四条初筛：类指针落在 `RoundEnemy` 类指针的元数据邻域（同类对象集中在一片）、`u64@+0x18` 必须恰好是 round（1~15，同时锁住 `int round` 后面 4 字节 padding 为 0）、`forceEndTs` 是合理区间里的非 0 Unix 时间戳、`+0x08`（il2cpp 的 monitor）为 0。再过一道收口：类名含 `AutoChessBattleSceneStatus`，两个 List 的 `_size` 合理。

只按字段形状挑不可行：`roundEnemies@0x30` 也是「`round` 在 1..15、后面跟两个 List」的形状，这种对象在堆里有几百个（`ItemBundle[]`、`ActionNode[]`、`Spine.*` 全撞），纯字段形状会命中 18 万个候选；放宽到类指针的 ±512 MB 元数据邻域反而到 711 万。`u64@+0x18` 恰好是 round 这一条把它收到 104 个类。

多实例取 `forceEndTs` 最新的那个：每局会留着两个（进场时的 `LOADING / round 1` 旧快照 + 当前那份），取错就会一直显示第 1 回合。实测两者差 116 s / 13 个回合。

类名怎么读：`Il2CppClass::name` 在 `+0x10`（`const char*`），`namespaze` 在 `+0x18`。这是判断「这个对象到底是什么类」的唯一可靠手段。

## 5. 界面

阶段与倒计时进「游戏状态」的标题栏，生命与漏怪进「对局记录」（ADR-0049）。一行完整形态：

```
第 14 回合 · 首领战 · 剩余 3:14 · 生命 9 / 11 / 17 / 21 · 漏 2 只
```

- 阶段 + 倒计时第一优先（决定「现在该干什么」），玩家生命第二（同盟要盯队友），漏怪只在真漏了才占位置 —— 380px 宽的看板不该常驻一个「漏 0 只」。
- 颜色：作战金、备战灰绿、漏怪红；悬停写全枚举原值、截止时刻、每个玩家的 hp/shopLv/掉线。
- 倒计时每秒自己走（`nowMs` 用 `setInterval` 推），Rust 只在数据变化时才推事件。
- 记录板的「当前回合」跟随实机：只在回合号变化时跟。用户点开别的回合看成员时不会被下一次推送拽回去。

## 6. 自战漏怪

`SelfBattleRoundStatus`：`total@0x10` / `killed@0x30` / `escaped@0x34`，外加三个 List。它的字段形状在指针数组里同样成立，按形状挑会命中海量噪声，所以必须按类名收口（ADR-0048）。联防漏怪读 `helpBattleInfo.escapedEnemies`（实测读到 2）。

## 7. 验证

- 阶段枚举 15 个取值都有人话、认不出的标 `阶段N`、归类三分；
- `forceEndTs` 按秒算倒计时（`3:14` / `0:59` / `0:00` / 负数 `—`），没给就不画倒计时；
- 状态行的三段取舍（没漏不占位、没玩家不画生命）、悬停写全；
- 回合跟随只跟变化、越界不动；
- Rust 侧四条判据都在代码里（邻域 + padding + 时间戳 + monitor）。

真机（提权 + 一局首领战中）：

```
headerRound = "回合 14"          ← 自动跟随
liveState   = "第 14 回合 · 首领战 · 剩余 3:14 · 生命 9 / 11 / 17 / 21"
chip        = "内存 15/15"
```
