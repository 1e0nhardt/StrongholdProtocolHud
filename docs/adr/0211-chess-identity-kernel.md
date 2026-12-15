# ADR-0211：棋子身份抽成 `chessIdentity.ts` 纯内核

> **决定**：棋子身份（`chessId` / 数字 `identifier` → 干员 / 名字 / 等阶 / 道具 / 精锐，含每玩家 DIY）
> 从 `HudApp.vue` 的 `recLook` / `recDiy` / `chessByIdent` adapter 与 `hudRecords.ts` 的 `diyLook`
> 收进新建的纯内核 `src/chessIdentity.ts`：`createChessResolver({ charChesses, trapChesses, operators,
> players })` 建出 resolver，`chessById` / `chessByIdent` / `charName` 三个入口；`RecLook` 删掉
> `chess` 与 `charName`，`playerViewsOf` 与 `hudDebug.dumpOf` 改收 resolver。

## 1. 依据

- 同一套「棋子 → 干员」规则有三份实现：`HudApp` 的 `recLook` + `recDiy` + `chessByIdent` adapter、
  `hudRecords.diyLook`、`hudDebug` 里取名字的 `look.chess`。连基名归属规则都不同：`HudApp` 用
  `/_[a-z]$/i` 去尾缀，`hudRecords` 用 `/_[ab]$/` 再试 `${base}_a`。
- 当前 428 枚棋子（`charChesses` + `trapChesses`）的 id 全部以 `_a`（226）或 `_b`（202）结尾，
  两种规则在数据上等价；按 `_[ab]$` 统一不会改变行为。
- 身份解析只被 `playerViewsOf`（记录视图）、`hudOutput` 的投影器、`hudDebug` 的转储三处消费；
  模板拿到的都是已经解析好的 `RecChessView`，不直接查表。

## 2. Interface 与规则

- `ChessEntry = { charId: string | null; name: string; tier: number; item: boolean; golden: boolean }`。
- `chessById(chessId, owner)`：未知 id 也返回条目
  `{ charId: null, name: 原 id, tier: 0, item: false, golden: false }`。
- `chessByIdent(ident, owner)`：未知 ident 返回 `{ charId: null, name: \`#${ident}\`, golden: false, tier: 0 }`。
- `charName(charId)`：花名册名；没有 = `null`。
- 静态索引：`chessById` 来自 `charChesses` + `trapChesses`（道具 `item: true`）；`chessByIdent` 沿用现状
  只从 `charChesses` 的 `identifier` 建。花名册先填 `charName`，棋子表里的名字再覆盖（与旧
  `charNameById` 同优先级）。
- 静态 `charId` 有值就以静态数据为准；只有 `charId` 为空的空壳（自选位）才用该玩家的 DIY。
- DIY：`diyBaseKey(id) = id.replace(/_[ab]$/, "")`；模块从 `players[].diy` 抽成每位玩家一份
  「基名 → 真实干员」，squad 键与查询 id 都归一到基名，`_a` 的 squad 能解出板上的 `_b`（也能解
  无后缀 id）。玩家序号 ≤ 0 或没有映射 = 未解析。
- 显示名回退链：`charName(charId)` → 棋子名 → 原 id（DIY 棋子名字缺失时退回棋子名，不编）。
- `ChessResolver` 类型从 `hudOutput.ts` 移到本模块；`hudOutput.ts` 只 `import type`，运行时行为不变。

## 3. 调用方

- `HudApp.vue`：删 `diySlotKey` / `recDiy` / `chessByIdent` / `outputResolver`；新建 `chessResolver`
  computed，`players` 按 `recView` 取本局 `netScene` 或历史 `histFile.netScene`；输出投影的
  `record()` / `live()` 与 `playerViewsOf` 都用它。`recLook` 只剩盟约 / 策略 / 敌人查表；`dumpOf`
  传 `chess: chessResolver`。
- `hudRecords.ts`：`RecLook` 删 `chess` / `charName`，`EMPTY_LOOK` 同步；删 `diyLook`；
  `chessView(c, resolver, owner)` 用 `resolver.chessById(c.id, owner)`，`carrierName` 用同一个
  owner；`playerViewsOf(records, resolver, look, selfIndex)`；`membersByBond` 不动。
- `hudDebug.ts`：`DebugDumpInput` 加可选 `chess?: ChessResolver`；`chessLine` 与每回合名单的棋子名
  按当前玩家序号查。**行为变化**：转储里的 DIY 棋子会显示真实干员名，不再是裸 id（只影响人看的
  转储文本）。
- `hudOutput.ts`：只改类型 import 来源。

## 4. 验证

- `scripts/verify_hud.mjs` 硬 import `chessIdentity.ts` 与 `hudRecords.ts`（失败判红）。
- Resolver 行为断言：静态棋子 / 道具的 `charId` / `name` / `tier` / `item` / `golden`；数字 `ident`
  与未知 ident；`charName` 的优先级；每玩家 DIY（`_a` squad ↔ `_b` 板 ↔ 无后缀）、静态 `charId`
  优先、不同玩家映射不同、无 owner / 未知 id 的回退；名字回退到棋子名。
- `playerViewsOf` 集成断言：普通棋子 + DIY `_b` + 道具（carrier 名）+ 未知 id，两位玩家的同一
  自选位解出不同干员。
- 替换锁 `diyLook` / `myLook` / `recDiy` / `diySlotKey` / `perPlayer?` / `charNameById` 的源码
  正则；Rust、模板、头像断言保留。全量 313 项通过。

## 5. 后果

- 棋子身份只有一条规则、一个 seam；新调用方只学 `ChessResolver`，不再各自叠 DIY 映射或
  重写后缀归一。
- `RecLook` 只剩非棋子查表；记录视图 / 转储 / 输出投影共用同一份 resolver，测试也能穿过
  `playerViewsOf` 这条 interface 断行为。
- `hudOutput.ts` 的 `ChessResolver` 接口（输入/输出）未变，只是类型换了归属与实际实现。
