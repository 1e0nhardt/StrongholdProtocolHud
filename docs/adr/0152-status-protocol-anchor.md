# ADR-0152：状态对象改走协议锚点（`ChangeStatusDn.sceneStatus`），类指针跨 HUD 重启缓存

> **决定**：状态对象不再只靠「形状 + 类指针」在 4~5 GB 堆里找。引导时一次认三个类
> （`AutoChessBattleSceneStatus` / `AutoChessBattleSceneChangeStatusDn` /
> `AutoChessBattleSceneAllStateSyncDn`），扫描时按协议类指针收 1~2 个协议实例，
> 直接 `[proto+0x18]`（302）或 `[proto+0x18+0x48]`（300）取 status；选型先取这一批，
> 旧的 `status_exact / status_chain / status` 三桶保留为兜底。三个类指针写
> `%APPDATA%/<id>/classes.txt`，HUD 重启后先按类名验一遍再复用。

## 1. 为什么

ADR-0149 / ADR-0150 之后状态对象的命中率已经从「整局 87% 缺失」压到 1~3%，但仍是
**扫描式**的：每趟全量要在 5.4~6.4 万个形状候选里收口，一次 2 s；HUD 重启后还要按名字
重新认类（5 s）。而 ADR-0151 的反汇编已经证明它有一条**指针路径**：

```
302：ChangeStatusDn（ProtocolRegistry 每 ID 缓存一个）
       +0x18 → AutoChessBattleSceneStatus（每拍原地 Read）
300：AllStateSyncDn（同上缓存）
       +0x18 allStateSyncData（结构体） +0x48 → 初始那份 status
```

协议对象每局只有 1~2 个，按类指针扫一遍就能拿到；status 是它的字段，不需要再猜。

## 2. 怎么改

1. **一次认三个类**：`class_from_names_split`（新）在映射区找三个名字串、在私有堆里
   一次扫完所有指向它们的槽；替代原来「一个名字串扫一遍」的 3 倍开销。认出来写进
   `STATUS_CLASS / PROTO_CLASS / ALLSTATE_CLASS`。
2. **候选多两列**：`probes_in` 多收 `proto` / `allstate`（`v == 类指针`，各上限 64 但实际 1~2 个）。
3. **选型顺序**：`proto_status`（由协议对象解出的 status）→ `status_exact`（ADR-0149）→
   `status_chain`（ADR-0148）→ `status`（按类名）。协议锚点不依赖形状与链头。
4. **缓存**：`Cache` 多 `proto_addr / proto_class / proto_is_allstate`；`cache_invalid` 发现
   status 地址失效时，先试 `status_from_proto(...)` 就地换一份，只有协议对象本身失效才重扫。
5. **重扫快路**：`find_status_only` 先读缓存的协议对象（O(1)），命中就返回，不再扫提示窗口。
6. **提示档不自断**：`scan_scope` 的 `prev_proto` 参数让「提示档没扫到协议对象」时仍能用上一拍
   缓存的协议对象把 status 接回来，不会白掉一拍。
7. **跨 HUD 重启缓存**：`classes.txt`（三行 `status=/proto=/allstate=`）在学到/换值时写入，
   启动时按游戏 pid 只读一次、逐个用类名验证；验不过就当没读到（游戏重启过），退回按名字认。

## 3. 边界

- `sceneStatus` 在第一个 302 之前可能是 **null**：此时用 300 的 `allStateSyncData.sceneDetail`；
  两者都取不到 → 退回旧三桶（不会比以前更差）。
- 协议类名与 `+0x18` / `+0x18+0x48` 是**构建相关**的（ADR-0151 的方法表/RVA 可复核）；
  每次客户端整包更新后跑 `pnpm dump`，并拿一局看 `[scan] 协议=`。
- `classes.txt` 只存三个 `Il2CppClass*`，**不写游戏内存**；文件里的地址跨游戏进程无效，
  所以按 pid 重读、按类名校验，验不过自动重认。
- 旧三桶一个都不删：协议锚点失效（类名变了 / 对象被换掉）时它们仍是兜底。

## 4. 诊断

- `[scan]` 行多一列 `协议=`（302+300 的实例数，正常 1~2）；
- `[proto]`（debug）打印认类结果与 `classes.txt` 读回情况；
- 走快路时 `[status] 只找状态对象命中 0x…（N ms，没做全量重扫）` 的耗时应在 0~1 ms。

## 5. 验收

下一局：

1. `[scan]` 的 `协议=` 为 1~2，`状态选=0x…` 与旧路径一致；
2. `[poll] status_addr=false` 只剩换回合的单拍（不再出现整段缺失）；
3. 局内全量扫描只发生在开局/换局；`[nostatus]` 不应再出现连续重扫；
4. HUD 重启后第一趟全量**不再**多花 5 s 认类（`[proto] 类指针从缓存读回（3/3）`）。

## 6. 实测（2026-12-10 19:15~20:05，HUD 19:14 重启后第一局）

- `[poll]` **289 拍，`status_addr=false` 0 拍**；
- `[nostatus]` 只有 1 次（开局换对象），下一次全量 **1.4 s** 就接回（`服务端状态=true`）；
- `[scan]` 的 `协议=` 为 2~3、`类=` 1~2；全量 14 趟 / 49 分钟（首趟 8.2 s 含认类，其余 1.2~1.4 s）；
- `bondLayers` **542 行，R1~R15 全齐**（上一版 R1 缺层数的那类没有复现）；
- `classes.txt` 于 19:16 写入（这一版第一次运行）；「重启后从文件读回」这条路径尚未实机验证。
