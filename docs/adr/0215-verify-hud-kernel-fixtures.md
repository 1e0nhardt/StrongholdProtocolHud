# ADR-0215：verify_hud 用 fixture 穿过纯内核接口

> **决定**：`verify_hud.mjs` 顶部 `register` 一个验证侧 TS 解析器
> （`scripts/verify_ts_loader.mjs`），解析 `@kit/*` 与无扩展名相对导入；之后硬 import
> `hudOutput` / `chessIdentity` / `hudRecords` / `liveRounds` / `hudStatus`，用 fixture 断言行 /
> 状态 / 记录视图。源码正则只保留接线、窗口、配置与类型、模板与 CSS、Rust 取数偏移、数据包与
> ADR 存在性。Rust 的 Snapshot / 排期行为由 `cargo test --lib` 守，`verify_hud` 只留模块接线。

## 1. 依据

- 输出投影（ADR-0210）、棋子身份（ADR-0211）与记录视图已有内核；它们的行为应当由调用方同一个
  import 接口证明，而不是靠 `computed` / 变量名的源码形状间接证明。
- `liveRounds.ts` 与 `hudStatus.ts` 的规则（阶段、倒计时、状态行、状态标、回合类型、出怪卡、
  四维异常）此前只在 `verify_hud` 里按源码文本检查。消费方改一个局部名字会红，口径算错反而可能绿。
- Node 能 strip TypeScript 类型，但不会展开 `tsconfig` / Vite 的 `@kit/*` 别名，也不会给
  `./hudModel` 这种无扩展名相对导入补 `.ts`。`liveRounds -> hudModel -> @kit/*` 的值依赖链因此
  不能直接 import。
- Snapshot 生命周期与排期冻结已收进 `snapshot.rs`（ADR-0213）并有 Rust 单测；`verify_hud` 里
  重复源码形状检查既读实现，又与 `cargo test` 分叉。CI 已分别运行 `pnpm verify` 与
  `cargo test --lib`（ADR-0189）。
- 数据依赖的 enemyModel / bondModel 检查与 UI、窗口、命令面、配置 / 类型的源码断言继续保留；
  它们在无数据包 CI 或 fixture 表达不了的不变量上仍有价值。

## 2. Interface 与规则

### 2.1 验证侧 TS 解析器

- `scripts/verify_ts_loader.mjs` 只处理两类 specifier：
  - `@kit/<path>` → `packages/sph-kit/src/<path>`；
  - `./`、`../` 的相对路径，依次尝试原路径、`.ts`、`.tsx`、`/index.ts`。
- 其他 specifier（`node:`、npm 包、Vue 编译器）交回 Node 的下一个 resolver。
- `verify_hud.mjs` 在动态 import 内核之前 `register` 它；生产源码的 import 形状不变。
- 内核 import 都是硬 import：解析 / 加载失败直接让验证失败，不静默跳过。

### 2.2 行为断言

| 领域 | fixture 断言（函数 / 结果） |
|---|---|
| 输出投影 | 既有记录页 / 实况 / 首领段 / 基线断言；治疗剔除法已由 `hudOutput` 的伤害分桶断言证明 |
| 棋子身份 | 既有静态表 + 每玩家 DIY resolver 断言 |
| 记录视图 | `orderBonds`（激活优先、层数降序、未读到层数最后）、`membersByBond`（`bondIds` 去重）、`playerViewsOf` 的激活只看 `chars > 0`、漏怪 `groupEscapes` / `mergeLeakRows` / `leakCountOf` 与 `leakShown` / `leakTop` / `leakRounds` / 悬赏标记、掉线回合过滤、`splitChess` / `fieldGroupsOf` / `equipSlotsOf`（大丑 6、默认 2、槽位补格） |
| 快照 / 状态 | `phaseLabelOf` / `phaseLabelOfLive` / `phaseDetailOf` / `phaseKindOf` / `countdownOf` / `fmtCountdown`、`statusViewOf`、`statusHeadOf`、`liveStatusOf` 的 idle / build / error / scanning / 就绪 / 已连上 / 已结算 / 未提权、`roundTypeOf`（SPECIAL 不投票）、`pickedTypesOf`（正好 3 类）、`autoMarksOf` / `battleSignatureOf`（15 回合齐全）、`compositionOfEntries`、`cardKindsOf` / `roundCardsOf`（排序 / 公式回退 / 0 只丢弃 / 无 `big`）、`enemyStatAnomalyOf`（正常 / 四格对不上 / 读数不成立 / 图鉴缺失） |

### 2.3 源码断言保留范围

源码文本断言只检查 fixture 表达不了的接线与不变量：

- 窗口 / 命令 / 事件 / 配置 / IPC 类型；
- 模板、CSS、图标路径与布局位置；
- Rust 内存取数、偏移、FFI、诊断日志与扫描接线；
- 数据包身份、文件存在、ADR 存在与文档索引；
- 依赖 `public/data` 的 enemyModel / bondModel 检查（保持有数据跑行为、无数据跑源码 / 接线）。

Snapshot / 排期冻结的行为归 `snapshot.rs` 的 Rust 单测：
`verify_hud` 只检查 `apply_schedule` / `frozen_for` 已声明、`memrounds` 已调用
`crate::snapshot::apply_schedule`、ADR-0213 存在。

## 3. 迁移

- 新增 `scripts/verify_ts_loader.mjs`（验证侧 adapter，无生产改动）。
- `scripts/verify_hud.mjs`：
  - 顶部 `register` loader，硬 import `liveRounds.ts` / `hudStatus.ts`，并保留原有的
    `hudOutput` / `chessIdentity` / `hudRecords` import；
  - 记录侧增加漏怪、盟约、掉线、布阵的 fixture 断言；
  - 快照侧增加阶段 / 状态行 / 状态头 / 状态标 / 回合解释 / 出怪卡 / 四维异常的 fixture 断言；
  - 删除或缩减已被这些断言覆盖的源码条款：`groupEscapes` / `mergeLeakRows` / `leakCountOf` /
    `splitChess` / `fieldGroupsOf` / `equipSlotsOf` / `EQUIP_SLOTS_BY_CHAR` / `orderBonds` /
    `membersByBond` / `bondView(chars)` / `bountyKeys` / 掉线过滤 / `big` 字段 /
    `enemyStatAnomalyOf` 的文案与 `cmp(...)` / `DMG_TYPE_ON_SCREEN` / `DMG_TYPE_NAMES` /
    `dmgSplitSuffix` / `s.rounds_seed` / `rounds_frozen`；
  - 把「当前回合权威行只改这一回合」的源码行为检查改成 Snapshot 模块接线检查。
- `docs/adr/0189...` 与 `0213...` 加注，说明验证分工。

## 4. 验证

- `pnpm verify`：**324 项断言全部通过**（原 313 项；新增记录视图 / 快照状态 fixture，移除 /
  改写重复源码条款）。
- `cargo test --lib --manifest-path src-tauri/Cargo.toml`：**159 passed，2 ignored**。
- `pnpm docs:check`、`pnpm type`、`pnpm build`：通过。

## 5. 后果

- 输出 / 身份 / 记录 / 快照状态的口径由 fixture 行为断言守；改内部变量名不再弄红 CI，失败能
  定位到一条规则。
- `verify_hud` 与 `cargo test` 各管一层：JS 纯内核用 fixture，Rust 生命周期 / 排期 / 结算用
  Rust 单测；源码正则退回接线、UI 与不可 import 的 Rust 层。
- 验证脚本依赖 Node 的 TypeScript strip 与 `module.register`（Node 22 起可用）；这是已有
  「verify 直接 import `.ts` 内核」能力的延续。
- 本 ADR 不把所有源码断言都改掉：Rust 内存读取、UI 模板 / CSS、数据依赖的 enemyModel /
  bondModel 仍保留源码检查。

## 6. 相关 ADR

ADR-0189（CI 步骤）、ADR-0210（输出投影）、ADR-0211（棋子身份）、ADR-0213（Snapshot 模块）、
ADR-0043 / 0044（状态与状态块）、ADR-0038 / 0042（回合与抽类）、ADR-0101（四维异常）、
ADR-0107 / 0121（布阵与站位）、ADR-0136 / 0140（伤害分桶）、ADR-0151（盟约激活）、
ADR-0157 / 0158（漏怪合并与悬赏）、ADR-0169（出怪卡两列）。
