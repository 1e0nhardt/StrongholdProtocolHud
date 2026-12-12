# ADR-0122：敌人页列表保留首领分组（最终领袖 / 隐秘核心）

> **决定**：「敌人」页的列表视图按**分组标题**渲染：`infoEnemyType === "BOSS"` 时分成「最终领袖」与「隐秘核心 · 最终领袖」两段（组内仍按图鉴号排），其它类型只有一个无标题段。

## 1. 问题

图鉴数据里首领本来就分两组（`bossDexGroups`：10 只最终领袖 + 6 只隐秘核心），但那两组只被**拍平**进
`infoEnemyTiles` 用于平铺（格子视图）—— 列表视图把两个组拼成一条长列表，标题没了：

用户 2026-12-07：「首领里的普通 boss 和隐秘核心的分组怎么没了」。

## 2. 做法

- 新增 `infoEnemySections`：BOSS 类型下按 `bossDexGroups` 切成两段（`key` / `title` / `hidden` / `list`），
  非 BOSS 类型返回一个 `title` 为空的分段 —— 列表结构与原来一致，不额外占高度。
- 列表模板改成「外层循环分段、内层循环行」：有 `title` 才画 `<p class="ia-group-h">`，
  隐秘核心那段的标题用强调色（`.hidden`）。
- 平铺（格子）视图不变：那里本来就靠「本局」角标与顺序区分，没有标题位。

## 3. 边界

- 分组只影响**展示顺序与标题**，不改变数据来源（`bossInfoDict` + `bossEnemyMap`）与点击行为（`openDetail(..., "dex")`）。
- 组内排序沿用 `infoEnemyTiles` 已有的「按图鉴号排」（`compareEnemyIndex`），不做二次排序。
- 隐藏首领未揭示时（R15 之前）仍照旧不挂「本局」标记（ADR-0093），但**列表里一直能看到它**——
  这是图鉴页的性质（敌人图鉴本来就该列全），与看板上的「？？？」不是一回事。


## 3.5 列表行的副标题与计数

- 非首领行的副标题写**特训类型短名**（`飞行` / `元素` / `频次` / `隐匿` / `特异` …，来自
  `EnemyTypeOption.short`），不再一律写「特训敌人」—— 用户 2026-12-07：
  「敌人别写『特训敌人』，写对应的特训类型」。
- 列表头部的计数从「N 只敌人」改成「**N 种敌人**」：`infoEnemyTiles` 去重后按图鉴 id 计，
  数的是种类不是只数。

## 4. 改到的文件

- `src/components/HudApp.vue`：`infoEnemySections`、列表模板的分段渲染、`.ia-group-h` 样式
- `scripts/verify_hud.mjs`：断言（`infoEnemySections` + `ia-group-h` + `typeShort` + 「种敌人」）
