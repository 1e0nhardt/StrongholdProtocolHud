# ADR-0237：实况窗外观补充 —— 四级文字颜色与拖动实时预览

> **决定**：ADR-0236 的四级字体各新增一个可选的文字颜色 `textColor[tier]`
> （`#rrggbb` 或 `null`；默认全 `null` = 原配色）。选色后该级**全部字形**都换成这个颜色
> （仍乘文字透明度），清除后回到实况窗原有的分级 / 状态着色；设置页每级有一枚色块
> 直接显示当前颜色（原配色时显示该级的当前基准色，有自定义色时显示该色；没有色轮 / 渐变），
> 并可一键还原原配色。同时，外观滑杆、
> 卡片宽度滑杆与取色改为 `input` 事件即时写入本地配置并广播，拖动过程中实况窗就跟着变；落盘按
> 「同时最多一个写请求 + 只保留最新待写值」合并，不会每个拖动事件都写一次盘。

## 1. 四级文字颜色

- `liveAppearance.textColor` 是 `Record<LiveFontTier, string | null>`，键仍是
  `title` / `main` / `body` / `aux`。默认 / 缺字段 / 非法值一律 `null`（原配色），
  所以老配置和升级后的观感不变。
- `null` 时 CSS 仍用 `currentColor`（每个元素原有 `color` 照旧：金的、灰的、
  状态高亮都保留）；非 `null` 时根节点的 `--lv-fg-<tier>` 设为该色，四级字形的
  `-webkit-text-fill-color` 改成
  `color-mix(in srgb, var(--lv-fg-<tier>, currentColor) var(--lv-op-<tier>), transparent)`。
  这样文字透明度仍然生效，底色 / 图标 / 头像不受影响。
- 选色是**整档统一**的：选了以后该档所有文字（包括原本描金的状态字）都显示这个颜色；
  点该级色块旁的「↺」只把这一级还原为 `null`（原配色）。组尾「恢复默认」仍一次还原
  全部外观（字号 / 文字透明度 / 颜色 / 卡片）。
- 设置页字体表变成「字体分级 | 字号 | 文字透明度 | 颜色」四列；颜色列是一枚实色小色块
  （原生 `input[type=color]` 盖在上面，和其它取色器一样）。`null` 时色块显示该级当前
  基准色（`LIVE_FONT_COLOR_FALLBACK`：标题 `#625f58` / 主数值 `#eae6da` / 正文
  `#eae6da` / 辅助小字 `#8d8a80`，同时也是取色器初值），选了色显示该实色；悬停标题
  写当前是「原配色」还是 hex。这张表只是色块显示 / 取色器起点，不写进配置、不是
  默认覆盖色 —— `null` 时实况窗仍按原来的逐元素状态色（金 / 灰 / 白）渲染。

## 2. 拖动实时预览与合并写盘

- 外观组的所有滑杆（四级字号、四级文字透明度、底色不透明度）与既有的「卡片宽度」滑杆
  都改监听 `@input`
  而不是只监听 `@change`：拖动每一步都先改本窗口 `config.liveAppearance`，再
  `invoke save_live_appearance`，Rust 立即 `emit "live-appearance"` 给实况窗；
  取色器同样监听 `input`（Windows 取色时跟着变）和 `change`（收尾再次确认）。
- `patchLiveAppearance()` 改成**合并队列**：同一时刻最多一个写请求在飞，期间来的
  更新只覆盖 `liveAppearancePending`（只保留最新一份）；当前写完后若有 pending，
  等约 16ms 再发最新一份。这样不是每个 `input` 都写盘，但实况窗收到的是连续的最新值，
  最终落盘的一定是最后一次操作后的状态。写失败只写一行 `[live-appearance] 存盘失败`
  日志，不回滚本地值（与 `live-layout` 的既有口径一致）。
- 信息窗是写入方，广播回声不再覆盖它自己的本地值（只让桌面实况窗的监听器吃广播）；
  这样连续拖动时，后一次本地修改不会被前一次广播的旧值倒灌。
- 卡片宽度走原来的 `save_live_layout`（落盘 + 广播 + `hud::apply_live_width`
  重摆窗口），也换成同样的合并队列：同一时刻最多一个写请求在飞，期间只保留最新
  `{width, cards}`（卡片显示 / 折叠的写入也走这一条），发完隔约 16ms 发最新一份。
  宽度按 `input` 实时重摆实况窗，不再等松手。

## 3. 验证

- `liveAppearance.ts`：`textColor` 默认全 `null`；合法 hex 保留（小写）、非法值回落
  `null`；`liveAppearanceCssVars()` 对 `null` 输出 `currentColor`、自定义色输出 hex，
  并保留 `--lv-op-*` / `--lv-card-bg`。
- `verify_hud`：Rust / 前端配置同形；四级颜色 input、重置到 `null`、CSS 的
  `--lv-fg-*` 变量与 `color-mix`；外观滑杆 `@input` 而不是仅 `@change`；
  合并队列只保留最新 pending；广播只让桌面实况窗接收。
- CDP 实测：拖动滑杆期间（还没触发 `change`）实况窗根变量的值已经变化；四级颜色
  改 / 还原后计算样式里的 `-webkit-text-fill-color` 跟着变；连续快速改多个控件后
  最终配置是最后一次的值；重启后仍保留自定义值。
