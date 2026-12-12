# ADR-0078：相机实例只能从插件链认，位姿偏移实测有效

> **决定**：`maybe_probe_camera` 找相机本体改成**只走指针链**：`AutoChessCameraPlugin@+0x18` → `CameraController`，用「`+0x18/+0x20/+0x28` 是 `Camera`、`+0xC8` 回指插件、四元数平方和 ≈ 1、`fov` 在 1..=170」收口；换档触发从「插件上的档位枚举」改成「**读到的位姿变了**」。位姿偏移不动（`pos@0xD8` / `quat@0xE4` / `fov@0xF4`）。

## 1. 怎么定下来的

独立探针 `.dev/memprobe`（提权跑、只读，不碰 HUD）在 2026-12-03 22:4x 的实机 dump 里直接给出了答案：

```
=== 回指 controller 0x31B986500(CameraController) ===
ctrl 指针槽 : +0x018=Camera +0x020=Camera +0x028=Camera +0x030=Transform … +0x0C8=AutoChessCameraPlugin
ctrl f32 图 : +0x0d8=-21.500  +0x0dc=-22.310  +0x0e0=-11.760    ← 位置 x/y/z
              +0x0e4=-0.259   +0x0e8=0        +0x0ec=0   +0x0f0=0.966  ← 四元数，平方和 = 1.000
              +0x0f4=40.000                                     ← 垂直 FOV
```

三个结论：

1. **偏移一直是对的**（和 dump 2.7.91 一致）。之前 `pos` 读出 `-1.66e34` 这种垃圾浮点，不是偏移的问题。
2. **错在「挑哪个对象」**：按名字反查 `CameraController` 只得到 1 个类指针，而「对象首字 == 类指针」扫出来的 8 个候选全是元数据里成片的假阳性（它们的 `+0x18` 是 `Camera` 之类的东西只在对真身上成立）；真身 `0x31B986500` 反而不在候选里（同一台类有两个 TypeInfo，对象挂在另一个上）。
3. **插件身上的 `m_option` / `m_positionType` 这一版换了位置**：`+0x30` 才是 `Dictionary`2`（36 条），`+0x4C` 恒为 0 —— 所以以前「档位变了才记一行」的触发方式在实机上一次都不会触发。

## 2. 怎么改

- 定位：`class_from_name("AutoChessCameraPlugin")` → `instances_of_any`（一遍扫堆找这一类指针的实例）→ 逐个读 `+0x18`，只认「目标对象类名 == `CameraController`」的那条链。
- 校验（四条全过才采用）：三个 `Camera` 引用 / `+0xC8` 回指插件 / `quatNorm ∈ 0.5..=1.5` / `fov ∈ 1..=170`。不过就写一行 `[camera] 候选 …` 打分明细，加一行布局 dump（`layout_line`），下次照着改。
- 触发：**位姿变了才记**（`change` → 1.1 s 后 `settled`）。换机位的直接证据就是位姿变了，不再依赖那个恒为 0 的枚举。
- 扫堆只做一次（`ADDR` 缓存 + `SCANNED` 按场景地址复位），`instances_of_any` 把「多个类各扫一遍」压成一遍。

## 3. 边界

- 仍然只读、debug 构建、每局最多定位一次。
- 探针工具留在 `.dev/memprobe`（不进仓库）：以后再要查字段，先在那儿跑通，再改这里。
