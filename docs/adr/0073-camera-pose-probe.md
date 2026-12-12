# ADR-0073：把路线覆盖层的机位改成「读相机位姿」，先落一个探针

> **决定**：路线覆盖层的「底图像素 → 屏幕」这一段，从「按阶段拍一张截图反解单应」改成**读游戏自己的相机位姿**（`CameraController` 的 `m_cacheCameraPos` / `m_cacheCameraRotation` / `m_cacheFov` + `AutoChessCameraPlugin.m_positionType`），第一次先用一个 debug 探针把实机读数打进 `app.log`，确认字段与公式后再接进覆盖层。

## 1. 为什么要换

ADR-0071 的机位单应是从**一张准备阶段截图**反解的，只对那一档相机成立。准备阶段本身就有**两档机位**（商店打开 / 商店关闭，用户 2026-12-03 明确），再加上作战、首领战 —— `AutoChessCameraPlugin.PositionType` 里就写着 `LEFT_PREPARE=1` / `LEFT_SHOP=2` / `LEFT_BATTLE=3` / `RIGHT_*` / `MID_BATTLE` / 首领战一堆档位。换档 = 换机位，单应就偏（实测「整体偏移」）。

相机位姿是游戏自己算的，读它就不需要「猜」：准备 / 作战 / 首领战换档时，投影跟着换；商店开关切换也会各记一行。

换档有补间（`m_moveTime`）：切过去那一拍读到的位姿还在路上，所以探针在换档时记一行 `change`，等补间时间 + 400 ms 再记一行 `settled` —— **做投影只用 `settled` 那行**。

## 2. 读什么、在哪

| 类 | 字段 | 偏移 | 用途 |
|---|---|---|---|
| `CameraController`（`SingletonMonoBehaviour<CameraController>`） | `m_cacheCameraPos` `Vector3` | `0xD8` | 相机世界坐标 |
| 同上 | `m_cacheCameraRotation` `Quaternion` | `0xE4` | 朝向 |
| 同上 | `m_cacheFov` `float` | `0xF4` | 垂直 FOV |
| 同上 | `m_originPos` `Vector3` / `m_overrideScale` `float?` | `0x90` / `0x9C` | 地图原点 / 缩放覆盖 |
| 同上 | `m_cameraPosition`（枚举）/ `plugin` | `0xA4` / `0xC8` | 相机档 / 相机插件 |
| `AutoChessCameraPlugin`（`CameraController.Plugin`） | `m_option` `Dictionary<PositionType, Param{Vector3 position; float size}>` | `0x40` | 各档位姿与尺寸 |
| 同上 | `m_positionType` / `m_moveTime` | `0x4C` / `0x48` | 当前档 / 移动时长 |

**读不到**：`Camera.worldToCameraMatrix` / `projectionMatrix` 在 dump 里是 `[NativeProperty]`，没有托管字段；`Transform` 的 position/rotation 也是 native。所以走「位姿 + FOV 自己算投影」，不读矩阵。

**格 → 世界**的另一半：`GridPosition{ row, col }` + `asLocalPosition`、`TileGraphic._gridPos@0x20`、`AutoChessMapAreaManager.m_mapLROffset@0x30 / m_mapUDOffset@0x34`。

## 3. 怎么找到 `CameraController`

它没有从数据对象出发的指针链（`AutoChessBattleSceneData` 的 11 个 module 里没有它），所以**先按形状筛**：

- 第一次实机（2026-12-03 09:0x）用「位姿 + 四元数 + FOV」筛，**一个都没命中**：那三个是 `m_cache*`，只在相机移动时写，开局那几拍还是 0。改成筛**引用**：`_camera@0x18`、`plugin@0xC8`、`m_cameraPosition@0xA4`；插件按 `controller@0x18` + `m_option@0x40` + `m_positionType@0x4C` 筛。
- 形状过完再 `class_name == "CameraController"`（或 `AutoChessCameraPlugin`）收口；插件命中的话沿 `controller@0x18` 回指拿控制器。这一遍扫全堆，**只在 debug 构建跑一次**（地址缓存起来）；之后**每次 `m_positionType` 变化**写一行 `[camera] type=… pos=… rot=… fov=…`。
- 没命中时把候选**类名直方图**（前 12 个）打进日志 —— 下一轮照着调形状，不用再猜。

## 4. 下一步（探针确认后）

1. 用探针读出的一次位姿 + 一张准备阶段截图，反解「格子 → 世界平面」的**原点与格子大小**（一次性，按战场缓存）；
2. 之后覆盖层直接用 `位姿 + FOV + 屏幕尺寸` 现算投影，换档自动跟；
3. 探针从 `poll` 里摘掉（或只在 `--dump-camera` 时开）。

## 5. 边界

- 仍然只读：`VirtualQueryEx` + `ReadProcessMemory`，不写内存、不注入、不挂钩子。
- 探针是**诊断**，不是常驻逻辑：debug 构建 + 扫描一次 + 档位变化时一行日志；发行版不跑（`cfg!(debug_assertions)`）。
- 位姿是「这一拍」的快照：相机做补间（`m_moveTime`）时读数会连续变化，探针只取一次，公式验证要在静止的那一拍对。

## 6. 校验点

- `pnpm verify`：`camera_in` / `maybe_probe_camera` / 四个偏移 / `[camera]` 日志都在。
- 实机：debug 构建进任意一关，`app.log` 出现 `[camera] addr=… pos=(…) rot=(…) fov=… camPos=… pluginType=…`。
