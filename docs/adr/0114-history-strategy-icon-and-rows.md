# ADR-0114：历史条目的策略改成图标，首领与特训各占一行

> **决定**：历史列表里「我的策略 XX」这行文字删掉，改成该策略的**客户端卡面图标**
> （`Band.bandIconId` → `public/ui/autochess/band/<id>.png`），放在首领 / 特训的右侧；
> 首领（含隐藏）与特训类型**各占一行**，特训类型图标从 13px 放大到 18px。

- 相关：ADR-0111（列表条目精简） · ADR-0110（首领徽记 / 去「隐秘」） · ADR-0109（历史列表重做）

## 1. 需求

用户 2026-12-06：「历史记录条目里『我的策略 xx』改为用对应图标放到 boss 和敌人右边，另外
Boss 和敌人各占一行，敌人的图标也大一点。」

上一版一行是「时间 │ 我的策略 望 │ 删除」+ 一排混合的「首领 / 隐藏首领 / 三类特训」chips，
策略仍要读文字，首领与特训也挤在同一排。

## 2. 决定

### 2.1 版式

```text
┌ 05:27                                                   [删除]
│ [首领徽记] 矩兽    [隐藏首领徽记] 假想敌：胄          ┌────┐
│ [类型] 复苏   [类型] 元素   [类型] 隐匿              │策略│
└                                                      └────┘
```

- 第一行：时间 + 删除（右上角，两击确认）；
- 第二行：首领 / 隐藏首领（`BossGlyph` + 名字）；
- 第三行：三类特训（`HudIcon kind="type"`，**18px**，原来是 13px）；
- 右侧一枚 56×56 的**圆形策略头像**，`align-items: center` 跨在第二 / 第三行右端；
- 策略图标 `title` =「我的策略：望」/「我的策略未读到」，不再显示策略名文字。

### 2.2 策略图标从哪来

`autochess_bands.json` 每条策略都有 `bandIconId`（`icon_wang` / `icon_ducklord` …），
客户端 `ui/autochess` 包里是对应的 180×180 策略卡面。这批图**不在** `public/ui/autochess/
_manifest.json` 的 kind 里（那份台账由旧仓图标脚本生成，只含 bond / boss / type / item 等），
所以：

- 新增 `BandIcon.vue`：按 `/ui/autochess/band/<bandIconId>.png` 直接读，`@error` 或没有 id 时
  退成策略名首字（圆角方块 + `title`），绝不显示破图；
- **dev 下用 `/public/ui/autochess/band/...`**：Vite 启动时会缓存 `public/` 的目录列表，后加进去的
  文件走 `/ui/...` 会回 `index.html`；`/public/...` 由 Vite 的源目录直出，新文件立即可用，
  不用重启 dev server。构建后 `public` 铺到站点根，走 `/ui/...`；
- 61 张卡面从旧仓 `assets/art/autochess-ui`（`.data/art-build/autochess-ui`）复制到
  `public/ui/autochess/band/`（public 不入库，数据包重导时按同目录带上即可）；
- 图标按圆形（`border-radius: 50%`）、`object-fit: cover` 展示，56×56；**直接放原图，不加滤镜 /
  调色**。卡面本身偏暗、带青色高光，垫信息窗的暗底（`--ia-raise`）+ 1px 细描边就够了；
  之前那版 `brightness(1.65) …` 会发光，`brightness(1.08) + saturate(0.72)` 又过于人工，
  原图在暗底上反而最自然（用户 2026-12-06：「直接放原图效果如何」）。**不铺白底**：白圆在
  深色列表里是一块刺眼的白。卡面自带的 `STRATEGY` 字样被圆形裁掉大半，剩下只是纹理。

### 2.3 数据接线

`HistoryList` 的 `bandOf` 从「id → 名字」改成「id → `{ name, iconId }`」：

```ts
// HudApp
function bandInfoOf(id) {
  const b = bandsFile.value?.bands.find((x) => x.bandId === id);
  return b ? { name: b.bandName, iconId: b.bandIconId || null } : { name: id, iconId: null };
}
```

`myBandOf(m)` 仍从自己那条 brief 的 `band` 取策略 id，只是现在把图标一起交给 `BandIcon`。

## 3. 边界

1. **只动历史列表**：详情头、本局记录卡片、悬赏块里的策略文字都不变；
2. **图标缺失不编**：`BandIcon` 退首字，列表照常可读可点；
3. **不改 `_manifest.json`**：`BandIcon` 直接按文件名读，避免每次数据包重导都被旧台账覆盖；
4. **不新增数据请求**：`bands.json` 原本就随 `loadData` 读入，只多读一张按策略 id 命名的图；
5. **行高变大**：从约 73px 到约 100px（多一排特训），列表滚动仍交给 `.ia-body`（ADR-0112）。

## 4. 验证

- `scripts/verify_hud.mjs`：历史列表断言改为「`BandIcon` + `hist-body` / `hist-facts` /
  `hist-types` + 类型图标 18px + 没有 `hist-strat`」；新增一条 `BandIcon` 断言
  （直接读 `/ui/autochess/band/`、`@error` 退首字、title 带「我的策略：」）；
- `pnpm type` + `pnpm verify` 通过；
- 浏览器预览（560 宽、61 份真实记录）核对：56px 圆形策略头像在右侧、首领与特训各一行、
  类型图标 18px；暗底 + 提亮后人像清晰、没有白块；删掉一张 `band/` 图后该项退成首字圆块，列表不破图。

## 5. 改到的文件

- `src/components/BandIcon.vue`：新增（直接读 band 卡面 + 首字回落）
- `src/components/HistoryList.vue`：删「我的策略」文字与 `.hist-strat`；`bandOf` 改返回
  `{ name, iconId }`；首领 / 特训拆成两行；类型图标 13 → 18；右侧 `BandIcon`
- `src/components/HudApp.vue`：`bandNameOf` → `bandInfoOf`（返回名字 + `bandIconId`）
- `packages/sph-kit/src/dataTypes.ts`：`Band.bandIconId` 注释更新（不再是「只用文字」）
- `public/ui/autochess/band/`：61 张策略卡面（public 不入库）
- `scripts/verify_hud.mjs`：历史列表 + `BandIcon` 断言
- `docs/adr/0111-history-row-minimal.md`：顶部标注本篇改动
