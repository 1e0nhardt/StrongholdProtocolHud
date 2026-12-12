# ADR-0199：覆盖层改「相机解析投影」唯一路径，删掉相位单应

> **编号说明**：本篇原编号 ADR-0172，与「棋子默认档位按玩家 box 初始化」那篇同号；2026-12-13 改为
> ADR-0199，正文与章节号未改。引用本篇的地方一律用 ADR-0199。

> **决定**：游戏画面路线覆盖层不再走「格 → 底图四角 → 相位单应」，
> 改成 `research/相机解析投影.md` §4.1 的解析投影：读 `pos` / `quat` / `m_option[posType]`，
> 用常量 `A / B / F / CX / CY / K` 直接算「格 → 归一化客户区」。
> **删掉** `ACT3_OVERLAY_HOMOGRAPHY_BY_PHASE` / `_BY_STAGE` / `ACT3_OVERLAY_HOMOGRAPHY` 三组常量、
> `overlayHomography()`、以及 `config.act3OverlayHomography(ByPhase)` 两个字段。
> `ACT3_STAGE_CALIBRATIONS` 的十组四角**保留**——它只服务「信息窗里那张底图预览」，不再参与屏幕投影。

## 1. 依据

影子模式（ADR-0198）实机三档，2026-12-11 m10-1，基准是代码常量：

| 档 | `posType` | 四角差 | 最大 |
|---|---|---|---|
| 准备·商店关 | 1 | 6.5 / 5.2 / 16.5 / 4.2 | 16.5 px |
| 准备·商店开 | 5 | 11.9 / 14.4 / 9.0 / 9.1 | 14.4 px |
| 作战 | 23 | 20.7 / 14.0 / 16.2 / 5.4 | 20.7 px |

与离线预测（8.1 / 11.1 / 14.1）同量级，且**不再需要**底图、四角、手点。

## 2. 载荷口径变了

`RouteOverlayPayload.homography` 从「底图像素 → 归一化」改成「**格坐标 → 归一化**」，
`strokes.points` / `markers` 从底图像素改成**格坐标**（`col, row`，`0..8 / 0..4`）。
`StageOverlay.vue` 仍然只做 `homography` 投影，**代码不用改**（线宽基准 `vw/910` 是视觉常量，与坐标无关）。

## 3. 取不到怎么办

解析投影需要三样：`pos` / `m_option[posType]` / 游戏客户区。任何一样拿不到就**不画**，
并写一行 `[route] 解析投影缺 ...`。**不再回退旧标定** —— 旧链路整组删掉，没有「两套都对不上」的模糊态。

> **2026-12-12 补（ADR-0194）**：这一行最初**没落地**（`overlayPayloadFor` 静默 `return null`），
> 于是「点路线没反应、日志也没有」；现在由 `projectionNow()` 统一写「缺哪几样」。
> 另外 `m_option` 表在发行版里原来根本没人读（ADR-0198 那条「发行版返回 `null`」的 debug 门槛），
> 已一并放开；同一块棋盘的**两套世界位置**也改由 `modelHomographyDetailed()` 自己试（ADR-0194 §2.1）。

## 4. 为什么要删 config 覆盖

2026-12-11 实测：`config.act3OverlayHomographyByPhase` 里那批手调 / 学习值会盖住代码常量
（`prep_shop_closed` 的 h13 差 0.05），影子读数因此从 16 px 跳到 191 px。
它们不在版本管理里、也说不清是哪次调的。既然解析投影不需要任何手调，就整组删掉，
避免以后再有人拿一份来历不明的单应盖上去。

### 3.1 换档要重画

解析投影的单应只对「画那一刻的 `posType`」成立：进作战、开关商店都会换档，相机位置跟着变。
所以覆盖层监听 `cameraPosType`，档位一变就重画已上屏的路线 / 棋盘格；
否则线会停在旧档上、整条偏掉（2026-12-11 用户提出）。

**助战 / 首领战（`posType` 27+）仍然不画**：这两档的路线还没确定，先保留
`showRouteFor` / `showTestFor` 开头的「这一档视角没有机位单，不画」判断（2026-12-11 用户定的）。
解析投影本身能算这些档，放开只是删掉那个检查 —— 等路线口径定了再说。

## 5. 边界

- 只读不变：`ReadProcessMemory`，没有新写入。
- 信息窗的「底图预览」仍用 `ACT3_STAGE_CALIBRATIONS`（格 → 底图），与屏幕无关，不动。
- 截图 JSON 不再需要 `corners` / `grid`，只留 `pos / posType / phase`（离线复算用）。
- 影子模式一并删除：切换后它就是唯一路径，没有「第二套」可比。

## 6. 验收

`pnpm type` / `pnpm verify` / `cargo check` 通过；verify 钉住：
`cameraProjection.ts` 的 `modelHomography`、`overlayPayloadFor` 走解析投影、
`ACT3_OVERLAY_HOMOGRAPHY_BY_PHASE` 与 `overlayHomography` **全仓不再出现**、
`Config` 不再有两个覆盖字段。
