/**
 * 卫戍协议：**关卡对敌人四维的静态覆盖**（`enemyDbRefs[].overwrittenData.attributes`）。
 *
 * ## 为什么要有这张表
 *
 * `enemies.json` 的 `levels[0]` 是 `enemy_database` 的图鉴白值，而卫戍协议在**关卡层**改过几只敌人的
 * 四维：同一个 `enemy_1111_ucommd_2`，图鉴写 10000 生命，`h07_08` / `h08_04` 的 ref 把它覆盖成 24000。
 * 之前 HUD 只算「图鉴 × 回合倍率」，于是卡面在这几只上系统性偏（队长生命低 2.4 倍、萨卡兹子裔攻击高
 * 11%~33%），而 `[enemy-stat]` 日志还会把它们当成「和图鉴对不上」反复报。
 *
 * ## 数据从哪来（2026-12-14 取证，本机完整 gamedata）
 *
 * ① **模式级 7 条**：`levels/activities/act3autochess/level_autochess_enemy_data.json`
 *    （mapModel 里 role 写作「数据模板」的那张关卡，`enemyDbRefs[].overwrittenData.attributes`）：
 *    `enemy_1362_dfat` atk 900、`_dfat_2` atk 1100、`enemy_1226_dklord` atk 800、`_dklord_2` atk 950、
 *    `enemy_10067_ftsjc` atk 400、`enemy_1439_dslntf` atk 400、`enemy_10163_mnctur_2` hp 28000 / atk 1200。
 * ② **关卡级 17 条**：`level_act3autochess_h07_* / h08_* / tr04` 的 ref 覆盖 ——
 *    其中与实机有关的头一条是 `h07_08` / `h08_04` 把`乌萨斯突击者队长` 生命覆盖成 24000。
 *
 * 与实测的交叉验证（2026-12-14 三局 / 12 份 `enemy-stats/*.jsonl`）：
 * 覆盖后的「白值 × 回合倍率」与内存读数**逐位相同** —— `ftsjc` 400、`dfat` 900、`dfat_2` 1100、
 * `dklord` 800、`dklord_2` 950、`ucommd_2` 24000×10.3637 = 248,729（实机 248,731）。
 *
 * ## 口径
 *
 * - 覆盖值就是**白值**：先把这四格换掉，再乘 `enemyScaleOf()` 的回合倍率（不是乘在倍率后面）；
 * - 只覆盖**生命 / 攻击 / 防御 / 法抗**四格；移速 / 攻击间隔 / 阻挡数这些不在这套读数里，不复制
 *   （`h07_11` 的 `enemy_2124_dyjsfg` 还带 `blockVolume = 2`，HUD 不上屏阻挡数，故不建字段）；
 * - **首领生命仍取 `bloodDataDict`**（比覆盖值更权威），覆盖表里也没有首领；
 * - 关卡级优先于模式级（本季两者没有重叠，优先级只是把语义钉住）；同一关有 `_s` 变体时先查
 *   `_s`、没有再退回本体 —— `h07_06` 与 `h07_06_s` 的 `aclionk` 在数据里**本来就不同**
 *   （150000 / 15000），这里不替游戏挑一个，各按各的关查。
 *
 * ## 深浅
 *
 * 表是「游戏数据里怎么写」的**抄写**，不是拟合：改数只改本文件；`scripts/verify_hud.mjs` 钉住
 * 模式级 7 条、队长 24000、以及「覆盖在倍率之前」这条接线。
 */

import type { StatOverride } from "./autochessScale";

/** 四格覆盖值（形状定义在 `autochessScale`，`scaledStats` 直接吃它） */
export type { StatOverride };

/** 一次查表的结果：覆盖值 + 它从哪来（界面要标「覆盖」并写清是哪一层的覆盖） */
export interface EnemyOverride {
  stats: StatOverride;
  /** `level` = 关卡 ref 的 `overwrittenData`；`mode` = 卫戍「敌人数值」关卡的 ref */
  from: "level" | "mode";
  /** `from = "level"` 时的关卡 id（`level_act3autochess_h07_08`）；模式级为 `null` */
  levelId: string | null;
}

/**
 * 模式级覆盖（`level_autochess_enemy_data.json` 的 7 条 ref）。
 *
 * 这 7 只都是**特训敌人**的同族：`dfat` / `dklord` 是「复苏」，`ftsjc` / `dslntf` 是「元素」，
 * 它们的攻击在卫戍里被单独下调（900 / 1100 / 800 / 950 / 400），生命不动。
 */
const MODE_OVERRIDES: Record<string, StatOverride> = {
  // 复苏系：攻击比图鉴低 —— 这四只在关卡数据里就是这么写的
  enemy_1362_dfat: { atk: 900 },
  enemy_1362_dfat_2: { atk: 1100 },
  enemy_1226_dklord: { atk: 800 },
  enemy_1226_dklord_2: { atk: 950 },
  // 元素系
  enemy_10067_ftsjc: { atk: 400 },
  enemy_1439_dslntf: { atk: 400 },
  // 这一只连生命一起改（图鉴 44000 → 28000）
  enemy_10163_mnctur_2: { hp: 28000, atk: 1200 },
};

/**
 * 关卡级覆盖，键是关卡短 id（`level_act3autochess_h07_08` → `h07_08`）。
 *
 * `_s` 变体单独一条：`h07_06` 与 `h07_06_s` 的 `aclionk` 生命在数据里不同，不能合并。
 */
const LEVEL_OVERRIDES: Record<string, Record<string, StatOverride>> = {
  // 最终首领关（回合 14）
  h07_02: { enemy_1430_lrrook: { hp: 60000 } },
  h07_02_s: { enemy_1430_lrrook: { hp: 60000 } },
  h07_04: { enemy_1521_dslily: { atk: 480, res: 40 } },
  h07_04_s: { enemy_1521_dslily: { atk: 480, res: 40 } },
  h07_06: { enemy_9032_aclionk: { hp: 150000 } },
  // ⚠️ 与本体差 10 倍：游戏数据里两条 ref 就是这么写的，照抄不猜
  h07_06_s: { enemy_9032_aclionk: { hp: 15000 } },
  h07_07: { enemy_9033_acdeer: { atk: 650, def: 500, res: 35 } },
  h07_07_s: { enemy_9033_acdeer: { atk: 650, def: 500, res: 35 } },
  // 这一条就是「队长生命 ×2.4」的来源（实测 248,731 = 24000 × R14 累计）
  h07_08: { enemy_1111_ucommd_2: { hp: 24000 } },
  h07_08_s: { enemy_1111_ucommd_2: { hp: 24000 } },
  h07_11: { enemy_2124_dyjsfg: { atk: 655 } },
  h07_11_s: { enemy_2124_dyjsfg: { atk: 655 } },
  // 隐藏首领关（回合 15）
  h08_04: {
    enemy_9028_acfncb: { hp: 6000, atk: 610 },
    enemy_1111_ucommd_2: { hp: 24000 },
  },
  h08_04_s: {
    enemy_9028_acfncb: { hp: 6000, atk: 610 },
    enemy_1111_ucommd_2: { hp: 24000 },
  },
  // 教学关：同一只 `acdeer` 在 tr04 是另一套数（hp 30000 / atk 300）
  tr04: { enemy_9033_acdeer: { hp: 30000, atk: 300, def: 200, res: 20 } },
};

/** `level_act3autochess_h07_08` → `h07_08`；其它前缀原样去掉 `level_` / `act<N>autochess_`
 *  （`mapModel.normalizeLevelRef` 给的是小写 id，这里再小写一次，免得上游哪天换成大写） */
export function levelKeyOf(levelId: string | null | undefined): string {
  if (!levelId) return "";
  return levelId
    .split("/")
    .pop()!
    .toLowerCase()
    .replace(/^level_/, "")
    .replace(/^act\d*autochess_/, "");
}

/**
 * 查某只敌人在某个关卡下的覆盖值；没有就 `null`（调用方直接用图鉴值）。
 *
 * 关卡可以是 `null`（图鉴页 / 还没认出战场）—— 那时只有模式级覆盖生效。
 */
export function enemyOverrideOf(enemyId: string, levelId?: string | null): EnemyOverride | null {
  const key = levelKeyOf(levelId);
  if (key) {
    const byLevel = LEVEL_OVERRIDES[key];
    const hit = byLevel?.[enemyId];
    if (hit) return { stats: hit, from: "level", levelId: levelId ?? null };
  }
  const mode = MODE_OVERRIDES[enemyId];
  if (mode) return { stats: mode, from: "mode", levelId: null };
  return null;
}

/** 覆盖来源的人话：`关卡 h07_08` / `模式级` —— 卡面悬停与详情卡共用一份口径 */
export function overrideSourceText(o: EnemyOverride | null): string {
  if (!o) return "";
  return o.from === "level" ? `关卡 ${levelKeyOf(o.levelId)}` : "模式级";
}

/** 一份覆盖里到底改了哪几格：`生命 24000 / 攻击 900`（顺序固定，界面与悬停共用） */
export function overrideCellsText(o: EnemyOverride | null): string {
  if (!o) return "";
  const parts: string[] = [];
  if (o.stats.hp !== undefined) parts.push(`生命 ${o.stats.hp}`);
  if (o.stats.atk !== undefined) parts.push(`攻击 ${o.stats.atk}`);
  if (o.stats.def !== undefined) parts.push(`防御 ${o.stats.def}`);
  if (o.stats.res !== undefined) parts.push(`法抗 ${o.stats.res}`);
  return parts.join(" / ");
}

/** 悬停里那一行：`覆盖：生命 24000（关卡 h07_08）` */
export function overrideTipText(o: EnemyOverride | null): string {
  if (!o) return "";
  return `覆盖：${overrideCellsText(o)}（${overrideSourceText(o)}）`;
}

/** 界面上的那枚小标（用户 2026-12-14：「UI 上对应部分需要标注出『覆盖』」） */
export const OVERRIDE_BADGE = "覆盖";
