# ADR-0049 内存转储块与对局记录去重

> **决定**：删掉记录板顶部 `.hud-live-state` 那一行（数字各有归属），新增第六块组件 `debug`（浮窗 `hud-debug`，出厂不显示）把每拍读到的内存摊成等宽文本；对局记录去重键从 `(棋子 id, 站位)` 改成 `(kind, 实例 id)`，`inst ≤ 0` 不去重。

> **2026-12-05（ADR-0091）**：`debug` 不再「出厂不显示」—— 它常显在信息窗 `hud-info` 里（那是打开信息窗才会看到的排查页，不在实况看板上占位）。

- 相关：ADR-0043（`.hud-live-state` 的由来） · ADR-0044（游戏状态组件、出怪卡片两个数） · ADR-0047（对局记录） · ADR-0048（自战漏怪）

## 1. 背景

`.hud-live-state` 是记录板顶部一行小字 `阶段 + 回合 + 倒计时 · 生命 9/11/17/21 · 自战 8/12 · 漏 1`，里面的数字各有归属：

| 原来那一行列出的 | 现在在哪 |
|---|---|
| 阶段 / 回合 / 倒计时 | 「游戏状态」组件的**标题栏**（ADR-0044） |
| 4 位玩家的生命 | 「对局记录」每人的卡片头（`❤ 9`） |
| 联防漏怪 / 自战漏怪 | 「对局记录」每人的「漏 N」+ 展开明细 |

HUD 只有 380 宽，同一份数字画两遍还抢高度。另一问题：对局记录里「同一张卡两只」被并成一只（玩家 3 复奏，第二回合场上有两个卡达）。

## 2. 删掉那一行（`hud-live-state`）

模板里那 14 行 `<p>…</p>` 与 30 行 CSS 一起删，`verify_hud` 改成「**不许**再出现这个 class / 这套样式」的反向断言。

**内核 `statusViewOf` 没删**：它算的那一行文本仍是排查用的摘要，现在是「内存转储」块里的 `▌实机状态行 …` 段。

## 3. 第六块组件：`debug` / `hud-debug`（**临时**）

不是功能块，是**证据块**：

- **台账**：`HUD_COMPONENTS` 第 6 行（`src/hudLayout.ts`）、Rust `PaneKind::Debug`（`ALL` / `PANE_LAST_H` / `PANE_POS_TX` 5 → 6）、窗口 label `hud-debug`（`tauri.conf.json` 380 宽 / 预建藏好 / 不抢焦点、`capabilities/default.json`、`src/main.ts` 的 `rootLoaders`、`browserPreview.ts` 的 `WINDOWS`）。
- **出厂不显示**：`defaultLayout().debug.visible = false`，在「组件」里勾了才出现（勾后同别的块一样能停靠 / 浮出）。
- **内容**：`src/hudDebug.ts::dumpOf(input) → string`，纯函数（不吃时间、不读配置、不 fetch），界面只塞进 `<pre class="dbg-text">`。

### 3.1 版式（一段等宽文本，从「这是哪一局」到「这一拍读到什么」）

```text
卫戍协议HUD · 内存转储（临时）  15:52:31
阶段 live  线程 跑着  提权 是  pid 45776
扫堆 2420 ms  对象组 0x7FF6AAAA0000  排期 15 个回合

▌实机状态行
  阶段 3（备战）  回合 2  倒计时 0:42
  forceEnd 1763001234  地址 0x2D88……
  联防漏怪 0  自战 应出 12 / 已杀 8 / 已漏 1

▌本局场景  0x2D88……
  modeId    mode_multi_abyss
  selfIndex 3
  bossId    boss_4（萨卡兹的终末）
  hiddenBossId boss_14（？？？）
  禁用盟约  10 条

▌机位  商店开 · 判定 档位
  档位  7  准备·商店
  相位  商店开
  位姿  -21.50, -22.31, -11.76  读数 125 ms

▌对局记录  seed=3  玩家 4 位  漏怪流水 3 条
  玩家 3  博士  生命 9  商店 6
    策略 band_dance（舞会）
    当前布阵  6 条
      chess_char_4_010_1 卡达 4阶   inst=118 @13 k0
      chess_char_4_010_1 卡达 4阶   inst=119 @21 k0   ← 同一张卡两只，各自一行
    R 2   6 枚  卡达@13#118 卡达@21#119 …

本回合出怪卡片  3 条
  萨科塔之翼  特训  ×  5 公式 · 内存 ×4

▌出怪排期  15 个回合
  R 1   2 条  巡林者×10(t1a1) 巡林者×5(t1a2)
```

三条口径：

1. **能查表就写人话**（`卡达 4阶`），查不到只写 id 与 `（查不到）`，不抽掉；
2. **缺数据要看得见**：`-1` / `null` / `[]` / `（还没读到 SceneGameData）` 原样写出（别的块宁可不画，这里必须看见）；
3. **每行带身份**：`inst=` 是实例 id、`站位 ？` 是没读到的站位 —— §4 的 bug 靠这两列看出来。

### 3.2 为什么 dump 吃「界面算好的卡片」

出怪卡片的 `×N` 有两个来源（ADR-0044 §7.4）：**战力公式**优先、内存实测兜底，不一致时挂 `≠`。dump 收界面已算好的 `{ name, kind, count, liveCount, src }`：`公式 ×5 内存 ×4` 本身就是证据，重算只会把「为什么这么显示」解释掉。

### 3.3 复制

块头有「复制」。WebView 里 `navigator.clipboard` 不一定给权限，**必须有退路**：写失败就把 `<pre>` 整段选中（Ctrl+C 一样拿到）。

## 4. 对局记录漏人

根因不在读内存，在 `read_player_battle` 的**去重键**：

```rust
chess.sort_by(|a, b| a.pos.cmp(&b.pos).then_with(|| a.id.cmp(&b.id)));
chess.dedup_by(|a, b| a.id == b.id && a.pos == b.pos);   // ← 这里
```

拿 `(棋子 id, 站位)` 当身份。**同一张卡上两只** id 相同，站位都读不到（都是 `-1`）时并成一只；站位读到了才留下两只。

```rust
// RecChess 带上实例 id（BaseChess.instId@0x10）
chess.push(RecChess { id, pos, kind, inst });
// 去重键 = (类型, 实例)；实例没读到（≤0）的**不去重** —— 宁可多画一只，不许把两只并成一只
let mut seen: HashSet<(i32, i32)> = HashSet::new();
chess.retain(|c| c.inst <= 0 || seen.insert((c.kind, c.inst)));
// 同一实例重复出现时留「有站位」的那条
chess.sort_by(|a, b| a.kind.cmp(&b.kind)
    .then_with(|| a.pos.is_negative().cmp(&b.pos.is_negative()))
    .then_with(|| a.pos.cmp(&b.pos)).then_with(|| a.id.cmp(&b.id))
    .then_with(|| a.inst.cmp(&b.inst)));
```

前端 `RecChess.inst` 一路带上（`liveRounds.ts` / `hudRecords.chessView`），`rec-face` 的 `:key` 从 `${id}@${pos}` 改成 `${id}@${pos}#${inst}`（否则 Vue 报重复 key、两只头像错位）。`browserPreview` 演示数据补 `inst`，并**给 3 号玩家第 4 回合放两个同 id 棋子**。

## 5. 验证

- ``pnpm verify`**：「内存转储」文本断言（含「同一张卡两只都打印」）、接线断言（台账 / 窗口四处对齐 / 复制退路 / 无圆角）、「去重按实例」源码断言；原「记录板画了 `.hud-live-state` / `.ls-self`」改成**反向断言**（class 与 CSS 必须消失），「自战三个数」改从 dump 验。
- 「九个窗口」改到十个：`verify_assets` / `verify_launch` / `verify_panel` / `verify_web_preview`。
- 预览验收：`?window=hud-debug`、`?window=hud-records&demo=records-self3`（3 号默认展开，第 4 回合两个同 id 棋子都画出）、`?window=hud-records&demo=records`。
- `npx vue-tsc --noEmit`、`npx vite build`、`cargo check` 干净。

## 6. 未定

1. **站位为什么经常读不到**：`chessPositionInfos` 的 `instId@0x10 / position@0x14` 这一版未复验。两只都显示 `站位 ？` 就是这一层没对上 —— dump 的站位列与 `当前布阵` 可直接对比。
2. **调试块是临时的**：删法 = 台账一行 + 一个 `PaneKind` + 一个窗口 + 一段模板 + `hudDebug.ts` + 相关断言（`statusViewOf` 那行摘要届时要么另找地方、要么一起删）。
3. 未在实机复跑中确认：记录块里两个卡达是否都在、dump 里 `inst=` 两行是否不同、`站位` 是否 `？`。
