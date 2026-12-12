# ADR-0120：覆盖层「四点标定」——机位单应由用户在现场重解

> ⚠️ **已作废**（2026-12-08）：四点标定与微调全部删除，机位几何改为「截图采集 + 离线反解」，
> 见 [ADR-0124](0124-overlay-shot-instead-of-calibration.md)。本文只作为历史记录保留。

> **决定**：在游戏画面覆盖层上加一个**标定模式**：用户在游戏画面上依次点棋盘四个角，前端把「底图四角 → 用户点的四个位置」解成新的**机位单应**（底图像素 → 归一化客户区），按相位写进 `config.act3OverlayHomographyByPhase`，覆盖层的 `overlayHomography()` 优先用它。

## 1. 问题（2026-12-07 08:2x）

用户报「这一只的飞行路线不对，标定有问题」，进一步确认：**准备阶段和作战阶段都偏**，现象是
「整体平移 + 越远越偏」。这正是②（机位单应）不对的特征 —— 不是①（格子→底图像素）错
（①错了会体现在详情卡里那张小图上）。

②原来是**常量**：`ACT3_OVERLAY_HOMOGRAPHY_BY_PHASE`，从 2026-12-03 的实机截图反解（1920×1080、m05-1）。
它只对「当时那台机器、那个相机」成立；换分辨率、换显示缩放、游戏改相机、甚至不同战场摆位，
都会让整条线平移到别处，而透视项不对时越远偏得越多。隔着屏幕猜系数没有意义，也没有第二份截图为证。

## 2. 做法

```
① 格子 → 底图像素：ACT3_STAGE_CALIBRATIONS（人工逐张标过，不变）
② 底图像素 → 客户区：四点标定（新）> config.act3OverlayHomography > 按相位常量 > 全局常量
```

- **入口**：信息窗「内存转储」工具条上的「标定机位」（与「棋盘格」并排，DEV 构建）。
- **流程**：点按钮 → 覆盖层摆到游戏客户区、**暂时吃鼠标**（`set_ignore_cursor_events(false)`）→
  用**当前**那套（可能不准的）单应把四个棋盘角投出来，画成 1~4 号金圈（左上 / 右上 / 右下 / 左下）→
  用户照着圈依次点四个角 → 解单应 → 存配置 → 广播 → 退出标定、恢复点击穿透。
- **为什么圈是「当前单应」投的**：偏差是「整体平移 + 缩放」，圈的相对位置仍然对得上四个角，
  所以用户照着编号点不会点错角；编号也解决了「哪边是左上」的问题（棋盘在空中看是斜的）。
- **相位**：存进 `act3OverlayHomographyByPhase[phase]`，`prep_shop_open` / `prep_shop_closed` / `battle`
  各一份 —— 三个机位本来就不是一个单应（ADR-0079），标定也按相位分别存。
- **同时存「战场 + 机位」一份**（`m11-1|prep_shop_open`）：准备阶段的相机是**按战场摆的**
  （ADR-0071 §6c 留 `ACT3_OVERLAY_HOMOGRAPHY_BY_STAGE` 就是为这个），作战阶段各战场几乎一样
  （m05 / m10 四角差 0.03~0.05）。所以四个角一次写两格：
  - 查的时候先找 `场地|机位`（这张战场标过就用它自己那份，最准）；
  - 再找 `机位`（没标过的战场退回这份，作战阶段基本都准）；
  - 再退回单份 `act3OverlayHomography`、按相位常量、全局常量。
- 右键取消；标定期间不画路线（会被新单应推翻）。

## 3. 为什么不让 Rust 算

矩阵由前端 `solveHomography` 解、Rust 只做「合并 + 落盘 + 广播」（`save_overlay_homography_by_phase`）。
理由是几何只该有一份实现：详情卡、棋盘格、路线覆盖层、四点标定全用同一个函数，避免两处算出两个结果。

## 4. 边界

- 只读不变：标定只读**四个鼠标坐标**，不碰游戏内存；覆盖层的读内存与它无关。
- 标定期间覆盖层吃鼠标是**临时**的（`hide_calib_overlay` 第一件事就是恢复 `ignore_cursor_events(true)`），
  异常退出时下一次 `show_route_overlay` 也会重新设为穿透。
- 换机 / 换分辨率后重新点一次即可；旧的四点标定不会自动失效（配置里留着，用户可覆盖）。
- 只有「这张场地标过四角」才能标机位（否则不知道底图四角是哪四个点），没标会写一行日志。

## 5. 改到的文件

- `src/components/StageOverlay.vue`：`mode: "calib"` 面板（编号圈 / 点四角 / 解算 / 保存 / 取消）
- `src/components/HudApp.vue`：`startOverlayCalib`、「标定机位」按钮、`overlayHomography()` 的优先级、
  `overlay-homography` 广播的接收与重画
- `src/api.ts` / `src/types.ts`：`showCalibOverlay` / `hideCalibOverlay` /
  `saveOverlayHomographyByPhase`、`Config.act3OverlayHomographyByPhase`
- `src-tauri/src/overlay.rs`：`show_calib_overlay` / `hide_calib_overlay`
- `src-tauri/src/lib.rs` / `config.rs`：`save_overlay_homography_by_phase`、配置字段与 `save_config` 的保留项
- `scripts/verify_hud.mjs`：断言标定模式与优先级都在

## 6. 点击没有反应（2026-12-08 00:5x 实机）

现象：点「标定机位」后覆盖层出来了（`[overlay] calib m06-1 … rect=0,0 2560x1440`），
但点棋盘四角一点反应都没有。两个原因，一起修：

1. **窗口不可聚焦 → WebView2 收不到鼠标**。`hud-overlay` 在 `tauri.conf.json` 里是
   `"focusable": false`（Windows 上 `WS_EX_NOACTIVATE`）。这种窗口只用来「画线 + 穿透」没问题，
   但要吃鼠标就不行了：`set_ignore_cursor_events(false)` 只保证**窗口**接得到，WebView2 那一层
   仍然拿不到点击。现在 `show_calib_overlay` 里 `set_focusable(true)` + `set_focus()`，
   `hide_calib_overlay` 还原成 `false`。取焦点会短暂把前台从游戏切到覆盖层 —— 这期间
   `live_allowed()` 靠 `Game → SelfApp` 那次翻转（`SELF_FROM_GAME`）继续成立，看板不会自己藏。
2. **路线覆盖层可能把标定面板顶掉**。`startOverlayCalib` 原来是「先 show 标定、再把
   `overlayEnemy` 置空」；那段 await 之间只要有一次 `show_route_overlay`，payload 就变成
   「非标定」那份，`.calib` 面板跟着卸载，剩下的 `.ov` 是 `pointer-events: none` —— 点哪都没反应。
   现在先置空再 show。

配套的诊断：`StageOverlay` 每次收到 `route-overlay` 写一行
`[calib] payload mode=… corners=… h=…`，每次按下写 `[calib] pointerdown n/4 at x,y vp=WxH`，
被挡掉时写 `[calib] pointerdown 忽略：<原因>`；点击事件也从 `click` 换成 `pointerdown`
（`click` 要求按下与抬起落在同一个元素上，覆盖层重摆位时这一下会白丢）。
Rust 那边 `[overlay] calib … focused=true/false` 直接说明这一次取没取到焦点。

## 7. 第二次点不动（2026-12-08 01:1x 实机）

现象：第一次标定能点能存，第二次点四角毫无反应。日志里一片
`[calib] pointerdown 忽略：已保存` —— `done` 是**上一次会话**的收尾状态，覆盖层组件一直活着
（窗口只是 hide，没有重建），所以第二次进来时它还是 `true`，每个按下都被「已保存」挡掉。

做法：收到 `mode: "calib"` 的新 payload 就 `resetCalib()`（清 `clicks` / `busy` / `done`）；
另外标定进行中（没点满四个）时，**不让非标定的 payload 顶掉面板** ——
否则画路线那条 `show_route_overlay` 一来，`.calib` 就卸载，只剩 `pointer-events: none` 的 `.ov`。

## 8. 标定面板要看得见「上次的四个点」（2026-12-08 01:4x）

用户：「标定的时候能显示之前的标定点吗，不然容易标歪」。

- `startOverlayCalib` 多带一份 `prev`：**同一个「场地|机位」**优先、其次同机位的那份已存单应
  （`config.act3OverlayHomographyByPhase`）。没有存档就是 `null`。
- 覆盖层把 `prev` 投出来的四个角画成**青色十字 + 虚线框**，左上角标一个「上次」；
  金圈仍是「这一次照着点」的靶子（用当前单应投的）。两者重叠时说明本来就标在这儿，看着放心。
- 每点一下，面板再给一行差值：`第 2 个：距上次 14 px（+9, -11）` —— 「标歪」这件事从
  「肉眼估」变成「有个数字」。偏得多一般意味着相机换档了（相位按 `guess` 存），
  这时面板上本来就会提示先认一次相位。

## 9. 微调模式（`mode: "tune"`，2026-12-08 02:2x）

四点标定一次就定死，但手点四角总有几像素误差，透视会把它放大到棋盘另一头 —— 重标四个点很烦，
而「已经对得差不多了、只差几个像素」这种状态最常见。所以加一个**微调模式**：

- 入口：「内存转储」工具条上的「微调机位」（在「标定机位」右边）。要求这张场地有棋盘格标定，
  且**这一机位已经标过一次**（没有就提示先用「标定机位」）。
- 起点 = **存档那份单应**（不是兜底常量），所以挪的就是自己标出来的东西。
- 覆盖层画 9×5 棋盘格（`boardGridStrokes`，格边界）+ 四个角 + 角之间的连线，**实时**跟着挪动重画；
  线压到游戏棋盘格上就说明对了。
- 键盘（覆盖层此时有焦点）：方向键 ±1 px，`Shift` ×10，`0` 整体 / `1~4` 只挪某个角，
  `R` 复位，`Enter` 保存，`Esc` / 右键取消。选中角的圈会变大变橙，顶部实时显示
  `位移 +3, -2 px · 最大 5 px`。
- 保存与四点标定同一套：`场地|机位` + `机位` 各写一份，随后广播 `overlay-homography`。
- 单角的挪动落到单应上不是「加一个数」，而是**用挪过的四个屏幕点重新解单应**
  （`solveHomography(底图四角, 挪过的点)`）—— 这样整体平移、单角拉伸、透视变化都自然包含在内。

## 10. 标定 / 微调期间相位锁定（2026-12-08 03:3x）

用户：「在微调的时候，锁定一下相位，不要我在调的时候因为游戏进展，导致相位错乱」。

- **存哪个 key 在进入面板那一刻就定了**：`phase` 是 `startOverlayCalib` / `startOverlayTune`
  里算好塞进 payload 的，面板期间不再重算，`saveTune` / `finishCalib` 都用它。
  面板顶部写明「相位已锁定「作战」」，不用猜。
- **但画面会变**：面板开几十秒，游戏可能商店开关或进战斗，相机跟着换档。这时对齐的已经不是
  锁定那一档的画面了，照它调完照样歪。所以 HUD 侧开一个会话记录
  （`calibSession = { kind, phase, pose }`），`watch` 相位与相机位姿；一变就
  ① 往 `app.log` 写一行 `[calib] 漂移：锁定 … → 现在 …`，② 通过新命令 `overlay_notice`
  在面板顶部弹一条橙色提醒：「相位已锁定『准备·商店关』，游戏现在是『作战』（相机也变了）
  —— 现在对齐的画面不是锁定那一档，Esc 退出重进」。
- 保存成功（`overlay-homography` 广播）会清掉会话，提醒自然停。
