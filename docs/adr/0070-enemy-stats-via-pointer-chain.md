# ADR-0070 四维采样改走指针链（`Scheduler.m_managedWaveEnemies`），战斗中不再全堆扫描

> **决定**：敌人四维采样不再按 `Enemy` 类指针扫私有堆，改成每局找一次 `Torappu.Battle.Scheduler`
> 实例，之后只点读它的 `m_managedWaveEnemies@0xC0`（`List<Enemy>`）。找不到 `Scheduler` 的局退回原来
> 的扫堆路径，行为不变。

## 1. 为什么要改

`enemy_stat_pass` 是「按类指针扫全堆」找 `Enemy` 实例。实测（2026-12-02，202 个战斗阶段心跳窗口）：

| 指标 | 值 |
|---|---|
| 每 15 s 拍数 | 中位 5 |
| 单拍耗时 | 中位 2.29 s、p90 3.40 s、最高 3.80 s |
| 「全部便宜（<100 ms）」的窗口 | 17 / 202 |

也就是战斗阶段**基本一直在读游戏内存**（每次全量扫约 3164 个私有区段）。设计里「平时只扫提示区段、
每 5 拍才回全量」被「扫到命中但过不了筛就清提示」拖成了连续全扫。空闲（非对局）时不扫，CPU 为 0。

## 2. 链的走法

元数据（`arknights_actool/.data/il2cppdump/mini_2.8.01.tsv`，2.8.01）：

| 类 | 字段 | 偏移 | 类型 |
|---|---|---|---|
| `Torappu.Battle.Scheduler` | `m_managedWaveEnemies` | `0xC0` | `List<Enemy>` |
| `Torappu.Battle.BattleController` | `<unitManager>` | `0x2C0` | `UnitManager` |
| `Torappu.Battle.UnitManager` | `<enemies>` | `0x20` | `UnorderedArray<Unit>` |

采用 `Scheduler.m_managedWaveEnemies`：它是**普通 `List`**，布局已有现成读法（`list_items`：`+0x10`
是 `T[]`、`+0x18` 是长度），不必再校准泛型 `UnorderedArray` 的内部偏移；`UnitManager` 那条留作备选。

### 2.1 首选：从 `AutoChessDataCenter` 取（不扫堆）

| 类 | 字段 | 偏移 | 类型 |
|---|---|---|---|
| `AutoChessDataCenter` | `battleStatus` | `0xF0` | `AutoChessBattleStatusDataModel` |
| `AutoChessBattleStatusDataModel` | `m_selfBattleStatusInfo` | `0x20` | `Dictionary<int, SelfBattleRoundStatus>` |
| `SelfBattleRoundStatus` | `m_scheduler` | `0x38` | `Scheduler` |

`DataCenter` 是生产链路本来就在读的那个（`center_addr`），所以这条路只是几次点读。字典值的命中判据：
类名确实是 `SelfBattleRoundStatus`，且它的 `+0x38` 能读出通过 `looks_like_enemy_list` 的敌人列表。

**不能用服务端那份 `AutoChessBattleSceneStatus`**（实机诊断）：它 `+0x18` 是 `round`、`+0x20` 是
`forceEndTs`，全类没有任何 `Scheduler` 字段 —— 走它只会读出 `0x1` / `0x6B103C05` 这种值。

### 2.2 兜底：类名扫（每局最多 3 次、间隔 60 s）

`find_scheduler`：类名扫一次 → 取实例 → 同样用 `looks_like_enemy_list` 验前 3 只。这条**很贵**
（一次 3~4 s），只在首选路连续失败时用；每局试满 3 次仍失败就彻底退回扫堆。

之后每拍只点读列表里的对象，属性链与原来完全一致（`calibrate_attrs` 校准 `m_attributes` / `m_rawData`）。

## 3. 与「基线」的关系

扫堆那条路要靠「线程起来先看到的一批算旧的（`-1`）」挡掉上一局 / 上一回合的冻结对象。走链时
列表里就是**场上这一波**，没有那些残留，所以战斗中第一次读到的样本直接记成本回合
（`first[ptr] = round`），不再白扔一拍等基线；非战斗阶段仍按老规矩记 `-1`。

## 4. 边界

- 换局（回合倒退）与换进程时 `sched` 清零，下一局重新找；
- 找不到 `Scheduler`、或找到但列表一直空 → `sched = 0` 后该拍退回扫堆，不会出现「链挂了就没数据」；
- 兜底路**必须节流**：类名扫一次 3~4 s，逐拍调用会把单拍耗时从 2.3 s 拉到 9.7 s 量级；
  这里首选状态对象路径，兜底每局最多 3 次、间隔 60 s；
- `m_managedWaveEnemies` 只管**本波次**，如果某个回合分多波出怪，已经离场的批次不在列表里 ——
  它们本来也已经不在场上，四维采样要的正是场上单位。

## 5. 验证

实机（2026-12-03 01:51 起，`Scheduler=0x461670540`）：

| 指标 | 扫堆（12-02） | 走链（12-03） |
|---|---|---|
| 单拍最长（中位 / 90 分位） | 2.29 s / 3.40 s | **0 ms / 0 ms** |
| 每 15 s 拍数 | 5 | 6 |
| 每拍样本 | 300~480 | 20~33（只含场上这一波） |

对表：`match-65592236`，171 条 / 去重 39 条，**13/13 回合与表一致**（最大偏差 0.09%），
单条 >1% 的样本 1 条（R15 的特殊单位，倍率 2310%，按 §9 尾注单独处理）。

- 心跳新增 `链=`（这一窗里有几拍是走链读的）。`链>0` 且 `最长` 掉到毫秒级 = 生效；
- `pnpm verify` 钉住 `find_scheduler` / `scheduler_enemies` / `looks_like_enemy_list` 三个函数与
  `Scheduler` 的 `0xC0` 常量；
- 实机口径不变：`node scripts/verify_enemy_scale.mjs` 仍应 15/15。
