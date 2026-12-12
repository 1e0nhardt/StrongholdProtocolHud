/**
 * 「游戏状态」组件的纯内核（ADR-0044）。
 *
 * 这一块回答三个问题，都不碰 DOM：
 *   ① 现在打到哪了 —— 难度 / 第几回合 / 什么阶段 / 还剩多久（数据来自 `LiveStatus`，ADR-0043）；
 *   ② 各类特训敌人这局出了几个回合（沿用回合计数表下面那排计数器的口径）；
 *   ③ 本回合场上具体有哪些敌人、各几只 —— 整理成「卡片」并排好序（特训敌人排前面且画大格）。
 *
 * 只数来自内存实测（`compositionOf`，ADR-0042）；没有实测时由调用方给空数组，
 * 组件显示空态（**不拿预测冒充实测** —— 和「第 N 回合实际」那一行同一条口径）。
 */
import { HUD_FIRST_ROUND, HUD_LAST_BOSS_ROUND, type RosterRow } from "./hudModel";
import {
  countdownOf,
  fmtCountdown,
  phaseKindOf,
  phaseLabelOfLive,
  type LiveRounds,
} from "./liveRounds";

/** 标题栏那四段。缺数据用「—」，不猜。 */
export interface StatusHead {
  /** 难度 / 模式（HUD 固定同盟·终极，文案取活动表的模式名） */
  mode: string;
  /** 「第 3 回合」；服务端没给 / 越界 → 「—」 */
  round: string;
  /** 「备战」/「作战」/「结算」… */
  phase: string;
  /** 「0:42」；没给截止时刻 → 「—」 */
  countdown: string;
  /** 阶段大类（决定颜色；`other` = 认不出的阶段） */
  kind: "battle" | "prepare" | "other";
}

/** 标题栏：难度 / 回合 / 阶段 / 倒计时（纯函数，`verify_hud` 直接对拍）。 */
export function statusHeadOf(
  live: LiveRounds | null,
  modeLabel: string,
  nowMs: number,
): StatusHead {
  const st = live?.status ?? null;
  const roundNo = st?.round ?? 0;
  const inRange = roundNo >= HUD_FIRST_ROUND && roundNo <= HUD_LAST_BOSS_ROUND;
  const cd = st ? countdownOf(st, nowMs) : null;
  return {
    mode: modeLabel,
    round: inRange ? `第 ${roundNo} 回合` : "—",
    // 没有战场状态但有本局身份 = 准备阶段（匹配到对局 / 确认本局信息 / 选策略那一屏）
    phase: phaseLabelOfLive(live),
    countdown: cd === null ? "—" : fmtCountdown(cd),
    kind: st ? phaseKindOf(st.state) : live?.scene ? "prepare" : "other",
  };
}

/** 一张卡属于哪一类：决定排序、角标。 */
export type StatusCardKind = "special" | "boss" | "elite" | "normal" | "other";

export interface StatusCard {
  /** 敌人 id（`enemy_...`） */
  id: string;
  /**
   * 卡片上显示的只数。
   *
   * 2026-11-24 用户口径：「出怪卡片有之前根据战斗力计算的数量，只要知道类型，应该就能找到实际
   * 出怪数量，内存中的数量段可以不用，或用于验证」—— 所以**优先用战力公式算的**，
   * 公式给不出来（缺关卡 / 机动未知 / 缺属性）才退回内存实测。
   */
  count: number;
  /** 内存读到的只数（对账用；没有就是 null）。与 `count` 不一致时卡片上会标出来 */
  liveCount: number | null;
  /** 这个数是怎么来的（`formula` = 战力公式，`live` = 内存兜底） */
  src: "formula" | "live";
  kind: StatusCardKind;
}

/** 卡片的排序权重：特训 → 首领 → 精英 → 普通 → 其他。 */
const KIND_ORDER: Record<StatusCardKind, number> = {
  special: 0,
  boss: 1,
  elite: 2,
  normal: 3,
  other: 4,
};

/**
 * 本局（当前回合那一类）的「特训敌人」面板里，每个敌人是哪种形态。
 *
 * 同一只敌人可能在好几条随机组里出现（面板本身不去重），按 **特训 > 精英 > 普通** 取最强的那条：
 * 卡片的**类别文字与排序**要按「它在这种阵容里的身份」画，而不是按第一次出现的顺序
 * （2026-12-11 起卡片不再分大小，见 ADR-0169）。
 */
export function cardKindsOf(
  rows: readonly RosterRow[] | null | undefined,
): Map<string, StatusCardKind> {
  const rank: Record<StatusCardKind, number> = { special: 3, boss: 3, elite: 2, normal: 1, other: 0 };
  const out = new Map<string, StatusCardKind>();
  for (const row of rows ?? []) {
    for (const c of row.cells ?? []) {
      const kind: StatusCardKind =
        c.kind === "特训" ? "special" : c.kind === "精英" ? "elite" : c.kind === "普通" ? "normal" : "other";
      const cur = out.get(c.id);
      if (!cur || rank[kind] > rank[cur]) out.set(c.id, kind);
    }
  }
  return out;
}

/**
 * 把「本回合实际出怪」整理成卡片：特训 / 首领在前，同类多的一路在前。
 *
 * **只数**由调用方给的 `countOf` 算（`mapModel.predictedRoundCount`：同机动的模板槽位战力预算
 * ÷ 该敌有效战力，逐槽夹取后求和）；公式给不出正数时退回内存实测，并把 `src` 标成 `live`。
 * `composition` 决定**这一回合有哪些敌人**（内存给的类型），`count <= 0` 的条目直接丢掉。
 */
export function roundCardsOf(
  composition: readonly { key: string; count: number }[],
  kinds: Map<string, StatusCardKind>,
  isBoss: (id: string) => boolean,
  countOf: (id: string, kind: StatusCardKind) => number | null = () => null,
): StatusCard[] {
  const out: StatusCard[] = [];
  for (const it of composition) {
    if (!Number.isFinite(it.count) || it.count <= 0) continue;
    const id = it.key;
    const kind: StatusCardKind = isBoss(id) ? "boss" : kinds.get(id) ?? "other";
    const live = Math.round(it.count);
    const formula = countOf(id, kind);
    const useFormula = formula !== null && Number.isFinite(formula) && formula > 0;
    out.push({
      id,
      count: useFormula ? Math.round(formula) : live,
      liveCount: live,
      src: useFormula ? "formula" : "live",
      kind,
    });
  }
  return out.sort(
    (a, b) =>
      KIND_ORDER[a.kind] - KIND_ORDER[b.kind] ||
      b.count - a.count ||
      a.id.localeCompare(b.id),
  );
}

// ---------------------------------------------------------------------------
// 敌人四维的内存读数：不上屏，只报异常（ADR-0101）
// ---------------------------------------------------------------------------
//
// 采样线程（Rust `enemy_stats_worker`）照旧跑，读数照旧写 `enemy-stats/match-<seed>.jsonl`
// （`scripts/verify_enemy_scale.mjs` 对表用）；**卡面上不再有「预测值（实测 X）」那样的括号**，
// 前端只在读数**对不上**的时候往 `app.log` 写一行 —— 对得上就是没信息量，不该占版面。

/** 一张卡上四维的**预测值**（加成后）；`null` 的那一格 = 没有数据源。 */
export interface EnemyStatPredicted {
  hp: number | null;
  atk: number | null;
  def: number | null;
  res: number | null;
}

/** 一条要写进 `app.log` 的异常。 */
export interface EnemyStatAnomaly {
  /**
   * 去重键：`回合|敌人|哪几格不对`。
   *
   * **不带数值**：采样 2.5 s 一拍，读数每拍抖一点就会刷屏；同一只同一回合说一次就够，
   * 换了回合 / 多了另一格不对时才再说。
   */
  key: string;
  /** 写进 `app.log` 的那一行 */
  line: string;
}

/** 生命 / 攻击对表的容差：`1` 点或 `0.5%` 取大的那个（银行家舍入本身就会差 1）。 */
const STAT_TOL_ABS = 1;
const STAT_TOL_REL = 0.005;

/** 一次比较的结果：`-1` / `+0.16` 这种；在容差内 = `null`。 */
function relDelta(measured: number, predicted: number): number | null {
  if (Math.abs(measured - predicted) <= Math.max(STAT_TOL_ABS, Math.abs(predicted) * STAT_TOL_REL)) {
    return null;
  }
  return predicted === 0 ? (measured > 0 ? Infinity : -Infinity) : measured / predicted - 1;
}

/** `-0.158` → `-15.8%`（对上表时看的是「差多少」，不是「差几个点」）。 */
function pctText(rel: number): string {
  if (!Number.isFinite(rel)) return "预测为 0";
  return `${rel > 0 ? "+" : ""}${(rel * 100).toFixed(1)}%`;
}

/** 一整数的读数（`NaN` / 非有限 → `null`）。 */
function whole(v: number): number | null {
  return Number.isFinite(v) ? Math.round(v) : null;
}

/**
 * 一条内存四维读数**该不该报警**：返回空数组 = 正常（对得上），这是绝大多数情况。
 *
 * 两类都算异常：
 *   ① **读数本身不成立** —— 生命 ≤ 0、攻击 > 生命、法抗越界、量级离谱、图鉴里查不到这只。
 *      这一类不需要任何预测值，看到就该说；
 *   ② **和图鉴 × 加成对不上** —— 生命 / 攻击差得过容差，或防御 / 法抗不等于图鉴值
 *      （加成表里没有这两行，读数理应就是图鉴值）。ADR-0041 那些例外单位正落在这一格。
 *
 * `pred` 必须由调用方按**同一个回合**算出来（`predictedStatsOf`），否则会把「拿别的回合的倍率
 * 比这一回合的读数」当成异常。
 */
export function enemyStatAnomalyOf(
  stat: { enemyId: string; maxHp: number; atk: number; def: number; res: number; n: number },
  round: number,
  name: string,
  pred: EnemyStatPredicted | null,
): EnemyStatAnomaly[] {
  const maxHp = whole(stat.maxHp);
  const atk = whole(stat.atk);
  const def = whole(stat.def);
  const res = whole(stat.res);
  const bad: string[] = [];
  const off: string[] = [];
  /** 去重键里的「哪几格不对」（字段名，不带数值 —— 数值抖一下不该再报一次） */
  const keys: string[] = [];

  // ① 读数本身不成立
  const badAdd = (id: string, text: string) => {
    bad.push(text);
    keys.push(`bad:${id}`);
  };
  if (maxHp === null || maxHp <= 0) badAdd("hp", `生命 ${maxHp ?? "读不到"}`);
  if (atk === null || atk < 0) badAdd("atk", `攻击 ${atk ?? "读不到"}`);
  if (maxHp !== null && atk !== null && atk > maxHp) {
    badAdd("atk>hp", `攻击 ${atk} > 生命 ${maxHp}`);
  }
  if (def !== null && def < 0) badAdd("def", `防御 ${def}`);
  if (res !== null && (res < 0 || res > 100)) badAdd("res", `法抗 ${res}`);
  if (maxHp !== null && maxHp > 10_000_000) badAdd("hp-big", `生命 ${maxHp}`);
  if (!pred) badAdd("no-dex", "图鉴里没有这只敌人");

  // ② 对不上图鉴 × 加成
  if (pred) {
    const fields: string[] = [];
    const cmp = (id: string, label: string, measured: number | null, expected: number | null) => {
      if (measured === null || expected === null) return;
      const rel = relDelta(measured, expected);
      if (rel === null) return;
      fields.push(`${label} ${measured} / 预测 ${expected}（${pctText(rel)}）`);
      keys.push(`off:${id}`);
    };
    cmp("hp", "生命", maxHp, pred.hp);
    cmp("atk", "攻击", atk, pred.atk);
    cmp("def", "防御", def, pred.def);
    cmp("res", "法抗", res, pred.res);
    if (fields.length) off.push(fields.join(" · "));
  }

  if (!bad.length && !off.length) return [];
  const parts: string[] = [];
  if (bad.length) parts.push(`读数不成立：${bad.join(" · ")}`);
  if (off.length) parts.push(`和图鉴对不上：${off.join(" · ")}`);
  const head = `[enemy-stat] R${round} ${name}（${stat.enemyId}）· ${stat.n} 只`;
  return [
    {
      key: `${round}|${stat.enemyId}|${keys.join(",")}`,
      line: `${head} · ${parts.join(" · ")}`,
    },
  ];
}
