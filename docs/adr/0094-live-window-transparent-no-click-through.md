# ADR-0094：实况窗整窗透明 + 删掉「点击穿透」整套

> **决定**：实况窗（`hud`）去掉最后一块底板（背景、描边、左上角金线全删，整窗透明），并且**删掉鼠标穿透这套功能**：不再有 `CLICK_THROUGH` / `set_ignore_cursor_events` / `hud_set_click_through` 命令、不再有 `Ctrl+Alt+L`、信息窗应用栏那枚「穿透」按钮也删了。实况窗一直收鼠标（`focusable: false` 保证不抢焦点），拖动走顶部那条 8px 的隐形拖动带。

- 相关：ADR-0091（两个合并窗，§4 被本篇取代） · ADR-0093（实况窗去标题栏） · ADR-0071（路线覆盖层仍是穿透的，不受影响） · ADR-0092（信息窗应用栏）

## 1. 背景

用户 2026-12-06 连提两件：「窗口背景改成透明」「点击穿透也不要了」。

透明这一条接在 ADR-0093 后面：标题栏、四段头、战场行都撤了之后，实况窗只剩计数、卡片与盟约图标 —— 外面那层深色底板（`repeating-linear-gradient` 斜纹 + 上下渐变）成了最大的一块视觉重量，而它盖着的正是游戏画面。底板一撤，窗口就只剩内容。

穿透这一条是同一个方向：ADR-0091 §4 当时的设定是「实况窗常态点透到游戏，靠 `Ctrl+Alt+L` 与信息窗那枚开关解锁」。既然它现在没有底板、内容也不占满整窗，就没必要再让游戏点击穿过去 —— 反过来，一直收鼠标才能点卡片、拖窗口、开详情。

## 2. 透明

- `.hud.live { background: transparent; border: 0; }`；左上角那截金色「定位角」（`.hud::after`）在实况窗上 `display: none` —— 它依存于底板，没有底板就是一道浮着的短线。
- 信息窗不动：`.hud.info` 仍有 `--ia-bg` 底板与 10px 圆角（ADR-0092），它是普通窗口，不是贴在游戏上的看板。
- 窗口本身的 `transparent: true` 一直就在（`tauri.conf.json`，ADR-0037），这次只是把 CSS 的最后一层也去掉。
- 代价：文字直接压在游戏画面上。卡片 / 首领卡 / 盟约图标自带半透明底，读得清；计数那一行的灰字（`特异 4/6` 之类）在亮场景里会被压得偏淡 —— 需要的话可以给每块加一层很淡的底（`rgba(10,11,13,.6)`），那条随时能加回来。

## 3. 删掉点击穿透

Rust（`hud.rs`）：

- 删 `CLICK_THROUGH`、`click_through()`、`set_click_through()`、`pub fn hud_set_click_through`（命令一并从 `generate_handler!` 注销）。
- 删 `HOTKEY_LOCK_ID` / `HOTKEY_LOCK_OK` 与 `Ctrl+Alt+L` 的注册、重试、分发；热键线程只剩 `Ctrl+Alt+H`（重试逻辑不变）。
- `HudState` 只留 `visible` / `hotkeyToggle`；`self_check` 的 `hotkeyLock` 一并删。
- 建窗、`show_hud`、`hide_hud` 里那三处 `set_ignore_cursor_events(true)` 全删 —— 现在**从不**忽略鼠标。

前端：

- 删 `clickThrough` 状态、`toggleClickThrough()`、`hud-click-through` 事件监听、信息窗应用栏那枚「穿透 / 穿透中」按钮（`.ia-tbtn.on` 与 `.ia-dot` 的样式一起删）、根元素上的 `locked` class 与 `.hud.locked` 样式。
- 自检面板的热键行只写 `Ctrl+Alt+H 显示/隐藏（全局）`；`hotkeyOk` 只看这一条。

保留：

- `hud-overlay`（路线覆盖层）**仍然穿透**：它是一整块盖在游戏画面上的画布，本来就没有可点的东西，穿透是对的（ADR-0071）。`overlay.rs` 的 `set_ignore_cursor_events(true)` 不动。
- 实况窗仍 `focusable: false`：点它不会把焦点从游戏抢走（ADR-0037 §10 的硬要求）。
- 顶部 8px 的 `.hud-drag` 拖动带（ADR-0093）：现在它一直点得到，不用先解锁。

## 4. 后果

- 实况窗盖住的那块游戏区域**不再能点到游戏** —— 它一直收鼠标。窗口只有 360 宽、高度跟内容（开局没数据时 166px，夹到 `HUD_HEIGHT_MIN` 220），要玩被盖住的那一角就把 HUD 拖开（顶部 8px 带）或用 `Ctrl+Alt+H` 收起。
- 判断「为什么没数据」的入口只剩信息窗：状态标在它的应用栏、扫描细节在自检面板（ADR-0093 §2 之后实况窗就没有状态标了）。
- `pnpm verify` 新增：实况窗 CSS 必须 `background: transparent` / `border: 0` / 无 `::after`，且 `hud.rs` 不许再出现 `ignore_cursor_events`（`overlay.rs` 除外）、`CLICK_THROUGH`、`hud_set_click_through`、`HOTKEY_LOCK`；`hud_state` 不许带 `clickThrough` / `hotkeyLock`。
- `pnpm smoke` 那两条「默认穿透」「两个热键」改成「穿透那套已删」「只剩显示 / 隐藏热键」。

