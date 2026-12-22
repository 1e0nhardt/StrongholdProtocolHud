# ADR-0235：信息窗退出按钮的二次确认（设置项，默认开启）

> **决定**：设置浮窗在「实况窗卡片」之后新增「信息窗」组：一行「退出按钮」，两档
> 「二次确认 / 直接退出」，默认「二次确认」。默认档下点应用栏的 ✕ 只弹一张确认卡
> （取消 / 确认退出；点卡外或 Esc 也是取消），再点「确认退出」才调 `close_hud`；切到「直接退出」
> 恢复一点即退。配置字段 `infoExitConfirm`（缺省 / 缺失 = `true`）。只改信息窗应用栏的 ✕，
> 不改最小化、托盘退出与 Alt+F4。

## 1. 背景

2026-12-23 用户要求：设置里加一项，管信息窗退出按钮的默认行为，默认需要二次确认。
现状是 ✕ 一点就走 `close_hud` → `app.exit(0)`，误点就直接退出进程。两扇窗都是无边框
WebView，不另开原生弹窗：确认卡画在信息窗自己的 DOM 里。

## 2. 设置项与配置

- 设置浮窗在「实况窗卡片」之后多一组「信息窗」：组头「信息窗」；一行 `.set-row`：
  `退出按钮` + 两枚分段按钮 `.set-seg`：`二次确认` / `直接退出`。
  选中的一档带 `.on` 与 `aria-pressed`，`title` 写对应行为。
- 配置是前端字段 `config.infoExitConfirm: boolean`（Rust `Config.info_exit_confirm: bool`）。
  **缺省或缺失 = true = 二次确认**，只有显式 `false` 才是直接退出。
- 设置页写这个字段走现有的整份 `saveConfig()`（与记录页「我方输出」同一路）；
  `save_config` 的 keep 不动它 —— 它是前端拥有的设置。`configStore.ts` 的 `DEFAULTS`
  写 `infoExitConfirm: true`；Rust `Config::default()` 也写 `true`（`#[serde(default)]`
  的容器级缺省取它，所以老配置没有这一格时也落到二次确认）。

## 3. 点 ✕ 之后

```
点 .ia-winbtn.danger
  ├─ infoExitConfirm === false → close_hud（app.exit(0)）
  └─ 默认（true / 缺失）
       → exitConfirmOpen = true → .exit-mask + .exit-card（role=alertdialog）
           ├─ 「确认退出」→ confirmExitHud() → close_hud（app.exit(0)）
           ├─ 「取消」/ 点卡外 / Esc → cancelExitHud()（只收卡）
```

- 确认卡盖住整个窗口（含应用栏，`z-index: 50` > 设置浮窗的 46），不另开系统窗口、
  不调用阻塞式 `confirm`。
- 取消不改任何状态；点卡外与 Esc 都走同一个 `cancelExitHud`。
- 打开确认卡时把 `hotkeyCapturing` 清掉：设置页里正在录热键时，Esc 应归确认卡。
- 只有信息窗应用栏的 ✕ 走这条。最小化到托盘、托盘菜单「退出」、信息窗的 Alt+F4
  （Rust `CloseRequested` 里只收起窗口）与实况窗的行为都不变。

## 4. 验证

- Rust：`Config::default().info_exit_confirm == true`；反序列化空对象 / 旧配置仍是 `true`，
  显式 `{"infoExitConfirm":false}` 是 `false`；`cargo test --lib` 过。
- `pnpm type`、`pnpm verify` 过；verify 断言字段前后端同形、设置页两档与默认选中、
  点 ✕ 分叉、确认卡上的取消 / 退出 / 点卡外 / Esc。
- 实机（或 CDP）：设置里默认亮「二次确认」；点 ✕ 弹确认卡，取消 / 点卡外 / Esc 都只收卡；
  卡里点「确认退出」才退出进程；改「直接退出」后点 ✕ 立刻退出（重启后仍是该档）。
