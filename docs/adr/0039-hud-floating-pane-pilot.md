# ADR-0039：把 HUD 的「敌人信息」做成可浮出的独立窗口

> **决定**：HUD 的每块信息做成可显示 / 停靠 / 浮动的**组件**——同一个 `HudApp.vue` 按窗口 label 决定画哪几块，状态权威在 Rust（整份广播），浮窗在 `tauri.conf.json` 里预建、`setup` 里藏好。§1–§7 只把「敌人信息」浮出去，§9（即 §L2）扩到三块。

> **已由 ADR-0091 取代**：浮窗与「停靠 / 浮动」布局整套下线，HUD 只剩实况窗（`hud`：游戏状态 / 盟约 / 悬赏，默认穿透）与信息窗（`hud-info`：敌人图鉴 / 棋子图鉴 / 对局记录 / 内存转储，普通可缩放）两个窗口；`config.hudLayout` 与四条布局命令一并删除。

状态：已接受。§1–§7 是试点，§9 是 L2。

相关：ADR-0037（记录板；§10 真窗口、§10.6 不抢焦点、§10.8 补丁命令）· ADR-0038（本局页识别）· ADR-0009（首帧门）· ADR-0013（每个根组件各占一个 `import()`）· ADR-0022（配置单一实例） ｜ 代码：`src-tauri/src/hud.rs`（浮窗命令 / 位置落盘 / 广播）· `src/hudLayout.ts`（组件台账与布局调和）· `src/components/HudApp.vue`（`PANE_ENEMIES` 分窗）· `src/main.ts` · `src/api.ts` · `src-tauri/tauri.conf.json` · `src-tauri/capabilities/default.json` · `scripts/dev_hud_pane_probe.mjs`（真机探针）· `scripts/verify_hud.mjs`

## 0. 背景

浮窗是第二个 webview，各自启动时读一份 `config`，两边各存必然打架（ADR-0037 §10.8 已因「面板 vs HUD」出过问题）；多窗开窗不能抢焦点、显示不能白闪。组件拆分（3 块模板 + 样式 + 40 多个派生量从 3000 行的 `HudApp.vue` 搬出去）是 §9 的活，试点只验证窗口与同步。真机取证于 2026-11-22：`node scripts/dev_hud_pane_probe.mjs`（需 `pnpm app:cdp`），dpr 1.25。

## 1. 试点回答的三个问题（真机实测）

| 问题 | 结论 | 证据 |
|---|---|---|
| 会不会抢焦点 | **不会** | `浮窗hasFocus: false`；开窗前后前台窗口都是同一个进程（`GetForegroundWindow` 对比）——参数与 HUD 完全一致：`focusable:false` + 只 `show()`，从不 `set_focus()`（ADR-0037 §10.6） |
| 状态怎么同步 | **单向、整份替换，够用** | 在浮窗里展开一类 → 「本回合 2」；从记录板那条链路写回合 = 3 → 浮窗变「本回合 3」 |
| 有没有白闪 | **没有，代价是启动时多一个 webview** | 浮窗在 conf 里预建、`setup` 里藏好，页面 +733ms 画完；显示那一刻直接是画好的一帧（调用 → DOM 出现 `49ms`），没有首帧门要等 |

浮窗 380×220（只放敌人信息一块，比整块记录板的 380×408 矮）。

## 2. 一个组件两个宿主，不复制代码

浮窗不是另写一个敌人信息组件，而是**同一个 `HudApp.vue`**：由窗口 label 决定画哪几块。

```ts
const PANE_ENEMIES = getCurrentWindow().label === "hud-enemies";
```

浮窗只画 `.hud-enemies` 那块 + 一条自己的头（「敌人信息」+ 收回），回合计数 / 盟约 / 识别 / 设置 / ✕ 全不渲染；记录板在浮出期间把那一块**让位**成一行「敌人信息已浮出 · 收回」（同一块信息只画一处，免得两处对不上）。先让「同一份代码在两种宿主下都成立」，§9 拆组件时就有已知可用的目标形态。

## 3. 状态权威在 Rust，浮窗只读

**只有主窗写**：`persist()` → `save_hud_run`（补丁命令）→ Rust 落盘后**广播整份 `HudRun`** → 浮窗 `listen("hud-run")` 整份替换；浮窗挂载时再拉一次 `hud_run_snapshot`（建窗 → 挂载之间主窗可能正好记了一格，那条广播它还没在听）。不做增量补丁：补丁没有版本号，乱序会把状态拼错，整份替换最多慢一拍。`verify_hud.mjs` 钉住「全库只有一处 `api.saveHudRun(`」。（§9 起放宽：四个窗口共用一个写入口 `save_hud_run`。）

## 4. 预建藏好，不做懒创建

运行时懒创建不可用：`WebviewWindowBuilder` 在主线程 `build()` 5ms 返回、日志一切正常，但那个窗口**没有 webview**——CDP 的 `/json` 无它的 page 目标、`on_page_load` 一条不打、`show()` 之后 `is_visible()` 仍 false；`run_on_main_thread` + 通道等 8s 也一样超时。

所以与 HUD 同路：`tauri.conf.json` 第 5 个窗口 `hud-enemies`（`visible: false`），`setup` 里 `hide()` + 接管关闭请求。代价是启动时多一个 webview：`page Started` 在 +676ms、`fe entry mounted` 在 +733ms，与 HUD 那一窗基本并行，实例起来的总时间（1.05s）没变；多一个渲染进程（未单独量内存）。

## 5. 边界（试点明确不做）

| 不做 | 为什么 |
|---|---|
| 浮窗里改任何状态 | 只读：记账在回合表、设置在记录板（ADR-0037 §13 的「这两件事分开」继续成立） |
| 拖出 / 拖回、屏幕边缘吸附 | 跨 HWND 拖拽要 Win32 层钩子，是 L3 的成本；这一版用「浮出 / 收回」两个按钮 |
| 每窗一个全局热键 | `Ctrl+Alt+H` 只管记录板；它收起时浮窗跟着收（`ENEMIES_WANTED` 留着，下次打开自动回来） |
| 浮窗鼠标穿透 | 穿透仍只作用于主窗；浮窗锁了就没有出口（它自己带一个「收回」按钮） |

## 6. 两个必须记住的接线细节

1. **`hud_enemies_pos` 必须进 `save_config` 的 `keep` 元组**：它是后端独有字段，前端 `Config` 里没有这个键——面板窗口保存整份配置时 `serde` 当缺失 → `None`，浮窗位置被清掉。已加进 `lib.rs::save_config` 的 `keep`（`verify_hud` 有正则钉住）。
2. **编译期第一个坑不是代码**：`cargo build` 会往 `target/debug/ocr/` 复制 dll，正在跑的 dev 实例锁着它们 → `os error 32`。改 Rust 前先 `pnpm app:rust`（会先停实例）或手动停。

## 7. 验证

``pnpm verify`（含 3 条浮窗断言：预建参数 / 只读同步 / 不懒创建），窗口数 4→5、IPC 命令面 46→52；真机 `dev_hud_pane_probe.mjs` 输出见 §1。

## 9. L2：三块组件都能停靠 / 浮出 / 隐藏（§L2）

记录板上的三块（回合计数 / 盟约 / 敌人信息）各自两个开关：

| 开关 | 关 | 开 |
|---|---|---|
| **显示** | 哪都不画（浮着的话窗口也收起来） | 画在记录板里（停靠时）或浮窗里 |
| **浮动** | 画在记录板里 | 单独一个窗口，位置与高度各记各的 |

### 9.1 一句话架构：布局存 Rust，可见性由一个命令调和

- 组件台账只有一份：`src/hudLayout.ts` 的 `HUD_COMPONENTS`（id / 标题 / 窗口 label），记录板渲染、组件面板的行、窗口 label 全从它派生；
- 布局 = `config.hudLayout` 的 `{ rounds|bonds|enemies: { visible, floating } }`，**写入口只有** `save_hud_layout` 一条补丁命令：落盘 → 广播 `hud-layout` → `reconcile_panes()` 把三个浮窗 `show/hide` 到与布局一致；
- 三个浮窗在 `tauri.conf.json` 里预建、`setup` 里统一藏好（运行时懒创建不可用，§4）；
- 「谁写都行」：浮出的回合表本身可以点，所以**每个** HUD 家族窗口都听 `hud-run` 广播并整份替换（四个窗口共用一个写入口 `save_hud_run`）。

### 9.2 数据懒加载：三个浮窗不预读那 3MB

浮窗第一次被 `show()` 时 Rust 发 `hud-pane-shown`，前端才 `loadData()`（读 levels / enemies / 图标等）；记录板照旧挂载即读。实测（同一台机器、七窗口、HUD 收起）：`msedgewebview2` **11 进程 / 792MB**；试点阶段（五窗口、全部加载）**10 进程 / 755MB**——多出来的两个常驻浮窗只多 **~37MB**。三个浮窗都预加载按单窗 100MB+ 估会多 300MB 量级。

### 9.3 两个必须避开的坑

1. **`app.state::<T>()` 在 `setup()` 之前被调用 → panic → 进程 abort**。窗口的 webview 在 `Builder::build()` 里建好、页面立刻开跑，而 `AppState` 是 `setup()` 里才 `manage` 的；一次来自浮窗的 `hud_layout_snapshot` 就能把应用打没（日志只留 `state() called before manage() for AppState`，且这条 panic 在 Windows 窗口回调里**不可 unwind**，直接 abort）。两条修法：Rust 侧命令用 `State<T>` 参数（拿不到是**正常错误**而非 panic）、函数内部一律走 `with_cfg()`（`try_state` + `Option`，拿不到当「还没就绪」）；前端 `initStore` 对 `state not managed` 重试 12 × 120ms（冷启动那几毫秒里七个页面确实可能比 `setup()` 更早发 IPC）。
2. **`document.visibilityState` 在隐藏的 WebView2 窗口上仍是 `"visible"`**，不能拿它判断「藏着 / 显示着」；要问 `plugin:window|is_visible`（`core:default` 已放行），真机探针走这条。

### 9.4 验证

`node scripts/dev_hud_pane_probe.mjs` 七步全过：三块分别浮出（只有自己那一块 / 不抢焦点 / 记录板让位）→ 在浮出的回合表里记账、记录板同步 → 三块同时浮出（记录板剩 0 块）→ 关掉一块的「显示」（浮窗也收）→ 全部收回（记录板三块回来、高度复原）→ 收尾写回原样。``pnpm verify`（新增三个浮窗的建窗参数、布局唯一写入口 + 双向广播、数据懒加载）；窗口 **5 → 7**，IPC 命令面仍是 **52**：试点的 5 条换成 4 条通用命令 `save_hud_layout` / `resize_hud_pane` / `dock_hud_pane` / `hud_layout_snapshot` + 1 条快照。

### 9.5 未做（L3）

拖出 / 拖回、屏幕边缘吸附、组件顺序调整、每窗热键、浮窗鼠标穿透。换形态走组件面板里那两个复选框——跨 HWND 拖拽要 Win32 层钩子。

## 后果

- 窗口数 4 → 7。新增组件要对齐三处：`tauri.conf.json`（预建窗，`visible: false`）、`rootLoaders`（根组件 import 表达式）、能力声明（`capabilities/default.json`）；窗口数与 IPC 命令面钉在 `verify_launch` / `verify_assets` 里。
- 加块零摩擦：加第四块「悬赏候选」（`hud-bounty`）只多一行台账、一个预建窗、一条 `save_hud_layout` 调和，代码结构一行没改；旧配置缺键由 `normalizeLayout` 按出厂值（显示 + 停靠）兜底。
- 新增浮窗必须「预建 + 懒加载数据」，否则每窗多 100MB+ 量级。
