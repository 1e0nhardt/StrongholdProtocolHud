// 敌人图鉴的**展示口径**：游戏枚举值 → 中文，以及「一个敌人 / 一个级别」的取数与格式化。
//
// 这些标签刻意放在前端而不是数据产物里：产物存的是游戏原始枚举（`MELEE` / `WALK` / `infection`），
// 中文名随 PRTS 口径变化时只改这一个文件，不必重跑数据管线。

import type { EnemyDetail, EnemyImmunity, EnemyLevel } from "./dataTypes";

/** 地位级别（`levelType`）。游戏枚举是 NORMAL / ELITE / BOSS。 */
export const LEVEL_TYPE_LABEL: Record<string, string> = {
  NORMAL: "普通",
  ELITE: "精英",
  BOSS: "领袖",
};

/** 攻击方式（`applyWay`）。PRTS 的「不攻击」对应 NONE，`ALL` 是既能近战也能远程。 */
export const APPLY_WAY_LABEL: Record<string, string> = {
  MELEE: "近战",
  RANGED: "远程",
  ALL: "近战&远程",
  NONE: "不攻击",
};

/** 行动方式（`motion`）。 */
export const MOTION_LABEL: Record<string, string> = {
  WALK: "地面",
  FLY: "飞行",
};

/** 伤害类型（handbook `damageType`，与级别无关）。 */
export const DAMAGE_TYPE_LABEL: Record<string, string> = {
  PHYSIC: "物理",
  MAGIC: "法术",
  NO_DAMAGE: "无伤害",
  HEAL: "治疗",
};

/**
 * 异常抗性字段名 → 异常效果中文名。
 *
 * 口径取自 PRTS《异常效果》词条的「异常免疫」表（11 个布尔便捷配置），
 * 显示的是**异常效果本身**的名字（`沉默` 而不是 `沉默抗性`），与 PRTS 敌人页「异常抗性」行一致。
 * `teleportImmune` 对应的异常是「被传送」（`TELEPORTED`），PRTS 页面同样写作「被传送」。
 */
export const IMMUNITY_LABEL: Record<EnemyImmunity, string> = {
  stunImmune: "晕眩",
  silenceImmune: "沉默",
  sleepImmune: "沉睡",
  frozenImmune: "冻结",
  levitateImmune: "浮空",
  disarmedCombatImmune: "战栗",
  fearedImmune: "恐惧",
  palsyImmune: "麻痹",
  attractImmune: "诱导",
  teleportImmune: "被传送",
  groundBoundImmune: "缚地",
};

/** 未知枚举值的兜底：显示原值而不是空白（上游加新取值时能立刻看出来）。 */
export function labelOf(map: Record<string, string>, value: string, fallback = "—"): string {
  if (!value) return fallback;
  return map[value] ?? value;
}

/** 敌人的「基准级别」= 级别 0。图鉴顶部信息框与列表筛选用它（PRTS 同口径）。 */
export function baseLevel(enemy: EnemyDetail): EnemyLevel {
  return enemy.levels[0];
}

/** 种类中文名；无 tag 时返回「—」。 */
export function raceNameOf(level: EnemyLevel, races: Record<string, string>): string {
  return level.race ? races[level.race] ?? level.race : "—";
}

/**
 * 攻击性 = 攻击方式 + 伤害类型，如「近战 物理」（PRTS 顶部信息框的写法）。
 * 悬停 / 详情卡顶部用它（不带半径 —— 半径在图鉴里单列一行「攻击半径」）。
 */
export function attackKindOf(enemy: EnemyDetail, level: EnemyLevel): string {
  return attackKindParts(enemy, level, false).join(" ") || "—";
}

/**
 * 攻击性（**带上攻击半径**）：`远程(1.7) 法术`、`近战 物理`（ADR-0170）。
 *
 * 给实况窗出怪卡那种「一行里要读完攻击性」的位置用 —— 卡上不再有战力那种估算值，
 * 换成这只怪**怎么打**：远程把 `rangeRadius` 缀在攻击方式后面（数据单位 = 格），
 * 近战 / 不攻击 / 近战&远程不加括号（半径对它们没意义，写上去反而误导）。
 * 半径为 0（数据没给，27 只远程如此）时也只写「远程」，不编一个数。
 */
export function attackStyleOf(enemy: EnemyDetail, level: EnemyLevel): string {
  return attackKindParts(enemy, level, true).join(" ") || "—";
}

/** `attackKindOf` / `attackStyleOf` 的公共部分；`withRadius` 只影响 `RANGED` 那一支。 */
function attackKindParts(enemy: EnemyDetail, level: EnemyLevel, withRadius: boolean): string[] {
  const way = labelOf(APPLY_WAY_LABEL, level.applyWay, "");
  const radius =
    withRadius && level.applyWay === "RANGED" && level.rangeRadius > 0
      ? `(${Number(level.rangeRadius.toFixed(2))})`
      : "";
  const parts = [`${way}${radius}`];
  for (const dt of enemy.damageType) parts.push(DAMAGE_TYPE_LABEL[dt] ?? dt);
  return parts.filter(Boolean);
}

/** 能力条目的标记种类：普通能力是实心圆点、可被沉默的能力是粗 ×。 */
export type AbilityMarkerKind = "dot" | "silence" | "";

/**
 * 一个能力条目**实际要画的标记种类**（渲染层据此选图标；字形/颜色都在 CSS 里）。
 *
 * 两条规则：
 *   1. `format` 决定种类——`NORMAL` → `dot`、`SILENCE` → `silence`、`TITLE` → 无标记（渲染成分组小标题）。
 *   2. **正文没有内容时也返回无标记**：上游有 4 条图鉴外条目的 `abilityList[].text` 就是「-」
 *      （占位符，如「行星碎屑」「艺术的慈悲!」），给它配个圆点会变成「• -」这种噪声。
 *
 * 图标来自游戏自带的图集（`public/ui/enemy-handbook/*.png`，由
 * `scripts/extract_enemy_handbook_ui.py` 从客户端解出），本函数只回答「该画哪个」，不碰像素。
 */
export function abilityMarkerKind(format: string, text: string): AbilityMarkerKind {
  const body = text.trim();
  if (body === "" || /^[-—–]+$/.test(body)) return "";
  if (format === "NORMAL") return "dot";
  if (format === "SILENCE") return "silence";
  return "";
}

/** 攻击半径 / 视野这类「≤0 即无」的数值：PRTS 显示「—」。 */
export function orDash(n: number): string {
  return n > 0 ? String(n) : "—";
}

/** 目标价值这类整数（去掉浮点尾巴）。 */
export function intText(n: number): string {
  return Number.isInteger(n) ? String(n) : String(Math.round(n * 100) / 100);
}
