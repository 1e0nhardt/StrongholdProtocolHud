# ADR-0058：卡片上的「预测值（内存读数）」——debug 专用的敌人四维内存对照

> **决定**：本回合出怪卡片只给「生命」「攻击」两格在预测值后面缀一个括号，括号内是本回合内存读到的真值；**上屏**只在 debug 构建启用，发行版不发这条渲染。但**采样本身**（写 `enemy-stats/*.jsonl` 供对表）在发行版也自动跑，不需要手动开脚本。**卡面上的读数已由 ADR-0101 退役**（不上屏，改成异常时写 `app.log`）；采样、落盘与 `LiveEnemyStat` 仍在用。

状态：**卡面读数已退役**（ADR-0101）。采样、落盘与 `LiveEnemyStat` 仍在使用（§11 / §12）。

## 1. 需求

三条约束：① 预测值不动；② 读到本回合实际值才缀括号；③ **上屏**仅 debug 版本，发行版不保留；采样写盘两版都跑（2026-12-02 起，见 §11）。

## 2. 前提：HUD 原本没有敌人四维读取链路

`LiveRounds`（`rounds_state` 推来的那份）只有排期、战场状态、场景、悬赏、记录，**没有** `maxHp/atk`。四维此前只在独立探针 `bc_probe auto` 里读过并写进 `.data/enemy_stats_samples.jsonl`。

取「在 app 里起采样线程」而不读探针落盘的 JSONL：后者要求用户先手动跑探针，等于把 debug 绑在另一个 exe 上；采样逻辑已在 `memrounds.rs`（`census_pass` / `calibrate_attrs` / `fp_decode`）。

## 3. 采集口径

| 约束 | 依据 |
| --- | --- |
| 只在 `state ∈ {4 作战, 5 联防, 6 BOSS战}` 采 | 备战（2/3）与结算（7）能读到的 25 个对象里 hp 一次都没变过，全是冻结的残留 |
| 只采本回合首次出现的指针 | 回合结束后对象不释放，`hp` 停在最后一帧；上一局的 BOSS 会带着 `hp>0` 跨局留在同一地址上 |
| 还要 `hp > 0` | 1881/2137 条观测是 `hp=0` 的尸体 |
| 带上 `enemy_stats_round` | 倍率跟着出生回合走：同一只普通囚犯 r2 那批 7920、r4 那批 9504，拿错回合差 20 % |
| 同 id 多只取 `maxHp` 最大那只 | 同回合数值相同，取最大最不容易踩到半初始化的对象 |
| 基线在备战阶段建（线程起来那一拍把内存里能看到的全登记成「旧的」） | 备战阶段内存里只有上一波的残留，这时建基线最干净；若改成只在战斗里建基线，基线那一拍会把本回合刚刷出来的怪也标成旧的，那一整回合就没数 |
| 回合倒着走（15 → 1）= 换局 → 清空指针表、重建设基线 | 新一局的指针是新分配的；不重置的话被复用的地址会被当成旧对象 |

代价：线程若在某场战斗中间才起来（基线落在战斗里），那一回合不给数，从下一回合才有。宁可少一格，也不拿旧值冒充本回合。

## 4. 为什么单独一个线程

`poll` 快路一拍只有几十次 `ReadProcessMemory`（500 ms 一拍）；枚举 `Enemy` 实例要按类指针扫堆（提示区段 30~80 ms、全量 1~2 s、类定位 12~19 s 一次），塞进去会拖长节拍、战斗里 HUD 会卡。debug 构建多一个线程、战斗期约 2.5 s 一拍可接受，发行版不起这个线程。

线程另看两条闸：`snap.running`（主扫描停了就别采，否则 `status` 里停之前那一拍的值会让人以为还在战斗）与阶段白名单。

## 5. 上屏门禁（采样不再跟它绑定）

`const ENEMY_STATS_DEBUG = import.meta.env.DEV;`

- 它现在只控制**渲染**：`statCellsOf` 的两格括号与悬停；
- 采样线程**由 Rust 在 setup 里自动起**（`lib.rs` → `memrounds::enemy_stats_start`），发行版也起；
  前端不再调 start / stop —— 七个窗口各调一次 stop 会把整锅停掉，而且采样与上屏本来就无关；
- 所以发行版也会在战斗期每 2.5 s 扫一次堆（口径见 §3），但**不上屏**、只写盘（§11）。

## 6. 上屏

`statCellsOf()` 里只有**生命**和**攻击**两格走 `statWithMemory`：

```
87807（87807）        ← 预测值（内存读数），括号里只有数字
87807                 ← 没读到 / 回合对不上 / debug 关
```

- **括号里只有数字**：不写「实测」；含义交给悬停那句 `内存实测 {maxHp}/{atk}`，数字比标签省地方；
- **防御 / 法抗不加括号**：这两项不随回合缩放，图鉴值就是真值；
- 悬停补 `· 内存实测 {maxHp}/{atk}（本回合 {n} 只，只读采样）`；
- `statWithMemory` 的无效分支（`null` / `NaN` / `<= 0`）**原样返回预测值**，不出现「（0）」这种看着像数的东西。

括号的意义：表是**模型**，内存是**真值**；不一致时（例如「量变之械」实测生命 21.29× 而同回合表值 15.96×）括号里那个数就是证据。

## 7. 边界

- **不做自动纠偏**：括号只是对照，卡片主值仍是预测值。
- **发行版不渲染**：不接设置开关，也不做 hidden 配置项；写盘是无条件的（§11）。
- **不采备战阶段的「预览」对象**：`AutoChessEnemyPreviewManager` 那批带 delay / 格坐标、倍率是别的回合的，且从未 `hp>0`，采进来只会污染。
- **±1 抖动照旧**：`m_cachedData[0]` 会在 7413/7414 之间跳（定点取整），括号里显示的就是读到的那个整数。

## 8. 验证

- `cargo check`：通过；`npx vue-tsc --noEmit`：通过；
- `pnpm verify` 新增三条断言：① `memStatOf` / `statWithMemory` 的分支（回合对不上、没数据、无效读数、四舍五入）；② 接线段（门禁是 `import.meta.env.DEV`、`enemyStatsStart` 真被调、`statWithMemory` 只出现 2 次）；③ 内存转储只在真采到四维时才写、带回合与「N s 前」。

## 9. 改到的文件

- `src-tauri/src/memrounds.rs`：`LiveEnemyStat`、`Snapshot.enemy_stats / enemy_stats_round / enemy_stats_at`、`enemy_stats_start / stop`、`enemy_stats_worker`、`enemy_stat_pass`、`enemy_class_of`、`now_ms`、`publish_now`
- `src-tauri/src/lib.rs`：`enemy_stats_start` / `enemy_stats_stop` 两个命令 + 注册
- `src/liveRounds.ts`：`LiveEnemyStat` + `LiveRounds.enemyStats / enemyStatsRound / enemyStatsAt`
- `src/hudStatus.ts`：`memStatOf`、`statWithMemory`
- `src/api.ts`：`enemyStatsStart` / `enemyStatsStop`
- `src/components/HudApp.vue`：`ENEMY_STATS_DEBUG`、`statCellsOf` 两格接括号 + 悬停（不再 start/stop 采样）
- `src/hudDebug.ts`：内存转储加「本回合敌人四维（内存实测 · debug）」一段（采不到就整段不出现，用来区分「线程没起」和「这只这回合没刷」）
- `scripts/verify_hud.mjs`：三条断言（288）

## 10. 未定

- 上屏未做实机验证：目标形态是 `生命 21350（21350）`。三种失败形态 —— 全是预测值没有括号（采样线程没起 / 类没定位到）、括号里是上一回合的数（`first` 判定失效）、括号里出现离谱值（`Attributes` 偏移漂了，换 `calibrate_attrs` 重新定位）。

## 11. 自动落盘（2026-12-02）

采样线程每拍把「本回合新出现的 (round, enemy)」追加到
`%APPDATA%\com.arknights.strongholdhud\enemy-stats\match-<stageSeed>.jsonl`（`memrounds::append_enemy_stats`）：

```json
{"t":1796...,"seed":3366054,"modeId":"mode_multi_abyss","round":8,"phase":4,
 "enemyId":"enemy_1116_liprr","maxHp":...,"atk":...,"def":...,"res":...,"hp":...,"n":...}
```

- 按 `stageSeed` 分文件，跨局不混；`(round, id)` 的值（`maxHp/atk/n`）没变就不重复写，换局清空；
- 对表：`node scripts/verify_enemy_scale.mjs`，默认读 `enemy-stats/` 里最新的一份；
- `scripts/collect_enemy_stats.mjs` 降级为「现场盯拍」的诊断工具（dev + CDP），不再需要每局手动开。

## 12. 采样口径：指针首见回合 + 心跳（2026-12-02）

### 12.1 判据

敌人加成在**对象出生那一刻**定死、之后不重算（actool 取证：`docs/research/第三方项目_ArkFramework与
Arknights_timer_可用性.md` §12.5 / §12.8）。于是「本回合新刷出来的」的唯一判据是**指针第一次出现的回合**：

- `first`（地址 → 首见回合）**跨回合保留**，不按回合清空；上一局的残留对象首见回合早于本局 R1，
  被基线挡成 `-1`，不进样本；
- 只收 `hp > 0`：尸体、以及从不 `hp>0` 的「未缩放预览对象」都挡掉；
- 每行多写一个 `ptr`（对象地址），离线据此区分「同一只活到下一回合」与「本回合新刷出来的」，
  判定不依赖采样器现场的时序。

### 12.2 心跳

采样线程每 `BEAT_SECS`（在场 15 s / 空转 120 s）写一行，回答「线程还活着吗、卡在哪一步」：

```
四维采样：心跳 state=4 round=6 running=true battle=true baseline=true pass=12 扫=12
命中=73 样本=3 最长=840ms 区段=214 提示=2 已写=18
```

判读：不跳 → 线程死了；`running/battle=false` → 卡在阶段判定；`命中=0` → 一个 `Enemy` 实例都没扫到
（类指针 / 区段表）；`命中>0 样本=0` → 扫到了但 `enemy_` / 存活 / 四维读不出来；`样本>0 已写=0` → 落盘失败。

