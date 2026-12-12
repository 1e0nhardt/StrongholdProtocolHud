# ADR-0174：把「这一局怎么结束的」记进对局记录

> **决定**：结算那一拍读 `settleState` + `bossSettleRecords[]`（客户端 `SettleData`，服务端
> `settleBattleResult` 兜底），归一成一句结论写进 `Records.settle`；「对局历史」的列表行与
> 详情头都显示 **R14 通过 / R15 失败** 这一档结果。**不解释奖杯**（奖杯仍是 ADR-0164/0173 那条独立的差值）。

## 1. 为什么要它

- 一局的结果过去只有 `endReason`（`settle` / `abandoned`），**「R14 过了没、R15 折没折」看不出来**；
  15 回合打满和一局中途崩掉，在列表里长得一样；
- 客户端自己就有这个结论，而且**逐首领**：`bossSettleRecords` 每条一个首领，`isDead` 就是过没过；
- 用户 2026-12-12：前 13 回合阵亡也算一种结束（那档奖杯是照「通过回合数」的表发的，不是 R14/R15 那两档），
  所以结论不能只写 R14/R15 两种。

## 2. 数据链

结算那一拍，**两份同构**的数据都在（任取一份；客户端优先、服务端兜底）：

```text
客户端：AutoChessBattleSceneData +0x60 → AutoChessBattleSceneSettleData +0x18 → SettleData
        +0x10 isInSettle（bool）
        +0x14 settleState：AutoChessSettleStateType（0 FAILED / 1 SUCCESS）
        +0x18 bossSettleRecords：List<SettleData.BossSettleRecord>
                每条 +0x10 bossId（string）/ +0x18 isDead（bool）/ +0x19 isHiddenBoss（bool）

服务端：AutoChessBattleSceneStatus +0x70 → AutoChessBattleSettleInfo
        +0x10 settleState（**和客户端差一格**，没有 isInSettle）
        +0x18 bossRecords：List<AutoChessBattleSettleBossSettleRecordInfo>（同构）
```

2026-12-12 00:38 那局的 `[settle]` 摊字实测：`SettleData +0x18 = List n=2`，
两条的第 `+0x18` 个 int 是 `1` 和 `257`（低字节 `isDead=1`、第二字节 `isHiddenBoss=1`），
名字分别是 `boss_4` / `boss_9` —— 也就是 R14 最终攻势与 R15 隐秘核心**都打死了**。

> ⚠️ 服务端那份在**这一版**是 `+0x70`；旧 dump 的 `+0x78` 已经让给 `globalBattleEffects`。
> 读取时按类名 `AutoChessBattleSettleInfo` 校验，不认偏移就放弃。

## 3. 归一（`settle_kind`）

| `bossSettleRecords` | `kind` | 界面 |
|---|---|---|
| 隐秘首领死了 | `hideWin` | `R14 通过 / R15 通关` |
| 有隐秘首领、没死 | `hideFail` | `R14 通过 / R15 失败` |
| 只有普通首领、死了 | `normWin` | `R14 通过` |
| 只有普通首领、没死 | `normFail` | `R14 失败` |
| 没有首领记录、回合 ≤ 13 | `earlyFail` | `R{回合} 失败` |
| 其它 | `unknown` | 不画（不猜） |

- 「过没过」只认 `isDead`，**不拿伤害 / 血量反推**：那局 R15 记录的总伤害 750 万、
  首领总生命 2430 万，差一个数量级，但隐秘首领确实死了 —— 伤害口径只有前 3 名干员；
- `settleState` 只当**旁证**：`earlyFail` 要求它不是 `SUCCESS`（`SUCCESS` 却没有首领记录是怪数据，不结论）。

## 4. 抓得到吗：结算窗只有 0.3 s

2026-12-12 00:38 那局 `state=7` 只活 **0.29 s**；`SettleData` 在首领战期间是空表（同一局 R15 战斗中
`+0x18=n0`），只在结算那几拍长出条目。500 ms 的轮询只有一半概率整块错过 —— 日志里
`[battle] R1x 结束` 三天才 6 行就是证据。

所以 `poll` 尾部加了一段**轻探**：`state=6`（首领战）时不再直接睡 500 ms，而是每 100 ms 只读
`AutoChessBattleSceneStatus.state` 这一个 int；一翻到 7/8/9 就立刻回来跑整拍。
结算对象只在那几拍存在，读到就写记录本（`RecBook.settle`，只写一次），
落盘（`save_match_json`）在同一个 tick 的后面，所以 `records.settle` 一定进得了 JSON。

## 5. 落盘与显示

```text
SettleData ──> records.settle（JSON）
                { round, state, bosses[{bossId, dead, hidden}], kind }
                 │
                 ├─ MatchSummary.settle { kind, round }（history.rs，列表只读摘要）
                 └─ 详情头读整份 records.settle
```

- 文案只在 `matchHistory.ts::settleTextOf` 一处出（`hideWin` → `R14 通过 / R15 通关` …）；
  Rust 只给 `kind` + `round`，不做文案；
- 列表行：时间右边一颗小字（失败压暗红 `#c06a6a`）；详情头：`rdh-top` 里一颗带框小标签；
- 老存档 / 中途退出没有 `records.settle` → 都不画（不补「未结算」这种字样）；
- `kind=unknown` 在摘要里直接丢掉，不占位。

## 6. 边界

- 结算对象**只在结算那几拍存在**：极端情况下（poll 整拍耗时 > 300 ms）仍可能整块错过，
  这一局就不写 `settle`（宁可没有，不猜）；
- 提前阵亡的判据是「没有首领记录 + 回合 ≤ 13」：如果 R1~R13 的结算对象里将来出现首领记录
  （模式改了），会落到 `unknown`，不误报；
- 不认奖杯、不认等级：这一条只回答「怎么结束的」。

## 7. 验收

- 日志：`[settle] R15 结果 hideWin（settleState=Some(1)；boss_4 死/普通、boss_9 死/隐秘）`；
- 落盘 JSON：`records.settle` 带上面的四格；`records.trophy` 仍由 ADR-0173 的探针补；
- 「对局历史」列表行 / 详情头显示 `R14 通过 / R15 通关` 或 `R14 通过 / R15 失败`；
- `cargo test --lib`：`settle_kind` 六种形状 + 摘要带结算结论；
- `pnpm type`；`pnpm verify` 钉住 `read_settle_result` / `settle_kind` / `records.settle` / 三处显示。
