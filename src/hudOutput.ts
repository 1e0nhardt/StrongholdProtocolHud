/**
 * 输出投影（ADR-0210）的**纯内核**：把一局记录或一拍实况状态派生出的干员输出视图收在一处。
 *
 * 两件事全在这儿定，界面只管绑：
 *   ① 每行是谁、名次、伤害 / 占比 / DPS、行内悬停文案（口径跟着行一起走）；
 *   ② 实况输出卡的回合基线（`outputGuard`）—— 跨拍的顺序约束藏在投影器实例里。
 *
 * 为什么是工厂而不是纯函数堆：基线要跨拍存活，但**只能每个窗口一份**（`<script setup>` 里的
 * 状态本来就是每个窗口实例各一份；写成 module 级单例会变成两个窗口共用同一份基线）。
 * 工厂只持有这份跨拍状态；棋子解析、自己、设置项都经输入传入，静态数据不在这里。
 *
 * **不 import DOM / Tauri / config / 静态数据表**（types 只从 `liveRounds.ts` 来），
 * 所以 `verify_hud.mjs` 能直接 import 它、喂 fixture 断言行。
 */
import type { LiveStatus, Records } from "./liveRounds";
import type { ChessResolver } from "./chessIdentity";

export interface RecordProjectionInput {
  records: Records | null;
  /** 自己（`recSelf`）；0 时按 `records.selfIndex` 兜底 */
  self: number;
  /** 设置页「记录输出含小怪」开关（`config.recordOutputTotal`） */
  recordOutputTotal: boolean;
  resolver: ChessResolver;
}

export interface LiveProjectionInput {
  status: LiveStatus | null;
  records: Records | null;
  self: number;
  resolver: ChessResolver;
}

/** 记录页首领段的一行（`Records.bossDamage` 榜单前三） */
export interface BossRoundItem {
  key: string;
  inst: number;
  owner: number;
  name: string;
  charId: string | null;
  golden: boolean;
  damage: number;
  dps: number;
  pct: number;
}

export interface BossRoundPlayer {
  owner: number;
  ratio: number;
  damage: number;
  self: boolean;
}

/** 记录页首领段：R14 / R15 各一段 */
export interface BossRoundView {
  round: number;
  hp: number;
  items: BossRoundItem[];
  players: BossRoundPlayer[];
  battleSecs?: number;
}

/** 伤害构成图上的一条（ADR-0220）：只保留上屏的伤害类型 */
export interface DmgSlice {
  /** DamageType 下标：1 物理 / 2 法术 / 3 真实 / 5 元素 */
  type: number;
  name: string;
  /** 原始累计值（显示时取整） */
  value: number;
  /** 占这张图表的百分比（分母只含上屏类型） */
  pct: number;
}

/** 伤害统计图表悬停需要的最小数据（ADR-0220 / ADR-0221）；记录页与实况输出卡共用 */
export interface DmgTipData {
  name: string;
  damage: number;
  pct: number;
  dps: number;
  maxHit?: number;
  /** 伤害构成图：只含上屏类型；空 = 没有可画的构成，保留文本悬停 */
  dmgSlices: DmgSlice[];
  /** 构成图的合计（只含上屏类型，不含治疗 / 无类型） */
  dmgTotal: number;
  /** 这一回合的战斗时长（秒，ADR-0160） */
  secs: number;
  /** 悬停卡底部保留的补充说明（×N / 召唤物 / 原始键 / 命中 / 客户端表） */
  notes: string[];
}

/** 记录页「我方输出」的一行 */
export interface RecordOutRow extends DmgTipData {
  key: string;
  inst?: number;
  charId: string;
  copies: number;
  summon: number;
  tip: string;
}

export interface RecordOutputRound {
  chars: RecordOutRow[];
  total: number;
  secs: number;
}

export interface RecordProjection {
  bossRoundViews: BossRoundView[];
  /** 回合 → 这一回合的我方输出（现模板的 `bossOutputByRound`） */
  byRound: Map<number, RecordOutputRound>;
  /** 是不是「对领袖」那一档（现模板的 `recOutputBoss`） */
  bossMode: boolean;
}

/** 实况首领榜的一行（`LiveStatus.bossDamage` 去重 + 前三） */
export interface BossDmgRow {
  key: string;
  inst: number;
  uid: number;
  chess: number;
  charId: string | null;
  name: string;
  damage: number;
  pct: number;
  ofHp: boolean;
  self: boolean;
  golden: boolean;
  tier: number;
  dps: number;
  rank: number;
}

/** 实况输出卡的一行 */
export interface LiveOutputRow extends DmgTipData {
  key: string;
  charId: string;
  copies: number;
  summon: number;
  tip: string;
  rank: number;
}

export interface LiveProjection {
  bossDmgRows: BossDmgRow[];
  /** 我方（自己那份视角）上行对领袖合计 */
  bossHitMine: number;
  /** 这一拍有没有上行对领袖的击（首领回合 = 走上行那份） */
  bossRound: boolean;
  liveOutputRows: LiveOutputRow[];
  liveOutputTotal: number;
  liveOutputTotalDps: number;
  /** 被「只留自己的干员」过滤掉的队友行数（`[output-ui]` 诊断用；首领上行模式恒 0） */
  otherRows: number;
  /** 实况输出卡是哪一回合的数（备战期间是上一场） */
  liveOutputRound: number;
  /** 本场战斗的游戏内时长（秒；DPS 分母） */
  liveBattleSecs: number;
  /** 这一回合自己场上的干员计数（`[output-ui]` 诊断要写它；null = 布阵没读到） */
  field: Map<string, number> | null;
  /** 这次投影产生的 `[output-guard]` 日志行（HudApp 逐条 `api.logMark`） */
  diagnostics: string[];
}

/** 伤害类型分桶的显示口径（ADR-0136 / ADR-0140） */
const DMG_TYPE_NAMES = ["", "物理", "法术", "真实", "治疗", "元素"] as const;
/** 上屏的槽位（剔掉 `4 治疗`） */
const DMG_TYPE_ON_SCREEN = [1, 2, 3, 5] as const;

function dmgSplitText(byType?: number[]): string {
  if (!byType?.length) return "";
  const parts: string[] = [];
  for (const i of DMG_TYPE_ON_SCREEN) {
    const v = byType[i] ?? 0;
    if (!Number.isFinite(v) || v <= 0.5) continue;
    parts.push(`${DMG_TYPE_NAMES[i]} ${Math.round(v).toLocaleString("en-US")}`);
  }
  return parts.join(" · ");
}

/**
 * 悬停图表用的伤害类型条（ADR-0220）：只保留上屏的物理 / 法术 / 真实 / 元素。
 * 百分比的分母是「上屏类型的合计」，不含治疗与无类型；空数组 = 没有可画的构成。
 */
export function dmgSlicesOf(byType?: number[]): DmgSlice[] {
  const rows: { type: number; value: number }[] = [];
  for (const i of DMG_TYPE_ON_SCREEN) {
    const v = byType?.[i] ?? 0;
    if (!Number.isFinite(v) || v <= 0.5) continue;
    rows.push({ type: i, value: v });
  }
  const total = rows.reduce((n, r) => n + r.value, 0);
  return rows.map((r) => ({
    type: r.type,
    name: DMG_TYPE_NAMES[r.type],
    value: r.value,
    pct: total > 0 ? (r.value * 100) / total : 0,
  }));
}

/** 拼在悬停末尾的那一段（没有伤害分桶的伤害就什么都不加） */
function dmgSplitSuffix(byType?: number[], label = "伤害构成"): string {
  const t = dmgSplitText(byType);
  // 「伤害构成 物理 …」；带口径括号的标签（ADR-0219）紧贴后面的类型，不再多塞一个空格
  return t ? ` · ${label}${label.endsWith("）") ? "" : " "}${t}` : "";
}

/** 对领袖行引用客户端总输出构成时的悬停标签，避免把两个口径当成同一本账（ADR-0219） */
const CLIENT_DMG_SPLIT_LABEL = "伤害构成（客户端总输出）";

/**
 * 每回合每干员的**客户端总输出**伤害构成（`Records.charOutput[].byType`，ADR-0136）。
 * 对领袖逐击（`bossHits`）没有按目标 / 按类型拆的数据；记录页对领袖行悬停里的
 * 伤害构成只能引用这张总表，并标注「客户端总输出」以免与对领袖合计混为一谈（ADR-0219）。
 */
function clientDmgSplitOf(rec: Records | null): Map<string, number[]> {
  const best = new Map<string, { damage: number; byType: number[] }>();
  for (const c of rec?.charOutput ?? []) {
    if (!c.byType?.length) continue;
    const key = `${c.round}:${c.charId}`;
    const old = best.get(key);
    if (!old || c.damage > old.damage) best.set(key, { damage: c.damage, byType: c.byType });
  }
  return new Map([...best].map(([k, v]) => [k, v.byType]));
}

/** 「单次最高」那一段（`CharAdvancedStats.outputDamageRange`，ADR-0146） */
function dmgPeakSuffix(v?: number): string {
  if (!v || !Number.isFinite(v) || v <= 0.5) return "";
  return ` · 单次最高 ${Math.round(v).toLocaleString("en-US")}`;
}

/** 行里那部分「召唤物 / 装置」的悬停尾巴（ADR-0203） */
function summonSuffix(v?: number): string {
  if (!v || !Number.isFinite(v) || v <= 0.5) return "";
  return ` · 含召唤物/装置 ${Math.round(v).toLocaleString("en-US")}`;
}

/**
 * 认不到归属的召唤物 / 装置行给一个能读的名字（ADR-0203）；
 * 正常情况 Rust 侧已经把召唤物并回召唤者，这里只兜底。
 */
function tokenRowName(charId: string): string | null {
  if (charId.startsWith("token_")) return "召唤物";
  if (charId.startsWith("trap_")) return "道具";
  return null;
}

/** 战斗时长：**游戏时间 N秒**（`gameSecs` 口径；0 / 没读到 → 空串，不画。ADR-0224） */
export function battleText(secs?: number): string {
  if (!secs || secs <= 0) return "";
  return `${Math.floor(secs)}秒`;
}

/**
 * 一回合用于 DPS / 时长显示的秒数：**优先游戏钟**（`gameSecs`，ADR-0163），
 * 老存档没有这一格时退回真实钟（`battleSecs`）。
 */
export function recSecs(r: { gameSecs?: number; battleSecs?: number }): number {
  if (r.gameSecs && r.gameSecs > 0) return r.gameSecs;
  if (r.battleSecs && r.battleSecs > 0) return r.battleSecs;
  return 0;
}

/**
 * 记录里某一回合的 DPS 分母（口径同 `recSecs`：游戏钟优先、老存档退回真实钟）。
 *
 * `LiveStatus.gameSecs / battleSecs` 只在战斗阶段（state 4/5/6/100/104）有值；备战 / 结算时
 * 输出卡还按 `charOutputRound` 留着上一场的行（ADR-0123）。那几拍的分母要从该回合已落盘的
 * 记录里接住 —— 否则 DPS 整列都是「—」（ADR-0244）。
 */
function recordedRoundSecs(rec: Records | null, round: number): number {
  if (!rec || !(round > 0)) return 0;
  for (const p of rec.players ?? []) {
    const r = p.rounds?.find((x) => x.round === round);
    const secs = r ? recSecs(r) : 0;
    if (secs > 0) return secs;
  }
  return 0;
}

/**
 * 这一回合**自己场上**每名干员有几只（ADR-0123 / ADR-0107 §2）。
 * `null` = 布阵还没记下来（或站位不可信）—— 调用方不过滤、退回老口径。
 */
function selfFieldChars(
  records: Records | null,
  round: number,
  self: number,
  resolver: ChessResolver,
): Map<string, number> | null {
  const rec = records;
  const selfIdx = self || rec?.selfIndex || 0;
  const me = rec?.players.find((p) => p.index === selfIdx);
  const r = me?.rounds.find((x) => x.round === round);
  if (!r || !r.chess.length) return null;
  if (!r.chess.some((c) => c.posKnown)) return null;
  const placed = r.chess.some((c) => c.kind === 0 && c.posKnown && c.pos > 0);
  const out = new Map<string, number>();
  let unresolved = false;
  for (const c of r.chess) {
    // 只数上阵的干员：站位 0 = 没摆放、负数 = 整备区（ADR-0107 §2）
    if (c.kind !== 0 || !c.posKnown || c.pos <= 0) continue;
    const hit = resolver.chessById(c.id, selfIdx);
    if (!hit.charId) {
      // 自选（DIY）棋子没抓到 squad 时 charId 是空的 —— 少一只就会把它的输出行也过滤掉
      unresolved = true;
      continue;
    }
    out.set(hit.charId, (out.get(hit.charId) ?? 0) + 1);
  }
  // 场上明明有棋子、却有一只对不上干员（或一只都没对上）= 这份布阵没法用，别拿它过滤
  if (placed && (unresolved || out.size === 0)) return null;
  return out;
}

/** 这一回合**队友场上**的干员（只用来判断「这一行是不是联防过来的」） */
function otherFieldChars(
  records: Records | null,
  round: number,
  self: number,
  resolver: ChessResolver,
): Set<string> {
  const rec = records;
  const selfIdx = self || rec?.selfIndex || 0;
  const out = new Set<string>();
  for (const p of rec?.players ?? []) {
    if (p.index === selfIdx) continue;
    const r = p.rounds.find((x) => x.round === round);
    if (!r) continue;
    for (const c of r.chess) {
      if (c.kind !== 0 || !c.posKnown || c.pos <= 0) continue;
      const hit = resolver.chessById(c.id, p.index);
      if (hit.charId) out.add(hit.charId);
    }
  }
  return out;
}

/**
 * 这一回合**自己场上**某个干员有几只（`×N` 用；0 = 查不到 / 不在场上）。
 * 布阵读不到时退回老口径（我的棋子全数，含备战区）。
 */
function charCopiesOf(
  records: Records | null,
  round: number,
  self: number,
  charId: string,
  resolver: ChessResolver,
): number {
  const field = selfFieldChars(records, round, self, resolver);
  if (field) return field.get(charId) ?? 0;
  const rec = records;
  const selfIdx = self || rec?.selfIndex || 0;
  const me = rec?.players.find((p) => p.index === selfIdx);
  const r = me?.rounds.find((x) => x.round === round);
  if (!r) return 0;
  let n = 0;
  for (const c of r.chess) {
    if (c.kind !== 0) continue;
    const hit = resolver.chessById(c.id, selfIdx);
    if (hit.charId === charId) n++;
  }
  return n;
}

type Cell = {
  damage: number;
  byType?: number[];
  maxHit?: number;
  summon?: number;
  /** 这一行归属的干员；空 = 用 map 的键（旧口径）。 */
  charId?: string;
  /** 上行按实例拆行时的棋子实例号。 */
  inst?: number;
};

/**
 * 首领回合的展示视图（对局记录顶部）：R14 / R15 各一段（`bossRoundViews`）。
 *
 * 两段数据：每位玩家的总伤害（`Records.bossPlayers`）与干员榜单前三（`Records.bossDamage`）。
 */
function bossRoundViewsOf(
  rec: Records | null,
  self: number,
  resolver: ChessResolver,
): BossRoundView[] {
  const rows = rec?.bossDamage ?? [];
  const hpByRound = new Map((rec?.bossHp ?? []).map((x) => [x.round, x.hp]));
  const playerRows = rec?.bossPlayers ?? [];
  // 战斗时长是「回合」属性，任一玩家的 round 里都有（ADR-0159）
  const secsByRound = new Map<number, number>();
  for (const p of rec?.players ?? []) {
    for (const r of p.rounds ?? []) {
      const secs = recSecs(r);
      if (secs && !secsByRound.has(r.round)) secsByRound.set(r.round, secs);
    }
  }
  // 棋子实例 → 真实干员（历史榜单的 chessId 分不出同名两只，要靠上行 `bossHits` 的实例号；
  // 这里先给每个实例补出干员，匹配伤害时顺带核对，避免把同伤害的不同干员认错）。
  const instChar = new Map<string, string>();
  for (const p of rec?.players ?? []) {
    for (const r of p.rounds ?? []) {
      for (const c of r.chess ?? []) {
        if (!c.inst) continue;
        const hit = resolver.chessById(c.id, p.index);
        if (hit.charId) instChar.set(`${r.round}:${c.inst}`, hit.charId);
      }
    }
  }
  const rounds = [
    ...new Set([
      ...rows.map((r) => r.round),
      ...playerRows.map((p) => p.round),
      ...(rec?.bossHp ?? []).map((h) => h.round),
    ]),
  ].sort((a, b) => a - b);
  return rounds.map((round) => {
    const hp = hpByRound.get(round) ?? 0;
    const secs = secsByRound.get(round) ?? 0;
    const sorted = rows
      .filter((r) => r.round === round)
      .sort((a, b) => b.damage - a.damage || a.owner - b.owner || a.chess - b.chess)
      // 榜单只保留前三（老存档是「曾经上榜」的并集，多于 3 条时按伤害取前三）
      .slice(0, 3);
    const usedInst = new Set<string>();
    const mapped = sorted.map((r) => {
      const c = resolver.chessByIdent(r.chess, r.owner);
      const hit = (rec?.bossHits ?? []).find(
        (h) =>
          h.round === round &&
          h.player === r.owner &&
          Math.abs(h.damage - r.damage) < 0.5 &&
          (!c.charId || (instChar.get(`${round}:${h.inst}`) ?? c.charId) === c.charId) &&
          !usedInst.has(`${h.player}-${h.inst}`),
      );
      if (hit) usedInst.add(`${hit.player}-${hit.inst}`);
      const inst = hit?.inst ?? 0;
      const pct = hp > 0 ? (r.damage * 100) / hp : 0;
      return {
        key:
          inst > 0
            ? `${round}-${r.owner}-i${inst}`
            : `${round}-${r.owner}-${r.chess}-${r.damage}`,
        inst,
        owner: r.owner,
        name: c.name,
        charId: c.charId,
        golden: c.golden,
        damage: r.damage,
        dps: secs > 0 ? r.damage / secs : 0,
        pct,
      };
    });
    const players = playerRows
      .filter((p) => p.round === round)
      .sort((a, b) => a.owner - b.owner)
      .map((p) => ({
        owner: p.owner,
        ratio: p.ratio,
        damage: p.damage,
        self: self > 0 && p.owner === self,
      }));
    return { round, hp, items: mapped, players, battleSecs: secs > 0 ? secs : undefined };
  });
}

/**
 * 记录页「我方输出」按回合（`bossOutputByRound`）：首领回合默认读上行 `bossHits`
 * （ADR-0204 §17），否则读 `charOutput` / 老存档 `damagePairs`。只留自己的干员（ADR-0145）。
 */
function recordOutputByRoundOf(
  rec: Records | null,
  self: number,
  recordOutputTotal: boolean,
  resolver: ChessResolver,
): { byRound: Map<number, RecordOutputRound>; bossMode: boolean } {
  // 战斗时长是「回合」属性（ADR-0160）：任一玩家的 round 里都有
  const secsByRound = new Map<number, number>();
  for (const p of rec?.players ?? []) {
    for (const r of p.rounds ?? []) {
      const secs = recSecs(r);
      if (secs && !secsByRound.has(r.round)) secsByRound.set(r.round, secs);
    }
  }
  const clientSplit = clientDmgSplitOf(rec);
  const byRound = new Map<number, Map<string, Cell>>();
  const put = (
    round: number,
    charId: string,
    damage: number,
    byType?: number[],
    maxHit?: number,
    summon?: number,
  ) => {
    const m = byRound.get(round) ?? new Map<string, Cell>();
    const old = m.get(charId);
    // 这一格是累计值 → 取最大，别被半张表覆盖；单次最高与它各自取最大（ADR-0146）
    const hit = Math.max(old?.maxHit ?? 0, maxHit ?? 0);
    // 召唤物那部分跟着「总输出取哪一拍」走（ADR-0203）；总数没涨时单独取最大
    const grew = damage > (old?.damage ?? 0);
    const minion = grew ? (summon ?? 0) : Math.max(old?.summon ?? 0, summon ?? 0);
    if (grew) m.set(charId, { damage, byType, maxHit: hit, summon: minion, charId });
    else if (hit > (old?.maxHit ?? 0) || minion > (old?.summon ?? 0))
      m.set(charId, {
        damage: old?.damage ?? 0,
        byType: old?.byType,
        maxHit: hit,
        summon: minion,
        charId,
      });
    byRound.set(round, m);
  };
  // 记录页「我方输出」默认用对领袖（ADR-0204 §17）：来源是上行 `341` 的逐击累加
  // （`Records.bossHits`），比客户端表准得多；设置里可以切回「含小怪的总输出」。
  const bossHits = rec?.bossHits ?? [];
  const bossMode = !recordOutputTotal && bossHits.length > 0;
  const nameByKey = new Map<string, string>();
  if (bossMode) {
    const selfIdx = self || rec?.selfIndex || 0;
    const instMap = new Map<number, string>();
    for (const p of rec?.players ?? []) {
      // 记录页只留自己的干员；同名的两个棋子实例也必须从**自己的布阵**认领。
      if (p.index !== selfIdx) continue;
      for (const r of p.rounds ?? []) {
        for (const c of r.chess ?? []) {
          if (!c.inst || instMap.has(c.inst)) continue;
          const hit = resolver.chessById(c.id, p.index);
          const cid = hit.charId;
          const key = cid ?? `#${c.inst}`;
          nameByKey.set(key, (cid && resolver.charName(cid)) || hit.name || key);
          instMap.set(c.inst, key);
        }
      }
    }
    // 上行 `341` 的每条是「一个棋子实例」的累计；同一干员的两个实例要**相加**，
    // 不能走 `put` 的「累计快照取最大」—— 否则第二个实例会被较大的那只吞掉。
    // 先按 (round, inst) 取最大，再按干员求和；能分到实例就一只一行。
    const instRound = new Map<
      number,
      Map<number, { key: string; damage: number; maxHit: number }>
    >();
    for (const h of bossHits) {
      if (h.player !== selfIdx || h.damage <= 0) continue;
      const key = instMap.get(h.inst) ?? `#${h.inst}`;
      const byInst =
        instRound.get(h.round) ??
        new Map<number, { key: string; damage: number; maxHit: number }>();
      const old = byInst.get(h.inst);
      if (!old || h.damage > old.damage) {
        byInst.set(h.inst, {
          key: old?.key ?? key,
          damage: h.damage,
          maxHit: Math.max(old?.maxHit ?? 0, h.maxHit ?? 0),
        });
      } else if ((h.maxHit ?? 0) > old.maxHit) {
        old.maxHit = h.maxHit ?? 0;
      }
      instRound.set(h.round, byInst);
    }
    for (const [round, byInst] of instRound) {
      const m = byRound.get(round) ?? new Map<string, Cell>();
      for (const [inst, it] of byInst) {
        // 上行能分到棋子实例：**一个实例一行**，不再按干员并成一行。
        // 对领袖逐击没有按伤害类型拆分；悬停里的类型只能引用同一回合该干员的
        // 客户端总输出分桶，并标源（ADR-0219）。
        m.set(`i${inst}`, {
          damage: it.damage,
          maxHit: it.maxHit,
          byType: clientSplit.get(`${round}:${it.key}`),
          summon: 0,
          charId: it.key,
          inst,
        });
      }
      byRound.set(round, m);
    }
  } else {
    for (const c of rec?.charOutput ?? []) {
      if (c.round === 14 || c.round === 15)
        put(c.round, c.charId, c.damage, c.byType, c.maxHit, c.summon);
    }
    for (const p of rec?.damagePairs ?? []) {
      if (p.round === 14 || p.round === 15) put(p.round, p.source, p.damage);
    }
  }
  const out = new Map<number, RecordOutputRound>();
  for (const [round, m] of byRound) {
    const secs = secsByRound.get(round) ?? 0;
    // 记录页只留自己的干员（ADR-0145）：确实在队友板上、不在我板上的行整行丢掉，
    // 丢完再算总量与占比；认不出我的布阵时一行都不丢。
    const field = selfFieldChars(rec, round, self, resolver);
    const others = otherFieldChars(rec, round, self, resolver);
    const kept = [...m.entries()].filter(([, cell]) => {
      if (!field) return true;
      const cid = cell.charId ?? "";
      return (field.get(cid) ?? 0) > 0 || !others.has(cid);
    });
    const total = kept.reduce((n, [, v]) => n + v.damage, 0);
    const chars = kept
      .map(([rowKey, cell]) => {
        const { damage, byType, maxHit, summon } = cell;
        const charId = cell.charId ?? rowKey;
        const mine = field ? (field.get(charId) ?? 0) : 0;
        const copies = bossMode ? 1 : field ? mine : charCopiesOf(rec, round, self, charId, resolver);
        const name =
          nameByKey.get(charId) ??
          tokenRowName(charId) ??
          resolver.charName(charId) ??
          charId;
        const pct = total > 0 ? (damage * 100) / total : 0;
        // DPS = 这一场的总输出 ÷ 游戏自己的战斗时钟（ADR-0160）；没读到时长就不画
        const dps = secs > 0 ? damage / secs : 0;
        // 图表悬停（ADR-0220）：只把上屏类型交给界面，治疗 / 无类型不画
        const slices = dmgSlicesOf(byType);
        const dmgTotal = slices.reduce((n, s) => n + s.value, 0);
        const token = tokenRowName(charId);
        const sm = summon ?? 0;
        const notes: string[] = [];
        if (copies > 1) {
          notes.push(`场上 ${copies} 只，这一行是 ${copies} 只合计（客户端按干员合并）`);
        }
        if (token) notes.push(`原始键 ${charId}`);
        else if (sm > 0.5) notes.push(`含召唤物/装置 ${Math.round(sm).toLocaleString("en-US")}`);
        return {
          key: rowKey,
          inst: cell.inst,
          charId,
          name,
          copies,
          damage,
          pct,
          dps,
          summon: sm,
          tip:
            // 分母是「我自己这几行」的和（ADR-0145 §4），所以这里写「占我方」，不写「占本场」
            `${name} · ${bossMode ? "对领袖" : "总输出"} ${damage.toLocaleString("en-US")} · 占我方 ${pct.toFixed(1)}%` +
            (dps > 0
              ? ` · DPS ${Math.round(dps).toLocaleString("en-US")}（游戏时间 ${battleText(secs)}）`
              : "") +
            (copies > 1
              ? ` · 场上 ${copies} 只，这一行是 ${copies} 只合计（客户端按干员合并）`
              : "") +
            (token ? "" : summonSuffix(sm)) +
            (token ? ` · 原始键 ${charId}` : "") +
            dmgPeakSuffix(maxHit) +
            dmgSplitSuffix(byType, bossMode ? CLIENT_DMG_SPLIT_LABEL : undefined),
          dmgSlices: slices,
          dmgTotal,
          maxHit,
          secs,
          notes,
        };
      })
      .sort((a, b) => b.damage - a.damage || a.name.localeCompare(b.name, "zh"));
    out.set(round, { chars, total, secs });
  }
  return { byRound: out, bossMode };
}

/**
 * 实况输出的回合基线（`outputGuard`，ADR-0128 / ADR-0204 §18）。
 *
 * 只挡「别人那场渗进来的行」：回合基线只收能验证归属的键（布阵晚到先宽着收，布阵一到
 * 立刻收紧）；召唤物 / 装置不受基线约束；整张表都不是我的 → 按住上一份。
 * 状态跨拍存活，所以放在投影器实例的闭包里（每个窗口一份）。
 */
function ownedRowId(
  id: string,
  field: Map<string, number> | null,
  others: Set<string>,
): boolean {
  return (
    id.startsWith("token_") ||
    id.startsWith("trap_") ||
    (field?.has(id) ?? false) ||
    others.has(id)
  );
}

export interface OutputProjection {
  record(input: RecordProjectionInput): RecordProjection;
  live(input: LiveProjectionInput): LiveProjection;
}

/**
 * 创建一个输出投影器。**每个窗口的 HudApp 各建一个**（基线状态按窗口隔离）；
 * 测试也每个用例新建一个，不共享状态。
 */
export function createOutputProjection(): OutputProjection {
  const outputGuard = {
    round: -1,
    ids: new Set<string>(),
    rows: [] as [string, number][],
    logged: -1,
    /** 基线是不是拿「这一回合的布阵」验过（`false` = 建基线那几拍布阵还没读到） */
    strict: false,
  };

  /** 这一行能不能**验证归属**：我场上的干员 / 队友场上（联防）/ 召唤物与装置。 */
  function guardOutputRows(
    incoming: [string, number][],
    round: number,
    field: Map<string, number> | null,
    others: Set<string>,
    diagnostics: string[],
  ): { rows: [string, number][]; held: boolean } {
    const owned = (id: string) => ownedRowId(id, field, others);
    if (outputGuard.round !== round) {
      outputGuard.round = round;
      // 布阵读得到 → 基线只收能验证归属的；读不到 → 先宽着收（`strict=false`），等布阵到了再收紧
      outputGuard.strict = !!field;
      outputGuard.ids = new Set(
        incoming.filter(([id]) => !outputGuard.strict || owned(id)).map(([id]) => id),
      );
      outputGuard.rows = incoming.filter(([id]) => outputGuard.ids.has(id));
      if (outputGuard.strict && incoming.length > outputGuard.rows.length) {
        const cut = incoming
          .filter(([id]) => !outputGuard.ids.has(id))
          .map(([id]) => id)
          .join(",");
        diagnostics.push(
          `[output-guard] R${round} 建基线：${incoming.length - outputGuard.rows.length} 行认不出归属的不收（${cut}）`,
        );
      }
      return { rows: outputGuard.rows, held: false };
    }
    // 布阵晚到（建基线那几拍还没记下来）→ 一到就把基线收紧，认不出归属的键从这一拍起不再放行
    if (!outputGuard.strict && field) {
      outputGuard.strict = true;
      const keptIds = [...outputGuard.ids].filter(owned);
      const cut = outputGuard.ids.size - keptIds.length;
      outputGuard.ids = new Set(keptIds);
      outputGuard.rows = outputGuard.rows.filter(([id]) => outputGuard.ids.has(id));
      if (cut > 0) {
        diagnostics.push(`[output-guard] R${round} 收紧基线：${cut} 行认不出归属的不再放行`);
      }
    }
    // **召唤物 / 装置行不受回合基线约束**（ADR-0203）：中途冒出来是正常的，也不该标联防
    const kept = incoming.filter(([id]) => outputGuard.ids.has(id) || owned(id));
    if (incoming.length > 0 && kept.length === 0) {
      // 整张表都不是这一场的 → 按住上一份。`held` 给调用方一个信号：
      // 这一拍的行不是这一拍的数据，别的「按当前这一拍建的」旁路表不能往上挂。
      if (outputGuard.logged !== round) {
        outputGuard.logged = round;
        diagnostics.push(
          `[output-guard] R${round} 整张表 ${incoming.length} 行都不是我的 → 按住上一份`,
        );
      }
      return { rows: outputGuard.rows, held: true };
    }
    const dropped = incoming.length - kept.length;
    if (dropped > 0 && outputGuard.logged !== round) {
      outputGuard.logged = round;
      const names = incoming.filter(([id]) => !kept.some(([k]) => k === id)).map(([id]) => id);
      diagnostics.push(
        `[output-guard] R${round} 丢掉 ${dropped} 行中途冒出来、不在我场上的：${names.join(",")}`,
      );
    }
    for (const [id] of kept) outputGuard.ids.add(id);
    outputGuard.rows = kept;
    return { rows: kept, held: false };
  }

  function record(input: RecordProjectionInput): RecordProjection {
    const { records, self, recordOutputTotal, resolver } = input;
    const { byRound, bossMode } = recordOutputByRoundOf(
      records,
      self,
      recordOutputTotal,
      resolver,
    );
    return {
      bossRoundViews: bossRoundViewsOf(records, self, resolver),
      byRound,
      bossMode,
    };
  }

  function live(input: LiveProjectionInput): LiveProjection {
    const { status: st, records: rec, self, resolver } = input;
    const diagnostics: string[] = [];
    const round = st?.charOutputRound || st?.round || 0;
    const liveBattleSecs = (() => {
      const g = st?.gameSecs ?? 0;
      return g > 0 ? g : (st?.battleSecs ?? 0);
    })();
    // 战斗结束后 LiveStatus 不再带钟，但输出卡还保留上一场的行：分母沿用该回合记录里的时长
    const battleSecs = liveBattleSecs > 0 ? liveBattleSecs : recordedRoundSecs(rec, round);
    // 这一回合的布阵（不看是不是首领回合都算：`[output-ui]` 诊断要用）
    const field = selfFieldChars(rec, round, self, resolver);
    const others = otherFieldChars(rec, round, self, resolver);

    // 上行算出来的「每棋子对领袖伤害」（ADR-0204 §9）。
    // 备战 / 结算期间这一拍已经没有上行（或下一场的上行已经来了），但上一场如果是首领，
    // 记录里还留着那一回合的 `bossHits`：按**显示的回合**取，别让首领卡降级成总表（ADR-0216）。
    const liveHits = st?.bossHits ?? [];
    const liveRound = st?.round ?? 0;
    const useLiveHits = liveRound === round && liveHits.length > 0;
    const hitRows = useLiveHits
      ? liveHits
      : (rec?.bossHits ?? []).filter((h) => h.round === round);
    const hitRound = useLiveHits ? liveRound : round;

    // 布阵里「棋子实例 → 干员」的反查（含队友）：上行 `attackerInstId` 靠这张表落到人。
    // 只取**这份上行所属回合**的布阵 —— 和 `[bosshit]` 的归属同一口径，换回合就换表。
    const instOwner = new Map<
      number,
      { charId: string | null; name: string; uid: number; chess: string }
    >();
    for (const p of rec?.players ?? []) {
      const r = p.rounds?.find((x) => x.round === hitRound);
      // 自选（DIY）棋子真实干员只在每人一份的 squad 里 —— 不查这一层，整行会丢
      for (const c of r?.chess ?? []) {
        if (!c.inst) continue;
        const hit = resolver.chessById(c.id, p.index);
        const cid = hit.charId;
        instOwner.set(c.inst, {
          charId: cid,
          name: (cid && resolver.charName(cid)) || hit.name || c.id,
          uid: p.index,
          chess: c.id,
        });
      }
    }

    const bossHitRows = hitRows.map((h) => {
      const o = instOwner.get(h.inst);
      return {
        ...h,
        key: `${h.player}-${h.inst}`,
        self: h.player === (self || 0),
        charId: o?.charId ?? null,
        name: o?.name ?? `#${h.inst}`,
        noSource: "bySrc" in h ? (h.bySrc?.[3] ?? 0) : 0,
      };
    });
    const bossHitMine = bossHitRows.filter((r) => r.self).reduce((s, r) => s + r.damage, 0);
    const bossHitByChar = new Map<string, number>();
    for (const r of bossHitRows) {
      if (!r.self) continue;
      const k = r.charId ?? `#${r.inst}`;
      bossHitByChar.set(k, (bossHitByChar.get(k) ?? 0) + r.damage);
    }
    const bossRound = bossHitRows.length > 0;

    /** 悬停里的「对领袖（上行）」那一段（ADR-0204 §9）：没有就不写。 */
    const bossHitSuffix = (charId: string): string => {
      const v = bossHitByChar.get(charId);
      if (!v || !Number.isFinite(v) || v <= 0.5) return "";
      return ` · 对领袖 ${Math.round(v).toLocaleString("en-US")}（上行）`;
    };

    // 实况首领榜前三（`bossDamage`）：带实例号、去重、只留前三（ADR-0204 §15 / §20）
    const bossDmgRows: BossDmgRow[] = (() => {
      const rows = st?.bossDamage ?? [];
      if (!rows.length) return [];
      const total =
        (st?.bossPlayers ?? []).reduce((n, p) => n + p.damage, 0) ||
        st?.bossTotal ||
        rows.reduce((n, r) => n + r.damage, 0);
      const hp = st?.bossHp ?? 0;
      const secs = battleSecs;
      // `bossDamageList` 只有 `(uid, chessId)`；两个同名同 chessId 的实例要靠上行的
      // `bossHits`（带实例号、伤害逐分相等）认出各自是哪一只（ADR-0204 §20）。
      const usedInst = new Set<string>();
      const out = rows.map((r) => {
        const c = resolver.chessByIdent(r.chess, r.uid);
        const hit = bossHitRows.find(
          (h) =>
            h.player === r.uid &&
            Math.abs(h.damage - r.damage) < 0.5 &&
            (!c.charId || h.charId === c.charId) &&
            !usedInst.has(`${h.player}-${h.inst}`),
        );
        if (hit) usedInst.add(`${hit.player}-${hit.inst}`);
        const inst = hit?.inst ?? 0;
        const pct = hp > 0 ? (r.damage * 100) / hp : total > 0 ? (r.damage * 100) / total : 0;
        return {
          key: inst > 0 ? `${r.uid}-i${inst}` : `${r.uid}-${r.chess}-${r.damage}`,
          inst,
          uid: r.uid,
          chess: r.chess,
          charId: c.charId,
          name: c.name,
          damage: r.damage,
          pct,
          ofHp: hp > 0,
          self: self > 0 && r.uid === self,
          golden: c.golden,
          tier: c.tier,
          // 与「输出」卡同一分母：本场游戏钟；没读到就是 0（界面写 `—`）
          dps: secs > 0 ? r.damage / secs : 0,
        };
      });
      out.sort((a, b) => b.damage - a.damage || a.uid - b.uid || a.chess - b.chess);
      // 去重 + 只留前三（ADR-0204 §15）
      const uniq = new Map<string, (typeof out)[number]>();
      for (const r of out) {
        const prev = uniq.get(r.key);
        if (!prev || r.damage > prev.damage) uniq.set(r.key, r);
      }
      return [...uniq.values()]
        .sort((a, b) => b.damage - a.damage || a.uid - b.uid || a.chess - b.chess)
        .slice(0, 3)
        .map((r, i) => ({ ...r, rank: i + 1 }));
    })();

    /** 首领回合的我方干员输出（上行那份，按棋子实例一行） */
    function bossOutputRows(): LiveOutputRow[] {
      const secs = battleSecs;
      const total = bossHitMine;
      const table = new Map<string, number>();
      const split = new Map<string, number[]>();
      for (const c of st?.charOutput ?? []) {
        if (c.damage > (table.get(c.charId) ?? 0)) {
          table.set(c.charId, c.damage);
          if (c.byType?.length) split.set(c.charId, c.byType);
        }
      }
      const selfRows = bossHitRows.filter((r) => r.self);
      // 上行每条带棋子实例号：R14/R15 能分清是哪一只，就按实例各出一行（同名两只各一行）。
      return selfRows
        .map((r) => {
          const key = r.charId ?? `#${r.inst}`;
          const name = r.name;
          const damage = r.damage;
          const pct = total > 0 ? (damage * 100) / total : 0;
          const dps = secs > 0 ? damage / secs : 0;
          const t = table.get(key) ?? 0;
          const slices = dmgSlicesOf(split.get(key));
          const notes: string[] = [];
          if (r.hits > 0) notes.push(`命中 ${r.hits} 次`);
          if (t > 0) {
            notes.push(
              `客户端表 ${Math.round(t).toLocaleString("en-US")}（打所有敌人，偏低）`,
            );
          }
          return {
            key: `${r.player}-${r.inst}`,
            inst: r.inst,
            charId: key,
            name,
            copies: 1,
            damage,
            pct,
            dps,
            summon: 0,
            tip:
              `${name} · 对领袖（上行）${Math.round(damage).toLocaleString("en-US")} · 占我方对领袖 ${pct.toFixed(1)}%` +
              (dps > 0
                ? ` · DPS ${Math.round(dps).toLocaleString("en-US")}（游戏时间 ${battleText(secs)}）`
                : "") +
              ` · 命中 ${r.hits} 次 · 单次最高 ${Math.round(r.maxHit ?? 0).toLocaleString("en-US")}` +
              (t > 0
                ? ` · 客户端表 ${Math.round(t).toLocaleString("en-US")}（打所有敌人，偏低）`
                : ""),
            dmgSlices: slices,
            dmgTotal: slices.reduce((n, s) => n + s.value, 0),
            maxHit: r.maxHit,
            secs,
            notes,
          };
        })
        .sort((a, b) => b.damage - a.damage || a.name.localeCompare(b.name, "zh"))
        .map((r, i) => ({ ...r, rank: i + 1 }));
    }

    // 实况窗「输出」卡：自己场上每名干员的总输出 / 首领回合改用上行
    let otherRows = 0;
    const liveOutputRows: LiveOutputRow[] = (() => {
      if (bossRound) return bossOutputRows();
      const m = new Map<string, number>();
      // 伤害构成（ADR-0136）：只给悬停用，不参与排序 / 合计 —— 那一套口径仍按 `damage` 走。
      const split = new Map<string, number[]>();
      // 单次最高（ADR-0146）：同样是只进悬停；与总输出各自取最大（不跟着 `damage` 那一拍换）。
      const peak = new Map<string, number>();
      // 其中召唤物 / 装置那部分（ADR-0203）：也只进悬停；随「总输出取哪一拍」一起换。
      const minion = new Map<string, number>();
      for (const c of st?.charOutput ?? []) {
        if (c.damage > (m.get(c.charId) ?? 0)) {
          m.set(c.charId, c.damage);
          if (c.byType?.length) split.set(c.charId, c.byType);
          minion.set(c.charId, c.summon ?? 0);
        }
        if ((c.maxHit ?? 0) > (peak.get(c.charId) ?? 0)) peak.set(c.charId, c.maxHit ?? 0);
      }
      const guarded = guardOutputRows([...m.entries()], round, field, others, diagnostics);
      const all = guarded.rows;
      // 单次最高只在**这一拍真是我的表**时才给（ADR-0146）：按住那几拍不写这一段，
      // 等下一个真读数。
      const peakShown = guarded.held ? new Map<string, number>() : peak;
      // **只留自己的干员**（ADR-0216）：客户端表是全场的，队友的干员不再画成「联防」行。
      // 认不出归属的行仍然保留（布阵残缺时不误删自己）；队友行整行丢，分母跟着重算。
      const visible = field
        ? all.filter(([charId]) => {
            const mine = field.get(charId) ?? 0;
            return !(mine === 0 && others.has(charId));
          })
        : all;
      otherRows = all.length - visible.length;
      const total = visible.reduce((n, [, v]) => n + v, 0);
      const secs = battleSecs;
      return visible
        .map(([charId, damage]) => {
          const mine = field ? (field.get(charId) ?? 0) : 0;
          const copies = field ? mine : charCopiesOf(rec, round, self, charId, resolver);
          const name = tokenRowName(charId) ?? resolver.charName(charId) ?? charId;
          const pct = total > 0 ? (damage * 100) / total : 0;
          // DPS = 本场总输出 ÷ 游戏自己的战斗时钟（ADR-0160）；没读到时长就不画
          const dps = secs > 0 ? damage / secs : 0;
          const summon = minion.get(charId) ?? 0;
          const token = tokenRowName(charId);
          const slices = dmgSlicesOf(split.get(charId));
          const notes: string[] = [];
          if (copies > 1) {
            notes.push(`场上 ${copies} 只，这一行是 ${copies} 只合计（客户端按干员合并）`);
          }
          if (token) notes.push(`原始键 ${charId}`);
          else if (summon > 0.5) {
            notes.push(`含召唤物/装置 ${Math.round(summon).toLocaleString("en-US")}`);
          }
          const bh = bossHitByChar.get(charId) ?? 0;
          if (bh > 0.5) {
            notes.push(`对领袖 ${Math.round(bh).toLocaleString("en-US")}（上行）`);
          }
          return {
            key: charId,
            charId,
            name,
            copies,
            damage,
            pct,
            dps,
            summon,
            tip:
              `${name} · 总输出 ${damage.toLocaleString("en-US")} · 占本场 ${pct.toFixed(1)}%` +
              (dps > 0
                ? ` · DPS ${Math.round(dps).toLocaleString("en-US")}（游戏时间 ${battleText(secs)}）`
                : "") +
              (copies > 1
                ? ` · 场上 ${copies} 只，这一行是 ${copies} 只合计（客户端按干员合并）`
                : "") +
              (token ? "" : summonSuffix(summon)) +
              (token ? ` · 原始键 ${charId}` : "") +
              dmgPeakSuffix(peakShown.get(charId)) +
              dmgSplitSuffix(split.get(charId)) +
              bossHitSuffix(charId),
            dmgSlices: slices,
            dmgTotal: slices.reduce((n, s) => n + s.value, 0),
            maxHit: peakShown.get(charId),
            secs,
            notes,
          };
        })
        .sort((a, b) => b.damage - a.damage || a.name.localeCompare(b.name, "zh"))
        .map((r, i) => ({ ...r, rank: i + 1 }));
    })();

    const liveOutputTotal = liveOutputRows.reduce((n, r) => n + r.damage, 0);
    const liveOutputTotalDps = battleSecs > 0 ? liveOutputTotal / battleSecs : 0;

    return {
      bossDmgRows,
      bossHitMine,
      bossRound,
      liveOutputRows,
      liveOutputTotal,
      liveOutputTotalDps,
      otherRows,
      liveOutputRound: round,
      liveBattleSecs: battleSecs,
      field,
      diagnostics,
    };
  }

  return { record, live };
}
