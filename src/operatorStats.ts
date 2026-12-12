// 干员基础面板计算内核（纯函数，无副作用，便于脚本侧复用与交叉验证）。
//
// 口径对齐 arknights_tool 的 `Operator.get_attr_func`：
//
//   单属性最终值 = round( 精英化/等级插值 + 信赖加成 + 模组加成 + 潜能加成 )
//   信赖加成     = round( favorMax[k] × floor(信赖/2) / 50 )   // 信赖按 2% 步进量化
//
// 三处容易写错、且已用 scripts/verify_operator_stats.py 与参考实现逐值比对过的地方：
//
// 1. **取整用 round-half-to-even，不是 Math.round。**
//    参考实现是 Python `round()`，游戏侧是 Unity/C# 的 `Mathf.RoundToInt`（即 `Math.Round`
//    默认的 ToEven）。JS 的 `Math.round` 是 round-half-up，遇到正好 .5 会差 1。
//    插值结果出现 .5 是常态，所以这里必须自己实现。
//    旁证：PRTS《作战机制》§2.8 的小节标题就是「就近取整：四舍六入五成双」
//    （https://prts.wiki/w/作战机制#就近取整：四舍六入五成双）。
//
// 2. **信赖加成先单独取整，再参与求和**（不是求和后统一取整）。
//
// 3. **潜能等级 1~6，生效的是 `potentials[0 .. 潜能-2]`**；
//    天赋/特性的 `potentialRank` 判定条件是 `potentialRank <= 潜能 - 1`。
//    且潜能不只改属性，还改 **费用（cost）与再部署时间（respawnTime）**。
//
// 注意：本内核只算「干员基础面板」。卫戍协议模式内还要再叠加「额外加成」（由博士自身持有干员的
// 养成状态决定，四档攻/防/血百分比），那是模式层的事，见 `src/chessModel.ts` 与 `ChessTab.vue`。
//
// 模组除了加属性，还会**改特性与天赋**（全量 509 个模组无一例外）。这部分数据在
// `battle_equip_table.json` 的 `parts[]` 里，抽取脚本已按等级整理成 `modules[id].phases[等级-1]`
// 的 `trait` / `talents`，本文件只负责选档与合并，口径见 `moduleEffects`。

import type {
  AttributeFrame,
  BaseSkillCandidate,
  FrameField,
  ModuleDetail,
  ModuleRangeEffect,
  ModuleTalentEffect,
  ModuleTraitEffect,
  OperatorStats,
  TalentCandidate,
} from "@kit/dataTypes";

/** 属性帧的全部字段（顺序固定，便于产物 diff）。 */
export const FRAME_FIELDS: FrameField[] = [
  "maxHp",
  "atk",
  "def",
  "magicResistance",
  "cost",
  "blockCnt",
  "attackSpeed",
  "baseAttackTime",
  "respawnTime",
];

/** 只有这 4 项会受信赖加成（游戏数据里 favorKeyFrames 也只给这 4 项非零值）。 */
export const TRUST_FIELDS: FrameField[] = ["maxHp", "atk", "def", "magicResistance"];

/**
 * 会随等级在阶段内线性成长的字段。
 * 已核对全量 1318 个精英化阶段：其余字段（cost/blockCnt/attackSpeed/baseAttackTime/respawnTime）
 * 在阶段内两帧恒等，不参与插值。
 */
export const INTERPOLATED_FIELDS: FrameField[] = ["maxHp", "atk", "def", "magicResistance"];

/** 属性帧字段 → 中文显示名。 */
export const FIELD_LABEL: Record<FrameField, string> = {
  maxHp: "生命上限",
  atk: "攻击力",
  def: "防御力",
  magicResistance: "法术抗性",
  cost: "部署费用",
  blockCnt: "阻挡数",
  attackSpeed: "攻击速度",
  baseAttackTime: "攻击间隔",
  respawnTime: "再部署",
};

export interface BuildSpec {
  /** 精英化阶段索引 0/1/2（对应 PHASE_0/1/2） */
  phase: number;
  /** 等级 1..maxLevel */
  level: number;
  /** 信赖 0~100（100 = 满信赖） */
  trust: number;
  /** 潜能 1~6；1 = 无加成 */
  potential: number;
  /** 模组 id；null = 不装模组 */
  moduleId: string | null;
  /** 模组等级 0~3；0 = 已解锁但未升级（无属性加成） */
  moduleLevel: number;
}

/** 面板拆解：base 是精英化/等级插值（未取整），其余是各来源的加成，total 是取整后的最终值。 */
export interface PanelBreakdown {
  base: AttributeFrame;
  trust: AttributeFrame;
  module: AttributeFrame;
  potential: AttributeFrame;
  total: AttributeFrame;
}

/** round-half-to-even，对齐 Python `round()` 与 C# `Math.Round` 默认行为。 */
export function roundHalfEven(x: number): number {
  const floor = Math.floor(x);
  const diff = x - floor;
  if (diff > 0.5) return floor + 1;
  if (diff < 0.5) return floor;
  return floor % 2 === 0 ? floor : floor + 1;
}

export function lerp(a: number, b: number, t: number): number {
  return a + (b - a) * t;
}

/** 等级在阶段区间内的插值系数：Lv1 → 0，maxLevel → 1。 */
export function levelRatio(level: number, maxLevel: number): number {
  if (maxLevel <= 1) return 0;
  return (level - 1) / (maxLevel - 1);
}

function zeroFrame(): AttributeFrame {
  return {
    maxHp: 0,
    atk: 0,
    def: 0,
    magicResistance: 0,
    cost: 0,
    blockCnt: 0,
    attackSpeed: 0,
    baseAttackTime: 0,
    respawnTime: 0,
  };
}

function frameFrom(partial: Partial<Record<FrameField, number>> | undefined): AttributeFrame {
  const out = zeroFrame();
  if (!partial) return out;
  for (const k of FRAME_FIELDS) out[k] = partial[k] ?? 0;
  return out;
}

/** "PHASE_1" → 1；非法值按 0 处理。 */
export function phaseIndexOf(phase: string | null | undefined): number {
  const m = /^PHASE_(\d+)$/.exec(phase ?? "");
  return m ? Number(m[1]) : 0;
}

export function phaseLabel(index: number): string {
  return `精${index}`;
}

/** 某精英化阶段的等级上限。 */
export function maxLevelOf(stats: OperatorStats, phase: number): number {
  const ph = stats.phases[phase] ?? stats.phases[stats.phases.length - 1];
  return ph?.maxLevel ?? 1;
}

/** 某精英化阶段的攻击范围 id（技能/特性可以覆盖它）。 */
export function rangeIdOf(stats: OperatorStats, phase: number): string {
  return stats.phases[phase]?.rangeId ?? "";
}

/** 把 spec 夹到该干员的合法区间（阶段数、等级上限、信赖 0~100、潜能 1~max+1）。 */
export function clampSpec(stats: OperatorStats, spec: BuildSpec): BuildSpec {
  const phase = Math.min(Math.max(spec.phase, 0), Math.max(stats.phases.length - 1, 0));
  const maxLevel = maxLevelOf(stats, phase);
  const maxPotential = Math.max((stats.maxPotentialLevel || 0) + 1, 1);
  return {
    phase,
    level: Math.min(Math.max(spec.level, 1), maxLevel),
    trust: Math.min(Math.max(spec.trust, 0), 100),
    potential: Math.min(Math.max(spec.potential, 1), maxPotential),
    moduleId: spec.moduleId,
    moduleLevel: Math.min(Math.max(spec.moduleLevel, 0), 3),
  };
}

/** 精英化/等级插值（未取整）。 */
export function baseFrame(stats: OperatorStats, phase: number, level: number): AttributeFrame {
  const ph = stats.phases[phase];
  if (!ph) return zeroFrame();
  const f0 = ph.frames[0];
  const f1 = ph.frames[ph.frames.length - 1] ?? f0;
  if (!f0) return zeroFrame();
  const t = levelRatio(level, ph.maxLevel);
  const out = zeroFrame();
  for (const k of FRAME_FIELDS) {
    const a = f0[k] ?? 0;
    const b = f1[k] ?? a;
    // 已核对全量 1318 个阶段：阶段内只有 maxHp/atk/def/magicResistance 会变，
    // cost/blockCnt/attackSpeed/baseAttackTime/respawnTime 两帧恒等（0 处差异），
    // 所以对它们不插值 —— 不会产生「费用 13.4」这种游戏里不存在的中间值。
    out[k] = INTERPOLATED_FIELDS.includes(k) ? lerp(a, b, t) : a;
  }
  return out;
}

/** 信赖加成：round(favorMax[k] × floor(信赖/2) / 50)，只作用于 TRUST_FIELDS。 */
export function trustBonus(stats: OperatorStats, trust: number): AttributeFrame {
  const out = zeroFrame();
  const t = Math.floor(Math.min(Math.max(trust, 0), 100) / 2) / 50;
  for (const k of TRUST_FIELDS) {
    out[k] = roundHalfEven((stats.favorMax[k] ?? 0) * t);
  }
  return out;
}

/**
 * 模组加成：取 `phases[等级-1].bonus`；等级 0（或模组无该等级）无加成。
 * 模组要求精2 才能装备，因此精0/精1 一律不计加成（与游戏规则、参考实现一致）。
 */
export function moduleBonus(
  modules: Record<string, ModuleDetail>,
  moduleId: string | null,
  moduleLevel: number,
  phase: number,
): AttributeFrame {
  if (!moduleId || moduleLevel <= 0 || phase < 2) return zeroFrame();
  const mod = modules[moduleId];
  if (!mod) return zeroFrame();
  const ph = mod.phases[moduleLevel - 1];
  if (!ph) return zeroFrame();
  return frameFrom(ph.bonus);
}

/** 模组在当前养成状态下是否可装备（精2 + 达到 unlockLevel）。 */
export function canEquipModule(mod: ModuleDetail, phase: number, level: number): boolean {
  if (phase < phaseIndexOf(mod.unlockPhase)) return false;
  if (phase === phaseIndexOf(mod.unlockPhase) && level < (mod.unlockLevel || 0)) return false;
  return phase >= phaseIndexOf(mod.unlockPhase);
}

/** 潜能加成：累加 `potentials[0 .. 潜能-2]` 的 mods（含 COST / RESPAWN_TIME）。 */
export function potentialBonus(stats: OperatorStats, potential: number): AttributeFrame {
  const out = zeroFrame();
  const count = Math.min(Math.max(potential - 1, 0), stats.potentials.length);
  for (let i = 0; i < count; i += 1) {
    const mods = stats.potentials[i]?.mods;
    if (!mods) continue;
    for (const k of FRAME_FIELDS) out[k] += mods[k] ?? 0;
  }
  return out;
}

/** 完整面板拆解。 */
export function computePanel(
  stats: OperatorStats,
  modules: Record<string, ModuleDetail>,
  spec: BuildSpec,
): PanelBreakdown {
  const s = clampSpec(stats, spec);
  const base = baseFrame(stats, s.phase, s.level);
  const trust = trustBonus(stats, s.trust);
  const module = moduleBonus(modules, s.moduleId, s.moduleLevel, s.phase);
  const potential = potentialBonus(stats, s.potential);
  const total = zeroFrame();
  for (const k of FRAME_FIELDS) {
    total[k] = roundHalfEven(base[k] + trust[k] + module[k] + potential[k]);
  }
  return { base, trust, module, potential, total };
}

/**
 * 攻击间隔（秒）= 基础攻击间隔 × 100 / 攻击速度。
 * 游戏里攻击速度 100 为基准；数值越高攻速越快、间隔越短。
 */
export function attackIntervalSeconds(total: AttributeFrame): number {
  const speed = total.attackSpeed || 100;
  if (!speed) return 0;
  return (total.baseAttackTime * 100) / speed;
}

// ---------------------------------------------------------------------------
// 天赋 / 特性 / 技能解锁的「取满足条件的最高档」
// ---------------------------------------------------------------------------

/** 候选的解锁条件是否被当前精英化/等级满足。 */
export function isUnlocked(
  cond: { phase: string; level: number },
  phase: number,
  level: number,
): boolean {
  const need = phaseIndexOf(cond.phase);
  if (phase < need) return false;
  if (phase === need && level < cond.level) return false;
  return true;
}

/**
 * 从候选列表里取「满足条件的最高档」。
 * 数据里候选按 (精英化阶段, 所需潜能) 升序排列，这里显式排序后再取最后一个命中的，
 * 不依赖数组顺序（顺序错了会静默选到弱档）。
 */
export function pickCandidate<T extends { phase: string; level: number; potentialRank: number }>(
  candidates: T[],
  phase: number,
  level: number,
  potential: number,
): T | null {
  const ok = candidates
    .filter(
      (c) =>
        isUnlocked(c, phase, level) &&
        c.potentialRank <= Math.min(Math.max(potential, 1), 6) - 1,
    )
    .sort(
      (a, b) =>
        phaseIndexOf(a.phase) - phaseIndexOf(b.phase) ||
        a.potentialRank - b.potentialRank,
    );
  return ok.length > 0 ? ok[ok.length - 1] : null;
}

export interface ActiveTalent {
  candidates: TalentCandidate[];
  active: TalentCandidate | null;
}

/** 每个天赋当前生效的候选（未解锁则为 null）。 */
export function activeTalents(
  stats: OperatorStats,
  phase: number,
  level: number,
  potential: number,
): ActiveTalent[] {
  return stats.talents.map((t) => ({
    candidates: t.candidates,
    active: pickCandidate(t.candidates, phase, level, potential),
  }));
}

// ---------------------------------------------------------------------------
// 模组对「干员特性 / 天赋」的覆盖
// ---------------------------------------------------------------------------

/**
 * 从候选中按潜能取最高档，**不看精英化/等级条件**。
 *
 * 为什么模组覆盖不看 `unlockCondition`：
 *  1. 全量核对过，模组候选的解锁条件**从不高于模组自身的解锁条件**（0 例外），而每个 (模组, 等级)
 *     内所有候选的条件还完全相同 —— 也就是说这条条件与「能不能装这个模组」是重复信息。
 *  2. 干员页是「如果装上会怎样」的计算器：下拉里未解锁的模组也能选（只标注「未解锁」），
 *     此时 `moduleBonus` 照常给属性加成。若这里反而把特性/天赋覆盖藏起来，同一屏就会自相矛盾。
 *  3. 潜能档**必须**照旧判定：潜1 不该看到潜5 才有的那条文案（如麦哲伦模组的「25（+2）秒」）。
 *
 * `scripts/audit_operator_data.py` 会守住第 1 条不变量，一旦游戏数据不再成立就会报警。
 */
export function pickByPotential<T extends { potentialRank: number }>(
  candidates: T[],
  potential: number,
): T | null {
  const p = Math.min(Math.max(potential, 1), 6) - 1;
  const ok = candidates
    .filter((c) => c.potentialRank <= p)
    .sort((a, b) => a.potentialRank - b.potentialRank);
  return ok.length > 0 ? ok[ok.length - 1] : null;
}

export interface ModuleEffects {
  trait: ModuleTraitEffect[];
  talents: ModuleTalentEffect[];
  range: ModuleRangeEffect[];
}

const NO_EFFECTS: ModuleEffects = { trait: [], talents: [], range: [] };

/**
 * 选中的模组等级带来的特性/天赋/攻击范围覆盖集。
 * 与 `moduleBonus` 同一套生效条件（装了模组 + 等级 > 0 + 精2），模组不是增量：直接取该等级的 parts。
 */
export function moduleEffects(
  modules: Record<string, ModuleDetail>,
  moduleId: string | null,
  moduleLevel: number,
  phase: number,
): ModuleEffects {
  if (!moduleId || moduleLevel <= 0 || phase < 2) return NO_EFFECTS;
  const mod = modules[moduleId];
  if (!mod) return NO_EFFECTS;
  const ph = mod.phases[moduleLevel - 1];
  if (!ph) return NO_EFFECTS;
  return { trait: ph.trait ?? [], talents: ph.talents ?? [], range: ph.range ?? [] };
}

export interface EffectiveTrait {
  /** 最终展示的正文（模组 override 已覆盖） */
  text: string;
  /** 模组追加的句子，按数据顺序；面板要单独成行并强调 */
  additions: string[];
  /** 模组是否改动了特性（正文变了，或多了追加句） */
  changed: boolean;
  /** 模组前的原文，供悬浮对比 */
  base: string;
}

/**
 * 干员特性文本 = `character_table[].description`（游戏内原文），再叠加模组的覆盖。
 * 模组可以用 `override` 换掉正文、用 `append` 追加一句，两者可同时存在。
 */
export function effectiveTrait(
  stats: OperatorStats,
  modules: Record<string, ModuleDetail>,
  spec: BuildSpec,
): EffectiveTrait {
  const s = clampSpec(stats, spec);
  const base = traitTextOf(stats);
  const picked = pickByPotential(moduleEffects(modules, s.moduleId, s.moduleLevel, s.phase).trait, s.potential);
  let text = base;
  const additions: string[] = [];
  if (picked) {
    if (picked.override) text = picked.override;
    if (picked.append) additions.push(picked.append);
  }
  return { text, additions, changed: text !== base || additions.length > 0, base };
}

/** 候选项的解锁提示（「需 精2 Lv60 且潜能 ≥ 5」）。 */
export function talentUnlockHint(c: TalentCandidate): string {
  return `需 ${c.phase.replace("PHASE_", "精")}${c.level > 1 ? ` Lv${c.level}` : ""}${
    c.potentialRank > 0 ? ` 且潜能 ≥ ${c.potentialRank + 1}` : ""
  }`;
}

export interface EffectiveTalentRow {
  name: string;
  description: string;
  /** true = 模组追加的全新天赋（不属于基座天赋列表） */
  added: boolean;
  /** 模组是否改写了这一条（正文或名字与模组前不同） */
  changed: boolean;
  /** 模组前的原文；`changed` 时才有值，供悬浮对比 */
  before: { name: string; description: string } | null;
  /** 还有更强一档没解锁时的提示，已经是最强档则为空串 */
  nextHint: string;
  /** 当前养成状态未解锁（只可能是基座天赋） */
  locked: boolean;
}

/**
 * 叠加模组覆盖之后的天赋列表。
 *
 * - 基座天赋按原顺序输出；被模组 `index === i` 覆盖的，正文与名字换成模组的。
 * - 模组 `index < 0` 的追加天赋排在基座之后，`added: true`。
 * - 「还有更强一档」只在**当前生效的那一套候选**里找：被模组覆盖后就看模组的候选，
 *   否则会拿模组之前的解锁档位去误导用户。
 * - 刻意不做「升模组等级后更强」的预览：模组等级本身就是用户手上的一个显式选择。
 */
export function effectiveTalents(
  stats: OperatorStats,
  modules: Record<string, ModuleDetail>,
  spec: BuildSpec,
): EffectiveTalentRow[] {
  const s = clampSpec(stats, spec);
  const mod = moduleEffects(modules, s.moduleId, s.moduleLevel, s.phase);
  const potOk = (c: TalentCandidate) => c.potentialRank <= Math.min(Math.max(s.potential, 1), 6) - 1;
  /**
   * 没解锁的下一档提示。`checkUnlock` 决定要不要连精英化/等级条件一起判：
   * 基座天赋要判（精0 时「需 精1 Lv1」是有用信息），模组候选不用判（那条条件与模组解锁条件重复）。
   */
  const nextOf = (pool: TalentCandidate[], checkUnlock: boolean): string => {
    const locked = pool
      .filter((c) => !potOk(c) || (checkUnlock && !isUnlocked(c, s.phase, s.level)))
      .sort(
        (a, b) =>
          phaseIndexOf(a.phase) - phaseIndexOf(b.phase) || a.potentialRank - b.potentialRank,
      );
    return locked.length > 0 ? talentUnlockHint(locked[0]) : "";
  };

  const rows: EffectiveTalentRow[] = stats.talents.map((t, i) => {
    const baseActive = pickCandidate(t.candidates, s.phase, s.level, s.potential);
    // 模组的 talentIndex 是 character_table 里的**原始下标**，用 t.index 对，不能用数组位置 i
    // （导出时丢过隐藏占位天赋，位置会前移；见 dataTypes.ts 的 Talent.index）
    const gi = t.index ?? i;
    const overrides = mod.talents.filter((e) => e.index === gi);
    const modActive = overrides.length > 0 ? pickByPotential(overrides, s.potential) : null;
    const active = modActive ?? baseActive;
    const changed =
      !!modActive &&
      (!baseActive ||
        modActive.name !== baseActive.name ||
        modActive.description !== baseActive.description);
    return {
      name: active?.name ?? "",
      description: active?.description ?? "",
      added: false,
      changed,
      before: changed && baseActive ? { name: baseActive.name, description: baseActive.description } : null,
      // 被模组接管后，解锁档位也以模组的候选为准
      nextHint: modActive ? nextOf(overrides, false) : nextOf(t.candidates, true),
      locked: !active,
    };
  });

  // 模组追加的天赋（index < 0），排到基座天赋之后
  const additions = mod.talents.filter((e) => e.index < 0);
  const done = new Set<string>();
  for (const e of additions) {
    if (done.has(e.name)) continue;
    done.add(e.name);
    const active = pickByPotential(additions.filter((x) => x.name === e.name), s.potential);
    if (!active) continue;
    rows.push({
      name: active.name,
      description: active.description,
      added: true,
      changed: false,
      before: null,
      nextHint: "",
      locked: false,
    });
  }

  return rows;
}

/**
 * 干员特性文本。
 * 取自 `character_table[].description`（游戏内原文），已由抽取脚本补齐占位符，458/458 全覆盖，
 * 所以这里不需要任何回退逻辑 —— 与隐藏着「子职业默认特性不在数据里」的假设不同。
 */
export function traitTextOf(stats: OperatorStats): string {
  return stats.traitText || "";
}

/**
 * 攻击范围的三个 id：**普通攻击范围**、**模组换成的范围**、**技能自带范围**，分开给出而不是合成一个。
 *
 * 为什么分开：
 * - 928 个技能里有 **243 个**自带 `rangeId`（整档覆盖），其中 2277 个 (干员, 技能, 档) 组合与普攻范围不同；
 * - **11 个模组**会把干员本人的普攻范围换掉（如夜莺 / 白面鸮 `y-2`(12格) → `y-3`(13格)、
 *   特克诺 `3-1`(10格) → `3-18`(14格)）。
 * 只显示「当前生效的那一个」会让用户查不到 精N 阶段原始范围与模组带来的变化。
 *
 * 且**不要**用 `trait.candidates[].rangeId` 来参与：那 11 处非空值指的是别的东西
 * （散射手的「前方一横排」子范围 `1-3` 只有 4 格、傀儡师 `x-4`/`x-1` 是「替身」形态的范围），
 * 干员自身攻击范围始终以 `phases[].rangeId` 为准（它本身已随精英化成长，
 * 领主/教官这类由特性扩展范围的干员也已反映在 phases 里）。
 * 模组的范围只认 `displayRangeId: true` 的候选，见 `moduleEffects` / `ModuleRangeEffect`。
 */
export interface EffectiveRanges {
  /** 当前精英化阶段的普通攻击范围（不含模组） */
  phase: string;
  /** 模组换成的普通攻击范围；模组没换（或没装）时为 null */
  module: string | null;
  /** 实际生效的普通攻击范围 = `module ?? phase` */
  normal: string;
  /** 当前技能等级自带的 `rangeId`；技能没有自己的范围时为 null */
  skill: string | null;
  /** 模组是否真的换掉了范围（`module` 非空且与 `phase` 不同） */
  moduleChanged: boolean;
  /** 技能是否真的换掉了范围（与**实际生效**的普攻范围比较，即已被模组改过的那一个） */
  skillOverrides: boolean;
}

export function effectiveRanges(
  stats: OperatorStats,
  modules: Record<string, ModuleDetail>,
  spec: BuildSpec,
  skillRangeId: string | null | undefined,
): EffectiveRanges {
  const s = clampSpec(stats, spec);
  const phase = rangeIdOf(stats, s.phase);
  const picked = pickByPotential(moduleEffects(modules, s.moduleId, s.moduleLevel, s.phase).range, s.potential);
  const mod = picked?.rangeId ?? null;
  const normal = mod ?? phase;
  const skill = skillRangeId || null;
  return {
    phase,
    module: mod,
    normal,
    skill,
    moduleChanged: !!mod && mod !== phase,
    skillOverrides: !!skill && skill !== normal,
  };
}

/** 技能等级 10 档 → 显示名（1~7 / 专1~专3）。 */
export function skillLevelLabel(index: number): string {
  return index < 7 ? `R${index + 1}` : `专${index - 6}`;
}

export const SKILL_LEVEL_LABELS: string[] = Array.from({ length: 10 }, (_, i) => skillLevelLabel(i));

/**
 * 一个技能的等级档数：4★ 及以上 10 档（R1~R7 + 专 1~专 3），3★ 及以下 **7 档**（无专精，
 * `levels` 就只有 7 条）。技能的等级下拉框（选项数）与详情里的取值（夹下标）都要用它，
 * 否则 7 档技能会点出空描述。
 */
export function skillLevelCount(skill: { levels: unknown[] } | null | undefined): number {
  return skill?.levels.length ?? 10;
}

/**
 * **默认档**：详情页没设过某个技能的等级时用它 —— 游戏里大家看技能描述默认看专三，
 * 但 3★ 及以下没有专精（只有 7 档），所以取「该技能自己的最高档」，不是写死 9。
 */
export function defaultSkillLevelIndex(skill: { levels: unknown[] } | null | undefined): number {
  return Math.max(skillLevelCount(skill) - 1, 0);
}

/** 把等级下标夹进该技能的真实档数（越界配置 / 换技能时都不会点出空描述）。 */
export function clampSkillLevelIndex(
  skill: { levels: unknown[] } | null | undefined,
  index: number,
): number {
  return Math.min(Math.max(Number.isFinite(index) ? Math.round(index) : 0, 0), defaultSkillLevelIndex(skill));
}

// ---------------------------------------------------------------------------
// 技能的三个标签（恢复方式 / 触发方式 / 持续时间）
//
// 数据口径（全量核对过 `public/data/skills.json`）：
//   · 恢复方式 = `spType`：INCREASE_WITH_TIME 自动回复 / INCREASE_WHEN_ATTACK 攻击回复 /
//     INCREASE_WHEN_TAKEN_DAMAGE 受击回复；**被动技能的 spType 落成数字 8**（547 条）。
//   · 触发方式 = `skillType`：AUTO 自动触发 / MANUAL 手动触发 / PASSIVE 被动。
//   · 持续时间：**只认 `duration` 正数**（即使是 PASSIVE 也照写——麒麟R夜刀 S1 = 20 秒、
//     予愿安洁莉娜 S1 = 56 秒）。`duration <= 0`（`-1` 瞬时 / `-1`·`0` 无限 / 0 / null / 弹药类）
//     **一律不画这一格**：无限类技能的描述里本来就写着「持续时间无限」（纯烬 S1、执法模式、刃鬼），
//     标签再写一遍是重复（用户 2026-11-06：「持续时间无限标签直接不显示」）。
//     `durationType` 在产物里只有 NONE / AMMO 两种，不能用来判断有没有持续时间。
// ---------------------------------------------------------------------------

export const SP_CHARGE_LABEL: Record<string, string> = {
  INCREASE_WITH_TIME: "自动回复",
  INCREASE_WHEN_ATTACK: "攻击回复",
  INCREASE_WHEN_TAKEN_DAMAGE: "受击回复",
};

/** `spType` → 「自动回复 / 攻击回复 / 受击回复 / 被动」。 */
export function skillChargeLabel(spType: string | number | null | undefined): string {
  if (spType == null) return "—";
  const key = String(spType);
  if (key === "8" || key === "NONE") return "被动";
  return SP_CHARGE_LABEL[key] ?? "—";
}

/** `skillType` → 「自动触发 / 手动触发 / 被动」。 */
export function skillTriggerLabel(skillType: string | null | undefined): string {
  switch (skillType) {
    case "MANUAL":
      return "手动触发";
    case "AUTO":
      return "自动触发";
    case "PASSIVE":
      return "被动";
    default:
      return "—";
  }
}

export function isPassiveSkill(skillType: string | null | undefined): boolean {
  return skillType === "PASSIVE";
}

/** 秒数去掉多余的 `.0`（30.0 → 30，0.5 → 0.5）。 */
function secondsText(v: number): string {
  return Number.isInteger(v) ? String(v) : String(Math.round(v * 100) / 100);
}

/**
 * 持续时间标签；**没有就返回 `null`（这一格不画）**。
 *
 * 只有一种情况会画（用户 2026-11-06 的口径）：
 *   `duration > 0` → 「持续 N 秒」——**被动技能也照写**（麒麟R夜刀 S1 = 20 秒、
 *   予愿安洁莉娜 S1 在 R7 = 56 秒）。
 *
 * 其余一律 `null`：
 *   · 无限类（纯烬艾雅法拉 S1 是 `-1`、执法模式 / 刃鬼是 `0`）——描述里本来就写着
 *     「持续时间无限」，标签不再重复，整格不画；
 *   · 瞬时技能（纯烬 S2 = `-1`，一次瞬发 + 20 秒屏障）、弹药类、0 / null。
 */
export function skillDurationLabel(
  level:
    | { duration?: number | null; durationType?: string | null; description?: string | null }
    | null
    | undefined,
): string | null {
  const duration = level?.duration;
  if (typeof duration === "number" && duration > 0) return `持续 ${secondsText(duration)} 秒`;
  return null;
}

// ---------------------------------------------------------------------------
// 基建技能（RIIC）
// ---------------------------------------------------------------------------

/**
 * 从基建技能的槽位候选里取「满足条件的最高档」。
 *
 * 与 `pickCandidate`（天赋）的区别：基建技能**不受潜能影响**，但**同一条技能会随等级升级**
 * （杜林：精0 Lv1 → 精0 Lv30 是另一档），所以排序键是 `(精英化, 等级)`。
 */
export function activeBaseSkill(
  candidates: BaseSkillCandidate[],
  phase: number,
  level: number,
): BaseSkillCandidate | null {
  const ok = candidates
    .filter((c) => isUnlocked(c, phase, level))
    .sort((a, b) => phaseIndexOf(a.phase) - phaseIndexOf(b.phase) || a.level - b.level);
  return ok.length > 0 ? ok[ok.length - 1] : null;
}

export interface BaseSkillRow {
  candidates: BaseSkillCandidate[];
  /** 当前养成状态下生效的那一档；尚未解锁（精0 还没到等级）时为 null */
  active: BaseSkillCandidate | null;
}

/** 每个基建技能槽位当前生效的候选。 */
export function baseSkillRows(stats: OperatorStats, phase: number, level: number): BaseSkillRow[] {
  return (stats.baseSkills ?? []).map((slot) => ({
    candidates: slot.candidates,
    active: activeBaseSkill(slot.candidates, phase, level),
  }));
}

/** 房间类型代码 → 中文名（查 `operator_stats.json` 的 `riicRooms`；兜底显示代码本身）。 */
export function riicRoomName(rooms: Record<string, string>, roomType: string): string {
  return rooms[roomType] || roomType;
}

