# ADR-0238：实况窗外观收口 —— 删除信息密度，盟约网格对齐 OBS 浏览器源

> **修订**：第 2 节的六列等分布局已由 ADR-0239 取代（固定宽度、固定可调间隔、流式
> 换行）；删除信息密度的部分仍有效。

> **决定**：删除 ADR-0236 的「信息密度」（`density` / 标准 / 紧凑）设置：配置、类型、
> 归一化、设置页、CSS 全去掉；旧配置里残留的 `density` 归一化后丢弃。桌面实况窗的
> 盟约网格改成和 OBS 浏览器源（ADR-0229）同一种排法：**一行最多 6 个**、六等分铺满；
> 不满 6 个的末行保持列宽左对齐、右侧留空，不拉伸。桌面自己的字号 / 圆盘大小仍走
> 现有四档，不套用 OBS 的放大档。

## 1. 信息密度删除

- 用户 2026-12-23：「（信息密度）没必要。」——它只是收紧留白，不是精简内容；删掉，避免
  设置里多一个意义不大的开关。
- `LiveAppearance` 去掉 `density`；`LIVE_DENSITIES` / `LIVE_DENSITY_DEFAULT` /
  `setLiveDensity` / 模板里那行按钮 / 根节点 `data-lv-density` / 整段
  `[data-lv-density="compact"]` CSS 全删。
- `normalizeLiveAppearance()` 对旧对象里多余的 `density` 键不作输出（未知字段天然被
  忽略）；`save_live_appearance` 下次写回时就会把它清掉，无需迁移。

## 2. 盟约网格：一行最多 6 个，末行留空

- 桌面实况窗 `.hud.live[data-lv-style] .bond-items`：
  `repeat(auto-fill, minmax(max(calc(16.6667% - 2.5px), calc(34px * var(--lv-fs-aux))), 1fr))`，
  `gap: 6px 3px`。`16.6667% - 2.5px` 是「容器宽减 5 个 3px 列缝再六等分」，所以默认
  （辅助小字 100%）在 260–480 宽下一行都是**恰好最多 6 列**，列宽相等并用满整行；
  末行不足 6 个时 `auto-fill` 保留空轨道，格子保持与上一行同宽、左对齐，右侧留白。
- 辅助小字字号倍率很大时，`34px * var(--lv-fs-aux)` 这个列下限超过「六分之一行宽」，
  列数自然少于 6（3 列 / 4 列……），但每一列仍等宽、末行仍不拉伸，名字不会互相挤压。
  辅助小字 100% 时规则回到上面的 6 列版式。
- OBS 浏览器源（`.obs-live`）原有的 `repeat(6, minmax(0, 1fr))`、圆盘 34 / 名字 11px
  不动；桌面只借它的排法（最多 6 个、六等分、末行留空），圆盘 26 / 名字 8px 仍按
  桌面自己的四档基准走。信息窗与历史详情里的盟约盘不受影响。

## 3. 验证

- `liveAppearance.ts` 默认对象不再含 `density`；旧对象带 `density: "compact"` 归一化
  后输出里也没有这个键。
- `verify_hud`：设置页没有「信息密度」/ `LIVE_DENSITIES` / `setLiveDensity`；根节点
  没有 `data-lv-density`；CSS 没有 `data-lv-density` 规则；`.bond-items` 的六列
  `auto-fill` + `minmax` 公式和 `gap: 6px 3px` 在；OBS 侧的六列规则仍在。
- CDP / 静态样张实测：默认 320 宽下 8 个盟约排成 6 + 2，第二行头两格与第一行同宽
  左对齐、后四个轨道留空；辅助小字倍率放大后列数自动减少且不出界；重启后不出现
  `density`。
