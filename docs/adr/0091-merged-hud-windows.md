# ADR-0091：HUD 收成两个合并窗 —— 实况窗（默认穿透）+ 信息窗（普通可缩放）

> **决定**：七个组件浮窗与「停靠 / 浮动」布局整套下线，HUD 只剩两个记录板家族窗口：`hud` = **实况窗**（游戏状态 / 盟约 / 悬赏，固定 360 宽、高度跟内容、**默认点击穿透**），新开的 `hud-info` = **信息窗**（敌人图鉴 / 棋子图鉴 / 对局记录 / 内存转储，普通置顶窗、**用户自由缩放**、不穿透）。`config.hudLayout` / `config.hudPanePos` / `config.hudWidth` 三个字段与四条布局命令一起删除；组件菜单、浮出 / 收回 / 收起、320 / 360 / 400 三档全部不保留。

- 相关：ADR-0039（浮窗试点，**被本篇取代**） · ADR-0051（浮窗收起，**被本篇取代**） · ADR-0066 / 0067（宽度 360 / 三档，**被本篇取代**） · ADR-0049（内存转储块） · ADR-0089（棋子图鉴） · ADR-0071（路线覆盖层，不受影响）

## 1. 背景

七个组件各自可以「浮出」成独立窗口，再加一个可切 320 / 360 / 400 的记录板，一共八个 HUD 家族窗口（`hud` + `hud-status` / `hud-bonds` / `hud-enemies` / `hud-chess` / `hud-bounty` / `hud-records` / `hud-debug`）。这套形态的问题是：**七个窗口两两之间的位置、高度、谁浮着，都要用户自己摆**，而它们其实分成两拨动机完全不同的东西：

- 一拨是**看对局用的**（游戏状态 / 盟约 / 悬赏）：要一直盖在游戏画面上，最好是「根本不存在」的——点不到、挡不住操作。
- 一拨是**查资料用的**（敌人图鉴 / 棋子图鉴 / 对局记录 / 内存转储）：要能点、能滚、能拖大一点看清，属于「主动打开去看」而不是「一直待在眼前」。

用户 2026-12-05 因此要求把两拨各合并成一个窗口，并且明确了两窗的两种性格：信息窗「不需要点击穿透」（普通窗口、自由缩放），实况窗「默认点击穿透」；同时「组件的浮动设置也不需要了」。

## 2. 决定：窗口清单

| label | 角色 | 装什么 | 建窗参数 |
|---|---|---|---|
| `hud` | **实况窗**（原记录板 label 沿用） | `status` / `bonds` / `bounty` | 360 × 内容（`resize_hud`），`resizable: false`、`focusable: false`、`skipTaskbar`、透明 / 置顶 / 无边框 / 初始隐藏 |
| `hud-info` | **信息窗**（新增） | `enemies` / `chess` / `records` / `debug` | 默认 420 × 720（逻辑像素），`resizable: true`、`focusable: true`、`skipTaskbar`、透明 / 置顶 / 无边框 / 初始隐藏 |
| `hud-overlay` | 游戏画面路线覆盖层（ADR-0071，不动） | — | 910 × 512 起、点击穿透、跟随游戏客户区 |

- 两个记录板家族窗口共用同一份 `HudApp.vue`：按窗口 label 取分组（`live` / `info`），只画该组的那几块，**不复制组件代码**。
- `main.ts` 的 `rootLoaders` 从九项收到三项（`hud` / `hud-info` → `HudApp.vue`，`hud-overlay` → `StageOverlay.vue`），仍是每项独立 `import()`（ADR-0013 的压缩器合并坑）。
- `capabilities/default.json` 的 `windows` 收到这三个。

## 3. 决定：布局整套下线

| 删掉 | 原位置 | 现在为什么不需要 |
|---|---|---|
| `HudLayout` / `visible` / `floating` | `src/hudLayout.ts`、`config.hudLayout` | 每块只属于一个窗口，**七块常显**，没有「显示 / 浮动」可配（实况窗那七张卡片的显示 / 默认折叠后来由 ADR-0143 恢复，属卡片级偏好，不改这里的窗口归属） |
| 「组件」菜单 | `hud` 标题栏 | 同上：没有开关可放 |
| 「浮出 / 收回 / 收起 / 展开」 | 浮窗窗口头 | 浮窗不存在了 |
| `save_hud_layout` / `dock_hud_pane` / `resize_hud_pane` / `hud_layout_snapshot` | `hud.rs` + `api.ts` | 布局没有写入口，也没有浮窗要调和 |
| `hud-layout` / `hud-pane-shown` 事件 | Rust → 前端 | 没有布局广播；窗口第一次显示时两侧都已画好 |
| `PaneKind` / `PANE_LAST_H` / `PANE_FOLDED` / `PANE_FOLD_H` / 七个位置落盘线程 | `hud.rs` | 只剩两个窗口，各一条落盘线程 |
| `config.hudPanePos` / `config.hudLayout` / `config.hudWidth` | `config.rs` / `types.ts` | 见上；旧配置里残留的这三个键反序列化时被静默忽略 |
| `HUD_WIDTH_PRESETS` / `set_hud_width` / 宽度菜单 | `hud.rs` / `hudLayout.ts` | 实况窗固定 360，信息窗由用户拖（ADR-0067 的三档没有意义了） |

**`hudLayout.ts` 改名 `hudSections.ts`**：它留下的唯一职责是「七块的台账 + 每块归哪个窗口」，不再拥有布局形状，也不再有 `normalize` / `with*` 这类改布局的纯函数。

## 4. 决定：实况窗默认穿透，但不能把人锁在门外

> **已由 ADR-0094 取代**：鼠标穿透整套删除（`Ctrl+Alt+L` 与信息窗那枚开关一起没了），实况窗一直收鼠标。

- 建窗仍 `focusable: false`（点了不把游戏挤到后台，ADR-0037 §10.6）。
- 打开 HUD 时实况窗**复位成穿透**（`set_ignore_cursor_events(true)`），`hud_state.clickThrough` 就报它。这与 ADR-0051 之前「每次打开都回到可点」相反，语义是「实况窗的常态是让游戏收得到点击」。
- 出口有三条，缺一不可：
  1. `Ctrl+Alt+L` 在「穿透 / 可点」之间切换实况窗；
  2. **信息窗标题栏那枚「穿透」开关**（不穿透的普通窗口，永远点得到）——热键被别的程序占了也解得开，所以 `set_click_through(true)` 不再需要「热键没注册就拒绝」那道闸；
  3. `Ctrl+Alt+H` 隐藏 / 显示两窗，`hud_set_click_through` 仍给前端用。
- 实况窗标题栏只留「标题 + 状态标」，是拖动柄；它的内容块（游戏状态 / 盟约 / 悬赏）本来就没有可点元素，穿透不损失任何交互。

## 5. 决定：信息窗自由缩放，内容滚动

- 信息窗**不再按内容定高**：`ResizeObserver → resize_hud_pane` 那条链整条删掉，`hud-info` 是 `resizable: true` 的普通窗口，用户拖边框改大小，窗口尺寸与位置分别存 `config.hudInfoSize`（逻辑像素）与 `config.hudInfoPos`（物理像素）。
- 内容区是**固定高 + 纵向滚动**：`.hud.info` 是 `height: 100%` 的 flex 列，头部 `flex: none`、正文 `.hud-scroll` 吃剩余高度并 `overflow-y: auto`。详情卡仍是 `position: fixed` 的窗口级遮罩，滚正文不动它。
- 棋子图鉴在信息窗里**直接铺开**（原来「浮窗铺开 / 记录板折叠」的两档并成一档，`ChessDex` 的 `standalone` 恒为真）。
- 内存转储在信息窗里**始终显示**（ADR-0049 的「出厂不显示」随之收回）——它现在不属于「常驻看板」，而是「打开信息窗才会看到的排查页」。

## 6. 尺寸与位置

| 窗口 | 宽 | 高 | 位置 | 谁写 |
|---|---|---|---|---|
| `hud` | 固定 360（`hud.rs::HUD_WIDTH`） | 前端量内容（`resize_hud`，夹在 `[220, 屏高−48]`） | `config.hudPos`（物理像素，拖动防抖 400 ms） | Rust `plan_hud` |
| `hud-info` | 用户拖（默认 420） | 用户拖（默认 720） | `config.hudInfoPos`（物理像素） | Rust `plan_info`，尺寸 `hudInfoSize` |
| `hud-overlay` | 游戏客户区 | 同左 | 跟随游戏窗口 | `overlay.rs`（ADR-0071） |

首次摆放：实况窗仍在右上角；信息窗**贴在实况窗左边**（左边放不下就贴右边，两边都放不下落左上角），两窗不叠。位置与尺寸都按当前显示器夹取回屏内。贴哪一边按**这一次 `plan_hud` 算出的实况窗落点**推，不读 `outer_position()` —— `set_position` 是异步的，同一个 `show_hud` 里刚摆完就读会拿到窗口隐藏时的旧坐标，信息窗会被摆到屏幕上无关的位置甚至屏幕外。

## 7. 后果

- **少六个 webview**：只有 `hud` / `hud-info` / `hud-overlay` 三个窗口，内存与启动时间都降下来；信息窗启动即读静态数据（原先浮窗「第一次显示才读」的懒加载不再需要）。
- 用户的旧布局（`hudLayout` / `hudPanePos` / `hudWidth`）不再有意义：升级后七块全部按新分组常显，位置只继承 `hudPos`（实况窗）；信息窗第一次落在默认位置与默认尺寸。
- 「收起」能力没有了：想少挡视野就 `Ctrl+Alt+H` 收起整块 HUD，或拖走 / 缩窄信息窗。
- 实况窗固定 360、信息窗可自由缩放，两窗宽度不再联动（ADR-0067 的「一次选择两窗同宽」一并作废）。
- 界面上不再有「组件」入口：加 / 删一块只能是代码改动（`hudSections.ts` 的台账 + `HudApp.vue` 一段 + `hud.rs` 的注释），`verify_hud` 盯住两组的划分。

## 8. 验证

- `pnpm verify`：窗口清单 = `hud` / `hud-info` / `hud-overlay`；`hud` 固定 360、不可缩放、`focusable: false`；`hud-info` 可缩放、`focusable: true`；`hud-overlay` 口径不变；`main.ts` 三条独立 `import()`；`api.ts` 与 `generate_handler` 里再没有那四条布局命令；`hudLayout` / `hudPanePos` / `hudWidth` 三个字段在 `config.rs` / `types.ts` 里都不再出现；`hudSections.ts` 七块按 3 / 4 分组且与 `HudApp.vue` 的 `section` 一一对应。
- `pnpm smoke`（CDP）：`hud_state` 报 `clickThrough === true`（默认穿透）；`get_config` 有 `hudInfoSize` / `hudInfoPos` 且没有 `hudLayout`。
- `pnpm type` + `cargo test`（`hud.rs` 的宽度吸附测试随三档一起删；新增 `plan_info` 的默认落点断言）。
- 实机：启动后实况窗盖在游戏上点得到游戏；`Ctrl+Alt+L` 两态切换；信息窗拖边框改大小、重启后尺寸与位置都在；两窗互不重叠。
