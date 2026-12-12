# 文档索引

> **结论**：这里是卫戍 HUD 的规格书 —— 现在的口径、依据与边界。每篇开头那句「结论 / 决定」就是它要回答的问题；细节在正文。开发过程中的试错不在这里。

本索引由 `scripts/gen_docs_index.mjs` 生成，改完文档跑 `pnpm docs:index` 刷新；`pnpm verify` 会检查每篇文档都已登记。

## 目录约定

| 目录 | 放什么 |
|---|---|
| `adr/` | 架构决策（ADR），一条决定一个文件，编号沿用旧仓、只增不重编 |
| `guides/` | 操作手册：实机体检、结构总览、标定、资源提取 |
| `player/` | **面向玩家**：下载安装、首次运行与权限、常见问题、反馈（发布页直接引用这几篇） |

## ADR —— 架构决策

| 文档 | 标题 | 一句话 |
|---|---|---|
| [`adr/0010-single-instance-and-wake.md`](./adr/0010-single-instance-and-wake.md) | ADR-0010：单实例与「再点一次 exe」的唤醒通道 | 单实例靠 `instance.<mode>.json` 心跳文件判定（每 2 s 写一次，`now - at <= 6000ms` 且 `pid_alive` 且构建模式相同），再点一次 exe 走 `wake.request` 文件，由已有实例的轮询线程把主面板调到前台；每条启动去向都写 `a… |
| [`adr/0037-hud-manual-board.md`](./adr/0037-hud-manual-board.md) | ADR-0037 卫戍协议 HUD 是「手动记录板」，不是第二条识别链 | HUD 是第 4 个窗口（`label: hud`，透明 / 置顶 / 无边框 / 点击不抢焦点），把「情報確認」那张开局情报表贴在游戏画面上：首领 / 3 类特训 / 禁用盟约 / 本局战场由「识别」按钮与本局内存写入（ADR-0038、ADR-0042）；「每回合出了哪类」与回合号只由玩家点… |
| [`adr/0038-hud-recognition.md`](./adr/0038-hud-recognition.md) | ADR-0038：把「本局页」识别接进 HUD（只认开局情报，不认回合） | HUD 头部的「锁定」按钮换成「识别」，按一次对国服「确认本局信息」页整帧 OCR，把首领 / 特训类型 / 禁用盟约 / 本局战场并进 HUD；页头认不出就一个字段都不改，回合与出怪一律不动。 |
| [`adr/0039-hud-floating-pane-pilot.md`](./adr/0039-hud-floating-pane-pilot.md) | ADR-0039：把 HUD 的「敌人信息」做成可浮出的独立窗口 | HUD 的每块信息做成可显示 / 停靠 / 浮动的**组件**——同一个 `HudApp.vue` 按窗口 label 决定画哪几块，状态权威在 Rust（整份广播），浮窗在 `tauri.conf.json` 里预建、`setup` 里藏好。§1–§7 只把「敌人信息」浮出去，§9（即 §L2… |
| [`adr/0040-bounty-offer-recognition.md`](./adr/0040-bounty-offer-recognition.md) | ADR-0040：认「悬赏决策」那一屏（卡面那段话就是主键） | 曾用 HUD 的「识别」按钮对这一屏整帧 OCR、按卡面整句与 135 条载荷对拍认出候选卡，**该做法已由 ADR-0061 取代**——候选改从抓包 `302.specialPreparation` 取，HUD 不再 OCR。匹配口径（整句主键、门槛、几何聚合）与产物 `autochess_… |
| [`adr/0041-hud-enemy-stat-scaling.md`](./adr/0041-hud-enemy-stat-scaling.md) | ADR-0041 HUD 的敌人数值 = 「模式 × 回合」加成后（表只有攻击与生命） | 悬赏卡 / 详情卡四维 = 图鉴白值 × 模式系数 × 回合系数。乘区优先取活动表（`source = "data"`），为空时退回 PRTS 逐回合表并标「估算（PRTS 表）」（`source = "prts"`）；多人·终极用实机实测因子（`source = "measured"`）。防御… |
| [`adr/0042-hud-live-rounds-from-memory.md`](./adr/0042-hud-live-rounds-from-memory.md) | ADR-0042 出怪识别 —— 只读游戏内存拿「整局排期」 | 整局 15 回合的出怪排期从游戏内存只读获取。首次扫堆定位（指针链优先），之后每 500 ms 点读这一百多个对象；不写游戏内存、不注入、不挂钩子。读法以 ADR-0054 为准。 |
| [`adr/0043-live-battle-status.md`](./adr/0043-live-battle-status.md) | ADR-0043 实机状态 —— 阶段 / 回合 / 倒计时 / 生命 / 漏怪 | 阶段 / 回合 / 阶段倒计时 / 每个玩家的生命与商店等级 / 联防漏怪数全部从内存读：首选指针链 `AutoChessBattleSceneData`（ADR-0054），链不可用时退回扫堆找 `AutoChessBattleSceneStatus`；与出怪排期共用同一条 0.5 s 点读循环。 |
| [`adr/0044-hud-status-component.md`](./adr/0044-hud-status-component.md) | ADR-0044：HUD 的第五块组件「游戏状态」 | 记录板加第五块组件「游戏状态」（窗口 label `hud-status`）。标题栏就是难度 / 回合 / 阶段 / 倒计时四段；正文是本局各类敌人的出现计数行 + 本回合出怪卡片（特训与首领为大卡；**2026-12-11 起不再分大小，一律两列，见 ADR-0169**）。数字全部来自内存，… |
| [`adr/0045-live-scene-prep-phase.md`](./adr/0045-live-scene-prep-phase.md) | ADR-0045 准备阶段就能读到的「本局场景数据」（禁用盟约 / 首领） | 本局场景数据 `SceneGameData` 在进作战前就已在内存里。用 `mode_` 字符串槽反推对象（槽 − 0x10）、类名 `SceneGameData` 收口，同一遍扫堆顺带读出 `bannedBonds` / `bossId` / `hiddenBossId` / `selfInd… |
| [`adr/0046-drop-rounds-dex.md`](./adr/0046-drop-rounds-dex.md) | ADR-0046：删掉「回合计数」组件，「敌人信息」改成「敌人图鉴」 | 记录板上不再有回合计数（手记账本），出怪计数只认内存排期。「敌人信息」扩成「敌人图鉴」：chip 列数据里全部特训类型 + 一枚首领 chip，点开是平铺头像网格，点格开详情。 |
| [`adr/0047-match-records.md`](./adr/0047-match-records.md) | ADR-0047：对局记录组件（每位玩家的策略 / 每回合布阵与盟约层数 / 漏怪明细） | 记录板加一块「对局记录」（窗口 `hud-records`），每位玩家一块可折叠卡片，自己第一、默认展开。记录在 Rust 侧 `RECORD_BOOK` 里按回合攒：策略与指令变化点、每回合布阵与**盟约层数**（服务端 `stackCnt`；客户端那份只有人数，只进悬停）、漏怪明细、悬赏归属… |
| [`adr/0048-self-battle-leaks.md`](./adr/0048-self-battle-leaks.md) | ADR-0048 自战漏怪（`SelfBattleRoundStatus`）：按形状初筛、按类名收口 | 「应出」从内存读（`AutoChessBattleSceneStatus.selfBattleInfo` 的 `instIdList`，读不到退链上 `SelfBattleData`），两条内存路都空时退回「排期 Σ + 悬赏档位表」区间。「已杀 / 已漏」没有来源：这一版客户端没有实例化 `S… |
| [`adr/0049-debug-pane-and-roster-dedup.md`](./adr/0049-debug-pane-and-roster-dedup.md) | ADR-0049 内存转储块与对局记录去重 | 删掉记录板顶部 `.hud-live-state` 那一行（数字各有归属），新增第六块组件 `debug`（浮窗 `hud-debug`，出厂不显示）把每拍读到的内存摊成等宽文本；对局记录去重键从 `(棋子 id, 站位)` 改成 `(kind, 实例 id)`，`inst ≤ 0` 不去重。 |
| [`adr/0050-match-session.md`](./adr/0050-match-session.md) | ADR-0050 对局会话（准备阶段 / 开始时间 / 结束时间 / 结算落盘） | 「准备阶段」只指**对局开始之前**（`0 未开始` / `1 载入中`，以及没有战场状态但已读到本局身份的那一屏），进了对局一律用游戏原名；`LiveSession` 跟着 `RecBook` 走，记录组件标题旁写「开始 HH:MM」、结束过才追加「· 结束 HH:MM」；进结算的第一拍把 `… |
| [`adr/0051-pane-fold.md`](./adr/0051-pane-fold.md) | ADR-0051 浮窗「收起」：内容块藏起来，窗口缩到只剩头 | 浮窗窗口头在「收回」左边加一枚「收起 / 展开」，点了把内容整块隐藏、窗口缩到只剩一行头；收起状态只在内存里、不进 `hudLayout`，与「收回」和「关掉显示」是三个不同的档。 |
| [`adr/0052-manual-scan.md`](./adr/0052-manual-scan.md) | ADR-0052 内存扫描的生命周期：不跟着 HUD 自动开 | 扫描生命周期与 HUD 可见性彻底解耦 —— 打开 / 收起 HUD 都不碰扫描；开关由抓到新对局的 `300` 包自动开、对局结束自动关（ADR-0060）；结算并把对局记录落盘后自己收工，同时清空对局状态与记录板。 |
| [`adr/0053-match-identity-gate.md`](./adr/0053-match-identity-gate.md) | ADR-0053 扫描结果必须带「本局身份」 | 扫堆结果必须是「有排期表 **且** 有本局身份」——`SceneGameData` / `AutoChessBattleSceneStatus` / `AutoChessBattleSceneData` / `AutoChessDataCenter` 四者之一。只有排期表的整份丢掉、不进缓存；… |
| [`adr/0054-pointer-chain.md`](./adr/0054-pointer-chain.md) | ADR-0054 状态 / 场景改走指针链（`AutoChessBattleSceneData` → module → data） | `AutoChessBattleSceneData` 是本局的根，每个 module 的 `data` 都在 `+0x18`；poll 每拍沿这棵树一次读完整局的状态 / 场景 / 排期 / 玩家 / 漏怪，不再扫 5 GB 找状态。扫堆只剩「首次进局 / 换局时找 `sd`」这一件事。 |
| [`adr/0055-prematch-info-datacenter.md`](./adr/0055-prematch-info-datacenter.md) | ADR-0055 确认本局信息 / 选策略阶段就能读本局信息（`AutoChessDataCenter`） | 整局的身份与信息（模式 / 首领 / 隐藏首领 / seed / 10 条禁用盟约）在匹配成功那一刻就挂在 `AutoChessDataCenter` 上，不用等进作战。它是身份白名单里的第四类；新鲜度只认 `forceEndTime@0x70 == 0`，否则只当「场景对象还没建出来」时的最后… |
| [`adr/0056-round-table-mixing.md`](./adr/0056-round-table-mixing.md) | ADR-0056 出怪排期不许混表——一回合只有一类，当前回合以服务端权威行为准 | 一回合只有一类特训。排期用服务端权威行当锚点按地址分段，只保留锚点所在那一段；当前回合用权威行覆盖；最后再按 `type` 归一到唯一一类。三道闸逐级兜底，任一失效都不会画出「两类型同回合」。 |
| [`adr/0057-bounty-pane-wiring.md`](./adr/0057-bounty-pane-wiring.md) | ADR-0057 悬赏块接内存——「本回合」那几只 + 「可选」那几张，分两段说 | 悬赏块两段来源不同、不能合并。①「本回合」读内存 `preparationStatus.effectEnemies`，是这一回合**因悬赏额外加来的怪**，跟着服务端说的回合走；②「可选」是机变那一屏摆出来给人挑的 6 张，来自抓包 `302.specialPreparation`（ADR-00… |
| [`adr/0058-enemy-stat-debug-memory.md`](./adr/0058-enemy-stat-debug-memory.md) | ADR-0058：卡片上的「预测值（内存读数）」——debug 专用的敌人四维内存对照 | 本回合出怪卡片只给「生命」「攻击」两格在预测值后面缀一个括号，括号内是本回合内存读到的真值；**上屏**只在 debug 构建启用，发行版不发这条渲染。但**采样本身**（写 `enemy-stats/*.jsonl` 供对表）在发行版也自动跑，不需要手动开脚本。**卡面上的读数已由 ADR-0… |
| [`adr/0059-network-tap-scene-constants.md`](./adr/0059-network-tap-scene-constants.md) | ADR-0059：开局常量改由网络旁路取（`300 AllStateSyncDn`） | HUD 的 6 项开局常量（`modeId` / `bossId` / `hiddenBossId` / `bannedBonds` / 3 类特训 / 战场编号）改从明文 TCP 6101 上的 `300 AllStateSyncDn` 解，内存与 OCR 降为后备。 |
| [`adr/0060-auto-memory-scan-on-300.md`](./adr/0060-auto-memory-scan-on-300.md) | ADR-0060：内存扫描改由「抓到 `300`」自动开关（删掉那颗按钮） | 去掉「启动 / 扫描中」按钮，内存扫描由 Rust 侧编排线程 `netsniff::spawn_auto` 依据采集端写出的 `scene.json` / `ended.json` 自动开关；新一局按 `stageSeed` 去重并 `force = true` 全扫，结束信号后等 15 s … |
| [`adr/0061-bounty-candidates-from-net.md`](./adr/0061-bounty-candidates-from-net.md) | ADR-0061：HUD 的悬赏候选改由抓包 `302` 取，HUD 里不再保留 OCR | 悬赏决策那 6 张候选只从 `302 ChangeStatusDn` 的 `specialPreparation` 解，`332` 补「谁选了第几张」；HUD 内的 OCR 整条下线，不留兜底。 |
| [`adr/0062-selfcheck-into-titlebar.md`](./adr/0062-selfcheck-into-titlebar.md) | ADR-0062：自检从窗口左下角挪进标题栏 | 记录板的自检改成标题栏里的一颗胶囊（「组件」右边），点开是标题栏下沿的下拉、点面板外面就收起；标题栏本身不再等数据加载，加载中 / 加载失败时也在 —— 那一屏恰恰是自检最该回答「为什么」的时候。 |
| [`adr/0063-ui-copy-cleanup.md`](./adr/0063-ui-copy-cleanup.md) | ADR-0063：界面文案只留「状态与数据」，删掉操作引导与实现细节 | 记录板上的字只回答三件事 —— 这是什么、多少、现在什么状态。操作引导（「点一下看详情」）、实现细节（`300` / `stageId` / `AutoChessBattleDataModel` / ADR 编号）、以及和可见文字重复的悬停提示，一律不进界面；数据解释保留但压成一行。 |
| [`adr/0064-titlebar-icons-reactive.md`](./adr/0064-titlebar-icons-reactive.md) | ADR-0064：标题栏在数据之前挂载，图标台账必须响应式 | 记录板标题栏（连同自检胶囊和 ✕）不等数据就先画出来，所以图标台账改成 `shallowRef`、`<HudIcon>` 跟着重算；同时标题栏里**只有状态标允许缩**（省略号），标题 / 组件 / 自检 / ✕ 一律 `flex: none` —— 380 宽里谁都不许把退出键挤没。 |
| [`adr/0065-match-history.md`](./adr/0065-match-history.md) | ADR-0065：对局历史（回看 `matches/` 里已经落盘的每一局） | 在「对局记录」块里加**第三段视图**——列表（扫 `matches\` 的每一份记录）+ 详情（同一段玩家卡片，数据换成落盘那份）。不新增窗口、不新增组件、不改落盘格式：读取由 Rust 新增的四条命令（`history_list` / `history_get` / `history_del… |
| [`adr/0066-hud-width-360.md`](./adr/0066-hud-width-360.md) | ADR-0066：HUD 版式宽度收到 360 | 七个 HUD 窗口的宽度从 380 收到 360 —— `hud.rs::HUD_WIDTH` 是唯一来源，`tauri.conf.json` 的七个窗口与 `src/style.css` 的预览宽度都跟着它；版式不重排，记录板在 360 下没有横向溢出，标题栏仍留得住伸缩余量。 |
| [`adr/0067-board-width-presets.md`](./adr/0067-board-width-presets.md) | ADR-0067：记录板宽度切三档（320 / 360 / 400） | 记录板的宽度从「固定 360」改成三档可选 —— 320 / 360 / 400，默认 360，入口在记录板标题栏的「组件」菜单；宽度存 `config.hudWidth`（补丁命令 `set_hud_width`），六个浮窗仍固定 360。 |
| [`adr/0068-choice-reward-names.md`](./adr/0068-choice-reward-names.md) | 0068 机变档的代号翻成人话：档名 + 非悬赏奖励（装备画图标） | 机变「选卡档」的 `spId` 与 6 个 `slots[].unitId` 不再只显示代号。新增数据文件 |
| [`adr/0069-data-package-client-version.md`](./adr/0069-data-package-client-version.md) | ADR-0069：数据包 manifest 带上游戏版本（Client / Data） | `export_hud_data.ps1` 从 `arknights_actool/public/data/_provenance.json` 把 |
| [`adr/0070-enemy-stats-via-pointer-chain.md`](./adr/0070-enemy-stats-via-pointer-chain.md) | ADR-0070 四维采样改走指针链（`Scheduler.m_managedWaveEnemies`），战斗中不再全堆扫描 | 敌人四维采样不再按 `Enemy` 类指针扫私有堆，改成每局找一次 `Torappu.Battle.Scheduler` |
| [`adr/0071-route-overlay.md`](./adr/0071-route-overlay.md) | ADR-0071：路线覆盖层 —— 把飞行路线直接画到游戏画面上 | 准备阶段点「出怪卡片」上飞行怪那颗「路线」按钮，就把这只怪的入场路线画到**游戏画面**上 —— 第八个窗口 `hud-overlay`（透明 / 置顶 / 无边框 / **点击穿透** / 不抢焦点），盖在游戏客户区上，按「一张场地一组四角」的老标定把格子坐标投到底图像素、再按归一化矩形铺到屏… |
| [`adr/0072-match-watermark.md`](./adr/0072-match-watermark.md) | ADR-0072：新一局不认上一局残留的战场状态（开赛时刻水位线） | 每次**换局**（`300` 的 `stageSeed` 从非 0 变成另一个非 0）时记一个「本局开赛时刻」；**阶段截止时刻早于它**的 `AutoChessBattleSceneStatus` 一律不算本局 —— 缓存校验、扫描的身份判定、poll 读数三处统一按这条挡。HUD 中途启动的… |
| [`adr/0073-camera-pose-probe.md`](./adr/0073-camera-pose-probe.md) | ADR-0073：把路线覆盖层的机位改成「读相机位姿」，先落一个探针 | 路线覆盖层的「底图像素 → 屏幕」这一段，从「按阶段拍一张截图反解单应」改成**读游戏自己的相机位姿**（`CameraController` 的 `m_cacheCameraPos` / `m_cacheCameraRotation` / `m_cacheFov` + `AutoChessCa… |
| [`adr/0074-status-twin-pick.md`](./adr/0074-status-twin-pick.md) | ADR-0074：同一回合有几份「战场状态对象」时，挑带盟约载荷的那份 | 扫堆选 `AutoChessBattleSceneStatus` 时，如果几个候选的 `state` / `round` / `forceEndTs` **完全打平**（= 同一个状态的几份副本），最后一条判据改成「谁带盟约载荷」（`preparationStatus[uid].bonds` 的… |
| [`adr/0075-camera-probe-by-class.md`](./adr/0075-camera-probe-by-class.md) | ADR-0075：相机探针改按类名定位（形状筛不收敛） | `maybe_probe_camera` 找 `CameraController` / `AutoChessCameraPlugin` 的方式，从「按字段形状在堆里筛」改成「**按类名定位，再扫实例**」：`class_from_name`（元数据里按名字串反查类指针）→ `instances_… |
| [`adr/0076-round1-status-ts-zero.md`](./adr/0076-round1-status-ts-zero.md) | ADR-0076：第一回合扫不到状态对象 —— 允许 `forceEndTs` 还没写的候选 | 扫堆找 `AutoChessBattleSceneStatus` 时，不再要求 `forceEndTs` 非 0：`ts == 0` 的候选也收进来，但**只在与链上阶段头（`state` + `round`）一致时采用**。同时把「链上状态在、服务端状态对象还没扫到」那一路的重扫判据从「30 … |
| [`adr/0077-camera-instance-scoring.md`](./adr/0077-camera-instance-scoring.md) | ADR-0077：相机探针按实例打分，挑不出就把字段布局摊出来 | `maybe_probe_camera` 找到多个 `CameraController` 实例时，按「插件类名对得上 > `fov` 说得通 > 位姿说得通」打分选一个；**没有一个及格就别硬用**，改成把该实例 `0x10..0x130` 的 f32 布局和插件的 `0x10..0x80` 摊… |
| [`adr/0078-camera-instance-via-plugin.md`](./adr/0078-camera-instance-via-plugin.md) | ADR-0078：相机实例只能从插件链认，位姿偏移实测有效 | `maybe_probe_camera` 找相机本体改成**只走指针链**：`AutoChessCameraPlugin@+0x18` → `CameraController`，用「`+0x18/+0x20/+0x28` 是 `Camera`、`+0xC8` 回指插件、四元数平方和 ≈ 1、`f… |
| [`adr/0079-grid-half-cell-and-phase-homography.md`](./adr/0079-grid-half-cell-and-phase-homography.md) | ADR-0079：标定的口径是「格索引 → 格中心」；机位单应按相位分档 | `ACT3_STAGE_CALIBRATIONS` 的十组四角**保持原值不动**，并把它写清为「格索引 → **格中心**」（`(0,0)` 是第 0 格中心、`(8,4)` 是第 8 格中心，即 9×5 棋盘的两端）；**画棋盘格**时必须画在**半格处**。另外新增 `ACT3_OVERL… |
| [`adr/0080-route-test-button.md`](./adr/0080-route-test-button.md) | ADR-0080：内存转储区加「路线测试」按钮 | 在内存转储区的工具条上加一个 **路线测试** 按钮，点一下就画**完整 9×5 棋盘格**（竖线 10 条 + 横线 6 条，外加一条虚线对角线）；再点一次收起。 |
| [`adr/0081-camera-position-type-shop.md`](./adr/0081-camera-position-type-shop.md) | ADR-0081：准备阶段的「商店开 / 关」改由相机档位判定 | 覆盖层挑机位单应（ADR-0079）用的「准备·商店开 / 准备·商店关」两档，改由**相机自己的状态**判定。档位字段 `+0x3C` 只用于诊断日志：它**不是相位枚举**，而是「地图选项下标 × 左右视角」（见 §2），跨图跨边都不稳定；真正的判定走 ADR-0086 的位姿学习。 |
| [`adr/0082-camera-probe-thread.md`](./adr/0082-camera-probe-thread.md) | ADR-0082：相机探针改成独立线程，不跟「抓到 `300` 才开」的内存扫描绑在一起 | `maybe_probe_camera` 的驱动方从「对局扫描 / poll 循环」改成**一条常驻线程** `spawn_camera_probe`——自己按 pid 开句柄、自己节流（每秒看一眼，定位失败 15 s 后重试），与内存扫描、对局阶段完全解耦。 |
| [`adr/0083-manual-camera-phase.md`](./adr/0083-manual-camera-phase.md) | ADR-0083：覆盖层相位留一个人工兜底（机位·自动 / 关 / 开 / 战） | 内存转储工具条上加一枚「机位·…」按钮，点一下在 `自动 → 商店关 → 商店开 → 作战` 之间循环；选中的相位直接顶替 `overlayPhase()` 的自动判定，默认仍是 `自动`。 |
| [`adr/0084-camera-locate-regions.md`](./adr/0084-camera-locate-regions.md) | ADR-0084：相机定位改成「类名串在私有堆 + 镜像里一起找」，抹不开就深查 | `maybe_probe_camera` 找 `AutoChessCameraPlugin` 的类指针时，名字串的搜索范围从「只扫私有堆」扩大到**私有堆 ∪ 模块镜像**，并用 `class_from_name_near`（名字串 ±64 MB 内找引用）；一轮下来没有可用实例时再做一次**全… |
| [`adr/0085-camera-reverse-lookup.md`](./adr/0085-camera-reverse-lookup.md) | ADR-0085：相机定位加一条反查链——从 `CameraController` 找插件 | 插件正向那条链（按类名找 `AutoChessCameraPlugin` 的类 → 扫实例）失败时，改从 **`CameraController` 实例反查**：控制器 `+0xC8` 回指插件，拿到插件地址就能读 `+0x3C` 的机位档位。两条链都不依赖「插件类名一定找得到」。同时把实例扫描… |
| [`adr/0086-phase-by-camera-pose.md`](./adr/0086-phase-by-camera-pose.md) | ADR-0086：相位改按「相机位姿」认，手动机位即「教一次、记住」 | 准备阶段两档 / 作战的相位判定，优先用**相机位姿**（`CameraController.m_cacheCameraPos`，随命令 `camera_pose` 下发）。用户手动指定过一次相位（`机位·关 / 开 / 战`）后，程序把那一刻的位姿记进 `localStorage`（`场地 →… |
| [`adr/0087-bounty-offer-collapse-on-prep.md`](./adr/0087-bounty-offer-collapse-on-prep.md) | ADR-0087：悬赏候选随「选卡阶段结束」收起，不再等回合翻页 | 悬赏 6 张候选的寿命从「选择**回合**结束」收紧到「选卡**阶段**结束」。`2 特训备战`（及其重开 `103`）里照常铺满 6 张；阶段一翻到 `3 备战`（或之后的作战 / 结算），候选立刻整组收起，只留**自己选的那张卡**与**「选卡」那一行**（谁选了哪张）。回合号没变也收。 |
| [`adr/0088-enemy-detail-raw-data.md`](./adr/0088-enemy-detail-raw-data.md) | ADR-0088：敌人详情卡照 actool 的 EnemySheet 展开；级别页签 = 图鉴原值，末位「回合 N」= 当回合加成 | 详情卡去掉「原始数据」按钮，直接按 arknights_actool 的敌人情报卡（`EnemySheet`）展开（**不要登场与敌人模型两块**）。`级别 N` 页签显示该级别的**图鉴原值**（不乘卫戍协议的回合 / 模式加成）；**从当回合敌人 / 首领卡**进来时，页签末位多一个 `回合… |
| [`adr/0089-chess-dex-pane.md`](./adr/0089-chess-dex-pane.md) | ADR-0089：新增「棋子图鉴」组件（`hud-chess`） | 记录板加第七块组件「棋子图鉴」（`hud-chess`，360 × 520）。一格一名干员，点开看这一枚棋子：等阶 / 态 / 练度 / 盟约 / 卫戍特质，下面接**基础面板 / 技能 / 特性 / 天赋**（干员本体）。参考 arknights_actool 的「棋子」页（`ChessTab… |
| [`adr/0090-status-batch-by-row-round.md`](./adr/0090-status-batch-by-row-round.md) | ADR-0090：服务端出怪批次按「行自己的回合」归位，不再整批算当前回合 | `AutoChessBattleSceneStatus.roundEnemies@0x30` 这一批行**按行自己的 `round@0x28` 分桶**；只有 `round == 当前回合` 的行算当前回合的权威行，别的回合的行一行都不碰当前回合（只写一行诊断）。2026-12-05 实机：换回… |
| [`adr/0091-merged-hud-windows.md`](./adr/0091-merged-hud-windows.md) | ADR-0091：HUD 收成两个合并窗 —— 实况窗（默认穿透）+ 信息窗（普通可缩放） | 七个组件浮窗与「停靠 / 浮动」布局整套下线，HUD 只剩两个记录板家族窗口：`hud` = **实况窗**（游戏状态 / 盟约 / 悬赏，固定 360 宽、高度跟内容、**默认点击穿透**），新开的 `hud-info` = **信息窗**（敌人图鉴 / 棋子图鉴 / 对局记录 / 内存转储，… |
| [`adr/0092-info-window-app-shell.md`](./adr/0092-info-window-app-shell.md) | ADR-0092：信息窗改成「信息类 app」—— 应用栏 / 分段 Tab / 工具栏 / 网格与列表 | 信息窗（`hud-info`）的界面从「方舟金黑角标面板」换成**信息类 app** 的语言：顶部应用栏（标题 + 状态 + 自检 + 退出；穿透那枚已由 ADR-0094 删掉）→ 分段 Tab（敌人图鉴 / 棋子图鉴 / 对局记录 / 转储）→ 每页工具栏（计数 + 筛选 + 网格/列表）→… |
| [`adr/0093-live-board-slim.md`](./adr/0093-live-board-slim.md) | ADR-0093：实况窗收成「纯看板」—— 去标题栏、四段头与战场搬进转储、盟约读到才铺、隐藏首领压到 R15 | 实况窗（`hud`）只留数据本身 —— 不再有标题栏（`卫戍协议HUD` + 扫描状态标）；难度 / 回合 / 阶段 / 倒计时那一行与「战场」行从看板撤进转储；禁用盟约没读到时**连图标行都不画**（只留一行事实）；隐藏首领**第 15 回合开始才出现**（看板那枚卡与图鉴的「本局」标记一起压）。 |
| [`adr/0094-live-window-transparent-no-click-through.md`](./adr/0094-live-window-transparent-no-click-through.md) | ADR-0094：实况窗整窗透明 + 删掉「点击穿透」整套 | 实况窗（`hud`）去掉最后一块底板（背景、描边、左上角金线全删，整窗透明），并且**删掉鼠标穿透这套功能**：不再有 `CLICK_THROUGH` / `set_ignore_cursor_events` / `hud_set_click_through` 命令、不再有 `Ctrl+Alt+… |
| [`adr/0095-live-info-blocks.md`](./adr/0095-live-info-blocks.md) | ADR-0095：实况窗的信息块排版 —— 三张薄卡 + 统一块头（「C1」） | 实况窗（`hud`）的信息区从「无底排版 + 六档字号」改成**薄卡 + 统一块头**：出现回合 / 本局首领 / 本回合出怪 / 盟约各一张 62% 黑的薄卡，块头统一「2px 金线 + 9px 大写字距标签 + 右侧统计」；数字统一 13px/700 + `tabular-nums`、分母 … |
| [`adr/0096-live-width-320.md`](./adr/0096-live-width-320.md) | ADR-0096：实况窗宽度收到 320，盟约盘 26px、名字 8px | 实况窗（`hud`）固定宽度 **360 → 336 → 320**（同一天两轮：先 336，用户「再窄一点」后定 320）；`hud.rs::HUD_WIDTH` 是唯一来源，`tauri.conf.json` 与 `src/style.css` 的预览宽度一起改，`verify_hud` 从… |
| [`adr/0097-live-block-order-and-collapse.md`](./adr/0097-live-block-order-and-collapse.md) | ADR-0097：实况窗块顺序（首领第一、盟约第二）与逐块折叠 | 实况窗的块顺序改成 **本局首领 → 盟约 → 出现回合 → 本回合出怪 → 悬赏**（用户 2026-12-06：「把首领放第一个，盟约放第二个」）；**每块的块头本身就是一个折叠按钮**（右侧 ▾ / ▸），点一下收起该块内容，再点展开。 |
| [`adr/0098-live-drag-handle-on-first-card.md`](./adr/0098-live-drag-handle-on-first-card.md) | ADR-0098：实况窗的拖动柄就是首卡块头 | 删掉实况窗顶部那条 8px 透明拖动带（`.hud-drag`），改用**第一张卡的块头**当拖动柄（用户 2026-12-06：「直接用第一张卡的标题栏代替」）；首卡块头的折叠交给它右边那枚 `.st-fold` 按钮。 |
| [`adr/0099-tray-and-per-window-visibility.md`](./adr/0099-tray-and-per-window-visibility.md) | ADR-0099：托盘 + 两窗各自的显示 / 隐藏（实况窗按「意图 && 游戏前台」） | 加**托盘图标**；信息窗应用栏加两枚按钮 —— `hud`（实况窗显示 / 隐藏）与「最小化」（藏进托盘）；`Ctrl+Alt+H` 从此**只控制信息窗**；实况窗的可见性 = **用户意图 && 游戏在前台**（游戏不在前台自动隐藏，意图永远优先）。 |
| [`adr/0100-drag-without-activation.md`](./adr/0100-drag-without-activation.md) | ADR-0100：拖动不依赖窗口激活（自绘 `SetWindowPos`） | 两个窗口的拖动改成 **前端 `pointerdown` → Rust 跟手 `SetWindowPos`（`SWP_NOACTIVATE`）**，不再用 `data-tauri-drag-region` 那套 Win32 非客户区移动。 |
| [`adr/0101-enemy-stat-readout-off-screen.md`](./adr/0101-enemy-stat-readout-off-screen.md) | ADR-0101：敌人四维的内存读数不上屏 —— 只在异常时写一行 `app.log` | 出怪卡 / 首领卡上不再出现「预测值（实测 X）」那种括号，内存转储里也不再摊开这份读数；采样线程照旧跑、照旧写 `enemy-stats/*.jsonl`，前端只在读数**不成立**或**和图鉴 × 加成对不上**时往 `app.log` 写一行，同一 `(回合, 敌人, 哪几格)` 只写一次。 |
| [`adr/0102-bounty-card-align-enemy-card.md`](./adr/0102-bounty-card-align-enemy-card.md) | ADR-0102：悬赏卡与出怪卡是同一张卡 —— 同一套 `.st-*` 结构、两列网格 | 悬赏块的四种卡（本回合额外 / 已选 / 可选 / 非悬赏档）改用**出怪卡那张卡**：同一套 `.st-top / .st-face / .st-title / .st-name / .st-meta / .st-stats / .st-stat` 结构、同一档字号与配色、同一套圆角薄卡外壳，… |
| [`adr/0103-live-window-hp-abbreviation.md`](./adr/0103-live-window-hp-abbreviation.md) | ADR-0103：实况窗的生命值一律万位缩写（`2.32w`） | 实况窗（`hud`）里所有敌人卡上的生命值都用万位缩写：万位以上写 `2.32w`（位数按量级收：`2.32w` / `12.3w` / `650w`），万位以下写原值（`6532`）；**精确值一律缀在悬停末尾**（`… = 23328`）。攻击 / 防御 / 法抗走同一条规则，但它们的量级本… |
| [`adr/0104-live-detail-sheet-style.md`](./adr/0104-live-detail-sheet-style.md) | ADR-0104：实况窗的详情页与图鉴页同一套样式，只换底板 | 实况窗（`hud`）里点开的敌人详情，**样式与信息窗「敌人图鉴」那一页完全一致** —— 两块都是同一个 `EnemySheet`，页面里的小标题 / 级别页签 / 四维表 / 天赋技能 / 相关敌人一律沿用它的样式，不做任何 `:deep()` 覆盖；实况窗只额外做两件事：给遮罩里那张卡一块… |
| [`adr/0105-record-bonds-sort-and-active.md`](./adr/0105-record-bonds-sort-and-active.md) | ADR-0105：对局记录的盟约「激活的在前，两段内层数降序」，并把激活 / 未激活拉开档 | 对局记录每行的盟约标签**激活的始终排在未激活的前面**，两段内部再**按层数从高到低**排（层数没读到的排在有数的后面，同层同态再按 id 稳定）；同时把「激活 / 未激活」的差别从「差一档灰」改成整条压暗 —— 激活 = 正文白 + 强调色层数，未激活 = 整条 `opacity: 0.4`。 |
| [`adr/0106-record-table-columns-and-slots.md`](./adr/0106-record-table-columns-and-slots.md) | ADR-0106：回合表的列宽 / 列间距 / 居中、布阵里的「干员块 + 装备栏」 | 对局记录的回合表把宽度让给「盟约」那一列（四个数字列各收到 40 / 40 / 40 / 48、横向 padding 8 → 4），**除盟约列外一律居中**（表头与单元格挂同一套 `c-r` / `c-n` 类），不再用 `th:last-child` 单独补；布阵改成**一名干员一块**：头… |
| [`adr/0107-record-lineup-field-vs-bench.md`](./adr/0107-record-lineup-field-vs-bench.md) | ADR-0107：对局记录的「布阵」按站位分上阵 / 备战区 | 每枚棋子记 `RecChess.pos`（`ChessPositionInfo.position` **原值**，读到就记、不过滤）+ |
| [`adr/0108-history-reveal-and-back.md`](./adr/0108-history-reveal-and-back.md) | ADR-0108：对局历史去掉单份「定位」，详情直接回列表 | 历史列表每行的「定位」与详情头的「定位」一起删掉 —— 单份文件的资源管理器定位下线， |
| [`adr/0109-history-navigation-and-list-redesign.md`](./adr/0109-history-navigation-and-list-redesign.md) | ADR-0109：对局历史的导航收成两级返回，列表与详情头重做信息层级 | 记录页删掉「本局 / 历史」分段 —— 进历史只走本局卡片底部的「查看历史记录 ›」， |
| [`adr/0110-history-seed-and-boss-glyph.md`](./adr/0110-history-seed-and-boss-glyph.md) | ADR-0110：历史 UI 去掉种子、首领徽记按包围盒裁切、隐藏首领不再写「隐秘」 | 对局历史（列表与详情头）**不再显示种子**；首领 / 隐藏首领不再直接用客户端整张贴图， |
| [`adr/0111-history-row-minimal.md`](./adr/0111-history-row-minimal.md) | ADR-0111：历史条目只留「时间 / 我的策略 / 首领 / 特训」，删除挪到右上角 | 对局历史列表每一行只保留四样 —— **时间、我的策略、首领（含隐藏首领）、特训类型**。 |
| [`adr/0112-history-list-no-nested-scroll.md`](./adr/0112-history-list-no-nested-scroll.md) | ADR-0112：历史列表撤掉内层滚动，滚动只走信息窗 `.ia-body` | `.hist-list` 不再设 `max-height` / `overflow-y`，也不再自绘 6px 滚动条；历史列表 |
| [`adr/0113-history-detail-battlefield-thumb.md`](./adr/0113-history-detail-battlefield-thumb.md) | ADR-0113：历史详情头的战场用底图缩略图表示，放在首领 / 特训右侧 | 对局历史详情头里的「战场 #NN」文字改成一枚**战场底图缩略图**（常规场地， |
| [`adr/0114-history-strategy-icon-and-rows.md`](./adr/0114-history-strategy-icon-and-rows.md) | ADR-0114：历史条目的策略改成图标，首领与特训各占一行 | 历史列表里「我的策略 XX」这行文字删掉，改成该策略的**客户端卡面图标** |
| [`adr/0115-diy-chess-real-operator.md`](./adr/0115-diy-chess-real-operator.md) | ADR-0115：自选（DIY）棋子按抓包 squad 落到真实干员 | 抓包 `300` 每人那份 squad 里，`chessId` 后面紧跟的就是 `charId` —— 解 `300` 时把 |
| [`adr/0116-boss-round-operator-damage.md`](./adr/0116-boss-round-operator-damage.md) | ADR-0116：14 / 15 首领回合的「对领袖输出」（榜单前三 + 每位玩家总伤害） | 两个首领回合（R14 最终攻势 / R15 隐秘核心）里，HUD 读游戏自己那份 |
| [`adr/0117-lineup-from-battle-phase.md`](./adr/0117-lineup-from-battle-phase.md) | ADR-0117：一回合的布阵以「进入战斗后的那一拍」为准 | 对局记录里每回合的布阵（上阵 / 备战区）在**第一次读到可信站位的战斗拍** |
| [`adr/0118-status-missing-rescan-and-poll-heartbeat.md`](./adr/0118-status-missing-rescan-and-poll-heartbeat.md) | ADR-0118：服务端状态对象缺失时按心跳重扫，poll 有心跳与 panic 兜底 | 只要服务端状态对象（`AutoChessBattleSceneStatus`）没扫到、而游戏心跳还在，就**周期性重扫** |
| [`adr/0119-data-center-lookup-fallback.md`](./adr/0119-data-center-lookup-fallback.md) | ADR-0119：`AutoChessDataCenter` 找不回来时按类名兜底 | 扫描里的 `AutoChessDataCenter` 判定从「唯一锚点 `mode_*` 串 + 固定偏移 `+0x50`」改成三级：① 锚点多偏移（0x50 / 0x48 / 0x58 / 0x60 / 0x40 / 0x68）；② 上一轮那份还在就沿用；③ 都不行就**按对象头（类名）在堆里… |
| [`adr/0120-overlay-four-point-calibration.md`](./adr/0120-overlay-four-point-calibration.md) | ADR-0120：覆盖层「四点标定」——机位单应由用户在现场重解 | 在游戏画面覆盖层上加一个**标定模式**：用户在游戏画面上依次点棋盘四个角，前端把「底图四角 → 用户点的四个位置」解成新的**机位单应**（底图像素 → 归一化客户区），按相位写进 `config.act3OverlayHomographyByPhase`，覆盖层的 `overlayHomog… |
| [`adr/0121-boss-detail-link-and-garrison-block.md`](./adr/0121-boss-detail-link-and-garrison-block.md) | ADR-0121：历史记录里的首领标签可点进详情，详情页单开「卫戍数据」区 | ① 对局记录顶部的 R14 / R15 段头**保持原样**（`R14 · 领袖总生命 2496w`，那个数是面板百分比的分母）；② **历史记录详情的第一块**（时间 / 结果 / 本局首领 / 隐藏首领那一行）里两枚首领标签改成**按钮**，点它打开这只首领的敌人详情；③ 标签里的图从 `B… |
| [`adr/0122-enemy-list-boss-grouping.md`](./adr/0122-enemy-list-boss-grouping.md) | ADR-0122：敌人页列表保留首领分组（最终领袖 / 隐秘核心） | 「敌人」页的列表视图按**分组标题**渲染：`infoEnemyType === "BOSS"` 时分成「最终领袖」与「隐秘核心 · 最终领袖」两段（组内仍按图鉴号排），其它类型只有一个无标题段。 |
| [`adr/0123-char-output-self-status-and-field-only.md`](./adr/0123-char-output-self-status-and-field-only.md) | ADR-0123：输出统计只认「自己那一条」战斗状态，`×N` 只数场上 | `BattleStats.charAdvancedStats` 不再取 `m_selfBattleStatusInfo` 里的**第一条**，改为按 |
| [`adr/0124-overlay-shot-instead-of-calibration.md`](./adr/0124-overlay-shot-instead-of-calibration.md) | ADR-0124：机位几何改为「截图采集 + 离线反解」，删除四点标定 / 微调 | 删掉覆盖层上的**四点标定**与**微调**（ADR-0120 §1–§10 作废），改成**截图**： |
| [`adr/0125-camera-probe-freshness-and-reacquire.md`](./adr/0125-camera-probe-freshness-and-reacquire.md) | ADR-0125：相机读数带「年龄」，丢地址先从插件恢复（不再全量重扫） | 相机探针的四处改动 —— |
| [`adr/0126-phase-homography-is-stage-independent.md`](./adr/0126-phase-homography-is-stage-independent.md) | ADR-0126：机位单应与场地无关，场地差异全在「底图四角」 | `ACT3_OVERLAY_HOMOGRAPHY_BY_PHASE` 那三份**不按场地复制** —— 相机三档的姿态在 |
| [`adr/0127-spectate-output-tradeoff.md`](./adr/0127-spectate-output-tradeoff.md) | ADR-0127：看队友视角时的输出取舍 —— 先诊断「我们那条还在不在」 | `view != self` 时仍然**停读**输出表（沿用同一回合上一份自己的数，ADR-0123 §3.7）。 |
| [`adr/0128-spectate-rows-are-not-joint-defense.md`](./adr/0128-spectate-rows-are-not-joint-defense.md) | ADR-0128：切视角后「多出几行联防」不是联防，是观战那场的残条 | 输出卡按**回合基线**过滤行 —— 回合第一份快照里的干员是这一场正常参战的集合， |
| [`adr/0129-help-battle-hides-output-card.md`](./adr/0129-help-battle-hides-output-card.md) | ADR-0129：联防阶段不画输出卡；顺带把 `CharAdvancedStats` 弄全 | `state == 5`（`AutoChessGameStateType.HELP_BATTLE`，即**联防阶段**）时，实况窗的 |
| [`adr/0130-kills-from-enemy-stats.md`](./adr/0130-kills-from-enemy-stats.md) | ADR-0130：击杀数改读 `BattleStats.enemyStats`，不用 `killedEnemiesCnt` | 本回合击杀数从 `BattleStats.enemyStats`（`ListCounterPool<EnemyStatKey>`）里算 —— |
| [`adr/0131-schedule-trace-per-round.md`](./adr/0131-schedule-trace-per-round.md) | ADR-0131：每回合把排期原样写一行，才能对着游戏查出怪读错 | 换回合时写一行 `[schedule] R<n> seed=… n=… \| enemy_x×3:t2 …`，把这回合**排期表里 |
| [`adr/0132-fresh-complete-schedule-wins.md`](./adr/0132-fresh-complete-schedule-wins.md) | ADR-0132：整份排期优先 —— 15 回合齐全且根对象认出来时，整份顶掉累计 | `merge_round_snapshot` 增加一条「整份优先」：这一拍扫到的排期**15 个回合齐全** |
| [`adr/0133-no-status-rescan-full-ladder.md`](./adr/0133-no-status-rescan-full-ladder.md) | ADR-0133：服务端状态扫不到时，每 5 次重扫强制一次全量（并留一行 `[nostatus]`） | 「服务端状态对象（`AutoChessBattleSceneStatus`）一直没扫到」这条重扫单独计数， |
| [`adr/0134-publish-while-rescanning.md`](./adr/0134-publish-while-rescanning.md) | ADR-0134：重扫等待期照常推一拍 —— 表读不出来不等于状态读不出来 | 「扫描这一趟没扫到、本局对象刚重建」那段 1 s 等待里，**用现有缓存跑一次 `poll`**。 |
| [`adr/0135-charadv-inline-list-items.md`](./adr/0135-charadv-inline-list-items.md) | ADR-0135：`charAdvancedStats` 的三个 List 之前读错了 —— 少解一次 `_items` 指针 | `[charadv]` 探针里读 `outputElementDamageTotal@0x28` / `outputEpBreakCnt@0x30` / |
| [`adr/0136-damage-split-in-hover-and-record.md`](./adr/0136-damage-split-in-hover-and-record.md) | ADR-0136：伤害类型分桶只进悬停，同时落进对局记录 | `charAdvancedStats.outputDamageByTypeTotal@0x38` 的六格（`NONE / PHYSICAL / |
| [`adr/0137-single-pass-heap-scan.md`](./adr/0137-single-pass-heap-scan.md) | ADR-0137：一次扫堆只读一遍 —— 三类候选合并、字符串集合收全、全量扫改时间闸 | 扫堆从「同一段内存读 3~12 遍」改成**读一遍**：把「命中字符串的槽 / 战场状态对象 / |
| [`adr/0138-zero-bonds-rescan-must-switch-object.md`](./adr/0138-zero-bonds-rescan-must-switch-object.md) | ADR-0138：「盟约层数整张全 0」的重扫必须换一份状态对象 | 当「层数整张全 0」那条兜底触发重扫时，**这一趟跳过提示档、直接全量**，并把刚被否掉的 |
| [`adr/0139-phase-by-camera-position-type.md`](./adr/0139-phase-by-camera-position-type.md) | ADR-0139：相位按相机档位枚举（`PositionType`）判定，没有单应的视角不画 | 覆盖层的三档相位（准备·商店关 / 准备·商店开 / 作战）改由**相机档位枚举**判定 —— |
| [`adr/0140-live-window-text-and-layout.md`](./adr/0140-live-window-text-and-layout.md) | ADR-0140：实况窗四处文案 / 版式收口（待选、白色特训名、首领两列时四维 2×2、悬停不写治疗） | ① 悬赏块「选卡」那一行改写「待选」（不再写「还没选」），`N 号` 后面改用冒号；② 出现回合那一排 |
| [`adr/0141-chess-filters-inside-filter-bar.md`](./adr/0141-chess-filters-inside-filter-bar.md) | ADR-0141：棋子图鉴的筛选 chips 并进筛选条（第二行），条目区从条下面才开始 | 棋子图鉴「等阶 / 核心 / 附加」展开的那组 chips 从**筛选条外面**挪进 `.ia-filters` |
| [`adr/0142-appbar-icon-buttons-and-settings-page.md`](./adr/0142-appbar-icon-buttons-and-settings-page.md) | ADR-0142：应用栏右端三枚窗口控制（设置 / 最小化 / 退出）合成一组；设置是信息窗里的一张浮窗 | 信息窗应用栏右端放**一整组**窗口控制 —— **设置 → 最小化 → 退出**，只有图标、 |
| [`adr/0143-live-cards-width-visibility-fold.md`](./adr/0143-live-cards-width-visibility-fold.md) | ADR-0143：设置页第一组「实况窗卡片」—— 宽度、每张卡片的显示 / 默认折叠 | 设置浮窗里第一组是**实况窗卡片**：① 卡片宽度滑杆（260~480，缺省 320，落 |
| [`adr/0144-hotkeys-and-version-footer.md`](./adr/0144-hotkeys-and-version-footer.md) | ADR-0144：设置页第二组「热键」可重绑 + 设置页脚写版本信息 | 设置浮窗第二组是**热键** —— 「显示 / 隐藏」与「截图」两条全局热键都能重绑（点一下键帽， |
| [`adr/0145-record-output-own-operators-only.md`](./adr/0145-record-output-own-operators-only.md) | ADR-0145：记录页首领回合的输出只留自己的干员 | 对局记录里 R14 / R15 的「我方干员输出」只画**自己布阵里**的干员。 |
| [`adr/0146-max-single-hit-in-hover.md`](./adr/0146-max-single-hit-in-hover.md) | ADR-0146：输出行悬停加「单次最高」 | `CharAdvancedStats.outputDamageRange@0x10` 读成「单次最高」，只进**悬停** —— |
| [`adr/0147-boss-board-per-battle.md`](./adr/0147-boss-board-per-battle.md) | ADR-0147：首领榜单按「这场战斗」记账，换战斗整份顶掉 | `Records.bossDamage`（记录页 R14 / R15 的「榜单前三」）改成按**战斗**存 —— 用 |
| [`adr/0148-status-candidates-chain-first.md`](./adr/0148-status-candidates-chain-first.md) | ADR-0148：状态候选里「和链上阶段头对得上」的那批单独收、不设上限 | `probes_in` 多收一列 `status_chain` —— 形状像状态对象**并且** `state` / `round` / |
| [`adr/0149-status-candidates-by-class-ptr.md`](./adr/0149-status-candidates-by-class-ptr.md) | ADR-0149：状态候选里「类指针就是本进程状态类」的那批单独收、不设上限 | `probes_in` 多收一列 `status_exact` —— 首字等于**本进程认到的** |
| [`adr/0150-want-status-escalates-to-full.md`](./adr/0150-want-status-escalates-to-full.md) | ADR-0150：重扫原因是「没扫到服务端状态」时，提示档不算命中 | `scan()` 多一个 `want_status`。重扫原因含「没扫到服务端状态」时，提示区段 / |
| [`adr/0151-il2cpp-methods-rva.md`](./adr/0151-il2cpp-methods-rva.md) | ADR-0151：dumper 补方法表（方法 RVA），给「生命周期」这类问题一条静态反汇编的路 | `scripts/il2cpp_dump.py` 增加 `--methods`：从 `global-metadata.dat` 的 methods / |
| [`adr/0152-status-protocol-anchor.md`](./adr/0152-status-protocol-anchor.md) | ADR-0152：状态对象改走协议锚点（`ChangeStatusDn.sceneStatus`），类指针跨 HUD 重启缓存 | 状态对象不再只靠「形状 + 类指针」在 4~5 GB 堆里找。引导时一次认三个类 |
| [`adr/0153-summon-enemy-name-by-identifier.md`](./adr/0153-summon-enemy-name-by-identifier.md) | ADR-0153：漏怪里的召唤物按「实例号高 16 位 = 标识符」补名字 | 漏怪流水里 `enemyId` 为空的召唤物条目，按 `enemyInstId >> 16` 取下 16 位的 |
| [`adr/0154-history-detail-bans-and-round-spawn.md`](./adr/0154-history-detail-bans-and-round-spawn.md) | ADR-0154：历史记录三处 —— 输出补圆角、详情头列本局盟约、每回合出怪配置落盘并显示 | ① 对局记录里首领回合那段输出（`.rec-boss` / `.rec-bd-item` / `.rec-bd-face`）补上圆角， |
| [`adr/0155-record-bounty-section-removed.md`](./adr/0155-record-bounty-section-removed.md) | ADR-0155：记录页删掉「悬赏」归属段，「选卡」改名「机变选择」 | 对局记录里每位玩家的「悬赏」段（因悬赏额外加来的怪）整段下线；紧挨着的 |
| [`adr/0156-leak-dedupe-by-inst.md`](./adr/0156-leak-dedupe-by-inst.md) | ADR-0156：漏怪去重只看「归属 + 实例号」，不看 `isToken` | `RecBook` 的漏怪去重身份改成 `(归属, enemyInstId)`（实例号 > 0 时）；`isToken` 与 |
| [`adr/0157-merge-self-and-help-leaks.md`](./adr/0157-merge-self-and-help-leaks.md) | ADR-0157：自战漏与漏怪合并成一段，每位玩家统一「漏怪回合数 · 漏 N」 | 对局记录里不再分「自战漏」「漏怪」两段，合成一段「漏怪」；每位玩家的卡片 |
| [`adr/0158-leak-bounty-tag.md`](./adr/0158-leak-bounty-tag.md) | ADR-0158：漏怪行把悬赏额外怪标成「悬赏」，不再标「召唤」 | 对局记录的漏怪行如果对得上 `Records.bounties`（同回合、同玩家、同敌人 id）， |
| [`adr/0159-round-battle-duration.md`](./adr/0159-round-battle-duration.md) | ADR-0159：每回合的实际战斗时长由 HUD 自己记（`RecRound.battleSecs`） | poll 每拍看 `(round, state)`，进入 `4 作战 / 5 联防 / 6 首领战` 记开始、离开或换回合 |
| [`adr/0160-battle-clock-dps.md`](./adr/0160-battle-clock-dps.md) | ADR-0160：战斗时长改读游戏自己的钟（`m_realPlayTime`），并按它算 DPS | 每回合的战斗时长不再用 HUD 的 0.5 s 采样累加，改成读 |
| [`adr/0161-boss-damage-dps-toggle.md`](./adr/0161-boss-damage-dps-toggle.md) | ADR-0161：首领回合的输出区改成「总伤害 / DPS」两个视图切换 | 对局记录顶部的首领回合区（R14 / R15）加一个两档切换 —— **总伤害** / **DPS**； |
| [`adr/0162-battle-clock-segments.md`](./adr/0162-battle-clock-segments.md) | ADR-0162：战斗时长按 `BattleController` 实例分段，不取全局最大 | `RecRound.battleSecs` 的取数从「所有拍取最大」改成「按 `BattleController` 地址分段： |
| [`adr/0163-dps-game-clock.md`](./adr/0163-dps-game-clock.md) | ADR-0163：DPS 与战斗时长改用游戏内钟（`s_fixedPlayTime`） | 每回合另记一份**游戏内时长** `RecRound.gameSecs`，来源是 `BattleController` 的静态字段 |
| [`adr/0164-trophy-from-season-delta.md`](./adr/0164-trophy-from-season-delta.md) | ADR-0164：本局奖杯 = 赛季总奖杯的结算前后差值 | 另起一条独立的只读探针，每秒读一次 |
| [`adr/0165-trophy-icon-display.md`](./adr/0165-trophy-icon-display.md) | ADR-0165：奖杯显示成图标 + 数字，历史条目也带奖杯 | 奖杯不再写「奖杯 +N」，改成**一枚奖杯图标 + 数字**（`TrophyBadge.vue`）， |
| [`adr/0166-boss-header-seconds.md`](./adr/0166-boss-header-seconds.md) | ADR-0166：历史首领段头显示总秒数，总伤害 / DPS 切换并入段头 | 对局记录顶部的首领回合段头（R14 / R15）把「· 战斗 2:09」改成 |
| [`adr/0167-bond-effect-hover.md`](./adr/0167-bond-effect-hover.md) | ADR-0167：盟约图标悬停写「具体效果」—— 带数值的 `effectDesc`，把「受层数影响」换成每层多少 | 三处画盟约图标的地方（实况窗「盟约」块、信息窗历史详情头的盟约盘、 |
| [`adr/0168-live-bonds-banned-switch.md`](./adr/0168-live-bonds-banned-switch.md) | ADR-0168：实况窗盟约卡的块头加「可用 / 禁用」两档 | 实况窗「盟约」卡的块头右端放一段 **可用 / 禁用** 两档切换（每档带本局条数）。 |
| [`adr/0169-enemy-cards-two-columns.md`](./adr/0169-enemy-cards-two-columns.md) | ADR-0169：本回合出怪卡一律两列 —— 特训 / 首领不再占整行 | 实况窗「本回合出怪」的卡片**不分大小**：一律两列、一张卡同尺寸，四维统一 2×2。 |
| [`adr/0170-enemy-card-attack-style.md`](./adr/0170-enemy-card-attack-style.md) | ADR-0170：出怪卡的「战力」换成「攻击性」—— 远程带攻击半径 | 实况窗「本回合出怪」卡片第二行的 `战力 N` 删掉，换成这只怪的**攻击性**： |
| [`adr/0171-network-tap-back-to-rust.md`](./adr/0171-network-tap-back-to-rust.md) | ADR-0171：网络旁路改走进程内的 Rust raw socket —— 根因是防火墙的「按程序入站放行」 | HUD 的网络采集从 Python 子进程（`net_capture.py`）换到进程内的 Rust raw socket（`netsniff.rs` 里那套线程）；**落地时必须同时做两件事**：给 HUD 自己的 exe 加一条 Windows 防火墙入站放行规则，并在自检里加「上行 > 0… |
| [`adr/0172-chess-bonus-from-player-box.md`](./adr/0172-chess-bonus-from-player-box.md) | ADR-0172：棋子默认档位按玩家 box 初始化（设置页按钮） | 设置浮窗新增一组「棋子默认档位」，按钮「初始化」调用新命令 `player_chess_tiers`，只读 `PlayerData.m_charIdInstMap@0x30`，按 `evolvePhase*1000 + level` 落到四行表的 0..3 档；前端用这份结果写满 `config… |
| [`adr/0173-trophy-patch-after-settle.md`](./adr/0173-trophy-patch-after-settle.md) | ADR-0173：结算后才写回的奖杯，由奖杯探针补进已落盘的那一局 | `Records.trophy` 不再靠 `poll` 在结算阶段拍第二张快照算差值（ADR-0164 那条路 |
| [`adr/0174-settle-result-from-settle-data.md`](./adr/0174-settle-result-from-settle-data.md) | ADR-0174：把「这一局怎么结束的」记进对局记录 | 结算那一拍读 `settleState` + `bossSettleRecords[]`（客户端 `SettleData`，服务端 |
| [`adr/0175-bounty-card-attack-style.md`](./adr/0175-bounty-card-attack-style.md) | ADR-0175：悬赏卡的「本回合额外」小字换成攻击性 | 实况窗「悬赏」块里 ①「本回合额外怪」那几张卡，第二行小字不再写固定的 |
| [`adr/0176-output-card-single-toggle.md`](./adr/0176-output-card-single-toggle.md) | ADR-0176：榜单前三并进「输出」卡，两截共用一个 总伤害 / DPS 切换 | 实况窗原来的两张卡 ——「对领袖输出」（榜单前三）和「输出」（我方每名干员）—— |
| [`adr/0177-records-history-only.md`](./adr/0177-records-history-only.md) | ADR-0177：对局记录页只留历史，删掉「本局」视图 | 记录页（信息窗「历史记录」）**只留历史**：进来就是 `matches\` 的列表，点一行进详情， |
| [`adr/0178-empty-hudrun-not-persisted.md`](./adr/0178-empty-hudrun-not-persisted.md) | ADR-0178：两份窗口不许拿「空 HudRun」互相清场 | `HudRun`（本局首领 / 禁约 / 战场 / 3 类）只有带**本局身份**的那一份才允许落盘。 |
| [`adr/0179-output-toggle-in-header.md`](./adr/0179-output-toggle-in-header.md) | ADR-0179：输出卡的两档切换挪进块头，游戏时长不上屏 | 实况窗「输出」卡里那组 `总伤害 / DPS` 从**正文第一行**挪到**块头右端**（和盟约卡 |
| [`adr/0180-settle-text-and-position.md`](./adr/0180-settle-text-and-position.md) | ADR-0180：结算结论改成「回合 N 通过 / 失败」，详情里放到奖杯左边 | 历史列表与详情里的结算结论，不再写「R14 通过 / R15 通关」这种两段式， |
| [`adr/0181-detail-head-no-end-clock.md`](./adr/0181-detail-head-no-end-clock.md) | ADR-0181：详情头不再写结束时刻 | 历史详情头第一行只留**开始时刻**，`– 22:26` 那半截（`rdh-end`）删掉； |
| [`adr/0182-elevation-required-at-launch.md`](./adr/0182-elevation-required-at-launch.md) | ADR-0182：提权改成「启动即要管理员」—— 双击弹 UAC，拿不到就退出 | exe 的应用清单里直接写 `requireAdministrator`，并由 `build.rs` **显式接上**（此前那份 |
| [`adr/0183-runtime-build-gate.md`](./adr/0183-runtime-build-gate.md) | ADR-0183：运行时版本闸 —— 客户端不是那一版就不读内存 | 把 `scripts/il2cpp_contract.json` 里的构建指纹编进 exe；每次开扫前比对一次本机客户端的 |
| [`adr/0184-log-rotation-and-diagnostics.md`](./adr/0184-log-rotation-and-diagnostics.md) | ADR-0184：日志按 8 MB 轮转，自检面板加「导出诊断 / 打开数据目录」 | `app.log` 超过 8 MB 就滚成 `app.log.1` → `app.log.2`（最多三份、约 24 MB）； |
| [`adr/0185-frontend-error-fallback.md`](./adr/0185-frontend-error-fallback.md) | ADR-0185：前端错误兜底 —— 三条错误线进 `app.log`，白窗至少亮一句状态 | Vue 的 `errorHandler`、`unhandledrejection`、`window.onerror` 三条线统一写 |
| [`adr/0186-webview2-runtime-gate.md`](./adr/0186-webview2-runtime-gate.md) | ADR-0186：启动前检查 WebView2 运行时 —— 缺了就一句话再退出 | 安装器保持 `downloadBootstrapper`（缺运行时自动补，包体不变）；`main.rs` 在提权闸之后 |
| [`adr/0187-season-gate.md`](./adr/0187-season-gate.md) | ADR-0187：赛季闸 —— 数据包与这一局不同季时，只写 id 不写名字 | 把数据包对应的赛季 id（`build.actId`）编进 exe；**每看到一局的对局帧**就用 `stageId` |
| [`adr/0188-data-package-lock.md`](./adr/0188-data-package-lock.md) | ADR-0188：数据包整包锁定 —— `manifest.json` 只覆盖一半，换包要显式 re-pin | 给 `public/` 再记一份**整目录**的 hash 表（`scripts/data-package.lock.json`，进 git）。 |
| [`adr/0189-release-smoke-and-ci.md`](./adr/0189-release-smoke-and-ci.md) | ADR-0189：发版冒烟打在发行 exe 上；CI 只跑不需要游戏的那一半 | 把 WebView2 远程调试口从「只在 debug 构建里编译」改成「**默认关，设了 |
| [`adr/0190-license-and-asset-notice.md`](./adr/0190-license-and-asset-notice.md) | ADR-0190：许可只覆盖代码，素材走独立声明 | 仓根放两份文件 —— [`LICENSE`](../LICENSE)（标准 MIT，覆盖代码与文档）与 |
| [`adr/0191-player-facing-docs.md`](./adr/0191-player-facing-docs.md) | ADR-0191：面向玩家的发布物料 —— 四篇文档 + 更新日志 + issue 模板 | 玩家侧物料放在 `docs/player/`（下载安装 / 首次运行与权限 / 常见问题 / 反馈）+ |
| [`adr/0192-settle-titles.md`](./adr/0192-settle-titles.md) | ADR-0192：结算称号 —— 结算名片读 `titleList`，历史详情输出区下方单独一段 | 结算落盘后起一条独立探针，读 `AutoChessSettleGameTeamViewModel.playerCardList` |
| [`adr/0193-ended-idle-min-scene-age.md`](./adr/0193-ended-idle-min-scene-age.md) | ADR-0193：「这一局结束了」的空闲时长取「上次对局包」与「`scene.json` 年龄」的较小者 | 结束判定（`maybe_mark_ended`）不再只看「上次在**对局端口**上看到包距今多久」—— |
| [`adr/0194-overlay-dual-arena-and-gaps.md`](./adr/0194-overlay-dual-arena-and-gaps.md) | ADR-0194：解析投影按「同组四个锚点」试场地根；拿不到输入必写日志；机位表发行版也读 | 覆盖层的解析投影（ADR-0199）在算「场地位姿」时，**候选场地根从 `m_option` 表现算**—— |
| [`adr/0195-bounty-picking-hides-round-spawn.md`](./adr/0195-bounty-picking-hides-round-spawn.md) | ADR-0195：悬赏选卡屏里不画「本回合出怪」 | 悬赏选择回合（本季终极 R3 / R9 / R11）的 `2 特训备战` / `103 特训备战重开` |
| [`adr/0196-no-code-signing.md`](./adr/0196-no-code-signing.md) | ADR-0196：不做代码签名 —— 用发布页 + SHA-256 校验和替代 | **不申请也不购买代码签名证书**。发行件的信任改为三件可验证的事： |
| [`adr/0197-camera-option-table-probe.md`](./adr/0197-camera-option-table-probe.md) | ADR-0197：相机探针补「每档机位表」，先落一份 debug 取数 | debug 构建的相机探针在**换档 settle 那一拍**额外 dump 四个东西 —— |
| [`adr/0198-route-shadow-projection.md`](./adr/0198-route-shadow-projection.md) | ADR-0198：覆盖层加「影子模式」——解析投影与标定并行，只记日志不切换 | 路线覆盖层在**照常按现有标定画线**的同时，用调试命令拿到 |
| [`adr/0199-overlay-analytic-projection-only.md`](./adr/0199-overlay-analytic-projection-only.md) | ADR-0199：覆盖层改「相机解析投影」唯一路径，删掉相位单应 | 游戏画面路线覆盖层不再走「格 → 底图四角 → 相位单应」， |
| [`adr/0200-adr-renumbering-policy.md`](./adr/0200-adr-renumbering-policy.md) | ADR-0200：ADR 撞号的整理规则与本次映射 | 撞号时把**后加的那篇**改成下一个空号，正文与章节号**不动**，篇首加一行「编号说明」 |
| [`adr/0201-release-pipeline.md`](./adr/0201-release-pipeline.md) | ADR-0201：发版流水线 —— 分仓 + 数据包作发布资产 + CI 构建与来源证明 | 仓拆成「公开程序仓 + 私有取证仓」，公开仓从**新历史**开始；发行包不再由本机构建， |
| [`adr/0202-build-fingerprint.md`](./adr/0202-build-fingerprint.md) | ADR-0202：构建指纹 —— exe 自报「我是哪个 commit 编的」 | `src-tauri/build.rs` 把构建 commit 与构建日期编进二进制（`SPH_BUILD_COMMIT` / `SPH_BUILD_TIME` |


## guides —— 操作手册

| 文档 | 标题 | 一句话 |
|---|---|---|
| [`guides/地图实际截图与标定.md`](./guides/地图实际截图与标定.md) | 实机战场底图与标定（HUD） | HUD 的详情卡把飞行路线叠在 **910×512 的实机战场图**上。底图取自 PRTS 战场一览（客户端只有地块材质、没有整张战场图），网格 → 底图靠**一张场地一组四角**的标定。四角有两份来源：代码里的 `src/stageCalibrations.ts`（旧仓搬来的 10 组手动标定… |
| [`guides/发版流水线.md`](./guides/发版流水线.md) | 发版流水线（数据包作资产 + CI 构建 + 来源证明） | 发行包不再由本机构建，改由 GitHub Actions 在 tag 上构建——数据包（1,508 个文件 / 76.4 MB） |
| [`guides/美术资源提取.md`](./guides/美术资源提取.md) | 美术资源提取（从本机客户端，可复现） | 从本机《明日方舟》PC 客户端的 AssetBundle 提取敌人头像 / 技能图标 / 干员头像 / 立绘 / Spine，用 [Ark-Unpacker](https://github.com/isHarryh/Ark-Unpacker)（固定提交）解包，产物落在 `assets/art/`… |
| [`guides/数据包复现.md`](./guides/数据包复现.md) | 数据包复现与校验（`public/`） | 数据包不入库（1509 个文件 / 76.4 MB），重建靠上游 `arknights_actool` 的管线； |
| [`guides/卫戍协议新手攻略视频_素材清单.md`](./guides/卫戍协议新手攻略视频_素材清单.md) | 卫戍协议新手攻略视频 · 项目素材清单 | 把仓库现有的调研、数据、美术与可跑界面按「一支面向新手的攻略视频」重新归类：规则底稿、数值图表、视觉素材、演示工具都够用，**缺的是面向玩家的话术与当前赛季的实机画面**。数据口径为 `act3autochess` V3_1_1「规程」（Client 2.8.01 / Data 26-11-27… |
| [`guides/卫戍协议HUD结构总览.md`](./guides/卫戍协议HUD结构总览.md) | 卫戍协议 HUD：界面逻辑 / 中间产物 / 依赖关系 | HUD = **实况窗** `hud`（游戏状态 / 盟约 / 悬赏，固定 320 宽、高度跟内容、**整窗透明、一直收鼠标**，ADR-0094）+ **信息窗** `hud-info`（敌人图鉴 / 棋子图鉴 / 对局记录 / 内存转储，普通置顶窗、可自由缩放）+ 游戏画面上的路线覆盖层 `… |
| [`guides/卫戍协议HUD实机体检清单.md`](./guides/卫戍协议HUD实机体检清单.md) | 卫戍 HUD 实机体检清单 | 一次对局把「代码写完但还没在真机上见过」的几件事一起验掉：排期、装备归属、道具图标、自战、3 类特训、结算落盘、窗口与热键。工具是临时诊断命令 `dump_live_check` 加脚本 `dev_live_check.mjs`（走 WebView2 CDP）；每段都拿屏幕上的实机画面对，不靠代… |
| [`guides/游戏版本更新清单.md`](./guides/游戏版本更新清单.md) | 游戏版本更新清单（两个仓） | 明日方舟每次大版本更新，需要跟着动的只有 7 类东西 —— 上游数据镜像、数据管线产物、 |

## player —— 面向玩家

| 文档 | 标题 | 一句话 |
|---|---|---|
| [`player/01-下载与安装.md`](./player/01-下载与安装.md) | 下载与安装 | 两种形态 —— **安装器**（62 MB，装到 `C:\Program Files\StrongholdProtocolHud`，自带卸载） |
| [`player/02-首次运行与权限.md`](./player/02-首次运行与权限.md) | 首次运行与权限 | 双击 → 允许 UAC → 出现「图鉴与记录」窗与托盘图标；实况窗只在「游戏开着且在前台」时 |
| [`player/03-常见问题.md`](./player/03-常见问题.md) | 常见问题 | 绝大多数「没数据 / 看不到 / 对不上」都能在标题栏的「ⓘ 自检」里找到原因 —— |
| [`player/04-反馈与问题报告.md`](./player/04-反馈与问题报告.md) | 反馈与问题报告 | 一个「能用 / 不能用」的判断，靠的是**自检截图 + 诊断包 + 游戏版本**三样东西。 |


## 来源与边界

- HUD 的文档从旧仓 `arknights_actool` 迁入并按本仓口径重写；面板与数据管线的文档仍留在旧仓 `docs/`。
- 代码注释里的 `docs/adr/00xx §N` 引用指的就是本目录的文件，章节编号与旧仓一致、未重排。
- 大体积取证资产（`dump.cs`、美术素材、第三方 clone）不入库，见旧仓 `docs/research/本地取证资产索引.md`。
