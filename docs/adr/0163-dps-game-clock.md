# ADR-0163：DPS 与战斗时长改用游戏内钟（`s_fixedPlayTime`）

> **决定**：每回合另记一份**游戏内时长** `RecRound.gameSecs`，来源是 `BattleController` 的静态字段
> `s_fixedPlayTime`（32.32 定点，秒）；记录页与实况窗的 DPS 分母、以及「战斗 m:ss」都改用它。
> `RecRound.battleSecs` 保留为**真实秒**（`m_realPlayTime`），只作诊断，不再进 DPS。

## 1. 为什么改

ADR-0160 把 `m_realPlayTime` 当成了「游戏时钟」，但它累加的是
`Time.unscaledDeltaTime` —— 这是**真实秒**，不跟倍速走。2026-12-11 01:53 那局实测：

```
[battle] R15 结束 倍速档 1 游戏钟 84.27s 实时钟 54.35s 实测倍率 1.55x
```

- `m_realPlayTime` = 54.35 s（真实）；
- `s_fixedPlayTime` = 84.27 s（游戏内，约 1.55 倍）；
- 用真实秒当 DPS 分母，Boss 战会**偏高约 1.55 倍**。

## 2. 游戏内钟

反汇编 11-24 构建：

- `BattleController.Update`（`0x0066BB50`）里 `m_realPlayTime += Time.unscaledDeltaTime`；
- `get_fixedPlayTime`（`0x00679230`）返回静态字段块 `+0x18` 的 FP；
- `FP` 是 32.32 定点（`FP.ToFloat` 乘 `2^-32`），所以秒数 = `raw / 2^32`；
- 静态字段块 = `Il2CppClass* @对象头 → +0xB8（static_fields）`。

```text
game_secs(round) = 每段取 max(s_fixedPlayTime)，切段规则与 ADR-0162 相同
DPS(干员)        = 该场总输出 / game_secs(round)
```

## 3. 同实例跨回合与同回合复位

2026-12-11 01:53 那局整局是**同一个** `BattleController`（`0x43D89D960`）。ADR-0162 只按地址
分段，导致 R2–R15 的 `battleSecs` 全是 null、R1 一直取全局最大。现在同一实例里再加两条：

- 回合变了、但旧钟还在涨 → 旧钟尾巴仍归**上一回合**；
- 钟回落（`t + 0.5 < last` 或 `t < 1.0`）→ 切到新回合；
- **同一回合里**钟回落 = 真正开打（之前是备战 / 入场），丢掉复位前的值，从复位值重新起算
  —— 否则「长备战 + 短战斗」会把备战时长记成战斗时长；
- 游戏钟与真实钟用同一组段，两个都按回落切。

## 4. 界面与落盘

- `RecRound.gameSecs`（camelCase）落盘；老存档没有这一格；
- 记录页 R14/R15 段头 `· 战斗时长 129秒`（ADR-0166 起）、回合悬停、干员 DPS、总 DPS 全用 `gameSecs`；
- 实况窗输出卡：`LiveStatus.gameSecs`，DPS 分母优先用它；
- 老存档 / 读不到游戏钟 → 退回 `battleSecs`（行为与 ADR-0160 相同，只是数值偏大）。

## 5. 边界

- `s_fixedPlayTime` 读不到（静态字段偏移变化 / 非战斗）→ 记 null，DPS 显示 `—`；
- 老存档不能补 `gameSecs`（没有这一格），只能继续用真实秒；
- 游戏钟与真实钟理论上同一段；若只读到其中一个，另一个按 0 处理，不拿它俩互相推算。

## 6. 验收

`cargo test --lib`：`同一战斗实例跨回合按钟回落切段`、`同一回合钟回落丢掉备战段`
（真实钟 + 游戏钟一起切）、`每回合商店等级序列化成_camel_case` 断言 `gameSecs`；
`pnpm verify` 钉住 `game_secs` / `gameSecs` / `s_fixedPlayTime` / DPS 分母。
