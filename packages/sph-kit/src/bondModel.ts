// 「盟约」的**分组与顺序口径**（纯内核，不碰 DOM / Tauri / 配置）。
//
// 为什么单独一个文件：盟约的三分组（核心 / 附加 / 特殊）有**两个消费方**——
//   · 「盟约」页（`CovenantTab.vue`）：按三组展示；
//   · 「棋子」页的盟约筛选下拉：要按**盟约页的顺序**列（用户 2026-09-27 的要求）。
// 两处各写一份判据就会出现「筛选下拉的顺序与盟约页不一致」，而且不会报错（页面上只是顺序不同）。
//
// 顺序规则：**分组顺序 = 核心 → 附加 → 特殊；组内取 `autochess_bonds.json` 的顺序**（＝游戏数据顺序）。
//
// ⚠️ 这与「`bonds.json` 的原顺序」**并不相同**：投资人（`investShip`）在数据里排在 奇迹 与 突袭 之间，
// 但它是特殊盟约（`weight = 0`），在盟约页落在「特殊盟约」组里（排在 突袭 / 不屈 之后）。
// 所以筛选下拉必须按**分组后的顺序**来，不能直接用数据顺序——`scripts/verify_chess.mjs` 守住了这一条
// （它会把两种顺序都算出来，断言二者确实不同、且棋子页用的是分组顺序）。

import type { Bond } from "./dataTypes";

/** 盟约的三组（顺序即展示顺序）。 */
export type BondGroupKey = "core" | "additional" | "special";

export interface BondGroupDef {
  key: BondGroupKey;
  title: string;
}

export const BOND_GROUPS: BondGroupDef[] = [
  { key: "core", title: "核心盟约（阵营）" },
  { key: "additional", title: "附加盟约（功能）" },
  { key: "special", title: "特殊盟约" },
];

/** 核心盟约（阵营盟约，激活需 3 人）。2026-11-06 常驻版扩到 10 个（+乌萨斯 / 伊比利亚 / 莱塔尼亚）。 */
export const CORE_BOND_IDS = [
  "yanShip",
  "sargonShip",
  "victoriaShip",
  "kjeragShip",
  "lateranoShip",
  "egirShip",
  "siracusaShip",
  "kazimierzShip",
  "ursusShip",
  "iberiaShip",
  "lethaniaShip",
];

/**
 * 特殊盟约的判据：不叠层（`noStack`）、非随机池（`weight = 0`）或单人即激活（`activeCount = 1`）。
 * 本季落在这条上的是 投资人 / 调和 / 协防干员 / 独行 / 绝技。
 */
export function isSpecialBond(bond: Bond): boolean {
  return bond.weight === 0 || bond.noStack || bond.activeCount === 1;
}

export function isCoreBondId(bondId: string): boolean {
  return CORE_BOND_IDS.includes(bondId);
}

export function isCoreBond(bond: Bond): boolean {
  return isCoreBondId(bond.bondId);
}

/** 该盟约属于哪一组（核心优先判定，其余按是否特殊二分）。 */
export function bondGroupOf(bond: Bond): BondGroupKey {
  if (isCoreBond(bond)) return "core";
  return isSpecialBond(bond) ? "special" : "additional";
}

/** 按三组切开（组内保持传入顺序＝`bonds.json` 顺序），空组也返回（页面上那组会显示 0 条）。 */
export function groupedBonds(bonds: Bond[]): { key: BondGroupKey; title: string; items: Bond[] }[] {
  return BOND_GROUPS.map((g) => ({
    key: g.key,
    title: g.title,
    items: bonds.filter((b) => bondGroupOf(b) === g.key),
  }));
}

/**
 * 盟约的**展示顺序**（核心 → 附加 → 特殊，组内按传入顺序）——「盟约」页与「棋子」页的筛选下拉
 * 都用它，两处不会各排一套。
 */
export function bondsInDisplayOrder(bonds: Bond[]): Bond[] {
  return groupedBonds(bonds).flatMap((g) => g.items);
}

/**
 * 盟约的**效果正文（带具体数值的那一版）**（ADR-0167）。
 *
 * 数据表里同一条效果有两条文本：`desc` 是「一定比例」的占位版，`effectDesc` 把数值填了进去
 * （`【炎】干员攻击力+23%（受层数影响）`）—— 悬停要的是后者，和游戏内盟约面板同一句。
 *
 * 清洗只做三件事，**不改写正文**：
 *   · 字面量 `\n`（数据自己带的换行标记）→ 真换行；
 *   · 富文本标签 `<$术语>` / `<@色板>` / `</>` 去掉（纯文本里只会显出怪字符）；
 *   · `<在场6名…>` / `<达到40层>` 这类**条件段**原样留着 —— 它本身就是游戏里那句条件，
 *     括号是它唯一的分段记号，删掉就分不清「哪一句是有条件的」。
 *
 * 再把「（受层数影响）」换成**具体怎么受层数影响**（用户 2026-12-11：「不要引入具体层数，
 * 而是把『受层数影响』替换成具体怎么受层数影响」）：原地写成「（每层 +0.9%）」这类增量，
 * 不写「几层」—— 同一条盟约在不同玩家、不同回合的层数不同，写死一个层数就是假数。
 */
export function bondEffectText(bond: Bond): string {
  const base = bondBaseEffectText(bond);
  if (!base) return "";
  return annotatePerLayer(bond, base);
}

/** 效果正文本身（`effectDesc` 优先，清掉渲染标签与字面量 `\n`），不动层数那句 */
function bondBaseEffectText(bond: Pick<Bond, "effectDesc" | "desc">): string {
  const raw = (bond.effectDesc || bond.desc || "").trim();
  if (!raw) return "";
  return raw
    .replace(/\\n/g, "\n")
    // 只去「渲染标签」：`<$ba.x>` / `<@ba.kw>` / `</>`
    .replace(/<\/>|<\$[^>]*>|<@[^>]*>/g, "")
    .trim();
}

/** 数据里那句占位提示（要换掉的就是它） */
const PER_LAYER_HINT = "受层数影响";

/**
 * 数字后面紧跟的单位：`持续5秒（受层数影响）` → 每层 `+0.22秒`、`受到850点法术伤害（…）` → `+10点`。
 * 只认这两个（盟约正文里出现的非百分比量纲就这俩），免得把「的」「概率」当成单位。
 */
const UNITS_AFTER_NUMBER = ["秒", "点"];

/**
 * 参数值 → 正文里的写法（`descParamFormats`：`0%` → `23%`、`0.0%` → `16.0%`、`0` → `850`）。
 * 没有格式串时按整数写（数据里缺这一格的新条目也不会炸）。
 */
function formatParam(value: number, fmt: string): string {
  const pct = fmt.includes("%");
  const dotAt = fmt.indexOf(".");
  const digits = dotAt < 0 ? 0 : fmt.slice(dotAt + 1).replace("%", "").length;
  const shown = pct ? value * 100 : value;
  return `${shown.toFixed(digits)}${pct ? "%" : ""}`;
}

/**
 * **每层增量** → 正文写法。
 *
 * 不能照搬 `descParamFormats`：基数那一位小数（`0%` / `0`）会把很小的增量压成 0
 * （炎每层 0.75% 写成 `1%`、叙拉古攻速每层 0.8 写成 `1`）。所以按数值本身取最短的写法，
 * 最多留 4 位小数（`0.75%` / `0.05%` / `0.22` / `25`），先按 1e-4 收掉浮点噪声。
 */
function formatStep(step: number, fmt: string): string {
  const pct = fmt.includes("%");
  const scaled = Math.round((pct ? step * 100 : step) * 10000) / 10000;
  // 小到 1e-4 都写不出来（本季数据最小是 0.05%/层）：返回空串，这条干脆不标 ——
  // 写「每层 +0%」比不写更误导
  if (!scaled) return "";
  const sign = scaled > 0 ? "+" : "";
  return `${sign}${scaled}${pct ? "%" : ""}`;
}

/**
 * 从 `from` 起找「一个**独立的数**」—— 前后都不能紧贴数字 / 小数点，
 * 免得 `12` 撞进 `125%`、`5` 撞进 `5000`。找不到返回 -1。
 */
function findStandalone(text: string, needle: string, from: number): number {
  const escaped = needle.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  const re = new RegExp(`(?<![\\d.])${escaped}(?![\\d.])`, "g");
  re.lastIndex = from;
  const hit = re.exec(text);
  return hit ? hit.index : -1;
}

/** 一处改动：在 `at` 起删 `del` 个字符、插入 `ins` */
interface TextEdit {
  at: number;
  del: number;
  ins: string;
}

/**
 * 把正文里的「（受层数影响）」换成每层增量（ADR-0167 §4）。
 *
 * 数据表 `descParamBaseList` / `descParamPerStackList` / `descParamFormats` 三列就是干这个的：
 * 前者是「正文里第几个数」，中间是每层加多少，最后是写法。做法是**原位改标记**，不动数值、不改句子：
 *
 * - 常规：`攻击力+23%（受层数影响）` → `攻击力+23%（每层 +0.9%）`；
 * - 一个标记管着好几个数（叙拉古：`攻击速度+25，持续32秒（受层数影响）`）→ 后面的数接管这个标记，
 *   前面的数**就地插一句**：`攻击速度+25（每层 +0.8），持续32秒（每层 +0.4）`；
 * - 数本来就在括号里（卡西米尔：`至多+50%`，标记在句尾）→ 插进那对括号：
 *   `至多+50%，每层 +1%`，句尾那个空标记删掉。
 *
 * 保守：某个数在正文里定位不到（表与文案对不上）就**不动它**，宁可这个数还说「受层数影响」，
 * 也不把增量安到别的数头上。
 */
function annotatePerLayer(bond: Bond, base: string): string {
  const names = bond.descParamBaseList ?? [];
  const perNames = bond.descParamPerStackList ?? [];
  const fmts = bond.descParamFormats ?? [];
  if (!names.length) return base;

  // ① 按顺序定位每个「随层数变」的数，记下位置、每层增量、以及紧跟着的单位
  const hits: { at: number; end: number; inc: string }[] = [];
  let from = 0;
  for (let i = 0; i < names.length; i += 1) {
    const start = bond.baseParams?.[names[i]];
    const step = bond.perStackParams?.[perNames[i]] ?? 0;
    if (typeof start !== "number") continue;
    const fmt = fmts[i] ?? "0";
    const needle = formatParam(start, fmt);
    const at = findStandalone(base, needle, from);
    if (at < 0) continue; // 正文里没有这个数：这一条不标注
    from = at + needle.length;
    if (!step) continue; // 不随层数变（「持续 10 秒」这类）不掺
    const inc = formatStep(step, fmt);
    if (!inc) continue; // 每层增量小到写不出来：不标，也不留「每层 +0%」
    const unit = UNITS_AFTER_NUMBER.includes(base[from] ?? "") ? base[from] : "";
    hits.push({ at, end: from, inc: `${inc}${unit}` });
  }
  if (!hits.length) return base;

  // ② 标记从后往前配对：最后一个数接管最后一个标记 —— 一个标记管几个数时，
  //    最后那个数拿标记，前面的数就地插一句（叙拉古那种「攻速 +25，持续 32 秒」）
  const marks = [...base.matchAll(new RegExp(PER_LAYER_HINT, "g"))].map((m) => m.index ?? -1);
  const free = [...marks];
  const edits: TextEdit[] = [];
  for (let i = hits.length - 1; i >= 0; i -= 1) {
    const h = hits[i];
    let at = -1;
    for (let k = free.length - 1; k >= 0; k -= 1) {
      if (free[k] >= h.end) {
        at = free[k];
        free.splice(k, 1);
        break;
      }
    }
    const note = `每层 ${h.inc}`;
    if (at < 0) {
      // 没有标记可接管：就地插一句
      edits.push({ at: h.end, del: 0, ins: `（${note}）` });
    } else if (base[h.end] === "）") {
      // 数本来就在括号里：增量插进那对括号，句尾那个标记随后删掉
      edits.push({ at: h.end, del: 0, ins: `，${note}` });
      const closed = base[at - 1] === "（" && base[at + PER_LAYER_HINT.length] === "）";
      edits.push({ at: closed ? at - 1 : at, del: PER_LAYER_HINT.length + (closed ? 2 : 0), ins: "" });
    } else {
      edits.push({ at, del: PER_LAYER_HINT.length, ins: note });
    }
  }

  // ③ 从后往前改，位置不会互相串
  edits.sort((a, b) => b.at - a.at);
  let out = base;
  for (const e of edits) out = out.slice(0, e.at) + e.ins + out.slice(e.at + e.del);
  return out;
}
