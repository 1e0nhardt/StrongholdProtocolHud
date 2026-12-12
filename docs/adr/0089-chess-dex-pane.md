# ADR-0089：新增「棋子图鉴」组件（`hud-chess`）

> **决定**：记录板加第七块组件「棋子图鉴」（`hud-chess`，360 × 520）。一格一名干员，点开看这一枚棋子：等阶 / 态 / 练度 / 盟约 / 卫戍特质，下面接**基础面板 / 技能 / 特性 / 天赋**（干员本体）。参考 arknights_actool 的「棋子」页（`ChessTab.vue` / `OperatorDetail.vue`）；基础面板右侧放**养成**下拉（额外加成四档，每名干员独立、存 `config.chessBonus`，默认「精二60级」）；精锐态再在它左边放**模组**下拉（选模组**类型**；模组等级在卫戍里固定，不给选）。潜能按 1 算。

> **2026-12-05（ADR-0091）**：棋子图鉴从浮窗 `hud-chess` 挪到信息窗 `hud-info`，并且**常显、网格常铺开**（信息窗可缩放、正文自己滚，不再有「记录板折叠 / 浮窗展开」两档）。

## 1. 背景

用户 2026-12-05：

> 「再把棋子图鉴也作为一个组件做出来。」
>
> 「可以参考 arknights_actool 中相关部分。」

HUD 里原来只有敌人图鉴（`enemies`）。卫戍协议里「这枚棋子几阶、精锐后什么练度、属哪些盟约、有什么卫戍特质」是选卡 / 备战时要查的，和敌人图鉴并列放一块正好。

## 2. 内容

数据：棋子 / 卫戍特质 / 头像来自 HUD 原有静态包；基础面板 / 技能 / 特性 / 天赋另外从 arknights_actool 的数据包补了四份（约 7.3 MB，第一次点开详情时才 fetch）。

| 数据 | 文件 | 用途 |
| --- | --- | --- |
| 棋子 | `autochess_chesses.json`（`charChesses`） | 等阶 / 态 / 练度 / 商店 / 合成 / 补位 / 盟约 |
| 卫戍特质 | `autochess_garrisons.json` | `garrisonIds` → 正文 + 时机 |
| 头像 | `public/avatar/<charId>.png` | 网格与详情头 |
| 干员本体 | \operator_stats.json\ / \skills.json\ / \modules.json\ / \operators.json\ | 基础面板、技能、特性、天赋（含模组对特性 / 天赋的覆盖） |
| 技能图标 | `public/skill/<iconId>.png`（349 张）+ `public/ui/operator/sp-start.png` / `sp-cost.png` | 技能栏的图标与初始 / 需求技力角标（直接搬 actool） |

**只列干员棋子**：自选（DIY）棋子没有 `charId` / 名字 / 头像，装置 / 法术棋子（`trapChesses`）没有干员面板 —— 两者都不进网格（与 actool 的棋子页同一口径）。

界面：

- **等阶筛选**：全部 / Ⅰ–Ⅵ；
- **网格**：6 列，一格一名干员（同一干员最多两个等阶 × 初始 / 精锐）；角标写等阶，非售棋子虚线框 + 「非售」；网格最高 460 px 自己滚；
- **展开**：浮窗里直接铺开；记录板里默认只画筛选行，点等阶 / 「全部」再展开（记录板高度有限，144 格全铺会把下面的块挤出屏幕）；
- **详情**：头像 / 名字 / `等阶 · 态`（不显示 `chessId`）；等阶页签（多阶时）、态切换（有货才给）；练度一行；盟约；卫戍特质（时机 + 正文）；下面依次是**基础面板**（生命上限 / 攻击 / 防御 / 法抗 / 费用 / 阻挡 / 攻击间隔 / 再部署）、**技能**（直接搬 actool 的技能栏：三个技能图标 + 右下角初始 / 需求技力角标，点图标切换；下面技能名 / 等级 / 标签（被动或回复·触发·持续）/ 描述，等级按棋子练度）、**特性**、**天赋**（模组改写带「模组」角标）；
- 不再画商店 / 类型 / 合成 / 补位四格（用户 2026-12-05 删除）；也不画额外加成档位（面板侧才有的输入）。
- **养成下拉**（`BONUS_TIERS`，口径同 actool）：四档「无加成 / 精一1级 / 精二1级 / 精二60级」—— 按该档百分比重算**生命 / 攻击 / 防御**（无加成 0；精一1级 攻+5% 防+5%；精二1级 攻+10% 防+5% 血+5%；精二60级 攻+10% 防+10% 血+10%），取整用 `roundHalfEven`；法抗 / 费用 / 阻挡 / 攻击间隔 / 再部署不跟。**默认精二60级**；每名干员的档位独立记在 `config.chessBonus[charId]`，写入口是补丁命令 `save_chess_bonus`（落盘 + 广播 `chess-bonus`，别的窗口跟着变）。
- **模组下拉**（仅精锐态）：选项 = 该干员的可选模组（`operator_stats.moduleIds` → `modules.json` 的 `name`）；**证章本身就是「无模组」**（无属性加成），不另设「无」项、名字也不加「（证章）」后缀。默认棋子自己的 `defaultUniEquipId`（拿不到退列表第一个）。**模组等级在卫戍里固定**（取棋子 `status.equipLevel`，这里不提供选择），换类型时只按新模组的 `phases` 数夹一下。改类型会用 actool 的 `moduleBonus` / `moduleEffects` 重算面板、特性、天赋；只影响预览，不落盘。

纯内核在 `src/chessDex.ts`（`groupChess` / `statusText` / `parseGarrisonDesc` 等），组件 `src/components/ChessDex.vue` 只负责画。

## 3. 接线（加一块组件必须同步的六处）

1. `src/hudLayout.ts`：`HudComponentId` / `HUD_COMPONENTS` / `defaultLayout` 加 `chess`（`windowLabel: "hud-chess"`）；
2. `src/main.ts`：`rootLoaders["hud-chess"]` 单独一处 `import()`（压缩器合并坑，ADR-0013）；
3. `src-tauri/tauri.conf.json`：`hud-chess` 窗口（360 × 520，透明 / 置顶 / 无边框 / 不进任务栏 / 不抢焦点 / 初始隐藏）；
4. `src-tauri/capabilities/default.json`：放行 `hud-chess`；
5. `src-tauri/src/hud.rs`：`PaneKind::Chess`（id / label / title / index / 默认窗高）、`ALL` 与四个定长数组 6 → 7；
6. 前端：`loadData` 读 `autochess_garrisons`，记录板里 `showsHere('chess')` 那段画 `<ChessDex>`。

窗口账：HUD 家族从 7 个变 **8** 个（记录板 + 7 个组件浮窗），加覆盖层共 9 个。

## 4. 后果

1. 记录板多一块；出厂布局是「显示 · 停靠」，也可以在「组件」菜单里浮出 / 关掉。
2. 棋子图鉴窗口只在第一次显示时才读静态 JSON（ADR-0039 §L2），其余窗口不受影响。
3. 144 名干员的头像网格在 360 宽下 6 列，浮窗里直接铺开、记录板里默认收起（点等阶才展开），网格自身最高 460 px 滚动；点开详情压在看板上，不新增窗口。
4. 干员本体的四份数据（约 7.3 MB）**只在第一次点开棋子详情时读**（`dataApi` 缓存），记录板 / 其他浮窗不跟着涨；潜能按 1、信赖按棋子里的 `favorPoint`（本季全 0）算，模组按棋子的 `defaultUniEquipId` + `equipLevel` 算。数据包缺这四份时详情只显示到卫戍特质，并写「没有读到干员数据」。
5. 额外加成档位存在 `config.chessBonus`，随配置落盘；默认精二60级，清配置 / 换机器后回到默认，不需要迁移。

## 5. 验证

- `pnpm type` / `pnpm verify`：窗口 9 个、HUD 家族 8 个、台账 7 个组件、`PaneKind::ALL` 7 条；新增「棋子图鉴」断言钉住台账 / 入口 / 内核 / 数据加载。
- `cargo check --manifest-path src-tauri/Cargo.toml` 通过；`pnpm build` 全绿。
- 无头 Edge 按 360 宽实拍：144 格网格、等阶筛选、详情（艾丝黛尔 Ⅰ 初始：基础面板 1840 / 512 / 252 / 0、费用 20、阻挡 2、攻击间隔 1.00、再部署 70；技能「攻击力强化·β型 R4」展开、「舍身突击 R4」折叠；特性「同时攻击阻挡的所有敌人」；天赋「自愈能力」；卫戍特质「持续叠加 · 战斗中」）。
