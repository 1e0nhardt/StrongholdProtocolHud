# ADR-0061：HUD 的悬赏候选改由抓包 `302` 取，HUD 里不再保留 OCR

> **决定**：悬赏决策那 6 张候选只从 `302 ChangeStatusDn` 的 `specialPreparation` 解，`332` 补「谁选了第几张」；HUD 内的 OCR 整条下线，不留兜底。

## 背景

候选来源改为网络包。原有两条路：内存 `specialPreparation.options` 一直是空壳（R3/R4 读到 `null`，R9/R11 有对象但 `options` 没内容，ADR-0057 §5 因此写了「只能靠截图」）；OCR 走头部「识别」按钮（ADR-0040）与 `state === 2` 每 3 s 抓帧、最多 6 次的自动轮询 —— 要求游戏停在那一屏、受缩放 / 遮挡影响，自动轮询还多花 6 次抓帧 + 6 次整帧推理。

## 证据：候选就在 `302 ChangeStatusDn` 里

实机取证于 2026-11-27（`act3autochess_m10`），第 3 回合 `state=2`（`SP_PREPARE`）的一帧 1,805 B 的 `302`，按字段顺序读出来：

```
obUidIndex(1) state(1) round(1) forceEndTs(8)
runtimePlayers        u16 + 4 × 14 B        ← 与 310 的元素同构（58 B 刚好对上 310 的体长）
roundEnemies          u16 = 0
specialPreparation:
  u16 presence        1
  u16 6               6 张候选
  6 × { u16 长度 + unitId, u8 slotId, u8 price }
  u16 4 × { u8 uidIndex, u8 choice }        choice = 0xFF → -1（还没选）
  string spId         "enemy_initial_4"
  i64    finTs        1795787822（与抓包时刻对得上，是这一档的截止时刻）
  u8 currQueueIndex · u8 isCoopSelection
```

6 个 `unitId` 查 `autochess_bounties.json` 正好是那一屏的 6 张：

| unitId | 卡 | 敌人 | 金币 |
|---|---|---|---|
| `enemyeffect_15_6` | 悬赏·折射III | 深池伙友卫队 | 3 |
| `enemyeffect_10_4` | 悬赏·飞行I | 妖怪 | 1 |
| `enemyeffect_20_5` | 悬赏·损伤II | 无胄盟清扫小队 | 2 |
| `enemyeffect_12_5` | 悬赏·损伤II | 控潮术师 | 2 |
| `enemyeffect_11_4` | 悬赏·频次I | 磨砻 | 1 |
| `enemyeffect_13_9` | 悬赏·飞行II | 遮天面包机 | 2 |

六条 `round` 全是 2 —— R3「接下来两场作战」那一档。卡面那句描述**不需要从包里来**：`desc` 与 `effectDesc` 逐字相同（ADR-0040 已验证），拿 key 本地查即可。

同一局的另外两档（同一段结构，只是内容不同）：

| 回合 | `spId` | 6 个 `unitId` | 说明 |
|---|---|---|---|
| R3 | `enemy_initial_4` | `enemyeffect_15_6` / `10_4` / `20_5` / `12_5` / `11_4` / `13_9` | 小怪包（6 张全是悬赏） |
| R9 | `bossInitial_2` | `enemyeffect_b_3` / `b_16` / `5_1` / `b_10` / `b_18` / `b_9` | boss 档 |
| R11 | `hardbuff_select_3` | `allybuff_select_3` / `18` / `5` / `6` / `4` / `7_9` | 这一局给的是**战术增益**，不是悬赏卡 |

R11 那 6 条在 `autochess_bounties.json` 里查不到 —— 所以 HUD 侧要按「表里认不认得这个 key」过一遍，认得才写进 `bountyKeys`（R11 就等于没有候选卡，界面上如实空着）。

「谁选了第几张」同样有包：`332 SpPreparationPickDn` 的 11 字节体 = `{u8 uidIndex, u8 choice, i64 finTs, u8 currQueueIndex}`，实测 `02 03 00 00 00 00 6b 09 8c 29 01` 就是「uid=2 选了 slot 3」。

## 决定

1. **候选只从抓包来**：`net_capture.py` 在 `302` 上解 `specialPreparation`，写 `%APPDATA%\com.arknights.garrison\netsniff\bounty.json`；`332` 做增量（改 `picks`）。`bounty.json` 里带 `seed`（写的时候 `scene.json` 的 `stageSeed`），换局就对不上，丢掉；新 `300` / 对局结束会直接删文件。
2. **HUD 只读 `net.bounty`**：Rust 的 `NetState` 多一格 `bounty`（`bounty_snapshot` 再核一次种子，并且要求 `scene` 还活着），前端 `netBounty` → `watch([live, acEnemies, netScene])` 里写 `HudRun.bountyKeys`；只留 `autochess_bounties.json` 认得的键。
3. **非悬赏档也要如实说**：`slots` 有 6 项、但一个都查不到 `autochess_bounties.json` 时（R11 的装备 / 策略奖励），区块照样出现、写「本档是装备 / 策略奖励（N 项），不是悬赏」，而不是当成「还没收到抓包」或空着。
   **2026-12-02 补**（ADR-0068）：这几档现在能写人话了 —— `spId` 查 `autochess_choice_effects.json` 的
   `choices[]` 得档名（`hardbuff_select_1` = 战术决策），6 个 `unitId` 查 `effects[]` / `trapChesses`
   得卡名（装备还画客户端图标 + 阶数），铺成和悬赏候选同一套三列网格；查不到的才退回代号。
4. **HUD 里的 OCR 整条下线**：删掉头部「识别」按钮、`recognize()`、`applyBountyOffer()`、`recognizing` / `recogText` 那行常驻结果、`state === 2` 的自动抓帧轮询，以及 `captureFrame` / `ocrFrame` / `tealProbe` / `mapPanelSample` / `targetHwnd` 的调用。`hudOcr.ts` / `bountyModel.ts` 的**纯内核保留**（`verify_hud`、`pnpm bounty:ui` 还在用），但 HUD 组件不再 import 它们的匹配函数，也不再调任何抓帧命令。
5. **「谁选了第几张」抓包优先**：`bountyPicks` 先用 `302/332` 的 `slots + picks`（`choice` 去 `slots` 里取 `unitId`），抓不到再退回内存 `live.bounty.sp.picks`。
6. **不留 OCR 兜底**（明确要求）。

## 代价 / 边界

- **进局中途才打开 HUD**：`302` 只在阶段变化时发，`state=2` 那一帧错过就要等下一个悬赏档（R9 / R11）。界面上如实显示「还没收到悬赏候选」。
- **`price` 是取这一项的代价**，不是商店价；本季三档实测全 0 都正常。R11 是三选一式混合档 —— 可能出悬赏怪，也可能**不出怪、只给装备或策略奖励**（`allybuff_select_*` / `hardbuff_select_*`），这时 6 项照样下发、`price` 照样是 0。HUD 不把它当「抓包失败」。
- 抓包读的是**本机收到的明文 TCP**，边界照旧：**只读、不发包、不改包、不阻断**。

## 补：R9 的「源石虫·特训」是真卡，别过滤（2026-11-30）

`302` 的 6 个 `unitId` 里，R9 常混一张 `enemyeffect_5_1`（`autochess_bounties.json` 里
`kind = "training"`、资金 0）。近 44 次 302 里 R9 有 14 次带它。

**它不是污染**：用户 2026-11-30 明确「源石虫·特训是游戏中有的悬赏卡」。`kind` 只是数据侧的
分类（`bounty` / `training`），**候选格照常按 302 的 6 项画，不按 kind 过滤**。
（同一天先按 kind 过滤过一版，已经回滚；`verify_hud` 反过来钉住「不许再过滤」。）

同日用户报的另一件事是「当前回合出怪下面，四张普通出怪卡片以悬赏的布局显示」——
那是**另一段**（本回合额外怪 / 已选 / 候选哪一段在画），在 `HudApp` 里加了 `[bounty-ui]`
诊断日志（每段 id + DOM 实际张数）来定位，等下一局实机日志再定。

## 验证

- `python scripts/decode_ark_frames.py --selftest`：**42 项**（含 302 的合成帧 + 真帧断言）
- `python scripts/decode_ark_frames.py --check .data/capture/ark.pcap`：`302` 3 帧 `_ok`、其余 `_skip`（`roundEnemies` 非空的状态本来就不读这一段），零失败
- `cargo test --lib netsniff`：16 项（含 `悬赏候选_按种子对账`）
- `pnpm verify`（原来的 15 条 OCR 接线断言换成「HUD 里没有 OCR」与「候选只从抓包来」）
- `vue-tsc --noEmit` / `vite build`：通过

## 未定

- R9 / R11 的界面未实机复核：只对过一局的 R3（另两档只验了报文），`slotId ↔ 屏幕第几格` 没和截图逐格对过。
- 单人模式未验（只覆盖 `mode_multi_abyss`）。
