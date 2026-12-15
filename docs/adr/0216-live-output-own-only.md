# ADR-0216：实况输出卡只画自己的干员，首领回合不在备战期降级

> **决定**：实况输出卡在 `hudOutput.live()` 里过滤掉「在队友场上、不在自己场上」的行，
> `liveOutputTotal` / 占比只按剩余行算；删除 `LiveOutputRow.ally` 与页面上的「联防」标记，
> `[output-ui]` 的诊断从 `ally=` 改成 `other=`（被过滤掉的队友行数）。同时，首领回合的
> `bossHits` 在本拍为空（或当前 `status.round` 已不是显示回合）时，按**显示回合**从
> `records.bossHits` 取那一份上行，`instOwner` 按那一回合的布阵建；备战 / 结算仍显示上一场的
> 「对领袖」，不降级成 `charOutput` 的总表。

## 1. 依据

2026-12-15 20:27:51 那局（`match-2026-12-15_20-33-14-1394016777-2C346DAE0.json`，
`selfIndex=2`）的日志：

```text
[output-ui] label=live R14 state=3 view=0 self=2 raw=15 field=7 shown=15 ally=9 ... up=0
[output-guard] R14 丢掉 10 行中途冒出来、不在我场上的：...
```

- R14 是首领回合，`charOutput` 里有 P2 + P3 共 15 行；state 6 时首领卡走
  `status.bossHits`（只有自己，`shown=6`），看不到队友行。
- 进入 R15 备战后 `status.round=15`、`charOutputRound=14`，本拍 `status.bossHits` 已空；
  `bossRound` 变 false，输出卡回退到 R14 的 `charOutput` 总表，于是 15 行全出、9 行被标成
  「联防」，`up=0` 还把上一场首领的「对领袖」降成了「合计」。最终结算那拍（state 7）同样
  会落到这条回退上。
- `records.bossHits` 仍保有 R14（结算后也有 R15）的上行，按显示回合取即可；
  这不是缺数据，而是 `live()` 只认本拍 `status.bossHits`。
- ADR-0123 / ADR-0145 原先允许实况卡保留联防行并标「联防」；ADR-0129 又把联防阶段
  （state 5）整张卡隐藏。结合 2026-12-15 的反馈，实况卡统一为**只画自己的干员**，
  不依赖阶段，也不再把队友行放进合计 / 占比。

## 2. Interface 与规则

- `LiveOutputRow` 去掉 `ally`；`LiveProjection` 增加
  `otherRows: number`（这一拍被过滤掉的队友行数；首领上行模式为 0）。
- 非首领输出卡：
  - `field = selfFieldChars(records, 显示回合, self)`，`others = otherFieldChars(...)`；
  - 只保留 `field.get(charId) > 0` 或「认不出属于任何队友」的行；`field` 为空时不过滤；
  - `total` / `liveOutputTotal` / 每行 `pct` 按过滤后的行重算；
  - 召唤物 / 装置仍按原键保留（不在任何人的布阵里，不会被队友集合命中）。
- 首领上行：
  - 若 `status.round === 显示回合` 且本拍 `status.bossHits` 非空 → 用本拍上行；
  - 否则取 `records.bossHits.filter(h => h.round === 显示回合)`；
  - `hitRound` 跟着选中的那份走，`instOwner` 用 `hitRound` 的布阵做实例反查；
  - `bossHitMine` / `bossOutputRows` / 榜单拆分都基于这份选中的上行；仍只画自己。
- 显示回合仍是 `charOutputRound || status.round`：备战 / 结算显示上一场，只是上一场是首领
  时继续按「对领袖」画，不再退回总表。

## 3. 迁移

- `src/hudOutput.ts`：上行来源回退、实例表按 `hitRound`、过滤队友行、去掉 `ally`、
  返回 `otherRows`。
- `src/components/HudApp.vue`：去掉「联防」模板与 `.bd-ally` 样式；`[output-ui]` 诊断改记
  `other=`，watch 依赖加入 `otherRows`。
- `scripts/verify_hud.mjs`：实况用例改为只留自己（`otherRows` 与分母断言），
  新增「上一场是首领时备战 / 结算仍守住上行」与「结算拍仍守住最后一回合上行」两个 fixture。
- 文档：ADR-0123 / ADR-0145 / ADR-0204 加注，结构总览补输出口径。

## 4. 验证

- `pnpm verify`：**326 项断言全部通过**。
- `cargo test --lib --manifest-path src-tauri/Cargo.toml`：**159 passed，2 ignored**。
- `pnpm docs:check`、`pnpm type`、`pnpm build`：通过。

## 5. 后果

- 实况输出卡不再出现「联防」行；行数、合计、占比都只算自己的干员。
- R14→R15 备战、final settle 等上一场是首领的时段，输出卡保持「对领袖」上行模式；不会
  因本拍 `status.bossHits` 清空而掉进总表。
- 过滤依赖布阵里的「队友场上」信息；布阵还没读到（`field=null`）时不会误删任何行。
  旧存档没有 `records.bossHits` 时仍会退回 `charOutput` 总表。
- Rust 侧无需改动；`records.bossHits` 已经由 `RecBook` 按回合保留。

## 6. 相关 ADR

ADR-0123（输出统计只认自己那条）、ADR-0128（视角与联防行）、ADR-0129（联防阶段隐藏
输出卡）、ADR-0145（记录页只留自己）、ADR-0204（伤害累加与首领来源）、ADR-0210（输出投影）、
ADR-0215（验证 fixture）。
