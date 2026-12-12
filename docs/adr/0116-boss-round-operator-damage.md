# ADR-0116：14 / 15 首领回合的「对领袖输出」（榜单前三 + 每位玩家总伤害）

> **决定**：两个首领回合（R14 最终攻势 / R15 隐秘核心）里，HUD 读游戏自己那份
> `AutoChessBattleStatusDataModel.bossDamageList`（**恒为前三名干员**，每项 `{玩家, 棋子, 伤害}`）
> 与 `ScenePlayerData.bossDamageRatio`（**每位玩家**占领袖总生命的比例）。
> 实况窗加一块「对领袖输出」：前三名干员 + 每位玩家一行比例；信息窗「对局记录」顶部加
> 「首领回合」段（R14 / R15 各一段：每人总伤害 + 榜单前三）。落盘 JSON 一并存
> `records.bossDamage` / `records.bossPlayers` / `records.bossHp`，历史详情同一套渲染。

## 1. 需求

用户 2026-12-06：「现在，我想做 14、15 两个 Boss 回合，每个干员的输出统计。提示，游戏中有显示
对 boss 输出最高的三名干员的伤害占比。」

## 2. 数据：客户端只保留榜单前三

实机（2026-12-06 那一局，R14 / R15 各 8 拍）读到的 `bossDamageList`：

| 拍 | 行数 | 内容（按伤害） |
|---|---|---|
| R14 #1 | 3 | P1 113 / P2 97 / P2 99 |
| R14 #2 | 3 | P1 113 / P2 97 / **P4 44**（P2 99 掉出） |
| R14 #8 | 3 | P1 113 / **P4 44** / **P4 291** |
| R15 #1 | 3 | P1 113 / P2 97 / P1 135 |

**行数恒为 3、名单会换人、伤害只增不减** —— 这是游戏维护的**前三名榜单**，不是全量干员明细。
掉出前三的那位，之后的伤害就查不到了；客户端没有别的地方存「每名干员对领袖的伤害」
（`Character` / `ChessInst` / `BattleStats` 都没有这一格，见研究文档 §1.4）。

所以「每个干员」在客户端拿不到。HUD 按能拿到的两份数据做：

| 数据 | 来源 | 口径 |
|---|---|---|
| 榜单前三 | `bossDamageList`（`battleStatus+0x48`） | 每项 `{ uidIndex@0x10, chessId@0x14, damage@0x18 }` |
| 每位玩家总伤害 | `ScenePlayerData.bossDamageRatio`（`playerDataModel+0x18`） | 比例 × 领袖总生命 |
| 百分比分母 | `BossBattleData.bossHp@0x10` | 本回合最大值（实测**恒定**，就是总生命） |

`chessId` 是 `chessIdentifier` 整数 → 查 `autochess_chesses.json` 的 `identifier` 得干员名 / 头像。

## 3. 实况窗（`hud`）

`hud-bossdmg` 块，排在「本回合出怪」之后、「悬赏」之前：

- 块头：`对领袖输出` + 右侧 `R14 · 领袖 2629w`；
- 三行：名次 / 头像 / 名字（别人的行缀 `P2`）/ 伤害（万位缩写）/ 占领袖百分比，前三名描金。

只在该回合真的读到榜单时出现；换回合（R14 → R15）榜单由游戏清空，块跟着消失再按新回合长出来。

## 4. 对局记录（信息窗）

记录页顶部一段「首领回合」，R14 / R15 各一小节：

- 标题：`R14 · 领袖 2629w`（总生命没读到就写「总生命未读到」）；
- 榜单前三：头像 + 名字 + `P#` + 伤害 + 百分比。

每位玩家的 `bossDamageRatio` 仍从内存读、写进 `records.bossPlayers`，但**暂不上屏**：实机一局里
P2 读到的比例是 0 而它的干员在榜单里有 8.4% 伤害 —— 口径没核清之前不拿它当数。

落盘：`Records.bossDamage`（`{round, owner, chess, damage}`）、`Records.bossPlayers`
（`{round, owner, ratio, damage}`）、`Records.bossHp`（`{round, hp}`）。老存档没有这三格 → 界面不画。

## 5. 累计与清表

`bossDamageList` 在首领战里是累计值，开战前由 `ClearBossDamageList` 清空。Rust 侧按回合留
**最后一拍**的榜单（更完整 / 总伤害更大的那一拍才替换，半张表不覆盖整张）；每位玩家的比例只增，
取最大值。R14 与 R15 是两个键，两场的伤害不会相加。

## 6. 实机验证（2026-12-06）

R14 最后一拍（state 6 → 3 前最后一次读到）：

```
R14  hp=26285550  P1 113 18.0% · P4 44 14.1% · P4 291 13.7%
R15  hp=43199730  P4 303 24.0% · P1 113 17.9% · P2 97 12.3%（state 7 结算那一拍）
```

用户对着游戏右侧伤害排行核对：**人名与百分比一致**。两个分母也与活动表对得上 ——
`boss_4` 在 `mode_multi_abyss` 的 `bloodDataDict` 是 6,555,000，×4.01 = 26,285,550；
`boss_8`（隐秘核心）是 10,773,000，×4.01 = 43,199,730。

`[bossdmg]` 日志（5 s 节流）写 `R / 阶段 / 模式 / 首领 / 领袖生命 / 行数 / 榜单` +
`每人比例`，实机核对就靠它。

「所有干员 + 队伍合计」走另一条线：`BattleLogger.m_logs`（`LogItem`：`type=7 MODIFY_HP`、
`source{type,key}`、`target{type,key}`、`realDelta`）按事件聚合，按 `(source charId, target enemyId)`
累计每回合伤害，写进 `Records.damagePairs`；界面在「首领回合」段里按 `bossEnemyMap` 把目标对回首领，
给出**所有干员**（不只前三）的对首领伤害、含小怪的总输出与队伍合计。

> ⚠️ 这一段的前提**当天晚上就被推翻了** —— `m_logs` 里根本没有伤害，`BattleVerboseRecorder` 在这个
> 客户端恒为 null。真正能用的全量来源是 `BattleStats.charAdvancedStats`，见 §8。

链是 `DataCenter+0xF0 → battleStatus+0x20` 的 `SelfBattleRoundStatus+0x38` → `Scheduler+0x130`
→ `BattleController`：**`m_logger` 在 11-24 构建挪到了 `+0xE0`**（09-24 的 `+0xD8` 现在是
`m_tempLifePointDict`，按类名 `BattleLogger` 收口）。每拍最多消费 4000 条新日志，避免拖慢轮询；
换 logger / 条数回退即清零重来。`m_logs` 为空时退回 `BattleStats.charAdvancedStats`（按 `charId`
的打全部敌人总输出），两者都只在作战 / 联防 / 首领战里读。

## 7. 改到的文件

- `src-tauri/src/memrounds.rs`：`LiveBossDamageRow` / `LiveBossPlayerDamage`、
  `read_boss_damage` / `read_boss_players`、`LiveStatus.bossDamage/bossTotal/bossHp/bossPlayers`、
  `RecBook.boss_damage/boss_hp/boss_players` + `absorb_boss_damage`、
  `Records.bossDamage/bossHp/bossPlayers`、`[bossdmg]` 日志
- `src/liveRounds.ts`：`LiveBossDamageRow` / `LiveBossPlayerDamage`、`LiveStatus` 四格、
  `Records.bossDamage/bossHp/bossPlayers` 与元素类型
- `packages/sph-kit/src/dataTypes.ts`：`CharChess.identifier`（整数棋子 id）
- `src/components/HudApp.vue`：实况块「对领袖输出」、`chessByIdent`、`bossRoundViews`、记录页顶部的首领回合段
- `docs/research/卫戍协议_首领输出统计_内存取证.md`：类 / 偏移 / 语义取证

## 8. 更正（2026-12-07）：逐事件日志这条路是死的，全量改读 `charAdvancedStats`

§6 里「按 `m_logs` 逐事件聚合」**行不通**，两处都错了，实机 + 活内存核对如下。

### 8.1 `m_logs` 不是伤害日志

`dump.cs`（09-24）里有两个同名 `LogItem`，长得很像但不是一回事：

| | 字段 | 是什么 |
|---|---|---|
| `BattleLogger.LogItem`（`m_logs@0x20`） | `timestamp / signiture / op / direction / pos / extraInfo` | **玩家操作流水**（谁在哪个格子放人、开技能、撤退） |
| `BattleVerboseRecorder.LogItem`（`m_detailLogs`） | `type / frameCnt / source{type,key,uid} / target{type,key,uid} / modifier{realDelta,afterValue}` | 逐次 HP / SP / cost 变化 |

之前读 `m_logs` 按第二套布局解，读出来的就是 `t15 6553710:→0:` 这种垃圾 —— 把 `float timestamp`
当 `type`、把 `op` 当 `source.type`。这块内存里从来没有伤害。

### 8.2 `BattleVerboseRecorder` 在这个客户端恒为 null

活内存核对（2026-12-07 06:3x，`BattleLogger@0x4302B4460`，`[probe]` / 独立只读探针同结果）：

```
+0x10 m_randomSeed        = 0xD185914
+0x18 m_controller        -> BattleController
+0x20 m_logs              -> List`1
+0x28 m_squad             -> List`1
+0x30 m_stats             -> BattleStats
+0x38 m_verboseRecorder   = 0        ← 空
```

`BattleLogger` 对象本身只到 `0x40`（再往后是堆里下一个对象），所以不是「偏移挪了」，是**没建**。
`BattleLogger._CreateVerboseRecorder(gameModeType)` 在卫戍模式里直接跳过 —— 逐事件记录是给
「报 bug 附战斗日志」用的，普通对局不写（`SAVE_DIR = "BattleLog"` 那份文件在磁盘上也没生成过）。

结论：**逐事件伤害在这个客户端拿不到**，`Records.damagePairs` 恒为空（字段留着，客户端哪天开回来就能用）。

### 8.3 能拿到的是 `BattleStats.charAdvancedStats`

`BattleStats@logger+0x30`，字段偏移与 09-24 dump 一致（活内存逐格核对：`charStats@0x18`、
`enemyStats@0x20`、`skillTrigStats@0x28`、`charAdvancedStats@0x30`、`totalDamage@0xBC`）：

```
charAdvancedStats = ListDict<string, CharAdvancedStats>   （ListDict : List<KeyValuePair<K,V>>）
  → _items@0x10（KeyValuePair[]），_size@0x18，元素从 数组+0x20、步长 16（key 8 + value 8）
CharAdvancedStats.outputDamageTotal = float @ +0x20
```

两个实机坑，都踩过：

1. **值是负数**。客户端存的是「掉血的符号约定」，`outputDamageTotal` 读出来 `-10697`；
   直接按 `> 0` 过滤会一条都不剩（`[bossout]` 空了整整一晚就是这个）。取绝对值。
2. **按回合清空**。备战那几拍 `_size = 0`，作战期间才有（实测 7 条：`char_219_meteo` /
   `char_4058_pepe` / `char_4082_qiubai` / `char_258_podego` …）。所以要在**作战 / 联防 / 首领战**
   的每一拍读、按回合记**最大值**；`BattleStats.totalDamage@0xBC` 是整场累计，不能拿来当回合值。

口径要说清楚：这份是**「打所有敌人」的总输出**（含小怪），**不是「对领袖」**；要让「对领袖」只有
榜单前三（`bossDamageList`）那一份权威数字。而且它只覆盖**本客户端模拟到的那套阵容**（自己那 8~10 名，
实测 `selfIndex=3`、R15 自己名下 10 条、榜单里 P3 仇白 617 万 ⊆ 我方仇白总输出 816 万）—— 队友的干员
只有榜单前三（服务端算好下发的），客户端没有他们的全量。所以界面上：

- 「榜单前三」（只在 R14 / R15 段里）= 游戏自己算的**对领袖**伤害与百分比（分母是领袖总生命，4 名玩家混排）；
- **实况窗「输出」卡**（`hudSections` 的 `output` 块）= 本回合我方每名干员的总输出 + 合计，百分比分母是该回合我方合计；
- **记录页**只在 R14 / R15 段里留「我方 N 名 · 总输出（含小怪）」那一排（用户 2026-12-07：
  「记录中只保留 R14/15 的输出数据和榜单」）—— Rust 侧 `note_char_output` 也只对 14 / 15 落档，
  其余回合的实时输出只走实况窗。

因为 `charAdvancedStats` 是**每场战斗各自维护**的（不是首领战专属），所以每个作战回合都有；实测
同一局里 R10 与 R15 都读到了，实况窗每回合都画、记录只留首领那两回合。

榜单里**自选（DIY）棋子**的名字：静态数据里 `chessId = chess_char_5_diy1_b`、`charId = null`，
要按**那位玩家**那份抓包 `diy` 映射补出真实干员（否则画 `#300` + 问号头像，用户 2026-12-07：
「赤刃明霄陈还是问号」）。前端统一走 `chessResolve(ident, owner)`（实况榜单与记录榜单同一套）。

### 8.4 改到的文件（§8）

- `src-tauri/src/memrounds.rs`：`LiveCharOutput` / `RecCharOutput`、
  `LiveStatus.charOutput`、`RecBook.char_output` + `note_char_output`（按回合取最大）、
  `Records.charOutput`；`read_char_output` 改读 `charAdvancedStats` 并取绝对值；
  `[probe]` 一行摊开 `center / model / bossRows / logger / detail / charAdv / totalDmg` + 前 4 条
  `charId=总输出`（`[bossout]` 也打）；`m_logs` 那套 `LogLayout` 布局猜测已删
- `src/liveRounds.ts`：`LiveCharOutput` / `LiveStatus.charOutput`、`RecCharOutput` / `Records.charOutput`
- `src/hudSections.ts`：实况窗新增 `output` 块（「输出」卡）
- `src/components/HudApp.vue`：`bossRoundViews` 只留榜单前三 / 每人伤害；`bossOutputByRound`（记录页 R14/15 段）+
  记录页「每回合我方输出」段（1~15 每回合一段：合计 + 每名干员）

### 8.5 同名棋子：客户端就是合并的，界面标 `×N`

`charAdvancedStats` 的键是 **`charId` 字符串**（`char_4082_qiubai` 这种），所以「同一张卡上了两只」
在客户端里就已经并成一条了 —— 我们**拆不开**（能按棋子实例记的只有榜单 `bossDamageList`，而它只留前三；
逐事件日志那条路见 §8.1/8.2，是死的）。

能做的是别让人误读：实况窗「输出」卡与记录页 R14/R15 段，凡是场上有多只的干员，名字后面标 `×N`，
悬停写「场上 N 只，这一行是 N 只合计（客户端按干员合并）」。只数取自本回合自己那份布阵
（`Records.players[].rounds[].chess`，ADR-0117 锁在进入战斗那一拍），道具棋子（`kind != 0`）不算。
