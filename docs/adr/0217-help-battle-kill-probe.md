# ADR-0217：联防逐杀探针（先只写日志）

> **决定**：加一条只读探针，在联防阶段每拍读游戏自己的联防逐杀列表（`HelpBattleRoundStatus.killInfos`），
> 把「哪个玩家击杀、哪枚棋子实例、伤害源、被击杀怪物的归属与实例」按新增条目逐行写进 `app.log`
> （`[helpkill]`）；同时把客户端的联防击杀上行 `367`（联防击杀）原样追加到 `leaks.jsonl`。
> 探针只写日志，不改界面、不改对局记录，也还不定义「兜」的统计口径。

## 1. 为什么先做探针

目标：每个玩家一局内帮队友「兜」了多少只（联防阶段击杀队友漏掉的怪）。

- 按 `charId` 合并的输出表、敌人事件计数器都只能给出整场总数，回答不了「谁击杀」；
- 游戏自己有一份联防逐杀表（`HelpBattleRoundStatus.killInfos`），每条带击杀玩家、攻击棋子实例、
  伤害源与敌人归属；客户端每次联防击杀还会上行一条 `367`；
- 2026-12-15 之前 HUD 只读过自战的逐杀表（这一版恒空），联防这份从未实机采样。
  先用日志确认它有没有被填、2 人联防时两位帮助者的击杀在不在、自己当漏怪者观战时有没有，
  再决定记录结构与界面。

## 2. 探针写什么

`app.log` 里的 `[helpkill]` 行：

- **计数变化一行**：`R… state=… pool=… selfRem=… selfAgain=… kills=…`
  - `pool` = 这场联防的漏怪池总数（`enemyCntInTotal`）；
  - `selfRem` = 自己名下还没处理完的（`selfEnemyEscapedRemaining`）；
  - `selfAgain` = 自己名下在联防中再次漏掉的（`selfEnemyEscapedCntInHelpBattleState`）；
  - `kills` = 逐杀列表当前条数。
- **新增击杀一行**：`killedByPlayer=P… attackerInst=… damageSrc=… | owner=P… enemyInst=… enemy=…`
  - `killedByPlayer` = 游戏算的击杀玩家，`owner` = `enemyInfo.uidIndex`（这只怪是谁漏的）；
  - `attackerInst` = 攻击棋子实例，`damageSrc` 原样记（3 = 解不出攻击来源）。
- **离开联防一行**：`结束` + 最终计数。
- 只读新增条目，同一敌人实例只记一次；换一场联防 / 对象换了 / 列表清空重填才重新开始。

`leaks.jsonl`：

- `367` 原样追加，与 `337`（自战漏怪）/ `369`（联防漏怪）同一格式；`367` 的消费暂不接。
- 顺带修正旧诊断 `read_help_chain`：它原先读的是自战计数的字段，现在改为读联防自己的三个计数
  （只影响内存转储里的诊断行，不影响看板）。

## 3. 边界

- 只读：不写游戏内存、不注入、不挂钩子；`367` 仍是本机网卡流量副本的旁路解析。
- 不落 `Records`、不改前端、不改现有漏怪口径（每位玩家的「漏 M」仍来自
  `helpBattleInfo.escapedEnemies` / `HelpBattleData.escapedEnemyInfos`）。
- `killedByPlayer` 可能是回退值：攻击实例解析不出来时，游戏会按敌人所在阵地归属。
  探针同时记 `attackerInst` 与 `damageSrc`，确认后再定哪些击杀算「兜」。

## 4. 验证

- 一局有联防的对局后，在 `app.log` 查 `[helpkill]`：
  - 逐杀条数与 `pool` 的关系；
  - `killedByPlayer` 是否有非自己 / 两位帮助者的击杀；
  - 自己漏怪、观战时是否仍有逐杀记录。
- `leaks.jsonl` 出现 `"id":367` 的行。
- 自动检查：`pnpm type`、`pnpm verify`、`cargo test --lib --manifest-path src-tauri/Cargo.toml`、`pnpm docs:check`。
