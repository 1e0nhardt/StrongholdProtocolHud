# ADR-0057 悬赏块接内存——「本回合」那几只 + 「可选」那几张，分两段说

> **决定**：悬赏块两段来源不同、不能合并。①「本回合」读内存 `preparationStatus.effectEnemies`，是这一回合**因悬赏额外加来的怪**，跟着服务端说的回合走；②「可选」是机变那一屏摆出来给人挑的 6 张，来自抓包 `302.specialPreparation`（ADR-0061）。两段各有时效窗口：过了选择回合收选项，过了最后一场清状态（§2b）。三种「空」分开说，四维按各自那一回合的加成算。

## 1. 现象

悬赏组件没在当回合出现 —— 两头都没接：

- 悬赏块原来只有一个数据入口：机变「悬赏决策」那一屏的 6 张候选（`HudRun.bountyKeys`，现由抓包 `302` 下发）。模板门控是 `showsHere('bounty') && (bountyOffer.length || PANE_ID)`，没有候选就 `v-if` 掉。
- 内存那条路（`live.bounty`）只喂了调试块 `hudDebug.bountyLines()` 与「应出」`expectedOfRound()`，悬赏块一次都没读它。
- 内存里**确实有**「这一回合因悬赏额外加来的怪」：实机看守记录（`.data/live/bounty-watch-183748/timeline.txt`）里 R9 备战 `额外1`、R11 备战 `额外1`。

所以实机打着打着，悬赏块要么整块不出现（停靠态），要么只剩一行空态。要的是**这一回合会来哪只悬赏怪**，那正是 `preparationStatus.effectEnemies`。

## 2. 两段是两件事，不能合成一块

| 段 | 来源 | 说的事 | 跟着谁走 |
| --- | --- | --- | --- |
| ① **本回合** | 内存 `preparationStatus.effectEnemies`（服务端每拍下发） | 这一回合**因悬赏额外加来的怪**（R9 的小 boss、R11 加不加、只数） | **服务端说的回合**（`live.status.round`） |
| ② **可选** | 抓包 `302.specialPreparation`（ADR-0061） | 机变「悬赏决策」那一屏**摆出来给人挑的 6 张** | **选择阶段**：`2 特训备战` 翻到 `3 备战` 就收，最晚不超过选择回合（ADR-0087） |

两段中间有一行 9.5px 小字隔开（`.bounty-group`）。① 的卡片右下角只在 `count > 1` 时挂一枚 `×N`，描一圈暖金 `.bounty-card.now` 与「候选」分开。

**四维（生命 / 攻击 / 防御 / 法抗）按各自那一回合的加成算**：候选卡用记录板选中的回合，① 用**内存说的回合**（`bountyRoundNow`）—— 把记录板翻到别的回合看成员时，那几只的四维不跟着翻（`scaleAtRound(round)`，`roundScale = scaleAtRound(run.round)`）。

### 2b. 两段都有时效窗口（用户 2026-11-29）

> 「过了悬赏选择回合，自动隐藏悬赏选项；过了悬赏怪出的回合，清空其状态。」

`bountyWin = { sel: 抓包的 round, last: bountyLastRound(sel) }`（`sph-kit/mapModel`）：

| 档 | 选择回合 `sel` | 怪打到 `last` | 依据 |
| --- | --- | --- | --- |
| R3 | 3 | **4** | 载荷 `round = 2`（「接下来两场」，R3 / R4 各 +1） |
| R9 | 9 | 9 | boss 档，一场 |
| R11 | 11 | 11 | 混合档，一场 |

- `now > sel` → **选项整组收**（`bountyOfferOpen`）：那一屏已经选不了了，6 张卡 + 「不是悬赏」提示 + 空态都不再画。
- **阶段翻过选卡屏也收**（用户 2026-12-05，ADR-0087）：`state` 从 `2 特训备战`（或重开 `103`）走到 `3 备战` 起，候选立刻收起，不等回合翻页 —— 读不到阶段 / 内存回合与 `302.round` 对不上时退回只按回合判。
- `now > last` → **这一档收尾**（`bountyStateOpen`）：选卡记录、额外怪一起收，停靠态整块消失；`HudRun.bountyKeys` 同时清空（只藏不删的话，配置里那 6 个键下次打开 HUD 又会被读出来）。
- 当前回合用**内存**（`bountyRoundNow`），不是记录板选中的回合。
- **读不到当前回合（`now = 0`）时不能当「没回合就不判」**：`bounty.json` 结算后还会留一阵（采集端要等 45 s 静默才删，RST 重连时甚至不删），窗口会重新打开、把上一档的 6 张卡填回来 —— 2026-11-29 17:12 实机：比赛里 R12 已经清掉、落盘 `bountyKeys` 是空的，两分钟后 `config.json` 里又出现 R11 那 6 个键。这时改用**选择屏自己的时限**兜底：`finTs`（`302` 给的选择截止）+ 30 s 余量以内照常显示（没提权 / 没内存也能在选卡那一屏看到候选），过了就一律收起。
- 回填候选也要卡 `bountyOfferOpen`：`bounty.json` 是「本局最后一次 302」，R5 之后它还是 R3 那一档；每拍照着它回填会和「收尾清空」互相刷。
- 当前回合又是机变回合、但新一档 302 还没到（R9 / R11 开场那几秒）→ 不复用上一档的窗口，块头写「候选未到」。

### 2c. 「已选」那张卡挂到这一档结束（用户 2026-11-29）

> 「自己选择的悬赏怪的卡片需要持续到悬赏怪出现的回合结束时。例如 R3 的悬赏，选择后，其信息卡需要显示在 ui 上到 R4 结束。」

- `bountyMine`：抓包 `playersQueue` 里**自己那一票**（`uidIndex` 对 `recSelf`）→ `slots` 取 `unitId` → 载荷查表；抓不到再退回内存 `sp.picks`。
- 只在「候选组已收、这一档还没收尾」这段画（`3 备战` 那一拍起，最晚到 R4 结束）：选卡屏已经关了，你选的这只**还会再来**（R3 的档 R4 还有一场），卡面（头像 + 名字 + 四维）得还在。R9 / R11 是单场档，选择回合里候选组本来就画着，不重复。
- 选择回合内候选格还在时，自己选的那张描一圈暗金（`.bounty-card.mine`）—— 六张里认得出哪张是自己的。
- **不依赖内存**：① 那条 `effectEnemies` 在 R4 经常整份读不到（2026-11-29 那局 R4 就是 `悬赏额外=-1`），所以这张卡走抓包 + 载荷。
- 本回合额外怪里已经有同一只时不重复画（`bountyMineShow` 按 `enemyId` 去重）。
- 过了 `last` 与候选组一起收；下一次选择（R9 / R11 的新 302）换成新的一票。

## 3. 三种「空」必须分得开

块头那行小字（`bountyHead`）只说读到的那一句：

| 读到的情况 | 块头 |
| --- | --- |
| 读不到当前回合、选择屏还在时限内 | `选卡中 · 悬赏档` |
| 读不到当前回合、选择屏也过了（结算后 / 大厅） | `未进对局 · 悬赏档` |
| 这一档收尾了（`now > last`，且当前回合不是机变回合） | `R{n} · 悬赏档已过` |
| 选择回合过了、这一档还在打（R4） | `R{n} · 悬赏档进行中` |
| 选卡阶段已过（`3 备战` 起），候选已收、又没有内存额外怪 | `R{n} · 悬赏档` |
| 当前回合是机变回合、但新一档 302 还没到（R9 / R11 开场） | `R{n} · 悬赏档，候选未到` |
| 没有 `live.bounty`，也没有抓包 | `R{n} · 悬赏未读到` |
| 没有 `live.bounty`，抓包给了 6 项 | `R{n} · 抓包候选 {N} 张` |
| 没有 `live.bounty`，抓包 6 项都不是悬赏（R11 装备 / 策略档） | `R{n} · 本档不是悬赏（{kind}）` |
| `extraTotal > 0` | `R{n} · 悬赏 +{N} 只` |
| 不在悬赏档（R3/4/9/11 之外） | `R{n} · 不在悬赏档` |
| 悬赏档 + `extraKnown` + 空 | `R{n} · 悬赏档，本回合没有额外怪` |
| 悬赏档 + `!extraKnown` | `R{n} · 悬赏档，额外怪没读到` |

为了让「表在、是空的」和「没读到」真的分得开，Rust 侧返回 `Option`：

- `bounty_extra_of_status(...) -> Option<Vec<LiveBountyEnemy>>`：`None` = 备战对象不在 / `+0x60` 那格不是表 / 表头对不上；`Some(空)` = 表在、就是空的；
- 表头校验：`+0x60` 指向的对象类名要是 ``List`1``、`_size` 在 `0..=64`、`size > 0` 时 `_items` 非空；**`size > 0` 却一条都解析不出来 = 字段排布不对 → 也算没读到**；
- `LiveBounty.extra_known: bool` 是唯一标记；`read_bounty` 只在 `Some` 时置 true，「读到了但空」也返回 `Some(LiveBounty)`。

## 4. 界面口径

- 停靠态**不再因为「没候选」整块消失**：在悬赏档 / 内存有额外怪 / 有候选卡 / 抓包说本档不是悬赏，块就画；都没有才整块不画（记录板不占位）。
- 时效（§2b）：选卡阶段一过（`3 备战` 起）**选项组**（候选卡 / 「不是悬赏」/ 空态）整组不画；过了最后一场，选卡记录与额外怪也不画，停靠态整块消失。浮窗态仍留一行块头（「悬赏档已过 / 候选未到」），窗口不空。
- 浮窗态（`hud-bounty`）始终给空态：本回合那行 + 「还没收到悬赏候选」。
- 台账里这一块从「悬赏候选」改名 **「悬赏」**（`hudLayout.HUD_COMPONENTS`，id 仍是 `bounty`，窗口仍是 `hud-bounty`，配置键不变 → 老配置不用迁）。
- 从 ① 的卡片点开也认作悬赏怪（`detailIsBounty` 两处都看）：飞行那只的入场路线仍走宿主动作那条线（ADR-0037 §6d）。

## 5. 不做 / 边界

- **不把 `specialEffects` 的 `aceffect_enemy_*` 当悬赏**：那一份是**敌方全局增益**（本季随回合从 8 条长到 15 条，`aceffect_enemy_7` = 攻坚装备XIV 这类），不是「因悬赏加的怪」；放进悬赏块就是假装。
- **候选卡的 6 个选项在内存里读不出**：`specialPreparation.options` 一直是空壳（R3/R4 读到 `null`，R9/R11 有对象但 `options` 没内容），所以候选只从抓包取（ADR-0061）；§11 的选卡队列是另一格（`playersQueue` / `playerQueue`），不受这条影响。
- **从 `effectEnemies` 反推「谁因悬赏多了什么怪」只覆盖真加怪的悬赏**：加钱 / 加装备类看不出来，直接答案走 §11。
- **「应出」还是档位区间**：本季 `selfBattleInfo` 一直读到空（`total = 0`），`expectedOfRound` 继续退回「排期 Σ + `BOUNTY_EXTRA` 区间」；等哪一局真的读到 `enemyInfos` 再切 `src = memory`。
- `matches/` 里那对历史重复盘不属于本 ADR（见 ADR-0050 §8）。

## 6. 验证

- `pnpm verify`（接线段重写「不许整块消失 / 三种空怎么说 / 四维按哪一回合」；Rust 侧 `Option` + 表头校验 + `extra_known`）。
- 时效窗口（§2b）：把 `bountyRoundNow` 拨到 R3 → R4 → R5 三档，看候选组在 R4 收起、选卡记录与额外怪在 R5 收起、`HudRun.bountyKeys` 同时清空；R5 之后每一拍都不会被 `bounty.json` 回填回来（回填也卡 `bountyOfferOpen`）。
- 浏览器预览三页（`scripts/verify_web_preview.mjs` 之外人工看图，见 `.data/live/prev-bounty-*.png`）：`?window=hud-bounty`（R9 + 本回合 扎罗 ×1 + 6 张候选）、`&demo=bounty-empty`（「本回合没有额外怪」+ 空态两条）、`?window=hud&demo=bounty`（记录板里的整块）。
- 演示数据给了 `live.bounty`（`browserPreview.ts`）：敌人 id 是真的（R9 第一张卡 `enemyeffect_b_16` →「扎罗」），并且 `battleSig` 与演示排期对上 —— 否则「换一局」那次 watch 会把这 6 张候选清掉。

## 8. 悬赏候选的来源：抓包，不再抓帧识别

早期这一屏靠 OCR：机变阶段 `AutoChessGameStateType.SP_PREPARE = 2`（五局探测日志里只出现在 r3 / r9 / r11，每次约 23 s）自动抓一帧认 6 张卡；现已由抓包 `302.specialPreparation` 取代（ADR-0061）。

`SP_PREPARE = 2` 仍是内存侧的时点依据：那几拍是「谁选了哪张」唯一干净的窗口（§10、§11）。R11 那种三选一式混合档（可能是悬赏怪、装备补给 / 机密商店、战术决策）按 `spId` 前缀区分：`allybuff` / `hardbuff` 开头就是装备 / 策略奖励，不是悬赏。

## 10. 悬赏归属的两拍确认

`preparationStatus@0x40` 是 `List<AutoChessBattlePreparationStatus>`（每人一条，挑 `uidIndex == selfIndex` 那条）；`effectEnemies@0x60` 每条 `{effectInstId@0x10, enemyId@0x18, count@0x20}`。`+0x38` 是 `specialPreparation`（R3 读到 `null`、R9/R11 读到 `AutoChessBattleSpPreparationInfo`）；`+0x68` 是 `specialEffects`（R9/R11 有 4 条、R3 是空表）。四个悬赏档的**备战第一拍**（`state=2`）每人那条 `effectEnemies@0x60` 全是 `size=0`，选完之后（`state=3`）才变非空（日志 `归属=4人`）—— 「谁选了哪张」只能在**选完之后**读。

1. **两拍确认**（`bounty_settled`）：同一份归属读数要**连续两拍一样**才认。`preparationStatus` 换对象那一两拍会读到上一份残留，抖一拍就等于把归属记到别的卡上。空读数（没读到 / 确实为空）直接放行，清空不延迟。
2. **撞车卡名**：`autochess_bounties.json` 里有 **16 个 `enemyId` 挂了两三张卡**（例如 `enemy_1041_lazerd_2` = 「悬赏·飞行I」/「法术大师A2·悬赏」/「法术大师A2·多轮战术特训」），内存只给敌人 id，分不出是哪一张。`enemyId → title` 的 Map 取第一张等于替用户瞎猜，现在把这几张**全写上**（`A / B`），悬停再补一句「这只怪挂了好几张卡，内存只能给敌人 id」。
3. **原始字段转储两段**：`bounty_raw_dump` 在 `state=2` 与 `state=3` 各摊一次（status 的 `0x38~0x80`、prep 条目的 `0x18~0x70`），并逐条摊 `effectEnemies` 的三个字段（`+0x10` action / `+0x18` 敌人 id / `+0x20` 只数）——「谁选了哪张卡」只有这一格有。

### 验证

- 实机：`悬赏原始字段（status 0x447837C60 · R9）` 与 `（… · R11）` 两段都能看到 ``+0x40 = List`1 size=4``，条目 4 条（`uid=1..4`）；`state=3` 之后日志变 `悬赏额外=1 归属=4人`。
- ``pnpm verify`**：新增「两拍确认」「转储两段 + 逐条 effectEnemies」两条。

## 11. 「谁选了第几张」的直接答案

机变阶段的**选卡队列**就是直接答案。`PlayerChoice` / `AutoChessBattleSpPreparePlayer` 都是两格：`uidIndex@0x10`、`choice@0x14`（`choice` = 候选列表下标）。两路来源：

| 来源 | 路径 | 字段 |
|---|---|---|
| 服务端 | `AutoChessBattleSceneStatus.specialPreparation@0x38` → `AutoChessBattleSpPreparationInfo` | `options@0x10`（`{unitId@0x10, slotId@0x18, price@0x1C}`）· **`playersQueue@0x18`** · `spId@0x20` · `finTs@0x28` · `currQueueIndex@0x30` · `isCoopSelection@0x34` |
| 客户端 | 链上 `AutoChessBattleSceneData+0x40 (spPrepareStateData)` → `SpPrepareStateData.data@0x10` → `NChooseOneStateData` | `choiceId@0x10` · `options@0x18` · **`playerQueue@0x20`** · `stateEndTime@0x28` · `currQueueIndex@0x30` · `isCoopSelection@0x34` |

服务端那份在实机里常常是**空壳**，所以 `read_bounty` 取 `sp_prep_of_status(...).or_else(|| sd.and_then(sp_prep_of_chain))` —— 谁有内容用谁。

**从下标到卡**：`choice` 是 `options` 的下标，Rust 侧当场换成卡 id（`enemyeffect_3_5_e`）—— 那是 `autochess_bounties.json` 的 **`key`**（不是 `enemyId`：纯增益类卡没有 `enemyId`）。前端按 `key` 建表（`recBountyByKey`），再落到卡标题；下标越界 / 还没选（`choice < 0`）写「待选」，整行用冒号式 `N 号：名称`（ADR-0140 §1，措辞与分隔符从那里改的）。

**记到哪**：

- Live：`LiveBounty.sp` 带 `picks: Vec<LiveSpPick{uid, choice, unitId, slotId}>` 与 `coop`；悬赏块多一行「选卡 · 2 号 · 重弩突袭者·悬赏 / 4 号 · 还没选」（`bounty-picks`）。
- 记录：`RecBook.picks: (回合, 玩家) → (卡 id, 槽位)`、`Records.picks`，落盘 JSON 里也带上；记录板每人那张卡里多一段「选卡」（`recPicksOf`，没有 `enemyId` 的卡用占位格对齐）。
- 抓包 `302.specialPreparation.playersQueue`（+ `332` 增量）优先，内存 `live.bounty.sp.picks` 兜底（ADR-0061）。

与「悬赏归属」那段**互补**：一段是「因悬赏多了什么怪」（反推、只覆盖加怪类），一段是「选了哪张卡」（直接、连加钱类都有）。两段都在时对得上就互证。

### 选卡流水只在 `state=2` 记

`playersQueue` 那份对象在选完之后还活着（R3 的选卡一直留到 R8、R9 的留到 R10、R11 的留到 R15），每拍按当前回合写一条 → 12 次选择被记成 52 条。

修法：`absorb_sp_picks(round, picks, in_sp_phase)` —— `in_sp_phase`（`status.state == 2`）照旧按（当前回合, 玩家）记；其它阶段**只记还没有选卡的人**（HUD 中途打开、错过 `state=2` 那一拍），不按回合重复写。

### 敌人名 / 整局常量只记一次

- 选卡行显示 `enemyId ? 敌人名 : 卡标题`（纯增益卡没有敌人，才退回 `悬赏·特异III` 这种）；悬停同时给「悬赏卡：<标题>」。
- `last_scene` **只写一次**：`modeId` 有、`bannedBonds` 非空就算「完整」，冻结，之后不再复制。结算那几拍 `SceneGameData` 常常已经没了（JSON 里 `scene` 是 `null`、文件名后缀 `-0`），模式 / 首领 / 禁用盟约 / 战场与文件名地址都从 `last_scene` 取。落盘 JSON 另加 `"netScene"`（`300` 的服务端原值：模式 / 战场 / 首领 / 隐秘核心 / 种子 / 10 条禁用盟约 / 3 类 / 4 人名单），内存那份 `scene` 结算时读不到也不影响这些常量。
- 昵称 / 策略以抓包为准：`300.staticPlayers` 覆盖内存 `StaticScenePlayerData`（后者进对局后会消失，ADR-0047）。

### 验证

``pnpm verify`**（新增一条：两路来源 + 下标换卡 + 落进 `Records.picks` + 两处渲染）。
