# ADR-0214：结算决定与对局文件收进 `settlement.rs`

> **决定**：新建 `src-tauri/src/settlement.rs`，由它拥有「这一局要不要落盘、落成什么」：
> `observe(DecisionInput) -> Verdict` 判定未结束 / 内存已落盘 / 空记录 / 磁盘已落盘 / 可写；
> `SaveDraft::plan(clock, env)` 产出文件名与强类型 `MatchDocument`。文件、`RecBook` 锁、时钟、
> 同步称号读取、`saved-seeds.tsv` 与落盘后探针仍留在 `memrounds` 作为 adapter。
> 同步称号读取与写文件移出 `RecBook` 锁；认领号保证同一局只写一次。`history` 复用
> `settlement` 的结算结论 / 奖杯派生。

## 1. 依据

- 结算决定原本埋在 1,500 行的 `poll` 里，和「持着 `RecBook` 锁 sleep 400 ms 再同步读称号（约
  2.4 s）」「手写 JSON 键」「起探针线程」缠在一起；一局是否可写、空局守卫、文件名规则都没法
  用样例直接跑。
- 一局一份靠两处去重：`RecBook.saved_path` 与 `matches/saved-seeds.tsv`。`save_match_json` 同时
  读 config、抓包快照、排期、时钟、磁盘索引，既做决定又做 I/O。
- `history` 的摘要与详情各自从 `records.settle` 推奖杯，`memrounds` 也有一份；`trophy_from_settle`
  实际在 `history.rs`，和「结算决定」分居两侧。
- ADR-0192 的同步读称号是为了玩家快速关掉结算屏时仍能带上称号，所以不能直接删；要解决的是
  它在锁内等约 2.8 s。受 ADR-0047 §8、ADR-0050 §5、ADR-0065、ADR-0174、ADR-0192、ADR-0206 约束。

## 2. Interface 与规则

纯函数、纯数据，不读时钟 / 文件 / 内存：

- `EndReason::{Settle, Abandoned}` → `settle` / `abandoned`。
- `DecisionInput`：`records`、`scene`、`status`、`started_at`、`ended_at`、`seed_fallback`、
  `addr_fallback`、`end_reason`、`saved_in_memory`、`saved_on_disk`。
- `observe(input) -> Verdict`：
  - 判定顺序沿用现有**有效**口径：未结束 → 内存已落盘 → 空记录 → 磁盘已有 → 可写；
  - 空记录 = 没有漏怪流水，且没有任何玩家的回合 / 漏怪明细（只有昵称 / 策略不算）；
  - `Verdict::{Save(SaveDraft), AlreadySaved(路径), Nothing(NotEnded | Empty)}`。
- `SaveDraft`：决定保存时那份 owned 的对局核心数据（记录、场景、状态、起止、seed / addr 兜底、
  end reason）。同步称号读取在 adapter 里完成后填进 `records.titles`。
- `SaveDraft::plan(SaveClock { saved_at, local_stamp }, MatchEnv { net_scene, hud_run, rounds })
  -> SavePlan`：
  - 文件名 `match-<本地时间 空格→_ 冒号→->-<seed>-<地址去 0x>.json`；
  - seed = `scene.stage_seed`，0 时用 `seed_fallback`；地址 = `scene.addr` → `addr_fallback` → `0x0`；
  - `MatchDocument` 强类型拥有 JSON 键：`savedAt` / `startedAt` / `endedAt` / `endReason` /
    `stageSeed` / `phase` / `scene` / `netScene` / `status` / `hudRun` / `records` / `rounds`。
- `session_phase_of` 从 `memrounds` 搬进本模块，落盘与 `LiveSession.phase` 共用。
- 奖杯与结算派生：
  - `trophy_from_settle(kind, round, mode_id)` 从 `history.rs` 搬进本模块；
  - `settle_of_json(records_json) -> Option<SettleFact { kind, round }>`（忽略空 / `unknown`）；
  - `trophy_of_json(records_json, mode_id)`：有 `records.trophy` 就用，否则按结算结论推；
  - `history` 的列表摘要（`summary_of`）与详情注入（`fill_inferred_trophy`）都用这两个 helper。

## 3. 迁移

- `memrounds.rs`：删除 `save_match_json`，拆成：
  - `write_match_plan(app, &SavePlan)`：目录、pretty JSON、`saved-seeds.tsv`；写前再做一次
    磁盘索引去重；
  - `matches_dir` / `load_hud_run` / `log_empty_settle` 三个 adapter；
  - `RecBook.save_claim: Option<u64>` + `SAVE_CLAIM_SEQ`：锁内 `observe` 判定可写后登记认领，
    锁外读称号 / 写文件，完成后 `commit_save_claim` 提交 `saved_path`；`SaveClaim` 是 RAII guard，
    写失败 / panic 自动清认领，下一拍重试。
- `poll`：锁内只做记录更新、时间字段与 `settlement::observe`；只有 `Verdict::Save` 才在锁外
  同步等 400 ms 读称号（ADR-0192 的快速关闭兜底保留），随后取 config / 抓包快照 / 整局排期，
  生成 `SavePlan` 并写盘。空记录、内存或磁盘已有路径都不再同步读称号；磁盘已有路径仍起
  `spawn_settle_titles_probe`，不重写文件。
- `finalize_abandoned`：保留原有「采集端确认结束且内存不在对局中」的前置检查；落盘部分改用同一
  套 `observe` + `plan` + `write_match_plan`（`EndReason::Abandoned`，无同步称号等待），同样
  用认领把写文件放在 `RecBook` 锁外。
- `lib.rs` 声明 `mod settlement;`。
- `history.rs` 删除 `trophy_from_settle` 与重复的 `records.settle` 解析；`MatchSettleBrief`
  类型、摘要字段与详情输出不变。

## 4. 验证

- `settlement::tests` 10 项：未结束 / 空记录 / 内存已落盘优先 / 磁盘已落盘（含空记录优先）、
  seed / addr 的三重兜底、文件名、强类型 `MatchDocument` 的 JSON 键、`EndReason::Abandoned`、
  `settle_of_json` / `trophy_of_json`、奖杯表。
- `history` 的摘要 / 老存档补奖杯测试继续覆盖 `summary_of` 与 `fill_inferred_trophy`；奖杯表
  测试搬进 `settlement`。
- `cargo test --lib --manifest-path src-tauri/Cargo.toml`：159 passed，2 ignored；
  `pnpm verify` 313 项通过；`pnpm type` / `pnpm build` / `pnpm docs:check` 通过。
- 测试 harness 本机仍用 `__COMPAT_LAYER=RunAsInvoker`（ADR-0212 §4 的说明不变）。

## 5. 后果

- 落盘决定、文件名与 JSON schema 只有一个拥有者；空局 / save-once 可以直接喂样例测。
- `RecBook` 锁不再覆盖约 2.8 s 的称号等待与文件写入；写失败 / panic 由认领 guard 释放，下一拍
  重试。`saved_path` 只在认领仍是这一局时提交，换局后的旧 worker 不会写脏新局；锁外期间被
  新 `start` / `stop` 接管的旧 worker 仍可写完旧文件，但不再把旧 `records` / `session` 写回快照。
- 只有真正要写文件的局才同步读称号；空记录或已落盘命中（尤其是重启后）不再白等，且仍可靠
  落盘后探针补称号。
- JSON 字段、文件名规则、一局一份、空局不落盘、奖杯推断口径不变；`finalize_abandoned` 的空局
  判断改由同一 `observe` 负责。
- `history` 与 `memrounds` 共用同一张奖杯表和同一份记录 JSON 派生，不再各自解析 `settle`。

## 6. 相关 ADR

- ADR-0047 §8（落盘格式）：字段表不变，拥有者改为 `MatchDocument`。
- ADR-0050 §5（一局只写一次）：`saved-seeds.tsv` 与 `saved_path` 继续作为两个去重层；决定
  顺序不变。
- ADR-0065（历史视图）：摘要 / 详情的结算与奖杯派生改用 `settlement` helper。
- ADR-0192（结算称号）：同步读保留，但只在 `Verdict::Save` 时进行且不再占 `RecBook` 锁。
- ADR-0206（奖杯推断）：奖杯表与 JSON 派生集中到 `settlement`。
