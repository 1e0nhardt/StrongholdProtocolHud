// 悬赏候选的匹配内核（纯函数：不碰 DOM / Tauri / 配置 / 数据加载）。
//
// 输入是文字条（`OcrText`），输出是候选载荷键。判定口径：
//
// 1. **整句当主键**：卡面那句话就是官方 `effectDesc` 逐字，135 条 desc 两两不同 ——
//    读到近似原文就能唯一定位载荷键；名字不能当主键（小字会掉字，`炫目刀技厨师` 可能被读成
//    `炫技厨师`）。
// 2. **锚点取一组词**：单看「资金」会整张卡丢掉（这个词本身也可能掉），所以用
//    `BOUNTY_MARKERS`（添加 / 获得 / 资金 / 作战 / 战斗），任一行带一个就够。
// 3. **标题不参与判定**：`悬赏·特异III` 会被读成 `II` / `特昇I`，也可能被拆成两行。
// 4. **匹配池是全部 135 条**：同一屏上不止「悬赏」（`源石虫·特训` 也来自同一张
//    `effectBuffInfoDataDict` 表），不按标题分族。
//
// 数据：`public/data/autochess_bounties.json`（`scripts/extract_autochess.py --kind bounties`），
// 决策见 `docs/adr/0040`。候选本身来自抓包 `302.specialPreparation`（ADR-0061），这里只做匹配。

import type { AutochessBountiesFile, BountyEntry } from "@kit/dataTypes";
import { cleanName, similarity, type OcrText } from "./textMatch";
import type { HudRun } from "./hudModel";

// ---------------------------------------------------------------------------
// 屏闸门：认不出页头就一张卡都不改
// ---------------------------------------------------------------------------

/**
 * 「悬赏决策」页头的字样（**只收国服简体**，与 ADR-0038 的本局页闸门同一个口径）。
 *
 * 三张实机图上都是标题「悬赏决策」+ 副标题「选定悬赏目标，获取额外奖励。」。两行都要能单独命中：
 * 标题在左上角、副标题跟着它，OCR 偶尔只读到其中一行。
 *
 * **为什么必须过闸门**：卡面文案（「添加1只…获得N资金」）只在这一屏出现，但「资金」「获得」这些词
 * 在商店 / 结算屏也有；若只按「读到一句像 desc 的话」就改本局状态，误扫一屏就能把候选整片换掉。
 */
export const BOUNTY_PAGE_MARKERS = ["悬赏决策", "选定悬赏目标"];

/** 这一屏看起来是「悬赏决策」吗？（页头标题或它的副标题命中一条即可） */
export function looksLikeBountyPage(items: readonly OcrText[]): boolean {
  const cleaned = items.map((it) => cleanName(it.text));
  return BOUNTY_PAGE_MARKERS.some((m) => {
    const key = cleanName(m);
    return key.length > 0 && cleaned.some((t) => t.includes(key));
  });
}

// ---------------------------------------------------------------------------
// 卡片几何：列 → 视觉行 → 块，全部由文字自己聚出来
// ---------------------------------------------------------------------------

/**
 * 卡面正文的锚词：**任一行带一个就是正文**（标题行一个都不带：`悬赏·特异III` / `源石虫·特训`）。
 *
 * 为什么不用「资金」这一个词：R11 实机图上中间那张卡的第二行读成 `，将其击倒者获得2资`
 * （掉了「金」），只认「资金」就会把整张卡丢掉 —— 第一版正是这么漏掉一张的。
 */
export const BOUNTY_MARKERS = ["添加", "获得", "资金", "作战", "战斗"];
/** 卡片区（整帧比例）：把页头、左侧角色条、右侧「收起」/「剩余可放置角色」挡在外面 */
export const BOUNTY_AREA = { x0: 0.1, x1: 0.94, y0: 0.13, y1: 0.9 } as const;
/**
 * 同一**视觉行**被 det 拆成几个框时并成一行（实测 `为身下场作战添加1个扎罗,` 与 `“狼之`
 * 的 cy 只差 0.001，拆开是因为中间那段是高亮字）。
 */
export const BOUNTY_ROW_TOL = 0.012;
/**
 * 一张卡内部的行距 0.023~0.03，**标题到正文 0.069~0.086**，卡与卡之间 > 0.2 ——
 * 所以 0.05 一刀切下去：正文自己连成一块，标题单独成块（随后被锚词筛掉）。
 */
export const BOUNTY_BLOCK_GAP = 0.05;
/** 三列之间的横向间距（实测列心 0.27 / 0.50 / 0.73） */
export const BOUNTY_COL_GAP = 0.06;
/** 两排卡片之间（实测 0.24） */
export const BOUNTY_ROW_GAP = 0.08;
/** 一行至少两个字：「收起」按钮 / 图标位会读成单字（`飞` / `0` / `•`），那不是卡面文字 */
export const BOUNTY_MIN_LINE_CHARS = 2;

/**
 * 采纳门槛：句子相似度 ≥ 0.8 **并且**领先第 2 名 ≥ 0.03。
 *
 * 实测三张图 17 张卡：认对的 0.857~1.000；掉字最多那张（名字只剩一半）0.833 但只领先 0.026 ——
 * 那时**拒绝**才对（好几句同样像）。0.03 的间距就是用来挡这种「读到了半句」的情况。
 */
export const BOUNTY_MATCH_MIN = 0.8;
export const BOUNTY_MATCH_MARGIN = 0.03;
/** 一屏几张卡（本季 6 张；R9 的 4 张是另一套排法，聚出来几张就算几张） */
export const BOUNTY_OFFER_SIZE = 6;

function inArea(it: OcrText): boolean {
  return (
    it.cx >= BOUNTY_AREA.x0 && it.cx <= BOUNTY_AREA.x1 && it.cy >= BOUNTY_AREA.y0 && it.cy <= BOUNTY_AREA.y1
  );
}

/** 一维聚类：排序后按 `gap` 切开，返回每簇的中心（升序）。 */
function clusterCenters(values: readonly number[], gap: number): number[] {
  const sorted = [...values].sort((a, b) => a - b);
  const centers: number[] = [];
  let group: number[] = [];
  for (const v of sorted) {
    if (group.length && v - group[group.length - 1] > gap) {
      centers.push(group.reduce((a, b) => a + b, 0) / group.length);
      group = [];
    }
    group.push(v);
  }
  if (group.length) centers.push(group.reduce((a, b) => a + b, 0) / group.length);
  return centers;
}

function nearestIndex(centers: readonly number[], v: number): number {
  let best = 0;
  for (let i = 1; i < centers.length; i++) {
    if (Math.abs(v - centers[i]) < Math.abs(v - centers[best])) best = i;
  }
  return best;
}

/** 一张卡读到的原文与它的位置。 */
export interface BountyCardRead {
  /** 排 / 列（都从 0 起，按屏上位置排） */
  row: number;
  col: number;
  /** 卡面那句话（拼起来的原文，**原样**；这样「读到了什么」说得清） */
  text: string;
  /** 对上的载荷键；没认准是 null */
  key: string | null;
  /** 采纳时的相似度（没认准 = 最高分） */
  score: number;
  /** 第 2 名的分数（用来解释「为什么没认」） */
  runnerUp: number;
  /** 没认准的原因：门槛没过 / 和第 2 名太近 / 池子里没有 */
  reason: string;
}

export interface BountyReadResult {
  /** 按 (排, 列) 排好；**屏幕上读到几张就是几张**（少一张不会静默补） */
  cards: BountyCardRead[];
  /** 其中认准了几张 */
  hit: number;
}

/** 空结果（没读到卡面文字 / 数据没加载）：调用方据此「一张都不改」。 */
export const EMPTY_BOUNTY_READ: BountyReadResult = { cards: [], hit: 0 };

/** 把一张卡的原文和池子对拍：整句归一化编辑距离，最高分要过门槛且领先第 2 名。 */
function matchCardText(
  text: string,
  pool: readonly BountyEntry[],
): { entry: BountyEntry | null; score: number; runnerUp: number; reason: string } {
  const cleaned = cleanName(text);
  if (!cleaned) return { entry: null, score: 0, runnerUp: 0, reason: "这一张没读到字" };

  const scored = pool
    .map((entry) => ({ entry, score: similarity(cleaned, cleanName(entry.desc)) }))
    .sort((a, b) => b.score - a.score);
  const best = scored[0];
  if (!best) return { entry: null, score: 0, runnerUp: 0, reason: "数据里没有可对拍的条目" };

  const runnerUp = scored[1]?.score ?? 0;
  if (best.score < BOUNTY_MATCH_MIN) {
    return {
      entry: null,
      score: best.score,
      runnerUp,
      reason: `最像的只有 ${best.score.toFixed(2)}（门槛 ${BOUNTY_MATCH_MIN}）`,
    };
  }
  if (best.score - runnerUp < BOUNTY_MATCH_MARGIN) {
    return {
      entry: null,
      score: best.score,
      runnerUp,
      reason: `和第 2 名只差 ${(best.score - runnerUp).toFixed(3)}（要 ≥ ${BOUNTY_MATCH_MARGIN}）`,
    };
  }
  return { entry: best.entry, score: best.score, runnerUp, reason: "" };
}

interface Row {
  cy: number;
  items: OcrText[];
}

/**
 * 读一屏「悬赏决策」：**只吃 OCR 行，不碰像素**。
 *
 * 三步，全部按文字自己的位置聚，不写死 ROI（屏上换排法 / 换张数都不用改代码）：
 *   ① 按 `cx` 聚出**列**（三列，列心实测 0.27 / 0.50 / 0.73）；
 *   ② 列内按 `cy` 聚出**视觉行**（差 ≤ `BOUNTY_ROW_TOL` 的框并成一行，行内按 `cx` 拼 ——
 *      det 会把一行拆成几个框，比如 `…添加1个扎罗,` + `“狼之`）；
 *   ③ 行距 > `BOUNTY_BLOCK_GAP` 就断成**块**：带锚词的是卡面正文，不带的（标题行 / 杂字）丢掉。
 *
 * 于是「一张卡」= 一个带锚词的块，它的最后一行 cy 决定它在第几排。
 */
export function readBountyOffer(
  items: readonly OcrText[],
  file: AutochessBountiesFile | null | undefined,
): BountyReadResult {
  const pool = file?.entries ?? [];
  if (!pool.length) return EMPTY_BOUNTY_READ;

  const lines = items.filter((it) => inArea(it) && cleanName(it.text).length >= BOUNTY_MIN_LINE_CHARS);
  if (!lines.length) return EMPTY_BOUNTY_READ;

  const cols = clusterCenters(lines.map((l) => l.cx), BOUNTY_COL_GAP);
  const found: { col: number; cy: number; text: string }[] = [];

  for (let c = 0; c < cols.length; c++) {
    const mine = lines.filter((l) => nearestIndex(cols, l.cx) === c).sort((a, b) => a.cy - b.cy);
    // ② 视觉行
    const rows: Row[] = [];
    for (const l of mine) {
      const row = rows.find((r) => Math.abs(r.cy - l.cy) <= BOUNTY_ROW_TOL);
      if (row) row.items.push(l);
      else rows.push({ cy: l.cy, items: [l] });
    }
    rows.sort((a, b) => a.cy - b.cy);
    for (const r of rows) r.items.sort((a, b) => a.cx - b.cx);
    // ③ 块
    const blocks: { cy: number; text: string }[] = [];
    for (const r of rows) {
      const text = r.items.map((i) => i.text).join("");
      const last = blocks[blocks.length - 1];
      if (last && r.cy - last.cy <= BOUNTY_BLOCK_GAP) {
        last.text += text;
        last.cy = r.cy;
      } else {
        blocks.push({ cy: r.cy, text });
      }
    }
    for (const b of blocks) {
      if (BOUNTY_MARKERS.some((m) => b.text.includes(m))) found.push({ col: c, cy: b.cy, text: b.text });
    }
  }
  if (!found.length) return EMPTY_BOUNTY_READ;

  const rowCenters = clusterCenters(found.map((f) => f.cy), BOUNTY_ROW_GAP);
  const cards: BountyCardRead[] = found
    .map((f) => {
      const hit = matchCardText(f.text, pool);
      return {
        row: nearestIndex(rowCenters, f.cy),
        col: f.col,
        text: f.text,
        key: hit.entry?.key ?? null,
        score: hit.score,
        runnerUp: hit.runnerUp,
        reason: hit.reason,
      };
    })
    .sort((a, b) => a.row - b.row || a.col - b.col);

  return { cards, hit: cards.filter((c) => c.key).length };
}

/**
 * 把一次识别并进本局：**认到几张记几张**，一张都没认到就原样返回（不动上一次的候选）。
 *
 * 为什么允许部分替换：这一屏是限时选择（单人 150 s），用户可能只让前几张露出来就点识别；
 * 记下 3 张仍然能回答「这几张值不值」，而结果行会写明「认出 N 张」。
 */
export function mergeBountyOffer(run: HudRun, cards: readonly BountyCardRead[]): HudRun {
  const keys = cards.map((c) => c.key).filter((k): k is string => typeof k === "string" && k.length > 0);
  if (!keys.length) return run;
  return { ...run, bountyKeys: keys };
}

/** 认到的键 → 池子里的条目（保持记录顺序；数据换了 / 键没了就跳过，不崩）。 */
export function bountyEntriesOf(
  file: AutochessBountiesFile | null | undefined,
  keys: readonly string[],
): BountyEntry[] {
  if (!file) return [];
  const byKey = new Map(file.entries.map((e) => [e.key, e]));
  const out: BountyEntry[] = [];
  for (const k of keys) {
    const hit = byKey.get(k);
    if (hit) out.push(hit);
  }
  return out;
}

/** 「打几场」的说法（`round` 是加几场；99 是已下线遗留，只可能来自手改配置）。 */
export function bountyRoundsText(entry: BountyEntry): string {
  if (entry.round === 1) return "下一场";
  if (entry.round === 2) return "接下来两场";
  if (entry.round === 99) return "之后每场（已下线）";
  return `接下来 ${entry.round} 场`;
}

/**
 * 卡标题的短写法（HUD 只有 336 宽，一行要塞下名字和金/场/机动/路线）。
 *
 * 卡标题有两种：`悬赏·特异III`（小怪包 / 混合档）与 `碎骨·悬赏`（R9 的 boss 档）—— 剥掉「悬赏」
 * 那一半，剩下的才是这张卡真正在说什么（类型 / 怪名）。`源石虫·特训` 这种不给钱的整块留着。
 */
export function bountyShortTitle(entry: BountyEntry): string {
  const t = entry.title.trim();
  if (t.startsWith("悬赏·")) return t.slice("悬赏·".length);
  if (t.endsWith("·悬赏")) return t.slice(0, -"·悬赏".length);
  return t;
}

