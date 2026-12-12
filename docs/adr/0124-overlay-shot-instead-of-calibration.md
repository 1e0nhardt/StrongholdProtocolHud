# ADR-0124：机位几何改为「截图采集 + 离线反解」，删除四点标定 / 微调

> **2026-12-11**：解析投影落地后（ADR-0199），截图 JSON 里的 `corners` / `grid` / `gridCorners` 三个标定字段已删；截图现在只做存档与取证。

> **决定**：删掉覆盖层上的**四点标定**与**微调**（ADR-0120 §1–§10 作废），改成**截图**：
> 工具条上的「截图」按钮或全局热键 `Ctrl+Alt+S` 抓一张游戏客户区，PNG 与同名 JSON 落到
> `<appdata>/shots/`；机位单应由这些截图**离线反解**，以常量形式写进
> `ACT3_OVERLAY_HOMOGRAPHY_BY_PHASE`（必要时也可塞 `config.act3OverlayHomographyByPhase` 临时覆盖）。

## 1. 为什么删

四点标定在实机里连出三个问题，每个都要在「正在打游戏」的现场复现：

1. **点不动**：`hud-overlay` 是 `focusable: false`（`WS_EX_NOACTIVATE`），这种窗口的 WebView2
   收不到鼠标点击。要修就得临时改可聚焦 + 抢焦点 —— 而抢焦点本身又会把游戏挤到后台（ADR-0120 §6）。
2. **第二次点不动**：覆盖层窗口不重建、组件一直活着，上一次的 `done` 没清，第二次进来每个按下
   都被「已保存」挡掉（ADR-0120 §7）。
3. **相位漂移**：面板要开几十秒，这期间商店开关 / 进战斗都会换相机；锁定 key 只能保证「存到
   哪一格」，保证不了「对着的那帧」是对的（ADR-0120 §10）。

而机位几何本身是**一次定、长期用**的东西：换分辨率 / 换机器才需要重来。让用户在现场「点得准」
既费事又不可复核，不如截几张图、离线算、算完还能拿同一张图重算一遍对账。

## 2. 做法

### 2.1 截图（`src-tauri/src/shot.rs`）

- 找游戏主窗口 → 客户区屏幕矩形（复用 `overlay::game_window`）。
- 抓图两条路：先 `PrintWindow(hwnd, hdc, PW_RENDERFULLCONTENT)`（DWM 合成的内容也能拿到，
  窗口被 HUD 挡住也没关系）；抽几个像素发现全黑，就退回「桌面 DC + `BitBlt` 那块矩形」。
- `image` crate 编 PNG（只开 `png` 特性），写 `<appdata>/shots/shot-YYYYmmdd-HHMMSS.png`。
- 同时写同名 `.json`：`file` / `ts` / `client`（客户区屏幕矩形）/ `capture`（实际像素与抓取来源）
  加上前端给的现场信息 —— **场地 `stageKey`、相位 `phase`、相机位姿 `pose`、`posType`、
  回合 / 状态、`corners`（这张场地的棋盘四角，底图像素）、`grid` / `gridCorners`**。
  反解单应只需要「底图四角 + 截图里对应那四个点」，其余字段是复核用的上下文。

### 2.2 入口

- 全局热键 `Ctrl+Alt+S`（与 `Ctrl+Alt+H` 同一线程注册）→ 给信息窗发 `shot-request` →
  `HudApp.takeShot()`：刷新一次相机状态、收掉路线覆盖层（退回屏幕抓图时它会入镜）、调
  `overlay_shot`，成功写一行 `[shot] 已保存 <路径>`。
- 工具条上「截图」按钮（内存转储区，与「棋盘格」并排），点完按钮会闪一下「已存」。

### 2.3 产物怎么用

截图带回来之后：在图上量出棋盘四角（或直接用 `corners` 对应关系）→
`solveHomography(底图四角, 截图四点 / 客户区宽高)` → 结果写进常量表。
同一张图可以反复算、两个人都能复核；算错了不会污染配置，改常量重编译即可。

> 2026-12-08 实做：自动匹配不可靠（同一张底图对两张截图，SIFT 给出 17 / 59 个内点、
> 尺度差 20%，格线压不住格子），最后走的是 **人工点四角 + 自动精修**：
> `.dev/calib/picker.html`（把截图和 `grid` 单应内联，点四下出 `底图→归一化` 单应，
> 顺手画出 9×5 格线给人核对）→ 再以手点为初值，用「沿格线的梯度能量」做 Nelder-Mead 精修
> （`.dev/_refine_user_h.py`，本次四角位移 3 / 8 / 12 px，能量 +5% / +10% / +16%）。
> 手点的价值是定住「大位置」，机器只负责把线压到格子接缝上 —— 两者都不单独可靠。

**相位标签不能信 JSON 里的 `phase`**：相机没定位到（`pose=null`）时，`overlayPhase()` 会兜底成
`prep_shop_open`，于是商店关那张也会被标成「商店开」（2026-12-08 04:12 那两张就是这么来的）。
点图工具里给了相位下拉，按画面自己选。

## 3. 删掉了什么

- `HudApp`：`startOverlayCalib` / `startOverlayTune` / 相位锁定会话与漂移提醒 / 两个按钮。
- `StageOverlay.vue`：`mode: "calib" | "tune"` 面板、`pointerdown` 取点、上次标定点回显、
  键盘微调 —— 整个文件回到「只画线、只穿透」。
- Rust：`show_calib_overlay` / `hide_calib_overlay` / `overlay_notice` /
  `save_overlay_homography_by_phase` 四个命令。
- `api.ts` / `RouteOverlayPayload`：`showCalibOverlay` / `hideCalibOverlay` / `overlayNotice` /
  `saveOverlayHomographyByPhase` 与 `mode` / `phase` / `corners` / `prev` / `phaseLocked` 字段。

**保留**：`config.act3OverlayHomographyByPhase` 与 `overlay-homography` 广播 ——
离线反解出来的常量可以先写进配置验证，再决定要不要固化进源码常量表；没有任何 UI 再写它。

## 4. 边界

- **独占全屏抓不到**：`PrintWindow` 与桌面 `BitBlt` 都拿不到独占全屏的内容，返回「全黑」错误并
  记一行日志。游戏请用无边框窗口（本来也是 HUD 能覆盖上去的前提）。
- 抓图是**同步**的（几十毫秒），按热键时会卡一下 —— 可接受；不做异步队列。
- `shots/` 只增不减，几十张之后要手动清（一张 2560×1440 的 PNG 约 1~3 MB）。
- 截图里可能出现昵称 / 对联等个人信息，落盘位置与 `matches/` 同级，按对局资产对待（不进仓库）。

## 5. 改到的文件

- `src-tauri/src/shot.rs`（新）：抓图 / PNG / 同名 JSON / `overlay_shot` 命令
- `src-tauri/src/overlay.rs`：抽出 `game_window()`；删掉标定三个命令
- `src-tauri/src/hud.rs`：`Ctrl+Alt+S` 与 `shot-request`
- `src-tauri/src/lib.rs` / `config.rs`：命令注册；`save_overlay_homography_by_phase` 删除
- `src/components/HudApp.vue`：`takeShot`、截图按钮、`shot-request` 监听；删掉标定 / 微调
- `src/components/StageOverlay.vue`：回到「只画线」
- `src/api.ts`：`overlayShot`；删掉标定相关的调用与载荷字段
- `scripts/verify_hud.mjs`：断言「标定那套真的没了 + 截图链路在」
