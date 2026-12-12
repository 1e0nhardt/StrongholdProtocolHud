# ADR-0064：标题栏在数据之前挂载，图标台账必须响应式

> **决定**：记录板标题栏（连同自检胶囊和 ✕）不等数据就先画出来，所以图标台账改成 `shallowRef`、`<HudIcon>` 跟着重算；同时标题栏里**只有状态标允许缩**（省略号），标题 / 组件 / 自检 / ✕ 一律 `flex: none` —— 380 宽里谁都不许把退出键挤没。

## 1. 背景

ADR-0062 把标题栏从「`loaded` 之后才画」挪到最外层（自检要在加载失败那一屏也能用）。这带来两个当时没顾上的后果，2026-11-29 用户一眼看到：「退出键的图标怎么没了」。

1. **图标台账是异步读的**（`loadHudIcons()` 抓 `ui/autochess/_manifest.json`），而 `hudIcon()` 原来读的是一个普通 `let table`。标题栏在台账就位**之前**就挂载，`<HudIcon kind="action" name="close">` 的 `computed` 算到 `null` 之后**再也不会重算**（`let` 没有响应式依赖），于是 ✕ 永远空着。数据块里的图标没事，因为它们挂在 `loaded` 之后。
2. **标题栏塞满了**：标题 104 + 组件 39 + 自检 49 + 状态标 61 + ✕（空的时候 12）+ 间距 ≈ 360，正好等于可用宽度。`.chip-btn` 默认 `flex-shrink: 1`，而按钮里那枚图标是 `flex: none` 的 11px，于是按钮被压到 **12×6**，图标被 `overflow` 切掉 —— 屏幕上只剩一道小横线。

## 2. 决定

1. **台账响应式**：`table` / `bondGlyphs` 改 `shallowRef`，`hudIcon()` / `bondGlyphTransform()` 读 `.value`。任何在加载完成前挂上的图标，等表到了自己会出来（`src/autochessUiIcons.ts`）。
2. **标题栏的伸缩预算**：`.hud-title` / `.chip-btn` / `.selfcheck` 都是 `flex: none`；只有 `.chip-tag`（内存扫描状态标）`flex: 0 1 auto; min-width: 0; overflow: hidden; text-overflow: ellipsis` —— 它的文案会变长（「已连上 · R12」），让它先被吃掉。
3. `.chip-tag` 从 `inline-flex` 改成 `inline-block`：flex 容器里的匿名文本节点吃不到 `text-overflow`，省略号得靠块级行盒。

## 3. 后果

1. ✕ 稳定是 23×17（图标 11×11，原色图 `action/close.png`），任何状态标文案下都不会被挤掉。
2. 标题栏里任何新加的图标（不管数据到没到）都不再需要「等一等再挂」这种时序技巧。
3. 以后往标题栏加东西，先想清楚谁缩：目前只有状态标可缩，其余都得是 `flex: none`。

## 4. 验证

- 实机（提权实例 + WebView2 CDP，380 宽）读 DOM：`close` 按钮 23×17、`<img src="ui/autochess/action/close.png">` 11×11 且 `complete=true`（`naturalWidth 20`）、`header.scrollWidth == clientWidth`（不溢出）；标题栏五格宽度 104 / 39 / 49 / 61 / 23。
- 同一实例截图：标题栏 `卫戍协议HUD / 组件 / ●自检 / 等待进局 / ✕`，✕ 可见。
