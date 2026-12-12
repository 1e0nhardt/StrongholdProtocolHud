# ADR-0130：击杀数改读 `BattleStats.enemyStats`，不用 `killedEnemiesCnt`

> **决定**：本回合击杀数从 `BattleStats.enemyStats`（`ListCounterPool<EnemyStatKey>`）里算 ——
> 把 `CounterType.HP_ZERO` 且 `isInvalidKilled == false` 的计数加起来；漏怪取 `REACH_EXIT`，
> 遭遇取 `ENCOUNTER`。`BattleStats.killedEnemiesCnt@0x10` 仍然读，但只写进日志对账，不上屏。

## 1. 为什么换

`killedEnemiesCnt@0x10` 在卫戍模式里**从不写**：`.dev/logger_dump.txt` 里 5 次采样（含作战中途、
`totalDamage` 从 102 万涨到 643 万的那几拍）全是 `0`。所以它恒 0 不是「没打死人」，是这一格没被填。

真正的计数器在同一份 `BattleStats` 的 `+0x20`：

```csharp
public ListCounterPool<BattleStats.EnemyStatKey> enemyStats;   // BattleStats +0x20

public struct EnemyStatKey {
    public string enemyId;                         // 0x0
    public CounterType counterType;                // 0x8
    public bool isInvalidKilled;                   // 0xC
}
// CounterType: HP_ZERO=0 打死 · FALLDOWN=1 · REACH_EXIT=2 漏 · ENCOUNTER=3 · DEADLIKE_REACH_EXIT=4
// ListCounterPool<T> : List<KeyValuePair<T,int>>  → 值就是那个计数
```

它是**按「敌人 × 事件」分开记的**，所以除了总数，还能顺手算出「这只怪打死了几个」。

旁边还有一张 `charStats@0x18`（`CharStatKey{charId, SPAWN/DEAD/WITHDRAW}`），那是自己干员的
出场 / 阵亡 / 撤退计数，与击杀无关，暂不接。

## 2. 读法

`List<KeyValuePair<EnemyStatKey,int>>`：`_items@0x10`、`_size@0x18`、元素从 `数组+0x20` 起、
步长 **0x18**（键 0x10 + 计数 @0x10 + 4 字节 padding）。每条都验 `enemyId` 以 `enemy_` 开头，
认不出的整条跳过 —— 布局若与这版客户端对不上，结果就是「`n > 0` 但一条都认不出」，不会读出垃圾数。

## 3. 上屏口径

**这是「敌人被打死的只数」，不是「棋子击杀榜」。** 两个数都来自同一族结构，但不是一个东西：

| 界面上的字 | 来源 | 含义 |
|---|---|---|
| `自战 已杀 x / 应出 y` | `SelfBattleRoundStatus.enemyKilledCnt@0x30` / `enemyCntInTotal@0x10` | 我这**一场自战**被打死的敌人数 / 这回合一共出了多少怪（早就在屏上） |
| `击杀 N` | `BattleStats.enemyStats` 里 `HP_ZERO` 求和 | 本回合**整场**（含联防那一段）被打死的敌人数，按敌人种类分组再求和 |

- 实况状态行末尾加 `击杀 N`（`kills > 0` 才画）；悬停多一行
  `本回合击杀 N · 漏怪 M · 遭遇 K`。
- 与「自战 已杀/应出 · 漏 M」**并存但不混**：那一条是服务端给的自战口径，分母是「应出」；
  这一条是客户端战斗日志的计数器，分母是整场。两者在联防阶段会不一样，这是对的。
- 记录页暂不落档：等实机确认这张表在结算后还留得住，再决定要不要进 `Records`。

### 3.1 棋子级的击杀在哪

`SelfBattleRoundStatus`（我们本来就在读的那条）里还有一张：

```csharp
public List<BattleEnemyKilledInfo> enemyKilledInfos;   // +0x28
public struct BattleEnemyKilledInfo {
    public int enemyInstId;      // 0x0  被打死的敌人实例
    public int attackerInstId;   // 0x4  谁打死的（**棋子实例 id**）
    public AutoChessBattleDamageSrcType damageSrc;  // 0x8
}
```

**每次击杀一条**。按 `attackerInstId` 分组就是棋子击杀榜，而且因为带的是**实例 id**，
同名棋子（`×N`）也能分开 —— 这是 `charAdvancedStats`（按 charId 合并）做不到的。

要上屏还差一步：`attackerInstId` → 干员的对照表（运行时单位列表里应该有 instId + charId）。
所以现在先把这张表摊开写进日志看形状：`killedInfos=<条数> attackers=<不同击杀者个数>
srcs={<伤害源>: <次数>} first=[<敌人实例>:<击杀者实例>:<伤害源> …]`。
`attackers` 落在几个固定值上、`srcs` 集中在一两种，就说明读法对了。

## 4. 待实机确认

`[enemystats] R<n> n=… kills=… escapes=… enc=… killedCnt@0x10=… totalDmg=… self=<已杀>/<应出>/<已漏>
| killedInfos=… attackers=… srcs={…} first=[enemy:attacker:src …] | enemy_xxx:0:3 …`

`n` 是认出来的条数。若 `n=0` 而这一回合明明打死了怪，说明 `+0x20` 或步长与这版客户端不符，
照着这行日志再调（重扫一次就能定）。

## 5. 实机读数（2026-12-08 19:xx 那局）

`enemyStats` **确实记击杀**，而且分得很细：

```
19:17:02 [enemystats] R7 n=9  kills=77 escapes=19 enc=96 … | enemy_1116_liprr:3:56 enemy_1116_liprr_2:3:20
         enemy_1116_liprr:0:49 enemy_1118_lidbox_2:3:20 enemy_1116_liprr_2:0:16 …
19:20:57 [enemystats] R8 n=11 kills=48 escapes=12 enc=62 …
19:25:21 [enemystats] R9 n=17 kills=117 escapes=7 enc=124 …
19:32:23 [enemystats] R11 n=16 kills=58 escapes=5 enc=63 …
```

自洽性：R7 遭遇 96 = 击杀 77 + 漏 19。`CounterType 0 = HP_ZERO` 就是击杀，`2 = REACH_EXIT` 是漏。
所以屏上的 `击杀 N` 是可用的（这一局 R7 起就能看到数）。

同一批日志还定性了两件事：

- **`killedCnt@0x10` 15 个回合全是 0** —— 这一格在卫戍模式确实不写，和首批采样一致；
- **`self=0/0/0`**：`SelfBattleRoundStatus.enemyCntInTotal / enemyKilledCnt / enemyEscapedCnt`
  在这一版里全是 0，所以「自战 已杀 / 应出」那一组从来不会出现 —— 它也是空的，
  真正的击杀数只有本 ADR 这条 `enemyStats` 一路。

## 6. 现在能给出的击杀口径

| 数 | 来源 | 状态 |
|---|---|---|
| `击杀 N` / `漏怪 M` / `遭遇 K` | `BattleStats.enemyStats` | **可用**（按敌人种类分组再求和） |
| `自战 已杀 / 应出` | `SelfBattleRoundStatus.enemyKilledCnt@0x30` | 这一版恒 0，不会出现 |
| 棋子击杀榜 | `enemyKilledInfos@0x28` 按 `attackerInstId` 分组 | 探针一直读到 `killedInfos=0`，下一局再判 |
