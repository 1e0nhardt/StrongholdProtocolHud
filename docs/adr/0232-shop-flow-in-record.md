# ADR-0232：对局记录里的商店流水（每次刷新的全部货物 + 本机买入 / 卖出）

> **决定**：对局记录新增 `records.shopRefreshes` / `shopBuys` / `shopSells` 三段，只记本机玩家：商店每变一版就记一整版 `store.goods`（槽位 / 棋子 / 价格 / 冻结）与 `refreshSeq`，每次成功买入（槽位 / 棋子 / 价格），每次卖出干员（实例 / 棋子 / 卖出价）。主来源是网络旁路：`306 PreparationStatusDn`、`354 AutoChessScenePreparationStatusResp`、`302 ChangeStatusDn` 的整帧扫描、`317 ShopBuyChessUp`、`325 DestroyChessUp`；另外每拍只读服务端 `PreparationStatus.store / charChess`，给开局首屏 / 回合初 / 刷新回包前的空窗兜底（同 `(round, seq)` 仍以网络为准）。不增加任何游戏写操作。

## 1. 为什么

用户 2026-12-20 要「每回合、每次刷新，商店中出现的所有牌的信息」和「我的所有购买和卖出的卡牌信息」。
商店货物由服务器下发（客户端没有卡池），内存里的 `ShopData` 只有最后一拍；0.5 s 轮询会漏掉两次刷新之间的那一版，
而买完以后货物表还会变短、卖掉的干员会从布阵里消失。要按次留下「当时在卖什么」，主来源只能是网络旁路的逐帧状态；
内存只用来补网络还没到的首版（下面 2.1 的兜底），不拿它覆盖网络已经给过的同版本。

## 2. 口径

### 2.1 一版商店 = 一个新的 `(round, refreshSeq)`

- 来源是 `306 PreparationStatusDn` 的 `store`（`354` 的回包也带同一份 `PreparationStatus`）。
  解 `uidIndex` / `hp` / `round` → `store`：`level`、`coin`、`upgradePrice`、`refreshPrice`、
  `isSpecialGoods`、`freeRefreshCnt`、`specialRefresh`、`goods[]`、`refreshSeq`；再接 `charChess[]`
- `goods[]` 每格：`slotId`、`price`、`chessIdentifier`（数字）、`isFrozen`
- **第一次**看到某个 `(round, refreshSeq)` 才记一条 `shopRefreshes`。同一版本后续收到的新状态
  （普通买走的货物从 goods 里少掉、冻结、升级、卖出）只更新抓包侧的当前状态，不覆盖已记的那一版。
- ⚠️ **`refreshSeq` 是商店数据版本号，不是「按过几次刷新按钮」的计数器**。2026-12-20 的旧抓包里可见：
  `315 ShopRefreshUp` 后 +1；某些买入把商店整体换成特殊商店（`goodsType != 0`）后 +1；
  从特殊商店买完返回原店（goods 比原先少一张）也可能 +1。因此 `shopRefreshes` 是
  **所有出现过的整版商店快照**，每次刷新出现的版本必在其中，也可能夹着特殊商店入场 / 返回的版本；
  界面摘要写「快照 N」，不写「刷新 N」。
- 单条快照记 `round / seq / level / coin / upgradePrice / refreshPrice / goodsType /
  freeRefreshCnt / specialRefresh / goods[{ slot, chess, price, frozen }]`。`goodsType` 是协议里的
  `isSpecialGoods` 枚举原值。
- **补回合初的整版**：`302 ChangeStatusDn` 的 `preparationStatus` 列表里有每人一条 `PreparationStatus`。
  现有 302 只按顺序解到 `specialPreparation`；整段尾巴还没钉，所以用值域自检 + `charChess`
  之后的 equip / trap / positions / bonds 列表计数做扫描，只收 `uidIndex == selfIndex`、`round`
  等于 302 头里的 round 且唯一的候选。它只在 `(round, seq)` 还没见过时新增快照
  （回合刚翻页、商店已换但还没有任何 306 的那种情况）。
- 只收自己：`300` 给的 `selfIndex` 已知时，状态里的 `uidIndex` 必须等于它
  （306 / 302 里都能见到其他玩家的 uid）。对局中途才启动、没有 `300` 时无法核对的 306 仍收，
  但不拿它改别的玩家。
- 回合号来自这一帧的 `PreparationStatus.round`（不是内存当前回合），换回合那几拍不会错记。
- **空窗的旧店不能配新买入**：302 头里的 round 一到（即使这条 302 没扫到本机商店）就更新
  「最近回合」；收到空体 `315 ShopRefreshUp` 到下一份 store 状态之前，`current` 也标记为不可信。
  这时来 317 只记 (请求序号, 槽位, 是否特殊) 而不从旧店查棋子 / 价格，等 354 配对；旧状态的新旧
  对不上时回包也不做「少了一格」的回退猜测。宁可不记一笔，也不把上一回合同号槽的棋子当成这次买的。
- **内存兜底**：`memrounds` 每拍从服务端 `PreparationStatus` 读本机的 `store`（`level` / `coin` /
  `upgradePrice` / `refreshPrice` / `goodsType` / `freeRefreshCnt` / `specialRefresh` / `goods[]` /
  `refreshSeq`）与 `charChess`（`instId` / `chessIdentifier` / `soldPrice`），构造与网络解出来同构的
  `ShopMemoryState` 交给 `ShopTracker.on_status`。只在内存的 `(round, seq)` **比当前更新**（或当前为空）时收；
  同键 / 更旧的键直接忽略（网络那份可能已经买完少格，内存旧值不能倒着覆盖）。它补的是：
  开局最初一版整店、回合翻页后 302 扫描没命中的那版、315 之后 306 还没到的那一版。

### 2.2 买入

- `317 ShopBuyChessUp`：**请求序号:i32 · `slotId`(u8) · `isSpecial`(u8)**。
  10-23 实机 6 字节样本 `00000006 02 00` = 第 6 号请求 / 槽位 2 / 非特殊商品。
  前 4 字节是协议层的请求序号，**不是 slotId**；11-24 的 `OnWrite` 只写后两格，但实测线上仍带它。
  请求里没有棋子 id 和价格，要在收到 317 时拿「当前那一版 store 的 goods」按槽位查。
- `354 AutoChessScenePreparationStatusResp`：**请求序号:i32 · `code`(u8) · `preparationStatus`
  计数(u16) · n × PreparationStatus**。开头的 i32 与对应 317 原样相同 —— 用它对上请求与回包，
  不靠 FIFO 猜顺序（回包丢了也不会把下一只棋子记到上一条请求头上）。
  `RetCode`：0 = SUC，1 = FAIL；成功才出一条
  `shopBuys { round, seq, slot, isSpecial, chess, price }`，失败不记。
- 回包里的 `preparationStatus` 同时更新当前 store；`code == 0` 且 slot 在 317 时查不到时，
  用回包前后的货物差补（同一 `seq` 下恰好少掉的那一格）；仍查不到就不编棋子 / 价格，不记。
- 普通买入不推进 `refreshSeq`；某些动作把商店整体换掉时才推进（见 2.1），所以同 `seq` 的
  买入回包不会生成新快照。

### 2.3 卖出

- `325 DestroyChessUp`：`chessInstId`(i32) + `chessType`(u8，`AutoChessItemType`)。
  同一上行动作既用于**卖干员**也用于**销毁装备**：`chessType == 0 (CHAR)` 才是卖出干员。
- 用当前 `PreparationStatus.charChess[]` 按 `instId` 找 `chessIdentifier` 与 `soldPrice`，记
  `shopSells { round, seq, inst, chess, price }`；`price` 是服务端给的 `soldPrice`。
- 其他 type（装备 / 法术 / 装置）是销毁、不是卖出，不记进 `shopSells`。

### 2.4 落盘与展示

- `Records.shopRefreshes / shopBuys / shopSells` 是新局必有（空也写 `[]`）的数组；
  老存档没有这三格 → 前端 `undefined`（「旧存档没有记录」）。每局都从空开始，由 `RecBook` 持有。
- 只有 HUD 的抓包在跑、且在对局扫描窗口内才记；启动前 / 断开期间的刷新和买卖不补。
- 记录页只在**自己**那张卡的「漏怪明细」下方、`一次性道具` 之后、`机变选择` 之前画可折叠的「商店」块：
  每条快照一行（`R#·#seq` + 每格的名字 / 阶 / 价格 / 冻结 / 买标；装备 / 法术在前，干员在后）；
  独立的「卖出」块在其后（名字、价格）同样可折叠。独立的「买入」列表不再画（`shopBuys` 数据仍在）。
  名字 / 图标由前端 `ChessResolver` 按数字 `chessIdentifier` 转
  （`autochess_chesses` 的 `charChesses + trapChesses`，两表 ident 不重叠）。细节见 ADR-0233。
- 不预测下一刷、不还原没看到过的刷新、不记其他玩家。

## 3. 验证

- `cargo test --lib`：306 商店前缀（含 11-27 实机 `306` 开头那段字节作为夹具）、
  354 的 `请求序号 + code + 计数 + 可选状态`、317 `请求序号 + slotId + isSpecial`、325 上行解码；
  `ShopTracker` 的「新 `(round, seq)` 只记一条」、317↔354 按请求序号配对（成功记 / 失败不记 / 对不上不乱配）、
  325 只把 `CHAR` 记成卖出、按 `charChess.soldPrice` 记价；302 整帧扫描（只命中本机、唯一、可拒假候选）；
  302 头翻回合 / 315 刷新等待期间收到 317 不用旧店配槽位（买入不误记，回包带的新状态照常成快照）；
  `RecBook` 落成 `Records.shop*` 的 camelCase 键名，老数据缺格不炸。
- `pnpm verify`：`playerViewsOf` 只在本人卡挂 `shop`，数字 ident → 名字（含 trap），
  已买货位打标、老存档 `shop === undefined`、模板位置。
- 旧抓包（10-23，`match-0425-6101.pcap`）逐帧对过：317 的 6 字节布局与前 4 字节请求序号、
  354 回包开头同一序号；按修正后的解码得到「买 slot2 → 商店 goods 少 slot2」；
  302 扫描对每个 uid 至多 1 条。该抓包也显示 `refreshSeq` 会在特殊商店切换时变化（见 2.1）。
- 实机 2026-12-20 第一局：`317 ×76 / 354 ×76 / 306 ×177 / 315 ×71 / 302 ×40 / 325 ×40`。
  这一局暴露了初版把 317/354 开头的请求序号漏掉（买入全记成 slot 0、354 状态没解到），
  已按旧抓包与 11-24 方法表修正。
- 实机 2026-12-20 第二局（修正后）：`306 ×99 / 302 ×42 / 315 ×40 / 317 ×48 / 354 ×48 / 325 ×22`，
  落盘 `shopRefreshes ×72 / shopBuys ×46 / shopSells ×22`，无 `[shop]` 解码报错。
  46 笔买入的槽位分布 `{0:7,1:11,2:9,3:5,4:6,5:8}`（不再全是 slot 0），每笔的
  slot / chess / price 都与同一 `(round, seq)` 快照的货物对得上；22 次 325 都记成卖出。
  **仍有两个缺口**：① R1 首个记录到的快照已经是「买完第一张之后」（lv1 只有 3 格、coin 2），
  首笔购买没记到；② `seq 1..70` 只缺 50，R14 从 seq51 的特殊商店开始，缺的是 R14 开局那一版，
  且那笔买入疑似被按上一版 R13·seq49 的旧货错配。之后已补：内存 `store` / `charChess` 兜底
  （`offer_shop_state_from_memory`，只收更新的 `(round, seq)`）与 317 的轮次 / 刷新守卫。
- 实机 2026-12-20 第三局（补内存兜底与轮次守卫后）：
  `306 ×116 / 302 ×45 / 315 ×39 / 317 ×66 / 354 ×66 / 325 ×29`，
  落盘 `shopRefreshes ×80 / shopBuys ×66 / shopSells ×29`，无 `[shop]` 解码报错。
  日志有 5 条内存兜底补到：R1 seq1（4 格）、R10 seq30（6 格）、R12 seq39（6 格）、
  R13 seq52（6 格）、R14 seq58（6 格）；`seq` 连续 1..74 无缺口。
  R1 seq1 为 lv1 四格、coin 4 的完整首屏；66 次 `317` 与落盘的 66 笔买入一一对应，
  槽位分布 `{0:14,1:12,2:12,3:10,4:8,5:10}`，每笔都能在同一 `(round, seq)` 快照中
  找到同槽位、同棋子、同价格，且没有“快照金币 + 同 seq 卖出所得”付不起的买入；
  29 次 `325` 与 29 条 `shopSells` 一致。上一局的两个缺口都已补上。
