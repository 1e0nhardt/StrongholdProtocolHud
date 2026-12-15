# ADR-0210：输出投影抽成纯内核 `hudOutput.ts`

> **决定**：把 `HudApp.vue` 里记录侧与实况侧的干员输出投影收进新建的纯内核 `src/hudOutput.ts`：
> `createOutputProjection()` 返回投影器，`record(input)` / `live(input)` 两个入口；棋子解析器、`self`、
> `recordOutputTotal` 由调用方每次传入；投影器内部只留跨拍的 `outputGuard` 基线，**每个窗口在
> `<script setup>` 顶层各建一个**。`[output-guard]` 日志由内核以 `diagnostics: string[]` 返回，
> `HudApp.vue` 逐条 `api.logMark`。模板绑定名与返回形状保持原样。

> **注（2026-12-15，ADR-0211）**：`ChessResolver` 类型已移到 `chessIdentity.ts`，`HudApp` 里的
> adapter（由 `chessByIdent` / `recLook` / `recDiy` 组成）换成了 `createChessResolver(...)`；
> 本 ADR 的 `hudOutput.ts` 入口 / 返回形状不变。

## 1. 依据

- ADR-0145 / 0146 / 0159 / 0160 / 0163 / 0176 / 0203 / 0204 的输出口径（只算自己布阵、前三去重、
  同名棋子实例分行、召唤物并回召唤者、DPS 用游戏钟、记录页默认对领袖）全部长在 `HudApp.vue`
  的 computed 与函数里，只能靠 `verify_hud.mjs` 的源码正则守；改名会红，口径错却可能绿。
- `outputGuard` 是跨拍状态 —— 但它原来是 `<script setup>` 顶层对象，**每个窗口各一份**。直接
  搬进 `.ts` 的 module 级变量会让实况窗 / 信息窗共用一份基线，这是行为变化。
- 两条输入线共享行形状、去重与归属解析，拆成两个模块只会在调用方重新拼。

## 2. Interface 与 seam

- `ChessResolver`：`chessById(chessId, owner)`、`chessByIdent(ident, owner)`、`charName(charId)`；
  内核不 import 棋子表 / 花名册 / DIY 数据。
- `record(input)`：输入 `records / self / recordOutputTotal / resolver`，返回
  `bossRoundViews / byRound / bossMode`（现模板的三个 computed 形状）。
- `live(input)`：输入 `status / records / self / resolver`，返回
  `bossDmgRows / bossHitMine / bossRound / liveOutputRows / liveOutputTotal / liveOutputTotalDps /
  liveOutputRound / liveBattleSecs / field / diagnostics`。
- 投影器实例由 `createOutputProjection()` 给出；guard 状态在闭包里，两个窗口（以及测试用例）
  各自一份。
- 副作用（`api.logMark`）与配置（`config.recordOutputTotal`）不在内核：日志以字符串数组返回，
  开关作为入参。

## 3. 搬走 / 留下

- 搬进 `hudOutput.ts`：`bossRoundViews`、`bossOutputByRound`、`recOutputBoss` 的计算，
  `bossDmgRows` / `bossHitRows` / `instOwner` / `bossHitByChar` / `bossHitMine` / `bossRound` /
  `bossOutputRows` / `liveOutputRows` / `liveOutputTotal` / `liveOutputTotalDps` / `liveOutputRound` /
  `liveBattleSecs`、`selfFieldChars` / `otherFieldChars` / `charCopiesOf`、`outputGuard` /
  `ownedRowId` / `guardOutputRows`，以及行内文案的 helper（`battleText` / `recSecs` / `dmgSplit*` /
  `dmgPeakSuffix` / `summonSuffix` / `tokenRowName` / `bossHitSuffix`）。
- 留在 `HudApp.vue`：`bossDmgList`（≤8 截取）、`bossHpDonePct`、`bossDmgHp` / `bossDmgRound`、
  `liveOutputLabel`、`outputScopeTip`、静态 tip、`bossServerMine`、`inHelpBattle`、数值切换
  `liveMetric` / `bossMetric`；`chessByIdent` 保留为静态索引，和 `recLook` / `recDiy` 组成
  `ChessResolver` adapter。`HudApp` 仍然只建一个 `recordProjection` / 一个 `liveProjection`，
  其余 computed 从它们取 —— 保证 guard 每拍只推进一次、诊断只生成一次。
- `[output-ui]` 诊断 watch 改用投影结果里的 `field`。

## 4. 验证

- `scripts/verify_hud.mjs` 直接 import `src/hudOutput.ts`（import 失败判红，不静默跳过），
  以最小 `Records` / `LiveStatus` fixture + 假 resolver 断言：记录侧只留己方、`bossHits` 默认对领袖、
  回退总输出、老存档 `damagePairs`、14/15 过滤、召唤物尾巴、伤害分桶剔治疗、单次最高、`×N`；
  首领段前三、同名实例靠上行实例号分行、占比与 DPS；实况侧前三去重、实例匹配、首领回合走上行、
  `#inst` 兜底、回合基线的建基线 / 收紧 / 按住 / 召唤物放行、诊断只写一次、两个投影器实例互不影响。
- 原来锁在这些 computed 写法 / 符号名上的源码正则换成上述行为断言；Rust、模板与接线断言保留。
  全量 310 项通过。

## 5. 后果

- 输出口径的改动落在 `hudOutput.ts`，测试与调用方走同一条 interface；`HudApp.vue` 不再承担
  领域规则，行数从 11,302 降到约 10,500。
- 以后抽棋子身份 resolver（架构评审第 4 张卡）时，只需把 `HudApp` 里的 adapter 换掉，
  `hudOutput.ts` 的 interface 不动。
