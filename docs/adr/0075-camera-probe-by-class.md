# ADR-0075：相机探针改按类名定位（形状筛不收敛）

> **决定**：`maybe_probe_camera` 找 `CameraController` / `AutoChessCameraPlugin` 的方式，从「按字段形状在堆里筛」改成「**按类名定位，再扫实例**」：`class_from_name`（元数据里按名字串反查类指针）→ `instances_of_class`（扫「对象首字 == 类指针」）。同时把这个一次性扫描按局放开（场景对象变了允许重新定位一次）。

## 1. 现象

ADR-0073 的探针第一次实机（2026-12-03 19:3x）没命中，日志：

```
[camera] 形状候选 控制器=2567872 插件=2013187（3391 ms）类名：List`1×115501 Node×112789
          JProperty×92844 EasingFunction×63874 I#G|×43469 … （前 12 名里没有 CameraController）
```

两个问题叠加：

1. **形状筛不收敛**：`CameraController` 的字段几乎全是引用（`_camera@0x18` / `_offset@0x30` / `plugin@0xC8`），"三个指针非空 + 一个 0..=8 的枚举" 在托管堆里有**两百五十万个**对象成立，真正的控制器混在里面也挑不出来，类名统计全是 `List`1` / `Node` / `JProperty` 这种噪声。
2. **一局没命中就再也不试**：`SCANNED` 一旦置位就永不复位，后面每局都直接 return —— 实际上等于这条探针只跑第一次。

## 2. 怎么改

用仓库里扫状态对象时已经在用的两段式（精确、无形状假设）：

| 步骤 | 函数 | 干什么 |
|---|---|---|
| ① 类指针 | `class_from_name(h, regions, "CameraController")` | 在元数据里找名字串，再反查「值 == 名字串地址」的那台 TypeInfo |
| ② 实例 | `instances_of_class(h, regions, cls, 8)` | 扫「对象首字 == 类指针」的地址（8 字节精确比较） |

- 控制器实例优先；没有控制器实例就退插件实例，再沿 `AutoChessCameraPlugin.controller@0x18` 回指拿控制器。
- 日志先写一行 `[camera] 类名定位 控制器类=N 实例=M 插件类=K（X ms）`：`N=0` 说明这个名字在元数据里就没有（要么类名不对，要么版本换了），`N>0 而 M=0` 说明实例还没创建 —— 两种失败在日志里分得开。
- `SCANNED` 按「场景地址」复位：换局时允许重新定位一次。
- **不在对局里也跑一次**：`CameraController` 是全局单例（主菜单就存在），所以探针在挂上进程后先认一次类名 —— 这样「名字对不对、实例有没有」不用打一局就能从 `app.log` 看出来（以前要求 `status_class != 0`，等于必须先开一局）。

## 3. 边界

- 字段偏移没动（`m_cacheCameraPos@0xD8` / `m_cacheCameraRotation@0xE4` / `m_cacheFov@0xF4` / `m_positionType@0x4C` / `m_moveTime@0x48`），改的只是「怎么找到那个对象」。
- 仍然是 debug 构建、每局最多一次、只读。
- 形状筛那版实现（`camera_in`）整段删掉：它在这一版客户端上一次都没收敛过，留着只会让人以为还有别的定位路径。
