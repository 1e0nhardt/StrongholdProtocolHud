# ADR-0151：dumper 补方法表（方法 RVA），给「生命周期」这类问题一条静态反汇编的路

> **决定**：`scripts/il2cpp_dump.py` 增加 `--methods`：从 `global-metadata.dat` 的 methods /
> parameters / images 表读出方法定义与签名，从 `Il2CppCodeGenModule.methodPointers` 按
> **模块内 RID** 取方法指针，输出方法 RVA。配 `--class` 只打几个类；不带 `--class` 写
> `.data/il2cppdump/methods_<tag>_<sha8>.tsv`（不入库）。

## 1. 为什么

HUD 的字段表（`mini_*.tsv`）只有「类 / 字段 / 偏移」，回答不了「这个对象什么时候 new、
什么时候释放、`Read()` 是复用还是重建」—— 这些在方法体里。旧仓的 `dump.cs`（09-24 构建）
有方法签名和 RVA，但没有方法体，而且**不是现构建**（字段布局已漂，见 ADR-0149 / 时间线 §7）。

所以补的不是「再跑一遍 Il2CppDumper」，而是**现构建的方法索引**：拿到 RVA 之后，用
Ghidra/IDA 打开本机 `GameAssembly.dll` 就能看目标函数的汇编，不需要注入、不需要挂钩子。

## 2. 怎么取

| 数据 | 来源 | 口径 |
|---|---|---|
| 方法定义 | metadata `methods` 表（v29，0x20 一条） | `name@0x00` / `declaringType@0x04` / `returnType@0x08` / `parameterStart@0x0C` / `token@0x14` / `flags@0x18` / `paramCount@0x1E` |
| 参数类型 | metadata `parameters` 表（0x0C 一条） | `nameIndex@0` / `token@4` / `typeIndex@8` |
| 模块 | metadata `images` 表（0x28 一条） | `nameIndex@0` / `typeStart@8` / `typeCount@0xC` |
| 方法指针 | PE 里的 `Il2CppCodeGenModule` | 按模块名字符串反查；`+0x08 = methodPointerCount`、`+0x10 = methodPointers` |
| 下标 | `token & 0xFFFFFF`（模块内 RID，从 1 起） | **`methodPointers[RID-1]`** |

类型定义上方法区间的偏移是实测的：`methodStart@0x24`、`methodCount@0x44`（u16）——
和字段的 `fieldStart@0x20` / `fieldCount@0x48` 并排；用「每个类型的方法区间里
`declaringType == 该类型`」在 52,271 个类型上全量对拍过。

## 3. 证据（2026-12-10，11-24 / 2.8.01 构建）

- 方法表 **329,662** 条；`Il2CppImageDefinition` 95 个模块；
- 每个模块的 `methodPointerCount` 与 metadata 里该模块的方法条数**逐个相等**
  （Assembly-CSharp 227,964 = 227,964；mscorlib 14,069；ThirdPartyAssembly 12,671……），
  这是「找对了 codeGenModule、下标没差一」的最强校验；
- Assembly-CSharp 的 RID 正好是 1..227,964，数组长度也是 227,964 → 下标只能是 `RID-1`；
- `AutoChessBattleSceneStatus::Read` = `0x029e21c0`、`.ctor` = `0x029e24a0`；前 16 字节
  `48 89 5c 24 08 57 48 83 ec 20 80 3d …` 是标准的 IL2CPP 函数序言 + hotfix 分支；
  参数解析出 `Read(IStreamReader)`、返回 `void`；
- 同一模块里 `AutoChessBattleServer._HandleAllStateSync` = `0x029e3290`、
  `_HandleStateChanged` = `0x029e4920`；`AutoChessBattleSceneChangeStatusDn.OnRead` =
  `0x029dfed0`（这是 `302` 的入口）。

## 4. 限制（必须知道）

- **只有 RVA，没有方法体**：这份表不反编译；要体就用 Ghidra/IDA 看 `GameAssembly.dll`。
- **泛型方法 / 抽象方法 / PInvoke 的 RVA 是 0**：泛型方法的代码在 `methodSpecs` 的实参实例里，
  这份表不展开；0 不代表「没有这个方法」。
- **RVA 是构建相关的**：和字段表一样，客户端一更新就重跑 `--methods`，不要跨构建套用。
- 模块名反查依赖 PE 里的 `"<模块名>.dll"` 字符串；若某构建把模块名换到别处，
  `find_codegen_module` 会返回 `None`，该模块的方法 RVA 全为 0（不会给出错的地址）。

## 5. 用途

拿到 RVA 之后，三条函数能回答生命周期问题：

1. `AutoChessBattleSceneChangeStatusDn.OnRead`（302）——`sceneStatus` 是每包 new 一个、
   还是复用同一个对象再 `Read()`；
2. `AutoChessBattleServer._HandleStateChanged` —— 302 之后谁拿着这份对象、旧对象怎么处理；
3. `DataConverter.Refresh(AutoChessBattleSceneStatus, SceneStateData)`（`0x00bf0ab0`）——
   服务端对象怎样被拷进客户端镜像 `SceneStateData`。

## 6. 验收

```powershell
python scripts/il2cpp_dump.py --methods --class AutoChessBattleSceneStatus
# // Torappu.UI.AutoChess.Server.AutoChessBattleSceneStatus
#   0x029e21c0  void Read(IStreamReader)
#   0x029e24a0  void .ctor()
```

`pnpm verify` 增加静态断言：脚本里有 `--methods`、`MD_SIZE = 0x20`、`TD_METHODCOUNT = 0x44`、
`find_codegen_module` / `MethodRvas`，且本篇存在。

## 7. 首用：302 的分配语义（2026-12-10）

拿到 RVA 之后立刻用 capstone 反汇编了几处（本机临时装，不入库）：

- `AutoChessBattleSceneChangeStatusDn.OnRead`（`0x029dfed0`）：
  把**已有的** `[this+0x18]` 当参数传进一个泛型读取 helper，返回值再写回同一格；
- 该 helper（`0x04770110`）的控制流是 `if (instance != null) 跳过实例化; else 走实例化 helper`
  （`0x0454e4d0`，里面能看到 `System.Type::GetTypeFromHandle` / `HasElementType`，
  是 Activator 风格，不是裸 `object_new`），然后对实例调反序列化。
  **即：同一个 302 协议对象反复复用同一份 status；只有字段为 null 时才实例化一份新的**；
- `_HandleStateChanged`（`0x029e4920`）→ `AutoChessBattleSceneData::FillWithSceneStatus`
  （`0x028f86b0`）：这个函数里依次调
  `DataConverter.Refresh(roundEnemies→SceneRoundEnemyData)`（`0x00beeaa0`）、
  **`Refresh(status→SceneStateData)`（`0x00bf0ab0`）**、
  `Refresh(spPreparation→NChooseOneStateData)`（`0x00bf0730`）、
  `FillWithPreparationStatus`（`0x028f8210`）、以及结算 / 首领 / 自战 / 联防 / 首领战各自的
  `Refresh`，最后还 `new` 出 12 个 `Scene*Data` module —— 302 之后整份镜像就是在这里重建的；
- `_HandleAllStateSync`（`0x029e3290`）→ `FillAllStateSync` / `FillWithPreparationStatus` /
  `AutoChessBattleSceneStateData::Fill`：300 是整份初始化。

这解释了实测里的两件事：局内 status 地址稳定（R1→R3 同一个）；而「多份」来自**不同持有者**
（不同协议对象 / 历史快照 / 客户端镜像），不是每拍 new。

> 边界：`0x04770110` 是泛型实例化，`0x0454e4d0` 是运行时 icall，两者都不在方法表里，
> 上面的「分配」结论来自控制流（`test rdi,rdi; jne` 跳过实例化），不是符号名。
> **还没定**的是「协议对象（`ChangeStatusDn`）本身是不是每包复用」—— 这决定同一局里会不会
> 出现第二份 status；要追 `ChangeStatusDn..ctor`（`0x029dff70`）的调用方与协议池。

## 8. 协议对象是缓存的（首用 2，2026-12-10）

沿着「协议对象是不是每包 new」继续追，答案在 `ProtocolRegistry`：

```csharp
// Torappu.SocketNetwork.ProtocolRegistry
List<Func<Protocol>> m_creators;   // +0x10
List<Protocol> m_protocols;        // +0x18  ← 缓存实例
Dictionary<NetMsgID,int> m_idFinder;   // +0x20
Dictionary<Type,int> m_typeFinder;     // +0x28
```

`_GetProtocol(int index)`（`0x02bb71d0`）的控制流：

1. 先取 `m_protocols[index]`，**非 null 直接返回**；
2. 为 null 才取 `m_creators[index]()` 造一个；
3. 造出来的写回 `m_protocols[index]`，再返回。

`Get(NetMsgID)`（`0x02bb7090`）只是先查 `m_idFinder` 把 ID 换成下标，再走同一条。

所以：

- **每个协议 ID 在 registry 里只有一个实例**，302 反复 `OnRead` 的是同一个
  `ChangeStatusDn`；它的 `sceneStatus` 字段因此长期存在；
- registry 的生命周期 ≈ 一局（进局建、离场销毁）——这解释了「**每局一个新地址**」，
  而局内地址稳定；
- 另一份长期存在的是 `AllStateSyncDn.allStateSyncData.sceneDetail`（300 的初始快照，
  `AutoChessBattleAllStateSyncData` 是结构体，`sceneDetail` 是里面的类引用），
  它和 `ChangeStatusDn.sceneStatus` 是**两个协议对象各自那份**——这就是局内看到
  「加载份 + 当前份」的来源。

至此「协议对象池」的疑问关闭：**复用，不是每包 new**。

## 9. 附：客户端镜像其实带层数（2026-12-10）

顺路反汇编了盟约的拷贝函数，发现一个与旧结论相反的漂移：

- 11-24 构建的 `GarrisonBond` 是六个字段：
  `bondId@0x10 / charCnt@0x18 / isActive@0x1C / stackPersistCnt@0x20 / stackTmpCnt@0x24 /
  stackCnt@0x28`；
- `DataConverter.Refresh(AutoChessBattleChessBondInfo→GarrisonBond)`（`0x00bee9f0`）逐格拷：
  `0x14→0x20`、`0x18→0x24`、两者相加 `→0x28`、`0x1C→0x18`、`0x20→0x1C`。

也就是说**客户端镜像现在也带真层数**（0x20 持久 / 0x24 临时 / 0x28 合计），旧结论
「客户端那份只有人数」只对更早的构建成立。HUD 目前仍以服务端 status 的 `stackCnt` 为准
（镜像可能滞后），只读 0x18/0x1C 两格做人数与激活。

**实测（2026-12-10 20:05 局，473 条同回合 / 同玩家 / 同盟约对比）**：客户端 `total` 与服务端
`layer` **408 条相等、65 条偏低（14%）、没有一条偏高**；偏低集中在 6 / 7 / 9 / 11 / 12 / 13 回合，
最大差 55→25、37→0。说明镜像不是同一拍的拷贝，而是**滞后快照**。
**结论：不能拿它兜底**（会把层数报低）；`RecBond.persist/tmp/total` 只留作诊断，层数以服务端为准。
除非做一支「同一拍把两边都读出来」的探针，否则不采用镜像层数。
