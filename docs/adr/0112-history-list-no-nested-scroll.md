# ADR-0112：历史列表撤掉内层滚动，滚动只走信息窗 `.ia-body`

> **决定**：`.hist-list` 不再设 `max-height` / `overflow-y`，也不再自绘 6px 滚动条；历史列表
> 有多长就多长，滚动的唯一承载者是信息窗的 `.ia-body`（ADR-0092 的规则）。这样 61 局时
> 只有窗口右侧一条滚动条，不会出现「框里滚 + 框外滚」两层。

- 相关：ADR-0092（信息窗壳层，滚动在 `.ia-body`） · ADR-0065（对局历史，原 `max-height: 440px`） · ADR-0111（列表条目精简）

## 1. 问题

用户 2026-12-06：「历史记录的滚动条明显有问题。」

根因不在滚动条样式，而在**滚动容器多了一层**：

- `.hist-list` 还是 ADR-0065 时代「记录块在按内容定高的浮窗里」的写法：
  `max-height: 520px; overflow-y: auto;` + 一套自绘 6px 滚动条；
- 可 ADR-0092 已经把记录块搬进信息窗，并明确「信息窗自己就是滚动容器，里面这几块不再各带
  一个固定高度的滚动区」—— 当时只给 `.dbg-text` / `.dbg-probe` / `.rec-cards-scroll` 加了
  `max-height: none`，`HistoryList.vue` 是子组件，这条规则没盖到它；
- 于是 61 局时列表被锁在 520px 里，只露出约 6 行，内部一条细滚动条贴着内容；外层的 `.ia-body`
  又是另一条。滚轮在列表上滚内层、在列表外滚外层，两层滚动条一粗一细、位置也不一致。

## 2. 决定

`.hist-list` 收成一个纯布局容器：

```css
.hist-list {
  display: flex;
  flex-direction: column;
  gap: 6px;
  min-width: 0;
}
```

- 删掉 `max-height: 520px`、`overflow-y: auto`、`padding-right: 2px`、`scrollbar-width: thin`；
- 删掉 `.hist-list::-webkit-scrollbar` / `::-webkit-scrollbar-thumb`；
- 列表的高度只由内容决定；页面滚动的唯一入口是 `.hud.info > .ia-body`（`overflow-y: auto;
  scrollbar-gutter: stable`，10px 中性细条）；
- 列表底部「共 61 局 · 20.7 MB / 在文件夹中显示」跟着内容走，滚到底才见 —— 与其他 Tab 一致。

## 3. 边界

1. **不新增滚动条样式**：用的是信息窗已有的 `.ia-body` 滚动条；
2. **不改窗口定高 / 尺寸逻辑**：信息窗本来就是固定尺寸 + 正文滚动，本次只是把漏掉的子组件
   并入这条规则；
3. **数据与命令零变化**：列表仍是一次 `history_list`，删除 / 打开目录不变；
4. **320 宽仍然成立**：列表本身不横向滚（行内 flex-wrap 已在 ADR-0109 做过）。

## 4. 验证

- `scripts/verify_hud.mjs` 新增一条断言：`.hist-list` 的 CSS 块里没有 `max-height` / `overflow-y`，
  也没有 `hist-list::-webkit-scrollbar`；同时信息窗 `.ia-body` 仍是 `overflow-y: auto`；
- `pnpm type` + `pnpm verify` 通过；
- 浏览器预览（560 × 900、61 份真实记录）实测：`.hist-list` 的 `max-height` 是 `none`、
  `overflow-y: visible`；整页唯一可滚元素是 `.ia-body`（client 762 / scroll 5061）；
  滚到底 `scrollTop` 4299，最后一局与「共 61 局 · 20.7 MB」footer 都可见。

## 5. 改到的文件

- `src/components/HistoryList.vue`：`.hist-list` 去掉固定高度 / 内层滚动 / 自绘滚动条
- `scripts/verify_hud.mjs`：一条「唯一滚动条」断言
- `docs/adr/0065-match-history.md`：§2.4 的 `max-height: 440px` 口径标注由本篇取代
