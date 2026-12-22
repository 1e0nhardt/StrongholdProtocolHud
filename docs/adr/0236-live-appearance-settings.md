# ADR-0236：实况窗外观设置 —— 四级字体、文字透明度与卡片底色

> **决定**：设置浮窗在「实况窗卡片」之前新增「实况窗外观」组。字体沿用现有四级
> （标题 / 主数值 / 正文 / 辅助小字），每级各调字号（80%–200%，默认 100%）与
> 文字透明度（0%–100%，默认 100%）；卡片可调底色（默认 `#0A0B0D`）、底色不透明度
> （默认 62%）、显示方式（薄底 / 线框 / 无底，默认薄底）。配置存
> `config.liveAppearance`，只作用于桌面实况窗主看板；默认值等于现状，信息窗 /
> OBS 浏览器源 / 详情卡不受影响。文字颜色与实时拖动见 ADR-0237；信息密度一项
> 已由 ADR-0238 删除。

## 1. 背景与范围

用户 2026-12-23 确认设置项：字号与字体透明度都要可调，并按实况窗现有的字体分级
划分；卡片底色、不透明度可调；卡片显示方式按薄底 / 线框 / 无底理解；字号范围先
提到 200%。预览图是 `.dev/live-appearance-preview/` 的两张静态设计稿（不入库）。

范围只到**桌面实况窗主看板**（`hud`，非 OBS）。信息窗、OBS 浏览器源和点开的
敌人详情 / 悬停图表仍按原样；OBS 的 340×1200 固定版式由 ADR-0227 / 0229 / 0231
单独管，不跟随这些设置。

## 2. 配置形状

`config.liveAppearance` 是一份前端拥有的对象（Rust `Config.live_appearance: Value`）：

```json
{
  "fontScale": { "title": 1, "main": 1, "body": 1, "aux": 1 },
  "textOpacity": { "title": 1, "main": 1, "body": 1, "aux": 1 },
  "cardColor": "#0a0b0d",
  "cardOpacity": 0.62,
  "cardStyle": "filled"
}
```

- 缺省 / `null` / 字段缺失 / 越界 / 不认识的枚举值都由 `src/liveAppearance.ts`
  的 `normalizeLiveAppearance()` 回落：字号 `0.8–2`，文字透明度与底色不透明度
  `0–1`，颜色只认 `#RRGGBB`，`cardStyle` ∈ `filled | outline | bare`。
- 写入口是新补丁命令 `save_live_appearance`（Rust 落盘 + `emit "live-appearance"`），
  信息窗设置页先改自己那份 `config` 再 invokes；实况窗靠广播改自己那份。
  `save_config` 的 keep 加上 `live_appearance`，别的窗口整份保存不会抹掉它；
  Rust `Config::default()` 是 `Value::Null`，老配置自动落到默认外观。
- OBS 快照的 `config_value()` 不带 `liveAppearance`（页面按 `null` 走默认），
  且外观变量只在 `IS_LIVE && !IS_OBS` 的根节点上挂。

## 3. 四级字体（沿用现有分级，不新造字阶）

| 分级 | 现有字号 / 字重 | 实况窗里的范围 | 字号变量 |
|---|---|---|---|
| 标题 `title` | 9–10px · 600 | 块头、`可用 / 禁用` 切换、分组名、分段标题 | `--lv-fs-title` |
| 主数值 `main` | 10–12.5px · 600–700 | `14/16` 计数、`×N`、四维值、伤害值、悬赏字形 | `--lv-fs-main` |
| 正文 `body` | 9.5–11px · 400–600 | 首领 / 敌人 / 干员名、列表行、空态行 | `--lv-fs-body` |
| 辅助小字 `aux` | 8–9.5px · 400–500 | 属性标签、攻击性、百分比、分母、角标、盟约名 | `--lv-fs-aux` |

- 每档的字号以 **当前尺寸为 100%**，用倍率（`calc(原 px * var(--lv-fs-*))`）缩放；
  同一档里本来就有的大小差（如标题 9px 与 10px）保留比例，不统一拉成同一个 px。
- 文字透明度走 `-webkit-text-fill-color: color-mix(in srgb, currentColor
  var(--lv-op-*), transparent)`：改的是字形填充的 alpha，不动元素 `color`（状态色
  照旧）、不动背景 / 边框 / 图标 / 头像，也不把同一元素里嵌套的别的档文字带淡。
- 字号滑杆 80%–200%、文字透明度 0%–100%，步进 1%，显示整数百分比；默认都是 100%。
- 超大字号时给版面让路：`.st-cards` / `.bounty-grid` 的列下限随正文倍率增长（过大时
  自动退为单列）、`.bond-items` 的列宽随辅助小字倍率增长、`.st-stats` 的列下限
  随主数值倍率增长、`.st-bosses.two .st-boss-stats` 过大时也自动退成一列、
  `.st-bh` 允许换行。默认 100% 时这些规则与原版式一致，不改变当前观感。

## 4. 卡片外观

- **卡片底色**：颜色选择器（`#RRGGBB`，默认 `#0a0b0d`）+ **底色不透明度**（0–100%，
  默认 62%）。作用于外层信息块（`.st-block` / `.hud-bonds` / `.hud-bounty`）的底色 —
  默认的 0.62 就是现有 `rgba(10, 11, 13, 0.62)`。只换底色，不改文字 / 头像 / 状态色；
  内嵌小卡的淡白底不动（由显示方式决定）。
- **卡片显示方式**：`薄底 filled`（默认，现状）/ `线框 outline`（外层块与内嵌小卡的
  底色透明，保留描边；外层描边提亮到 0.42，状态描边仍优先）/ `无底 bare`（底色与卡片
  描边都透明，保留文字、状态色、分隔线）。`outline` / `bare` 下底色与不透明度两项
  置灰，不生效；保存着的颜色值留着，切回薄底时继续用。
- 外观组尾有「恢复默认」一钮：把整份 `liveAppearance` 写回默认（等价于当前观感）。

## 5. 渲染与验证

- `HudApp.vue` 根节点挂 `v-bind="liveLookBind"`：桌面实况窗时得到 `--lv-fs-*` /
  `--lv-op-*` / `--lv-card-bg` 与 `data-lv-style`；信息窗与 OBS
  不挂这些属性。新增 CSS 全部写成 `.hud.live[data-lv-style] …`，OBS 页不会被命中。
- 实况窗高度沿用 `ResizeObserver → resize_hud` 自动量高；改外观不需要改窗口宽度、
  不重启。设置页与实况窗通过 `live-appearance` 广播同步，写盘沿用补丁命令。
- 验证：`liveAppearance.ts` 的默认值 / 归一化 / 颜色与变量输出行为断言；`verify_hud`
  断正则配置字段与 keep、命令注册与广播、设置页四档 × 双滑杆、颜色 / 不透明度 /
  显示方式 / 恢复默认、根节点属性只在桌面实况窗上挂；`cargo test --lib`；
  `pnpm type` / `pnpm verify` / `pnpm build`；CDP 实机核对设置改后实况窗 DOM 与
  计算样式、底色 / 线框 / 无底、默认值与重启保留。
