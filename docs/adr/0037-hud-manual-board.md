# ADR-0037 卫戍协议 HUD 是「手动记录板」，不是第二条识别链

> **决定**：HUD 是第 4 个窗口（`label: hud`，透明 / 置顶 / 无边框 / 点击不抢焦点），把「情報確認」那张开局情报表贴在游戏画面上：首领 / 3 类特训 / 禁用盟约 / 本局战场由「识别」按钮与本局内存写入（ADR-0038、ADR-0042）；「每回合出了哪类」与回合号只由玩家点格子手记，不为这两项做识别。

状态：已接受；§2 已由 ADR-0038 局部推翻。§14 之后 HUD 只做看板。

相关：ADR-0012（独占全屏盖不住普通窗口）、ADR-0013（窗口根组件必须各自独立 `import()`）、ADR-0033（下线「本局」页）、ADR-0036（回合关卡棋盘）、ADR-0038、ADR-0041（敌人四维）、ADR-0042（出怪识别）、ADR-0044（隐秘核心图标）；`src/hudModel.ts`、`src/components/HudApp.vue`、`src-tauri/src/hud.rs`、`scripts/verify_hud.mjs`

## 0. 问题：情报在战斗里看不见

「本局」页（ADR-0033）做开局情报：在「情報確認」截图、离线 OCR 认出领袖 / 三类特训 / 禁用盟约；下线的理由是卫戍协议常驻后游戏内已有对应 UI。但「已有」不等于「随时能看见」：那张表只在「情報確認」里，进战斗、买棋、布阵就看不了，而那些时候恰是玩家在等。HUD 的第一屏就是把那张表贴在屏幕上 —— 删掉的是识别链，不是表的内容。

## 1. 决策 1：HUD 是第 4 个窗口，不是「面板变成 HUD」

面板是 1100×760 的**不透明**大窗；HUD 要小、半透明、可点击穿透。透明度是**建窗参数**（Tauri 2 运行时改不了），只能同进程多开一个窗口。

| 做法 | 结论 |
|---|---|
| 新开 `hud` 窗口（透明 + 置顶 + 无边框），`src/main.ts` 的 `rootLoaders` 加第 4 项 | 采用 |
| 给面板加「HUD 模式」 | 不可行：透明度改不了，只能整窗重建 |
| 另做一个 exe | 不可行：两套前端、两套配置 |

`rootLoaders` 每一项必须是**独立的** `import()` 表达式，否则压缩器合并依赖表、新窗口 CSS 一帧都不加载（ADR-0013）。

## 2. 决策 2：不识别回合记录（与 ADR-0033 的边界）

```ts
interface HudRun {
  round: number;                  // 当前回合 1–13（首领 14/15）
  bossId: string | null;          // 本局首领
  enemyTypes: string[];           // 本局抽中的 3 类特训敌人（8 选 3）
  bannedBonds: string[];          // 本局禁用盟约 → 其余即「可用」
  roundMarks: Record<string, string>; // 回合 → 本回合出的特训类型（手点出来）
}
```

- `bossId` / `enemyTypes` / `bannedBonds` / `battlefieldNo` 只由「识别」（ADR-0038）与本局内存（ADR-0042）写；`roundMarks`、`round` 只由玩家点。`capture_frame` / `ocr_frame` / `teal_probe` 只剩「识别本局页」一条路，页头认不出就一个字段都不改；回合记录不许被识别碰（`verify_hud` 断言）。
- 回合只能手动：特训类型每回合**随机**（8 类抽 3 类，每类占 3 个回合槽），客户端不提前说是哪类。
- 「特异」固定、占 **6 个回合槽**、不被抽中。6 **不在数据里** —— `specialEnemyRandomTypeDict.SPECIAL.count` 是 **-1**（＝不参与随机抽取的标记，不是回合数），6 由「总回合槽 − 3 类 × 3」算出（15 − 9）。恒等式：3 × 3 + 6 = **15** = 回合 1–15 每一格（`HUD_SLOTS_TOTAL`，`verify_hud` 钉住）。

## 3. 决策 3：看板只显示可用的盟约，分主要 / 附加两组

「可用」= 全量 − 禁用（禁用只能由识别产生，设置态点选随 §14 删除）。附加组 = **所有非核心盟约**（`usableBonds`），含 5 个特殊盟约（投资人 / 调和 / 协防干员 / 独行 / 绝技）；依据：游戏「确认本局信息」页把 16 个非核心盟约全排在「附加盟约」标题下（国服截图 10 + 6），过滤掉那 5 个会被看成「副盟约识别不全」。口径在 `hudModel.usableBonds`，组件不自己过滤。

## 4. 决策 4：回合按「点一下就记一格」，不是定时器猜

每类特训 3 个槽、特异 6 个，3 × 3 + 6 = 15 铺满回合 1–15。入口是「回合计数」表的格子（§13）：点一格 → 弹「回合 N 是哪类」→ 选完即记；点类型本身只展开这一类出哪些敌人（§7），从来不记。**撤销**清本回合那一格（记账不自动推进，往上一格清会清错格）；**跳过**清这一格并推进（留作兜底）。判据四条（表格 `canMarkAt`，单格手记 `canMarkRound`）：是看板上的计数器（特异恒在 / 其余须本局抽中）/ 这类还没记满 / 回合在 1–15（`canMarkRound` 另加「这一回合还没记」）；**点不动必须给原因**（橙色一行提示）。

## 5. 决策 5：先做「浏览器可预览的记录板」，窗口留到布局定稿之后

| 先有 | 后补（§10） |
|---|---|
| `hudModel.ts` 状态与派生（49 项断言） | `hud` 真窗口（`tauri.conf.json` 加一项） |
| `HudApp.vue` 三块看板（§13 后是「回合计数表 / 盟约 / 敌人信息」）+ 成员图标与详情小卡 | 全局热键开合、拖拽把手、点击穿透开关 |
| `?window=hud` 浏览器预览；配置字段 `hudRun` 落盘 | 窗口尺寸与位置记忆（高度按内容量，§10.2） |

理由：价值全在**布局与手感**，浏览器里调一秒一次，进壳子要 cargo 编译。

## 6. 路线搬进详情卡（原「地图缩略图」已下线）

`showMap` 缩略图（含「飞行路线」按钮）整块删掉，「‹ 回合 N ›」只剩「设置」；路线画在**详情卡下面**：点开一组里任意一颗头像，就把这一组（本体 → 附带普通 → 附带精英）的路线一起画出来。

1. **棋盘跟着回合走**：普通回合 5×9、首领关 14/15 是 6×17（回合关卡自身棋盘，与 ADR-0036 同口径；act3 地形棋盘 36×55 不参与）。
2. **地面沿地形逐段走**：`routeLegs` 只给一段的起终点，中间走哪几格由 `findGroundPath` 按棋盘算；直连会画成横穿整块的斜线。act3 障碍表是空的（旧 19×21 坐标已失效），传空集。
3. **飞行按航点直连 + 虚线**，传送段不画线（地图页同口径）。
4. **路线由「槽位形态 + 机动」决定**：`TEMPLATE_SLOT_MEANING` 是 `飞行·普通` / `地面·精英` 这种，同组同形同机动的格子共用一批路线。上色与分组见 §6a。

## 6a. 只画飞行 + 一条路线一行、可单独显隐

- **只画飞行**：`hudModel.needsRouteMap(motion)` 只在 `FLY` 为真，`WALK` 与机动未知都不画。不画时**整块不渲染**（`detailRouteVisible` 为假，连「本回合路线」标题与回合 / 关卡那行一起不出，卡高 235 → 146）；只在「该块本来会出现」时解释原因（槽位没排 / 首领没出场 / 没有关卡数据）。依据：地面敌人沿地形走到门，棋盘本身写着门在哪；一组最多 5 个槽位形态，全画会糊满 910×512 的图。
- **「这个敌人的所有路线」= 同类槽位用到的路线号**：真实敌人随机替换模板槽位（`predictedRoundCount` 那套战力换算），所以 `routeIndicesOfSlot(level, kind, motion)` 取本回合所有同「机动·形态」槽位的 `routeIndex`（升序去重）。复算（`.dev/probe_routes.mjs`，回合 4）：`飞行·普通` 4 / 5 / 8、`飞行·精英` 6、`飞行·特训` 7、`地面·普通` 0 / 3（不画）。
- **一条一行 + 显隐**：线一行写 `Route 4` / `Route 8`，颜色按 `ROUTE_COLORS` 顺序取；点一行 = 显 / 隐（`hiddenRoutes`，键 = `DetailRoute.key`），藏起来那行压暗留图上，换敌人 / 换回合恢复全显示。**同几何合并**成一行「路线 4 / 5」（回合 4 的路线 4 与 5 逐点相同，`.dev/probe_route_wp.mjs`）；线下铺 `#0b0d12` 描边（宽 5）；**一步都不走的路线画成一枚点**（`h07_04` 的路线 8 是 `start === end`，图例写「原地不动」）。
- **图不跟路线绑死**：飞行 / 首领那一块 `stageReady`（选了战场 + 这张场地标定过）→ 实机图，**不管有没有线**；没标定 / 没选战场 / 首领关（14/15）→ 网格，同样不管有没有线；地面敌人整块不渲染。即：飞行有图有（可能有）线、地面什么都没有、首领关网格。
- **首领那枚不受限制**：路线就是它自己那几行 spawn，而首领关实机图还标不出来（`STAGE_DRAWABLE_FIELD_INDEX`，§6c），所以 `bossRoutes()` 单独一条路。
- **详情卡高度**：遮罩改 `position: fixed`（`absolute; inset: 0` 不撑根元素，卡会被 `.detail-card` 的 `max-height: 100%` 压成小滚动区）+ `syncHeight()`（临时放开 `max-height` 量自然高度，同一帧还原）报给 Rust。

## 6b. 首领关的地图跟着本局首领走

**地图不是独立维度**：首领关（14/15）候选关卡各绑一个首领（`battleData[mode][14]` 里 `h07_01 → boss_1`、`h07_04 → boss_4`；`battleData[mode][15]` 里 `h08_01 → boss_8`），选定首领即选定那张图。走 `mapModel.levelForRound(rounds, mode, round, bossId)`：先按 `bossId` 找，找不到（首领不在这张池里）退回第一张，详情卡用黄字说明「这张图属于谁」。

**普通首领 / 隐秘核心必须分开**：同一只首领有两套（`bossInfoDict[*].isHidingBoss`）—— 普通版 `boss_1`…`boss_7`、`boss_11`…`boss_13`、`boss_17`（10 只），隐藏版 `boss_8/9/10`、`boss_14/15/16`（6 只，敌人 id 带 `_2` 后缀）；两套图鉴名字一模一样（「假想敌：胄」这种），差别在 id 与数值（「同盟·绝境」血池：`boss_1` 3 940 000 → `boss_8` 6 840 000；最悬殊的 `boss_13` 2 100 000 → `boss_16` 6 175 000，约 2.9 倍；复算见 `.dev/probe_boss_blood.cjs` 那类脚本）。选错就整局拿错图（普通 `boss_1` → 回合 14 的 `h07_01`、隐秘核心 `boss_8` → 回合 15 的 `h08_01`）。

做法（词用游戏自己的「隐秘核心」，与面板「敌人」页的「隐秘核心 · 最终领袖」组一致）：`bossOptionsOf(file, nameOf)` 给候选带 `hidden` 与 `text`（隐藏版加「（隐秘核心）」后缀），`isHiddenBoss(file, bossId)` 判选中的那个，`HIDDEN_BOSS_LABEL = "隐秘核心"` 一处定义；下拉两组 `<optgroup>`「最终领袖（10）」/「隐秘核心 · 最终领袖（6）」（随 §14 删除）；看板 Boss 角标普通写 `Boss`、隐秘核心写 `隐秘核心`（暗金 `.type-count.hiding`）；「这张图属于谁」用 `bossLabel()`；详情卡标题旁补一枚 `detail-tag`。

## 6c. 实机战场底图 + 标定

**没有整张战场图**：`arts/maps/map_autochess/res.ab` 只有地块材质（`TX_autochessi_D` 是 2048² 图集，每格 512²），关卡场景包（`level_act3autochess_*`）在热更里按需下载、本地是空的。底图取 **PRTS「战场一览」**，那页**原图就是 910×512**（`600px-` 只是缩略图）。本季 10 张战场 `#01`–`#06`、`#09`–`#12`（= 地形 `m01`–`m06`、`m09`–`m12`；`m07`/`m08` 不存在），10 × 3 = **30 张底图** 落在 `public/stage-act3/`，清单 `public/data/autochess_stage_images.json`，由 `scripts/gen_autochess_stage_images.py` 生成。

| 场地 | 用在哪 | 画吗 |
|---|---|---|
| 1 常规场地 | 回合 1–13 | 画：路线叠在实机图上 |
| 2 联防场地 | 联机玩法专用，本工具不用 | 不画 |
| 3 最终领袖场地 | 回合 14 与 15（两个首领关共用同一张） | 暂时不画 |

`fieldIndexOfRound` 两档（`> 13 → 3`，其余 `→ 1`）。`mNN-3` 那 10 张是 **6×17** 棋盘，PRTS 图只框到半张、四角标不出来，于是 `STAGE_DRAWABLE_FIELD_INDEX = 1`、`stageFieldOfRound` 对所有非 1 号场地返回 `null`：14/15 走「没选战场」同一条路径（`route-map` 网格 + 一行「首领关用网格地图：最终领袖场地的实机图只框到半张棋盘」），`stageFieldsOf` 只列 10 个常规键。接回来：换成数组 `[1, 3]` 并去掉过滤。

**本局战场开局确定**：`HudRun.battlefieldNo`（`#01`~`#12`）只决定画哪张底图；战场选择曾是 4 列缩略图网格（常规场地 910×512，`stageThumbUrl()`），随 §14 删除。

**标定在本地网页做**（HUD 只有 380px 宽；一季 10 张的配置活）：`node scripts/gen_calib_page.mjs` → `.dev/calib.html`（图取 `public/stage-act3/`），逐张标 **5 个锚点**（四角顺时针 + 棋盘中心，标着**格子坐标**；箭头微调 Shift ×10、`n`/`p` 翻页、草稿存 localStorage），导出 `{ "m09-1": [8 个数], … }` → `node scripts/import_stage_calibrations.mjs --file <json>`（补丁命令 `save_stage_calibrations` 写 `config.act3StageCalibrations`，`--dry` 只校验）。**落盘是 8 个数**：`flatCorners` 只认 4 个角点，5 点最小二乘的相似变换**投回四角**，往返误差 ≤ 0.47px；键 = `<地形id>-<场地号>`，值 `[x0,y0,…,x3,y3]`。

**HUD 只剩读**：没有拖角点 / 保存 / 清除 / 切场地的入口（`calibrating` / `calibPts` / `toggleCalibrate` / `calib-handle` 都没有），`solveHomography(四角格子坐标, 四角像素)` + 逐点 `applyHomography`；没标定 → 网格 + 一行「这张场地还没标定，先用网格看」；存**角点**而不是矩阵（反解丢精度）。**没有出厂标定**：清单里没有 `corners`、生成器没有 `DEFAULT_CORNERS`，一张场地一个键 —— 「机位一样」不保证棋盘四边形一样，共用一组四角会拿到错四边形，比什么都不画更坏。

**显示尺寸**：铺满整张卡（≈328px 宽、184 高，比例锁 910:512）；网格画法里棋盘宽 5×9 → 144px、6×17 → 272px。

## 6d. 悬赏怪的入场路线

结论：**一条固定的线，与具体是哪只怪无关**，所以在详情卡单独加一行，不塞进随机组。

**不能从数据里读**：悬赏载荷（`activity_table.json` → `activity/AUTOCHESS/act3autochess/V3_1/effectBuffInfoDataDict`）只有 `enemy_id` / `count` / `coin` / `round`，**没有路线**。路线入场时现算：`AutoChessLevelEnemyManager` 把追加的敌人挂到本关模板**第一条同机动的普通槽位动作**上（`_GetSpEnemyActionData`，RVA `0xB466F0`：飞行找 `enemy_1005_yokai`、地面找 `enemy_1422_lrsldr`，都没有才退回第 0 条 wave 动作），继承它的 `routeIndex`（`GenerateSelfBattleEnemyData` → `_InsertSpActionToNormal` → `_CalculateActionPredelay`）。细节见 [`地图_出怪与模式解析.md` §3.6](../research/地图_出怪与模式解析.md)。两个易错方向：**不是 `extraRoutes`**（每关那 2 条 FLY 额外路线全量 0 个动作引用）；也**不看悬赏卡上的「飞行」字样**（吉兆飞鳞卡名「悬赏·飞行II」但 `motion` 是 `WALK`；节日气球卡名「特异I」、实际是 FLY）。

| 回合 | 路线 | 说明 |
|---|---|---|
| 3 | 路线 2 | 机变悬赏档（小怪包，打两场） |
| 4 | 路线 4 | R3「接下来两场作战」的第二场；**每场按自己那关的模板算** |
| 9 | — | 24 条 boss 悬赏全是地面，**没有飞行悬赏**（实机确认） |
| 11 | 路线 11 | 混合档；几何与回合 4 的路线 4 逐点相同 |

判据在 `mapModel.BOUNTY_ROUNDS` / `BOUNTY_FLY_ROUNDS` / `hasFlyingBounty` / `bountyHostRoute(level, motion)`，`HudApp.bountyFlyRoute` 接进详情卡；回合 9 在 `BOUNTY_ROUNDS` 但不在 `BOUNTY_FLY_ROUNDS`。

**界面上**：只加在飞行敌人的详情卡 —— 槽位路线之后多一行 `悬赏 · 飞行` + 「路线 N」，颜色排在槽位路线之后（`routeRows` 的 `colorOffset`）。几何和本组某条路线逐点相同时**并进那一行**（写 `悬赏同线（N）`，如回合 3/4/11 的宿主动作就是「飞行·普通」的第一条，`御4` 的路线 7 与悬赏路线 4 完全重合）；形状不同（回合 11 的 `飞行·特训` 走 14/19/20、悬赏走 11）才单独成行。它不是随机组的一员（悬赏怪不在 `specialEnemyInfoDict` 里），HUD 不知道玩家选了什么，所以表达「若选到飞行悬赏，它从这条进场」。

## 7. 展开区 = 地图页波次信息下面那张「特训敌人」面板

要的不是「波次信息」那半张，而是它**下面**那张（右栏自上而下是 波次信息 → 特训敌人 → 图例）：这一类的敌人**都是有谁、带什么随从、本回合各来几只**；分组与字段照地图页原样。

```
特训敌人 · 飞行                     本回合 4 · 只数按战力换算
特训敌人·飞行  [随机] × 10           ← 组头：全名 / involveRandom / 随机组条数
  [D4 ×3] → [D1 ×8] [D2 ×5]
   5011      3800    4000            ← 每颗头像下面的有效战力
  …                                  ← 面板自己滚（一类 8~17 条）
```

| 元素 | 口径（与 `MapTab.vue::possibleEnemyGroups` 一致） |
|---|---|
| 组头 | `enemyTypeDatas[type].name`（带「特训敌人·」前缀）+ `involveRandom ? 随机 : 固定` + `× rows.length` |
| 一行 | `specialEnemyInfoDict` 一条：本体（`specialEnemyKey`）→ 普通（`attachedNormalEnemyKeys`）→ 精英（`attachedEliteEnemyKeys`） |
| 顺序 | 上半场（`isInFirstHalf`）在前，同半场按图鉴 `index` 排序（`compareEnemyIndex`） |
| `×N` 徽标 | **本回合**只数：同机动槽位战力预算 ÷ 该敌有效战力，逐槽夹取 1~5 后求和（`mapModel.predictedRoundCount`）；`×0` 划线、机动未知 / 缺属性给 `?` |
| 头像角标 | 图鉴 `index`（左上）、有效战力（头像下方） |
| 去重 | **不去重**（同一敌人会在多行出现，搭配不同） |
| 点格子 | 弹 HUD 自己的详情小卡（地位 / 生命 / 攻击 / 防御 / 法抗 / 移动 + 能力 + 图鉴描述） |

裁决在 `hudModel.rosterOf(file, type, indexOf)`；特异（`SPECIAL`）同样有面板（17 条随机组），别因为 `involveRandom = false` 就当它没成员。槽位 `count` 是**战力预算**、面板 `×N` 是**只数换算**，组上的「合计」是假数。不复用图鉴卡：`EnemyDexModal` 640px 宽，在 380px 的 HUD 里会挤成一团。

## 8. 验证

```powershell
pnpm verify
npx vue-tsc --noEmit
node scripts/verify_panel.mjs      # 前端 Config 字段 ⊆ Rust Config（hudRun / hud_run）；四个窗口但面板仍只有一个
node scripts/verify_pet_menu.mjs   # 菜单动作项与窗口尺寸 196×271
node scripts/verify_assets.mjs     # 构建产物里每个窗口的 CSS 都可达（ADR-0013）
```

取证：`http://localhost:1420/?window=hud`（先往 localStorage 的 `arknights-garrison.preview.config` 种一份 `hudRun`）。真机：`powershell -File scripts/dev-app.ps1 -Build -Cdp` 起真应用（WebView2 调试口 9222），再 `node .dev/hud_window_probe.mjs <图> open|setup|done|lock`、`.dev/win_probe.ps1 -Action list|lock|toggle`（按 `keybd_event` 发 `Ctrl+Alt+L` / `Ctrl+Alt+H`）。

实机取证于 2026-11-22（2560×1440 @1.25）：client = 窗口 = innerWidth/innerHeight；`Ctrl+Alt+L` 后 `WS_EX_TRANSPARENT` 出现、再按消失；`Ctrl+Alt+H` 隐藏 / 显示并回到记住的位置；拖动后 `hudPos` 变成新坐标。`focusable: false` 后 HUD 扩展样式是 `0x08040118`（含 `WS_EX_NOACTIVATE`），桌宠 / 菜单 / 面板仍是 `0x00040118`；前台是别的窗口时点 HUD，点「上一回合」（回合 4→3）、首领 `<select>` 选中 `boss_14`、拖动跟手（−48/+48）都照常。

## 9. 被否决的选项

- **另起一页做「情報確認」识别**：不重开 ADR-0033 那套截图链；识别收进 HUD 头部一个按钮、只在本局页生效（ADR-0038）。
- **按游戏内每一波点一次**（一回合 2–3 波让点击数翻倍）；**顶栏写「回合 + 主要盟约可用数」**（占一整行重复已有数字）；**把面板宽度压到 380 当 HUD**（不透明大窗，压窄照样挡视线）。
- **把成员摊成一张静态名单**（一类 8~17 条随机组，光列 id 跟回合无关）；**给每组加「本回合合计」**（相加是不存在的数）；**非飞行敌人留一行说明**（那仍是空壳）。
- **从客户端解包整张战场图**（只有地块材质图集 `TX_autochessi_*` 与本地为空的场景包）；**自动标定**（透视 3D 场景、纹理高度重复，找角点脆）；**`tauri-plugin-global-shortcut`**（§10.5）；**固定高度 / 用户拉窗口**（内容高度在 405~833 之间跳）；**首帧门**（§10.7）；**做成一页面板页签**（§10.3）。

## 10. 真窗口

### 10.1 建窗参数（`tauri.conf.json` 定死，运行时改不了）

| 参数 | 值 / 依据 |
|---|---|
| `label` | `hud` —— 第 4 个窗口；`src/main.ts` 的 `rootLoaders` 必须有同名一项（ADR-0013） |
| `transparent` | `true` —— **建窗参数**，运行时改不了 |
| `alwaysOnTop` | `true` —— 它是 HUD；`config.alwaysOnTop` 只管面板 |
| `decorations` / `shadow` | `false` —— 无边框、无阴影；拖动靠头部拖动柄 |
| `skipTaskbar` | `true` —— 同桌宠 / 菜单 |
| `focus` | `false` —— 建窗不抢焦点（一跳前台游戏就切出去） |
| `focusable` | `false` —— **点了也不抢焦点**（`WS_EX_NOACTIVATE`，一失焦就静音），见 §10.6 |
| `visible` | `false` —— 先建好、后台加载、要用时再摆位置显示 |
| `width` / `height` | `380` / `556` —— 380 是版式宽度（`hud.rs::HUD_WIDTH`，三处对拍），556 只是**首次**没量到内容高度前的占位 |

### 10.2 高度跟内容、宽度固定

根元素 `.hud` 是 `height: auto`（**不许** `height: 100%`）→ `api.resizeHud(h)`（`Math.ceil(getBoundingClientRect().height)`，2px 死区挡亚像素抖动）→ `hud.rs::resize_hud` 夹进 `[HUD_HEIGHT_MIN, 显示器高]`（`HUD_HEIGHT_MIN` = 220）再 `set_size`；数据没加载完时不报，上次高度记在 `LAST_CONTENT_H`，再打开直接用。

### 10.3 入口：特性菜单里的一级直达项

菜单加了一项 `kind: "action"` 的「HUD 记录板」（`src/petMenuModel.ts` 的 `HUD_MENU_ENTRY`），排在「卫戍协议」分组后。它不是面板页签 —— 塞进去会让 `menuTabs()` 与面板页签的「不重不漏」不变量说谎，所以动作项单独一个 `kind`、**没有 `tab` 字段**。代价：主栏多一行（196×239 → 196×271），Rust 的 `MENU_SIZE_COLLAPSED` 与 conf 的 `menu.height` 跟着改。

### 10.4 拖动 + 位置记忆

整条头部是拖动柄：`<header data-tauri-drag-region>` + `.grow` 占位 `span`（裸属性 = 只认直接点在这个元素上的按下；按钮自己会把拖动挡掉）。权限 `core:window:allow-start-dragging` 已在 `capabilities/default.json` 里，**窗口列表要加上 `hud`** —— 漏了的表现是「拖不动、且一点错误都没有」。位置由**后端**记：落盘线程收 `WindowEvent::Moved`，安静 400ms 后写 `config.hudPos`（一次拖拽只写一次）。桌宠那套「由前端调命令」不成立：前端拿不到「拖完了」那一刻。

### 10.5 锁定（鼠标穿透）与两个全局热键

「锁定」= `set_ignore_cursor_events(true)`（Windows 上即 `WS_EX_TRANSPARENT`），锁上后**唯一出口是全局热键**：`Ctrl+Alt+H` 显示 / 隐藏，`Ctrl+Alt+L` 开 / 关穿透。① **热键没注册上就不许锁**（`RegisterHotKey` 被占会返回 0，所以 `set_click_through` 先查 `HOTKEY_LOCK_OK`）。② **消息循环必须和 `RegisterHotKey` 同线程**（`WM_HOTKEY` 只投给注册它的线程队列，`GetMessageW(&mut msg, null, 0, 0)`）。不用 `tauri-plugin-global-shortcut`：多一个 npm 依赖 + 一份 capability + 一个 cargo 缓存里没有的 crate，而 `RegisterHotKey` 就是这件事本身（20 行），失败还能拿到「被占了」。穿透按钮已由 ADR-0038 的「识别」按钮取代，热键闸门仍在 Rust 侧。

### 10.6 不抢焦点（三处）

**打开**只 `hud.show()`，`hud.rs` 里**没有一处** `set_focus()`。**点击**：`focus: false` 只管打开那一刻，点按钮 `DefWindowProc` 照样激活窗口抢走前台（游戏音频就听不到），所以钉 `focusable: false`（`WS_EX_NOACTIVATE`）—— 窗口永远不会被激活，点击、`<select>`、拖动都照常；代价是**键盘输入进不去**，将来加输入框得单独开一个能聚焦的窗口。**收起**只 `pet.show()`，不走 `lib.rs::show_pet`（它会在「前台是全屏窗口」时抢焦点，ADR-0012，于是「收起 HUD」=「把游戏顶到后台」）。独占全屏里照样看不见（Windows 呈现链行为，见 ADR-0012），窗口化 / 无边框窗口才贴得上。

### 10.7 首帧门不需要

面板要等「前端画完第一帧」才显示（ADR-0009：否则看到黑块）。HUD 不需要：透明窗没画东西时是**全透明**的，且启动时已建好，所以 `open_hud` 直接摆好位置 `show()`，没有 `pending` 也没有 watchdog。

### 10.8 落盘改成补丁命令（否则两个窗口互相抹）

面板与 HUD 各持一份内存里的配置副本，而 `save_config` 写**整份** —— 面板保存一次就会把 HUD 刚记的 `hudRun` 与 `act3StageCalibrations` 整份抹掉。做法（与 `petPos` 同一套）：新增**补丁命令** `save_hud_run` / `save_stage_calibrations`，只改那一个字段；`save_config` 里 `hud_run` / `act3_stage_calibrations` / `hud_pos` / `pet_pos` 一律**保留服务端当前值**；HUD 不再调 `saveConfig()`。

### 10.9 这一节的验证

``pnpm verify`；本节断言见 §8 清单。

### 10.10 这一节被否决的选项

见 §9 与 §10.6 两条。

## 11. 视觉：明日方舟口径

| 语言 | 落地 |
|---|---|
| **近黑底 + 米白字 + 琥珀金**；金只给「当前 / 可操作 / 数值」 | `--ak-bg` `rgba(11,12,14,.9)` / `--ak-text` `#eae6da` / `--ak-gold` `#f2b62e` |
| **直角**；缺角靠 `clip-path` 切 | 全文件 `border-radius: 0`；敌人类型块与战场缩略图右下切 6~7px |
| **细线分层**（1px、低对比）+ 留白 | 头部下沿 1px 线 + 46px 金短线；盟约分组一根 1px 金竖线；底部按钮区一条顶线 |
| **字距与等宽数字** | 小标签 `letter-spacing: .06~.1em`；计数 / 战力 / 属性值 `tabular-nums` |

方舟记号（纯 CSS，没有加一个 DOM）：`.hud::after` 左上角 2×26px 金线；`.round::before` / `.route-head > span:first-child::before` 实心小金三角；`.type::before` 2×9px 暗金条；`.type` / `.bf-item` 右下切角；底色一层 135° 极淡斜纹（透明度 0.016，直接叠在 `background` 里，另起一层会把字压灰）。**不跟着风格化的**：`ROUTE_COLORS` 与 `tileColor` —— 是数据不是皮肤。色板全走 `--ak-*` 变量（定义在 `.hud` 上），变量块放在骨架属性**之后**：§10.2 门禁要在 `.hud {` 后 300 字符内读到 `height: auto`。

### 11.1 详情卡的能力文本走 RichText

`detail.ability` / `detail.desc` 若用 `{{ }}` 插值，`<$ba.stun>晕眩</>`、`<刺胄之弹>` 会原样露出。现在 `<RichText :text="ab.text" :data="constants" />` + `dataApi.gameConstants()`（39 KB，比 `enemies.json` 的 2.9 MB 便宜得多）：`<$术语>` 变下划线 + 悬浮释义、`\n` 变真换行、`<刺胄之弹>` 去尖括号（`tokenizeRichText`）；`format: TITLE` 的分段标题染金、不挂序号点（`.detail-ability.title`）。

### 11.2 尺寸

宽度固定 380；内容高度见 §13.4（常规 405），窗口跟着内容走（§10.2），本节没有改一行 Rust。

### 11.3 这一节的验证

三条：色板只有 `--ak-*` 一套（旧的 `#4a6d9e` / `#6d9bd1` / `#2f4a72` / `#223041` / `#232734` / `#333a4a` 一个都不剩）、`border-radius` 全 `0`、能力 / 描述走 `RichText`。

## 12. 图标：能用客户端解包的都用

### 12.1 分两类

| 类 | 例子 | 处理 |
|---|---|---|
| **纯白掩码** | 盟约字形 `icon_<bondId>`、区块标题（敌人准星 / 常驻盟约旗 / 临时盟约星）、锁 `mode_lock`、返回箭头 | **alpha = 亮度、RGB 刷白**，`<span>` + `background: currentColor` + `mask`，颜色跟着文字走 |
| **原色图** | 类型图标 `*_icon`、关闭 X（青）、chevron `arrow`、绝境王冠 `mode_abyss_icon`、首领恶魔 `round_info_boss_icon`（隐藏首领是青色的 `round_info_boss_icon_sp`，ADR-0044）、刷新、对勾 | 缩到最长边 64px，`<img>` |

产物 `public/ui/autochess/`（49 张 / 约 151 KB，**入库**），生成器 `scripts/gen_autochess_ui_icons.py`，已在 `pipeline.json` 登记（`inputs: ["fetch_art"]`）；客户端源包 `assets/art/autochess-ui/` 有 2428 张。

### 12.2 走台账，不硬编码

生成器写 `_manifest.json`（kind / key / 是否掩码 / 尺寸 / sha256 + `missing`），前端 `loadHudIcons()` 读一次、`HudIcon` 查表；缺图什么都不渲染（不占位、不逐个 404），台账拿不到就整表留空。

### 12.3 缺图与通配输入

4 个盟约字形（乌萨斯 / 伊比利亚 / 莱塔尼亚 / 聚合）+ 2 个类型图标（致命 / 复苏）缺图，因 `fetch_art_assets.ps1` 第 213 行：`ui\autochess` 走**整目录输入**，只读基础包 `$AbRoot`、**没合并热更包**（热更包在 `Arknights_Data\PersistentData\Bundles\ui\autochess`，3 个 AB / 28 MB，这 6 张全有）。修法：`Input = "ui\autochess"` → `"ui\autochess\*.ab"`（通配分支本来就同时扫基础包与热更包再按贴图名合并，第 177~208 行）；`verify_hud` 钉住「必须是通配输入」，写回整目录这 6 个下次重解会**静默消失**。

### 12.3b 字形规范化

裁内容包围盒（alpha > 32）→ 等比缩到最长边 → **居中贴进正方形画布** → 刷白掩码。画布 / 内容 = 64 / 56（= 0.875），字形盒 = 盘宽的 **46%**（46% × 0.875 = 40.25% ≤ 内盘 43.75%，留 1.8px 不压环）；客户端那批图有两套画布（16 张 132×132、内容占 0.64~0.77；7 张 ~100×100、占 0.94~0.96），不规范化会差 1.4 倍。落在 `gen_autochess_ui_icons.py` 的 `normalize_glyph()`。

### 12.4 没有图标就留文字

「设置」「跳过」与详情卡属性行保留文字（无齿轮图标 / `btn_skip` 是 161×46 整颗按钮 / 只有 `icon_hp`）。

### 12.5 盟约盘：竖排徽章

`.bond` 由 `inline-flex row` 改 `flex column`：盘 **30px**、字形盒 **20px**（= 盘 66%），名字 **9px** 挂下方。分组标题独立一行（chips 可用宽 286 → 整宽 362）；**9 列固定网格**（`repeat(9, 1fr)`，格宽 40.2px；4 字名字 9px = 36px 放得下，10 列 36.2px 溢出）；`white-space: nowrap`；缺字形不画盘子（`hasHudIcon`，26 个现在全齐）。类型图标 15 → **18px**，块内 padding 8 → 4、块间距 4 → 3，才把 5 块塞回一行。代价：21 个「盘 + 名字」要 4 行，常规态到 344（§13 重排后 405）。

### 12.5b 参考实现：`sganggs/Stronghold-Protocol`

参考 [sganggs/Stronghold-Protocol](https://github.com/sganggs/Stronghold-Protocol)（卫戍协议的开源复刻游戏，`public/js/ui/bondStrip.js` + `components.js` 的 `BondDisc` + `components.css` 的 `.bond__*`）：字形 `width: 66%`、名字 `font-size: calc(var(--disc) * .27)`、盘未激活底色 `radial-gradient(circle at 50% 30%, #46524d, #1d2421 72%)` 可取；SVG 分段环不取（HUD 没有「已站几人」）。

### 12.5c 圆盘定案：两态两素材

| | 可用（16 个） | 不可用（10 个） |
|---|---|---|
| 素材 | `1_1`（55×55 **纯白盘**，只有 alpha 形状） | `bond_icon_bg`（71×71，暗青盘 + 自带浅环） |
| 填充 | `#0EDDA8` | `#2C403B` |
| 边缘 | **没有环**，填充到 ~75% 后 **alpha 渐隐**到 `#166F59` | **浅色边环** `#565C5B`，贴在 85%~100% |
| 字形 | `#012011`（近黑） | `#CACCCC`（**浅色**，与上面反号） |

```css
/* `closest-side` 必需 —— 默认 farthest-corner 取 100%（30px 方框 = 21.2px），
   盘半径只有 15px，色标会被推到裁剪线外变成一圈硬白边。 */
background: radial-gradient(circle closest-side at 50% 50%,
  var(--disc-fill) 0 76%, var(--disc-fade) 90%, transparent 100%);      /* 可用 */
background: radial-gradient(circle closest-side at 50% 50%,
  var(--disc-fill) 0 74%, var(--disc-edge) 84%, var(--disc-rim) 93%, transparent 100%);  /* 不可用 */
```

测量见 [`research/盟约图标渲染定案.md`](../research/盟约图标渲染定案.md)：环层各只有 3~5px（@80px 盘），须 1px 环带取中位数、看**边缘切片**；结构侧工具 `scripts/probe_autochess_ui_ab.py`（LZ4AK 压缩，UnityPy 原生不解）。

### 12.7 字形逐张微调

规范化只统一**几何**，统一不了**视觉重量**：`gen_bond_glyph_page.mjs` → `.dev/bond-glyph.html`（滚轮 0.6~1.6、平移 ±6px）→ 只导**偏离默认**的 JSON → `import_bond_glyphs.mjs --file <json>` → `public/data/autochess_bond_glyphs.json`（稀疏格式 `{ "yanShip": { "s": 1.08, "y": -1 } }`，未写的键默认 1/0/0）→ `loadBondGlyphs()` / `bondGlyphTransform(bondId)` → `HudIcon` 的 `transform: translate(x,y) scale(s)`。26 张全有值，`s` **1.12 ~ 1.46**（均值 **1.201**），平移全为 0。

### 12.6 这一节的验证

5 条：台账与数据对拍（盟约字形 = `autochess_bonds.json` 里有源图的 22 个、类型图标 = `enemyTypeDatas[].icon` 的 7 个）、`missing` 为空（26 + 9 全齐）、无硬编码 `/ui/autochess/...`、生成脚本在 `pipeline.json` 的 steps 里、字形微调走数据文件。

## 13. 版面：回合计数与敌人信息分开

### 13.1 三块自上而下

| 区块 | 内容 | 能不能记 |
|---|---|---|
| ① 回合计数 | **两行 × 8 格**：1–7 + 一格「已记 N/15」/ 8–15。一格 = 回合号 + 那类特训的**客户端图标**（**只有图标**，名字在悬停里；空格只剩回合号），首领关 14/15 右上角挂**首领图标**；下方一行「每类 已记/应记」 | **只有这里能记** |
| ② 盟约 | 主要 / 附加两行，只列可用的（§3） | — |
| ③ 敌人信息 | 特异 + 本局 3 类 + 首领；点一类展开「特训敌人」面板 | 不记 |

`已记 2/3` 看不出**哪几个**回合记了，所以用表格；图标用 `enemyTypeDatas[].icon`，缺图那格只有回合号。**格子里只有图标**（行高 47 → **36**）；**两行 7 + 8**：格高 34，表格从 360×114 变成 **360×71**；**补齐到 8 + 8**：7 + 8 各自等分是第一行 49px、第二行 41px，右边缘都 360 但竖线差 8px，补一格「已记 N/15」后 `flex: 1 1 0` 算出同一个 43px。一格只剩 ~41px 时 `BOSS` 会和回合号挤成「14BOSS」，所以角标换成那枚**首领图标**（10px）；`ROUND_TABLE_ROWS = [7, 8]`，两段之和 = 15，`max - min === 1`。

记账入口只有一个：**点一格** → 切到那一回合 + 弹「回合 N 是哪类？」→ 选完即记（改 / 清空也在选择器里，`清空` 只在该格有记录时可点）；每类标**剩余槽数**，记满禁用并写明原因（`canMarkAt` 的 `reason`）。

### 13.2 内核：从「当前回合」长大成「指定回合」

| 函数 | 作用 |
|---|---|
| `roundLedger(run)` | 15 格的一列 `{ round, type, boss }` —— 表格渲染的唯一来源 |
| `markOf(run, round)` / `clearAt(run, round)` | 读一格 / 清一格（空清原地返回） |
| `canMarkAt(run, round, type, slots)` | 能不能把这一格记成该类 |
| `markAt(run, round, type, slots)` | 记一格（原来记着别的 → **覆盖**，不占第二个槽） |
| `markedTotal(run)` | 「已记 N/15」，按表格数（不是 `roundMarks` 的键数） |

`canMarkAt` 的易错判据：**先清掉这一格再数槽** —— 同一格重记同一类不能被自己占掉名额。`markRound` / `clearRound` / `canMarkRound` 保留原语义（`clearRound` 转发 `clearAt`）。

### 13.3 两处语义

**「撤销」清本回合那一格**（记账不自动推进，往上一格清会清到别的回合）；**类型卡不显示 `已记 2/3`**，计数搬到表格下方（`特异 2/6 · 飞行 1/3 …`），`记满` 的绿字一起搬。

### 13.4 量出来的尺寸

浏览器预览（380 宽，CDP 量 `.hud`）：常规（记了 6 格）**405**、选择器展开 **459**、展开「飞行」面板 **833**（面板自己滚，`max-height: 360`）；设置态已随 §14 删除（删前 698）。表格 360×71，单格 **43×34**；计数行图标 12 → **16**、行内文字 9.5 → 10px。

### 13.5 这一节的验证

新增十四条、改写两条（「点类型 = 展开成员」「两块都在」）；要点是 `markAt` 写**指定回合**、改一格 = 覆盖、`roundLedger` 15 格、`clearAt` 空清原地返回、`ROUND_TABLE_ROWS = [7, 8]`、表格两层（`ledgerRows` → `s in row`）、格子无名字（`rc-name` 不许回来）、无 `clampRound(round - 1)`、`.type.done` 已删。

## 14. HUD 不做设置，只做看板

### 14.1 问题：设置态里每一样都有自动来源了

| 设置态里的东西 | 填法 | 现在谁填 |
|---|---|---|
| 8 选 3 特训敌人 | 手点 / OCR | 出怪识别的 `pickedTypesOf`（ADR-0042）写 `HudRun.enemyTypes` |
| 「新一局」清空 | 手点 | 换局信号（排期指纹 `battleSig`）自动清手记与悬赏 |
| 首领下拉（两组 optgroup） | 手动选 / OCR | 「识别」写 `HudRun.bossId`（ADR-0038） |
| 禁用盟约（点一下划掉） | 手动点 / OCR | 「识别」的 `mergeBondStates` 写 `HudRun.bannedBonds` |
| 本局战场（缩略图网格） | 手动选 / OCR | 「识别」顺带 `map_panel_sample` → `pickBattlefield` |

没有一样是唯一入口，代价有两条：① 380px 宽的看板常态多出近 400px 高（战场网格 3 行占 200px）；② 手点与自动源打架 —— 手点永远赢（`markOf` 优先于 `autoMarks`），「手点记错一局」会一直压着内存的正确排期。

### 14.2 整块删掉，不留半套

删的是**整个设置态**：头部「设置 / 完成」与 `editing`；8 选 3 的 `.type.pick` / `toggleType`；首领 `<select>` / `bossGroups`；盟约的 `.bond.toggle` / `bond.banned` / `toggleBan`；战场缩略图网格（`.bf-grid` / `.bf-thumb` / `bf-cur` / `thumbOf` / `brokenThumbs`）与 `pickBattlefield(no)`；「新一局」`resetRun` 与 `isCalibrated` / `battlefieldFields` 读数；只服务设置态的内核 `toggleEnemyType` / `toggleBannedBond` / `bossOptionsOf` / `BossOption` / `stageThumbUrl` / `stageFieldsOf`。**留下的**：`HudRun` 四个字段（只由识别与内存写：`mergeRecognition` / `pickedTypesOf` / `matchBattlefield`）、回合计数表的**手记**、计数行 / 敌人信息 / 详情卡 / 悬赏候选 / 浮窗、`.type.fixed`。

### 14.3 代价

① **OCR 认错时没有手动纠正入口**：两套同名首领（回合 14 的 `h07_*`、隐秘核心回合 15 的 `h08_*`）只能重按「识别」，或等内存接上 `SceneGameData`（`bossId` / `bannedBonds` 在那条链上，还没接）。② **标定读数没了**：要查哪张没标，跑标定页。③ 内存那条路要提权才生效（游戏是 High 完整性）；没提权又不想 OCR 的话 3 类会一直空着。

### 14.4 这一节的验证

「删干净」断言：负向断言钉住 `editing` / `toggleType` / `toggleBan` / `pickBoss` / `resetRun` / `bf-grid` / `<optgroup` 与 `toggleEnemyType` / `toggleBannedBond` / `bossOptionsOf` / `stageThumbUrl` / `stageFieldsOf` 不再出现，自动写入两条路必须在。`verify_launch.mjs`（55 条命令）等全绿。

## 15. 未定

- **吉兆飞鳞的实机形状与数据不一致**：实机是「一个 N，然后一条直线进蓝门」，数据里的路线是宽 N + 一个 1 格宽的窄 N + 短直线（回合 4：`(4,8)→(4,6)→(1,6)→(1,3)→(4,3)→(4,2)→(1,2)→(1,1)→(4,1)→(4,0)`）；窄 N 可能只是太快没看清，也可能是客户端把 checkpoint 平滑掉了（`visitEveryCheckPoint=false` + 允许斜走）。现照数据画，未决定是否为它单开一条截断路线。
- **首领关（14/15）的实机底图**：最终领袖场地只框到半张 6×17 棋盘，四角标不出来，暂走网格（`STAGE_DRAWABLE_FIELD_INDEX = 1`）。