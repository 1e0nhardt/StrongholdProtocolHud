# ADR-0245：对局记录保留棋子朝向原值

> **决定**：对局记录的每枚棋子新增 `RecChess.direction`（`ChessPositionInfo.direction` 的**原值**，
> 与 `position` 同表同条读到就记、不过滤）；`-1` = 没读到。记录视图按 `RecChessView.direction`
> 透传，老存档缺这一格按 `-1`。本决定只留存数据，不解释、不排序、不上屏。

## 1. 需求

用户 2026-12-29：「朝向也要保留。」
ADR-0107 只把站位表的 `position` 原值写进 `RecChess.pos`；同一张 `ChessPositionInfo`
还带 `direction`。少了它，以后要按朝向还原布阵 / 画格子，只能再打一局。

## 2. 规则

- `RecChess` 增 `direction: i32`：同一张站位表里 `instId` 对应的 `direction` 原值。
  表里没有这个实例 → `-1`；`position` 的读取、过滤、`posKnown` 自检都不变。
- **原值存，不解释**：不把枚举翻成上 / 右 / 下 / 左，不由 `pos` 推，不参与排序与分排。
  界面不显示，也不参与任何上下场判断。
- 可信度沿用同一张站位表的 `posKnown`：整表自检通过才可拿它下判断；
  `posKnown=false` 时原值仍留在存档里，但与 `pos` 一样只是原始读数。
- 因为挂在 `RecChess` 上，朝向跟着现有的「进战斗后的那一拍锁定」按回合快照走；
  不新开逐拍时间线，也不影响去重（仍是 `(kind, inst)`）。
- 前端类型 `RecChess` / `RecChessView` 带 `direction`；老存档没有这一格时视图补 `-1`，
  与「没读到」同义。`history_list` 摘要不变，只有打开那局的完整 JSON / 详情才有。

## 3. 边界

- 只对改后新落盘的对局生效；**旧存档不回填、不重写**，读出来 `direction = -1`。
- 记录的是每回合锁定的那份棋子表的朝向，不是战斗中单位的实时朝向，也不是敌人的朝向。
- 和 `pos` 一样：站位表没读到 / 该实例不在表里就留 `-1`，不猜。

## 4. 验证

- `cargo test --lib`：新增「朝向原值随布阵入记录并锁定」——`RecBook` 快照 / JSON 都有 `direction`，
  锁定后不被之后备战期的布阵覆盖。
- `scripts/verify_hud.mjs`：源码检查 `direction` 从同一张站位表读原值、写进 `RecChess`；
  记录视图把 `direction` 透传，缺省 `-1`。
- `pnpm type` / `pnpm verify` / `pnpm docs:check`。
- 实机：本次没有可用的对局，下一局落盘后抽一局核对 `rounds[].chess[].direction`
  （应是游戏给的 `Direction` 原值；没读到的行是 `-1`）。

## 5. 相关

- ADR-0107（`pos` 原值 + `posKnown` 自检／分排）——本 ADR 只增补同一行的 `direction`，不改原决定。
