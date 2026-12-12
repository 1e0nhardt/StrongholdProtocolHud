# ADR-0197：相机探针补「每档机位表」，先落一份 debug 取数

> **编号说明**：本篇原编号 ADR-0170，与「出怪卡的攻击性」那篇同号；2026-12-13 改为 ADR-0197，
> 正文与章节号未改。引用本篇的地方一律用 ADR-0197。

> **决定**：debug 构建的相机探针在**换档 settle 那一拍**额外 dump 四个东西 ——
> `AutoChessCameraPlugin` 的 `m_option` 全表（`PositionType → Param`）、
> `CameraController.m_originPos` / `m_overrideScale`、`CameraSettings` 的条目数、
> 以及当前 `posType` 下这些读数的结构化一行日志。
> 目的是**离线解出「格 → 屏幕」的解析投影**（ADR-0073 §4 一直没做完的那一步），
> 为「不再依赖每张战场底图四角」提供依据。发行版不跑，覆盖层行为一行不动。

## 1. 为什么要补这一份

覆盖层现在是「格 → 底图（每场地四角）→ 屏幕（三档相位单应）」两层。用户 2026-12-11：
「每局地图随机、有些地图权重还下调了，很难把全部战场的图拿齐」——**卡的是四角，不是相位**。

离线诊断（`.dev/_affine_check.py` / `_cam_convention.py` / `_cam_fit.py`）确认了两件事：

1. **格 → 屏幕是透视**，不是仿射。用现成标定把 9×5 四角投到像素，左右两组对边夹角
   17~26°（m03 / m06 / m10 都一样），上下对边只有 0.1~1.1°。所以不能用仿射近似。
2. **「固定姿态、只位置变」拟合不上**。用三档 `pos` + `quat` + `fov` 拟合共享相机模型，
   RMS 40~70 px（目标个位数）；可日志里三档的 `quat` / `fov` 一字不差
   （`(-0.2588,0,0,0.9659)` / `40.00`）。说明 `m_cacheCameraRotation` / `m_cacheFov` 只是
   缓存（俯角 + 默认 fov），**真正决定投影的字段还没读到**。

## 2. 已经找到的那张表

`.dev/memprobe/opt.txt`（同一局）里插件 `+0x30` 是 `Dictionary<PositionType, Param>`，
35 个条目、每档 4 个 f32：

```
[1] = (-15.500, -2.500, 1.000, 0.000)    准备·手牌
[5] = (-17.500, -4.000, 1.000, 0.000)    准备·商店
[23]= (-14.700, -1.500, 1.000, 0.000)    自机作战
```

与同一局 `plug.txt` 的实时位姿逐档对齐后，**`pos.y − 表.x`、`pos.z − 表.y` 是常数**
（同一局：`-4.81` / `-7.76`），三档的差值也逐一命中（表差 `-2.0` / `-1.5` = pos 差
`-2.0` / `-1.5`）。作战那档 `pos.y` 的常数跳到 `24.19`（差 29）——正是 ADR-0126 记的
m03↔m06 世界平移 29，说明 **`pos` 的绝对值混了「地图在世界里怎么摆」，这张表给的才是
每档自己的相对机位**。

也就是说：解析投影的入口不是 `m_cacheCameraPos` 的绝对值，而是 `m_option[posType]`
的相对偏移 + 一个地图原点。`m_originPos` / `m_overrideScale` 很可能就是那个原点与缩放。

## 3. 取什么、在哪

| 对象 | 偏移 | 读法 | 用途 |
|---|---|---|---|
| `AutoChessCameraPlugin.m_option` | `+0x30` | `Dictionary`，Entry 24 B（`key@8` / `value@0x10`），Param 是值类型、4 个 f32 内联 | 每档机位表 |
| `CameraController.m_originPos` | `+0x90` | 4 个 f32（`Vector3` + 邻位） | 地图原点 / 场景根 |
| `CameraController.m_overrideScale` | `+0x9C` | 4 个 f32 | 缩放覆盖 |
| `CameraSettings`（插件 `+0x28`） | `+0x10` | 只读 `_count` | 判断它是不是另一张表 |

`Dictionary` 的布局沿用 [ADR-0137] 的探测口径（`count` 试 `+0x18` / `+0x20`，
entries 在 `+0x18..=+0x50` 里逐指针验），**不写死偏移**。Param 是值类型，
`entry+0x10` 起连续 4 个 f32；同时把 8 字节原样打出来，万一这版是引用类型也能看出来。

**2026-12-11 实机两轮都没取出来**（`dict` 指针有值、条目为空；`origin` / `overrideScale` /
`perspective` 全读到 0），所以补丁再加两条 raw：`camera_option_raw`（`dict+0x10..+0x60` 每 8 字节）
与 `camera_ctrl_raw`（`cam+0x80..+0xC0` 按 f32 两两摊开），并让 `camera_option_table` 试
`+0x30/+0x40/+0x50` 三个槽。目的是一轮定位这一版 `Dictionary` 的真实字段顺序，不再靠猜。

## 4. 日志口径

换档 settle 那一拍写两行，`posType` 在前，方便和 `[camera] settled` / 截图 JSON 对齐：

```
[camera-opt] posType=5 pos=(-21.500,-22.310,-11.760) fov=40.00 origin=(…) scale=(…)
[camera-opt] table 35 条: 1=(-15.500,-2.500,1.000,0.000) 5=(…) 23=(…)
```

只在 debug 构建写（`cfg!(debug_assertions)`）；release 一行都不多。

## 5. 边界

- 仍只读：`VirtualQueryEx` + `ReadProcessMemory`，不写内存、不注入、不挂钩子。
- **不改覆盖层任何行为**：三份相位单应、`m_cache*` 位姿、档位判定、学习表一律不动。
- 这是**取证**不是实现：读完这一份，下一份 ADR 才决定「用 m_option 算投影」怎么接。
- 表里没有的档（`CUSTOM_CHARACTER` / 越界 key）跳过，不猜。

## 6. 验收

`pnpm docs:index` 登记本篇；`pnpm verify` 钉住：`maybe_probe_camera` 里有
`[camera-opt]`、`dump_camera_frame`、`m_option` 的 `+0x30`、`m_originPos` 的 `+0x90`，
且新代码在 `debug_assertions` 内。

## 7. 离线复算结果（2026-12-11，先于实机取数）

用现成的 10 个场地 × 3 档标定值做联合拟合，已经把公式解出来了 —— 详见
[`research/相机解析投影.md`](../research/相机解析投影.md)：

- `P = O + col·A + row·B` → `R·(P − pos)` → 透视投影；
- `R = qmat(quat)ᵀ`，`A/B/F/CX/CY` 是常量，**RMS 6.9 px、最坏 20.8 px**；
- 只剩「每场地 3 个数的平面原点 O」未知 —— 所以实机取数的重点变成
  **验证 `m_originPos` 是不是 O**（本 ADR 采的 `+0x90` 那格）。

