# ADR-0198：覆盖层加「影子模式」——解析投影与标定并行，只记日志不切换

> **编号说明**：本篇原编号 ADR-0171，与「网络旁路改走进程内 raw socket」那篇同号；2026-12-13 改为
> ADR-0198，正文与章节号未改。引用本篇的地方一律用 ADR-0198。

> **2026-12-11 已被 ADR-0199 取代**：实机验证完成（三档 16.5 / 14.4 / 20.7 px），影子模式已删除，覆盖层改走解析投影唯一路径。
> **2026-12-12 再补（ADR-0194）**：下面那句「命令只在 debug 构建给 `option`，发行版返回 `null`」只对影子模式成立 ——
> 解析投影成了唯一路径之后，这条约束变成「发行版覆盖层恒不画」，已改为与构建无关地读表。

> **决定**：路线覆盖层在**照常按现有标定画线**的同时，用调试命令拿到
> `pos` / `quat` / 当前档 `m_option` / 游戏客户区尺寸，按 `research/相机解析投影.md` §4.1
> 的公式再算一套「格 → 屏幕」，两套在**格四角**上逐点比较，写一行
> `[route-shadow]`。**渲染一点不换**，等这一行在实机连续几局都稳定在 8–16 px 再谈切换。
> 命令只在 debug 构建给 `option`，发行版返回 `null`（影子模式不跑）。

## 1. 为什么先影子

解析投影已经把公式与常量定下来了（[`research/相机解析投影.md`](../research/相机解析投影.md)）：

```text
P = O + col·A + row·B
rel = R · (P − pos)
x = CX + F·rel.x/rel.z,  y = CY − F·rel.y/rel.z
O = (pos − m_option[posType]) + K
```

离线 + 一轮实机（m10 三档）复核到 **8–16 px 平均、最大 34 px**。但它还没在「真实对局里点路线」
这条链上跑过 —— 覆盖层要的是「格 → 归一化客户区」，而标定链路还多一层底图四角，
两套坐标系的换算、DPI、客户区尺寸都可能出岔子。直接替换的风险是「某档突然爆掉，用户只看到线飞了」。

所以先并行、只记日志：**画出来的线还是旧的，日志里多一套新线**，两者逐角对比。

## 2. 取什么

新增 debug 命令 `camera_projection_state()`：

| 字段 | 来源 | 用途 |
|---|---|---|
| `pos` | `CAM_LAST_POSE[0..3]`（`m_cacheCameraPos`） | 公式输入 |
| `quat` | `CAM_LAST_POSE[3..7]`（`m_cacheCameraRotation`） | `R = qmat(quat)ᵀ` |
| `fov` | `CAM_LAST_POSE[7]`（`m_cacheFov`） | 只做量级核对 |
| `posType` | `CAM_POS_TYPE` | 查表 + 相位判定 |
| `option` | `m_option[posType]` 的 `(x, y, z, size)` | `O` 的平移分量 |
| `client` | `overlay::game_window()` 的 `(w, h)` | 归一化换算 |

`option` 来自探针在换档 settle 时缓存的 `CAM_OPTIONS`（ADR-0197 读到的 35 条）；
**读不到就是 `null`，前端跳过影子**，不猜。

## 3. 日志

每次点「路线」（以及路线测试）写一行：

```
[route-shadow] phase=prep_shop_open posType=7 stage=m10-1 pos=(-21.5,-22.31,-11.76) \
  model=[(x,y)…4 角] cal=[(x,y)…4 角] d=[8.1,11.2,9.7,10.3] max=11.2
```

- `model` 是解析投影的四角（**客户区物理像素**）；
- `cal` 是现有链路的四角（`stageCalib` → `overlayHomography` → × 客户区）；
- `d` 是逐角欧氏距离，`max` 进摘要，便于一眼看出有没有爆。

只写这一行，不改 `[route]` 的现有字段。

## 4. 常量放哪

`src/cameraProjection.ts`：`A`、`B`、`F`、`CX`、`CY`、`K` 六个常量 + 两个纯函数
（`cameraModel(view, col, row)` / `R = qmat(quat)ᵀ`）。**与 `stageCalibrations.ts` 并列、互不依赖**：
影子模式不读底图四角，标定链路也不读这里。

## 5. 边界

- **不改渲染**：`overlayPayloadFor` 的 `strokes` / `markers` / `homography` 一行不动，影子只写日志。
- 不删 `ACT3_STAGE_CALIBRATIONS` / `ACT3_OVERLAY_HOMOGRAPHY_BY_PHASE`。
- 发行版没有 `option`，影子自然不跑；命令本身无害。
- 仍只读：还是 `ReadProcessMemory`，没有新写入。

## 6. 验收

`pnpm type`、`pnpm verify`、`cargo check` 通过；verify 钉住命令名
`camera_projection_state`、前端调用、`[route-shadow]` 日志、`src/cameraProjection.ts` 六个常量，
以及「影子不写进 payload」。
