# ADR-0121：历史记录里的首领标签可点进详情，详情页单开「卫戍数据」区

> **决定**：① 对局记录顶部的 R14 / R15 段头**保持原样**（`R14 · 领袖总生命 2496w`，那个数是面板百分比的分母）；② **历史记录详情的第一块**（时间 / 结果 / 本局首领 / 隐藏首领那一行）里两枚首领标签改成**按钮**，点它打开这只首领的敌人详情；③ 标签里的图从 `BossGlyph` 换成和图鉴行同一套**敌人头像**（18px、`object-fit: cover`、flex 居中），解决「图标比文字偏上」；④ 敌人详情页对首领单开一块「卫戍数据」。

## 1. 段头与可点目标

对局记录顶部 R14 / R15 的段头保持 R{回合} · 领袖总生命 {值}：那个数是榜单百分比的分母，
留在段头是为了看榜时不用跳出上下文。**可点的是历史记录详情第一块里的两枚首领标签**
（本局首领 / 隐藏首领），点它打开这只首领的敌人详情；段头本身不带点击。

## 2. 历史记录第一块的两个首领标签

```
[时间] – [结束] [结果] [时长]           [删除]
┌────────────────────────────────────────┐
│ [头像]赤刃明霄陈   [头像]隐秘核心首领   │  ← 两枚都是按钮，点开 → 敌人详情
│ [特训 chip × N]              [战场缩略图]│
└────────────────────────────────────────┘
```

- 名字来路不变（`histMatch.bossId` / `histMatch.hiddenBossId` → `bossEnemyMap[bossId].enemyId` → 图鉴名）；
  新加 `histBossEnemyId` / `histHiddenEnemyId` 两个 computed，查不到 id 时按钮 `disabled`（不假装能点）。
- 点击走现成入口 `openDetail(enemyId, "dex")`；信息窗里就有详情遮罩，不需要切页。
- **头像与图鉴行同处理**：`EnemyAvatar` + `rdh-fact-img`（18×18、`display:block`、`border-radius:4px`、
  `object-fit:cover`），外层 chip 是 `inline-flex; align-items:center` —— 之前用 `BossGlyph` 时图形按
  包围盒裁切，视觉重心偏上，跟文字对不齐（用户 2026-12-07：「有点偏上」）。查不到图鉴 id 时才退回 `BossGlyph`。

## 3. 详情页的「卫戍数据」区

位置：顶部信息框下面、能力上面，**只有首领才有**（`garrisonOf()` 查不到就整块不画）。
内容就是**各难度模式的表值，只要生命**：

| 难度 | 键（`bloodDataDict`） |
|---|---|
| 标准 | `mode_multi_funny` |
| 险境 | `mode_multi_normal` |
| 绝境 | `mode_multi_hard` |
| 终极 | `mode_multi_abyss` |

- 四档**排成一行**（用户 2026-12-07：「生命只有四档，一行就够了」），**本局那一档描金**（按内存 `modeId` 对）；
- 四列并排写不下逗号全量，这四格按**万**缩写（`655.5万`），悬停里也不改口径；
- 表里缺的档写 `—`，不猜；
- 单人模式（`mode_single_1..20`）不列：HUD 只记录多人局；
- 图鉴原值（`levels[].maxHp`）仍在「级别 N」页签里，不混进这一块。

## 4. 改到的文件

- `src/types.ts`：`GarrisonInfo`
- `src/components/HudApp.vue`：`garrisonOf()`、`histBossEnemyId` / `histHiddenEnemyId`、
  历史第一块两枚首领标签改成按钮（含 `rdh-fact-btn` / `rdh-fact-img` 样式）、`EnemySheet` 传 `:garrison`
- `src/components/EnemySheet.vue`：`garrison` prop、`garrisonTiers`、「卫戍数据」块与样式
- `scripts/verify_hud.mjs`：断言（历史首领标签是按钮 + `卫戍数据` 区 + `GarrisonInfo`）
