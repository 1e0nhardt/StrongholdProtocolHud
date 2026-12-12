# 0068 机变档的代号翻成人话：档名 + 非悬赏奖励（装备画图标）

> **决定**：机变「选卡档」的 `spId` 与 6 个 `slots[].unitId` 不再只显示代号。新增数据文件
> `autochess_choice_effects.json`（`extract_autochess.py --kind choice_effects`，95 条档位 + 31 条奖励），
> HUD 用它把 R11 那类**非悬赏档**写成人话：档名（战术决策 / 道具补给 / 机密商店 / 更换指令 / 悬赏决策）、
> 奖励卡名与卡面正文；选项是**装备 / 法术棋子**（`chess_item_*`）时画客户端图标 + 名字 + 阶数。
> 记录板的「选卡」流水、悬赏块的「选卡」行、悬赏块的候选网格三处同一套查表（2026-12-02 用户：
> 「现在 R11 的悬赏记录的是代号，能不能在游戏数据文件中找到实际描述，如果是装备，也显示图标 + 名称」）。

- 状态：已实现（前端 + 数据），实机验证待下一局 R11
- 相关：ADR-0040（悬赏载荷 / 卡面整句）· ADR-0047 §3.5（记录板选卡）· ADR-0057（悬赏块与内存那一路）·
  ADR-0061（候选只从抓包来，非悬赏档如实说）· ADR-0034（卫戍协议常驻版数据）
- 代码：`src/hudRecords.ts::RecPickReward / picksOfOwner` · `src/components/HudApp.vue::pickRewardOf /
  describePick / bountyOtherSlots / recPickTip` · `packages/sph-kit/src/data.ts::autochessChoiceEffects` ·
  `packages/sph-kit/src/dataTypes.ts::AutochessChoiceEffectsFile` ·
  `scripts/extract_autochess.py::extract_choice_effects`（在 `arknights_actool` 仓）·
  `public/data/autochess_choice_effects.json` · `scripts/verify_hud.mjs`

## 1. 问题

机变档（R3 / R9 / R11 的准备阶段）由服务端 `302.specialPreparation` 下发：`spId` 是**档**，
`slots[].unitId` 是**六张候选**。悬赏那一族（`enemyeffect_*` / `enemyInitial_*`）在
`autochess_bounties.json` 里有完整卡面，HUD 一直能写成「大鲍勃 / 弑君者」；**其余三族查不到**：

| 档（`spId`） | 位置 | 候选 id 长什么样 | 以前画成 |
|---|---|---|---|
| 悬赏决策 | `bounty_hunter_*` / `enemy_initial_*` / `bossInitial_*` | `enemyeffect_b_13` | 敌人名（已对） |
| 战术决策 | `buff_select_*` / `hardbuff_select_*` | `allybuff_select_1` | **代号** |
| 道具补给 / 机密商店 | `equip_free_*` / `artifact_paid_*` | `chess_item_3_11_e_a` | **代号** |
| 更换指令 | `skill_change_*` | — | 代号 |

2026-12-02 那局 R11 是「战术决策」档，三张选卡在记录板上写的是
`1 号 · allybuff_select_1` / `4 号 · allybuff_select_7_9` / `3 号 · allybuff_select_2_10`
（`app.log` 的 `[bounty-ui] … picks=1:allybuff_select_1,4:allybuff_select_7_9,3:allybuff_select_2_10`）。
同样一局里另外几局出现过 `chess_item_3_11_e_a`（装备）。

## 2. 数据：客户端本来就有，只是没导

`.data/ArknightsGameData/zh_CN/gamedata/excel/activity_table.json` 的
`activity.AUTOCHESS.act3autochess.V3_1` 下两张表：

1. **档位** `effectChoiceInfoDict`（95 条，`key` = `spId`）：`name` / `desc` / `choiceType` / `selectionType`。
   实测只讲五件事：道具补给 · 悬赏决策 · 战术决策 · 机密商店 · 更换指令。
   例：`hardbuff_select_1` = 「战术决策 / 进行协同调整，做好迎战准备。」（`choiceType = BUFF_SELECT`）、
   `equip_free_2` = 「道具补给 / 无需消耗资金，获得装备补给。」、`artifact_paid_3` = 「机密商店」。
2. **选项** `effectInfoDataDict` 里**非敌人**那一族（31 条，全是 `allybuff_select_*`）：
   `effectName` = 卡名、`effectDesc` = 卡面正文、`effectDecoIconId` = 装饰图标名。例：

   | key | 卡名 | 卡面正文 |
   |---|---|---|
   | `allybuff_select_1` | 列装 | 你获得 2 件随机 1 阶装备，若存在其他队友则他们也获得 |
   | `allybuff_select_2_10` | 艾雅法拉的盟誓 | 【莱塔尼亚】【奥术】层数 +15，若存在其他队友则他们也获得 |
   | `allybuff_select_7_9` | 伊比利亚驰援 | 你获得 1 名随机【伊比利亚】干员棋子（不超过当前调度中心等级） |

   过滤规则：`CHOICE_OPTION_SKIP_RE = ^(enemyeffect_|enemyInitial_|aceffect_|eff_|bondeffect_)` ——
   敌人卡已经导在 `autochess_bounties.json`（不重复导），`aceffect_*` / `eff_*` / `bondeffect_*`
   是策略 / 棋子 / 盟约的被动效果，不是卡。
3. **装备 / 法术棋子**（`chess_item_*`）不用新表：`autochess_chesses.json` 的 `trapChesses` 已有
   `charName`（驮兽储蓄罐…）与 `tier`，图标键就是 `charId`（`HudIcon kind="item"`，和记录板布阵里
   那排道具同一个组件）。

产物 `autochess_choice_effects.json`（34.8 KB）：`choices[]`（95）+ `effects[]`（31）。
重跑：

```powershell
cd ..\arknights_actool
python scripts/extract_autochess.py --kind choice_effects `
  --data-dir .data/ArknightsGameData `
  --out-dir ..\StrongholdProtocolHud\public\data
```

## 3. 界面：三处同一套查表

`HudApp.pickRewardOf(key)` 依次查：棋子（装备 / 法术）→ `allybuff_select_*` → 档位 id；
`describePick(unitId)` 再往前接一层悬赏卡（有敌人名的走敌人名，和以前一样）。
落成 `RecPickReward { name, desc, kind: equip|spell|buff|choice, icon, tier, kindLabel }`。

1. **记录板「选卡」行**（ADR-0047 §3.5）：`label = 敌人名 > 奖励名 > 悬赏卡标题 > 原始 id`；
   装备画 14px 客户端图标 + 名字 + `N 阶`，策略奖励写卡名、头像位一个「策」字，只对到档位的写档名
   （头像位「择」）。悬停写清「第几回合 / 玩家几号 / 槽位 / 类型 / 卡面正文 / 原始 id」。
2. **悬赏块的「选卡」行**（`bountyPicks`）：`playersQueue[].choice` 换出的 id 走同一套，
   所以 R11 选卡当场就能显示「1 号 · 列装」而不是 `1 号 · allybuff_select_1`。
3. **悬赏块的候选网格**（`bountyOtherSlots`）：非悬赏档以前只有一句
   「本档是装备 / 策略奖励（6 项），不是悬赏」，把 6 个代号全扔了；现在铺成和悬赏候选同一套
   三列网格 —— 装备画 52px 客户端图标 + 名字 + 阶数，策略奖励写卡名（头像位「策」，悬停给卡面正文），
   查不到的才退回代号。分组小字同时写档名：「本档：战术决策（6 项）」。

顶栏 `bountyHead` 同步改口径：非悬赏档不再写「本档不是悬赏（装备 / 策略奖励）」，而是
「本档不是悬赏（战术决策）」—— 档名来自 `effectChoiceInfoDict`，查不到才退回老说法。

## 4. 边界（宁可少写，不编）

1. **策略奖励没有图标**：`effectDecoIconId` 是 `icon_team_buff` / `icon_player_buff`，
   `ui/autochess` 那个包没解这套图（台账里没有这两个键）。所以只有文字 + 「策」字占位，
   等哪天补解了再挂图标，不拿别的图冒充。
2. **装备 / 法术分不出**：`trapChesses` 本季 116 条 `itemType` 全是 `EQUIP`（法术棋子也标 EQUIP），
   所以一律写「装备」。要分清得靠内存槽位（`RecChess.kind`），选卡这个时间点没有槽位信息。
3. **只对到档位就写档名**：`chess_item_*` 查不到时如果 `key` 恰好等于某个 `spId`（如 `skill_change_1`），
   写档名而不是猜具体奖励。
4. **不认识就写代号**：两张表都没有的 id 照旧原样显示（「宁可没有名字也不安错名字」）。
5. **不猜「这档值不值」**：网格只给名字 / 类型 / 阶数 / 卡面正文，不评优劣。

## 5. 验证

- `pnpm type` / `pnpm verify`（新增断言见 §6）· `pnpm build`
- 记录板：`.dev/history-shot.mjs` 无头 Edge 截图（最新那局的 R11 选卡行）。
- 悬赏块：同一脚本用假 `net.bounty`（6 项 `allybuff_select_*` + 1 件 `chess_item_3_11_e_a`）
  在 `?window=hud-bounty` 预览页拍候选网格；`?window=` 只是 URL，窗口 label 还得改 mock 里的
  `metadata.currentWindow.label`，否则页面上仍是记录板。
- 数据自检：`autochess_choice_effects.json` 必须 `choiceCount = 95`、`effectCount = 31`、
  三张实机卡 `allybuff_select_1 / 2_10 / 7_9` 的名字与正文对得上；`choices` 里必须能查到
  `hardbuff_select_1 = 战术决策`。
- ⚠️ **数据文件加进 `public/` 后要重启 vite**：`vite.config.ts` 把 `**/public/**` 放进了 watcher
  的 `ignored`，长时间运行的 dev server 对新文件会走 SPA 回退（返回 `index.html`），
  前端 `res.json()` 抛错后被 `.catch(() => null)` 吞掉 —— 表现就是「数据文件明明在，界面还是代号」。
- ⚠️ **重导数据包时别忘了它**：`public/manifest.json` 是导入时生成的文件哈希表，`pnpm data:check`
  只校验表里列出的文件；`autochess_choice_effects.json` 不在旧包里，重导后若缺这一个，
  界面会安静地退回代号。重导后跑一次 `node -e` 或 `pnpm verify`（有这一项断言）即可发现。

## 6. 验证清单（`scripts/verify_hud.mjs` 钉住的东西）

- 数据文件存在、`choiceCount/effectCount` 与上游条数一致、`allybuff_select_1` = 「列装」。
- `extract_autochess.py` 有 `--kind choice_effects`（旧仓脚本，本仓只验产物；口径写在本文）。
- `hudRecords.ts` 的 `RecPickReward` / `label` / `rewardOf` 还在，`picksOfOwner` 的 `label` 顺序是
  「敌人名 > 奖励名 > 卡标题 > id」。
- `HudApp.vue` 里 `pickRewardOf` / `describePick` / `bountyOtherSlots` / `recPickTip` 还在，
  `HudIcon kind="item"` 出现在记录板选卡行与候选网格里，且「本档：」小字与「策」字占位没被删。
- 悬赏卡那一路没被抢走：`bountiesOfOwner` / `bountyOffer` 仍按 `autochess_bounties.json` 查。
