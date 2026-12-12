# ADR-0048 自战漏怪（`SelfBattleRoundStatus`）：按形状初筛、按类名收口

> **决定**：「应出」从内存读（`AutoChessBattleSceneStatus.selfBattleInfo` 的 `instIdList`，读不到退链上 `SelfBattleData`），两条内存路都空时退回「排期 Σ + 悬赏档位表」区间。「已杀 / 已漏」没有来源：这一版客户端没有实例化 `SelfBattleRoundStatus`，读不到写「未读到」，不拿 0 冒充。

- 相关：ADR-0043（实机状态） · ADR-0047（对局记录，共用一遍扫堆） · ADR-0049（界面落点） · ADR-0054（`AutoChessBattleSceneData` 客户端副本）

## 1. 问题

ADR-0043 只接了联防漏怪（`helpBattleInfo.escapedEnemies`），自战那一场的漏怪数一直为空。按形状初筛不可行：`total 1..3000` + 三个 List 指针 + `killed/escaped` 自洽这套形状在指针数组里同样成立，把每个 8 字节当类指针试一遍得到 7,115,659 个候选，全是噪声。

## 2. 数据在哪

`dump.cs` 2.7.91：

```
AutoChessBattleStatusDataModel          （AutoChessDataCenter.AutoChessDataModelBase）
  battleStartTime@0x18 · battleNormalEndTime@0x20
  m_roundStatus@0x28
  selfBattleStatus@0x30   → AutoChessBattleStatusDataModel.SelfBattleRoundStatus
  helpBattleStatus@0x38   → HelpBattleRoundStatus
  bossBattleStatus@0x40   → BossBattleRoundStatus
```

`SelfBattleRoundStatus`（`IHotfixable, IRoundStatus`）的字段见 §6.1：`total@0x10 killed@0x30 escaped@0x34`，与 ADR-0043 一致 —— 问题在定位，不在字段。

## 3. 决策：形状初筛 + 类名收口

### 3.1 为什么不只扫指针数组

每个 8 字节都当类指针试，形状又宽（三个 List 指针 + 两个小整数），噪声 711 万，逐个解类名太慢。

### 3.2 三步

`record_objects_in` 在已有的那一遍扫堆里做（一次读 5 GB，同时挑两种对象）：

1. **初筛**（纯缓冲区内整数比较，不额外读内存）：
   `monitor@0x08 == 0` · `cls` 落在元数据邻域 · `enemyCntInTotal 0..=3000` ·
   `killed 0..=3000` · `escaped 0..=3000` · `total >= 1 || killed + escaped >= 1` ·
   **`killed + escaped <= max(total, 1)`** · 三个 List 指针各自「0 或合法指针」。
2. **按类指针分组**：每个类指针最多留 **8** 个候选（几百上千个同形状对象 → 每类几个样本）。
3. **类名收口**（`pick_self_battle`）：类名含 `SelfBattleRoundStatus`；再核一次「已杀 + 已漏 ≤ 应出」，
   多份取**应出最大**的那份（每局会留下上一局的旧对象）。

与 ADR-0047 挑 `RunTimeScenePlayerData` 同一套：**形状省读数、类名定身份**。

### 3.3 与记录板共用一遍扫堆

`record_objects_in` 同时返回「玩家运行时」与「自战回合状态」两组候选（`record_candidates` 合 4 个线程分片）。每多一遍就多读 5 GB，准备阶段还会每 10 s 重扫一次。

### 3.4 点读与上屏

- `Cache` 里存 `self_addr` / `self_class`，`cache_valid` 核类指针，换局重扫。
- 点读（500 ms）读 3 个 int 进这一拍的 `LiveStatus`：`self_total` / `self_killed` / `self_escaped`。
- 格式 `自战 8/12 · 漏 1`（应出 / 已杀，**只在真漏时**写漏几只），悬停「自战：应出 12 / 已杀 8 / 已漏 1」；与联防的 `漏 2 只` 分开 —— 两套计数。`.ls-self` 已随 ADR-0049 删除，三个数改由「内存转储」块打成一行 `自战 应出 / 已杀 / 已漏`。
- `selfTotal = 0` 整段不画（同「倒计时为 0 不画」）。

## 4. 为什么不读 `AutoChessBattleStatusDataModel`

它挂在 `AutoChessDataCenter` 的模型表里，那张表没有字符串锚点（`SceneGameData` 有 `mode_`、`StaticScenePlayerData` 有 `band_`），拿它得先按名字找 `AutoChessDataCenter`。`SelfBattleRoundStatus` 字段足够独特，形状 + 类名够用，不加跳板。

## 5. 代价与边界

### 5.1 实机取证于 2026-11-24（同一局 round 9–13，含 `state=4` 自战 / `state=5` 联防）

| 查法 | 结果 |
| --- | --- |
| 形状初筛 + 类名收口（现实现） | 候选 8.8k~10.5k（每类最多 8 个），**认不出** |
| ASCII 搜 `SelfBattleRoundStatus` → TypeInfo | **0 个**，堆里没有这个类名串 |
| 同法查 `HelpBattleRoundStatus` / `BossBattleRoundStatus` | **也是 0 个** |
| 同法查 `AutoChessBattleStatusDataModel` | TypeInfo 2 个 · “实例” 8 个（字段全是垃圾 → 类指针反推不可靠） |
| 同法查 `SelfBattleData` / `RunTimeScenePlayerData` | TypeInfo 1 个，按「首字 == 该 TypeInfo」扫实例是 0 |

- **「类名串 → TypeInfo → 扫首字」在这版不可靠**：`StaticScenePlayerData` 有 4 个实例，同法扫出 0 —— 名字反推的 TypeInfo 与对象里的类指针不是同一个（可能是 `Il2CppClass*` 的镜像 / 泛型实例化的另一份），不能拿它当「这个类没有实例」的证据。
- `SelfBattleRoundStatus` 这一族连类名串都不在堆里，这一版客户端很可能**不实例化它**；自战漏怪可能由 `AutoChessBattleStatusDataModel` 的字段直接持有，或只在战斗结算里有。

边界：

1. **按类名收口那条路径实机认不出对象**（§5.1 / §6）：读不到就什么都不显示，不能当作已接通。
2. **每类只留 8 个候选**：真身排在 8 个之后会漏；`killed + escaped <= max(total,1)` 已挡掉大部分噪声，调上限是 `record_objects_in` 里一处。
3. **自战计数由客户端算**：`enemyKilledCnt` / `enemyEscapedCnt` 按战斗事件累加，不是服务端每拍下发；断线重连从头算，HUD 跟着变，不补「猜出来的历史」。
4. **对联防回合无效**：联防那一场 `selfBattleStatus` 不更新。

## 6. `battleStatus` 链：这一版客户端没实例化 `SelfBattleRoundStatus`

### 6.1 类的成员（`TypeDefIndex 11720`，**嵌套类** `AutoChessBattleStatusDataModel.SelfBattleRoundStatus`）

```csharp
private int <enemyCntInTotal>k__BackingField;   // 0x10  应出
public List<int> enemyEscapedInstIds;           // 0x18  漏掉的实例
public List<int> enemyEscapedTokenInstIds;      // 0x20  漏掉的召唤物
public List<BattleEnemyKilledInfo> enemyKilledInfos; // 0x28
public int enemyKilledCnt;                      // 0x30  已杀
public int enemyEscapedCnt;                     // 0x34  已漏
// 派生：curEnemyCnt / enemyEscapedDisplay / lostHpDisplay / Reset()
```

`HelpBattleRoundStatus` / `BossBattleRoundStatus` 与它是**并列**的三份（不是阶段）：自战、联防、首领战各有一套计数。

### 6.2 宿主链实测

`AutoChessDataCenter.battleStatus` 在客户端上是 **+0xF0**（dump 写 0xE0，整段差 0x10；实机 +0xE0 是 `AutoChessDataLockModel`）。按**类名**认：`+0x18` / `+0x38` 是 `HelpBattleRoundStatus`、`+0x40` 是 `BossBattleRoundStatus`、`+0x48` 是 `List<int>`，而 **`+0x30`（dump 说的 `selfBattleStatus`）在备战 state 3 / 作战 state 4 / 联防 state 5 三张状态下都不是指针**。

### 6.3 协议侧能算出「应出」

`AutoChessBattleSceneStatus` 三个 info：`+0x50 selfBattleInfo`（结构见 §9.1）、`+0x58 helpBattleInfo → escapedEnemies@0x10`（HUD 读的就是它）+ `players@0x18`、`+0x60 bossBattleInfo`。

`Σ instIdList.Count` 就是「应出」，不依赖那个找不到的 status 对象。缺的只剩「已杀 / 已漏」—— 自战漏怪走 `ReqSelfBattleEnemyEscape(enemyInstId, isToken)` 上服务器，本地那份计数在 `SelfBattleRoundStatus.enemyEscapedCnt`。

## 7. 「应出」的口径：按排期算

```
自战应出 = Σ(本回合排期每行的 count) + 悬赏档可能的悬赏怪
```

- **排期 Σ**：`live.rounds[当前回合]` 每行 `count` 求和（`liveRounds.expectedOfRound`，与出怪卡片的 ×N 同源）。
- **悬赏**：只在 `BOUNTY_ROUNDS = [3, 4, 9, 11]`（`mapModel.ts`，依据 ADR-0037 §6d）。
- **没认出悬赏卡**：写 `+ 悬赏（本回合有悬赏档，具体未读到）`，**不写 0**。
- **已杀 / 已漏**：读不到写 `已杀/已漏 未读到`，不拿 0 冒充。

界面在「内存转储」块：

```
联防漏怪 0  自战 应出 12（排期 Σ 11 + 悬赏 1（已认出的卡））· 已杀 8 / 已漏 1
联防漏怪 0  自战 应出 11（排期 Σ 11）· 已杀/已漏 未读到
```

## 8. 悬赏档到底加几只

| 回合 | 悬赏怪 | 应出怎么写 |
|---|---|---|
| 3 | +1 | `应出 12（排期 Σ 11 + 悬赏 1）` |
| 4 | +1（R3 那张「接下来两场」的第二场） | 同上 |
| 9 | +1，是一只**小 boss** | `应出 12（排期 Σ 11 + 悬赏 1（小 boss））` |
| 11 | **+0 或 +1**（混合档，可能不来） | `应出 11~12（排期 Σ 11 + 悬赏 0~1（可能不来））` |
| 其它 | 0 | `应出 11（排期 Σ 11）` |

表在 `src/mapModel.ts::BOUNTY_EXTRA` / `bountyExtraOfRound`，属**玩法事实**（悬赏卡只在机变里由玩家选，客户端不告诉 HUD 选没选）。`expectedOfRound` 因此返回区间（`totalMin` / `totalMax`），只有 `min === max` 才显示成确定数 —— R11 那种「可能有」不能画成「一定有」或「一定没有」。加几只由档位决定，与具体哪张卡无关。

## 9. 悬赏 / 自战排期从内存读

悬赏信息内存可读且比档位表细，「应出」因此内存优先，档位表退化兜底。

### 9.1 三处来源（`AutoChessBattleSceneStatus`，实机 dump 逐字段核过）

```
+0x50 selfBattleInfo → AutoChessBattleSelfBattleInfo.enemyInfos@0x10
        List<AutoChessSelfBattleEnemyInfo>： enemyId@0x10 / actionIndex@0x18 / instIdList@0x20 (List<int>)
        → 这一回合自己这边**要出的全部怪**（服务器已把「排期 + 悬赏」合并好）
        → 应出 = Σ instIdList.Count
+0x40 preparationStatus → AutoChessBattlePreparationStatus.effectEnemies@0x60
        List<AutoChessBattleEffectEnemyInfo>： effectInstId@0x10 / enemyId@0x18 / count@0x20
        → 其中**因悬赏额外加的**那几只（R9 的小 boss、R11 加不加都在这里）
+0x38 specialPreparation → AutoChessBattleSpPreparationInfo
        options@0x10 List<AutoChessBattleSpPrepareSlot>{unitId@0x10, slotId@0x18, price@0x1C}
        playersQueue@0x18 List<AutoChessBattleSpPreparePlayer>{uidIndex@0x10, choice@0x14}
        spId@0x20 / finTs@0x28 / currQueueIndex@0x30
        → 机变（选卡）现场：候选、价格、谁选了哪张、截止时刻
+0x68 specialEffects → List<AutoChessBattleSpecialEffect>{effectInstId@0x10, effectId@0x18, affectedUidIndex@0x20}
        → 已生效的悬赏效果 id（`enemyInitial_1` 这种，对应 autochess_bounties.json 的 key）
```

链上还有一份客户端副本（`AutoChessBattleSceneData`，ADR-0054）：

```
sd+0x48 SelfBattleData  → data@0x18 → enemyInfos@0x10: List<SelfEnemyInfo>
        每条 enemyId@0x10 / actionIndex@0x18 / instId@0x1C —— **一只一条**（没有 instIdList）
        → 按 (enemyId, action) 合并只数，等于服务端那份的和
sd+0x38 PrepareStateData → 只有 shopData + selfChoose，**不存 effectEnemies**
sd+0x40 SpPrepareStateData → NChooseOneStateData{choiceId@0x10, options@0x18, playerQueue@0x20, stateEndTime@0x28, currQueueIndex@0x30}
```

### 9.2 决策

| 口径 | 数据 | 什么时候用 |
|---|---|---|
| **内存优先** | `status.selfBattleInfo.enemyInfos`（带 `instIdList`，逐只数） | 读到就用，**应出是确定的数** |
| 退化 ① | 链上 `sd+0x48 SelfBattleData.enemyInfos` | 服务端那份还没到 / 这一拍没读到 |
| 退化 ② | 排期 Σ + `BOUNTY_EXTRA` 档位表（区间） | 两条内存路都空（准备阶段早期 / 上一局残留） |

Rust 侧 `LiveBounty`（`Snapshot.bounty`）：

```rust
enemies: Vec<LiveBountyEnemy>   // 本回合排期（enemyId / action / count）
total: i32                      // Σ count = 应出（0 = 还没读到，不是「0 只」）
extra: Vec<LiveBountyEnemy>     // 因悬赏额外加的（effectEnemies）
extraTotal: i32
effects: Vec<String>            // 已生效的悬赏效果 id
sp: Option<LiveSpPrep>          // 机变现场（spId / options / curr / finTs）
src: String                     // "status" | "chain" | ""
```

**「读不到」与「0 只」必须分开**：`read_bounty` 两条路都空时返回 `None`（前端退回档位表），不是 `total: 0`；`expectedOfRound` 只在 `bounty.total > 0` 时采信内存。`instIdList` 读不出来时跳过那一条。

### 9.3 前端

`liveRounds.expectedOfRound` 返回 `{ schedule, memTotal, bountyMin, bountyMax, totalMin, totalMax, src }`：

- `src === "memory"`：`totalMin === totalMax === memTotal`，转储写 `应出 5（本回合内存排期 5）`；
- `src === "table"`：按 §8 的区间写法 `应出 11~12（排期 Σ 11 + 悬赏 0~1（可能不来））`。

「内存转储」有独立一段 `▌本回合悬赏 / 自战排期`（地址 / 来源 / 应出 / 悬赏额外 / 本回合排期 / 因悬赏额外加的 / 已生效悬赏效果 / 机变候选）。读不到写 `——（没读到：selfBattleInfo 与链上 SelfBattleData 都空）`，**不写 0**。

### 9.4 还没接上的

「已杀 / 已漏」仍读不到（§6）。「应出」确定了，缺的是分母之外那两个计数。

## 10. 验证

``pnpm verify`**：

- Rust 侧：`record_objects_in` / `pick_self_battle` / 三个字段偏移 / 「已杀 + 已漏 ≤ 应出」/ 与记录板共用一遍扫堆 / `Cache` 存地址与类指针 + `cache_valid` 校验 / `selfBattleInfo@0x50`、`instIdList`、`sd+0x48`、`effectEnemies@0x60`、`specialPreparation@0x38`、`s.bounty = bounty` 全在；
- 点读：`st.self_total / st.self_escaped` 来自 `read_self`（不是每拍新建）；
- `statusViewOf` 三个用例（有自战有漏 / 无自战 / 有自战无漏）；
- 应出按排期算 + 悬赏档；`expectedOfRound` 空表 / 越界回合；`bounty` 缺失 / `total === 0` 退回档位表（区间）。

`cargo check` / `npx vue-tsc --noEmit` 全绿。

## 11. 未定

- `specialEffects[].effectId` 是否等于 `autochess_bounties.json` 的 `key`、`effectEnemies[].enemyId` 是否就是卡上的 `enemyId`：未定；可在一次 R3 之后用 `node scripts/dev_live_check.mjs`（第 ⑦ 段）核对。
- 「已杀 / 已漏」的来源未定（§6 那一格还没找到）。
- 另一条候选路径（未采用）：从 UI 侧反查 —— 自战 HUD 上那个「漏 N」由 `AutoChessBattleUIHUDInfoPanel` 一族的 `Text` 组件显示，沿 View → ViewModel → Model 反查；也可从 `AutoChessBattleDataModel` 或场景对象往下摸。

## 12. 回合结算的来源普查（`[settle]` 探针）

`337 SelfBattleEnemyEscapeUp` / `369 HelpBattleEnemyEscapeUp` 都是**上报事件**，不是「漏怪全集」：

- `369`（联防里没清掉、最后扣到某人头上）⊆ `337`（本机自战上报）；
- `337` ⊆ **实际漏怪** —— 没走联防、漏怪直接扣血的那些回合可能一条事件都没有（一局实机：`337` 合计 16，血量掉了 21）。

所以「每人漏了几只」不能只靠抓包。`poll` 每拍调 `dump_settle_probe`（`src-tauri/src/memrounds.rs`），**内容一变就写一行 `[settle]`** 到 `app.log`，摊的是：

| 标签 | 路径 | 口径 |
|---|---|---|
| `mods` | `sd+0x10..0x68` | 每个 module 与它的 `data` 的类名（结算模块偏移变了也能按类名找回） |
| `settle` | `sd+0x60` → `AutoChessBattleSceneSettleData` | 客户端结算模块 |
| `self` | `sd+0x48` → `SelfBattleData` | 本人这一战 |
| `help` | `sd+0x50` → `HelpBattleData` | 已确认的联防漏怪（`escapedEnemyInfos@0x18`） |
| `boss` | `sd+0x58` → `BossBattleData` | 首领战 |
| `status` | 服务端状态对象 `0x60..0x88` | `settleBattleResult` / `AutoChessBattleSettleInfo` |

每个槽印「类名 / 表长」，表里前 3 条印前 4 个 int 与元素身上的 id 字符串（`#enemy_xxx`）；第一条再多摊一层槽 —— 「表里有表」（`{玩家: 漏怪表}`）摊到第二层才看得见。判读口径：谁的条目在回合结束那两秒里长出来、条目带不带 `#enemy_xxx` 与 `uidIndex`。

## 13. 自战漏**明细**：`337` 正文 + 应出映射反查（2026-12-01）

用户 2026-12-01：「我想要的数据还是没有，自战漏只有数量，没有明细，还不如之前。」

**决定**：`337` 的正文不丢。采集端已经把每条漏怪帧的正文写进 `netsniff/leaks.jsonl`；Rust 读它，
把正文里的 `enemyInstId` 用**同一回合的「应出」映射**反查成敌人 id，逐只记进记录本。

### 13.1 正文格式

正文就是 **`[u32 BE enemyInstId][u8 isToken]`**（2026-12-01 用召唤物样本钉死）：

| 样本 | 解出 |
|---|---|
| `0000018b00` | inst=395，普通 |
| `0000012000` | inst=288，普通 |
| `000000fd00` | inst=253，普通 |
| `000a010101` | inst=**655617**，召唤物（最后字节 1） |
| `000a020101` | inst=**655873**，召唤物 |
| `0014010101` | inst=**1310977**，召唤物（2026-12-01 那局 R8 的四只：1310977/1311233/1311489/1311745） |

**召唤物的实例号是 32 位编码**（`召唤者 inst << 16 | 序号 << 8 | 1`）：召唤者 inst=10 → 655617，
inst=20 → 1310977。所以**没有「65536 以上」这种上限**，唯一非法的是 `<= 0`。

这里踩过两个坑（都让「名字反查不到」）：
1. 以前先按 `u16@2` 试，把编码截成低 16 位（257/513/769/1025）——数量算进去了，名字查不到；
2. `pick_self_inst` 又给实例号加了 `<= 1e6` 的「合理上限」，于是 1310977 被判成非法、又退到截断值。

**截断值的真正危害**是跨回合撞车：R4 的 inst=257 与 R8 的 inst=257 是两个不同的截断结果，
所以 2026-12-01 那局 R8 的自战漏被安上了 R4 的「深溟潮涌者」。现在 `u32@0` 排第一、上限只剩 `> 0`。

### 13.2 反查映射

`read_bounty` 读 `selfBattleInfo` 时顺手把 `instIdList` 的每个 inst 记成 `instId → enemyId`
（`LiveBounty.inst_enemy`，只留在 Rust、不上屏）；链上 `SelfBattleData` 的
`SelfEnemyInfo.instId@0x1C` 补同一份 —— **4 位玩家的 inst 全收**（实例号整场唯一，谁漏的都一样要反查）。

**两份是合并，不是「服务端没有才读链上」**（2026-12-02 R4 实机）：服务端的 `selfBattleInfo` 会
**晚一拍** —— R4 那拍读到的还是 R3 的 36 条（inst 205–240），而链上 `SelfBattleData` 已经是本回合的
（R4 首条 inst=273 / 共 9 条）。只信服务端时，R4 漏的 inst 285–287 在映射里查不到，界面上就是
「（未识别敌人）」。现在每拍都把链上的 `inst → enemyId` 并进 `inst_enemy`（同号以链上为准），
再拿合并后的表反查。

**链上那份不是 `List`，是每人的 `ListDict`**（2026-12-01 06:04 那局 `[selfdict]` 实机摊开修正）：

```text
R1 state=3 +0x10 n=0                      ← 备战期空
R1 state=4 +0x10 n=4 raw[4,0,-1866649072,3] [1,0,…] [2,0,…] [3,0,…]
R8 state=5 +0x10 n=4 raw[…]  +0x50 n=4 raw[4,0,771396160,3] [1,0,…] [2,0,…] [3,0,…]
```

`SelfBattleData.enemyInfos@0x10` 实际是 **`ListDict<int uid, …>`**（4 条、键 = 玩家序号 4/1/2/3）：
`List<KeyValuePair<int, …>>` 的形状 —— `_items@0x10` / `_size@0x18`，数组数据在 `+0x20`，
**每条 16 字节**（`int key@0`、对齐填充、`i64 value@8`）。以前按 `List<SelfEnemyInfo>` 的 8 字节步长读，
读出来是「键 + 指针」交错的垃圾，于是「应出」一直是 `n=0`、自战漏全无名字。

现在 `list_dict_pairs` 按 16 字节取键值，`self_enemy_lists_of` 对值本身和它 `+0x10..+0x30` 几格
都试一遍（值可能是 `List<SelfEnemyInfo>`，也可能挂一层壳），**哪一格读得出 `SelfEnemyInfo` 用哪一格**；
元素排布也两手准备：引用类型（元素是指向对象的指针，`self_enemy_infos_of`）与值类型内联
（16 字节一项，`self_enemy_structs_of`）。`+0x10` 空时再试 `+0x50`（同形状的另一张表），
最后才退老的 `List` 读法。「应出」只算自己那条，映射 4 人全收。

**第二层：`SelfEnemyInfo` 的字段排布定下来了**（2026-12-01 21:28 那局 `[selfdict]` 摊开）：

```text
项=SelfEnemyInfo +0x10=0x4c0[i32=1216] +0x18=String「enemy_1223_dmech_2」 +0x20=0x0 …
```

→ **`instId@0x10`、`actionIndex@0x14`、`enemyId@0x18`**，和 `dump.cs` 那份
`enemyId@0x10 / actionIndex@0x18 / instId@0x1C` **整组都不一样**（这一版字段重排了）。
所以排布是**整组一起试**的（`SELF_ENEMY_LAYOUTS`：本版 / dump.cs 版 / 整体后移 8 字节），
用前 8 项探测、按整组读，**不能只挪 `enemyId` 的偏移** —— 那样 `inst` 仍按「紧跟 +8/+12」读会读到 0，
映射一直是空（这正是 2026-12-01 19:41 那局「元素都认出来了却一只都反查不到」的原因）。

另：`+0x50` 那张表也是 `ListDict<int uid, ?>`，值类名是 **`RunTimeScenePlayerData`**
（= 每人的现场数据，含生命/金币那类字段），和「应出」无关，别混用。

**性能护栏（2026-12-01 20:0x 那局卡在 R3 的教训）**：这条路的解析是每拍都跑的，一次整表解析
就是几百次点读。当时 `[selfdict]` 诊断也每拍跑一遍整表、候选又逐个试、「每项试 3 种偏移」——
叠加起来一拍要几十秒，界面直接卡在 R3 不动（日志里两拍之间隔了几百秒）。现在：

- `self_enemy_infos_of`：**先用前 8 项探出偏移**，再按那个偏移整表读一遍（不再每项试三种）；
- `self_enemy_lists_of`：把「哪一格读得出 `SelfEnemyInfo`」缓存下来（`chain_pick_cache`），
  之后每拍直接走那一格；
- `bounty_enemies_of_chain`：按「表指针 + 每条 value 指针 + 长度」做签名（`chain_sig`，约 30 次点读），
  签名没变就复用上一拍结果（`chain_parse_cache`）；
- `[selfdict]` 诊断只读「两张表的指针/长度 + 第一条 value 的头 + 第一项 `SelfEnemyInfo` 的字段槽」；
- 加一行 `[perf] 悬赏/应出 解析 N ms`：单拍超过 300 ms 就写日志（5 s 去重），下次拖慢一眼看见。

`RecBook` 记 `self_escapes: 回合 → (inst → RecSelfEscape)`：抓包一条 `337` 记一只，
**同一 inst 只记一次**；正文解不出 inst 时用 `-ms` 当键（数量不能丢，只是没有敌人 id）。
映射晚一拍到也不怕：每拍 `resolve_self_escapes` 把还没反查出来的那几只补上。

名字按可信度三档（`resolve_self_escapes`）：
1. **本回合应出** `instIdList`（`selfBattleInfo`，服务端算好的那份）；
2. **联防流水里同一回合、同一实例**的 `enemyId`（最精确）；
3. **联防流水攒的整场反查表** `RecBook.inst_enemy_seen`（`(inst, 召唤标记) → enemyId`）——
   实例号整场唯一（32 位编码里带召唤者 inst），所以别的回合读到的同一条也算数；
   同一 `(inst, 召唤标记)` 在不同回合对上**不同**敌人时进 `inst_enemy_bad`，之后一律不用。

第 3 档就是 R6 那种情况能出名字、R8 那种情况只能靠它兜的道理。回归对拍：
`自战漏名字可跨回合但对不上就不用`。

**反查不到时也要能定位**：每回合写两行 ——
`[leaks] R7 自战漏 N 只没反查到敌人（应出映射 n=… 样本=…）`（映射为空时再摊
`[bounty] R7 selfBattleInfo 没认出来 … +0x50=… | chain d=…`），以及
`[esc] R7 流水 status=… 链上=… hbi@0x58=0x…（类名）`。

**为什么要 `[esc]` 这一行**（2026-12-01 那局实测）：R6 自己漏的那只（`inst=386`）靠流水条目的
`enemyInstId + enemyId` 反查出了名字；而 **R8 整回合 4 位玩家一条流水都没有**
（R2 4 / R3 5 / R4 4 / R5 9 / R6 7 / R7 15 / **R8 0** / R9 26 / R10 30 / R11 31 / R12 21 / R13 14 /
R14 0 / R15 0），所以那一回合的自战漏全成了「未识别」。**这不是「映射建不起来」，是那一段流水
根本没读到** —— `[esc]` 行直接给出「`status+0x58` 是空、还是链上那份没认出来」，下一局据此改。

### 13.2.1 漏怪里的召唤物（客户端 `escapedEnemyInfos` 的无名字条目）

客户端那份漏怪流水里，**召唤物条目没有敌人名字串**：`0x18` 不是 `enemy_*`（`[settle]` 摊出来是
`[655617, 0, 0x6AA1A000, 0]`），归属也认不出（`uidIndex` 不在 1..=4）。以前的解析 `read_str`
失败就 `continue`，于是**召唤物整条被丢掉**（用户 2026-12-01：「漏怪中的召唤物没有统计」）。

现在：没有名字也收（`token=true`、`enemy` 空串）；归属未知（`owner=0`）的条目，用实例 id 到
`RecBook.self_escape_insts`（本局 `337` 漏掉的实例全集）里查 —— 查到就是自己漏的、补归属；
查不到宁可丢（不瞎安给某个人）。前端把这种行画成「召唤物（未识别）」，照常计数。

### 13.3 界面

自己那张卡的「自战漏」段从「`R5 8 只`」变成**逐只一行**（头像 + 敌人名 + 召唤标记），
与下面的「漏怪」同一套行样式；明细比数量少时补一行「另有 N 只（未识别）」
（正文没解出来 / 应出那份没读到）—— **不拿数量冒充明细，也不拿明细冒充数量**。

**同回合、同一种敌人合并成一行**（用户 2026-12-01：「同回合相同名称的敌人合并一下，简洁一点」）：
键 = `(回合, 敌人 id, 召唤标记)`，画成「`R8` 大君之赐 `×4` 召唤」。召唤标记参与分组是因为界面上它带
「召唤」标签，普通怪和召唤物分开写不误读；**行序保持首次出现顺序**（数量变了也不重排，看着不跳）。

合并只作用于**明细行**：卡片上的「漏 N 只」仍按合并前的条数，`另有 N 只（未识别）`用
**合并后的明细总数**去减 —— 否则合并会把它算少。实现是前端视图层的
`groupEscapes`（`hudRecords.ts`），落盘记录不动。

### 13.4 边界

`337` 是**本机上报事件**，不是「实际漏怪全集」（§12：一局实机 `337` 合计 16、血量掉了 21），
所以自战漏明细**可能比游戏里少**；它是目前唯一带「哪一只」的自战来源，缺的那些只有数量。
`369`（联防没清掉）目前只当诊断信号，不进这一份。

### 13.5 验证

`cargo test --lib`：`自战漏怪正文解出实例_id`（5 字节样本、召唤标记、32 位召唤物实例号、坏正文）、
`自战漏怪一条一只并且能补敌人_id`（去重 + 晚到映射补齐）、
`自战漏名字可跨回合但对不上就不用`（整场反查表 + 冲突保险）、`每回合生命首末记掉血`；
`pnpm verify` 钉住 `parse_337` / `pick_self_inst` / `resolve_self_escapes` / `inst_enemy` /
前端逐只渲染这几条。
