# ADR-0213：Snapshot 生命周期与排期冻结收进 `snapshot.rs`

> **决定**：新建 `src-tauri/src/snapshot.rs`，由它拥有 `Snapshot` 的两类状态决定：
> 一局开始 / 收尾 / 清场 / 停止时哪些字段保留、哪些清空；`rounds` 何时由
> `LoadingReadyUp` 整局表冻结、当前回合权威行怎么覆盖。转换函数接收旧 `Snapshot`、
> 返回新 `Snapshot`，调用点不再手写字段清单。worker 不再用 `AUTO_DONE` 布尔自理状态，
> 改为返回结束类型，由线程外层统一发一次收尾转换（中间退出 / 已落盘局不再写两遍）。

> **注（2026-12-15，ADR-0215）**：Snapshot / 排期冻结的行为检查继续由本模块 Rust 单测承担；
> `verify_hud` 只保留 `apply_schedule` / `frozen_for` 与 `memrounds` 调用的接线断言。

## 1. 依据

- 六处清空点各写一份字段清单，已经分叉：`enemy_stats*` 有时清有时漏；
  找不到游戏进程时留着 `records`；`start(force)` 只清排期 / `status`；结算与
  中途退出对 `session` 的处理也不同。新增一个属于对局的 `Snapshot` 字段，要回头找齐所有点。
- `rounds_frozen` 原本有 9 处就地赋值，换局解除、整局表定稿、当前回合权威行覆盖散落在
  `poll` 的 60 行闭包里（ADR-0208 / ADR-0209）。
- `AUTO_DONE` 布尔让「谁写 done」有两个拥有者：`finalize_abandoned` / `ended_ours`
  先自己迁一次、`poll` 置位，线程外层看到布尔又迁一次。中途退出与扫到已落盘局因此
  `ended_seq += 2`，前一条专属 `note` 还被外层通用“已结算”备注盖掉。
- 冻结与权威覆盖的口径受 ADR-0208 / 0209 约束，本次只搬拥有者，不改判定顺序。

## 2. Interface 与规则

模块内 `clear_match_runtime(&mut Snapshot, keep_session)` 是唯一字段表；
`lobby_players` 不进这张表（大厅等待分支刚写入它）。其他转换旁路 `pid` / `running` /
`phase` / `error` / `note` / `scanned_ms` 由各事件决定。

| 转换函数 | 调用点 | 关键行为 |
|---|---|---|
| `new_match(s, elevated)` | `start(force = true)`（抓到新局 300） | 清整份对局运行时（含 `session`、`enemy_stats*`、三个地址）；`running = true`，清 `error` / `note` |
| `build_blocked(s, elevated, detail)` | 构建指纹不一致，拒绝开扫 | 同上清空；`phase = "build"`、`error = detail` |
| `finished(s, note, scanned_ms)` | 正常结算 / 中途退出 / 扫到已落盘局 | 清运行时但**保留 `session`**；`phase = "done"`、`ended_seq += 1`、`running = false`；`scanned_ms` 只在传入时覆盖 |
| `no_process(s, note)` | 找不到 `Arknights.exe` | 清整份运行时（含刚补上的 `records`）；`phase = "idle"`、`pid = None`、`error = None` |
| `waiting(s, note, scanned_ms)` | 还没读到本局身份 | 清整份运行时；`phase = "idle"`、写 `scanned_ms`，`lobby_players` 保留 |
| `stopped(s)` | `stop()` | 保留全部运行时；`running = false`，非 `error` 时 `phase = "idle"` 并写停止提示 |

清理范围：`rounds` / `rounds_seed` / `rounds_frozen`、`status`、`scene`、`bounty`、
`battlefield`、`records`、`enemy_stats` / `enemy_stats_round` / `enemy_stats_at`、
`class_addr` / `status_addr` / `center_addr`。`lobby_players`、`pid` 等不在这份表里。

排期（`#[cfg(target_os = "windows")]`）：

- `frozen_for(&Snapshot, new_seed)`：`rounds_frozen && (new_seed == 0 || rounds_seed == 0 ||
  rounds_seed == new_seed)`，取代 `poll` 里的内联判定；
- `apply_schedule(Snapshot, ScheduleTick { seed, lru, auth, round })`：按 ADR-0208 的既有顺序
  处理 seed 变化解除冻结、整局表替换并冻结、未冻结时只留当前回合权威行、当前回合权威行
  覆盖（只改这一回合）；`ScheduleTick` 只带这一拍的四项输入。

## 3. 迁移

- `memrounds.rs`：六处 `with_state` 手写清空改为调用上述转换；`stop()` 走 `stopped`；
  `start(force)` 走 `new_match`；构建闸走 `build_blocked`；找不到进程 / 等待分支走
  `no_process` / `waiting`。
- `worker` 返回 `WorkerEnd`：`Stopped` 或 `Done(Settled | Abandoned | AlreadySaved { scanned_ms })`；
  `Poll::Done` 只表示 `Settled`。`AUTO_DONE` 删除，`finalize_abandoned` / `ended_ours`
  不再自己写 `Snapshot` 或 `publish`，由线程外层统一应用 `snapshot::finished`。
- `poll` 的 `frozen_now` 改调 `snapshot::frozen_for`，排期闭包改调
  `snapshot::apply_schedule`；`display_round_of` / `dominant_round_kind` / `union_round_rows`
  仍是 `memrounds` 里的展示归一函数，放开到 `pub(crate)` 供模块使用。
- `Lib.rs` 声明 `mod snapshot;`。`Snapshot` / `LiveEnemyStat` 补 `PartialEq` 供整份断言。

## 4. 验证

- `snapshot.rs` 单测 14 项：逐个转换断言「整份对局运行时清掉、`session` 按事件保留 /
  清空、`ended_seq` 只加一次、三个地址清掉、`lobby_players` / `pid` / `scanned_ms` 保留」；
  `stop` 保留运行时且不动 `error` 阶段；排期覆盖换局解除、`frozen_for` 水位线、
  未冻结只留当前回合、整局表定稿冻结、冻结后只改当前回合、`seed = 0` 保持。
- `memrounds::worker_finish_tests` 2 项：正常结算备注仍带落盘路径且 `ended_seq` 只加一次；
  中途退出 / 已落盘各有自己的备注（不再被通用结算文案盖掉）。
- `cargo test --lib --manifest-path src-tauri/Cargo.toml`：150 passed，2 ignored；
  `pnpm verify` / `pnpm type` / `pnpm build` / `pnpm docs:check` 全过。
- 本机非管理员终端跑 `cargo test --lib` 仍用 `__COMPAT_LAYER=RunAsInvoker`（测试不依赖提权，
  ADR-0212 §4 的 harness 说明不变）。

## 5. 后果

- 清空字段表只有一处；新增对局字段只改 `clear_match_runtime`（或明确放进旁路列表）。
- 一局收尾只有一次状态写入、一次 `publish`：中途退出 / 已落盘路径 `ended_seq` 只 +1，
  专属 `note` 不再被覆盖。`session` 在所有收尾路径保留。
- 清场口径比之前更统一：找不到进程不再留着 `records`，所有清场 / 收尾都清
  `enemy_stats*` 与三个地址；新局 / 构建拒绝 / 清场连 `scene` / `records` / `session` 一起清。
- 冻结与权威行覆盖的判定顺序与 ADR-0208 / 0209 一致，单测第一次覆盖它。

## 6. 相关 ADR

- ADR-0050（对局会话）、ADR-0052（扫描生命周期）、ADR-0060（自动编排）里的 `AUTO_DONE`
  机制由本 ADR 取代；两条落盘路径与「只收一次工」的 `DONE_SEED` 口径不变。
- ADR-0072（换局水位线）：新局清 `status` 的理由不变，现在清得更完整。
- ADR-0208 / ADR-0209（整局表冻结与旧排期链路删除）：冻结口径不变，拥有者搬到
  `snapshot.rs`。
