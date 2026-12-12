# ADR-0160：战斗时长改读游戏自己的钟（`m_realPlayTime`），并按它算 DPS

> **决定**：每回合的战斗时长不再用 HUD 的 0.5 s 采样累加，改成读
> `BattleController.m_realPlayTime@0x28C`（游戏自己每帧 `+= delta` 的累计值），在战斗阶段
> 取**最大值**；R14 / R15 的干员 DPS = 该场总输出 ÷ 这个时钟。
>
> ⚠️ **2026-12-11 修正**：换场时旧 `BattleController` 还会多活几拍，取全局最大会把旧钟算进
> 新回合（R15 记成 209 s，实际 148 s）。现在按 **BattleController 地址分段**，见
> [ADR-0162](./0162-battle-clock-segments.md)；本节其余内容仍成立。
>
> ⚠️ **2026-12-11 口径修正**：`m_realPlayTime` 累加的是 `Time.unscaledDeltaTime`，是**真实秒**，
> 不是游戏内时间；DPS 分母已改用 `s_fixedPlayTime`（`RecRound.gameSecs`），见
> [ADR-0163](./0163-dps-game-clock.md)。`battleSecs` 保留为真实时长诊断。

## 1. 为什么（ADR-0159 的 0.5 s 不够）

用户 2026-12-10：「0.5 秒精度有点差。我记这个是想计算 boss 战时，干员的 dps。」

ADR-0159 的墙钟累加有两个误差源：

1. 进入 / 离开战斗只能在下一次 poll 看到 → 起点、终点各 ±0.5 s；
2. HUD 中途启动 / 重扫断读时，起点直接丢掉。

## 2. 游戏自己的钟

反汇编 `BattleController`（11-24 构建）：

- `get_realPlayTime`（`0x0067B390`）直接返回 `[this+0x28C]`（f32）；
- `Update`（`0x0066BB50`）每帧 `m_realPlayTime += Time.unscaledDeltaTime`（`0x0066BDC3` / `0x0066BDDE`）；
- 它就是「这一场从开打到现在」的累计值，**每场一个 BattleController**。

所以：

```text
battle_secs(round) = max(每拍读到的 m_realPlayTime)       // 战斗阶段 state=4/5/6
DPS(干员)          = 该场总输出 / battle_secs(round)
```

- **没有量化误差**：读到的这一拍就是精确的「从开打到现在」；
- **不怕 HUD 中途启动**：值本身是累计的，不依赖我们第一次看到它；
- 结算那一拍还读得到时，取到的就是最终值（精确到游戏帧）。

## 3. 实现

- `w::rd_f32`（新增）：读 4 字节 float；
- `battle_controller(h, center)`：`SelfBattleRoundStatus +0x38 → Scheduler +0x130`，类名收口；
- `battle_play_secs(h, center)`：`bc + 0x28C`（有限且 ≥0 才收）；
- `RecBook.absorb_phase(round, state, clock)`：只在 `4/5/6` 且时钟 > 0 时取最大；
- `RecRound.battleSecs` 改成 **f32 秒**（原来是 i32 墙钟秒）；
- 每回合开打 / 结束各写一行 `[battle] R<n> 开打/结束 游戏时钟 X.XXs`，下一局用日志验证
  时钟是不是每场从 0 开始（若不是，会看到几万秒）。

## 4. 界面

- R14 / R15 段头：`· 战斗 2:47`；
- 「我方干员总输出」每个干员：百分比下面一行 `DPS 1.2w`（悬停写 `DPS 12,345（战斗 2:47）`）；
- 段头总计行：`总输出（含小怪） X · DPS Y`。

## 5. 边界

- 结算那拍如果 `BattleController` 已经销毁，取最后一次读到的值（最多差一拍，约 0.5 s）；
- `m_realPlayTime` 是否每场从 0 起算，用 `[battle]` 日志验证；若发现跨场累计，改成
  「开打首拍记基准、后读值减基准」（仍然没有终点误差，只多一点起点误差）；
- DPS 的分母是**游戏内时间**（`s_fixedPlayTime`，受暂停 / 倍速影响），不是墙钟；见
  [ADR-0163](./0163-dps-game-clock.md)；
- 老存档没有 `battleSecs` → 不画 DPS。

## 6. 验收

`cargo test --lib`：`回合战斗时长取游戏时钟最大值`（备战不算 / 不回退 / 各回合分开）、
`每回合商店等级序列化成_camel_case` 断言 `battleSecs` 为 float；
`pnpm verify` 钉住 `battle_play_secs` / `0x28C` / `battle_secs` 为 f32 / HUD 的
`rec-bd-dps` 与 `DPS`。
