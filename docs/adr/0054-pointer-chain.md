# ADR-0054 状态 / 场景改走指针链（`AutoChessBattleSceneData` → module → data）

> **决定**：`AutoChessBattleSceneData` 是本局的根，每个 module 的 `data` 都在 `+0x18`；poll 每拍沿这棵树一次读完整局的状态 / 场景 / 排期 / 玩家 / 漏怪，不再扫 5 GB 找状态。扫堆只剩「首次进局 / 换局时找 `sd`」这一件事。

## 1. 背景

扫堆找「状态 / 场景」每次 7~8 s，换阶段 / 换回合 / 对象重建都要重扫，HUD 出现空窗；扫堆拿到的排期还是「堆里所有同类行」，上一局的表会混进来。

## 2. 读取链：dump 里就有这棵树

`.data/il2cppdump/output/dump.cs` 里 `AutoChessBattleSceneData`（TypeDefIndex 29426）是本局的**根**，每个 module 的 `data` 都在 `+0x18`：

| 偏移 | 字段 | data 类型 | 我们要的 |
|---|---|---|---|
| `+0x10` | `sceneGameData` | `SceneGameData` | `modeId@0x10` / `bossId@0x18` / `hiddenBossId@0x20` / `stageSeed@0x28` / `selfIndex@0x2C` / `bannedBonds@0x30` |
| `+0x20` | `roundEnemyData` | `SceneRoundEnemyData` | `roundEnemies@0x10` = `List<RoundEnemy>`（`enemyType@0x10` / `enemyKey@0x18` / `actionIndex@0x20` / `count@0x24` / `round@0x28`） |
| `+0x28` | `sceneStateData` | `SceneStateData` | `state@0x10` / `round@0x14` / `forceEndTime@0x18` |
| `+0x30` | `playerRunTimeData` | `ScenePlayerRunTimeData` | `data@0x10` = `Dictionary<int, RunTimeScenePlayerData>`（`index@0x10` / `hp@0x14` / `gameFinish@0x18` / `shopLv@0x1C` / `shopCoin@0x20` / `gameState@0x28` / `connectStateType@0x2C`） |
| `+0x50` | `helpBattleData` | `HelpBattleData` | `escapedEnemyInfos@0x18`（联防漏怪条数） |

生产代码本来就在用这条链的 `+0x30 → +0x18 → +0x10`（`runtime_dict_of`，ADR-0047 的布阵字典），所以「`module.data@0x18`」这一层是实机验证过的；其余 module 是同一套形状，按 dump 的偏移读。自战排期在 `SelfBattleData`（`+0x48`）、机变选卡在 `spPrepareStateData`（`+0x40`），同一条链。

> 每个 module 里到底有哪些字段：`docs/research/卫戍协议内存对象图谱.md`，由 `python scripts/gen_memory_map.py` 从 `dump.cs` 生成 —— 按读取链分成各支、每个类一张偏移 / 字段 / 类型表、枚举取值、实机典型值，外加一节「已知不一致」（dump 与实机对不上的几处）。改读取逻辑先查它，别去 87 MB 的 `dump.cs` 里翻。

## 3. 决定

1. **校验根对象**：`[sd] == sd_class`（8 字节），不对 = 换局 → 一次重扫。
2. **一次读完**：`read_chain(h, sd)` 把各 module 读完 → `Chain { state, round, force_end, scene, rounds, players, escaped, runtime_dict }`。
3. **有链就用链**：`LiveStatus`（阶段 / 回合 / 倒计时 / 玩家 / 漏怪）与 `rounds` / `scene` / 布阵字典全部来自它；没有链（旧缓存 / 链读失败）才走原来的 `AutoChessBattleStatus + read_snapshot + read_scene`。
4. **标来源**：`LiveStatus.chain = true`，「内存转储」块打印 `来源 指针链 / 扫堆`。

收益：稳定态一拍十几个点读（和以前一样），但**再也没有「扫 5 GB 找状态」** —— 阶段切换 / 回合切换 / 对象重建都不触发重扫，没有 7~8 s 空窗；排期是**这一局的 List**，上一局的表不会再混进来（地址分段见 ADR-0056）。

## 4. 扫堆还剩在哪

- **首次进对局**：从 `mode_` 字符串 → `SceneGameData` → 往上爬一级找 `sd`（`find_battle_scene`，ADR-0045 那条路）；
- **换局 / 根对象没了**：再找一次；
- **准备阶段**：`scan_scope` 的「只有场景」分支也会把 `sd` 带回去，之后同样走链。
- **选服务端状态对象**（2026-12-02）：扫堆里的 `AutoChessBattleSceneStatus` 可能同时有好几份（上一局 / 上一阶段），现在先用 `sd` 的 `SceneStateData` 头（`state / round / forceEndTime`）对身份，对不上的不选 —— 这比「`forceEndTs` 最大」稳，上一局的旧对象一定对不上。读法就是本表 `+0x28` 那一行，不新增字段。

`sd` 仍不改成静态字段锚点（`AutoChessGameManager` 单例 / `AutoChessBattleServer.battleInfo@0xC8 → battleSceneData@0x30`）：dump 里这两条都在，缺的是「静态字段怎么定位」那一段 —— `Il2CppClass.static_fields` 偏移随 Unity 版本变，PC 上那个槽位未验。只读探针 `memrounds::probe_bc()`（`src-tauri/examples/bc_probe.rs` + `scripts/probe_bc.ps1`，最后一行输出 `VERDICT`）不参与正式链路，`start()` 不调用它。

## 5. 校验（链错了不许画）

`read_chain` 先验：`state ∈ 0..=9 ∪ 100..=104`、`round ∈ 0..=15`、每个玩家 `uid ∈ 1..=4` / `hp ∈ 0..=99` / `shopLv ∈ 0..=9`；`forceEndTime` 是 `long`，> 1e12 当毫秒折成秒。**任何一条不成立就返回 `None`** → 调用方退回扫堆那条路（`chain: false`），`来源` 标成「扫堆」。偏移读错了最多回到上一版的行为，不会把垃圾当状态画上去。

## 6. 实机验证

实机取证 2026-11-25（第 3~4 回合），帧内读数 vs 屏幕：

| 项 | 链上 | 屏幕 |
|---|---|---|
| 阶段 / 回合 | `state=5`（联防作战）· `round=4` | 回合 4、作战中 |
| 倒计时 | `forceEnd` → 剩 49 s | 0:45 |
| 场景 | `boss_6` / 隐藏 `boss_10` / `selfIndex=4` / 禁用盟约 10 条 | 一致 |
| 玩家 | 23 / 23 / 27 / 24 | 24 / 23 / 23 / 27（同一组数） |
| 漏怪 | 6 | 漏 6 |

「内存转储」里 `▌实机状态行` 结尾写 `来源 指针链`（地址 = `sd`）。

两处 dump 与当前客户端不符，按实机结论定：

1. **`SceneRoundEnemyData.roundEnemies` 只有当前回合**：第 4 回合时链上只有 R4 的 4 行。排期取「谁多要谁」——链上那份 vs `read_snapshot` 那批，行多者胜；整局 15 回合仍在扫堆那批里。
2. **`RunTimeScenePlayerData` 的字典布局与 dump 不同**：`dict_pairs` / `dict_entries` 读不出条目时链上 players 为空、记录里的血量是错的。链上没有玩家就退回服务端那份 `AutoChessBattleSceneStatus` 取 players / escaped，HP 立刻与画面对上。临时诊断命令 `dump_rt_players` 打印 4 个玩家对象 `0x10~0x50` 的原始字，校准字典 / 字段偏移时用它。

### 未定

- 排期的指针化：`AutoChessBattleRoundEnemyInfo` 的宿主（谁持有整局那 15 回合）还没找到。
- 自战计数仍走扫堆里 `SelfBattleRoundStatus` 那一路。

## 7. 排期行只画真敌人

`EnemyDatabase.AttributesData`（`attributes`）与 `AttributesData`（`char_attributes`）里的**字段名**会以字符串形式活在内存里（关卡 JSON 的 `attributes` 块 → 运行时键名对象），不是敌人 id：

| 名字 | 含义 | dump 位置 |
|---|---|---|
| `baseForceLevel` | 基础战力等级 | `AttributesData` `// 0x168`、`EnemyDatabase.AttributesData` `// 0x80` |
| `epDamageResistance` | 元素伤害抗性 | `// 0x17C` / `// 0x90` |

图鉴 1836 条 id 全都是 `enemy_*`，所以这类字段名被画成敌人时必然查不到四维，成为「战力 ?」的空卡。混进来的路径有两条，两条都只按偏移 / 地址取串、不验内容：① 指针链那份按 `item+0x18` 直接读串，读到什么画什么；② 扫堆那份的命中判据是「某个 8 字节槽 == 缓存里某个 `enemy_*` 字符串**地址**」—— 字符串地址跨扫复用（`Cache.strings`），上一局的行还留在堆里时地址校验照样过，而那些 `String` 槽会被新一局加载的关卡 JSON 重新分配到，同一地址换了内容。ADR-0053 的身份闸门只管「这一局的身份在不在」，不管每条行的内容。

修法：`is_enemy_key` —— 键必须是 `enemy_` + 字母数字下划线。两条读路径（`read_chain` / `read_snapshot`）解码后都拦一次，宁可这一条不画。回归对拍：`enemy_*` 5 个正例全放；`baseForceLevel` / `epDamageResistance` / `mode_x` / `band_1` / `enemy_`（空体）/ 含空格 / 含换行共 8 个反例全拦。

另修一处计数翻倍：当前回合有两份表（客户端留了一份正在改的副本），键指针分属两个堆区，前端按 key 累计只数会把 `×2` 画成 `×4`。`dedupe_rounds` 按 `(key, type, actionIndex)` 去重，重复时只数取大。诊断命令 `dump_round_rows` 逐条打两个来源的原始行（地址 / 类名 / 键指针 / 键文本 / type / action / count / round，并标出「非敌人键」）。

实测（`mode_multi_abyss` / `boss_17` 这一局）：扫堆 119 行**全部** `enemy_*`；15 回合 R1~R15 全在（R9/R12/R15 也在）；R6（准备阶段屏幕上）大剑组长 ×3 / 大剑手 ×3 / 刀兵 ×20，与 `dftman×5×4 = 20` + `demon×3` / `demon_2×3` 对得上；R5 去重前 12 行 → 6 行。
