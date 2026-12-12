# ADR-0153：漏怪里的召唤物按「实例号高 16 位 = 标识符」补名字

> **决定**：漏怪流水里 `enemyId` 为空的召唤物条目，按 `enemyInstId >> 16` 取下 16 位的
> `extraEnemyIdentifier`，到客户端静态表 `AutoChessData.randomEnemyAttributeDict`（`enemyKey` +
> `extraEnemyIdentifier`，48 条非零）里反查召唤者的 `enemyKey` 补上名字；同时把客户端
> `EscapedEnemyInfo` 的字段偏移改正为 `inst@0x10 / enemyId@0x18 / uidIndex@0x28 / isToken@0x2C`。

## 1. 为什么（现象）

历史记录里的漏怪一直有一批「召唤物（未识别）」：近 30 局 2207 条漏怪里 240 条（10.9%），
**240 条全是 `isToken=true`**；最近一局（seed `1403489417`）14/109，全部集中在 R6、R11
（`REBORN` 回合）。

实测对账（`[esc]` 日志）：

| 回合 | 服务端流水 | 客户端流水 | 落盘 |
|---|---|---|---|
| R6 | 2 条（都有名字） | 17 条 | 6 条（2 有名 + 4 未识别） |
| R11 | 12 条（都有名字） | 22 条 | 22 条（12 有名 + 10 未识别） |

**不是解析丢了名字**：服务端 `AutoChessBattleEscapedEnemyInfo` 与客户端 `EscapedEnemyInfo`
都没有「召唤物名字」这一格，抓包 `337` 正文也只有 `[u32 inst][u8 isToken]` 5 字节。
名字根本不在漏怪条目里。

## 2. 反编译：名字在哪

用 `pnpm dump --methods` 的方法表 + capstone（本机临时）反汇编本构建（11-24 / 2.8.01）：

| 方法 | RVA | 读出来的事 |
|---|---|---|
| `AutoChessLevelEnemyManager.GenerateHelpBattleEnemyData` | `0x00c1d200` | 漏怪条目补名字的唯一入口 |
| `AutoChessDataIndexer.GetSummonedEnemyIdByIdentifier` | `0x00bb13a0` | `[this+0x40]` 是 `Dictionary<int,string>`，`TryGetValue(identifier)` |
| `AutoChessDataIndexer._InitSummonEnemyIdentifierIndexer` | `0x00bb2990` | 从 `AutoChessDataCenter.gameData@0x20 → AutoChessData.randomEnemyAttributeDict@0x80` 逐条建表：`identifier@0x1C → enemyKey@0x10` |
| `DataConverter.Refresh(AutoChessBattleEscapedEnemyInfo, EscapedEnemyInfo)` | `0x00bf1b40` | 客户端字段排布：`inst@0x10 / enemyId@0x18 / uidIndex@0x28 / isToken@0x2C` |
| `AutoChessDataBridgeMultiPlayer._ConvertEscapedEnemyInfo` | `0x00bd4840` | 同一组偏移，反向（客户端 → 服务端） |

`GenerateHelpBattleEnemyData` 的核心控制流（`0x00c1d4fd`）：

```text
cmp byte ptr [rsi+0x2c], 0      ; isToken
jne resolve                     ; 是召唤物 → 走标识符反查
mov rcx, [rsi+0x18]             ; 否则看 enemyId 是否为空
call string.IsNullOrEmpty
jne resolve                     ; 空 → 也走反查
mov r15, [rsi+0x18]             ; 有名 → 直接用
resolve:
movsx r14d, word ptr [rsi+0x12] ; ← inst 的高 16 位（instId@0x10 的 +2）
call get_indexer                ; AutoChessBattleUtil.get_indexer
call GetSummonedEnemyIdByIdentifier(identifier)
```

也就是：**游戏自己就是这么给召唤物起名的** —— 实例号高 16 位是召唤者的
`extraEnemyIdentifier`，查表得到召唤者的 `enemyKey`。

## 3. 数据侧验证

`activity_table.json`（2026-11-06 归档，`autoChessData.randomEnemyAttributeDict`）里
`extraEnemyIdentifier > 0` 的 48 条，和这一局对上了：

| 实例号 | `>> 16` | 表里的 `enemyKey` | 该回合实际出的敌人 |
|---|---|---|---|
| `2294020 = 0x230104` | 35 | `enemy_1436_dsdivi`（诡核集养者） | R6 的采样里有这一只 |
| `2490625 = 0x260101` | 38 | `enemy_1220_dzoms_2`（仁慈之触） | R11 的采样里有这一只 |

R6 是「诡核集养者」分裂、R11 是「仁慈之触」类召唤物 —— 和用户说的「召唤物是当回合实际出的
敌人产生的」一致；`extraEnemyKeyList` 对这两条就是它自己（分裂体保持同一个 `enemyKey`）。

## 4. 实现

1. `summon_ident(inst) = (inst >> 16) & 0xFFFF`（纯函数，可测）；
2. `summon_id_map(h, pid, center)`：`center+0x20`（`gameData`）→ `+0x80`（`ListDict`）→
   每对 `KeyValuePair<string, AutoChessRandomEnemyAttributeData>`（步长 16）→
   `value+0x1c`（identifier）/ `value+0x10`（enemyKey）。**按进程缓存**（静态数据，读一次就够）；
   读不到就返回空表，行为与改动前一致；
3. 两处补名：`337` 自战漏怪（`parse_337` 拿 inst 之后）、客户端联防流水（`chain_read` 之后）；
   补上名字时 `token` 仍为 `true`，界面照旧画「召唤」；
4. `chain_read` 的客户端偏移改正：`inst@0x10 / enemyId@0x18 / uidIndex@0x28 / isToken@0x2C`
   ——以前按「服务端同构」猜的 `uidIndex@0x10 / isToken@0x24` 在这一版是错的。

## 5. 边界

- **反查不到就不补**：表里没有的标识符 / `gameData` 还没建出来 → 仍然显示「召唤物（未识别）」，
  不猜、不按名字顺序硬套；
- 标识符指向的是**召唤者**（分裂体保持同一 `enemyKey`），不是分裂后的 `_2` 变体 —— 这和游戏
  自己的 `GenerateHelpBattleEnemyData` 口径一致；
- 表是客户端静态数据，**不跨构建**：客户端更新后 `extraEnemyIdentifier` 可能重排，但每次进程
  启动都重新从内存读，不写死；
- 只读：`ReadProcessMemory` 读 `gameData` / `randomEnemyAttributeDict` 两张表，不写内存。

## 6. 验收

- `cargo test --lib`：`召唤物按实例号高十六位查名字`（35 / 38 / 0 / 负数）、
  `召唤物补名后仍标召唤`；
- `pnpm verify` 钉住 `summon_ident` / `summon_id_map` / `randomEnemyAttributeDict` /
  `e + 0x2C` 与本篇存在；
- 实机：下一局 R6 / R11 的未识别行应变成「召唤者名 ×N 召唤」；`[leaks]` 行里不再出现
  `inst=… 召唤` 后没有名字（表里有的那些）。

## 7. 首局实测（2026-12-10 21:34，seed `640783092`）

`[summon] 标识符表 48 条：1=enemy_10028_vtswd 2=enemy_10029_vtshld 3=enemy_10030_vtwand`
（20:44:19）—— 内存里读到的条数与 `activity_table.json` 的 48 条非零完全一致。

这一局 **95 条漏怪，0 条未识别**（上一局 109 条里 14 条未识别）；19 条召唤物全部有名字：

| 回合 | 召唤物 | 条数 | 实例号样本 |
|---|---|---|---|
| R3 | 大君之触（`enemy_1220_dzoms`） | 2 | `2556161`（`>>16` = 39） |
| R3 | 自制投石机（`enemy_10162_mnctpt`） | 1 | `213`（普通实例号，走应出映射） |
| R9 | 大君之赐（`enemy_1221_dzomg`） | 15 | `1313537`（`>>16` = 20） |
| R9 | 腐败骑士（`enemy_1513_dekght`） | 1 | `730`（普通实例号，`isToken` 本身为真） |

对账：R3 的 `enemy_1220_dzoms` 就在同回合采样到的敌人列表里；R9 的 `enemy_1221_dzomg`
（大君之赐）本身就是「大君」系的召唤物，标识符 20 与数据表一致。

另外，`read_escapes` 不再丢弃无名字条目之后，服务端流水也把召唤物算进来了：
R3 `status=6 / 链上=7`（上一局同回合是 `status=2 / 链上=17`）、R9 `status=31 / 链上=31`
—— 两份来源合并去重后仍是 95 条，没有重复。

**旧记录不会回溯补名**：老存档里 `enemy` 是空串、`inst` 又没落盘（`serde(skip)`），
没有可反查的实例号；这次只对 2026-12-10 21:34 之后的对局生效。

