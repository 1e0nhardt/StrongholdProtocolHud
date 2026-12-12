# ADR-0119：`AutoChessDataCenter` 找不回来时按类名兜底

> **决定**：扫描里的 `AutoChessDataCenter` 判定从「唯一锚点 `mode_*` 串 + 固定偏移 `+0x50`」改成三级：① 锚点多偏移（0x50 / 0x48 / 0x58 / 0x60 / 0x40 / 0x68）；② 上一轮那份还在就沿用；③ 都不行就**按对象头（类名）在堆里找实例**，再用 `read_center_scene` 收口。

## 1. 问题（2026-12-07 08:0x 那一局）

整局 `扫描：... scene=true status=true root=true center=false`，于是：

- 首领伤害 / 领袖总生命 / 每位玩家比例（都挂在 `center+0xF0` / `+0x88` / `+0xF8`）全空；
- 每名干员输出（`center+0xF0 → battleStatus → SelfBattleRoundStatus → BattleController → BattleLogger`）全空；
- `[probe]` / `[bossout]` 一整局几乎不打印。

用户看到的现象是「输出面板只是偶尔出现，大部分回合没有出现」——头一两回合有（首扫时 `center` 还在），
接下来每换一回合根对象重建、触发一次重扫，重扫又把 `center` 丢掉，之后整局都没有。

## 2. 为什么锚点法会失效

`find_data_center` 原来只认一种锚：堆里指向 `mode_*` 字符串的槽 `p`，对象 = `p - 0x50`（`modeId` 字段）。
换模式 / 客户端改字段时这一条可以完全不命中；而当时没有任何别的找法，`center` 就永远找不回来。

## 3. 三级兜底

1. **锚点多偏移**：`MODE_OFFS = [0x50, 0x48, 0x58, 0x60, 0x40, 0x68]`，每一格都按类名 + `read_center_scene` 校验，
   取「禁用盟约最多」的那份（与原来同一口味）。
2. **沿用上一轮**：`prev_center` 的类名还对就继续用（原来就有，保留）。
3. **按类名找实例**：`find_center_by_class` 用 `find_instances_by_class`（对象头 = 类指针）在全堆里找
   `AutoChessDataCenter` 实例，再 `read_center_scene` 收口。代价是扫一遍堆，所以只在 ①② 都失败时跑，
   不是每拍都跑 —— 重扫本身已经是秒级。

## 4. 代价与边界

- 第 3 级会多花几秒（一次重扫里最多一次），换来「整局都有 center」；重扫本来就在换回合时发生，用户感知是
  「换回合的读数延迟」，不是每拍卡顿。
- 只读：仍然只有 `ReadProcessMemory` + `VirtualQueryEx`，不写、不注入、不挂钩子。
- 没有 `center` 时其余读数不受影响（状态 / 出怪 / 记录板走的是别的对象），所以兜底失败时的行为与改动前一致。

## 5. 改到的文件

- `src-tauri/src/memrounds.rs`：`find_data_center` 的多偏移、`find_center_by_class`、`scan_scope` 的三级调用链
- `scripts/verify_hud.mjs`：断言锚点多偏移与按类名兜底都在
