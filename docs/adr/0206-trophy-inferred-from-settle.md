# ADR-0206：奖杯数改用「对局结束状态」查表推断

> **决定**：`records.trophy` 不再只靠赛季总奖杯差值（ADR-0164 / 0173）——那条探针要定位 `PlayerData`，
> 实机几乎总定位不到（2026-12-14 三份日志里 536 次失败只成功 1 次）。改成**按结算结论 + 难度查表**
> 推一个奖杯数：`trophy_from_settle(kind, round, modeId)`。老存档 `records.trophy` 是 `null` 的，
> 列表摘要与历史详情读的时候按同一张表补上（只在内存里补，不改已落盘的 JSON）。
> 探针算出的真差值仍然优先：新记录落盘时先写推断值，真差值后来到了会覆盖它。

> **注（2026-12-15，ADR-0214）**：`trophy_from_settle` 与 `records.settle` / `trophy` 的 JSON
> 派生搬进 `settlement.rs`（`settle_of_json` / `trophy_of_json`），`history` 摘要与详情共用；
> 奖杯表与推断口径不变。

## 1. 表在哪

`arknights_actool/.dev/Stronghold-Protocol/docs/research/01-core-data.json` 的 `trophiesPerClear`（`byRoundsPassed` / `hiddenCore` / `multiOnly`），
出处标的是 PRTS「卫戍协议：盟约」下半（多人才发，`multiOnly: true`）：

| 通过回合数 | 标准 FUNNY | 险境 NORMAL | 绝境 HARD | 终极 ABYSS |
|---|---|---|---|---|
| ≤4 | 0 | 0 | 0 | 0 |
| ≤8 | 1 | 1 | 1 | 1 |
| ≤11 | 2 | 2 | 2 | 2 |
| ≤13 | 2 | 3 | 3 | 3 |
| 14（最终攻势打完） | 3 | 4 | 5 | 6 |
| 隐秘核心通关 | — | 5 | 7 | 8 |

## 2. 怎么从结束状态推「通过回合数」

难度取自 `modeId`：`mode_multi_funny / _normal / _hard / _abyss` → 四列；单机（`mode_single_*`）、
训练、未知模式 → 不发奖杯（`None`）。通过回合数由 `records.settle.kind`（ADR-0174）推：

| `settle.kind` | 通过回合数 | 奖杯 |
|---|---|---|
| `hideWin`（隐秘核心打死） | 14 | 隐秘核心那档（标准没有 → 14 回合那档 = 3） |
| `hideFail`（进了隐秘核心没打死） | 14 | 按 14 那行 |
| `normWin`（最终攻势打完、没有隐秘） | 14 | 按 14 那行 |
| `normFail`（最终攻势 R14 失败） | 13 | 按 ≤13 那行 |
| `earlyFail`（提前阵亡） | `round - 1` | 按对应行 |
| `unknown` / 缺 | — | 不推（`None`） |

## 3. 改动

- `history.rs::trophy_from_settle`：上面那张表；`summary_of` 里 `records.trophy` 缺了就用它，
  `history_get`（详情）另把推断值注入返回的 JSON（`fill_inferred_trophy`，不写回文件）。
- `memrounds.rs`：结算那拍读到 `settle` 就顺手查表记进 `RecBook.trophy_est`（难度用
  `scene.modeId`，结算那几拍 scene 没了就用 `last_scene`），落盘写 `trophy: self.trophy.or(self.trophy_est)`；
  探针真差值到来时（`note_trophy_award`）照旧覆盖并补写文件。
- 单测：表的每一档 + 老存档推断 + 详情注入（`history.rs` tests）。

## 4. 验证

- 2026-12-14 23:34 那局：`hideWin` + `mode_multi_abyss`，实测差值 `+8`，表给 8 —— 对上。
- 06:17 那局：`normFail` R14 + 终极，表给 3（此前是空）。
- `cargo test --lib` 在本机要管理员（os error 740），表用独立 `rustc` 跑了同一组断言。

## 5. 旧差值那套已删（2026-12-15）

User：「把旧差值那套整个删掉。」删掉的：`spawn_trophy_probe` 线程、`TROPHY_*` 静态与 `trophy.txt` 缓存、
`read_trophy_map` / `trophy_snapshot` / `trophy_base` / `note_trophy_award` / `patch_saved_trophy`
以及它们那条 `poll` 里的差值分支、`trophy_patch_tests`；`lib.rs` 不再起那条线程。
`Records.trophy` 只剩「结算那拍按结束状态查表写进 `RecBook`」+「老存档读取时按同一张表补」两条路。

**留下的**：`PlayerData` 定位链（`locate_player_data` / `player_data_cache_*` / `read_managed_string`）——
`read_player_chess_tiers`（棋子图鉴的养成档位）还要用，缓存文件从 `trophy.txt` 改名 `playerdata.txt`。
