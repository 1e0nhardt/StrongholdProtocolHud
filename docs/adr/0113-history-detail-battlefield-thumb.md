# ADR-0113：历史详情头的战场用底图缩略图表示，放在首领 / 特训右侧

> **决定**：对局历史详情头里的「战场 #NN」文字改成一枚**战场底图缩略图**（常规场地，
> `fields.index === 1`，910 × 512），放在首领 / 隐藏首领与特训类型 chips 的右侧；
> 只有拿不到图时才退回「战场 #NN」文字。

- 相关：ADR-0109（详情头重做） · ADR-0110（种子下线 / 首领徽记） · ADR-0071（底图 / 标定用的同一套图）

## 1. 需求

用户 2026-12-06：「记录详情里，战场用对应的图表示，放在 boss 和敌人类型右侧。」

此前详情头末行是 `战场 #11 · 终极模拟 · 4 人 · 15 回合 · 漏 72+`；编号对人没有画面感，
而「确认本局信息」页本来就用一张地图给人认战场。

## 2. 决定

### 2.1 用哪张图

`autochess_stage_images.json` 每张战场有 3 个场地（常规 / 联防 / 最终领袖）。历史条目取
**常规场地**（`fields.index === 1`，回合 1–13 那张）—— 与游戏「确认本局信息」页右上角的
「本局地图」同一张，也避开「最终领袖场地只框到半张棋盘」的问题（ADR-0071 §边界）。

图片路径就是现成的 `public/stage-act3/<file>.webp`（`stages` 数据挂载时已读，历史页不新增请求类型）。

### 2.2 版式

```text
┌ 12-06 05:27 – 06:16   [结算]   49 分钟                         [删除]
│ [首领] 矩兽   [隐藏首领] 假想敌：胄                    ┌──────────────┐
│ [类型] 复苏   [类型] 元素   [类型] 隐匿                │  战场11 底图  │
│                                                        └──────────────┘
│ 终极模拟 · 4 人 · 15 回合 · 漏 72+
└
```

- `.rdh-body` 是两栏 flex：左 `.rdh-left` = 首领 / 隐藏首领 facts + 特训 chips（可换行），
  右 `.rdh-map` = 缩略图；
- 缩略图宽 `clamp(96px, 26%, 140px)`（560 宽时约 140×79，320 宽时约 96×54），保持 910 : 512 比例；
- 圆角 6px + 1px `--ia-line-2` 描边，`object-fit: cover`；
- `title` 写「战场11 · 常规场地（回合 1–13）」，图本身不再叠编号字；
- 末行只剩模式与规模；**没有图时**（战场未读到 / 清单缺项）才把「战场 #NN」写回末行。

## 3. 边界

1. **只动历史详情头**：本局记录板、内存转储、路线覆盖层里的底图用法不变；
2. **不是实时地图**：缩略图只回答「这局是哪张图」，不带这一局的布阵 / 路线；
3. **不新增数据请求**：`stages`（`autochess_stage_images.json`）原本就随 `loadData` 读入，
   历史详情只是按 `battlefieldNo` 查表；
4. **缺图不编**：查不到战场或清单缺项时退回编号文字，不拿别的战场顶替；
5. **不可点**：缩略图只作识别，不加放大 / 跳转（窗口 `focusable:false` 的一贯口径）。

## 4. 验证

- `scripts/verify_hud.mjs`：详情头断言补 `class="rdh-map"`；新增一条：`.rdh-body` 里
  `.rdh-left` 之后跟 `.rdh-map`，`histField` 取 `f.index === 1`，路径是
  `/stage-act3/${histField.value.file}`；
- `pnpm type` + `pnpm verify` 通过；
- 浏览器预览（560 宽、真实记录）核对：`#11` 那局显示 `m11-1.webp` 缩略图，首领 / 特训在左、
  图在右，末行不再写战场编号；把 `battlefieldNo` 抹掉时退回归属文字。

## 5. 改到的文件

- `src/components/HudApp.vue`：新增 `histField` / `histFieldUrl` / `histFieldLabel`；详情头改为
  `.rdh-body`（左 facts + types，右 `.rdh-map`）；`histMetaLine` 仅在无图时补战场编号
- `scripts/verify_hud.mjs`：详情头两条断言（含 `.rdh-map` 与常规场地 index 1）
- `docs/adr/0109-history-navigation-and-list-redesign.md` / `0110-history-seed-and-boss-glyph.md`：
  顶部标注本篇改动
