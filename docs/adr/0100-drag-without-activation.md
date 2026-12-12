# ADR-0100：拖动不依赖窗口激活（自绘 `SetWindowPos`）

> **决定**：两个窗口的拖动改成 **前端 `pointerdown` → Rust 跟手 `SetWindowPos`（`SWP_NOACTIVATE`）**，不再用 `data-tauri-drag-region` 那套 Win32 非客户区移动。

- 相关：ADR-0098（拖动柄 = 首卡块头） · ADR-0092（信息窗应用栏） · ADR-0099（两窗可见性） · ADR-0037 §10.4（原生拖动与权限）

## 1. 现象

用户 2026-12-06：「信息窗口拖不动了」——在游戏里按住信息窗应用栏拖，窗口不动。

## 2. 为什么原生拖动不行

`data-tauri-drag-region` 最终走 `WM_NCLBUTTONDOWN(HTCAPTION)`：Windows 的**非客户区移动循环**，它跑起来的前提是那个窗口处于**激活态**。游戏全屏时前台由它占着 —— 我们的窗口画在它上面、也点得到，但窗口拿不到/保不住激活，移动循环于是起不来、或者刚起就被打断。

`SetWindowPos` 没有这个前提：它只是改窗口位置的 Win32 调用，带上 `SWP_NOACTIVATE` 连激活都不需要。

## 3. 实现

| 环节 | 做法 |
|---|---|
| 开始 | 应用栏 / 首卡块头 / 加载行 `pointerdown`（左键、且不是按在按钮输入框上）→ `hud_drag(label)`，并对该元素 `setPointerCapture` |
| 跟手 | Rust 起一条线程：记下「光标起点 + 窗口起点」，之后每 8 ms 读一次 `GetCursorPos`，`SetWindowPos(hwnd, …, SWP_NOSIZE \| SWP_NOZORDER \| SWP_NOACTIVATE \| SWP_ASYNCWINDOWPOS)` 把窗口摆到「窗口起点 + 光标位移」 |
| 结束 | `pointerup` / `pointercancel` / 丢捕获 → `hud_drag_end`；兜底：光标静止 1.5 s、或 60 s 上限 |
| 重拖 | 用「代」计数而不是 bool：新的一次直接接管，旧的循环看到代变了就退 —— 上一次没来得及收尾也不会把第二次按下吞掉 |
| 落盘 | 不变：`Moved` → 400 ms 防抖 → `config.hudPos` / `hudInfoPos` |

- **不读 `GetAsyncKeyState`**：前台属于别的进程时它不可靠，拿它当退出条件等于把拖动交给一个不确定的 API。
- 按钮 / 输入框上按下不拖（`closest("button, a, input, select, textarea")` 跳过），否则点 `hud`、`最小化`、箭头折叠都会把窗口带着走。

## 4. 后果

- 游戏在前台时也能拖两个窗口，且**拖动不会激活窗口**（不把游戏挤到后台）。
- `HudApp.vue` 里 `data-tauri-drag-region` 一个不剩；`pnpm verify` 反向守住，并守住 `hud_drag` / `hud_drag_end` / `setPointerCapture` 三处接线。
- 拖动的粒度是 8 ms 的定时轮询（≈125 Hz），比原生移动循环略「软」，但不会丢跟手。

## 5. 实机口径（2026-12-06）

| 场景 | 结果 |
|---|---|
| 前台是浏览器，拖信息窗应用栏 | +60,+30；连着拖两次都生效（两次都在 ~580 ms 收尾，说明 `hud_drag_end` 正常到达） |
| 前台是浏览器（先游戏、再点信息窗让实况窗在显示），拖实况窗首卡块头 | +60,+27；右侧折叠按钮不受影响（284 → 234 → 284） |
| 游戏在前台 | 不能用合成鼠标复现（游戏会挡掉注入的输入，连 `mousedown` 都送不进页面）；真实点击可以到达页面（用户点信息窗能把它激活），而这条拖动路径不再需要激活 |
