# ADR-0050 对局会话（准备阶段 / 开始时间 / 结束时间 / 结算落盘）

> **决定**：「准备阶段」只指**对局开始之前**（`0 未开始` / `1 载入中`，以及没有战场状态但已读到本局身份的那一屏），进了对局一律用游戏原名；`LiveSession` 跟着 `RecBook` 走，记录组件标题旁写「开始 HH:MM」、结束过才追加「· 结束 HH:MM」；进结算的第一拍把 `scene + status + hudRun + records` 写一份 JSON 到 `matches/`，一局只写一次。

> **注（2026-12-15，ADR-0213）**：`AUTO_DONE` 已删；中途退出 / 扫到已落盘局与正常结算现在都走同一个 `snapshot::finished`（保留 `session`），只差 `note` 与 `scanned_ms`；落盘路径、文件名与「一局只写一次」的口径不变。

> **注（2026-12-15，ADR-0214）**：§5 的落盘决定、文件名与 JSON 模型收进 `settlement.rs`；
> `RecBook` 锁内只做状态更新与判定，同步称号读取和写文件移到锁外（保存认领防重复写）。
> `savedPath` / `saved-seeds.tsv` 两层去重、空局不落盘、写失败下一拍重试的口径不变。

- 相关：ADR-0043（战场状态 → 阶段枚举） · ADR-0045（准备阶段的场景数据） · ADR-0047（对局记录） · ADR-0049（临时调试块） · ADR-0055（服务端未推战场状态的那一屏）

## 1. 背景

三条要求：阶段口径粗到「准备阶段」（进入战斗之前都算）；记录组件标题旁有开始 / 结束时间（没结束不显示）；进结算把对局记录与本局状态存成 JSON。

游戏自己的 `游戏阶段枚举` 有 15 个取值，分的是**游戏内部步骤**（未开始 / 载入中 / 特训备战 / 备战 / 等待作战 / 备战重开…），比需求细。

## 2. 阶段口径

「准备阶段」= 找到对局 → 确认对局信息 → 玩家选择策略这一段，**对局还没建起来**。`2 特训备战` / `3 备战` 已经是**进了对局**的备战期，玩家看得出来（棋盘、商店、准备倒计时都在），用原名。

| 档 | 枚举 | 说明 |
|---|---|---|
| **准备阶段** | 0 未开始 · 1 载入中 | 找到对局 → 确认对局信息 → 选择策略；**对局还没建起来** |
| **准备阶段**（另一条判据） | 没有战场状态（`LiveStatus`）**但**本局身份已读到（`scene` 有值） | 那一屏服务端还没开始推战场状态（ADR-0055） |
| 特训备战 | 2 | 机变 / 战术特训选卡 |
| 备战 | 3 | 对局内备战期（棋盘 / 商店 / 倒计时） |
| 作战 · 联防作战 · 首领战 | 4 · 5 · 6（104 重开） | 原名 |
| 等待 / 重开 | 100 等待作战 · 101 等待首领备战 · 102 备战重开 · 103 特训备战重开 | 原名 |
| 结算 · 结束 · 暂停 | 7 · 8 · 9 | 原名 |

- `src/liveRounds.ts::PREMATCH_STATES = {0, 1}` + `phaseLabelOf`（其余一律游戏原名）；
- `src/liveRounds.ts::phaseLabelOfLive(live)`：有 `status` 走 `state`，没有 `status` 但有 `scene` 写「准备阶段」，都没有写「—」（`hudStatus.statusHeadOf` 与游戏状态标题栏用它）；
- `src-tauri/src/memrounds.rs::session_phase_of`：会话里的 `phase` 同一套口径（没有 status = 准备阶段）。

`verify_hud` 钉住：`phaseLabelOf(3) === "备战"`、`2/3/100~103` 都不许出现「准备阶段」、`phaseLabelOfLive({scene}) === "准备阶段"`、Rust 侧正则 `0 | 1 => "准备阶段"` 且 `3 => "备战"` / `2 => "特训备战"` / `7 => "结算"`。

## 3. 对局会话：`LiveSession`

```rust
pub struct LiveSession {
    started_at: i64,   // Unix 秒；0 = 还没读到
    ended_at: i64,     // 0 = 还没结束（HUD 就不画结束时间）
    phase: String,     // 准备阶段 / 特训备战 / 备战 / 作战 / 联防作战 / 首领战 / 结算 / 结束 / 阶段N
    saved: Option<String>, // 结算那份 JSON 的路径
}
```

- 跟着 **`RecBook`** 走（换局只认 `stageSeed`：同一局里 seed 不变、换局才变；场景对象地址变了只更新地址、不清历史）：`started_at` 在这一局第一次 poll 时写，`ended_at` 在第一次看到 `state ∈ {7,8}` 时写。
- **精度**：开始时间 = 本局第一次 poll 的墙钟，误差 ≤ 一次扫堆（3~7 s）+ 一拍（500 ms）—— 它表示「助手第一次真正看到这一局」，不是「匹配成功那一刻」。
- 进 `Snapshot.session` → 前端 `live.session`，多窗口共用 Rust 那一份（和 `records` 同一条理由）。

## 4. 记录组件标题旁的时间

写在「标题旁」而非标题里（标题仍只有「对局记录」四个字）：

```
▌ 对局记录  开始 18:27 · 结束 19:02        4 人 · 3 回合 · 漏 2
```

- 没结束只有 `开始 18:27`；`endedAt = 0` 的段**不画**；
- 连开始都没读到时整段不画（不留 `开始 —`）；
- 浮窗（`hud-records`）的窗口头也画同一段 —— 那一块浮出来时没有 `section-head`；
- 悬停给秒级与落盘路径（`sessionTipOf`）。

内核在 `src/hudRecords.ts::clockOf / sessionTextOf / sessionTipOf`（纯函数，`verify_hud` 直接对拍）。

## 5. 结算落盘

进结算（`state = 7`；直接到 `8 结束` 也算）那一刻写一份 JSON：

```
%APPDATA%\com.arknights.strongholdhud\matches\match-<时间>-<seed>-<地址>.json
```

```json
{
  "savedAt": 1795516131,
  "startedAt": ..., "endedAt": ..., "phase": "结算",
  "scene": { "modeId": "...", "bossId": "boss_12", "hiddenBossId": "boss_15",
             "selfIndex": 4, "stageSeed": 0, "bannedBonds": [ "…10 条" ], "addr": "0x…" },
  "status": { "state": 7, "round": 15, "forceEnd": ..., "players": [ … ], "escaped": 2, … },
  "hudRun": { "round": 15, "bossId": "boss_1", "enemyTypes": [ … ], "bannedBonds": [ … ], … },
  "records": { "selfIndex": 4, "players": [ 每人的策略 / 每回合布阵 + 盟约 / 漏怪 ], "escapes": [ … ] }
}
```

三个决定：

1. **一局只写一次**（`ended_at > 0 && saved_path.is_none()`）：结算期间每 500 ms 一拍，不挡住会写出几十份；
2. **`hudRun` 从 `config.json` 读**，不在 Rust 里再存一份 —— 那份「本局配置」（首领 / 抽中的 3 类 / 禁用盟约 / 战场）由前端拥有，复制必然漂；
3. **写失败不影响 HUD**（返回 `None`，下一拍再试）：磁盘满 / 权限问题不该让记录板挂掉。

HUD 的「内存转储」块摊出 `▌对局会话` 三段：开始 / 结束 / 结算记录路径。

## 6. 验证与边界

- `pnpm verify` 钉住：阶段归类（0 / 1 / 2 / 3 / 4 / 5 / 6 / 100~103 / 7 / 8 / 9 + 未知值）、`sessionTextOf`（只开始 / 开始+结束 / 全空）、HudApp 两处画点与 CSS、落盘那段源码（路径 / 三块 payload / 一局一次 / `7|8` 才置 `ended_at`）。
- **边界**：开始时间是「第一次看到这一局」，不是服务端匹配时刻；跨零点只显示 HH:MM（悬停有日期）；`hudRun` 若用户手动改过配置，落盘里就是改过的那份。

## 7. 「一直在跳结算」：同一局只收一次工

成因是一条闭环：再次触发扫描 → 扫到同一局的 `state=7` → 判定「结算」→ `Poll::Done` 收工 → 再触发扫描 → 又判一次。修法是记住「已经为哪个 `stageSeed` 收过工」：

`static DONE_SEED: AtomicI64` 记住已收工的 `stageSeed`。`saved.is_some()` 之后只有 `seed != 上次收工的那个` 才 `Poll::Done`；同一局再次触发扫描则**正常点读**、不跳「结算」、不重复落盘，只补一句「这一局已经结算并落盘了（记录不会重复写）；等下一局」。`rounds_start(force: true)` 时把标记清掉（就是想重读这一局）。

`verify_hud` 钉住 `DONE_SEED` / `swap` / `seed == 0 || prev != seed` / 强制重扫清标记四处。

## 8. 一局一份盘：`matches/saved-seeds.tsv`

`RecBook` 是**内存**里的（ADR-0047：多窗口要同一份历史，只能放 Rust 侧）。代价是：**结算前后重启 App，`session.saved` 变回 `None`**，再触发扫描时同一局会被**再写一份**（文件名带时间戳，不覆盖）。

现场曾出现同一 seed（`-416284199`）两份：`match-2026-11-25_05-37-50-3B4966EA0.json` 174974 B 与 `match-2026-11-25_06-06-26-3B4966EA0.json` 42461 B（后者是重启后从头攒了半局）。

修法：落盘前查一眼索引，落完追加一行。

- 文件：`<appdata>/matches/saved-seeds.tsv`，一行 `seed<TAB>路径`，只追加、整份读（几十行无所谓）；
- `saved_seed_lookup(dir, seed)`：这一局已经落过 → **直接返回那份路径**，不写第二份（`session.saved` 照样有值，收工 / 提示里的路径都对）；
- `saved_seed_remember(dir, seed, path)`：写成功才记；
- `seed == 0`（场景还没读到）不参与去重 —— 拿不到身份时宁可多写一份，也不要张冠李戴。

索引文件是**可重建的**：删掉它，下一次落盘会重新记；旧的重复文件不会被自动删。回填按「同一 seed 只记**第一份**」，所以那一对重复里索引指的是时间早的那份。

### 8.1 中途退出也落盘（`endReason = "abandoned"`）

中途退出（队友全退 / 自己退）时客户端**不走 `state=7`**，状态对象直接消失，`ended_at` 永远是 0 —— 只认「结算 / 结束」的落盘路径会一条记录都不留。

修法：`memrounds::finalize_abandoned`，在 worker 每轮开头判一次 ——

1. 采集端写了 `ended.json`（6101 断开 / 静默 45~120 s）；
2. 心跳已停（`netsniff::game_alive_within(30) == false`，仍在重连不算）；
3. 内存这边不再明确停在「对局中」的阶段（`state ∈ {2,3,4,5,6,100~103}` 时不动）；
4. 这一局真的开始记过（`started_at > 0`）、还没落过盘、`ended.json` 不早于开局；
5. 记录本里有内容（玩家或漏怪）。

满足就按**同一份结构**写一份 JSON，多两格：`endReason = "abandoned"`（正常结算是 `"settle"`）；然后置 `done`、停线程（`AUTO_DONE`），和结算收工走同一条路。`endedAt` 用采集端那一刻（比「现在」准：玩家可能早几十秒就退了）。

同一局之后又打完也不会重复写：`saved-seeds.tsv` 里已经有这个 seed。
