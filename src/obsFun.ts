/**
 * OBS 浏览器源的**纯内核**（ADR-0226）：两项记录趣味数据的口径。
 *
 * 不碰 DOM / Tauri / fetch：`verify_hud.mjs` 直接 import 喂 fixture。
 *   · 驮兽储蓄罐平均金币收益：只认数据里 `charName === 驮兽储蓄罐` 的道具，
 *     且 `coinAfter - coinBefore` 在 1~6；按次平均，没有确认样本返回 `null`。
 *   · 本局兜漏：直接走 `playerViewsOf` 的同一份记录视图。「兜」= 每回合实际兜之和；
 *     「漏」= 该玩家的整局漏怪数（`leakShown`，含按掉血补足）。别人一律 `P#`，自己保留昵称。
 */
import type { ChessesFile } from "@kit/dataTypes";
import type { ChessResolver } from "./chessIdentity";
import { COIN_GAIN_ITEM_NAME, EMPTY_LOOK, playerViewsOf } from "./hudRecords";
import type { HudRun } from "./hudModel";
import type { LiveRounds, Records } from "./liveRounds";

/** 服务端 `fun.coinSamples[]` 的形状 */
export interface CoinSampleLike {
  item: string;
  gain: number;
}

/** 当前数据包里「驮兽储蓄罐」的所有棋子 id（普通 / 精锐等变体一并收） */
export function coinItemIdsOf(file: ChessesFile | null | undefined): Set<string> {
  const ids = new Set<string>();
  for (const c of file?.trapChesses ?? []) {
    if (c.chessId && c.charName === COIN_GAIN_ITEM_NAME) ids.add(c.chessId);
  }
  return ids;
}

export interface CoinAverage {
  /** 参与平均的确认次数 */
  count: number;
  /** 确认收益之和 */
  total: number;
  /** 每次平均收益 */
  avg: number;
}

/**
 * 本局记录里已经确认的金币差（`coinBefore / coinAfter` 都在才有）。
 * 与历史样本走同一个 `coinAverageOf`：本局尚未落盘的使用也能先算进平均。
 */
export function coinSamplesOfRecords(records: Records | null | undefined): CoinSampleLike[] {
  const out: CoinSampleLike[] = [];
  for (const u of records?.itemUses ?? []) {
    if (typeof u.coinBefore !== "number" || typeof u.coinAfter !== "number") continue;
    out.push({ item: u.item, gain: u.coinAfter - u.coinBefore });
  }
  return out;
}

/** 已保存对局 + 本局确认样本 → 确认次数 / 合计 / 平均；没有确认样本 = `null`。 */
export function coinAverageOf(
  samples: readonly CoinSampleLike[],
  coinItemIds: ReadonlySet<string>,
): CoinAverage | null {
  let count = 0;
  let total = 0;
  for (const s of samples) {
    if (!coinItemIds.has(s.item)) continue;
    if (!Number.isFinite(s.gain) || s.gain < 1 || s.gain > 6) continue;
    count += 1;
    total += s.gain;
  }
  return count > 0 ? { count, total, avg: total / count } : null;
}

/** 兜漏卡里一位玩家的一行。`cover === null` = 这一份记录没有兜数据（不拿 0 冒充） */
export interface MatchCoverLeakPlayer {
  index: number;
  self: boolean;
  /** 自己的昵称；别人一律 `P<序号>` */
  label: string;
  cover: number | null;
  /** 整局漏怪数（`leakShown`，含按掉血补足） */
  leaks: number;
  /** 漏怪数是下界（有封顶回合）→ 界面写 `+` */
  leakTop: boolean;
}

export interface MatchCoverLeak {
  players: MatchCoverLeakPlayer[];
  coverTotal: number | null;
  leaksTotal: number;
  leaksTop: boolean;
}

/** 兜漏卡不需要棋子 / 盟约名字：一个只保形状的 resolver，不引静态数据 */
const STUB_RESOLVER: ChessResolver = {
  chessById: (id) => ({
    charId: null,
    name: id,
    tier: 0,
    item: false,
    consume: false,
    golden: false,
  }),
  chessByIdent: (ident) => ({
    charId: null,
    name: `#${ident}`,
    golden: false,
    tier: 0,
    item: false,
  }),
  charName: () => null,
};

/**
 * 直播源里的实况看板什么时候显示（ADR-0226 §4）：
 * 有对局数据（状态 / 记录 / 场景）或记录板里已有本局身份时才显示；空闲时只留趣味数据。
 */
export function liveBoardVisibleOf(
  live: LiveRounds | null | undefined,
  run: HudRun | null | undefined,
): boolean {
  if (live) {
    if (live.status || live.records || live.scene || live.bounty) return true;
  }
  if (run) {
    if (run.bossId || run.battlefieldNo || run.enemyTypes.length || run.bannedBonds.length) {
      return true;
    }
  }
  return false;
}

/**
 * 当前局记录 → 每位玩家的兜 / 漏 + 合计。
 *
 * - 「兜」按对局记录页同一口径：该玩家每回合联防的 `cover.actual`（实际兜）之和；
 * - 「漏」= `leakShown`（已按掉血补足，封顶回合是下界）；
 * - 没有 `helpBattles` 这一格时 `cover` / `coverTotal` 返回 `null`（显示 —，不写 0）；
 * - 自己用昵称（`playerViewsOf` 的 `title`），别人强制 `P<序号>`（即使上游没匿名也兜住）。
 */
export function matchCoverLeakOf(
  records: Records | null | undefined,
  selfIndex = 0,
): MatchCoverLeak | null {
  if (!records || !Array.isArray(records.players) || records.players.length === 0) return null;
  const views = playerViewsOf(records, STUB_RESOLVER, EMPTY_LOOK, selfIndex);
  if (!views.length) return null;
  const coverKnown = Array.isArray(records.helpBattles);
  const players = [...views]
    .sort((a, b) => a.index - b.index)
    .map<MatchCoverLeakPlayer>((v) => ({
      index: v.index,
      self: v.self,
      label: v.self ? v.title || `P${v.index}` : `P${v.index}`,
      cover: coverKnown ? v.rounds.reduce((n, r) => n + (r.cover?.actual ?? 0), 0) : null,
      leaks: v.leakShown,
      leakTop: v.leakTop,
    }));
  const coverTotal = coverKnown
    ? players.reduce((n, p) => n + (p.cover ?? 0), 0)
    : null;
  return {
    players,
    coverTotal,
    leaksTotal: players.reduce((n, p) => n + p.leaks, 0),
    leaksTop: players.some((p) => p.leakTop),
  };
}
