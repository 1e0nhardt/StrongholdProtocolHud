# ADR-0090：服务端出怪批次按「行自己的回合」归位，不再整批算当前回合

> **决定**：`AutoChessBattleSceneStatus.roundEnemies@0x30` 这一批行**按行自己的 `round@0x28` 分桶**；只有 `round == 当前回合` 的行算当前回合的权威行，别的回合的行一行都不碰当前回合（只写一行诊断）。2026-12-05 实机：换回合前客户端会先把下一回合的行填进这一批，早先整批挂到当前回合，一拍的错位就把 R14 的类型从 FLY 翻成 REFLECTION —— 回合计数变成「飞行 2/3、折射 4/3」。

## 1. 现象

2026-12-05 04:13–05:01 那一局（`stageSeed = -1952811857`，`boss_1` / 隐秘核心 `boss_15`，本局 3 类 = **DOT / FLY / REFLECTION**）打完，用户报「回合计数错了：飞行少一轮，折射多一轮」。

落盘记录（`matches/match-2026-12-05_05-01-10--1952811857-13D55CD20.json`）的 `hudRun.battleSig`：

```
1:SPECIAL|2:DOT|3:SPECIAL|4:FLY|5:FLY|6:SPECIAL|7:DOT|8:REFLECTION|9:SPECIAL|
10:DOT|11:SPECIAL|12:SPECIAL|13:REFLECTION|14:REFLECTION|15:REFLECTION
```

非特异 9 个回合 = DOT 3 / FLY 2 / REFLECTION 4。按「15 = 特异 6 + 本局 3 类各 3」这条赛季不变式（ADR-0056 §6），**R14 应该是 FLY**。前后 15 局的 `battleSig` 都是 3/3/3，只有这一局不是。

## 2. 证据（`app.log` 同局原文）

| 时刻 | 日志 | 内容 |
|---|---|---|
| 04:50:16 | `[1796417416178] … label=hud R14` | R14 备战：`statusCards=[enemy_1005_yokai_2x14, enemy_1006_shield_2x14]`（妖怪MKII / 重装防御组长）—— 飞行那批 |
| 04:53:36 | `[1796417616482] … label=hud R14 state=6` | R14 作战中仍是这两条 |
| **04:55:01.708~717** | `[1796417701708..717] … label=… R14` | **`statusCards=[enemy_1165_duhondx30, enemy_9040_accritx6]`（深池侦察犬 / 假想敌：丛生）挂着 `R14`** —— 这是 R15 的行，而 `status.round` 还是 14 |
| 04:55:02 | `[1796417702220] … label=… R15` | 同一批行改挂 `R15`（回合号翻过去的真实时刻） |

`statusCards` 读的就是**合并后的本回合行**（`compositionOf(live, run.round)`），所以 `R14` 那几行证明：R14 的累计行已经被 R15 的批次整份替换掉了。两个批次相隔 **0.5 s**，轮询 500 ms 一拍，正好落进窗口。

## 3. 根因

1. `read_status_round_enemies` 读到了每行的 `round@0x28`，但**只拿它做 `1..=15` 的范围校验**，返回 `Vec<LiveRound>` 时把回合号丢了。
2. `poll` 把这整批挂到 `cur_round`：`rounds.insert(cur_round, auth)` + `auth_rounds.insert(cur_round)`。
3. 合并时「权威回合整份替换」（ADR-0056 §7）生效 → R14 自己的两行飞行被删掉，只剩 R15 的两行。
4. 回合类型按只数投票、`SPECIAL` 不投票（`dominant_round_kind` / `roundTypeOf`）：REFLECTION **30** > CRITIC **6**（`假想敌：丛生` = `enemy_9040_accrit`，是 CRITIC 的 `showEnemyId`）→ R14 判成折射。
5. 计数只数「回合号 ≤ 当前回合」的标记（`doneOf`），于是 **飞行 2/3、折射 4/3**。

为什么罕见：这批行只在**换回合前**短暂换成下一回合（首领回合 14 → 15 最明显），窗口几百毫秒；500 ms 一拍必须恰好落进去，且 `auth_rounds` 的整份替换让它**不会自行纠正**（后面 R14 再没有新行进来）。

## 4. 修法

| 位置 | 改动 |
|---|---|
| `read_status_round_enemies` | 返回 `BTreeMap<u32, Vec<LiveRound>>`，按行自己的 `round` 分桶 |
| `auth_rows_of_round`（新，纯函数） | 只返回 `round == cur_round` 的行；`cur_round` 不在 `1..=15`（没读到 / 已结算）返回空 |
| `poll` / `dump_live_check` | 用上面这个函数取权威行；批次里出现别的回合时写一行诊断（内容不变不重复写） |

诊断行的样子：

```
排期：服务端批次里混着 R15（当前回合 R14）—— 只收 R14 自己的行，别的回合不碰（ADR-0090）
```

别的回合的行**不进任何回合的权威集合**：轮到那一回合时同一批行会再被读到（那时 `cur_round` 已经是它），链上 `SceneRoundEnemyData` 那份也覆盖它。所以不丢数据，只是不提前用。

## 5. 边界

- **批次里一条当前回合的行都没有**（换回合预填 / 联防那拍本来就是空批次，ADR-0056 §6）：当前回合退回链上 `SceneRoundEnemyData` 的行，再退回累计那份 —— 走的是 ADR-0056 §6 已经验过的老路径。
- **行自己的 `round` 写错 / 为 0**：这些行整条被范围校验挡掉，退化到上一条；不会再把「别的回合的行」盖到本回合。
- 只改「回合归属」。**「一回合只留一类」（`clean_round_types`）与「权威回合整份替换」一条不动**：前者仍是类型归一的最后一道闸，后者仍是删掉别表漏进来的行的唯一手段。

## 6. 验证

- `cargo test --lib merge_round`：新增 `下一回合的批次不能当成本回合`（用这一局的真数据：R14 两条 FLY、R15 两条 REFLECTION/CRITIC，断言 `auth_rows_of_round(status, 14)` 只有那两条、`(status, 15)` 才收 R15 那批、合并后 R14 仍是 FLY）。
- `pnpm verify`：新增一条「服务端批次按行自己的回合归位（ADR-0090）」断言（分桶 + 只收当前回合 + 诊断行 + `ADR-0090` 注释）。
- 实机：下次再出现同样的预填，`app.log` 里会有 §4 那行诊断，可直接对「当时 `cur_round` 是几、混进了哪几回合」。
