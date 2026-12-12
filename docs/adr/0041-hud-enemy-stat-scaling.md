# ADR-0041 HUD 的敌人数值 = 「模式 × 回合」加成后（表只有攻击与生命）

> **决定**：悬赏卡 / 详情卡四维 = 图鉴白值 × 模式系数 × 回合系数。乘区优先取活动表（`source = "data"`），为空时退回 PRTS 逐回合表并标「估算（PRTS 表）」（`source = "prts"`）；多人·终极用实机实测因子（`source = "measured"`）。防御 / 法抗不缩放。

- 相关：ADR-0037 §6b / §6d · ADR-0040 · ADR-0034 · ADR-0027
- 代码：`src/autochessScale.ts` · `HudApp.vue::roundScale / scaleHint / detailAttrs / detailScaleText / bossBloodOf` · `mapModel.ts::MODE_LABELS / modeLabelOf` · `EnemyTab.vue` / `BossDetailModal.vue` · `scripts/verify_hud.mjs`

## 1. 两张系数表：数据里有，本季为空

图鉴四维是白值；实机里敌人被模式（标准 / 险境 / 绝境 / 终极）与回合数各乘一遍。上一季（act2）归档 `.data/archive/autochess-2026-10-14/autochess_enemies.json` 里有具体值：

| 字段 | 上一季 | 本季（act3 下半 V3_1） |
|---|---|---|
| `difficultyFactorInfo` | `{FUNNY:1.0, NORMAL:1.6, HARD:1.7, ABYSS:1.7}` | `{}` / `null` |
| `modeFactorInfo` | `{SINGLE:1.25, MULTI:1.25}` | `{}` / `null` |

两条都是平铺乘数（难度 × 模式类型），不含回合。上一季首领血池（`bloodPoint*`）与它们对不上（`boss_1` 是 1 : 2.73 : 7.27 : 14.55）→ 系数乘普通敌人，首领另有一套。

本季两字段为空：11 份 gamedata 快照、完整镜像 `ArknightsGameData`、10 月归档里这两个字段全是 `{}` / `[]` / `null`，活动表其余位置无逐回合系数。

| 字段 | 本季 | 说明 |
|---|---|---|
| `difficultyFactorInfo` | `{}` | 难度系数块 |
| `modeFactorInfo` | `{}` | 模式类型系数块 |
| `modeDataDict[].factor` | 1 / 1.2 / 1.35 / 1.5 | 奖励倍率（`ActAutoChessModeRewardModel.factor`），不是敌人数值 |
| 关卡 `options` / `runes` / `globalBuffs` | 无系数 | 关卡文件里没有敌人属性倍率 |
| `enemyDbRefs[].level` | 全 0 | 按 level 0（图鉴白值）建敌人 |

内核因此「数据优先、PRTS 兜底」：

| 顺序 | 判定 | 来源标记 | 本季实际 |
|---|---|---|---|
| ① `dataScaleOf()` | `difficultyFactorInfo[难度] × modeFactorInfo[模式]` 都查得到 | `source = "data"` | 用不上（字段为空） |
| ② `enemyScaleOf()` | PRTS 逐回合表（攻击 1.1ⁿ / 生命 1.2ⁿ × 档位系数） | `source = "prts"` | 走这条 |

字段被填回活动表（或热更给出）时自动切数据，小字写「模式系数（数据）」。

逐回合那层本季只能来自 PRTS：上一季靠敌方战术（强韧指令「最大生命 +(7% × 当前回合数)」、进攻指令「攻击 +(5% × 回合数)」），本季关卡里没有 `globalBuffs` / `runes`。

兜底表照抄 PRTS 玩家实测表：<https://prts.wiki/w/卫戍协议：盟约_下半/PRTS盟约记录#属性加成>。PRTS 表头写明「敌方属性加成情况由用户提供，PRTS无法保证内容的准确性」。三条纪律：

1. 一格不改：留空格子返回 `blank`、界面写「没有实测数据」，不补数、不平滑；
2. 只缩放攻击 / 生命两行；防御 / 法抗不缩（表里没有）；
3. 出处写在 `src/autochessScale.ts` 模块注释，换数只改该文件的 `SOLO` / `MULTI` 两张表。

## 2. 表怎么读，模式怎么落档

单元格 `1.1²×0.7` = 公比 ^ 指数 × 档位系数（攻击公比 1.1 / 生命公比 1.2）；行是回合 1–14 加一行 `隐秘`（= 第 15 回合隐藏首领关）；两张表：独立模拟（单人）/ 同盟模拟（多人）。

模式落档用活动表 `modeDataDict[].modeDifficulty`（1–4，4 = 终极）：

| 表 | 标准 | 险境 | 绝境 | 终极 |
|---|---|---|---|---|
| 同盟模拟 | `mode_multi_funny` | `mode_multi_normal` | `mode_multi_hard` | `mode_multi_abyss` |
| 独立模拟 | `mode_single_1`~`_4` | `_5`~`_8` | `_9`~`_14` | `_15`~`_20` |

`mode_single_funny`（极速模拟，`modeDifficulty` = 5）与入门协议不在表里 → `enemyScaleOf()` 返回 `null`，界面按白值显示并说明。HUD 固定 `mode_multi_abyss`（终极模拟），拿终极那一列：攻击 `1.1ⁿ`、生命 `1.2ⁿ`（r6 / r13–15 另有 `×1.08`，表里原样就有）。

## 3. 三个数值口径

| 位置 | 口径 | 为什么 |
|---|---|---|
| 悬赏卡 / 详情卡四维 | 加成后 `scaledStats`；PRTS 来源标「估算（PRTS 表）」 | 悬停写 `图鉴 ×倍数 · 估算（PRTS 表）`；客户端四层证不出这张表（§8） |
| 领袖详情卡生命 | `bossInfoDict[].bloodDataDict[mode]` | 真数据（终极 = 图鉴 13.889 倍）；领袖生命不受加成表影响，只有攻击照乘 |
| 有效战力 / 只数 | 白值 `enemyEffectivePower` | ADR-0037 §6b 的 8/5/3 用白值对上；叠上加成反而对不上场上只数 |

首领生命是数据不是公式：本季 16 个 `boss_N` 每人一套 `bloodDataDict`，按模式 1 : 3.3333 : 8.3333 : 13.8889（标准 : 险境 : 绝境 : 终极），单人 20 档一条阶梯（`boss_1`：283680 / 945600 / 2364000 / 3940000，图鉴值 600000）。

## 4. 模式名与领袖生命的取数

本季 `mode_multi_abyss` 是终极模拟、`mode_multi_hard` 才是绝境；单人 `mode_single_normal/hard/abyss` 已改为 `mode_single_1`~`_20` 规程等级。取名走活动表 `modeDataDict[].name`，`MODE_LABELS` 只做旧 id 兜底（`modeLabelOf`），HUD 头部据此显示「终极模拟」。

`Boss` 的四档生命读 `bloodDataDict[mode_multi_*]`（`EnemyTab.vue` / `BossDetailModal.vue`）；旧字段 `bloodPoint / …Normal / …Hard / …Abyss` 本季不存在。

## 5. 已知边界

- 可靠性就是 PRTS 的水平（玩家实测）：终极生命列 r6 → r7 有 `1.2⁴×1.08 → 1.2⁷` 的跳变，r13 起多 `×1.08`，照抄没动。界面写出倍数（悬赏候选底下、详情卡小字），可疑时能一眼对到表。
- 无防御 / 法抗加成数据 → 这两个数永远是白值（首领也只乘攻击，PRTS 的排除项只提生命），界面明写「不在加成表里」。
- 不做模式选择：固定 `mode_multi_abyss`；换模式要先加控件（`levelForRound` 与 `roundScale` 跟着走）。
- 移动速度：PRTS 另有「终极模拟从第 3 回合起全体敌人移速 115%」，与四维无关，不做。

## 6. 回归门

`node scripts/verify_hud.mjs` 钉住两组：

- 内核与接线：12 个模式 id 落档、终极四档逐回合倍率（r1 / r4 / r8 / r13 / r14 / r15，含 `×1.08`）、绝境与标准两列不同、留空格子 `blank`、越界与无表返回 `null`、`scaledStats` 只动生命 / 攻击、模块里必须写着「PRTS 玩家实测表 / 不是解包数据」；`roundScale` = `dataScaleOf(...) ?? enemyScaleOf(MODE_ID, round)`、四维走 `scaledStats`、首领生命走 `bloodDataDict[MODE_ID]`、口径小字在、有效战力仍标「图鉴值」；
- 数据优先与取证门：上一季真实系数（`{FUNNY:1.0, NORMAL:1.6, HARD:1.7, ABYSS:1.7}` × `{SINGLE:1.25, MULTI:1.25}`）喂 `dataScaleOf()` → 终极 = 1.7 × 1.25 = 2.125、`source = "data"`、不分回合；本季空字段 → `null`，文案含「模式系数（数据）」；`boss_1` 的 3940000 / 283680 与 13.889 倍对得上；`scripts/extract_lua.py` 里「LZ4AK 注册 + `.lua` 筛选 + 128 字节头 + AES-CBC + `MASK_V2`」五个关键点在、取证记录含「410 / 251,688 / 91 / `Level: 0` + `UseDb`」、§8 写着「客户端四层」。

## 7. 本地符号表

仓库里的 `dump.cs` / `symbols.tsv` 是旧构建产物，与本机 `GameAssembly.dll`（2.7.91）错位，RVA 不能直接反汇编。可用符号表由自写 metadata 解析器 + `Il2CppCodeGenModule` 的 methodPointers 生成，给出 251,688 个「VA → 方法名」。

## 8. 符号打通后：Lua / 关卡 / 协议三层都没有乘区

### 8.1 xLua 热修桥

`AutoChessGameMode.PreprocessEnemy` 的共享实现里 `call` 的全是 `XLua.LuaDLL.Lua.lua_pcall` 之类 —— 这是 xLua 热修桥，不是「对局逻辑在 Lua 里」。标了 `[Hotfix]` 的方法机器码开头都是「查 `xlua` 热修标志 → 有就跳 `DelegateBridge.__Gen_Delegate_ImpNN`」，只说明该方法可被 Lua 改写。

### 8.2 Lua 层：410 个脚本，没有一条数值逻辑

- `Bundles/anon` 下 42 个匿名包只有 `634fa47cafb72e547a4d13e13bf44e99.bin` 含 `.lua`，共 410 个 TextAsset；包是 LZ4AK 压缩（flag=3），内容物为 128 字节 RSA 头 + AES-128-CBC（key = `MASK_V2[:16]`，iv = `MASK_V2[16:]` XOR 首块），解出明文 Lua；
- 逐条查：`difficultyFactor` / `modeFactor` 命中 0；`PreprocessEnemy` / `_DoLoadEnemy` / `LoadEnemy` 命中 0；`attributes` / `maxHp` / `atk` / `def` 命中 0；
- 43 条热修目标（`self:Fix_ex(...)`）都是 UI 与局内流程（OB 观战索引、HUD 模型、黑层、招募保底提示、`Enemy.Spawn` 只改 `mapLayer`…），没有一条碰敌人数值。

可复现：`python scripts/extract_lua.py --out .data/lua`。

### 8.3 关卡层：`EnemyDbRefs` 全是 `Level: 0`

客户端有 91 个 `level_act3autochess_*`（128 字节头 + FlatBuffers，用 `prts___levels` schema 解）：

- 587 条 `EnemyDbRefs`，`Level` 只有 `0`、`UseDb` 全为 `true` → 敌人属性就是图鉴白值；
- 17 条带 `OverwrittenData`，都是静态覆盖（`enemy_1521_dslily` Atk 480 / Def 500、`enemy_9033_acdeer` Atk 650 / Def 500），且大部分字段 `m_defined: false`；
- `_S` 变体（`h07_01` vs `h07_01_S`）逐字段 diff 只差路线 / 检查点 / RouteIndex；
- `Waves[].Fragments[].Actions` 的 `AutoDisplayEnemyInfo` 只有 `Key` / `Count` / `RouteIndex` 这类编成信息。

### 8.4 协议层与 buff 层：也没有

- `AutoChessBattleRoundEnemyInfo` = `{enemyType, enemyKey, actionIndex, count, round}`；`AutoChessSelfBattleEnemyInfo` = `{enemyId, actionIndex, instIdList}`；`AutoChessBattleEffectEnemyInfo` = `{effectInstId, enemyId, count}` —— 一个数值字段都没有；
- `buff_template_data` 里 317 个 chess 相关 buff，没有「按模式 / 难度给全体敌人加属性」的条目（唯一命中的 `act2autochess_gar_eff_ab_damageScaleByBond` 是单卡羁绊增益）。

### 8.5 结论

客户端四层（数据表 / 关卡 FBO / Lua 脚本 / 协议与 buff）都没有「模式 × 回合」乘区 → 加成后数值不可由本地数据推出，PRTS 表也无法用客户端证据校验。

### 8.6 口径：估算

- `src/autochessScale.ts` 导出 `PRTS_ESTIMATE_LABEL = "估算（PRTS 表）"`；`scaleText()` 在 `source = "prts"` 时把它放在回合之后、倍率之前（`终极 · 第 8 回合 · 估算（PRTS 表）：生命 ×2.87 / 攻击 ×1.95`）；`source = "data"` 不拼；
- HUD 三处带：悬赏候选底下 `scaleHint`、悬赏卡四维悬停（`图鉴 N × 1.44 · 估算（PRTS 表）`）、详情卡悬停与口径行（首领 `攻击 ×1.44 · 估算（PRTS 表）`）；
- 回归断言：`PRTS_ESTIMATE_LABEL` 导出、`scaleText(prts)` 含它、`scaleText(data)` 不含、`HudApp.vue` 至少 4 处引用。

`dataScaleOf()` 优先：字段回填活动表后自动接管、不再标估算，代码不用改。

## 9. 多人·终极用实机实测表

从内存读出运行时四维（`Attributes.m_cachedData`，Q32.32）后，56 条样本对出来：真正跑的是逐回合因子连乘，不是 `1.2ⁿ`：

| 回合 | 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 | 9 | 10 | 11 | 12 | 13 | 14 | 15 |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| 生命因子 | 1.2 | 1.2 | 1.0 | 1.2 | **1.3** | 1.2 | 1.2 | 1.2 | **1.25** | **1.3** | 1.2 | **1.3** | **1.04** | 1.2 | **1.3** |
| 攻击因子 | 1.1 | 1.1 | 1.0 | 1.1 | 1.0 | 1.1 | 1.1 | 1.1 | 1.0 | 1.0 | 1.1 | 1.0 | 1.0 | 1.1 | 1.0 |

- Q32.32 定点连乘（`fp(x)=round(x·2³²)`、`mul=(a·b)>>32`），与实测中位数差 ≤0.008 %（生命）/ ≤0.13 %（攻击）；r15 生命累计 15.964919，PRTS 表给 6.19 —— 差 2.6 倍；
- `enemyScaleOf("mode_multi_abyss", r)` 返回 `source = "measured"`，`scaleText()` 写「实测（内存）」，HUD 小字走 `scaleSourceLabel()`；标准 / 险境 / 绝境仍未实测，继续走 PRTS 表并标估算；
- 回归 `node scripts/verify_hud.mjs` 独立断言，fixture `scripts/fixtures/autochess_scale_samples_2026-11-26.json`（15 回合中位数 + 56 条原始样本）；取证 `docs/research/第三方项目_ArkFramework与Arknights_timer_可用性.md` §12.5–12.7。

注意：同一敌人不同回合生成取不同倍率（对象保留生成回合的累计值）→ 按当前回合查表只对本回合新生成单位成立，场上残留对象按自己的生成回合算。

## 10. 舍入与复核（2026-12-02）

- **舍入用银行家算法**（`autochessScale.ts::roundHalfEven`）：正好 `.5` 的格子按偶数取 ——
  `2.5→2`、`3.5→4`、`16.5→16`、`-2.5→-2`，不是 `Math.round` 的「.5 一律进」。
  加成后的生命 / 攻击 = 图鉴值 × 倍率，`15×1.1=16.5` 这类格子并不少见；差 1 会被 debug 括号里的
  内存实测值当成「表错了」。防御 / 法抗同样走这个舍入（它们不缩放，只是取整）。
- **采集自动**：HUD（发行版也算）启动即起采样线程（ADR-0058 §11），战斗里每 2.5 s 把本回合
  新出现的四维追加到 `%APPDATA%\...\enemy-stats\match-<seed>.jsonl` —— 不用手动开脚本，也不用 dev 构建。
  `scripts/collect_enemy_stats.mjs` 只留作现场盯拍（dev + CDP）的诊断工具。
- **对表**：`scripts/verify_enemy_scale.mjs`（`pnpm verify:enemy-scale`），默认读 `enemy-stats/` 里最新一份；
  图鉴 level 0 白值 × `enemyScaleOf()`（与应用同一份代码、同一套银行家舍入）得预测，按 (回合, 敌人)
  和实测比，输出逐回合实测倍率**中位数** vs 表值。
- **判据**：逐回合中位数偏差 ≤1% 视为表仍成立；单条偏大先排除特殊敌人 / 悬赏额外倍率
  （中位数就是为这个抗的）。`--strict` 只在中位数偏离或图鉴缺 id 时失败。

## 11. 12-02 更新后重测（2026-12-02）

用自动落盘的干净样本（`enemy-stats/match-890382713.jsonl`，74 条 / 61 个对象，每行带 `ptr`；按 `ptr` 取首见那一条，丢掉未缩放对象（比值恰为 1.0）与异常值）重算「按生成回合的累计倍率」：

| 回合 | 对象数 | 实测生命累计 | 实测攻击累计 | 生命步进 | 攻击步进 |
|---|---|---|---|---|---|
| 1 | 1 | 1.2000 | 1.1000 | 1.20 | 1.10 |
| 2 | 1 | 1.4400 | 1.2097 | 1.20 | 1.10 |
| 3 | 4 | 1.5552 | 1.2102 | **1.08** | 1.00 |
| 4 | 5 | 1.8663 | 1.3308 | 1.20 | 1.10 |
| 5 | 2 | 2.2400 | 1.3318 | 1.20 | 1.00 |
| 6 | 5 | 2.6874 | 1.4650 | 1.20 | 1.10 |
| 7 | 5 | 3.2253 | 1.4636 | 1.20 | **1.00** |
| 8 | 4 | 3.4827 | 1.4641 | **1.08** | **1.00** |
| 9 | 4 | 4.3534 | 1.4640 | 1.25 | 1.00 |
| 10 | 5 | 5.4420 | 1.6100 | 1.25 | **1.10** |
| 11 | 6 | 6.5304 | 1.7707 | 1.20 | 1.10 |
| 12 | 5 | 7.8360 | 1.7706 | 1.20 | 1.00 |
| 13 | 4 | 9.0117 | 1.9500 | **1.15** | **1.10** |
| 14 | 1 | 10.3636 | 2.1438 | 1.15 | 1.10 |
| 15 | 7 | 11.1936 | 2.1429 | **1.08** | 1.00 |

同一回合内不同敌人共用同一组倍率（每回合 4~7 只、彼此差 <1%）—— 说明差异是**回合级因子**，不是每只敌人各自的基数（这一点推翻同日早先「基数口径不齐」的猜测：`enemy_9028_acfncb` 攻击 = 610×2.1436 = 1307 只是巧合，它来自关卡 `OverwrittenData` 覆盖值）。

与 §9 那张表（11-26，56 条样本）相比：

| | 11-26 | 12-02 | 差异 |
|---|---|---|---|
| 生命 R15 累计 | 15.9649 | **11.1936** | −30% |
| 攻击 R15 累计 | 2.1436 | 2.1429 | ≈0（终值一样，中段错位） |
| 生命步进 | R3 1.0 / R5 1.3 / R13 1.04 / R15 1.3 | R3 1.08 / R5 1.2 / R13 1.15 / R15 1.08 | 全段不同 |
| 攻击 ×1.1 的回合 | 1,2,4,6,7,8,11,14 | 1,2,4,6,10,11,13,14 | 中段整体后移 |

**决定（2026-12-02 晚，用户「现在就按新表替换」）**：`MEASURED_*_FACTORS` 换成这一张：

```
生命 ×1.2 ×1.2 ×1.08 ×1.2 ×1.2 ×1.2 ×1.2 ×1.08 ×1.25 ×1.25 ×1.2 ×1.2 ×1.15 ×1.15 ×1.08
攻击 ×1.1 ×1.1 ×1.0  ×1.1 ×1.0 ×1.1 ×1.0  ×1.0  ×1.0  ×1.1  ×1.1 ×1.0 ×1.1  ×1.1  ×1.0
```

Q32.32 连乘后与建表那局（`match-890382713`）的实测中位数最大偏差 0.023%（生命）/ 0.066%（攻击）。
11-26 那版（§9）降级为历史对照：它的 56 条样本在 arknights_actool 仓的
`scripts/fixtures/autochess_scale_samples_2026-11-26.json`，本节的中位数留在本仓
`scripts/fixtures/autochess_scale_samples_2026-12-02.json`。

**独立复现**：21:2x 那局（`match-1822824013`，105 条 / 去重 55 条，与新表来自不同一局）
逐回合中位数 **15/15 与表一致**，最大偏差 0.11%（攻击 R5）。三条单条异常都不影响中位数：

| 样本 | 现象 | 判读 |
|---|---|---|
| `enemy_9033_acdeer` R14 | 生命 +975% | 首领/特殊单位自带倍率，按 §9 尾注单独处理 |
| `enemy_1226_dklord_2` R12 | 生命吻合、攻击 −20.8% | 该单位攻击有独立规则 |
| `enemy_1425_lrcmra_2` R3 | 生命 +124%（87072） | 上一局残留对象，首见回合被贴到 R3；同回合 6 只取中位数不受影响 |

**同日的采样口径修正**见 ADR-0058 §12（判据回到「指针首见回合」+ 每行带 `ptr`）；本节的表就是在修正后的口径下算出来的。