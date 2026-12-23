/**
 * 卫戍协议：敌方单位的「模式 × 回合」属性加成。
 *
 * ## 数据优先，PRTS 兜底
 *
 * 活动表本来有两个「模式系数」字段：`difficultyFactorInfo`（难度）与 `modeFactorInfo`（模式类型）。
 * **上一季有具体值**（归档 `.data/archive/autochess-2026-10-14/autochess_enemies.json`）：
 * `{FUNNY:1.0, NORMAL:1.6, HARD:1.7, ABYSS:1.7}` × `{SINGLE:1.25, MULTI:1.25}` —— 两条都是平铺乘数，
 * **不含回合**。本季（act3 下半 V3_1 / 2.8.01 的 V3_1_1）这两个字段在**所有** gamedata 快照里都是空的（`{}` / `null`），
 * 关卡的 `options` / `runes` / `globalBuffs` 里也没有系数（`docs/research/地图_出怪与模式解析.md` §4.1
 * 记过：难度只体现在敌人属性上，系数不在客户端数据里）。
 *
 * 所以本模块走两步：`dataScaleOf()`（数据里有值就用它，`source = "data"`）→ 否则 `enemyScaleOf()`
 * 退回 **PRTS 玩家实测表**（`source = "prts"`）。本季实际走的是后者。
 *
 * ## 兜底那张表从哪来
 *
 * **不是解包数据**，照抄 PRTS 的玩家实测表：
 *
 *   https://prts.wiki/w/卫戍协议：盟约_下半/PRTS盟约记录#属性加成
 *
 * ⚠️ PRTS 自己在表头写着「敌方属性加成情况由用户提供，PRTS无法保证内容的准确性」。因此：
 * - 表里每一格都照抄（含 `1.2⁴×1.08` 这种额外乘子、以及表里留空的格子），**不做平滑、不补数**；
 * - 只有 **攻击力** 与 **生命值** 两行 —— 防御力 / 法术抗性表里没有，因此**不缩放**；
 * - **领袖的生命值不在同一套里**（PRTS 原话：「领袖单位于服务器的生命值加成不受上述加成影响」），
 *   首领的本局生命取自活动表的 `bossInfoDict[].bloodDataDict[mode]`（真数据），见 HUD 详情卡。
 *
 * ⚠️ **2026-11-23 取证之后，这张表只能算「估算」**（`docs/adr/0041` §8）：客户端四层——
 * 活动数据表、关卡 FBO（91 个 `level_act3autochess_*`，`EnemyDbRefs` 全是 `Level: 0`）、
 * 410 个 Lua 热修脚本、以及服务器结构体与 buff 表——**都没有**这张乘区表。
 * 所以 PRTS 来源的倍率在上屏时一律带 `PRTS_ESTIMATE_LABEL`，措辞是「估算」而不是「实机值」。
 *
 * ## 多人·终极：改用**实机实测**的逐回合因子表
 *
 * 游戏真正跑的是**逐回合因子连乘**，不是 `1.2ⁿ`：
 *
 * - 生命：`×1.2 ×1.2 ×1.05 ×1.2 ×1.25 ×1.2 ×1.2 ×1.15 ×1.2 ×1.3 ×1.2 ×1.25 ×1.1 ×1.15 ×1.2`
 * - 攻击：`×1.1 ×1.1 ×1.0 ×1.1 ×1.0 ×1.1 ×1.05 ×1.05 ×1.0 ×1.05 ×1.1 ×1.0 ×1.05 ×1.1 ×1.0`
 *
 * 用 **Q32.32 定点**连乘（与游戏同口径）。这套因子是 2026-12-23 更新后重测的：一局 R1–R15
 * 共 42 种敌人，逐回合中位数与表值偏差 ≤0.01%（生命）/ ≤0.17%（攻击，R15 仅两只）；
 * 累计 R15 = 生命 13.3411 / 攻击 2.1533。改动见 ADR-0242。
 * 其余三档（标准 / 险境 / 绝境）**没有实测**，仍走 PRTS 表。
 * 取证见 `docs/research/第三方项目_ArkFramework与Arknights_timer_可用性.md` §12.5–12.8 与
 * ADR-0041 §11；旧一版（11-26）的 56 条样本留在
 * `scripts/fixtures/autochess_scale_samples_2026-11-26.json`，只作历史对照。
 *
 * ## 表怎么读
 *
 * 两张表（`独立模拟` = 单人 / `同盟模拟` = 多人）× 四档难度，单元格写成 `1.1²×0.7`：
 * 公比 **1.1（攻击）/ 1.2（生命）** 的幂 × 档位系数。所以一格 = `公比 ^ 指数 × 系数 × 额外乘子`。
 * 行是回合（1–14；最后一行 `隐秘` = 第 15 回合的隐藏首领关）。
 *
 * 模式 → (表, 难度) 的对应关系**不是猜的**：活动表 `modeDataDict[].modeDifficulty` 就是
 * 1–4（4 = 终极），单人 20 档按 `modeDifficulty` 落成 1–4 档（1–4 = 标准、5–8 = 险境、
 * 9–14 = 绝境、15–20 = 终极），`mode_single_funny`（极速模拟）是 5、入门协议是 0 —— 两者不在表里。
 */

/** 两张表：单人（独立模拟）/ 多人（同盟模拟） */
export type ScaleTable = "solo" | "multi";
/** 四档难度（表头的 标准 / 险境 / 绝境 / 终极） */
export type ScaleTier = "标准" | "险境" | "绝境" | "终极";

/** 攻击力的公比（表里写作 1.1、1.1² …） */
export const ATK_GROWTH = 1.1;
/** 生命值的公比（表里写作 1.2、1.2² …） */
export const HP_GROWTH = 1.2;

interface TierSpec {
  tier: ScaleTier;
  /** 档位系数（表里乘在幂前面的那个常数：独立 0.7 / 0.7 / 0.8 / 1，同盟 0.8 / 0.8 / 1 / 1） */
  coeff: number;
  /** 逐回合的攻击力公比指数（下标 = 回合 − 1；`null` = 表里这一格留空） */
  atk: (number | null)[];
  /** 逐回合的生命值公比指数 */
  hp: (number | null)[];
  /** 表里在幂之外还多乘一个数的格子（终极生命 r6 / r13–15 的 `×1.08`） */
  hpExtra?: Record<number, number>;
}

/** 表里留空的格子（PRTS 用「无数据」图标表示）写成 `null`，用于对比时更直观 */
const N = null;

/** 独立模拟（单人）：标准 = 规程等级 1–4 */
const SOLO: Record<ScaleTier, TierSpec> = {
  // 标准一列全程 0.7（表里只记到第 9 回合，10 起留空）
  标准: {
    tier: "标准",
    coeff: 0.7,
    atk: [0, 0, 0, 0, 0, 0, 0, 0, 0, N, N, N, N, N, N],
    hp: [0, 0, 0, 0, 0, 0, 0, 0, 0, N, N, N, N, N, N],
  },
  // 险境：1.1ⁿ×0.7 / 1.2ⁿ×0.7，隐秘那一格留空
  险境: {
    tier: "险境",
    coeff: 0.7,
    atk: [0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 3, 4, 5, 5, N],
    hp: [0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 3, 4, 5, 5, N],
  },
  // 绝境：1.1ⁿ×0.8 / 1.2ⁿ×0.8
  绝境: {
    tier: "绝境",
    coeff: 0.8,
    atk: [0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 3, 3, 4, 4, 4],
    hp: [0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 3, 3, 4, 4, 4],
  },
  // 终极：1.1ⁿ / 1.2ⁿ（系数 1）
  终极: {
    tier: "终极",
    coeff: 1,
    atk: [1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 5, 5, 6, 7, 7],
    hp: [1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 5, 5, 6, 7, 7],
  },
};

/** 同盟模拟（多人）：标准 / 险境 / 绝境 / 终极 = 标准 / 险境 / 绝境 / 终极模拟 */
const MULTI: Record<ScaleTier, TierSpec> = {
  标准: {
    tier: "标准",
    coeff: 0.8,
    atk: [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, N],
    hp: [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, N],
  },
  险境: {
    tier: "险境",
    coeff: 0.8,
    atk: [0, 1, 1, 2, 2, 2, 2, 3, 4, 4, 5, 6, 7, 7, N],
    hp: [0, 1, 1, 2, 2, 2, 2, 3, 4, 4, 5, 6, 7, 7, N],
  },
  绝境: {
    tier: "绝境",
    coeff: 1,
    atk: [1, 2, 2, 3, 3, 3, 3, 3, 4, 5, 6, 6, 7, 8, 8],
    hp: [1, 2, 2, 3, 3, 3, 3, 3, 4, 5, 6, 6, 7, 8, 8],
  },
  // 终极的生命那一列有几个 `×1.08`（r6 / r13 / r14 / 隐秘），照抄
  终极: {
    tier: "终极",
    coeff: 1,
    atk: [1, 2, 2, 3, 3, 4, 5, 5, 5, 5, 6, 6, 7, 8, 8],
    hp: [1, 2, 2, 3, 4, 4, 7, 8, 8, 8, 9, 10, 10, 10, 10],
    hpExtra: { 6: 1.08, 13: 1.08, 14: 1.08, 15: 1.08 },
  },
};

/** 回合上限：表目前只到 1–14 + 隐秘（第 15 回合） */
export const SCALE_MAX_ROUND = 15;

// ---------------------------------------------------------------------------
// 实测（多人·终极）：逐回合因子 + Q32.32 定点连乘
// ---------------------------------------------------------------------------

/** 实测的生命因子（下标 = 回合 − 1） */
const MEASURED_HP_FACTORS = [1.2, 1.2, 1.05, 1.2, 1.25, 1.2, 1.2, 1.15, 1.2, 1.3, 1.2, 1.25, 1.1, 1.15, 1.2];
/** 实测的攻击因子（下标 = 回合 − 1） */
const MEASURED_ATK_FACTORS = [1.1, 1.1, 1.0, 1.1, 1.0, 1.1, 1.05, 1.05, 1.0, 1.05, 1.1, 1.0, 1.05, 1.1, 1.0];

/** Q32.32 的一（2³²） */
const FP_ONE = 4294967296;
/** `fp(x) = round(x · 2³²)` —— 与游戏里 `Torappu.FP` 的定点约定一致 */
const fpOf = (x: number): bigint => BigInt(Math.round(x * FP_ONE));
/** 定点乘法：`(a · b) >> 32`（高位截断，和游戏一样） */
const fpMul = (a: bigint, b: bigint): bigint => (a * b) >> 32n;

/** 逐回合连乘成累计倍率；用定点算一遍（和游戏同口径），再转回 number 上屏 */
function cumulativeFactors(factors: number[]): number[] {
  let acc = fpOf(1);
  return factors.map((f) => {
    acc = fpMul(acc, fpOf(f));
    return round6(Number(acc) / FP_ONE);
  });
}

/** 实测：多人·终极 的累计生命倍率（r1…r15） */
const MEASURED_HP = cumulativeFactors(MEASURED_HP_FACTORS);
/** 实测：多人·终极 的累计攻击倍率（r1…r15） */
const MEASURED_ATK = cumulativeFactors(MEASURED_ATK_FACTORS);

/** 模式 id → (表, 难度)。不在表里的模式（入门 / 极速）返回 null。 */
export function scaleTierOf(modeId: string): { table: ScaleTable; tier: ScaleTier } | null {
  if (/^mode_multi_/.test(modeId)) {
    const byTier: Record<string, ScaleTier> = {
      mode_multi_funny: "标准",
      mode_multi_normal: "险境",
      mode_multi_hard: "绝境",
      mode_multi_abyss: "终极",
    };
    const tier = byTier[modeId];
    return tier ? { table: "multi", tier } : null;
  }
  // 单人：`mode_single_1` ~ `_20` 按 modeDifficulty（1–4 / 5–8 / 9–14 / 15–20）落四档；
  // `mode_single_funny`（极速模拟，modeDifficulty = 5）与教学不在表里。
  const m = /^mode_single_(\d+)$/.exec(modeId);
  if (m) {
    const level = Number(m[1]);
    const tier: ScaleTier | null =
      level <= 4 ? "标准" : level <= 8 ? "险境" : level <= 14 ? "绝境" : level <= 20 ? "终极" : null;
    return tier ? { table: "solo", tier } : null;
  }
  return null;
}

/** 一次「模式 × 回合」的加成结果（`atk` / `hp` 是乘在**图鉴值**上的倍率） */
export interface EnemyScale {
  table: ScaleTable;
  tier: ScaleTier;
  /** 回合（`source = "data"` 时是 0：那份数据只给模式系数，不分回合） */
  round: number;
  /** 攻击力倍率 */
  atk: number;
  /** 生命值倍率 */
  hp: number;
  /** 表里这一格是不是空的（空 = 没有实测数据，UI 要说明） */
  blank: boolean;
  /**
   * 系数从哪来：
   * - `data`：活动表的 `difficultyFactorInfo` / `modeFactorInfo`（**上一季有具体值**，本季是空对象）；
   * - `measured`：**实机实测**（多人·终极，逐回合因子 + Q32.32 连乘，见模块头）；
   * - `prts`：以上都没有时，退回 PRTS 的逐回合实测表。
   */
  source: "data" | "measured" | "prts";
}

/**
 * 活动表里那两个「模式系数」字段（上一季的产物）。
 *
 * 上一季（act2，归档 `.data/archive/autochess-2026-10-14/autochess_enemies.json`）里它们是
 * `{FUNNY:1.0, NORMAL:1.6, HARD:1.7, ABYSS:1.7}` 与 `{SINGLE:1.25, MULTI:1.25}` —— 两条都是
 * **平铺的乘数**（难度 × 模式），不含回合。本季（V3_1 / V3_1_1）这两份在所有 gamedata 快照里都是空的
 * （`{}` / `null`），所以 `dataScaleOf()` 本季返回 `null`，HUD 退回 PRTS 表。
 */
export interface ScaleFactors {
  difficultyFactorInfo?: Record<string, number> | null;
  modeFactorInfo?: Record<string, number> | null;
}

/** 档位 → 数据里的难度键（`ActAutoChessModeDifficultyType` 去前缀） */
const DIFFICULTY_KEY: Record<ScaleTier, string> = {
  标准: "FUNNY",
  险境: "NORMAL",
  绝境: "HARD",
  终极: "ABYSS",
};

/**
 * **数据里的**模式系数（优先用）。两个字段缺任一 / 查不到就返回 `null`（调用方再退回 PRTS 表）。
 *
 * 语义按上一季的数据结构直读：`难度系数 × 模式系数`，生命与攻击都乘同一个数（那份数据里没有
 * 分属性的表）。**不分回合** —— 回合那一层本季只能靠 PRTS 表（见模块头）。
 */
export function dataScaleOf(modeId: string, factors: ScaleFactors | null | undefined): EnemyScale | null {
  const hit = scaleTierOf(modeId);
  if (!hit) return null;
  const difficulty = factors?.difficultyFactorInfo?.[DIFFICULTY_KEY[hit.tier]];
  const mode = factors?.modeFactorInfo?.[hit.table === "solo" ? "SINGLE" : "MULTI"];
  if (typeof difficulty !== "number" || typeof mode !== "number") return null;
  if (!Number.isFinite(difficulty) || !Number.isFinite(mode)) return null;
  const mul = round6(difficulty * mode);
  return { table: hit.table, tier: hit.tier, round: 0, atk: mul, hp: mul, blank: false, source: "data" };
}

/**
 * 某个模式、某一回合的敌人数值加成。表里没这一格（或模式不在表里 / 回合越界）→ `null`。
 */
export function enemyScaleOf(modeId: string, round: number): EnemyScale | null {
  const hit = scaleTierOf(modeId);
  if (!hit) return null;
  if (!Number.isFinite(round) || round < 1 || round > SCALE_MAX_ROUND) return null;
  // 多人·终极：走**实机实测**的逐回合因子（PRTS 那张表在这一档是错的，r15 差 2.6 倍）
  if (hit.table === "multi" && hit.tier === "终极") {
    const r = Math.round(round);
    return {
      table: "multi",
      tier: "终极",
      round: r,
      atk: MEASURED_ATK[r - 1],
      hp: MEASURED_HP[r - 1],
      blank: false,
      source: "measured",
    };
  }
  const spec = (hit.table === "solo" ? SOLO : MULTI)[hit.tier];
  const i = Math.round(round) - 1;
  const atkExp = spec.atk[i];
  const hpExp = spec.hp[i];
  if (atkExp === null || atkExp === undefined || hpExp === null || hpExp === undefined) {
    return { table: hit.table, tier: hit.tier, round: Math.round(round), atk: 1, hp: 1, blank: true, source: "prts" };
  }
  const extra = spec.hpExtra?.[Math.round(round)] ?? 1;
  return {
    table: hit.table,
    tier: hit.tier,
    round: Math.round(round),
    atk: round6(ATK_GROWTH ** atkExp * spec.coeff),
    hp: round6(HP_GROWTH ** hpExp * spec.coeff * extra),
    blank: false,
    source: "prts",
  };
}

/** 倍率保留 6 位小数（避免 `2.0736000000000003` 这种上屏） */
function round6(v: number): number {
  return Math.round(v * 1e6) / 1e6;
}

/**
 * **银行家舍入**（round half to even）：`x.5` 落在偶数上，不总是进位。
 *
 * 为什么要它：加成后的生命 / 攻击 = 图鉴值 × 倍率，正好 `.5` 的格子并不少见（白值 15 × 1.1 = 16.5）。
 * `Math.round` 是「.5 一律进」的学校舍入，和游戏/服务端按 IEEE / 银行家舍入的实现会在这些格子上
 * 差 1（`16.5 → 17` vs `16.5 → 16`），而 HUD 的括号里是内存实测值，差 1 就会被当成「表错了」。
 *
 * 规则（对负数同样成立）：取 `floor`，看小数部分；`> .5` 进、`< .5` 舍、`= .5` 取最近的偶数。
 * 例子：`2.5→2`、`3.5→4`、`16.5→16`、`17.5→18`、`-1.5→-2`、`-2.5→-2`。
 */
export function roundHalfEven(v: number): number {
  if (!Number.isFinite(v)) return v;
  const f = Math.floor(v);
  const d = v - f;
  if (d < 0.5) return f;
  if (d > 0.5) return f + 1;
  return f % 2 === 0 ? f : f + 1;
}

/** 上屏口径：PRTS 那张表只能算**估算**（客户端四层都证不出这张乘区表，见 `docs/adr/0041` §8） */
export const PRTS_ESTIMATE_LABEL = "估算（PRTS 表）";
/** 上屏口径：多人·终极这一档是**内存实测**出来的（不再是估算） */
export const MEASURED_LABEL = "实测（内存）";

/**
 * 按来源给口径小字：`measured` → 「实测（内存）」、`prts` → 「估算（PRTS 表）」、`data` → 空（真数据不标）。
 *
 * 为什么要这个函数：HUD 把模式固定成 `mode_multi_abyss`（终极），而这一档 2026-11-26 起走实测表 ——
 * 界面不能再写死「估算（PRTS 表）」，否则是**口径谎报**（数用的是实测，标签却说估算）。
 */
export function scaleSourceLabel(scale: EnemyScale | null): string {
  if (!scale) return PRTS_ESTIMATE_LABEL;
  if (scale.source === "measured") return MEASURED_LABEL;
  if (scale.source === "data") return "";
  return PRTS_ESTIMATE_LABEL;
}

/** 一行人类可读的加成说明：`终极 · 第 8 回合：生命 ×2.87 / 攻击 ×1.95 · 估算（PRTS 表）` */
export function scaleText(scale: EnemyScale | null): string {
  if (!scale) return "";
  if (scale.source === "data") {
    if (scale.blank) return `${scale.tier} · 模式系数：数据里这一档没有值（图鉴值）`;
    return `${scale.tier} · 模式系数（数据）：生命 ×${fmtMul(scale.hp)} / 攻击 ×${fmtMul(scale.atk)}（这份数据不分回合）`;
  }
  if (scale.source === "measured") {
    return `${scale.tier} · 第 ${scale.round} 回合 · ${MEASURED_LABEL}：生命 ×${fmtMul(scale.hp)} / 攻击 ×${fmtMul(scale.atk)}`;
  }
  const head = `${scale.tier} · 第 ${scale.round} 回合`;
  if (scale.blank) return `${head}：这一格没有实测数据（图鉴值）`;
  return `${head} · ${PRTS_ESTIMATE_LABEL}：生命 ×${fmtMul(scale.hp)} / 攻击 ×${fmtMul(scale.atk)}`;
}

/** 倍率上屏口径：≤ 2 位小数、去掉多余的 0（`1.728 → 1.73`、`1 → 1`） */
export function fmtMul(v: number): string {
  return String(Math.round(v * 100) / 100);
}

/**
 * 卡面上的大数简化：`23166 → 2.32w`（万位起才缩，万位以下原样）。
 *
 * 为什么只给悬赏卡用（用户 2026-12-06：「如果生命显示不全，可以用 2.32w 这种简化表示」）：
 * 悬赏卡是**三列**（每张 92 宽、四维每格 39），五位数的生命放不下 —— 出怪卡是两列（140），
 * 同一只怪在那里仍写原值。所以这是**版面口径**，不是数据口径：精确值在悬停里给。
 *
 * 位数按量级收，保证最长 5 个字符：
 *   `2.32w`（< 10 万）· `12.3w`（10 万起一位小数）· `650w`（百万起取整）。
 */
export function compactStat(v: number): string {
  if (!Number.isFinite(v)) return "—";
  const n = Math.round(v);
  if (Math.abs(n) < 10_000) return String(n);
  const w = n / 10_000;
  const digits = Math.abs(w) < 10 ? 2 : Math.abs(w) < 100 ? 1 : 0;
  return `${String(Number(w.toFixed(digits)))}w`;
}

/**
 * 关卡对某只敌人四维的**静态覆盖**（`enemyDbRefs[].overwrittenData.attributes`）。
 *
 * 值就是白值本身，不是倍率：先换掉这一格，再乘上 `EnemyScale`。表在 `src/enemyOverrides.ts`
 * （数据来源与实测交叉验证见那边）。缺字段 = 这一格不覆盖。
 */
export interface StatOverride {
  hp?: number;
  atk?: number;
  def?: number;
  res?: number;
}

/**
 * 按倍率缩放图鉴四维：生命 / 攻击缩放，防御 / 法抗**不动**（表里没有这两行）。
 *
 * 舍入用**银行家算法**（`roundHalfEven`，见上）：正好 `.5` 的格子按偶数取，而不是一律进位。
 * 这条口径要和游戏 / 服务端一致 —— 差 1 会被 debug 括号里的内存实测值抓到。
 *
 * `over` 是关卡 / 模式对四维的静态覆盖（ADR-0205）：**先覆盖白值、再乘倍率**。
 * 顺序反了就会把覆盖当倍率乘（队长 24000 会变成 24000 × 10.3637 × 2.4）。
 */
export function scaledStats(
  lv: { maxHp: number; atk: number; def: number; magicResistance: number } | null | undefined,
  scale: EnemyScale | null,
  over?: StatOverride | null,
): { hp: number; atk: number; def: number; res: number } | null {
  if (!lv) return null;
  const baseHp = over?.hp ?? lv.maxHp;
  const baseAtk = over?.atk ?? lv.atk;
  const baseDef = over?.def ?? lv.def;
  const baseRes = over?.res ?? lv.magicResistance;
  const hp = scale && !scale.blank ? baseHp * scale.hp : baseHp;
  const atk = scale && !scale.blank ? baseAtk * scale.atk : baseAtk;
  return {
    hp: roundHalfEven(hp),
    atk: roundHalfEven(atk),
    def: roundHalfEven(baseDef),
    res: roundHalfEven(baseRes),
  };
}
