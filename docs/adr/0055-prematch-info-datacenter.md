# ADR-0055 确认本局信息 / 选策略阶段就能读本局信息（`AutoChessDataCenter`）

> **决定**：整局的身份与信息（模式 / 首领 / 隐藏首领 / seed / 10 条禁用盟约）在匹配成功那一刻就挂在 `AutoChessDataCenter` 上，不用等进作战。它是身份白名单里的第四类；新鲜度只认 `forceEndTime@0x70 == 0`，否则只当「场景对象还没建出来」时的最后兜底。

## 1. 背景

屏幕上的字一定有内存来源：「确认本局信息 / 选策略」那一屏已经把首领、隐藏首领、10 条禁用盟约摆出来了，说明数据早已下发。`SceneGameData` 要到进入对局才建，所以那一屏的数据另有宿主。

## 2. 找到了什么

`AutoChessDataCenter`（dump `TypeDefIndex: 11586`，`Namespace: Torappu.Battle.DataCenter`）—— 整个卫戍协议的数据中心单例，本局信息直接挂在它身上：

```csharp
private string <actId>k__BackingField;            // 0x10
private ActAutoChessData.ActAutoChessModeData <currentModeData>;  // 0x28
private string <modeId>k__BackingField;           // 0x50
private List<string> <bannedBonds>k__BackingField;// 0x58
private string <bossId>k__BackingField;           // 0x60
private string <hiddenBossId>k__BackingField;     // 0x68
private long <forceEndTime>k__BackingField;       // 0x70
private int <stageRandomSeed>k__BackingField;     // 0x98
```

实机逐字核对（`dump_data_center` 的原始视图）：

```
+0x10 「act3autochess」      +0x50 「mode_multi_abyss」   +0x58 List（10 条盟约）
+0x60 「boss_17」            +0x68 「boss_15」            +0x70 1795543011
+0x98 -926516165（seed）     +0xa0 「act3autochess_m04」
```

定位方式和 `find_scene` 同一套：`mode_*` 字符串的槽 − **0x50** = 对象首址，再用 `Il2CppClass::name == "AutoChessDataCenter"` 收口（`find_scene` 是 −0x10 = `SceneGameData`）。

## 3. 大厅里那一份是上一局的

对局外时 DataCenter 还在、字段也读得出来，可全是上一局的值：`boss_17` / `boss_15` / 同一串 10 条禁用盟约 / 同一个 seed，`forceEndTime = 1795543011`（已经过去，那是上一局最后一回合的截止时刻）。直接采用会让 HUD 在大厅里画上一局的首领 —— 比空着更糟（HUD 口径：宁可不画，不许假装）。

## 4. 接进现有管线

| 位置 | 改动 |
|---|---|
| `scan_scope` | 新增 `find_data_center` + `center_fresh` 过滤；只有 DataCenter 时也返回结果（原先「没有场景就返回 None」） |
| `Found` / `Cache` | `center` / `center_class`；`had_identity` 与「缓存里有没有身份」都纳入它 |
| `poll` | 每拍 `read_center_scene`；`scene` 的兜底顺序 = 链上 → `SceneGameData` → **DataCenter** |
| 对象头校验 | 没有链时校验 `center` 的类指针（换局 / 回大厅就重扫） |
| 空态文案 | 「服务端在进入对局后才下发」→「大厅阶段确实没有；确认本局信息 / 选策略那一屏起就能读到首领与禁用盟约」 |

## 5. 已知偏差（两个字段不采用）

- **`selfPlayerIndex` 偏移对不上**：dump 写 `0x30`，实机在 `+0x30` 读到的是个堆指针（`0x6A9EA750`，按 i32 读是 1788782416），不是 1~4。所以 `selfIndex` **不从 DataCenter 取**，HUD 的 selfIndex 仍来自 `SceneGameData`（那个偏移是实机验证过的）。
- **`currentRound@0x38` 读到 2**（`0x3C` 是 15），与本局实际回合不符 —— 同样不采用。

## 6. 实测

| 时刻 | 地址 | 首领 / 隐藏 | seed | 盟约 | `forceEndTime` |
|---|---|---|---|---|---|
| 上一局已结束（大厅） | `0x3FBBC7640` | `boss_17` / `boss_15` | -926516165 | 10 条（叙拉古…） | 1795543011（已过去） |
| 新一局 R1 备战 | `0x3FC8B18C0`（换了地址） | `boss_12` / `boss_8` | 1102897188 | 10 条（萨尔贡…） | 1795546389（未来） |

新实例读到的四样（首领 / 隐藏首领 / seed / 10 条禁用盟约）与**同一拍**指针链读出的 `SceneGameData` 逐字一致 —— DataCenter 是按局重建的，值可信。但「计时在走」不等于「内容是新一局的」，见 §7。

## 7. 新鲜度判据：只认 `forceEndTime == 0`

判据：**`forceEndTime@0x70 == 0`**（计时还没启动 → 这份内容才是全新的）。`forceEndTime > now` 不算数。`forceEndTime` 是 `long`，> 1.6e12 当毫秒折成秒（`/ 1000`）。有 `scene` 时另比 `stageRandomSeed@0x98` 与 `SceneGameData.stageSeed`：相等即同一局（`center_seed_ok`，自战计数用它定局）；没场景才只靠 `forceEndTime == 0`。候选循环内部先过新鲜度、再在新鲜的那些里挑「禁用盟约最多」的一份 —— 反过来（先挑再过滤）会永远挑到上一局那份。

依据（实机，「确认本局信息 / 备战 R1」那一屏，屏幕上是首领**矩兽** = `boss_17`）：DataCenter 读到 `boss_12` / 上一局的 seed 1102897188，而 `forceEndTime = 1795548384`（当时 +40 s）**正在走** —— 它是「上一局的内容 + 新一局的计时」的混合体，「还没过期」根本挡不住。同一次扫描的 `SceneGameData` 读到 `boss_17` / `boss_14` / seed -581238192 / 10 条禁用盟约，与屏幕逐条对上：那一屏的本局信息在 `SceneGameData` 里，DataCenter 只作「场景对象还没建出来」的兜底。

## 8. 身份白名单包含 `center`

「匹配到人 → 选策略」整段没有数据：身份闸门只认 `SceneGameData` / `AutoChessBattleSceneStatus` / `AutoChessBattleSceneData`，而那一屏这三个都还没建出来，唯一有身份的是 `AutoChessDataCenter` —— 扫到了也被当成残骸整份丢掉，要等进对局才出数据。

修法：`stale_table_only` 与 `found` 的白名单都加上 `center`；新鲜度仍由 `center_fresh`（`forceEndTime == 0`，§7）把关，大厅里上一局那一份过不了闸。

这一段能读到的（都来自 DataCenter）：首领 / 隐藏首领 / 10 条禁用盟约 / seed / 战场；4 位玩家的昵称与策略走 `StaticScenePlayerData` 那条独立的扫（ADR-0047），与这个闸门无关。

## 9. 心跳活着但读不到状态 → 强制重扫

`scan` 读数 `rows=74 … scene=false status=false root=false center=true self=false static=0`，`读数：state=None round=None 排期74行/9回合 场景=false 首领=—`，持续 6 分钟（`300` 早解出来了：`seed=92472191` / `act3autochess_m12`，扫描确实开着）。扫到的是上一局残留的 `AutoChessDataCenter`。

问题在 poll 的 ①-0 判据：「缓存里既没有场景、也没有状态才重扫」—— 可 `center` 也算身份（§8），于是这个判据永远不成立；状态读不到又让回合停滞 / 备战过期那几条（都以 `status` 为前提）全部失效，唯一出路是等旧对象被 GC。

修法（`memrounds::poll` ①-1）：**外核心跳还活着 + 连续 15 s（30 拍）读不到 `AutoChessBattleSceneStatus`** → 判定缓存是上一局的，强制重扫，60 s 内不重复（避免「扫 5 GB → 还是它」空转）。外部证据用 `netsniff::game_alive_within(30)`：大厅里手动开扫没有 6101 心跳，不会误触发。
