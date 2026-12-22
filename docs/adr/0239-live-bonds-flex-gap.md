# ADR-0239：实况窗盟约改为固定宽度流式换行 + 可调间隔

> **决定**：桌面实况窗的盟约区不再用六等分列，改成**固定宽度、可调固定间隔**的流式
> 排布：格子宽 = `32px × 辅助小字倍率`，横向 / 纵向间隔共用新增的
> `config.liveAppearance.bondGap`（0–20px，默认 3px，设置页「盟约间隔」滑杆）。
> 一行能放几个放几个，放不下自动换行，末行左对齐、右侧留空。ADR-0238 的六列
> `auto-fill` 规则与 `gap: 6px 3px` 由本 ADR 取代；信息密度删除、OBS 源自身的六列
> （ADR-0229）仍照旧。

## 1. 排布

- `.hud.live[data-lv-style] .bond-items` 改为 `display: flex; flex-wrap: wrap;
  justify-content: flex-start; align-content: flex-start; gap: var(--lv-bond-gap)`，
  不再有 `grid-template-columns`。
- `.bond` 用 `flex: 0 0 calc(32px * var(--lv-fs-aux)); width: calc(32px × 辅助小字倍率)`，
  格子宽度固定不再被 `1fr` 拉伸；字号放大时格宽按同一倍率放大。默认 320 宽、间隔 3px
  时 8 个盟约刚好吃一行；间隔拉大或字号变大后行内数量自然减少、多的换到下一行，
  不设 6 个上限、不把最后的格子拉宽。
- 间距是**一个**数值同时作用于行间距与列间距（与原来 `.bond-items { gap: 3px }`
  的单值口径一致）。`bondGap` 默认 3（原值）、范围 0–20px、步进 1px；缺省 / 非法值
  回落 3。样式由根节点 CSS 变量 `--lv-bond-gap` 下发（`liveAppearanceCssVars()` 多
  输出一项）。
- 设置页「实况窗外观」组在「卡片显示方式」下面新增一枚「盟约间隔」滑杆（0–20px），
  监听 `@input`，拖动时和其它外观滑杆一样即时写本地配置、合并写盘并广播。

## 2. 范围

- 只改桌面实况窗（`hud`，非 OBS）的盟约网格；信息窗、历史详情盟约盘与 OBS 浏览器源
  `.obs-live` 的 `repeat(6, minmax(0, 1fr))` 不动。
- 盟约圆盘 / 名字的桌面基准尺寸（26px / 8px）仍由原来的辅助小字档缩放；不套 OBS 的
  34px / 11px 放大档。

## 3. 验证

- `liveAppearance`：默认 `bondGap = 3`、范围常量 0 / 20；归一化把越界值夹紧；
  `liveAppearanceCssVars()` 输出 `--lv-bond-gap: 7px` 等；旧配置无该字段时回落 3。
- `verify_hud`：`bondGap` 默认 / 范围 / CSS 变量；设置页「盟约间隔」滑杆的
  `@input` 与 `setLiveBondGap`；CSS 里 `.bond-items` 为 flex + wrap + gap 变量，
  `.bond` 的 flex-basis 随 `--lv-fs-aux` 固定，旧的六列公式不在。
- CDP / 静态样张：默认 320 宽 8 个盟约排一行；把间隔调到 20px 后每行数量减少并按行
  左对齐换行，末行右侧留空；设置页滑杆拖动即时生效、重启保留 `bondGap`。
