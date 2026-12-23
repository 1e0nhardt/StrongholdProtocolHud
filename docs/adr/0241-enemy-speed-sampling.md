# ADR-0241：敌人数值采样增加攻速与移速

> **决定**：`enemy-stats` 自动采样在生命 / 攻击 / 防御 / 法抗之外，同时记录同一 `Attributes`
> 里的**移动速度**（`moveSpeed`）与**攻击速度**（`attackSpeed`）。只扩展现有的诊断落盘，
> 不改上屏数值、预测公式或游戏进程读取范围。

## 1. 为什么

2026-12-23 的卫戍协议调整包含终极模拟的攻速、移速，以及绝境模拟的生命值等改动。
原采样只有四维，能核对生命与攻击，但无法量化攻速、移速，也无法判断它们从哪一回合开始变化。
读取属性数组时攻速、移速本来就在同一组里，不需要加一次扫描或改任何游戏状态。

## 2. 口径

- `moveSpeed`：`Attributes.m_cachedData[6]` 的最终计算值，单位同图鉴的 `moveSpeed`。
  2026-12-23 实测：移速的回合加成只出现在 `m_cachedData`，`m_rawData[6]` 仍是图鉴原值；
- `attackSpeed`：`Attributes.m_rawData[7]`，100 为图鉴基准；
- 采样门槛不变：本回合首次出现且 `hp > 0`；
- 同回合同 id 聚合时仍选 `maxHp` 最大的代表对象，攻速 / 移速与该对象的生命、攻击同取；
- 落盘去重指纹包含这两个值：即使生命 / 攻击不变，只要其中一个变了也会再写一行；
- 旧样本没有这两个字段，按缺失处理；不支持从旧样本补算。

## 3. 验证

- `verify_hud.mjs` 钉住 Rust 的读取、聚合、落盘字段，前端 `LiveEnemyStat` 类型以及现场采样脚本；
- `cargo test --lib`、`pnpm type`、`pnpm verify`；
- 实机采样后检查 `enemy-stats/*.jsonl` 每条新样本都有 `moveSpeed` / `attackSpeed`，并与同回合的
  图鉴基准做倍率比较。`m_cachedData` 会带当场加减速状态，测全局倍率取多数敌人共有的值，
  自带加速 / 减速的单位单列。

## 4. 边界

只写本机 `%APPDATA%\com.arknights.strongholdhud\enemy-stats\`；不上屏，不新增网络请求，
也不把任何倍率写回预测链。预测口径的变更另立 ADR。
