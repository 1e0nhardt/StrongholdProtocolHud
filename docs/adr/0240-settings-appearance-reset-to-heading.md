# ADR-0240：设置页「实况窗外观」的恢复默认按钮移到组头右侧

> **决定**：把「恢复默认」按钮移到「实况窗外观」组标题的同一行右侧（同组头宽、靠右），
> **删除原来按钮前面的「默认值 = 当前实况窗外观」说明文本**；组尾不再单独占一行。
> 按钮的点击逻辑、`liveAppearance` 配置与默认值都不变。

## 1. 版面

- 组头 `.set-group-head` 一行里：左 `p.set-group-h`「实况窗外观」，右
  `button.set-reset`「恢复默认」；`display:flex; align-items:center;
  justify-content:space-between`，沿用组头上下外边距；`.set-group-h` 在容器内
  margin 清 0，`.set-reset` 继续 `margin-left:auto`。
- 说明文案「默认值 = 当前实况窗外观」从界面删除，`.set-hint` 与
  `.set-appearance-foot` 两条 CSS 一起删；组尾不再多一行空白。

## 2. 验证

- `verify_hud`：`set-group-head` 里「实况窗外观」后紧跟带 `@click="resetLiveAppearance"`
  的 `button.set-reset`（文字「恢复默认」）；`默认值 = 当前实况窗外观`、
  `set-appearance-foot`、`set-hint` 在 HudApp 中一个都不剩；CSS `.set-group-head` 为
  flex / center / space-between。
- `pnpm type`、`pnpm verify`、`pnpm build`、`pnpm smoke`，CDP 核对了按钮在组头右侧、
  点击仍可恢复默认，且组尾没有多余行。
