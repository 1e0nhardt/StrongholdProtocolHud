# ADR-0101：敌人四维的内存读数不上屏 —— 只在异常时写一行 `app.log`

> **决定**：出怪卡 / 首领卡上不再出现「预测值（实测 X）」那种括号，内存转储里也不再摊开这份读数；采样线程照旧跑、照旧写 `enemy-stats/*.jsonl`（2026-12-23 起仅在 debug 构建，ADR-0243），前端只在读数**不成立**或**和图鉴 × 加成对不上**时往 `app.log` 写一行，同一 `(回合, 敌人, 哪几格)` 只写一次。

## 1. 口径

用户 2026-12-06：「敌人四维的内存读数可以不显示了，如果发现有异常值，打印到日志中。」

读数的用途本来只有两个：对表（验证「图鉴 × 模式 × 回合」这套模型），以及发现例外单位。这两个都不需要盯着卡面看：

- **对得上** = 没有信息量 —— 卡面上一串「21350（21350）」只是噪声，还把悬停挤满；
- **对不上** = 有信息量 —— 这种才值得留痕，而且留痕该在日志里，不占版面。

于是：上屏删掉，采样与落盘不动（ADR-0058 §11 那条 `enemy-stats/match-<seed>.jsonl` 是 `scripts/verify_enemy_scale.mjs` 的输入），异常改走 `app.log`。

## 2. 什么算异常

`hudStatus.enemyStatAnomalyOf()` 判两类，两类都写：

| 类 | 判据 | 为什么 |
| --- | --- | --- |
| 读数不成立 | 生命 ≤ 0 或读不到、攻击 < 0、攻击 > 生命、防御 < 0、法抗 ∉ [0, 100]、生命 > 1000 万、图鉴里查不到这只 | 不需要任何预测值，看到就该说。`Attributes` 偏移漂了、拿到半初始化对象、拿到预览体，都先落在这一格 |
| 和图鉴对不上 | 生命 / 攻击 / 防御 / 法抗任一格偏离预测值 | 预测值 = 图鉴白值 × 本回合加成（首领生命取 `bloodDataDict[mode]`，ADR-0041） |

容差：`1` 点或 `0.5%` 取大的那个。定点取整本身就会让读数在 ±1 之间跳（`m_cachedData[0]` 的 7413/7414，ADR-0058 §7），不设绝对容差就会满屏 ±1 的假异常。

**防御 / 法抗也参与对表**：加成表里没有这两行，读数理应等于图鉴值。不等就是「表漏了一项」，正是这类日志该抓的东西。

## 3. 行格式

```
[enemy-stat] R3 隐形术师组长（enemy_1023_jmage_2）· 1 只 · 读数不成立：攻击 5678 > 生命 1234 · 和图鉴对不上：生命 1234 / 预测 6532（-81.1%） · 攻击 5678 / 预测 484（+1073.1%）
```

- 前缀 `[enemy-stat]` 是给 `Select-String` 用的（和 `[bounty-ui]` / `[phase]` 同一套）；
- 名字与 id 都给：名字给人看，id 能直接去 `enemies.json` / jsonl 里对；
- 差值写**百分比**（`-81.1%`）：`87807` 和 `9504` 差几个点看不出来，差多少倍才看得出来；
- 正常情况**一行都不写**。

## 4. 去重与回合

- 去重键是 `(回合, 敌人, 哪几格不对)`：采样 2.5 s 一拍，读数抖 1 点不该再报一次；同一只后来多坏了一格，那是新信息，允许再报。
- 对表用的倍率取自**读数自己的回合**（`enemyStatsRound` → `predictedStatsOf(enemyId, round)`），不是记录板选中的回合 —— 用户翻到别的回合看成员时，`run.round` 已经不是正在打的那一回合了。
- **图鉴没读到就不比**：数据加载完成前每一只都会命中「图鉴里没有这只」，那全是假异常。

## 5. 采样与落盘不动

当时 `memrounds::enemy_stats_start` 仍由 `lib.rs` 的 setup 自动起，发行版也起；**现按 ADR-0243 只在 debug 构建启用**。`enemy_stats_start / stop` 两个命令、`LiveEnemyStat`、`enemy_stats_round / at` 都保留 —— 前端只是不再把读数画到卡上，改用它算异常。

## 6. 验证

`pnpm verify` 四条断言：① 卡片上不再有读数括号（`statWithMemory` / `memStatOf` 已删，悬停里没有「内存实测」）；② `enemyStatAnomalyOf` 两类判据与四格对表都在；③ `predictedStatsOf` 收回合参数、接线用 `enemyStatsRound` 那一份；④ 落盘那条路还在（`enemy-stats` + `verify_enemy_scale.mjs`）。

## 7. 改到的文件

- `src/hudStatus.ts`：删 `memStatOf` / `statWithMemory`；加 `EnemyStatPredicted` / `EnemyStatAnomaly` / `enemyStatAnomalyOf`
- `src/components/HudApp.vue`：`predictedStatsOf`（`statCellsOf` 与异常检查共用一份预测值）、`statAnomalyLogged` + 那个 `watch`、`ENEMY_STATS_DEBUG` → `DEV_BUILD`（现在只给转储页做门禁）
- `src/hudDebug.ts`：删「本回合敌人四维（内存实测 · debug）」那一段
- `scripts/verify_hud.mjs`：四条断言
