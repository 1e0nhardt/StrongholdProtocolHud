# ADR-0115：自选（DIY）棋子按抓包 squad 落到真实干员

> **决定**：抓包 `300` 每人那份 squad 里，`chessId` 后面紧跟的就是 `charId` —— 解 `300` 时把
> **自选位**（`chess_char_*_diy*`）那几条留下来（`NetPlayer.diy`），落盘的 JSON 里也一并存。
> 界面按**这位玩家**的映射把自选棋子换成真实干员：头像 `/avatar/<charId>.png`，名字查
> `operators.json`（473 人全量）；头像文件不存在就写名字前两个字，不摆破图标。

> **注（2026-12-15，ADR-0211）**：查表口子的形状变了 —— `RecLook.charName`、`diyLook`、
> `playerViewsOf` 的第四个参数已删，改为 `chessIdentity.ts` 的 `ChessResolver`（`chessById` /
> `chessByIdent` / `charName`）。决定本身（按玩家的 squad 映射、名字查花名册）不变。

## 1. 需求

用户 2026-12-06：「历史记录中，玩家自带的棋子好像识别不出来？」

记录里的干员块对**自选（DIY）棋子**只显示裸 id 加一个 `?` 方块。原因是静态数据里它们是空壳：

```json
{ "chessId": "chess_char_5_diy2_a", "chessType": "DIY", "isDiy": true,
  "charId": null, "charName": null, "bondIds": [], "garrisonIds": [] }
```

一季 12 枚（5★ / 6★ 各 6 个自选位，再乘 `_a` / `_b` 两档），`charId` / `charName` / 盟约全是空的 ——
棋子图鉴（`chessDex.ts`）就是因此把 DIY 整族跳过的。**谁把哪个干员放进了第几号自选位，静态数据不知道。**

## 2. 数据：`300` 的 squad 头两个串

抓包 `300` 里每位玩家带一份 squad（实机 84 枚左右，就是他能上场的棋子表）。`netsniff` 早就走过了这段，
只是当「跳过 6 个串」处理；实际每项的头两个串就是 `chessId` / `charId`：

```text
… chess_char_5_diy2_a \0 char_1035_wisdel \0 tmplId \0 cultivateEffectId \0 currentEquip \0 skinId …
… chess_char_1_20_a  \0 char_4169_caledo \0 …
```

所以只要**留住前两个串**，`chess_char_5_diy2_a → char_1035_wisdel`（维什戴尔）就是白给的。
这份是**每人一份**：同一局里 P1 的自选 2 号与 P2 的自选 2 号可以是两个不同干员，所以映射挂在
`NetPlayer` 上（`diy: [{ chessId, charId }]`），不是全局表。

只留 `chess_id` 含 `_diy` 的条目（一局 0~4 条），不把整份 84 枚塞进落盘 JSON。

**采集端与 Rust 两侧同形**：正常运行时的 `scene.json` 是内嵌 Python 采集端（`netsniff` 的
`_to_net_scene`）写的，它也要把 `squad` 里 `_diy` 的那几条折成 `players[].diy`；Rust 的
`NetPlayer.diy` 带 `#[serde(default)]`，老采集端写的文件没有这一格时整份 `NetScene` 仍然解得出来
（否则自动编排读不到 `300`，一局都不会开扫）。

## 3. 界面：按玩家查表

- `RecLook.charName`：`charId → 名字`，来自 `operators.json`（473 人全量；棋子表那 121 名的名字覆盖上去）；
- `diyLook(look, diy)`（`hudRecords.ts`）：把**这位玩家**的自选映射叠进查表口子 —— 只有静态数据
  `charId` 为空时才用它（普通棋子 / 道具一律以静态数据为准）；`_b`（精锐）在 squad 里没有对应条目，
  按去掉 `_[ab]` 的基名再对一次；
- `playerViewsOf(records, look, selfIndex, diy)`：第 4 个参数是 `玩家序号 → (chessId → charId)`，
  每位玩家的布阵各查各的；
- 本局用内存那份 `netScene`（`net_state`），历史详情用落盘 JSON 的 `netScene.players[].diy`
  （老存档没有这一格 → 自选位仍画裸 id，不编）；
- **头像**：数据包的 `avatar/` 只收本模式棋子池（158 张），自选位补出来的干员大多不在里面
  （维什戴尔就没有）。`pnpm data` 现在支持 `-AvatarsFrom <…\dist\avatar>` 把**全量干员头像**
  （470 张）补进来 —— **只补缺的**，已有的一律不覆盖（覆盖会改掉 manifest 里的 hash）。
  确实没有头像的干员，`<img>` 的 `@error` 把他记进 `badAvatars`，那一格改写成**名字前两个字**
  （`unitInitial`），不把破图标摆上屏。

## 4. 验证

`.dev/cards-shot.mjs` 的假记录里放了一枚 `chess_char_5_diy2_a`，抓包那份映射给
`{ chessId: "chess_char_5_diy2_a", charId: "char_1035_wisdel" }`，实测：

```text
补头像前：{"title":"维什戴尔 · 5阶 · 上阵","src":null,"text":"维什"}
补头像后：{"title":"维什戴尔 · 5阶 · 上阵","src":"/avatar/char_1035_wisdel.png","text":null}
```

—— 名字对了；`public/avatar` 补齐到 470 张之后头像也画出来了，其余 10 枚仍走原头像，
说明映射只影响自选位。`pnpm data` 的输出：`==> 干员头像：补 312 张（158 → 470 张）`，
manifest 校验仍是 777 个文件全过（只新增、不覆盖）。

实机验证要等下一局：`300` 落盘的 `netsniff\300-<ts>.json` 里会出现
`players[].diy: [{ "chessId": "..._diyN_a", "charId": "char_..." }]`，对局结算后 `matches\*.json`
的 `netScene.players[].diy` 同样带着它。

**注意**：Vite 的 `public/` 静态目录在 dev server 启动时建索引 —— 新补进来的头像要**重启 Vite**
（或 `pnpm app:restart` 重开窗口）才会被服务到，否则请求会落到 SPA 兜底（200 + text/html）。

## 5. 改到的文件

- `src-tauri/src/netsniff.rs`：`NetPlayer.diy` / `NetSquadUnit`、`decode_300` 里留住 squad 的头两个串
- `src/liveRounds.ts`：`NetPlayer.diy` / `NetSquadUnit`
- `src/matchHistory.ts`：落盘 `netScene.players[].diy`
- `src/hudRecords.ts`：`RecLook.charName`、`diyLook`、`playerViewsOf` 的第 4 个参数
- `src/components/HudApp.vue`：`rosterFile`（`operators.json`）、`recDiy`、`badAvatars` / `unitInitial`、
  干员块的 `<img @error>` 与文字兜底
- `scripts/fetch_data.ps1`：`-AvatarsFrom`（全量干员头像，只补缺的）+ 两个常见位置的自动探测
- `scripts/verify_hud.mjs`：三条断言（Rust 留 squad 头两串 + 只收 `_diy`；前端按玩家叠映射 + 头像兜底；
  数据导入补全量头像）

## 6. 更正（2026-12-07）：精英化后缀 `_b` 要按「自选位」回退

用户报「R15 榜单前三里的莫菲丝没显示」（实况窗与历史都不对；同一位在 R14 却是好的）。原因在
**棋子 id 的两种形态**：

| identifier | chessId | 说明 |
|---|---|---|
| 288 | `chess_char_5_diy1_a` | 自选位 1 的**基础阶**，抓包 `300` 的 squad 里记的就是这一串 |
| 300 | `chess_char_5_diy1_b` | 同一只**精英化之后**的棋子 id，板上显示的是它 |

`squad` 的 `diy` 表按 `_a` 建映射，榜单一行的 `chessId` 却是 `_b` —— 精确查不到就退回 `#300` + 问号。
`hudRecords.ts::diyLook` 早就处理了这一步（所以**布阵那块**一直是对的），但 `HudApp` 里给榜单用的
`chessResolve` 没有，于是只有「榜单前三」那几行露馅。

修法：`diySlotKey(id)` = 去掉末尾 `_[a-z]`（`chess_char_5_diy1_b` → `chess_char_5_diy1`），
`recDiy` 同时存原 id 与自选位键，`chessResolve` 先精确、再按自选位查。两种键都收还顺带兼容
「键本身就是基名」的旧数据。

`scripts/verify_hud.mjs` 加了一条断言（`diySlotKey` + 两处回退 + 榜单/记录两处的 `×N` 标注）。
