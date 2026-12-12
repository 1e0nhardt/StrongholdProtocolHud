# ADR-0045 准备阶段就能读到的「本局场景数据」（禁用盟约 / 首领）

> **决定**：本局场景数据 `SceneGameData` 在进作战前就已在内存里。用 `mode_` 字符串槽反推对象（槽 − 0x10）、类名 `SceneGameData` 收口，同一遍扫堆顺带读出 `bannedBonds` / `bossId` / `hiddenBossId` / `selfIndex`；没有出怪表也返回场景数据。

- 相关：ADR-0042（出怪识别）· ADR-0043（实机状态）· ADR-0038（OCR 识别）· ADR-0053（本局身份闸门）· ADR-0054（指针链）· ADR-0055（本局信息）· ADR-0059（抓包来源）

## 1. 问题

出怪排期（15 回合）是进作战那一刻才建的；准备阶段（匹配成功、还没进作战）扫堆挑不出排期表，HUD 显示「内存·无表」，盟约与首领只能靠 OCR 从画面上认。

服务端在匹配成功那一刻就推了 `AutoChessBattleAllStateSyncData`，客户端镜像 `SceneGameData` 里已经有这一局是怎么配的：

```
modeId@0x10  bossId@0x18  hiddenBossId@0x20  stageSeed@0x28  selfIndex@0x2C  bannedBonds@0x30
```

探针实测：准备阶段就能读到 `bannedBonds`（10 条）、`bossId`、`hiddenBossId`、`selfIndex`，以及 4 位玩家的 `bandId`（策略）。

## 2. 决策

### 2.1 同一遍扫堆里顺手捞 `mode_`

`strings_in` 同一遍读里同时比 `enemy_` 与 `mode_` 两个前缀（12 → 10 字节的比较，不多一次内存拷贝）。`mode_` 前缀的字符串在堆里很少，`SceneGameData.modeId` 一定以它开头，拿它当探针比按形状硬扫便宜得多。

### 2.2 用「槽 → 对象」反推，不按形状硬扫

`modeId` 在对象 `+0x10`，所以对象 = 指向那个字符串的槽 − 0x10；再用 `Il2CppClass::name` 确认是 `SceneGameData`。不按形状硬扫的原因：同形状对象在堆里大量存在，形状判据分不开。准备阶段可能同时存在好几份（上一局的、空壳的），取 `bannedBonds` 最多的那份。

指针链（ADR-0054）里这份数据在 `sd +0x10` = `sceneGameData`（`data@0x18`）；上面的锚点只用于首次定位。

### 2.3 没有出怪表也要返回

`scan_scope` 在挑不出出怪表时不返回 `None`：只要有场景数据，就返回一份 `addrs` 为空的 `Found`（`scene` / `scene_addr` / `scene_class` 带上）。缓存校验（`cache_valid`）也允许「只有场景数据」的情况。

### 2.4 准备阶段的重扫节奏

- `poll` 每拍读一次场景数据（十几次点读，比扫堆便宜得多），并在 `sig` 里带上它；
- 表空但场景数据在 = 准备阶段：不按「表空 3 s 就重扫」的判据，而是每 20 拍（10 s）重扫一次去接排期；
- 提示区段（hint）里只有场景数据时不算「扫到了」—— `scan` 必须回退全量再找一遍，否则场景数据正好落在提示区段里，出怪表永远接不上。

### 2.5 HUD：盟约与首领取内存

`watch([live, acEnemies])` 把 `live.scene.bannedBonds` 并进 `HudRun.bannedBonds`（集合不同才写）：内存里那份是服务端下发的「这一局禁了哪 10 个」，比 OCR 从圆盘颜色猜的可靠。当前取值顺序：抓包（ADR-0059）> 内存 `SceneGameData` > OCR。状态筹码在准备阶段显示「内存·准备阶段」，悬停写「禁用盟约 N 条、首领 X」。

## 3. 边界与代价

1. 准备阶段仍然没有阶段 / 倒计时：服务端那一刻 `sceneStateData` 就是 `state=0 round=0`（探针实测），只能等它推。所以「游戏状态」标题那两段在准备阶段仍是「—」。
2. 首领已并进本局：`bossId` / `hiddenBossId` 透传到前端 `LiveScene`，抓包优先、内存兜底；隐藏首领按 `isHidingBoss` 认，不按「普通版 +7」推。
3. 准备阶段每 10 s 一次全量扫（约 2.4 s/次，4 线程）：准备阶段通常不到一分钟，可接受；进作战后回到只点读。
4. 策略（`bandId`）未上屏：探针能读（`StaticScenePlayerData.bandId@0x20`），但数据在 `playerStaticData` 里、要走字典读取，那条布局未定。

## 4. 验证

- `scripts/verify_hud.mjs` 钉住：Rust 侧（`MODE_NEEDLE` / `find_scene` / `read_scene` / `scene_addr` / `scene_only` 的 10 s 节奏）、内核 `liveStatusOf` 的「内存·准备阶段」、HUD 把 `bannedBonds` 并进本局。
- 实机：备战阶段读到 `scene 0x3CDBFA060`、`boss_3` / 隐藏 `boss_16`、禁用盟约 10 条，与画面逐项一致（ADR-0053 §6）；选策略屏也能读到 `SceneGameData`（`boss_17` / `boss_14` / seed -581238192 / 10 条禁用盟约，与屏幕逐条对得上）。
- `cargo build`、`npx vue-tsc --noEmit`、`npx vite build` 干净。
